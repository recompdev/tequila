// Adapted from VODKA v0.8.0 / larp-more-better v0.7.0, GPL-3.0-or-later.
//! HDR10 presentation (`LARP_HDR` or `hdr` in `settings.ini`: `off`, `on` for
//! HDR10, `renodx` for HDR10 with a grading of the scene before the interface
//! is laid over it, `crate::planes`): queries
//! the host display's HDR luminance via `IDXGIOutput6::GetDesc1` for
//! `XDisplayTryEnableHdrMode` and configures the swap chain color space
//! (`DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020`).
//!
//! Ported from Darner / bandaid (`hdr.rs`, GPL-3.0-or-later).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicUsize, Ordering};

use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
    DXGI_FORMAT, DXGI_FORMAT_R10G10B10A2_UNORM,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_HDR_METADATA_HDR10, DXGI_HDR_METADATA_TYPE_HDR10, DXGI_OUTPUT_DESC1,
    IDXGIFactory1, IDXGIOutput6, IDXGISwapChain3, IDXGISwapChain4,
};
use windows::core::Interface;

/// How the last swap chain's HDR10 went, one answer for the title, F10 and
/// what is laid over the picture. From VODKA v0.9.1 (72eb4356, by man4red,
/// and 39d5729d), GPL-3.0-or-later.
const PENDING: u8 = 0;
const NOT_TEN_BIT: u8 = 1;
const REFUSED: u8 = 2;
const ACTIVE: u8 = 3;
static SWAP_CHAIN: AtomicU8 = AtomicU8::new(PENDING);
/// What is asked for, with the numbers `settings.ini` and `LARP_HDR` give.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Mode {
    /// SDR.
    Off = 0,
    /// The title's own HDR10 picture.
    Hdr10 = 1,
    /// HDR10 with the scene graded before the interface (`crate::planes`).
    /// Presented exactly as [`Mode::Hdr10`].
    RenoDx = 2,
}

/// A [`Mode`] given as text, if it is one.
pub fn parse_mode(text: &str) -> Option<Mode> {
    match text.trim().to_ascii_lowercase().as_str() {
        "0" | "off" | "false" | "no" => Some(Mode::Off),
        "1" | "on" | "hdr10" | "true" | "yes" => Some(Mode::Hdr10),
        "2" | "renodx" => Some(Mode::RenoDx),
        _ => None,
    }
}

/// Setting from `settings.ini` (a [`Mode`]'s number).
static HDR_ASKED: AtomicU8 = AtomicU8::new(Mode::Off as u8);

/// Sets the HDR preference from `settings.ini` (before the first HDR query).
pub fn ask(mode: Mode) {
    HDR_ASKED.store(mode as u8, Ordering::Release);
}

/// The HDR output of this run: `LARP_HDR`, else `DARNER_HDR`, else
/// `settings.ini`. Fixed at the first call.
pub fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let var = |name| std::env::var(name).ok();
        // A variable that is no mode stands for off, as it always has.
        if let Some(v) = var("LARP_HDR").or_else(|| var("DARNER_HDR")) {
            return parse_mode(&v).unwrap_or(Mode::Off);
        }
        match HDR_ASKED.load(Ordering::Acquire) {
            1 => Mode::Hdr10,
            2 => Mode::RenoDx,
            _ => Mode::Off,
        }
    })
}

/// Whether HDR10 output is asked for, graded or not.
pub fn wanted() -> bool {
    mode() != Mode::Off
}

/// Whether the scene is graded before the interface ([`Mode::RenoDx`]).
pub fn is_renodx() -> bool {
    mode() == Mode::RenoDx
}

/// [`wanted`], by its older name.
pub fn hdr_enabled() -> bool {
    wanted()
}

/// Keep both vignette masks available for live edits. Call once during
/// shader replacement startup, before translation or opening the shader cache.
pub fn publish_hdr_join() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let (join, vignette_hook) = crate::tonemap::join_settings();
        if join || vignette_hook {
            crate::shader_cache::ask_vignette(true);
        }
        // Coordinator: call larp_shader::emit::hdr_join::set(join, vignette_hook) here once the translator is public.
    });
}

/// The host side of the RenoDX HDR join (`LARP_RENODX=1`; default off), the same strict
/// gate as larp-shader's `hdr_join::renodx_enabled`: whether `crate::pipeline::host` looks
/// for the layer's constants (`b13 space50`) in a pipeline's DXIL and gives it their root
/// CBV, which `crate::draw` fills. Off, no DXIL is read and every root signature, PSO and
/// bind is as without RenoDX.
pub(crate) fn renodx_host() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    is_renodx() || *ON.get_or_init(|| renodx_asked(std::env::var("LARP_RENODX").ok().as_deref()))
}

fn renodx_asked(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

/// Whether the swap chain is currently presenting in HDR10 (PQ / BT.2020).
pub fn hdr_active() -> bool {
    SWAP_CHAIN.load(Ordering::Relaxed) == ACTIVE
}

/// [`display_info`] for the title, which chooses its picture's format by it:
/// none once the swap chain refused HDR10, so the title draws SDR instead of
/// an HDR picture shown as SDR.
pub fn title_display_info() -> Option<[f32; 3]> {
    title_info(display_info()?, SWAP_CHAIN.load(Ordering::Relaxed))
}

fn title_info(info: [f32; 3], state: u8) -> Option<[f32; 3]> {
    (state != REFUSED).then_some(info)
}

/// A refusal is remembered over the SDR pictures it leads to. The next 10-bit
/// picture asks the display again.
fn chain_after(before: u8, display: bool, ten_bit: bool, ok: bool) -> u8 {
    match (display, ten_bit, ok) {
        (false, ..) => PENDING,
        (true, true, true) => ACTIVE,
        (true, true, false) => REFUSED,
        (true, false, _) if before == REFUSED => REFUSED,
        (true, false, _) => NOT_TEN_BIT,
    }
}

/// Status string for the in-game F10 settings menu.
pub fn status() -> String {
    status_text(SWAP_CHAIN.load(Ordering::Relaxed), mode(), display_baseline().is_some(), paper_white())
}

fn status_text(state: u8, asked: Mode, display: bool, paper_white: f32) -> String {
    match state {
        ACTIVE if asked == Mode::RenoDx => format!("Active: RenoDX HDR (paper white {paper_white:.0} nits)."),
        ACTIVE => format!("Active: HDR10 (paper white {paper_white:.0} nits)."),
        REFUSED => "The display refused HDR10 (running SDR). Restart to try again.".into(),
        _ if asked == Mode::Off => String::new(),
        _ if !display => "Windows HDR was off when the game started. Turn it on, then restart the game.".into(),
        NOT_TEN_BIT => "The current picture is not 10-bit (running SDR).".into(),
        _ => String::new(),
    }
}

/// SDR UI paper white brightness in nits on an HDR10 output, 80..=500:
/// `LARP_HDR_PAPER_WHITE`, else the `hdr_paper_white` setting, else
/// `DARNER_HDR_PAPER_WHITE`, else 150. Read at every use, so a change from
/// the F10 menu shows from the next frame.
pub fn paper_white() -> f32 {
    paper_white_asked().unwrap_or(150.0)
}

// The scene and the HUD have distinct reference whites in RenoDX.
static UI_NITS: AtomicU32 = AtomicU32::new(203.0f32.to_bits());

pub fn ask_ui_nits(value: Option<f32>) {
    let white = value.filter(|n| n.is_finite()).unwrap_or(203.0).clamp(48.0, 500.0);
    if UI_NITS.swap(white.to_bits(), Ordering::Relaxed) != white.to_bits() {
        tracing::info!(white, "RenoDX.4 HUD brightness changed");
    }
}

pub fn ui_nits() -> f32 {
    f32::from_bits(UI_NITS.load(Ordering::Relaxed))
}

/// The reference maps scene diffuse white to 203 nits absent an override.
pub(crate) fn lut_white() -> f32 {
    paper_white_asked().unwrap_or(203.0)
}

fn paper_white_asked() -> Option<f32> {
    let (larp, darner) = paper_white_env();
    let asked = match PAPER_WHITE_ASKED.load(Ordering::Relaxed) {
        0 => None,
        bits => Some(f32::from_bits(bits)),
    };
    larp.or(asked).or(darner)
}

/// Where the title keeps how bright it draws white in its interface on an
/// HDR output, in nits (0: not known for this build).
static TITLE_WHITE_AT: AtomicUsize = AtomicUsize::new(0);

/// `at` is where the title's image holds that brightness.
///
/// # Safety
/// `at` must be an aligned `u32` that stays mapped as long as the process runs.
pub unsafe fn title_white_at(at: usize) {
    TITLE_WHITE_AT.store(at, Ordering::Release);
}

/// The title's own, which follows the peak brightness, the brightness and the
/// black level set for it; within what it takes itself (70 to 1200).
fn title_white() -> Option<f32> {
    let at = TITLE_WHITE_AT.load(Ordering::Acquire);
    // SAFETY: an aligned `u32` mapped for good ([`title_white_at`]).
    let nits = if at == 0 { 0 } else { unsafe { (at as *const u32).read_volatile() } };
    (70..=1200).contains(&nits).then_some(nits as f32)
}

/// How bright white in the title's interface is where its plane is laid over
/// the picture as the title does it itself (`crate::planes::in_light`): what
/// is asked for ([`paper_white`]), else the title's own, else 150.
pub(crate) fn interface_white() -> f32 {
    let (asked, title) = (paper_white_asked(), title_white());
    let white = asked.or(title).unwrap_or(150.0);
    static SAID: AtomicU32 = AtomicU32::new(0);
    if SAID.swap(white.to_bits(), Ordering::Relaxed) != white.to_bits() {
        tracing::info!(white, ?asked, ?title, "present planes: nits of the interface's white, laid over the HDR10 picture in light");
    }
    white
}

fn paper_white_env() -> (Option<f32>, Option<f32>) {
    static ENV: OnceLock<(Option<f32>, Option<f32>)> = OnceLock::new();
    *ENV.get_or_init(|| {
        let var = |name| std::env::var(name).ok().as_deref().and_then(parse_paper_white);
        (var("LARP_HDR_PAPER_WHITE"), var("DARNER_HDR_PAPER_WHITE"))
    })
}

/// Preserve the model's pre-slider exposure for the whole run. A live HUD
/// adjustment must not change the neural renderer's input or its history.
pub(crate) fn scene_paper_white() -> f32 {
    let (larp, darner) = paper_white_env();
    larp.or(darner).unwrap_or(150.0)
}

/// The paper white asked for by `settings.ini` or the F10 menu, as `f32`
/// bits (`0`: none).
static PAPER_WHITE_ASKED: AtomicU32 = AtomicU32::new(0);

/// Sets the paper white from `settings.ini` or the F10 menu (`None`: the
/// default). `LARP_HDR_PAPER_WHITE` wins over it.
pub fn ask_paper_white(nits: Option<f32>) {
    let bits = nits.and_then(held_paper_white).map_or(0, f32::to_bits);
    PAPER_WHITE_ASKED.store(bits, Ordering::Relaxed);
}

/// A paper white given as text: a finite number of nits, held to 80..=500.
pub fn parse_paper_white(text: &str) -> Option<f32> {
    text.trim().parse::<f32>().ok().and_then(held_paper_white)
}

fn held_paper_white(nits: f32) -> Option<f32> {
    nits.is_finite().then(|| nits.clamp(80.0, 500.0))
}

/// SMPTE ST 2084 constants.
const PQ_M1: f64 = 2610.0 / 16384.0;
const PQ_M2: f64 = 2523.0 / 4096.0 * 128.0;
const PQ_C1: f64 = 3424.0 / 4096.0;
const PQ_C2: f64 = 2413.0 / 4096.0 * 32.0;
const PQ_C3: f64 = 2392.0 / 4096.0 * 32.0;

/// Linear BT.709 to linear BT.2020 (rows applied to a column r, g, b).
pub(crate) const P709_TO_P2020: [[f64; 3]; 3] = [
    [0.6274039, 0.3292830, 0.0433131],
    [0.0690973, 0.9195404, 0.0113623],
    [0.0163914, 0.0880133, 0.8955953],
];

/// SMPTE ST 2084 inverse EOTF: nits (0 to 10000) to the 0 to 1 PQ signal.
pub(crate) fn pq_encode(nits: f64) -> f64 {
    let y = if nits.is_finite() { nits.clamp(0.0, 10000.0) / 10000.0 } else { 0.0 };
    let p = y.powf(PQ_M1);
    ((PQ_C1 + PQ_C2 * p) / (1.0 + PQ_C3 * p)).powf(PQ_M2)
}

/// An SDR colour (8-bit, gamma 2.2, BT.709) as an R10G10B10A2 word on an
/// HDR10 output: BT.2020 in PQ, its white at `white` nits.
pub(crate) fn pq_word([r, g, b]: [u8; 3], white: f32) -> u32 {
    let lin = [r, g, b].map(|c| (f64::from(c) / 255.0).powf(2.2));
    let code = |row: &[f64; 3]| {
        let l = row[0] * lin[0] + row[1] * lin[1] + row[2] * lin[2];
        (pq_encode(l * f64::from(white)) * 1023.0).round() as u32
    };
    let [cr, cg, cb] = P709_TO_P2020.each_ref().map(code);
    cr | cg << 10 | cb << 20 | 3 << 30
}

/// The display to go by: the first output (of any card) in HDR, else the first.
fn output_desc() -> Option<DXGI_OUTPUT_DESC1> {
    let mut all = Vec::new();
    // SAFETY: DXGI calls on interfaces we own.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        for a in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(a) else { break };
            for o in 0.. {
                let Ok(output) = adapter.EnumOutputs(o) else { break };
                all.extend(output.cast::<IDXGIOutput6>().ok().and_then(|o6| o6.GetDesc1().ok()));
            }
        }
    }
    let picked = pick_output(&all, |d| d.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020)?;
    Some(all[picked])
}

fn pick_output<T>(all: &[T], hdr: impl Fn(&T) -> bool) -> Option<usize> {
    all.iter().position(hdr).or((!all.is_empty()).then_some(0))
}

fn metadata([min, max, max_full]: [f32; 3]) -> DXGI_HDR_METADATA_HDR10 {
    let xy = |x: f64, y: f64| [(x * 50000.0).round() as u16, (y * 50000.0).round() as u16];
    let nits = |n: f32| n.clamp(0.0, 10000.0).round() as u16;
    let [r,g,b] = if is_renodx() {crate::reno4::primaries()} else {[[0.708,0.292],[0.170,0.797],[0.131,0.046]]};
    DXGI_HDR_METADATA_HDR10 {
        RedPrimary: xy(r[0],r[1]),
        GreenPrimary: xy(g[0],g[1]),
        BluePrimary: xy(b[0],b[1]),
        WhitePoint: xy(0.3127, 0.3290),
        MaxMasteringLuminance: max.clamp(0.0, 10000.0).round() as u32,
        MinMasteringLuminance: (min.clamp(0.0, 1.0) * 10000.0).round() as u32,
        MaxContentLightLevel: nits(max),
        MaxFrameAverageLightLevel: nits(max_full),
    }
}

// Adapted from larp-more-better v0.7.0, GPL-3.0-or-later (862f596).
// Zero bits restore the launch value. Auto explicitly bypasses LARP_HDR_PEAK_NITS.
const PEAK_AUTO: u32 = u32::MAX;
static PEAK_SET: AtomicU32 = AtomicU32::new(0);

fn peak_nits(nits: f32) -> Option<f32> {
    (nits.is_finite() && nits > 0.0).then(|| nits.clamp(100.0, 10_000.0))
}

/// Set the ceiling in nits for both the tone mapper and HDR display queries.
/// Some(0) follows the display (including LARP_HDR_MAX_NITS), None restores launch.
pub fn set_peak_nits(nits: Option<f32>) {
    let bits = match nits {
        Some(0.0) => PEAK_AUTO,
        Some(value) => peak_nits(value).map_or(0, f32::to_bits),
        None => 0,
    };
    PEAK_SET.store(bits, Ordering::Relaxed);
}

pub(crate) fn peak_override() -> Option<f32> {
    static LAUNCH: OnceLock<Option<f32>> = OnceLock::new();
    match PEAK_SET.load(Ordering::Relaxed) {
        PEAK_AUTO => None,
        0 => *LAUNCH.get_or_init(|| {
            peak_nits(std::env::var("LARP_HDR_PEAK_NITS").ok()?.trim().parse().ok()?)
        }),
        bits => Some(f32::from_bits(bits)),
    }
}

/// Cache the expensive DXGI query, never a menu preview.
pub(crate) fn display_baseline() -> Option<[f32; 3]> {
    static INFO: OnceLock<Option<[f32; 3]>> = OnceLock::new();
    *INFO.get_or_init(|| {
        if !hdr_enabled() {
            return None;
        }
        let Some(d) = output_desc() else {
            tracing::warn!("HDR: could not query DXGI output; falling back to SDR");
            return None;
        };
        tracing::info!(
            color_space = d.ColorSpace.0,
            min_nits = d.MinLuminance,
            max_nits = d.MaxLuminance,
            max_full_nits = d.MaxFullFrameLuminance,
            "HDR display output queried via DXGI"
        );
        if d.ColorSpace != DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 {
            tracing::warn!(
                color_space = d.ColorSpace.0,
                "HDR: Windows display is not in HDR mode; falling back to SDR"
            );
            return None;
        }
        let override_max = std::env::var("LARP_HDR_MAX_NITS")
            .or_else(|_| std::env::var("DARNER_HDR_MAX_NITS"))
            .ok()
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|n| n.is_finite() && *n > 0.0)
            .map(|n| n.clamp(200.0, 10_000.0));
        let min = if d.MinLuminance > 0.0 && d.MinLuminance.is_finite() {
            d.MinLuminance
        } else {
            0.001
        };
        let max = if d.MaxLuminance > 100.0 && d.MaxLuminance.is_finite() {
            d.MaxLuminance
        } else {
            1000.0
        };
        let max_full = if d.MaxFullFrameLuminance > 100.0 && d.MaxFullFrameLuminance.is_finite() {
            d.MaxFullFrameLuminance
        } else {
            max
        };
        // Preserve the raw full-frame limit so raising the peak after a low
        // launch ceiling can recover the display's original capability.
        Some([min, override_max.unwrap_or(max), max_full])
    })
}

/// Host display HDR luminance `[min, max, max_full_frame]` in nits when
/// HDR10 is opted in and the Windows display is in HDR mode.
pub fn display_info() -> Option<[f32; 3]> {
    Some(with_peak(display_baseline()?, peak_override()))
}

fn with_peak([min, max, full]: [f32; 3], peak: Option<f32>) -> [f32; 3] {
    let peak = peak.unwrap_or(max);
    [min, peak, full.min(peak)]
}

/// Configures the swap chain color space for HDR10 when HDR10 is active
/// and the back buffer is 10-bit (`DXGI_FORMAT_R10G10B10A2_UNORM`).
pub(crate) fn apply_swap_chain(swap_chain: &IDXGISwapChain3, format: DXGI_FORMAT) {
    let display = display_info();
    let ten_bit = format == DXGI_FORMAT_R10G10B10A2_UNORM;
    let want_hdr = display.is_some() && ten_bit;
    let cs = if want_hdr {
        DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020
    } else {
        DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709
    };
    // The title draws SDR for the rest of the run after a refusal, so one
    // passing failure must not decide it.
    let set = || unsafe { swap_chain.SetColorSpace1(cs) }.is_ok();
    let ok = set() || (want_hdr && set());
    let before = SWAP_CHAIN.load(Ordering::Relaxed);
    SWAP_CHAIN.store(chain_after(before, display.is_some(), ten_bit, ok), Ordering::Relaxed);
    if want_hdr {
        if ok {
            if let Some(info) = display {
                send_metadata(swap_chain, info, true);
            }
            tracing::info!(
                paper_white = paper_white(),
                "swap chain: HDR10 (DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020) active"
            );
        } else {
            tracing::warn!("swap chain: SetColorSpace1(HDR10) failed; presenting SDR");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdr_peak_changes_bound_full_frame_metadata_without_losing_the_display_limit() {
        let display = [0.001, 600.0, 400.0];
        assert_eq!(with_peak(display, None), display);
        let low = with_peak(display, Some(200.0));
        assert_eq!(low, [0.001, 200.0, 200.0]);
        assert_eq!(metadata(low).MaxFrameAverageLightLevel, 200);
        assert_eq!(with_peak(display, Some(1200.0)), [0.001, 1200.0, 400.0]);
        for n in [0.0, -1.0, f32::INFINITY, f32::NAN] {
            assert_eq!(peak_nits(n), None);
        }
    }

    #[test]
    fn pq_ends_and_order() {
        assert!(pq_encode(0.0) < 1e-5);
        assert!((pq_encode(10000.0) - 1.0).abs() < 1e-9);
        let mut last = -1.0;
        for n in [0.0, 0.1, 1.0, 80.0, 203.0, 1000.0, 4000.0, 10000.0] {
            let v = pq_encode(n);
            assert!(v > last);
            last = v;
        }
        assert_eq!(pq_encode(f64::NAN), pq_encode(0.0));
        assert_eq!(pq_encode(20000.0), pq_encode(10000.0));
    }

    #[test]
    fn pq_matches_st_2084() {
        for (nits, code) in [(80.0, 497), (100.0, 520), (203.0, 594), (400.0, 668), (1000.0, 769), (10000.0, 1023)] {
            assert_eq!((pq_encode(nits) * 1023.0).round() as u32, code, "{nits} nits");
        }
    }

    #[test]
    fn panel_white_is_paper_white_and_black_is_black() {
        let white = pq_word([255, 255, 255], 203.0);
        assert_eq!(white >> 30, 3);
        for channel in [white & 1023, (white >> 10) & 1023, (white >> 20) & 1023] {
            assert_eq!(channel, 594);
        }
        assert_eq!(pq_word([0, 0, 0], 203.0), 3 << 30);
    }

    #[test]
    fn a_refusal_holds_until_a_ten_bit_picture_asks_again() {
        let info = [0.001, 1000.0, 400.0];
        assert_eq!(title_info(info, PENDING), Some(info));
        let startup = chain_after(PENDING, true, false, true);
        assert_eq!(startup, NOT_TEN_BIT);
        assert_eq!(title_info(info, startup), Some(info));
        let refused = chain_after(startup, true, true, false);
        assert_eq!(title_info(info, refused), None);
        let fallback = chain_after(refused, true, false, true);
        assert_eq!(title_info(info, fallback), None);
        let recovered = chain_after(fallback, true, true, true);
        assert_eq!(recovered, ACTIVE);
        assert_eq!(title_info(info, recovered), Some(info));
        assert_eq!(chain_after(recovered, true, true, false), REFUSED);
        assert_eq!(chain_after(recovered, true, false, true), NOT_TEN_BIT);
        assert_eq!(chain_after(refused, false, true, true), PENDING);
    }

    #[test]
    fn hdr_status_says_why_hdr10_is_not_active() {
        assert_eq!(status_text(ACTIVE, Mode::Hdr10, true, 203.0), "Active: HDR10 (paper white 203 nits).");
        assert_eq!(status_text(ACTIVE, Mode::RenoDx, true, 203.0), "Active: RenoDX HDR (paper white 203 nits).");
        for asked in [Mode::Hdr10, Mode::RenoDx] {
            assert!(status_text(REFUSED, asked, true, 203.0).contains("refused"));
            assert!(status_text(PENDING, asked, false, 203.0).contains("Windows HDR was off"));
            assert!(status_text(NOT_TEN_BIT, asked, true, 203.0).contains("not 10-bit"));
            assert_eq!(status_text(PENDING, asked, true, 203.0), "");
        }
        assert_eq!(status_text(NOT_TEN_BIT, Mode::Off, false, 203.0), "");
    }

    #[test]
    fn an_hdr_display_is_picked_before_the_first() {
        assert_eq!(pick_output(&[false, true, true], |&h| h), Some(1));
        assert_eq!(pick_output(&[false, false], |&h| h), Some(0));
        assert_eq!(pick_output::<bool>(&[], |&h| h), None);
    }

    #[test]
    fn the_three_modes_are_asked_for_by_word_or_number() {
        for v in ["1", "1 ", " 1", "on", "ON", "true", "hdr10", "HDR10"] {
            assert_eq!(parse_mode(v), Some(Mode::Hdr10), "{v:?}");
        }
        for v in ["0", " 0 ", "off", "false"] {
            assert_eq!(parse_mode(v), Some(Mode::Off), "{v:?}");
        }
        for v in ["2", " renodx ", "RenoDX"] {
            assert_eq!(parse_mode(v), Some(Mode::RenoDx), "{v:?}");
        }
        for v in ["", "3", "bright"] {
            assert_eq!(parse_mode(v), None, "{v:?}");
        }
    }

    #[test]
    fn the_variable_wins_and_both_hdr_modes_ask_for_hdr10() {
        const CHILD: &str = "LARP_TEST_HDR_MODE";
        let Ok(expected) = std::env::var(CHILD) else {
            for (var, asked, expected) in [
                (Some("off"), "2", "Off"), (Some("0"), "1", "Off"), (Some("nonsense"), "2", "Off"),
                (Some("on"), "0", "Hdr10"), (Some("hdr10"), "2", "Hdr10"), (Some("1"), "0", "Hdr10"),
                (Some("renodx"), "0", "RenoDx"), (Some("2"), "1", "RenoDx"),
                (None, "0", "Off"), (None, "1", "Hdr10"), (None, "2", "RenoDx"),
            ] {
                let mut child = std::process::Command::new(std::env::current_exe().unwrap());
                child
                    .args(["--exact", "hdr::tests::the_variable_wins_and_both_hdr_modes_ask_for_hdr10"])
                    .env(CHILD, expected)
                    .env("LARP_TEST_HDR_ASKED", asked)
                    .env_remove("DARNER_HDR")
                    .env_remove("LARP_HDR");
                if let Some(var) = var {
                    child.env("LARP_HDR", var);
                }
                assert!(child.output().unwrap().status.success(), "{var:?} over {asked}: {expected}");
            }
            return;
        };
        ask(parse_mode(&std::env::var("LARP_TEST_HDR_ASKED").unwrap()).unwrap());
        assert_eq!(format!("{:?}", mode()), expected);
        assert_eq!(wanted(), expected != "Off");
        assert_eq!(hdr_enabled(), wanted());
        assert_eq!(is_renodx(), expected == "RenoDx");
    }

    #[test]
    fn renodx_host_is_strictly_opt_in() {
        // Matches larp-shader's `hdr_join::renodx_enabled`: only `1` turns it on.
        for v in [None, Some(""), Some("0"), Some("on"), Some("true"), Some("yes"), Some("2")] {
            assert!(!renodx_asked(v), "{v:?} leaves RenoDX off");
        }
        for v in ["1", " 1", "1 "] {
            assert!(renodx_asked(Some(v)), "{v:?} turns it on");
        }
        if std::env::var_os("LARP_RENODX").is_none() {
            assert!(!renodx_host(), "unset: the host binds nothing for RenoDX");
        }
    }

    #[test]
    fn paper_white_follows_the_setting_and_is_held_in_range() {
        for (text, nits) in [("203", Some(203.0)), (" 40 ", Some(80.0)), ("1000", Some(500.0))] {
            assert_eq!(parse_paper_white(text), nits, "{text:?}");
        }
        for text in ["", "bright", "NaN", "inf"] {
            assert_eq!(parse_paper_white(text), None, "{text:?}");
        }
        if std::env::var_os("LARP_HDR_PAPER_WHITE").is_some() || std::env::var_os("DARNER_HDR_PAPER_WHITE").is_some() {
            return;
        }
        for (asked, nits) in [(Some(203.0), 203.0), (Some(1e9), 500.0), (Some(f32::NAN), 150.0), (None, 150.0)] {
            ask_paper_white(asked);
            assert_eq!(paper_white(), nits, "{asked:?}");
            assert_eq!(scene_paper_white(), 150.0);
        }
        // The interface alone: what is asked for, else the title's own.
        static TITLE: AtomicU32 = AtomicU32::new(0);
        assert_eq!(interface_white(), 150.0, "a build whose own is not known");
        // SAFETY: a static.
        unsafe { title_white_at(TITLE.as_ptr() as usize) };
        for (title, asked, nits) in [
            (465, None, 465.0),
            (465, Some(203.0), 203.0),
            (69, None, 150.0),
            (1201, None, 150.0),
            (1200, None, 1200.0),
            (0, None, 150.0),
        ] {
            TITLE.store(title, Ordering::Relaxed);
            ask_paper_white(asked);
            assert_eq!(interface_white(), nits, "{title} {asked:?}");
            assert_eq!(paper_white(), asked.unwrap_or(150.0), "the panels stay as they are");
        }
        ask_paper_white(None);
        // SAFETY: 0 is none.
        unsafe { title_white_at(0) };
    }
}

static PREPARE_RENO4: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn keep_join(hash: &str) -> bool {
    PREPARE_RENO4.load(Ordering::Relaxed) && crate::tonemap::joined(hash)
}

/// Select the translated versions before any shader cache is opened.
pub fn prepare_ui_blit(enabled: bool) {
    PREPARE_RENO4.store(enabled, Ordering::Relaxed);
}

pub(crate) fn gamut() -> Option<[f32; 9]> {
    let d = output_desc()?;
    if d.ColorSpace != DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 { return None; }
    crate::reno4::matrix(d.RedPrimary, d.GreenPrimary, d.BluePrimary)
}

pub(crate) fn refresh_metadata(swap_chain: &IDXGISwapChain3) {
    if is_renodx() && hdr_active() && let Some(info) = display_info() {
        send_metadata(swap_chain, info, false);
    }
}

fn send_metadata(swap_chain: &IDXGISwapChain3, mut info: [f32; 3], force: bool) {
    static LAST: AtomicU32 = AtomicU32::new(0);
    if is_renodx() {
        info = with_peak(info, Some(crate::reno4::effective_peak(info[1])));
    }
    let key = (info[1].round() as u32) << 2 | crate::reno4::gamut_target();
    if LAST.swap(key, Ordering::Relaxed) == key && !force { return; }
    if let Ok(sc4) = swap_chain.cast::<IDXGISwapChain4>() {
        let m = metadata(info);
        // SAFETY: our live swap chain; the struct's own bytes (plain integers).
        let set = unsafe {
            let bytes = std::slice::from_raw_parts(
                std::ptr::from_ref(&m).cast::<u8>(),
                std::mem::size_of_val(&m),
            );
            sc4.SetHDRMetaData(DXGI_HDR_METADATA_TYPE_HDR10, Some(bytes))
        };
        if let Err(e) = set {
            tracing::debug!(error = %e, "swap chain: HDR10 metadata not set");
        }
    }
}
