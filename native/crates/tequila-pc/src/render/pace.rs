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
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

struct HighResTimer(windows_sys::Win32::Foundation::HANDLE);

impl HighResTimer {
    fn open() -> Option<Self> {
        use windows_sys::Win32::System::Threading::{
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, TIMER_ALL_ACCESS,
        };
        // SAFETY: unnamed auto-reset high-resolution waitable timer owned by this thread.
        let handle = unsafe {
            CreateWaitableTimerExW(
                std::ptr::null(),
                std::ptr::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            )
        };
        (!handle.is_null()).then_some(Self(handle))
    }

    fn wait(&self, dur: Duration) -> bool {
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::{INFINITE, SetWaitableTimer, WaitForSingleObject};
        let Ok(ticks) = i64::try_from(dur.as_nanos() / 100) else { return false };
        if ticks <= 0 {
            return true;
        }
        let due = -ticks;
        // SAFETY: `self.0` is a live waitable timer owned by this thread.
        unsafe {
            if SetWaitableTimer(self.0, &due, 0, None, std::ptr::null(), 0) == 0 {
                return false;
            }
            WaitForSingleObject(self.0, INFINITE) == WAIT_OBJECT_0
        }
    }
}

impl Drop for HighResTimer {
    fn drop(&mut self) {
        // SAFETY: `self.0` is non-null and owned by this value.
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

thread_local! {
    static WAIT_TIMER: RefCell<Option<Option<HighResTimer>>> = const { RefCell::new(None) };
}

/// Sleeps about `dur` on a thread-local high-resolution waitable timer, falling back to `std::thread::sleep`.
pub(super) fn sleep_coarse(dur: Duration) {
    if dur.is_zero() {
        return;
    }
    let waited = WAIT_TIMER.with(|cell| {
        let mut slot = cell.borrow_mut();
        slot.get_or_insert_with(HighResTimer::open).as_ref().is_some_and(|t| t.wait(dur))
    });
    if !waited {
        std::thread::sleep(dur);
    }
}

/// What a wait of the engine's is for: that one counts its frames.
const FRAME: u32 = 0;
/// The engine begins its frame although the wait's time was up.
const BEGINS_ANYWAY: u32 = 2;
/// The shortest frame the engine asks for.
const SIXTIETH: Duration = Duration::from_micros(16_667);
/// Windows wakes a thread somewhat late: the end of a wait is not slept. So much of it at first, then as much as it was late lately, between these two.
const AWAKE: Duration = Duration::from_micros(1500);
const LEAST: Duration = Duration::from_micros(500);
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

/// A switch that is on unless it says otherwise.
fn on(name: &str) -> bool {
    !std::env::var(name).is_ok_and(|v| ["0", "off", "false", "no"].iter().any(|o| v.trim().eq_ignore_ascii_case(o)))
}

/// `LARP_SMOOTH_FRAME_PACING=1`: a picture behind a late one keeps three quarters of a frame's distance from it. (Off by itself, as in Tequila: it
/// made the times of frames worse.)
fn smooth() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_SMOOTH_FRAME_PACING").is_ok_and(|v| v == "1"))
}

struct Clock {
    asked: Duration,
    /// The length of a frame now, and for each event since when it is counted, and the tick that was then.
    every: Duration,
    since: [Instant; 3],
    first: [u64; 3],
    /// The tick the last wait for each event ended on.
    last: [u64; 3],
    /// The soonest the next picture may be shown ([`smooth`]).
    soonest: Option<Instant>,
}

impl Clock {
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

/// Microseconds the engine was kept waiting for the turn of a picture so far.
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
        let clock = Clock { asked: SIXTIETH, every: SIXTIETH, since: [Instant::now(); 3], first: [0; 3], last: [0; 3], soonest: None };
        Pace { clock: Mutex::new(clock), cap, begins, counts: Default::default() }
    }

    fn clock(&self) -> std::sync::MutexGuard<'_, Clock> {
        self.clock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The engine wants frames of so many microseconds (0: as it likes).
    pub(super) fn set(&self, microseconds: u32) {
        let asked = if microseconds == 0 { SIXTIETH } else { Duration::from_micros(microseconds.into()) };
        let every = length(asked, (self.cap)());
        {
            let mut c = self.clock();
            c.asked = asked;
            c.set(every, Instant::now());
        }
        tracing::info!("PC renderer: the engine wants a frame every {microseconds} microseconds; it gets one every {every:?}");
    }

    /// Waits for an event, `milliseconds` at the most. Whether it came, and the number of the frame that begins with it.
    pub(super) fn wait(&self, event: u32, milliseconds: u32, how: u32) -> (bool, Option<u64>) {
        let place = (event as usize).min(2);
        let limit = Duration::from_millis(milliseconds.into());
        let (tick, left, every) = {
            let mut c = self.clock();
            let now = Instant::now();
            // (The player may have changed it.)
            let every = super::vblanks::paced(length(c.asked, (self.cap)()));
            if every != c.every {
                c.set(every, now);
            }
            let (tick, left) = c.next(place, limit, now);
            static AFRESH: OnceLock<bool> = OnceLock::new();
            let late = left.is_zero() && limit >= every;
            let left = if event != FRAME && limit >= every && smooth() { c.smoothed(left, limit, now) } else { left };
            if late && *AFRESH.get_or_init(|| on("LARP_FLIP_REBASE")) {
                c.late(place, tick, now + left);
            }
            (tick, left, every)
        };
        let came = left <= limit;
        let slept = left.min(limit);
        sleep(slept, place);
        if came {
            let mut c = self.clock();
            c.last[place] = c.last[place].max(tick);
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
        format!("pace: a frame every {every:?} (the engine asks for {asked:?}); {with} waits for an event, {at_once} of them over at once, {without} that only looked; slept {} ms in all", time / 1000)
    }
}

/// How long the thread stays awake at the end of the next wait for it, if it slept so much longer than it wanted at this one.
fn awake_next(awake: Duration, late: Duration) -> Duration {
    (late + Duration::from_micros(100)).max(awake - awake / 8).clamp(LEAST, MOST)
}

fn sleep(time: Duration, event: usize) {
    /// Microseconds, for each event.
    static AWAKES: [AtomicU64; 3] = [const { AtomicU64::new(AWAKE.as_micros() as u64) }; 3];
    static LEARNS: OnceLock<bool> = OnceLock::new();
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
    if !*LEARNS.get_or_init(|| on("LARP_ADAPTIVE_SPIN")) {
        return sleep_to(until, AWAKE);
    }
    let awake = Duration::from_micros(AWAKES[event].load(Relaxed));
    let began = Instant::now();
    if let Some(most) = until.saturating_duration_since(began).checked_sub(awake).filter(|m| !m.is_zero()) {
        sleep_coarse(most);
        AWAKES[event].store(awake_next(awake, began.elapsed().saturating_sub(most)).as_micros() as u64, Relaxed);
    }
    while Instant::now() < until {
        std::hint::spin_loop();
    }
}

/// Sleeps until then; the last `awake` of it the thread does not sleep.
pub(super) fn sleep_to(until: Instant, awake: Duration) {
    let time = until.saturating_duration_since(Instant::now());
    if let Some(most) = time.checked_sub(awake) {
        sleep_coarse(most);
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
    fn a_frame_is_as_long_as_the_engine_and_the_player_want() {
        let of = |us, cap| length(Duration::from_micros(us), cap).as_micros();
        assert_eq!([None, Some(0), Some(60), Some(240), Some(40), Some(30)].map(|cap| of(16_667, cap)), [16_667, 16_667, 16_666, 4_166, 25_000, 33_333]);
        // Shorter than its shortest is no shorter than the player's.
        assert_eq!((of(8_333, None), of(8_333, Some(60))), (8_333, 16_666));
        // What it wants longer stays; a player who wants fewer gets fewer.
        assert_eq!([None, Some(240), Some(20)].map(|cap| of(33_333, cap)), [33_333, 33_333, 50_000]);
    }

    #[test]
    fn an_event_happens_once_a_tick_and_lateness_does_not_add_up() {
        let start = Instant::now();
        let mut c = Clock { asked: SIXTIETH, every: 10 * MS, since: [start; 3], first: [0; 3], last: [0; 3], soonest: None };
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
        let mut c = Clock { asked: SIXTIETH, every: 10 * MS, since: [start; 3], first: [0; 3], last: [0, 0, 1], soonest: None };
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
        let mut c = Clock { asked: SIXTIETH, every: 20 * MS, since: [start; 3], first: [0; 3], last: [0; 3], soonest: None };
        let ever = 1000 * MS;
        // The first at its tick, and one that comes late at once.
        assert_eq!([c.smoothed(20 * MS, ever, start), c.smoothed(Duration::ZERO, ever, start + 50 * MS)], [20 * MS, Duration::ZERO]);
        // The next is ready 2 ms later, and its tick is near: 15 ms behind the late one, not 5.
        assert_eq!(c.smoothed(3 * MS, ever, start + 52 * MS), 13 * MS);
        // No longer than the wait lasts.
        assert_eq!(c.smoothed(Duration::ZERO, 4 * MS, start + 66 * MS), 4 * MS);
    }

    #[test]
    fn it_stays_awake_as_long_as_windows_is_late() {
        let us = Duration::from_micros;
        assert_eq!(awake_next(us(1500), us(1700)), us(1800));
        assert_eq!(awake_next(us(1500), us(9000)), MOST);
        assert_eq!(awake_next(us(800), us(200)), us(700));
        assert_eq!((0..40).fold(AWAKE, |awake, _| awake_next(awake, us(50))), LEAST);
        // Never early, whatever it learned.
        for _ in 0..20 {
            let began = Instant::now();
            sleep(us(3000), 1);
            assert!(began.elapsed() >= us(3000));
        }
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
