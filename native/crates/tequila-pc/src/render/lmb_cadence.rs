// SPDX-License-Identifier: GPL-3.0-or-later
//! Native NGX 2x pacing adapted from Larp More Better v0.9.1,
//! crates/larp-gpu/src/dlssfg.rs (Cadence, cadence_due, forced_at, reuse_by,
//! smooth_interval and the two-slot presentation queue), LMB contributors.
//! https://github.com/larp-more-better/larp-more-better/blob/v0.9.1/crates/larp-gpu/src/dlssfg.rs
//! Tequila owns the textures, command queues, GPU fences and presentation thread.
//! No DLL hooks or extra GPU allocations are needed.
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub(super) const MADE_POLL: Duration = Duration::from_micros(250);
const FORCED_GAP: Duration = Duration::from_micros(1500);

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("TEQUILA_LMB_PACING").is_ok_and(|s|
        matches!(s.trim().to_ascii_lowercase().as_str(), "0" | "no" | "off" | "false")))
}

#[derive(Default, Copy, Clone)]
struct Cadence {
    due: Option<Instant>,
    shown: Option<Instant>,
}

// A 2x batch contains a generated picture at index zero and a real one at index one.
// The deadline is relative to submission, not when the previous batch finishes.
#[derive(Debug)]
pub(super) struct Batch {
    step: Duration,
    by: Instant,
    made: Option<Instant>,
    pub(super) real: bool,
}

fn cadence_due(cadence: Cadence, made: Instant, nth: u32, last: u32, step: Duration, by: Instant) -> Instant {
    let floor = step * 3 / 4;
    let ideal = made + step * nth;
    let paced = cadence.due.map_or(ideal, |due| {
        let lagging = (due + step).saturating_duration_since(ideal) > step / 2;
        due + if lagging { step * 7 / 8 } else { step }
    });
    let latest = by.checked_sub(floor * last.saturating_sub(nth)).unwrap_or(by);
    let after = cadence.shown.map_or(made, |shown| shown + floor);
    paced.min(latest).max(made).max(after)
}

fn forced_at(cadence: Cadence, now: Instant) -> Instant {
    cadence.shown.map_or(now, |shown| (shown + FORCED_GAP).max(now))
}

fn smooth_interval(previous: Duration, step: Duration) -> Duration {
    (previous * 3 + step.clamp(Duration::from_millis(4), Duration::from_millis(160))) / 4
}

// The actual time the last Present returned matters. The presenter releases the
// screen lock around Present. This much smaller lock never spans a GPU call.
#[derive(Default)]
pub(super) struct Clock {
    cadence: Cadence,
    outputs: u32,
    forced: u32,
    close: u32,
    long: u32,
}

impl Clock {
    pub(super) fn forced(&self, now: Instant) -> Instant {
        forced_at(self.cadence, now)
    }

    pub(super) fn shown(&mut self, due: Option<Instant>, now: Instant) {
        if let Some(last) = self.cadence.shown {
            let dt = now.saturating_duration_since(last);
            self.close += u32::from(dt < Duration::from_millis(5));
            self.long += u32::from(dt > Duration::from_millis(25));
        }
        self.cadence = Cadence { due: Some(due.unwrap_or(now)), shown: Some(now) };
        self.outputs += 1;
        self.forced += u32::from(due.is_none());
        if self.outputs == 300 {
            tracing::info!("LMB pacing: 300 presents, {} forced real, {} intervals <5ms, {} >25ms (Present returns)", self.forced, self.close, self.long);
            *self = Self { cadence: self.cadence, ..Default::default() };
        }
    }
}

pub(super) struct Series {
    last: Option<Instant>,
    interval: Duration,
    pub(super) clock: Arc<Mutex<Clock>>,
}

impl Default for Series {
    fn default() -> Self {
        Self { last: None, interval: Duration::from_micros(33_333), clock: Default::default() }
    }
}

impl Series {
    pub(super) fn submit(&mut self, now: Instant) -> Batch {
        if let Some(last) = self.last.replace(now) {
            self.interval = smooth_interval(self.interval, now.saturating_duration_since(last));
        }
        let step = self.interval / 2;
        Batch { step, by: now + self.interval * 2 - step / 4, made: None, real: false }
    }
}

impl Batch {
    // No CPU-side wait for the GPU. The existing queue waits are still issued
    // when the window reads the textures, including on forced real frames.
    pub(super) fn next_due(&mut self, clock: &Clock, now: Instant, ready: bool) -> Option<Instant> {
        if self.made.is_none() && !ready {
            return None;
        }
        let made = *self.made.get_or_insert(now);
        Some(cadence_due(clock.cadence, made, u32::from(self.real), 1, self.step, self.by))
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn us(n: u64) -> Duration { Duration::from_micros(n) }

    #[test]
    fn generated_waits_for_gpu_and_real_keeps_its_slot() {
        let mut series = Series::default();
        let t = Instant::now();
        let mut pair = series.submit(t);
        let mut clock = Clock::default();
        assert_eq!(pair.next_due(&clock, t, false), None);
        let ready = t + us(24_000);
        assert_eq!(pair.next_due(&clock, ready, true), Some(ready));
        clock.shown(Some(ready), ready);
        pair.real = true;
        assert_eq!(pair.next_due(&clock, ready + us(800), true), Some(ready + pair.step));
        assert!(pair.next_due(&clock, ready + us(800), true).unwrap() > t + us(33_333));
    }

    #[test]
    fn actual_flip_time_sets_the_minimum_gap() {
        let t = Instant::now();
        let late = Cadence { due: Some(t), shown: Some(t + us(8_000)) };
        assert_eq!(cadence_due(late, t, 1, 1, us(16_000), t + us(60_000)), t + us(20_000));
        assert_eq!(forced_at(late, t + us(8_600)), t + us(9_500));
        assert_eq!(forced_at(late, t + us(20_000)), t + us(20_000));
    }

    #[test]
    fn recentres_by_one_eighth_and_respects_reuse_deadline() {
        let t = Instant::now();
        let last = Cadence { due: Some(t), shown: Some(t) };
        assert_eq!(cadence_due(last, t, 0, 1, us(16_000), t + us(60_000)), t + us(14_000));
        assert_eq!(cadence_due(last, t, 0, 1, us(16_000), t + us(25_000)), t + us(13_000));
        assert_eq!(cadence_due(last, t, 0, 1, us(16_000), t + us(16_000)), t + us(12_000));
    }

    #[test]
    fn interval_is_smoothed_clamped_and_frozen_per_batch() {
        let mut series = Series::default();
        let t = Instant::now();
        let a = series.submit(t);
        let b = series.submit(t + us(33_333));
        assert_eq!(a.step, b.step);
        assert_eq!(smooth_interval(us(32_000), us(900_000)), us(64_000));
        assert_eq!(smooth_interval(us(32_000), us(200)), us(25_000));
        let _ = series.submit(t + us(90_000));
        assert_eq!(a.by, t + us(33_333) * 2 - a.step / 4);
    }

    #[test]
    fn two_slots_cover_a_gpu_finishing_late_in_each_period() {
        let start = Instant::now();
        let mut series = Series::default();
        let mut clock = Clock::default();
        let mut prev = None;
        let mut worst_gap = Duration::ZERO;
        let mut shortest = Duration::MAX;
        for frame in 0..500 {
            let submitted = start + us(33_333) * frame;
            let mut pair = series.submit(submitted);
            let ready = submitted + us([24_000, 26_000, 25_000, 23_000][frame as usize % 4]);
            for real in [false, true] {
                pair.real = real;
                let due = pair.next_due(&clock, ready, true).unwrap();
                assert!(due >= ready && due < submitted + us(66_666));
                if let Some(last) = prev {
                    let gap = due.duration_since(last);
                    shortest = shortest.min(gap);
                    worst_gap = worst_gap.max(gap);
                }
                prev = Some(due);
                clock.shown(Some(due), due);
            }
        }
        assert!(shortest >= us(12_499) && worst_gap <= us(20_000));
        println!("500 simulated 30 fps submissions, 1000 outputs. Gaps {shortest:?} to {worst_gap:?}");
    }
}
