//! OptiScaler v10 + `dlssg-to-xefg` + Intel XeSS Multi-Frame Generation (2x–6x) on NVIDIA, AMD, or Intel GPUs.
//!
//! Layout placed beside the target executable (`tequila.exe` for Classic, `native/tequila.exe` for Native):
//!
//! - `dxgi.dll` (copy of `OptiScaler.dll` — conflict-free with Tequila's `xinput1_4.dll` / `winmm.dll` / `dinput8.dll` / `version.dll` mod proxies)
//! - `OptiScaler.ini` (Native uses `FGInput=nvngxfg` on all cards; Classic on AMD/Intel uses `FGInput=upscaler` and Streamline's `dlssg` output)
//! - `OptiScaler\libxess_fg.dll` & `OptiScaler\libxell.dll` (reused from Tequila's existing `xess` runtime)
//! - `OptiScaler\custom\dlssg-to-xefg\dlssg\dlssg_to_xefg_intel_is_better.dll` (from `FakeMichau/dlssg-to-xefg`)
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

pub const MIN_MULTIPLIER: u32 = 2;
pub const MAX_MULTIPLIER: u32 = 6;
pub const DEFAULT_MULTIPLIER: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// The game's native DLSS FG request is the input. Native uses the same input on RTX 20/30 and Radeon with XeFG.
    NvidiaNative,
    /// Native sends NGX requests directly to OptiScaler. Its SR fallback is XeSS.
    NativeNgx,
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

pub const fn route_for_engine(vendor: Option<u32>, native: bool) -> Option<Route> {
    match route_for_vendor(vendor) {
        Some(Route::CrossVendor) if native => Some(Route::NativeNgx),
        route => route,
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
    pub plugin_dll: PathBuf,
    pub xess_dir: PathBuf,
    pub streamline_dir: Option<PathBuf>,
    pub route: Route,
}

fn find_file(candidates: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    candidates.into_iter().find(|path| path.is_file())
}

fn has_xess_pair(dir: &Path) -> bool {
    XESS_FILES.iter().all(|name| dir.join(name).is_file())
}

/// Runtime cache folder name for `OptiScaler.dll` (kept distinct from `OptiScaler\` because Windows is case-insensitive).
pub const OPTI_RUNTIME_FOLDER: &str = "optiscaler-runtime";

/// Locates `OptiScaler.dll`, `dlssg_to_xefg_intel_is_better.dll`, and the `libxess_fg.dll` + `libxell.dll` pair.
pub fn find_sources(root: &Path, game_dir: &Path, route: Route) -> Option<Sources> {
    let optiscaler_dll = find_file([
        root.join(OPTI_RUNTIME_FOLDER).join(OPTI_DLL_NAME),
        game_dir.join("bin").join(OPTI_RUNTIME_FOLDER).join(OPTI_DLL_NAME),
    ])?;
    let plugin_dll = find_file([
        root.join("dlssg-to-xefg").join(PLUGIN_DLL_NAME),
        game_dir.join("bin").join("dlssg-to-xefg").join(PLUGIN_DLL_NAME),
    ])?;
    let xess_dir = [root.join("xess"), game_dir.join("bin").join("xess")]
        .into_iter()
        .find(|dir| has_xess_pair(dir))?;
    let streamline_dir = if route == Route::CrossVendor {
        [root.join("streamline"), game_dir.join("bin").join("streamline")]
            .into_iter()
            .find(|dir| STREAMLINE_FILES.iter().all(|name| dir.join(name).is_file()))
    } else {
        None
    };
    if route == Route::CrossVendor && streamline_dir.is_none() {
        return None;
    }
    Some(Sources {
        optiscaler_dll,
        plugin_dll,
        xess_dir,
        streamline_dir,
        route,
    })
}

/// Display the actual missing source, including the game/bin fallback.
pub fn missing_sources(root: &Path, game: &Path, route: Route) -> String {
    let bin = game.join("bin");
    let here = |folder: &str, file: &str| [root, &bin].iter().any(|dir| dir.join(folder).join(file).is_file());
    let mut missing = Vec::new();
    for (folder, file) in [(OPTI_RUNTIME_FOLDER, OPTI_DLL_NAME), ("dlssg-to-xefg", PLUGIN_DLL_NAME)] {
        if !here(folder, file) { missing.push(format!("{folder}/{file}")); }
    }
    if ![root, &bin].iter().any(|dir| has_xess_pair(&dir.join("xess"))) {
        missing.push("xess/libxess_fg.dll + libxell.dll".to_owned());
    }
    if route == Route::CrossVendor && ![root, &bin].iter().any(|dir| STREAMLINE_FILES.iter().all(|f| dir.join("streamline").join(f).is_file())) {
        missing.push("complete Streamline runtime".to_owned());
    }
    format!("OptiScaler: missing {} ({} or {})", missing.join(", "), root.display(), bin.display())
}

/// Resolves the relative path from `target_dir` to Tequila's `dlss` folder (`..\dlss` for `native\`, `.\dlss` for root).
pub fn dlss_rel_path(target_dir: &Path) -> &'static str {
    // Some older installations have an empty native/dlss next to the real
    // shared models. Prefer the launcher's folder when it contains a model.
    if target_dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("native"))
        && target_dir.parent().is_some_and(|root| ["nvngx_dlss.dll", "nvngx_dlssd.dll"].iter().any(|file| root.join("dlss").join(file).is_file()))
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

/// Generates `OptiScaler.ini` for OptiScaler v10 + `dlssg-to-xefg` at the requested multiplier (2x–6x).
/// Points `NvngxDlssPath` / `NvngxFeaturePath` at Tequila's `dlss` folder so OptiScaler keeps DLSS SR + RR
/// active instead of falling back to FSR 2.1.2 when `nvngx_dlss.dll` is not beside `dxgi.dll`.
pub fn render_ini(multiplier: u32, dlss_rel: &str, route: Route) -> String {
    let clamped = multiplier.clamp(MIN_MULTIPLIER, MAX_MULTIPLIER);
    let interp = clamped - 1;
    let (upscaler, rr, input, output) = match route {
        Route::NvidiaNative => ("dlss", "dlssd", "nvngxfg", "auto"),
        Route::NativeNgx => ("xess", "auto", "nvngxfg", "auto"),
        Route::CrossVendor => ("xess", "auto", "upscaler", "dlssg"),
    };
    [
        "; Written by TEQUILA for OptiScaler + dlssg-to-xefg Multi-Frame Generation.",
        "; Turning this mode off in the launcher removes these files and restores the folder.",
        "[Upscalers]",
        &format!("Dx12Upscaler={upscaler}"),
        &format!("RRUpscaler={rr}"),
        "",
        "[DLSS]",
        "Enabled=true",
        "",
        "[FrameGen]",
        "Enabled=true",
        &format!("FGInput={input}"),
        &format!("FGOutput={output}"),
        "FGNvngxReplacement=dlssg-to-xefg",
        "",
        "[DLSSG]",
        &format!("InterpolationCount={interp}"),
        &format!("OverrideInterpolationCount={interp}"),
        "",
        "[XeFG]",
        &format!("InterpolationCount={interp}"),
        &format!("OverrideInterpolationCount={interp}"),
        "",
        "[Spoofing]",
        "Dxgi=false",
        "SpoofHAGS=true",
        "",
        "[Libraries]",
        "OptiDllPath=.\\OptiScaler",
        &format!("NvngxDlssPath={dlss_rel}"),
        &format!("NvngxFeaturePath={dlss_rel}"),
        "XeFGPath=.\\OptiScaler\\libxess_fg.dll",
        "XeLLPath=.\\OptiScaler\\libxell.dll",
        "",
        "[Log]",
        "LogToFile=true",
        "LogLevel=2",
        "SingleFile=true",
        "",
    ]
    .join("\r\n")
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
/// With OptiScaler's Dynamic MFG on (`[DLSSG] OverrideForceDMFG=true`) the player's `[DLSSG] OverrideInterpolationCount`
/// stays as well: the count is OptiScaler's to choose then, and `auto` is what its menu wants there.
fn merge_ini(current: &str, ours: &str) -> String {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let eol = if current.contains('\n') && !current.contains("\r\n") { "\n" } else { "\r\n" };
    let dynamic = entries(current)
        .iter()
        .rfind(|(at, key, _)| same(at, "DLSSG") && same(key, "OverrideForceDMFG"))
        .is_some_and(|(_, _, value)| same(value, "true") || *value == "1");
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
        let players = dynamic && same(&at, "DLSSG") && same(key, "OverrideInterpolationCount");
        if players || same(value, wanted[n].2) {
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

/// Whether `text` is as Tequila writes it, with nothing of the player's.
fn untouched(text: &str) -> bool {
    (MIN_MULTIPLIER..=MAX_MULTIPLIER).any(|n| {
        [".\\dlss", "..\\dlss"].iter().any(|dlss| {
            [Route::NvidiaNative, Route::NativeNgx, Route::CrossVendor]
                .iter()
                .any(|&route| text == render_ini(n, dlss, route))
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

/// Check the same user setting that update_ini will retain or restore.
pub fn dlss_input_enabled(dir: &Path) -> bool {
    let active = dir.join(CONFIG_FILE);
    let source = if active.exists() { active } else { dir.join(SAVED_CONFIG) };
    let Ok(text) = read_ini(&source) else { return false };
    let Some(text) = text else { return true };
    entries(&text).into_iter().rev().find(|(section, key, _)|
        section.eq_ignore_ascii_case("Inputs") && key.eq_ignore_ascii_case("EnableDlssInputs")
    ).is_none_or(|(_, _, value)| !matches!(value.to_ascii_lowercase().as_str(), "false" | "off" | "no" | "0"))
}

/// `OptiScaler.ini` has Tequila's values, and keeps what else the player has in it.
fn update_ini(target_dir: &Path, multiplier: u32, route: Route, isolated: bool) -> Result<()> {
    let (path, saved) = (target_dir.join(CONFIG_FILE), target_dir.join(SAVED_CONFIG));
    if !path.exists() && saved.is_file() {
        fs::rename(&saved, &path).with_context(|| format!("Restoring {}", path.display()))?;
    }
    let mut ours = render_ini(multiplier, dlss_rel_path(target_dir), route);
    if isolated {
        ours = ours.replace(r".\OptiScaler", r".\OptiScaler\tequila-xefg");
    }
    let current = read_ini(&path)?;
    let new = match current.as_deref() {
        // Not a text (a write cut short, UTF-16): OptiScaler could not read it either. It is put aside.
        Some(text) if text.contains('\0') => {
            fs::rename(&path, &saved).with_context(|| format!("Putting {} aside", path.display()))?;
            ours
        }
        Some(text) if !text.trim().is_empty() && !untouched(text) => merge_ini(text, &ours),
        _ => ours,
    };
    // A pre-existing managed installation may have no seed. Keep the player's
    // chosen shortcuts. Only release the default End binding if NR needs it.
    let plugins = target_dir.join(OPTI_FOLDER).join("plugins");
    let nr = plugins.join("dlssnr-amd.asi").is_file();
    let sr = plugins.join("opensr-amd.asi").is_file();
    let new = if nr || sr || plugins.join("OtterRR.asi").is_file() {
        let mut defaults = String::from("[Plugins]\nLoadAsiPlugins=true\nPath=.\\OptiScaler\\plugins\n[Menu]\n");
        let all = entries(&new);
        let value = |section: &str, name: &str| all.iter().rev().find(|(s, k, _)| {
            s.eq_ignore_ascii_case(section) && k.eq_ignore_ascii_case(name)
        }).map(|(_, _, v)| *v);
        if value("Menu", "ShortcutKey").is_none() {
            defaults.push_str("ShortcutKey=0x24\n");
        }
        if nr && matches!(value("Menu", "FGShortcutKey"), None | Some("0x23" | "35" | "auto")) {
            defaults.push_str("FGShortcutKey=-1\n");
        }
        merge_ini(&new, &defaults)
    } else {
        new
    };
    if current.as_deref() != Some(new.as_str()) {
        // (Each character is one byte: Tequila's own text is ASCII.)
        atomic_write(&path, &new.chars().map(|c| c as u8).collect::<Vec<_>>())?;
    }
    Ok(())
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
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    if lines.next().map(str::trim) != Some(MARKER_HEADER) {
        return Ok(None);
    }
    let files = lines
        .map(str::trim)
        .map(|line| line.replace('\\', "/"))
        .filter(|line| is_safe_rel(line) && MANAGED_FILES.iter().chain(PRIVATE_HELPERS.iter()).any(|f| line.eq_ignore_ascii_case(f)))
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
    let path = marker_path(target_dir);
    if fs::read(&path).is_ok_and(|b| b == text.as_bytes()) { return Ok(()); }
    atomic_write(&path, text.as_bytes()).with_context(|| format!("Writing {}", path.display()))
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().context("Path has no parent directory")?;
    fs::create_dir_all(dir).with_context(|| format!("Creating {}", dir.display()))?;
    let mut temp = NamedTempFile::new_in(dir).with_context(|| format!("Creating temporary file for {}", path.display()))?;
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

// An older manual install may have unmarked helpers here. Keep the old
// files intact and point only the helper libraries at a private directory.
const PRIVATE_HELPERS: [&str; 3] = [
    "OptiScaler/tequila-xefg/libxess_fg.dll",
    "OptiScaler/tequila-xefg/libxell.dll",
    "OptiScaler/tequila-xefg/custom/dlssg-to-xefg/dlssg/dlssg_to_xefg_intel_is_better.dll",
];

/// Empty subdirectories removed bottom-up on cleanup.
const MANAGED_DIRS: [&str; 9] = [
    "OptiScaler/tequila-xefg/custom/dlssg-to-xefg/dlssg",
    "OptiScaler/tequila-xefg/custom/dlssg-to-xefg",
    "OptiScaler/tequila-xefg/custom",
    "OptiScaler/tequila-xefg",
    "OptiScaler/streamline",
    "OptiScaler/custom/dlssg-to-xefg/dlssg",
    "OptiScaler/custom/dlssg-to-xefg",
    "OptiScaler/custom",
    OPTI_FOLDER,
];

/// Installs or updates OptiScaler + `dlssg-to-xefg` + XeSS pair + `OptiScaler.ini` in `target_dir`.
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
    ensure!(
        sources.plugin_dll.is_file(),
        "Missing {}",
        sources.plugin_dll.display()
    );
    ensure!(
        has_xess_pair(&sources.xess_dir),
        "{} is missing {} or {}",
        sources.xess_dir.display(),
        XESS_FILES[0],
        XESS_FILES[1]
    );
    if sources.route == Route::CrossVendor {
        ensure!(
            sources.streamline_dir.as_ref().is_some_and(|dir| STREAMLINE_FILES.iter().all(|name| dir.join(name).is_file())),
            "Cross-vendor XeFG requires the complete NVIDIA Streamline runtime"
        );
    }

    let owned = read_marker(target_dir)?.unwrap_or_default();
    let ours = |rel: &str| owned.iter().any(|entry| entry.eq_ignore_ascii_case(rel));
    let unowned = |rel: &str| !ours(rel) && target_dir.join(rel).exists();
    let isolated = sources.route == Route::NativeNgx
        && (MANAGED_FILES[2..5].iter().any(|file| unowned(file)) || PRIVATE_HELPERS.iter().any(|file| ours(file)));
    let helpers = if isolated { &PRIVATE_HELPERS[..] } else { &MANAGED_FILES[2..5] };
    // Only check the paths actually deployed. A folder of old Streamline
    // files cannot veto a Native NGX start. Keep tracking prior owned files
    // until cleanup, without claiming any new player-owned ones.
    let mut files = vec![PROXY_DLL, CONFIG_FILE];
    files.extend_from_slice(helpers);
    if sources.route == Route::CrossVendor {
        files.extend_from_slice(&MANAGED_FILES[5..]);
    }
    for rel in &files {
        ensure!(!unowned(rel), "Preserving existing player-owned file {} (not managed by Tequila)", target_dir.join(rel).display());
    }
    for rel in MANAGED_FILES.iter().chain(PRIVATE_HELPERS.iter()) {
        if ours(rel) && !files.contains(rel) { files.push(rel); }
    }
    write_marker(target_dir, &files)?;
    let copies = [
        (sources.optiscaler_dll.as_path(), PROXY_DLL),
        (&sources.xess_dir.join(XESS_FILES[0]), helpers[0]),
        (&sources.xess_dir.join(XESS_FILES[1]), helpers[1]),
        (sources.plugin_dll.as_path(), helpers[2]),
    ];
    for (from, rel) in copies {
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

    update_ini(target_dir, multiplier, sources.route, isolated)
        .with_context(|| format!("Preparing {}", target_dir.join(CONFIG_FILE).display()))?;
    for rel in [PROXY_DLL, CONFIG_FILE, helpers[0], helpers[1], helpers[2]] {
        let file = target_dir.join(rel);
        ensure!(file.is_file(), "Missing after deployment: {}", file.display());
    }
    Ok(())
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
                    plugin_dll,
                    xess_dir,
                    streamline_dir: None,
                    route: Route::NvidiaNative,
                },
            }
        }
    }

    #[test]
    fn render_ini_writes_expected_keys_for_2x_through_6x() {
        for mult in 2..=6u32 {
            let interp = mult - 1;
            let ini = render_ini(mult, "..\\dlss", Route::NvidiaNative);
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
        assert!(render_ini(1, ".\\dlss", Route::NvidiaNative).contains("InterpolationCount=1\r\n"));
        assert!(render_ini(9, ".\\dlss", Route::NvidiaNative).contains("InterpolationCount=5\r\n"));
    }

    #[test]
    fn install_update_and_cleanup_are_fully_reversible() {
        let fx = Fixture::new();
        assert_eq!(find_sources(&fx.root, &fx.root, Route::NvidiaNative), Some(fx.sources.clone()));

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
        assert_eq!(value(&after, "DLSSG", "OverrideInterpolationCount"), ["auto"]);
        // Every line of the player's is there, in its order. What the file lacked has come in, once.
        let mut lines = after.lines();
        assert!(SAVED_BY_THE_MENU.lines().all(|line| lines.any(|l| l == line)), "{after}");
        assert!(!after.contains('\r'));
        for (at, key, wanted) in entries(&render_ini(4, "..\\dlss", Route::NvidiaNative)) {
            let is = value(&after, at, key);
            assert!(is.len() == 1 && (is[0].eq_ignore_ascii_case(wanted) || key == "OverrideInterpolationCount" && at == "DLSSG"), "{at} {key}: {is:?}");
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
    fn the_multiplier_counts_unless_dynamic_mfg_is_on() {
        let ours = render_ini(6, ".\\dlss", Route::NvidiaNative);
        let off = SAVED_BY_THE_MENU.replace("OverrideForceDMFG = true", "OverrideForceDMFG = false");
        let after = merge_ini(&off, &ours);
        assert_eq!(value(&after, "DLSSG", "OverrideInterpolationCount"), ["5"]);
        assert!(after.contains("OverrideInterpolationCount = 5\n") && after.contains("FramerateTargetDMFG = 60.000000\n"));
        let after = merge_ini(SAVED_BY_THE_MENU, &ours);
        assert_eq!(value(&after, "DLSSG", "OverrideInterpolationCount"), ["auto"]);
        assert_eq!(value(&after, "DLSSG", "InterpolationCount"), ["5"]);
        assert_eq!(value(&after, "XeFG", "OverrideInterpolationCount"), ["5"]);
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
        let whole = render_ini(3, ".\\dlss", Route::NvidiaNative);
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
    fn find_sources_requires_all_three_runtimes() {
        let fx = Fixture::new();
        fs::remove_file(fx.sources.xess_dir.join("libxell.dll")).unwrap();
        assert_eq!(find_sources(&fx.root, &fx.root, Route::NvidiaNative), None);
    }

    #[test]
    fn cross_vendor_route_needs_and_installs_streamline_and_uses_upscaler_input() {
        let fx = Fixture::new();
        assert_eq!(route_for_vendor(Some(0x10de)), Some(Route::NvidiaNative));
        assert_eq!(route_for_vendor(Some(0x1002)), Some(Route::CrossVendor));
        assert_eq!(route_for_vendor(Some(0x8086)), Some(Route::CrossVendor));
        assert_eq!(route_for_vendor(None), None);
        assert_eq!(route_for_vendor(Some(0x1234)), None);
        assert_eq!(find_sources(&fx.root, &fx.root, Route::CrossVendor), None, "no partial Streamline installs");

        let streamline = fx.root.join("streamline");
        fs::create_dir_all(&streamline).unwrap();
        for name in STREAMLINE_FILES {
            fs::write(streamline.join(name), name.as_bytes()).unwrap();
        }
        let sources = find_sources(&fx.root, &fx.root, Route::CrossVendor).unwrap();
        assert_eq!(sources.streamline_dir.as_deref(), Some(streamline.as_path()));
        assert_eq!(sources.route, Route::CrossVendor);
        let ini = render_ini(4, "..\\dlss", Route::CrossVendor);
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
}
