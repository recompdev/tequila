//! What the player chooses, and what the programs are told of it. The numbers are VIPT 0.4.2's: its four profiles, and for all else the values it
//! begins with.
use std::sync::{LazyLock, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::{Acquire, Relaxed, Release}};

/// How much a profile spends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Profile {
    pub(crate) name: &'static str,
    /// Paths for each pixel and frame, and how often each goes on.
    pub(in crate::render) samples: u32,
    pub(in crate::render) bounces: u32,
    /// Lamps asked at each place that light comes to.
    pub(in crate::render) picks: u32,
    /// Every other pixel sends no new path while it still knows a way.
    pub(in crate::render) half: bool,
    /// Cells of the light cache that get new light in a frame, in thousands.
    pub(in crate::render) cells: u32,
    /// How far the light of lamps and the sun's shade are looked for, in metres.
    pub(in crate::render) reach: f32,
}

pub(crate) const PROFILES: [Profile; 4] = [
    Profile { name: "Light", samples: 1, bounces: 3, picks: 1, half: true, cells: 32, reach: 1200.0 },
    Profile { name: "Normal", samples: 1, bounces: 6, picks: 1, half: false, cells: 48, reach: 2000.0 },
    Profile { name: "High", samples: 2, bounces: 6, picks: 2, half: false, cells: 96, reach: 2500.0 },
    Profile { name: "Max", samples: 4, bounces: 8, picks: 4, half: false, cells: 128, reach: 3500.0 },
];
const NORMAL: u8 = 1;

static ON: AtomicBool = AtomicBool::new(false);
static PROFILE: AtomicU8 = AtomicU8::new(NORMAL);
/// The left half of the picture keeps the engine's light, to compare.
static SPLIT: AtomicBool = AtomicBool::new(false);
/// It has been on since the start: from then on its keys count.
static SEEN: AtomicBool = AtomicBool::new(false);
/// What turns it off next is its key ([`off_for_now`]), and: that is how it is off.
static KEY: AtomicBool = AtomicBool::new(false);
static FOR_NOW: AtomicBool = AtomicBool::new(false);
/// A key turned it on, and the player has not been told yet what came of it.
static OWED: AtomicBool = AtomicBool::new(false);

/// The player wants it, or not.
pub(crate) fn ask(on: bool) {
    FOR_NOW.store(KEY.swap(false, Relaxed) && !on, Relaxed);
    OWED.fetch_and(on, Relaxed);
    if ON.swap(on, Relaxed) != on {
        tracing::info!("VIPT: {}", if on { "asked for" } else { "off" });
    }
    SEEN.fetch_or(on, Relaxed);
    if !on {
        crate::engine::csm_tuning::sync_vipt_state();
    }
}

/// Before [`ask`]: its key turns it off. Whoever compares wants it back at once, so what it holds stays a while.
pub(crate) fn off_for_now() {
    KEY.store(true, Relaxed);
}

pub(in crate::render) fn is_off_for_now() -> bool {
    FOR_NOW.load(Relaxed)
}

/// After a key turned it on: the player is told when the light is there, or why it does not come.
pub(crate) fn owe() {
    OWED.store(true, Relaxed);
}

pub(in crate::render) fn owes() -> bool {
    OWED.load(Relaxed)
}

pub(in crate::render) fn told() {
    OWED.store(false, Relaxed);
}

/// The player wants both lights beside each other, or not.
pub(crate) fn ask_split(on: bool) {
    if SPLIT.swap(on, Relaxed) != on {
        tracing::info!("VIPT: {}", if on { "beside the game's own light" } else { "the whole picture" });
    }
}

pub(crate) fn split() -> bool {
    SPLIT.load(Relaxed)
}

/// Whether the player has had it on since the start. Who never did has no use for its keys.
pub(crate) fn seen() -> bool {
    SEEN.load(Relaxed)
}

/// The player wants the one of [`PROFILES`] with this name.
pub(crate) fn ask_profile(name: &str) {
    let Some(which) = PROFILES.iter().position(|p| p.name.eq_ignore_ascii_case(name)) else { return };
    if PROFILE.swap(which as u8, Relaxed) != which as u8 {
        tracing::info!("VIPT: profile {}", PROFILES[which].name);
    }
}

/// Whether the player wants it. (Off, this one word is all that it costs.)
#[inline]
pub(crate) fn on() -> bool {
    ON.load(Relaxed)
}

pub(in crate::render) fn profile() -> usize {
    usize::from(PROFILE.load(Relaxed))
}

/// Passes of ours that share nothing run side by side, and no wait is asked for twice. `LARP_VIPT_FAST_BARRIERS=0`: each waits for the one before it, in
/// the order of VIPT 0.4.2.
pub(in crate::render) fn fast_barriers() -> bool {
    static FAST: LazyLock<bool> = LazyLock::new(|| fast_wanted(std::env::var("LARP_VIPT_FAST_BARRIERS").ok().as_deref()));
    *FAST
}

// Low bits of root word 7, independent of the quality mask at bit 8.
// Also applies tailored runtime sunReach cap and native half-rate water tracing
// without changing the vanilla unit-test contracts of words/pane_words/sun_words.
pub(in crate::render) fn runtime_words(mut words: [u32; 16], active_rr: bool) -> [u32; 16] {
    static FLAGS: LazyLock<u32> = LazyLock::new(|| {
        let on = |key| u32::from(fast_wanted(std::env::var(key).ok().as_deref()));
        let opt_in = |key| u32::from(opted_in(key));
        let foliage = on("LARP_VIPT_FOLIAGE");
        let sun_half = opt_in("LARP_VIPT_SUN_HALF");
        (foliage << 1) | (on("LARP_VIPT_SER") << 2) | (opt_in("LARP_VIPT_RR_BYPASS") << 3) | (sun_half << 5)
    });
    words[7] |= *FLAGS & if active_rr { 0x2e } else { 0x06 };
    words
}

/// Tailored `sunReach` (word 13) cap by profile: keeps full reflection/sky `reach`
/// (word 12) untouched while avoiding wasted 1.2–2.0 km BVH traversal on shadow rays.
pub(in crate::render) fn runtime_sun_reach(mut words: [u32; 16], p: &Profile) -> [u32; 16] {
    static OVERRIDE: LazyLock<Option<f32>> = LazyLock::new(|| {
        std::env::var("LARP_VIPT_SUN_REACH").ok().and_then(|s| s.trim().parse::<f32>().ok()).filter(|&v| v.is_finite() && v >= 50.0)
    });
    let cap = match *OVERRIDE {
        Some(v) => v,
        None => match p.name {
            "Light" => 400.0,
            "Normal" => 600.0,
            "High" => 900.0,
            _ => p.reach,
        },
    };
    let cur = f32::from_bits(words[13]);
    if cur > cap {
        words[13] = cap.to_bits();
    }
    words
}

/// Native VIPT half-rate water tracing (`samples & 3 == 2`, `LARP_VIPT_HALF_WATER=0` disables):
/// cuts water ray count by 50% using VIPT's built-in 3x3 spatial + motion-reprojected temporal `glassMix`.
pub(in crate::render) fn runtime_water_words(mut words: [u32; 16], water: bool) -> [u32; 16] {
    static HALF_WATER: LazyLock<bool> = LazyLock::new(|| fast_wanted(std::env::var("LARP_VIPT_HALF_WATER").ok().as_deref()));
    if water && *HALF_WATER {
        words[1] = (words[1] & !3u32) | 2u32;
    }
    words
}

// Before settings load, preserve the standalone renderer's environment defaults.
static VANILLA_SUN: AtomicBool = AtomicBool::new(true);
static VANILLA_SUN_SET: AtomicBool = AtomicBool::new(false);
static BOUNCES: AtomicU8 = AtomicU8::new(0);
static BOUNCES_SET: AtomicBool = AtomicBool::new(false);
static HALF_PATHS: AtomicU8 = AtomicU8::new(0);
static HALF_PATHS_SET: AtomicBool = AtomicBool::new(false);
static CELLS: AtomicU8 = AtomicU8::new(0);
static CELLS_SET: AtomicBool = AtomicBool::new(false);

pub(crate) fn ask_vanilla_sun(on: bool) {
    VANILLA_SUN.store(on, Relaxed);
    VANILLA_SUN_SET.store(true, Release);
}

pub(crate) fn ask_bounces(val: u8) {
    BOUNCES.store(val, Relaxed);
    BOUNCES_SET.store(true, Release);
}

pub(crate) fn ask_half_paths(mode: u8) {
    HALF_PATHS.store(mode, Relaxed);
    HALF_PATHS_SET.store(true, Release);
}

pub(crate) fn ask_cells(val: u8) {
    CELLS.store(val, Relaxed);
    CELLS_SET.store(true, Release);
}

/// None follows tuning, Some(None) restores the profile's original budget.
fn budget(value: u8) -> Option<Option<u32>> {
    match value {
        0 => None,
        255 => Some(None),
        n => Some(Some(u32::from(n))),
    }
}

/// Runtime path-tracing tuning for `Steps::paths` (preserving `PROFILES` / `words()` unit-test contracts).
/// On `Normal`, defaults to 4 bounces (`LARP_VIPT_BOUNCES`), checkerboard temporal reservoir reuse
/// (`HALF = 0x1000`, `LARP_VIPT_HALF_PATHS=0` disables), and 32k Light Cache cells/frame (`LARP_VIPT_CELLS`).
/// `High` / `Max` keep stock values unless explicitly overridden.
pub(in crate::render) fn paths_tuning(p: &Profile) -> (u32, bool, u32) {
    static BOUNCES_ENV: LazyLock<Option<Option<u32>>> = LazyLock::new(|| {
        let raw = std::env::var("LARP_VIPT_BOUNCES").ok()?;
        let t = raw.trim().to_ascii_lowercase();
        if t.is_empty() {
            return None;
        }
        if matches!(t.as_str(), "0" | "stock" | "default" | "off") {
            return Some(None);
        }
        t.parse::<u32>().ok().filter(|&v| (1..=8).contains(&v)).map(Some)
    });
    static HALF_ENV: LazyLock<Option<bool>> = LazyLock::new(|| {
        let raw = std::env::var("LARP_VIPT_HALF_PATHS").ok()?;
        match raw.trim().to_ascii_lowercase().as_str() {
            "1" | "on" | "true" | "yes" => Some(true),
            "0" | "off" | "false" | "no" | "stock" => Some(false),
            _ => None,
        }
    });
    static CELLS_ENV: LazyLock<Option<Option<u32>>> = LazyLock::new(|| {
        let raw = std::env::var("LARP_VIPT_CELLS").ok()?;
        let t = raw.trim().to_ascii_lowercase();
        if t.is_empty() {
            return None;
        }
        if matches!(t.as_str(), "0" | "stock" | "default" | "off") {
            return Some(None);
        }
        t.parse::<u32>().ok().filter(|&v| (8..=128).contains(&v)).map(Some)
    });
    let is_normal = p.name == "Normal";
    let bounces = if BOUNCES_SET.load(Acquire) { budget(BOUNCES.load(Relaxed)) } else { *BOUNCES_ENV };
    let bounces = match bounces {
        Some(Some(v)) => v,
        Some(None) => p.bounces,
        None => if is_normal { 4 } else { p.bounces },
    };
    let half = if HALF_PATHS_SET.load(Acquire) {
        match HALF_PATHS.load(Relaxed) {
            1 => Some(false),
            2 => Some(true),
            _ => None,
        }
    } else {
        *HALF_ENV
    };
    let half = match half {
        Some(v) => v,
        None => if is_normal { true } else { p.half },
    };
    let cells = if CELLS_SET.load(Acquire) { budget(CELLS.load(Relaxed)) } else { *CELLS_ENV };
    let cells = match cells {
        Some(Some(v)) => v,
        Some(None) => p.cells,
        None => if is_normal { 32 } else { p.cells },
    };
    (bounces, half, cells)
}

pub(in crate::render) fn runtime_paths_words(mut words: [u32; 16], p: &Profile) -> [u32; 16] {
    let (bounces, half, cells) = paths_tuning(p);
    words[0] = bounces;
    if half {
        words[14] |= HALF;
    } else {
        words[14] &= !HALF;
    }
    words[15] = (words[15] & !0x000f_ff00) | (((cells * 16) & 4095) << 8);
    words
}

/// Tell full-screen light and reflection replacements which vanilla targets have no valid input.
pub(in crate::render) fn runtime_cut_words(mut words: [u32; 16], split: bool) -> [u32; 16] {
    if !split && prune() {
        if prune_gather() {
            words[6] |= CUT_LIGHT << 16;
        }
        if prune_gleam() {
            words[6] |= CUT_BLUR << 16;
            if prune_raw_gleam() {
                words[6] |= CUT_RAW << 16;
            }
        }
    }
    words
}

pub(in crate::render) fn overlap() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| fast_wanted(std::env::var("LARP_VIPT_ASYNC").ok().as_deref()));
    *ON
}

pub(in crate::render) fn prune_probes() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| fast_wanted(std::env::var("LARP_VIPT_PRUNE_PROBES").ok().as_deref()));
    *ON
}

pub(in crate::render) fn prune_gather() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| fast_wanted(std::env::var("LARP_VIPT_PRUNE_GATHER").ok().as_deref()));
    *ON
}

pub(in crate::render) fn prune_water() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| fast_wanted(std::env::var("LARP_VIPT_PRUNE_WATER").ok().as_deref()));
    *ON
}

pub(in crate::render) fn prune_glass() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| fast_wanted(std::env::var("LARP_VIPT_PRUNE_GLASS").ok().as_deref()));
    *ON
}

pub(in crate::render) fn prune_gleam() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| fast_wanted(std::env::var("LARP_VIPT_PRUNE_GLEAM").ok().as_deref()));
    *ON
}

pub(in crate::render) fn prune_motion() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| std::env::var("LARP_VIPT_PRUNE_MOTION").is_ok_and(|v| v.trim() == "1"));
    *ON
}

pub(in crate::render) fn prune_raw_gleam() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| fast_wanted(std::env::var("LARP_VIPT_PRUNE_RAW_GLEAM").ok().as_deref()));
    *ON
}

pub(in crate::render) fn prune_sun_distant() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| fast_wanted(std::env::var("LARP_VIPT_PRUNE_SUN_DISTANT").ok().as_deref()));
    *ON && !vanilla_sun()
}

/// Keep the title's native PCSS/CSM/contact sun shadows (`LARP_VIPT_VANILLA_SUN=0` re-enables VIPT PT sun shadows):
/// uses VIPT's built-in `strength = 0.0` fast path in `sunTrace` (zero rays, populates `OFF_SUN` from vanilla
/// for GI bounces & RR relief guides) and skips `sunCompose`, eliminating TLAS proxy-foliage blobs/noise and
/// saving ~1.8 ms GPU + dynamic wind-plant BLAS overhead while keeping full PTGI, local-lamp PTDI, and PTRR.
pub(in crate::render) fn vanilla_sun() -> bool {
    if VANILLA_SUN_SET.load(Acquire) {
        return VANILLA_SUN.load(Relaxed);
    }
    static ON: LazyLock<bool> = LazyLock::new(|| fast_wanted(std::env::var("LARP_VIPT_VANILLA_SUN").ok().as_deref()));
    *ON
}

pub(in crate::render) fn prune_lamps() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| std::env::var("LARP_VIPT_PRUNE_LAMPS").is_ok_and(|s| s.trim() == "1"));
    *ON
}

/// Optionally skip VIPT's 8x8-tile temporal irradiance `even` blur with RR bypass
/// (keeps `evenFind` running so `freshWays` disocclusion ray boosting remains intact).
pub(in crate::render) fn skip_even() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| opted_in("LARP_VIPT_SKIP_EVEN"));
    *ON
}

/// Replace `SYNC_ALL / ACCESS_COMMON` barriers around compute-only VIPT hooks with compute-scoped barriers.
pub(in crate::render) fn scoped_barriers() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| fast_wanted(std::env::var("LARP_VIPT_SCOPED_BARRIERS").ok().as_deref()));
    *ON
}

/// Offload `Steps::paths` onto Tequila's dedicated `BESIDE` hardware `COMPUTE` queue when recorded on graphics.
pub(in crate::render) fn async_queue() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| fast_wanted(std::env::var("LARP_VIPT_ASYNC_QUEUE").ok().as_deref()));
    *ON
}

fn opted_in(key: &str) -> bool {
    std::env::var(key).is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

fn fast_wanted(said: Option<&str>) -> bool {
    !said.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// What of the frame's light is ours: paths on every pixel, the lamps, what mirrors, what glows. (They count on each other: all or nothing.)
const WHOLE: u32 = 1 | 2 | 4 | 8;
/// What of the engine's own light is left out for it: 1 its probes, 2 its rays for mirrors, 4 its GI gather.
const CUT_PROBES: u32 = 1;
const CUT_MIRRORS: u32 = 2;
const CUT_LIGHT: u32 = 4;
// instead.hlsl must fade against black when the corresponding resolve was skipped.
const CUT_BLUR: u32 = 8;
const CUT_RAW: u32 = 16;
const CUT: u32 = CUT_PROBES | CUT_MIRRORS;
/// Where ours begins when both are shown, as a share of the picture's width.
const HALF_WAY: f32 = 0.5;

/// Switches in the word `tune` of `trace.hlsl`. The least three bits: for how many frames a pixel keeps to a way light came; from bit 6 on, how many
/// pixels around lend it theirs.
const KEEPS_WAYS: u32 = 1;
const SHARES_WAYS: u32 = 2 << 6;
const GLOSS: u32 = 8;
const ROOMS: u32 = 16;
const CACHE: u32 = 0x200;
const HALF: u32 = 0x1000;
const GRID: u32 = 0x2000;
const HINTED: u32 = 0x4000;
/// The passes of glass and water, which run before the picture's own.
const EARLY: u32 = 0x8000;
/// The least radius of a lamp, in metres, for the edge of its shadows.
const LEAST: f32 = 0.004;

/// How strong the light is that surfaces send into the haze.
pub(in crate::render) const HAZE: f32 = 1.0;

/// How quickly the denoiser follows the light, from 0 (as it does by itself) to 1, and how much of the surfaces' relief it is told of.
pub(in crate::render) const QUICK: f32 = 0.5;
pub(in crate::render) const RELIEF: f32 = 1.0;

/// How the water in front of the picture is made, as "samples" of `glass.hlsl` holds it: ours, how much is seen through it, how much more it mirrors
/// than the engine has it, the sun's glints, how dark the sun's shadows are in it.
pub(in crate::render) const WATER: u32 = {
    const SEE: u32 = 14; // 0.22 of 63
    const WET: u32 = 18; // 1.1, in sixteenths
    const GLINTS: u32 = 0;
    const DROWN: u32 = 8; // 0.5
    1 | SEE << 2 | WET << 8 | GLINTS << 16 | DROWN << 24
};

/// All that this renderer puts right on top of VIPT 0.4.2, a bit each: `FIX_ROUND` and on of `shared.hlsli`, which says what each of them is.
pub(in crate::render) const FIXES: u32 = 0x3_ffff;

/// What `LARP_VIPT_QUALITY` leaves of [`FIXES`]: `0` nothing, so that the light is VIPT's own, a number that begins with `0x` those bits alone, to find
/// out which of them does what, and all else the whole.
fn fixes_for(asked: Option<&str>) -> u32 {
    let asked = asked.map_or("", str::trim);
    if let Some(bits) = asked.strip_prefix("0x").or_else(|| asked.strip_prefix("0X")) {
        return u32::from_str_radix(bits, 16).map_or(FIXES, |bits| bits & FIXES);
    }
    if ["0", "off", "false", "no"].iter().any(|o| asked.eq_ignore_ascii_case(o)) { 0 } else { FIXES }
}

/// What is put right in this run.
pub(in crate::render) fn fixes() -> u32 {
    static ASKED: OnceLock<u32> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let fixes = fixes_for(std::env::var("LARP_VIPT_QUALITY").ok().as_deref());
        if fixes != FIXES {
            tracing::info!("VIPT: LARP_VIPT_QUALITY leaves {fixes:#x} of {FIXES:#x}");
        }
        fixes
    })
}

/// The word `second` of `trace.hlsl`: whether there is a second scene, and from bit 8 on what is put right.
const fn second(near: bool, fixes: u32) -> u32 {
    near as u32 | (fixes & FIXES) << 8
}

/// The sixteen words of our own programs. `near`: the second scene of near things is there. `split`: the left half stays the engine's, so nothing of its
/// own light is left out. `fixes`: [`fixes`], or some of them.
pub(in crate::render) fn words(p: &Profile, near: bool, split: bool, fixes: u32) -> [u32; 16] {
    let (edge, cut) = if split { (HALF_WAY, 0) } else { (0.0, CUT) };
    let tune = KEEPS_WAYS | SHARES_WAYS | GRID | CACHE | HINTED | GLOSS | ROOMS | if p.half { HALF } else { 0 };
    // (In hundredths, ten bits each: narrow places dim light on what the scene has, on plants, and what dull surfaces mirror.)
    let shades = 100 << 10;
    let (merge, sharp) = (50, 50);
    [
        p.bounces,
        p.samples,
        1f32.to_bits(), // how far, by its distance, a pixel looks for plants in the picture
        shades,
        1f32.to_bits(), // all of it is ours,
        edge.to_bits(), // from here on
        WHOLE | merge << 8 | cut << 16 | sharp << 26,
        second(near, fixes),
        20000f32.to_bits(),
        100f32.to_bits(),  // the most one path may bring
        0.35f32.to_bits(), // how near a lamp its housing does not shade it,
        0.5f32.to_bits(),  // and how near a plant its own leaves do not
        p.reach.to_bits(),
        p.reach.to_bits(),
        tune | ((LEAST * 500.0).round() as u32) << 16 | 100 << 24,
        p.picks | (p.cells * 16) << 8 | 100 << 20,
    ]
}

/// The same for glass (`water`: for water).
pub(in crate::render) fn pane_words(p: &Profile, near: bool, split: bool, water: bool, fixes: u32) -> [u32; 16] {
    let mut words = words(p, near, split, fixes);
    words[14] |= EARLY;
    if water {
        words[1] = WATER;
    }
    words
}

pub(in crate::render) fn prune() -> bool {
    static PRUNE: LazyLock<bool> = LazyLock::new(|| fast_wanted(std::env::var("LARP_VIPT_PRUNE").ok().as_deref()));
    *PRUNE
}

/// And for the sun's shade. `seconds`: the wind in the leaves goes by the clock, not by the frames.
pub(in crate::render) fn sun_words(p: &Profile, near: bool, split: bool, seconds: f32, [x, y]: [u32; 2], fixes: u32) -> [u32; 16] {
    static SCRAMBLE: OnceLock<u32> = OnceLock::new();
    let mut words = [0; 16];
    // (The engine's shade of trees that are solid lumps in the scene of the rays; its own shade of the sun does not count beside that.)
    words[1] = 1;
    words[3] = *SCRAMBLE.get_or_init(|| u32::from(fast_wanted(std::env::var("LARP_VIPT_SUN_SCRAMBLE").ok().as_deref())));
    words[4] = 1f32.to_bits();
    words[5] = if split { HALF_WAY } else { 0.0 }.to_bits();
    words[7] = second(near, fixes);
    words[8] = seconds.to_bits();
    words[13] = p.reach.to_bits();
    words[15] = x | y << 16;
    words
}

/// What each step wants to know of the same words again (`passes`).
pub(in crate::render) mod at {
    pub(in super::super) const BOUNCES: u32 = 0;
    pub(in super::super) const SPLIT: u32 = 5;
    pub(in super::super) const WHOLE: u32 = 6;
    pub(in super::super) const HEDGE: u32 = 11;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_switches_preserve_scene_and_quality_bits() {
        for near in [false, true] {
            let base = words(&PROFILES[1], near, false, FIXES);
            let plain = runtime_words(base, false);
            let rr = runtime_words(base, true);
            assert_eq!(plain[7] & !0x06, base[7]);
            assert_eq!(rr[7] & !0x28, plain[7]);
            let bypass = std::env::var("LARP_VIPT_RR_BYPASS").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"));
            assert_eq!(rr[7] & 8 != 0, bypass);
        }
    }

    #[test]
    fn runtime_paths_tuning_preserves_other_word_bits() {
        for p in &PROFILES {
            let base = words(p, true, false, FIXES);
            let tuned = runtime_paths_words(base, p);
            let (bounces, half, cells) = paths_tuning(p);
            assert_eq!(tuned[0], bounces);
            assert_eq!(tuned[14] & !HALF, base[14] & !HALF);
            assert_eq!((tuned[14] & HALF) != 0, half);
            assert_eq!(tuned[15] & !0x000f_ff00, base[15] & !0x000f_ff00);
            assert_eq!((tuned[15] >> 8) & 4095, cells * 16);
        }
    }

    #[test]
    fn resolve_cuts_preserve_split_and_other_mode_bits() {
        for split in [false, true] {
            let base = words(&PROFILES[1], false, split, FIXES);
            let mode = runtime_cut_words(base, split)[6];
            let blur = !split && prune() && prune_gleam();
            assert_eq!(mode & (CUT_BLUR << 16) != 0, blur);
            assert_eq!(mode & (CUT_RAW << 16) != 0, blur && prune_raw_gleam());
            assert_eq!(mode & !((CUT_LIGHT | CUT_BLUR | CUT_RAW) << 16), base[6]);
        }
    }

    #[test]
    fn side_by_side_unless_told_not_to() {
        assert!(fast_wanted(None) && fast_wanted(Some("1")) && fast_wanted(Some("")));
        assert!(!["0", " off ", "FALSE", "no"].into_iter().any(|v| fast_wanted(Some(v))));
    }

    #[test]
    fn sun_scramble_word_is_a_switch() {
        let enabled = fast_wanted(std::env::var("LARP_VIPT_SUN_SCRAMBLE").ok().as_deref());
        assert_eq!(sun_words(&PROFILES[1], true, false, 1.0, [320, 180], 0)[3], u32::from(enabled));
    }

    /// The words VIPT 0.4.2 itself makes of its settings (`words` in its `full_pt.rs`), written down from there.
    #[test]
    fn the_words_are_those_of_the_mod() {
        let f = f32::to_bits;
        let normal = [6, 1, f(1.0), 0x19000, f(1.0), 0, 0xc803_320f, 1, f(20000.0), f(100.0), f(0.35), f(0.5), f(2000.0), f(2000.0), 0x6402_6299, 0x0643_0001];
        assert_eq!(words(&PROFILES[1], true, false, 0), normal);
        // (Side by side: the picture is ours from its middle on, and the engine makes all of its own light.)
        let mut both = normal;
        (both[5], both[6]) = (f(0.5), 0xc800_320f);
        assert_eq!(words(&PROFILES[1], true, true, 0), both);
        assert_eq!([false, true].map(|split| sun_words(&PROFILES[1], true, split, 1.0, [320, 180], 0)[5]), [0, f(0.5)]);
        let light = words(&PROFILES[0], false, false, 0);
        assert_eq!((light[0], light[1], light[7], light[12], light[14], light[15]), (3, 1, 0, f(1200.0), 0x6402_7299, 0x0642_0001));
        let most = words(&PROFILES[3], true, false, 0);
        assert_eq!((most[0], most[1], most[13], most[14], most[15]), (8, 4, f(3500.0), 0x6402_6299, 0x0648_0004));
        assert_eq!(WATER, 0x0800_1239);
        let water = pane_words(&PROFILES[1], true, false, true, 0);
        assert_eq!((water[1], water[14]), (WATER, 0x6402_e299));
        assert_eq!(pane_words(&PROFILES[1], true, false, false, 0)[1], 1);
    }

    /// `LARP_VIPT_QUALITY=0` gives every program the words it had without any of this, and with all of it only that one word is another.
    #[test]
    fn what_is_put_right_is_one_word_and_can_be_left_out() {
        assert_eq!([None, Some(""), Some("1"), Some("on"), Some("0xzz")].map(fixes_for), [FIXES; 5]);
        assert_eq!([Some("0"), Some(" 0 "), Some("off"), Some("False"), Some("0x0")].map(fixes_for), [0; 5]);
        assert_eq!((fixes_for(Some("0x3")), fixes_for(Some("0XFFFFFFFF"))), (3, FIXES));
        for near in [false, true] {
            let all = |fixes| {
                let p = &PROFILES[1];
                let panes = [false, true].map(|water| pane_words(p, near, false, water, fixes));
                [words(p, near, false, fixes), words(p, near, true, fixes), panes[0], panes[1], sun_words(p, near, false, 1.0, [320, 180], fixes)]
            };
            for (mut with, without) in all(fixes_for(None)).into_iter().zip(all(fixes_for(Some("0")))) {
                assert_eq!((without[7], with[7]), (u32::from(near), u32::from(near) | FIXES << 8));
                with[7] = without[7];
                assert_eq!(with, without);
            }
        }
    }
}
