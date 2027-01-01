//! Whole layouts of the keys: the usual one, and the two others Darner has. (Its names, keys and rules are `gameinput/mouse.rs`', GPL-3.0-or-later.)
//!
//! Darner has a row for each thing a player does, `bindings.ini` a line for each button of a pad; [`MADE_OF`] says which rows make up a line. In a
//! layout of Darner's a key presses the button it is set to, whatever layout the game has for pads (`AutoPadLayout = 0`).
use std::collections::HashMap;
use std::path::PathBuf;

use crate::controls_ini::{keys, no_key};
use crate::mnk::{CONTROLS, DEFAULT_BINDINGS_INI, has_the_keys_of, is_own, key, rewrite, with_lines, with_old_keys};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// What a new `bindings.ini` has; Darner's file calls it `darner`.
    Usual,
    Classic,
    Modern,
    /// Whatever the player made of one of them.
    Custom,
}

/// Rows of Darner's, with their keys.
type Rows = &'static [(&'static str, &'static str)];

/// Darner's own layout. (Which rows a player changed is seen by it.)
const DARNER: Rows = &[
    ("move_up", "W"), ("move_down", "S"), ("move_left", "A"), ("move_right", "D"),
    ("look_up", "none"), ("look_down", "none"), ("look_left", "none"), ("look_right", "none"),
    ("shoot_key", "Mouse1"), ("aim_key", "Mouse2"), ("sprint", "Shift"), ("reload", "R"), ("jump", "Space"),
    ("enter_vehicle", "F"), ("weapon_wheel", "Tab"), ("cover", "Q"), ("crouch", "Ctrl"), ("look_behind", "Mouse3"),
    ("view", "V"), ("menu", "Esc"), ("dpad_up", "Up"), ("dpad_down", "Down"), ("dpad_left", "Left"), ("dpad_right", "Right"),
    ("handbrake", "Space"), ("focus", "none"), ("right_stick_mouse", "none"), ("confirm", "Enter"), ("cancel", "Backspace"),
    ("interact", "none"), ("map", "none"), ("pause", "none"),
];

const CLASSIC: Rows = &[
    ("move_up", "W"), ("move_down", "S"), ("move_left", "A"), ("move_right", "D"),
    ("look_up", "I"), ("look_down", "K"), ("look_left", "J"), ("look_right", "L"),
    ("walk", "G"), ("sprint", "Shift"), ("jump", "Space, B"), ("crouch", "Ctrl"), ("reload", "Backspace"),
    ("enter_vehicle", "F, E"), ("interact", "none"), ("weapon_wheel", "Tab"), ("cover", "Q, Mouse3"), ("look_behind", "C"),
    ("focus", "CapsLock"), ("confirm", "Enter"), ("cancel", "Backspace"), ("view", "V, M"), ("menu", "Esc"), ("pause", "P"), ("map", "none"),
    ("dpad_up", "Up, T"), ("dpad_down", "Down"), ("dpad_left", "Left"), ("dpad_right", "Right"),
    ("aim_key", "Z"), ("shoot_key", "X"), ("handbrake", "Space"), ("right_stick_mouse", "Alt"), ("horn", "G"), ("headlights", "H"),
    ("flight_yaw_left", "A, Num7"), ("flight_yaw_right", "D, Num9"), ("flight_pitch_down", "Num8, I"), ("flight_pitch_up", "Num5, K"),
    ("flight_gear", "G"),
];

/// What Darner's rows have without a line.
const MODERN: Rows = &[
    ("move_up", "W"), ("move_down", "S"), ("move_left", "A"), ("move_right", "D"),
    ("look_up", "I"), ("look_down", "K"), ("look_left", "J"), ("look_right", "L"),
    ("sprint", "Shift"), ("jump", "Space"), ("reload", "R"), ("enter_vehicle", "F"), ("interact", "E"), ("confirm", "Enter"), ("cancel", "Backspace"),
    ("weapon_wheel", "Tab"), ("cover", "Q"), ("crouch", "Ctrl"), ("look_behind", "C"), ("focus", "CapsLock"), ("view", "V"),
    ("menu", "Esc"), ("pause", "P"), ("map", "M"), ("dpad_up", "Up"), ("dpad_down", "Down"), ("dpad_left", "Left"), ("dpad_right", "Right"),
    ("shoot_key", "X"), ("aim_key", "Z"), ("handbrake", "Space"), ("right_stick_mouse", "Alt"),
];

/// Darner's names for one row: the first that is in the file counts.
type Names = &'static [&'static str];

/// A line of `bindings.ini`, and the rows of Darner's that make it up.
const MADE_OF: &[(&str, &[Names])] = &[
    ("MoveUp", &[&["move_up", "moveup"]]),
    ("MoveDown", &[&["move_down", "movedown"]]),
    ("MoveLeft", &[&["move_left", "moveleft"]]),
    ("MoveRight", &[&["move_right", "moveright"]]),
    ("Sprint", &[&["sprint", "a"]]),
    // (Prompts show the first key.)
    ("A", &[&["confirm"], &["sprint", "a"]]),
    ("B", &[&["reload", "b"], &["cancel"]]),
    ("X", &[&["jump", "x"], &["melee"]]),
    ("Y", &[&["enter_vehicle", "y"]]),
    ("LB", &[&["weapon_wheel", "lb"]]),
    ("RB", &[&["cover", "rb"]]),
    ("LS", &[&["crouch", "ls"]]),
    ("RS", &[&["look_behind", "rs"]]),
    ("LT", &[&["aim_key", "lt"]]),
    ("RT", &[&["shoot_key", "rt"]]),
    ("Menu", &[&["menu", "start"], &["pause"], &["map"]]),
    ("View", &[&["view", "back", "select"]]),
    ("DpadUp", &[&["dpad_up", "dpadup"]]),
    ("DpadDown", &[&["dpad_down", "dpaddown"]]),
    ("DpadLeft", &[&["dpad_left", "dpadleft"]]),
    ("DpadRight", &[&["interact"], &["dpad_right", "dpadright"]]),
    ("LookUp", &[&["look_up", "lookup"]]),
    ("LookDown", &[&["look_down", "lookdown"]]),
    ("LookLeft", &[&["look_left", "lookleft"]]),
    ("LookRight", &[&["look_right", "lookright"]]),
    ("Focus", &[&["focus"]]),
    ("Walk", &[&["walk"]]),
    ("Handbrake", &[&["handbrake", "driverhandbrake"]]),
    ("RightStickMouse", &[&["right_stick_mouse", "rightstickmouse"]]),
    ("Horn", &[&["horn"]]),
    ("Headlights", &[&["headlights"]]),
    ("AircraftGear", &[&["flight_gear", "flightgear"]]),
    ("AircraftYawLeft", &[&["flight_yaw_left", "flightyawleft"]]),
    ("AircraftYawRight", &[&["flight_yaw_right", "flightyawright"]]),
    ("AircraftPitchForward", &[&["flight_pitch_down", "flightpitchdown"]]),
    ("AircraftPitchBack", &[&["flight_pitch_up", "flightpitchup"]]),
];

/// The lines that take one key.
const ONE_KEY: &[&str] = &["Handbrake", "RightStickMouse", "Horn", "Headlights", "AircraftGear", "AircraftYawLeft", "AircraftYawRight"];

/// Darner's file, as `controls_ini` reads one.
type Said = HashMap<String, String>;

fn said_of<'a>(said: &'a Said, names: Names) -> Option<Vec<&'a str>> {
    names.iter().find_map(|&name| said.get(name)).and_then(|value| keys(value))
}

fn row_of(rows: Rows, names: Names) -> Option<Vec<&'static str>> {
    rows.iter().find(|(row, _)| names.contains(row)).and_then(|(_, value)| keys(value))
}

fn same(a: &[&str], b: &[&str]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| key(a) == key(b))
}

/// The lines of `bindings.ini` for what `said` has, and `rows` where it has nothing. A line none of them speaks of is left out: it is as usual.
fn composed(said: &Said, rows: Rows) -> Vec<(&'static str, String)> {
    let mut all: Vec<(&str, Vec<&str>)> = Vec::new();
    for &(line, parts) in MADE_OF {
        let found: Vec<_> = parts.iter().filter_map(|names| said_of(said, names).or_else(|| row_of(rows, names))).collect();
        if found.is_empty() {
            continue;
        }
        // (The mouse's two buttons are these two's in every layout of Darner's.)
        let mut on: Vec<&str> = match line { "LT" => vec!["Mouse2"], "RT" => vec!["Mouse1"], _ => Vec::new() };
        for name in found.into_iter().flatten() {
            if !on.iter().any(|has| key(has) == key(name)) {
                on.push(name);
            }
        }
        all.push((line, on));
    }
    let on = |line: &str| all.iter().find(|(name, _)| *name == line).map(|(_, on)| on.clone()).unwrap_or_default();
    let is_on = |lines: &[&str], name: &str| lines.iter().flat_map(|line| on(line)).any(|has| key(has) == key(name));
    let mut lines = Vec::new();
    for (line, on) in &all {
        let one = ONE_KEY.contains(line);
        // A steers a plane here, which Darner has as a yaw key too: the other key of such a row is the one for it.
        let mut on = on.iter().filter(|name| !line.starts_with("AircraftYaw") || !is_on(&["MoveLeft", "MoveRight"], name)).copied();
        let text = if one { on.next().unwrap_or("none").to_owned() } else { on.collect::<Vec<_>>().join(", ") };
        lines.push((*line, if text.is_empty() { "none".into() } else { text }));
    }
    // What only this side has gives way where the key is for something else in the same moment.
    for line in ["QuickThrow", "SwitchShoulder"] {
        if is_on(&["Walk", "LT", "RT"], usual(line)) {
            lines.push((line, "none".into()));
        }
    }
    lines.push(("AutoPadLayout", "0".into()));
    lines
}

fn usual(line: &str) -> &'static str {
    CONTROLS.iter().find(|m| m.key == line).map_or("none", |m| m.default_text)
}

/// The lines that Darner's file makes different from the usual `bindings.ini` (or the same: who writes them looks). Which layout the file is for is
/// told as Darner tells it: by its `profile`; without one, no keys at all are the usual layout.
pub(crate) fn rows(said: &Said) -> Vec<(&'static str, String)> {
    let any = MADE_OF.iter().flat_map(|(_, parts)| *parts).any(|names| said_of(said, names).is_some());
    match said.get("profile").and_then(|name| Layout::parse(name)) {
        Some(Layout::Usual) => {
            let changed: Said = MADE_OF.iter().flat_map(|(_, parts)| *parts)
                .filter(|names| said_of(said, names).is_some_and(|is| !same(&is, &row_of(DARNER, names).unwrap_or_default())))
                .flat_map(|names| names.iter().filter_map(|&name| said.get_key_value(name)))
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect();
            if changed.is_empty() {
                return Vec::new();
            }
            let mut lines = composed(&changed, DARNER);
            lines.retain(|(line, _)| {
                let parts = MADE_OF.iter().find(|(name, _)| name == line).map(|(_, parts)| *parts);
                parts.is_none_or(|parts| parts.iter().any(|names| said_of(&changed, names).is_some()))
            });
            lines
        }
        Some(Layout::Classic) => composed(said, CLASSIC),
        // (Darner would take the Classic layout. Here nobody chose it: the file may only be there for its vibration.)
        None if !any => Vec::new(),
        _ => composed(said, MODERN),
    }
}

impl Layout {
    pub const ALL: [Self; 4] = [Self::Usual, Self::Classic, Self::Modern, Self::Custom];

    /// As Darner's files name it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Usual => "tequila",
            Self::Classic => "classic",
            Self::Modern => "modern",
            Self::Custom => "custom",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().to_ascii_lowercase();
        if text == "default" { Some(Self::Modern) } else { Self::ALL.into_iter().find(|l| l.as_str() == text) }
    }

    /// Every line of `bindings.ini` with a key of the game's, as this layout has it. (Tequila's own keys stay as the player has them.)
    pub(crate) fn lines(self) -> Vec<(&'static str, String)> {
        let own = match self {
            Self::Usual | Self::Custom => Vec::new(),
            Self::Classic => composed(&Said::new(), CLASSIC),
            Self::Modern => composed(&Said::new(), MODERN),
        };
        let mut all: Vec<(&str, String)> = CONTROLS.iter().filter(|m| !is_own(m.key)).map(|m| (m.key, m.default_text.to_owned())).collect();
        all.push(("AutoPadLayout", "1".into()));
        for (line, value) in &mut all {
            if let Some((_, new)) = own.iter().find(|(name, _)| name == line) {
                value.clone_from(new);
            }
        }
        all
    }
}

/// The layout the keys in use are of.
pub fn layout() -> Layout {
    let is = |layout: &Layout| {
        let text = with_lines(DEFAULT_BINDINGS_INI, layout.lines());
        has_the_keys_of(&text) || has_the_keys_of(&with_old_keys(&text))
    };
    [Layout::Usual, Layout::Classic, Layout::Modern].into_iter().find(is).unwrap_or(Layout::Custom)
}

/// Every key as `layout` has it, at once; other options stay. What the file said before stays beside it. (`Custom` is what there is.)
pub fn set_layout(layout: Layout) -> Result<PathBuf, String> {
    if layout == Layout::Custom {
        return crate::mnk::bindings_path().ok_or_else(|| "bindings.ini not active".into());
    }
    let path = rewrite(|now| with_lines(now, layout.lines()))?;
    tracing::info!(layout = layout.as_str(), "mouse and keyboard: another layout");
    Ok(path)
}

/// The labels of the other controls that have `vk` too, for a page that sets keys.
pub fn also_on(control_key: &str, vk: u8) -> Vec<&'static str> {
    let has = |line: &str| {
        let on = crate::mnk::format_binding(line);
        !no_key(&on) && on.split(',').any(|name| key(name.trim()) == Some(vk))
    };
    CONTROLS.iter().filter(|m| !m.key.eq_ignore_ascii_case(control_key) && has(m.key)).map(|m| m.label).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(layout: Layout, line: &str) -> String {
        layout.lines().into_iter().find(|(name, _)| *name == line).unwrap_or_else(|| panic!("no {line}")).1
    }

    #[test]
    fn every_line_and_key_of_a_layout_is_known() {
        for (line, _) in MADE_OF {
            assert!(CONTROLS.iter().any(|m| m.key == *line), "{line}");
        }
        for (row, value) in [DARNER, CLASSIC, MODERN].into_iter().flatten() {
            assert!(MADE_OF.iter().flat_map(|(_, parts)| *parts).any(|names| names.contains(row)), "{row}");
            assert!(no_key(value) || value.split(',').all(|name| key(name).is_some()), "{row} = {value}");
        }
    }

    #[test]
    fn the_usual_layout_is_the_usual_file() {
        assert_eq!(with_lines(DEFAULT_BINDINGS_INI, Layout::Usual.lines()), DEFAULT_BINDINGS_INI);
    }

    #[test]
    fn a_layout_leaves_tequilas_own_keys_alone() {
        let mine = DEFAULT_BINDINGS_INI.replace("ToggleNeuralRendering = F3", "ToggleNeuralRendering = none").replace("= F5", "= F2");
        for layout in [Layout::Usual, Layout::Classic, Layout::Modern] {
            let text = with_lines(&mine, layout.lines());
            assert!(text.contains("\nToggleNeuralRendering = none\nToggleOnFoot = F2\nToggleCursorLock = F6\n"), "{layout:?}");
        }
    }

    #[test]
    fn the_classic_layout() {
        let is = |line| of(Layout::Classic, line);
        assert_eq!(["A", "B", "X", "Y"].map(is), ["Enter, Shift", "Backspace", "Space, B", "F, E"]);
        assert_eq!(["LT", "RT", "Menu", "View", "RB"].map(is), ["Mouse2, Z", "Mouse1, X", "Esc, P", "V, M", "Q, Mouse3"]);
        assert_eq!(["Horn", "Walk", "QuickThrow", "SwitchShoulder", "AutoPadLayout"].map(is), ["G", "G", "none", "none", "0"]);
        assert_eq!(["AircraftYawLeft", "AircraftYawRight", "AircraftPitchForward", "Dive"].map(is), ["Num7", "Num9", "Num8, I", "Ctrl"]);
    }

    #[test]
    fn the_modern_layout() {
        let is = |line| of(Layout::Modern, line);
        assert_eq!(["B", "DpadRight", "Menu", "RS", "Walk", "Horn", "QuickThrow"].map(is), ["R, Backspace", "E, Right", "Esc, P, M", "C", "none", "N", "G"]);
    }

    #[test]
    fn a_layouts_name() {
        assert_eq!(["tequila", " Classic", "default", "none"].map(Layout::parse), [Some(Layout::Usual), Some(Layout::Classic), Some(Layout::Modern), None]);
    }
}
