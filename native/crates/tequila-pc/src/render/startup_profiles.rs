//! Short-lived NVAPI DRS reuse for NVIDIA's startup readers. Adapted from
//! Zlizz3R's Faster Startup 1.2.0 (MIT). Tequila's own writable profile is
//! opened and closed independently, before this starts.
//!
//! Streamline and NGX resolve NVAPI themselves. Temporarily redirect just
//! the named query export in this process. No driver instructions are
//! changed. A cached function pointer remains callable after restoration.
use std::ffi::{OsString, c_void};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::AcqRel, Ordering::Acquire, Ordering::Release};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW,
    GetModuleHandleExW, GetProcAddress,
};
use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

use larp_pe::{
    ImageInfo,
    layout::{data_directory_offset, read_u32},
};

type Query = unsafe extern "C" fn(u32) -> *const c_void;
type Create = unsafe extern "C" fn(*mut usize) -> i32;
type Session = unsafe extern "C" fn(usize) -> i32;
const CREATE: u32 = 0x0694_d52e;
const LOAD: u32 = 0x375d_bd6b;
const CLOSE: u32 = 0xdad9_cff8;

static ARMED: AtomicBool = AtomicBool::new(false);
static API: OnceLock<Api> = OnceLock::new();

pub(crate) fn arm() {
    ARMED.store(true, Release);
}

struct Api {
    query: Query,
    create: Create,
    load: Session,
    close: Session,
    slot: Slot,
    began: Instant,
    state: Mutex<Pool>,
}

#[derive(Default)]
struct Pool {
    handle: usize,
    loaded: bool,
    borrowed: bool,
    finished: bool,
    hits: u32,
}

impl Pool {
    fn load(&mut self, handle: usize, read: impl FnOnce() -> i32) -> Option<i32> {
        if !self.borrowed || self.handle != handle || self.finished {
            return None;
        }
        if self.loaded {
            self.hits = self.hits.saturating_add(1);
            return Some(0);
        }
        let status = read();
        self.loaded = status == 0;
        Some(status)
    }

    // One borrower at a time. Concurrent sessions keep their normal isolation.
    fn borrow(&mut self, open: impl FnOnce(&mut usize) -> i32) -> Option<usize> {
        if self.finished || self.borrowed {
            return None;
        }
        if self.handle == 0 {
            let mut handle = 0;
            if open(&mut handle) != 0 || handle == 0 {
                return None;
            }
            self.handle = handle;
        }
        self.borrowed = true;
        Some(self.handle)
    }

    fn release(&mut self, handle: usize) -> bool {
        if handle == 0 || handle != self.handle || !self.borrowed {
            return false;
        }
        self.borrowed = false;
        if self.finished {
            self.handle = 0;
            return false;
        }
        true
    }

    fn finish(&mut self) -> Option<usize> {
        self.finished = true;
        (!self.borrowed && self.handle != 0).then(|| std::mem::take(&mut self.handle))
    }
}

pub(super) fn module(address: usize) -> Option<(usize, PathBuf)> {
    let mut module = std::ptr::null_mut();
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    let mut buf = [0u16; 1024];
    // SAFETY: code in an active caller or Driver's retained library.
    unsafe {
        if GetModuleHandleExW(flags, address as _, &mut module) == 0 {
            return None;
        }
        let n = GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) as usize;
        if n == 0 || n >= buf.len() {
            return None;
        }
        Some((module as usize, OsString::from_wide(&buf[..n]).into()))
    }
}

fn reader(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let name = name.to_ascii_lowercase();
    (name.ends_with(".dll") && (name.starts_with("sl.") || name.starts_with("_nvngx") || name.starts_with("nvngx_")))
        || (name.ends_with(".bin") && path.components().any(|s| s.as_os_str().eq_ignore_ascii_case("NGX")))
}

struct Slot {
    at: usize,
    original: u32,
    replacement: u32,
}

impl Slot {
    // Derive the address from the file's named, non-forwarded export.
    // Require the loader, our lookup and the on-disk RVA to agree.
    fn find(address: usize, target: usize) -> Option<Self> {
        let (base, path) = module(address)?;
        if !path.file_name()?.eq_ignore_ascii_case("nvapi64.dll") {
            return None;
        }
        let file = std::fs::read(path).ok()?;
        let info = ImageInfo::parse(&file).ok()?;
        let export = info
            .exports
            .iter()
            .find(|e| e.name.as_deref() == Some("nvapi_QueryInterface"))?;
        let original = export.rva?;
        let dir = read_u32(&file, data_directory_offset(&file, 0)?)?;
        let offset = info.rva_to_file_offset(dir)? as usize;
        let index = u32::from(export.ordinal).checked_sub(read_u32(&file, offset + 16)?)?;
        if index >= read_u32(&file, offset + 20)? {
            return None;
        }
        let rva = read_u32(&file, offset + 28)?.checked_add(index.checked_mul(4)?)?;
        let at = base.checked_add(rva as usize)?;
        if rva.checked_add(4)? > info.size_of_image
            || !at.is_multiple_of(4)
            || read_u32(&file, info.rva_to_file_offset(rva)? as usize)? != original
            || original >= info.size_of_image
            || base.checked_add(original as usize)? != address
        {
            return None;
        }
        // SAFETY: Driver keeps the library loaded for the process lifetime.
        let resolved = unsafe { GetProcAddress(base as _, c"nvapi_QueryInterface".as_ptr().cast()) }?;
        if resolved as usize != address {
            return None;
        }
        // An export is an unsigned RVA. Decline an unreachable layout rather
        // than allocating executable memory or patching a driver prologue.
        let replacement = u32::try_from(target.checked_sub(base)?).ok()?;
        (replacement >= info.size_of_image).then_some(Self {
            at,
            original,
            replacement,
        })
    }

    fn exchange(&self, from: u32, to: u32) -> bool {
        let mut old = 0;
        // SAFETY: aligned 32-bit export slot in Driver's retained module.
        // Both installation and restoration refuse a competing hook.
        unsafe {
            if VirtualProtect(self.at as _, 4, PAGE_READWRITE, &mut old) == 0 {
                return false;
            }
            let changed = AtomicU32::from_ptr(self.at as *mut u32)
                .compare_exchange(from, to, AcqRel, Acquire)
                .is_ok();
            if VirtualProtect(self.at as _, 4, old, &mut old) == 0 {
                tracing::warn!("fast startup: NVAPI export protection could not be restored");
            }
            changed
        }
    }
}

pub(super) fn begin(query: Query) {
    if !ARMED.swap(false, AcqRel) {
        return;
    }
    let Some(slot) = Slot::find(query as usize, lookup as *const () as usize) else {
        tracing::info!("fast startup: leaving NVAPI lookup alone");
        return;
    };
    // SAFETY: original driver query with the three documented DRS signatures.
    let (create, load, close) = unsafe { (query(CREATE), query(LOAD), query(CLOSE)) };
    if create.is_null() || load.is_null() || close.is_null() {
        return;
    }
    let api = unsafe {
        Api {
            query,
            create: std::mem::transmute::<*const c_void, Create>(create),
            load: std::mem::transmute::<*const c_void, Session>(load),
            close: std::mem::transmute::<*const c_void, Session>(close),
            slot,
            began: Instant::now(),
            state: Mutex::default(),
        }
    };
    if API.set(api).is_ok()
        && let Some(api) = API.get()
        && api.slot.exchange(api.slot.original, api.slot.replacement)
    {
        tracing::info!("fast startup: reusing NVIDIA reader profiles");
    }
}

pub(crate) fn finish() {
    ARMED.store(false, Release);
    let Some(api) = API.get() else {
        return;
    };
    let mut pool = api.state.lock().unwrap_or_else(PoisonError::into_inner);
    if pool.finished {
        return;
    }
    let idle = pool.finish();
    let hits = pool.hits;
    drop(pool);
    let restored = api.slot.exchange(api.slot.replacement, api.slot.original);
    // SAFETY: only idle sessions close here. An outstanding borrow will
    // close normally through the real driver or the cached close wrapper.
    if let Some(handle) = idle {
        unsafe {
            (api.close)(handle);
        }
    }
    tracing::info!(hits, restored, "fast startup: NVIDIA profile reuse ended");
}

extern "C" fn lookup(id: u32) -> *const c_void {
    let Some(api) = API.get() else {
        return std::ptr::null();
    };
    // SAFETY: only redirect the three exact entry points we resolved.
    let real = unsafe { (api.query)(id) };
    match id {
        CREATE if real == api.create as *const c_void => create as *const c_void,
        LOAD if real == api.load as *const c_void => load as *const c_void,
        CLOSE if real == api.close as *const c_void => close as *const c_void,
        _ => real,
    }
}

#[unsafe(naked)]
extern "C" fn create(_out: *mut usize) -> i32 {
    core::arch::naked_asm!("mov rdx, [rsp]", "jmp {open}",open=sym open)
}

extern "C" fn open(out: *mut usize, caller: usize) -> i32 {
    let Some(api) = API.get() else {
        return -1;
    };
    if api.began.elapsed() >= Duration::from_secs(25) {
        finish();
    }
    // SAFETY: the driver fills one session handle through its output argument.
    unsafe {
        if !out.is_null()
            && module(caller).is_some_and(|(_, path)| reader(&path))
            && let Ok(mut pool) = api.state.try_lock()
            && let Some(handle) = pool.borrow(|dest| (api.create)(dest))
        {
            out.write(handle);
            return 0;
        }
        (api.create)(out)
    }
}

extern "C" fn load(handle: usize) -> i32 {
    let Some(api) = API.get() else {
        return -1;
    };
    let mut pool = api.state.lock().unwrap_or_else(PoisonError::into_inner);
    // SAFETY: this borrow exclusively owns the session.
    if let Some(status) = pool.load(handle, || unsafe { (api.load)(handle) }) {
        return status;
    }
    drop(pool);
    unsafe { (api.load)(handle) }
}

extern "C" fn close(handle: usize) -> i32 {
    let Some(api) = API.get() else {
        return -1;
    };
    if api.state.lock().unwrap_or_else(PoisonError::into_inner).release(handle) {
        return 0;
    }
    // SAFETY: a private session, or a final borrow after startup.
    unsafe { (api.close)(handle) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_nvidia_readers_share() {
        for file in ["sl.common.dll", "_NVNGX.dll", "nvngx_dlss.dll", r"C:\NVIDIA\NGX\models\x.bin"] {
            assert!(reader(Path::new(file)));
        }
        for file in [
            "tequila-native.exe",
            "tequila.dll",
            "mod.asi",
            "plugin.bin",
            "sl.txt",
            "nvapi64.dll",
        ] {
            assert!(!reader(Path::new(file)));
        }
    }

    #[test]
    fn only_successful_loads_are_reused_and_never_concurrently() {
        let mut pool = Pool::default();
        assert_eq!(pool.borrow(|_| -1), None);
        assert_eq!(
            pool.borrow(|h| {
                *h = 7;
                0
            }),
            Some(7)
        );
        assert_eq!(pool.borrow(|_| panic!()), None);
        assert_eq!(pool.load(8, || panic!()), None);
        assert_eq!(pool.load(7, || -2), Some(-2));
        assert_eq!(pool.load(7, || 0), Some(0));
        assert!(!pool.release(8));
        assert!(pool.release(7));
        for _ in 0..20 {
            assert_eq!(pool.borrow(|_| panic!()), Some(7));
            assert_eq!(pool.load(7, || panic!()), Some(0));
            assert!(pool.release(7));
        }
        assert_eq!(pool.hits, 20);
        assert_eq!(pool.finish(), Some(7));
        assert_eq!(pool.finish(), None);
        assert_eq!(pool.borrow(|_| panic!()), None);
    }

    #[test]
    fn final_borrow_is_closed_by_the_driver() {
        let mut pool = Pool {
            handle: 123,
            borrowed: true,
            ..Default::default()
        };
        assert_eq!(pool.finish(), None);
        assert_eq!(pool.load(123, || panic!()), None);
        assert!(!pool.release(123));
        assert_eq!(pool.handle, 0);
    }

    #[test]
    fn restore_cannot_clobber_another_lookup() {
        let word = AtomicU32::new(12);
        let slot = Slot {
            at: word.as_ptr() as usize,
            original: 12,
            replacement: 900,
        };
        assert!(slot.exchange(12, 900));
        assert!(!slot.exchange(12, 900));
        assert!(slot.exchange(900, 12));
        assert_eq!(word.load(Acquire), 12);
        word.store(88, Release);
        assert!(!slot.exchange(900, 12));
        assert_eq!(word.load(Acquire), 88);
    }

    #[test]
    #[ignore = "reads the installed NVIDIA library without modifying it"]
    fn native_nvapi_export_agrees_with_driver_file() {
        use windows_sys::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
        unsafe {
            let dll = LoadLibraryExW(
                windows_sys::core::w!("nvapi64.dll"),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            assert!(!dll.is_null());
            let addr = GetProcAddress(dll, c"nvapi_QueryInterface".as_ptr().cast()).unwrap() as usize;
            let slot = Slot::find(addr, dll as usize + 0x1000_0000).unwrap();
            assert_eq!((slot.at as *const u32).read(), slot.original);
            assert!(Slot::find(addr - 1, dll as usize + 0x1000_0000).is_none());
            assert!(Slot::find(addr, dll as usize - 1).is_none());
        }
    }
}
