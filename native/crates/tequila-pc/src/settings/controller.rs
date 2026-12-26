//! A pad's buttons bound anew and the macros, as `settings.ini` keeps them: its section `[controller]`, which Darner has too. What they do is
//! [`tequila_input::pad_bindings`]'s.

use tequila_input::pad_bindings::{self, Action, Combo};

const SECTION: &str = "controller";

/// A button, or one with another held, does `action` from now on, and the file keeps it. An error says why not, or that it only counts until the game
/// ends.
pub fn bind_pad(c: Combo, action: Action) -> Result<(), String> {
    if let Some(why) = pad_bindings::refusal(c).filter(|_| c.modifier.is_some()) {
        return Err(why.into());
    }
    pad_bindings::set(c, action);
    keep(&c.key(), &action.text())
}

/// Macro `m` (from 0) is `text` from now on, and the file keeps it. An error says what is wrong with it.
pub fn keep_macro(m: usize, text: &str) -> Result<(), String> {
    // (What follows one of these would be a comment.)
    if text.contains([';', '#', '\n', '\r']) {
        return Err("it has a character that no macro has".into());
    }
    pad_bindings::set_macro(m, text)?;
    keep(&format!("macro_{}", m + 1), text.trim())
}

pub fn keep_gyro(key: &str, value: &str) -> Result<(), String> {
    keep(key, value)
}

fn keep(key: &str, value: &str) -> Result<(), String> {
    let path = super::state().as_ref().map(|s| s.path.clone()).ok_or("there are no settings")?;
    let _one = super::one_writes();
    super::keep_line(&path, key, value, SECTION).map_err(|e| format!("it counts until the game ends; it is not kept: {e}"))
}

#[cfg(test)]
mod tests {
    use super::super::{file::File, keep_line};
    use super::*;

    #[test]
    fn a_binding_is_kept_in_its_section_and_nothing_else_changes() {
        let path = std::env::temp_dir().join(format!("tequila-controller-{}.ini", std::process::id()));
        let before = "; mine\r\n[controller]\r\nbind_a = pad:b ; swapped\r\nmacro_1 = a 50, wait 20, b\r\n\r\n[picture]\r\nunknown = 3\r\n";
        std::fs::write(&path, before).unwrap();
        for (key, value) in [("bind_a", "default"), ("bind_create_x", "screenshot")] {
            keep_line(&path, key, value, SECTION).unwrap();
        }
        let after = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let want = before.replace("bind_a = pad:b ; swapped", "bind_a = default").replace("20, b\r\n", "20, b\r\nbind_create_x = screenshot\r\n");
        assert_eq!(after, want);
        let file = File::parse(&after);
        let (_, warnings) = pad_bindings::parse_config(file.entries().filter(|e| pad_bindings::is_key(e.key)).map(|e| (e.key, e.value)));
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn what_is_taken_or_wrong_is_refused_before_anything_changes() {
        let menu = pad_bindings::button_index("menu").unwrap();
        assert!(bind_pad(Combo { modifier: Some(0), button: menu }, Action::Off).is_err());
        assert!(keep_macro(0, "nonsense").is_err() && keep_macro(0, "a ; b").is_err());
        assert_eq!(pad_bindings::macro_text(0), None);
    }
}
