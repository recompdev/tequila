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
//!   Q3/SR_DESTROY crash guards remain active). `LARP_RR_DENOISER=light|raw` applies only
//!   during Ray Reconstruction. An explicit preset or `stock`/`keep` takes precedence.
//!
//! Tequila: `apps/larp/src/gi_ultra.rs` already rewrites the three Q3 remap ranges in the
//! loader's prepared image (Medium's finite `[0.75, 1, ..]`) before this runs. The guard here
//! only rewrites a vector that is still degenerate ([`degenerate`]), so the two compose: the
//! remap rows keep `gi_ultra`'s values, and the two Q3 roughness rows plus the six live
//! roughness/remap vectors the title copies at every SR reset are covered here.

use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};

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
// A row's three switches for the half grid, one for each kind of surface (`apps/larp/src/gi_ultra.rs` clears them).
const HALF_GRID: usize = 0x20;
// 250 ms worker ticks a spacing mismatch must last before it is reported (2 s), so a
// renderer reset caught between the tier write and the Screen Probes reset never counts.
const SPACING_STRIKES: u32 = 8;
// Adapted from NEAT v0.2.0, GPL-3.0-or-later. Screen Probes reset uses
// cmp r15d, esi / cmovae r15d, esi to keep min(previous spacing, row[0]).
// After Ultra -> High that can leave PROBE_CLAMP at 8 instead of 32.
// Keep the flags and take the selected row unconditionally (mov r15d, esi / nop).
const PROBE_LATCH: usize = 0x01EE_805E;
const PROBE_LATCH_OLD: [u8; 7] = [0x41, 0x39, 0xF7, 0x44, 0x0F, 0x43, 0xFE];
const PROBE_LATCH_NEW: [u8; 7] = [0x41, 0x39, 0xF7, 0x41, 0x89, 0xF7, 0x90];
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

const RR_LIGHT: Tune = Tune {
    denoise: true,
    spatial: 1,
    cap: 1,
    ramp: 2.0,
    min_blend: 0.25,
    min_alpha_scale: 3.0,
    trace_scale: 1.0,
    screen_hyst: 0.995,
    screen_weight: 8.0,
    hyst: [0.995, 0.95, 0.95],
    iters: 1,
    batch: 8,
    ls: STOCK_LS,
};

const NAMES: [&str; 5] = ["off", "crisp", "max", "raw", "auto"];

/// Parses `LARP_RT_ULTRA`: 0 off/stock/keep (default when unset), 1 crisp, 2 max, 3 raw/rr, 4 auto (Crisp).
pub(crate) fn parse_mode(value: Option<&str>) -> u32 {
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

fn explicit_env_set(value: Option<&str>) -> bool {
    value
        .map(|v| v.trim().to_ascii_lowercase())
        .is_some_and(|v| !v.is_empty() && !matches!(v.as_str(), "off" | "0" | "false"))
}

fn explicit_mode_configured() -> bool {
    static EXPLICIT: OnceLock<bool> = OnceLock::new();
    *EXPLICIT.get_or_init(|| explicit_env_set(std::env::var("LARP_RT_ULTRA").ok().as_deref()))
}

fn mode() -> u32 {
    static MODE: OnceLock<u32> = OnceLock::new();
    *MODE.get_or_init(|| parse_mode(std::env::var("LARP_RT_ULTRA").ok().as_deref()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RrDenoiser {
    Stock,
    Light,
    Raw,
}

fn parse_rr_denoiser(value: Option<&str>) -> RrDenoiser {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("light") => RrDenoiser::Light,
        Some("raw") => RrDenoiser::Raw,
        _ => RrDenoiser::Stock,
    }
}

fn rr_denoiser() -> RrDenoiser {
    static ASKED: OnceLock<RrDenoiser> = OnceLock::new();
    *ASKED.get_or_init(|| parse_rr_denoiser(std::env::var("LARP_RR_DENOISER").ok().as_deref()))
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
pub(crate) fn experimental_for(env: Option<&str>, _adapter: Option<(u32, u64)>) -> bool {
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

/// Whether experimental ray tracing (Q2+) is active.
pub fn experimental() -> bool {
    EXPERIMENTAL.load(Relaxed)
}

/// Whether global illumination Ultra runs as full-res Q3 (otherwise clamped to High).
pub fn q3_ready() -> bool {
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

static STOCK_GLOBALS: OnceLock<DenoiserGlobals> = OnceLock::new();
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

/// Whether the running tier traces its reflections on half the grid, so that they have to be made larger. Full-detail
/// reflections take the half grid from the tiers below Ultra: enlarged all the same, they break apart.
///
/// # Safety
/// `base` is the mapped title image.
unsafe fn half_grid_traced(base: usize) -> bool {
    let tier: i32 = unsafe { read(base, GI_TIER) };
    match usize::try_from(tier) {
        // SAFETY: a row of the title's own table.
        Ok(row @ 0..=3) => unsafe { read::<[u8; 12]>(base, GI_ROWS + row * GI_ROW + HALF_GRID) != [0; 12] },
        _ => true,
    }
}

unsafe fn sync_upscale(base: usize) {
    // Beer RR: the title's upscale store is patched off; its reflections stay full resolution.
    if crate::rrtitle::armed() {
        larp_gpu::set_full_res_reflections(true);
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
    let base = BASE.load(Relaxed);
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

unsafe extern "C" fn on_sr_destroy(_regs: *mut larp_loader::callhook::Regs) {
    let base = BASE.load(Relaxed);
    let mut cleared = 0;
    unsafe {
        for (a, b) in [(TILE_BUF_A, TILE_BUF_B), (TILE_VIEW_A, TILE_VIEW_B)] {
            for k in 0..3 {
                let x: u64 = read(base, a + k * 8);
                if x != 0 && x == read::<u64>(base, b + k * 8) {
                    at::<u64>(base, a + k * 8).write_volatile(0);
                    cleared += 1;
                }
            }
        }
    }
    if cleared > 0 && DOUBLE_FREES.fetch_add(1, Relaxed) < 4 {
        tracing::info!(
            cleared,
            "RT Ultra: cleared aliased reflection tile pointers before SR_DESTROY to prevent double-free"
        );
    }
}

// SAFETY: site is mapped code, seven bytes long, with no title threads running.
unsafe fn patch_probe_latch(site: usize) {
    // patch_bytes verifies both instructions and restores page protection.
    if let Err(e) = unsafe { larp_loader::callhook::patch_bytes(site, &PROBE_LATCH_OLD, &PROBE_LATCH_NEW) } {
        tracing::warn!("RT Ultra: Screen Probes spacing patch skipped ({e})");
    }
}

/// Installs always-on Q3 guards, SR_RESET/SR_DESTROY hooks, and optional Experimental RT / live preset.
pub fn install(base: usize) {
    BASE.store(base, Relaxed);
    let guarded = unsafe { guard_q3(base) };
    let upscale = unsafe { read::<u8>(base, SR_UPSCALE) };
    UPSCALE_OK.store(upscale == 1, Relaxed);
    if upscale != 1 {
        tracing::warn!(upscale, "RT Ultra: SR_UPSCALE is not retail 1; leaving upscale switch alone");
    }
    // SAFETY: run.rs selects the retail image before starting any title thread.
    unsafe { patch_probe_latch(base + PROBE_LATCH) };
    let reset = unsafe { larp_loader::callhook::hook_entry(base + SR_RESET, &SR_RESET_ENTRY, on_sr_reset) };
    let destroy = unsafe { larp_loader::callhook::hook_entry(base + SR_DESTROY, &SR_DESTROY_ENTRY, on_sr_destroy) };
    if let Err(e) = &reset {
        tracing::warn!("RT Ultra: SR_RESET hook not placed ({e}); guards apply per-frame only");
    }
    if let Err(e) = &destroy {
        tracing::warn!("RT Ultra: SR_DESTROY hook not placed ({e}); GI Ultra stays held at High");
    }
    let m = mode();
    let rr_override = m == 0 && !explicit_mode_configured() && rr_denoiser() != RrDenoiser::Stock;
    let q2plus = experimental_asked();
    let gi_ultra = parse_gi_ultra(std::env::var("LARP_RT_GI_ULTRA").ok().as_deref());
    // SAFETY: the title's table, before it runs.
    unsafe { arm_ultra_atlas(base, gi_ultra, q2plus && reset.is_ok(), probe_atlas_32_enabled()) };
    if m == 0 && !rr_override && !q2plus {
        tracing::info!(guarded, "RT Ultra: always-on Q3 guards active; experimental RT and live denoiser preset off");
        return;
    }
    let bad = unsafe { stock_mismatches(base) };
    if !bad.is_empty() {
        tracing::warn!("RT Ultra: stock globals mismatch ({}); leaving tuning off", bad.join(", "));
        return;
    }
    if rr_override {
        // An RR override can hand back to the title mid-session.
        let _ = STOCK_GLOBALS.set(unsafe { read_stock_globals(base) });
    }
    if m == 0 && !q2plus {
        tracing::info!(
            guarded,
            rr_denoiser = ?rr_denoiser(),
            "RT Ultra: always-on Q3 guards active; LARP_RR_DENOISER override armed for DLSS Ray Reconstruction"
        );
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

fn tune_for_mode(m: u32) -> (u32, Tune) {
    match m {
        2 => (2, MAX),
        3 => (3, RAW),
        _ => (1, CRISP),
    }
}

/// A fixed preset or explicit stock/keep always takes precedence over the RR override.
fn effective_tune(
    explicit_mode: u32,
    explicit_set: bool,
    rr: RrDenoiser,
    rr_active: bool,
) -> Option<(u32, Tune)> {
    if explicit_mode != 0 {
        return Some(tune_for_mode(explicit_mode));
    }
    if explicit_set || !rr_active {
        return None;
    }
    match rr {
        RrDenoiser::Stock => None,
        RrDenoiser::Light => Some((5, RR_LIGHT)),
        RrDenoiser::Raw => Some((3, RAW)),
    }
}

fn denoise_active_now() -> bool {
    if crate::rrtitle::armed() {
        return true;
    }
    // A reset must use the preset applied to the globals, even during SR fallback.
    mode() != 3 && WROTE.load(Relaxed) != 3
}

// Tequila exposes the two cumulative evaluation counters through rr::status().
// Treat an unavailable runtime, a refusal, or an unrecognized status as stock.
// Read this only for the explicitly requested RR override.
fn rr_counts(status: &str) -> Option<(u64, u64)> {
    let counts = status.strip_prefix("Active (")?.strip_suffix(" SR fallbacks).")?;
    let (used, fell) = counts.split_once(" upscalings, ")?;
    Some((used.parse().ok()?, fell.parse().ok()?))
}

/// Ignore repeated polls. After four tolerated SR fallbacks, restore stock on
/// the fifth. Rearm after observing sixteen new upscalings without a fallback.
#[derive(Default)]
struct RrRuns {
    last: Option<(u64, u64)>,
    streak: u64,
    denoising: bool,
}

impl RrRuns {
    fn update(&mut self, counts: Option<(u64, u64)>) -> bool {
        let Some((used, fell)) = counts else {
            *self = Self::default();
            return false;
        };
        let Some((prev_used, prev_fell)) = self.last.replace((used, fell)) else {
            return false;
        };
        if self.denoising {
            if used != prev_used {
                self.streak = 0;
            }
            self.streak = self.streak.saturating_add(fell.saturating_sub(prev_fell));
            if self.streak > 4 {
                self.denoising = false;
                self.streak = 0;
            }
        } else if fell != prev_fell {
            self.streak = 0;
        } else {
            self.streak = self.streak.saturating_add(used.saturating_sub(prev_used));
            if self.streak >= 16 {
                self.denoising = true;
                self.streak = 0;
            }
        }
        self.denoising
    }
}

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
        // Beer RR holds the spatial filter off (its store is patched out at boot).
        if !crate::rrtitle::armed() {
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

/// RT guard and live denoiser update, run every 250 ms by the RT Ultra thread.
pub fn frame() {
    let base = BASE.load(Relaxed);
    if base == 0 {
        return;
    }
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
    // Only an opt-in RR override needs to poll the counters and serialize transitions.
    static RUNS: Mutex<RrRuns> = Mutex::new(RrRuns { last: None, streak: 0, denoising: false });
    let mut runs;
    let rr_active = if STOCK_GLOBALS.get().is_some() {
        let Ok(guard) = RUNS.try_lock() else { return };
        runs = guard;
        let counts = if larp_gpu::dlss::rr_at_start() && larp_gpu::rr::asked() {
            rr_counts(&larp_gpu::rr::status())
        } else {
            None
        };
        runs.update(counts)
    } else if TUNING.load(Relaxed) {
        false
    } else {
        return;
    };
    match effective_tune(mode(), explicit_mode_configured(), rr_denoiser(), rr_active) {
        Some((which, t)) => {
            unsafe { apply_tune(base, t) };
            if WROTE.swap(which, Relaxed) != which {
                if Q3_READY.load(Relaxed) {
                    unsafe { write_q3_caps(base) };
                }
                tracing::info!(
                    preset = preset_log_name(which),
                    auto_rr = (mode() == 0),
                    "RT Ultra: live denoiser preset applied"
                );
            }
        }
        None => {
            if WROTE.swap(0, Relaxed) != 0 {
                if let Some(stock) = STOCK_GLOBALS.get() {
                    unsafe { write_globals(base, stock) };
                }
                if Q3_READY.load(Relaxed) {
                    unsafe { write_q3_caps(base) };
                }
                tracing::info!("RT Ultra: restored stock reflection denoiser while DLSS Ray Reconstruction is not denoising");
            }
        }
    }
}

fn preset_log_name(which: u32) -> &'static str {
    ["off", "crisp", "max", "raw (reflection denoisers off)", "auto (crisp)", "rr light"]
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
        let (light, _) = effective_tune(0, false, RrDenoiser::Light, true).unwrap();
        assert_eq!(preset_log_name(light), "rr light");
    }

    #[test]
    fn the_presets_keep_the_values_in_range() {
        for t in [CRISP, MAX, RAW, RR_LIGHT] {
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
    fn probe_latch_requires_the_exact_retail_instructions() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
        };
        // SAFETY: isolated page, never executed. Exercise the same checked
        // patch and page-protection path used at install.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), 4096, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
            assert!(!page.is_null());
            let site = page.cast::<[u8; 7]>();
            let mut wrong = PROBE_LATCH_OLD;
            wrong[6] ^= 1;
            site.write(wrong);
            patch_probe_latch(site as usize);
            assert_eq!(site.read(), wrong);
            site.write(PROBE_LATCH_OLD);
            patch_probe_latch(site as usize);
            assert_eq!(site.read(), [0x41, 0x39, 0xF7, 0x41, 0x89, 0xF7, 0x90]);
            patch_probe_latch(site as usize);
            assert_eq!(site.read(), PROBE_LATCH_NEW);
            VirtualFree(page, 0, MEM_RELEASE);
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

    #[test]
    fn returning_from_rr_restores_both_caps_and_all_stock_globals() {
        let mut mem = vec![0u32; (LS_BASE2 - GI_SCREEN_WEIGHT) / 4 + 1];
        let base = mem.as_mut_ptr() as usize - GI_SCREEN_WEIGHT;
        unsafe {
            apply_tune(base, CRISP);
            write(base, SR_CAP2, 17i32);
            let stock = read_stock_globals(base);
            for preset in [RAW, RR_LIGHT] {
                apply_tune(base, preset);
                assert_ne!(read_stock_globals(base), stock);
                write_globals(base, &stock);
                assert_eq!(read_stock_globals(base), stock);
            }
        }
    }

    #[test]
    fn rr_keeps_the_stock_reflection_denoiser_unless_an_rr_denoiser_or_preset_is_asked() {
        for unset_or_off in [None, Some(""), Some("   "), Some("off"), Some("OFF"), Some("0"), Some("false")] {
            let (m, set) = (parse_mode(unset_or_off), explicit_env_set(unset_or_off));
            assert!(!set, "{unset_or_off:?}");
            assert_eq!(effective_tune(m, set, RrDenoiser::Stock, false), None);
            assert_eq!(effective_tune(m, set, RrDenoiser::Stock, true), None);
            assert_eq!(effective_tune(m, set, RrDenoiser::Light, false), None);
            assert_eq!(effective_tune(m, set, RrDenoiser::Light, true), Some((5, RR_LIGHT)));
            assert_eq!(effective_tune(m, set, RrDenoiser::Raw, false), None);
            assert_eq!(effective_tune(m, set, RrDenoiser::Raw, true), Some((3, RAW)));
        }

        for keep_stock in [Some("stock"), Some("STOCK"), Some("keep")] {
            let (m, set) = (parse_mode(keep_stock), explicit_env_set(keep_stock));
            assert!(set, "{keep_stock:?}");
            assert_eq!(m, 0);
            for rr in [RrDenoiser::Stock, RrDenoiser::Light, RrDenoiser::Raw] {
                assert_eq!(effective_tune(m, set, rr, true), None, "{keep_stock:?} {rr:?}");
            }
        }

        let explicit = |v: &str| (parse_mode(Some(v)), explicit_env_set(Some(v)));
        let (crisp, crisp_set) = explicit("crisp");
        let (max, max_set) = explicit("max");
        let (raw, raw_set) = explicit("raw");
        assert_eq!(effective_tune(crisp, crisp_set, RrDenoiser::Raw, true), Some((1, CRISP)));
        assert_eq!(effective_tune(max, max_set, RrDenoiser::Stock, false), Some((2, MAX)));
        assert_eq!(effective_tune(raw, raw_set, RrDenoiser::Stock, false), Some((3, RAW)));
    }

    #[test]
    fn sr_fallback_restores_stock_and_only_new_reconstructions_rearm_rr() {
        let mut runs = RrRuns::default();
        let active = rr_counts("Active (42 upscalings, 3 SR fallbacks).");
        assert_eq!(active, Some((42, 3)));
        assert!(!runs.update(active));
        for _ in 0..20 {
            assert!(!runs.update(active));
        }
        assert!(!runs.update(Some((57, 3))));
        assert!(runs.update(Some((58, 3))));
        assert!(runs.update(Some((58, 7))));
        assert!(runs.update(Some((59, 7))));
        assert!(runs.update(Some((59, 11))));
        assert!(!runs.update(Some((59, 12))));
        assert!(!runs.update(Some((74, 12))));
        assert!(runs.update(Some((75, 12))));
        assert!(!runs.update(rr_counts("Deferred: VRAM budget under 9.5 GiB.")));
        assert!(!runs.update(Some((100, 12))));
        assert!(runs.update(Some((116, 12))));
        assert!(!runs.update(rr_counts("Fell back to DLSS SR after driver refusals.")));
        assert_eq!(rr_counts("Active (bad upscalings, 1 SR fallbacks)."), None);
    }

    #[test]
    fn rr_denoiser_defaults_to_stock_and_parses_light_and_raw() {
        for stock in [None, Some(""), Some("stock"), Some("off"), Some("1"), Some("bogus")] {
            assert_eq!(parse_rr_denoiser(stock), RrDenoiser::Stock, "{stock:?}");
        }
        assert_eq!(parse_rr_denoiser(Some(" Light ")), RrDenoiser::Light);
        assert_eq!(parse_rr_denoiser(Some("RAW")), RrDenoiser::Raw);
    }

    #[test]
    fn rr_light_keeps_the_reflection_resolve_running_over_stock_gi_and_local_shadows() {
        assert!(RR_LIGHT.denoise);
        assert!(RR_LIGHT.spatial > 0);
        assert_eq!((RR_LIGHT.screen_hyst, RR_LIGHT.screen_weight), (0.995, 8.0));
        assert_eq!(RR_LIGHT.hyst, [0.995, 0.95, 0.95]);
        assert_eq!((RR_LIGHT.iters, RR_LIGHT.batch, RR_LIGHT.trace_scale), (1, 8, 1.0));
        assert_eq!(RR_LIGHT.ls, STOCK_LS);
    }
}
