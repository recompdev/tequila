// Adapted from VODKA v0.8.0 / larp-more-better v0.7.0, GPL-3.0-or-later.
//! Frame pacing: the title sets a frame interval and waits for each frame
//! to begin. Ours is a clock started by the first interval set, ticking
//! once per interval; the token is the frame number. Each event kind
//! (origin, vblank, flip) happens once per tick, so two waits for the same
//! kind never end on the same tick: the title polls the origin
//! with "token on time-out" (starting its next frame at once) and is paced
//! by a blocking wait for the flip before each present.
//!
//! shortcut: event offsets are ignored (every event is at the tick); tie
//! the clock to presentation if a title paces by them.
//!
//! The coarse part of each wait sleeps on a thread-local high-resolution
//! waitable timer (`CreateWaitableTimerExW` with
//! `CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`, Windows 10 1803+) instead of
//! `Sleep`'s system tick, then spins the (adaptive, `LARP_ADAPTIVE_SPIN`)
//! tail to the deadline; `LARP_UNFOCUSED_FPS` caps the rate while the
//! window is in the background. Both ported from `larp-more-better v0.6.3`
//! (GPL-3.0-or-later), on top of this tree's per-kind clocks and
//! `LARP_FLIP_REBASE`.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::object::{HRESULT, S_FALSE, S_OK, This};

pub mod mip_limits;

/// What a wait returns when its time is up first.
const TIMEOUT: HRESULT = S_FALSE;
/// The frame-origin event: the one that starts frames and makes tokens.
const ORIGIN: u32 = 0;
/// Make the frame's token even if the wait times out (the title starts the
/// frame early).
const TOKEN_ON_TIMEOUT: u32 = 2;
const SIXTIETH: Duration = Duration::from_micros(16_667);
const SPIN_MARGIN: Duration = Duration::from_micros(1500);
/// The adaptive margin never sheds below this: a sleep that overshoots by
/// less is still covered by the spin, so a quiet run that decays the margin
/// cannot turn the next ordinary timer jitter under load into a late flip.
const SPIN_FLOOR: Duration = Duration::from_micros(500);
static SPIN_US: [AtomicU64; LAST.len()] =
    [const { AtomicU64::new(SPIN_MARGIN.as_micros() as u64) }; LAST.len()];

fn next_spin_margin(margin: Duration, overshoot: Duration) -> Duration {
    // Cover a late wake immediately, then shed one eighth per clean sleep.
    overshoot
        .saturating_add(Duration::from_micros(100))
        .max(margin - margin / 8)
        .clamp(SPIN_FLOOR, Duration::from_millis(2))
}

fn default_on(asked: Option<&str>) -> bool {
    !asked.map(str::trim).is_some_and(|v| {
        ["0", "off", "false", "no"]
            .iter()
            .any(|k| v.eq_ignore_ascii_case(k))
    })
}

/// Track each event kind's real sleep overshoot for the spin tail
/// (`LARP_ADAPTIVE_SPIN`, default on; `=0` keeps the fixed 1.5 ms spin).
/// Once was tied to `LARP_SMOOTH_FRAME_PACING`. Same wake time: a late
/// sleep grows the margin at once to cover it (up to 2 ms, more than the
/// fixed margin). Less spinning: after accurate sleeps it sheds to
/// [`SPIN_FLOOR`], handing up to 1 ms per wait of a fast core back to the
/// title's and the list translators' threads.
fn adaptive_spin() -> bool {
    static ON: LazyLock<bool> =
        LazyLock::new(|| default_on(std::env::var("LARP_ADAPTIVE_SPIN").ok().as_deref()));
    *ON
}

/// Thread-local high-resolution waitable timer (`CreateWaitableTimerExW`
/// with `CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`). `None` where the system
/// refuses one, and [`sleep_coarse`] falls back to `std::thread::sleep`.
struct HighResTimer(windows_sys::Win32::Foundation::HANDLE);

impl HighResTimer {
    fn open() -> Option<Self> {
        use windows_sys::Win32::System::Threading::{
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, TIMER_ALL_ACCESS,
        };
        // SAFETY: creating an unnamed, auto-reset high-resolution waitable timer.
        let handle = unsafe {
            CreateWaitableTimerExW(
                std::ptr::null(),
                std::ptr::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            )
        };
        if handle.is_null() {
            tracing::debug!("frame pacing: no high-resolution waitable timer; coarse waits use Sleep");
            None
        } else {
            Some(Self(handle))
        }
    }

    /// Blocks for `dur`; `false` if the timer could not be armed or waited.
    fn wait(&self, dur: Duration) -> bool {
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::{INFINITE, SetWaitableTimer, WaitForSingleObject};
        // A relative due time is negative, in 100-nanosecond units.
        let Ok(ticks) = i64::try_from(dur.as_nanos() / 100) else {
            return false;
        };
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
        // SAFETY: `self.0` was returned by `CreateWaitableTimerExW` and is non-null.
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

thread_local! {
    /// `None`: not tried yet on this thread; `Some(None)`: refused.
    static WAIT_TIMER: RefCell<Option<Option<HighResTimer>>> = const { RefCell::new(None) };
}

/// Sleeps about `dur` on this thread's high-resolution waitable timer
/// (wake jitter ~0.3-0.6 ms instead of a whole system tick), falling back
/// to `std::thread::sleep`. The deadline-exact part is the caller's spin.
pub(crate) fn sleep_coarse(dur: Duration) {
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

/// Sleeps `dur` with sub-50 us precision: [`sleep_coarse`] up to the last
/// `tail`, then a spin to the exact deadline. Returns at once on zero.
pub(crate) fn sleep_precise_tail(dur: Duration, tail: Duration) {
    if dur.is_zero() {
        return;
    }
    let deadline = Instant::now() + dur;
    let (coarse, _) = sleep_spin_split(dur, tail);
    sleep_coarse(coarse);
    while Instant::now() < deadline {
        std::hint::spin_loop();
    }
}

/// [`sleep_precise_tail`] with the frame waits' fixed tail ([`SPIN_MARGIN`]).
#[allow(dead_code)]
pub(crate) fn sleep_precise(dur: Duration) {
    sleep_precise_tail(dur, SPIN_MARGIN);
}

fn sleep_spin_split(wait: Duration, margin: Duration) -> (Duration, Duration) {
    let tail = wait.min(margin);
    (wait - tail, tail)
}

/// Keep the target fixed even if the thread was preempted after planning.
/// Return time blocked and lateness separately, including coarse overshoot.
fn wait_until(
    deadline: Instant,
    adaptive_us: Option<&AtomicU64>,
    mut now: impl FnMut() -> Instant,
    sleep: impl FnOnce(Duration),
) -> (Duration, Duration) {
    let start = now();
    if start >= deadline {
        return (Duration::ZERO, start.duration_since(deadline));
    }
    let margin = adaptive_us.map_or(SPIN_MARGIN, |us| {
        Duration::from_micros(us.load(Ordering::Relaxed))
    });
    let (coarse, _) = sleep_spin_split(deadline - start, margin);
    if !coarse.is_zero() {
        sleep(coarse);
        if let Some(us) = adaptive_us {
            let overshoot = now().duration_since(start).saturating_sub(coarse);
            let next = next_spin_margin(margin, overshoot);
            us.store(next.as_micros() as u64, Ordering::Relaxed);
        }
    }
    loop {
        let end = now();
        if end >= deadline {
            return (end - start, end - deadline);
        }
        std::hint::spin_loop();
    }
}

/// Rebase a clock's phase on a missed tick (`LARP_FLIP_REBASE`, default on;
/// `=0` keeps the boot-time grid). With the grid fixed, a frame that ends
/// past its tick returns at once but the next deadline is still the grid's
/// next point, however soon: a 45 ms spike at a 60 FPS cap shows as
/// 16.7 -> 45 -> 5 -> 16.7 ms, a second jolt after the first. Rebased, the
/// clock's origin moves to the late flip, so the next one comes a whole
/// interval after it: one step back to the cap and no short frame. Below the
/// cap every flip misses and returns at once either way (no latency added).
/// Only blocking waits rebase; a poll (time-out shorter than an interval)
/// and a time-out never move the clock.
fn flip_rebase() -> bool {
    static ON: LazyLock<bool> =
        LazyLock::new(|| default_on(std::env::var("LARP_FLIP_REBASE").ok().as_deref()));
    *ON
}

/// Whether the presentation window has the focus (`crate::host`
/// `WM_ACTIVATE`, [`set_window_focused`]). Starts focused, so headless and
/// automated runs never throttle.
static WINDOW_FOCUSED: AtomicBool = AtomicBool::new(true);
/// The frame interval while unfocused, in microseconds (`LARP_UNFOCUSED_FPS`,
/// [`apply_unfocused_fps`]); 0: no cap.
static UNFOCUSED_CAP_US: AtomicU64 = AtomicU64::new(0);
static UNFOCUSED_CAP_INIT: std::sync::Once = std::sync::Once::new();

fn fps_to_interval_us(fps: u32) -> u64 {
    let fps = u64::from(fps.max(1));
    (1_000_000 + fps / 2) / fps
}

/// `LARP_UNFOCUSED_FPS`: unset / empty / `0` / `off` / `false` / `no` ->
/// `None` (no cap, the default, so unfocused benchmarks never throttle);
/// `1..=1000` -> `Some(fps)`.
fn parse_unfocused_fps(raw: Option<&str>) -> Option<u32> {
    let s = raw?.trim();
    if s.is_empty() || ["0", "off", "false", "no"].iter().any(|w| s.eq_ignore_ascii_case(w)) {
        return None;
    }
    s.parse::<u32>().ok().filter(|v| (1..=1000).contains(v))
}

fn unfocused_cap_us() -> u64 {
    UNFOCUSED_CAP_INIT.call_once(|| {
        if let Some(fps) = parse_unfocused_fps(std::env::var("LARP_UNFOCUSED_FPS").ok().as_deref()) {
            let us = fps_to_interval_us(fps);
            UNFOCUSED_CAP_US.store(us, Ordering::Release);
            tracing::info!(fps, interval_us = us, "frame interval: unfocused FPS cap armed (LARP_UNFOCUSED_FPS)");
        }
    });
    UNFOCUSED_CAP_US.load(Ordering::Acquire)
}

/// The interval the clocks run at: `base`, or the unfocused cap's if the
/// window is unfocused and that is longer.
fn interval_for_focus(base: Duration, focused: bool, unfocused_cap_us: u64) -> Duration {
    if focused || unfocused_cap_us == 0 {
        base
    } else {
        base.max(Duration::from_micros(unfocused_cap_us))
    }
}

/// Whether frame waits are now held to the unfocused cap: they sleep
/// without a spin tail then, handing the CPU back.
pub(crate) fn unfocused_throttled() -> bool {
    !WINDOW_FOCUSED.load(Ordering::Relaxed) && unfocused_cap_us() != 0
}

/// Applies an unfocused FPS cap at runtime (`None` or `Some(0)`: none).
pub fn apply_unfocused_fps(fps: Option<u32>) {
    unfocused_cap_us();
    let us = fps.filter(|&f| f > 0).map_or(0, fps_to_interval_us);
    if UNFOCUSED_CAP_US.swap(us, Ordering::AcqRel) != us {
        clock().refocus();
    }
}

/// The presentation window gained (`true`) or lost the focus
/// (`crate::host`'s `WM_ACTIVATE` / `WM_ACTIVATEAPP`).
pub(crate) fn set_window_focused(focused: bool) {
    if WINDOW_FOCUSED.swap(focused, Ordering::AcqRel) != focused && unfocused_cap_us() != 0 {
        clock().refocus();
    }
}

/// Whole-refresh VSync hold period in nanoseconds (0: off; adapted from
/// larp-more-better v0.6.3, GPL-3.0-or-later). Shortens the software clock
/// slightly under `k` display VBlanks so `Present(k, 0)` owns cadence without
/// fighting the software timer.
static VBLANK_HOLD_NS: AtomicU64 = AtomicU64::new(0);

#[inline]
fn held_to_vblanks(interval: Duration) -> Duration {
    match VBLANK_HOLD_NS.load(Ordering::Acquire) {
        0 => interval,
        ns => interval.min(Duration::from_nanos(ns)),
    }
}

/// The active paced frame interval before any VBlank hold shortening.
pub(crate) fn paced_interval() -> Duration {
    let base = clock().base.unwrap_or(SIXTIETH);
    interval_for_focus(base, WINDOW_FOCUSED.load(Ordering::Relaxed), unfocused_cap_us())
}

/// Applies or clears the whole-refresh VSync hold period (`host::vblanks`).
pub(crate) fn hold_to_vblanks(period: Option<Duration>) {
    let ns = period.map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX).max(1));
    if VBLANK_HOLD_NS.load(Ordering::Acquire) != ns {
        let mut guard = clock();
        if VBLANK_HOLD_NS.swap(ns, Ordering::AcqRel) != ns {
            if guard.timer.is_some() {
                let base = guard.base.unwrap_or(SIXTIETH);
                guard.restart(base);
            }
            tracing::info!(hold_ns = ns, "frame interval: held just under the display's vblanks");
        }
    }
}

fn parse_catch_up(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

fn catch_up() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        let enabled = parse_catch_up(std::env::var("LARP_FRAME_CATCH_UP").ok().as_deref());
        if enabled {
            tracing::info!("frame pacing: LARP_FRAME_CATCH_UP=1, short waits can take the latest missed tick");
        }
        enabled
    })
}

#[derive(Clone, Copy)]
struct Clock {
    start: Instant,
    interval: Duration,
    /// The tick number at `start` (ticks go on across interval changes).
    first: u64,
    earliest: Option<Instant>,
    /// Move `start` to a missed tick's deadline ([`flip_rebase`]).
    rebase: bool,
    /// An opted-in short poll may consume a missed tick once.
    catch_up: bool,
}

struct FrameWait {
    tick: u64,
    deadline: Instant,
    timed_out: bool,
    smooth: bool,
}

impl Clock {
    fn next_tick(&self, now: Instant, last: u64) -> Option<(u64, Instant, bool)> {
        let elapsed = now.saturating_duration_since(self.start).as_nanos();
        let interval = self.interval.as_nanos().max(1);
        let after = last.checked_add(1)?;
        let tick = self.first.checked_add(u64::try_from(elapsed / interval).ok()?)?.checked_add(1)?.max(after);
        let at = u128::from(tick - self.first).checked_mul(interval)?;
        let next = self.start.checked_add(Duration::from_nanos(u64::try_from(at).ok()?))?;
        Some((tick, next, tick > after))
    }

    fn plan(&mut self, now: Instant, last: u64, limit: Duration, smooth: bool, replay: bool) -> FrameWait {
        let expired = |tick, deadline| FrameWait { tick, deadline, timed_out: true, smooth: false };
        let Some((tick, next, missed)) = self.next_tick(now, last) else {
            return expired(last, now);
        };
        let Some(timeout) = now.checked_add(limit) else {
            return expired(last, now);
        };
        // Only full waits are synthetic. A replay can run many ticks ahead
        // of wall time, even beyond the caller's normal timeout.
        if replay && limit >= self.interval {
            return FrameWait { tick: tick - u64::from(missed), deadline: now, timed_out: false, smooth: false };
        }
        // A poll normally needs enough time for the next deadline, even
        // when late. Catch-up skips the backlog without rebasing a poll.
        if next > timeout && !(missed && self.catch_up) {
            return expired(tick, timeout);
        }
        let mut deadline = if missed { now } else { next };
        let smooth = smooth && limit >= self.interval;
        if smooth {
            // Recover at most a quarter interval per flip, without moving the clock's origin.
            deadline = deadline.max(self.earliest.unwrap_or(now).min(timeout));
            self.earliest = deadline.checked_add(self.interval - self.interval / 4);
        }
        let tick = tick - u64::from(missed);
        if missed && self.rebase && limit >= self.interval {
            // The next tick is a whole interval after this late one.
            self.start = deadline;
            self.first = tick;
        }
        FrameWait {
            tick,
            deadline,
            timed_out: false,
            smooth,
        }
    }
}

type Clocks = [Clock; LAST.len()];
// Stays opt-in (A/B: frametime regressions, README). It only binds when a flip
// would come less than 3/4 of an interval after the previous one: a frame that
// missed its tick by more than a quarter interval at the cap, or one shorter
// than 3/4 interval below it. Below the cap (e.g. 35-40 FPS with a 60 FPS
// interval) every flip misses and returns at once (`deadline = now`), so
// neither this nor the wait's precision touches frame-to-frame variance there:
// that comes from the frame's own CPU time (the submission's `thin_wait`).
static SMOOTH: LazyLock<bool> =
    LazyLock::new(|| std::env::var("LARP_SMOOTH_FRAME_PACING").as_deref() == Ok("1"));

/// A cap applied from F10, while the title may still ask for the old one.
#[derive(Clone, Copy)]
struct Live {
    interval: Duration,
    /// The last frame of the protection.
    until: u64,
    /// The interval before the change: what a stale request asks for.
    stale: Option<Duration>,
}

/// A frame's length at `fps`, rounded to the microsecond.
fn interval_of(fps: u32) -> Duration {
    Duration::from_micros((1_000_000u64 + u64::from(fps) / 2) / u64::from(fps))
}

// Change the cap and restart the clock under the same lock. A concurrent
// SetFrameIntervalX must not restore an interval chosen before an F10 edit.
#[derive(Default)]
struct FrameClock {
    /// One clock per event kind (Tequila: per-kind absolute deadlines).
    timer: Option<Clocks>,
    /// The interval the clocks were last restarted with, before the
    /// unfocused cap ([`interval_for_focus`]).
    base: Option<Duration>,
    configured_fps: Option<u32>,
    live: Option<Live>,
    mip_sample: Option<mip_limits::Sample>,
}

static CLOCK: Mutex<FrameClock> = Mutex::new(FrameClock {
    timer: None,
    base: None,
    configured_fps: None,
    live: None,
    mip_sample: None,
});
static FRAME: AtomicU64 = AtomicU64::new(0);

/// Remember the effective setting at boot without starting the title's clock.
pub fn configure_fps(fps: Option<u32>) {
    clock().configured_fps = fps;
}

/// Apply a live F10 cap immediately, including the title's commit window.
pub fn apply_live_fps(fps: Option<u32>) {
    clock().apply(fps, None, current());
}

/// Returning to the title's own value still needs the brief commit
/// protection, but must not leave a configured cap behind.
pub fn restore_title_fps(fps: Option<u32>) {
    clock().apply(None, fps, current());
}

impl FrameClock {
    fn apply(&mut self, configured: Option<u32>, title: Option<u32>, frame: u64) {
        self.configured_fps = configured;
        let Some(fps) = configured.or(title).filter(|&f| f > 0) else {
            self.live = None;
            return;
        };
        let interval = interval_of(fps);
        // The title reads the previous value just before committing the
        // changed settings block. Absorb stale requests for four frames (#219).
        self.live = Some(Live { interval, until: frame.saturating_add(4), stale: self.base });
        self.restart(interval);
        tracing::info!(fps, ?interval, "frame interval: applied live frame_rate setting");
    }

    fn restart(&mut self, base: Duration) {
        self.base = Some(base);
        let paced =
            interval_for_focus(base, WINDOW_FOCUSED.load(Ordering::Relaxed), unfocused_cap_us());
        let interval = held_to_vblanks(paced);
        // A new interval starts from now, after the last tick handed out.
        let first = LAST.iter().map(|t| t.load(Ordering::Relaxed)).max().unwrap_or(0);
        let clock = Clock {
            start: Instant::now(),
            interval,
            first,
            earliest: None,
            rebase: flip_rebase(),
            catch_up: catch_up(),
        };
        self.timer = Some([clock; LAST.len()]);
        crate::reflex::frame_limit(paced);
    }

    /// The focus or the unfocused cap changed: running clocks restart at the
    /// interval for it. Clocks not started yet start right at their first wait.
    fn refocus(&mut self) {
        if self.timer.is_some() {
            let base = self.base.unwrap_or(SIXTIETH);
            self.restart(base);
            tracing::info!(
                focused = WINDOW_FOCUSED.load(Ordering::Relaxed),
                interval = ?self.timer.as_ref().map(|t| t[0].interval),
                "frame interval: window focus changed"
            );
        }
    }

    fn effective_interval_us(&self, asked_us: u32, frame: u64) -> Duration {
        if let Some(live) = self.live && frame <= live.until {
            let asked = Duration::from_micros(u64::from(asked_us));
            // Above 60 a slower request that is not the stale one is the
            // title's own (a 30 FPS cutscene that starts right after the
            // change): absorbed, the cutscene would run at the cap. From VODKA.
            let own = live.interval < SIXTIETH
                && asked > live.interval
                && asked_us != 16_667
                && live.stale.is_some_and(|old| old != asked);
            if !own {
                return live.interval;
            }
        }
        match (asked_us, self.configured_fps) {
            // Adapted from @Anon0ne's #1073. Series S can request 60 Hz for a
            // configured 40 FPS at boot and on later display commits (#1023).
            // Cover the same 60 Hz fallback for the 25 FPS cap.
            (16_667, Some(fps @ (25 | 40))) => interval_of(fps),
            // The title never asks for more than 60 Hz, whatever its limit.
            // Slower requests (30 FPS sequences) stay the title's.
            (16_667, Some(fps)) if fps > 60 => interval_of(fps),
            (0, _) => SIXTIETH,
            (us, _) => Duration::from_micros(u64::from(us)),
        }
    }
}

fn clock() -> std::sync::MutexGuard<'static, FrameClock> {
    CLOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Device method: a frame every `length` microseconds. The period is how
/// many intervals a frame may take to reach the display (pipeline depth),
/// not part of the rate.
pub(crate) extern "system" fn set_interval(
    _: This,
    _output: This,
    length: u32,
    _period: u32,
    _flags: u32,
) -> HRESULT {
    let interval = {
        let mut clock = clock();
        let interval = clock.effective_interval_us(length, current());
        clock.restart(interval);
        interval
    };
    tracing::info!(?interval, asked_us = length, "frame interval: asked by the title");
    S_OK
}

fn issues_token(kind: u32, hr: HRESULT, flags: u32) -> bool {
    kind == ORIGIN && (hr == S_OK || flags & TOKEN_ON_TIMEOUT != 0)
}

#[cfg(feature = "replay")]
fn unpaced() -> bool {
    static ACTIVE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ACTIVE.get_or_init(|| {
        let active = std::env::var("LARP_REPLAY_UNPACED").as_deref() == Ok("1");
        if active {
            tracing::warn!("CPU diagnostic: bypassing blocking frame-event waits, title simulation unchanged");
        }
        active
    })
}

/// Device method: events are scheduled at every tick.
pub(crate) extern "system" fn schedule(
    _: This,
    _kind: u32,
    _offset: u32,
    _list: *const u8,
    _flags: u32,
) -> HRESULT {
    S_OK
}

/// Frames begun so far (frame waits that ended).
pub fn current() -> u64 {
    FRAME.load(Ordering::Relaxed)
}

/// Per event kind (origin, vblank, flip and later kinds): the last tick a
/// wait for it ended on.
static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Device method: blocks until the next tick (or the time-out); an origin
/// wait then hands out the new frame's token. Other events keep the token
/// the title passes. By default all event kinds share the same fixed cadence.
pub(crate) extern "system" fn wait(
    _: This,
    kind: u32,
    timeout_ms: u32,
    _list: *const u8,
    flags: u32,
    token: *mut u64,
) -> HRESULT {
    larp_tracy::title_thread_name("title: waits for frame events");
    crate::busythreads::here(crate::busythreads::Role::FrameEvents);
    let _zones = crate::submitzones::enter(crate::submitzones::Place::FrameWait);
    let origin = kind == ORIGIN;
    let index = (kind as usize).min(LAST.len() - 1);
    let last = &LAST[index];
    let limit = Duration::from_millis(u64::from(timeout_ms));
    let smooth = !origin && *SMOOTH;
    #[cfg(feature = "replay")]
    let replay = unpaced();
    #[cfg(not(feature = "replay"))]
    let replay = false;
    let (wait, poll, planned_at) = {
        let mut clocks = clock();
        let now = Instant::now();
        let FrameClock { timer, base, .. } = &mut *clocks;
        let clocks = timer.get_or_insert_with(|| {
            *base = Some(SIXTIETH);
            let interval = held_to_vblanks(interval_for_focus(
                SIXTIETH,
                WINDOW_FOCUSED.load(Ordering::Relaxed),
                unfocused_cap_us(),
            ));
            crate::reflex::frame_limit(interval);
            [Clock {
                start: now,
                interval,
                first: 0,
                earliest: None,
                rebase: flip_rebase(),
                catch_up: catch_up(),
            }; LAST.len()]
        });
        let event = &mut clocks[index];
        let wait = event.plan(now, last.load(Ordering::Relaxed), limit, smooth, replay);
        (wait, limit < event.interval, now)
    };
    let _timed = crate::framewaits::call(if poll {
        crate::framewaits::Call::EventPoll
    } else {
        crate::framewaits::Call::EventWait
    });
    let adaptive_us = (wait.smooth || adaptive_spin()).then_some(&SPIN_US[index]);
    let (blocked, _late) = if wait.deadline <= planned_at {
        (Duration::ZERO, Duration::ZERO)
    } else if unfocused_throttled() {
        // In the background: no spin tail, the CPU goes back to the system.
        let start = Instant::now();
        sleep_coarse(wait.deadline.saturating_duration_since(start));
        let end = Instant::now();
        (end - start, end.saturating_duration_since(wait.deadline))
    } else {
        wait_until(wait.deadline, adaptive_us, Instant::now, sleep_coarse)
    };
    let wait_us = blocked.as_micros() as u64;
    crate::framewaits::slept(wait_us);
    crate::reflex::note_wait(crate::host::HITCH_FRAME_WAIT, wait_us);
    crate::host::note_hitch_us(crate::host::HITCH_FRAME_WAIT, wait_us);
    let hr = if wait.timed_out {
        TIMEOUT
    } else {
        last.fetch_max(wait.tick, Ordering::Relaxed);
        S_OK
    };
    #[cfg(feature = "diagnostics")]
    {
        use crate::copystat::{C, add};
        add(C::PaceWaits, 1);
        add(C::PaceUs, wait_us);
    }
    // A frame begun on a time-out takes no tick: its flip still does.
    if issues_token(kind, hr, flags) {
        // Tokens count frames (consecutive), not ticks.
        let frame = FRAME.fetch_add(1, Ordering::Relaxed) + 1;
        crate::estimate::tick();
        // The title's frame as it begins one: the origin event's new token.
        larp_tracy::frame_mark_named!("title frame (origin event)");
        crate::sharpen::trim_disabled();
        crate::framewarp::WarpWork::trim_disabled();
        crate::host::tick();
        crate::cardmem::pressure_tick(frame);
        mip_limits::frame();
        crate::stall::start();
        // The frame is taken here; its submission is marked as beginning
        // after the flip's wait below, so the pacer's sleep is not counted
        // as the title's submission.
        crate::reflex::frame_origin();
        if !token.is_null() {
            // SAFETY: checked non-null; the title passes its token.
            unsafe { token.write(frame) };
        }
    } else if !origin && hr == S_OK {
        // The blocking wait before the present (the flip) has slept: the
        // frame's submission begins now, as Reflex is to count it.
        crate::reflex::submit_begin();
    }
    #[cfg(feature = "diagnostics")]
    tracing::trace!(
        kind,
        timeout_ms,
        flags,
        hr,
        tick = wait.tick,
        planned_us = wait.deadline.saturating_duration_since(planned_at).as_micros() as u64,
        blocked_us = wait_us,
        late_us = _late.as_micros() as u64,
        frame = current(),
        "frame wait: returned"
    );
    hr
}

/// Device method: no statistics are kept, so none are returned.
pub(crate) extern "system" fn statistics(
    _: This,
    _token: u64,
    _kinds: u32,
    count: *mut u32,
    _out: *mut u8,
) -> HRESULT {
    if !count.is_null() {
        // SAFETY: checked non-null.
        unsafe { count.write(0) };
    }
    S_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_spin_split_keeps_zero_overhead_and_caps_spin_tail_at_1500us() {
        let split = |wait| sleep_spin_split(wait, SPIN_MARGIN);
        assert_eq!(split(Duration::ZERO), (Duration::ZERO, Duration::ZERO));
        assert_eq!(
            split(Duration::from_micros(500)),
            (Duration::ZERO, Duration::from_micros(500))
        );
        assert_eq!(
            split(Duration::from_micros(1500)),
            (Duration::ZERO, Duration::from_micros(1500))
        );
        assert_eq!(
            split(Duration::from_micros(1501)),
            (Duration::from_micros(1), Duration::from_micros(1500))
        );
        assert_eq!(
            split(SIXTIETH),
            (
                Duration::from_micros(16_667 - 1500),
                Duration::from_micros(1500)
            )
        );

        assert_eq!(wait_until(Instant::now(), None, Instant::now, |_| panic!()).0, Duration::ZERO);
    }

    #[test]
    fn sleep_precise_zero_returns_immediately() {
        let t = Instant::now();
        for _ in 0..1000 {
            sleep_precise(Duration::ZERO);
        }
        assert!(t.elapsed() < Duration::from_millis(50));
    }

    #[test]
    fn sleep_precise_reaches_deadline() {
        for target in [Duration::from_micros(300), Duration::from_millis(3), Duration::from_millis(5)] {
            let t = Instant::now();
            sleep_precise(target);
            let elapsed = t.elapsed();
            assert!(elapsed >= target, "woke early: {elapsed:?} < {target:?}");
        }
        let t = Instant::now();
        sleep_precise_tail(Duration::from_millis(4), Duration::ZERO);
        assert!(t.elapsed() >= Duration::from_millis(4), "a zero tail still ends at the deadline");
    }

    #[test]
    fn high_resolution_coarse_sleep_waits_at_least_its_time() {
        let target = Duration::from_millis(2);
        let t = Instant::now();
        sleep_coarse(target);
        // The waitable timer never fires early; the fallback Sleep neither.
        assert!(t.elapsed() + Duration::from_micros(100) >= target);
        sleep_coarse(Duration::ZERO);
    }

    #[test]
    fn unfocused_fps_parses_off_words_and_bounds() {
        for off in [None, Some(""), Some(" "), Some("0"), Some("off"), Some("FALSE"), Some("no")] {
            assert_eq!(parse_unfocused_fps(off), None, "{off:?}");
        }
        assert_eq!(parse_unfocused_fps(Some(" 30 ")), Some(30));
        assert_eq!(parse_unfocused_fps(Some("1000")), Some(1000));
        assert_eq!(parse_unfocused_fps(Some("1001")), None);
        assert_eq!(parse_unfocused_fps(Some("abc")), None);
        assert_eq!(fps_to_interval_us(30), 33_333);
        assert_eq!(fps_to_interval_us(60), 16_667);
    }

    #[test]
    fn unfocused_cap_only_lengthens_the_interval_while_unfocused() {
        let base = Duration::from_micros(16_667);
        assert_eq!(interval_for_focus(base, true, 33_333), base, "focused: never throttled");
        assert_eq!(interval_for_focus(base, false, 0), base, "no cap: never throttled");
        assert_eq!(interval_for_focus(base, false, 33_333), Duration::from_micros(33_333));
        // A cap above the title's own rate never speeds it up.
        assert_eq!(interval_for_focus(Duration::from_micros(40_000), false, 33_333), Duration::from_micros(40_000));
    }

    fn test_clock() -> Clock {
        Clock {
            start: Instant::now(),
            interval: Duration::from_millis(10),
            first: 40,
            earliest: None,
            rebase: false,
            catch_up: false,
        }
    }

    fn rebasing_clock() -> Clock {
        Clock { rebase: true, ..test_clock() }
    }

    /// Flips for frames of `work` each, a flip waiting out its deadline:
    /// the times between consecutive flips.
    fn flip_gaps(mut clock: Clock, work: &[Duration], smooth: bool) -> Vec<Duration> {
        let mut now = clock.start;
        let mut last = clock.first;
        let mut flips = vec![now];
        for &w in work {
            now += w;
            let wait = clock.plan(now, last, Duration::from_millis(100), smooth, false);
            assert!(!wait.timed_out);
            assert!(wait.tick > last, "a tick repeats");
            assert!(wait.deadline >= now);
            now = wait.deadline;
            last = wait.tick;
            flips.push(now);
        }
        flips.windows(2).map(|f| f[1] - f[0]).collect()
    }

    #[test]
    fn catch_up_is_opt_in_and_polls_consume_only_the_latest_missed_tick() {
        for value in [None, Some("0"), Some("on"), Some("true"), Some("2"), Some("1"), Some(" 1 ")] {
            let enabled = parse_catch_up(value);
            assert_eq!(enabled, matches!(value, Some("1" | " 1 ")));
            for rebase in [true, false] {
                let mut clock = Clock { catch_up: enabled, rebase, ..test_clock() };
                let start = clock.start;
                let late = start + Duration::from_millis(37);
                let poll = clock.plan(late, 40, Duration::ZERO, true, false);
                assert_eq!(poll.timed_out, !enabled);
                assert_eq!((clock.start, clock.first, clock.earliest), (start, 40, None));
                if enabled {
                    assert_eq!((poll.tick, poll.deadline), (43, late));
                    assert!(clock.plan(late, poll.tick, Duration::ZERO, false, false).timed_out);
                }
                let flip = clock.plan(late, 40, clock.interval, false, false);
                assert!(!flip.timed_out);
                assert_eq!((flip.tick, flip.deadline), (43, late));
                assert_eq!(clock.start, if rebase { late } else { start });
            }
        }
    }

    #[test]
    fn flip_rebase_switch_is_default_on() {
        assert!(default_on(None));
        assert!(!default_on(Some("0")));
        assert!(!default_on(Some("off")));
    }

    #[test]
    fn a_spike_at_the_cap_recovers_in_one_step_with_no_short_frame() {
        let us = Duration::from_micros;
        let interval = SIXTIETH;
        // At a 60 FPS cap with 10 ms frames, one of 45 ms, then 10 ms again.
        let mut work = vec![us(10_000); 4];
        work.push(us(45_000));
        work.extend([us(10_000); 6]);
        for smooth in [false, true] {
            let gaps = flip_gaps(Clock { interval, ..rebasing_clock() }, &work, smooth);
            for (i, &gap) in gaps.iter().enumerate() {
                if i == 4 {
                    // The spike itself: as long as it took from the flip
                    // before, and no longer.
                    assert_eq!(gap, us(45_000), "smooth={smooth}");
                } else {
                    assert_eq!(gap, interval, "smooth={smooth} flip {i}: {gaps:?}");
                }
            }
            // The boot-time grid shows the second jolt the rebase removes.
            let grid = flip_gaps(Clock { interval, ..test_clock() }, &work, smooth);
            assert!(grid.iter().any(|&g| g < interval - us(1000)), "smooth={smooth}: {grid:?}");
        }
    }

    #[test]
    fn a_rebased_clock_hands_out_rising_ticks_and_full_intervals_after_misses() {
        let ms = Duration::from_millis;
        let mut clock = rebasing_clock();
        let start = clock.start;
        let missed = clock.plan(start + ms(39), 41, ms(50), false, false);
        assert!(!missed.timed_out);
        assert_eq!((missed.tick, missed.deadline), (43, start + ms(39)));
        assert_eq!((clock.start, clock.first), (start + ms(39), 43));
        let next = clock.plan(start + ms(40), missed.tick, ms(50), false, false);
        assert_eq!((next.tick, next.deadline), (44, start + ms(49)));
        // A second miss rebases again; ticks keep rising past the old grid's.
        let late = clock.plan(start + ms(75), next.tick, ms(50), false, false);
        assert_eq!((late.tick, late.deadline), (46, start + ms(75)));
        let after = clock.plan(start + ms(76), late.tick, ms(50), false, false);
        assert_eq!((after.tick, after.deadline), (47, start + ms(85)));
    }

    #[test]
    fn returning_from_below_the_cap_takes_one_full_interval() {
        // GPU-bound at 35-40 FPS under a 60 FPS cap, then light again.
        let us = Duration::from_micros;
        for smooth in [false, true] {
            let work = [25_000, 28_000, 26_000, 9_000, 9_000, 9_000].map(us);
            let gaps = flip_gaps(Clock { interval: SIXTIETH, ..rebasing_clock() }, &work, smooth);
            // Below the cap: as the frames came, nothing added.
            assert_eq!(gaps[..3], work[..3], "smooth={smooth}");
            // Back at the cap: whole intervals at once.
            assert!(gaps[3..].iter().all(|&g| g == SIXTIETH), "smooth={smooth}: {gaps:?}");
        }
    }

    #[test]
    fn rebase_never_moves_the_clock_for_a_poll_a_time_out_or_an_on_time_tick() {
        let ms = Duration::from_millis;
        let mut clock = rebasing_clock();
        let start = clock.start;
        // On time: no miss.
        let on_time = clock.plan(start + ms(7), 40, ms(50), false, false);
        assert_eq!((on_time.tick, on_time.deadline), (41, start + ms(10)));
        assert_eq!((clock.start, clock.first), (start, 40));
        // A poll that finds a missed tick returns it at once and keeps the grid.
        let poll = clock.plan(start + ms(27), 41, ms(3), false, false);
        assert!(!poll.timed_out);
        assert_eq!((poll.tick, poll.deadline), (42, start + ms(27)));
        assert_eq!((clock.start, clock.first), (start, 40));
        // A time-out.
        let out = clock.plan(start + ms(31), 43, ms(2), false, false);
        assert!(out.timed_out);
        assert_eq!((clock.start, clock.first), (start, 40));
    }

    #[test]
    fn repeated_oversleep_at_90_fps_recovers_on_the_next_absolute_tick() {
        for rebase in [false, true] {
            repeated_oversleep_at_90_fps(rebase);
        }
    }

    fn repeated_oversleep_at_90_fps(rebase: bool) {
        let us = Duration::from_micros;
        let mut clock = Clock { rebase, ..test_clock() };
        clock.interval = us(11_111);
        let mut now = clock.start;
        let mut margin = SPIN_MARGIN;
        for (i, late) in [200, 0, 0].into_iter().enumerate() {
            let last = clock.first + i as u64;
            let wait = clock.plan(now, last, clock.interval, true, false);
            assert!(wait.smooth);
            assert_eq!(wait.tick, last + 1);
            assert_eq!(wait.deadline, clock.start + clock.interval * (i as u32 + 1));
            let (sleep, _) = sleep_spin_split(wait.deadline - now, margin);
            let wake = now + sleep + us(1700);
            margin = next_spin_margin(margin, wake - now - sleep);
            now = wake.max(wait.deadline);
            assert_eq!(now - wait.deadline, us(late));
        }
    }

    #[test]
    fn spin_margin_caps_a_stall_and_decays_after_accurate_sleeps() {
        let mut margin = next_spin_margin(SPIN_MARGIN, Duration::MAX);
        assert_eq!(margin, Duration::from_millis(2));
        for _ in 0..32 {
            margin = next_spin_margin(margin, Duration::ZERO);
        }
        assert_eq!(margin, SPIN_FLOOR);
        assert_eq!(sleep_spin_split(SIXTIETH, margin).0, SIXTIETH - margin);
    }

    #[test]
    fn adaptive_spin_covers_any_overshoot_up_to_the_cap_at_once() {
        let us = Duration::from_micros;
        for margin in [SPIN_FLOOR, us(800), SPIN_MARGIN, us(2000)] {
            for overshoot in [us(0), us(300), us(450), us(1200), us(1899)] {
                let next = next_spin_margin(margin, overshoot);
                // The next sleep ends early enough for the same overshoot.
                assert!(next >= overshoot + us(100), "{margin:?} {overshoot:?}");
                assert!((SPIN_FLOOR..=us(2000)).contains(&next));
                // Never sheds more than an eighth per sleep.
                assert!(next >= (margin - margin / 8).max(SPIN_FLOOR));
            }
        }
    }

    #[test]
    fn adaptive_spin_switch_is_default_on() {
        for asked in [None, Some(""), Some("1"), Some("on"), Some("auto")] {
            assert!(default_on(asked));
        }
        for asked in ["0", "off", "OFF", "false", " no "] {
            assert!(!default_on(Some(asked)));
        }
    }

    #[test]
    fn below_the_cap_every_flip_returns_at_once_and_smoothing_never_binds() {
        // 60 FPS interval, frames of 25-28 ms (35-40 FPS): each flip has
        // missed its tick, so neither mode waits and both hand out the same
        // spacing as the frames themselves.
        let us = Duration::from_micros;
        for (smooth, rebase) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut clock = Clock { rebase, ..test_clock() };
            clock.interval = SIXTIETH;
            let mut now = clock.start;
            let mut last = clock.first;
            for work in [25_000, 28_000, 25_500, 26_000, 27_000, 25_000] {
                now += us(work);
                let wait = clock.plan(now, last, Duration::from_millis(100), smooth, false);
                assert!(!wait.timed_out);
                assert_eq!(wait.deadline, now, "smooth={smooth}");
                last = wait.tick;
            }
        }
    }

    #[test]
    fn absolute_deadlines_do_not_drift_or_repeat_a_tick() {
        for (smooth, rebase) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut clock = Clock { rebase, ..test_clock() };
            let start = clock.start;
            let limit = Duration::from_millis(50);
            let first = clock.plan(start + Duration::from_millis(7), 40, limit, smooth, false);
            assert_eq!(first.smooth, smooth);
            assert_eq!(first.tick, 41);
            assert_eq!(first.deadline, start + Duration::from_millis(10));
            let next = clock.plan(first.deadline - Duration::from_micros(1), 41, limit, smooth, false);
            assert_eq!(next.tick, 42);
            assert_eq!(next.deadline, start + Duration::from_millis(20));
            assert_eq!((clock.start, clock.first), (start, 40));
        }
    }

    #[test]
    fn first_missed_tick_returns_immediately_and_smoothing_limits_catch_up() {
        for smooth in [false, true] {
            let mut clock = test_clock();
            let start = clock.start;
            let late = start + Duration::from_millis(39);
            let limit = Duration::from_millis(50);
            let missed = clock.plan(late, 41, limit, smooth, false);
            assert!(!missed.timed_out);
            assert_eq!(missed.tick, 43);
            assert_eq!(missed.deadline, late);

            let ready = late + Duration::from_micros(500);
            let next = clock.plan(ready, missed.tick, limit, smooth, false);
            assert_eq!(next.tick, 44);
            let expected_us = if smooth { 46_500 } else { 40_000 };
            assert_eq!(next.deadline, start + Duration::from_micros(expected_us));
            assert_eq!(clock.start, start);
        }
    }

    #[test]
    fn consecutive_missed_ticks_keep_minimum_spacing_and_recover() {
        let mut clock = test_clock();
        let start = clock.start;
        let ms = Duration::from_millis;
        let first = clock.plan(start + ms(39), 41, ms(50), true, false);
        let second = clock.plan(start + ms(41), first.tick, ms(50), true, false);
        assert_eq!(second.tick, 44);
        assert_eq!(
            second.deadline - first.deadline,
            Duration::from_micros(7500)
        );
        let third = clock.plan(second.deadline, second.tick, ms(50), true, false);
        let fourth = clock.plan(third.deadline, third.tick, ms(50), true, false);
        let fifth = clock.plan(fourth.deadline, fourth.tick, ms(50), true, false);
        assert_eq!(fifth.deadline, start + ms(70));
        assert_eq!(fifth.tick, 47);
    }

    #[test]
    fn small_repeated_misses_do_not_move_a_later_poll() {
        let mut clock = test_clock();
        let start = clock.start;
        let ms = Duration::from_millis;
        assert_eq!(clock.plan(start + ms(11), 40, ms(50), true, false).tick, 41);
        assert_eq!(clock.plan(start + ms(22), 41, ms(50), true, false).tick, 42);
        let poll = clock.plan(start + ms(29), 42, ms(1), true, false);
        assert!(!poll.timed_out);
        assert_eq!(poll.deadline, start + ms(30));
    }

    #[test]
    fn smoothing_does_not_delay_a_short_poll_after_a_late_flip() {
        let mut clock = test_clock();
        let start = clock.start;
        let ms = Duration::from_millis;
        let late = clock.plan(start + ms(38), 41, ms(50), true, false);
        let poll = clock.plan(start + ms(39), late.tick, ms(1), true, false);
        assert!(!poll.timed_out);
        assert!(!poll.smooth);
        assert_eq!(poll.deadline, start + ms(40));
        assert_eq!(poll.tick, 44);
    }

    #[test]
    fn short_polls_keep_their_timeout_and_never_rebase_the_clock() {
        for rebase in [false, true] {
            short_polls_keep_their_timeout(rebase);
        }
    }

    fn short_polls_keep_their_timeout(rebase: bool) {
        let mut clock = Clock { rebase, ..test_clock() };
        let start = clock.start;
        let now = start + Duration::from_millis(27);
        for limit in [Duration::ZERO, Duration::from_millis(2)] {
            let poll = clock.plan(now, 40, limit, true, false);
            assert!(poll.timed_out);
            assert!(!poll.smooth);
            assert_eq!(poll.deadline, now + limit);
        }
        let boundary = clock.plan(now, 40, Duration::from_millis(3), true, false);
        assert!(!boundary.timed_out);
        assert_eq!(boundary.tick, 42);
        assert_eq!(boundary.deadline, now);
        assert_eq!(clock.start, start);
        assert_eq!(clock.first, 40);
    }

    #[test]
    fn unpaced_probe_leaves_poll_timeouts_and_normal_waits_alone() {
        let mut clock = test_clock();
        let ms = Duration::from_millis;
        let now = clock.start + ms(1);
        for replay in [true, false] {
            let poll = clock.plan(now, 42, ms(3), false, replay);
            assert!(poll.timed_out);
            assert_eq!(poll.deadline, now + ms(3));
            let full = clock.plan(now, 42, ms(10), false, replay);
            assert_eq!(full.timed_out, !replay);
            assert_eq!((full.tick, full.deadline), (43, if replay { now } else { now + ms(10) }));
        }
        assert!(issues_token(ORIGIN, S_OK, 0));
        assert!(!issues_token(ORIGIN, TIMEOUT, 0));
        assert!(issues_token(ORIGIN, TIMEOUT, TOKEN_ON_TIMEOUT));
        assert!(!issues_token(1, S_OK, TOKEN_ON_TIMEOUT));
        assert!(clock.next_tick(now, u64::MAX).is_none());
        clock.first = u64::MAX;
        assert!(clock.next_tick(now, 0).is_none());
    }

    #[test]
    fn deadlines_survive_preemption_and_coarse_overshoot() {
        let mut clock = test_clock();
        let us = Duration::from_micros;
        let at = clock.start + us(2000);
        for (limit, delay, blocked, timeout) in [
            (10000, 0, 8000, false), (10000, 2000, 6000, false), (10000, 6900, 1100, false),
            (10000, 10000, 0, false), (3000, 1000, 2000, true), (3000, 9000, 0, true),
            (8000, 0, 8000, false),
        ] {
            let p = clock.plan(at, 40, us(limit), false, false);
            assert_eq!(p.timed_out, timeout);
            let now = std::cell::Cell::new(at + us(delay));
            let (actual, late) = wait_until(p.deadline, None, || {
                let t = now.get();
                now.set(t + us(1));
                t
            }, |d| now.set(now.get() + d));
            assert_eq!(actual, us(blocked));
            assert_eq!(late, us(delay).saturating_sub(p.deadline - at));
        }
        let time = std::cell::Cell::new(at);
        assert_eq!(
            wait_until(at + us(8000), None, || time.get(), |d| time.set(at + d + us(2000))),
            (us(8500), us(500))
        );
    }

    #[test]
    fn caps_stay_on_the_original_phase() {
        for hz in [25, 30, 40, 60, 120, 240] {
            let interval = Duration::from_micros((1_000_000 + hz / 2) / hz);
            let mut clock = Clock { interval, ..rebasing_clock() };
            let start = clock.start;
            for i in 0..500 {
                let now = start + interval * i + Duration::from_micros(300);
                let last = 40 + u64::from(i);
                let p = clock.plan(now, last, interval, false, false);
                assert_eq!((p.timed_out, p.deadline, p.tick), (false, start + interval * (i + 1), last + 1));
            }
        }
    }

    #[test]
    fn live_fps_override_absorbs_stale_title_set_interval_during_commit() {
        let mut clock = FrameClock::default();
        clock.apply(Some(60), None, 100);
        assert_eq!(clock.effective_interval_us(33_333, 100), SIXTIETH);
        clock.apply(Some(30), None, 100);
        assert_eq!(clock.effective_interval_us(16_667, 104), Duration::from_micros(33_333));
        assert_eq!(clock.effective_interval_us(25_000, 105), Duration::from_millis(25));
    }

    #[test]
    fn frame_rate_25_handles_boot_live_changes_and_title_sequences() {
        let us = Duration::from_micros;
        let mut clock = FrameClock { configured_fps: Some(25), ..Default::default() };
        assert_eq!(clock.effective_interval_us(16_667, 0), us(40_000));
        assert_eq!(clock.effective_interval_us(40_000, 1), us(40_000));
        clock.apply(Some(25), None, 100);
        assert_eq!(clock.base, Some(us(40_000)));
        assert_eq!(clock.effective_interval_us(16_667, 104), us(40_000));
        assert_eq!(clock.effective_interval_us(16_667, 105), us(40_000));
        for asked in [33_333, 50_000] {
            assert_eq!(clock.effective_interval_us(asked, 106), us(asked.into()));
        }
        clock.apply(None, Some(60), 107);
        assert_eq!(clock.effective_interval_us(16_667, 112), SIXTIETH);
    }

    #[test]
    fn configured_40_corrects_only_the_reported_interval_at_boot_and_later() {
        let clock = FrameClock { configured_fps: Some(40), ..Default::default() };
        assert!(clock.timer.is_none());
        assert_eq!(clock.effective_interval_us(16_667, 0), Duration::from_millis(25));
        assert_eq!(clock.effective_interval_us(0, 1), SIXTIETH);
        for us in [8_333, 16_666, 20_000, 25_000, 33_333, 50_000] {
            assert_eq!(clock.effective_interval_us(us, 100), Duration::from_micros(u64::from(us)));
        }
        assert_eq!(clock.effective_interval_us(16_667, 200), Duration::from_millis(25));
        for configured_fps in [None, Some(0), Some(20), Some(30), Some(45), Some(60)] {
            let clock = FrameClock { configured_fps, ..Default::default() };
            assert_eq!(clock.effective_interval_us(16_667, 0), SIXTIETH);
        }
    }

    #[test]
    fn live_40_survives_display_commits_until_changed_or_cleared() {
        let mut clock = FrameClock::default();
        clock.apply(Some(40), None, 100);
        assert_eq!(clock.timer.as_ref().unwrap()[0].interval, Duration::from_millis(25));
        assert_eq!(clock.effective_interval_us(33_333, 104), Duration::from_millis(25));
        assert_eq!(clock.effective_interval_us(33_333, 105), Duration::from_micros(33_333));
        assert_eq!(clock.effective_interval_us(16_667, 200), Duration::from_millis(25));
        clock.apply(Some(60), None, 201);
        assert_eq!(clock.effective_interval_us(25_000, 201), SIXTIETH);
        assert_eq!(clock.effective_interval_us(16_667, 300), SIXTIETH);
        clock.apply(Some(40), None, 301);
        clock.apply(None, None, 302);
        assert_eq!(clock.effective_interval_us(16_667, 302), SIXTIETH);
        clock.apply(Some(40), None, 303);
        clock.apply(None, Some(40), 304);
        assert_eq!(clock.effective_interval_us(16_667, 304), Duration::from_millis(25));
        assert_eq!(clock.effective_interval_us(16_667, 309), SIXTIETH);
    }

    #[test]
    fn caps_above_60_replace_the_titles_60_hz_request_only() {
        for (fps, us) in [(80, 12_500), (100, 10_000), (120, 8_333), (144, 6_944), (240, 4_167)] {
            let clock = FrameClock { configured_fps: Some(fps), ..Default::default() };
            assert_eq!(clock.effective_interval_us(16_667, 0), Duration::from_micros(us));
            // 30 FPS sequences stay at 30.
            assert_eq!(clock.effective_interval_us(33_333, 0), Duration::from_micros(33_333));
            assert_eq!(clock.effective_interval_us(0, 0), SIXTIETH);
        }
        let mut clock = FrameClock::default();
        clock.apply(Some(144), None, 100);
        assert_eq!(clock.effective_interval_us(16_667, 200), Duration::from_micros(6_944));
        clock.apply(None, Some(60), 201);
        assert_eq!(clock.effective_interval_us(16_667, 300), SIXTIETH);
    }

    #[test]
    fn a_30_fps_cutscene_right_after_a_cap_above_60_keeps_its_rate() {
        let mut clock = FrameClock::default();
        clock.restart(SIXTIETH);
        clock.apply(Some(120), None, 100);
        // The stale 60 Hz value and faster requests are absorbed.
        assert_eq!(clock.effective_interval_us(16_667, 101), Duration::from_micros(8_333));
        assert_eq!(clock.effective_interval_us(0, 101), Duration::from_micros(8_333));
        // A slower one is the cutscene's own.
        assert_eq!(clock.effective_interval_us(33_333, 101), Duration::from_micros(33_333));
        // From 30, a 30 FPS request in the window is the stale value.
        let mut clock = FrameClock::default();
        clock.restart(Duration::from_micros(33_333));
        clock.apply(Some(120), None, 100);
        assert_eq!(clock.effective_interval_us(33_333, 104), Duration::from_micros(8_333));
        assert_eq!(clock.effective_interval_us(33_333, 105), Duration::from_micros(33_333));
    }

    #[test]
    fn vblank_hold_shortens_only_clock_schedule_and_restores_on_clear() {
        let prev_ns = VBLANK_HOLD_NS.swap(0, Ordering::AcqRel);
        let base = Duration::from_micros(33_333);
        let mut fc = FrameClock::default();
        fc.restart(base);
        assert_eq!(fc.timer.as_ref().unwrap()[0].interval, base);
        VBLANK_HOLD_NS.store(33_300_000, Ordering::Release);
        fc.restart(base);
        assert_eq!(fc.timer.as_ref().unwrap()[0].interval, Duration::from_micros(33_300));
        // Longer hold never stretches the interval past base.
        VBLANK_HOLD_NS.store(40_000_000, Ordering::Release);
        fc.restart(base);
        assert_eq!(fc.timer.as_ref().unwrap()[0].interval, base);
        VBLANK_HOLD_NS.store(prev_ns, Ordering::Release);
    }
}
