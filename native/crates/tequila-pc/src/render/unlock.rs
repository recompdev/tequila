//! What a player has to make NVIDIA's libraries do more on a card than they offer for it, as Tequila loads it (`crates/larp-gpu/src/streamline.rs`,
//! GPL-3.0-or-later). None of it comes with this program.
//!
//! - `LARP_MFG_UNLOCKER`, the path of a library (the launcher's option): loaded before anything of NVIDIA's. DLSS then makes up to three pictures to a
//!   frame whatever it says of the card, unless `LARP_MFG_STREAMLINE_MOST=1`. So it does with the package below, where that makes the pictures.
//! - `LARP_XEMFG=1`: that library makes its pictures with Intel's XeSS ("XeMFG standalone"), which it does on cards of any maker.
//! - `LARP_DLSS_INT8`, `LARP_DLSS_INT8_DIR`, `LARP_DLSS_INT8_FG`: the package with models in whole numbers for an RTX 20 or 30.
//!   `LARP_DLSS_INT8_FG_ENGINE=xess`: it makes the pictures between two with Intel's model, not with DLSS's.
//! - Either may be here by the player's own hand too: the package as it comes is a `version.dll` for the folder of the game's program, and an unlocker
//!   goes into `mods` or by such a name as well. Two that make pictures do not bear each other in one process, so what is here already goes before what
//!   the launcher names ([`Theirs`]). `LARP_FG_THEIRS=0`: nobody looks.
//!
//! Tequila also passes over a check in the loaded `nvngx_dlssg.dll` on an RTX 40 by itself (`framewarp/mfg.rs`), after which Streamline still offers
//! such a card one picture to a frame. Tried here on an RTX 4080, the library then makes the same picture, the one half way, three times: that is left out.
use std::ffi::CStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::*};

use super::generate::{MOST, MOST_BY_DLSS};

/// The player's own library is there.
static UNLOCKER: AtomicBool = AtomicBool::new(false);
/// The package with models in whole numbers is there, and makes pictures too.
static INT8_MAKES: AtomicBool = AtomicBool::new(false);

pub(super) fn loaded() -> bool {
    UNLOCKER.load(Relaxed)
}

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

/// The library `LARP_MFG_UNLOCKER` names. (A switch's word is none: there is nothing of ours to switch.)
fn unlocker(value: Option<String>) -> Option<PathBuf> {
    value.filter(|v| !["auto", "0", "1", "false", "true", "off", "on"].contains(&v.to_ascii_lowercase().as_str())).map(PathBuf::from)
}

/// Whether the library is wanted on a card that is not NVIDIA's too.
pub(super) fn xemfg_wanted() -> bool {
    !optiscaler_xefg_active() && var("LARP_XEMFG").as_deref() == Some("1")
}

/// Whether the player's library makes the pictures, with Intel's XeSS ("XeMFG standalone"). Asked several times a frame.
pub(super) fn xemfg_makes() -> bool {
    static WANTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    loaded() && !INT8_MAKES.load(Relaxed) && *WANTED.get_or_init(xemfg_wanted)
}

/// Whether OptiScaler v10 + `dlssg-to-xefg` Multi-Frame Generation is active for this launch.
/// While true, MFG-Unlocker is strictly suppressed so the two frame-gen layers never conflict.
pub(crate) fn optiscaler_xefg_active() -> bool {
    var("LARP_OPTISCALER_XEFG").as_deref() == Some("1")
}

/// How many times the engine's frames the launcher has set OptiScaler to, by what `LARP_OPTISCALER_XEFG_MULT` says. Not what it shows.
pub(super) fn optiscaler_set_to() -> Option<u32> {
    times_of(var("LARP_OPTISCALER_XEFG_MULT").as_deref())
}

/// With what OptiScaler makes its pictures, as the launcher has set it up (`LARP_OPTISCALER_FG`: `xess`, `dlss` or `fsr`). Without a word it is Intel's.
pub(super) fn optiscaler_makes_with() -> &'static str {
    makes_with(var("LARP_OPTISCALER_FG").as_deref())
}

fn makes_with(said: Option<&str>) -> &'static str {
    match said {
        Some(v) if v.eq_ignore_ascii_case("dlss") => "NVIDIA DLSS",
        Some(v) if v.eq_ignore_ascii_case("fsr") => "AMD FSR",
        _ => "Intel XeSS",
    }
}

fn times_of(value: Option<&str>) -> Option<u32> {
    value?.trim().parse().ok().filter(|n| (2..=6).contains(n))
}

fn optiscaler_allows_unlocker(optiscaler_xefg: bool) -> bool {
    !optiscaler_xefg
}

/// The two modes of the package (DLSS's and Ray Reconstruction's) for one of the option's.
fn int8_modes(value: &str) -> Option<[&'static str; 2]> {
    Some(match value.to_ascii_lowercase().as_str() {
        "auto-precision" | "auto-int8" => ["Auto-INT8", "Mixed"],
        "auto-performance" | "auto-perf" => ["Auto-PERF", "Performance"],
        "m-int8" | "preset-m-precision" => ["M-INT8", "Mixed"],
        "m-perf" | "preset-m-performance" => ["M-PERF", "Performance"],
        "l-int8" | "preset-l-precision" => ["L-INT8", "Mixed"],
        "l-perf" | "preset-l-performance" => ["L-PERF", "Performance"],
        _ => return None,
    })
}

/// Whether the package is asked for: it brings an RTX 20 or 30 what model M needs.
pub(super) fn int8_wanted() -> bool {
    var("LARP_DLSS_INT8").is_some_and(|v| int8_modes(&v).is_some())
}

/// Whether the package makes the pictures between two as well. It and an unlocker do not bear each other, so it does where both are asked for, and
/// where its engine of Intel's is; `LARP_DLSS_INT8_FG` says otherwise. When OptiScaler + `dlssg-to-xefg` is active, frame generation stays off in
/// `dlssg_sm86.dll` so the two frame-gen hooks never collide.
fn int8_makes() -> bool {
    if optiscaler_xefg_active() {
        return false;
    }
    makes(var("LARP_DLSS_INT8_FG").as_deref(), unlocker(var("LARP_MFG_UNLOCKER")).is_some() || int8_xess(var("LARP_DLSS_INT8_FG_ENGINE").as_deref()))
}

fn makes(said: Option<&str>, otherwise: bool) -> bool {
    match said {
        Some("1") => true,
        Some("0") => false,
        _ => otherwise,
    }
}

/// Whether the package is to make them with Intel's model on the Tensor Cores (up to three to a frame). Anything else is its DLSS.
fn int8_xess(engine: Option<&str>) -> bool {
    engine.is_some_and(|v| v.eq_ignore_ascii_case("xess"))
}

/// The package reads this when it is loaded. It takes DLSS where no engine is named. (With more than three to a frame Intel's makes none.)
fn int8_ini([dlss, rays]: [&str; 2], makes: bool, xess: bool) -> String {
    let engine = if makes && xess { "[FrameGeneration]\nEngine=XeSS\nMaxGeneratedFrames=3\n\n" } else { "" };
    format!(
        "; Written by TEQUILA from LARP_DLSS_INT8\n[General]\nEnabled={}\n\n{engine}[SuperResolution]\nMode={dlss}\n\n[RayReconstruction]\nMode={rays}\n\n\
         [Logging]\nLevel=2\nDirectory=dlssg_sm86\\logs\n",
        u8::from(makes)
    )
}

/// Loads a library the player names, for good.
fn load(path: &Path) -> Result<PathBuf, String> {
    use std::os::windows::ffi::OsStrExt;
    let path = std::path::absolute(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: a whole path with an end, of a library the player asked for by name.
    let library = unsafe { windows_sys::Win32::System::LibraryLoader::LoadLibraryW(name.as_ptr()) };
    if library.is_null() { Err(format!("{}: {}", path.display(), std::io::Error::last_os_error())) } else { Ok(path) }
}

fn load_int8(modes: [&str; 2]) -> Result<PathBuf, String> {
    let beside = || crate::mods::beside("dlss-int8").ok_or("the program's folder is not known".to_owned());
    let folder = var("LARP_DLSS_INT8_DIR").map_or_else(beside, |f| Ok(f.into()))?;
    let library = folder.join("dlssg_sm86.dll");
    if let Some(missing) = [library.clone(), folder.join(r"dlssg_sm86\backend\sm86_backend.dll")].iter().find(|f| !f.is_file()) {
        return Err(format!("there is no {} (LARP_DLSS_INT8_DIR names the package's folder)", missing.display()));
    }
    // Without its kernels that engine refuses every picture.
    let kernels = folder.join(r"dlssg_sm86\xefg\xefg_kernels.dll");
    let fg_on = int8_makes();
    let asked = fg_on && int8_xess(var("LARP_DLSS_INT8_FG_ENGINE").as_deref());
    let xess = asked && kernels.is_file();
    if asked {
        tracing::info!("DLSS INT8: frame generation by {}", if xess { "XeSS" } else { "DLSS: install the package again for its XeSS engine" });
    }
    let ini = folder.join("dlssg_sm86.ini");
    std::fs::write(&ini, int8_ini(modes, fg_on, xess)).map_err(|e| format!("{}: {e}", ini.display()))?;
    load(&library)
}

/// What makes pictures and is here without us.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Theirs {
    unlocker: bool,
    /// The package; whether its settings have it make the pictures between two.
    package: Option<bool>,
}

/// A function of the package's library, and one of the unlocker's, whatever name either goes by.
const PACKAGE_HAS: &CStr = c"DlssgProxy_Name";
const UNLOCKER_HAS: &CStr = c"MfgUnlockCoreLoaded";
/// The names the package comes with, and an unlocker is given: Windows takes such a file beside the program in the place of its own.
const PROXIES: [&str; 6] = ["version.dll", "winmm.dll", "dinput8.dll", "dbghelp.dll", "dxgi.dll", "d3d12.dll"];

impl Theirs {
    /// Whether the launcher's unlocker and package may still be loaded. No second copy of either, and one that makes the pictures.
    fn leave(self, makes: bool) -> [bool; 2] {
        [!self.unlocker && self.package != Some(true), self.package.is_none() && !(self.unlocker && makes)]
    }

    fn is(&mut self, library: &Path, unlocker: bool, package: bool) {
        self.unlocker |= unlocker;
        if package {
            let ini = std::fs::read(library.with_file_name("dlssg_sm86.ini")).unwrap_or_default();
            self.package = Some(package_makes(&String::from_utf8_lossy(&ini)) || self.package == Some(true));
        }
        if unlocker || package {
            tracing::info!("{}: here already, by the player's own hand ({})", if package { "DLSS INT8" } else { "MFG Unlocker" }, library.display());
        }
    }

    /// Those that are loaded, and those Windows would load from `program`, the folder of this program, as soon as somebody asks for one of its own by
    /// that name. That may be the driver, behind us: so they are loaded here.
    fn look(program: Option<&Path>, allow_unlocker: bool) -> Theirs {
        let mut theirs = Theirs::default();
        let loaded = modules();
        for (library, has) in &loaded {
            theirs.is(library, allow_unlocker && has[0], has[1]);
        }
        for file in program.into_iter().flat_map(|folder| PROXIES.map(|name| folder.join(name))) {
            let known = |(library, _): &(PathBuf, [bool; 2])| library.as_os_str().eq_ignore_ascii_case(file.as_os_str());
            if !file.is_file() || loaded.iter().any(known) {
                continue;
            }
            let Ok(bytes) = std::fs::read(&file) else { continue };
            let [unlocker, package] = [UNLOCKER_HAS, PACKAGE_HAS].map(|name| names(&bytes, name));
            if unlocker && !allow_unlocker {
                tracing::info!("MFG Unlocker ({}): not loaded because OptiScaler + dlssg-to-xefg MFG is active", file.display());
            }
            if (allow_unlocker && unlocker) || package {
                match load(&file) {
                    Ok(_) => theirs.is(&file, allow_unlocker && unlocker, package),
                    Err(why) => tracing::warn!("the player's own frame generation: not loaded: {why}"),
                }
            }
        }
        theirs
    }
}

/// Whether a library's file names this function.
fn names(file: &[u8], function: &CStr) -> bool {
    let name = function.to_bytes_with_nul();
    file.windows(name.len()).any(|at| at == name)
}

/// Whether the package's settings have it make pictures: `Enabled` under `[General]`, and so it does without a word of that.
fn package_makes(ini: &str) -> bool {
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

/// The libraries of this process that have a function of the unlocker's or the package's, and which.
fn modules() -> Vec<(PathBuf, [bool; 2])> {
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::LibraryLoader::{GetModuleFileNameW, GetProcAddress};
    use windows::Win32::System::ProcessStatus::K32EnumProcessModules;
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut all = vec![HMODULE::default(); 2048];
    let mut bytes = 0;
    // SAFETY: room for so many bytes.
    if !unsafe { K32EnumProcessModules(GetCurrentProcess(), all.as_mut_ptr(), size_of_val(&all[..]) as u32, &mut bytes) }.as_bool() {
        return Vec::new();
    }
    all.truncate(bytes as usize / size_of::<HMODULE>());
    let one = |module: HMODULE| {
        // SAFETY: a library of this process, and a name with its end. (One that went since has neither.)
        let has = [UNLOCKER_HAS, PACKAGE_HAS].map(|name| unsafe { GetProcAddress(module, windows::core::PCSTR(name.as_ptr().cast())) }.is_some());
        let mut path = [0u16; 1024];
        // SAFETY: as above, with room for its path.
        let len = if has.contains(&true) { unsafe { GetModuleFileNameW(Some(module), &mut path) as usize } } else { 0 };
        (len > 0).then(|| (PathBuf::from(String::from_utf16_lossy(&path[..len])), has))
    };
    all.into_iter().filter_map(one).collect()
}

/// The folder beside the program where the unlocker (since 1.8) has its settings and its log, and those settings: of its overlay, with what they say of
/// an RTX 20 or 30, and of how many pictures it makes.
const FOLDER: &str = "MFG-Unlocker";
const UI: &str = "RTX40MFG-UI.ini";
const CONTROL: &str = "RTXMFG-Universal.json";

/// What `Rtx30FlipMetering` says in an `RTX40MFG-UI.ini`: the first one in the first `[Compatibility]`, as Windows reads it.
fn metering(ini: &str) -> Option<&str> {
    let of_section = ini.lines().map(str::trim).skip_while(|line| !line.eq_ignore_ascii_case("[Compatibility]")).skip(1).take_while(|line| !line.starts_with('['));
    of_section.filter_map(|line| line.split_once('=')).find(|(key, _)| key.trim().eq_ignore_ascii_case("Rtx30FlipMetering")).map(|(_, value)| value.trim())
}

fn json_u32(json: &str, key: &str) -> Option<u32> {
    let quoted = format!("\"{key}\"");
    let after = json[json.find(&quoted)? + quoted.len()..].trim_start().strip_prefix(':')?.trim_start();
    let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// How many times the frames the unlocker makes whatever the game asks for, by its `RTXMFG-Universal.json`. `None`: it follows the game.
fn held_at(json: &str) -> Option<u32> {
    let after = |key: &str| Some(json[json.find(key)? + key.len()..].trim_start().strip_prefix(':')?.trim_start());
    // (Without a word of following there was no such choice yet when the file was written.)
    if after("\"followGame\"").is_some_and(|v| v.starts_with("true") || v.starts_with('1')) {
        return None;
    }
    json_u32(json, "multiplier")
}

/// Diagnostic status for XeMFG standalone: whether `xemfgStandalone=1` is set in `RTXMFG-Universal.json` and where
/// Intel's `libxess_fg.dll` + `libxell.dll` pair sits. Returns `(ready, message)`.
fn xemfg_status(program: &Path, unlocker: &Path) -> (bool, String) {
    let pair = |dir: &Path| dir.join("libxess_fg.dll").is_file() && dir.join("libxell.dll").is_file();
    let pair_dir = [unlocker.with_file_name("RTXMFG-XeSS"), unlocker.parent().unwrap_or(program).to_owned(), program.to_owned()]
        .into_iter()
        .find(|dir| pair(dir));
    let configs = [program.to_owned(), program.join(FOLDER)];
    let config = configs
        .iter()
        .find_map(|dir| std::fs::read(dir.join(CONTROL)).ok().map(|b| (dir.join(CONTROL), String::from_utf8_lossy(&b).into_owned())));
    let switched_on = config.as_ref().is_some_and(|(_, text)| json_u32(text, "xemfgStandalone") == Some(1));
    let has_multiplier = config.as_ref().is_some_and(|(_, text)| json_u32(text, "multiplier").is_some());
    match (switched_on && has_multiplier, pair_dir) {
        (true, Some(dir)) => (true, format!("XeMFG standalone is on (xemfgStandalone=1); Intel XeSS FG pair in {}", dir.display())),
        (false, _) => (
            false,
            format!(
                "XeMFG standalone requested (LARP_XEMFG=1), but {CONTROL} in {} has no xemfgStandalone=1 with multiplier",
                program.join(FOLDER).display()
            ),
        ),
        (true, None) => (
            false,
            format!(
                "XeMFG standalone is on, but libxess_fg.dll and libxell.dll were not found together in {}",
                unlocker.with_file_name("RTXMFG-XeSS").display()
            ),
        ),
    }
}

/// What decides on an RTX 20 or 30 whether there is more than 2x, for the log: `program` is the folder of the program. What lies beside the program goes
/// before what is in the unlocker's folder, for it takes that over at its start.
fn settings_in(program: &Path) -> String {
    let places = [program.to_owned(), program.join(FOLDER)];
    let read = |name: &str| places.iter().filter_map(|folder| std::fs::read(folder.join(name)).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).collect::<Vec<_>>();
    let inis = read(UI);
    let metering = match inis.iter().find_map(|ini| metering(ini)) {
        None => "Rtx30FlipMetering is not set: an RTX 20 or 30 uses the driver's flip metering and may stay at 2x".to_owned(),
        Some(v) if ["0", "false", "off"].iter().any(|off| v.eq_ignore_ascii_case(off)) => format!("Rtx30FlipMetering={v}: an RTX 20 or 30 does without the driver's flip metering"),
        Some(v) => format!("Rtx30FlipMetering={v}: an RTX 20 or 30 uses the driver's flip metering and may stay at 2x"),
    };
    match read(CONTROL).first().and_then(|json| held_at(json)) {
        Some(times) => format!("{metering}; its own menu holds {times}x, whatever is chosen here ({CONTROL}, followGame)"),
        None => metering,
    }
}

/// What the unlocker's log says of an RTX 20 or 30 that gets fewer pictures than asked for: its last few such lines.
fn reasons(log: &str) -> Vec<&str> {
    const SAY: [&str; 6] = ["Ampere flip metering path", "reused one output", "Ampere FG Create", "Ampere MFG", "held at 2X", "without a clean one"];
    const LINES: usize = 12;
    let found: Vec<&str> = log.lines().map(str::trim).filter(|line| SAY.iter().any(|part| line.contains(part))).collect();
    found[found.len().saturating_sub(LINES)..].to_vec()
}

/// The unlocker's newest log in `program`'s folder. (Not all of a long one: what matters is said when the pictures begin.)
fn newest_log(program: &Path) -> Option<String> {
    use std::io::Read;
    const MOST_READ: u64 = 4 << 20;
    let logs = std::fs::read_dir(program.join(FOLDER)).ok()?.flatten().filter(|file| {
        let name = file.file_name().to_string_lossy().to_ascii_lowercase();
        name.starts_with("rtxmfg-") && name.ends_with(".log")
    });
    let newest = logs.max_by_key(|file| file.metadata().and_then(|m| m.modified()).ok())?;
    let mut bytes = Vec::new();
    std::fs::File::open(newest.path()).ok()?.take(MOST_READ).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Streamline has shown fewer pictures than asked for all the while: the log hears what the unlocker says to it, which is in no player's report otherwise.
/// By a thread of its own, for files are read.
pub(super) fn held_back(times: u32) {
    if !loaded() {
        return;
    }
    let tell = move || {
        let Some(program) = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_owned())) else { return };
        tracing::warn!(
            "MFG Unlocker: fewer pictures than the {times}x asked for. {}. On an RTX 20 or 30 choose 3x or 4x and start the game again from the launcher: this is read once, at the start",
            settings_in(&program)
        );
        for line in newest_log(&program).iter().flat_map(|log| reasons(log)) {
            tracing::warn!("MFG Unlocker's log: {line}");
        }
    };
    let _ = std::thread::Builder::new().name("pc-unlocker-log".into()).spawn(tell);
}

/// Loads what the player asks for. To be called before there is a device on a card of NVIDIA's, once.
pub(super) fn before_the_device() {
    let int8 = var("LARP_DLSS_INT8").filter(|v| !v.eq_ignore_ascii_case("off"));
    let modes = int8.as_deref().and_then(int8_modes);
    if let (Some(value), None) = (&int8, modes) {
        tracing::warn!("DLSS INT8: LARP_DLSS_INT8 has no mode {value:?}");
    }
    let optiscaler_xefg = optiscaler_xefg_active();
    if optiscaler_xefg {
        let mult = var("LARP_OPTISCALER_XEFG_MULT").unwrap_or_else(|| "auto".into());
        tracing::info!("OptiScaler is active ({mult}x with {}); MFG-Unlocker is suppressed for this launch", optiscaler_makes_with());
    }
    let program = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_owned()));
    let allow_unlocker = optiscaler_allows_unlocker(optiscaler_xefg);
    let theirs = if var("LARP_FG_THEIRS").as_deref() == Some("0") { Theirs::default() } else { Theirs::look(program.as_deref(), allow_unlocker) };
    let [free, room] = theirs.leave(int8_makes());
    if allow_unlocker && theirs.unlocker && theirs.package == Some(true) {
        tracing::warn!("MFG Unlocker and DLSS INT8 are both here by the player's own hand: they do not bear each other. Remove one of them");
    }
    UNLOCKER.store(allow_unlocker && theirs.unlocker, Relaxed);
    INT8_MAKES.store(theirs.package == Some(true), Relaxed);
    let named = unlocker(var("LARP_MFG_UNLOCKER")).filter(|_| {
        if !allow_unlocker {
            tracing::info!("MFG Unlocker: suppressed because OptiScaler + dlssg-to-xefg MFG is active");
        }
        allow_unlocker
    });
    let kept_out = [named.is_some() && !free, modes.is_some() && !room];
    if kept_out.contains(&true) {
        tracing::info!("the launcher's {} not loaded beside it (LARP_FG_THEIRS=0: all the same)", match kept_out {
            [true, true] => "MFG Unlocker and DLSS INT8 are",
            [true, _] => "MFG Unlocker is",
            _ => "DLSS INT8 is",
        });
    }
    if let Some(path) = named.filter(|_| free) {
        // (Where the player's own package is there and makes none, the launcher's is not loaded and keeps nobody out.)
        if modes.is_some() && room && int8_makes() {
            tracing::info!("MFG Unlocker: not loaded: the DLSS INT8 package makes the pictures (LARP_DLSS_INT8_FG)");
        } else {
            match load(&path) {
                Ok(path) => {
                    UNLOCKER.store(true, Relaxed);
                    tracing::info!("MFG Unlocker: loaded ({})", path.display());
                    if let Some(program) = &program {
                        if xemfg_wanted() {
                            let (ok, message) = xemfg_status(program, &path);
                            if ok {
                                tracing::info!("MFG Unlocker: {message}");
                            } else {
                                tracing::warn!("MFG Unlocker: {message}");
                            }
                        } else {
                            tracing::info!("MFG Unlocker: {}", settings_in(program));
                        }
                    }
                }
                Err(why) => tracing::warn!("MFG Unlocker: not loaded: {why}"),
            }
        }
    }
    if let Some(modes) = modes.filter(|_| room) {
        match load_int8(modes) {
            Ok(path) => {
                INT8_MAKES.store(int8_makes(), Relaxed);
                tracing::info!("DLSS INT8: loaded ({}), {modes:?}, frame generation {}", path.display(), if int8_makes() { "too" } else { "not" });
            }
            Err(why) => tracing::warn!("DLSS INT8: not loaded: {why}"),
        }
    }
}

/// How many pictures there are to a frame at the most, where the library says `most`. The player's library and the package both make as many as we ask
/// for: an RTX 30 by itself says one, and NVIDIA's libraries are asked again only once a picture was shown. (`LARP_MFG_STREAMLINE_MOST=1`: no more than
/// the card is offered.)
pub(super) fn most(most: u32) -> u32 {
    most_with(UNLOCKER.load(Relaxed) || INT8_MAKES.load(Relaxed), var("LARP_MFG_STREAMLINE_MOST").as_deref(), most)
}

fn most_with(helped: bool, said: Option<&str>, most: u32) -> u32 {
    if helped && said != Some("1") { MOST } else { most }
}

/// The most pictures to a frame there may ever be of DLSS's: the player's library and the package have 4x, and DLSS by itself has 6x. What the card
/// makes is asked for elsewhere.
pub(super) fn cap() -> u32 {
    cap_with(UNLOCKER.load(Relaxed) || INT8_MAKES.load(Relaxed))
}

fn cap_with(helped: bool) -> u32 {
    if helped { MOST } else { MOST_BY_DLSS }
}

/// Whether pictures beyond what the card is offered, or all of them, are somebody else's work: `each` to a frame.
pub(super) fn at_work(each: u32, offered: u32) -> bool {
    INT8_MAKES.load(Relaxed) || UNLOCKER.load(Relaxed) && each > offered
}

/// Whether the INT8 proxy makes them all.
pub(super) fn proxy() -> bool {
    INT8_MAKES.load(Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Alone in its process, with `LARP_STREAMLINE_DIR` for the folder with NVIDIA's file, and any of the options above.
    #[test]
    fn what_optiscaler_is_set_to_is_a_number_of_its_own() {
        assert_eq!([Some("2"), Some(" 5 "), Some("6")].map(times_of), [Some(2), Some(5), Some(6)]);
        assert_eq!([None, Some(""), Some("auto"), Some("1"), Some("7"), Some("5x")].map(times_of), [None; 6]);
        assert_eq!([None, Some("xess"), Some("DLSS"), Some("fsr"), Some("?")].map(makes_with), ["Intel XeSS", "Intel XeSS", "NVIDIA DLSS", "AMD FSR", "Intel XeSS"]);
    }

    #[test]
    fn a_players_library_has_4x_and_the_card_by_itself_what_it_says() {
        assert_eq!([cap_with(true), cap_with(false)], [3, 5]);
        // An RTX 50 that says 6x, alone and with a library beside it; an RTX 30 with one; and one that is held to what the card is offered.
        assert_eq!([most_with(false, None, 5), most_with(true, None, 5), most_with(true, None, 1), most_with(true, Some("1"), 1)], [5, 3, 3, 1]);
    }

    #[test]
    #[ignore = "needs a card and a driver that have it, and NVIDIA's files"]
    fn as_many_pictures_as_are_offered_come_at_even_steps() {
        use super::super::{dlss, nvidia_files, testgpu::Gpu};
        before_the_device();
        let gpu = Gpu::get().expect("a card");
        println!("{:?}", dlss::prepare(&gpu.device, &nvidia_files::folders()));
        let offers = super::super::generate::offers();
        println!("unlocker {UNLOCKER:?}, package {INT8_MAKES:?}; {offers:?}");
        bars(&gpu, offers.0.expect("frame generation") as usize);
    }

    /// A white bar goes eighty points to the right each frame: where it is in the pictures between two.
    fn bars(gpu: &super::super::testgpu::Gpu, each: usize) {
        use super::super::dlssg::{Feature, For, Work};
        use super::super::fsrfg::tests::{fill, half, middle_row};
        use super::super::generate::{Copies, Inputs, Lie, tests::*, turn};
        use windows::Win32::Graphics::Dxgi::Common::*;
        let (size, format) = ([1280, 720], DXGI_FORMAT_R8G8B8A8_UNORM);
        let of = |format| super::super::passes::texture(&gpu.device, size, format).unwrap();
        let copies = std::sync::Arc::new(Copies::for_tests(of(DXGI_FORMAT_R32_FLOAT), of(DXGI_FORMAT_R16G16_FLOAT)));
        let mut feature = Err(String::new());
        gpu.run(|l| feature = Feature::new(l, For { size, format, render: size }));
        let feature = feature.expect("a feature");
        let (picture, into) = (of(format), (0..each).map(|_| of(format)).collect::<Vec<_>>());
        for n in 0..6u32 {
            let x = 200 + 80 * n;
            let inside = move |px: u32| (x..x + 80).contains(&px);
            fill(gpu, &picture, format, |px, _| if inside(px) { 0xffff_ffff } else { 0xff00_0000 });
            fill(gpu, &copies.vectors, DXGI_FORMAT_R16G16_FLOAT, |px, _| if inside(px) { half(-80.0) } else { 0 });
            fill(gpu, &copies.depth, DXGI_FORMAT_R32_FLOAT, |px, _| if inside(px) { 0.5f32.to_bits() } else { 0.1f32.to_bits() });
            let (inputs, view) = (Inputs { copies: copies.clone(), said: SAID_LARGE, moves: true, view: None, consumed: Default::default() }, view_at(0.0));
            let work = Work { picture: &picture, into: &into, inputs: &inputs, view: &view, earlier: &view, reset: n == 0, bright: false, field: None };
            let (reads, writes) = ([&picture, &copies.depth, &copies.vectors], into.iter().collect::<Vec<_>>());
            let mut done = Err(String::new());
            // SAFETY: an open list; all live until it has run.
            gpu.run(|l| unsafe {
                turn(l, &reads, Lie::Home, Lie::Read);
                turn(l, &writes, Lie::Home, Lie::Written);
                done = feature.record(l, &work);
                turn(l, &writes, Lie::Written, Lie::Home);
                turn(l, &reads, Lie::Read, Lie::Home);
            });
            done.expect("pictures");
            let at: Vec<Option<usize>> = into.iter().map(|t| { let row = middle_row(gpu, t, format); (0..1280).find(|&px| row[4 * px] > 128) }).collect();
            println!("{n}: the bar is at {x}; in the pictures before that at {at:?}");
            for (i, at) in at.iter().enumerate().filter(|_| n > 1) {
                let meant = (x - 80) as usize + 80 * (i + 1) / (each + 1);
                assert!(at.expect("a bar").abs_diff(meant) <= 6, "picture {i}: {at:?} for {meant}");
            }
        }
    }

    #[test]
    fn the_options_say_what_they_say_in_tequila() {
        assert!([None, Some("auto"), Some("0"), Some("On")].into_iter().all(|v| unlocker(v.map(str::to_owned)).is_none()));
        assert_eq!(unlocker(Some(r"C:\t\mfg\MFGUnlocker.dll".into())), Some(r"C:\t\mfg\MFGUnlocker.dll".into()));
        assert_eq!((int8_modes("Auto-Precision"), int8_modes("preset-l-performance")), (Some(["Auto-INT8", "Mixed"]), Some(["L-PERF", "Performance"])));
        assert_eq!((int8_modes("off"), int8_modes("yes")), (None, None));
        // The whole file, as it was before there was an engine to choose.
        assert_eq!(
            int8_ini(["M-INT8", "Mixed"], true, false),
            "; Written by TEQUILA from LARP_DLSS_INT8\n[General]\nEnabled=1\n\n[SuperResolution]\nMode=M-INT8\n\n[RayReconstruction]\nMode=Mixed\n\n\
             [Logging]\nLevel=2\nDirectory=dlssg_sm86\\logs\n"
        );
    }

    #[test]
    fn a_package_the_player_put_beside_the_program_keeps_the_unlocker_out() {
        let of = |unlocker, package, makes| Theirs { unlocker, package }.leave(makes);
        // Nothing of theirs: all as the launcher says.
        assert_eq!([of(false, None, false), of(false, None, true)], [[true; 2]; 2]);
        // An sm86 `version.dll` in the folder `native`: before, the launcher's unlocker came on top, and the game did not start.
        assert_eq!([of(false, Some(true), false), of(false, Some(true), true)], [[false; 2]; 2]);
        // It makes no pictures: the unlocker may, but there is no second copy of the package.
        assert_eq!(of(false, Some(false), true), [true, false]);
        // An unlocker from `mods`: no second one, and of the package only what makes no pictures.
        assert_eq!([of(true, None, true), of(true, None, false)], [[false, false], [false, true]]);
        assert_eq!(of(true, Some(true), true), [false; 2]);
    }

    #[test]
    fn what_the_players_package_does_is_what_its_settings_say() {
        assert!(package_makes("") && package_makes("\u{feff}[General]\r\nEnabled=1\r\n") && package_makes("[Other]\nEnabled=0\n"));
        assert!(!package_makes("; x\n[general]\n enabled = 0 ; off\n") && !package_makes(&int8_ini(["M-INT8", "Mixed"], false, false)));
        assert!(names(b"MZ..DlssgProxy_Name\0..", PACKAGE_HAS) && !names(b"DlssgProxy_NameX\0", PACKAGE_HAS) && !names(b"", UNLOCKER_HAS));
    }

    #[test]
    fn a_proxy_of_another_mod_is_not_taken_for_one() {
        let folder = std::env::temp_dir().join(format!("tequila-theirs-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("version.dll"), b"MZ another mod").unwrap();
        // (One that is of the package but is broken: Windows does not load it either.)
        std::fs::write(folder.join("winmm.dll"), b"MZ DlssgProxy_Name\0").unwrap();
        assert_eq!(Theirs::look(Some(&folder), true), Theirs::default());
        assert_eq!(Theirs::look(None, true), Theirs::default());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// Alone in its process. `TEQUILA_THEIRS`: a folder with the package as it comes, or an unlocker by one of [`PROXIES`]; `TEQUILA_THEIRS_IS`: which.
    #[test]
    #[ignore = "needs the player's files"]
    fn the_real_files_are_known_before_and_after_they_are_loaded() {
        let folder = PathBuf::from(std::env::var_os("TEQUILA_THEIRS").expect("a folder"));
        let package = std::env::var("TEQUILA_THEIRS_IS").as_deref() != Ok("unlocker");
        assert_eq!(Theirs::look(None, true), Theirs::default());
        let expected = Theirs { unlocker: !package, package: package.then_some(true) };
        assert_eq!(Theirs::look(Some(&folder), true), expected);
        assert_eq!(Theirs::look(None, true), expected, "as one the mods loader brought");
        assert_eq!(Theirs::look(Some(&folder), true), expected);
    }

    #[test]
    fn the_log_hears_what_holds_an_rtx_3060_at_2x() {
        assert_eq!(metering("[Overlay]\r\nX=1\r\n[compatibility]\r\n; a note\r\nrtx30flipmetering = 1\r\nRtx30FlipMetering=0\r\n"), Some("1"));
        assert_eq!(metering("[Compatibility]\n[Overlay]\nRtx30FlipMetering=0\n[Compatibility]\nRtx30FlipMetering=0\n"), None);
        assert_eq!(held_at(r#"{"followGame":true,"mode":"follow","multiplier":2}"#), None);
        assert_eq!(held_at(r#"{ "followGame" : false, "multiplier" : 2 }"#), Some(2));
        assert_eq!((held_at(r#"{"multiplier":4}"#), held_at(""), held_at("{}")), (Some(4), None, None));

        let program = std::env::temp_dir().join(format!("tequila-unlocker-{}", std::process::id()));
        let own = program.join(FOLDER);
        std::fs::create_dir_all(&own).unwrap();
        assert!(settings_in(&program).contains("is not set") && newest_log(&program).is_none());
        std::fs::write(own.join(UI), "[Compatibility]\r\nRtx30FlipMetering=0\r\n").unwrap();
        assert!(settings_in(&program).contains("=0: an RTX 20 or 30 does without"));
        // What lies beside the program goes before it.
        std::fs::write(program.join(UI), "[Compatibility]\r\nRtx30FlipMetering=1\r\n").unwrap();
        std::fs::write(own.join(CONTROL), r#"{"followGame":false,"multiplier":2}"#).unwrap();
        let said = settings_in(&program);
        assert!(said.contains("=1: an RTX 20 or 30 uses") && said.contains("holds 2x"), "{said}");

        let log = "\u{feff}[11:04:12.1] Ampere flip metering path: on ([Compatibility] Rtx30FlipMetering set to 1)\r\n[11:04:13.0] Display adapter: x\r\n\
                   [11:04:13.1] Ampere wrapper reused one output for generated frames 1..2; this feature stays at 2x until it is recreated\r\n";
        std::fs::write(own.join("RTXMFG-tequila-1.log"), log).unwrap();
        std::fs::write(own.join("other.log"), "reused one output").unwrap();
        let read = newest_log(&program).unwrap();
        let said = reasons(&read);
        assert!(said.len() == 2 && said[0].contains("metering path: on") && said[1].contains("stays at 2x"), "{said:?}");
        assert_eq!(reasons(&log.repeat(20)).len(), 12);
        std::fs::remove_dir_all(&program).unwrap();
    }

    #[test]
    fn an_rtx_3060_makes_4x_with_the_unlocker_or_the_package() {
        // It offers one picture to a frame by itself; three are 4x.
        assert_eq!((most_with(true, None, 1), most_with(true, Some("0"), 1)), (3, 3));
        assert_eq!((most_with(false, None, 1), most_with(true, Some("1"), 1)), (1, 1));
        // An RTX 50 has them without either.
        assert_eq!((most_with(false, None, 3), most_with(true, Some("1"), 3)), (3, 3));
    }

    #[test]
    fn the_package_makes_pictures_with_intels_model_only_when_asked() {
        assert!([None, Some("dlss"), Some("DLSS"), Some("1"), Some("fsr")].into_iter().all(|v| !int8_xess(v)));
        assert!(int8_xess(Some("xess")) && int8_xess(Some("XeSS")));
        let ini = int8_ini(["M-INT8", "Mixed"], true, true);
        assert!(ini.contains("[General]\nEnabled=1\n\n[FrameGeneration]\nEngine=XeSS\nMaxGeneratedFrames=3\n\n[SuperResolution]\n"), "{ini}");
        assert_eq!(int8_ini(["M-INT8", "Mixed"], false, true), int8_ini(["M-INT8", "Mixed"], false, false));
        for otherwise in [false, true] {
            assert_eq!((makes(None, otherwise), makes(Some("1"), otherwise), makes(Some("0"), otherwise)), (otherwise, true, false));
        }
    }

    #[test]
    fn xemfg_status_reports_missing_pair_and_config() {
        let base = std::env::temp_dir().join(format!("tequila-xemfg-{}", std::process::id()));
        let program = base.join("native");
        let own = program.join(FOLDER);
        let unlocker = base.join("mfg").join("MFGUnlocker.dll");
        let pair = unlocker.with_file_name("RTXMFG-XeSS");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::create_dir_all(unlocker.parent().unwrap()).unwrap();
        assert!(!xemfg_status(&program, &unlocker).0);
        std::fs::write(own.join(CONTROL), r#"{"xemfgStandalone":1}"#).unwrap();
        assert!(!xemfg_status(&program, &unlocker).0, "missing multiplier");
        std::fs::write(own.join(CONTROL), r#"{"multiplier":2,"xemfgStandalone":1}"#).unwrap();
        let (ok, msg) = xemfg_status(&program, &unlocker);
        assert!(!ok && msg.contains("RTXMFG-XeSS"), "{msg}");
        std::fs::create_dir_all(&pair).unwrap();
        std::fs::write(pair.join("libxess_fg.dll"), b"fg").unwrap();
        assert!(!xemfg_status(&program, &unlocker).0, "half a pair");
        std::fs::write(pair.join("libxell.dll"), b"xell").unwrap();
        let (ok, msg) = xemfg_status(&program, &unlocker);
        assert!(ok && msg.contains("xemfgStandalone=1"), "{msg}");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn optiscaler_xefg_suppresses_mfg_unlocker() {
        assert!(optiscaler_allows_unlocker(false));
        assert!(!optiscaler_allows_unlocker(true));
    }
}
