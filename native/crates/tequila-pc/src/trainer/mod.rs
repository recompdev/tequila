//! The trainer (F1 > Trainer): switches and one-shot actions on the player,
//! their vehicle, the police, the world and teleports, build 1.0.2.1 only.
//!
//! Everything it does is a call of the title's own script functions, made
//! after the script update on the title's script thread (`crate::scripthook`).
//! Each function is called by its RVA in 1.0.2.1 once the hash its
//! argument-count guard names matched ([`install`]); a function that does
//! not match is never called, and the actions that need it do nothing.
//!
//! - A switch ([`Def::toggle`]) is put on when it is turned on and again
//!   every two seconds while it is on (or every update, for the ones the
//!   title resets each frame), and put back when it is turned off.
//! - An action runs once, at the next script update after it was asked for
//!   (F1, a key, or a pad binding: [`fire`]).
//!
//! The switches' states and the keys bound to the actions are kept in
//! `trainer.ini` beside `settings.ini` ([`rows`]):
//! [`config_text`] and [`parse_config`]. The safe switches (`rows::KEPT_AT_START`) come back on at each run as the file kept them; every other switch starts off.
//!
//! Ported from Darner's `trainer.rs`, there from others (credited in NOTICE.md, GPL-3.0-or-later): the options, the script
//! functions each one calls and their arguments, the flags and values used.

use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::scripthook::{self, Native};

mod camera;

mod direct;
pub(crate) mod drive;
mod more;
pub(crate) mod replay;
pub(crate) mod rows;
mod tracker;
pub(crate) mod vehicles;
mod weapons;

pub(crate) use vehicles::CLASSES as VEHICLE_CLASSES;
pub(crate) use weapons::{CLASSES as WEAPON_CLASSES, LOADOUTS, WeaponClass};

/// Where a row is in F1's Trainer tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Player,
    Weapons,
    Vehicle,
    Police,
    World,
    Teleport,
    Spawn,
    Money,
    Character,
    Camera,
    Story,
}

impl Section {
    pub const ALL: [Section; 11] = [
        Section::Player,
        Section::Weapons,
        Section::Vehicle,
        Section::Police,
        Section::World,
        Section::Teleport,
        Section::Spawn,
        Section::Money,
        Section::Character,
        Section::Camera,
        Section::Story,
    ];

    /// The section's locale key.
    pub fn locale_key(self) -> &'static str {
        match self {
            Section::Player => "trainer.section.player",
            Section::Police => "trainer.section.police",
            Section::Vehicle => "trainer.section.vehicle",
            Section::World => "trainer.section.world",
            Section::Teleport => "trainer.section.teleport",
            Section::Weapons => "trainer.section.weapons",
            Section::Spawn => "trainer.section.spawn",
            Section::Money => "trainer.section.money",
            Section::Character => "trainer.section.character",
            Section::Camera => "trainer.section.camera",
            Section::Story => "trainer.section.story",
        }
    }
}

/// One option: its key (in `trainer.ini`, the locale keys
/// `trainer.<key>.label` / `.about`, and pad bindings' `trainer:<key>`), its
/// section and whether it is a switch (else a one-shot action).
#[derive(Clone, Copy, Debug)]
pub struct Def {
    pub key: &'static str,
    pub section: Section,
    pub toggle: bool,
}

const fn t(key: &'static str, section: Section) -> Def {
    Def { key, section, toggle: true }
}

const fn a(key: &'static str, section: Section) -> Def {
    Def { key, section, toggle: false }
}

use Section::{
    Camera as K, Character as H, Money as D, Player as P, Police as C, Story as S, Teleport as T, Vehicle as V, Weapons as G,
    World as W,
};

/// Every option, in F1's order.
pub const ACTIONS: &[Def] = &[
    t("invincible", P),
    a("heal", P),
    t("infinite_stamina", P),
    a("ragdoll", P),
    t("no_ragdoll", P),
    t("no_fall_damage", P),
    t("infinite_focus", P),
    t("fast_regen", P),
    a("proofs", P),
    t("bulletproof", P),
    t("fireproof", P),
    t("explosion_proof", P),
    t("stagger_proof", P),
    t("never_drown", P),
    t("super_strength", P),
    a("visibility", P),
    t("see_through", P),
    t("invisible", P),
    t("noclip", P),
    t("fly", P),
    a("all_off", P),
    t("infinite_ammo", G),
    a("damage", G),
    t("one_hit_kill", G),
    t("more_damage", G),
    t("fire_ammo", G),
    t("explosive_ammo", G),
    t("no_weapon_wear", G),
    a("clean_weapon", G),
    a("fix_vehicle", V),
    a("flip", V),
    t("auto_flip", V),
    a("boost", V),
    a("stop_vehicle", V),
    t("freeze_vehicle", V),
    a("refuel", V),
    a("make_filthy", V),
    t("invincible_vehicle", V),
    t("auto_repair", V),
    t("no_dents", V),
    t("tyres_never_burst", V),
    t("always_clean", V),
    t("infinite_fuel", V),
    t("unlimited_nitrous", V),
    a("engine", V),
    a("lights", V),
    a("doors", V),
    a("hazards", V),
    a("sirens", V),
    a("lock_vehicle", V),
    t("neon", V),
    t("invisible_vehicle", V),
    t("seatbelt", V),
    a("radio_next", V),
    a("remove_tracker", V),
    a("clear_wanted", C),
    a("wanted", C),
    a("wanted_up", C),
    a("max_wanted", C),
    t("never_wanted", C),
    t("police_ignore", C),
    t("everyone_ignores", C),
    t("no_random_police", C),
    a("suspect", C),
    a("suspect_up", C),
    a("suspect_down", C),
    t("lock_suspect_stars", C),
    a("time_of_day", W),
    t("sync_clock", W),
    a("weather", W),
    a("weather_rain", W),
    a("wind", W),
    a("weather_cycle", W),
    a("waves", W),
    a("sea_level", W),
    a("area_clear", W),
    t("no_people", W),
    t("no_traffic", W),
    t("keep_area_clear", W),
    a("reveal_map", W),
    a("nuke_waypoint", W),
    a("waypoint", T),
    t("auto_waypoint", T),
    a("objective", T),
    a("nearest_road", T),
    a("nearest_vehicle", T),
    a("forward_5", T),
    a("go_back", T),
    a("save_position", T),
    a("load_position", T),
    a("add_cash", D),
    a("add_cash_10k", D),
    a("add_cash_100k", D),
    a("add_cash_1m", D),
    a("switch_character", H),
    a("jason_profile", H),
    a("lucia_profile", H),
    a("wetness", H),
    a("wet_all", H),
    a("wet_skin", H),
    a("wet_hair", H),
    a("wet_clothes", H),
    a("dry_off", H),
    t("hide_me", H),
    a("fly_camera", K),
    t("free_camera", K),
    t("hide_hud", K),
    t("night_vision", K),
    a("screen_look_next", K),
    t("skip_cutscenes", S),
    t("auto_skip_fail", S),
];

const _: () = assert!(ACTIONS.len() <= 128, "the switches are bits of a u128");

/// A row that puts several options on one, picked with left and right (Menyoo's way): the
/// options under it keep their names, so `trainer.ini`'s switches and keys bound to them
/// still work, but F1 lists only the row.
pub struct Group {
    /// The row's option.
    pub key: &'static str,
    /// Held: each pick is a set of switches, on while picked (the first, none, is off).
    /// Otherwise each pick is an action Enter runs.
    pub held: bool,
    pub picks: &'static [&'static [&'static str]],
}

pub const GROUPS: &[Group] = &[
    Group { key: "ragdoll", held: true, picks: &[&[], &["no_ragdoll", "stagger_proof"]] },
    Group { key: "proofs", held: true, picks: &[&[], &["bulletproof"], &["fireproof"], &["explosion_proof"], &["bulletproof", "fireproof", "explosion_proof"]] },
    Group { key: "visibility", held: true, picks: &[&[], &["see_through"], &["invisible"]] },
    Group { key: "damage", held: true, picks: &[&[], &["more_damage"], &["one_hit_kill"]] },
    Group { key: "area_clear", held: true, picks: &[&[], &["no_people"], &["no_traffic"], &["keep_area_clear"]] },
    Group { key: "fly_camera", held: true, picks: &[&[], &["free_camera"], &["fly"]] },
    Group { key: "add_cash", held: false, picks: &[&["add_cash_10k"], &["add_cash_100k"], &["add_cash_1m"]] },
    Group { key: "wetness", held: false, picks: &[&["wet_all"], &["wet_skin"], &["wet_hair"], &["wet_clothes"], &["dry_off"]] },
    Group { key: "wanted", held: false, picks: &[&["wanted_up"], &["max_wanted"]] },
    Group { key: "suspect", held: false, picks: &[&["suspect_up"], &["suspect_down"]] },
];

/// The pick of each row of [`GROUPS`] that runs an action (a held row's pick is its switches).
static GROUP_PICK: [AtomicUsize; 16] = [const { AtomicUsize::new(0) }; 16];

/// Option `i`'s row of [`GROUPS`], if it is one.
pub fn group_of(i: usize) -> Option<usize> {
    let key = ACTIONS.get(i)?.key;
    GROUPS.iter().position(|g| g.key == key)
}

/// Whether option `i` is under a row of [`GROUPS`] (F1 lists the row, not it).
pub fn in_group(i: usize) -> bool {
    let Some(key) = ACTIONS.get(i).map(|d| d.key) else { return false };
    GROUPS.iter().any(|g| g.picks.iter().any(|p| p.contains(&key)))
}

/// Switch bits of `keys`.
fn bits_of(keys: &[&str]) -> u128 {
    keys.iter().fold(0, |m, k| m | 1 << idx(k))
}

/// Row `g`'s pick: a held row's from the switches on (`on`), the first set they match
/// exactly, else the last (all) when any is on.
fn group_pick(g: usize, on: u128) -> usize {
    let row = &GROUPS[g];
    if !row.held {
        return GROUP_PICK[g].load(Ordering::Relaxed) % row.picks.len();
    }
    let mine = on & row.picks.iter().fold(0, |m, p| m | bits_of(p));
    row.picks.iter().position(|p| bits_of(p) == mine).unwrap_or(if mine == 0 { 0 } else { row.picks.len() - 1 })
}

/// Row `g` set to pick `to`: a held row's switches turned to that set's.
fn set_group(g: usize, to: usize) {
    let row = &GROUPS[g];
    let to = to % row.picks.len();
    if row.held {
        ON.with(|b| *b = group_bits(g, to, *b));
    } else {
        GROUP_PICK[g].store(to, Ordering::Relaxed);
    }
}

/// Switches `on` with held row `g`'s set to pick `to`'s (the others' left as they are).
fn group_bits(g: usize, to: usize, on: u128) -> u128 {
    let row = &GROUPS[g];
    let all = row.picks.iter().fold(0, |m, p| m | bits_of(p));
    (on & !all) | bits_of(row.picks[to % row.picks.len()])
}

/// Row `g`'s picks' names.
fn group_names(g: usize) -> Vec<String> {
    let row = &GROUPS[g];
    (0..row.picks.len())
        .map(|k| {
            if row.held && k == 0 {
                larp_core::i18n::text("menu.choice.off").to_owned()
            } else {
                larp_core::i18n::text(&format!("trainer.{}.pick{k}", row.key)).to_owned()
            }
        })
        .collect()
}

/// An option's index by its key.
pub fn action_index(key: &str) -> Option<usize> {
    let key = key.trim();
    ACTIONS.iter().position(|d| d.key.eq_ignore_ascii_case(key))
}

fn idx(key: &str) -> usize {
    action_index(key).expect("a trainer option")
}

/// The weathers the weather actions step through, by the title's type hash: the title's own
/// first (0). Picked from the title's 168 types by what each does in game (1.0.2.1): the
/// rain rows are the types that make rain at full strength, several have no known name.
/// They are set without the title's aliases ([`without_weather_aliases`]), which turn
/// "rain", "drizzle" and "thunder" into dry backgrounds.
pub const WEATHERS: [u32; 13] = [
    0,
    0x614a_1f91, // sunny
    0x7447_68b7, // am_clouds
    0xcd48_9a71, // am_overcast_light
    0xbb89_8d2d, // overcast
    0x600e_b461, // am_misty
    0xd61b_de01, // fog
    0x1fe6_d881, // am_haze
    0x1a53_7e25, // am_drizzle
    0x2392_c7ac, // type 148: wind and rain
    0x4827_7893, // type 118: rain with thunder and lightning
    0x0365_3f47, // am_hurricane
    0xb17f_6111, // sandstorm
];
/// How many of [`WEATHERS`] are stepped through.
const WEATHER_STEPS: usize = WEATHERS.len();
/// What the weather rows and the note after a step call each of the [`WEATHERS`].
const WEATHER_NAMES: [&str; WEATHER_STEPS] = [
    "the game's own", "Sunny", "Clouds", "Light overcast", "Overcast", "Misty", "Fog", "Haze", "Rain", "Heavy rain", "Thunderstorm", "Hurricane", "Sandstorm",
];
/// The Weather row's list (indices into [`WEATHERS`]): the title's own, then fair weather to
/// storms.
const WEATHER_GROUPS: [&[usize]; 1] = [&[0, 1, 2, 3, 4, 7, 5, 6, 8, 9, 10, 11, 12]];
/// How much rain each of [`WEATHERS`] makes fall at once ([`rain_override`]; 0: none of the
/// trainer's, the weather's own). The title's rain otherwise builds up over minutes, and some
/// of its rainy types never start it.
const WEATHER_RAIN: [f32; WEATHER_STEPS] = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 0.0];
/// A weather picked on a weather row, for the script thread to set (`usize::MAX`: none).
static WEATHER_PICK: AtomicUsize = AtomicUsize::new(usize::MAX);

// --- State shared with the input and menu threads ---

/// The script functions matched and the update hooked.
static READY: AtomicBool = AtomicBool::new(false);
/// A bit per [`ACTIONS`] index, shared between threads.
struct Bits(Mutex<u128>);

impl Bits {
    const fn new() -> Bits {
        Bits(Mutex::new(0))
    }
    fn with<R>(&self, f: impl FnOnce(&mut u128) -> R) -> R {
        f(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
    fn load(&self) -> u128 {
        self.with(|b| *b)
    }
    fn store(&self, v: u128) {
        self.with(|b| *b = v);
    }
    /// Sets the bits to `v`, giving what they were.
    fn swap(&self, v: u128) -> u128 {
        self.with(|b| std::mem::replace(b, v))
    }
}

/// The switches wanted on, bit per [`ACTIONS`] index.
static ON: Bits = Bits::new();
/// The actions asked for and not run yet, bit per index.
static ASKED: Bits = Bits::new();
/// The key bound to each option (a Windows virtual key; 0: none).
static KEYS: [AtomicU16; 128] = [const { AtomicU16::new(0) }; 128];
/// The weather picked by the weather actions (an index into [`WEATHERS`]).
static WEATHER: AtomicUsize = AtomicUsize::new(0);
/// What the last action did, for F1.
static LAST: Mutex<String> = Mutex::new(String::new());
/// Don't tempt me: the trainer does nothing and F1 has no Trainer tab (`trainer.ini`'s
/// `dont_tempt_me`, set back to `off` there only).
static LOCKED: AtomicBool = AtomicBool::new(false);
/// A vehicle asked for (its model key; 0: none), made at the next script update.
static SPAWN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// The weapon asked for (`WEAPON_CLASSES`' id), 0 when none is.
static GIVE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// The loadout being given (`LOADOUTS`' index), its next weapon, and whether any was taken;
/// one weapon a script update, as the title commits each add a tick or two later.
static LOADOUT: Mutex<Option<(usize, usize, bool)>> = Mutex::new(None);
/// The vehicle being spawned (its model key) and how far it got ([`SpawnStage`]).
static SPAWN_KEY: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static SPAWN_STAGE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// How far the vehicle asked for got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpawnStage {
    /// Waiting for the next script update.
    Asked = 1,
    /// Its model loading.
    Loading = 2,
    /// Made, being put on the ground and given to the player.
    Placing = 3,
}

/// The vehicle being spawned (its model key) and how far it got; none when none is.
pub fn spawn_stage() -> Option<(u64, SpawnStage)> {
    let stage = match SPAWN_STAGE.load(Ordering::Relaxed) {
        1 => SpawnStage::Asked,
        2 => SpawnStage::Loading,
        3 => SpawnStage::Placing,
        _ => return None,
    };
    Some((SPAWN_KEY.load(Ordering::Relaxed), stage))
}

pub(crate) fn set_spawn_stage(stage: Option<SpawnStage>) {
    SPAWN_STAGE.store(stage.map_or(0, |s| s as u8), Ordering::Relaxed);
}

/// Whether Don't tempt me is on.
pub fn locked() -> bool {
    LOCKED.load(Ordering::Relaxed)
}

/// Turns Don't tempt me on or off (on: every switch off as well).
pub fn set_locked(on: bool) {
    LOCKED.store(on, Ordering::Relaxed);
    if on {
        set_switches(0);
        ASKED.store(0);
        SPAWN.store(0, Ordering::Relaxed);
    }
}

/// Asks for a vehicle of model `key` (`VEHICLE_CLASSES`) in front of the player.
pub fn spawn_vehicle(key: u64) {
    if !locked() {
        SPAWN_KEY.store(key, Ordering::Relaxed);
        set_spawn_stage(Some(SpawnStage::Asked));
        SPAWN.store(key, Ordering::Relaxed);
    }
}

/// Explosions asked for by a scene: where, which kind and how strong.
static BLASTS: Mutex<Vec<([f32; 3], u64, f32)>> = Mutex::new(Vec::new());

/// An explosion there at the next script update, for a test scene.
pub(crate) fn blast(at: [f32; 3], kind: u64, scale: f32) {
    BLASTS.lock().unwrap_or_else(|e| e.into_inner()).push((at, kind, scale));
}

/// Shots asked for by a scene: from where, to where and of which weapon.
static BULLETS: Mutex<Vec<([f32; 3], [f32; 3], u32)>> = Mutex::new(Vec::new());

/// A shot from there to there at the next script update, for a test scene.
pub(crate) fn bullet(from: [f32; 3], to: [f32; 3], weapon: u32) {
    BULLETS.lock().unwrap_or_else(|e| e.into_inner()).push((from, to, weapon));
}

/// Asks for weapon `id` (`WEAPON_CLASSES`) to be given to the player.
pub fn give_weapon(id: u32) {
    if !locked() {
        GIVE.store(id, Ordering::Relaxed);
    }
}

/// Asks for loadout `set` (`LOADOUTS`) to be given to the player, weapon by weapon.
pub fn give_loadout(set: usize) {
    if !locked() && set < LOADOUTS.len() {
        *LOADOUT.lock().unwrap_or_else(|e| e.into_inner()) = Some((set, 0, false));
    }
}

/// Gives the loadout's next weapon; when it was the last (or the give can't be made), the note.
fn give_loadout_step() {
    let mut l = LOADOUT.lock().unwrap_or_else(|e| e.into_inner());
    let Some((set, next, any)) = *l else { return };
    let weapons = LOADOUTS[set].weapons;
    let said = direct::give_weapon(weapons[next]);
    if said != "trainer.done.weapon_given" && said != "trainer.done.weapon_refused" {
        *l = None;
        note(said.to_owned());
        return;
    }
    let any = any || said == "trainer.done.weapon_given";
    if next + 1 < weapons.len() {
        *l = Some((set, next + 1, any));
    } else {
        *l = None;
        note(if any { "trainer.done.loadout_given" } else { "trainer.done.loadout_refused" }.to_owned());
    }
}
/// Keys held at the last poll.
static KEYS_DOWN: Mutex<Vec<u8>> = Mutex::new(Vec::new());
/// Script functions that matched, bit per [`N`].
static MATCHED: [AtomicBool; COUNT] = [const { AtomicBool::new(false) }; COUNT];

/// Whether the trainer can act (build 1.0.2.1, the script update hooked).
pub fn ready() -> bool {
    READY.load(Ordering::Acquire)
}

/// Hooks the title's script update and checks the trainer's script functions.
///
/// # Safety
/// The program of build [`crate::title::BUILD`] is mapped at `base`, and nothing of it runs yet.
pub unsafe fn install(base: usize) {
    // SAFETY: by contract.
    unsafe { scripthook::install(crate::title::BUILD, base) };
    tequila_input::flight::first_ask(key_poll);

    if !scripthook::hooked() {
        tracing::info!("trainer: off (the script update is not hooked; build 1.0.2.1 only)");
        return;
    }
    let mut missing = 0;
    for (i, native) in TABLE.iter().enumerate() {
        let ok = scripthook::check(std::slice::from_ref(native));
        MATCHED[i].store(ok, Ordering::Relaxed);
        missing += usize::from(!ok);
    }
    // Without the player there is nothing to act on.
    if !MATCHED[N::PlayerPedId as usize].load(Ordering::Relaxed) {
        tracing::warn!("trainer: off (the player function did not match)");
        return;
    }
    READY.store(true, Ordering::Release);
    tracing::info!(functions = COUNT, missing, "trainer: on");
}

/// Whether switch `i` is on.
pub fn is_on(i: usize) -> bool {
    ON.load() >> i & 1 == 1
}

/// Turns switch `i` on or off.
pub fn set_on(i: usize, on: bool) {
    if ACTIONS.get(i).is_some_and(|d| d.toggle) {
        ON.with(|b| if on { *b |= 1 << i } else { *b &= !(1 << i) });
    }
}

/// The switches on, as bits.
pub fn switches() -> u128 {
    ON.load()
}

/// Sets every switch from bits (only the switches' bits are kept).
pub fn set_switches(bits: u128) {
    ON.store(bits & toggle_mask());
}

fn toggle_mask() -> u128 {
    ACTIONS.iter().enumerate().filter(|(_, d)| d.toggle).fold(0, |m, (i, _)| m | 1 << i)
}

/// Runs option `i`: a switch is flipped, an action asked for (it runs at the
/// next script update). Safe from any thread; does nothing for an unknown `i`.
pub fn fire(i: usize) {
    let Some(d) = ACTIONS.get(i).filter(|_| !locked()) else { return };
    if let Some(g) = group_of(i) {
        // A held row steps to its next pick; another runs the action picked.
        let row = &GROUPS[g];
        let at = group_pick(g, ON.load());
        if row.held {
            set_group(g, at + 1);
            note(format!("{} {}", d.key, (at + 1) % row.picks.len()));
        } else if let Some(&key) = row.picks[at].first() {
            ASKED.with(|b| *b |= 1 << idx(key));
        }
        return;
    }
    if d.key == "all_off" {
        // Every switch off at once (their frame puts back what each changed); keys stay.
        ON.store(0);
        note("trainer.done.all_off".to_owned());
        return;
    }
    if d.toggle {
        let was = ON.with(|b| {
            *b ^= 1 << i;
            *b >> i & 1 == 0
        });
        note(format!("{} {}", d.key, if was { "off" } else { "on" }));
    } else {
        ASKED.with(|b| *b |= 1 << i);
    }
}

fn note(text: String) {
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = text;
}

/// What the last action did (its locale key, or a switch's key and state).
pub fn last() -> String {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The text of the last action's result `last` (a locale key): a weather step names the
/// weather it picked, `weather` (an index into [`WEATHERS`]).
pub fn last_text(last: &str, weather: usize) -> String {
    if last == "trainer.done.weather" {
        larp_core::i18n::format(last, &[&WEATHER_NAMES[weather % WEATHER_STEPS]])
    } else if last == "trainer.done.rain" {
        larp_core::i18n::format(last, &[&rain_name(RAIN_STRENGTH.load(Ordering::Relaxed))])
    } else if let Some(row) = ROWS.iter().find(|r| r.done == last) {
        larp_core::i18n::format(last, &[&(row.name)(row.pick.load(Ordering::Relaxed) % row.steps)])
    } else {
        larp_core::i18n::text(last).to_owned()
    }
}

/// A key combination's modifiers, above its virtual key (the low byte).
pub const CTRL: u16 = 1 << 8;
pub const SHIFT: u16 = 1 << 9;
pub const ALT: u16 = 1 << 10;

/// Which modifier a key is (Ctrl, Shift or Alt, either side), or 0.
pub fn modifier_of(vk: u8) -> u16 {
    match vk {
        0x11 | 0xA2 | 0xA3 => CTRL,
        0x10 | 0xA0 | 0xA1 => SHIFT,
        0x12 | 0xA4 | 0xA5 => ALT,
        _ => 0,
    }
}

/// The modifiers held in `down`, but `vk`'s own (Shift alone is bound as a key).
pub fn modifiers_held(down: &[u8], vk: u8) -> u16 {
    down.iter().fold(0, |m, &k| m | modifier_of(k)) & !modifier_of(vk)
}

/// A key combination as `trainer.ini` keeps it: `Ctrl+Shift+H`.
pub fn combo_name(k: u16, key_name: impl Fn(u8) -> String) -> String {
    let mut out = String::new();
    for (bit, name) in [(CTRL, "Ctrl+"), (SHIFT, "Shift+"), (ALT, "Alt+")] {
        if k & bit != 0 {
            out.push_str(name);
        }
    }
    out + &key_name(k as u8)
}

/// One written as [`combo_name`] does (any case; a lone `Ctrl` is the key).
pub fn parse_combo(text: &str, parse_key: impl Fn(&str) -> Option<u8>) -> Option<u16> {
    let parts: Vec<&str> = text.split('+').map(str::trim).collect();
    let (last, mods) = parts.split_last()?;
    let mut k = u16::from(parse_key(last).filter(|&vk| vk != 0)?);
    for m in mods {
        k |= match m.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => CTRL,
            "shift" => SHIFT,
            "alt" => ALT,
            _ => return None,
        };
    }
    Some(k)
}

/// The key combination bound to option `i` (0: none).
pub fn key(i: usize) -> u16 {
    KEYS.get(i).map_or(0, |k| k.load(Ordering::Relaxed))
}

/// The option bound to key combination `k`, but `except`.
pub fn key_owner(k: u16, except: usize) -> Option<usize> {
    (k != 0).then(|| (0..ACTIONS.len()).find(|&j| j != except && key(j) == k)).flatten()
}

/// Binds `vk` (0: none) to option `i`; a key bound to another option leaves it.
pub fn set_key(i: usize, vk: u16) {
    if i >= ACTIONS.len() {
        return;
    }
    if vk != 0 {
        for (j, k) in KEYS.iter().enumerate().take(ACTIONS.len()) {
            if j != i && k.load(Ordering::Relaxed) == vk {
                k.store(0, Ordering::Relaxed);
            }
        }
    }
    KEYS[i].store(vk, Ordering::Relaxed);
}

/// One poll of the keyboard (`down`: the keys held): a bound key's press runs
/// its option. Returns the bound keys held, which the title is not given.
/// While `menu_open` nothing runs and nothing is taken.
pub fn key_poll(down: &[u8], menu_open: bool) -> Vec<u8> {
    let bound: Vec<(usize, u16)> = (0..ACTIONS.len()).map(|i| (i, key(i))).filter(|&(_, k)| k != 0).collect();
    let mut before = KEYS_DOWN.lock().unwrap_or_else(|e| e.into_inner());
    if menu_open || bound.is_empty() || locked() {
        *before = down.to_vec();
        return Vec::new();
    }
    let (fired, taken) = key_edges(&bound, &before, down);
    *before = down.to_vec();
    drop(before);
    for i in fired {
        fire(i);
    }
    taken
}

/// The options whose key went down since `before` with exactly its
/// modifiers held, and the bound keys held (with their modifiers, or alone).
fn key_edges(bound: &[(usize, u16)], before: &[u8], down: &[u8]) -> (Vec<usize>, Vec<u8>) {
    let fits = |k: u16| modifiers_held(down, k as u8) == k & !0xFF;
    let fired = bound
        .iter()
        .filter(|&&(_, k)| down.contains(&(k as u8)) && !before.contains(&(k as u8)) && fits(k))
        .map(|&(i, _)| i)
        .collect();
    let mut taken: Vec<u8> = bound
        .iter()
        .filter(|&&(_, k)| down.contains(&(k as u8)) && (k & !0xFF == 0 || fits(k)))
        .map(|&(_, k)| k as u8)
        .collect();
    taken.dedup();
    (fired, taken)
}

/// `trainer.ini`'s text: each switch's state and each option's key.
pub fn config_text(switches: u128, keys: &[u16], key_name: impl Fn(u8) -> String) -> String {
    let mut out = String::from("; Tequila's trainer (F1 > Trainer): Don't tempt me, the switches, then the key of each option.\n");
    out.push_str("[trainer]\n; on: F1 has no Trainer tab and the trainer does nothing. Set it to off here to have them back.\n");
    out.push_str(&format!("dont_tempt_me = {}\n", if locked() { "on" } else { "off" }));
    out.push_str("[switches]\n");
    for (i, d) in ACTIONS.iter().enumerate().filter(|(_, d)| d.toggle) {
        out.push_str(&format!("{} = {}\n", d.key, if switches >> i & 1 == 1 { "on" } else { "off" }));
    }
    out.push_str("[keys]\n");
    for (i, d) in ACTIONS.iter().enumerate() {
        let k = keys.get(i).copied().unwrap_or(0);
        out.push_str(&format!("{} = {}\n", d.key, if k == 0 { "none".to_owned() } else { combo_name(k, &key_name) }));
    }
    out
}

/// Reads `trainer.ini`'s text: the switches on and each option's key (unknown
/// keys and values are passed over; a key given twice stays on the last).
pub fn parse_config(text: &str, parse_key: impl Fn(&str) -> Option<u8>) -> (u128, Vec<u16>) {
    let mut on = 0u128;
    let mut keys = vec![0u16; ACTIONS.len()];
    let mut section = "";
    for line in text.trim_start_matches('\u{FEFF}').lines() {
        let line = line.split([';', '#']).next().unwrap_or("").trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = match name.trim().to_ascii_lowercase().as_str() {
                "keys" => "keys",
                "trainer" => "trainer",
                _ => "switches",
            };
            continue;
        }
        if section == "trainer" {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let Some(i) = action_index(k) else { continue };
        let v = v.trim();
        if section == "keys" {
            let vk = if v.is_empty() || v.eq_ignore_ascii_case("none") { 0 } else { parse_combo(v, &parse_key).unwrap_or(0) };
            if vk != 0 {
                keys.iter_mut().filter(|x| **x == vk).for_each(|x| *x = 0);
            }
            keys[i] = vk;
        } else if ACTIONS[i].toggle {
            match v.to_ascii_lowercase().as_str() {
                "on" | "1" | "true" | "yes" => on |= 1 << i,
                "off" | "0" | "false" | "no" => on &= !(1 << i),
                _ => {}
            }
        }
    }
    (on, keys)
}

/// Whether `trainer.ini`'s text has Don't tempt me on.
pub fn parse_locked(text: &str) -> bool {
    let mut in_trainer = false;
    for line in text.trim_start_matches('\u{FEFF}').lines() {
        let line = line.split([';', '#']).next().unwrap_or("").trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            in_trainer = name.trim().eq_ignore_ascii_case("trainer");
        } else if in_trainer
            && let Some((k, v)) = line.split_once('=')
            && k.trim().eq_ignore_ascii_case("dont_tempt_me")
        {
            return matches!(v.trim().to_ascii_lowercase().as_str(), "on" | "1" | "true" | "yes");
        }
    }
    false
}

/// Puts a read `trainer.ini` in place.
pub fn apply_config(switches: u128, keys: &[u16]) {
    set_switches(switches);
    for (i, k) in KEYS.iter().enumerate() {
        k.store(keys.get(i).copied().unwrap_or(0), Ordering::Relaxed);
    }
}

/// The weather picked by the weather actions (an index into [`WEATHERS`]).
pub fn weather() -> usize {
    WEATHER.load(Ordering::Relaxed)
}

/// Whether option `i` is picked with left and right: a weather row or a row of [`GROUPS`].
pub fn is_list(i: usize) -> bool {
    matches!(ACTIONS.get(i).map(|d| d.key), Some("weather" | "weather_rain")) || row_of(i).is_some() || group_of(i).is_some()
}

/// Whether option `i` is a held row of [`GROUPS`] with a pick on.
pub fn group_is_on(i: usize) -> bool {
    group_of(i).is_some_and(|g| GROUPS[g].held && group_pick(g, ON.load()) != 0)
}

/// Whether option `i` is a row of [`GROUPS`] whose pick is switches (saved with them).
pub fn is_held_group(i: usize) -> bool {
    group_of(i).is_some_and(|g| GROUPS[g].held)
}

/// A weather menu row picked with left and right: its action, how many picks, the pick,
/// what each is called, and the note's locale key.
struct Row {
    key: &'static str,
    steps: usize,
    pick: &'static AtomicUsize,
    name: fn(usize) -> String,
    done: &'static str,
}

static WIND_PICK: AtomicUsize = AtomicUsize::new(0);
static CYCLE_PICK: AtomicUsize = AtomicUsize::new(0);

/// The criminal profile rows' picks: 0 the title's own, else 1 + the level ([`PROFILE_NAMES`]).
static PROFILE_PICKS: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];
const PROFILE_NAMES: [&str; 4] = ["Psycho", "Violent", "Hardened", "Professional"];

fn profile_name(s: usize) -> String {
    s.checked_sub(1).and_then(|i| PROFILE_NAMES.get(i)).map_or_else(|| "the game's own".to_owned(), |n| (*n).to_owned())
}

/// The profile picked on Jason's (`who` 0) or Lucia's (1) row: 0 the title's own, else 1 + the level.
pub(crate) fn profile_pick(who: usize) -> usize {
    PROFILE_PICKS[who].load(Ordering::Relaxed) % (PROFILE_NAMES.len() + 1)
}

const ROWS: [Row; 7] = [
    Row { key: "jason_profile", steps: PROFILE_NAMES.len() + 1, pick: &PROFILE_PICKS[0], name: profile_name, done: "trainer.done.profile" },
    Row { key: "lucia_profile", steps: PROFILE_NAMES.len() + 1, pick: &PROFILE_PICKS[1], name: profile_name, done: "trainer.done.profile" },
    Row { key: "sea_level", steps: SEA_LEVELS.len(), pick: &SEA_PICK, name: sea_name, done: "trainer.done.sea" },
    Row { key: "waves", steps: SEAS.len() + 1, pick: &WAVES_PICK, name: waves_name, done: "trainer.done.waves" },
    Row { key: "time_of_day", steps: TIMES.len() + 1, pick: &TIME_PICK, name: time_name, done: "trainer.done.time" },
    Row { key: "wind", steps: WINDS.len(), pick: &WIND_PICK, name: wind_name, done: "trainer.done.wind" },
    Row { key: "weather_cycle", steps: CYCLES.len(), pick: &CYCLE_PICK, name: cycle_name, done: "trainer.done.weather_cycle" },
];

/// Option `i`'s left-and-right row, if it is one.
fn row_of(i: usize) -> Option<&'static Row> {
    let key = ACTIONS.get(i)?.key;
    ROWS.iter().find(|r| r.key == key)
}

/// The Wind slider's steps: the first leaves the weather its own wind; then the wind at
/// least this strong, in m/s (the title's own wind when it blows harder), a breeze to a storm.
const WINDS: [f32; 11] = [0.0, 2.5, 5.0, 7.5, 10.0, 12.5, 15.0, 17.5, 20.0, 22.5, 25.0];

/// A slider of `steps` with `at` picked: `[O---------]` the first (the title's own), the `O`
/// moving right.
fn slider(steps: usize, at: usize) -> String {
    let bar: String = (0..steps).map(|i| if i == at { 'O' } else { '-' }).collect();
    format!("[{bar}]")
}

fn wind_name(s: usize) -> String {
    slider(WINDS.len(), s)
}

/// How often the weather changes by itself to one picked at random, in minutes: the first
/// leaves it as picked.
const CYCLES: [u64; 6] = [0, 1, 2, 5, 10, 30];

fn cycle_name(s: usize) -> String {
    match CYCLES.get(s).copied().unwrap_or(0) {
        0 => "off".to_owned(),
        1 => "every minute".to_owned(),
        m => format!("every {m} minutes"),
    }
}

/// The wind pick as last set, so it is set once per change.
static WIND_SET: AtomicUsize = AtomicUsize::new(0);
/// When the weather cycle last changed the weather.
static CYCLE_AT: Mutex<Option<Instant>> = Mutex::new(None);
/// The random picks' state.
static SEED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A number below `n`, picked at random.
fn random_below(n: usize) -> usize {
    let mut x = SEED.load(Ordering::Relaxed);
    if x == 0 {
        x = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) | 1;
    }
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    SEED.store(x, Ordering::Relaxed);
    (x % n.max(1) as u64) as usize
}

/// A weather other than the title's own and other than `now`, picked at random.
fn random_weather(now: usize) -> usize {
    loop {
        let w = 1 + random_below(WEATHER_STEPS - 1);
        if w != now % WEATHER_STEPS {
            return w;
        }
    }
}

/// The title's wind as its effects, hair, cloth, plants, debris and water read it: a vector the
/// weather sets each update, speed then two gust strengths after the direction. A hurricane
/// brings them to about 30.7, 32.1 and 50.1; sunny weather to about 1.9, 0.8 and 16.
const WIND_VECTOR_SPEED: usize = 0x9fe_ffcc;
const WIND_GUST: usize = 0x9fe_ffd4;
const WIND_GUST_WIDE: usize = 0x9fe_ffd8;
/// The full Wind step's gust strengths: the hurricane's.
const GUST_TOP: (f32, f32) = (32.1, 50.1);
/// Where the weather writes the speed (`vmovss [WIND_VECTOR_SPEED], xmm6`), one reader reads it
/// (`vbroadcastss xmm0, [WIND_VECTOR_SPEED]`), and the weather eases the two gusts
/// (`vmovss [WIND_GUST], xmm0`, `vmovss [WIND_GUST_WIDE], xmm0`).
const WIND_VECTOR_CODE: [(usize, &str); 4] = [
    (0x6e_78ce, "C5 FA 11 35 F6 86 90 09"),
    (0x4f2_296f, "C4 E2 79 18 05 54 D6 0C 05"),
    (0x546_e352, "C5 FA 11 05 7A 1C B8 04"),
    (0x546_e3a2, "C5 FA 11 05 2E 1C B8 04"),
];

/// What the Wind step holds the vector at, at least: speed, gust, wide gust.
fn wind_vector_for(want: usize) -> [f32; 3] {
    let share = want as f32 / (WINDS.len() - 1) as f32;
    [WINDS[want], GUST_TOP.0 * share, GUST_TOP.1 * share]
}

/// Holds the wind vector at least at the Wind picked, each update; the weather's own stronger
/// wind is kept.
fn hold_wind_vector(want: usize) {
    if want == 0 || !WIND_VECTOR_CODE.iter().all(|&(rva, code)| direct::code_at(rva, code)) {
        return;
    }
    let base = direct::base();
    for (rva, value) in [WIND_VECTOR_SPEED, WIND_GUST, WIND_GUST_WIDE].into_iter().zip(wind_vector_for(want)) {
        let at = base + rva;
        if direct::read::<f32>(at).is_some_and(|now| now < value) {
            // SAFETY: the title's own wind floats, read and written as such by the code checked above.
            unsafe { (at as *mut f32).write_volatile(value) };
        }
    }
}

/// Holds the wind picked and runs the weather cycle, on the script thread each update.
fn hold_wind() {
    let want = WIND_PICK.load(Ordering::Relaxed) % WINDS.len();
    if want != WIND_SET.load(Ordering::Relaxed) {
        // Below 0 lets the title's own wind back.
        let speed = if want == 0 { -1.0 } else { WINDS[want] };
        if call(N::SetWindAtLeast, &[f(speed)]).is_some() {
            WIND_SET.store(want, Ordering::Relaxed);
        }
    }
    hold_wind_vector(want);
    let minutes = CYCLES[CYCLE_PICK.load(Ordering::Relaxed) % CYCLES.len()];
    let mut at = CYCLE_AT.lock().unwrap_or_else(|e| e.into_inner());
    if minutes == 0 {
        *at = None;
        return;
    }
    let started = *at.get_or_insert_with(Instant::now);
    if started.elapsed() >= Duration::from_secs(minutes * 60) {
        *at = Some(Instant::now());
        WEATHER_PICK.store(random_weather(weather()), Ordering::Relaxed);
    }
}


/// The Rain strength row's pick: 0 the weather's own rain, else that many tenths of full rain,
/// whatever the weather.
static RAIN_STRENGTH: AtomicUsize = AtomicUsize::new(0);
/// How many picks the Rain strength row has: the weather's own, then 10% to 100%.
const RAIN_STEPS: usize = 11;

/// What the Rain strength row calls pick `s`.
fn rain_name(s: usize) -> String {
    if s == 0 { "the weather's own".to_owned() } else { format!("{}%", s * 10) }
}

/// The rain the trainer makes fall at once for rain strength `s` and weather `w` (an index
/// into [`WEATHERS`]): the strength picked, else the weather's ([`WEATHER_RAIN`]); `None`
/// leaves the title its own rain.
fn rain_amount(s: usize, w: usize) -> Option<f32> {
    if s > 0 {
        return Some(s.min(RAIN_STEPS - 1) as f32 / 10.0);
    }
    let rain = WEATHER_RAIN.get(w).copied().unwrap_or(0.0);
    (rain > 0.0).then_some(rain)
}

/// Holds the rain [`rain_amount`] asks for, on the script thread each update: also when
/// nothing else of the trainer's is on, so a rain strength picked alone falls, and one
/// put back to the weather's own stops.
fn hold_rain() {
    let rain = rain_amount(RAIN_STRENGTH.load(Ordering::Relaxed), weather());
    rain_override(rain);
    if rain.is_some() {
        full_rain();
    }
}

/// Option `i`'s weather list, for Fair weather and Rain, fog and storms.
pub fn weather_group(i: usize) -> Option<usize> {
    match ACTIONS.get(i).map(|d| d.key) {
        Some("weather") => Some(0),
        _ => None,
    }
}

/// Weather row `i`'s names, and the one picked (its list's first, the title's own, when
/// the weather picked is on the other list).
pub fn list_names(i: usize) -> (Vec<String>, usize) {
    if let Some(g) = group_of(i) {
        return (group_names(g), group_pick(g, ON.load()));
    }
    if let Some(row) = row_of(i) {
        return ((0..row.steps).map(row.name).collect(), row.pick.load(Ordering::Relaxed) % row.steps);
    }
    if ACTIONS.get(i).map(|d| d.key) == Some("weather_rain") {
        return ((0..RAIN_STEPS).map(rain_name).collect(), RAIN_STRENGTH.load(Ordering::Relaxed) % RAIN_STEPS);
    }
    let now = weather() % WEATHER_STEPS;
    let g = weather_group(i).unwrap_or(0);
    (
        WEATHER_GROUPS[g].iter().map(|&w| WEATHER_NAMES[w].to_owned()).collect(),
        WEATHER_GROUPS[g].iter().position(|&w| w == now).unwrap_or(0),
    )
}

/// The weather one step on (back when `back`) in list `g` from `from`.
fn step_group(g: usize, from: usize, back: bool) -> usize {
    let list = WEATHER_GROUPS[g];
    let at = list.iter().position(|&w| w == from % WEATHER_STEPS).unwrap_or(0);
    let n = list.len();
    list[if back { (at + n - 1) % n } else { (at + 1) % n }]
}

/// Weather row `i` steps (back when `back`): the weather goes to the script thread.
pub fn step_list(i: usize, back: bool) {
    if let Some(g) = group_of(i) {
        let n = GROUPS[g].picks.len();
        let at = group_pick(g, ON.load());
        set_group(g, if back { at + n - 1 } else { at + 1 });
        return;
    }
    if let Some(row) = row_of(i) {
        let s = row.pick.load(Ordering::Relaxed) % row.steps;
        let to = if matches!(row.key, "wind" | "sea_level") {
            // A slider: it stops at the ends.
            if back { s.saturating_sub(1) } else { (s + 1).min(row.steps - 1) }
        } else if back {
            (s + row.steps - 1) % row.steps
        } else {
            (s + 1) % row.steps
        };
        row.pick.store(to, Ordering::Relaxed);
        if row.key == "time_of_day" {
            TIME_PICKED.store(true, Ordering::Relaxed);
        }
        if row.key == "weather_cycle" {
            *CYCLE_AT.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        return;
    }
    if ACTIONS.get(i).map(|d| d.key) == Some("weather_rain") {
        let s = RAIN_STRENGTH.load(Ordering::Relaxed) % RAIN_STEPS;
        RAIN_STRENGTH.store(if back { (s + RAIN_STEPS - 1) % RAIN_STEPS } else { (s + 1) % RAIN_STEPS }, Ordering::Relaxed);
        return;
    }
    if let Some(g) = weather_group(i) {
        // From a pick the script thread has yet to set, so quick presses all count.
        let pending = WEATHER_PICK.load(Ordering::Relaxed);
        let from = if pending < WEATHER_STEPS { pending } else { weather() };
        WEATHER_PICK.store(step_group(g, from, back), Ordering::Relaxed);
    }
}

/// Sets weather `to` (an index into [`WEATHERS`]; 0 lets the title's own back): the note.
fn set_weather(t: &mut Thread, to: usize) -> &'static str {
    WEATHER.store(to, Ordering::Relaxed);
    t.weather_seen = 0;
    t.weather_check = None;
    if to == 0 {
        call(N::SetWeatherTypeFrozen, &[0]);
        call(N::ClearWeatherTypePersist, &[]);
        call(N::ClearOverrideWeather, &[]);
    }
    "trainer.done.weather"
}

/// The sea states on the Beaufort scale, 0 to 12, the Ocean waves row's after the weather's own.
const SEAS: [&str; 13] = [
    "calm", "light air", "light breeze", "gentle breeze", "moderate breeze", "fresh breeze", "strong breeze",
    "near gale", "gale", "strong gale", "storm", "violent storm", "hurricane",
];

fn waves_name(s: usize) -> String {
    match s.checked_sub(1).and_then(|b| SEAS.get(b).map(|n| (b, n))) {
        Some((b, name)) => format!("{b} {name}"),
        None => "the weather's own".to_owned(),
    }
}

/// The Ocean waves pick (0 the weather's own, else 1 + the Beaufort number), and the one last
/// set.
static WAVES_PICK: AtomicUsize = AtomicUsize::new(0);
static WAVES_SET: AtomicUsize = AtomicUsize::new(0);

/// Sets the waves picked, once per change, on the script thread.
fn hold_waves() {
    let want = WAVES_PICK.load(Ordering::Relaxed) % (SEAS.len() + 1);
    if want != WAVES_SET.load(Ordering::Relaxed) {
        // -1 with the override off gives the weather its own waves back.
        let b = want as i32 - 1;
        if call(N::OverrideOceanBeaufortScale, &[b as u32 as u64, u64::from(b >= 0)]).is_some() {
            WAVES_SET.store(want, Ordering::Relaxed);
        }
    }
}

/// The Sea level slider's levels, in metres from the title's own: drained in 5 m steps down to
/// 100 m; flooded in half-metre steps up to 2 m, the most the title still draws the sea's
/// surface at (from 3 m it floats boats and swims on water it no longer draws).
const SEA_LEVELS: [f32; 25] = {
    let mut levels = [0.0; 25];
    let mut i = 0;
    while i < levels.len() {
        levels[i] = if i <= SEA_NORMAL { -100.0 + 5.0 * i as f32 } else { 0.5 * (i - SEA_NORMAL) as f32 };
        i += 1;
    }
    levels
};
/// The title's own sea level among [`SEA_LEVELS`].
const SEA_NORMAL: usize = 20;
/// The sea level picked, and the one the script thread last set.
static SEA_PICK: AtomicUsize = AtomicUsize::new(SEA_NORMAL);
static SEA_SET: AtomicUsize = AtomicUsize::new(SEA_NORMAL);

/// The Sea level slider: drained on the left, flooded on the right, `|` the title's own level.
fn sea_name(i: usize) -> String {
    let bar: String = (0..SEA_LEVELS.len()).map(|at| if at == i { 'O' } else if at == SEA_NORMAL { '|' } else { '-' }).collect();
    format!("[{bar}]")
}

/// Sets the sea level picked, once per change, on the script thread.
fn hold_sea() {
    let pick = SEA_PICK.load(Ordering::Relaxed) % SEA_LEVELS.len();
    if pick != SEA_SET.load(Ordering::Relaxed) && call(N::SetGlobalWaterHeightOffset, &[f(SEA_LEVELS[pick])]).is_some() {
        SEA_SET.store(pick, Ordering::Relaxed);
    }
}

/// The PC's local time: hour, minute, second.
fn pc_clock() -> (u64, u64, u64) {
    let mut now = windows_sys::Win32::Foundation::SYSTEMTIME::default();
    // SAFETY: fills the struct it is given.
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut now) };
    (u64::from(now.wHour), u64::from(now.wMinute), u64::from(now.wSecond))
}

/// The Time of day row's steps after the first (the game's own clock), three hours apart from
/// midnight.
const TIMES: [&str; 8] = ["Midnight", "Night", "Dawn", "Morning", "Noon", "Afternoon", "Evening", "Late evening"];

fn time_name(s: usize) -> String {
    match s.checked_sub(1).and_then(|i| TIMES.get(i).map(|n| (i, n))) {
        Some((i, name)) => format!("{:02}:00 {name}", i * 3),
        None => "the game's own".to_owned(),
    }
}

/// The Time of day row's pick: 0 leaves the game's clock alone, else 1 + the step to set.
static TIME_PICK: AtomicUsize = AtomicUsize::new(0);
/// Whether [`TIME_PICK`] was picked and is yet to be set.
static TIME_PICKED: AtomicBool = AtomicBool::new(false);

/// Sets the time picked, once per pick, on the script thread; the clock runs on from there.
fn hold_time() {
    if TIME_PICKED.swap(false, Ordering::Relaxed) {
        if let Some(step) = (TIME_PICK.load(Ordering::Relaxed) % (TIMES.len() + 1)).checked_sub(1) {
            call(N::SetClockTime, &[(step * 3) as u64, 0, 0, 0]);
        }
    }
}

/// The title's 32-bit name hash.
pub fn joaat(s: &str) -> u32 {
    let mut h: u32 = 0;
    for &c in s.as_bytes() {
        h = h.wrapping_add(u32::from(c.to_ascii_lowercase()));
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

// --- On the script thread ---

const INFINITE_STAMINA_FLAG: u64 = 540;
const DROWNS_IN_WATER_FLAG: u64 = 211;
const FALL_DAMAGE_TYPE: u64 = 10;
const FALL_SCALE_DEFAULT: f32 = 15.0;
const REGEN_MULT: f32 = 8.0;
const ALL_RAGDOLL_BLOCKS: u64 = 0x2_f7f7;
const NITROUS_KIT: u64 = 0x587b_20f4;
const SEE_THROUGH_ALPHA: u64 = 110;
const DAMAGE_TYPES: u64 = 19;
const ONE_HIT_DAMAGE: f32 = 100.0;
const BULLET_PROOF: u64 = 1;
const FIRE_PROOF: u64 = 2;
const EXPLOSION_PROOF: u64 = 4;
const MAX_WANTED: u64 = 6;
const BOOST_SPEED: f32 = 45.0;
/// The short step forward: past a door or a fence without landing on the next street.
const FORWARD_SHORT_METRES: f32 = 5.0;
/// How often a switch that the title may undo is put on again.
const STICKY: Duration = Duration::from_secs(2);

fn f(x: f32) -> u64 {
    u64::from(x.to_bits())
}

fn v3(p: [f32; 3]) -> [u64; 2] {
    [u64::from(p[0].to_bits()) | u64::from(p[1].to_bits()) << 32, u64::from(p[2].to_bits())]
}

fn to_v3(r: &[u64]) -> [f32; 3] {
    [f32::from_bits(r[0] as u32), f32::from_bits((r[0] >> 32) as u32), f32::from_bits(r[1] as u32)]
}

fn truthy(r: Option<[u64; 4]>) -> bool {
    r.is_some_and(|r| r[0] & 0xff != 0)
}

/// Somebody wants to know when a cutscene plays, and whether one does.
static CUTSCENES_WATCHED: AtomicBool = AtomicBool::new(false);
static CUTSCENE: AtomicBool = AtomicBool::new(false);

/// Whether a cutscene plays, looked up four times a second from the first time anybody asks.
#[allow(dead_code)]
pub(crate) fn cutscene_plays() -> bool {
    CUTSCENES_WATCHED.store(true, Ordering::Relaxed);
    CUTSCENE.load(Ordering::Relaxed)
}

/// The look, on the script thread, as `call` needs.
fn cutscene_poll() {
    if !CUTSCENES_WATCHED.load(Ordering::Relaxed) {
        return;
    }
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let now = Instant::now();
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|at| now.duration_since(at) < Duration::from_millis(250)) {
            return;
        }
        *last = Some(now);
    }
    CUTSCENE.store(truthy(call(N::IsCutscenePlaying, &[])), Ordering::Relaxed);
}

/// Game controls held by keys (`gameinput::mouse::actions`): the input poll's
/// latest list, and when it wrote it.
static HELD_CONTROLS: std::sync::Mutex<(Vec<u32>, Option<Instant>)> = std::sync::Mutex::new((Vec::new(), None));
/// A list older than this is a poll that stopped (capture let go, menu open): dropped.
const HELD_CONTROLS_STALE: Duration = Duration::from_millis(100);

/// Whether keys can work the game's controls (build 1.0.2.1, the script
/// update hooked, its control function found).
pub fn controls_ready() -> bool {
    ready() && MATCHED[N::SetControlValueNextFrame as usize].load(Ordering::Relaxed)
}

/// From the input poll: the controls keys hold now (empty: none).
pub fn hold_controls(controls: &[u32]) {
    let mut held = HELD_CONTROLS.lock().unwrap_or_else(|e| e.into_inner());
    if controls.is_empty() && held.0.is_empty() {
        return;
    }
    held.0.clear();
    held.0.extend_from_slice(controls);
    held.1 = Some(Instant::now());
}

/// The controls to hold at `now`: none once the poll's list is stale.
fn controls_to_hold(held: &(Vec<u32>, Option<Instant>), now: Instant) -> &[u32] {
    match held.1 {
        Some(at) if now.duration_since(at) < HELD_CONTROLS_STALE => &held.0,
        _ => &[],
    }
}

/// Holds each control a key holds for the next frame (on the script thread).
fn held_controls_tick() {
    let held = HELD_CONTROLS.lock().unwrap_or_else(|e| e.into_inner());
    for &c in controls_to_hold(&held, Instant::now()) {
        call(N::SetControlValueNextFrame, &[0, u64::from(c), f(1.0)]);
    }
}

/// `IsCutscenePlaying` asks this first: the title's table of a cutscene's states, made the first time one of its scripts asks and gone again when a save is
/// loaded. While there is none, the function makes it for the script that runs. After the update none runs, and it reads address 0x248.
const CUTSCENE_STATES: usize = 0x1d7_b380;
/// How it begins: six pushes, `sub rsp, 0x68`, `cmp qword [rip + the table's pointer], 0`, `mov al, 1`.
const CUTSCENE_STATES_BEGINS: [u8; 12] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x68];

/// Where the table's pointer is in the image, by the code that looks at it; `None` where that is not the code known.
fn cutscene_states_at(code: &[u8], rva: usize) -> Option<usize> {
    let rest = code.strip_prefix(&CUTSCENE_STATES_BEGINS)?.strip_prefix(&[0x48, 0x83, 0x3d])?;
    let far = i32::from_le_bytes(rest.get(..4)?.try_into().ok()?);
    if rest.get(4..7)? != [0, 0xb0, 1] {
        return None;
    }
    (rva + CUTSCENE_STATES_BEGINS.len() + 8).checked_add_signed(far as isize)
}

/// Whether the title has its table of a cutscene's states: without it none plays, and it must not be asked.
fn cutscenes_set_up() -> bool {
    static AT: OnceLock<Option<usize>> = OnceLock::new();
    let base = scripthook::base();
    if base == 0 {
        return false;
    }
    let at = AT.get_or_init(|| {
        let size = scripthook::image_size(base);
        let there = |rva: usize, len: usize| rva.checked_add(len).is_some_and(|end| end <= size);
        if !there(CUTSCENE_STATES, 32) {
            return None;
        }
        // (The function begins with our jump once it can be asked at any time; its code was compared before.)
        if let Some(at) = crate::engine::cutscene_question::states_at() {
            return Some(at);
        }
        // SAFETY: inside the mapped image.
        let code = unsafe { std::slice::from_raw_parts((base + CUTSCENE_STATES) as *const u8, 32) };
        let at = cutscene_states_at(code, CUTSCENE_STATES).filter(|&at| at % 8 == 0 && there(at, 8));
        if at.is_none() {
            tracing::warn!("whether a cutscene plays is not asked: the title's code for it is not the one known");
        }
        at
    });
    // SAFETY: an aligned pointer in the mapped image's data, which the title writes too.
    at.is_some_and(|at| unsafe { &*((base + at) as *const AtomicUsize) }.load(Ordering::Acquire) != 0)
}

/// Calls `n` if it matched.
fn call(n: N, args: &[u64]) -> Option<[u64; 4]> {
    if !MATCHED[n as usize].load(Ordering::Relaxed) {
        return None;
    }
    if matches!(n, N::IsCutscenePlaying) && !cutscenes_set_up() {
        return None;
    }
    // SAFETY: only from `tick`, on the script thread after its update, and the
    // function's hash matched in `install`.
    Some(unsafe { scripthook::call(TABLE[n as usize], args) })
}

/// Calls `n` on entity `e` (its two handle words first).
fn ent(n: N, e: [u64; 2], rest: &[u64]) -> Option<[u64; 4]> {
    let mut args = Vec::with_capacity(2 + rest.len());
    args.extend_from_slice(&e);
    args.extend_from_slice(rest);
    call(n, &args)
}

/// What a script update sees.
struct Ctx {
    ped: [u64; 2],
    player: u64,
    veh: Option<[u64; 2]>,
}

impl Ctx {
    /// The vehicle when the player is in one, else the player.
    fn carried(&self) -> [u64; 2] {
        self.veh.unwrap_or(self.ped)
    }
}

/// A waypoint teleport in progress: it takes several updates (the ground
/// must load where the entity goes).
struct Landing {
    e: [u64; 2],
    car: bool,
    x: f32,
    y: f32,
    home: [f32; 3],
    started: Instant,
    step: usize,
    step_at: Instant,
    ground: Option<(f32, Instant)>,
}

/// Heights tried while the ground loads, and how long each.
const LANDING_STEPS: [(f32, u64); 7] = [(40.0, 1400), (140.0, 700), (8.0, 700), (280.0, 600), (450.0, 600), (650.0, 600), (850.0, 600)];
const LANDING_BUDGET: Duration = Duration::from_secs(10);
const LANDING_SETTLE: Duration = Duration::from_millis(600);

#[derive(Default)]
struct Thread {
    /// The switches put on at the last update.
    done: u128,
    sticky_at: Option<Instant>,
    landing: Option<Landing>,
    back: Option<[f32; 3]>,
    weather_seen: u32,
    weather_check: Option<Instant>,
    more: more::State,
    spawning: Option<direct::Spawning>,
    /// Until when the trackers of the vehicle just spawned are tried to be taken off, and
    /// when next.
    untrack: Option<(Instant, Instant)>,
    /// Auto-teleport to waypoint: the waypoint last seen (none: none set), so only a new one
    /// is gone to; `None` until the switch is first put on.
    waypoint_seen: Option<Option<[f32; 2]>>,
}

/// The trainer's state, one for the process: the script update runs on whichever of the
/// title's worker threads takes it (several a frame), so a state kept per thread saw every
/// switch as just turned on, and two updates could move the same entity at once. The one
/// that finds it taken skips its turn.
static THREAD: Mutex<Option<Thread>> = Mutex::new(None);

/// Hide HUD is on: the interface the title lays over its picture is left out of what the window shows.
static INTERFACE_HIDDEN: AtomicBool = AtomicBool::new(false);

fn hide_interface(on: bool) {
    INTERFACE_HIDDEN.store(on, Ordering::Relaxed);
}

pub(crate) fn interface_hidden() -> bool {
    INTERFACE_HIDDEN.load(Ordering::Relaxed)
}

/// The player, the gameplay camera and the clock for the view's log; `None` in menus and while loading.
fn view_sample() -> Option<crate::engine::view_log::Sample> {
    if truthy(call(N::IsScreenFadedOut, &[])) {
        return None;
    }
    let ped = call(N::PlayerPedId, &[]).map(|r| [r[0], r[1]]).filter(|p| *p != [0, 0])?;
    let at = |r: Option<[u64; 4]>| r.map(|r| to_v3(&r)).filter(|v| *v != [0.0; 3] && v.iter().all(|c| c.is_finite()));
    let mut feet = at(ent(N::GetEntityCoords, ped, &[0]))?;
    feet[2] -= crate::scene::PLAYER_MIDDLE;
    let camera = at(call(N::GetGameplayCamCoord, &[]))?;
    // Pitch, roll and heading, in radians.
    let turn = call(N::GetGameplayCamRot, &[2]).map(|r| to_v3(&r).map(f32::to_degrees))?;
    let hours = u32::try_from(call(N::GetClockHours, &[])?[0] as i32).ok().filter(|h| *h < 24)?;
    let minutes = u32::try_from(call(N::GetClockMinutes, &[])?[0] as i32).ok().filter(|m| *m < 60)?;
    Some(crate::engine::view_log::Sample {
        feet,
        camera,
        pitch: turn[0],
        heading: turn[2],
        clock: (hours, minutes),
        weather: call(N::WeatherNow, &[]).map_or(0, |r| r[0] as u32),
    })
}

/// After each script update (`crate::scripthook`): the switches and the
/// actions asked for.
pub(crate) fn tick() {
    if !ready() {
        return;
    }
    if crate::render::vipt::seen() {
        if let (Some(h), Some(m)) = (call(N::GetClockHours, &[]), call(N::GetClockMinutes, &[])) {
            crate::render::vipt::clock(h[0] as u32, m[0] as u32);
        }
    }
    cutscene_poll();
    // Keys bound to game actions: input, not a trainer option (Don't tempt me keeps them).
    held_controls_tick();
    crate::engine::view_log::tick(view_sample);
    // Another worker thread runs the update now: its turn (asked actions wait for the next).
    let mut guard = match THREAD.try_lock() {
        Ok(g) => g,
        Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return,
    };
    // Don't tempt me: the switches' restores still run once, nothing else.
    let on = if locked() { 0 } else { ON.load() };
    let asked = ASKED.swap(0);
    let asked = if locked() { 0 } else { asked };
    let spawn = SPAWN.swap(0, Ordering::Relaxed);
    let give = GIVE.swap(0, Ordering::Relaxed);
    let loadout = LOADOUT.lock().unwrap_or_else(|e| e.into_inner()).is_some();
    let pick = WEATHER_PICK.swap(usize::MAX, Ordering::Relaxed);
    let blasts = std::mem::take(&mut *BLASTS.lock().unwrap_or_else(|e| e.into_inner()));
    let bullets = std::mem::take(&mut *BULLETS.lock().unwrap_or_else(|e| e.into_inner()));
    hold_rain();
    hold_wind();
    hold_time();
    hold_waves();
    hold_sea();
    let t = guard.get_or_insert_with(Thread::default);
    (|mut t: &mut Thread| {
        if on == 0 && t.done == 0 && asked == 0 && t.landing.is_none() && WEATHER.load(Ordering::Relaxed) == 0 && t.more.idle() && t.spawning.is_none() && t.untrack.is_none() && spawn == 0 && give == 0 && drive::idle() && replay::idle() && !loadout && pick == usize::MAX && blasts.is_empty() && bullets.is_empty() {
            return;
        }
        let Some(p) = call(N::PlayerPedId, &[]) else { return };
        let ped = [p[0], p[1]];
        if ped == [0, 0] {
            return;
        }
        let player = call(N::GetPlayerIndex, &[]).map_or(0, |r| r[0]);
        let veh = call(N::GetVehiclePedIsUsing, &[ped[0], ped[1], 0]).map(|r| [r[0], r[1]]).filter(|v| *v != [0, 0]);
        let c = Ctx { ped, player, veh };
        let now = Instant::now();
        let slow = t.sticky_at.is_none_or(|at| now.duration_since(at) >= STICKY);
        if slow {
            t.sticky_at = Some(now);
        }
        for i in 0..ACTIONS.len() {
            if asked >> i & 1 == 1 {
                let text = run(&mut t, &c, ACTIONS[i].key);
                note(text.to_owned());
            }
        }
        if spawn != 0 {
            let said = direct::spawn(&mut t, spawn);
            tracing::info!(model = format_args!("{spawn:#x}"), said, "trainer: vehicle asked for");
            if said != "trainer.done.spawning" {
                set_spawn_stage(None);
            }
            note(said.to_owned());
        }
        if give != 0 {
            note(direct::give_weapon(give).to_owned());
        }
        for &(at, kind, scale) in &blasts {
            let p = v3(at);
            call(N::AddExplosion, &[p[0], p[1], kind, f(scale), 1, 0, f(0.5)]);
        }
        for &(from, to, weapon) in &bullets {
            // (Of little harm, nobody's, heard, and as fast as the weapon has it.)
            let (from, to) = (v3(from), v3(to));
            call(N::ShootSingleBulletBetweenCoords, &[from[0], from[1], to[0], to[1], 1, 0, u64::from(weapon), 0, 0, 1, f(-1.0), 0]);
        }
        if loadout {
            give_loadout_step();
        }
        for (i, d) in ACTIONS.iter().enumerate().filter(|(_, d)| d.toggle) {
            let (want, have) = (on >> i & 1 == 1, t.done >> i & 1 == 1);
            if want {
                if !more::apply(&mut t.more, d.key, &c, !have, slow) {
                    apply(d.key, &c, !have, slow, on);
                }
            } else if have && !more::restore(&mut t.more, d.key, &c) {
                restore(d.key, &c, on);
            }
        }
        if on >> idx("auto_waypoint") & 1 == 1 {
            auto_waypoint(&mut t, &c);
        } else {
            t.waypoint_seen = None;
        }
        t.done = on;
        more::frame(&mut t.more, &c, on, now);
        direct::frame(&mut t, &c, now);
        drive::tick();
        drive::frame(&c, now);
        drive::follow(&c, now);
        drive::trip(&c, now);
        drive::walk_on(&c, now);
        replay::frame(&mut t, &c, now);
        direct::untrack(&mut t, now);
        if pick < WEATHER_STEPS {
            // A weather picked with left or right on a weather row.
            set_weather(&mut t, pick);
        }
        hold_weather(&mut t, now);
        landing_step(&mut t, now);
    })(t);
}

fn proofs(on: u128) -> u64 {
    [("bulletproof", BULLET_PROOF), ("fireproof", FIRE_PROOF), ("explosion_proof", EXPLOSION_PROOF)]
        .iter()
        .filter(|(k, _)| on >> idx(k) & 1 == 1)
        .fold(0, |m, (_, b)| m | b)
}

fn law() -> u64 {
    u64::from(joaat("law"))
}

fn damage(ped: [u64; 2], x: f32) {
    for ty in 0..DAMAGE_TYPES {
        ent(N::SetDamageModifierForDamageType, ped, &[ty, f(x)]);
    }
}

const PED_DENSITY: [N; 3] = [N::SetPedDensityMultiplierThisFrame, N::SetAmbientPedDensityMultiplierThisFrame, N::SetScenarioPedDensityMultiplierThisFrame];
const TRAFFIC_DENSITY: [N; 3] = [N::SetVehicleDensityMultiplierThisFrame, N::SetRandomVehicleDensityMultiplierThisFrame, N::SetVehicleDensityMultiplierOnRoadsThisFrame];
const DIRT: [N; 4] = [N::SetVehicleDirtLevel, N::SetVehicleMudLevel, N::SetInteriorDirtLevel, N::SetVehicleWetLevel];

/// A switch, on: `first` when it was just turned on, `slow` every [`STICKY`].
fn apply(key: &str, c: &Ctx, first: bool, slow: bool, on: u128) {
    let sticky = first || slow;
    match key {
        "invincible" if sticky => drop(ent(N::SetEntityInvincible, c.ped, &[1])),
        "infinite_stamina" if sticky => drop(ent(N::SetPedConfigFlag, c.ped, &[INFINITE_STAMINA_FLAG, 1])),
        "infinite_ammo" if sticky => drop(ent(N::SetPedInfiniteAmmoAllWeapons, c.ped, &[1])),
        "no_ragdoll" if sticky => drop(ent(N::SetPedCanRagdoll, c.ped, &[0])),
        "no_fall_damage" if sticky => {
            call(N::SetPlayerDefenseTypeModifier, &[c.player, FALL_DAMAGE_TYPE, f(0.0)]);
            ent(N::SetPedFallDamageScale, c.ped, &[f(-1.0)]);
        }
        "infinite_focus" => drop(ent(N::SetSpecialAbilityMeter, c.ped, &[0, f(1.0)])),
        "fast_regen" if sticky => drop(call(N::SetPlayerHealthRechargeMultiplier, &[c.player, f(REGEN_MULT)])),
        "bulletproof" | "fireproof" | "explosion_proof" if sticky => drop(ent(N::SetEntityProofs, c.ped, &[proofs(on), 0])),
        "stagger_proof" if sticky => {
            ent(N::SetRagdollBlockingFlags, c.ped, &[ALL_RAGDOLL_BLOCKS]);
            ent(N::SetPedCanRagdollFromPlayerImpact, c.ped, &[0]);
        }
        "never_drown" if sticky => drop(ent(N::SetPedConfigFlag, c.ped, &[DROWNS_IN_WATER_FLAG, 0])),
        "see_through" if sticky => drop(ent(N::SetEntityAlpha, c.ped, &[SEE_THROUGH_ALPHA, 0])),
        "one_hit_kill" if sticky => damage(c.ped, ONE_HIT_DAMAGE),
        "fire_ammo" if sticky => drop(call(N::SetFireAmmo, &[c.player, 1])),
        "explosive_ammo" if sticky => drop(call(N::SetExplosiveAmmo, &[c.player, 1])),
        "never_wanted" if sticky => {
            call(N::SetMaxWantedLevel, &[0]);
            if first {
                ent(N::ClearPlayerWantedLevel, c.ped, &[]);
            }
        }
        "police_ignore" if sticky => {
            ent(N::AbsolvePedByFaction, c.ped, &[law(), 1]);
            ent(N::SetWantedActionInhibited, c.ped, &[1]);
        }
        "everyone_ignores" if sticky => drop(ent(N::SetEveryoneIgnorePlayer, c.ped, &[1])),
        "no_random_police" if sticky => drop(call(N::SetCreateRandomCops, &[0])),
        "invincible_vehicle" if sticky => {
            if let Some(v) = c.veh {
                ent(N::SetEntityInvincible, v, &[1]);
                ent(N::SetVehicleStrong, v, &[1]);
                ent(N::SetVehicleTyresCanBurst, v, &[0]);
            }
        }
        "auto_repair" if slow => {
            if let Some(v) = c.veh {
                ent(N::SetVehicleFixed, v, &[]);
            }
        }
        "always_clean" if sticky => {
            if let Some(v) = c.veh {
                ent(N::ResetAllVehicleDirt, v, &[]);
                ent(N::RemoveDecalsFromVehicle, v, &[]);
                for n in DIRT {
                    ent(n, v, &[f(0.0)]);
                }
            }
        }
        "infinite_fuel" if slow => {
            if let Some(v) = c.veh {
                ent(N::SetPetrolLevelFraction, v, &[f(1.0)]);
            }
        }
        "unlimited_nitrous" => {
            if let Some(v) = c.veh {
                if !truthy(ent(N::HasNitrous, v, &[])) {
                    ent(N::AddVehicleCustomItem, v, &[NITROUS_KIT]);
                }
                ent(N::SetNitrousLevel, v, &[f(1.0)]);
            }
        }
        // Every update: the title's clock runs far faster than the PC's.
        "sync_clock" => {
            let (h, m, s) = pc_clock();
            call(N::SetClockTime, &[h, m, s, 0]);
        }
        "keep_area_clear" => {
            for n in PED_DENSITY.into_iter().chain(TRAFFIC_DENSITY) {
                call(n, &[f(0.0)]);
            }
        }
        "no_people" => {
            for n in PED_DENSITY {
                call(n, &[f(0.0)]);
            }
        }
        "no_traffic" => {
            for n in TRAFFIC_DENSITY {
                call(n, &[f(0.0)]);
            }
        }
        "invisible" if sticky => drop(ent(N::SetEntityVisible, c.ped, &[0])),
        _ => {}
    }
}

/// A switch, turned off: what it changed put back.
fn restore(key: &str, c: &Ctx, on: u128) {
    match key {
        "invincible" => drop(ent(N::SetEntityInvincible, c.ped, &[0])),
        "infinite_stamina" => drop(ent(N::SetPedConfigFlag, c.ped, &[INFINITE_STAMINA_FLAG, 0])),
        "infinite_ammo" => drop(ent(N::SetPedInfiniteAmmoAllWeapons, c.ped, &[0])),
        "no_ragdoll" => drop(ent(N::SetPedCanRagdoll, c.ped, &[1])),
        "no_fall_damage" => {
            ent(N::SetPedFallDamageScale, c.ped, &[f(FALL_SCALE_DEFAULT)]);
            call(N::SetPlayerDefenseTypeModifier, &[c.player, FALL_DAMAGE_TYPE, f(1.0)]);
        }
        "fast_regen" => drop(call(N::SetPlayerHealthRechargeMultiplier, &[c.player, f(1.0)])),
        "bulletproof" | "fireproof" | "explosion_proof" => drop(ent(N::SetEntityProofs, c.ped, &[proofs(on), 0])),
        "stagger_proof" => {
            ent(N::ClearRagdollBlockingFlags, c.ped, &[ALL_RAGDOLL_BLOCKS]);
            ent(N::SetPedCanRagdollFromPlayerImpact, c.ped, &[1]);
        }
        "never_drown" => drop(ent(N::SetPedConfigFlag, c.ped, &[DROWNS_IN_WATER_FLAG, 1])),
        "see_through" => drop(ent(N::ResetEntityAlpha, c.ped, &[])),
        "invisible" => drop(ent(N::SetEntityVisible, c.ped, &[1])),
        "one_hit_kill" => damage(c.ped, if is_on(idx("more_damage")) { 3.0 } else { 1.0 }),
        "fire_ammo" => drop(call(N::SetFireAmmo, &[c.player, 0])),
        "explosive_ammo" => drop(call(N::SetExplosiveAmmo, &[c.player, 0])),
        "never_wanted" => drop(call(N::SetMaxWantedLevel, &[MAX_WANTED])),
        "police_ignore" => {
            ent(N::AbsolvePedByFaction, c.ped, &[law(), 0]);
            ent(N::SetWantedActionInhibited, c.ped, &[0]);
        }
        "everyone_ignores" => drop(ent(N::SetEveryoneIgnorePlayer, c.ped, &[0])),
        "no_random_police" => drop(call(N::SetCreateRandomCops, &[1])),
        "invincible_vehicle" => {
            if let Some(v) = c.veh {
                ent(N::SetEntityInvincible, v, &[0]);
                ent(N::SetVehicleStrong, v, &[0]);
                ent(N::SetVehicleTyresCanBurst, v, &[1]);
            }
        }
        _ => {}
    }
}

/// A one-shot action; returns its result's locale key.
fn run(t: &mut Thread, c: &Ctx, key: &str) -> &'static str {
    let need_car = |c: &Ctx| c.veh;
    match key {
        "heal" => {
            let Some(max) = ent(N::GetPedMaxHealth, c.ped, &[]).map(|r| u64::from(r[0] as u32)) else { return "trainer.done.not_done" };
            ent(N::SetEntityHealth, c.ped, &[max, 0, 0, 1, 1]);
            "trainer.done.healed"
        }
        "clear_wanted" => {
            clear_wanted(c);
            "trainer.done.wanted_cleared"
        }
        "wanted_up" | "max_wanted" => {
            if is_on(idx("never_wanted")) {
                return "trainer.done.never_wanted_on";
            }
            let now = ent(N::GetPlayerWantedLevel, c.ped, &[]).map_or(0, |r| r[0] as u32 as u64);
            let to = if key == "max_wanted" { MAX_WANTED } else { (now + 1).min(MAX_WANTED) };
            ent(N::SetWantedLevelForPed, c.ped, &[to]);
            "trainer.done.wanted_set"
        }
        "fix_vehicle" | "flip" | "boost" | "refuel" | "make_filthy" => {
            let Some(v) = need_car(c) else { return "trainer.done.no_vehicle" };
            match key {
                "fix_vehicle" => {
                    ent(N::SetVehicleFixed, v, &[]);
                    ent(N::SetVehicleDirtLevel, v, &[f(0.0)]);
                }
                "flip" => {
                    if let Some(r) = ent(N::GetEntityRotation, v, &[2]) {
                        ent(N::SetEntityRotation, v, &[0, r[1] & 0xffff_ffff, 2, 1]);
                    }
                    ent(N::SetVehicleOnGroundProperly, v, &[0, 0, 0]);
                }
                "boost" => drop(ent(N::SetVehicleForwardSpeed, v, &[f(BOOST_SPEED), 0])),
                "refuel" => drop(ent(N::SetPetrolLevelFraction, v, &[f(1.0)])),
                _ => {
                    for n in DIRT {
                        ent(n, v, &[f(1.0)]);
                    }
                }
            }
            "trainer.done.vehicle"
        }
        "time_of_day" => {
            step_list(idx(key), false);
            "trainer.done.time"
        }
        "weather" => set_weather(t, step_group(0, weather(), false)),
        "weather_rain" => {
            step_list(idx("weather_rain"), false);
            "trainer.done.rain"
        }
        "wind" | "weather_cycle" | "waves" => {
            step_list(idx(key), false);
            row_of(idx(key)).map_or("trainer.done.weather", |r| r.done)
        }
        // Enter steps up, and back to normal from the top.
        "sea_level" => {
            let s = SEA_PICK.load(Ordering::Relaxed) % SEA_LEVELS.len();
            SEA_PICK.store(if s + 1 < SEA_LEVELS.len() { s + 1 } else { SEA_NORMAL }, Ordering::Relaxed);
            "trainer.done.sea"
        }
        "waypoint" => {

            if t.landing.is_some() {
                return "trainer.done.still_teleporting";
            }
            if !truthy(call(N::IsWaypointActive, &[])) {
                return "trainer.done.no_waypoint";
            }
            let Some(w) = call(N::GetWaypointCoords, &[]).map(|r| to_v3(&r)) else { return "trainer.done.not_done" };
            if !(w[0].is_finite() && w[1].is_finite()) {
                return "trainer.done.no_waypoint";
            }
            start_landing(t, c, w[0], w[1])
        }
        "forward_5" => {
            let e = c.carried();
            let Some(here) = ent(N::GetEntityCoords, e, &[0]).map(|r| to_v3(&r)) else { return "trainer.done.not_done" };
            let ahead = v3([0.0, FORWARD_SHORT_METRES, 0.0]);
            let Some(p) = ent(N::GetOffsetFromEntityInWorldCoords, e, &ahead).map(|r| to_v3(&r)) else { return "trainer.done.not_done" };
            let to = [p[0], p[1], here[2]];
            t.back = Some(here);
            put(e, to);
            if c.veh.is_some() {
                ent(N::SetVehicleOnGroundProperly, e, &[0, 0, 0]);
            }
            "trainer.done.teleported"
        }
        "nearest_vehicle" => {
            if c.veh.is_some() {
                return "trainer.done.in_vehicle";
            }
            let Some(v) = direct::nearest(c) else { return "trainer.done.no_vehicle_near" };
            t.back = ent(N::GetEntityCoords, c.ped, &[0]).map(|r| to_v3(&r));
            call(N::SetPedIntoVehicle, &[c.ped[0], c.ped[1], v[0], v[1], u64::MAX]);
            "trainer.done.into_vehicle"
        }
        "go_back" => {
            let Some(to) = t.back else { return "trainer.done.no_back" };
            let e = c.carried();
            let here = ent(N::GetEntityCoords, e, &[0]).map(|r| to_v3(&r));
            put(e, [to[0], to[1], to[2] + 0.3]);
            t.back = here;
            "trainer.done.teleported"
        }
        _ => more::run(t, c, key).or_else(|| direct::run(key)).unwrap_or("trainer.done.not_done"),
    }
}

/// Auto-teleport to waypoint, each update while on: a waypoint set since it was put on (or
/// moved more than [`WAYPOINT_MOVED`]) is gone to as To map waypoint goes. One already set when
/// it is put on is not.
fn auto_waypoint(t: &mut Thread, c: &Ctx) {
    let now = truthy(call(N::IsWaypointActive, &[]))
        .then(|| call(N::GetWaypointCoords, &[]).map(|r| to_v3(&r)))
        .flatten()
        .filter(|w| w[0].is_finite() && w[1].is_finite())
        .map(|w| [w[0], w[1]]);
    let Some(seen) = t.waypoint_seen else {
        t.waypoint_seen = Some(now);
        return;
    };
    if waypoint_is_new(seen, now) && t.landing.is_none() {
        t.waypoint_seen = Some(now);
        if let Some(w) = now {
            note(start_landing(t, c, w[0], w[1]).to_owned());
        }
    } else if now.is_none() {
        t.waypoint_seen = Some(None);
    }
}

/// How far a waypoint must move to count as a new one, in metres.
const WAYPOINT_MOVED: f32 = 5.0;

/// Whether waypoint `now` is one to go to, `seen` the last one gone to or seen.
fn waypoint_is_new(seen: Option<[f32; 2]>, now: Option<[f32; 2]>) -> bool {
    match (seen, now) {
        (_, None) => false,
        (None, Some(_)) => true,
        (Some(a), Some(b)) => (a[0] - b[0]).hypot(a[1] - b[1]) > WAYPOINT_MOVED,
    }
}

/// Starts a teleport to (x, y) that waits for the ground there to load.
fn start_landing(t: &mut Thread, c: &Ctx, x: f32, y: f32) -> &'static str {
    if t.landing.is_some() {
        return "trainer.done.still_teleporting";
    }
    let e = c.carried();
    let Some(home) = ent(N::GetEntityCoords, e, &[0]).map(|r| to_v3(&r)) else { return "trainer.done.not_done" };
    t.back = Some(home);
    let now = Instant::now();
    ent(N::FreezeEntityPosition, e, &[1]);
    t.landing = Some(Landing { e, car: c.veh.is_some(), x, y, home, started: now, step: 0, step_at: now, ground: None });
    "trainer.done.teleporting"
}

fn put(e: [u64; 2], at: [f32; 3]) {
    let p = v3(at);
    ent(N::SetEntityCoords, e, &[p[0], p[1], 0, 1, 1, 0, f(-1.0)]);
}

fn clear_wanted(c: &Ctx) {
    let (p, law) = (c.ped, law());
    if let Some(id) = ent(N::GetWantedIncidentForPed, p, &[0, 0]).map(|r| r[0] as u32 as i32)
        && id != -1
        && truthy(call(N::IsIncidentValid, &[id as u32 as u64, 0]))
    {
        call(N::DeleteIncident, &[id as u32 as u64]);
    }
    ent(N::ClearPlayerWantedLevel, p, &[]);
    ent(N::ClearPedLawRecordsForFaction, p, &[law, 0, 1]);
    ent(N::DiscardCrimesOfPed, p, &[]);
    ent(N::ClearPedCrimesForFaction, p, &[law, 0, 0]);
    for e in std::iter::once(p).chain(c.veh) {
        for kind in 0..5 {
            ent(N::AbsolvePedCrimes, e, &[kind, 0, 0]);
        }
    }
    if let Some(v) = c.veh {
        ent(N::ClearPedCrimesForFaction, v, &[law, 0, 0]);
    }
    ent(N::ClearCrimeRecordForPed, p, &[1]);
    ent(N::ClearCrimeRecordForPed, p, &[0]);
    ent(N::ClearPedLawJurisdiction, p, &[law]);
    ent(N::AbsolvePedRecognition, p, &[law, p[0], p[1]]);
    ent(N::AbsolvePedFromWitnesses, p, &[0, 0]);
    ent(N::ResetWantedLevelDifficulty, p, &[]);
    call(N::CancelAllPoliceReports, &[]);
}

/// The weather picked is held: put back once a second if the title changed it.
fn hold_weather(t: &mut Thread, now: Instant) {
    let i = WEATHER.load(Ordering::Relaxed);
    if i == 0 || i >= WEATHER_STEPS {
        return;
    }
    if t.weather_check.is_some_and(|at| now.duration_since(at) < Duration::from_secs(1)) {
        return;
    }
    t.weather_check = Some(now);
    let seen = call(N::WeatherNow, &[]).map_or(0, |r| r[0] as u32);
    if t.weather_seen == 0 || seen != t.weather_seen {
        // The sixth value asks the title to bring the weather in at once (rain included) on
        // its next frame, as a cut does, instead of building it up.
        let at_once = u64::from(t.weather_seen == 0);
        without_weather_aliases(|| {
            call(N::SetWeatherType, &[u64::from(WEATHERS[i]), 1, 1, 0, f(0.0), at_once, 1]);
        });
        call(N::SetWeatherTypeFrozen, &[1]);
        t.weather_seen = call(N::WeatherNow, &[]).map_or(0, |r| r[0] as u32);
    }
}

/// The title's rain overrides (1.0.2.1), each off while below 0: the rain falling (`RAIN_SET`,
/// a pair read each frame in place of the weather's own rain when set) and the ground's
/// wetness (`WET_SET`, `PUDDLES_SET`, set at once in place of building up under the rain).
const RAIN_SET: usize = 0x9e6_ffd0;
const WET_SET: usize = 0xab4_6410;
const PUDDLES_SET: usize = 0xab4_6414;
/// What the trainer's rain sets: both halves of the rain pair, then the wetness. The rain each
/// frame is the mean of what the pair's two halves drive (the falling rain and the rain's
/// second part), so with the first half alone full rain came to half.
const RAIN_AT: [usize; 4] = [RAIN_SET, RAIN_SET + 4, WET_SET, PUDDLES_SET];
/// Where the title reads them: `vmovaps xmm9, [RAIN_SET]`, `vmovss xmm7, [WET_SET]`,
/// `vmovss xmm0, [PUDDLES_SET]`.
const RAIN_SET_READS: [(usize, &str); 3] = [
    (0xe5_f923, "C5 78 28 0D A5 06 01 09"),
    (0xd7_4c1b, "C5 FA 10 3D ED 17 DD 09"),
    (0xd7_4d76, "C5 FA 10 05 96 16 DD 09"),
];
/// The overrides as the title had them before the trainer's rain, put back when it stops.
static RAIN_BEFORE: Mutex<Option<[f32; 4]>> = Mutex::new(None);

/// Makes `rain` fall at once, the ground as wet, or (`None`) gives the title its own rain back.
fn rain_override(rain: Option<f32>) {
    let mut before = RAIN_BEFORE.lock().unwrap_or_else(|e| e.into_inner());
    if rain.is_none() && before.is_none() {
        return;
    }
    if !RAIN_SET_READS.iter().all(|&(rva, code)| direct::code_at(rva, code)) {
        return;
    }
    let b = direct::base();
    let at = RAIN_AT.map(|rva| b + rva);
    let values = match rain {
        Some(rain) => {
            if before.is_none() {
                let mut was = [0.0; 4];
                for (w, &a) in was.iter_mut().zip(&at) {
                    let Some(v) = direct::read::<f32>(a) else { return };
                    *w = v;
                }
                *before = Some(was);
            }
            [rain; 4]
        }
        None => before.take().unwrap_or([-1.0; 4]),
    };
    for (&a, v) in at.iter().zip(values) {
        // SAFETY: the title's own override floats, read as such by the code checked above;
        // the script thread is the one the title updates them from.
        unsafe { std::ptr::write_volatile(a as *mut f32, v) };
    }
}

/// The title's rain (1.0.2.1): a pointer to the rain under way, whose strength (+4) times its
/// build-up (+8) is the rain's amount each frame (`RAIN_READ`), the build-up climbing from
/// next to nothing to 1 over a long time.
const RAIN_NOW: usize = 0x9e6_fe70;
const RAIN_READ: usize = 0xe5_fb30;
/// `vmovss xmm0, [rax+4]; vmulss xmm0, xmm0, [rax+8]`.
const RAIN_READ_CODE: &str = "C5 FA 10 40 04 C5 FA 59 40 08";

/// A rain the trainer's weather makes starts at full strength, as a cut does, instead of
/// building up over minutes.
fn full_rain() {
    if !direct::code_at(RAIN_READ, RAIN_READ_CODE) {
        return;
    }
    let Some(rain) = direct::read::<usize>(direct::base() + RAIN_NOW).filter(|&p| direct::plausible(p)) else {
        return;
    };
    let Some([strength, build_up]) = direct::read::<[f32; 2]>(rain + 4) else { return };
    if strength > 0.0 && build_up < 1.0 {
        // SAFETY: the title's rain, found through its own pointer and read just above;
        // the script thread is the one that updates it.
        unsafe { std::ptr::write_volatile((rain + 8) as *mut f32, 1.0) };
    }
}

/// The title's weather alias count (1.0.2.1): the name lookup at `WEATHER_LOOKUP` turns a
/// name into another first, through this many pairs.
const WEATHER_ALIASES: usize = 0xab4_5ed4;
const WEATHER_LOOKUP: usize = 0x1cd_5210;
/// The lookup's first instruction: `mov eax, [rip + 0x8e70cbe]` (the alias count).
const WEATHER_LOOKUP_CODE: &str = "8B 05 BE 0C E7 08";

/// Runs `f` (a weather script function, on the script thread) with the title's weather
/// aliases left out, so a name picks its own type: "rain" rains instead of being the dry
/// "am_rain". The count is put back at once; nothing else reads it in between.
fn without_weather_aliases(f: impl FnOnce()) {
    let at = direct::base() + WEATHER_ALIASES;
    let saved = direct::code_at(WEATHER_LOOKUP, WEATHER_LOOKUP_CODE).then(|| direct::read::<u32>(at)).flatten();
    let Some(saved) = saved else {
        return f();
    };
    // SAFETY: the title's own count, in its writable data, checked by the lookup's code
    // above; set and put back on the script thread, which is the one that reads it.
    unsafe { std::ptr::write_volatile(at as *mut u32, 0) };
    f();
    unsafe { std::ptr::write_volatile(at as *mut u32, saved) };
}

/// The ground under (x, y) once loaded.
fn probe(x: f32, y: f32) -> Option<f32> {
    let at = v3([x, y, 1000.0]);
    let mut z = 0u64;
    let mut normal = [0u64; 4];
    let hit = truthy(call(N::GetGroundZAndNormal, &[at[0], at[1], &raw mut z as u64, normal.as_mut_ptr() as u64]));
    let z = f32::from_bits(z as u32);
    (hit && z.is_finite()).then_some(z)
}

fn water(x: f32, y: f32, above: f32) -> Option<f32> {
    let at = v3([x, y, above]);
    let mut h = 0u64;
    let ok = truthy(call(N::GetWaterHeight, &[at[0], at[1], &raw mut h as u64]));
    let h = f32::from_bits(h as u32);
    (ok && h.is_finite() && h > -20.0 && h < 300.0).then_some(h)
}

/// One update of a waypoint teleport: the entity is held at the heights of
/// [`LANDING_STEPS`] while the ground there loads, then put on it.
fn landing_step(t: &mut Thread, now: Instant) {
    let Some(l) = t.landing.as_mut() else { return };
    let up = if l.car { 1.5 } else { 1.0 };
    let finish = |e: [u64; 2], at: [f32; 3], car: bool| {
        put(e, at);
        ent(N::FreezeEntityPosition, e, &[0]);
        let zero = v3([0.0; 3]);
        ent(N::SetEntityVelocity, e, &[zero[0], zero[1]]);
        if car {
            ent(N::SetVehicleOnGroundProperly, e, &[0, 0, 0]);
        }
    };
    if let Some((ground, since)) = l.ground {
        // Found: settle a moment on it while more of it loads.
        let ground = probe(l.x, l.y).filter(|g| (g - ground).abs() > 0.3).unwrap_or(ground);
        l.ground = Some((ground, since));
        let req = v3([l.x, l.y, ground]);
        call(N::RequestCollisionAtCoord, &[req[0], req[1]]);
        put(l.e, [l.x, l.y, ground + up]);
        if now.duration_since(since) >= LANDING_SETTLE {
            let z = match water(l.x, l.y, ground + 3.0).filter(|h| *h > ground + 0.3) {
                Some(h) => h + if l.car { up } else { 0.5 },
                None => ground + up,
            };
            let (e, at, car) = (l.e, [l.x, l.y, z], l.car);
            t.landing = None;
            finish(e, at, car);
            note("trainer.done.teleported".to_owned());
        }
        return;
    }
    if now.duration_since(l.started) >= LANDING_BUDGET {
        let (e, car) = (l.e, l.car);
        let to = match water(l.x, l.y, 40.0) {
            Some(h) => [l.x, l.y, h + 0.5],
            None => {
                note("trainer.done.no_ground".to_owned());
                l.home
            }
        };
        t.landing = None;
        finish(e, to, car);
        return;
    }
    let (h, ms) = LANDING_STEPS[l.step % LANDING_STEPS.len()];
    if now.duration_since(l.step_at) >= Duration::from_millis(ms) {
        l.step += 1;
        l.step_at = now;
    }
    let req = v3([l.x, l.y, h]);
    call(N::RequestCollisionAtCoord, &[req[0], req[1]]);
    put(l.e, [l.x, l.y, h]);
    if let Some(z) = probe(l.x, l.y) {
        l.ground = Some((z, now));
    }
}

// --- The script functions, matched against 1.0.2.1 (see `install`) ---

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
enum N {
    PlayerPedId,
    GetPlayerIndex,
    GetVehiclePedIsUsing,
    SetEntityInvincible,
    SetPedConfigFlag,
    SetPedInfiniteAmmoAllWeapons,
    GetPedMaxHealth,
    SetEntityHealth,
    SetPedCanRagdoll,
    SetPlayerDefenseTypeModifier,
    SetPedFallDamageScale,
    SetSpecialAbilityMeter,
    SetPlayerHealthRechargeMultiplier,
    SetEntityProofs,
    SetRagdollBlockingFlags,
    ClearRagdollBlockingFlags,
    SetPedCanRagdollFromPlayerImpact,
    SetEveryoneIgnorePlayer,
    AbsolvePedByFaction,
    SetWantedActionInhibited,
    ClearPlayerWantedLevel,
    SetMaxWantedLevel,
    SetWantedLevelForPed,
    GetPlayerWantedLevel,
    SetCreateRandomCops,
    SetPedDensityMultiplierThisFrame,
    SetAmbientPedDensityMultiplierThisFrame,
    SetScenarioPedDensityMultiplierThisFrame,
    SetVehicleDensityMultiplierThisFrame,
    SetRandomVehicleDensityMultiplierThisFrame,
    SetVehicleDensityMultiplierOnRoadsThisFrame,
    SetVehicleFixed,
    SetVehicleDirtLevel,
    SetVehicleMudLevel,
    SetInteriorDirtLevel,
    SetVehicleWetLevel,
    ResetAllVehicleDirt,
    RemoveDecalsFromVehicle,
    GetEntityRotation,
    SetEntityRotation,
    SetVehicleOnGroundProperly,
    SetVehicleForwardSpeed,
    SetPetrolLevelFraction,
    SetVehicleStrong,
    SetVehicleTyresCanBurst,
    HasNitrous,
    AddVehicleCustomItem,
    SetNitrousLevel,
    SetClockTime,
    SetWeatherType,
    SetWeatherTypeFrozen,
    ClearWeatherTypePersist,
    ClearOverrideWeather,
    WeatherNow,
    SetWindAtLeast,
    SetFireAmmo,
    SetExplosiveAmmo,
    IsWaypointActive,
    GetWaypointCoords,
    GetEntityCoords,
    SetEntityCoords,
    GetOffsetFromEntityInWorldCoords,
    FreezeEntityPosition,
    SetEntityVelocity,
    RequestCollisionAtCoord,
    GetGroundZAndNormal,
    GetWaterHeight,
    DiscardCrimesOfPed,
    ClearPedCrimesForFaction,
    ClearPedLawRecordsForFaction,
    CancelAllPoliceReports,
    ResetWantedLevelDifficulty,
    AbsolvePedCrimes,
    ClearCrimeRecordForPed,
    AbsolvePedFromWitnesses,
    GetWantedIncidentForPed,
    IsIncidentValid,
    DeleteIncident,
    ClearPedLawJurisdiction,
    AbsolvePedRecognition,
    SetEntityAlpha,
    ResetEntityAlpha,
    SetDamageModifierForDamageType,
    GetMeleeTargetForPed,
    GetEntityHealth,
    HasEntityBeenDamagedByEntity,
    ApplyForceToEntityCenterOfMass,
    GetGameplayCamRot,
    GetCurrentPedWeapon,
    SetWeaponSoot,
    SetWeaponDirt,
    SetWeaponRust,
    SetWeaponNeverDegrade,
    GetFactionStandingForEntity,
    SetFactionStandingForEntity,
    IsPedDeadOrDying,
    IsPlayerBeingArrested,
    IsScreenFadedOut,
    SetControlValueNextFrame,
    IsCutscenePlaying,
    SetMeshWetnessLocked,
    SetPedWetnessHeight,
    ClearPedWetness,
    SetPedWetnessFadeTarget,
    SetPedWetnessAmount,
    SetPedHairWetness,
    SetOutfitWetnessLevel,
    GetTimecycleModifierIndex,
    SetTimecycleModifier,
    ClearTimecycleModifier,
    AddStateRequest,
    ClearStateRequest,
    GetCurrentPlayerId,
    SetFocusPosAndVel,
    GetGameplayCamCoord,
    ClearFocus,
    ChangePlayerToPed,
    GetPartnerCharacterHash,
    QueryPerscharIndexFromHash,
    GetPerscharPedIndex,
    DoesEntityExist,
    IsPlayerSwitchInProgress,
    CharacterIsSwitching,
    HasRouteInGpsSlot,
    SetVehicleEngineOn,
    IsVehicleEngineOn,
    SetVehicleLights,
    GetVehicleDoorAngleRatio,
    SetVehicleDoorsShut,
    SetVehicleDoorOpen,
    SetVehicleIndicatorLights,
    IsVehicleSirenOn,
    SetVehicleSiren,
    SetEmergencyVehicleSirenState,
    GetVehicleDoorLockStatus,
    DoorsLocked,
    SetVehicleNeonSides,
    SetVehicleCanBeVisiblyDamaged,
    SetVehicleHasUnbreakableLights,
    SetDisableVehicleEngineFires,
    SetDisableVehiclePetrolTankFires,
    SetEntityVisible,
    GetPlayerRadioStationHash,
    GetCurrentTrackTimeRemaining,
    SkipRadioStationForward,
    OverrideOceanBeaufortScale,
    SetGlobalWaterHeightOffset,
    SetMinimapFowRevealCoordinate,
    SetMinimapFowShouldUpdate,
    FindClosestVehicleNode,
    GetVehicleNodePosition,
    GetLastEndPointOfRouteInGpsSlot,
    AddExplosion,
    GetTemperValue,
    GetTemperCondition,
    SetTemperCondition,
    SetTemperValue,
    GetTemperLevel,
    GetEntityModel,
    GetClosestVehicle,
    SetPedIntoVehicle,
    GetPedInVehicleSeat,
    SetVehicleIsStolen,
    SetVehicleHasBeenOwnedByPlayer,
    SetVehicleInfluencesWantedLevel,
    GetClockHours,
    GetClockMinutes,
    TaskEnterVehicle,
    TaskVehicleDriveToCoord,
    TaskGoStraightToCoord,
    ClearPedTasks,
    SetMillisecondsPerGameMinute,
    SetClockDate,
    SetEntityAsMissionEntity,
    SetEntityCoordsNoOffset,
    SetEntityCompletelyDisableCollision,
    SetVehicleSpecialLights,
    SetEntityNoCollisionEntity,
    SetEntityAngularVelocity,
    GetFrameTime,
    SetVehicleBrakeLights,
    GetGameTimer,
    SetDisableSuperdummy,
    SetEntityFadeIn,
    SetSirenWithNoDriver,
    ShootSingleBulletBetweenCoords,
}

const COUNT: usize = 186;

/// Each [`N`]'s RVA in 1.0.2.1 and the hash its guard names, in [`N`]'s order.
const TABLE: [Native; COUNT] = [
    Native { rva: 0x4504480, hash: 0x6471f11ff69d8a77 }, // PlayerPedId
    Native { rva: 0x4501320, hash: 0x26a8372bb81c7a4f }, // GetPlayerIndex
    Native { rva: 0x4bf5050, hash: 0xe5d157829f6b52fe }, // GetVehiclePedIsUsing
    Native { rva: 0x3c14370, hash: 0x3bd903475a3c78c9 }, // SetEntityInvincible
    Native { rva: 0x4bd8670, hash: 0x40be3b9ce6ec01b3 }, // SetPedConfigFlag
    Native { rva: 0x4a90bd0, hash: 0xb97496400434a90c }, // SetPedInfiniteAmmoAllWeapons
    Native { rva: 0x4bcd2c0, hash: 0x17cdb10cb8ff5be9 }, // GetPedMaxHealth
    Native { rva: 0x3c13be0, hash: 0x742054ea53d89812 }, // SetEntityHealth
    Native { rva: 0x4bd83b0, hash: 0xa95ab1d54ed7c88f }, // SetPedCanRagdoll
    Native { rva: 0x4507db0, hash: 0x1ac032fa6c0b6635 }, // SetPlayerDefenseTypeModifier
    Native { rva: 0x4bd8cd0, hash: 0x904a2993ea9f3327 }, // SetPedFallDamageScale
    Native { rva: 0x4508320, hash: 0x74c5d2daf356c98e }, // SetSpecialAbilityMeter
    Native { rva: 0x4507fd0, hash: 0x14308f2177663dbb }, // SetPlayerHealthRechargeMultiplier
    Native { rva: 0x3c14ac0, hash: 0x9076f4470511f663 }, // SetEntityProofs
    Native { rva: 0x4bdb3b0, hash: 0x988d727bd996a138 }, // SetRagdollBlockingFlags
    Native { rva: 0x4bc8860, hash: 0x302ff5b42792efe0 }, // ClearRagdollBlockingFlags
    Native { rva: 0x4bd8330, hash: 0x16f545da2066c11a }, // SetPedCanRagdollFromPlayerImpact
    Native { rva: 0x3e90490, hash: 0x76da47adcb9cf589 }, // SetEveryoneIgnorePlayer
    Native { rva: 0x3c04080, hash: 0xf617195306751ec8 }, // AbsolvePedByFaction
    Native { rva: 0x3e91860, hash: 0xc6e004e4798b2ec7 }, // SetWantedActionInhibited
    Native { rva: 0x3e83400, hash: 0x6d738559b1b46693 }, // ClearPlayerWantedLevel
    Native { rva: 0x3e90b70, hash: 0x11dc91e6d75b42d3 }, // SetMaxWantedLevel
    Native { rva: 0x3e91db0, hash: 0x88c97e5e37d82c5f }, // SetWantedLevelForPed
    Native { rva: 0x3e885a0, hash: 0xf6740262543acd06 }, // GetPlayerWantedLevel
    Native { rva: 0x4bd5f60, hash: 0xfdb2ac92efd1974d }, // SetCreateRandomCops
    Native { rva: 0x4bd8960, hash: 0x20e10293d13add21 }, // SetPedDensityMultiplierThisFrame
    Native { rva: 0x4bdbd40, hash: 0x1df591da54f2aac0 }, // SetAmbientPedDensityMultiplierThisFrame
    Native { rva: 0x4bdb5e0, hash: 0x5e3fc76785aa9ebc }, // SetScenarioPedDensityMultiplierThisFrame
    Native { rva: 0x4a92990, hash: 0x03d84ecc9f9c8b14 }, // SetVehicleDensityMultiplierThisFrame
    Native { rva: 0x4a90fd0, hash: 0x6f1e15f3e06e2bbb }, // SetRandomVehicleDensityMultiplierThisFrame
    Native { rva: 0x4a92940, hash: 0x48e24b3273b0167d }, // SetVehicleDensityMultiplierOnRoadsThisFrame
    Native { rva: 0x4a93300, hash: 0x562e51a9867eed7d }, // SetVehicleFixed
    Native { rva: 0x4a92aa0, hash: 0x116ea2f58a73cb9f }, // SetVehicleDirtLevel
    Native { rva: 0x4a906d0, hash: 0x9b34cd75b2ea1b68 }, // SetVehicleMudLevel
    Native { rva: 0x4a90070, hash: 0x5575cdeb38c8b5a0 }, // SetInteriorDirtLevel
    Native { rva: 0x4a94e90, hash: 0x9042e078a5544f60 }, // SetVehicleWetLevel
    Native { rva: 0x4a8d7a0, hash: 0x64f3f1110638a77e }, // ResetAllVehicleDirt
    Native { rva: 0x3c10cb0, hash: 0x28d1ea2eead34512 }, // RemoveDecalsFromVehicle
    Native { rva: 0x3c0a7b0, hash: 0x3cd34b701f635079 }, // GetEntityRotation
    Native { rva: 0x3c14d00, hash: 0x0121bbe16337ceb2 }, // SetEntityRotation
    Native { rva: 0x4a94020, hash: 0xfe1f80ad8d9cccda }, // SetVehicleOnGroundProperly
    Native { rva: 0x4a933c0, hash: 0x60ed09180606d50b }, // SetVehicleForwardSpeed
    Native { rva: 0x4a90d90, hash: 0x27af2b2cb362ac7b }, // SetPetrolLevelFraction
    Native { rva: 0x4a949c0, hash: 0x36077fc254ceaaea }, // SetVehicleStrong
    Native { rva: 0x4a94d40, hash: 0xcaef901a142f5b16 }, // SetVehicleTyresCanBurst
    Native { rva: 0x4a88170, hash: 0xcac43a3df62352dd }, // HasNitrous
    Native { rva: 0x4a7e390, hash: 0xf8d9720ab9633c40 }, // AddVehicleCustomItem
    Native { rva: 0x4a907b0, hash: 0xf8608bd96bb7a1e7 }, // SetNitrousLevel
    Native { rva: 0x3cd69a0, hash: 0x04d21127c5ad3a60 }, // SetClockTime
    Native { rva: 0x3e920d0, hash: 0x01f6a4a5a6e8b0e5 }, // SetWeatherType
    Native { rva: 0x3e91fc0, hash: 0x247eeb5028b53208 }, // SetWeatherTypeFrozen
    Native { rva: 0x3e83470, hash: 0xece1b51627a201a3 }, // ClearWeatherTypePersist
    Native { rva: 0x3e830b0, hash: 0x9001c33c7f5c670e }, // ClearOverrideWeather
    Native { rva: 0x3e86810, hash: 0x09d5557caefde2c9 }, // WeatherNow
    Native { rva: 0x3e921a0, hash: 0x23fb56602ff3d27d }, // SetWindAtLeast
    Native { rva: 0x3e905e0, hash: 0x080ffe81eda3499e }, // SetFireAmmo
    Native { rva: 0x3e90510, hash: 0xfc2fb742a0e6a6f3 }, // SetExplosiveAmmo
    Native { rva: 0x44c0de0, hash: 0x3954a11bdfd4e440 }, // IsWaypointActive
    Native { rva: 0x44be440, hash: 0x3c0878c4d64cf2f8 }, // GetWaypointCoords
    Native { rva: 0x3c09d00, hash: 0x6c660bb25792a0f9 }, // GetEntityCoords
    Native { rva: 0x3c13760, hash: 0xf9f5fd94f97bc258 }, // SetEntityCoords
    Native { rva: 0x3c0bd10, hash: 0x4f1ed7b7e7660cd7 }, // GetOffsetFromEntityInWorldCoords
    Native { rva: 0x3c08a00, hash: 0x294e68ab82610485 }, // FreezeEntityPosition
    Native { rva: 0x3c14f10, hash: 0x91692e90e3664484 }, // SetEntityVelocity
    Native { rva: 0x4469e80, hash: 0x9d5fcc36f5c8df0e }, // RequestCollisionAtCoord
    Native { rva: 0x3e85910, hash: 0x9ce61954d5d63565 }, // GetGroundZAndNormal
    Native { rva: 0x4a879a0, hash: 0xd77ec09603574dc0 }, // GetWaterHeight
    Native { rva: 0x3e83c20, hash: 0x26c0fed09e467c98 }, // DiscardCrimesOfPed
    Native { rva: 0x3c06460, hash: 0xd2e370f78b14a944 }, // ClearPedCrimesForFaction
    Native { rva: 0x3c06570, hash: 0xa69a47ff7face4e7 }, // ClearPedLawRecordsForFaction
    Native { rva: 0x4bf26c0, hash: 0x898f4e904b06f050 }, // CancelAllPoliceReports
    Native { rva: 0x3e8fbd0, hash: 0x7174f351f9d2eb0e }, // ResetWantedLevelDifficulty
    Native { rva: 0x3c040e0, hash: 0x86c2f731ea528e4d }, // AbsolvePedCrimes
    Native { rva: 0x3e82fa0, hash: 0xde5e897c76041647 }, // ClearCrimeRecordForPed
    Native { rva: 0x3c04150, hash: 0x18c604751d80ce34 }, // AbsolvePedFromWitnesses
    Native { rva: 0x3e88160, hash: 0xc6083b9eaaa46238 }, // GetWantedIncidentForPed
    Native { rva: 0x3e8bd90, hash: 0x2beddb95c60d4e45 }, // IsIncidentValid
    Native { rva: 0x3e83ab0, hash: 0x9551f511a302f0f2 }, // DeleteIncident
    Native { rva: 0x3e831f0, hash: 0x0e31a388b1913533 }, // ClearPedLawJurisdiction
    Native { rva: 0x3c041b0, hash: 0x765eeacc6cbcdd50 }, // AbsolvePedRecognition
    Native { rva: 0x3c12e30, hash: 0xe2618458f20896d4 }, // SetEntityAlpha
    Native { rva: 0x3c11d20, hash: 0xb88626548bb4610b }, // ResetEntityAlpha
    Native { rva: 0x4bd5fb0, hash: 0x382010f8e2e729cb }, // SetDamageModifierForDamageType
    Native { rva: 0x4bcb5b0, hash: 0xed6802c6e75c1611 }, // GetMeleeTargetForPed
    Native { rva: 0x3c09f50, hash: 0x158c3f087dc97878 }, // GetEntityHealth
    Native { rva: 0x3c0d1a0, hash: 0xeebc537984918413 }, // HasEntityBeenDamagedByEntity
    Native { rva: 0x3c057c0, hash: 0xaccb24c8ce258313 }, // ApplyForceToEntityCenterOfMass
    Native { rva: 0x3cd1fc0, hash: 0xa7d6a859fdad2d4a }, // GetGameplayCamRot
    Native { rva: 0x4a82950, hash: 0x465fe2abc5781bb4 }, // GetCurrentPedWeapon
    Native { rva: 0x4a96ba0, hash: 0x13271b19192bee83 }, // SetWeaponSoot
    Native { rva: 0x4a8f5b0, hash: 0x73406ed11f4030b6 }, // SetWeaponDirt
    Native { rva: 0x4a96b40, hash: 0xd24bf2c8f2e87588 }, // SetWeaponRust
    Native { rva: 0x4a8f550, hash: 0x778a1eda835e6355 }, // SetWeaponNeverDegrade
    Native { rva: 0x3c0acb0, hash: 0x1df6322485c715f2 }, // GetFactionStandingForEntity
    Native { rva: 0x3c15210, hash: 0xbb220f6518a9d70e }, // SetFactionStandingForEntity
    Native { rva: 0x4bd0030, hash: 0x7736afc7cce82124 }, // IsPedDeadOrDying
    Native { rva: 0x3e8bb00, hash: 0x9c3a7c8b37e7c516 }, // IsPlayerBeingArrested
    Native { rva: 0x3cd4910, hash: 0x20d007b80ab8d37f }, // IsScreenFadedOut
    Native { rva: 0x4bd5e70, hash: 0x045c4fa1175da798 }, // SetControlValueNextFrame
    Native { rva: 0x4bf56c0, hash: 0x5729033625eda6f2 }, // IsCutscenePlaying
    Native { rva: 0x3e90c10, hash: 0x1de2344762d1ae35 }, // SetMeshWetnessLocked
    Native { rva: 0x4bdac40, hash: 0x2da8e55fbb349bb8 }, // SetPedWetnessHeight
    Native { rva: 0x4bc8650, hash: 0x255bc181638df889 }, // ClearPedWetness
    Native { rva: 0x4bdabb0, hash: 0xfd9c071918446fc4 }, // SetPedWetnessFadeTarget
    Native { rva: 0x4bdaac0, hash: 0x8f175d3406300a44 }, // SetPedWetnessAmount
    Native { rva: 0x4bd9040, hash: 0x10128fd6a87ee4a5 }, // SetPedHairWetness
    Native { rva: 0x4bd75c0, hash: 0xf035151831499b64 }, // SetOutfitWetnessLevel
    Native { rva: 0x3c0c9d0, hash: 0x6c1d4c2c58fac6bd }, // GetTimecycleModifierIndex
    Native { rva: 0x3c16530, hash: 0xdf6b189febc2f881 }, // SetTimecycleModifier
    Native { rva: 0x3c066f0, hash: 0x29cb6e04f1c0b50d }, // ClearTimecycleModifier
    Native { rva: 0x4507d60, hash: 0xd9ee36d7a7d55161 }, // AddStateRequest
    Native { rva: 0x44fd680, hash: 0xccfb5b184d9361ea }, // ClearStateRequest
    Native { rva: 0x44fefd0, hash: 0x726ffb7950d1eb82 }, // GetCurrentPlayerId
    Native { rva: 0x446a220, hash: 0x99babf1dda091077 }, // SetFocusPosAndVel
    Native { rva: 0x3cd1e40, hash: 0xf467a691a6acdfdf }, // GetGameplayCamCoord
    Native { rva: 0x445c750, hash: 0x1b6c104179335083 }, // ClearFocus
    Native { rva: 0x44fcea0, hash: 0x0ab768c90340657c }, // ChangePlayerToPed
    Native { rva: 0x45009e0, hash: 0xd619914e19aa62dd }, // GetPartnerCharacterHash
    Native { rva: 0x4bd3b00, hash: 0xcff4391aeed220a9 }, // QueryPerscharIndexFromHash
    Native { rva: 0x4bce040, hash: 0x9351e011ce38f58e }, // GetPerscharPedIndex
    Native { rva: 0x3c07510, hash: 0xd1f0e9882bd42914 }, // DoesEntityExist
    Native { rva: 0x445fe00, hash: 0xad6886e212df34e0 }, // IsPlayerSwitchInProgress
    Native { rva: 0x3e86cf0, hash: 0xdddb538e4c474272 }, // CharacterIsSwitching
    Native { rva: 0x3c0d490, hash: 0xa62271c0366ecba9 }, // HasRouteInGpsSlot
    Native { rva: 0x4a93160, hash: 0x3465d18749b305eb }, // SetVehicleEngineOn
    Native { rva: 0x4a839c0, hash: 0xd33613cfe552cf8a }, // IsVehicleEngineOn
    Native { rva: 0x4a93c10, hash: 0x6ad351829d60f5f1 }, // SetVehicleLights
    Native { rva: 0x4a86410, hash: 0x098a5d55219febd4 }, // GetVehicleDoorAngleRatio
    Native { rva: 0x4a93040, hash: 0xa4ee0da55b00329b }, // SetVehicleDoorsShut
    Native { rva: 0x4a92e20, hash: 0x5b98dbedaaf31c6d }, // SetVehicleDoorOpen
    Native { rva: 0x4a938a0, hash: 0x1561a233a564614a }, // SetVehicleIndicatorLights
    Native { rva: 0x4a8a7e0, hash: 0x2bd8340a7e0612f6 }, // IsVehicleSirenOn
    Native { rva: 0x4a94660, hash: 0xbf8db1700ae93dc1 }, // SetVehicleSiren
    Native { rva: 0x4a8f360, hash: 0x23e82748bcee97b8 }, // SetEmergencyVehicleSirenState
    Native { rva: 0x4a86480, hash: 0xb0db962c379802eb }, // GetVehicleDoorLockStatus
    Native { rva: 0x4a92fe0, hash: 0xf8a2aa2669087595 }, // DoorsLocked
    Native { rva: 0x4a927b0, hash: 0x10bb3cfc3250a9d5 }, // SetVehicleNeonSides
    Native { rva: 0x4a92270, hash: 0x17eeabe3b407ece5 }, // SetVehicleCanBeVisiblyDamaged
    Native { rva: 0x4a93720, hash: 0xfd75fa0d36fc7aa1 }, // SetVehicleHasUnbreakableLights
    Native { rva: 0x4a80870, hash: 0xd4f946a12eb911a0 }, // SetDisableVehicleEngineFires
    Native { rva: 0x4a80930, hash: 0xe64fb50048f67954 }, // SetDisableVehiclePetrolTankFires
    Native { rva: 0x3c14f80, hash: 0x37b27ed0e86b4b03 }, // SetEntityVisible
    Native { rva: 0x4bf48c0, hash: 0x0329d4db2fc4c2d5 }, // GetPlayerRadioStationHash
    Native { rva: 0x4bf3d90, hash: 0xc5b48e0fbde625bf }, // GetCurrentTrackTimeRemaining
    Native { rva: 0x4bf9850, hash: 0x26b0b99597630ca0 }, // SkipRadioStationForward
    Native { rva: 0x4a8c360, hash: 0x077ec09603f21411 }, // OverrideOceanBeaufortScale
    Native { rva: 0x4a8faf0, hash: 0x0e6ab09603f21411 }, // SetGlobalWaterHeightOffset
    Native { rva: 0x44c26c0, hash: 0xa99134918ccb7bfd }, // SetMinimapFowRevealCoordinate
    Native { rva: 0x44c36e0, hash: 0x0815ac2c9cd55ef4 }, // SetMinimapFowShouldUpdate
    Native { rva: 0x445d730, hash: 0x079672557ddcddd8 }, // FindClosestVehicleNode
    Native { rva: 0x445f5c0, hash: 0xdb211e0471728d00 }, // GetVehicleNodePosition
    Native { rva: 0x3c0b660, hash: 0x249a764b1f4692db }, // GetLastEndPointOfRouteInGpsSlot
    Native { rva: 0x3c04930, hash: 0x6256dacf8290a709 }, // AddExplosion
    Native { rva: 0x4502060, hash: 0xdbc5fd94e329b1b7 }, // GetTemperValue
    Native { rva: 0x4501fa0, hash: 0x8e7e5529d775cc9f }, // GetTemperCondition
    Native { rva: 0x4508c60, hash: 0xb99ba0e3611effbb }, // SetTemperCondition
    Native { rva: 0x4508d50, hash: 0x4fa3a918d3a62600 }, // SetTemperValue
    Native { rva: 0x4502000, hash: 0x6fd083ffcf8d1155 }, // GetTemperLevel
    Native { rva: 0x3c0a460, hash: 0x6def2c9a2589560c }, // GetEntityModel
    Native { rva: 0x4a824c0, hash: 0xc9bae7e4ad0ba2fc }, // GetClosestVehicle
    Native { rva: 0x4bf8ea0, hash: 0x61e3f9c208a4f29d }, // SetPedIntoVehicle
    Native { rva: 0x4a85110, hash: 0x8f49ac9944bf22dd }, // GetPedInVehicleSeat
    Native { rva: 0x4a93af0, hash: 0x200da36593cd037e }, // SetVehicleIsStolen
    Native { rva: 0x4a935a0, hash: 0x12c6863a44a5c057 }, // SetVehicleHasBeenOwnedByPlayer
    Native { rva: 0x4a93970, hash: 0x02afe25d3e7bd0bf }, // SetVehicleInfluencesWantedLevel
    Native { rva: 0x3cd0e10, hash: 0x3d4e6e6637d30df7 }, // GetClockHours
    Native { rva: 0x3cd0e60, hash: 0x47dc2440b1e9ddce }, // GetClockMinutes
    Native { rva: 0x4bfa020, hash: 0xb92f63573df1af55 }, // TaskEnterVehicle
    Native { rva: 0x44c9120, hash: 0x9a6288581d5d55d0 }, // TaskVehicleDriveToCoord
    Native { rva: 0x44c5be0, hash: 0xb0e190742894a84b }, // TaskGoStraightToCoord
    Native { rva: 0x44bd630, hash: 0xe9500d321e10c3ed }, // ClearPedTasks
    Native { rva: 0x3cd7780, hash: 0xb7253097fb1124c7 }, // SetMillisecondsPerGameMinute
    Native { rva: 0x3cd68f0, hash: 0xa9d6be1dfd52cf6d }, // SetClockDate
    Native { rva: 0x3c12f00, hash: 0xf7d1a79123e63d77 }, // SetEntityAsMissionEntity
    Native { rva: 0x3c136d0, hash: 0x53e25c7adc65ccae }, // SetEntityCoordsNoOffset
    Native { rva: 0x3c13540, hash: 0xb7ec78a51fa7f137 }, // SetEntityCompletelyDisableCollision
    Native { rva: 0x4a94780, hash: 0x1b9107b9a2ddff65 }, // SetVehicleSpecialLights
    Native { rva: 0x3c14850, hash: 0x7ddc3c721fc840f9 }, // SetEntityNoCollisionEntity
    Native { rva: 0x3c12e90, hash: 0x6c024422f1cac1ea }, // SetEntityAngularVelocity
    Native { rva: 0x3e85740, hash: 0xeb31c3c7a18dfdd6 }, // GetFrameTime
    Native { rva: 0x4a92030, hash: 0x50da6ad7e0691af6 }, // SetVehicleBrakeLights
    Native { rva: 0x3e85810, hash: 0x582c0998b0981713 }, // GetGameTimer
    Native { rva: 0x4a8eff0, hash: 0x2646bdfde8e92878 }, // SetDisableSuperdummy
    Native { rva: 0x3c139a0, hash: 0xbbfb173656e19306 }, // SetEntityFadeIn
    Native { rva: 0x4bf9430, hash: 0x4691430de010f97c }, // SetSirenWithNoDriver
    Native { rva: 0x3e844a0, hash: 0x389f90d37989ab34 }, // ShootSingleBulletBetweenCoords
];


#[cfg(test)]
mod tests {

    /// Each merged row: held rows' picks are switches, other rows' actions; none is under
    /// two rows, and every pick has its name in English.
    #[test]
    fn merged_rows_are_rows_of_options_that_exist() {
        let mut seen = std::collections::HashSet::new();
        for (g, row) in GROUPS.iter().enumerate() {
            let i = idx(row.key);
            assert!(!ACTIONS[i].toggle && group_of(i) == Some(g) && !in_group(i), "{}", row.key);
            assert!(row.picks.len() >= 2 && row.picks.len() <= 8, "{}", row.key);
            for (k, pick) in row.picks.iter().enumerate() {
                assert_eq!(pick.is_empty(), row.held && k == 0, "{} pick {k}", row.key);
                for key in pick.iter() {
                    assert_eq!(ACTIONS[idx(key)].toggle, row.held, "{key} under {}", row.key);
                    assert!(in_group(idx(key)), "{key}");
                }
                if !(row.held && k == 0) {
                    let name = format!("trainer.{}.pick{k}", row.key);
                    assert!(larp_core::i18n::lookup(&name).is_some(), "{name} has no English text");
                }
            }
            for key in row.picks.iter().flat_map(|p| p.iter()).collect::<std::collections::HashSet<_>>() {
                assert!(seen.insert(*key), "{key} is under two rows");
            }
        }
        assert!(GROUPS.len() <= GROUP_PICK.len());
        // Every row F1 lists has its name and help.
        for (i, d) in ACTIONS.iter().enumerate().filter(|&(i, _)| !in_group(i)) {
            for part in ["label", "about"] {
                let key = format!("trainer.{}.{part}", d.key);
                assert!(larp_core::i18n::lookup(&key).is_some(), "{key} ({i}) has no English text");
            }
        }
    }

    /// A held row set to each pick reads back as that pick, and leaves every other switch as
    /// it was (the bug this guards: a set that cleared switches outside the row).
    #[test]
    fn a_held_row_reads_back_the_pick_it_was_set_to() {
        let other = 1 << idx("invincible") | 1 << idx("sync_clock");
        for (g, row) in GROUPS.iter().enumerate().filter(|(_, r)| r.held) {
            for k in 0..row.picks.len() {
                let on = group_bits(g, k, other);
                assert_eq!(group_pick(g, on), k, "{} pick {k}", row.key);
                assert_eq!(on & other, other, "{} pick {k} turned another switch off", row.key);
            }
        }
        // Switches saved before the merge in a mix no pick has read as the row's last (all).
        let g = GROUPS.iter().position(|r| r.key == "proofs").unwrap();
        assert_eq!(group_pick(g, 1 << idx("bulletproof") | 1 << idx("fireproof")), 4);
        assert_eq!(group_pick(g, 1 << idx("fireproof")), 2);
    }

    #[test]
    fn only_a_new_waypoint_is_gone_to() {
        assert!(!waypoint_is_new(None, None));
        assert!(waypoint_is_new(None, Some([10.0, 10.0])));
        assert!(!waypoint_is_new(Some([10.0, 10.0]), Some([12.0, 11.0])), "a few metres off is the same waypoint");
        assert!(waypoint_is_new(Some([10.0, 10.0]), Some([200.0, 10.0])));
        assert!(!waypoint_is_new(Some([10.0, 10.0]), None));
    }
    use super::*;

    /// Only the short forward teleport is offered: the 50 m one is gone.
    #[test]
    fn the_forward_teleport_is_5_metres_and_the_50_metre_one_is_gone() {
        assert_eq!(FORWARD_SHORT_METRES, 5.0);
        assert!(ACTIONS.iter().any(|a| a.key == "forward_5"));
        assert!(!ACTIONS.iter().any(|a| a.key == "forward"));
    }

    #[test]
    fn held_controls_drop_once_the_poll_stops() {
        let now = Instant::now();
        let held = (vec![0x63a0_d258], Some(now));
        assert_eq!(controls_to_hold(&held, now + Duration::from_millis(20)), &[0x63a0_d258]);
        assert!(controls_to_hold(&held, now + HELD_CONTROLS_STALE).is_empty());
        assert!(controls_to_hold(&(vec![1], None), now).is_empty());
    }

    /// After a weather pick, the note says which weather it is now, the game's own included;
    /// other results keep their text.
    #[test]
    fn a_weather_step_names_the_weather() {
        assert!(last_text("trainer.done.weather", 0).contains("the game's own"));
        assert!(last_text("trainer.done.weather", 8).contains("Rain"));
        assert!(last_text("trainer.done.weather", 11).contains("Hurricane"));
        assert!(last_text("trainer.done.weather", WEATHER_STEPS - 1).contains("Sandstorm"));
        assert_eq!(last_text("trainer.done.healed", 10), larp_core::i18n::text("trainer.done.healed"));
    }

    /// The rain rows are the title's types that made rain in game (a scan of all 168 types,
    /// 1.0.2.1), not "rain" and the like, which its aliases turn into dry backgrounds.
    #[test]
    fn the_rain_rows_are_types_that_rain() {
        const RAINED: [u32; 4] = [0x1a53_7e25, 0x4827_7893, 0x2392_c7ac, 0x0365_3f47];
        for ((name, hash), rain) in WEATHER_NAMES.iter().zip(WEATHERS).zip(WEATHER_RAIN) {
            let rainy = ["Rain", "Heavy rain", "Thunderstorm", "Hurricane"].contains(name);
            assert_eq!(rain > 0.0, rainy, "{name}: rain {rain}");
            if rainy {
                assert!(RAINED.contains(&hash), "{name} is {hash:#010x}, which did not rain");
            }
        }
        for dry in ["rain", "drizzle", "thunder", "thunderstorm"] {
            assert!(!WEATHERS.contains(&joaat(dry)), "{dry} is turned into a dry background");
        }
    }

    /// The Weather row lists every weather once, the title's own first, fair before wet.
    #[test]
    fn the_weather_row_lists_every_weather() {
        let mut seen: Vec<usize> = WEATHER_GROUPS[0].to_vec();
        assert_eq!(seen[0], 0);
        seen.sort_unstable();
        assert_eq!(seen, (0..WEATHER_STEPS).collect::<Vec<_>>());
        assert_eq!(weather_group(idx("weather")), Some(0));
        assert_eq!(weather_group(idx("weather_rain")), None);
        let (names, _) = list_names(idx("weather"));
        assert_eq!(names[..3], ["the game's own", "Sunny", "Clouds"]);
        assert_eq!(names[names.len() - 1], "Sandstorm");
        for gone in ["weather_fair", "weather_wet"] {
            assert!(!ACTIONS.iter().any(|d| d.key == gone), "{gone}");
        }
    }

    /// A step walks the list from the weather given, wrapping both ways, and two steps
    /// before the script thread sets the first go two places on.
    #[test]
    fn a_weather_row_steps_through_its_list() {
        let sunny = WEATHER_NAMES.iter().position(|&n| n == "Sunny").unwrap();
        let clouds = WEATHER_NAMES.iter().position(|&n| n == "Clouds").unwrap();
        let sandstorm = WEATHER_NAMES.iter().position(|&n| n == "Sandstorm").unwrap();
        assert_eq!(step_group(0, 0, false), sunny);
        assert_eq!(step_group(0, sunny, false), clouds);
        assert_eq!(step_group(0, 0, true), sandstorm);
        assert_eq!(step_group(0, sandstorm, false), 0);
        let before = WEATHER.load(Ordering::Relaxed);
        WEATHER_PICK.store(usize::MAX, Ordering::Relaxed);
        WEATHER.store(0, Ordering::Relaxed);
        step_list(idx("weather"), false);
        step_list(idx("weather"), false);
        assert_eq!(WEATHER_PICK.swap(usize::MAX, Ordering::Relaxed), clouds);
        WEATHER.store(before, Ordering::Relaxed);
    }

    /// Wind and Weather change are left-and-right rows whose first pick leaves the
    /// title its own; Weather change steps round its list both ways, the Wind slider stops at
    /// its ends.
    #[test]
    fn wind_steps_hold_gusts_up_to_a_hurricanes() {
        assert_eq!(wind_vector_for(0), [0.0, 0.0, 0.0]);
        assert_eq!(wind_vector_for(WINDS.len() - 1), [WINDS[WINDS.len() - 1], GUST_TOP.0, GUST_TOP.1]);
        for w in 1..WINDS.len() {
            let (a, b) = (wind_vector_for(w - 1), wind_vector_for(w));
            assert!(a.iter().zip(b).all(|(x, y)| *x < y), "step {w} must blow harder than step {}", w - 1);
        }
    }

    #[test]
    fn the_wind_and_change_rows_step_both_ways() {
        for key in ["wind", "weather_cycle"] {
            let i = idx(key);
            assert!(is_list(i), "{key}");
            let row = row_of(i).unwrap();
            let (names, at) = list_names(i);
            assert_eq!((names.len(), at), (row.steps, row.pick.load(Ordering::Relaxed) % row.steps), "{key}");
            assert!(names[0] == slider(WINDS.len(), 0) || names[0] == "off", "{key}");
            step_list(i, true);
            let back_from_first = if key == "wind" { 0 } else { row.steps - 1 };
            assert_eq!(list_names(i).1, back_from_first, "{key} back from the first");
            step_list(i, false);
            assert_eq!(list_names(i).1, if key == "wind" { 1 } else { 0 }, "{key}");
            if key == "wind" {
                step_list(i, true);
            }
        }
        assert_eq!(wind_name(0), format!("[O{}]", "-".repeat(10)));
        assert_eq!(wind_name(10), format!("[{}O]", "-".repeat(10)));
        assert!(WINDS.windows(2).all(|w| w[0] < w[1]) && WINDS[0] == 0.0);
        for gone in ["wind_from", "weather_random", "no_trains", "no_boats", "slow_motion"] {
            assert!(!ACTIONS.iter().any(|d| d.key == gone), "{gone}");
        }
        assert_eq!(cycle_name(1), "every minute");
        assert_eq!(cycle_name(3), "every 5 minutes");
    }

    /// A random weather is never the title's own nor the weather it is now.
    #[test]
    fn a_random_weather_is_a_new_one() {
        for now in 0..WEATHER_STEPS {
            for _ in 0..50 {
                let w = random_weather(now);
                assert!(w != 0 && w != now && w < WEATHER_STEPS);
            }
        }
    }

    /// The trainer's rain sets both halves of the title's rain pair (the rain each frame is
    /// their mean) and the wetness, and nothing else.
    #[test]
    fn rain_sets_both_halves_of_the_rain_pair() {
        assert_eq!(RAIN_AT[..2], [RAIN_SET, RAIN_SET + 4]);
        assert!(RAIN_AT.contains(&WET_SET) && RAIN_AT.contains(&PUDDLES_SET));
        assert_eq!(RAIN_AT.len(), 4);
    }

    /// Rain strength: the weather's own first (only rain rows rain then), then tenths of full
    /// rain whatever the weather, the game's own included.
    #[test]
    fn rain_strength_is_the_weathers_own_or_tenths() {
        let (names, _) = list_names(idx("weather_rain"));
        assert_eq!(names.len(), RAIN_STEPS);
        assert_eq!((names[0].as_str(), names[1].as_str(), names[10].as_str()), ("the weather's own", "10%", "100%"));
        assert!(is_list(idx("weather_rain")));
        let rain = WEATHER_NAMES.iter().position(|&n| n == "Rain").unwrap();
        let sunny = WEATHER_NAMES.iter().position(|&n| n == "Sunny").unwrap();
        assert_eq!(rain_amount(0, 0), None);
        assert_eq!(rain_amount(0, sunny), None);
        assert_eq!(rain_amount(0, rain), Some(0.5));
        assert_eq!(rain_amount(3, 0), Some(0.3));
        assert_eq!(rain_amount(10, sunny), Some(1.0));
        assert_eq!(rain_amount(2, rain), Some(0.2));
    }

    /// The weather rows (Weather, Rain strength, Wind, Weather change) step through their
    /// lists; others do not.
    #[test]
    fn the_weather_rows_list_the_weathers() {
        assert!(["weather", "weather_rain", "wind", "weather_cycle"].iter().all(|k| is_list(idx(k))));
        assert!(!is_list(idx("forward_5")));
        assert!(!ACTIONS.iter().any(|d| d.key == "weather_next" || d.key == "weather_prev"));
        let (fair, at) = list_names(idx("weather"));
        assert_eq!(fair[..2], ["the game's own", "Sunny"]);
        assert!(at < fair.len());
    }

    #[test]
    fn dont_tempt_me_is_read_from_its_section_only() {
        assert!(parse_locked("[trainer]\ndont_tempt_me = on\n[switches]\n"));
        assert!(!parse_locked("[trainer]\ndont_tempt_me = off\n"));
        assert!(!parse_locked("[switches]\ndont_tempt_me = on\n"), "only under [trainer]");
        assert!(!parse_locked(""));
        // The written file reads back the same, and its [trainer] lines are no switch.
        let text = config_text(0, &[], |_| String::new());
        assert!(text.contains("[trainer]") && text.contains("dont_tempt_me = off"));
        assert_eq!(parse_config(&text, |_| None).0, 0);
    }

    #[test]
    fn every_vehicle_class_has_vehicles_with_their_keys() {
        assert!(VEHICLE_CLASSES.len() <= 32, "the menu keeps a pick per class, 32 at most");
        let all: Vec<_> = VEHICLE_CLASSES.iter().flat_map(|c| c.vehicles.iter()).collect();
        assert!(all.len() > 300);
        assert!(all.iter().all(|v| v.2 != 0 && !v.0.is_empty() && !v.1.is_empty()));
        // A key the title's own cheat table has (its motorbike cheat).
        assert!(all.iter().any(|v| v.1 == "sanchez" && v.2 == 0x10d3_23d5_55ac_74db));
    }

    #[test]
    fn options_have_unique_keys_and_sections_in_order() {
        for (i, d) in ACTIONS.iter().enumerate() {
            assert_eq!(action_index(d.key), Some(i), "{}", d.key);
            assert!(d.key.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'), "{}", d.key);
        }
        assert_eq!(action_index(" HEAL "), Some(idx("heal")));
        assert_eq!(action_index("nope"), None);
        // Each section's rows are together, in Section::ALL's order.
        let order: Vec<usize> = ACTIONS.iter().map(|d| Section::ALL.iter().position(|&s| s == d.section).unwrap()).collect();
        assert!(order.windows(2).all(|w| w[0] <= w[1]));
    }

    #[test]
    fn script_functions_are_distinct_and_match_the_impulse_ones() {
        assert_eq!(TABLE.len(), COUNT);
        assert_eq!(N::ShootSingleBulletBetweenCoords as usize, COUNT - 1);
        for (i, a) in TABLE.iter().enumerate() {
            for b in &TABLE[i + 1..] {
                assert_ne!(a.rva, b.rva);
                assert_ne!(a.hash, b.hash);
            }
        }
        assert_eq!(TABLE[N::PlayerPedId as usize], Native { rva: 0x450_4480, hash: 0x6471_f11f_f69d_8a77 });
        assert_eq!(TABLE[N::GetVehiclePedIsUsing as usize], Native { rva: 0x4bf_5050, hash: 0xe5d1_5782_9f6b_52fe });
    }

    /// The first bytes of `CUTSCENE_STATES` in build 1.0.2.1.
    #[test]
    fn a_cutscene_is_only_asked_about_where_its_states_are_known() {
        let code = [
            0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x68, 0x48, 0x83, 0x3d, 0x4c, 0x17, 0xc7, 0x08, 0x00, 0xb0, 0x01, 0x0f, 0x85,
        ];
        assert_eq!(cutscene_states_at(&code, CUTSCENE_STATES), Some(0xa9e_cae0));
        for changed in [0, 11, 14, 19, 21] {
            let mut other = code;
            other[changed] ^= 0x10;
            assert_eq!(cutscene_states_at(&other, CUTSCENE_STATES), None, "byte {changed}");
        }
        assert_eq!(cutscene_states_at(&code[..18], CUTSCENE_STATES), None);
    }

    #[test]
    fn config_round_trips() {
        let name = |vk: u8| format!("K{vk}");
        let parse = |s: &str| s.strip_prefix('K').and_then(|n| n.parse().ok());
        let on = 1 << idx("invincible") | 1 << idx("sync_clock");
        let mut keys = vec![0u16; ACTIONS.len()];
        keys[idx("heal")] = 0x61;
        keys[idx("waypoint")] = 0x62 | CTRL | SHIFT;
        let text = config_text(on, &keys, name);
        assert_eq!(parse_config(&text, parse), (on, keys));
    }

    #[test]
    fn config_reading_passes_over_what_it_does_not_know() {
        let parse = |s: &str| tequila_input::mnk::key_of(s);
        let text = "\u{FEFF}[switches]\ninvincible = on ; comment\nheal = on\nbogus = on\nno_rain = maybe\n\
                    [keys]\nheal = NUM1\nwaypoint = NUM1\nflip = none\nforward_5 = ???\n";
        let (on, keys) = parse_config(text, parse);
        // `heal` is an action, not a switch.
        assert_eq!(on, 1 << idx("invincible"));
        // A key given twice stays on the last.
        assert_eq!(keys[idx("heal")], 0);
        assert_eq!(keys[idx("waypoint")], 0x61);
        assert_eq!(keys[idx("flip")], 0);
        assert_eq!(keys[idx("forward_5")], 0);
    }

    #[test]
    fn a_key_runs_on_its_press_and_is_kept_from_the_title_while_held() {
        let bound = [(3, 0x61u16), (7, 0x62)];
        assert_eq!(key_edges(&bound, &[], &[0x61, 0x41]), (vec![3], vec![0x61]));
        // Held: no second run, still taken.
        assert_eq!(key_edges(&bound, &[0x61], &[0x61, 0x62]), (vec![7], vec![0x61, 0x62]));
        assert_eq!(key_edges(&bound, &[0x61, 0x62], &[]), (vec![], vec![]));
    }

    #[test]
    fn a_key_combination_runs_only_with_its_modifiers() {
        let h = 0x48u16;
        let bound = [(1, h), (2, h | CTRL), (3, 0x10)];
        // H alone: the plain one.
        assert_eq!(key_edges(&bound, &[], &[0x48]).0, vec![1]);
        // Ctrl (either side) + H: the combination, not the plain H.
        assert_eq!(key_edges(&bound, &[0xA2], &[0xA2, 0x48]), (vec![2], vec![0x48]));
        // Ctrl + Shift + H is neither.
        assert_eq!(key_edges(&bound, &[0xA2, 0xA0], &[0xA2, 0xA0, 0x48]).0, Vec::<usize>::new());
        // Shift bound alone fires on its own press.
        assert_eq!(key_edges(&bound, &[], &[0x10]).0, vec![3]);
    }

    #[test]
    fn key_combinations_print_and_parse() {
        let parse = |s: &str| tequila_input::mnk::key_of(s);
        let name = tequila_input::mnk::vk_name;
        assert_eq!(parse_combo("ctrl+H", parse), Some(0x48 | CTRL));
        assert_eq!(parse_combo("Ctrl+Shift+Alt+1", parse), Some(0x31 | CTRL | SHIFT | ALT));
        assert_eq!(parse_combo("Ctrl", parse), Some(0x11));
        assert_eq!(parse_combo("Hyper+H", parse), None);
        assert_eq!(combo_name(0x48 | CTRL | ALT, name), "Ctrl+Alt+H");
        assert_eq!(parse_combo(&combo_name(0x48 | SHIFT, name), parse), Some(0x48 | SHIFT));
    }

    #[test]
    fn steps_wrap() {
        assert_eq!((time_name(0).as_str(), time_name(1).as_str(), time_name(5).as_str(), time_name(8).as_str()), ("the game's own", "00:00 Midnight", "12:00 Noon", "21:00 Late evening"));
        assert_eq!(TIME_PICK.load(Ordering::Relaxed), 0, "the game's own clock first, by default");
        step_list(idx("time_of_day"), true);
        assert_eq!(TIME_PICK.load(Ordering::Relaxed), 8, "back from the game's own is 21:00");
        assert!(TIME_PICKED.swap(false, Ordering::Relaxed), "a step is set on the next update");
        TIME_PICK.store(0, Ordering::Relaxed);
        assert!(!ACTIONS.iter().any(|d| ["time_forward", "time_back", "waves_next"].contains(&d.key)));
        let (h, m, s) = pc_clock();
        assert!(h < 24 && m < 60 && s < 61);
        assert!(ACTIONS[idx("sync_clock")].toggle);
        // Sea level: a slider that stops at its ends, `|` at the title's own level.
        let sea = idx("sea_level");
        assert_eq!(list_names(sea).0[SEA_NORMAL], format!("[{}O{}]", "-".repeat(20), "-".repeat(4)));
        assert_eq!((SEA_LEVELS[0], SEA_LEVELS[SEA_NORMAL - 1], SEA_LEVELS[SEA_NORMAL], SEA_LEVELS[SEA_NORMAL + 1], SEA_LEVELS[24]), (-100.0, -5.0, 0.0, 0.5, 2.0));
        let before = SEA_PICK.load(Ordering::Relaxed);
        SEA_PICK.store(0, Ordering::Relaxed);
        step_list(sea, true);
        assert_eq!(SEA_PICK.load(Ordering::Relaxed), 0);
        SEA_PICK.store(SEA_LEVELS.len() - 1, Ordering::Relaxed);
        step_list(sea, false);
        assert_eq!(SEA_PICK.load(Ordering::Relaxed), SEA_LEVELS.len() - 1);
        SEA_PICK.store(before, Ordering::Relaxed);
        for gone in ["freeze_time", "no_rain", "lightning", "flood_next", "blackout"] {
            assert!(!ACTIONS.iter().any(|d| d.key == gone), "{gone}");
        }
        assert_eq!((waves_name(0).as_str(), waves_name(1).as_str(), waves_name(13).as_str()), ("the weather's own", "0 calm", "12 hurricane"));
        assert_eq!(list_names(idx("waves")).0.len(), 14);
        assert_eq!(WEATHERS[0], 0);
    }

    #[test]
    fn every_result_has_a_text() {
        let src = include_str!("mod.rs");
        let mut n = 0;
        for part in src.split("\"trainer.done.").skip(1) {
            let name = part.split('"').next().unwrap();
            if name.is_empty() || !name.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
                continue;
            }
            let key = format!("trainer.done.{name}");
            assert!(larp_core::i18n::lookup(&key).is_some(), "{key} has no text");
            n += 1;
        }
        assert!(n > 10);
    }

    #[test]
    fn name_hash() {
        assert_eq!(joaat("law"), 0x11ca_4541);
        assert_eq!(joaat("LAW"), joaat("law"));
    }

    #[test]
    fn fire_flips_switches_and_asks_actions() {
        let inv = idx("invincible");
        let was = is_on(inv);
        fire(inv);
        assert_eq!(is_on(inv), !was);
        fire(inv);
        assert_eq!(is_on(inv), was);
        let heal = idx("heal");
        fire(heal);
        assert!(ASKED.load() >> heal & 1 == 1);
        assert!(!is_on(heal));
        fire(usize::MAX);
    }
}
