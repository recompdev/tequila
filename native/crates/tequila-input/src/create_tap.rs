//! A PlayStation pad's Create pressed alone is the game's View: it opens the map, as in Classic.
//!
//! Create also begins combinations (with the touchpad for first person, with Options for the menu, and the player's own bindings), so the game gets
//! View only when Create is let go and nothing else was pressed with it. `LARP_PS_CREATE_SELECT=1` gives View at once and for as long as Create is
//! held, combinations or not; `0` never does.

use std::time::{Duration, Instant};

use crate::hotkeys::CREATE;
use crate::pad::{PadState, VIEW};

/// How long the game sees the View of one press.
const TAP: Duration = Duration::from_millis(60);

/// Whether a press of Create alone is made a View here.
pub(crate) fn wanted() -> bool {
    static WANTED: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| wanted_by(std::env::var("LARP_PS_CREATE_SELECT").ok().as_deref()));
    *WANTED
}

/// (With `1` the pads' readers give View themselves.)
fn wanted_by(set: Option<&str>) -> bool {
    !set.is_some_and(|set| ["0", "1", "off"].contains(&set.trim().to_ascii_lowercase().as_str()))
}

#[derive(Clone, Copy, Default)]
pub(crate) enum CreateTap {
    #[default]
    Idle,
    /// Held, and nothing went down since. `with`: the buttons that are held along with it.
    Alone { with: u32 },
    /// Part of a combination, or pressed for something of ours: nothing until it is let go.
    Spent,
    /// It was let go: the game sees View until then.
    Tap { until: Instant },
}

impl CreateTap {
    /// The press that is held, and a View still shown, are not the game's.
    pub(crate) fn spend(&mut self) {
        *self = Self::Spent;
    }

    /// One reading: `raw` is what the pad's buttons were before combinations and bindings took theirs, `pad` what is left of them and gets the View.
    pub(crate) fn step(&mut self, raw: u32, pad: &mut PadState, now: Instant) {
        let held = raw & CREATE != 0;
        let others = raw & !CREATE;
        // (A combination with a trigger shows only in that Create was taken.)
        let taken = held && pad.buttons & CREATE == 0;
        *self = match *self {
            Self::Spent if held => Self::Spent,
            _ if taken => Self::Spent,
            Self::Alone { with } if others & !with != 0 => Self::Spent,
            // (One that is let go and pressed again meanwhile is a new press.)
            Self::Alone { with } if held => Self::Alone { with: with & others },
            Self::Alone { .. } => Self::Tap { until: now + TAP },
            Self::Idle | Self::Tap { .. } if held => Self::Alone { with: others },
            Self::Tap { until } if now < until => Self::Tap { until },
            Self::Idle | Self::Spent | Self::Tap { .. } => Self::Idle,
        };
        if matches!(self, Self::Tap { .. }) {
            pad.buttons |= VIEW;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hotkeys::TOUCHPAD;
    use crate::pad::{A, MENU, Y};

    /// Whether the game sees View, at so many milliseconds.
    fn views<const N: usize>(at: [(u64, u32); N]) -> [bool; N] {
        let (mut create, begin) = (CreateTap::default(), Instant::now());
        at.map(|(ms, raw)| {
            let mut pad = PadState { buttons: raw & !VIEW, ..PadState::REST };
            create.step(raw, &mut pad, begin + Duration::from_millis(ms));
            pad.buttons & VIEW != 0
        })
    }

    #[test]
    fn it_is_there_unless_the_readers_do_it_or_the_player_wants_none() {
        assert!([None, Some(""), Some("auto")].map(wanted_by) == [true; 3]);
        assert!([Some("0"), Some(" 1 "), Some("OFF")].map(wanted_by) == [false; 3]);
    }

    #[test]
    fn create_alone_is_one_view_when_it_is_let_go() {
        assert_eq!(views([(0, CREATE), (80, CREATE), (90, 0), (140, 0), (160, 0)]), [false, false, true, true, false]);
        // However long a frame is, one of them shows it.
        assert_eq!(views([(0, CREATE), (200, 0), (400, 0)]), [false, true, false]);
        // A button that was held before does not count.
        assert_eq!(views([(0, A), (10, A | CREATE), (50, A)]), [false, false, true]);
        assert_eq!(views([(0, A), (10, A | CREATE), (30, CREATE), (50, 0)]), [false, false, false, true]);
    }

    #[test]
    fn a_combination_opens_no_map() {
        for other in [TOUCHPAD | VIEW, MENU, Y] {
            assert_eq!(views([(0, CREATE), (300, CREATE | other), (340, CREATE), (380, 0), (400, 0)]), [false; 5]);
            assert_eq!(views([(0, CREATE), (30, other), (60, 0)]), [false; 3]);
        }
        // Its next press counts again.
        assert_eq!(views([(0, CREATE), (30, CREATE | Y), (60, 0), (90, CREATE), (120, 0)]), [false, false, false, false, true]);
    }

    #[test]
    fn a_create_that_was_taken_opens_no_map() {
        let (mut create, now) = (CreateTap::default(), Instant::now());
        for (raw, left) in [(CREATE, CREATE), (CREATE, 0), (CREATE, CREATE), (0, 0)] {
            let mut pad = PadState { buttons: left, ..PadState::REST };
            create.step(raw, &mut pad, now);
            assert_eq!(pad.buttons, left);
        }
    }
}
