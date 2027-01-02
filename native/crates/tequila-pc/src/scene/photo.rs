//! Photo Mode: one key (End) stops the world and frees the camera; the same key, or Esc, puts everything back as it was.
//!
//! `LARP_PC_PHOTO_MODE=1` (F10: Display, "Free-camera photo mode"; the setting `photo_mode`), off by itself: without it nothing is placed in
//! the title and nothing of this runs. With it the title's script natives are found and its script tick is taken as for a scene
//! (`natives.rs`, `camera.rs`: every byte compared first, build 1.0.2.1 only); on another build, or where a mod has changed those
//! places, the key says that Photo Mode is not there, and the log says why. A tick in which nobody has asked for anything costs three
//! looks at a number.
//!
//! Ported from Xiaohu 4.3.0 (`larpxiaohu/xiaohu-launcher`, GPL-3.0-or-later), `native/crates/xiaohu-native-pc/src/scene/photo.rs`.
//!
//! It is not the game's own Photo Mode, whose shadows and still frames `engine/photo_mode.rs` looks after: that one goes by a flag of the
//! title's which nothing here sets, and this one does not open over it.
//!
//! What it changes, and how each goes back:
//! - the camera is one of the title's script cameras, ours (`camera.rs`); it is handed back to the title's cameras;
//! - the world stands still by the time scale at 0, asked every tick, and the wind at 0 (`hold.rs` says why not the title's pause);
//!   afterwards the scale is 1 and the wind is the title's;
//! - the hour: the title's calendar is kept whole when it opens and written back whole when it closes, changed or not (the clock
//!   creeps on at a time scale of 0, seen in the game: about a second of the game's for each of ours);
//! - the weather: everything the title's weather natives write is kept whole before the first change and written back whole, so that
//!   whoever ruled it (a script, the title's cycle) rules it again (`world.rs`, as Xiaohu Classic's Replay Editor does it);
//! - the character: hidden only if it was seen, and asked to show until it is seen again.
//! Nothing else is touched: no place, no health, no wanted level, no mission state. While it is open no key, mouse or pad reaches the
//! game ([`active`] is part of what `tequila_input` asks before it hands anything on).
//!
//! It does not open while the world loads, in a cutscene, while the character is dead, while the game saves, in first-person view
//! (the character is not drawn whole there), behind another window, or while somebody else's script camera has the picture (a script
//! of the title's, a mod such as the Replay Editor): it says which. It leaves by itself when one of these comes, when a mission begins
//! or ends, and when the title keeps stopping our camera.
//!
//! Where the title's script tick stops under it (the title goes to its pause menu by itself when its window is left, and no script
//! runs there) nothing could close it: after [`STALLS_MS`] without a tick the keys and pads are the game's again, so that its menu
//! can be left, and the hour and the weather are written back at once, so that a save made there has nothing of Photo Mode's. The
//! first tick afterwards closes it, or goes on if the window was never left.
//!
//! The camera stays within [`MOST_AWAY`] of the character: the world is streamed around them.
//!
//! After a change of the hour or the weather the world runs for [`SETTLES`] seconds and stands again: the title fits its exposure to
//! the light by the game's time, and with time standing a night came out black and a noon white (seen in the game).
//!
//! The logic ([`Photo`]) knows the world only through [`World`], so the tests run it against a world of their own.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use larp_core::i18n::text;
use larp_game::settings::{Ours, Target};

use super::camera::Pose;
use super::world::{Calendar, Ped, Weather, World};
use crate::settings;

/// `0`: it opens whatever the title's script cameras show. For a title whose cameras are misread; not in the menu.
const CAMERA_CHECK: &str = "LARP_PC_PHOTO_CAMERA_CHECK";
/// End opens and closes it, and is VIPT's no more while this is on (Shift+End still is). F10 and F9, or what the player made them, stay the
/// panels' whatever this says.
pub(crate) const KEY: u8 = 0x23;
/// Its key beside OptiScaler, which turns its frame generation on and off with End (and has Insert, Page Up and Page Down).
const KEY_BESIDE_OPTISCALER: u8 = 0x24;
/// Another key for it, by name: one of [`KEYS`]. Not in the menu.
const KEY_SAID: &str = "LARP_PC_PHOTO_KEY";
const KEYS: [(&str, u8); 9] = [("end", 0x23), ("home", 0x24), ("insert", 0x2D), ("pause", 0x13), ("f5", 0x74), ("f6", 0x75), ("f8", 0x77), ("f11", 0x7A), ("scrolllock", 0x91)];

/// The key a word of [`KEY_SAID`] names; for none, or one that is not a key's name, [`KEY`], or [`KEY_BESIDE_OPTISCALER`].
fn key_of(said: Option<&str>, optiscaler: bool) -> u8 {
    let said = said.map(|said| said.trim().to_ascii_lowercase()).unwrap_or_default();
    KEYS.iter().find(|(name, _)| *name == said).map_or(if optiscaler { KEY_BESIDE_OPTISCALER } else { KEY }, |&(_, key)| key)
}

/// The key that opens and closes it in this run.
fn key() -> u8 {
    static IS: OnceLock<u8> = OnceLock::new();
    *IS.get_or_init(|| key_of(std::env::var(KEY_SAID).ok().as_deref(), crate::render::unlock::optiscaler_xefg_active()))
}

/// How far from the character the camera goes, in metres.
pub(super) const MOST_AWAY: f32 = 60.0;
/// Metres a second; with Shift so many times faster, with Ctrl so much slower.
const SPEED: f32 = 4.0;
const FAST: f32 = 6.0;
const SLOW: f32 = 0.2;
/// Degrees a second: leaning, and the angle of view.
const ROLLS: f32 = 45.0;
const ZOOMS: f32 = 25.0;
const FOV: f32 = 50.0;
const FOVS: std::ops::RangeInclusive<f32> = 10.0..=110.0;
/// The steepest look up or down.
const STEEPEST: f32 = 89.0;
/// A hidden character is looked at this often, and hidden again if the title showed it; so long it is asked to show afterwards
/// (`hold.rs` says why once is not enough).
const HIDE_TICKS: u32 = 60;
/// So many seconds the world runs after a change of the hour or the weather, for the title's exposure to follow the light.
const SETTLES: f32 = 3.0;
/// So often the title may stop showing our camera before it is taken for somebody who wants the picture.
const STOPS: u32 = 3;
const SHOW_TICKS: u32 = 600;
/// The weathers the keys go through, those of them the title has.
const WEATHERS: [&str; 12] = ["sunny", "clear", "cloudy", "overcast", "overcastdark", "drizzle", "shower", "rain", "heavyrain", "thunderstorm", "fog", "foggy"];

/// Why it does not open, or why it closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Why {
    /// The player asked.
    Asked,
    Loading,
    Cutscene,
    Dead,
    Saving,
    /// Somebody else has the camera, or the title took ours.
    Camera,
    FirstPerson,
    /// Another window is in front.
    Away,
    /// A mission began or ended.
    Mission,
    /// One of the title's own menus is up: its scripts are paused.
    Menu,
}

impl Why {
    /// The words for it, by their key.
    fn key(self) -> &'static str {
        match self {
            Why::Asked => "photo.closed",
            Why::Loading => "photo.refused.loading",
            Why::Cutscene => "photo.refused.cutscene",
            Why::Dead => "photo.refused.dead",
            Why::Saving => "photo.refused.saving",
            Why::Camera => "photo.refused.camera",
            Why::FirstPerson => "photo.refused.first_person",
            Why::Away => "photo.refused.away",
            Why::Mission => "photo.refused.mission",
            Why::Menu => "photo.refused.menu",
        }
    }
}

/// What is known of the game from outside its script natives.
#[derive(Debug, Clone, Copy)]
pub(super) struct Facts {
    /// The world is drawn and the character is there.
    pub(super) world: bool,
    pub(super) cutscene: bool,
    pub(super) in_front: bool,
    pub(super) first_person: bool,
    /// Whether script cameras of others are looked for.
    pub(super) camera_check: bool,
    /// The game's own Photo Mode is open.
    pub(super) games_own: bool,
}

/// What the keys, the mouse and the pads ask in one tick.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Input {
    /// From -1 to 1: to the right, forward, up.
    pub(super) right: f32,
    pub(super) forward: f32,
    pub(super) up: f32,
    /// Degrees in this tick: to the right, upwards.
    pub(super) yaw: f32,
    pub(super) pitch: f32,
    /// From -1 to 1: leaning to the right, a wider view.
    pub(super) roll: f32,
    pub(super) zoom: f32,
    pub(super) fast: bool,
    pub(super) slow: bool,
}

/// A key or button that went down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Press {
    Leave,
    Shot,
    Player,
    HourUp,
    HourDown,
    WeatherNext,
    WeatherBefore,
    Strip,
    Reset,
    /// The game's own interface in the picture, or out of it.
    Hud,
}

/// What a tick did that the player is told of.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Said {
    Hour(u32, u32),
    Weather(&'static str),
    /// The title's weather cannot be read, so it is left alone.
    NoWeather,
    /// The character is seen, or not.
    Player(bool),
    /// A script of the title's hides the character: it stays hidden.
    PlayerIsHidden,
    /// The game's interface is out of the picture, or in it.
    Hud(bool),
}

/// What came of a tick.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Came {
    pub(super) left: Option<Why>,
    /// A picture is to be taken of this frame.
    pub(super) shot: bool,
    pub(super) said: Vec<Said>,
}

#[derive(Debug)]
struct Open {
    pose: Pose,
    roll: f32,
    player: Ped,
    /// The calendar as it was, and the hour and minute shown now; whether they were changed.
    calendar: Option<Calendar>,
    clock: (u32, u32),
    began: (u32, u32),
    clock_changed: bool,
    /// The weather as it was before the first change, which of [`WEATHERS`] is on, and the kind the title took it for.
    weather: Option<Weather>,
    weather_at: Option<usize>,
    weather_kind: Option<u32>,
    /// The character was seen when it opened; we hid it.
    was_shown: bool,
    hidden: bool,
    mission: bool,
    strip: bool,
    /// The game's own interface is out of the picture.
    no_hud: bool,
    /// Seconds the world still runs for the light to settle.
    settle: f32,
    /// The angle of view it opened with: X goes back to it.
    angle: f32,
    ticks: u32,
}

/// Photo Mode as it stands: open or not, and how long the character is still asked to show.
#[derive(Debug, Default)]
pub(super) struct Photo {
    open: Option<Open>,
    showing: u32,
    shown_player: Ped,
}

fn length(v: [f32; 3]) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}

/// Where it begins: where the title's camera is, looking at the character; behind the character where the title does not say, or
/// says something far away or inside them.
fn start(camera: Option<[f32; 3]>, player: [f32; 3]) -> Pose {
    let to = [player[0], player[1], player[2] + 0.3];
    let away = |c: &[f32; 3]| length([c[0] - to[0], c[1] - to[1], c[2] - to[2]]);
    let at = camera.filter(|c| c.iter().all(|x| x.is_finite()) && (1.0..=30.0).contains(&away(c))).unwrap_or([player[0], player[1] - 4.0, player[2] + 1.5]);
    let d = [to[0] - at[0], to[1] - at[1], to[2] - at[2]];
    Pose { at, pitch: d[2].atan2(d[0].hypot(d[1])).to_degrees(), heading: (-d[0]).atan2(d[1]).to_degrees(), fov: FOV }
}

/// One tick of flying: the pose and the lean after `input`, `dt` seconds on, never further than [`MOST_AWAY`] from `player`.
fn fly(pose: &mut Pose, roll: &mut f32, input: &Input, dt: f32, player: [f32; 3]) {
    let all = |v: f32| if v.is_finite() { v } else { 0.0 };
    pose.heading = (pose.heading - all(input.yaw)).rem_euclid(360.0);
    pose.pitch = (pose.pitch + all(input.pitch)).clamp(-STEEPEST, STEEPEST);
    *roll = (*roll + all(input.roll).clamp(-1.0, 1.0) * ROLLS * dt).clamp(-180.0, 180.0);
    pose.fov = (pose.fov + all(input.zoom).clamp(-1.0, 1.0) * ZOOMS * dt).clamp(*FOVS.start(), *FOVS.end());
    // (0 is north, 90 west: forward is -sin, cos; to the right cos, sin.)
    let (h, p) = (pose.heading.to_radians(), pose.pitch.to_radians());
    let forward = [-h.sin() * p.cos(), h.cos() * p.cos(), p.sin()];
    let right = [h.cos(), h.sin(), 0.0];
    let speed = SPEED * if input.fast { FAST } else { 1.0 } * if input.slow { SLOW } else { 1.0 } * dt;
    let (f, r, u) = (all(input.forward).clamp(-1.0, 1.0), all(input.right).clamp(-1.0, 1.0), all(input.up).clamp(-1.0, 1.0));
    for i in 0..3 {
        pose.at[i] += (forward[i] * f + right[i] * r) * speed;
    }
    pose.at[2] += u * speed;
    let d = [pose.at[0] - player[0], pose.at[1] - player[1], pose.at[2] - player[2]];
    let far = length(d);
    if far > MOST_AWAY {
        for i in 0..3 {
            pose.at[i] = player[i] + d[i] * MOST_AWAY / far;
        }
    }
}

impl Photo {
    pub(super) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Whether a tick has anything to do without being asked.
    pub(super) fn busy(&self) -> bool {
        self.open.is_some() || self.showing > 0
    }

    /// Whether the strip with the keys is to be seen.
    pub(super) fn strip(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.strip)
    }

    /// Whether the game's own interface is out of the picture: while it is open, unless the player wants it in.
    pub(super) fn no_hud(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.no_hud)
    }

    /// What keeps it from opening, or from staying open, in the order it is said.
    fn in_the_way(world: &dyn World, facts: &Facts, player: Ped) -> Option<Why> {
        if !facts.world || player == [0, 0] || world.loading() {
            return Some(Why::Loading);
        }
        if facts.cutscene {
            return Some(Why::Cutscene);
        }
        if facts.games_own {
            return Some(Why::Camera);
        }
        if world.paused() {
            return Some(Why::Menu);
        }
        if !facts.in_front {
            return Some(Why::Away);
        }
        if world.dead(player) == Some(true) {
            return Some(Why::Dead);
        }
        if world.saving() {
            return Some(Why::Saving);
        }
        None
    }

    /// Opens it, or says why not; then nothing was changed.
    pub(super) fn enter(&mut self, world: &dyn World, facts: &Facts) -> Result<(), Why> {
        if self.open.is_some() {
            return Ok(());
        }
        let player = if facts.world { world.player() } else { [0, 0] };
        if let Some(why) = Self::in_the_way(world, facts, player) {
            return Err(why);
        }
        if facts.first_person {
            return Err(Why::FirstPerson);
        }
        if facts.camera_check && world.others_camera() {
            return Err(Why::Camera);
        }
        let mut pose = start(world.camera(), world.coords(player));
        // (With the angle the game's own camera had, so that the picture does not jump as it opens.)
        pose.fov = world.view_angle().filter(|angle| angle.is_finite()).map_or(FOV, |angle| angle.clamp(*FOVS.start(), *FOVS.end()));
        world.camera_roll(0.0);
        if let Err(why) = world.show_from(&pose) {
            tracing::warn!("photo mode: no camera: {why}");
            return Err(Why::Camera);
        }
        world.wind_speed(0.0);
        world.time_scale(0.0);
        let (h, m) = world.clock();
        let clock = (h.clamp(0, 23) as u32, m.clamp(0, 59) as u32);
        // (Still hidden from the last time and asked to show: that hiding was ours.)
        let was_shown = self.showing > 0 || world.player_shown(player);
        self.open = Some(Open {
            pose,
            roll: 0.0,
            player,
            calendar: world.calendar(),
            clock,
            began: clock,
            clock_changed: false,
            weather: None,
            weather_at: None,
            weather_kind: None,
            was_shown,
            hidden: false,
            mission: world.mission(),
            strip: true,
            no_hud: true,
            settle: 0.0,
            angle: pose.fov,
            ticks: 0,
        });
        Ok(())
    }

    /// What of the title's numbers is to be written back: the calendar as it was, and the weather if it was changed.
    fn changed(&self) -> (Option<Calendar>, Option<Weather>) {
        let Some(open) = &self.open else { return (None, None) };
        (open.calendar, open.weather.clone())
    }

    /// Puts everything back as it was.
    pub(super) fn leave(&mut self, world: &dyn World) {
        let Some(open) = self.open.take() else { return };
        world.camera_roll(0.0);
        world.title_cameras();
        // (The calendar whole, changed or not: the clock creeps on while time stands, and runs while the light settles.)
        match &open.calendar {
            Some(calendar) => world.set_calendar(calendar),
            None if open.clock_changed => world.set_clock(open.began.0, open.began.1),
            None => {}
        }
        if let Some(weather) = &open.weather {
            world.weather_back(weather);
        }
        world.time_scale(1.0);
        world.wind_speed(-1.0);
        if open.hidden {
            world.player_visible(open.player, true);
            (self.showing, self.shown_player) = (SHOW_TICKS, open.player);
        }
    }

    /// One tick of the title's script thread. `dt`: seconds since the last one.
    pub(super) fn tick(&mut self, world: &dyn World, facts: &Facts, input: &Input, presses: &[Press], dt: f32) -> Came {
        let mut came = Came::default();
        let Some(open) = self.open.as_mut() else {
            self.show_again(world, facts);
            return came;
        };
        open.ticks = open.ticks.wrapping_add(1);
        let player = if facts.world { world.player() } else { [0, 0] };
        // (One stop may be anybody's, and ours is shown again; a script that insists wants the picture.)
        let gone = Self::in_the_way(world, facts, player)
            .or_else(|| (facts.camera_check && world.camera_stopped() >= STOPS).then_some(Why::Camera))
            .or_else(|| (world.mission() != open.mission).then_some(Why::Mission))
            .or_else(|| presses.contains(&Press::Leave).then_some(Why::Asked));
        if let Some(why) = gone {
            self.leave(world);
            came.left = Some(why);
            return came;
        }
        fly(&mut open.pose, &mut open.roll, input, dt.clamp(0.0, 0.1), world.coords(player));
        world.camera_roll(open.roll);
        if let Err(why) = world.show_from(&open.pose) {
            tracing::warn!("photo mode: the camera is gone: {why}");
            self.leave(world);
            came.left = Some(Why::Camera);
            return came;
        }
        if open.settle > 0.0 {
            open.settle -= dt.clamp(0.0, 0.1);
            world.time_scale(1.0);
        } else {
            world.time_scale(0.0);
        }
        if open.hidden && open.ticks.is_multiple_of(HIDE_TICKS) && world.player_shown(player) {
            world.player_visible(player, false);
        }
        for press in presses {
            match press {
                Press::Leave => {}
                Press::Shot => came.shot = true,
                Press::Strip => open.strip = !open.strip,
                Press::Hud => {
                    open.no_hud = !open.no_hud;
                    came.said.push(Said::Hud(open.no_hud));
                }
                Press::Reset => (open.roll, open.pose.fov) = (0.0, open.angle),
                Press::Player if !open.was_shown => came.said.push(Said::PlayerIsHidden),
                Press::Player => {
                    open.hidden = !open.hidden;
                    world.player_visible(player, !open.hidden);
                    came.said.push(Said::Player(!open.hidden));
                }
                Press::HourUp | Press::HourDown => {
                    open.clock.0 = (open.clock.0 + if *press == Press::HourUp { 1 } else { 23 }) % 24;
                    open.clock_changed = true;
                    open.settle = SETTLES;
                    world.set_clock(open.clock.0, open.clock.1);
                    came.said.push(Said::Hour(open.clock.0, open.clock.1));
                }
                Press::WeatherNext | Press::WeatherBefore => {
                    let said = Self::weather(open, world, *press == Press::WeatherNext);
                    if matches!(said, Said::Weather(_)) {
                        open.settle = SETTLES;
                    }
                    came.said.push(said);
                }
            }
        }
        came
    }

    /// The next weather the title has, or the one before. Before the first change the title's is kept; where that cannot be kept,
    /// nothing is changed.
    fn weather(open: &mut Open, world: &dyn World, next: bool) -> Said {
        if open.weather.is_none() {
            let Some(kept) = world.weather() else { return Said::NoWeather };
            open.weather = Some(kept);
        }
        let n = WEATHERS.len();
        // (From the kind of weather that is, where the title says it, to the next name that is another kind: in the game "sunny" was
        // a name for the kind that was, and the first press changed nothing.)
        let now = open.weather_kind.or_else(|| world.weather_now());
        let kind = |i: usize| world.weather_kind(super::joaat(WEATHERS[i]));
        let is = || now.and_then(|now| (0..n).find(|&i| kind(i) == Some(now)));
        let from = open.weather_at.or_else(is).unwrap_or(if next { n - 1 } else { 0 });
        let found = (1..=n)
            .map(|step| if next { (from + step) % n } else { (from + n - step) % n })
            .find_map(|i| kind(i).filter(|&kind| Some(kind) != now).map(|kind| (i, kind)));
        let Some((i, kind)) = found else { return Said::NoWeather };
        (open.weather_at, open.weather_kind) = (Some(i), Some(kind));
        world.set_weather(super::joaat(WEATHERS[i]));
        Said::Weather(WEATHERS[i])
    }

    /// After it closed: the character is asked to show until it is seen.
    fn show_again(&mut self, world: &dyn World, facts: &Facts) {
        if self.showing == 0 {
            return;
        }
        if !facts.world {
            return;
        }
        let player = world.player();
        if player != self.shown_player || world.player_shown(player) {
            self.showing = 0;
            return;
        }
        world.player_visible(player, true);
        self.showing -= 1;
        if self.showing == 0 {
            tracing::warn!("photo mode: the character is still hidden after {SHOW_TICKS} asks to show");
        }
    }
}

// ---- The program around it --------------------------------------------------------------------------------------------------------

const OFF: u8 = 0;
const READY: u8 = 1;
const NOT_THERE: u8 = 2;

/// Off, ready, or asked for and not there.
static STATE: AtomicU8 = AtomicU8::new(OFF);
static WHY_NOT: OnceLock<String> = OnceLock::new();
/// It is open: keys, mouse and pads are its own.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// It is open, or the character is still asked to show.
static BUSY: AtomicBool = AtomicBool::new(false);
/// Somebody asked to open it: until when that counts, in milliseconds of [`now_ms`]; nought: nobody.
static ASKED: AtomicU64 = AtomicU64::new(0);
/// The window lost the keyboard while it was open.
static AWAY: AtomicBool = AtomicBool::new(false);
/// When the script tick last ran with it open, in milliseconds of [`now_ms`]; whether its standing still was answered.
static TICKED: AtomicU64 = AtomicU64::new(0);
static STALLED: AtomicBool = AtomicBool::new(false);
/// Without a tick for so long the title's scripts stand.
const STALLS_MS: u64 = 600;
/// The title's image, once it is ready.
static BASE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// It closed: until when the input is still kept from the game, in milliseconds of [`now_ms`]; nought: not.
static LINGERS: AtomicU64 = AtomicU64::new(0);
const LINGERS_MS: u64 = 300;
const LINGERS_MOST_MS: u64 = 5_000;
static PRESSED: Mutex<Vec<Press>> = Mutex::new(Vec::new());
static RUN: Mutex<Option<Run>> = Mutex::new(None);

/// A press of the key counts this long: in the game's pause menu no script tick runs, and what was asked there must not open it later.
const KEY_COUNTS_MS: u64 = 700;
/// A test's step waits for the world.
const TEST_COUNTS_MS: u64 = 20_000;
/// Degrees for one count of the mouse at [`FOV`], and a second of the arrow keys or of a stick.
const MOUSE: f32 = 0.06;
const TURNS: f32 = 90.0;
/// A stick this little off its middle rests.
const REST: f32 = 0.18;
/// Each line of the strip is seen this long.
const LINE_MS: u64 = 5_000;

struct Run {
    photo: Photo,
    last: Option<Instant>,
    /// The pads' buttons as they were.
    pad: u32,
    opened_ms: u64,
    /// Which line of the strip is seen.
    line: Option<(bool, u64)>,
    /// The steps of a run nobody plays.
    test: Option<Test>,
}

/// `LARP_PC_PHOTO_TEST`: steps for a run nobody plays, as a script of inputs presses a pad: `seconds:step`, parted by
/// commas, the seconds counted from the first script tick with the world there. Steps: `open`, `close`, `shot`, `player`, `hour+`,
/// `hour-`, `weather+`, `weather-`, `strip`, `reset`, `hud` (what the keys do); `fly=forward/right/up` (each -1 to 1, held until the
/// next), `turn=right/up` (degrees a second), `roll=v`, `zoom=v`, `fast`, `slow`, `stop` (all of these at rest); `away` (as if the
/// window had lost the keyboard), `unfocus` (the game's window really gives the keyboard to Windows' desktop, as Alt+Tab does) and
/// `anywhere` (the window need not be in front from here on: a test cannot always have it there) and `strict` (it has to be
/// again: with another window in front, that is what Alt+Tab leaves). Off without it.
const TEST: &str = "LARP_PC_PHOTO_TEST";
static TESTING: AtomicBool = AtomicBool::new(false);
/// A test said that the window need not be in front.
static ANYWHERE: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Does {
    Open,
    Press(Press),
    Fly([f32; 3]),
    Turn([f32; 2]),
    Roll(f32),
    Zoom(f32),
    Fast,
    Slow,
    Stop,
    Away,
    Unfocus,
    Anywhere,
    Strict,
}

struct Test {
    steps: Vec<(f32, Does)>,
    next: usize,
    began: Option<Instant>,
    /// What the steps hold, and how fast they turn.
    held: Input,
    turn: [f32; 2],
    /// How many reports were written.
    said: u32,
}

/// The steps of [`TEST`], in the order of their times.
fn test_steps(text: &str) -> Result<Vec<(f32, Does)>, String> {
    let numbers = |list: &str, n: usize| -> Option<Vec<f32>> {
        let all: Vec<f32> = list.split('/').map(|v| v.trim().parse::<f32>().ok().filter(|v| v.is_finite())).collect::<Option<_>>()?;
        (all.len() == n).then_some(all)
    };
    let mut steps = Vec::new();
    for step in text.split(',').map(str::trim).filter(|step| !step.is_empty()) {
        let bad = || format!("'{step}' is no step");
        let (at, what) = step.split_once(':').ok_or_else(bad)?;
        let at = at.trim().parse::<f32>().ok().filter(|at| at.is_finite() && *at >= 0.0).ok_or_else(bad)?;
        let (word, value) = what.trim().split_once('=').map_or((what.trim(), ""), |(word, value)| (word.trim(), value));
        let does = match word {
            "open" => Does::Open,
            "close" => Does::Press(Press::Leave),
            "shot" => Does::Press(Press::Shot),
            "player" => Does::Press(Press::Player),
            "hour+" => Does::Press(Press::HourUp),
            "hour-" => Does::Press(Press::HourDown),
            "weather+" => Does::Press(Press::WeatherNext),
            "weather-" => Does::Press(Press::WeatherBefore),
            "strip" => Does::Press(Press::Strip),
            "reset" => Does::Press(Press::Reset),
            "hud" => Does::Press(Press::Hud),
            "fly" => numbers(value, 3).map(|v| Does::Fly([v[0], v[1], v[2]])).ok_or_else(bad)?,
            "turn" => numbers(value, 2).map(|v| Does::Turn([v[0], v[1]])).ok_or_else(bad)?,
            "roll" => numbers(value, 1).map(|v| Does::Roll(v[0])).ok_or_else(bad)?,
            "zoom" => numbers(value, 1).map(|v| Does::Zoom(v[0])).ok_or_else(bad)?,
            "fast" => Does::Fast,
            "slow" => Does::Slow,
            "stop" => Does::Stop,
            "away" => Does::Away,
            "unfocus" => Does::Unfocus,
            "anywhere" => Does::Anywhere,
            "strict" => Does::Strict,
            _ => return Err(bad()),
        };
        steps.push((at, does));
    }
    steps.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(steps)
}

impl Test {
    /// The steps that are due: what they press is pressed, what they hold is held. How many there were.
    fn turn(&mut self, world_there: bool) -> usize {
        if !world_there && self.began.is_none() {
            return 0;
        }
        let since = self.began.get_or_insert_with(Instant::now).elapsed().as_secs_f32();
        let mut done = 0;
        while let Some(&(at, does)) = self.steps.get(self.next).filter(|step| step.0 <= since) {
            self.next += 1;
            done += 1;
            tracing::info!("photo mode: test: {at} s: {does:?}");
            match does {
                Does::Open => ASKED.store(now_ms() + TEST_COUNTS_MS, Relaxed),
                Does::Press(what) => press(what),
                Does::Fly([forward, right, up]) => (self.held.forward, self.held.right, self.held.up) = (forward, right, up),
                Does::Turn(turn) => self.turn = turn,
                Does::Roll(v) => self.held.roll = v,
                Does::Zoom(v) => self.held.zoom = v,
                Does::Fast => self.held.fast = true,
                Does::Slow => self.held.slow = true,
                Does::Stop => (self.held, self.turn) = (Input::default(), [0.0; 2]),
                Does::Away => lost_focus(),
                Does::Anywhere => ANYWHERE.store(true, Relaxed),
                Does::Strict => ANYWHERE.store(false, Relaxed),
                Does::Unfocus => {
                    use windows_sys::Win32::UI::WindowsAndMessaging::{GetShellWindow, SetForegroundWindow};
                    // SAFETY: plain asks of Windows; its desktop takes the keyboard, as it does when the player leaves the game.
                    let gave = unsafe { SetForegroundWindow(GetShellWindow()) };
                    tracing::info!("photo mode: test: the keyboard went to the desktop: {}", gave != 0);
                }
            }
        }
        done
    }

    /// What the steps hold, for a tick of `dt` seconds, on top of what the player's hands ask.
    fn over(&self, mut input: Input, dt: f32) -> Input {
        input.forward += self.held.forward;
        input.right += self.held.right;
        input.up += self.held.up;
        input.roll += self.held.roll;
        input.zoom += self.held.zoom;
        input.fast |= self.held.fast;
        input.slow |= self.held.slow;
        input.yaw += self.turn[0] * dt;
        input.pitch += self.turn[1] * dt;
        input
    }

    /// A line of what the game says of itself, after a tick in which steps were done and for a few ticks behind the last one.
    fn report(&mut self, world: &dyn World, photo: &Photo, steps: usize) {
        if steps > 0 {
            self.said = 3;
        }
        if self.said == 0 {
            return;
        }
        self.said -= 1;
        let (h, m) = world.clock();
        let player = world.player();
        let pose = photo.open.as_ref().map(|open| (open.pose, open.roll));
        tracing::info!(
            "photo mode: test: open {}, clock {h:02}:{m:02}, calendar {:?}, character shown {}, camera {:?}, ours {pose:?}, interface hidden {}, in front {}, dead {:?}, saving {}, mission {}, paused {}",
            photo.is_open(),
            world.calendar(),
            player != [0, 0] && world.player_shown(player),
            world.camera(),
            super::hud::hidden(),
            crate::render::frames::in_front(),
            world.dead(player),
            world.saving(),
            world.mission(),
            world.paused()
        );
    }
}

fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    // (Never nought: that is nobody.)
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

fn name() -> &'static str {
    text("photo.name")
}

/// With the switch: finds the title's natives and its script cameras and takes its script tick; says on the log why not, and the key
/// says that it is not there. Without it nothing is done. Call before the title runs, behind the scene of a test.
pub(crate) fn install(base: usize, info: &larp_pe::ImageInfo) {
    if settings::wanted(Target::Ours(Ours::PhotoMode)) != Some(1.0) {
        return;
    }
    let placed = if super::natives::is_hooked() || super::bench::runs() {
        Err("a scene file or the benchmark runs in this start".to_owned())
    } else {
        // (What only reads comes first: where it says no, nothing was changed.)
        let size = info.size_of_image as usize;
        super::world::is_known(base, size)
            .and_then(|()| super::natives::install(crate::title::BUILD, base, info))
            .and_then(|()| super::camera::install(base, size))
    };
    match placed {
        Ok(()) => {
            if let Err(why) = super::hud::install(base, info.size_of_image as usize) {
                tracing::warn!("photo mode: where the game draws its interface into the world's picture it stays there: {why}");
            }
            let test = std::env::var(TEST).ok().filter(|steps| !steps.trim().is_empty()).and_then(|steps| match test_steps(&steps) {
                Ok(steps) => {
                    tracing::info!("photo mode: test: {} steps ({TEST})", steps.len());
                    TESTING.store(true, Relaxed);
                    Some(Test { steps, next: 0, began: None, held: Input::default(), turn: [0.0; 2], said: 0 })
                }
                Err(why) => {
                    tracing::warn!("photo mode: test: not run: {why}");
                    None
                }
            });
            *RUN.lock().unwrap_or_else(PoisonError::into_inner) = Some(Run { photo: Photo::default(), last: None, pad: 0, opened_ms: 0, line: None, test });
            // (From now on the trainer looks four times a second.)
            crate::trainer::cutscene_plays();
            now_ms();
            BASE.store(base, Relaxed);
            STATE.store(READY, Relaxed);
            tracing::info!("photo mode: ready (the key: {:#04x}, End, or Home beside OptiScaler, unless {KEY_SAID} names another)", key());
        }
        Err(why) => {
            tracing::warn!("photo mode: not there: {why}");
            let _ = WHY_NOT.set(why);
            STATE.store(NOT_THERE, Relaxed);
        }
    }
}

/// Whether the switch was on at the start: the key is ours then, to open it or to say why not.
pub(crate) fn enabled() -> bool {
    STATE.load(Relaxed) != OFF
}

/// Whether this key of the window's opens and closes it. `extended`: its message says that it is one of the keys beside the number
/// pad, and not one of the pad's own.
pub(crate) fn is_key(vk: usize, extended: bool) -> bool {
    enabled() && is_it(vk, key(), extended)
}

/// Whether the key `vk` of a message is `key`. Without Num Lock the number pad's 1 is an End too, its 7 a Home and its 0 an Insert:
/// those are the game's, and only the keys beside the pad count.
fn is_it(vk: usize, key: u8, extended: bool) -> bool {
    vk == usize::from(key) && (extended || !(0x21..=0x2E).contains(&key))
}

/// It is open, or was a moment ago and a key that closed it is still down: nothing of the keys, the mouse or the pads is the game's.
/// (The game would take the Esc that closed it for its own, and open its pause menu.) Not while the title's script tick stands:
/// nothing could close it then, and the game's own menu needs its keys.
pub fn active() -> bool {
    if ACTIVE.load(Relaxed) {
        if ticks(now_ms(), TICKED.load(Relaxed)) {
            return true;
        }
        stalled();
    }
    lingers()
}

/// Whether the script tick still runs at `now`, which ran last at `last`.
fn ticks(now: u64, last: u64) -> bool {
    now < last + STALLS_MS
}

/// The script tick stands under an open Photo Mode: once, the mouse is let go, and the hour and the weather are written back as they were. (The title stands
/// too, in its pause menu: nothing of its own writes them now. Whoever saves there saves the game's hour and weather.)
fn stalled() {
    if STALLED.load(Relaxed) {
        return;
    }
    // (Whoever holds it is the tick itself, which runs then after all, or another thread that does this.)
    let Ok(run) = RUN.try_lock() else { return };
    let Some(run) = run.as_ref() else { return };
    if STALLED.swap(true, Relaxed) {
        return;
    }
    // (The game's own menu is to be seen, and its pointer.)
    super::hud::hide(false);
    tequila_input::panel_mouse(false);
    let base = BASE.load(Relaxed);
    let (calendar, weather) = run.photo.changed();
    tracing::info!("photo mode: the game's scripts stand (its pause menu?): keys and pads are the game's, the hour and the weather are written back");
    if base == 0 {
        return;
    }
    // SAFETY: the image the natives were found in (`install`), and a title whose scripts stand.
    unsafe {
        if let Some(calendar) = &calendar {
            super::world::put_calendar(base, calendar);
        }
        if let Some(weather) = &weather {
            super::world::put_weather(base, weather);
        }
    }
}

fn lingers() -> bool {
    let until = LINGERS.load(Relaxed);
    if until == 0 {
        return false;
    }
    let still = stays(now_ms(), until, [key(), 0x1B, 0x0D].into_iter().any(held));
    if !still {
        LINGERS.store(0, Relaxed);
    }
    still
}

/// Whether the input is still kept at `now`: until `until`, and as long as a key that closes it is down, but never longer than
/// [`LINGERS_MOST_MS`] behind that (a key that hangs must not take the game's keys for good).
fn stays(now: u64, until: u64, key_down: bool) -> bool {
    now < until || (key_down && now < until + LINGERS_MOST_MS)
}

/// The key went down: it opens at the next script tick, closes, or says why neither.
pub(crate) fn asked() {
    match STATE.load(Relaxed) {
        READY if ACTIVE.load(Relaxed) => press(Press::Leave),
        // (Just closed, the key still down or down again at once: not opened anew.)
        READY if lingers() => {}
        READY if !in_the_world() => crate::panels::brief(text("photo.refused.world")),
        READY => ASKED.store(now_ms() + KEY_COUNTS_MS, Relaxed),
        _ => crate::panels::notice(name(), text("photo.not_there")),
    }
}

/// The world is on the screen: no load, none of the game's menus, and not its own Photo Mode, which stops the scripts too.
fn in_the_world() -> bool {
    crate::render::frames::world_drawn() && !tequila_input::on_loading_screen() && !tequila_input::paused() && !tequila_input::photo_mode()
}

fn press(press: Press) {
    let mut pressed = PRESSED.lock().unwrap_or_else(PoisonError::into_inner);
    if pressed.len() < 32 {
        pressed.push(press);
    }
}

/// A key went down in the game's window while it is open (not one that is held).
pub(crate) fn key_down(vk: u8) {
    let of = match vk {
        0x1B => Press::Leave,
        vk if vk == key() => Press::Leave,
        0x0D => Press::Shot,
        b'H' => Press::Player,
        b'T' => Press::HourUp,
        b'G' => Press::HourDown,
        b'V' => Press::WeatherNext,
        b'B' => Press::WeatherBefore,
        b'U' => Press::Strip,
        b'X' => Press::Reset,
        b'J' => Press::Hud,
        key if crate::screenshot::is_key(key.into()) => Press::Shot,
        _ => return,
    };
    press(of);
}

/// The game's window lost the keyboard.
pub(crate) fn lost_focus() {
    if ACTIVE.load(Relaxed) {
        AWAY.store(true, Relaxed);
    }
}

fn held(vk: u8) -> bool {
    // SAFETY: a plain question.
    unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(i32::from(vk)) as u16 & 0x8000 != 0 }
}

/// What the pads' buttons that went down ask.
fn of_pad(new: u32) -> Vec<Press> {
    use tequila_input::pad;
    let of = [(pad::B, Press::Leave), (pad::A, Press::Shot), (pad::X, Press::Player), (pad::Y, Press::WeatherNext), (pad::LEFT, Press::HourDown), (pad::RIGHT, Press::HourUp), (pad::RIGHT_STICK, Press::Reset), (pad::LEFT_STICK, Press::Strip)];
    of.iter().filter(|(button, _)| new & button != 0).map(|&(_, press)| press).collect()
}

/// What is held on the keyboard and the pads, and how far the mouse went, for a tick of `dt` seconds at this angle of view.
fn read(dt: f32, fov: f32, pads: &tequila_input::pad::PadState) -> Input {
    use tequila_input::pad;
    let keys = |less: u8, more: u8| f32::from(i8::from(held(more)) - i8::from(held(less)));
    let stick = |v: f32| if v.abs() < REST { 0.0 } else { v };
    let buttons = |less: u32, more: u32| f32::from(i8::from(pads.buttons & more != 0) - i8::from(pads.buttons & less != 0));
    let (x, y) = tequila_input::panel_mouse_moved();
    // (A narrow view turns slower, so that a far thing can be aimed at.)
    let mouse = MOUSE * fov / FOV;
    Input {
        right: keys(b'A', b'D') + stick(pads.left_x),
        forward: keys(b'S', b'W') + stick(pads.left_y),
        up: keys(b'Q', b'E') + stick(pads.right_trigger) - stick(pads.left_trigger),
        yaw: x as f32 * mouse + (keys(0x25, 0x27) + stick(pads.right_x)) * TURNS * dt,
        pitch: -(y as f32) * mouse + (keys(0x28, 0x26) + stick(pads.right_y)) * TURNS * dt,
        roll: keys(b'Z', b'C') + buttons(pad::LEFT_SHOULDER, pad::RIGHT_SHOULDER),
        zoom: keys(b'R', b'F') + buttons(pad::UP, pad::DOWN),
        fast: held(0x10),
        slow: held(0x11),
    }
}

/// The strip's line for this moment: three of them take turns, for the keyboard or for a pad.
/// `end`: End is the key that closes it; else the line names Esc alone.
fn strip_line(pad: bool, end: bool, ms: u64) -> &'static str {
    const KEYS: [&str; 3] = ["photo.strip.keys.1", "photo.strip.keys.2", "photo.strip.keys.3"];
    const PAD: [&str; 3] = ["photo.strip.pad.1", "photo.strip.pad.2", "photo.strip.pad.3"];
    let turn = (ms / LINE_MS % 3) as usize;
    match (pad, turn) {
        (true, _) => PAD[turn],
        (false, 2) if !end => "photo.strip.keys.3.other",
        (false, _) => KEYS[turn],
    }
}

impl Run {
    fn strip(&mut self, now: u64) {
        let line = self.photo.strip().then(|| (tequila_input::last_pad_used().is_some(), now.saturating_sub(self.opened_ms) / LINE_MS));
        if line != self.line {
            self.line = line;
            crate::panels::strip(line.map(|(pad, turn)| format!("{}: {}", name(), text(strip_line(pad, key() == KEY, turn * LINE_MS)))));
        }
    }

    fn opened(&mut self, now: u64) {
        (self.opened_ms, self.last, self.pad) = (now, None, u32::MAX);
        PRESSED.lock().unwrap_or_else(PoisonError::into_inner).clear();
        AWAY.store(false, Relaxed);
        TICKED.store(now, Relaxed);
        STALLED.store(false, Relaxed);
        tequila_input::panel_mouse(true);
        ACTIVE.store(true, Relaxed);
        super::hud::hide(true);
        tracing::info!("photo mode: open");
        self.strip(now);
    }

    fn closed(&mut self, why: Why) {
        LINGERS.store(now_ms() + LINGERS_MS, Relaxed);
        ACTIVE.store(false, Relaxed);
        super::hud::hide(false);
        tequila_input::panel_mouse(false);
        PRESSED.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.line = None;
        crate::panels::strip(None);
        tracing::info!("photo mode: closed, everything is as it was ({why:?})");
        if why != Why::Asked {
            crate::panels::notice(name(), text(why.key()));
        }
    }

    fn tick(&mut self, ped_exists: bool, world: &dyn World) {
        let now = now_ms();
        let world_there = ped_exists && crate::render::frames::world_drawn();
        let steps = self.test.as_mut().map_or(0, |test| test.turn(world_there));
        let facts = Facts {
            world: world_there,
            cutscene: crate::trainer::cutscene_plays(),
            // (What was lost while it was open counts, though the window be in front again by now.)
            in_front: (crate::render::frames::in_front() || ANYWHERE.load(Relaxed)) && !(self.photo.is_open() && AWAY.load(Relaxed)),
            first_person: crate::engine::first_person::viewing(),
            camera_check: camera_check(),
            games_own: tequila_input::photo_mode(),
        };
        if !self.photo.is_open() {
            let asked = ASKED.load(Relaxed);
            // (A press the pause menu swallowed is too old by now. While our menu is open it waits for that to close.)
            if asked != 0 && now > asked {
                ASKED.store(0, Relaxed);
            } else if asked != 0 && !crate::panels::open() {
                ASKED.store(0, Relaxed);
                match self.photo.enter(world, &facts) {
                    Ok(()) => self.opened(now),
                    Err(why) => {
                        tracing::info!("photo mode: not opened: {why:?}");
                        crate::panels::notice(name(), text(why.key()));
                    }
                }
            }
            if !self.photo.is_open() {
                self.photo.tick(world, &facts, &Input::default(), &[], 0.0);
                if let Some(test) = &mut self.test {
                    test.report(world, &self.photo, steps);
                }
                return;
            }
        }
        TICKED.store(now, Relaxed);
        if STALLED.swap(false, Relaxed) {
            tequila_input::panel_mouse(true);
            tracing::info!("photo mode: the game's scripts run again");
        }
        let dt = self.last.replace(Instant::now()).map_or(0.0, |last| last.elapsed().as_secs_f32());
        let pads = tequila_input::pads_now();
        // (What was held while it opened was meant for the game.)
        let new = if self.pad == u32::MAX { 0 } else { pads.buttons & !self.pad };
        self.pad = pads.buttons;
        let mut presses = std::mem::take(&mut *PRESSED.lock().unwrap_or_else(PoisonError::into_inner));
        presses.extend(of_pad(new));
        let fov = self.photo.open.as_ref().map_or(FOV, |open| open.pose.fov);
        let input = read(dt, fov, &pads);
        let input = self.test.as_ref().map_or(input, |test| test.over(input, dt));
        let came = self.photo.tick(world, &facts, &input, &presses, dt);
        for said in &came.said {
            match said {
                Said::Hour(h, m) => crate::panels::brief(&format!("{h:02}:{m:02}")),
                Said::Weather(weather) => crate::panels::brief(weather),
                Said::NoWeather => crate::panels::brief(text("photo.no_weather")),
                Said::Player(true) => crate::panels::brief(text("photo.player.shown")),
                Said::Player(false) => crate::panels::brief(text("photo.player.hidden")),
                Said::PlayerIsHidden => crate::panels::brief(text("photo.player.by_the_game")),
                Said::Hud(true) => crate::panels::brief(text("photo.hud.hidden")),
                Said::Hud(false) => crate::panels::brief(text("photo.hud.shown")),
            }
        }
        if came.shot {
            crate::screenshot::take_bare();
        }
        match came.left {
            Some(why) => self.closed(why),
            None => {
                // (Also after the title's scripts stood: its menu needed its interface meanwhile.)
                super::hud::hide(self.photo.no_hud());
                self.strip(now);
            }
        }
        if let Some(test) = &mut self.test {
            test.report(world, &self.photo, steps);
        }
    }
}

fn camera_check() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !matches!(std::env::var(CAMERA_CHECK).as_deref().map(str::trim), Ok("0" | "off" | "no" | "false")))
}

/// One tick on the title's script thread (`natives.rs`). With nothing asked and nothing open: three looks at a number.
pub(super) fn tick(ped_exists: bool, world: &dyn World) {
    if STATE.load(Relaxed) != READY || (ASKED.load(Relaxed) == 0 && !BUSY.load(Relaxed) && !TESTING.load(Relaxed)) {
        return;
    }
    let Ok(mut run) = RUN.try_lock() else { return };
    let Some(run) = run.as_mut() else { return };
    run.tick(ped_exists, world);
    BUSY.store(run.photo.busy(), Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::world::Fake;

    const THERE: Facts = Facts { world: true, cutscene: false, in_front: true, first_person: false, camera_check: true, games_own: false };

    fn a_world() -> Fake {
        let world = Fake::default();
        world.at.set([100.0, 200.0, 30.0]);
        world.camera.set(Some([100.0, 196.0, 31.0]));
        world
    }

    fn opened(world: &Fake) -> Photo {
        let mut photo = Photo::default();
        assert_eq!(photo.enter(world, &THERE), Ok(()));
        world.did.take();
        photo
    }

    fn still(photo: &mut Photo, world: &Fake, presses: &[Press]) -> Came {
        photo.tick(world, &THERE, &Input::default(), presses, 0.016)
    }

    #[test]
    fn it_opens_where_the_titles_camera_is_and_stops_the_world() {
        let world = a_world();
        let mut photo = Photo::default();
        assert!(!photo.busy());
        assert_eq!(photo.enter(&world, &THERE), Ok(()));
        assert_eq!(world.did.take(), ["from 100 197 31", "wind 0", "scale 0"]);
        let (pose, roll) = world.shown.get().unwrap();
        // The camera is south of the character and a little above: it looks north and a little down.
        assert!(pose.heading.abs() < 0.01 && pose.pitch < 0.0 && pose.pitch > -20.0 && pose.fov == FOV && roll == 0.0, "{pose:?}");
        assert!(photo.is_open() && photo.busy() && photo.strip());
        // Every tick asks for the camera and the stop again, and nothing else.
        assert_eq!(still(&mut photo, &world, &[]), Came::default());
        assert_eq!(world.did.take(), ["from 100 197 31", "scale 0"]);
        assert!(world.player_asks.borrow().is_empty(), "no wanted level, no invincibility");
    }

    #[test]
    fn it_begins_behind_the_character_where_the_camera_is_unknown_or_no_place_for_one() {
        for camera in [None, Some([100.0, 200.0, 30.3]), Some([900.0, 200.0, 30.0]), Some([f32::NAN, 0.0, 0.0])] {
            let pose = start(camera, [100.0, 200.0, 30.0]);
            assert_eq!(pose.at, [100.0, 196.0, 31.5], "{camera:?}");
            assert!(pose.heading.abs() < 0.01 && pose.pitch < 0.0);
        }
        // From the east it looks west.
        assert!((start(Some([105.0, 200.0, 30.3]), [100.0, 200.0, 30.0]).heading - 90.0).abs() < 0.01);
    }

    #[test]
    fn it_says_why_it_does_not_open_and_changes_nothing_then() {
        let refused = |set: &dyn Fn(&Fake, &mut Facts)| {
            let (world, mut facts) = (a_world(), THERE);
            set(&world, &mut facts);
            let mut photo = Photo::default();
            let why = photo.enter(&world, &facts).unwrap_err();
            assert!(world.did.take().is_empty() && !photo.is_open() && !photo.busy(), "{why:?} changed something");
            why
        };
        assert_eq!(refused(&|_, f| f.world = false), Why::Loading);
        assert_eq!(refused(&|w, _| w.loads.set(true)), Why::Loading);
        assert_eq!(refused(&|_, f| f.cutscene = true), Why::Cutscene);
        assert_eq!(refused(&|w, _| w.in_menu.set(true)), Why::Menu);
        assert_eq!(refused(&|_, f| f.in_front = false), Why::Away);
        assert_eq!(refused(&|_, f| f.games_own = true), Why::Camera);
        assert_eq!(refused(&|w, _| w.dies.set(true)), Why::Dead);
        assert_eq!(refused(&|w, _| w.saves.set(true)), Why::Saving);
        assert_eq!(refused(&|_, f| f.first_person = true), Why::FirstPerson);
        assert_eq!(refused(&|w, _| w.others.set(true)), Why::Camera);
        assert_eq!(refused(&|w, _| w.no_camera.set(true)), Why::Camera);
        // Each has words of its own.
        let all = [Why::Asked, Why::Loading, Why::Cutscene, Why::Dead, Why::Saving, Why::Camera, Why::FirstPerson, Why::Away, Why::Mission, Why::Menu];
        let mut keys: Vec<_> = all.iter().map(|why| why.key()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), all.len());
        // Whoever says so is not asked about the cameras.
        let world = a_world();
        world.others.set(true);
        assert_eq!(Photo::default().enter(&world, &Facts { camera_check: false, ..THERE }), Ok(()));
    }

    #[test]
    fn closing_puts_back_what_was_changed_and_nothing_else() {
        let world = a_world();
        let mut photo = opened(&world);
        // Nothing was changed: the camera, time and the wind go back, and the calendar, which creeps on by itself.
        assert_eq!(still(&mut photo, &world, &[Press::Leave]).left, Some(Why::Asked));
        assert_eq!(world.did.take(), ["title cameras", "calendar 9:30:42", "scale 1", "wind -1"]);
        assert!(!photo.busy());
        // The hour, the weather and the character were changed: all three go back, the calendar whole.
        let mut photo = opened(&world);
        let came = still(&mut photo, &world, &[Press::HourUp, Press::HourUp, Press::HourDown, Press::WeatherNext, Press::Player]);
        assert_eq!(came.said, [Said::Hour(1, 0), Said::Hour(2, 0), Said::Hour(1, 0), Said::Weather("sunny"), Said::Player(false)]);
        let did = world.did.take();
        assert_eq!(did[2..], ["clock 1:0", "clock 2:0", "clock 1:0", format!("weather {:#x}", crate::scene::joaat("sunny")).as_str(), "visible false"]);
        assert_eq!(still(&mut photo, &world, &[Press::Leave]).left, Some(Why::Asked));
        assert_eq!(world.did.take(), ["title cameras", "calendar 9:30:42", "weather back 7", "scale 1", "wind -1", "visible true"]);
        // (It looks once more whether the character is seen, and is done.)
        assert!(world.player_shown([1, 0]) && photo.busy());
        still(&mut photo, &world, &[]);
        assert!(!photo.busy());
        assert!(world.player_asks.borrow().is_empty());
    }

    #[test]
    fn a_character_hidden_twice_over_is_asked_to_show_until_it_is_seen() {
        let world = a_world();
        let mut photo = opened(&world);
        still(&mut photo, &world, &[Press::Player]);
        // (Another script's hiding on top of ours.)
        world.hidings.set(3);
        still(&mut photo, &world, &[Press::Leave]);
        assert!(photo.busy() && !photo.is_open());
        world.did.take();
        still(&mut photo, &world, &[]);
        still(&mut photo, &world, &[]);
        assert_eq!(world.did.take(), ["visible true", "visible true"]);
        assert!(world.player_shown([1, 0]));
        still(&mut photo, &world, &[]);
        assert!(!photo.busy() && world.did.take().is_empty(), "seen: nothing more is asked");
    }

    #[test]
    fn a_character_the_game_hides_stays_hidden() {
        let world = a_world();
        world.hidings.set(1);
        let mut photo = opened(&world);
        assert_eq!(still(&mut photo, &world, &[Press::Player]).said, [Said::PlayerIsHidden]);
        still(&mut photo, &world, &[Press::Leave]);
        assert_eq!(world.hidings.get(), 1);
        assert!(!photo.busy());
    }

    #[test]
    fn a_hidden_character_the_title_shows_again_is_hidden_again() {
        let world = a_world();
        let mut photo = opened(&world);
        still(&mut photo, &world, &[Press::Player]);
        world.hidings.set(0);
        world.did.take();
        for _ in 0..HIDE_TICKS {
            still(&mut photo, &world, &[]);
        }
        assert_eq!(world.did.take().iter().filter(|did| *did == "visible false").count(), 1);
    }

    #[test]
    fn it_leaves_by_itself_when_the_game_needs_the_picture() {
        let left = |set: &dyn Fn(&Fake, &mut Facts)| {
            let world = a_world();
            let mut photo = opened(&world);
            let mut facts = THERE;
            set(&world, &mut facts);
            let came = photo.tick(&world, &facts, &Input::default(), &[Press::Shot], 0.016);
            assert_eq!(world.did.take(), ["title cameras", "calendar 9:30:42", "scale 1", "wind -1"], "{:?}", came.left);
            assert!(!photo.is_open() && !came.shot);
            came.left.unwrap()
        };
        assert_eq!(left(&|_, f| f.cutscene = true), Why::Cutscene);
        assert_eq!(left(&|w, _| w.in_menu.set(true)), Why::Menu);
        assert_eq!(left(&|_, f| f.in_front = false), Why::Away);
        assert_eq!(left(&|_, f| f.games_own = true), Why::Camera);
        assert_eq!(left(&|_, f| f.world = false), Why::Loading);
        assert_eq!(left(&|w, _| w.loads.set(true)), Why::Loading);
        assert_eq!(left(&|w, _| w.dies.set(true)), Why::Dead);
        assert_eq!(left(&|w, _| w.saves.set(true)), Why::Saving);
        assert_eq!(left(&|w, _| w.stopped.set(STOPS)), Why::Camera);
        assert_eq!(left(&|w, _| w.on_mission.set(true)), Why::Mission);
        assert_eq!(left(&|w, _| w.no_camera.set(true)), Why::Camera);
        // One stop of the camera is nobody's wish for the picture.
        let world = a_world();
        let mut photo = opened(&world);
        world.stopped.set(STOPS - 1);
        assert_eq!(still(&mut photo, &world, &[]).left, None);
        // A mission that was on when it opened may stay on; its end closes it.
        let world = a_world();
        world.on_mission.set(true);
        let mut photo = opened(&world);
        assert_eq!(still(&mut photo, &world, &[]).left, None);
        world.on_mission.set(false);
        assert_eq!(still(&mut photo, &world, &[]).left, Some(Why::Mission));
    }

    #[test]
    fn it_flies_where_it_looks_and_never_far_from_the_character() {
        let player = [0.0, 0.0, 0.0];
        let mut pose = Pose { at: [0.0, 0.0, 0.0], pitch: 0.0, heading: 0.0, fov: FOV };
        let mut roll = 0.0;
        // North is forward, east to the right, and up is up.
        fly(&mut pose, &mut roll, &Input { forward: 1.0, right: 0.5, up: 0.25, ..Default::default() }, 0.1, player);
        assert!((pose.at[0] - 0.2).abs() < 1e-4 && (pose.at[1] - 0.4).abs() < 1e-4 && (pose.at[2] - 0.1).abs() < 1e-4, "{pose:?}");
        // A turn to the right looks east (heading 270), and forward goes there.
        let mut pose = Pose { at: [0.0; 3], pitch: 0.0, heading: 0.0, fov: FOV };
        fly(&mut pose, &mut roll, &Input { yaw: 90.0, forward: 1.0, fast: true, ..Default::default() }, 0.1, player);
        assert!((pose.heading - 270.0).abs() < 1e-3 && (pose.at[0] - 2.4).abs() < 1e-3 && pose.at[1].abs() < 1e-3, "{pose:?}");
        // Looking up is limited, and so are the lean and the angle of view.
        fly(&mut pose, &mut roll, &Input { pitch: 500.0, roll: 1.0, zoom: -1.0, slow: true, ..Default::default() }, 0.1, player);
        assert_eq!((pose.pitch, roll), (STEEPEST, ROLLS * 0.1));
        assert!((pose.fov - (FOV - ZOOMS * 0.1)).abs() < 1e-4);
        for _ in 0..10_000 {
            fly(&mut pose, &mut roll, &Input { zoom: 1.0, roll: -1.0, forward: 1.0, fast: true, ..Default::default() }, 0.1, player);
        }
        assert_eq!((pose.fov, roll), (*FOVS.end(), -180.0));
        assert!((length(pose.at) - MOST_AWAY).abs() < 0.01, "{pose:?}");
        // What is no number moves nothing.
        let before = pose;
        fly(&mut pose, &mut roll, &Input { yaw: f32::NAN, forward: f32::INFINITY, ..Default::default() }, 0.1, player);
        assert!(pose.at.iter().all(|x| x.is_finite()) && pose.heading == before.heading);
    }

    #[test]
    fn the_camera_follows_the_input_and_leans() {
        let world = a_world();
        let mut photo = opened(&world);
        photo.tick(&world, &THERE, &Input { roll: 1.0, forward: 1.0, ..Default::default() }, &[], 0.1);
        let (pose, roll) = world.shown.get().unwrap();
        assert!(pose.at[1] > 196.0 && (roll - ROLLS * 0.1).abs() < 1e-4);
        // A tick that took long (a hitch) moves it no further than a tenth of a second would.
        photo.tick(&world, &THERE, &Input { forward: 1.0, ..Default::default() }, &[], 30.0);
        assert!(world.shown.get().unwrap().0.at[1] - pose.at[1] < SPEED * 0.1 + 0.01);
        // X puts the lean and the angle back; closing puts the title's camera straight.
        still(&mut photo, &world, &[Press::Reset]);
        still(&mut photo, &world, &[]);
        assert_eq!(world.shown.get().unwrap().1, 0.0);
        assert!(still(&mut photo, &world, &[Press::Shot, Press::Strip]).shot && !photo.strip());
    }

    #[test]
    fn the_weathers_are_those_the_title_has_and_none_where_it_cannot_be_kept() {
        let world = a_world();
        let mut photo = opened(&world);
        let mut names = Vec::new();
        for _ in 0..WEATHERS.len() {
            match &still(&mut photo, &world, &[Press::WeatherNext]).said[..] {
                [Said::Weather(name)] => names.push(*name),
                other => panic!("{other:?}"),
            }
        }
        // (The test's title has no fog: it is passed over, and the first comes again behind the last.)
        assert_eq!(names[..3], ["sunny", "clear", "cloudy"]);
        assert!(!names.contains(&"fog") && names[WEATHERS.len() - 1] == "sunny");
        assert_eq!(still(&mut photo, &world, &[Press::WeatherBefore]).said, [Said::Weather("foggy")]);
        // Kept once, before the first change.
        still(&mut photo, &world, &[Press::Leave]);
        assert_eq!(world.did.take().iter().filter(|did| did.starts_with("weather back")).count(), 1);
        // A weather that cannot be read is not changed, and not written back.
        world.no_weather.set(true);
        let mut photo = opened(&world);
        assert_eq!(still(&mut photo, &world, &[Press::WeatherNext]).said, [Said::NoWeather]);
        still(&mut photo, &world, &[Press::Leave]);
        assert!(world.did.take().iter().all(|did| !did.starts_with("weather")));
    }

    #[test]
    fn keys_and_buttons_ask_what_the_strip_says() {
        use tequila_input::pad;
        assert_eq!(of_pad(pad::A | pad::B), [Press::Leave, Press::Shot]);
        assert_eq!(of_pad(pad::X | pad::Y | pad::LEFT | pad::RIGHT), [Press::Player, Press::WeatherNext, Press::HourDown, Press::HourUp]);
        assert!(of_pad(pad::MENU | pad::UP).is_empty());
        assert_eq!([strip_line(false, true, 0), strip_line(false, false, LINE_MS), strip_line(true, false, 2 * LINE_MS), strip_line(true, true, 3 * LINE_MS)], ["photo.strip.keys.1", "photo.strip.keys.2", "photo.strip.pad.3", "photo.strip.pad.1"]);
        // Every text it says is in the English file.
        let keys = ["photo.name", "photo.not_there", "photo.refused.world", "photo.no_weather", "photo.player.shown", "photo.player.hidden", "photo.player.by_the_game", "photo.hud.hidden", "photo.hud.shown"];
        let whys = [Why::Asked, Why::Loading, Why::Cutscene, Why::Dead, Why::Saving, Why::Camera, Why::FirstPerson, Why::Away, Why::Mission, Why::Menu];
        let lines = (0..3).flat_map(|i| [strip_line(false, true, i * LINE_MS), strip_line(false, false, i * LINE_MS), strip_line(true, true, i * LINE_MS)]);
        for key in keys.into_iter().chain(whys.iter().map(|why| why.key())).chain(lines) {
            assert!(larp_core::i18n::lookup(key).is_some(), "{key} has no words");
        }
    }

    #[test]
    fn the_input_is_kept_a_moment_after_it_closed_and_while_the_key_is_down() {
        assert!(stays(100, 400, false) && !stays(400, 400, false));
        assert!(stays(400, 400, true) && stays(5_399, 400, true));
        assert!(!stays(5_400, 400, true), "a key that hangs does not keep the game's keys for good");
    }

    #[test]
    fn where_the_scripts_stand_the_keys_are_the_games_and_only_what_was_changed_is_written_back() {
        assert!(ticks(1_000, 1_000) && ticks(1_599, 1_000) && !ticks(1_600, 1_000));
        let world = a_world();
        let mut photo = opened(&world);
        assert_eq!(photo.changed(), (Some([3, 14, 5, 2026, 9, 30, 42, 500]), None), "the calendar as it was, whole, and no weather");
        still(&mut photo, &world, &[Press::HourUp]);
        assert_eq!(photo.changed(), (Some([3, 14, 5, 2026, 9, 30, 42, 500]), None));
        still(&mut photo, &world, &[Press::WeatherNext]);
        assert!(photo.changed().1.is_some());
        still(&mut photo, &world, &[Press::Leave]);
        assert_eq!(photo.changed(), (None, None));
        // (No test opens the program's own: it answers as one that is closed.)
        assert!(!active());
    }

    #[test]
    fn the_world_runs_a_moment_after_the_hour_or_the_weather_changed_and_stands_again() {
        let world = a_world();
        let mut photo = opened(&world);
        let scales = |photo: &mut Photo, presses: &[Press], ticks: usize| {
            world.did.take();
            for i in 0..ticks {
                photo.tick(&world, &THERE, &Input::default(), if i == 0 { presses } else { &[] }, 0.1);
            }
            let did = world.did.take();
            (did.iter().filter(|did| *did == "scale 1").count(), did.iter().filter(|did| *did == "scale 0").count())
        };
        assert_eq!(scales(&mut photo, &[], 5), (0, 5), "it stands");
        // (The tick of the press still stands; then SETTLES seconds of tenths, and it stands again.)
        for press in [Press::HourUp, Press::WeatherNext] {
            let (runs, stands) = scales(&mut photo, &[press], 41);
            assert!((30..=31).contains(&runs) && runs + stands == 41, "{press:?}: {runs} ticks running, {stands} standing");
        }
        // What changes nothing lets nothing run.
        assert_eq!(scales(&mut photo, &[Press::Player, Press::Hud, Press::Reset, Press::Strip, Press::Shot], 5), (0, 5));
        world.no_weather.set(true);
        let mut photo = opened(&world);
        assert_eq!(scales(&mut photo, &[Press::WeatherNext], 5), (0, 5));
    }

    #[test]
    fn the_first_weather_is_another_than_the_one_that_is() {
        let world = a_world();
        world.weather_is.set(crate::scene::joaat("sunny"));
        let mut photo = opened(&world);
        assert_eq!(still(&mut photo, &world, &[Press::WeatherNext]).said, [Said::Weather("clear")]);
        let mut photo = opened(&world);
        assert_eq!(still(&mut photo, &world, &[Press::WeatherBefore]).said, [Said::Weather("foggy")]);
        // A name that stands for the kind that is changes nothing, and is passed over: in this title "clear" is the sunny kind.
        world.weather_is.set(crate::scene::joaat("sunny"));
        world.clear_is_sunny.set(true);
        let mut photo = opened(&world);
        assert_eq!(still(&mut photo, &world, &[Press::WeatherNext]).said, [Said::Weather("cloudy")]);
        assert_eq!(still(&mut photo, &world, &[Press::WeatherBefore]).said, [Said::Weather("clear")], "back to the kind it came from");
        world.clear_is_sunny.set(false);
        // A weather that is none of ours: from the beginning.
        world.weather_is.set(0x1234);
        let mut photo = opened(&world);
        assert_eq!(still(&mut photo, &world, &[Press::WeatherNext]).said, [Said::Weather("sunny")]);
    }

    #[test]
    fn it_opens_with_the_games_own_angle_of_view_where_that_is_known() {
        let world = a_world();
        opened(&world);
        assert_eq!(world.shown.get().unwrap().0.fov, FOV, "nobody knows the game's: ours");
        world.angle.set(37.5);
        let mut photo = opened(&world);
        assert_eq!(world.shown.get().unwrap().0.fov, 37.5);
        // X goes back to it after a zoom.
        photo.tick(&world, &THERE, &Input { zoom: 1.0, ..Default::default() }, &[], 0.1);
        assert!(world.shown.get().unwrap().0.fov > 37.5);
        still(&mut photo, &world, &[Press::Reset]);
        still(&mut photo, &world, &[]);
        assert_eq!(world.shown.get().unwrap().0.fov, 37.5);
        // An angle outside what Photo Mode shows is brought inside; one that is no number is not taken.
        for (said, is) in [(3.0, *FOVS.start()), (125.0, *FOVS.end()), (f32::NAN, FOV)] {
            world.angle.set(said);
            opened(&world);
            assert_eq!(world.shown.get().unwrap().0.fov, is, "{said}");
        }
    }

    #[test]
    fn the_games_interface_is_out_of_the_picture_unless_the_player_wants_it_in() {
        let world = a_world();
        let mut photo = Photo::default();
        assert!(!photo.no_hud(), "closed: the game has its interface");
        photo.enter(&world, &THERE).unwrap();
        assert!(photo.no_hud());
        assert_eq!(still(&mut photo, &world, &[Press::Hud]).said, [Said::Hud(false)]);
        assert!(!photo.no_hud());
        assert_eq!(still(&mut photo, &world, &[Press::Hud]).said, [Said::Hud(true)]);
        still(&mut photo, &world, &[Press::Leave]);
        assert!(!photo.no_hud());
    }

    #[test]
    fn a_test_run_is_steps_by_their_seconds() {
        let steps = test_steps(" 30:close, 12:open ,14.5:fly=1/0/-0.5,15:turn=20/-5,16:hour+,17:unfocus,18:stop,19:zoom=-1,").unwrap();
        assert_eq!(steps.len(), 8);
        assert_eq!(steps[0], (12.0, Does::Open));
        assert_eq!(steps[1], (14.5, Does::Fly([1.0, 0.0, -0.5])));
        assert_eq!(steps[2], (15.0, Does::Turn([20.0, -5.0])));
        assert_eq!(steps[7], (30.0, Does::Press(Press::Leave)));
        for bad in ["open", "x:open", "3:fly=1/2", "3:jump", "-1:open", "3:zoom=nan"] {
            assert!(test_steps(bad).is_err(), "{bad}");
        }
        assert!(test_steps("").unwrap().is_empty());
        // What the steps hold lies on top of the hands' input, and turns by the second.
        let test = Test { steps: Vec::new(), next: 0, began: None, held: Input { forward: 1.0, fast: true, ..Default::default() }, turn: [90.0, -10.0], said: 0 };
        let input = test.over(Input { forward: -0.25, up: 0.5, ..Default::default() }, 0.1);
        assert_eq!((input.forward, input.up, input.fast, input.yaw, input.pitch), (0.75, 0.5, true, 9.0, -1.0));
    }

    #[test]
    fn it_is_off_by_itself_and_then_nothing_runs() {
        // (No test turns the switch on: the state is the program's.)
        assert!(!enabled() && !active() && !is_key(KEY.into(), true));
        // The End beside the number pad, not the pad's 1 without Num Lock; an F key has one place only.
        assert!(is_it(0x23, KEY, true) && !is_it(0x23, KEY, false) && !is_it(0x24, KEY, true));
        assert!(is_it(0x7A, 0x7A, false) && is_it(0x13, 0x13, false) && !is_it(0x2D, 0x2D, false));
        let world = a_world();
        tick(true, &world);
        assert!(world.did.take().is_empty());
        // The key is End, unless a word names another one; a word that names none changes nothing.
        assert_eq!([key_of(None, false), key_of(Some(" Home "), false), key_of(Some("F11"), false), key_of(Some("w"), false), key_of(Some(""), false)], [0x23, 0x24, 0x7A, 0x23, 0x23]);
        // OptiScaler has End: then it is Home, unless the player names one.
        assert_eq!([key_of(None, true), key_of(Some("w"), true), key_of(Some("end"), true)], [0x24, 0x24, 0x23]);
        // Never one of the panels' keys, the keyboard's feature hotkeys' defaults aside, which are there for whoever freed them.
        assert!(KEYS.iter().all(|&(_, key)| ![0x70, 0x71, 0x72, 0x73, 0x76, 0x78, 0x79, 0x7B, 0x1B, 0x0D].contains(&key)));
    }
}
