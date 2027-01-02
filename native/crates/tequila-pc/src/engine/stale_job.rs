//! A job whose object is gone is left out, in place of a crash in the title's job worker (`LARP_STALE_JOB_GUARD`).
//!
//! The worker (`+0x27_ED50`) takes the lock of the object a job is about, calls the object's method through its table, and gives the lock back.
//! Where an object is destroyed while its job is still queued, its memory has been used for something else: the first word is no table of the
//! title's any more, and the call through it ends the game (`0xC0000005` at `+0x27_EFBE`).
//!
//! The call that takes the lock (`+0x27_EFAC`) goes through [`take_lock`]. An object whose table lies in the title's constant data has its lock
//! taken as before. Any other is left out: the worker goes on behind the unlock (`+0x27_EFC9`), and neither the lock nor the table is touched.
//! An object whose memory holds another object with a table of the title's is not told from a live one.
//!
//! The lock (`+0x4B40`) has others that want it: [`super::spins`] replaces it at the very end ([`super::finish`]), and a mod may have done so
//! before us. Nothing of it is changed here, and [`take_lock`] jumps to its entry and not to a copy of it, so whoever stands there is the one that
//! takes the lock, no matter which of them came first. ([`super::lock_retry`] sits further in, at `+0xA7_C3EE`.)
//!
//! On unless `LARP_STALE_JOB_GUARD=0`.
//!
//! From Xiaohu v4.0.3 and v4.1.0 (`native/crates/xiaohu-native-pc/src/engine/stale_job.rs`, GPL-3.0-or-later).

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use super::image;

const SWITCH: &str = "LARP_STALE_JOB_GUARD";

/// From the lock's argument to behind the unlock.
const WORKER: usize = 0x27_EFA9;
#[rustfmt::skip]
const WORKER_CODE: [u8; 32] = [
    0x4C, 0x89, 0xE9,             // mov rcx, r13 (the object + 10h)
    0xE8, 0x8F, 0x5B, 0xD8, 0xFF, // call the lock
    0x41, 0x83, 0x7F, 0x0C, 0x03, // cmp dword [r15+0Ch], 3
    0x74, 0x09,                   // je: behind the method
    0x49, 0x8B, 0x07,             // mov rax, [r15]
    0x4C, 0x89, 0xF9,             // mov rcx, r15
    0xFF, 0x50, 0x08,             // call [rax+8]
    0x4C, 0x89, 0xE9,             // mov rcx, r13
    0xE8, 0xE7, 0xEA, 0xB1, 0x04, // call the unlock
];
/// The call of the lock in it.
const CALL_AT: usize = 3;
const CALL: [u8; 5] = [0xE8, 0x8F, 0x5B, 0xD8, 0xFF];

/// `lock(object + 10h)`, and how it begins while nobody has replaced it.
const LOCK: usize = 0x4B40;
const LOCK_ENTRY: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53];

/// The title's constant data (`.rdata`), in which all its tables of methods lie: where, and how many bytes.
const CONSTANTS: (usize, usize) = (0x5F4_1000, 0x8A_0C0C);

const _: () = {
    assert!(WORKER + WORKER_CODE.len() <= image::BYTES);
    assert!(CONSTANTS.0 + CONSTANTS.1 <= image::BYTES);
};

/// The same as addresses, and where the worker goes on behind the unlock. Written before the title's call is changed, when none of its threads runs.
static TABLES: AtomicUsize = AtomicUsize::new(0);
static TABLES_LEN: AtomicUsize = AtomicUsize::new(0);
static TITLES_LOCK: AtomicUsize = AtomicUsize::new(0);
static BEHIND: AtomicUsize = AtomicUsize::new(0);

/// In place of the title's `lock(object + 10h)`, for this one call. The lock finds every register but RAX, and the stack, as the title left them.
#[unsafe(naked)]
extern "system" fn take_lock(_lock: usize) {
    core::arch::naked_asm!(
        "mov rax, [rcx - 0x10]",
        "sub rax, [rip + {tables}]",
        "cmp rax, [rip + {len}]",
        "jae 2f",
        "jmp [rip + {lock}]",
        "2:",
        "mov rdx, [rcx - 0x10]",
        "sub rsp, 0x28",
        "call {said}",
        // The frame above, and the return address: nothing returns to it.
        "add rsp, 0x30",
        "jmp [rip + {behind}]",
        tables = sym TABLES,
        len = sym TABLES_LEN,
        lock = sym TITLES_LOCK,
        said = sym left_out,
        behind = sym BEHIND,
    )
}

/// A job was left out: its object's lock is at `lock`, and `table` stands where the object had its table.
extern "system" fn left_out(lock: usize, table: u64) {
    static LEFT_OUT: AtomicU64 = AtomicU64::new(0);
    let n = LEFT_OUT.fetch_add(1, Ordering::Relaxed) + 1;
    if n.is_power_of_two() {
        tracing::warn!("the engine: a job whose object is gone was left out, {n} so far (the object at {:#x}, {table:#x} for its table)", lock.wrapping_sub(0x10));
    }
}

/// Whether the lock is the title's own, or begins with the jump of someone who stands in for it (`jmp rel32`, `jmp [rip+..]`).
fn is_a_lock(entry: &[u8; 8]) -> bool {
    *entry == LOCK_ENTRY || entry[0] == 0xE9 || entry[..2] == [0xFF, 0x25]
}

/// # Safety
/// As [`install`].
unsafe fn place(base: usize) -> Result<(), String> {
    if !image::matches(base, WORKER, &WORKER_CODE) {
        return Err(format!("the engine: jobs whose object is gone: +{WORKER:#x} is not the code expected"));
    }
    let mut entry = [0; LOCK_ENTRY.len()];
    if !image::read(base + LOCK, &mut entry) || !is_a_lock(&entry) {
        return Err(format!("the engine: jobs whose object is gone: +{LOCK:#x} is not the lock expected"));
    }
    TABLES.store(base + CONSTANTS.0, Ordering::Release);
    TABLES_LEN.store(CONSTANTS.1, Ordering::Release);
    TITLES_LOCK.store(base + LOCK, Ordering::Release);
    BEHIND.store(base + WORKER + WORKER_CODE.len(), Ordering::Release);
    // SAFETY: a direct call, compared above and again there. `take_lock` makes it, or goes on where the worker holds no lock and has the same stack.
    unsafe { larp_loader::call_site(base + WORKER + CALL_AT, &CALL, take_lock as *const () as usize) }
        .map_err(|e| format!("the engine: jobs whose object is gone: +{:#x}: {e}", WORKER + CALL_AT))
}

/// # Safety
/// The program of this build is mapped at `base`, stays so, and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    if !super::enabled(SWITCH) {
        tracing::info!("the engine: jobs whose object is gone are the title's own ({SWITCH}=0)");
        return Ok(());
    }
    // SAFETY: by contract.
    unsafe { place(base) }?;
    tracing::info!("the engine: a job whose object is gone is left out ({SWITCH})");
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::sync::{Mutex, PoisonError};

    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};

    use super::*;

    /// The guard's addresses are the process's: one test at a time has them.
    static ONE: Mutex<()> = Mutex::new(());

    const UNLOCK: usize = 0x4D9_DAB0;

    fn called(from: usize, call: &[u8]) -> usize {
        assert_eq!(call[0], 0xE8);
        (from + 5).wrapping_add_signed(i32::from_le_bytes(call[1..5].try_into().unwrap()) as isize)
    }

    #[test]
    fn the_places_are_what_the_titles_code_says() {
        assert_eq!(WORKER_CODE[CALL_AT..][..5], CALL);
        assert_eq!(called(WORKER + CALL_AT, &CALL), LOCK);
        assert_eq!(called(WORKER + 27, &WORKER_CODE[27..]), UNLOCK);
        // An object in state 3 goes on at the unlock, which is the last of this code.
        assert_eq!(WORKER_CODE[13..15], [0x74, 9]);
        assert_eq!(WORKER_CODE[15 + 9..][..3], WORKER_CODE[..3]);
        // `spins` knows the same lock.
        let spins = crate::engine::places().unwrap().spin_fixes.unwrap();
        assert_eq!((spins.critical_lock.rva, &spins.critical_lock.entry[..8]), (LOCK, &LOCK_ENTRY[..]));
    }

    #[test]
    fn the_lock_may_have_been_replaced_but_not_be_other_code() {
        assert!(is_a_lock(&LOCK_ENTRY));
        assert!(is_a_lock(&[0xE9, 1, 2, 3, 4, 0xCC, 0xCC, 0xCC]));
        assert!(is_a_lock(&[0xFF, 0x25, 0, 0, 0, 0, 1, 2]));
        assert!(!is_a_lock(&[0xFF, 0x15, 0, 0, 0, 0, 1, 2]));
        assert!(!is_a_lock(&[0xCC; 8]));
    }

    #[test]
    fn it_is_on_unless_it_is_turned_off() {
        use crate::engine::enabled_with;
        for on in [None, Some("1"), Some("on")] {
            assert!(enabled_with(SWITCH, on.map(OsStr::new)), "{on:?}");
        }
        for off in ["0", " off ", "FALSE", "no"] {
            assert!(!enabled_with(SWITCH, Some(OsStr::new(off))), "{off:?}");
        }
    }

    /// As much of the title as a job needs: the worker's own code, a lock that begins as the title's does, an unlock, and a table in the constant data.
    struct Title {
        base: usize,
    }

    impl Title {
        /// `mov r15, object; lea r13, [r15+10h]` with both saved, in front of the worker's code.
        const ENTER: [u8; 15] = [0x41, 0x55, 0x41, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x49, 0x89, 0xCF, 0x4D, 0x8D, 0x6F, 0x10];
        const LEAVE: [u8; 9] = [0x48, 0x83, 0xC4, 0x28, 0x41, 0x5F, 0x41, 0x5D, 0xC3];

        fn new() -> Self {
            // SAFETY: addresses of the test's own; a page is taken for each piece below.
            let base = unsafe { VirtualAlloc(std::ptr::null(), image::BYTES, MEM_RESERVE, PAGE_EXECUTE_READWRITE) } as usize;
            assert_ne!(base, 0);
            let title = Self { base };
            title.put(WORKER - Self::ENTER.len(), &Self::ENTER);
            title.put(WORKER, &WORKER_CODE);
            title.put(WORKER + WORKER_CODE.len(), &Self::LEAVE);
            // The lock's six pushes and its `sub rsp, 28h`; then it counts one up at +10h, and returns.
            title.put(LOCK, crate::engine::places().unwrap().spin_fixes.unwrap().critical_lock.entry);
            title.put(LOCK + 12, &[0xFF, 0x41, 0x10, 0x48, 0x83, 0xC4, 0x28, 0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5E, 0x41, 0x5F, 0xC3]);
            // One down there, and one up behind it.
            title.put(UNLOCK, &[0xFF, 0x49, 0x10, 0xFF, 0x41, 0x14, 0xC3]);
            for table in title.tables() {
                title.put(table - base + 8, &(method as *const () as usize).to_le_bytes());
            }
            title
        }

        fn put(&self, rva: usize, bytes: &[u8]) {
            let at = self.base + rva;
            // SAFETY: inside the addresses taken above, and written before anything runs there.
            unsafe {
                assert!(!VirtualAlloc(at as *const _, bytes.len(), MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len());
            }
        }

        fn lock_entry(&self) -> [u8; 12] {
            // SAFETY: as above.
            unsafe { ((self.base + LOCK) as *const [u8; 12]).read() }
        }

        /// The first and the last table there is room for, which the title aligns to eight.
        fn tables(&self) -> [usize; 2] {
            [self.base + CONSTANTS.0, (self.base + CONSTANTS.0 + CONSTANTS.1 - 16) & !7]
        }

        /// The worker with an object that has this table and state. Gives the object back: table, state, owner, -, (held, given back), called.
        fn run(&self, table: usize, state: u32) -> [u64; 6] {
            let mut object = [table as u64, u64::from(state) << 32, 0, 0, 0, 0];
            // SAFETY: the pieces above make this function; the object has all that it reads.
            unsafe { std::mem::transmute::<usize, extern "system" fn(*mut u64)>(self.base + WORKER - Self::ENTER.len())(object.as_mut_ptr()) };
            object
        }

        /// `spins` puts its own in place of the lock like this.
        fn replace_lock(&self) {
            let lock = crate::engine::places().unwrap().spin_fixes.unwrap().critical_lock;
            // SAFETY: the piece above, which nothing runs now.
            unsafe { larp_loader::replace(self.base + lock.rva, lock.entry, other_lock as *const () as usize) }.unwrap();
        }
    }

    impl Drop for Title {
        fn drop(&mut self) {
            // SAFETY: what `new` took; nothing runs in it.
            unsafe { VirtualFree(self.base as *mut _, 0, MEM_RELEASE) };
        }
    }

    extern "system" fn method(object: *mut u64) {
        // SAFETY: the test's object.
        unsafe {
            assert_eq!(*object.add(4), 1, "called with the lock held");
            *object.add(5) += 1;
        }
    }

    /// The lock that is put in the title's place, which marks the owner.
    extern "system" fn other_lock(lock: *mut u64) {
        // SAFETY: the test's object, from its lock on.
        unsafe {
            *lock = 7;
            *lock.add(2).cast::<u32>() += 1;
        }
    }

    /// The title's own instructions, with the guard alone, and with the lock replaced behind it (`spins`) and before it (a mod).
    #[test]
    fn a_gone_object_is_left_alone_and_a_live_one_locked_by_whoever_has_the_lock() {
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        for (before, after) in [(false, false), (false, true), (true, false)] {
            let title = Title::new();
            let what = format!("replaced before {before}, after {after}");
            if before {
                title.replace_lock();
            }
            let entry = title.lock_entry();
            // SAFETY: the pieces a job needs; nothing runs in them now.
            unsafe { place(title.base) }.unwrap();
            assert_eq!(title.lock_entry(), entry, "{what}: others compare the lock behind us");
            if after {
                title.replace_lock();
            }
            let owner = if before || after { 7 } else { 0 };
            for table in title.tables().map(|t| t as u64) {
                assert_eq!(title.run(table as usize, 0), [table, 0, owner, 0, 1 << 32, 1], "{what}: {table:#x}");
                assert_eq!(title.run(table as usize, 3), [table, 3 << 32, owner, 0, 1 << 32, 0], "{what}: {table:#x} in state 3");
            }
            let (start, end) = (title.base + CONSTANTS.0, title.base + CONSTANTS.0 + CONSTANTS.1);
            for gone in [0, 0xFFFF_FFFF_0000_0000, title.base + WORKER, start - 8, end, end + 4] {
                assert_eq!(title.run(gone, 0), [gone as u64, 0, 0, 0, 0, 0], "{what}: {gone:#x}");
            }
        }
    }

    #[test]
    fn other_code_is_left_as_it_is() {
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        for other in [WORKER, WORKER + 31, LOCK] {
            let title = Title::new();
            title.put(other, &[0xCC]);
            // SAFETY: as above.
            assert!(unsafe { place(title.base) }.is_err(), "+{other:#x}");
            // SAFETY: as above.
            assert_eq!(unsafe { ((title.base + WORKER + CALL_AT) as *const [u8; 5]).read() }, CALL, "+{other:#x}");
        }
    }

    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_programs_worker_gets_the_guard_and_its_lock_stays() {
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let laid = crate::engine::program_tests::lay_out();
        let constants = laid.info.sections.iter().find(|s| s.name.starts_with(".rdata")).unwrap();
        assert_eq!((constants.rva as usize, constants.virtual_size as usize), CONSTANTS);
        let before = laid.code().to_vec();
        // SAFETY: the program of this build, of which nothing ever runs.
        unsafe { place(laid.base) }.unwrap();
        assert!(image::matches(laid.base, LOCK, crate::engine::places().unwrap().spin_fixes.unwrap().critical_lock.entry));
        laid.assert_changed_only_in(&before, WORKER + CALL_AT + 1..WORKER + CALL_AT + 5);
    }
}
