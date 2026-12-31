//! The original title's `OptionalHeader.SizeOfImage` (`0x0B06D000`) in the mapped header, from the program's load until it ends.
//!
//! The PC program maps more than the title did. Plugins and mods that know 1.0.2.1 by its size refuse it then: VISE takes the size from the header
//! when it finds the game, and hands that to `vise_plugin_start_early`. `LARP_MOD_TITLE_SIZE=0` (or `LARP_MOD_PE_COMPAT=0`) keeps the mapped size.
//!
//! Only the header's field changes; Windows' mapping does not. [`crate::system::program`] reads `.pcdata` through the section table.

use std::sync::atomic::{AtomicUsize, Ordering};

/// The image whose header holds the title's size; 0: none.
static HELD: AtomicUsize = AtomicUsize::new(0);

/// `LARP_MOD_TITLE_SIZE`: on unless it asks for off. Allocates nothing.
fn title_size_enabled(env: Option<&str>) -> bool {
    !env.is_some_and(|value| ["0", "off", "false", "no"].iter().any(|off| value.trim().eq_ignore_ascii_case(off)))
}

/// With what `var` says of the environment.
fn allowed<'a>(mut var: impl FnMut(&'static str) -> Option<&'a str>) -> bool {
    ["LARP_MOD_TITLE_SIZE", "LARP_MOD_PE_COMPAT", "LARP_MOD_COMPAT"].into_iter().all(|name| title_size_enabled(var(name)))
        && var(larp_modman::NO_MODS_ENV).is_none_or(|value| value.trim() != "1")
}

pub(super) fn wanted() -> bool {
    super::compat_enabled()
        && !larp_modman::env_off()
        && ["LARP_MOD_TITLE_SIZE", "LARP_MOD_PE_COMPAT"].iter().all(|name| title_size_enabled(std::env::var(name).ok().as_deref()))
}

/// Whether `base`'s header is to stay as it is: nothing that changed it for a while puts the mapped size back.
pub(super) fn holds(base: usize) -> bool {
    base != 0 && HELD.load(Ordering::Acquire) == base
}

/// Puts `original` in the header of the image at `base` for good, if `wanted`.
pub(super) fn hold(base: usize, original: u32, wanted: bool) -> bool {
    if !wanted || base == 0 || original == 0 {
        return false;
    }
    let Some(now) = super::mapped_image_size(base) else { return false };
    if now < u64::from(original) {
        return false;
    }
    if now > u64::from(original)
        && let Err(why) = super::patch_pe_size_of_image(base, original)
    {
        tracing::warn!(error = %why, "mods: could not keep the original title SizeOfImage");
        return false;
    }
    HELD.store(base, Ordering::Release);
    tracing::info!("mods: keeping original title SizeOfImage ({original:#010x}) for mod compatibility (LARP_MOD_TITLE_SIZE=0 restores the mapped size)");
    true
}

/// Whether the size may change while Windows still starts the program. With the FasterMP pair it may not: a Native-aware host checks the mapped
/// size first, and [`hold`] follows it.
fn at_load_allowed<'a>(mut var: impl FnMut(&'static str) -> Option<&'a str>) -> bool {
    var("TEQUILA_FMP_PAIR").is_none_or(str::is_empty) && allowed(var)
}

/// For `tequila_native.dll`'s `DllMain`: allocates nothing (the allocator is not set up yet) and logs nothing.
#[cfg(windows)]
pub fn at_load() {
    use windows_sys::Win32::System::Environment::GetEnvironmentVariableW;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    // One buffer for each name `at_load_allowed` asks for.
    let mut values = [[0u8; 16]; 5];
    let mut free = values.iter_mut();
    let var = move |name: &'static str| {
        let mut wide = [0u16; 32];
        for (to, from) in wide.iter_mut().zip(name.bytes()) {
            *to = u16::from(from);
        }
        let mut value = [0u16; 16];
        // SAFETY: a name with an end (each is shorter than 31), and a buffer of the length named.
        let length = unsafe { GetEnvironmentVariableW(wide.as_ptr(), value.as_mut_ptr(), value.len() as u32) } as usize;
        if length == 0 {
            return None;
        }
        // (Too long for the buffer, or not ASCII: set, and none of the words asked for.)
        let Some(value) = value.get(..length) else { return Some("?") };
        let text = free.next()?;
        for (to, &from) in text.iter_mut().zip(value) {
            *to = u8::try_from(from).ok().filter(u8::is_ascii).unwrap_or(b'?');
        }
        std::str::from_utf8(&text[..length]).ok()
    };
    if !at_load_allowed(var) {
        return;
    }
    // SAFETY: the process's own program, which Windows has mapped.
    let base = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    // SAFETY: as above.
    if base != 0
        && let Some(original) = unsafe { crate::system::program::original_size_of_image(base) }
        && super::mapped_image_size(base).is_some_and(|now| now > u64::from(original))
        && super::patch_pe_size_of_image(base, original).is_ok()
    {
        HELD.store(base, Ordering::Release);
    }
}

#[cfg(not(windows))]
pub fn at_load() {}

#[cfg(test)]
mod tests {
    use super::*;

    const TITLE: u32 = 0x0B06_D000;
    const MAPPED: u32 = 0x0B07_3000;

    #[test]
    fn on_by_default_and_off_when_asked() {
        for on in [None, Some("1"), Some("on"), Some("auto"), Some("")] {
            assert!(title_size_enabled(on), "{on:?}");
        }
        for off in ["0", "off", "false", "no", " OFF "] {
            assert!(!title_size_enabled(Some(off)), "{off:?}");
        }
    }

    #[test]
    fn other_opt_outs_and_the_fastermp_pair() {
        let with = |name: &'static str, value: &'static str| move |asked: &'static str| (asked == name).then_some(value);
        assert!(allowed(|_| None) && at_load_allowed(|_| None));
        for (name, value) in [("LARP_MOD_TITLE_SIZE", "0"), ("LARP_MOD_PE_COMPAT", "0"), ("LARP_MOD_COMPAT", "off"), ("LARP_NO_MODS", "1")] {
            assert!(!allowed(with(name, value)), "{name}");
            assert!(!at_load_allowed(with(name, value)), "{name}");
        }
        // A Native-aware host must find the mapped size: nothing changes it while the program starts.
        assert!(!at_load_allowed(with("TEQUILA_FMP_PAIR", r"C:\game\mods")));
        assert!(allowed(with("TEQUILA_FMP_PAIR", r"C:\game\mods")));
    }

    #[cfg(windows)]
    fn page(test: impl FnOnce(usize)) {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        // SAFETY: a page of our own, given back below.
        let at = unsafe { VirtualAlloc(std::ptr::null(), 0x1000, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) };
        assert!(!at.is_null());
        // SAFETY: the page just made.
        let head = unsafe { std::slice::from_raw_parts_mut(at.cast::<u8>(), 0x1000) };
        head[0x3c..0x40].copy_from_slice(&0x100u32.to_le_bytes());
        head[0x100..0x104].copy_from_slice(b"PE\0\0");
        head[0x150..0x154].copy_from_slice(&MAPPED.to_le_bytes());
        // (The system may hand out the last test's address again.)
        HELD.store(0, Ordering::Release);
        test(at as usize);
        // SAFETY: as above.
        unsafe { VirtualFree(at, 0, MEM_RELEASE) };
    }

    #[cfg(windows)]
    #[test]
    fn a_held_size_stays_when_a_temporary_window_ends() {
        use super::super::{PeSizeRestore, mapped_image_size};
        page(|base| {
            // As `frame_client_changed(false)` and the other guards end: by dropping.
            let guard = PeSizeRestore { base, mapped_size: MAPPED };
            assert!(hold(base, TITLE, true));
            drop(guard);
            assert_eq!(mapped_image_size(base), Some(u64::from(TITLE)));
        });
        page(|base| {
            // `LARP_MOD_PE_COMPAT=0` or `LARP_MOD_TITLE_SIZE=0`: not held, and a window puts the mapped size back.
            assert!(!hold(base, TITLE, false));
            assert_eq!(mapped_image_size(base), Some(u64::from(MAPPED)));
            super::super::patch_pe_size_of_image(base, TITLE).unwrap();
            drop(PeSizeRestore { base, mapped_size: MAPPED });
            assert_eq!(mapped_image_size(base), Some(u64::from(MAPPED)));
        });
    }
}
