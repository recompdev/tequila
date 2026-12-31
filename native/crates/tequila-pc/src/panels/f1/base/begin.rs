//! Rows of the menu's own file that a part of this program reads when it begins, from the variable that is its switch: the menu's file says it unless
//! somebody has said it outside. They count from the next start on.
use std::path::Path;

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
    crate::render::generate::rest_in_cutscenes(kept.get("cutscene_gate").is_some_and(|v| v == "1"));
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
