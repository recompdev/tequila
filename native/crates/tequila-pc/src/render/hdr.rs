//! The picture for a screen in HDR (`docs/PC_RENDER.md`, "HDR").
//!
//! The engine asks once, as it starts, whether its picture goes out in high dynamic range, and how dark and bright the screen gets. It is told so if
//! the player wants it (`hdr`) and Windows has HDR on for the screen the window is on; Windows' own switch is only read. From then on the window's
//! buffers have ten bits a colour in PQ over BT.2020, for as long as the program runs: what the engine makes for an ordinary screen is brought there by
//! the present's shader. From Darner's `hdr.rs` (GPL-3.0-or-later).
//!
//! Windows or the screen may refuse those buffers all the same. Then the window is an ordinary one, what the engine makes for a bright screen is brought
//! to it by the same shader, and [`status`] says why, as in Tequila (`crates/larp-gpu/src/hdr.rs`, from which the refusal and the title's own white are;
//! the interface laid as light is from its `planes.rs`).
pub(crate) mod dolby;

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering::Relaxed};

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::Interface;
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;

use crate::system::window;

/// What the player wants of it. Both kinds of HDR have the same window: HDR10, BT.2020 with PQ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    /// The picture as the game grades it.
    Hdr10,
    /// The same, with the highlights rolled off toward the screen's peak as RenoDX does it (`screen.hlsl`).
    RenoDx,
}

impl Mode {
    /// The one that a value of the setting `hdr` stands for.
    pub(crate) fn of(value: Option<f64>) -> Self {
        match value {
            Some(1.0) => Self::Hdr10,
            Some(2.0) => Self::RenoDx,
            _ => Self::Off,
        }
    }
}

static MODE: AtomicU8 = AtomicU8::new(Mode::Off as u8);
/// What the engine was told: the screen's darkest, its brightest, and that all over, in nits; none: an ordinary screen.
static TOLD: OnceLock<Option<[f32; 3]>> = OnceLock::new();

/// What the player wants. It counts if it comes before the engine asks.
pub(crate) fn set(mode: Mode) {
    MODE.store(mode as u8, Relaxed);
}

pub fn mode() -> Mode {
    Mode::of(Some(f64::from(MODE.load(Relaxed))))
}

/// Whether the window should have HDR10, whichever way the picture is graded.
pub(crate) fn wanted() -> bool {
    mode() != Mode::Off
}

/// Whether the picture gets RenoDX's curve.
pub fn is_renodx() -> bool {
    mode() == Mode::RenoDx
}

/// The brightest that the engine was told of, in nits.
pub(super) fn peak() -> f32 {
    told().map_or(1000.0, |[_, most, _]| most)
}

/// Cache the display probe, not the answer after a swap-chain refusal.
pub(crate) fn asked() -> Option<[f32; 3]> {
    let range = *TOLD.get_or_init(|| {
        if !wanted() {
            tracing::info!("HDR: off (the setting `hdr`)");
            return None;
        }
        match its_screen().and_then(|screen| {
            let range = range(&screen)?;
            let _ = GAMUT.set(crate::reno4::matrix(screen.RedPrimary, screen.GreenPrimary, screen.BluePrimary));
            Ok(range)
        }) {
            Ok(all) => {
                let [least, most, whole] = all;
                tracing::info!("HDR: on; the screen goes from {least} to {most} nits, {whole} all over");
                Some(all)
            }
            Err(why) => {
                tracing::warn!("HDR: the picture stays an ordinary one: {why}");
                None
            }
        }
    });
    title_range(range, WINDOW.load(Relaxed))
}

// As in larp-gpu's hdr::title_display_info, the title and the presentation path must agree.
fn title_range(range: Option<[f32; 3]>, window: u8) -> Option<[f32; 3]> {
    range.filter(|_| window != REFUSED)
}

fn told() -> Option<[f32; 3]> {
    TOLD.get().copied().flatten()
}

/// What became of the window's buffers.
static WINDOW: AtomicU8 = AtomicU8::new(NOT_YET);
const NOT_YET: u8 = 0;
const SHOWS: u8 = 1;
const REFUSED: u8 = 2;

/// Whether the window shows it.
pub(crate) fn on() -> bool {
    title_range(told(), WINDOW.load(Relaxed)).is_some()
}

/// How it stands, for whoever shows it; empty: there is nothing to say.
pub(crate) fn status() -> String {
    said(WINDOW.load(Relaxed), mode(), TOLD.get().map(Option::is_some), white())
}

fn said(window: u8, mode: Mode, told: Option<bool>, white: f32) -> String {
    match (window, told) {
        (SHOWS, _) if mode == Mode::RenoDx => format!("Active: RenoDX HDR (paper white {white:.0} nits)."),
        (SHOWS, _) => format!("Active: HDR10 (paper white {white:.0} nits)."),
        (REFUSED, _) => "The display refused HDR10 (running SDR). Restart to try again.".into(),
        (_, Some(false)) if mode != Mode::Off => "Windows HDR was off when the game started. Turn it on, then restart the game.".into(),
        _ => String::new(),
    }
}

/// The format of the window's buffers for a picture of `format`.
pub(super) fn buffers(format: DXGI_FORMAT) -> DXGI_FORMAT {
    if on() { DXGI_FORMAT_R10G10B10A2_UNORM } else { format }
}

/// A refusal survives SDR buffers. A new ten-bit chain can try again, as in larp-gpu's hdr::apply_swap_chain.
pub(super) fn dress(swap: &IDXGISwapChain3, format: DXGI_FORMAT) -> bool {
    let Some(range) = told().filter(|_| format == DXGI_FORMAT_R10G10B10A2_UNORM) else { return false };
    // SAFETY: plain calls on the window's buffers; the description lives for the call.
    unsafe {
        // (One failure that passes must not decide it for the whole run.)
        let take = || swap.SetColorSpace1(DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020);
        if let Err(e) = take().or_else(|_| take()) {
            tracing::warn!("HDR: the window does not take its colours: {e}; presenting SDR");
            WINDOW.store(REFUSED, Relaxed);
            // (What it had may be left from before.)
            let _ = swap.SetColorSpace1(DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            return false;
        }
        WINDOW.store(SHOWS, Relaxed);
        send_metadata(swap, range, true);
    }
    if is_renodx() {
        let words = layer_constants();
        tracing::info!("RenoDX.4 mapper {}: PQ BT.2020, scene white {} nits, peak {} nits, HUD {} nits", crate::reno4::mapper(), f32::from_bits(words[2]), f32::from_bits(words[1]), f32::from_bits(words[13]));
    } else {
        tracing::info!("HDR: the window shows HDR10 (PQ, BT.2020), white of the interface at {} nits", white());
    }
    true
}

// Refresh the HDR10 declaration when F10 changes the display gamut or peak.
fn send_metadata(swap: &IDXGISwapChain3, mut range: [f32; 3], force: bool) {
    static LAST: AtomicU32 = AtomicU32::new(0);
    let reno = is_renodx();
    if reno {
        range[1] = f32::from_bits(layer_constants()[1]);
        range[2] = range[2].min(range[1]);
    }
    let key = (range[1].round() as u32) << 2 | crate::reno4::gamut_target();
    if !force && LAST.load(Relaxed) == key {
        return;
    }
    LAST.store(key, Relaxed);
    let (kind, mut of) = told_of(dolby::engaged(|| its_screen().ok().map(|screen| screen.DeviceName)), range);
    if reno && let Some(of) = &mut of {
        [of.RedPrimary, of.GreenPrimary, of.BluePrimary] =
            crate::reno4::primaries().map(|xy| xy.map(|v| (v.clamp(0.0, 1.0) * 50000.0).round() as u16));
    }
    // SAFETY: DXGI consumes the metadata synchronously while the value lives.
    unsafe {
        let bytes = of.as_ref().map(|of| std::slice::from_raw_parts((&raw const *of).cast::<u8>(), size_of_val(of)));
        // (Without it the screen goes by what it is itself. None is said aloud, so that nothing told before stays.)
        if let Err(e) = swap.cast::<IDXGISwapChain4>().and_then(|swap| swap.SetHDRMetaData(kind, bytes)) {
            tracing::warn!("HDR: Windows is not told how bright the picture gets: {e}");
        }
    }
}

pub(super) fn refresh_metadata(swap: &IDXGISwapChain3) {
    if is_renodx() && WINDOW.load(Relaxed) == SHOWS && let Some(range) = told() {
        send_metadata(swap, range, false);
    }
}

/// What the buffers are told of the picture's light: nothing while Dolby Vision compatibility is engaged ([`dolby`]).
fn told_of(dolby: bool, range: [f32; 3]) -> (DXGI_HDR_METADATA_TYPE, Option<DXGI_HDR_METADATA_HDR10>) {
    if dolby { (DXGI_HDR_METADATA_TYPE_NONE, None) } else { (DXGI_HDR_METADATA_TYPE_HDR10, Some(metadata(range))) }
}

fn metadata([least, most, whole]: [f32; 3]) -> DXGI_HDR_METADATA_HDR10 {
    // BT.2020's colours, in parts of 50000.
    DXGI_HDR_METADATA_HDR10 {
        RedPrimary: [35400, 14600],
        GreenPrimary: [8500, 39850],
        BluePrimary: [6550, 2300],
        WhitePoint: [15635, 16450],
        // Whole nits, but the darkest in parts of 10000.
        MaxMasteringLuminance: most.round() as u32,
        MinMasteringLuminance: (least * 10_000.0).round() as u32,
        MaxContentLightLevel: most.round() as u16,
        MaxFrameAverageLightLevel: whole.round() as u16,
    }
}

/// How many nits of a picture made for a screen in HDR an ordinary one shows as white (BT.2408's reference white).
pub(super) const ORDINARY: f32 = 203.0;

/// How bright the interface's white is (the setting `hdr_paper_white` or `LARP_HDR_PAPER_WHITE`), 80 to 500 nits, as bits; nought: nobody has said.
/// Read for each present: the player may change it while the game runs.
static WHITE: AtomicU32 = AtomicU32::new(0);

pub(crate) fn set_white(nits: Option<f32>) {
    WHITE.store(nits.map_or(0, |n| n.clamp(80.0, 500.0).to_bits()), Relaxed);
}

fn white_asked() -> Option<f32> {
    Some(WHITE.load(Relaxed)).filter(|&bits| bits != 0).map(f32::from_bits)
}

pub(super) fn white() -> f32 {
    white_asked().unwrap_or(150.0)
}

/// Only the game interface uses this white. Keep scene and panel calibration independent.
static UI_NITS: AtomicU32 = AtomicU32::new(203f32.to_bits());

pub(crate) fn set_ui_nits(nits: f32) {
    let nits = if nits.is_finite() { nits.clamp(48.0, 500.0) } else { 203.0 };
    UI_NITS.store(nits.to_bits(), Relaxed);
}

pub(super) fn renodx_ui() -> Option<f32> {
    // Pass::draw gives this value precedence over laid_as_light for RenoDX.
    is_renodx().then(|| ui_blend().shines(f32::from_bits(UI_NITS.load(Relaxed))))
}

// The title's display probe selected the same screen as the output range.
static GAMUT: OnceLock<Option<[f32; 9]>> = OnceLock::new();

pub(crate) fn gamut() -> Option<[f32; 9]> {
    GAMUT.get().copied().flatten()
}

fn layer_words(active: bool, peak: f32, paper: f32, ui: f32) -> [u32; 36] {
    let mut words = crate::reno4::constants(active, peak, paper, ui);
    if active {
        words[3] = super::views::ARENA;
    }
    words
}

pub(super) fn layer_constants() -> [u32; 36] {
    layer_words(is_renodx() && on(), peak(), white(), f32::from_bits(UI_NITS.load(Relaxed)))
}

// The full pack owns the transform from frame one, including when the player
// selects Vanilla. Only an old pack may use the legacy Photopic presentation pass.
static LUT_PACK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(super) fn use_pack(pack: &super::pack::Pack) {
    let marked = super::hdr_hooks::LUT_BAKERS.iter().any(|&hash| {
        pack.find(hash, super::desc::Stage::Compute).is_some_and(|p| p.bindings.reno4)
    });
    LUT_PACK.store(marked, Relaxed);
    if marked {
        tracing::info!("RenoDX.4 HDR LUT pack loaded. Presentation tone mapping bypassed.");
    }
}

pub(super) fn layer_bound(hash: u64, words: &[u32; 36]) {
    use super::hdr_hooks::*;
    if words[15] == 0 {
        return;
    }
    if LUT_BAKERS.contains(&hash) {
        // Log changed calibrations at the actual bake, without a per-draw lock.
        static LAST: AtomicU32 = AtomicU32::new(0);
        let key = words.iter().fold(0u32, |key, &word| key.rotate_left(7) ^ word);
        if LAST.swap(key, Relaxed) != key {
            tracing::info!("RenoDX LUT {hash:016x} bound b13 space50, mapper {}, peak {} nits, scene white {} nits",
                f32::from_bits(words[0]), f32::from_bits(words[1]), f32::from_bits(words[2]));
        }
    } else {
        static SEEN: AtomicU32 = AtomicU32::new(0);
        let group = [PROGRAMS, BLITS, UI_BLITS, CALIBRATION, SCREENSHOTS, UI_BLURS, LATE_COMPOSITES, BILATERAL_GRIDS]
            .iter().position(|group| group.contains(&hash)).unwrap_or(8);
        let bit = 1u32 << group;
        if SEEN.load(Relaxed) & bit == 0 && SEEN.fetch_or(bit, Relaxed) & bit == 0 {
            let role = ["composite", "output", "HUD", "calibration", "screenshot", "UI blur", "late composite", "bilateral grid", "footage"][group];
            tracing::info!("RenoDX {role} {hash:016x} bound b13 space50");
        }
    }
}

pub(super) fn lut_active() -> bool {
    LUT_PACK.load(Relaxed) || crate::reno4::mapper() != 2
}

#[test]
fn reno4_lut_constants_match_reference() {
    assert_eq!(layer_words(false, 1000.0, 150.0, 203.0), [0; 36]);
    let words = layer_words(true, 446.0, 150.0, 178.0);
    assert_eq!(words[3], super::views::ARENA);
    assert_eq!(words[15], 1.0f32.to_bits());
    assert_eq!(words[13], 178.0f32.to_bits());
    assert_eq!(words[24], 0);
}

/// The one of the first frame. Neural rendering keeps it: what it sees must not change with the interface's.
pub(super) fn first_white() -> f32 {
    static FIRST: OnceLock<f32> = OnceLock::new();
    *FIRST.get_or_init(white)
}

/// What the light of the engine's picture is multiplied by on a screen in HDR (the setting `hdr_brightness_multiplier` or `LARP_HDR_BRIGHTNESS`), 0.25 to
/// 4, as bits. Counts at once.
static BRIGHTNESS: AtomicU32 = AtomicU32::new(1f32.to_bits());
/// The brightest the picture gets, whatever the screen can do (`hdr_peak_nits` or `LARP_HDR_PEAK_NITS`), as bits; 0: what that can. For the start.
static PEAK: AtomicU32 = AtomicU32::new(0);

pub(crate) fn set_brightness(times: f32) {
    BRIGHTNESS.store(times.clamp(0.25, 4.0).to_bits(), Relaxed);
}

pub(crate) fn set_peak(nits: f32) {
    PEAK.store(nits.to_bits(), Relaxed);
}

pub(super) fn brightness() -> f32 {
    f32::from_bits(BRIGHTNESS.load(Relaxed))
}

/// Where the engine keeps how bright white in its interface is on a screen in HDR, in nits: it works that out from the brightest, the brightness and the
/// black level in its settings, within 70 to 1200 (Tequila's `apps/larp/src/hooks.rs`, INTERFACE_WHITE; only this build of the program is started).
const TITLE_WHITE: usize = 0x916_2C5C;

fn title_white() -> Option<f32> {
    let at = super::hooks::base()? + TITLE_WHITE;
    // SAFETY: an aligned number in the data of the program, which stays mapped.
    let nits = unsafe { (at as *const u32).read_volatile() };
    (70..=1200).contains(&nits).then_some(nits as f32)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UiBlend {
    Encoded,
    Legacy,
    Linear,
}

impl UiBlend {
    fn select(light: Option<&str>, linear: Option<&str>) -> Self {
        if light.and_then(yes_or_no) == Some(false) {
            Self::Encoded
        } else if linear.and_then(yes_or_no) == Some(false) {
            Self::Legacy
        } else {
            Self::Linear
        }
    }

    // The existing screen.hlsl root constant has a spare sign bit: UI white is always positive.
    // Tag only the presentation copy. Scene grading and calibration always use positive nits.
    fn shines(self, nits: f32) -> f32 {
        if self == Self::Linear { -nits } else { nits }
    }
}

fn ui_blend() -> UiBlend {
    static BLEND: OnceLock<UiBlend> = OnceLock::new();
    *BLEND.get_or_init(|| {
        UiBlend::select(std::env::var("LARP_HDR_UI_LIGHT").ok().as_deref(), std::env::var("LARP_PC_HDR_LINEAR_UI").ok().as_deref())
    })
}

/// HDR10 UI white for screen.hlsl. RenoDX has its own calibration. Otherwise use the player's
/// paper white, then the title's white, then 150 nits. `LARP_PC_HDR_LINEAR_UI=0` restores the
/// engine's coverage curve. `LARP_HDR_UI_LIGHT=0` still selects blending of encoded colours.
pub(super) fn laid_as_light(shows: bool) -> Option<f32> {
    let blend = ui_blend();
    if !shows || blend == UiBlend::Encoded {
        return None;
    }
    if let Some(ui) = renodx_ui() {
        return Some(ui);
    }
    let (wish, title) = (white_asked(), title_white());
    let white = wish.or(title).unwrap_or(150.0);
    static SAID: AtomicU32 = AtomicU32::new(0);
    if SAID.swap(white.to_bits(), Relaxed) != white.to_bits() {
        tracing::info!("HDR: the interface is laid over the picture as light, its white at {white} nits (asked for: {wish:?}, the engine's own: {title:?})");
    }
    Some(blend.shines(white))
}

fn yes_or_no(text: &str) -> Option<bool> {
    match text.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "false" | "no" => Some(false),
        _ => None,
    }
}

fn nits(text: Option<&str>, least: f32, most: f32) -> Option<f32> {
    text?.trim().parse::<f32>().ok().filter(|n| n.is_finite()).map(|n| n.clamp(least, most))
}

/// What the engine is told of a screen, if that is in HDR.
fn range(screen: &DXGI_OUTPUT_DESC1) -> Result<[f32; 3], String> {
    if screen.ColorSpace != DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 {
        return Err(format!("HDR is not on in Windows for the screen the window is on (its colours are of kind {})", screen.ColorSpace.0));
    }
    let most = nits(std::env::var("LARP_HDR_MAX_NITS").ok().as_deref(), 200.0, 10_000.0);
    let peak = Some(f32::from_bits(PEAK.load(Relaxed))).filter(|&n| n > 0.0).map(|n| n.max(100.0));
    Ok(usable([screen.MinLuminance, screen.MaxLuminance, screen.MaxFullFrameLuminance], peak.or(most)))
}

/// Some screens leave these out, or say what cannot be: 0.001 and 1000 nits stand for that. `wish`: the brightest, as the player has it.
fn usable([least, most, whole]: [f32; 3], wish: Option<f32>) -> [f32; 3] {
    let bright = |v: f32| (v.is_finite() && v > 100.0).then_some(v.min(10_000.0));
    let its = bright(most).unwrap_or(1000.0);
    let most = wish.unwrap_or(its);
    let least = if least.is_finite() && least > 0.0 { least.min(1.0) } else { 0.001 };
    [least, most, bright(whole).unwrap_or(its).min(most)]
}

type Place = [i32; 4];

fn place(r: RECT) -> Place {
    [r.left, r.top, r.right, r.bottom]
}

/// The screen with most of the window; before there is one, the screen it will come on (`LARP_DISPLAY`, or else the primary one).
/// (The engine asks for HDR before it makes its window.)
fn its_screen() -> Result<DXGI_OUTPUT_DESC1, String> {
    let its = window::handle().and_then(|window| {
        let mut its = windows_sys::Win32::Foundation::RECT { left: 0, top: 0, right: 0, bottom: 0 };
        // SAFETY: a plain question; Windows takes any number for a window.
        (unsafe { GetWindowRect(HWND(window as *mut _).0, &mut its) } != 0).then_some(its)
    });
    let at = its.unwrap_or_else(window::coming_on);
    let mut all = Vec::new();
    // SAFETY: plain questions about what is plugged in.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().map_err(|e| format!("Windows does not name its screens: {e}"))?;
        for card in (0..).map_while(|i| factory.EnumAdapters1(i).ok()) {
            for screen in (0..).map_while(|i| card.EnumOutputs(i).ok()) {
                all.extend(screen.cast::<IDXGIOutput6>().and_then(|screen| screen.GetDesc1()).ok());
            }
        }
    }
    let places: Vec<_> = all.iter().map(|screen| place(screen.DesktopCoordinates)).collect();
    pick([at.left, at.top, at.right, at.bottom], &places).map(|i| all[i]).ok_or_else(|| "Windows names no screen".into())
}

/// Which screen has most of the window, the first of equals; of a window on none, the one whose middle is nearest.
fn pick(window: Place, screens: &[Place]) -> Option<usize> {
    let shared = |s: &Place| {
        let [w, h] = [0, 1].map(|i| i64::from(window[i + 2].min(s[i + 2])) - i64::from(window[i].max(s[i])));
        w.max(0) * h.max(0)
    };
    // (Twice the middle.)
    let middle = |r: &Place| [0, 1].map(|i| i64::from(r[i]) + i64::from(r[i + 2]));
    let far = |s: &Place| {
        let ([x, y], [a, b]) = (middle(&window), middle(s));
        (x - a).pow(2) + (y - b).pow(2)
    };
    (0..screens.len()).min_by_key(|&i| match shared(&screens[i]) {
        0 => (0, far(&screens[i])),
        n => (-n, 0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_is_on_the_screen_that_has_most_of_it() {
        const A: Place = [0, 0, 1920, 1080];
        const B: Place = [1920, 0, 3840, 1080];
        let on = |window| pick(window, &[A, B]);
        assert_eq!([[100, 100, 1000, 900], [1500, 100, 2900, 900], [1500, 100, 2300, 900]].map(on), [Some(0), Some(1), Some(0)]);
        // As much on either; on none.
        assert_eq!([[1420, 0, 2420, 1080], [4000, 0, 4100, 100], [-500, 0, -400, 100]].map(on), [Some(0), Some(1), Some(0)]);
        // Before there is a window: the whole screen it will come on, wherever that stands in the list.
        assert_eq!((pick(A, &[B, A]), pick(B, &[A, B]), pick(A, &[])), (Some(1), Some(1), None));
    }

    #[test]
    fn a_screen_that_says_nothing_usable_gets_usual_values() {
        assert_eq!(usable([0.0; 3], None), [0.001, 1000.0, 1000.0]);
        assert_eq!(usable([0.01, 800.0, 400.0], None), [0.01, 800.0, 400.0]);
        assert_eq!(usable([0.01, 800.0, 0.0], None), [0.01, 800.0, 800.0]);
        assert_eq!(usable([f32::NAN, f32::INFINITY, 50.0], None), [0.001, 1000.0, 1000.0]);
        assert_eq!(usable([0.01, 800.0, 700.0], Some(600.0)), [0.01, 600.0, 600.0]);
    }

    #[test]
    fn only_a_screen_in_hdr_counts() {
        let mut screen = DXGI_OUTPUT_DESC1 { MaxLuminance: 800.0, MaxFullFrameLuminance: 400.0, MinLuminance: 0.01, ..Default::default() };
        assert!(range(&screen).unwrap_err().contains("not on in Windows"));
        screen.ColorSpace = DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
        assert!(range(&screen).is_ok());
    }

    #[test]
    fn windows_is_told_in_its_own_units() {
        let of = metadata([0.005, 1000.0, 400.0]);
        assert_eq!((of.MaxMasteringLuminance, of.MinMasteringLuminance, of.MaxContentLightLevel, of.MaxFrameAverageLightLevel), (1000, 50, 1000, 400));
        assert_eq!((of.RedPrimary, of.WhitePoint), ([35400, 14600], [15635, 16450]));
    }

    #[test]
    fn dolby_vision_compatibility_says_no_metadata_and_hdr10_stays_as_it_was() {
        let range = [0.005, 1000.0, 400.0];
        let (kind, of) = told_of(true, range);
        assert!(kind == DXGI_HDR_METADATA_TYPE_NONE && of.is_none());
        let (kind, of) = told_of(false, range);
        let of = of.expect("HDR10 metadata");
        assert_eq!(kind, DXGI_HDR_METADATA_TYPE_HDR10);
        assert_eq!((of.MaxMasteringLuminance, of.MinMasteringLuminance, of.MaxContentLightLevel, of.MaxFrameAverageLightLevel), (1000, 50, 1000, 400));
    }

    #[test]
    fn a_refused_colour_space_withdraws_hdr_from_the_title_too() {
        let screen = Some([0.001, 1000.0, 400.0]);
        assert_eq!([NOT_YET, SHOWS, REFUSED, REFUSED, SHOWS].map(|state| title_range(screen, state)), [screen, screen, None, None, screen]);
        assert_eq!(title_range(None, SHOWS), None);
    }

    #[test]
    fn a_value_of_the_setting_is_a_mode() {
        assert_eq!([None, Some(0.0), Some(1.0), Some(2.0), Some(3.0)].map(Mode::of), [Mode::Off, Mode::Off, Mode::Hdr10, Mode::RenoDx, Mode::Off]);
        for mode in [Mode::Off, Mode::Hdr10, Mode::RenoDx] {
            assert_eq!(Mode::of(Some(f64::from(mode as u8))), mode);
        }
    }

    #[test]
    fn a_menu_is_told_how_it_stands() {
        for (mode, name) in [(Mode::Hdr10, "HDR10"), (Mode::RenoDx, "RenoDX HDR")] {
            assert_eq!(said(SHOWS, mode, Some(true), 200.0), format!("Active: {name} (paper white 200 nits)."));
            assert!(said(REFUSED, mode, Some(true), 200.0).contains("refused"));
            assert!(said(NOT_YET, mode, Some(false), 200.0).contains("Windows HDR was off"));
            assert_eq!(said(NOT_YET, mode, None, 200.0), "");
        }
        assert_eq!(said(NOT_YET, Mode::Off, Some(false), 200.0), "");
        assert_eq!([" ON ", "0", "auto"].map(yes_or_no), [Some(true), Some(false), None]);
    }

    #[test]
    fn a_number_of_nits_is_kept_in_its_range() {
        let of = |text| nits(text, 80.0, 500.0);
        assert_eq!([None, Some("x"), Some(" 250 "), Some("20"), Some("9000")].map(of), [None, None, Some(250.0), Some(80.0), Some(500.0)]);
    }

    #[test]
    fn linear_ui_defaults_on_and_respects_both_rollbacks() {
        for value in [None, Some("1"), Some("auto")] {
            assert_eq!(UiBlend::select(None, value), UiBlend::Linear);
        }
        for value in ["0", " off ", "false", "no"] {
            assert_eq!(UiBlend::select(Some("1"), Some(value)), UiBlend::Legacy);
            assert_eq!(UiBlend::select(Some(value), Some("1")), UiBlend::Encoded);
            assert_eq!(UiBlend::select(Some(value), Some("0")), UiBlend::Encoded);
        }
        for white in [48.0, 150.0, 203.0, 500.0, 1200.0] {
            assert_eq!(UiBlend::Linear.shines(white), -white);
            assert_eq!(UiBlend::Legacy.shines(white), white);
            assert_eq!(UiBlend::Encoded.shines(white), white);
        }
    }

    #[test]
    fn the_interface_is_laid_as_light_only_on_a_screen_in_hdr() {
        match ui_blend() {
            UiBlend::Encoded => assert_eq!(laid_as_light(true), None),
            UiBlend::Legacy => assert!(laid_as_light(true).is_some_and(|white| white >= 48.0)),
            UiBlend::Linear => assert!(laid_as_light(true).is_some_and(|white| white <= -48.0)),
        }
        assert_eq!(laid_as_light(false), None);
    }

    /// Run the shipped pixel shader on WARP, without a window or an HDR display.
    #[test]
    fn hdr10_glyph_coverage_matches_linear_bt2020() {
        use crate::render::screen::tests::presentation_test_gpu;

        let Some(gpu) = presentation_test_gpu() else {
            eprintln!("skipped: no D3D12 WARP device");
            return;
        };
        // Midtone red, zero green and bright blue. Include stale RGB at zero
        // coverage, a thin white edge, greys, a coloured glyph and opaque white.
        let scene = [520, 0, 769];
        let ui = [0, 0x0000_00ff, 0x0101_0101, 0x4040_4040, 0x8040_4040, 0x8000_8000, 0x8000_0000, 0xffff_ffff];
        let decode = |code| {
            let p = (f64::from(code) / 1023.0).powf(1.0 / 78.84375);
            10000.0 * ((p - 0.8359375).max(0.0) / (18.8515625 - 18.6875 * p)).powf(1.0 / 0.1593017578125)
        };
        let encode = |nits: f64| {
            let p = (nits / 10000.0).powf(0.1593017578125);
            (1023.0 * ((0.8359375 + 18.8515625 * p) / (1.0 + 18.6875 * p)).powf(78.84375)).round() as u32
        };
        let matrix = [[0.6274039, 0.3292830, 0.0433131], [0.0690973, 0.9195404, 0.0113623], [0.0163914, 0.0880133, 0.8955953]];
        const RENODX: u32 = 64;
        const LUT_GRADED: u32 = 128;
        for (white, grading) in [(80.0, 0), (240.0, 0), (203.0, RENODX | LUT_GRADED)] {
            let pixels = compose_row(&gpu, scene, ui, UiBlend::Linear.shines(white), grading);
            for (x, pixel) in ui.into_iter().enumerate() {
                let coverage = f64::from(pixel >> 24);
                if coverage == 0.0 {
                    assert_eq!(pixels[x], scene);
                    continue;
                }
                let a = coverage / 255.0;
                let rgb = [0, 8, 16].map(|shift| (f64::from((pixel >> shift) & 255u32) / coverage).powf(2.2));
                for (i, row) in matrix.iter().enumerate() {
                    let light = row.iter().zip(rgb).map(|(m, c)| m * c).sum::<f64>() * f64::from(white);
                    let want = encode(decode(scene[i]) * (1.0 - a) + light * a);
                    assert!(pixels[x][i].abs_diff(want) <= 1, "{white} nits, pixel {x}, channel {i}: {} vs {want}", pixels[x][i]);
                }
            }
        }
        let legacy = compose_row(&gpu, scene, ui, UiBlend::Legacy.shines(203.0), 0);
        let through = 1.0 - (128.0f64 / 255.0).powf(0.65);
        assert!(legacy[6][0].abs_diff(encode(decode(scene[0]) * through)) <= 1);

        // With the presentation DRT active, only partial coverage should change.
        let old = compose_row(&gpu, scene, ui, UiBlend::Legacy.shines(203.0), RENODX);
        let new = compose_row(&gpu, scene, ui, UiBlend::Linear.shines(203.0), RENODX);
        assert_eq!(new[0], old[0]);
        assert_eq!(new[1], old[0]);
        assert_eq!(new[7], old[7]);
        assert_ne!(new[3], old[3]);
        let errors = gpu.complaints();
        assert!(errors.is_empty(), "{}", errors.join(" | "));
    }

    fn compose_row(gpu: &crate::render::testgpu::Gpu, scene: [u32; 3], ui: [u32; 8], shines: f32, grading: u32) -> [[u32; 3]; 8] {
        use std::mem::ManuallyDrop;

        use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
        use windows::Win32::Graphics::Direct3D12::*;

        use crate::d3d::tests::transition;
        use crate::render::testgpu::committed;

        const HDR: DXGI_FORMAT = DXGI_FORMAT_R10G10B10A2_UNORM;
        let device = &gpu.device;
        let constants = D3D12_ROOT_PARAMETER1 {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            Anonymous: D3D12_ROOT_PARAMETER1_0 { Constants: D3D12_ROOT_CONSTANTS { Num32BitValues: 23, ..Default::default() } },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        };
        let sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            ..Default::default()
        };
        let desc = D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
            Version: D3D_ROOT_SIGNATURE_VERSION_1_1,
            Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 {
                Desc_1_1: D3D12_ROOT_SIGNATURE_DESC1 {
                    NumParameters: 1, pParameters: &constants, NumStaticSamplers: 1, pStaticSamplers: &sampler,
                    Flags: D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED,
                },
            },
        };
        // SAFETY: all views, textures and pipeline state outlive the synchronous draw and copies.
        unsafe {
            let mut blob = None;
            D3D12SerializeVersionedRootSignature(&desc, &mut blob, None).unwrap();
            let blob = blob.unwrap();
            let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize());
            let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes).unwrap();
            let code = |b: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: b.as_ptr().cast(), BytecodeLength: b.len() };
            let mut pipeline = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: ManuallyDrop::new(Some(root.clone())),
                VS: code(include_bytes!("../../shaders/screen_laid_corner.dxil")),
                PS: code(include_bytes!("../../shaders/screen_texel.dxil")),
                SampleMask: u32::MAX,
                RasterizerState: D3D12_RASTERIZER_DESC { FillMode: D3D12_FILL_MODE_SOLID, CullMode: D3D12_CULL_MODE_NONE, ..Default::default() },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            pipeline.RTVFormats[0] = HDR;
            pipeline.BlendState.RenderTarget[0].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
            let state = device.CreateGraphicsPipelineState::<ID3D12PipelineState>(&pipeline);
            ManuallyDrop::drop(&mut pipeline.pRootSignature);
            let state = state.unwrap();
            let heap = |kind, count, flags| -> ID3D12DescriptorHeap {
                device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: count, Flags: flags, NodeMask: 0 }).unwrap()
            };
            let views = heap(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, 2, D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE);
            let targets = heap(D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1, D3D12_DESCRIPTOR_HEAP_FLAG_NONE);
            let target = targets.GetCPUDescriptorHandleForHeapStart();
            let texture = |format, initial| {
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D, Width: 8, Height: 1, DepthOrArraySize: 1, MipLevels: 1,
                    Format: format, SampleDesc: pipeline.SampleDesc, Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, ..Default::default()
                };
                let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
                let mut resource: Option<ID3D12Resource> = None;
                device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, initial, None, &mut resource).unwrap();
                resource.unwrap()
            };
            let out = texture(HDR, D3D12_RESOURCE_STATE_RENDER_TARGET);
            device.CreateRenderTargetView(&out, None, target);
            let buffer = committed(device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
            let mut view = views.GetCPUDescriptorHandleForHeapStart();
            let mut plane = |format, pixels: [u32; 8]| {
                let t = texture(format, D3D12_RESOURCE_STATE_COPY_DEST);
                gpu.write_buffer(&buffer, 0, &pixels.into_iter().flat_map(u32::to_le_bytes).collect::<Vec<_>>());
                gpu.copy_rows(&t, &buffer, format, [8, 1], 256, true);
                device.CreateShaderResourceView(&t, None, view);
                view.ptr += device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
                t
            };
            let base = plane(HDR, [scene[0] | scene[1] << 10 | scene[2] << 20 | 3 << 30; 8]);
            let over = plane(DXGI_FORMAT_R8G8B8A8_UNORM, ui);
            gpu.run(|list| {
                list.ResourceBarrier(&[&base, &over].map(|t| transition(t, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE)));
                list.SetDescriptorHeaps(&[Some(views.clone())]);
                list.SetGraphicsRootSignature(&root);
                list.SetPipelineState(&state);
                // screen.hlsl C: texel-for-texel, no tint, exposure or lift.
                let mut words = [
                    0.0f32, 0.0, 0.0, 150.0, 8.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0,
                    1.0, 0.0, 0.0, ORDINARY, shines, 1.0, 1.0, 1.0, 1000.0, 0.0, 1.0,
                ].map(f32::to_bits);
                words[1] = 1; // UI descriptor
                words[2] = 1 | 32 | grading; // COVERED | IN_LIGHT
                list.SetGraphicsRoot32BitConstants(0, words.len() as u32, words.as_ptr().cast(), 0);
                list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                list.RSSetViewports(&[D3D12_VIEWPORT { Width: 8.0, Height: 1.0, MaxDepth: 1.0, ..Default::default() }]);
                list.RSSetScissorRects(&[RECT { left: 0, top: 0, right: 8, bottom: 1 }]);
                list.OMSetRenderTargets(1, Some(&target), false, None);
                list.DrawInstanced(3, 1, 0, 0);
                list.ResourceBarrier(&[transition(&out, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            });
            gpu.copy_rows(&out, &buffer, HDR, [8, 1], 256, false);
            let bytes = gpu.read_buffer(&buffer, 0, 32);
            std::array::from_fn(|x| {
                let pixel = u32::from_le_bytes(bytes[4 * x..4 * x + 4].try_into().unwrap());
                [0, 10, 20].map(|shift| (pixel >> shift) & 1023u32)
            })
        }
    }

    /// (Nothing in the tests turns it on.)
    #[test]
    fn without_the_setting_everything_is_as_it_was() {
        assert_eq!(asked(), None);
        assert_eq!(buffers(DXGI_FORMAT_R8G8B8A8_UNORM), DXGI_FORMAT_R8G8B8A8_UNORM);
    }
}
