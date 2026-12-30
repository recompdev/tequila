//! Which of a frame's recording jobs the engine's threads take first.
//!
//! The render thread cuts a frame into some fifty jobs, a stretch of its draws and dispatches each, and puts them into a ring in the frame's order; the
//! recording threads take the oldest there is. On the console recording is cheap and no job stands out. On a PC one does: in the city (583 frames of a
//! drive on a Ryzen 7 7800X3D, 54 ms of recording a frame on eight threads) the lighting's took 9.6 ms. It stands so far back in the ring that it was
//! begun 3.9 ms after the first one, and in 572 of those frames it was the last one done, after 13.9 ms, while the other threads had nothing left.
//!
//! A thread that comes for a job gets the longest ready one of at least 1.5 ms (`LARP_PC_ORDER_LONG_US=3000` restores 3 ms).
//! All the others keep the frame's order, in which the card runs their lists.
//!
//! Some jobs cannot begin at once: all are queued together, and the thread stands in such a one until the engine knows what is seen of it. Taken too
//! early it is done no sooner, and its thread is missing for the others. The worker's own semaphore tells us when a job can begin. With
//! `LARP_PC_ORDER_TUNE=0` we use the previous estimate ([`ready_at`]), remaining-work test ([`choice`]) and half-thread limit instead.
//!
//! The engine hands the memory for commands out in the jobs' order: the first one that is not done can always go on, one far behind it waits until those
//! before it are done. Were every thread in a job it took ahead of its turn, the first one could wait in the ring for them, and they for it. At least
//! two of the title's five to eight workers therefore always take the oldest job ([`ahead_limit`]). On the title's own five threads, where every rank keeps
//! enough pages of its own to reach list end, a job also goes ahead only if it can borrow as much from the pool first: else it stands still in the middle of
//! a draw, and may hold what the first one needs ([`super::command_pages`]). On six to eight threads the later in-turn ranks already draw on that pool, so
//! page lending defaults off there (`LARP_PC_ORDER_PAGES=1` turns it on; `=0` turns it off on five threads as well).
//!
//! Whoever records a long job goes before the engine's other threads as long as it does ([`raise`]): the engine's workers stand above its recording
//! threads, and pushed the lighting's off its processor twelve times a frame.
//!
//! The title's own five, each with a second context of its own, keep the previous choice and 3 ms ([`usual`]): in the reports of v0.8.0 and v0.8.1 every
//! game that stood still for good had that pool, on PCs where v0.7.2 played for hours. (No report has the threads' stacks: why is not proven.) Three jobs ahead leave two of five threads for the
//! order, where every larger pool has three or more. `LARP_PC_ORDER_TUNE=1` has the new choice there too.
//!
//! LARP_PC_JOB_ORDER=0 disables promotion. When lending, a worker can still take the oldest drawing job if all compute contexts are busy.
//! With split recording and lent contexts, `LARP_PC_ORDER_V2=0` restores the full queue scans under the worker lock.
//! With LARP_PC_NATIVE_FEED=1 the last promotion credit can instead serve the ready submission prefix.
//! LARP_PC_PREFIX_ORDER=0 keeps the previous selection policy while still measuring the prefix.
//! Native Next shares the source lighting loan policy and separate split work estimates.
//! LARP_PC_NEXT_LOANS=0 and LARP_PC_NEXT_ROLES=0 independently restore the previous choices.
//!
//! Async context lending and ordered completion adapted from larp-nerr 7.1 (7c50a66), GPL-3.0-or-later.
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use super::beside::{self, Beside};
use super::command_pages::Pages;
use larp_game::hooks::{Hooks, PhaseRing};
use windows::Win32::System::Threading::{
    GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_TIME_CRITICAL,
};

/// The engine numbers its kinds of jobs; there are fewer than so many. And no more than so many wait at once.
const KINDS: usize = 256;
const MOST: usize = 128;

/// The least a job has to take to go ahead of its turn (microseconds): a shorter one cannot hold the frame up by much, wherever it stands.
const LONG: u32 = 1_500;

/// The same as v0.7.2 had it.
const LONG_BEFORE: u32 = 3_000;

fn long_us(value: Option<&str>, otherwise: u32) -> u32 {
    value.and_then(|v| v.trim().parse().ok()).filter(|&us| us > 0).unwrap_or(otherwise)
}

/// Whether the choice is the new one, and the least a job has to take, as the player asked or as is usual for the pool. `five`: the title's own five
/// threads with second contexts of their own.
fn usual(five: bool, tune: Option<&str>, long: Option<&str>) -> (bool, u32) {
    let tune = if five { tune.is_some_and(|v| !v.trim().is_empty()) && tune_enabled(tune) } else { tune_enabled(tune) };
    (tune, long_us(long, if five && !tune { LONG_BEFORE } else { LONG }))
}

/// What is known of a kind of job, in microseconds; moments are counted from when the frame's first job was queued.
#[derive(Default)]
struct Kind {
    /// How long it takes to record, on average (nought: none was recorded yet).
    takes: AtomicU32,
    /// When a thread took it last, and from when on it can begin.
    taken: AtomicU32,
    ready: AtomicU32,
    /// When it begins, on average: for the log.
    begins: AtomicU32,
}

/// A job a thread took out of the ring.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Took {
    kind: usize,
    /// One of the first two workers' worth of jobs in original submission order.
    prefix: bool,
    /// Others were before it.
    ahead: bool,
    /// One of those older jobs also needed a second context.
    passed: bool,
    /// A worker without a second context must still retire this number after recording.
    speaks_for: Option<u32>,
    /// Where the job is, if it went ahead with pages it was lent ([`Pages::lend`]).
    lent: Option<usize>,
    /// First observed ready for job 14, relative to the frame start (trace only).
    ready14: Option<u32>,
}

enum Comes {
    Job(Took),
    Rest,
    Later,
}

thread_local! {
    /// The job this thread is about to record.
    static TOOK: Cell<Option<Took>> = const { Cell::new(None) };
}

/// The frames since the last line in the log.
struct Tally {
    frames: u32,
    jobs: u64,
    prefix_us: u64,
    prefix_peak: u32,
    /// How many were done within each tenth of a millisecond.
    done: [u32; 600],
    /// Until the next frame's first job was queued, all together (microseconds).
    rest: u64,
    /// How often each kind was the last one done.
    last: [u32; KINDS],
}

impl Tally {
    /// So many of a hundred frames were done after so many milliseconds.
    fn within(&self, of_hundred: u32) -> f32 {
        let wanted = (self.frames * of_hundred).div_ceil(100);
        let mut seen = 0;
        let at = self.done.iter().position(|n| {
            seen += n;
            seen >= wanted
        });
        at.unwrap_or(self.done.len()) as f32 / 10.0
    }
}

/// Where frames are counted. Whoever counts one never waits: that is the engine's render thread, about to queue a frame. A line takes one of two sides whole
/// while frames go on at the other, so every frame is in exactly one line, with all that is said of it.
#[derive(Default)]
struct Tallies {
    /// Which side is counted at (the highest bit), and how many began to count there.
    began: AtomicU64,
    sides: [Side; 2],
    /// Lines come one after the other. No frame takes this.
    lines: Mutex<()>,
}

/// As [`Tally`].
struct Side {
    /// How many are done counting here.
    over: AtomicU64,
    frames: AtomicU32,
    jobs: AtomicU64,
    prefix_us: AtomicU64,
    prefix_peak: AtomicU32,
    done: [AtomicU32; 600],
    rest: AtomicU64,
    last: [AtomicU32; KINDS],
}

impl Default for Side {
    fn default() -> Side {
        Side {
            over: AtomicU64::new(0),
            frames: AtomicU32::new(0),
            jobs: AtomicU64::new(0),
            prefix_us: AtomicU64::new(0),
            prefix_peak: AtomicU32::new(0),
            done: [const { AtomicU32::new(0) }; 600],
            rest: AtomicU64::new(0),
            last: [const { AtomicU32::new(0) }; KINDS],
        }
    }
}

impl Tallies {
    /// The bit that says which side.
    const SIDE: u32 = 63;

    /// A frame of so many jobs was done after `done` microseconds, `rest` before the next one began, and a job of the kind `last` ended it.
    fn count(&self, jobs: u32, done: u32, rest: u64, last: usize, prefix: u32) {
        // (Acquire: what a line took from this side before is nought here.)
        let side = &self.sides[(self.began.fetch_add(1, Acquire) >> Self::SIDE) as usize];
        side.frames.fetch_add(1, Relaxed);
        side.jobs.fetch_add(u64::from(jobs), Relaxed);
        if prefix != 0 {
            side.prefix_us.fetch_add(u64::from(prefix), Relaxed);
            side.prefix_peak.fetch_max(prefix, Relaxed);
        }
        side.done[(done as usize / 100).min(side.done.len() - 1)].fetch_add(1, Relaxed);
        side.rest.fetch_add(rest, Relaxed);
        side.last[last % KINDS].fetch_add(1, Relaxed);
        side.over.fetch_add(1, Release);
    }

    /// All frames since the last time.
    fn take(&self) -> Tally {
        let _one = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        // (Only who has that lock changes the side.)
        let which = self.began.load(Relaxed) >> Self::SIDE;
        let began = self.began.swap((which ^ 1) << Self::SIDE, AcqRel) & !(1 << Self::SIDE);
        let side = &self.sides[which as usize];
        // Who began to count here is done in no time, unless it lost its processor.
        let mut looks = 0u32;
        while side.over.load(Acquire) != began {
            looks += 1;
            if looks < 64 {
                std::hint::spin_loop();
            } else {
                std::thread::sleep(std::time::Duration::from_micros(100));
            }
        }
        side.over.store(0, Relaxed);
        Tally {
            frames: side.frames.swap(0, Relaxed),
            jobs: side.jobs.swap(0, Relaxed),
            prefix_us: side.prefix_us.swap(0, Relaxed),
            prefix_peak: side.prefix_peak.swap(0, Relaxed),
            done: std::array::from_fn(|i| side.done[i].swap(0, Relaxed)),
            rest: side.rest.swap(0, Relaxed),
            last: std::array::from_fn(|i| side.last[i].swap(0, Relaxed)),
        }
    }
}

struct State {
    ring: &'static PhaseRing,
    names: &'static [(u32, &'static str)],
    /// The engine's function that locks the ring, and its count of recording threads.
    lock: usize,
    unlock: usize,
    /// The split scheduler's lock-and-pick hook, if it owns this call. Only call it once per pop.
    split_pick: Option<usize>,
    threads: usize,
    beside: Option<&'static Beside>,
    /// What a job that goes ahead gets its pages from (`None`: it goes without).
    pages: Option<Pages>,
    needs: [AtomicBool; beside::COUNT],
    observed14: [AtomicU32; beside::COUNT],
    passed: AtomicU32,
    /// Whether anything is changed.
    on: bool,
    tune: bool,
    order_v2: bool,
    long: u32,
    kinds: [Kind; KINDS],
    since: Instant,
    /// The frame under way: when its first job was queued (microseconds after `since`), how many there are, and which was done last, and when: that times
    /// 256, and its kind.
    began: AtomicU64,
    jobs: AtomicU32,
    last: AtomicU32,
    /// How many threads are in a job they took ahead of its turn.
    ahead: AtomicU32,
    loan_retries: AtomicU64,
    loan_retry_us: AtomicU64,
    loan_retry_peak_us: AtomicU64,
    repicks: AtomicU64,
    feed: bool,
    inherit_loans: bool,
    role_weights: bool,
    probe: bool,
    pressure: Pressure,
    prefix_order: bool,
    first_number: AtomicU32,
    prefix_done: AtomicU32,
    prefix_changes: AtomicU64,
    tally: Tallies,
}

/// Trace-only event counters. A loan shortage may take a sleep token or
/// bypass a ready compute task without a single retry of the lock loop.
#[derive(Default)]
struct Pressure {
    inherited: AtomicU64,
    saved: AtomicU64,
    sleeps: AtomicU64,
    bypasses: AtomicU64,
    ready_sleeps: AtomicU64,
    ready_bypasses: AtomicU64,
    hits14: AtomicU64,
    starts14: AtomicU64,
    delay14: AtomicU64,
    peak14: AtomicU64,
    wave_ns: AtomicU64,
    retire_ns: AtomicU64,
    producer: AtomicU64,
}

impl Pressure {
    fn line(&self) -> String {
        let take = |counter: &AtomicU64| counter.swap(0, Relaxed);
        format!(" light_wrappers={} light_saved={} pool_sleep={} pool_bypass={} pool_ready_sleep={} pool_ready_bypass={} pool_ready14={} \
            ready14_n={} ready14_us={} ready14_peak_us={} wave_wait_us={} retire_draw_us={} role_redirects={}",
            take(&self.inherited), take(&self.saved), take(&self.sleeps), take(&self.bypasses), take(&self.ready_sleeps),
            take(&self.ready_bypasses), take(&self.hits14), take(&self.starts14), take(&self.delay14), take(&self.peak14),
            take(&self.wave_ns) / 1000, take(&self.retire_ns) / 1000, take(&self.producer))
    }
}

static STATE: OnceLock<State> = OnceLock::new();
/// The engine's functions these stand in for.
static RECORD: AtomicUsize = AtomicUsize::new(0);
static MADE: AtomicUsize = AtomicUsize::new(0);

/// A job that waits.
#[derive(Clone, Copy, Debug, Default)]
struct Waits {
    takes: u32,
    ready: bool,
    needs: bool,
    number: u32,
}

fn tune_enabled(value: Option<&str>) -> bool {
    !value.is_some_and(|s| ["0", "off", "false", "no"].iter().any(|v| s.trim().eq_ignore_ascii_case(v)))
}

fn pages_lent(five: bool, value: Option<&str>) -> bool {
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        Some(v) => tune_enabled(Some(v)),
        None => five,
    }
}

/// Round up on odd pools with room for two FIFO workers. A worker taking the head needs no credit.
/// The queue lock serializes all grants. Completions can only give credits back, so even if every
/// promoted job blocks on command memory the oldest outstanding job can still run.
fn ahead_limit(threads: u32, tune: bool) -> u32 {
    match threads {
        5..=8 if tune => threads.div_ceil(2),
        0..=8 => threads / 2,
        _ => 0,
    }
}

/// The two minima required after split reordered the wave. Find them once
/// rather than repeatedly scanning while the engine's queue lock is held.
#[derive(Clone, Copy)]
struct Heads {
    oldest: usize,
    compute: Option<usize>,
}

fn split_heads(waits: &[Waits]) -> Heads {
    // Keep comparisons independent of earlier loads. Low bits break ties
    // in ring order. Even u32::MAX is a valid task number.
    let (mut oldest, mut compute) = (u64::MAX, u64::MAX);
    for (i, w) in waits.iter().enumerate() {
        let key = (u64::from(w.number) << 32) | i as u64;
        oldest = oldest.min(key);
        compute = compute.min(if w.needs { key } else { u64::MAX });
    }
    Heads { oldest: oldest as u32 as usize, compute: (compute != u64::MAX).then_some(compute as u32 as usize) }
}

/// Keep all except the last promotion credit for long jobs. The first
/// two workers' worth of tasks get one more FIFO worker only while the
/// absolute oldest task is ready. This can only *reduce* the number of
/// promoted jobs. Never skip a blocked compute head to claim this slot.
#[inline]
fn prefix_pick(
    wait: impl Fn(usize) -> Waits, chosen: usize, oldest: usize, first: u32, threads: u32, ahead: u32, free: bool,
    ordinary_ready: impl FnOnce(usize) -> bool,
) -> usize {
    if !(5..=8).contains(&threads) || ahead != ahead_limit(threads, true) - 1
        || wait(chosen).number.wrapping_sub(first) < 2 * threads
    {
        return chosen;
    }
    let w = wait(oldest);
    if w.number.wrapping_sub(first) < 2 * threads && (!w.needs || free) && ordinary_ready(oldest) {
        oldest
    } else {
        chosen
    }
}

/// Retail +0x43c42e6..42f4 loads task->phase->dep_sem and waits if its locked increment is positive.
/// Observe only. The engine still performs the increment and wait after unlocking the queue.
///
/// # Safety
/// A queued task on the locked ring. Its phase and optional aligned semaphore stay live until the worker takes it.
unsafe fn ready_now(task: usize) -> bool {
    // SAFETY: the same two pointers read by the worker, as above.
    unsafe {
        let phase = (task as *const usize).read();
        if phase == 0 {
            return false;
        }
        let dep = (phase as *const usize).read();
        dep == 0 || AtomicI32::from_ptr(dep as *mut i32).load(Acquire) < 0
    }
}

/// The sum of the queue includes blocked work and need not predict when a worker becomes free.
/// Use the credit limit and threshold alone. Read a semaphore only for a potential winner, oldest on ties.
fn longest_ready(jobs: impl Iterator<Item = (usize, u32)>, long: u32, mut ready: impl FnMut(usize) -> bool) -> usize {
    let mut best = (0, long - 1);
    for (i, (job, takes)) in jobs.enumerate() {
        if takes > best.1 && ready(job) {
            best = (i, takes);
        }
    }
    best.0
}

/// Which of the jobs that wait (the oldest first) one of `threads` threads is to record now: the oldest, unless there is one that can begin and takes at
/// least `long`, and at least half as long as the rest would keep the others busy. (How long a job takes has in it what its thread stood, so the rest
/// looks longer than it is, and what begins just in time ends the frame.) The longest of those, if there are several.
fn choice(waits: &[Waits], threads: u32, long: u32) -> usize {
    let all: u64 = waits.iter().map(|w| u64::from(w.takes)).sum();
    let others = 2 * u64::from(threads.max(2) - 1);
    let mut chosen = (0, long - 1);
    for (k, w) in waits.iter().enumerate() {
        if w.ready && w.takes > chosen.1 && u64::from(w.takes) * others >= all - u64::from(w.takes) {
            chosen = (k, w.takes);
        }
    }
    chosen.0
}

/// Keep one context available to the first compute job in submission order. A worker
/// choosing a later drawing job needs no context. The split scheduler can have
/// already reordered the wave, so there we use task numbers to find its FIFO head
/// and first compute job, while still allowing longest-ready promotion when the
/// head was not explicitly promoted by the split scheduler.
fn lent_choice(waits: &[Waits], threads: u32, contexts: u32, free: bool, passes: bool, promote: bool, split: Option<Heads>, tune: bool, long: u32) -> Option<usize> {
    let can = |w: &Waits| !w.needs || free;
    let oldest = if let Some(h) = split {
        if can(waits.get(h.oldest)?) {
            h.oldest
        } else {
            waits.iter().enumerate().filter(|(_, w)| !w.needs).min_by_key(|(_, w)| w.number).map(|(i, _)| i)?
        }
    } else {
        waits.iter().position(can)?
    };
    if !promote {
        return Some(oldest);
    }
    // With no loan, only drawing jobs qualify and the compute fallback is disabled.
    let first = if !free {
        None
    } else if let Some(h) = split {
        h.compute
    } else {
        waits.iter().position(|w| w.needs)
    };
    if let Some(h) = split {
        let head = waits.first()?;
        let split_promoted = h.oldest != 0;
        if split_promoted && can(head) && (!head.needs || passes || first == Some(0)) {
            return Some(0);
        }
    }
    let (mut all, mut compute) = (0u64, 0u64);
    if !tune {
        for w in waits {
            all += u64::from(w.takes);
            if w.needs {
                compute += u64::from(w.takes);
            }
        }
    }
    let critical = |us: u32, total: u64, workers: u32| u64::from(us) * 2 * u64::from(workers.max(2) - 1) >= total - u64::from(us);
    let mut best = (None, long - 1);
    for (i, w) in waits.iter().enumerate() {
        if w.takes > best.1 && w.ready && can(w) && (!w.needs || passes || first == Some(i))
            && (tune || critical(w.takes, all, threads) || w.needs && critical(w.takes, compute, contexts))
        {
            best = (Some(i), w.takes);
        }
    }
    let scarce = free && compute * u64::from(threads) > all * u64::from(contexts);
    best.0.or(first.filter(|_| scarce)).or(Some(oldest))
}

/// From when on a job can begin, after one that was thought to at `before` was taken at `taken` and began at `began`. If its thread stood in between it could
/// not sooner. One that began at once may have been ready for longer: a little earlier is tried the next time.
fn ready_at(before: u32, taken: u32, began: u32) -> u32 {
    const STOOD: u32 = 300;
    if began > taken.saturating_add(STOOD) {
        if before == 0 { began } else { before - before / 4 + began / 4 }
    } else {
        let at = before.min(began);
        at - at.div_ceil(64)
    }
}

/// The average `before` (nought: there is none) with another reading: an eighth of it, and one far longer than usual counts as four times that.
fn average(before: u32, now: u32) -> u32 {
    if before == 0 {
        return now;
    }
    let now = now.min(before.saturating_mul(4).max(1_000));
    (before - before / 8).saturating_add(now / 8)
}

/// Puts one of the pointers a ring of `len` at `slots` holds behind `read`, the one last taken, in front of the others there, which keep their order.
///
/// # Safety
/// `slots` points to `len` pointers that nobody else touches now, and `read` and `chosen` are below `len`.
unsafe fn put_first(slots: *mut usize, len: usize, read: usize, chosen: usize) {
    // SAFETY (all of it): below `len`, by contract.
    let at = |k: usize| unsafe { slots.add((read + 1 + k) % len) };
    unsafe {
        let job = at(chosen).read();
        for k in (0..chosen).rev() {
            at(k + 1).write(at(k).read());
        }
        at(0).write(job);
    }
}

/// Keep the driver runnable on smaller pools.
fn priority(processors: usize) -> THREAD_PRIORITY {
    if processors > 12 { THREAD_PRIORITY_TIME_CRITICAL } else { THREAD_PRIORITY_HIGHEST }
}

fn raise(tune: bool) -> Option<i32> {
    static RANK: OnceLock<THREAD_PRIORITY> = OnceLock::new();
    static TUNED: OnceLock<THREAD_PRIORITY> = OnceLock::new();
    // A small frame pool can be one half of a larger machine. Respect its title priority cap, too.
    let rank = if tune {
        *TUNED.get_or_init(|| THREAD_PRIORITY(super::placement::at_most(priority(super::placement::frame_threads()).0)))
    } else {
        *RANK.get_or_init(|| priority(std::thread::available_parallelism().map_or(1, |n| n.get())))
    };
    // SAFETY: the calling thread's own.
    unsafe {
        let me = GetCurrentThread();
        let own = GetThreadPriority(me);
        ((-15..rank.0).contains(&own) && SetThreadPriority(me, rank).is_ok()).then_some(own)
    }
}

impl State {
    fn new(
        ring: &'static PhaseRing, names: &'static [(u32, &'static str)], [lock, threads]: [usize; 2],
        on: bool, tune: bool, long: u32, beside: Option<&'static Beside>,
    ) -> State {
        State {
            ring,
            names,
            lock,
            unlock: 0,
            split_pick: None,
            threads,
            beside,
            pages: None,
            needs: [const { AtomicBool::new(false) }; beside::COUNT],
            observed14: [const { AtomicU32::new(u32::MAX) }; beside::COUNT],
            passed: AtomicU32::new(0),
            on,
            tune: on && tune,
            order_v2: true,
            long,
            kinds: [const { Kind { takes: AtomicU32::new(0), taken: AtomicU32::new(0), ready: AtomicU32::new(0), begins: AtomicU32::new(0) } }; KINDS],
            since: Instant::now(),
            began: AtomicU64::new(0),
            jobs: AtomicU32::new(0),
            last: AtomicU32::new(0),
            ahead: AtomicU32::new(0),
            loan_retries: AtomicU64::new(0),
            loan_retry_us: AtomicU64::new(0),
            loan_retry_peak_us: AtomicU64::new(0),
            repicks: AtomicU64::new(0),
            feed: false,
            inherit_loans: false,
            role_weights: false,
            probe: false,
            pressure: Pressure::default(),
            prefix_order: false,
            first_number: AtomicU32::new(0),
            prefix_done: AtomicU32::new(0),
            prefix_changes: AtomicU64::new(0),
            tally: Tallies::default(),
        }
    }

    fn clock(&self) -> u64 {
        self.since.elapsed().as_micros() as u64
    }

    /// Microseconds since the frame's first job was queued.
    fn now(&self) -> u32 {
        u32::try_from(self.clock().saturating_sub(self.began.load(Relaxed))).unwrap_or(u32::MAX)
    }

    /// The first job of another frame is queued: all of the one before are done.
    fn begins(&self) {
        let now = self.clock();
        let (before, last, jobs) = (self.began.swap(now, Relaxed), self.last.swap(0, Relaxed), self.jobs.swap(0, Relaxed));
        let prefix = if self.feed { self.prefix_done.swap(0, Relaxed) } else { 0 };
        let done = last / 256;
        // (Not what lies between two worlds.)
        if done == 0 || now - before > 1_000_000 {
            return;
        }
        self.tally.count(jobs, done, (now - before).saturating_sub(u64::from(done)), last as usize % 256, prefix);
    }

    /// Whether the job at `task` may go ahead of its turn, for which it is lent its pages.
    ///
    /// # Safety
    /// As [`Self::take`], for one of the ring's jobs.
    unsafe fn goes_ahead(&self, task: usize, took: &mut Took) -> bool {
        let Some(pages) = &self.pages else { return true };
        // SAFETY: the caller's.
        let lent = unsafe { pages.lend(task) };
        took.lent = lent.then_some(task);
        lent
    }

    fn use_split_choice(&self) -> bool {
        self.order_v2 && !self.probe && self.tune && self.split_pick.is_some() && self.ring.len == MOST
    }

    // The full scan observes blocked dependencies for diagnostics. Both selectors
    // use the same phase weights and the same final choice before borrowing pages.
    unsafe fn weight(&self, task: usize, pid: usize) -> u32 {
        if self.role_weights && matches!(pid, 1 | 11) {
            // SAFETY: the phase belongs to a live task in the locked ring.
            if let Some(us) = super::split::loan_weight(unsafe { (task as *const usize).read() }, pid as u32) {
                return us;
            }
        }
        self.kinds[pid].takes.load(Relaxed)
    }

    /// # Safety
    /// The first n slots are live tasks in the caller's locked queue.
    unsafe fn feed_choice(
        &self, mut i: usize, h: Heads, n: usize, job: impl Fn(usize) -> usize, wait: impl Fn(usize) -> Waits,
        threads: u32, ahead: u32, free: bool, passes: bool,
    ) -> usize {
        let phase = |j| unsafe { (job(j) as *const usize).read() };
        // A producer can replace a second-pass promotion, never a split pick
        // or the oldest task. Preserve the final context for the first compute.
        if self.role_weights && i != 0 && i != h.oldest
            && unsafe { ((job(i) + self.ring.task_id) as *const u32).read() } == 1
            && let Some(producer) = super::split::loan_producer(phase(i), |wanted| {
                (0..n).find(|&j| {
                    phase(j) == wanted && (!wait(j).needs || free && (passes || h.compute == Some(j))) && unsafe { ready_now(job(j)) }
                })
            })
        {
            if self.probe { self.pressure.producer.fetch_add(1, Relaxed); }
            i = producer;
        }
        if !self.prefix_order { return i; }
        let pick = prefix_pick(wait, i, h.oldest, self.first_number.load(Relaxed), threads, ahead, free, |oldest| {
            super::split::ordinary(phase(i)) && super::split::ordinary(phase(oldest)) && unsafe { ready_now(job(oldest)) }
        });
        if pick != i { self.prefix_changes.fetch_add(1, Relaxed); }
        pick
    }

    /// The tuned, split case of [`lent_choice`]. Look up submission order first. Neither a FIFO
    /// worker nor one honoring an eligible split pick needs any timings or semaphores.
    /// Return the chosen slot, or the length of the wave if it needs a context we don't have.
    ///
    /// # Safety
    /// As [`Self::take`]. The nonempty ring has MOST slots and the first is a job.
    unsafe fn split_choice(
        &self, b: &Beside, slots: *const usize, read: usize, count: usize, promote: bool, threads: u32, ahead: u32, took: &mut Took,
    ) -> Result<usize, usize> {
        // SAFETY: the queue is locked. Stop at the first sleep token, including across wrap.
        let job = |i: usize| unsafe { slots.add((read + 1 + i) % MOST).read() };
        let number = |task: usize| unsafe { ((task + b.table.number) as *const u32).read() };
        let needs = |n: u32| self.needs[n as usize % beside::COUNT].load(Relaxed);
        let head = number(job(0));
        // A split rotation can put either kind of job in front of the oldest. Remember
        // both minima so losing a context or a page loan never calls for a new search.
        let none = (u32::MAX, MOST);
        let (mut draw, mut compute) = (none, none);
        let mut n = 0;
        for task in (0..count).map(job).take_while(|&task| task != 0) {
            let id = number(task);
            let first = if needs(id) { &mut compute } else { &mut draw };
            *first = (*first).min((id, n));
            n += 1;
        }
        let oldest = draw.min(compute);
        let hoisted = oldest.0 < head;
        // A split draw is already the winner if no page loan is required. In that case
        // and for an in-turn draw, avoid the context pool mutex inside the queue lock.
        if promote && hoisted && !needs(head) && self.pages.is_none() && !self.prefix_order {
            took.prefix = self.feed && head.wrapping_sub(self.first_number.load(Relaxed)) < 2 * threads.min(8);
            took.ahead = true;
            took.speaks_for = Some(head);
            return Ok(0);
        }
        let free = compute != none && (promote || oldest == compute) && b.free() != 0;
        let fifo = if free { oldest } else { draw };
        if fifo == none {
            return Err(n);
        }
        let mut chosen = fifo.1;
        if promote {
            let passes = free && self.passed.load(Relaxed) + 1 < b.contexts();
            let can = |i, id| !needs(id) || free && (passes || compute.1 == i);
            if hoisted && can(0, head) {
                chosen = 0;
            } else {
                let mut best = self.long - 1;
                for i in 0..n {
                    let task = job(i);
                    // SAFETY: the first n slots are live tasks under the same lock.
                    let kind = unsafe { ((task + self.ring.task_id) as *const u32).read() };
                    let takes = unsafe { self.weight(task, (kind as usize).min(KINDS - 1)) };
                    if takes > best && can(i, number(task)) && unsafe { ready_now(task) } {
                        best = takes;
                        chosen = i;
                    }
                }
            }
            if self.feed {
                let heads = Heads { oldest: oldest.1, compute: (compute != none).then_some(compute.1) };
                let wait = |j| {
                    let number = number(job(j));
                    Waits { number, needs: needs(number), ..Waits::default() }
                };
                chosen = unsafe { self.feed_choice(chosen, heads, n, job, wait, threads, ahead, free, passes) };
            }
            // Only the original FIFO choice is allowed after a refused loan.
            if chosen != fifo.1 && !unsafe { self.goes_ahead(job(chosen), took) } {
                chosen = fifo.1;
            }
        }
        let id = number(job(chosen));
        took.prefix = self.feed && id.wrapping_sub(self.first_number.load(Relaxed)) < 2 * threads.min(8);
        took.ahead = oldest.0 < id;
        if needs(id) {
            took.passed = compute.0 < id;
        } else {
            took.speaks_for = Some(id);
        }
        Ok(chosen)
    }

    /// The worker holds the queue lock and has returned its previous loan.
    ///
    /// # Safety
    /// The engine's ring, locked by the calling thread, its jobs and that worker's seat.
    unsafe fn take(&self, ring: usize, seat: usize) -> Comes {
        let r = self.ring;
        let now = if self.tune { 0 } else { self.now() };
        // SAFETY: the queue lock protects these pointers through the pop.
        unsafe {
            let count = ((ring + r.count_at) as *const u32).read_volatile() as usize;
            let read = ((ring + r.read_at) as *const u32).read_volatile() as usize;
            if !(1..=r.len).contains(&count) || read >= r.len {
                return Comes::Rest;
            }
            let slots = (ring - r.slots_before) as *mut usize;
            let job = |k: usize| slots.add((read + 1 + k) % r.len).read();
            let kind = |job: usize| ((job + r.task_id) as *const u32).read() as usize;
            if job(0) == 0 {
                return Comes::Rest;
            }
            let threads = (self.threads as *const u32).read_volatile();
            let ahead = self.ahead.load(Relaxed);
            let promote = self.on && ahead < ahead_limit(threads, self.tune);
            // Never look past a sleep sentinel. Only the worker queue moves, not the submission array.
            let jobs = (0..count.min(MOST)).map(job).take_while(|&task| task != 0);
            let mut took = Took::default();
            let chosen = if let Some(b) = self.beside {
                let pick = if self.use_split_choice() {
                    self.split_choice(b, slots, read, count, promote, threads, ahead, &mut took)
                } else {
                    let mut waits = [std::mem::MaybeUninit::uninit(); MOST];
                    let mut n = 0;
                    let mut has_compute = false;
                    let split = self.split_pick.is_some();
                    for task in jobs {
                        let number = ((task + b.table.number) as *const u32).read();
                        let slot = number as usize % beside::COUNT;
                        let needs = self.needs[slot].load(Relaxed);
                        has_compute |= needs;
                        if self.probe && kind(task) == 14 && self.observed14[slot].load(Relaxed) == u32::MAX && ready_now(task) {
                            self.observed14[slot].store(self.now(), Relaxed);
                        }
                        // A FIFO pick only needs submission order and loan eligibility.
                        let (takes, ready) = if promote {
                            let pid = kind(task).min(KINDS - 1);
                            let k = &self.kinds[pid];
                            let takes = self.weight(task, pid);
                            let ready = if self.tune { takes >= self.long && ready_now(task) } else { k.ready.load(Relaxed) <= now };
                            (takes, ready)
                        } else {
                            (0, false)
                        };
                        waits[n].write(Waits { takes, ready, needs, number });
                        n += 1;
                    }
                    // SAFETY: n advances only after writing each entry, up to the sentinel.
                    let waits = waits[..n].assume_init_ref();
                    // free() takes the context pool mutex inside the queue lock.
                    let passes = has_compute && promote && self.passed.load(Relaxed) + 1 < b.contexts();
                    let free = has_compute && b.free() != 0;
                    let heads = split.then(|| split_heads(waits));
                    let choice = lent_choice(waits, threads, b.contexts(), free, passes, promote, heads, self.tune, self.long);
                    if self.probe && has_compute && !free && (choice.is_some() || n < count) {
                        // Count a bypass only if a free context would actually
                        // change the decision. A preferred draw is not a stall.
                        let with_loan = lent_choice(waits, threads, b.contexts(), true, passes, promote, heads, self.tune, self.long);
                        let p = &self.pressure;
                        if with_loan.is_some_and(|j| waits[j].needs) {
                            let (events, ready) = if choice.is_none() { (&p.sleeps, &p.ready_sleeps) } else { (&p.bypasses, &p.ready_bypasses) };
                            events.fetch_add(1, Relaxed);
                            let mut any = false;
                            for (j, w) in waits.iter().enumerate() {
                                if w.needs && ready_now(job(j)) {
                                    any = true;
                                    if kind(job(j)) == 14 {
                                        p.hits14.fetch_add(1, Relaxed);
                                        break;
                                    }
                                }
                            }
                            if any { ready.fetch_add(1, Relaxed); }
                        }
                    }
                    let Some(mut i) = choice else {
                        if n == count {
                            return Comes::Later;
                        }
                        // Only compute work remains in this wave. Return this worker's own sleep token.
                        put_first(slots, r.len, read, n);
                        return Comes::Rest;
                    };
                    if self.feed && promote && let Some(h) = heads {
                        i = self.feed_choice(i, h, n, job, |j| waits[j], threads, ahead, free, passes);
                    }
                    if promote && self.pages.is_some() {
                        let fifo = lent_choice(waits, threads, b.contexts(), free, passes, false, heads, self.tune, self.long)
                            .expect("an eligible job implies a FIFO pick");
                        if i != fifo && !self.goes_ahead(job(i), &mut took) {
                            i = fifo;
                        }
                    }
                    let w = waits[i];
                    took.prefix = self.feed && w.number.wrapping_sub(self.first_number.load(Relaxed)) < 2 * threads.min(8);
                    if self.probe && kind(job(i)) == 14 {
                        let observed = self.observed14[w.number as usize % beside::COUNT].load(Relaxed);
                        took.ready14 = (observed != u32::MAX).then_some(observed);
                    }
                    if w.needs {
                        took.passed = match heads {
                            Some(h) => h.compute.is_some_and(|j| waits[j].number < w.number),
                            None => waits.iter().any(|other| other.needs && other.number < w.number),
                        };
                    } else {
                        took.speaks_for = Some(w.number);
                    }
                    took.ahead = heads.map_or(i != 0, |h| waits[h.oldest].number < w.number);
                    Ok(i)
                };
                let i = match pick {
                    Ok(i) => i,
                    Err(n) if n == count => return Comes::Later,
                    Err(n) => {
                        // Only compute work remains in this wave. Return this worker's own sleep token.
                        put_first(slots, r.len, read, n);
                        return Comes::Rest;
                    }
                };
                if took.speaks_for.is_none() && !b.lend(seat) {
                    return Comes::Later;
                }
                i
            } else if !promote || count == 1 {
                0
            } else if self.tune {
                let weighted = jobs.map(|task| (task, self.kinds.get(kind(task)).map_or(0, |k| k.takes.load(Relaxed))));
                longest_ready(weighted, self.long, |task| ready_now(task))
            } else {
                let mut waits = [Waits::default(); MOST];
                let mut n = 0;
                for task in jobs {
                    if let Some(k) = self.kinds.get(kind(task)) {
                        waits[n].takes = k.takes.load(Relaxed);
                        waits[n].ready = k.ready.load(Relaxed) <= now;
                    }
                    n += 1;
                }
                choice(&waits[..n], threads, self.long)
            };
            let chosen = if chosen > 0 && self.beside.is_none() && !self.goes_ahead(job(chosen), &mut took) { 0 } else { chosen };
            if chosen > 0 {
                if self.split_pick.is_some() && self.beside.is_some() {
                    if self.feed {
                        super::split::changed_pick();
                    }
                    self.repicks.fetch_add(1, Relaxed);
                }
                put_first(slots, r.len, read, chosen);
                if self.beside.is_none() {
                    took.ahead = true;
                }
            }
            took.kind = kind(job(0)).min(KINDS - 1);
            if took.ahead {
                self.ahead.fetch_add(1, Relaxed);
            }
            if took.passed {
                self.passed.fetch_add(1, Relaxed);
            }
            if !self.tune {
                self.kinds[took.kind].taken.store(now, Relaxed);
            }
            Comes::Job(took)
        }
    }

    /// The job a thread took is recorded now, by `f`.
    fn record<T>(&self, took: Took, f: impl FnOnce() -> T) -> T {
        let kind = &self.kinds[took.kind];
        let began = self.now();
        if let Some(ready) = took.ready14 {
            let delay = u64::from(began.saturating_sub(ready));
            self.pressure.starts14.fetch_add(1, Relaxed);
            self.pressure.delay14.fetch_add(delay, Relaxed);
            self.pressure.peak14.fetch_max(delay, Relaxed);
        }
        if !self.tune {
            kind.ready.store(ready_at(kind.ready.load(Relaxed), kind.taken.load(Relaxed), began), Relaxed);
        }
        kind.begins.store(average(kind.begins.load(Relaxed), began.max(1)), Relaxed);
        let own = if self.on && kind.takes.load(Relaxed) >= self.long { raise(self.tune) } else { None };
        let answer = f();
        if let (Some(pages), Some(job)) = (&self.pages, took.lent) {
            // SAFETY: the job this thread took and has just recorded; it retires behind this.
            unsafe { pages.give_back(job) };
        }
        if let (Some(b), Some(number)) = (self.beside, took.speaks_for) {
            let start = self.probe.then(Instant::now);
            // SAFETY: even a draw-only job can leave marks, so retire it strictly after recording.
            unsafe { b.nothing(number) };
            if let Some(start) = start {
                self.pressure.retire_ns.fetch_add(start.elapsed().as_nanos() as u64, Relaxed);
            }
        }
        if let Some(own) = own {
            // SAFETY: the calling thread's own.
            if let Err(e) = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY(own)) } {
                tracing::warn!("recording: could not restore thread priority {own}: {e}");
            }
        }
        let ended = self.now();
        if took.prefix {
            self.prefix_done.fetch_max(ended, Relaxed);
        }
        // (Two threads with jobs of the same kind may lose one of two readings: it is an average of many.)
        kind.takes.store(average(kind.takes.load(Relaxed), ended.saturating_sub(began).max(1)), Relaxed);
        self.last.fetch_max(ended.min(u32::MAX / 256) * 256 + took.kind as u32, Relaxed);
        if took.passed {
            self.passed.fetch_sub(1, Relaxed);
        }
        if took.ahead {
            self.ahead.fetch_sub(1, Relaxed);
        }
        answer
    }

    fn name(&self, kind: usize) -> String {
        self.names.iter().find(|(id, _)| *id as usize == kind).map_or_else(|| format!("job {kind}"), |(_, name)| name.to_string())
    }

    fn line(&self) -> Option<String> {
        let t = self.tally.take();
        if t.frames == 0 {
            return None;
        }
        let mut last: Vec<_> = t.last.iter().enumerate().filter(|(_, n)| **n > 0).collect();
        last.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        let last: Vec<_> = last.iter().take(4).map(|(k, n)| format!("{} {:.0} %", self.name(*k), f64::from(**n) * 100.0 / f64::from(t.frames))).collect();
        let ms = |us: &AtomicU32| f64::from(us.load(Relaxed)) / 1000.0;
        let mut long: Vec<_> = self.kinds.iter().enumerate().collect();
        long.sort_by_key(|(_, k)| std::cmp::Reverse(k.takes.load(Relaxed)));
        let long: Vec<_> = long.iter().take(6).map(|(n, k)| format!("{} {:.1} ms from {:.1}", self.name(*n), ms(&k.takes), ms(&k.begins))).collect();
        let loans = self.beside.map_or_else(String::new, |b| {
            let mut line = format!(", {} async contexts, kinds {:#x}, {} dispatches kept on graphics; split_repicks={} loan_retry_episodes={} retry_us={} peak_us={}",
                b.contexts(), b.may(), b.stayed(), self.repicks.swap(0, Relaxed), self.loan_retries.swap(0, Relaxed),
                self.loan_retry_us.swap(0, Relaxed), self.loan_retry_peak_us.swap(0, Relaxed));
            if self.feed {
                line.push_str(&format!(" prefix_order={} prefix_changes={} prefix_mean_us={} prefix_peak_us={}",
                    self.prefix_order, self.prefix_changes.swap(0, Relaxed), t.prefix_us / u64::from(t.frames), t.prefix_peak));
            }
            if self.probe { line.push_str(&self.pressure.line()); }
            b.stretch_ends();
            line
        });
        Some(format!(
            "recording{}: {} frames of {:.0} jobs; all done {:.1} ms after the first was queued (half of the frames; 9 of 10 {:.1}, 99 of 100 {:.1}), and {:.1} ms until the \
             next frame's; last done: {}; the longest: {}{loans}",
            if self.on { "" } else { " in the engine's order" },
            t.frames,
            t.jobs as f64 / f64::from(t.frames),
            t.within(50),
            t.within(90),
            t.within(99),
            t.rest as f64 / 1000.0 / f64::from(t.frames),
            last.join(", "),
            long.join(", "),
        ))
    }
}

/// How the recording of the frames since the last time went, for the log.
pub(crate) fn line() -> Option<String> {
    STATE.get()?.line()
}

#[inline]
pub(super) fn wave_wait(wait: impl FnOnce() -> usize) -> usize {
    let Some(s) = STATE.get().filter(|s| s.probe) else { return wait() };
    let start = Instant::now();
    let result = wait();
    s.pressure.wave_ns.fetch_add(start.elapsed().as_nanos() as u64, Relaxed);
    result
}

/// In place of the engine's `(job, record, number, index, count)`: a job is about to be queued, as the frame's `index`th.
extern "system" fn made(job: usize, record: usize, number: u32, index: u32, count: u32) {
    // SAFETY: the function this stands in for, with its arguments.
    unsafe { std::mem::transmute::<usize, extern "system" fn(usize, usize, u32, u32, u32)>(MADE.load(Acquire))(job, record, number, index, count) };
    if let Some(s) = STATE.get() {
        if index == 0 {
            super::object_room::look();
            s.begins();
            if s.feed {
                s.first_number.store(number, Relaxed);
            }
        }
        s.jobs.fetch_add(1, Relaxed);
        if let Some(b) = s.beside {
            // SAFETY: the engine has initialized this phase but has not yet queued it.
            let slot = number as usize % beside::COUNT;
            let (needs, wrapper) = if b.on() {
                // SAFETY: the title just initialized this live phase.
                b.loan_for(record, unsafe { b.function(record) }, s.inherit_loans)
            } else { (false, false) };
            if s.probe {
                s.observed14[slot].store(u32::MAX, Relaxed);
                if wrapper {
                    s.pressure.inherited.fetch_add(1, Relaxed);
                    if !needs { s.pressure.saved.fetch_add(1, Relaxed); }
                }
            }
            s.needs[slot].store(needs, Relaxed);
        }
    }
}

/// Retail 1.0.2.1 keeps the worker seat in r15 through the pop, then loads its two contexts.
#[unsafe(naked)]
extern "system" fn lock_to_take(ring: usize) -> usize {
    core::arch::naked_asm!("mov rdx, r15", "jmp {comes}", comes = sym comes)
}

extern "system" fn comes(ring: usize, seat: usize) -> usize {
    let s = STATE.get().expect("there before the engine runs");
    // SAFETY: the verified native calls and, when installed, the split scheduler's lock wrapper.
    let call = |at: usize| unsafe { std::mem::transmute::<usize, extern "system" fn(usize) -> usize>(at)(ring) };
    let mut answer = call(s.split_pick.unwrap_or(s.lock));
    if let Some(b) = s.beside {
        // SAFETY: the engine has finished the previous job, including its final send.
        unsafe { b.take_back(seat) };
    }
    let mut retries = 0;
    let mut delayed = None;
    TOOK.set(loop {
        // SAFETY: the calling worker's seat, with the ring locked.
        match unsafe { s.take(ring, seat) } {
            Comes::Job(took) => break Some(took),
            Comes::Rest => break None,
            Comes::Later => {
                delayed.get_or_insert_with(Instant::now);
                // No sentinel yet. Let the producer enqueue more jobs and other workers return loans.
                call(s.unlock);
                if retries < 64 {
                    retries += 1;
                    (0..32).for_each(|_| std::hint::spin_loop());
                } else {
                    std::thread::yield_now();
                }
                answer = call(s.lock);
            }
        }
    });
    if let Some(start) = delayed {
        let us = start.elapsed().as_micros() as u64;
        s.loan_retries.fetch_add(1, Relaxed);
        s.loan_retry_us.fetch_add(us, Relaxed);
        s.loan_retry_peak_us.fetch_max(us, Relaxed);
    }
    answer
}

/// In place of the engine's call of a job.
extern "system" fn record(what: usize) -> u64 {
    // SAFETY: the function this stands in for, with its argument.
    let engines = || unsafe { std::mem::transmute::<usize, extern "system" fn(usize) -> u64>(RECORD.load(Acquire))(what) };
    // (The render thread has some of its own, which never were in the ring.)
    match (STATE.get(), TOOK.take()) {
        (Some(s), Some(took)) => s.record(took, engines),
        _ => engines(),
    }
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize, hooks: &'static Hooks) -> Result<(), String> {
    const WHAT: &str = "the recording jobs' order";
    let phases = super::known(hooks.render_phases.as_ref(), WHAT)?;
    let ring = &phases.ring;
    let on = std::env::var("LARP_PC_JOB_ORDER").map_or(true, |v| v.trim() != "0");
    let beside = beside::get();
    let five = beside.is_none() && !super::threads::expanded();
    let lends = on && pages_lent(five, std::env::var("LARP_PC_ORDER_PAGES").ok().as_deref());
    // SAFETY: by contract.
    let pages = if lends { unsafe { Pages::find(base) } } else { None };
    // (Without its pages no job goes ahead, unless that was asked for.)
    let on = on && (pages.is_some() || !lends);
    let mut take = ring.take;
    let asked = ["LARP_PC_ORDER_TUNE", "LARP_PC_ORDER_LONG_US"].map(|name| std::env::var(name).ok());
    let (tune, long) = usual(five, asked[0].as_deref(), asked[1].as_deref());
    let tune = on && tune;
    let lock = beside::goes_to(base, &take);
    let mut state = State::new(ring, phases.names, [lock, base + ring.threads], on, tune, long, beside);
    state.order_v2 = tune_enabled(std::env::var("LARP_PC_ORDER_V2").ok().as_deref());
    state.pages = pages;
    if let Some(b) = beside {
        state.unlock = beside::goes_to(base, &b.table.unlock);
    }
    if super::split::wanted() && let Some(workers) = super::threads::installed_workers() {
        // Only accept a replacement written by split::install itself, between these reads on the startup thread.
        if !super::image::matches(base, take.rva, &take.bytes) {
            return Err(format!("{WHAT}: unexpected worker lock at +{:#x}", take.rva));
        }
        super::split::install(crate::title::BUILD, super::known(hooks.subrender, WHAT)?, base, workers);
        if super::split::active() {
            if beside.is_none() {
                return Ok(());
            }
            if !super::image::read(base + take.rva, &mut take.bytes) || take.bytes[0] != 0xE8 {
                return Err(format!("{WHAT}: invalid split worker lock"));
            }
            state.split_pick = Some(beside::goes_to(base, &take));
        }
    }
    state.feed = state.split_pick.is_some() && beside.is_some() && tune
        && std::env::var("LARP_PC_NATIVE_FEED").is_ok_and(|s| s.trim() == "1");
    state.prefix_order = state.feed && tune_enabled(std::env::var("LARP_PC_PREFIX_ORDER").ok().as_deref());
    let prefix_order = state.prefix_order;
    let next = state.feed && crate::native_next();
    let inherit_loans = next && tune_enabled(std::env::var("LARP_PC_NEXT_LOANS").ok().as_deref());
    let role_weights = next && tune_enabled(std::env::var("LARP_PC_NEXT_ROLES").ok().as_deref());
    let probe = state.feed && ["LARP_PC_RENDER_TIMES", "LARP_PC_QUEUE_METRICS"].iter()
        .any(|k| std::env::var(k).is_ok_and(|s| s.trim() == "1"));
    state.inherit_loans = inherit_loans;
    state.role_weights = role_weights;
    state.probe = probe;
    let order_v2 = state.use_split_choice();
    STATE.set(state).map_err(|_| format!("{WHAT}: already installed"))?;
    // SAFETY (all of it): by contract; ours take and give what the engine's do.
    unsafe {
        super::before(base, &phases.invoke, record as *const () as usize, &RECORD, WHAT)?;
        super::before(base, &ring.task_init, made as *const () as usize, &MADE, WHAT)?;
        larp_loader::call_site(base + take.rva, &take.bytes, lock_to_take as *const () as usize)
            .map_err(|e| format!("the engine: {WHAT} at +{:#x}: {e}", ring.take.rva))?;
    }
    tracing::info!(tune, long_us = long, five, pages_lent = lends && on, order_v2, prefix_order, inherit_loans, role_weights, probe, "the engine: {}", if on { "the longest recording jobs go first" } else { "its recording jobs keep their order" });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::command_pages;

    fn ready(takes: &[u32]) -> Vec<Waits> {
        takes.iter().map(|&takes| Waits { takes, ready: true, ..Waits::default() }).collect()
    }

    /// Eight threads that each take their next job when they are done with one: when the last is done, and when the first dozen of the ring are. Each job:
    /// how long it takes, and from when on it can begin.
    fn frame(jobs: &[(u32, u32)], order: bool) -> (u32, u32) {
        let mut waits: Vec<_> = jobs.iter().copied().enumerate().collect();
        // Until when each is busy, and whether with a job taken ahead of its turn.
        let mut threads = [(0u32, false); 8];
        let mut first = 0;
        while !waits.is_empty() {
            let free = (0..8).min_by_key(|&i| threads[i].0).unwrap();
            let now = threads[free].0;
            threads[free].1 = false;
            let asked: Vec<_> = waits.iter().map(|&(_, (takes, from))| Waits { takes, ready: from <= now, ..Waits::default() }).collect();
            let k = if order && threads.iter().filter(|t| t.1).count() < 4 { choice(&asked, 8, LONG) } else { 0 };
            let (place, (takes, from)) = waits.remove(k);
            threads[free] = (now.max(from) + takes, k > 0);
            if place < 12 {
                first = first.max(threads[free].0);
            }
        }
        (threads.iter().map(|t| t.0).max().unwrap(), first)
    }

    #[test]
    fn the_lighting_no_longer_ends_the_frame() {
        // The city as measured (tenths of a millisecond), in the ring's order: the lighting (98) and the water (65), which can begin after 2.7 ms.
        let city = [
            20, 7, 2, 7, 8, 16, 31, 5, 10, 36, 19, 14, 11, 7, 5, 29, 23, 3, 2, 5, 5, 5, 5, 27, 11, 4, 23, 16, 98, 11, 65, 22, 21, 14, 17, 5,
        ];
        let jobs: Vec<_> = city.iter().map(|&t| (t * 100, if t == 65 { 2_700 } else { 0 })).collect();
        let ((before, first_before), (after, first_after)) = (frame(&jobs, false), frame(&jobs, true));
        assert!(before >= 12_000, "{before}");
        assert!(after <= 10_300, "{after}: no longer than its longest job, or hardly");
        assert!(first_after <= first_before + 1_500, "what the card runs first is not much later: {first_after} and {first_before}");
    }

    #[test]
    fn the_longest_goes_first_and_the_rest_keep_their_order() {
        let mut waits = ready(&[1_600, 500, 5_200, 900, 11_000, 1_200, 8_300, 2_700, 3_300]);
        for next in [11_000, 8_300, 5_200, 3_300, 2_700, 1_600] {
            let k = choice(&waits, 8, LONG);
            assert_eq!(waits.remove(k).takes, next);
        }
        assert_eq!(choice(&waits, 8, LONG), 0, "then the engine's own");
        // One that cannot begin yet is not taken for it.
        let mut waits = ready(&[1_600, 9_000, 4_000]);
        waits[1].ready = false;
        assert_eq!(choice(&waits, 8, LONG), 2);
    }

    #[test]
    fn nothing_is_moved_without_need() {
        let choice = |takes: &[u32], threads: u32| choice(&ready(takes), threads, LONG);
        assert_eq!(choice(&[], 8), 0);
        assert_eq!(choice(&[500], 8), 0);
        assert_eq!(choice(&[0, 0, 0], 8), 0, "nothing is known yet");
        assert_eq!(choice(&[200, LONG - 1], 8), 0, "short ones, however few there are");
        assert_eq!(choice(&[4_000; 16], 8), 0, "the others are busy for longer still");
        assert_eq!(choice(&[4_000, 4_000], 8), 0, "the oldest of equally long ones");
        assert_eq!(choice(&[100, 4_000, 4_000], 8), 1);
        assert_eq!(choice(&[100, 4_000], 0), 1, "a count of threads that cannot be");
    }

    #[test]
    fn when_a_job_can_begin_is_learnt() {
        assert_eq!(ready_at(0, 100, 150), 0, "it began when it was taken: no reason to think it has to wait");
        assert_eq!(ready_at(0, 100, 4_100), 4_100, "its thread stood for 4 ms");
        assert_eq!(ready_at(4_000, 100, 4_400), 4_100);
        let at = ready_at(4_000, 4_050, 4_100);
        assert!((3_900..4_000).contains(&at), "{at}: taken when it could begin: a little earlier next time");
        assert_eq!(ready_at(4_000, 9_000, 9_010), at);
        for start in [0, 9_000] {
            let mut ready = start;
            for _ in 0..200 {
                ready = ready_at(ready, ready, ready.max(4_000));
            }
            assert!((3_500..=4_000).contains(&ready), "{ready} from {start}: it settles near the moment it can");
        }
    }

    #[test]
    fn the_average_follows_and_one_hitch_does_not_throw_it() {
        assert_eq!((average(0, 5_000), average(8_000, 8_000), average(8_000, 1_000_000)), (5_000, 8_000, 11_000));
        let after = |from: u32, to: u32, n: u32| (0..n).fold(from, |a, _| average(a, to));
        assert!((9_500..=10_000).contains(&after(2_000, 10_000, 40)));
        assert!(after(1, 6_000, 60) > 5_000, "from next to nothing it still grows");
    }

    /// The task's first two fields and the phase's first field, at stable addresses.
    #[repr(C)]
    struct Job {
        phase: usize,
        kind: u32,
        dep: usize,
        _pad: [u32; 4],
        pages: u32,
        number: u32,
    }

    struct Ring {
        words: Vec<usize>,
        jobs: Vec<Box<Job>>,
        _threads: Box<u32>,
        state: State,
    }

    impl Ring {
        fn new(read: u32, on: bool) -> Ring {
            Self::with_workers(read, on, false, 8)
        }

        fn with_workers(read: u32, on: bool, tune: bool, workers: u32) -> Ring {
            let phases = super::super::places().unwrap().render_phases.as_ref().unwrap();
            assert_eq!(phases.ring.task_id, std::mem::offset_of!(Job, kind));
            let threads = Box::new(workers);
            let state = State::new(&phases.ring, phases.names, [0, std::ptr::from_ref(&*threads) as usize], on, tune, LONG, None);
            let ring = Ring { words: vec![0; phases.ring.len + 8], jobs: Vec::new(), _threads: threads, state };
            ring.set(phases.ring.read_at, read);
            ring
        }

        fn lock(&self) -> usize {
            self.words.as_ptr() as usize + self.state.ring.slots_before
        }

        fn at(&self, offset: usize) -> u32 {
            // SAFETY: words of ours.
            unsafe { ((self.lock() + offset) as *const u32).read() }
        }

        fn set(&self, offset: usize, value: u32) {
            // SAFETY: as above.
            unsafe { ((self.lock() + offset) as *mut u32).write(value) };
        }

        /// As the render thread queues them; `None`: a thread that takes it is to sleep.
        fn queue(&mut self, kinds: &[Option<u32>]) {
            let r = self.state.ring;
            for kind in kinds {
                let (read, count) = (self.at(r.read_at) as usize, self.at(r.count_at));
                self.words[(read + 1 + count as usize) % r.len] = kind.map_or(0, |kind| {
                    let number = self.jobs.len() as u32;
                    let mut job = Box::new(Job { phase: 0, kind, dep: 0, _pad: [0; 4], pages: 0, number });
                    if let Some(b) = self.state.beside {
                        assert_eq!(std::mem::offset_of!(Job, number), b.table.number);
                        self.state.needs[number as usize].store(kind >= 100, Relaxed);
                    }
                    job.phase = std::ptr::from_ref(&job.dep) as usize;
                    let at = std::ptr::from_ref(&*job) as usize;
                    self.jobs.push(job);
                    at
                });
                self.set(r.count_at, count + 1);
            }
        }

        /// What a thread of the engine's does once it has the lock: the kind of job it has then, and what we think it has.
        fn take(&self) -> (Option<u32>, Option<Took>) {
            let r = self.state.ring;
            // SAFETY: a ring of ours.
            let took = match unsafe { self.state.take(self.lock(), 0) } { Comes::Job(t) => Some(t), Comes::Rest => None, Comes::Later => unreachable!() };
            let read = (self.at(r.read_at) + 1) % r.len as u32;
            self.set(r.read_at, read);
            self.set(r.count_at, self.at(r.count_at) - 1);
            let job = self.words[read as usize];
            // SAFETY: a job of ours.
            ((job != 0).then(|| unsafe { ((job + r.task_id) as *const u32).read() }), took)
        }

        fn takes(&self, kinds: &[(usize, u32)]) {
            kinds.iter().for_each(|&(kind, us)| self.state.kinds[kind].takes.store(us, Relaxed));
        }
    }

    #[test]
    fn probe_lighting_pressure_counts_only_an_actual_bypass() {
        for (compute_us, draw_us, expected) in [(4000, 100, 1), (100, 4000, 0)] {
            let mut ring = Ring::with_workers(127, true, true, 7);
            ring.state.beside = Some(beside::tests::fake(0, vec![]));
            ring.state.split_pick = Some(0);
            ring.state.probe = true;
            ring.queue(&[Some(14), Some(2), None]);
            ring.state.needs[0].store(true, Relaxed);
            ring.takes(&[(14, compute_us), (2, draw_us)]);
            // SAFETY: private ring, neither contexts nor loans are available.
            let pick = unsafe { ring.state.take(ring.lock(), 0) };
            assert!(matches!(pick, Comes::Job(Took { kind: 2, .. })));
            let p = &ring.state.pressure;
            assert_eq!(p.bypasses.load(Relaxed), expected);
            assert_eq!(p.ready_bypasses.load(Relaxed), expected);
            assert_eq!(p.hits14.load(Relaxed), expected);
            assert_eq!(p.sleeps.load(Relaxed), 0);
        }
    }

    #[test]
    fn probe_lighting_loans_native() {
        use super::super::split;
        const BASE: usize = 0x1_4000_0000;
        let parts = split::light_records();
        let entries = parts.map(|p| split::light_entry(p).unwrap().wrapping_sub(BASE));
        let b = beside::tests::fake(BASE, vec![]);
        // Sweep every possible switch in both positions, including a change
        // either side of the current Native mask. Never mutate the shared
        // split statics, which other tests may also be inspecting.
        for mask in 0..=0xffff {
            for pair in [[mask, 0], [0, mask], [mask, 0x5c43], [0x5c43, mask]] {
                beside::tests::set_test_masks(b, pair);
                let expected = (pair[0] | pair[1]) & 0x820c != 0;
                assert_eq!(b.loan_for(0x1234, split::LIGHT_RVA, true), (expected, false));
                for (p, entry) in parts.into_iter().zip(entries) {
                    assert_eq!(b.loan_for(p, entry, true), (expected, true));
                    assert_eq!(b.loan_for(p, entry, false), (true, false));
                }
            }
        }
        beside::tests::set_test_masks(b, [0x5c43; 2]);
        assert_eq!(b.loan_for(parts[0], entries[1], true), (true, false));
        assert_eq!(b.loan_for(parts[0], 0x135_3D40, true), (true, false));
        assert_eq!(b.loan_for(0x1234, entries[0], true), (true, false));
        let rvas = [split::LIGHT_RVA, entries[0], entries[1], entries[2], 0x0130_4DD0, 0x0093_CD10, 0x0125_8AD0];
        for (inherit, roles) in [(false, false), (true, false), (true, true)] {
            for trained in [true, false] {
                let mut contexts = vec![vec![0usize; 0x2500]; 11];
                let mut seats = [[0usize; 8]; 7];
                for (seat, ctx) in seats.iter_mut().zip(&mut contexts) {
                    seat[5] = ctx.as_mut_ptr() as usize;
                }
                let b = beside::tests::fake(BASE, contexts[7..].iter_mut().map(|ctx| ctx.as_mut_ptr() as usize).collect());
                beside::tests::set_test_masks(b, [0x5c43; 2]);
                let mut ring = Ring::with_workers(126, true, true, 7);
                ring.state.beside = Some(b);
                ring.state.split_pick = Some(0);
                ring.state.feed = true;
                ring.state.prefix_order = true;
                ring.state.inherit_loans = inherit;
                ring.state.role_weights = roles;
                ring.state.probe = true;
                if trained { ring.takes(&[(1, 2000), (14, 1100), (78, 3700), (11, 3800)]); }
                ring.queue(&[1, 1, 1, 1, 14, 78, 11].map(Some).into_iter().chain([None; 7]).collect::<Vec<_>>());
                for (i, task) in ring.jobs.iter_mut().enumerate() {
                    if (1..=3).contains(&i) { task.phase = parts[i - 1]; }
                    let (needs, _) = b.loan_for(task.phase, rvas[i], ring.state.inherit_loans);
                    ring.state.needs[i].store(needs, Relaxed);
                }
                let mut launched = Vec::new();
                let r = ring.state.ring;
                for seat in &mut seats {
                    let at = (ring.at(r.read_at) as usize + 1) % r.len;
                    // SAFETY: private ring with no concurrent writer, and a fresh worker.
                    let pick = unsafe { ring.state.take(ring.lock(), seat.as_mut_ptr() as usize) };
                    let task = ring.words[at];
                    match pick {
                        Comes::Later => panic!("sleep tokens follow the wave"),
                        Comes::Rest => assert_eq!(task, 0),
                        Comes::Job(took) => {
                            // SAFETY: the ring's selected job remains live.
                            let number = unsafe { (*(task as *const Job)).number };
                            launched.push((number, took));
                        }
                    }
                    ring.set(r.read_at, at as u32);
                    ring.set(r.count_at, ring.at(r.count_at) - 1);
                }
                let ids = launched.iter().map(|(n, _)| *n).collect::<Vec<_>>();
                let p = &ring.state.pressure;
                let sleeps = p.ready_sleeps.load(Relaxed);
                println!("light_probe trained={trained} inherit={inherit} roles={roles} picks={ids:?} free={} ready_sleeps={sleeps}", b.free());
                if inherit {
                    assert_eq!((ids.len(), b.free(), sleeps), (7, 1, 0));
                    for (n, took) in launched.into_iter().rev() {
                        ring.state.record(took, || ());
                        if took.speaks_for.is_none() {
                            // SAFETY: the test stands in for the title retiring a borrowed context.
                            unsafe { b.nothing(n) };
                        }
                    }
                    assert!(beside::tests::frame_ends(b, 7));
                    assert_eq!((ring.state.ahead.load(Relaxed), ring.state.passed.load(Relaxed)), (0, 0));
                    assert_eq!(p.starts14.load(Relaxed), 1);
                } else {
                    assert_eq!((ids.len(), b.free(), sleeps), (5, 0, 2));
                    assert_eq!(ids.iter().filter(|&&id| (1..=3).contains(&id)).count(), if trained { 2 } else { 3 });
                    if trained {
                        assert!(!ids.contains(&4) && !ids.contains(&3));
                        assert_eq!(p.hits14.load(Relaxed), 2);
                    }
                }
                for seat in &mut seats {
                    // SAFETY: all simulated workers have finished.
                    unsafe { b.take_back(seat.as_mut_ptr() as usize) };
                }
                assert_eq!(b.free(), 4);
            }
        }
    }

    /// Simulate the engine with command memory withheld until every older task has retired.
    /// A scheduler that gives every loan to a later task can deadlock under this constraint.
    #[test]
    fn lent_frames_keep_fifo_progress_and_return_every_context() {
        let mut seed = 0xABCDEF01u32;
        let mut random = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed >> 8
        };
        for (workers, loans) in [(6, 5), (7, 4), (8, 3)] {
            let mut contexts: Vec<_> = (0..workers + loans).map(|_| vec![0usize; 0x2500]).collect();
            let mut seats = vec![[0usize; 8]; workers];
            for (seat, context) in seats.iter_mut().zip(&mut contexts) {
                seat[5] = context.as_mut_ptr() as usize;
            }
            let b = beside::tests::fake(0, contexts[workers..].iter_mut().map(|ctx| ctx.as_mut_ptr() as usize).collect());
            for round in 0..120 {
                let mut ring = Ring::with_workers(random() % 128, round % 5 != 0, round % 2 == 0, workers as u32);
                ring.state.beside = Some(b);
                let split = round % 3 == 0;
                ring.state.split_pick = split.then_some(0);
                ring.state.feed = split && ring.state.tune;
                ring.state.prefix_order = ring.state.feed && round % 4 == 0;
                ring.state.role_weights = ring.state.feed;
                ring.state.probe = ring.state.feed;
                let jobs = 80;
                let kinds: Vec<_> = (0..jobs).map(|i| i as u32 + if random() % 10 < round % 11 { 100 } else { 0 }).collect();
                for &kind in &kinds {
                    ring.takes(&[(kind as usize, random() % 12_000)]);
                }
                ring.queue(&kinds.iter().copied().map(Some).chain(std::iter::repeat_n(None, workers)).collect::<Vec<_>>());
                let mut busy = vec![None; workers];
                let mut asleep = vec![false; workers];
                let mut next = 0;
                let r = ring.state.ring;
                while !asleep.iter().all(|v| *v) {
                    let mut progress = false;
                    for thread in 0..workers {
                        if asleep[thread] {
                            continue;
                        }
                        if let Some((number, took)) = busy[thread] {
                            if number != next {
                                continue;
                            }
                            ring.state.record(took, || ());
                            if took.speaks_for.is_none() {
                                // SAFETY: stand in for the engine's completion of a lent job.
                                unsafe { b.nothing(number) };
                            }
                            next += 1;
                            busy[thread] = None;
                            progress = true;
                        }
                        let read = ring.at(r.read_at) as usize;
                        if split {
                            // Model a split scheduler which moved a later task to the head.
                            let pending = (0..ring.at(r.count_at) as usize).take_while(|i| ring.words[(read + 1 + i) % r.len] != 0).count();
                            if pending > 1 {
                                unsafe { put_first(ring.words.as_mut_ptr(), r.len, read, pending - 1) };
                            }
                        }
                        let seat = seats[thread].as_mut_ptr() as usize;
                        // SAFETY: this worker has finished and exclusively owns the simulated ring.
                        let pick = unsafe {
                            b.take_back(seat);
                            ring.state.take(ring.lock(), seat)
                        };
                        let at = (read + 1) % r.len;
                        let task = ring.words[at];
                        match pick {
                            Comes::Later => continue,
                            Comes::Rest => {
                                assert_eq!(task, 0);
                                asleep[thread] = true;
                            }
                            Comes::Job(took) => {
                                let number = unsafe { (*(task as *const Job)).number };
                                assert_eq!(took.kind, kinds[number as usize] as usize);
                                assert_eq!(seats[thread][6] != 0, took.kind >= 100);
                                assert_eq!(took.speaks_for, (took.kind < 100).then_some(number));
                                busy[thread] = Some((number, took));
                            }
                        }
                        progress = true;
                        ring.set(r.read_at, at as u32);
                        ring.set(r.count_at, ring.at(r.count_at) - 1);
                    }
                    assert!(progress, "stalled {workers}+{loans}, round {round}, job {next}");
                }
                assert_eq!(next, jobs as u32);
                assert!(beside::tests::frame_ends(b, next));
                assert_eq!((b.free(), ring.state.ahead.load(Relaxed), ring.state.passed.load(Relaxed)), (loans as u32, 0, 0));
            }
        }
    }

    #[test]
    fn draw_only_prefix_keeps_fifo_and_promotion_rules_across_a_wrapped_sentinel() {
        let b = beside::tests::fake(0, vec![]);
        for tune in [false, true] {
            for split in [false, true] {
                for promote in [false, true] {
                    let mut ring = Ring::with_workers(126, true, tune, 7);
                    ring.state.beside = Some(b);
                    ring.state.split_pick = split.then_some(0);
                    ring.queue(&[Some(10), Some(14), Some(25), None, Some(178)]);
                    ring.takes(&[(10, 100), (14, 5_200), (25, 7_900), (178, 12_000)]);
                    if split {
                        // SAFETY: the mock ring has three jobs before its sleep token.
                        unsafe { put_first(ring.words.as_mut_ptr(), ring.state.ring.len, 126, 1) };
                    }
                    if !promote {
                        ring.state.ahead.store(ahead_limit(7, tune), Relaxed);
                    }
                    let (kind, number) = match (promote, split) {
                        (false, _) => (10, 0),
                        (true, true) => (14, 1),
                        (true, false) => (25, 2),
                    };
                    let took = Took { kind, ahead: promote, passed: false, speaks_for: Some(number), ..Took::default() };
                    assert_eq!(ring.take(), (Some(kind as u32), Some(took)));
                }
            }
        }
    }

    #[test]
    fn denied_split_loan_keeps_the_blocked_fifo_head() {
        let blocked = AtomicI32::new(0);
        let b = beside::tests::fake(0, vec![]);
        for v2 in [false, true] {
            for hoist in [false, true] {
                let mut ring = Ring::with_workers(126, true, true, 7);
                ring.state.order_v2 = v2;
                ring.state.beside = Some(b);
                ring.state.split_pick = Some(0);
                ring.state.pages = Some(command_pages::tests::pages(21, 43));
                ring.queue(&[Some(62), Some(14), Some(1), None, Some(78)]);
                ring.takes(&[(14, 2_900), (1, 3_200), (78, 8_000)]);
                ring.jobs[0].dep = blocked.as_ptr() as usize;
                // Job 14 could run on its own share, but there is no retry after lighting
                // fails to borrow 22 pages. The next wave is never eligible either.
                ring.jobs[1].pages = 22;
                if hoist {
                    // SAFETY: three live jobs before the sentinel.
                    unsafe { put_first(ring.words.as_mut_ptr(), MOST, 126, 2) };
                }
                assert_eq!(ring.take().1, Some(Took { kind: 62, speaks_for: Some(0), ..Took::default() }));
                assert_eq!(blocked.load(Relaxed), 0);
                assert_eq!(command_pages::tests::pool(ring.state.pages.as_ref().unwrap()), 21);
                assert_eq!(ring.state.ahead.load(Relaxed), 0);
            }
        }
    }

    #[test]
    fn prefix_keeps_the_first_submission_runnable_across_wrap_without_crossing_a_sentinel() {
        for enabled in [false, true] {
            for value in [-1, 0] {
                let mut ring = Ring::with_workers(126, true, true, 7);
                ring.state.beside = Some(beside::tests::fake(0, vec![]));
                ring.state.split_pick = Some(0);
                ring.state.feed = true;
                ring.state.prefix_order = enabled;
                ring.state.ahead.store(3, Relaxed);
                let mut jobs: Vec<_> = (0..16).map(Some).collect();
                jobs.extend([None, Some(99)]);
                ring.queue(&jobs);
                let dep = AtomicI32::new(value);
                ring.jobs[0].dep = dep.as_ptr() as usize;
                ring.takes(&[(15, 2_500), (99, 10_000)]);
                // SAFETY: simulate the split lock hook moving the late heavy task to the front.
                unsafe { put_first(ring.words.as_mut_ptr(), ring.state.ring.len, 126, 15) };
                let (kind, took) = ring.take();
                let early = enabled && value < 0;
                assert_eq!(kind, Some(if early { 0 } else { 15 }));
                let took = took.unwrap();
                assert_eq!((took.prefix, took.ahead), (early, !early));
                assert_eq!(dep.load(Relaxed), value);
                assert_eq!(ring.state.prefix_changes.load(Relaxed), u64::from(early));
                assert_eq!(ring.state.ahead.load(Relaxed), if early { 3 } else { 4 });
            }
        }
    }

    #[test]
    fn split_picks_match_the_original_with_and_without_contexts() {
        let mut seed = 0x61fa_54d3u32;
        let mut random = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        let blocked = AtomicI32::new(0);
        let ready = AtomicI32::new(-1);
        let mut contexts = vec![vec![0usize; 0x2500]; 5];
        let mut seat = [0usize; 8];
        seat[5] = contexts[0].as_mut_ptr() as usize;
        let seat = seat.as_mut_ptr() as usize;
        let free = beside::tests::fake(0, contexts[1..].iter_mut().map(|c| c.as_mut_ptr() as usize).collect());
        let busy = beside::tests::fake(0, vec![]);
        for case in 0..4096 {
            let workers = 6 + random() % 3;
            let read = random() % MOST as u32;
            let mut ring = Ring::with_workers(read, true, true, workers);
            let b = if random() % 3 == 0 { busy } else { free };
            ring.state.beside = Some(b);
            ring.state.split_pick = Some(0);
            ring.state.feed = case % 2 == 0;
            ring.state.prefix_order = ring.state.feed;
            let n = 1 + random() as usize % MOST;
            let jobs = (0..n).map(|i| Some(i as u32)).chain(std::iter::repeat_n(None, (MOST - n).min(random() as usize % 4))).collect::<Vec<_>>();
            ring.queue(&jobs);
            for (i, task) in ring.jobs.iter_mut().enumerate() {
                ring.state.needs[i].store(random() % 5 < case as u32 % 6, Relaxed);
                ring.state.kinds[i].takes.store([0, LONG - 1, LONG, 3_200, 9_000][random() as usize % 5], Relaxed);
                task.dep = [0, blocked.as_ptr() as usize, ready.as_ptr() as usize][random() as usize % 3];
            }
            for _ in 0..case % 7 {
                // SAFETY: rotate only inside this wave.
                unsafe { put_first(ring.words.as_mut_ptr(), MOST, read as usize, random() as usize % n) };
            }
            let before = ring.words.clone();
            let ahead = random() % (ahead_limit(workers, true) + 1);
            let passed = random() % 4;
            let mut pick = |v2| {
                ring.words.copy_from_slice(&before);
                ring.state.order_v2 = v2;
                ring.state.ahead.store(ahead, Relaxed);
                ring.state.passed.store(passed, Relaxed);
                // SAFETY: one worker owns these test jobs, its seat and the ring.
                let result = unsafe { ring.state.take(ring.lock(), seat) };
                let took = match result {
                    Comes::Job(t) => Ok(t),
                    Comes::Rest => Err(false),
                    Comes::Later => Err(true),
                };
                let loans = b.free();
                unsafe { b.take_back(seat) };
                (took, loans, ring.words.clone())
            };
            assert_eq!(pick(false), pick(true), "case {case}");
        }
        assert_eq!((blocked.load(Relaxed), ready.load(Relaxed), free.free()), (0, -1, 4));
    }

    #[test]
    fn seven_split_workers_return_all_four_contexts_and_retire_in_order() {
        const JOBS: usize = 86;
        let mut contexts = vec![vec![0usize; 0x2500]; 4];
        let b = beside::tests::fake(0, contexts.iter_mut().map(|c| c.as_mut_ptr() as usize).collect());
        for v2 in [false, true] {
            let mut ring = Ring::with_workers(121, true, true, 7);
            ring.state.order_v2 = v2;
            ring.state.beside = Some(b);
            ring.state.split_pick = Some(0);
            ring.queue(&(0..JOBS as u32).map(Some).chain([None; 7]).collect::<Vec<_>>());
            for i in 0..JOBS {
                ring.state.needs[i].store(i % 3 != 0, Relaxed);
            }
            ring.takes(&[(1, 3_200), (11, 10_200), (14, 2_700), (69, 5_600), (78, 7_600)]);
            // SAFETY: the split scheduler moved several jobs before waking the workers.
            for i in [69, 78, 13, 4] {
                unsafe { put_first(ring.words.as_mut_ptr(), MOST, 121, i) };
            }
            let seen = [const { AtomicU32::new(0) }; JOBS];
            let (lock, start) = (Mutex::new(()), std::sync::Barrier::new(7));
            std::thread::scope(|scope| {
                for _ in 0..7 {
                    scope.spawn(|| {
                        let mut context = vec![0usize; 0x2500];
                        let mut seat = [0usize; 8];
                        seat[5] = context.as_mut_ptr() as usize;
                        let at = seat.as_mut_ptr() as usize;
                        let r = ring.state.ring;
                        start.wait();
                        loop {
                            let took = {
                                let _locked = lock.lock().unwrap();
                                // SAFETY: just this worker uses its seat, and the ring is locked.
                                let pick = unsafe {
                                    b.take_back(at);
                                    ring.state.take(ring.lock(), at)
                                };
                                let read = (ring.at(r.read_at) + 1) % MOST as u32;
                                ring.set(r.read_at, read);
                                ring.set(r.count_at, ring.at(r.count_at) - 1);
                                match pick {
                                    Comes::Rest => break,
                                    Comes::Later => panic!("each worker has a sleep token"),
                                    Comes::Job(t) => t,
                                }
                            };
                            assert_eq!(seat[6] != 0, took.kind % 3 != 0);
                            ring.state.record(took, || {
                                seen[took.kind].fetch_add(1, Relaxed);
                                std::thread::yield_now();
                            });
                            if took.speaks_for.is_none() {
                                // SAFETY: this compute job has just finished recording.
                                unsafe { b.nothing(took.kind as u32) };
                            }
                        }
                    });
                }
            });
            assert!(seen.iter().all(|n| n.load(Relaxed) == 1));
            assert_eq!((b.free(), ring.state.ahead.load(Relaxed), ring.state.passed.load(Relaxed)), (4, 0, 0));
            assert!(beside::tests::frame_ends(b, JOBS as u32));
        }
    }

    #[test]
    #[ignore = "optimized split queue picker microbenchmark"]
    fn bench_split_picker() {
        let mut contexts = vec![vec![0usize; 0x2500]; 5];
        let mut seat = [0usize; 8];
        seat[5] = contexts[0].as_mut_ptr() as usize;
        let seat = seat.as_mut_ptr() as usize;
        let b = beside::tests::fake(0, contexts[1..].iter_mut().map(|c| c.as_mut_ptr() as usize).collect());
        for jobs in [60, 86] {
            let mut ring = Ring::with_workers(121, true, true, 7);
            ring.state.beside = Some(b);
            ring.state.split_pick = Some(0);
            ring.queue(&(0..jobs).map(Some).chain([None; 7]).collect::<Vec<_>>());
            ring.takes(&[(1, 3_200), (11, 10_200), (14, 2_700), (25, 4_100), (65, 2_500), (69, 5_600), (78, 7_600)]);
            for i in 0..jobs as usize {
                ring.state.needs[i].store(i % 6 == 5 || matches!(i, 14 | 78), Relaxed);
            }
            let words = ring.words.clone();
            for (case, ahead, promoted, pops) in [
                ("fifo", 4, 0, 1), ("split draw", 0, 1, 1), ("split compute", 0, 11, 1), ("rank", 0, 0, 1), ("drain", 0, 11, jobs),
            ] {
                ring.words.copy_from_slice(&words);
                // SAFETY: one of this wave's jobs.
                unsafe { put_first(ring.words.as_mut_ptr(), MOST, 121, promoted) };
                let initial = ring.words.clone();
                let mut samples = [Vec::new(), Vec::new()];
                let repeats = 20_000 / pops;
                for round in 0..11 {
                    for v2 in [round % 2 == 0, round % 2 != 0] {
                        ring.state.order_v2 = v2;
                        let start = Instant::now();
                        for _ in 0..repeats {
                            ring.words.copy_from_slice(&initial);
                            for pop in 0..pops {
                                ring.state.ahead.store(ahead, Relaxed);
                                ring.state.passed.store(0, Relaxed);
                                // SAFETY: one worker with a private seat. Return each loan immediately.
                                unsafe {
                                    let pick = std::hint::black_box(ring.state.take(ring.lock(), seat));
                                    assert!(matches!(pick, Comes::Job(_)));
                                    b.take_back(seat);
                                }
                                ring.set(ring.state.ring.read_at, (122 + pop) % MOST as u32);
                                ring.set(ring.state.ring.count_at, jobs + 7 - pop - 1);
                            }
                        }
                        samples[v2 as usize].push(start.elapsed().as_nanos() / u128::from(repeats));
                    }
                }
                let [old, new] = samples.map(|mut times| {
                    times.sort_unstable();
                    times[times.len() / 2]
                });
                println!("{jobs} jobs, {case}: original {old} ns, v2 {new} ns for {pops} picks including reset");
            }
        }
    }

    #[test]
    fn split_heads_match_fifo_and_first_compute_even_at_the_maximum_number() {
        let mut waits = ready(&[100, 200, 300, 400]);
        for (w, n) in waits.iter_mut().zip([u32::MAX, 7, 9, 2]) {
            w.number = n;
        }
        for mask in 0..16 {
            for (i, w) in waits.iter_mut().enumerate() {
                w.needs = mask & (1 << i) != 0;
            }
            let h = split_heads(&waits);
            assert_eq!(h.oldest, 3);
            assert_eq!(h.compute, (0..4).filter(|&j| waits[j].needs).min_by_key(|&j| waits[j].number));
            for free in [false, true] {
                let expected = (0..4).filter(|&j| free || !waits[j].needs).min_by_key(|&j| waits[j].number);
                assert_eq!(lent_choice(&waits, 7, 4, free, true, false, Some(h), true, LONG), expected);
            }
        }
    }

    #[test]
    fn prefix_reserves_just_the_last_credit_and_keeps_context_and_dependency_rules() {
        let mut waits = ready(&[3_000, 300, 400]);
        for (w, n) in waits.iter_mut().zip([130, 103, 105]) {
            w.number = n;
        }
        let check = |waits: &[Waits], ahead, free, allowed| {
            prefix_pick(|i| waits[i], 0, split_heads(waits).oldest, 100, 7, ahead, free, |i| { assert_eq!(i, 1); allowed })
        };
        assert_eq!(check(&waits, 2, true, true), 0);
        assert_eq!(check(&waits, 3, true, false), 0);
        assert_eq!(check(&waits, 3, true, true), 1);
        waits[1].needs = true;
        assert_eq!(check(&waits, 3, false, true), 0);
        assert_eq!(check(&waits, 3, true, true), 1);
        waits[0].number = 113;
        assert_eq!(check(&waits, 3, true, true), 0, "an LPT pick within the prefix stands");
        waits[0].number = 130;
        waits[1].number = 114;
        waits[2].number = 115;
        assert_eq!(check(&waits, 3, true, true), 0, "the prefix is finite");
    }

    /// Simulate seven recording workers after the initial ready-heavy sort.
    /// Durations here are synthetic CPU service times. The model includes
    /// loan limits, no secondary dynamic hoists, no driver or GPU effects.
    #[test]
    fn prefix_scheduling_model() {
        const WORKERS: u32 = 7;
        const LOANS: u32 = 4;
        fn run(mut jobs: Vec<Waits>, enable: bool) -> (u32, u32, usize) {
            let mut active = Vec::new();
            let (mut now, mut prefix, mut last, mut changes) = (0, 0, 0, 0);
            while !jobs.is_empty() {
                active.retain(|&(done, _, _, _)| done > now);
                let count = |index| active.iter().filter(|&&(_, a, c, p)| [a, c, p][index]).count() as u32;
                let ahead = count(0);
                let free = count(1) < LOANS;
                let promote = ahead < ahead_limit(WORKERS, true);
                let heads = split_heads(&jobs);
                if active.len() < WORKERS as usize
                    && let Some(i) = lent_choice(&jobs, WORKERS, LOANS, free, count(2) + 1 < LOANS, promote, Some(heads), true, LONG)
                {
                    let pick = if enable && promote {
                        prefix_pick(|j| jobs[j], i, heads.oldest, 0, WORKERS, ahead, free, |j| jobs[j].ready)
                    } else { i };
                    changes += usize::from(i != pick);
                    let w = jobs.remove(pick);
                    let done = now + w.takes;
                    if w.number < 2 * WORKERS {
                        prefix = prefix.max(done);
                    }
                    last = last.max(done);
                    let out_of_order = jobs.iter().any(|o| o.number < w.number);
                    let passed = w.needs && jobs.iter().any(|o| o.number < w.number && o.needs);
                    active.push((done, out_of_order, w.needs, passed));
                    assert!(count_after(&active) <= LOANS);
                } else {
                    now = active.iter().map(|t| t.0).min().expect("a worker must be able to progress");
                }
            }
            (prefix, last, changes)
        }
        fn count_after(active: &[(u32, bool, bool, bool)]) -> u32 {
            active.iter().filter(|t| t.2).count() as u32
        }
        let mut seed = 0x321f_f285u32;
        let mut random = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed >> 8
        };
        const N: usize = 1024;
        let mut totals = [0usize; 5];
        for _ in 0..N {
            let mut wave: Vec<_> = (0..60 + random() % 16).map(|number| {
                let takes = 100 + random() % 680;
                Waits { takes, number, ready: true, needs: random() % 3 == 0 }
            }).collect();
            for _ in 0..7 {
                let i = random() as usize % wave.len();
                wave[i].takes = LONG + random() % 2_500;
            }
            for j in 0..6 {
                let Some(k) = (j..wave.len()).filter(|&k| wave[k].takes >= LONG).max_by_key(|&k| wave[k].takes) else { break };
                wave[j..=k].rotate_right(1);
            }
            let (a, b, _) = run(wave.clone(), false);
            let (c, d, changes) = run(wave, true);
            for (sum, us) in totals.iter_mut().zip([a as usize, b as usize, c as usize, d as usize, changes]) {
                *sum += us;
            }
        }
        let [a, b, c, d, changes] = totals;
        eprintln!("synthetic {N} waves: prefix {} -> {} us, whole {} -> {} us, {changes} changed picks", a / N, c / N, b / N, d / N);
        assert!(changes > 0);
        assert!(c < a);
        assert!(d * 100 < b * 103);
    }

    #[test]
    fn a_split_compute_head_cannot_take_the_oldest_jobs_last_loan() {
        let mut waits = ready(&[11_000, 100, 5_200]);
        // A split hoist moved a later compute job ahead of a draw and the first compute job.
        for (w, number) in waits.iter_mut().zip([2, 0, 1]) {
            w.number = number;
            w.needs = number != 0;
        }
        for tune in [false, true] {
            let pick = |free, passes, promote| lent_choice(&waits, 7, 4, free, passes, promote, Some(split_heads(&waits)), tune, LONG);
            assert_eq!(pick(true, true, true), Some(0));
            assert_eq!(pick(true, false, true), Some(2));
            assert_eq!(pick(true, true, false), Some(1));
            for passes in [false, true] {
                assert_eq!(pick(false, passes, true), Some(1));
                assert_eq!(pick(false, passes, false), Some(1));
                assert_eq!(lent_choice(&waits[..1], 7, 4, false, passes, true, Some(split_heads(&waits[..1])), tune, LONG), None);
            }
        }
    }

    #[test]
    fn tail_jobs_use_the_same_threshold_with_and_without_lending() {
        for invalid in [None, Some("0"), Some("-1"), Some("invalid"), Some("4294967296")] {
            assert_eq!(long_us(invalid, LONG), 1_500);
        }
        assert_eq!(long_us(Some(" 1750 "), LONG), 1_750);
        for tune in [false, true] {
            for (setting, first) in [(None, 14), (Some("3000"), 1)] {
                let long = long_us(setting, LONG);
                for us in [1_500, 2_000, 2_999] {
                    let mut ring = Ring::with_workers(127, true, tune, 5);
                    ring.state.long = long;
                    ring.queue(&[Some(1), Some(14), Some(3)]);
                    ring.takes(&[(1, 100), (14, us), (3, 200)]);
                    assert_eq!(ring.take().0, Some(first));
                    let waits = ready(&[100, us, 200]);
                    assert_eq!(lent_choice(&waits, 5, 3, true, true, true, None, tune, long), Some(usize::from(first == 14)));
                }
            }
        }
        for workers in 5..=8 {
            assert!(workers - ahead_limit(workers, true) >= 2);
        }
    }

    #[test]
    fn the_titles_own_five_keep_three_threads_in_order_unless_asked() {
        assert_eq!(usual(false, None, None), (true, 1_500));
        assert_eq!(usual(false, Some("0"), None), (false, 1_500));
        for unset in [None, Some(""), Some("0"), Some("off")] {
            assert_eq!(usual(true, unset, None), (false, 3_000));
        }
        assert_eq!(usual(true, Some("1"), None), (true, 1_500));
        assert_eq!(usual(true, None, Some("2000")), (false, 2_000));
        // However many long jobs wait, three of the five take the oldest.
        let (tune, long) = usual(true, None, None);
        let mut ring = Ring::with_workers(124, true, tune, 5);
        ring.state.long = long;
        ring.queue(&[Some(62), Some(65), Some(66), Some(25), Some(11), Some(78), Some(1), None]);
        ring.takes(&[(1, 11_800), (78, 11_700), (11, 11_600), (25, 11_500), (65, 100), (66, 100), (62, 100)]);
        let first: Vec<_> = (0..5).map(|_| ring.take().1.unwrap()).collect();
        assert_eq!(first.iter().map(|t| (t.kind, t.ahead)).collect::<Vec<_>>(), [(1, true), (78, true), (62, false), (65, false), (66, false)]);
        for workers in 6..=8 {
            assert!(workers - ahead_limit(workers, true) >= 3, "as many with the larger pools");
        }
    }

    #[test]
    fn tuning_is_independent_and_reserves_fifo_on_every_pool() {
        assert!(tune_enabled(None) && tune_enabled(Some("1")));
        for off in ["0", " No ", "OFF", "False"] {
            assert!(!tune_enabled(Some(off)));
        }
        for n in 0..=8 {
            assert_eq!(ahead_limit(n, false), n / 2);
            assert_eq!(ahead_limit(n, true), [0, 0, 1, 1, 2, 3, 3, 4, 4][n as usize]);
        }
        assert_eq!(ahead_limit(u32::MAX, true), 0);
        assert_eq!(priority(12), THREAD_PRIORITY_HIGHEST);
        assert_eq!(priority(13), THREAD_PRIORITY_TIME_CRITICAL);
        let mut off = Ring::with_workers(0, false, true, 5);
        off.queue(&[Some(10), Some(1)]);
        off.takes(&[(1, 11_800)]);
        assert_eq!(off.take().0, Some(10));
    }

    #[test]
    fn live_dependencies_beat_stale_predictions_without_consuming_a_signal() {
        for value in [-2, -1, 0, 1, 2] {
            let dep = AtomicI32::new(value);
            let mut ring = Ring::with_workers(126, true, true, 5);
            ring.queue(&[Some(10), Some(78), Some(11), Some(25), None, Some(1)]);
            ring.takes(&[(78, 6_200), (11, 5_800), (25, 5_200), (1, 11_800)]);
            ring.jobs[1].dep = dep.as_ptr() as usize;
            ring.state.kinds[11].ready.store(u32::MAX, Relaxed);
            assert_eq!(ring.take().0, Some(if value < 0 { 78 } else { 11 }));
            assert_eq!(dep.load(Relaxed), value);
            dep.store(-1, Release);
            assert_eq!(ring.take().0, Some(if value < 0 { 11 } else { 78 }));
            assert_eq!(ring.take().0, Some(25));
            assert_eq!(ring.take().0, Some(10));
            assert_eq!(ring.take(), (None, None));
            assert_eq!(ring.take().0, Some(1));
        }
    }

    #[test]
    fn a_busy_five_worker_wave_can_promote_a_third_job_and_still_drain_the_head() {
        for tune in [false, true] {
            let mut ring = Ring::with_workers(124, true, tune, 5);
            ring.queue(&[Some(62), Some(65), Some(25), Some(11), Some(78), Some(1), None]);
            ring.takes(&[(1, 11_800), (78, 6_200), (11, 5_800), (25, 5_200), (65, 3_800)]);
            let first: Vec<_> = (0..5).map(|_| ring.take().1.unwrap()).collect();
            let kinds: Vec<_> = first.iter().map(|t| t.kind).collect();
            if tune {
                assert_eq!(kinds, [1, 78, 11, 62, 65]);
                assert_eq!(ring.state.ahead.load(Relaxed), 3);
                assert!(first[3..].iter().all(|t| !t.ahead));
                ring.state.record(first[1], || ());
                assert_eq!(ring.state.ahead.load(Relaxed), 2);
                assert_eq!(ring.take().1, Some(Took { kind: 25, ahead: false, ..Took::default() }));
            } else {
                assert_eq!(kinds, [1, 78, 62, 65, 25]);
            }
        }
    }

    #[test]
    fn ready_cascade_can_pass_a_large_backlog_but_short_jobs_and_ties_keep_fifo() {
        let mut weights = vec![1_000; 55];
        weights.extend([5_200, 5_200]);
        assert_eq!(choice(&ready(&weights), 5, LONG), 0, "the old remaining-work test vetoes both");
        let pick = |weights: &[u32]| longest_ready(weights.iter().copied().enumerate(), LONG, |_| true);
        assert_eq!(pick(&weights), 55);
        assert_eq!(pick(&[100, LONG - 1]), 0);
        assert_eq!(pick(&[100, LONG]), 1);
        assert_eq!(pick(&[LONG, LONG]), 0);
        assert_eq!(pick(&[100, u32::MAX]), 1);
    }

    #[test]
    fn threads_get_the_longest_across_the_rings_end_and_never_one_of_the_next_frame() {
        for read in [0, 60, 124, 127] {
            let mut ring = Ring::new(read, true);
            ring.takes(&[(1, 10_000), (11, 7_000), (90, 400), (68, 700), (4, 3_100)]);
            ring.queue(&[Some(90), Some(68), Some(68), Some(11), Some(90), Some(1), Some(4), None, None, Some(1)]);
            let kinds: Vec<_> = (0..10).map(|_| ring.take()).collect();
            let took = |kind: usize, ahead| (Some(kind as u32), Some(Took { kind, ahead, ..Took::default() }));
            assert_eq!(
                kinds,
                [took(1, true), took(11, true), took(4, true), took(90, false), took(68, false), took(68, false), took(90, false), (None, None), (None, None), took(1, false)],
                "from {read}"
            );
            assert_eq!(ring.state.ahead.load(Relaxed), 3);
        }
        // Switched off, nothing moves.
        let mut ring = Ring::new(3, false);
        ring.takes(&[(1, 10_000)]);
        ring.queue(&[Some(90), Some(1)]);
        assert_eq!([ring.take().0, ring.take().0], [Some(90), Some(1)]);
    }

    #[test]
    fn half_of_the_threads_keep_the_order() {
        let mut ring = Ring::new(9, true);
        ring.takes(&[(1, 9_000), (2, 8_000), (3, 7_000), (4, 6_000), (5, 5_000), (90, 10)]);
        ring.queue(&[Some(90), Some(90), Some(5), Some(4), Some(3), Some(2), Some(1)]);
        let took: Vec<_> = (0..4).map(|_| ring.take().1.unwrap()).collect();
        assert_eq!(took.iter().map(|t| t.kind).collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert_eq!(ring.take().1, Some(Took { kind: 90, ahead: false, ..Took::default() }), "four of eight are ahead");
        // One of them is done.
        ring.state.record(took[2], || ());
        assert_eq!(ring.take().1, Some(Took { kind: 5, ahead: true, ..Took::default() }));
        assert_eq!(ring.take().1, Some(Took { kind: 90, ahead: false, ..Took::default() }));
    }

    /// Five threads and a frame of some eighty jobs, as in the reports of games that stood still for 30 seconds: a job far ahead of its turn has no
    /// pages kept for it, and would wait for the pool wherever it is when that runs empty.
    #[test]
    fn a_job_goes_ahead_only_with_the_pages_it_needs_until_it_can_wait() {
        const PAGES: usize = 0x28;
        let has = |ring: &Ring, job: usize| {
            // SAFETY: a job of ours.
            let word = unsafe { AtomicU32::from_ptr((std::ptr::from_ref(&*ring.jobs[job]) as usize + PAGES) as *mut u32) };
            word.load(Relaxed) & 0xFF
        };
        for tune in [false, true] {
            let mut ring = Ring::with_workers(124, true, tune, 5);
            ring.state.pages = Some(command_pages::tests::pages(44, 46));
            let left = |ring: &Ring| command_pages::tests::pool(ring.state.pages.as_ref().unwrap());
            ring.queue(&[Some(62), Some(65), Some(25), Some(11), Some(1), None]);
            ring.takes(&[(1, 11_800), (11, 9_800), (25, 5_200)]);
            let first = ring.take().1.unwrap();
            assert_eq!((first.kind, first.ahead, has(&ring, 4), left(&ring)), (1, true, 24, 20));
            // The pool has not as much for another one: that keeps its turn, and nothing of the pool.
            let second = ring.take().1.unwrap();
            assert_eq!((second, has(&ring, 3), left(&ring)), (Took { kind: 62, ..Took::default() }, 0, 20));
            assert_eq!(ring.state.ahead.load(Relaxed), 1);
            // The first is done, and took none of them: all but one are back.
            ring.state.record(first, || ());
            assert_eq!((has(&ring, 4), left(&ring), ring.state.ahead.load(Relaxed)), (1, 43, 0));
            let third = ring.take().1.unwrap();
            assert_eq!((third.kind, third.ahead, has(&ring, 3), left(&ring)), (11, true, 24, 19));
            assert_eq!([ring.take().0, ring.take().0, ring.take().0], [Some(65), Some(25), None]);
        }
    }

    #[test]
    fn with_lent_contexts_too_no_job_goes_ahead_without_pages() {
        let b = beside::tests::fake(0, vec![]);
        for split in [false, true] {
            for (pool, kind) in [(44, 25), (23, 10)] {
                let mut ring = Ring::with_workers(126, true, true, 7);
                ring.state.beside = Some(b);
                ring.state.split_pick = split.then_some(0);
                ring.state.pages = Some(command_pages::tests::pages(pool, 46));
                ring.queue(&[Some(10), Some(14), Some(25), None]);
                ring.takes(&[(10, 100), (14, 5_200), (25, 7_900)]);
                let took = ring.take().1.unwrap();
                assert_eq!((took.kind, took.ahead, took.lent.is_some()), (kind, pool == 44, pool == 44));
                assert_eq!(command_pages::tests::pool(ring.state.pages.as_ref().unwrap()), if pool == 44 { 20 } else { 23 });
            }
        }
    }

    #[test]
    fn command_page_lending_defaults_to_five_threads_and_honours_overrides() {
        // 5 private workers vs 6..8 lending workers and 8 sync workers (`expanded == true`).
        let cases = [
            (5u32, false, false, true),
            (6, true, false, false),
            (7, true, false, false),
            (8, true, false, false),
            (8, false, true, false),
        ];
        for (workers, has_beside, expanded, expected_five) in cases {
            let five = !has_beside && !expanded;
            assert_eq!(five, expected_five, "workers={workers}");
            for unset in [None, Some(""), Some("   ")] {
                assert_eq!(pages_lent(five, unset), expected_five, "workers={workers}, unset={unset:?}");
            }
            for on in ["1", " true ", "ON", "yes"] {
                assert!(pages_lent(five, Some(on)), "workers={workers}, on={on}");
            }
            for off in ["0", " No ", "OFF", "False"] {
                assert!(!pages_lent(five, Some(off)), "workers={workers}, off={off}");
            }
        }

        // On 7 threads (largest = 43, pool = 46 -> 22 pages per loan), default `pages_lent = false` lets all 4
        // ready long jobs promote without exhausting the 46-page pool that ranks 3..6 rely on in turn.
        let b = beside::tests::fake(0, vec![]);
        let mut default_seven = Ring::with_workers(120, true, true, 7);
        default_seven.state.beside = Some(b);
        if pages_lent(false, None) {
            default_seven.state.pages = Some(command_pages::tests::pages(46, 43));
        }
        default_seven.queue(&[Some(10), Some(12), Some(13), Some(25), Some(14), Some(78), Some(1), None]);
        default_seven.takes(&[(1, 11_800), (78, 9_000), (14, 5_200), (25, 4_300)]);
        let promoted: Vec<_> = (0..4).map(|_| default_seven.take().1.unwrap()).collect();
        assert_eq!(promoted.iter().map(|t| (t.kind, t.ahead, t.lent.is_some())).collect::<Vec<_>>(), [
            (1, true, false),
            (78, true, false),
            (14, true, false),
            (25, true, false),
        ]);
    }

    #[test]
    fn a_long_job_goes_before_others_only_while_it_is_recorded() {
        // SAFETY: the thread's own.
        let rank = || unsafe { GetThreadPriority(GetCurrentThread()) };
        let ring = Ring::new(0, true);
        ring.takes(&[(1, LONG), (2, LONG - 1)]);
        let own = rank();
        assert!(ring.state.record(Took { kind: 1, ahead: false, ..Took::default() }, rank) > own);
        assert_eq!(rank(), own);
        assert_eq!(ring.state.record(Took { kind: 2, ahead: false, ..Took::default() }, rank), own);
        let off = Ring::new(0, false);
        off.takes(&[(1, LONG)]);
        assert_eq!(off.state.record(Took { kind: 1, ahead: false, ..Took::default() }, rank), own);
    }

    #[test]
    fn the_log_says_what_ended_the_frames() {
        let ring = Ring::new(0, true);
        let s = &ring.state;
        assert_eq!(s.line(), None);
        for _ in 0..4 {
            s.begins();
            s.jobs.store(2, Relaxed);
            s.record(Took { kind: 200, ahead: false, ..Took::default() }, || ());
            s.record(Took { kind: 1, ahead: false, ..Took::default() }, || std::thread::sleep(std::time::Duration::from_millis(3)));
        }
        s.begins();
        let line = s.line().unwrap();
        assert!(line.starts_with("recording: 4 frames of 2 jobs; all done "), "{line}");
        assert!(line.contains("last done: lighting 100 %; the longest: lighting "), "{line}");
        assert_eq!(s.line(), None);
    }

    /// Frames counted by several threads while two others take lines: each is in one line, whole.
    #[test]
    fn every_frame_is_in_one_line_with_all_that_is_said_of_it() {
        const THREADS: usize = 4;
        const FRAMES: u32 = 20_000;
        // (Each thread's frames end after a time of its own, with a kind of its own.)
        const DONE: [(u32, usize); THREADS] = [(350, 3), (4_000, 40), (59_800, 598), (u32::MAX, 599)];
        let (tallies, over) = (Tallies::default(), AtomicUsize::new(0));
        let whole = |t: Tally| {
            assert_eq!((t.jobs, t.rest), (u64::from(t.frames) * 50, u64::from(t.frames) * 7));
            assert_eq!([t.done.iter().sum::<u32>(), t.last.iter().sum()], [t.frames; 2]);
            for (kind, (_, slot)) in DONE.into_iter().enumerate() {
                assert_eq!(t.done[slot], t.last[kind]);
            }
            t.frames
        };
        let taken: u32 = std::thread::scope(|scope| {
            let lines = [(); 2].map(|_| {
                scope.spawn(|| {
                    let mut frames = 0;
                    while over.load(Acquire) < THREADS {
                        frames += whole(tallies.take());
                    }
                    frames
                })
            });
            for (kind, (done, _)) in DONE.into_iter().enumerate() {
                let (tallies, over) = (&tallies, &over);
                scope.spawn(move || {
                    (0..FRAMES).for_each(|_| tallies.count(50, done, 7, kind, 0));
                    over.fetch_add(1, Release);
                });
            }
            lines.map(|l| l.join().unwrap()).iter().sum()
        });
        assert_eq!(taken + whole(tallies.take()), THREADS as u32 * FRAMES);
        assert_eq!(tallies.take().frames, 0);
    }

    #[test]
    fn a_frame_begins_while_a_line_is_taken() {
        let ring = Ring::new(0, true);
        let s = &ring.state;
        let line = s.tally.lines.lock().unwrap();
        for _ in 0..3 {
            s.begins();
            s.jobs.store(5, Relaxed);
            s.last.store(1_000 * 256 + 1, Relaxed);
        }
        drop(line);
        let t = s.tally.take();
        assert_eq!((t.frames, t.jobs, t.done[10], t.last[1]), (2, 10, 2, 2));
    }

    /// Workers that take jobs of one ring under the engine's lock and record them at once: every job once, never too many ahead of their turn, and every
    /// credit given back.
    #[test]
    fn workers_at_once_record_every_job_once_and_give_back_their_credits() {
        for tune in [false, true] {
            let mut ring = Ring::with_workers(120, true, tune, 6);
            ring.takes(&[(3, 9_000), (17, 6_000), (40, 2_000), (41, 2_000), (55, 7_000)]);
            ring.queue(&(0..60).map(Some).collect::<Vec<_>>());
            let (ring, engines) = (&ring, Mutex::new(()));
            let seen = [const { AtomicU32::new(0) }; 60];
            std::thread::scope(|scope| {
                for _ in 0..6 {
                    scope.spawn(|| loop {
                        let took = {
                            let _locked = engines.lock().unwrap();
                            if ring.at(ring.state.ring.count_at) == 0 {
                                break;
                            }
                            let (kind, took) = ring.take();
                            assert_eq!(kind, took.map(|t| t.kind as u32));
                            assert!(ring.state.ahead.load(Relaxed) <= ahead_limit(6, tune));
                            took.unwrap()
                        };
                        ring.state.record(took, || seen[took.kind].fetch_add(1, Relaxed));
                    });
                }
            });
            assert!(seen.iter().all(|n| n.load(Relaxed) == 1));
            assert_eq!(ring.state.ahead.load(Relaxed), 0);
        }
    }
}
