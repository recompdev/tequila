//! Native mods: every `.dll` and `.asi` in the `mods` folder beside
//! `tequila.exe` (and in `LARP_MODS_DIR`, when set) is loaded. Graphics and
//! input proxy DLLs ([`EARLY_PROXIES`]) load before the title is mapped;
//! native mods and plugin hosts ([`ASI_HOSTS`], ViceHook) are deferred until
//! `run::run` has mapped, rewritten TLS, bound imports, and installed
//! Tequila's hooks (immediately before the title's main thread starts).
//! `LARP_NO_MODS=1` turns mod loading off.
//!
//! A mod that waits for the title image to be loaded is deferred like the
//! others and told of the mapped image once it has loaded (`title_watch`):
//! Windows reports a library's load only to callbacks registered before it.
//!
//! Ported from LarpCity's `apps/larp/src/mods.rs` (deferred loading adapted
//! from `larp-more-better`). The folder is managed with `larp-modman`
//! (`tequila-mods`, the launcher): `load-order.txt` in a mods folder sets the
//! order, the mods in `disabled\` or `.disabled\` are reported and never loaded, and
//! `all-off.txt` turns mods off.
//!
//! `LARP_ULTRAWIDE=1` (the launcher's Ultrawide toggle) starts the built-in
//! VI-Ultrawide by outcome (github.com/outcome/VI-Ultrawide, crate
//! `larp-ultrawide`), its options in `ultrawide\uw-options.ini`. Choosing 3440x1440
//! or a 16:10 preset through `LARP_RESOLUTION` starts only the resolution,
//! aspect and UI patches at the requested size.
//!
//! The `.asi` files beside a plugin host ([`ASI_HOSTS`], ViceHook) are left
//! to that host, which loads them itself once it has loaded; if it fails to
//! load, they are loaded here as without it.

use larp_modman::win_errors::error_meaning;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[cfg(windows)]
mod title_watch;

/// Plugin hosts that load the `.asi` files beside them themselves.
const ASI_HOSTS: &[&str] = &["vicehook.dll"];

/// Graphics, audio, and input proxy DLLs that must load before device
/// creation or title mapping. Everything else is deferred until image mapping
/// and Tequila's hooks finish.
const EARLY_PROXIES: &[&str] = &[
    "xinput1_1.dll",
    "xinput1_2.dll",
    "xinput1_3.dll",
    "xinput1_4.dll",
    "xinput9_1_0.dll",
    "xinputuap.dll",
    "dxgi.dll",
    "d3d9.dll",
    "d3d11.dll",
    "d3d12.dll",
    "dinput8.dll",
    "winmm.dll",
    "version.dll",
    "winhttp.dll",
    "dsound.dll",
    "mfgunlocker.dll",
    "nvngx.dll",
    "nvngx_dlss.dll",
    "nvngx_dlssd.dll",
    "nvngx_dlssg.dll",
    "native_input.dll",
    "truekeys.dll",
    "truekey.dll",
    "truekeys.asi",
    "truekey.asi",
    "native-truekeys.dll",
    "native_truekeys.dll",
];

/// What happened to one mod file during loading.
#[derive(Debug, PartialEq, Eq)]
enum ModEvent {
    /// Loaded.
    Loaded(PathBuf),
    /// `LoadLibraryW` failed with this Windows error.
    Failed(PathBuf, u32),
    /// An `.asi` beside a plugin host that loaded: the host loads it. Loaded
    /// here as well, it would run twice, or fail with error 126 when it sorts
    /// before the host DLL it imports.
    LeftToHost { asi: PathBuf, host: PathBuf },
    /// In `disabled\`: not loaded.
    Disabled(PathBuf),
    /// Mods are off: this marker file exists.
    Off(PathBuf),
    /// The counts, after all of the above; none when there were no mods.
    Summary { loaded: usize, failed: usize, disabled: usize },
}

/// One deferred entry: a standalone mod library, or a plugin host with the
/// sibling `.asi` files it owns.
#[derive(Debug, PartialEq, Eq)]
enum DeferredEntry {
    Library(PathBuf),
    Host { dll: PathBuf, asis: Vec<PathBuf> },
}

impl DeferredEntry {
    fn paths(&self) -> impl Iterator<Item = &Path> {
        let (first, plugins) = match self {
            Self::Library(path) => (path, &[][..]),
            Self::Host { dll, asis } => (dll, asis.as_slice()),
        };
        std::iter::once(first).chain(plugins).map(PathBuf::as_path)
    }
}

/// Everything discovered in the configured mods folders before loading.
#[derive(Debug, Default, PartialEq, Eq)]
struct ModPlan {
    off: Option<PathBuf>,
    early: Vec<PathBuf>,
    deferred: Vec<DeferredEntry>,
    disabled: Vec<PathBuf>,
}

/// Native mods and plugin hosts held until `run::run` finishes mapping the
/// title image, rewriting TLS, binding imports, and installing Tequila's hooks.
#[derive(Debug, Default)]
pub struct DeferredMods {
    entries: Vec<DeferredEntry>,
    disabled: Vec<PathBuf>,
    early_loaded: usize,
    early_failed: usize,
}

impl DeferredMods {
    /// Whether `file_name` (case-insensitive) is scheduled in any deferred
    /// library, plugin host, or sibling `.asi`.
    pub fn contains_mod(&self, file_name: &str) -> bool {
        let matches = |p: &Path| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(file_name))
        };
        self.entries.iter().flat_map(DeferredEntry::paths).any(matches)
    }

    /// Loads all deferred mods and plugin hosts, then reports disabled mods
    /// and the combined startup summary. A mod that waits for the title's load
    /// is told of the image mapped from the file `image`, `size` bytes at
    /// `base`.
    pub fn load(self, image: &Path, base: usize, size: u32) {
        #[cfg(windows)]
        let load = {
            let title = title_watch::TitleImage { path: image, base, size };
            let enabled = title_watch::enabled();
            move |path: &Path| {
                let watch = title_watch::before(path, enabled);
                let loaded = load_library(path);
                if let Some(watch) = watch {
                    // SAFETY: the caller's mapped image; a loaded mod stays loaded.
                    unsafe { watch.after(path, loaded.is_ok(), title) };
                }
                loaded
            }
        };
        #[cfg(not(windows))]
        let load = {
            let _ = (image, base, size);
            load_library
        };
        load_deferred_with(self, load, |event| {
            if let ModEvent::Loaded(ref path) = event {
                notify_dualsense_mod(path);
            }
            report(event);
        });
    }
}

fn notify_dualsense_mod(path: &Path) {
    if let Some(name) = path.file_name().and_then(|n| n.to_str())
        && larp_hle::modules::gameinput::DUALSENSE_MOD
            .iter()
            .any(|known| name.eq_ignore_ascii_case(known))
    {
        larp_hle::modules::gameinput::defer_dualsense_haptics_to_mod();
    }
}

#[cfg(windows)]
fn without_load_dialogs<T>(load: impl FnOnce() -> Result<T, u32>) -> Result<T, u32> {
    const SEM_FAILCRITICALERRORS: u32 = 0x0001;
    const SEM_NOOPENFILEERRORBOX: u32 = 0x8000;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLastError() -> u32;
        fn GetThreadErrorMode() -> u32;
        fn SetThreadErrorMode(new_mode: u32, old_mode: *mut u32) -> i32;
    }

    struct RestoreErrorMode(u32);
    impl Drop for RestoreErrorMode {
        fn drop(&mut self) {
            // SAFETY: restores the mode saved on this thread by SetThreadErrorMode.
            unsafe {
                let _ = SetThreadErrorMode(self.0, std::ptr::null_mut());
            }
        }
    }

    let mut previous = 0u32;
    // SAFETY: valid thread error-mode flags and live out pointer for this call.
    unsafe {
        let mode = GetThreadErrorMode() | SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX;
        if SetThreadErrorMode(mode, &mut previous) == 0 {
            return Err(GetLastError());
        }
    }
    let _restore = RestoreErrorMode(previous);
    load()
}

#[cfg(windows)]
fn load_library(path: &Path) -> Result<(), u32> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut std::ffi::c_void;
        fn GetLastError() -> u32;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    without_load_dialogs(|| {
        // SAFETY: a NUL-terminated UTF-16 path; the module stays loaded for the process.
        let handle = unsafe { LoadLibraryW(wide.as_ptr()) };
        if handle.is_null() {
            // SAFETY: plain query of this thread's last error.
            Err(unsafe { GetLastError() })
        } else {
            Ok(())
        }
    })
}

#[cfg(not(windows))]
fn load_library(_path: &Path) -> Result<(), u32> {
    Err(0)
}

fn has_ext(path: &Path, ext: &str) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn file_stem(path: &Path) -> String {
    path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn is_early_proxy(path: &Path) -> bool {
    path.file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .is_some_and(|name| EARLY_PROXIES.contains(&name.as_str()))
}

/// The file names TrueKeys goes by.
const TRUEKEYS_NAMES: &[&str] = &[
    "truekeys.dll",
    "truekey.dll",
    "truekeys.asi",
    "truekey.asi",
    "native-truekeys.dll",
    "native_truekeys.dll",
];

fn is_truekeys(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|n| TRUEKEYS_NAMES.iter().any(|name| n.eq_ignore_ascii_case(name)))
}

/// Splits `folders` (each one's load order and its `.dll` and `.asi` files, in
/// search order) into early proxy libraries and deferred native mods/plugin hosts.
/// Deduplicates filenames case-insensitively across folders, preserving load
/// order within each folder. In a folder with a plugin host (`vicehook.dll`),
/// sibling `.asi` files are attached to that host entry.
fn plan_folders(folders: Vec<(Vec<String>, Vec<PathBuf>)>) -> (Vec<PathBuf>, Vec<DeferredEntry>) {
    let lower = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase());
    let mut seen: HashSet<String> = HashSet::new();
    let mut early = Vec::new();
    let mut deferred = Vec::new();
    for (order, mut files) in folders {
        larp_modman::apply_order(&order, &mut files);
        let host = files
            .iter()
            .find(|p| lower(p).is_some_and(|n| ASI_HOSTS.contains(&n.as_str()) && !seen.contains(&n)))
            .cloned();
        let mut waiting: Vec<PathBuf> = Vec::new();
        let mut host_index: Option<usize> = None;
        for path in files {
            let Some(name) = lower(&path) else { continue };
            if !seen.insert(name) {
                continue;
            }
            if host.is_some() && has_ext(&path, "asi") {
                waiting.push(path);
            } else if host.as_ref() == Some(&path) {
                host_index = Some(deferred.len());
                deferred.push(DeferredEntry::Host { dll: path, asis: Vec::new() });
            } else if is_early_proxy(&path) {
                early.push(path);
            } else {
                deferred.push(DeferredEntry::Library(path));
            }
        }
        if let Some(index) = host_index
            && let DeferredEntry::Host { asis, .. } = &mut deferred[index]
        {
            *asis = waiting;
        }
    }
    (early, deferred)
}

/// Scans `dirs` for `all-off.txt`, enabled mods (split into early vs deferred),
/// and disabled mods. Missing or empty folders yield an empty plan.
fn plan_from(dirs: &[PathBuf]) -> ModPlan {
    if let Some(dir) = dirs.iter().find(|dir| larp_modman::is_all_off(dir)) {
        return ModPlan {
            off: Some(dir.join(larp_modman::OFF_MARKER)),
            ..ModPlan::default()
        };
    }
    let skip_truekeys = larp_modman::truekeys::asked() == Some(false);
    let files_in = |dir: &Path| {
        let mut files = larp_modman::mod_files(dir).unwrap_or_default();
        if skip_truekeys {
            files.retain(|path| {
                let skip = is_truekeys(path);
                if skip {
                    tracing::info!(path = %path.display(), "TrueKeys: skipped in mods folder (LARP_TRUEKEYS=0)");
                }
                !skip
            });
        }
        files
    };
    let folders = dirs.iter().map(|dir| (larp_modman::read_order(dir), files_in(dir))).collect();
    let (early, deferred) = plan_folders(folders);
    let mut disabled = Vec::new();
    for dir in dirs {
        for sub in [larp_modman::DISABLED_DIR, larp_modman::DOT_DISABLED_DIR] {
            let mut files = files_in(&dir.join(sub));
            files.sort();
            disabled.extend(files);
        }
    }
    ModPlan {
        off: None,
        early,
        deferred,
        disabled,
    }
}

fn load_early_list(
    early: Vec<PathBuf>,
    mut load: impl FnMut(&Path) -> Result<(), u32>,
    mut event: impl FnMut(ModEvent),
) -> (usize, usize) {
    let (mut loaded, mut failed) = (0usize, 0usize);
    for path in early {
        match load(&path) {
            Ok(()) => {
                loaded += 1;
                event(ModEvent::Loaded(path));
            }
            Err(code) => {
                failed += 1;
                event(ModEvent::Failed(path, code));
            }
        }
    }
    (loaded, failed)
}

fn load_deferred_with(
    deferred: DeferredMods,
    mut load: impl FnMut(&Path) -> Result<(), u32>,
    mut event: impl FnMut(ModEvent),
) {
    let mut loaded = deferred.early_loaded;
    let mut failed = deferred.early_failed;
    let mut left = 0usize;
    let mut disabled = 0usize;
    let mut load_one = |path: PathBuf, event: &mut dyn FnMut(ModEvent)| -> bool {
        match load(&path) {
            Ok(()) => {
                loaded += 1;
                event(ModEvent::Loaded(path));
                true
            }
            Err(code) => {
                failed += 1;
                event(ModEvent::Failed(path, code));
                false
            }
        }
    };
    for entry in deferred.entries {
        match entry {
            DeferredEntry::Library(path) => {
                load_one(path, &mut event);
            }
            DeferredEntry::Host { dll, asis } => {
                let host_loaded = load_one(dll.clone(), &mut event);
                for asi in asis {
                    if host_loaded {
                        left += 1;
                        event(ModEvent::LeftToHost { asi, host: dll.clone() });
                    } else {
                        load_one(asi, &mut event);
                    }
                }
            }
        }
    }
    for path in deferred.disabled {
        disabled += 1;
        event(ModEvent::Disabled(path));
    }
    if loaded + failed + left + disabled > 0 {
        event(ModEvent::Summary { loaded, failed, disabled });
    }
}

/// `dir` as a full path: a mod library is loaded by one.
fn absolute_dir(dir: PathBuf) -> PathBuf {
    std::path::absolute(&dir)
        .or_else(|_| dir.canonicalize())
        .or_else(|_| std::env::current_dir().map(|cwd| cwd.join(&dir)))
        .unwrap_or(dir)
}

/// The folders mods are read from, in order: `LARP_MODS_DIR` when set, then
/// `mods` beside the executable.
fn mod_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os("LARP_MODS_DIR").filter(|v| !v.is_empty()) {
        dirs.push(absolute_dir(PathBuf::from(dir)));
    }
    if let Some(dir) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|d| d.join("mods"))) {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// Pending resolution patches. The title can still report a listed size
/// when the mod renders to a different output and UI target.
#[derive(Clone, Copy)]
pub struct UltrawideTarget {
    pub output: (u32, u32),
    pub ui: (u32, u32),
    pub hosted: bool,
}

static ULTRAWIDE_TARGET: std::sync::OnceLock<UltrawideTarget> = std::sync::OnceLock::new();

pub fn ultrawide_target() -> Option<UltrawideTarget> {
    ULTRAWIDE_TARGET.get().copied()
}

/// Starts the built-in VI-Ultrawide ([`larp_ultrawide`]) when
/// `LARP_ULTRAWIDE=1`, its options in `ultrawide\uw-options.ini` beside the
/// executable; or, for a Resolution the title does not list
/// ([`unlisted_resolution`], 3440x1440 or 16:10), only its resolution, aspect and UI
/// patches at that size, whatever the toggle says: the ini is not used
/// then, and the back-buffer block, heaps and page pool stay this layer's
/// (`hooks` capacities and `backbuffer_budget`, sized from that output).
/// `game_dir` is the title's folder (its version check).
pub fn start_ultrawide(game_dir: Option<&Path>) {
    let toggled = std::env::var("LARP_ULTRAWIDE").is_ok_and(|v| v.trim() == "1");
    let custom = unlisted_resolution();
    if !toggled && custom.is_none() {
        return;
    }
    let Some(dir) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|d| d.join("ultrawide"))) else {
        return;
    };
    let started = larp_ultrawide::start_at(dir, game_dir.map(Path::to_path_buf), custom);
    if started.patching
        && let Some(output) = started.res
    {
        let _ = ULTRAWIDE_TARGET.set(UltrawideTarget {
            output,
            ui: started.ui.unwrap_or(output),
            hosted: started.hosted,
        });
        larp_hle::settings::any_size_patches(larp_ultrawide::settle);
        if let Some(plane) = started.map_plane {
            larp_hle::settings::register_map_plane(output, plane);
        }
    }
    let res = started.res.map_or("the title's own".to_string(), |(w, h)| format!("{w}x{h}"));
    tracing::info!(res = %res, patching = started.patching, toggled, hosted = started.hosted, "ultrawide on");
    match custom {
        Some(_) => eprintln!(
            "Resolution {res} requests the built-in VI-Ultrawide patches by outcome. This preset ignores uw-options.ini."
        ),
        None => eprintln!(
            "Ultrawide on (VI-Ultrawide by outcome): {res} resolution; options in {}.",
            started.ini.display()
        ),
    }
}

/// The Resolution option's size (`LARP_RESOLUTION`) when the title's own
/// mode list lacks it (3440x1440 or a 16:10 preset). These sizes need
/// [`larp_ultrawide`]'s any-resolution patches, which this then starts
/// with that size whatever the Ultrawide toggle says.
fn unlisted_resolution() -> Option<(u32, u32)> {
    let text = std::env::var("LARP_RESOLUTION").ok()?;
    let (w, h) = larp_game::settings::output_choice(&text)?;
    (!larp_game::settings::title_lists(w, h)).then_some((w, h))
}

/// Loads early proxy DLLs ([`EARLY_PROXIES`]) immediately, turns off the
/// job-system hooks that clash with mods when mods are present
/// ([`quiet_job_hooks`]), and returns the deferred native mods and plugin hosts
/// to load right before the title starts.
/// Does nothing when `LARP_NO_MODS=1` or an `all-off.txt` marker exists.
pub fn load_early() -> DeferredMods {
    if larp_modman::env_off() {
        tracing::info!("mods: off (LARP_NO_MODS=1)");
        return DeferredMods::default();
    }
    let plan = plan_from(&mod_dirs());
    if let Some(marker) = plan.off {
        report(ModEvent::Off(marker));
        return DeferredMods::default();
    }
    let mut loaded = Vec::new();
    let (early_loaded, early_failed) = load_early_list(plan.early, load_library, |event| {
        if let ModEvent::Loaded(ref path) = event {
            loaded.extend(path.file_name().map(|name| name.to_owned()));
            notify_dualsense_mod(path);
        }
        report(event);
    });
    let has_mods = early_loaded > 0 || !plan.deferred.is_empty();
    if has_mods {
        // Deferred libraries and their plugins have not run yet. Distinguish
        // them from successfully loaded proxies and omit failed proxies.
        let scheduled: Vec<_> = plan.deferred.iter().flat_map(DeferredEntry::paths).filter_map(Path::file_name).collect();
        let keep = std::env::var("LARP_MODS_KEEP_JOB_HOOKS").ok();
        let off = quiet_job_hooks(
            |key| std::env::var_os(key).map(|v| v.to_string_lossy().into_owned()),
            keep.as_deref(),
            std::env::var("LARP_MODS_DISABLE_JOB_HOOKS").ok().as_deref(),
        );
        if !off.is_empty() {
            tracing::info!(loaded = ?loaded, scheduled = ?scheduled, disabled = ?off,
                "mods: CPU job hooks disabled for compatibility. Set LARP_MODS_KEEP_JOB_HOOKS=1 to keep them");
        } else if keep.as_deref().is_some_and(asks_on) {
            tracing::info!(loaded = ?loaded, scheduled = ?scheduled, "mods: CPU job hooks kept (LARP_MODS_KEEP_JOB_HOOKS=1)");
        }
        for key in off {
            // SAFETY: Windows guards its environment block; the switches are
            // read later, when the title's hooks are placed.
            unsafe { std::env::set_var(key, "0") };
        }
    }
    DeferredMods {
        entries: plan.deferred,
        disabled: plan.disabled,
        early_loaded,
        early_failed,
    }
}

/// The job-system hooks (from larp-more-better) that clash with most ASI mods.
const JOB_HOOKS: &[&str] = &[
    "LARP_JOB_FUTEX",
    "LARP_TTAS_SPINFIX",
    "LARP_JOIN_WAKE",
    "LARP_JOINWAKE_5DF640",
    "LARP_PHASE_AWARE_SPIN",
    "LARP_SYSDEP_LINKED_RECHECK",
];

/// Which [`JOB_HOOKS`] `LARP_MODS_DISABLE_JOB_HOOKS` names: a comma list of
/// switches, with or without their `LARP_` prefix, any case (`TTAS_SPINFIX`
/// isolates the spin fix alone). `None` when unset, empty or `all`: every
/// hook. Unknown names are reported and skipped.
fn named_job_hooks(list: Option<&str>) -> Option<Vec<&'static str>> {
    let list = list.map(str::trim).filter(|l| !l.is_empty() && !l.eq_ignore_ascii_case("all"))?;
    let mut named = Vec::new();
    for item in list.split(',').map(str::trim).filter(|i| !i.is_empty()) {
        let bare = item.get(..5).filter(|p| p.eq_ignore_ascii_case("LARP_")).map_or(item, |_| &item[5..]);
        match JOB_HOOKS.iter().copied().find(|key| key[5..].eq_ignore_ascii_case(bare)) {
            Some(key) if !named.contains(&key) => named.push(key),
            Some(_) => {}
            None => tracing::warn!(name = item, known = ?JOB_HOOKS, "mods: LARP_MODS_DISABLE_JOB_HOOKS names no job-system hook"),
        }
    }
    Some(named)
}

/// Job hooks that act only through another: `larp_hle::joinwake::install`
/// places the `LARP_JOINWAKE_5DF640` descriptor wait, and returns before it
/// when `LARP_JOIN_WAKE` is off. Asking for the child alone keeps its parent.
const JOB_HOOK_PARENTS: &[(&str, &str)] = &[("LARP_JOINWAKE_5DF640", "LARP_JOIN_WAKE")];

fn asks_on(value: &str) -> bool {
    matches!(value.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")
}

/// A job-hook switch's value that turns it off (what the hooks' own parsers
/// read as off).
fn asks_off(value: &str) -> bool {
    matches!(value.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")
}

/// With mods loaded, the [`JOB_HOOKS`] the user did not set are turned off,
/// unless `LARP_MODS_KEEP_JOB_HOOKS=1`: they clash with most ASI mods, even
/// now that native mods load after mapping and hook installation. A hook the
/// user set (to a non-empty value) is left as set, so `LARP_JOB_FUTEX=1` alone
/// keeps that one hook on and the other five off. A hook asked for that needs
/// another ([`JOB_HOOK_PARENTS`]) keeps that one too, unless the user set it.
/// `LARP_MODS_DISABLE_JOB_HOOKS` narrows the hooks turned off to those it names
/// ([`named_job_hooks`]), so a tester can find the one that clashes with their
/// mods and keep the others; `LARP_MODS_KEEP_JOB_HOOKS=0` turns off every hook
/// the user did not set, whatever that list says.
/// `value` reads a switch. Returns the switches to set to `0`.
fn quiet_job_hooks(
    value: impl Fn(&str) -> Option<String>,
    keep: Option<&str>,
    only: Option<&str>,
) -> Vec<&'static str> {
    if keep.is_some_and(asks_on) {
        return Vec::new();
    }
    let given = |key: &str| value(key).filter(|v| !v.trim().is_empty());
    let mut needed: Vec<&'static str> = Vec::new();
    for &(child, parent) in JOB_HOOK_PARENTS {
        if !given(child).is_some_and(|v| !asks_off(&v)) {
            continue;
        }
        match given(parent) {
            None => needed.push(parent),
            Some(v) if asks_off(&v) => tracing::warn!(
                hook = child,
                parent,
                "mods: a job-system hook was asked for while the hook it acts through is off; it does nothing"
            ),
            Some(_) => {}
        }
    }
    let named = if keep.is_some_and(asks_off) { None } else { named_job_hooks(only) };
    let off: Vec<&'static str> = JOB_HOOKS
        .iter()
        .copied()
        .filter(|key| given(key).is_none() && !needed.contains(key) && named.as_ref().is_none_or(|n| n.contains(key)))
        .collect();
    let kept: Vec<&'static str> = JOB_HOOKS.iter().copied().filter(|key| !off.contains(key)).collect();
    if named.is_some() {
        eprintln!("mods: job-system CPU hooks off while mods are loaded: {off:?} (LARP_MODS_DISABLE_JOB_HOOKS).");
    } else if !off.is_empty() {
        eprintln!("mods: job-system CPU hooks are off while mods are loaded (LARP_MODS_KEEP_JOB_HOOKS=1 keeps them).");
        if !kept.is_empty() {
            eprintln!("mods: job-system CPU hooks kept as set: {kept:?}.");
        }
        eprintln!("mods: to test one hook with your mods, set it alone, e.g. LARP_JOB_FUTEX=1.");
        eprintln!(
            "mods: to find the one that clashes, turn off only some, e.g. LARP_MODS_DISABLE_JOB_HOOKS=LARP_TTAS_SPINFIX."
        );
    }
    off
}

/// Logs one mod event and prints its line.
fn report(event: ModEvent) {
    match event {
        ModEvent::Loaded(dll) => {
            let name = file_stem(&dll);
            tracing::info!(mod_name = %name, path = %dll.display(), "mod loaded");
            eprintln!("Mod {name} loaded ({}).", dll.display());
        }
        ModEvent::Failed(dll, code) => {
            let name = file_stem(&dll);
            let meaning = error_meaning(code).map(|m| format!(": {m}")).unwrap_or_default();
            tracing::warn!(mod_name = %name, path = %dll.display(), error = code, "mod failed to load");
            eprintln!("Mod {name} did not load (Windows error {code}{meaning}): running without it.");
        }
        ModEvent::LeftToHost { asi, host } => {
            let name = file_stem(&asi);
            let host_file = host.file_name().unwrap_or_default().to_string_lossy();
            tracing::info!(mod_name = %name, path = %asi.display(), host = %host.display(), "mod left to its plugin host");
            eprintln!("Mod {name}: left to {host_file}, which loads the .asi files beside it.");
        }
        ModEvent::Disabled(dll) => {
            let name = file_stem(&dll);
            tracing::info!(mod_name = %name, path = %dll.display(), "mod skipped (disabled)");
            eprintln!("Mod {name}: skipped (disabled).");
        }
        ModEvent::Off(marker) => {
            tracing::info!(marker = %marker.display(), "mods: off");
            eprintln!("mods: off ({} exists)", marker.display());
        }
        ModEvent::Summary { loaded, failed, disabled } => {
            tracing::info!(loaded, failed, disabled, "mods summary");
            eprintln!("mods: {loaded} loaded, {failed} failed, {disabled} disabled");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DeferredEntry, DeferredMods, JOB_HOOK_PARENTS, JOB_HOOKS, ModEvent, error_meaning,
        load_deferred_with, load_early_list, named_job_hooks,
        plan_folders, plan_from,
        quiet_job_hooks,
    };
    use std::path::{Path, PathBuf};

    /// The switches `set` gives, read as `load_early` reads them.
    fn env<'a>(set: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |key| set.iter().find(|(k, _)| *k == key).map(|(_, v)| (*v).to_owned())
    }

    #[test]
    fn job_hooks_are_off_by_default_while_mods_are_loaded() {
        assert_eq!(quiet_job_hooks(env(&[]), None, None), JOB_HOOKS);
        assert_eq!(quiet_job_hooks(env(&[]), Some(" "), Some(" ")), JOB_HOOKS);
        assert!(quiet_job_hooks(env(&[]), Some("1"), Some("all")).is_empty());
        assert!(quiet_job_hooks(env(&[]), Some("on"), Some("LARP_TTAS_SPINFIX")).is_empty());
    }

    #[test]
    fn explicit_opt_out_turns_off_the_job_hooks_the_user_did_not_set() {
        let off = quiet_job_hooks(env(&[("LARP_JOB_FUTEX", "1")]), Some("0"), None);
        assert!(!off.contains(&"LARP_JOB_FUTEX"));
        assert!(off.contains(&"LARP_TTAS_SPINFIX"));
        assert_eq!(off.len(), JOB_HOOKS.len() - 1);
        // LARP_MODS_DISABLE_JOB_HOOKS=all turns off every unset hook.
        assert_eq!(quiet_job_hooks(env(&[("LARP_JOB_FUTEX", " ")]), None, Some("all")), JOB_HOOKS);
        assert_eq!(quiet_job_hooks(env(&[]), Some("off"), None), JOB_HOOKS);
        // A hook the user turned off stays theirs (it is already off).
        assert!(!quiet_job_hooks(env(&[("LARP_JOB_FUTEX", "0")]), Some("0"), None).contains(&"LARP_JOB_FUTEX"));
    }

    #[test]
    fn each_job_hook_alone_keeps_only_itself_and_what_it_acts_through() {
        for &hook in JOB_HOOKS {
            let off = quiet_job_hooks(env(&[(hook, "1")]), Some("0"), None);
            let parent = JOB_HOOK_PARENTS.iter().find(|(child, _)| *child == hook).map(|&(_, parent)| parent);
            let kept: Vec<&str> = JOB_HOOKS.iter().copied().filter(|key| !off.contains(key)).collect();
            let mut expected = vec![hook];
            expected.extend(parent);
            expected.sort_unstable_by_key(|key| JOB_HOOKS.iter().position(|k| k == key));
            assert_eq!(kept, expected, "{hook} alone");
        }
        // The descriptor wait is placed by the join wake: asking for it keeps both.
        let off = quiet_job_hooks(env(&[("LARP_JOINWAKE_5DF640", "on")]), None, Some("ALL"));
        assert!(!off.contains(&"LARP_JOIN_WAKE") && !off.contains(&"LARP_JOINWAKE_5DF640"));
        assert_eq!(off.len(), JOB_HOOKS.len() - 2);
        // Unless the user turned the parent off themselves, or the child off.
        let off = quiet_job_hooks(env(&[("LARP_JOINWAKE_5DF640", "1"), ("LARP_JOIN_WAKE", "0")]), Some("0"), None);
        assert_eq!(off.len(), JOB_HOOKS.len() - 2);
        assert!(quiet_job_hooks(env(&[("LARP_JOINWAKE_5DF640", "off")]), Some("0"), None).contains(&"LARP_JOIN_WAKE"));
        // A named list still only narrows what is turned off.
        assert!(quiet_job_hooks(env(&[("LARP_JOINWAKE_5DF640", "1")]), None, Some("JOIN_WAKE")).is_empty());
    }

    #[test]
    fn a_named_list_turns_off_only_those_job_hooks() {
        // Isolate the spin fix: every other hook stays on.
        assert_eq!(quiet_job_hooks(env(&[]), None, Some("LARP_TTAS_SPINFIX")), vec!["LARP_TTAS_SPINFIX"]);
        assert_eq!(
            quiet_job_hooks(env(&[]), None, Some(" ttas_spinfix , LARP_JOB_FUTEX,bogus,TTAS_SPINFIX ")),
            vec!["LARP_JOB_FUTEX", "LARP_TTAS_SPINFIX"]
        );
        // A hook the user set themselves is never overwritten.
        assert!(quiet_job_hooks(env(&[("LARP_TTAS_SPINFIX", "1")]), None, Some("TTAS_SPINFIX")).is_empty());
        assert_eq!(named_job_hooks(Some("ALL")), None);
        // Only unknown names: nothing is turned off.
        assert!(quiet_job_hooks(env(&[]), None, Some("nothing")).is_empty());
        // Keeping them all still wins over a list.
        assert!(quiet_job_hooks(env(&[]), Some("1"), Some("TTAS_SPINFIX")).is_empty());
    }

    fn run_plan(folders: Vec<Vec<&str>>, fail: &[&str]) -> Vec<ModEvent> {
        let folders = folders.into_iter().map(|f| (Vec::new(), f.into_iter().map(PathBuf::from).collect())).collect();
        let (early, entries) = plan_folders(folders);
        let mut events = Vec::new();
        let mut load = |p: &Path| if fail.iter().any(|f| p.ends_with(f)) { Err(126) } else { Ok(()) };
        let (early_loaded, early_failed) = load_early_list(early, &mut load, |e| events.push(e));
        load_deferred_with(
            DeferredMods {
                entries,
                disabled: Vec::new(),
                early_loaded,
                early_failed,
            },
            load,
            |e| events.push(e),
        );
        events
    }

    #[test]
    fn splits_early_proxies_from_deferred_mods_and_skips_duplicates() {
        let folders = vec![
            (
                Vec::new(),
                vec![
                    "a/dxgi.dll".into(),
                    "a/worldsmith.dll".into(),
                    "a/xinput1_4.dll".into(),
                    "a/trainer.asi".into(),
                    "a/WINMM.dll".into(),
                ],
            ),
            (Vec::new(), vec!["b/WorldSmith.dll".into(), "b/other.dll".into()]),
        ];
        let (early, deferred) = plan_folders(folders);
        assert_eq!(
            early,
            vec![
                PathBuf::from("a/WINMM.dll"),
                PathBuf::from("a/dxgi.dll"),
                PathBuf::from("a/xinput1_4.dll"),
            ]
        );
        assert_eq!(
            deferred,
            vec![
                DeferredEntry::Library("a/trainer.asi".into()),
                DeferredEntry::Library("a/worldsmith.dll".into()),
                DeferredEntry::Library("b/other.dll".into()),
            ]
        );
    }

    #[test]
    fn asis_beside_vicehook_are_left_to_it_unless_it_fails() {
        let events = run_plan(vec![vec!["m/x.asi", "m/ViceHook.dll"]], &[]);
        assert_eq!(
            events,
            vec![
                ModEvent::Loaded("m/ViceHook.dll".into()),
                ModEvent::LeftToHost { asi: "m/x.asi".into(), host: "m/ViceHook.dll".into() },
                ModEvent::Summary { loaded: 1, failed: 0, disabled: 0 },
            ]
        );
        let events = run_plan(vec![vec!["m/x.asi", "m/ViceHook.dll"]], &["ViceHook.dll"]);
        assert_eq!(
            events,
            vec![
                ModEvent::Failed("m/ViceHook.dll".into(), 126),
                ModEvent::Loaded("m/x.asi".into()),
                ModEvent::Summary { loaded: 1, failed: 1, disabled: 0 },
            ]
        );
    }

    #[test]
    fn contains_mod_checks_libraries_hosts_and_asis_case_insensitively() {
        let (_, entries) = plan_folders(vec![(
            Vec::new(),
            vec![
                "m/WorldSmith.dll".into(),
                "m/ViceHook.dll".into(),
                "m/DualSense.asi".into(),
            ],
        )]);
        let deferred = DeferredMods {
            entries,
            disabled: Vec::new(),
            early_loaded: 0,
            early_failed: 0,
        };
        assert!(deferred.contains_mod("worldsmith.dll"));
        assert!(deferred.contains_mod("VICEHOOK.DLL"));
        assert!(deferred.contains_mod("dualsense.asi"));
        assert!(!deferred.contains_mod("missing.dll"));
    }

    /// A temporary folder, removed when dropped.
    struct Temp(PathBuf);

    impl Temp {
        fn new(test: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("larp-mods-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }

        fn write(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            path
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn from(dirs: &[&Path], fail: &[&str]) -> Vec<ModEvent> {
        let dirs: Vec<PathBuf> = dirs.iter().map(|d| d.to_path_buf()).collect();
        let plan = plan_from(&dirs);
        if let Some(marker) = plan.off {
            return vec![ModEvent::Off(marker)];
        }
        let mut events = Vec::new();
        let mut load = |p: &Path| if fail.iter().any(|f| p.ends_with(f)) { Err(193) } else { Ok(()) };
        let (early_loaded, early_failed) = load_early_list(plan.early, &mut load, |e| events.push(e));
        load_deferred_with(
            DeferredMods {
                entries: plan.deferred,
                disabled: plan.disabled,
                early_loaded,
                early_failed,
            },
            load,
            |e| events.push(e),
        );
        events
    }

    #[test]
    fn a_missing_or_empty_mods_folder_reports_nothing() {
        let temp = Temp::new("empty");
        assert_eq!(from(&[&temp.0.join("mods")], &[]), vec![]);
        temp.write("mods/readme.txt", "");
        temp.write("mods/load-order.txt", "gone.dll\n");
        std::fs::create_dir_all(temp.0.join("mods/disabled")).unwrap();
        assert_eq!(from(&[&temp.0.join("mods")], &[]), vec![]);
    }

    #[test]
    fn follows_the_load_order_skips_disabled_and_counts_with_early_proxies() {
        let temp = Temp::new("order");
        let proxy = temp.write("mods/dxgi.dll", "");
        let a = temp.write("mods/a.dll", "");
        let b = temp.write("mods/b.asi", "");
        let c = temp.write("mods/c.dll", "");
        let off = temp.write("mods/disabled/d.dll", "");
        temp.write("mods/removed/e.dll", "");
        temp.write("mods/load-order.txt", "# first\r\n\r\nC.DLL\r\nunknown.dll\r\nd.dll\r\nc.dll\r\n");
        assert_eq!(
            from(&[&temp.0.join("mods")], &["a.dll"]),
            vec![
                ModEvent::Loaded(proxy),
                ModEvent::Loaded(c),
                ModEvent::Failed(a, 193),
                ModEvent::Loaded(b),
                ModEvent::Disabled(off),
                ModEvent::Summary { loaded: 3, failed: 1, disabled: 1 },
            ]
        );
    }

    #[test]
    fn the_off_marker_of_any_folder_turns_every_folder_off() {
        let temp = Temp::new("off");
        temp.write("one/a.dll", "");
        temp.write("two/b.dll", "");
        let marker = temp.write("two/all-off.txt", "");
        assert_eq!(from(&[&temp.0.join("one"), &temp.0.join("two")], &[]), vec![ModEvent::Off(marker)]);
    }

    #[test]
    fn truekeys_copies_are_known_by_name_and_the_mods_dir_is_made_whole() {
        use super::{absolute_dir, is_truekeys};
        for name in ["TrueKeys.dll", "truekey.ASI", "Native-TrueKeys.dll", "native_truekeys.dll"] {
            assert!(is_truekeys(Path::new(name)), "{name}");
        }
        for name in ["native_input.dll", "truekeys.ini", "other.dll"] {
            assert!(!is_truekeys(Path::new(name)), "{name}");
        }
        assert!(absolute_dir(PathBuf::from("mine")).is_absolute());
    }

    #[test]
    fn a_mod_that_waits_for_the_title_image_is_deferred_like_the_others() {
        let temp = Temp::new("watch");
        let text = "LdrRegisterDllNotification larp-image-";
        let watcher = temp.write("mods/watcher.dll", text);
        let asi = temp.write("mods/watcher.asi", text);
        let (early, deferred) = plan_folders(vec![(Vec::new(), vec![asi.clone(), watcher.clone()])]);
        assert!(early.is_empty());
        assert_eq!(deferred, vec![DeferredEntry::Library(asi), DeferredEntry::Library(watcher)]);
    }

    #[test]
    fn input_mods_are_classified_as_early_proxies() {
        let folders = vec![(
            Vec::new(),
            vec![
                "m/native_input.dll".into(),
                "m/TrueKeys.dll".into(),
                "m/truekey.dll".into(),
                "m/truekeys.asi".into(),
                "m/TrueKey.ASI".into(),
                "m/Native-TrueKeys.dll".into(),
                "m/native_truekeys.dll".into(),
                "m/other.dll".into(),
            ],
        )];
        let (early, deferred) = plan_folders(folders);
        assert_eq!(
            early,
            vec![
                PathBuf::from("m/Native-TrueKeys.dll"),
                PathBuf::from("m/TrueKey.ASI"),
                PathBuf::from("m/TrueKeys.dll"),
                PathBuf::from("m/native_input.dll"),
                PathBuf::from("m/native_truekeys.dll"),
                PathBuf::from("m/truekey.dll"),
                PathBuf::from("m/truekeys.asi"),
            ]
        );
        assert_eq!(deferred, vec![DeferredEntry::Library("m/other.dll".into())]);
    }
}
