//! A small card in the lower right corner with DLSS 5, colour and ray tracing options, so that the picture stays in sight while they change. By XUtility
//! (recompdev/tequila#448); its key, what it keeps and its adaptive resolution are changed here.
//!
//! There is no card unless `LARP_QUICK_CARD_KEY` names a key for it (`f2`, `f6`, `insert`, ...: those `overlay_key` can have). A key that a mod, another
//! panel or the screenshots have stays theirs, whatever the variable says: JF PC Native Controls opens its own menu with F2.
//!
//! While it shows, the arrows, Page Up, Page Down, Home and End are the card's and kept from the game. All others stay the game's.
//!
//! What a look, the clock, the frame rate, a slot or the comparison changes counts until the game ends. `settings.ini` gets only what the player
//! changes in a row, and with End all of the card's values, which go into the chosen slot as well (`dlss5_slots.ini`).
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use larp_game::settings::{SETTINGS, Setting, When};
use tequila_overlay::overlay::{self, Band, Panel, Row, Span, Tone};

use crate::render::frames;
use crate::settings;

type Pick = Option<usize>;

const VARIABLE: &str = "LARP_QUICK_CARD_KEY";
const PAGE_UP: u8 = 0x21;
const PAGE_DOWN: u8 = 0x22;
const END: u8 = 0x23;
const HOME: u8 = 0x24;
const LEFT: u8 = 0x25;
const UP: u8 = 0x26;
const RIGHT: u8 = 0x27;
const DOWN: u8 = 0x28;
/// The card's keys while it shows.
const KEYS: [u8; 8] = [PAGE_UP, PAGE_DOWN, END, HOME, LEFT, UP, RIGHT, DOWN];

/// 1-click live visual presets combining DLSS 5 + Color Grading.
struct LookPreset {
    name: &'static str,
    values: &'static [(&'static str, &'static str)],
}

const LOOK_PRESETS: [LookPreset; 9] = [
    LookPreset { name: "Custom", values: &[] },
    LookPreset {
        name: "Clean Day",
        values: &[
            ("neural_rendering", "on"),
            ("nr_style", "natural"),
            ("nr_intensity", "85%"),
            ("nr_structure", "60%"),
            ("nr_tone", "0%"),
            ("nr_skin", "auto"),
            ("yellow_filter", "20%"),
            ("upscaler_sharpener", "rcas"),
        ],
    },
    LookPreset {
        name: "Miami Sunset",
        values: &[
            ("neural_rendering", "on"),
            ("nr_style", "cinematic"),
            ("nr_intensity", "90%"),
            ("nr_structure", "60%"),
            ("nr_tone", "20%"),
            ("nr_skin", "auto"),
            ("yellow_filter", "60%"),
            ("upscaler_sharpener", "rcas"),
        ],
    },
    LookPreset {
        name: "Night Neon",
        values: &[
            ("neural_rendering", "on"),
            ("nr_style", "cinematic"),
            ("nr_intensity", "100%"),
            ("nr_structure", "70%"),
            ("nr_tone", "30%"),
            ("nr_skin", "auto"),
            ("yellow_filter", "0%"),
            ("upscaler_sharpener", "cas"),
        ],
    },
    LookPreset {
        name: "Natural Max",
        values: &[
            ("neural_rendering", "on"),
            ("nr_style", "natural"),
            ("nr_intensity", "100%"),
            ("nr_structure", "80%"),
            ("nr_tone", "10%"),
            ("nr_skin", "40%"),
            ("yellow_filter", "40%"),
            ("upscaler_sharpener", "rcas"),
        ],
    },
    LookPreset {
        name: "Golden Hour",
        values: &[
            ("neural_rendering", "on"),
            ("nr_style", "cinematic"),
            ("nr_intensity", "90%"),
            ("nr_structure", "65%"),
            ("nr_tone", "25%"),
            ("nr_skin", "30%"),
            ("yellow_filter", "75%"),
            ("upscaler_sharpener", "rcas"),
            ("gamma", "18"),
        ],
    },
    LookPreset {
        name: "Deep Neon",
        values: &[
            ("neural_rendering", "on"),
            ("nr_style", "cinematic"),
            ("nr_intensity", "100%"),
            ("nr_structure", "80%"),
            ("nr_tone", "40%"),
            ("nr_skin", "auto"),
            ("yellow_filter", "0%"),
            ("upscaler_sharpener", "cas"),
            ("gamma", "16"),
        ],
    },
    LookPreset {
        name: "Retro",
        values: &[
            ("neural_rendering", "on"),
            ("nr_style", "standard"),
            ("nr_intensity", "95%"),
            ("nr_structure", "55%"),
            ("nr_tone", "30%"),
            ("nr_skin", "auto"),
            ("yellow_filter", "50%"),
            ("upscaler_sharpener", "rcas"),
            ("gamma", "20"),
        ],
    },
    LookPreset {
        name: "True Natural",
        values: &[
            ("neural_rendering", "on"),
            ("nr_style", "natural"),
            ("nr_intensity", "75%"),
            ("nr_structure", "50%"),
            ("nr_tone", "0%"),
            ("nr_skin", "auto"),
            ("yellow_filter", "0%"),
            ("upscaler_sharpener", "rcas"),
            ("gamma", "15"),
        ],
    },
];

const SLOT_KEYS: [&str; 15] = [
    "neural_rendering",
    "neural_rendering_scale",
    "nr_style",
    "nr_preset",
    "nr_passes",
    "nr_color_tone",
    "nr_intensity",
    "nr_structure",
    "nr_tone",
    "nr_skin",
    "yellow_filter",
    "color_temperature",
    "upscaler_sharpening",
    "upscaler_sharpener",
    "gamma",
];

const ITEMS_DLSS5: [(&str, &str); 20] = [
    ("__look_preset", "Look Preset"),
    ("__auto_look", "Look by PC Clock"),
    ("__target_fps", "Target FPS"),
    ("__ab_compare", "A/B Compare"),
    ("__profile_slot", "Load Slot"),
    ("frame_generation", "Frame Gen"),
    ("neural_rendering", "Neural Rendering"),
    ("neural_rendering_scale", "NR Scale"),
    ("nr_style", "Style"),
    ("nr_preset", "Preset"),
    ("nr_passes", "NR Passes"),
    ("nr_color_tone", "NR Color Tone"),
    ("nr_intensity", "Intensity"),
    ("nr_structure", "Structure"),
    ("nr_tone", "Tone"),
    ("nr_skin", "Skin Detail"),
    ("yellow_filter", "Yellow Filter"),
    ("color_temperature", "Color Temp"),
    ("upscaler_sharpening", "Sharpening"),
    ("gamma", "Gamma"),
];

const ITEMS_PRO_RT: [(&str, &str); 13] = [
    ("upscaler_mode", "Upscaler Mode"),
    ("upscaler_sharpener", "Sharpener"),
    ("full_reflections", "Full Reflections"),
    ("ray_reconstruction", "Ray Reconst."),
    ("beer_rr", "Beer RR"),
    ("vipt", "Path Tracing (VIPT)"),
    ("standalone_rtao", "Standalone RTAO"),
    ("frame_rate", "Frame Rate Cap"),
    ("reflex", "NVIDIA Reflex"),
    ("exposure", "Exposure"),
    ("motion_blur", "Motion Blur"),
    ("vignette", "Vignette"),
    ("first_person", "First Person"),
];

/// Frames a second the game is to draw (0: the resolution of Neural Rendering stays as it is).
const TARGETS: [u32; 7] = [0, 30, 35, 40, 45, 50, 60];
const NR: &str = "neural_rendering";
const NR_SCALE: &str = "neural_rendering_scale";
const SLOTS: usize = 3;

static OPEN: AtomicBool = AtomicBool::new(false);

/// The key that `text` names, if the card can have it.
fn key_named(text: &str) -> Option<u8> {
    let def = SETTINGS.iter().find(|def| def.key == "overlay_key")?;
    let choice = def.choices.iter().find(|c| c.text.eq_ignore_ascii_case(text.trim()))?;
    Some(choice.value as u8).filter(|&vk| vk != 0)
}

fn own_key() -> Option<u8> {
    static KEY: OnceLock<Option<u8>> = OnceLock::new();
    *KEY.get_or_init(|| {
        let said = std::env::var(VARIABLE).ok()?;
        let key = key_named(&said);
        tracing::info!("quick card: {VARIABLE}={said}{}", if key.is_some() { "" } else { ": no key it can have, so there is no card" });
        key
    })
}

/// Whether somebody else has the key now. (Mods come and go later than the variable is read.)
fn taken(vk: u8) -> bool {
    let key = usize::from(vk);
    tequila_input::mod_key(key)
        || (vk == 0x73 && crate::mods::kerosene_menu())
        || (matches!(vk, 0x77 | 0x78) && tequila_input::fastermp_keys())
        || super::is_overlay_key(key)
        || crate::screenshot::is_key(key)
        || super::is_first_person_key(key, 0)
}

/// A key's message, while no menu is open: what the card's thread is to hear, if it is the card's. `first`: it was up before.
pub(super) fn wants(vk: usize, down: bool, first: bool) -> Option<Option<u8>> {
    let vk = u8::try_from(vk).ok()?;
    // (The menu's key opens it over the card too.)
    if super::is_menu_key(vk.into()) {
        return None;
    }
    let own = own_key() == Some(vk) && !taken(vk);
    if !own && !(is_open() && KEYS.contains(&vk)) {
        return None;
    }
    // (Held down, a key goes on through the rows, and does nothing else twice.)
    Some((down && (first || matches!(vk, UP | DOWN) && !own)).then_some(vk))
}

pub(super) fn is_open() -> bool {
    OPEN.load(Relaxed)
}

fn show(on: bool) {
    OPEN.store(on, Relaxed);
    let keys: &[u8] = if on { &KEYS } else { &[] };
    tequila_input::keep_from_game(keys);
}

fn def_of(key: &str) -> Option<&'static Setting> {
    SETTINGS.iter().find(|def| def.key == key)
}

/// What the player has chosen, and the place of what counts then among the choices, if it is one of them.
fn now(key: &str) -> Option<(Pick, Option<usize>, String)> {
    let shown = settings::shown().into_iter().find(|s| s.def.key == key)?;
    let choices = shown.def.choices;
    let (at, text) = match (&shown.fixed, shown.pick) {
        (Some((text, _)), _) => (None, text.clone()),
        (_, Some(at)) => (Some(at), choices.get(at)?.text.to_owned()),
        _ => (choices.iter().position(|c| c.text == shown.usual), shown.usual.clone()),
    };
    Some((shown.pick, at, text))
}

/// Until the game ends.
fn try_value(key: &str, value: &str) {
    if let Err(why) = settings::try_out(key, value) {
        tracing::debug!("quick card: {key} = {value}: {why}");
    }
}

/// The resolution of Neural Rendering that holds a frame rate: down from the player's in steps of 10%, not below 50%, and up to it again.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Adaptive {
    /// What the player had.
    was: Pick,
    base: usize,
    at: usize,
    least: usize,
    slow: u8,
    fast: u8,
}

impl Adaptive {
    const STEP: usize = 2;

    fn new(was: Pick, base: usize, least: usize) -> Self {
        Self { was, base, at: base, least: least.min(base), slow: 0, fast: 0 }
    }

    /// Another choice, after two slow or three fast looks in a row.
    fn turn(&mut self, fps: f64, target: f64) -> Option<usize> {
        self.slow = if fps < target * 0.93 { self.slow + 1 } else { 0 };
        self.fast = if fps > target * 1.12 { self.fast + 1 } else { 0 };
        let to = if self.slow >= 2 {
            self.at.saturating_sub(Self::STEP).max(self.least)
        } else if self.fast >= 3 {
            (self.at + Self::STEP).min(self.base)
        } else {
            return None;
        };
        (self.slow, self.fast) = (0, 0);
        (std::mem::replace(&mut self.at, to) != to).then_some(to)
    }
}

/// Of the lines of `dlss5_slots.ini` those of one slot.
fn slot_of(text: &str, slot: usize) -> Vec<(&'static str, &str)> {
    let mut of = None;
    let mut found = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix("[slot").and_then(|l| l.strip_suffix(']')) {
            of = name.parse().ok();
        } else if of == Some(slot + 1)
            && let Some((key, value)) = line.split_once('=')
            && let Some(key) = SLOT_KEYS.iter().find(|k| **k == key.trim())
        {
            found.push((*key, value.trim()));
        }
    }
    found
}

/// `text` with other values in one slot.
fn with_slot(text: &str, slot: usize, values: &[(&'static str, String)]) -> String {
    let mut all = String::new();
    for i in 0..SLOTS {
        let lines: Vec<String> = if i == slot {
            values.iter().map(|(key, value)| format!("{key}={value}\n")).collect()
        } else {
            slot_of(text, i).iter().map(|(key, value)| format!("{key}={value}\n")).collect()
        };
        if !lines.is_empty() {
            all += &format!("[slot{}]\n{}\n", i + 1, lines.concat());
        }
    }
    all
}

fn keep_slot(file: &Path, slot: usize, values: &[(&'static str, String)]) -> std::io::Result<()> {
    let text = match std::fs::read_to_string(file) {
        Err(why) if why.kind() != std::io::ErrorKind::NotFound => return Err(why),
        read => read.unwrap_or_default(),
    };
    let new = file.with_extension("ini.new");
    std::fs::write(&new, with_slot(&text, slot, values))?;
    std::fs::rename(new, file)
}

/// The card, on the panels' thread.
#[derive(Default)]
pub(super) struct Card {
    tab: usize,
    cursor: usize,
    look: usize,
    /// The look goes by the clock, and which one did last.
    clock: Option<usize>,
    target: usize,
    adaptive: Option<Adaptive>,
    slot: usize,
    /// What the comparison put aside.
    aside: Option<Vec<(&'static str, Pick)>>,
    looked: Option<(Instant, u64)>,
    fps: f64,
    note: &'static str,
}

impl Card {
    const EVERY: Duration = Duration::from_millis(1200);

    fn items(&self) -> &'static [(&'static str, &'static str)] {
        if self.tab == 0 { &ITEMS_DLSS5 } else { &ITEMS_PRO_RT }
    }

    /// One of the card's keys went down ([`wants`]).
    pub(super) fn key(&mut self, vk: u8) {
        self.note = "";
        let rows = self.items().len();
        if !is_open() {
            // (A key of an open card that came after it was closed.)
            if own_key() != Some(vk) {
                return;
            }
            show(true);
        } else if own_key() == Some(vk) {
            return self.close();
        } else {
            match vk {
                PAGE_UP => (self.tab, self.cursor) = (0, 0),
                PAGE_DOWN => (self.tab, self.cursor) = (1, 0),
                UP => self.cursor = (self.cursor + rows - 1) % rows,
                DOWN => self.cursor = (self.cursor + 1) % rows,
                LEFT => self.step(false),
                RIGHT => self.step(true),
                HOME => self.compare(),
                END => self.keep(),
                _ => return,
            }
        }
        self.paint();
    }

    fn close(&mut self) {
        // (Nobody is to play on with the comparison and wonder where it went.)
        self.back();
        show(false);
        overlay::hide_bottom();
    }

    /// Looks at the clock and the frame rate, now and then.
    pub(super) fn turn(&mut self, at: Instant) {
        let watches = self.clock.is_some() || self.target != 0;
        if !is_open() && !watches {
            self.looked = None;
            return;
        }
        let drawn = frames::now();
        let Some((before, count)) = self.looked else {
            self.looked = Some((at, drawn));
            return;
        };
        let took = at.saturating_duration_since(before);
        if took < Self::EVERY {
            return;
        }
        self.looked = Some((at, drawn));
        let new = drawn.saturating_sub(count);
        self.fps = new as f64 / took.as_secs_f64();
        if self.aside.is_none() {
            if let Some(last) = self.clock {
                let look = look_at(hour());
                if look != last {
                    self.clock = Some(look);
                    self.take_look(look);
                }
            }
            // (Not by a menu before the world, nor by a game that stands still.)
            if new > 4
                && frames::world_drawn()
                && let Some(adaptive) = &mut self.adaptive
                && let Some(to) = adaptive.turn(self.fps, TARGETS[self.target].into())
            {
                _ = settings::try_pick(NR_SCALE, Some(to));
            }
        }
        if is_open() {
            self.paint();
        }
    }

    fn take_look(&mut self, look: usize) {
        self.back();
        self.look = look;
        for &(key, value) in LOOK_PRESETS[look].values {
            try_value(key, value);
        }
    }

    /// Between the player's picture and the game's own, without Neural Rendering.
    fn compare(&mut self) {
        if self.aside.is_some() {
            return self.back();
        }
        let aside = [NR, "yellow_filter"].iter().filter_map(|&key| Some((key, now(key)?.0))).collect();
        self.aside = Some(aside);
        try_value(NR, "off");
        try_value("yellow_filter", "100%");
    }

    /// Ends the comparison.
    fn back(&mut self) {
        for (key, pick) in self.aside.take().into_iter().flatten() {
            _ = settings::try_pick(key, pick);
        }
    }

    fn aim(&mut self, target: usize) {
        if let Some(adaptive) = self.adaptive.take() {
            _ = settings::try_pick(NR_SCALE, adaptive.was);
        }
        self.target = target;
        if target != 0
            && let Some((was, Some(base), _)) = now(NR_SCALE)
            && let Some(least) = def_of(NR_SCALE).and_then(|def| def.choices.iter().position(|c| c.text == "50%"))
        {
            self.adaptive = Some(Adaptive::new(was, base, least));
        }
    }

    /// The card's values go into `settings.ini` and the slot.
    fn keep(&mut self) {
        self.back();
        // (The player's resolution, and not what the frame rate made of it for now.)
        let target = self.target;
        self.aim(0);
        let mut values = Vec::new();
        let mut kept = true;
        for key in SLOT_KEYS {
            let Some((pick, ..)) = now(key) else { continue };
            let Some(def) = def_of(key) else { continue };
            values.push((key, pick.map_or("default", |at| def.choices[at].text).to_owned()));
            // (What a variable fixes is not the card's.)
            if settings::shown().iter().any(|s| s.def.key == key && s.fixed.is_none()) {
                kept &= settings::choose(key, pick).inspect_err(|why| tracing::warn!("quick card: {key}: {why}")).is_ok();
            }
        }
        let slot = settings::home().ok_or_else(|| "there are no settings".to_owned())
            .and_then(|home| keep_slot(&home.join("dlss5_slots.ini"), self.slot, &values).map_err(|why| why.to_string()));
        if let Err(why) = &slot {
            tracing::warn!("quick card: slot {}: {why}", self.slot + 1);
        }
        self.note = if kept && slot.is_ok() { "saved" } else { "not saved" };
        self.aim(target);
    }

    fn load_slot(&mut self, slot: usize) {
        self.slot = slot;
        let Some(text) = settings::home().and_then(|home| std::fs::read_to_string(home.join("dlss5_slots.ini")).ok()) else { return };
        let values = slot_of(&text, slot);
        if values.is_empty() {
            return;
        }
        self.back();
        (self.look, self.clock) = (0, None);
        let target = self.target;
        self.aim(0);
        for (key, value) in values {
            try_value(key, value);
        }
        self.aim(target);
    }

    fn step(&mut self, on: bool) {
        let around = |at: usize, n: usize| if on { (at + 1) % n } else { (at + n - 1) % n };
        let (key, _) = self.items()[self.cursor];
        match key {
            "__look_preset" => {
                self.clock = None;
                self.take_look(around(self.look, LOOK_PRESETS.len()));
            }
            // (No look: the next turn takes the one of the hour.)
            "__auto_look" => self.clock = if self.clock.is_some() { None } else { Some(0) },
            "__target_fps" => self.aim(around(self.target, TARGETS.len())),
            "__ab_compare" => self.compare(),
            "__profile_slot" => self.load_slot(around(self.slot, SLOTS)),
            _ => {
                self.back();
                if key == NR_SCALE {
                    // (The player says it now.)
                    self.aim(0);
                }
                let (Some((_, at, _)), Some(def)) = (now(key), def_of(key)) else { return };
                let to = at.map_or(0, |at| around(at, def.choices.len()));
                if let Err(why) = settings::choose(key, Some(to)) {
                    tracing::warn!("quick card: {key}: {why}");
                    self.note = "not saved";
                }
                self.look = 0;
            }
        }
    }

    fn value(&self, key: &str) -> String {
        match key {
            "__look_preset" => LOOK_PRESETS[self.look].name.into(),
            "__auto_look" => if self.clock.is_some() { "on" } else { "off" }.into(),
            "__target_fps" if self.target == 0 => format!("off ({:.0})", self.fps),
            "__target_fps" => format!("{} (now {:.0})", TARGETS[self.target], self.fps),
            "__ab_compare" => if self.aside.is_some() { "game's own" } else { "yours" }.into(),
            "__profile_slot" if self.note.is_empty() => format!("{}", self.slot + 1),
            "__profile_slot" => format!("{} ({})", self.slot + 1, self.note),
            _ => {
                let later = def_of(key).is_some_and(|def| matches!(def.when, When::Start(_)));
                now(key).map_or_else(|| "-".into(), |(.., text)| if later { format!("{text} (next start)") } else { text })
            }
        }
    }

    fn panel(&self) -> Panel {
        let rows = self.items().iter().enumerate().map(|(i, &(key, label))| Row {
            band: if i == self.cursor { Band::Selected } else { Band::Plain },
            spans: vec![
                Span { column: 0, tone: Tone::Text, text: label.into() },
                Span { column: 1, tone: Tone::Value, text: self.value(key) },
            ],
        });
        Panel { columns: 52, rows: rows.collect(), tabs: vec!["DLSS 5".into(), "PRO / RT".into()], active_tab: self.tab }
    }

    fn paint(&self) {
        overlay::show_at_bottom(self.panel());
    }
}

/// The look for an hour of this PC's clock.
fn look_at(hour: u16) -> usize {
    match hour {
        7..17 => 1,
        17..20 => 5,
        _ => 6,
    }
}

fn hour() -> u16 {
    let mut at = windows_sys::Win32::Foundation::SYSTEMTIME::default();
    // SAFETY: Windows writes the time there.
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut at) };
    at.wHour
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_has_no_key_unless_one_is_named_and_leaves_a_mods_key_alone() {
        let _one = settings::alone();
        assert_eq!([key_named("F2"), key_named(" insert "), key_named("off"), key_named("f10"), key_named("s"), key_named("")],
            [Some(0x71), Some(0x2d), None, None, None, None]);
        if std::env::var_os(VARIABLE).is_none() {
            assert_eq!(own_key(), None);
            assert!((0..=0xff).all(|vk| wants(vk, true, true).is_none()), "without a key the card has none at all");
        }
        // F9 is the overlay's, and F2 a mod's from the moment it says so.
        assert!(taken(0x78));
        assert!(!taken(0x74));
        tequila_input::reserve_mod_key(5);
        assert!(taken(0x74));
    }

    #[test]
    fn the_menus_key_opens_the_menu_over_the_card_too() {
        use larp_game::settings::Target;
        let _one = settings::alone();
        OPEN.store(true, Relaxed);
        assert_eq!(wants(HOME.into(), true, true), Some(Some(HOME)));
        super::super::tequila::settings_are(Target::MenuKey, Some(f64::from(HOME)));
        assert_eq!((wants(HOME.into(), true, true), wants(END.into(), true, true)), (None, Some(Some(END))));
        super::super::tequila::settings_are(Target::MenuKey, None);
        OPEN.store(false, Relaxed);
    }

    #[test]
    fn what_moves_the_player_stays_the_games() {
        for key in *b"WASDQERF \t\r\x1b" {
            assert!(!KEYS.contains(&key));
        }
    }

    #[test]
    fn the_resolution_goes_down_to_half_and_back_to_the_players() {
        let choices = def_of(NR_SCALE).unwrap().choices;
        let place = |text: &str| choices.iter().position(|c| c.text == text).unwrap();
        let mut a = Adaptive::new(None, place("70%"), place("50%"));
        let mut run = |fps: f64, looks: usize| (0..looks).filter_map(|_| a.turn(fps, 60.0)).map(|to| choices[to].text).collect::<Vec<_>>();
        assert_eq!(run(40.0, 1), [""; 0], "one slow look is none");
        assert_eq!(run(60.0, 5), [""; 0]);
        assert_eq!(run(40.0, 9), ["60%", "50%"]);
        assert_eq!(run(62.0, 9), [""; 0]);
        assert_eq!(run(90.0, 20), ["60%", "70%"], "never above the player's");
        // One below it already stays.
        let mut low = Adaptive::new(Some(place("30%")), place("30%"), place("50%"));
        assert!((0..9).all(|_| low.turn(20.0, 60.0).is_none()));
    }

    #[test]
    fn a_slot_changes_alone() {
        let one = with_slot("", 0, &[(NR, "on".into()), ("gamma", "default".into())]);
        let both = with_slot(&one, 2, &[("gamma", "18".into())]);
        assert_eq!(slot_of(&both, 0), [(NR, "on"), ("gamma", "default")]);
        assert_eq!(slot_of(&both, 1), []);
        assert_eq!(slot_of(&both, 2), [("gamma", "18")]);
        assert_eq!(slot_of("[slot1]\nweather=rain\n[slotx]\ngamma=1\n", 0), [], "nothing the card does not have");
    }

    #[test]
    fn every_row_and_look_is_a_setting() {
        for (key, _) in ITEMS_DLSS5.iter().chain(&ITEMS_PRO_RT).filter(|(key, _)| !key.starts_with("__")) {
            assert!(def_of(key).is_some_and(|def| !def.choices.is_empty()), "{key}");
        }
        for (key, value) in LOOK_PRESETS.iter().flat_map(|look| look.values) {
            assert!(settings::named(key, value).is_ok(), "{key} = {value}");
        }
        assert!((0..24).all(|hour| look_at(hour) < LOOK_PRESETS.len()));
    }

    #[test]
    fn only_a_row_and_end_change_the_file() {
        let _one = settings::alone();
        let folder = std::env::temp_dir().join(format!("tequila-quick-card-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("settings.ini");
        let first = "[picture]\nneural_rendering = on\nyellow_filter = 40%\nneural_rendering_scale = 80%\n";
        std::fs::write(&file, first).unwrap();
        settings::load(file.clone());
        let read = || std::fs::read_to_string(&file).unwrap();
        let is = |key: &str| now(key).unwrap().2;
        let mut card = Card::default();

        card.compare();
        assert_eq!([is(NR), is("yellow_filter")], ["off", "100%"]);
        card.compare();
        assert_eq!([is(NR), is("yellow_filter")], ["on", "40%"]);
        card.compare();
        card.close();
        assert_eq!([is(NR), is("yellow_filter")], ["on", "40%"], "a closed card leaves no comparison behind");
        card.take_look(3);
        assert_eq!(is("yellow_filter"), "0%");
        card.aim(6);
        let adaptive = card.adaptive.as_mut().unwrap();
        let to = (0..2).find_map(|_| adaptive.turn(30.0, 60.0)).unwrap();
        settings::try_pick(NR_SCALE, Some(to)).unwrap();
        assert_eq!(is(NR_SCALE), "70%");
        assert_eq!(read(), first, "nothing of this is written");

        card.keep();
        assert_eq!(card.note, "saved");
        assert!(read().contains("yellow_filter = 0%") && read().contains("neural_rendering_scale = 80%"), "{}", read());
        card.aim(0);
        assert_eq!(is(NR_SCALE), "80%");

        card.cursor = ITEMS_DLSS5.iter().position(|(key, _)| *key == "yellow_filter").unwrap();
        card.step(true);
        assert!(read().contains("yellow_filter = 5%"));
        card.load_slot(0);
        assert_eq!(is("yellow_filter"), "0%");
        assert!(read().contains("yellow_filter = 5%"), "a slot that is looked at is not written");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
