//! The menu's page "Controls": the mouse, the keyboard and what keys do (`crates/larp-hle/src/settings/menu.rs`, there from VODKA and
//! larp-more-better, GPL-3.0-or-later). All of it is kept in `bindings.ini` by [`tequila_input::mnk`].
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use tequila_input::{AutoCenterMode, mnk};
use tequila_overlay::overlay::{Band, Panel, Tone};

use super::menu::*;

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
    let mut list: Vec<_> = [Aim, Stick, InvertY, Sprint, Driving, Center, Actions, Wheel, Layout, Prompts].into_iter().chain(self::Pad::ALL.map(Pad)).collect();
    list.push(Gyro(self::Gyro::Activation));
    if gyro_enabled { list.extend(self::Gyro::DEPENDENT.map(Gyro)); }
    list.extend(binds);
    list.push(Reset);
    list
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Gyro { Activation, Space, Horizontal, Vertical, Deadzone, Tightening, TouchPause, Calibration }

impl Gyro {
    const DEPENDENT: [Self; 7] = [Self::Space, Self::Horizontal, Self::Vertical, Self::Deadzone, Self::Tightening, Self::TouchPause, Self::Calibration];
    const MODES: [&'static str; 4] = ["Off", "Always", "Only while aiming", "Only while on foot"];
    const MODE_KEYS: [&'static str; 4] = ["off", "always", "aiming", "on_foot"];
    const SPACES: [&'static str; 6] = ["Player", "World", "Local yaw", "Local roll", "Local yaw + roll", "Laser pointer"];
    const SPACE_KEYS: [&'static str; 6] = ["player", "world", "local_yaw", "local_roll", "local_yaw_roll", "laser_pointer"];
    fn choices(self) -> (Vec<String>, usize) {
        let g = tequila_input::gyro::settings();
        let number = |v: f32| ((0..=100).map(|i| format!("{:.1}", i as f32/10.0)).collect(), (v * 10.0).round().clamp(0.0,100.0) as usize);
        match self {
            Self::Activation => (Self::MODES.map(str::to_owned).to_vec(), usize::from(g.mode.min(3))),
            Self::Space => (Self::SPACES.map(str::to_owned).to_vec(), usize::from(g.space.min(5))),
            Self::Horizontal => number(g.sensitivity),
            Self::Vertical => number(g.sensitivity_y),
            Self::Deadzone => number(g.deadzone),
            Self::Tightening => number(g.tighten),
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
            Self::Deadzone => { g.deadzone=number; ("gyro_deadzone", format!("{number:.1}")) },
            Self::Tightening => { g.tighten=number; ("gyro_tightening", format!("{number:.1}")) },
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
    OtherLight,
    LightBar,
    Triggers,
    Speaker,
}

/// Which choice each has.
static AT: [AtomicUsize; 4] = [const { AtomicUsize::new(NOT_YET) }; 4];
const NOT_YET: usize = usize::MAX;
const LAUNCH: &str = "launch default";

impl Pad {
    const ALL: [Self; 4] = [Self::OtherLight, Self::LightBar, Self::Triggers, Self::Speaker];

    fn words(self) -> &'static [&'static str] {
        match self {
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
            _ => word.into(),
        }
    }

    /// What the launcher said at the start.
    fn began(self) -> Option<String> {
        let name = match self {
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
    fn choices(self) -> (Vec<String>, usize) {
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
            Self::Pad(pad) => (pad.words().iter().map(|&w| pad.said(w)).collect(), pad.at()),
            Self::Gyro(g) => g.choices(),
            Self::Bind(_) | Self::Reset => (Vec::new(), 0),
        }
    }

    /// Chooses the `n`th: what to say of it.
    fn choose(self, n: usize) -> String {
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
            Self::Gyro(g) => g.choose(n),
            Self::Pad(pad) => {
                pad.choose(n);
                String::new()
            }
            Self::Bind(_) | Self::Reset => String::new(),
        }
    }

    /// Label, value, when a change counts, and what it is.
    fn view(self) -> (&'static str, String, &'static str, &'static str) {
        let value = match self {
            // (As they are: a file may have any number.)
            Self::Aim => format!("{:.4}", mnk::aim_sensitivity()),
            Self::Stick => format!("{:.3}", mnk::stick_sensitivity()),
            Self::Bind(i) => mnk::format_binding(mnk::CONTROLS[i].key),
            Self::Reset => "press Enter".into(),
            Self::Gyro(Gyro::Calibration) => Gyro::calibration_status().into(),
            _ => {
                let (choices, at) = self.choices();
                choices.get(at).cloned().unwrap_or_default()
            }
        };
        let (label, when, about) = match self {
            Self::Aim => ("Aim sensitivity", "now", "1:1 native mouse sensitivity (rad/count). Hotkeys: [ / ] adjust live."),
            Self::Stick => ("Stick sensitivity", "now", "Mouse-to-right-stick speed (used on weapon wheel and Alt RightStickMouse)."),
            Self::InvertY => ("Invert Y", "now", "Invert vertical 1:1 mouse aiming."),
            Self::Sprint => ("Sprint mode", "now", "Optional Auto-Sprint mode: tap (auto-tap A), holda (hold A), click/hold (LS for Standard FPS)."),
            Self::Driving => ("Keyboard driving", "now", "W/S gas/brake or throttle, Shift/Ctrl lean or pitch, Space handbrake/boat jump, Q/E yaw, G gear. F5 toggles."),
            Self::Center => (
                "Vehicle auto-center",
                if tequila_input::auto_center_hook_active() { "now" } else { "next start" },
                "Vehicle follow camera: auto (1.5s mouse hold), off (never), or on (stock). F8 cycles live.",
            ),
            Self::Actions => ("Native PC actions", "now", "Direct PC native controls: wheel weapon switch, H headlights, G quick-throw, X shoulder, Ctrl dive, RMB car aim."),
            Self::Wheel => ("Wheel weapon switch", "now", "Scroll wheel cycles weapons on foot and items inside Weapon Wheel (Map zoom and Menus unaffected)."),
            Self::Layout => ("Automatic controller layout", "now", "Adapt on-foot keys to the controller layout. Turn off to send the buttons you mapped."),
            Self::Prompts => ("Button prompts", "next start", "On-screen icon style: auto (PC key caps with bindings.ini), keys, xbox, or playstation."),
            Self::Pad(Pad::OtherLight) => (
                "Other controllers LED",
                "now",
                "Auto runs Xbox Guide and GameSir/PadLights RGB when no DualSense is detected. Dynamic/color overrides always run.",
            ),
            Self::Pad(Pad::LightBar) => ("PlayStation light bar", "now", "Dynamic follows game effects. Launch default restores the original light bar setting."),
            Self::Pad(Pad::Triggers) => ("DualSense trigger strength", "now", "Change resistance and vibration on adaptive triggers. Requires DualSense trigger effects."),
            Self::Pad(Pad::Speaker) => ("DualSense speaker volume", "now", "How much louder the controller's speaker is than the game's own mix."),
            Self::Gyro(g) => g.view(),
            Self::Bind(i) => (mnk::CONTROLS[i].label, "rebind", mnk::CONTROLS[i].about),
            Self::Reset => ("Reset controls to defaults", "now", "Restore all default Mouse & Keyboard settings and bindings in bindings.ini."),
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
        if act & CONFIRM != 0 {
            if !mnk::enabled() && !matches!(control, Control::Pad(_) | Control::Gyro(_)) {
                self.note = Some("Mouse & Keyboard inactive (check Enabled=1 or bindings.ini syntax).".into());
                return;
            }
            match control {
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
        let about = span(1, "Controller and mouse & keyboard.", Tone::Dim);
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
            if selected && self.rebind.is_some() {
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
            _ if self.rebind.is_some() => ("Press any keyboard key or Mouse1..Mouse5 to bind. Esc cancels; Delete clears.".to_owned(), Tone::Later),
            Control::Pad(_) => ("Applies until the game closes. The launcher keeps this choice for every start.".to_owned(), Tone::Now),
            Control::Gyro(Gyro::Calibration) => ("Calibration is for the active controller only. Keep the pad still.".into(), Tone::Now),
            Control::Gyro(_) => ("Applies immediately and saves to settings.ini.".into(), Tone::Now),
            Control::Bind(i) => (format!("Default: {}. Applies immediately and saves to bindings.ini.", mnk::CONTROLS[i].default_text), Tone::Now),
            _ => ("Applies immediately and saves to bindings.ini. Hotkeys: F5 on-foot, F6 cursor, F8 auto-center, [/] sens.".to_owned(), Tone::Now),
        };
        rows.extend(wrapped(&effect, EFFECT_ROWS, tone));
        let status = self.note.clone().unwrap_or_else(|| match mnk::bindings_path() {
            Some(path) => format!("File: {}", path.display()),
            None => "Inactive: Mouse & Keyboard disabled (LARP_MNK=0, Enabled=0, or invalid bindings.ini).".into(),
        });
        rows.push(row(Band::Plain, vec![span(1, tail(&status, usize::from(COLUMNS - 2)), Tone::Later)]));
        rows.push(rule());
        let hints = if self.rebind.is_some() {
            "Press key or Mouse1-5   Esc cancel   Delete clear"
        } else if self.edit.is_some() {
            "Left/Right choose   A/Enter set   B/Esc cancel"
        } else {
            "Up/Down move  Left/Right tab  Enter edit/rebind  Esc close  F10 hide"
        };
        rows.push(row(Band::Plain, vec![span(1, hints, Tone::Dim)]));
        Panel { columns: COLUMNS, rows }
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
        assert!(Gyro::Calibration.choices().0.is_empty());
    }
}
