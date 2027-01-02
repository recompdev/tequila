//! Places in programs by name: `ntdll.dll!NtWaitForSingleObject+0x14` where the library says what lies there, else `library+0x123`.
use std::collections::HashMap;

/// Further behind a function's beginning than this it is more likely another one, which the library does not name.
const NEAR: u32 = 0x2000;

/// The names of each library met so far, by their place in it.
#[derive(Default)]
pub(super) struct Places(HashMap<usize, Vec<(u32, String)>>);

impl Places {
    pub(super) fn said(&mut self, address: u64) -> String {
        let plain = larp_loader::locate(address as usize);
        // (`name+0x123`; without a library there is only the number.)
        let Some((library, at)) = plain.rsplit_once("+0x").and_then(|(library, at)| Some((library, u32::from_str_radix(at, 16).ok()?))) else { return plain };
        if !library.to_ascii_lowercase().ends_with(".dll") {
            return plain;
        }
        let base = address as usize - at as usize;
        // SAFETY: a library that is loaded: `locate` found it there. (Those on a thread's stack do not go.)
        let names = self.0.entry(base).or_insert_with(|| unsafe { names(base) });
        match names[..names.partition_point(|n| n.0 <= at)].last().filter(|n| at - n.0 < NEAR) {
            Some((from, name)) if *from == at => format!("{library}!{name}"),
            Some((from, name)) => format!("{library}!{name}+{:#x}", at - from),
            None => plain,
        }
    }
}

/// What a library exports by name, in the order of the places.
///
/// # Safety
/// It is loaded at `base`, and stays.
unsafe fn names(base: usize) -> Vec<(u32, String)> {
    // SAFETY: the caller's; the headers say where the tables are and how long, and Windows has read the same ones.
    unsafe {
        let small = |at: usize| ((base + at) as *const u32).read_unaligned();
        let header = small(0x3c) as usize;
        let (table, bytes) = (small(header + 0x88) as usize, small(header + 0x8c));
        if table == 0 || bytes == 0 {
            return Vec::new();
        }
        let [count, functions, names, numbers] = [0x18, 0x1c, 0x20, 0x24].map(|at| small(table + at) as usize);
        let mut all: Vec<(u32, String)> = (0..count)
            .map(|i| {
                let number = ((base + numbers + i * 2) as *const u16).read_unaligned();
                let name = std::ffi::CStr::from_ptr((base + small(names + i * 4) as usize) as *const _);
                (small(functions + usize::from(number) * 4), name.to_string_lossy().into_owned())
            })
            .collect();
        all.sort_unstable();
        // (Several names of one place: the first will do.)
        all.dedup_by_key(|n| n.0);
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_function_of_windows_has_its_name() {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        // SAFETY: a library every program has.
        let at = unsafe { GetProcAddress(GetModuleHandleW(windows_sys::core::w!("ntdll.dll")), c"NtWaitForSingleObject".as_ptr().cast()) }.unwrap() as usize as u64;
        let mut places = Places::default();
        // (Windows has the same place under a second name.)
        let said = places.said(at + 0x14);
        assert!(["ntdll.dll!NtWaitForSingleObject+0x14", "ntdll.dll!ZwWaitForSingleObject+0x14"].contains(&&*said), "{said}");
        assert!(places.said(a_function_of_windows_has_its_name as *const () as u64).contains("+0x"));
        assert_eq!(places.said(0x10), "0x10");
    }
}
