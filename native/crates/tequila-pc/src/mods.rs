//! Native mods: every `.dll` and `.asi` in Tequila's `mods` folder (beside `tequila.exe`, or beside this program), and before it in `LARP_MODS_DIR`,
//! is loaded before the title starts. Ported from Tequila's `apps/larp/src/mods.rs` and Darner's. `LARP_NO_MODS=1` turns it off.
//!
//! The folder is managed with `larp-modman` (`tequila-mods`, the launcher): `load-order.txt` in a mods folder sets the order, the mods in `disabled\`
//! are reported and never loaded, and `all-off.txt` turns mods off.
//!
//! A classic drop-in proxy beside `tequila.exe` (`xinput1_4.dll`, `winmm.dll`, `dinput8.dll`, `version.dll`), one folder up from this program,
//! is loaded by its full path before them ([`load_root_proxies`]).
//! `LARP_HOST_NAME=<file name>` ([`host_name`]): the main module goes by that
//! name while all of this loads.
//!
//! Classic-to-Native mod compatibility (LARP_MOD_COMPAT=0 restores the legacy loader and disables hook chaining):
//! - Registered DLL search directories include `<tequila_root>` and every active mods folder via `AddDllDirectory`.
//! - When loading mods from `<tequila_root>` (not `native\`), `PEB.Ldr` `FullDllName` is temporarily redirected to `<tequila_root>\tequila.exe`
//!   (`LARP_MOD_COMPAT_PATH=0` disables; `LARP_HOST_NAME` always takes precedence).
//! - If VISE (`vise_core.dll`) is loaded or present beside `<tequila_root>\tequila.exe`, hands it the mapped HUSTLER2 `(base, mapped_size_of_image)`
//!   via `vise_core_set_game_image` (and calls `vise_core_bootstrap` when loaded directly without `xinput1_4.dll`).
//! - When VISE is NOT present and non-VISE classic mods are about to load, `LARP_MOD_PE_COMPAT` (default `auto`) restores the
//!   original title `OptionalHeader.SizeOfImage` and `AddressOfEntryPoint` in memory so classic 1.0.2.1 scanners match the native process.
//!   (`LARP_MOD_PE_COMPAT=1` forces; `LARP_MOD_PE_COMPAT=0` disables.)
//! - `OptionalHeader.SizeOfImage` stays the original title's from the program's load on, VISE or not, for plugins and mods that check it
//!   ([`title_size`]; `LARP_MOD_TITLE_SIZE=0` keeps the mapped size).
//! - Before the first library is loaded, the headers' import directory is the original's again, so mods find `GameInputCreate` there
//!   (`LARP_MOD_PE_COMPAT=0` disables).
//!
//! A mod that waits to be told of the title's load is told of it once it has loaded ([`title_watch`]; `LARP_MODS_TITLE_WATCH=0` turns that off).
//!
//! The `.asi` files beside a plugin host ([`ASI_HOSTS`], ViceHook) are left
//! to that host, which loads them itself once it has loaded; if it fails to
//! load, they are loaded here as without it.
//!
//! Homestead goes first, and the others wait until it has found the game ([`homestead`]; `TEQUILA_HOMESTEAD_START=0` turns that off).
//!
//! FasterMP's standalone pair (`sixm_host.dll` and `sixm.dll` in one folder, which `tequila.exe` names in `TEQUILA_FMP_PAIR`) goes before all of these,
//! also before Homestead ([`start_fmp`]). For the host of build 198 the client is started through an adapter of ours, once the world is drawn;
//! `TEQUILA_FMP_ADAPTER=0` leaves that out. Without the pair nothing here changes.
//!
//! With a mod that has to do with the same code ([`job_code`]), or that nobody can tell it of, our changes to how the engine's threads wait and wake are
//! left out ([`JOB_HOOKS`]). (In Tequila every mod does that, since 0.4.3: there they load after our changes, here before.)
//! `LARP_MODS_KEEP_JOB_HOOKS=1` keeps them in any case, `0` leaves them out with any mod; a switch of theirs that the player sets holds for that one.
//! `LARP_MODS_DISABLE_JOB_HOOKS=<name>,..` leaves out only those, to find the one that clashes.
//!
//! The game's program is there already when a mod loads. If one changes a place in it that we change too, ours finds other bytes there and the game does
//! not start: then [`blamed`] names the proxies and the mods, and what VISE loaded from `native\plugins`.
//! Classic proxy and VISE compatibility adapted from Ememas07/tequila (GPL-3.0-or-later).

use larp_modman::win_errors::error_meaning;
use std::sync::atomic::{AtomicBool, Ordering};
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub(crate) mod bbc;
mod homestead;
mod host_name;
pub(crate) mod installed;
pub(crate) mod profiles;
pub(crate) mod vicehook;
pub(crate) mod late_plugins;
pub(crate) mod overlays;
mod job_code;
mod modhost_bridge;
pub(crate) mod truekeys;
pub(crate) mod truekeys_mod;
pub(crate) mod title_watch;
mod title_size;
pub use title_size::at_load as title_size_at_load;

/// What was loaded, by the files' names.
#[derive(Default)]
struct Loaded {
    /// Of [`ROOT_PROXIES`].
    proxies: Vec<String>,
    /// From the mods folders, with those left to a plugin host.
    mods: Vec<String>,
}

static LOADED: OnceLock<Loaded> = OnceLock::new();
static ANY_LOADED: AtomicBool = AtomicBool::new(false);

fn should_watch_generic_data_rpf(compat: bool, title_watch_enabled: bool, any_loaded: bool) -> bool {
    compat && title_watch_enabled && any_loaded
}

/// Whether any root proxy or mod was loaded with compatibility and title watching enabled,
/// so Native should arm the `data.rpf` DirectStorage watcher.
pub(crate) fn generic_data_rpf_watch() -> bool {
    should_watch_generic_data_rpf(
        compat_enabled(),
        title_watch::enabled(),
        ANY_LOADED.load(Ordering::Acquire),
    )
}

/// Plugin hosts that load the `.asi` files beside them themselves.
const ASI_HOSTS: &[&str] = &["vicehook.dll"];

/// Classic drop-in proxy DLLs beside root `tequila.exe` (one folder above `native\`).
const ROOT_PROXIES: &[&str] = &["xinput1_4.dll", "winmm.dll", "dinput8.dll", "version.dll"];

/// What happened to one mod file in [`load_folders`].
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

/// Disable classic mod compatibility independently of the regular mods folder.
pub(crate) fn compat_enabled() -> bool {
    !std::env::var("LARP_MOD_COMPAT").is_ok_and(|v| asks_off(&v))
}

fn compat_path_enabled() -> bool {
    !std::env::var("LARP_MOD_COMPAT_PATH").is_ok_and(|v| asks_off(&v))
}

fn should_patch_pe_compat(env_val: Option<&str>, vise_present: bool) -> bool {
    match env_val.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true" | "yes") => true,
        Some("0" | "off" | "false" | "no") => false,
        _ => !vise_present,
    }
}

#[cfg(windows)]
fn process_base() -> usize {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut std::ffi::c_void;
    }
    // SAFETY: returns the process's own main module handle without adding a reference.
    unsafe { GetModuleHandleW(std::ptr::null()) as usize }
}

#[cfg(not(windows))]
fn process_base() -> usize {
    0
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
            // SAFETY: restores the mode saved on this thread.
            unsafe {
                let _ = SetThreadErrorMode(self.0, std::ptr::null_mut());
            }
        }
    }

    let mut previous = 0u32;
    // SAFETY: valid thread error-mode flags and live out pointer.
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
fn add_dll_dir(dir: &Path) {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AddDllDirectory(new_directory: *const u16) -> *mut std::ffi::c_void;
    }
    if !dir.is_dir() {
        return;
    }
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: NUL-terminated UTF-16 directory path; cookie is intentionally leaked for process lifetime.
    let cookie = unsafe { AddDllDirectory(wide.as_ptr()) };
    if cookie.is_null() {
        tracing::warn!(dir = %dir.display(), error = %std::io::Error::last_os_error(), "mods: cannot register DLL search directory");
    }
}

#[cfg(not(windows))]
fn add_dll_dir(_dir: &Path) {}

/// Use the original title's imports. The Windows-facing table omits GameInput.
fn gameinput_rva(imports: &[larp_pe::ImportModule], size: u32) -> Option<u32> {
    let slot = imports.iter()
        .filter(|module| module.dll.eq_ignore_ascii_case("gameinput.dll"))
        .flat_map(|module| &module.entries)
        .find(|entry| entry.symbol == larp_pe::ImportSymbol::Ordinal(1))?
        .iat_slot_rva;
    (slot != 0 && slot.is_multiple_of(8) && slot.checked_add(8)? <= size).then_some(slot)
}

/// The size of an import directory of `modules` libraries at `rva`, its empty last row included, if all of it lies in a readable section.
fn import_directory_size(rva: u32, modules: usize, sections: &[larp_pe::SectionInfo]) -> Option<u32> {
    /// Bytes of one `IMAGE_IMPORT_DESCRIPTOR`.
    const DESCRIPTOR: u32 = 20;
    const READABLE: u32 = 0x4000_0000;
    let size = u32::try_from(modules).ok()?.checked_add(1)?.checked_mul(DESCRIPTOR)?;
    let end = rva.checked_add(size)?;
    let inside = sections.iter().any(|section| {
        section.characteristics & READABLE != 0 && rva >= section.rva
            && section.rva.checked_add(section.virtual_size).is_some_and(|last| end <= last)
    });
    (rva != 0 && inside).then_some(size)
}

/// Points the import directory of a PE32+ image, whose first page is `head`, at `size` bytes at `rva`.
fn set_import_directory(head: &mut [u8], rva: u32, size: u32) -> Result<(), &'static str> {
    use larp_pe::layout::{self, dir};
    let lfanew = layout::read_u32(head, layout::DOS_E_LFANEW).ok_or("header too small")? as usize;
    if lfanew.checked_add(4).and_then(|end| head.get(lfanew..end)) != Some(b"PE\0\0".as_slice()) {
        return Err("missing PE signature");
    }
    let optional = layout::optional_header_offset(head).ok_or("OptionalHeader out of bounds")?;
    if optional.checked_add(2).and_then(|end| head.get(optional..end)) != Some([0x0B, 0x02].as_slice()) {
        return Err("not a PE32+ image");
    }
    let at = layout::data_directory_offset(head, dir::IMPORT).ok_or("no import directory entry")?;
    let entry = at.checked_add(layout::DATA_DIRECTORY_SIZE).and_then(|end| head.get_mut(at..end)).ok_or("import directory entry out of bounds")?;
    entry[..4].copy_from_slice(&rva.to_le_bytes());
    entry[4..].copy_from_slice(&size.to_le_bytes());
    Ok(())
}

/// Some mods find `GameInput.dll` ordinal 1 (`GameInputCreate`) through the import directory in the mapped title's headers and patch the
/// interfaces it returns. The table Windows was given leaves that library out, so show the original's. Its slots for the console's libraries
/// hold no addresses until [`crate::system::install`] fills them.
#[cfg(windows)]
fn expose_import_directory(base: usize, rva: u32, size: u32) -> Result<(), String> {
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
    let mut old = 0u32;
    // SAFETY: the first page of the mapped program holds its headers; no mod is loaded yet, and the protection is put back at once.
    unsafe {
        if VirtualProtect(base as *const _, 0x1000, PAGE_READWRITE, &mut old) == 0 {
            return Err(format!("VirtualProtect failed: {}", std::io::Error::last_os_error()));
        }
        let head = std::slice::from_raw_parts_mut(base as *mut u8, 0x1000);
        let result = set_import_directory(head, rva, size);
        if VirtualProtect(base as *const _, 0x1000, old, &mut old) == 0 {
            tracing::warn!(error = %std::io::Error::last_os_error(), "mods: could not restore PE header protection");
        }
        result.map_err(str::to_owned)
    }
}

#[cfg(windows)]
fn prepare_gameinput_once() {
    static GAMEINPUT: std::sync::Once = std::sync::Once::new();
    GAMEINPUT.call_once(prepare_gameinput);
}

#[cfg(not(windows))]
fn prepare_gameinput_once() {}

/// A mod can chain GameInputCreate in its DLL initializer, before system::install.
/// Resolve and bind it once, without touching the IAT when no library is loaded.
#[cfg(windows)]
fn prepare_gameinput() {
    let Some(own) = crate::system::program::own() else { return };
    if blake3::Hash::from_bytes(own.hash).to_hex().as_str() != crate::title::BUILD {
        tracing::warn!("mods: skipping GameInput binding for an unknown title build");
        return;
    }
    let info = &own.info;
    let Some(rva) = gameinput_rva(&info.imports, info.size_of_image) else {
        tracing::warn!("mods: no valid GameInput.dll ordinal 1 import in the title");
        return;
    };
    let base = process_base();
    if base == 0 || !info.sections.iter().any(|section| {
        section.characteristics & 0x4000_0000 != 0 && rva >= section.rva
            && section.rva.checked_add(section.virtual_size).is_some_and(|end| rva + 8 <= end)
    }) {
        tracing::warn!("mods: GameInput import outside a readable title section");
        return;
    }
    // SAFETY: the verified program's aligned import lies in its mapped data,
    // before the first library is loaded and before the title starts.
    if let Err(error) = unsafe { tequila_input::bind_gameinput((base + rva as usize) as *mut usize) } {
        tracing::warn!(%error, "mods: could not bind GameInput before loading mods");
        return;
    }
    if !compat_enabled() || !should_patch_pe_compat(std::env::var("LARP_MOD_PE_COMPAT").ok().as_deref(), false) {
        return;
    }
    let Some(size) = import_directory_size(own.import_table, info.imports.len(), &info.sections) else {
        tracing::warn!("mods: original import directory outside a readable title section");
        return;
    };
    match expose_import_directory(base, own.import_table, size) {
        Ok(()) => tracing::info!("mods: exposed original import directory for GameInput discovery (LARP_MOD_PE_COMPAT=0 disables)"),
        Err(why) => tracing::warn!(error = %why, "mods: could not expose original import directory"),
    }
}

fn load_library_ex(path: &Path, compat: bool) -> Result<(), u32> {
    load_library_handle(path, compat).map(|_| ())
}

#[cfg(windows)]
fn load_library_handle(path: &Path, compat: bool) -> Result<*mut std::ffi::c_void, u32> {
    use std::os::windows::ffi::OsStrExt;
    prepare_gameinput_once();
    const LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR: u32 = 0x0000_0100;
    const LOAD_LIBRARY_SEARCH_DEFAULT_DIRS: u32 = 0x0000_1000;
    const LOAD_LIBRARY_SEARCH_USER_DIRS: u32 = 0x0000_0400;
    const LOAD_WITH_ALTERED_SEARCH_PATH: u32 = 0x0000_0008;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryExW(name: *const u16, file: *mut std::ffi::c_void, flags: u32) -> *mut std::ffi::c_void;
        fn GetLastError() -> u32;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    if !compat {
        // SAFETY: flags zero uses the original LoadLibraryW search order.
        let handle = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), 0) };
        return if handle.is_null() { Err(unsafe { GetLastError() }) } else { Ok(handle) };
    }
    without_load_dialogs(|| {
        // First try modern search dirs (DLL dir + AddDllDirectory folders + System32).
        // SAFETY: NUL-terminated UTF-16 path; module stays loaded for the process.
        let handle = unsafe {
            LoadLibraryExW(
                wide.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_USER_DIRS | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
            )
        };
        if !handle.is_null() {
            return Ok(handle);
        }
        let code = unsafe { GetLastError() };
        // Do not run a failing DLL initializer twice. Only retry a missing dependency or unsupported flags.
        if !matches!(code, 126 | 87) {
            return Err(code);
        }
        // Fallback to LOAD_WITH_ALTERED_SEARCH_PATH for legacy DLLs expecting standard search order.
        let handle = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
        if handle.is_null() {
            // SAFETY: plain query of this thread's last error.
            Err(unsafe { GetLastError() })
        } else {
            Ok(handle)
        }
    })
}

#[cfg(not(windows))]
fn load_library_handle(_path: &Path, _compat: bool) -> Result<*mut std::ffi::c_void, u32> {
    Err(0)
}

/// Reads the mapped PE header's `OptionalHeader.SizeOfImage` from `base`.
fn mapped_image_size(base: usize) -> Option<u64> {
    // SAFETY: `base` is the mapped PE module image of this process.
    unsafe {
        let head = std::slice::from_raw_parts(base as *const u8, 0x1000);
        let e_lfanew = u32::from_le_bytes(head.get(0x3c..0x40)?.try_into().ok()?) as usize;
        let size_of_image = u32::from_le_bytes(head.get(e_lfanew + 0x50..e_lfanew + 0x54)?.try_into().ok()?);
        Some(u64::from(size_of_image))
    }
}

/// Patches the in-memory PE optional header's `SizeOfImage` and `AddressOfEntryPoint`
/// in `head` (at least 0x400 bytes) to match the original title PE.
fn patch_pe_header_bytes(head: &mut [u8], original_size_of_image: u32, original_entry_rva: u32) -> Result<(), String> {
    let e_lfanew = u32::from_le_bytes(head.get(0x3c..0x40).ok_or("header too small")?.try_into().unwrap()) as usize;
    let sig = head.get(e_lfanew..e_lfanew + 4).ok_or("NT header out of bounds")?;
    if sig != b"PE\0\0" {
        return Err("missing PE signature".into());
    }
    let entry_off = e_lfanew + 0x28;
    let size_off = e_lfanew + 0x50;
    if size_off + 4 > head.len() {
        return Err("OptionalHeader out of bounds".into());
    }
    head[entry_off..entry_off + 4].copy_from_slice(&original_entry_rva.to_le_bytes());
    head[size_off..size_off + 4].copy_from_slice(&original_size_of_image.to_le_bytes());
    Ok(())
}

/// Patches only the in-memory PE optional header's `SizeOfImage` in `head`
/// (leaving `AddressOfEntryPoint` untouched) so `.pcdata` stays inside the
/// advertised image bounds after mod loaders finish scanning.
/// Ported from Ememas07/tequila PR #66 (`411b8f3`, GPL-3.0-or-later).
#[cfg(test)]
fn patch_pe_size_of_image_bytes(head: &mut [u8], size_of_image: u32) -> Result<(), String> {
    let e_lfanew = u32::from_le_bytes(head.get(0x3c..0x40).ok_or("header too small")?.try_into().unwrap()) as usize;
    let sig = head.get(e_lfanew..e_lfanew + 4).ok_or("NT header out of bounds")?;
    if sig != b"PE\0\0" {
        return Err("missing PE signature".into());
    }
    let size_off = e_lfanew + 0x50;
    if size_off + 4 > head.len() {
        return Err("OptionalHeader out of bounds".into());
    }
    head[size_off..size_off + 4].copy_from_slice(&size_of_image.to_le_bytes());
    Ok(())
}

#[cfg(windows)]
fn patch_pe_header_compat(base: usize, original_size_of_image: u32, original_entry_rva: u32) -> Result<(), String> {
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
    let mut old = 0u32;
    // SAFETY: first page of the mapped main module image; restored immediately after editing two u32 fields.
    unsafe {
        if VirtualProtect(base as *const _, 0x1000, PAGE_READWRITE, &mut old) == 0 {
            return Err(format!("VirtualProtect failed: {}", std::io::Error::last_os_error()));
        }
        let head = std::slice::from_raw_parts_mut(base as *mut u8, 0x1000);
        let res = patch_pe_header_bytes(head, original_size_of_image, original_entry_rva);
        if VirtualProtect(base as *const _, 0x1000, old, &mut old) == 0 {
            tracing::warn!(error = %std::io::Error::last_os_error(), "mods: could not restore PE header protection");
        }
        res
    }
}

#[cfg(not(windows))]
fn patch_pe_header_compat(_base: usize, _original_size_of_image: u32, _original_entry_rva: u32) -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
fn patch_pe_size_of_image(base: usize, size_of_image: u32) -> Result<(), String> {
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
    if base == 0 {
        return Err("null module base".into());
    }
    // Validate offsets via immutable reads before changing page protection.
    // SAFETY: first page of the mapped main module image.
    let size_off = unsafe {
        let head = std::slice::from_raw_parts(base as *const u8, 0x1000);
        let e_lfanew = u32::from_le_bytes(head.get(0x3c..0x40).ok_or("header too small")?.try_into().unwrap()) as usize;
        let sig = head.get(e_lfanew..e_lfanew + 4).ok_or("NT header out of bounds")?;
        if sig != b"PE\0\0" {
            return Err("missing PE signature".into());
        }
        let off = e_lfanew + 0x50;
        if off + 4 > head.len() || (base + off) % align_of::<AtomicU32>() != 0 {
            return Err("OptionalHeader SizeOfImage out of bounds or unaligned".into());
        }
        off
    };
    let mut old = 0u32;
    // SAFETY: first page of the mapped main module image; atomic u32 store avoids `&mut [u8]` aliasing UB.
    unsafe {
        if VirtualProtect(base as *const _, 0x1000, PAGE_READWRITE, &mut old) == 0 {
            return Err(format!("VirtualProtect failed: {}", std::io::Error::last_os_error()));
        }
        AtomicU32::from_ptr((base + size_off) as *mut u32).store(size_of_image, Ordering::Release);
        if VirtualProtect(base as *const _, 0x1000, old, &mut old) == 0 {
            tracing::warn!(error = %std::io::Error::last_os_error(), "mods: could not restore PE header protection");
        }
        Ok(())
    }
}

#[cfg(not(windows))]
fn patch_pe_size_of_image(_base: usize, _size_of_image: u32) -> Result<(), String> {
    Ok(())
}

/// Classic clients can inspect the title for the first time on their first
/// gameplay tick, after the startup compatibility window has already closed.
/// Keep the existing size guard only while a frame client is registered.
pub(crate) fn frame_client_changed(attached: bool) {
    static GUARD: std::sync::Mutex<Option<PeSizeRestore>> = std::sync::Mutex::new(None);
    let mut guard = GUARD.lock().unwrap_or_else(|e| e.into_inner());
    if !attached {
        *guard = None;
        return;
    }
    if guard.is_some() || !compat_enabled() || larp_modman::env_off()
        || !should_patch_pe_compat(std::env::var("LARP_MOD_PE_COMPAT").ok().as_deref(), false)
    {
        return;
    }
    let base = process_base();
    if base == 0 {
        return;
    }
    // start::set_up checked the build. Only use the original size kept by
    // this program's generator. The actual Windows mapping never changes.
    let Some(own) = crate::system::program::own() else { return };
    let original = own.info.size_of_image;
    let Some(mapped_size) = mapped_image_size(base).map(|size| size as u32) else { return };
    if original == 0 || mapped_size <= original {
        return;
    }
    match patch_pe_size_of_image(base, original) {
        Ok(()) => {
            *guard = Some(PeSizeRestore { base, mapped_size });
            tracing::info!(original, mapped_size, "mods: original title size available to frame clients");
        }
        Err(why) => tracing::warn!("mods: frame client title size unavailable: {why}"),
    }
}

struct PeSizeRestore {
    base: usize,
    mapped_size: u32,
}

impl Drop for PeSizeRestore {
    fn drop(&mut self) {
        if title_size::holds(self.base) {
            return;
        }
        match patch_pe_size_of_image(self.base, self.mapped_size) {
            Ok(()) => tracing::info!(
                size_of_image = format_args!("{:#x}", self.mapped_size),
                "mods: restored PE SizeOfImage after mod load so .pcdata import directory stays readable"
            ),
            Err(why) => tracing::warn!(
                error = %why,
                size_of_image = format_args!("{:#x}", self.mapped_size),
                "mods: failed to restore PE SizeOfImage after mod load"
            ),
        }
    }
}

/// Checks if VISE (`vise_core.dll`) is already loaded (via `xinput1_4.dll`) or exists beside root
/// `tequila.exe`, hands it the mapped `(base, mapped_size_of_image)` via `vise_core_set_game_image`,
/// and calls `vise_core_bootstrap(root_dir)` if it was loaded directly without the proxy.
/// Returns `true` if VISE is active in the process.
#[cfg(windows)]
fn vise_handoff(base: usize, root_dir: Option<&Path>, vise_proxy_loaded: bool) -> bool {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    }

    type SetGameImageFn = unsafe extern "C" fn(*const c_void, u64);
    type BootstrapFn = unsafe extern "C" fn(*const u16) -> i32;

    let core_name: Vec<u16> = "vise_core.dll".encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: NUL-terminated ASCII module name.
    let mut core = unsafe { GetModuleHandleW(core_name.as_ptr()) };
    let mut loaded_directly = false;

    if core.is_null()
        && let Some(root) = root_dir
    {
        let candidate = root.join("vise_core.dll");
        if candidate.is_file() {
            let _path_guard = if compat_path_enabled() && host_name::configured().is_none() {
                Some(host_name::apply_path(&root.join("tequila.exe")))
            } else {
                None
            };
            match load_library_ex(&candidate, true) {
                Ok(()) => {
                    core = unsafe { GetModuleHandleW(core_name.as_ptr()) };
                    loaded_directly = !core.is_null();
                    tracing::info!(path = %candidate.display(), "mods: loaded vise_core.dll directly from tequila root");
                }
                Err(code) => {
                    let meaning = error_meaning(code).unwrap_or("Windows says no more");
                    tracing::warn!(path = %candidate.display(), error = code, "mods: failed to load vise_core.dll from tequila root: {meaning}");
                }
            }
        }
    }

    if core.is_null() {
        return vise_proxy_loaded;
    }

    let Some(mapped_size) = (base != 0).then(|| mapped_image_size(base)).flatten() else {
        tracing::warn!("mods: VISE detected but mapped SizeOfImage could not be read");
        return true;
    };

    // SAFETY: VISE ABI exports with exact C signatures (see VISE core/src/core_dll.cpp).
    unsafe {
        let set_img = GetProcAddress(core, c"vise_core_set_game_image".as_ptr().cast());
        if !set_img.is_null() {
            let set_img: SetGameImageFn = std::mem::transmute(set_img);
            set_img(base as *const c_void, mapped_size);
            tracing::info!(base = format_args!("{base:#x}"), mapped_size = format_args!("{mapped_size:#x}"), "mods: handed HUSTLER2 image to vise_core_set_game_image");
        } else {
            tracing::warn!("mods: vise_core.dll has no vise_core_set_game_image export");
        }
        if loaded_directly
            && let Some(root) = root_dir
        {
            let bootstrap = GetProcAddress(core, c"vise_core_bootstrap".as_ptr().cast());
            if !bootstrap.is_null() {
                let bootstrap: BootstrapFn = std::mem::transmute(bootstrap);
                let root_wide: Vec<u16> = root.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
                let rc = bootstrap(root_wide.as_ptr());
                tracing::info!(root = %root.display(), rc, "mods: called vise_core_bootstrap");
            } else {
                tracing::warn!("mods: vise_core.dll has no vise_core_bootstrap export");
            }
        }
    }
    true
}

#[cfg(not(windows))]
fn vise_handoff(_base: usize, _root_dir: Option<&Path>, vise_proxy_loaded: bool) -> bool {
    vise_proxy_loaded
}

fn has_ext(path: &Path, ext: &str) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn file_stem(path: &Path) -> String {
    path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn is_external_input_mod_name(name: &str) -> bool {
    tequila_input::EXTERNAL_INPUT_MODS.iter().any(|known| name.eq_ignore_ascii_case(known))
}

/// Loads the mods of `folders` (each one's load order and its `.dll` and
/// `.asi` files, the folders in search order) with `load`, within a folder in
/// load order and then by file name, a file name already seen in an earlier folder skipped, and tells `event` what
/// happened to each. In a folder with a plugin host, the `.asi` files wait
/// for the host's result: left to the host once it has loaded, else loaded
/// after it, as without a host.
fn load_folders(folders: Vec<(Vec<String>, Vec<PathBuf>)>, pending: &mut vicehook::Pending, mut load: impl FnMut(&Path) -> Result<(), u32>, mut event: impl FnMut(ModEvent)) {
    let lower = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase());
    let mut seen: HashMap<String, PathBuf> = HashMap::new();
    let mut load_one = |path: PathBuf, event: &mut dyn FnMut(ModEvent)| -> bool {
        match load(&path) {
            Ok(()) => {
                event(ModEvent::Loaded(path));
                true
            }
            Err(code) => {
                event(ModEvent::Failed(path, code));
                false
            }
        }
    };
    for (order, mut files) in folders {
        larp_modman::apply_order(&order, &mut files);
        // Claim names in search order before planning either loading phase.
        files.retain(|p| {
            let Some(name) = lower(p) else { return false };
            match seen.entry(name) {
                Entry::Vacant(free) => {
                    free.insert(p.clone());
                    true
                }
                Entry::Occupied(kept) => {
                    tracing::warn!(skipped = %p.display(), used = %kept.get().display(), "mods: duplicate file name, the one in the earlier folder counts");
                    false
                }
            }
        });
        let host = files.iter().find(|p| lower(p).is_some_and(|n| ASI_HOSTS.contains(&n.as_str()))).cloned();
        if host.is_none() {
            pending.plan_folder(&mut files);
        }
        let mut waiting: Vec<PathBuf> = Vec::new();
        let mut host_loaded = false;
        for path in files {
            if host.is_some() && has_ext(&path, "asi") {
                waiting.push(path);
            } else if host.as_ref() == Some(&path) {
                host_loaded = load_one(path, &mut event);
            } else {
                load_one(path, &mut event);
            }
        }
        for asi in waiting {
            match &host {
                Some(host) if host_loaded => event(ModEvent::LeftToHost { asi, host: host.clone() }),
                _ => {
                    load_one(asi, &mut event);
                }
            }
        }
    }
}

/// Loads the mods of the mods folders `dirs` ([`load_folders`]), then reports
/// the disabled ones and the counts. An `all-off.txt` in any of the folders
/// turns all of them off. Folders that are missing or empty report nothing.
/// `homestead_first`: it is before all others of all folders, whatever their load orders say.
fn load_from(pending: &mut vicehook::Pending, dirs: &[PathBuf], homestead_first: bool, early_pair: Option<usize>, load: impl FnMut(&Path) -> Result<(), u32>, mut event: impl FnMut(ModEvent)) {
    if let Some(dir) = dirs.iter().find(|dir| larp_modman::is_all_off(dir)) {
        event(ModEvent::Off(dir.join(larp_modman::OFF_MARKER)));
        return;
    }
    let skip_truekeys = larp_modman::truekeys::asked() == Some(false);
    let files_in = |dir: &Path| {
        let mut files = larp_modman::mod_files(dir).unwrap_or_else(|why| {
            if dir.is_dir() {
                tracing::warn!(dir = %dir.display(), error = %why, "mods: could not list files");
            }
            Vec::new()
        });
        if skip_truekeys {
            files.retain(|path| {
                let is_tk = path.file_name().is_some_and(|n| truekeys::is_its_name(&n.to_string_lossy()));
                if is_tk {
                    tracing::info!(path = %path.display(), "TrueKeys: skipped in mods folder (LARP_TRUEKEYS=0)");
                }
                !is_tk
            });
        }
        files
    };
    let mut folders: Vec<_> = dirs.iter().map(|dir| (larp_modman::read_order(dir), files_in(dir))).collect();
    let home = homestead_first.then(|| dirs.iter().position(|dir| homestead::home(std::slice::from_ref(dir)).is_some())).flatten();
    if let Some(at) = home
        && let Some((order, _)) = folders.get_mut(at)
    {
        homestead::first(order);
    }
    for (dir,(order,files)) in dirs.iter().zip(&mut folders) {
        let (mut profiles,_) = larp_modman::compat::profiles(dir);
        let auto=larp_modman::catalog::detect(&detect_dir(dir),&profiles);
        profiles.extend(auto.into_iter().filter(|m| !m.off && !m.script && m.reason.is_none() && !m.profile.requires.is_empty()).map(|m|m.profile));
        if !profiles.is_empty() {
            larp_modman::apply_order(order,files);
            if let Err(why)=larp_modman::compat::order(files,&profiles){tracing::warn!("mods: {why}")}
            *order=files.iter().filter_map(|p|p.file_name()?.to_str().map(str::to_owned)).collect();
        }
    }
    if early_pair.is_some() {
        for (_, files) in &mut folders {
            files.retain(|p| !fmp_library(p));
        }
    }
    for (_,files) in &mut folders { files.retain(|p| !truekeys_mod::defer(p)); }
    // From a later folder it goes before the earlier folders too.
    if let Some(at) = home.filter(|&at| at > 0)
        && let Some(index) = folders[at].1.iter().position(|p| homestead::is(p))
    {
        let path = folders[at].1.remove(index);
        folders.insert(0, (Vec::new(), vec![path]));
    }
    let (mut loaded, mut failed) = early_pair.map_or((0, 0), |n| (n, FMP_FILES.len() - n));
    let (mut left, mut disabled) = (0, 0);
    load_folders(folders, pending, load, |e| {
        match e {
            ModEvent::Loaded(_) => loaded += 1,
            ModEvent::Failed(..) => failed += 1,
            ModEvent::LeftToHost { .. } => left += 1,
            _ => {}
        }
        event(e);
    });
    for dir in dirs {
        let mut files: Vec<PathBuf> = [larp_modman::DISABLED_DIR, larp_modman::DOT_DISABLED_DIR].iter().flat_map(|off| files_in(&dir.join(off))).collect();
        files.sort();
        for path in files {
            disabled += 1;
            event(ModEvent::Disabled(path));
        }
    }
    if loaded + failed + left + disabled > 0 {
        event(ModEvent::Summary { loaded, failed, disabled });
    }
}

/// The folder to hand the catalogue's scan for `dir`. The scan takes the folder above as Tequila's, so for `native\mods` it is given `mods`
/// beside `tequila.exe`: hooks lying there are seen too.
fn detect_dir(dir: &Path) -> PathBuf {
    let named = |path: &Path, name: &str| path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(name));
    dir.parent()
        .filter(|parent| named(dir, "mods") && named(parent, NATIVE))
        .and_then(Path::parent)
        .map_or_else(|| dir.to_owned(), |root| root.join("mods"))
}

/// `dir` as a full path: `AddDllDirectory` and `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR` take no other.
fn absolute_dir(dir: PathBuf) -> PathBuf {
    std::path::absolute(&dir)
        .or_else(|_| dir.canonicalize())
        .or_else(|_| std::env::current_dir().map(|cwd| cwd.join(&dir)))
        .unwrap_or(dir)
}

/// The folder of this program's parts beside `tequila.exe`.
const NATIVE: &str = "native";

/// The folder `tequila.exe` is in: the one above `program`, this program's, if that is called [`NATIVE`]; else this program stands where it would.
fn tequilas(program: &Path) -> Option<&Path> {
    if program.file_name().is_some_and(|name| name.eq_ignore_ascii_case(NATIVE)) { program.parent() } else { Some(program) }
}

/// The folder `name` that lies beside `tequila.exe`, or else beside this program; where neither has it, the first.
pub(crate) fn beside(name: &str) -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?.parent()?.to_owned();
    Some(beside_of(&program, name, Path::is_dir))
}

fn beside_of(program: &Path, name: &str, there: impl Fn(&Path) -> bool) -> PathBuf {
    let [tequilas, own] = [tequilas(program).unwrap_or(program), program].map(|dir| dir.join(name));
    if !there(&tequilas) && there(&own) { own } else { tequilas }
}

/// The folders mods are read from, in order, each once: `named` (`LARP_MODS_DIR`); `mods` beside `tequila.exe`; and `mods` beside this program, whose
/// folder is `program`.
fn dirs_of(named: Option<PathBuf>, program: Option<&Path>) -> Vec<PathBuf> {
    let beside = [program.and_then(tequilas), program].into_iter().flatten().map(|dir| dir.join("mods"));
    let mut dirs: Vec<PathBuf> = Vec::new();
    for dir in named.into_iter().chain(beside) {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// Loads classic drop-in proxy DLLs (`xinput1_4.dll`, `winmm.dll`, `dinput8.dll`, `version.dll`)
/// that lie beside root `tequila.exe` (one folder above `native\`), skipping any that also exist
/// inside `native\` (which Windows loads directly). Returns `(loaded_names, xinput_loaded)`.
fn load_root_proxies(program: &Path, compat: bool, compat_path: bool) -> (Vec<String>, bool) {
    let Some(root) = tequilas(program).filter(|&dir| dir != program) else {
        return (Vec::new(), false);
    };
    let mut loaded = Vec::new();
    let mut xinput_loaded = false;
    let root_exe = root.join("tequila.exe");
    for name in if compat { ROOT_PROXIES } else { &["winmm.dll"] } {
        let proxy = root.join(name);
        if !proxy.is_file() || program.join(name).is_file() {
            continue;
        }
        let _path_guard = if compat_path { Some(host_name::apply_path(&root_exe)) } else { None };
        match load_library_handle(&proxy, compat) {
            Ok(handle) => {
                tracing::info!(path = %proxy.display(), "mods: classic root proxy beside tequila.exe loaded");
                loaded.push((*name).to_owned());
                // (Others than VISE ship a proxy of this name.)
                if name.eq_ignore_ascii_case("xinput1_4.dll") {
                    let image = std::fs::read(&proxy).unwrap_or_default();
                    xinput_loaded = is_vise_proxy(exports_vise(handle), &image, root.join("vise_core.dll").is_file());
                }
            }
            Err(code) => {
                let meaning = error_meaning(code).unwrap_or("Windows says no more");
                tracing::warn!(path = %proxy.display(), error = code, "mods: classic root proxy beside tequila.exe failed to load: {meaning}");
            }
        }
    }
    (loaded, xinput_loaded)
}

/// Whether a loaded library has an entry only VISE has.
#[cfg(windows)]
fn exports_vise(module: *mut std::ffi::c_void) -> bool {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    [c"vise_core_set_game_image", c"vise_core_bootstrap"].iter().any(|name| {
        // SAFETY: a module this process holds and a NUL-terminated name; the entry is not called.
        unsafe { GetProcAddress(module, name.as_ptr().cast()) }.is_some()
    })
}

#[cfg(not(windows))]
fn exports_vise(_module: *mut std::ffi::c_void) -> bool {
    false
}

/// Whether a root `xinput1_4.dll` is VISE's: it has VISE's entries (`exports`), its `image` names `vise_core.dll`, or that lies beside it.
fn is_vise_proxy(exports: bool, image: &[u8], core_beside: bool) -> bool {
    if exports || core_beside {
        return true;
    }
    let image = image.to_ascii_lowercase();
    let wide: Vec<u8> = "vise_core.dll".encode_utf16().flat_map(u16::to_le_bytes).collect();
    [b"vise_core.dll".as_slice(), &wide].iter().any(|marker| memchr::memmem::find(&image, marker).is_some())
}

const FMP_FILES: [&str; 2] = ["sixm_host.dll", "sixm.dll"];

fn fmp_library(path: &Path) -> bool {
    path.file_name().is_some_and(|s| FMP_FILES.iter().any(|name| s.eq_ignore_ascii_case(name)))
}

// Select one complete pair using the same folder priority as the normal loader.
fn fmp_pair_dir(dirs: &[PathBuf]) -> Option<PathBuf> {
    let first = |file: &str| dirs.iter().find(|dir| dir.join(file).is_file());
    let host = first("sixm_host.dll")?;
    (first("sixm.dll")? == host).then(|| host.clone())
}

fn fmp_files(dir: &Path) -> Vec<PathBuf> {
    FMP_FILES.map(|name| dir.join(name)).to_vec()
}

struct HostTrace {
    path: PathBuf,
    start: u64,
    prefix: Vec<u8>,
}

impl HostTrace {
    fn before(path: PathBuf) -> Self {
        use std::io::Read;
        let mut prefix = Vec::new();
        let start = std::fs::File::open(&path).ok().map_or(0, |file| {
            let len = file.metadata().map_or(0, |m| m.len());
            let _ = file.take(len.min(48)).read_to_end(&mut prefix);
            len
        });
        Self { path, start, prefix }
    }

    fn poll(&mut self) -> std::io::Result<bool> {
        Ok(fmp_result(&self.read()?))
    }

    /// What the host has logged since this launch began.
    fn read(&mut self) -> std::io::Result<String> {
        use std::io::{Read, Seek, SeekFrom};
        let mut file = std::fs::File::open(&self.path)?;
        if self.start != 0 {
            // Some host builds replace the last run's log, others append to it.
            let mut prefix = [0u8; 48];
            if file.metadata()?.len() < self.start ||
                (!self.prefix.is_empty() && (file.read_exact(&mut prefix[..self.prefix.len()]).is_err()
                || prefix[..self.prefix.len()] != self.prefix[..])) {
                self.start = 0;
            }
        }
        file.seek(SeekFrom::Start(self.start))?;
        let mut bytes = Vec::new();
        file.take(256 * 1024).read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

fn fmp_result(log: &str) -> bool {
    ["host: installed", "host: not installed", "host: existing mod API", "mods: first tick"]
        .iter().any(|needle| log.contains(needle))
}

// FasterMP's DLL starts a worker. Give it time to find the original dimensions
// while they are still visible. Only new output of this launch counts.
fn wait_for_fmp(log: &mut HostTrace, budget: std::time::Duration) -> bool {
    let start = std::time::Instant::now();
    loop {
        if log.poll().unwrap_or(false) { return true; }
        let left = budget.saturating_sub(start.elapsed());
        if left.is_zero() { return false; }
        std::thread::sleep(left.min(std::time::Duration::from_millis(25)));
    }
}

fn classic_window(base: usize, original_size_of_image: u32, original_entry_rva: u32) -> Option<PeSizeRestore> {
    let mut restore = None;
    let mapped_size = mapped_image_size(base).and_then(|s| u32::try_from(s).ok());
    match patch_pe_header_compat(base, original_size_of_image, original_entry_rva) {
        Ok(()) => {
            if let Some(mapped_size) = mapped_size.filter(|&s| s > original_size_of_image) {
                restore = Some(PeSizeRestore { base, mapped_size });
            }
            tracing::info!(
                size_of_image = format_args!("{original_size_of_image:#x}"),
                entry_rva = format_args!("{original_entry_rva:#x}"),
                "mods: classic PE header compat active (SizeOfImage & AddressOfEntryPoint restored for mod scanners; LARP_MOD_PE_COMPAT=0 disables)"
            );
        }
        Err(why) => tracing::warn!(error = %why, "mods: classic PE header compat skipped"),
    }
    restore
}

/// Whether the host knows Tequila Native: it then names `tequila_native.dll` (UTF-16) and, in that process, wants the header as
/// mapped (`SizeOfImage` above the title's). Older hosts want the title's own size. `false` if the file cannot be read.
fn native_aware_host(host: &Path) -> bool {
    let name: Vec<u8> = "tequila_native.dll".encode_utf16().flat_map(u16::to_le_bytes).collect();
    std::fs::read(host).is_ok_and(|bytes| bytes.windows(name.len()).any(|part| part == name))
}

/// When the classic header goes in around the FasterMP pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FmpHeader {
    /// Compatibility is off.
    AsMapped,
    BeforeLoad,
    /// Once a Native-aware host has checked the mapped header. Its client wants the title's size, and starts after that check.
    AfterHostCheck,
}

fn fmp_header(compat: bool, native_process: bool, host: &Path) -> FmpHeader {
    if !compat {
        FmpHeader::AsMapped
    } else if native_process && native_aware_host(host) {
        FmpHeader::AfterHostCheck
    } else {
        FmpHeader::BeforeLoad
    }
}

/// Puts the classic header in when the host says it has found the title image, and returns at the host's result.
/// The host starts its client some tens of ms after that line, so the log is read every 2 ms.
fn watch_fmp<G>(log: &mut HostTrace, budget: std::time::Duration, cancel: &AtomicBool, window: impl FnOnce() -> G) -> (Option<G>, bool) {
    let start = std::time::Instant::now();
    let mut window = Some(window);
    let mut guard = None;
    loop {
        let text = log.read().unwrap_or_default();
        if text.contains("host: executable title image found")
            && !text.contains("host: not installed")
            && let Some(window) = window.take()
        {
            guard = Some(window());
        }
        if fmp_result(&text) {
            return (guard, true);
        }
        if cancel.load(Ordering::Acquire) || start.elapsed() >= budget {
            return (guard, false);
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// Loads the pair with the header as `header` says, and waits for the host before anything else is loaded.
/// What `window` returns is dropped, which undoes it, when the wait ends.
fn run_fmp<G: Send>(
    header: FmpHeader,
    log: &mut HostTrace,
    budget: std::time::Duration,
    window: impl FnOnce() -> G + Send,
    load: impl FnOnce() -> Vec<String>,
) -> Vec<String> {
    let start = std::time::Instant::now();
    let done = |result_seen: bool| {
        tracing::info!(result_seen, elapsed_ms = start.elapsed().as_millis() as u64,
            "FasterMP: initial host wait complete, loading remaining mods");
    };
    if header != FmpHeader::AfterHostCheck {
        let _window = (header == FmpHeader::BeforeLoad).then(window);
        let loaded = load();
        if fastermp_pair(&loaded) {
            done(wait_for_fmp(log, budget));
        }
        return loaded;
    }
    tracing::info!("FasterMP: Native-aware host, classic PE header held back until it has checked the mapped one");
    let cancel = AtomicBool::new(false);
    let running = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        // Already running before the loads: the host can answer while the client is still loading.
        let watcher = scope.spawn(|| {
            running.wait();
            watch_fmp(log, budget, &cancel, window)
        });
        running.wait();
        let loaded = load();
        let pair = fastermp_pair(&loaded);
        if !pair {
            cancel.store(true, Ordering::Release);
        }
        if let Ok((_window, result_seen)) = watcher.join()
            && pair
        {
            done(result_seen);
        }
        loaded
    })
}

// The standalone host needs the original title dimensions until its own worker
// has identified the game (a Native-aware one checks the mapped header first, see
// [`fmp_header`]). Tequila's regular proxy / plugin loading follows it.
fn load_fmp_pair(dir: &Path, mut load: impl FnMut(&Path) -> Result<(), u32>) -> Vec<String> {
    let mut loaded = Vec::new();
    for file in fmp_files(dir) {
        match load(&file) {
            Ok(()) => {
                loaded.push(file.file_name().unwrap().to_string_lossy().into_owned());
                report(ModEvent::Loaded(file));
            }
            Err(code) => report(ModEvent::Failed(file, code)),
        }
    }
    loaded
}

// Use the host's supported SIXM_CLIENT_DLL setting for its v4 client entry.
// The real mods directory stays untouched. This is a separate Tequila-owned
// runtime component, like the other components built under forward/.
#[cfg(windows)]
fn stage_fmp_adapter(runtime: &Path) -> std::io::Result<PathBuf> {
    use std::fs;
    use std::io::{Error, ErrorKind, Write};
    const BYTES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/tequila_fmp.dll"));
    let folder = runtime.join("tequila-fmp-v7").join(blake3::hash(BYTES).to_hex().as_str());
    fs::create_dir_all(&folder)?;
    let path = folder.join("sixm.dll");
    match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(mut f) => f.write_all(BYTES)?,
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    if !fs::symlink_metadata(&path)?.is_file() || fs::read(&path)? != BYTES
        || folder.join("sixm-mods").exists()
    {
        return Err(Error::new(ErrorKind::InvalidData, "unexpected Tequila adapter contents"));
    }
    Ok(path)
}

#[cfg(windows)]
fn prepare_fmp_adapter(dir: &Path) -> std::io::Result<()> {
    // (A restart from the menu hands on what the run before set here. Whatever stops the adapter below, the host gets its own client.)
    // SAFETY: Windows process only, before loading either library.
    unsafe {
        std::env::remove_var("TEQUILA_FMP_V7_WORLD");
        std::env::set_var("SIXM_CLIENT_DLL", dir.join("sixm.dll"));
    }
    // The host scans sixm-mods relative to its client. Leave non-standard
    // setups and other ABI versions on the normal loader.
    if dir.join("sixm-mods").exists() || dir.join("larp_freemode.dll").is_file()
        || std::env::var("TEQUILA_FMP_ADAPTER").as_deref() == Ok("0")
    {
        tracing::info!("FasterMP V7: using the original mod layout without the adapter");
        return Ok(());
    }
    let stock = std::fs::read(dir.join("sixm_host.dll"))?;
    if blake3::hash(&stock).to_hex().as_str() != "35ab68a47e3a97802b072de17e6952c196e5891840bac20acdc86d61c40b0a7b" {
        tracing::warn!("FasterMP V7: different host, using its own scheduling");
        return Ok(());
    }
    let client=std::fs::read(dir.join("sixm.dll"))?;
    if blake3::hash(&client).to_hex().as_str()!="96bd627669a6280e3e0efd6cd78f9a62af778d8eb73454d6b64c9c11589501be" {
        tracing::warn!("FasterMP V7: unknown client, keeping the stock scheduler");
        return Ok(());
    }
    let exe = std::env::current_exe()?;
    let root = exe.parent().ok_or_else(|| std::io::Error::other("missing runtime directory"))?;
    let adapter = stage_fmp_adapter(root)?;
    // SAFETY: Windows process only, before loading either library.
    unsafe {
        std::env::set_var("TEQUILA_FMP_V7_WORLD", "loading");
        std::env::set_var("SIXM_CLIENT_DLL", &adapter);
    }
    tracing::info!("FasterMP V7: Tequila client adapter selected for stock SixM host");
    Ok(())
}


fn start_fmp(dir: &Path, compat: bool, base: usize, size: u32, entry: u32) -> Vec<String> {
    #[cfg(windows)]
    {
        if let Err(e) = prepare_fmp_adapter(dir) {
            tracing::warn!(error = %e, "FasterMP V7: adapter unavailable, using normal host");
        }
        let ready = crate::system::program::mod_tls_ready();
        tracing::info!(ready, "FasterMP: Native TLS slot zero");
    }
    let path = std::env::var_os("SIXM_HOST_LOG").map(PathBuf::from).unwrap_or_else(|| dir.join("sixm-host.log"));
    let mut log = HostTrace::before(path);
    let patch = base != 0 && compat && should_patch_pe_compat(std::env::var("LARP_MOD_PE_COMPAT").ok().as_deref(), false);
    let header = fmp_header(patch, module_loaded("tequila_native.dll"), &dir.join("sixm_host.dll"));
    run_fmp(
        header,
        &mut log,
        std::time::Duration::from_secs(12),
        || classic_window(base, size, entry),
        || load_fmp_pair(dir, |p| load_library_ex(p, compat)),
    )
}

pub(crate) fn kerosene_menu() -> bool {
    profiles::default_kerosene_key() && (LOADED.get().is_some_and(|mods| has_kerosene(&mods.mods)) || module_loaded("Kerosene.asi"))
}

/// The mods that would change the game's texture files if it started now, as far as that is known without loading any: what
/// [`crate::engine::gdeflate_mod_guard`] finds once it runs. Empty: none.
pub(crate) fn of_textures(game: &Path) -> Vec<String> {
    let program = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_owned()));
    let root = program.as_deref().and_then(tequilas);
    let named = std::env::var_os("LARP_MODS_DIR").filter(|value| !value.is_empty()).map(PathBuf::from);
    let dirs = dirs_of(named.clone(), program.as_deref());
    let on = !larp_modman::env_off() && !dirs.iter().any(|dir| larp_modman::is_all_off(dir));
    // (VISE loads what is in its own folder whether or not mods are off.)
    let plugins = [root, program.as_deref()].into_iter().flatten().map(|dir| dir.join("plugins"));
    let folders = plugins.chain(dirs.iter().filter(|_| on).cloned());
    // (The plugin stands by without texture files. VISE may read them with mods off too.)
    let beside = [root, program.as_deref()].into_iter().flatten().flat_map(|dir| [dir.join("mods/textures"), dir.join("packages")]);
    let textures: Vec<PathBuf> = beside.chain(named).collect();
    let mut found = of_textures_in(folders, &textures);
    if let Some(root) = root.filter(|_| on && compat_enabled() && !std::env::var("LARP_MOD_OVERLAYS").is_ok_and(|v| asks_off(&v))) {
        found.extend(overlays::texture_files(root, game));
    }
    found
}

/// The texture plugins in `folders`, if any of the `textures` folders holds a file for them.
fn of_textures_in(folders: impl Iterator<Item = PathBuf>, textures: &[PathBuf]) -> Vec<String> {
    let plugins: Vec<PathBuf> = folders.map(|dir| dir.join("vise-textures.asi")).filter(|file| file.is_file()).collect();
    if plugins.is_empty() || !has_dgtex_files(textures) {
        return Vec::new();
    }
    plugins.iter().map(|file| file.display().to_string()).collect()
}

/// Whether there is a `.dgtex` file below any of `roots`. Like the scan in `system/files/dgtex.rs`, it passes over links and names that start with a dot.
fn has_dgtex_files(roots: &[PathBuf]) -> bool {
    use std::os::windows::fs::MetadataExt;
    let mut pending = roots.to_vec();
    while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(dir) else { continue };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if meta.file_attributes() & 0x400 != 0 || entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if meta.is_dir() {
                pending.push(entry.path());
            } else if meta.is_file() && entry.path().extension().is_some_and(|e| e.eq_ignore_ascii_case("dgtex")) {
                return true;
            }
        }
    }
    false
}

pub(crate) fn module_loaded(name: &str) -> bool {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: NUL terminated basename, no handle ownership.
    !unsafe { GetModuleHandleW(wide.as_ptr()) }.is_null()
}

fn has_kerosene(mods: &[String]) -> bool {
    mods.iter().any(|n| n.eq_ignore_ascii_case("Kerosene.asi"))
}

fn fastermp_pair(loaded: &[String]) -> bool {
    FMP_FILES.iter().all(|wanted| {
        loaded.iter().any(|name| name.eq_ignore_ascii_case(wanted))
    })
}

#[test]
fn fastermp_requires_both_libraries() {
    assert!(!fastermp_pair(&[]));
    assert!(!fastermp_pair(&["sixm.dll".into()]));
    assert!(!fastermp_pair(&["sixm_host.dll".into(), "other.dll".into()]));
    assert!(fastermp_pair(&["SixM.dll".into(), "SIXM_HOST.DLL".into()]));
}

/// Loads classic root proxies beside `tequila.exe`, hands off to VISE if present (or enables
/// classic PE header compat otherwise), and loads the `.dll` and `.asi` mods ([`dirs_of`],
/// [`load_folders`]) unless `LARP_NO_MODS=1`.
pub(crate) fn load_mods(original_size_of_image: u32, original_entry_rva: u32) -> (vicehook::Pending, bbc::Pending) {
    let program = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_owned()));
    let root_dir = program.as_deref().and_then(tequilas).map(Path::to_owned);
    let folder = |variable: &str| std::env::var_os(variable).filter(|value| !value.is_empty()).map(PathBuf::from);
    let dirs = dirs_of(folder("LARP_MODS_DIR").map(absolute_dir), program.as_deref());
    if larp_modman::env_off() {
        tracing::info!("mods: off (LARP_NO_MODS=1)");
        return Default::default();
    }
    if let Some(dir) = dirs.iter().find(|dir| larp_modman::is_all_off(dir)) {
        report(ModEvent::Off(dir.join(larp_modman::OFF_MARKER)));
        // (VISE and its own plugins are there all the same.)
        title_size::hold(process_base(), original_size_of_image, title_size::wanted());
        return Default::default();
    }
    let pair_dir = folder("TEQUILA_FMP_PAIR").filter(|p| {
        fmp_pair_dir(&dirs).is_some_and(|d| std::path::absolute(d).ok().as_ref() == Some(p))
    });
    let compat = compat_enabled();
    let compat_path = compat && compat_path_enabled() && host_name::configured().is_none();
    if compat {
        for dir in root_dir.iter().chain(&dirs) {
            add_dll_dir(dir);
        }
    }
    if let Some(root) = root_dir.as_deref() {
        for problem in installed::conflicts(root) {
            tracing::warn!("mods: {problem}");
        }
    }
    let base = process_base();
    // (Before anything of others' is loaded: the host gets the program as it is.)
    let folders: Vec<&Path> = program.as_deref().into_iter().chain(root_dir.as_deref()).collect();
    modhost_bridge::init(&folders, base, original_size_of_image);
    let job_code = job_code::Before::read(base);
    let title_watch = compat && title_watch::enabled();
    // (Before `LARP_HOST_NAME`: the host is told the game's path in `LARP_GAME_EXE`.)
    let initial = pair_dir.as_deref().map_or_else(Vec::new, |dir| {
        start_fmp(dir, compat, base, original_size_of_image, original_entry_rva)
    });
    let early_pair = pair_dir.as_ref().map(|_| initial.len());
    // After the pair: a Native-aware host checks the mapped size first.
    if title_size::hold(base, original_size_of_image, title_size::wanted()) {
        // The mapped import directory lies above the title's size. Mods find the original's inside it.
        prepare_gameinput_once();
    }
    // The size the header says now, before the compatibility header changes it for a while.
    let mapped_size = (base != 0).then(|| mapped_image_size(base)).flatten().map_or(0, |size| size as u32);
    let _name = host_name::apply();
    let mut homestead = homestead::layout(program.as_deref(), &dirs).filter(|_| compat);
    if homestead.is_some() && std::env::var("TEQUILA_HOMESTEAD_START").is_ok_and(|v| asks_off(&v)) {
        tracing::info!("mods: Homestead is loaded in its turn, and nobody waits for it (TEQUILA_HOMESTEAD_START=0)");
        homestead = None;
    }
    if let Some(layout) = homestead {
        tracing::info!(
            ?layout,
            "mods: Homestead goes first, whatever load-order.txt says (the file stays as it is), and the other mods wait until it has found the game, 3 s at \
             most; TEQUILA_HOMESTEAD_START=0 turns this off"
        );
    }
    let bridge = homestead == Some(homestead::Layout::Bridge);
    let compat_path = compat_path && !bridge;
    let (proxies, vise_proxy_loaded) = match program.as_deref() {
        Some(prog) => load_root_proxies(prog, compat, compat_path),
        None => (Vec::new(), false),
    };
    let mut paths: Vec<PathBuf> = pair_dir.iter().flat_map(|dir| initial.iter().map(|name| dir.join(name))).collect();
    let mut loaded = Loaded { proxies, mods: initial };
    let there: Vec<String> = dirs.iter().filter(|dir| dir.is_dir()).map(|dir| dir.display().to_string()).collect();
    tracing::info!("mods: folders read: {}", if there.is_empty() { "none is there".to_owned() } else { there.join(", ") });

    let has_mod_files = compat && dirs.iter().any(|dir| larp_modman::mod_files(dir).is_ok_and(|f| f.iter().any(|p| early_pair.is_none() || !fmp_library(p))));
    let vise_present = if bridge {
        // (The loader in the mods folder starts it. Ours would be a second host.)
        true
    } else if compat && base != 0 {
        vise_handoff(base, root_dir.as_deref(), vise_proxy_loaded)
    } else {
        vise_proxy_loaded
    };
    let mut _pe_size_guard = if has_mod_files && base != 0 && should_patch_pe_compat(std::env::var("LARP_MOD_PE_COMPAT").ok().as_deref().or(bridge.then_some("1")), vise_present) {
        classic_window(base, original_size_of_image, original_entry_rva)
    } else { None };

    let root_exe = root_dir.as_deref().map(|root| root.join("tequila.exe"));
    let mut start = homestead.and_then(|_| homestead::home(&dirs)).map(|dir| homestead::Start::before(dir));
    let mut bbc = bbc::Pending::default();
    let load_one = |path: &Path| -> Result<(), u32> {
        let outside_native = match (program.as_deref(), path.parent()) {
            (Some(prog), Some(parent)) => !parent.starts_with(prog),
            _ => false,
        };
        let _path_guard = if compat_path && outside_native {
            root_exe.as_deref().map(host_name::apply_path)
        } else {
            None
        };
        let name = file_name(path);
        if name.eq_ignore_ascii_case("ViceHook.dll") && module_loaded("ViceHook.dll") {
            tracing::warn!(path = %path.display(), "mods: a ViceHook.dll is in the process already");
        } else if loaded.proxies.iter().any(|proxy| proxy.eq_ignore_ascii_case(&name)) {
            tracing::warn!(path = %path.display(), "mods: a proxy of this name is loaded from Tequila's folder already");
        }
        let watch = title_watch::before(path, title_watch);
        let result = load_library_handle(path, compat).map(|handle| {
            if compat && (has_ext(path, "dll") || has_ext(path, "asi")) {
                // SAFETY: this is the handle we just loaded and keep until process exit.
                unsafe { bbc.consider(handle, path) };
            }
        });
        if let Some(watch) = watch {
            // SAFETY: the title's mapping, and a mod that stays loaded until the process ends.
            unsafe { watch.after(path, result.is_ok(), base, mapped_size) };
        }
        if homestead::is(path)
            && let Some(start) = start.take()
        {
            // (As it was before: what it does on its own thread it does without this.)
            drop(_path_guard);
            if result.is_ok() {
                start.wait();
            }
            if bridge {
                // (The header is for Homestead only: VISE and what builds on it want the program as it is mapped.)
                drop(_pe_size_guard.take());
            }
        }
        // (A library that failed to load may have written before it failed.)
        for conflict in larp_loader::hook_guard::verify_recorded(&name) {
            tracing::warn!(
                site = format_args!("{:#x}", conflict.site),
                previous_owner = %conflict.prev_owner,
                mod_name = %conflict.new_owner,
                kind = ?conflict.kind,
                before = format_args!("{:02x?}", &conflict.before[..conflict.len]),
                after = format_args!("{:02x?}", &conflict.after[..conflict.len]),
                "mods: an inline hook was written over"
            );
        }
        result
    };
    let mut pending = vicehook::Pending::new(
        compat && (vise_present || module_loaded("vise_core.dll")), program.as_deref(), root_dir.as_deref(), compat_path,
    );
    load_from(&mut pending, &dirs, homestead.is_some(), early_pair, load_one, |event| {
        if let ModEvent::Loaded(path) | ModEvent::LeftToHost { asi: path, .. } = &event {
            if let Some(name) = path.file_name() {
                let name = name.to_string_lossy();
                if is_external_input_mod_name(&name) && !truekeys::is_its_name(&name) {
                    tequila_input::note_external_input_mod(&name);
                }
                loaded.mods.push(name.into_owned());
                paths.push(path.clone());
            }
        }
        if let ModEvent::Loaded(path) = &event
            && path.file_name().is_some_and(|name| tequila_input::DUALSENSE_MOD.iter().any(|known| name.eq_ignore_ascii_case(known)))
        {
            tequila_input::defer_haptics_to_mod();
        }
        report(event);
    });
    drop(_pe_size_guard);
    let later: Vec<PathBuf> = pending.deferred().map(Path::to_owned).collect();
    // (TrueKeys 0.6.3 loads later too, but it is one known file, which can be looked through now.)
    paths.extend(truekeys_mod::deferred().map(Path::to_owned));
    // (Those beside this program Windows has loaded: see `load_root_proxies`.)
    let beside = |name: &&&str| program.as_deref().is_some_and(|dir| dir.join(name).is_file()) && module_loaded(name);
    let may_load_others: Vec<String> = loaded.proxies.iter().cloned().chain(ROOT_PROXIES.iter().filter(beside).map(|name| (*name).to_owned())).collect();
    let waiting = later.iter().map(PathBuf::as_path).chain(truekeys_mod::deferred()).map(file_name);
    let all: Vec<String> = loaded.proxies.iter().chain(&loaded.mods).cloned().chain(waiting).collect();
    ANY_LOADED.store(!all.is_empty() || !may_load_others.is_empty(), Ordering::Release);
    if !all.is_empty() {
        let said = |name: &str| std::env::var(name).ok();
        let keep = said("LARP_MODS_KEEP_JOB_HOOKS");
        // Where VISE's own files and its plugins lie. (The Bridge's are somewhere else, so nobody looks through those.)
        let mut vise_dirs: Vec<PathBuf> = Vec::new();
        if !bridge {
            for dir in root_dir.iter().flat_map(|root| [root.clone(), root.join(NATIVE)]).chain(program.clone()) {
                if !vise_dirs.contains(&dir) {
                    vise_dirs.push(dir);
                }
            }
        }
        let vise = (vise_present || module_loaded("vise_core.dll")).then_some(&vise_dirs[..]);
        let clashes = job_clashes(&may_load_others, vise, job_code.as_ref(), &paths, &later);
        let off = job_hooks_off(said, keep.as_deref(), said("LARP_MODS_DISABLE_JOB_HOOKS").as_deref(), !clashes.is_empty());
        if !off.is_empty() {
            tracing::info!(mods = ?all, disabled = ?off, why = ?clashes,
                "mods: CPU job hooks disabled for compatibility. Set LARP_MODS_KEEP_JOB_HOOKS=1 to keep them");
        } else if clashes.is_empty() {
            tracing::info!(mods = ?all, "mods: CPU job hooks kept, no mod has to do with that code. Set LARP_MODS_KEEP_JOB_HOOKS=0 to turn them off");
        } else if keep.as_deref().is_some_and(asks_on) {
            tracing::info!(mods = ?all, "mods: CPU job hooks kept (LARP_MODS_KEEP_JOB_HOOKS=1)");
        }
        for name in off {
            // SAFETY: Windows guards its environment block; the switches are read later, when our changes go in.
            unsafe { std::env::set_var(name, "0") };
        }
    }
    if fastermp_pair(&loaded.mods) {
        tequila_input::use_fastermp_keys();
        tracing::info!("FasterMP: both DLLs loaded, F8/F9 reserved for FasterMP during gameplay");
    }
    if has_kerosene(&loaded.mods) || module_loaded("Kerosene.asi") {
        tracing::info!("mods: leaving F4 available for Kerosene during gameplay");
    }
    let _ = LOADED.set(loaded);
    (pending, bbc)
}

/// Stops the optional mod host; without one this does nothing. For the program's ordinary end.
#[allow(dead_code)] // The ending of the program does not call it yet.
pub(crate) fn shutdown_modhost() {
    modhost_bridge::shutdown();
}

/// To an error while the game starts: what of others' was loaded before it, if anything. (It need not be behind it.)
pub fn blamed(why: String) -> String {
    let loaded = LOADED.get();
    let plugins = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("plugins")));
    let plugins = plugins.map_or_else(Vec::new, |dir| others_plugins(&dir, loaded.map_or(&[], |loaded| &loaded.mods), module_loaded));
    let why = match loaded {
        Some(loaded) => with_mods(why, loaded),
        None => why,
    };
    with_plugins(why, &plugins)
}

/// The files of `dir` that are in this process (`there`) and that none of our loaders brought: VISE, where it lies beside this program, loads what is in
/// `native\plugins` by itself, also when our mods are off. Without those that come with VISE (`vise-luau.asi`), as the game starts with them.
fn others_plugins(dir: &Path, ours: &[String], there: impl Fn(&str) -> bool) -> Vec<String> {
    let mut names: Vec<String> = larp_modman::mod_files(dir).unwrap_or_default().iter().map(|path| file_name(path)).collect();
    names.retain(|name| !name.to_ascii_lowercase().starts_with("vise") && !ours.iter().any(|mine| mine.eq_ignore_ascii_case(name)) && there(name));
    names.sort_unstable();
    names
}

/// What [`larp_loader::DetourError::OtherCode`] says: somebody was at that place of the game's program before us.
const CHANGED_BEFORE: &str = "is not the code the hook was written for";

/// With such a plugin no start works until it is out of there, so that is what the player reads first.
fn with_plugins(why: String, plugins: &[String]) -> String {
    if plugins.is_empty() || !why.contains(CHANGED_BEFORE) {
        return why;
    }
    format!(
        "what lies in native\\plugins ({}) has probably changed the game's code first. Turn it off on the launcher's Mods page or move it out of there, and \
         start again. An .asi that does not need VISE belongs in the mods folder beside tequila.exe. What failed: {why}",
        plugins.join(", ")
    )
}

fn with_mods(why: String, loaded: &Loaded) -> String {
    let kinds = [("root proxies", &loaded.proxies), ("mods", &loaded.mods)];
    let named: Vec<String> = kinds.iter().filter(|(_, names)| !names.is_empty()).map(|(kind, names)| format!("{kind}: {}", names.join(", "))).collect();
    if named.is_empty() { why } else { format!("{why}. Loaded before failure ({})", named.join("; ")) }
}

/// Our changes that clash with most `.asi` mods. (Of Tequila's list `LARP_PHASE_AWARE_SPIN` is missing: there is no such change here.)
const JOB_HOOKS: &[&str] = &["LARP_JOB_FUTEX", "LARP_PC_JOB_LOOK", "LARP_TTAS_SPINFIX", "LARP_JOIN_WAKE", "LARP_JOINWAKE_5DF640", "LARP_SYSDEP_LINKED_RECHECK"];

/// Those that act only through another: to ask for the first keeps the second.
const JOB_HOOK_PARENTS: &[(&str, &str)] = &[("LARP_JOINWAKE_5DF640", "LARP_JOIN_WAKE")];

/// Which [`JOB_HOOKS`] a list names, with or without their `LARP_`, in any case. `None`: all of them (no list, an empty one, or `all`).
fn named_job_hooks(list: Option<&str>) -> Option<Vec<&'static str>> {
    let list = list.map(str::trim).filter(|l| !l.is_empty() && !l.eq_ignore_ascii_case("all"))?;
    let mut named = Vec::new();
    for item in list.split(',').map(str::trim).filter(|i| !i.is_empty()) {
        let bare = item.get(..5).filter(|p| p.eq_ignore_ascii_case("LARP_")).map_or(item, |_| &item[5..]);
        match JOB_HOOKS.iter().copied().find(|key| key[5..].eq_ignore_ascii_case(bare)) {
            Some(key) if !named.contains(&key) => named.push(key),
            Some(_) => {}
            None => tracing::warn!("mods: LARP_MODS_DISABLE_JOB_HOOKS names {item}, which is none of {}", JOB_HOOKS.join(", ")),
        }
    }
    Some(named)
}

fn asks_off(value: &str) -> bool {
    matches!(value.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")
}

fn asks_on(value: &str) -> bool {
    matches!(value.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")
}

/// Why [`JOB_HOOKS`] cannot stay with what was loaded; empty: they can. `paths`: the mods' files. `code`: the program as it was before them. `later`:
/// what waits for ViceHook and loads once ours are in. `vise`: the folders of VISE, if it is there.
fn job_clashes(proxies: &[String], vise: Option<&[PathBuf]>, code: Option<&job_code::Before>, paths: &[PathBuf], later: &[PathBuf]) -> Vec<String> {
    // (What these load in their turn is not known here.)
    let vises = |name: &str| name.eq_ignore_ascii_case(job_code::VISE_PROXY) && vise.is_some_and(job_code::vise_starts_from);
    let mut why: Vec<String> = proxies.iter().filter(|name| !vises(name)).map(|name| format!("{name} in Tequila's folder may load others")).collect();
    why.extend(later.iter().map(|path| format!("{} loads after them, with ViceHook", file_name(path))));
    let Some(code) = code else {
        why.extend(vise.map(|_| "VISE loads plugins of its own".to_owned()));
        why.push("the game's program could not be compared".into());
        return why;
    };
    why.extend(vise.into_iter().flat_map(|dirs| code.vise(dirs)));
    why.extend(code.changed().map(|rva| format!("the engine's code for its jobs was changed (+{rva:#x})")));
    why.extend(paths.iter().filter_map(|path| code.clash(path)));
    why
}

/// Which of [`JOB_HOOKS`] are left out with the mods there are: none if nothing `clashes`, unless the player asks for it (`keep` 0, or a list in `only`).
fn job_hooks_off(value: impl Fn(&str) -> Option<String>, keep: Option<&str>, only: Option<&str>, clashes: bool) -> Vec<&'static str> {
    if keep.is_some_and(asks_off) {
        return quiet_job_hooks(value, None, None);
    }
    if !clashes && only.is_none_or(|list| list.trim().is_empty()) {
        return Vec::new();
    }
    quiet_job_hooks(value, keep, only)
}

/// Which of [`JOB_HOOKS`] are left out because of a mod: those the player did not set, unless all are kept (`keep`) or only some are to go
/// (`only`). `value` reads a switch.
fn quiet_job_hooks(value: impl Fn(&str) -> Option<String>, keep: Option<&str>, only: Option<&str>) -> Vec<&'static str> {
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
            Some(v) if asks_off(&v) => tracing::warn!("mods: {child} does nothing without {parent}, which is off"),
            Some(_) => {}
        }
    }
    let named = named_job_hooks(only);
    let goes = |key: &&'static str| given(key).is_none() && !needed.contains(key) && named.as_ref().is_none_or(|n| n.contains(key));
    JOB_HOOKS.iter().copied().filter(goes).collect()
}

/// Logs one mod event.
fn report(event: ModEvent) {
    match event {
        ModEvent::Loaded(dll) => {
            let name = file_stem(&dll);
            tracing::info!(mod_name = %name, path = %dll.display(), "mod loaded");
        }
        ModEvent::Failed(dll, code) => {
            let name = file_stem(&dll);
            let meaning = error_meaning(code).unwrap_or("Windows says no more");
            tracing::warn!(mod_name = %name, path = %dll.display(), error = code, "mod failed to load: {meaning}");
        }
        ModEvent::LeftToHost { asi, host } => {
            let name = file_stem(&asi);
            tracing::info!(mod_name = %name, path = %asi.display(), host = %host.display(), "mod left to its plugin host");
        }
        ModEvent::Disabled(dll) => {
            let name = file_stem(&dll);
            tracing::info!(mod_name = %name, path = %dll.display(), "mod skipped (disabled)");
        }
        ModEvent::Off(marker) => {
            tracing::info!(marker = %marker.display(), "mods: off");
        }
        ModEvent::Summary { loaded, failed, disabled } => {
            tracing::info!(loaded, failed, disabled, "mods summary");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{JOB_HOOKS, Loaded, ModEvent, dirs_of, error_meaning, job_clashes, job_hooks_off, load_folders, load_from, quiet_job_hooks, with_mods};
    use std::path::{Path, PathBuf};

    /// What [`super::of_textures_in`] reports with the plugin installed and these `files`, below a fresh folder called `name`.
    fn texture_plugins_with(name: &str, files: &[&str]) -> usize {
        let root = std::env::temp_dir().join(format!("tequila-textures-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for folder in ["plugins", "mods/textures/real-a", "mods/textures/real-b", "packages"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        for file in ["plugins/vise-textures.asi"].iter().chain(files) {
            let file = root.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, b"").unwrap();
        }
        let textures = [root.join("mods/textures"), root.join("packages")];
        let found = super::of_textures_in([root.join("plugins")].into_iter(), &textures);
        std::fs::remove_dir_all(&root).unwrap();
        found.len()
    }

    #[test]
    fn the_texture_plugin_without_texture_files_changes_nothing() {
        assert_eq!(texture_plugins_with("none", &["mods/textures/real-a/readme.txt"]), 0);
    }

    #[test]
    fn the_texture_plugin_counts_with_a_texture_file_in_mods() {
        assert_eq!(texture_plugins_with("mods", &["mods/textures/real-a/one.dgtex"]), 1);
    }

    #[test]
    fn the_texture_plugin_counts_with_a_texture_file_in_a_package() {
        assert_eq!(texture_plugins_with("package", &["packages/id/one.DGTEX"]), 1);
    }

    #[test]
    fn texture_files_in_hidden_folders_are_passed_over() {
        assert_eq!(texture_plugins_with("hidden", &["mods/textures/.disabled/one.dgtex", "packages/.disabled/two.dgtex"]), 0);
    }

    #[test]
    fn the_folders_are_tequilas_wherever_this_program_lies() {
        use super::detect_dir;
        assert_eq!(detect_dir(Path::new("root/native/mods")), Path::new("root/mods"));
        for kept in ["root/mods", "root/native/extra", "mine"] {
            assert_eq!(detect_dir(Path::new(kept)), Path::new(kept));
        }
        let below = dirs_of(None, Some(Path::new("root/bin/native")));
        assert_eq!(below, ["root/bin/mods", "root/bin/native/mods"].map(PathBuf::from));
        // Where `tequila.exe` would be: beside it is its own, once.
        let beside = dirs_of(Some("mine".into()), Some(Path::new("root/bin")));
        assert_eq!(beside, ["mine", "root/bin/mods"].map(PathBuf::from));
        assert!(dirs_of(None, None).is_empty());
    }

    #[test]
    fn what_lies_beside_tequila_is_found_from_the_folder_below_it() {
        let of = |program: &str, there: &[&str]| {
            let there: Vec<PathBuf> = there.iter().map(PathBuf::from).collect();
            super::beside_of(Path::new(program), "ultrawide", |dir| there.contains(&dir.to_owned()))
        };
        assert_eq!(of("bin/native", &[]), Path::new("bin/ultrawide"));
        assert_eq!(of("bin/native", &["bin/native/ultrawide"]), Path::new("bin/native/ultrawide"));
        assert_eq!(of("bin/native", &["bin/native/ultrawide", "bin/ultrawide"]), Path::new("bin/ultrawide"));
        assert_eq!(of("bin", &[]), Path::new("bin/ultrawide"));
    }

    #[test]
    fn a_mod_leaves_out_what_clashes_with_mods_and_no_more() {
        let env = |set: &'static [(&str, &str)]| move |name: &str| set.iter().find(|(key, _)| *key == name).map(|(_, value)| value.to_string());
        assert_eq!(quiet_job_hooks(env(&[]), None, None), JOB_HOOKS);
        for on in [" 1 ", "on", "True", "YES"] {
            assert!(quiet_job_hooks(env(&[]), Some(on), None).is_empty(), "{on}");
        }
        assert!(quiet_job_hooks(env(&[]), Some("1"), Some("all")).is_empty());
        assert!(quiet_job_hooks(env(&[]), Some("1"), Some("TTAS_SPINFIX")).is_empty());
        // One that the player set stays as it is set, and empty is not set.
        let off = quiet_job_hooks(env(&[("LARP_JOB_FUTEX", "1"), ("LARP_TTAS_SPINFIX", " ")]), None, None);
        assert!(!off.contains(&"LARP_JOB_FUTEX") && off.contains(&"LARP_TTAS_SPINFIX"));
        assert!(!quiet_job_hooks(env(&[("LARP_JOB_FUTEX", "0")]), None, None).contains(&"LARP_JOB_FUTEX"));
        // One that needs another keeps that too, unless the player says no.
        let off = quiet_job_hooks(env(&[("LARP_JOINWAKE_5DF640", "on")]), None, None);
        assert!(!off.contains(&"LARP_JOIN_WAKE") && !off.contains(&"LARP_JOINWAKE_5DF640") && off.len() == JOB_HOOKS.len() - 2);
        assert!(!quiet_job_hooks(env(&[("LARP_JOINWAKE_5DF640", "1"), ("LARP_JOIN_WAKE", "0")]), None, None).contains(&"LARP_JOIN_WAKE"));
        assert!(quiet_job_hooks(env(&[("LARP_JOINWAKE_5DF640", "off")]), None, None).contains(&"LARP_JOIN_WAKE"));
        // Only some.
        assert_eq!(quiet_job_hooks(env(&[]), None, Some(" ttas_spinfix , LARP_JOB_FUTEX,bogus,TTAS_SPINFIX ")), ["LARP_JOB_FUTEX", "LARP_TTAS_SPINFIX"]);
        assert_eq!(quiet_job_hooks(env(&[]), None, Some(" ALL ")), JOB_HOOKS);
        assert!(quiet_job_hooks(env(&[]), None, Some("bogus")).is_empty());
    }

    #[test]
    fn only_a_clash_or_the_player_turns_the_job_hooks_off() {
        let none = |_: &str| None;
        // A harmless mod.
        assert!(job_hooks_off(none, None, None, false).is_empty());
        assert!(job_hooks_off(none, Some("1"), None, false).is_empty());
        assert!(job_hooks_off(none, Some(" "), Some(" "), false).is_empty());
        // One that clashes.
        assert_eq!(job_hooks_off(none, None, None, true), JOB_HOOKS);
        assert!(job_hooks_off(none, Some("1"), None, true).is_empty());
        assert!(job_hooks_off(none, Some("on"), None, true).is_empty());
        // The player's word, whatever the mod.
        for clashes in [false, true] {
            assert_eq!(job_hooks_off(none, Some("0"), None, clashes), JOB_HOOKS);
            assert_eq!(job_hooks_off(none, Some(" off "), Some("TTAS_SPINFIX"), clashes), JOB_HOOKS);
            assert_eq!(job_hooks_off(none, None, Some("TTAS_SPINFIX"), clashes), ["LARP_TTAS_SPINFIX"]);
            assert_eq!(job_hooks_off(none, None, Some("all"), clashes), JOB_HOOKS);
            let futex = |name: &str| (name == "LARP_JOB_FUTEX").then(|| "1".to_owned());
            assert!(!job_hooks_off(futex, Some("0"), None, clashes).contains(&"LARP_JOB_FUTEX"));
        }
    }

    #[test]
    fn what_loads_others_or_cannot_be_compared_is_a_clash() {
        let why = job_clashes(&["winmm.dll".into()], Some(&[]), None, &[], &["mods/Map.asi".into(), "mods/xinput1_4.dll".into()]);
        assert_eq!(why.len(), 5, "{why:?}");
        assert!(why[0].contains("winmm.dll") && why[3].contains("VISE"));
        assert!(why[1].starts_with("Map.asi loads after") && why[2].starts_with("xinput1_4.dll loads after"));
    }

    /// The DLL that starts VISE loads nothing but VISE; another of that name may load anything.
    #[test]
    fn only_vises_own_proxy_is_none_that_may_load_others() {
        let folder = std::env::temp_dir().join(format!("tequila-vise-proxy-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let blames_proxy = |proxy: &[u8], vise: bool| {
            std::fs::write(folder.join("xinput1_4.dll"), proxy).unwrap();
            let dirs = [folder.clone()];
            let why = job_clashes(&["XInput1_4.dll".into()], vise.then_some(&dirs[..]), None, &[], &[]);
            why.iter().any(|why| why.starts_with("XInput1_4.dll"))
        };
        let found = [blames_proxy(b"MZ vise_core_bootstrap\0", true), blames_proxy(b"MZ LoadLibraryW\0", true), blames_proxy(b"MZ vise_core_bootstrap\0", false)];
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(found, [false, true, true]);
    }

    /// Every name in the list is one that something here reads.
    #[test]
    fn what_a_mod_leaves_out_is_there() {
        let read = [include_str!("engine/futex.rs"), include_str!("engine/joinwake.rs"), include_str!("engine/spins.rs"), include_str!("engine/jobs.rs")].concat();
        assert!(JOB_HOOKS.iter().all(|name| read.contains(&format!("var(\"{name}\")"))));
    }

    #[test]
    fn external_input_mod_names_match_case_insensitively() {
        for name in ["native_input.dll", "NATIVE_INPUT.DLL", "TrueKeys.dll", "truekey.dll", "TrueKeys.ASI", "truekey.asi", "Native-TrueKeys.dll", "native_truekeys.dll"] {
            assert!(super::is_external_input_mod_name(name), "expected {name} to match");
        }
        assert!(!super::is_external_input_mod_name("worldsmith.dll"));
    }

    #[test]
    fn gameinput_lookup_requires_the_exact_ordinal_and_an_aligned_in_image_slot() {
        use larp_pe::{ImportEntry, ImportModule, ImportSymbol};
        let lookup = |dll: &str, symbol, iat_slot_rva| {
            let entries = vec![ImportEntry { symbol, iat_slot_rva }];
            super::gameinput_rva(&[ImportModule { dll: dll.into(), entries }], 0x2000)
        };
        let ordinal = ImportSymbol::Ordinal(1);
        assert_eq!(lookup("GameInput.DLL", ordinal.clone(), 0x1ff8), Some(0x1ff8));
        assert_eq!(lookup("notgameinput.dll", ordinal.clone(), 0x1000), None);
        assert_eq!(lookup("gameinput.dll", ImportSymbol::Ordinal(2), 0x1000), None);
        assert_eq!(lookup("gameinput.dll", ImportSymbol::Name { hint: 1, name: "#1".into() }, 0x1000), None);
        for invalid in [0, 0x1001, 0x2000, 0xffff_fff8] {
            assert_eq!(lookup("gameinput.dll", ordinal.clone(), invalid), None);
        }
    }

    #[test]
    fn an_error_at_the_start_names_root_proxies_and_mods_apart() {
        let said = |proxies: &[&str], mods: &[&str]| {
            let [proxies, mods] = [proxies, mods].map(|names| names.iter().map(|name| name.to_string()).collect());
            with_mods("it is another at +1".into(), &Loaded { proxies, mods })
        };
        assert_eq!(said(&[], &[]), "it is another at +1");
        assert_eq!(said(&["xinput1_4.dll"], &["a.dll", "b.asi"]), "it is another at +1. Loaded before failure (root proxies: xinput1_4.dll; mods: a.dll, b.asi)");
        assert_eq!(said(&["xinput1_4.dll", "winmm.dll"], &[]), "it is another at +1. Loaded before failure (root proxies: xinput1_4.dll, winmm.dll)");
        assert_eq!(said(&[], &["a.dll"]), "it is another at +1. Loaded before failure (mods: a.dll)");
    }

    #[test]
    fn a_plugin_that_changed_the_code_first_is_named_first() {
        let folder = std::env::temp_dir().join(format!("tequila-others-plugins-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("Kerosene")).unwrap();
        for name in ["zebra.asi", "Kerosene.asi", "VISE-luau.asi", "both.asi", "idle.asi", "Kerosene.ini"] {
            std::fs::write(folder.join(name), "").unwrap();
        }
        // Not what comes with VISE, what our own loader brought, or what nobody loaded.
        let plugins = super::others_plugins(&folder, &["BOTH.asi".into()], |name| name != "idle.asi");
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(plugins, ["Kerosene.asi", "zebra.asi"]);
        assert!(super::others_plugins(&folder, &[], |_| true).is_empty(), "there is no such folder");

        let other = format!("the game's files, paths at +11348f0: {}", larp_loader::DetourError::OtherCode(0x1_4113_48F0));
        let said = super::with_plugins(other.clone(), &plugins);
        assert!(said.starts_with("what lies in native\\plugins (Kerosene.asi, zebra.asi) has probably changed the game's code first."), "{said}");
        assert!(said.ends_with(&format!("What failed: {other}")), "{said}");
        // Without one of them, and for whatever else keeps the game from starting, all is as it was.
        assert_eq!(super::with_plugins(other.clone(), &[]), other);
        assert_eq!(super::with_plugins("there is no render.pack".into(), &plugins), "there is no render.pack");
    }

    fn run(folders: Vec<Vec<&str>>, fail: &[&str]) -> Vec<ModEvent> {
        let folders = folders.into_iter().map(|f| (Vec::new(), f.into_iter().map(PathBuf::from).collect())).collect();
        let mut events = Vec::new();
        load_folders(
            folders, &mut Default::default(),
            |p| if fail.iter().any(|f| p.ends_with(f)) { Err(126) } else { Ok(()) },
            |e| events.push(e),
        );
        events
    }

    #[test]
    fn loads_dlls_and_asis_and_skips_duplicate_names() {
        let events = run(vec![vec!["a/menu.dll", "a/trainer.asi"], vec!["b/MENU.dll", "b/other.dll"]], &[]);
        assert_eq!(
            events,
            vec![
                ModEvent::Loaded("a/menu.dll".into()),
                ModEvent::Loaded("a/trainer.asi".into()),
                ModEvent::Loaded("b/other.dll".into()),
            ]
        );
    }

    #[test]
    fn asis_beside_vicehook_are_left_to_it_unless_it_fails() {
        let events = run(vec![vec!["m/x.asi", "m/ViceHook.dll"]], &[]);
        assert_eq!(
            events,
            vec![
                ModEvent::Loaded("m/ViceHook.dll".into()),
                ModEvent::LeftToHost { asi: "m/x.asi".into(), host: "m/ViceHook.dll".into() },
            ]
        );
        let events = run(vec![vec!["m/x.asi", "m/ViceHook.dll"]], &["ViceHook.dll"]);
        assert_eq!(
            events,
            vec![ModEvent::Failed("m/ViceHook.dll".into(), 126), ModEvent::Loaded("m/x.asi".into())]
        );
    }

    /// A temporary folder, removed when dropped.
    pub(super) struct Temp(pub(super) PathBuf);

    #[cfg(windows)]
    #[test]
    fn fastermp_v7_adapter_is_separate_and_never_replaces_files() {
        let temp = Temp::new("fmp-v7");
        let host = temp.write("mods/sixm_host.dll", "original host");
        let client = temp.write("mods/sixm.dll", "original client");
        let runtime = temp.0.join("native");
        let path = super::stage_fmp_adapter(&runtime).unwrap();
        assert_eq!(path, super::stage_fmp_adapter(&runtime).unwrap());
        assert!(path.starts_with(runtime.join("tequila-fmp-v7")));
        assert!(std::fs::read(&path).unwrap().starts_with(b"MZ"));
        std::fs::write(&path, "other file").unwrap();
        assert!(super::stage_fmp_adapter(&runtime).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"other file");
        assert_eq!(std::fs::read(&host).unwrap(), b"original host");
        assert_eq!(std::fs::read(&client).unwrap(), b"original client");
    }

    /// A restart from the menu inherits what the run before set for the adapter: a start without it must not go on with that.
    #[cfg(windows)]
    #[test]
    fn fastermp_v7_restart_without_the_adapter_forgets_the_run_before() {
        let temp = Temp::new("fmp-v7-restart");
        let client = temp.write("mods/sixm.dll", "original client");
        let dir = client.parent().unwrap();
        let again = || {
            // SAFETY: Windows only; no other test uses these two.
            unsafe {
                std::env::set_var("TEQUILA_FMP_V7_WORLD", "drawn");
                std::env::set_var("SIXM_CLIENT_DLL", "stale adapter");
            }
            let prepared = super::prepare_fmp_adapter(dir);
            assert!(std::env::var_os("TEQUILA_FMP_V7_WORLD").is_none());
            assert_eq!(std::env::var_os("SIXM_CLIENT_DLL").map(PathBuf::from).as_ref(), Some(&client));
            prepared
        };
        // The host cannot be read; it is another one; the layout is not the usual one.
        assert!(again().is_err());
        temp.write("mods/sixm_host.dll", "other host");
        again().unwrap();
        temp.write("mods/larp_freemode.dll", "");
        again().unwrap();
        // SAFETY: as above.
        unsafe { std::env::remove_var("SIXM_CLIENT_DLL") };
    }

    /// The adapter as it is built and staged, loaded by Windows: it takes a table of version 4 and no other.
    #[cfg(windows)]
    #[test]
    fn fastermp_v7_adapter_loads_and_takes_only_the_table_it_knows() {
        use std::ffi::{CStr, c_char};
        use std::os::windows::ffi::OsStrExt;
        use std::sync::Mutex;
        use windows_sys::Win32::Foundation::FreeLibrary;
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
        static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
        extern "C" fn log(_: *const c_char, text: *const c_char) {
            // SAFETY: the adapter's own text, which ends in a zero.
            SAID.lock().unwrap().push(unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned());
        }
        // (Its size and version, then the log; the adapter reads no other entry before it has the client.)
        let table = |size: u64, version: u64| {
            let mut table = [log as *const () as u64; 23];
            table[0] = size | version << 32;
            table
        };
        assert!(std::env::var_os("TEQUILA_FMP_PAIR").is_none(), "the test is for a start without the pair's folder");
        let temp = Temp::new("fmp-v7-table");
        let path = super::stage_fmp_adapter(&temp.0).unwrap();
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: a library of ours, whose two functions have these signatures; the tables outlive the calls.
        unsafe {
            let module = LoadLibraryW(wide.as_ptr());
            assert!(!module.is_null(), "{}", std::io::Error::last_os_error());
            let main: unsafe extern "C" fn(*const u64) = std::mem::transmute(GetProcAddress(module, c"larp_mod_main".as_ptr().cast()).expect("exported"));
            let can_unload: extern "C" fn() -> bool = std::mem::transmute(GetProcAddress(module, c"larp_mod_can_unload".as_ptr().cast()).expect("exported"));
            main(std::ptr::null());
            main(table(184, 3).as_ptr());
            main(table(176, 4).as_ptr());
            assert!(SAID.lock().unwrap().is_empty());
            main(table(184, 4).as_ptr());
            assert_eq!(*SAID.lock().unwrap(), ["missing Tequila client directory"]);
            assert!(can_unload());
            FreeLibrary(module);
        }
    }

    #[test]
    fn fastermp_selects_one_pair_in_host_first_order() {
        let temp = Temp::new("fmp-pair");
        let dirs = [temp.0.join("mods"), temp.0.join("native").join("mods")];
        temp.write("mods/sixm_host.dll", "");
        temp.write("native/mods/sixm.dll", "");
        temp.write("mods/ViceHook.dll", "");
        temp.write("mods/Kerosene.asi", "");
        assert!(super::fmp_pair_dir(&dirs).is_none());
        temp.write("mods/sixm.dll", "");
        let dir = super::fmp_pair_dir(&dirs).unwrap();
        assert_eq!(dir, dirs[0]);
        let pair = super::load_fmp_pair(&dir, |_| Ok(()));
        assert_eq!(pair, ["sixm_host.dll", "sixm.dll"]);
    }

    #[test]
    fn fastermp_then_vicehook_owns_kerosene_and_other_plugins() {
        let temp = Temp::new("fmp-vicehook");
        let dirs = [temp.0.join("mods"), temp.0.join("native").join("mods")];
        let h = temp.write("mods/sixm_host.dll", "");
        let c = temp.write("mods/sixm.dll", "");
        let v = temp.write("mods/ViceHook.dll", "");
        let k = temp.write("mods/Kerosene.asi", "");
        let a = temp.write("mods/AddOn.dll", "");
        let b = temp.write("native/mods/Other.dll", "");
        let off = temp.write("mods/disabled/Sleep.dll", "");
        temp.write("mods/load-order.txt", "Kerosene.asi\nViceHook.dll\nsixm.dll\nAddOn.dll\n");
        temp.write("native/mods/SIXM_HOST.dll", "");
        temp.write("native/mods/SixM.dll", "");
        temp.write("native/mods/KEROSENE.ASI", "");
        let mut calls = Vec::new();
        let mut load = |p: &Path| { calls.push(p.to_owned()); Ok(()) };
        let mut events = Vec::new();
        let pair = super::load_fmp_pair(&super::fmp_pair_dir(&dirs).unwrap(), &mut load);
        load_from(&mut Default::default(), &dirs, false, Some(pair.len()), load, |event| events.push(event));
        assert_eq!(calls, [h, c, v.clone(), a, b]);
        assert_eq!(events.iter().filter(|e| matches!(e, ModEvent::LeftToHost{..})).count(), 1);
        assert!(events.contains(&ModEvent::LeftToHost { asi: k, host: v }));
        assert!(events.contains(&ModEvent::Disabled(off)));
        assert!(events.contains(&ModEvent::Summary { loaded: 5, failed: 0, disabled: 1 }));
        assert!(super::has_kerosene(&["KeRosEne.ASI".into()]));
        assert!(!super::has_kerosene(&pair));
    }

    #[test]
    fn failed_fastermp_client_does_not_stop_vicehook_or_retry_duplicates() {
        let temp = Temp::new("fmp-failure");
        let dir = temp.0.join("mods");
        temp.write("mods/sixm_host.dll", "");
        temp.write("mods/sixm.dll", "");
        let v = temp.write("mods/ViceHook.dll", "");
        let k = temp.write("mods/Kerosene.asi", "");
        let pair = super::load_fmp_pair(&dir, |p| if p.ends_with("sixm.dll") { Err(126) } else { Ok(()) });
        assert!(!super::fastermp_pair(&pair));
        let mut events = Vec::new();
        load_from(&mut Default::default(), &[dir], false, Some(pair.len()), |p| { assert_eq!(p, v); Ok(()) }, |e| events.push(e));
        assert_eq!(events, vec![
            ModEvent::Loaded(v.clone()), ModEvent::LeftToHost { asi: k, host: v },
            ModEvent::Summary { loaded: 2, failed: 1, disabled: 0 }
        ]);
    }

    #[test]
    fn fastermp_keeps_user_order_and_disabled_plugins_without_vicehook() {
        let temp = Temp::new("fmp-plain");
        let dir = temp.0.join("mods");
        temp.write("mods/sixm_host.dll", "");
        temp.write("mods/sixm.dll", "");
        let a = temp.write("mods/a.dll", "");
        let b = temp.write("mods/z.asi", "");
        let off = temp.write("mods/disabled/Kerosene.asi", "");
        temp.write("mods/load-order.txt", "z.asi\nsixm.dll\na.dll\n");
        let mut events = Vec::new();
        load_from(&mut Default::default(), &[dir], false, Some(2), |_| Ok(()), |e| events.push(e));
        assert_eq!(events, vec![ModEvent::Loaded(b), ModEvent::Loaded(a), ModEvent::Disabled(off),
            ModEvent::Summary { loaded: 4, failed: 0, disabled: 1 }]);
    }

    #[test]
    fn native_awareness_is_read_from_the_host() {
        use super::{FmpHeader, fmp_header, native_aware_host};
        let temp = Temp::new("fmp-aware");
        let wide: String = "tequila_native.dll".chars().flat_map(|c| [c, '\0']).collect();
        let new = temp.write("new.dll", &format!("MZ..{wide}.."));
        let odd = temp.write("odd.dll", &format!("MZ.{wide}."));
        let old = temp.write("old.dll", "MZ..tequila_native.dll..larp.exe");
        assert!(native_aware_host(&new) && native_aware_host(&odd));
        assert!(!native_aware_host(&old));
        assert!(!native_aware_host(&temp.0.join("missing.dll")));
        assert_eq!(fmp_header(true, true, &new), FmpHeader::AfterHostCheck);
        assert_eq!(fmp_header(true, true, &old), FmpHeader::BeforeLoad);
        assert_eq!(fmp_header(true, false, &new), FmpHeader::BeforeLoad);
        // `LARP_MOD_PE_COMPAT=0` arrives here as `compat == false`.
        let off = super::should_patch_pe_compat(Some("0"), false);
        assert_eq!(fmp_header(off, true, &new), FmpHeader::AsMapped);
    }

    /// The order of events of one run of the pair, for a host that logs `after_load` while it loads and `later` afterwards.
    fn fmp_run(header: super::FmpHeader, after_load: &str, later: Option<&str>) -> Vec<&'static str> {
        use std::sync::Mutex;
        struct Undo<'a>(&'a Mutex<Vec<&'static str>>);
        impl Drop for Undo<'_> {
            fn drop(&mut self) {
                self.0.lock().unwrap().push("restored");
            }
        }
        static RUN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let temp = Temp::new(&format!("fmp-run-{}", RUN.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let mut log = super::HostTrace::before(temp.0.join("sixm-host.log"));
        let events = Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            super::run_fmp(
                header,
                &mut log,
                std::time::Duration::from_secs(2),
                || {
                    events.lock().unwrap().push("classic");
                    Undo(&events)
                },
                || {
                    events.lock().unwrap().push("load");
                    temp.write("sixm-host.log", after_load);
                    if let Some(later) = later {
                        let (temp, events) = (&temp, &events);
                        scope.spawn(move || {
                            std::thread::sleep(std::time::Duration::from_millis(200));
                            events.lock().unwrap().push("host result");
                            temp.write("sixm-host.log", later);
                        });
                    }
                    vec!["sixm_host.dll".into(), "sixm.dll".into()]
                },
            );
        });
        events.into_inner().unwrap()
    }

    #[test]
    fn an_older_host_gets_the_classic_header_before_it_loads() {
        let events = fmp_run(super::FmpHeader::BeforeLoad, "host: installed", None);
        assert_eq!(events, ["classic", "load", "restored"]);
    }

    #[test]
    fn a_native_aware_host_checks_the_mapped_header_before_the_classic_one_goes_in() {
        let events = fmp_run(
            super::FmpHeader::AfterHostCheck,
            "host: title verified; looking for its executable image\nhost: executable title image found at 0x1",
            Some("host: executable title image found at 0x1\nhost: installed"),
        );
        assert_eq!(events, ["load", "classic", "host result", "restored"]);
    }

    #[test]
    fn a_refused_image_or_compat_off_leaves_the_header_alone() {
        for header in [super::FmpHeader::AfterHostCheck, super::FmpHeader::AsMapped] {
            let events = fmp_run(header, "host: not installed: unsupported native Tequila image", None);
            assert_eq!(events, ["load"]);
        }
    }

    #[test]
    fn only_a_current_host_result_ends_the_wait() {
        let temp = Temp::new("fmp-log");
        let p = temp.write("sixm-host.log", "previous run host: installed");
        let mut trace = super::HostTrace::before(p);
        let immediate = std::time::Duration::ZERO;
        assert!(!super::wait_for_fmp(&mut trace, immediate));
        temp.write("sixm-host.log", "current host: title verified, still waiting");
        assert!(!super::wait_for_fmp(&mut trace, immediate));
        temp.write("sixm-host.log", "current host: installed");
        assert!(super::wait_for_fmp(&mut trace, immediate));
    }

    impl Temp {
        pub(super) fn new(test: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("tequila-mods-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }

        pub(super) fn write(&self, name: &str, text: &str) -> PathBuf {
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
        let mut events = Vec::new();
        load_from(&mut Default::default(), &dirs, false, None, |p| if fail.iter().any(|f| p.ends_with(f)) { Err(193) } else { Ok(()) }, |e| events.push(e));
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
    fn follows_the_load_order_skips_disabled_and_counts() {
        let temp = Temp::new("order");
        let a = temp.write("mods/a.dll", "");
        let b = temp.write("mods/b.asi", "");
        let c = temp.write("mods/c.dll", "");
        let off = temp.write("mods/disabled/d.dll", "");
        temp.write("mods/removed/e.dll", "");
        temp.write("mods/load-order.txt", "# first\r\n\r\nC.DLL\r\nunknown.dll\r\nd.dll\r\nc.dll\r\n");
        assert_eq!(
            from(&[&temp.0.join("mods")], &["a.dll"]),
            vec![
                ModEvent::Loaded(c),
                ModEvent::Failed(a, 193),
                ModEvent::Loaded(b),
                ModEvent::Disabled(off),
                ModEvent::Summary { loaded: 2, failed: 1, disabled: 1 },
            ]
        );
    }

    #[test]
    fn homestead_goes_before_the_saved_order_of_its_own_folder_only() {
        let temp = Temp::new("homestead-order");
        for name in ["one/a.dll", "one/b.dll", "one/Homestead.dll", "two/0.dll", "two/homestead.dll"] {
            temp.write(name, "");
        }
        let file = temp.write("one/load-order.txt", "b.dll\na.dll\nhomestead.dll\n");
        let dirs = ["one", "two"].map(|dir| temp.0.join(dir));
        let loaded = |homestead_first| {
            let mut names = Vec::new();
            load_from(&mut Default::default(), &dirs, homestead_first, None, |_| Ok(()), |e| if let ModEvent::Loaded(p) = e { names.push(p.file_name().unwrap().to_str().unwrap().to_owned()) });
            names
        };
        assert_eq!(loaded(false), ["b.dll", "a.dll", "Homestead.dll", "0.dll"]);
        assert_eq!(loaded(true), ["Homestead.dll", "b.dll", "a.dll", "0.dll"]);
        assert_eq!(std::fs::read_to_string(file).unwrap(), "b.dll\na.dll\nhomestead.dll\n");
        // It failed: the others are loaded all the same.
        assert_eq!(from(&[&dirs[0]], &["Homestead.dll"]).iter().filter(|e| matches!(e, ModEvent::Loaded(_))).count(), 2);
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
    fn names_the_usual_load_errors() {
        for code in [5, 32, 87, 126, 127, 193, 225, 577, 998, 1114, 1260, 1455, 4551, 14001] {
            assert!(error_meaning(code).is_some(), "{code}");
        }
        assert_eq!(error_meaning(2), None);
    }

    #[test]
    fn a_named_mods_folder_becomes_a_full_path() {
        let full = super::absolute_dir("named".into());
        assert!(full.is_absolute() && full.ends_with("named"), "{}", full.display());
    }

    #[test]
    fn only_a_proxy_of_vise_counts_as_vise() {
        assert!(!super::is_vise_proxy(false, b"MZ\0some other proxy\0", false));
        assert!(!super::is_vise_proxy(false, b"", false));
        assert!(super::is_vise_proxy(true, b"", false));
        assert!(super::is_vise_proxy(false, b"", true));
        assert!(super::is_vise_proxy(false, b"MZ\0VISE_Core.dll\0", false));
        let wide: Vec<u8> = "vise_core.dll".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(super::is_vise_proxy(false, &wide, false));
    }

    #[test]
    fn homestead_in_a_later_folder_still_goes_first() {
        let temp = Temp::new("homestead-later");
        let early = temp.write("named/a.dll", "");
        let other = temp.write("mods/b.dll", "");
        let home = temp.write("mods/homestead.dll", "");
        let mut order = Vec::new();
        load_from(
            &mut Default::default(),
            &[temp.0.join("named"), temp.0.join("mods")],
            true,
            None,
            |path| {
                order.push(path.to_owned());
                Ok(())
            },
            |_| {},
        );
        assert_eq!(order, [home, early, other]);
    }

    #[test]
    fn root_proxies_include_vise_xinput_and_classic_loaders() {
        for expected in ["xinput1_4.dll", "winmm.dll", "dinput8.dll", "version.dll"] {
            assert!(super::ROOT_PROXIES.contains(&expected), "missing {expected}");
        }
    }

    #[test]
    fn generic_data_rpf_watch_requires_compat_title_watch_and_loaded_mod() {
        assert!(super::should_watch_generic_data_rpf(true, true, true));
        assert!(!super::should_watch_generic_data_rpf(false, true, true));
        assert!(!super::should_watch_generic_data_rpf(true, false, true));
        assert!(!super::should_watch_generic_data_rpf(true, true, false));
    }

    #[test]
    fn import_directory_size_counts_the_empty_row_and_stays_in_a_readable_section() {
        let section = |characteristics| {
            [larp_pe::SectionInfo { name: ".rdata".into(), virtual_size: 0x1000, rva: 0x2000, file_size: 0x1000, file_offset: 0x400, characteristics }]
        };
        let readable = section(0x4000_0040);
        assert_eq!(super::import_directory_size(0x2000, 0, &readable), Some(20));
        assert_eq!(super::import_directory_size(0x2000, 3, &readable), Some(80));
        assert_eq!(super::import_directory_size(0x2FB0, 3, &readable), Some(80), "ends with the section");
        assert_eq!(super::import_directory_size(0x2FB4, 3, &readable), None, "past its end");
        assert_eq!(super::import_directory_size(0x1FFC, 3, &readable), None, "before it");
        assert_eq!(super::import_directory_size(0x2000, 3, &section(0x40)), None, "not readable");
        assert_eq!(super::import_directory_size(0x2000, usize::MAX, &readable), None);
        assert_eq!(super::import_directory_size(0x2000, u32::MAX as usize / 20, &readable), None);
        assert_eq!(super::import_directory_size(u32::MAX - 8, 3, &readable), None);
    }

    #[test]
    fn set_import_directory_writes_only_its_entry_of_a_pe32_plus_header() {
        let mut head = vec![0u8; 0x400];
        head[0x3c..0x40].copy_from_slice(&0x100u32.to_le_bytes());
        head[0x100..0x104].copy_from_slice(b"PE\0\0");
        head[0x118..0x11a].copy_from_slice(&0x20Bu16.to_le_bytes());
        head[0x118 + 108..0x118 + 112].copy_from_slice(&16u32.to_le_bytes());
        let mut wanted = head.clone();
        wanted[0x190..0x194].copy_from_slice(&0x1234_5678u32.to_le_bytes());
        wanted[0x194..0x198].copy_from_slice(&80u32.to_le_bytes());
        super::set_import_directory(&mut head, 0x1234_5678, 80).unwrap();
        assert_eq!(head, wanted);
        head[0x118 + 108..0x118 + 112].copy_from_slice(&1u32.to_le_bytes());
        assert!(super::set_import_directory(&mut head, 1, 20).is_err(), "no such entry");
        head[0x118..0x11a].copy_from_slice(&0x10Bu16.to_le_bytes());
        assert!(super::set_import_directory(&mut head, 1, 20).is_err(), "PE32");
        assert!(super::set_import_directory(&mut head[..0x102], 1, 20).is_err());
        head[0x3c..0x40].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(super::set_import_directory(&mut head, 1, 20).is_err());
    }

    #[test]
    fn pe_compat_policy_skips_when_vise_present_unless_forced() {
        assert!(super::should_patch_pe_compat(None, false));
        assert!(!super::should_patch_pe_compat(None, true));
        assert!(super::should_patch_pe_compat(Some("auto"), false));
        assert!(!super::should_patch_pe_compat(Some("auto"), true));
        assert!(super::should_patch_pe_compat(Some("1"), true));
        assert!(!super::should_patch_pe_compat(Some("0"), false));
    }

    #[test]
    fn patch_pe_header_bytes_updates_entry_and_size_of_image() {
        let mut head = vec![0u8; 0x400];
        let e_lfanew: u32 = 0x100;
        head[0x3c..0x40].copy_from_slice(&e_lfanew.to_le_bytes());
        head[0x100..0x104].copy_from_slice(b"PE\0\0");
        super::patch_pe_header_bytes(&mut head, 0x1234_5000, 0x00ab_cdef).unwrap();
        assert_eq!(u32::from_le_bytes(head[0x128..0x12c].try_into().unwrap()), 0x00ab_cdef);
        assert_eq!(u32::from_le_bytes(head[0x150..0x154].try_into().unwrap()), 0x1234_5000);
        head[0x100..0x104].copy_from_slice(b"NOPE");
        assert!(super::patch_pe_header_bytes(&mut head, 1, 2).is_err());
    }

    #[test]
    fn patch_pe_size_of_image_restores_size_without_touching_entry_point() {
        let mut head = vec![0u8; 0x400];
        let e_lfanew: u32 = 0x100;
        head[0x3c..0x40].copy_from_slice(&e_lfanew.to_le_bytes());
        head[0x100..0x104].copy_from_slice(b"PE\0\0");
        super::patch_pe_header_bytes(&mut head, 0x0b06_d000, 0x00ab_cdef).unwrap();
        super::patch_pe_size_of_image_bytes(&mut head, 0x0b07_3000).unwrap();
        assert_eq!(u32::from_le_bytes(head[0x128..0x12c].try_into().unwrap()), 0x00ab_cdef);
        assert_eq!(u32::from_le_bytes(head[0x150..0x154].try_into().unwrap()), 0x0b07_3000);
        head[0x100..0x104].copy_from_slice(b"NOPE");
        assert!(super::patch_pe_size_of_image_bytes(&mut head, 0x0b07_3000).is_err());
    }
}
