// Adapted from VODKA v0.8.0 / larp-more-better v0.7.0, GPL-3.0-or-later.
// Adapted from larp-more-better v0.6.3, GPL-3.0-or-later (`crates/larp-gpu/src/tonemap.rs`).
// Adapted from larp-more-better v0.7.0, GPL-3.0-or-later (862f596): live vignette, brightness and peak.

//! Native HDR tone mapping and grading before the interface (GPL-3.0-or-later;
//! RenoDX's RenoDRT by clshortfuse, MIT). Runtime shader joins and custom
//! overrides read 32 dwords at `b13 space50` ([`LAYER_CONSTANTS_REGISTER`])
//! through a root CBV added by `crate::pipeline::host` and filled per draw
//! by `crate::draw`.
//!
//! The default `LARP_HDR_TONEMAP` is `vanilla` (the game's curve with grading).
//! Other choices include `renodrt`, `aces`, `dice`, `reinhard` and `off`.
//! `LARP_HDR_PEAK_NITS` (0 or unset) follows the display's
//! peak as Windows reports it, or `LARP_HDR_MAX_NITS` where set. Grading uses
//! (`LARP_HDR_EXPOSURE`, `_HIGHLIGHTS`, `_SHADOWS`, `_CONTRAST`,
//! `_SATURATION`, `_HIGHLIGHT_SATURATION`, `_BLOWOUT`, `_FLARE`,
//! `_HUE_CORRECTION`, `_GRADE_STRENGTH`, `_VIGNETTE`; for `renodx`, RenoDX's own RenoDRT: `_WHITE_CLIP`,
//! `_GAMMA_CORRECTION` (none, 2.2, 2.4), `_HUE_PROCESSOR` (oklab, ictcp, dtucs), `_PER_CHANNEL`), and the scene's paper
//! white `LARP_HDR_GAME_NITS` (203; the HUD's is `LARP_HDR_PAPER_WHITE`). They change
//! at any time ([`set`], the F10 menu); the shaders read them at their next
//! draw. Only where the game draws in HDR do they do anything: the shaders
//! test its HDR flag. `LARP_VIGNETTE=0` starts the screen vignette at zero
//! in both output modes. F10 can change it in SDR and HDR. `LARP_HDR_BRIGHTNESS`
//! multiplies HDR exposure at upload without changing the stored grade or peak.
//!
//! The host must bind this buffer for every joined program. Shader selection
//! stays fixed for a run, while the per-draw values can change independently.
// Coordinator: expose tonemap to F10 and wire constants()/DRAWS to the b13 space50 root CBV.

use std::sync::{LazyLock, OnceLock};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Whether the host binds the layer's constants (`b13 space50`) for the programs that read
/// them: a root CBV in their root signature (`pipeline/host.rs`, for
/// `crate::shader_replace::layer_constants` and larp-shader's `hdr_join::needs_layer_constants`)
/// filled from [`constants`] at each draw (`draw.rs`). Without it, a replacement that binds
/// them would be left out, so that no pipeline is made that the host's root signature does not
/// match.
pub(crate) const HOST_BINDS_LAYER_CONSTANTS: bool = true;

/// The register and space of the layer's constants in a replacement.
pub(crate) const LAYER_CONSTANTS_REGISTER: u32 = 13;
pub(crate) const LAYER_CONSTANTS_SPACE: u32 = 50;
/// Their size in dwords.
pub(crate) const LAYER_CONSTANTS_DWORDS: u32 = 32;

/// The dwords, as the shaders' `RenoDXConfig` lays them out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Field {
    /// 0 game, 1 RenoDRT, 2 ACES, 3 DICE, 4 Reinhard, 5 RenoDX, 6 PsychoV-22.
    ToneMapper = 0,
    PeakNits = 1,
    GameNits = 2,
    /// The view heap's slot for a list word with bit 31 set (the layer's
    /// heap view, as the translation names it).
    HeapViewSlot = 3,
    Exposure = 4,
    Highlights = 5,
    Shadows = 6,
    Contrast = 7,
    Saturation = 8,
    HighlightSaturation = 9,
    Blowout = 10,
    Flare = 11,
    HueCorrection = 12,
    GradeStrength = 13,
    Vignette = 14,
    /// Above 0.5: on.
    Flags = 15,
    /// RenoDX's own (tone mapper 5): RenoDRT's white clip (100).
    WhiteClip = 16,
    /// 0 none, 1 sRGB to 2.2, 2 sRGB to 2.4.
    GammaCorrection = 17,
    /// 0 OKLab, 1 ICtCp, 2 darktable UCS.
    HueProcessor = 18,
    /// Above 0.5: per channel.
    PerChannel = 19,
    /// RenoDX's upgrade (tone mappers 5 and 6): its per-channel corrections of the game's graded
    /// colour toward the scene (`renodx::draw::ApplyPerChannelCorrection`), 0 to 1.
    BlowoutRestoration = 20,
    SaturationCorrection = 21,
    GradeHueCorrection = 22,
    /// Above 0.5: RenoDX's upgrade (`UpgradeToneMap` against a neutral RenoDRT to the LUT's own peak);
    /// else composite LUT2 decompression, for an A/B.
    RenoDxUpgrade = 23,
    /// The HDR10 output's dither where the game's own is off, in 10-bit steps (`LARP_HDR_DITHER`, 1; 0 none).
    Dither = 24,
    VignetteOverride = 25,
}

static VALUES: [AtomicU32; LAYER_CONSTANTS_DWORDS as usize] = [const { AtomicU32::new(0) }; LAYER_CONSTANTS_DWORDS as usize];
/// The values the start gave (the variables'), for a setting put back to its default.
static DEFAULTS: [AtomicU32; LAYER_CONSTANTS_DWORDS as usize] = [const { AtomicU32::new(0) }; LAYER_CONSTANTS_DWORDS as usize];
static BRIGHTNESS: AtomicU32 = AtomicU32::new(1.0f32.to_bits());
static BRIGHTNESS_DEFAULT: LazyLock<f32> = LazyLock::new(|| {
    env_f32("LARP_HDR_BRIGHTNESS").unwrap_or(1.0).clamp(0.25, 4.0)
});
static STARTED: std::sync::Once = std::sync::Once::new();

fn env_f32(name: &str) -> Option<f32> {
    std::env::var(name).ok().and_then(|v| v.trim().parse::<f32>().ok()).filter(|v| v.is_finite())
}

/// Returns the shader's curve number, or None for off and unknown names.
pub fn tone_mapper_of(name: &str) -> Option<f32> {
    match name.trim().to_ascii_lowercase().as_str() {
        // By default preserve the game's own curve and grade, so HDR starts with the game's look.
        "vanilla" | "native" | "game" | "default" | "" => Some(0.0),
        "renodrt" | "reference" => Some(1.0),
        "aces" => Some(2.0),
        "dice" | "neutral" => Some(3.0),
        "reinhard" => Some(4.0),
        // clshortfuse/renodx's own RenoDRT and grading (its shader library, `shaders/hdr/renodx`).
        "renodx" | "renodx-renodrt" => Some(5.0),
        // RenoDX's PsychoV-22 (the perceptual preset), with RenoDX's upgrade.
        "psychov" | "psychov-22" | "renodx-psychov" => Some(6.0),
        _ => None,
    }
}

fn put(field: Field, value: f32) {
    VALUES[field as usize].store(value.to_bits(), Relaxed);
}

fn get(field: Field) -> f32 {
    f32::from_bits(VALUES[field as usize].load(Relaxed))
}

/// Read the initial settings from the environment.
fn start() {
    STARTED.call_once(|| {
        let mapper = std::env::var("LARP_HDR_TONEMAP").unwrap_or_default();
        put(Field::ToneMapper, tone_mapper_of(&mapper).unwrap_or(0.0));
        let peak = crate::hdr::peak_override();
        let brightness = *BRIGHTNESS_DEFAULT;
        BRIGHTNESS.store(brightness.to_bits(), Relaxed);
        put(Field::GameNits, env_f32("LARP_HDR_GAME_NITS").unwrap_or(203.0).clamp(40.0, 1000.0));
        for (field, name, default, lo, hi) in [
            (Field::Exposure, "LARP_HDR_EXPOSURE", 1.0, 0.05, 8.0),
            (Field::Highlights, "LARP_HDR_HIGHLIGHTS", 1.0, 0.0, 4.0),
            (Field::Shadows, "LARP_HDR_SHADOWS", 1.0, 0.0, 4.0),
            (Field::Contrast, "LARP_HDR_CONTRAST", 1.0, 0.0, 4.0),
            (Field::Saturation, "LARP_HDR_SATURATION", 1.0, 0.0, 4.0),
            (Field::HighlightSaturation, "LARP_HDR_HIGHLIGHT_SATURATION", 1.0, 0.0, 4.0),
            (Field::Blowout, "LARP_HDR_BLOWOUT", 0.0, 0.0, 1.0),
            (Field::Flare, "LARP_HDR_FLARE", 0.0, 0.0, 1.0),
            (Field::HueCorrection, "LARP_HDR_HUE_CORRECTION", 1.0, 0.0, 1.0),
            (Field::GradeStrength, "LARP_HDR_GRADE_STRENGTH", 1.0, 0.0, 2.0),
        ] {
            put(field, env_f32(name).unwrap_or(default).clamp(lo, hi));
        }
        let vignette_off = vignette_off();
        put(Field::Vignette, initial_vignette(vignette_off, env_f32("LARP_HDR_VIGNETTE")));
        put(Field::WhiteClip, env_f32("LARP_HDR_WHITE_CLIP").unwrap_or(100.0).clamp(1.0, 500.0));
        let gamma = std::env::var("LARP_HDR_GAMMA_CORRECTION").unwrap_or_default();
        put(Field::GammaCorrection, match gamma.trim() { "2.2" | "1" => 1.0, "2.4" | "2" => 2.0, _ => 0.0 });
        let hue = std::env::var("LARP_HDR_HUE_PROCESSOR").unwrap_or_default();
        put(Field::HueProcessor, match hue.trim().to_ascii_lowercase().as_str() { "ictcp" | "1" => 1.0, "dtucs" | "darktable" | "2" => 2.0, _ => 0.0 });
        put(Field::PerChannel, if std::env::var("LARP_HDR_PER_CHANNEL").is_ok_and(|v| v.trim() == "1") { 1.0 } else { 0.0 });
        // RenoDX's upgrade, neutral by default (11 Dec: nothing moved from the game's grade): no blowout
        // restoration, the graded saturation kept, and no hue pull.
        for (field, name, default) in [
            (Field::BlowoutRestoration, "LARP_HDR_BLOWOUT_RESTORATION", 0.0),
            (Field::SaturationCorrection, "LARP_HDR_SATURATION_CORRECTION", 1.0),
            (Field::GradeHueCorrection, "LARP_HDR_GRADE_HUE_CORRECTION", 0.0),
        ] {
            put(field, env_f32(name).unwrap_or(default).clamp(0.0, 1.0));
        }
        put(Field::Dither, env_f32("LARP_HDR_DITHER").unwrap_or(1.0).clamp(0.0, 4.0));
        put(Field::RenoDxUpgrade, if std::env::var("LARP_HDR_RENODX_UPGRADE").is_ok_and(|v| matches!(v.trim(), "0" | "off")) { 0.0 } else { 1.0 });
        put(Field::Flags, if wanted() { 1.0 } else { 0.0 });
        for (d, v) in DEFAULTS.iter().zip(&VALUES) {
            d.store(v.load(Relaxed), Relaxed);
        }
        tracing::info!(
            on = wanted(),
            tone_mapper = get(Field::ToneMapper),
            peak_nits = ?peak,
            brightness,
            "HDR tone mapping before the interface (RenoDX): settings"
        );
    });
}

/// The HDR tone mapping's switches as the start gives them (LMB's `hdr::settings_from`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Settings {
    tonemap: bool,
    join: bool,
    vignette_off: bool,
}

fn bool_flag(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "false" | "no" => Some(false),
        _ => None,
    }
}

fn settings_from(
    hdr_output: bool,
    tonemap: Option<&str>,
    join: Option<&str>,
    vignette: Option<&str>,
    no_vignette: Option<&str>,
    hdr_vignette: Option<&str>,
) -> Settings {
    let tonemap = hdr_output && !tonemap.is_some_and(|v| v.trim().eq_ignore_ascii_case("off"));
    let join = tonemap && !join.is_some_and(|v| v.trim() == "0");
    let vignette_off = match vignette.and_then(bool_flag) {
        Some(on) => !on,
        None => no_vignette.and_then(bool_flag) == Some(true)
            || hdr_vignette.and_then(|v| v.trim().parse::<f32>().ok()) == Some(0.0),
    };
    Settings { tonemap, join, vignette_off }
}

fn settings() -> Settings {
    static SETTINGS: OnceLock<Settings> = OnceLock::new();
    *SETTINGS.get_or_init(|| {
        let get = |name| std::env::var(name).ok();
        settings_from(
            crate::hdr::hdr_enabled(),
            get("LARP_HDR_TONEMAP").as_deref(),
            get("LARP_HDR_JOIN").as_deref(),
            get("LARP_VIGNETTE").as_deref(),
            get("LARP_NO_VIGNETTE").as_deref(),
            get("LARP_HDR_VIGNETTE").as_deref(),
        )
    })
}

/// Whether the tone mapping is asked for: HDR output on and `LARP_HDR_TONEMAP` not `off`.
pub(crate) fn wanted() -> bool {
    settings().tonemap
}

/// Choose the composite shader once. Tag 41 already includes both masks.
/// Tag 43 supplies just the masks when the full HDR join is unavailable.
fn hooks(s: Settings, runtime: Option<&str>) -> (bool, bool) {
    let masks = s.vignette_off || runtime.and_then(bool_flag).unwrap_or(true);
    (HOST_BINDS_LAYER_CONSTANTS && s.join, HOST_BINDS_LAYER_CONSTANTS && !s.join && masks)
}

pub fn join_settings() -> (bool, bool) {
    static HOOKS: OnceLock<(bool, bool)> = OnceLock::new();
    *HOOKS.get_or_init(|| hooks(settings(), std::env::var("LARP_VIGNETTE_RUNTIME").ok().as_deref()))
}

pub fn vignette_switchable_at_runtime() -> bool {
    let (join, masks) = join_settings();
    join || masks
}

fn initial_vignette(off: bool, hdr_strength: Option<f32>) -> f32 {
    if off { 0.0 } else { hdr_strength.unwrap_or(1.0).clamp(0.0, 2.0) }
}

/// Whether screen vignette starts disabled.
pub fn vignette_off() -> bool {
    settings().vignette_off
}

pub fn vignette_strength() -> f32 {
    value(Field::Vignette)
}

pub fn set_vignette_off(off: bool) {
    set(Field::Vignette, f32::from(!off));
}

/// Independent of peak nits, scene paper white and HUD brightness.
pub fn brightness() -> f32 {
    start();
    f32::from_bits(BRIGHTNESS.load(Relaxed))
}

pub fn set_brightness(multiplier: f32) {
    start();
    if multiplier.is_finite() {
        BRIGHTNESS.store(multiplier.clamp(0.25, 4.0).to_bits(), Relaxed);
    }
}

/// F10's launch-default choice restores the original multiplier.
pub fn ask_brightness(value: Option<f64>) {
    let multiplier = value.map(|v| v as f32).filter(|v| v.is_finite());
    set_brightness(multiplier.unwrap_or_else(|| *BRIGHTNESS_DEFAULT));
}

/// Composite variants with both vignette masks. The HDR output helpers are separate.
pub(crate) const COMPOSITE_VARIANTS: &[&str] = &[
    "04162eaed327d750",
    "0d516ef9c316e80e",
    "21da915f3071c7a5",
    "31d25b75128c30a0",
    "5970ee6dbc47ec61",
    "6318f669e4f17d65",
    "7a5b7c591df68abf",
    "7c649c422f6208e4",
    "7e423c68e6346a24",
    "be9c4e3519c1360a",
    "bfd618d6a92d6fbd",
    "edc1d860ca8cdb6f",
];

/// The constants for a draw of a shader that binds them.
pub(crate) fn constants() -> [u32; LAYER_CONSTANTS_DWORDS as usize] {
    start();
    let mut values = VALUES.each_ref().map(|v| v.load(Relaxed));
    values[Field::HeapViewSlot as usize] = larp_shader::emit::heap_view_slot();
    values[Field::PeakNits as usize] = peak_in_use().to_bits();
    let exposure = &mut values[Field::Exposure as usize];
    *exposure = (f32::from_bits(*exposure) * f32::from_bits(BRIGHTNESS.load(Relaxed)))
        .clamp(0.05, 8.0).to_bits();
    // Derive the override from the very same snapshot as the strength.
    // Both masks pass through unchanged at 1.0, including in SDR and bypass.
    let strength = f32::from_bits(values[Field::Vignette as usize]);
    values[Field::VignetteOverride as usize] = f32::from(strength != 1.0).to_bits();
    if !crate::hdr::hdr_enabled() {
        values[Field::Flags as usize] = 0;
    }
    values
}

/// The two TonemapOnly 64^3 compute programs. These use the mqhaji
/// RenoDX.4 layout, independent of the legacy replacement / UI layout.
pub(crate) fn lut_builder(hash: &str) -> bool {
    matches!(hash, "9cf35ba02ea589f6" | "56a4ccd7485ca6c1")
}

static LUT_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn lut_active() -> bool {
    LUT_ACTIVE.load(std::sync::atomic::Ordering::Acquire)
}

pub(crate) fn lut_bound(active: bool, hash: &str, words: &[u32; 36]) {
    if LUT_ACTIVE.swap(active, std::sync::atomic::Ordering::AcqRel) != active {
        tracing::info!(hash, active, mapper = f32::from_bits(words[0]), peak = f32::from_bits(words[1]), white = f32::from_bits(words[2]),
            "RenoDX.4: TonemapOnly 64^3 LUT bound; presentation grade bypassed while active");
    }
}

pub(crate) fn joined(hash: &str) -> bool {
    u64::from_str_radix(hash, 16).is_ok_and(larp_shader::emit::hdr_join::needs_layer_constants)
}

pub(crate) fn layer_words(reno4: bool) -> [u32; 36] {
    if reno4 {
        let active = crate::hdr::is_renodx() && crate::hdr::title_display_info().is_some();
        let mut words = crate::reno4::constants(active, peak_in_use(), crate::hdr::lut_white(), crate::hdr::ui_nits());
        words[3] = larp_shader::emit::heap_view_slot();
        return words;
    }
    let mut words = [0; 36];
    words[..32].copy_from_slice(&constants());
    words
}

/// Changes one setting (the F10 menu); taken at the next draw.
pub fn set(field: Field, value: f32) {
    start();
    match field {
        Field::HeapViewSlot | Field::VignetteOverride => {}
        _ if !value.is_finite() => {}
        Field::PeakNits => crate::hdr::set_peak_nits(Some(value)),
        Field::Vignette => put(field, value.clamp(0.0, 2.0)),
        _ => put(field, value),
    }
}

/// The F10 menu's setting `field` ([`Field`]'s number): `value`, or the
/// start's where `None`. The tone mapper's -1 is off (the game's picture).
pub fn ask(field: u8, value: Option<f64>) {
    start();
    let i = usize::from(field);
    if i > Field::Dither as usize || i == Field::HeapViewSlot as usize {
        return;
    }
    let value = value.map(|v| v as f32).filter(|v| v.is_finite());
    if i == Field::PeakNits as usize {
        crate::hdr::set_peak_nits(value);
        return;
    }
    let Some(v) = value else {
        VALUES[i].store(DEFAULTS[i].load(Relaxed), Relaxed);
        if i == Field::ToneMapper as usize {
            VALUES[Field::Flags as usize].store(DEFAULTS[Field::Flags as usize].load(Relaxed), Relaxed);
        }
        return;
    };
    if i == Field::ToneMapper as usize {
        put(Field::Flags, if v < 0.0 { 0.0 } else { 1.0 });
        put(Field::ToneMapper, v.clamp(0.0, 6.0));
        return;
    }
    if i == Field::Vignette as usize {
        set(Field::Vignette, v);
        return;
    }
    VALUES[i].store(v.to_bits(), Relaxed);
}

/// For the F10 menu: whether the tone mapping runs in this run, and with what.
pub fn status() -> String {
    if !wanted() {
        return "Not in this run: it needs HDR on (and the tone mapper not off) at the start.".to_owned();
    }
    let draws = DRAWS.load(Relaxed);
    let values = constants();
    let peak = f32::from_bits(values[Field::PeakNits as usize]);
    let mapper = ["the game's curve", "RenoDRT", "ACES", "DICE", "Reinhard", "RenoDX (RenoDRT)", "RenoDX (PsychoV-22)"]
        .get(get(Field::ToneMapper).round() as usize)
        .copied()
        .unwrap_or("?");
    if get(Field::Flags) < 0.5 {
        return "Off: the game's own picture.".to_owned();
    }
    if draws == 0 {
        return format!("{mapper} to {peak:.0} nits, waiting for the game's HDR picture.");
    }
    format!("{mapper} to {peak:.0} nits, paper white {:.0}.", f32::from_bits(values[Field::GameNits as usize]))
}

/// The peak the tone mapper takes highlights to now, in nits (the display's where none is set).
pub fn peak_in_use() -> f32 {
    crate::hdr::peak_override().unwrap_or_else(|| {
        crate::hdr::display_baseline().map_or(1000.0, |[_, max, _]| max.clamp(100.0, 10000.0))
    })
}

/// One setting as it stands (the F10 menu); the peak 0 while it is the display's.
pub fn value(field: Field) -> f32 {
    start();
    match field {
        Field::HeapViewSlot => f32::from_bits(larp_shader::emit::heap_view_slot()),
        Field::PeakNits => crate::hdr::peak_override().unwrap_or(0.0),
        Field::VignetteOverride => f32::from(get(Field::Vignette) != 1.0),
        _ => get(field),
    }
}

/// Draws of replacements given the constants, since the start (the log).
pub(crate) static DRAWS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dwords_in_the_shaders_order() {
        assert_eq!(Field::Flags as usize, 15);
        assert!(Field::PerChannel as usize + 1 <= LAYER_CONSTANTS_DWORDS as usize);
        assert_eq!(tone_mapper_of("renodx"), Some(5.0));
        assert_eq!(Field::HeapViewSlot as usize, 3);
        assert_eq!(tone_mapper_of("RenoDRT"), Some(1.0));
        assert_eq!(tone_mapper_of("off"), None);
    }
}

#[cfg(test)]
mod settings_tests {
    use super::{Settings, settings_from};

    #[test]
    fn tone_mapping_needs_hdr_output_and_not_off() {
        let s = |hdr, tonemap, join| settings_from(hdr, tonemap, join, None, None, None);
        assert_eq!(s(false, None, None), Settings { tonemap: false, join: false, vignette_off: false });
        assert_eq!(s(true, None, None), Settings { tonemap: true, join: true, vignette_off: false });
        assert_eq!(s(true, Some(" OFF "), None), Settings { tonemap: false, join: false, vignette_off: false });
        assert_eq!(s(true, Some("renodx"), Some("0")), Settings { tonemap: true, join: false, vignette_off: false });
    }

    #[test]
    fn vignette_override_follows_the_three_switches() {
        let v = |vignette, no, hdr| settings_from(false, None, None, vignette, no, hdr).vignette_off;
        assert!(v(Some("0"), None, None));
        assert!(!v(Some("1"), Some("1"), Some("0")));
        assert!(v(None, Some("on"), None));
        assert!(v(None, None, Some("0.0")));
        assert!(!v(None, None, Some("0.5")));
    }

    #[test]
    fn only_the_mask_hook_runs_in_sdr_or_hdr_bypass() {
        assert!(super::HOST_BINDS_LAYER_CONSTANTS);
        for s in [
            settings_from(false, None, None, None, None, None),
            settings_from(true, Some("off"), None, None, None, None),
            settings_from(true, None, Some("0"), None, None, None),
        ] {
            assert_eq!(super::hooks(s, None), (false, true));
            assert_eq!(super::hooks(s, Some("off")), (false, false));
            assert_eq!(super::hooks(Settings { vignette_off: true, ..s }, Some("0")), (false, true));
        }
        let hdr = settings_from(true, Some("renodx"), None, None, None, None);
        assert_eq!(super::hooks(hdr, None), (true, false));
        assert_eq!(super::hooks(hdr, Some("0")), (true, false));
    }

    #[test]
    fn the_constants_are_32_dwords_at_b13_space50() {
        assert_eq!(super::LAYER_CONSTANTS_REGISTER, 13);
        assert_eq!(super::LAYER_CONSTANTS_SPACE, 50);
        assert_eq!(super::LAYER_CONSTANTS_DWORDS * 4, 128);
        assert_eq!(super::Field::Vignette as usize, 14);
        assert_eq!(super::Field::VignetteOverride as usize, 25);
    }

    #[test]
    fn composite_variants_are_the_shader_join_programs() {
        assert_eq!(super::COMPOSITE_VARIANTS.len(), 12);
        let mut sorted = super::COMPOSITE_VARIANTS.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 12);
        assert!(super::COMPOSITE_VARIANTS.iter().all(|h| h.len() == 16 && u64::from_str_radix(h, 16).is_ok()));
    }

    #[test]
    fn ask_ignores_the_heap_slot_and_out_of_range_fields() {
        let slot = super::value(super::Field::HeapViewSlot);
        super::ask(super::Field::HeapViewSlot as u8, Some(1.0));
        super::ask(200, Some(1.0));
        assert_eq!(super::value(super::Field::HeapViewSlot), slot);
    }
}

#[cfg(test)]
mod vignette_tests {
    use super::*;

    #[test]
    fn live_constants_preserve_join_settings_exposure_and_peak() {
        // Isolate environment, shader selection and live settings from other GPU tests.
        const CHILD: &str = "LARP_TEST_LIVE_TONEMAP";
        if std::env::var_os(CHILD).is_none() {
            for hdr in ["0", "1"] {
                let out = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
                    .env(CHILD, "1")
                    .env("LARP_HDR", hdr)
                    .env("LARP_HDR_TONEMAP", "renodx")
                    .env("LARP_HDR_JOIN", "1")
                    .env("LARP_HDR_VIGNETTE", "0.75")
                    .env("LARP_VIGNETTE", "1")
                    .env("LARP_VIGNETTE_RUNTIME", "1")
                    .env("LARP_HDR_EXPOSURE", "1.5")
                    .env("LARP_HDR_PEAK_NITS", "975")
                    .env("LARP_HDR_BRIGHTNESS", "1.25")
                    .output().unwrap();
                let log = String::from_utf8_lossy(&out.stdout);
                assert!(out.status.success() && log.contains("1 passed;"), "{log}{}", String::from_utf8_lossy(&out.stderr));
            }
            return;
        }
        crate::hdr::publish_hdr_join();
        let hdr = crate::hdr::hdr_enabled();
        assert_eq!(join_settings(), (hdr, !hdr));
        assert!(vignette_switchable_at_runtime());
        let read = |field: Field| f32::from_bits(constants()[field as usize]);
        assert_eq!(read(Field::Flags), f32::from(hdr));
        assert_eq!(read(Field::Exposure), 1.875);
        assert_eq!(constants()[Field::HeapViewSlot as usize], larp_shader::emit::heap_view_slot());
        assert_eq!(vignette_strength(), 0.75);
        set(Field::Vignette, f32::NAN);
        assert_eq!(vignette_strength(), 0.75);
        set(Field::Vignette, 3.0);
        assert_eq!(read(Field::Vignette), 2.0);
        ask(Field::VignetteOverride as u8, Some(0.0));
        assert_eq!(read(Field::VignetteOverride), 1.0);
        for (input, expected) in [(0.0, 0.25), (0.5, 0.5), (1.0, 1.0), (5.0, 4.0)] {
            set_brightness(input);
            assert_eq!(read(Field::Exposure), 1.5 * expected);
            assert_eq!(value(Field::Exposure), 1.5);
            assert_eq!(read(Field::PeakNits), 975.0);
        }
        set_brightness(f32::NAN);
        assert_eq!(brightness(), 4.0);
        ask_brightness(None);
        assert_eq!(brightness(), 1.25);
        ask(Field::PeakNits as u8, Some(50.0));
        assert_eq!(crate::hdr::peak_override(), Some(100.0));
        set(Field::PeakNits, 12_000.0);
        assert_eq!(read(Field::PeakNits), 10_000.0);
        ask(Field::PeakNits as u8, Some(0.0));
        assert_eq!(crate::hdr::peak_override(), None);
        ask(Field::PeakNits as u8, None);
        assert_eq!(read(Field::PeakNits), 975.0);
        ask(Field::ToneMapper as u8, Some(-1.0));
        for off in [false, true, false] {
            set_vignette_off(off);
            assert_eq!(read(Field::Vignette), f32::from(!off));
            assert_eq!(read(Field::VignetteOverride), f32::from(off));
            assert_eq!(read(Field::Flags), 0.0);
            assert_eq!(join_settings(), (hdr, !hdr));
        }
        ask(Field::Vignette as u8, None);
        assert_eq!(read(Field::Vignette), 0.75);
        assert_eq!(read(Field::VignetteOverride), 1.0);
    }

    #[test]
    fn screen_vignette_sets_startup_strength() {
        assert_eq!(initial_vignette(false, None), 1.0);
        assert_eq!(initial_vignette(false, Some(0.25)), 0.25);
        assert_eq!(initial_vignette(true, None), 0.0);
        assert_eq!(initial_vignette(true, Some(0.25)), 0.0);
    }
}
