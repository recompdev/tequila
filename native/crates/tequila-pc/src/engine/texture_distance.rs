//! Stream the mip levels an upscaler needs. Adapted from LarpSandwich Native by MochaMishu
//! (engine/texture_distance.rs, render/samplers.rs and render/governor.rs, GPL-3.0-or-later).
//!
//! All streaming quality presets set +0x71287F0 to 1. The scale update then loads a constant
//! instead of calling the upscaler and taking exp2(-bias). Redirect just that call and branch.
//! The adjacent constant load patched by `finer` remains the fallback on rollback or mismatch.
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use larp_game::settings::{MIP_AUTO_SOFT, MIP_STABLE};

const BRANCH: usize = 0xB1_8F8A;
const CALL: usize = 0xB1_8F96;
const GET: [u8; 5] = [0xE8, 0x45, 0xD0, 0x95, 0x01];
// vmovss xmm0, [rip + ...] (+0x75B3120), ret
const NUMBER: usize = 0x247_5FE0;
const READ: [u8; 9] = [0xC5, 0xFA, 0x10, 0x05, 0x38, 0xD1, 0x13, 0x05, 0xC3];
const PACE: f32 = 0.25;
const AWAY: Duration = Duration::from_secs(2);
const CALM_BACKOFF: [Duration; 3] = [
    Duration::from_secs(8),
    Duration::from_secs(60),
    Duration::from_secs(300),
];
const RAMP_HEADROOM: u64 = 1 << 30;
const CAP_STEP: f32 = 0.5;
const MIN_BOOST: f32 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Distance {
    Menu,
    Auto,
    Fixed(f32),
}

fn configured(value: Option<&str>) -> Option<Distance> {
    let Some(value) = value else { return Some(Distance::Menu) };
    let word = value.trim().to_ascii_lowercase();
    match word.as_str() {
        "0" | "off" | "false" | "no" => None,
        "auto" | "on" => Some(Distance::Auto),
        "game" => Some(Distance::Fixed(1.0)),
        _ => match word.strip_suffix('x').unwrap_or(&word).parse::<f32>() {
            Ok(n) if n.is_finite() && n > 0.0 => Some(Distance::Fixed(n.clamp(1.0, 4.0))),
            _ => {
                tracing::warn!("LARP_TEXTURE_DISTANCE={word:?} ignored, use auto, 1 to 4, or off");
                Some(Distance::Menu)
            }
        },
    }
}

struct Hook {
    mode: Distance,
    number: extern "system" fn() -> f32,
}

impl Hook {
    fn target(&self, enabled: bool, bias: f32) -> f32 {
        match self.mode {
            Distance::Menu if !enabled => 0.0,
            Distance::Fixed(times) => times.log2(),
            Distance::Menu | Distance::Auto => samplers_want((self.number)(), bias),
        }
    }
}

static HOOK: OnceLock<Hook> = OnceLock::new();
static ENABLED: AtomicBool = AtomicBool::new(false);
static BIAS: AtomicU32 = AtomicU32::new((MIP_STABLE as f32).to_bits());
static TIGHT_HELD: AtomicBool = AtomicBool::new(false);
static CLAMP_PENDING: AtomicBool = AtomicBool::new(false);
static GLIDE: Mutex<Glide> = Mutex::new(Glide::new());

pub(crate) fn sharper(value: Option<f64>) {
    let on = value == Some(1.0);
    let was = ENABLED.swap(on, Relaxed);
    if on && !was {
        let mut glide = GLIDE.lock().unwrap_or_else(PoisonError::into_inner);
        glide.cap = None;
        glide.episodes = 0;
        glide.tight = None;
        TIGHT_HELD.store(false, Relaxed);
    }
    super::at_speed::sharper(value);
    super::finer::want(on);
}

/// Immediately clamp texture distance back to 1.0x on the next frame (e.g. queue overflow or low VRAM).
pub(crate) fn clamp_to_game() {
    CLAMP_PENDING.store(true, Relaxed);
}

#[cfg(test)]
pub(crate) fn take_clamped() -> bool {
    CLAMP_PENDING.swap(false, Relaxed)
}

pub(crate) fn bias(value: Option<f64>) {
    BIAS.store((value.unwrap_or(MIP_STABLE) as f32).to_bits(), Relaxed);
}

pub(crate) fn automatic() -> bool {
    HOOK.get().is_some_and(|hook| matches!(hook.mode, Distance::Menu | Distance::Auto))
}

/// Only run the old frame update when at least one of its two instructions is still in use.
pub(crate) fn frame() {
    if HOOK.get().is_none() || !super::at_speed::installed() {
        super::finer::frame();
    }
}

/// The title reports log2(render fraction) - 1. Fade the extra 0.95 mip near native
/// resolution, as in LarpSandwich and Native's NVIDIA sampler path. No sampler is changed.
fn samplers_want(number: f32, bias: f32) -> f32 {
    if !number.is_finite() || number >= -1.0 || bias == 0.0 {
        return 0.0;
    }
    let part = (number + 1.0).max(-1.0);
    let scale = part.exp2();
    if scale >= 0.99 {
        return 0.0;
    }
    let extra = if bias == MIP_AUTO_SOFT as f32 { 0.0 } else { 0.95 * ((0.99 - scale) / (0.99 - 0.85)).clamp(0.0, 1.0) };
    extra - part
}

/// The renderer already samples the budget, including its short-memory / refused-allocation
/// latch. Never ask DXGI from a streaming worker. Small budgets get at most one extra mip.
fn thrift(dedicated: u64, (small, tight): (bool, bool)) -> f32 {
    if tight || dedicated < 7 << 30 {
        1.0
    } else if small || dedicated < 10 << 30 {
        0.5
    } else {
        0.0
    }
}

pub(super) fn saving() -> f32 {
    thrift(crate::render::card_memory(), crate::render::card_memory_pressure())
}

/// Whether memory is tight for texture upgrades: drops on the first tight sample
/// and stays true through [`CALM_BACKOFF`] (and until VRAM headroom returns) when
/// [`levels`] is active, so driving upgrades do not flap alongside single-byte swings
/// at the free-memory threshold.
pub(super) fn tight() -> bool {
    (HOOK.get().is_some() && TIGHT_HELD.load(Relaxed)) || saving() == 1.0
}

#[derive(Default)]
struct Glide {
    last: Option<(f32, Instant)>,
    tight: Option<Instant>,
    episodes: u32,
    cap: Option<f32>,
    requested: Option<(f32, f32, Option<u32>)>,
}

impl Glide {
    const fn new() -> Self {
        Self { last: None, tight: None, episodes: 0, cap: None, requested: None }
    }

    fn calm_duration(&self) -> Duration {
        CALM_BACKOFF[(self.episodes.saturating_sub(1) as usize).min(CALM_BACKOFF.len() - 1)]
    }

    fn record_thrift(&mut self, now: Instant, target: f32) {
        if target <= 0.0 {
            return;
        }
        if self.tight.is_none() {
            self.episodes = self.episodes.saturating_add(1);
            let current = self.last.map_or(target, |(was, _)| was);
            let ceiling = self.cap.unwrap_or_else(|| target.clamp(0.0, 2.0));
            let basis = if current > 0.0 { ceiling.min(current) } else { ceiling };
            let next = basis - CAP_STEP;
            self.cap = Some(if next < MIN_BOOST { 0.0 } else { next });
        }
        self.tight = Some(now);
    }

    /// Work directly in mips. Saving half of two levels means 2x instead of 4x.
    /// Give up the boost immediately on pressure, lower the ceiling for subsequent
    /// recoveries with escalating calm backoff (`8s -> 60s -> 300s`), and only ramp
    /// back up when there is free VRAM headroom.
    fn step(&mut self, now: Instant, target: f32, saved: f32, headroom: Option<u64>) -> f32 {
        if saved == 1.0 {
            self.record_thrift(now, target);
        }
        let recovering = self.tight.is_some();
        let has_headroom = headroom.map_or(self.episodes == 0, |free| free >= RAMP_HEADROOM);
        let calm = self.calm_duration();
        let level = if self.tight.is_some_and(|at| now.saturating_duration_since(at) < calm || !has_headroom) {
            0.0
        } else {
            self.tight = None;
            let cap = self.cap.unwrap_or(2.0);
            let to = (target * (1.0 - saved)).min(cap);
            match self.last {
                Some((was, at)) if now.saturating_duration_since(at) < AWAY => {
                    let desired = if to > was && !has_headroom { was } else { to };
                    let limit = PACE * now.saturating_duration_since(at).as_secs_f32();
                    (was + (desired - was).clamp(-limit, limit)).min(2.0 * (1.0 - saved)).min(cap)
                }
                _ if recovering || saved > 0.0 || !has_headroom => 0.0,
                _ => to,
            }
        };
        self.last = Some((level, now));
        level
    }

    /// After [`Glide::step`]: the saving to report, if it, the target, or the cap changed.
    /// Free memory near the threshold changes its answer from one frame to the next, while the
    /// boost stays shed until the calm period ends, so report what is held rather than the latest sample.
    fn changed(&mut self, target: f32, saved: f32, cap_bits: Option<u32>) -> Option<f32> {
        let saved = if self.tight.is_some() { 1.0 } else { saved };
        (self.requested.replace((target, saved, cap_bits)) != Some((target, saved, cap_bits))).then_some(saved)
    }
}

/// Called once per frame. The engine does the exponentiation and stores both the
/// multiplier and its square. Returning zero leaves both at one.
extern "system" fn levels() -> f32 {
    let Some(hook) = HOOK.get() else { return 0.0 };
    let target = hook.target(ENABLED.load(Relaxed), f32::from_bits(BIAS.load(Relaxed)));
    let forced = CLAMP_PENDING.swap(false, Relaxed);
    let saved = if forced { 1.0 } else { saving() };
    let headroom = crate::render::card_memory_headroom();
    let mut glide = GLIDE.lock().unwrap_or_else(PoisonError::into_inner);
    let level = glide.step(Instant::now(), target, saved, headroom);
    TIGHT_HELD.store(glide.tight.is_some(), Relaxed);
    let cap_bits = glide.cap.map(f32::to_bits);
    if let Some(saved) = glide.changed(target, saved, cap_bits) {
        let allowed = (target * (1.0 - saved)).min(glide.cap.unwrap_or(2.0));
        drop(glide);
        tracing::info!(
            "texture streaming: {:?}, target {:.2}x, memory allowance {:.2}x, now {:.2}x",
            hook.mode,
            target.exp2(),
            allowed.exp2(),
            level.exp2()
        );
    }
    -level
}

/// # Safety
/// The verified program is mapped at `base` and no thread has entered it yet.
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    let Some(mode) = configured(std::env::var("LARP_TEXTURE_DISTANCE").ok().as_deref()) else { return Ok(()) };
    if !super::image::matches(base, NUMBER, &READ) {
        tracing::warn!("texture distance: unexpected upscaler getter, keeping Sharper Textures");
        return Ok(());
    }
    // SAFETY: the original call targets NUMBER. Both sites are checked before either
    // write and the call is restored if forcing the branch fails.
    unsafe {
        super::patch_pair::apply(base, "texture distance", [(CALL, &GET), (BRANCH, &[0x74, 0x0A])], |i, at, old| {
            if i == 0 {
                larp_loader::call_site(at, &GET, levels as *const () as usize).map_err(|e| e.to_string())
            } else {
                larp_loader::patch(at, old, &[0xEB, 0x0A]).map_err(|e| e.to_string())?;
                // The verified leaf reads only the engine's current upscaler bias.
                let number = std::mem::transmute::<usize, extern "system" fn() -> f32>(base + NUMBER);
                let _ = HOOK.set(Hook { mode, number });
                Ok(())
            }
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overrides_and_rollback_are_distinct() {
        assert_eq!(configured(None), Some(Distance::Menu));
        for word in ["0", " off ", "FALSE", "no"] {
            assert_eq!(configured(Some(word)), None);
        }
        assert_eq!(configured(Some(" AUTO ")), Some(Distance::Auto));
        for (word, scale) in [("game", 1.0), ("1", 1.0), ("1.5X", 1.5), ("3", 3.0), ("5", 4.0)] {
            assert_eq!(configured(Some(word)), Some(Distance::Fixed(scale)));
        }
        for word in ["NaN", "inf", "-1", "2xx", ""] {
            assert_eq!(configured(Some(word)), Some(Distance::Menu));
        }
    }

    #[test]
    fn fixed_and_auto_overrides_take_precedence_over_the_live_menu_switch() {
        extern "system" fn performance() -> f32 {
            -2.0
        }
        let target = |mode, enabled| Hook { mode, number: performance }.target(enabled, MIP_STABLE as f32);
        assert_eq!(target(Distance::Menu, false), 0.0);
        assert_eq!(target(Distance::Menu, true), 1.95);
        assert_eq!(target(Distance::Auto, false), 1.95);
        for enabled in [true, false] {
            for times in [1.0, 1.5, 3.0, 4.0] {
                let returned = -target(Distance::Fixed(times), enabled);
                assert!(((-returned).exp2() - times).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn quality_balanced_and_performance_match_the_reference_distances() {
        let stable = MIP_STABLE as f32;
        for (part, times) in [(2.0f32 / 3.0, 2.90), (0.58, 3.33), (0.5, 3.86), (1.0, 1.0), (0.995, 1.0)] {
            let number = part.log2() - 1.0;
            let actual = samplers_want(number, stable).exp2();
            assert!((actual - times).abs() < 0.01, "{part} gave {actual}");
            assert_eq!(samplers_want(number, 0.0), 0.0);
        }
        assert_eq!(samplers_want(-2.0, MIP_AUTO_SOFT as f32), 1.0);
        assert_eq!(samplers_want(-4.0, stable), samplers_want(-2.0, stable));
        for number in [0.0, -0.5, 1.0, f32::NAN, f32::NEG_INFINITY, f32::INFINITY] {
            assert_eq!(samplers_want(number, stable), 0.0);
        }
    }

    #[test]
    fn a_mode_switch_moves_a_quarter_mip_per_second_in_either_direction() {
        let start = Instant::now();
        let mut glide = Glide::default();
        let plenty = Some(4 << 30);
        let mut at = |ms, target| glide.step(start + Duration::from_millis(ms), target, 0.0, plenty);
        assert_eq!(at(0, 1.5), 1.5);
        assert_eq!(at(1000, 0.0), 1.25);
        assert_eq!(at(1500, 2.0), 1.375);
        assert_eq!(at(2000, 1.4), 1.4);
        assert_eq!(at(4000, 0.0), 0.0);
        for i in 1..=375 {
            assert!((at(4000 + i * 16, 1.5) - i as f32 * 0.004).abs() < 2e-5);
        }
    }

    #[test]
    fn pressure_sheds_the_boost_immediately_and_waits_before_recovery() {
        let start = Instant::now();
        let mut glide = Glide::default();
        let plenty = Some(4 << 30);
        let mut at = |secs, saved, headroom| glide.step(start + Duration::from_secs(secs), 2.0, saved, headroom).exp2();
        let normal = thrift(16 << 30, (false, false));
        let small = thrift(8 << 30, (false, false));
        let tight = thrift(16 << 30, (false, true));
        assert_eq!(thrift(16 << 30, (true, false)), small);
        assert_eq!(thrift(8 << 30, (false, true)), tight);
        assert_eq!(thrift(0, (false, false)), 1.0);
        assert_eq!(thrift(6 << 30, (false, false)), 1.0);
        assert_eq!(at(0, normal, plenty), 4.0);
        assert_eq!(at(1, small, plenty), 2.0);
        // Episode 1 from 2.0x (1.0 mip): drops to 1.0x immediately, cap lowers to 0.5 mip (~1.41x), calm = 8s.
        assert_eq!(at(2, tight, Some(0)), 1.0);
        assert_eq!(at(8, normal, plenty), 1.0);
        assert_eq!(at(9, tight, Some(0)), 1.0);
        assert_eq!(at(16, normal, plenty), 1.0);
        // Without free VRAM headroom, recovery waits even past the 8s calm backoff.
        assert_eq!(at(18, normal, Some(512 << 20)), 1.0);
        assert_eq!(at(19, normal, None), 1.0);
        // With headroom, eases back up only to the reduced cap (0.5 mip).
        assert_eq!(at(20, small, plenty), 0.25f32.exp2());
        assert_eq!(at(21, small, plenty), 0.5f32.exp2());
        assert_eq!(at(22, small, plenty), 0.5f32.exp2());
        // Episode 2: backoff escalates to 60s and cap drops to 0.0 (1.0x).
        assert_eq!(at(25, tight, Some(0)), 1.0);
        assert_eq!(at(45, normal, plenty), 1.0);
        assert_eq!(at(84, normal, plenty), 1.0);
        assert_eq!(at(86, normal, plenty), 1.0);
    }

    #[test]
    fn pressure_flickering_at_the_threshold_neither_restores_the_boost_nor_repeats_the_report() {
        // A 12 GB card around the threshold, and an 8 GB card flickering between short and small.
        for (dedicated, calm) in [(12u64 << 30, 0.0), (8 << 30, 0.5)] {
            let start = Instant::now();
            let mut glide = Glide::default();
            let plenty = Some(4 << 30);
            let mut at = |ms, short| {
                let saved = thrift(dedicated, (false, short));
                let level = glide.step(start + Duration::from_millis(ms), 2.0, saved, plenty);
                let cap_bits = glide.cap.map(f32::to_bits);
                (level, glide.changed(2.0, saved, cap_bits))
            };
            assert_eq!(at(0, false).1, Some(calm));
            // Real pressure sheds the boost on its first sample.
            assert_eq!(at(40, true), (0.0, Some(1.0)));
            for i in 2..=750 {
                assert_eq!(at(i * 40, i % 2 == 1), (0.0, None), "frame {i}");
            }
            // The last short sample was at 29.96 s: one report once it has been calm for CALM_BACKOFF[0] (8 s).
            assert_eq!(at(37_920, false), (0.0, None));
            assert_eq!(at(37_960, false), (0.01, Some(calm)));
            assert_eq!(at(38_000, false).1, None);
            assert_eq!(at(38_040, true), (0.0, Some(1.0)));
        }
    }

    #[test]
    fn repeated_thrift_episodes_escalate_backoff_and_prevent_oscillation() {
        let start = Instant::now();
        let mut glide = Glide::default();
        let plenty = Some(4 << 30);
        let quality = samplers_want((2.0f32 / 3.0).log2() - 1.0, MIP_STABLE as f32);
        assert!((quality.exp2() - 2.90).abs() < 0.01);

        // Start at 2.90x (1.536 mips).
        assert_eq!(glide.step(start, quality, 0.0, plenty), quality);

        // Episode 1: 8s backoff, cap = quality - 0.5 (~1.036 mips, ~2.05x).
        assert_eq!(glide.step(start + Duration::from_secs(1), quality, 1.0, Some(0)), 0.0);
        assert_eq!(glide.calm_duration(), Duration::from_secs(8));
        assert_eq!(glide.step(start + Duration::from_secs(8), quality, 0.0, plenty), 0.0);
        // Low headroom blocks ramp-up even after 8s.
        assert_eq!(glide.step(start + Duration::from_secs(9), quality, 0.0, Some(256 << 20)), 0.0);
        // With headroom, ramps up gently to reduced cap (< 2.90x).
        let mut last = 0.0;
        for s in 10..=20 {
            last = glide.step(start + Duration::from_secs(s), quality, 0.0, plenty);
        }
        assert!((last - (quality - CAP_STEP)).abs() < 1e-5);
        assert!(last < quality);

        // Episode 2: 60s backoff, cap = quality - 1.0 (~0.536 mips, ~1.45x).
        assert_eq!(glide.step(start + Duration::from_secs(21), quality, 1.0, Some(0)), 0.0);
        assert_eq!(glide.calm_duration(), Duration::from_secs(60));
        assert_eq!(glide.step(start + Duration::from_secs(80), quality, 0.0, plenty), 0.0);
        for s in 81..=90 {
            last = glide.step(start + Duration::from_secs(s), quality, 0.0, plenty);
        }
        assert!((last - (quality - 2.0 * CAP_STEP)).abs() < 1e-5);

        // Episode 3: 300s backoff, cap drops to 0.0 (1.00x).
        assert_eq!(glide.step(start + Duration::from_secs(91), quality, 1.0, Some(0)), 0.0);
        assert_eq!(glide.calm_duration(), Duration::from_secs(300));
        assert_eq!(glide.step(start + Duration::from_secs(390), quality, 0.0, plenty), 0.0);
        assert_eq!(glide.step(start + Duration::from_secs(395), quality, 0.0, plenty), 0.0);
    }

    #[test]
    fn sharper_defaults_off_and_only_explicit_on_enables_menu_mode() {
        let was = ENABLED.load(Relaxed);
        sharper(None);
        assert!(!ENABLED.load(Relaxed));
        sharper(Some(0.0));
        assert!(!ENABLED.load(Relaxed));
        sharper(Some(1.0));
        assert!(ENABLED.load(Relaxed));
        sharper(if was { Some(1.0) } else { None });
    }

    #[test]
    fn pressure_while_off_does_not_latch_cap_and_re_enabling_resets_backoff() {
        let start = Instant::now();
        let mut glide = Glide::default();
        let plenty = Some(4 << 30);
        // Pressure while target == 0.0 (Sharper Textures OFF) must not record an episode or lower cap.
        assert_eq!(glide.step(start, 0.0, 1.0, Some(0)), 0.0);
        assert_eq!((glide.cap, glide.episodes, glide.tight), (None, 0, None));
        assert_eq!(glide.step(start + Duration::from_secs(3), 1.5, 0.0, plenty), 1.5);

        // Toggle OFF -> ON clears prior backoff/cap in the live GLIDE state.
        let was = ENABLED.load(Relaxed);
        {
            let mut live = GLIDE.lock().unwrap_or_else(PoisonError::into_inner);
            live.cap = Some(0.0);
            live.episodes = 3;
            live.tight = Some(start);
        }
        sharper(Some(0.0));
        sharper(Some(1.0));
        {
            let live = GLIDE.lock().unwrap_or_else(PoisonError::into_inner);
            assert_eq!((live.cap, live.episodes, live.tight), (None, 0, None));
        }
        sharper(if was { Some(1.0) } else { None });
    }

    #[test]
    #[ignore = "needs the retail image (TEQUILA_TEST_PROGRAM), no title code is run"]
    fn retail_hooks_coexist_with_sharper_textures_and_reject_mismatches() {
        let base = super::super::program_tests::lay_out().base;
        let matches = |at, bytes: &[u8]| super::super::image::matches(base, at, bytes);
        // SAFETY: private copy of the verified retail program, never executed.
        unsafe {
            super::super::finer::install(base).unwrap();
            for site in [BRANCH, CALL, NUMBER] {
                let byte = (base + site) as *mut u8;
                *byte ^= 1;
                install(base).unwrap();
                *byte ^= 1;
                assert!(matches(BRANCH, &[0x74, 0x0A]) && matches(CALL, &GET));
            }
            install(base).unwrap();
            if configured(std::env::var("LARP_TEXTURE_DISTANCE").ok().as_deref()).is_some() {
                assert!(matches(BRANCH, &[0xEB, 0x0A]) && matches(CALL, &[0xE8]) && !matches(CALL, &GET));
            } else {
                assert!(matches(BRANCH, &[0x74, 0x0A]) && matches(CALL, &GET));
            }
            assert!(matches(NUMBER, &READ));
        }
    }
}
