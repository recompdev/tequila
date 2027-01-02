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
    "ToggleNeuralRendering",
    "ToggleOnFoot",
    "ToggleCursorLock",
    "ToggleFirstPerson",
    "CycleAutoCenter",
    SCREENSHOT,
];

/// Has no line until the player sets one: without it the game uses `screenshot` of `controls.ini`, or F12.
const SCREENSHOT: &str = "Screenshot";

/// The actions every file has, with or without keys.
fn no_keys() -> BTreeMap<String, Vec<String>> {
    ACTION_KEYS
        .iter()
        .filter(|&&k| k != SCREENSHOT)
        .map(|&k| (k.to_owned(), Vec::new()))
        .collect()
}

/// Tequila's own keys and newer native/vehicle/minigame action keys whose defaults are filled in when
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
    "ToggleNeuralRendering",
    "ToggleOnFoot",
    "ToggleCursorLock",
    "ToggleFirstPerson",
    "CycleAutoCenter",
    SCREENSHOT,
];

/// Settings from the game's menus or an imported profile with no launcher control.
const GAMES_OWN: &[&str] = &[
    "Walk",
    "WalkScale",
    "Horn",
    "AutoPadLayout",
    "AircraftThrottle",
    "AircraftBrake",
    "AircraftPitchForward",
    "AircraftPitchBack",
    "AircraftGear",
    // Newer VK profiles copied by Import from VK (recompdev/tequila PR #70).
    "GasRiseMs",
    "GasFallMs",
    "AircraftTenkeyless",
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
    pub extra_lines: Vec<String>,
    /// Parts of a known action that only a mod can interpret.
    pub extra_keys: BTreeMap<String, Vec<String>>,
    #[serde(skip_deserializing)]
    pub warnings: Vec<String>,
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
            // Run/Sprint on the game's Classic scheme without crouching.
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
            ("ToggleNeuralRendering", &["F3"][..]),
            ("ToggleOnFoot", &["F5"][..]),
            ("ToggleCursorLock", &["F6"][..]),
            ("ToggleFirstPerson", &["F7"][..]),
            ("CycleAutoCenter", &["F8"][..]),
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
            extra_keys: BTreeMap::new(),
            warnings: Vec::new(),
        }
    }
}

pub fn resolve_path(bindings: &Path, game_dir: &Path, base: &Path) -> PathBuf {
    if !bindings.as_os_str().is_empty() {
        return bindings.to_owned();
    }
    if let Some(data) = crate::recomp::data() {
        return data.join("data").join("bindings.ini");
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

// Third-party bindings support adapted from Ememas07/tequila (GPL-3.0-or-later).
// Keep strict validation for launcher edits. The compatibility switch only affects file reads.
fn parse_file(text: &str, compat: bool) -> Result<Bindings> {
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
        keys: no_keys(),
        others: Vec::new(),
        extra_lines: Vec::new(),
        extra_keys: BTreeMap::new(),
        warnings: Vec::new(),
    };
    let mut seen_actions = std::collections::HashSet::<&'static str>::new();
    let mut in_section = false;
    for (index, raw_line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line_no = index + 1;
        let raw = raw_line.trim();
        if raw.is_empty() || raw.starts_with('#') {
            continue;
        }
        if raw.starts_with('[') || raw.starts_with(';') || !raw.contains('=') {
            ensure!(compat, "bindings.ini line {line_no}: expected Key = Value");
            in_section |= raw.starts_with('[');
            b.extra_lines.push(raw.to_owned());
            continue;
        }
        // Tequila writes no sections, so each one belongs to another tool: its
        // keys stay there untouched, even if they are named like ours.
        if in_section {
            b.extra_lines.push(raw.to_owned());
            continue;
        }
        let (lhs, rhs) = raw.split_once('=').unwrap();
        let key = lhs.trim();
        let val = rhs.split(['#', ';']).next().unwrap_or("").trim();
        let action = canonical_action(key);
        let valid = match key.to_ascii_lowercase().as_str() {
            "enabled" => continue,
            "sensitivity" => val.parse::<f32>().ok().filter(|v| v.is_finite() && *v > 0.0 && *v <= 5.0).map(|v| b.sensitivity = v),
            "aimsensitivity" => val.parse::<f32>().ok().filter(|v| (0.00005..=0.05).contains(v)).map(|v| b.aim_sensitivity = v),
            "nativeaim" => parse_flag(val).map(|v| b.native_aim = v),
            "inverty" => parse_flag(val).map(|v| b.invert_y = v),
            "menumouse" => parse_flag(val).map(|v| b.menu_mouse = v),
            "prompts" => normalize_prompts(val).map(|v| b.prompts = v.into()),
            "keyboarddriving" => parse_flag(val).map(|v| b.keyboard_driving = v),
            "vehicleautocenter" => normalize_auto_center(val).map(|v| b.vehicle_auto_center = v.into()),
            "nativeactions" => parse_flag(val).map(|v| b.native_actions = v),
            "wheelweaponswitch" => parse_flag(val).map(|v| b.wheel_weapon_switch = v),
            "sprintmode" => normalize_sprint_mode(val).map(|v| b.sprint_mode = v.into()),
            _ => {
                if let Some(name) = GAMES_OWN.iter().find(|name| name.eq_ignore_ascii_case(key)) {
                    b.others.push(((*name).to_owned(), val.to_owned()));
                    continue;
                }
                if action.is_none() {
                    ensure!(compat, "bindings.ini line {line_no}: unknown binding '{key}'");
                    // Lines kept verbatim follow all launcher controls.
                    if raw.contains([';', '#']) || key.is_empty() {
                        b.extra_lines.push(raw.to_owned());
                    } else {
                        b.others.push((key.to_owned(), val.to_owned()));
                    }
                    continue;
                }
                Some(())
            }
        };
        if valid.is_none() {
            ensure!(compat, "bindings.ini line {line_no}: invalid {key}");
            b.warnings.push(format!("Line {line_no} has an invalid {key} value. Saving will use the displayed value."));
        }
        let Some(action) = action else { continue };
        seen_actions.insert(action);
        let entry = b.keys.entry(action.to_owned()).or_default();
        if is_unbound(val) {
            entry.clear();
            b.extra_keys.remove(action);
            continue;
        }
        for part in val.split(',') {
            if is_unbound(part) {
                continue;
            }
            let Ok(norm) = normalize_key(part) else {
                ensure!(compat, "bindings.ini line {line_no}: invalid key");
                b.extra_keys.entry(action.into()).or_default().push(part.trim().to_owned());
                b.warnings.push(format!("Line {line_no} contains a custom {action} binding. It will be preserved."));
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

    let mut normalized_keys = no_keys();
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
    b.extra_lines.retain(|line| !line.contains(['\n', '\r', '\0']));
    b.extra_keys.retain(|action, tokens| {
        tokens.retain(|token| !token.contains(['\n', '\r', '\0', ',']));
        ACTION_KEYS.contains(&action.as_str()) && !tokens.is_empty()
    });
    Ok(b)
}

pub fn format_ini(b: &Bindings) -> String {
    let mut out = String::new();
    out.push_str("# Edit while the game is closed, or live via F10 -> Controls.\n");
    out.push_str("# Multiple keys for one button are separated by commas. Mouse1 = left, Mouse2 = right.\n");
    out.push_str("# A-Z, 0-9, named keys (CapsLock, Shift, Ctrl, Alt, Mouse1..5, WheelUp/WheelDown, F1..F12,\n");
    out.push_str("# Num0..Num9, Arrows), or Windows virtual key codes such as 0xA2.\n");
    out.push_str("# Live hotkeys: [/] = AimSensitivity, and the lines Toggle... and CycleAutoCenter (none turns one off)\n");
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
    let write_action = |out: &mut String, action: &str, write_none: bool| {
        let list = b.keys.get(action).into_iter().chain(b.extra_keys.get(action)).flatten().map(String::as_str).collect::<Vec<_>>();
        if !list.is_empty() {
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
    // (Without its line a hotkey has its usual key.)
    for action in [
        "ToggleNeuralRendering",
        "ToggleOnFoot",
        "ToggleCursorLock",
        "ToggleFirstPerson",
        "CycleAutoCenter",
    ] {
        write_action(&mut out, action, true);
    }
    if b.keys.contains_key(SCREENSHOT) {
        write_action(&mut out, SCREENSHOT, true);
    }
    for line in &b.extra_lines {
        out.push_str(line);
        out.push('\n');
    }
    out
}

pub fn load(path: &Path, compat: bool) -> Result<BindingsPayload> {
    match fs::read(path) {
        Ok(bytes) => Ok(BindingsPayload {
            path: path.to_owned(),
            exists: true,
            bindings: parse_file(&settings::text_of(bytes).with_context(|| format!("Reading {}", path.display()))?, compat)?,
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

/// What the launchers of 0.7.0 and 0.7.1 know. Anything else, a `[section]` or a value they cannot read made them
/// refuse the whole file.
const KNOWN_TO_0_7_1: &[&str] = &[
    "Enabled", "Sensitivity", "AimSensitivity", "NativeAim", "InvertY", "MenuMouse", "Prompts", "KeyboardDriving",
    "VehicleAutoCenter", "NativeActions", "WheelWeaponSwitch", "SprintMode", "Walk", "WalkScale", "Horn", "AutoPadLayout",
    "AircraftPitchForward", "AircraftPitchBack", "AircraftGear", "MoveUp", "MoveDown", "MoveLeft", "MoveRight", "Sprint",
    "RT", "LT", "A", "B", "X", "Y", "LB", "RB", "LS", "RS", "Menu", "View", "DpadUp", "DpadDown", "DpadLeft", "DpadRight",
    "Headlights", "QuickThrow", "SwitchShoulder", "Dive", "VehicleAim", "Handbrake", "AircraftYawLeft",
    "AircraftYawRight", "Focus", "RightStickMouse", "LookUp", "LookDown", "LookLeft", "LookRight",
];

fn is_header(line: &str) -> bool {
    line.trim_start().starts_with('[')
}

fn key_of(line: &str) -> Option<&str> {
    let line = line.trim();
    if line.starts_with(['#', ';', '[']) {
        return None;
    }
    line.split_once('=').map(|(key, _)| key.trim())
}

fn has_key(lines: &[String], key: &str) -> bool {
    lines.iter().take_while(|line| !is_header(line)).filter_map(|line| key_of(line)).any(|k| k.eq_ignore_ascii_case(key))
}

/// A line from before the first section as 0.7.1 can read it, or None if it has to go.
fn line_for_0_7_1(line: &str) -> Option<String> {
    let raw = line.trim();
    if raw.is_empty() || raw.starts_with('#') {
        return Some(line.to_owned());
    }
    let key = KNOWN_TO_0_7_1.iter().find(|known| key_of(line).is_some_and(|key| key.eq_ignore_ascii_case(known)))?;
    let (lhs, rhs) = line.split_once('=')?;
    let value = rhs.split(['#', ';']).next().unwrap_or("").trim();
    let readable = match *key {
        "Enabled" => true,
        "Sensitivity" | "AimSensitivity" => value.parse::<f32>().is_ok_and(|v| v.is_finite() && v > 0.0),
        "NativeAim" | "InvertY" | "MenuMouse" | "KeyboardDriving" | "NativeActions" | "WheelWeaponSwitch" => {
            parse_flag(value).is_some()
        }
        "Prompts" => normalize_prompts(value).is_some(),
        "VehicleAutoCenter" => normalize_auto_center(value).is_some(),
        "SprintMode" => normalize_sprint_mode(value).is_some(),
        key if GAMES_OWN.contains(&key) => true,
        _ => {
            let read = |part: &&str| is_unbound(part) || normalize_key(part).is_ok();
            let keys: Vec<&str> = value.split(',').map(str::trim).filter(read).collect();
            if keys.is_empty() {
                return None;
            }
            if keys.len() < value.split(',').count() {
                return Some(format!("{lhs}= {}\n", keys.join(", ")));
            }
            true
        }
    };
    let as_it_is = !rhs.split('#').next().unwrap_or("").contains(';');
    readable.then(|| if as_it_is { line.to_owned() } else { format!("{lhs}= {value}\n") })
}

/// Each line of a `bindings.ini`, and what 0.7.1 gets of it.
fn lines_for_0_7_1(text: &str) -> Vec<(&str, Option<String>)> {
    let mut in_section = false;
    let lines = text.trim_start_matches('\u{feff}').split_inclusive('\n');
    lines
        .map(|line| {
            in_section |= is_header(line);
            (line, if in_section { None } else { line_for_0_7_1(line) })
        })
        .collect()
}

/// `text` without what the launchers of 0.7.0 and 0.7.1 refuse. (The game only passes over such lines.)
pub fn for_0_7_1(text: &str) -> String {
    lines_for_0_7_1(text).into_iter().filter_map(|(_, theirs)| theirs).collect()
}

/// `now` with what [`for_0_7_1`] took out of `own`. What was changed since stays as it is.
pub fn back_from_0_7_1(now: &str, own: &str) -> String {
    if now == for_0_7_1(own) {
        return own.to_owned();
    }
    let mut lines: Vec<String> = now.split_inclusive('\n').map(str::to_owned).collect();
    let before = lines.clone();
    let (mut top, mut sections) = (Vec::new(), Vec::new());
    // Of the section at hand: whether it is missing in `now`.
    let mut missing = None;
    for (line, theirs) in lines_for_0_7_1(own) {
        let whole = format!("{}\n", line.trim_end_matches(['\r', '\n']));
        if is_header(line) {
            missing = Some(!before.iter().any(|there| there.trim() == line.trim()));
        }
        match (missing, theirs) {
            (Some(true), _) => sections.push(whole),
            (Some(false), _) => {}
            (None, None) => {
                let there = match key_of(line) {
                    Some(key) => has_key(&before, key),
                    None => before.iter().any(|there| there.trim() == line.trim()),
                };
                if !there {
                    top.push(whole);
                }
            }
            (None, Some(theirs)) if theirs != line => {
                let value = |line: &str| line.split_once('=').map(|(_, value)| value.trim().to_owned());
                let same = |there: &&mut String| key_of(there) == key_of(line) && value(there) == value(&theirs);
                if let Some(there) = lines.iter_mut().find(same) {
                    *there = whole;
                }
            }
            _ => {}
        }
    }
    if let Some(last) = lines.last_mut().filter(|line| !line.ends_with('\n')) {
        last.push('\n');
    }
    let at = lines.iter().position(|line| is_header(line)).unwrap_or(lines.len());
    lines.splice(at..at, top);
    lines.extend(sections);
    lines.concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WITH_NEW_LINES: &str = "\u{feff}# mine\r\nSensitivity = 0.2 ; slow\r\nMoveUp = W\r\nMoveDown = S, Custom\r\nPrompts = odd\r\nHorn = N\r\nToggleOnFoot = F7\r\nScreenshot = F9\r\nAircraftThrottle = LShift\r\n; note\r\nWlak = G\r\n[TrueKeys]\r\nEnabled = 1\r\nMoveUp = Up\r\n";

    #[test]
    fn versions_0_7_0_and_0_7_1_get_only_lines_they_read() {
        let theirs = for_0_7_1(WITH_NEW_LINES);
        assert_eq!(theirs, "# mine\r\nSensitivity = 0.2\nMoveUp = W\r\nMoveDown = S\nHorn = N\r\n");
        assert_eq!(for_0_7_1(&theirs), theirs);
        assert!(parse_file(&theirs, false).is_ok());
        // Nothing that this launcher writes by itself but the lines of new actions is taken out.
        let own = format_ini(&Bindings::default());
        let gone: Vec<&str> = own.lines().filter(|line| !for_0_7_1(&own).contains(line)).filter_map(key_of).collect();
        assert_eq!(gone, ["ToggleNeuralRendering", "ToggleOnFoot", "ToggleCursorLock", "ToggleFirstPerson", "CycleAutoCenter"]);
    }

    #[test]
    fn lines_taken_out_for_0_7_1_come_back() {
        // Not changed there: byte for byte.
        assert_eq!(back_from_0_7_1(&for_0_7_1(WITH_NEW_LINES), WITH_NEW_LINES), WITH_NEW_LINES);
        // Saved there: the changes stay, and the rest is back around them.
        let now = "MoveUp = Up\nMoveDown = S\nSensitivity = 0.3\nPrompts = xbox\nHorn = N";
        let back = back_from_0_7_1(now, WITH_NEW_LINES);
        assert_eq!(
            back,
            "MoveUp = Up\nMoveDown = S, Custom\nSensitivity = 0.3\nPrompts = xbox\nHorn = N\nToggleOnFoot = F7\nScreenshot = F9\nAircraftThrottle = LShift\n; note\nWlak = G\n[TrueKeys]\nEnabled = 1\nMoveUp = Up\n"
        );
        let read = parse(&back).unwrap();
        assert_eq!((&read.keys["MoveUp"][..], &read.keys["ToggleOnFoot"][..]), (&["Up".to_owned()][..], &["F7".to_owned()][..]));
        // Once only, and a version in between that knows the lines has the say.
        assert_eq!(back_from_0_7_1(&back, WITH_NEW_LINES), back);
        let between = "ToggleOnFoot = F8\n[Other]\nX = 1\n";
        let back = back_from_0_7_1(between, "ToggleOnFoot = F7\nScreenshot = F9\n[Other]\nX = 2\n");
        assert_eq!(back, "ToggleOnFoot = F8\nScreenshot = F9\n[Other]\nX = 1\n");
    }

    fn parse(text: &str) -> Result<Bindings> {
        parse_file(text, true)
    }

    #[test]
    fn custom_entries_survive_a_launcher_edit_in_their_own_sections() {
        let input = "\u{feff}MoveUp=W, CustomKey\nNativeAim=oops\n[TrueKeys]\nEnabled = 1\nINPUT_JUMP = Space ; note\n[Other]\nINPUT_JUMP = F\n";
        assert!(parse_file(input, false).is_err());
        let mut b = parse(input).unwrap();
        assert_eq!(b.warnings.len(), 2);
        b.keys.insert("MoveUp".into(), vec!["Up".into()]);
        let saved = format_ini(&validate_and_normalize(b).unwrap());
        assert!(saved.contains("MoveUp = Up, CustomKey\n"));
        assert!(saved.ends_with("[TrueKeys]\nEnabled = 1\nINPUT_JUMP = Space ; note\n[Other]\nINPUT_JUMP = F\n"));
        assert_eq!(format_ini(&parse(&saved).unwrap()), saved);
    }

    #[test]
    fn a_file_saved_in_another_encoding_is_read_as_text() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("bindings.ini");
        let own = "# für größere Hände\r\nMoveUp = Up\r\n[Mod]\r\nname = é\r\n";
        let wide = [vec![0xff, 0xfe], own.encode_utf16().flat_map(u16::to_le_bytes).collect()].concat();
        for bytes in [own.chars().map(|c| c as u8).collect(), wide] {
            fs::write(&file, bytes).unwrap();
            assert_eq!(load(&file, true).unwrap().bindings, parse(own).unwrap());
        }
        fs::write(&file, b"M\0o\0").unwrap();
        assert!(load(&file, true).is_err());
    }

    #[test]
    fn foreign_section_keys_never_replace_tequilas_own() {
        let own = "Sensitivity = 2\nNativeAim = 0\nMoveUp = W\nA = Space\n";
        let section = "[Mod]\nEnabled = 0\nSensitivity = 99\nNativeAim = 1\nMoveUp = Up\nA = nonsense\nFocus = 3 ; note\n";
        let expected = parse(own).unwrap();
        let b = parse(&format!("{own}{section}")).unwrap();
        assert!(b.warnings.is_empty());
        assert_eq!(b.extra_lines, section.lines().collect::<Vec<_>>());
        let without_section = Bindings { extra_lines: expected.extra_lines.clone(), ..b.clone() };
        assert_eq!(without_section, expected);
        let saved = format_ini(&b);
        assert!(saved.ends_with(section));
        assert_eq!(parse(&saved).unwrap(), b);
    }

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
    fn aircraft_keys_of_the_f10_menu_are_known_without_compatibility() {
        let text = "MoveUp = W\nAircraftThrottle = LShift\nAircraftBrake = LCtrl\n";
        let parsed = parse_file(text, false).unwrap();
        let saved = format_ini(&validate_and_normalize(parsed).unwrap());
        assert!(saved.contains("AircraftThrottle = LShift\n") && saved.contains("AircraftBrake = LCtrl\n"));
    }

    #[test]
    fn truekeys_and_third_party_bindings_parse_without_error() {
        let mut lines = vec![
            "# comment",
            "Sensitivity = 0.14",
            "MoveUp = W",
            "MoveDown = S, UnknownToken",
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
        let text = lines.join("\n");
        let parsed = parse(&text).expect("TrueKeys-style bindings.ini must parse");
        assert_eq!(parsed.keys["MoveUp"], vec!["W"]);
        assert_eq!(parsed.keys["MoveDown"], vec!["S"]);
        assert!(parsed.extra_lines.contains(&"; semicolon comment".to_owned()));
        assert!(parsed.extra_lines.contains(&"[TrueKeys]".to_owned()));
        assert!(parsed.extra_lines.contains(&"Focus CapsLock Mouse4".to_owned()));
        assert!(parsed.extra_lines.iter().any(|line| line == "INPUT_SELECT_NEXT_WEAPON = WheelDown @ INPUT_JUMP"));
        let saved = format_ini(&validate_and_normalize(parsed).unwrap());
        assert!(saved.contains("[TrueKeys]\n"));
        assert!(saved.contains("Focus CapsLock Mouse4\n"));
        assert!(saved.contains("INPUT_SELECT_NEXT_WEAPON = WheelDown @ INPUT_JUMP\n"));
    }

    #[test]
    fn imported_vk_driving_options_survive_a_key_edit() {
        let mut b = parse("GasRiseMs = 0\nGasFallMs = 250\nAircraftTenkeyless = 1\nMoveUp = W\n").unwrap();
        b.keys.insert("MoveUp".into(), vec!["I".into()]);
        let saved = format_ini(&validate_and_normalize(b).unwrap());
        let reloaded = parse(&saved).unwrap();
        assert_eq!(reloaded.keys["MoveUp"], ["I"]);
        assert_eq!(
            reloaded.others,
            [
                ("GasRiseMs".into(), "0".into()),
                ("GasFallMs".into(), "250".into()),
                ("AircraftTenkeyless".into(), "1".into()),
            ]
        );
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
    fn hotkeys_are_usual_until_changed_and_stay_off() {
        // A file from before has none of the lines.
        let mut b = parse("MoveUp = W\n").unwrap();
        assert_eq!(b.keys["ToggleNeuralRendering"], ["F3"]);
        assert_eq!(b.keys["CycleAutoCenter"], ["F8"]);
        b.keys.insert("ToggleNeuralRendering".into(), Vec::new());
        b.keys.insert("ToggleFirstPerson".into(), vec!["home".into(), "F4".into()]);
        let saved = format_ini(&validate_and_normalize(b).unwrap());
        assert!(saved.contains("ToggleNeuralRendering = none\nToggleOnFoot = F5\nToggleCursorLock = F6\nToggleFirstPerson = Home, F4\n"));
        // The game's menu writes the same lines, which are known without compatibility.
        let again = parse_file(&saved, false).unwrap();
        assert!(again.keys["ToggleNeuralRendering"].is_empty());
        assert_eq!(format_ini(&again), saved);
    }

    #[test]
    fn a_screenshot_line_is_written_only_once_set() {
        // Without the line, `controls.ini` keeps counting, also after a launcher save.
        for b in [Bindings::default(), parse("MoveUp = W\n").unwrap()] {
            let saved = format_ini(&validate_and_normalize(b).unwrap());
            assert!(!saved.contains("Screenshot"));
        }
        for (line, keys) in [("Screenshot = none\n", &[][..]), ("Screenshot = F9, Home\n", &["F9", "Home"][..])] {
            let b = parse_file(&format!("MoveUp = W\n{line}"), false).unwrap();
            assert_eq!(b.keys["Screenshot"], keys);
            assert!(format_ini(&validate_and_normalize(b).unwrap()).contains(line), "{line}");
        }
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
