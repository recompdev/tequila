//! The engine's workers look a moment longer for the next job before they go to sleep.
//!
//! The engine cuts the work of a frame into thousands of small jobs (5,500 in the city, of 20 microseconds each), which the thirteen workers of its
//! two pools take out of queues. A worker that finds none goes to sleep at once, at an event of the system's, and whoever has a job for a pool wakes
//! as many as its jobs can keep busy, less those that are awake. On the console sleeping and waking are cheap. On a PC both together cost as much as
//! such a job or more, and half of it is paid by the thread that has the job, which is often the one a frame waits for.
//!
//! So a worker looks on for a moment ([`Look`]) before it sleeps. It counts as awake meanwhile, so nobody wakes another one for what it will find.
//! What follows is the engine's own again: it says that it sleeps, looks once more, and sleeps.
//!
//! `LARP_PC_JOB_LOOK=<microseconds>[x<workers>]` says for how long, and how many of them at the same time; `0` leaves it as the engine has it. Several
//! of these with commas between them take turns of [`TURN`] each, so that one run tells them apart. The log says what each of them did.
//! `LARP_PC_JOB_ADAPTIVE=1` keeps that budget for the first workers looking for a job. Once several are idle the rest may sleep after 15 us.
//!
//! How many look on is only counted when something asks for it, a limit of workers or adaptive polling. All of them write that count, and without
//! either nobody reads it. `LARP_PC_JOBS_OPT2=0` counts them always, as before.
//!
//! With the default look and futex, after 15 us with no queue progress one worker per pool keeps looking for the full 30 us.
//! Explicit polling settings take precedence. `LARP_PC_JOB_OPT=0` restores the original polls and wake scan.
use std::arch::x86_64::{_mm_pause, _rdtsc};
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// A call in the engine's code, and the function it is to.
struct Call {
    at: usize,
    is: [u8; 5],
    to: usize,
}

/// A worker asks its pool for a job.
const ASKS: Call = Call { at: 0x0221_C25C, is: [0xE8, 0x8F, 0x17, 0xB8, 0x02], to: 0x04D9_D9F0 };
/// It sleeps at its event.
const SLEEPS: Call = Call { at: 0x0221_C3BD, is: [0xE8, 0x0E, 0xC1, 0xF5, 0xFD], to: 0x0017_84D0 };
/// A pool wakes one of its workers.
const WAKES: Call = Call { at: 0x04DA_42B1, is: [0xE8, 0x7A, 0x16, 0x26, 0xFB], to: 0x0000_5930 };

/// The two pools that have more than one worker. They stand one behind the other, and each takes from the other when it has nothing itself.
const POOLS: usize = 0x071B_FD00;

/// The engine's functions behind those calls.
static TAKE: AtomicUsize = AtomicUsize::new(0);
static SLEEP: AtomicUsize = AtomicUsize::new(0);
static WAKE: AtomicUsize = AtomicUsize::new(0);

type Take = unsafe extern "system" fn(*const Pool) -> usize;

/// A pool of the engine's workers.
#[repr(C)]
struct Pool {
    workers: usize,
    queues: *const Queue,
    number: u32,
    count: u32,
    /// The last queue's number, which is also the one it takes from first.
    last: i32,
    /// What is not done yet, in sixteenths of what keeps a worker busy.
    _left: AtomicU32,
    /// Nought when the engine ends.
    runs: AtomicU32,
    _4: u32,
    /// Whose workers it wakes, too, when there is more than its own can do.
    _helped_by: *const Pool,
    /// Where its workers look when it has nothing.
    second: *const Pool,
    _8: usize,
}
const _: () = assert!(size_of::<Pool>() == 0x40);

/// One of its queues, a ring of 2,048 places.
#[repr(C)]
struct Queue {
    put: AtomicU32,
    taken: AtomicU32,
    _places: [AtomicU32; 0x1800],
}
const _: () = assert!(size_of::<Queue>() == 0x6008);

// Shutdown clears runs, joins the workers, closes their events and frees
// both arrays. Unlike a job, the watcher is not joined. A runs check alone
// cannot protect its borrowed slots. Stop sampling before teardown starts.
static WATCH_POOLS: Mutex<bool> = Mutex::new(false);

unsafe extern "C" fn before_pool_shutdown(_: *mut larp_loader::callhook::Regs) {
    *WATCH_POOLS.lock().unwrap_or_else(PoisonError::into_inner) = false;
}

/// # Safety
/// The verified retail image at `base` is mapped and has not started yet.
pub(super) unsafe fn enable_pool_watch(base: usize) {
    const SHUTDOWN: usize = 0x221_C3F0;
    // push rsi, rdi, rbx; sub rsp, 20h; mov dword ptr [rcx+20h], 0
    const ENTRY: [u8; 14] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0xC7, 0x41, 0x20, 0, 0, 0, 0];
    // SAFETY: whole position-independent instructions at the function entry.
    match unsafe { larp_loader::callhook::hook_entry(base + SHUTDOWN, &ENTRY, before_pool_shutdown) } {
        Ok(()) => *WATCH_POOLS.lock().unwrap_or_else(PoisonError::into_inner) = true,
        Err(error) => tracing::warn!(%error, "SysDependency: cannot guard pool lifetime, stall recovery disabled"),
    }
}

/// The two checks a second apart must see the same *published* ring
/// position. A reserved slot or a moving queue is no reason to wake anyone.
type Head = (usize, u32);

#[derive(Default)]
pub(super) struct FrameWatch {
    last: Option<(u64, u64)>,
    still: u32,
    heads: [Option<Head>; 2],
}

impl FrameWatch {
    /// Called once a second by the node watcher. The heartbeat still
    /// advances during long compiles and paging. Never write it here.
    pub(super) fn check(&mut self, frame: u64, heartbeat: Option<u64>) -> bool {
        let now = heartbeat.filter(|&beat| frame != 0 && beat != 0).map(|beat| (frame, beat));
        if now.is_none() || self.last != now {
            *self = Self { last: now, ..Self::default() };
            return false;
        }
        self.still = self.still.saturating_add(1);
        if let Some(state) = STATE.get() {
            self.check_pools(state, frame);
        }
        // Before the 30-second watchdog trap, even if no motion node is held.
        self.still == 15
    }

    fn check_pools(&mut self, state: &State, frame: u64) {
        let wait = super::futex::WaitKind::installed(state.base);
        let mut attempts = [None; 2];
        let Ok(enabled) = WATCH_POOLS.try_lock() else { return };
        if !*enabled {
            return;
        }
        // SAFETY: world startup has finished and the shutdown hook
        // waits for this guard before freeing either pool's arrays.
        let pools = unsafe { &*((state.base + POOLS) as *const [Pool; 2]) };
        self.sample(pools, |i, pool| {
            // SAFETY: sample checked the pool and its running flag.
            attempts[i] = Some(wait.map_or(0, |kind| unsafe { kind.wake_stalled(pool.workers, pool.count) }));
        });
        drop(enabled);
        for (i, attempt) in attempts.into_iter().enumerate() {
            if let Some(woken) = attempt && (self.still.is_power_of_two() || woken > 0) {
                tracing::warn!(frame, pool = i, ?wait, woken, "SysDependency: published work has not moved");
            }
        }
    }

    fn sample(&mut self, pools: &[Pool; 2], mut wake: impl FnMut(usize, &Pool)) {
        let live = |i: usize| {
            let p = &pools[i];
            p.runs.load(Acquire) != 0 && p.number as usize == i && p.workers != 0
                && (1..=64).contains(&p.count) && (0..16).contains(&p.last)
        };
        let stuck: [bool; 2] = std::array::from_fn(|i| {
            let head = if live(i) {
                pools[i].queues().iter().rev().find_map(|q| {
                    let at = std::ptr::from_ref(q) as usize;
                    // SAFETY: a queue belonging to a live frame pool.
                    unsafe { super::futex::published_head(at) }.map(|pos| (at, pos))
                })
            } else {
                None
            };
            let before = std::mem::replace(&mut self.heads[i], head);
            head.is_some() && head == before
        });
        for (i, pool) in pools.iter().enumerate() {
            // A saturated pool may need the other pool's helpers. Only
            // wake them if they actually take from the stranded queue.
            if live(i) && (stuck[i] || (stuck[1 - i] && std::ptr::eq(pool.second, &pools[1 - i]))) {
                wake(i, pool);
            }
        }
    }
}

impl Pool {
    fn queues(&self) -> &[Queue] {
        if self.queues.is_null() || self.last < 0 {
            return &[];
        }
        // SAFETY: the engine makes them with the pool, and they stay.
        unsafe { std::slice::from_raw_parts(self.queues, self.last as usize + 1) }
    }

    /// The frame pools are adjacent 0x40-byte objects. Select a separate
    /// cache line for each without changing the engine's pool layout.
    fn tail<'a>(&self, state: &'a State) -> &'a AtomicU32 {
        &state.tails[(std::ptr::from_ref(self) as usize / size_of::<Pool>()) % 2].0
    }

    /// (Only a look: the lines are everybody's until somebody puts something in.)
    fn has_some(&self, optimized: bool) -> bool {
        if !optimized {
            return self.queues().iter().any(|q| q.put.load(Relaxed) != q.taken.load(Relaxed));
        }
        // A producer can reserve a slot long before it publishes it. Check the
        // sequence only on a cursor mismatch, in the order the engine will pop.
        self.queues().iter().rev().any(|q| {
            let put = q.put.load(Relaxed);
            let pos = q.taken.load(Relaxed);
            put != pos && q._places[(pos & 0x7ff) as usize].load(Acquire) == pos.wrapping_add(1)
        })
    }
}

/// Taken positions only advance. Between two empty samples their sum changes
/// even if another worker took every job before we saw it. A reservation or
/// a raced sample conservatively keeps the full budget.
fn quiet_position(pool: &Pool, second: Option<&Pool>) -> Option<u32> {
    let mut total = 0u32;
    for from in [Some(pool), second].into_iter().flatten() {
        for q in from.queues() {
            let put = q.put.load(Relaxed);
            let taken = q.taken.load(Relaxed);
            if put != taken {
                return None;
            }
            total = total.wrapping_add(taken);
        }
    }
    Some(total)
}

pub(super) fn job_opt_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::enabled("LARP_PC_JOB_OPT"))
}

/// How long a worker looks on, and how many may at the same time.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    micros: u32,
    at_once: u32,
}

const OFF: Look = Look { micros: 0, at_once: ALL };
#[cfg(test)]
const USUAL: Look = Look { micros: 30, at_once: ALL };
const ALL: u32 = 64;
const SHORT_US: u32 = 15;

fn resolved_looks(asked: Option<&str>) -> (Vec<Look>, bool) {
    match asked {
        None => (vec![OFF], false),
        Some(raw) => match looks(raw) {
            Some(parsed) => (parsed, false),
            None => (vec![OFF], true),
        },
    }
}

/// The first workers to run out of work can pick up a new burst without a wake. On a smaller affinity mask leave more time for the threads
/// feeding them. The two pools already look in each other's queues, so they share this allowance.
fn full_looks(processors: usize) -> u32 {
    if processors <= 12 { 1 } else { 2 }
}

/// So many of them can take turns, and each has so long.
const MOST: usize = 4;
const TURN: Duration = Duration::from_secs(10);
/// Until the world is drawn, what is counted goes here.
const LOADING: usize = MOST;

/// As written in the variable.
fn looks(text: &str) -> Option<Vec<Look>> {
    let one = |text: &str| {
        let (micros, at_once) = text.trim().split_once('x').map_or((text.trim(), None), |(m, n)| (m, Some(n)));
        Some(Look { micros: micros.parse().ok().filter(|&m| m <= 1000)?, at_once: at_once.map_or(Some(ALL), |n| n.parse().ok())? })
    };
    text.split(',').map(one).collect::<Option<Vec<_>>>().filter(|all| all.len() <= MOST)
}

/// What a thread counts of its own.
#[derive(Clone, Copy)]
enum What {
    /// Jobs found while looking on, looks that found none, and how long both took (in ticks of the processor's clock, as all times here).
    Found,
    Nothing,
    Looked,
    /// Times asleep, and how long it took from the call that ended it until the worker was there.
    Slept,
    Late,
    /// Workers woken, and how long that held the caller up.
    Woke,
    Waking,
    /// Looks cut short because enough others were still looking.
    Short,
}
const WHATS: usize = What::Short as usize + 1;

/// Every thread has one of these, by turn: a count they shared would cost them more than what it counts.
#[repr(align(128))]
#[derive(Default)]
struct Counts([[AtomicU64; WHATS]; MOST + 1]);

static COUNTS: Mutex<Vec<&'static Counts>> = Mutex::new(Vec::new());
thread_local! {
    static MINE: &'static Counts = {
        let mine: &'static Counts = Box::leak(Box::default());
        COUNTS.lock().unwrap_or_else(PoisonError::into_inner).push(mine);
        mine
    };
}

impl Counts {
    /// (Nobody else writes here.)
    fn add(&self, turn: usize, what: What, n: u64) {
        let count = &self.0[turn][what as usize];
        count.store(count.load(Relaxed) + n, Relaxed);
    }
}

/// How long the frames of a turn took: how many there were for each tenth of a millisecond.
struct Frames {
    took: [AtomicU32; 2048],
    micros: AtomicU64,
    jobs: AtomicU64,
}

impl Frames {
    const fn new() -> Frames {
        Frames { took: [const { AtomicU32::new(0) }; 2048], micros: AtomicU64::new(0), jobs: AtomicU64::new(0) }
    }

    fn one(&self, took: Duration) {
        let micros = took.as_micros() as u64;
        self.took[(micros / 100).min(2047) as usize].fetch_add(1, Relaxed);
        self.micros.fetch_add(micros, Relaxed);
    }

    fn count(&self) -> u64 {
        self.took.iter().map(|n| u64::from(n.load(Relaxed))).sum()
    }

    /// So many of a thousand frames took no longer (milliseconds).
    fn no_longer(&self, of_thousand: u64) -> f32 {
        let wanted = (self.count() * of_thousand).div_ceil(1000);
        let mut seen = 0;
        let at = self.took.iter().position(|n| {
            seen += u64::from(n.load(Relaxed));
            seen >= wanted
        });
        at.map_or(0.0, |at| at as f32 / 10.0)
    }
}

static FRAMES: [Frames; MOST + 1] = [const { Frames::new() }; MOST + 1];

struct State {
    looks: Vec<Look>,
    /// How many keep the full polling budget. None for fixed polling.
    full: Option<u32>,
    /// Of the processor's clock, in a microsecond.
    ticks: u64,
    base: usize,
    /// Whose turn it is.
    now: AtomicUsize,
    /// Since when, and what had been taken out of each queue then.
    since: Mutex<(Instant, Vec<u32>)>,
    /// Count those that look on even if nothing asks how many there are (`LARP_PC_JOBS_OPT2=0`).
    always_counted: bool,
    /// How many look on just now, of those that are counted ([`State::counts_lookers`]).
    looking: Alone,
    optimized: bool,
    share_tail: bool,
    /// Only written after a quiet half-budget. The usual successful poll
    /// never has to update a shared count.
    tails: [Alone; 2],
}

/// (On a line of its own: all of the workers write it.)
#[repr(align(128))]
struct Alone(AtomicU32);

/// The frames so far.
static SHOWN: AtomicU64 = AtomicU64::new(0);

/// How many frames there were: it stands still when the engine does.
pub(super) fn frames() -> u64 {
    SHOWN.load(Relaxed)
}

/// Whether the world is being drawn, as opposed to loaded: the last frame was a moment ago.
pub(super) fn plays() -> bool {
    let last = LAST_SHOWN.load(Relaxed);
    last != 0 && now_millis().saturating_sub(last) < 2_000
}

/// When that was ([`now_millis`]).
static LAST_SHOWN: AtomicU64 = AtomicU64::new(0);

fn now_millis() -> u64 {
    // SAFETY: a plain question.
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
}

static STATE: OnceLock<State> = OnceLock::new();

fn ticks() -> u64 {
    // SAFETY: every processor of this kind has it.
    unsafe { _rdtsc() }
}

impl State {
    fn new(base: usize, looks: Vec<Look>) -> State {
        let (at, from) = (Instant::now(), ticks());
        while at.elapsed() < Duration::from_millis(2) {
            std::hint::spin_loop();
        }
        let ticks = (ticks() - from) as f64 / (at.elapsed().as_secs_f64() * 1e6);
        State {
            looks,
            full: None,
            ticks: ticks.max(1.0) as u64,
            base,
            now: AtomicUsize::new(LOADING),
            since: Mutex::new((at, Vec::new())),
            always_counted: false,
            looking: Alone(AtomicU32::new(0)),
            optimized: false,
            share_tail: false,
            tails: [const { Alone(AtomicU32::new(0)) }; 2],
        }
    }

    fn look(&self, turn: usize) -> Look {
        self.looks[if turn == LOADING { 0 } else { turn }]
    }

    fn budget(&self, micros: u32, ahead: u32) -> u32 {
        match self.full {
            Some(full) if ahead >= full && self.now.load(Relaxed) != LOADING => micros.min(SHORT_US),
            _ => micros,
        }
    }

    /// Whether anything depends on how many look on. ([`ALL`] is more than the two pools have workers.)
    fn counts_lookers(&self, look: Look) -> bool {
        self.always_counted || self.full.is_some() || look.at_once < ALL
    }

    /// What has been taken out of each queue of the two pools so far.
    fn taken(&self) -> Vec<u32> {
        if self.base == 0 {
            return Vec::new();
        }
        // SAFETY: the engine's own two pools (all noughts until it makes them).
        let pools = unsafe { std::slice::from_raw_parts((self.base + POOLS) as *const Pool, 2) };
        pools.iter().flat_map(|p| p.queues()).map(|q| q.taken.load(Relaxed)).collect()
    }

    /// Puts the jobs since the last time down to the turn that is on.
    fn settle(&self, since: &mut (Instant, Vec<u32>)) {
        let now = self.taken();
        if now.len() == since.1.len() {
            let jobs: u64 = now.iter().zip(&since.1).map(|(now, then)| u64::from(now.wrapping_sub(*then))).sum();
            FRAMES[self.now.load(Relaxed)].jobs.fetch_add(jobs, Relaxed);
        }
        since.1 = now;
    }

    /// A frame of the world's was shown.
    fn frame(&self, took: Duration) {
        let turn = self.now.load(Relaxed);
        if turn != LOADING {
            FRAMES[turn].one(took);
            if self.looks.len() == 1 {
                return;
            }
        }
        let mut since = self.since.lock().unwrap_or_else(PoisonError::into_inner);
        if turn == LOADING || since.0.elapsed() >= TURN {
            self.settle(&mut since);
            since.0 = Instant::now();
            self.now.store(if turn == LOADING { 0 } else { (turn + 1) % self.looks.len() }, Relaxed);
        }
    }

    fn line(&self, turn: usize, counts: &[&'static Counts]) -> Option<String> {
        let (look, f) = (self.look(turn), &FRAMES[turn]);
        let frames = f.count().max(u64::from(turn == LOADING));
        let of = |what: What| counts.iter().map(|c| c.0[turn][what as usize].load(Relaxed)).sum::<u64>();
        let each = |n: u64| n as f64 / frames as f64;
        let micros = |all: u64, n: u64| all as f64 / self.ticks as f64 / n.max(1) as f64;
        (frames > 0 && of(What::Slept) + of(What::Found) > 0).then(|| {
            let mut line = format!(
                "jobs: {} look on for {} us: {}each with {:.0} jobs; {:.0} found so, {:.0} looks for nothing, {:.2} ms of looking; {:.0} times asleep, up {:.1} us after \
                 the call; {:.0} calls of {:.1} us, {:.2} ms",
                if look.at_once >= ALL { "all".to_string() } else { look.at_once.to_string() },
                look.micros,
                if turn == LOADING {
                    "until the world was there, all of it as one frame, ".to_string()
                } else {
                    let (half, most, nearly) = (f.no_longer(500), f.no_longer(990), f.no_longer(999));
                    format!("{frames} frames of {:.2} ms, half within {half:.1}, 99 of 100 within {most:.1}, 999 of 1000 within {nearly:.1}, ", f.micros.load(Relaxed) as f64 / 1000.0 / frames as f64)
                },
                each(f.jobs.load(Relaxed)),
                each(of(What::Found)),
                each(of(What::Nothing)),
                micros(of(What::Looked), 1000 * frames),
                each(of(What::Slept)),
                micros(of(What::Late), of(What::Slept)),
                each(of(What::Woke)),
                micros(of(What::Waking), of(What::Woke)),
                micros(of(What::Waking), 1000 * frames),
            );
            if (self.full.is_some() || self.share_tail) && turn != LOADING {
                line.push_str(&format!(", {:.0} looks cut short at {SHORT_US} us", each(of(What::Short))));
            }
            line
        })
    }
}

/// A frame of the world's was shown, so long after the one before it.
pub(crate) fn frame(took: Duration) {
    SHOWN.fetch_add(1, Relaxed);
    LAST_SHOWN.store(now_millis(), Relaxed);
    super::draw_distance::frame();
    super::ultra::frame();
    super::jobpool::say_waits();
    super::view_guard::flipped();
    if let Some(state) = STATE.get() {
        state.frame(took);
    }
}

/// What the workers did, for the log.
pub(crate) fn lines() -> Vec<String> {
    let Some(state) = STATE.get() else { return Vec::new() };
    state.settle(&mut state.since.lock().unwrap_or_else(PoisonError::into_inner));
    let counts = COUNTS.lock().unwrap_or_else(PoisonError::into_inner);
    (0..state.looks.len()).chain([LOADING]).filter_map(|turn| state.line(turn, &counts)).collect()
}

/// In place of the engine's function where a worker asks its own pool.
unsafe extern "system" fn next(pool: *const Pool) -> usize {
    // SAFETY: the function this stands in for, and the pool it was called with.
    let (take, pool) = unsafe { (std::mem::transmute::<usize, Take>(TAKE.load(Relaxed)), &*pool) };
    // SAFETY: as above.
    let job = unsafe { take(pool) };
    // (A pool with one worker has work now and then: that one sleeps.)
    if job != 0 || pool.count <= 1 {
        return job;
    }
    match STATE.get() {
        Some(state) => {
            let turn = state.now.load(Relaxed);
            // SAFETY: as above.
            MINE.with(|mine| unsafe { look_on(state, state.look(turn), pool, take, |what, n| mine.add(turn, what, n)) })
        }
        None => job,
    }
}

/// There was nothing in `pool`: looks there and in its second one until there is something or the time is over (nought).
///
/// # Safety
/// `take` takes a job out of a pool.
unsafe fn look_on(state: &State, look: Look, pool: &Pool, take: Take, count: impl Fn(What, u64)) -> usize {
    /// Between two looks: about a tenth of a microsecond, in which the processor is the neighbour's.
    const PAUSES: u32 = 8;
    crate::render::busy::here(crate::render::busy::Role::Jobs);
    if look.micros == 0 {
        return 0;
    }
    let mut found = 0;
    let counted = state.counts_lookers(look);
    let ahead = if counted { state.looking.0.fetch_add(1, Relaxed) } else { 0 };
    if ahead < look.at_once {
        // SAFETY: the engine's own, or none.
        let second = unsafe { pool.second.as_ref() };
        let full = u64::from(look.micros) * state.ticks;
        // A zero first deadline samples progress only after the first miss.
        // In particular, an immediately available steal never pays for it.
        let mut most = if state.share_tail && state.now.load(Relaxed) != LOADING {
            0
        } else {
            u64::from(state.budget(look.micros, ahead)) * state.ticks
        };
        let begun = ticks();
        let mut quiet = None;
        let mut held = None;
        // next just tried every local priority. Give a ready steal its
        // first probe now, then restore local-first order for every retry.
        let mut local = (most != 0 || second.is_none()).then_some(pool);
        let gone = loop {
            for from in [local, second].into_iter().flatten() {
                if from.has_some(state.optimized) {
                    // SAFETY: by contract. (Somebody else may have been quicker.)
                    found = unsafe { take(from) };
                    if found != 0 {
                        break;
                    }
                }
            }
            local = Some(pool);
            let gone = ticks().saturating_sub(begun);
            if found != 0 || pool.runs.load(Relaxed) == 0 {
                break gone;
            }
            if gone >= most {
                if gone >= full {
                    break gone;
                }
                if most == 0 {
                    quiet = quiet_position(pool, second);
                    most = if quiet.is_some() { u64::from(SHORT_US) * state.ticks } else { full };
                    if quiet.is_none() {
                        continue; // A cursor moved. Check for a published job before pausing.
                    }
                } else if let Some(before) = quiet {
                    if quiet_position(pool, second) == Some(before) {
                        // A loser returns to the engine's normal recheck before
                        // sleep. Never change the worker's awake word here.
                        let tail = pool.tail(state);
                        if tail.load(Relaxed) != 0 || tail.compare_exchange(0, 1, Relaxed, Relaxed).is_err() {
                            count(What::Short, 1);
                            break gone;
                        }
                        held = Some(tail);
                    }
                    most = full;
                } else {
                    // Check once more at the adaptive deadline. Others may have found work.
                    let others = state.looking.0.load(Relaxed).saturating_sub(1);
                    if state.budget(look.micros, others) < look.micros {
                        count(What::Short, 1);
                        break gone;
                    }
                    most = full;
                }
            }
            for _ in 0..PAUSES {
                _mm_pause();
            }
        };
        if let Some(tail) = held {
            tail.store(0, Relaxed);
        }
        count(if found != 0 { What::Found } else { What::Nothing }, 1);
        count(What::Looked, gone);
    }
    if counted {
        state.looking.0.fetch_sub(1, Relaxed);
    }
    found
}

/// When the worker at an event was last woken. (Two events in the same place: a wrong time now and then in a log.)
static WOKEN: [AtomicU64; 1024] = [const { AtomicU64::new(0) }; 1024];

fn woken(event: usize) -> &'static AtomicU64 {
    &WOKEN[(event >> 2) % WOKEN.len()]
}

fn count(all: impl IntoIterator<Item = (What, u64)>) {
    if let Some(state) = STATE.get() {
        let turn = state.now.load(Relaxed);
        MINE.with(|mine| all.into_iter().for_each(|(what, n)| mine.add(turn, what, n)));
    }
}

/// A worker sleeps at `event`, and what it took.
pub(super) fn slept<R>(event: usize, sleep: impl FnOnce() -> R) -> R {
    let answer = sleep();
    let (now, called) = (ticks(), woken(event).swap(0, Relaxed));
    count([(What::Slept, 1), (What::Late, if called == 0 { 0 } else { now.saturating_sub(called) })]);
    answer
}

/// The worker at `event` is woken, and what it took.
pub(super) fn woke<R>(event: usize, wake: impl FnOnce() -> R) -> R {
    let begun = ticks();
    woken(event).store(begun, Relaxed);
    let answer = wake();
    count([(What::Woke, 1), (What::Waking, ticks().saturating_sub(begun))]);
    answer
}

/// The engine's own.
unsafe extern "system" fn sleep(event: usize) -> u32 {
    // SAFETY: the function this stands in for, with its argument.
    slept(event, || unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(usize) -> u32>(SLEEP.load(Relaxed))(event) })
}

/// The engine's own.
unsafe extern "system" fn wake(event: usize) -> i32 {
    // SAFETY: the function this stands in for, with its argument.
    woke(event, || unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(usize) -> i32>(WAKE.load(Relaxed))(event) })
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    let asked = std::env::var("LARP_PC_JOB_LOOK").ok();
    let (looks, invalid) = resolved_looks(asked.as_deref());
    if invalid && let Some(asked) = &asked {
        tracing::warn!("the engine: LARP_PC_JOB_LOOK={asked} says nothing: microseconds[xworkers], up to {MOST} of them");
    }
    tracing::info!("the engine: its workers look on before they sleep: {looks:?}");
    let mut state = State::new(base, looks);
    state.optimized = job_opt_enabled();
    state.always_counted = !super::enabled("LARP_PC_JOBS_OPT2");
    if state.looks.iter().any(|l| l.micros > SHORT_US)
        && std::env::var("LARP_PC_JOB_ADAPTIVE").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
    {
        let full = full_looks(super::placement::frame_threads());
        state.full = Some(full);
        tracing::info!("the engine: adaptive polling, {full} workers keep the full budget, others up to {SHORT_US} us while idle");
    }
    // (Or they sleep at a word of ours, and are woken there: then these two calls are not theirs any more.)
    let at_a_word = super::futex::install(crate::title::BUILD, base);
    state.share_tail = state.optimized && at_a_word && state.looks.iter().any(|l| l.micros > SHORT_US) && std::env::var_os("LARP_PC_JOB_ADAPTIVE").is_none();
    let polling_off = state.looks.iter().all(|l| l.micros == 0);
    tracing::info!(optimized = state.optimized, share_tail = state.share_tail, polling_off, "the engine: job polling and wakes (LARP_PC_JOB_OPT)");
    let _ = STATE.set(state);
    // Skip hooking QueuePop when spin polling is disabled (default 0 us or explicit LARP_PC_JOB_LOOK=0).
    if polling_off {
        return Ok(());
    }
    for (call, ours, engines) in [(&ASKS, next as *const () as usize, &TAKE), (&SLEEPS, sleep as *const () as usize, &SLEEP), (&WAKES, wake as *const () as usize, &WAKE)] {
        if at_a_word && call.at != ASKS.at {
            continue;
        }
        engines.store(base + call.to, Release);
        // SAFETY: by contract; the bytes are compared, and ours take and give what the engine's do.
        unsafe { larp_loader::call_site(base + call.at, &call.is, ours) }.map_err(|e| format!("the engine: its workers at +{:#x}: {e}", call.at))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_calls_go_where_it_says() {
        for call in [ASKS, SLEEPS, WAKES] {
            let away = i32::from_le_bytes(call.is[1..].try_into().unwrap());
            assert_eq!((call.is[0], (call.at + 5).wrapping_add_signed(away as isize)), (0xE8, call.to));
        }
    }

    #[test]
    fn how_long_and_how_many() {
        let look = |micros, at_once| Look { micros, at_once };
        assert_eq!(resolved_looks(None), (vec![OFF], false), "spin polling disabled by default");
        assert_eq!(resolved_looks(Some("0")), (vec![OFF], false));
        assert_eq!(resolved_looks(Some("30")), (vec![look(30, ALL)], false));
        assert_eq!(resolved_looks(Some("bad")), (vec![OFF], true));
        assert_eq!(looks("30"), Some(vec![look(30, ALL)]));
        assert_eq!(looks("50x4, 0,20x13"), Some(vec![look(50, 4), look(0, ALL), look(20, 13)]));
        for not in ["", "x4", "30x", "a", "30,", "1001", "1,2,3,4,5"] {
            assert_eq!(looks(not), None, "{not}");
        }
    }

    #[test]
    fn adaptive_polling_only_shortens_redundant_looks_in_play() {
        let mut state = State::new(0, vec![USUAL]);
        state.now.store(0, Relaxed);
        assert_eq!(state.budget(30, 12), 30, "fixed control");
        state.full = Some(full_looks(16));
        assert_eq!([0, 1, 2, 12, 1].map(|n| state.budget(30, n)), [30, 30, 15, 15, 30]);
        assert_eq!([0, 7, 15, 20, 100].map(|us| state.budget(us, 5)), [0, 7, 15, 15, 15]);
        state.full = Some(full_looks(12));
        assert_eq!([0, 1].map(|n| state.budget(30, n)), [30, 15]);
        state.now.store(LOADING, Relaxed);
        assert_eq!(state.budget(30, 12), 30);
    }

    #[test]
    fn shorter_looks_still_observe_the_worker_limit_and_the_other_pool() {
        let mut state = State::new(0, vec![USUAL]);
        state.full = Some(2);
        state.now.store(0, Relaxed);
        state.looking.0.store(3, Relaxed);
        let pools = pools([8, 5]);
        pools[1].queues()[2].put.store(1, Release);
        assert_eq!(look_for(&state, Look { micros: 30, at_once: 3 }, &pools[0]), (0, [0; WHATS]));
        assert_eq!(look_for(&state, USUAL, &pools[0]).0, 3000);
        // Leave a generous upper bound for a preempted test worker. The idle ones are still looking at the short deadline.
        let (job, counts) = look_for(&state, Look { micros: 2_000_000, at_once: 4 }, &pools[0]);
        assert_eq!((job, counts[What::Nothing as usize], counts[What::Short as usize]), (0, 1, 1));
        assert!(counts[What::Looked as usize] >= u64::from(SHORT_US) * state.ticks);
        assert_eq!(state.looking.0.load(Relaxed), 3);
    }

    /// Two pools as the engine has them, each the other's second.
    fn pools(counts: [u32; 2]) -> &'static [Pool; 2] {
        pools_with_slots(counts, [0, 0])
    }

    fn pools_with_slots(counts: [u32; 2], workers: [usize; 2]) -> &'static [Pool; 2] {
        let queues = || -> &'static [Queue] { Vec::leak((0..7).map(|_| Queue { put: AtomicU32::new(0), taken: AtomicU32::new(0), _places: [const { AtomicU32::new(0) }; 0x1800] }).collect()) };
        let all: &'static mut [Pool; 2] = Box::leak(Box::new(std::array::from_fn(|i| Pool {
            workers: workers[i],
            queues: queues().as_ptr(),
            number: i as u32,
            count: counts[i],
            last: 6,
            _left: AtomicU32::new(0),
            runs: AtomicU32::new(1),
            _4: 0,
            _helped_by: std::ptr::null(),
            second: std::ptr::null(),
            _8: 0,
        })));
        let first = &raw const all[0];
        all[0].second = &raw const all[1];
        all[1].second = first;
        all
    }

    #[test]
    #[ignore = "requires TEQUILA_TEST_PROGRAM, the shipped title executable"]
    fn retail_event_wait_and_shutdown_guard_match_the_program() {
        use super::super::futex::WaitKind;
        let laid = super::super::program_tests::lay_out();
        assert!(matches!(WaitKind::installed(laid.base), Some(WaitKind::Event)));
        // SAFETY: the test's mapped image, not running.
        unsafe { enable_pool_watch(laid.base) };
        let guard = WATCH_POOLS.lock().unwrap();
        assert!(*guard);
        let shutdown = std::thread::spawn(|| unsafe { before_pool_shutdown(std::ptr::null_mut()) });
        drop(guard);
        shutdown.join().unwrap();
        assert!(!*WATCH_POOLS.lock().unwrap());
    }

    #[test]
    fn stalled_head_requires_publication_and_no_progress_in_either_clock() {
        let mut watch = FrameWatch::default();
        let pools = pools_with_slots([1, 1], [1, 2]);
        let q = &pools[0].queues()[3];
        let sample = |watch: &mut FrameWatch| {
            let mut called = Vec::new();
            watch.sample(pools, |i, _| called.push(i));
            called
        };
        assert!(!watch.check(17, Some(1)));
        q.put.store(1, Release);
        for _ in 0..3 {
            assert!(sample(&mut watch).is_empty(), "reservation only");
        }
        q._places[0].store(1, Release);
        assert!(sample(&mut watch).is_empty());
        assert!(!watch.check(17, Some(2)));
        assert!(sample(&mut watch).is_empty(), "heartbeat moved");
        assert!(!watch.check(18, Some(2)));
        assert!(sample(&mut watch).is_empty(), "frame moved");
        q.taken.store(1, Release);
        q.put.store(2, Release);
        q._places[1].store(2, Release);
        assert!(sample(&mut watch).is_empty(), "consumer moved");
        assert_eq!(sample(&mut watch), [0, 1], "own and linked helpers");
        pools[1].runs.store(0, Release);
        assert_eq!(sample(&mut watch), [0]);
        q.taken.store(2, Release);
        assert!(sample(&mut watch).is_empty());
    }

    #[test]
    fn stack_capture_is_once_per_stall_and_never_during_startup() {
        let mut watch = FrameWatch::default();
        for (frame, beat) in [(0, Some(5)), (1, Some(0)), (2, None)] {
            assert!((0..40).all(|_| !watch.check(frame, beat)));
        }
        for frame in [3, 4] {
            for seconds in 0..40 {
                assert_eq!(watch.check(frame, Some(12)), seconds == 15);
            }
        }
    }

    /// As the engine's, but a job is the number of its queue and how many there were before it.
    unsafe extern "system" fn take(pool: *const Pool) -> usize {
        for (number, q) in unsafe { &*pool }.queues().iter().enumerate().rev() {
            let one = q.taken.try_update(AcqRel, Acquire, |taken| (taken != q.put.load(Acquire)).then(|| taken + 1));
            if let Ok(before) = one {
                return (number + 1) * 1000 + before as usize;
            }
        }
        0
    }

    fn look_for(state: &State, look: Look, pool: &Pool) -> (usize, [u64; WHATS]) {
        let counted = [const { std::cell::Cell::new(0) }; WHATS];
        let job = unsafe { look_on(state, look, pool, take, |what, n| counted[what as usize].set(counted[what as usize].get() + n)) };
        (job, counted.map(|n| n.get()))
    }

    #[test]
    fn poll_skips_reservations_and_steals_only_published_heads() {
        let mut state = State::new(0, vec![USUAL]);
        state.optimized = true;
        state.share_tail = true;
        state.now.store(0, Relaxed);
        let pair = pools([8, 5]);
        let local = &pair[0].queues()[6];
        let linked = &pair[1].queues()[3];
        local.put.store(1, Relaxed);
        assert!(pair[0].has_some(false));
        assert!(!pair[0].has_some(true));
        linked.put.store(1, Relaxed);
        linked._places[0].store(1, Release);
        assert_eq!(look_for(&state, USUAL, &pair[0]).0, 4000);
        assert_eq!(local.taken.load(Relaxed), 0);
        local._places[0].store(1, Release);
        assert_eq!(look_for(&state, Look { micros: 2_000_000, ..USUAL }, &pair[0]).0, 7000);

        // The last queue slot and the u32 sequence both wrap.
        local.taken.store(u32::MAX, Relaxed);
        local.put.store(0, Relaxed);
        local._places[2047].store(u32::MAX, Relaxed);
        assert!(!pair[0].has_some(true));
        local._places[2047].store(0, Release);
        assert!(pair[0].has_some(true));
    }

    #[test]
    fn quiet_samples_notice_progress_in_either_pool_and_reservations() {
        let pair = pools([8, 5]);
        let position = || quiet_position(&pair[0], Some(&pair[1]));
        assert_eq!(position(), Some(0));
        for (i, pool) in pair.iter().enumerate() {
            let q = &pool.queues()[i];
            q.put.store(1, Relaxed);
            assert_eq!(position(), None);
            q.taken.store(1, Relaxed);
            assert_eq!(position(), Some(i as u32 + 1));
        }
    }

    #[test]
    fn quiet_tails_are_separate_and_only_shared_in_play() {
        let mut state = State::new(0, vec![USUAL]);
        state.optimized = true;
        state.share_tail = true;
        let pair = pools([8, 5]);
        let tail = pair[0].tail(&state);
        assert!(tail.as_ptr().addr().abs_diff(pair[1].tail(&state).as_ptr().addr()) >= 128);
        tail.store(1, Relaxed);
        let short = |pool: &Pool, look| look_for(&state, look, pool).1[What::Short as usize];
        assert_eq!(short(&pair[0], USUAL), 0, "loading");
        state.now.store(0, Relaxed);
        // A generous full budget keeps preemption from hiding the early exit.
        assert_eq!(short(&pair[0], Look { micros: 2_000_000, ..USUAL }), 1);
        assert_eq!(tail.load(Relaxed), 1, "another worker owns the tail");
        assert_eq!(short(&pair[1], USUAL), 0);
        assert_eq!(pair[1].tail(&state).load(Relaxed), 0, "released on timeout");
        assert_eq!(state.looking.0.load(Relaxed), 0);
    }

    #[test]
    fn a_tail_worker_can_take_late_work_and_releases_its_place() {
        let mut state = State::new(0, vec![USUAL]);
        state.optimized = true;
        state.share_tail = true;
        state.now.store(0, Relaxed);
        for from in [0, 1] {
            let pair = pools([8, 5]);
            let tail = pair[0].tail(&state);
            let (job, _) = std::thread::scope(|s| {
                let (state, at) = (&state, std::ptr::from_ref(&pair[0]) as usize);
                // SAFETY: static pools and atomic queue words, as in look_for below.
                let worker = s.spawn(move || look_for(state, Look { micros: 2_000_000, ..USUAL }, unsafe { &*(at as *const Pool) }));
                while tail.load(Relaxed) == 0 && !worker.is_finished() {
                    std::thread::yield_now();
                }
                let q = &pair[from].queues()[5];
                q.put.store(1, Relaxed);
                q._places[0].store(1, Release);
                worker.join().unwrap()
            });
            assert_eq!(job, 6000);
            assert_eq!(tail.load(Relaxed), 0);
        }
    }

    #[test]
    fn what_comes_while_it_looks_is_found_in_either_pool() {
        let state = State::new(0, vec![USUAL]);
        let long = Look { micros: 2_000_000, at_once: 1 };
        for from in [0, 1] {
            let pools = pools([8, 5]);
            let (job, counted) = std::thread::scope(|s| {
                let (state, at) = (&state, &raw const pools[0] as usize);
                let looks = s.spawn(move || look_for(state, long, unsafe { &*(at as *const Pool) }));
                while state.looking.0.load(Relaxed) == 0 {
                    std::thread::yield_now();
                }
                // One in the third queue and one in the fifth, which goes first.
                pools[from].queues()[4].put.fetch_add(1, Release);
                looks.join().unwrap()
            });
            assert_eq!((job, counted[What::Found as usize], counted[What::Nothing as usize]), (5000, 1, 0));
            assert!(counted[What::Looked as usize] < u64::from(long.micros) * state.ticks);
            assert_eq!(state.looking.0.load(Relaxed), 0);
        }
    }

    #[test]
    fn it_ends_when_its_time_is_over_or_the_engine_ends() {
        let (state, pools) = (State::new(0, vec![USUAL]), pools([8, 5]));
        let begun = Instant::now();
        let (job, counted) = look_for(&state, Look { micros: 3000, at_once: 1 }, &pools[1]);
        assert_eq!((job, counted[0], counted[1]), (0, 0, 1));
        assert!(begun.elapsed() >= Duration::from_micros(2900) && counted[2] >= 3000 * state.ticks);

        pools[1].runs.store(0, Relaxed);
        let begun = Instant::now();
        assert_eq!(look_for(&state, Look { micros: 60_000_000, at_once: 1 }, &pools[1]).0, 0);
        assert!(begun.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn only_so_many_look_on_at_the_same_time() {
        let (state, pools) = (State::new(0, vec![USUAL]), pools([8, 5]));
        pools[0].queues()[2].put.store(1, Relaxed);
        state.looking.0.store(4, Relaxed);
        assert_eq!(look_for(&state, Look { micros: 100, at_once: 4 }, &pools[0]), (0, [0; WHATS]));
        assert_eq!(look_for(&state, Look { micros: 0, at_once: ALL }, &pools[0]), (0, [0; WHATS]));
        assert_eq!(state.looking.0.load(Relaxed), 4);
        assert_eq!(look_for(&state, Look { micros: 100, at_once: 5 }, &pools[0]).0, 3000);
    }

    #[test]
    fn who_looks_on_is_counted_only_where_it_matters() {
        let mut state = State::new(0, vec![USUAL]);
        let limited = Look { micros: 30, at_once: 4 };
        assert_eq!([USUAL, limited].map(|l| state.counts_lookers(l)), [false, true]);
        state.full = Some(2);
        assert!(state.counts_lookers(USUAL), "adaptive polling reads the count");
        (state.full, state.always_counted) = (None, true);
        assert!(state.counts_lookers(USUAL), "LARP_PC_JOBS_OPT2=0");

        // The job and what is counted for the log are the same either way, and the count comes out even.
        for always_counted in [false, true] {
            state.always_counted = always_counted;
            let pools = pools([8, 5]);
            pools[1].queues()[2].put.store(1, Relaxed);
            let (job, counts) = look_for(&state, USUAL, &pools[0]);
            assert_eq!((job, counts[What::Found as usize], counts[What::Nothing as usize]), (3000, 1, 0));
            let (job, counts) = look_for(&state, USUAL, &pools[0]);
            assert_eq!((job, counts[What::Found as usize], counts[What::Nothing as usize]), (0, 0, 1));
            assert!(counts[What::Looked as usize] >= u64::from(USUAL.micros) * state.ticks);
            assert_eq!(state.looking.0.load(Relaxed), 0);
        }
    }

    #[test]
    #[ignore = "measurement: run in an optimized test build with --nocapture"]
    fn job_poll_cost() {
        use std::hint::black_box;
        let pair = pools([8, 5]);
        let pool = &pair[0];
        let mut state = State::new(0, vec![USUAL]);
        state.now.store(0, Relaxed);
        state.optimized = job_opt_enabled();
        state.share_tail = state.optimized;
        let run = |workers: usize| {
            let start = std::sync::Barrier::new(workers);
            let at = std::ptr::from_ref(pool) as usize;
            let worker = || {
                // SAFETY: both pools are static, with only atomic cursors accessed concurrently.
                let pool = unsafe { &*(at as *const Pool) };
                start.wait();
                let mut times = Vec::with_capacity(3000);
                let mut short = 0;
                for _ in 0..3000 {
                    let (job, counts) = look_for(&state, USUAL, pool);
                    assert_eq!(job, 0);
                    times.push(counts[What::Looked as usize]);
                    short += counts[What::Short as usize];
                }
                (times, short)
            };
            let mut all = Vec::new();
            let mut short = 0;
            std::thread::scope(|s| {
                let threads: Vec<_> = (0..workers).map(|_| s.spawn(worker)).collect();
                for t in threads {
                    let (times, n) = t.join().unwrap();
                    all.extend(times);
                    short += n;
                }
            });
            all.sort_unstable();
            println!("empty workers={workers} median={} ns, short={short}/{}", all[all.len() / 2] * 1000 / state.ticks, all.len());
        };
        run(1);
        run(6);
        let q = &pair[1].queues()[6];
        let mut samples = [0; 9];
        for sample in &mut samples {
            let start = Instant::now();
            for _ in 0..100_000 {
                q.taken.store(0, Relaxed);
                q.put.store(1, Relaxed);
                q._places[0].store(1, Release);
                assert_eq!(look_for(black_box(&state), USUAL, black_box(pool)).0, 7000);
            }
            *sample = start.elapsed().as_nanos();
        }
        samples.sort_unstable();
        println!("opt={} linked steal including publish/reset {:.2} ns", state.optimized, samples[4] as f64 / 100_000.0);
    }

    #[test]
    fn frames_are_told_apart_by_how_long_they_took() {
        let f = Frames::new();
        (0..980).for_each(|_| f.one(Duration::from_micros(16_640)));
        (0..15).for_each(|_| f.one(Duration::from_micros(25_000)));
        (0..5).for_each(|_| f.one(Duration::from_secs(1)));
        assert_eq!((f.count(), f.no_longer(500), f.no_longer(990), f.no_longer(999)), (1000, 16.6, 25.0, 204.7));
    }

    #[test]
    fn several_take_turns_once_the_world_is_there() {
        let state = State::new(0, vec![USUAL, Look { micros: 0, at_once: ALL }]);
        assert_eq!((state.now.load(Relaxed), state.look(LOADING)), (LOADING, USUAL));
        state.frame(Duration::from_millis(16));
        assert_eq!(state.now.load(Relaxed), 0);
        state.frame(Duration::from_millis(16));
        assert_eq!(state.now.load(Relaxed), 0);
        for turn in [1, 0, 1] {
            state.since.lock().unwrap().0 = Instant::now() - TURN;
            state.frame(Duration::from_millis(16));
            assert_eq!(state.now.load(Relaxed), turn);
        }
    }
}
