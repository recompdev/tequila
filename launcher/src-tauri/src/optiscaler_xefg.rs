//! OptiScaler v10 + `dlssg-to-xefg` + Intel XeSS Multi-Frame Generation (2x–6x) on NVIDIA, AMD, or Intel GPUs.
//! On a GeForce card OptiScaler can also leave the frames to NVIDIA DLSS, or make them with AMD FSR ([`Output`]), and take
//! what they are made of from elsewhere ([`Input`]). Which go together: [`Pair::works`].
//!
//! Layout placed beside the target executable (`tequila.exe` for Classic, `native/tequila_native.exe` for Native):
//!
//! - `dxgi.dll` (copy of `OptiScaler.dll` — conflict-free with Tequila's `xinput1_4.dll` / `winmm.dll` / `dinput8.dll` / `version.dll` mod proxies)
//! - `OptiScaler.ini` (NVIDIA has the chosen `FGInput`, `nvngxfg` at first; AMD/Intel use `FGInput=upscaler` and Streamline's `dlssg` output)
//! - `OptiScaler\libxess_fg.dll` & `OptiScaler\libxell.dll` (reused from Tequila's existing `xess` runtime)
//! - `OptiScaler\custom\dlssg-to-xefg\dlssg\dlssg_to_xefg_intel_is_better.dll` (from `FakeMichau/dlssg-to-xefg`)
//! - with AMD FSR, `OptiScaler\amd_fidelityfx_*_dx12.dll` from the `fsr` runtime in the place of those three; with DLSS none of them
//! - `OptiScaler\.tequila-optiscaler-xefg.txt` (ownership marker listing every file Tequila wrote)
//!
//! Every file written by Tequila is recorded in the marker file. Player-owned `dxgi.dll`, `OptiScaler.ini`, or
//! `OptiScaler\` files are never overwritten or deleted. Turning this mode off removes every marked file and any
//! subdirectories left empty.
//!
//! `OptiScaler.ini` is shared with the player: OptiScaler's own menu (Insert, "Save ini") writes it too. The keys of
//! [`render_ini`] are Tequila's and get its values at every start; all else in the file stays ([`merge_ini`]). When the
//! mode is turned off, a file with anything of the player's is kept as `OptiScaler.saved.ini`, and is back with the mode.

use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Component, Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use tempfile::NamedTempFile;

pub const PROXY_DLL: &str = "dxgi.dll";
pub const CONFIG_FILE: &str = "OptiScaler.ini";
/// Where the player's settings wait while the mode is off.
pub const SAVED_CONFIG: &str = "OptiScaler.saved.ini";
pub const OPTI_FOLDER: &str = "OptiScaler";
pub const MARKER_NAME: &str = ".tequila-optiscaler-xefg.txt";
pub const MARKER_HEADER: &str = "# TEQUILA-OPTISCALER-XEFG v1";
pub const XESS_FILES: [&str; 2] = ["libxess_fg.dll", "libxell.dll"];
pub const OPTI_DLL_NAME: &str = "OptiScaler.dll";
pub const PLUGIN_DLL_NAME: &str = "dlssg_to_xefg_intel_is_better.dll";
pub const PLUGIN_REL: &str = "OptiScaler/custom/dlssg-to-xefg/dlssg/dlssg_to_xefg_intel_is_better.dll";
pub const STREAMLINE_FILES: [&str; 6] = ["sl.interposer.dll", "sl.common.dll", "sl.dlss_g.dll", "sl.reflex.dll", "sl.pcl.dll", "nvngx_dlssg.dll"];

/// AMD's files for [`Output::Fsr`], from the `fsr` runtime. OptiScaler looks for them in its own folder (`OptiDllPath`).
pub const FSR_FILES: [&str; 2] = ["amd_fidelityfx_loader_dx12.dll", "amd_fidelityfx_framegeneration_dx12.dll"];

/// OptiScaler-F5 (janblade/OptiScaler-F5-DLSSNR-Multipass): OptiScaler v10 with DLSS 5 Neural Rendering. Same settings file,
/// same plugins; it looks for its forwarder and NVIDIA's model beside itself.
pub const F5_RUNTIME_FOLDER: &str = "optiscaler-f5";
pub const F5_FORWARDER: &str = "nvngx.dll_dlssnr.dll";
pub const F5_MODEL: &str = "nvngx_dlssnr.dll";
const F5_FILES: [&str; 2] = [F5_FORWARDER, F5_MODEL];
const F5_SECTION: &str = "DlssNr";
/// What its first start has: on, and before the upscaler, as its guide says to begin. From then on its own menu decides.
const F5_INI: &str = "[DlssNr]\r\nEnabled=true\r\nRunBeforeSR=true\r\n";

pub const MIN_MULTIPLIER: u32 = 2;
pub const MAX_MULTIPLIER: u32 = 6;
pub const DEFAULT_MULTIPLIER: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// The game's own DLSS is there, and [`Input`] says what of it goes in.
    NvidiaNative,
    /// Use the upscaler as the input and Streamline DLSSG as the output for AMD and Intel GPUs.
    CrossVendor,
}

pub const fn route_for_vendor(vendor_id: Option<u32>) -> Option<Route> {
    match vendor_id {
        Some(0x10de) => Some(Route::NvidiaNative),
        Some(0x1002 | 0x8086) => Some(Route::CrossVendor),
        _ => None,
    }
}

impl Route {
    /// Whether the native engine keeps its own Streamline. On GeForce OptiScaler gives the multiplier to what the engine
    /// asks of Streamline (`OverrideInterpolationCount`) and to nothing else: a game that asks NGX itself stays at its
    /// own 2x–4x. On AMD and Intel OptiScaler brings a Streamline of its own.
    pub const fn engine_streamline(self) -> bool {
        matches!(self, Self::NvidiaNative)
    }
}

/// What OptiScaler makes the frames from (the launch option `optiscalerFgInput`). Its other inputs are those of other
/// generators (FSR, XeSS): the engine would make frames with them as well, so they are not offered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Input {
    /// What the engine's DLSS Frame Generation asks NVIDIA's library for (`nvngxfg`). OptiScaler puts another in its place.
    #[default]
    Nvngx,
    /// What the engine gives Streamline for DLSS Frame Generation (`dlssg`). OptiScaler makes the frames itself.
    Streamline,
    /// What the engine gives its upscaler (`upscaler`). The game's own Frame Generation has to be off.
    Upscaler,
}

impl Input {
    pub const ALL: [Self; 3] = [Self::Nvngx, Self::Streamline, Self::Upscaler];

    /// As the config has it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Nvngx => "nvngx",
            Self::Streamline => "streamline",
            Self::Upscaler => "upscaler",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Nvngx => "DLSS (NVNGX)",
            Self::Streamline => "DLSS (Streamline)",
            Self::Upscaler => "Upscaler",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|input| input.name() == name)
    }

    /// What OptiScaler calls it (`FGInput`).
    const fn word(self) -> &'static str {
        match self {
            Self::Nvngx => "nvngxfg",
            Self::Streamline => "dlssg",
            Self::Upscaler => "upscaler",
        }
    }
}

/// What makes the frames behind OptiScaler (the launch option `optiscalerFgOutput`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Output {
    /// Intel XeSS: on every card, 2x–6x. Through `dlssg-to-xefg`, or by OptiScaler itself ([`Pair::direct_xess`]).
    #[default]
    Xess,
    /// NVIDIA's own, which OptiScaler only hands on, with its multiplier in the place of the game's.
    Dlss,
    /// AMD FSR: one frame for each of the game's.
    Fsr,
}

impl Output {
    pub const ALL: [Self; 3] = [Self::Xess, Self::Dlss, Self::Fsr];

    /// As the config and `LARP_OPTISCALER_FG` have it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Xess => "xess",
            Self::Dlss => "dlss",
            Self::Fsr => "fsr",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Xess => "Intel XeSS FG",
            Self::Dlss => "NVIDIA DLSS FG",
            Self::Fsr => "AMD FSR FG",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|output| output.name() == name)
    }

    /// What OptiScaler calls it with [`Input::Nvngx`] (`FGNvngxReplacement`).
    const fn replacement(self) -> &'static str {
        match self {
            Self::Xess => "dlssg-to-xefg",
            Self::Dlss => "None",
            Self::Fsr => "FFX",
        }
    }
}

/// An input with an output: the two are only right together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pair {
    pub input: Input,
    pub output: Output,
}

/// With the input there is from the start.
impl From<Output> for Pair {
    fn from(output: Output) -> Self {
        Self { input: Input::default(), output }
    }
}

impl Pair {
    /// What can be on a GeForce card.
    pub fn all() -> impl Iterator<Item = Self> {
        let pairs = Input::ALL.into_iter().flat_map(|input| Output::ALL.into_iter().map(move |output| Self { input, output }));
        pairs.filter(|pair| pair.works(Route::NvidiaNative, None))
    }

    /// Whether a start can have it. On AMD and Intel only the upscaler with XeSS: DLSS makes none there, and FSR from the
    /// upscaler's input needs OptiScaler's Hudfix, which is not set up here. DLSS makes none on an RTX 20 or 30 either.
    /// With another input than its own, OptiScaler would load a second Streamline beside the engine's for NVIDIA's frames.
    /// The same questions as `optiscalerInputBlock` and `optiscalerOutputBlock` in launcher/src/frame-gen.js.
    pub fn works(self, route: Route, gpu: Option<&str>) -> bool {
        match (route, self.output) {
            (Route::CrossVendor, output) => self.input == Input::Upscaler && output == Output::Xess,
            (Route::NvidiaNative, Output::Dlss) => {
                self.input == Input::Nvngx && !gpu.is_some_and(|gpu| ["RTX 20", "RTX 30", "GTX"].iter().any(|old| gpu.contains(old)))
            }
            (Route::NvidiaNative, Output::Xess | Output::Fsr) => true,
        }
    }

    /// The one a start takes: the card's input where there is no choice, and XeSS where the output does not work with it.
    pub fn of(input: &str, output: &str, route: Route, gpu: Option<&str>) -> Self {
        let input = if route == Route::CrossVendor { Input::Upscaler } else { Input::named(input).unwrap_or_default() };
        let chosen = Self { input, output: Output::named(output).unwrap_or_default() };
        if chosen.works(route, gpu) { chosen } else { Self { input, output: Output::Xess } }
    }

    /// Intel's library, asked by OptiScaler itself (`FGOutput=xefg`) and not through `dlssg-to-xefg`.
    pub fn direct_xess(self, route: Route) -> bool {
        route == Route::NvidiaNative && self.input != Input::Nvngx && self.output == Output::Xess
    }

    /// Whether the frames are in the place of those the engine's own DLSS Frame Generation asks for, which is on then.
    /// With the upscaler as the input it is off: both would make frames.
    pub fn takes_the_games_frames(self, route: Route) -> bool {
        route == Route::NvidiaNative && self.input != Input::Upscaler
    }

    /// The highest multiplier. DLSS: what the driver says of an RTX 50 is not known here, and OptiScaler comes down to it.
    /// Intel's library by itself has no more than 2x on a GeForce; OptiScaler-F5 can lift that, v10 cannot.
    pub fn most(self, route: Route, gpu: Option<&str>, f5: bool) -> u32 {
        match self.output {
            Output::Xess if self.direct_xess(route) && !f5 => 2,
            Output::Xess => MAX_MULTIPLIER,
            Output::Fsr => 2,
            Output::Dlss => if gpu.is_some_and(|gpu| gpu.contains("RTX 40")) { 2 } else { MAX_MULTIPLIER },
        }
    }
}

/// Whether a multiplier is in the supported 2x–6x range.
pub const fn valid_multiplier(multiplier: u32) -> bool {
    multiplier >= MIN_MULTIPLIER && multiplier <= MAX_MULTIPLIER
}

/// Verified source paths from Tequila's runtime directories.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sources {
    pub optiscaler_dll: PathBuf,
    pub input: Input,
    pub maker: Maker,
    pub streamline_dir: Option<PathBuf>,
    pub route: Route,
    /// With OptiScaler-F5: its forwarder and the model. `optiscaler_dll` is F5's then.
    pub f5: Option<F5Files>,
}

/// The files that make the frames, for each [`Output`]: two ways for XeSS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Maker {
    Xess { plugin_dll: PathBuf, xess_dir: PathBuf },
    /// [`Pair::direct_xess`]
    DirectXess { xess_dir: PathBuf },
    /// The engine brings NVIDIA's itself.
    Dlss,
    Fsr { dir: PathBuf },
}

impl Maker {
    pub const fn output(&self) -> Output {
        match self {
            Self::Xess { .. } | Self::DirectXess { .. } => Output::Xess,
            Self::Dlss => Output::Dlss,
            Self::Fsr { .. } => Output::Fsr,
        }
    }
}

impl Sources {
    pub const fn pair(&self) -> Pair {
        Pair { input: self.input, output: self.maker.output() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct F5Files {
    pub forwarder: PathBuf,
    pub model: PathBuf,
}

fn find_file(candidates: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    candidates.into_iter().find(|path| path.is_file())
}

fn has_xess_pair(dir: &Path) -> bool {
    XESS_FILES.iter().all(|name| dir.join(name).is_file())
}

/// Runtime cache folder name for `OptiScaler.dll` (kept distinct from `OptiScaler\` because Windows is case-insensitive).
pub const OPTI_RUNTIME_FOLDER: &str = "optiscaler-runtime";

/// Locates `OptiScaler.dll` and what the pair needs: for XeSS the `libxess_fg.dll` + `libxell.dll` pair, mostly with
/// `dlssg_to_xefg_intel_is_better.dll`, for FSR AMD's files.
pub fn find_sources(root: &Path, game_dir: &Path, route: Route, pair: impl Into<Pair>) -> Option<Sources> {
    let pair = pair.into();
    let optiscaler_dll = find_file([
        root.join(OPTI_RUNTIME_FOLDER).join(OPTI_DLL_NAME),
        game_dir.join("bin").join(OPTI_RUNTIME_FOLDER).join(OPTI_DLL_NAME),
    ])?;
    let maker = find_maker(root, game_dir, route, pair)?;
    let streamline_dir = if route == Route::CrossVendor {
        find_streamline(root, game_dir)
    } else {
        None
    };
    if route == Route::CrossVendor && streamline_dir.is_none() {
        return None;
    }
    Some(Sources {
        optiscaler_dll,
        input: pair.input,
        maker,
        streamline_dir,
        route,
        f5: None,
    })
}

/// The same with OptiScaler-F5 in OptiScaler's place. NVIDIA's signed model runs on RTX 50 alone; the other one on all.
pub fn find_f5_sources(root: &Path, game_dir: &Path, route: Route, rtx50: bool, pair: impl Into<Pair>) -> Option<Sources> {
    let pair = pair.into();
    if route != Route::NvidiaNative {
        return None;
    }
    let places = |folder: &str, name: &str| [root.join(folder).join(name), game_dir.join("bin").join(folder).join(name)];
    let optiscaler_dll = find_file(places(F5_RUNTIME_FOLDER, OPTI_DLL_NAME))?;
    let forwarder = find_file(places(F5_RUNTIME_FOLDER, F5_FORWARDER))?;
    let signed = if rtx50 { find_file(places("dlss", F5_MODEL)) } else { None };
    let model = signed.or_else(|| find_file(places("dlss-nr-compat", F5_MODEL)))?;
    let maker = find_maker(root, game_dir, route, pair)?;
    Some(Sources { optiscaler_dll, input: pair.input, maker, streamline_dir: None, route, f5: Some(F5Files { forwarder, model }) })
}

fn find_maker(root: &Path, game_dir: &Path, route: Route, pair: Pair) -> Option<Maker> {
    if pair.input == Input::Streamline {
        // (What OptiScaler takes in comes from the engine's Streamline alone.)
        find_streamline(root, game_dir)?;
    }
    Some(match pair.output {
        Output::Xess if pair.direct_xess(route) => Maker::DirectXess { xess_dir: find_xess(root, game_dir)? },
        Output::Xess => {
            let (plugin_dll, xess_dir) = find_plugin_and_xess(root, game_dir)?;
            Maker::Xess { plugin_dll, xess_dir }
        }
        Output::Dlss => Maker::Dlss,
        Output::Fsr => Maker::Fsr {
            dir: [root.join("fsr"), game_dir.join("bin").join("fsr")]
                .into_iter()
                .find(|dir| FSR_FILES.iter().all(|name| dir.join(name).is_file()))?,
        },
    })
}

fn find_plugin_and_xess(root: &Path, game_dir: &Path) -> Option<(PathBuf, PathBuf)> {
    let plugin_dll = find_file([
        root.join("dlssg-to-xefg").join(PLUGIN_DLL_NAME),
        game_dir.join("bin").join("dlssg-to-xefg").join(PLUGIN_DLL_NAME),
    ])?;
    Some((plugin_dll, find_xess(root, game_dir)?))
}

fn find_xess(root: &Path, game_dir: &Path) -> Option<PathBuf> {
    [root.join("xess"), game_dir.join("bin").join("xess")].into_iter().find(|dir| has_xess_pair(dir))
}

fn find_streamline(root: &Path, game_dir: &Path) -> Option<PathBuf> {
    [root.join("streamline"), game_dir.join("bin").join("streamline")]
        .into_iter()
        .find(|dir| STREAMLINE_FILES.iter().all(|name| dir.join(name).is_file()))
}

/// Resolves the relative path from `target_dir` to Tequila's `dlss` folder (`..\dlss` for `native\`, `.\dlss` for root).
pub fn dlss_rel_path(target_dir: &Path) -> &'static str {
    // (Some older installations have an empty `native\dlss` beside the folder that has the models.)
    let models = |dir: &Path| ["nvngx_dlss.dll", "nvngx_dlssd.dll"].iter().any(|file| dir.join("dlss").join(file).is_file());
    if !models(target_dir)
        && target_dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("native"))
        && target_dir.parent().is_some_and(models)
    {
        return "..\\dlss";
    }
    if target_dir.join("dlss").is_dir() {
        ".\\dlss"
    } else if target_dir.parent().is_some_and(|p| p.join("dlss").is_dir())
        || target_dir
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("native"))
    {
        "..\\dlss"
    } else {
        ".\\dlss"
    }
}

/// Generates `OptiScaler.ini` for OptiScaler v10 at the requested multiplier (2x–6x; FSR has 2x only), with what goes in and
/// what makes the frames: `dlssg-to-xefg`, or on a GeForce card also what else [`Pair::works`] has.
/// Points `NvngxDlssPath` / `NvngxFeaturePath` at Tequila's `dlss` folder so OptiScaler keeps DLSS SR + RR
/// active instead of falling back to FSR 2.1.2 when `nvngx_dlss.dll` is not beside `dxgi.dll`.
pub fn render_ini(multiplier: u32, dlss_rel: &str, route: Route, pair: impl Into<Pair>) -> String {
    // (On AMD and Intel there is this one alone: `Pair::works`.)
    let pair = if route == Route::CrossVendor { Pair { input: Input::Upscaler, output: Output::Xess } } else { pair.into() };
    let (maker, direct) = (pair.output, pair.direct_xess(route));
    let clamped = multiplier.clamp(MIN_MULTIPLIER, pair.most(route, None, true));
    let interp = clamped - 1;
    let (upscaler, rr, output, replacement) = match (route, pair.input) {
        (Route::CrossVendor, _) => ("xess", "auto", "dlssg", maker.replacement()),
        (Route::NvidiaNative, Input::Nvngx) => ("dlss", "dlssd", "auto", maker.replacement()),
        // (Nothing stands in for NVIDIA's library: it is not asked.)
        (Route::NvidiaNative, _) => ("dlss", "dlssd", if maker == Output::Fsr { "fsrfg" } else { "xefg" }, "None"),
    };
    let (upscaler, rr) = (format!("Dx12Upscaler={upscaler}"), format!("RRUpscaler={rr}"));
    let (input, output) = (format!("FGInput={}", pair.input.word()), format!("FGOutput={output}"));
    let replacement = format!("FGNvngxReplacement={replacement}");
    let (count, override_count) = (format!("InterpolationCount={interp}"), format!("OverrideInterpolationCount={interp}"));
    let (dlss_path, feature_path) = (format!("NvngxDlssPath={dlss_rel}"), format!("NvngxFeaturePath={dlss_rel}"));
    let about = match maker {
        Output::Xess if !direct => "; Written by TEQUILA for OptiScaler + dlssg-to-xefg Multi-Frame Generation.",
        Output::Xess if pair.input == Input::Streamline => "; Written by TEQUILA for OptiScaler with Streamline input and Intel XeSS Frame Generation.",
        Output::Xess => "; Written by TEQUILA for OptiScaler with upscaler input and Intel XeSS Frame Generation.",
        Output::Dlss => "; Written by TEQUILA for OptiScaler with NVIDIA DLSS Frame Generation.",
        Output::Fsr => "; Written by TEQUILA for OptiScaler with AMD FSR Frame Generation.",
    };
    let libraries: &[&str] = match maker {
        Output::Xess => &["XeFGPath=.\\OptiScaler\\libxess_fg.dll", "XeLLPath=.\\OptiScaler\\libxell.dll", ""],
        Output::Dlss | Output::Fsr => &[""],
    };
    let mut lines = vec![
        about,
        "; Turning this mode off in the launcher removes these files and restores the folder.",
        "[Upscalers]",
        &upscaler,
        &rr,
        "",
        "[DLSS]",
        "Enabled=true",
        "",
        "[FrameGen]",
        // (`auto` follows the game there: on and off, and the count it asks Streamline for, in whose place OptiScaler puts
        // `[DLSSG] OverrideInterpolationCount`. `true` would go on while the game has it off. The upscaler says nothing of it.)
        if pair.input == Input::Streamline { "Enabled=auto" } else { "Enabled=true" },
        &input,
        &output,
        &replacement,
        "",
        "[DLSSG]",
        &count,
        &override_count,
        "",
        "[XeFG]",
        &count,
        &override_count,
        "",
        "[Spoofing]",
        "Dxgi=false",
        // (DLSS needs the real thing: told that Windows' GPU scheduling is on where it is off, it would fail later.)
        if maker == Output::Dlss { "SpoofHAGS=false" } else { "SpoofHAGS=true" },
        "",
        "[Libraries]",
        "OptiDllPath=.\\OptiScaler",
        &dlss_path,
        &feature_path,
    ];
    lines.extend(libraries);
    if direct {
        // (Intel's library has 2x on a GeForce by itself. OptiScaler-F5's switch for more than that.)
        lines.extend(["[MFGUnlock]", "XeFG=true", ""]);
    }
    lines.extend(["[Log]", "LogToFile=true", "LogLevel=2", "SingleFile=true", ""]);
    lines.join("\r\n")
}

/// A line without the byte order mark a file can begin with (three characters here, see [`read_ini`]).
fn bare(line: &str) -> &str {
    line.trim_start_matches("\u{EF}\u{BB}\u{BF}").trim()
}

/// A line's key and value. None: a section, a comment or nothing. (OptiScaler's reader has no comments behind a value.)
fn entry(line: &str) -> Option<(&str, &str)> {
    let line = bare(line);
    if line.starts_with([';', '#', '[']) {
        return None;
    }
    line.split_once('=').map(|(key, value)| (key.trim(), value.trim()))
}

fn section(line: &str) -> Option<&str> {
    bare(line).strip_prefix('[')?.split_once(']').map(|(name, _)| name.trim())
}

/// Every entry of an ini file with its section.
fn entries(text: &str) -> Vec<(&str, &str, &str)> {
    let mut at = "";
    let mut all = Vec::new();
    for line in text.lines() {
        if let Some(name) = section(line) {
            at = name;
        } else if let Some((key, value)) = entry(line) {
            all.push((at, key, value));
        }
    }
    all
}

/// `current` with the entries of `ours` in it: a value that differs is replaced where it stands, an entry that is not
/// there goes to the end of its section. Other keys, sections, comments, the order and the line ends stay.
///
/// The count is written with OptiScaler's Dynamic MFG on (`[DLSSG] OverrideForceDMFG=true`) as well: OptiScaler does not
/// look at it while that works, and where the card has no Dynamic MFG an old count would be the one that counts.
fn merge_ini(current: &str, ours: &str) -> String {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let eol = if current.contains('\n') && !current.contains("\r\n") { "\n" } else { "\r\n" };
    let wanted = entries(ours);
    let mut there = vec![false; wanted.len()];
    let mut lines: Vec<String> = current.split_inclusive('\n').map(str::to_owned).collect();
    // Each section, and the place behind its last line that is not empty.
    let mut ends: Vec<(String, usize)> = Vec::new();
    let mut at = String::new();
    for (i, line) in lines.iter_mut().enumerate() {
        if let Some(name) = section(line) {
            at = name.to_owned();
            ends.push((at.clone(), i + 1));
        } else if let (false, Some(end)) = (line.trim().is_empty(), ends.last_mut()) {
            end.1 = i + 1;
        }
        let Some((key, value)) = entry(line) else { continue };
        let Some(n) = wanted.iter().position(|(section, name, _)| same(section, &at) && same(name, key)) else { continue };
        there[n] = true;
        if same(value, wanted[n].2) {
            continue;
        }
        let from = line.find('=').expect("an entry has one") + 1;
        let from = from + line[from..].len() - line[from..].trim_start_matches([' ', '\t']).len();
        let end = line.trim_end_matches(['\r', '\n']).len();
        *line = format!("{}{}{}", &line[..from], wanted[n].2, &line[end..]);
    }
    let missing = |name: &str| {
        let lacks = wanted.iter().zip(&there).filter(|((section, ..), there)| !**there && same(section, name));
        lacks.map(|((_, key, value), _)| format!("{key}={value}{eol}")).collect::<String>()
    };
    if let Some(last) = lines.last_mut().filter(|line| !line.ends_with('\n')) {
        last.push_str(eol);
    }
    let mut new = Vec::new();
    for (name, ..) in &wanted {
        if new.contains(name) {
            continue;
        }
        new.push(*name);
        let add = missing(name);
        if add.is_empty() {
            continue;
        }
        if let Some(i) = ends.iter().position(|(section, _)| same(section, name)) {
            // (Behind the line, so that the places of the others stay right.)
            lines[ends[i].1 - 1].push_str(&add);
        } else {
            let gap = if lines.last().is_none_or(|line| line.trim().is_empty()) { "" } else { eol };
            lines.push(format!("{gap}[{name}]{eol}{add}"));
        }
    }
    lines.concat()
}

/// Whether `text` is as Tequila writes it, with nothing of the player's. (1.0.0 named two series in the first line.)
fn untouched(text: &str) -> bool {
    let text = text.replacen(" (RTX 20/30).", ".", 1);
    (MIN_MULTIPLIER..=MAX_MULTIPLIER).any(|n| {
        [".\\dlss", "..\\dlss"].iter().any(|dlss| {
            let nvidia = Pair::all().map(|pair| (Route::NvidiaNative, pair));
            nvidia.chain([(Route::CrossVendor, Pair::default())]).any(|(route, pair)| {
                let ours = render_ini(n, dlss, route, pair);
                text == ours || text == merge_ini(&ours, F5_INI)
            })
        })
    })
}

/// The settings file in `target_dir`, a character for each byte: a player's path in the PC's own code page is not
/// UTF-8 and has to stay as it is. None: there is none.
fn read_ini(path: &Path) -> Result<Option<String>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes.into_iter().map(char::from).collect())),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("Reading {}", path.display())),
    }
}

/// `OptiScaler.ini` has Tequila's values, and keeps what else the player has in it.
/// With `f5` a file that says nothing of Neural Rendering yet gets [`F5_INI`]; an answer that is there stays, `auto` too.
fn update_ini(target_dir: &Path, multiplier: u32, route: Route, pair: Pair, f5: bool) -> Result<()> {
    let (path, saved) = (target_dir.join(CONFIG_FILE), target_dir.join(SAVED_CONFIG));
    if !path.exists() && saved.is_file() {
        fs::rename(&saved, &path).with_context(|| format!("Restoring {}", path.display()))?;
    }
    let ours = render_ini(multiplier, dlss_rel_path(target_dir), route, pair);
    let mut current = read_ini(&path)?;
    // 1.0.0 knew nothing of the saved file, and wrote its own beside it.
    if current.as_deref().is_some_and(untouched)
        && read_ini(&saved)?.is_some_and(|text| !text.trim().is_empty() && !text.contains('\0'))
    {
        fs::rename(&saved, &path).with_context(|| format!("Restoring {}", path.display()))?;
        current = read_ini(&path)?;
    }
    // What was switched on for Intel's library alone goes with it: beside `dlssg-to-xefg` two would change it.
    let left = current
        .as_deref()
        .filter(|text| !pair.direct_xess(route) && direct_xess_in(text) && !untouched(text))
        .map(|text| merge_ini(text, "[MFGUnlock]\r\nXeFG=auto\r\n"));
    let new = match left.as_deref().or(current.as_deref()) {
        // Not a text (a write cut short, UTF-16): OptiScaler could not read it either. It is put aside.
        Some(text) if text.contains('\0') => {
            fs::rename(&path, &saved).with_context(|| format!("Putting {} aside", path.display()))?;
            ours
        }
        Some(text) if !text.trim().is_empty() && !untouched(text) => merge_ini(text, &ours),
        _ => ours,
    };
    let asked = entries(&new).iter().any(|(at, key, _)| at.eq_ignore_ascii_case(F5_SECTION) && key.eq_ignore_ascii_case("Enabled"));
    let new = if f5 && !asked { merge_ini(&new, F5_INI) } else { new };
    if current.as_deref() != Some(new.as_str()) {
        // (Each character is one byte: Tequila's own text is ASCII.)
        atomic_write(&path, &new.chars().map(|c| c as u8).collect::<Vec<_>>())?;
    }
    Ok(())
}

/// The settings the next start in `dir` will have, and their text: the file in use, or the one that waits for the mode.
pub fn settings_file(dir: &Path) -> (PathBuf, Option<String>) {
    let (path, saved) = (dir.join(CONFIG_FILE), dir.join(SAVED_CONFIG));
    let path = if path.is_file() { path } else { saved };
    let text = read_ini(&path).unwrap_or_default();
    (path, text)
}

/// An entry's value, if it is not left to OptiScaler (`auto`).
pub fn value(text: &str, at: &str, key: &str) -> Option<String> {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let found = entries(text).into_iter().rfind(|(section, name, _)| same(section, at) && same(name, key))?.2;
    (!found.is_empty() && !same(found, "auto")).then(|| found.to_owned())
}

/// Sets one entry of the player's part of the settings. While the mode is off that is the file which waits for it.
pub fn set_value(dir: &Path, at: &str, key: &str, value: &str) -> Result<()> {
    let (path, text) = settings_file(dir);
    let ours = path.ends_with(SAVED_CONFIG)
        || read_marker(dir)?.is_some_and(|files| files.iter().any(|file| file.eq_ignore_ascii_case(CONFIG_FILE)));
    ensure!(ours, "{} belongs to an OptiScaler that Tequila did not set up", path.display());
    let current = text.unwrap_or_default();
    ensure!(!current.contains('\0'), "{} is not a text", path.display());
    let new = merge_ini(&current, &format!("[{at}]\r\n{key}={value}\r\n"));
    if new != current {
        atomic_write(&path, &new.chars().map(|c| c as u8).collect::<Vec<_>>())?;
    }
    Ok(())
}

/// Brings the settings of an OptiScaler that Tequila set up in `target_dir` before up to date, when the parts to install
/// it again are not all there: the files from last time load with the game all the same. What makes the frames stays too: it
/// is what those files are for.
pub fn refresh_ini(target_dir: &Path, multiplier: u32, route: Route) -> Result<()> {
    let ours = read_marker(target_dir)?.is_some_and(|files| files.iter().any(|file| file.eq_ignore_ascii_case(CONFIG_FILE)));
    if !ours || !target_dir.join(PROXY_DLL).is_file() {
        return Ok(());
    }
    let text = read_ini(&target_dir.join(CONFIG_FILE))?.unwrap_or_default();
    update_ini(target_dir, multiplier, route, pair_in(&text), false)
}

/// What a settings file has for the frames.
fn pair_in(text: &str) -> Pair {
    let said = |key| value(text, "FrameGen", key).unwrap_or_default();
    let input = Input::ALL.into_iter().find(|input| input.word().eq_ignore_ascii_case(&said("FGInput"))).unwrap_or_default();
    let output = match input {
        Input::Nvngx => Output::ALL.into_iter().find(|output| output.replacement().eq_ignore_ascii_case(&said("FGNvngxReplacement"))).unwrap_or_default(),
        _ if said("FGOutput").eq_ignore_ascii_case("fsrfg") => Output::Fsr,
        _ => Output::Xess,
    };
    Pair { input, output }
}

fn direct_xess_in(text: &str) -> bool {
    value(text, "FrameGen", "FGOutput").is_some_and(|output| output.eq_ignore_ascii_case("xefg"))
}

fn marker_path(target_dir: &Path) -> PathBuf {
    target_dir.join(OPTI_FOLDER).join(MARKER_NAME)
}

fn is_safe_rel(rel: &str) -> bool {
    let path = Path::new(rel);
    !rel.is_empty()
        && !path.is_absolute()
        && path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}

fn read_marker(target_dir: &Path) -> Result<Option<Vec<String>>> {
    let path = marker_path(target_dir);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("Reading {}", path.display())),
    };
    // (An editor may have put a byte order mark before it, or turned the strokes round.)
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    if lines.next().map(str::trim) != Some(MARKER_HEADER) {
        return Ok(None);
    }
    let files = lines
        .map(|line| line.trim().replace('\\', "/"))
        .filter(|line| !line.is_empty() && is_safe_rel(line))
        .collect();
    Ok(Some(files))
}

fn write_marker(target_dir: &Path, files: &[&str]) -> Result<()> {
    let mut text = String::from(MARKER_HEADER);
    text.push_str("\r\n");
    for rel in files {
        text.push_str(rel);
        text.push_str("\r\n");
    }
    atomic_write(&marker_path(target_dir), text.as_bytes())
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().context("Path has no parent directory")?;
    fs::create_dir_all(dir).with_context(|| format!("Creating {}", dir.display()))?;
    let mut temp = NamedTempFile::new_in(dir).with_context(|| format!("Creating a temporary file for {}", path.display()))?;
    temp.write_all(bytes).with_context(|| format!("Writing data for {}", path.display()))?;
    temp.persist(path)
        .with_context(|| format!("Writing {}", path.display()))?;
    Ok(())
}

fn same_file_bytes(a: &Path, b: &Path) -> bool {
    let len = |path: &Path| fs::metadata(path).map(|m| m.len()).ok();
    len(a).is_some()
        && len(a) == len(b)
        && matches!((fs::read(a), fs::read(b)), (Ok(a), Ok(b)) if a == b)
}

/// The model beside OptiScaler-F5. It has hundreds of MB: a second name for the same file where the drive can do that,
/// else a copy. One with the same size and time is taken to be it, without reading both at every start.
fn place_model(from: &Path, to: &Path) -> Result<()> {
    let about = |path: &Path| fs::metadata(path).and_then(|m| Ok((m.len(), m.modified()?)));
    let source = about(from).with_context(|| format!("Reading {}", from.display()))?;
    if about(to).is_ok_and(|there| there == source) {
        return Ok(());
    }
    remove_if_exists(to)?;
    if fs::hard_link(from, to).is_err() {
        fs::copy(from, to).with_context(|| format!("Writing {}", to.display()))?;
    }
    Ok(())
}

fn remove_if_exists(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("Removing {}", path.display())),
    }
}

/// Relative paths Tequila manages inside `target_dir`.
const MANAGED_FILES: [&str; 11] = [
    PROXY_DLL,
    CONFIG_FILE,
    "OptiScaler/libxess_fg.dll",
    "OptiScaler/libxell.dll",
    PLUGIN_REL,
    "OptiScaler/streamline/sl.interposer.dll",
    "OptiScaler/streamline/sl.common.dll",
    "OptiScaler/streamline/sl.dlss_g.dll",
    "OptiScaler/streamline/sl.reflex.dll",
    "OptiScaler/streamline/sl.pcl.dll",
    "OptiScaler/streamline/nvngx_dlssg.dll",
];

/// Of those, the ones only [`Output::Xess`] has, and [`Maker::DirectXess`] the first two of them.
const XESS_OWN: [&str; 3] = ["OptiScaler/libxess_fg.dll", "OptiScaler/libxell.dll", PLUGIN_REL];
/// [`FSR_FILES`] where OptiScaler looks for them. Only with [`Output::Fsr`].
const FSR_OWN: [&str; 2] = ["OptiScaler/amd_fidelityfx_loader_dx12.dll", "OptiScaler/amd_fidelityfx_framegeneration_dx12.dll"];

/// Empty subdirectories removed bottom-up on cleanup.
const MANAGED_DIRS: [&str; 5] = [
    "OptiScaler/streamline",
    "OptiScaler/custom/dlssg-to-xefg/dlssg",
    "OptiScaler/custom/dlssg-to-xefg",
    "OptiScaler/custom",
    OPTI_FOLDER,
];

/// Installs or updates OptiScaler + what makes its frames + `OptiScaler.ini` in `target_dir`.
///
/// Refuses to overwrite any existing managed file that was not previously recorded in Tequila's marker file,
/// protecting player-owned OptiScaler or proxy installations.
pub fn install(target_dir: &Path, sources: &Sources, multiplier: u32) -> Result<()> {
    ensure!(
        valid_multiplier(multiplier),
        "OptiScaler XeFG multiplier must be between {MIN_MULTIPLIER}x and {MAX_MULTIPLIER}x (got {multiplier}x)"
    );
    ensure!(
        sources.optiscaler_dll.is_file(),
        "Missing {}",
        sources.optiscaler_dll.display()
    );
    match &sources.maker {
        Maker::Xess { plugin_dll, xess_dir } => {
            ensure!(plugin_dll.is_file(), "Missing {}", plugin_dll.display());
            ensure!(has_xess_pair(xess_dir), "{} is missing {} or {}", xess_dir.display(), XESS_FILES[0], XESS_FILES[1]);
        }
        Maker::DirectXess { xess_dir } => {
            ensure!(has_xess_pair(xess_dir), "{} is missing {} or {}", xess_dir.display(), XESS_FILES[0], XESS_FILES[1]);
        }
        Maker::Fsr { dir } => {
            ensure!(FSR_FILES.iter().all(|name| dir.join(name).is_file()), "{} is missing {} or {}", dir.display(), FSR_FILES[0], FSR_FILES[1]);
        }
        Maker::Dlss => {}
    }
    let pair = sources.pair();
    ensure!(pair.works(sources.route, None), "OptiScaler makes no frames with {} from {} on this card", pair.output.label(), pair.input.label());
    ensure!(
        pair.direct_xess(sources.route) == matches!(sources.maker, Maker::DirectXess { .. }),
        "These are not the files for {} from {}",
        pair.output.label(),
        pair.input.label()
    );
    if sources.route == Route::CrossVendor {
        ensure!(
            sources.streamline_dir.as_ref().is_some_and(|dir| STREAMLINE_FILES.iter().all(|name| dir.join(name).is_file())),
            "Cross-vendor XeFG requires the complete NVIDIA Streamline runtime"
        );
    }

    let owned = read_marker(target_dir)?.unwrap_or_default();
    let is_owned = |rel: &str| owned.iter().any(|entry| entry.eq_ignore_ascii_case(rel));
    let f5_files: &[&str] = if sources.f5.is_some() { &F5_FILES } else { &[] };
    let fsr_files: &[&str] = if pair.output == Output::Fsr { &FSR_OWN } else { &[] };
    let managed: Vec<&str> = MANAGED_FILES
        .iter()
        .filter(|rel| match sources.maker {
            Maker::Xess { .. } => true,
            Maker::DirectXess { .. } => **rel != PLUGIN_REL,
            Maker::Dlss | Maker::Fsr { .. } => !XESS_OWN.contains(rel),
        })
        .chain(fsr_files)
        .chain(f5_files)
        .copied()
        .collect();
    for &rel in &managed {
        let dest = target_dir.join(rel);
        if dest.exists() && !is_owned(rel) {
            anyhow::bail!(
                "Preserving existing player-owned file {} (not managed by Tequila)",
                dest.display()
            );
        }
    }

    // (Back from OptiScaler-F5, or from another maker of the frames: only what was put there for it.)
    for rel in F5_FILES.into_iter().chain(XESS_OWN).chain(FSR_OWN).filter(|rel| is_owned(rel) && !managed.contains(rel)) {
        remove_if_exists(&target_dir.join(rel))?;
    }
    for rel in MANAGED_DIRS {
        let _ = fs::remove_dir(target_dir.join(rel));
    }
    // Write the ownership marker first so a partial install can always be cleanly rolled back.
    write_marker(target_dir, &managed)?;

    let mut copies = vec![(sources.optiscaler_dll.clone(), PROXY_DLL)];
    match &sources.maker {
        Maker::Xess { plugin_dll, xess_dir } => copies.extend([
            (xess_dir.join(XESS_FILES[0]), XESS_OWN[0]),
            (xess_dir.join(XESS_FILES[1]), XESS_OWN[1]),
            (plugin_dll.clone(), PLUGIN_REL),
        ]),
        Maker::DirectXess { xess_dir } => copies.extend(XESS_FILES.iter().zip(XESS_OWN).map(|(name, rel)| (xess_dir.join(name), rel))),
        Maker::Fsr { dir } => copies.extend(FSR_FILES.iter().zip(FSR_OWN).map(|(name, rel)| (dir.join(name), rel))),
        Maker::Dlss => {}
    }
    for (from, rel) in &copies {
        let to = target_dir.join(rel);
        if !same_file_bytes(from, &to) {
            atomic_write(&to, &fs::read(from).with_context(|| format!("Reading {}", from.display()))?)?;
        }
    }

    if let Some(streamline_dir) = &sources.streamline_dir {
        for name in STREAMLINE_FILES {
            let rel = format!("OptiScaler/streamline/{name}");
            let from = streamline_dir.join(name);
            let to = target_dir.join(&rel);
            if !same_file_bytes(&from, &to) {
                atomic_write(&to, &fs::read(&from).with_context(|| format!("Reading {}", from.display()))?)?;
            }
        }
    }

    if let Some(f5) = &sources.f5 {
        let to = target_dir.join(F5_FORWARDER);
        if !same_file_bytes(&f5.forwarder, &to) {
            atomic_write(&to, &fs::read(&f5.forwarder).with_context(|| format!("Reading {}", f5.forwarder.display()))?)?;
        }
        place_model(&f5.model, &target_dir.join(F5_MODEL))?;
    }

    update_ini(target_dir, multiplier, sources.route, pair, sources.f5.is_some())
}

/// Removes every file listed in Tequila's marker file inside `target_dir`, the marker itself, and any empty
/// subdirectories created for OptiScaler. Does nothing when no Tequila marker is present. An `OptiScaler.ini` with
/// anything of the player's in it becomes [`SAVED_CONFIG`] instead.
///
/// Every file is tried even when one cannot be removed. The error names all that stayed, and the marker is
/// kept so that a later cleanup tries them again.
pub fn cleanup(target_dir: &Path) -> Result<()> {
    let Some(owned) = read_marker(target_dir)? else {
        return Ok(());
    };
    let mut failures: Vec<String> = Vec::new();
    for rel in &owned {
        let path = target_dir.join(rel);
        let outcome = if rel.eq_ignore_ascii_case(CONFIG_FILE) {
            match read_ini(&path) {
                Ok(Some(text)) if !text.trim().is_empty() && !untouched(&text) => {
                    fs::rename(&path, target_dir.join(SAVED_CONFIG))
                        .with_context(|| format!("Keeping {}", path.display()))
                }
                Ok(_) => remove_if_exists(&path),
                Err(error) => Err(error),
            }
        } else {
            remove_if_exists(&path)
        };
        if let Err(error) = outcome {
            failures.push(format!("{error:#}"));
        }
    }
    if failures.is_empty()
        && let Err(error) = remove_if_exists(&marker_path(target_dir))
    {
        failures.push(format!("{error:#}"));
    }
    for rel in MANAGED_DIRS {
        // Only removes the directory when completely empty so player files stay intact.
        let _ = fs::remove_dir(target_dir.join(rel));
    }
    ensure!(
        failures.is_empty(),
        "Could not remove {} OptiScaler file(s), so OptiScaler may still load. Close the game and try again. {}",
        failures.len(),
        failures.join("; ")
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        let mut stack = vec![dir.to_owned()];
        while let Some(folder) = stack.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    out.push((path.strip_prefix(dir).unwrap().to_owned(), fs::read(&path).unwrap()));
                }
            }
        }
        out.sort();
        out
    }

    struct Fixture {
        _temp: tempfile::TempDir,
        root: PathBuf,
        target: PathBuf,
        sources: Sources,
    }

    impl Fixture {
        fn new() -> Self {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().join("root");
            let target = temp.path().join("native");
            fs::create_dir_all(root.join(OPTI_RUNTIME_FOLDER)).unwrap();
            fs::create_dir_all(root.join("dlssg-to-xefg")).unwrap();
            fs::create_dir_all(root.join("xess")).unwrap();
            fs::create_dir_all(&target).unwrap();
            let optiscaler_dll = root.join(OPTI_RUNTIME_FOLDER).join(OPTI_DLL_NAME);
            let plugin_dll = root.join("dlssg-to-xefg").join(PLUGIN_DLL_NAME);
            let xess_dir = root.join("xess");
            fs::write(&optiscaler_dll, b"optiscaler-v10").unwrap();
            fs::write(&plugin_dll, b"dlssg-to-xefg-b34").unwrap();
            fs::write(xess_dir.join("libxess_fg.dll"), b"xess-fg").unwrap();
            fs::write(xess_dir.join("libxell.dll"), b"xell").unwrap();
            Self {
                _temp: temp,
                root,
                target,
                sources: Sources {
                    optiscaler_dll,
                    input: Input::Nvngx,
                    maker: Maker::Xess { plugin_dll, xess_dir },
                    streamline_dir: None,
                    route: Route::NvidiaNative,
                    f5: None,
                },
            }
        }
    }

    #[test]
    fn render_ini_writes_expected_keys_for_2x_through_6x() {
        for mult in 2..=6u32 {
            let interp = mult - 1;
            let ini = render_ini(mult, "..\\dlss", Route::NvidiaNative, Output::Xess);
            assert!(ini.contains("[Upscalers]\r\nDx12Upscaler=dlss\r\nRRUpscaler=dlssd\r\n"), "{ini}");
            assert!(ini.contains("[DLSS]\r\nEnabled=true\r\n"), "{ini}");
            assert!(ini.contains("[FrameGen]\r\nEnabled=true\r\nFGInput=nvngxfg\r\nFGOutput=auto\r\nFGNvngxReplacement=dlssg-to-xefg\r\n"), "{ini}");
            assert!(ini.contains(&format!("[DLSSG]\r\nInterpolationCount={interp}\r\nOverrideInterpolationCount={interp}\r\n")), "{ini}");
            assert!(ini.contains(&format!("[XeFG]\r\nInterpolationCount={interp}\r\nOverrideInterpolationCount={interp}\r\n")), "{ini}");
            assert!(ini.contains("[Spoofing]\r\nDxgi=false\r\nSpoofHAGS=true\r\n"), "{ini}");
            assert!(ini.contains("OptiDllPath=.\\OptiScaler\r\n"), "{ini}");
            assert!(ini.contains("NvngxDlssPath=..\\dlss\r\n"), "{ini}");
            assert!(ini.contains("NvngxFeaturePath=..\\dlss\r\n"), "{ini}");
            assert!(ini.contains("XeFGPath=.\\OptiScaler\\libxess_fg.dll\r\n"), "{ini}");
            assert!(ini.contains("XeLLPath=.\\OptiScaler\\libxell.dll\r\n"), "{ini}");
        }
        // Out-of-range inputs clamp cleanly.
        assert!(render_ini(1, ".\\dlss", Route::NvidiaNative, Output::Xess).contains("InterpolationCount=1\r\n"));
        assert!(render_ini(9, ".\\dlss", Route::NvidiaNative, Output::Xess).contains("InterpolationCount=5\r\n"));
    }

    #[test]
    fn the_players_ini_is_back_after_a_visit_to_1_0_0() {
        let fx = Fixture::new();
        let ini = fx.target.join(CONFIG_FILE);
        install(&fx.target, &fx.sources, 3).unwrap();
        let own = fs::read_to_string(&ini).unwrap() + "[Menu]\r\nScale=2\r\n";
        fs::write(&ini, &own).unwrap();
        cleanup(&fx.target).unwrap();
        // 1.0.0 with its shorter list and its own text.
        let theirs = render_ini(3, dlss_rel_path(&fx.target), Route::NvidiaNative, Output::Xess).replacen("Generation.", "Generation (RTX 20/30).", 1);
        fs::write(&ini, theirs).unwrap();
        write_marker(&fx.target, &MANAGED_FILES[..5]).unwrap();
        install(&fx.target, &fx.sources, 3).unwrap();
        assert_eq!(fs::read_to_string(&ini).unwrap(), own);
        assert!(!fx.target.join(SAVED_CONFIG).exists());
        // One that was put aside as it is no text is not taken again.
        fs::write(fx.target.join(SAVED_CONFIG), b"\0\0").unwrap();
        fs::write(&ini, render_ini(3, dlss_rel_path(&fx.target), Route::NvidiaNative, Output::Xess)).unwrap();
        install(&fx.target, &fx.sources, 3).unwrap();
        assert!(fx.target.join(SAVED_CONFIG).exists());
    }

    #[test]
    fn install_update_and_cleanup_are_fully_reversible() {
        let fx = Fixture::new();
        assert_eq!(find_sources(&fx.root, &fx.root, Route::NvidiaNative, Output::Xess), Some(fx.sources.clone()));

        install(&fx.target, &fx.sources, 3).unwrap();
        assert_eq!(fs::read(fx.target.join(PROXY_DLL)).unwrap(), b"optiscaler-v10");
        assert_eq!(fs::read(fx.target.join("OptiScaler/libxess_fg.dll")).unwrap(), b"xess-fg");
        assert_eq!(fs::read(fx.target.join("OptiScaler/libxell.dll")).unwrap(), b"xell");
        assert_eq!(fs::read(fx.target.join(PLUGIN_REL)).unwrap(), b"dlssg-to-xefg-b34");
        assert!(fs::read_to_string(fx.target.join(CONFIG_FILE)).unwrap().contains("InterpolationCount=2\r\n"));
        assert!(marker_path(&fx.target).is_file());

        // Re-running with the same multiplier is idempotent.
        let before = snapshot(&fx.target);
        install(&fx.target, &fx.sources, 3).unwrap();
        assert_eq!(snapshot(&fx.target), before);

        // Changing multiplier updates OptiScaler.ini without touching DLLs.
        install(&fx.target, &fx.sources, 6).unwrap();
        assert!(fs::read_to_string(fx.target.join(CONFIG_FILE)).unwrap().contains("InterpolationCount=5\r\n"));
        assert!(fs::read_to_string(fx.target.join(CONFIG_FILE)).unwrap().contains("OverrideInterpolationCount=5\r\n"));

        // Invalid multipliers are rejected.
        assert!(install(&fx.target, &fx.sources, 1).is_err());
        assert!(install(&fx.target, &fx.sources, 7).is_err());

        // Cleanup removes every managed file and empty folder.
        cleanup(&fx.target).unwrap();
        assert!(snapshot(&fx.target).is_empty());
        assert!(!fx.target.join(OPTI_FOLDER).exists());
    }

    #[test]
    fn f5_takes_optiscalers_place_and_goes_without_a_trace() {
        let fx = Fixture::new();
        let find = |rtx50| find_f5_sources(&fx.root, &fx.root, Route::NvidiaNative, rtx50, Output::Xess);
        fs::create_dir_all(fx.root.join(F5_RUNTIME_FOLDER)).unwrap();
        fs::write(fx.root.join(F5_RUNTIME_FOLDER).join(OPTI_DLL_NAME), b"optiscaler-f5").unwrap();
        fs::write(fx.root.join(F5_RUNTIME_FOLDER).join(F5_FORWARDER), b"forwarder").unwrap();
        fs::create_dir_all(fx.root.join("dlss")).unwrap();
        fs::write(fx.root.join("dlss").join(F5_MODEL), b"signed").unwrap();
        // The signed model is no use on other cards.
        assert_eq!(find(false), None);
        assert_eq!(find(true).unwrap().f5.unwrap().model, fx.root.join("dlss").join(F5_MODEL));
        fs::create_dir_all(fx.root.join("dlss-nr-compat")).unwrap();
        let compat = fx.root.join("dlss-nr-compat").join(F5_MODEL);
        fs::write(&compat, b"compat model").unwrap();
        assert_eq!(find_f5_sources(&fx.root, &fx.root, Route::CrossVendor, false, Output::Xess), None);
        let f5 = find(false).unwrap();
        assert_eq!(f5.f5.as_ref().unwrap().model, compat);

        let read = |rel: &str| fs::read(fx.target.join(rel)).unwrap();
        let ini = || String::from_utf8(read(CONFIG_FILE)).unwrap();
        install(&fx.target, &f5, 3).unwrap();
        assert_eq!(read(PROXY_DLL), b"optiscaler-f5");
        assert_eq!((read(F5_FORWARDER), read(F5_MODEL)), (b"forwarder".to_vec(), b"compat model".to_vec()));
        assert!(ini().contains("FGNvngxReplacement=dlssg-to-xefg") && ini().ends_with(F5_INI), "{}", ini());
        let before = snapshot(&fx.target);
        install(&fx.target, &f5, 3).unwrap();
        assert_eq!(snapshot(&fx.target), before);
        // Another model is taken over.
        fs::remove_file(&compat).unwrap();
        fs::write(&compat, b"a newer compat model").unwrap();
        install(&fx.target, &f5, 3).unwrap();
        assert_eq!(read(F5_MODEL), b"a newer compat model");

        // With nothing of the player's, all of it goes, and the sources stay.
        cleanup(&fx.target).unwrap();
        assert!(snapshot(&fx.target).is_empty());
        assert_eq!(fs::read(&compat).unwrap(), b"a newer compat model");

        // What F5's menu saved stays: switched off there (or left to F5's own default), it is not switched on again.
        for off in ["Enabled=false", "Enabled=auto"] {
            install(&fx.target, &f5, 3).unwrap();
            fs::write(fx.target.join(CONFIG_FILE), ini().replace("[DlssNr]\r\nEnabled=true", &format!("[DlssNr]\r\n{off}"))).unwrap();
            install(&fx.target, &f5, 4).unwrap();
            assert!(ini().contains(&format!("[DlssNr]\r\n{off}\r\n")) && ini().contains("InterpolationCount=3\r\n"), "{}", ini());
            cleanup(&fx.target).unwrap();
            fs::remove_file(fx.target.join(SAVED_CONFIG)).unwrap();
        }

        // Back to OptiScaler v10: its file again, and F5's two are gone.
        install(&fx.target, &f5, 3).unwrap();
        install(&fx.target, &fx.sources, 3).unwrap();
        assert_eq!(read(PROXY_DLL), b"optiscaler-v10");
        assert!(F5_FILES.iter().all(|rel| !fx.target.join(rel).exists()));

        // A model the player put there is not ours: F5 is refused, v10 never looks at it, and it stays.
        fs::write(fx.target.join(F5_MODEL), b"player's").unwrap();
        assert!(install(&fx.target, &f5, 3).is_err());
        install(&fx.target, &fx.sources, 3).unwrap();
        cleanup(&fx.target).unwrap();
        assert_eq!(read(F5_MODEL), b"player's");
    }

    #[test]
    fn player_owned_files_are_never_overwritten_or_deleted() {
        for existing in [PROXY_DLL, CONFIG_FILE, "OptiScaler/libxess_fg.dll"] {
            let fx = Fixture::new();
            let path = fx.target.join(existing);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, b"player-owned").unwrap();
            let before = snapshot(&fx.target);
            assert!(install(&fx.target, &fx.sources, 4).is_err(), "{existing} should block overwrite");
            assert_eq!(snapshot(&fx.target), before);
            cleanup(&fx.target).unwrap();
            assert_eq!(snapshot(&fx.target), before);
        }

        // Extra player file inside OptiScaler/ survives cleanup of Tequila's managed files.
        let fx = Fixture::new();
        install(&fx.target, &fx.sources, 2).unwrap();
        let note = fx.target.join("OptiScaler/my-notes.txt");
        fs::write(&note, b"keep me").unwrap();
        cleanup(&fx.target).unwrap();
        assert_eq!(fs::read(&note).unwrap(), b"keep me");
        assert!(!fx.target.join(PROXY_DLL).exists());
        assert!(!fx.target.join(CONFIG_FILE).exists());
        assert!(!fx.target.join(PLUGIN_REL).exists());
    }

    /// What OptiScaler's menu saves: all of its sections, with spaces around `=`, and Dynamic MFG on.
    const SAVED_BY_THE_MENU: &str = "; OptiScaler\n[Upscalers]\nDx12Upscaler = dlss\nRRUpscaler = dlssd\n\n[FrameGen]\n; which one\nEnabled = true\nFGInput = NvngxFG\nFGOutput = auto\nFGNvngxReplacement = dlssg-to-xefg\n\n[DLSSG]\nInterpolationCount = 3\nOverrideInterpolationCount = auto\nOverrideForceDMFG = true\nFramerateTargetDMFG = 60.000000\n\n[Menu]\nShortcutKey = 0x2D\n";

    fn ini(fx: &Fixture) -> String {
        read_ini(&fx.target.join(CONFIG_FILE)).unwrap().unwrap()
    }

    fn value<'a>(text: &'a str, at: &str, key: &str) -> Vec<&'a str> {
        entries(text).into_iter().filter(|e| e.0 == at && e.1 == key).map(|e| e.2).collect()
    }

    #[test]
    fn the_players_dynamic_mfg_is_there_after_the_next_start() {
        let fx = Fixture::new();
        install(&fx.target, &fx.sources, 4).unwrap();
        fs::write(fx.target.join(CONFIG_FILE), SAVED_BY_THE_MENU).unwrap();
        install(&fx.target, &fx.sources, 4).unwrap();
        let after = ini(&fx);
        assert_eq!(value(&after, "DLSSG", "OverrideForceDMFG"), ["true"]);
        assert_eq!(value(&after, "DLSSG", "FramerateTargetDMFG"), ["60.000000"]);
        assert_eq!(value(&after, "DLSSG", "OverrideInterpolationCount"), ["3"]);
        // Every other line of the player's is there, in its order. What the file lacked has come in, once.
        let mut lines = after.lines();
        assert!(SAVED_BY_THE_MENU.lines().filter(|line| !line.starts_with("OverrideInterpolationCount")).all(|line| lines.any(|l| l == line)), "{after}");
        assert!(!after.contains('\r'));
        for (at, key, wanted) in entries(&render_ini(4, "..\\dlss", Route::NvidiaNative, Output::Xess)) {
            let is = value(&after, at, key);
            assert!(is.len() == 1 && is[0].eq_ignore_ascii_case(wanted), "{at} {key}: {is:?}");
        }
        // Nothing is left to write at the start after that: a file set to read-only is no error then.
        let path = fx.target.join(CONFIG_FILE);
        let mut only_read = fs::metadata(&path).unwrap().permissions();
        only_read.set_readonly(true);
        fs::set_permissions(&path, only_read.clone()).unwrap();
        install(&fx.target, &fx.sources, 4).unwrap();
        #[allow(clippy::permissions_set_readonly_false)]
        only_read.set_readonly(false);
        fs::set_permissions(&path, only_read).unwrap();
        assert_eq!(ini(&fx), after);
    }

    #[test]
    fn the_multiplier_is_written_with_dynamic_mfg_on_or_off() {
        let ours = render_ini(6, ".\\dlss", Route::NvidiaNative, Output::Xess);
        let off = SAVED_BY_THE_MENU.replace("OverrideForceDMFG = true", "OverrideForceDMFG = false");
        let after = merge_ini(&off, &ours);
        assert_eq!(value(&after, "DLSSG", "OverrideInterpolationCount"), ["5"]);
        assert!(after.contains("OverrideInterpolationCount = 5\n") && after.contains("FramerateTargetDMFG = 60.000000\n"));
        let after = merge_ini(SAVED_BY_THE_MENU, &ours);
        for at in ["DLSSG", "XeFG"] {
            assert_eq!([value(&after, at, "InterpolationCount"), value(&after, at, "OverrideInterpolationCount")], [["5"], ["5"]]);
        }
        assert_eq!(value(&after, "DLSSG", "OverrideForceDMFG"), ["true"]);
    }

    /// 2x to 4x over a change without the mode going off, a start with nothing changed, the mode off and on again, and the
    /// parts gone: every count is the multiplier less one, and the player's own keys stay.
    #[test]
    fn every_count_follows_the_multiplier_and_the_players_keys_stay() {
        let old = "[DLSSG]\nInterpolationCount = 1\nOverrideInterpolationCount = 1\nOverrideForceDMFG = true\n\n[XeFG]\nInterpolationCount = 1\nDebugView = false\n\n[Menu]\nScale = 1.5\n";
        for waits in [false, true] {
            let fx = Fixture::new();
            if waits {
                fs::write(fx.target.join(SAVED_CONFIG), old).unwrap();
            } else {
                install(&fx.target, &fx.sources, 2).unwrap();
                fs::write(fx.target.join(CONFIG_FILE), old).unwrap();
            }
            let holds = |times: u32| {
                let text = ini(&fx);
                let count = (times - 1).to_string();
                for (at, key) in [("DLSSG", "InterpolationCount"), ("DLSSG", "OverrideInterpolationCount"), ("XeFG", "InterpolationCount"), ("XeFG", "OverrideInterpolationCount")] {
                    assert_eq!(value(&text, at, key), [count.as_str()], "{at} {key} at {times}x: {text}");
                }
                assert_eq!(value(&text, "Menu", "Scale"), ["1.5"]);
                assert_eq!(value(&text, "XeFG", "DebugView"), ["false"]);
            };
            for times in [3, 2, 4, 3, 3] {
                install(&fx.target, &fx.sources, times).unwrap();
                holds(times);
            }
            cleanup(&fx.target).unwrap();
            refresh_ini(&fx.target, 2, Route::NvidiaNative).unwrap();
            assert!(!fx.target.join(CONFIG_FILE).exists(), "nothing is written while the mode is off");
            install(&fx.target, &fx.sources, 4).unwrap();
            holds(4);
            refresh_ini(&fx.target, 3, Route::NvidiaNative).unwrap();
            holds(3);
        }
    }

    #[test]
    fn cleanup_tries_every_file_and_reports_all_that_stayed() {
        let fx = Fixture::new();
        install(&fx.target, &fx.sources, 2).unwrap();
        // A directory in a file's place cannot be removed as a file.
        for rel in [PROXY_DLL, "OptiScaler/libxess_fg.dll"] {
            fs::remove_file(fx.target.join(rel)).unwrap();
            fs::create_dir(fx.target.join(rel)).unwrap();
        }

        let error = format!("{:#}", cleanup(&fx.target).unwrap_err());
        assert!(error.contains("Could not remove 2 "), "{error}");
        assert!(error.contains(PROXY_DLL) && error.contains("libxess_fg.dll"), "{error}");
        for rel in [CONFIG_FILE, "OptiScaler/libxell.dll", PLUGIN_REL] {
            assert!(!fx.target.join(rel).exists(), "{rel} should be removed despite earlier failures");
        }
        assert!(marker_path(&fx.target).is_file(), "the marker stays so cleanup can be retried");

        for rel in [PROXY_DLL, "OptiScaler/libxess_fg.dll"] {
            fs::remove_dir(fx.target.join(rel)).unwrap();
        }
        cleanup(&fx.target).unwrap();
        assert!(!fx.target.join(OPTI_FOLDER).exists());
    }

    #[test]
    fn merging_changes_values_in_place_and_twice_is_once() {
        let ours = "[A]\r\nX=1\r\nY=2\r\n[B]\r\nZ=3\r\n";
        for (before, after) in [
            ("", "[A]\r\nX=1\r\nY=2\r\n\r\n[B]\r\nZ=3\r\n"),
            // Another section's key of the same name is another key. A comment is none.
            ("[C]\nX=9\n;X=8\n\n[a]\n;X=7\nx =  0", "[C]\nX=9\n;X=8\n\n[a]\n;X=7\nx =  1\nY=2\n\n[B]\nZ=3\n"),
            // The reader takes the last of two.
            ("[A]\r\nX=5\r\nX=6\r\nY=2\r\n\r\n[B]\r\nZ=3\r\nmine\r\n", "[A]\r\nX=1\r\nX=1\r\nY=2\r\n\r\n[B]\r\nZ=3\r\nmine\r\n"),
        ] {
            assert_eq!(merge_ini(before, ours), after);
            assert_eq!(merge_ini(after, ours), after);
        }
        let whole = render_ini(3, ".\\dlss", Route::NvidiaNative, Output::Xess);
        assert_eq!(merge_ini(&whole, &whole), whole);
    }

    #[test]
    fn the_players_settings_wait_while_the_mode_is_off() {
        let fx = Fixture::new();
        install(&fx.target, &fx.sources, 4).unwrap();
        fs::write(fx.target.join(CONFIG_FILE), SAVED_BY_THE_MENU).unwrap();
        install(&fx.target, &fx.sources, 4).unwrap();
        let with = snapshot(&fx.target);
        cleanup(&fx.target).unwrap();
        assert_eq!(snapshot(&fx.target).into_iter().map(|f| f.0).collect::<Vec<_>>(), [PathBuf::from(SAVED_CONFIG)]);
        // Twice off is off, and the mode comes back with all of it.
        cleanup(&fx.target).unwrap();
        install(&fx.target, &fx.sources, 4).unwrap();
        assert_eq!(snapshot(&fx.target), with);
    }

    #[test]
    fn a_file_that_is_no_text_is_put_aside_and_other_code_pages_stay() {
        let fx = Fixture::new();
        install(&fx.target, &fx.sources, 2).unwrap();
        let path = fx.target.join(CONFIG_FILE);
        fs::write(&path, [0; 40]).unwrap();
        install(&fx.target, &fx.sources, 2).unwrap();
        assert!(untouched(&ini(&fx)));
        assert_eq!(fs::read(fx.target.join(SAVED_CONFIG)).unwrap(), [0; 40]);

        // An empty one is written anew. A path in the PC's own code page, and a byte order mark, are kept byte by byte.
        fs::write(&path, b"\r\n").unwrap();
        install(&fx.target, &fx.sources, 2).unwrap();
        assert!(untouched(&ini(&fx)));
        let players = b"\xEF\xBB\xBF[Menu]\r\nFont=C:\\Pol\xEDcia\\a.ttf\r\n";
        fs::write(&path, players).unwrap();
        install(&fx.target, &fx.sources, 2).unwrap();
        assert!(fs::read(&path).unwrap().starts_with(players));
        assert_eq!(value(&ini(&fx), "Menu", "Font").len(), 1);

        // One that cannot be read (here a folder) is an error, not a new file.
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(install(&fx.target, &fx.sources, 2).is_err());
        assert!(path.is_dir());
    }

    #[test]
    fn the_geforce_route_overrides_the_multiplier_through_the_engines_streamline() {
        let ini = render_ini(3, "..\\dlss", Route::NvidiaNative, Output::Xess);
        assert!(ini.contains("OverrideInterpolationCount=2\r\n"), "{ini}");
        assert!(Route::NvidiaNative.engine_streamline(), "the override has no other way in");
    }

    #[test]
    fn find_sources_requires_all_three_runtimes() {
        let fx = Fixture::new();
        fs::remove_file(fx.root.join("xess").join("libxell.dll")).unwrap();
        assert_eq!(find_sources(&fx.root, &fx.root, Route::NvidiaNative, Output::Xess), None);
    }

    #[test]
    fn cross_vendor_route_needs_and_installs_streamline_and_uses_upscaler_input() {
        let fx = Fixture::new();
        assert_eq!(route_for_vendor(Some(0x10de)), Some(Route::NvidiaNative));
        assert_eq!(route_for_vendor(Some(0x1002)), Some(Route::CrossVendor));
        assert_eq!(route_for_vendor(Some(0x8086)), Some(Route::CrossVendor));
        assert_eq!(route_for_vendor(None), None);
        assert_eq!(route_for_vendor(Some(0x1234)), None);
        assert!(!Route::CrossVendor.engine_streamline(), "OptiScaler brings its own");
        let upscaler = Pair { input: Input::Upscaler, output: Output::Xess };
        assert_eq!(find_sources(&fx.root, &fx.root, Route::CrossVendor, upscaler), None, "no partial Streamline installs");

        let streamline = fx.root.join("streamline");
        fs::create_dir_all(&streamline).unwrap();
        for name in STREAMLINE_FILES {
            fs::write(streamline.join(name), name.as_bytes()).unwrap();
        }
        let sources = find_sources(&fx.root, &fx.root, Route::CrossVendor, upscaler).unwrap();
        assert_eq!(sources.streamline_dir.as_deref(), Some(streamline.as_path()));
        assert_eq!(sources.route, Route::CrossVendor);
        let ini = render_ini(4, "..\\dlss", Route::CrossVendor, Output::Xess);
        assert!(ini.contains("Dx12Upscaler=xess\r\nRRUpscaler=auto\r\n"), "{ini}");
        assert!(ini.contains("FGInput=upscaler\r\nFGOutput=dlssg\r\nFGNvngxReplacement=dlssg-to-xefg\r\n"), "{ini}");
        assert!(ini.contains("Dxgi=false\r\n"), "{ini}");
        install(&fx.target, &sources, 4).unwrap();
        for name in STREAMLINE_FILES {
            assert_eq!(fs::read(fx.target.join("OptiScaler/streamline").join(name)).unwrap(), name.as_bytes());
        }
        cleanup(&fx.target).unwrap();
        assert!(!fx.target.join("OptiScaler/streamline").exists());
    }

    fn pair(input: Input, output: Output) -> Pair {
        Pair { input, output }
    }

    /// The same choices as `optiscalerInputBlock` and `optiscalerOutputBlock` in launcher/src/frame-gen.js.
    #[test]
    fn a_pair_that_does_not_work_on_the_card_gives_way_to_xess() {
        let (nvidia, other) = (Route::NvidiaNative, Route::CrossVendor);
        let (rtx50, rtx40, rtx30) = (Some("NVIDIA GeForce RTX 5070"), Some("NVIDIA GeForce RTX 4060"), Some("NVIDIA GeForce RTX 3060 Ti"));
        let radeon = Some("AMD Radeon RX 9070");
        for (input, output) in Input::ALL.into_iter().flat_map(|input| Output::ALL.map(|output| (input, output))) {
            let (chosen, xess) = (pair(input, output), pair(input, Output::Xess));
            let of = |route, gpu| Pair::of(input.name(), output.name(), route, gpu);
            assert_eq!((Input::named(input.name()), Output::named(output.name())), (Some(input), Some(output)));
            // NVIDIA's frames come from the engine's own request alone, and not at all on an RTX 30.
            let foreign = output == Output::Dlss && input != Input::Nvngx;
            assert_eq!([rtx50, rtx40].map(|gpu| of(nvidia, gpu)), [if foreign { xess } else { chosen }; 2]);
            assert_eq!(of(nvidia, rtx30), if output == Output::Dlss { xess } else { chosen });
            assert_eq!(of(other, radeon), pair(Input::Upscaler, Output::Xess));
            for f5 in [false, true] {
                let most = [rtx50, rtx40].map(|gpu| chosen.most(nvidia, gpu, f5));
                let xess = if input == Input::Nvngx || f5 { 6 } else { 2 };
                assert_eq!(most, match output { Output::Xess => [xess; 2], Output::Dlss => [6, 2], Output::Fsr => [2, 2] }, "{chosen:?} {f5}");
            }
        }
        assert_eq!(pair(Input::Upscaler, Output::Xess).most(other, radeon, false), 6);
        assert_eq!(Pair::of("fsrfg", "nukems", nvidia, rtx40), Pair::default());
        assert_eq!(Pair::all().count(), 7);
    }

    #[test]
    fn each_output_has_its_own_words_and_counts() {
        for (output, replacement, hags, counts) in [(Output::Xess, "dlssg-to-xefg", "true", "5"), (Output::Dlss, "None", "false", "5"), (Output::Fsr, "FFX", "true", "1")] {
            let text = render_ini(6, "..\\dlss", Route::NvidiaNative, output);
            assert_eq!(value(&text, "FrameGen", "FGInput"), ["nvngxfg"]);
            assert_eq!(value(&text, "FrameGen", "FGNvngxReplacement"), [replacement]);
            assert_eq!(value(&text, "Spoofing", "SpoofHAGS"), [hags]);
            assert_eq!(value(&text, "DLSSG", "OverrideInterpolationCount"), [counts]);
            assert_eq!(value(&text, "Libraries", "XeFGPath").len(), usize::from(output == Output::Xess));
            assert!(value(&text, "MFGUnlock", "XeFG").is_empty());
            assert!(untouched(&text) && untouched(&merge_ini(&text, F5_INI)), "{text}");
            assert_eq!(pair_in(&text), output.into());
            assert_eq!(render_ini(6, "..\\dlss", Route::CrossVendor, output), render_ini(6, "..\\dlss", Route::CrossVendor, Output::Xess));
        }
    }

    /// With each input but the first OptiScaler makes the frames itself, and DLSS goes on upscaling.
    #[test]
    fn each_pair_has_its_own_words() {
        for (input, output, enabled, words, count) in [
            (Input::Streamline, Output::Xess, "auto", ["dlssg", "xefg"], "5"),
            (Input::Streamline, Output::Fsr, "auto", ["dlssg", "fsrfg"], "1"),
            (Input::Upscaler, Output::Xess, "true", ["upscaler", "xefg"], "5"),
            (Input::Upscaler, Output::Fsr, "true", ["upscaler", "fsrfg"], "1"),
        ] {
            let text = render_ini(6, "..\\dlss", Route::NvidiaNative, pair(input, output));
            let said = |at, key| value(&text, at, key).concat();
            assert_eq!([said("Upscalers", "Dx12Upscaler"), said("Upscalers", "RRUpscaler")], ["dlss", "dlssd"]);
            assert_eq!([said("FrameGen", "Enabled"), said("FrameGen", "FGNvngxReplacement")], [enabled, "None"], "{text}");
            assert_eq!([said("FrameGen", "FGInput"), said("FrameGen", "FGOutput")], words);
            assert_eq!([said("DLSSG", "OverrideInterpolationCount"), said("XeFG", "InterpolationCount")], [count; 2]);
            assert_eq!(said("MFGUnlock", "XeFG"), if output == Output::Xess { "true" } else { "" });
            assert!(untouched(&text) && untouched(&merge_ini(&text, F5_INI)), "{text}");
            assert_eq!(pair_in(&text), pair(input, output));
        }
    }

    /// DLSS upscales, what the engine gives Streamline goes in, Intel's library makes the frames, and the multiplier is the
    /// launcher's: with nothing else in between.
    #[test]
    fn streamline_goes_into_intels_library_without_the_plugin() {
        let fx = Fixture::new();
        for (folder, name) in [(F5_RUNTIME_FOLDER, OPTI_DLL_NAME), (F5_RUNTIME_FOLDER, F5_FORWARDER), ("dlss-nr-compat", F5_MODEL)] {
            fs::create_dir_all(fx.root.join(folder)).unwrap();
            fs::write(fx.root.join(folder).join(name), name).unwrap();
        }
        let find = |input| find_f5_sources(&fx.root, &fx.root, Route::NvidiaNative, false, pair(input, Output::Xess));
        assert_eq!(find(Input::Streamline), None, "without the engine's Streamline nothing goes in");
        fs::create_dir_all(fx.root.join("streamline")).unwrap();
        for name in STREAMLINE_FILES {
            fs::write(fx.root.join("streamline").join(name), name).unwrap();
        }
        // (The plugin is not asked for.)
        let (plugin, direct) = (find(Input::Nvngx).unwrap(), find(Input::Streamline).unwrap());
        fs::remove_file(fx.root.join("dlssg-to-xefg").join(PLUGIN_DLL_NAME)).unwrap();
        assert_eq!(find(Input::Streamline).as_ref(), Some(&direct));
        fs::write(fx.root.join("dlssg-to-xefg").join(PLUGIN_DLL_NAME), b"plugin").unwrap();

        for times in 2..=6u32 {
            install(&fx.target, &plugin, times).unwrap();
            assert!(fx.target.join(PLUGIN_REL).is_file());
            install(&fx.target, &direct, times).unwrap();
            let text = ini(&fx);
            let count = (times - 1).to_string();
            for (at, key, wanted) in [
                ("Upscalers", "Dx12Upscaler", "dlss"), ("Upscalers", "RRUpscaler", "dlssd"),
                ("FrameGen", "Enabled", "auto"), ("FrameGen", "FGInput", "dlssg"), ("FrameGen", "FGOutput", "xefg"), ("FrameGen", "FGNvngxReplacement", "None"),
                ("DLSSG", "OverrideInterpolationCount", count.as_str()), ("XeFG", "InterpolationCount", count.as_str()), ("MFGUnlock", "XeFG", "true"),
                ("DlssNr", "Enabled", "true"),
            ] {
                assert_eq!(value(&text, at, key), [wanted], "{at} {key} at {times}x: {text}");
            }
            assert!(!fx.target.join(OPTI_FOLDER).join("custom").exists(), "nobody else stands between them");
            assert!(!fx.target.join("OptiScaler/streamline").exists(), "the engine's Streamline is the one in use");
            assert!(XESS_FILES.iter().all(|name| fx.target.join(OPTI_FOLDER).join(name).is_file()));
            assert!(untouched(&text) && pair_in(&text) == direct.pair());
        }

        // A file the player chose this way in by hand keeps it, their keys stay, and the multiplier is the launcher's.
        let players = "[FrameGen]\nEnabled = true\nFGInput = DLSSG\nFGOutput = XeFG\nFGNvngxReplacement = auto\n\n[DLSSG]\nOverrideInterpolationCount = auto\n\n[XeFG]\nInterpolationCount = 1\nDebugView = false\n\n[MFGUnlock]\nXeFG = auto\nRTX40 = auto\n\n[DlssNr]\nEnabled = false\n";
        fs::write(fx.target.join(CONFIG_FILE), players).unwrap();
        install(&fx.target, &direct, 5).unwrap();
        let text = ini(&fx);
        assert!(text.contains("FGInput = DLSSG\nFGOutput = XeFG\n") && text.contains("DebugView = false\n") && text.contains("[DlssNr]\nEnabled = false\n"), "{text}");
        assert_eq!([value(&text, "DLSSG", "OverrideInterpolationCount"), value(&text, "XeFG", "InterpolationCount")], [["4"], ["4"]]);
        // Back to the plugin: F5's own switch for Intel's library goes off with it.
        install(&fx.target, &plugin, 5).unwrap();
        let text = ini(&fx);
        assert_eq!([value(&text, "MFGUnlock", "XeFG"), value(&text, "FrameGen", "FGInput"), value(&text, "FrameGen", "Enabled")], [["auto"], ["nvngxfg"], ["true"]]);
        // One the player turned on beside another output is theirs.
        fs::write(fx.target.join(CONFIG_FILE), text.replace("XeFG = auto", "XeFG = detect")).unwrap();
        install(&fx.target, &plugin, 5).unwrap();
        assert_eq!(value(&ini(&fx), "MFGUnlock", "XeFG"), ["detect"]);

        // Files and input have to be of one pair.
        assert!(install(&fx.target, &Sources { input: Input::Nvngx, ..direct }, 2).is_err());
    }

    #[test]
    fn changing_the_pair_leaves_nothing_of_the_last_one() {
        let fx = Fixture::new();
        let of = |pair: Pair| find_sources(&fx.root, &fx.root, Route::NvidiaNative, pair);
        let find = |output: Output| of(output.into());
        assert_eq!(find(Output::Fsr), None, "AMD's files are not there yet");
        fs::create_dir_all(fx.root.join("fsr")).unwrap();
        for name in FSR_FILES {
            fs::write(fx.root.join("fsr").join(name), name).unwrap();
        }
        let there = |rels: &[&str]| rels.iter().filter(|rel| fx.target.join(rel).exists()).count();
        fs::create_dir_all(fx.root.join("streamline")).unwrap();
        for name in STREAMLINE_FILES {
            fs::write(fx.root.join("streamline").join(name), name).unwrap();
        }
        // From every pair to every other.
        let steps = Pair::all().flat_map(|from| Pair::all().flat_map(move |to| [from, to]));
        for pair in steps {
            let sources = of(pair).unwrap();
            install(&fx.target, &sources, 4).unwrap();
            let (xess, direct) = (pair.output == Output::Xess, pair.direct_xess(Route::NvidiaNative));
            assert_eq!(there(&XESS_OWN), if !xess { 0 } else if direct { 2 } else { 3 }, "{pair:?}");
            assert_eq!(fx.target.join(PLUGIN_REL).exists(), xess && !direct, "{pair:?}");
            assert_eq!(there(&FSR_OWN), if pair.output == Output::Fsr { 2 } else { 0 }, "{pair:?}");
            assert!(!fx.target.join("OptiScaler/streamline").exists(), "one Streamline, the engine's");
            assert_eq!(ini(&fx), render_ini(4, dlss_rel_path(&fx.target), Route::NvidiaNative, pair));
            let before = snapshot(&fx.target);
            install(&fx.target, &sources, 4).unwrap();
            assert_eq!(snapshot(&fx.target), before);
            // With parts missing at the next start, the files that are there keep their maker.
            refresh_ini(&fx.target, 3, Route::NvidiaNative).unwrap();
            assert_eq!(pair_in(&ini(&fx)), pair);
        }
        install(&fx.target, &find(Output::Xess).unwrap(), 4).unwrap();

        // The player's own keys stay over a change, and only ours are others.
        fs::write(fx.target.join(CONFIG_FILE), SAVED_BY_THE_MENU).unwrap();
        install(&fx.target, &find(Output::Fsr).unwrap(), 4).unwrap();
        let text = ini(&fx);
        assert_eq!(value(&text, "FrameGen", "FGNvngxReplacement"), ["FFX"]);
        assert_eq!(value(&text, "DLSSG", "OverrideInterpolationCount"), ["1"]);
        assert_eq!(value(&text, "DLSSG", "FramerateTargetDMFG"), ["60.000000"]);
        cleanup(&fx.target).unwrap();
        assert_eq!(snapshot(&fx.target).len(), 1, "the player's settings alone");
        fs::remove_file(fx.target.join(SAVED_CONFIG)).unwrap();

        // A file of the player's in the place of one of AMD's blocks FSR, and no other.
        let own = fx.target.join(FSR_OWN[1]);
        fs::create_dir_all(own.parent().unwrap()).unwrap();
        fs::write(&own, b"player's").unwrap();
        assert!(install(&fx.target, &find(Output::Fsr).unwrap(), 2).is_err());
        install(&fx.target, &find(Output::Dlss).unwrap(), 2).unwrap();
        cleanup(&fx.target).unwrap();
        assert_eq!(fs::read(&own).unwrap(), b"player's");

        // No other card is given what does not work there.
        let wrong = Sources { route: Route::CrossVendor, ..find(Output::Dlss).unwrap() };
        assert!(install(&fx.target, &wrong, 2).is_err());
    }

    /// TEQUILA_OPTI_ROOT: a folder with the real runtimes, which is only read. TEQUILA_OPTI_INI: a player's settings to begin with.
    #[test]
    #[ignore = "needs the real runtimes"]
    fn every_pair_with_the_real_runtimes_beside_a_players_settings() {
        let root = PathBuf::from(std::env::var_os("TEQUILA_OPTI_ROOT").unwrap());
        let players = std::env::var_os("TEQUILA_OPTI_INI").map(|path| read_ini(Path::new(&path)).unwrap().unwrap()).unwrap_or_default();
        let gpu = Some("NVIDIA GeForce RTX 4060");
        for f5 in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let target = temp.path().join("native");
            fs::create_dir_all(&target).unwrap();
            fs::write(target.join(SAVED_CONFIG), players.chars().map(|c| c as u8).collect::<Vec<_>>()).unwrap();
            let none = Path::new("");
            let there = Pair::all().collect::<Vec<_>>();
            for pair in there.iter().chain(there.iter().rev()).copied() {
                let sources = if f5 { find_f5_sources(&root, none, Route::NvidiaNative, false, pair) } else { find_sources(&root, none, Route::NvidiaNative, pair) };
                install(&target, &sources.expect("all of its files"), 3.min(pair.most(Route::NvidiaNative, gpu, f5))).unwrap();
                let text = read_ini(&target.join(CONFIG_FILE)).unwrap().unwrap();
                let now = ["Enabled", "FGInput", "FGOutput", "FGNvngxReplacement"].map(|key| value(&text, "FrameGen", key).concat());
                let counts = ["DLSSG", "XeFG"].map(|at| value(&text, at, "OverrideInterpolationCount").concat());
                println!("F5 {f5} {:<18} {:<15} {now:?} counts {counts:?} HAGS {:?} MFGUnlock.XeFG {:?}", pair.input.label(), pair.output.label(), value(&text, "Spoofing", "SpoofHAGS"), value(&text, "MFGUnlock", "XeFG"));
                println!("    {:?}", read_marker(&target).unwrap().unwrap().iter().filter(|rel| target.join(rel).is_file()).collect::<Vec<_>>());
                assert_eq!(pair_in(&text), pair);
                // All of the player's other keys are there, with their values.
                let ours = render_ini(3, ".\\dlss", Route::NvidiaNative, pair);
                for (at, key, was) in entries(&players) {
                    let of_ours = entries(&ours).iter().any(|e| e.0.eq_ignore_ascii_case(at) && e.1.eq_ignore_ascii_case(key));
                    assert!(of_ours || (at, key) == ("MFGUnlock", "XeFG") || value(&text, at, key).contains(&was), "{at} {key}");
                }
            }
            cleanup(&target).unwrap();
            assert!(!target.join(PROXY_DLL).exists());
        }
    }

    #[test]
    fn an_empty_dlss_folder_beside_native_does_not_hide_the_models() {
        let dir = tempfile::tempdir().unwrap();
        let native = dir.path().join("native");
        for folder in [dir.path().join("dlss"), native.join("dlss")] {
            fs::create_dir_all(folder).unwrap();
        }
        assert_eq!(dlss_rel_path(&native), ".\\dlss", "neither has a model");
        fs::write(dir.path().join("dlss/nvngx_dlssd.dll"), b"model").unwrap();
        assert_eq!(dlss_rel_path(&native), "..\\dlss");
        fs::write(native.join("dlss/nvngx_dlss.dll"), b"model").unwrap();
        assert_eq!(dlss_rel_path(&native), ".\\dlss", "its own come first");
    }

    #[test]
    fn a_marker_that_an_editor_saved_is_still_ours() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("OptiScaler")).unwrap();
        fs::write(marker_path(dir.path()), format!("\u{feff}{MARKER_HEADER}\r\ndxgi.dll\r\nOptiScaler\\libxell.dll\r\n..\\other.dll\r\n")).unwrap();
        assert_eq!(read_marker(dir.path()).unwrap().unwrap(), ["dxgi.dll", "OptiScaler/libxell.dll"]);
    }
}
