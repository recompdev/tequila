//! Large pages for our own allocator (`LARP_LARGE_PAGES`), as Tequila has them (`crates/larp-core/src/large_pages.rs`, adapted there from
//! larp-more-better v0.6.3, GPL-3.0-or-later): one stretch of 128 MiB that is there as a whole and stays, given to the allocator as its first.
//!
//! Windows gives such pages only to an account that may lock memory ("Lock pages in memory", which nobody has by himself), and only while there are
//! 2 MiB in a row to be had. Without either the allocator has its usual pages, and nothing is said: that is how it is on nearly every PC.
use std::ffi::{OsStr, c_void};
use std::ptr::{NonNull, null, null_mut};

pub const ENV: &str = "LARP_LARGE_PAGES";
pub const PURGE_ENV: &str = "LARP_MIMALLOC_PURGE_MS";
pub const DEFAULT_PURGE_LOW_RAM_MS: std::ffi::c_long = 200;
pub const DEFAULT_PURGE_HIGH_RAM_MS: std::ffi::c_long = 5000;
/// Match Tequila's > 20 GiB roomy-host threshold (`trim.rs`) so 16 GiB PCs sharing RAM with 8 GiB VRAM spills keep the conservative 200 ms purge.
const TWENTY_GIB: u64 = 20 << 30;
const FIRMWARE_ALLOWANCE: u64 = 512 << 20;
const PURGE_ENV_WIDE: [u16; 23] = [
    b'L' as u16, b'A' as u16, b'R' as u16, b'P' as u16, b'_' as u16,
    b'M' as u16, b'I' as u16, b'M' as u16, b'A' as u16, b'L' as u16, b'L' as u16, b'O' as u16, b'C' as u16, b'_' as u16,
    b'P' as u16, b'U' as u16, b'R' as u16, b'G' as u16, b'E' as u16, b'_' as u16,
    b'M' as u16, b'S' as u16, 0,
];
/// The size of such a page on a PC.
const PAGE: usize = 2 << 20;
/// Four of the allocator's own steps of 32 MiB.
const SIZE: usize = 128 << 20;

/// mimalloc's `mi_manage_os_memory`: where, how many bytes, whether they are there, stay and are nought, the processor's node.
pub type Register = unsafe extern "C" fn(*mut c_void, usize, bool, bool, bool, i32) -> bool;

/// Not said: where the account may. A word nobody knows: off, as in Tequila.
fn wanted(said: Option<&OsStr>) -> bool {
    let Some(said) = said else { return true };
    matches!(said.to_string_lossy().trim().to_ascii_lowercase().as_str(), "auto" | "1" | "on" | "true" | "yes")
}

#[repr(C)]
#[derive(Default)]
struct Luid {
    low: u32,
    high: i32,
}
/// `TOKEN_PRIVILEGES` with one of them.
#[repr(C)]
struct Privileges {
    count: u32,
    luid: Luid,
    attributes: u32,
}

#[repr(C)]
struct MemoryStatusEx {
    length: u32,
    memory_load: u32,
    total_phys: u64,
    avail_phys: u64,
    total_page_file: u64,
    avail_page_file: u64,
    total_virtual: u64,
    avail_virtual: u64,
    avail_extended_virtual: u64,
}
const _: () = assert!(std::mem::size_of::<MemoryStatusEx>() == 64);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn GetLastError() -> u32;
    fn SetLastError(error: u32);
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn GetEnvironmentVariableW(name: *const u16, buffer: *mut u16, size: u32) -> u32;
    fn GetPhysicallyInstalledSystemMemory(total_memory_in_kilobytes: *mut u64) -> i32;
    fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
    fn GetLargePageMinimum() -> usize;
    fn VirtualAlloc(address: *const c_void, size: usize, flags: u32, protection: u32) -> *mut c_void;
    fn VirtualFree(address: *mut c_void, size: usize, flags: u32) -> i32;
}
#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
    fn LookupPrivilegeValueW(system: *const u16, name: *const u16, luid: *mut Luid) -> i32;
    fn AdjustTokenPrivileges(token: *mut c_void, none: i32, new: *const Privileges, len: u32, before: *mut Privileges, written: *mut u32) -> i32;
}

/// Turns the right to lock memory on for this process, if its account has it.
fn may_lock() -> bool {
    const ADJUST: u32 = 0x20;
    const ENABLED: u32 = 2;
    let mut token = null_mut();
    let name: Vec<u16> = "SeLockMemoryPrivilege\0".encode_utf16().collect();
    let mut luid = Luid::default();
    // SAFETY: plain calls, with a name that has an end and a place for every answer; the token is closed once.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), ADJUST, &mut token) == 0 {
            return false;
        }
        let there = LookupPrivilegeValueW(null(), name.as_ptr(), &mut luid) != 0 && {
            let wish = Privileges { count: 1, luid, attributes: ENABLED };
            SetLastError(0);
            // (It says yes, too, when the account has no such right: only the error tells.)
            AdjustTokenPrivileges(token, 0, &wish, 0, null_mut(), null_mut()) != 0 && GetLastError() == 0
        };
        CloseHandle(token);
        there
    }
}

/// Gives the allocator its stretch of large pages, if that is wanted and Windows allows it: how many bytes it has.
///
/// # Safety
/// `register` is mimalloc's function of version 3. Where it says no it keeps nothing of the memory.
pub unsafe fn init(register: Register) -> Option<usize> {
    const RESERVE_AND_COMMIT: u32 = 0x3000;
    /// (From the highest addresses down: the low ones are wanted elsewhere.)
    const TOP_DOWN: u32 = 0x10_0000;
    const LARGE: u32 = 0x2000_0000;
    const READ_WRITE: u32 = 4;
    const RELEASE: u32 = 0x8000;
    // SAFETY: plain calls; the memory is ours alone until it is given away, and given back where it is not taken.
    unsafe {
        if !wanted(std::env::var_os(ENV).as_deref()) || GetLargePageMinimum() != PAGE || !may_lock() {
            return None;
        }
        let memory = NonNull::new(VirtualAlloc(null(), SIZE, RESERVE_AND_COMMIT | TOP_DOWN | LARGE, READ_WRITE))?;
        if register(memory.as_ptr(), SIZE, true, true, true, -1) {
            return Some(SIZE);
        }
        VirtualFree(memory.as_ptr(), 0, RELEASE);
        None
    }
}

/// Chooses mimalloc's `MI_OPTION_PURGE_DELAY` in milliseconds from `LARP_MIMALLOC_PURGE_MS` and installed physical RAM.
/// Hosts with more than 20 GiB default to 5000 ms to avoid 200 ms `mi_os_decommit_ex` + page-rezeroing churn during play;
/// 16 GiB and smaller hosts keep the conservative 200 ms delay so shared-VRAM spills never compete with retained arenas.
pub fn purge_delay_for(said: Option<&str>, phys_bytes: u64) -> std::ffi::c_long {
    let default = if phys_bytes > TWENTY_GIB { DEFAULT_PURGE_HIGH_RAM_MS } else { DEFAULT_PURGE_LOW_RAM_MS };
    let Some(v) = said.map(str::trim).filter(|v| !v.is_empty()) else {
        return default;
    };
    if v.eq_ignore_ascii_case("auto") {
        return default;
    }
    if ["off", "false", "no"].iter().any(|w| v.eq_ignore_ascii_case(w)) {
        return DEFAULT_PURGE_LOW_RAM_MS;
    }
    match v.parse::<i64>() {
        Ok(ms) => ms.clamp(-1, 3_600_000) as std::ffi::c_long,
        Err(_) => default,
    }
}

/// Queries physical RAM without touching the global allocator.
fn physical_ram_bytes() -> u64 {
    let mut kb = 0u64;
    // SAFETY: stack out-parameter for SMBIOS installed physical memory in KiB.
    if unsafe { GetPhysicallyInstalledSystemMemory(&mut kb) } != 0 && kb != 0 {
        return kb.saturating_mul(1024);
    }
    let mut status = MemoryStatusEx {
        length: std::mem::size_of::<MemoryStatusEx>() as u32,
        memory_load: 0,
        total_phys: 0,
        avail_phys: 0,
        total_page_file: 0,
        avail_page_file: 0,
        total_virtual: u32::default() as u64,
        avail_virtual: 0,
        avail_extended_virtual: 0,
    };
    // SAFETY: `length` is initialized to `sizeof(MEMORYSTATUSEX)`. Add firmware allowance when SMBIOS is unavailable.
    if unsafe { GlobalMemoryStatusEx(&mut status) } != 0 && status.total_phys != 0 {
        return status.total_phys.saturating_add(FIRMWARE_ALLOWANCE);
    }
    0
}

/// Stack-only query for `mi_option_set_default(MI_OPTION_PURGE_DELAY, ...)` before the global allocator is first used.
pub fn mimalloc_purge_delay_ms() -> std::ffi::c_long {
    let phys = physical_ram_bytes();
    let mut wide = [0u16; 64];
    // SAFETY: NUL-terminated UTF-16 name and stack destination buffer.
    let len = unsafe { GetEnvironmentVariableW(PURGE_ENV_WIDE.as_ptr(), wide.as_mut_ptr(), wide.len() as u32) } as usize;
    if len == 0 || len >= wide.len() {
        return purge_delay_for(None, phys);
    }
    let mut ascii = [0u8; 64];
    for (dst, &ch) in ascii[..len].iter_mut().zip(&wide[..len]) {
        *dst = if ch <= 0x7f { ch as u8 } else { b'?' };
    }
    purge_delay_for(std::str::from_utf8(&ascii[..len]).ok(), phys)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_on_until_somebody_says_otherwise() {
        assert!(wanted(None));
        assert!(["auto", " 1 ", "ON", "true", "yes"].iter().all(|v| wanted(Some(OsStr::new(v)))));
        assert!(["", "0", " Off ", "no", "false", "huh"].iter().all(|v| !wanted(Some(OsStr::new(v)))));
    }

    #[test]
    fn memory_the_allocator_does_not_take_goes_back() {
        use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
        static AT: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn no(at: *mut c_void, bytes: usize, there: bool, stays: bool, nought: bool, node: i32) -> bool {
            assert_eq!((bytes, there, stays, nought, node), (SIZE, true, true, true, -1));
            // SAFETY: the caller's memory.
            unsafe { at.cast::<u64>().write(1) };
            AT.store(at as usize, Relaxed);
            false
        }
        // (Nearly every account has no such right: then nobody is asked.)
        // SAFETY: it keeps nothing.
        assert_eq!(unsafe { init(no) }, None);
        assert_eq!(AT.load(Relaxed) % PAGE, 0);
    }

    #[test]
    fn purge_delay_scales_with_physical_ram_above_20_gib_and_honors_overrides() {
        let low = 8u64 << 30;
        let sixteen = 16u64 << 30;
        let twenty = TWENTY_GIB;
        let twenty_four = 24u64 << 30;
        let high = 32u64 << 30;

        assert_eq!(purge_delay_for(None, low), 200);
        assert_eq!(purge_delay_for(None, sixteen), 200);
        assert_eq!(purge_delay_for(None, twenty), 200);
        assert_eq!(purge_delay_for(None, twenty + 1), 5000);
        assert_eq!(purge_delay_for(None, twenty_four), 5000);
        assert_eq!(purge_delay_for(None, high), 5000);

        for auto in ["", "  ", "auto", " AUTO "] {
            assert_eq!(purge_delay_for(Some(auto), sixteen), 200);
            assert_eq!(purge_delay_for(Some(auto), twenty_four), 5000);
        }
        for off in ["off", " OFF ", "false", "no"] {
            assert_eq!(purge_delay_for(Some(off), high), 200);
            assert_eq!(purge_delay_for(Some(off), low), 200);
        }
        assert_eq!(purge_delay_for(Some("0"), high), 0);
        assert_eq!(purge_delay_for(Some("200"), high), 200);
        assert_eq!(purge_delay_for(Some(" 2500 "), low), 2500);
        assert_eq!(purge_delay_for(Some("-1"), low), -1);
        assert_eq!(purge_delay_for(Some("-99"), high), -1);
        assert_eq!(purge_delay_for(Some("99999999"), low), 3_600_000);
        assert_eq!(purge_delay_for(Some("invalid"), sixteen), 200);
        assert_eq!(purge_delay_for(Some("invalid"), high), 5000);

        let detected = physical_ram_bytes();
        assert!(detected > 0);
        if std::env::var_os(PURGE_ENV).is_none() {
            assert_eq!(mimalloc_purge_delay_ms(), purge_delay_for(None, detected));
        }
    }
}
