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
    foreground, native, optiscaler_xefg, players, sessions,
    settings::{self, DEFAULT, SETTINGS, Values},
    xemfg,
};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Play,
    Shaders,
    Profile,
    /// Looks how much the Fast-Stream Cache holds ([`Runner::fast_stream`]). Starts no program.
    FastStreamSize,
    /// Deletes the Fast-Stream Cache. Starts no program.
    ClearFastStream,
    /// Fills the Fast-Stream Cache, up to its size, from the game's files and without the game.
    PrebuildFastStream,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Play => "Play",
            Self::Shaders => "Prepare Shaders",
            Self::Profile => "NVIDIA Shader Profile",
            Self::FastStreamSize => "Fast-Stream Cache Size",
            Self::ClearFastStream => "Clear Fast-Stream Cache",
            Self::PrebuildFastStream => "Pre-build Fast-Stream Cache",
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    kind: Kind,
    game_running: bool,
    active: bool,
    message: String,
    done: Option<u64>,
    total: Option<u64>,
    failed: bool,
    /// What a game that began and then failed ended with.
    code: Option<i32>,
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
/// While the native game's log says nothing new, how often its folder is looked through for the log of a game that began
/// anew.
const OTHER_LOG_PACE: Duration = Duration::from_secs(5);
/// Without a preparation to show for so long the game is taken to be played.
const EMBED_QUIET: Duration = Duration::from_secs(60);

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
    /// Since when either of them has ended and is still there.
    child_leaves: native::Leaves,
    native_leaves: native::Leaves,
    /// Folder used for embedded native preparation progress and Play-now/Cancel commands.
    embed_dir: Option<PathBuf>,
    cancelled: bool,
    /// When Stop ended `tequila.exe`, or Cancel asked it to end.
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

/// Shows a file in Explorer, selected in its folder.
pub fn show_in_folder(path: &Path) -> Result<()> {
    let explorer = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .context("The Windows folder could not be located")?
        .join("explorer.exe");
    let mut command = command(explorer);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Explorer wants the quotes around the path alone; around the whole argument it
        // opens Documents instead.
        command.raw_arg(format!("/select,\"{}\"", path.display()));
    }
    #[cfg(not(windows))]
    command.arg(path);
    command.spawn().context("Opening Windows Explorer")?;
    Ok(())
}

pub(crate) fn ps_single_quote(text: &str) -> String {
    // PowerShell also ends a '...' string at the typographic quotes, which are
    // legal in Windows folder names. Doubling any of them keeps it literal.
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('\'');
    for c in text.chars() {
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}') {
            quoted.push(c);
        }
        quoted.push(c);
    }
    quoted.push('\'');
    quoted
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

/// How long until the preparation is looked for again: `shown` now, or `seen` before, and gone for `quiet`.
fn embed_pace(shown: bool, seen: bool, quiet: Duration) -> Duration {
    match () {
        _ if shown => Duration::from_millis(150),
        // (A game that begins anew may prepare something once more.)
        _ if quiet >= EMBED_QUIET => Duration::from_secs(5),
        _ if seen => Duration::from_millis(1000),
        _ => Duration::from_millis(200),
    }
}

/// Goes on until `stop` is set; unparking the thread has it look at that at once.
fn watch_native_embed(app: AppHandle, dir: PathBuf, stop: Arc<AtomicBool>) {
    let state_path = dir.join("state.json");
    let mut last: Option<NativeProgress> = None;
    let mut seen_any = false;
    let mut shown_at = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let current = fs::read_to_string(&state_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<NativeProgress>(&raw).ok());
        if current.is_some() {
            seen_any = true;
            shown_at = Instant::now();
        }
        if current != last {
            let _ = app.emit("native-progress", current.clone());
            last = current;
        }
        thread::park_timeout(embed_pace(last.is_some(), seen_any, shown_at.elapsed()));
    }
}

#[cfg(any(windows, test))]
fn caller_dxcache(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    if var("LARP_CACHE_DIR").is_some() {
        return None;
    }
    let local = PathBuf::from(var("LOCALAPPDATA").filter(|v| !v.is_empty())?);
    Some(local.join("larp").join("dxcache"))
}

#[cfg(any(windows, test))]
fn nvprofile_script(exe: &Path, root: &Path, dxcache: Option<&Path>) -> String {
    // Start-Process joins ArgumentList with spaces. Preserve literal double quotes
    // for the child's argv as well as quoting the string for PowerShell itself.
    let extra = dxcache.map_or_else(String::new, |path| {
        format!(", '--dxcache-dir', {}", ps_single_quote(&format!("\"{}\"", path.display())))
    });
    format!(
        "$p = Start-Process -FilePath {} -ArgumentList 'nvprofile'{extra} -WorkingDirectory {} -Verb RunAs -Wait -PassThru -ErrorAction Stop; exit $p.ExitCode",
        ps_single_quote(&exe.to_string_lossy()),
        ps_single_quote(&root.to_string_lossy()),
    )
}

#[cfg(windows)]
pub(crate) fn run_nvprofile_elevated(exe: &Path, root: &Path) -> bool {
    // (Named: the elevated program gets none of this one's variables, and would choose a folder of Windows.)
    let dxcache = match crate::recomp::data() {
        Some(data) => Some(data.join("cache").join("dxcache")),
        None => caller_dxcache(|name| std::env::var_os(name)),
    };
    if let Some(dir) = &dxcache {
        // Create it before UAC so a different administrator cannot become its owner.
        if !dir.is_absolute() {
            eprintln!("launcher: expected an absolute NVIDIA DXCache directory, got {}", dir.display());
            return false;
        }
        if let Err(error) = fs::create_dir_all(dir) {
            eprintln!("launcher: could not create NVIDIA DXCache directory {}: {error}", dir.display());
            return false;
        }
    }
    let script = nvprofile_script(exe, root, dxcache.as_deref());
    command("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script])
        .status()
        .is_ok_and(|s| s.success() || s.code() == Some(3))
}

#[cfg(not(windows))]
pub(crate) fn run_nvprofile_elevated(_exe: &Path, _root: &Path) -> bool {
    false
}

/// Silently ensures the NVIDIA driver shader-heap profile is registered for
/// `VK` before launching Play; prompts UAC once only when exit code 2
/// indicates the profile needs administrator privileges to be created/updated.
fn ensure_nvprofile(exe: &Path, root: &Path, output: &mut Output) {
    let is_nvidia = crate::hardware::detect()
        .gpu
        .is_some_and(|gpu| gpu.to_ascii_lowercase().contains("nvidia"));
    if !is_nvidia || !exe.is_file() {
        return;
    }
    let mut profile = command(exe);
    profile.current_dir(root).arg("nvprofile");
    let host = crate::recomp::host();
    if let Some(data) = crate::recomp::data() {
        // (With it the driver's own cache stays where Windows has it, and no folder is made for it.)
        profile.env("LARP_CACHE_DIR", data.join("cache"));
    }
    let Ok(status) = profile.status() else {
        return;
    };
    if status.code() == Some(2) && host.is_some() {
        output.note("NVIDIA driver shader heap profile not applied: it needs administrator approval, which is not asked for under RecompLauncher. Apply it in TEQUILA's own window, on the PC Setup page.");
    } else if status.code() == Some(2) {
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

/// The names the DLSS INT8 package comes with where a player installs it by hand, as its own guide says: Windows then
/// loads it with the program in that folder.
const INT8_PROXIES: [&str; 6] = ["version.dll", "winmm.dll", "dinput8.dll", "dbghelp.dll", "dxgi.dll", "d3d12.dll"];

/// Whether a DLSS INT8 `dlssg_sm86.ini` enables frame generation: `Enabled` in `[General]`,
/// defaulting to enabled when absent (matches `native/crates/tequila-pc/src/render/unlock.rs`).
fn int8_ini_makes(ini: &str) -> bool {
    let mut general = false;
    for line in ini.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if line.starts_with('[') {
            general = line.to_ascii_lowercase().starts_with("[general]");
        } else if general
            && let Some((key, value)) = line.split_once('=')
            && key.trim().eq_ignore_ascii_case("enabled")
        {
            return !value.trim().starts_with('0');
        }
    }
    true
}

/// Such a one in `dirs`, if its settings have it make the frames (they do unless they say `Enabled=0` in `[General]`).
/// It and the MFG Unlocker do not bear each other in one process: the game ends at its start.
fn own_int8(dirs: &[PathBuf]) -> Option<PathBuf> {
    let is_one = |file: &PathBuf| {
        file.is_file() && fs::read(file).is_ok_and(|bytes| bytes.windows(16).any(|at| at == b"DlssgProxy_Name\0"))
    };
    let makes = |file: &PathBuf| {
        let ini = fs::read(file.with_file_name("dlssg_sm86.ini")).unwrap_or_default();
        int8_ini_makes(&String::from_utf8_lossy(&ini))
    };
    dirs.iter().flat_map(|dir| INT8_PROXIES.map(|name| dir.join(name))).find(|file| is_one(file) && makes(file))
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

/// The unlocker of a start that is to have XeMFG ([`xemfg::wanted`]), and the folder with Intel's files for it.
fn xemfg_parts(root: &Path, game_dir: &Path, launch: &config::LaunchOptions, settings: &Values) -> Option<(PathBuf, PathBuf)> {
    if !xemfg::wanted(launch, settings) {
        return None;
    }
    let unlocker = find_mfg_unlocker(root, game_dir, launch).ok()??;
    let xess = xemfg::source(
        &unlocker,
        [root.join("xess"), game_dir.join("bin").join("xess"), root.join("native"), game_dir.join("bin")],
    )?;
    Some((unlocker, xess))
}

/// After a visit to the Runtimes page: Intel's files beside the unlocker are to be the ones just installed. Only for
/// those who switched XeMFG on (`xemfg.rs` says what they do to others); the next start does it as well.
pub fn renew_xemfg_pair(root: &Path, config: &Config) {
    let launch = &config.launch;
    let saved_settings = if config.paths.data_dir.is_absolute() {
        crate::settings::load(&config.paths.data_dir).unwrap_or_default()
    } else {
        Values::new()
    };
    if launch.xemfg_standalone
        && !launch.optiscaler_xefg
        && let Some((unlocker, xess)) = xemfg_parts(root, &config.paths.game_dir, launch, &saved_settings)
        && let Err(error) = xemfg::copy_pair(&unlocker, &xess)
    {
        eprintln!("XeMFG standalone: {error:#}");
    }
}

/// What goes into OptiScaler and what makes the frames in a start: the chosen two, or XeSS where they do not work.
fn optiscaler_pair(config: &Config, route: optiscaler_xefg::Route) -> optiscaler_xefg::Pair {
    let launch = &config.launch;
    optiscaler_xefg::Pair::of(&launch.optiscaler_fg_input, &launch.optiscaler_fg_output, route, crate::hardware::detect().gpu.as_deref())
}

/// Its multiplier: the chosen one, as far as those two go.
fn optiscaler_times(config: &Config, route: optiscaler_xefg::Route) -> u32 {
    let most = optiscaler_pair(config, route).most(route, crate::hardware::detect().gpu.as_deref(), config.launch.optiscaler_f5);
    config.launch.optiscaler_xefg_multiplier.clamp(optiscaler_xefg::MIN_MULTIPLIER, most)
}

/// The files of the OptiScaler mode: v10's, or OptiScaler-F5's where that is chosen. None: something is missing.
fn optiscaler_sources(root: &Path, config: &Config, route: optiscaler_xefg::Route) -> Option<optiscaler_xefg::Sources> {
    let game_dir = &config.paths.game_dir;
    let pair = optiscaler_pair(config, route);
    if !config.launch.optiscaler_f5 {
        return optiscaler_xefg::find_sources(root, game_dir, route, pair);
    }
    let rtx50 = crate::hardware::detect().gpu.is_some_and(|gpu| gpu.contains("RTX 50"));
    optiscaler_xefg::find_f5_sources(root, game_dir, route, rtx50, pair)
}

/// The runtimes a start with OptiScaler needs, as the page names them.
fn optiscaler_needs(config: &Config, route: optiscaler_xefg::Route) -> String {
    let pair = optiscaler_pair(config, route);
    let maker = match pair.output {
        optiscaler_xefg::Output::Xess if pair.direct_xess(route) => ", Intel XeSS",
        optiscaler_xefg::Output::Xess => ", dlssg-to-xefg, Intel XeSS",
        optiscaler_xefg::Output::Dlss => "",
        optiscaler_xefg::Output::Fsr => ", AMD FSR",
    };
    let streamline = if pair.input == optiscaler_xefg::Input::Streamline { ", the complete Streamline runtime" } else { "" };
    if config.launch.optiscaler_f5 {
        format!("OptiScaler-F5{maker}{streamline} and the DLSS 5 Neural Rendering runtime for your card")
    } else {
        format!("OptiScaler{maker}{streamline}, and for AMD/Intel the complete Streamline runtime")
    }
}

/// ANR's own frame generation makes the frames of a start.
fn anr_generates(settings: &Values) -> bool {
    settings.get("frame_generator").map(String::as_str) == Some("anr")
        && matches!(settings.get("frame_generation").map(String::as_str), Some("2x" | "3x" | "4x" | "5x" | "6x"))
}

/// Whether a start leaves OptiScaler out because of ANR: the same question as `anrWithoutOptiscaler` in launcher/src/anr.js.
/// On a GeForce card OptiScaler takes DLSS's generated frames, on others (and on a GeForce if that is chosen) the upscaler's
/// input, and ANR gives it neither.
fn anr_without_optiscaler(config: &Config, settings: &Values, vendor_id: Option<u32>) -> bool {
    let upscales = settings.get("upscaler").map(String::as_str) == Some("anr");
    anr_generates(settings)
        || upscales && optiscaler_xefg::route_for_vendor(vendor_id).is_some_and(|route| !optiscaler_pair(config, route).takes_the_games_frames(route))
}

/// The same with what is saved now.
fn optiscaler_left_out(config: &Config, vendor_id: Option<u32>) -> bool {
    let dir = &config.paths.data_dir;
    dir.is_absolute() && anr_without_optiscaler(config, &crate::settings::load(dir).unwrap_or_default(), vendor_id)
}

/// Synchronizes OptiScaler v10 + `dlssg-to-xefg` + Intel XeSS files and `OptiScaler.ini`.
/// When enabled, installs/updates them in `native/`, cleans the folder above it (where they lay for the classic version, up to 2.0.0-legacy),
/// and cleans any Tequila-marked MFG-Unlocker XeMFG files. When disabled, removes all
/// Tequila-marked OptiScaler files from both directories, and so while ANR leaves it nothing to do. Returns a human-readable warning on failure.
pub fn sync_optiscaler_xefg(root: &Path, config: &Config, vendor_id: Option<u32>) -> Option<String> {
    let native_dir = native::folder(&config.paths.larp_exe).filter(|dir| dir.is_dir());
    let (active_dir, inactive_dir) = (native_dir.as_deref().unwrap_or(root), native_dir.as_ref().map(|_| root));
    if !config.launch.optiscaler_xefg || optiscaler_left_out(config, vendor_id) {
        let mut warnings = Vec::new();
        for dir in [Some(root), native_dir.as_deref()].into_iter().flatten() {
            if let Err(error) = optiscaler_xefg::cleanup(dir) {
                warnings.push(format!("{error:#}"));
            }
        }
        return (!warnings.is_empty()).then(|| warnings.join("; "));
    }
    if let Some(other) = inactive_dir
        && let Err(error) = optiscaler_xefg::cleanup(other)
    {
        eprintln!("OptiScaler XeFG cleanup ({}): {error:#}", other.display());
    }
    let Some(route) = optiscaler_xefg::route_for_vendor(vendor_id) else {
        return Some("OptiScaler XeFG was not activated because the GPU vendor is unsupported or unknown; the launcher will start without its override.".to_owned());
    };
    let Some(sources) = optiscaler_sources(root, config, route) else {
        if let Err(error) = optiscaler_xefg::refresh_ini(active_dir, optiscaler_times(config, route), route) {
            eprintln!("OptiScaler XeFG settings: {error:#}");
        }
        let (output, needs) = (optiscaler_pair(config, route).output.label(), optiscaler_needs(config, route));
        if config.launch.optiscaler_f5 {
            return Some(format!(
                "OptiScaler-F5 with {output} is enabled, but one or more runtimes are missing (install {needs}), or the card is not a GeForce RTX."
            ));
        }
        return Some(format!("OptiScaler with {output} is enabled, but one or more runtimes are missing (install {needs})."));
    };
    if let Err(error) = optiscaler_xefg::install(active_dir, &sources, optiscaler_times(config, route)) {
        return Some(format!("OptiScaler with {} could not be installed: {error:#}", sources.maker.output().label()));
    }
    None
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
    /// Both XeSS frame-generation runtime files are available to the unlocker.
    pub xess_pair: bool,
}

/// The same places a start looks in ([`resolve_mfg_unlocker`]), whether the option is on or not.
pub fn mfg_status(config: &Config) -> MfgStatus {
    let Ok(root) = runtime_dir(&config.paths.larp_exe) else { return MfgStatus::default() };
    let game_dir = &config.paths.game_dir;
    let path = find_mfg_unlocker(&root, game_dir, &config.launch).unwrap_or_default();
    let xess_pair = path
        .as_deref()
        .and_then(|unlocker| {
            xemfg::source(
                unlocker,
                [root.join("xess"), game_dir.join("bin").join("xess"), root.join("native"), game_dir.join("bin")],
            )
        })
        .is_some();
    MfgStatus { found: path.is_some(), path, streamline: streamline_dir(&root, game_dir).is_some(), xess_pair }
}

/// The MFG Unlocker's settings.
const MFG_UI_INI: &str = "RTX40MFG-UI.ini";

/// What they say from our side, and whether that goes over what a player chose: its menu does not open over the game on
/// the first start (its key still opens it), and its guesses at depth and motion for games without DLSS stay out of a
/// game that hands DLSS the real ones.
const MFG_UI_WANTED: &[(&str, &str, &str, bool)] =
    &[("Overlay", "FirstLaunchMenuShown", "1", true), ("SceneFeed", "Enabled", "0", false)];

/// Where the unlocker reads them for a program in `dir`. Since 1.8 it keeps them in a folder of its own, and takes in at
/// its next start what lies beside the program, where earlier versions read them: right for both until there is a folder.
fn mfg_ui_ini(dir: &Path) -> PathBuf {
    let own = dir.join("MFG-Unlocker").join(MFG_UI_INI);
    if own.is_file() { own } else { dir.join(MFG_UI_INI) }
}

/// `text` (an `RTX40MFG-UI.ini`) with [`MFG_UI_WANTED`], or `None` when it already says so.
fn mfg_ui_settled(text: &str) -> Option<String> {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let mut changed = false;
    for &(section, key, value, always) in MFG_UI_WANTED {
        changed |= ini_set(&mut lines, section, key, value, always);
    }
    changed.then(|| lines.join("\r\n") + "\r\n")
}

/// Whether `lines` had to change for `key=value` in `[section]`; without `always` another value stays.
fn ini_set(lines: &mut Vec<String>, section: &str, key: &str, value: &str, always: bool) -> bool {
    let head = format!("[{section}]");
    let line = format!("{key}={value}");
    let (mut inside, mut end) = (false, None);
    for (i, old) in lines.iter_mut().enumerate() {
        let trimmed = old.trim();
        if trimmed.starts_with('[') {
            inside = trimmed.eq_ignore_ascii_case(&head);
            if inside {
                end = Some(i + 1);
            }
            continue;
        }
        if inside && !trimmed.is_empty() {
            end = Some(i + 1);
        }
        if inside
            && let Some((name, now)) = trimmed.split_once('=')
            && name.trim().eq_ignore_ascii_case(key)
        {
            if !always || now.trim() == value {
                return false;
            }
            *old = line;
            return true;
        }
    }
    if let Some(at) = end {
        lines.insert(at, line);
        return true;
    }
    if lines.last().is_some_and(|l| !l.trim().is_empty()) {
        lines.push(String::new());
    }
    lines.extend([head, line]);
    true
}

/// Settles the unlocker's settings for the program that will load it: `tequila.exe`, or the native version's own, which
/// lies in the folder `native`.
fn settle_mfg_ui(dir: &Path) {
    let ini = mfg_ui_ini(dir);
    // (One that is there and cannot be read as text stays as it is.)
    let text = match fs::read_to_string(&ini) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return eprintln!("could not read {}: {error}", ini.display()),
    };
    if let Some(settled) = mfg_ui_settled(&text)
        && let Err(error) = fs::write(&ini, settled)
    {
        eprintln!("could not write {}: {error}", ini.display());
    }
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
    "LARP_ANR_PATH",
    "LARP_STREAMLINE_DIR",
    "LARP_MNK",
    "LARP_MNK_BINDINGS",
    "LARP_OVERLAY_THEME",
    "LARP_XESS_FG",
    "LARP_MFG_UNLOCKER",
    "LARP_XEMFG",
    "LARP_OPTISCALER_XEFG",
    "LARP_OPTISCALER_XEFG_MULT",
    "LARP_OPTISCALER_FG",
    "LARP_FG_CAMERA",
    "LARP_FRAME_CAP",
    "LARP_DISPLAY",
    "LARP_DLSS_PRESET",
    "LARP_DLSS_RR_PRESET",
    "LARP_RR_PRESET",
    "LARP_DLSS_INT8",
    "LARP_DLSS_INT8_DIR",
    "LARP_DLSS_INT8_FG_ENGINE",
    "LARP_OWNED",
    "LARP_RT",
    "LARP_RR_FORCE",
    "LARP_FOG_FILTER",
    "LARP_FORCE_RT",
    "LARP_SUBRENDER_WORKERS",
    "LARP_LAZY_PIPELINES",
    "LARP_PERF_OVERLAY",
    "LARP_HIDE_PIPELINE_BANNER",
    "LARP_ACHIEVEMENTS",
    "LARP_ACHIEVEMENT_SIZE",
    "LARP_ACHIEVEMENT_PLACE",
    "LARP_ACHIEVEMENT_VOLUME",
    "LARP_ULTRAWIDE",
    "LARP_NO_TEARING",
    "LARP_VSYNC",
    "LARP_ASYNC_COMPUTE",
    "LARP_WEATHER_FIX",
    "LARP_STEADY_INDIRECT_LIGHT",
    "LARP_RT_FAR_OBJECTS",
    "LARP_SHADOW_FIX",
    "LARP_PAD_MENU_CHORD",
    "LARP_DS_TRIGGERS",
    "LARP_DS_HAPTICS",
    "LARP_HAPTICS_GAIN_DB",
    "LARP_HAPTICS_LOG",
    "LARP_DS_SPEAKER",
    "LARP_DS_SPEAKER_GAIN_DB",
    "LARP_DS_PHONE_CALLS",
    "LARP_DS_CAR_FEEL",
    "LARP_DS_POLICE_RADIO",
    "LARP_DS_PS5_FEEL",
    "LARP_DS_TRIGGER_STRENGTH",
    "LARP_DS_TRIGGER_STYLE",
    "LARP_DS_ROAD_FEEL",
    "LARP_DS_KNOCKS",
    "LARP_TRIGGER_FULL_AT",
    "LARP_DS_LIGHTBAR",
    "LARP_XBOX_LED",
    "LARP_IMPULSE_TRIGGERS",
    "LARP_MIP_BIAS",
    "LARP_KEPT_MIPS_MB",
    "LARP_TEXTURE_POLICY",
    "LARP_QUAD_PREWARM",
    "LARP_RAIN_BARRIERS",
    "LARP_KILLS_GO_ON",
    "LARP_FSR_FG_MOTION",
    "LARP_RDNA2_BENT_CONES",
    "LARP_RDNA2_NIGHT_SHADOWS",
    "LARP_DSTORAGE_CACHE_GB",
    "TEQUILA_JOURNAL",
    "TEQUILA_JOURNAL_EVERY",
    "TEQUILA_JOURNAL_AREAS",
];

/// The variable of `panel_corner`. Until there was that setting it was the only way to move the overlay, so players have
/// it in Windows or in the Debug tab: it still reaches the game, where it goes before the setting.
const STILL_THE_PLAYERS: &str = "LARP_PANEL_CORNER";

/// A `LARP_*` variable (its name in upper case) the launcher owns: cleared before each launch
/// so a value from an earlier run or the launcher's own environment cannot leak into this one.
/// Any other `LARP_*` variable is a user's diagnostic or tuning override and passes through.
fn is_managed_larp_env(upper_name: &str) -> bool {
    if upper_name == STILL_THE_PLAYERS {
        return false;
    }
    MANAGED_LARP_ENV_KEYS.contains(&upper_name)
        || SETTINGS
            .iter()
            .filter_map(|def| def.env)
            .any(|key| key.eq_ignore_ascii_case(upper_name))
}

/// The Debug tab's text, without what the launcher sets itself.
pub fn debug_vars(text: &str) -> crate::debug_vars::Read {
    crate::debug_vars::read(text, is_managed_larp_env)
}

/// Variables with a row of their own that yield to the Debug tab ([`unless_given`]), so they are not among [`MANAGED_LARP_ENV_KEYS`]:
/// a line a player has there already goes on to count.
const YIELDING: &[&str] = &[
    "LARP_PC_RENDER_HAIR",
    "LARP_RR_WATER",
    "LARP_PC_TURN_SMOOTH",
    "LARP_PC_FG_FILL_GAPS",
    "LARP_MEMORY_GOVERNOR",
    "LARP_PC_GDEFLATE_CACHE",
    "LARP_PC_GDEFLATE_ENCODE",
    "LARP_PC_GDEFLATE_GB",
    "LARP_PC_GDEFLATE_DIR",
    "LARP_PC_SCRIPT_FIXES",
    "LARP_PC_SCRIPT_TIME_FIX",
    "LARP_PC_PREINPUT_PACE",
    "LARP_PC_AMD_AGS",
];

/// Sets an option's variable, for preparation and play alike, unless the player gave it a value in the Debug tab or before the launcher's start.
fn unless_given(child: &mut Command, debug: &[(String, String)], name: &str, value: &str) {
    debug_assert!(YIELDING.contains(&name));
    if crate::debug_vars::given(debug, name).is_none() {
        child.env(name, value);
    }
}

/// The options after EngineHook, for a native Play alone. Each is said both ways: without its variable the native version may turn one on by itself,
/// and here they are off until chosen. `amd`: the card is AMD's. On another one the switch shows as off, and is.
fn enginehook_options(launch: &config::LaunchOptions, amd: bool) -> Vec<(&'static str, &'static str)> {
    let said = |on: bool| if on { "1" } else { "0" };
    let cache = config::gdeflate_cache_gb(&launch.gdeflate_cache_mode);
    let mut all = vec![
        ("LARP_PC_GDEFLATE_CACHE", said(cache.is_some())),
        ("LARP_PC_GDEFLATE_ENCODE", said(cache.is_some())),
        ("LARP_PC_SCRIPT_FIXES", said(launch.script_fixes)),
        ("LARP_PC_SCRIPT_TIME_FIX", said(launch.script_fixes)),
        ("LARP_PC_PREINPUT_PACE", said(launch.preinput_pacing)),
        ("LARP_PC_AMD_AGS", said(launch.amd_ags && amd)),
    ];
    all.extend(cache.map(|gb| ("LARP_PC_GDEFLATE_GB", gb)));
    all
}

/// Those of [`enginehook_options`] that are the Fast-Stream Cache's.
fn fast_stream_options(launch: &config::LaunchOptions) -> impl Iterator<Item = (&'static str, &'static str)> {
    enginehook_options(launch, false).into_iter().filter(|(name, _)| name.starts_with("LARP_PC_GDEFLATE_"))
}

/// The folder the player chose for the Fast-Stream Cache, while that is on.
fn fast_stream_folder_env(child: &mut Command, debug: &[(String, String)], config: &Config) -> Result<()> {
    let dir = &config.paths.fast_stream_dir;
    if config::gdeflate_cache_gb(&config.launch.gdeflate_cache_mode).is_some() && !dir.as_os_str().is_empty() {
        config::validate_path("fastStreamDir", dir)?;
        unless_given(child, debug, "LARP_PC_GDEFLATE_DIR", &dir.to_string_lossy());
    }
    Ok(())
}

/// The Fast-Stream Cache's own folder in the cache folder.
const FAST_STREAM_DIR: &str = "gdeflate";
const FAST_STREAM_OFF: &str = "Turn on Native Mode and the Fast-Stream Cache to pre-build it.";
const FAST_STREAM_CANCELLED: &str = "Pre-build canceled. What was made is kept, and the next one resumes there.";
/// The exit code of a pre-build that was asked to stop (`STOPPED` in `native/`'s `render/gdeflate_prebuild.rs`).
const FAST_STREAM_STOPPED: i32 = 3;
const FAST_STREAM_RUNNING: &str = "TEQUILA is still running. Close it before clearing the Fast-Stream Cache.";

/// What the Fast-Stream Cache holds, and what was deleted of it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct FastStream {
    files: u64,
    bytes: u64,
    /// Whether this is the answer to a clearing.
    cleared: bool,
    removed_files: u64,
    freed_bytes: u64,
    /// Files another program holds, which stay.
    failed_files: u64,
    /// Where it lies, and what is free on that drive.
    folder: PathBuf,
    free_disk_bytes: Option<u64>,
}

/// What the store names its files: `gdeflate-v1.journal`, `gdeflate-v1-000000.data`. Only those are counted and deleted.
const FAST_STREAM_FILE: &str = "gdeflate-v";

impl FastStream {
    /// Counts what the cache keeps in `folder`, after deleting it if asked to. Links stay: what they lead to is not ours.
    fn of(folder: &Path, clear: bool) -> Self {
        let mut found = Self { cleared: clear, ..Self::default() };
        if !fs::symlink_metadata(folder).is_ok_and(|about| about.is_dir()) {
            return found;
        }
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            let Ok(about) = fs::symlink_metadata(&path) else { continue };
            if !about.is_file() || !entry.file_name().to_string_lossy().starts_with(FAST_STREAM_FILE) {
                continue;
            }
            if clear {
                match fs::remove_file(&path) {
                    Ok(()) => {
                        found.removed_files += 1;
                        found.freed_bytes += about.len();
                        continue;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(error) => {
                        eprintln!("launcher: {} could not be deleted: {error}", path.display());
                        found.failed_files += 1;
                    }
                }
            }
            found.files += 1;
            found.bytes += about.len();
        }
        if clear {
            // (Stays where something else lies in it.)
            let _ = fs::remove_dir(folder);
        }
        found
    }
}

const RAW_MOUSE_THREAD: &str = "LARP_MOUSE_RAW_THREAD";

/// TrueKeys reads the mouse itself, and Windows sends its raw movements to one place of a
/// program only: with TrueKeys in the game folder the engine's own raw-mouse thread stays off.
/// A value the player gave the variable (`user_value`) is kept. (As in VODKA's launcher.)
fn apply_truekeys_compat(child: &mut Command, kind: Kind, game_dir: &Path, user_value: Option<&std::ffi::OsStr>) -> bool {
    if kind != Kind::Play
        || user_value.is_some()
        || larp_modman::truekeys::asked() == Some(false)
        || larp_modman::truekeys::stand_in(game_dir).is_none()
    {
        return false;
    }
    child.env(RAW_MOUSE_THREAD, "0");
    true
}

const LANGUAGE: &str = "LARP_LANGUAGE";

/// The language chosen for the launcher is the one of the game's own menu too, unless the player picked another there.
/// A value the player gave the variable (`user_value`) is kept; without a choice the game asks Windows itself.
fn pass_language(child: &mut Command, language: &str, user_value: Option<&std::ffi::OsStr>) {
    if user_value.is_none() && !language.is_empty() {
        child.env(LANGUAGE, language);
    }
}

/// What the native version draws farther or finer than the game does on a console, each with the value that takes it back.
/// `0` for the two texture ones is the rule of before v1.0.0, which leaves the player's Sharper Textures its say (`game` would not).
/// Not here: `LARP_PC_STATIC_ANISO`, which gives pipelines another name and so has them prepared again.
const CONSOLE_DETAIL: [(&str, &str); 10] = [
    ("LARP_MODEL_DETAIL", "0"),
    ("LARP_PEOPLE_DETAIL", "0"),
    ("LARP_TEXTURE_DISTANCE", "0"),
    ("LARP_TEXTURES_AT_SPEED", "0"),
    ("LARP_RT_TREE_DISTANCE", "0"),
    ("LARP_TREE_CHANGE", "0"),
    ("LARP_TREE_FADE", "0"),
    ("LARP_TREE_FAR_FADE", "0"),
    ("LARP_LOD_GRADIENT", "0"),
    ("LARP_FADE_IN", "0"),
];

/// Sets [`CONSOLE_DETAIL`]. The launcher does not own these variables: one the player gave keeps its value.
fn apply_console_detail(child: &mut Command, user_value: impl Fn(&str) -> Option<std::ffi::OsString>) {
    for (name, value) in CONSOLE_DETAIL {
        if user_value(name).is_none() {
            child.env(name, value);
        }
    }
}

/// Leaves out, for this start, a stream budget that a card of less than 10 GiB has no room for: the
/// engine takes the number as it is, in the place of its own limit for such cards, and the pool of the
/// world's textures then crowds out what the picture is drawn with. An imported VODKA
/// profile brings such a number along, chosen for another card or program. More than two thirds of
/// the card is too much, which is the most that limit gives. A card with less than 3.5 GiB of its
/// own may share the PC's memory, and is left alone. The text is for the log.
fn fit_stream_budget(launch: &mut config::LaunchOptions, vram: u64, keep: bool) -> Option<String> {
    const GIB: u64 = 1 << 30;
    // (Windows gives a card of 4 GB a little less than 4 GiB.)
    if keep || !(7 * GIB / 2..10 * GIB).contains(&vram) {
        return None;
    }
    let mib = vram >> 20;
    let asked = launch.stream_budget.filter(|&budget| budget > mib * 2 / 3)?;
    launch.stream_budget = None;
    Some(format!(
        "The stream budget of {asked} MB in launcher-config.json does not fit a card with {mib} MB. This start uses the automatic one (LARP_STREAM_BUDGET_FIT=0 keeps yours)."
    ))
}

/// Applies the shared AMD RX 6000 foliage outline fix (`LARP_KILLS_GO_ON=all`).
/// Adapted from zadyma / mati Classic (GPL-3.0-or-later).
/// When off, `LARP_KILLS_GO_ON` is left unset (not `"0"`) so non-RX-6000 AMD cards keep
/// 0.8's built-in `ByHost` default. `LARP_NO_LIVE_QUADS` is intentionally never set here
/// so non-AMD hosts keep their own live-quads path.
fn configure_amd_foliage(child: &mut Command, enabled: bool) {
    if enabled {
        child.env("LARP_KILLS_GO_ON", "all");
    } else {
        child.env_remove("LARP_KILLS_GO_ON");
    }
}

thread_local! {
    static PREVIEW_DRY_RUN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

struct DryRunGuard(bool);

impl DryRunGuard {
    fn enter() -> Self {
        Self(PREVIEW_DRY_RUN.with(|flag| flag.replace(true)))
    }
}

impl Drop for DryRunGuard {
    fn drop(&mut self) {
        PREVIEW_DRY_RUN.with(|flag| flag.set(self.0));
    }
}

fn is_dry_run() -> bool {
    PREVIEW_DRY_RUN.with(std::cell::Cell::get)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchCommandPreview {
    pub executable: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub formatted: String,
}

fn quote_cli_arg(value: &str) -> String {
    let needs_quotes = value.is_empty()
        || value.bytes().any(|b| {
            b.is_ascii_whitespace()
                || matches!(
                    b,
                    b'"' | b'\'' | b'&' | b'|' | b'<' | b'>' | b'^' | b'%' | b'$' | b'`' | b'(' | b')' | b';'
                )
        });
    if !needs_quotes {
        return value.to_owned();
    }
    // Windows CommandLineToArgvW quoting: backslashes immediately preceding a quote
    // or the closing quote must be doubled so they stay literal.
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in value.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            for _ in 0..(backslashes * 2 + 1) {
                out.push('\\');
            }
            out.push('"');
            backslashes = 0;
        } else {
            for _ in 0..backslashes {
                out.push('\\');
            }
            backslashes = 0;
            if ch == '\r' || ch == '\n' {
                out.push(' ');
            } else {
                out.push(ch);
            }
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

/// Builds a side-effect-free preview of the exact executable, CLI arguments, and sorted `LARP_*`
/// environment variables that Play would spawn with the supplied configuration.
pub fn preview_launch_command(config: &Config, base: &Path) -> Result<LaunchCommandPreview> {
    config.validate()?;
    let root = runtime_dir(&config.paths.larp_exe)?;
    let _dry_run = DryRunGuard::enter();
    let mut cmd = prepare_command(config, &root, Kind::Play)?;
    let debug = debug_vars(&config.launch.debug_vars).active;
    let inherited = crate::debug_vars::given(&debug, "LARP_LOG_FILE").filter(|v| !v.is_empty()).map(PathBuf::from);
    cmd.envs(native::environment(config, &base.join("logs"), inherited));
    let executable = cmd.get_program().to_string_lossy().into_owned();
    let args: Vec<String> = cmd
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    // Deduplicate case-insensitively (matching Windows env semantics) while sorting canonically.
    let mut env_map = std::collections::BTreeMap::<String, (String, String)>::new();
    for (key, value) in cmd.get_envs() {
        let name = key.to_string_lossy().into_owned();
        let upper = name.to_ascii_uppercase();
        if !upper.starts_with("LARP_") {
            continue;
        }
        match value {
            Some(val) => {
                env_map.insert(upper, (name, val.to_string_lossy().into_owned()));
            }
            None => {
                env_map.remove(&upper);
            }
        }
    }
    let env: Vec<(String, String)> = env_map.into_values().collect();
    let mut lines = Vec::with_capacity(env.len() + 4);
    for (k, v) in &env {
        let clean_v = v.replace(['\r', '\n'], " ");
        lines.push(format!("{k}={clean_v}"));
    }
    if !lines.is_empty() {
        lines.push(String::new());
    }
    let mut cmdline = quote_cli_arg(&executable);
    for arg in &args {
        cmdline.push(' ');
        cmdline.push_str(&quote_cli_arg(arg));
    }
    lines.push(cmdline);
    Ok(LaunchCommandPreview {
        executable,
        args,
        env,
        formatted: lines.join("\n"),
    })
}

/// (The game starts without it as well, with what it can read.)
fn as_utf8(file: &Path) {
    if let Err(error) = crate::settings::keep_as_utf8(file) {
        eprintln!("launcher: {} stays in its encoding: {error:#}", file.display());
    }
}

fn prepare_command(config: &Config, root: &Path, kind: Kind) -> Result<Command> {
    let dry_run = is_dry_run();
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
    // The Debug tab's variables come as if they had been set before the start: as those, none is the launcher's own.
    let debug = debug_vars(&config.launch.debug_vars).active;
    child.envs(debug.iter().map(|(name, value)| (name, value)));
    child.env("LARP_LOG", "info").env("NO_COLOR", "1");
    if let Some(data) = crate::recomp::data() {
        child.env(crate::recomp::USER_DIR_ENV, data);
    }
    if kind == Kind::Play && !dry_run {crate::mods::library::prepare(&mut child,root)?;}
    if kind == Kind::Profile {
        return Ok(child);
    }

    // Off is not "0": that would no longer find memory that Windows keeps off the card either.
    if !config.launch.memory_governor {
        unless_given(&mut child, &debug, "LARP_MEMORY_GOVERNOR", "watch");
    }

    config::validate_path("gameDir", &paths.game_dir)?;
    config::validate_path("cacheDir", &paths.cache_dir)?;

    if !dry_run {
        fs::create_dir_all(&paths.cache_dir).context("Creating the shader cache directory")?;
        if paths.data_dir.is_absolute() {
            as_utf8(&crate::settings::path(&paths.data_dir));
        }
    }
    child
        .env("LARP_GAME_DIR", &paths.game_dir)
        .env("LARP_CACHE_DIR", &paths.cache_dir);
    // Off is not "0": unset is the pacing with an end to waiting, "0" the older one without.
    if config.launch.smooth_turns {
        unless_given(&mut child, &debug, "LARP_PC_TURN_SMOOTH", "1");
    }
    if kind == Kind::Play && config.launch.fg_fill_gaps {
        unless_given(&mut child, &debug, "LARP_PC_FG_FILL_GAPS", "1");
    }

    let launch = &config.launch;
    if paths.data_dir.is_absolute() {
        // Preparation reads the same settings.ini (including postfx_strips) as Play.
        child.env("LARP_DATA_DIR", &paths.data_dir);
    }
    if launch.rr_water {
        unless_given(&mut child, &debug, "LARP_RR_WATER", "1");
    }

    // Both pack preparation and Play must see the same translation settings for cache invalidation.
    configure_amd_foliage(&mut child, launch.amd_foliage_fix);
    // On by itself. The pack holds two more programs for it, so preparation has to hear of "off" as well.
    if !launch.fine_hair {
        unless_given(&mut child, &debug, "LARP_PC_RENDER_HAIR", "0");
    }
    if kind == Kind::PrebuildFastStream {
        ensure!(config::gdeflate_cache_gb(&launch.gdeflate_cache_mode).is_some(), FAST_STREAM_OFF);
        // The size and the folder are those Play has, where the Debug tab has others too.
        for (name, value) in fast_stream_options(launch) {
            unless_given(&mut child, &debug, name, value);
        }
        fast_stream_folder_env(&mut child, &debug, config)?;
        // (It refuses where mods change the textures, and so has to know of those Play leaves out.)
        crate::mods::library::leave_out(&mut child, root);
        return Ok(child);
    }
    if kind == Kind::Shaders {
        child
            .env("LARP_ENGINE", config::ENGINE_NATIVE)
            .env("LARP_OVERLAY_THEME", overlay_theme_env(&config.theme))
            .env("LARP_STEADY_INDIRECT_LIGHT", if launch.steady_light { "1" } else { "0" });
        if launch.water_sparkles {
            child.env("LARP_ASYNC_COMPUTE", "0");
        }
        if !launch.rdna2_shadow_fix {
            child
                .env("LARP_RDNA2_BENT_CONES", "0")
                .env("LARP_RDNA2_NIGHT_SHADOWS", "0");
        }
        return Ok(child);
    }
    if dry_run {
        config::validate_path("dataDir", &paths.data_dir)?;
    } else {
        config::data_dir(&paths.data_dir)?;
    }
    config::validate_path("bindings", &paths.bindings)?;
    let bindings_file = if !paths.bindings.as_os_str().is_empty() {
        Some(paths.bindings.clone())
    } else {
        let candidate = paths.game_dir.join("bindings.ini");
        let in_game = crate::recomp::data().is_none();
        if in_game && candidate.is_file() {
            Some(candidate)
        } else if in_game
            && !dry_run
            && crate::bindings::save(&candidate, crate::bindings::Bindings::default()).is_ok()
        {
            Some(candidate)
        } else {
            let fallback = paths.data_dir.join("bindings.ini");
            if fallback.is_file()
                || (!dry_run
                    && crate::bindings::save(&fallback, crate::bindings::Bindings::default())
                        .is_ok())
            {
                Some(fallback)
            } else {
                None
            }
        }
    };
    // (Without a file the game would look beside its own program, in `native`.)
    let bindings = bindings_file.unwrap_or_else(|| root.join("bindings.ini"));
    if !dry_run {
        as_utf8(&bindings);
    }
    child.env("LARP_MNK_BINDINGS", bindings);
    child.env("LARP_OVERLAY_THEME", overlay_theme_env(&config.theme));
    pass_language(&mut child, &config.language, crate::debug_vars::given(&debug, LANGUAGE).as_deref());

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
        .env("LARP_XESS_PATH", &xess_dir)
        .env("LARP_ANR_PATH", root.join("anr"));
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
    // ANR's own frame generation: no unlocker and no XeMFG beside it, as with XeSS's.
    let anr_fg = anr_generates(&saved_settings);
    let dirs_for_mfg = || {
        let mut dirs = vec![root.to_owned()];
        dirs.extend(native::folder(&paths.larp_exe).filter(|f| f.is_dir()));
        dirs
    };
    let clean_xemfg = || {
        let unlocker = find_mfg_unlocker(root, &paths.game_dir, launch).ok().flatten();
        xemfg::cleanup(&dirs_for_mfg(), unlocker.as_deref());
    };
    if launch.optiscaler_xefg && !anr_without_optiscaler(config, &saved_settings, crate::hardware::detect().vendor_id) {
        // Strict mutual exclusion: OptiScaler + dlssg-to-xefg completely suppresses MFG-Unlocker and XeMFG standalone.
        if kind == Kind::Play {
            let vendor_id = crate::hardware::detect().vendor_id;
            let route = optiscaler_xefg::route_for_vendor(vendor_id);
            let optiscaler_ready = if dry_run {
                route
                    .and_then(|route| optiscaler_sources(root, config, route))
                    .is_some()
            } else {
                clean_xemfg();
                match sync_optiscaler_xefg(root, config, vendor_id) {
                    Some(warning) => {
                        eprintln!("OptiScaler XeFG: {warning}");
                        false
                    }
                    None => true,
                }
            };
            if let Some(route) = route.filter(|_| optiscaler_ready) {
                let pair = optiscaler_pair(config, route);
                // (An engine from before `LARP_OPTISCALER_FG` does not read it: it only names the maker.)
                child
                    .env("LARP_OPTISCALER_XEFG", "1")
                    .env("LARP_OPTISCALER_XEFG_MULT", optiscaler_times(config, route).to_string())
                    .env("LARP_OPTISCALER_FG", pair.output.name());
                if launch.optiscaler_f5 {
                    // (One Neural Rendering at a time: the engine's own stays off for this start, whatever its setting says.)
                    child.env("LARP_NEURAL_RENDERING", "0");
                }
                let games_frames = pair.takes_the_games_frames(route);
                if !route.engine_streamline() || !games_frames {
                    child.env("LARP_NATIVE_STREAMLINE", "0");
                }
                if route == optiscaler_xefg::Route::NvidiaNative && !games_frames {
                    // (OptiScaler makes them from what the upscaler gets. The game's own, still on in its settings, would be a second time.)
                    child.env("LARP_FRAME_GENERATION", "off");
                }
            }
        }
    } else {
        // Off means off: nothing inherited may turn it on again.
        child.env_remove("LARP_OPTISCALER_XEFG").env_remove("LARP_OPTISCALER_FG");
        if kind == Kind::Play
            && !dry_run
            && let Some(warning) = sync_optiscaler_xefg(root, config, crate::hardware::detect().vendor_id)
        {
            eprintln!("OptiScaler XeFG cleanup: {warning}");
        }
        if let Some(mult) = xess_fg_mult {
            if kind == Kind::Play {
                if !dry_run {
                    clean_xemfg();
                }
                child.env("LARP_XESS_FG", mult);
            }
        } else if anr_fg {
            if kind == Kind::Play && !dry_run {
                clean_xemfg();
            }
        } else {
            // (XeMFG does without Streamline: an AMD or Intel card has no use for it.)
            let xemfg_parts = xemfg_parts(root, &paths.game_dir, launch, &saved_settings);
            match resolve_mfg_unlocker(root, &paths.game_dir, launch, streamline_dir.is_some() || xemfg_parts.is_some()) {
                Ok(Some(mfg)) => {
                    child.env("LARP_MFG_UNLOCKER", &mfg);
                    if kind == Kind::Play {
                        if dry_run {
                            if xemfg_parts.is_some() {
                                child.env("LARP_XEMFG", "1");
                            }
                        } else {
                            let dirs = dirs_for_mfg();
                            for dir in &dirs {
                                settle_mfg_ui(dir);
                            }
                            let xess = xemfg_parts.as_ref().map(|(_, xess)| xess.as_path());
                            if xemfg::settle(&dirs, &mfg, xess, xemfg::multiplier(&saved_settings)) {
                                child.env("LARP_XEMFG", "1");
                            }
                        }
                    }
                }
                Ok(None) => {
                    if kind == Kind::Play && !dry_run {
                        clean_xemfg();
                    }
                }
                Err(error) if kind == Kind::Play => return Err(error),
                _ => {}
            }
        }
    }
    // (The variable would win over a Resolution chosen in the game's menu, which settings.ini keeps: Auto leaves that one alone.)
    let in_file = paths.data_dir.is_absolute() && crate::settings::chosen_resolution(&paths.data_dir).is_ok_and(|size| size.is_some());
    let auto = crate::hardware::auto_size(launch, crate::hardware::current_display(launch)).filter(|_| !in_file);
    if let Some(size) = auto.as_ref().or(Some(&launch.resolution)).filter(|size| *size != DEFAULT) {
        let resolution = SETTINGS.iter().find(|def| def.key == "resolution").unwrap();
        child.env(resolution.env.unwrap(), size);
    }
    if let Some(size) = &auto {
        eprintln!("launcher: Resolution Auto: {size}, by the screen");
    }
    if launch.dlss_preset != DEFAULT {
        child.env("LARP_DLSS_PRESET", &launch.dlss_preset);
    }
    if launch.rr_preset != DEFAULT {
        child.env("LARP_DLSS_RR_PRESET", &launch.rr_preset).env("LARP_RR_PRESET", &launch.rr_preset);
    }
    if launch.dlss_int8 != "off" && !launch.optiscaler_xefg {
        let dir = resolve_runtime_dir(root, &paths.game_dir, "dlss-int8", "dlssg_sm86.dll")
            .unwrap_or_else(|| root.join("dlss-int8"));
        child
            .env("LARP_DLSS_INT8", &launch.dlss_int8)
            .env("LARP_DLSS_INT8_DIR", dir);
        // (With XeSS's own frame generation chosen the package makes none.)
        if launch.dlss_int8_fg_engine != config::FG_ENGINE_DLSS && xess_fg_mult.is_none() && !anr_fg {
            child.env("LARP_DLSS_INT8_FG_ENGINE", &launch.dlss_int8_fg_engine);
        }
    }
    child
        .env("LARP_RT", "hardware")
        .env("LARP_MIP_BIAS", launch.mip_bias_value());
    if launch.rr_force {
        child.env("LARP_RR_FORCE", "1");
    }
    // Off is not "0": the game leaves out what a Resolution it does not list (3440x1440) needs then.
    if launch.ultrawide {
        child.env("LARP_ULTRAWIDE", "1");
    }
    child.env("LARP_ENGINE", config::ENGINE_NATIVE);
    // Off is "0", over an older choice in its F1 menu; never switched here, that menu decides.
    if launch.fog_filter != DEFAULT {
        child.env("LARP_FOG_FILTER", if launch.fog_filter == "on" { "1" } else { "0" });
    }
    // Unset, the game's own camera.
    if launch.fg_camera == config::FG_CAMERA_PROJECTION {
        child.env("LARP_FG_CAMERA", &launch.fg_camera);
    }
    // Unset, only the game's own frames are capped.
    if launch.frame_cap != config::FRAME_CAP_OFF {
        child.env("LARP_FRAME_CAP", &launch.frame_cap);
    }
    launch.journal.sets(&mut child, &debug);
    if launch.display != DEFAULT {
        child.env("LARP_DISPLAY", &launch.display);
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
                let values = crate::cpu_profile::for_card(values, crate::settings::amd_gpu());
                if !dry_run {
                    eprintln!(
                        "launcher: CPU profile {}: {}",
                        launch.cpu_profile,
                        crate::cpu_profile::describe(values)
                    );
                }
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
            "LARP_PERF_OVERLAY",
            if launch.perf_overlay { "1" } else { "0" },
        );
    if launch.hide_pipeline_banner {
        child.env("LARP_HIDE_PIPELINE_BANNER", "1");
    }
    if launch.sharp_shadows {
        child.env("LARP_SHADOW_FIX", "1");
    }
    // Off is not "0": the menu's own switch keeps its say.
    if launch.trophies {
        child.env("LARP_ACHIEVEMENTS", "1");
        // Unset, the first of each.
        if launch.trophy_size != config::TROPHY_SIZES[0] {
            child.env("LARP_ACHIEVEMENT_SIZE", &launch.trophy_size);
        }
        if launch.trophy_place != config::TROPHY_PLACES[0] {
            child.env("LARP_ACHIEVEMENT_PLACE", &launch.trophy_place);
        }
        if let Some(volume) = config::trophy_volume(&launch.trophy_volume).filter(|&volume| volume != 50) {
            child.env("LARP_ACHIEVEMENT_VOLUME", volume.to_string());
        }
    }
    // On is not "1": bindings.ini and the F1 menu keep their say.
    if !launch.keyboard_mouse {
        child.env("LARP_MNK", "0");
    }
    if apply_truekeys_compat(&mut child, kind, &paths.game_dir, crate::debug_vars::given(&debug, RAW_MOUSE_THREAD).as_deref())
        && !dry_run
    {
        eprintln!("launcher: TrueKeys found in the game folder; Tequila's raw-mouse thread stays off");
    }
    if !launch.allow_tearing {
        child.env("LARP_NO_TEARING", "1");
    }
    if launch.vsync {
        child.env("LARP_VSYNC", "1");
    }
    // Apply after resolving the CPU profile. Keep the saved async preference intact.
    let async_compute = async_compute && !launch.water_sparkles;
    if !async_compute {
        child.env("LARP_ASYNC_COMPUTE", "0");
    }
    // Set both ways: the engine's weather fix is on when the variable is unset,
    // so turning it off in the launcher must reach the engine as `0`.
    child.env("LARP_WEATHER_FIX", if launch.weather_fix { "1" } else { "0" });
    {
        child
            .env("LARP_STEADY_INDIRECT_LIGHT", if launch.steady_light { "1" } else { "0" })
            .env("LARP_RT_FAR_OBJECTS", if launch.rt_far_objects { "1" } else { "0" });
        if launch.console_detail {
            apply_console_detail(&mut child, |name| crate::debug_vars::given(&debug, name));
        }
        for (name, value) in enginehook_options(launch, settings::amd_gpu()) {
            unless_given(&mut child, &debug, name, value);
        }
        fast_stream_folder_env(&mut child, &debug, config)?;
        if launch.fsr_fg_motion {
            child.env("LARP_FSR_FG_MOTION", "1");
        }
        if !launch.rdna2_shadow_fix {
            child
                .env("LARP_RDNA2_BENT_CONES", "0")
                .env("LARP_RDNA2_NIGHT_SHADOWS", "0");
        }
    }
    // DualSense: left unset when on, so they turn on only while a PlayStation
    // pad is connected (`1` would force the PS5 rumble curve on Xbox pads too).
    if !launch.ds_triggers {
        child.env("LARP_DS_TRIGGERS", "0");
    }
    if !launch.ds_haptics {
        child.env("LARP_DS_HAPTICS", "0");
    }
    child.env(
        "LARP_DS_SPEAKER",
        match launch.ds_speaker.as_str() {
            "all" => "1",
            "police" => "police",
            _ => "0",
        },
    );
    // (Without it the voices stay on the main output.)
    if launch.ds_phone_calls && launch.ds_speaker == "all" {
        child.env("LARP_DS_PHONE_CALLS", "1");
    }
    // (It goes by the adaptive triggers.)
    if launch.ds_car_feel && launch.ds_triggers {
        child.env("LARP_DS_CAR_FEEL", "1");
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
    // (Both are on in the engine unless it is told otherwise.)
    if matches!(launch.ds_road_feel.as_str(), "off" | "strong") {
        child.env("LARP_DS_ROAD_FEEL", &launch.ds_road_feel);
    }
    if !launch.ds_knocks {
        child.env("LARP_DS_KNOCKS", "0");
    }
    if launch.ds_trigger_style == "ps5" {
        child.env("LARP_DS_TRIGGER_STYLE", "ps5");
    }
    let full_at = [&launch.trigger_full_left, &launch.trigger_full_right].map(|at| at.parse::<u8>().map_or(100, |at| at.clamp(20, 100)));
    if full_at != [100; 2] {
        child.env("LARP_TRIGGER_FULL_AT", format!("{},{}", full_at[0], full_at[1]));
    }
    if launch.ds_lightbar != "dynamic" && !launch.ds_lightbar.is_empty() {
        child.env("LARP_DS_LIGHTBAR", &launch.ds_lightbar);
    }
    if launch.xbox_led != "auto" && !launch.xbox_led.is_empty() {
        child.env("LARP_XBOX_LED", &launch.xbox_led);
    }
    if !launch.xbox_triggers {
        child.env("LARP_IMPULSE_TRIGGERS", "0");
    }
    if let Some(kept) = launch.kept_mips_mb {
        child.env("LARP_KEPT_MIPS_MB", kept.to_string());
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
    /// The process has ended and Windows cannot remove it ([`native::Leaves`]).
    stuck: bool,
    unknown_prepare: bool,
    /// The first Rust panic VK printed (`panicked at <file>:<line>`), if any.
    panic: Option<String>,
    /// VK's own crash report lines (`larp: unhandled exception …` and the
    /// `title said:` lines after it), when the run ended on a fault.
    fault: Vec<String>,
    /// Only the terminal host D3D12 failure from this process.
    removal_reason: Option<u32>,
    /// The native version's word for a lost graphics device, which names no code.
    lost: bool,
    /// Why the native game says it cannot start.
    cannot: Option<String>,
    /// The error `tequila.exe` ended with (`Error: …`, its last line of that kind).
    error: Option<String>,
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
    error: Option<String>,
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
        // `tequila.exe` says why it did not start the game.
        if let Some(why) = text.trim().strip_prefix("engine").and_then(|rest| rest.trim_start().strip_prefix(native::NOT_USED)) {
            self.cannot = Some(why.trim().to_owned());
        }
        if let Some(why) = text.strip_prefix("Error: ").map(str::trim).filter(|why| !why.is_empty()) {
            self.error = Some(why.to_owned());
        }
        self.unknown_prepare |= (lower.contains("prepare-shaders") || lower.contains("prebuild-fast-stream") || lower.contains("--prepare-mode") || lower.contains("--native"))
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
            stuck: false,
            unknown_prepare: self.unknown_prepare,
            panic: self.panic,
            fault: self.fault,
            removal_reason: self.removal_reason,
            lost: self.lost,
            cannot: self.cannot,
            error: self.error,
        }
    }
}

/// New lines of the native game's log. The game may start itself again, with a log of its own.
struct Tail {
    first: PathBuf,
    path: PathBuf,
    /// Kept open: a virus scanner looks at a file that has changed each time it is opened.
    file: Option<File>,
    at: u64,
    rest: Vec<u8>,
    /// When the folder was last looked through for another log.
    looked: Option<Instant>,
}

impl Tail {
    fn of(first: &Path) -> Self {
        Self { first: first.to_owned(), path: first.to_owned(), file: None, at: 0, rest: Vec::new(), looked: None }
    }

    /// All there is, also in the log of a game that began anew.
    fn lines(&mut self) -> Vec<Line> {
        self.looked = None;
        self.lines_in_play()
    }

    /// The same, but another log is looked for only every [`OTHER_LOG_PACE`].
    fn lines_in_play(&mut self) -> Vec<Line> {
        let mut lines = self.more();
        if lines.is_empty() && self.looked.is_none_or(|at| at.elapsed() >= OTHER_LOG_PACE) {
            self.looked = Some(Instant::now());
            // (Opened anew the next time: the file may be another one under the same name.)
            self.file = None;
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
        if self.file.is_none() {
            self.file = File::open(&self.path).ok();
        }
        let Some(mut file) = self.file.as_ref() else { return Vec::new() };
        let mut new = Vec::new();
        let read = file.seek(SeekFrom::Start(self.at)).and_then(|_| file.take(1 << 20).read_to_end(&mut new));
        if read.is_err() {
            self.file = None;
        }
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
    /// How the last native game ended, while `tequila.exe` was still there.
    ended: Option<ExitStatus>,
    /// How it ended, when Windows cannot remove it.
    stuck: Option<ExitStatus>,
}

impl Follow {
    fn of(config: &Config, first: &Command) -> Option<Self> {
        let folder = native::folder(&config.paths.larp_exe)?;
        let log = first
            .get_envs()
            .find(|(key, _)| *key == "LARP_LOG_FILE")
            .and_then(|(_, value)| value.map(Into::into))
            .or_else(|| std::env::var_os("LARP_LOG_FILE"))?;
        let log = native::log_beside(Path::new(&log));
        Some(Self { folder, tail: Tail::of(&log), findings: Findings::default(), looked: None, ended: None, stuck: None })
    }

    /// New lines of the native game's log.
    fn read(&mut self) -> Vec<Line> {
        // (Of a game that has ended nothing may be missed.)
        let lines = if self.ended.is_some() { self.tail.lines() } else { self.tail.lines_in_play() };
        for line in &lines {
            self.findings.read_native(&line.text);
        }
        lines
    }
}

/// `lines` as `launcher.log` has them.
fn log_text(lines: &[Line]) -> String {
    let mut text = String::with_capacity(lines.iter().map(|line| line.source.len() + line.text.len() + 4).sum());
    for line in lines {
        text.extend(["[", line.source, "] ", &line.text, "\n"]);
    }
    text
}

struct Output {
    app: AppHandle,
    log: File,
    status: Status,
    /// A game is there, not only what is made before it.
    game_pid: Option<u32>,
    track_playtime: bool,
    launcher_minimized: bool,
    held: Held,
}

impl Output {
    fn message(&mut self, message: impl Into<String>) {
        self.status.game_running = self.status.active && self.game_pid.is_some();
        self.status.message = message.into();
        let _ = self.app.emit("process-status", &self.status);
    }

    fn game_runs(&mut self, pid: u32, message: &str) {
        self.game_pid = Some(pid);
        if self.track_playtime {
            self.app.state::<crate::Launcher>().playtime.begin(&self.app);
        }
        self.message(message);
    }

    fn hand_off_to_game(&mut self) {
        if self.track_playtime && self.game_pid.is_some() {
            self.app
                .state::<crate::Launcher>()
                .playtime
                .checkpoint(&self.app);
        }
        if !self.launcher_minimized
            && let Some(pid) = self.game_pid
            && let Some(window) = self.app.get_webview_window("main")
            && foreground::show_game(pid)
        {
            self.launcher_minimized = window.minimize().is_ok();
        }
    }

    fn game_ended(&mut self) {
        self.game_pid = None;
        if self.track_playtime {
            self.app
                .state::<crate::Launcher>()
                .playtime
                .end(Some(&self.app));
        }
        if self.launcher_minimized
            && let Some(window) = self.app.get_webview_window("main")
        {
            let _ = window.unminimize();
            let _ = window.set_focus();
        }
    }

    fn lines(&mut self, lines: Vec<Line>) {
        if !lines.is_empty() {
            // (One write for all of them: the file has no buffer.)
            let _ = self.log.write_all(log_text(&lines).as_bytes());
        }
        self.held.add(lines);
        self.show();
    }

    /// Gives the page the lines it lacks: at once, or, while a game runs, when the launcher is in front. Each batch
    /// wakes the page, which nobody sees behind a game.
    fn show(&mut self) {
        if !self.held.0.is_empty() && (self.game_pid.is_none() || foreground::is_ours()) {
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
        self.end(false)
    }

    fn end(&self, at_once: bool) -> Result<()> {
        let mut active = self.active.lock().unwrap();
        if active.kind.is_some() {
            active.cancelled = true;
            active.stopped.get_or_insert_with(Instant::now);
            let told = active.embed_dir.as_deref().is_some_and(|dir| write_embed_action(dir, "quit").is_ok());
            // It writes down what it has made so far, and ends ([`Runner::stop_overdue`] if it does not).
            if told && !at_once && active.kind == Some(Kind::PrebuildFastStream) {
                return Ok(());
            }
            if let Some(child) = active.child.as_mut()
                && child.try_wait()?.is_none()
                && native::left(child).is_none()
            {
                let helpers = native::helpers_of(child.id());
                let killed = child.kill();
                for helper in helpers {
                    let _ = helper.stop();
                }
                // (It may have ended by itself in between.)
                if native::left(child).is_none() {
                    killed.context("Stopping tequila.exe")?;
                }
            }
            // (The native game sees that `tequila.exe` is gone, saves and ends: `Runner::follow` waits for that.)
        }
        Ok(())
    }

    /// Stops a `tequila.exe` that was asked to end and is still there after [`native::ENDS_WITHIN`]. Whether it was.
    fn stop_overdue(&self) -> Result<bool> {
        let mut active = self.active.lock().unwrap();
        // (What a pre-build has waiting to be written, a slow drive takes minutes for.)
        let patience = if active.kind == Some(Kind::PrebuildFastStream) { 6 * native::ENDS_WITHIN } else { native::ENDS_WITHIN };
        if active.child.is_none() || active.stopped.is_none_or(|at| at.elapsed() <= patience) {
            return Ok(false);
        }
        // (The native game has its time to save from here on.)
        active.stopped = None;
        drop(active);
        self.end(true).map(|()| true)
    }

    /// Sends "play" (Play now) or "quit" (Cancel) to an active embedded native preparation stage.
    pub fn native_progress_action(&self, action: &str) -> Result<()> {
        ensure!(matches!(action, "play" | "quit"), "Unknown native preparation action");
        let mut active = self.active.lock().unwrap();
        let dir = active
            .embed_dir
            .clone()
            .context("No native preparation is active")?;
        ensure!(action != "play" || active.kind == Some(Kind::Play), "Only Play can skip preparation");
        write_embed_action(&dir, action)?;
        if action == "quit" {
            active.cancelled = true;
            active.stopped.get_or_insert_with(Instant::now);
        }
        Ok(())
    }

    pub fn last_launch_env(&self) -> Vec<(String, String)> {
        self.last_env.lock().unwrap().clone()
    }

    /// Measures or clears the Fast-Stream Cache beside the page, which gets the answer as `fast-stream-cache`.
    fn fast_stream(&self, app: AppHandle, config: &Config, kind: Kind) -> Result<()> {
        if !config.paths.fast_stream_dir.as_os_str().is_empty() {
            config::validate_path("fastStreamDir", &config.paths.fast_stream_dir)?;
        } else {
            config::validate_path("cacheDir", &config.paths.cache_dir)?;
        }
        let folder = config::fast_stream_folder(&config.paths);
        let clear = kind == Kind::ClearFastStream;
        if clear {
            let mut active = self.active.lock().unwrap();
            ensure!(active.kind.is_none(), "An operation is already running");
            native::none_runs()?;
            // (Also a game that this launcher did not start.)
            ensure!(crate::game_state::sample(None, None).is_none(), FAST_STREAM_RUNNING);
            // Nothing is started until it is done.
            *active = Active { kind: Some(kind), ..Active::default() };
        }
        let runner = self.clone();
        let started = thread::Builder::new().name("fast-stream-cache".into()).spawn(move || {
            let found = FastStream { free_disk_bytes: native::free(&folder), ..FastStream::of(&folder, clear) };
            let found = FastStream { folder, ..found };
            if clear {
                *runner.active.lock().unwrap() = Active::default();
            }
            let _ = app.emit("fast-stream-cache", found);
        });
        if started.is_err() && clear {
            *self.active.lock().unwrap() = Active::default();
        }
        started.map(|_| ()).context("Looking at the Fast-Stream Cache")
    }

    pub fn start(
        &self,
        app: AppHandle,
        base: &Path,
        mut config: Config,
        kind: Kind,
        changes: Values,
        benchmark: bool,
        flicker: Option<&crate::flicker_test::Request>,
    ) -> Result<()> {
        if matches!(kind, Kind::FastStreamSize | Kind::ClearFastStream) {
            return self.fast_stream(app, &config, kind);
        }
        // (Here every start of the game comes by: Play, `--play`, and both benchmarks.)
        if kind == Kind::Play {
            crate::test_lock::ensure_open(base)?;
        }
        let mut active = self.active.lock().unwrap();
        ensure!(active.kind.is_none(), "An operation is already running");
        native::none_runs()?;
        // A flicker test is a native start on a copy of the player's data: nothing below sees the real one.
        let flicker = match flicker {
            Some(request) => {
                ensure!(kind == Kind::Play && !benchmark && changes.is_empty(), "Only a start of the game can be Benchmark v2");
                config.validate()?;
                let run = crate::flicker_test::prepare(request, &config.paths.data_dir)?;
                config.paths.data_dir = run.data.clone();
                Some(run)
            }
            None => None,
        };
        let testing = flicker.is_some();
        config.validate()?;
        let root = runtime_dir(&config.paths.larp_exe)?;
        let debug = debug_vars(&config.launch.debug_vars).active;
        let given = |name| crate::debug_vars::given(&debug, name);
        let off = |name| given(name).is_some_and(|v| v.to_string_lossy().trim() == "0");
        let keep_budget = off("LARP_STREAM_BUDGET_FIT");
        let budget_note = if kind == Kind::Play && config.launch.stream_budget.is_some() {
            fit_stream_budget(&mut config.launch, settings::detected_vram(), keep_budget)
        } else {
            None
        };
        if kind == Kind::Play && !changes.is_empty() {
            settings::save(&config.paths.data_dir, &changes)?;
        }
        if kind == Kind::PrebuildFastStream {
            native::none_runs()?;
            // (Also a game that this launcher did not start: it has the store open.)
            ensure!(crate::game_state::sample(None, None).is_none(), native::RUNNING);
        }
        let mut first = prepare_command(&config, &root, kind)?;
        if benchmark {
            ensure!(kind == Kind::Play, "Only a start of the game can be a benchmark");
            crate::benchmark::prepare(&mut first, &root)?;
        }
        if let Some(run) = &flicker {
            crate::flicker_test::apply(&mut first, run);
        }
        let logs = base.join("logs");
        fs::create_dir_all(&logs)?;
        let mut details = false;
        let mut embed_dir: Option<PathBuf> = None;
        if kind == Kind::Play {
            let off = off("LARP_GPU_CRASH_DETAILS");
            let chosen = given("LARP_D3D12_DRED").is_some()
                || first.get_envs().any(|(key, _)| key == "LARP_D3D12_DRED");
            let lost = DEVICE_LOST.swap(false, Ordering::Relaxed);
            details = crash_details(&mut first, lost, off, chosen);
        }
        if matches!(kind, Kind::Play | Kind::Shaders | Kind::PrebuildFastStream) {
            let inherited = given("LARP_LOG_FILE").filter(|v| !v.is_empty()).map(PathBuf::from);
            first.envs(native::environment(&config, &logs, inherited));
            let dir = logs.join("native-embed");
            let _ = fs::create_dir_all(&dir);
            clear_embed_files(&dir);
            // Without a page (`--play`) nothing would show the preparation: the native version opens its own window then.
            if app.webview_windows().is_empty() {
                first.env_remove(NATIVE_EMBED_ENV);
            } else {
                first.env(NATIVE_EMBED_ENV, &dir);
                embed_dir = Some(dir);
            }
            if kind == Kind::Play && details {
                // (What of it costs the native version next to nothing.)
                first.env("LARP_D3D12_DRED", "faults");
            }
        }
        let no_xemfg = kind == Kind::Play && !config.launch.optiscaler_xefg && config.launch.xemfg_standalone && !first.get_envs().any(|(key, value)| key == "LARP_XEMFG" && value.is_some());
        let optiscaler_out = kind == Kind::Play && config.launch.optiscaler_xefg && optiscaler_left_out(&config, crate::hardware::detect().vendor_id);
        let optiscaler_missing = kind == Kind::Play
            && config.launch.optiscaler_xefg
            && !optiscaler_out
            && optiscaler_xefg::route_for_vendor(crate::hardware::detect().vendor_id)
                .is_none_or(|route| optiscaler_sources(&root, &config, route).is_none());
        let optiscaler_with = optiscaler_xefg::route_for_vendor(crate::hardware::detect().vendor_id)
            .filter(|_| kind == Kind::Play && config.launch.optiscaler_xefg && !optiscaler_out)
            .map(|route| (optiscaler_pair(&config, route), optiscaler_times(&config, route), optiscaler_needs(&config, route)));
        let own_int8 = (kind == Kind::Play)
            .then(|| {
                let native = native::folder(&config.paths.larp_exe);
                own_int8(&native.into_iter().chain([root.clone(), root.join("mods")]).collect::<Vec<_>>())
            })
            .flatten();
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
                game_running: false,
                active: true,
                message: String::new(),
                done: None,
                total: None,
                failed: false,
                code: None,
            },
            game_pid: None,
            track_playtime: kind == Kind::Play && !benchmark && !testing,
            launcher_minimized: false,
            held: Held::default(),
        };
        *active = Active {
            kind: Some(kind),
            child: None,
            native: None,
            child_leaves: native::Leaves::default(),
            native_leaves: native::Leaves::default(),
            embed_dir: embed_dir.clone(),
            cancelled: false,
            stopped: None,
        };
        drop(active);
        let embed_stop = Arc::new(AtomicBool::new(false));
        let embed_watcher = embed_dir.clone().and_then(|dir| {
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
            // (These two lines date the session and name its version for a report: a start that fails at once has no
            // line with a time.)
            output.note(format!("Launcher {} ({}) {}", env!("CARGO_PKG_VERSION"), env!("TEQUILA_BUILD_ID"), sessions::stamp_now()));
            output.note(format!("OptiScaler XeFG setting (optiscaler_xefg): {}", if config.launch.optiscaler_xefg { "on" } else { "off" }));
            // A removal that failed while the command was prepared is tried once more, and said where a report has it.
            if kind == Kind::Play
                && !config.launch.optiscaler_xefg
                && !is_dry_run()
                && let Some(warning) = sync_optiscaler_xefg(&root, &config, None)
            {
                output.note(format!("OptiScaler XeFG cleanup: {warning}"));
            }
            if details {
                output.note("The last run lost the graphics device: this start logs what the card was doing (LARP_GPU_CRASH_DETAILS=0 turns this off).");
            }
            if let Some(file) = &own_int8 {
                output.note(format!("DLSS INT8 (sm86) was installed by hand: {}. It makes the frames, and MFG-Unlocker stays out of this start: the two crash together. To use the launcher's own instead, delete that file and turn on DLSS INT8 in Settings.", file.display()));
            }
            if let Some(note) = budget_note {
                output.note(note);
            }
            if no_xemfg {
                output.note("XeMFG is on but not used in this start. It needs Built-in MFG-Unlocker turned on, the MFG-Unlocker and Intel XeSS runtimes, DLSS INT8 off, and FSR, XeSS or ANR Frame Generation off.");
            }
            if optiscaler_out {
                output.note("OptiScaler + dlssg-to-xefg MFG is on but not used in this start: it has no part in ANR's Frame Generation, and on AMD and Intel cards none in ANR's upscaling.");
            }
            if let Some((with, times, _)) = &optiscaler_with {
                output.note(format!("OptiScaler FG Input: {}, FG Output: {} at {times}x", with.input.label(), with.output.label()));
                if with.output.name() != config.launch.optiscaler_fg_output {
                    let chosen = optiscaler_xefg::Output::named(&config.launch.optiscaler_fg_output).unwrap_or_default();
                    output.note(format!("{} was chosen, but it does not work with this card and FG Input.", chosen.label()));
                }
            }
            if optiscaler_missing {
                let needs = optiscaler_with.as_ref().map_or("a GeForce, Radeon or Arc card", |(.., needs)| needs);
                output.note(format!("OptiScaler is enabled, but something it needs is missing: {needs}. Install runtimes in Settings -> Upscaling or Runtimes. MFG-Unlocker stays disabled while this mode is on."));
            }
            let named = if kind == Kind::Play && !benchmark && !testing {
                runner.choose_player(&mut first, &config, &mut output)
            } else {
                Ok(())
            };
            let unlocker = loads_mfg_unlocker(&first);
            let result = named.and_then(|()| runner.run(first, &config, &root, &mut output));
            embed_stop.store(true, Ordering::Relaxed);
            if let Some(handle) = embed_watcher {
                handle.thread().unpark();
                let _ = handle.join();
            }
            if let Some(dir) = &embed_dir {
                clear_embed_files(dir);
            }
            let _ = output.app.emit("native-progress", Option::<NativeProgress>::None);
            output.game_ended();
            if kind == Kind::Play
                && let Ok(report) = &result
                && (report.lost || lost_device(report.removal_reason, report.exit.code()))
            {
                DEVICE_LOST.store(true, Ordering::Relaxed);
            }
            let code = result.as_ref().ok().and_then(|report| report.exit.code());
            output.note(format!("Ended {}{}", sessions::stamp_now(), code.map(|code| format!(" with {:#010x}", code as u32)).unwrap_or_default()));
            let mut active = runner.active.lock().unwrap();
            output.status.active = false;
            let stuck = result.as_ref().is_ok_and(|report| report.stuck);
            if kind==Kind::Play && !benchmark && !testing && !active.cancelled && !stuck {
                if let Err(e)=crate::mods::library::session(&root,result.as_ref().is_ok_and(|r| r.exit.success() && !r.lost)){output.note(format!("Mod Manager: {e}"))}
            }
            let message = if stuck {
                // (Also for who pressed Stop: nothing starts until this is known.)
                output.status.failed = true;
                if let Ok(report) = &result
                    && !active.cancelled
                    && !report.exit.success()
                {
                    // (Why it ended is in the log all the same.)
                    output.note(diagnose_exit(kind, report, &root, &config.paths.data_dir, unlocker));
                }
                native::STUCK.into()
            } else if active.cancelled {
                if kind == Kind::Play {
                    "Game stopped".into()
                } else if kind == Kind::PrebuildFastStream {
                    FAST_STREAM_CANCELLED.into()
                } else {
                    "Operation canceled".into()
                }
            } else {
                match result {
                    Ok(report) if report.exit.success() && benchmark => "Benchmark finished".into(),
                    Ok(report) if report.exit.success() && testing => "Benchmark v2 finished".into(),
                    Ok(report) if report.exit.success() => format!("{} finished", kind.label()),
                    Ok(report) if kind == Kind::PrebuildFastStream && report.exit.code() == Some(FAST_STREAM_STOPPED) => FAST_STREAM_CANCELLED.into(),
                    Ok(report) if kind == Kind::PrebuildFastStream && report.unknown_prepare => {
                        output.status.failed = true;
                        "Pre-building the Fast-Stream Cache requires a newer TEQUILA core (tequila.exe). Update or rebuild tequila.exe.".into()
                    }
                    Ok(report) if kind == Kind::Profile && report.exit.code() == Some(3) => {
                        "NVIDIA shader profile needs no changes".into()
                    }
                    Ok(report) => {
                        output.status.failed = true;
                        // (With an `Error: ` of its own `tequila.exe` says why no game began.)
                        output.status.code = report.exit.code().filter(|&code| code != 1 || report.error.is_none());
                        if kind == Kind::Profile && report.exit.code() == Some(2) {
                            "NVIDIA shader profile requires administrator rights".into()
                        } else if benchmark
                            && let Some(reason) = crate::benchmark::explain_exit(report.exit.code())
                        {
                            reason.into()
                        } else {
                            diagnose_exit(kind, &report, &root, &config.paths.data_dir, unlocker)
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

    /// With more than one player profile, asks whose saves the native version is to play with.
    fn choose_player(&self, first: &mut Command, config: &Config, output: &mut Output) -> Result<()> {
        let named = std::env::var(players::VARIABLE).ok();
        let players = match players::load(&config.paths.data_dir) {
            Ok(players) => players,
            Err(error) => {
                output.note(format!("The player profiles could not be read, the first one plays: {error}"));
                return Ok(());
            }
        };
        if !players::asks(named.as_deref(), &players) {
            return Ok(());
        }
        output.message("Who's playing?");
        match players::ask(&players, &|| self.active.lock().unwrap().cancelled) {
            Ok(Some(player)) => {
                output.note(format!("Player profile: {} ({})", player.name, player.id));
                first.env(players::VARIABLE, &player.id);
                self.last_env.lock().unwrap().push((players::VARIABLE.into(), player.id.clone()));
            }
            Ok(None) => {
                self.active.lock().unwrap().cancelled = true;
                anyhow::bail!("No player was chosen");
            }
            Err(error) => output.note(format!("Could not ask who plays, the first player profile does: {error}")),
        }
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
                ensure_nvprofile(&config.paths.larp_exe, root, output);
            }
            Kind::Shaders => {
                first.arg("prepare-shaders").arg(&config.paths.game_dir);
            }
            Kind::Profile => {
                first.arg("nvprofile");
            }
            Kind::PrebuildFastStream => {
                first.arg("prebuild-fast-stream").arg(&config.paths.game_dir);
            }
            // (Answered by `Runner::fast_stream`, before there is a command.)
            Kind::FastStreamSize | Kind::ClearFastStream => anyhow::bail!("{} starts no program", kind.label()),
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
        Ok(report)
    }

    /// Looks for the native game, once a second, and notes it as what runs.
    fn look(&self, follow: &mut Follow, output: &mut Output) {
        if follow.looked.is_some_and(|at| at.elapsed() < Duration::from_secs(1)) {
            return;
        }
        follow.looked = Some(Instant::now());
        let mut guard = self.active.lock().unwrap();
        let active = &mut *guard;
        if let Some(game) = &active.native {
            follow.stuck = active.native_leaves.stuck(game.pid, game.left(), Instant::now());
            let anew = follow.stuck.filter(|_| native::lives(&follow.folder));
            let Some(ended) = anew.or_else(|| game.ended().ok().flatten()) else { return };
            follow.stuck = None;
            // `tequila.exe` ends now too, or goes on with the game that this one began anew as.
            follow.ended = Some(ended);
            active.native = None;
            output.game_pid = None;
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
            None => return,
        };
        drop(guard);
        output
            .app
            .state::<crate::Launcher>()
            .discord
            .set_process_state(Some(Kind::Play), Some(pid));
        output.game_runs(pid, "Game running");
    }

    /// Goes on with the native game once `tequila.exe` (which ended with `exit`) is gone, until that ends too.
    fn follow(&self, mut follow: Follow, exit: ExitStatus, output: &mut Output) -> Result<Option<RunReport>> {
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
                self.look(&mut follow, output);
            }
            loop {
                let ended = {
                    let mut guard = self.active.lock().unwrap();
                    let active = &mut *guard;
                    let Some(game) = &active.native else {
                        return Ok(last.map(|last| follow.findings.report(last)));
                    };
                    let stuck = active.native_leaves.stuck(game.pid, game.left(), Instant::now());
                    let anew = stuck.is_some() && native::lives(&follow.folder);
                    if let Some(exit) = stuck.filter(|_| !anew) {
                        active.native = None;
                        drop(guard);
                        output.lines(follow.read());
                        return Ok(Some(RunReport { stuck: true, ..follow.findings.report(exit) }));
                    }
                    let ended = if anew { stuck } else { game.ended().context("Watching the native game")? };
                    if ended.is_none() && active.stopped.is_some_and(|at| at.elapsed() > native::ENDS_WITHIN) {
                        output.note("The native game did not end by itself and was stopped.");
                        game.stop().context("Stopping the native game")?;
                    }
                    ended
                };
                if let Some(ended) = ended {
                    (last, follow.ended) = (Some(ended), Some(ended));
                    output.game_pid = None;
                    break;
                }
                output.hand_off_to_game();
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
            output.game_runs(child_pid, "Game running");
        } else if output.status.kind == Kind::Profile {
            output.message("Applying NVIDIA shader profile");
        } else if output.status.kind == Kind::PrebuildFastStream {
            output.message("Pre-building the Fast-Stream Cache");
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
        let mut stuck = false;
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
                if matches!(output.status.kind, Kind::Shaders | Kind::PrebuildFastStream) {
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
                self.look(follow, output);
                // (Both write to one console: the game's lines come as they are written.)
                output.lines(follow.read());
                // (`tequila.exe` would wait for the game for good.)
                if follow.stuck.is_some()
                    && let Some(child) = self.active.lock().unwrap().child.as_mut()
                {
                    let _ = child.kill();
                }
            }
            if exit.is_none() {
                output.hand_off_to_game();
                {
                    let mut guard = self.active.lock().unwrap();
                    let active = &mut *guard;
                    let child = active.child.as_mut().unwrap();
                    exit = child.try_wait()?;
                    if exit.is_none() {
                        exit = active.child_leaves.stuck(child_pid, native::left(child), Instant::now());
                        stuck = exit.is_some();
                    }
                }
                if exit.is_some() {
                    exited_at = Some(Instant::now());
                } else {
                    match self.stop_overdue() {
                        Ok(false) => {}
                        Ok(true) => output.note("TEQUILA did not end by itself and was stopped."),
                        Err(error) => output.note(format!("{error:#}")),
                    }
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
        if stuck {
            return Ok(RunReport { stuck, ..findings.report(exit) });
        }
        if let Some(follow) = follow
            && let Some(report) = self.follow(follow, exit, output)?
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

/// Whether this start loads the MFG-Unlocker. The option alone does not tell: XeSS
/// Frame Generation and a missing Streamline leave it out.
fn loads_mfg_unlocker(child: &Command) -> bool {
    child.get_envs().any(|(key, value)| key == "LARP_MFG_UNLOCKER" && value.is_some())
}

/// `unlocker`: [`loads_mfg_unlocker`] of the run, so nobody is told to turn off what was off.
fn diagnose_exit(kind: Kind, report: &RunReport, root: &Path, data_dir: &Path, unlocker: bool) -> String {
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
    if let Some(error) = report.error.as_deref().filter(|_| report.exit.code() == Some(1)) {
        return diagnose_error(kind, error);
    }
    let mut tail = read_recent_crash_tail(root, data_dir);
    for line in &report.fault {
        tail.push('\n');
        tail.push_str(line);
    }
    diagnose_exit_code(kind, report.exit.code(), &tail, unlocker)
}

/// `tequila.exe` ended by itself and said why (exit code 1).
fn diagnose_error(kind: Kind, error: &str) -> String {
    if error.to_ascii_lowercase().contains("0x887e0003") {
        return format!(
            "{} could not start Direct3D 12 (0x887E0003): Microsoft's D3D12Core.dll is missing or another version. Open Runtimes and install Direct3D 12 Agility SDK.",
            kind.label()
        );
    }
    let mut why: String = error.chars().take(400).collect();
    if why.len() < error.len() {
        why.push('…');
    }
    format!("{} stopped: {why}", kind.label())
}

/// VK stopped on an internal error of its own (a Rust panic). Those also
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

fn diagnose_exit_code(kind: Kind, code: Option<i32>, crash_tail: &str, unlocker: bool) -> String {
    diagnose_exit_code_on(crate::pcinfo::wine().is_some(), kind, code, crash_tail, unlocker)
}

/// `wine`: under Wine or Proton there is no pagefile to set; memory is the PC's and its swap (issue 660).
fn diagnose_exit_code_on(wine: bool, kind: Kind, code: Option<i32>, crash_tail: &str, unlocker: bool) -> String {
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
        if wine {
            return "The PC ran out of memory (RAM and swap). Close other programs, or add a larger swap file in Linux, and start again.".into();
        }
        return "Windows ran out of virtual memory / pagefile (os error 1455): Your Windows commit limit was exhausted. Set Windows pagefile to System Managed in PC Setup (with 20+ GB free on your Windows drive), close heavy background apps, and restart Windows.".into();
    }
    match hex {
        0xC000_0005 if kind == Kind::Shaders && wine => {
            "Shader preparation crashed (0xC0000005). Click Prepare Shaders again: finished shaders are kept, so it continues where it stopped. If it keeps crashing, try another Proton version, update your GPU driver, and close other heavy apps.".into()
        }
        0xC000_0005 if kind == Kind::Shaders => {
            "Shader preparation crashed (0xC0000005). Click Prepare Shaders again: finished shaders are kept, so it continues where it stopped. If it keeps crashing, update your GPU driver, set your Windows pagefile to System Managed, and close other heavy apps.".into()
        }
        0xC000_0005 => {
            if lower.contains("+0x2215c35") || lower.contains("+0x23cf683") {
                "The game stopped responding for 30 seconds and ended itself (0xC0000005). Send the report from Open Logs Folder. If it repeats, try turning off Frame Generation and the Steam overlay.".into()
            } else if lower.contains("amdxc64.dll") {
                "Crash (0xC0000005 in AMD shader compiler): Update your AMD Radeon driver, delete the cache folder, and try Series S.".into()
            } else if lower.contains("nvgpucomp64.dll") {
                "Crash (0xC0000005 in NVIDIA shader compiler): Update or roll back your NVIDIA driver and clear the shader cache folder.".into()
            } else if lower.contains("nvwgf2umx.dll") || lower.contains("sl.interposer") || lower.contains("mfgunlocker") {
                let off = if unlocker { "Built-in MFG-Unlocker or Frame Generation" } else { "Frame Generation" };
                format!("Crash (0xC0000005 in NVIDIA / Frame Gen driver): Try turning off {off}, and update your NVIDIA driver.")
            } else if lower.contains("larp-image-") && wine {
                "Crash (0xC0000005 inside game code): Check that there is enough free RAM and swap, and verify your game .rpf files are not corrupted.".into()
            } else if lower.contains("larp-image-") {
                "Crash (0xC0000005 inside game code): Check that your Windows pagefile is System Managed (at least 2x RAM) and verify your game .rpf files are not corrupted.".into()
            } else {
                let first = if unlocker { "Try disabling Built-in MFG-Unlocker in Settings -> Upscaling, ensure" } else { "Ensure" };
                let memory = if wine { "there is enough free RAM and swap" } else { "Windows pagefile is System Managed" };
                format!("Crash (0xC0000005 access violation): {first} {memory}, and check crashes.log in Open Logs Folder.")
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
                let keep = if wine { "make sure there is enough swap" } else { "keep the Windows pagefile System Managed" };
                format!("Game Assertion (0x80000003): the game could not get a block of memory it needed. Lower texture quality or resolution, close other programs, and {keep}.")
            } else if lower.contains("+0x1ce6e13") || lower.contains("+0x29defb1") {
                "Game Assertion (0x80000003): Corrupted or truncated .rpf archive in your game folder. Re-copy your game files.".into()
            } else if lower.contains("+0x56abfa5") {
                "Game Assertion (0x80000003): No graphics memory was left for a ray tracing structure. Close other programs that use the graphics card, or lower Texture Quality or the output resolution.".into()
            } else if lower.contains("+0x2215c35") || lower.contains("+0x23cf683") {
                "The game stopped responding for 30 seconds and ended itself (0x80000003). Send the report from Open Logs Folder. If it repeats, try turning off Frame Generation and the Steam overlay.".into()
            } else {
                "Game Assertion / Breakpoint (0x80000003): Check data\\7952987A\\crashes.log for the +0x offset, or verify your game files.".into()
            }
        }
        0xE06D_7363 => diagnose_cpp_exception(wine, kind, crash_tail, unlocker),
        78 => {
            "Unsupported GPU (exit 78): Your GPU does not support DirectX 12 Hardware Ray Tracing (DXR), which this title requires (RTX 20-series / RX 6000-series or newer).".into()
        }
        1 if kind == Kind::Shaders => {
            "Prepare Shaders ended with exit code 1 (0x00000001). Install runtimes in Runtimes → Install Standard Runtimes, exclude the Tequila folder in Windows Defender, and verify your game path in Setup. You can also click Play directly (check Open Logs Folder for details).".into()
        }
        1 if kind == Kind::Play => {
            "Play ended with exit code 1 (0x00000001). Install runtimes in Runtimes → Install Standard Runtimes, exclude the Tequila folder in Windows Defender, and check Open Logs Folder for the exact error.".into()
        }
        _ => format!("{} ended with exit code {raw} ({hex:#010x})", kind.label()),
    }
}

/// An unhandled C++ exception (0xE06D7363): thrown by the game or by a graphics
/// component (driver, Streamline, frame generation). VK's crash line names
/// what was thrown; it is shown, with a hint for the causes it points to.
fn diagnose_cpp_exception(wine: bool, kind: Kind, crash_tail: &str, unlocker: bool) -> String {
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
        if wine {
            "The PC ran out of memory: add swap in Linux and close other heavy apps."
        } else {
            "Windows ran out of memory: set your pagefile to System Managed and close other heavy apps."
        }
    } else if lower.contains("sl.") || lower.contains("mfgunlocker") || lower.contains("nvngx") {
        if unlocker {
            "It came from DLSS / Frame Generation: turn off Built-in MFG-Unlocker or Frame Generation and update your NVIDIA driver."
        } else {
            "It came from DLSS / Frame Generation: turn off Frame Generation and update your NVIDIA driver."
        }
    } else if !unlocker {
        "Update your GPU driver, try with Frame Generation off, and click Play again. If it keeps happening, report it on GitHub with your logs (Console -> Open Logs Folder)."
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
    fn nvprofile_elevation_quotes_both_shell_and_child_arguments() {
        let root = Path::new(r"C:\User A's games\$test");
        let exe = root.join("tequila.exe");
        let cache = caller_dxcache(|name| (name == "LOCALAPPDATA").then(|| root.as_os_str().to_owned())).unwrap();
        assert_eq!(cache, root.join("larp").join("dxcache"));
        let script = nvprofile_script(&exe, root, Some(&cache));
        assert!(script.contains(&format!("-FilePath {}", ps_single_quote(&exe.to_string_lossy()))));
        assert!(script.contains(&format!("-ArgumentList 'nvprofile', '--dxcache-dir', '\"{}\"'", cache.display().to_string().replace('\'', "''"))));
        assert!(script.contains(r"-WorkingDirectory 'C:\User A''s games\$test' -Verb RunAs -Wait -PassThru -ErrorAction Stop"));
        assert!(nvprofile_script(&exe, root, None).contains("-ArgumentList 'nvprofile' -WorkingDirectory"));
        assert_eq!(caller_dxcache(|_| Some("override".into())), None);
        assert_eq!(caller_dxcache(|_| None), None);
        assert_eq!(caller_dxcache(|name| (name == "LOCALAPPDATA").then(Default::default)), None);
    }

    #[test]
    fn powershell_quoting_doubles_every_quote_that_ends_a_string() {
        assert_eq!(ps_single_quote("plain $x"), "'plain $x'");
        assert_eq!(
            ps_single_quote("a'b\u{2018}c\u{2019}d\u{201a}e\u{201b}f"),
            "'a''b\u{2018}\u{2018}c\u{2019}\u{2019}d\u{201a}\u{201a}e\u{201b}\u{201b}f'"
        );
    }

    #[cfg(windows)]
    #[test]
    fn nvprofile_arguments_survive_windows_powershell_parsing_without_elevation() {
        for root in ["C:\\User A's games\\$test", "C:\\O\u{2019}Connor \u{2018}\u{201a}\u{201b}; exit 7 #\\$test"] {
            check_nvprofile_arguments(Path::new(root));
        }
    }

    #[cfg(windows)]
    fn check_nvprofile_arguments(root: &Path) {
        let cache = root.join("larp").join("dxcache");
        let script = nvprofile_script(&root.join("tequila.exe"), root, Some(&cache));
        // Exercise powershell.exe's real -Command quoting, replacing the launch
        // with a local argument check. No UAC prompt or driver changes.
        let probe = r#"function Test-Args {
            param($FilePath, [string[]]$ArgumentList, $WorkingDirectory, $Verb, [switch]$Wait, [switch]$PassThru, $ErrorAction)
            if ($ArgumentList.Count -ne 3 -or $ArgumentList[0] -ne 'nvprofile' -or
                $ArgumentList[1] -ne '--dxcache-dir' -or $ArgumentList[2] -cne $env:TEST_CACHE_ARG) { exit 9 }
            return @{ExitCode=0}
        }
        "#;
        let script = script.replace("Start-Process", "Test-Args");
        let output = command("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &format!("{probe}{script}")])
            .env("TEST_CACHE_ARG", format!("\"{}\"", cache.display()))
            .output().unwrap();
        assert!(output.status.success(), "{output:?}");
    }

    #[test]
    fn sunset_theme_reaches_the_overlay_as_the_sunset_preset() {
        let env = overlay_theme_env(&config::Theme::default());
        assert!(env.starts_with("sunset;"), "{env}");
        assert!(env.contains("bg=#07142b") && env.contains("accent=#ff74be"), "{env}");
    }

    #[test]
    fn native_preparation_can_cancel_but_cannot_launch_the_game() {
        let dir = tempfile::tempdir().unwrap();
        let runner = Runner::default();
        *runner.active.lock().unwrap() = Active {
            kind: Some(Kind::Shaders),
            embed_dir: Some(dir.path().into()),
            ..Active::default()
        };
        assert!(runner.native_progress_action("play").is_err());
        assert!(!dir.path().join("action.txt").exists());
        runner.native_progress_action("quit").unwrap();
        assert_eq!(fs::read_to_string(dir.path().join("action.txt")).unwrap(), "quit");
        assert!(runner.active.lock().unwrap().cancelled);
    }

    #[cfg(windows)]
    #[test]
    fn a_cancelled_program_that_hangs_is_stopped_after_its_time() {
        let dir = tempfile::tempdir().unwrap();
        let runner = Runner::default();
        let child = command("cmd.exe").arg("/k").stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        *runner.active.lock().unwrap() = Active {
            kind: Some(Kind::Shaders),
            child: Some(child),
            embed_dir: Some(dir.path().into()),
            ..Active::default()
        };
        assert!(!runner.stop_overdue().unwrap(), "nobody asked it to end");
        runner.native_progress_action("quit").unwrap();
        assert!(!runner.stop_overdue().unwrap(), "it has its time");
        let long_ago = Instant::now().checked_sub(native::ENDS_WITHIN + Duration::from_secs(1)).unwrap();
        runner.active.lock().unwrap().stopped = Some(long_ago);
        assert!(runner.stop_overdue().unwrap());
        let mut active = runner.active.lock().unwrap();
        assert!(!active.child.as_mut().unwrap().wait().unwrap().success());
        assert!(active.stopped.unwrap() > long_ago);
    }

    /// As a game whose threads wait in the graphics driver: Windows refuses to end it once more, and says it still runs.
    #[cfg(windows)]
    #[test]
    fn a_program_that_ended_and_is_still_there_can_be_asked_to_stop_again_and_again() {
        let runner = Runner::default();
        let mut child = command("cmd.exe").arg("/k").stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        let held = native::tests_held::Held::new(child.id());
        child.kill().unwrap();
        held.ended(&child);
        assert!(child.try_wait().unwrap().is_none());
        *runner.active.lock().unwrap() = Active { kind: Some(Kind::Play), child: Some(child), ..Active::default() };
        for _ in 0..3 {
            runner.stop().unwrap();
        }
        let mut active = runner.active.lock().unwrap();
        assert!(active.cancelled);
        let child = active.child.as_mut().unwrap();
        assert!(child.try_wait().unwrap().is_none());
        drop(held);
        child.wait().unwrap();
    }

    #[test]
    fn the_preparation_is_looked_for_seldom_once_the_game_is_played() {
        let (short, long) = (Duration::from_secs(1), EMBED_QUIET);
        assert!(embed_pace(true, true, Duration::ZERO) < Duration::from_millis(200));
        assert!(embed_pace(false, false, short) < Duration::from_secs(1));
        assert!(embed_pace(false, true, short) <= Duration::from_secs(1));
        for seen in [false, true] {
            assert!(embed_pace(false, seen, long) >= Duration::from_secs(5));
        }
    }

    #[test]
    fn a_batch_of_lines_is_logged_as_each_was() {
        let lines = [Line::new("stdout", "one"), Line::new("launcher", ""), Line::new("stderr", "two \u{2022}")];
        assert_eq!(log_text(&lines), "[stdout] one\n[launcher] \n[stderr] two \u{2022}\n");
        assert_eq!(log_text(&[]), "");
    }

    #[test]
    fn preparation_and_play_name_the_native_version() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::write(root.join(GAME_EXE), b"exe").unwrap();
        fs::create_dir_all(&root).unwrap();
        let mut cfg = Config::default();
        cfg.paths.game_dir = root.into();
        cfg.paths.larp_exe = root.join("tequila.exe");
        cfg.paths.cache_dir = root.join("cache");
        cfg.paths.data_dir = root.join("data");
        let engine = |cfg: &Config, kind| {
            let cmd = prepare_command(cfg, root, kind).unwrap();
            cmd.get_envs().find(|(k, _)| *k == "LARP_ENGINE").and_then(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()))
        };
        // (A release that has both would choose by it. The classic version's shaders are not asked for, wherever a profile has them.)
        cfg.paths.shader_replace = root.join("absent-classic-pack");
        for kind in [Kind::Play, Kind::Shaders] {
            assert_eq!(engine(&cfg, kind).as_deref(), Some("native"), "{kind:?}");
        }
        let mut native = prepare_command(&cfg, root, Kind::Play).unwrap();
        native.env("LARP_LOG_FILE", root.join("tequila.log"));
        let follow = Follow::of(&cfg, &native).unwrap();
        assert_eq!(follow.folder, root.join("native"));
        assert_eq!(follow.tail.first, root.join("tequila-native.log"));
    }

    #[cfg(windows)]
    #[test]
    fn a_start_that_is_refused_says_why() {
        let told = |lines: &[&str]| {
            let mut findings = Findings::default();
            lines.iter().for_each(|line| findings.read(line));
            let report = findings.report(command("cmd.exe").args(["/c", "exit 1"]).status().unwrap());
            diagnose_exit(Kind::Play, &report, Path::new("none"), Path::new(""), false)
        };
        let said = told(&["engine         native", "engine         native: not used: no room on drive C:\r"]);
        assert_eq!(said, "The native version cannot start: no room on drive C:");
        assert!(told(&["engine         native"]).contains("exit code 1"), "{}", told(&["engine         native"]));
    }

    /// The controls shown in the launcher should match the variables Native reads.
    #[test]
    fn launch_controls_match_the_variables_native_reads() {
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
            // amdFoliageFix is consumed in the shared shader translator before native/crates runs.
            ("dlssInt8", "LARP_DLSS_INT8"),
            // (Not `shaderReplace`: the launcher names a folder, which native has no use for; it knows the name for `0` alone.)
        ] {
            let shown = controls.contains(&format!("key: '{option}'"));
            let read = sources.contains(&format!("\"{variable}\""));
            assert_eq!(shown, read, "{option} ({variable}): shown {shown}, read by native {read}");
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
        // In play a newer log waits for the next look through the folder; what the same one gets does not.
        let third = temp.path().join("tequila-native-again3.log");
        fs::write(&third, "six\n").unwrap();
        File::options().write(true).open(&third).unwrap().set_modified(later + Duration::from_secs(5)).unwrap();
        assert!(tail.lines_in_play().is_empty());
        File::options().append(true).open(&again).unwrap().write_all(b"five\n").unwrap();
        assert_eq!(text(tail.lines_in_play()), ["five"]);
        File::options().write(true).open(&third).unwrap().set_modified(later + Duration::from_secs(9)).unwrap();
        assert_eq!(text(tail.lines()), ["six"]);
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
        assert!(diagnose_exit(Kind::Play, &report, Path::new("x"), Path::new(""), true).contains("stopped answering"));
        let mut cannot = Findings::default();
        cannot.read_native("ERROR tequila: the game cannot start: no render.pack ");
        let message = diagnose_exit(Kind::Play, &cannot.report(exit), Path::new("x"), Path::new(""), true);
        assert_eq!(message, "The native version cannot start: no render.pack");
        let said = |lines: &[&str]| {
            let mut findings = Findings::default();
            lines.iter().for_each(|line| findings.read(line));
            diagnose_exit(Kind::Play, &findings.report(exit), Path::new("x"), Path::new(""), true)
        };
        assert_eq!(said(&["Error: the first", "Error: no room on the drive"]), "Play stopped: no room on the drive");
        assert!(said(&["Error: The D3D12 SDK version configuration of the host exe is invalid. (0x887E0003)"]).contains("Open Runtimes"));
        assert!(said(&["INFO nothing said", "Error: "]).contains("exit code 1"));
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
            let direct = diagnose_exit_code(Kind::Play, Some(code as i32), "os error 1455", true);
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
        let fail_fast = diagnose_exit_code(Kind::Play, Some(0xc0000409u32 as i32), "", true);
        assert!(!fail_fast.contains("VRAM"));
    }

    #[test]
    fn cpp_exceptions_show_what_was_thrown() {
        let tail = "unhandled exception 0xe06d7363 at KERNELBASE.dll+0xc569a (C++ .J = 0x887e0003 thrown)\ntitle said: D3D12 XDXR Error:";
        let message = diagnose_exit_code(Kind::Play, Some(0xE06D_7363_u32 as i32), tail, true);
        assert!(message.contains("0xE06D7363"), "{message}");
        assert!(message.contains("D3D12 XDXR Error:"), "{message}");
        let message = diagnose_exit_code(Kind::Play, Some(0xE06D_7363_u32 as i32), "", true);
        assert!(message.contains("Update your GPU driver"), "{message}");
        assert!(!message.contains("exit code"), "{message}");
    }

    #[test]
    fn shader_prepare_crashes_get_their_own_advice() {
        let message = diagnose_exit_code(Kind::Shaders, Some(0xC000_0005_u32 as i32), "", true);
        assert!(message.contains("Prepare Shaders again"), "{message}");
        assert!(!message.contains("MFG"), "{message}");
    }

    #[test]
    fn crash_advice_names_the_mfg_unlocker_only_if_it_was_loaded() {
        // The report in #162 is the first of these: a fault in no module named here.
        for (code, tail, still) in [
            (0xC000_0005_u32, "", "pagefile is System Managed, and check crashes.log"),
            (0xC000_0005, "at nvwgf2umx.dll+0x1", "Frame Generation, and update your NVIDIA driver"),
            (0xE06D_7363, "at sl.dlss_g.dll+0x1", "Frame Generation and update your NVIDIA driver"),
            (0xE06D_7363, "", "try with Frame Generation"),
        ] {
            let say = |unlocker| diagnose_exit_code(Kind::Play, Some(code as i32), tail, unlocker);
            let (on, off) = (say(true), say(false));
            assert!(on.contains("MFG-Unlocker") && on.contains(still), "{on}");
            assert!(!off.contains("MFG-Unlocker") && off.contains(still), "{off}");
        }
        let mut child = command("cmd.exe");
        assert!(!loads_mfg_unlocker(&child));
        child.env("LARP_MFG_UNLOCKER", "MFGUnlocker.dll");
        assert!(loads_mfg_unlocker(&child));
        child.env_remove("LARP_MFG_UNLOCKER");
        assert!(!loads_mfg_unlocker(&child));
    }

    #[test]
    fn nobody_under_wine_is_sent_to_the_windows_pagefile() {
        let tails = ["", "os error 1455", "The paging file is too small", "LLVM ERROR: out of memory", "larp-image-7952987A", "+0x2219650", "bad_alloc", "8007000e"];
        let codes = [Some(0xC000_0005_u32 as i32), Some(0x8000_0003_u32 as i32), Some(0xE06D_7363_u32 as i32), Some(0xC000_0409_u32 as i32), Some(1), Some(78), None];
        let mut told = 0;
        for (tail, code) in tails.iter().flat_map(|&tail| codes.map(|code| (tail, code))) {
            for (kind, unlocker) in [(Kind::Play, false), (Kind::Play, true), (Kind::Shaders, false)] {
                let say = |wine| diagnose_exit_code_on(wine, kind, code, tail, unlocker);
                let (wine, windows) = (say(true), say(false));
                assert!(!wine.to_lowercase().contains("pagefile") && !wine.contains("1455"), "{wine}");
                assert_eq!(wine != windows, windows.contains("pagefile"), "{windows}\n{wine}");
                told += usize::from(windows.contains("pagefile"));
            }
        }
        assert!(told > 20, "{told}");
    }

    #[test]
    fn exit_code_one_explains_runtimes_and_defender() {
        let shaders = diagnose_exit_code(Kind::Shaders, Some(1), "", true);
        assert!(shaders.contains("Install Standard Runtimes"), "{shaders}");
        assert!(shaders.contains("Windows Defender"), "{shaders}");
        assert!(shaders.contains("click Play directly"), "{shaders}");
        let play = diagnose_exit_code(Kind::Play, Some(1), "", true);
        assert!(play.contains("Install Standard Runtimes"), "{play}");
        assert!(play.contains("Windows Defender"), "{play}");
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
    fn preparation_reads_the_profile_without_creating_bindings() {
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
        let child = prepare_command(&cfg, root, Kind::Shaders).unwrap();
        let vars: std::collections::HashMap<_, _> = child.get_envs().collect();
        assert_eq!(vars[OsStr::new("LARP_DATA_DIR")], Some(cfg.paths.data_dir.as_os_str()));
        assert!(!root.join("bindings.ini").exists());
        assert!(!cfg.paths.data_dir.exists());
        assert!(child.get_args().next().is_none());
        cfg.paths.bindings.clear();
        for (mode, enabled) in [("stable", true), ("off", false), ("auto-soft", true)] {
            cfg.launch.mip_bias_mode = mode.into();
            cfg.launch.quad_prewarm = enabled;
            let child = prepare_command(&cfg, root, Kind::Play).unwrap();
            let vars: std::collections::HashMap<_, _> = child.get_envs().collect();
            assert_eq!(vars[OsStr::new("LARP_MIP_BIAS")], Some(OsStr::new(mode)));
            assert!(!vars.get(OsStr::new("LARP_QUAD_PREWARM")).is_some_and(Option::is_some));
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
        // These follow the threads of the machine that runs the test.
        let resolve = |profile: &str| {
            crate::cpu_profile::for_card(crate::cpu_profile::resolve(profile, &crate::cpu_profile::detect()).unwrap(), crate::settings::amd_gpu())
        };
        let hybrid = resolve("hybrid");
        let hybrid = (hybrid.workers.to_string(), !hybrid.async_compute);
        let x3d = resolve("x3d");
        let x3d = (
            match x3d.workers {
                0 => "auto".to_owned(),
                n => n.to_string(),
            },
            !x3d.async_compute,
        );
        for (profile, workers, async_off) in [
            ("custom", "6", true),
            ("safe", "5", false),
            ("hybrid", hybrid.0.as_str(), hybrid.1),
            ("x3d", x3d.0.as_str(), x3d.1),
        ] {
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
    fn play_overrides_both_rr_presets_only_for_an_explicit_choice() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::write(root.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: root.into(),
                larp_exe: root.join("tequila.exe"),
                data_dir: root.join("data"),
                cache_dir: root.join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        config.launch.dlss_preset = "K".into();
        for preset in [DEFAULT, "F", "E", "D"] {
            config.launch.rr_preset = preset.into();
            let child = prepare_command(&config, root, Kind::Play).unwrap();
            let value = |name: &str| child.get_envs().find(|(k, _)| *k == name).and_then(|(_, v)| v?.to_str());
            assert_eq!(value("LARP_DLSS_PRESET"), Some("K"));
            for key in ["LARP_DLSS_RR_PRESET", "LARP_RR_PRESET"] {
                assert!(is_managed_larp_env(key));
                assert_eq!(value(key), (preset != DEFAULT).then_some(preset), "{key}");
            }
        }
    }

    fn int8_fixture(runtime: &Path) {
        let backend = runtime.join("dlssg_sm86").join("backend");
        fs::create_dir_all(&backend).unwrap();
        fs::write(runtime.join("dlssg_sm86.dll"), b"marker").unwrap();
        fs::write(backend.join("sm86_backend.dll"), b"marker").unwrap();
    }

    #[test]
    fn a_dlss_int8_installed_by_hand_is_found() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        for (folder, name) in [("mfg", "MFGUnlocker.dll"), ("streamline", "sl.interposer.dll")] {
            fs::create_dir_all(root.join(folder)).unwrap();
            fs::write(root.join(folder).join(name), name).unwrap();
        }
        int8_fixture(&root.join("dlss-int8"));
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        config.launch.dlss_int8 = "m-int8".into();
        let keys = || {
            let child = prepare_command(&config, &root, Kind::Play).unwrap();
            ["LARP_MFG_UNLOCKER", "LARP_DLSS_INT8"].map(|name| child.get_envs().any(|(key, value)| key == name && value.is_some()))
        };
        // (Both are told to the game in any case: it looks for such a one itself, also among what its mods brought, `render/unlock.rs`.)
        // Another mod's file by that name is none.
        fs::write(root.join("version.dll"), b"MZ another mod").unwrap();
        assert_eq!(keys(), [true; 2]);
        for (dir, name) in [(root.clone(), "version.dll"), (root.clone(), "winmm.dll"), (root.join("mods"), "dxgi.dll")] {
            fs::create_dir_all(&dir).unwrap();
            let file = dir.join(name);
            fs::write(&file, b"MZ DlssgProxy_Name\0").unwrap();
            assert_eq!(own_int8(&[root.clone(), root.join("mods")]), Some(file.clone()));
            assert_eq!(keys(), [true; 2], "{name}");
            // It leaves the frames to others only when [General] disables it.
            let ini = dir.join("dlssg_sm86.ini");
            fs::write(&ini, "[Other]\r\nEnabled=0\r\n").unwrap();
            assert_eq!(own_int8(&[root.clone(), root.join("mods")]), Some(file.clone()), "{name}");
            fs::write(&ini, "\u{feff}[general]\r\n enabled = 0 ; off\r\n").unwrap();
            assert_eq!(own_int8(&[root.clone(), root.join("mods")]), None, "{name}");
            fs::remove_file(ini).unwrap();
            fs::remove_file(file).unwrap();
        }
    }

    #[test]
    fn play_sets_dlss_int8_environment_only_when_enabled() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        fs::create_dir_all(&root).unwrap();
        let game = temp.path().join("game");
        let runtime = game.join("bin").join("dlss-int8");
        fs::create_dir_all(&runtime).unwrap();
        fs::write(runtime.join("dlssg_sm86.dll"), b"marker").unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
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
        // Its frame generation is DLSS's until the player says otherwise, and not said at all.
        assert!(!env.contains_key(std::ffi::OsStr::new("LARP_DLSS_INT8_FG_ENGINE")));

        config.launch.dlss_int8_fg_engine = config::FG_ENGINE_XESS.into();
        let engine = |config: &Config| {
            let child = prepare_command(config, &root, Kind::Play).unwrap();
            child.get_envs().find(|(key, _)| *key == "LARP_DLSS_INT8_FG_ENGINE").and_then(|(_, value)| Some(value?.to_owned()))
        };
        assert_eq!(engine(&config), Some("xess".into()));
        config.launch.dlss_int8 = "off".into();
        assert_eq!(engine(&config), None);
        assert!(is_managed_larp_env("LARP_DLSS_INT8_FG_ENGINE"));
    }

    #[test]
    fn xemfg_reaches_a_start_only_when_it_is_on_and_everything_is_there() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        for (folder, name) in [("mfg", "MFGUnlocker.dll"), ("streamline", "sl.interposer.dll"), ("xess", "libxess_fg.dll"), ("xess", "libxell.dll")] {
            fs::create_dir_all(root.join(folder)).unwrap();
            fs::write(root.join(folder).join(name), name).unwrap();
        }
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        let env = |config: &Config, kind, name: &str| {
            let child = prepare_command(config, &root, kind).unwrap();
            child.get_envs().find(|(key, _)| *key == name).and_then(|(_, value)| Some(value?.to_owned()))
        };
        let (pair, json) = (root.join("mfg").join("RTXMFG-XeSS"), root.join("MFG-Unlocker").join("RTXMFG-Universal.json"));

        // Off, with all of it installed: the start of before, and no file more.
        assert_eq!(env(&config, Kind::Play, "LARP_XEMFG"), None);
        assert!(env(&config, Kind::Play, "LARP_MFG_UNLOCKER").is_some());
        renew_xemfg_pair(&root, &config);
        assert!(!pair.exists() && !json.exists());

        config.launch.xemfg_standalone = true;
        // The Runtimes page and a preparation do no more than the files.
        renew_xemfg_pair(&root, &config);
        assert!(pair.join("libxess_fg.dll").is_file() && pair.join("libxell.dll").is_file());
        config.launch.prepare_mode = "balanced".into();
        let _ = prepare_command(&config, &root, Kind::Shaders);
        assert!(!json.exists());
        assert_eq!(env(&config, Kind::Play, "LARP_XEMFG"), Some("1".into()));
        assert!(fs::read_to_string(&json).unwrap().contains("\"xemfgStandalone\":1"));

        // An AMD or Intel card needs no Streamline for it; DLSS's frame generation still does.
        fs::remove_dir_all(root.join("streamline")).unwrap();
        assert!(env(&config, Kind::Play, "LARP_MFG_UNLOCKER").is_some());
        // Turning XeMFG off without Streamline cleans up the marked pair and JSON switch.
        config.launch.xemfg_standalone = false;
        assert_eq!(env(&config, Kind::Play, "LARP_XEMFG"), None);
        assert_eq!(env(&config, Kind::Play, "LARP_MFG_UNLOCKER"), None);
        assert!(!pair.exists(), "copied pair must be removed without Streamline");
        assert!(!fs::read_to_string(&json).unwrap().contains("\"xemfgStandalone\":1"));

        // Re-enabling without Streamline sets both up again; turning use_mfg_unlocker off cleans them up.
        config.launch.xemfg_standalone = true;
        assert_eq!(env(&config, Kind::Play, "LARP_XEMFG"), Some("1".into()));
        assert!(pair.join("libxess_fg.dll").is_file());
        config.launch.use_mfg_unlocker = false;
        assert_eq!(env(&config, Kind::Play, "LARP_XEMFG"), None);
        assert!(!pair.exists());
        assert!(!fs::read_to_string(&json).unwrap().contains("\"xemfgStandalone\":1"));

        // Switching to XeSS FG also cleans up XeMFG's marked pair and JSON switch.
        config.launch.use_mfg_unlocker = true;
        assert_eq!(env(&config, Kind::Play, "LARP_XEMFG"), Some("1".into()));
        crate::settings::save(&config.paths.data_dir, &Values::from([("frame_generation".into(), "2x".into()), ("frame_generator".into(), "xess".into())])).unwrap();
        renew_xemfg_pair(&root, &config);
        assert_eq!(env(&config, Kind::Play, "LARP_XEMFG"), None);
        assert_eq!(env(&config, Kind::Play, "LARP_XESS_FG"), Some("2".into()));
        assert!(!pair.exists());
        assert!(!fs::read_to_string(&json).unwrap().contains("\"xemfgStandalone\":1"));

        // And renew_xemfg_pair does not re-copy the pair while XeSS FG is active.
        renew_xemfg_pair(&root, &config);
        assert!(!pair.exists());
        crate::settings::save(&config.paths.data_dir, &Values::from([("frame_generation".into(), "off".into())])).unwrap();

        fs::remove_dir_all(root.join("xess")).unwrap();
        assert_eq!(env(&config, Kind::Play, "LARP_XEMFG"), None, "no XeSS runtime: the game starts all the same");
        assert_eq!(env(&config, Kind::Play, "LARP_MFG_UNLOCKER"), None);
        assert!(is_managed_larp_env("LARP_XEMFG"));
    }

    /// ANR's folder is named to the game, and with its frame generation chosen the unlocker stays out.
    #[test]
    fn anr_frame_generation_loads_no_unlocker() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        for (folder, name) in [("mfg", "MFGUnlocker.dll"), ("streamline", "sl.interposer.dll")] {
            fs::create_dir_all(root.join(folder)).unwrap();
            fs::write(root.join(folder).join(name), b"dll").unwrap();
        }
        let config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        let env = |name: &str| {
            let child = prepare_command(&config, &root, Kind::Play).unwrap();
            child.get_envs().find(|(key, _)| *key == name).and_then(|(_, value)| Some(value?.to_owned()))
        };
        let choose = |generator: &str, times: &str| {
            let values = Values::from([
                ("upscaler".into(), "anr".into()),
                ("frame_generator".into(), generator.into()),
                ("frame_generation".into(), times.into()),
            ]);
            crate::settings::save(&config.paths.data_dir, &values).unwrap();
        };
        choose("dlss", "4x");
        assert_eq!(env("LARP_ANR_PATH"), Some(root.join("anr").into_os_string()));
        assert!(env("LARP_MFG_UNLOCKER").is_some());
        for times in ["2x", "5x", "6x"] {
            choose("anr", times);
            assert_eq!(env("LARP_MFG_UNLOCKER"), None, "{times}");
            assert_eq!(env("LARP_XESS_FG"), None);
        }
        assert!(is_managed_larp_env("LARP_ANR_PATH"));
    }

    /// With ANR's frames, or with its upscaling on another card than NVIDIA's, OptiScaler's files go, and are back afterwards.
    #[test]
    fn anr_leaves_optiscaler_out_and_it_comes_back() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        for (folder, name) in [
            ("xess", "libxess_fg.dll"),
            ("xess", "libxell.dll"),
            (optiscaler_xefg::OPTI_RUNTIME_FOLDER, optiscaler_xefg::OPTI_DLL_NAME),
            ("dlssg-to-xefg", optiscaler_xefg::PLUGIN_DLL_NAME),
        ] {
            fs::create_dir_all(root.join(folder)).unwrap();
            fs::write(root.join(folder).join(name), name).unwrap();
        }
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        config.launch.optiscaler_xefg = true;
        let choose = |upscaler: &str, generator: &str, times: &str| {
            let values = Values::from([
                ("upscaler".into(), upscaler.into()),
                ("frame_generator".into(), generator.into()),
                ("frame_generation".into(), times.into()),
            ]);
            crate::settings::save(&config.paths.data_dir, &values).unwrap();
        };
        let proxy = root.join(optiscaler_xefg::PROXY_DLL);
        let (nvidia, amd) = (Some(0x10de), Some(0x1002));

        choose("anr", "dlss", "3x");
        assert!(sync_optiscaler_xefg(&root, &config, nvidia).is_none() && proxy.is_file(), "DLSS's frames are its to take");
        assert!(!optiscaler_left_out(&config, nvidia) && optiscaler_left_out(&config, amd));

        choose("dlss", "anr", "6x");
        assert!(sync_optiscaler_xefg(&root, &config, nvidia).is_none() && !proxy.exists());
        let child = prepare_command(&config, &root, Kind::Play).unwrap();
        for name in ["LARP_OPTISCALER_XEFG", "LARP_NATIVE_STREAMLINE"] {
            assert!(!child.get_envs().any(|(key, value)| key == name && value.is_some()), "{name}");
        }
        assert!(!proxy.exists());

        choose("dlss", "anr", "off");
        assert!(sync_optiscaler_xefg(&root, &config, nvidia).is_none() && proxy.is_file(), "no frames are ANR's");
        // With the upscaler as the input a GeForce is as the others: ANR's upscaler gives it nothing.
        config.launch.optiscaler_fg_input = "upscaler".into();
        assert!(!optiscaler_left_out(&config, nvidia));
        choose("anr", "dlss", "off");
        assert!(optiscaler_left_out(&config, nvidia) && optiscaler_left_out(&config, amd));
        config.launch.optiscaler_fg_input = "streamline".into();
        assert!(!optiscaler_left_out(&config, nvidia));
    }

    #[test]
    fn optiscaler_xefg_missing_cross_vendor_stack_does_not_install_an_override() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        let game = temp.path().join("game");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&game).unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        config.launch.optiscaler_xefg = true;

        let warning = sync_optiscaler_xefg(&root, &config, Some(0x1002)).unwrap();
        assert!(warning.contains("complete Streamline runtime"));
        assert!(!root.join(optiscaler_xefg::PROXY_DLL).exists());
        assert!(sync_optiscaler_xefg(&root, &config, None)
            .unwrap()
            .contains("vendor is unsupported or unknown"));
    }

    #[test]
    fn optiscaler_xefg_suppresses_mfg_unlocker_and_reverses_cleanly() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        for (folder, name) in [
            ("mfg", "MFGUnlocker.dll"),
            ("streamline", "sl.interposer.dll"),
            ("xess", "libxess_fg.dll"),
            ("xess", "libxell.dll"),
            (optiscaler_xefg::OPTI_RUNTIME_FOLDER, optiscaler_xefg::OPTI_DLL_NAME),
            ("dlssg-to-xefg", optiscaler_xefg::PLUGIN_DLL_NAME),
        ] {
            fs::create_dir_all(root.join(folder)).unwrap();
            fs::write(root.join(folder).join(name), name).unwrap();
        }
        // AMD and Intel exercise the complete Streamline route in this test.
        for name in optiscaler_xefg::STREAMLINE_FILES {
            fs::write(root.join("streamline").join(name), name).unwrap();
        }
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        let env = |config: &Config, name: &str| {
            let child = prepare_command(config, &root, Kind::Play).unwrap();
            child.get_envs().find(|(key, _)| *key == name).and_then(|(_, value)| Some(value?.to_owned()))
        };
        let (pair, json) = (root.join("mfg").join("RTXMFG-XeSS"), root.join("MFG-Unlocker").join("RTXMFG-Universal.json"));

        // Start with MFG-Unlocker + XeMFG active so there are marked files to clean up.
        config.launch.use_mfg_unlocker = true;
        config.launch.xemfg_standalone = true;
        assert_eq!(env(&config, "LARP_XEMFG"), Some("1".into()));
        assert!(pair.exists());
        assert!(fs::read_to_string(&json).unwrap().contains("\"xemfgStandalone\":1"));

        // Enabling OptiScaler + dlssg-to-xefg suppresses MFG-Unlocker and XeMFG completely and installs proxy + INI.
        config.launch.optiscaler_xefg = true;
        config.launch.optiscaler_xefg_multiplier = 5;
        assert_eq!(env(&config, "LARP_OPTISCALER_XEFG"), Some("1".into()));
        assert_eq!(env(&config, "LARP_OPTISCALER_XEFG_MULT"), Some("5".into()));
        assert_eq!(env(&config, "LARP_MFG_UNLOCKER"), None);
        assert_eq!(env(&config, "LARP_XEMFG"), None);
        assert!(!pair.exists(), "XeMFG DLL pair must be removed while OptiScaler XeFG is active");
        assert!(!fs::read_to_string(&json).unwrap().contains("\"xemfgStandalone\":1"));
        assert!(root.join(optiscaler_xefg::PROXY_DLL).is_file());
        assert!(root.join(optiscaler_xefg::PLUGIN_REL).is_file());
        let ini = fs::read_to_string(root.join(optiscaler_xefg::CONFIG_FILE)).unwrap();
        assert!(ini.contains("InterpolationCount=4\r\n") && ini.contains("OverrideInterpolationCount=4\r\n"));
        assert!(is_managed_larp_env("LARP_OPTISCALER_XEFG"));
        assert!(is_managed_larp_env("LARP_OPTISCALER_XEFG_MULT"));

        // renew_xemfg_pair must never re-copy XeMFG DLLs while OptiScaler XeFG is active.
        renew_xemfg_pair(&root, &config);
        assert!(!pair.exists());

        // Switching OptiScaler XeFG back off cleanly removes every Tequila-managed file.
        config.launch.optiscaler_xefg = false;
        assert_eq!(env(&config, "LARP_OPTISCALER_XEFG"), None);
        // Removed by name, not merely left unset, so the game cannot inherit it.
        let off = prepare_command(&config, &root, Kind::Play).unwrap();
        assert!(off.get_envs().any(|(key, value)| key == "LARP_OPTISCALER_XEFG" && value.is_none()));
        assert!(!root.join(optiscaler_xefg::PROXY_DLL).exists());
        assert!(!root.join(optiscaler_xefg::CONFIG_FILE).exists());
        assert!(!root.join(optiscaler_xefg::OPTI_FOLDER).exists());
    }

    #[test]
    fn optiscaler_xefg_turns_natives_streamline_off_only_where_it_brings_its_own() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        let game = temp.path().join("game");
        fs::create_dir_all(root.join(native::FOLDER)).unwrap();
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        for (folder, name) in [
            ("xess", "libxess_fg.dll"),
            ("xess", "libxell.dll"),
            (optiscaler_xefg::OPTI_RUNTIME_FOLDER, optiscaler_xefg::OPTI_DLL_NAME),
            ("dlssg-to-xefg", optiscaler_xefg::PLUGIN_DLL_NAME),
        ]
        .into_iter()
        .chain(optiscaler_xefg::STREAMLINE_FILES.map(|name| ("streamline", name)))
        {
            fs::create_dir_all(root.join(folder)).unwrap();
            fs::write(root.join(folder).join(name), name).unwrap();
        }
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        config.launch.optiscaler_xefg = true;
        config.launch.optiscaler_xefg_multiplier = 3;
        let env = |config: &Config, name: &str| {
            let child = prepare_command(config, &root, Kind::Play).unwrap();
            child.get_envs().find(|(key, _)| *key == name).and_then(|(_, value)| Some(value?.to_owned()))
        };

        // (The card is that of the PC the test runs on.)
        let route = optiscaler_xefg::route_for_vendor(crate::hardware::detect().vendor_id);
        assert_eq!(env(&config, "LARP_OPTISCALER_XEFG").is_some(), route.is_some());
        let off = route.is_some_and(|route| !route.engine_streamline());
        assert_eq!(env(&config, "LARP_NATIVE_STREAMLINE"), off.then(|| "0".into()));
        assert_eq!(env(&config, "LARP_FRAME_GENERATION"), None);

        // From the upscaler's input OptiScaler makes the frames by itself: nothing of the game's own is on.
        let nvidia = route == Some(optiscaler_xefg::Route::NvidiaNative);
        config.launch.optiscaler_fg_input = "streamline".into();
        assert_eq!(env(&config, "LARP_FRAME_GENERATION"), None);
        config.launch.optiscaler_fg_input = "upscaler".into();
        assert_eq!(env(&config, "LARP_NATIVE_STREAMLINE"), route.map(|_| "0".into()));
        assert_eq!(env(&config, "LARP_FRAME_GENERATION"), nvidia.then(|| "off".into()));

        config.launch.optiscaler_xefg = false;
        for name in ["LARP_NATIVE_STREAMLINE", "LARP_FRAME_GENERATION"] {
            assert_eq!(env(&config, name), None, "{name}");
        }
    }

    /// Every input with every output, with OptiScaler v10 and with F5: the files, the settings and what the engine is told are of the same one.
    #[test]
    fn the_chosen_optiscaler_input_and_output_are_what_a_start_gets() {
        use optiscaler_xefg::{FSR_FILES, Input, Output, Pair, Route};
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let put = |folder: &str, name: &str| {
            fs::create_dir_all(root.join(folder)).unwrap();
            fs::write(root.join(folder).join(name), format!("{folder}/{name}")).unwrap();
        };
        put(optiscaler_xefg::OPTI_RUNTIME_FOLDER, optiscaler_xefg::OPTI_DLL_NAME);
        put(optiscaler_xefg::F5_RUNTIME_FOLDER, optiscaler_xefg::OPTI_DLL_NAME);
        put(optiscaler_xefg::F5_RUNTIME_FOLDER, optiscaler_xefg::F5_FORWARDER);
        put("dlss-nr-compat", optiscaler_xefg::F5_MODEL);
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        config.launch.optiscaler_xefg = true;
        config.launch.optiscaler_xefg_multiplier = 4;
        let nvidia = Some(0x10de);
        // (Which outputs there are is the card's of the PC the test runs on: `Pair::works` has the others.)
        let gpu = crate::hardware::detect().gpu;

        // What is missing is named, and only that output's.
        config.launch.optiscaler_fg_output = "fsr".into();
        let warning = sync_optiscaler_xefg(&root, &config, nvidia).unwrap();
        assert!(warning.contains("AMD FSR") && !warning.contains("dlssg-to-xefg"), "{warning}");
        assert!(!root.join(optiscaler_xefg::PROXY_DLL).exists());

        for name in FSR_FILES {
            put("fsr", name);
        }
        for name in optiscaler_xefg::XESS_FILES {
            put("xess", name);
        }
        for name in optiscaler_xefg::STREAMLINE_FILES {
            put("streamline", name);
        }
        put("dlssg-to-xefg", optiscaler_xefg::PLUGIN_DLL_NAME);
        for f5 in [false, true] {
            config.launch.optiscaler_f5 = f5;
            for (input, chosen) in Input::ALL.into_iter().flat_map(|input| Output::ALL.map(|output| (input, output))) {
                config.launch.optiscaler_fg_input = input.name().into();
                config.launch.optiscaler_fg_output = chosen.name().into();
                let pair = Pair::of(input.name(), chosen.name(), Route::NvidiaNative, gpu.as_deref());
                assert_eq!(pair.input, input, "on a GeForce every input is to be had");
                assert_eq!(sync_optiscaler_xefg(&root, &config, nvidia), None, "{input:?} {chosen:?} {f5}");
                let ini = fs::read_to_string(root.join(optiscaler_xefg::CONFIG_FILE)).unwrap();
                let times = optiscaler_times(&config, Route::NvidiaNative);
                assert_eq!(times, 4.min(pair.most(Route::NvidiaNative, gpu.as_deref(), f5)));
                assert!(ini.contains(&format!("OverrideInterpolationCount={}\r\n", times - 1)), "{ini}");
                assert!(ini.contains("Dx12Upscaler=dlss\r\n"), "DLSS upscales with each: {ini}");
                let word = match input { Input::Nvngx => "nvngxfg", Input::Streamline => "dlssg", Input::Upscaler => "upscaler" };
                assert!(ini.contains(&format!("FGInput={word}\r\n")), "{ini}");
                let direct = pair.output == Output::Xess && input != Input::Nvngx;
                assert_eq!(ini.contains("FGOutput=xefg\r\n"), direct, "{ini}");
                assert_eq!(root.join(optiscaler_xefg::PLUGIN_REL).exists(), pair.output == Output::Xess && !direct);
                assert_eq!(root.join("OptiScaler").join(FSR_FILES[1]).exists(), pair.output == Output::Fsr);
            }
        }

        // The engine gets the same, on a PC whose card OptiScaler takes.
        let env = |config: &Config, name: &str| {
            let child = prepare_command(config, &root, Kind::Play).unwrap();
            child.get_envs().find(|(key, _)| *key == name).and_then(|(_, value)| Some(value?.to_owned()))
        };
        config.launch.optiscaler_f5 = false;
        config.launch.optiscaler_fg_output = "fsr".into();
        if let Some(route) = optiscaler_xefg::route_for_vendor(crate::hardware::detect().vendor_id) {
            assert_eq!(env(&config, "LARP_OPTISCALER_FG"), Some(optiscaler_pair(&config, route).output.name().into()));
            assert_eq!(env(&config, "LARP_OPTISCALER_XEFG_MULT"), Some(optiscaler_times(&config, route).to_string().into()));
        }
        config.launch.optiscaler_xefg = false;
        assert_eq!(env(&config, "LARP_OPTISCALER_FG"), None);
        assert!(is_managed_larp_env("LARP_OPTISCALER_FG"));
    }

    #[test]
    fn optiscaler_xefg_suppresses_dlss_int8_env_vars() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        config.launch.dlss_int8 = "auto-precision".into();
        config.launch.dlss_int8_fg_engine = config::FG_ENGINE_XESS.into();
        config.launch.optiscaler_xefg = true;
        let has_env = |config: &Config, name: &str| {
            let child = prepare_command(config, &root, Kind::Play).unwrap();
            child.get_envs().any(|(key, value)| key == name && value.is_some())
        };
        for key in ["LARP_DLSS_INT8", "LARP_DLSS_INT8_DIR", "LARP_DLSS_INT8_FG_ENGINE"] {
            assert!(!has_env(&config, key), "{key} must not be emitted while OptiScaler XeFG is enabled");
        }
        config.launch.optiscaler_xefg = false;
        assert!(has_env(&config, "LARP_DLSS_INT8"));
        assert!(has_env(&config, "LARP_DLSS_INT8_DIR"));
        assert!(has_env(&config, "LARP_DLSS_INT8_FG_ENGINE"));
    }

    #[test]
    fn xemfg_configures_both_root_and_native_dirs_without_streamline() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        let native_dir = root.join("native");
        let game = temp.path().join("game");
        fs::create_dir_all(&native_dir).unwrap();
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        for (folder, name) in [("mfg", "MFGUnlocker.dll"), ("xess", "libxess_fg.dll"), ("xess", "libxell.dll")] {
            fs::create_dir_all(root.join(folder)).unwrap();
            fs::write(root.join(folder).join(name), name).unwrap();
        }
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        config.launch.xemfg_standalone = true;
        let child = prepare_command(&config, &root, Kind::Play).unwrap();
        assert!(child.get_envs().any(|(k, v)| k == "LARP_XEMFG" && v == Some(std::ffi::OsStr::new("1"))));
        assert!(child.get_envs().any(|(k, v)| k == "LARP_MFG_UNLOCKER" && v.is_some()));
        let pair = root.join("mfg").join("RTXMFG-XeSS");
        let root_json = root.join("MFG-Unlocker").join("RTXMFG-Universal.json");
        let native_json = native_dir.join("MFG-Unlocker").join("RTXMFG-Universal.json");
        assert!(pair.join("libxess_fg.dll").is_file() && pair.join("libxell.dll").is_file());
        assert!(fs::read_to_string(&root_json).unwrap().contains("\"xemfgStandalone\":1"));
        assert!(fs::read_to_string(&native_json).unwrap().contains("\"xemfgStandalone\":1"));
        config.launch.xemfg_standalone = false;
        let child = prepare_command(&config, &root, Kind::Play).unwrap();
        assert!(!child.get_envs().any(|(k, v)| k == "LARP_XEMFG" && v.is_some()));
        assert!(!pair.exists());
        assert!(!fs::read_to_string(&root_json).unwrap().contains("\"xemfgStandalone\":1"));
        assert!(!fs::read_to_string(&native_json).unwrap().contains("\"xemfgStandalone\":1"));
    }

    #[test]
    fn xemfg_finds_pair_beside_native_exe_on_upgrade_layouts() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("tequila-test-082-rc2");
        let native_dir = root.join("native");
        let game = temp.path().join("game");
        fs::create_dir_all(&native_dir).unwrap();
        fs::create_dir_all(root.join("mfg")).unwrap();
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        fs::write(root.join("tequila.exe"), b"launcher").unwrap();
        fs::write(root.join("mfg").join("MFGUnlocker.dll"), b"unlocker").unwrap();
        fs::write(native_dir.join("libxess_fg.dll"), b"native fg").unwrap();
        fs::write(native_dir.join("libxell.dll"), b"native xell").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        config.launch.xemfg_standalone = true;
        let child = prepare_command(&config, &root, Kind::Play).unwrap();
        assert!(child.get_envs().any(|(key, value)| key == "LARP_XEMFG" && value == Some(std::ffi::OsStr::new("1"))));
        let pair = root.join("mfg").join("RTXMFG-XeSS");
        assert_eq!(fs::read(pair.join("libxess_fg.dll")).unwrap(), b"native fg");
        assert_eq!(fs::read(pair.join("libxell.dll")).unwrap(), b"native xell");
        assert!(mfg_status(&config).xess_pair);
    }

    #[test]
    fn play_sets_weather_fix_environment_both_ways() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        fs::create_dir_all(&root).unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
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
    fn steady_light_is_told_either_way() {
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
        let told = |config: &Config, key: &str| {
            let child = prepare_command(config, &root, Kind::Play).unwrap();
            let name = std::ffi::OsStr::new(key);
            child.get_envs().find(|(k, _)| *k == name).and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
        };

        assert_eq!(told(&config, "LARP_STEADY_INDIRECT_LIGHT").as_deref(), Some("0"));
        assert_eq!(told(&config, "LARP_RT_FAR_OBJECTS").as_deref(), Some("0"));
        config.launch.steady_light = true;
        config.launch.rt_far_objects = true;
        assert_eq!(told(&config, "LARP_STEADY_INDIRECT_LIGHT").as_deref(), Some("1"));
        assert_eq!(told(&config, "LARP_RT_FAR_OBJECTS").as_deref(), Some("1"));
        config.launch.steady_light = false;
        config.launch.rt_far_objects = false;
        assert_eq!(told(&config, "LARP_STEADY_INDIRECT_LIGHT").as_deref(), Some("0"));
        assert_eq!(told(&config, "LARP_RT_FAR_OBJECTS").as_deref(), Some("0"));
        assert!(is_managed_larp_env("LARP_STEADY_INDIRECT_LIGHT"));
        assert!(is_managed_larp_env("LARP_RT_FAR_OBJECTS"));
    }

    #[test]
    fn amd_foliage_fix_sets_kills_go_on_for_play_and_prepare_without_forcing_no_live_quads() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        fs::create_dir_all(&root).unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        let env_val = |cmd: &Command, name: &str| {
            cmd.get_envs()
                .find(|(key, _)| *key == std::ffi::OsStr::new(name))
                .and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
        };
        assert!(is_managed_larp_env("LARP_KILLS_GO_ON"));
        assert!(!config.launch.amd_foliage_fix, "off by default");

        // Stale inherited value is cleared when off.
        let mut stale = Command::new("fixture");
        stale.env("LARP_KILLS_GO_ON", "stale");
        configure_amd_foliage(&mut stale, false);
        assert_eq!(env_val(&stale, "LARP_KILLS_GO_ON"), None);
        assert_eq!(env_val(&stale, "LARP_NO_LIVE_QUADS"), None);
        configure_amd_foliage(&mut stale, true);
        assert_eq!(env_val(&stale, "LARP_KILLS_GO_ON").as_deref(), Some("all"));
        assert_eq!(env_val(&stale, "LARP_NO_LIVE_QUADS"), None);

        // Off leaves it unset.
        for enabled in [false, true] {
            config.launch.amd_foliage_fix = enabled;
            let expected = enabled.then_some("all");
            // Profile never sets it.
            let profile = prepare_command(&config, &root, Kind::Profile).unwrap();
            assert_eq!(env_val(&profile, "LARP_KILLS_GO_ON"), None);
            assert_eq!(env_val(&profile, "LARP_NO_LIVE_QUADS"), None);

            // The pack is made with the shared translator, on the first Play as well.
            for kind in [Kind::Play, Kind::Shaders] {
                let cmd = prepare_command(&config, &root, kind).unwrap();
                assert_eq!(env_val(&cmd, "LARP_KILLS_GO_ON").as_deref(), expected, "{kind:?} enabled={enabled}");
                assert_eq!(env_val(&cmd, "LARP_NO_LIVE_QUADS"), None, "{kind:?}");
            }
        }
    }

    #[test]
    fn native_radeon_options_follow_engine_and_launch_kind() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        fs::create_dir_all(&root).unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        let env_val = |cmd: &Command, name: &str| {
            cmd.get_envs()
                .find(|(key, _)| *key == std::ffi::OsStr::new(name))
                .and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
        };
        assert!(is_managed_larp_env("LARP_RDNA2_BENT_CONES"));
        assert!(is_managed_larp_env("LARP_RDNA2_NIGHT_SHADOWS"));
        assert!(config.launch.rdna2_shadow_fix, "on by default");
        config.launch.cpu_profile = "custom".into();
        config.launch.async_compute = true;

        for enabled in [true, false] {
            config.launch.rdna2_shadow_fix = enabled;
            config.launch.fsr_fg_motion = enabled;
            config.launch.water_sparkles = enabled;
            let expected = (!enabled).then_some("0");
            for kind in [Kind::Play, Kind::Shaders] {
                let cmd = prepare_command(&config, &root, kind).unwrap();
                assert_eq!(env_val(&cmd, "LARP_FSR_FG_MOTION").as_deref(), (enabled && kind == Kind::Play).then_some("1"));
                assert_eq!(env_val(&cmd, "LARP_ASYNC_COMPUTE").as_deref(), enabled.then_some("0"));
                assert_eq!(env_val(&cmd, "LARP_RDNA2_BENT_CONES").as_deref(), expected, "{kind:?} enabled={enabled}");
                assert_eq!(env_val(&cmd, "LARP_RDNA2_NIGHT_SHADOWS").as_deref(), expected, "{kind:?} enabled={enabled}");
            }
        }
    }

    #[test]
    fn the_governor_turned_off_still_watches() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        fs::create_dir_all(&root).unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        let value = |config: &Config, kind| {
            let child = prepare_command(config, &root, kind).unwrap();
            child.get_envs().find(|(key, _)| *key == "LARP_MEMORY_GOVERNOR").and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
        };
        assert_eq!(config.launch.memory_governor, false);
        for kind in [Kind::Play, Kind::Shaders] {
            assert_eq!(value(&config, kind).as_deref(), Some("watch"), "nobody chose: {kind:?}");
        }
        for (on, sent) in [
            (false, Some("watch")),
            (true, None),
        ] {
            config.launch.memory_governor = on;
            for kind in [Kind::Play, Kind::Shaders] {
                config.launch.debug_vars.clear();
                assert_eq!(value(&config, kind).as_deref(), sent, "{kind:?} {on}");
                config.launch.debug_vars = "LARP_MEMORY_GOVERNOR=0".into();
                assert_eq!(value(&config, kind).as_deref(), Some("0"), "the Debug tab has the last word");
                config.launch.debug_vars = "LARP_MEMORY_GOVERNOR=1".into();
                assert_eq!(value(&config, kind).as_deref(), Some("1"), "the Debug tab has the last word");
            }
        }
    }

    #[test]
    fn the_debug_tabs_variables_go_to_every_kind_but_never_over_a_setting() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        fs::create_dir_all(&root).unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        config.launch.debug_vars = "# from a guide\nset LARP_RR_WATER=0\nLARP_RT=off\nLARP_LOG=trace\nnonsense".into();
        let value = |cmd: &Command, name: &str| {
            cmd.get_envs()
                .find(|(key, _)| *key == std::ffi::OsStr::new(name))
                .and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
        };
        for kind in [Kind::Play, Kind::Shaders, Kind::Profile] {
            let cmd = prepare_command(&config, &root, kind).unwrap();
            assert_eq!(value(&cmd, "LARP_RR_WATER").as_deref(), Some("0"), "{kind:?}");
            assert_eq!(value(&cmd, "LARP_LOG").as_deref(), Some("info"), "{kind:?}");
            assert_ne!(value(&cmd, "LARP_RT").as_deref(), Some("off"), "{kind:?}");
        }
        let read = debug_vars(&config.launch.debug_vars);
        assert_eq!(read.problems.iter().map(|p| p.line).collect::<Vec<_>>(), [3, 4, 5]);
    }

    #[test]
    fn gaps_at_camera_cuts_are_filled_only_when_asked() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        fs::create_dir_all(&root).unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(!config.launch.fg_fill_gaps);
        let old: config::LaunchOptions = serde_json::from_str("{}").unwrap();
        assert!(!old.fg_fill_gaps, "a profile from before has it off");
        let value = |config: &Config, kind| {
            let child = prepare_command(config, &root, kind).unwrap();
            child.get_envs().find(|(key, _)| *key == "LARP_PC_FG_FILL_GAPS").and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
        };
        for (on, sent) in [
            (false, None),
            (true, Some("1")),
        ] {
            config.launch.fg_fill_gaps = on;
            config.launch.debug_vars.clear();
            assert_eq!(value(&config, Kind::Play).as_deref(), sent, "{on}");
            assert_eq!(value(&config, Kind::Shaders), None, "nothing to prepare for it");
            for said in ["0", "1"] {
                config.launch.debug_vars = format!("LARP_PC_FG_FILL_GAPS={said}");
                assert_eq!(value(&config, Kind::Play).as_deref(), Some(said), "the Debug tab has the last word");
            }
        }
    }

    #[test]
    fn enginehook_options_reach_native_play_alone_and_say_off_too() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        fs::create_dir_all(&root).unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        const NAMES: [&str; 7] = [
            "LARP_PC_GDEFLATE_CACHE",
            "LARP_PC_GDEFLATE_ENCODE",
            "LARP_PC_GDEFLATE_GB",
            "LARP_PC_SCRIPT_FIXES",
            "LARP_PC_SCRIPT_TIME_FIX",
            "LARP_PC_PREINPUT_PACE",
            "LARP_PC_AMD_AGS",
        ];
        let values = |config: &Config, kind| {
            let child = prepare_command(config, &root, kind).unwrap();
            NAMES.map(|name| child.get_envs().find(|(key, _)| *key == name).and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned())))
        };
        let same = |got: [Option<String>; 7], wanted: [Option<&str>; 7]| assert_eq!(got, wanted.map(|v| v.map(str::to_owned)));
        let ags = if settings::amd_gpu() { "1" } else { "0" };

        same(values(&config, Kind::Play), [Some("0"), Some("0"), None, Some("0"), Some("0"), Some("0"), Some("0")]);
        (config.launch.script_fixes, config.launch.preinput_pacing, config.launch.amd_ags) = (true, true, true);
        for (mode, gb) in [("8gb", "8"), ("16gb", "16"), ("32gb", "32"), ("full", "full")] {
            config.launch.gdeflate_cache_mode = mode.into();
            same(values(&config, Kind::Play), [Some("1"), Some("1"), Some(gb), Some("1"), Some("1"), Some("1"), Some(ags)]);
            same(values(&config, Kind::Shaders), [None; 7]);
        }
        // The Debug tab has the last word.
        config.launch.debug_vars = NAMES.map(|name| format!("{name}=0")).join("\n");
        same(values(&config, Kind::Play), [Some("0"); 7]);
        config.launch.debug_vars.clear();
        // Custom Fast-Stream Cache folder passes LARP_PC_GDEFLATE_DIR when enabled, and yields to Debug tab.
        let custom_dir = temp.path().join("other-ssd").join("fast-stream");
        fs::create_dir_all(&custom_dir).unwrap();
        config.paths.fast_stream_dir = custom_dir.clone();
        config.launch.gdeflate_cache_mode = "32gb".into();
        let dir_of = |cfg: &Config| {
            let child = prepare_command(cfg, &root, Kind::Play).unwrap();
            child.get_envs().find(|(k, _)| *k == "LARP_PC_GDEFLATE_DIR").and_then(|(_, v)| v.map(|s| s.to_string_lossy().into_owned()))
        };
        assert_eq!(dir_of(&config), Some(custom_dir.to_string_lossy().into_owned()));
        assert_eq!(config::fast_stream_folder(&config.paths), custom_dir);
        config.launch.gdeflate_cache_mode = config::GDEFLATE_CACHE_OFF.into();
        assert_eq!(dir_of(&config), None);
        config.paths.fast_stream_dir.clear();
        assert_eq!(config::fast_stream_folder(&config.paths), config.paths.cache_dir.join(FAST_STREAM_DIR));
    }

    #[test]
    fn every_size_of_natives_fast_stream_cache_is_prebuilt_and_none_while_it_is_off() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        fs::create_dir_all(&root).unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let drive = temp.path().join("other-ssd");
        fs::create_dir_all(&drive).unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game.clone(),
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                fast_stream_dir: drive.clone(),
                ..Default::default()
            },
            ..Default::default()
        };
        let asked = |config: &Config| prepare_command(config, &root, Kind::PrebuildFastStream);
        for mode in config::GDEFLATE_CACHE_MODES {
            config.launch.gdeflate_cache_mode = mode.into();
            assert_eq!(asked(&config).is_ok(), mode != config::GDEFLATE_CACHE_OFF, "{mode}");
            if let Ok(child) = asked(&config) {
                let size = child.get_envs().find(|(key, _)| *key == "LARP_PC_GDEFLATE_GB").and_then(|(_, value)| value?.to_str());
                assert_eq!(size, config::gdeflate_cache_gb(mode));
            }
        }
        let child = asked(&config).unwrap();
        let of = |name: &str| child.get_envs().find(|(key, _)| *key == name).and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()));
        // The store Play opens: the same size, in the same folder.
        let play = prepare_command(&config, &root, Kind::Play).unwrap();
        for name in ["LARP_PC_GDEFLATE_CACHE", "LARP_PC_GDEFLATE_ENCODE", "LARP_PC_GDEFLATE_GB", "LARP_PC_GDEFLATE_DIR", "LARP_GAME_DIR", "LARP_CACHE_DIR"] {
            let played = play.get_envs().find(|(key, _)| *key == name).and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()));
            assert!(played.is_some() && of(name) == played, "{name}");
        }
        assert_eq!((of("LARP_PC_GDEFLATE_GB").as_deref(), of("LARP_PC_GDEFLATE_DIR")), (Some("full"), Some(drive.to_string_lossy().into_owned())));
        assert!(child.get_args().next().is_none(), "nothing that would start the game");
        // The name the page starts it by, and the progress it reads.
        assert_eq!(serde_json::to_value(Kind::PrebuildFastStream).unwrap(), "prebuildFastStream");
        assert_eq!(progress("PROGRESS 250/1000 Pre-building the Fast-Stream Cache, 25 %, 40.2 GB written"), Some((250, 1000)));
    }

    /// Cancel and Stop leave it the time to write down what it has made; only one that does not end is stopped.
    #[cfg(windows)]
    #[test]
    fn a_prebuild_is_asked_to_stop_and_not_killed() {
        let dir = tempfile::tempdir().unwrap();
        let runner = Runner::default();
        let child = command("cmd.exe").arg("/k").stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        *runner.active.lock().unwrap() = Active {
            kind: Some(Kind::PrebuildFastStream),
            child: Some(child),
            embed_dir: Some(dir.path().into()),
            ..Active::default()
        };
        let runs = || runner.active.lock().unwrap().child.as_mut().unwrap().try_wait().unwrap().is_none();
        assert!(runner.native_progress_action("play").is_err());
        runner.stop().unwrap();
        assert_eq!(fs::read_to_string(dir.path().join("action.txt")).unwrap(), "quit");
        assert!(runner.active.lock().unwrap().cancelled && runs());
        // (Longer than another program has: a slow drive may have much to write.)
        let back = |by: Duration| runner.active.lock().unwrap().stopped = Instant::now().checked_sub(by);
        back(2 * native::ENDS_WITHIN);
        assert!(!runner.stop_overdue().unwrap() && runs());
        back(7 * native::ENDS_WITHIN);
        assert!(runner.stop_overdue().unwrap());
        assert!(!runner.active.lock().unwrap().child.as_mut().unwrap().wait().unwrap().success());
    }

    #[test]
    fn a_core_that_cannot_prebuild_yet_is_recognized() {
        let mut findings = Findings::default();
        findings.read("error: unrecognized subcommand 'prebuild-fast-stream'");
        assert!(findings.unknown_prepare);
    }

    #[test]
    fn amd_ags_is_asked_for_only_on_an_amd_card() {
        let ags = |on, amd| {
            let launch = config::LaunchOptions { amd_ags: on, ..Default::default() };
            enginehook_options(&launch, amd).into_iter().find(|(name, _)| *name == "LARP_PC_AMD_AGS").map(|(_, value)| value)
        };
        assert_eq!([ags(false, false), ags(false, true), ags(true, false), ags(true, true)], [Some("0"), Some("0"), Some("0"), Some("1")]);
    }

    #[test]
    fn the_fast_stream_cache_is_measured_and_cleared_alone() {
        let temp = tempfile::tempdir().unwrap();
        let cache = temp.path().join("cache");
        let folder = cache.join(FAST_STREAM_DIR);
        assert_eq!(FastStream::of(&folder, false), FastStream::default(), "no folder is an empty cache");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("gdeflate-v1-000000.data"), [0; 100]).unwrap();
        fs::write(folder.join("gdeflate-v1.journal"), [0; 20]).unwrap();
        for other in ["dstorage/ab/data.bin", "pipelines/pc/drawn.bin", "gdeflate.txt"] {
            let path = cache.join(other);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"12345").unwrap();
        }

        let found = FastStream::of(&folder, false);
        assert_eq!(found, FastStream { files: 2, bytes: 120, ..Default::default() });
        let cleared = FastStream::of(&folder, true);
        assert_eq!(cleared, FastStream { cleared: true, removed_files: 2, freed_bytes: 120, ..Default::default() });
        assert!(!folder.exists());
        for other in ["dstorage/ab/data.bin", "pipelines/pc/drawn.bin", "gdeflate.txt"] {
            assert!(cache.join(other).is_file(), "{other}");
        }
        assert_eq!(FastStream::of(&folder, true), FastStream { cleared: true, ..Default::default() });

        // What a player put into the folder is neither counted nor deleted.
        fs::create_dir_all(folder.join("gdeflate-v1-mine")).unwrap();
        fs::write(folder.join("notes.txt"), b"12345").unwrap();
        fs::write(folder.join("gdeflate-v1.lock"), b"").unwrap();
        assert_eq!(FastStream::of(&folder, true).removed_files, 1);
        assert!(folder.join("notes.txt").is_file() && folder.join("gdeflate-v1-mine").is_dir());
    }

    #[cfg(windows)]
    #[test]
    fn clearing_the_fast_stream_cache_leaves_links_and_files_in_use() {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = tempfile::tempdir().unwrap();
        let (folder, saves) = (temp.path().join("cache").join(FAST_STREAM_DIR), temp.path().join("saves"));
        fs::create_dir_all(&folder).unwrap();
        fs::create_dir_all(&saves).unwrap();
        fs::write(saves.join("gdeflate-v1.journal"), b"12345").unwrap();
        fs::write(folder.join("gdeflate-v1-000000.data"), b"12345").unwrap();
        fs::write(folder.join("gdeflate-v1-000001.data"), b"123").unwrap();
        let made = command("cmd.exe").args(["/d", "/c", "mklink", "/J"]).arg(folder.join("gdeflate-v1-link")).arg(&saves).output().unwrap();
        assert!(made.status.success());
        let held = File::options().read(true).share_mode(0).open(folder.join("gdeflate-v1-000001.data")).unwrap();
        let cleared = FastStream::of(&folder, true);
        assert_eq!(cleared, FastStream { files: 1, bytes: 3, cleared: true, removed_files: 1, freed_bytes: 5, failed_files: 1, ..Default::default() });
        assert!(saves.join("gdeflate-v1.journal").is_file());
        drop(held);
        assert_eq!(FastStream::of(&folder, true).removed_files, 1);
        assert!(saves.join("gdeflate-v1.journal").is_file());
        // The whole folder may be a link too.
        let moved = temp.path().join("moved");
        let made = command("cmd.exe").args(["/d", "/c", "mklink", "/J"]).arg(&moved).arg(&saves).output().unwrap();
        assert!(made.status.success());
        assert_eq!(FastStream::of(&moved, true).removed_files, 0);
        assert!(saves.join("gdeflate-v1.journal").is_file());
    }

    #[test]
    fn smoother_turns_never_send_a_zero() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        fs::create_dir_all(&root).unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        let value = |config: &Config, kind| {
            let child = prepare_command(config, &root, kind).unwrap();
            child.get_envs().find(|(key, _)| *key == "LARP_PC_TURN_SMOOTH").and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
        };
        assert_eq!(config.launch.smooth_turns, false);
        for (on, sent) in [
            (false, None),
            (true, Some("1")),
        ] {
            config.launch.smooth_turns = on;
            for kind in [Kind::Play, Kind::Shaders] {
                config.launch.debug_vars.clear();
                assert_eq!(value(&config, kind).as_deref(), sent, "{kind:?} {on}");
                config.launch.debug_vars = "LARP_PC_TURN_SMOOTH=0".into();
                assert_eq!(value(&config, kind).as_deref(), Some("0"), "the Debug tab has the last word");
                config.launch.debug_vars = "LARP_PC_TURN_SMOOTH=1".into();
                assert_eq!(value(&config, kind).as_deref(), Some("1"), "the Debug tab has the last word");
            }
        }
    }

    #[test]
    fn the_launchers_language_reaches_the_game_and_the_debug_tab_has_the_last_word() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        fs::create_dir_all(&root).unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        let language = |config: &Config| {
            let child = prepare_command(config, &root, Kind::Play).unwrap();
            child.get_envs().find(|(key, _)| *key == "LARP_LANGUAGE").and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
        };
        // Follow system language: the game asks Windows itself.
        config.language.clear();
        config.launch.debug_vars.clear();
        assert_eq!(language(&config), None);
        config.language = "de".into();
        assert_eq!(language(&config).as_deref(), Some("de"));
        config.launch.debug_vars = "LARP_LANGUAGE=fr".into();
        assert_eq!(language(&config).as_deref(), Some("fr"));
    }

    #[test]
    fn console_detail_reaches_native_play_alone_and_leaves_the_players_values() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("runtime");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(temp.path().join("game")).unwrap();
        fs::write(temp.path().join("game").join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: temp.path().join("game"),
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        let told = |config: &Config, kind: Kind| {
            let child = prepare_command(config, &root, kind).unwrap();
            CONSOLE_DETAIL.map(|(name, _)| {
                let set = child.get_envs().find(|(k, _)| *k == std::ffi::OsStr::new(name));
                set.and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
            })
        };
        let none = [const { None }; CONSOLE_DETAIL.len()];
        assert_eq!(told(&config, Kind::Play), none, "off: the engine's own defaults");
        config.launch.console_detail = true;
        assert_eq!(told(&config, Kind::Play), CONSOLE_DETAIL.map(|(_, value)| Some(value.to_owned())));
        assert_eq!(told(&config, Kind::Shaders), none, "prepared as without it");
        // A line of the Debug tab counts for its own variable, and only for that one.
        config.launch.debug_vars = "LARP_MODEL_DETAIL=1.5".into();
        let mixed = told(&config, Kind::Play);
        assert_eq!(mixed[0].as_deref(), Some("1.5"));
        assert!(mixed[1..].iter().all(|value| value.as_deref() == Some("0")));
        // So the Debug tab may name them, and what the launcher was started with comes through.
        assert!(CONSOLE_DETAIL.iter().all(|(name, _)| !is_managed_larp_env(name)));
        let mut child = Command::new("x");
        apply_console_detail(&mut child, |name| (name == "LARP_FADE_IN").then(|| "1".into()));
        assert_eq!(child.get_envs().count(), CONSOLE_DETAIL.len() - 1);
        assert!(child.get_envs().all(|(name, _)| name != "LARP_FADE_IN"));
    }

    /// Native has to read every one of them, or the switch does less than it says.
    #[test]
    fn console_detail_names_variables_native_reads() {
        let engine = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../native/crates/tequila-pc/src/engine");
        let Ok(folder) = fs::read_dir(engine) else { return };
        let sources: String =
            folder.flatten().filter(|e| e.path().extension().is_some_and(|ext| ext == "rs")).map(|e| fs::read_to_string(e.path()).unwrap()).collect();
        for (name, _) in CONSOLE_DETAIL {
            assert!(sources.contains(&format!("\"{name}\"")), "{name}");
        }
    }

    #[test]
    fn water_in_ray_reconstruction_is_asked_for() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        fs::create_dir_all(&root).unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        let value = |config: &Config, kind| {
            let child = prepare_command(config, &root, kind).unwrap();
            child.get_envs().find(|(key, _)| *key == "LARP_RR_WATER").and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
        };
        assert_eq!(config.launch.rr_water, false);
        for (on, sent) in [
            (false, None),
            (true, Some("1")),
        ] {
            config.launch.rr_water = on;
            for kind in [Kind::Play, Kind::Shaders] {
                config.launch.debug_vars.clear();
                assert_eq!(value(&config, kind).as_deref(), sent, "{kind:?} {on}");
                config.launch.debug_vars = "LARP_RR_WATER=0".into();
                assert_eq!(value(&config, kind).as_deref(), Some("0"), "the Debug tab has the last word");
                config.launch.debug_vars = "LARP_RR_WATER=1".into();
                assert_eq!(value(&config, kind).as_deref(), Some("1"), "the Debug tab has the last word");
            }
        }
    }

    #[test]
    fn every_listed_debug_variable_can_be_set() {
        let list: Vec<serde_json::Value> = serde_json::from_str(include_str!("../../src/debug-variables.json")).unwrap();
        assert!(list.len() > 1000);
        for row in &list {
            let name = row["name"].as_str().unwrap();
            let read = debug_vars(&format!("{name}=1"));
            assert!(read.problems.is_empty(), "{name}: the list is old, run scripts/debug-variables.py");
        }
    }

    #[test]
    fn finer_hair_is_the_same_for_preparation_and_play() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        fs::create_dir_all(&root).unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        let value = |config: &Config, kind| {
            let child = prepare_command(config, &root, kind).unwrap();
            child.get_envs().find(|(key, _)| *key == "LARP_PC_RENDER_HAIR").and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
        };
        assert_eq!(config.launch.fine_hair, true);
        for (on, sent) in [
            (false, Some("0")),
            (true, None),
        ] {
            config.launch.fine_hair = on;
            for kind in [Kind::Play, Kind::Shaders] {
                config.launch.debug_vars.clear();
                assert_eq!(value(&config, kind).as_deref(), sent, "{kind:?} {on}");
                config.launch.debug_vars = "LARP_PC_RENDER_HAIR=0".into();
                assert_eq!(value(&config, kind).as_deref(), Some("0"), "the Debug tab has the last word");
                config.launch.debug_vars = "LARP_PC_RENDER_HAIR=1".into();
                assert_eq!(value(&config, kind).as_deref(), Some("1"), "the Debug tab has the last word");
            }
        }
    }

    #[test]
    fn truekeys_in_the_game_folder_keeps_the_raw_mouse_thread_off() {
        use larp_modman::truekeys::{LOADER, ORIGINAL};
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path();
        let raw = |kind, user: Option<&str>| {
            let mut child = Command::new("tequila.exe");
            let set = apply_truekeys_compat(&mut child, kind, game, user.map(std::ffi::OsStr::new));
            let value = child
                .get_envs()
                .find(|(key, _)| *key == std::ffi::OsStr::new("LARP_MOUSE_RAW_THREAD"))
                .and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()));
            assert_eq!(set, value.is_some());
            value
        };
        // A game folder as it comes: nothing is set.
        assert_eq!(raw(Kind::Play, None), None);
        fs::write(game.join(LOADER), b"stock").unwrap();
        fs::write(game.join("truekeys.ini"), b"").unwrap();
        assert_eq!(raw(Kind::Play, None), None);
        fs::write(game.join(ORIGINAL), b"stock").unwrap();
        assert_eq!(raw(Kind::Play, None), None);
        fs::write(game.join(LOADER), b"truekeys stand-in").unwrap();
        assert_eq!(raw(Kind::Play, None).as_deref(), Some("0"));
        assert_eq!(raw(Kind::Play, Some("1")), None, "the player's own value is kept");
        assert_eq!(raw(Kind::Shaders, None), None);
    }

    #[test]
    fn the_mfg_unlocker_starts_quiet_and_keeps_what_the_player_set() {
        let ours = "[Overlay]\r\nFirstLaunchMenuShown=1\r\n\r\n[SceneFeed]\r\nEnabled=0\r\n";
        assert_eq!(mfg_ui_settled("").unwrap(), ours);
        assert_eq!(mfg_ui_settled(ours), None);
        assert_eq!(
            mfg_ui_settled("[Overlay]\nLayoutScale=1.5\n\n[Diagnostics]\nLogging=0\n").unwrap(),
            "[Overlay]\r\nLayoutScale=1.5\r\nFirstLaunchMenuShown=1\r\n\r\n[Diagnostics]\r\nLogging=0\r\n\r\n[SceneFeed]\r\nEnabled=0\r\n"
        );
        // The menu's mark is ours to set; the feed stays on for who turned it on.
        assert_eq!(
            mfg_ui_settled("[overlay]\r\nFirstLaunchMenuShown = 0\r\n[scenefeed]\r\nenabled=1\r\n").unwrap(),
            "[overlay]\r\nFirstLaunchMenuShown=1\r\n[scenefeed]\r\nenabled=1\r\n"
        );
        // Only its own section counts.
        assert_eq!(
            mfg_ui_settled("[Keybinds]\nEnabled=1\n[Overlay]\nFirstLaunchMenuShown=1\n[SceneFeed]\nDlss=1\n").unwrap(),
            "[Keybinds]\r\nEnabled=1\r\n[Overlay]\r\nFirstLaunchMenuShown=1\r\n[SceneFeed]\r\nDlss=1\r\nEnabled=0\r\n"
        );
    }

    #[test]
    fn the_mfg_unlockers_settings_are_written_where_it_reads_them() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        settle_mfg_ui(dir);
        assert!(dir.join(MFG_UI_INI).is_file(), "beside the program, until the unlocker has a folder");
        fs::remove_file(dir.join(MFG_UI_INI)).unwrap();
        let own = dir.join("MFG-Unlocker");
        fs::create_dir(&own).unwrap();
        fs::write(own.join(MFG_UI_INI), "[Overlay]\r\nFirstLaunchMenuShown=1\r\nLayoutScale=1.25\r\n").unwrap();
        settle_mfg_ui(dir);
        let text = fs::read_to_string(own.join(MFG_UI_INI)).unwrap();
        assert!(text.contains("LayoutScale=1.25") && text.contains("[SceneFeed]\r\nEnabled=0"), "{text}");
        assert!(!dir.join(MFG_UI_INI).exists());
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
        assert_eq!(mfg_status(&config), MfgStatus { found: true, path: Some(shipped.clone()), streamline: false, xess_pair: false });
        let native = root.join("native");
        fs::create_dir_all(&native).unwrap();
        fs::write(native.join("libxess_fg.dll"), b"fg").unwrap();
        fs::write(native.join("libxell.dll"), b"xell").unwrap();
        assert!(mfg_status(&config).xess_pair, "Native-adjacent upgrade layout is discoverable");
        let source = xemfg::source(&shipped, [root.join("xess"), game.join("bin").join("xess"), native.clone(), game.join("bin")]);
        assert_eq!(source, Some(native));
        fs::write(root.join("streamline").join("sl.interposer.dll"), b"dll").unwrap();
        // (Whether it is switched on is the page's to say.)
        config.launch.use_mfg_unlocker = false;
        assert!(mfg_status(&config).found && mfg_status(&config).streamline);

        let own = temp.path().join("own.dll");
        config.launch.mfg_unlocker = own.clone();
        assert_eq!(mfg_status(&config), MfgStatus { found: false, path: None, streamline: true, xess_pair: false });
        fs::write(&own, b"dll").unwrap();
        assert_eq!(mfg_status(&config).path, Some(own));
    }

    #[test]
    fn the_frame_generation_camera_reaches_play_only_when_it_is_not_the_games_own() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::write(root.join(GAME_EXE), b"exe").unwrap();
        fs::create_dir_all(&root).unwrap();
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
        cfg.launch.fg_camera = config::FG_CAMERA_REAL.into();
        assert_eq!(camera(&cfg, Kind::Play), None);
        cfg.launch.fg_camera = config::FG_CAMERA_PROJECTION.into();
        assert_eq!(camera(&cfg, Kind::Play).as_deref(), Some("projection"));
        for kind in [Kind::Shaders, Kind::Profile] {
            assert_eq!(camera(&cfg, kind), None);
        }
        assert!(is_managed_larp_env("LARP_FG_CAMERA"));

        let cap = |cfg: &Config, kind| {
            let cmd = prepare_command(cfg, root, kind).unwrap();
            cmd.get_envs().find(|(k, _)| *k == "LARP_FRAME_CAP").and_then(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()))
        };
        cfg.launch.frame_cap = config::FRAME_CAP_OFF.into();
        assert_eq!(cap(&cfg, Kind::Play), None);
        for chosen in ["auto", "120"] {
            cfg.launch.frame_cap = chosen.into();
            assert_eq!(cap(&cfg, Kind::Play).as_deref(), Some(chosen));
            for kind in [Kind::Shaders, Kind::Profile] {
                assert_eq!(cap(&cfg, kind), None);
            }
        }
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
            // (A switch of the Debug tab too: only OptiScaler's frame generation on AMD and Intel needs it off, and says so itself.)
            if key == "LARP_NATIVE_STREAMLINE" || YIELDING.contains(&key.as_str()) {
                continue;
            }
            assert!(is_managed_larp_env(key), "{key} is set by prepare_command but not managed");
        }
        for def in SETTINGS {
            if let Some(key) = def.env.filter(|key| *key != STILL_THE_PLAYERS) {
                assert!(is_managed_larp_env(&key.to_ascii_uppercase()), "SETTINGS env key {key} not managed");
            }
        }

        // And what a launch with every optional key turned on really sets.
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        fs::create_dir_all(&root).unwrap();
        let game = temp.path().join("game");
        let runtime = game.join("bin").join("dlss-int8");
        fs::create_dir_all(&runtime).unwrap();
        fs::write(runtime.join("dlssg_sm86.dll"), b"marker").unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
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
        launch.dlss_int8_fg_engine = config::FG_ENGINE_XESS.into();
        launch.ultimate_edition = true;
        launch.allow_tearing = false;
        launch.hide_pipeline_banner = true;
        launch.sharp_shadows = true;
        launch.trophies = true;
        (launch.trophy_size, launch.trophy_place, launch.trophy_volume) = ("small".into(), "top-right".into(), "low".into());
        launch.keyboard_mouse = false;
        launch.ds_triggers = false;
        launch.ds_haptics = false;
        launch.ds_trigger_strength = "weak".into();
        launch.ds_trigger_style = "ps5".into();
        launch.trigger_full_right = "70".into();
        launch.ds_road_feel = "strong".into();
        launch.ds_lightbar = "off".into();
        launch.xbox_led = "dynamic".into();
        launch.xbox_triggers = false;
        launch.ds_speaker = "all".into();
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
        launch.frame_cap = "120".into();
        launch.display = "2".into();
        launch.rr_force = true;
        launch.journal.level = 1;
        let child = prepare_command(&config, &root, Kind::Play).unwrap();
        let set: Vec<String> = child
            .get_envs()
            .filter(|(_, value)| value.is_some())
            .map(|(key, _)| key.to_string_lossy().to_ascii_uppercase())
            .filter(|key| key.starts_with("LARP_") || key.starts_with("TEQUILA_JOURNAL"))
            .collect();
        for key in crate::journal::VARIABLES {
            assert!(set.iter().any(|k| k == key), "{key} not set by the test launch");
        }
        for key in ["LARP_RESOLUTION", "LARP_DISPLAY", "LARP_NO_TEARING", "LARP_HIDE_PIPELINE_BANNER", "LARP_SHADOW_FIX", "LARP_ACHIEVEMENTS", "LARP_ACHIEVEMENT_SIZE", "LARP_ACHIEVEMENT_PLACE", "LARP_ACHIEVEMENT_VOLUME", "LARP_MNK", "LARP_MIP_BIAS", "LARP_DSTORAGE_CACHE_GB", "LARP_DS_SPEAKER", "LARP_DS_PS5_FEEL", "LARP_HAPTICS_GAIN_DB", "LARP_DS_SPEAKER_GAIN_DB", "LARP_HAPTICS_LOG", "LARP_FG_CAMERA", "LARP_FRAME_CAP", "LARP_RR_FORCE", "LARP_DLSS_INT8_FG_ENGINE", "LARP_IMPULSE_TRIGGERS"] {
            assert!(set.iter().any(|k| k == key), "{key} not set by the test launch");
        }
        for key in ["LARP_TEXTURE_POLICY", "LARP_QUAD_PREWARM", "LARP_RAIN_BARRIERS", "LARP_LAZY_PIPELINES"] {
            assert!(!set.iter().any(|k| k == key), "{key} is retired");
        }
        // One that is not managed may be in the Debug tab, and that counts then.
        for key in set.iter().filter(|key| !is_managed_larp_env(key)) {
            config.launch.debug_vars = format!("{key}=7");
            let child = prepare_command(&config, &root, Kind::Play).unwrap();
            let said = child.get_envs().find(|(name, _)| name.eq_ignore_ascii_case(key)).and_then(|(_, value)| value);
            assert_eq!(said, Some(std::ffi::OsStr::new("7")), "{key} is set by prepare_command but not managed");
        }
    }

    #[path = "journal_tests.rs"]
    mod of_the_journal;

    #[test]
    fn a_profile_from_0_7_2_leaves_the_controllers_on() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::write(root.join(GAME_EXE), b"exe").unwrap();
        // As 0.7.2 wrote them: the speaker was a switch, and there was none for the trigger motors.
        let old = r#"{"launch":{"engine":"native","keyboardMouse":true,"dsTriggers":true,"dsHaptics":true,"dsSpeaker":false,
            "dsPoliceRadio":true,"dsSpeakerReviewed":true,"dsPs5Feel":"auto","xboxLed":"auto"}}"#;
        let mut config: Config = serde_json::from_str(old).unwrap();
        config.paths.game_dir = root.to_path_buf();
        config.paths.larp_exe = root.join("tequila.exe");
        config.paths.cache_dir = root.join("cache");
        config.paths.data_dir = root.join("data");
        let child = prepare_command(&config, root, Kind::Play).unwrap();
        for key in [
            "LARP_MNK", "LARP_NO_PADS", "LARP_DUALSENSE", "LARP_DS_SDL", "LARP_GENERIC_PADS", "LARP_HID_PADS", "LARP_PAD_BUTTONS",
            "LARP_SDL_PATH", "LARP_TRUEKEYS", "LARP_DS_TRIGGERS", "LARP_DS_HAPTICS", "LARP_IMPULSE_TRIGGERS",
        ] {
            assert!(!child.get_envs().any(|(name, value)| name == key && value.is_some()), "{key}");
        }
    }

    #[test]
    fn the_trigger_style_and_the_road_feel_are_on_unless_switched_off() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::write(root.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config::default();
        config.paths.game_dir = root.to_path_buf();
        config.paths.larp_exe = root.join("tequila.exe");
        config.paths.cache_dir = root.join("cache");
        config.paths.data_dir = root.join("data");
        let sets = |config: &Config, name: &str| {
            let child = prepare_command(config, root, Kind::Play).unwrap();
            child.get_envs().find(|(key, _)| *key == name).and_then(|(_, value)| value).map(|value| value.to_string_lossy().into_owned())
        };
        assert!(config.launch.ds_triggers && config.launch.ds_haptics);
        assert_eq!((config.launch.ds_trigger_style.as_str(), config.launch.ds_road_feel.as_str()), ("enhanced", "normal"));
        for (style, expected) in [("enhanced", None), ("", None), ("ps5", Some("ps5"))] {
            config.launch.ds_trigger_style = style.into();
            assert_eq!(sets(&config, "LARP_DS_TRIGGER_STYLE").as_deref(), expected, "{style}");
        }
        for (feel, expected) in [("normal", None), ("", None), ("off", Some("off")), ("strong", Some("strong"))] {
            config.launch.ds_road_feel = feel.into();
            assert_eq!(sets(&config, "LARP_DS_ROAD_FEEL").as_deref(), expected, "{feel}");
        }
        assert_eq!(sets(&config, "LARP_DS_KNOCKS"), None, "on in the engine by itself");
        config.launch.ds_knocks = false;
        assert_eq!(sets(&config, "LARP_DS_KNOCKS").as_deref(), Some("0"));
        assert_eq!(sets(&config, "LARP_TRIGGER_FULL_AT"), None, "as the pad says");
        config.launch.trigger_full_right = "70".into();
        assert_eq!(sets(&config, "LARP_TRIGGER_FULL_AT").as_deref(), Some("100,70"));
        config.launch.trigger_full_right = "x".into();
        assert_eq!(sets(&config, "LARP_TRIGGER_FULL_AT"), None);
    }

    #[test]
    fn xbox_triggers_reach_the_engine_only_when_off() {
        use std::ffi::OsStr;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::write(root.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config::default();
        config.paths.game_dir = root.to_path_buf();
        config.paths.larp_exe = root.join("tequila.exe");
        config.paths.cache_dir = root.join("cache");
        config.paths.data_dir = root.join("data");
        for (on, expected) in [(true, None), (false, Some(OsStr::new("0")))] {
            config.launch.xbox_triggers = on;
            let child = prepare_command(&config, root, Kind::Play).unwrap();
            // An inherited value is removed, so only the launcher's own "off" is left.
            let set = child.get_envs().find(|(key, _)| *key == "LARP_IMPULSE_TRIGGERS").and_then(|(_, value)| value);
            assert_eq!(set, expected);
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
        let read = debug_vars("LARP_PANEL_CORNER=top-right");
        assert_eq!((read.active.len(), read.problems.len()), (1, 0), "as v1.0.0 took it");
        for key in [
            "LARP_PIPELINE_WORKERS",
            "LARP_SL_BUFFERS",
            "LARP_RT_FAST_TRACE",
            "LARP_SLFG_NO_CAMERA",
            "LARP_SHADER_OPT",
            "LARP_NO_MODS",
            "LARP_PANEL_CORNER",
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
        fs::create_dir_all(&root).unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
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

        assert_eq!(config.launch.ds_speaker, "off");
        assert_eq!(speaker_env(&config).as_deref(), Some("0"));

        for (choice, says) in [("all", "1"), ("police", "police"), ("off", "0")] {
            config.launch.ds_speaker = choice.into();
            assert_eq!(speaker_env(&config).as_deref(), Some(says));
        }
    }

    #[test]
    fn phone_calls_go_to_the_controller_only_when_switched_on() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        fs::create_dir_all(&root).unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(is_managed_larp_env("LARP_DS_PHONE_CALLS"));
        for (speaker, calls, says) in [
            ("all", false, None),
            ("all", true, Some("1")),
            ("police", true, None),
            ("off", true, None),
        ] {
            config.launch.ds_speaker = speaker.into();
            config.launch.ds_phone_calls = calls;
            let child = prepare_command(&config, &root, Kind::Play).unwrap();
            let value = |name: &str| {
                child.get_envs().find(|(k, _)| k.eq_ignore_ascii_case(name)).and_then(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()))
            };
            assert_eq!(value("LARP_DS_PHONE_CALLS").as_deref(), says, "{speaker} {calls}");
            // The speaker's own choice is the same with and without the calls.
            assert_eq!(value("LARP_DS_SPEAKER").as_deref(), Some(match speaker { "all" => "1", "police" => "police", _ => "0" }));
        }
    }

    #[test]
    fn better_car_feeling_reaches_native_with_the_adaptive_triggers_on() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        fs::create_dir_all(&root).unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(is_managed_larp_env("LARP_DS_CAR_FEEL"));
        for (triggers, feel, says) in [
            (true, false, None),
            (true, true, Some("1")),
            (false, true, None),
        ] {
            config.launch.ds_triggers = triggers;
            config.launch.ds_car_feel = feel;
            let child = prepare_command(&config, &root, Kind::Play).unwrap();
            let value = child
                .get_envs()
                .find(|(k, _)| k.eq_ignore_ascii_case("LARP_DS_CAR_FEEL"))
                .and_then(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()));
            assert_eq!(value.as_deref(), says, "{triggers} {feel}");
        }
    }

    #[test]
    fn fog_filter_reaches_native_once_switched() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        fs::create_dir_all(&root).unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(is_managed_larp_env("LARP_FOG_FILTER"));
        let mut fog = |value: &str| {
            config.launch.fog_filter = value.into();
            let child = prepare_command(&config, &root, Kind::Play).unwrap();
            child
                .get_envs()
                .find(|(key, _)| *key == std::ffi::OsStr::new("LARP_FOG_FILTER"))
                .and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
        };
        assert_eq!(fog(DEFAULT), None, "the F1 menu's own choice counts");
        assert_eq!(fog("on").as_deref(), Some("1"));
        assert_eq!(fog("off").as_deref(), Some("0"));
    }

    /// The Sound page is lines of settings.ini, which the game's menu changes too: a variable would hold them fast there. Whoever sets one of the
    /// variables himself keeps it.
    #[test]
    fn the_sound_reaches_native_in_its_settings_file_and_by_no_variable() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        fs::create_dir_all(&root).unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        let chosen = Values::from([("audio_volume".into(), "45%".into()), ("audio_realtime".into(), "on".into())]);
        crate::settings::save(&config.paths.data_dir, &chosen).unwrap();
        let child = prepare_command(&config, &root, Kind::Play).unwrap();
        let variable = |name: &str| child.get_envs().find(|(key, _)| key.eq_ignore_ascii_case(name)).and_then(|(_, value)| value);
        let folder = PathBuf::from(variable("LARP_DATA_DIR").unwrap());
        let text = fs::read_to_string(folder.join("7952987A").join("settings.ini")).unwrap();
        assert!(text.contains("audio_volume = 45%") && text.contains("audio_realtime = on"), "{text}");
        assert!(child.get_envs().all(|(key, _)| !key.to_string_lossy().to_ascii_uppercase().starts_with("LARP_AUDIO_")));
        assert!(["DEVICE", "VOLUME", "MUTE_BACKGROUND", "SPEAKERS", "LATENCY", "CORES", "REALTIME"].iter().all(|name| !is_managed_larp_env(&format!("LARP_AUDIO_{name}"))));
    }

    /// The same for the upscaler's mode: whatever is saved reaches the game as it is, on both consoles and in both versions.
    #[test]
    fn a_saved_upscaler_mode_reaches_the_game_as_it_is() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        fs::create_dir_all(&root).unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(is_managed_larp_env("LARP_UPSCALER_SCALE"), "one left from outside would win over the file");
        let modes = SETTINGS.iter().find(|def| def.key == "upscaler_mode").unwrap().choices;
        for mode in modes.iter().map(|choice| choice.text) {
            for console in ["series-s", "series-x"] {
                config.launch.console = console.into();
                crate::settings::save(&config.paths.data_dir, &Values::from([("upscaler_mode".into(), mode.into())])).unwrap();
                let child = prepare_command(&config, &root, Kind::Play).unwrap();
                let set = |name: &str| child.get_envs().find(|(key, _)| key.eq_ignore_ascii_case(name)).and_then(|(_, value)| value);
                assert_eq!(set("LARP_UPSCALER_SCALE"), None);
                let text = fs::read_to_string(PathBuf::from(set("LARP_DATA_DIR").unwrap()).join("7952987A").join("settings.ini")).unwrap();
                assert!(text.lines().any(|line| line == format!("upscaler_mode = {mode}")), "{console}: {text}");
            }
        }
    }

    #[test]
    fn a_custom_render_scale_stays_in_the_settings_file() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        fs::create_dir_all(&root).unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        crate::settings::save(&config.paths.data_dir, &Values::from([("upscaler_mode".into(), "0.75".into())])).unwrap();
        let child = prepare_command(&config, &root, Kind::Play).unwrap();
        let set = child.get_envs().find(|(key, _)| key.eq_ignore_ascii_case("LARP_UPSCALER_SCALE")).and_then(|(_, value)| value);
        assert_eq!(set, None, "the game's menu can still pick another");
        assert_eq!(crate::settings::load(&config.paths.data_dir).unwrap()["upscaler_mode"], "0.75");
    }

    #[test]
    fn a_custom_frame_rate_stays_in_the_settings_file() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        fs::create_dir_all(&root).unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(is_managed_larp_env("LARP_FRAME_RATE"), "one left from outside would win over the file");
        for rate in ["117", "45", "60", "240"] {
            crate::settings::save(&config.paths.data_dir, &Values::from([("frame_rate".into(), rate.into())])).unwrap();
            assert_eq!(crate::settings::load(&config.paths.data_dir).unwrap()["frame_rate"], rate);
            let child = prepare_command(&config, &root, Kind::Play).unwrap();
            let set = child.get_envs().find(|(key, _)| key.eq_ignore_ascii_case("LARP_FRAME_RATE")).and_then(|(_, value)| value);
            assert_eq!(set, None, "{rate}: the game's menu can still pick another");
        }
        for bad in ["9", "1001", "45.5", "+45", "045", "fast", ""] {
            assert!(!crate::settings::valid_choice("frame_rate", bad), "{bad:?}");
        }
    }

    #[test]
    fn rr_force_sets_env_only_when_enabled_and_manages_alias() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        fs::create_dir_all(&root).unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(is_managed_larp_env("LARP_RR_FORCE"));
        assert!(is_managed_larp_env("LARP_FORCE_RT"));
        let rr_force_env = |cfg: &Config| {
            let child = prepare_command(cfg, &root, Kind::Play).unwrap();
            child
                .get_envs()
                .find(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case("LARP_RR_FORCE"))
                .and_then(|(_, v)| v.map(|s| s.to_string_lossy().into_owned()))
        };
        assert!(!config.launch.rr_force);
        assert_eq!(rr_force_env(&config), None);
        config.launch.rr_force = true;
        assert_eq!(rr_force_env(&config).as_deref(), Some("1"));
    }

    #[test]
    fn display_env_and_preview_launch_command_are_sorted_and_side_effect_free() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("tequila.exe"), b"exe").unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let cache = temp.path().join("cache-not-created");
        let data = temp.path().join("data-not-created");
        let mut config = Config {
            paths: config::Paths {
                game_dir: game.clone(),
                larp_exe: root.join("tequila.exe"),
                data_dir: data.clone(),
                cache_dir: cache.clone(),
                ..Default::default()
            },
            ..Default::default()
        };
        config.launch.resolution = "2560x1080".into();
        config.launch.display = DEFAULT.into();
        let base_preview = preview_launch_command(&config, temp.path()).unwrap();
        assert!(!cache.exists(), "preview must not create cache_dir");
        assert!(!data.exists(), "preview must not create data_dir");
        assert!(!game.join("bindings.ini").exists(), "preview must not create bindings.ini");
        assert!(!base_preview.env.iter().any(|(k, _)| k == "LARP_DISPLAY"));
        assert!(base_preview.env.iter().any(|(k, v)| k == "LARP_RESOLUTION" && v == "2560x1080"));
        let keys: Vec<&str> = base_preview.env.iter().map(|(k, _)| k.as_str()).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted);

        config.launch.display = "2".into();
        let multi = preview_launch_command(&config, temp.path()).unwrap();
        assert!(!data.exists(), "native preview must not create data_dir");
        assert!(multi.env.iter().any(|(k, v)| k == "LARP_DISPLAY" && v == "2"));
        assert!(multi.env.iter().any(|(k, v)| k == "LARP_ENGINE" && v == "native"));
        assert!(multi.formatted.contains("LARP_DISPLAY=2"));
        assert!(multi.formatted.contains("tequila.exe"));
        assert!(multi.args.iter().any(|a| a == "--execute"));
    }

    #[test]
    fn quote_cli_arg_handles_spaces_trailing_backslashes_quotes_and_metacharacters() {
        assert_eq!(quote_cli_arg("--execute"), "--execute");
        assert_eq!(quote_cli_arg(""), "\"\"");
        assert_eq!(quote_cli_arg(r"C:\My Games\tequila.exe"), r#""C:\My Games\tequila.exe""#);
        assert_eq!(quote_cli_arg(r"C:\My Games\"), r#""C:\My Games\\""#);
        assert_eq!(quote_cli_arg(r#"a\"b"#), r#""a\\\"b""#);
        assert_eq!(quote_cli_arg("$env:PATH&whoami"), r#""$env:PATH&whoami""#);
        assert_eq!(quote_cli_arg("a\nb"), "\"a b\"");
    }

    #[test]
    fn ps_single_quote_preserves_quotes_typographic_quotes_dollars_backticks_and_unicode() {
        assert_eq!(ps_single_quote("$env:USERPROFILE`n"), "'$env:USERPROFILE`n'");
        assert_eq!(
            ps_single_quote("C:\\Users\\O'Neil \u{2018}Test\u{2019} \u{201a}日本語\u{201b}\\$a`b"),
            "'C:\\Users\\O''Neil \u{2018}\u{2018}Test\u{2019}\u{2019} \u{201a}\u{201a}日本語\u{201b}\u{201b}\\$a`b'"
        );
    }

    #[test]
    fn preview_launch_command_deduplicates_larp_env_case_insensitively() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("launcher");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("tequila.exe"), b"exe").unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"exe").unwrap();
        let mut config = Config {
            paths: config::Paths {
                game_dir: game,
                larp_exe: root.join("tequila.exe"),
                data_dir: temp.path().join("data-unused"),
                cache_dir: temp.path().join("cache-unused"),
                ..Default::default()
            },
            ..Default::default()
        };
        config.launch.display = "3".into();
        config.launch.debug_vars = "larp_log=debug\nLARP_DISPLAY=2".into();
        let preview = preview_launch_command(&config, temp.path()).unwrap();
        assert_eq!(
            preview.env.iter().filter(|(k, _)| k.eq_ignore_ascii_case("LARP_DISPLAY")).count(),
            1
        );
        assert_eq!(
            preview.env.iter().filter(|(k, _)| k.eq_ignore_ascii_case("LARP_LOG")).count(),
            1
        );
        assert!(!temp.path().join("data-unused").exists());
        assert!(!temp.path().join("cache-unused").exists());
    }
}
