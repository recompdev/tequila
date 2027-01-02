//! The card's memory is given back on request, as far as that goes while the player stays where they are: what a save loaded again would do, without what
//! that costs (cars nobody owns, weapons, the place).
//!
//! Nothing is taken from the engine. For some seconds it is asked for less, in ways it has itself:
//!
//! - it makes all it draws into again, as for another upscaler ([`super::upscaler`]);
//! - the pool of what it streams is smaller than what is in it, so it lets go of what matters least here ([`crate::system::streamed_part`]);
//! - the renderer behaves as on a full card ([`super::limit`]): nothing is kept for later, and half-empty heaps are put together.
//!
//! Then all is as before, and what is near comes back finer by itself.
use std::sync::{LazyLock, Mutex, Once};
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::time::{Duration, Instant};

use tequila_overlay::overlay::advisor::set_vram_hint;

/// So long the engine aims for less.
const LESS: Duration = Duration::from_secs(5);
/// The targets are made again after so long: what goes with them has room by then.
const RESET: Duration = Duration::from_secs(3);
/// The renderer still tidies for so long.
const TIDY: Duration = Duration::from_secs(10);
/// How it stands is said this long after the beginning.
const SAID: [Duration; 3] = [Duration::from_secs(12), Duration::from_secs(60), Duration::from_secs(180)];
/// The pool holds so many hundredths of what is in it meanwhile (`TEQUILA_FLUSH_PART`).
const PART: u64 = 50;

/// What the alert of a full card says of its keys (`panels::tequila::frees_vram`), and what while memory is given back.
const HINT: &str = "F11 dismiss, Shift+F11 free VRAM";
const FREEING: &str = "Freeing VRAM, about ten seconds";

static ASKED: AtomicBool = AtomicBool::new(false);
static TIGHT: AtomicBool = AtomicBool::new(false);
static AGAIN: AtomicBool = AtomicBool::new(false);

struct Run {
    began: Instant,
    less: bool,
    reset: bool,
    said: usize,
    had: u64,
}

static RUN: Mutex<Option<Run>> = Mutex::new(None);

/// Somebody wants it: heard in the next frame. Says no, and forgets it, while memory is being given back already.
pub(crate) fn ask() -> bool {
    !tight() && !ASKED.swap(true, Relaxed)
}

/// Whether the renderer is to behave as on a full card.
pub(super) fn tight() -> bool {
    TIGHT.load(Relaxed)
}

/// Whether the engine is to make its targets again.
pub(super) fn wants_reset() -> bool {
    AGAIN.load(Relaxed)
}

/// It does.
pub(super) fn resets() {
    AGAIN.store(false, Relaxed);
}

/// What is due so long after the beginning: whether the engine aims for less, whether the targets are to be made again by now, whether the renderer tidies,
/// and how often it was to be said how it stands.
fn due(since: Duration) -> (bool, bool, bool, usize) {
    (since < LESS, since >= RESET, since < TIDY, SAID.iter().filter(|&&at| since >= at).count())
}

/// Whether somebody who asks gets it: nothing began yet, or so long ago that only its figures are still to be said.
fn begins(since: Option<Duration>) -> bool {
    since.is_none_or(|since| since >= TIDY)
}

fn part() -> u64 {
    std::env::var("TEQUILA_FLUSH_PART").ok().and_then(|v| v.trim().parse().ok()).filter(|n| (1..=100).contains(n)).unwrap_or(PART)
}

/// How much of what the engine streams is there, in words.
fn streamed() -> String {
    crate::system::streamed_pressure_sample().map_or_else(|| "nothing is streamed yet".into(), |[used, budget, _]| format!("streamed: {} of {} MiB", used >> 20, budget >> 20))
}

/// Megabytes of the card in use by the game, as Windows counts them.
fn used() -> u64 {
    super::card::memory().map_or(0, |[used, ..]| used >> 20)
}

/// For a drive nobody sits at: it is asked for every so many seconds (`TEQUILA_FLUSH_EVERY`).
fn asks_itself() {
    static EVERY: LazyLock<Option<Duration>> = LazyLock::new(|| {
        let said = std::env::var("TEQUILA_FLUSH_EVERY").ok()?;
        said.trim().parse().ok().filter(|&s: &u64| s >= 30).map(Duration::from_secs)
    });
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let Some(every) = *EVERY else { return };
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if super::frames::world_drawn() && last.get_or_insert_with(Instant::now).elapsed() >= every {
        *last = Some(Instant::now());
        ask();
    }
}

/// The engine begins a frame.
pub(super) fn frame() {
    static SAYS: Once = Once::new();
    SAYS.call_once(|| set_vram_hint(HINT));
    asks_itself();
    let mut run = RUN.lock().unwrap_or_else(|e| e.into_inner());
    let asked = ASKED.swap(false, Relaxed) && super::frames::world_drawn();
    if asked && begins(run.as_ref().map(|r| r.began.elapsed())) {
        let had = used();
        tracing::info!("memory given back: begins, {had} MiB of the card in use; {}", streamed());
        set_vram_hint(FREEING);
        TIGHT.store(true, Relaxed);
        crate::system::streamed_part(Some(part()));
        *run = Some(Run { began: Instant::now(), less: true, reset: false, said: 0, had });
        return;
    }
    let Some(now) = run.as_mut() else { return };
    let (less, reset, tidy, said) = due(now.began.elapsed());
    if now.less && !less {
        now.less = false;
        crate::system::streamed_part(None);
    }
    if reset && !now.reset {
        now.reset = true;
        AGAIN.store(true, Relaxed);
    }
    if !tidy && TIGHT.swap(tidy, Relaxed) {
        set_vram_hint(HINT);
    }
    if said > now.said {
        now.said = said;
        let has = used();
        tracing::info!("memory given back: {} s later {has} MiB in use, {:+} MiB; {}", now.began.elapsed().as_secs(), has as i64 - now.had as i64, streamed());
        if said == SAID.len() {
            *run = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_ends_by_itself() {
        let at = |s| due(Duration::from_secs(s));
        assert_eq!(at(0), (true, false, true, 0));
        assert_eq!(at(3), (true, true, true, 0));
        assert_eq!(at(6), (false, true, true, 0));
        assert_eq!(at(12), (false, true, false, 1));
        assert_eq!(at(500), (false, true, false, 3));
    }

    #[test]
    fn a_second_press_is_not_kept_for_later() {
        let after = |s| begins(Some(Duration::from_secs(s)));
        assert!(begins(None) && !after(0) && !after(9) && after(10) && after(100));
    }

    #[test]
    fn who_asks_hears_whether_it_runs_already() {
        assert!(ask() && !ask(), "the second before the next frame");
        ASKED.store(false, Relaxed);
        TIGHT.store(true, Relaxed);
        assert!(!ask() && !ASKED.load(Relaxed), "while memory is given back");
        TIGHT.store(false, Relaxed);
        assert!(ask());
        ASKED.store(false, Relaxed);
    }
}
