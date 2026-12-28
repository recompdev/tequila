//! Combinations of a pad's buttons that ask something of the program around the game (Darner's `hotkeys.rs`).
//!
//! `LARP_PAD_HOTKEYS` is a list of `action=button+button`, split by `,` or `;`: `first_person=create+touchpad, settings=lb+rb+view`. Without it there
//! is the one of Create held and the touchpad clicked, for first or third person; `none` turns all of them off. Actions: `first_person` (as F7),
//! `settings` (as F1). The buttons' names are those of [`crate::pad_bindings`].
//!
//! A combination counts once, when its last button goes down. Until its buttons are let go the game does not see them.

use std::sync::LazyLock;

use crate::Asked;
use crate::pad::{MENU, PadState, VIEW};
use crate::pad_bindings::button_index;

/// A PlayStation pad's Create (DualShock 4: Share). The game never sees the bit itself: pressed alone it becomes View ([`crate::create_tap`]), as the
/// touchpad's click is.
pub const CREATE: u32 = 0x4000_0000;
/// The touchpad's click, besides the View or Menu it gives the game.
pub const TOUCHPAD: u32 = 0x2000_0000;
/// The triggers past half way, for combinations and bindings only.
pub const LT: u32 = 0x1000_0000;
pub const RT: u32 = 0x0800_0000;
/// Buttons that the console's pad has not. Guide: Xbox or PS. Misc: Share on an Xbox Series pad, mute on a DualSense. The paddles as SDL names them:
/// R1 and L1 are the upper (or only) one under each hand, R2 and L2 the lower; on a DualSense Edge its back and its Fn buttons.
pub const GUIDE: u32 = 0x0100_0000;
pub const MISC: u32 = 0x0200_0000;
pub const PADDLE_R1: u32 = 0x0001_0000;
pub const PADDLE_L1: u32 = 0x0002_0000;
pub const PADDLE_R2: u32 = 0x0004_0000;
pub const PADDLE_L2: u32 = 0x0008_0000;
/// All that the game never sees of [`PadState::buttons`].
pub(crate) const OURS: u32 = CREATE | TOUCHPAD | GUIDE | MISC | PADDLE_R1 | PADDLE_L1 | PADDLE_R2 | PADDLE_L2;

/// Create is the game's View at once, also in combinations (`LARP_PS_CREATE_SELECT=1`); else [`crate::create_tap`] decides.
pub(crate) fn create_is_select() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| std::env::var("LARP_PS_CREATE_SELECT").is_ok_and(|v| v.trim() == "1"));
    *ON
}

const DEFAULT: &str = "first_person=create+touchpad";

#[derive(Clone, Debug, PartialEq)]
struct Hotkey {
    buttons: u32,
    asks: Asked,
}

/// Those in `value` (none: the usual one). What cannot be understood is left out, and said.
fn parse(value: Option<&str>) -> Vec<Hotkey> {
    let text = value.unwrap_or(DEFAULT).trim().to_ascii_lowercase();
    if ["", "none", "off", "0"].contains(&&*text) {
        return Vec::new();
    }
    let one = |entry: &str| {
        let (name, combination) = entry.split_once('=')?;
        let asks = match name.trim() {
            "first_person" | "firstperson" | "first-person" => Asked::FirstPerson,
            "settings" | "menu" | "settings_menu" => Asked::Menu,
            _ => return None,
        };
        let buttons = combination.split('+').try_fold(0, |all, name| Some(all | crate::pad_bindings::BUTTONS[button_index(name)?].bit))?;
        // (One button alone would be taken from the game for good.)
        (buttons.count_ones() >= 2).then_some(Hotkey { buttons, asks })
    };
    let entries = text.split([',', ';']).map(str::trim).filter(|e| !e.is_empty());
    let all = entries.filter_map(|entry| {
        let hotkey = one(entry);
        if hotkey.is_none() {
            tracing::warn!("input: LARP_PAD_HOTKEYS: `{entry}` is left out (action=button+button, two buttons at least)");
        }
        hotkey
    });
    all.collect()
}

/// A pad's buttons, the triggers among them.
pub(crate) fn held(pad: &PadState) -> u32 {
    pad.buttons | if pad.left_trigger > 0.5 { LT } else { 0 } | if pad.right_trigger > 0.5 { RT } else { 0 }
}

pub(crate) struct Hotkeys {
    all: Vec<Hotkey>,
    before: u32,
    /// The buttons of combinations that counted and are still held.
    latched: u32,
}

impl Hotkeys {
    pub(crate) fn from_env() -> Self {
        Self::of(std::env::var("LARP_PAD_HOTKEYS").ok().as_deref())
    }

    fn of(value: Option<&str>) -> Self {
        Self { all: parse(value), before: 0, latched: 0 }
    }

    /// One reading of the pad: what is asked, and the pad without what asked it.
    pub(crate) fn step(&mut self, pad: &mut PadState, asked: &mut Vec<Asked>) {
        let now = held(pad);
        let new = now & !std::mem::replace(&mut self.before, now);
        for hotkey in &self.all {
            if now & hotkey.buttons == hotkey.buttons && new & hotkey.buttons != 0 {
                asked.push(hotkey.asks.clone());
                self.latched |= hotkey.buttons;
            }
        }
        if now & self.latched == 0 {
            self.latched = 0;
        }
        // The triggers stay the game's, and the touchpad takes along what its click gives.
        let mut kept = self.latched & now & !(LT | RT);
        if kept & TOUCHPAD != 0 {
            kept |= VIEW | MENU;
        }
        pad.buttons &= !kept;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pad::{LEFT_SHOULDER, RIGHT_SHOULDER, RIGHT_STICK};

    fn after(hotkeys: &mut Hotkeys, mut pad: PadState) -> (PadState, Vec<Asked>) {
        let mut asked = Vec::new();
        hotkeys.step(&mut pad, &mut asked);
        (pad, asked)
    }

    fn buttons(hotkeys: &mut Hotkeys, buttons: u32) -> (u32, usize) {
        let (pad, asked) = after(hotkeys, PadState { buttons, ..PadState::REST });
        (pad.buttons, asked.len())
    }

    #[test]
    fn a_list_is_understood_and_what_is_wrong_in_it_left_out() {
        assert_eq!(parse(None), [Hotkey { buttons: CREATE | TOUCHPAD, asks: Asked::FirstPerson }]);
        assert!(parse(Some("none")).is_empty() && parse(Some("")).is_empty());
        let got = parse(Some("First_Person = Select + R3; settings=l1+r1+options, bogus=a+b, first_person=a, first_person=a+nope"));
        let want = [(VIEW | RIGHT_STICK, Asked::FirstPerson), (LEFT_SHOULDER | RIGHT_SHOULDER | MENU, Asked::Menu)];
        assert_eq!(got, want.map(|(buttons, asks)| Hotkey { buttons, asks }));
    }

    #[test]
    fn create_and_the_touchpad_count_once_and_the_game_sees_no_view() {
        let mut keys = Hotkeys::of(None);
        assert_eq!(buttons(&mut keys, CREATE), (CREATE, 0));
        assert_eq!(buttons(&mut keys, CREATE | TOUCHPAD | VIEW), (0, 1));
        assert_eq!(buttons(&mut keys, CREATE | TOUCHPAD | MENU), (0, 0), "still held, the click on the right half");
        assert_eq!(buttons(&mut keys, TOUCHPAD | VIEW), (0, 0), "until all are let go");
        assert_eq!(buttons(&mut keys, 0), (0, 0));
        assert_eq!(buttons(&mut keys, TOUCHPAD | VIEW), (TOUCHPAD | VIEW, 0));
    }

    #[test]
    fn a_trigger_can_be_part_of_one_and_stays_the_games() {
        let mut keys = Hotkeys::of(Some("first_person=lt+view"));
        assert_eq!(buttons(&mut keys, VIEW), (VIEW, 0));
        buttons(&mut keys, 0);
        let pulled = PadState { left_trigger: 1.0, ..PadState::REST };
        assert_eq!(after(&mut keys, pulled), (pulled, vec![]));
        assert_eq!(after(&mut keys, PadState { buttons: VIEW, ..pulled }), (pulled, vec![Asked::FirstPerson]));
    }
}
