//! After imports have been bound, give classic plugins a bounded opportunity to
//! identify the title. Plugins may subscribe through the game's own XApuEnqueueCommand
//! import. No plugin is loaded here and no import is written here.
use super::{PeSizeRestore, mapped_image_size, patch_pe_size_of_image};
use larp_loader::LoadedImage;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;
use windows_sys::Win32::Foundation::FreeLibrary;
use windows_sys::Win32::System::{
    LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GetModuleFileNameW, GetModuleHandleExW,
    },
    Memory::{
        MEM_COMMIT, MEM_IMAGE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE, PAGE_EXECUTE_READ,
        PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, VirtualQuery,
    },
};

fn has_plugins(list: Option<&super::Loaded>, host: bool) -> bool {
    list.is_some_and(|v| host || !v.mods.is_empty() || !v.proxies.is_empty())
}

fn window_ms(value: Option<&str>) -> u64 {
    value
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(500)
        .min(3000)
}

fn allowed(path: &Path, dirs: &[PathBuf], roots: &[PathBuf]) -> bool {
    let Some(ext) = path.extension() else {
        return false;
    };
    let asi = ext.eq_ignore_ascii_case("asi");
    (asi || ext.eq_ignore_ascii_case("dll"))
        && (dirs.iter().any(|d| path.starts_with(d))
            || (asi && roots.iter().any(|d| Some(d.as_path()) == path.parent())))
}

fn mod_path(path: &Path) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(dir) = exe.parent() else {
        return false;
    };
    let roots: Vec<_> = [Some(dir), super::tequilas(dir)]
        .into_iter()
        .flatten()
        .filter_map(|p| p.canonicalize().ok())
        .collect();
    let extra = std::env::var_os("LARP_MODS_DIR")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from);
    let dirs: Vec<_> = super::dirs_of(extra, Some(dir))
        .into_iter()
        .chain(roots.iter().map(|p| p.join("plugins")))
        .filter_map(|d| d.canonicalize().ok())
        .collect();
    path.canonicalize()
        .is_ok_and(|p| allowed(&p, &dirs, &roots))
}

// Only an executable address in a loaded plugin image can receive a command.
// Hold one OS reference to each accepted image for the lifetime of the process:
// later plugins can legitimately forward to earlier ones.
fn retain_plugin(target: usize) -> Option<PathBuf> {
    let mut owner = std::ptr::null_mut();
    // SAFETY: FROM_ADDRESS treats target as an address, not a string.
    if unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
            target as _,
            &mut owner,
        )
    } == 0
    {
        return None;
    }
    let mut info = MEMORY_BASIC_INFORMATION::default();
    let code = PAGE_EXECUTE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY;
    // SAFETY: query only, using the size of the local buffer.
    let ok = unsafe {
        VirtualQuery(
            target as _,
            &mut info,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    } != 0
        && info.AllocationBase == owner
        && info.State == MEM_COMMIT
        && info.Type == MEM_IMAGE
        && info.Protect & PAGE_GUARD == 0
        && info.Protect & code != 0;
    let mut buf = vec![0u16; 32768];
    // SAFETY: owner is held and the buffer has the given capacity.
    let n = unsafe { GetModuleFileNameW(owner, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    let path = (ok && n > 0 && n < buf.len())
        .then(|| PathBuf::from(std::ffi::OsString::from_wide(&buf[..n])))
        .filter(|p| mod_path(p));
    static HELD: Mutex<Vec<usize>> = Mutex::new(Vec::new());
    if path.is_some() {
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        if !held.contains(&(owner as usize)) {
            held.push(owner as usize);
            return path;
        }
    }
    // SAFETY: balance this lookup only. The first accepted reference is retained.
    unsafe { FreeLibrary(owner) };
    path
}

// The listener reads a packed Opus command during the call, never the PCM.
// Keep the real Native decoder responsible for all decoding and output.
#[repr(C, packed)]
struct Notification {
    kind: u32,
    stream: u32,
    sequence: u32,
    options: u32,
    context: u64,
    pitch: [f32; 2],
    first_frame: u32,
    frame_count: u32,
    input_length: u32,
    input: *const u8,
}
const _: () = assert!(
    std::mem::offset_of!(Notification, input_length) == 40
        && std::mem::offset_of!(Notification, input) == 44
);
type Receive = unsafe extern "system" fn(usize, *const Notification, *mut u32) -> i32;

// Only the head of the chain is called. Plugins forward through their own
// saved predecessor. Replaying a command to every known plugin duplicates it.
struct Listener {
    slot: &'static AtomicUsize,
    original: usize,
    seen: AtomicUsize,
    active: AtomicUsize,
}
static LISTENER: OnceLock<Listener> = OnceLock::new();
impl Listener {
    fn new(slot: &'static AtomicUsize, original: usize) -> Self {
        Self {
            slot,
            original,
            seen: AtomicUsize::new(original),
            active: AtomicUsize::new(0),
        }
    }
    fn refresh(&self, check: impl FnOnce(usize) -> bool) {
        let now = self.slot.load(Ordering::Acquire);
        if self.seen.load(Ordering::Acquire) == now {
            return;
        }
        self.active.store(0, Ordering::Release);
        if now != 0
            && now != self.original
            && check(now)
            && self.slot.load(Ordering::Acquire) == now
        {
            self.active.store(now, Ordering::Release);
        }
        self.seen.store(now, Ordering::Release);
    }
    fn notify(&self, stream: u32, packet: Option<&[u8]>) -> bool {
        let target = self.active.load(Ordering::Acquire);
        if target == 0 || target != self.slot.load(Ordering::Acquire) {
            return false;
        }
        let (kind, input, input_length) = match packet {
            Some(bytes) if (1..=1276).contains(&bytes.len()) => {
                (3, bytes.as_ptr(), bytes.len() as u32)
            }
            Some(_) => return false,
            None => (5, std::ptr::null(), 0),
        };
        let request = Notification {
            kind,
            stream,
            sequence: 0,
            options: 0,
            context: 0,
            pitch: [1.0; 2],
            first_frame: 0,
            frame_count: 0,
            input_length,
            input,
        };
        let mut count = 0;

        // SAFETY: the owner of the registered XApuEnqueueCommand entry is
        // retained. Its ABI requires synchronous use of the command and input.
        unsafe {
            let receive = std::mem::transmute::<usize, Receive>(target);
            receive(1, &request, &mut count);
        }
        true
    }
}

// At startup and once per frame. An unchanged slot costs two atomic reads.
// The audio thread never resolves a module, accesses files or takes this lock.
pub(crate) fn refresh() {
    if let Some(listener) = LISTENER.get() {
        listener.refresh(|target| {
            if let Some(path) = retain_plugin(target) {
                tracing::info!(plugin=?path.file_name(),"mods: Native Opus listener registered");
                true
            } else {
                tracing::warn!("mods: skipping unrecognized audio listener");
                false
            }
        });
    }
}
fn relay(stream: u32, packet: Option<&[u8]>) {
    if LISTENER.get().is_some_and(|l| l.notify(stream, packet)) && packet.is_some() {
        static FIRST: std::sync::Once = std::sync::Once::new();
        FIRST.call_once(|| tracing::info!("mods: first Native Opus packet delivered"));
    }
}

fn audio_slot(image: &LoadedImage) -> Option<&'static AtomicUsize> {
    let info = image.info();
    let entry = info
        .imports
        .iter()
        .filter(|m| m.dll.eq_ignore_ascii_case("xapu.dll"))
        .flat_map(|m| &m.entries)
        .find(|e| e.symbol.to_string() == "XApuEnqueueCommand")?;
    let rva = entry.iat_slot_rva as usize;
    if rva == 0 || rva % 8 != 0 || rva + 8 > info.size_of_image as usize {
        return None;
    }
    // SAFETY: aligned, bound import in the permanently mapped main program.
    Some(unsafe { &*((image.base() + rva) as *const AtomicUsize) })
}

pub(crate) fn start(image: &LoadedImage) {
    if !has_plugins(super::LOADED.get(), super::module_loaded("vise_core.dll"))
        || larp_modman::env_off()
        || !super::compat_enabled()
        || [
            "LARP_MOD_PE_COMPAT",
            "TEQUILA_LATE_PLUGINS",
            "TEQUILA_SUBTITLES_PLUS",
        ]
        .iter()
        .any(|k| std::env::var(k).is_ok_and(|s| super::asks_off(&s)))
    {
        return;
    }
    // start::set_up has already checked the original title against this build.
    let base = image.base();
    if base == 0 || base != super::process_base() {
        return;
    }
    let original = image.info().size_of_image;
    let Some(mapped) = mapped_image_size(base).map(|s| s as u32) else {
        return;
    };
    if original == 0 || mapped < original {
        return;
    }
    let ms = window_ms(std::env::var("TEQUILA_PLUGIN_WINDOW_MS").ok().as_deref());
    if ms > 0 && mapped == original && super::title_size::holds(base) {
        // The size is the title's already; late plugins still get their time before it starts.
        tracing::info!(ms, "mods: title available to late plugins after import binding");
        std::thread::sleep(Duration::from_millis(ms));
    } else if ms > 0 && mapped > original {
        match patch_pe_size_of_image(base, original) {
            Ok(()) => {
                let _guard = PeSizeRestore {
                    base,
                    mapped_size: mapped,
                };
                tracing::info!(
                    ms,
                    "mods: title available to late plugins after import binding"
                );
                std::thread::sleep(Duration::from_millis(ms));
            }
            Err(e) => tracing::warn!("mods: late plugin window unavailable: {e}"),
        }
    }
    if std::env::var("TEQUILA_MOD_AUDIO").is_ok_and(|s| super::asks_off(&s)) {
        return;
    }
    if let Some(slot) = audio_slot(image) {
        if LISTENER
            .set(Listener::new(slot, tequila_sound::enqueue_address()))
            .is_ok()
        {
            refresh();
            tequila_sound::observe_opus(relay);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_modded_sessions_and_bounded_wait() {
        let mut list = super::super::Loaded::default();
        assert!(!has_plugins(None, true));
        assert!(!has_plugins(Some(&list), false));
        assert!(has_plugins(Some(&list), true));
        list.mods.push("example.dll".into());
        assert!(has_plugins(Some(&list), false));
        assert_eq!(window_ms(None), 500);
        assert_eq!(window_ms(Some("0")), 0);
        assert_eq!(window_ms(Some("999999")), 3000);
    }
    #[test]
    fn mod_folders_and_versions() {
        let roots = [PathBuf::from("game"), PathBuf::from("game/native")];
        let dirs = [
            PathBuf::from("game/native/plugins"),
            PathBuf::from("game/mods"),
        ];
        for name in [
            "game/native/plugins/Example2.asi",
            "game/native/plugins/SubtitlesPlus.asi",
            "game/mods/Other.DLL",
            "game/native/Voice.ASI",
        ] {
            assert!(allowed(Path::new(name), &dirs, &roots));
        }
        for name in [
            "game/native/engine.dll",
            "game/native/plugins/extra.exe",
            "game/mods-other/audio.dll",
            "unrelated/mod.asi",
        ] {
            assert!(!allowed(Path::new(name), &dirs, &roots));
        }
        assert!(retain_plugin(mod_folders_and_versions as *const () as usize).is_none());
    }
    #[test]
    fn chained_plugins_and_late_changes() {
        static SLOT: AtomicUsize = AtomicUsize::new(1);
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "system" fn a(_: usize, _: *const Notification, _: *mut u32) -> i32 {
            COUNT.fetch_add(1, Ordering::Relaxed);
            0
        }
        unsafe extern "system" fn b(c: usize, p: *const Notification, n: *mut u32) -> i32 {
            COUNT.fetch_add(10, Ordering::Relaxed);
            unsafe { a(c, p, n) }
        }
        let l = Listener::new(&SLOT, 1);
        let first = a as Receive as usize;
        let second = b as Receive as usize;
        for (addr, expected) in [
            (1, 0),
            (first, 1),
            (second, 12),
            (first, 13),
            (2, 13),
            (0, 13),
            (1, 13),
        ] {
            SLOT.store(addr, Ordering::Release);
            assert!(!l.notify(5, None));
            l.refresh(|p| p == first || p == second);
            l.refresh(|_| panic!("revalidated an unchanged entry"));
            l.notify(5, Some(&[1, 2]));
            assert_eq!(COUNT.load(Ordering::Relaxed), expected);
        }
    }
    #[test]
    fn packed_delivery_reset_and_detach() {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        static SLOT: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "system" fn receive(_: usize, p: *const Notification, _: *mut u32) -> i32 {
            // SAFETY: the test invokes this only through Listener::notify.
            let p = unsafe { &*p };
            if p.stream == 8 && p.kind == 5 && p.input.is_null() {
                COUNT.fetch_add(10, Ordering::Relaxed);
            }
            if p.stream == 8
                && p.kind == 3
                && p.input_length == 3
                && unsafe { std::slice::from_raw_parts(p.input, 3) } == [9, 7, 5]
            {
                COUNT.fetch_add(1, Ordering::Relaxed);
            }
            0
        }
        let l = Listener::new(&SLOT, 0);
        SLOT.store(receive as Receive as usize, Ordering::Release);
        l.refresh(|_| true);
        l.notify(8, Some(&[9, 7, 5]));
        l.notify(8, None);
        l.notify(8, Some(&[]));
        SLOT.store(0, Ordering::Release);
        l.notify(8, Some(&[9, 7, 5]));
        assert_eq!(COUNT.load(Ordering::Relaxed), 11);
    }
}
