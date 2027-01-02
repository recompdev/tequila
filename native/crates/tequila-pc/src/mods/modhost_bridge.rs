//! Optional mod host: `tequila-modhost.dll` (or Cargo's `tequila_modhost.dll`), on when it lies beside the program or
//! `tequila.exe`. `TEQUILA_MODHOST=0` (`off`, `false`, `no`) turns it off. Nothing links against it; without the DLL or
//! with one of another ABI the start goes on as before.
//!
//! Layouts match `native/crates/tequila-modhost/include/tequila_modhost.h` (ABI 1.0, `extern "C"`):
//! - `u32 tq_modhost_abi_version(void)`: `(major << 16) | minor`. Only major 1 is taken.
//! - `i32 tq_modhost_init_v1(const EngineServicesV1 *)`: 0 is success. The struct is only valid during the call.
//! - `i32 tq_modhost_shutdown_v1(void)`: only after a successful init, once.
//! - `i32 tq_modhost_dispatch_v1(u32 event, const void *payload, usize payload_size)`: 0 is success.
//! - Optional, after init: `tq_modhost_set_snapshot_v1` and `tq_modhost_claim_engine_range_v1`.
use std::ffi::{CStr, OsStr, c_char, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::{FreeLibrary, GetLastError};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
    LoadLibraryExW,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const DLLS: [&str; 2] = ["tequila-modhost.dll", "tequila_modhost.dll"];
const ABI_MAJOR: u16 = 1;
const ABI_MINOR: u16 = 0;
const TQ_IMAGE_NATIVE: u32 = 0x1;
const TQ_LOG_ERROR: i32 = 0;
const TQ_LOG_WARN: i32 = 1;
const TQ_LOG_INFO: i32 = 2;
const TQ_ERR_UNSUPPORTED: i32 = 2;
/// The sections whose bytes the host gets to scan.
const SNAPSHOTS: [&CStr; 2] = [c".text", c".rdata"];
/// Larger than any section of the program: not copied.
const MAX_SECTION: u32 = 512 << 20;
/// `(rva, len)` of the engine's job, shutdown and scan code, none chainable. (The call at `0x221C3BD` lies in the
/// range at `0x221C3B9`: the host takes no range twice.)
const ENGINE_RANGES: [(u32, u32); 12] = [
    (0x4DA_4240, 16),
    (0x221_C3B9, 9),
    (0x221_C25C, 5),
    (0x4DA_42B1, 5),
    (0x4B40, 12),
    (0x4D9_DA60, 8),
    (0x509_8990, 7),
    (0x509_8940, 5),
    (0x5D_F640, 5),
    (0x221_C3A0, 5),
    (0x221_C3F0, 14),
    (0x4D9_D9F0, 16),
];

/// Matches `tq_image` (72 bytes).
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Image {
    size: u32,
    flags: u32,
    base: u64,
    mapped_size: u64,
    title_size: u64,
    entry_rva: u32,
    build: u32,
    image_hash: [u8; 32],
}

type EngineLog = unsafe extern "C" fn(ctx: *mut c_void, level: i32, utf8: *const c_char);
type ResolveBase = unsafe extern "C" fn(
    ctx: *mut c_void,
    key: *const c_char,
    out_is_stock: *mut i32,
    out_buf: *mut c_char,
    out_len: *mut usize,
) -> i32;

/// Matches `tq_engine_services_v1` (104 bytes).
#[repr(C)]
struct EngineServicesV1 {
    size: u32,
    abi_major: u16,
    abi_minor: u16,
    image: Image,
    ctx: *mut c_void,
    log: Option<EngineLog>,
    resolve_base: Option<ResolveBase>,
}

type AbiVersion = unsafe extern "C" fn() -> u32;
type Init = unsafe extern "C" fn(*const EngineServicesV1) -> i32;
type Shutdown = unsafe extern "C" fn() -> i32;
type Dispatch = unsafe extern "C" fn(u32, *const c_void, usize) -> i32;
type SetSnapshot = unsafe extern "C" fn(*const c_char, u32, *const u8, usize) -> i32;
type ClaimRange = unsafe extern "C" fn(u32, u32, i32) -> i32;

unsafe extern "C" fn engine_log(_ctx: *mut c_void, level: i32, utf8: *const c_char) {
    if utf8.is_null() {
        return;
    }
    // A panic while logging must not unwind into the host.
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: the host guarantees a NUL-terminated UTF-8 string for the duration of the call.
        let msg = unsafe { CStr::from_ptr(utf8) }.to_string_lossy();
        match level {
            TQ_LOG_ERROR => tracing::error!(target: "modhost", "{msg}"),
            TQ_LOG_WARN => tracing::warn!(target: "modhost", "{msg}"),
            TQ_LOG_INFO => tracing::info!(target: "modhost", "{msg}"),
            _ => tracing::debug!(target: "modhost", "{msg}"),
        }
    });
}

/// The started host. Its DLL stays loaded for the process.
#[derive(Clone, Copy)]
struct Host {
    shutdown: Shutdown,
    dispatch: Dispatch,
}

static HOST: Mutex<Option<Host>> = Mutex::new(None);

/// Entries a host may lack.
#[derive(Clone, Copy)]
struct Extras {
    snapshot: Option<SetSnapshot>,
    claim: Option<ClaimRange>,
}

/// What the mapped program's header says.
#[derive(Debug, Default, PartialEq)]
struct Headers {
    size_of_image: u32,
    entry_rva: u32,
    /// Where the last section ends. A header whose size was set back to the title's still has this.
    sections_end: u32,
    /// `(name, rva, size)`.
    sections: Vec<([u8; 8], u32, u32)>,
}

/// `value`: of `TEQUILA_MODHOST`.
fn enabled(value: Option<&OsStr>) -> bool {
    !value.and_then(OsStr::to_str).is_some_and(super::asks_off)
}

/// `len` bytes at `at` of this process, if all of them can be read.
fn copy(at: usize, len: usize) -> Option<Vec<u8>> {
    if at == 0 || len == 0 {
        return None;
    }
    let mut out = vec![0u8; len];
    let mut read = 0;
    // SAFETY: Windows checks the source; the destination has room for `len` bytes.
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), at as *const c_void, out.as_mut_ptr().cast(), len, &mut read) };
    (ok != 0 && read == len).then_some(out)
}

/// The PE32+ header at the start of `head`.
fn headers(head: &[u8]) -> Option<Headers> {
    let word = |at: usize| Some(u32::from_le_bytes(head.get(at..at.checked_add(4)?)?.try_into().ok()?));
    let half = |at: usize| Some(usize::from(u16::from_le_bytes(head.get(at..at.checked_add(2)?)?.try_into().ok()?)));
    let pe = word(0x3C)? as usize;
    if !head.starts_with(b"MZ") || head.get(pe..pe.checked_add(4)?)? != b"PE\0\0" {
        return None;
    }
    let align = word(pe + 0x38)?.max(1);
    let first = pe + 24 + half(pe + 20)?;
    let mut found = Headers { entry_rva: word(pe + 0x28)?, size_of_image: word(pe + 0x50)?, ..Headers::default() };
    for section in 0..half(pe + 6)? {
        let at = first + section * 40;
        let name: [u8; 8] = head.get(at..at + 8)?.try_into().ok()?;
        let (size, rva) = (word(at + 8)?, word(at + 12)?);
        found.sections_end = found.sections_end.max(rva.checked_add(size)?.checked_next_multiple_of(align)?);
        found.sections.push((name, rva, size));
    }
    Some(found)
}

/// The program at `base`; `title_size` is the original title's `SizeOfImage`.
fn image(base: usize, title_size: u32, found: &Headers) -> Image {
    let mapped = found.size_of_image.max(found.sections_end);
    Image {
        size: size_of::<Image>() as u32,
        flags: TQ_IMAGE_NATIVE,
        base: base as u64,
        mapped_size: u64::from(if mapped == 0 { title_size } else { mapped }),
        title_size: u64::from(title_size),
        entry_rva: found.entry_rva,
        ..Image::default()
    }
}

/// Gives the host the program's code and constants as they are now, and reserves the engine's ranges.
fn prepare(extras: Extras, base: usize, found: &Headers) {
    if let Some(set) = extras.snapshot {
        for wanted in SNAPSHOTS {
            let name = wanted.to_bytes();
            let section = found.sections.iter().find(|(n, _, _)| n.split(|&b| b == 0).next() == Some(name));
            let Some(&(_, rva, size)) = section else { continue };
            if size > MAX_SECTION || u64::from(rva) + u64::from(size) > u64::from(found.sections_end) {
                continue;
            }
            let Some(bytes) = base.checked_add(rva as usize).and_then(|at| copy(at, size as usize)) else {
                tracing::debug!("mods: mod host gets no {wanted:?}, it cannot be read");
                continue;
            };
            // SAFETY: the documented entry; the name and the bytes live through the call, which copies them.
            let code = unsafe { set(wanted.as_ptr(), rva, bytes.as_ptr(), bytes.len()) };
            if code != 0 && code != TQ_ERR_UNSUPPORTED {
                tracing::debug!("mods: mod host did not take {wanted:?} (status {code})");
            }
        }
    }
    if let Some(claim) = extras.claim {
        for (rva, len) in ENGINE_RANGES {
            // SAFETY: the documented entry; plain numbers.
            let code = unsafe { claim(rva, len, 0) };
            if code != 0 && code != TQ_ERR_UNSUPPORTED {
                tracing::debug!("mods: mod host did not reserve +{rva:#x} (status {code})");
            }
        }
    }
}

fn compatible(version: u32) -> bool {
    (version >> 16) as u16 == ABI_MAJOR
}

/// The first DLL found in `folders`. Always a full path: nothing is looked for on the search path.
fn find(folders: &[&Path]) -> Option<PathBuf> {
    for dir in folders {
        for name in DLLS {
            let path = dir.join(name);
            if path.is_absolute() && path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

/// Starts the host if one of `folders` has it, unless `TEQUILA_MODHOST` is off. Before the mods load: what it gets of the
/// program is as nobody has changed it.
pub(super) fn init(folders: &[&Path], image_base: usize, title_size: u32) {
    if !enabled(std::env::var_os("TEQUILA_MODHOST").as_deref()) {
        tracing::info!("mods: mod host off (TEQUILA_MODHOST)");
        return;
    }
    let mut host = HOST.lock().unwrap_or_else(|e| e.into_inner());
    if host.is_some() {
        return;
    }
    let Some(path) = find(folders) else {
        tracing::debug!("mods: no {} beside the program", DLLS[0]);
        return;
    };
    match start(&path, image_base, title_size) {
        Ok(started) => {
            tracing::info!(path = %path.display(), "mods: mod host started");
            *host = Some(started);
        }
        Err(why) => tracing::warn!(path = %path.display(), "mods: mod host not started: {why}"),
    }
}

fn start(path: &Path, image_base: usize, title_size: u32) -> Result<Host, String> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: NUL-terminated full path of a DLL in the program's own folders.
    let module = unsafe {
        LoadLibraryExW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
        )
    };
    if module.is_null() {
        // SAFETY: plain query of this thread's last error.
        let code = unsafe { GetLastError() };
        return Err(format!(
            "LoadLibraryExW failed with error {code}: {}",
            super::error_meaning(code).unwrap_or("Windows says no more")
        ));
    }
    // SAFETY: `module` was just loaded and is still held.
    let found = unsafe { exports(module) };
    let (init, host, extras) = match found {
        Ok(found) => found,
        Err(why) => {
            // SAFETY: nothing of the module was kept.
            unsafe { FreeLibrary(module) };
            return Err(why);
        }
    };
    let found = copy(image_base, 0x1000).and_then(|head| headers(&head)).unwrap_or_default();
    let services = EngineServicesV1 {
        size: size_of::<EngineServicesV1>() as u32,
        abi_major: ABI_MAJOR,
        abi_minor: ABI_MINOR,
        image: image(image_base, title_size, &found),
        ctx: std::ptr::null_mut(),
        log: Some(engine_log),
        resolve_base: None,
    };
    // SAFETY: the documented entry of a host of this ABI, with a struct that lives through the call.
    let code = unsafe { init(&services) };
    // (A host whose start failed may have left threads of its own behind, so it stays loaded.)
    if code == 0 {
        prepare(extras, image_base, &found);
        Ok(host)
    } else {
        Err(format!("tq_modhost_init_v1 returned {code}"))
    }
}

/// The host's entries, if it is of our ABI and has all of them.
///
/// # Safety
/// `module` is a loaded library that stays loaded as long as what is returned is used.
unsafe fn exports(module: *mut c_void) -> Result<(Init, Host, Extras), String> {
    let symbol = |name: &CStr| {
        // SAFETY: a loaded module (see above) and a NUL-terminated name.
        unsafe { GetProcAddress(module, name.as_ptr().cast()) }
            .ok_or_else(|| format!("no export {}", name.to_string_lossy()))
    };
    // SAFETY: each export has the signature in `include/tequila_modhost.h`.
    unsafe {
        let abi: AbiVersion = std::mem::transmute(symbol(c"tq_modhost_abi_version")?);
        let version = abi();
        if !compatible(version) {
            return Err(format!(
                "its ABI is {}.{}, needed is {ABI_MAJOR}.x",
                version >> 16,
                version & 0xFFFF
            ));
        }
        let init: Init = std::mem::transmute(symbol(c"tq_modhost_init_v1")?);
        let shutdown: Shutdown = std::mem::transmute(symbol(c"tq_modhost_shutdown_v1")?);
        let dispatch: Dispatch = std::mem::transmute(symbol(c"tq_modhost_dispatch_v1")?);
        let extras = Extras {
            snapshot: symbol(c"tq_modhost_set_snapshot_v1").ok().map(|f| std::mem::transmute::<_, SetSnapshot>(f)),
            claim: symbol(c"tq_modhost_claim_engine_range_v1").ok().map(|f| std::mem::transmute::<_, ClaimRange>(f)),
        };
        Ok((init, Host { shutdown, dispatch }, extras))
    }
}

/// Hands an event to the host. `None`: there is none.
#[allow(dead_code)] // Events are wired by subsequent phases.
pub(super) fn dispatch(event: u32, data: &[u8]) -> Option<i32> {
    // (Not held during the call: the host may come back in here.)
    let host = *HOST.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: a started host; the slice lives through the call.
    host.map(|host| unsafe { (host.dispatch)(event, data.as_ptr().cast(), data.len()) })
}

/// Stops the host, if one was started.
pub(super) fn shutdown() {
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(host) = host {
        // SAFETY: a started host, taken out so that this happens once.
        let code = unsafe { (host.shutdown)() };
        tracing::info!(status = code, "mods: mod host shut down");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_modhost_header() {
        use std::mem::offset_of;
        assert_eq!((size_of::<Image>(), align_of::<Image>()), (72, 8));
        assert_eq!(
            [
                offset_of!(Image, size),
                offset_of!(Image, flags),
                offset_of!(Image, base),
                offset_of!(Image, mapped_size),
                offset_of!(Image, title_size),
                offset_of!(Image, entry_rva),
                offset_of!(Image, build),
                offset_of!(Image, image_hash),
            ],
            [0, 4, 8, 16, 24, 32, 36, 40]
        );
        assert_eq!((size_of::<EngineServicesV1>(), align_of::<EngineServicesV1>()), (104, 8));
        assert_eq!(
            [
                offset_of!(EngineServicesV1, size),
                offset_of!(EngineServicesV1, abi_major),
                offset_of!(EngineServicesV1, abi_minor),
                offset_of!(EngineServicesV1, image),
                offset_of!(EngineServicesV1, ctx),
                offset_of!(EngineServicesV1, log),
                offset_of!(EngineServicesV1, resolve_base),
            ],
            [0, 4, 6, 8, 80, 88, 96]
        );
    }

    #[test]
    fn it_is_on_unless_switched_off() {
        for value in [None, Some(""), Some("1"), Some("on"), Some("11")] {
            assert!(enabled(value.map(OsStr::new)), "{value:?}");
        }
        for value in ["0", "off", "FALSE", "No", " 0 "] {
            assert!(!enabled(Some(OsStr::new(value))), "{value:?}");
        }
    }

    #[test]
    fn the_image_is_read_from_the_header() {
        let mut head = vec![0u8; 0x400];
        let mut put = |at: usize, bytes: &[u8]| head[at..at + bytes.len()].copy_from_slice(bytes);
        put(0, b"MZ");
        put(0x3C, &0x80u32.to_le_bytes());
        put(0x80, b"PE\0\0");
        put(0x86, &1u16.to_le_bytes());
        put(0x94, &0xF0u16.to_le_bytes());
        put(0xA8, &0x1234u32.to_le_bytes());
        put(0xB8, &0x1000u32.to_le_bytes());
        put(0xD0, &0x2000u32.to_le_bytes());
        put(0x188, b".text\0\0\0");
        put(0x190, &0x1801u32.to_le_bytes());
        put(0x194, &0x1000u32.to_le_bytes());
        let found = headers(&head).unwrap();
        assert_eq!(found.sections, [(*b".text\0\0\0", 0x1000, 0x1801)]);
        let image = image(0x10000, 0x2000, &found);
        assert_eq!((image.mapped_size, image.title_size, image.entry_rva), (0x3000, 0x2000, 0x1234));
        assert_eq!(headers(b"MZ"), None);
        assert_eq!(copy(0, 16), None);
        assert_eq!(copy(8, 16), None);
    }

    #[test]
    fn the_engine_ranges_do_not_overlap() {
        let mut ranges = ENGINE_RANGES;
        ranges.sort_unstable();
        assert!(ranges.windows(2).all(|pair| pair[0].0 + pair[0].1 <= pair[1].0));
    }

    #[test]
    fn only_major_1_is_taken() {
        assert!(compatible(0x0001_0000) && compatible(0x0001_0007));
        assert!(!compatible(0) && !compatible(1) && !compatible(0x0002_0000));
    }

    #[test]
    fn it_is_found_by_full_path_only_and_a_bad_file_is_refused() {
        let temp = super::super::tests::Temp::new("modhost");
        assert_eq!(find(&[&temp.0]), None);
        assert_eq!(find(&[Path::new("")]), None);
        let path = temp.write(DLLS[0], "not a library");
        assert_eq!(find(&[&temp.0]), Some(path.clone()));
        assert!(start(&path, 0, 0).is_err());
    }
}
