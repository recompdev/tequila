//! The title's frames, as they end in frames that are shorter.

/// Tells the frames in which a thirtieth of a second ends. For what can only go
/// by whole steps: each of them comes as often as at 30 frames a second.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Beat {
    /// Thirtieths that passed since the last one that was counted. One counts
    /// from its middle, so that a limiter that is a little off 30 frames a
    /// second still has one in every frame.
    pub(super) since: f32,
}

impl Beat {
    /// Whether one ends in a frame of `seconds`. A longer frame has one too, not
    /// several, as the title would.
    pub fn ends(&mut self, seconds: f32) -> bool {
        // (A frame that is no number counts as the title's.)
        let passed = if seconds.is_finite() { (seconds * 30.0).max(0.0) } else { 1.0 };
        self.since += passed;
        let ends = self.since >= 0.5;
        if ends {
            self.since -= 1.0;
            if passed >= 1.0 {
                // What a limiter was late by counts for its next frame, a hitch does not.
                self.since = self.since.min(0.1);
            }
        }
        ends
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_are_thirty_a_second_at_any_rate() {
        for rate in [31.0f32, 45.0, 60.0, 61.0, 90.0, 120.0, 144.0, 240.0, 1000.0] {
            let mut beat = Beat::default();
            let ends = (0..(rate * 20.0) as u32).filter(|_| beat.ends(1.0 / rate)).count();
            assert!((599..=601).contains(&ends), "{rate}: {ends}");
        }
    }

    #[test]
    fn every_frame_has_one_at_thirty_and_below() {
        for times in [&[1.0 / 30.0][..], &[0.0325, 0.0342], &[0.05], &[0.5, 0.034], &[0.030, 0.0367], &[f32::NAN]] {
            let mut beat = Beat::default();
            assert!(times.iter().cycle().take(3000).all(|&t| beat.ends(t)), "{times:?}");
        }
    }

    #[test]
    fn a_hitch_is_not_made_up_for_and_a_pause_has_none() {
        let mut beat = Beat::default();
        let ends = [2.0, 0.0, 0.0, 0.0, 1.0 / 120.0].map(|t| beat.ends(t));
        assert_eq!(ends, [true, false, false, false, false]);
    }
}
