//! The new look's rows for what the layer reads at its start from
//! elsewhere than the settings file: the start options kept in the menu's
//! own file (read by `darner run` before the title starts, the environment
//! and the command line going first), the mouse and camera lines of
//! `controls.ini` (read by `crate::panels::f1::base::modules::gameinput`), and NVIDIA's
//! shader heap (read at the start, set by `darner nv-profile` as
//! Administrator).

use crate::panels::f1::base::ours;
use crate::settings;
use std::sync::Mutex;

use super::State;
use super::menu;
use crate::panels::f1::base::modules::gameinput::mouse;

/// Where a start option is kept.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Store {
    /// The menu's own file, by its key.
    Menu,
    /// `controls.ini`, by its key.
    Controls,
}

/// A row the layer takes at its next start.
pub(super) struct Start {
    pub(super) key: &'static str,
    pub(super) store: Store,
    /// Its values as kept and the message key of each one's name (or the
    /// name itself when it has no key); the first is the default.
    pub(super) values: &'static [(&'static str, &'static str)],
    /// The variable or option of the command line that goes first.
    pub(super) first: Option<&'static str>,
}

const OFF_ON: &[(&str, &str)] = &[("0", "menu.choice.off"), ("1", "menu.choice.on")];

/// The preload's worker counts the menu offers, auto first.
pub const PRELOAD_WORKERS: &[(&str, &str)] = &[
    ("", "menu.choice.auto"),
    ("1", "1"),
    ("2", "2"),
    ("4", "4"),
    ("6", "6"),
    ("8", "8"),
    ("12", "12"),
    ("16", "16"),
    ("24", "24"),
    ("32", "32"),
];
const ON_OFF: &[(&str, &str)] = &[("1", "menu.choice.on"), ("0", "menu.choice.off")];

/// A part of the stats panel: shown (the default) or hidden.
const SHOWN_HIDDEN: &[(&str, &str)] = &[("1", "look.value.shown"), ("0", "look.value.hidden")];
/// Darner's stages of a renderer switch (F1 > Advanced): 2 first, its default.
const STAGES: &[(&str, &str)] = &[("2", "2"), ("1", "1"), ("0", "look.advanced.stage_off")];

/// MAP KEY SPEED's values (`LARP_KEY_STICK_MENU`): the default (1, as in Tequila) first.
pub const MAP_KEY_SPEEDS: &[(&str, &str)] = &[
    ("", "look.map_key_speed.full"),
    ("0.25", "0.25"),
    ("0.4", "0.4"),
    ("0.5", "0.5"),
    ("0.75", "0.75"),
];

/// KEY PRESS STRENGTH's values for LT and RT (`gameinput::strength`, percent): every
/// whole percent, full (100, as before) first.
const KEY_STRENGTHS: &[(&str, &str)] = &[
    ("100", "100%"), ("99", "99%"), ("98", "98%"), ("97", "97%"), ("96", "96%"), ("95", "95%"), ("94", "94%"), ("93", "93%"), ("92", "92%"), ("91", "91%"),
    ("90", "90%"), ("89", "89%"), ("88", "88%"), ("87", "87%"), ("86", "86%"), ("85", "85%"), ("84", "84%"), ("83", "83%"), ("82", "82%"), ("81", "81%"),
    ("80", "80%"), ("79", "79%"), ("78", "78%"), ("77", "77%"), ("76", "76%"), ("75", "75%"), ("74", "74%"), ("73", "73%"), ("72", "72%"), ("71", "71%"),
    ("70", "70%"), ("69", "69%"), ("68", "68%"), ("67", "67%"), ("66", "66%"), ("65", "65%"), ("64", "64%"), ("63", "63%"), ("62", "62%"), ("61", "61%"),
    ("60", "60%"), ("59", "59%"), ("58", "58%"), ("57", "57%"), ("56", "56%"), ("55", "55%"), ("54", "54%"), ("53", "53%"), ("52", "52%"), ("51", "51%"),
    ("50", "50%"), ("49", "49%"), ("48", "48%"), ("47", "47%"), ("46", "46%"), ("45", "45%"), ("44", "44%"), ("43", "43%"), ("42", "42%"), ("41", "41%"),
    ("40", "40%"), ("39", "39%"), ("38", "38%"), ("37", "37%"), ("36", "36%"), ("35", "35%"), ("34", "34%"), ("33", "33%"), ("32", "32%"), ("31", "31%"),
    ("30", "30%"), ("29", "29%"), ("28", "28%"), ("27", "27%"), ("26", "26%"), ("25", "25%"), ("24", "24%"), ("23", "23%"), ("22", "22%"), ("21", "21%"),
    ("20", "20%"), ("19", "19%"), ("18", "18%"), ("17", "17%"), ("16", "16%"), ("15", "15%"), ("14", "14%"), ("13", "13%"), ("12", "12%"), ("11", "11%"),
    ("10", "10%"), ("9", "9%"), ("8", "8%"), ("7", "7%"), ("6", "6%"), ("5", "5%"), ("4", "4%"), ("3", "3%"), ("2", "2%"), ("1", "1%"),
];

/// VIBRATION's strengths (`gameinput::vibration`, percent): every whole percent,
/// full (100, as before) first, down to 0 (none).
const VIBRATION_STRENGTHS: &[(&str, &str)] = &[
    ("100", "100%"), ("99", "99%"), ("98", "98%"), ("97", "97%"), ("96", "96%"), ("95", "95%"), ("94", "94%"), ("93", "93%"), ("92", "92%"), ("91", "91%"),
    ("90", "90%"), ("89", "89%"), ("88", "88%"), ("87", "87%"), ("86", "86%"), ("85", "85%"), ("84", "84%"), ("83", "83%"), ("82", "82%"), ("81", "81%"),
    ("80", "80%"), ("79", "79%"), ("78", "78%"), ("77", "77%"), ("76", "76%"), ("75", "75%"), ("74", "74%"), ("73", "73%"), ("72", "72%"), ("71", "71%"),
    ("70", "70%"), ("69", "69%"), ("68", "68%"), ("67", "67%"), ("66", "66%"), ("65", "65%"), ("64", "64%"), ("63", "63%"), ("62", "62%"), ("61", "61%"),
    ("60", "60%"), ("59", "59%"), ("58", "58%"), ("57", "57%"), ("56", "56%"), ("55", "55%"), ("54", "54%"), ("53", "53%"), ("52", "52%"), ("51", "51%"),
    ("50", "50%"), ("49", "49%"), ("48", "48%"), ("47", "47%"), ("46", "46%"), ("45", "45%"), ("44", "44%"), ("43", "43%"), ("42", "42%"), ("41", "41%"),
    ("40", "40%"), ("39", "39%"), ("38", "38%"), ("37", "37%"), ("36", "36%"), ("35", "35%"), ("34", "34%"), ("33", "33%"), ("32", "32%"), ("31", "31%"),
    ("30", "30%"), ("29", "29%"), ("28", "28%"), ("27", "27%"), ("26", "26%"), ("25", "25%"), ("24", "24%"), ("23", "23%"), ("22", "22%"), ("21", "21%"),
    ("20", "20%"), ("19", "19%"), ("18", "18%"), ("17", "17%"), ("16", "16%"), ("15", "15%"), ("14", "14%"), ("13", "13%"), ("12", "12%"), ("11", "11%"),
    ("10", "10%"), ("9", "9%"), ("8", "8%"), ("7", "7%"), ("6", "6%"), ("5", "5%"), ("4", "4%"), ("3", "3%"), ("2", "2%"), ("1", "1%"),
    ("0", "0%"),
];

/// The same for the grips, which go up to 200%. Those above full come after 0: a list
/// starts anew at its end, so one step up from 100% is 101%.
const GRIP_STRENGTHS: &[(&str, &str)] = &[
    ("100", "100%"), ("99", "99%"), ("98", "98%"), ("97", "97%"), ("96", "96%"), ("95", "95%"), ("94", "94%"), ("93", "93%"), ("92", "92%"), ("91", "91%"),
    ("90", "90%"), ("89", "89%"), ("88", "88%"), ("87", "87%"), ("86", "86%"), ("85", "85%"), ("84", "84%"), ("83", "83%"), ("82", "82%"), ("81", "81%"),
    ("80", "80%"), ("79", "79%"), ("78", "78%"), ("77", "77%"), ("76", "76%"), ("75", "75%"), ("74", "74%"), ("73", "73%"), ("72", "72%"), ("71", "71%"),
    ("70", "70%"), ("69", "69%"), ("68", "68%"), ("67", "67%"), ("66", "66%"), ("65", "65%"), ("64", "64%"), ("63", "63%"), ("62", "62%"), ("61", "61%"),
    ("60", "60%"), ("59", "59%"), ("58", "58%"), ("57", "57%"), ("56", "56%"), ("55", "55%"), ("54", "54%"), ("53", "53%"), ("52", "52%"), ("51", "51%"),
    ("50", "50%"), ("49", "49%"), ("48", "48%"), ("47", "47%"), ("46", "46%"), ("45", "45%"), ("44", "44%"), ("43", "43%"), ("42", "42%"), ("41", "41%"),
    ("40", "40%"), ("39", "39%"), ("38", "38%"), ("37", "37%"), ("36", "36%"), ("35", "35%"), ("34", "34%"), ("33", "33%"), ("32", "32%"), ("31", "31%"),
    ("30", "30%"), ("29", "29%"), ("28", "28%"), ("27", "27%"), ("26", "26%"), ("25", "25%"), ("24", "24%"), ("23", "23%"), ("22", "22%"), ("21", "21%"),
    ("20", "20%"), ("19", "19%"), ("18", "18%"), ("17", "17%"), ("16", "16%"), ("15", "15%"), ("14", "14%"), ("13", "13%"), ("12", "12%"), ("11", "11%"),
    ("10", "10%"), ("9", "9%"), ("8", "8%"), ("7", "7%"), ("6", "6%"), ("5", "5%"), ("4", "4%"), ("3", "3%"), ("2", "2%"), ("1", "1%"),
    ("0", "0%"),
    ("200", "200%"), ("199", "199%"), ("198", "198%"), ("197", "197%"), ("196", "196%"), ("195", "195%"), ("194", "194%"), ("193", "193%"), ("192", "192%"), ("191", "191%"),
    ("190", "190%"), ("189", "189%"), ("188", "188%"), ("187", "187%"), ("186", "186%"), ("185", "185%"), ("184", "184%"), ("183", "183%"), ("182", "182%"), ("181", "181%"),
    ("180", "180%"), ("179", "179%"), ("178", "178%"), ("177", "177%"), ("176", "176%"), ("175", "175%"), ("174", "174%"), ("173", "173%"), ("172", "172%"), ("171", "171%"),
    ("170", "170%"), ("169", "169%"), ("168", "168%"), ("167", "167%"), ("166", "166%"), ("165", "165%"), ("164", "164%"), ("163", "163%"), ("162", "162%"), ("161", "161%"),
    ("160", "160%"), ("159", "159%"), ("158", "158%"), ("157", "157%"), ("156", "156%"), ("155", "155%"), ("154", "154%"), ("153", "153%"), ("152", "152%"), ("151", "151%"),
    ("150", "150%"), ("149", "149%"), ("148", "148%"), ("147", "147%"), ("146", "146%"), ("145", "145%"), ("144", "144%"), ("143", "143%"), ("142", "142%"), ("141", "141%"),
    ("140", "140%"), ("139", "139%"), ("138", "138%"), ("137", "137%"), ("136", "136%"), ("135", "135%"), ("134", "134%"), ("133", "133%"), ("132", "132%"), ("131", "131%"),
    ("130", "130%"), ("129", "129%"), ("128", "128%"), ("127", "127%"), ("126", "126%"), ("125", "125%"), ("124", "124%"), ("123", "123%"), ("122", "122%"), ("121", "121%"),
    ("120", "120%"), ("119", "119%"), ("118", "118%"), ("117", "117%"), ("116", "116%"), ("115", "115%"), ("114", "114%"), ("113", "113%"), ("112", "112%"), ("111", "111%"),
    ("110", "110%"), ("109", "109%"), ("108", "108%"), ("107", "107%"), ("106", "106%"), ("105", "105%"), ("104", "104%"), ("103", "103%"), ("102", "102%"), ("101", "101%"),
];

/// The step keys' steps: 5 % (the default) first.
const STRENGTH_STEPS: &[(&str, &str)] = &[("5", "5%"), ("1", "1%"), ("2", "2%"), ("10", "10%"), ("20", "20%"), ("25", "25%")];

/// Darner's PRESETS row (`super::picture`): CUSTOM, then from the most
/// frames to the best picture.
const PICTURE_PRESETS: &[(&str, &str)] = &[
    ("custom", "look.start.picture_preset.custom"),
    ("ultra", "look.start.picture_preset.ultra"),
    ("low", "look.start.picture_preset.low"),
    ("medium", "look.start.picture_preset.medium"),
    ("high", "look.start.picture_preset.high"),
    ("veryhigh", "look.start.picture_preset.veryhigh"),
    ("max", "look.start.picture_preset.max"),
];

/// Darner's TEXTURE LOD BIAS values (`crate::panels::f1::base::gpu::mip_bias`): off (the
/// title's own), NVIDIA's advice for the upscaler, its softer form, or an
/// offset.
const MIP_BIASES: &[(&str, &str)] = &[
    ("", "menu.choice.off"),
    ("auto", "look.start.mip_bias.auto"),
    ("auto-soft", "look.start.mip_bias.auto_soft"),
    ("-3", "-3.00"),
    ("-2.75", "-2.75"),
    ("-2.5", "-2.50"),
    ("-2.25", "-2.25"),
    ("-2", "-2.00"),
    ("-1.75", "-1.75"),
    ("-1.5", "-1.50"),
    ("-1.25", "-1.25"),
    ("-1", "-1.00"),
    ("-0.75", "-0.75"),
    ("-0.5", "-0.50"),
    ("-0.25", "-0.25"),
    ("0", "0.00"),
    ("0.25", "+0.25"),
    ("0.5", "+0.50"),
    ("0.75", "+0.75"),
    ("1", "+1.00"),
];

/// Darner's SCREEN EFFECTS rows: the effect shown (`1`) or left out (`0`,
/// as Darner's play defaults have each); `darner run` sets the effect's
/// `LARP_NO_...` switch from it.
const EFFECT: &[(&str, &str)] = &[("0", "menu.choice.off"), ("1", "menu.choice.on")];

/// Depth of field is one of them, and can also be had in cutscenes alone.
const DEPTH_OF_FIELD: &[(&str, &str)] = &[("0", "menu.choice.off"), ("cutscenes", "look.start.depth_of_field.cutscenes"), ("1", "menu.choice.on")];

/// The row of the outputs, of which [`values`] says how many there are.
const OUTPUTS: &str = "audio_device";
/// The one Windows names, then the outputs by their places (`crate::settings::sound`).
const AUDIO_DEVICES: &[(&str, &str)] = &[
    ("default", "look.audio.default"),
    ("#1", "#1"), ("#2", "#2"), ("#3", "#3"), ("#4", "#4"), ("#5", "#5"), ("#6", "#6"), ("#7", "#7"), ("#8", "#8"), ("#9", "#9"), ("#10", "#10"), ("#11", "#11"), ("#12", "#12"),
];
/// The volume, whole first.
const VOLUMES: &[(&str, &str)] = &[
    ("100%", "100%"), ("95%", "95%"), ("90%", "90%"), ("85%", "85%"), ("80%", "80%"), ("75%", "75%"), ("70%", "70%"), ("65%", "65%"), ("60%", "60%"), ("55%", "55%"), ("50%", "50%"), ("45%", "45%"), ("40%", "40%"), ("35%", "35%"), ("30%", "30%"), ("25%", "25%"), ("20%", "20%"), ("15%", "15%"), ("10%", "10%"), ("5%", "5%"), ("0%", "0%"),
];

/// The values row `i` has now: of the outputs only those there are.
pub(super) fn values(i: usize) -> &'static [(&'static str, &'static str)] {
    let all = STARTS[i].values;
    if STARTS[i].key == OUTPUTS { &all[..(ours::choices(OUTPUTS) + 1).min(all.len())] } else { all }
}

const GYRO_TENTHS: &[(&str, &str)] = &[("0.0", "0.0"), ("0.1", "0.1"), ("0.2", "0.2"), ("0.3", "0.3"), ("0.4", "0.4"), ("0.5", "0.5"), ("0.6", "0.6"), ("0.7", "0.7"), ("0.8", "0.8"), ("0.9", "0.9"), ("1.0", "1.0"), ("1.1", "1.1"), ("1.2", "1.2"), ("1.3", "1.3"), ("1.4", "1.4"), ("1.5", "1.5"), ("1.6", "1.6"), ("1.7", "1.7"), ("1.8", "1.8"), ("1.9", "1.9"), ("2.0", "2.0"), ("2.1", "2.1"), ("2.2", "2.2"), ("2.3", "2.3"), ("2.4", "2.4"), ("2.5", "2.5"), ("2.6", "2.6"), ("2.7", "2.7"), ("2.8", "2.8"), ("2.9", "2.9"), ("3.0", "3.0"), ("3.1", "3.1"), ("3.2", "3.2"), ("3.3", "3.3"), ("3.4", "3.4"), ("3.5", "3.5"), ("3.6", "3.6"), ("3.7", "3.7"), ("3.8", "3.8"), ("3.9", "3.9"), ("4.0", "4.0"), ("4.1", "4.1"), ("4.2", "4.2"), ("4.3", "4.3"), ("4.4", "4.4"), ("4.5", "4.5"), ("4.6", "4.6"), ("4.7", "4.7"), ("4.8", "4.8"), ("4.9", "4.9"), ("5.0", "5.0"), ("5.1", "5.1"), ("5.2", "5.2"), ("5.3", "5.3"), ("5.4", "5.4"), ("5.5", "5.5"), ("5.6", "5.6"), ("5.7", "5.7"), ("5.8", "5.8"), ("5.9", "5.9"), ("6.0", "6.0"), ("6.1", "6.1"), ("6.2", "6.2"), ("6.3", "6.3"), ("6.4", "6.4"), ("6.5", "6.5"), ("6.6", "6.6"), ("6.7", "6.7"), ("6.8", "6.8"), ("6.9", "6.9"), ("7.0", "7.0"), ("7.1", "7.1"), ("7.2", "7.2"), ("7.3", "7.3"), ("7.4", "7.4"), ("7.5", "7.5"), ("7.6", "7.6"), ("7.7", "7.7"), ("7.8", "7.8"), ("7.9", "7.9"), ("8.0", "8.0"), ("8.1", "8.1"), ("8.2", "8.2"), ("8.3", "8.3"), ("8.4", "8.4"), ("8.5", "8.5"), ("8.6", "8.6"), ("8.7", "8.7"), ("8.8", "8.8"), ("8.9", "8.9"), ("9.0", "9.0"), ("9.1", "9.1"), ("9.2", "9.2"), ("9.3", "9.3"), ("9.4", "9.4"), ("9.5", "9.5"), ("9.6", "9.6"), ("9.7", "9.7"), ("9.8", "9.8"), ("9.9", "9.9"), ("10.0", "10.0")];

// The original Longshot-style LMB deadzone/tightening choices, including quarter-degree thresholds.
const GYRO_THRESHOLDS: &[(&str, &str)] = &[("0.0", "0.0"), ("0.1", "0.1"), ("0.2", "0.2"), ("0.3", "0.3"), ("0.4", "0.4"), ("0.5", "0.5"), ("0.75", "0.75"), ("1.0", "1.0"), ("1.25", "1.25"), ("1.5", "1.5"), ("2.0", "2.0"), ("2.5", "2.5"), ("3.0", "3.0"), ("4.0", "4.0"), ("5.0", "5.0"), ("7.5", "7.5"), ("10.0", "10.0")];

fn gyro_current(key: &str, values: &[(&str, &str)]) -> usize {
    let g = tequila_input::gyro::settings();
    match key {
        "gyro_activation" => usize::from(g.mode.min(3)),
        "gyro_space" => usize::from(g.space.min(5)),
        "gyro_touch_pause" => usize::from(!g.touch_pause),
        "gyro_calibrate" => 0,
        _ => {
            let val = match key {
                "gyro_sensitivity_x" => g.sensitivity,
                "gyro_sensitivity_y" => g.sensitivity_y,
                "gyro_deadzone" => g.deadzone,
                "gyro_tightening" => g.tighten,
                _ => 0.0,
            };
            values.iter().enumerate().min_by(|(_, a), (_, b)| {
                let d = |v: &str| (v.parse::<f32>().unwrap_or(0.0) - val).abs();
                d(a.0).total_cmp(&d(b.0))
            }).map_or(0, |(i,_)| i)
        }
    }
}

fn set_gyro(s: &mut State, key: &str, value: &str, to: usize) {
    use tequila_input::gyro;
    if key == "gyro_calibrate" {
        if to == 1 { gyro::request_calibration(); s.menu.note = Some("Place your controller still on a flat surface.".to_owned()); }
        return;
    }
    let mut g = gyro::settings();
    match key {
        "gyro_activation" => g.mode = to as u8,
        "gyro_space" => g.space = to as u8,
        "gyro_touch_pause" => g.touch_pause = to == 0,
        "gyro_sensitivity_x" => g.sensitivity = value.parse().unwrap_or(2.0),
        "gyro_sensitivity_y" => g.sensitivity_y = value.parse().unwrap_or(2.0),
        "gyro_deadzone" => g.deadzone = value.parse().unwrap_or(0.0),
        "gyro_tightening" => g.tighten = value.parse().unwrap_or(1.5),
        _ => return,
    }
    if let Err(e) = crate::settings::keep_gyro(key, value) {
        s.menu.note = Some(format!("Gyro setting was not saved: {e}"));
        return;
    }
    gyro::set_settings(g);
}

pub(super) fn gyro_status() -> &'static str {
    match tequila_input::gyro::calibration_status() {
        1 => "Calibrating...",
        2 => "Calibrated",
        3 => "Controller changed or disconnected",
        4 => "No motion sensor",
        5 => "Controller moved - try again",
        _ => "Ready",
    }
}

/// Every start option, by its key in `LAYOUT` (`+key`).
pub(super) const STARTS: &[Start] = &[
    Start { key: "gyro_activation", store: Store::Controls, values: &[("off", "Off"), ("always", "Always"), ("aiming", "Only while aiming"), ("on_foot", "Only while on foot")], first: None },
    Start { key: "gyro_space", store: Store::Controls, values: &[("player", "Player"), ("world", "World"), ("local_yaw", "Local yaw"), ("local_roll", "Local roll"), ("local_yaw_roll", "Local yaw + roll"), ("laser_pointer", "Laser pointer")], first: None },
    Start { key: "gyro_sensitivity_x", store: Store::Controls, values: GYRO_TENTHS, first: None },
    Start { key: "gyro_sensitivity_y", store: Store::Controls, values: GYRO_TENTHS, first: None },
    Start { key: "gyro_deadzone", store: Store::Controls, values: GYRO_THRESHOLDS, first: None },
    Start { key: "gyro_tightening", store: Store::Controls, values: GYRO_THRESHOLDS, first: None },
    Start { key: "gyro_touch_pause", store: Store::Controls, values: &[("on", "On"), ("off", "Off")], first: None },
    Start { key: "gyro_calibrate", store: Store::Controls, values: &[("ready", "Ready"), ("calibrate", "Recalibrate")], first: None },

    Start {
        key: "vehicle_auto_center",
        store: Store::Controls,
        values: &[("1", "menu.choice.on"), ("auto", "menu.choice.auto"), ("0", "menu.choice.off")],
        first: Some("LARP_VEHICLE_AUTO_CENTER"),
    },
    Start {
        key: "sensitivity",
        store: Store::Controls,
        values: &[("1", "1"), ("0.25", "0.25"), ("0.5", "0.5"), ("0.75", "0.75"), ("1.25", "1.25"), ("1.5", "1.5"), ("2", "2"), ("3", "3")],
        first: Some("LARP_MOUSE_SENS"),
    },
    Start { key: "invert_y", store: Store::Controls, values: OFF_ON, first: Some("LARP_MOUSE_INVERT_Y") },
    // KEY PRESS STRENGTH (live, kept in `controls.ini`): how hard keys press LT and RT.
    Start { key: "lt_strength", store: Store::Controls, values: KEY_STRENGTHS, first: None },
    Start { key: "rt_strength", store: Store::Controls, values: KEY_STRENGTHS, first: None },
    Start { key: "strength_step", store: Store::Controls, values: STRENGTH_STEPS, first: None },
    // VIBRATION (live, kept in `controls.ini`): the motors' strengths and the
    // switches of what makes the pads vibrate (`gameinput::vibration`).
    Start { key: "vibration_strength", store: Store::Controls, values: GRIP_STRENGTHS, first: None },
    Start { key: "trigger_vibration_strength", store: Store::Controls, values: VIBRATION_STRENGTHS, first: None },
    Start { key: "vibration_game", store: Store::Controls, values: ON_OFF, first: None },
    Start { key: "vibration_braking", store: Store::Controls, values: ON_OFF, first: None },
    Start { key: "vibration_traction", store: Store::Controls, values: ON_OFF, first: None },
    Start { key: "vibration_shifts", store: Store::Controls, values: ON_OFF, first: None },
    Start { key: "vibration_damage", store: Store::Controls, values: ON_OFF, first: None },
    Start { key: "vibration_crashes", store: Store::Controls, values: ON_OFF, first: None },
    Start { key: "vibration_landings", store: Store::Controls, values: ON_OFF, first: None },
    Start { key: "wheel_invert", store: Store::Controls, values: OFF_ON, first: Some("LARP_WHEEL_SCROLL_INVERT") },
    // No stick acceleration for mouse (live): `crate::mousehook::linearlook`.
    Start { key: "mouse_linear_look", store: Store::Controls, values: ON_OFF, first: Some("LARP_MOUSE_LINEAR_LOOK") },
    Start {
        key: "lmb_melee",
        store: Store::Controls,
        values: &[("0", "menu.choice.off"), ("b", "B"), ("x", "X"), ("1", "X + RT")],
        first: Some("LARP_LMB_MELEE"),
    },
    Start {
        key: "controls",
        store: Store::Menu,
        values: &[
            ("auto", "menu.choice.auto"),
            ("mnk", "look.controls.mnk"),
            ("pad", "look.controls.pad"),
            // Darner's DUALSENSE (NATIVE): pads only, PlayStation pads read
            // beside XInput's and their prompts (`darner run`).
            ("dualsense", "look.controls.dualsense"),
        ],
        first: Some("LARP_CONTROLS"),
    },
    Start {
        key: "prompts",
        store: Store::Menu,
        values: &[("auto", "menu.choice.auto"), ("xbox", "Xbox"), ("playstation", "PlayStation"), ("keys", "look.prompts.keys")],
        first: Some("LARP_PROMPTS"),
    },
    Start {
        key: "ds_triggers",
        store: Store::Menu,
        values: &[("auto", "menu.choice.auto"), ("1", "menu.choice.on"), ("0", "menu.choice.off")],
        first: Some("LARP_DS_TRIGGERS"),
    },
    Start {
        key: "ds_trigger_strength",
        store: Store::Menu,
        values: &[
            ("strong", "look.intensity.strong"),
            ("medium", "look.intensity.medium"),
            ("weak", "look.intensity.weak"),
            ("off", "menu.choice.off"),
        ],
        first: Some("LARP_DS_TRIGGER_STRENGTH"),
    },
    Start {
        key: "ds_trigger_strength_left",
        store: Store::Menu,
        values: &[
            ("same", "look.intensity.same"),
            ("strong", "look.intensity.strong"),
            ("medium", "look.intensity.medium"),
            ("weak", "look.intensity.weak"),
            ("off", "menu.choice.off"),
        ],
        first: Some("LARP_DS_TRIGGER_STRENGTH_LEFT"),
    },
    Start {
        key: "ds_trigger_strength_right",
        store: Store::Menu,
        values: &[
            ("same", "look.intensity.same"),
            ("strong", "look.intensity.strong"),
            ("medium", "look.intensity.medium"),
            ("weak", "look.intensity.weak"),
            ("off", "menu.choice.off"),
        ],
        first: Some("LARP_DS_TRIGGER_STRENGTH_RIGHT"),
    },
    Start {
        key: "ds_lightbar",
        store: Store::Menu,
        values: &[
            ("dynamic", "look.lightbar.dynamic"),
            ("off", "menu.choice.off"),
            ("blue", "look.lightbar.blue"),
            ("red", "look.lightbar.red"),
            ("amber", "look.lightbar.amber"),
            ("magenta", "look.lightbar.magenta"),
            ("white", "look.lightbar.white"),
        ],
        first: Some("LARP_DS_LIGHTBAR"),
    },
    Start {
        key: "ds_haptics",
        store: Store::Menu,
        values: &[("auto", "menu.choice.auto"), ("1", "menu.choice.on"), ("0", "menu.choice.off")],
        first: Some("LARP_DS_HAPTICS"),
    },
    Start {
        key: "haptics_gain",
        store: Store::Menu,
        values: &[
            ("8", "+8 dB"),
            ("0", "0 dB"),
            ("4", "+4 dB"),
            ("6", "+6 dB"),
            ("10", "+10 dB"),
            ("12", "+12 dB"),
            ("14", "+14 dB"),
        ],
        first: Some("LARP_HAPTICS_GAIN_DB"),
    },
    // The controller as GIN TONIC AMERICA / VODKA 0.9.2 play it (tequila_input::gin_feel, touchpad, ps5_trigger, frame).
    Start {
        key: "haptics_boost",
        store: Store::Menu,
        values: &[
            ("off", "menu.choice.off"),
            ("low", "look.boost.low"),
            ("medium", "look.boost.medium"),
            ("high", "look.boost.high"),
            ("max", "look.boost.max"),
        ],
        first: Some("LARP_HAPTICS_BOOST"),
    },
    Start {
        key: "ds_trigger_boost",
        store: Store::Menu,
        values: &[("0", "10 (PS5)"), ("12", "12"), ("15", "15"), ("18", "18"), ("20", "20 (max)")],
        first: Some("LARP_DS_TRIGGER_BOOST"),
    },
    Start {
        key: "ds_touchpad",
        store: Store::Menu,
        values: &[
            ("on", "look.touchpad.both"),
            ("map", "look.touchpad.map"),
            ("swipes", "look.touchpad.swipes"),
            ("off", "menu.choice.off"),
        ],
        first: Some("LARP_DS_TOUCHPAD"),
    },
    Start {
        key: "ds_touch_speed",
        store: Store::Menu,
        values: &[("1", "1x"), ("0.5", "0.5x"), ("0.75", "0.75x"), ("1.5", "1.5x"), ("2", "2x"), ("3", "3x")],
        first: Some("LARP_DS_TOUCH_SPEED"),
    },
    Start { key: "pad_background", store: Store::Menu, values: OFF_ON, first: Some("LARP_PAD_BACKGROUND") },
    Start { key: "mfg_unlocker", store: Store::Menu, values: OFF_ON, first: Some("LARP_MFG_UNLOCKER") },
    // Automatic tries Streamline where available. Keep an explicit NGX choice as "tequila" (see share).
    Start {
        key: "fg_backend",
        store: Store::Menu,
        values: &[("auto", "menu.choice.auto"), ("tequila", "look.fg_backend.tequila"), ("streamline", "Streamline")],
        first: Some("LARP_FG_BACKEND"),
    },
    Start {
        key: "perf_overlay",
        store: Store::Menu,
        values: &[("0", "menu.choice.off"), ("mini", "look.perf.small"), ("1", "look.perf.medium")],
        first: Some("LARP_PERF_OVERLAY"),
    },
    Start { key: "advisor", store: Store::Menu, values: ON_OFF, first: Some("LARP_NO_ADVISOR") },
    Start {
        key: "panel_shown",
        store: Store::Menu,
        values: &[("0", "menu.choice.off"), ("mini", "look.perf.small"), ("1", "look.perf.medium")],
        first: None,
    },
    Start {
        key: "panel_scale",
        store: Store::Menu,
        values: &[("75", "75%"), ("100", "100%"), ("125", "125%"), ("150", "150%"), ("200", "200%")],
        first: Some("LARP_PANEL_SCALE"),
    },
    Start {
        key: "panel_corner",
        store: Store::Menu,
        values: &[
            ("top-left", "look.corner.top_left"),
            ("top-right", "look.corner.top_right"),
            ("bottom-left", "look.corner.bottom_left"),
            ("bottom-right", "look.corner.bottom_right"),
        ],
        first: Some("LARP_PANEL_CORNER"),
    },
    Start {
        key: "panel_opacity",
        store: Store::Menu,
        values: &[("80", "80%"), ("30", "30%"), ("50", "50%"), ("65", "65%"), ("90", "90%"), ("100", "100%")],
        first: Some("LARP_PANEL_OPACITY"),
    },
    Start {
        key: "panel_color",
        store: Store::Menu,
        values: &[("black", "look.color.black"), ("plum", "look.color.plum"), ("graphite", "look.color.graphite"), ("navy", "look.color.navy"), ("petrol", "look.color.petrol"), ("forest", "look.color.forest"), ("wine", "look.color.wine"), ("violet", "look.color.violet"), ("brown", "look.color.brown"), ("midnight", "look.color.midnight")],
        first: Some("LARP_PANEL_COLOR"),
    },
    Start { key: "panel_small_detail", store: Store::Menu, values: ON_OFF, first: Some("LARP_PANEL_SMALL_DETAIL") },
    Start {
        key: "display_mode",
        store: Store::Menu,
        values: &[("windowed", "look.display.windowed"), ("borderless", "look.display.borderless")],
        first: Some("LARP_DISPLAY_MODE"),
    },
    Start { key: "stretch", store: Store::Menu, values: OFF_ON, first: Some("LARP_STRETCH") },
    // F1 > Display and info > Output: the black bars beside the pause menu and map on a wide
    // output (`crate::panels::f1::base::gpu::planes`), at once.
    Start { key: "pause_bars", store: Store::Menu, values: ON_OFF, first: Some("LARP_PAUSE_BARS") },
    // The title's own bars above and below cutscenes (`crate::mousehook::cutscene_bars_tick`).
    Start { key: "cutscene_bars", store: Store::Menu, values: ON_OFF, first: Some("LARP_CUTSCENE_BARS") },
    // Darner F1 rows whose code the base already has.
    Start {
        key: "dlss_preset",
        store: Store::Menu,
        values: &[("default", "look.dlss_preset.default"), ("k", "K"), ("j", "J"), ("m", "M"), ("l", "L")],
        first: Some("LARP_DLSS_PRESET"),
    },
    Start { key: "hdr", store: Store::Menu, values: &[("0", "menu.choice.off"), ("1", "HDR10"), ("2", "RenoDX HDR")], first: Some("LARP_HDR") },
    Start { key: "dolby_vision", store: Store::Menu, values: &[("off", "menu.choice.off"), ("auto", "menu.choice.auto"), ("on", "menu.choice.on")], first: Some("LARP_DOLBY_VISION") },
    // F1 > Display and info > Output: HDR's paper white (menus and HUD) and peak brightness,
    // `LARP_HDR_PAPER_WHITE` (at once, a setting of settings.ini) / `LARP_HDR_MAX_NITS` (from the next start).
    Start {
        key: "hdr_paper_white",
        store: Store::Menu,
        values: &[("150", "look.nits.150"), ("80", "look.nits.80"), ("100", "look.nits.100"), ("203", "203"), ("250", "look.nits.250"), ("300", "look.nits.300"), ("400", "look.nits.400"), ("500", "look.nits.500")],
        first: Some("LARP_HDR_PAPER_WHITE"),
    },
    Start {
        key: "hdr_max_nits",
        store: Store::Menu,
        values: &[("auto", "menu.choice.auto"), ("400", "look.nits.400"), ("600", "look.nits.600"), ("800", "look.nits.800"), ("1000", "look.nits.1000"), ("1500", "look.nits.1500"), ("2000", "look.nits.2000"), ("4000", "look.nits.4000")],
        first: Some("LARP_HDR_MAX_NITS"),
    },
    // ReBAR: card memory the CPU writes straight into (`GPU_UPLOAD` heaps or
    // NVAPI CPU-visible memory). On by default (owner 2026-12-16).
    Start { key: "rebar", store: Store::Menu, values: ON_OFF, first: Some("LARP_GPU_UPLOAD") },
    // Reverse ReBAR: past a line under the budget, memory goes to the PC's (`crate::panels::f1::base::gpu::rrb`). Off by
    // default; for cards well under 8 GB, holding the card under its budget (owner 2026-12-21).
    Start { key: "rrb", store: Store::Menu, values: OFF_ON, first: Some("LARP_RRB") },
    Start {
        key: "skip_intro",
        store: Store::Menu,
        values: &[("0", "menu.choice.off"), ("1", "look.skip_intro.once"), ("all", "look.skip_intro.all")],
        first: Some("LARP_SKIP_BINK"),
    },
    Start {
        key: "dark_title",
        store: Store::Menu,
        values: &[("auto", "menu.choice.auto"), ("1", "menu.choice.on"), ("0", "menu.choice.off")],
        first: Some("LARP_DARK_TITLE"),
    },
    Start { key: "map_drag_invert", store: Store::Menu, values: OFF_ON, first: Some("LARP_MAP_DRAG_INVERT") },
    Start {
        key: "dualsense",
        store: Store::Menu,
        values: &[("auto", "menu.choice.auto"), ("1", "menu.choice.on"), ("0", "menu.choice.off")],
        first: Some("LARP_DUALSENSE"),
    },
    Start {
        key: "stream_budget",
        store: Store::Menu,
        values: &[
            ("", "menu.value.default"),
            ("2000", "2000 MB"),
            ("2200", "2200 MB"),
            ("2500", "2500 MB"),
            ("3000", "3000 MB"),
            ("4000", "4000 MB"),
            ("5000", "5000 MB"),
            ("6000", "6000 MB"),
        ],
        first: Some("--stream-budget"),
    },
    Start {
        key: "card_budget",
        store: Store::Menu,
        values: &[("", "menu.value.default"), ("4096", "4096 MB"), ("6144", "6144 MB"), ("8192", "8192 MB"), ("10240", "10240 MB"), ("12288", "12288 MB")],
        first: Some("--card-budget"),
    },
    // Darner's F1 > Memory rows (CARRY.md row 2 and the Memory tab). Each
    // keeps Darner's variable and default; `apps/darner` `run::menu_choices`
    // hands a kept value on. Rows in [`NOT_IN_BUILD`] are shown dimmed.
    Start { key: "wc_no_back", store: Store::Menu, values: ON_OFF, first: Some("LARP_WC_NO_BACK") },
    Start {
        key: "inplace_view",
        store: Store::Menu,
        values: &[("0", "look.inplace_view.off"), ("1", "look.inplace_view.part"), ("2", "look.inplace_view.buffers")],
        first: Some("LARP_INPLACE_VIEW"),
    },
    Start { key: "soft_views", store: Store::Menu, values: ON_OFF, first: Some("LARP_SOFT_VIEWS") },
    Start { key: "texture_no_wait", store: Store::Menu, values: ON_OFF, first: Some("LARP_TEXTURE_NO_WAIT") },
    Start {
        key: "texture_pass_budget",
        store: Store::Menu,
        values: &[("auto", "menu.choice.auto"), ("8", "8 ms"), ("16", "16 ms")],
        first: Some("LARP_TEXSPK_PASS_MS"),
    },
    Start {
        key: "ram_trim",
        store: Store::Menu,
        values: &[
            ("driver-cache", "look.ram_trim.driver_cache"),
            ("soft", "look.ram_trim.soft"),
            ("whole", "look.ram_trim.whole"),
            ("off", "menu.choice.off"),
        ],
        first: Some("LARP_RAM_TRIM"),
    },
    Start { key: "pipeline_release", store: Store::Menu, values: ON_OFF, first: Some("LARP_PIPELINE_RELEASE") },
    Start { key: "audio_heap_lock", store: Store::Menu, values: OFF_ON, first: Some("LARP_AUDIO_HEAP_LOCK") },
    // Darner's PRECOMPILE WORKERS (Tools): the workers of the next shader preload
    // (`darner preload`, `LARP_PRELOAD_JOBS`); auto is each step's own default.
    Start { key: "preload_workers", store: Store::Menu, values: PRELOAD_WORKERS, first: Some("LARP_PRELOAD_JOBS") },
    // Darner's F1 Lighting rows and its ray tracing rows (`super::lighting`).
    Start { key: "light_estimate", store: Store::Menu, values: super::lighting::LIGHT_ESTIMATE, first: Some("LARP_AMBIENT") },
    Start { key: "shadow_lift", store: Store::Menu, values: super::lighting::SHADOW_LIFT, first: Some("LARP_SHADOW_LIFT") },
    Start { key: "neutral_probe", store: Store::Menu, values: super::lighting::NEUTRAL_PROBE, first: Some("LARP_PROBE_NEUTRAL") },
    Start { key: "reflection_estimate", store: Store::Menu, values: OFF_ON, first: Some("LARP_AMBIENT_SPECULAR") },
    Start { key: "fog_cap", store: Store::Menu, values: super::lighting::FOG_CAP, first: Some("LARP_AMBIENT_AIR") },
    Start { key: "water_light", store: Store::Menu, values: ON_OFF, first: Some("LARP_WATER_LIGHT") },
    Start { key: "leave_out", store: Store::Menu, values: super::lighting::LEAVE_OUT, first: Some("LARP_LEAVE_OUT") },
    Start { key: "distant_rt_shadows", store: Store::Menu, values: ON_OFF, first: Some("LARP_DISTANT_RT_SHADOWS") },
    Start { key: "repainted_textures", store: Store::Menu, values: super::lighting::REPAINTED, first: None },
    Start { key: "chroma_scrub", store: Store::Menu, values: OFF_ON, first: Some("LARP_AMBIENT_CHROMA_SCRUB") },
    Start { key: "mirror_light", store: Store::Menu, values: super::lighting::MIRROR_LIGHT, first: Some("LARP_MIRROR_AMBIENT") },
    Start { key: "ray_tracing", store: Store::Menu, values: super::lighting::RAY_TRACING, first: Some("LARP_MENU_RT") },
    Start { key: "hw_rt_host", store: Store::Menu, values: super::lighting::HW_RT_HOST, first: None },
    Start { key: "hw_rt_positions", store: Store::Menu, values: super::lighting::HW_RT_POSITIONS, first: None },
    Start { key: "hw_rt_compact", store: Store::Menu, values: super::lighting::HW_RT_COMPACT, first: None },
    // Darner's F1 > Frame generation and Display and info rows the base had not
    // (`darner run` sets their variables: `apps/darner/src/display_rows.rs`).
    Start { key: "fsr4_int8", store: Store::Menu, values: OFF_ON, first: Some("LARP_FSR4_INT8") },
    Start { key: "movie_gate", store: Store::Menu, values: OFF_ON, first: Some("LARP_MOVIE_GATE") },
    Start { key: "cutscene_gate", store: Store::Menu, values: OFF_ON, first: Some("LARP_CUTSCENE_GATE") },
    Start { key: "force_mfg_rtx40", store: Store::Menu, values: OFF_ON, first: Some("LARP_FORCE_MFG_RTX40") },
    Start { key: "what_limits_fps", store: Store::Menu, values: OFF_ON, first: Some("LARP_ADVISOR") },
    Start { key: "fps_line", store: Store::Menu, values: OFF_ON, first: Some("LARP_FPS_LINE") },
    // Darner's Stats rows: what the panel (F3) shows, at once (`LARP_PANEL_*`).
    Start {
        key: "stats_see",
        store: Store::Menu,
        values: &[("", "look.stats_see.default"), ("25", "25%"), ("50", "50%"), ("75", "75%"), ("100", "100%")],
        first: Some("LARP_PANEL_SEE"),
    },
    Start { key: "stats_fps", store: Store::Menu, values: SHOWN_HIDDEN, first: Some("LARP_PANEL_FPS") },
    Start { key: "stats_game", store: Store::Menu, values: SHOWN_HIDDEN, first: Some("LARP_PANEL_GAME") },
    Start { key: "stats_picture", store: Store::Menu, values: SHOWN_HIDDEN, first: Some("LARP_PANEL_PICTURE") },
    Start { key: "stats_gpu", store: Store::Menu, values: SHOWN_HIDDEN, first: Some("LARP_PANEL_GPU") },
    Start { key: "stats_gpu_temp", store: Store::Menu, values: OFF_ON, first: Some("LARP_PANEL_GPU_TEMP") },
    Start { key: "stats_memory", store: Store::Menu, values: SHOWN_HIDDEN, first: Some("LARP_PANEL_MEMORY") },
    Start { key: "stats_cpu", store: Store::Menu, values: SHOWN_HIDDEN, first: Some("LARP_PANEL_CPU") },
    Start { key: "stats_specs", store: Store::Menu, values: SHOWN_HIDDEN, first: Some("LARP_PANEL_SPECS") },
    Start { key: "stats_graphs", store: Store::Menu, values: SHOWN_HIDDEN, first: Some("LARP_PANEL_GRAPHS") },
    Start { key: "stats_cost", store: Store::Menu, values: OFF_ON, first: Some("LARP_PANEL_COST") },
    Start { key: "tearing", store: Store::Menu, values: ON_OFF, first: Some("LARP_TEARING") },
    Start {
        key: "pace",
        store: Store::Menu,
        values: &[("0", "menu.choice.off"), ("auto", "menu.choice.auto"), ("1", "look.pace.1"), ("2", "look.pace.2"), ("4", "look.pace.4")],
        first: Some("LARP_PACE"),
    },
    Start { key: "keep_awake", store: Store::Menu, values: ON_OFF, first: Some("LARP_KEEP_AWAKE") },
    // F1 > Display and info > Power: the render and recording threads held at highest
    // priority (`crate::panels::f1::base::modules::recordside`); off by default (it can starve the sound threads).
    Start { key: "record_side", store: Store::Menu, values: OFF_ON, first: Some("LARP_RECORD_SIDE") },
    // F1 > Display and info > Achievements: off, none are kept or shown
    // (`crate::panels::f1::base::achievements::enabled`), from the next start.
    Start { key: "achievements", store: Store::Menu, values: OFF_ON, first: Some("LARP_ACHIEVEMENTS") },
    // F1 > Display and info > Screenshots: where the screenshot key saves
    // (`crate::panels::f1::base::modules::display`, read at each shot).
    Start {
        key: "screenshot_folder",
        store: Store::Menu,
        values: &[("tequila", "look.shot_folder.tequila"), ("pictures", "look.shot_folder.pictures"), ("captures", "look.shot_folder.captures")],
        first: Some("LARP_SCREENSHOT_DIR"),
    },
    Start {
        key: "pause_idle",
        store: Store::Menu,
        values: &[("0", "menu.choice.off"), ("60", "look.pause_idle.60"), ("300", "look.pause_idle.300")],
        first: Some("LARP_PAUSE_IDLE_SECS"),
    },
    Start { key: "skip_start", store: Store::Menu, values: OFF_ON, first: Some("LARP_SKIP_START") },
    Start {
        key: "dsp_gain",
        store: Store::Menu,
        values: &[("1", "look.dsp_gain.default"), ("1.5", "1.5"), ("2", "2"), ("3", "3"), ("4", "4")],
        first: Some("LARP_DSP_GAIN"),
    },
    // The Sound page of COROQ 1.5.1 (rad:z4UZCHMaBaq3yLXwHoG1q5DXVQL5U, GPL-3.0-or-later). The outputs are those the PC has: `values`.
    Start { key: OUTPUTS, store: Store::Menu, values: AUDIO_DEVICES, first: Some("LARP_AUDIO_DEVICE") },
    Start { key: "audio_volume", store: Store::Menu, values: VOLUMES, first: Some("LARP_AUDIO_VOLUME") },
    Start { key: "audio_mute_background", store: Store::Menu, values: OFF_ON, first: Some("LARP_AUDIO_MUTE_BACKGROUND") },
    Start {
        key: "audio_speakers",
        store: Store::Menu,
        values: &[("auto", "menu.choice.auto"), ("stereo", "look.audio.stereo"), ("5.1", "5.1"), ("7.1", "7.1")],
        first: Some("LARP_AUDIO_SPEAKERS"),
    },
    Start {
        key: "audio_latency",
        store: Store::Menu,
        values: &[("auto", "menu.choice.auto"), ("low", "look.audio.latency.low"), ("safe", "look.audio.latency.safe")],
        first: Some("LARP_AUDIO_LATENCY"),
    },
    Start {
        key: "audio_cores",
        store: Store::Menu,
        values: &[("fast", "look.audio.cores.fast"), ("primary", "look.audio.cores.primary"), ("all", "look.audio.cores.all")],
        first: Some("LARP_AUDIO_CORES"),
    },
    Start { key: "audio_realtime", store: Store::Menu, values: OFF_ON, first: Some("LARP_AUDIO_REALTIME") },
    // Darner's Controls rows (its F1 menu): MOUSE CAPTURE, DIRECT MOUSE AIM,
    // MAP KEY SPEED (live), ENGLISH KEYBOARD, OTHER CONTROLLERS and STADIA
    // CONTROLLER. `darner run` hands each to the next start as its variable.
    Start { key: "mouse_capture", store: Store::Menu, values: ON_OFF, first: Some("LARP_MOUSE_CAPTURE") },
    Start { key: "menu_mouse", store: Store::Menu, values: ON_OFF, first: Some("LARP_MENU_MOUSE") },
    // F1 as a box in the middle, or a column down the left edge (anth_iv, 12-17).
    Start { key: "menu_layout", store: Store::Menu, values: &[("middle", "look.menu_layout.middle"), ("left", "look.menu_layout.left"), ("right", "look.menu_layout.right")], first: Some("LARP_MENU_LAYOUT") },
    Start { key: "menu_graphs", store: Store::Menu, values: ON_OFF, first: Some("LARP_MENU_GRAPHS") },
    Start { key: "bindings_only", store: Store::Menu, values: OFF_ON, first: Some("LARP_BINDINGS_ONLY") },
    Start { key: "wheel_hold", store: Store::Menu, values: OFF_ON, first: Some("LARP_WHEEL_HOLD") },
    Start { key: "wheel_sensitivity", store: Store::Menu,
        values: &[("0.008", "0.008"), ("0.004", "0.004"), ("0.012", "0.012"), ("0.016", "0.016"), ("0.024", "0.024")],
        first: Some("LARP_WHEEL_SENS") },
    Start { key: "map_drag_sensitivity", store: Store::Menu,
        values: &[("2.5", "2.5"), ("0.5", "0.5"), ("1", "1"), ("5", "5"), ("10", "10")],
        first: Some("LARP_MAP_DRAG_SENS") },
    Start { key: "native_mouse", store: Store::Menu, values: ON_OFF, first: Some("LARP_NATIVE_MOUSE") },
    Start { key: "map_key_speed", store: Store::Menu, values: MAP_KEY_SPEEDS, first: Some("LARP_KEY_STICK_MENU") },
    Start { key: "english_keyboard", store: Store::Menu, values: OFF_ON, first: Some("LARP_IME_ENGLISH") },
    Start { key: "game_keyboard", store: Store::Menu, values: ON_OFF, first: Some("LARP_GAME_KEYBOARD") },
    Start { key: "generic_pads", store: Store::Menu, values: ON_OFF, first: Some("LARP_GENERIC_PADS") },
    Start { key: "hid_pads", store: Store::Menu, values: ON_OFF, first: Some("LARP_HID_PADS") },
    // Darner's Picture rows (`super::picture`).
    Start { key: "picture_preset", store: Store::Menu, values: PICTURE_PRESETS, first: None },
    Start {
        key: "aspect_ratio",
        store: Store::Menu,
        values: &[
            ("16:9", "16:9"),
            ("16:10", "16:10 (2304 × 1440)"),
            ("21:9", "21:9 (3440 × 1440)"),
            ("32:9", "32:9 (5120 × 1440)"),
            ("4:3", "4:3 (1920 × 1440)"),
        ],
        first: Some("LARP_ASPECT"),
    },
    // Supersampling (`crate::panels::f1::base::core::supersample`): the title's output at the Resolution times the
    // factor, filtered down to the window at the present.
    Start {
        key: "supersampling",
        store: Store::Menu,
        values: &[("0", "menu.choice.off"), ("1.25", "1.25x"), ("1.5", "1.5x"), ("2", "2x")],
        first: Some("LARP_SUPERSAMPLING"),
    },
    Start {
        key: "adapter",
        store: Store::Menu,
        values: &[
            ("", "menu.choice.auto"),
            ("#1", "look.start.adapter.card1"),
            ("#2", "look.start.adapter.card2"),
            ("#3", "look.start.adapter.card3"),
            ("#4", "look.start.adapter.card4"),
        ],
        first: Some("LARP_ADAPTER"),
    },
    Start {
        key: "sharpener",
        store: Store::Menu,
        values: &[("rcas", "RCAS"), ("cas", "CAS")],
        first: Some("LARP_SHARPENER"),
    },
    Start { key: "mip_bias", store: Store::Menu, values: MIP_BIASES, first: Some("LARP_MIP_BIAS") },
    Start {
        key: "aniso",
        store: Store::Menu,
        // (The first is what this renderer does by itself.)
        values: &[("16", "16x"), ("8", "8x"), ("4", "4x"), ("2", "2x"), ("0", "menu.choice.off")],
        first: Some("LARP_ANISO"),
    },
    // Darner's Screen effects rows (`darner_loader::title_patch`, `darner_loader::weather`,
    // `darner_shader::emit` postfx).
    Start { key: "vignette", store: Store::Menu, values: EFFECT, first: Some("LARP_NO_VIGNETTE") },
    Start { key: "aim_vignette", store: Store::Menu, values: EFFECT, first: Some("LARP_NO_AIM_VIGNETTE") },
    Start {
        key: "darkening_strength",
        store: Store::Menu,
        // Follow the exact percentage saved by the F10 slider while retaining the translated reset label.
        values: &const {
            let choices = larp_game::settings::DARKENING;
            let mut values = [("custom", "look.start.darkening_strength.custom"); larp_game::settings::DARKENING.len()];
            let mut i = 1;
            while i < choices.len() {
                values[i] = (choices[i].text, choices[i].text);
                i += 1;
            }
            values
        },
        first: Some("LARP_DARKENING_STRENGTH"),
    },
    Start { key: "screen_gradient", store: Store::Menu, values: EFFECT, first: Some("LARP_NO_SCREEN_GRADIENT") },
    Start { key: "screen_overlay", store: Store::Menu, values: EFFECT, first: Some("LARP_NO_SCREEN_OVERLAY") },
    Start { key: "lens_flare", store: Store::Menu, values: EFFECT, first: Some("LARP_NO_LENS_FLARE") },
    Start { key: "depth_of_field", store: Store::Menu, values: DEPTH_OF_FIELD, first: Some("LARP_NO_DOF") },
    // Shown by default, unlike the rows above: off (`LARP_NO_HEAT_HAZE=1`) leaves out the
    // shimmer alone, where the Lighting tab's `leave_out` also skips the heap defrag.
    Start { key: "heat_haze", store: Store::Menu, values: ON_OFF, first: Some("LARP_NO_HEAT_HAZE") },
    Start { key: "fog_filter", store: Store::Menu, values: OFF_ON, first: Some("LARP_FOG_FILTER") },
    Start { key: "path_tracing", store: Store::Menu, values: &[("off", "menu.choice.off"), ("lite", "Lite"), ("full", "Full")], first: Some("LARP_PT_LITE") },
    Start { key: "standalone_rtao", store: Store::Menu, values: OFF_ON, first: Some("LARP_STANDALONE_RTAO") },
    // VIPT by noasden, GPL-3.0-or-later. No variable stands for these.
    Start { key: "vipt", store: Store::Menu, values: OFF_ON, first: None },
    Start { key: "vipt_profile", store: Store::Menu, values: &[("normal", "Normal"), ("light", "Light"), ("high", "High"), ("max", "Max")], first: None },
    Start { key: "vipt_split", store: Store::Menu, values: OFF_ON, first: None },
    // DLSS Ray Reconstruction (`LARP_RR=1`): off by default. Forced, it also stays where memory is short.
    Start {
        key: "ray_reconstruction",
        store: Store::Menu,
        values: &[("0", "menu.choice.off"), ("1", "menu.choice.on"), (larp_game::settings::RR_FORCE, "look.start.ray_reconstruction.force")],
        first: Some("LARP_RR"),
    },
    // Native accepts the Classic LARP_RR_PRESET when its own override is absent.
    Start {
        key: "rr_preset",
        store: Store::Menu,
        values: &[("auto", "Auto (D)"), ("f", "F"), ("e", "E"), ("d", "D")],
        first: Some("LARP_DLSS_RR_PRESET"),
    },
    Start {
        key: "weather",
        store: Store::Menu,
        values: &[("game", "look.start.weather.game"), ("rain", "look.start.weather.rain"), ("classic", "look.start.weather.varied")],
        first: Some("LARP_WEATHER"),
    },
    Start {
        key: "graphics_preset",
        store: Store::Menu,
        values: &[
            ("performance", "menu.choice.performance"),
            ("restore", "look.preset.performance.restore"),
        ],
        first: None,
    },
    // Darner's F1 > Advanced (for tests), in its order; `super::advanced` says
    // which work in this build and which wait for their feature (dimmed).
    // The add-ons the player owns on their console (`xstore`): off by default.
    Start { key: "dlc_owned", store: Store::Menu, values: OFF_ON, first: Some("LARP_DLC_OWNED") },
    Start { key: "early_depth", store: Store::Menu, values: ON_OFF, first: Some("LARP_EARLY_DEPTH") },
    Start { key: "relay", store: Store::Menu, values: STAGES, first: Some("LARP_RELAY") },
    Start { key: "card_steps", store: Store::Menu, values: STAGES, first: Some("LARP_CARD_STEPS") },
    Start { key: "placed_fills", store: Store::Menu, values: OFF_ON, first: Some("LARP_PLACED_FILLS") },
    Start { key: "narrow_barriers", store: Store::Menu, values: OFF_ON, first: Some("LARP_NARROW_BARRIERS") },
    Start { key: "indirect_batch", store: Store::Menu, values: STAGES, first: Some("LARP_INDIRECT_BATCH") },
    // The base's card copies start at 1 MiB: its default stays (Darner's launcher sets 64).
    Start { key: "card_buffers_min_kb", store: Store::Menu, values: &[("1024", "1024"), ("64", "64")], first: Some("LARP_CARD_BUFFERS_MIN_KB") },
    Start {
        key: "port_constants",
        store: Store::Menu,
        values: &[("", "menu.choice.auto"), ("0", "menu.choice.off"), ("1", "menu.choice.on")],
        first: Some("LARP_PORT_CONSTANTS"),
    },
    Start { key: "thin", store: Store::Menu, values: ON_OFF, first: Some("LARP_THIN") },
    Start { key: "join_parts", store: Store::Menu, values: &[("8", "8"), ("1", "look.advanced.join_parts_off")], first: Some("LARP_JOIN_PARTS") },
    Start { key: "async_submit", store: Store::Menu, values: OFF_ON, first: Some("LARP_ASYNC_SUBMIT") },
    // The base's added recording threads: its default (the most the build allows) stays.
    Start {
        key: "recording_threads",
        store: Store::Menu,
        values: &[("", "look.advanced.threads_most"), ("title", "look.advanced.threads_title"), ("6", "6"), ("7", "7"), ("8", "8")],
        first: Some("LARP_RECORDING_THREADS"),
    },
    Start { key: "bake_flush_narrow", store: Store::Menu, values: ON_OFF, first: Some("LARP_BAKE_FLUSH_NARROW") },
    Start { key: "rain_range", store: Store::Menu, values: ON_OFF, first: Some("LARP_RAIN_RANGE") },
    Start { key: "record_guard", store: Store::Menu, values: ON_OFF, first: Some("LARP_RECORD_GUARD") },
    Start { key: "skip_title_asserts", store: Store::Menu, values: OFF_ON, first: Some("LARP_SKIP_TITLE_ASSERTS") },
];

/// Darner's rows whose feature this build does not have yet: shown dimmed,
/// not changed, with the note (a message key) that says why. PARITY.md
/// lists them.
pub(super) const NOT_IN_BUILD: &[(&str, &str)] = &[
    ("inplace_view", "look.start.inplace_view.missing"),
    ("soft_views", "look.start.soft_views.missing"),
    ("texture_pass_budget", "look.start.texture_pass_budget.missing"),
];

/// The note of a row [`NOT_IN_BUILD`] holds.
pub(super) fn not_in_build(key: &str) -> Option<&'static str> {
    NOT_IN_BUILD.iter().find(|(k, _)| *k == key).map(|(_, note)| *note)
}

pub(super) fn start(key: &str) -> Option<usize> {
    STARTS.iter().position(|s| s.key == key)
}

/// A value's name as shown.
pub(super) fn name(text: &'static str) -> &'static str {
    crate::panels::f1::base::core::i18n::lookup(text).unwrap_or(text)
}

/// A row of the menu's own file as `darner run`'s tests see it.
// (Darner's tests of its start go through them; `base::begin` has that part here.)
#[allow(dead_code)]
pub struct StartRow {
    pub key: &'static str,
    /// The values the menu can keep: every one but the row's default.
    pub kept: Vec<&'static str>,
    pub default: &'static str,
}

/// The rows of the menu's own file that set a variable at the start and can be changed in
/// this build: `darner run` must hand on every value of `kept`, or the row shows a choice
/// the run does not make (its tests go through them).
// (As [`StartRow`].)
#[allow(dead_code)]
pub fn start_rows() -> Vec<StartRow> {
    STARTS
        .iter()
        .enumerate()
        .filter(|(i, o)| {
            o.store == Store::Menu
                && o.first.is_some()
                && !super::advanced::waiting(*i)
                && not_in_build(o.key).is_none()
                && !super::lighting::locked(o.key)
        })
        .map(|(_, o)| {
            let default = o.values[default_of(o)].0;
            StartRow { key: o.key, kept: o.values.iter().map(|(v, _)| *v).filter(|v| *v != default).collect(), default }
        })
        .collect()
}

/// The index of a start option's value as kept (0, the default, when not kept).
pub(super) fn current(s: &State, i: usize) -> usize {
    if STARTS[i].key == "graphics_preset" {
        return usize::from(performance_backup_available(s));
    }
    let o = &STARTS[i];
    if o.key == "panel_shown" {
        // (What shows now: F9 changes it too.)
        return crate::panels::f1::base::gpu::overlay::perf::size() as usize;
    }
    if o.key.starts_with("gyro_") { return gyro_current(o.key, o.values); }
    if let Some(now) = ours::now(o.key, o.values) {
        return now;
    }
    if let Some(now) = super::base::at_once::now(o.key) {
        // (A key changes one of them too.)
        return o.values.iter().position(|(v, _)| *v == now).unwrap_or(0);
    }
    if o.key == "ray_tracing" && menu::value(s, o.key).is_none() {
        // Kept nothing: the card's default is what runs (off on AMD RX 6000 and on
        // 8 GB cards), so the row shows that and not "hardware".
        let run = if crate::panels::f1::base::gpu::ray_tracing_off() { "off" } else { "hardware" };
        return o.values.iter().position(|(v, _)| *v == run).unwrap_or(0);
    }
    let kept = match o.store {
        Store::Menu => menu::value(s, o.key),
        Store::Controls => match o.key {
            "sensitivity" => {
                let current = mouse::look_sensitivity();
                return o.values.iter().enumerate().min_by(|(_, a), (_, b)| {
                    let distance = |v: &str| (current - v.parse::<f32>().unwrap_or(1.0)).abs();
                    distance(a.0).total_cmp(&distance(b.0))
                }).map_or(0, |(idx, _)| idx);
            }
            "invert_y" => return usize::from(mouse::look_invert_y()),
            "lt_strength" | "rt_strength" | "strength_step" => return nearest(o, strength_now(o.key)),
            key if key.starts_with("vibration_") || key == "trigger_vibration_strength" => {
                return vibration_now(o, key);
            }
            "wheel_invert" => return usize::from(mouse::wheel_invert()),
            "mouse_linear_look" => return usize::from(!mouse::linear_look()),
            "lmb_melee" => Some(mouse::lmb_melee().ini_value().to_owned()),
            "vehicle_auto_center" => Some(mouse::auto_center_text(mouse::vehicle_auto_center_mode()).to_owned()),
            _ => None,
        },
    };
    kept.and_then(|k| o.values.iter().position(|(v, _)| *v == k)).unwrap_or_else(|| default_of(o))
}

/// What a KEY PRESS STRENGTH row has now (percent).
fn strength_now(key: &str) -> f32 {
    use crate::panels::f1::base::modules::gameinput::strength;
    let _ = mouse::look_sensitivity(); // reads controls.ini the first time
    match key {
        "lt_strength" => strength::lt(),
        "rt_strength" => strength::rt(),
        _ => strength::step(),
    }
}

/// The value a VIBRATION row has now.
fn vibration_now(o: &Start, key: &str) -> usize {
    use crate::panels::f1::base::modules::gameinput::vibration;
    let _ = mouse::look_sensitivity(); // reads controls.ini the first time
    match vibration::source_of(key) {
        Some(source) => usize::from(!vibration::on(source)),
        None if key == vibration::TRIGGER_KEY => nearest(o, vibration::trigger_strength()),
        None => nearest(o, vibration::strength()),
    }
}

/// The value of `o` nearest to `now` (a number).
fn nearest(o: &Start, now: f32) -> usize {
    o.values
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let distance = |v: &str| (now - v.parse::<f32>().unwrap_or(f32::MAX)).abs();
            distance(a.0).total_cmp(&distance(b.0))
        })
        .map_or(0, |(i, _)| i)
}

/// The value an option has when the file has none: the first, but for the panels' size, whose
/// default (100 %) is in the middle so that smaller sizes come before it.
fn default_of(o: &Start) -> usize {
    match o.key { "gyro_sensitivity_x" | "gyro_sensitivity_y" => 20, "gyro_tightening" => 9, "panel_scale" => o.values.iter().position(|(v, _)| *v == "100").unwrap_or(0), _ => 0 }
}

/// Whether what goes first (the environment, the command line) fixes the option.
pub(super) fn fixed(i: usize) -> bool {
    if ours::is(STARTS[i].key) {
        return ours::fixed(STARTS[i].key);
    }
    if STARTS[i].store == Store::Controls {
        // These environment values supply defaults. The controls file wins.
        return false;
    }
    match super::base::at_once::variable(STARTS[i].key).or(STARTS[i].first).map(crate::settings::variable) {
        Some(first) if first.starts_with("--") => std::env::args().any(|a| a == first || a.starts_with(&format!("{first}="))),
        // Set by the user, or because of the Controls choice (a DualSense picked
        // fixes its pads and prompts), not from the menu's own row.
        Some(var) => std::env::var_os(var).is_some_and(|v| !v.is_empty()) && (!by_menu(var) || follows_var(var)),
        None => false,
    }
}

/// The index of the value row `i` shows: while its variable fixes it
/// ([`fixed`]), the variable's value when the row offers it, so that a
/// launcher's `LARP_RR=1` reads On whatever the menu's file keeps (it
/// read Off, the file's value, dimmed); else the kept value
/// (`super::picture::current`).
pub(super) fn shown(s: &State, i: usize) -> usize {
    let kept = super::picture::current(s, i);
    let o = &STARTS[i];
    let var = o.first.filter(|first| !first.starts_with("--") && !ours::is(o.key));
    let value = var.filter(|_| fixed(i)).and_then(|var| std::env::var(crate::settings::variable(var)).ok());
    shown_of(o, value.as_deref(), kept)
}

/// [`shown`] of the variable's `value` (`None` when the row is not fixed by
/// one) and the row's `kept` value: the value is first read the way the
/// feature reads it ([`token_of`]); one that means no choice the row offers
/// leaves the kept one.
fn shown_of(o: &Start, value: Option<&str>, kept: usize) -> usize {
    value
        .and_then(|value| token_of(o, value))
        .and_then(|token| o.values.iter().position(|(v, _)| *v == token))
        .unwrap_or(kept)
}

#[test]
fn rr_row_shows_explicit_f_and_distinguishes_it_from_auto() {
    let row = &STARTS[start("rr_preset").unwrap()];
    assert_eq!(row.first, Some("LARP_DLSS_RR_PRESET"));
    for (value, token) in [("0", "auto"), ("D", "d"), ("5", "e"), (" F ", "f"), ("6", "f")] {
        assert_eq!(row.values[shown_of(row, Some(value), usize::MAX)].0, token);
        // The Classic name for it means the same.
        let classic = Start { first: Some("LARP_RR_PRESET"), ..*row };
        assert_eq!(row.values[shown_of(&classic, Some(value), usize::MAX)].0, token);
    }
    assert_eq!(row.values.iter().map(|v| v.0).collect::<Vec<_>>(), ["auto", "f", "e", "d"]);
    // The row names the model that Auto takes. (It said E for long after Auto was D, so players picked E to have what Auto has.)
    assert_eq!(row.values[0].1, format!("Auto ({})", crate::render::dlss::auto_rays_letter()));
}

/// The row token a launcher's `value` for the row's variable means.
///
/// Why not compare the text: several variables are read in ways the row's
/// tokens do not spell. The screen effect switches are `LARP_NO_...`, so
/// `1` leaves the effect out (the row's Off) and the readers (`darner_shader`
/// postfx, `darner` picture) take nothing else as `1`, not even ` 1 `. The
/// others go through their own readers, so a spelling the run takes shows
/// the choice the run makes. `None` when it means no row the menu offers.
fn token_of(o: &Start, value: &str) -> Option<String> {
    const NO_SWITCHES: &[&str] = &[
        "LARP_NO_VIGNETTE",
        "LARP_NO_AIM_VIGNETTE",
        "LARP_NO_SCREEN_GRADIENT",
        "LARP_NO_SCREEN_OVERLAY",
        "LARP_NO_LENS_FLARE",
        "LARP_NO_DOF",
        "LARP_NO_HEAT_HAZE",
    ];
    let var = o.first?;
    if NO_SWITCHES.contains(&var) {
        return Some(if value == "1" { "0" } else { "1" }.to_owned());
    }
    let v = value.trim();
    match var {
        "LARP_DLSS_PRESET" => Some(crate::panels::f1::base::gpu::dlss::preset_label(v).to_ascii_lowercase()),
        // NGX's default (0) is the row's Auto; an unknown preset also asks the default.
        "LARP_DLSS_RR_PRESET" | "LARP_RR_PRESET" => match crate::panels::f1::base::gpu::dlss::rr_preset_of(Some(v)).unwrap_or(0) {
            0 => Some("auto".to_owned()),
            4 => Some("d".to_owned()),
            5 => Some("e".to_owned()),
            6 => Some("f".to_owned()),
            _ => None,
        },
        // The variable's words (`crate::panels::f1::base::gpu::slfg`) as the row's.
        "LARP_FG_BACKEND" => match v.to_ascii_lowercase().as_str() {
            "ngx" | "tequila" => Some("tequila".to_owned()),
            "streamline" | "sl" => Some("streamline".to_owned()),
            _ => None,
        },
        "LARP_ADAPTER" => adapter_token(crate::panels::f1::base::gpu::adapter::cards(), v, crate::panels::f1::base::gpu::adapter::active_name()),
        "LARP_SUPERSAMPLING" => {
            if crate::panels::f1::base::core::supersample::is_off(v) {
                return Some("0".to_owned());
            }
            let f = crate::panels::f1::base::core::supersample::factor_of(v)?;
            o.values.iter().find(|(t, _)| t.parse::<f32>().ok() == Some(f)).map(|(t, _)| (*t).to_owned())
        }
        _ => Some(v.to_owned()),
    }
}

/// The host orders matching cards by GPU preference and may fall back on device
/// creation failure, while F1 numbers cards in enumeration order.
fn adapter_token(cards: &[String], requested: &str, active: Option<&str>) -> Option<String> {
    let card = match active {
        Some(active) => cards.iter().position(|name| name.eq_ignore_ascii_case(active.trim())),
        None => cards.iter().position(|name| crate::panels::f1::base::gpu::adapter::matches(name, requested)),
    };
    card.map(|n| format!("#{}", n + 1))
}

/// Whether a start option's variable, of the value `value`, chooses for it:
/// set and not blank (cmd keeps the space of `set LARP_CONTROLS= && ...`).
// (Darner's start asks it; `base::begin` looks for itself here.)
#[allow(dead_code)]
pub fn env_chooses(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| !v.to_string_lossy().trim().is_empty())
}

/// The variables `darner run` set from the menu's file (not fixed by the user).
static SET_BY_MENU: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// Notes that `var` was set from the menu's file at the start.
pub fn set_by_menu(var: &'static str) {
    SET_BY_MENU.lock().unwrap_or_else(|e| e.into_inner()).push(var);
}

/// The variables `darner run` set because of the Controls choice (a DualSense picked:
/// PlayStation prompts), not by the user.
static SET_BY_CONTROLLER: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// Notes that `var` follows the Controls choice.
pub fn set_by_controller(var: &'static str) {
    SET_BY_CONTROLLER.lock().unwrap_or_else(|e| e.into_inner()).push(var);
}

/// All variables that come from the menu's rows, not from the player.
pub(crate) fn set_by_rows() -> Vec<&'static str> {
    let of = |all: &Mutex<Vec<&'static str>>| all.lock().unwrap_or_else(|e| e.into_inner()).clone();
    [of(&SET_BY_MENU), of(&SET_BY_CONTROLLER)].concat()
}

/// Whether `var` was set from the menu (its file at the start, or a row since),
/// not by the user.
pub fn by_menu(var: &str) -> bool {
    SET_BY_MENU.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|v| *v == var)
}

/// Rows whose feature reads its variable again when F1 sets it
/// (`crate::panels::f1::base::core::live`): they change at once ([`set_live_row`]).
pub(super) const LIVE_ROWS: &[&str] = &[
    "menu_layout",
    "menu_graphs",
    "mouse_capture",
    "menu_mouse",
    "bindings_only",
    "wheel_hold",
    "wheel_sensitivity",
    "map_drag_invert",
    "map_drag_sensitivity",
    "native_mouse",
    "english_keyboard",
    "game_keyboard",
    // Display and info, audio, Memory: read per frame, per present or per poll.
    "stretch",
    "pause_bars",
    "cutscene_bars",
    "cutscene_gate",
    "pace",
    "screenshot_folder",
    "pause_idle",
    "skip_start",
    "keep_awake",
    "dark_title",
    "dsp_gain",
    "audio_device",
    "audio_volume",
    "audio_mute_background",
    "audio_speakers",
    "audio_latency",
    "hdr_paper_white",
    "vipt",
    "vipt_profile",
    "vipt_split",
];

/// Whether row `key` changes at once (see [`LIVE_ROWS`]); the trigger row only
/// once its hooks are in.
pub(super) fn live_row(key: &str) -> bool {
    if super::base::at_once::is(key) {
        return !super::base::at_once::of_the_mouse(key);
    }
    LIVE_ROWS.contains(&key)
}

/// The variable's value for row `o` at its value `to`, as `darner run` sets it
/// at the start: none for the row's default (the feature's own default).
fn live_value(o: &Start, to: usize) -> Option<&'static str> {
    let value = o.values[to].0;
    (to != default_of(o) && !value.is_empty()).then_some(value)
}

/// Sets `var` from the menu at once (`crate::panels::f1::base::core::live`).
fn set_live_var(var: &'static str, value: Option<&str>) {
    crate::panels::f1::base::core::live::set(var, value);
    if !by_menu(var) {
        set_by_menu(var);
    }
}

/// Row `o` (one of [`LIVE_ROWS`], not fixed by the user's variable) set to its
/// value `to`: its variable at once, and what follows it.
fn set_live_row(s: &State, o: &Start, to: usize) {
    let Some(var) = o.first else { return };
    set_live_var(var, live_value(o, to));
    match o.key {
        "controls" => {
            // A DualSense picked shows PlayStation prompts and reads the
            // PlayStation pads; another choice gives both rows back to the
            // menu. Variables the user set stay as they are.
            let dualsense = o.values[to].0 == "dualsense";
            for (row, forced) in [("dualsense", "1"), ("prompts", "playstation")] {
                let Some(r) = start(row) else { continue };
                let var = STARTS[r].first.unwrap_or_default();
                let user_set = std::env::var_os(var).is_some() && !by_menu(var) && !follows_var(var);
                if user_set {
                    continue;
                }
                if dualsense {
                    crate::panels::f1::base::core::live::set(var, Some(forced));
                    if !follows_var(var) {
                        set_by_controller(var);
                    }
                } else {
                    SET_BY_CONTROLLER.lock().unwrap_or_else(|e| e.into_inner()).retain(|v| *v != var);
                    set_live_var(var, live_value(&STARTS[r], current(s, r)));
                }
            }
            crate::panels::f1::base::modules::gameinput::mouse::controls_changed();
            crate::panels::f1::base::modules::gameinput::dualsense_settings_changed();
        }
        "dualsense" | "ds_triggers" => {
            crate::panels::f1::base::modules::gameinput::dualsense_settings_changed();
        }
        "english_keyboard" => crate::panels::f1::base::modules::ime::changed(),
        "keep_awake" => crate::panels::f1::base::awake::set_live(),
        #[cfg(windows)]
        "dark_title" => crate::panels::f1::base::modules::theme::reapply(),
        _ => {}
    }
}

/// Whether `var` was set because of the Controls choice.
fn follows_var(var: &str) -> bool {
    SET_BY_CONTROLLER.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|v| *v == var)
}

/// Whether row `i` is fixed because of the Controls choice ([`set_by_controller`]).
pub(super) fn follows_controller(i: usize) -> bool {
    STARTS[i].first.is_some_and(|v| SET_BY_CONTROLLER.lock().unwrap_or_else(|e| e.into_inner()).contains(&v))
}

/// A start option set to its value `to` and kept.
pub(super) fn set(s: &mut State, i: usize, to: usize) {
    let o = &STARTS[i];
    let value = o.values[to].0;
    if o.key.starts_with("gyro_") { set_gyro(s, o.key, value, to); return; }
    if o.key == "panel_shown" {
        // At once and not kept: the panel at the start is `perf_overlay`'s.
        crate::panels::f1::base::gpu::overlay::perf::set_size(crate::panels::f1::base::gpu::overlay::perf::Size::of(to as u32));
        tracing::info!("settings       menu: panel_shown -> {}", name(o.values[to].1));
        return;
    }
    if let Some(went) = ours::set(o.key, value) {
        if let Err(why) = went {
            tracing::warn!("menu: {}: {why}", o.key);
            s.menu.note = Some(name(why.leak()).to_owned());
        }
        return;
    }
    match o.store {
        // Ray tracing keeps every pick, its first one too: where it keeps none the card's
        // default runs, which is off on AMD RX 6000 and on 8 GB cards, so "hardware"
        // picked there was lost at the next start.
        Store::Menu => menu::set_value(
            s,
            o.key,
            ((to != default_of(o) || o.key == "ray_tracing") && !value.is_empty()).then_some(value),
        ),
        Store::Controls => {
            let saved = match o.key {
                "sensitivity" => mouse::set_sensitivity(value.parse().unwrap_or(1.0)),
                "invert_y" => mouse::set_invert_y(value == "1"),
                "wheel_invert" => mouse::set_wheel_invert(value == "1"),
                "mouse_linear_look" => mouse::set_linear_look(value == "1"),
                "lt_strength" | "rt_strength" | "strength_step" => mouse::set_strength_option(o.key, value.parse().unwrap_or(100.0)),
                key if key.starts_with("vibration_") || key == "trigger_vibration_strength" => {
                    mouse::set_vibration_option(key, value)
                }
                "lmb_melee" => mouse::set_lmb_melee(mouse::LmbMelee::parse(value).unwrap_or_default()),
                "vehicle_auto_center" => mouse::set_vehicle_auto_center_mode(
                    mouse::AutoCenterMode::parse(value).unwrap_or(mouse::AutoCenterMode::On)),
                _ => return,
            };
            if let Err(e) = saved {
                tracing::info!("settings       menu: controls.ini not written ({e})");
            }
            return;
        }
    }
    // Darner 772a180 (GPL-3.0-or-later). Only a new explicit menu choice retries a failed first picture.
    if o.key == "fg_backend" && value == "streamline" {
        crate::render::streamline::picked();
    }
    if super::base::at_once::set(o.key, value) {
        tracing::info!("settings       menu: {} -> {}", o.key, name(o.values[to].1));
        return;
    }
    if super::lighting::set_live(o.key, value) {
        tracing::info!("settings       menu: {} -> {}", o.key, name(o.values[to].1));
        return;
    }
    if o.key.starts_with("panel_") {
        // At once: the panels read it at their next painting.
        crate::panels::f1::base::gpu::overlay::panels::set(o.key, value);
        tracing::info!("settings       menu: {} -> {}", o.key, name(o.values[to].1));
        return;
    }
    if let Some(var) = o.key.strip_prefix("stats_").and_then(|_| o.first) {
        // At once, as in Darner: the panel reads its `LARP_PANEL_*` switches
        // each time it is drawn.
        // SAFETY: the panel reads them through `std::env`, which holds the same
        // lock as this write; nothing outside Rust reads these variables.
        unsafe {
            if value.is_empty() {
                std::env::remove_var(var);
            } else {
                std::env::set_var(var, value);
            }
        }
        set_by_menu(var);
        tracing::info!("settings       menu: {} -> {}", o.key, name(o.values[to].1));
        return;
    }
    if o.key == "fps_line" || o.key == "what_limits_fps" {
        // At once, as in Darner (F2 toggles the advisor too).
        let on = value == "1";
        if o.key == "fps_line" {
            crate::panels::f1::base::gpu::overlay::display::set_fps_line(on);
        } else {
            crate::panels::f1::base::gpu::overlay::display::set_advisor(on);
        }
        tracing::info!("settings       menu: {} -> {}", o.key, name(o.values[to].1));
        return;
    }
    if o.key == "display_mode" {
        // Also at once, as Alt+Enter does.
        let now = crate::panels::f1::base::gpu::set_borderless(value == "borderless");
        tracing::info!("settings       menu: display_mode -> {}{}", name(o.values[to].1), if now { "" } else { " at the next start" });
        return;
    }
    if o.key == "perf_overlay" {
        // At once, as PANEL SHOWN and F9 do, and kept for the next start.
        crate::panels::f1::base::gpu::overlay::perf::set_size(crate::panels::f1::base::gpu::overlay::perf::Size::of(to as u32));
        tracing::info!("settings       menu: perf_overlay -> {}", name(o.values[to].1));
        return;
    }
    if o.key == "cutscene_bars" {
        // (The part keeps nothing but what is drawn now; the menu's file is read at the start.)
        crate::engine::cutscene_bars::show(value == "1");
        return;
    }
    if live_row(o.key) {
        set_live_row(s, o, to);
        tracing::info!("settings       menu: {} -> {}", o.key, name(o.values[to].1));
        return;
    }
    if o.key == "ds_trigger_strength" {
        crate::panels::f1::base::modules::gameinput::set_dualsense_trigger_intensity(value);
        tracing::info!("settings       menu: ds_trigger_strength -> {}", name(o.values[to].1));
        return;
    }
    if let Some(right) = match o.key {
        "ds_trigger_strength_left" => Some(false),
        "ds_trigger_strength_right" => Some(true),
        _ => None,
    } {
        crate::panels::f1::base::modules::gameinput::set_dualsense_trigger_side_intensity(right, value);
        tracing::info!("settings       menu: {} -> {}", o.key, name(o.values[to].1));
        return;
    }
    if o.key == "ds_lightbar" {
        crate::panels::f1::base::modules::gameinput::set_dualsense_lightbar((value != "dynamic").then_some(value));
        tracing::info!("settings       menu: ds_lightbar -> {}", name(o.values[to].1));
        return;
    }
    if o.key == "ds_haptics" {
        let now = crate::panels::f1::base::modules::gameinput::set_dualsense_haptics(value);
        tracing::info!(
            "settings       menu: ds_haptics -> {}{}",
            name(o.values[to].1),
            if now { "" } else { " at the next start" }
        );
        return;
    }
    if o.key == "map_key_speed" {
        // At once, as in Darner.
        crate::panels::f1::base::modules::gameinput::set_key_stick_menu(value);
        tracing::info!("settings       menu: map_key_speed -> {}", name(o.values[to].1));
        return;
    }
    if o.key == "haptics_gain" {
        // (By itself it follows what else the player has: only a choice of theirs is said.)
        if to != default_of(o)
            && let Ok(db) = value.parse::<f32>()
        {
            crate::panels::f1::base::modules::gameinput::set_dualsense_haptics_gain_db(db);
        }
        tracing::info!("settings       menu: haptics_gain -> {}", name(o.values[to].1));
        return;
    }
    tracing::info!("settings       menu: {} at the next start -> {}", o.key, name(o.values[to].1));
}

/// Alt+Enter switched the window (`crate::system::window`): `display_mode` follows it, so that F1 and F10 show what is on the screen and the next start
/// opens in it. An environment variable that says the option goes first at the next start anyway: nothing is kept then.
pub(crate) fn alt_enter_switched(borderless: bool) {
    let _ = keep_window_mode(borderless);
}

/// The choice counts at once on the caller's thread; the file is written via `keep_later` on another thread, matching F7/F3 so rapid toggles never race.
fn keep_window_mode(borderless: bool) -> Option<std::thread::JoinHandle<()>> {
    const KEY: &str = "display_mode";
    let word = if borderless { "borderless" } else { "windowed" };
    let row = &STARTS[start(KEY)?];
    if ours::fixed(KEY) {
        tracing::info!("settings: Alt+Enter: {KEY} is not kept, the environment says it");
        return None;
    }
    // (No value: there are no settings.)
    if row.values.get(ours::now(KEY, row.values)?)?.0 == word {
        return None;
    }
    match settings::choose_later(KEY, word) {
        Ok(handle) => {
            crate::panels::changed();
            handle
        }
        Err(why) => {
            tracing::warn!("settings: Alt+Enter: {KEY}: {why}");
            None
        }
    }
}

#[test]
fn alt_enter_is_kept_and_both_menus_show_it() {
    let _alone = settings::alone();
    let folder = std::env::temp_dir().join(format!("tequila-alt-enter-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("settings.ini");
    std::fs::write(&file, "[picture]\nhdr = off\n").unwrap();
    settings::load(file.clone());
    let row = &STARTS[start("display_mode").unwrap()];
    // F1's row and F10's option.
    let shown = || {
        let f10 = settings::shown().into_iter().find(|o| o.def.key == row.key).unwrap();
        (row.values[ours::now(row.key, row.values).unwrap()].0, f10.pick.map(|i| f10.def.choices[i].text))
    };
    let kept = || std::fs::read_to_string(&file).unwrap();
    assert_eq!(shown(), ("borderless", None));
    // It is so already: the file stays as the player has it.
    assert!(keep_window_mode(true).is_none() && !kept().contains("display_mode"));
    let first = keep_window_mode(false).unwrap();
    assert_eq!(shown(), ("windowed", Some("windowed")), "before the disk has it");
    first.join().unwrap();
    assert!(kept().contains("display_mode = windowed") && kept().contains("hdr = off"), "{}", kept());
    // Several in a row, while somebody else writes: the last one stands, in the menus and in the file.
    let busy = settings::hold_writes();
    let all: Vec<_> = [true, false, true].into_iter().filter_map(keep_window_mode).collect();
    assert_eq!((all.len(), shown()), (3, ("borderless", Some("borderless"))));
    drop(busy);
    all.into_iter().for_each(|one| one.join().unwrap());
    assert_eq!(shown(), ("borderless", Some("borderless")));
    assert!(kept().contains("display_mode = borderless") && !kept().contains("windowed"), "{}", kept());
    std::fs::remove_dir_all(&folder).unwrap();
}

const PERFORMANCE_SETTINGS: &[(&str, &str)] = &[
    ("upscaler_mode", "ultra performance"),
    ("texture_detail", "2 levels down"),
];
const PERFORMANCE_BACKUP_MARKER: &str = "performance_preset_backup";

fn performance_backup_key(key: &str) -> String {
    format!("{PERFORMANCE_BACKUP_MARKER}_{key}")
}

pub(super) fn performance_backup_available(s: &State) -> bool {
    menu::value(s, PERFORMANCE_BACKUP_MARKER).as_deref() == Some("1")
}

/// Apply only the two graphics options with a documented, direct performance
/// trade-off. Save their previous values in menu_style.ini for later restore.
pub(super) fn apply_performance_preset(s: &mut State) {
    let had_backup = performance_backup_available(s);
    let targets: Vec<(usize, &str, super::Pick)> = PERFORMANCE_SETTINGS
        .iter()
        .filter_map(|&(key, value)| {
            let index = s.opts.iter().position(|o| o.def.key == key)?;
            let opt = &s.opts[index];
            if opt.env.is_some() {
                return None;
            }
            Some((index, key, super::parse(opt.def, value)?))
        })
        .collect();

    if targets.is_empty() {
        s.menu.note = Some(crate::panels::f1::base::core::i18n::text("look.preset.performance.fixed").to_owned());
        return;
    }

    if !had_backup {
        for &(index, key, _) in &targets {
            let opt = &s.opts[index];
            let previous = opt.wanted.map_or_else(
                || "default".to_owned(),
                |i| opt.def.choices[i].text.to_owned(),
            );
            menu::set_value(s, &performance_backup_key(key), Some(&previous));
        }
        menu::set_value(s, PERFORMANCE_BACKUP_MARKER, Some("1"));
    }

    for (index, _, value) in targets {
        menu::change(s, index, value);
    }
    s.menu.note = Some(crate::panels::f1::base::core::i18n::text("look.preset.performance.applied").to_owned());
}

/// Restore the exact values captured before the first preset application.
pub(super) fn restore_performance_preset(s: &mut State) {
    if !performance_backup_available(s) {
        s.menu.note = Some(crate::panels::f1::base::core::i18n::text("look.preset.performance.no_backup").to_owned());
        return;
    }

    let previous: Vec<(usize, super::Pick)> = PERFORMANCE_SETTINGS
        .iter()
        .filter_map(|&(key, _)| {
            let value = menu::value(s, &performance_backup_key(key))?;
            let index = s.opts.iter().position(|o| o.def.key == key)?;
            Some((index, super::parse(s.opts[index].def, &value)?))
        })
        .collect();

    for (index, value) in previous {
        menu::change(s, index, value);
    }
    for &(key, _) in PERFORMANCE_SETTINGS {
        menu::set_value(s, &performance_backup_key(key), None);
    }
    menu::set_value(s, PERFORMANCE_BACKUP_MARKER, None);
    s.menu.note = Some(crate::panels::f1::base::core::i18n::text("look.preset.performance.restored").to_owned());
}

pub(super) fn toggle_performance_preset(s: &mut State) {
    if performance_backup_available(s) {
        restore_performance_preset(s);
    } else {
        apply_performance_preset(s);
    }
}

// ---------------------------------------------------------------- restart

/// Starts darner again with the same command line and ends this run. The
/// variables `darner run` set from the menu's file are left out, so the new
/// run reads that file again. False if the new run could not be started.
pub(super) fn restart() -> bool {
    restart_then(None)
}

/// F1's PRELOAD SHADERS (Darner's Tools action): keeps the list of the
/// title's pipelines, ends this run and starts darner again with
/// [`crate::render::ANEW`] for that start alone, which looks for every shader
/// before the title. False if
/// the new run could not be started.
pub fn restart_to_preload() -> bool {
    restart_then(Some("look"))
}

/// F1's CLEAR SHADER CACHE (Darner's Tools action): ends this run and starts
/// darner again with [`crate::render::ANEW`] for that start alone, which
/// deletes the pipelines made so far before the title. False if the new run could not be started.
pub fn restart_to_clear_shaders() -> bool {
    restart_then(Some("clear"))
}

/// [`restart`], with `switch` as [`crate::render::ANEW`] for the new start. With a switch
/// the list of the title's pipelines and the blobs still queued are written
/// first, so that the new start's preload has every pipeline of this run.
fn restart_then(switch: Option<&str>) -> bool {
    restart_with(switch, None)
}

/// F1's benchmark (`crate::panels::f1::base::optimise`): ends this run and starts darner again as profile `id`
/// (`LARP_PROFILE`), the Benchmark profile or the player's own to go back to. False if the
/// new run could not be started.
pub(super) fn restart_as_profile(id: &str) -> bool {
    restart_full(None, None, Some(id))
}

/// [`restart_then`], and with `forget` that variable is not handed to the new start.
fn restart_with(switch: Option<&str>, forget: Option<&str>) -> bool {
    restart_full(switch, forget, None)
}

/// [`restart_with`], and with `profile` the new start plays as that profile.
fn restart_full(switch: Option<&str>, forget: Option<&str>, profile: Option<&str>) -> bool {
    let Ok(own) = std::env::current_exe() else { return false };
    // (This way to run the game stays the one: which it is, the launcher says.)
    let mut cmd = std::process::Command::new(own);
    cmd.args(std::env::args_os().skip(1));
    if let Some(forget) = forget {
        cmd.env_remove(forget);
    }
    // (The card this run was told to take: the menu may have another one now.)
    cmd.env_remove("LARP_PC_ADAPTER_LUID");
    for var in SET_BY_MENU.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        cmd.env_remove(var);
    }
    // Set because of the Controls choice (a DualSense: PlayStation prompts): the new start
    // decides again from the menu, so a changed Controls row is not overruled.
    for var in SET_BY_CONTROLLER.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        cmd.env_remove(var);
    }
    if let Some(profile) = profile {
        cmd.env("LARP_PROFILE", profile);
    }
    if let Some(switch) = switch {
        cmd.env(crate::render::ANEW, switch);
        crate::panels::f1::base::gpu::pipeline::save_pipeline_cache();
    }
    // The new process waits for this one to be gone, and this one ends without running exit
    // handlers beside the title's threads: `exit` crashed there on some PCs, leaving a crash
    // window and both games open.
    crate::panels::f1::base::modules::lifecycle::wait_for_us(&mut cmd);
    match cmd.spawn() {
        Ok(_) => {
            tracing::info!("settings       menu: restarting{}", switch.map(|s| format!(" (shaders: {s})")).unwrap_or_default());
            crate::panels::f1::base::modules::gameinput::shutdown();
            crate::panels::f1::base::gpu::flush_frame_csv_on_exit();
            crate::panels::f1::base::modules::lifecycle::end_for_restart()
        }
        Err(e) => {
            tracing::info!("settings       menu: restart not started ({e})");
            false
        }
    }
}

// ------------------------------------------------------------ shader heap

/// As the driver's profile had it at the start (MiB); none without NVIDIA's driver.
pub(super) fn heap() -> Option<Option<u32>> {
    crate::rows::shader_heap().map(Some)
}

/// The sizes `darner nv-profile` sets.
pub(super) const HEAPS: [u32; 2] = [1024, 2048];

/// The heap's size asked of `darner nv-profile` in this run, if any.
static ASKED: Mutex<Option<u32>> = Mutex::new(None);

pub(super) fn asked() -> Option<u32> {
    *ASKED.lock().unwrap_or_else(|e| e.into_inner())
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        hwnd: *mut std::ffi::c_void,
        verb: *const u16,
        file: *const u16,
        params: *const u16,
        dir: *const u16,
        show: i32,
    ) -> isize;
}

/// Runs `darner nv-profile --mb <mb>` as Administrator (Windows asks first)
/// for darner.exe and the title's executable. True if it was started.
pub(super) fn set_heap(mb: u32) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    // (The profile is this program's own, by its name.)
    let params = format!("nv-profile --mb {mb}");
    let wide = |t: &str| t.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (verb, file, params) = (wide("runas"), wide(&exe.to_string_lossy()), wide(&params));
    // SAFETY: zero-ended strings that live through the call; no window.
    let r = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), params.as_ptr(), std::ptr::null(), 0) };
    let started = r > 32;
    if started {
        *ASKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(mb);
    }
    tracing::info!("settings       menu: shader heap {mb} MiB {}", if started { "asked as Administrator" } else { "not asked (refused)" });
    started
}
