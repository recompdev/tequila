//! What the journal's own work costs the game's threads, by its parts. On 31 Dec a table of the journal's that was full took a third of a second of each
//! frame, and nothing in the file said so: it has to say it of itself.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

use tequila_journal::{kinds::OwnWork, note, wants};

/// For the file, in the order of [`Part`].
pub(super) const PARTS: [&str; 9] =
    ["objects' detail", "cars and people", "shadows", "trees", "textures the engine queues", "textures on their way", "draws and dispatches of a burst", "draws kept for a mark that may come", "who asks for memory"];

#[derive(Clone, Copy)]
pub(super) enum Part {
    Objects,
    Things,
    Shadows,
    Trees,
    Queue,
    Ways,
    Burst,
    Before,
    Births,
}

/// Time, how often, and the longest.
static SPENT: [[AtomicU64; 3]; PARTS.len()] = [const { [const { AtomicU64::new(0) }; 3] }; PARTS.len()];

/// The journal works for this part on a thread of the game's, for as long as this is there. (Begin it after the engine's own function.)
pub(super) struct Inside(Part, Instant);

impl Inside {
    pub(super) fn of(part: Part) -> Inside {
        Inside(part, Instant::now())
    }
}

/// For what is done so often that looking at the clock each time would be most of it: one of so many calls is timed, and counts for all of them. What goes
/// beyond [`RARE`] counts once: that is Windows giving the processor to another thread or a name being worked out, which the others did not have. (On 31 Dec
/// one such call of 17 ms counted as a second of work.)
pub(super) fn one_of(part: Part, times: u64, took: std::time::Duration) {
    let took = took.as_nanos() as u64;
    let [time, all, longest] = &SPENT[part as usize];
    time.fetch_add(of_all(took, times), Relaxed);
    all.fetch_add(times, Relaxed);
    longest.fetch_max(took, Relaxed);
}

const RARE: u64 = 20_000;

fn of_all(took: u64, times: u64) -> u64 {
    let usual = took.min(RARE);
    usual * times + (took - usual)
}

impl Drop for Inside {
    fn drop(&mut self) {
        let took = self.1.elapsed().as_nanos() as u64;
        let [time, times, longest] = &SPENT[self.0 as usize];
        time.fetch_add(took, Relaxed);
        times.fetch_add(1, Relaxed);
        longest.fetch_max(took, Relaxed);
    }
}

pub(super) fn sample() {
    if !wants::<OwnWork>() {
        return;
    }
    for (part, spent) in SPENT.iter().enumerate() {
        let [time, times, longest] = spent.each_ref().map(|n| n.load(Relaxed));
        if times > 0 {
            note!(OwnWork { part: part as u64, time, times, longest });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rare_long_call_does_not_count_for_all() {
        assert_eq!((of_all(300, 64), of_all(17_000_000, 64)), (19_200, 17_000_000 + 63 * RARE));
    }

    #[test]
    fn work_is_counted_when_it_is_over() {
        let of = || SPENT[Part::Burst as usize].each_ref().map(|n| n.load(Relaxed));
        let before = of();
        let inside = Inside::of(Part::Burst);
        std::thread::sleep(std::time::Duration::from_millis(2));
        assert_eq!(of()[1], before[1]);
        drop(inside);
        assert!(of()[0] >= before[0] + 2_000_000 && of()[1] > before[1] && of()[2] >= 2_000_000);
        assert_eq!(Part::Births as usize, PARTS.len() - 1);
    }
}
