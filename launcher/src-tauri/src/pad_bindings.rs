//! What a controller's buttons do in Native: the `bind_<button>` lines of `settings.ini`'s section `[controller]`, which its F1 menu writes too.
//!
//! Native reads them (`native/crates/tequila-input/src/pad_bindings.rs`); the names here are its names, and a test holds the two together. This
//! changes the lines of single buttons only. Combinations (`bind_create_x`) and macros (`macro_1`) are left as the player wrote them.

use std::{collections::BTreeMap, path::Path};

use anyhow::{Context, Result};
use serde::Serialize;

use crate::settings::{self, comment_only, entry};

const SECTION: &str = "[controller]";
const DEFAULT: &str = "default";
const MACROS: usize = 4;

/// A button's name in the file, and the other names Native takes for it.
const BUTTONS: [(&str, &[&str]); 24] = [
    ("a", &["cross"]),
    ("b", &["circle"]),
    ("x", &["square"]),
    ("y", &["triangle"]),
    ("lb", &["l1"]),
    ("rb", &["r1"]),
    ("lt", &["l2"]),
    ("rt", &["r2"]),
    ("ls", &["l3"]),
    ("rs", &["r3"]),
    ("view", &["select", "back"]),
    ("menu", &["start", "options"]),
    ("up", &[]),
    ("down", &[]),
    ("left", &[]),
    ("right", &[]),
    ("create", &["share"]),
    ("touchpad", &["touch"]),
    ("guide", &["ps", "home", "xbox"]),
    ("misc", &["mute", "mic", "capture"]),
    ("paddle_r1", &["p1"]),
    ("paddle_l1", &["p3"]),
    ("paddle_r2", &["p2"]),
    ("paddle_l2", &["p4"]),
];

/// How many of them are the game's own, which another button can stand for (`pad:<button>`).
const GAMES: usize = 16;

/// What else a button can do, and the other names Native takes for it.
const ACTIONS: [(&str, &[&str]); 6] = [
    (DEFAULT, &["", "title"]),
    ("none", &["off", "disabled"]),
    ("menu", &["f1", "settings"]),
    ("stats_panel", &["stats", "panel", "f3"]),
    ("first_person", &["firstperson", "f7"]),
    ("screenshot", &["screen_shot", "photo"]),
];

fn named(names: &[(&'static str, &[&str])], name: &str) -> Option<&'static str> {
    names.iter().find(|(own, others)| *own == name || others.contains(&name)).map(|(own, _)| *own)
}

/// The button whose own line has this key.
fn button_of(key: &str) -> Option<&'static str> {
    named(&BUTTONS, key.to_ascii_lowercase().strip_prefix("bind_")?)
}

/// An action as Native writes it, from any way it reads it.
fn action(text: &str) -> Option<String> {
    let text = text.trim().to_ascii_lowercase().replace('-', "_");
    if let Some(own) = named(&ACTIONS, &text) {
        return Some(own.to_owned());
    }
    if let Some(n) = text.strip_prefix("macro_").or_else(|| text.strip_prefix("macro")) {
        let n: usize = n.parse().ok()?;
        return (1..=MACROS).contains(&n).then(|| format!("macro_{n}"));
    }
    if let Some(name) = text.strip_prefix("trainer:").map(str::trim) {
        let valid = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        return valid.then(|| format!("trainer:{name}"));
    }
    let name = text.strip_prefix("pad:").or_else(|| text.strip_prefix("pad_"))?;
    named(&BUTTONS[..GAMES], name.trim()).map(|button| format!("pad:{button}"))
}

#[derive(Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PadBindings {
    /// The buttons that do something else, and what.
    pub buttons: BTreeMap<String, String>,
    /// The macros that are written (1 to 4).
    pub macros: Vec<usize>,
}

/// As Native reads the file: the last line that makes sense counts.
fn parse(text: &str) -> PadBindings {
    let mut found = PadBindings::default();
    let mut macros = [false; MACROS];
    for (key, value) in text.trim_start_matches('\u{feff}').lines().filter_map(entry) {
        if let (Some(button), Some(action)) = (button_of(key), action(value)) {
            if action == DEFAULT {
                found.buttons.remove(button);
            } else {
                found.buttons.insert(button.to_owned(), action);
            }
        } else if let Some(n) = key.to_ascii_lowercase().strip_prefix("macro_").and_then(|n| n.parse::<usize>().ok())
            && let Some(written) = n.checked_sub(1).and_then(|n| macros.get_mut(n))
        {
            *written = !value.is_empty();
        }
    }
    found.macros = (1..=MACROS).filter(|n| macros[n - 1]).collect();
    found
}

/// `text` with `button` doing `action`. Default is no line at all; every other line stays, and so do comments.
fn bind(text: &str, button: &str, to: &str) -> Result<String> {
    let button = BUTTONS.iter().find(|(own, _)| *own == button).context("Unknown controller button")?.0;
    let to = action(to).context("Unknown controller button action")?;
    if parse(text).buttons.get(button).map_or(DEFAULT, String::as_str) == to {
        return Ok(text.to_owned());
    }
    let (bom, source) = text.strip_prefix('\u{feff}').map_or(("", text), |source| ("\u{feff}", source));
    let newline = if source.contains("\r\n") || source.is_empty() { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = source.split_inclusive('\n').map(str::to_owned).collect();
    let its = |line: &str| entry(line).is_some_and(|(key, _)| button_of(key) == Some(button));
    let last = lines.iter().rposition(|line| its(line));
    for (i, line) in lines.iter_mut().enumerate() {
        if !its(line) {
            continue;
        }
        if to != DEFAULT && last == Some(i) {
            let (key, value) = line.split_once('=').context("A setting has a value")?;
            let (body, end) = value.split_at(value.trim_end_matches(['\r', '\n']).len());
            let comment = body.find([';', '#']).map_or(String::new(), |at| format!(" {}", &body[at..]));
            *line = format!("{} = {to}{comment}{end}", key.trim_end());
        } else {
            *line = comment_only(line).unwrap_or_default();
        }
    }
    if to != DEFAULT && last.is_none() {
        let new = format!("bind_{button} = {to}{newline}");
        if let Some(line) = lines.last_mut().filter(|line| !line.ends_with('\n')) {
            line.push_str(newline);
        }
        if let Some(start) = lines.iter().rposition(|line| line.trim().eq_ignore_ascii_case(SECTION)) {
            let inside = lines[start + 1..].iter().take_while(|line| !line.trim_start().starts_with('['));
            let after = inside.enumerate().filter(|(_, line)| entry(line).is_some()).last().map_or(start, |(i, _)| start + 1 + i);
            lines.insert(after + 1, new);
        } else {
            if lines.last().is_some_and(|line| !line.trim().is_empty()) {
                lines.push(newline.to_owned());
            }
            lines.extend([format!("{SECTION}{newline}"), new]);
        }
    }
    Ok(format!("{bom}{}", lines.concat()))
}

pub fn load(data_dir: &Path) -> Result<PadBindings> {
    Ok(parse(&settings::read_optional(&settings::path(data_dir))?))
}

fn change(data_dir: &Path, new: impl FnOnce(&str) -> Result<String>) -> Result<PadBindings> {
    let path = settings::path(data_dir);
    let before = settings::read_optional(&path)?;
    let after = new(&before)?;
    if after != before {
        settings::atomic_write(&path, after.as_bytes())?;
    }
    Ok(parse(&after))
}

/// Writes what one button does.
pub fn save(data_dir: &Path, button: &str, action: &str) -> Result<PadBindings> {
    change(data_dir, |text| bind(text, button, action))
}

/// Every button alone does the game's own again.
pub fn reset(data_dir: &Path) -> Result<PadBindings> {
    change(data_dir, |text| BUTTONS.iter().try_fold(text.to_owned(), |text, (button, _)| bind(&text, button, DEFAULT)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NATIVE: &str = include_str!("../../../native/crates/tequila-input/src/pad_bindings.rs");
    const PAGE: &str = include_str!("../../src/controls.ts");

    fn buttons(text: &str) -> Vec<(String, String)> {
        parse(text).buttons.into_iter().collect()
    }

    fn all_actions() -> Vec<String> {
        let own = ACTIONS.iter().map(|(name, _)| (*name).to_owned());
        let pad = BUTTONS[..GAMES].iter().map(|(name, _)| format!("pad:{name}"));
        own.chain((1..=MACROS).map(|n| format!("macro_{n}"))).chain(pad).collect()
    }

    /// Each quoted word of `text`.
    fn words(text: &str) -> Vec<&str> {
        text.split('"').skip(1).step_by(2).collect()
    }

    #[test]
    fn the_names_are_natives() {
        let source = NATIVE.replace("\r\n", "\n");
        let table = source.split_once("pub const BUTTONS").unwrap().1.split_once("];").unwrap().0;
        assert_eq!(words(table), BUTTONS.map(|(own, _)| own));
        assert!(source.contains(&format!("BUTTONS.split_at({GAMES})")) && source.contains(&format!("MACROS: usize = {MACROS};")));
        // The other names, as its two readers have them: `"a" | "cross" => "a",` and `"menu" | "f1" | "settings" => Action::Menu,`.
        let arms = |from: &str| -> Vec<Vec<String>> {
            let body = source.split_once(from).unwrap().1.split_once("_ =>").unwrap().0;
            let arms = body.lines().filter_map(|line| line.split_once("=>"));
            arms.map(|(names, _)| words(names).into_iter().map(str::to_owned).collect()).filter(|names: &Vec<_>| !names.is_empty()).collect()
        };
        let mut read = arms("pub fn button_index");
        read.sort_by_key(|names| BUTTONS.iter().position(|(own, _)| *own == names[0]));
        let with_others = |(own, others): &(&str, &[&str])| [&[*own], *others].concat().iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        assert_eq!(read, BUTTONS.iter().map(with_others).collect::<Vec<_>>());
        let sorted = |mut names: Vec<String>| {
            names.sort();
            names
        };
        let read: Vec<_> = arms("pub fn parse(text: &str) -> Option<Action>").into_iter().map(sorted).collect();
        assert_eq!(read, ACTIONS.iter().map(with_others).map(sorted).collect::<Vec<_>>());
        // It writes them with the same names.
        let writes = source.split_once("pub fn text(self)").unwrap().1.split_once("pub fn parse").unwrap().0;
        assert!(ACTIONS.iter().all(|(own, _)| writes.contains(&format!("\"{own}\".to_owned()"))));
        for action_text in all_actions() {
            assert_eq!(action(&action_text), Some(action_text));
        }
    }

    #[test]
    fn the_page_has_every_button_and_action() {
        let keys = |from: &str| -> Vec<String> {
            let list = PAGE.split_once(from).unwrap().1.split_once("\n]").unwrap().0;
            list.split("key: '").skip(1).map(|rest| rest.split_once('\'').unwrap().0.to_owned()).collect()
        };
        assert_eq!(keys("export const padBindButtons"), BUTTONS.map(|(own, _)| own.to_owned()));
        assert_eq!(keys("export const padBindActions"), ACTIONS.map(|(own, _)| own.to_owned()));
    }

    #[test]
    fn it_reads_what_native_reads() {
        let text = "\u{feff}BIND_P3 = Stats-Panel ; mine\r\n[controller]\r\nbind_cross = pad:circle\r\nbind_a = jump\r\nbind_b = menu\nbind_b = default\n\
            bind_create_x = screenshot\nbind_view+a = menu\nbind_nope = menu\nbind_misc = trainer:heal\nbind_guide = macro2\n; bind_y = none\n\
            macro_2 = a, b\nmacro_1 =\nmacro_9 = a\nmacro_0 = a\n";
        let found = parse(text);
        let want = [("a", "pad:b"), ("guide", "macro_2"), ("misc", "trainer:heal"), ("paddle_l1", "stats_panel")];
        assert_eq!(found.buttons, want.map(|(b, a)| (b.to_owned(), a.to_owned())).into());
        assert_eq!(found.macros, [2]);
        for wrong in ["jump", "macro_5", "macro_0", "pad:guide", "pad:", "trainer:", "trainer:a b"] {
            assert_eq!(action(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_button_is_changed_in_place_and_nothing_else() {
        let before = "; my file\r\n[picture]\r\nupscaler = dlss\r\n\r\n[controller]\r\nbind_a = pad:b ; swapped\r\nbind_create_x = screenshot\r\nmacro_1 = a 50, wait 20, b\r\n\r\n[new]\r\nunknown = 3";
        let after = bind(before, "a", "pad:x").unwrap();
        assert_eq!(after, before.replace("pad:b ; swapped", "pad:x ; swapped"));
        let added = bind(before, "paddle_r1", "menu").unwrap();
        assert_eq!(added, before.replace("wait 20, b\r\n", "wait 20, b\r\nbind_paddle_r1 = menu\r\n") + "\r\n");
        assert_eq!(bind(before, "a", "pad:b").unwrap(), before);
        // Default is no line, and a comment beside it stays.
        assert_eq!(bind(before, "a", "default").unwrap(), before.replace("bind_a = pad:b ; swapped", "; swapped"));
        assert_eq!(bind(&added, "paddle_r1", "default").unwrap(), before.to_owned() + "\r\n");
        // Another name for the button, or several lines: one is left.
        let several = "bind_cross = menu\nbind_a = none\nbind_b = none\nbind_a = jump\n";
        assert_eq!(bind(several, "a", "pad:y").unwrap(), "bind_b = none\nbind_a = pad:y\n");
        assert_eq!(bind(several, "a", "default").unwrap(), "bind_b = none\n");
        for (button, action) in [("nope", "menu"), ("cross", "menu"), ("a", "jump"), ("a", "menu\nfoo = 1"), ("create_x", "menu")] {
            assert!(bind(before, button, action).is_err(), "{button} {action}");
        }
    }

    #[test]
    fn every_choice_comes_back_and_a_reset_leaves_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let path = settings::path(dir.path());
        // Nothing to say, nothing written.
        assert_eq!(save(dir.path(), "a", "default").unwrap(), PadBindings::default());
        assert_eq!(reset(dir.path()).unwrap(), PadBindings::default());
        assert!(!path.exists());
        save(dir.path(), "a", "pad:b").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[controller]\r\nbind_a = pad:b\r\n");
        for (button, _) in BUTTONS {
            for action in all_actions() {
                let found = save(dir.path(), button, &action).unwrap();
                assert_eq!(found.buttons.get(button).map_or(DEFAULT, String::as_str), action);
            }
        }
        assert_eq!(load(dir.path()).unwrap().buttons.len(), BUTTONS.len());
        let rest = "[picture]\nupscaler = dlss\n[controller]\nbind_create_x = menu\nmacro_1 = a\n";
        std::fs::write(&path, rest.to_owned() + "bind_a = pad:b\nbind_p1 = none\n").unwrap();
        // The launcher's other settings keep these lines, and the other way round.
        settings::save(dir.path(), &[("upscaler".to_owned(), "fsr".to_owned())].into()).unwrap();
        assert_eq!(load(dir.path()).unwrap().buttons.len(), 2);
        assert_eq!(reset(dir.path()).unwrap(), PadBindings { macros: vec![1], ..Default::default() });
        assert_eq!(std::fs::read_to_string(&path).unwrap(), rest.replace("dlss", "fsr"));
        assert_eq!(buttons(rest), []);
    }
}
