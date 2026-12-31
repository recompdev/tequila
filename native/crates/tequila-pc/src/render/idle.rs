//! The game goes slowly while nobody plays (`docs/PC_RENDER.md`, "Pace"): paused and not touched for as long as the player set, it begins only a few
//! frames a second, until something is touched or it goes on. All this does is wait: the card's clocks and Windows' power plan are nobody's business
//! here. From Darner's `pauseidle.rs` (GPL-3.0-or-later).
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Duration;

/// So many frames a second it makes then.
pub(super) const RATE: u32 = 5;
/// Seconds; nought: never.
static AFTER: AtomicU64 = AtomicU64::new(0);
static RESTS: AtomicBool = AtomicBool::new(false);

pub(crate) fn set(after: Duration) {
    AFTER.store(after.as_secs(), Relaxed);
}

fn would_rest(after: u64, untouched: Option<Duration>, paused: impl FnOnce() -> bool) -> bool {
    after > 0 && untouched.is_some_and(|time| time.as_secs() >= after) && paused()
}

/// Whether it rests now.
pub(super) fn rests() -> bool {
    let after = AFTER.load(Relaxed);
    if after == 0 && !RESTS.load(Relaxed) {
        return false;
    }
    let paused = || super::frames::world_drawn() && (crate::panels::open() || tequila_input::paused());
    let now = would_rest(after, tequila_input::untouched_for(), paused);
    if RESTS.swap(now, Relaxed) != now {
        tracing::info!("the game {}", if now { "is paused and nobody touches it: 5 frames a second" } else { "goes on at its own pace" });
    }
    now
}

/// [`rests`] as it was found last.
pub(crate) fn resting() -> bool {
    RESTS.load(Relaxed)
}

/// Somebody touches a pad, a key or the mouse. (Asked while it waits: at so few frames a second a press may be over before the next one.)
pub(super) fn stirs() -> bool {
    RESTS.load(Relaxed) && (tequila_input::stirs() || touched_since(AFTER.load(Relaxed), tequila_input::untouched_for()))
}

/// Something was touched after the rest began: a mouse that moved or whose wheel turned holds nothing down.
fn touched_since(after: u64, untouched: Option<Duration>) -> bool {
    !would_rest(after, untouched, || true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_rests_only_when_paused_and_left_alone_for_long_enough() {
        let after = |s| Some(Duration::from_secs(s));
        assert!(would_rest(60, after(60), || true));
        assert!(!would_rest(60, after(59), || true) && !would_rest(60, after(90), || false));
        // (Nothing touched yet: nobody has paused it either.)
        assert!(!would_rest(60, None, || true));
        assert!(!would_rest(0, after(9999), || unreachable!()));
    }

    #[test]
    fn a_touch_ends_the_wait_it_falls_into() {
        assert!(!touched_since(60, Some(Duration::from_secs(61))));
        assert!(touched_since(60, Some(Duration::from_millis(8))));
        // (Switched off meanwhile.)
        assert!(touched_since(0, Some(Duration::from_secs(61))));
    }
}
