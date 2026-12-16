//! `LARP_SUBMIT_AHEAD` (on by default; `0`, `off`, `false` or `no` turns it
//! off): offloads the title's queue submissions and
//! subsequent queue `Signal`/`Wait` calls onto a dedicated layer thread
//! (`larp-submit-ahead`), preserving strict call order while letting the
//! title's `ExecuteCommandLists` return as soon as host-side command lists are
//! detached.
//!
//! Ported from LarpCity PR #5706 (`LARP_SUBMIT_AHEAD`, GPL-3.0-or-later) and
//! adapted to VODKA's queue (`VecDeque<Held>`, `WAITING_LEN` mirror,
//! `Releaser::Queue` pass accounting).
//!
//! What runs where:
//! - On the title's thread, at `ExecuteCommandLists`: what touches the title's
//!   lists (`crate::list::detach`, `detach_parts` from the first list cut at a
//!   memory-value wait, and frame-generation's note of an upscaler dispatch).
//!   The title may reset its lists immediately once the call returns: the
//!   detached host sides (`crate::list::Detached`: its `HostList`, upload
//!   memory and draw state) are owned by the queued call, exactly as with a
//!   submission a waiting queue holds (`Held::Run`, "the title may reset the
//!   list meanwhile").
//! - On `larp-submit-ahead`, in the order of the title's calls across all
//!   queues: submission preparation and host `ExecuteCommandLists`
//!   (`crate::queue::Ahead::run`), plus any queue `Signal` or `Wait` made while
//!   queued calls are still pending.
//!
//! Drain points ([`drain`]) where the title thread waits until every call
//! queued so far has executed: `PresentX`, final queue `Release`, blocking
//! `SetEventOnCompletion` with no event handle, and a null-queue
//! `ExecuteCommandLists`. (Upstream also drains on queue `Suspend`; this tree
//! has no queue suspend method, so there is no such drain point here.)
//! Fences still signal when their flights land after the worker submits them,
//! so title fence waits remain ordered.
//!
//! Lease lifetimes are thread-independent: [`keep_small`](crate::host)'s
//! `(lease, list)` holds and `Deferred::copies_held` travel with the
//! detached lists and are kept until the flight the worker's `execute_late`
//! starts lands, whichever thread started it. `cardzones::frame()` runs on
//! the title's present after the present drain, so no detached list can race
//! it.
//!
//! Disabled automatically when `LARP_GPU_TIMING` is enabled (no late flights).
//! Logs a periodic summary line alongside the frame line ([`line`]).

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Instant;

/// Maximum queued calls before the title thread waits for room (counted).
const MOST_QUEUED: usize = 64;

/// Whether a switch value turns a default-on feature off (`0`, `off`,
/// `false`, `no`; any case, surrounding blanks ignored).
fn opted_out(v: &str) -> bool {
    let v = v.trim();
    v == "0" || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("false") || v.eq_ignore_ascii_case("no")
}

/// A default-on switch's state for its value (`None`: unset): on unless
/// [`opted_out`].
fn default_on(value: Option<&str>) -> bool {
    !value.is_some_and(opted_out)
}

/// Whether `LARP_SUBMIT_AHEAD` is active: on by default (zero order
/// violations across 25+ open-world runs, `prep_other` hitches down 87-89%);
/// `LARP_SUBMIT_AHEAD=0|off|false|no` turns it off. Read once.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = std::env::var("LARP_SUBMIT_AHEAD").ok();
        if !default_on(asked.as_deref()) {
            tracing::info!("submit ahead (LARP_SUBMIT_AHEAD=0): title queue calls run on the title's threads");
            return false;
        }
        if !crate::host::late() {
            // A warning only when it was asked for by name.
            if asked.is_some() {
                tracing::warn!("submit ahead (LARP_SUBMIT_AHEAD): requires late submission, and LARP_GPU_TIMING is set; off");
            } else {
                tracing::info!("submit ahead (LARP_SUBMIT_AHEAD): off while LARP_GPU_TIMING is set (no late submission)");
            }
            return false;
        }
        tracing::info!(
            "submit ahead (LARP_SUBMIT_AHEAD, default on): title queue calls run in order on larp-submit-ahead; \
             ExecuteCommandLists returns once host lists are detached"
        );
        true
    })
}

/// The submit worker's own switches, on by default
/// (`LARP_SUBMIT_AHEAD_SEND_AS_PREPARED`, `LARP_SUBMIT_AHEAD_UNTHROTTLE`).
fn enabled(name: &str) -> bool {
    default_on(std::env::var(name).ok().as_deref())
}

/// `LARP_SUBMIT_AHEAD_SEND_AS_PREPARED`: on by default (`0|off|false|no`
/// turns it off): each prepared list of a submission is sent while the rest
/// are still being prepared (`crate::host::sendprep`). Read once.
pub(crate) fn send_as_prepared() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| enabled("LARP_SUBMIT_AHEAD_SEND_AS_PREPARED"))
}

/// A call queued for `larp-submit-ahead`.
enum Work {
    /// A detached title submission.
    Lists(crate::queue::Ahead),
    /// A queue `Signal` or `Wait`.
    Call(Box<dyn FnOnce() + Send>),
}

/// Pending calls in FIFO order, plus monotonic pushed/done counters.
struct Line {
    queue: VecDeque<(Work, Instant)>,
    pushed: u64,
    done: u64,
    blocked_producers: usize,
    next_drain: Option<u64>,
}

impl Line {
    const fn new() -> Self {
        Self {
            queue: VecDeque::new(),
            pushed: 0,
            done: 0,
            blocked_producers: 0,
            next_drain: None,
        }
    }

    fn register_drain(&mut self, target: u64) {
        self.next_drain = Some(self.next_drain.map_or(target, |next| next.min(target)));
    }

    fn finish(&mut self) -> bool {
        self.done += 1;
        if self.next_drain == Some(self.done) {
            // Later drains register again after the broadcast if still pending.
            self.next_drain = None;
            return true;
        }
        false
    }
}

static LINE: Mutex<Line> = Mutex::new(Line::new());
/// Signalled when an idle worker gets work.
static GIVEN: Condvar = Condvar::new();
/// Signalled when the worker takes a call and a producer needs room.
static ROOM: Condvar = Condvar::new();
/// Signalled when the earliest pending drain reaches its target.
static RAN: Condvar = Condvar::new();
/// Lock-free mirror of [`Line::pushed`] and [`Line::done`] for [`busy`] (updated under [`LINE`]).
static PUSHED: AtomicU64 = AtomicU64::new(0);
static DONE: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// True on the `larp-submit-ahead` worker thread.
    static WORKER: Cell<bool> = const { Cell::new(false) };
}

fn lock() -> std::sync::MutexGuard<'static, Line> {
    LINE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether any queued calls have not yet finished running. False when off.
pub(crate) fn busy() -> bool {
    on() && PUSHED.load(SeqCst) != DONE.load(SeqCst)
}

/// Reason the title thread drained the worker ([`drain`]).
#[derive(Clone, Copy)]
pub(crate) enum Drain {
    Present = 0,
    Fence = 1,
    Release = 2,
    Other = 3,
}

// Per-interval telemetry counters.
const CALLS: usize = 0;
const LISTS: usize = 1;
const OTHER: usize = 2;
const TAKE_US: usize = 3;
const RUN_US: usize = 4;
const DELAY_US: usize = 5;
const DELAY_MOST_US: usize = 6;
const QUEUED_MOST: usize = 7;
const FULL: usize = 8;
const FULL_US: usize = 9;
const RUNS: usize = 10;
/// Drains that waited, and their microseconds, by [`Drain`] (2 slots each).
const DRAINS: usize = 11;
/// Runs begun more than [`LATE_US`] after enqueue.
const LATE: usize = DRAINS + 8;
const N: usize = LATE + 1;

/// Threshold (8 ms, half a 60 FPS frame) past which a queued run is counted late ([`LATE`]).
const LATE_US: u64 = 8_000;

static STATS: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];

fn add(i: usize, n: u64) {
    STATS[i].fetch_add(n, Relaxed);
}

/// Spawns `larp-submit-ahead` once; returns false if spawning failed (calls run inline).
fn started() -> bool {
    static STARTED: OnceLock<bool> = OnceLock::new();
    *STARTED.get_or_init(|| match std::thread::Builder::new().name("larp-submit-ahead".into()).spawn(worker) {
        Ok(_) => true,
        Err(e) => {
            tracing::warn!(error = %e, "submit ahead (LARP_SUBMIT_AHEAD): failed to spawn worker thread; running inline");
            false
        }
    })
}

/// Enqueues `work` in FIFO order behind previously queued calls.
fn push(work: Work) {
    if !started() {
        run(work);
        return;
    }
    let mut line = lock();
    let mut full_since = None;
    if line.queue.len() >= MOST_QUEUED {
        full_since = Some(Instant::now());
        line.blocked_producers += 1;
        while line.queue.len() >= MOST_QUEUED {
            line = ROOM.wait(line).unwrap_or_else(|e| e.into_inner());
        }
        line.blocked_producers -= 1;
    }
    let idle = line.done == line.pushed;
    let at = Instant::now();
    line.queue.push_back((work, at));
    line.pushed += 1;
    PUSHED.store(line.pushed, SeqCst);
    let queued = line.queue.len();
    drop(line);
    if idle {
        GIVEN.notify_one();
    }
    STATS[QUEUED_MOST].fetch_max(queued as u64, Relaxed);
    if let Some(began) = full_since {
        add(FULL, 1);
        add(FULL_US, at.duration_since(began).as_micros() as u64);
    }
}

/// Enqueues a detached title submission (taken starting at `began`).
pub(crate) fn push_lists(ahead: crate::queue::Ahead, began: Instant) {
    add(CALLS, 1);
    add(LISTS, ahead.lists() as u64);
    push(Work::Lists(ahead));
    add(TAKE_US, began.elapsed().as_micros() as u64);
}

/// Enqueues a queue `Signal` or `Wait` behind pending calls ([`busy`]).
pub(crate) fn push_call(call: impl FnOnce() + Send + 'static) {
    add(OTHER, 1);
    push(Work::Call(Box::new(call)));
}

/// Waits until every call enqueued before this point has run.
/// No-op on the worker thread itself or when the switch is off.
pub(crate) fn drain(why: Drain) {
    if !busy() || WORKER.get() {
        return;
    }
    wait_all(why);
}

fn wait_all(why: Drain) {
    let began = Instant::now();
    let mut line = lock();
    let target = line.pushed;
    if line.done >= target {
        return;
    }
    while line.done < target {
        line.register_drain(target);
        line = RAN.wait(line).unwrap_or_else(|e| e.into_inner());
    }
    drop(line);
    add(DRAINS + 2 * why as usize, 1);
    add(
        DRAINS + 2 * why as usize + 1,
        began.elapsed().as_micros() as u64,
    );
}

fn run(work: Work) {
    match work {
        Work::Lists(ahead) => ahead.run(),
        Work::Call(call) => call(),
    }
}

/// Worker loop for `larp-submit-ahead`: executes queued calls in strict FIFO order.
fn worker() {
    WORKER.set(true);
    crate::host::frame_thread();
    if enabled("LARP_SUBMIT_AHEAD_UNTHROTTLE") {
        crate::host::disable_thread_power_throttling();
    }
    // Match the title's submit thread priority so queued submissions are not delayed behind bulk workers.
    // SAFETY: GetCurrentThread returns a valid pseudo-handle for this thread.
    unsafe {
        use windows::Win32::System::Threading::*;
        if let Err(error) = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) {
            tracing::warn!(%error, "submit ahead: could not raise worker priority");
        }
    }
    let mut line = lock();
    loop {
        let Some((work, at)) = line.queue.pop_front() else {
            line = GIVEN.wait(line).unwrap_or_else(|e| e.into_inner());
            continue;
        };
        let needs_room = line.blocked_producers != 0;
        drop(line);
        if needs_room {
            ROOM.notify_one();
        }
        let delay = at.elapsed().as_micros() as u64;
        add(RUNS, 1);
        add(DELAY_US, delay);
        STATS[DELAY_MOST_US].fetch_max(delay, Relaxed);
        if delay > LATE_US {
            add(LATE, 1);
        }
        let began = Instant::now();
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(work))).is_err() {
            // Mirror the title-thread FFI boundary where unwinding is impossible.
            tracing::error!(
                "submit ahead (LARP_SUBMIT_AHEAD): a queued title call panicked on larp-submit-ahead; aborting"
            );
            std::process::abort();
        }
        add(RUN_US, began.elapsed().as_micros() as u64);
        line = lock();
        let wake_drains = line.finish();
        DONE.store(line.done, SeqCst);
        if wake_drains {
            RAN.notify_all();
        }
    }
}

/// Logs per-frame `LARP_SUBMIT_AHEAD` telemetry alongside the periodic frame line.
pub(crate) fn line(frames: f64) {
    if !on() || frames <= 0.0 {
        return;
    }
    let s: [u64; N] = std::array::from_fn(|i| STATS[i].swap(0, Relaxed));
    let per = |v: u64| v as f64 / frames;
    let ms = |us: u64| us as f64 / 1e3 / frames;
    let runs = s[RUNS].max(1);
    let drain = |d: Drain| {
        (
            per(s[DRAINS + 2 * d as usize]),
            ms(s[DRAINS + 2 * d as usize + 1]),
        )
    };
    let (present, fence, release, other) = (
        drain(Drain::Present),
        drain(Drain::Fence),
        drain(Drain::Release),
        drain(Drain::Other),
    );
    tracing::info!(
        "submit ahead (LARP_SUBMIT_AHEAD), a frame over {frames:.0} frames: {:.1} title submissions ({:.1} lists) \
         and {:.1} signals and waits behind them; on the title's threads {:.3} ms taking the lists, {:.3} ms waiting \
         at present ({:.1}), {:.3} at a fence ({:.1}), {:.3} at queue release ({:.1}), {:.3} elsewhere ({:.1}), \
         {:.3} for room in a full line ({:.1}); on larp-submit-ahead {:.3} ms running them, begun {:.3} ms after \
         enqueue on average and {:.3} at most, {} runs over 8 ms late; at most {} calls waiting",
        per(s[CALLS]),
        per(s[LISTS]),
        per(s[OTHER]),
        ms(s[TAKE_US]),
        present.1,
        present.0,
        fence.1,
        fence.0,
        release.1,
        release.0,
        other.1,
        other.0,
        ms(s[FULL_US]),
        per(s[FULL]),
        ms(s[RUN_US]),
        s[DELAY_US] as f64 / 1e3 / runs as f64,
        s[DELAY_MOST_US] as f64 / 1e3,
        s[LATE],
        s[QUEUED_MOST],
    );
}

#[cfg(test)]
mod tests {
    use super::{Drain, Line, Work, default_on, opted_out, push, wait_all};
    use std::sync::{Arc, Mutex};

    #[test]
    fn opt_out_parsing_accepts_expected_values() {
        for v in ["0", " 0 ", "off", "OFF", "false", "False", "no", " NO "] {
            assert!(opted_out(v), "{v:?} turns it off");
        }
        for v in ["1", "on", "true", "yes", "", "2", "auto"] {
            assert!(!opted_out(v), "{v:?} leaves it on");
        }
    }

    /// `LARP_SUBMIT_AHEAD` and `LARP_SUBMIT_AHEAD_SEND_AS_PREPARED` are on
    /// unless turned off by name.
    #[test]
    fn switches_default_on_and_keep_their_opt_outs() {
        assert!(default_on(None), "unset: on");
        for v in ["1", "on", "true", "TRUE", " 1 "] {
            assert!(default_on(Some(v)), "{v:?}: on");
        }
        for v in ["0", "off", "false", "no", " Off "] {
            assert!(!default_on(Some(v)), "{v:?}: off");
        }
    }

    /// The process switch reads as the parser says for the environment the
    /// tests run in (on when unset).
    #[test]
    fn send_as_prepared_follows_its_variable() {
        let asked = std::env::var("LARP_SUBMIT_AHEAD_SEND_AS_PREPARED").ok();
        assert_eq!(super::send_as_prepared(), default_on(asked.as_deref()));
    }

    #[test]
    fn overlapping_drains_wake_at_the_earliest_target() {
        let mut line = Line::new();
        line.pushed = 4;
        line.register_drain(2);
        line.register_drain(3);
        assert!(!line.finish());
        assert!(line.finish());
        // A new drain can take the lock before the woken waiter registers again.
        line.register_drain(4);
        line.register_drain(3);
        assert!(line.finish());
        line.register_drain(4);
        assert!(line.finish());
    }

    /// Calls run in strict FIFO order even past a full line, and `wait_all` waits for completion.
    #[test]
    fn calls_run_in_order_and_a_drain_waits_for_them() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        for i in 0..200u32 {
            let seen = Arc::clone(&seen);
            push(Work::Call(Box::new(move || {
                if i % 50 == 0 {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                seen.lock().unwrap().push(i);
            })));
        }
        wait_all(Drain::Other);
        assert_eq!(*seen.lock().unwrap(), (0..200).collect::<Vec<_>>());
    }
}
