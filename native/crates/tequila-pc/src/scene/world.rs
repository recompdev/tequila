//! What a scene asks of the world, and how each ask is a call of the title's
//! own native (`natives.rs`) at the moment the scene makes it.
//!
//! Ported from PengVIn, GPL-3, crates/pengvin-loader/src/route/tour.rs (the
//! `World` trait and its impl for `Natives`), cut to what a scene uses.
//! 12-20. The engine's own teleport places the player: setting the entity's
//! coordinates from the tick hung or crashed the title in about one call of
//! twenty. `PAUSE_CLOCK` hangs the title and is never called.
//!
//! What Photo Mode asks (the calendar, the weather kept whole, who is dead, whose camera it is) is from Xiaohu 4.3.0
//! (`larpxiaohu/xiaohu-launcher`, GPL-3.0-or-later), `native/crates/xiaohu-native-pc/src/scene/world.rs`.

use super::camera::{self, Pose};
use super::natives::{Cells, Extra, Native, Natives};

/// A ped as the natives name it: two cells.
pub(super) type Ped = [u64; 2];

/// The title's calendar as it keeps it: weekday, day, month, year, hour, minute, second, milliseconds.
pub(super) type Calendar = [i32; 8];

/// Everything the title's weather natives write, as it stood: put back whole, the weather goes on where it was, whoever ruled it (a
/// script, or the title's own cycle). The places and lengths are Xiaohu Classic's (`apps/xiaohu/src/mod_api/scene/snapshot.rs`, `WeatherHold`,
/// GPL-3.0-or-later), for the same build.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Weather(pub(super) [u8; WEATHER_BYTES]);

impl std::fmt::Debug for Weather {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Weather(forced {})", i32::from_le_bytes([self.0[0x8c], self.0[0x8d], self.0[0x8e], self.0[0x8f]]))
    }
}

/// From here the weather's numbers are counted, in the title's image.
const WEATHER_AT: usize = 0xAB4_6140;
pub(super) const WEATHER_BYTES: usize = 0xc0;
/// Each piece: where it begins from [`WEATHER_AT`], and its length. How far the title's own cycle is shifted, the two kinds and their
/// blend, the kind faded in over them, how long that holds, whether it all stands still, a scripted change, and last the forced kind:
/// until that is written the title leaves the rest alone.
const WEATHER_PIECES: [(usize, usize); 9] = [(0x00, 8), (0x50, 12), (0x6c, 1), (0x70, 16), (0x80, 7), (0x88, 4), (0x90, 1), (0xa8, 20), (0x8c, 4)];
/// The title's kinds of weather: their number, and a pointer to them; each begins with its name.
const KIND_COUNT: usize = 0xAB4_5E80;
const KINDS: usize = 0xAB4_5EB8;
const KIND: usize = 0x38;
const MOST_KINDS: u32 = 4096;
/// Names that stand for other kinds: their number, and a pointer to pairs of names (from, to).
const ALIAS_COUNT: usize = 0xAB4_5ED4;
const ALIASES: usize = 0xAB4_5ED8;
/// The places in that table of the two kinds the title mixes now: from, to (read as the title's own search for a weather reads them).
const KINDS_NOW: usize = 0xAB4_6190;
const CALENDAR: usize = 0xAB5_CDC0;
/// A byte: the title shows its loading screen. Another: its scripts say that a mission is on.
const LOADING: usize = 0x712_7450;
const MISSION: usize = 0x98F_84A8;
/// A pointer to an object of the title's, and in it a byte: its scripts are paused, as in its own menus (Classic's `natives.rs`,
/// `are_scripts_paused`).
const PAUSED_OBJECT: usize = 0x7BC_4FF0;
const PAUSED: usize = 0x6F6;
/// `(entity) -> bool`, true for none at all, and `(entity) -> i32`, 0 at the end: somebody is dead when both say so (Xiaohu Classic's
/// `natives.rs`, `is_dead`).
const IS_ENTITY_DEAD: Extra = Extra { id: 0x18AF_B445_82A4_E077, at: 0x3C0_DDB0 };
const GET_ENTITY_HEALTH: Extra = Extra { id: 0x158C_3F08_7DC9_7878, at: 0x3C0_9F50 };

/// Instructions of the title's own that name each of these places: what it is, where the instruction stands, its bytes (the last four say how
/// far from its end the place is, but for a compared byte behind them), and the place.
const NAMED: [(&str, usize, &[u8], usize); 9] = [
    ("the weather", 0x15D_DD0D, &[0x48, 0x89, 0x3D, 0x2C, 0x84, 0x56, 0x09], WEATHER_AT),
    ("the number of weathers", 0x236_F41A, &[0x8B, 0x05, 0x60, 0x6A, 0x7D, 0x08], KIND_COUNT),
    ("the weathers", 0x6E_73BD, &[0x48, 0x8B, 0x05, 0xF4, 0xEA, 0x45, 0x0A], KINDS),
    ("the number of their other names", 0x235_C837, &[0x89, 0x35, 0x97, 0x96, 0x7E, 0x08], ALIAS_COUNT),
    ("their other names", 0x235_C83D, &[0x48, 0x8B, 0x0D, 0x94, 0x96, 0x7E, 0x08], ALIASES),
    ("the calendar", 0x7_1EF0, &[0xC5, 0xFC, 0x10, 0x05, 0xC8, 0xAE, 0xAE, 0x0A], CALENDAR),
    ("the loading screen", 0x21B_6FC0, &[0x8A, 0x05, 0x8A, 0x04, 0xF7, 0x04], LOADING),
    ("the mission", 0x289_C4F6, &[0x80, 0x3D, 0xAB, 0xBF, 0x05, 0x07, 0x00], MISSION),
    ("the pause", 0x29E_CF29, &[0x48, 0x8B, 0x35, 0xC0, 0x80, 0x1D, 0x05], PAUSED_OBJECT),
];

/// Whether the numbers Photo Mode reads and writes are where they are expected, by [`NAMED`]: `read` gives so many bytes of the image from
/// there, or none outside it. The first that is not, else.
fn named(read: impl Fn(usize, usize) -> Option<Vec<u8>>) -> Result<(), String> {
    for (what, at, code, _) in NAMED {
        let found = read(at, code.len());
        if found.as_deref() != Some(code) {
            return Err(format!("{what}: title+{at:#x} is {found:02x?}, not {code:02x?}"));
        }
    }
    Ok(())
}

/// The same of the image at `base`, `size` bytes of it. To be asked before anything of [`World`] for Photo Mode is.
pub(super) fn is_known(base: usize, size: usize) -> Result<(), String> {
    named(|at, len| {
        // SAFETY: inside the mapped image.
        (at + len <= size).then(|| unsafe { std::slice::from_raw_parts((base + at) as *const u8, len) }.to_vec())
    })
}

pub(super) trait World {
    fn player(&self) -> Ped;
    fn coords(&self, ped: Ped) -> [f32; 3];
    fn request_collision(&self, at: [f32; 3]);
    fn max_wanted_level(&self, level: i32);
    fn invincible(&self, ped: Ped, on: bool);
    fn start_teleport(&self, _at: [f32; 3], _radians: f32) {}
    fn teleport_active(&self) -> bool {
        false
    }
    fn teleport_done(&self) -> bool {
        true
    }
    fn stop_teleport(&self) {}
    fn clock(&self) -> (i64, i64) {
        (0, 0)
    }
    fn set_clock(&self, _h: u32, _m: u32) {}
    fn set_weather(&self, _name: u32) {}
    fn collision_loaded(&self) -> bool {
        true
    }
    /// Texture reads and loads, counted since the start. `None` when the world
    /// cannot say: the wait for a place to load then goes by collision and the
    /// least wait alone.
    fn streamed(&self) -> Option<u64> {
        None
    }
    /// The simulation's speed: 1 is normal, 0 stands it still.
    fn time_scale(&self, _scale: f32) {}
    /// The wind's speed; a negative one hands the wind back to the title.
    fn wind_speed(&self, _speed: f32) {}
    /// For a ped, the title keeps one hiding per script that asked, and the
    /// tick runs on whichever script calls first in a frame.
    fn player_visible(&self, _ped: Ped, _on: bool) {}
    fn player_shown(&self, _ped: Ped) -> bool {
        true
    }
    /// No new pedestrians or traffic this frame; the title asks again every
    /// frame.
    fn no_population(&self) {}
    /// The title loads the world around there, not around the player, for a view that moves with `speed` (metres a second). Asked on every
    /// tick; `load_around_player` ends it.
    fn load_around(&self, _at: [f32; 3], _speed: [f32; 3]) {}
    fn load_around_player(&self) {}
    /// The ped stays where it is, whether there is ground under it or not.
    fn pin(&self, _ped: Ped, _on: bool) {}
    /// The weather now and the next, by the hash of its name, at once.
    fn weather_is(&self, _hash: u32) {}
    /// Every pedestrian and the traffic on the roads go.
    fn clear_population(&self) {}
    /// The title's random generators go on from a seed; false: they are not where they should be.
    fn seed(&self, _seed: u64) -> bool {
        true
    }
    /// Pedestrians and vehicles as many as the place wants, at once; and whether that is done.
    fn fill_population(&self) {}
    /// The pedestrians only.
    fn fill_crowd(&self) {}
    /// No new vehicles on the roads this frame; the parked ones stay.
    fn no_traffic(&self) {}
    fn population_filled(&self) -> bool {
        true
    }
    /// So many times the pedestrians and vehicles the title would have, for this frame.
    fn density(&self, _times: f32) {}
    /// False: the title has the screen dark, or on its way there or back.
    fn shown(&self) -> bool {
        true
    }
    /// Removes what the title may remove (its own pedestrians and traffic)
    /// within `radius` of `at`.
    fn clear_area(&self, _at: [f32; 3], _radius: f32) {}
    /// Where the picture on the screen is taken from; `None` when the world
    /// cannot say.
    fn camera(&self) -> Option<[f32; 3]> {
        None
    }
    /// Holds one of the title's controls (named by the joaat hash of its
    /// name) at `value` for the next frame, as a pad or a key would.
    fn press(&self, _control: u32, _value: f32) {}
    /// Puts the player's camera straight behind the player, level.
    fn camera_behind(&self) {}
    /// The title shows the player from cameras of its own choice, as it does once nobody has touched the controls for half a minute.
    fn idle_camera(&self) -> bool {
        false
    }
    /// Has it go back to the player's camera.
    fn end_idle_camera(&self) {}
    /// The title is saving.
    fn saving(&self) -> bool {
        false
    }
    /// Takes the picture from there, whatever the title's cameras do. Asked
    /// on every tick; `title_cameras` hands it back to them.
    fn show_from(&self, _pose: &Pose) -> Result<(), String> {
        Ok(())
    }
    fn title_cameras(&self) {}
    /// How far that camera leans to the side, in degrees, until `title_cameras`.
    fn camera_roll(&self, _degrees: f32) {}
    /// Somebody else's camera has the picture now: a script of the title's, or a mod.
    fn others_camera(&self) -> bool {
        false
    }
    /// How often the title stopped showing the camera of `show_from` since it was made.
    fn camera_stopped(&self) -> u32 {
        0
    }
    /// Whether that one is dead. `None`: this title cannot be asked.
    fn dead(&self, _ped: Ped) -> Option<bool> {
        None
    }
    /// The title shows its loading screen.
    fn loading(&self) -> bool {
        false
    }
    /// The title's scripts say that a mission is on.
    fn mission(&self) -> bool {
        false
    }
    /// The title has its scripts paused: one of its own menus is up.
    fn paused(&self) -> bool {
        false
    }
    /// The calendar, whole; putting it back whole undoes every change of the clock.
    fn calendar(&self) -> Option<Calendar> {
        None
    }
    fn set_calendar(&self, _calendar: &Calendar) {}
    /// The kind of weather the title takes this name for (a name may stand for another kind's), by its number; `None`: it has none
    /// of that name.
    fn weather_kind(&self, name: u32) -> Option<u32> {
        Some(name)
    }
    /// The weather as it stands, whole; `None` where it cannot be read, and is then not to be changed.
    fn weather(&self) -> Option<Weather> {
        None
    }
    /// The angle of view the game's own camera had last, in degrees up and down; `None` where nobody knows it.
    fn view_angle(&self) -> Option<f32> {
        None
    }
    /// The name (its number) of the weather the title is at, or goes to; `None` where it cannot say.
    fn weather_now(&self) -> Option<u32> {
        None
    }
    fn weather_back(&self, _kept: &Weather) {}
}

/// How far the picture's camera is from the player, in metres.
pub(super) fn camera_away(world: &dyn World) -> Option<f32> {
    let camera = world.camera()?;
    let player = world.coords(world.player());
    Some((0..3).map(|i| (camera[i] - player[i]).powi(2)).sum::<f32>().sqrt())
}

/// A vector as the natives take it: x and y in the first cell, z in the second.
pub(super) fn vector(at: [f32; 3]) -> [u64; 2] {
    [u64::from(at[0].to_bits()) | u64::from(at[1].to_bits()) << 32, u64::from(at[2].to_bits())]
}

/// Cells holding `values`, the rest 0.
pub(super) fn cells(values: &[u64]) -> Cells {
    let mut c = Cells([0; 16]);
    c.0[..values.len()].copy_from_slice(values);
    c
}

/// The title's random generator (multiply with carry), by its first bytes, and the three states the crowd and the traffic are drawn from: the main
/// one, the pedestrians' own and one of the vehicles'. (Read in 1.0.2.1 for larp frontier's flown benchmark.)
const RANDOM: (usize, [u8; 20]) = (
    0x4D0_3380,
    [0x48, 0x8B, 0x05, 0x21, 0x09, 0xEC, 0x05, 0x89, 0xC1, 0x48, 0xC1, 0xE8, 0x20, 0x48, 0x69, 0xC9, 0xA7, 0xFA, 0xDC, 0x5C],
);
const RANDOM_STATES: [usize; 3] = [0x6DF_5B88, 0xAB7_EF38, 0xAB4_E7C0];

/// The states written for a seed: none has a half that is 0, for such a generator would stay there.
fn states(seed: u64) -> [u64; 3] {
    std::array::from_fn(|i| {
        let mut v = seed ^ 0x9E37_79B9_7F4A_7C15_u64.wrapping_mul(i as u64 + 1);
        v ^= v >> 31;
        v = v.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        v ^= v >> 29;
        v | u64::from(v as u32 == 0) | u64::from(v >> 32 == 0) << 32
    })
}

/// The title's random generators go on from this seed; false: they are not where they should be in the image at `base`.
pub(super) fn seed_random(base: usize, seed: u64) -> bool {
    // SAFETY: inside the image of the one build these places are for (`natives.rs` compares its hash).
    let there = unsafe { std::slice::from_raw_parts((base + RANDOM.0) as *const u8, RANDOM.1.len()) };
    if there != RANDOM.1 {
        return false;
    }
    for (state, value) in RANDOM_STATES.iter().zip(states(seed)) {
        // SAFETY: eight bytes of the title's data, on eight bytes, that its own threads write at any time as well.
        unsafe { ((base + state) as *mut u64).write_volatile(value) };
    }
    true
}

impl World for Natives<'_> {
    fn player(&self) -> Ped {
        let r = self.call(Native::PlayerPedId, &mut cells(&[]), 0, 2);
        [r.0[0], r.0[1]]
    }
    fn coords(&self, ped: Ped) -> [f32; 3] {
        let r = self.call(Native::GetEntityCoords, &mut cells(&[ped[0], ped[1], 1]), 3, 2);
        [f32::from_bits(r.0[0] as u32), f32::from_bits((r.0[0] >> 32) as u32), f32::from_bits(r.0[1] as u32)]
    }
    fn request_collision(&self, at: [f32; 3]) {
        let v = vector(at);
        self.call(Native::RequestCollisionAtCoord, &mut cells(&v), 2, 0);
    }
    fn max_wanted_level(&self, level: i32) {
        self.call(Native::SetMaxWantedLevel, &mut cells(&[u64::from(level as u32)]), 1, 0);
    }
    fn invincible(&self, ped: Ped, on: bool) {
        self.call(Native::SetEntityInvincible, &mut cells(&[ped[0], ped[1], u64::from(on)]), 3, 0);
    }
    /// The player (a byte: 0 is the player's ped) at +0, a vector at +8, the
    /// heading in radians at +0x18 (the title wraps it by 2 pi), five flags
    /// (dwords) at +0x20..+0x40.
    fn start_teleport(&self, at: [f32; 3], radians: f32) {
        let v = vector(at);
        let args = [0, v[0], v[1], u64::from(radians.to_bits()), 0, 0, 0, 0, 0];
        self.call(Native::StartPlayerTeleport, &mut cells(&args), 9, 0);
    }
    fn teleport_active(&self) -> bool {
        self.call(Native::IsPlayerTeleportActive, &mut cells(&[]), 0, 1).0[0] & 0xFF != 0
    }
    fn teleport_done(&self) -> bool {
        self.call(Native::UpdatePlayerTeleport, &mut cells(&[0]), 1, 1).0[0] & 0xFF != 0
    }
    fn stop_teleport(&self) {
        self.call(Native::StopPlayerTeleport, &mut cells(&[]), 0, 0);
    }
    fn clock(&self) -> (i64, i64) {
        let h = self.call(Native::GetClockHours, &mut cells(&[]), 0, 1).0[0] as i64;
        let m = self.call(Native::GetClockMinutes, &mut cells(&[]), 0, 1).0[0] as i64;
        (h, m)
    }
    fn set_clock(&self, h: u32, m: u32) {
        self.call(Native::SetClockTime, &mut cells(&[u64::from(h), u64::from(m), 0, 0]), 4, 0);
    }
    fn set_weather(&self, name: u32) {
        self.call(Native::SetWeatherType, &mut cells(&[u64::from(name), 1, 1, 0, 0, 0, 0]), 7, 0);
    }
    fn collision_loaded(&self) -> bool {
        let ped = self.player();
        self.call(Native::HasCollisionLoadedAroundEntity, &mut cells(&ped), 2, 1).0[0] & 0xFF != 0
    }
    fn streamed(&self) -> Option<u64> {
        crate::render::files::streamed()
    }
    fn time_scale(&self, scale: f32) {
        self.call(Native::SetTimeScale, &mut cells(&[u64::from(scale.to_bits())]), 1, 0);
    }
    fn wind_speed(&self, speed: f32) {
        self.call(Native::SetWindSpeed, &mut cells(&[u64::from(speed.to_bits())]), 1, 0);
    }
    fn player_visible(&self, ped: Ped, on: bool) {
        self.call(Native::SetEntityVisible, &mut cells(&[ped[0], ped[1], u64::from(on)]), 3, 0);
    }
    fn player_shown(&self, ped: Ped) -> bool {
        self.call(Native::IsEntityVisible, &mut cells(&ped), 2, 1).0[0] & 0xFF != 0
    }
    fn no_population(&self) {
        for native in [
            Native::SetPedDensityThisFrame,
            Native::SetScenarioPedDensityThisFrame,
            Native::SetVehicleDensityThisFrame,
            Native::SetRandomVehicleDensityThisFrame,
            Native::SetParkedVehicleDensityThisFrame,
        ] {
            self.call(native, &mut cells(&[u64::from(0f32.to_bits())]), 1, 0);
        }
    }
    /// Two vectors, of two cells each.
    fn load_around(&self, at: [f32; 3], speed: [f32; 3]) {
        let (a, v) = (vector(at), vector(speed));
        self.call(Native::SetFocusPosAndVel, &mut cells(&[a[0], a[1], v[0], v[1]]), 4, 0);
    }
    fn load_around_player(&self) {
        self.call(Native::ClearFocus, &mut cells(&[]), 0, 0);
    }
    fn pin(&self, ped: Ped, on: bool) {
        self.call(Native::FreezeEntityPosition, &mut cells(&[ped[0], ped[1], u64::from(on)]), 3, 0);
    }
    /// (Three flags; nothing.)
    fn clear_population(&self) {
        self.call(Native::ClearAllPedPopulation, &mut cells(&[1, 1, 1]), 3, 0);
        self.call(Native::ClearAmbientRoadPopulation, &mut cells(&[]), 0, 0);
    }
    fn seed(&self, seed: u64) -> bool {
        seed_random(self.base(), seed)
    }
    fn fill_population(&self) {
        self.call(Native::FillPedPopulation, &mut cells(&[]), 0, 0);
        self.call(Native::FillVehiclePopulation, &mut cells(&[]), 0, 0);
    }
    fn fill_crowd(&self) {
        self.call(Native::FillPedPopulation, &mut cells(&[]), 0, 0);
    }
    fn no_traffic(&self) {
        for native in [Native::SetVehicleDensityThisFrame, Native::SetRandomVehicleDensityThisFrame] {
            self.call(native, &mut cells(&[u64::from(0f32.to_bits())]), 1, 0);
        }
    }
    fn population_filled(&self) -> bool {
        self.call(Native::IsPedPopulationFilled, &mut cells(&[]), 0, 1).0[0] & 0xFF != 0
    }
    fn shown(&self) -> bool {
        self.call(Native::IsScreenFadedIn, &mut cells(&[]), 0, 1).0[0] & 0xFF != 0
    }
    fn density(&self, times: f32) {
        for native in [
            Native::SetPedDensityThisFrame,
            Native::SetScenarioPedDensityThisFrame,
            Native::SetWanderingPedDensityThisFrame,
            Native::SetVehicleDensityThisFrame,
            Native::SetRandomVehicleDensityThisFrame,
            Native::SetParkedVehicleDensityThisFrame,
        ] {
            self.call(native, &mut cells(&[u64::from(times.to_bits())]), 1, 0);
        }
    }
    /// One weather, the other, how much of the other, a flag.
    fn weather_is(&self, hash: u32) {
        self.call(Native::SetCurrWeatherState, &mut cells(&[u64::from(hash), u64::from(hash), 0, 1]), 4, 0);
    }
    /// The vector in two cells, then the radius and the flag (`0x0B5C0583`,
    /// the one seen to clear vehicles).
    fn clear_area(&self, at: [f32; 3], radius: f32) {
        let v = vector(at);
        self.call(Native::ClearArea, &mut cells(&[v[0], v[1], u64::from(radius.to_bits()), 0x0B5C_0583]), 4, 0);
    }
    /// The handler writes the whole vector register: x and y, then z.
    fn camera(&self) -> Option<[f32; 3]> {
        let r = self.call(Native::GetFinalRenderedCamCoord, &mut cells(&[]), 0, 2);
        Some([f32::from_bits(r.0[0] as u32), f32::from_bits((r.0[0] >> 32) as u32), f32::from_bits(r.0[1] as u32)])
    }
    /// The control set (0 is the player's), the control's hash, the value. A
    /// control the title does not know or has switched off is left alone.
    fn press(&self, control: u32, value: f32) {
        self.call(Native::SetControlValueNextFrame, &mut cells(&[0, u64::from(control), u64::from(value.to_bits())]), 3, 1);
    }
    fn camera_behind(&self) {
        self.call(Native::ResetGameplayCam, &mut cells(&[]), 0, 0);
    }
    fn idle_camera(&self) -> bool {
        self.call(Native::IsIdleCam, &mut cells(&[]), 0, 1).0[0] & 0xFF != 0
    }
    fn end_idle_camera(&self) {
        self.call(Native::EndIdleCam, &mut cells(&[]), 0, 0);
    }
    fn saving(&self) -> bool {
        self.call(Native::IsSaveInProgress, &mut cells(&[]), 0, 1).0[0] & 0xFF != 0
    }
    fn show_from(&self, pose: &Pose) -> Result<(), String> {
        camera::show(self, pose)
    }
    fn title_cameras(&self) {
        camera::end(self);
    }
    fn camera_roll(&self, degrees: f32) {
        camera::roll(degrees);
    }
    fn others_camera(&self) -> bool {
        camera::others()
    }
    fn camera_stopped(&self) -> u32 {
        camera::shown_again()
    }
    fn dead(&self, ped: Ped) -> Option<bool> {
        static KNOWN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if !*KNOWN.get_or_init(|| self.has(&IS_ENTITY_DEAD) && self.has(&GET_ENTITY_HEALTH)) {
            return None;
        }
        let dead = self.call_extra(&IS_ENTITY_DEAD, &mut cells(&ped), 2, 1).0[0] & 0xFF != 0;
        Some(dead && self.call_extra(&GET_ENTITY_HEALTH, &mut cells(&ped), 2, 1).0[0] as u32 as i32 <= 0)
    }
    fn loading(&self) -> bool {
        // SAFETY: a byte of the title's image, which is the build the natives were found in.
        unsafe { crate::title::get::<u8>(self.base() + LOADING) != 0 }
    }
    fn mission(&self) -> bool {
        // SAFETY: as above.
        unsafe { crate::title::get::<u8>(self.base() + MISSION) != 0 }
    }
    fn paused(&self) -> bool {
        // SAFETY: a pointer in the title's image and, where it is one, a byte of the object it points to, as the title reads it.
        unsafe {
            let object: usize = crate::title::get(self.base() + PAUSED_OBJECT);
            (0x1_0000..0x8000_0000_0000).contains(&object) && crate::title::get::<u8>(object + PAUSED) != 0
        }
    }
    fn calendar(&self) -> Option<Calendar> {
        // SAFETY: the title's own numbers in its image, on the thread its natives write them on.
        let calendar: Calendar = unsafe { crate::title::get(self.base() + CALENDAR) };
        calendar_is_one(&calendar).then_some(calendar)
    }
    fn set_calendar(&self, calendar: &Calendar) {
        // SAFETY: the image of the build the natives were found in, on the thread its natives write the calendar on.
        unsafe { put_calendar(self.base(), calendar) };
    }
    fn weather_kind(&self, name: u32) -> Option<u32> {
        let pointer = |p: usize| (0x1_0000..0x8000_0000_0000).contains(&p) && p.is_multiple_of(8);
        // SAFETY: the title's own tables, read as its search reads them, on the thread its
        // natives run on; empty before it has loaded them.
        unsafe {
            let mut name = name;
            let aliases: u32 = crate::title::get(self.base() + ALIAS_COUNT);
            if (1..=MOST_KINDS).contains(&aliases) {
                let pairs: usize = crate::title::get(self.base() + ALIASES);
                if !pointer(pairs) {
                    return None;
                }
                for i in 0..aliases as usize {
                    let [from, to]: [u32; 2] = crate::title::get(pairs + i * 8);
                    if from == name {
                        name = to;
                    }
                }
            }
            let count: u32 = crate::title::get(self.base() + KIND_COUNT);
            let kinds: usize = crate::title::get(self.base() + KINDS);
            (name != 0 && (1..=MOST_KINDS).contains(&count) && pointer(kinds) && (0..count as usize).any(|i| crate::title::get::<u32>(kinds + i * KIND) == name)).then_some(name)
        }
    }
    fn view_angle(&self) -> Option<f32> {
        crate::engine::view_angle::lens()
    }
    fn weather_now(&self) -> Option<u32> {
        // SAFETY: the title's own numbers and its table of kinds, read as its natives read them, on their thread.
        unsafe {
            let count: u32 = crate::title::get(self.base() + KIND_COUNT);
            let kinds: usize = crate::title::get(self.base() + KINDS);
            let [_, to]: [u32; 2] = crate::title::get(self.base() + KINDS_NOW);
            ((1..=MOST_KINDS).contains(&count) && to < count && kinds >= 0x1_0000 && kinds.is_multiple_of(8))
                .then(|| crate::title::get::<u32>(kinds + to as usize * KIND))
                .filter(|&name| name != 0)
        }
    }
    fn weather(&self) -> Option<Weather> {
        let mut kept = Weather([0; WEATHER_BYTES]);
        for (at, len) in WEATHER_PIECES {
            // SAFETY: the title's own numbers in its image.
            unsafe { std::ptr::copy_nonoverlapping((self.base() + WEATHER_AT + at) as *const u8, kept.0.as_mut_ptr().add(at), len) };
        }
        Some(kept)
    }
    fn weather_back(&self, kept: &Weather) {
        // SAFETY: as for the calendar.
        unsafe { put_weather(self.base(), kept) };
    }
}

/// Writes the title's calendar, if these are the numbers of one.
///
/// # Safety
/// `base` is the image of build 1.0.2.1, and the title does not write its calendar meanwhile: its script thread, or a title that
/// stands (its pause menu).
pub(super) unsafe fn put_calendar(base: usize, calendar: &Calendar) {
    if calendar_is_one(calendar) {
        // SAFETY: by contract; plain numbers, as the title's own natives write them.
        unsafe { ((base + CALENDAR) as *mut Calendar).write_unaligned(*calendar) };
    }
}

/// Writes the title's weather back whole, the forced kind last.
///
/// # Safety
/// As [`put_calendar`], for the weather.
pub(super) unsafe fn put_weather(base: usize, kept: &Weather) {
    for (at, len) in WEATHER_PIECES {
        // SAFETY: by contract; plain numbers in the title's image.
        unsafe { std::ptr::copy_nonoverlapping(kept.0.as_ptr().add(at), (base + WEATHER_AT + at) as *mut u8, len) };
    }
}

/// Whether these eight numbers are a calendar: a day, a month from 0, an hour, a minute, a second, milliseconds. (All noughts are
/// none: a title that has not set its clock yet.)
pub(super) fn calendar_is_one(c: &Calendar) -> bool {
    c.iter().any(|&n| n != 0) && (0..7).contains(&c[0]) && (0..=31).contains(&c[1]) && (0..12).contains(&c[2]) && (0..24).contains(&c[4]) && (0..60).contains(&c[5]) && (0..60).contains(&c[6]) && (0..1000).contains(&c[7])
}

/// A world for tests: the player stands where the last teleport put it, the
/// title's count of hidings is kept, and every ask is written down.
#[cfg(test)]
#[derive(Default)]
pub(super) struct Fake {
    pub(super) at: std::cell::Cell<[f32; 3]>,
    pub(super) did: std::cell::RefCell<Vec<String>>,
    /// One per call that hid the player; a show takes one off.
    pub(super) hidings: std::cell::Cell<u32>,
    /// Where the camera is; it follows the player only once `presses` presses
    /// of a control have come (`None`: this world has no camera).
    pub(super) camera: std::cell::Cell<Option<[f32; 3]>>,
    pub(super) presses: std::cell::Cell<u32>,
    pub(super) follows_after: std::cell::Cell<u32>,
    pub(super) idle: std::cell::Cell<bool>,
    pub(super) saves: std::cell::Cell<bool>,
    /// For so many looks the screen is still dark.
    pub(super) dark: std::cell::Cell<u32>,
    /// The title makes no camera for the scene.
    pub(super) no_camera: std::cell::Cell<bool>,
    /// Wanted levels and invincibility, as asked (each `go` asks the second too).
    pub(super) player_asks: std::cell::RefCell<Vec<String>>,
    /// What Photo Mode asks about: another's camera, a death, a loading screen, a mission, how often the camera was stopped.
    pub(super) others: std::cell::Cell<bool>,
    pub(super) dies: std::cell::Cell<bool>,
    pub(super) loads: std::cell::Cell<bool>,
    pub(super) on_mission: std::cell::Cell<bool>,
    pub(super) in_menu: std::cell::Cell<bool>,
    pub(super) stopped: std::cell::Cell<u32>,
    /// The weather cannot be read.
    pub(super) no_weather: std::cell::Cell<bool>,
    /// The weather the title is at, by its name's number; nought: it does not say.
    pub(super) weather_is: std::cell::Cell<u32>,
    /// The angle of the game's own camera; nought: nobody knows it.
    pub(super) angle: std::cell::Cell<f32>,
    /// In this title "clear" is another name for the sunny kind.
    pub(super) clear_is_sunny: std::cell::Cell<bool>,
    /// Where the camera of `show_from` was last, with its lean.
    pub(super) shown: std::cell::Cell<Option<(Pose, f32)>>,
    pub(super) roll: std::cell::Cell<f32>,
}

#[cfg(test)]
impl World for Fake {
    fn player(&self) -> Ped {
        [1, 0]
    }
    fn coords(&self, _ped: Ped) -> [f32; 3] {
        self.at.get()
    }
    fn request_collision(&self, _at: [f32; 3]) {}
    fn max_wanted_level(&self, level: i32) {
        self.player_asks.borrow_mut().push(format!("wanted {level}"));
    }
    fn invincible(&self, _ped: Ped, on: bool) {
        self.player_asks.borrow_mut().push(format!("invincible {on}"));
    }
    fn start_teleport(&self, at: [f32; 3], _radians: f32) {
        self.at.set(at);
        self.did.borrow_mut().push(format!("go {} {}", at[0], at[1]));
    }
    fn camera(&self) -> Option<[f32; 3]> {
        let stands = self.camera.get()?;
        let [x, y, z] = self.at.get();
        Some(if self.presses.get() >= self.follows_after.get() { [x, y - 3.0, z + 1.0] } else { stands })
    }
    fn camera_behind(&self) {
        self.did.borrow_mut().push("camera behind".into());
    }
    fn idle_camera(&self) -> bool {
        self.idle.get()
    }
    fn end_idle_camera(&self) {
        self.did.borrow_mut().push("idle camera ends".into());
    }
    fn saving(&self) -> bool {
        self.saves.get()
    }
    fn show_from(&self, pose: &Pose) -> Result<(), String> {
        if self.no_camera.get() {
            return Err("no camera".into());
        }
        self.did.borrow_mut().push(format!("from {} {} {}", pose.at[0], pose.at[1], pose.at[2]));
        self.shown.set(Some((*pose, self.roll.get())));
        Ok(())
    }
    fn title_cameras(&self) {
        self.did.borrow_mut().push("title cameras".into());
        self.roll.set(0.0);
    }
    fn camera_roll(&self, degrees: f32) {
        self.roll.set(degrees);
    }
    fn others_camera(&self) -> bool {
        self.others.get()
    }
    fn camera_stopped(&self) -> u32 {
        self.stopped.get()
    }
    fn dead(&self, _ped: Ped) -> Option<bool> {
        Some(self.dies.get())
    }
    fn loading(&self) -> bool {
        self.loads.get()
    }
    fn mission(&self) -> bool {
        self.on_mission.get()
    }
    fn paused(&self) -> bool {
        self.in_menu.get()
    }
    fn calendar(&self) -> Option<Calendar> {
        Some([3, 14, 5, 2026, 9, 30, 42, 500])
    }
    fn set_calendar(&self, c: &Calendar) {
        self.did.borrow_mut().push(format!("calendar {}:{}:{}", c[4], c[5], c[6]));
    }
    fn weather_kind(&self, name: u32) -> Option<u32> {
        // (This title has no fog.)
        if name == super::joaat("fog") {
            return None;
        }
        Some(if self.clear_is_sunny.get() && name == super::joaat("clear") { super::joaat("sunny") } else { name })
    }
    fn weather(&self) -> Option<Weather> {
        (!self.no_weather.get()).then(|| Weather([7; WEATHER_BYTES]))
    }
    fn weather_now(&self) -> Option<u32> {
        Some(self.weather_is.get()).filter(|&name| name != 0)
    }
    fn view_angle(&self) -> Option<f32> {
        Some(self.angle.get()).filter(|&angle| angle != 0.0)
    }
    fn weather_back(&self, kept: &Weather) {
        self.did.borrow_mut().push(format!("weather back {}", kept.0[0]));
    }
    fn load_around(&self, at: [f32; 3], speed: [f32; 3]) {
        self.did.borrow_mut().push(format!("around {:.1} {:.1} at {:.1}", at[0], at[1], speed[0]));
    }
    fn load_around_player(&self) {
        self.did.borrow_mut().push("around the player".into());
    }
    fn pin(&self, _ped: Ped, on: bool) {
        self.did.borrow_mut().push(format!("pin {on}"));
    }
    fn weather_is(&self, hash: u32) {
        self.did.borrow_mut().push(format!("weather is {hash}"));
    }
    fn clear_population(&self) {
        self.did.borrow_mut().push("nobody".into());
    }
    fn seed(&self, seed: u64) -> bool {
        self.did.borrow_mut().push(format!("seed {seed}"));
        true
    }
    fn fill_population(&self) {
        self.did.borrow_mut().push("fill".into());
    }
    fn density(&self, times: f32) {
        self.did.borrow_mut().push(format!("density {times}"));
    }
    fn shown(&self) -> bool {
        let dark = self.dark.get();
        self.dark.set(dark.saturating_sub(1));
        dark == 0
    }
    fn press(&self, _control: u32, _value: f32) {
        self.presses.set(self.presses.get() + 1);
        // One step forward a press.
        let [x, y, z] = self.at.get();
        self.at.set([x, y + 0.1, z]);
    }
    fn set_clock(&self, h: u32, m: u32) {
        self.did.borrow_mut().push(format!("clock {h}:{m}"));
    }
    fn set_weather(&self, name: u32) {
        self.did.borrow_mut().push(format!("weather {name:#x}"));
    }
    fn time_scale(&self, scale: f32) {
        self.did.borrow_mut().push(format!("scale {scale}"));
    }
    fn wind_speed(&self, speed: f32) {
        self.did.borrow_mut().push(format!("wind {speed}"));
    }
    fn player_visible(&self, _ped: Ped, on: bool) {
        self.did.borrow_mut().push(format!("visible {on}"));
        self.hidings.set(if on { self.hidings.get().saturating_sub(1) } else { self.hidings.get() + 1 });
    }
    fn player_shown(&self, _ped: Ped) -> bool {
        self.hidings.get() == 0
    }
    fn no_population(&self) {
        self.did.borrow_mut().push("no population".into());
    }
    fn clear_area(&self, _at: [f32; 3], _radius: f32) {
        self.did.borrow_mut().push("clear".into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vector_is_x_and_y_in_one_cell_and_z_in_the_next() {
        let [xy, z] = vector([1.5, -2.0, 30.25]);
        assert_eq!(f32::from_bits(xy as u32), 1.5);
        assert_eq!(f32::from_bits((xy >> 32) as u32), -2.0);
        assert_eq!(f32::from_bits(z as u32), 30.25);
        assert_eq!(z >> 32, 0);
    }

    #[test]
    fn the_weather_is_kept_whole_and_the_forced_kind_written_last() {
        let mut covered = [false; WEATHER_BYTES];
        for (at, len) in WEATHER_PIECES {
            assert!(at + len <= WEATHER_BYTES && covered[at..at + len].iter().all(|&c| !c), "piece {at:#x} overlaps or is too long");
            covered[at..at + len].fill(true);
        }
        assert_eq!(WEATHER_PIECES.iter().map(|p| p.1).sum::<usize>(), 73);
        assert_eq!(WEATHER_PIECES[8], (0x8c, 4), "the forced kind comes last");
        // Only something that is a calendar is ever written back.
        assert!(calendar_is_one(&[3, 14, 5, 2026, 9, 30, 42, 500]));
        assert!(!calendar_is_one(&[0; 8]) && !calendar_is_one(&[3, 14, 5, 2026, 24, 0, 0, 0]) && !calendar_is_one(&[3, 14, 12, 2026, 9, 0, 0, 0]));
    }

    #[test]
    fn the_places_are_those_the_titles_own_instructions_name() {
        for (what, at, code, place) in NAMED {
            // (The mission's compares with a byte behind the distance.)
            let behind = usize::from(code[0] == 0x80);
            let distance = code[code.len() - 4 - behind..code.len() - behind].try_into().map(i32::from_le_bytes).unwrap();
            assert_eq!((at + code.len()).checked_add_signed(distance as isize), Some(place), "{what}");
        }
        let good = |at: usize, len: usize| NAMED.iter().find(|n| n.1 == at).map(|n| n.2[..len].to_vec());
        assert_eq!(named(good), Ok(()));
        assert!(named(|at, len| good(at, len).map(|mut b| { b[0] ^= u8::from(at == 0x7_1EF0); b })).is_err_and(|why| why.starts_with("the calendar")));
        assert!(named(|_, _| None).is_err() && is_known(0x1000, 0x100).is_err());
    }

    #[test]
    fn cells_hold_the_values_and_then_zeros() {
        let c = cells(&[7, 8, 9]);
        assert_eq!(&c.0[..4], &[7, 8, 9, 0]);
        assert!(c.0[3..].iter().all(|&v| v == 0));
    }

    #[test]
    fn a_seed_gives_the_same_states_and_none_that_a_generator_stays_in() {
        assert_eq!(states(7), states(7));
        for seed in 0..10_000 {
            let of = states(seed);
            assert!(of.iter().all(|v| *v as u32 != 0 && v >> 32 != 0), "{seed}");
            assert!(of[0] != of[1] && of[1] != of[2] && of != states(seed + 1), "{seed}");
        }
    }
}
