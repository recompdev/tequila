//! Where every thread is: `LARP_STACKS=<seconds>[,<seconds>...]` logs
//! each thread's unwound stack as `module+rva` that many seconds after
//! [`dump_stacks_on_schedule`], to find what a title waits on.

use std::cell::Cell;
use std::ffi::c_void;
use std::io::Write;
use std::ops::Range;
use std::sync::{Mutex, PoisonError};

use windows_sys::Wdk::System::Threading::{
    NtQueryInformationThread, ThreadBasicInformation, ThreadQuerySetWin32StartAddress,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, FreeLibrary, HANDLE, HMODULE, INVALID_HANDLE_VALUE, LocalFree, NTSTATUS, STATUS_NO_MORE_ENTRIES, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, CONTEXT_FULL_AMD64, GetThreadContext, ReadProcessMemory, RtlLookupFunctionEntry,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleHandleExW,
};
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, GetThreadDescription, GetThreadId,
    OpenThread, ResumeThread, SuspendThread, THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION,
    THREAD_QUERY_LIMITED_INFORMATION, THREAD_SUSPEND_RESUME, THREAD_SYNCHRONIZE, WaitForSingleObject,
};

use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;

use crate::crash::{MAX_FRAMES, locate, unwind_into, within_limits};

/// Reads `LARP_STACKS` and, if set, starts a thread that logs every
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

/// What `LARP_STACKS` asks for, the soonest first. What is no number is left out, and so is what is no time, as `inf` and `1e300`.
fn times(list: &str) -> Vec<std::time::Duration> {
    let seconds = list.split(',').filter_map(|t| t.trim().parse::<f64>().ok());
    let mut times: Vec<_> = seconds.filter_map(|t| std::time::Duration::try_from_secs_f64(t.max(0.0)).ok()).collect();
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

/// A thread of this process, open to be looked at more than once.
pub struct Thread {
    id: u32,
    handle: HANDLE,
    /// Its environment block, there as long as the thread is.
    teb: *const usize,
}

impl Thread {
    /// All but the calling one. (Those that end in the meantime are left out.)
    pub fn others() -> Vec<Thread> {
        within_limits();
        ids_of_others().into_iter().filter_map(Thread::open).collect()
    }

    fn open(id: u32) -> Option<Thread> {
        let access = THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION;
        // SAFETY: opens a thread of our own process.
        let handle = unsafe { OpenThread(access, 0, id) };
        if handle.is_null() {
            return None;
        }
        let mut thread = Thread { id, handle, teb: std::ptr::null() };
        thread.teb = thread.basic()?.teb;
        (!thread.teb.is_null()).then_some(thread)
    }

    /// The system's number for it.
    pub fn id(&self) -> u32 {
        self.id
    }

    /// What it was named, if it was.
    pub fn name(&self) -> String {
        name_of(self.handle)
    }

    /// The function it began with, as Windows was told.
    pub fn begins(&self) -> usize {
        start_of(self.handle)
    }

    /// How much it has worked since it began, in cycles of the processor. (It is not stopped for that.)
    pub fn cycles(&self) -> u64 {
        let mut cycles = 0;
        // SAFETY: a thread that is open for queries; writes our own number.
        unsafe { QueryThreadCycleTime(self.handle, &mut cycles) };
        cycles
    }

    /// Where it is, and the return addresses of those that called, the innermost first. It is stopped for as long as it takes to copy its stack,
    /// some ten microseconds. Nothing: it has ended.
    ///
    /// Who called is found in the copy, when it runs again. That asks the system which function an address is in, which takes the lock of the
    /// loader's table of functions; a thread stopped while it loads a module has that lock, and both would wait for ever.
    pub fn stack(&self, frames: &mut Vec<u64>) {
        // (Once in millions of looks Windows does not say where a thread is that is there, with `ERROR_GEN_FAILURE`, and does when asked again.)
        const TRIES: usize = 4;
        frames.clear();
        frames.reserve(MAX_FRAMES);
        // (Taken, not borrowed: a thread that is at its end has none any more, and one that looks may crash and look again.)
        let mut copy = COPY.try_with(Cell::take).unwrap_or_default();
        for bytes in COPIED {
            if size_of_val(&copy[..]) < bytes {
                copy = Vec::new();
                // (When there is no memory left, where the threads are is wanted all the more: then as much as is known without this.)
                if copy.try_reserve_exact(bytes / size_of::<u128>()).is_err() {
                    break;
                }
                copy.resize(bytes / size_of::<u128>(), 0);
            }
            let Some((context, copied)) = (0..TRIES).find_map(|_| self.stopped(&mut copy[..bytes / size_of::<u128>()])) else { break };
            let at = copy.as_mut_ptr().cast::<u64>();
            // SAFETY: that much of the copy was written, and no more than there is.
            let stack = unsafe { std::slice::from_raw_parts_mut(at, copied / size_of::<u64>()) };
            let (context, mut held) = (moved(context, stack), Held::default());
            frames.clear();
            unwind_into(context, at as usize, at as usize + size_of_val(stack), |pc| held.hold(pc), frames);
            // (Most of the time this is the first one.)
            if frames.len() == MAX_FRAMES || copied < bytes {
                break;
            }
        }
        if size_of_val(&copy[..]) <= KEPT {
            let _ = COPY.try_with(|kept| kept.set(copy));
        }
    }

    /// Its registers, and how many bytes of its stack are in `copy`, from where it is in it on. Besides the copying only calls of the kernel's are
    /// made while it is stopped: whatever lock this process has, the thread may hold it.
    fn stopped(&self, copy: &mut [u128]) -> Option<(CONTEXT, usize)> {
        /// Whoever stops another has this. Two that stop each other would both stand still for good, and more than one looks: when the game stands
        /// still up to three threads tell where all are, themselves included.
        static ONE: Mutex<()> = Mutex::new(());
        // SAFETY: zeroed is a valid CONTEXT.
        let mut context = Aligned(unsafe { std::mem::zeroed() });
        context.0.ContextFlags = CONTEXT_FULL_AMD64;
        let (mut stack, mut copied) = ([0usize; 2], 0);
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: stops, reads and lets go on a thread that is not this one. The kernel checks that its block is there, with the base of its stack
        // at +8 and the limit, which moves as the stack grows, at +0x10. It stands still once its registers are known, so what is there of its
        // stack then stays, and no more of that is copied than `copy` takes. (If the kernel copies that too, it is stopped for longer.)
        unsafe {
            if SuspendThread(self.handle) == u32::MAX {
                return None;
            }
            let known = GetThreadContext(self.handle, &mut context.0) != 0;
            if known && ReadProcessMemory(GetCurrentProcess(), self.teb.add(1).cast(), stack.as_mut_ptr().cast(), size_of_val(&stack), &mut copied) != 0 {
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
            ResumeThread(self.handle);
            known.then_some((context.0, copied))
        }
    }

    /// The beginning of the function `address` lies in (or of the part of it that has unwind data of its own); itself if nobody knows.
    pub fn function(address: u64) -> u64 {
        let mut image = 0;
        // SAFETY: looks up the entry of the function table that covers the address; what is found stays with its module.
        unsafe {
            let entry = RtlLookupFunctionEntry(address, &mut image, std::ptr::null_mut());
            if entry.is_null() { address } else { image + u64::from((*entry).BeginAddress) }
        }
    }

    fn basic(&self) -> Option<BasicInfo> {
        let mut info = BasicInfo {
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
                self.handle,
                ThreadBasicInformation,
                (&raw mut info).cast(),
                size_of::<BasicInfo>() as u32,
                std::ptr::null_mut(),
            )
        };
        (status == 0).then_some(info)
    }
}

/// As much of a stack is copied, in bytes, from the innermost frame on: so much that there is room for all frames as good as always, and more if
/// they turn out not to be in it. (Only what is used of it is copied. It takes some 10 microseconds for 100 KB, and 2 milliseconds for 16 MB.)
const COPIED: [usize; 3] = [128 << 10, 1 << 20, 16 << 20];
/// No more than that is kept for the next look.
const KEPT: usize = COPIED[1];

thread_local! {
    /// Room for the next stack that is looked at. (In sixteens: a function may have its stack aligned to that.)
    static COPY: Cell<Vec<u128>> = const { Cell::new(Vec::new()) };
}

/// Makes a copied stack one of its own: what points into the original, in the registers and on the stack, points to the same place of `stack`.
/// (A number that only looks like it is changed too. Nobody is called back to that one.)
fn moved(mut context: CONTEXT, stack: &mut [u64]) -> CONTEXT {
    let (from, to) = (context.Rsp & !15, stack.as_ptr() as u64);
    let original = from..from + size_of_val(stack) as u64;
    let to_copy = |word: &mut u64| {
        if original.contains(word) {
            *word = *word - from + to;
        }
    };
    let c = &mut context;
    [&mut c.Rsp, &mut c.Rbp, &mut c.Rbx, &mut c.Rsi, &mut c.Rdi, &mut c.R12, &mut c.R13, &mut c.R14, &mut c.R15].into_iter().for_each(to_copy);
    stack.iter_mut().for_each(to_copy);
    context
}

/// Modules that stay loaded until this is dropped. (The thread that was in them runs, and may be the one that frees them.)
#[derive(Default)]
struct Held(Vec<(HMODULE, Range<u64>)>);

impl Held {
    /// Holds the one `pc` is in. No: it is on its way out (or in), and Windows gives it to nobody any more. Its functions are still known then, but
    /// what is written of them may be gone before it is read.
    fn hold(&mut self, pc: u64) -> bool {
        if self.0.iter().any(|(_, at)| at.contains(&pc)) {
            return true;
        }
        let mut module = std::ptr::null_mut();
        // SAFETY: takes a reference to the module the address is in, if there is one. Its headers are mapped as long as we have that: where the
        // second ones are, and in those how large it is.
        unsafe {
            if GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, pc as *const u16, &mut module) == 0 {
                // (What is in no module at all stays: the stubs of detours and overlays, and some code of the system's own behind `ntdll`.)
                const ASK: u32 = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
                let mut about: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
                return GetModuleHandleExW(ASK, pc as *const u16, &mut module) == 0
                    && VirtualQuery(pc as *const c_void, &mut about, size_of_val(&about)) != 0
                    && about.State == MEM_COMMIT;
            }
            let base = module as usize;
            let bytes = ((base + ((base + 0x3C) as *const u32).read_unaligned() as usize + 0x50) as *const u32).read_unaligned();
            self.0.push((module, base as u64..base as u64 + u64::from(bytes)));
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

impl Drop for Thread {
    fn drop(&mut self) {
        // SAFETY: we opened it.
        unsafe { CloseHandle(self.handle) };
    }
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    /// Opens the thread behind `thread` in the list of `process` (null: its first).
    fn NtGetNextThread(
        process: HANDLE,
        thread: HANDLE,
        access: u32,
        attributes: u32,
        flags: u32,
        next: *mut HANDLE,
    ) -> NTSTATUS;
}

/// The numbers of this process's other threads.
///
/// The process itself is asked, not a snapshot. That one has the threads of every process on the PC, and each step through it maps and unmaps a view
/// in this one, for which everybody who needs memory waits. The renderer looks twice every five seconds (`driver::look`, `driver::aside`): with 5100
/// threads on a PC that took 140 to 340 ms in play, with frames of 50 to 200 ms in it. This takes a fifth of a millisecond for 150 threads.
fn ids_of_others() -> Vec<u32> {
    const TRIES: usize = 20;
    (0..TRIES).find_map(|_| ids_from_process()).unwrap_or_else(ids_from_snapshot)
}

/// Nothing: Windows does not say, or the list was cut short. (It ends where the thread it goes on from has ended in the meantime.)
fn ids_from_process() -> Option<Vec<u32>> {
    const ACCESS: u32 = THREAD_QUERY_LIMITED_INFORMATION | THREAD_SYNCHRONIZE;
    // SAFETY: a plain query.
    let me = unsafe { GetCurrentThreadId() };
    let (mut ids, mut last) = (Vec::with_capacity(256), std::ptr::null_mut());
    loop {
        let mut next = std::ptr::null_mut();
        // SAFETY: goes from a thread that is open to the next one, which is open then; the former is closed behind that, once.
        let (status, ended) = unsafe {
            let status = NtGetNextThread(GetCurrentProcess(), last, ACCESS, 0, 0, &mut next);
            let ended = status != 0 && !last.is_null() && WaitForSingleObject(last, 0) != WAIT_TIMEOUT;
            if !last.is_null() {
                CloseHandle(last);
            }
            (status, ended)
        };
        if status != 0 {
            return (status == STATUS_NO_MORE_ENTRIES && !ended).then_some(ids);
        }
        // SAFETY: it is open.
        let id = unsafe { GetThreadId(next) };
        if id != 0 && id != me {
            ids.push(id);
        }
        last = next;
    }
}

fn ids_from_snapshot() -> Vec<u32> {
    // SAFETY: plain queries and a snapshot of this process's threads.
    let (me, process, snapshot) = unsafe {
        (
            GetCurrentThreadId(),
            GetCurrentProcessId(),
            CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0),
        )
    };
    let mut ids = Vec::new();
    if snapshot == INVALID_HANDLE_VALUE {
        return ids;
    }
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
    ids
}

/// Says where every other thread is, as warnings: those are in the log's file at once, and what the program writes to stderr by itself is in no
/// player's report. (Where no log takes warnings, stderr has it.)
pub fn dump_stacks() {
    if tracing::enabled!(tracing::Level::WARN) {
        tell_stacks(|text| tracing::warn!("{text}"));
    } else {
        let mut stderr = std::io::stderr();
        tell_stacks(|text| {
            let _ = writeln!(stderr, "{text}");
        });
    }
}

/// How many threads there are, and then each of them at once: the program may end before the last one.
fn tell_stacks(mut say: impl FnMut(&str)) {
    let threads = Thread::others();
    say(&format!("larp: stacks of {} threads", threads.len()));
    let mut frames = Vec::new();
    for thread in threads {
        // (It runs again when this comes back. Whoever writes the log may wait for it.)
        thread.stack(&mut frames);
        let (priority, base) = thread.basic().map_or((0, 0), |b| (b.priority, b.base_priority));
        let head = format!(
            "  thread {} \"{}\" start {} priority {priority} (base {base})",
            thread.id,
            thread.name(),
            locate(start_of(thread.handle))
        );
        say(&with_frames(head, frames.iter().map(|&pc| locate(pc as usize))));
    }
}

/// A line for the thread, and one for each of its frames.
fn with_frames(mut text: String, frames: impl Iterator<Item = String>) -> String {
    for (i, frame) in frames.enumerate() {
        text += &format!("\n    #{i:<2} {frame}");
    }
    text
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

    static AT: AtomicU32 = AtomicU32::new(0);

    #[inline(never)]
    fn stands_here(go_on: &std::sync::mpsc::Receiver<()>) -> u32 {
        // SAFETY: a plain query.
        AT.store(unsafe { GetCurrentThreadId() }, SeqCst);
        go_on.recv().unwrap();
        AT.fetch_add(1, SeqCst)
    }

    #[test]
    fn a_thread_is_looked_at_and_goes_on() {
        let (go_on, waits) = std::sync::mpsc::channel();
        let one = std::thread::Builder::new().name("the one that waits".into()).spawn(move || stands_here(&waits)).unwrap();
        while AT.load(SeqCst) == 0 {
            std::thread::yield_now();
        }
        let id = AT.load(SeqCst);
        let all = Thread::others();
        // SAFETY: a plain query.
        assert!(all.iter().all(|t| t.id() != unsafe { GetCurrentThreadId() }));
        let thread = all.into_iter().find(|t| t.id() == id).expect("it is among them");
        assert_eq!(thread.name(), "the one that waits");
        let (mut frames, here) = (Vec::new(), Thread::function(stands_here as *const () as u64));
        let found = |frames: &[u64]| frames.iter().skip(1).any(|&pc| Thread::function(pc) == here);
        // (It may still be on its way into the wait.)
        for _ in 0..1000 {
            thread.stack(&mut frames);
            if found(&frames) {
                break;
            }
            std::thread::yield_now();
        }
        assert!(found(&frames), "{:?}", frames.iter().map(|&pc| locate(pc as usize)).collect::<Vec<_>>());
        go_on.send(()).unwrap();
        assert_eq!(one.join().unwrap(), id);
        // One that has ended has no stack any more.
        thread.stack(&mut frames);
        assert!(frames.is_empty());
        assert_eq!(Thread::function(0x10), 0x10);
    }

    #[inline(never)]
    fn deep(calls: usize, here: &std::sync::mpsc::Sender<u32>, go_on: &std::sync::mpsc::Receiver<()>) -> usize {
        let much = std::hint::black_box([calls; 1000]);
        if calls > 0 {
            // (The compiler's functions around it have a register for their frame, which points into the stack.)
            let below = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| deep(calls - 1, here, go_on))).unwrap();
            return below + std::hint::black_box(much)[calls];
        }
        // SAFETY: a plain query.
        here.send(unsafe { GetCurrentThreadId() }).unwrap();
        let _ = go_on.recv();
        1
    }

    /// Until it has nothing more to do on its stack.
    fn until_it_waits(thread: &Thread) {
        let mut cycles = 0;
        while cycles != thread.cycles() {
            cycles = thread.cycles();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn the_copy_of_a_stack_says_what_the_stack_does() {
        for calls in [0, 1, 4, 30] {
            let ((go_on, waits), (here, there)) = (std::sync::mpsc::channel(), std::sync::mpsc::channel());
            let one = std::thread::spawn(move || deep(calls, &here, &waits));
            let thread = Thread::open(there.recv().unwrap()).unwrap();
            until_it_waits(&thread);
            let (mut frames, mut original) = (Vec::new(), Vec::new());
            thread.stack(&mut frames);
            let (context, copied) = thread.stopped(&mut vec![0; COPIED[1] / 16]).unwrap();
            // SAFETY: its block, as long as it waits.
            let (low, high) = unsafe { (*thread.teb.add(2), *thread.teb.add(1)) };
            assert_eq!(copied, high - (context.Rsp as usize & !15));
            unwind_into(context, low, high, |_| true, &mut original);
            assert_eq!(frames, original);
            assert!(frames.len() == MAX_FRAMES || frames.len() > 5 + calls && calls < 30, "{}", frames.len());
            go_on.send(()).unwrap();
            assert!(one.join().unwrap() > calls);
        }
    }

    /// What a thread that loads a module holds, looks need too: one that stopped it there waited for it, and it for the look.
    #[test]
    fn a_thread_that_loads_a_module_is_not_kept_from_it() {
        use std::sync::atomic::{AtomicBool, AtomicUsize};
        use std::time::{Duration, Instant};
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
        // (A small one, which nothing here needs.)
        let module = || windows_sys::w!("msimg32.dll");
        let (over, looks, loads) = (&AtomicBool::new(false), &AtomicUsize::new(0), &AtomicUsize::new(0));
        let (say, said) = std::sync::mpsc::channel();
        let stood_still = std::thread::scope(|s| {
            s.spawn(move || {
                // SAFETY: a plain query.
                say.send(unsafe { GetCurrentThreadId() }).unwrap();
                while !over.load(SeqCst) {
                    // SAFETY: a module of the system's, let go again.
                    unsafe {
                        let it = LoadLibraryExW(module(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
                        assert!(!it.is_null());
                        windows_sys::Win32::Foundation::FreeLibrary(it);
                    }
                    loads.fetch_add(1, SeqCst);
                }
            });
            let id = said.recv().unwrap();
            s.spawn(move || {
                let thread = Thread::others().into_iter().find(|t| t.id() == id).unwrap();
                let mut frames = Vec::new();
                while !over.load(SeqCst) {
                    thread.stack(&mut frames);
                    // (At the end it may be gone first.)
                    assert!(!frames.is_empty() || over.load(SeqCst));
                    looks.fetch_add(1, SeqCst);
                }
            });
            let thread = Thread::open(id).unwrap();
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
                if began.elapsed() > Duration::from_secs(3) && now > 1000 && loads.load(SeqCst) > 100 {
                    break false;
                }
            };
            over.store(true, SeqCst);
            if stood_still {
                // SAFETY: lets it go on, so that this test ends and no other one waits for what it holds.
                unsafe { ResumeThread(thread.handle) };
            }
            stood_still
        });
        assert!(!stood_still, "after {looks:?} looks and {loads:?} loads both threads wait for each other");
        // SAFETY: a plain query.
        assert!(unsafe { GetModuleHandleW(module()) }.is_null(), "a look kept the module");
    }

    /// A game can hang in the loader, and just then its stacks are wanted.
    #[test]
    fn looks_do_not_wait_for_the_loaders_lock() {
        #[link(name = "ntdll", kind = "raw-dylib")]
        unsafe extern "system" {
            fn LdrLockLoaderLock(flags: u32, disposition: *mut u32, cookie: *mut usize) -> NTSTATUS;
            fn LdrUnlockLoaderLock(flags: u32, cookie: usize) -> NTSTATUS;
        }
        let (go_on, waits) = std::sync::mpsc::channel::<()>();
        let (say, said) = std::sync::mpsc::channel();
        let (ask, asked) = std::sync::mpsc::channel();
        let looker = std::thread::spawn(move || {
            let id: u32 = asked.recv().unwrap();
            let thread = Thread::others().into_iter().find(|t| t.id() == id).unwrap();
            let mut frames = Vec::new();
            for _ in 0..2 {
                thread.stack(&mut frames);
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

    /// More than one looks when the game stands still, and each finds the others among its threads.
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
                let (other, mut frames) = (Thread::open(ids[1 - me].load(SeqCst)).unwrap(), Vec::new());
                while looks.iter().any(|l| l.load(SeqCst) < ENOUGH) {
                    other.stack(&mut frames);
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
            assert!(at.elapsed() < Duration::from_secs(5), "after {looks:?} looks both stand still");
        }
    }

    #[inline(never)]
    fn with_room<const BYTES: usize>(here: &std::sync::mpsc::Sender<u32>, go_on: &std::sync::mpsc::Receiver<()>) -> u8 {
        let much = std::hint::black_box([1u8; BYTES]);
        // SAFETY: a plain query.
        here.send(unsafe { GetCurrentThreadId() }).unwrap();
        let _ = go_on.recv();
        std::hint::black_box(&much)[BYTES - 1]
    }

    #[test]
    fn those_that_called_are_found_behind_a_large_frame() {
        fn frames_behind<const BYTES: usize>() -> usize {
            let ((go_on, waits), (here, there)) = (std::sync::mpsc::channel(), std::sync::mpsc::channel());
            let one = std::thread::Builder::new().stack_size(64 << 20).spawn(move || with_room::<BYTES>(&here, &waits)).unwrap();
            let thread = Thread::open(there.recv().unwrap()).unwrap();
            until_it_waits(&thread);
            let mut frames = Vec::new();
            thread.stack(&mut frames);
            go_on.send(()).unwrap();
            assert_eq!(one.join().unwrap(), 1);
            frames.len()
        }
        let few = frames_behind::<1000>();
        assert!((5..MAX_FRAMES).contains(&few), "{few}");
        assert_eq!([frames_behind::<300_000>(), frames_behind::<3_000_000>()], [few; 2]);
    }

    /// Detours and overlays write code of their own, which no module has.
    #[test]
    fn those_that_called_code_of_no_module_are_found() {
        use windows_sys::Win32::System::Memory::{MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};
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
        // `sub rsp, 28h`, `mov rax, rcx`, `mov rcx, rdx`, `call rax`, `add rsp, 28h`, `ret`, and what is to be known of that to unwind it.
        // SAFETY: memory of its own, which stays.
        let code = unsafe {
            let code = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE).cast::<u8>();
            assert!(!code.is_null());
            code.cast::<[u8; 17]>().write([0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xC8, 0x48, 0x89, 0xD1, 0xFF, 0xD0, 0x48, 0x83, 0xC4, 0x28, 0xC3]);
            code.add(0x80).cast::<[u8; 8]>().write([1, 4, 1, 0, 4, 0x42, 0, 0]);
            code.add(0x40).cast::<[u32; 3]>().write([0, 17, 0x80]);
            assert_ne!(RtlAddFunctionTable(code.add(0x40).cast(), 1, code as u64), 0);
            code as usize
        };
        let ((go_on, goes), (here, there)) = (std::sync::mpsc::channel(), std::sync::mpsc::channel());
        let one = std::thread::spawn(move || {
            // SAFETY: the code above.
            let call: Call = unsafe { std::mem::transmute(code) };
            let told = Waits(here, goes);
            call(waits, (&raw const told).cast());
        });
        let thread = Thread::open(there.recv().unwrap()).unwrap();
        until_it_waits(&thread);
        let mut frames = Vec::new();
        thread.stack(&mut frames);
        go_on.send(()).unwrap();
        one.join().unwrap();
        let at = frames.iter().position(|&pc| pc == code as u64 + 12).expect("the code is not in the stack");
        assert!(frames.len() > at + 3, "{} frames, the code is the {at}th", frames.len());
    }

    /// As one that crashes there does.
    #[test]
    fn one_at_its_end_can_still_look() {
        struct AtTheEnd(u32, std::sync::mpsc::Sender<usize>);
        impl Drop for AtTheEnd {
            fn drop(&mut self) {
                let mut frames = Vec::new();
                Thread::open(self.0).unwrap().stack(&mut frames);
                self.1.send(frames.len()).unwrap();
            }
        }
        thread_local!(static LAST: Cell<Option<AtTheEnd>> = const { Cell::new(None) });
        // SAFETY: a plain query.
        let me = unsafe { GetCurrentThreadId() };
        let (say, said) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // (What is used first goes last.)
            LAST.set(Some(AtTheEnd(me, say)));
            Thread::open(me).unwrap().stack(&mut Vec::new());
        });
        assert!(said.recv().unwrap() > 3);
    }

    #[test]
    fn what_is_no_time_is_left_out() {
        let seconds = |list| times(list).iter().map(std::time::Duration::as_secs_f64).collect::<Vec<_>>();
        assert_eq!(seconds("30, 2.5,-1,0"), [0.0, 0.0, 2.5, 30.0]);
        assert_eq!(seconds("inf,1e300,x,,7,-inf"), [0.0, 7.0]);
        assert!(seconds("").is_empty() && seconds("soon").is_empty());
    }

    /// Keeps what is said, as the log's file does.
    struct Log(std::sync::Arc<std::sync::Mutex<Vec<(tracing::Level, String)>>>);

    impl tracing::Subscriber for Log {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            struct Message(String);
            impl tracing::field::Visit for Message {
                fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                    if field.name() == "message" {
                        self.0 = format!("{value:?}");
                    }
                }
            }
            let mut message = Message(String::new());
            event.record(&mut message);
            self.0.lock().unwrap().push((*event.metadata().level(), message.0));
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    #[test]
    fn the_stacks_of_a_game_that_hangs_are_in_the_log() {
        let (go_on, waits) = std::sync::mpsc::channel::<()>();
        let (here, there) = std::sync::mpsc::channel();
        let one = std::thread::Builder::new().name("the one that hangs".into()).spawn(move || {
            here.send(()).unwrap();
            waits.recv().unwrap();
        });
        there.recv().unwrap();
        let said = std::sync::Arc::default();
        tracing::subscriber::with_default(Log(std::sync::Arc::clone(&said)), dump_stacks);
        go_on.send(()).unwrap();
        one.unwrap().join().unwrap();
        let said = said.lock().unwrap();
        // Warnings: those don't wait for the thread that writes the log.
        assert!(said.iter().all(|(level, _)| *level == tracing::Level::WARN));
        let (first, threads) = said.split_first().expect("how many there are");
        assert_eq!(first.1, format!("larp: stacks of {} threads", threads.len()));
        let hangs = threads.iter().find(|(_, text)| text.contains("\"the one that hangs\" start ")).expect("it is among them");
        let frames: Vec<&str> = hangs.1.lines().skip(1).collect();
        assert!(frames.len() > 2, "{}", hangs.1);
        assert!(frames.iter().enumerate().all(|(i, line)| line.starts_with(&format!("    #{i:<2} "))), "{}", hangs.1);
    }

    #[test]
    fn a_thread_and_its_frames_are_a_line_each() {
        let frames = ["ntdll.dll+0x1", "tequila.exe+0x2"].map(str::to_owned);
        assert_eq!(with_frames("  thread 7".into(), frames.into_iter()), "  thread 7\n    #0  ntdll.dll+0x1\n    #1  tequila.exe+0x2");
        assert_eq!(with_frames("  thread 8".into(), std::iter::empty()), "  thread 8");
    }

    #[test]
    fn the_process_knows_all_of_its_threads() {
        use std::sync::atomic::{AtomicBool, AtomicUsize};
        const STAY: usize = 40;
        static HERE: AtomicUsize = AtomicUsize::new(0);
        let (over, stop) = (&AtomicBool::new(false), &std::sync::Barrier::new(STAY + 1));
        let mine = &std::sync::Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..STAY {
                s.spawn(move || {
                    // SAFETY: a plain query.
                    mine.lock().unwrap().push(unsafe { GetCurrentThreadId() });
                    HERE.fetch_add(1, SeqCst);
                    stop.wait();
                });
            }
            // Others begin and end all the time.
            s.spawn(move || while !over.load(SeqCst) {
                std::thread::spawn(|| ()).join().unwrap();
            });
            while HERE.load(SeqCst) < STAY {
                std::thread::yield_now();
            }
            let mine = mine.lock().unwrap().clone();
            let looks = (0..2000).filter_map(|_| ids_from_process());
            let whole = looks.map(|ids| assert!(mine.iter().all(|id| ids.contains(id)), "{ids:?}")).count();
            let snapshot = ids_from_snapshot();
            over.store(true, SeqCst);
            stop.wait();
            assert!(whole > 1000, "{whole}");
            assert!(mine.iter().all(|id| snapshot.contains(id)));
        });
    }
}
