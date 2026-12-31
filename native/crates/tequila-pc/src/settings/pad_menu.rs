//! The controller combination that opens F10, as its page "Controls" and the launcher have it: `pad_menu = on|off` and
//! `pad_menu_chord = LB+RB` in settings.ini.
//!
//! With a `pad_menu` line the file counts, and `LARP_PAD_MENU_CHORD` (the launcher's variable) does not. Without one the variable does. The
//! launcher writes the same lines when the choice is changed there, so whoever changed it last counts.
use std::sync::{Mutex, PoisonError};

/// On or off, and the buttons (0: none chosen).
static NOW: Mutex<(bool, u32)> = Mutex::new((false, 0));

pub(crate) fn now() -> (bool, u32) {
    *NOW.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn is(key: &str) -> bool {
    matches!(key, "pad_menu" | "pad_menu_chord")
}

fn parse(text: Option<&str>) -> u32 {
    tequila_input::menu_chord(text).unwrap_or(0)
}

/// What the file and the variable come to, and what to tell the pads (`None`: the variable's).
fn chosen(on: Option<&str>, chord: Option<&str>, variable: Option<&str>) -> ((bool, u32), Option<u32>) {
    let Some(on) = on else {
        let buttons = parse(variable);
        return ((buttons != 0, buttons), None);
    };
    let (on, buttons) = (on.eq_ignore_ascii_case("on"), parse(chord));
    ((on, buttons), Some(if on { buttons } else { 0 }))
}

pub(super) fn load<'a>(lines: impl Iterator<Item = (&'a str, &'a str)>) {
    let (mut on, mut chord) = (None, None);
    for (key, value) in lines {
        match key {
            "pad_menu" => on = Some(value),
            "pad_menu_chord" => chord = Some(value),
            _ => {}
        }
    }
    let (now, said) = chosen(on, chord, std::env::var("LARP_PAD_MENU_CHORD").ok().as_deref());
    *NOW.lock().unwrap_or_else(PoisonError::into_inner) = now;
    tequila_input::set_menu_chord(said);
}

/// Counts at once, and is written into the file.
pub(crate) fn set(on: bool, buttons: u32) -> Result<(), String> {
    *NOW.lock().unwrap_or_else(PoisonError::into_inner) = (on, buttons);
    tequila_input::set_menu_chord(Some(if on { buttons } else { 0 }));
    let path = super::state().as_ref().map(|s| s.path.clone()).ok_or("It counts until the game ends; there is no settings.ini.")?;
    let chord = tequila_input::chord_text(buttons);
    let lines = [("pad_menu", if on { "on" } else { "off" }), ("pad_menu_chord", chord.as_str())];
    let _one = super::one_writes();
    super::keep_lines(&path, &lines, "controls").map_err(|e| format!("It counts until the game ends; it is not kept: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tequila_input::pad::{LEFT_SHOULDER, RIGHT_SHOULDER};

    #[test]
    fn the_files_line_counts_before_the_launchers_variable() {
        const BOTH: u32 = LEFT_SHOULDER | RIGHT_SHOULDER;
        assert_eq!(chosen(None, None, None), ((false, 0), None));
        assert_eq!(chosen(None, None, Some("LB+RB")), ((true, BOTH), None));
        assert_eq!(chosen(Some("off"), Some("LB+RB"), Some("LB+RB")), ((false, BOTH), Some(0)));
        assert_eq!(chosen(Some("on"), Some("LB+RB"), None), ((true, BOTH), Some(BOTH)));
        assert_eq!(chosen(Some("on"), Some(""), Some("LB+RB")), ((true, 0), Some(0)));
    }
}
