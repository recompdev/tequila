//! Mods that wait to be told of the title's load with `LdrRegisterDllNotification`, as some translation mods do. Deferred mods load after the title is mapped
//! (and hooked), so Windows never tells them of it.
//!
//! Such a mod is recognised by its file naming both the registration and `larp-image-`. While it loads, its own import of `GetProcAddress` (nobody
//! else's) is pointed at ours, which hands it a registration that also remembers the callback. Once `LoadLibrary` has returned, the callback is told of
//! the mapped image once. `LARP_MODS_TITLE_WATCH=0` loads such a mod like the others.
use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

const LOADED: u32 = 1;

/// `UNICODE_STRING`.
#[repr(C)]
struct Name {
    length: u16,
    capacity: u16,
    text: *const u16,
}

/// `LDR_DLL_LOADED_NOTIFICATION_DATA`.
#[repr(C)]
struct LoadedData {
    flags: u32,
    full_name: *const Name,
    base_name: *const Name,
    base: usize,
    size: u32,
}
const _: () =
    assert!(size_of::<LoadedData>() == 40 && std::mem::offset_of!(LoadedData, size) == 32);

type Callback = unsafe extern "system" fn(u32, *const LoadedData, *mut c_void);
type Register =
    unsafe extern "system" fn(u32, Option<Callback>, *mut c_void, *mut *mut c_void) -> i32;
type Unregister = unsafe extern "system" fn(*mut c_void) -> i32;

static REGISTER: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// The file name of the mod being loaded on this thread.
    static TARGET: RefCell<Option<Vec<u16>>> = const { RefCell::new(None) };
    static REDIRECTED: Cell<bool> = const { Cell::new(false) };
    static WAITING: RefCell<Vec<(Callback, *mut c_void)>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn enabled() -> bool {
    !std::env::var("LARP_MODS_TITLE_WATCH").is_ok_and(|v| super::asks_off(&v))
}

/// Whether the library's file names both the loader's notification registration and the mapped title image (`larp-image-<hash>.dll`), in ASCII or
/// UTF-16. Compilers can keep only the start of a compared name as a constant, so eight bytes of it are looked for.
fn names_title_load_watch(bytes: &[u8]) -> bool {
    let has = |needle: &[u8]| bytes.windows(needle.len()).any(|at| at == needle);
    let image = b"larp-ima";
    let wide: Vec<u8> = image.iter().flat_map(|&c| [c, 0]).collect();
    has(b"LdrRegisterDllNotification") && (has(image) || has(&wide))
}

/// The mapped title image, as a watcher is told of it.
#[derive(Clone, Copy)]
pub(crate) struct TitleImage<'a> {
    /// The file Windows mapped it from.
    pub path: &'a Path,
    pub base: usize,
    /// Its `SizeOfImage`.
    pub size: u32,
}

/// Around the `LoadLibrary` of one mod.
pub(super) struct Watch {
    cookie: *mut c_void,
    unregister: Unregister,
}

/// A function of `ntdll.dll`'s.
fn ntdll(name: &CStr) -> Option<unsafe extern "system" fn() -> isize> {
    let module: Vec<u16> = "ntdll.dll".encode_utf16().chain([0]).collect();
    // SAFETY: terminated names; ntdll stays loaded.
    unsafe { GetProcAddress(GetModuleHandleW(module.as_ptr()), name.as_ptr().cast()) }
}

/// Watches for `path` to be mapped on this thread, if it is such a mod.
pub(super) fn before(path: &Path, enabled: bool) -> Option<Watch> {
    if !enabled || !std::fs::read(path).is_ok_and(|bytes| names_title_load_watch(&bytes)) {
        return None;
    }
    // SAFETY: the documented signatures of these exports.
    let (register, unregister) = unsafe {
        (
            std::mem::transmute::<unsafe extern "system" fn() -> isize, Register>(ntdll(
                c"LdrRegisterDllNotification",
            )?),
            std::mem::transmute::<unsafe extern "system" fn() -> isize, Unregister>(ntdll(
                c"LdrUnregisterDllNotification",
            )?),
        )
    };
    TARGET.with_borrow_mut(|target| {
        *target = path
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase().encode_utf16().collect())
    });
    REDIRECTED.set(false);
    WAITING.with_borrow_mut(Vec::clear);
    let mut cookie = std::ptr::null_mut();
    // SAFETY: our callback takes what Windows gives, and is unregistered when the load is over.
    if unsafe { register(0, Some(mapped), std::ptr::null_mut(), &mut cookie) } < 0 {
        tracing::warn!(path = %path.display(), "mods: cannot watch for the title watcher to be mapped");
        return None;
    }
    Some(Watch { cookie, unregister })
}

impl Watch {
    /// The load is over. Tells the callbacks the mod registered of the title.
    ///
    /// # Safety
    /// `image` describes a mapped image, and the mod stays loaded if `loaded`.
    pub(super) unsafe fn after(self, path: &Path, loaded: bool, image: TitleImage) {
        // SAFETY: the cookie of our registration.
        unsafe { (self.unregister)(self.cookie) };
        TARGET.with_borrow_mut(|target| *target = None);
        let waiting = WAITING.with_borrow_mut(std::mem::take);
        if !loaded {
            return;
        }
        if !REDIRECTED.get() || waiting.is_empty() {
            tracing::warn!(path = %path.display(), redirected = REDIRECTED.get(), "mods: title watcher registered nothing we can answer");
            return;
        }
        for (callback, context) in waiting {
            // SAFETY: what the mod registered, told as Windows tells it.
            unsafe { tell(callback, context, image) };
        }
        tracing::info!(path = %path.display(), size = format_args!("{:#x}", image.size), "mods: title watcher told of the title image");
    }
}

/// # Safety
/// `callback` is a live notification callback that was registered with `context`.
unsafe fn tell(callback: Callback, context: *mut c_void, image: TitleImage) {
    let terminated =
        |text: &std::ffi::OsStr| -> Vec<u16> { text.encode_wide().chain([0]).collect() };
    let full = terminated(image.path.as_os_str());
    let short = terminated(image.path.file_name().unwrap_or_default());
    let name = |text: &[u16]| Name {
        length: ((text.len() - 1) * 2) as u16,
        capacity: (text.len() * 2) as u16,
        text: text.as_ptr(),
    };
    let (full_name, base_name) = (name(&full), name(&short));
    let data = LoadedData {
        flags: 0,
        full_name: &full_name,
        base_name: &base_name,
        base: image.base,
        size: image.size,
    };
    // SAFETY: everything the data points at outlives the call.
    unsafe { callback(LOADED, &data, context) };
}

/// Windows has mapped a library and bound its imports, and has not run it yet. (Under the loader's lock.)
unsafe extern "system" fn mapped(reason: u32, data: *const LoadedData, _: *mut c_void) {
    // SAFETY: Windows' data, for the length of this call.
    let Some(data) = (unsafe { data.as_ref() }) else {
        return;
    };
    // SAFETY: as above.
    let Some(name) = (unsafe { data.base_name.as_ref() }) else {
        return;
    };
    if reason != LOADED || name.text.is_null() {
        return;
    }
    // SAFETY: a counted string of so many bytes.
    let name = String::from_utf16_lossy(unsafe {
        std::slice::from_raw_parts(name.text, usize::from(name.length) / 2)
    })
    .to_lowercase();
    if TARGET.with_borrow(|target| {
        target
            .as_ref()
            .is_some_and(|wanted| name.encode_utf16().eq(wanted.iter().copied()))
    }) {
        // SAFETY: a mapped image of so many bytes.
        REDIRECTED.set(unsafe { redirect(data.base, data.size as usize) });
    }
}

/// Points the image's own import of `GetProcAddress` at ours. False if it has none that is bound.
///
/// # Safety
/// An image of `size` bytes is mapped at `base`, and nothing of it runs.
unsafe fn redirect(base: usize, size: usize) -> bool {
    // SAFETY: reads stay within the image.
    let read = |at: usize| -> Option<u64> {
        (at.checked_add(8)? <= size)
            .then(|| unsafe { ((base + at) as *const u64).read_unaligned() })
    };
    let half = |at: usize| read(at).map(|value| value as u32 as usize);
    let Some(directory) = half(0x3C)
        .and_then(|pe| half(pe + 0x90))
        .filter(|&rva| rva != 0)
    else {
        return false;
    };
    let mut redirected = false;
    for descriptor in (directory..size).step_by(20) {
        let (Some(names), Some(slots)) = (half(descriptor), half(descriptor + 16)) else {
            break;
        };
        if slots == 0 {
            break;
        }
        if names == 0 {
            continue;
        }
        for i in (0..size).step_by(8) {
            let Some(thunk) = read(names + i).filter(|&t| t != 0) else {
                break;
            };
            let wanted = b"GetProcAddress\0";
            let at = thunk as usize + 2;
            // (By ordinal the top bit is set, and the place is outside the image.)
            if at.checked_add(wanted.len()).is_none_or(|end| end > size)
                // SAFETY: checked just above.
                || unsafe { std::slice::from_raw_parts((base + at) as *const u8, wanted.len()) } != wanted
            {
                continue;
            }
            // Unbound, the slot still says what the name's table says.
            if read(slots + i).is_none_or(|bound| bound == thunk) {
                return false;
            }
            let slot = (base + slots + i) as *mut usize;
            let mut old = 0;
            // SAFETY: the image's aligned import slot.
            unsafe {
                if VirtualProtect(slot.cast(), 8, PAGE_READWRITE, &mut old) == 0 {
                    return false;
                }
                slot.write_volatile(get_proc_address as *const () as usize);
                VirtualProtect(slot.cast(), 8, old, &mut old);
            }
            redirected = true;
        }
    }
    redirected
}

/// `GetProcAddress` as a title watcher sees it.
unsafe extern "system" fn get_proc_address(module: *mut c_void, name: *const u8) -> usize {
    // SAFETY: the caller's arguments, as they are.
    let found = unsafe { GetProcAddress(module, name) }.map_or(0, |f| f as usize);
    // (Below this it is an ordinal, not a name.)
    if found == 0 || name as usize <= 0xFFFF {
        return found;
    }
    // SAFETY: a terminated name, which Windows just read.
    if unsafe { CStr::from_ptr(name.cast()) } != c"LdrRegisterDllNotification"
        || ntdll(c"LdrRegisterDllNotification").is_none_or(|f| f as usize != found)
    {
        return found;
    }
    REGISTER.store(found, Ordering::Release);
    register as *const () as usize
}

/// Windows' registration, which also remembers the callback for the title.
unsafe extern "system" fn register(
    flags: u32,
    callback: Option<Callback>,
    context: *mut c_void,
    cookie: *mut *mut c_void,
) -> i32 {
    // SAFETY: only handed out once the real one is known.
    let real: Register =
        unsafe { std::mem::transmute::<usize, Register>(REGISTER.load(Ordering::Acquire)) };
    // SAFETY: the caller's arguments, as they are.
    let status = unsafe { real(flags, callback, context, cookie) };
    if let Some(callback) = callback.filter(|_| status >= 0) {
        WAITING.with_borrow_mut(|waiting| waiting.push((callback, context)));
    }
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    fn title(path: &Path) -> TitleImage<'_> {
        TitleImage {
            path,
            base: 0x1_4000_0000,
            size: 0xB07_3000,
        }
    }

    #[test]
    fn only_a_mod_naming_the_registration_and_the_title_image_is_watched() {
        let register = b"\0LdrRegisterDllNotification\0".as_slice();
        let wide: Vec<u8> = "larp-image-"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert!(names_title_load_watch(
            &[register, b"H\xb8larp-imaH3"].concat()
        ));
        assert!(names_title_load_watch(&[register, &wide].concat()));
        assert!(!names_title_load_watch(register));
        assert!(!names_title_load_watch(b"larp-image-"));
        assert!(!names_title_load_watch(b""));

        let folder = std::env::temp_dir().join(format!("title-watch-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let watcher = folder.join("watcher.dll");
        let plain = folder.join("plain.dll");
        std::fs::write(&watcher, "LdrRegisterDllNotification larp-image-").unwrap();
        std::fs::write(&plain, "LdrRegisterDllNotification").unwrap();
        assert!(before(&plain, true).is_none());
        assert!(before(&folder.join("missing.dll"), true).is_none());
        assert!(before(&watcher, false).is_none());
        let watch = before(&watcher, true).unwrap();
        // SAFETY: nothing was loaded, so nothing is told.
        unsafe { watch.after(&watcher, false, title(&watcher)) };
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn switch_turns_it_off() {
        // A process of its own, since others read the environment.
        if let Ok(expected) = std::env::var("TITLE_WATCH_EXPECTED") {
            assert_eq!(enabled(), expected == "on");
            return;
        }
        for (value, expected) in [("0", "off"), ("off", "off"), ("1", "on")] {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "mods::title_watch::tests::switch_turns_it_off"])
                .env("LARP_MODS_TITLE_WATCH", value)
                .env("TITLE_WATCH_EXPECTED", expected)
                .status()
                .unwrap();
            assert!(status.success(), "{value}");
        }
    }

    static TOLD: std::sync::Mutex<Vec<(u32, String, String, usize, u32, usize)>> =
        std::sync::Mutex::new(Vec::new());

    unsafe extern "system" fn record(reason: u32, data: *const LoadedData, context: *mut c_void) {
        // SAFETY: what `tell` passes, read at the offsets a mod reads.
        unsafe {
            let at = |offset: usize| data.cast::<u8>().add(offset);
            let text = |offset: usize| {
                let name = at(offset).cast::<*const Name>().read();
                String::from_utf16_lossy(std::slice::from_raw_parts(
                    (*name).text,
                    usize::from((*name).length) / 2,
                ))
            };
            TOLD.lock().unwrap().push((
                reason,
                text(8),
                text(0x10),
                at(0x18).cast::<usize>().read(),
                at(0x20).cast::<u32>().read(),
                context as usize,
            ));
        }
    }

    #[test]
    fn the_callback_is_told_of_the_mapped_image_as_windows_would() {
        let path = Path::new(r"C:\cache\images\larp-image-b99f876b74d4a77f.dll");
        // SAFETY: the callback only records.
        unsafe { tell(record, 7 as *mut c_void, title(path)) };
        let told = TOLD.lock().unwrap().pop().unwrap();
        assert_eq!(told.1, path.to_str().unwrap());
        assert_eq!(
            (told.0, told.2.as_str(), told.3, told.4, told.5),
            (
                1,
                "larp-image-b99f876b74d4a77f.dll",
                0x1_4000_0000,
                0xB07_3000,
                7
            )
        );
    }

    #[test]
    fn only_the_registration_is_answered_with_ours() {
        let module: Vec<u16> = "ntdll.dll".encode_utf16().chain([0]).collect();
        // SAFETY: terminated names; our own callback, unregistered at once.
        unsafe {
            let ntdll = GetModuleHandleW(module.as_ptr());
            assert_eq!(
                get_proc_address(ntdll, c"LdrRegisterDllNotification".as_ptr().cast()),
                register as *const () as usize
            );
            let other = c"LdrUnregisterDllNotification".as_ptr().cast();
            assert_eq!(
                get_proc_address(ntdll, other),
                GetProcAddress(ntdll, other).unwrap() as usize
            );
            // Through ours the real registration still happens, and the callback waits.
            let mut cookie = std::ptr::null_mut();
            assert_eq!(
                register(0, Some(record), std::ptr::null_mut(), &mut cookie),
                0
            );
            assert!(!cookie.is_null());
            let unregister = std::mem::transmute::<unsafe extern "system" fn() -> isize, Unregister>(
                super::ntdll(c"LdrUnregisterDllNotification").unwrap(),
            );
            assert_eq!(unregister(cookie), 0);
        }
        assert_eq!(WAITING.with_borrow_mut(std::mem::take).len(), 1);
    }
}
