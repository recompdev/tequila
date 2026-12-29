use std::{
    env, fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::settings::{self, DEFAULT, SETTINGS};

pub const GAME_EXE: &str = "game_scarlett_master.exe";
/// The game as a Windows program of its own (`native.rs`), or the console's program run by `tequila.exe`.
/// The words `LARP_ENGINE` takes.
pub const ENGINE_NATIVE: &str = "native";
pub const ENGINE_CLASSIC: &str = "classic";
/// What new profiles, and those from before the choice, start with.
pub const DEFAULT_ENGINE: &str = ENGINE_CLASSIC;

/// LARP_BINDINGS_COMPAT=0 restores strict parsing without changing the player's bindings.
pub fn third_party_bindings() -> bool {
    !env::var("LARP_BINDINGS_COMPAT").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// What DLSS Frame Generation is told of the camera, in the words `LARP_FG_CAMERA` takes: the game's own, or one that
/// never moves. Both engines read it while they run: no shader is made again for it.
pub const FG_CAMERA_REAL: &str = "real";
pub const FG_CAMERA_PROJECTION: &str = "projection";

/// The cap on all pictures shown, the generated ones too, in the words `LARP_FRAME_CAP` takes: none, somewhat below the
/// screen's refresh, or so many a second.
pub const FRAME_CAP_OFF: &str = "off";
pub const FRAME_CAPS: [&str; 10] = [FRAME_CAP_OFF, "auto", "30", "60", "90", "120", "144", "165", "180", "240"];
/// The engines of the DLSS INT8 package's frame generation, in the words `LARP_DLSS_INT8_FG_ENGINE` takes.
pub const FG_ENGINE_DLSS: &str = "dlss";
pub const FG_ENGINE_XESS: &str = "xess";
pub const THEME_TOKENS: &[&str] = &[
    "bg",
    "bg-elevated",
    "surface",
    "surface-hover",
    "border",
    "border-strong",
    "fg",
    "fg-muted",
    "fg-subtle",
    "accent",
    "accent-fg",
    "ok",
    "warn",
    "danger",
];

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Paths {
    pub game_dir: PathBuf,
    pub larp_exe: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub bindings: PathBuf,
    pub shader_replace: PathBuf,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
// Serde's remote derive lets the trait implementations below combine the
// numeric import field and named modes into a single wire value.
#[serde(remote = "Self", default, rename_all = "camelCase")]
pub struct LaunchOptions {
    /// Which version of the game Play starts: [`ENGINE_NATIVE`] or [`ENGINE_CLASSIC`].
    pub engine: String,
    pub console: String,
    pub resolution: String,
    pub skip_intro: bool,
    pub fast_startup: bool,
    pub stream_budget: Option<u64>,
    pub card_budget: Option<u64>,
    pub kept_mips_mb: Option<u64>,
    pub texture_policy: Option<String>,
    pub quad_prewarm: bool,
    /// Set once quad prewarm was checked against the 0.4.1 RAM threshold.
    /// Missing in older files: those are checked once by [`review_prewarm`].
    #[serde(default)]
    pub prewarm_reviewed: bool,
    pub rain_barriers: Option<String>,
    /// Classic AMD RX 6000 (RDNA 2) foliage outline fix (`LARP_KILLS_GO_ON=all`, adapted from zadyma / mati Classic).
    /// Off by default leaves `LARP_KILLS_GO_ON` unset so non-RX-6000 AMD cards keep 0.8's built-in default.
    pub amd_foliage_fix: bool,
    /// Native AMD RX 6000 (RDNA 2) ray-tracing shadow fixes (`LARP_RDNA2_BENT_CONES`, `LARP_RDNA2_NIGHT_SHADOWS`, by zadyma).
    /// On by default; when off, passes `=0` for both variables so Native runs the unpatched pack shaders.
    pub rdna2_shadow_fix: bool,
    pub ultimate_edition: bool,
    pub vice_city_pack: bool,
    pub dlss_preset: String,
    pub rr_preset: String,
    pub dlss_int8: String,
    /// What the DLSS INT8 package makes the pictures between two with (`LARP_DLSS_INT8_FG_ENGINE`):
    /// [`FG_ENGINE_DLSS`], as it always did, or [`FG_ENGINE_XESS`]. Missing in older files: DLSS.
    pub dlss_int8_fg_engine: String,
    pub rt: String,
    /// 0.8.0's own switch for what is Ray Reconstruction's "force on" now (`LARP_RR_FORCE=1`). It has no row
    /// any more: [`settings::take_over_rr_force`] moves it into the setting.
    #[serde(default)]
    pub rr_force: bool,
    /// Native's Fog and smoke filter (`LARP_FOG_FILTER`), off by itself. `default`: never switched here, so
    /// the game's F1 menu decides; `on` and `off` go before what that menu keeps.
    pub fog_filter: String,
    // The profile importer constructs and reads this numeric override directly.
    // Both forms share one JSON key and only one value reaches the engine.
    #[serde(skip)]
    pub mip_bias: Option<f32>,
    #[serde(
        rename = "mipBias",
        deserialize_with = "deserialize_mip_bias",
        getter = "LaunchOptions::mip_bias_value"
    )]
    pub mip_bias_mode: String,
    pub prepare_mode: String,
    pub subrender_workers: u8,
    /// Experimental CPU profile (`cpu_profile.rs`). "custom" keeps the manual
    /// worker / async compute settings; missing in older files means custom.
    pub cpu_profile: String,
    /// Set once the worker count was checked against async compute (0.3.0).
    /// Missing in older files: those are checked once by [`review_workers`].
    #[serde(default)]
    pub workers_reviewed: bool,
    pub lazy_pipelines: bool,
    pub perf_overlay: bool,
    /// Hides the "Compiling pipelines" bar of the game (`LARP_HIDE_PIPELINE_BANNER`).
    pub hide_pipeline_banner: bool,
    /// The game's trophies are kept on this PC and announced (`LARP_ACHIEVEMENTS=1`).
    pub trophies: bool,
    /// The notice of an unlocked one: [`TROPHY_SIZES`], [`TROPHY_PLACES`] and [`TROPHY_VOLUMES`].
    pub trophy_size: String,
    pub trophy_place: String,
    pub trophy_volume: String,
    /// Off leaves the game to controllers alone and the cursor free (`LARP_MNK=0`).
    pub keyboard_mouse: bool,
    pub ultrawide: bool,
    pub allow_tearing: bool,
    pub vsync: bool,
    pub async_compute: bool,
    /// Light from other surfaces keeps more of the frames before, in the native version (`LARP_STEADY_INDIRECT_LIGHT`). Off by default from 0.8.1.
    pub steady_light: bool,
    /// Set once Steady Indirect Light was checked against the 0.8.1 opt-in default.
    /// Missing in older files: those are switched off once by [`review_steady_light`].
    #[serde(default)]
    pub steady_light_reviewed: bool,
    /// Cars and pedestrians enter ray-traced reflections from farther away (`LARP_RT_FAR_OBJECTS`). Opt-in, native only.
    #[serde(default)]
    pub rt_far_objects: bool,
    /// The dynamic weather fix (`LARP_WEATHER_FIX`), on by default from 0.4.4.
    pub weather_fix: bool,
    /// Opt-in sharp sun (CSM) and nighttime local shadows (`LARP_SHADOW_FIX=1`, Peacerabbit).
    #[serde(default)]
    pub sharp_shadows: bool,
    /// Set once the weather fix was checked against the 0.4.4 default.
    /// Missing in older files: those are checked once by [`review_weather_fix`].
    #[serde(default)]
    pub weather_fix_reviewed: bool,
    /// Set once the console was checked against the 0.5.1 default (Series X from
    /// 12 GB cards). Missing in older files: those are checked once by [`review_console`].
    #[serde(default)]
    pub console_reviewed: bool,
    pub ds_triggers: bool,
    pub ds_trigger_strength: String,
    pub ds_lightbar: String,
    pub xbox_led: String,
    /// Off stops the Xbox trigger motors alone (`LARP_IMPULSE_TRIGGERS=0`); grip rumble stays.
    pub xbox_triggers: bool,
    pub ds_haptics: bool,
    /// What plays on the DualSense's own speaker: "off", "police" (the police radio alone) or "all".
    #[serde(deserialize_with = "ds_speaker_choice")]
    pub ds_speaker: String,
    /// Set once the DualSense speaker was checked against the post-0.6.0
    /// opt-in default. Missing in 0.6.0 files: checked once by [`review_ds_speaker`].
    #[serde(default)]
    pub ds_speaker_reviewed: bool,
    pub ds_ps5_feel: String,
    pub ds_haptics_gain_db: Option<i32>,
    pub ds_speaker_gain_db: Option<i32>,
    pub ds_haptics_log: bool,
    pub dstorage_cache_gb: Option<u64>,
    pub use_mfg_unlocker: bool,
    pub mfg_unlocker: PathBuf,
    /// The MFG Unlocker makes its pictures with Intel's XeSS ("XeMFG standalone", `xemfg.rs`). Off by default.
    pub xemfg_standalone: bool,
    /// [`FG_CAMERA_REAL`] or [`FG_CAMERA_PROJECTION`]. Missing in files from before 0.7.0: real.
    pub fg_camera: String,
    /// One of [`FRAME_CAPS`]. Missing in files from before 0.8.2-rc5: off.
    pub frame_cap: String,
    /// The Debug tab's text ([`crate::debug_vars`]), one variable to a line.
    pub debug_vars: String,
    /// Updates may also be the dev and release-candidate builds of [`crate::updater::DEV_REPO`]. On by default,
    /// also for files from before the option. Off: that repository is not asked at all.
    pub allow_dev_updates: bool,
}

fn deserialize_mip_bias<'de, D: serde::Deserializer<'de>>(input: D) -> Result<String, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Bias {
        Text(String),
        Number(f32),
    }
    Ok(match Option::<Bias>::deserialize(input)? {
        Some(Bias::Text(value)) => value.trim().to_owned(),
        Some(Bias::Number(value)) => value.to_string(),
        None => "stable".into(),
    })
}

impl<'de> Deserialize<'de> for LaunchOptions {
    fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        let mut options = LaunchOptions::deserialize(input)?;
        if let Ok(offset) = options.mip_bias_mode.parse::<f32>() {
            options.mip_bias = Some(offset);
            options.mip_bias_mode = "stable".into();
        }
        Ok(options)
    }
}

impl Serialize for LaunchOptions {
    fn serialize<S: serde::Serializer>(&self, output: S) -> Result<S::Ok, S::Error> {
        LaunchOptions::serialize(self, output)
    }
}

impl LaunchOptions {
    pub fn mip_bias_value(&self) -> String {
        self.mip_bias
            .map_or_else(|| self.mip_bias_mode.clone(), |v| v.to_string())
    }
}

/// Quad prewarm doubles the startup quad-mask pipelines. At 32 GiB that
/// pushed the driver cache and the title's working set into paging while the
/// list compiled, so the default is on only above 32 GiB (40 GiB and up).
fn prewarm_for_ram(bytes: u64) -> bool {
    bytes >= 40 * (1 << 30)
}

#[cfg(windows)]
pub(crate) fn host_ram() -> u64 {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut memory = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: the writable buffer has the size recorded in dwLength.
    unsafe { GlobalMemoryStatusEx(&mut memory) }.map_or(0, |_| memory.ullTotalPhys)
}

#[cfg(target_os = "linux")]
pub(crate) fn host_ram() -> u64 {
    crate::platform::linux::host_ram()
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(crate) fn host_ram() -> u64 {
    0
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            engine: DEFAULT_ENGINE.into(),
            console: default_console().into(),
            resolution: DEFAULT.into(),
            skip_intro: true,
            fast_startup: true,
            stream_budget: None,
            card_budget: None,
            kept_mips_mb: None,
            texture_policy: None,
            quad_prewarm: prewarm_for_ram(host_ram()),
            prewarm_reviewed: true,
            rain_barriers: None,
            amd_foliage_fix: false,
            rdna2_shadow_fix: true,
            ultimate_edition: false,
            vice_city_pack: false,
            dlss_preset: DEFAULT.into(),
            rr_preset: DEFAULT.into(),
            dlss_int8: "off".into(),
            dlss_int8_fg_engine: FG_ENGINE_DLSS.into(),
            rt: "hardware".into(),
            rr_force: false,
            fog_filter: DEFAULT.into(),
            mip_bias: None,
            mip_bias_mode: "stable".into(),
            prepare_mode: "fast".into(),
            cpu_profile: "custom".into(),
            subrender_workers: 0, // Auto. Keep explicit 5..=8 choices in existing profiles.
            workers_reviewed: true,
            lazy_pipelines: false,
            perf_overlay: false,
            hide_pipeline_banner: false,
            trophies: true,
            trophy_size: TROPHY_SIZES[0].into(),
            trophy_place: TROPHY_PLACES[0].into(),
            trophy_volume: TROPHY_VOLUMES[0].0.into(),
            keyboard_mouse: true,
            ultrawide: false,
            allow_tearing: true,
            vsync: false,
            async_compute: true,
            steady_light: false,
            steady_light_reviewed: true,
            rt_far_objects: false,
            weather_fix: true,
            sharp_shadows: false,
            weather_fix_reviewed: true,
            console_reviewed: true,
            ds_triggers: true,
            ds_trigger_strength: "strong".into(),
            ds_lightbar: "dynamic".into(),
            xbox_led: "auto".into(),
            xbox_triggers: true,
            ds_haptics: true,
            ds_speaker: "off".into(),
            ds_speaker_reviewed: true,
            ds_ps5_feel: "auto".into(),
            ds_haptics_gain_db: None,
            ds_speaker_gain_db: None,
            ds_haptics_log: false,
            dstorage_cache_gb: None,
            use_mfg_unlocker: true,
            mfg_unlocker: PathBuf::new(),
            xemfg_standalone: false,
            fg_camera: FG_CAMERA_REAL.into(),
            frame_cap: FRAME_CAP_OFF.into(),
            debug_vars: String::new(),
            allow_dev_updates: true,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Theme {
    pub preset: String,
    pub colors: settings::Values,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            preset: "sunset".into(),
            colors: Default::default(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DiscordRpc {
    pub enabled: bool,
    /// Optional local override for the Discord Application ID (blank uses the
    /// build-time or server-provided ID).
    pub client_id: String,
    /// Optional HTTPS URL returning `{ "clientId": "...", "largeImage": "...", "largeText": "..." }`.
    /// When blank, uses `TEQUILA_DISCORD_CONFIG_URL` or the repository's `discord-rpc.json`.
    pub config_url: String,
    pub show_activity: bool,
}

impl Default for DiscordRpc {
    fn default() -> Self {
        Self {
            enabled: false,
            client_id: String::new(),
            config_url: String::new(),
            show_activity: true,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LinuxRunnerConfig {
    /// `"auto"` (Proton via umu-run, falling back to Wine), `"proton"`, or `"wine"`.
    pub runner: String,
    /// Optional Proton installation folder (overrides Steam auto-detection; `PROTONPATH` env wins).
    pub proton_path: PathBuf,
    /// Optional Wine/Proton prefix folder (`WINEPREFIX` env wins).
    pub wine_prefix: PathBuf,
}

impl Default for LinuxRunnerConfig {
    fn default() -> Self {
        Self {
            runner: "auto".into(),
            proton_path: PathBuf::new(),
            wine_prefix: PathBuf::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Config {
    pub paths: Paths,
    pub launch: LaunchOptions,
    pub theme: Theme,
    pub discord: DiscordRpc,
    pub linux: LinuxRunnerConfig,
}

impl Config {
    pub fn initial(base: &Path) -> Self {
        let from_env = |key| {
            env::var_os(key)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let cwd = env::current_dir().ok();
        let launcher = env::current_exe().ok();
        let beside = launcher.as_deref().and_then(Path::parent);
        let game_dir = from_env("LARP_GAME_DIR")
            .or_else(|| {
                [cwd.as_deref(), beside, beside.and_then(Path::parent)]
                    .into_iter()
                    .flatten()
                    .find(|dir| dir.join(GAME_EXE).is_file())
                    .map(Path::to_owned)
            })
            .unwrap_or_default();
        let larp_exe = [beside, cwd.as_deref(), Some(game_dir.as_path())]
            .into_iter()
            .flatten()
            .filter(|dir| !dir.as_os_str().is_empty())
            .flat_map(|dir| {
                [
                    dir.join("tequila.exe"),
                    dir.join("bin").join("tequila.exe"),
                    dir.join("vodka.exe"),
                    dir.join("bin").join("vodka.exe"),
                    dir.join("larp.exe"),
                    dir.join("bin").join("larp.exe"),
                ]
            })
            .find(|file| file.is_file())
            .unwrap_or_default();
        let bindings = from_env("LARP_MNK_BINDINGS").unwrap_or_else(|| {
            let file = game_dir.join("bindings.ini");
            if file.is_absolute() && file.is_file() {
                file
            } else {
                PathBuf::new()
            }
        });
        let data_dir = from_env("LARP_DATA_DIR").unwrap_or_else(|| {
            let packaged = game_dir.join("data");
            if packaged.is_absolute() && packaged.is_dir() {
                packaged
            } else {
                base.join("data")
            }
        });
        Self {
            paths: Paths {
                game_dir,
                larp_exe,
                data_dir,
                bindings,
                cache_dir: from_env("LARP_CACHE_DIR").unwrap_or_else(|| base.join("cache")),
                shader_replace: from_env("LARP_SHADER_REPLACE").unwrap_or_default(),
            },
            ..Self::default()
        }
    }

    pub fn load(base: &Path) -> Result<Self> {
        let path = base.join("launcher-config.json");
        match fs::read(&path) {
            Ok(bytes) => {
                let mut config = Self::parse_saved(&bytes)
                    .with_context(|| format!("Reading {}", path.display()))?;
                let beside = env::current_exe()
                    .ok()
                    .and_then(|exe| exe.parent().map(Path::to_owned));
                let mut dirty = migrate_core_exe(&mut config.paths, beside.as_deref());
                if let Some(dir) = beside.as_deref()
                    && follow_matching_engine(
                        &mut config.paths,
                        dir,
                        env!("TEQUILA_BUILD_ID"),
                        crate::updater::installed_build_id,
                    )
                {
                    eprintln!(
                        "launcher: the saved tequila.exe is from another release; using the one beside this launcher ({})",
                        config.paths.larp_exe.display()
                    );
                    dirty = true;
                }
                if migrate_vk_cache_dir(&mut config.paths, base) {
                    eprintln!(
                        "launcher: shader cache directory moved from vk's profile to {} \
                         (vk's own cache is left untouched)",
                        config.paths.cache_dir.display()
                    );
                    dirty = true;
                }
                let clamped = match config.launch.subrender_workers {
                    0 => 0,
                    n => n.clamp(5, 8),
                };
                if clamped != config.launch.subrender_workers {
                    config.launch.subrender_workers = clamped;
                    dirty = true;
                }
                if !config.launch.workers_reviewed {
                    if review_workers(&mut config.launch) {
                        eprintln!(
                            "launcher: subrender workers moved from an inherited explicit count to Auto: \
                             more than 5 workers turn the game's async compute off (1 + 2n > 12 context slots); \
                             Auto still runs 8 when async_compute_enabled is off in settings.ini"
                        );
                    }
                    dirty = true;
                }
                if !config.launch.prewarm_reviewed {
                    if review_prewarm(&mut config.launch, host_ram()) {
                        eprintln!(
                            "launcher: quad prewarm turned off: profiles before 0.4.1 enabled it from 24 GiB, \
                             it now defaults on only above 32 GiB of RAM; it can be turned back on in Settings"
                        );
                    }
                    dirty = true;
                }
                if !config.launch.weather_fix_reviewed {
                    if review_weather_fix(&mut config.launch) {
                        eprintln!(
                            "launcher: dynamic weather fix turned on: profiles before 0.4.4 saved it off by default,                              it is now on by default; it can be turned back off in Settings"
                        );
                    }
                    dirty = true;
                }
                if !config.launch.steady_light_reviewed {
                    if review_steady_light(&mut config.launch) {
                        eprintln!(
                            "launcher: steady indirect light turned off: profiles before 0.8.1 saved it on by default; \
                             it is now opt-in and can be turned back on in Settings"
                        );
                    }
                    dirty = true;
                }
                if !config.launch.console_reviewed {
                    if review_console(&mut config.launch, crate::settings::detected_vram()) {
                        eprintln!(
                            "launcher: console moved from Series S to Series X: before 0.5.1 Series S only \
                             shrank the game's texture pool (blurry cars and faces) without lowering its \
                             graphics; it can be chosen again, and now applies a lighter preset"
                        );
                    }
                    dirty = true;
                }
                if !config.launch.ds_speaker_reviewed {
                    if review_ds_speaker(&mut config.launch) {
                        eprintln!(
                            "launcher: DualSense speaker turned off by default: phone and UI sounds now \
                             stay on your main output or headphones instead of routing to the controller \
                             speaker; turn it back on in Controls"
                        );
                    }
                    dirty = true;
                }
                if config.launch.rt != "hardware" {
                    config.launch.rt = "hardware".into();
                    dirty = true;
                }
                if config.launch.cpu_profile == crate::cpu_profile::RETIRED_HYBRID_LARGE {
                    config.launch.cpu_profile = "hybrid".into();
                    dirty = true;
                }
                dirty |= config.repair_values();
                if config.launch.drop_idle_card_budget(crate::settings::detected_vram) {
                    eprintln!("launcher: Card VRAM Budget set back to Auto: the saved limit was not below what the graphics card has");
                    dirty = true;
                }
                if dirty && let Err(error) = config.save(base) {
                    eprintln!("launcher: could not save the repaired configuration: {error:#}");
                }
                Ok(config)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::initial(base)),
            Err(error) => Err(error).with_context(|| format!("Opening {}", path.display())),
        }
    }

    pub fn save(&self, base: &Path) -> Result<()> {
        self.validate()?;
        let mut bytes = serde_json::to_vec_pretty(self)?;
        bytes.push(b'\n');
        let path = base.join("launcher-config.json");
        // A file that does not read made the launcher start on defaults: it is kept beside, before the first save
        // replaces it, so the player can still get their settings back.
        if let Ok(original) = fs::read(&path)
            && Self::parse_saved(&original).is_err()
        {
            backup_unreadable(&path, &original)?;
        }
        settings::atomic_write(&path, &bytes)
    }

    pub(crate) fn parse_saved(bytes: &[u8]) -> Result<Self> {
        // Windows editors may add a UTF-8 byte order mark on each save.
        let json = std::str::from_utf8(bytes)?;
        Ok(serde_json::from_str(json.trim_start_matches('\u{feff}'))?)
    }

    /// A file of another version, or one edited by hand, can hold values this build rejects. Each goes back to its
    /// default, so that one of them does not block every save and the Play button. Whether one did.
    /// (From VK v0.9.0 d601add, GPL-3.0-or-later.)
    pub(crate) fn repair_values(&mut self) -> bool {
        let before = self.clone();
        let defaults = LaunchOptions::default();
        let launch = &mut self.launch;
        if !engine_supported(&launch.engine) {
            launch.engine = defaults.engine;
        }
        if !console_supported(&launch.console) {
            launch.console = defaults.console;
        }
        if !resolution_supported(&launch.resolution) {
            launch.resolution = defaults.resolution;
        }
        if !dlss_preset_supported(&launch.dlss_preset) {
            launch.dlss_preset = defaults.dlss_preset;
        }
        if !rr_preset_supported(&launch.rr_preset) {
            launch.rr_preset = defaults.rr_preset;
        }
        if !fog_filter_supported(&launch.fog_filter) {
            launch.fog_filter = defaults.fog_filter;
        }
        if !dlss_int8_supported(&launch.dlss_int8) {
            launch.dlss_int8 = defaults.dlss_int8;
        }
        if !fg_engine_supported(&launch.dlss_int8_fg_engine) {
            launch.dlss_int8_fg_engine = defaults.dlss_int8_fg_engine;
        }
        if !prepare_mode_supported(&launch.prepare_mode) {
            launch.prepare_mode = defaults.prepare_mode;
        }
        if !mip_bias_mode_supported(&launch.mip_bias_mode) {
            launch.mip_bias_mode = defaults.mip_bias_mode;
        }
        if !crate::cpu_profile::is_known(&launch.cpu_profile) {
            launch.cpu_profile = defaults.cpu_profile;
        }
        if !fg_camera_supported(&launch.fg_camera) {
            launch.fg_camera = defaults.fg_camera;
        }
        if !FRAME_CAPS.contains(&launch.frame_cap.as_str()) {
            launch.frame_cap = defaults.frame_cap;
        }
        if !TROPHY_SIZES.contains(&launch.trophy_size.as_str()) {
            launch.trophy_size = defaults.trophy_size;
        }
        if !TROPHY_PLACES.contains(&launch.trophy_place.as_str()) {
            launch.trophy_place = defaults.trophy_place;
        }
        if trophy_volume(&launch.trophy_volume).is_none() {
            launch.trophy_volume = defaults.trophy_volume;
        }
        launch.mip_bias = launch.mip_bias.filter(|value| value.is_finite());
        launch.texture_policy = launch.texture_policy.take().filter(|v| texture_policy_supported(v));
        launch.rain_barriers = launch.rain_barriers.take().filter(|v| rain_barriers_supported(v));
        for budget in [&mut launch.stream_budget, &mut launch.card_budget, &mut launch.kept_mips_mb] {
            *budget = budget.filter(|&amount| budget_mb_supported(amount));
        }
        launch.dstorage_cache_gb = launch.dstorage_cache_gb.filter(|&amount| dstorage_supported(amount));
        if !theme_preset_supported(&self.theme.preset) {
            self.theme.preset = Theme::default().preset;
        }
        self.theme.colors.retain(|key, value| theme_color_supported(key, value));
        *self != before
    }

    pub fn validate(&self) -> Result<()> {
        let options = &self.launch;
        ensure!(engine_supported(&options.engine), "Choose a game engine");
        ensure!(console_supported(&options.console), "Choose a console");
        ensure!(resolution_supported(&options.resolution), "Choose a supported resolution");
        ensure!(dlss_preset_supported(&options.dlss_preset), "Choose a supported DLSS preset");
        ensure!(rr_preset_supported(&options.rr_preset), "Choose a supported Ray Reconstruction preset");
        ensure!(fog_filter_supported(&options.fog_filter), "Turn the fog and smoke filter on or off");
        ensure!(dlss_int8_supported(&options.dlss_int8), "Choose a supported DLSS INT8 mode");
        ensure!(fg_engine_supported(&options.dlss_int8_fg_engine), "Choose DLSS or XeSS for DLSS INT8 frame generation");
        ensure!(
            matches!(options.rt.as_str(), "hardware" | "off"),
            "Choose a ray tracing mode"
        );
        ensure!(
            options.mip_bias.is_none_or(f32::is_finite) && mip_bias_mode_supported(&options.mip_bias_mode),
            "Choose a mip bias mode or enter a finite offset"
        );
        ensure!(prepare_mode_supported(&options.prepare_mode), "Choose a shader preparation mode");
        ensure!(options.texture_policy.as_deref().is_none_or(texture_policy_supported), "Choose a supported texture policy");
        ensure!(options.rain_barriers.as_deref().is_none_or(rain_barriers_supported), "Choose a supported rain barrier mode");
        ensure!(
            matches!(options.subrender_workers, 0 | 5..=8),
            "Choose Auto or 5 to 8 subrender workers"
        );
        ensure!(
            crate::cpu_profile::is_known(&options.cpu_profile),
            "Choose a supported CPU profile"
        );
        ensure!(fg_camera_supported(&options.fg_camera), "Choose a supported Frame Generation camera");
        ensure!(FRAME_CAPS.contains(&options.frame_cap.as_str()), "Choose a supported total FPS cap");
        ensure!(
            TROPHY_SIZES.contains(&options.trophy_size.as_str())
                && TROPHY_PLACES.contains(&options.trophy_place.as_str())
                && trophy_volume(&options.trophy_volume).is_some(),
            "Choose a supported size, place and volume for the trophies"
        );
        for (label, value) in [
            ("Stream budget", options.stream_budget),
            ("Card budget", options.card_budget),
            ("Kept mips budget", options.kept_mips_mb),
        ] {
            ensure!(
                value.is_none_or(budget_mb_supported),
                "{label} must be a positive number of MB"
            );
        }
        ensure!(
            options.dstorage_cache_gb.is_none_or(dstorage_supported),
            "DirectStorage cache cap is too large"
        );
        ensure!(theme_preset_supported(&self.theme.preset), "Unknown theme");
        for (key, value) in &self.theme.colors {
            ensure!(theme_color_supported(key, value), "Invalid theme color {key}");
        }
        let client_id = self.discord.client_id.trim();
        ensure!(
            client_id.is_empty()
                || ((10..=24).contains(&client_id.len())
                    && client_id.bytes().all(|b| b.is_ascii_digit())),
            "Discord Application ID must be digits only (10–24 characters) or blank"
        );
        let config_url = self.discord.config_url.trim();
        ensure!(
            config_url.is_empty() || config_url.starts_with("https://"),
            "Discord RPC config URL must use https:// or be blank"
        );
        Ok(())
    }
}

// The values `Config::validate` takes, and `Config::repair_values` keeps.

fn engine_supported(engine: &str) -> bool {
    matches!(engine, ENGINE_NATIVE | ENGINE_CLASSIC)
}

fn fg_camera_supported(value: &str) -> bool {
    matches!(value, FG_CAMERA_REAL | FG_CAMERA_PROJECTION)
}

/// What the engines take for the notice of a trophy, each with its default first.
pub const TROPHY_SIZES: [&str; 3] = ["normal", "small", "large"];
pub const TROPHY_PLACES: [&str; 6] = ["top", "top-left", "top-right", "bottom-left", "bottom", "bottom-right"];
/// How loud it is, out of 100. (As in `launcher/src/trophies/trophies.ts`.)
const TROPHY_VOLUMES: [(&str, u8); 4] = [("normal", 50), ("off", 0), ("low", 25), ("high", 85)];

pub fn trophy_volume(name: &str) -> Option<u8> {
    TROPHY_VOLUMES.iter().find(|(known, _)| *known == name).map(|&(_, volume)| volume)
}

fn console_supported(value: &str) -> bool {
    matches!(value, "series-x" | "series-s")
}

fn resolution_supported(value: &str) -> bool {
    value == DEFAULT
        || SETTINGS
            .iter()
            .any(|def| def.key == "resolution" && def.choices.iter().any(|choice| choice.text == value))
}

fn dlss_preset_supported(value: &str) -> bool {
    matches!(value, "default" | "O" | "N" | "M" | "L" | "K" | "J" | "E" | "D" | "C" | "B" | "A")
}

fn rr_preset_supported(value: &str) -> bool {
    matches!(value, DEFAULT | "D" | "E" | "F")
}

fn fog_filter_supported(value: &str) -> bool {
    matches!(value, DEFAULT | "off" | "on")
}

fn dlss_int8_supported(value: &str) -> bool {
    matches!(value, "off" | "auto-precision" | "auto-performance" | "m-int8" | "m-perf" | "l-int8" | "l-perf")
}

fn fg_engine_supported(value: &str) -> bool {
    matches!(value, FG_ENGINE_DLSS | FG_ENGINE_XESS)
}

fn mip_bias_mode_supported(value: &str) -> bool {
    matches!(value, "stable" | "auto-soft" | "auto" | "off")
}

fn prepare_mode_supported(value: &str) -> bool {
    matches!(value, "fast" | "balanced" | "full")
}

fn texture_policy_supported(value: &str) -> bool {
    matches!(value, "vram" | "full")
}

fn rain_barriers_supported(value: &str) -> bool {
    value == "off"
}

impl LaunchOptions {
    /// A Card VRAM Budget not below the card's own memory limits nothing: both versions go by the lower of it and what
    /// Windows gives. It can come from another PC (a shared settings file) and reads as if the player had raised the
    /// budget, so it goes back to Auto. `vram`: the card's bytes, 0 when unknown, asked only when there is a limit. Returns
    /// whether it did.
    pub(crate) fn drop_idle_card_budget(&mut self, vram: impl FnOnce() -> u64) -> bool {
        let idle = self.card_budget.is_some_and(|mib| match vram() {
            0 => false,
            bytes => mib >= bytes >> 20,
        });
        if idle {
            self.card_budget = None;
        }
        idle
    }
}

fn budget_mb_supported(amount: u64) -> bool {
    (1..=(u64::MAX >> 20)).contains(&amount)
}

fn dstorage_supported(amount: u64) -> bool {
    amount <= (u64::MAX >> 30)
}

fn theme_preset_supported(value: &str) -> bool {
    matches!(value, "sunset" | "ember" | "obsidian" | "paper" | "zinc" | "chalk")
}

fn theme_color_supported(key: &str, value: &str) -> bool {
    let digits = value.strip_prefix('#').unwrap_or("");
    THEME_TOKENS.contains(&key) && digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit())
}

/// Keeps the bytes of a configuration that does not read, beside it: `launcher-config.json.bak`, then `.bak.1` and so
/// on, never over an earlier one. (From VK v0.9.0 4740ce7, GPL-3.0-or-later.)
fn backup_unreadable(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    for index in 0u64.. {
        let backup = path.with_file_name(match index {
            0 => "launcher-config.json.bak".to_owned(),
            n => format!("launcher-config.json.bak.{n}"),
        });
        let context = || format!("Keeping the unreadable {} as {}", path.display(), backup.display());
        let mut file = match fs::File::create_new(&backup) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error).with_context(context),
        };
        if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
            drop(file);
            let _ = fs::remove_file(&backup);
            return Err(error).with_context(context);
        }
        eprintln!("launcher: kept the unreadable {} as {}", path.display(), backup.display());
        return Ok(());
    }
    unreachable!("a free backup name always exists")
}

pub fn absolute(path: &Path) -> Result<PathBuf> {
    ensure!(path.is_absolute(), "Choose an absolute path");
    // Keep the user-facing Windows path syntax for arguments and environment variables.
    Ok(path.to_owned())
}

fn is_in_source_tree(path: &Path) -> bool {
    path.ancestors().any(|dir| dir.join(".larp-root").is_file())
}

pub fn writable_dir(path: &Path) -> Result<PathBuf> {
    let path = absolute(path)?;
    let parent = path
        .ancestors()
        .find(|dir| dir.exists())
        .context("This drive does not exist")?;
    let resolved = parent.canonicalize()?;
    ensure!(resolved.is_dir(), "{} is a file", parent.display());
    ensure!(
        !is_in_source_tree(&resolved),
        "Choose a folder outside the LARP source tree"
    );
    Ok(path)
}

pub fn data_dir(path: &Path) -> Result<PathBuf> {
    let dir = writable_dir(path)?;
    writable_dir(&dir.join("7952987A"))?;
    Ok(dir)
}

pub fn is_launcher_exe(path: &Path) -> bool {
    let by_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| {
            n.eq_ignore_ascii_case("tequila-launcher.exe")
                || n.eq_ignore_ascii_case("vodka-launcher.exe")
                || n.eq_ignore_ascii_case("larp-launcher.exe")
                || n.eq_ignore_ascii_case("tequila-launcher")
                || n.eq_ignore_ascii_case("vodka-launcher")
                || n.eq_ignore_ascii_case("larp-launcher")
        });
    if by_name {
        return true;
    }
    if let (Ok(given), Ok(current)) = (path.canonicalize(), std::env::current_exe().and_then(|p| p.canonicalize())) {
        return given == current;
    }
    false
}

pub fn validate_path(key: &str, path: &Path) -> Result<()> {
    match key {
        "gameDir" => {
            let dir = absolute(path)?;
            if !dir.join(GAME_EXE).is_file() {
                match fs::read_dir(&dir) {
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        anyhow::bail!("This folder is not there: {}", dir.display())
                    }
                    Err(error) => {
                        anyhow::bail!("This folder cannot be read: {}. Windows says: {error}", dir.display())
                    }
                    Ok(_) => anyhow::bail!("Select the folder containing {GAME_EXE}"),
                }
            }
        }
        "larpExe" => {
            ensure!(
                absolute(path)?.is_file()
                    && path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe")),
                "Select the TEQUILA executable (tequila.exe)"
            );
            ensure!(
                !is_launcher_exe(path),
                "That is the launcher itself (tequila-launcher.exe). Select tequila.exe instead."
            );
        }
        "dataDir" => {
            data_dir(path)?;
        }
        "cacheDir" => {
            writable_dir(path)?;
        }
        "shaderReplace" => {
            ensure!(
                path.as_os_str().is_empty() || absolute(path)?.is_dir(),
                "Select a shader replacement folder"
            );
        }
        "bindings" | "mfgUnlocker" => {
            let ext = if key == "bindings" { "ini" } else { "dll" };
            ensure!(
                path.as_os_str().is_empty()
                    || (absolute(path)?.is_file()
                        && path
                            .extension()
                            .is_some_and(|given| given.eq_ignore_ascii_case(ext))),
                "Select an existing .{ext} file"
            );
        }
        _ => anyhow::bail!("Unknown path field"),
    }
    Ok(())
}

pub fn migrate_core_exe(paths: &mut Paths, beside: Option<&Path>) -> bool {
    let is_legacy_name = paths
        .larp_exe
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("larp.exe") || n.eq_ignore_ascii_case("vodka.exe"));
    if is_legacy_name
        && let Some(parent) = paths.larp_exe.parent()
    {
        let sibling = parent.join("tequila.exe");
        if sibling.is_file() {
            paths.larp_exe = sibling;
            return true;
        }
    }
    if (paths.larp_exe.as_os_str().is_empty() || !paths.larp_exe.is_file())
        && let Some(dir) = beside
    {
        let beside_tequila = dir.join("tequila.exe");
        if beside_tequila.is_file() {
            paths.larp_exe = beside_tequila;
            return true;
        }
    }
    false
}

/// A release extracted into a new folder and started from its own launcher
/// kept running the engine of the old folder, whose path was saved. When the
/// `tequila.exe` beside this launcher is from this launcher's release and the
/// saved one is not, the saved path moves to it. An engine of the same
/// release elsewhere, or one beside that is from another release, is kept.
pub fn follow_matching_engine(
    paths: &mut Paths,
    beside: &Path,
    own_id: &str,
    read_id: impl Fn(&Path) -> Option<String>,
) -> bool {
    let candidate = beside.join("tequila.exe");
    if !candidate.is_file() || paths.larp_exe == candidate {
        return false;
    }
    if read_id(&candidate).as_deref() != Some(own_id) {
        return false;
    }
    if paths.larp_exe.is_file() && read_id(&paths.larp_exe).as_deref() == Some(own_id) {
        return false;
    }
    paths.larp_exe = candidate;
    true
}

/// Profiles imported from VK before 0.5 adopted VK's cache folder
/// (`%APPDATA%\app.skuza.vodka\cache`), so Tequila wrote its shaders into
/// VK's profile and clearing one cache cleared the other. Such a path goes
/// back to Tequila's own `<base>\cache`. Returns whether the path changed.
pub fn migrate_vk_cache_dir(paths: &mut Paths, base: &Path) -> bool {
    let in_vk_profile = paths.cache_dir.components().any(|c| {
        c.as_os_str()
            .to_str()
            .is_some_and(|n| n.eq_ignore_ascii_case(VK_PROFILE_DIR))
    });
    if !in_vk_profile {
        return false;
    }
    paths.cache_dir = base.join("cache");
    true
}

pub const VK_PROFILE_DIR: &str = "app.skuza.vodka";

/// One-time check of profiles written before 0.3.0. Tequila 0.2.0 saved 8
/// subrender workers by default, indistinguishable from a choice; with async
/// compute requested, 1 render + 8x2 contexts exceed the title's 12 and its
/// async compute queue is switched off without a word. Such a profile goes to
/// Auto (5 with async compute, 8 when the game's own async compute is off).
/// Returns whether the count changed. A later explicit choice is kept.
fn review_workers(launch: &mut LaunchOptions) -> bool {
    launch.workers_reviewed = true;
    if launch.subrender_workers > 5 && launch.async_compute {
        launch.subrender_workers = 0;
        return true;
    }
    false
}

/// One-time check of profiles written before 0.4.1, which saved quad prewarm
/// on from 24 GiB of RAM. The value is indistinguishable from a choice, so it
/// is set once to the new default for this machine; a later choice is kept.
/// Returns whether the value changed.
fn review_prewarm(launch: &mut LaunchOptions, ram: u64) -> bool {
    launch.prewarm_reviewed = true;
    let wanted = prewarm_for_ram(ram);
    let changed = launch.quad_prewarm != wanted;
    launch.quad_prewarm = wanted;
    changed
}

/// One-time check of profiles written before 0.4.4, which saved the weather
/// fix off by default. The value is indistinguishable from a choice, so it is
/// set once to the new default; a later choice to turn it off is kept.
/// Returns whether the value changed.
fn review_weather_fix(launch: &mut LaunchOptions) -> bool {
    launch.weather_fix_reviewed = true;
    let changed = !launch.weather_fix;
    launch.weather_fix = true;
    changed
}

/// Profiles before 0.8.1 defaulted Steady Indirect Light to on. Switch it off once on upgrade;
/// a later explicit choice to turn it back on is kept.
fn review_steady_light(launch: &mut LaunchOptions) -> bool {
    launch.steady_light_reviewed = true;
    let changed = launch.steady_light;
    launch.steady_light = false;
    changed
}

/// The console a new profile starts on: Series X from 12 GB cards, as larp-more-better does
/// (it starts there on every card), Series S below, where its smaller texture pool fits.
fn default_console() -> &'static str {
    if crate::settings::series_x_for_vram(crate::settings::detected_vram()) { "series-x" } else { "series-s" }
}

/// One-time check of profiles written before 0.5.1, which started on Series S on every
/// card. There Series S changed no graphics setting and only gave the game the console's
/// smaller texture pool (3977 MiB instead of 6236): liveries and faces stayed coarse. Such
/// a profile goes to Series X on a card of 12 GB or more, once; a later choice is kept.
/// Returns whether the console changed.
fn review_console(launch: &mut LaunchOptions, vram: u64) -> bool {
    launch.console_reviewed = true;
    if launch.console == "series-s" && crate::settings::series_x_for_vram(vram) {
        launch.console = "series-x".into();
        return true;
    }
    false
}

/// One-time check of profiles written in 0.6.0, where the DualSense speaker
/// defaulted to on and routed phone calls and UI cues away from PC headphones
/// to the controller speaker. Moves back to opt-in once; a later choice to
/// turn it on is kept.
fn review_ds_speaker(launch: &mut LaunchOptions) -> bool {
    launch.ds_speaker_reviewed = true;
    let changed = launch.ds_speaker != "off";
    launch.ds_speaker = "off".into();
    changed
}

/// Up to 0.7.3 this was a switch, with one of its own for the police radio that did nothing while this one was off.
fn ds_speaker_choice<'de, D: serde::Deserializer<'de>>(from: D) -> Result<String, D::Error> {
    let saved = serde_json::Value::deserialize(from)?;
    Ok(match (saved.as_bool(), saved.as_str()) {
        (Some(true), _) | (_, Some("all")) => "all",
        (_, Some("police")) => "police",
        _ => "off",
    }
    .into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn inherited_series_s_moves_to_series_x_once_on_roomy_cards() {
        use super::*;
        let mut old: Config = serde_json::from_str(r#"{"launch":{"console":"series-s"}}"#).unwrap();
        assert!(!old.launch.console_reviewed);
        assert!(review_console(&mut old.launch, 12 << 30));
        // 8 and 10 GB cards keep Series S.
        let mut ten: Config = serde_json::from_str(r#"{"launch":{"console":"series-s"}}"#).unwrap();
        assert!(!review_console(&mut ten.launch, 10 << 30));
        assert_eq!((old.launch.console.as_str(), old.launch.console_reviewed), ("series-x", true));
        // An 8 GB card keeps Series S.
        let mut small: Config = serde_json::from_str(r#"{"launch":{"console":"series-s"}}"#).unwrap();
        assert!(!review_console(&mut small.launch, 8 << 30));
        assert_eq!(small.launch.console, "series-s");
        // A later explicit Series S survives a save and reload.
        old.launch.console = "series-s".into();
        let reloaded: Config = serde_json::from_str(&serde_json::to_string(&old).unwrap()).unwrap();
        assert!(reloaded.launch.console_reviewed);
        assert_eq!(reloaded.launch.console, "series-s");
    }

    use super::*;

    #[test]
    fn xbox_triggers_are_on_by_default_and_in_older_files() {
        assert!(Config::default().launch.xbox_triggers);
        let old: Config = serde_json::from_str(r#"{"launch":{"xboxLed":"off"}}"#).unwrap();
        assert!(old.launch.xbox_triggers);
        let off: Config = serde_json::from_str(r#"{"launch":{"xboxTriggers":false}}"#).unwrap();
        assert!(!off.launch.xbox_triggers);
    }

    #[test]
    fn profiles_from_before_the_engine_choice_take_the_default() {
        let old: Config = serde_json::from_str(r#"{"launch":{"console":"series-x"}}"#).unwrap();
        assert_eq!(old.launch.engine, DEFAULT_ENGINE);
        let mut chosen: Config = serde_json::from_str(r#"{"launch":{"engine":"native"}}"#).unwrap();
        chosen.validate().unwrap();
        assert!(!chosen.repair_values());
        let kept: Config = serde_json::from_str(&serde_json::to_string(&chosen).unwrap()).unwrap();
        assert_eq!(kept.launch.engine, ENGINE_NATIVE);
        chosen.launch.engine = "Native".into();
        assert!(chosen.validate().is_err());
        assert!(chosen.repair_values());
        assert_eq!(chosen.launch.engine, DEFAULT_ENGINE);
    }

    #[test]
    fn bias_and_preparation_round_trip_old_and_new_profiles() {
        let mut cfg = Config::default();
        assert_eq!(cfg.launch.prepare_mode, "fast");
        assert_eq!(cfg.launch.mip_bias_value(), "stable");
        for (input, expected) in [
            ("null", "stable"),
            ("-0.6", "-0.6"),
            (r#""0.75""#, "0.75"),
            (r#""auto-soft""#, "auto-soft"),
            (r#""off""#, "off"),
            (r#""auto""#, "auto"),
        ] {
            cfg = serde_json::from_str(&format!(r#"{{"launch":{{"mipBias":{input}}}}}"#)).unwrap();
            cfg.validate().unwrap();
            assert_eq!(cfg.launch.mip_bias_value(), expected);
            assert_eq!(
                serde_json::to_value(&cfg).unwrap()["launch"]["mipBias"],
                expected
            );
        }
        for (mode, preset) in [("fast", "N"), ("balanced", "O"), ("full", "default")] {
            cfg.launch.prepare_mode = mode.into();
            cfg.launch.dlss_preset = preset.into();
            cfg.validate().unwrap();
            assert_eq!(
                serde_json::from_value::<Config>(serde_json::to_value(&cfg).unwrap()).unwrap(),
                cfg
            );
        }
        cfg.launch.prepare_mode = "other".into();
        assert!(cfg.validate().is_err());
        for invalid in ["NaN", "inf", "1e80", "unknown"] {
            let cfg: Config =
                serde_json::from_value(serde_json::json!({"launch":{"mipBias":invalid}})).unwrap();
            assert!(cfg.validate().is_err());
        }
    }

    #[test]
    fn quad_prewarm_respects_memory_and_explicit_preferences() {
        assert!(!prewarm_for_ram(0));
        assert!(!prewarm_for_ram(24 << 30));
        assert!(!prewarm_for_ram(32 << 30));
        assert!(!prewarm_for_ram((40 << 30) - 1));
        assert!(prewarm_for_ram(40 << 30));
        assert!(prewarm_for_ram(64 << 30));
        for enabled in [true, false] {
            let cfg: Config =
                serde_json::from_value(serde_json::json!({"launch":{"quadPrewarm":enabled}}))
                    .unwrap();
            assert_eq!(cfg.launch.quad_prewarm, enabled);
        }
    }

    #[test]
    fn fog_filter_is_left_alone_until_switched() {
        // A profile from before it existed.
        let mut config: Config = serde_json::from_str(r#"{"launch":{"vsync":true}}"#).unwrap();
        assert_eq!(config.launch.fog_filter, DEFAULT);
        for value in [DEFAULT, "off", "on"] {
            config.launch.fog_filter = value.into();
            assert!(config.validate().is_ok() && !config.repair_values());
            let saved = serde_json::to_string(&config).unwrap();
            assert!(saved.contains(&format!("\"fogFilter\":\"{value}\"")));
            assert_eq!(serde_json::from_str::<Config>(&saved).unwrap(), config);
        }
        config.launch.fog_filter = "maybe".into();
        assert!(config.validate().is_err() && config.repair_values());
        assert_eq!(config.launch.fog_filter, DEFAULT);
    }

    #[test]
    fn inherited_quad_prewarm_follows_the_ram_threshold_once() {
        // A 0.4.0 profile on 32 GiB: prewarm saved on, no review marker.
        let mut old: Config =
            serde_json::from_str(r#"{"launch":{"quadPrewarm":true}}"#).unwrap();
        assert!(!old.launch.prewarm_reviewed);
        assert!(review_prewarm(&mut old.launch, 32 << 30));
        assert_eq!((old.launch.quad_prewarm, old.launch.prewarm_reviewed), (false, true));
        // 64 GiB keeps it on; an off profile there gets the new default once.
        let mut big: Config =
            serde_json::from_str(r#"{"launch":{"quadPrewarm":true}}"#).unwrap();
        assert!(!review_prewarm(&mut big.launch, 64 << 30));
        assert!(big.launch.quad_prewarm);
        // New profiles are reviewed already: a later explicit choice is kept.
        let new = LaunchOptions::default();
        assert!(new.prewarm_reviewed);
        let saved = serde_json::to_string(&Config::default()).unwrap();
        assert!(saved.contains("\"prewarmReviewed\":true"));
    }

    #[test]
    fn weather_fix_defaults_on_for_new_profiles() {
        let new = LaunchOptions::default();
        assert!(new.weather_fix);
        assert!(new.weather_fix_reviewed);
        let saved = serde_json::to_string(&Config::default()).unwrap();
        assert!(saved.contains("\"weatherFix\":true"));
        assert!(saved.contains("\"weatherFixReviewed\":true"));
        // A file without the key gets the new default.
        let cfg: Config = serde_json::from_str(r#"{"launch":{}}"#).unwrap();
        assert!(cfg.launch.weather_fix);
    }

    #[test]
    fn inherited_weather_fix_off_turns_on_once() {
        // A 0.4.3 profile: weatherFix saved off by default, no review marker.
        let mut old: Config =
            serde_json::from_str(r#"{"launch":{"weatherFix":false}}"#).unwrap();
        assert!(!old.launch.weather_fix_reviewed);
        assert!(review_weather_fix(&mut old.launch));
        assert_eq!((old.launch.weather_fix, old.launch.weather_fix_reviewed), (true, true));
        // An opted-in 0.4.3 profile stays on and is marked reviewed.
        let mut on: Config =
            serde_json::from_str(r#"{"launch":{"weatherFix":true}}"#).unwrap();
        assert!(!review_weather_fix(&mut on.launch));
        assert!(on.launch.weather_fix && on.launch.weather_fix_reviewed);
        // A later explicit choice to turn it off survives a save and reload.
        old.launch.weather_fix = false;
        let saved = serde_json::to_string(&old).unwrap();
        let reloaded: Config = serde_json::from_str(&saved).unwrap();
        assert!(reloaded.launch.weather_fix_reviewed);
        assert!(!reloaded.launch.weather_fix);
    }

    #[test]
    fn steady_light_resets_to_opt_in_once_and_keeps_later_opt_in() {
        let mut old: Config =
            serde_json::from_str(r#"{"launch":{"steadyLight":true}}"#).unwrap();
        assert!(!old.launch.steady_light_reviewed);
        assert!(review_steady_light(&mut old.launch));
        assert_eq!((old.launch.steady_light, old.launch.steady_light_reviewed), (false, true));
        assert!(!old.launch.rt_far_objects);
        // A later explicit choice to turn it back on survives save and reload.
        old.launch.steady_light = true;
        let saved = serde_json::to_string(&old).unwrap();
        let reloaded: Config = serde_json::from_str(&saved).unwrap();
        assert!(reloaded.launch.steady_light_reviewed);
        assert!(reloaded.launch.steady_light);
    }

    #[test]
    fn cpu_profile_defaults_to_custom_and_rejects_unknown_ids() {
        // A 0.4.0 file has no cpuProfile: it stays on the manual settings.
        let mut cfg: Config =
            serde_json::from_str(r#"{"launch":{"subrenderWorkers":5}}"#).unwrap();
        assert_eq!(cfg.launch.cpu_profile, "custom");
        assert_eq!(cfg.launch.subrender_workers, 5);
        cfg.validate().unwrap();
        for id in ["auto", "x3d", "hybrid", "safe", "custom"] {
            cfg.launch.cpu_profile = id.into();
            cfg.validate().unwrap();
        }
        cfg.launch.cpu_profile = "turbo".into();
        assert!(cfg.validate().is_err());
        let saved = serde_json::to_string(&Config::default()).unwrap();
        assert!(saved.contains("\"cpuProfile\":\"custom\""));
    }

    #[test]
    fn inherited_worker_counts_that_disable_async_compute_move_to_auto_once() {
        // A 0.2.0 profile: 8 saved by default, async compute on, no review marker.
        let mut old: Config =
            serde_json::from_str(r#"{"launch":{"subrenderWorkers":8,"asyncCompute":true}}"#).unwrap();
        assert!(!old.launch.workers_reviewed);
        assert!(review_workers(&mut old.launch));
        assert_eq!((old.launch.subrender_workers, old.launch.workers_reviewed), (0, true));
        // Coherent combinations are left alone.
        for (workers, async_compute) in [(5u8, true), (0, true), (8, false), (6, false)] {
            let mut l: Config = serde_json::from_str(&format!(
                r#"{{"launch":{{"subrenderWorkers":{workers},"asyncCompute":{async_compute}}}}}"#
            ))
            .unwrap();
            assert!(!review_workers(&mut l.launch));
            assert_eq!(l.launch.subrender_workers, workers);
        }
        // New profiles are reviewed already: a later explicit 8 is the user's choice.
        let mut new: Config = serde_json::from_str(r#"{"launch":{}}"#).unwrap();
        new.launch.workers_reviewed = LaunchOptions::default().workers_reviewed;
        assert!(new.launch.workers_reviewed);
        let saved = serde_json::to_string(&new).unwrap();
        assert!(saved.contains("\"workersReviewed\":true"));
    }

    #[test]
    fn automatic_recording_is_only_the_default_for_new_profiles() {
        let mut config: Config = serde_json::from_str(r#"{"launch":{}}"#).unwrap();
        assert_eq!(config.launch.subrender_workers, 0);
        assert!(config.launch.async_compute);
        for n in 0..=9 {
            config.launch.subrender_workers = n;
            assert_eq!(config.validate().is_ok(), matches!(n, 0 | 5..=8));
        }
        let existing: Config = serde_json::from_str(r#"{"launch":{"subrenderWorkers":8}}"#).unwrap();
        assert_eq!(existing.launch.subrender_workers, 8);
    }

    #[test]
    fn there_is_no_cap_on_all_pictures_unless_chosen() {
        // An older file has no frameCap.
        let mut config: Config = serde_json::from_str(r#"{"launch":{"useMfgUnlocker":true}}"#).unwrap();
        assert_eq!(config.launch.frame_cap, FRAME_CAP_OFF);
        for cap in FRAME_CAPS {
            config.launch.frame_cap = cap.into();
            config.validate().unwrap();
            let saved = serde_json::to_string(&config).unwrap();
            assert_eq!(serde_json::from_str::<Config>(&saved).unwrap().launch.frame_cap, cap, "{saved}");
        }
        config.launch.frame_cap = "5".into();
        assert_eq!(config.validate().unwrap_err().to_string(), "Choose a supported total FPS cap");
    }

    #[test]
    fn the_frame_generation_camera_is_the_games_own_unless_chosen() {
        // An older file has no fgCamera.
        let mut config: Config = serde_json::from_str(r#"{"launch":{"useMfgUnlocker":true}}"#).unwrap();
        assert_eq!(config.launch.fg_camera, FG_CAMERA_REAL);
        for camera in [FG_CAMERA_REAL, FG_CAMERA_PROJECTION] {
            config.launch.fg_camera = camera.into();
            config.validate().unwrap();
            let saved = serde_json::to_string(&config).unwrap();
            assert!(saved.contains(&format!("\"fgCamera\":\"{camera}\"")), "{saved}");
            assert_eq!(serde_json::from_str::<Config>(&saved).unwrap().launch.fg_camera, camera);
        }
        config.launch.fg_camera = "synced".into();
        assert_eq!(config.validate().unwrap_err().to_string(), "Choose a supported Frame Generation camera");
    }

    #[test]
    fn rr_preset_defaults_and_repairs_independently_of_super_resolution() {
        let mut cfg: Config = serde_json::from_str(r#"{"launch":{"dlssPreset":"K"}}"#).unwrap();
        assert_eq!(cfg.launch.rr_preset, DEFAULT);
        for value in [DEFAULT, "D", "E", "F"] {
            cfg.launch.rr_preset = value.into();
            cfg.validate().unwrap();
            let json = serde_json::to_value(&cfg).unwrap();
            assert_eq!(json["launch"]["rrPreset"], value);
            assert_eq!(serde_json::from_value::<Config>(json).unwrap(), cfg);
        }
        cfg.launch.rr_preset = "M".into();
        assert!(cfg.validate().is_err());
        assert!(cfg.repair_values());
        assert_eq!(cfg.launch.rr_preset, DEFAULT);
        assert_eq!(cfg.launch.dlss_preset, "K");
    }

    #[test]
    fn dlss_int8_defaults_to_off_and_validates_modes() {
        let mut config: Config =
            serde_json::from_str(r#"{"launch": {"dlssPreset": "K"}}"#).unwrap();
        assert_eq!(config.launch.dlss_int8, "off");
        for mode in [
            "off",
            "auto-precision",
            "auto-performance",
            "m-int8",
            "m-perf",
            "l-int8",
            "l-perf",
        ] {
            config.launch.dlss_int8 = mode.into();
            config.validate().unwrap();
        }
        config.launch.dlss_int8 = "unsupported".into();
        assert_eq!(
            config.validate().unwrap_err().to_string(),
            "Choose a supported DLSS INT8 mode"
        );
    }

    #[test]
    fn frame_generation_stays_as_it_was_until_xess_is_chosen() {
        let old: Config = serde_json::from_str(r#"{"launch":{"dlssInt8":"m-int8","useMfgUnlocker":true}}"#).unwrap();
        assert_eq!((old.launch.dlss_int8_fg_engine.as_str(), old.launch.xemfg_standalone), (FG_ENGINE_DLSS, false));
        let mut config = Config::default();
        assert_eq!((config.launch.dlss_int8_fg_engine.as_str(), config.launch.xemfg_standalone), (FG_ENGINE_DLSS, false));

        config.launch.dlss_int8_fg_engine = FG_ENGINE_XESS.into();
        config.launch.xemfg_standalone = true;
        config.validate().unwrap();
        let json = serde_json::to_string(&config).unwrap();
        assert!(json.contains(r#""dlssInt8FgEngine":"xess""#) && json.contains(r#""xemfgStandalone":true"#), "{json}");
        assert_eq!(serde_json::from_str::<Config>(&json).unwrap(), config);

        config.launch.dlss_int8_fg_engine = "fsr".into();
        assert!(config.validate().is_err());
        assert!(config.repair_values());
        assert_eq!(config.launch.dlss_int8_fg_engine, FG_ENGINE_DLSS);
    }

    #[test]
    fn the_retired_large_hybrid_profile_becomes_the_hybrid_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("launcher-config.json");
        std::fs::write(&path, r#"{"launch":{"cpuProfile":"hybrid_large","subrenderWorkers":6,"asyncCompute":false}}"#).unwrap();
        let loaded = Config::load(dir.path()).unwrap();
        // The choice itself is kept, not reset to Custom, and so are the manual values under it.
        assert_eq!(loaded.launch.cpu_profile, "hybrid");
        assert_eq!((loaded.launch.subrender_workers, loaded.launch.async_compute), (6, false));
        assert!(!std::fs::read_to_string(&path).unwrap().contains("hybrid_large"));
    }

    #[test]
    fn ds_speaker_defaults_off_and_migrates_060_default_once() {
        let new = LaunchOptions::default();
        assert_eq!(new.ds_speaker, "off");
        assert!(new.ds_speaker_reviewed);
        let saved = serde_json::to_string(&Config::default()).unwrap();
        assert!(saved.contains("\"dsSpeaker\":\"off\""));
        assert!(saved.contains("\"dsSpeakerReviewed\":true"));

        let missing: Config = serde_json::from_str(r#"{"launch":{}}"#).unwrap();
        assert_eq!(missing.launch.ds_speaker, "off");

        // A 0.6.0 profile with dsSpeaker=true and no review marker turns off once.
        let mut old: Config = serde_json::from_str(r#"{"launch":{"dsSpeaker":true}}"#).unwrap();
        assert!(!old.launch.ds_speaker_reviewed);
        assert!(review_ds_speaker(&mut old.launch));
        assert_eq!((old.launch.ds_speaker.as_str(), old.launch.ds_speaker_reviewed), ("off", true));

        // Enabling it later is kept across save/load.
        old.launch.ds_speaker = "police".into();
        let reloaded: Config =
            serde_json::from_str(&serde_json::to_string(&old).unwrap()).unwrap();
        assert!(reloaded.launch.ds_speaker_reviewed);
        assert_eq!(reloaded.launch.ds_speaker, "police");
    }

    #[test]
    fn the_two_switches_of_the_ds_speaker_become_one_choice() {
        for (saved, choice) in [
            (r#"{"dsSpeaker":false,"dsPoliceRadio":true}"#, "off"),
            (r#"{"dsSpeaker":true,"dsPoliceRadio":true}"#, "all"),
            (r#"{"dsSpeaker":true,"dsPoliceRadio":false}"#, "all"),
            (r#"{"dsSpeaker":"police"}"#, "police"),
            (r#"{"dsSpeaker":"all"}"#, "all"),
            (r#"{"dsSpeaker":"loud"}"#, "off"),
            (r#"{"dsSpeaker":null}"#, "off"),
        ] {
            let config: Config = serde_json::from_str(&format!(r#"{{"launch":{saved}}}"#)).unwrap();
            assert_eq!(config.launch.ds_speaker, choice, "{saved}");
        }
    }

    #[test]
    fn invalid_saved_values_are_repaired_before_they_block_saves() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("launcher-config.json");
        // (With the byte order mark a Windows editor adds.)
        std::fs::write(
            &path,
            concat!(
                "\u{feff}",
                r##"{"launch":{"console":"series-z","consoleReviewed":true,"resolution":"9999x9999","prepareMode":"weird","dlssPreset":"Q","dlssInt8":"m-int4","mipBias":"blurry","cpuProfile":"warp","fgCamera":"sideways","frameCap":"59.94","trophySize":"huge","trophyPlace":"middle","trophyVolume":"loudest","texturePolicy":"tiny","rainBarriers":"on","streamBudget":0,"cardBudget":18446744073709551615,"keptMipsMb":512,"dstorageCacheGb":18446744073709551615,"skipIntro":false},"theme":{"preset":"neon","colors":{"accent":"#xyzxyz","bg":"#123abc","obsolete":"#abcdef"}}}"##
            ),
        )
        .unwrap();
        let loaded = Config::load(dir.path()).unwrap();
        loaded.validate().unwrap();
        let (launch, defaults) = (&loaded.launch, LaunchOptions::default());
        assert_eq!(launch.console, defaults.console);
        assert_eq!(launch.resolution, DEFAULT);
        assert_eq!(launch.prepare_mode, defaults.prepare_mode);
        assert_eq!(launch.dlss_preset, DEFAULT);
        assert_eq!(launch.dlss_int8, "off");
        assert_eq!((launch.mip_bias, launch.mip_bias_mode.as_str()), (None, "stable"));
        assert_eq!(launch.cpu_profile, "custom");
        assert_eq!((launch.fg_camera.as_str(), launch.frame_cap.as_str()), (FG_CAMERA_REAL, FRAME_CAP_OFF));
        assert_eq!([&launch.trophy_size, &launch.trophy_place, &launch.trophy_volume], ["normal", "top", "normal"]);
        assert_eq!((&launch.texture_policy, &launch.rain_barriers), (&None, &None));
        assert_eq!((launch.stream_budget, launch.card_budget, launch.dstorage_cache_gb), (None, None, None));
        // What was right stays.
        assert_eq!((launch.kept_mips_mb, launch.skip_intro), (Some(512), false));
        assert_eq!(loaded.theme.preset, "sunset");
        assert_eq!(loaded.theme.colors.iter().collect::<Vec<_>>(), [(&"bg".to_owned(), &"#123abc".to_owned())]);
        // The repair is in the file, and no copy was needed: the file did read.
        let text = std::fs::read_to_string(&path).unwrap();
        for stale in ["series-z", "9999x9999", "weird", "m-int4", "blurry", "warp", "sideways", "huge", "middle", "loudest", "tiny", "18446744073709551615", "xyzxyz", "obsolete"] {
            assert!(!text.contains(stale), "{stale} left in {text}");
        }
        assert_eq!(Config::load(dir.path()).unwrap(), loaded);
        assert!(!dir.path().join("launcher-config.json.bak").exists());
    }

    #[test]
    fn an_unreadable_config_is_kept_beside_before_a_save_replaces_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("launcher-config.json");
        let backup = dir.path().join("launcher-config.json.bak");
        // No file: nothing to keep.
        Config::default().save(dir.path()).unwrap();
        assert!(!backup.exists());
        // One comma too many makes every path in it unreadable.
        let corrupt = br#"{"paths":{"gameDir":"D:\\Game"},}"#;
        std::fs::write(&path, corrupt).unwrap();
        assert!(Config::load(dir.path()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), corrupt, "a load alone changes nothing");
        let config = Config::default();
        config.save(dir.path()).unwrap();
        assert_eq!(std::fs::read(&backup).unwrap(), corrupt);
        assert_eq!(Config::load(dir.path()).unwrap(), config);
        // It reads now: no copy more. Broken again (here no text at all), a second one, beside the first.
        config.save(dir.path()).unwrap();
        assert!(!dir.path().join("launcher-config.json.bak.1").exists());
        std::fs::write(&path, [0xff, 0xfe, b'{', 0x80]).unwrap();
        config.save(dir.path()).unwrap();
        assert_eq!(std::fs::read(&backup).unwrap(), corrupt);
        assert_eq!(std::fs::read(dir.path().join("launcher-config.json.bak.1")).unwrap(), [0xff, 0xfe, b'{', 0x80]);
    }

    #[test]
    fn migrates_legacy_rt_off_to_hardware() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("launcher-config.json"),
            r#"{"launch": {"rt": "off"}}"#,
        )
        .unwrap();
        let loaded = Config::load(dir.path()).unwrap();
        assert_eq!(loaded.launch.rt, "hardware");
    }

    #[test]
    fn follows_the_engine_of_this_launchers_release() {
        let tmp = tempfile::tempdir().unwrap();
        let old_dir = tmp.path().join("old");
        let new_dir = tmp.path().join("new");
        fs::create_dir_all(&old_dir).unwrap();
        fs::create_dir_all(&new_dir).unwrap();
        let old = old_dir.join("tequila.exe");
        let new = new_dir.join("tequila.exe");
        fs::write(&old, b"old").unwrap();
        fs::write(&new, b"new").unwrap();
        let ids = |p: &Path| Some(if p.starts_with(&new_dir) { "NEW".to_owned() } else { "OLD".to_owned() });
        let mut paths = Paths { larp_exe: old.clone(), ..Paths::default() };
        assert!(follow_matching_engine(&mut paths, &new_dir, "NEW", ids));
        assert_eq!(paths.larp_exe, new);
        // Already on it: nothing to do.
        assert!(!follow_matching_engine(&mut paths, &new_dir, "NEW", ids));
        // The engine beside is from another release than the launcher: keep the saved one.
        let mut paths = Paths { larp_exe: old.clone(), ..Paths::default() };
        assert!(!follow_matching_engine(&mut paths, &new_dir, "OTHER", ids));
        assert_eq!(paths.larp_exe, old);
        // The saved engine already matches this launcher: keep it.
        let same = |_: &Path| Some("NEW".to_owned());
        let mut paths = Paths { larp_exe: old.clone(), ..Paths::default() };
        assert!(!follow_matching_engine(&mut paths, &new_dir, "NEW", same));
        assert_eq!(paths.larp_exe, old);
    }

    #[test]
    fn moves_cache_dir_out_of_vk_profile() {
        let dir = tempfile::tempdir().unwrap();
        let vk_cache = dir.path().join("App.Skuza.Vodka").join("cache");
        fs::write(
            dir.path().join("launcher-config.json"),
            serde_json::to_vec(&serde_json::json!({"paths": {"cacheDir": vk_cache}})).unwrap(),
        )
        .unwrap();
        let loaded = Config::load(dir.path()).unwrap();
        assert_eq!(loaded.paths.cache_dir, dir.path().join("cache"));
        // Persisted, so the next start does not move it again.
        assert_eq!(Config::load(dir.path()).unwrap().paths.cache_dir, dir.path().join("cache"));

        let mut own = Paths {
            cache_dir: PathBuf::from(r"D:\shaders\tequila-cache"),
            ..Paths::default()
        };
        assert!(!migrate_vk_cache_dir(&mut own, dir.path()));
        assert_eq!(own.cache_dir, PathBuf::from(r"D:\shaders\tequila-cache"));
    }

    #[test]
    fn migrates_legacy_larp_exe_to_tequila_exe() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("larp.exe");
        let tequila = dir.path().join("tequila.exe");
        fs::write(&legacy, b"old").unwrap();
        fs::write(&tequila, b"new").unwrap();
        let mut paths = Paths {
            larp_exe: legacy,
            ..Paths::default()
        };
        assert!(migrate_core_exe(&mut paths, None));
        assert_eq!(paths.larp_exe, tequila);
    }

    #[test]
    fn a_card_budget_that_limits_nothing_goes_back_to_auto() {
        // An RTX 4060 has 7956 MiB, and Windows gives about 7.0 GiB of them.
        let after = |saved, vram_mib: u64| {
            let mut launch = LaunchOptions { card_budget: saved, ..LaunchOptions::default() };
            let changed = launch.drop_idle_card_budget(|| vram_mib << 20);
            assert_eq!(changed, launch.card_budget != saved);
            launch.card_budget
        };
        assert_eq!([8000, 8192, 7956].map(|mib| after(Some(mib), 7956)), [None; 3]);
        assert_eq!(after(Some(6144), 7956), Some(6144), "a real limit stays");
        assert_eq!(after(Some(8000), 12_028), Some(8000), "a real limit on a larger card");
        assert_eq!(after(Some(8000), 0), Some(8000), "an unknown card");
        assert_eq!(after(None, 7956), None);
    }

    #[test]
    fn config_round_trips_paths_launch_and_palette() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::initial(dir.path());
        config.launch.resolution = "2560x1440".into();
        // (Below what any card has, or `load` takes it for no limit.)
        config.launch.card_budget = Some(64);
        config.theme.preset = "paper".into();
        config
            .theme
            .colors
            .insert("accent".into(), "#333333".into());
        config.save(dir.path()).unwrap();
        assert_eq!(Config::load(dir.path()).unwrap(), config);
        config
            .theme
            .colors
            .insert("accent".into(), "#xyzxyz".into());
        assert!(config.save(dir.path()).is_err());
        assert_eq!(
            Config::load(dir.path()).unwrap().theme.colors["accent"],
            "#333333"
        );
    }

    #[test]
    fn discord_rpc_defaults_and_validates_client_id() {
        let mut config: Config = serde_json::from_str(r#"{}"#).unwrap();
        assert!(!config.discord.enabled);
        assert!(config.discord.show_activity);
        assert_eq!(config.discord.client_id, "");
        config.validate().unwrap();

        config.discord.client_id = "123456789012345678".into();
        config.validate().unwrap();

        config.discord.client_id = "not-a-snowflake".into();
        assert!(config.validate().is_err());

        config.discord.client_id = "12345".into();
        assert!(config.validate().is_err());

        config.discord.client_id.clear();
        config.discord.config_url = "http://insecure.example/discord-rpc.json".into();
        assert!(config.validate().is_err());

        config.discord.config_url = "https://example.com/discord-rpc.json".into();
        config.validate().unwrap();
    }

    #[test]
    fn amd_foliage_fix_defaults_off_and_round_trips() {
        let old: Config = serde_json::from_str(r#"{"launch":{}}"#).unwrap();
        assert!(!old.launch.amd_foliage_fix);

        let mut cfg = Config::default();
        assert!(!cfg.launch.amd_foliage_fix);
        cfg.launch.amd_foliage_fix = true;
        let json = serde_json::to_string(&cfg).unwrap();
        assert!(json.contains(r#""amdFoliageFix":true"#), "{json}");
        let back: Config = serde_json::from_str(&json).unwrap();
        assert!(back.launch.amd_foliage_fix);
    }

    #[test]
    fn rdna2_shadow_fix_defaults_on_and_round_trips() {
        let old: Config = serde_json::from_str(r#"{"launch":{}}"#).unwrap();
        assert!(old.launch.rdna2_shadow_fix);

        let mut cfg = Config::default();
        assert!(cfg.launch.rdna2_shadow_fix);
        cfg.launch.rdna2_shadow_fix = false;
        let json = serde_json::to_string(&cfg).unwrap();
        assert!(json.contains(r#""rdna2ShadowFix":false"#), "{json}");
        let back: Config = serde_json::from_str(&json).unwrap();
        assert!(!back.launch.rdna2_shadow_fix);
    }

    #[test]
    fn dev_updates_default_on_and_round_trip() {
        assert!(Config::default().launch.allow_dev_updates);
        // Files from before the option, and from the old fork, whose switch does not carry over.
        for old in [
            r#"{}"#,
            r#"{"launch":{}}"#,
            r#"{"launch":{"includeMarcUpdates":false}}"#,
            r#"{"includeMarcUpdates":false,"launch":{"vsync":true}}"#,
        ] {
            assert!(Config::parse_saved(old.as_bytes()).unwrap().launch.allow_dev_updates, "{old}");
        }
        // Switched off stays off.
        let off = br#"{"launch":{"allowDevUpdates":false}}"#;
        assert!(!Config::parse_saved(off).unwrap().launch.allow_dev_updates);
        let mut config = Config::default();
        for allow in [false, true] {
            config.launch.allow_dev_updates = allow;
            let json = serde_json::to_string(&config).unwrap();
            assert!(json.contains(&format!(r#""allowDevUpdates":{allow}"#)), "{json}");
            assert_eq!(Config::parse_saved(json.as_bytes()).unwrap(), config);
        }
    }
}
