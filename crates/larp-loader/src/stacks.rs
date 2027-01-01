//! Where every thread is: `LARP_STACKS=<seconds>[,<seconds>...]` prints
//! each thread's unwound stack as `module+rva` that many seconds after
//! [`dump_stacks_on_schedule`], to find what a title waits on.

use std::ffi::c_void;
use std::io::Write;
use std::ops::Range;
use std::sync::{Mutex, PoisonError};

use windows_sys::Wdk::System::Threading::{
    NtQueryInformationThread, ThreadBasicInformation, ThreadQuerySetWin32StartAddress,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, FreeLibrary, HANDLE, HMODULE, INVALID_HANDLE_VALUE, LocalFree,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, CONTEXT_FULL_AMD64, GetThreadContext, ReadProcessMemory,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleHandleExW,
};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, GetThreadDescription, OpenThread,
    ResumeThread, SuspendThread, THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION,
    THREAD_SUSPEND_RESUME,
};

use crate::crash::{MAX_FRAMES, locate, unwind_into};

/// Reads `LARP_STACKS` and, if set, starts a thread that prints every
/// thread's stack at each listed time (seconds from now).
pub fn dump_stacks_on_schedule() {
    let Ok(list) = std::env::var("LARP_STACKS") else {
        return;
    };
    let times = times(&list);
    let start = std::time::Instant::now();
    std::thread::spawn(move || {
        for t in times {
            std::thread::sleep(t.saturating_sub(start.elapsed()));
            dump_stacks();
        }
    });
}

/// What `LARP_STACKS` asks for, the soonest first. What is no number is left out, and so is what
/// is no time, as `inf` and `1e300`.
fn times(list: &str) -> Vec<std::time::Duration> {
    let seconds = list.split(',').filter_map(|t| t.trim().parse::<f64>().ok());
    let mut times: Vec<_> = seconds
        .filter_map(|t| std::time::Duration::try_from_secs_f64(t.max(0.0)).ok())
        .collect();
    times.sort();
    times
}

/// `THREAD_BASIC_INFORMATION` (ntddk).
#[repr(C)]
struct BasicInfo {
    exit_status: i32,
    teb: *const usize,
    client_id: [usize; 2],
    affinity: usize,
    priority: i32,
    base_priority: i32,
}

/// `GetThreadContext` wants a 16-byte aligned context.
#[repr(C, align(16))]
struct Aligned(CONTEXT);

/// Prints every other thread's stack to stderr. Each thread is suspended
/// only while its context is read and its stack is copied into a buffer
/// allocated beforehand (it may hold the heap lock, or the loader's).
pub fn dump_stacks() {
    // SAFETY: plain queries and a snapshot of this process's threads.
    let (me, process, snapshot) = unsafe {
        (
            GetCurrentThreadId(),
            GetCurrentProcessId(),
            CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0),
        )
    };
    if snapshot == INVALID_HANDLE_VALUE {
        return;
    }
    let mut ids = Vec::new();
    // SAFETY: zeroed is a valid THREADENTRY32; its size is set before use.
    let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<THREADENTRY32>() as u32;
    // SAFETY: `snapshot` is open; `entry` is sized.
    let mut more = unsafe { Thread32First(snapshot, &mut entry) } != 0;
    while more {
        if entry.th32OwnerProcessID == process && entry.th32ThreadID != me {
            ids.push(entry.th32ThreadID);
        }
        // SAFETY: as above.
        more = unsafe { Thread32Next(snapshot, &mut entry) } != 0;
    }
    // SAFETY: we opened it.
    unsafe { CloseHandle(snapshot) };
    // Every thread's frames first, the text after: what a short stall waits
    // for is over by the time some two hundred stacks are named and written.
    let (mut taken, mut copy) = (Vec::with_capacity(ids.len()), Vec::new());
    for id in ids {
        // SAFETY: opens a thread of our own process.
        let thread = unsafe {
            OpenThread(
                THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION,
                0,
                id,
            )
        };
        if thread.is_null() {
            continue;
        }
        taken.push((id, thread, frames_of(thread, &mut copy)));
    }
    let mut stderr = std::io::stderr();
    let _ = writeln!(stderr, "larp: stacks of {} threads", taken.len());
    for (id, thread, (frames, (priority, base))) in taken {
        let _ = writeln!(
            stderr,
            "  thread {id} \"{}\" start {} priority {priority} (base {base})",
            name_of(thread),
            locate(start_of(thread))
        );
        for (i, pc) in frames.into_iter().enumerate() {
            let _ = writeln!(stderr, "    #{i:<2} {}", locate(pc as usize));
        }
        // SAFETY: we opened it.
        unsafe { CloseHandle(thread) };
    }
}

/// The thread's frames and its current and base scheduling priority (0-31).
fn frames_of(thread: HANDLE, copy: &mut Vec<u128>) -> (Vec<u64>, (i32, i32)) {
    let mut frames = Vec::with_capacity(MAX_FRAMES);
    let mut info: BasicInfo = BasicInfo {
        exit_status: 0,
        teb: std::ptr::null(),
        client_id: [0; 2],
        affinity: 0,
        priority: 0,
        base_priority: 0,
    };
    // SAFETY: writes `info`, whose layout and size are the system's.
    let status = unsafe {
        NtQueryInformationThread(
            thread,
            ThreadBasicInformation,
            (&raw mut info).cast(),
            size_of::<BasicInfo>() as u32,
            std::ptr::null_mut(),
        )
    };
    if status != 0 || info.teb.is_null() {
        return (frames, (0, 0));
    }
    stack_of(thread, info.teb, copy, &mut frames);
    (frames, (info.priority, info.base_priority))
}

/// Where it is, and the return addresses of those that called, the innermost
/// first. Nothing: it has ended.
///
/// Who called is found in the copy, when the thread runs again. That asks the
/// system which function an address is in, which takes the lock of the
/// loader's table of functions; a thread stopped while it loads a module has
/// that lock, and both would wait for ever.
fn stack_of(thread: HANDLE, teb: *const usize, copy: &mut Vec<u128>, frames: &mut Vec<u64>) {
    // (Once in millions of looks Windows does not say where a thread is that
    // is there, with `ERROR_GEN_FAILURE`, and does when asked again.)
    const TRIES: usize = 4;
    for bytes in COPIED {
        let size = bytes / size_of::<u128>();
        if copy.len() < size {
            // (No memory left: then as much as is known without this.)
            if copy.try_reserve_exact(size - copy.len()).is_err() {
                break;
            }
            copy.resize(size, 0);
        }
        let Some((context, copied)) =
            (0..TRIES).find_map(|_| stopped(thread, teb, &mut copy[..size]))
        else {
            break;
        };
        let at = copy.as_mut_ptr().cast::<u64>();
        // SAFETY: that much of the copy was written, and no more than there is.
        let stack = unsafe { std::slice::from_raw_parts_mut(at, copied / size_of::<u64>()) };
        let (context, mut held) = (moved(context, stack), Held::default());
        let (low, high) = (at as usize, at as usize + size_of_val(stack));
        frames.clear();
        unwind_into(context, low, high, |pc| held.hold(pc), frames);
        // (Most of the time this is the first one.)
        if frames.len() == MAX_FRAMES || copied < bytes {
            break;
        }
    }
}

/// Its registers, and how many bytes of its stack are in `copy`, from where it is in it on.
/// Besides the copying only calls of the kernel's are made while it is stopped: whatever lock
/// this process has, the thread may hold it.
fn stopped(thread: HANDLE, teb: *const usize, copy: &mut [u128]) -> Option<(CONTEXT, usize)> {
    /// Whoever stops another has this. Two that stop each other would both stand still for good,
    /// and the watch for a stall and the one for a lost wake can both tell where all threads are,
    /// themselves included.
    static ONE: Mutex<()> = Mutex::new(());
    // SAFETY: zeroed is a valid CONTEXT.
    let mut context = Aligned(unsafe { std::mem::zeroed() });
    context.0.ContextFlags = CONTEXT_FULL_AMD64;
    let (mut stack, mut copied) = ([0usize; 2], 0);
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    // SAFETY: stops, reads and lets go on a thread that is not this one. The kernel checks that
    // its block is there, with the base of its stack at +8 and the limit, which moves as the
    // stack grows, at +0x10. It stands still once its registers are known, so what is there of
    // its stack then stays, and no more of that is copied than `copy` takes. (If the kernel
    // copies that too, it is stopped for longer.)
    unsafe {
        if SuspendThread(thread) == u32::MAX {
            return None;
        }
        let known = GetThreadContext(thread, &mut context.0) != 0;
        if known
            && ReadProcessMemory(
                GetCurrentProcess(),
                teb.add(1).cast(),
                stack.as_mut_ptr().cast(),
                size_of_val(&stack),
                &mut copied,
            ) != 0
        {
            let ([high, low], from) = (stack, context.0.Rsp as usize & !15);
            copied = 0;
            let mut about: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            if (low..high).contains(&from)
                && VirtualQuery(from as *const c_void, &mut about, size_of_val(&about)) != 0
                && about.State == MEM_COMMIT
                && about.Protect & (PAGE_GUARD | PAGE_NOACCESS) == 0
                && about.BaseAddress as usize + about.RegionSize >= high
            {
                copied = size_of_val(copy).min(high - from);
                std::ptr::copy_nonoverlapping(from as *const u8, copy.as_mut_ptr().cast(), copied);
            }
        } else {
            copied = 0;
        }
        ResumeThread(thread);
        known.then_some((context.0, copied))
    }
}

/// As much of a stack is copied, in bytes, from the innermost frame on: so
/// much that there is room for all frames as good as always, and more if they
/// turn out not to be in it. (Only what is used of it is copied.)
const COPIED: [usize; 3] = [128 << 10, 1 << 20, 16 << 20];

/// Makes a copied stack one of its own: what points into the original, in the registers and on
/// the stack, points to the same place of `stack`. (A number that only looks like it is changed
/// too. Nobody is called back to that one.)
fn moved(mut context: CONTEXT, stack: &mut [u64]) -> CONTEXT {
    let (from, to) = (context.Rsp & !15, stack.as_ptr() as u64);
    let original = from..from + size_of_val(stack) as u64;
    let to_copy = |word: &mut u64| {
        if original.contains(word) {
            *word = *word - from + to;
        }
    };
    let c = &mut context;
    [
        &mut c.Rsp, &mut c.Rbp, &mut c.Rbx, &mut c.Rsi, &mut c.Rdi, &mut c.R12, &mut c.R13,
        &mut c.R14, &mut c.R15,
    ]
    .into_iter()
    .for_each(to_copy);
    stack.iter_mut().for_each(to_copy);
    context
}

/// Modules that stay loaded until this is dropped. (The thread that was in them runs, and may be
/// the one that frees them.)
#[derive(Default)]
struct Held(Vec<(HMODULE, Range<u64>)>);

impl Held {
    /// Holds the one `pc` is in. No: it is on its way out (or in), and Windows gives it to nobody
    /// any more. Its functions are still known then, but what is written of them may be gone
    /// before it is read.
    fn hold(&mut self, pc: u64) -> bool {
        if self.0.iter().any(|(_, at)| at.contains(&pc)) {
            return true;
        }
        let mut module = std::ptr::null_mut();
        // SAFETY: takes a reference to the module the address is in, if there is one. Its headers
        // are mapped as long as we have that: where the second ones are, and in those how large
        // it is.
        unsafe {
            if GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
                pc as *const u16,
                &mut module,
            ) == 0
            {
                // (What is in no module at all stays: the stubs of detours and overlays, and some
                // code of the system's own behind `ntdll`.)
                const ASK: u32 = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                    | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
                let mut about: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
                return GetModuleHandleExW(ASK, pc as *const u16, &mut module) == 0
                    && VirtualQuery(pc as *const c_void, &mut about, size_of_val(&about)) != 0
                    && about.State == MEM_COMMIT;
            }
            let base = module as usize;
            let bytes = ((base + ((base + 0x3C) as *const u32).read_unaligned() as usize + 0x50)
                as *const u32)
                .read_unaligned();
            self.0
                .push((module, base as u64..base as u64 + u64::from(bytes)));
        }
        true
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        for (module, _) in &self.0 {
            // SAFETY: gives back the reference taken in `hold`, once.
            unsafe { FreeLibrary(*module) };
        }
    }
}

fn start_of(thread: HANDLE) -> usize {
    let mut start = 0usize;
    // SAFETY: writes one pointer-sized start address.
    unsafe {
        NtQueryInformationThread(
            thread,
            ThreadQuerySetWin32StartAddress,
            (&raw mut start).cast(),
            size_of::<usize>() as u32,
            std::ptr::null_mut(),
        )
    };
    start
}

fn name_of(thread: HANDLE) -> String {
    let mut name = std::ptr::null_mut();
    // SAFETY: the system allocates the string; we free it with LocalFree.
    unsafe {
        if GetThreadDescription(thread, &mut name) < 0 || name.is_null() {
            return String::new();
        }
        let len = (0..).take_while(|&i| *name.add(i) != 0).count();
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(name, len));
        LocalFree(name.cast::<c_void>());
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
    use windows_sys::Win32::Foundation::NTSTATUS;

    struct Open(HANDLE);

    fn open(id: u32) -> Option<Open> {
        let access = THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION;
        // SAFETY: opens a thread of our own process.
        let thread = unsafe { OpenThread(access, 0, id) };
        (!thread.is_null()).then_some(Open(thread))
    }

    impl Open {
        fn stack(&self, copy: &mut Vec<u128>, frames: &mut Vec<u64>) {
            *frames = frames_of(self.0, copy).0;
        }

        fn teb(&self) -> *const usize {
            // SAFETY: zeroed is a valid BasicInfo; the call writes no more than that.
            unsafe {
                let mut info: BasicInfo = std::mem::zeroed();
                let (to, size) = ((&raw mut info).cast(), size_of::<BasicInfo>() as u32);
                NtQueryInformationThread(
                    self.0,
                    ThreadBasicInformation,
                    to,
                    size,
                    std::ptr::null_mut(),
                );
                info.teb
            }
        }

        fn cycles(&self) -> u64 {
            let mut cycles = 0;
            // SAFETY: a thread that is open for queries; writes our own number.
            unsafe {
                windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime(
                    self.0,
                    &mut cycles,
                )
            };
            cycles
        }
    }

    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: we opened it.
            unsafe { CloseHandle(self.0) };
        }
    }

    #[inline(never)]
    fn deep(
        calls: usize,
        here: &std::sync::mpsc::Sender<u32>,
        go_on: &std::sync::mpsc::Receiver<()>,
    ) -> usize {
        let much = std::hint::black_box([calls; 1000]);
        if calls > 0 {
            // (The compiler's functions around it have a register for their frame, which points
            // into the stack.)
            let below = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                deep(calls - 1, here, go_on)
            }))
            .unwrap();
            return below + std::hint::black_box(much)[calls];
        }
        // SAFETY: a plain query.
        here.send(unsafe { GetCurrentThreadId() }).unwrap();
        let _ = go_on.recv();
        1
    }

    /// Until it has nothing more to do on its stack.
    fn until_it_waits(thread: &Open) {
        let mut cycles = 0;
        while cycles != thread.cycles() {
            cycles = thread.cycles();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn the_copy_of_a_stack_says_what_the_stack_does() {
        for calls in [0, 1, 4, 30] {
            let ((go_on, waits), (here, there)) =
                (std::sync::mpsc::channel(), std::sync::mpsc::channel());
            let one = std::thread::spawn(move || deep(calls, &here, &waits));
            let thread = open(there.recv().unwrap()).unwrap();
            until_it_waits(&thread);
            let (mut copy, mut frames, mut original) = (Vec::new(), Vec::new(), Vec::new());
            thread.stack(&mut copy, &mut frames);
            let (context, copied) =
                stopped(thread.0, thread.teb(), &mut vec![0; COPIED[1] / 16]).unwrap();
            // SAFETY: its block, as long as it waits.
            let (low, high) = unsafe { (*thread.teb().add(2), *thread.teb().add(1)) };
            assert_eq!(copied, high - (context.Rsp as usize & !15));
            unwind_into(context, low, high, |_| true, &mut original);
            assert_eq!(frames, original);
            assert!(
                frames.len() == MAX_FRAMES || frames.len() > 5 + calls && calls < 30,
                "{}",
                frames.len()
            );
            go_on.send(()).unwrap();
            assert!(one.join().unwrap() > calls);
        }
    }

    /// What a thread that loads a module holds, looks need too: one that stopped it there waited
    /// for it, and it for the look.
    #[test]
    fn a_thread_that_loads_a_module_is_not_kept_from_it() {
        use std::sync::atomic::{AtomicBool, AtomicUsize};
        use std::time::{Duration, Instant};
        use windows_sys::Win32::System::LibraryLoader::{
            GetModuleHandleW, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
        };
        // (A small one, which nothing here needs.)
        let module = || windows_sys::w!("msimg32.dll");
        let (over, looks, loads) = (
            &AtomicBool::new(false),
            &AtomicUsize::new(0),
            &AtomicUsize::new(0),
        );
        let (say, said) = std::sync::mpsc::channel();
        let stood_still = std::thread::scope(|s| {
            s.spawn(move || {
                // SAFETY: a plain query.
                say.send(unsafe { GetCurrentThreadId() }).unwrap();
                while !over.load(SeqCst) {
                    // SAFETY: a module of the system's, let go again.
                    unsafe {
                        let it = LoadLibraryExW(
                            module(),
                            std::ptr::null_mut(),
                            LOAD_LIBRARY_SEARCH_SYSTEM32,
                        );
                        assert!(!it.is_null());
                        windows_sys::Win32::Foundation::FreeLibrary(it);
                    }
                    loads.fetch_add(1, SeqCst);
                }
            });
            let id = said.recv().unwrap();
            s.spawn(move || {
                let thread = open(id).unwrap();
                let (mut copy, mut frames) = (Vec::new(), Vec::new());
                while !over.load(SeqCst) {
                    thread.stack(&mut copy, &mut frames);
                    // (At the end it may be gone first.)
                    assert!(!frames.is_empty() || over.load(SeqCst));
                    looks.fetch_add(1, SeqCst);
                }
            });
            let thread = open(id).unwrap();
            let (began, mut last) = (Instant::now(), (0, Instant::now()));
            let stood_still = loop {
                std::thread::sleep(Duration::from_millis(10));
                let now = looks.load(SeqCst);
                if now != last.0 {
                    last = (now, Instant::now());
                }
                if last.1.elapsed() > Duration::from_secs(5) {
                    break true;
                }
                if began.elapsed() > Duration::from_secs(3)
                    && now > 1000
                    && loads.load(SeqCst) > 100
                {
                    break false;
                }
            };
            over.store(true, SeqCst);
            if stood_still {
                // SAFETY: lets it go on, so that this test ends and no other one waits for what
                // it holds.
                unsafe { ResumeThread(thread.0) };
            }
            stood_still
        });
        assert!(
            !stood_still,
            "after {looks:?} looks and {loads:?} loads both threads wait for each other"
        );
        // SAFETY: a plain query.
        assert!(
            unsafe { GetModuleHandleW(module()) }.is_null(),
            "a look kept the module"
        );
    }

    /// A game can hang in the loader, and just then its stacks are wanted.
    #[test]
    fn looks_do_not_wait_for_the_loaders_lock() {
        #[link(name = "ntdll", kind = "raw-dylib")]
        unsafe extern "system" {
            fn LdrLockLoaderLock(flags: u32, disposition: *mut u32, cookie: *mut usize)
            -> NTSTATUS;
            fn LdrUnlockLoaderLock(flags: u32, cookie: usize) -> NTSTATUS;
        }
        let (go_on, waits) = std::sync::mpsc::channel::<()>();
        let (say, said) = std::sync::mpsc::channel();
        let (ask, asked) = std::sync::mpsc::channel();
        let looker = std::thread::spawn(move || {
            let id: u32 = asked.recv().unwrap();
            let thread = open(id).unwrap();
            let (mut copy, mut frames) = (Vec::new(), Vec::new());
            for _ in 0..2 {
                thread.stack(&mut copy, &mut frames);
                say.send(frames.len()).unwrap();
                let _ = waits.recv();
            }
        });
        // SAFETY: a plain query.
        ask.send(unsafe { GetCurrentThreadId() }).unwrap();
        // (A thread that begins needs the lock itself.)
        said.recv().unwrap();
        let mut cookie = 0;
        // SAFETY: takes the lock and gives it back on the same thread.
        let frames = unsafe {
            assert_eq!(LdrLockLoaderLock(0, std::ptr::null_mut(), &mut cookie), 0);
            go_on.send(()).unwrap();
            let frames = said.recv_timeout(std::time::Duration::from_secs(5));
            assert_eq!(LdrUnlockLoaderLock(0, cookie), 0);
            frames
        };
        drop(go_on);
        looker.join().unwrap();
        assert!(frames.expect("the look waited for the lock") > 3);
    }

    /// More than one looks when the game stands still, and each finds the others among its
    /// threads.
    #[test]
    fn two_that_look_at_each_other_both_go_on() {
        use std::sync::atomic::AtomicUsize;
        use std::time::{Duration, Instant};
        let ids: &'static [AtomicU32; 2] = Box::leak(Box::default());
        let looks: &'static [AtomicUsize; 2] = Box::leak(Box::default());
        const ENOUGH: usize = 20_000;
        // (Not waited for: if they stop each other they never end.)
        for me in 0..2 {
            std::thread::spawn(move || {
                // SAFETY: a plain query.
                ids[me].store(unsafe { GetCurrentThreadId() }, SeqCst);
                while ids[1 - me].load(SeqCst) == 0 {
                    std::thread::yield_now();
                }
                let mut copy = Vec::new();
                let (other, mut frames) = (open(ids[1 - me].load(SeqCst)).unwrap(), Vec::new());
                while looks.iter().any(|l| l.load(SeqCst) < ENOUGH) {
                    other.stack(&mut copy, &mut frames);
                    looks[me].fetch_add(1, SeqCst);
                }
            });
        }
        let (mut last, mut at) = (0, Instant::now());
        while looks.iter().any(|l| l.load(SeqCst) < ENOUGH) {
            std::thread::sleep(Duration::from_millis(10));
            let now = looks.iter().map(|l| l.load(SeqCst)).sum();
            if now != last {
                (last, at) = (now, Instant::now());
            }
            assert!(
                at.elapsed() < Duration::from_secs(5),
                "after {looks:?} looks both stand still"
            );
        }
    }

    #[inline(never)]
    fn with_room<const BYTES: usize>(
        here: &std::sync::mpsc::Sender<u32>,
        go_on: &std::sync::mpsc::Receiver<()>,
    ) -> u8 {
        let much = std::hint::black_box([1u8; BYTES]);
        // SAFETY: a plain query.
        here.send(unsafe { GetCurrentThreadId() }).unwrap();
        let _ = go_on.recv();
        std::hint::black_box(&much)[BYTES - 1]
    }

    #[test]
    fn those_that_called_are_found_behind_a_large_frame() {
        fn frames_behind<const BYTES: usize>() -> usize {
            let ((go_on, waits), (here, there)) =
                (std::sync::mpsc::channel(), std::sync::mpsc::channel());
            let one = std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn(move || with_room::<BYTES>(&here, &waits))
                .unwrap();
            let thread = open(there.recv().unwrap()).unwrap();
            until_it_waits(&thread);
            let (mut copy, mut frames) = (Vec::new(), Vec::new());
            thread.stack(&mut copy, &mut frames);
            go_on.send(()).unwrap();
            assert_eq!(one.join().unwrap(), 1);
            frames.len()
        }
        let few = frames_behind::<1000>();
        assert!((5..MAX_FRAMES).contains(&few), "{few}");
        assert_eq!(
            [frames_behind::<300_000>(), frames_behind::<3_000_000>()],
            [few; 2]
        );
    }

    /// Detours and overlays write code of their own, which no module has.
    #[test]
    fn those_that_called_code_of_no_module_are_found() {
        use windows_sys::Win32::System::Memory::{
            MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc,
        };
        #[link(name = "kernel32", kind = "raw-dylib")]
        unsafe extern "system" {
            fn RtlAddFunctionTable(table: *const [u32; 3], count: u32, base: u64) -> u8;
        }
        type Call = extern "system" fn(extern "system" fn(*const c_void), *const c_void);
        struct Waits(std::sync::mpsc::Sender<u32>, std::sync::mpsc::Receiver<()>);
        extern "system" fn waits(it: *const c_void) {
            // SAFETY: what the thread below gives.
            let Waits(here, go_on) = unsafe { &*it.cast() };
            with_room::<8>(here, go_on);
        }
        // `sub rsp, 28h`, `mov rax, rcx`, `mov rcx, rdx`, `call rax`, `add rsp, 28h`, `ret`, and
        // what is to be known of that to unwind it. SAFETY: memory of its own, which stays.
        let code = unsafe {
            let code = VirtualAlloc(
                std::ptr::null(),
                4096,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_EXECUTE_READWRITE,
            )
            .cast::<u8>();
            assert!(!code.is_null());
            code.cast::<[u8; 17]>().write([
                0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xC8, 0x48, 0x89, 0xD1, 0xFF, 0xD0, 0x48, 0x83,
                0xC4, 0x28, 0xC3,
            ]);
            code.add(0x80)
                .cast::<[u8; 8]>()
                .write([1, 4, 1, 0, 4, 0x42, 0, 0]);
            code.add(0x40).cast::<[u32; 3]>().write([0, 17, 0x80]);
            assert_ne!(
                RtlAddFunctionTable(code.add(0x40).cast(), 1, code as u64),
                0
            );
            code as usize
        };
        let ((go_on, goes), (here, there)) =
            (std::sync::mpsc::channel(), std::sync::mpsc::channel());
        let one = std::thread::spawn(move || {
            // SAFETY: the code above.
            let call: Call = unsafe { std::mem::transmute(code) };
            let told = Waits(here, goes);
            call(waits, (&raw const told).cast());
        });
        let thread = open(there.recv().unwrap()).unwrap();
        until_it_waits(&thread);
        let (mut copy, mut frames) = (Vec::new(), Vec::new());
        thread.stack(&mut copy, &mut frames);
        go_on.send(()).unwrap();
        one.join().unwrap();
        let at = frames
            .iter()
            .position(|&pc| pc == code as u64 + 12)
            .expect("the code is not in the stack");
        assert!(
            frames.len() > at + 3,
            "{} frames, the code is the {at}th",
            frames.len()
        );
    }

    #[test]
    fn what_is_no_time_is_left_out() {
        let seconds = |list| {
            times(list)
                .iter()
                .map(std::time::Duration::as_secs_f64)
                .collect::<Vec<_>>()
        };
        assert_eq!(seconds("30, 2.5,-1,0"), [0.0, 0.0, 2.5, 30.0]);
        assert_eq!(seconds("inf,1e300,x,,7,-inf"), [0.0, 7.0]);
        assert!(seconds("").is_empty() && seconds("soon").is_empty());
    }
}
