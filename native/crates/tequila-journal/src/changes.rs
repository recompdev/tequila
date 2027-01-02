//! A thing that is drawn in one of several details, followed from frame to frame.

/// What came of a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub from: u8,
    pub to: u8,
    /// How many frames showed both. 0: it was the one in a frame and the other in the next.
    pub faded: u32,
}

/// One thing. Small, for there are many.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Thing {
    /// The detail it had when it last had only one.
    was: u8,
    /// How many frames it has shown two since.
    fading: u16,
}

impl Thing {
    /// Seen for the first time. (In the middle of a fade it counts as what it is more of.)
    pub fn new(detail: u8) -> Thing {
        Thing { was: detail, fading: 0 }
    }

    /// The same in 24 bits, and back.
    pub fn bits(&self) -> u32 {
        u32::from(self.fading) << 8 | u32::from(self.was)
    }

    pub fn of_bits(bits: u32) -> Thing {
        Thing { was: bits as u8, fading: (bits >> 8) as u16 }
    }

    /// What it was last, apart from fades.
    pub fn was(&self) -> u8 {
        self.was
    }

    /// It is drawn in `detail` now; `fading`: in the next one too. A change is one when only the new detail is left, so a fade that turns back is none.
    pub fn is(&mut self, detail: u8, fading: bool) -> Option<Change> {
        if fading {
            self.fading = self.fading.saturating_add(1);
            return None;
        }
        let change = Change { from: std::mem::replace(&mut self.was, detail), to: detail, faded: std::mem::take(&mut self.fading).into() };
        (change.from != detail).then_some(change)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_told_once_with_the_frames_its_fade_took() {
        let mut thing = Thing::new(1);
        assert_eq!([(1, false), (1, true), (0, true), (0, true)].map(|(detail, fading)| thing.is(detail, fading)), [None; 4]);
        assert_eq!(thing.is(0, false), Some(Change { from: 1, to: 0, faded: 3 }));
        assert_eq!((thing.is(0, false), thing.was()), (None, 0));
    }

    #[test]
    fn a_thing_fits_in_its_bits() {
        let mut thing = Thing::new(3);
        (0..300).for_each(|_| assert_eq!(thing.is(2, true), None));
        assert_eq!((Thing::of_bits(thing.bits()), thing.bits() >> 24), (thing, 0));
    }

    #[test]
    fn a_jump_has_no_frames_and_a_fade_that_turns_back_is_no_change() {
        let mut thing = Thing::new(4);
        assert_eq!(thing.is(2, false), Some(Change { from: 4, to: 2, faded: 0 }));
        assert_eq!([(3, true), (2, false)].map(|(detail, fading)| thing.is(detail, fading)), [None; 2]);
        assert_eq!(thing.is(3, false), Some(Change { from: 2, to: 3, faded: 0 }), "the frames before are not its");
    }
}
