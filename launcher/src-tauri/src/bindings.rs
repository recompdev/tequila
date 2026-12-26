use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use crate::settings;

pub const ACTION_KEYS: &[&str] = &[
    "MoveUp",
    "MoveDown",
    "MoveLeft",
    "MoveRight",
    "Sprint",
    "RT",
    "LT",
    "A",
    "B",
    "X",
    "Y",
    "LB",
    "RB",
    "LS",
    "RS",
    "Menu",
    "View",
    "DpadUp",
    "DpadDown",
    "DpadLeft",
    "DpadRight",
    "Headlights",
    "QuickThrow",
    "SwitchShoulder",
    "Dive",
    "VehicleAim",
    "Handbrake",
    "AircraftYawLeft",
    "AircraftYawRight",
    "Focus",
    "RightStickMouse",
    "LookUp",
    "LookDown",
    "LookLeft",
    "LookRight",
];

/// Newer native/vehicle/minigame action keys whose defaults are filled in when
/// loading an older `bindings.ini` that didn't mention them at all.
const BACKFILL_ACTIONS: &[&str] = &[
    "Headlights",
    "QuickThrow",
    "SwitchShoulder",
    "Dive",
    "VehicleAim",
    "Handbrake",
    "AircraftYawLeft",
    "AircraftYawRight",
    "Focus",
    "RightStickMouse",
];

/// Lines only the game's own menus write; the launcher has no control for them.
const GAMES_OWN: &[&str] = &[
    "Walk",
    "WalkScale",
    "Horn",
    "AutoPadLayout",
    "AircraftPitchForward",
    "AircraftPitchBack",
    "AircraftGear",
];

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BindingsPayload {
    pub path: PathBuf,
    pub exists: bool,
    pub bindings: Bindings,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Bindings {
    pub sensitivity: f32,
    pub native_aim: bool,
    pub aim_sensitivity: f32,
    pub invert_y: bool,
    pub menu_mouse: bool,
    pub prompts: String,
    pub keyboard_driving: bool,
    pub vehicle_auto_center: String,
    pub native_actions: bool,
    pub wheel_weapon_switch: bool,
    pub sprint_mode: String,
    pub keys: BTreeMap<String, Vec<String>>,
    /// Lines the game's own menus write (`Walk`, `Horn`, ...), plus unrecognized third-party `Key = Value` lines (e.g. TrueKeys).
    pub others: Vec<(String, String)>,
    /// Non-`Key = Value` lines (e.g. `[Section]` headers, `;` comments) preserved so third-party `bindings.ini` files load safely.
    #[serde(default)]
    pub extra_lines: Vec<String>,
}

impl Default for Bindings {
    fn default() -> Self {
        let mut keys = BTreeMap::new();
        for &(action, list) in &[
            ("MoveUp", &["W"][..]),
            ("MoveDown", &["S"][..]),
            ("MoveLeft", &["A"][..]),
            ("MoveRight", &["D"][..]),
            // Default is empty because A = Shift, Enter maps Shift directly to
            // Run/Sprint on GTA VI's Classic scheme without crouching.
            ("Sprint", &[][..]),
            ("RT", &["Mouse1"][..]),
            ("LT", &["Mouse2"][..]),
            ("A", &["Shift", "Enter"][..]),
            ("B", &["R", "Backspace"][..]),
            ("X", &["Space", "X"][..]),
            ("Y", &["F"][..]),
            ("LB", &["Tab"][..]),
            ("RB", &["Q", "Mouse5"][..]),
            ("LS", &["Ctrl"][..]),
            ("RS", &["C", "Mouse3"][..]),
            ("Menu", &["Esc"][..]),
            ("View", &["V"][..]),
            ("DpadUp", &["Up"][..]),
            ("DpadDown", &["Down"][..]),
            ("DpadLeft", &["Left"][..]),
            ("DpadRight", &["E", "Right"][..]),
            ("Headlights", &["H"][..]),
            ("QuickThrow", &["G"][..]),
            ("SwitchShoulder", &["X"][..]),
            ("Dive", &["Ctrl"][..]),
            ("VehicleAim", &["Mouse2"][..]),
            ("Handbrake", &["Space"][..]),
            ("AircraftYawLeft", &["Q"][..]),
            ("AircraftYawRight", &["E"][..]),
            ("Focus", &["CapsLock", "Mouse4"][..]),
            ("RightStickMouse", &["Alt"][..]),
            ("LookUp", &["I"][..]),
            ("LookDown", &["K"][..]),
            ("LookLeft", &["J"][..]),
            ("LookRight", &["L"][..]),
        ] {
            keys.insert(
                action.to_owned(),
                list.iter().map(|s| (*s).to_owned()).collect(),
            );
        }
        Self {
            sensitivity: 0.135,
            native_aim: true,
            aim_sensitivity: 0.0015,
            invert_y: false,
            menu_mouse: true,
            prompts: "auto".to_owned(),
            keyboard_driving: true,
            vehicle_auto_center: "auto".to_owned(),
            native_actions: true,
            wheel_weapon_switch: true,
            sprint_mode: "tap".to_owned(),
            keys,
            others: Vec::new(),
            extra_lines: Vec::new(),
        }
    }
}

pub fn resolve_path(bindings: &Path, game_dir: &Path, base: &Path) -> PathBuf {
    if !bindings.as_os_str().is_empty() {
        return bindings.to_owned();
    }
    if !game_dir.as_os_str().is_empty() {
        return game_dir.join("bindings.ini");
    }
    base.join("bindings.ini")
}

fn parse_flag(input: &str) -> Option<bool> {
    match input.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "false" | "no" => Some(false),
        _ => None,
    }
}

fn is_unbound(input: &str) -> bool {
    matches!(
        input.trim().to_ascii_lowercase().as_str(),
        "" | "none" | "unbound" | "off"
    )
}

fn normalize_sprint_mode(input: &str) -> Option<&'static str> {
    match input.trim().to_ascii_lowercase().as_str() {
        "click" => Some("click"),
        "hold" | "holdls" => Some("hold"),
        "tap" | "tapa" => Some("tap"),
        "holda" => Some("holda"),
        _ => None,
    }
}

fn normalize_prompts(input: &str) -> Option<&'static str> {
    match input.trim().to_ascii_lowercase().as_str() {
        "auto" => Some("auto"),
        "keys" | "keycaps" | "keyboard" | "kb" => Some("keys"),
        "xbox" => Some("xbox"),
        "playstation" | "ps" | "dualsense" => Some("playstation"),
        _ => None,
    }
}

fn normalize_auto_center(input: &str) -> Option<&'static str> {
    match input.trim().to_ascii_lowercase().as_str() {
        "auto" | "delay" | "pc" => Some("auto"),
        "0" | "off" | "false" | "no" | "never" => Some("off"),
        "1" | "on" | "true" | "yes" | "stock" => Some("on"),
        _ => None,
    }
}

pub fn normalize_key(token: &str) -> Result<String> {
    let trimmed = token.trim();
    ensure!(!trimmed.is_empty(), "Key binding cannot be empty");
    let upper = trimmed.to_ascii_uppercase();
    if upper.len() == 1 && upper.as_bytes()[0].is_ascii_alphanumeric() {
        return Ok(upper);
    }
    if let Some(hex) = upper.strip_prefix("0X") {
        let code = u8::from_str_radix(hex, 16)
            .with_context(|| format!("Invalid hex virtual key code: {trimmed}"))?;
        ensure!(
            code > 0 && code < 255,
            "Virtual key code must be between 0x01 and 0xFE: {trimmed}"
        );
        return Ok(format!("0x{code:02X}"));
    }
    if let Some(rest) = upper.strip_prefix('F')
        && let Ok(n) = rest.parse::<u8>()
        && (1..=12).contains(&n)
    {
        return Ok(format!("F{n}"));
    }
    if let Some(rest) = upper.strip_prefix("NUMPAD").or_else(|| upper.strip_prefix("NUM"))
        && rest.len() == 1
        && rest.as_bytes()[0].is_ascii_digit()
    {
        return Ok(format!("Num{rest}"));
    }
    let named = match upper.as_str() {
        "MOUSE1" | "LMB" => "Mouse1",
        "MOUSE2" | "RMB" => "Mouse2",
        "MOUSE3" | "MMB" => "Mouse3",
        "MOUSE4" | "MB4" | "XBUTTON1" => "Mouse4",
        "MOUSE5" | "MB5" | "XBUTTON2" => "Mouse5",
        "WHEELUP" => "WheelUp",
        "WHEELDOWN" => "WheelDown",
        "BACKSPACE" | "BKSP" => "Backspace",
        "TAB" => "Tab",
        "ENTER" | "RETURN" => "Enter",
        "SHIFT" => "Shift",
        "LSHIFT" => "LShift",
        "RSHIFT" => "RShift",
        "CTRL" | "CONTROL" => "Ctrl",
        "LCTRL" => "LCtrl",
        "RCTRL" => "RCtrl",
        "ALT" => "Alt",
        "LALT" => "LAlt",
        "RALT" => "RAlt",
        "CAPSLOCK" | "CAPS" => "CapsLock",
        "ESC" | "ESCAPE" => "Esc",
        "SPACE" => "Space",
        "PAGEUP" | "PGUP" => "PageUp",
        "PAGEDOWN" | "PGDN" => "PageDown",
        "END" => "End",
        "HOME" => "Home",
        "INSERT" | "INS" => "Insert",
        "DELETE" | "DEL" => "Delete",
        "LEFT" => "Left",
        "UP" => "Up",
        "RIGHT" => "Right",
        "DOWN" => "Down",
        _ => bail!("Unsupported key binding: {trimmed}"),
    };
    Ok(named.to_owned())
}

fn canonical_action(name: &str) -> Option<&'static str> {
    ACTION_KEYS
        .iter()
        .copied()
        .find(|candidate| candidate.eq_ignore_ascii_case(name))
}

pub fn parse(text: &str) -> Result<Bindings> {
    let defaults = Bindings::default();
    let mut b = Bindings {
        sensitivity: 0.135,
        native_aim: true,
        aim_sensitivity: 0.0015,
        invert_y: false,
        menu_mouse: true,
        prompts: defaults.prompts.clone(),
        keyboard_driving: defaults.keyboard_driving,
        vehicle_auto_center: defaults.vehicle_auto_center.clone(),
        native_actions: defaults.native_actions,
        wheel_weapon_switch: defaults.wheel_weapon_switch,
        sprint_mode: "click".to_owned(),
        keys: ACTION_KEYS
            .iter()
            .map(|&k| (k.to_owned(), Vec::new()))
            .collect(),
        others: Vec::new(),
        extra_lines: Vec::new(),
    };
    let mut seen_actions = std::collections::HashSet::<&'static str>::new();
    for raw_line in text.lines() {
        let trimmed_raw = raw_line.trim();
        if trimmed_raw.is_empty() || trimmed_raw.starts_with('#') {
            continue;
        }
        if trimmed_raw.starts_with(';') || (trimmed_raw.starts_with('[') && trimmed_raw.ends_with(']')) {
            b.extra_lines.push(trimmed_raw.to_owned());
            continue;
        }
        let line = trimmed_raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let Some((lhs, rhs)) = line.split_once('=') else {
            b.extra_lines.push(trimmed_raw.to_owned());
            continue;
        };
        let key = lhs.trim();
        let val = rhs.split(';').next().unwrap_or("").trim();
        if key.eq_ignore_ascii_case("Enabled") {
            let _ = parse_flag(val);
            continue;
        }
        if key.eq_ignore_ascii_case("Sensitivity") {
            if let Some(parsed) = val
                .parse::<f32>()
                .ok()
                .filter(|v: &f32| v.is_finite() && *v > 0.0)
            {
                b.sensitivity = parsed;
            }
            continue;
        }
        if key.eq_ignore_ascii_case("AimSensitivity") {
            if let Some(parsed) = val
                .parse::<f32>()
                .ok()
                .filter(|v: &f32| v.is_finite() && *v > 0.0)
            {
                b.aim_sensitivity = parsed;
            }
            continue;
        }
        if key.eq_ignore_ascii_case("NativeAim") {
            if let Some(v) = parse_flag(val) {
                b.native_aim = v;
            }
            continue;
        }
        if key.eq_ignore_ascii_case("InvertY") {
            if let Some(v) = parse_flag(val) {
                b.invert_y = v;
            }
            continue;
        }
        if key.eq_ignore_ascii_case("MenuMouse") {
            if let Some(v) = parse_flag(val) {
                b.menu_mouse = v;
            }
            continue;
        }
        if key.eq_ignore_ascii_case("Prompts") {
            if let Some(v) = normalize_prompts(val) {
                b.prompts = v.to_owned();
            }
            continue;
        }
        if key.eq_ignore_ascii_case("KeyboardDriving") {
            if let Some(v) = parse_flag(val) {
                b.keyboard_driving = v;
            }
            continue;
        }
        if key.eq_ignore_ascii_case("VehicleAutoCenter") {
            if let Some(v) = normalize_auto_center(val) {
                b.vehicle_auto_center = v.to_owned();
            }
            continue;
        }
        if key.eq_ignore_ascii_case("NativeActions") {
            if let Some(v) = parse_flag(val) {
                b.native_actions = v;
            }
            continue;
        }
        if key.eq_ignore_ascii_case("WheelWeaponSwitch") {
            if let Some(v) = parse_flag(val) {
                b.wheel_weapon_switch = v;
            }
            continue;
        }
        if key.eq_ignore_ascii_case("SprintMode") {
            if let Some(v) = normalize_sprint_mode(val) {
                b.sprint_mode = v.to_owned();
            }
            continue;
        }
        if let Some(name) = GAMES_OWN.iter().find(|name| name.eq_ignore_ascii_case(key)) {
            b.others.push(((*name).to_owned(), val.to_owned()));
            continue;
        }
        let Some(action) = canonical_action(key) else {
            if !key.is_empty() {
                b.others.push((key.to_owned(), val.to_owned()));
            }
            continue;
        };
        seen_actions.insert(action);
        let entry = b.keys.entry(action.to_owned()).or_default();
        if is_unbound(val) {
            entry.clear();
            continue;
        }
        for part in val.split(',') {
            if is_unbound(part) {
                continue;
            }
            let Ok(norm) = normalize_key(part) else {
                continue;
            };
            if !entry.iter().any(|k| k.eq_ignore_ascii_case(&norm)) {
                entry.push(norm);
            }
        }
    }
    // Backfill newly added native/vehicle/minigame action defaults when reading
    // an older bindings.ini that never specified them.
    for &action in BACKFILL_ACTIONS {
        if !seen_actions.contains(action)
            && let Some(def_keys) = defaults.keys.get(action)
        {
            b.keys.insert(action.to_owned(), def_keys.clone());
        }
    }
    Ok(b)
}

pub fn validate_and_normalize(mut b: Bindings) -> Result<Bindings> {
    ensure!(
        b.sensitivity.is_finite() && b.sensitivity > 0.0 && b.sensitivity <= 5.0,
        "Stick sensitivity must be between 0.005 and 5.0"
    );
    ensure!(
        b.aim_sensitivity.is_finite() && (0.00005..=0.05).contains(&b.aim_sensitivity),
        "1:1 Aim sensitivity must be between 0.00005 and 0.05"
    );
    b.sprint_mode = normalize_sprint_mode(&b.sprint_mode)
        .context("Sprint mode must be click, hold, tap, or holda")?
        .to_owned();
    b.prompts = normalize_prompts(&b.prompts)
        .context("Prompts must be auto, keys, xbox, or playstation")?
        .to_owned();
    b.vehicle_auto_center = normalize_auto_center(&b.vehicle_auto_center)
        .context("Vehicle auto-center must be auto, off, or on")?
        .to_owned();

    let mut normalized_keys: BTreeMap<String, Vec<String>> = ACTION_KEYS
        .iter()
        .map(|&k| (k.to_owned(), Vec::new()))
        .collect();
    for (action, list) in b.keys {
        let Some(canon) = canonical_action(&action) else {
            bail!("Unknown keybind action '{action}'");
        };
        let mut out = Vec::new();
        for token in list {
            if is_unbound(&token) {
                continue;
            }
            let norm = normalize_key(&token)?;
            if !out
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(&norm))
            {
                out.push(norm);
            }
        }
        normalized_keys.insert(canon.to_owned(), out);
    }
    b.keys = normalized_keys;
    b.others.retain(|(name, value)| {
        !name.trim().is_empty()
            && !name.contains(['\n', '\r', '#', '='])
            && !value.contains(['\n', '\r', '#'])
    });
    b.extra_lines.retain(|line| !line.contains(['\n', '\r']));
    Ok(b)
}

pub fn format_ini(b: &Bindings) -> String {
    let mut out = String::new();
    out.push_str("# Edit while the game is closed, or live via F10 -> Controls.\n");
    out.push_str("# Multiple keys for one button are separated by commas. Mouse1 = left, Mouse2 = right.\n");
    out.push_str("# A-Z, 0-9, named keys (CapsLock, Shift, Ctrl, Alt, Mouse1..5, WheelUp/WheelDown, F1..F12,\n");
    out.push_str("# Num0..Num9, Arrows), or Windows virtual key codes such as 0xA2.\n");
    out.push_str("# Live hotkeys: F5 = on-foot mode, F6 = cursor lock, F7 = first-person, F8 = auto-center, [/] = AimSensitivity\n");
    out.push_str(&format!("Sensitivity = {}\n", b.sensitivity));
    out.push_str(&format!("NativeAim = {}\n", u8::from(b.native_aim)));
    out.push_str(&format!("AimSensitivity = {}\n", b.aim_sensitivity));
    out.push_str(&format!("InvertY = {}\n", u8::from(b.invert_y)));
    out.push_str(&format!("MenuMouse = {}\n", u8::from(b.menu_mouse)));
    out.push_str(&format!("Prompts = {}\n", b.prompts));
    out.push_str(&format!("KeyboardDriving = {}\n", u8::from(b.keyboard_driving)));
    out.push_str(&format!("VehicleAutoCenter = {}\n", b.vehicle_auto_center));
    out.push_str(&format!("NativeActions = {}\n", u8::from(b.native_actions)));
    out.push_str(&format!("WheelWeaponSwitch = {}\n", u8::from(b.wheel_weapon_switch)));

    for (name, value) in &b.others {
        out.push_str(&format!("{name} = {value}\n"));
    }
    for line in &b.extra_lines {
        out.push_str(&format!("{line}\n"));
    }

    let write_action = |out: &mut String, action: &str, write_none: bool| {
        if let Some(list) = b.keys.get(action)
            && !list.is_empty()
        {
            out.push_str(&format!("{action} = {}\n", list.join(", ")));
        } else if write_none {
            out.push_str(&format!("{action} = none\n"));
        }
    };

    for action in [
        "Headlights",
        "QuickThrow",
        "SwitchShoulder",
        "Dive",
        "VehicleAim",
        "Handbrake",
        "AircraftYawLeft",
        "AircraftYawRight",
        "Focus",
        "RightStickMouse",
    ] {
        write_action(&mut out, action, true);
    }

    for action in ["MoveUp", "MoveDown", "MoveLeft", "MoveRight"] {
        write_action(&mut out, action, false);
    }
    write_action(&mut out, "Sprint", true);
    out.push_str(&format!("SprintMode = {}\n", b.sprint_mode));
    for action in [
        "RT",
        "LT",
        "A",
        "B",
        "X",
        "Y",
        "LB",
        "RB",
        "LS",
        "RS",
        "Menu",
        "View",
        "DpadUp",
        "DpadDown",
        "DpadLeft",
        "DpadRight",
        "LookUp",
        "LookDown",
        "LookLeft",
        "LookRight",
    ] {
        write_action(&mut out, action, false);
    }
    out
}

pub fn load(path: &Path) -> Result<BindingsPayload> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(BindingsPayload {
            path: path.to_owned(),
            exists: true,
            bindings: parse(&text)?,
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(BindingsPayload {
            path: path.to_owned(),
            exists: false,
            bindings: Bindings::default(),
        }),
        Err(error) => Err(error).with_context(|| format!("Reading {}", path.display())),
    }
}

pub fn save(path: &Path, bindings: Bindings) -> Result<BindingsPayload> {
    let clean = validate_and_normalize(bindings)?;
    let ini = format_ini(&clean);
    settings::atomic_write(path, ini.as_bytes())?;
    Ok(BindingsPayload {
        path: path.to_owned(),
        exists: true,
        bindings: clean,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_bindings_roundtrip_and_preserve_rockstar_pc_defaults() {
        let def = Bindings::default();
        let text = format_ini(&def);
        assert!(text.contains("Prompts = auto"));
        assert!(text.contains("KeyboardDriving = 1"));
        assert!(text.contains("VehicleAutoCenter = auto"));
        assert!(text.contains("NativeActions = 1"));
        assert!(text.contains("WheelWeaponSwitch = 1"));
        assert!(text.contains("Sprint = none"));
        assert!(text.contains("A = Shift, Enter"));
        let parsed = parse(&text).expect("default ini should parse cleanly");
        assert_eq!(parsed, def);
    }

    #[test]
    fn lines_of_the_games_own_menus_are_kept() {
        let text = "MoveUp = W\nwalk = LAlt, G\nWalkScale = 0.3\nHorn = N\nAutoPadLayout = 0\n";
        let parsed = parse(text).unwrap();
        let saved = format_ini(&validate_and_normalize(parsed.clone()).unwrap());
        for line in ["Walk = LAlt, G\n", "WalkScale = 0.3\n", "Horn = N\n", "AutoPadLayout = 0\n"] {
            assert!(saved.contains(line), "{line}");
        }
        assert_eq!(parse(&saved).unwrap().others, parsed.others);
        assert!(!parsed.keys.contains_key("Walk"));
        // Unknown keys (e.g. TrueKeys / third-party entries) are preserved instead of failing.
        let unknown = parse("Wlak = G\n").unwrap();
        assert_eq!(unknown.others, vec![("Wlak".into(), "G".into())]);
        // Lines containing newlines or `#` are sanitized by validate_and_normalize.
        let mut odd = parsed;
        odd.others = vec![
            ("Walk".into(), "G\nA = F1".into()),
            ("Bad#Key".into(), "1".into()),
            ("Bad=Key".into(), "1".into()),
        ];
        assert!(validate_and_normalize(odd).unwrap().others.is_empty());
    }

    #[test]
    fn truekeys_and_third_party_bindings_parse_without_error() {
        let mut lines = vec![
            "# comment",
            "Sensitivity = 0.14",
            "MoveUp = W",
            "A = Space, Enter",
            "; semicolon comment",
            "[TrueKeys]",
        ];
        while lines.len() < 31 {
            lines.push("");
        }
        lines.push("Focus CapsLock Mouse4");
        lines.push("INPUT_SELECT_NEXT_WEAPON = WheelDown @ INPUT_JUMP");
        lines.push("INPUT_VEH_ACCELERATE = none, W");
        lines.push("BadTokenLine = W, WheelDown @ INPUT_JUMP");
        lines.push("MoveDown = S, UnknownToken");
        let text = lines.join("\n");
        let parsed = parse(&text).expect("TrueKeys-style bindings.ini must parse");
        assert_eq!(parsed.keys["MoveUp"], vec!["W"]);
        assert_eq!(parsed.keys["MoveDown"], vec!["S"]);
        assert!(parsed.extra_lines.contains(&"; semicolon comment".to_owned()));
        assert!(parsed.extra_lines.contains(&"[TrueKeys]".to_owned()));
        assert!(parsed.extra_lines.contains(&"Focus CapsLock Mouse4".to_owned()));
        assert!(
            parsed
                .others
                .iter()
                .any(|(k, v)| k == "INPUT_SELECT_NEXT_WEAPON" && v == "WheelDown @ INPUT_JUMP")
        );
        let saved = format_ini(&validate_and_normalize(parsed).unwrap());
        assert!(saved.contains("[TrueKeys]\n"));
        assert!(saved.contains("Focus CapsLock Mouse4\n"));
        assert!(saved.contains("INPUT_SELECT_NEXT_WEAPON = WheelDown @ INPUT_JUMP\n"));
    }

    #[test]
    fn legacy_bindings_backfill_native_actions_without_clobbering_custom_keys() {
        let legacy = "Sensitivity = 0.12\nMoveUp = W\nA = Enter\nSprint = Shift\nSprintMode = click\n";
        let parsed = parse(legacy).expect("legacy ini should parse");
        assert_eq!(parsed.keys["A"], vec!["Enter"]);
        assert_eq!(parsed.keys["Sprint"], vec!["Shift"]);
        assert_eq!(parsed.sprint_mode, "click");
        assert!(parsed.native_actions);
        assert!(parsed.keyboard_driving);
        assert_eq!(parsed.keys["Headlights"], vec!["H"]);
        assert_eq!(parsed.keys["Focus"], vec!["CapsLock", "Mouse4"]);
    }

    #[test]
    fn normalizes_named_alpha_and_hex_keys() {
        assert_eq!(normalize_key("w").unwrap(), "W");
        assert_eq!(normalize_key("mouse1").unwrap(), "Mouse1");
        assert_eq!(normalize_key("wheelup").unwrap(), "WheelUp");
        assert_eq!(normalize_key("capslock").unwrap(), "CapsLock");
        assert_eq!(normalize_key("f8").unwrap(), "F8");
        assert_eq!(normalize_key("numpad4").unwrap(), "Num4");
        assert_eq!(normalize_key("0xa2").unwrap(), "0xA2");
        assert!(normalize_key("0x00").is_err());
        assert!(normalize_key("0xFF").is_err());
        assert!(normalize_key("NotAKey").is_err());
    }
}
