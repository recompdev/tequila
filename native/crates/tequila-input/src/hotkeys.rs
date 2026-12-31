//! Combinations of a pad's buttons that ask something of the program around the game (Darner's `hotkeys.rs`).
//!
//! `LARP_PAD_HOTKEYS` is a list of `action=button+button`, split by `,` or `;`: `first_person=create+touchpad, settings=lb+rb+view`. Without it there
//! is the one of Create held and the touchpad clicked, for first or third person; `none` turns all of them off. Actions: `first_person` (as F7),
//! `settings` (as F1). The buttons' names are those of [`crate::pad_bindings`].
//!
//! A combination counts once, when its last button goes down. Until its buttons are let go the game does not see them.
//!
//! `LARP_PAD_MENU_CHORD` is the launcher's own combination for the menu (`LB+RB`), off unless set. It comes on top of the list above and changes
//! nothing in it. Its buttons are the console pad's sixteen; a PlayStation pad's Create counts as View in it. One button alone is taken too: the
//! launcher warns that the game loses it (a trigger stays the game's).
//!
//! The menu can give another one while the game runs ([`set_menu_chord`]), which then counts in the variable's place.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use crate::Asked;
use crate::pad::{MENU, PadState, VIEW};
use crate::pad_bindings::{BUTTONS, REMAPS, button_index};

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

/// The menu has given no combination: the variable's counts.
const NOT_SAID: u32 = u32::MAX;
static SAID: AtomicU32 = AtomicU32::new(NOT_SAID);
/// The menu waits for a combination: no button does anything else.
pub(crate) static CAPTURING: AtomicBool = AtomicBool::new(false);

/// The menu's combination from now on: `Some(0)` for none, `None` for what `LARP_PAD_MENU_CHORD` says at the start.
pub fn set_menu_chord(buttons: Option<u32>) {
    SAID.store(buttons.unwrap_or(NOT_SAID), Relaxed);
}

/// While on, combinations and bound buttons do nothing, and [`crate::pads_now`] has the buttons as they are.
pub fn set_capturing_chord(on: bool) {
    CAPTURING.store(on, Relaxed);
}

/// What of a pad's buttons a combination for the menu can have (a PlayStation pad's Create is View).
pub fn chord_buttons(pad: &PadState) -> u32 {
    let held = held(pad);
    let view = if held & CREATE != 0 { VIEW } else { 0 };
    REMAPS.iter().fold(0, |all, b| all | b.bit) & (held | view)
}

#[derive(Clone, Debug, PartialEq)]
struct Hotkey {
    buttons: u32,
    asks: Asked,
    /// Create (PlayStation pads) counts as View.
    create_is_view: bool,
}

/// The buttons of `LARP_PAD_MENU_CHORD`; none if it is not set, empty or not understood (which is said).
pub fn menu_chord(value: Option<&str>) -> Option<u32> {
    let text = value?.trim();
    if text.is_empty() {
        return None;
    }
    let buttons = text.split('+').try_fold(0, |all, name| {
        let i = button_index(name)?;
        (i < REMAPS.len()).then(|| all | BUTTONS[i].bit)
    });
    if buttons.is_none() {
        tracing::warn!("input: LARP_PAD_MENU_CHORD: `{text}` is left out (buttons joined by +, such as LB+RB)");
    }
    buttons
}

/// A combination as it is written: `LB+RB`, the buttons in [`BUTTONS`]' order.
pub fn chord_text(buttons: u32) -> String {
    let name = |key: &str| match key {
        "view" => "View".to_owned(),
        "menu" => "Menu".to_owned(),
        "up" => "Up".to_owned(),
        "down" => "Down".to_owned(),
        "left" => "Left".to_owned(),
        "right" => "Right".to_owned(),
        short => short.to_ascii_uppercase(),
    };
    REMAPS.iter().filter(|b| buttons & b.bit != 0).map(|b| name(b.key)).collect::<Vec<_>>().join("+")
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
        let buttons = combination.split('+').try_fold(0, |all, name| Some(all | BUTTONS[button_index(name)?].bit))?;
        // (One button alone would be taken from the game for good.)
        (buttons.count_ones() >= 2).then_some(Hotkey { buttons, asks, create_is_view: false })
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
    /// Where the menu gives its combination, and what was last taken from there.
    said: Option<&'static AtomicU32>,
    taken: u32,
}

impl Hotkeys {
    pub(crate) fn from_env() -> Self {
        let env = Self::of(std::env::var("LARP_PAD_HOTKEYS").ok().as_deref()).with_menu_chord(std::env::var("LARP_PAD_MENU_CHORD").ok().as_deref());
        Self { said: Some(&SAID), ..env }
    }

    /// Takes the menu's combination in the place of the one there was.
    fn follow(&mut self) {
        let Some(said) = self.said.map(|said| said.load(Relaxed)) else { return };
        if said == NOT_SAID || said == self.taken {
            return;
        }
        self.taken = said;
        self.all.retain(|hotkey| !hotkey.create_is_view);
        if said != 0 {
            self.all.push(Hotkey { buttons: said, asks: Asked::Menu, create_is_view: true });
        }
    }

    /// One reading of the pad that asks nothing: what is held now has to be let go before it counts.
    pub(crate) fn pass(&mut self, pad: &PadState) {
        (self.before, self.latched) = (held(pad), 0);
    }

    fn with_menu_chord(mut self, value: Option<&str>) -> Self {
        if let Some(buttons) = menu_chord(value) {
            tracing::info!("input: {} on a controller opens and closes the menu (LARP_PAD_MENU_CHORD)", chord_text(buttons));
            self.all.push(Hotkey { buttons, asks: Asked::Menu, create_is_view: true });
        }
        self
    }

    fn of(value: Option<&str>) -> Self {
        Self { all: parse(value), before: 0, latched: 0, said: None, taken: NOT_SAID }
    }

    /// One reading of the pad: what is asked, and the pad without what asked it.
    pub(crate) fn step(&mut self, pad: &mut PadState, asked: &mut Vec<Asked>) {
        self.follow();
        let now = held(pad);
        let before = std::mem::replace(&mut self.before, now);
        let with_view = |held: u32| if held & CREATE != 0 { held | VIEW } else { held };
        for hotkey in &self.all {
            let (now, before) = if hotkey.create_is_view { (with_view(now), with_view(before)) } else { (now, before) };
            if now & hotkey.buttons == hotkey.buttons && now & !before & hotkey.buttons != 0 {
                // (Two combinations for one thing, made at once, ask for it once: the menu must not open and close again.)
                if !asked.contains(&hotkey.asks) {
                    asked.push(hotkey.asks.clone());
                }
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
    use crate::pad::{A, B, DOWN, LEFT, LEFT_SHOULDER, LEFT_STICK, RIGHT, RIGHT_SHOULDER, RIGHT_STICK, UP, X, Y};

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
        assert_eq!(parse(None), [Hotkey { buttons: CREATE | TOUCHPAD, asks: Asked::FirstPerson, create_is_view: false }]);
        assert!(parse(Some("none")).is_empty() && parse(Some("")).is_empty());
        let got = parse(Some("First_Person = Select + R3; settings=l1+r1+options, bogus=a+b, first_person=a, first_person=a+nope"));
        let want = [(VIEW | RIGHT_STICK, Asked::FirstPerson), (LEFT_SHOULDER | RIGHT_SHOULDER | MENU, Asked::Menu)];
        assert_eq!(got, want.map(|(buttons, asks)| Hotkey { buttons, asks, create_is_view: false }));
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
    fn the_menu_chord_is_understood_in_any_case_and_written_one_way() {
        for (text, buttons, written) in [
            ("LB+RB", LEFT_SHOULDER | RIGHT_SHOULDER, "LB+RB"),
            (" rb + lb + rb ", LEFT_SHOULDER | RIGHT_SHOULDER, "LB+RB"),
            ("ls+RS", LEFT_STICK | RIGHT_STICK, "LS+RS"),
            ("menu+view", VIEW | MENU, "View+Menu"),
            ("a+rt+LT", A | LT | RT, "A+LT+RT"),
            ("Right+left+DOWN+up+y+x+b", B | X | Y | UP | DOWN | LEFT | RIGHT, "B+X+Y+Up+Down+Left+Right"),
            ("view", VIEW, "View"),
        ] {
            assert_eq!(menu_chord(Some(text)), Some(buttons), "{text}");
            assert_eq!(chord_text(buttons), written);
            assert_eq!(menu_chord(Some(written)), Some(buttons), "{written}");
        }
        for bad in ["", "  ", "+", "LB+", "LB+nope", "LB RB", "LB,RB", "settings=lb+rb", "guide+a", "create+a", "touchpad", "paddle_l1+a"] {
            assert_eq!(menu_chord(Some(bad)), None, "{bad:?}");
        }
        assert_eq!(menu_chord(None), None);
    }

    #[test]
    fn without_a_menu_chord_nothing_is_different() {
        for off in [None, Some(""), Some("bogus")] {
            let keys = Hotkeys::of(None).with_menu_chord(off);
            assert_eq!(keys.all, Hotkeys::of(None).all, "{off:?}");
        }
        let mut keys = Hotkeys::of(None).with_menu_chord(None);
        assert_eq!(buttons(&mut keys, LEFT_SHOULDER | RIGHT_SHOULDER), (LEFT_SHOULDER | RIGHT_SHOULDER, 0));
    }

    #[test]
    fn the_menu_chord_asks_once_per_press_and_again_after_a_release() {
        const BOTH: u32 = LEFT_SHOULDER | RIGHT_SHOULDER;
        let mut keys = Hotkeys::of(None).with_menu_chord(Some("LB+RB"));
        assert_eq!(buttons(&mut keys, LEFT_SHOULDER), (LEFT_SHOULDER, 0));
        assert_eq!(after(&mut keys, PadState { buttons: BOTH, ..PadState::REST }), (PadState::REST, vec![Asked::Menu]));
        for _ in 0..100 {
            assert_eq!(buttons(&mut keys, BOTH), (0, 0), "held");
        }
        assert_eq!(buttons(&mut keys, LEFT_SHOULDER), (0, 0), "one still held stays ours");
        assert_eq!(buttons(&mut keys, 0), (0, 0));
        assert_eq!(buttons(&mut keys, BOTH), (0, 1), "pressed anew");
        buttons(&mut keys, 0);
        assert_eq!(buttons(&mut keys, LEFT_SHOULDER), (LEFT_SHOULDER, 0), "alone it is the game's again");
    }

    #[test]
    fn triggers_and_a_playstation_pads_create_work_in_the_menu_chord() {
        let mut keys = Hotkeys::of(None).with_menu_chord(Some("LT+RT+A"));
        let pulled = PadState { left_trigger: 1.0, right_trigger: 1.0, ..PadState::REST };
        assert_eq!(after(&mut keys, pulled).1, vec![]);
        assert_eq!(after(&mut keys, PadState { buttons: A, ..pulled }), (pulled, vec![Asked::Menu]));
        assert_eq!(after(&mut keys, PadState { buttons: A, ..pulled }).1, vec![]);

        let mut keys = Hotkeys::of(None).with_menu_chord(Some("View+Menu"));
        assert_eq!(buttons(&mut keys, CREATE), (CREATE, 0));
        assert_eq!(buttons(&mut keys, CREATE | MENU), (CREATE, 1));
        assert_eq!(buttons(&mut keys, CREATE | MENU), (CREATE, 0));
        assert_eq!(buttons(&mut keys, CREATE), (CREATE, 0));
        buttons(&mut keys, 0);
        assert_eq!(buttons(&mut keys, VIEW | MENU), (0, 1), "an Xbox pad's View");
    }

    #[test]
    fn the_menus_combination_takes_the_variables_place_at_once() {
        static SAID: AtomicU32 = AtomicU32::new(NOT_SAID);
        const BOTH: u32 = LEFT_SHOULDER | RIGHT_SHOULDER;
        let mut keys = Hotkeys { said: Some(&SAID), ..Hotkeys::of(None).with_menu_chord(Some("LB+RB")) };
        assert_eq!(buttons(&mut keys, BOTH), (0, 1), "the variable's, while the menu says nothing");
        buttons(&mut keys, 0);
        SAID.store(LEFT_STICK | RIGHT_STICK, Relaxed);
        assert_eq!(buttons(&mut keys, BOTH), (BOTH, 0));
        buttons(&mut keys, 0);
        assert_eq!(buttons(&mut keys, LEFT_STICK | RIGHT_STICK), (0, 1));
        buttons(&mut keys, 0);
        SAID.store(0, Relaxed);
        assert_eq!(buttons(&mut keys, LEFT_STICK | RIGHT_STICK), (LEFT_STICK | RIGHT_STICK, 0));
        assert_eq!(keys.all, Hotkeys::of(None).all, "the others stay");
    }

    #[test]
    fn a_capture_reads_the_pads_sixteen_buttons_with_create_as_view() {
        let pad = PadState { buttons: CREATE | TOUCHPAD | GUIDE | A, left_trigger: 1.0, ..PadState::REST };
        assert_eq!(chord_buttons(&pad), VIEW | A | LT);
        assert_eq!(chord_text(chord_buttons(&pad)), "A+LT+View");
    }

    #[test]
    fn two_combinations_for_the_menu_ask_once() {
        let mut keys = Hotkeys::of(Some("settings=lb+rb")).with_menu_chord(Some("LB+RB"));
        assert_eq!(buttons(&mut keys, LEFT_SHOULDER | RIGHT_SHOULDER), (0, 1));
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
