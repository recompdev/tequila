use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::{
    config::{self, Config, GAME_EXE},
    foreground, native,
    settings::{self, DEFAULT, SETTINGS, Values},
};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Play,
    Shaders,
    Profile,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Play => "Play",
            Self::Shaders => "Prepare Shaders",
            Self::Profile => "NVIDIA Shader Profile",
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    kind: Kind,
    active: bool,
    message: String,
    done: Option<u64>,
    total: Option<u64>,
    failed: bool,
}

/// Progress emitted by the native preparation steps (`apps/larp/src/native/window.rs` and
/// `native/crates/tequila-pc/src/panels/waiting.rs`) when embedded in the launcher.
pub const NATIVE_EMBED_ENV: &str = "TEQUILA_NATIVE_EMBED_DIR";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NativeProgress {
    pub phase: String,
    pub title: String,
    pub about: String,
    pub step_line: String,
    pub count_line: String,
    pub doing_line: String,
    pub percent: u64,
    pub indeterminate: bool,
    pub can_play_now: bool,
    pub play_label: String,
    pub play_about: String,
    pub begins: bool,
    pub hastens: bool,
}

/// How often a running game is looked at, and what it wrote is taken. A game goes on for hours, and nobody waits for
/// either: the runner sleeps in between.
const PLAY_PACE: Duration = Duration::from_millis(500);
/// The same for the short jobs, whose progress is watched.
const JOB_PACE: Duration = Duration::from_millis(60);
/// So many lines are kept for a page that is not shown: as many as it keeps itself (`MAX_LOG_LINES` in src/main.ts).
const HELD_LINES: usize = 8000;

#[derive(Serialize, Clone)]
pub struct Line {
    pub source: &'static str,
    pub text: String,
    /// When it came, in milliseconds since 1970: the page may get it much later.
    pub at: u64,
}

impl Line {
    fn new(source: &'static str, text: impl Into<String>) -> Self {
        let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64);
        Self { source, text: text.into(), at }
    }
}

/// The last lines the page has not been given yet.
#[derive(Default)]
struct Held(VecDeque<Line>);

impl Held {
    fn add(&mut self, lines: Vec<Line>) {
        self.0.extend(lines);
        let over = self.0.len().saturating_sub(HELD_LINES);
        self.0.drain(..over);
    }

    fn take(&mut self) -> Vec<Line> {
        std::mem::take(&mut self.0).into()
    }
}

#[derive(Default)]
struct Active {
    kind: Option<Kind>,
    child: Option<Child>,
    /// The native game, which goes on after `tequila.exe` has started it.
    native: Option<native::Game>,
    /// Folder used for embedded native preparation progress and Play-now/Cancel commands.
    embed_dir: Option<PathBuf>,
    cancelled: bool,
    /// When Stop ended `tequila.exe`.
    stopped: Option<Instant>,
}

#[derive(Clone, Default)]
pub struct Runner {
    active: Arc<Mutex<Active>>,
    /// `LARP_*` values the launcher set for the last Play launch (support bundle).
    last_env: Arc<Mutex<Vec<(String, String)>>>,
}

pub fn command(path: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

fn ps_single_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

fn clear_embed_files(dir: &Path) {
    let _ = fs::remove_file(dir.join("state.json"));
    let _ = fs::remove_file(dir.join("state.tmp"));
    let _ = fs::remove_file(dir.join("action.txt"));
    let _ = fs::remove_file(dir.join("action.tmp"));
}

fn write_embed_action(dir: &Path, action: &str) -> Result<()> {
    fs::create_dir_all(dir)?;
    let tmp = dir.join("action.tmp");
    let dst = dir.join("action.txt");
    fs::write(&tmp, action)?;
    if fs::rename(&tmp, &dst).is_err() {
        fs::write(&dst, action)?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}

fn watch_native_embed(app: AppHandle, dir: PathBuf, stop: Arc<AtomicBool>) {
    let state_path = dir.join("state.json");
    let mut last: Option<NativeProgress> = None;
    let mut seen_any = false;
    while !stop.load(Ordering::Relaxed) {
        let current = fs::read_to_string(&state_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<NativeProgress>(&raw).ok());
        if current.is_some() {
            seen_any = true;
        }
        if current != last {
            let _ = app.emit("native-progress", current.clone());
            last = current;
        }
        // Once preparation has finished and the game window cleared state.json, poll infrequently so background load is negligible.
        let pace = if last.is_some() {
            Duration::from_millis(150)
        } else if seen_any {
            Duration::from_millis(1000)
        } else {
            Duration::from_millis(200)
        };
        thread::sleep(pace);
    }
}

#[cfg(windows)]
pub(crate) fn run_nvprofile_elevated(exe: &Path, root: &Path) -> bool {
    let script = format!(
        "$p = Start-Process -FilePath {} -ArgumentList 'nvprofile' -WorkingDirectory {} -Verb RunAs -Wait -PassThru; exit $p.ExitCode",
        ps_single_quote(&exe.to_string_lossy()),
        ps_single_quote(&root.to_string_lossy()),
    );
    command("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script])
        .status()
        .is_ok_and(|s| s.success() || s.code() == Some(3))
}

#[cfg(not(windows))]
pub(crate) fn run_nvprofile_elevated(_exe: &Path, _root: &Path) -> bool {
    false
}

/// Warns in the launcher console before Play / Prepare Shaders when foreign
/// files (such as Victory/ReVictory or LarpCity shader packs) are mixed into
/// VODKA's `shader-replace/` folder.
fn warn_foreign_shaders(config: &Config, root: &Path, output: &mut Output) {
    let Some(dir) = crate::pcsetup::resolve_shader_replace_dir(config, root) else {
        return;
    };
    if config.paths.shader_replace.as_os_str().is_empty() && dir == root.join("shader-replace") {
        match crate::pcsetup::repair_bundled_sidecars(config, &dir) {
            Ok(0) => {}
            Ok(count) => output.note(format!("Restored {count} missing shader declarations.")),
            Err(reason) => output.note(format!("Shader replacements: {reason}")),
        }
    }
    let audit = crate::pcsetup::audit_shader_replace(&dir);
    if audit.foreign_files.is_empty() {
        return;
    }
    let marker = if audit.has_victory_marker {
        " (Victory / ReVictory shader pack detected)"
    } else {
        ""
    };
    output.note(&format!(
        "Warning: found {} foreign file(s) in shader-replace{marker} — foreign shader packs can cause missing pipelines or a black 3D world. Open PC Setup -> Remove foreign shaders to clean it.",
        audit.foreign_files.len(),
    ));
}

/// Silently ensures the NVIDIA driver shader-heap profile is registered for
/// `vodka.exe` before launching Play; prompts UAC once only when exit code 2
/// indicates the profile needs administrator privileges to be created/updated.
fn ensure_nvprofile(exe: &Path, root: &Path, output: &mut Output) {
    let is_nvidia = crate::hardware::detect()
        .gpu
        .is_some_and(|gpu| gpu.to_ascii_lowercase().contains("nvidia"));
    if !is_nvidia || !exe.is_file() {
        return;
    }
    let Ok(status) = command(exe).current_dir(root).arg("nvprofile").status() else {
        return;
    };
    if status.code() == Some(2) {
        output.message("Applying NVIDIA driver shader profile (UAC prompt)…");
        output.note("NVIDIA driver shader heap profile needs one-time administrator approval.");
        if run_nvprofile_elevated(exe, root) {
            output.note("NVIDIA driver shader heap profile applied.");
        } else {
            output.note("Skipped NVIDIA driver shader heap profile (elevation canceled or failed); continuing launch.");
        }
    }
}

pub fn runtime_dir(exe: &Path) -> Result<PathBuf> {
    config::validate_path("larpExe", exe)?;
    Ok(exe
        .parent()
        .context("The LARP executable needs a parent directory")?
        .to_owned())
}

fn resolve_runtime_dir(root: &Path, game_dir: &Path, subdir: &str, marker: &str) -> Option<PathBuf> {
    [root.join(subdir), game_dir.join("bin").join(subdir)]
        .into_iter()
        .find(|dir| dir.join(marker).is_file())
}

fn streamline_dir(root: &Path, game_dir: &Path) -> Option<PathBuf> {
    resolve_runtime_dir(root, game_dir, "streamline", "sl.interposer.dll")
}

/// The player's own unlocker, or the one the Runtimes page installs, if there is one.
fn find_mfg_unlocker(root: &Path, game_dir: &Path, launch: &config::LaunchOptions) -> Result<Option<PathBuf>> {
    if !launch.mfg_unlocker.as_os_str().is_empty() {
        config::validate_path("mfgUnlocker", &launch.mfg_unlocker)?;
        return Ok(Some(launch.mfg_unlocker.clone()));
    }
    Ok([
        root.join("mfg").join("MFGUnlocker.dll"),
        game_dir.join("bin").join("mfg").join("MFGUnlocker.dll"),
    ]
    .into_iter()
    .find(|file| file.is_file()))
}

fn resolve_mfg_unlocker(
    root: &Path,
    game_dir: &Path,
    launch: &config::LaunchOptions,
    streamline_present: bool,
) -> Result<Option<PathBuf>> {
    if !launch.use_mfg_unlocker || !streamline_present {
        return Ok(None);
    }
    find_mfg_unlocker(root, game_dir, launch)
}

/// What the page says of the unlocker. The classic engine makes 3x and 4x on an RTX 40 by itself; the native one asks
/// for this file.
#[derive(Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MfgStatus {
    pub found: bool,
    pub path: Option<PathBuf>,
    /// NVIDIA Streamline is there, without which a start does not get the file.
    pub streamline: bool,
}

/// The same places a start looks in ([`resolve_mfg_unlocker`]), whether the option is on or not.
pub fn mfg_status(config: &Config) -> MfgStatus {
    let Ok(root) = runtime_dir(&config.paths.larp_exe) else { return MfgStatus::default() };
    let game_dir = &config.paths.game_dir;
    let path = find_mfg_unlocker(&root, game_dir, &config.launch).unwrap_or_default();
    MfgStatus { found: path.is_some(), path, streamline: streamline_dir(&root, game_dir).is_some() }
}

/// The MFG Unlocker's overlay settings, beside the working directory.
const MFG_UI_INI: &str = "RTX40MFG-UI.ini";

/// `text` (an `RTX40MFG-UI.ini`) with `[Overlay] FirstLaunchMenuShown=1`, so
/// the unlocker does not open its menu over the game on the first start, or
/// `None` when it already says so. Users still open it with its hotkey.
fn mfg_menu_marked_seen(text: &str) -> Option<String> {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let mut section = String::new();
    let mut overlay_end = None;
    for (i, line) in lines.iter_mut().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            section = trimmed.to_ascii_lowercase();
            continue;
        }
        if section == "[overlay]" {
            overlay_end = Some(i + 1);
            if let Some((key, value)) = trimmed.split_once('=') {
                if key.trim().eq_ignore_ascii_case("FirstLaunchMenuShown") {
                    if value.trim() == "1" {
                        return None;
                    }
                    *line = "FirstLaunchMenuShown=1".to_owned();
                    return Some(lines.join("\r\n") + "\r\n");
                }
            }
        }
    }
    match overlay_end.or_else(|| lines.iter().position(|l| l.trim().eq_ignore_ascii_case("[overlay]")).map(|i| i + 1)) {
        Some(at) => lines.insert(at, "FirstLaunchMenuShown=1".to_owned()),
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push("[Overlay]".to_owned());
            lines.push("FirstLaunchMenuShown=1".to_owned());
        }
    }
    Some(lines.join("\r\n") + "\r\n")
}

fn overlay_theme_env(theme: &config::Theme) -> String {
    let mut parts = Vec::with_capacity(16 + theme.colors.len());
    if theme.preset == "sunset" {
        // Name the preset itself: the overlay only paints its Sunset/Vice
        // surfaces when the palette is SUNSET. The explicit colours below keep
        // runtimes that predate the preset on the same palette.
        parts.push("sunset".to_owned());
        for (key, value) in [
            ("bg", "#07142b"),
            ("bg-elevated", "#0b1d3d"),
            ("surface", "#112954"),
            ("surface-hover", "#17376e"),
            ("border", "#1e3e78"),
            ("border-strong", "#3968b8"),
            ("fg", "#f3f7ff"),
            ("fg-muted", "#a9c2e8"),
            ("fg-subtle", "#6d8cc0"),
            ("accent", "#ff74be"),
            ("accent-fg", "#07142b"),
            ("ok", "#5eead4"),
            ("warn", "#fbbf24"),
            ("danger", "#fb7185"),
        ] {
            if !theme.colors.contains_key(key) {
                parts.push(format!("{key}={value}"));
            }
        }
    } else {
        parts.push(theme.preset.clone());
    }
    for (key, value) in &theme.colors {
        parts.push(format!("{key}={value}"));
    }
    parts.join(";")
}

/// The `LARP_*` variables `prepare_command` sets (or leaves unset on purpose) from the
/// launcher's settings. The settings page's own launch keys (`SETTINGS` entries with an `env`,
/// such as `LARP_RESOLUTION`) are managed too, through [`is_managed_larp_env`].
const MANAGED_LARP_ENV_KEYS: &[&str] = &[
    "LARP_ENGINE",
    "LARP_LOG",
    "LARP_GAME_DIR",
    "LARP_CACHE_DIR",
    "LARP_SHADER_REPLACE",
    "LARP_DATA_DIR",
    "LARP_DLSS_PATH",
    "LARP_FSR_PATH",
    "LARP_XESS_PATH",
    "LARP_STREAMLINE_DIR",
    "LARP_MNK",
    "LARP_MNK_BINDINGS",
    "LARP_OVERLAY_THEME",
    "LARP_XESS_FG",
    "LARP_MFG_UNLOCKER",
    "LARP_FG_CAMERA",
    "LARP_DLSS_PRESET",
    "LARP_DLSS_INT8",
    "LARP_DLSS_INT8_DIR",
    "LARP_OWNED",
    "LARP_RT",
    "LARP_SUBRENDER_WORKERS",
    "LARP_LAZY_PIPELINES",
    "LARP_PERF_OVERLAY",
    "LARP_HIDE_PIPELINE_BANNER",
    "LARP_ULTRAWIDE",
    "LARP_NO_TEARING",
    "LARP_VSYNC",
    "LARP_ASYNC_COMPUTE",
    "LARP_WEATHER_FIX",
    "LARP_DS_TRIGGERS",
    "LARP_DS_HAPTICS",
    "LARP_HAPTICS_GAIN_DB",
    "LARP_HAPTICS_LOG",
    "LARP_DS_SPEAKER",
    "LARP_DS_SPEAKER_GAIN_DB",
    "LARP_DS_POLICE_RADIO",
    "LARP_DS_PS5_FEEL",
    "LARP_DS_TRIGGER_STRENGTH",
    "LARP_DS_LIGHTBAR",
    "LARP_XBOX_LED",
    "LARP_MIP_BIAS",
    "LARP_KEPT_MIPS_MB",
    "LARP_TEXTURE_POLICY",
    "LARP_QUAD_PREWARM",
    "LARP_RAIN_BARRIERS",
    "LARP_DSTORAGE_CACHE_GB",
];

/// A `LARP_*` variable (its name in upper case) the launcher owns: cleared before each launch
/// so a value from an earlier run or the launcher's own environment cannot leak into this one.
/// Any other `LARP_*` variable is a user's diagnostic or tuning override and passes through.
fn is_managed_larp_env(upper_name: &str) -> bool {
    MANAGED_LARP_ENV_KEYS.contains(&upper_name)
        || SETTINGS
            .iter()
            .filter_map(|def| def.env)
            .any(|key| key.eq_ignore_ascii_case(upper_name))
}

// Older runtimes accept these Full and Fast spellings too. Balanced needs
// a newer runtime and must never silently run a different preparation mode.
fn prepare_args(mode: &str) -> &'static [&'static str] {
    match mode {
        "fast" => &[],
        "balanced" => &["--prepare-mode", "balanced"],
        _ => &["--pipelines"],
    }
}

// This diagnostic override is inherited, never written by the launcher.
fn software_preparation() -> bool {
    std::env::var_os("LARP_WARP").is_some_and(|v| v == "1")
}

fn prepare_command(config: &Config, root: &Path, kind: Kind) -> Result<Command> {
    let paths = &config.paths;
    ensure!(
        !config::is_launcher_exe(&paths.larp_exe),
        "TEQUILA Executable is set to tequila-launcher.exe (the launcher itself). Select tequila.exe in Settings -> Game & Paths."
    );
    let mut child = command(&paths.larp_exe);
    child.current_dir(root);
    child
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    // Clear only the launcher's own `LARP_*` keys: user overrides such as
    // `LARP_PIPELINE_WORKERS` or `LARP_RT_FAST_TRACE` reach the game (#57, #66).
    for (key, _) in std::env::vars_os() {
        let name = key.to_string_lossy().to_ascii_uppercase();
        if is_managed_larp_env(&name) {
            child.env_remove(key);
        }
    }
    child.env("LARP_LOG", "info").env("NO_COLOR", "1");
    if kind == Kind::Profile {
        return Ok(child);
    }

    config::validate_path("gameDir", &paths.game_dir)?;
    config::validate_path("cacheDir", &paths.cache_dir)?;
    config::validate_path("shaderReplace", &paths.shader_replace)?;

    fs::create_dir_all(&paths.cache_dir).context("Creating the shader cache directory")?;
    child
        .env("LARP_GAME_DIR", &paths.game_dir)
        .env("LARP_CACHE_DIR", &paths.cache_dir);
    let shader_replace = crate::pcsetup::resolve_shader_replace_dir(config, root);
    let Some(dir) = shader_replace else {
        anyhow::bail!(
            "Missing 'shader-replace' folder next to tequila.exe ({}). Extract the full tequila-win64.zip archive (including the shader-replace folder) into one folder, not just the .exe files.",
            root.join("shader-replace").display()
        );
    };
    child.env("LARP_SHADER_REPLACE", dir);
    let launch = &config.launch;
    if paths.data_dir.is_absolute() {
        // Preparation reads the same settings.ini (including postfx_strips) as Play.
        child.env("LARP_DATA_DIR", &paths.data_dir);
    }
    if kind == Kind::Shaders {
        if native::chosen(config) {
            child
                .env("LARP_ENGINE", &launch.engine)
                .env("LARP_OVERLAY_THEME", overlay_theme_env(&config.theme));
            return Ok(child);
        }
        if launch.prepare_mode != "balanced" || software_preparation() {
            return Ok(child);
        }
    } else {
        config::data_dir(&paths.data_dir)?;
        config::validate_path("bindings", &paths.bindings)?;
        let bindings_file = if !paths.bindings.as_os_str().is_empty() {
            Some(paths.bindings.clone())
        } else {
            let candidate = paths.game_dir.join("bindings.ini");
            if candidate.is_file() {
                Some(candidate)
            } else if crate::bindings::save(&candidate, crate::bindings::Bindings::default())
                .is_ok()
            {
                Some(candidate)
            } else {
                let fallback = paths.data_dir.join("bindings.ini");
                if fallback.is_file()
                    || crate::bindings::save(&fallback, crate::bindings::Bindings::default())
                        .is_ok()
                {
                    Some(fallback)
                } else {
                    None
                }
            }
        };
        // (Without a file each version looks beside its own program: both are to have the same one.)
        let bindings_file = bindings_file.or_else(|| native::chosen(config).then(|| root.join("bindings.ini")));
        if let Some(bindings) = bindings_file {
            child.env("LARP_MNK_BINDINGS", bindings);
        }
        child.env("LARP_OVERLAY_THEME", overlay_theme_env(&config.theme));
    }

    // Balanced looks up the warm manifest using the same runtime paths and
    // rendering options as Play. It must not write bindings or plugin files.
    let dlss_dir = resolve_runtime_dir(root, &paths.game_dir, "dlss", "nvngx_dlss.dll")
        .unwrap_or_else(|| root.join("dlss"));
    let fsr_dir = resolve_runtime_dir(
        root,
        &paths.game_dir,
        "fsr",
        "amd_fidelityfx_loader_dx12.dll",
    )
    .unwrap_or_else(|| root.join("fsr"));
    let xess_dir = resolve_runtime_dir(root, &paths.game_dir, "xess", "libxess.dll")
        .or_else(|| resolve_runtime_dir(root, &paths.game_dir, "xess", "libxess_fg.dll"))
        .unwrap_or_else(|| root.join("xess"));
    let streamline_dir = streamline_dir(root, &paths.game_dir);
    child
        .env("LARP_DLSS_PATH", dlss_dir)
        .env("LARP_FSR_PATH", fsr_dir)
        .env("LARP_XESS_PATH", &xess_dir);
    if let Some(ref dir) = streamline_dir {
        child.env("LARP_STREAMLINE_DIR", dir);
    }
    let saved_settings = if paths.data_dir.is_absolute() {
        crate::settings::load(&paths.data_dir).unwrap_or_default()
    } else {
        Values::new()
    };
    let xess_fg_mult = if saved_settings
        .get("frame_generator")
        .map(String::as_str)
        == Some("xess")
    {
        match saved_settings.get("frame_generation").map(String::as_str) {
            Some("2x") => Some("2"),
            Some("3x") => Some("3"),
            Some("4x") => Some("4"),
            _ => None,
        }
    } else {
        None
    };
    if let Some(mult) = xess_fg_mult {
        if kind == Kind::Play {
            child.env("LARP_XESS_FG", mult);
        }
    } else {
        match resolve_mfg_unlocker(root, &paths.game_dir, launch, streamline_dir.is_some()) {
            Ok(Some(mfg)) => {
                child.env("LARP_MFG_UNLOCKER", mfg);
                if kind == Kind::Play {
                    // TEQUILA already configures the unlocker: keep its first-launch menu closed.
                    let ini = root.join(MFG_UI_INI);
                    let text = fs::read_to_string(&ini).unwrap_or_default();
                    if let Some(seen) = mfg_menu_marked_seen(&text) {
                        if let Err(error) = fs::write(&ini, seen) {
                            eprintln!("could not write {}: {error}", ini.display());
                        }
                    }
                }
            }
            Err(error) if kind == Kind::Play => return Err(error),
            _ => {}
        }
    }
    if launch.resolution != DEFAULT {
        let resolution = SETTINGS.iter().find(|def| def.key == "resolution").unwrap();
        child.env(resolution.env.unwrap(), &launch.resolution);
    }
    if launch.dlss_preset != DEFAULT {
        child.env("LARP_DLSS_PRESET", &launch.dlss_preset);
    }
    if launch.dlss_int8 != "off" {
        let dir = resolve_runtime_dir(root, &paths.game_dir, "dlss-int8", "dlssg_sm86.dll")
            .unwrap_or_else(|| root.join("dlss-int8"));
        child
            .env("LARP_DLSS_INT8", &launch.dlss_int8)
            .env("LARP_DLSS_INT8_DIR", dir);
    }
    child
        .env("LARP_RT", "hardware")
        .env("LARP_MIP_BIAS", launch.mip_bias_value());
    // Off is not "0": the native engine leaves out what a Resolution the game does not list (3440x1440) needs then, which
    // the classic one has whatever this says.
    if launch.ultrawide {
        child.env("LARP_ULTRAWIDE", "1");
    }
    if kind == Kind::Shaders {
        return Ok(child);
    }
    child.env("LARP_ENGINE", &launch.engine);
    // Unset, both engines take the game's own camera.
    if launch.fg_camera == config::FG_CAMERA_PROJECTION {
        child.env("LARP_FG_CAMERA", &launch.fg_camera);
    }
    let owned = [
        (launch.ultimate_edition, "9PN4LLBR8RCH"),
        (launch.vice_city_pack, "9PLVSSH8849X"),
    ]
    .into_iter()
    .filter_map(|(owned, id)| owned.then_some(id))
    .collect::<Vec<_>>();
    if !owned.is_empty() {
        child.env("LARP_OWNED", owned.join(","));
    }

    // A CPU profile other than custom replaces the manual pair at launch only;
    // the saved manual values come back when the profile is set to custom.
    let (workers, async_compute) =
        match crate::cpu_profile::resolve(&launch.cpu_profile, &crate::cpu_profile::detect()) {
            Some(values) => {
                eprintln!(
                    "launcher: CPU profile {}: {}",
                    launch.cpu_profile,
                    crate::cpu_profile::describe(values)
                );
                (values.workers, values.async_compute)
            }
            None => (launch.subrender_workers, launch.async_compute),
        };
    child
        .env(
            "LARP_SUBRENDER_WORKERS",
            match workers {
                0 => "auto".to_owned(),
                n => n.to_string(),
            },
        )
        .env(
            "LARP_LAZY_PIPELINES",
            if launch.lazy_pipelines { "1" } else { "0" },
        )
        .env(
            "LARP_PERF_OVERLAY",
            if launch.perf_overlay { "1" } else { "0" },
        );
    if launch.hide_pipeline_banner {
        child.env("LARP_HIDE_PIPELINE_BANNER", "1");
    }
    // Both engines read it. On is not "1": bindings.ini and the native F1 menu keep their say.
    if !launch.keyboard_mouse {
        child.env("LARP_MNK", "0");
    }
    if !launch.allow_tearing {
        child.env("LARP_NO_TEARING", "1");
    }
    if launch.vsync {
        child.env("LARP_VSYNC", "1");
    }
    if !async_compute {
        child.env("LARP_ASYNC_COMPUTE", "0");
    }
    if async_compute && workers > 5 {
        // Never silent: the engine log says it too (`subrender.rs`).
        eprintln!(
            "launcher: {} subrender workers turn the game's async compute OFF (1 + {}x2 > 12 context slots) \
             unless async_compute_enabled is already off in settings.ini; choose Auto or 5 to keep it",
            workers, workers
        );
    }
    // Set both ways: the engine's weather fix is on when the variable is unset,
    // so turning it off in the launcher must reach the engine as `0`.
    child.env("LARP_WEATHER_FIX", if launch.weather_fix { "1" } else { "0" });
    // DualSense: left unset when on, so they turn on only while a PlayStation
    // pad is connected (`1` would force the PS5 rumble curve on Xbox pads too).
    if !launch.ds_triggers {
        child.env("LARP_DS_TRIGGERS", "0");
    }
    if !launch.ds_haptics {
        child.env("LARP_DS_HAPTICS", "0");
    }
    child.env("LARP_DS_SPEAKER", if launch.ds_speaker { "1" } else { "0" });
    if !launch.ds_police_radio {
        child.env("LARP_DS_POLICE_RADIO", "0");
    }
    if matches!(launch.ds_ps5_feel.as_str(), "on" | "off") {
        child.env("LARP_DS_PS5_FEEL", &launch.ds_ps5_feel);
    }
    if let Some(gain) = launch.ds_haptics_gain_db {
        child.env("LARP_HAPTICS_GAIN_DB", gain.clamp(-24, 24).to_string());
    }
    if let Some(gain) = launch.ds_speaker_gain_db {
        child.env("LARP_DS_SPEAKER_GAIN_DB", gain.clamp(-24, 24).to_string());
    }
    if launch.ds_haptics_log {
        child.env("LARP_HAPTICS_LOG", "1");
    }
    if matches!(launch.ds_trigger_strength.as_str(), "strong" | "medium" | "weak" | "off") {
        child.env("LARP_DS_TRIGGER_STRENGTH", &launch.ds_trigger_strength);
    }
    if launch.ds_lightbar != "dynamic" && !launch.ds_lightbar.is_empty() {
        child.env("LARP_DS_LIGHTBAR", &launch.ds_lightbar);
    }
    if launch.xbox_led != "auto" && !launch.xbox_led.is_empty() {
        child.env("LARP_XBOX_LED", &launch.xbox_led);
    }
    if let Some(kept) = launch.kept_mips_mb {
        child.env("LARP_KEPT_MIPS_MB", kept.to_string());
    }
    if let Some(policy) = &launch.texture_policy {
        child.env("LARP_TEXTURE_POLICY", policy);
    }
    child.env(
        "LARP_QUAD_PREWARM",
        if launch.quad_prewarm { "1" } else { "0" },
    );
    if launch.rain_barriers.as_deref() == Some("off") {
        child.env("LARP_RAIN_BARRIERS", "off");
    }
    if let Some(cap) = launch.dstorage_cache_gb {
        child.env("LARP_DSTORAGE_CACHE_GB", cap.to_string());
    }

    child
        .arg("run")
        .arg(paths.game_dir.join(GAME_EXE))
        .arg("--execute")
        .args(["--console", &launch.console]);
    for (flag, value) in [
        ("--stream-budget", launch.stream_budget),
        ("--card-budget", launch.card_budget),
    ] {
        if let Some(value) = value {
            child.arg(flag).arg(value.to_string());
        }
    }
    child.arg("--");
    if launch.skip_intro {
        child.arg("-skipToIIS");
    }
    Ok(child)
}

fn progress(text: &str) -> Option<(u64, u64)> {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix("PROGRESS ") {
        let (done, total) = rest.split_whitespace().next()?.split_once('/')?;
        let (done, total): (u64, u64) = (done.parse().ok()?, total.parse().ok()?);
        return (total > 0).then_some((done.min(total), total));
    }
    if let Some(rest) = text.strip_prefix("programs ") {
        let (done, total) = rest.trim().split_once(" translated of ")?;
        let (done, total): (u64, u64) = (
            done.parse().ok()?,
            total.split_whitespace().next()?.parse().ok()?,
        );
        return (total > 0).then_some((done.min(total), total));
    }
    None
}

fn read_lines(stream: impl Read, source: &'static str, output: mpsc::Sender<Line>) {
    let mut reader = BufReader::new(stream);
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        match reader.read_until(b'\n', &mut bytes) {
            Ok(0) => break,
            Ok(_) => {
                let text = String::from_utf8_lossy(&bytes)
                    .trim_end_matches(['\n', '\r'])
                    .to_owned();
                if output.send(Line::new(source, text)).is_err() {
                    break;
                }
            }
            Err(error) => {
                let _ = output.send(Line::new(source, format!("Reading process output: {error}")));
                break;
            }
        }
    }
}

struct RunReport {
    exit: ExitStatus,
    unknown_prepare: bool,
    compatibility_mode: bool,
    /// The first Rust panic VODKA printed (`panicked at <file>:<line>`), if any.
    panic: Option<String>,
    /// VODKA's own crash report lines (`larp: unhandled exception …` and the
    /// `title said:` lines after it), when the run ended on a fault.
    fault: Vec<String>,
    /// Only the terminal host D3D12 failure from this process.
    removal_reason: Option<u32>,
    /// The native version's word for a lost graphics device, which names no code.
    lost: bool,
    /// Why the native game says it cannot start.
    cannot: Option<String>,
}

/// What a run's own lines say of how it ended.
#[derive(Default)]
struct Findings {
    unknown_prepare: bool,
    panic: Option<String>,
    fault: Vec<String>,
    removal_reason: Option<u32>,
    lost: bool,
    cannot: Option<String>,
}

impl Findings {
    fn read(&mut self, text: &str) {
        let lower = text.to_ascii_lowercase();
        if self.removal_reason.is_none() && lower.contains("dxgi_removal_reason=") {
            self.removal_reason = host_removal_reason(&lower);
        }
        if self.panic.is_none()
            && let Some(at) = lower.find("panicked at ")
        {
            self.panic = Some(text[at..].trim().to_owned());
        }
        if (self.fault.is_empty() && lower.contains("larp: unhandled exception"))
            || (!self.fault.is_empty() && self.fault.len() < 4 && lower.trim_start().starts_with("title said:"))
        {
            self.fault.push(text.trim().trim_start_matches("larp: ").to_owned());
        }
        self.unknown_prepare |= (lower.contains("prepare-shaders") || lower.contains("--prepare-mode") || lower.contains("--native"))
            && (lower.contains("unrecognized subcommand")
                || lower.contains("unknown command")
                || lower.contains("unexpected argument")
                || lower.contains("unknown subcommand"));
    }

    /// A line of the native game's log.
    fn read_native(&mut self, text: &str) {
        self.read(text);
        self.lost |= text.contains("host GPU device removed");
        if let Some((_, why)) = text.split_once("the game cannot start: ") {
            self.cannot = Some(why.trim().to_owned());
        }
    }

    fn report(self, exit: ExitStatus) -> RunReport {
        RunReport {
            exit,
            unknown_prepare: self.unknown_prepare,
            compatibility_mode: false,
            panic: self.panic,
            fault: self.fault,
            removal_reason: self.removal_reason,
            lost: self.lost,
            cannot: self.cannot,
        }
    }
}

/// New lines of the native game's log. The game may start itself again, with a log of its own.
struct Tail {
    first: PathBuf,
    path: PathBuf,
    at: u64,
    rest: Vec<u8>,
}

impl Tail {
    fn of(first: &Path) -> Self {
        Self { first: first.to_owned(), path: first.to_owned(), at: 0, rest: Vec::new() }
    }

    fn lines(&mut self) -> Vec<Line> {
        let mut lines = self.more();
        if lines.is_empty() {
            let now = native::current_log(&self.first);
            if now != self.path {
                (self.path, self.at, self.rest) = (now, 0, Vec::new());
                lines = self.more();
            }
        }
        lines
    }

    fn more(&mut self) -> Vec<Line> {
        use std::io::{Seek, SeekFrom};
        let mut new = Vec::new();
        let read = File::open(&self.path).and_then(|mut file| {
            file.seek(SeekFrom::Start(self.at))?;
            file.take(1 << 20).read_to_end(&mut new)
        });
        self.at += read.unwrap_or(0) as u64;
        self.rest.extend(new);
        let Some(end) = self.rest.iter().rposition(|&b| b == b'\n') else { return Vec::new() };
        let whole: Vec<u8> = self.rest.drain(..=end).collect();
        String::from_utf8_lossy(&whole)
            .lines()
            .map(|text| Line::new("stdout", text.trim_end()))
            .collect()
    }
}

/// A Play of the native version: `tequila.exe` makes and starts the game's program, and may be gone before it.
struct Follow {
    folder: PathBuf,
    tail: Tail,
    findings: Findings,
    looked: Option<Instant>,
    /// The classic version runs after all.
    classic: bool,
    /// The player asked for that.
    chosen: bool,
    /// Why, in `tequila.exe`'s words.
    why: Option<String>,
    /// How the last native game ended, while `tequila.exe` was still there.
    ended: Option<ExitStatus>,
}

impl Follow {
    fn of(config: &Config, first: &Command) -> Option<Self> {
        let folder = native::chosen(config).then(|| native::folder(&config.paths.larp_exe))??;
        let log = first
            .get_envs()
            .find(|(key, _)| *key == "LARP_LOG_FILE")
            .and_then(|(_, value)| value.map(Into::into))
            .or_else(|| std::env::var_os("LARP_LOG_FILE"))?;
        let log = native::log_beside(Path::new(&log));
        Some(Self { folder, tail: Tail::of(&log), findings: Findings::default(), looked: None, classic: false, chosen: false, why: None, ended: None })
    }

    /// A line of `tequila.exe`'s own.
    fn read_starter(&mut self, line: &str) {
        self.chosen |= line.trim() == native::CLASSIC_CHOSEN;
        if let Some(why) = line.trim().strip_prefix("engine").and_then(|rest| rest.trim_start().strip_prefix(native::NOT_USED)) {
            self.why = Some(why.trim().to_owned());
        }
    }

    /// What the page shows once a game is there.
    fn message(&self) -> String {
        const FAILED: &str = "The native version did not start: playing the classic one";
        match &self.why {
            _ if !self.classic || self.chosen => "Game running".to_owned(),
            Some(why) => format!("{FAILED}. Reason: {why}"),
            None => FAILED.to_owned(),
        }
    }

    /// New lines of the native game's log.
    fn read(&mut self) -> Vec<Line> {
        let lines = self.tail.lines();
        for line in &lines {
            self.findings.read_native(&line.text);
        }
        lines
    }
}

struct Output {
    app: AppHandle,
    log: File,
    status: Status,
    /// A game is there, not only what is made before it.
    playing: bool,
    held: Held,
}

impl Output {
    fn message(&mut self, message: impl Into<String>) {
        self.status.message = message.into();
        let _ = self.app.emit("process-status", &self.status);
    }

    fn game_runs(&mut self, message: &str) {
        self.playing = true;
        self.message(message);
    }

    fn lines(&mut self, lines: Vec<Line>) {
        for line in &lines {
            let _ = writeln!(self.log, "[{}] {}", line.source, line.text);
        }
        self.held.add(lines);
        self.show();
    }

    /// Gives the page the lines it lacks: at once, or, while a game runs, when the launcher is in front. Each batch
    /// wakes the page, which nobody sees behind a game.
    fn show(&mut self) {
        if !self.held.0.is_empty() && (!self.playing || foreground::is_ours()) {
            let _ = self.app.emit("process-log", self.held.take());
        }
    }

    fn note(&mut self, text: impl Into<String>) {
        self.lines(vec![Line::new("launcher", text)]);
    }
}

impl Runner {
    /// What runs now.
    pub fn kind(&self) -> Option<Kind> {
        self.active.lock().unwrap().kind
    }

    pub fn busy(&self) -> bool {
        self.kind().is_some()
    }

    pub fn stop(&self) -> Result<()> {
        let mut active = self.active.lock().unwrap();
        if active.kind.is_some() {
            active.cancelled = true;
            active.stopped.get_or_insert_with(Instant::now);
            if let Some(dir) = &active.embed_dir {
                let _ = write_embed_action(dir, "quit");
            }
            if let Some(child) = active.child.as_mut()
                && child.try_wait()?.is_none()
            {
                let helpers = native::helpers_of(child.id());
                child.kill().context("Stopping tequila.exe")?;
                for helper in helpers {
                    let _ = helper.stop();
                }
            }
            // (The native game sees that `tequila.exe` is gone, saves and ends: `Runner::follow` waits for that.)
        }
        Ok(())
    }

    /// Sends "play" (Play now) or "quit" (Cancel) to an active embedded native preparation stage.
    pub fn native_progress_action(&self, action: &str) -> Result<()> {
        ensure!(matches!(action, "play" | "quit"), "Unknown native preparation action");
        let mut active = self.active.lock().unwrap();
        let dir = active
            .embed_dir
            .clone()
            .context("No native preparation is active")?;
        if action == "quit" {
            active.cancelled = true;
        }
        drop(active);
        write_embed_action(&dir, action)
    }

    pub fn last_launch_env(&self) -> Vec<(String, String)> {
        self.last_env.lock().unwrap().clone()
    }

    pub fn start(
        &self,
        app: AppHandle,
        base: &Path,
        config: Config,
        kind: Kind,
        changes: Values,
        benchmark: bool,
    ) -> Result<()> {
        let mut active = self.active.lock().unwrap();
        ensure!(active.kind.is_none(), "An operation is already running");
        ensure!(!native::running(), native::RUNNING);
        config.validate()?;
        let root = runtime_dir(&config.paths.larp_exe)?;
        let mut first = prepare_command(&config, &root, kind)?;
        if benchmark {
            ensure!(kind == Kind::Play, "Only a start of the game can be a benchmark");
            crate::benchmark::prepare(&mut first, &root, native::chosen(&config))?;
        }
        let logs = base.join("logs");
        fs::create_dir_all(&logs)?;
        let mut details = false;
        let mut embed_dir: Option<PathBuf> = None;
        if kind == Kind::Play {
            settings::save(&config.paths.data_dir, &changes)?;
            let off = std::env::var("LARP_GPU_CRASH_DETAILS").is_ok_and(|v| v.trim() == "0");
            let chosen = std::env::var_os("LARP_D3D12_DRED").is_some()
                || first.get_envs().any(|(key, _)| key == "LARP_D3D12_DRED");
            let lost = DEVICE_LOST.swap(false, Ordering::Relaxed);
            details = crash_details(&mut first, lost, off, chosen);
        }
        if matches!(kind, Kind::Play | Kind::Shaders) && native::chosen(&config) {
            let inherited = std::env::var_os("LARP_LOG_FILE").filter(|v| !v.is_empty()).map(PathBuf::from);
            first.envs(native::environment(&config, &logs, inherited));
            let dir = logs.join("native-embed");
            let _ = fs::create_dir_all(&dir);
            clear_embed_files(&dir);
            first.env(NATIVE_EMBED_ENV, &dir);
            embed_dir = Some(dir);
            if kind == Kind::Play && details {
                // (What of it costs the native version next to nothing.)
                first.env("LARP_D3D12_DRED", "faults");
            }
        }
        if kind == Kind::Play {
            *self.last_env.lock().unwrap() = first
                .get_envs()
                .filter_map(|(key, value)| {
                    let key = key.to_string_lossy().into_owned();
                    let value = value?.to_string_lossy().into_owned();
                    key.to_ascii_uppercase()
                        .starts_with("LARP_")
                        .then_some((key, value))
                })
                .collect();
        }
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(logs.join("launcher.log"))?;
        let mut output = Output {
            app,
            log,
            status: Status {
                kind,
                active: true,
                message: String::new(),
                done: None,
                total: None,
                failed: false,
            },
            playing: false,
            held: Held::default(),
        };
        *active = Active {
            kind: Some(kind),
            child: None,
            native: None,
            embed_dir: embed_dir.clone(),
            cancelled: false,
            stopped: None,
        };
        drop(active);
        let embed_stop = Arc::new(AtomicBool::new(false));
        let embed_watcher = embed_dir.clone().map(|dir| {
            let stop = Arc::clone(&embed_stop);
            let app = output.app.clone();
            thread::Builder::new()
                .name("native-embed-watch".into())
                .spawn(move || watch_native_embed(app, dir, stop))
                .ok()
        });
        let runner = self.clone();
        output.message(format!("Starting {}", kind.label()));
        thread::spawn(move || {
            output.note(format!(
                "{} • {}",
                kind.label(),
                config.paths.larp_exe.display()
            ));
            if details {
                output.note("The last run lost the graphics device: this start logs what the card was doing (LARP_GPU_CRASH_DETAILS=0 turns this off).");
            }
            let result = runner.run(first, &config, &root, &mut output);
            embed_stop.store(true, Ordering::Relaxed);
            if let Some(Some(handle)) = embed_watcher {
                let _ = handle.join();
            }
            if let Some(dir) = &embed_dir {
                clear_embed_files(dir);
            }
            let _ = output.app.emit("native-progress", Option::<NativeProgress>::None);
            output.playing = false;
            if kind == Kind::Play
                && let Ok(report) = &result
                && (report.lost || lost_device(report.removal_reason, report.exit.code()))
            {
                DEVICE_LOST.store(true, Ordering::Relaxed);
            }
            let mut active = runner.active.lock().unwrap();
            output.status.active = false;
            let message = if active.cancelled {
                if kind == Kind::Play {
                    "Game stopped".into()
                } else {
                    "Operation canceled".into()
                }
            } else {
                match result {
                    Ok(report) if report.exit.success() && report.compatibility_mode => {
                        "Shader translation finished in compatibility mode".into()
                    }
                    Ok(report) if report.exit.success() && benchmark => "Benchmark finished".into(),
                    Ok(report) if report.exit.success() => format!("{} finished", kind.label()),
                    Ok(report) if kind == Kind::Profile && report.exit.code() == Some(3) => {
                        "NVIDIA shader profile needs no changes".into()
                    }
                    Ok(report) => {
                        output.status.failed = true;
                        if kind == Kind::Profile && report.exit.code() == Some(2) {
                            "NVIDIA shader profile requires administrator rights".into()
                        } else if benchmark
                            && let Some(reason) = crate::benchmark::explain_exit(report.exit.code())
                        {
                            reason.into()
                        } else {
                            diagnose_exit(kind, &report, &root, &config.paths.data_dir)
                        }
                    }
                    Err(error) => {
                        output.status.failed = true;
                        format!("{error:#}")
                    }
                }
            };
            output.note(&message);
            output.message(message);
            output
                .app
                .state::<crate::Launcher>()
                .discord
                .set_process_state(None, None);
            *active = Active::default();
        });
        Ok(())
    }

    fn run(
        &self,
        mut first: Command,
        config: &Config,
        root: &Path,
        output: &mut Output,
    ) -> Result<RunReport> {
        let kind = output.status.kind;
        let follow = (kind == Kind::Play).then(|| Follow::of(config, &first)).flatten();
        if let Some(follow) = &follow {
            native::put_logs_away(&follow.tail.first);
        }
        match kind {
            Kind::Play => {
                warn_foreign_shaders(config, root, output);
                ensure_nvprofile(&config.paths.larp_exe, root, output);
            }
            Kind::Shaders => {
                if native::chosen(config) {
                    first
                        .arg("prepare-shaders")
                        .arg(&config.paths.game_dir)
                        .arg("--native");
                } else {
                    warn_foreign_shaders(config, root, output);
                    first
                        .arg("prepare-shaders")
                        .arg(&config.paths.game_dir)
                        .args(prepare_args(&config.launch.prepare_mode));
                }
            }
            Kind::Profile => {
                first.arg("nvprofile");
            }
        };
        let report = self.execute(first, follow, output)?;
        if kind == Kind::Profile
            && report.exit.code() == Some(2)
            && !self.active.lock().unwrap().cancelled
        {
            output.message("Applying NVIDIA shader profile (UAC prompt)…");
            if run_nvprofile_elevated(&config.paths.larp_exe, root) {
                let mut recheck = prepare_command(config, root, kind)?;
                recheck.arg("nvprofile");
                return self.execute(recheck, None, output);
            }
        }
        if kind == Kind::Shaders
            && !report.exit.success()
            && report.unknown_prepare
            && !self.active.lock().unwrap().cancelled
        {
            ensure!(
                !native::chosen(config),
                "Preparing native shaders requires a newer TEQUILA core (tequila.exe). Update or rebuild tequila.exe."
            );
            ensure!(
                config.launch.prepare_mode != "balanced",
                "Balanced requires a newer TEQUILA core. Update or choose Fast or Full."
            );
            output.status.done = None;
            output.status.total = None;
            output.message("Translating shaders in compatibility mode");
            output.note("This core uses translate. Compatibility mode may leave the gameplay cache unchanged.");
            let mut fallback = prepare_command(config, root, kind)?;
            fallback
                .arg("translate")
                .arg(&config.paths.game_dir)
                .args(prepare_args(&config.launch.prepare_mode));
            let mut report = self.execute(fallback, None, output)?;
            report.compatibility_mode = true;
            return Ok(report);
        }
        Ok(report)
    }

    /// Looks for the native game, once a second, and notes it as what runs.
    fn look(&self, follow: &mut Follow, starter: u32, output: &mut Output) {
        if follow.classic || follow.looked.is_some_and(|at| at.elapsed() < Duration::from_secs(1)) {
            return;
        }
        follow.looked = Some(Instant::now());
        let mut active = self.active.lock().unwrap();
        if let Some(game) = &active.native {
            let Ok(Some(ended)) = game.ended() else { return };
            // `tequila.exe` ends now too, or goes on without it: with the classic version, or with the game that this
            // one began anew as.
            follow.ended = Some(ended);
            active.native = None;
        }
        let pid = match native::game(Some(&follow.folder)) {
            Some(game) => {
                let pid = game.pid;
                active.native = Some(game);
                // (What the one before said is not how this one ends.)
                if follow.ended.take().is_some() {
                    follow.findings = Findings::default();
                }
                if active.cancelled {
                    return;
                }
                pid
            }
            None if crate::game_state::runs_classic(starter) => {
                follow.classic = true;
                starter
            }
            None => return,
        };
        drop(active);
        output
            .app
            .state::<crate::Launcher>()
            .discord
            .set_process_state(Some(Kind::Play), Some(pid));
        output.game_runs(&follow.message());
    }

    /// Goes on with the native game once `tequila.exe` (which ended with `exit`) is gone, until that ends too.
    fn follow(&self, mut follow: Follow, starter: u32, exit: ExitStatus, output: &mut Output) -> Result<Option<RunReport>> {
        let mut last = follow.ended.map(|_| exit);
        loop {
            follow.looked = None;
            // (After it has ended, all it still wrote.)
            while follow.ended.is_some() {
                let lines = follow.read();
                if lines.is_empty() {
                    break;
                }
                output.lines(lines);
            }
            if self.active.lock().unwrap().native.is_none() {
                self.look(&mut follow, starter, output);
            }
            loop {
                let ended = {
                    let active = self.active.lock().unwrap();
                    let Some(game) = &active.native else {
                        return Ok(last.map(|last| follow.findings.report(last)));
                    };
                    let ended = game.ended().context("Watching the native game")?;
                    if ended.is_none() && active.stopped.is_some_and(|at| at.elapsed() > native::ENDS_WITHIN) {
                        output.note("The native game did not end by itself and was stopped.");
                        game.stop().context("Stopping the native game")?;
                    }
                    ended
                };
                if let Some(ended) = ended {
                    (last, follow.ended) = (Some(ended), Some(ended));
                    break;
                }
                output.lines(follow.read());
                thread::sleep(PLAY_PACE);
            }
            // It may have started itself again: the new one waits for the end of this one.
            self.active.lock().unwrap().native = None;
        }
    }

    fn execute(&self, mut command: Command, mut follow: Option<Follow>, output: &mut Output) -> Result<RunReport> {
        let mut active = self.active.lock().unwrap();
        ensure!(!active.cancelled, "Operation canceled");
        let mut child = command.spawn().context("Starting tequila.exe")?;
        let child_pid = child.id();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        active.child = Some(child);
        drop(active);

        output
            .app
            .state::<crate::Launcher>()
            .discord
            .set_process_state(Some(output.status.kind), Some(child_pid));

        if follow.is_some() {
            output.message("Starting the native version");
        } else if output.status.kind == Kind::Play {
            output.game_runs("Game running");
        } else if output.status.kind == Kind::Profile {
            output.message("Applying NVIDIA shader profile");
        } else if !output.status.message.starts_with("Translating") {
            output.message("Preparing shaders");
        }
        let (send, receive) = mpsc::channel();
        let error_send = send.clone();
        thread::spawn(move || read_lines(stdout, "stdout", send));
        thread::spawn(move || read_lines(stderr, "stderr", error_send));
        let mut findings = Findings::default();
        let mut exit = None;
        let mut disconnected = false;
        let mut exited_at = None;
        let play = output.status.kind == Kind::Play;
        let (pace, most) = if play { (PLAY_PACE, 4096) } else { (JOB_PACE, 256) };
        while exit.is_none() || !disconnected {
            let mut lines = Vec::new();
            match receive.recv_timeout(pace) {
                Ok(line) => {
                    lines.push(line);
                    if play {
                        // (What comes in the meantime goes with it.)
                        thread::sleep(pace);
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => disconnected = true,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            for _ in 1..most {
                match receive.try_recv() {
                    Ok(line) => lines.push(line),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                }
            }
            let mut update = None;
            for line in &lines {
                findings.read(&line.text);
                if let Some(follow) = &mut follow {
                    follow.read_starter(&line.text);
                }
                if output.status.kind == Kind::Shaders {
                    let lower = line.text.to_ascii_lowercase();
                    if let Some((done, total)) = progress(&line.text) {
                        output.status.done = Some(done);
                        output.status.total = Some(total);
                        update = Some(line.text.clone());
                    } else if lower.starts_with("containers ") || lower.starts_with("programs ") {
                        update = Some(line.text.clone());
                    }
                }
            }
            output.lines(lines);
            if let Some(message) = update {
                output.message(message);
            }
            if let Some(follow) = &mut follow
                && exit.is_none()
            {
                self.look(follow, child_pid, output);
                // (Both write to one console: the game's lines come as they are written.)
                if !follow.classic {
                    output.lines(follow.read());
                }
            }
            if exit.is_none() {
                exit = self
                    .active
                    .lock()
                    .unwrap()
                    .child
                    .as_mut()
                    .unwrap()
                    .try_wait()?;
                if exit.is_some() {
                    exited_at = Some(Instant::now());
                }
            }
            if exited_at.is_some_and(|time| time.elapsed() > Duration::from_secs(1)) {
                break;
            }
            if disconnected && exit.is_none() {
                thread::sleep(pace);
            }
        }
        self.active.lock().unwrap().child = None;
        let exit = exit.unwrap();
        if let Some(follow) = follow
            && !follow.classic
            && let Some(report) = self.follow(follow, child_pid, exit, output)?
        {
            return Ok(report);
        }
        Ok(findings.report(exit))
    }
}

fn read_recent_crash_tail(root: &Path, data_dir: &Path) -> String {
    let mut candidates = Vec::new();
    if !data_dir.as_os_str().is_empty() {
        candidates.push(data_dir.join("7952987A").join("crashes.log"));
    }
    if let Ok(default_dir) = config::data_dir(root) {
        candidates.push(default_dir.join("7952987A").join("crashes.log"));
    }
    let Some(path) = candidates.into_iter().find(|p| p.is_file()) else {
        return String::new();
    };
    let Ok(meta) = fs::metadata(&path) else {
        return String::new();
    };
    if let Ok(modified) = meta.modified()
        && modified.elapsed().is_ok_and(|age| age > Duration::from_secs(120))
    {
        return String::new();
    }
    let Ok(text) = fs::read_to_string(&path) else {
        return String::new();
    };
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(24);
    lines[start..].join("\n")
}

fn diagnose_exit(kind: Kind, report: &RunReport, root: &Path, data_dir: &Path) -> String {
    if let Some(reason) = report.removal_reason {
        return removal_message(reason, report.exit.code());
    }
    if report.lost {
        return "The graphics card stopped answering while the native version ran. Keep the latest log from Console → Open Logs Folder. Include the GPU, driver version, Frame Generation setting and scene in your report. Redact personal paths.".into();
    }
    if let Some(why) = &report.cannot {
        return format!("The native version cannot start: {why}");
    }
    if let Some(panic) = &report.panic {
        return diagnose_panic(kind, report.exit.code(), panic);
    }
    let mut tail = read_recent_crash_tail(root, data_dir);
    for line in &report.fault {
        tail.push('\n');
        tail.push_str(line);
    }
    diagnose_exit_code(kind, report.exit.code(), &tail)
}

/// VODKA stopped on an internal error of its own (a Rust panic). Those also
/// end with 0xC0000409 (a panic on a thread that cannot unwind) or exit code
/// 101, which must not be reported as a VRAM, pagefile or GPU problem.
fn diagnose_panic(kind: Kind, code: Option<i32>, panic: &str) -> String {
    let code = code.map(|raw| format!(" ({:#010x})", raw as u32)).unwrap_or_default();
    let mut at: String = panic.chars().take(160).collect();
    if at.len() < panic.len() {
        at.push('…');
    }
    format!(
        "{} stopped on an internal TEQUILA error{code}: {at}. Check for updates or report it on GitHub with your logs (Console → Open Logs Folder).",
        kind.label()
    )
}

/// Whether the last game run lost the graphics device: the next start writes
/// what the card was doing, once.
static DEVICE_LOST: AtomicBool = AtomicBool::new(false);

/// Whether a run ended with a lost graphics device.
fn lost_device(removal: Option<u32>, exit: Option<i32>) -> bool {
    removal.is_some() || matches!(exit.map(|v| v as u32), Some(0x887A_0005..=0x887A_0007))
}

/// Turns the light crash details on for this start when the last one lost the
/// device. A choice of the player stands; `LARP_GPU_CRASH_DETAILS=0` keeps them off.
fn crash_details(child: &mut Command, lost: bool, off: bool, chosen: bool) -> bool {
    let on = lost && !off && !chosen;
    if on {
        child.env("LARP_D3D12_DRED", "hw");
    }
    on
}

fn host_removal_reason(line: &str) -> Option<u32> {
    let (_, tail) = line.split_once("; dxgi_removal_reason=0x")?;
    let digits = tail.split(|c: char| !c.is_ascii_hexdigit()).next()?;
    if digits.len() != 8 { return None; }
    u32::from_str_radix(digits, 16).ok().filter(|v| *v >= 0x8000_0000)
}

fn removal_message(reason: u32, exit: Option<i32>) -> String {
    let name = match reason {
        0x887A_0005 => "DXGI_ERROR_DEVICE_REMOVED",
        0x887A_0006 => "DXGI_ERROR_DEVICE_HUNG",
        0x887A_0007 => "DXGI_ERROR_DEVICE_RESET",
        _ => "D3D12 device removed",
    };
    let wrapper = exit.map(|v| v as u32).filter(|v| *v != reason)
        .map(|v| format!(" (process exit 0x{v:08X})")).unwrap_or_default();
    format!("{name} 0x{reason:08X}{wrapper}. Please keep the latest log from Console → Open Logs Folder. Include the error, GPU, driver version, Frame Generation setting and scene in your report. Redact personal paths.")
}

fn diagnose_exit_code(kind: Kind, code: Option<i32>, crash_tail: &str) -> String {
    let Some(raw) = code else {
        return format!("{} ended unexpectedly", kind.label());
    };
    let hex = raw as u32;
    if matches!(hex, 0x887A_0005..=0x887A_0007) {
        return removal_message(hex, code);
    }
    let lower = crash_tail.to_ascii_lowercase();
    if lower.contains("os error 1455")
        || lower.contains("paging file is too small")
        || lower.contains("llvm error: out of memory")
    {
        return "Windows ran out of virtual memory / pagefile (os error 1455): Your Windows commit limit was exhausted. Set Windows pagefile to System Managed in PC Setup (with 20+ GB free on your Windows drive), close heavy background apps, and restart Windows.".into();
    }
    match hex {
        0xC000_0005 if kind == Kind::Shaders => {
            "Shader preparation crashed (0xC0000005). Click Prepare Shaders again: finished shaders are kept, so it continues where it stopped. If it keeps crashing, update your GPU driver, set your Windows pagefile to System Managed, and close other heavy apps.".into()
        }
        0xC000_0005 => {
            if lower.contains("+0x2215c35") || lower.contains("+0x23cf683") {
                "30-Second Hang Watchdog (0xC0000005): A game frame or shader/pipeline compile stalled for over 30s. Click Play again — compiled shaders are already saved. If it happens mid-game, close heavy background apps and check crashes.log.".into()
            } else if lower.contains("amdxc64.dll") {
                "Crash (0xC0000005 in AMD shader compiler): Update your AMD Radeon driver, delete the cache folder, and try Series S.".into()
            } else if lower.contains("nvgpucomp64.dll") {
                "Crash (0xC0000005 in NVIDIA shader compiler): Update or roll back your NVIDIA driver and clear the shader cache folder.".into()
            } else if lower.contains("nvwgf2umx.dll") || lower.contains("sl.interposer") || lower.contains("mfgunlocker") {
                "Crash (0xC0000005 in NVIDIA / Frame Gen driver): Try turning off Built-in MFG-Unlocker or Frame Generation, and update your NVIDIA driver.".into()
            } else if lower.contains("larp-image-") {
                "Crash (0xC0000005 inside game code): Check that your Windows pagefile is System Managed (at least 2x RAM) and verify your game .rpf files are not corrupted.".into()
            } else {
                "Crash (0xC0000005 access violation): Try disabling Built-in MFG-Unlocker in Settings -> Upscaling, ensure Windows pagefile is System Managed, and check crashes.log in Open Logs Folder.".into()
            }
        }
        0xC000_0409 => {
            "TEQUILA stopped unexpectedly (0xC0000409). Check Console → Open Logs Folder for the final error before restarting.".into()
        }
        0x8000_0003 => {
            if lower.contains("+0x3e42541") {
                "Game Assertion (0x80000003): Missing data\\ttdb\\graphics\\ttdb_graphics.ttpf in your game folder. Re-verify your game dump.".into()
            } else if lower.contains("+0x2237178") || lower.contains("+0x2237320") {
                "Game Assertion (0x80000003): Missing or corrupted appdata0.rpf. Ensure game_scarlett_master.exe is in the same folder as your .rpf files.".into()
            } else if lower.contains("+0x2219650") {
                "Game Assertion (0x80000003): Series S does not support Native/DLAA upscaler mode. Set Upscaler Mode to Quality or Performance.".into()
            } else if lower.contains("+0x1ce6e13") || lower.contains("+0x29defb1") {
                "Game Assertion (0x80000003): Corrupted or truncated .rpf archive in your game folder. Re-copy your game files.".into()
            } else if lower.contains("+0x2215c35") || lower.contains("+0x23cf683") {
                "30-Second Hang Watchdog (0x80000003): First-time shader/pipeline compile took over 30s. Simply click Play again — compiled shaders are already saved!".into()
            } else {
                "Game Assertion / Breakpoint (0x80000003): Check data\\7952987A\\crashes.log for the +0x offset, or verify your game files.".into()
            }
        }
        0xE06D_7363 => diagnose_cpp_exception(kind, crash_tail),
        78 => {
            "Unsupported GPU (exit 78): Your GPU does not support DirectX 12 Hardware Ray Tracing (DXR), which this title requires (RTX 20-series / RX 6000-series or newer).".into()
        }
        _ => format!("{} ended with exit code {raw} ({hex:#010x})", kind.label()),
    }
}

/// An unhandled C++ exception (0xE06D7363): thrown by the game or by a graphics
/// component (driver, Streamline, frame generation). VODKA's crash line names
/// what was thrown; it is shown, with a hint for the causes it points to.
fn diagnose_cpp_exception(kind: Kind, crash_tail: &str) -> String {
    let lower = crash_tail.to_ascii_lowercase();
    let thrown = crash_tail
        .lines()
        .find(|l| l.contains("0xe06d7363") || l.contains("0xE06D7363"))
        .and_then(|l| l.split_once("(C++ "))
        .map(|(_, rest)| rest.trim_end_matches(')').trim_end_matches(" thrown").to_owned());
    let said = crash_tail
        .lines()
        .filter_map(|l| l.trim().strip_prefix("title said:"))
        .map(str::trim)
        .find(|l| !l.is_empty());
    let mut message = format!(
        "{} stopped on an error the game or a graphics component did not handle (0xE06D7363)",
        kind.label()
    );
    if let Some(said) = said {
        let said: String = said.chars().take(140).collect();
        message.push_str(&format!(": the game said \"{said}\""));
    } else if let Some(thrown) = thrown {
        message.push_str(&format!(" ({thrown})"));
    }
    message.push_str(". ");
    let hint = if lower.contains("887a0005") || lower.contains("887a0006") || lower.contains("887a0007") {
        "A graphics device error appears in the crash log. Keep the full error and driver version from Console → Open Logs Folder."
    } else if lower.contains("d3d12 xdxr error") || lower.contains("887e0003") {
        "D3D12 / Agility SDK initialization failed: open Runtimes -> verify Direct3D 12 Agility SDK, set tequila.exe to High Performance NVIDIA GPU in Windows Graphics Settings, and close overlays (RivaTuner/MSI Afterburner)."
    } else if lower.contains("8007000e") || lower.contains("bad_alloc") || lower.contains("out of memory") {
        "Windows ran out of memory: set your pagefile to System Managed and close other heavy apps."
    } else if lower.contains("sl.") || lower.contains("mfgunlocker") || lower.contains("nvngx") {
        "It came from DLSS / Frame Generation: turn off Built-in MFG-Unlocker or Frame Generation and update your NVIDIA driver."
    } else {
        "Update your GPU driver, try with Frame Generation and Built-in MFG-Unlocker off, and click Play again. If it keeps happening, report it on GitHub with your logs (Console -> Open Logs Folder)."
    };
    message.push_str(hint);
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sunset_theme_reaches_the_overlay_as_the_sunset_preset() {
        let env = overlay_theme_env(&config::Theme::default());
        assert!(env.starts_with("sunset;"), "{env}");
        assert!(env.contains("bg=#07142b") && env.contains("accent=#ff74be"), "{env}");
    }

    #[test]
    fn the_engine_reaches_tequila_only_for_play_and_keeps_the_classic_arguments() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::write(root.join(GAME_EXE), b"exe").unwrap();
        fs::create_dir_all(root.join("shader-replace")).unwrap();
        fs::write(root.join("shader-replace/0123456789abcdef.compute.dxil"), b"x").unwrap();
        let mut cfg = Config::default();
        cfg.paths.game_dir = root.into();
        cfg.paths.larp_exe = root.join("tequila.exe");
        cfg.paths.cache_dir = root.join("cache");
        cfg.paths.data_dir = root.join("data");
        let engine = |cfg: &Config, kind| {
            let cmd = prepare_command(cfg, root, kind).unwrap();
            cmd.get_envs().find(|(k, _)| *k == "LARP_ENGINE").and_then(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()))
        };
        assert_eq!(engine(&cfg, Kind::Play).as_deref(), Some(config::DEFAULT_ENGINE));
        let classic = prepare_command(&cfg, root, Kind::Play).unwrap();
        assert!(Follow::of(&cfg, &classic).is_none());
        for name in [config::ENGINE_NATIVE, config::ENGINE_CLASSIC] {
            cfg.launch.engine = name.into();
            assert_eq!(engine(&cfg, Kind::Play).as_deref(), Some(name));
            let expected_shaders = (name == config::ENGINE_NATIVE).then_some(name);
            assert_eq!(engine(&cfg, Kind::Shaders).as_deref(), expected_shaders);
        }
        cfg.launch.engine = config::ENGINE_NATIVE.into();
        let mut native = prepare_command(&cfg, root, Kind::Play).unwrap();
        assert!(native.get_args().eq(classic.get_args()));
        native.env("LARP_LOG_FILE", root.join("tequila.log"));
        let follow = Follow::of(&cfg, &native).unwrap();
        assert_eq!(follow.folder, root.join("native"));
        assert_eq!(follow.tail.first, root.join("tequila-native.log"));
    }

    #[test]
    fn a_classic_start_the_player_chose_is_no_failed_native_one() {
        let new = |starter: &[&str], classic| {
            let mut follow = Follow {
                folder: PathBuf::new(),
                tail: Tail::of(Path::new("none.log")),
                findings: Findings::default(),
                looked: None,
                classic,
                chosen: false,
                why: None,
                ended: None,
            };
            starter.iter().for_each(|line| follow.read_starter(line));
            follow.message()
        };
        const FAILED: &str = "The native version did not start: playing the classic one";
        assert_eq!(new(&["engine         native", "native: classic chosen by the player", "engine         classic"], true), "Game running");
        assert_eq!(new(&["engine         native: not used: no room", "engine         classic"], true), format!("{FAILED}. Reason: no room"));
        assert_eq!(new(&["x native: classic chosen by the player"], true), FAILED);
        assert_eq!(new(&[], false), "Game running");
    }

    /// The launcher says "No effect with the native engine" at these (`nativeNotes` in launcher/src/controls.ts). When
    /// this fails, the native version has learned one: its row there has to go, and the table in
    /// docs/notes/native-launcher-options.md to change.
    #[test]
    fn options_noted_as_classic_only_are_not_read_by_native() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(controls) = fs::read_to_string(repo.join("launcher/src/controls.ts")) else { return };
        let crates = repo.join("native/crates");
        if !crates.is_dir() {
            return;
        }
        let mut sources = String::new();
        let mut folders = vec![crates];
        while let Some(folder) = folders.pop() {
            for path in fs::read_dir(folder).unwrap().flatten().map(|entry| entry.path()) {
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    sources.push_str(&fs::read_to_string(path).unwrap());
                }
            }
        }
        for (option, variable) in [
            ("asyncCompute", "LARP_ASYNC_COMPUTE"),
            ("lazyPipelines", "LARP_LAZY_PIPELINES"),
            ("keptMipsMb", "LARP_KEPT_MIPS_MB"),
            ("texturePolicy", "LARP_TEXTURE_POLICY"),
            ("quadPrewarm", "LARP_QUAD_PREWARM"),
            ("rainBarriers", "LARP_RAIN_BARRIERS"),
            ("dlssInt8", "LARP_DLSS_INT8"),
            // (Not `shaderReplace`: the launcher names a folder, which native has no use for; it knows the name for `0` alone.)
        ] {
            let noted = controls.contains(&format!("  {option}: noNativeEffect,"));
            let read = sources.contains(&format!("\"{variable}\""));
            assert_eq!(noted, !read, "{option} ({variable}): noted in controls.ts {noted}, read by native {read}");
        }
    }

    /// The same for the rows of settings.ini, which both engines have in a table of the same shape.
    #[test]
    fn settings_noted_as_classic_only_are_missing_in_natives_table() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(controls) = fs::read_to_string(repo.join("launcher/src/controls.ts")) else { return };
        let Ok(native) = fs::read_to_string(repo.join("native/crates/larp-game/src/settings.rs")) else { return };
        for def in SETTINGS {
            let noted = controls.contains(&format!("  {}: noNativeEffect,", def.key));
            let there = native.contains(&format!("\"{}\"", def.key));
            assert_eq!(noted, !there, "{}: noted in controls.ts {noted}, in native's table {there}", def.key);
        }
    }

    #[test]
    fn the_native_log_is_read_as_it_grows_and_over_a_restart() {
        let temp = tempfile::tempdir().unwrap();
        let first = temp.path().join("tequila-native.log");
        let mut tail = Tail::of(&first);
        let text = |lines: Vec<Line>| lines.into_iter().map(|l| l.text).collect::<Vec<_>>();
        assert!(tail.lines().is_empty());
        let mut log = File::create(&first).unwrap();
        log.write_all(b"one\r\ntw").unwrap();
        assert_eq!(text(tail.lines()), ["one"]);
        log.write_all(b"o\nthree\n").unwrap();
        assert_eq!(text(tail.lines()), ["two", "three"]);
        let again = temp.path().join("tequila-native-again2.log");
        fs::write(&again, "four\n").unwrap();
        let later = std::time::SystemTime::now() + Duration::from_secs(5);
        File::options().write(true).open(&again).unwrap().set_modified(later).unwrap();
        assert_eq!(text(tail.lines()), ["four"]);
        assert!(tail.lines().is_empty());
    }

    #[test]
    fn a_page_that_is_not_shown_misses_only_what_it_would_have_dropped() {
        let lines = |of: std::ops::Range<usize>| of.map(|n| Line::new("stdout", n.to_string())).collect::<Vec<_>>();
        let mut held = Held::default();
        assert!(held.take().is_empty());
        held.add(lines(0..3));
        held.add(Vec::new());
        held.add(lines(3..5));
        let all = held.take();
        assert_eq!(all.iter().map(|line| line.text.as_str()).collect::<Vec<_>>(), ["0", "1", "2", "3", "4"]);
        // (Each with the time it came, not that at which it is shown.)
        assert!(all.iter().all(|line| line.at > 1_700_000_000_000) && all.is_sorted_by_key(|line| line.at));
        held.add(lines(0..HELD_LINES));
        held.add(lines(HELD_LINES..HELD_LINES + 2));
        let last = held.take();
        assert_eq!((last.len(), last[0].text.as_str()), (HELD_LINES, "2"));
        assert!(held.take().is_empty());
    }

    #[test]
    fn what_the_native_log_says_decides_the_message() {
        let mut lost = Findings::default();
        lost.read_native("ERROR host GPU device removed; the card's device is gone: hung");
        let exit = command("cmd.exe").args(["/c", "exit 1"]).status().unwrap();
        let report = lost.report(exit);
        assert!(diagnose_exit(Kind::Play, &report, Path::new("x"), Path::new("")).contains("stopped answering"));
        let mut cannot = Findings::default();
        cannot.read_native("ERROR tequila: the game cannot start: no render.pack ");
        let message = diagnose_exit(Kind::Play, &cannot.report(exit), Path::new("x"), Path::new(""));
        assert_eq!(message, "The native version cannot start: no render.pack");
    }

    #[test]
    fn crash_details_follow_a_lost_device_only() {
        assert!(lost_device(Some(0x887A_0006), Some(1)));
        assert!(lost_device(None, Some(0x887A_0005u32 as i32)));
        assert!(!lost_device(None, Some(0xC000_0005u32 as i32)));
        assert!(!lost_device(None, None));
        for (lost, off, chosen) in [(false, false, false), (true, true, false), (true, false, true)] {
            let mut child = Command::new("tequila.exe");
            assert!(!crash_details(&mut child, lost, off, chosen));
            assert_eq!(child.get_envs().count(), 0);
        }
        let mut child = Command::new("tequila.exe");
        assert!(crash_details(&mut child, true, false, false));
        assert!(child.get_envs().any(|(k, v)| k == "LARP_D3D12_DRED" && v == Some("hw".as_ref())));
    }

    #[test]
    fn removal_reasons_survive_wrapper_exits_and_stale_crash_text() {
        for (code, label) in [(0x887a0005u32, "REMOVED"), (0x887a0006, "HUNG"), (0x887a0007, "RESET")] {
            let direct = diagnose_exit_code(Kind::Play, Some(code as i32), "os error 1455");
            assert!(direct.contains(label) && direct.contains(&format!("0x{code:08X}")));
            let line = format!("error: device removed; dxgi_removal_reason=0x{code:08x}; debug layer");
            assert_eq!(host_removal_reason(&line), Some(code));
            let wrapped = removal_message(code, Some(101));
            assert!(wrapped.contains(label) && wrapped.contains("process exit 0x00000065"));
        }
        for line in ["0x887a0006", "; dxgi_removal_reason=0x887a0",
                     "; dxgi_removal_reason=0x887a00055", "; dxgi_removal_reason=0x00000000"] {
            assert_eq!(host_removal_reason(line), None);
        }
        let fail_fast = diagnose_exit_code(Kind::Play, Some(0xc0000409u32 as i32), "");
        assert!(!fail_fast.contains("VRAM"));
    }

    #[test]
    fn cpp_exceptions_show_what_was_thrown() {
        let tail = "unhandled exception 0xe06d7363 at KERNELBASE.dll+0xc569a (C++ .J = 0x887e0003 thrown)\ntitle said: D3D12 XDXR Error:";
        let message = diagnose_exit_code(Kind::Play, Some(0xE06D_7363_u32 as i32), tail);
        assert!(message.contains("0xE06D7363"), "{message}");
        assert!(message.contains("D3D12 XDXR Error:"), "{message}");
        let message = diagnose_exit_code(Kind::Play, Some(0xE06D_7363_u32 as i32), "");
        assert!(message.contains("Update your GPU driver"), "{message}");
        assert!(!message.contains("exit code"), "{message}");
    }

    #[test]
    fn shader_prepare_crashes_get_their_own_advice() {
        let message = diagnose_exit_code(Kind::Shaders, Some(0xC000_0005_u32 as i32), "");
        assert!(message.contains("Prepare Shaders again"), "{message}");
        assert!(!message.contains("MFG"), "{message}");
    }

    #[test]
    fn panics_are_not_reported_as_vram_problems() {
        let text = diagnose_panic(
            Kind::Shaders,
            Some(101),
            "panicked at crates\\larp-shader\\src\\emit\\bitcode\\opt.rs:4211:27:",
        );
        assert!(text.contains("internal TEQUILA error (0x00000065)"));
        assert!(text.contains("opt.rs:4211"));
        assert!(!text.contains("VRAM"));
    }

    #[test]
    fn shader_progress_accepts_both_cli_formats() {
        assert_eq!(progress("PROGRESS 4/12 compiling"), Some((4, 12)));
        assert_eq!(
            progress("programs     59 translated of 60 (600 IR instructions)"),
            Some((59, 60))
        );
        assert_eq!(progress("PROGRESS 0/0"), None);
        assert_eq!(progress("containers   10 (1 duplicates skipped)"), None);
    }

    #[test]
    fn shader_modes_read_profile_without_creating_bindings() {
        use std::ffi::OsStr;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::write(root.join(GAME_EXE), b"exe").unwrap();
        let mut cfg = Config::default();
        cfg.paths.game_dir = root.into();
        cfg.paths.larp_exe = root.join("tequila.exe");
        cfg.paths.cache_dir = root.join("cache");
        cfg.paths.data_dir = root.join("custom profile");
        cfg.paths.bindings = root.join("stale.ini");
        for (mode, args) in [
            ("fast", &[][..]),
            ("balanced", &["--prepare-mode", "balanced"]),
            ("full", &["--pipelines"]),
        ] {
            cfg.launch.prepare_mode = mode.into();
            assert_eq!(prepare_args(mode), args);
            let child = prepare_command(&cfg, root, Kind::Shaders).unwrap();
            let vars: std::collections::HashMap<_, _> = child.get_envs().collect();
            assert_eq!(
                vars[OsStr::new("LARP_DATA_DIR")],
                Some(cfg.paths.data_dir.as_os_str())
            );
            assert!(!root.join("bindings.ini").exists());
            assert!(!cfg.paths.data_dir.exists());
            assert!(child.get_args().next().is_none());
        }
        cfg.paths.bindings.clear();
        for (mode, enabled) in [("stable", true), ("off", false), ("auto-soft", true)] {
            cfg.launch.mip_bias_mode = mode.into();
            cfg.launch.quad_prewarm = enabled;
            let child = prepare_command(&cfg, root, Kind::Play).unwrap();
            let vars: std::collections::HashMap<_, _> = child.get_envs().collect();
            assert_eq!(vars[OsStr::new("LARP_MIP_BIAS")], Some(OsStr::new(mode)));
            assert_eq!(
                vars[OsStr::new("LARP_QUAD_PREWARM")],
                Some(OsStr::new(if enabled { "1" } else { "0" }))
            );
        }
    }

    #[test]
    fn worker_preferences_reach_the_engine() {
        use std::ffi::OsStr;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::write(root.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: root.to_owned(),
                larp_exe: root.join("tequila.exe"),
                data_dir: root.join("data"),
                cache_dir: root.join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        for (count, expected) in [(0, "auto"), (5, "5"), (8, "8")] {
            for enabled in [true, false] {
                config.launch.subrender_workers = count;
                config.launch.async_compute = enabled;
                let child = prepare_command(&config, root, Kind::Play).unwrap();
                let vars: std::collections::HashMap<_, _> = child.get_envs().collect();
                assert_eq!(vars[OsStr::new("LARP_SUBRENDER_WORKERS")], Some(OsStr::new(expected)));
                assert_eq!(vars.get(OsStr::new("LARP_ASYNC_COMPUTE")).copied().flatten(),
                    (!enabled).then(|| OsStr::new("0")));
            }
        }
    }

    #[test]
    fn cpu_profiles_override_manual_workers_at_launch() {
        use std::ffi::OsStr;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::write(root.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: root.to_owned(),
                larp_exe: root.join("tequila.exe"),
                data_dir: root.join("data"),
                cache_dir: root.join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        // Manual values that differ from every profile.
        config.launch.subrender_workers = 6;
        config.launch.async_compute = false;
        // This one follows the threads of the machine that runs the test.
        let hybrid = crate::cpu_profile::resolve("hybrid", &crate::cpu_profile::detect()).unwrap();
        let hybrid = (hybrid.workers.to_string(), !hybrid.async_compute);
        for (profile, workers, async_off) in
            [("custom", "6", true), ("safe", "5", false), ("hybrid", hybrid.0.as_str(), hybrid.1), ("x3d", "8", true)]
        {
            config.launch.cpu_profile = profile.into();
            let child = prepare_command(&config, root, Kind::Play).unwrap();
            let vars: std::collections::HashMap<_, _> = child.get_envs().collect();
            assert_eq!(vars[OsStr::new("LARP_SUBRENDER_WORKERS")], Some(OsStr::new(workers)), "{profile}");
            assert_eq!(
                vars.get(OsStr::new("LARP_ASYNC_COMPUTE")).copied().flatten(),
                async_off.then(|| OsStr::new("0")),
                "{profile}"
            );
        }
    }

    #[test]
    fn play_sets_dlss_int8_environment_only_when_enabled() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        let game = temp.path().join("game");
        let runtime = game.join("bin").join("dlss-int8");
        fs::create_dir_all(&runtime).unwrap();
        fs::write(runtime.join("dlssg_sm86.dll"), b"marker").unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("vodka.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };

        let child = prepare_command(&config, &root, Kind::Play).unwrap();
        assert!(child.get_envs().all(|(key, value)| {
            !key.to_string_lossy().starts_with("LARP_DLSS_INT8") || value.is_none()
        }));

        config.launch.dlss_int8 = "m-int8".into();
        let child = prepare_command(&config, &root, Kind::Play).unwrap();
        let env: std::collections::HashMap<_, _> = child.get_envs().collect();
        assert_eq!(
            env[std::ffi::OsStr::new("LARP_DLSS_INT8")],
            Some(std::ffi::OsStr::new("m-int8"))
        );
        assert_eq!(
            env[std::ffi::OsStr::new("LARP_DLSS_INT8_DIR")],
            Some(runtime.as_os_str())
        );
    }

    #[test]
    fn play_sets_weather_fix_environment_both_ways() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("vodka.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        let weather = |config: &Config| {
            let child = prepare_command(config, &root, Kind::Play).unwrap();
            child
                .get_envs()
                .find(|(key, _)| *key == std::ffi::OsStr::new("LARP_WEATHER_FIX"))
                .and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
        };

        assert!(config.launch.weather_fix, "on by default");
        assert_eq!(weather(&config).as_deref(), Some("1"));
        config.launch.weather_fix = false;
        assert_eq!(weather(&config).as_deref(), Some("0"));
    }

    #[test]
    fn mfg_first_launch_menu_is_marked_seen() {
        assert_eq!(mfg_menu_marked_seen("").unwrap(), "[Overlay]\r\nFirstLaunchMenuShown=1\r\n");
        assert_eq!(
            mfg_menu_marked_seen("[Overlay]\nLayoutScale=1.5\n[Diagnostics]\nLogging=0\n").unwrap(),
            "[Overlay]\r\nLayoutScale=1.5\r\nFirstLaunchMenuShown=1\r\n[Diagnostics]\r\nLogging=0\r\n"
        );
        assert_eq!(
            mfg_menu_marked_seen("[Overlay]\r\nFirstLaunchMenuShown=0\r\n").unwrap(),
            "[Overlay]\r\nFirstLaunchMenuShown=1\r\n"
        );
        assert_eq!(mfg_menu_marked_seen("[overlay]\nFirstLaunchMenuShown = 1\n"), None);
        assert_eq!(
            mfg_menu_marked_seen("[Diagnostics]\nLogging=0").unwrap(),
            "[Diagnostics]\r\nLogging=0\r\n\r\n[Overlay]\r\nFirstLaunchMenuShown=1\r\n"
        );
    }

    #[test]
    fn mfg_unlocker_auto_resolves_and_requires_streamline() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("bin");
        let game = temp.path().join("game");
        let mfg = root.join("mfg").join("MFGUnlocker.dll");
        fs::create_dir_all(mfg.parent().unwrap()).unwrap();
        fs::write(&mfg, b"dll").unwrap();

        let mut launch = config::LaunchOptions::default();
        assert!(launch.use_mfg_unlocker);
        assert_eq!(
            resolve_mfg_unlocker(&root, &game, &launch, false).unwrap(),
            None
        );
        assert_eq!(
            resolve_mfg_unlocker(&root, &game, &launch, true).unwrap(),
            Some(mfg.clone())
        );

        launch.use_mfg_unlocker = false;
        assert_eq!(
            resolve_mfg_unlocker(&root, &game, &launch, true).unwrap(),
            None
        );
    }

    #[test]
    fn the_page_is_told_where_the_unlocker_is() {
        let temp = tempfile::tempdir().unwrap();
        let (root, game) = (temp.path().join("bin"), temp.path().join("game"));
        fs::create_dir_all(root.join("mfg")).unwrap();
        fs::create_dir_all(root.join("streamline")).unwrap();
        let mut config = Config::default();
        config.paths.game_dir = game.clone();
        assert_eq!(mfg_status(&config), MfgStatus::default());
        config.paths.larp_exe = root.join("tequila.exe");
        fs::write(&config.paths.larp_exe, b"exe").unwrap();
        assert_eq!(mfg_status(&config), MfgStatus::default());

        let shipped = root.join("mfg").join("MFGUnlocker.dll");
        fs::write(&shipped, b"dll").unwrap();
        assert_eq!(mfg_status(&config), MfgStatus { found: true, path: Some(shipped), streamline: false });
        fs::write(root.join("streamline").join("sl.interposer.dll"), b"dll").unwrap();
        // (Whether it is switched on is the page's to say.)
        config.launch.use_mfg_unlocker = false;
        assert!(mfg_status(&config).found && mfg_status(&config).streamline);

        let own = temp.path().join("own.dll");
        config.launch.mfg_unlocker = own.clone();
        assert_eq!(mfg_status(&config), MfgStatus { found: false, path: None, streamline: true });
        fs::write(&own, b"dll").unwrap();
        assert_eq!(mfg_status(&config).path, Some(own));
    }

    #[test]
    fn the_frame_generation_camera_reaches_play_only_when_it_is_not_the_games_own() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::write(root.join(GAME_EXE), b"exe").unwrap();
        fs::create_dir_all(root.join("shader-replace")).unwrap();
        fs::write(root.join("shader-replace/0123456789abcdef.compute.dxil"), b"x").unwrap();
        let mut cfg = Config::default();
        cfg.paths.game_dir = root.into();
        cfg.paths.larp_exe = root.join("tequila.exe");
        cfg.paths.cache_dir = root.join("cache");
        cfg.paths.data_dir = root.join("data");
        // (Balanced preparation is given the options of Play: this is none that changes a shader.)
        cfg.launch.prepare_mode = "balanced".into();
        let camera = |cfg: &Config, kind| {
            let cmd = prepare_command(cfg, root, kind).unwrap();
            cmd.get_envs().find(|(k, _)| *k == "LARP_FG_CAMERA").and_then(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()))
        };
        assert_eq!(cfg.launch.fg_camera, config::FG_CAMERA_REAL);
        for engine in [config::ENGINE_CLASSIC, config::ENGINE_NATIVE] {
            cfg.launch.engine = engine.into();
            cfg.launch.fg_camera = config::FG_CAMERA_REAL.into();
            assert_eq!(camera(&cfg, Kind::Play), None);
            cfg.launch.fg_camera = config::FG_CAMERA_PROJECTION.into();
            assert_eq!(camera(&cfg, Kind::Play).as_deref(), Some("projection"));
            for kind in [Kind::Shaders, Kind::Profile] {
                assert_eq!(camera(&cfg, kind), None);
            }
        }
        assert!(is_managed_larp_env("LARP_FG_CAMERA"));
    }

    /// Every `"LARP_*"` key literal in `prepare_command`'s source, so a key added there later
    /// without adding it to [`MANAGED_LARP_ENV_KEYS`] fails this test.
    fn prepare_command_literal_keys() -> Vec<String> {
        let source = include_str!("process.rs");
        let start = source.find("fn prepare_command(").expect("prepare_command in process.rs");
        // (up to its closing brace, the first line that is only `}`, whatever the line endings)
        let mut keys = Vec::new();
        let mut closed = false;
        for line in source[start..].lines() {
            if line.trim_end() == "}" {
                closed = true;
                break;
            }
            let mut rest = line;
            while let Some(at) = rest.find("\"LARP_") {
                let tail = &rest[at + 1..];
                let end = tail.find('"').expect("closing quote");
                keys.push(tail[..end].to_owned());
                rest = &tail[end + 1..];
            }
        }
        assert!(closed, "end of prepare_command");
        keys
    }

    #[test]
    fn every_key_prepare_command_sets_is_managed() {
        let literals = prepare_command_literal_keys();
        // (a sanity check that the scan found the body: these are set on every launch)
        for key in ["LARP_LOG", "LARP_GAME_DIR", "LARP_RT", "LARP_NO_TEARING", "LARP_XESS_FG", "LARP_XESS_PATH"] {
            assert!(literals.iter().any(|k| k == key), "{key} not found in prepare_command");
        }
        for key in &literals {
            assert!(is_managed_larp_env(key), "{key} is set by prepare_command but not managed");
        }
        for def in SETTINGS {
            if let Some(key) = def.env {
                assert!(is_managed_larp_env(&key.to_ascii_uppercase()), "SETTINGS env key {key} not managed");
            }
        }

        // And what a launch with every optional key turned on really sets.
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        let game = temp.path().join("game");
        let runtime = game.join("bin").join("dlss-int8");
        fs::create_dir_all(&runtime).unwrap();
        fs::write(runtime.join("dlssg_sm86.dll"), b"marker").unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("vodka.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        let launch = &mut config.launch;
        launch.resolution = "1920x1080".into();
        launch.dlss_preset = "k".into();
        launch.dlss_int8 = "m-int8".into();
        launch.ultimate_edition = true;
        launch.allow_tearing = false;
        launch.hide_pipeline_banner = true;
        launch.keyboard_mouse = false;
        launch.ds_triggers = false;
        launch.ds_haptics = false;
        launch.ds_trigger_strength = "weak".into();
        launch.ds_lightbar = "off".into();
        launch.xbox_led = "dynamic".into();
        launch.ds_speaker = true;
        launch.ds_police_radio = false;
        launch.ds_ps5_feel = "on".into();
        launch.ds_haptics_gain_db = Some(-6);
        launch.ds_speaker_gain_db = Some(3);
        launch.ds_haptics_log = true;
        launch.mip_bias = Some(-0.5);
        launch.texture_policy = Some("full".into());
        launch.quad_prewarm = true;
        launch.rain_barriers = Some("off".into());
        launch.dstorage_cache_gb = Some(4);
        launch.fg_camera = config::FG_CAMERA_PROJECTION.into();
        let child = prepare_command(&config, &root, Kind::Play).unwrap();
        let set: Vec<String> = child
            .get_envs()
            .filter(|(_, value)| value.is_some())
            .map(|(key, _)| key.to_string_lossy().to_ascii_uppercase())
            .filter(|key| key.starts_with("LARP_"))
            .collect();
        for key in ["LARP_RESOLUTION", "LARP_NO_TEARING", "LARP_HIDE_PIPELINE_BANNER", "LARP_MNK", "LARP_MIP_BIAS", "LARP_DSTORAGE_CACHE_GB", "LARP_TEXTURE_POLICY", "LARP_QUAD_PREWARM", "LARP_RAIN_BARRIERS", "LARP_DS_SPEAKER", "LARP_DS_POLICE_RADIO", "LARP_DS_PS5_FEEL", "LARP_HAPTICS_GAIN_DB", "LARP_DS_SPEAKER_GAIN_DB", "LARP_HAPTICS_LOG", "LARP_FG_CAMERA"] {
            assert!(set.iter().any(|k| k == key), "{key} not set by the test launch");
        }
        for key in &set {
            assert!(is_managed_larp_env(key), "{key} is set by prepare_command but not managed");
        }
    }

    #[test]
    fn engine_defaults_use_stable_bias_and_manage_overrides() {
        let defaults = Config::default().launch;
        assert_eq!(defaults.texture_policy, None);
        assert_eq!(defaults.mip_bias_value(), "stable");
        assert_eq!(defaults.rain_barriers, None);
        for key in ["LARP_TEXTURE_POLICY", "LARP_QUAD_PREWARM", "LARP_RAIN_BARRIERS"] {
            assert!(is_managed_larp_env(key));
        }
    }

    #[test]
    fn unmanaged_larp_overrides_pass_through() {
        for key in [
            "LARP_PIPELINE_WORKERS",
            "LARP_SL_BUFFERS",
            "LARP_RT_FAST_TRACE",
            "LARP_SLFG_NO_CAMERA",
            "LARP_SHADER_OPT",
            "LARP_NO_MODS",
        ] {
            assert!(!is_managed_larp_env(key), "{key} is a user override and must not be cleared");
        }
        // (a managed key matches whatever case the variable was set in)
        assert!(is_managed_larp_env("LARP_RESOLUTION"));
        assert!(is_managed_larp_env("LARP_CACHE_DIR"));
    }

    #[test]
    fn ds_speaker_sets_explicit_env_on_launch() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("vodka.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };

        let speaker_env = |cfg: &Config| {
            let child = prepare_command(cfg, &root, Kind::Play).unwrap();
            child
                .get_envs()
                .find(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case("LARP_DS_SPEAKER"))
                .and_then(|(_, v)| v.map(|s| s.to_string_lossy().into_owned()))
        };

        assert!(!config.launch.ds_speaker);
        assert_eq!(speaker_env(&config).as_deref(), Some("0"));

        config.launch.ds_speaker = true;
        assert_eq!(speaker_env(&config).as_deref(), Some("1"));
    }
}
