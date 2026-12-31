//! Adapted from VODKA v0.8.0 / larp-more-better v0.7.0, GPL-3.0-or-later.
//!
//! RT Ultra: native tuning and correctness guards for the title's ray-traced reflections,
//! global illumination, and local shadows (RT Ultra quality preset overrides, GPL-3.0-or-later,
//! verified against retail build b99f876b).
//!
//! Three independent layers:
//! - **Always-on Q3 guards (bug fixes, never disabled):** patches the 5 degenerate `[1, 1, 1, 1]`
//!   roughness/remap vectors (`1 / (e1 - e0) = NaN`), keeps `+0x6B4DF58` (`SR_UPSCALE`) synchronized
//!   with active GI tier (eliminates the 8x8 blue/purple dot grid on cars/metal), and clears
//!   aliased tile-list pointers before `SR_DESTROY` (`+0x358D170`) to prevent double-free crashes.
//! - **Experimental RT (`LARP_RT_EXPERIMENTAL=default|on|off`):** strictly opt-in; off when unset
//!   or `default`/`auto` (always-on Q3/NaN/SR_DESTROY guards remain active); only `on`/`1`/`true`
//!   enables Q2+/Q3 experimental RT. Both tiers keep a 16-wide probe atlas unless
//!   `LARP_RT_PROBE_ATLAS_32=1` explicitly opts into the risk of blown-out mirrors.
//! - **Live denoiser preset (`LARP_RT_ULTRA=auto|crisp|max|raw|rr|off`):** off when unset (always-on
//!   Q3/SR_DESTROY crash guards remain active).
//!
//! From Tequila (`crates/larp-hle/src/rtultra.rs`). What is different here:
//! - The three Q3 remap ranges and the limit of the probes' spacing are `small.rs`'s
//!   (`reflections`, `probes`). The guard here only rewrites a vector that is still
//!   degenerate ([`degenerate`]), so the two compose: the two Q3 roughness rows and the six
//!   live roughness/remap vectors the title copies at every SR reset are covered here.
//! - With Ray Reconstruction the renderer has the title's own reflection filters off
//!   (`render::rr`, `filters_off`), and then their numbers are left alone ([`filters_off`]).
//! - The second reflection tile list gets its own objects back before every setup and before
//!   `SR_DESTROY` ([`with_own_tiles`], from VK v0.9.2, GPL-3.0-or-later), so global illumination
//!   that leaves Ultra does not leave both lists on one buffer. `LARP_RT_OWN_TILES=0` turns it off.
//! - `LARP_RR_DENOISER` is not here: it needs to know picture by picture whether Ray
//!   Reconstruction made it. The log says so if it is set.

use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::{Acquire, Relaxed}};
use std::time::{Duration, Instant};

// Retail build ray-tracing quality table (stride 0x100): High (Q2) and Ultra (Q3) rows.
const Q2: usize = 0x06B4_D960;
const Q3: usize = 0x06B4_DA60;
const PROBE_ATLAS: usize = 0xF0;
const Q3_PROBE_SPACING: usize = Q3;
const Q3_PROBE_MULT: usize = Q3 + 0x04;
const Q3_PROBE_SCALE: usize = Q3 + 0x0C;
const Q3_CAPS: [usize; 3] = [Q3 + 0x2C, Q3 + 0x30, Q3 + 0x38];
const Q3_ROUGH: [usize; 2] = [Q3 + 0x60, Q3 + 0x70];
const Q3_REMAP: [usize; 3] = [Q3 + 0x80, Q3 + 0x90, Q3 + 0xA0];
const LIVE_ROUGH: [usize; 3] = [0x06B4_DF70, 0x06B4_DF80, 0x06B4_DF90];
const LIVE_REMAP: [usize; 3] = [0x0876_E160, 0x0876_E170, 0x0876_E180];
const GI_TIER: usize = 0x06B4_DEF4;
const SR_UPSCALE: usize = 0x06B4_DF58;
const PROBE_CLAMP: usize = 0x06B4_DC88;
// The four GI quality rows (Low, Medium, High, Ultra = Q3; stride 0x100, the table
// `apps/larp/src/gi_ultra.rs` repairs). Each row's +0x00 is its Screen Probes spacing.
const GI_ROWS: usize = Q3 - 3 * 0x100;
const GI_ROW: usize = 0x100;
// 250 ms worker ticks a spacing mismatch must last before it is reported (2 s), so a
// renderer reset caught between the tier write and the Screen Probes reset never counts.
const SPACING_STRIKES: u32 = 8;
// The reflections' two tile lists: buffers and views, one slot for each of the three kinds of
// surface. B is the first list (tiles by half-size texel), A the second (by pixel). Traced at the
// screen's size (GI Ultra) one list is enough, and the title puts B's objects into A's slots.
const TILE_BUF_A: usize = 0x0876_E640;
const TILE_VIEW_A: usize = 0x0876_E660;
const TILE_BUF_B: usize = 0x0876_E680;
const TILE_VIEW_B: usize = 0x0876_E6A0;
const SR_RESET: usize = 0x01EE_A9E0;
const SR_RESET_ENTRY: [u8; 7] = [0x55, 0x41, 0x57, 0x41, 0x56, 0x41, 0x55];
const SR_DESTROY: usize = 0x0358_D170;
const SR_DESTROY_ENTRY: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28,
];
// Stochastic reflections.
const SR_MIN_ALPHA2: usize = 0x06B4_DF00;
const SR_CAP1: usize = 0x06B4_DF18;
const SR_CAP2: usize = 0x06B4_DF1C;
const SR_DENOISE: usize = 0x06B4_DF28;
const SR_MIN_BLEND: usize = 0x06B4_DF40;
const SR_RAMP: usize = 0x06B4_DF48;
const SR_TRACE4: usize = 0x06B4_E010;
const SR_SPATIAL: usize = 0x06B4_E030;
// RT global illumination.
const GI_SCREEN_WEIGHT: usize = 0x06B4_DC94;
const GI_SCREEN_HYST: usize = 0x06B4_DC98;
const GI_HYST1: usize = 0x06B4_DD94;
const GI_HYST2: usize = 0x06B4_DD9C;
const GI_ITERS: usize = 0x06B4_DE20;
const GI_BATCH: usize = 0x06B4_DE24;
const GI_HYST3: usize = 0x06B4_DE28;
// RT local shadows.
const LS_BLEND: usize = 0x06B5_31DC;
const LS_BASE1: usize = 0x06B5_321C;
const LS_BASE2: usize = 0x06B5_3224;

const STOCK_MIN_ALPHA2: [f32; 2] = [0.025, 0.05];
const STOCK_TRACE4: [f32; 4] = [75.0, 150.0, 75.0, 75.0];
const STOCK_LS: [f32; 3] = [1.0, 0.25, 0.75];
const SAFE_ROUGH: [f32; 4] = [1.0, 2.0, 1.0, 1.0];
const SAFE_REMAP: [f32; 4] = [0.0, 0.25, 0.0, 0.0];

#[cfg(test)]
const NVIDIA_VENDOR_ID: u32 = 0x10DE;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Tune {
    denoise: bool,
    spatial: i32,
    cap: i32,
    ramp: f32,
    min_blend: f32,
    min_alpha_scale: f32,
    trace_scale: f32,
    screen_hyst: f32,
    screen_weight: f32,
    hyst: [f32; 3],
    iters: i32,
    batch: u32,
    ls: [f32; 3],
}

/// 2.0 default: 2-pass reflection denoiser, 1.5x trace distance, faster GI response.
const CRISP: Tune = Tune {
    denoise: true,
    spatial: 2,
    cap: 2,
    ramp: 3.0,
    min_blend: 0.15,
    min_alpha_scale: 2.0,
    trace_scale: 1.5,
    screen_hyst: 0.94,
    screen_weight: 5.0,
    hyst: [0.94, 0.90, 0.90],
    iters: 1,
    batch: 12,
    ls: STOCK_LS,
};

/// 1.x aggressive tuning preset.
const MAX: Tune = Tune {
    denoise: true,
    spatial: 1,
    cap: 1,
    ramp: 2.0,
    min_blend: 0.25,
    min_alpha_scale: 3.0,
    trace_scale: 3.0,
    screen_hyst: 0.86,
    screen_weight: 3.5,
    hyst: [0.90, 0.82, 0.85],
    iters: 3,
    batch: 24,
    ls: [0.88, 0.35, 0.82],
};

/// 2.0 raw bypass: reflection denoisers disabled, 1 sample straight to upscaler/RR.
const RAW: Tune = Tune {
    denoise: false,
    spatial: 0,
    cap: 1,
    ramp: 1.5,
    min_blend: 0.30,
    min_alpha_scale: 4.0,
    trace_scale: 1.5,
    screen_hyst: 0.94,
    screen_weight: 5.0,
    hyst: [0.94, 0.90, 0.90],
    iters: 1,
    batch: 12,
    ls: STOCK_LS,
};

const NAMES: [&str; 5] = ["off", "crisp", "max", "raw", "auto"];

/// Parses `LARP_RT_ULTRA`: 0 off/stock/keep (default when unset), 1 crisp, 2 max, 3 raw/rr, 4 auto (Crisp).
fn parse_mode(value: Option<&str>) -> u32 {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        None | Some("") | Some("off" | "0" | "false" | "stock" | "keep") => 0,
        Some("auto") => 4,
        Some("crisp") => 1,
        Some("max") => 2,
        Some("raw" | "rr") => 3,
        Some(other) => {
            tracing::warn!("LARP_RT_ULTRA={other}: expected auto, crisp, max, raw, rr, stock, keep, or off; leaving off");
            0
        }
    }
}

fn mode() -> u32 {
    static MODE: OnceLock<u32> = OnceLock::new();
    *MODE.get_or_init(|| parse_mode(std::env::var("LARP_RT_ULTRA").ok().as_deref()))
}

fn q3_probes() -> (i32, i32, f32) {
    static P: OnceLock<(i32, i32, f32)> = OnceLock::new();
    *P.get_or_init(|| match std::env::var("LARP_RT_Q3_PROBES").as_deref().map(str::trim) {
        Ok("16") => (16, 2, 2.0),
        Ok("8") => (8, 1, 4.0),
        Ok("" | "32") | Err(_) => (32, 4, 2.0),
        Ok(other) => {
            tracing::warn!("LARP_RT_Q3_PROBES={other}: expected 32, 16, or 8; defaulting to 32");
            (32, 4, 2.0)
        }
    })
}

/// Resolves `LARP_RT_EXPERIMENTAL` (`off` | `default` | `on`; strictly opt-in).
/// Only explicit `1`/`on`/`true` enables Q2+/Q3 experimental RT; unset, `default`,
/// and `auto` all keep experimental RT off while Layer 1 Q3/NaN/SR_DESTROY guards stay active.
fn experimental_for(env: Option<&str>, _adapter: Option<(u32, u64)>) -> bool {
    match env.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        None | Some("") | Some("0" | "off" | "false" | "default" | "auto") => false,
        Some("1" | "on" | "true") => true,
        Some(other) => {
            tracing::warn!("LARP_RT_EXPERIMENTAL={other}: expected on, off, or default; leaving off");
            false
        }
    }
}

fn experimental_asked() -> bool {
    experimental_for(std::env::var("LARP_RT_EXPERIMENTAL").ok().as_deref(), None)
}

static EXPERIMENTAL: AtomicBool = AtomicBool::new(false);
static Q3_READY: AtomicBool = AtomicBool::new(false);
static UPSCALE_OK: AtomicBool = AtomicBool::new(false);
static ULTRA_ATLAS: AtomicBool = AtomicBool::new(false);

/// Whether experimental ray tracing (Q2+) is active. (For the settings.)
#[allow(dead_code)]
pub(crate) fn experimental() -> bool {
    EXPERIMENTAL.load(Relaxed)
}

/// Whether global illumination Ultra runs as full-res Q3 (otherwise clamped to High). (For the settings.)
#[allow(dead_code)]
pub(crate) fn q3_ready() -> bool {
    Q3_READY.load(Relaxed)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct DenoiserGlobals {
    denoise: u8,
    spatial: i32,
    cap1: i32,
    cap2: i32,
    ramp: f32,
    min_blend: f32,
    min_alpha2: [f32; 2],
    trace4: [f32; 4],
    screen_hyst: f32,
    screen_weight: f32,
    hyst: [f32; 3],
    iters: i32,
    batch: u32,
    ls: [f32; 3],
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static TUNING: AtomicBool = AtomicBool::new(false);
static WROTE: AtomicU32 = AtomicU32::new(0);
static LIVE_FIXES: AtomicU32 = AtomicU32::new(0);
static DOUBLE_FREES: AtomicU32 = AtomicU32::new(0);
static SPACING_DRIFT: AtomicU32 = AtomicU32::new(0);
static SPACING_SAID: AtomicBool = AtomicBool::new(false);

fn at<T: Copy>(base: usize, rva: usize) -> *mut T {
    (base + rva) as *mut T
}

/// # Safety
/// `base` is the mapped title image and `rva` points to writable data of type `T`.
unsafe fn read<T: Copy>(base: usize, rva: usize) -> T {
    unsafe { at::<T>(base, rva).read_volatile() }
}

/// # Safety
/// As [`read`].
unsafe fn write<T: Copy + PartialEq>(base: usize, rva: usize, v: T) {
    unsafe {
        if at::<T>(base, rva).read_volatile() != v {
            at::<T>(base, rva).write_volatile(v);
        }
    }
}

fn degenerate(v: [f32; 4]) -> bool {
    (v[1] - v[0]).abs() < 1e-4 && v[0] > 0.5
}

unsafe fn stock_mismatches(base: usize) -> Vec<&'static str> {
    let mut bad = Vec::new();
    let f = |rva| unsafe { read::<f32>(base, rva) };
    let i = |rva| unsafe { read::<i32>(base, rva) };
    let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
    if i(Q2 + 0x40) != 24 { bad.push("Q2 SSR steps") }
    if i(Q2 + PROBE_ATLAS) != 16 { bad.push("Q2 probe atlas") }
    if !near(f(Q2 + 0x70), 0.5) || !near(f(Q2 + 0x74), 0.75) { bad.push("Q2 roughness") }
    if !near(f(SR_RAMP), 8.0) { bad.push("SR ramp") }
    if !near(f(SR_MIN_BLEND), 0.05) { bad.push("SR min blend") }
    if !near(f(SR_MIN_ALPHA2), 0.025) || !near(f(SR_MIN_ALPHA2 + 4), 0.05) { bad.push("SR min alpha") }
    if !near(f(SR_TRACE4), 75.0) || !near(f(SR_TRACE4 + 4), 150.0) { bad.push("SR trace distance") }
    if !near(f(GI_SCREEN_HYST), 0.995) || !near(f(GI_SCREEN_WEIGHT), 8.0) { bad.push("screen probes") }
    if !near(f(GI_HYST1), 0.995) || !near(f(GI_HYST2), 0.95) || !near(f(GI_HYST3), 0.95) { bad.push("radiance cache") }
    if i(GI_ITERS) != 1 || i(GI_BATCH) != 8 { bad.push("radiance cache rate") }
    if !near(f(LS_BLEND), 1.0) || !near(f(LS_BASE1), 0.25) || !near(f(LS_BASE2), 0.75) { bad.push("local shadows") }
    bad
}

unsafe fn q3_mismatches(base: usize) -> Vec<&'static str> {
    let mut bad = Vec::new();
    let i = |rva| unsafe { read::<i32>(base, rva) };
    if i(Q3_PROBE_SPACING) != 8
        || i(Q3_PROBE_MULT) != 1
        || (unsafe { read::<f32>(base, Q3_PROBE_SCALE) } - 4.0).abs() > 1e-4
    {
        bad.push("Q3 screen probes");
    }
    if Q3_CAPS.iter().any(|&c| i(c) != 16) {
        bad.push("Q3 reflection passes");
    }
    if i(Q3 + PROBE_ATLAS) != 32 {
        bad.push("Q3 probe atlas");
    }
    if i(PROBE_CLAMP) != 32 {
        bad.push("probe spacing clamp");
    }
    bad
}

unsafe fn guard_q3(base: usize) -> u32 {
    let mut n = 0;
    unsafe {
        for (rvas, safe) in [
            (&Q3_ROUGH[..], SAFE_ROUGH),
            (&Q3_REMAP[..], SAFE_REMAP),
            (&LIVE_ROUGH[..], SAFE_ROUGH),
            (&LIVE_REMAP[..], SAFE_REMAP),
        ] {
            for &rva in rvas {
                if degenerate(read(base, rva)) {
                    write(base, rva, safe);
                    n += 1;
                }
            }
        }
    }
    n
}

/// Whether the live Screen Probes spacing differs from the running GI tier's row.
/// With the latch patched the reset copies the row unconditionally, so a lasting
/// difference means probe state the tier did not allocate (the moving-light symptom).
fn spacing_drifted(row: i32, live: i32) -> bool {
    row > 0 && live > 0 && live != row
}

/// The running tier, its row spacing and the live spacing, where they differ.
unsafe fn probe_spacing_drift(base: usize) -> Option<(i32, i32, i32)> {
    unsafe {
        let tier: i32 = read(base, GI_TIER);
        let index = usize::try_from(tier).ok().filter(|&t| t <= 3)?;
        let row: i32 = read(base, GI_ROWS + index * GI_ROW);
        let live: i32 = read(base, PROBE_CLAMP);
        spacing_drifted(row, live).then_some((tier, row, live))
    }
}

/// Counts consecutive drifting ticks; true once, when the drift has lasted
/// [`SPACING_STRIKES`] ticks. A matching tick clears the count.
fn spacing_strike(drifting: bool, strikes: &AtomicU32, said: &AtomicBool) -> bool {
    if !drifting {
        strikes.store(0, Relaxed);
        return false;
    }
    strikes.fetch_add(1, Relaxed) + 1 >= SPACING_STRIKES && !said.swap(true, Relaxed)
}

/// The title's two stores of its reflection filters' switches, and how each begins while it is the title's own.
const FILTERS: [(usize, u8); 2] = [(0x015E_B674, 0x0F), (0x01EE_D726, 0x8B)];

/// Whether the renderer has turned those filters off for Ray Reconstruction (after this is installed, before the title runs).
///
/// # Safety
/// As [`read`].
unsafe fn filters_off(base: usize) -> bool {
    // SAFETY: by contract; code, which is only read.
    base == BASE.load(Relaxed) && FILTERS.iter().any(|&(rva, own)| unsafe { read::<u8>(base, rva) } != own)
}

/// Whether the running tier traces its reflections on half the grid, so that they have to be made larger. Full-detail
/// reflections take the half grid from the tiers below Ultra: enlarged all the same, they break apart.
///
/// # Safety
/// As [`read`].
unsafe fn half_grid_traced(base: usize) -> bool {
    let tier: i32 = unsafe { read(base, GI_TIER) };
    match usize::try_from(tier) {
        // SAFETY: a row of the title's own table.
        Ok(row @ 0..=3) => unsafe { read::<[u8; 12]>(base, GI_ROWS + row * GI_ROW + HALF_GRID) != [0; 12] },
        _ => true,
    }
}

unsafe fn sync_upscale(base: usize) {
    // SAFETY: by contract.
    if unsafe { filters_off(base) } {
        return;
    }
    if UPSCALE_OK.load(Relaxed) {
        unsafe {
            write(base, SR_UPSCALE, u8::from(half_grid_traced(base)));
        }
    }
}

/// Opt-in override (`LARP_RT_PROBE_ATLAS_32=1`) for raising the radiance cache
/// probe atlas from stock 16 to 32. Off by default because 32 breaks interior
/// mirror reflections (render phase 43 neon pink/blue blowout).
fn parse_probe_atlas_32(raw: Option<&str>) -> bool {
    raw.map(str::trim)
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("true"))
}

fn probe_atlas_32_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| parse_probe_atlas_32(std::env::var("LARP_RT_PROBE_ATLAS_32").ok().as_deref()))
}

unsafe fn write_q2_row(base: usize, atlas_32: bool) {
    unsafe {
        write(base, Q2 + 0x40, 32i32);
        if atlas_32 {
            write(base, Q2 + PROBE_ATLAS, 32i32);
        }
    }
}

/// `LARP_RT_GI_ULTRA=1` unlocks GI Ultra; read as the settings clamp reads it.
fn parse_gi_ultra(raw: Option<&str>) -> bool {
    raw.is_some_and(|v| v.trim() == "1")
}

/// Narrows the Ultra row's probe atlas from retail 32 to 16, which keeps interior mirrors
/// intact. Only GI Ultra reads this row. Any other value is left alone.
unsafe fn narrow_q3_atlas(base: usize, atlas_32: bool) {
    unsafe {
        if !atlas_32 && read::<i32>(base, Q3 + PROBE_ATLAS) == 32 {
            write(base, Q3 + PROBE_ATLAS, 16i32);
        }
    }
}

/// Keeps the narrow atlas for GI Ultra without experimental RT. SR reset applies it again.
/// `q3_check_follows`: experimental RT still has to see retail's 32, so leave the write to later.
unsafe fn arm_ultra_atlas(base: usize, gi_ultra: bool, q3_check_follows: bool, atlas_32: bool) {
    ULTRA_ATLAS.store(gi_ultra, Relaxed);
    if gi_ultra && !q3_check_follows {
        unsafe { narrow_q3_atlas(base, atlas_32) };
    }
}

// The fallback thread can change reflection passes as RR comes and goes.
// Only the title's Screen Probes reset should commit live probe spacing.
unsafe fn write_q3_caps(base: usize) {
    let (cap, passes) = if denoise_active_now() { (2, 2) } else { (1, 0) };
    unsafe {
        write(base, Q3_CAPS[0], cap);
        write(base, Q3_CAPS[1], cap);
        write(base, Q3_CAPS[2], passes);
    }
}

unsafe fn write_q3_row(base: usize) {
    let (spacing, mult, scale) = q3_probes();
    unsafe {
        write_q3_caps(base);
        write(base, Q3_PROBE_SPACING, spacing);
        write(base, Q3_PROBE_MULT, mult);
        write(base, Q3_PROBE_SCALE, scale);
        // Retail Q3 starts at 32. Restore the mirror-safe width on every SR reset.
        if !probe_atlas_32_enabled() {
            write(base, Q3 + PROBE_ATLAS, 16i32);
        }
    }
}

unsafe extern "C" fn on_sr_reset(_regs: *mut larp_loader::callhook::Regs) {
    // SAFETY: called at the entry of the title's setup, with `BASE` set.
    unsafe { before_sr_reset(BASE.load(Relaxed)) };
}

unsafe fn before_sr_reset(base: usize) {
    unsafe {
        guard_q3(base);
        if Q3_READY.load(Relaxed) {
            write_q3_row(base);
        } else if ULTRA_ATLAS.load(Relaxed) {
            narrow_q3_atlas(base, probe_atlas_32_enabled());
        }
        sync_upscale(base);
    }
}

const TILE_KINDS: usize = 3;
type TileSlots = [AtomicUsize; TILE_KINDS];
/// The first list's slots, the second's, and the second's own objects while its slots hold the first's.
type TileLists<'a> = [(&'a TileSlots, &'a TileSlots, &'a TileSlots); 2];

/// The second list's own buffers and views while the title shares the first list's.
static OWN_TILES: [TileSlots; 2] = [const { [const { AtomicUsize::new(0) }; TILE_KINDS] }; 2];
/// The title's setup of its reflections as it was.
static SR_SETUP: AtomicUsize = AtomicUsize::new(0);

/// # Safety
/// `base` is the mapped title image.
unsafe fn tile_lists(base: usize) -> TileLists<'static> {
    // SAFETY: aligned pointer slots in the title's data, `TILE_KINDS` of each.
    let slots = |rva: usize| unsafe { &*((base + rva) as *const TileSlots) };
    [
        (slots(TILE_BUF_B), slots(TILE_BUF_A), &OWN_TILES[0]),
        (slots(TILE_VIEW_B), slots(TILE_VIEW_A), &OWN_TILES[1]),
    ]
}

fn tiles<'a>(lists: &TileLists<'a>) -> impl Iterator<Item = (&'a AtomicUsize, &'a AtomicUsize, &'a AtomicUsize)> {
    lists.iter().flat_map(|&(first, second, own)| first.iter().zip(second).zip(own).map(|((a, b), own)| (a, b, own)))
}

fn shared(first: &AtomicUsize, second: &AtomicUsize) -> bool {
    let object = second.load(Relaxed);
    object != 0 && object == first.load(Relaxed)
}

/// Gives the second list's slots that hold the first's objects their own back, or nothing if
/// there never were any. How many slots were shared.
fn separate_tiles(lists: &TileLists) -> usize {
    let mut n = 0;
    for (first, second, own) in tiles(lists) {
        if shared(first, second) {
            second.store(own.swap(0, Relaxed), Relaxed);
            n += 1;
        }
    }
    n
}

/// Runs the title's `setup` of the reflections with the two lists separated. The title makes
/// each list from the object its slot holds: a second list that still shared the first's would
/// be made from it too, and below Ultra, where both are in use, the passes would read each
/// other's tiles. An object of its own that `setup` replaces by the first list's is kept for the
/// next time. How many slots were shared. (VK v0.9.2 `apps/larp/src/hooks.rs`, GPL-3.0-or-later.)
fn with_own_tiles(lists: &TileLists, setup: impl FnOnce()) -> usize {
    let n = separate_tiles(lists);
    let mut before = [0; 2 * TILE_KINDS];
    for (was, (_, second, _)) in before.iter_mut().zip(tiles(lists)) {
        *was = second.load(Relaxed);
    }
    setup();
    for (was, (first, second, own)) in before.into_iter().zip(tiles(lists)) {
        if was != 0 && shared(first, second) {
            own.store(was, Relaxed);
        }
    }
    n
}

/// In place of the title's setup of the reflections (its frame reset's, and once at its start).
extern "system" fn sr_setup(reset: *const c_void) {
    let base = BASE.load(Relaxed);
    // SAFETY: `larp_loader::detour` stored the function as it was before this could be called.
    let original: extern "system" fn(*const c_void) = unsafe { std::mem::transmute(SR_SETUP.load(Acquire)) };
    // SAFETY: the title's image; nothing is drawn while its setup, which writes the slots itself, runs.
    let n = unsafe {
        before_sr_reset(base);
        with_own_tiles(&tile_lists(base), || original(reset))
    };
    if n > 0 {
        tracing::info!(slots = n, "RT Ultra: gave the second reflection tile list its own objects back before the setup");
    }
}

unsafe extern "C" fn on_sr_destroy(_regs: *mut larp_loader::callhook::Regs) {
    // The second list's own objects go back into its slots, so that the title releases each object
    // once. (With LARP_RT_OWN_TILES=0 none were kept, and the shared slots are only cleared.)
    // SAFETY: as in `sr_setup`.
    let cleared = separate_tiles(&unsafe { tile_lists(BASE.load(Relaxed)) });
    if cleared > 0 && DOUBLE_FREES.fetch_add(1, Relaxed) < 4 {
        tracing::info!(
            cleared,
            "RT Ultra: separated aliased reflection tile pointers before SR_DESTROY to prevent double-free"
        );
    }
}

/// Installs always-on Q3 guards, SR_RESET/SR_DESTROY hooks, and optional Experimental RT / live preset.
pub(super) fn install(base: usize) {
    BASE.store(base, Relaxed);
    let guarded = unsafe { guard_q3(base) };
    let upscale = unsafe { read::<u8>(base, SR_UPSCALE) };
    UPSCALE_OK.store(upscale == 1, Relaxed);
    if upscale != 1 {
        tracing::warn!(upscale, "RT Ultra: SR_UPSCALE is not retail 1; leaving upscale switch alone");
    }
    // SAFETY: the title's own code of this build, before it runs; both check the bytes at the entry.
    let reset = unsafe {
        if super::enabled("LARP_RT_OWN_TILES") {
            larp_loader::detour(base + SR_RESET, &SR_RESET_ENTRY, &[], sr_setup as *const () as usize, &SR_SETUP).map_err(|e| e.to_string())
        } else {
            larp_loader::callhook::hook_entry(base + SR_RESET, &SR_RESET_ENTRY, on_sr_reset).map_err(|e| e.to_string())
        }
    };
    let destroy = unsafe { larp_loader::callhook::hook_entry(base + SR_DESTROY, &SR_DESTROY_ENTRY, on_sr_destroy) };
    if let Err(e) = &reset {
        tracing::warn!("RT Ultra: SR_RESET hook not placed ({e}); guards apply per-frame only, and reflections can break into squares after GI leaves Ultra");
    }
    if let Err(e) = &destroy {
        tracing::warn!("RT Ultra: SR_DESTROY hook not placed ({e}); GI Ultra stays held at High");
    }
    let m = mode();
    if std::env::var("LARP_RR_DENOISER").is_ok_and(|v| !v.trim().is_empty()) {
        tracing::warn!("RT Ultra: LARP_RR_DENOISER does nothing in this version");
    }
    let q2plus = experimental_asked();
    let gi_ultra = parse_gi_ultra(std::env::var("LARP_RT_GI_ULTRA").ok().as_deref());
    // SAFETY: the title's table, before it runs.
    unsafe { arm_ultra_atlas(base, gi_ultra, q2plus && reset.is_ok(), probe_atlas_32_enabled()) };
    if m == 0 && !q2plus {
        tracing::info!(guarded, "RT Ultra: always-on Q3 guards active; experimental RT and live denoiser preset off");
        return;
    }
    let bad = unsafe { stock_mismatches(base) };
    if !bad.is_empty() {
        tracing::warn!("RT Ultra: stock globals mismatch ({}); leaving tuning off", bad.join(", "));
        return;
    }
    if q2plus {
        let atlas_32 = probe_atlas_32_enabled();
        if atlas_32 {
            tracing::warn!(
                "RT Ultra: 32-wide probe atlas can blow out interior mirrors pink or blue. Set LARP_RT_PROBE_ATLAS_32=0 to keep the stock 16."
            );
        }
        unsafe { write_q2_row(base, atlas_32) };
        EXPERIMENTAL.store(true, Relaxed);
        let q3_bad = unsafe { q3_mismatches(base) };
        if !q3_bad.is_empty() {
            tracing::warn!("RT Ultra: full-res Q3 mismatch ({}); Q2+ active only", q3_bad.join(", "));
        } else if reset.is_ok() && destroy.is_ok() && UPSCALE_OK.load(Relaxed) {
            unsafe { write_q3_row(base) };
            Q3_READY.store(true, Relaxed);
        }
        let (spacing, ..) = q3_probes();
        tracing::info!(
            guarded,
            full_res_q3 = q3_ready(),
            q3_probes = spacing,
            probe_atlas = if atlas_32 { 32 } else { 16 },
            "RT Ultra: experimental RT enabled (Q2+ 32 SSR steps)"
        );
    }
    if m != 0 {
        TUNING.store(true, Relaxed);
        tracing::info!(preset = NAMES[m as usize], "RT Ultra: live denoiser preset enabled (LARP_RT_ULTRA)");
    }
}

/// A level's three switches for the half grid, one for each kind of surface: from VK v0.9.2 (`apps/larp/src/gi_ultra.rs`, GPL-3.0-or-later), found by
/// Beer. Only the finest quality has none of them.
const HALF_GRID: usize = 0x20;
const HALF: [u8; 12] = [1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0];
const WHOLE: [u8; 12] = [0; 12];

/// The places in the table of qualities to write [`WHOLE`] over [`HALF`]: the levels below the finest that have the half grid. None if a level is
/// neither as it was nor as Max Ray Tracing (`render::raw_title`) leaves it.
fn half_grids(table: &[u8]) -> Option<Vec<usize>> {
    let grid = |level: usize| table.get(level * GI_ROW + HALF_GRID..)?.get(..HALF.len());
    if grid(3)? != WHOLE {
        return None;
    }
    let mut places = Vec::new();
    for level in 0..3 {
        match grid(level)? {
            has if has == HALF => places.push(level * GI_ROW + HALF_GRID),
            has if has == WHOLE => {}
            _ => return None,
        }
    }
    Some(places)
}

/// Reflections are traced on the whole grid at every quality, if the player asks (`full_reflections`, `LARP_FULL_REFLECTIONS`).
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet; the settings are loaded.
pub(super) unsafe fn full_reflections(base: usize) {
    if crate::settings::wanted(larp_game::settings::Target::FullReflections) == Some(1.0) {
        // SAFETY: by contract.
        unsafe { trace_whole_grid(base) };
    }
}

/// # Safety
/// As [`full_reflections`].
pub(super) unsafe fn trace_whole_grid(base: usize) {
    let start = base + GI_ROWS;
    // SAFETY: the engine's own table, which nobody reads or writes yet.
    let places = half_grids(unsafe { std::slice::from_raw_parts(start as *const u8, 4 * GI_ROW) });
    let Some(places) = places else {
        tracing::warn!("reflections: unrecognized quality table, left as it is");
        return;
    };
    // (One level alone may change: each is whole by itself.)
    // SAFETY: as above; the bytes are compared.
    match places.iter().try_for_each(|at| unsafe { larp_loader::patch(start + at, &HALF, &WHOLE) }) {
        Ok(()) => tracing::info!("reflections: full detail at every quality level"),
        Err(e) => tracing::warn!("reflections: full detail not set at every level: {e}"),
    }
}

fn tune_for_mode(m: u32) -> (u32, Tune) {
    match m {
        2 => (2, MAX),
        3 => (3, RAW),
        _ => (1, CRISP),
    }
}

fn denoise_active_now() -> bool {
    // A reset must use the preset applied to the globals, even during SR fallback.
    // (And Max Ray Tracing leaves the passes that smooth out.)
    mode() != 3 && WROTE.load(Relaxed) != 3 && !crate::render::raw::armed()
}

#[cfg(test)]
unsafe fn read_stock_globals(base: usize) -> DenoiserGlobals {
    unsafe {
        DenoiserGlobals {
            denoise: read(base, SR_DENOISE),
            spatial: read(base, SR_SPATIAL),
            cap1: read(base, SR_CAP1),
            cap2: read(base, SR_CAP2),
            ramp: read(base, SR_RAMP),
            min_blend: read(base, SR_MIN_BLEND),
            min_alpha2: read(base, SR_MIN_ALPHA2),
            trace4: read(base, SR_TRACE4),
            screen_hyst: read(base, GI_SCREEN_HYST),
            screen_weight: read(base, GI_SCREEN_WEIGHT),
            hyst: [read(base, GI_HYST1), read(base, GI_HYST2), read(base, GI_HYST3)],
            iters: read(base, GI_ITERS),
            batch: read(base, GI_BATCH),
            ls: [read(base, LS_BLEND), read(base, LS_BASE1), read(base, LS_BASE2)],
        }
    }
}

unsafe fn apply_tune(base: usize, t: Tune) {
    let globals = DenoiserGlobals {
        denoise: u8::from(t.denoise),
        spatial: if t.denoise { t.spatial } else { 0 },
        cap1: t.cap,
        cap2: t.cap,
        ramp: t.ramp,
        min_blend: t.min_blend,
        min_alpha2: STOCK_MIN_ALPHA2.map(|a| (a * t.min_alpha_scale).clamp(0.005, 0.5)),
        trace4: STOCK_TRACE4.map(|d| (d * t.trace_scale).clamp(50.0, 600.0)),
        screen_hyst: t.screen_hyst,
        screen_weight: t.screen_weight,
        hyst: t.hyst,
        iters: t.iters,
        batch: t.batch,
        ls: t.ls,
    };
    unsafe { write_globals(base, &globals) };
}

// Applying a preset and restoring the snapshot must cover exactly the same addresses.
unsafe fn write_globals(base: usize, s: &DenoiserGlobals) {
    unsafe {
        write(base, SR_DENOISE, s.denoise);
        // (Ray Reconstruction holds the spatial filter off.)
        if !filters_off(base) {
            write(base, SR_SPATIAL, s.spatial);
        }
        write(base, SR_CAP1, s.cap1);
        write(base, SR_CAP2, s.cap2);
        write(base, SR_RAMP, s.ramp);
        write(base, SR_MIN_BLEND, s.min_blend);
        write(base, SR_MIN_ALPHA2, s.min_alpha2);
        write(base, SR_TRACE4, s.trace4);
        write(base, GI_SCREEN_HYST, s.screen_hyst);
        write(base, GI_SCREEN_WEIGHT, s.screen_weight);
        write(base, GI_HYST1, s.hyst[0]);
        write(base, GI_HYST2, s.hyst[1]);
        write(base, GI_HYST3, s.hyst[2]);
        write(base, GI_ITERS, s.iters);
        write(base, GI_BATCH, s.batch);
        write(base, LS_BLEND, s.ls[0]);
        write(base, LS_BASE1, s.ls[1]);
        write(base, LS_BASE2, s.ls[2]);
    }
}

/// RT guard and live denoiser update, every 250 ms while the title shows frames.
pub(super) fn frame() {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let base = BASE.load(Relaxed);
    if base == 0 {
        return;
    }
    let Ok(mut last) = LAST.try_lock() else { return };
    if last.is_some_and(|at| at.elapsed() < Duration::from_millis(250)) {
        return;
    }
    *last = Some(Instant::now());
    unsafe {
        let n = guard_q3(base);
        if n > 0 && LIVE_FIXES.fetch_add(1, Relaxed) < 4 {
            tracing::info!(n, "RT Ultra: patched degenerate ultra reflection vector to finite range");
        }
        sync_upscale(base);
        let drift = probe_spacing_drift(base);
        if spacing_strike(drift.is_some(), &SPACING_DRIFT, &SPACING_SAID)
            && let Some((tier, row, live)) = drift
        {
            tracing::warn!(
                tier,
                row,
                live,
                "RT Ultra: Screen Probes spacing differs from the GI tier's row; GI probes can crawl as moving light on foliage at night until the next start"
            );
        }
    }
    if !TUNING.load(Relaxed) {
        return;
    }
    let (which, t) = tune_for_mode(mode());
    // SAFETY: as above.
    unsafe { apply_tune(base, t) };
    if WROTE.swap(which, Relaxed) != which {
        if Q3_READY.load(Relaxed) {
            // SAFETY: as above.
            unsafe { write_q3_caps(base) };
        }
        tracing::info!(preset = preset_log_name(which), "RT Ultra: live denoiser preset applied");
    }
}

fn preset_log_name(which: u32) -> &'static str {
    ["off", "crisp", "max", "raw (reflection denoisers off)", "auto (crisp)"]
        .get(which as usize)
        .copied()
        .unwrap_or("unknown")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reflections_are_enlarged_only_where_the_running_tier_halves_them() {
        const HALVED: [u8; 12] = [1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0];
        // The part of the title's data from the table to the running tier's number.
        let mut data = vec![0u8; GI_TIER + 4 - GI_ROWS];
        let base = (data.as_mut_ptr() as usize).wrapping_sub(GI_ROWS);
        let traced = |data: &mut Vec<u8>, tier: i32| {
            data[GI_TIER - GI_ROWS..].copy_from_slice(&tier.to_le_bytes());
            // SAFETY: the rows and the tier lie in `data`.
            unsafe { half_grid_traced(base) }
        };
        for row in 0..3 {
            data[row * GI_ROW + HALF_GRID..][..12].copy_from_slice(&HALVED);
        }
        // The title's own table: all but Ultra.
        assert_eq!([0, 1, 2, 3].map(|tier| traced(&mut data, tier)), [true, true, true, false]);
        // Full-detail reflections: none.
        (0..3).for_each(|row| data[row * GI_ROW + HALF_GRID..][..12].fill(0));
        assert_eq!([0, 1, 2, 3].map(|tier| traced(&mut data, tier)), [false; 4]);
        assert!(traced(&mut data, 4) && traced(&mut data, -1));
    }

    #[test]
    fn preset_log_name_covers_all_parsed_modes() {
        for raw in ["off", "crisp", "max", "raw", "rr", "auto"] {
            let mode = parse_mode(Some(raw));
            assert_ne!(preset_log_name(mode), "unknown", "mode {mode} for {raw} missing name");
        }
        assert_eq!(preset_log_name(parse_mode(Some("auto"))), "auto (crisp)");
    }

    #[test]
    fn the_presets_keep_the_values_in_range() {
        for t in [CRISP, MAX, RAW] {
            assert!(t.ramp >= 1.0 && t.min_blend <= 0.5 && t.trace_scale <= 3.0);
            assert!(t.hyst.iter().all(|h| (0.5..1.0).contains(h)));
        }
        assert!(!RAW.denoise && RAW.spatial == 0);
        assert_eq!(CRISP.spatial, 2);
        assert_eq!(CRISP.trace_scale, 1.5);
        assert_eq!(CRISP.screen_hyst, 0.94);
    }

    #[test]
    fn the_safe_vectors_are_finite_and_the_stock_one_is_not() {
        assert!(degenerate([1.0; 4]));
        for v in [SAFE_ROUGH, SAFE_REMAP] {
            assert!(!degenerate(v));
            assert!((1.0 / (v[1] - v[0])).is_finite());
        }
    }

    #[test]
    fn gi_ultra_repaired_ranges_are_left_alone() {
        // `apps/larp/src/gi_ultra.rs` copies Medium's finite ranges over the Q3 remap rows
        // in the prepared image; the always-on guard must not rewrite them a second time.
        let medium = [0.75f32, 1.0, 0.75, 0.75];
        assert!(!degenerate(medium));
        assert_eq!((medium[1] - medium[0]).recip(), 4.0);
        // Shipped rows 0 and 2 are finite too.
        for row in [[0.5f32, 1.0, 0.5, 0.5], [0.0, 0.25, 0.0, 0.0]] {
            assert!(!degenerate(row));
        }
    }

    #[test]
    fn the_guard_rewrites_only_degenerate_vectors() {
        // Layout: one degenerate and one finite vector; the guard's rule on each.
        let mut mem = [[1.0f32; 4], [0.75, 1.0, 0.75, 0.75]];
        let base = mem.as_mut_ptr() as usize;
        unsafe {
            for (rva, safe) in [(0usize, SAFE_ROUGH), (16, SAFE_ROUGH)] {
                if degenerate(read(base, rva)) {
                    write(base, rva, safe);
                }
            }
        }
        assert_eq!(mem[0], SAFE_ROUGH);
        assert_eq!(mem[1], [0.75, 1.0, 0.75, 0.75]);
    }

    #[test]
    fn writes_only_what_differs_and_reads_back() {
        let mut mem = vec![0u128; 4];
        let base = mem.as_mut_ptr() as usize;
        unsafe {
            write(base, 16, [1.0f32; 4]);
            assert_eq!(read::<[f32; 4]>(base, 16), [1.0; 4]);
            write(base, 16, SAFE_ROUGH);
            assert_eq!(read::<[f32; 4]>(base, 16), SAFE_ROUGH);
        }
    }

    #[test]
    fn mode_selection_defaults_off_and_supports_all_modes() {
        assert_eq!(parse_mode(None), 0);
        assert_eq!(parse_mode(Some("")), 0);
        assert_eq!(parse_mode(Some("off")), 0);
        assert_eq!(parse_mode(Some("0")), 0);
        assert_eq!(parse_mode(Some("unknown")), 0);
        assert_eq!(parse_mode(Some("auto")), 4);
        assert_eq!(tune_for_mode(4), (1, CRISP));
        assert_eq!(parse_mode(Some("crisp")), 1);
        assert_eq!(parse_mode(Some("max")), 2);
        assert_eq!(tune_for_mode(2), (2, MAX));
        assert_eq!(parse_mode(Some("raw")), 3);
        assert_eq!(parse_mode(Some("rr")), 3);
        assert_eq!(tune_for_mode(3), (3, RAW));
    }

    #[test]
    fn experimental_rt_defaults_off_unless_explicitly_opted_in() {
        let gb = 1024u64 * 1024 * 1024;
        for off in [None, Some(""), Some("default"), Some("auto"), Some("off"), Some("0"), Some("false"), Some("typo")] {
            assert!(!experimental_for(off, Some((NVIDIA_VENDOR_ID, 32 * gb))));
            assert!(!experimental_for(off, Some((NVIDIA_VENDOR_ID, 16 * gb))));
            assert!(!experimental_for(off, Some((NVIDIA_VENDOR_ID, 12 * gb))));
            assert!(!experimental_for(off, Some((NVIDIA_VENDOR_ID, 8 * gb))));
            assert!(!experimental_for(off, Some((0x1002, 24 * gb))));
            assert!(!experimental_for(off, None));
        }
        assert!(experimental_for(Some("on"), Some((NVIDIA_VENDOR_ID, 32 * gb))));
        assert!(experimental_for(Some("on"), Some((NVIDIA_VENDOR_ID, 8 * gb))));
        assert!(experimental_for(Some("1"), Some((0x1002, 8 * gb))));
        assert!(experimental_for(Some("true"), None));
        assert!(experimental_for(Some(" ON "), Some((NVIDIA_VENDOR_ID, 16 * gb))));
    }

    #[test]
    fn probe_atlas_32_defaults_off_to_protect_interior_mirrors() {
        for off in [None, Some(""), Some("0"), Some("off"), Some("false"), Some("16")] {
            assert!(!parse_probe_atlas_32(off), "{off:?}");
        }
        for on in [Some("1"), Some("on"), Some("ON"), Some("true"), Some(" 1 ")] {
            assert!(parse_probe_atlas_32(on), "{on:?}");
        }
    }

    #[test]
    fn full_detail_changes_only_the_half_grids_below_the_finest() {
        let mut table = [0xa5; 4 * GI_ROW];
        assert_eq!(half_grids(&table), None, "not as it was");
        let at = |level: usize| level * GI_ROW + HALF_GRID;
        for level in 0..4 {
            table[at(level)..at(level) + 12].copy_from_slice(if level < 3 { &HALF } else { &WHOLE });
        }
        assert_eq!(half_grids(&table), Some(vec![0x20, 0x120, 0x220]));
        // They are those Max Ray Tracing changes, and none of the numbers of the experimental ray tracing.
        assert_eq!([GI_ROWS + at(0), GI_ROWS + at(1), GI_ROWS + at(2)], [0x06B4_D780, 0x06B4_D880, 0x06B4_D980]);
        assert!(Q3_CAPS.iter().all(|&cap| cap >= GI_ROWS + at(3) + HALF.len()));
        assert_eq!(half_grids(&table[..3 * GI_ROW]), None);
        for level in 0..4 {
            let mut other = table;
            other[at(level) + 4] ^= 1;
            assert_eq!(half_grids(&other), None, "level {level}");
        }
        // Behind Max Ray Tracing there is nothing left to do.
        table[at(1)..at(1) + 12].copy_from_slice(&WHOLE);
        assert_eq!(half_grids(&table), Some(vec![0x20, 0x220]));
        (0..3).for_each(|level| table[at(level)..at(level) + 12].copy_from_slice(&WHOLE));
        assert_eq!(half_grids(&table), Some(vec![]));
    }

    #[test]
    fn gi_rows_are_the_gi_ultra_table() {
        assert_eq!(GI_ROWS, 0x06B4_D760);
        assert_eq!(GI_ROWS + 2 * GI_ROW, Q2);
        assert_eq!(GI_ROWS + 3 * GI_ROW, Q3_PROBE_SPACING);
    }

    #[test]
    fn spacing_drift_needs_a_lasting_mismatch_and_reports_once() {
        // NEAT's case: High asks for 32 while the latch kept Ultra's 8.
        assert!(spacing_drifted(32, 8));
        assert!(!spacing_drifted(32, 32));
        assert!(!spacing_drifted(0, 8));
        assert!(!spacing_drifted(32, 0));
        assert!(!spacing_drifted(-1, 8));

        let strikes = AtomicU32::new(0);
        let said = AtomicBool::new(false);
        // A reset caught mid-way (shorter than the strike window) never reports.
        for _ in 1..SPACING_STRIKES {
            assert!(!spacing_strike(true, &strikes, &said));
        }
        assert!(!spacing_strike(false, &strikes, &said));
        for _ in 1..SPACING_STRIKES {
            assert!(!spacing_strike(true, &strikes, &said));
        }
        assert!(spacing_strike(true, &strikes, &said));
        for _ in 0..3 * SPACING_STRIKES {
            assert!(!spacing_strike(true, &strikes, &said));
        }
    }

    #[test]
    fn gi_ultra_gets_the_narrow_atlas_without_experimental_rt() {
        let mut rows = vec![0u32; (Q3 + 0x100 - Q2) / 4];
        let base = rows.as_mut_ptr() as usize - Q2;
        let gi_ultra = parse_gi_ultra(Some("1"));
        let experimental = experimental_for(Some("0"), None);
        assert!(gi_ultra && !experimental);
        unsafe {
            write(base, Q2 + 0x40, 24i32);
            write(base, Q3 + PROBE_ATLAS, 32i32);
            write(base, Q3_CAPS[0], 16i32);
            arm_ultra_atlas(base, parse_gi_ultra(None), experimental, false);
            assert_eq!(read::<i32>(base, Q3 + PROBE_ATLAS), 32);
            arm_ultra_atlas(base, gi_ultra, experimental, true);
            assert_eq!(read::<i32>(base, Q3 + PROBE_ATLAS), 32);
            arm_ultra_atlas(base, gi_ultra, experimental, false);
            assert_eq!(read::<i32>(base, Q3 + PROBE_ATLAS), 16);
            assert_eq!(read::<i32>(base, Q2 + 0x40), 24);
            assert_eq!(read::<i32>(base, Q3_CAPS[0]), 16);
        }
    }

    #[test]
    fn experimental_rows_keep_ssr_steps_independent_of_the_mirror_guard() {
        // Aligned backing for both quality rows through the spacing clamp.
        let mut rows = vec![0u32; (PROBE_CLAMP - Q2) / 4 + 1];
        let base = rows.as_mut_ptr() as usize - Q2;
        unsafe {
            write(base, Q2 + PROBE_ATLAS, 16i32);
            write_q2_row(base, false);
            assert_eq!(read::<i32>(base, Q2 + 0x40), 32);
            assert_eq!(read::<i32>(base, Q2 + PROBE_ATLAS), 16);
            write_q2_row(base, true);
            assert_eq!(read::<i32>(base, Q2 + PROBE_ATLAS), 32);
            write(base, Q3 + PROBE_ATLAS, 32i32);
            write(base, PROBE_CLAMP, 16i32);
            write_q3_row(base);
            let width = if probe_atlas_32_enabled() { 32 } else { 16 };
            assert_eq!(read::<i32>(base, Q3 + PROBE_ATLAS), width);
            assert_eq!(read::<i32>(base, Q3_PROBE_SPACING), q3_probes().0);
            assert_eq!(read::<i32>(base, PROBE_CLAMP), 16);

            // A denoiser transition must leave both the table layout and the
            // live spacing alone, including when another tier is active.
            write(base, Q3_PROBE_SPACING, 8i32);
            write(base, Q3 + PROBE_ATLAS, 32i32);
            write(base, Q3_CAPS[0], 16i32);
            write_q3_caps(base);
            assert_ne!(read::<i32>(base, Q3_CAPS[0]), 16);
            assert_eq!(read::<i32>(base, Q3_PROBE_SPACING), 8);
            assert_eq!(read::<i32>(base, Q3 + PROBE_ATLAS), 32);
            assert_eq!(read::<i32>(base, PROBE_CLAMP), 16);
        }
    }

    /// Two lists' slots and what is kept beside them.
    #[derive(Default)]
    struct Tiles([[TileSlots; 3]; 2], AtomicUsize);

    impl Tiles {
        fn lists(&self) -> TileLists<'_> {
            self.0.each_ref().map(|[first, second, own]| (first, second, own))
        }

        /// First, second and own of the buffers, then of the views.
        fn values(&self) -> [[[usize; 3]; 3]; 2] {
            self.0.each_ref().map(|l| l.each_ref().map(|s| s.each_ref().map(|v| v.load(Relaxed))))
        }

        /// As the title does: each list from the object in its slot, or a new one; at the
        /// screen's size the second list's slots get the first's.
        fn title(&self, ultra: bool) {
            for (first, second, _) in tiles(&self.lists()) {
                let make = |slot: &AtomicUsize| {
                    if slot.load(Relaxed) == 0 {
                        slot.store(0x1000 + self.1.fetch_add(0x10, Relaxed), Relaxed);
                    }
                };
                make(first);
                if ultra {
                    second.store(first.load(Relaxed), Relaxed);
                } else {
                    make(second);
                }
            }
        }

        fn setup(&self, ultra: bool) -> usize {
            with_own_tiles(&self.lists(), || self.title(ultra))
        }

        fn separate(&self) -> bool {
            tiles(&self.lists()).all(|(a, b, _)| a.load(Relaxed) != b.load(Relaxed) && b.load(Relaxed) != 0)
        }
    }

    #[test]
    fn without_the_fix_a_lower_level_keeps_the_shared_tiles() {
        let t = Tiles::default();
        for ultra in [false, true, false] {
            t.title(ultra);
        }
        assert!(!t.separate());
    }

    #[test]
    fn the_second_tile_list_has_its_own_objects_again_after_ultra() {
        let t = Tiles::default();
        assert_eq!(t.setup(false), 0);
        let own = t.values();
        assert!(t.separate());
        for _ in 0..3 {
            assert_eq!(t.setup(true), 0);
            let ultra = t.values();
            for (now, was) in ultra.iter().zip(&own) {
                assert_eq!(*now, [was[0], was[0], was[1]]);
            }
            // Another reset at Ultra (a resize) loses nothing.
            assert_eq!(t.setup(true), 6);
            assert_eq!(t.values(), ultra);
            assert_eq!(t.setup(false), 6);
            assert_eq!(t.values(), own);
        }
        assert_eq!(t.1.load(Relaxed), 12 * 0x10, "no object was made twice");
    }

    #[test]
    fn a_start_at_ultra_gets_a_second_tile_list_below_it() {
        let t = Tiles::default();
        assert_eq!(t.setup(true), 0);
        assert_eq!(t.setup(false), 6);
        assert!(t.separate());
    }

    #[test]
    fn the_end_of_the_reflections_releases_each_tile_object_once() {
        let t = Tiles::default();
        t.setup(false);
        let own = t.values();
        t.setup(true);
        assert_eq!(separate_tiles(&t.lists()), 6);
        assert_eq!(t.values(), own);
        assert_eq!(separate_tiles(&t.lists()), 0);
        // With no object kept (a start at Ultra, or the switch off) the shared slots are cleared.
        let t = Tiles::default();
        t.title(true);
        assert_eq!(separate_tiles(&t.lists()), 6);
        assert!(t.values().iter().all(|[first, second, own]| !first.contains(&0) && *second == [0; 3] && *own == [0; 3]));
    }

    #[test]
    fn the_tile_slots_lie_apart_and_the_first_list_is_b() {
        let mut sets = [TILE_BUF_A, TILE_VIEW_A, TILE_BUF_B, TILE_VIEW_B];
        sets.sort_unstable();
        assert!(sets.iter().all(|at| at % 8 == 0));
        assert!(sets.windows(2).all(|w| w[1] - w[0] >= TILE_KINDS * 8));
        let mem = [const { AtomicUsize::new(0) }; 16];
        let lists = unsafe { tile_lists(mem.as_ptr() as usize - TILE_BUF_A) };
        mem[0].store(1, Relaxed);
        mem[(TILE_VIEW_B - TILE_BUF_A) / 8].store(2, Relaxed);
        assert_eq!((lists[0].1[0].load(Relaxed), lists[1].0[0].load(Relaxed)), (1, 2));
    }

    #[test]
    fn a_preset_and_the_way_back_cover_the_same_globals() {
        let mut mem = vec![0u32; (LS_BASE2 - GI_SCREEN_WEIGHT) / 4 + 1];
        let base = mem.as_mut_ptr() as usize - GI_SCREEN_WEIGHT;
        unsafe {
            apply_tune(base, CRISP);
            write(base, SR_CAP2, 17i32);
            let stock = read_stock_globals(base);
            for preset in [RAW, MAX] {
                apply_tune(base, preset);
                assert_ne!(read_stock_globals(base), stock);
                write_globals(base, &stock);
                assert_eq!(read_stock_globals(base), stock);
            }
        }
    }
}
