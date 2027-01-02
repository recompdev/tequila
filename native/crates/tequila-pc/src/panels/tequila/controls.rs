//! The menu's page "Controls": the mouse, the keyboard and what keys do (`crates/larp-hle/src/settings/menu.rs`, there from VODKA and
//! larp-more-better, GPL-3.0-or-later). All of it is kept in `bindings.ini` by [`tequila_input::mnk`].
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use tequila_input::{AutoCenterMode, mnk, strength, vibration};
use tequila_overlay::overlay::{Band, Panel, Tone};

use super::menu::*;
use crate::panels::f1::base::mouse;
use crate::settings::pad_menu;

const AIM: &[f32] = &[0.0004, 0.0006, 0.0008, 0.0010, 0.0012, 0.0015, 0.0018, 0.0022, 0.0026, 0.0030, 0.0040, 0.0050, 0.0060];
const STICK: &[f32] = &[0.045, 0.075, 0.100, 0.135, 0.175, 0.220, 0.280, 0.350];
const CENTER: [AutoCenterMode; 3] = [AutoCenterMode::Off, AutoCenterMode::Auto, AutoCenterMode::On];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Control {
    Aim,
    Stick,
    InvertY,
    Sprint,
    Driving,
    Center,
    Actions,
    Wheel,
    Layout,
    Prompts,
    /// The controller combination for this menu: on or off, and which.
    PadMenu,
    PadMenuKey,
    Strength(Strength),
    Pad(Pad),
    Gyro(Gyro),
    Bind(usize),
    Reset,
}

pub(super) fn all() -> Vec<Control> {
    controls_for(tequila_input::gyro::settings().mode != 0)
}

fn controls_for(gyro_enabled: bool) -> Vec<Control> {
    use Control::*;
    let binds = (0..mnk::CONTROLS.len()).map(Bind);
    [Aim, Stick, InvertY, Sprint, Driving, Center, Actions, Wheel, Layout, Prompts, PadMenu, PadMenuKey]
        .into_iter()
        .chain(self::Strength::ALL.map(Strength))
        .chain(self::Pad::ALL.map(Pad))
        .chain([Gyro(self::Gyro::Activation)])
        .chain(self::Gyro::DEPENDENT.into_iter().filter(|_| gyro_enabled).map(Gyro))
        .chain(binds)
        .chain([Reset])
        .collect()
}

/// How strongly the controller vibrates and how hard keys press its triggers, in percent. Live, and kept in `controls.ini` where the F1 menu
/// keeps them too.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Strength {
    LeftKeys,
    RightKeys,
    Vibration,
    TriggerVibration,
}

impl Strength {
    const ALL: [Self; 4] = [Self::LeftKeys, Self::RightKeys, Self::Vibration, Self::TriggerVibration];

    /// A key's strength: nothing without mouse and keyboard.
    fn of_keys(self) -> bool {
        matches!(self, Self::LeftKeys | Self::RightKeys)
    }

    /// Its line in `controls.ini`.
    fn row(self) -> &'static str {
        match self {
            Self::LeftKeys => strength::LT_KEY,
            Self::RightKeys => strength::RT_KEY,
            Self::Vibration => vibration::STRENGTH_KEY,
            Self::TriggerVibration => vibration::TRIGGER_KEY,
        }
    }

    fn now(self) -> f32 {
        match self {
            Self::LeftKeys => strength::lt(),
            Self::RightKeys => strength::rt(),
            Self::Vibration => vibration::strength(),
            Self::TriggerVibration => vibration::trigger_strength(),
        }
    }

    /// Every 5%. (A key at 0% would press nothing.) The grips go on to 200%.
    fn steps(self) -> Vec<f32> {
        let most = if self == Self::Vibration { 40 } else { 20 };
        (u8::from(self.of_keys())..=most).map(|n| f32::from(n) * 5.0).collect()
    }

    fn set(self, percent: f32) -> Result<PathBuf, String> {
        if self.of_keys() { mouse::set_strength_option(self.row(), percent) } else { mouse::set_vibration_option(self.row(), &vibration::text(percent)) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Gyro { Activation, Space, Horizontal, Vertical, Deadzone, Tightening, TouchPause, Calibration }

impl Gyro {
    const DEPENDENT: [Self; 7] = [Self::Space, Self::Horizontal, Self::Vertical, Self::Deadzone, Self::Tightening, Self::TouchPause, Self::Calibration];
    const MODES: [&'static str; 4] = ["Off", "Always", "Only while aiming", "Only while on foot"];
    const MODE_KEYS: [&'static str; 4] = ["off", "always", "aiming", "on_foot"];
    const SPACES: [&'static str; 6] = ["Player", "World", "Local yaw", "Local roll", "Local yaw + roll", "Laser pointer"];
    const THRESHOLDS: [&'static str; 17] = ["0.0", "0.1", "0.2", "0.3", "0.4", "0.5", "0.75", "1.0", "1.25", "1.5", "2.0", "2.5", "3.0", "4.0", "5.0", "7.5", "10.0"];
    const SPACE_KEYS: [&'static str; 6] = ["player", "world", "local_yaw", "local_roll", "local_yaw_roll", "laser_pointer"];
    fn choices(self) -> (Vec<String>, usize) {
        let g = tequila_input::gyro::settings();
        let number = |v: f32| ((0..=100).map(|i| format!("{:.1}", i as f32/10.0)).collect(), (v * 10.0).round().clamp(0.0,100.0) as usize);
        let threshold = |v: f32| {
            let at = Self::THRESHOLDS.iter().enumerate().min_by(|(_, a), (_, b)| {
                (a.parse::<f32>().unwrap_or(0.0)-v).abs().total_cmp(&(b.parse::<f32>().unwrap_or(0.0)-v).abs())
            }).map_or(0, |(i, _)| i);
            (Self::THRESHOLDS.map(str::to_owned).to_vec(), at)
        };
        match self {
            Self::Activation => (Self::MODES.map(str::to_owned).to_vec(), usize::from(g.mode.min(3))),
            Self::Space => (Self::SPACES.map(str::to_owned).to_vec(), usize::from(g.space.min(5))),
            Self::Horizontal => number(g.sensitivity),
            Self::Vertical => number(g.sensitivity_y),
            Self::Deadzone => threshold(g.deadzone),
            Self::Tightening => threshold(g.tighten),
            Self::TouchPause => (vec!["Off".into(),"On".into()], usize::from(g.touch_pause)),
            Self::Calibration => (Vec::new(),0),
        }
    }
    fn choose(self, n: usize) -> String {
        use tequila_input::gyro;
        let mut g = gyro::settings();
        if self == Self::Calibration { gyro::request_calibration(); return "Place controller still on a flat surface.".into(); }
        let number = n.min(100) as f32 / 10.0;
        let (key,value) = match self {
            Self::Activation => { g.mode=n.min(3) as u8; ("gyro_activation",Self::MODE_KEYS[g.mode as usize].to_owned()) },
            Self::Space => { g.space=n.min(5) as u8; ("gyro_space", Self::SPACE_KEYS[g.space as usize].to_owned()) },
            Self::Horizontal => { g.sensitivity=number; ("gyro_sensitivity_x", format!("{number:.1}")) },
            Self::Vertical => { g.sensitivity_y=number; ("gyro_sensitivity_y", format!("{number:.1}")) },
            Self::Deadzone => { let v = Self::THRESHOLDS[n.min(Self::THRESHOLDS.len()-1)]; g.deadzone=v.parse().unwrap(); ("gyro_deadzone", v.to_owned()) },
            Self::Tightening => { let v = Self::THRESHOLDS[n.min(Self::THRESHOLDS.len()-1)]; g.tighten=v.parse().unwrap(); ("gyro_tightening", v.to_owned()) },
            Self::TouchPause => { g.touch_pause=n!=0; ("gyro_touch_pause", on_off(g.touch_pause).to_owned()) },
            Self::Calibration => unreachable!(),
        };
        match crate::settings::keep_gyro(key,&value) {
            Ok(()) => { gyro::set_settings(g); format!("Saved gyro setting ({value}).") },
            Err(e) => format!("Could not save gyro setting ({e}).")
        }
    }
    fn calibration_status() -> &'static str {
        match tequila_input::gyro::calibration_status() {
            1 => "Calibrating...",
            2 => "Calibrated",
            3 => "Pad disconnected",
            4 => "No motion sensor",
            5 => "Controller moved",
            _ => "Press Enter",
        }
    }
    fn view(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Activation => ("Gyro activation", "now", "Motion aiming from the controller sensor. Off by default; active in your chosen mode."),
            Self::Space => ("Gyro motion space", "now", "Choose the sensor projection for direct camera movement."),
            Self::Horizontal => ("Gyro horizontal sensitivity", "now", "Yaw multiplier."),
            Self::Vertical => ("Gyro vertical sensitivity", "now", "Pitch multiplier."),
            Self::Deadzone => ("Gyro deadzone", "now", "Motion threshold in degrees per second."),
            Self::Tightening => ("Gyro tightening", "now", "Suppress tiny movements to limit jitter."),
            Self::TouchPause => ("Gyro touchpad pause", "now", "Touch the controller touchpad to pause motion."),
            Self::Calibration => ("Recalibrate gyro", "now", "Place controller still on a flat surface and press Enter."),
        }
    }
}

/// What a pad does, for as long as the game runs: the launcher keeps these. (`larp-hle` `gameinput.rs`, `PadControl`, there from VODKA and
/// larp-more-better, GPL-3.0-or-later; the speaker is this program's.)
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Pad {
    // The controller as GIN TONIC AMERICA / VODKA 0.9.2 play it. Live, and kept in the F1 menu's file.
    HapticsBoost,
    TriggerBoost,
    Touchpad,
    TouchSpeed,
    Background,
    OtherLight,
    LightBar,
    Triggers,
    Speaker,
}

/// Which choice each has.
static AT: [AtomicUsize; 9] = [const { AtomicUsize::new(NOT_YET) }; 9];
const NOT_YET: usize = usize::MAX;
const LAUNCH: &str = "launch default";

impl Pad {
    const ALL: [Self; 9] = [
        Self::HapticsBoost,
        Self::TriggerBoost,
        Self::Touchpad,
        Self::TouchSpeed,
        Self::Background,
        Self::OtherLight,
        Self::LightBar,
        Self::Triggers,
        Self::Speaker,
    ];

    /// The F1 menu's row that keeps it for the next start, where there is one.
    fn row(self) -> Option<&'static str> {
        match self {
            Self::HapticsBoost => Some("haptics_boost"),
            Self::TriggerBoost => Some("ds_trigger_boost"),
            Self::Touchpad => Some("ds_touchpad"),
            Self::TouchSpeed => Some("ds_touch_speed"),
            Self::Background => Some("pad_background"),
            _ => None,
        }
    }

    /// The choice without a word from the start or the menu.
    fn usual(self) -> usize {
        match self {
            Self::TouchSpeed => 2,
            _ => 0,
        }
    }

    fn words(self) -> &'static [&'static str] {
        match self {
            Self::HapticsBoost => &["off", "low", "medium", "high", "max"],
            Self::TriggerBoost => &["0", "12", "15", "18", "20"],
            Self::Touchpad => &["on", "map", "swipes", "off"],
            Self::TouchSpeed => &["0.5", "0.75", "1", "1.5", "2", "3"],
            Self::Background => &["0", "1"],
            Self::OtherLight => &[LAUNCH, "auto", "dynamic", "off", "blue", "magenta", "red", "amber", "white"],
            Self::LightBar => &[LAUNCH, "dynamic", "off", "blue", "magenta", "red", "amber", "white"],
            Self::Triggers => &["strong", "medium", "weak", "off"],
            Self::Speaker => &["-24", "-18", "-12", "-9", "-6", "-3", "0", "3", "6", "9", "12", "18", "24"],
        }
    }

    fn said(self, word: &str) -> String {
        match (self, word) {
            (Self::Speaker, "0") => "0 dB".into(),
            (Self::Speaker, _) if word.starts_with('-') => format!("{word} dB"),
            (Self::Speaker, _) => format!("+{word} dB"),
            (Self::TriggerBoost, "0") => "10 (PS5)".into(),
            (Self::TriggerBoost, "20") => "20 (max)".into(),
            (Self::Touchpad, "on") => "map + swipes".into(),
            (Self::TouchSpeed, _) => format!("{word}x"),
            (Self::Background, "1") => "on".into(),
            (Self::Background, _) => "off".into(),
            _ => word.into(),
        }
    }

    /// What the launcher said at the start.
    fn began(self) -> Option<String> {
        let name = match self {
            Self::HapticsBoost => "LARP_HAPTICS_BOOST",
            Self::TriggerBoost => "LARP_DS_TRIGGER_BOOST",
            Self::Touchpad => "LARP_DS_TOUCHPAD",
            Self::TouchSpeed => "LARP_DS_TOUCH_SPEED",
            Self::Background => "LARP_PAD_BACKGROUND",
            Self::OtherLight => "LARP_XBOX_LED",
            Self::LightBar => "LARP_DS_LIGHTBAR",
            Self::Triggers => "LARP_DS_TRIGGER_STRENGTH",
            Self::Speaker => "LARP_DS_SPEAKER_GAIN_DB",
        };
        std::env::var(name).ok().map(|v| v.trim().to_ascii_lowercase()).filter(|v| !v.is_empty())
    }

    fn at(self) -> usize {
        match (AT[self as usize].load(Relaxed), self) {
            (NOT_YET, Self::OtherLight | Self::LightBar) => 0,
            (NOT_YET, Self::HapticsBoost | Self::TriggerBoost | Self::Touchpad | Self::TouchSpeed | Self::Background) => {
                let began = self.began().map(|w| match (self, w.as_str()) {
                    (Self::Touchpad, "1" | "auto" | "split") => "on".to_owned(),
                    (Self::Background, "off" | "false" | "no") => "0".to_owned(),
                    (Self::Background, _) => "1".to_owned(),
                    (Self::TriggerBoost, n) => match n.parse::<u8>() {
                        Ok(n @ 1..=10) => (n + 10).to_string(),
                        _ => n.to_owned(),
                    },
                    _ => w,
                });
                began.and_then(|w| self.words().iter().position(|&of| of == w)).unwrap_or(self.usual())
            }
            (NOT_YET, Self::Triggers) => self.began().and_then(|w| self.words().iter().position(|&of| of == w)).unwrap_or(0),
            (NOT_YET, Self::Speaker) => {
                let is = self.began().and_then(|w| w.parse::<f32>().ok()).filter(|db| db.is_finite()).unwrap_or(0.0);
                let far = |n: &usize| (self.words()[*n].parse::<f32>().unwrap_or(0.0) - is).abs();
                (0..self.words().len()).min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(0)
            }
            (at, _) => at,
        }
    }

    fn choose(self, n: usize) {
        let Some(&word) = self.words().get(n) else { return };
        AT[self as usize].store(n, Relaxed);
        let light = |usual: &str| if word == LAUNCH { self.began().unwrap_or_else(|| usual.to_owned()) } else { word.to_owned() };
        match self {
            Self::OtherLight => tequila_input::set_other_light(&light("auto")),
            Self::LightBar => tequila_input::set_lightbar(&light("dynamic")),
            Self::Triggers => tequila_input::set_trigger_strength(tequila_input::TriggerRow::Both, word),
            Self::Speaker => tequila_input::set_speaker_gain_db(word.parse().unwrap_or(0.0)),
            Self::HapticsBoost => tequila_input::set_haptics_boost(word),
            Self::TriggerBoost => tequila_input::set_trigger_boost(word),
            Self::Touchpad => tequila_input::set_touchpad(word),
            Self::TouchSpeed => tequila_input::set_touch_speed(word),
            Self::Background => tequila_input::set_background_pads(word),
        }
        if let Some(row) = self.row() {
            crate::panels::f1::keep_row(row, word);
        }
    }
}

/// A control waits for its new key.
#[derive(Debug)]
pub(super) struct Rebind {
    control: usize,
    /// First what began it has to be let go.
    waits: bool,
    /// Keys that were down already are not the player's next.
    ignored: Vec<u8>,
}

impl Rebind {
    fn next_key(&mut self, keys: &[u8]) -> Option<u8> {
        self.ignored.retain(|key| keys.contains(key));
        let mut fresh = keys.iter().copied().filter(|vk| *vk != 0 && !self.ignored.contains(vk));
        // (Shift, Ctrl and Alt only if nothing else is down with them.)
        fresh.clone().find(|vk| !matches!(vk, 0x10..=0x12 | 0xA0..=0xA5)).or_else(|| fresh.next())
    }
}

/// How long a capture waits before it gives up: a player with only a pad has no Escape.
const CAPTURE_FOR: Duration = Duration::from_secs(15);

/// The menu's row for its own combination waits for one from a pad.
#[derive(Debug)]
pub(super) struct Capture {
    /// First what began it has to be let go.
    waits: bool,
    /// Every button held since then.
    seen: u32,
    until: Instant,
}

impl Capture {
    fn new(now: Instant) -> Self {
        Self { waits: true, seen: 0, until: now + CAPTURE_FOR }
    }
}

/// `LB + RB`, as the menu shows a combination.
fn combination(buttons: u32) -> String {
    tequila_input::chord_text(buttons).replace('+', " + ")
}

fn nearest(steps: &[f32], is: f32) -> usize {
    let far = |n: &usize| (steps[*n] - is).abs();
    (0..steps.len()).min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(0)
}

fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

fn center(mode: AutoCenterMode) -> &'static str {
    match mode {
        AutoCenterMode::Off => "off",
        AutoCenterMode::Auto => "auto (1.5s)",
        AutoCenterMode::On => "on",
    }
}

fn file(path: &Path) -> &str {
    path.file_name().and_then(|n| n.to_str()).unwrap_or("bindings.ini")
}

impl Control {
    /// Its choices as the menu says them, and which it is at.
    pub(super) fn choices(self) -> (Vec<String>, usize) {
        let switch = |on: bool| (vec!["off".into(), "on".into()], usize::from(on));
        let steps = |steps: &[f32], digits: usize, is: f32| (steps.iter().map(|v| format!("{v:.digits$}")).collect(), nearest(steps, is));
        match self {
            Self::Aim => steps(AIM, 4, mnk::aim_sensitivity()),
            Self::Stick => steps(STICK, 3, mnk::stick_sensitivity()),
            Self::InvertY => switch(mnk::invert_y()),
            Self::Sprint => {
                let is = mnk::sprint_mode();
                (mnk::SprintMode::ALL.iter().map(|m| m.as_str().into()).collect(), mnk::SprintMode::ALL.iter().position(|&m| m == is).unwrap_or(0))
            }
            Self::Driving => switch(mnk::keyboard_driving_setting()),
            Self::Center => (CENTER.iter().map(|&m| center(m).into()).collect(), CENTER.iter().position(|&m| m == mnk::vehicle_auto_center_mode()).unwrap_or(1)),
            Self::Actions => switch(mnk::native_actions_enabled()),
            Self::Wheel => switch(mnk::wheel_weapon_switch_enabled()),
            Self::Layout => switch(mnk::auto_pad_layout_enabled()),
            Self::Prompts => {
                let is = mnk::prompt_mode();
                (mnk::PromptMode::ALL.iter().map(|m| m.as_str().into()).collect(), mnk::PromptMode::ALL.iter().position(|&m| m == is).unwrap_or(0))
            }
            Self::PadMenu => switch(pad_menu::now().0),
            Self::Strength(of) => {
                let steps = of.steps();
                (steps.iter().map(|&n| strength::shown(n)).collect(), nearest(&steps, of.now()))
            }
            Self::Pad(pad) => (pad.words().iter().map(|&w| pad.said(w)).collect(), pad.at()),
            Self::Gyro(g) => g.choices(),
            Self::PadMenuKey | Self::Bind(_) | Self::Reset => (Vec::new(), 0),
        }
    }

    /// Chooses the `n`th: what to say of it.
    pub(super) fn choose(self, n: usize) -> String {
        let said = |name: &str, value: &str, done: Result<PathBuf, String>| match done {
            Ok(path) => format!("{name} -> {value} ({})", file(&path)),
            Err(e) => format!("Could not save bindings.ini ({e})."),
        };
        let on = n != 0;
        match self {
            Self::Aim => said("AimSensitivity", &format!("{:.4}", AIM[n]), mnk::set_aim_sensitivity(AIM[n])),
            Self::Stick => said("Sensitivity", &format!("{:.3}", STICK[n]), mnk::set_stick_sensitivity(STICK[n])),
            Self::InvertY => said("InvertY", on_off(on), mnk::set_invert_y(on)),
            Self::Sprint => said("SprintMode", mnk::SprintMode::ALL[n].as_str(), mnk::set_sprint_mode(mnk::SprintMode::ALL[n])),
            Self::Driving => said("KeyboardDriving", on_off(on), mnk::set_keyboard_driving(on)),
            Self::Center => said("VehicleAutoCenter", center(CENTER[n]), mnk::set_vehicle_auto_center_mode(CENTER[n])),
            Self::Actions => said("NativeActions", on_off(on), mnk::set_native_actions_enabled(on)),
            Self::Wheel => said("WheelWeaponSwitch", on_off(on), mnk::set_wheel_weapon_switch_enabled(on)),
            Self::Layout => said("AutoPadLayout", on_off(on), mnk::set_auto_pad_layout(on)),
            Self::Prompts => said("Prompts", mnk::PromptMode::ALL[n].as_str(), mnk::set_prompt_mode(mnk::PromptMode::ALL[n])),
            Self::PadMenu => {
                let chord = pad_menu::now().1;
                match pad_menu::set(on, chord) {
                    Ok(()) if on && chord == 0 => "Now choose the buttons under Menu hotkey.".into(),
                    Ok(()) => format!("Open menu with controller -> {}", on_off(on)),
                    Err(e) => e,
                }
            }
            Self::Strength(of) => match of.steps().get(n).map(|&percent| (percent, of.set(percent))) {
                Some((percent, Ok(path))) => format!("{} -> {} ({})", of.row(), strength::shown(percent), file(&path)),
                Some((_, Err(e))) => format!("Could not save controls.ini ({e})."),
                None => String::new(),
            },
            Self::Gyro(g) => g.choose(n),
            Self::Pad(pad) => {
                pad.choose(n);
                String::new()
            }
            Self::PadMenuKey | Self::Bind(_) | Self::Reset => String::new(),
        }
    }

    /// Label, value, when a change counts, and what it is.
    fn view(self) -> (&'static str, String, &'static str, &'static str) {
        let t = |key: &str, fallback: &'static str| larp_core::i18n::lookup(key).unwrap_or(fallback);
        let value = match self {
            // (As they are: a file may have any number.)
            Self::Aim => format!("{:.4}", mnk::aim_sensitivity()),
            Self::Stick => format!("{:.3}", mnk::stick_sensitivity()),
            Self::Strength(of) => strength::shown(of.now()),
            Self::Bind(i) => mnk::format_binding(mnk::CONTROLS[i].key),
            Self::Reset => larp_core::i18n::text("menu.f10.mods.press_enter").into(),
            Self::PadMenuKey => match pad_menu::now().1 {
                0 => "Off".into(),
                buttons => combination(buttons),
            },
            Self::Gyro(Gyro::Calibration) => Gyro::calibration_status().into(),
            _ => {
                let (choices, at) = self.choices();
                choices.get(at).cloned().unwrap_or_default()
            }
        };
        let (label, when, about) = match self {
            Self::Aim => (t("menu.f10.ctrl.aim.label", "Aim sensitivity"), "now", t("menu.f10.ctrl.aim.about", "1:1 native mouse sensitivity (rad/count). Hotkeys: [ / ] adjust live.")),
            Self::Stick => (t("menu.f10.ctrl.stick.label", "Stick sensitivity"), "now", t("menu.f10.ctrl.stick.about", "Mouse-to-right-stick speed (used on weapon wheel and Alt RightStickMouse).")),
            Self::InvertY => (t("menu.f10.ctrl.invert_y.label", "Invert Y"), "now", t("menu.f10.ctrl.invert_y.about", "Invert vertical 1:1 mouse aiming.")),
            Self::Sprint => (t("menu.f10.ctrl.sprint.label", "Sprint mode"), "now", t("menu.f10.ctrl.sprint.about", "Optional Auto-Sprint mode: tap (auto-tap A), holda (hold A), click/hold (LS for Standard FPS).")),
            Self::Driving => (t("menu.f10.ctrl.driving.label", "Keyboard driving"), "now", t("menu.f10.ctrl.driving.about", "W/S gas/brake or throttle, Shift/Ctrl lean or pitch, Space handbrake/boat jump, Q/E yaw, G gear. F5 toggles.")),
            Self::Center => (
                t("menu.f10.ctrl.center.label", "Vehicle auto-center"),
                if tequila_input::auto_center_hook_active() { "now" } else { "next start" },
                t("menu.f10.ctrl.center.about", "Vehicle follow camera: auto (1.5s mouse hold), off (never), or on (stock). F8 cycles live."),
            ),
            Self::Actions => (t("menu.f10.ctrl.actions.label", "Native PC actions"), "now", t("menu.f10.ctrl.actions.about", "Direct PC native controls: wheel weapon switch, H headlights, G quick-throw, X shoulder, Ctrl dive, RMB car aim.")),
            Self::Wheel => (t("menu.f10.ctrl.wheel.label", "Wheel weapon switch"), "now", t("menu.f10.ctrl.wheel.about", "Scroll wheel cycles weapons on foot and items inside Weapon Wheel (Map zoom and Menus unaffected).")),
            Self::Layout => (t("menu.f10.ctrl.layout.label", "Automatic controller layout"), "now", t("menu.f10.ctrl.layout.about", "Adapt on-foot keys to the controller layout. Turn off to send the buttons you mapped.")),
            Self::Prompts => (t("menu.f10.ctrl.prompts.label", "Button prompts"), "next start", t("menu.f10.ctrl.prompts.about", "On-screen icon style: auto (PC key caps with bindings.ini), keys, xbox, or playstation.")),
            Self::PadMenu => (t("menu.f10.ctrl.pad_menu.label", "Open menu with controller"), "now", t("menu.f10.ctrl.pad_menu.about", "A controller button combination opens and closes this menu.")),
            Self::PadMenuKey => (
                t("menu.f10.ctrl.pad_menu_key.label", "Menu hotkey"),
                "now",
                t("menu.f10.ctrl.pad_menu_key.about", "Enter/A, then press the buttons together and let go. Delete, Backspace or X clears. Two or more avoid clashes with play."),
            ),
            Self::Strength(Strength::LeftKeys) => (
                t("menu.f10.ctrl.lt_strength.label", "Left trigger key strength"),
                "now",
                t("menu.f10.ctrl.lt_strength.about", "How hard keys and mouse buttons press the left trigger (aim, brake). 100% is a full press. Controllers are not changed."),
            ),
            Self::Strength(Strength::RightKeys) => (
                t("menu.f10.ctrl.rt_strength.label", "Right trigger key strength"),
                "now",
                t("menu.f10.ctrl.rt_strength.about", "How hard keys and mouse buttons press the right trigger (shoot, gas). 100% is a full press. Controllers are not changed."),
            ),
            Self::Strength(Strength::Vibration) => (
                t("menu.f10.ctrl.vibration_strength.label", "Vibration strength"),
                "now",
                t("menu.f10.ctrl.vibration_strength.about", "How strongly any controller's grips vibrate, a DualSense's haptics too. 100% is the game's own strength; up to 200% makes weak vibration stronger (not a DualSense's haptics); 0% turns it off."),
            ),
            Self::Strength(Strength::TriggerVibration) => (
                t("menu.f10.ctrl.trigger_vibration_strength.label", "Trigger vibration strength"),
                "now",
                t("menu.f10.ctrl.trigger_vibration_strength.about", "How strongly Xbox impulse triggers and a DualSense's triggers vibrate. 0% turns it off. DualSense resistance has its own row."),
            ),
            Self::Pad(Pad::OtherLight) => (
                t("menu.f10.ctrl.other_light.label", "Other controllers LED"),
                "now",
                t("menu.f10.ctrl.other_light.about", "Auto runs Xbox Guide and GameSir/PadLights RGB when no DualSense is detected. Dynamic/color overrides always run."),
            ),
            Self::Pad(Pad::LightBar) => (t("menu.f10.ctrl.lightbar.label", "PlayStation light bar"), "now", t("menu.f10.ctrl.lightbar.about", "Dynamic follows game effects. Launch default restores the original light bar setting.")),
            Self::Pad(Pad::Triggers) => (t("menu.f10.ctrl.triggers.label", "DualSense trigger strength"), "now", t("menu.f10.ctrl.triggers.about", "Change resistance and vibration on adaptive triggers. Requires DualSense trigger effects.")),
            Self::Pad(Pad::Speaker) => (t("menu.f10.ctrl.speaker.label", "DualSense speaker volume"), "now", t("menu.f10.ctrl.speaker.about", "How much louder the controller's speaker is than the game's own mix.")),
            Self::Pad(Pad::HapticsBoost) => (
                t("menu.f10.ctrl.haptics_boost.label", "DualSense haptics boost"),
                "now",
                t("menu.f10.ctrl.haptics_boost.about", "As in VODKA / GIN TONIC: stronger USB haptics and rumble than on PS5, up to about an Xbox pad at max. Quiet effects grow, full stays full."),
            ),
            Self::Pad(Pad::TriggerBoost) => (
                t("menu.f10.ctrl.trigger_boost.label", "DualSense triggers above PS5"),
                "now",
                t("menu.f10.ctrl.trigger_boost.about", "As in VODKA: 10 is the PS5's strength, 11 to 20 stiffer, up to the controller's full at 20. Needs trigger strength on strong."),
            ),
            Self::Pad(Pad::Touchpad) => (
                t("menu.f10.ctrl.touchpad.label", "DualSense touchpad"),
                "now",
                t("menu.f10.ctrl.touchpad.about", "As in VODKA: on the map one finger moves it and two zoom it; while playing, swipes press the D-pad."),
            ),
            Self::Pad(Pad::TouchSpeed) => (t("menu.f10.ctrl.touch_speed.label", "Touchpad map speed"), "now", t("menu.f10.ctrl.touch_speed.about", "How fast the touchpad moves and zooms the map.")),
            Self::Pad(Pad::Background) => (
                t("menu.f10.ctrl.background.label", "Controller in the background"),
                "now",
                t("menu.f10.ctrl.background.about", "The controller keeps playing while another window is in front. Keyboard and mouse still need the game's window."),
            ),
            Self::Gyro(g) => g.view(),
            Self::Bind(i) => (mnk::CONTROLS[i].label, "rebind", mnk::CONTROLS[i].about),
            Self::Reset => (t("menu.f10.ctrl.reset.label", "Reset controls to defaults"), "now", t("menu.f10.ctrl.reset.about", "Restore all default Mouse & Keyboard settings and bindings in bindings.ini.")),
        };
        (label, value, when, about)
    }
}

impl Menu {
    pub(super) fn act_on_controls(&mut self, act: u32) {
        let list = all();
        let control = list[self.cursor[CONTROLS_PAGE].min(list.len() - 1)];
        self.note = None;
        if let Some(e) = self.edit {
            let n = control.choices().0.len().max(1);
            if act & (UP | LEFT) != 0 {
                self.edit = Some((e + n - 1) % n);
            } else if act & (DOWN | RIGHT) != 0 {
                self.edit = Some((e + 1) % n);
            } else if act & CONFIRM != 0 {
                self.edit = None;
                self.note = Some(control.choose(e)).filter(|said| !said.is_empty());
            } else if act & BACK != 0 {
                self.edit = None;
            }
            return;
        }
        if self.moves(act, list.len()) {
            return;
        }
        if act & crate::panels::f1::RESET != 0 && control == Control::PadMenuKey {
            self.clear_hotkey();
        } else if act & CONFIRM != 0 {
            let of_the_pad = match control {
                Control::Pad(_) | Control::Gyro(_) | Control::PadMenu | Control::PadMenuKey => true,
                Control::Strength(of) => !of.of_keys(),
                _ => false,
            };
            if !mnk::enabled() && !of_the_pad {
                self.note = Some(if tequila_input::truekeys() {
                    "TrueKeys has the mouse and the keyboard: change its keys in truekeys.ini.".into()
                } else {
                    "Mouse & Keyboard inactive (check Enabled=1 or bindings.ini syntax).".into()
                });
                return;
            }
            match control {
                Control::PadMenuKey => {
                    tequila_input::set_capturing_chord(true);
                    self.capture = Some(Capture::new(Instant::now()));
                }
                Control::Gyro(Gyro::Calibration) => self.note = Some(Gyro::Calibration.choose(0)),
                Control::Bind(control) => self.rebind = Some(Rebind { control, waits: true, ignored: Vec::new() }),
                Control::Reset => {
                    self.note = Some(match mnk::reset_defaults() {
                        Ok(path) => format!("Reset controls to defaults ({}).", file(&path)),
                        Err(e) => format!("Could not reset bindings.ini ({e})."),
                    });
                }
                _ => self.edit = Some(control.choices().1),
            }
        } else if act & BACK != 0 {
            self.close(BACK);
        }
    }

    fn clear_hotkey(&mut self) {
        self.note = Some(match pad_menu::set(false, 0) {
            Ok(()) => "Menu hotkey cleared.".into(),
            Err(e) => e,
        });
    }

    /// Delete or Backspace on the hotkey's row clears it. Whether that was done.
    pub(super) fn deletes_hotkey(&mut self, keys: &[u8]) -> bool {
        let on_it = self.page == CONTROLS_PAGE && self.edit.is_none() && all().get(self.cursor[CONTROLS_PAGE]) == Some(&Control::PadMenuKey);
        if !on_it || !keys.iter().any(|&vk| matches!(vk, 0x08 | 0x2E)) || pad_menu::now() == (false, 0) {
            return false;
        }
        self.clear_hotkey();
        true
    }

    /// The buttons held together until all are let go are the menu's combination; Escape or waiting too long leaves it as it was, Delete or
    /// Backspace clears it. `buttons` are the pad's, `held` the menu's actions. Whether the panel changed.
    pub(super) fn captures(&mut self, buttons: u32, held: u32, keys: &[u8], now: Instant) -> bool {
        let Some(capture) = &mut self.capture else { return false };
        if keys.contains(&0x1B) || now >= capture.until {
            self.note = Some("Capture cancelled.".into());
        } else if keys.iter().any(|&vk| matches!(vk, 0x08 | 0x2E)) {
            self.clear_hotkey();
        } else if capture.waits {
            capture.waits = buttons != 0 || held & CONFIRM != 0;
            return false;
        } else if buttons != 0 {
            let seen = capture.seen | buttons;
            return std::mem::replace(&mut capture.seen, seen) != seen;
        } else if capture.seen == 0 {
            return false;
        } else {
            let chord = capture.seen;
            self.note = Some(match pad_menu::set(true, chord) {
                Ok(()) if chord.count_ones() == 1 => format!("{} alone is taken from the game while the hotkey is on.", combination(chord)),
                Ok(()) => format!("Menu hotkey -> {}", combination(chord)),
                Err(e) => e,
            });
        }
        tequila_input::set_capturing_chord(false);
        self.capture = None;
        true
    }

    /// The next key or mouse button is the control's; Escape leaves it as it was, Delete takes its keys. Whether that is over.
    pub(super) fn listens(&mut self, pressed: u32, held: u32, keys: &[u8]) -> bool {
        const ESCAPE: u8 = 0x1B;
        const DELETE: u8 = 0x2E;
        let Some(rebind) = &mut self.rebind else { return false };
        let escape = pressed & BACK != 0;
        if rebind.waits && !escape {
            mnk::set_capturing_rebind(false);
            if held & CONFIRM == 0 {
                rebind.waits = false;
                rebind.ignored.extend_from_slice(keys);
                mnk::set_capturing_rebind(true);
            }
            return false;
        }
        let mouse = mnk::take_rebind_mouse_vk();
        let Some(vk) = (if escape { Some(ESCAPE) } else { mouse.or_else(|| rebind.next_key(keys)) }) else { return false };
        let control = &mnk::CONTROLS[rebind.control];
        mnk::set_capturing_rebind(false);
        self.rebind = None;
        self.note = Some(match vk {
            ESCAPE => "Rebind cancelled.".into(),
            DELETE => match mnk::set_binding(control.key, None) {
                Ok(path) => format!("Cleared {} (saved {}).", control.label, file(&path)),
                Err(e) => format!("Cleared {}, could not save ({e}).", control.label),
            },
            _ if crate::panels::is_overlay_key(vk.into()) => {
                format!("{} is the performance overlay's key (Interface page).", mnk::vk_name(vk))
            }
            _ => {
                let name = mnk::vk_name(vk);
                match mnk::set_binding(control.key, Some(vk)) {
                    Ok(path) => format!("Bound {} -> {name} ({}).", control.label, file(&path)),
                    Err(e) => format!("Could not bind {} -> {name} ({e}).", control.label),
                }
            }
        });
        true
    }

    pub(super) fn controls_panel(&mut self) -> Panel {
        let list = all();
        let at = self.cursor[CONTROLS_PAGE].min(list.len() - 1);
        let top = self.top[CONTROLS_PAGE];
        let about = span(1, larp_core::i18n::text("menu.f10.about.controls"), Tone::Dim);
        let count = span(WHEN_AT + 6, format!("{}/{}", at + 1, list.len()), Tone::Dim);
        let mut rows = vec![title_bar(CONTROLS_PAGE), limiter_row(), row(Band::Plain, vec![about, count]), rule()];
        for slot in 0..VISIBLE {
            let Some(&control) = list.get(top + slot) else {
                rows.push(row(Band::Plain, Vec::new()));
                continue;
            };
            let selected = top + slot == at;
            let (label, value, when, _) = control.view();
            let mut spans = vec![span(LABEL_AT, label, if selected { Tone::Heading } else { Tone::Text })];
            if let Some(capture) = self.capture.as_ref().filter(|_| selected) {
                let seen = if capture.seen == 0 { "[ Press buttons... ]".to_owned() } else { format!("[ {} ]", combination(capture.seen)) };
                spans.push(span(VALUE_AT, seen, Tone::Later));
                spans.push(span(WHEN_AT, "listening", Tone::Later));
            } else if selected && self.rebind.is_some() {
                spans.push(span(VALUE_AT, "[ Press key... ]", Tone::Later));
                spans.push(span(WHEN_AT, "listening", Tone::Later));
            } else {
                let tone = match when {
                    "next start" => Tone::Later,
                    "rebind" => Tone::Dim,
                    _ => Tone::Now,
                };
                let value = match self.edit.filter(|_| selected) {
                    Some(e) => format!("< {} >", control.choices().0.get(e).map_or("", String::as_str)),
                    None => value,
                };
                spans.push(span(VALUE_AT, value, Tone::Value));
                spans.push(span(WHEN_AT, when, tone));
            }
            rows.push(row(if selected { Band::Selected } else { Band::Plain }, spans));
        }
        rows.push(rule());
        rows.extend(wrapped(list[at].view().3, ABOUT_ROWS, Tone::Text));
        let (effect, tone) = match list[at] {
            _ if self.rebind.is_some() => (larp_core::i18n::text("menu.f10.ctrl.effect.rebind").to_owned(), Tone::Later),
            _ if self.capture.is_some() => (larp_core::i18n::lookup("menu.f10.ctrl.effect.capture").unwrap_or("Press the controller buttons together, then let go. Esc cancels; Delete clears.").to_owned(), Tone::Later),
            Control::PadMenu | Control::PadMenuKey => (larp_core::i18n::lookup("menu.f10.ctrl.effect.pad_menu").unwrap_or("Applies immediately and is kept in settings.ini, which the launcher reads too.").to_owned(), Tone::Now),
            Control::Strength(_) => (larp_core::i18n::text("menu.f10.ctrl.effect.controls_ini").to_owned(), Tone::Now),
            Control::Pad(pad) if pad.row().is_some() => (larp_core::i18n::text("menu.f10.ctrl.effect.pad_saved").to_owned(), Tone::Now),
            Control::Pad(_) => (larp_core::i18n::text("menu.f10.ctrl.effect.pad_session").to_owned(), Tone::Now),
            Control::Gyro(Gyro::Calibration) => ("Calibration is for the active controller only. Keep the pad still.".into(), Tone::Now),
            Control::Gyro(_) => ("Applies immediately and saves to settings.ini.".into(), Tone::Now),
            Control::Bind(i) => (larp_core::i18n::format("menu.f10.ctrl.effect.bind", &[&mnk::CONTROLS[i].default_text]), Tone::Now),
            _ => (larp_core::i18n::text("menu.f10.ctrl.effect.mnk").to_owned(), Tone::Now),
        };
        rows.extend(wrapped(&effect, EFFECT_ROWS, tone));
        let status = self.note.clone().unwrap_or_else(|| match mnk::bindings_path() {
            Some(path) => format!("File: {}", path.display()),
            None => "Inactive: Mouse & Keyboard disabled (LARP_MNK=0, Enabled=0, or invalid bindings.ini).".into(),
        });
        rows.push(row(Band::Plain, vec![span(1, tail(&status, usize::from(COLUMNS - 2)), Tone::Later)]));
        rows.push(rule());
        let browse = format!("Up/Down move  Left/Right tab  Enter edit/rebind  Esc close  {} hide", menu_key_name());
        let hints = if self.capture.is_some() {
            "Press buttons and let go   Esc cancel   Delete clear"
        } else if self.rebind.is_some() {
            "Press key or Mouse1-5   Esc cancel   Delete clear"
        } else if self.edit.is_some() {
            "Left/Right choose   A/Enter set   B/Esc cancel"
        } else {
            &*browse
        };
        rows.push(row(Band::Plain, vec![span(1, hints, Tone::Dim)]));
        Panel { columns: COLUMNS, rows, tabs: panel_tabs(), active_tab: CONTROLS_PAGE }
    }
}

/// The end of a line that is too long: of a path that says more.
fn tail(text: &str, most: usize) -> String {
    let long = text.chars().count();
    if long <= most { text.to_owned() } else { format!("...{}", text.chars().skip(long + 3 - most).collect::<String>()) }
}


#[cfg(test)]
mod gyro_menu_tests {
    use super::*;

    #[test]
    fn gyro_default_f10_hides_dependent_rows_and_restores_them_when_enabled() {
        let off = controls_for(false);
        let on = controls_for(true);
        let base = off.iter().position(|row| *row == Control::Gyro(Gyro::Activation)).unwrap();
        assert_eq!(on[base], off[base]);
        assert_eq!(on.len(), off.len() + Gyro::DEPENDENT.len());
        assert_eq!(off.iter().filter(|c| matches!(c, Control::Gyro(_))).count(), 1);
        for (i, gyro) in Gyro::DEPENDENT.into_iter().enumerate() {
            assert_eq!(on[base + i + 1], Control::Gyro(gyro));
        }
        assert_eq!(&off[base + 1..], &on[base + 1 + Gyro::DEPENDENT.len()..]);
        assert_eq!(Gyro::MODES.len(), 4);
        assert_eq!(Gyro::SPACES.len(), 6);
        assert_eq!(Gyro::Horizontal.choices().0[21], "2.1");
        assert_eq!(Gyro::Deadzone.choices().0[6], "0.75");
        assert_eq!(Gyro::Tightening.choices().0[8], "1.25");
        assert!(Gyro::Calibration.choices().0.is_empty());
    }
}
