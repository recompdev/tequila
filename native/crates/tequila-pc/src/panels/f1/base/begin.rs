//! Rows of the menu's own file that a part of this program reads when it begins, from the variable that is its switch: the menu's file says it unless
//! somebody has said it outside. They count from the next start on.
use std::collections::BTreeMap;
use std::path::Path;

use crate::settings;

/// The rows, the variables, and what the variable gets for a value of the row where that is another text.
const ROWS: &[(&str, &str, &[(&str, &str)])] = &[
    ("fg_backend", "LARP_FG_BACKEND", &[]),
    ("hdr_max_nits", "LARP_HDR_MAX_NITS", &[]),
    ("perf_overlay", "LARP_PERF_OVERLAY", &[]),
    ("cutscene_bars", "LARP_CUTSCENE_BARS", &[]),
    ("aniso", "LARP_ANISO", &[]),
    ("tearing", "LARP_NO_TEARING", &[("0", "1"), ("1", "0")]),
    ("achievements", "LARP_ACHIEVEMENTS", &[]),
    ("dlc_owned", "LARP_DLC_OWNED", &[]),
    ("record_guard", "LARP_RECORD_GUARD", &[]),
    ("recording_threads", "LARP_SUBRENDER_WORKERS", &[("title", "5")]),
    ("stream_budget", "LARP_STREAM_BUDGET_MB", &[]),
    ("prompts", "LARP_PROMPTS", &[]),
    ("dualsense", "LARP_DUALSENSE", &[]),
    ("ds_triggers", "LARP_DS_TRIGGERS", &[]),
    ("ds_trigger_strength", "LARP_DS_TRIGGER_STRENGTH", &[]),
    ("ds_trigger_strength_left", "LARP_DS_TRIGGER_STRENGTH_LEFT", &[]),
    ("ds_trigger_strength_right", "LARP_DS_TRIGGER_STRENGTH_RIGHT", &[]),
    ("ds_lightbar", "LARP_DS_LIGHTBAR", &[]),
    ("ds_haptics", "LARP_DS_HAPTICS", &[]),
    ("haptics_gain", "LARP_HAPTICS_GAIN_DB", &[]),
    ("haptics_boost", "LARP_HAPTICS_BOOST", &[]),
    ("ds_trigger_boost", "LARP_DS_TRIGGER_BOOST", &[]),
    ("ds_touchpad", "LARP_DS_TOUCHPAD", &[]),
    ("ds_touch_speed", "LARP_DS_TOUCH_SPEED", &[]),
    ("pad_background", "LARP_PAD_BACKGROUND", &[]),
    ("map_key_speed", "LARP_KEY_STICK_MENU", &[]),
];

/// What the row "Controls" asks of the parts that read pads and keys.
const CONTROLS: &[(&str, &[(&str, &str)])] =
    &[("mnk", &[("LARP_MNK", "1"), ("LARP_NO_PADS", "1")]), ("pad", &[("LARP_MNK", "0")]), ("dualsense", &[("LARP_MNK", "0"), ("LARP_DUALSENSE", "1"), ("LARP_PROMPTS", "playstation")])];

pub(crate) fn has(row: &str) -> bool {
    row == "controls" || ROWS.iter().any(|r| r.0 == row)
}

/// What the row's variable gets.
fn said(row: usize, value: &str) -> String {
    let (.., texts) = ROWS[row];
    texts.iter().find(|(of, _)| *of == value).map_or(value, |(_, text)| text).to_owned()
}

/// Sets a variable that nobody has set outside.
fn give(variable: &'static str, value: &str, why: &str) {
    if std::env::var_os(variable).is_some_and(|v| !v.is_empty()) && !super::super::by_menu(variable) {
        return;
    }
    tracing::info!("menu: {why}: {variable}={value}");
    // SAFETY: Windows has a lock of its own for these.
    unsafe { std::env::set_var(variable, value) };
    super::super::set_by_menu(variable);
}

/// `fg_backend = ngx` in the menu's file becomes `auto`, there and in `kept`. Older builds wrote `ngx` for the row's default while the automatic
/// pick ran (as for an imported file, `share`); whoever chooses the CPU-paced way now has `tequila`. A variable set outside is not touched.
fn migrate_fg_backend(settings: &Path, kept: &mut std::collections::BTreeMap<String, String>) {
    let legacy = |v: &str| v.trim().eq_ignore_ascii_case("ngx");
    if !kept.get("fg_backend").is_some_and(|v| legacy(v)) {
        return;
    }
    kept.insert("fg_backend".to_owned(), "auto".to_owned());
    tracing::info!("menu: fg_backend=ngx was the default of older builds, not a choice: it is auto now (the CPU-paced way is fg_backend=tequila)");
    let path = super::super::menu_path(settings);
    let written = super::super::read_text(&path).and_then(|text| {
        // (Every other line stays as it is.)
        let new: String = text
            .split_inclusive('\n')
            .map(|line| match line.split_once('=') {
                Some((key, value)) if key.trim() == "fg_backend" && legacy(value) => format!("{key}={}", value.replacen(value.trim(), "auto", 1)),
                _ => line.to_owned(),
            })
            .collect();
        super::super::save(&path, &new)
    });
    if let Err(e) = written {
        tracing::warn!("menu: fg_backend=auto could not be written to {}: {e}", path.display());
    }
}

/// Before those parts begin: the rows as the menu's file has them.
pub(crate) fn rows(settings: &Path) {
    let mut kept = super::super::menu_values(settings);
    migrate_fg_backend(settings, &mut kept);
    for (i, &(row, variable, _)) in ROWS.iter().enumerate() {
        if let Some(value) = kept.get(row) {
            give(variable, &said(i, value), &format!("{row} is kept"));
        }
    }
    let controls = kept.get("controls").and_then(|value| CONTROLS.iter().find(|(of, _)| of == value));
    for (variable, value) in controls.map_or(&[][..], |(_, all)| all) {
        give(variable, value, "controls is kept");
    }
    // (Without pads they stay on, or nothing would be left to play with.)
    if controls.is_none_or(|(of, _)| *of != "mnk") && tequila_input::kept_in_controls_ini("enabled").is_some_and(|on| matches!(on.trim(), "0" | "off" | "false")) {
        give("LARP_MNK", "0", "mouse and keyboard are off");
    }
    super::at_once::begins(&kept);
    move_cutscene_gate(settings, kept);
}

/// "Frame gen paused in cutscenes" was only in this file before it was a setting: what the player had goes over to settings.ini, once. A choice that
/// stands there comes before it, and a variable from outside before both (the old line waits then).
fn move_cutscene_gate(settings: &Path, mut kept: BTreeMap<String, String>) {
    const KEY: &str = "cutscene_gate";
    let Some(old) = kept.remove(KEY) else { return };
    let Some(now) = settings::shown().into_iter().find(|o| o.def.key == KEY).filter(|o| o.fixed.is_none()) else { return };
    let moved = if now.pick.is_none() && old == "1" { settings::named(KEY, "on").and_then(|on| settings::choose(KEY, on)) } else { Ok(()) };
    let text: String = kept.iter().map(|(k, v)| format!("{k} = {v}\n")).collect();
    if let Err(e) = moved.and_then(|()| super::super::save(&super::super::menu_path(settings), &text).map_err(|e| e.to_string())) {
        tracing::warn!("menu: {KEY} stays in menu_style.ini: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_legacy_ngx_backend_becomes_auto() {
        let dir = std::env::temp_dir().join(format!("tequila-fg-backend-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let settings = dir.join("settings.ini");
        let menu = super::super::super::menu_path(&settings);
        for (stored, becomes) in [("ngx", "auto"), (" NGX", " auto"), ("tequila", "tequila"), ("streamline", "streamline"), ("auto", "auto")] {
            std::fs::write(&menu, format!("aniso=16\r\nfg_backend={stored}\r\nhdr_max_nits=ngx\r\n")).unwrap();
            // (A second start finds nothing left to do.)
            for _ in 0..2 {
                let mut kept = super::super::super::menu_values(&settings);
                migrate_fg_backend(&settings, &mut kept);
                assert_eq!(kept["fg_backend"], becomes.trim(), "{stored}");
                assert_eq!(std::fs::read_to_string(&menu).unwrap(), format!("aniso=16\r\nfg_backend={becomes}\r\nhdr_max_nits=ngx\r\n"), "{stored}");
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_old_row_for_cutscenes_moves_to_the_setting_once() {
        use crate::render::generate::rests_in_cutscenes;
        const VARIABLE: &str = "LARP_CUTSCENE_GATE";
        let _alone = settings::alone();
        // SAFETY: `alone` keeps the other tests of the settings away, and Windows has a lock of its own for these.
        let outside = |value: Option<&str>| unsafe { value.map_or_else(|| std::env::remove_var(VARIABLE), |value| std::env::set_var(VARIABLE, value)) };
        let before = std::env::var(VARIABLE).ok();
        outside(None);
        let folder = std::env::temp_dir().join(format!("tequila-cutscene-gate-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let [file, old] = ["settings.ini", "menu_style.ini"].map(|name| folder.join(name));
        let start = || {
            settings::load(file.clone());
            move_cutscene_gate(&file, super::super::super::menu_values(&file));
            rests_in_cutscenes()
        };
        let read = |path: &Path| std::fs::read_to_string(path).unwrap();
        let begin = |ini: &str, menu: &str| {
            std::fs::write(&file, ini).unwrap();
            std::fs::write(&old, menu).unwrap();
            start()
        };
        // Nothing chosen anywhere: off, and neither file is touched.
        assert!(!begin("hdr = off\n", "language = en\n"));
        assert_eq!((read(&file), read(&old)), ("hdr = off\n".into(), "language = en\n".into()));
        // The old choice counts and moves; the other rows stay.
        assert!(begin("hdr = off\n", "cutscene_gate = 1\nlanguage = en\n"));
        assert!(read(&file).contains("cutscene_gate = on") && read(&file).contains("hdr = off"), "{}", read(&file));
        assert_eq!(read(&old), "language = en\n");
        assert!(start());
        // Back to the default: it does not come back.
        settings::choose("cutscene_gate", None).unwrap();
        assert!(!rests_in_cutscenes() && !start());
        // F1's row is the same setting, at once.
        for (value, rests) in [("1", true), ("0", false)] {
            super::super::ours::set("cutscene_gate", value).unwrap().unwrap();
            assert_eq!((rests_in_cutscenes(), start()), (rests, rests), "{value}");
        }
        // What settings.ini says comes first.
        assert!(!begin("cutscene_gate = off\n", "cutscene_gate = 1\n"));
        assert_eq!((read(&file), read(&old)), ("cutscene_gate = off\n".into(), String::new()));
        // A variable comes before both, and they stay as they are.
        for (value, rests) in [("0", false), ("1", true)] {
            outside(Some(value));
            assert_eq!(begin("hdr = off\n", "cutscene_gate = 1\n"), rests, "{value}");
            assert_eq!((read(&file), read(&old)), ("hdr = off\n".into(), "cutscene_gate = 1\n".into()));
        }
        outside(before.as_deref());
        crate::render::generate::rest_in_cutscenes(false);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn rows_are_there_and_say_what_the_parts_read() {
        assert!(super::super::super::extra::start("controls").is_some());
        for (row, ..) in ROWS {
            assert!(super::super::super::extra::start(row).is_some(), "{row}");
        }
        let of = |row: &str, value| said(ROWS.iter().position(|r| r.0 == row).unwrap(), value);
        assert!(has("fg_backend"));
        assert_eq!(of("fg_backend", "streamline"), "streamline");
        assert_eq!((of("tearing", "0"), of("recording_threads", "title"), of("stream_budget", "3000")), ("1".into(), "5".into(), "3000".into()));
    }
}
