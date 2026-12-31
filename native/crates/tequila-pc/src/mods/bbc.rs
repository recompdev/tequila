//! Native starts with the title already mapped. Plugins which normally wait for
//! a runner to map it can instead use the BBC loader's explicit startup ABI.
use std::path::{Path, PathBuf};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

type Init = unsafe extern "C" fn(usize, u32);
mod assets;

#[derive(Default)]
pub(crate) struct Pending(Vec<(PathBuf, Init)>);

fn settings(program: &Path, plugins: &[(PathBuf, Init)]) -> Option<PathBuf> {
    let root = super::tequilas(program).unwrap_or(program);
    // Prefer the normal host configuration. A package imported as a unit can
    // also have its INI alongside the DLL. Never move or rewrite either one.
    [program, root]
        .into_iter()
        .chain(plugins.iter().filter_map(|(p, _)| p.parent()))
        .map(|dir| dir.join("mods.ini"))
        .find(|p| p.is_file())
}

impl Pending {
    pub(crate) fn active(&self) -> bool {
        !self.0.is_empty()
    }

    fn register(&mut self, path: &Path, init: Init) {
        if !self.0.iter().any(|(_, f)| std::ptr::fn_addr_eq(*f, init)) {
            self.0.push((path.to_owned(), init));
        }
    }

    /// # Safety
    /// The caller retains the loaded DLL for the process lifetime.
    pub(super) unsafe fn consider(&mut self, module: *mut std::ffi::c_void, path: &Path) {
        // SAFETY: only look up the documented entry on this exact active module.
        if let Some(symbol) = unsafe { GetProcAddress(module, c"bbc_mod_init".as_ptr().cast()) } {
            // SAFETY: the BBC loader ABI is extern "C" (title base, TLS index).
            self.register(path, unsafe { std::mem::transmute::<_, Init>(symbol) });
        }
    }

    /// # Safety
    /// The verified title is ready to enter on this thread. Its libraries have
    /// been bound and all collected plugin modules are still loaded.
    pub(crate) unsafe fn start(self, base: usize, tls: Option<u32>, program: &Path) {
        if self.0.is_empty() || base == 0 || base != super::process_base() {
            return;
        }
        let Some(slot) = tls.filter(|&v| v != u32::MAX) else {
            tracing::warn!("mods: BBC initialization skipped, title TLS unavailable");
            return;
        };
        // A traditional BBC proxy owns initialization when present. Do not
        // confuse VISE's proxy of the same name with a BBC loader.
        let proxy: Vec<_> = "xinput1_4.dll".encode_utf16().chain(Some(0)).collect();
        // SAFETY: terminated module name; the host retains its proxy.
        let handle = unsafe { GetModuleHandleW(proxy.as_ptr()) };
        if !handle.is_null()
            && unsafe { GetProcAddress(handle, c"bbc_loader_active".as_ptr().cast()) }.is_some()
        {
            tracing::info!("mods: BBC proxy handles plugin initialization");
            return;
        }
        if std::env::var_os("BBC_MODS_INI").is_none_or(|v| v.is_empty())
            && let Some(ini) = settings(program, &self.0)
        {
            tracing::info!(path = %ini.display(), "mods: BBC settings");
            // SAFETY: Windows serializes environment updates. Keep the path
            // available for the plugin's later settings reads and saves.
            unsafe { std::env::set_var("BBC_MODS_INI", ini) };
        }
        assets::prepare(program, &self.0);
        // SAFETY: title imports are bound and the plugins are still resident.
        unsafe { crate::system::storage::prepare() };
        for (path, init) in self.0 {
            tracing::info!(path = %path.display(), slot, "mods: calling bbc_mod_init");
            // SAFETY: startup contract above; consuming Pending calls each once.
            unsafe { init(base, slot) };
            tracing::info!(path = %path.display(), "mods: bbc_mod_init returned");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static CALLS: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());

    unsafe extern "C" fn record(base: usize, slot: u32) {
        CALLS.lock().unwrap().push((base, slot));
    }

    #[test]
    fn native_zero_is_a_valid_tls_slot_and_init_is_once() {
        let host = super::super::process_base();
        let root = std::env::temp_dir().join(format!("bbc-absent-{}", std::process::id()));
        for (base, tls) in [
            (0, Some(0)),
            (host, None),
            (host, Some(u32::MAX)),
            (host, Some(0)),
        ] {
            let mut queue = Pending::default();
            queue.register(&root.join("first.dll"), record);
            queue.register(&root.join("alias.dll"), record);
            assert!(CALLS.lock().unwrap().is_empty());
            // SAFETY: the stub only records its arguments.
            unsafe { queue.start(base, tls, &root) };
        }
        assert_eq!(*CALLS.lock().unwrap(), vec![(host, 0)]);
    }

    #[test]
    fn modules_without_entry_are_ignored() {
        let mut queue = Pending::default();
        // SAFETY: the running test executable remains mapped throughout.
        unsafe {
            queue.consider(
                super::super::process_base() as *mut _,
                Path::new("other.dll"),
            )
        };
        assert!(queue.0.is_empty());
    }

    #[test]
    fn ini_beside_plugin_is_fallback_only() -> std::io::Result<()> {
        let root = std::env::temp_dir().join(format!("bbc-settings-{}", std::process::id()));
        std::fs::create_dir(&root)?;
        let program = root.join("native");
        let mods = root.join("mods");
        std::fs::create_dir(&program)?;
        std::fs::create_dir(&mods)?;
        let entries = [(mods.join("plugin.dll"), record as Init)];
        assert_eq!(settings(&program, &entries), None);
        for dir in [&mods, &root, &program] {
            let ini = dir.join("mods.ini");
            std::fs::write(&ini, "enabled=1")?;
            assert_eq!(settings(&program, &entries), Some(ini));
        }
        std::fs::remove_dir_all(root)
    }
}
