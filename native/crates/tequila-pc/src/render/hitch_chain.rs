//! What a long frame waited for, wait by wait (`docs/PC_RENDER.md`, "Long frames"): only with `LARP_PC_HITCH_CHAIN=1`.
//!
//! The sums of [`super::slow`] say what of ours took long, but not whether the frame waited for it, and nothing of the engine. So each thread notes its
//! waits, what it wakes and our own long work in memory of its own ([`Ring`]). When a frame was long, a thread of ours begins at its picture and goes
//! back ([`walk`]): while the thread that showed it was at work the time is that thread's; where it waited, the walk goes on with the thread that ended
//! the wait, at the moment it did. The pieces follow each other without a gap, so they always add up to the frame, and a piece nobody can account for
//! is called that ([`Cause::known`]) and never spread over the others.
//!
//! The waits are seen where the game's program and our library call Windows: ours stand in the place of Windows' functions in their tables of imports
//! ([`follow`]). They are put there when the first picture is shown and somebody asked for it. Where nobody did, no function is replaced, no thread is
//! started and nothing is noted.
//!
//! What notes a wait takes no lock and asks for no memory but, once for each thread, its ring, straight from Windows: it runs inside of anybody's locks.
//!
//! From EngineHook `dfd0ad8` (GPL-3.0-or-later), `crates/enginehook-telemetry/src/hitch` (`chain.rs`: the walk and its rules, `ring.rs`, `imports.rs`,
//! `run.rs`) and, after `stall/capture.rs`, the looks at a frame's threads once it is late. Those are taken with the loader's
//! [`Thread::stack`], as in [`super::looks`]. Ours are the card's part, the timers and that a thread that is gone hands its ring back.
use std::cell::Cell;
use std::cmp::Reverse;
use std::collections::{HashMap, VecDeque};
use std::ffi::{CStr, c_char, c_void};
use std::fmt::Write as _;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering::{Acquire, Relaxed, Release}, fence};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use larp_loader::Thread;
use windows_sys::Win32::Foundation::{ERROR_TIMEOUT, GetLastError, HANDLE, SetLastError, WAIT_FAILED, WAIT_TIMEOUT};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleHandleExW, GetModuleHandleW,
};
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualProtect};
use windows_sys::Win32::System::Threading::{
    CRITICAL_SECTION, GetCurrentThread, GetCurrentThreadId, SRWLOCK, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_TIME_CRITICAL,
    TryAcquireSRWLockExclusive, TryEnterCriticalSection,
};
use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;

use super::slow::{self, KINDS, On};
use super::frames;
use crate::title::get;

/// A wait shorter than this is not noted.
const LEAST: Duration = Duration::from_micros(20);
/// So many frames after a long one it is told of: by then its threads have noted what was still going on when it ended.
const AFTER: u64 = 3;
/// How far in front of a frame notes are read: how much a thread had run by then, and the timers it had set.
const BEFORE: Duration = Duration::from_millis(50);
/// Between two looks at a frame that is late already, how many there are of one frame, and at how many threads: those that worked most.
const LOOK: Duration = Duration::from_millis(4);
const LOOKS: usize = 25;
const LOOKED_AT: usize = 8;
/// The list of the threads is made anew after so long, and no more long frames than [`FRAMES`] are told of in that time.
const LISTED: Duration = Duration::from_secs(5);
const FRAMES: u32 = 6;

/// Somebody asked for it, and all is in its place.
static ON: AtomicBool = AtomicBool::new(false);
/// Ticks of the processor's clock in a second.
static RATE: AtomicU64 = AtomicU64::new(3_000_000_000);
/// [`LEAST`] in ticks.
static SHORT: AtomicU64 = AtomicU64::new(60_000);

#[inline]
fn tsc() -> u64 {
    // SAFETY: every x86-64 processor has it.
    unsafe { std::arch::x86_64::_rdtsc() }
}

fn ticks(time: Duration) -> u64 {
    (time.as_nanos() as u64 as f64 * RATE.load(Relaxed) as f64 / 1e9) as u64
}

// ---- What is noted ---------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Kind {
    /// Work of ours that has a name.
    Work,
    /// How much the thread had run by then.
    Mark,
    /// A wait for `object`, which another thread ended.
    Wait,
    /// One whose time ran out.
    RanOut,
    /// A wait for the lock at `object`, which thread `value` had taken before (0: nobody knows).
    Lock,
    Sleep,
    /// A wait until the card was so far.
    Card,
    /// The thread is about to end the waits for `object`.
    Wakes,
    /// It sets the timer `object`.
    Timer,
}

impl Kind {
    const ALL: [Kind; 9] = [Kind::Work, Kind::Mark, Kind::Wait, Kind::RanOut, Kind::Lock, Kind::Sleep, Kind::Card, Kind::Wakes, Kind::Timer];

    fn waits(self) -> bool {
        matches!(self, Kind::Wait | Kind::RanOut | Kind::Lock | Kind::Sleep | Kind::Card)
    }
}

/// One note of a thread's; times in ticks. `name`: by its number ([`named`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Event {
    kind: Kind,
    name: u8,
    object: u64,
    value: u64,
    start: u64,
    end: u64,
    /// The cycles the thread had run at `end` (0: not asked).
    cycles: u64,
}

/// The kinds of [`On`] first, then the functions.
fn named(name: u8) -> &'static str {
    let name = usize::from(name);
    slow::NAMES.get(name).or_else(|| CALLS.get(name.wrapping_sub(KINDS))).copied().unwrap_or("?")
}

/// Notes a thread keeps, 64 bytes each.
const NOTES: usize = 8192;

/// A thread's notes. It alone writes them. Who reads copies them meanwhile and leaves out those whose number has changed.
/// (All noughts is an empty one, as Windows gives memory.)
#[repr(C)]
struct Ring {
    /// How many there have been.
    next: AtomicU64,
    /// Whose it is (0: nobody's).
    owner: AtomicU32,
    /// Kind, name and thread; object, value, start, end, cycles; nothing; its number + 1 (0 while it is written).
    notes: [[AtomicU64; 8]; NOTES],
}

/// Rings stay once they are made. There are not so many threads; one too many notes nothing.
static RINGS: [AtomicPtr<Ring>; 512] = [const { AtomicPtr::new(null_mut()) }; 512];

fn rings() -> impl Iterator<Item = &'static Ring> {
    // SAFETY: what stands there is a ring that stays.
    RINGS.iter().map_while(|ring| unsafe { ring.load(Acquire).as_ref() })
}

impl Ring {
    fn new() -> Option<&'static Ring> {
        // SAFETY: memory of our own that is all noughts, which a ring may be, and stays.
        unsafe { VirtualAlloc(null(), size_of::<Ring>(), MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE).cast::<Ring>().as_ref() }
    }

    fn take(&self, thread: u32) -> bool {
        self.owner.load(Relaxed) == 0 && self.owner.compare_exchange(0, thread, Acquire, Relaxed).is_ok()
    }

    /// One nobody has, or a new one.
    fn claim(thread: u32) -> Option<&'static Ring> {
        if let Some(ring) = rings().find(|ring| ring.take(thread)) {
            return Some(ring);
        }
        let free = || RINGS.iter().filter(|place| place.load(Relaxed).is_null());
        free().next()?;
        let ring = Ring::new()?;
        ring.take(thread);
        let new = std::ptr::from_ref(ring).cast_mut();
        free().any(|place| place.compare_exchange(null_mut(), new, Release, Relaxed).is_ok()).then_some(ring)
    }

    fn put(&self, thread: u32, e: &Event) {
        let n = self.next.load(Relaxed);
        let note = &self.notes[n as usize % NOTES];
        note[7].store(0, Relaxed);
        fence(Release);
        let what = e.kind as u64 | u64::from(e.name) << 8 | u64::from(thread) << 32;
        for (to, word) in note.iter().zip([what, e.object, e.value, e.start, e.end, e.cycles]) {
            to.store(word, Relaxed);
        }
        note[7].store(n + 1, Release);
        self.next.store(n + 1, Release);
    }

    /// Those that ended at `since` or later, the oldest first, each with its thread; and until when there were others that are written over by now
    /// (0: none that were asked for).
    fn read(&self, since: u64) -> (Vec<(u32, Event)>, u64) {
        let (mut all, mut lost) = (Vec::new(), 0);
        for n in (0..self.next.load(Acquire)).rev() {
            let note = &self.notes[n as usize % NOTES];
            let before = note[7].load(Acquire);
            let [what, object, value, start, end, cycles] = std::array::from_fn(|i| note[i].load(Relaxed));
            fence(Acquire);
            if before != n + 1 || note[7].load(Relaxed) != before {
                lost = all.last().map_or(u64::MAX, |(_, e): &(u32, Event)| e.end);
                break;
            }
            if end < since {
                break;
            }
            if let Some(&kind) = Kind::ALL.get((what & 0xFF) as usize) {
                all.push(((what >> 32) as u32, Event { kind, name: (what >> 8) as u8, object, value, start, end, cycles }));
            }
        }
        all.reverse();
        (all, lost)
    }
}

/// What a thread has to do with this. (Nothing that has to be cleaned up: for that Windows would be asked for memory, and a thread's end notes waits too.)
struct Mine {
    ring: Cell<Option<&'static Ring>>,
    thread: Cell<u32>,
    /// It notes nothing: it is at it already, there was no ring for it, or it is the one that reads.
    quiet: Cell<bool>,
}

thread_local! {
    static MINE: Mine = const { Mine { ring: Cell::new(None), thread: Cell::new(0), quiet: Cell::new(false) } };
}

#[inline]
fn note(e: &Event) {
    if !ON.load(Relaxed) {
        return;
    }
    let _ = MINE.try_with(|mine| {
        if mine.quiet.replace(true) {
            return;
        }
        if mine.ring.get().is_none() {
            // SAFETY: a question about this thread.
            mine.thread.set(unsafe { GetCurrentThreadId() });
            mine.ring.set(Ring::claim(mine.thread.get()));
        }
        if let Some(ring) = mine.ring.get() {
            ring.put(mine.thread.get(), e);
            mine.quiet.set(false);
        }
    });
}

/// Notes something that took a while, and how much the thread has run by now.
#[cold]
#[inline(never)]
fn note_long(mut e: Event) {
    // SAFETY: this thread's last error, which whoever called Windows may still ask for, and the cycles it has run.
    unsafe {
        let error = GetLastError();
        if QueryThreadCycleTime(GetCurrentThread(), &mut e.cycles) == 0 {
            e.cycles = 0;
        }
        note(&e);
        SetLastError(error);
    }
}

/// How much the thread has run by now, and when that is.
fn mark() -> u64 {
    let now = tsc();
    note_long(Event { kind: Kind::Mark, name: 0, object: 0, value: 0, start: now, end: now, cycles: 0 });
    now
}

/// This thread was at something of ours for so long, until now.
pub(super) fn did(on: On, time: Duration) {
    if ON.load(Relaxed) {
        let (end, kind) = (tsc(), if matches!(on, On::Card) { Kind::Card } else { Kind::Work });
        note_long(Event { kind, name: on as u8, object: 0, value: 0, start: end.saturating_sub(ticks(time)), end, cycles: 0 });
    }
}

// ---- In the place of Windows' functions ------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
#[repr(u8)]
enum Call {
    WaitOne,
    WaitOneEx,
    WaitMany,
    WaitAddress,
    Sleep,
    SetEvent,
    Semaphore,
    Release,
    WakeOne,
    WakeAll,
    SetTimer,
    SetTimerEx,
    Section,
    Lock,
    Mutex,
}

const CALLS: [&str; 15] = [
    "WaitForSingleObject",
    "WaitForSingleObjectEx",
    "WaitForMultipleObjects",
    "WaitOnAddress",
    "Sleep",
    "SetEvent",
    "ReleaseSemaphore",
    "ReleaseMutex",
    "WakeByAddressSingle",
    "WakeByAddressAll",
    "SetWaitableTimer",
    "SetWaitableTimerEx",
    "EnterCriticalSection",
    "AcquireSRWLockExclusive",
    "_Mtx_lock",
];
/// The locks among them. Those of our library are its allocator's: they stay Windows' own.
const LOCKS: std::ops::Range<usize> = Call::Section as usize..CALLS.len();

/// Windows' own, which ours call.
static WINDOWS: [AtomicUsize; CALLS.len()] = [const { AtomicUsize::new(0) }; CALLS.len()];

macro_rules! windows {
    // (Inside `unsafe`: ours stand nowhere before the address is there, and it is that of the function of this name.)
    ($call:ident: $type:ty) => {
        std::mem::transmute::<usize, $type>(WINDOWS[Call::$call as usize].load(Relaxed))
    };
}

fn ours() -> [usize; CALLS.len()] {
    [
        wait_one as *const () as usize,
        wait_one_ex as *const () as usize,
        wait_many as *const () as usize,
        wait_address as *const () as usize,
        sleep as *const () as usize,
        set_event as *const () as usize,
        release_semaphore as *const () as usize,
        release_mutex as *const () as usize,
        wake_one as *const () as usize,
        wake_all as *const () as usize,
        set_timer as *const () as usize,
        set_timer_ex as *const () as usize,
        enter_section as *const () as usize,
        acquire_lock as *const () as usize,
        lock_mutex as *const () as usize,
    ]
}

/// A call that began at `start` is over. `what` says what it waited for (nothing: it failed), if it was long enough to be noted.
#[inline]
fn waited(call: Call, start: u64, what: impl FnOnce() -> Option<(Kind, u64)>) {
    let end = tsc();
    if end.saturating_sub(start) >= SHORT.load(Relaxed)
        && let Some((kind, object)) = what()
    {
        note_wait(call, kind, object, start, end);
    }
}

fn note_wait(call: Call, kind: Kind, object: u64, start: u64, end: u64) {
    note_long(Event { kind, name: KINDS as u8 + call as u8, object, value: 0, start, end, cycles: 0 });
}

fn answered(answer: u32, object: HANDLE) -> Option<(Kind, u64)> {
    (answer != WAIT_FAILED).then_some((if answer == WAIT_TIMEOUT { Kind::RanOut } else { Kind::Wait }, object as u64))
}

/// Before the call: who waits may be on before it comes back.
#[inline]
fn wakes(kind: Kind, object: usize) {
    let now = tsc();
    note(&Event { kind, name: 0, object: object as u64, value: 0, start: now, end: now, cycles: 0 });
}

unsafe extern "system" fn wait_one(object: HANDLE, ms: u32) -> u32 {
    let start = tsc();
    // SAFETY: as the caller asked.
    let answer = unsafe { windows!(WaitOne: unsafe extern "system" fn(HANDLE, u32) -> u32)(object, ms) };
    waited(Call::WaitOne, start, || answered(answer, object));
    answer
}

unsafe extern "system" fn wait_one_ex(object: HANDLE, ms: u32, alertable: i32) -> u32 {
    let start = tsc();
    // SAFETY: as the caller asked.
    let answer = unsafe { windows!(WaitOneEx: unsafe extern "system" fn(HANDLE, u32, i32) -> u32)(object, ms, alertable) };
    waited(Call::WaitOneEx, start, || answered(answer, object));
    answer
}

/// So many of the objects a thread waits for together are noted.
const TOGETHER: usize = 8;

unsafe extern "system" fn wait_many(count: u32, objects: *const HANDLE, all: i32, ms: u32) -> u32 {
    let start = tsc();
    // SAFETY: as the caller asked.
    let answer = unsafe { windows!(WaitMany: unsafe extern "system" fn(u32, *const HANDLE, i32, u32) -> u32)(count, objects, all, ms) };
    let end = tsc();
    if end.saturating_sub(start) >= SHORT.load(Relaxed) && answer != WAIT_FAILED && count != 0 {
        // SAFETY: so many are there, and Windows has just read them.
        let objects = unsafe { std::slice::from_raw_parts(objects, count as usize) };
        // (The one that ended it; one that was given up counts from 0x80. Where all were wanted each has a note, and the last to come counts.)
        let kind = if answer == WAIT_TIMEOUT { Kind::RanOut } else { Kind::Wait };
        let (skip, most) = if answer == WAIT_TIMEOUT { (0, 1) } else if all != 0 { (0, TOGETHER) } else { ((answer & 0x7F) as usize, 1) };
        objects.iter().skip(skip).take(most).for_each(|&object| note_wait(Call::WaitMany, kind, object as u64, start, end));
    }
    answer
}

unsafe extern "system" fn wait_address(address: *const c_void, was: *const c_void, bytes: usize, ms: u32) -> i32 {
    let start = tsc();
    // SAFETY: as the caller asked.
    let changed = unsafe { windows!(WaitAddress: unsafe extern "system" fn(*const c_void, *const c_void, usize, u32) -> i32)(address, was, bytes, ms) };
    waited(Call::WaitAddress, start, || {
        // SAFETY: this thread's last error.
        let late = changed == 0 && unsafe { GetLastError() } == ERROR_TIMEOUT;
        Some((if late { Kind::RanOut } else { Kind::Wait }, address as u64))
    });
    changed
}

unsafe extern "system" fn sleep(ms: u32) {
    let start = tsc();
    // SAFETY: as the caller asked.
    unsafe { windows!(Sleep: unsafe extern "system" fn(u32))(ms) };
    waited(Call::Sleep, start, || Some((Kind::Sleep, 0)));
}

unsafe extern "system" fn set_event(event: HANDLE) -> i32 {
    wakes(Kind::Wakes, event as usize);
    // SAFETY: as the caller asked.
    unsafe { windows!(SetEvent: unsafe extern "system" fn(HANDLE) -> i32)(event) }
}

unsafe extern "system" fn release_semaphore(semaphore: HANDLE, count: i32, before: *mut i32) -> i32 {
    wakes(Kind::Wakes, semaphore as usize);
    // SAFETY: as the caller asked.
    unsafe { windows!(Semaphore: unsafe extern "system" fn(HANDLE, i32, *mut i32) -> i32)(semaphore, count, before) }
}

unsafe extern "system" fn release_mutex(mutex: HANDLE) -> i32 {
    wakes(Kind::Wakes, mutex as usize);
    // SAFETY: as the caller asked.
    unsafe { windows!(Release: unsafe extern "system" fn(HANDLE) -> i32)(mutex) }
}

unsafe extern "system" fn wake_one(address: *const c_void) {
    wakes(Kind::Wakes, address as usize);
    // SAFETY: as the caller asked.
    unsafe { windows!(WakeOne: unsafe extern "system" fn(*const c_void))(address) }
}

unsafe extern "system" fn wake_all(address: *const c_void) {
    wakes(Kind::Wakes, address as usize);
    // SAFETY: as the caller asked.
    unsafe { windows!(WakeAll: unsafe extern "system" fn(*const c_void))(address) }
}

unsafe extern "system" fn set_timer(timer: HANDLE, due: *const i64, period: i32, then: *const c_void, with: *const c_void, resume: i32) -> i32 {
    type Set = unsafe extern "system" fn(HANDLE, *const i64, i32, *const c_void, *const c_void, i32) -> i32;
    wakes(Kind::Timer, timer as usize);
    // SAFETY: as the caller asked.
    unsafe { windows!(SetTimer: Set)(timer, due, period, then, with, resume) }
}

unsafe extern "system" fn set_timer_ex(
    timer: HANDLE, due: *const i64, period: i32, then: *const c_void, with: *const c_void, context: *const c_void, late: u32,
) -> i32 {
    type Set = unsafe extern "system" fn(HANDLE, *const i64, i32, *const c_void, *const c_void, *const c_void, u32) -> i32;
    wakes(Kind::Timer, timer as usize);
    // SAFETY: as the caller asked.
    unsafe { windows!(SetTimerEx: Set)(timer, due, period, then, with, context, late) }
}

unsafe extern "system" fn enter_section(section: *mut CRITICAL_SECTION) {
    let mut start = 0;
    // SAFETY: the caller's section. (One that is free is taken by the question.)
    unsafe {
        if TryEnterCriticalSection(section) == 0 {
            start = tsc();
            windows!(Section: unsafe extern "system" fn(*mut CRITICAL_SECTION))(section);
        }
    }
    locked(Call::Section, section as usize, start);
}

unsafe extern "system" fn acquire_lock(lock: *mut SRWLOCK) {
    let mut start = 0;
    // SAFETY: the caller's lock. (As above.)
    unsafe {
        if !TryAcquireSRWLockExclusive(lock) {
            start = tsc();
            windows!(Lock: unsafe extern "system" fn(*mut SRWLOCK))(lock);
        }
    }
    locked(Call::Lock, lock as usize, start);
}

unsafe extern "system" fn lock_mutex(mutex: *mut c_void) -> i32 {
    let start = tsc();
    // SAFETY: as the caller asked.
    let answer = unsafe { windows!(Mutex: unsafe extern "system" fn(*mut c_void) -> i32)(mutex) };
    locked(Call::Mutex, mutex as usize, start);
    answer
}

/// Who took a lock last: in the low half some of its address, in the high one the thread. Each has eight words, so that no two share a line of the cache.
/// Where two locks have one place the newer counts.
static HOLDERS: OnceLock<Box<[AtomicU64]>> = OnceLock::new();
const HOLDER_BITS: u32 = 12;

/// This thread has the lock, and waited for it since `start` (0: it was free).
fn locked(call: Call, lock: usize, start: u64) {
    let Some(holders) = HOLDERS.get().filter(|_| ON.load(Relaxed)) else { return };
    let key = (lock >> 3) as u32;
    let Some(place) = holders.get((key.wrapping_mul(0x9E37_79B1) >> (32 - HOLDER_BITS)) as usize * 8) else { return };
    let end = if start == 0 { 0 } else { tsc() };
    if end.saturating_sub(start) >= SHORT.load(Relaxed) {
        // (It still says who had it before.)
        let before = place.load(Relaxed);
        let value = if before as u32 == key { before >> 32 } else { 0 };
        note_long(Event { kind: Kind::Lock, name: KINDS as u8 + call as u8, object: lock as u64, value, start, end, cycles: 0 });
    }
    // SAFETY: a question about this thread.
    place.store(u64::from(key) | u64::from(unsafe { GetCurrentThreadId() }) << 32, Relaxed);
}

/// Whether Windows itself (or its C++ runtime) answers at `address`.
fn of_windows(address: usize) -> bool {
    const HOW: u32 = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    let mut module = null_mut();
    // SAFETY: looks up whose address it is, and the libraries by their names; none is held on to.
    unsafe {
        let theirs = [windows_sys::w!("kernelbase.dll"), windows_sys::w!("kernel32.dll"), windows_sys::w!("ntdll.dll"), windows_sys::w!("msvcp140.dll")];
        GetModuleHandleExW(HOW, address as *const u16, &mut module) != 0 && !module.is_null() && theirs.iter().any(|&name| GetModuleHandleW(name) == module)
    }
}

/// Puts ours in the place of Windows' functions in the table of what a program or library asks for: how many. What somebody else answers (ours in
/// `system/naps.rs`, the census, a mod) stays, and is seen where it calls Windows from our library.
///
/// # Safety
/// `image` is where one is mapped and bound that stays. (Its code may run: a place changes in one go.)
unsafe fn follow(image: usize, wanted: impl Fn(usize) -> bool) -> usize {
    // SAFETY: Windows has read the same tables to bind it.
    unsafe {
        let headers = get::<u32>(image + 0x3C) as usize;
        let table = get::<u32>(image + headers + 24 + 112 + 8) as usize;
        let (ours, mut placed) = (ours(), 0);
        if table == 0 {
            return 0;
        }
        for row in (image + table..).step_by(20) {
            let [names, _, _, library, places] = get::<[u32; 5]>(row);
            if library == 0 || places == 0 {
                break;
            }
            if names == 0 {
                continue;
            }
            for i in (0..).step_by(8) {
                let name = get::<u64>(image + names as usize + i);
                if name == 0 {
                    break;
                }
                // (By number: none of these.)
                if name >> 63 != 0 {
                    continue;
                }
                let name = CStr::from_ptr((image + name as usize + 2) as *const c_char).to_bytes();
                if let Some(which) = CALLS.iter().position(|call| call.as_bytes() == name).filter(|&which| wanted(which)) {
                    placed += usize::from(replace(image + places as usize + i, which, ours[which]));
                }
            }
        }
        placed
    }
}

/// # Safety
/// `place` holds the address of the function `which` in a table of imports.
unsafe fn replace(place: usize, which: usize, ours: usize) -> bool {
    // SAFETY: by contract; only we write to it, and in one go.
    let to = unsafe { &*(place as *const AtomicUsize) };
    let theirs = to.load(Relaxed);
    if !of_windows(theirs) {
        return false;
    }
    let _ = WINDOWS[which].compare_exchange(0, theirs, Release, Relaxed);
    let mut before = 0;
    // SAFETY: the page of the place, which is as it was afterwards.
    unsafe {
        if VirtualProtect(place as *const c_void, 8, PAGE_READWRITE, &mut before) == 0 {
            return false;
        }
        let done = to.compare_exchange(theirs, ours, Release, Relaxed).is_ok();
        VirtualProtect(place as *const c_void, 8, before, &mut before);
        done
    }
}

// ---- From the notes to where a frame's time went ---------------------------------------------------------------------------------------------

/// The notes of a thread, by their end.
#[derive(Clone, Debug, Default)]
struct Past {
    thread: u32,
    events: Vec<Event>,
    /// What there was before is written over (0: nothing is).
    lost: u64,
}

/// Of all threads, from `since` on.
fn gather(since: u64) -> Vec<Past> {
    let (mut all, mut places) = (Vec::<Past>::new(), HashMap::new());
    for ring in rings() {
        let (events, lost) = ring.read(since);
        for (thread, e) in events {
            let at = *places.entry(thread).or_insert_with(|| {
                all.push(Past { thread, events: Vec::new(), lost });
                all.len() - 1
            });
            all[at].events.push(e);
        }
    }
    all.iter_mut().for_each(|past| past.events.sort_by_key(|e| e.end));
    all
}

/// Where the time of a piece went. (What has a name has it by its number.)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Cause {
    /// Work of ours that has a name, and such in which the thread did not run: what it stood at in there nobody knows.
    Work(u8),
    Stood(u8),
    /// The thread ran, and nobody has a name for with what: the engine's code, or a wait that turns on the spot.
    Ran,
    Card,
    /// It waited for the card while lists still went there. What it waited for may have been the card or whoever handed them over.
    Fed,
    Slept,
    /// Its wait was over, and it did not run yet.
    Woken,
    /// Nobody was seen to end the wait.
    NotEnded(u8),
    RanOut(u8),
    /// It did not run, and no wait of it is known; and the same where nobody knows whether it ran.
    Still,
    Unasked,
    /// Its notes of then are written over; and there are none.
    Lost,
    Unseen,
    /// Threads that led to each other and never further back.
    Circle,
}

impl Cause {
    /// Whether it accounts for the time.
    fn known(self) -> bool {
        matches!(self, Cause::Work(_) | Cause::Stood(_) | Cause::Ran | Cause::Card | Cause::Slept | Cause::Woken)
    }

    fn words(self) -> String {
        match self {
            Cause::Work(name) => named(name).to_owned(),
            Cause::Stood(name) => format!("{}, but stood still in it", named(name)),
            Cause::Ran => "at work".to_owned(),
            Cause::Card => "waited for the card".to_owned(),
            Cause::Fed => "waited for the card while lists still went there".to_owned(),
            Cause::Slept => "slept".to_owned(),
            Cause::Woken => "was woken and did not run yet".to_owned(),
            Cause::NotEnded(name) => format!("in {}, and nobody was seen to end it", named(name)),
            Cause::RanOut(name) => format!("in {} until its time ran out", named(name)),
            Cause::Still => "did not run, and no wait is known".to_owned(),
            Cause::Unasked => "no wait is known, nor whether it ran".to_owned(),
            Cause::Lost => "its notes are written over".to_owned(),
            Cause::Unseen => "has no notes".to_owned(),
            Cause::Circle => "waited for others that waited for it".to_owned(),
        }
    }
}

/// A piece of a frame's time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Piece {
    begin: u64,
    end: u64,
    thread: u32,
    cause: Cause,
}

/// So often the walk goes from thread to thread without getting further back before it gives up.
const TURNS: u32 = 32;
/// What is missing of a thread's cycles and still counts as run: they are read a little after the moment they stand for.
const SLACK: u64 = 16;

struct Walk<'a> {
    threads: &'a [Past],
    /// The thread that follows the card ([`LANDS`]; 0: nobody knows it).
    lands: u32,
    /// Who ended waits for an object, and when, by that.
    wakes: HashMap<u64, Vec<(u64, u32)>>,
    /// When lists had been handed to the card.
    lists: Vec<u64>,
    begin: u64,
    pieces: Vec<Piece>,
}

/// The thread that sees how far the card is and wakes who waits for that. It is woken by Direct3D, which nobody sees: what of its waits no thread of the
/// process ended the card did.
const LANDS: &str = "pc-landed";

/// Where the time between `begin` and `end` went, for the thread that was through with a frame at `end`: the pieces, the first one first.
fn walk(threads: &[Past], lands: u32, begin: u64, end: u64, thread: u32) -> Vec<Piece> {
    let (mut wakes, mut lists) = (HashMap::<u64, Vec<(u64, u32)>>::new(), Vec::new());
    for past in threads {
        for e in &past.events {
            match e.kind {
                Kind::Wakes => wakes.entry(e.object).or_default().push((e.end, past.thread)),
                Kind::Work if e.name == On::Lists as u8 => lists.push(e.end),
                _ => {}
            }
        }
    }
    wakes.values_mut().for_each(|all| all.sort_unstable());
    let mut walk = Walk { threads, lands, wakes, lists, begin, pieces: Vec::new() };
    let (mut at, mut of, mut turns) = (end, thread, 0);
    while at > begin {
        let before = at;
        (at, of) = walk.step(at, of);
        turns = if at < before { 0 } else { turns + 1 };
        if turns > TURNS {
            walk.push(begin, at, of, Cause::Circle);
            break;
        }
    }
    walk.pieces.reverse();
    walk.pieces
}

impl<'a> Walk<'a> {
    /// Another piece in front of the last, cut where the frame begins.
    fn push(&mut self, from: u64, to: u64, thread: u32, cause: Cause) {
        let from = from.max(self.begin);
        if to <= from {
            return;
        }
        match self.pieces.last_mut() {
            Some(last) if last.begin == to && last.thread == thread && last.cause == cause => last.begin = from,
            _ => self.pieces.push(Piece { begin: from, end: to, thread, cause }),
        }
    }

    fn past(&self, thread: u32) -> Option<&'a Past> {
        self.threads.iter().find(|past| past.thread == thread)
    }

    /// Accounts for the time of `thread` in front of `at`: how far, and which thread it goes on with there.
    fn step(&mut self, at: u64, thread: u32) -> (u64, u32) {
        let begin = self.begin;
        let Some(own) = self.past(thread) else {
            self.push(begin, at, thread, Cause::Unseen);
            return (begin, thread);
        };
        // The wait that was over last, or was still going on.
        let waits = own.events.iter().filter(|e| e.kind.waits() && e.start < at);
        let last = waits.max_by_key(|e| (e.end.min(at), Reverse(e.start)));
        let ran_from = last.map_or(begin, |wait| wait.end.min(at)).max(begin);
        let Some(wait) = last.filter(|_| ran_from == at) else {
            self.ran(own, ran_from, at);
            return (ran_from, thread);
        };
        let from = wait.start.max(begin);
        let cause = match wait.kind {
            Kind::Sleep => Cause::Slept,
            Kind::Card => Cause::Card,
            Kind::RanOut => Cause::RanOut(wait.name),
            _ => {
                if let Some((moment, by)) = self.ended(own, wait, at) {
                    let moment = self.at_work_until(by, moment.min(at));
                    self.push(moment, at, thread, Cause::Woken);
                    return (moment.max(begin), by);
                }
                let timer = own.events.iter().any(|e| e.kind == Kind::Timer && e.object == wait.object && e.end <= wait.end);
                if timer { Cause::Slept } else { Cause::NotEnded(wait.name) }
            }
        };
        if cause == Cause::Card || (thread == self.lands && !cause.known()) {
            let fed = self.lists.iter().copied().filter(|&l| l > from && l < at).max().unwrap_or(from);
            self.push(fed, at, thread, Cause::Card);
            self.push(from, fed, thread, Cause::Fed);
        } else {
            self.push(from, at, thread, cause);
        }
        (from, thread)
    }

    /// When a wait was ended, and by which thread.
    fn ended(&self, own: &Past, wait: &Event, at: u64) -> Option<(u64, u32)> {
        if wait.kind == Kind::Lock {
            return (wait.value != 0 && wait.value != u64::from(own.thread)).then(|| (wait.end.min(at), wait.value as u32));
        }
        // (A wait for several has a note for each.)
        let objects = own.events.iter().filter(|e| e.kind == Kind::Wait && e.start == wait.start && e.end == wait.end);
        let last = |object: &Event| {
            let all = self.wakes.get(&object.object)?;
            let until = all.partition_point(|wake| wake.0 <= wait.end);
            all[..until].iter().rev().take_while(|wake| wake.0 >= wait.start).find(|wake| wake.1 != own.thread).copied()
        };
        objects.filter_map(last).max()
    }

    /// `moment`, or where the wait began that `thread` was in by then: it had let go of the lock before that.
    fn at_work_until(&self, thread: u32, moment: u64) -> u64 {
        let waits = self.past(thread).into_iter().flat_map(|past| &past.events).filter(|e| e.kind.waits());
        waits.filter(|e| e.start < moment && e.end > moment).map(|e| e.start).min().unwrap_or(moment)
    }

    /// From `from` to `to` the thread was in no wait that is noted.
    fn ran(&mut self, own: &Past, from: u64, to: u64) {
        let work: Vec<&Event> = own.events.iter().filter(|e| e.kind == Kind::Work && e.start < to && e.end > from).collect();
        let lost = own.lost.clamp(from, to);
        let mut cuts: Vec<u64> = work.iter().flat_map(|w| [w.start, w.end]).chain([lost]).filter(|&cut| cut > from && cut < to).chain([from, to]).collect();
        cuts.sort_unstable();
        cuts.dedup();
        for pair in cuts.windows(2).rev() {
            let (a, b) = (pair[0], pair[1]);
            let inside = work.iter().filter(|w| w.start <= a && w.end >= b).max_by_key(|w| (w.start, Reverse(w.end)));
            // (Where in a piece it did not run nobody knows: it is put first.)
            let (still, was, not) = match inside {
                Some(work) => (missing(own, a, b).unwrap_or(0), Cause::Work(work.name), Cause::Stood(work.name)),
                None if b <= lost => (b - a, Cause::Ran, Cause::Lost),
                None => missing(own, a, b).map_or((b - a, Cause::Ran, Cause::Unasked), |still| (still, Cause::Ran, Cause::Still)),
            };
            self.push(a + still, b, own.thread, was);
            self.push(a, a + still, own.thread, not);
        }
    }
}

/// How long between `a` and `b`, where no note begins or ends, the thread did not run, by its cycles at the notes around it. (None: nobody asked.)
fn missing(own: &Past, a: u64, b: u64) -> Option<u64> {
    let asked = || own.events.iter().filter(|e| e.cycles != 0);
    let first = asked().rfind(|e| e.end <= a)?;
    let last = asked().find(|e| e.end >= b)?;
    let ran = last.cycles.checked_sub(first.cycles)?;
    // What it did not run may as well be in the other notes between the two; the work around this very piece accounts for nothing.
    let others = own.events.iter().filter(|e| e.kind.waits() || (e.kind == Kind::Work && !(e.start <= a && e.end >= b)));
    let others = others.filter(|e| e.start < last.end && e.end > first.end).map(|e| (e.start.max(first.end), e.end.min(last.end))).collect();
    let time = last.end - first.end;
    let still = time.saturating_sub(ran).saturating_sub(together(others));
    Some(if still <= time / SLACK { 0 } else { still.min(b - a) })
}

/// How long at least one of these lasted.
fn together(mut all: Vec<(u64, u64)>) -> u64 {
    all.sort_unstable();
    let (mut sum, mut until) = (0, 0);
    for (from, to) in all {
        sum += to.max(until) - from.max(until);
        until = until.max(to);
    }
    sum
}

// ---- Telling of it ---------------------------------------------------------------------------------------------------------------------------

/// A frame the window has shown.
#[derive(Clone, Copy, Debug)]
struct Frame {
    number: u64,
    begin: u64,
    end: u64,
    /// Who showed it.
    thread: u32,
    usual: Duration,
    long: bool,
}

/// The last of them.
static SHOWN: Mutex<VecDeque<Frame>> = Mutex::new(VecDeque::new());
const KEPT: usize = 64;

/// The window shows frame `number`, and usually one takes `usual`. `long`: a player felt it.
pub(super) fn shown(number: u64, usual: Duration, long: bool) {
    static ASKED: OnceLock<bool> = OnceLock::new();
    if *ASKED.get_or_init(start) && ON.load(Relaxed) {
        one(number, usual, long && frames::world_drawn());
    }
}

#[cold]
fn one(number: u64, usual: Duration, long: bool) {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let end = mark();
    let begin = LAST.swap(end, Relaxed);
    // SAFETY: a question about this thread.
    let thread = unsafe { GetCurrentThreadId() };
    if begin != 0 {
        let mut shown = SHOWN.lock().unwrap_or_else(PoisonError::into_inner);
        if shown.len() == KEPT {
            shown.pop_front();
        }
        shown.push_back(Frame { number, begin, end, thread, usual, long });
    }
}

/// Where a thread was when it was looked at.
struct Look {
    at: u64,
    thread: u32,
    stack: Vec<u64>,
}

/// Starts it, if it is asked for.
fn start() -> bool {
    if !std::env::var("LARP_PC_HITCH_CHAIN").is_ok_and(|v| v.trim() == "1") {
        return false;
    }
    let started = std::thread::Builder::new().name("pc-hitches".into()).spawn(|| {
        // SAFETY: the handle of the process's program, no reference is taken; both stay mapped as long as the process is there.
        let places = unsafe { begins([GetModuleHandleW(null()) as usize, larp_loader::own_module()]) };
        tracing::info!("long frames are gone through wait by wait: {} places of the game and {} of ours lead to Windows' waits through here", places[0], places[1]);
        Reader::default().work();
    });
    if let Err(why) = &started {
        tracing::warn!("long frames are not gone through wait by wait: no thread for it: {why}");
    }
    started.is_ok()
}

/// From here on the waits are noted, but for this thread's: in how many places of the game's program and of our library.
///
/// # Safety
/// As [`follow`].
unsafe fn begins([game, library]: [usize; 2]) -> [usize; 2] {
    MINE.with(|mine| mine.quiet.set(true));
    let (at, began) = (Instant::now(), tsc());
    std::thread::sleep(Duration::from_millis(50));
    let rate = tsc().saturating_sub(began) as f64 / at.elapsed().as_secs_f64();
    if rate >= 1e8 {
        RATE.store(rate as u64, Relaxed);
    }
    SHORT.store(ticks(LEAST), Relaxed);
    HOLDERS.get_or_init(|| (0..8 << HOLDER_BITS).map(|_| AtomicU64::new(0)).collect());
    // SAFETY: by contract.
    let places = unsafe {
        let game = if game == library { 0 } else { follow(game, |_| true) };
        [game, follow(library, |which| !LOCKS.contains(&which))]
    };
    ON.store(true, Release);
    places
}

fn priority(of: i32) {
    // SAFETY: this thread's own.
    unsafe { SetThreadPriority(GetCurrentThread(), of) };
}

/// So many threads are remembered by their names.
const NAMES: usize = 4096;

#[derive(Default)]
struct Reader {
    threads: Vec<Thread>,
    names: HashMap<u32, String>,
    looks: VecDeque<Look>,
    /// The last long frame that was told of, and how many more may be before the list is made anew.
    told: u64,
    left: u32,
}

impl Reader {
    fn work(mut self) {
        // (It has to look just when nobody gets to run.)
        priority(THREAD_PRIORITY_TIME_CRITICAL);
        let mut listed = None::<Instant>;
        loop {
            let usual = frames::usual();
            if !frames::world_drawn() || usual.is_zero() {
                std::thread::sleep(Duration::from_millis(300));
                continue;
            }
            if listed.is_none_or(|at| at.elapsed() >= LISTED) {
                (listed, self.left) = (Some(Instant::now()), FRAMES);
                self.list();
            }
            let shown = frames::so_far();
            if frames::next(shown, slow::late(usual)).is_none() {
                self.look_on(shown);
            }
            self.tell(frames::so_far()).iter().for_each(|line| tracing::info!("{line}"));
        }
    }

    fn list(&mut self) {
        // (Asked first: one that begins after the list is made is not in it.)
        let owners: Vec<_> = rings().map(|ring| (ring, ring.owner.load(Relaxed))).filter(|&(_, owner)| owner != 0).collect();
        self.threads = Thread::others();
        for (ring, owner) in owners {
            if !self.threads.iter().any(|t| t.id() == owner) {
                let _ = ring.owner.compare_exchange(owner, 0, Release, Relaxed);
            }
        }
        // (One that is gone may still be told of.)
        if self.names.len() > NAMES {
            self.names.clear();
        }
        self.names.extend(self.threads.iter().map(|t| (t.id(), t.name())));
    }

    /// The frame behind `shown` is late: where those are that work most, until it is over.
    fn look_on(&mut self, shown: u64) {
        let mut ran: Vec<u64> = self.threads.iter().map(Thread::cycles).collect();
        for _ in 0..LOOKS {
            if frames::next(shown, LOOK).is_some() {
                break;
            }
            self.look(&mut ran);
        }
        // (Where the game stands still for longer nobody is stopped any more.)
        while frames::next(shown, Duration::from_secs(1)).is_none() {}
    }

    /// One look. `ran`: how much each thread had by the last one.
    fn look(&mut self, ran: &mut [u64]) {
        let mut worked = Vec::with_capacity(ran.len());
        for (i, (thread, before)) in self.threads.iter().zip(ran).enumerate() {
            let now = thread.cycles();
            worked.push((now.saturating_sub(std::mem::replace(before, now)), i));
        }
        worked.sort_unstable_by_key(|&(cycles, _)| Reverse(cycles));
        // (One that has run for less than a tenth of the time is not what the frame waits for.)
        for (_, i) in worked.into_iter().take(LOOKED_AT).take_while(|&(cycles, _)| cycles >= ticks(LOOK / 10)) {
            let (at, mut stack) = (tsc(), Vec::new());
            self.threads[i].stack(&mut stack);
            if self.looks.len() == LOOKS * LOOKED_AT * 4 {
                self.looks.pop_front();
            }
            self.looks.push_back(Look { at, thread: self.threads[i].id(), stack });
        }
    }

    /// What there is to say of the long frames that are over for long enough when the window has shown `now`.
    fn tell(&mut self, now: u64) -> Vec<String> {
        let due: Vec<(Frame, Option<Frame>)> = {
            let shown = SHOWN.lock().unwrap_or_else(PoisonError::into_inner);
            let due = shown.iter().filter(|f| f.long && f.number > self.told && f.number + AFTER <= now);
            due.map(|f| (*f, shown.iter().find(|u| u.number > f.number && !u.long).copied())).collect()
        };
        let Some(last) = due.last() else { return Vec::new() };
        self.told = last.0.number;
        self.list();
        let lands = self.names.iter().find(|(_, name)| *name == LANDS).map_or(0, |(&thread, _)| thread);
        priority(THREAD_PRIORITY_BELOW_NORMAL);
        let mut lines = Vec::new();
        for (frame, usual) in due {
            if self.left == 0 {
                break;
            }
            self.left -= 1;
            let threads = gather(frame.begin.saturating_sub(ticks(BEFORE)));
            let pieces = walk(&threads, lands, frame.begin, frame.end, frame.thread);
            lines.push(self.line("the long frame", &frame, &pieces));
            lines.push(format!("the long frame {} from its beginning: {}", frame.number, in_order(&frame, &pieces)));
            if let Some(usual) = usual {
                lines.push(self.line("a usual frame beside it,", &usual, &walk(&threads, lands, usual.begin, usual.end, usual.thread)));
            }
        }
        priority(THREAD_PRIORITY_TIME_CRITICAL);
        lines
    }

    /// What the frame's time went to, what took longest first.
    fn line(&self, what: &str, frame: &Frame, pieces: &[Piece]) -> String {
        let mut sums = HashMap::<(u32, Cause), u64>::new();
        for p in pieces {
            *sums.entry((p.thread, p.cause)).or_default() += p.end - p.begin;
        }
        let mut sums: Vec<_> = sums.into_iter().collect();
        sums.sort_unstable_by_key(|&((thread, _), time)| (Reverse(time), thread));
        let mut line = format!("{what} {}, wait by wait: {:.1} ms, usual {:.1};", frame.number, ms(frame.end - frame.begin), frame.usual.as_secs_f64() * 1e3);
        for known in [true, false] {
            let all = || sums.iter().filter(|((_, cause), _)| cause.known() == known);
            if !known {
                let _ = write!(line, " unexplained {:.1} ms", ms(all().map(|s| s.1).sum()));
            }
            let told = all().take(MOST).take_while(|s| ms(s.1) >= LITTLE).count();
            for (i, &((thread, cause), time)) in all().take(told).enumerate() {
                let _ = write!(line, "{} {:.1} ms {} {}", if i == 0 && !known { ":" } else { "" }, ms(time), self.name(thread), cause.words());
                if let Some(seen) = self.seen(pieces, thread, cause) {
                    let _ = write!(line, " ({seen})");
                }
                line.push(',');
            }
            let rest: u64 = all().skip(told).map(|s| s.1).sum();
            if known && ms(rest) >= LITTLE / 2.0 {
                let _ = write!(line, " {:.1} ms in smaller parts,", ms(rest));
            }
        }
        line.truncate(line.trim_end_matches(',').len());
        line
    }

    fn name(&self, thread: u32) -> String {
        match self.names.get(&thread) {
            Some(name) if !name.is_empty() => format!("{thread} \"{name}\""),
            _ => thread.to_string(),
        }
    }

    /// Where the looks in those pieces found the thread most often: the function it was in, and who called.
    fn seen(&self, pieces: &[Piece], thread: u32, cause: Cause) -> Option<String> {
        let inside = |look: &&Look| look.thread == thread && pieces.iter().any(|p| p.thread == thread && p.cause == cause && p.begin <= look.at && look.at < p.end);
        let mut found = HashMap::<u64, (u32, &Look)>::new();
        let mut looks = 0;
        for look in self.looks.iter().filter(inside) {
            let Some(&at) = look.stack.first() else { continue };
            looks += 1;
            found.entry(Thread::function(at)).or_insert((0, look)).0 += 1;
        }
        let (n, look) = found.into_values().max_by_key(|(n, look)| (*n, look.at))?;
        let stack: Vec<_> = look.stack.iter().take(CALLERS).map(|&at| larp_loader::locate(at as usize)).collect();
        Some(format!("{n} of {looks} looks: {}", stack.join(" < ")))
    }
}

/// So many parts are told of, those of at least so many milliseconds; and so much of a stack.
const MOST: usize = 10;
const LITTLE: f64 = 0.1;
const CALLERS: usize = 6;
/// Pieces shorter than this are left out where they are told of in their order, and so many are told of.
const SHORTEST: f64 = 0.2;
const PIECES: usize = 60;

/// The pieces one after the other: when each began, how long it lasted, whose it is and what it was.
fn in_order(frame: &Frame, pieces: &[Piece]) -> String {
    let long: Vec<_> = pieces.iter().filter(|p| ms(p.end - p.begin) >= SHORTEST).take(PIECES).collect();
    let told: u64 = long.iter().map(|p| p.end - p.begin).sum();
    let mut line = String::new();
    for p in &long {
        let _ = write!(line, "at {:.1} for {:.1} ms {} {}; ", ms(p.begin - frame.begin), ms(p.end - p.begin), p.thread, p.cause.words());
    }
    let _ = write!(line, "the others {:.1} ms", ms((frame.end - frame.begin).saturating_sub(told)));
    line
}

fn ms(ticks: u64) -> f64 {
    ticks as f64 * 1e3 / RATE.load(Relaxed) as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::MutexGuard;

    const SHOWS: u32 = 1;
    const UPDATES: u32 = 2;
    const JOB: u32 = 3;
    const LANDED: u32 = 4;
    const BEGIN: u64 = 100_000;
    const END: u64 = 140_000;
    const COMPILED: u8 = On::Compiled as u8;
    const ONE: u8 = KINDS as u8 + Call::WaitOne as u8;

    /// What is written down in them is everybody's.
    fn alone() -> MutexGuard<'static, ()> {
        static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
        ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn event(kind: Kind, name: u8, object: u64, start: u64, end: u64) -> Event {
        Event { kind, name, object, value: 0, start, end, cycles: 0 }
    }

    fn wakes(object: u64, at: u64) -> Event {
        event(Kind::Wakes, 0, object, at, at)
    }

    /// A thread that ran whenever it was in no wait.
    fn past(thread: u32, mut events: Vec<Event>) -> Past {
        events.extend([90_000, 150_000].map(|at| event(Kind::Mark, 0, 0, at, at)));
        events.sort_by_key(|e| e.end);
        for i in 0..events.len() {
            let to = events[i].end;
            let asleep = together(events.iter().filter(|e| e.kind.waits() && e.end <= to).map(|e| (e.start, e.end)).collect());
            if events[i].kind != Kind::Wakes {
                events[i].cycles = to - asleep;
            }
        }
        Past { thread, events, lost: 0 }
    }

    /// The pieces have no gap and are the whole frame.
    fn whole(pieces: &[Piece], begin: u64, end: u64) {
        assert_eq!((pieces.first().map(|p| p.begin), pieces.last().map(|p| p.end)), (Some(begin), Some(end)));
        assert!(pieces.windows(2).all(|p| p[0].end == p[1].begin), "{pieces:?}");
        assert!(pieces.iter().all(|p| p.begin < p.end), "{pieces:?}");
    }

    fn walked(threads: &[Past]) -> Vec<(u32, Cause, u64)> {
        let pieces = walk(threads, LANDED, BEGIN, END, SHOWS);
        whole(&pieces, BEGIN, END);
        pieces.iter().map(|p| (p.thread, p.cause, p.end - p.begin)).collect()
    }

    fn unknown(pieces: &[(u32, Cause, u64)]) -> u64 {
        pieces.iter().filter(|p| !p.1.known()).map(|p| p.2).sum()
    }

    #[test]
    fn a_wait_leads_to_the_thread_that_ended_it() {
        // The one that shows waited for the update, and that for a job that compiled.
        let threads = [
            past(SHOWS, vec![event(Kind::Wait, ONE, 7, 101_000, 135_000)]),
            past(UPDATES, vec![event(Kind::Wait, ONE, 8, 102_000, 130_000), wakes(7, 134_990)]),
            past(JOB, vec![event(Kind::Work, COMPILED, 0, 105_000, 129_000), wakes(8, 129_900)]),
        ];
        let pieces = walked(&threads);
        let whose = [
            (JOB, Cause::Ran, 5_000),
            (JOB, Cause::Work(COMPILED), 24_000),
            (JOB, Cause::Ran, 900),
            (UPDATES, Cause::Woken, 100),
            (UPDATES, Cause::Ran, 4_990),
            (SHOWS, Cause::Woken, 10),
            (SHOWS, Cause::Ran, 5_000),
        ];
        assert_eq!((&pieces[..], unknown(&pieces)), (&whose[..], 0));
    }

    #[test]
    fn what_nobody_accounts_for_is_said_to_be_that() {
        let mut threads = [past(SHOWS, vec![event(Kind::Wait, ONE, 7, 110_000, 128_000)]), past(UPDATES, vec![])];
        let expected = [(SHOWS, Cause::Ran, 10_000), (SHOWS, Cause::NotEnded(ONE), 18_000), (SHOWS, Cause::Ran, 12_000)];
        assert_eq!((&walked(&threads)[..], unknown(&walked(&threads))), (&expected[..], 18_000));
        // Its own call ends no wait of a thread's, nor does one that came before the wait or behind it.
        threads[0].events.push(wakes(7, 127_000));
        threads[1].events.extend([wakes(7, 109_000), wakes(7, 128_001), wakes(9, 120_000)]);
        assert_eq!(walked(&threads), expected);
        threads[1].events.push(wakes(7, 127_990));
        assert_eq!(unknown(&walked(&threads)), 0);
        // A wait whose time ran out says so, and a thread nobody knows as well.
        let ran_out = [past(SHOWS, vec![event(Kind::RanOut, ONE, 7, 110_000, 115_000)])];
        assert_eq!(walked(&ran_out)[1], (SHOWS, Cause::RanOut(ONE), 5_000));
        assert_eq!(walked(&[]), [(SHOWS, Cause::Unseen, 40_000)]);
        assert_eq!(walked(&[Past { thread: SHOWS, ..Past::default() }]), [(SHOWS, Cause::Unasked, 40_000)]);
        let lost = Past { lost: 125_000, ..past(SHOWS, vec![]) };
        assert_eq!(walked(&[lost]), [(SHOWS, Cause::Lost, 25_000), (SHOWS, Cause::Ran, 15_000)]);
    }

    #[test]
    fn a_thread_that_did_not_run_is_told_from_one_at_work() {
        let mut shows = past(SHOWS, vec![]);
        shows.events[1].cycles -= 12_000;
        assert_eq!(walked(&[shows]), [(SHOWS, Cause::Still, 12_000), (SHOWS, Cause::Ran, 28_000)]);
        // A little that is missing is how late the cycles were read.
        let mut shows = past(SHOWS, vec![]);
        shows.events[1].cycles -= 3_000;
        assert_eq!(walked(&[shows]), [(SHOWS, Cause::Ran, 40_000)]);
        // Inside of a name of ours.
        let mut shows = past(SHOWS, vec![event(Kind::Work, COMPILED, 0, 105_000, 125_000)]);
        shows.events.iter_mut().filter(|e| e.end >= 125_000).for_each(|e| e.cycles -= 15_000);
        let expected =
            [(SHOWS, Cause::Ran, 5_000), (SHOWS, Cause::Stood(COMPILED), 15_000), (SHOWS, Cause::Work(COMPILED), 5_000), (SHOWS, Cause::Ran, 15_000)];
        assert_eq!(walked(&[shows]), expected);
    }

    #[test]
    fn a_lock_leads_to_who_had_it() {
        let lock = |by: u32, start, end| Event { value: u64::from(by), ..event(Kind::Lock, ONE, 7, start, end) };
        // (It let go of the lock and went to sleep before the other ran again.)
        let threads = [past(SHOWS, vec![lock(JOB, 120_000, 130_000)]), past(JOB, vec![event(Kind::Sleep, ONE, 0, 129_500, 145_000)])];
        assert_eq!(walked(&threads), [(JOB, Cause::Ran, 29_500), (SHOWS, Cause::Woken, 500), (SHOWS, Cause::Ran, 10_000)]);
        assert_eq!(walked(&[past(SHOWS, vec![lock(0, 120_000, 130_000)])])[1], (SHOWS, Cause::NotEnded(ONE), 10_000));
        // The last of several that were waited for together.
        let both = [8, 9].map(|object| event(Kind::Wait, ONE, object, 134_000, 138_000));
        let threads = [past(SHOWS, both.to_vec()), past(UPDATES, vec![wakes(8, 135_000)]), past(JOB, vec![wakes(9, 137_000)])];
        assert_eq!(walked(&threads), [(JOB, Cause::Ran, 37_000), (SHOWS, Cause::Woken, 1_000), (SHOWS, Cause::Ran, 2_000)]);
        let round = [past(SHOWS, vec![lock(JOB, BEGIN, END)]), past(JOB, vec![lock(SHOWS, BEGIN, END)])];
        assert!(matches!(walked(&round)[..], [(_, Cause::Circle, 40_000)]));
    }

    #[test]
    fn a_wait_for_a_timer_is_sleep_and_one_for_the_card_the_card_s() {
        let timer = event(Kind::Timer, 0, 5, 109_990, 109_990);
        let threads = [past(SHOWS, vec![timer, event(Kind::Wait, ONE, 5, 110_000, 112_000), event(Kind::Sleep, ONE, 0, 120_000, 121_000)])];
        let pieces = walked(&threads);
        assert_eq!((pieces[1], pieces[3], unknown(&pieces)), ((SHOWS, Cause::Slept, 2_000), (SHOWS, Cause::Slept, 1_000), 0));
        // The wait for the word that says how far the card is lies in the one for the card.
        let card = [event(Kind::Card, On::Card as u8, 0, 104_000, 130_000), event(Kind::Wait, ONE, 6, 104_010, 129_990)];
        let expected = [(SHOWS, Cause::Ran, 4_000), (SHOWS, Cause::Card, 26_000), (SHOWS, Cause::Ran, 10_000)];
        assert_eq!(walked(&[past(SHOWS, card.to_vec())]), expected);
        // As long as lists go there it may be waited for those.
        let lists = event(Kind::Work, On::Lists as u8, 0, 109_000, 110_000);
        let pieces = walked(&[past(SHOWS, card.to_vec()), past(JOB, vec![lists])]);
        assert_eq!((pieces[1], pieces[2], unknown(&pieces)), ((SHOWS, Cause::Fed, 6_000), (SHOWS, Cause::Card, 20_000), 6_000));
        // An event of the engine's that the thread which follows the card sets: that one was woken by the card, unless one of the process' did it.
        let mut threads = vec![
            past(SHOWS, vec![event(Kind::Wait, ONE, 7, 101_000, 135_000)]),
            past(LANDED, vec![event(Kind::RanOut, ONE, 8, 90_500, 108_000), event(Kind::Wait, ONE, 8, 108_000, 134_000), wakes(7, 134_900)]),
        ];
        let expected = [(LANDED, Cause::Card, 34_000), (LANDED, Cause::Ran, 900), (SHOWS, Cause::Woken, 100), (SHOWS, Cause::Ran, 5_000)];
        assert_eq!(walked(&threads), expected);
        threads.push(past(JOB, vec![wakes(8, 133_000)]));
        assert_eq!(walked(&threads)[..2], [(JOB, Cause::Ran, 33_000), (LANDED, Cause::Woken, 1_000)]);
        assert!(include_str!("start.rs").contains(&format!("thread({LANDS:?}.into()")));
    }

    /// Whatever the notes say, the walk ends and its pieces are the frame.
    #[test]
    fn clocks_that_disagree_still_add_up_to_the_frame() {
        let mut seed = 7u64;
        let mut next = |below: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % below
        };
        for _ in 0..2_000 {
            let threads = [SHOWS, UPDATES, JOB].map(|thread| {
                // (Each thread's clock is off by up to two frames.)
                let off = next(80_000);
                let mut events: Vec<Event> = (0..12)
                    .map(|_| {
                        let (kind, start) = (Kind::ALL[next(9) as usize], 60_000 + off + next(40_000));
                        let end = if matches!(kind, Kind::Wakes | Kind::Timer | Kind::Mark) { start } else { start + next(30_000) };
                        Event { value: next(4), cycles: next(3) * next(50_000), ..event(kind, next(17) as u8, next(3), start, end) }
                    })
                    .collect();
                events.sort_by_key(|e| e.end);
                Past { thread, events, lost: next(2) * next(140_000) }
            });
            walked(&threads);
        }
    }

    #[test]
    fn a_ring_gives_back_what_was_noted_and_says_what_is_gone() {
        let ring = Ring::new().expect("memory");
        assert!(ring.take(77) && !ring.take(78));
        let at = |end: u64| Event { value: 4, cycles: 5, ..event(Kind::Lock, 20, 3, end - 1, end) };
        (1..=10).for_each(|n| ring.put(77, &at(n * 10)));
        let (events, lost) = ring.read(50);
        assert_eq!((events.len(), events[0], lost), (6, (77, at(50)), 0));
        (11..=NOTES as u64 + 5).for_each(|n| ring.put(78, &at(n * 10)));
        let (events, lost) = ring.read(0);
        assert_eq!((events.len(), events[0].1.end, lost), (NOTES, 60, 60), "the first five are written over");
        assert_eq!((events[4].0, events[5].0), (77, 78));
        assert!(Kind::ALL.iter().enumerate().all(|(i, kind)| *kind as usize == i));
        assert_eq!((named(COMPILED), named(ONE), named(KINDS as u8 + Call::Mutex as u8), named(255)), ("compiling programs", "WaitForSingleObject", "_Mtx_lock", "?"));
    }

    #[test]
    fn the_log_says_where_the_time_went() {
        let _alone = alone();
        let was = RATE.swap(1_000_000, Relaxed);
        let threads = [past(SHOWS, vec![event(Kind::Wait, ONE, 7, 101_000, 135_000)]), past(UPDATES, vec![event(Kind::Wait, ONE, 8, 104_000, 110_000), wakes(7, 134_940)])];
        let frame = Frame { number: 9, begin: BEGIN, end: END, thread: SHOWS, usual: Duration::from_millis(16), long: true };
        let pieces = walk(&threads, LANDED, BEGIN, END, SHOWS);
        let mut reader = Reader { names: HashMap::from([(UPDATES, "update".to_owned()), (SHOWS, String::new())]), ..Reader::default() };
        assert_eq!(
            reader.line("the long frame", &frame, &pieces),
            "the long frame 9, wait by wait: 40.0 ms, usual 16.0; 28.9 ms 2 \"update\" at work, 5.0 ms 1 at work, 0.1 ms in smaller parts, \
             unexplained 6.0 ms: 6.0 ms 2 \"update\" in WaitForSingleObject, and nobody was seen to end it"
        );
        assert_eq!(
            in_order(&frame, &pieces),
            "at 0.0 for 4.0 ms 2 at work; at 4.0 for 6.0 ms 2 in WaitForSingleObject, and nobody was seen to end it; at 10.0 for 24.9 ms 2 at work; \
             at 35.0 for 5.0 ms 1 at work; the others 0.1 ms"
        );
        // Only looks at that thread, while it was at that.
        let look = |at, thread, pc| Look { at, thread, stack: vec![pc, 0x20] };
        reader.looks.extend([look(112_000, UPDATES, 0x50), look(113_000, UPDATES, 0x50), look(114_000, UPDATES, 0x10), look(106_000, UPDATES, 0x30), look(112_000, SHOWS, 0x40)]);
        let line = reader.line("the long frame", &frame, &pieces);
        assert!(line.contains("\"update\" at work (2 of 3 looks: 0x50 < 0x20), 5.0 ms 1 at work,"), "{line}");
        RATE.store(was, Relaxed);
    }

    fn spin(time: Duration) {
        let began = Instant::now();
        while began.elapsed() < time {
            std::hint::spin_loop();
        }
    }

    /// Everything but the window: this program's own table of imports, real threads, Rust's own locks among what they wait with.
    #[test]
    fn real_waits_are_followed_from_thread_to_thread() {
        use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
        let _alone = alone();
        // SAFETY: an event of our own that stays.
        let event = unsafe { CreateEventW(null(), 0, 0, null()) } as usize;
        let (ready, is_so_far) = std::sync::mpsc::channel();
        let (there, all_are_there) = std::sync::mpsc::channel();
        let over = std::sync::Arc::new(AtomicBool::new(false));
        let reads = {
            let over = over.clone();
            std::thread::spawn(move || {
                // SAFETY: the program of the tests, which is bound and stays.
                unsafe { begins([larp_loader::own_module(); 2]) };
                assert!(WINDOWS.iter().filter(|theirs| theirs.load(Relaxed) != 0).count() >= 5);
                // SAFETY: once more: all are there already.
                assert_eq!(unsafe { begins([larp_loader::own_module(); 2]) }, [0, 0]);
                ready.send(()).unwrap();
                all_are_there.recv().unwrap();
                let mut reader = Reader { left: 1, ..Reader::default() };
                reader.list();
                let mut ran = vec![0; reader.threads.len()];
                reader.look(&mut ran);
                ready.send(()).unwrap();
                while !over.load(Acquire) {
                    reader.look(&mut ran);
                    std::thread::sleep(LOOK);
                }
                let far = gather(tsc() - ticks(Duration::from_millis(500)));
                let frame = SHOWN.lock().unwrap().iter().copied().find(|f| f.number == 7).expect("the frame");
                (walk(&far, 0, frame.begin, frame.end, frame.thread), frame.begin, frame.end, reader.tell(9), reader.tell(10), reader.tell(11), reader.looks.len())
            })
        };
        is_so_far.recv().unwrap();
        let (go, waits) = std::sync::mpsc::channel::<()>();
        let (number, its) = std::sync::mpsc::channel();
        let work = move || {
            mark();
            // SAFETY: a question about this thread.
            number.send(unsafe { GetCurrentThreadId() }).unwrap();
            waits.recv().unwrap();
            spin(Duration::from_millis(30));
            // SAFETY: the event above.
            assert_ne!(unsafe { SetEvent(event as HANDLE) }, 0);
            mark();
            number.send(0).unwrap();
            // (It is there until it was told of.)
            waits.recv().unwrap_err();
        };
        let worker = std::thread::Builder::new().name("works".into()).spawn(work).unwrap();
        let worker_is = its.recv().unwrap();
        // SAFETY: a question about this thread.
        let me = unsafe { GetCurrentThreadId() };
        let usual = Duration::from_millis(5);
        there.send(()).unwrap();
        is_so_far.recv().unwrap();
        one(6, usual, false);
        std::thread::sleep(Duration::from_millis(10));
        go.send(()).unwrap();
        // SAFETY: the event above.
        assert_eq!(unsafe { WaitForSingleObject(event as HANDLE, INFINITE) }, 0);
        did(On::Screen, Duration::from_micros(300));
        one(7, usual, true);
        one(8, usual, false);
        // (Its last note is written.)
        its.recv().unwrap();
        over.store(true, Release);
        let (pieces, begin, end, early, lines, again, looks) = reads.join().expect("it is told of");
        drop(go);
        worker.join().unwrap();
        ON.store(false, Relaxed);
        whole(&pieces, begin, end);
        let of = |thread, which: &dyn Fn(Cause) -> bool| ms(pieces.iter().filter(|p| p.thread == thread && which(p.cause)).map(|p| p.end - p.begin).sum());
        // (A busy PC may take the processor away from either, for most of the time as well.)
        assert!(of(worker_is, &|c| matches!(c, Cause::Ran | Cause::Still)) >= 29.0, "{pieces:?}");
        assert!(of(me, &|c| c == Cause::Slept) >= 9.0, "{pieces:?}");
        assert!(of(me, &|c| c == Cause::Work(On::Screen as u8)) > 0.0, "{pieces:?}");
        assert!(!pieces.iter().any(|p| matches!(p.cause, Cause::NotEnded(_) | Cause::RanOut(_) | Cause::Unseen | Cause::Lost | Cause::Circle)), "{pieces:?}");
        // It is told of once, when the frames behind it are over.
        assert!(early.is_empty() && again.is_empty() && looks > 0);
        assert!(lines[0].starts_with("the long frame 7, wait by wait: ") && lines[0].contains(&format!(" ms {worker_is} \"works\" ")), "{lines:?}");
        assert!(lines[1].starts_with("the long frame 7 from its beginning: at ") && lines[1].contains(&format!(" ms {me} slept; ")), "{lines:?}");
        assert!(lines[2].starts_with("a usual frame beside it, 8, wait by wait: "), "{lines:?}");
        lines.iter().for_each(|line| println!("{line}"));
        // Nothing is noted once it is off, and all goes on through ours.
        let before = MINE.with(|mine| mine.ring.get()).map(|ring| ring.next.load(Relaxed));
        std::thread::sleep(Duration::from_millis(1));
        did(On::Card, Duration::from_millis(9));
        assert_eq!(MINE.with(|mine| mine.ring.get()).map(|ring| ring.next.load(Relaxed)), before);
    }

    #[test]
    fn a_ring_goes_on_to_the_next_thread_when_its_own_is_gone() {
        let _alone = alone();
        let (stop, waits) = std::sync::mpsc::channel::<()>();
        let (number, its) = std::sync::mpsc::channel();
        let one = std::thread::spawn(move || {
            // SAFETY: a question about this thread.
            number.send(unsafe { GetCurrentThreadId() }).unwrap();
            waits.recv().unwrap_err();
        });
        let there = its.recv().unwrap();
        let [gone, stays] = [u32::MAX - 1, there].map(|thread| Ring::claim(thread).expect("a ring"));
        assert!(!std::ptr::eq(gone, stays));
        let mut reader = Reader::default();
        reader.list();
        assert_eq!((gone.owner.load(Relaxed), stays.owner.load(Relaxed)), (0, there));
        drop(stop);
        one.join().unwrap();
        reader.list();
        assert_ne!(stays.owner.load(Relaxed), there);
    }

    #[test]
    fn a_lock_says_who_had_it_before() {
        let _alone = alone();
        std::thread::spawn(|| {
            // SAFETY: as above.
            unsafe { begins([larp_loader::own_module(); 2]) };
        })
        .join()
        .expect("it is on");
        let lock = 0x7F00_1230usize;
        std::thread::spawn(move || locked(Call::Section, lock, 0)).join().unwrap();
        let first = HOLDERS.get().and_then(|all| all.iter().map(|h| h.load(Relaxed)).find(|h| *h as u32 == (lock >> 3) as u32)).expect("it is written down") >> 32;
        let since = tsc();
        locked(Call::Section, lock, since - ticks(Duration::from_millis(2)));
        ON.store(false, Relaxed);
        // SAFETY: a question about this thread.
        let me = unsafe { GetCurrentThreadId() };
        let mine: Vec<Event> = gather(since).into_iter().filter(|past| past.thread == me).flat_map(|past| past.events).filter(|e| e.kind == Kind::Lock).collect();
        assert_eq!(mine.iter().map(|e| (e.object, e.value, named(e.name))).collect::<Vec<_>>(), [(lock as u64, first, "EnterCriticalSection")]);
    }

    /// The program made of the game's asks for every function whose waits its threads are followed by. (None of it runs.)
    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_program_s_own_table_is_found() {
        use crate::system::program;
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
        let original = std::fs::read(std::env::var_os("TEQUILA_TEST_PROGRAM").expect("TEQUILA_TEST_PROGRAM")).unwrap();
        let made = program::make(&original, [0; 32], "a test", &program::windows_has).unwrap().bytes;
        let info = larp_pe::ImageInfo::parse(&made).unwrap();
        // SAFETY: memory of our own, as large as the program says it is.
        let image = unsafe { VirtualAlloc(null(), info.size_of_image as usize, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) } as usize;
        assert_ne!(image, 0);
        // SAFETY: into that memory.
        let copy = |rva: u32, bytes: &[u8]| unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), (image + rva as usize) as *mut u8, bytes.len()) };
        copy(0, &made[..0x1000]);
        for s in &info.sections {
            let bytes = &made[s.file_offset as usize..][..s.file_size.min(s.virtual_size) as usize];
            copy(s.rva, bytes);
        }
        let mut asked = Vec::new();
        for module in &info.imports {
            for entry in &module.entries {
                let name = entry.symbol.to_string();
                if CALLS.contains(&name.as_str()) {
                    let (library, function): (Vec<u16>, _) = (module.dll.encode_utf16().chain([0]).collect(), std::ffi::CString::new(name.clone()).unwrap());
                    // SAFETY: a library of Windows' and a function of it, by names that end.
                    let at = unsafe { GetProcAddress(LoadLibraryW(library.as_ptr()), function.as_ptr().cast()) }.unwrap() as *const () as usize;
                    copy(entry.iat_slot_rva, &at.to_le_bytes());
                    asked.push((name, entry.iat_slot_rva, at));
                }
            }
        }
        // SAFETY: the program as laid out here, which stays.
        let placed = unsafe { follow(image, |_| true) };
        println!("{placed} of {asked:?}");
        assert_eq!((placed, asked.len()), (10, 10));
        for (name, slot, at) in asked {
            let which = CALLS.iter().position(|call| *call == name).unwrap();
            // SAFETY: a place filled above.
            let now = unsafe { get::<usize>(image + slot as usize) };
            assert!(now == ours()[which] && now != at, "{name}");
        }
    }

    /// `cargo test --release -p tequila-pc --lib hitch_chain -- --ignored --nocapture what_it_costs`
    #[test]
    #[ignore = "a measurement"]
    fn what_it_costs() {
        use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent};
        let _alone = alone();
        // SAFETY: an event of our own.
        let event = unsafe { CreateEventW(null(), 1, 1, null()) };
        const N: u32 = 200_000;
        let each = |what: &dyn Fn()| {
            let mut runs: Vec<f64> = (0..15)
                .map(|_| {
                    let began = Instant::now();
                    (0..N).for_each(|_| what());
                    began.elapsed().as_secs_f64() * 1e9 / f64::from(N)
                })
                .collect();
            runs.sort_by(f64::total_cmp);
            runs[runs.len() / 2]
        };
        // SAFETY: the event above.
        let set = || assert_ne!(unsafe { SetEvent(event) }, 0);
        let spent = || slow::spent(On::Buffers, Duration::from_micros(2));
        let long = || slow::spent(On::Card, Duration::from_micros(2));
        let show = || shown(1, Duration::ZERO, false);
        let off = [each(&set), each(&spent), each(&long), each(&show)];
        std::thread::spawn(|| {
            // SAFETY: as above.
            unsafe { begins([larp_loader::own_module(); 2]) };
        })
        .join()
        .expect("it is on");
        let on = [each(&set), each(&spent), each(&long)];
        let noted = each(&|| assert_ne!(mark(), 0));
        ON.store(false, Relaxed);
        println!("off: SetEvent {:.1} ns, a sum of ours {:.1}, one of the card's {:.1}, a frame {:.1}", off[0], off[1], off[2], off[3]);
        println!("on: SetEvent {:.1} ns, a sum of ours {:.1}, one of the card's {:.1}, a wait that is noted {noted:.1} more", on[0], on[1], on[2]);
    }
}
