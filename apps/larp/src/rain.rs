//! Rain fix: wet weathers really rain.
//!
//! Ported from Enlil's rain fix (GPL-3.0-or-later), itself after KetcappDev's
//! Larp Universal Rain Fix (MIT, <https://github.com/KetcappDev/Larp-Universal-Rain-Fix>).
//! Only the rain is taken; Enlil's weather and time controls are not.
//!
//! Two parts, both on the title's thread after its dynamic weather update
//! (`Weather::update_dynamic`):
//!
//! - **Presets.** Each weather type names its kind (`[+0x30]`, a pointer to the
//!   kind's name hash) and its precipitation preset (`[+0x28]`, whose float at
//!   `+0x18` is how much it rains). The types the season cycle uses (17 on)
//!   point at regional presets that do not rain, so rain clouds come and
//!   nothing falls. Each wet kind is pointed at the game's own rainy preset of
//!   that kind (base types 7, 8, 10, 11 and 12). A loaded save rebuilds the
//!   table, so it is checked again every few seconds.
//! - **Falling rain.** While a wet weather is on, the rain effect's intensity
//!   override is set to that weather's rain (the blend of the two current
//!   types, at most 1). What was there before (normally -1, unused) goes back
//!   when the weather is dry or a mission or cutscene owns the weather.
//!
//! On with the built-in weather fix (`LARP_WEATHER_FIX=1`), whose
//! `update_dynamic` hook runs the tick. `LARP_RAIN_FIX=1` turns it on without
//! the weather fix (it then places its own detour there) and `LARP_RAIN_FIX=0`
//! turns it off.

use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// The title these addresses were traced on (1.0.2.1, as Enlil's).
const IMAGE: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

const WEATHER_TYPE_COUNT: usize = 0x0AB4_5E80;
const WEATHER_TYPES_PTR: usize = 0x0AB4_5EB8;
const PREV_TYPE_IDX: usize = 0x0AB4_6190;
const NEXT_TYPE_IDX: usize = 0x0AB4_6194;
const INTERP: usize = 0x0AB4_6198;
/// The rain particle effect's intensity: taken from here when 0 or more
/// (-1, the default: unused), else from a weather sample at the camera.
const RAIN_FX_OVERRIDE: usize = 0x09E6_FFD0;
/// The title's own drop intensity as it stands (read only, for the log):
/// LarpCity issue 5574 measured about 1.28 here in mission rain and 0 in a
/// calendar shower.
const DROP_INTENSITY: usize = 0x0AB4_6204;
/// How often the falling rain's numbers go to the log while it rains.
const REPORT_EVERY: Duration = Duration::from_secs(30);

/// A weather type's record.
const TYPE_STRIDE: usize = 0x38;
const TYPE_PRESET: usize = 0x28;
const TYPE_KIND: usize = 0x30;
const PRESET_RAIN: usize = 0x18;
/// The cycle's types start here; below are the base types (by their own name).
const FIRST_CYCLE_TYPE: usize = 17;
const MAX_TYPES: u32 = 512;
const RECHECK: Duration = Duration::from_secs(3);

struct Site {
    base: usize,
    on_mission_flag: usize,
    atmos_preset_mgr_ptr: usize,
}

static SITE: OnceLock<Site> = OnceLock::new();
static ORIG_UPDATE_DYNAMIC: AtomicUsize = AtomicUsize::new(0);

#[derive(Default)]
struct State {
    /// The table the patches below belong to.
    table: usize,
    /// (type index, its own preset): what was replaced.
    patched: Vec<(usize, usize)>,
    /// Not this build's layout: nothing more is tried.
    refused: bool,
    last_check: Option<Instant>,
    /// What the falling rain override held before ours (`None`: not ours now).
    fx_saved: Option<f32>,
    fx_mine: f32,
    last_report: Option<Instant>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// What `LARP_RAIN_FIX` asks for: `Some(true)` for `1`, `on` or `true`,
/// `Some(false)` for any other value, `None` when it is not set.
fn asked(value: Option<&str>) -> Option<bool> {
    value.map(|v| matches!(v.trim(), "1" | "on" | "true"))
}

/// Whether the rain fix runs: as `LARP_RAIN_FIX` says, and without it, with
/// the built-in weather fix.
fn enabled(weather_hooked: bool) -> bool {
    asked(std::env::var("LARP_RAIN_FIX").ok().as_deref()).unwrap_or(weather_hooked)
}

/// `LARP_RAIN_FX_SCALE` (default 1) multiplies the falling rain's intensity
/// and `LARP_RAIN_FX_MAX` (default 1) caps it: the streaks in the air are
/// thin at the weather's own value, and mission rain runs above 1.
fn fx_tuning() -> (f32, f32) {
    static T: OnceLock<(f32, f32)> = OnceLock::new();
    *T.get_or_init(|| {
        let read = |name: &str, default: f32, most: f32| {
            std::env::var(name)
                .ok()
                .and_then(|v| v.trim().parse::<f32>().ok())
                .filter(|v| v.is_finite() && *v > 0.0)
                .map_or(default, |v| v.min(most))
        };
        (read("LARP_RAIN_FX_SCALE", 1.0, 8.0), read("LARP_RAIN_FX_MAX", 1.0, 4.0))
    })
}

/// # Safety
/// `addr` must be readable for `T`.
unsafe fn get<T: Copy>(addr: usize) -> T {
    unsafe { (addr as *const T).read_unaligned() }
}

/// # Safety
/// `addr` must be writable for `T`.
unsafe fn put<T>(addr: usize, value: T) {
    unsafe { (addr as *mut T).write_unaligned(value) }
}

/// The base type that rains for a wet kind (its name hash), if it is one.
fn rainy_base(kind: u32) -> Option<usize> {
    Some(match kind {
        0x54A6_9840 => 8,  // rain -> rain
        0x7D71_0BF6 => 10, // heavyrain -> thunderstorm
        0xE726_79D5 => 12, // shower -> shower
        0x995C_7F44 => 7,  // drizzle -> drizzle
        0x7C1C_4A13 => 10, // thunderstorm -> thunderstorm
        0x6515_D1FA => 11, // tropicalstorm -> hurricane
        0xB677_829F => 8,  // thunder -> rain (the game's own thunder is dry)
        0x606D_FA69 => 10, // thunderlightning -> thunderstorm
        _ => return None,
    })
}

struct Types {
    table: usize,
    count: usize,
}

impl Types {
    /// # Safety
    /// `base` is the mapped title.
    unsafe fn now(base: usize) -> Option<Self> {
        let table = unsafe { get::<usize>(base + WEATHER_TYPES_PTR) };
        let count = unsafe { get::<u32>(base + WEATHER_TYPE_COUNT) }.min(MAX_TYPES) as usize;
        (table != 0 && count > FIRST_CYCLE_TYPE).then_some(Self { table, count })
    }

    fn rec(&self, idx: usize) -> Option<usize> {
        (idx < self.count).then(|| self.table + idx * TYPE_STRIDE)
    }

    /// # Safety
    /// The table is live.
    unsafe fn kind(&self, idx: usize) -> u32 {
        let Some(r) = self.rec(idx) else { return 0 };
        let named = unsafe { get::<usize>(r + TYPE_KIND) };
        if named != 0 {
            return unsafe { get::<u32>(named) };
        }
        // The base types name no kind: by their own name hash.
        if idx < FIRST_CYCLE_TYPE { unsafe { get::<u32>(r) } } else { 0 }
    }

    /// # Safety
    /// The table is live.
    unsafe fn preset(&self, idx: usize) -> usize {
        self.rec(idx).map_or(0, |r| unsafe { get::<usize>(r + TYPE_PRESET) })
    }

    /// How much a type rains (-1 without a preset).
    ///
    /// # Safety
    /// The table is live.
    unsafe fn rain(&self, idx: usize) -> f32 {
        unsafe { preset_rain(self.preset(idx)) }
    }
}

/// # Safety
/// `preset` is 0 or a live preset.
unsafe fn preset_rain(preset: usize) -> f32 {
    if preset == 0 { -1.0 } else { unsafe { get::<f32>(preset + PRESET_RAIN) } }
}

/// Points each wet type that does not rain at the rainy preset of its kind.
///
/// # Safety
/// On the title's thread, after its weather update.
unsafe fn apply_presets(site: &Site, state: &mut State) {
    let Some(types) = (unsafe { Types::now(site.base) }) else { return };
    if types.table != state.table {
        // A new table (a loaded save): what was kept belongs to the old one.
        state.patched.clear();
        state.table = types.table;
    }
    let mut changed = 0;
    for i in 0..types.count {
        let Some(base_type) = rainy_base(unsafe { types.kind(i) }) else { continue };
        if unsafe { types.rain(i) } > 0.0 {
            continue;
        }
        let want = unsafe { types.preset(base_type) };
        if !(unsafe { preset_rain(want) } > 0.0) {
            tracing::warn!(base_type, "rain fix: the base preset does not rain: not this build's layout, nothing more changed");
            state.refused = true;
            return;
        }
        let Some(r) = types.rec(i) else { continue };
        state.patched.push((i, unsafe { get::<usize>(r + TYPE_PRESET) }));
        unsafe { put::<usize>(r + TYPE_PRESET, want) };
        changed += 1;
    }
    if changed > 0 {
        tracing::info!(changed, "rain fix: rainy weather types given a precipitation preset that rains");
        println!("weather        rain fix: {changed} rainy weather types now rain");
    }
}

/// The rain effect follows the wet weather, or is left to the game.
///
/// # Safety
/// On the title's thread, after its weather update.
unsafe fn falling_rain(site: &Site, state: &mut State) {
    let fx = site.base + RAIN_FX_OVERRIDE;
    let mission = unsafe { get::<u8>(site.base + site.on_mission_flag) } != 0 || {
        let mgr = unsafe { get::<usize>(site.base + site.atmos_preset_mgr_ptr) };
        mgr != 0 && unsafe { get::<u32>(mgr + 4) } > 0
    };
    let want = match (mission, unsafe { Types::now(site.base) }) {
        (false, Some(types)) => {
            let interp = unsafe { get::<f32>(site.base + INTERP) }.clamp(0.0, 1.0);
            let rain_of = |idx: i32| {
                usize::try_from(idx).map_or(0.0, |i| unsafe { types.rain(i) }.max(0.0))
            };
            let prev = rain_of(unsafe { get::<i32>(site.base + PREV_TYPE_IDX) });
            let next = rain_of(unsafe { get::<i32>(site.base + NEXT_TYPE_IDX) });
            let wet = prev * (1.0 - interp) + next * interp;
            let (scale, most) = fx_tuning();
            (wet > 0.0).then(|| (wet * scale).min(most))
        }
        _ => None,
    };
    let now = unsafe { get::<f32>(fx) };
    match (want, state.fx_saved) {
        (Some(w), None) => {
            state.fx_saved = Some(now);
            state.fx_mine = w;
            unsafe { put::<f32>(fx, w) };
            tracing::info!(intensity = w, was = now, "rain fix: falling rain on");
        }
        (Some(w), Some(_)) => {
            // Changed by the game meanwhile: that is what goes back.
            if now != state.fx_mine {
                state.fx_saved = Some(now);
            }
            state.fx_mine = w;
            unsafe { put::<f32>(fx, w) };
            let t = Instant::now();
            if state.last_report.is_none_or(|r| t.saturating_duration_since(r) >= REPORT_EVERY) {
                state.last_report = Some(t);
                let title_drops = unsafe { get::<f32>(site.base + DROP_INTENSITY) };
                tracing::info!(intensity = w, title_drops, "rain fix: falling rain");
            }
        }
        (None, Some(saved)) => {
            if now == state.fx_mine {
                unsafe { put::<f32>(fx, saved) };
            }
            state.fx_saved = None;
            tracing::info!("rain fix: falling rain back to the game's own");
        }
        (None, None) => {}
    }
}

/// The rain fix's work after the title's dynamic weather update, on its
/// thread: from the built-in weather fix's hook, or from this module's own.
pub fn tick() {
    let Some(site) = SITE.get() else { return };
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let state = guard.get_or_insert_with(State::default);
    if state.refused {
        return;
    }
    let now = Instant::now();
    if state.last_check.is_none_or(|t| now.saturating_duration_since(t) >= RECHECK) {
        state.last_check = Some(now);
        // SAFETY: the title's thread, after its weather update; this build's addresses.
        unsafe { apply_presets(site, state) };
    }
    if !state.refused {
        // SAFETY: as above.
        unsafe { falling_rain(site, state) };
    }
}

extern "system" fn hook_update_dynamic() {
    // SAFETY: the original, saved by the detour before it was enabled.
    let orig: extern "system" fn() = unsafe { std::mem::transmute(ORIG_UPDATE_DYNAMIC.load(Ordering::Acquire)) };
    orig();
    tick();
}

/// Arms the rain fix for the mapped title at `base`. With the built-in weather
/// fix installed (`weather_hooked`) its hook calls [`tick`]; otherwise this
/// detours the weather update itself. Call before the title runs, after
/// `weather::install`.
pub fn install(blake3_hex: &str, base: usize, weather_hooked: bool) {
    if !enabled(weather_hooked) {
        return;
    }
    if blake3_hex != IMAGE {
        tracing::warn!("rain fix: not this game build (1.0.2.1 only); left out");
        return;
    }
    let Some(w) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.weather) else {
        tracing::warn!("rain fix: no weather table for this build; left out");
        return;
    };
    let site = Site {
        base,
        on_mission_flag: w.globals.on_mission_flag,
        atmos_preset_mgr_ptr: w.globals.atmos_preset_mgr_ptr,
    };
    if !weather_hooked {
        let f = w.update_dynamic;
        let target = base + f.rva;
        // SAFETY: the table is for this exact image, mapped at `base`, and no
        // title code runs yet.
        let entry = unsafe { core::slice::from_raw_parts(target as *const u8, f.entry.len()) };
        if entry != f.entry {
            tracing::warn!("rain fix: the weather update is not this build's shape; left out");
            return;
        }
        // SAFETY: as above; the hook calls the saved original.
        if let Err(e) = unsafe {
            larp_loader::detour(target, f.entry, f.rip_relative, hook_update_dynamic as *const () as usize, &ORIG_UPDATE_DYNAMIC)
        } {
            tracing::warn!("rain fix: the weather update was not hooked: {e}; left out");
            return;
        }
    }
    let _ = SITE.set(site);
    let (scale, most) = fx_tuning();
    tracing::info!(own_hook = !weather_hooked, scale, most, "rain fix: armed");
    println!("weather        rain fix on (wet weathers rain)");
}

#[cfg(test)]
mod tests {
    use super::{asked, rainy_base};

    #[test]
    fn follows_the_weather_fix_unless_asked() {
        assert_eq!(asked(None), None);
        assert_eq!(asked(Some("1")), Some(true));
        assert_eq!(asked(Some(" on ")), Some(true));
        assert_eq!(asked(Some("0")), Some(false));
        assert_eq!(asked(Some("")), Some(false));
    }

    #[test]
    fn every_wet_kind_has_a_rainy_base_type() {
        for kind in [0x54A6_9840, 0x7D71_0BF6, 0xE726_79D5, 0x995C_7F44, 0x7C1C_4A13, 0x6515_D1FA, 0xB677_829F, 0x606D_FA69] {
            assert!(rainy_base(kind).is_some_and(|b| (7..=12).contains(&b) && b != 9), "{kind:#x}");
        }
        assert_eq!(rainy_base(0x614A_1F91), None); // Sunny
    }
}
