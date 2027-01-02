//! How long the card worked and how long it had nothing to do, for the journal.
use super::*;

/// For the journal, since the start and in nanoseconds: for how long there was work, for how long none between two lists, how often, and the longest time
/// without since somebody asked.
static PACE: Pace = Pace([const { AtomicU64::new(0) }; 4]);

struct Pace([AtomicU64; 4]);

impl Pace {
    /// A list ran from one tick to the other, and those before it until `last` (nought: nobody knows).
    fn one(&self, from: u64, to: u64, last: u64, rate: f64) {
        let ns = |ticks: u64| (ticks as f64 / rate.max(1e-9) * 1e6) as u64;
        self.0[0].fetch_add(ns(to.saturating_sub(from.max(last))), Relaxed);
        if last > 0 && from > last {
            self.0[1].fetch_add(ns(from - last), Relaxed);
            self.0[2].fetch_add(1, Relaxed);
            self.0[3].fetch_max(ns(from - last), Relaxed);
        }
    }

    fn told(&self) -> [u64; 4] {
        let [worked, without, times, longest] = &self.0;
        [worked.load(Relaxed), without.load(Relaxed), times.load(Relaxed), longest.swap(0, Relaxed)]
    }
}

/// The numbers of [`PACE`].
pub(crate) fn pace() -> [u64; 4] {
    PACE.told()
}

/// A list ran from one tick to the other: see [`PACE`].
#[inline]
pub(super) fn ran(from: u64, to: u64, last: u64, rate: f64) {
    if tequila_journal::is_on() {
        PACE.one(from, to, last, rate);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_without_work_lies_between_two_lists() {
        let (pace, rate) = (Pace([const { AtomicU64::new(0) }; 4]), 1000.0);
        // (Before the first one nobody knows. The third began before the second was over.)
        pace.one(5_000, 6_000, 0, rate);
        pace.one(9_000, 12_000, 6_000, rate);
        pace.one(11_000, 13_000, 12_000, rate);
        pace.one(14_000, 15_000, 13_000, rate);
        assert_eq!(pace.told(), [6_000_000, 4_000_000, 2, 3_000_000]);
        assert_eq!(pace.told()[3], 0, "the longest is since the last question");
    }
}
