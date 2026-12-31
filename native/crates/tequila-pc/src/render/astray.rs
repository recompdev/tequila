//! Whether Windows keeps the card's memory outside the card although there is room, and the game crawls for it.
//!
//! Seen with Windows Insider build 29728 and GPU upload heaps: over 2 GiB lay in ordinary memory with 13 GiB of the card free, from the first frames
//! on, and the world ran at 0.5 to 3 frames a second. The same PC had 26 to 37 with buffers in the card's own heaps and the writes copied there
//! ([`super::cvv::staged`]). The heaps cannot be changed under a running game, so this only finds it. The next start goes the other way.
//!
//! Low frame rates alone say nothing, and neither do demotions: menus ran at 118 with 2 GiB moved out, and a card that is really full has to put
//! something away. All three have to hold, frame after frame.
use std::time::{Duration, Instant};

const MIB: u64 = 1 << 20;
/// So much has to lie outside the card.
const AWAY: u64 = 512 * MIB;
/// So much has to stay free on the card even if all of that came back.
const ROOM: u64 = 1024 * MIB;
/// A frame that takes so long is a slow one.
const SLOW: Duration = Duration::from_millis(100);
/// One that takes this long was no frame: a loading screen, a debugger, a PC that slept.
const PAUSE: Duration = Duration::from_secs(5);
/// It has to go on for so long, over so many frames.
const LASTS: Duration = Duration::from_secs(10);
const FRAMES: u32 = 8;

#[derive(Default)]
pub(super) struct Astray {
    last: Option<Instant>,
    since: Option<Instant>,
    frames: u32,
    found: bool,
}

impl Astray {
    /// A frame ended. `memory`: what lies outside the card, and what would be free if it all came back (`None`: nobody knows). True once, when it is
    /// certain.
    pub(super) fn step(&mut self, now: Instant, memory: Option<(u64, u64)>) -> bool {
        let Some(last) = self.last.replace(now) else { return false };
        let took = now.saturating_duration_since(last);
        let away = memory.is_some_and(|(away, free)| away >= AWAY && free >= ROOM);
        if self.found || !away || !(SLOW..PAUSE).contains(&took) {
            (self.since, self.frames) = (None, 0);
            return false;
        }
        let since = *self.since.get_or_insert(last);
        self.frames += 1;
        self.found = self.frames >= FRAMES && now.saturating_duration_since(since) >= LASTS;
        self.found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether it is found in `seconds` of frames of `ms`, with so many MiB away and free.
    fn found(ms: u64, away: u64, free: u64, seconds: u64) -> bool {
        let (mut astray, start) = (Astray::default(), Instant::now());
        (0..=seconds * 1000 / ms).any(|i| astray.step(start + Duration::from_millis(i * ms), Some((away * MIB, free * MIB))))
    }

    #[test]
    fn a_world_that_crawls_with_room_on_the_card_is_found() {
        // RTX 5090 Laptop, build 29728: ray tracing on, off.
        assert!(found(1400, 2455, 13757, 20));
        assert!(found(325, 2343, 15048, 20));
        // RTX 3070 8 GB, the same build (#381).
        assert!(found(274, 885, 1600, 20));
    }

    #[test]
    fn a_fast_game_a_full_card_and_a_slow_one_are_left_alone() {
        // The menu of the same PC, which does not suffer.
        assert!(!found(8, 2199, 17429, 60));
        // No room: something has to go.
        assert!(!found(300, 2000, 300, 60));
        // Slow for another reason. (34 MiB are away even with staging.)
        assert!(!found(300, 34, 13607, 60));
        // Short.
        assert!(!found(300, 2343, 15048, 8));
        // Pauses are no frames.
        assert!(!found(6000, 2343, 15048, 120));
    }

    #[test]
    fn it_has_to_go_on_without_a_break_and_is_said_once() {
        let (mut astray, mut now) = (Astray::default(), Instant::now());
        let bad = Some((2343 * MIB, 15048 * MIB));
        let mut run = |ms: u64, memory, frames: u32| {
            (0..frames)
                .filter(|_| {
                    now += Duration::from_millis(ms);
                    astray.step(now, memory)
                })
                .count()
        };
        assert_eq!(run(300, bad, 30), 0);
        // One quick frame, then one of which nothing is known.
        assert_eq!((run(8, bad, 1), run(300, bad, 30)), (0, 0));
        assert_eq!((run(300, None, 1), run(300, bad, 30)), (0, 0));
        assert_eq!(run(300, bad, 200), 1);
    }
}
