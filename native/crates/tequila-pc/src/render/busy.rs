//! Which of the process's threads work and which wait: every [`EVERY`] seconds a line with the busiest ones, each with its share of one processor, and how
//! busy all processors are with the game and with everything (`docs/PC_RENDER.md`, "Busy threads"). `LARP_PC_BUSY_THREADS=0`: none.
//!
//! Without it a report does not say whether a slow game had the processor full, nor with what. The classic version has the same line.
//!
//! No thread is stopped for it: Windows is asked a question or two about each. That still takes a while with some hundred threads, so a thread of its own
//! asks, below the others' priority, and no frame waits for it.
//!
//! From Tequila (`crates/larp-gpu/src/busythreads.rs`).
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, LocalFree};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, GetCurrentThreadId, GetProcessIoCounters, GetProcessTimes, GetSystemTimes, GetThreadDescription, GetThreadId,
    GetThreadTimes, IO_COUNTERS, OpenThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL, THREAD_QUERY_INFORMATION, THREAD_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;

const EVERY: Duration = Duration::from_secs(15);
/// Threads the line names.
const NAMED: usize = 12;

/// What a thread of the engine's does, by where it comes past: the engine gives most of them no names.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub(crate) enum Role {
    Jobs = 1,
    Records = 2,
    EndsFrames = 4,
}
const ROLES: [(Role, &str); 3] = [(Role::Jobs, "does jobs"), (Role::Records, "records lists"), (Role::EndsFrames, "ends frames")];

/// Threads with a role at most; later ones go without.
const SLOTS: usize = 64;
/// Each thread's number (0: free) and its roles.
static SLOT: [[AtomicU32; 2]; SLOTS] = [const { [const { AtomicU32::new(0) }; 2] }; SLOTS];

/// This thread, one of the engine's, does `role`. After the first time a look at a value of its own.
#[inline]
pub(crate) fn here(role: Role) {
    thread_local!(static MINE: Cell<u32> = const { Cell::new(0) });
    let had = MINE.get();
    if had & role as u32 == 0 {
        MINE.set(had | role as u32);
        note(had | role as u32);
    }
}

#[cold]
fn note(roles: u32) {
    // SAFETY: always there.
    let thread = unsafe { GetCurrentThreadId() };
    let mine = SLOT.iter().find(|s| s[0].load(Relaxed) == thread);
    if let Some(slot) = mine.or_else(|| SLOT.iter().find(|s| s[0].compare_exchange(0, thread, Relaxed, Relaxed).is_ok())) {
        slot[1].store(roles, Relaxed);
    }
}

fn roles_of(thread: u32) -> String {
    let roles = SLOT.iter().find(|s| s[0].load(Relaxed) == thread).map_or(0, |s| s[1].load(Relaxed));
    let names: Vec<&str> = ROLES.iter().filter(|(role, _)| roles & *role as u32 != 0).map(|(_, name)| *name).collect();
    names.join(", ")
}

/// Threads that ended give their places back: their numbers may go to others.
fn forget_ended(threads: &[Ran]) {
    for slot in &SLOT {
        let thread = slot[0].load(Relaxed);
        if thread != 0 && !threads.iter().any(|r| r.thread == thread) {
            slot[1].store(0, Relaxed);
            slot[0].store(0, Relaxed);
        }
    }
}

/// One thread at a reading: the processor cycles it has run, and its time in Windows and in all (100 ns units, in steps of the clock's tick).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Ran {
    thread: u32,
    cycles: u64,
    system: u64,
    all: u64,
}

/// One reading of the process.
struct Reading {
    at: Instant,
    /// The clock the threads' cycles are counted by.
    clock: u64,
    threads: Vec<Ran>,
    process: u64,
    idle: u64,
    total: u64,
    faults: u32,
    read: u64,
}

/// A thread's share of one processor between two readings, and the part of its time spent in Windows, both in percent.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Share {
    thread: u32,
    busy: f64,
    system: f64,
}

/// Each thread's share over `clock` cycles, the busiest first. One that is not in `before`, or had run for longer then than now (its number was given
/// again), began in between: all it ran counts.
fn shares(before: &[Ran], now: &[Ran], clock: u64) -> Vec<Share> {
    let before: HashMap<u32, Ran> = before.iter().map(|r| (r.thread, *r)).collect();
    let part = |part: u64, whole: u64| if whole == 0 { 0.0 } else { part as f64 * 100.0 / whole as f64 };
    let share = |r: &Ran| {
        let was = before.get(&r.thread).filter(|b| b.cycles <= r.cycles).copied().unwrap_or_default();
        Share {
            thread: r.thread,
            busy: part(r.cycles - was.cycles, clock),
            system: part(r.system.saturating_sub(was.system), r.all.saturating_sub(was.all)).min(100.0),
        }
    };
    let mut shares: Vec<Share> = now.iter().map(share).collect();
    shares.sort_by(|a, b| b.busy.total_cmp(&a.busy));
    shares
}

/// The busiest threads as the line names them, and how many more are busy for a tenth of a processor or longer.
fn busiest(shares: &[Share], name: impl Fn(u32) -> String) -> String {
    let named: Vec<String> = shares
        .iter()
        .take(NAMED)
        .filter(|s| s.busy >= 1.0)
        .map(|s| format!("{} {} {:.0}% ({:.0}% of it in Windows)", s.thread, name(s.thread), s.busy, s.system))
        .collect();
    let more = shares.iter().skip(NAMED).filter(|s| s.busy >= 10.0).count();
    format!("{}; {more} more over 10%", if named.is_empty() { "none over 1%".to_owned() } else { named.join(", ") })
}

/// The line for the `frames` shown between two readings. (None for a time too short to tell, or without a frame.)
fn line(before: &Reading, now: &Reading, frames: u64, name: impl Fn(u32) -> String) -> Option<String> {
    let seconds = now.at.saturating_duration_since(before.at).as_secs_f64();
    let total = now.total.saturating_sub(before.total);
    if seconds < 0.5 || total == 0 || frames == 0 {
        return None;
    }
    let (load, frames) = (|part: u64| (part as f64 * 100.0 / total as f64).clamp(0.0, 100.0), frames as f64);
    Some(format!(
        "threads over {frames:.0} frames ({:.1} ms each), by their share of one processor (near 100%: works all the time; far below: waits, or gets no \
         processor when the PC is full): {}; load of all processors: this process {:.0}%, the PC {:.0}%; per frame {:.0} page faults, {:.2} MB read",
        seconds * 1e3 / frames,
        busiest(&shares(&before.threads, &now.threads, now.clock.saturating_sub(before.clock)), name),
        load(now.process.saturating_sub(before.process)),
        load(total.saturating_sub(now.idle.saturating_sub(before.idle))),
        f64::from(now.faults.wrapping_sub(before.faults)) / frames,
        now.read.saturating_sub(before.read) as f64 / 1e6 / frames,
    ))
}

/// How the line names a thread: by its name, what it does for the engine, or the file it began in (a mod's has neither of the first two).
fn name(thread: u32) -> String {
    let (name, roles) = (named(thread).unwrap_or_default(), roles_of(thread));
    match (name.is_empty(), roles.is_empty()) {
        (false, true) => format!("\"{name}\""),
        (false, false) => format!("\"{name}\" (engine: {roles})"),
        (true, false) => format!("(engine: {roles})"),
        (true, true) => format!("(no name, began in {})", began_in(thread).unwrap_or_else(|| "?".to_owned())),
    }
}

/// Asks something about a thread of this process.
fn ask<T>(thread: u32, right: u32, what: impl FnOnce(HANDLE) -> Option<T>) -> Option<T> {
    // SAFETY: a handle that is opened and closed here.
    unsafe {
        let handle = OpenThread(right, 0, thread);
        if handle.is_null() {
            return None;
        }
        let answer = what(handle);
        CloseHandle(handle);
        answer
    }
}

fn named(thread: u32) -> Option<String> {
    ask(thread, THREAD_QUERY_LIMITED_INFORMATION, |handle| {
        let mut text = std::ptr::null_mut();
        // SAFETY: Windows gives a text that ends with a nought, which is given back here.
        unsafe {
            if GetThreadDescription(handle, &mut text) < 0 || text.is_null() {
                return None;
            }
            let len = (0..).take_while(|&i| *text.add(i) != 0).count();
            let name = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
            LocalFree(text.cast());
            Some(name)
        }
    })
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtGetNextThread(process: HANDLE, thread: HANDLE, access: u32, attributes: u32, flags: u32, next: *mut HANDLE) -> i32;
    fn NtQueryInformationThread(thread: HANDLE, class: u32, info: *mut std::ffi::c_void, len: u32, ret_len: *mut u32) -> i32;
}

/// The name of the file that the thread's first function is in.
fn began_in(thread: u32) -> Option<String> {
    /// `ThreadQuerySetWin32StartAddress`, which the limited right is refused.
    const START_ADDRESS: u32 = 9;
    const HOW: u32 = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    let start = ask(thread, THREAD_QUERY_INFORMATION, |handle| {
        let mut start = 0usize;
        // SAFETY: room for one address, of the size said.
        let asked = unsafe { NtQueryInformationThread(handle, START_ADDRESS, (&raw mut start).cast(), size_of::<usize>() as u32, std::ptr::null_mut()) };
        (asked >= 0).then_some(start)
    })?;
    let (mut module, mut path) = (std::ptr::null_mut(), [0u16; 512]);
    // SAFETY: only looks up whose address it is; the room is as large as said.
    let len = unsafe {
        if GetModuleHandleExW(HOW, start as *const u16, &mut module) == 0 {
            return None;
        }
        GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) as usize
    };
    // (The file alone: its folder can have the player's name in it.)
    let path = String::from_utf16_lossy(&path[..len.min(path.len())]);
    path.rsplit(['\\', '/']).next().filter(|file| !file.is_empty()).map(str::to_owned)
}

fn ticks(f: FILETIME) -> u64 {
    u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime)
}

const NO_TIME: FILETIME = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };

/// Every thread of the process. (Windows hands out one at a time, so there is no list of all threads of the PC to be made.)
fn threads() -> Vec<Ran> {
    let mut threads = Vec::with_capacity(256);
    let mut thread: HANDLE = std::ptr::null_mut();
    loop {
        let mut next: HANDLE = std::ptr::null_mut();
        // SAFETY: this process's threads; each handle is closed once the next one is there, and the questions have room for their answers.
        unsafe {
            let status = NtGetNextThread(GetCurrentProcess(), thread, THREAD_QUERY_LIMITED_INFORMATION, 0, 0, &mut next);
            if !thread.is_null() {
                CloseHandle(thread);
            }
            if status < 0 || next.is_null() {
                return threads;
            }
            thread = next;
            let ([mut made, mut gone, mut kernel, mut user], mut cycles) = ([NO_TIME; 4], 0);
            if QueryThreadCycleTime(thread, &mut cycles) != 0 && GetThreadTimes(thread, &mut made, &mut gone, &mut kernel, &mut user) != 0 {
                let system = ticks(kernel);
                threads.push(Ran { thread: GetThreadId(thread), cycles, system, all: system + ticks(user) });
            }
        }
    }
}

fn read() -> Option<Reading> {
    let [mut made, mut gone, mut kernel, mut user, mut idle, mut all_kernel, mut all_user] = [NO_TIME; 7];
    let mut memory = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    // SAFETY: plain questions about this process and the PC, with room for the answers; nought is a valid count.
    let io = unsafe {
        let (process, mut io) = (GetCurrentProcess(), std::mem::zeroed::<IO_COUNTERS>());
        if GetProcessTimes(process, &mut made, &mut gone, &mut kernel, &mut user) == 0 || GetSystemTimes(&mut idle, &mut all_kernel, &mut all_user) == 0 {
            return None;
        }
        GetProcessIoCounters(process, &mut io);
        let _ = K32GetProcessMemoryInfo(windows::Win32::Foundation::HANDLE(process), &mut memory, memory.cb);
        io
    };
    // SAFETY: every x86-64 processor has the instruction.
    let clock = unsafe { std::arch::x86_64::_rdtsc() };
    Some(Reading {
        at: Instant::now(),
        clock,
        threads: threads(),
        process: ticks(kernel) + ticks(user),
        idle: ticks(idle),
        // (The kernel's time has the idle time in it.)
        total: ticks(all_kernel) + ticks(all_user),
        faults: memory.PageFaultCount,
        read: io.ReadTransferCount,
    })
}

/// Starts it, unless it is turned off.
pub(super) fn start() -> std::io::Result<()> {
    if !super::dlss_inputs::says("LARP_PC_BUSY_THREADS") {
        return Ok(());
    }
    let work = || {
        // SAFETY: this thread. (It has time.)
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
        let mut last = None;
        loop {
            let (now, shown) = (read(), super::frames::so_far());
            if let Some(now) = &now {
                forget_ended(&now.threads);
                if let Some((before, had)) = &last
                    && let Some(line) = line(before, now, shown.saturating_sub(*had), name)
                {
                    tracing::info!("{line}");
                }
            }
            last = now.map(|now| (now, shown));
            std::thread::sleep(EVERY);
        }
    };
    std::thread::Builder::new().name("pc-busy".into()).spawn(work).map(drop)
}

#[cfg(test)]
#[path = "busy_tests.rs"]
mod tests;
