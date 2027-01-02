//! When the engine's frames begin and its pictures may be shown (`docs/PC_RENDER.md`, "Pace").
//!
//! The engine tells its device how long a frame is to be and then waits for events: the beginning of the next frame, which it only looks at and
//! goes on without, and the turn of the screen's picture, for which it does wait before each present. That holds it to its rate. Here one clock
//! stands for all of them. It ticks once in the length of a frame, counted from its start, so that being late once does not add up; and an event
//! happens once a tick, so no two waits for the same one end on one tick.
//!
//! After a picture that came late, though, the next one is not due at the old tick, which may be a moment away: a long frame would have a very short one
//! behind it, and that is a second jolt. Its ticks are counted from the late one on (`LARP_FLIP_REBASE`; 0: from the start for good). From Tequila's
//! `crates/larp-gpu/src/frame.rs` (GPL-3.0-or-later), as is how long a thread stays awake at the end of a wait (`LARP_ADAPTIVE_SPIN`).
//!
//! `LARP_PC_PACE_OPT2=0` takes back what keeps the waits even beyond that: a picture only a little late keeps the ticks as they are ([`grace`]), another
//! length of frames counts from the last picture and not from the moment it is noticed ([`Clock::retime`]), a wait ends when it was to end as it was
//! reckoned, the hold of a tick learns how late Windows wakes it ([`hold_to`]), Windows is asked for the screen's rate beside the presents
//! ([`super::vblanks`]), and the log's many lines are spread over as many frames ([`super::hooks`]).
//!
//! A picture that waits for its turn was made of input read before that wait. So where a limit holds the pictures the next ticks begin later by what they
//! wait, before the game reads its input ([`before_input`]), and only a little is left for the turn itself. `LARP_PC_PREINPUT_PACE=0`: all of it is waited
//! there, as before. That a limit holds a frame at its start is from EngineHook's `frame/start` (GPL-3.0-or-later), and that nothing is waited for where
//! the card or the processor is the limit from the `present/lead.rs` of EngineHook-Revamped.
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
use windows_sys::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, INFINITE, SYNCHRONIZATION_SYNCHRONIZE, SetWaitableTimerEx, TIMER_MODIFY_STATE, WaitForSingleObject,
};

/// What a wait of the engine's is for: that one counts its frames.
const FRAME: u32 = 0;
const FLIP: u32 = 2;
/// The engine begins its frame although the wait's time was up.
const BEGINS_ANYWAY: u32 = 2;
/// The shortest frame the engine asks for.
const SIXTIETH: Duration = Duration::from_micros(16_667);
/// The length it begins with.
const THIRTIETH: Duration = Duration::from_micros(33_333);
/// Windows wakes a thread somewhat late: the end of a wait is not slept. So much of it at first, then as much as it was late lately, between these two.
const AWAKE: Duration = Duration::from_micros(1500);
const LEAST: Duration = Duration::from_micros(500);
const HIRES_LEAST: Duration = Duration::from_micros(200);
const MOST: Duration = Duration::from_millis(2);
/// While more than this is left of a wait, it is looked every so often whether the player is back ([`super::idle`]).
const LONG: Duration = Duration::from_millis(40);
const LOOK: Duration = Duration::from_millis(8);

/// How long a frame is when the engine asks for `asked` and the player wants at most `cap` of them a second. The engine's own settings end at 60,
/// so what is as short as that is as short as the player likes; what it wants longer (a film of 30 pictures a second) stays so.
fn length(asked: Duration, cap: Option<u32>) -> Duration {
    match cap.filter(|&c| c > 0).map(|c| Duration::from_secs(1) / c) {
        Some(least) if asked > SIXTIETH => asked.max(least),
        Some(least) => least,
        None => asked,
    }
}

// LMB v0.9.0 larp-gpu/frame.rs and overlay/ingame.rs (GPL-3.0-or-later).
/// What the engine asks for, on the map and in its pause menu. There it can go back to the thirtieth of a second it began with, whatever the player
/// chose since, and stays at it until he changes the limit once more. No film plays there, so who wants more than 30 gets it. (`LARP_PC_MAP_FPS_FIX=0`:
/// the engine's word counts there too.) `still`: whether the map or that menu is open; only asked where it matters.
fn on_the_map(asked: Duration, cap: Option<u32>, still: impl FnOnce() -> bool) -> Duration {
    let begins_with = asked.abs_diff(THIRTIETH) <= Duration::from_micros(2);
    if begins_with && cap.is_some_and(|cap| cap > 30) && still() { SIXTIETH } else { asked }
}

/// [`length`], by what [`on_the_map`] leaves of the request. The first time that is another one the log says so.
fn wanted(asked: Duration, cap: Option<u32>) -> Duration {
    static SAID: AtomicBool = AtomicBool::new(false);
    let taken = on_the_map(asked, cap, still);
    if taken != asked && !SAID.swap(true, Relaxed) {
        tracing::info!("pace: the engine asks for a frame every {asked:?} on the map or in its menu; the player's limit counts there");
    }
    length(taken, cap)
}

fn still() -> bool {
    super::frames::map_fix() && tequila_input::paused() && !tequila_input::photo_mode()
}

fn parse_loading_cap(raw: Option<&str>) -> Duration {
    match raw.and_then(|s| s.trim().parse::<u32>().ok()) {
        Some(0) => Duration::ZERO,
        Some(fps @ 1..=1000) => Duration::from_micros(u64::from((1_000_000 + fps / 2) / fps)),
        _ => SIXTIETH,
    }
}

fn benchmark(key: &str) -> bool {
    matches!(key, "LARP_BENCHMARK" | "LARP_INPUT_SCRIPT") || key.starts_with("LARP_BENCH_") && key != "LARP_BENCH_ROUTE"
}

fn loading_cap() -> Duration {
    static CAP: OnceLock<Duration> = OnceLock::new();
    let cap = *CAP.get_or_init(|| {
        if std::env::vars_os().any(|(key, _)| key.to_str().is_some_and(benchmark)) {
            return Duration::ZERO;
        }
        parse_loading_cap(std::env::var("LARP_LOADING_FPS").ok().as_deref())
    });
    if !cap.is_zero() && tequila_input::on_loading_screen() { cap } else { Duration::ZERO }
}

fn scheduled(frame: Duration, loading: Duration, pace: impl FnOnce(Duration) -> Duration) -> Duration {
    // Vblank alignment can shorten an interval. Keep the cap on both sides.
    pace(frame.max(loading)).max(loading)
}

/// A switch that is on unless it says otherwise.
pub(super) fn on(name: &str) -> bool {
    !std::env::var(name).is_ok_and(|v| ["0", "off", "false", "no"].iter().any(|o| v.trim().eq_ignore_ascii_case(o)))
}

/// `LARP_PC_PACE_OPT2`: see the module.
pub(super) fn opt2() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| on("LARP_PC_PACE_OPT2"))
}

/// A picture no later than this behind its tick leaves the ticks where they are: the next one is that much nearer to it, which nobody sees, and the
/// rate stays what was asked for. (Were each such one to begin a new count, the time it was late would be waited for once more.)
fn grace(every: Duration) -> Duration {
    (every / 8).min(MOST)
}

/// `LARP_SMOOTH_FRAME_PACING=1`: a picture behind a late one keeps three quarters of a frame's distance from it. (Off by itself, as in Tequila: it
/// made the times of frames worse.)
fn smooth() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_SMOOTH_FRAME_PACING").is_ok_and(|v| v == "1"))
}

/// Reflex's tick hold estimates GPU headroom. It cannot see the queue of frames
/// waiting for the engine's flip clock while the GPU is idle. Report sustained
/// waits without changing the clock, the base FPS cap or the driver's limit.
static CAPPED: AtomicBool = AtomicBool::new(false);

pub(super) fn capped() -> bool {
    CAPPED.load(Relaxed)
}

#[derive(Default)]
struct FlipWaits {
    every: Duration,
    recent: u16,
    capped: bool,
}

impl FlipWaits {
    fn observe(&mut self, every: Duration, left: Duration, loading: bool) -> bool {
        if self.every != every || loading {
            *self = Self { every, ..Self::default() };
        }
        if !loading {
            // Require substantial slack to hand off. Reflex may then use most
            // of that slack before input, so stay with it while flips are on time.
            // Require 12 of 16 samples in either direction to ignore isolated hitches.
            let held = !left.is_zero() && (self.capped || left >= every / 4);
            self.recent = (self.recent << 1) | u16::from(held);
            match self.recent.count_ones() {
                12.. => self.capped = true,
                ..=4 => self.capped = false,
                _ => {}
            }
        }
        self.capped
    }
}

struct Clock {
    flips: FlipWaits,
    asked: Duration,
    /// The length of a frame now, and for each event since when it is counted, and the tick that was then.
    every: Duration,
    since: [Instant; 3],
    first: [u64; 3],
    /// The tick the last wait for each event ended on.
    last: [u64; 3],
    /// The soonest the next picture may be shown ([`smooth`]).
    soonest: Option<Instant>,
    /// How often frames got another length.
    lengths: u64,
}

/// What a wait goes by.
#[derive(Clone, Copy)]
struct Rules {
    opt2: bool,
    smooth: bool,
    afresh: bool,
}

/// A wait that has begun: the tick it is for, how long that takes, and [`Clock::lengths`] then.
struct Turn {
    tick: u64,
    left: Duration,
    lengths: u64,
}

impl Clock {
    fn new(now: Instant) -> Clock {
        Clock { flips: FlipWaits::default(), asked: SIXTIETH, every: SIXTIETH, since: [now; 3], first: [0; 3], last: [0; 3], soonest: None, lengths: 0 }
    }

    /// A wait for `event` begins, with frames `every` long.
    fn begin(&mut self, event: usize, limit: Duration, every: Duration, now: Instant, rules: Rules) -> Turn {
        if every != self.every {
            if rules.opt2 { self.retime(every, now) } else { self.set(every, now) }
        }
        let (tick, left) = self.next(event, limit, now);
        let late = left.is_zero() && limit >= every;
        let left = if event != FRAME as usize && limit >= every && rules.smooth { self.smoothed(left, limit, now) } else { left };
        if late && rules.afresh && !(rules.opt2 && self.behind(event, now) <= grace(every)) {
            self.late(event, tick, now + left);
        }
        Turn { tick, left, lengths: self.lengths }
    }

    /// It ended with its event, which was `due` then.
    fn end(&mut self, event: usize, turn: &Turn, due: Instant) {
        self.last[event] = self.last[event].max(turn.tick);
        // Another thread found frames of another length meanwhile: they count from this one on.
        if turn.lengths != self.lengths {
            self.late(event, turn.tick, due);
        }
    }

    /// How long ago the last tick of an event was, whether it was waited for or not.
    fn behind(&self, event: usize, now: Instant) -> Duration {
        let gone = now.saturating_duration_since(self.since[event]).as_nanos();
        Duration::from_nanos((gone % self.every.as_nanos().max(1)) as u64)
    }

    /// Frames are `every` long from the last tick on that each event was waited for. With [`Clock::set`] the picture on its way stayed for what was over
    /// of its own time and a whole new frame besides, and that at every change of a limit.
    fn retime(&mut self, every: Duration, now: Instant) {
        for event in 0..3 {
            let (first, last) = (self.first[event], self.last[event]);
            self.since[event] = if last == 0 {
                now
            } else {
                let over = self.every.as_nanos().saturating_mul(last.saturating_sub(first).into());
                (self.since[event] + Duration::from_nanos(over as u64)).min(now)
            };
            self.first[event] = first.max(last);
        }
        self.every = every;
        self.lengths += 1;
    }

    /// Frames are `every` long from `now` on.
    fn set(&mut self, every: Duration, now: Instant) {
        // (Ticks only count up.)
        let first = self.last.into_iter().max().unwrap_or(0);
        (self.every, self.since, self.first) = (every, [now; 3], [first; 3]);
    }

    /// No picture sooner than three quarters of a frame after the last: that long the wait for it takes, which else would take `left`, or is `limit`.
    fn smoothed(&mut self, left: Duration, limit: Duration, now: Instant) -> Duration {
        let at = (now + left).max(self.soonest.unwrap_or(now).min(now + limit));
        self.soonest = Some(at + (self.every - self.every / 4));
        at.saturating_duration_since(now)
    }

    /// The tick of an event is over that was waited for too late, `now`: the next one comes a whole frame from here.
    fn late(&mut self, event: usize, tick: u64, now: Instant) {
        (self.since[event], self.first[event]) = (now, tick);
    }

    /// The tick a wait for `event` that begins `now` and lasts `limit` at the most is to end on, and how long that takes. (Longer than `limit`: its
    /// time is up first.)
    fn next(&self, event: usize, limit: Duration, now: Instant) -> (u64, Duration) {
        let (since, first) = (self.since[event], self.first[event]);
        let (gone, every) = (now.saturating_duration_since(since).as_nanos(), self.every.as_nanos().max(1));
        let last = self.last[event];
        let tick = (first + (gone / every) as u64 + 1).max(last + 1);
        let left = Duration::from_nanos((u128::from(tick - first) * every).saturating_sub(gone) as u64);
        // What has happened since the last wait for it ended is not waited for again: a frame that took longer than a tick goes on at once. (Not
        // for a wait that only looks.)
        if limit >= left && tick > last + 1 { (tick - 1, Duration::ZERO) } else { (tick, left) }
    }
}

/// The turns of pictures looked at before the ticks are moved, and those passed over after that: their ticks had begun before it.
const ROUND: usize = 6;
const PASS: usize = 4;
/// What the shortest wait for a turn may be off by.
const NEAR: Duration = Duration::from_micros(250);

/// What is left of the waits for the turn of a picture, so that a tick or its drawing that takes a little longer makes none late.
fn spare(every: Duration) -> Duration {
    (every / 8).clamp(Duration::from_millis(2), Duration::from_millis(4))
}

/// When ticks begin under a limit ([`before_input`]): a frame's length after one another, and so late that pictures wait for no more than [`spare`].
struct BeforeInput {
    every: Duration,
    waits: [Duration; ROUND],
    seen: usize,
    pass: usize,
    /// The limit holds the pictures, and the ticks keep a beat.
    holds: bool,
    beat: Option<Instant>,
}

static BEFORE_INPUT: Mutex<BeforeInput> = Mutex::new(BeforeInput::new(Duration::ZERO));
/// Ticks held for the limit, and for how many microseconds in all.
static TICKS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

impl BeforeInput {
    const fn new(every: Duration) -> BeforeInput {
        BeforeInput { every, waits: [Duration::ZERO; ROUND], seen: 0, pass: 0, holds: false, beat: None }
    }

    /// A picture waits `left` for its turn, with frames `every` long.
    fn flip(&mut self, every: Duration, left: Duration) {
        if every != self.every {
            *self = BeforeInput::new(every);
        }
        if self.pass > 0 {
            self.pass -= 1;
            return;
        }
        self.waits[self.seen % ROUND] = left;
        // (Only whether there were enough counts, and where the next one goes.)
        self.seen = if self.seen + 1 == 2 * ROUND { ROUND } else { self.seen + 1 };
    }

    /// How much later (and sooner) than a frame after the one before the next tick is to begin. Half of what is waited too long at a time, but all of what
    /// is too short.
    fn moved(&mut self) -> [Duration; 2] {
        let none = [Duration::ZERO; 2];
        if self.seen < ROUND {
            return none;
        }
        if self.waits.iter().filter(|w| !w.is_zero()).count() <= ROUND / 2 {
            self.holds = false;
            return none;
        }
        let (least, spare) = (self.waits.iter().min().copied().unwrap_or_default(), spare(self.every));
        let moved = if least > spare + NEAR {
            self.holds = true;
            [(least - spare) / 2, Duration::ZERO]
        } else if self.holds && least + NEAR < spare {
            [Duration::ZERO, spare - least]
        } else {
            return none;
        };
        (self.seen, self.pass) = (0, PASS);
        moved
    }

    /// A tick could begin `now`: until when it waits.
    fn tick(&mut self, now: Instant) -> Option<Instant> {
        let Some(before) = self.beat else {
            self.beat = Some(now);
            return None;
        };
        let [later, sooner] = self.moved();
        if !self.holds {
            self.beat = Some(now);
            return None;
        }
        let at = before + (self.every + later).saturating_sub(sooner);
        if at <= now {
            // One that is late leaves the beat to those behind it. Later than a frame, it is another one.
            self.beat = Some(if now - at < self.every { at } else { now });
            return None;
        }
        let at = at.min(now + self.every);
        self.beat = Some(at);
        Some(at)
    }

    /// [`BeforeInput::tick`] where nobody else holds the ticks for the limit (`others`) and the switch is not off (`on`).
    fn until(&mut self, on: bool, others: bool, now: Instant) -> Option<Instant> {
        if !on || others {
            *self = BeforeInput::new(self.every);
            return None;
        }
        self.tick(now)
    }
}

fn before_input_state() -> std::sync::MutexGuard<'static, BeforeInput> {
    BEFORE_INPUT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `LARP_PC_PREINPUT_PACE`: see the module.
fn preinput() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| on("LARP_PC_PREINPUT_PACE"))
}

/// Before a tick reads its input: waits for what its picture would else wait for its turn. How long that was. `others`: somebody else holds the ticks for
/// the limit, and two of them would be in each other's way.
pub(super) fn before_input(others: bool) -> Duration {
    let now = Instant::now();
    let limit = before_input_state().until(preinput(), others, now);
    // (Or for the card, whichever is later: [`super::input_wait`].)
    let Some(until) = limit.max(super::input_wait::until(others, now)) else { return Duration::ZERO };
    sleep(until.saturating_duration_since(Instant::now()), TICK);
    let took = now.elapsed();
    let us = took.as_micros() as u64;
    if limit.is_some() {
        TICKS[0].fetch_add(1, Relaxed);
        TICKS[1].fetch_add(us, Relaxed);
    }
    // (The limit's wait as much as the one for the turn: whoever asks whether the processor is the limit has to know.)
    SLEPT.fetch_add(us, Relaxed);
    took
}

/// See the module.
pub(super) struct Pace {
    clock: Mutex<Clock>,
    /// The most frames a second the player wants.
    cap: fn() -> Option<u32>,
    /// Is told that a frame begins, with the length it should have, and says its number.
    begins: fn(Duration) -> u64,
    /// Waits that ended with their event, of them at once, and with their time; microseconds slept.
    counts: [AtomicU64; 4],
}

/// Microseconds the engine was kept waiting for the turn of a picture so far, there or before the tick that made it.
static SLEPT: AtomicU64 = AtomicU64::new(0);

pub(super) fn slept() -> u64 {
    SLEPT.load(Relaxed)
}

/// A picture that was ready was kept back so long, for the screen's sake.
pub(super) fn kept_back(time: Duration) {
    SLEPT.fetch_add(time.as_micros() as u64, Relaxed);
}

impl Pace {
    pub(super) fn new(cap: fn() -> Option<u32>, begins: fn(Duration) -> u64) -> Pace {
        Pace { clock: Mutex::new(Clock::new(Instant::now())), cap, begins, counts: Default::default() }
    }

    fn clock(&self) -> std::sync::MutexGuard<'_, Clock> {
        self.clock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The engine wants frames of so many microseconds (0: as it likes).
    pub(super) fn set(&self, microseconds: u32) {
        self.set_unless(microseconds, super::frames::stale);
    }

    /// [`Pace::set`]; `stale`: whether a length is only that of the player's limit of before, in whose place the one of now counts.
    fn set_unless(&self, microseconds: u32, stale: impl FnOnce(Duration) -> bool) {
        let asked = if microseconds == 0 { SIXTIETH } else { Duration::from_micros(microseconds.into()) };
        let asked = if stale(asked) { SIXTIETH } else { asked };
        let every = length(asked, (self.cap)()).max(loading_cap());
        {
            let mut c = self.clock();
            c.asked = asked;
            let now = Instant::now();
            if !opt2() {
                c.set(every, now);
            } else if every != c.every {
                c.retime(every, now);
            }
        }
        tracing::info!("PC renderer: the engine wants a frame every {microseconds} microseconds; it gets one every {every:?}");
    }

    /// Waits for an event, `milliseconds` at the most. Whether it came, and the number of the frame that begins with it.
    pub(super) fn wait(&self, event: u32, milliseconds: u32, how: u32) -> (bool, Option<u64>) {
        let place = (event as usize).min(2);
        let limit = Duration::from_millis(milliseconds.into());
        let loading = loading_cap();
        static AFRESH: OnceLock<bool> = OnceLock::new();
        let rules = Rules { opt2: opt2(), smooth: smooth(), afresh: *AFRESH.get_or_init(|| on("LARP_FLIP_REBASE")) };
        let (turn, now, every) = {
            let mut c = self.clock();
            let now = Instant::now();
            // (The player may have changed it.)
            let every = scheduled(wanted(c.asked, (self.cap)()), loading, super::vblanks::paced);
            let turn = c.begin(place, limit, every, now, rules);
            if event == FLIP && limit >= every && turn.left <= limit {
                let held = c.flips.observe(every, turn.left, !loading.is_zero());
                if held != capped() {
                    CAPPED.store(held, Relaxed);
                }
                super::tickhold::flipped(turn.left);
                if preinput() {
                    let mut state = before_input_state();
                    if loading.is_zero() { state.flip(every, turn.left) } else { *state = BeforeInput::new(every) }
                }
            }
            (turn, now, every)
        };
        let left = turn.left;
        let came = left <= limit;
        let slept = left.min(limit);
        if loading.is_zero() {
            // (What came between the reckoning and here is not waited for on top.)
            sleep(if rules.opt2 { slept.saturating_sub(now.elapsed()) } else { slept }, place);
        } else if !slept.is_zero() {
            // Leave the CPU to the loading threads instead of spinning.
            std::thread::sleep(slept);
        }
        if came {
            self.clock().end(place, &turn, now + left);
        }
        let [with, at_once, without, time] = &self.counts;
        if came { with } else { without }.fetch_add(1, Relaxed);
        at_once.fetch_add((came && left.is_zero()).into(), Relaxed);
        time.fetch_add(slept.as_micros() as u64, Relaxed);
        if event != FRAME {
            SLEPT.fetch_add(slept.as_micros() as u64, Relaxed);
        }
        let begins = event == FRAME && (came || how & BEGINS_ANYWAY != 0);
        (came, begins.then(|| (self.begins)(every)))
    }

    pub(super) fn line(&self) -> String {
        let (asked, every) = {
            let c = self.clock();
            (c.asked, c.every)
        };
        let [with, at_once, without, time] = self.counts.each_ref().map(|c| c.load(Relaxed));
        format!("pace: a frame every {every:?} (the engine asks for {asked:?}); {with} waits for an event, {at_once} of them over at once, {without} that only looked; slept {} ms in all; {} ticks held before their input, {} ms in all", time / 1000, TICKS[0].load(Relaxed), TICKS[1].load(Relaxed) / 1000)
    }
}

fn timer(hires: bool) -> Option<OwnedHandle> {
    if !hires {
        return None;
    }
    // SAFETY: unnamed auto-reset timer. Each thread owns and closes its handle.
    unsafe {
        let handle = CreateWaitableTimerExW(null(), null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, SYNCHRONIZATION_SYNCHRONIZE | TIMER_MODIFY_STATE);
        (!handle.is_null()).then(|| OwnedHandle::from_raw_handle(handle))
    }
}

/// Negative for a relative deadline, rounded up to units of 100 ns.
fn due(time: Duration) -> i64 {
    -i64::try_from(time.as_nanos().div_ceil(100)).unwrap_or(i64::MAX)
}

fn wait_timer(timer: &OwnedHandle, time: Duration) -> bool {
    let handle = timer.as_raw_handle();
    // SAFETY: the thread owns the timer through the wait. No callback, period or coalescing delay.
    unsafe {
        SetWaitableTimerEx(handle, &due(time), 0, None, null(), null(), 0) != 0 && WaitForSingleObject(handle, INFINITE) == WAIT_OBJECT_0
    }
}

/// Whether the high-resolution timer did the sleeping. Older Windows versions can reject the flag.
fn sleep_most(time: Duration) -> bool {
    thread_local! {
        static TIMER: Option<OwnedHandle> = timer(on("LARP_PC_PACE_HIRES"));
    }
    let precise = TIMER.try_with(|t| t.as_ref().is_some_and(|t| wait_timer(t, time))).unwrap_or(false);
    if !precise {
        std::thread::sleep(time);
    }
    precise
}

/// How long the thread stays awake at the end of the next wait for it, if it slept so much longer than it wanted at this one.
fn awake_next(awake: Duration, late: Duration, precise: bool) -> Duration {
    let least = if precise { HIRES_LEAST } else { LEAST };
    (late + Duration::from_micros(100)).max(awake - awake / 8).clamp(least, MOST)
}

fn sleep(time: Duration, event: usize) {
    if time.is_zero() {
        return;
    }
    let until = Instant::now() + time;
    // (A long wait is one while nobody plays, or for a film: whoever touches something then is not kept waiting.)
    while until.saturating_duration_since(Instant::now()) > LONG {
        std::thread::sleep(LOOK);
        if super::idle::stirs() {
            return;
        }
    }
    sleep_learning(until, event, AWAKE);
}

/// Whose waits [`sleep_learning`] learns from beside the three events': those before a tick, by either of the two that hold one.
const TICK: usize = 3;

/// [`sleep_to`] for the hold of a tick ([`super::tickhold`]).
pub(super) fn hold_to(until: Instant) {
    if opt2() { sleep_learning(until, TICK, LEAST) } else { sleep_to(until, LEAST) }
}

/// Sleeps until then, and stays awake at the end for as long as waits like this one were late lately (`usual`: where nothing is to be learned).
fn sleep_learning(until: Instant, whose: usize, usual: Duration) {
    /// Microseconds.
    static AWAKES: [AtomicU64; TICK + 1] = [const { AtomicU64::new(AWAKE.as_micros() as u64) }; TICK + 1];
    static LEARNS: OnceLock<bool> = OnceLock::new();
    if !*LEARNS.get_or_init(|| on("LARP_ADAPTIVE_SPIN")) {
        return sleep_to(until, usual);
    }
    let awake = Duration::from_micros(AWAKES[whose].load(Relaxed));
    let began = Instant::now();
    if let Some(most) = until.saturating_duration_since(began).checked_sub(awake).filter(|m| !m.is_zero()) {
        let precise = sleep_most(most);
        AWAKES[whose].store(awake_next(awake, began.elapsed().saturating_sub(most), precise).as_micros() as u64, Relaxed);
    }
    sleep_to(until, MOST);
}

/// Sleeps until then; the last `awake` of it the thread does not sleep.
pub(super) fn sleep_to(until: Instant, awake: Duration) {
    let time = until.saturating_duration_since(Instant::now());
    if let Some(most) = time.checked_sub(awake).filter(|m| !m.is_zero()) {
        sleep_most(most);
    }
    while Instant::now() < until {
        std::hint::spin_loop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn sustained_flip_waits_distinguish_a_binding_cap_from_a_slow_gpu() {
        let mut flips = FlipWaits::default();
        let frame = length(Duration::from_micros(33_333), Some(30));
        assert_eq!(frame, Duration::from_secs(1) / 30);
        for _ in 0..16 {
            assert!(!flips.observe(frame, 30 * MS, true), "loading");
            assert!(!flips.observe(frame, MS, false), "small correction");
        }
        for _ in 0..16 {
            flips.observe(frame, 30 * MS, false);
        }
        for _ in 0..16 {
            assert!(flips.observe(frame, MS, false), "Reflex used most of the slack");
        }
        assert!(flips.observe(frame, Duration::ZERO, false), "one hitch");
        for _ in 0..16 {
            flips.observe(frame, Duration::ZERO, false);
        }
        assert!(!flips.capped, "the GPU now takes longer than the cap");
        for _ in 0..16 {
            flips.observe(frame, 20 * MS, false);
        }
        assert!(flips.capped);
        assert!(!flips.observe(SIXTIETH, 10 * MS, false), "new rate");
    }

    #[test]
    fn loading_screen_fps_defaults_to_sixty_and_accepts_zero_or_valid_overrides() {
        for raw in [None, Some("bogus"), Some("1001")] {
            assert_eq!(parse_loading_cap(raw), Duration::from_micros(16_667));
        }
        assert_eq!(parse_loading_cap(Some("0")), Duration::ZERO);
        assert_eq!(parse_loading_cap(Some(" 120 ")), Duration::from_micros(8_333));
        assert_eq!(parse_loading_cap(Some("1")), Duration::from_secs(1));
        assert_eq!(parse_loading_cap(Some("1000")), Duration::from_millis(1));
        for key in ["LARP_BENCHMARK", "LARP_INPUT_SCRIPT", "LARP_BENCH_SECONDS"] {
            assert!(benchmark(key));
        }
        assert!(!benchmark("LARP_BENCH_ROUTE"));
    }

    #[test]
    fn loading_survives_vblank_shortening_and_gameplay_resumes_at_once() {
        let gameplay = Duration::from_micros(4_167);
        let paced = |frame: Duration| frame.min(Duration::from_micros(16_600));
        assert_eq!(scheduled(gameplay, SIXTIETH, paced), SIXTIETH);
        assert_eq!(scheduled(gameplay, Duration::ZERO, paced), gameplay);
        let film = Duration::from_micros(33_333);
        assert_eq!(scheduled(film, SIXTIETH, |it| it), film);
    }

    #[test]
    fn a_frame_is_as_long_as_the_engine_and_the_player_want() {
        let of = |us, cap| length(Duration::from_micros(us), cap).as_micros();
        assert_eq!([None, Some(0), Some(60), Some(240), Some(40), Some(30)].map(|cap| of(16_667, cap)), [16_667, 16_667, 16_666, 4_166, 25_000, 33_333]);
        // Shorter than its shortest is no shorter than the player's.
        assert_eq!((of(8_333, None), of(8_333, Some(60))), (8_333, 16_666));
        // What it wants longer stays; a player who wants fewer gets fewer.
        assert_eq!([None, Some(240), Some(20)].map(|cap| of(33_333, cap)), [33_333, 33_333, 50_000]);
    }

    #[test]
    fn a_25_fps_cap_takes_exactly_40_ms_and_keeps_slower_requests() {
        let us = Duration::from_micros;
        for asked in [SIXTIETH, us(33_333), us(40_000)] {
            assert_eq!(length(asked, Some(25)), us(40_000));
        }
        assert_eq!(length(us(50_000), Some(25)), us(50_000));
        assert_eq!(length(us(33_333), Some(60)), us(33_333));
    }

    #[test]
    fn an_event_happens_once_a_tick_and_lateness_does_not_add_up() {
        let start = Instant::now();
        let mut c = Clock { every: 10 * MS, ..Clock::new(start) };
        let ever = 1000 * MS;
        assert_eq!(c.next(2, ever, start + 3 * MS), (1, 7 * MS));
        c.last[2] = 1;
        // Woken a little early: the next one is a tick later all the same. Another event has its own.
        assert_eq!(c.next(2, ever, start + 9 * MS), (2, 11 * MS));
        assert_eq!(c.next(0, ever, start + 9 * MS), (1, MS));
        // A little late: the wait is shorter by that.
        assert_eq!(c.next(2, ever, start + 12 * MS), (2, 8 * MS));
        // Late by more than a tick: over at once, on the tick that passed; and then in step again.
        assert_eq!(c.next(2, ever, start + 34 * MS), (3, Duration::ZERO));
        c.last[2] = 3;
        assert_eq!(c.next(2, ever, start + 34 * MS), (4, 6 * MS));
        // One that only looks finds nothing unless the tick is that near.
        assert_eq!(c.next(0, Duration::ZERO, start + 34 * MS), (4, 6 * MS));
        // Frames of another length count on from the last tick.
        c.set(20 * MS, start + 50 * MS);
        assert_eq!(c.next(2, ever, start + 55 * MS), (4, 15 * MS));
        assert_eq!(c.next(0, ever, start + 55 * MS), (3, Duration::ZERO));
    }

    #[test]
    fn behind_a_late_picture_comes_a_whole_frame() {
        let start = Instant::now();
        let mut c = Clock { every: 10 * MS, last: [0, 0, 1], ..Clock::new(start) };
        let ever = 1000 * MS;
        // 28 ms instead of 10: over at once, and the next one not 2 ms later.
        assert_eq!(c.next(2, ever, start + 38 * MS), (3, Duration::ZERO));
        c.late(2, 3, start + 38 * MS);
        c.last[2] = 3;
        assert_eq!(c.next(2, ever, start + 39 * MS), (4, 9 * MS));
        c.last[2] = 4;
        assert_eq!(c.next(2, ever, start + 49 * MS), (5, 9 * MS));
        // The others keep their ticks, and other frames begin for all of them after the last one.
        assert_eq!(c.next(0, Duration::ZERO, start + 38 * MS), (4, 2 * MS));
        c.set(20 * MS, start + 50 * MS);
        assert_eq!([0, 2].map(|event| c.next(event, ever, start + 55 * MS)), [(4, Duration::ZERO), (5, 15 * MS)]);
    }

    #[test]
    fn smoothed_a_picture_keeps_its_distance_from_a_late_one() {
        let start = Instant::now();
        let mut c = Clock { every: 20 * MS, ..Clock::new(start) };
        let ever = 1000 * MS;
        // The first at its tick, and one that comes late at once.
        assert_eq!([c.smoothed(20 * MS, ever, start), c.smoothed(Duration::ZERO, ever, start + 50 * MS)], [20 * MS, Duration::ZERO]);
        // The next is ready 2 ms later, and its tick is near: 15 ms behind the late one, not 5.
        assert_eq!(c.smoothed(3 * MS, ever, start + 52 * MS), 13 * MS);
        // No longer than the wait lasts.
        assert_eq!(c.smoothed(Duration::ZERO, 4 * MS, start + 66 * MS), 4 * MS);
    }

    const EVER: Duration = Duration::from_secs(1000);

    /// Pictures that take so long each to be ready, with frames of so many microseconds: when each is shown, in microseconds. (Nobody sleeps for it.)
    fn shown(opt2: bool, frames: impl IntoIterator<Item = (u64, u64)>) -> Vec<u64> {
        let rules = Rules { opt2, smooth: false, afresh: true };
        let start = Instant::now();
        let (mut c, mut now) = (Clock::new(start), start);
        let one = |(work, every)| {
            now += Duration::from_micros(work);
            let turn = c.begin(2, EVER, Duration::from_micros(every), now, rules);
            now += turn.left;
            c.end(2, &turn, now);
            (now - start).as_micros() as u64
        };
        frames.into_iter().map(one).collect()
    }

    fn apart(shown: &[u64]) -> Vec<u64> {
        shown.windows(2).map(|w| w[1] - w[0]).collect()
    }

    #[test]
    fn pictures_in_time_are_even_at_every_limit_and_with_generated_ones() {
        // 25, 30 and 60 frames a second; 120 shown with one, two and three generated to each of the engine's.
        for every in [40_000, 33_333, 16_667, 16_666, 25_000, 33_334] {
            for opt2 in [false, true] {
                let all = shown(opt2, (0..200).map(|i| (every / 2 + i * 7919 % (every / 3), every)));
                assert!(apart(&all).iter().all(|&a| a == every), "{every} {opt2}");
            }
        }
    }

    #[test]
    fn without_a_limit_that_holds_nothing_is_waited_for() {
        for opt2 in [false, true] {
            let all = shown(opt2, (0..500).map(|i| (4_000 + i * 7919 % 9_000, 1_000)));
            let work: u64 = (1..500).map(|i| 4_000 + i * 7919 % 9_000).sum();
            assert_eq!(all[499] - all[0], work, "{opt2}");
        }
    }

    #[test]
    fn a_picture_a_little_late_costs_nothing_and_a_late_one_only_itself() {
        // Every fourth is 1 ms late: the next is that much nearer, and the rate is the one asked for.
        let now_and_then = |opt2| shown(opt2, (0..401).map(|i| (if i % 4 == 3 { 17_667 } else { 9_000 }, 16_667)));
        let (old, new) = (now_and_then(false), now_and_then(true));
        assert_eq!((new[400] - new[0], old[400] - old[0]), (400 * 16_667, 400 * 16_667 + 100 * 1_000));
        assert!(apart(&new).iter().all(|a| (15_667..=17_667).contains(a)));
        // No picture is ever later for it.
        assert!(new.iter().zip(&old).all(|(new, old)| new <= old));
        // One that is far behind has a whole frame after it, no less and no more.
        for opt2 in [false, true] {
            let all = apart(&shown(opt2, (0..20).map(|i| (if i == 9 { 28_000 } else { 9_000 }, 16_667))));
            assert_eq!((all[8], &all[9..12]), (28_000, &[16_667; 3][..]), "{opt2}");
        }
        assert_eq!([4_000, 16_667, 40_000].map(|us| grace(Duration::from_micros(us)).as_micros()), [500, 2_000, 2_000]);
    }

    #[test]
    fn another_length_of_frames_counts_from_the_last_picture() {
        // V-Sync at half the rate begins: a thousandth less. Then a limit of 60, one of 25, and one that holds nothing.
        let frames = || [33_333, 33_333, 33_300, 33_300, 16_667, 40_000, 40_000, 1_000].map(|every| (15_000, every));
        assert_eq!(apart(&shown(true, frames())), [33_333, 33_300, 33_300, 16_667, 40_000, 40_000, 15_000]);
        assert_eq!(apart(&shown(false, frames())), [33_333, 48_300, 33_300, 31_667, 55_000, 40_000, 16_000]);
    }

    #[test]
    fn a_length_found_by_another_thread_counts_from_the_picture_that_is_waited_for() {
        let start = Instant::now();
        let rules = Rules { opt2: true, smooth: false, afresh: true };
        let mut c = Clock { every: 10 * MS, ..Clock::new(start) };
        for i in 1..=3 {
            let turn = c.begin(2, EVER, 10 * MS, start + (10 * i - 5) * MS, rules);
            assert_eq!(turn.left, 5 * MS);
            if i == 3 {
                // The engine looks whether a frame may begin, and the player has changed the limit.
                c.begin(0, Duration::ZERO, 20 * MS, start + 27 * MS, rules);
            }
            c.end(2, &turn, start + 10 * i * MS);
        }
        let turn = c.begin(2, EVER, 20 * MS, start + 35 * MS, rules);
        assert_eq!((turn.tick, turn.left), (4, 15 * MS));
        // A wait that ended before its time (somebody touched something) does not put the next one off.
        c.end(2, &turn, start + 50 * MS);
        c.retime(10 * MS, start + 40 * MS);
        assert_eq!(c.begin(2, EVER, 10 * MS, start + 40 * MS, rules).left, 10 * MS);
    }

    /// A title under a limit: the tick's thread, the one that draws, and a card, each a frame at a time, and pictures that wait for [`Clock`]'s turn.
    struct Limited {
        start: Instant,
        clock: Clock,
        ticks: BeforeInput,
        /// When the tick's thread, the one that draws and the card are free, in microseconds.
        free: [u64; 3],
        begun: Vec<u64>,
        shown: Vec<u64>,
        /// What the pictures waited for their turn, those whose tick has not been told of it yet.
        waits: Vec<(u64, u64, Duration)>,
    }

    impl Limited {
        fn new() -> Limited {
            let start = Instant::now();
            Limited { start, clock: Clock::new(start), ticks: BeforeInput::new(Duration::ZERO), free: [0; 3], begun: Vec::new(), shown: Vec::new(), waits: Vec::new() }
        }

        fn frame(&mut self, [tick, draw, card]: [u64; 3], every: u64, before_input: bool) {
            let at = |us| self.start + Duration::from_micros(us);
            let ready = self.free[0];
            let (told, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waits).into_iter().partition(|w| w.0 <= ready);
            self.waits = rest;
            told.into_iter().for_each(|(_, every, left)| self.ticks.flip(Duration::from_micros(every), left));
            let until = self.ticks.tick(at(ready)).filter(|_| before_input);
            let began = until.map_or(ready, |until| (until - self.start).as_micros() as u64);
            // It hands its frame to the thread that draws once that is done with the one before.
            let built = (began + tick).max(self.free[1]);
            self.free[0] = built;
            // (The card takes at most one more than it works on.)
            let drawn = (built + draw).max(self.free[2]);
            let rules = Rules { opt2: true, smooth: false, afresh: true };
            let turn = self.clock.begin(2, EVER, Duration::from_micros(every), at(drawn), rules);
            self.waits.push((drawn, every, turn.left));
            let shown = drawn + turn.left.as_micros() as u64;
            self.clock.end(2, &turn, at(shown));
            self.free[1] = shown;
            self.free[2] = shown.max(self.free[2]) + card;
            self.begun.push(began);
            self.shown.push(shown);
        }

        /// The mean time from the input to the picture's turn, and from one of those to the next, over the last `n`.
        fn last(&self, n: usize) -> (u64, u64) {
            let from = self.shown.len() - n;
            let age = (from..self.shown.len()).map(|i| self.shown[i] - self.begun[i]).sum::<u64>() / n as u64;
            (age, (self.shown[self.shown.len() - 1] - self.shown[from - 1]) / n as u64)
        }
    }

    #[test]
    fn a_limit_is_waited_for_before_the_input_and_keeps_its_rate() {
        for every in [16_667, 25_000, 33_333] {
            let run = |before_input| {
                let mut t = Limited::new();
                (0..600).for_each(|i| t.frame([5_000 + i * 7919 % 800, 4_000 + i * 104_729 % 800, 6_000], every, before_input));
                let apart = apart(&t.shown[200..]);
                assert!(apart.iter().all(|&a| a.abs_diff(every) <= 10), "{every} {before_input}: {:?}", apart.iter().max());
                t.last(300)
            };
            let (old, new) = (run(false), run(true));
            assert!(new.1.abs_diff(every) <= 10 && old.1.abs_diff(every) <= 10, "{every}: {old:?} {new:?}");
            // The work, what is spared, and what the work differs by.
            assert!(new.0 < 9_000 + 1_600 + spare(Duration::from_micros(every)).as_micros() as u64 + 1_500, "{every}: {old:?} {new:?}");
            assert!(new.0 + every / 3 < old.0, "{every}: {old:?} {new:?}");
        }
    }

    #[test]
    fn where_the_card_or_the_processor_is_the_limit_no_tick_waits() {
        for work in [[9_000, 6_000, 21_000], [21_000, 6_000, 9_000], [6_000, 21_000, 9_000]] {
            let run = |before_input| {
                let mut t = Limited::new();
                (0..400).for_each(|_| t.frame(work, 16_667, before_input));
                (t.begun, t.shown)
            };
            assert_eq!(run(true), run(false), "{work:?}");
        }
        // It gets heavy under a limit that held, and light again: no frame is lost to the beat of before.
        let mut t = Limited::new();
        let mut free = Limited::new();
        for card in [6_000, 24_000, 6_000, 24_000] {
            for _ in 0..200 {
                t.frame([5_000, 4_000, card], 16_667, true);
                free.frame([5_000, 4_000, card], 16_667, false);
            }
            assert!(t.last(100).1.abs_diff(free.last(100).1) <= 20, "{card}: {:?} {:?}", t.last(100), free.last(100));
        }
    }

    #[test]
    fn a_long_tick_and_another_limit_cost_no_more_than_themselves() {
        let mut t = Limited::new();
        for i in 0..900 {
            t.frame([if i == 300 { 45_000 } else { 5_000 }, 4_000, 6_000], if i < 600 { 25_000 } else { 16_667 }, true);
        }
        let all = apart(&t.shown);
        // (The long one's own picture; those behind it have a whole frame each.)
        assert!(all[320..590].iter().all(|a| a.abs_diff(25_000) <= 10), "{:?}", &all[298..312]);
        assert!(all[299..320].iter().filter(|&&a| a > 27_000).count() == 1, "{:?}", &all[298..312]);
        assert!(all[610..].iter().all(|a| a.abs_diff(16_667) <= 10), "{:?}", &all[598..615]);
    }

    #[test]
    fn the_beat_before_input_starts_anew_where_it_should() {
        let start = Instant::now();
        let holds = || {
            let mut b = BeforeInput { beat: Some(start), ..BeforeInput::new(20 * MS) };
            (0..ROUND).for_each(|_| b.flip(20 * MS, 12 * MS));
            b
        };
        // Half of what is over the spare 2.5 ms.
        let mut b = holds();
        assert_eq!(b.tick(start + 10 * MS), Some(start + Duration::from_micros(24_750)));
        // Those whose ticks had begun do not count, and the beat goes on by frames.
        (0..PASS).for_each(|_| b.flip(20 * MS, 12 * MS));
        assert_eq!((b.seen, b.tick(start + 30 * MS)), (0, Some(start + Duration::from_micros(44_750))));
        // A tick is never held for longer than a frame, and one of long ago is no beat.
        assert_eq!(holds().tick(start), Some(start + 20 * MS));
        let mut b = holds();
        assert_eq!((b.tick(start + 500 * MS), b.beat), (None, Some(start + 500 * MS)));
        // Another length of frames, or pictures that come too late.
        let mut b = holds();
        b.flip(10 * MS, 5 * MS);
        assert_eq!((b.every, b.seen, b.holds, b.tick(start + MS)), (10 * MS, 1, false, None));
        let mut b = holds();
        b.tick(start);
        (0..PASS + ROUND).for_each(|_| b.flip(20 * MS, Duration::ZERO));
        assert_eq!((b.tick(start + 25 * MS), b.holds), (None, false));
        // Somebody else holds the ticks, or `LARP_PC_PREINPUT_PACE=0`: none waits, and nothing of before counts.
        for (on, others) in [(true, true), (false, false), (false, true)] {
            let mut b = holds();
            assert_eq!((b.until(on, others, start + 10 * MS), b.seen, b.beat), (None, 0, None), "{on} {others}");
        }
        assert!(holds().until(true, false, start + 10 * MS).is_some());
        assert_eq!(before_input(true), Duration::ZERO);
    }

    #[test]
    fn a_held_tick_begins_no_sooner_than_it_should() {
        for _ in 0..5 {
            let until = Instant::now() + 3 * MS;
            hold_to(until);
            assert!(Instant::now() >= until);
        }
        // Gone by already.
        let began = Instant::now();
        (0..100).for_each(|_| hold_to(began));
        assert!(began.elapsed() < 50 * MS);
    }

    #[test]
    fn frame_timer_is_relative_and_can_be_rearmed_or_disabled() {
        assert!(timer(false).is_none());
        assert_eq!([1, 99, 100, 101, 1_000_000].map(|n| due(Duration::from_nanos(n))), [-1, -1, -1, -2, -10_000]);
        assert_eq!(due(Duration::MAX), -i64::MAX);
        if let Some(timer) = timer(true) {
            for _ in 0..3 {
                assert!(wait_timer(&timer, MS));
            }
        }
        let until = Instant::now() + 2 * MS;
        sleep_to(until, Duration::from_micros(200));
        assert!(Instant::now() >= until);
    }

    #[test]
    fn it_stays_awake_as_long_as_windows_is_late() {
        let us = Duration::from_micros;
        for precise in [false, true] {
            assert_eq!(awake_next(us(1500), us(1700), precise), us(1800));
            assert_eq!(awake_next(us(1500), us(9000), precise), MOST);
            assert_eq!(awake_next(us(800), us(200), precise), us(700));
            assert_eq!((0..40).fold(AWAKE, |awake, _| awake_next(awake, us(50), precise)), if precise { HIRES_LEAST } else { LEAST });
        }
        assert_eq!(awake_next(HIRES_LEAST, us(50), false), LEAST);
        // Never early, whatever it learned.
        for _ in 0..20 {
            let began = Instant::now();
            sleep(us(3000), 1);
            assert!(began.elapsed() >= us(3000));
        }
    }

    #[test]
    fn the_map_goes_by_the_players_limit() {
        let of = |asked, cap, open| on_the_map(asked, cap, || open);
        assert_eq!(of(THIRTIETH, Some(240), true), SIXTIETH);
        assert_eq!(length(of(THIRTIETH, Some(240), true), Some(240)), Duration::from_secs(1) / 240);
        // A film of 30 pictures, who wants 30 or has no limit, and any other length.
        assert_eq!(of(THIRTIETH, Some(240), false), THIRTIETH);
        assert_eq!([Some(30), None].map(|cap| of(THIRTIETH, cap, true)), [THIRTIETH; 2]);
        assert_eq!(of(50 * MS, Some(240), true), 50 * MS);
        let unasked = |asked| on_the_map(asked, Some(240), || panic!("nobody has to look"));
        assert_eq!(unasked(SIXTIETH), SIXTIETH);
    }

    #[test]
    fn a_stale_request_does_not_keep_the_old_limit() {
        // The player goes from 30 to 40 and the engine asks for 30 once more, then for nothing.
        let every = |stale: bool| {
            let p = Pace::new(|| Some(40), |_| 0);
            p.set_unless(33_333, |_| stale);
            let c = p.clock();
            (c.asked, c.every)
        };
        assert_eq!(every(true), (SIXTIETH, 25 * MS));
        // A film of 30, or `LARP_PC_MAP_FPS_FIX=0`.
        assert_eq!(every(false), (Duration::from_micros(33_333), Duration::from_micros(33_333)));
    }

    #[test]
    fn a_frame_is_counted_where_it_begins() {
        static BEGAN: AtomicU64 = AtomicU64::new(0);
        let p = Pace::new(|| Some(200), |every| {
            assert_eq!(every, 5 * MS);
            BEGAN.fetch_add(1, Relaxed) + 1
        });
        p.set(16_667);
        // The engine's loop: it looks whether its frame may begin and begins it, and waits for the turn of the picture.
        let mut frames = 0;
        let mut ten = || {
            let began = Instant::now();
            for _ in 0..10 {
                frames += 1;
                assert_eq!(p.wait(FRAME, 0, BEGINS_ANYWAY).1, Some(frames));
                assert_eq!(p.wait(2, u32::MAX, 0), (true, None));
            }
            began.elapsed()
        };
        let took = ten();
        assert!(took >= 49 * MS, "{took:?}");
        // (Where every processor is busy the thread may wait for its turn each time: once in a while it does not.)
        assert!(took < 90 * MS || (0..40).any(|_| ten() < 90 * MS), "{took:?}");
        // One that only looks, and does not begin it.
        let (began, looked) = (Instant::now(), p.wait(FRAME, 0, 0));
        assert!(looked == (false, None) || began.elapsed() > 4 * MS, "{looked:?}");
        assert_eq!(BEGAN.load(Relaxed), frames);
        // And one that waits for it.
        assert_eq!(p.wait(FRAME, u32::MAX, 0), (true, Some(frames + 1)));
    }
}
