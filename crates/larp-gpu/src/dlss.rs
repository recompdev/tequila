//! NVIDIA DLSS or AMD FSR in place of the title's FidelityFX upscaler
//! (on by default; `LARP_UPSCALER=off` leaves the title as it is).
//!
//! The title calls FidelityFX through four imports of
//! `amd_fidelityfx_loader_xbox.dll`; `apps/larp` puts [`create_context`],
//! [`destroy_context`], [`query`] and [`dispatch`] in their slots, so the
//! console's FidelityFX code never runs. The descriptions are FidelityFX's
//! public API (`ffx_api.h`, `ffx_upscale.h`): a context is an object of
//! ours, made for DLSS or for FSR ([`crate::fsr`]) as the upscaler taken
//! when the title makes it. On a DLSS context the jitter queries are
//! answered as FSR answers them, and a dispatch is a DLSS evaluation
//! recorded into the title's host list where the dispatch stands; on an
//! FSR context both are AMD's runtime's. The title picks the FidelityFX path
//! only on a Series S; `apps/larp` detours its pick, after [`prepare`]
//! or [`crate::fsr::prepare`] said one of the two is ready.
//!
//! Which upscaler answers (the title's own, DLSS or FSR), and at what part
//! of the output size the title renders for DLSS or FSR, is asked for at any
//! time ([`ask_upscaler`], [`ask_scale`]: the layer's settings) and taken up
//! where the title takes up its own
//! settings: at its start and at its frame reset, which makes the
//! render-size targets, the upscaler and its context again from sizes it
//! asks for anew: every reset
//! destroys the title's FidelityFX context and makes it again (its callback
//! 18, "FidelityFX upscaler (FSR)"), so a change between DLSS and FSR is
//! a context of the other kind. The reset's
//! callback that sets those sizes is detoured ([`resetting`]) and what is
//! asked is taken there, so every size the reset reads is the new one and
//! none read before it is; outside a reset the title is answered as it was
//! at the last. A change asks the title for the reset by the request its
//! own settings raise, on the title's render thread as it begins a frame
//! ([`render_frame_begins`]). The thread matters: the render thread tests
//! the request twice at a frame's end, before and after it lets the update
//! thread go on. A reset found at the first test runs while the update
//! thread waits; one found only at the second runs while the update thread
//! builds the next frame, which is then recorded with pointers the reset
//! freed (the cascade shadows' shader instance, for one). Raised on the
//! render thread at its frame's begin, the request is there at the first test.
//!
//! NGX is called by function pointer from the driver's core library
//! (`_nvngx.dll`), not linked: nothing of NVIDIA's is part of this program.
//! Its parameter maps are a C++ interface, called through its table of
//! virtual functions, whose layout is checked at start ([`Layout`]).

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, TryLockError, Weak};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::Interface;

use crate::console::Console;
use crate::object::This;

mod bias_mask;
mod colour_check;
// Adapted from larp-more-better v0.7.0, GPL-3.0-or-later.
mod mask_combine;
mod menu;
mod sanitize;
pub mod nr;

/// The title's upscaler is answered by DLSS or FSR where the host has one
/// (checked when the title loads; with neither, the title keeps its own).
/// `LARP_UPSCALER=off` leaves the title's own, unhooked.
pub fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_UPSCALER").map_or(true, |v| !v.trim().eq_ignore_ascii_case("off")))
}

/// The upscalers: the title's own (TAA2), DLSS, FSR, XeSS.
pub const OWN: u32 = 0;
pub const DLSS: u32 = 1;
pub const FSR: u32 = 2;
pub const XESS: u32 = 3;
/// Only the native version has it (Apex Neural Rendering); its panels are drawn by the same code.
pub const ANR: u32 = 4;
/// Asked for: the default ([`ask_upscaler`]).
const DEFAULT: u32 = u32::MAX;

/// What is asked for: the upscaler, and the render size as a part of the
/// output size (an `f32`'s bits, or DEFAULT to follow the console).
static ASKED_UPSCALER: AtomicU32 = AtomicU32::new(DEFAULT);
static ASKED_SCALE: AtomicU32 = AtomicU32::new(DEFAULT);
/// FSR 3.1 in place of the runtime's own pick ([`ask_fsr_3_1`]).
static ASKED_FSR_3_1: AtomicBool = AtomicBool::new(false);

/// What the title is answered with: the scale's bits, the upscaler above
/// them ([`UPSCALER_SHIFT`]) and, with FSR, [`FSR_3_1`]; nothing until the
/// title first asks.
static TAKEN: AtomicU64 = AtomicU64::new(NOT_TAKEN);
const NOT_TAKEN: u64 = u64::MAX;
const UPSCALER_SHIFT: u32 = 32;
/// FSR 3.1 is asked for: a change of it is taken at a frame reset, too.
const FSR_3_1: u64 = 1 << 40;

/// Why DLSS, FSR and XeSS, by their number less one, cannot answer in this run.
static MISSING: [OnceLock<String>; 3] = [const { OnceLock::new() }; 3];

/// The title's request for its frame reset (`g_frame_reset_request`, a
/// byte), as an address; 0 where the reset is not hooked, and what is asked
/// later than the start is then for the next start.
static RESET_REQUEST: AtomicUsize = AtomicUsize::new(0);

/// The title's render thread tells its frames' begins
/// ([`render_frame_begins`]); without them the request is not raised.
static RENDER_THREAD: AtomicBool = AtomicBool::new(false);

/// Why neither DLSS nor FSR answers in this run, where neither can.
static NOT_USED: OnceLock<String> = OnceLock::new();

/// Tile edge used by the title's spatial filters and sixteenth-size targets.
const GRID: i32 = 16;

/// Whether `upscaler` can answer in this run.
fn ready(upscaler: u32) -> bool {
    match upscaler {
        DLSS => NGX.get().is_some(),
        FSR => crate::fsr::ready(),
        XESS => crate::xess::ready(),
        _ => true,
    }
}

fn name(upscaler: u32) -> &'static str {
    match upscaler {
        DLSS => "DLSS",
        FSR => "FSR",
        XESS => "XeSS",
        _ => "the title's own",
    }
}

/// The upscaler of what is asked or taken.
fn upscaler_of(taken: u64) -> u32 {
    (taken >> UPSCALER_SHIFT) as u32 & 0xFF
}

/// The upscaler asked for, as it can answer: the default is DLSS where it
/// is ready, else FSR where it is, else the title's own; one asked that is
/// not ready leaves the title's own ([`status`] says why).
fn asked_upscaler() -> u32 {
    match ASKED_UPSCALER.load(Relaxed) {
        DEFAULT => [DLSS, FSR].into_iter().find(|&u| ready(u)).unwrap_or(OWN),
        u if ready(u) => u,
        _ => OWN,
    }
}

/// Whether the next frame reset will use an external temporal upscaler.
/// Unlike answers(), this does not latch the initial choice or return the
/// previous reset's backend while a live switch is pending.
pub fn external_requested() -> bool {
    wanted() && NOT_USED.get().is_none() && asked_upscaler() != OWN
}

/// Whether the sharpness the title gives its textures by hand (`manual_mip_bias`: -1.5 levels on
/// Series S, 0 on Series X), beside what its upscaler asks for, is left out: always under DLSS, FSR
/// and XeSS. Made for the console's own upscaler, it draws fine patterns too sharp for ours, as
/// stripes and dots that change with every frame. `LARP_TITLE_MIP_BIAS=1` keeps the title's.
pub fn leaves_out_mip_bias() -> bool {
    static KEPT: OnceLock<bool> = OnceLock::new();
    let kept = *KEPT.get_or_init(|| std::env::var("LARP_TITLE_MIP_BIAS").is_ok_and(|v| v.trim() == "1"));
    !crate::abtest::pick("LARP_TITLE_MIP_BIAS", kept) && external_requested()
}

/// Query for the settings layer. Keep answers() tied to the latched
/// backend used by the dispatch hooks, even when TAA-off is allowed.
pub fn requires_jitter() -> bool {
    jitter_required(external_requested(), std::env::var("LARP_ALLOW_TAA_OFF").ok().as_deref())
}

fn jitter_required(external: bool, allow_off: Option<&str>) -> bool {
    external && !allow_off.is_some_and(|v| v.trim() == "1")
}

/// The settled output, only after the host has enlarged the write-combined
/// heap and alias pool and checked the back-buffer budget for this size.
/// Missing hooks, a partial patch or an unknown build leave this unset.
static BUDGETED_OUTPUT: OnceLock<(u32, u32)> = OnceLock::new();

/// Called once by the host's first settings apply after all budget patches succeed.
pub fn render_pools_ready(width: u32, height: u32) {
    if BUDGETED_OUTPUT.set((width, height)).is_ok()
        && TAKEN.load(Relaxed) == NOT_TAKEN && SIZES.load(Relaxed) == 0
        && RESET_REQUEST.load(Relaxed) != 0
        && let Some(scale) = dlss_mip_scale(selection(), None)
    {
        crate::mip_bias::set_scale(Some(scale));
    }
}

/// Series S needs the enlarged pools even when the output is a stock size.
/// Limit native mode to the output presets through 1440p.
fn native_allowed(console: Console, upscaler: u32, output: Option<(u32, u32)>) -> bool {
    console == Console::SeriesX
        || (upscaler == DLSS
            && matches!(output, Some((1280, 720 | 800) | (1664, 936) | (1680, 1050) | (1920, 1080 | 1200) | (2560, 1440))))
}

/// The same decision for F10 and the next frame reset, including Auto's
/// actual backend and the output the title settled on.
pub fn native_available() -> bool {
    let backend = if NOT_USED.get().is_some() { OWN } else { asked_upscaler() };
    native_allowed(crate::console::current(), backend, BUDGETED_OUTPUT.get().copied())
}

// Keep the previous Series S guard for custom near-native scales. Only
// exactly 1.0 opts into DLAA, including LARP_UPSCALER_SCALE overrides.
const NATIVE: f32 = 0.98;
const QUALITY: f32 = 2.0 / 3.0;

/// The host upscaler's Auto choice, shared with the F10 value label:
/// Quality (2/3) on both profiles. Series X once took Performance (0.5:
/// 540p rendered for a 1080p display, visibly soft); an explicit
/// `upscaler_scale` still picks any other.
pub const fn default_scale(console: Console) -> f32 {
    match console {
        Console::SeriesS | Console::SeriesX => QUALITY,
    }
}

fn resolved_scale(scale: f32, console: Console, upscaler: u32, output: Option<(u32, u32)>) -> f32 {
    if console == Console::SeriesS && scale >= NATIVE && (scale != 1.0 || !native_allowed(console, upscaler, output)) {
        return QUALITY;
    }
    scale
}

fn request_for(console: Console, upscaler: u32, requested: u32, output: Option<(u32, u32)>) -> u64 {
    // No host scale applies to TAAU. Changing a dormant preference must
    // not trigger a frame reset while the title handles upscaling.
    if upscaler == OWN {
        return 0;
    }
    let scale = if requested == DEFAULT { default_scale(console) } else { f32::from_bits(requested) };
    let scale = resolved_scale(scale, console, upscaler, output);
    u64::from(scale.to_bits()) | u64::from(upscaler) << UPSCALER_SHIFT
}

fn asked_for() -> u64 {
    let request = request_for(crate::console::current(), asked_upscaler(), ASKED_SCALE.load(Relaxed), BUDGETED_OUTPUT.get().copied());
    with_fsr_version(request, ASKED_FSR_3_1.load(Relaxed))
}

/// `request` with the FSR version in it. Only FSR has one: to another
/// upscaler a change of it is no change, and no reset.
fn with_fsr_version(request: u64, three: bool) -> u64 {
    if three && upscaler_of(request) == FSR { request | FSR_3_1 } else { request }
}

fn native_fallback(taken: u64) -> bool {
    let requested = ASKED_SCALE.load(Relaxed);
    crate::console::current() == Console::SeriesS
        && upscaler_of(taken) != OWN
        && requested != DEFAULT && f32::from_bits(requested) >= NATIVE
        && f32::from_bits(taken as u32) == QUALITY
}

/// Asks for an upscaler: [`OWN`], [`DLSS`] or [`FSR`]; `None` (or any other
/// number) for the default. From any thread, taken at the title's frame
/// reset (module comment).
pub fn ask_upscaler(which: Option<u32>) {
    let which = which.filter(|w| matches!(*w, OWN | DLSS | FSR | XESS)).unwrap_or(DEFAULT);
    if crate::rrraw::state::boot_mode() && which != DLSS {
        tracing::warn!("changing the upscaler while Beer RR raw is armed requires a restart");
        return;
    }
    ASKED_UPSCALER.store(which, Relaxed);
}

/// Asks for FSR 3.1 (`true`) or for the version the runtime picks for this
/// card; from any thread, taken at the title's frame reset.
pub fn ask_fsr_3_1(three: bool) {
    ASKED_FSR_3_1.store(three, Relaxed);
}

/// `upscaler` ([`DLSS`] or [`FSR`]) cannot answer in this run: why, for
/// [`status`].
pub fn missing(upscaler: u32, why: &str) {
    if let Some(slot) = upscaler.checked_sub(1).and_then(|i| MISSING.get(i as usize)) {
        let _ = slot.set(why.to_owned());
    }
}

/// Asks for a render size of `scale` of the output size (see
/// [`render_size`]); from any thread, taken at the title's frame
/// reset. None follows the console, including after an F10 reset.
pub fn ask_scale(scale: Option<f64>) {
    ASKED_SCALE.store(scale.map_or(DEFAULT, |value| (value as f32).to_bits()), Relaxed);
}

/// The title's frame reset is hooked ([`resetting`] is called from it) and
/// its request is the byte at `request`.
pub fn reset_hooked(request: usize) {
    RESET_REQUEST.store(request, Relaxed);
    // Both upscaler hooks are installed and the title has not started.
    if let Some(scale) = dlss_mip_scale(selection(), None) {
        crate::mip_bias::set_scale(Some(scale));
    }
}

/// The begin of the render thread's frames is hooked
/// ([`render_frame_begins`] is called from it).
pub fn render_thread_hooked() {
    RENDER_THREAD.store(true, Relaxed);
}

/// Neither DLSS nor FSR can answer in this run: why, for [`status`].
pub fn not_used(why: &str) {
    let _ = NOT_USED.set(why.to_owned());
}

/// What is asked for is taken while the title runs.
pub fn live() -> bool {
    NOT_USED.get().is_none() && RESET_REQUEST.load(Relaxed) != 0 && RENDER_THREAD.load(Relaxed)
}

fn unavailable(asked: u32, why: &str, missing: &[OnceLock<String>]) -> String {
    let detail = asked.checked_sub(1).and_then(|i| missing.get(i as usize)).and_then(OnceLock::get);
    match detail {
        Some(error) => format!("Not there: {why}. {}: {error}.", name(asked)),
        None => format!("Not there: {why}."),
    }
}

/// For the settings menu: how the upscaler stands against what was asked
/// for: which answers (and FSR's version), why one asked is not there, or
/// when what is asked is taken; empty with nothing to say.
pub fn status() -> String {
    if let Some(why) = NOT_USED.get() {
        return unavailable(ASKED_UPSCALER.load(Relaxed), why, &MISSING);
    }
    let mut said = Vec::new();
    let asked = ASKED_UPSCALER.load(Relaxed);
    if matches!(asked, DLSS | FSR | XESS) && !ready(asked) {
        let why = MISSING[asked as usize - 1].get().map_or("not readied", String::as_str);
        said.push(format!("{} not there: {why}.", name(asked)));
    }
    match TAKEN.load(Relaxed) {
        taken if taken != NOT_TAKEN && taken != asked_for() => {
            said.push(if live() { "Waits for the title's frame reset." } else { "Taken at the next start." }.to_owned());
        }
        taken if taken != NOT_TAKEN && native_fallback(taken) => {
            said.push("Series S native mode unavailable. Using Quality.".to_owned());
        }
        taken => match upscaler_of(if taken == NOT_TAKEN { asked_for() } else { taken }) {
            DLSS => said.push("DLSS answers.".to_owned()),
            FSR => {
                let version = crate::fsr::version();
                if taken != NOT_TAKEN && taken & FSR_3_1 != 0 && version.as_ref().is_some_and(|v| !v.starts_with("3.1")) {
                    said.push("FSR 3.1 is not to be had here.".to_owned());
                }
                said.push(version.map_or("FSR answers.".to_owned(), |v| format!("FSR {v} answers.")));
            }
            XESS => said.push(crate::xess::version().map_or("XeSS answers.".to_owned(), |v| format!("XeSS {v} answers."))),
            _ => {}
        },
    }
    said.join(" ")
}

/// What the title is answered with: at its first question what is asked,
/// from then on what its last frame reset took ([`resetting`]).
fn taken() -> u64 {
    let asked = asked_for();
    match TAKEN.compare_exchange(NOT_TAKEN, asked, Relaxed, Relaxed) {
        Ok(_) => asked,
        Err(taken) => taken,
    }
}

/// The title's render thread begins a frame: while what is asked is not
/// what the title was answered with, its request for the frame reset is
/// raised, here and on this thread so that the frame's end finds it at its
/// first test (module comment), and at every frame until the reset has
/// taken it.
pub fn render_frame_begins() {
    let request = RESET_REQUEST.load(Relaxed);
    let taken = TAKEN.load(Relaxed);
    if request != 0 && taken != NOT_TAKEN && taken != asked_for() {
        // SAFETY: the title's global in its mapped image, a byte its own
        // code sets to 1 (`frame_reset_request`) and reads on its update
        // and render threads.
        unsafe { (request as *mut u8).write_volatile(1) };
    }
}

/// The upscaler that answers as the title was last told, or as asked
/// before it was told anything (for the settings menu): [`OWN`], [`DLSS`]
/// or [`FSR`].
pub(crate) fn upscaler() -> u32 {
    upscaler_of(selection())
}

fn selection() -> u64 {
    match TAKEN.load(Relaxed) {
        NOT_TAKEN => asked_for(),
        taken => taken,
    }
}

/// DLSS or FSR answers as the title was last told, or as asked before it
/// was told anything (for the settings menu).
pub(crate) fn on() -> bool {
    upscaler() != OWN
}

// Tequila 94e3ef8: the first samplers can precede the first dispatch.
// Use only the selected, available DLSS backend and replace the provisional
// scale as soon as the title sizes its targets (including tile rounding).
fn dlss_mip_scale(selected: u64, measured: Option<f32>) -> Option<f32> {
    (upscaler_of(selected) == DLSS)
        .then(|| measured.unwrap_or_else(|| f32::from_bits(selected as u32)))
        .filter(|ratio| ratio.is_finite() && *ratio > 0.0)
}

/// The title's frame reset is about to set its output and render size, the
/// first thing it makes again: what is asked is taken from here on.
pub fn resetting() {
    SIZES.store(0, Relaxed);
    crate::slotfree::frame_reset();
    crate::rayregen::note_reset();
    crate::rr::reset_guides(None);
    // Beer RR: the raw chain's views and traces were of the old targets.
    crate::rrraw::state::reset_boot_generation();
    let asked = asked_for();
    let active = wanted() && NOT_USED.get().is_none() && upscaler_of(asked) != OWN;
    crate::mip_bias::set_scale(active.then(|| f32::from_bits(asked as u32)));
    let was = TAKEN.swap(asked, Relaxed);
    if was != asked {
        tracing::info!(
            upscaler = name(upscaler_of(asked)),
            scale = f32::from_bits(asked as u32),
            fsr_3_1 = asked & FSR_3_1 != 0,
            "upscaler: the settings' choice taken at the title's frame reset"
        );
        // (The title's own upscaler renders at the same part of the output
        // as Quality.)
        nr::make_room(if upscaler_of(asked) == OWN { QUALITY } else { f32::from_bits(asked as u32) });
    }
}

/// DLSS or FSR answers in place of the title's own upscaler (for the
/// detour of its pick): the layer answers the title's FidelityFX path.
pub fn answers() -> bool {
    NOT_USED.get().is_none() && upscaler_of(taken()) != OWN
}

/// Ask the title for the active image size before it builds its render targets.
/// NGX receives the actual dispatch rectangle, independent of context capacity.
pub fn render_size(width: i32, height: i32) -> (i32, i32) {
    let selected = taken();
    let mut scale = f32::from_bits(selected as u32);
    // Check the hook arguments too: a changed or substituted output must
    // never inherit a different size's permission to render natively.
    let mismatch = scale == 1.0
        && crate::console::current() == Console::SeriesS
        && BUDGETED_OUTPUT.get().copied() != Some((width as u32, height as u32));
    if mismatch {
        scale = QUALITY;
    }
    if mismatch || native_fallback(selected) {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                width, height, upscaler = name(upscaler_of(selected)),
                "Series S native mode unavailable. Using Quality. DLAA requires DLSS, scale 1.0 \
                 and verified render pools at a supported output up to 2560x1440."
            );
        }
    }
    let capped = lit_scale(width, height, scale);
    if capped < scale {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::info!(
                asked = scale,
                scale = capped,
                output = format_args!("{width}x{height}"),
                "upscaler: the render size is held to {} pixels a side, the most the title's tiled lighting reaches                  (said once)",
                MAX_TILES * GRID
            );
        }
        scale = capped;
    }
    let render = scaled_size(width, height, scale, upscaler_of(selected));
    // The size hook can be installed even if the mode hook failed.
    if width > 0 && render.0 > 0 && NOT_USED.get().is_none()
        && let Some(scale) = dlss_mip_scale(selected, Some(render.0 as f32 / width as f32))
    {
        crate::mip_bias::set_scale(Some(scale));
    }
    render
}

/// The most tiles of [`GRID`] pixels a side of the render size has. The
/// title's tiled lighting lists a tile as `y << 8 | x`, nothing of `x`
/// masked: tile 256 of a row is listed as tile 0 of another, so past pixel
/// 4096 no tile is lit (ultrawide native/DLAA at 5120 wide lost its right
/// side's lights). Ported from larp-more-better v0.6.3 (GPL-3.0-or-later).
const MAX_TILES: i32 = 256;

/// `scale`, or the largest one that keeps both sides of the render size
/// within [`MAX_TILES`] tiles: one scale for both, so the picture keeps its
/// shape.
fn lit_scale(width: i32, height: i32, scale: f32) -> f32 {
    let longest = width.max(height).max(1) as f32;
    scale.min((MAX_TILES * GRID) as f32 / longest)
}

fn scaled_size(width: i32, height: i32, scale: f32, backend: u32) -> (i32, i32) {
    // Scaled render targets must agree with the number of full 16x16 tiles.
    // For example, 3440x1440 Balanced rounded to 1995x835 in 0.6.2 (#807).
    // Native DLAA uses the output rectangle itself, including 1080-line modes.
    let unit = if backend == DLSS && scale == 1.0 { 1 } else { GRID };
    let side = |output: i32| {
        let lines = (f64::from(output) * f64::from(scale) / f64::from(unit)).round() as i32;
        lines.min(output / unit).max(1) * unit
    };
    (side(width), side(height))
}

// FidelityFX API constants (`ffx_api.h`, `ffx_upscale.h`).
const FFX_OK: u32 = 0;
const FFX_ERROR: u32 = 1;
const FFX_UNKNOWN_DESCTYPE: u32 = 2;
const FFX_PARAMETER: u32 = 6;
const CREATE_UPSCALE: u64 = 0x0001_0000;
const DISPATCH_UPSCALE: u64 = 0x0001_0001;
const QUERY_PHASE_COUNT: u64 = 0x0001_0004;
const QUERY_JITTER_OFFSET: u64 = 0x0001_0005;
const QUERY_GPU_MEMORY: u64 = 0x0001_0008;
/// `FFX_UPSCALE_ENABLE_*` create flags.
const FFX_HDR: u32 = 1 << 0;
const FFX_DISPLAY_RESOLUTION_MV: u32 = 1 << 1;
const FFX_MV_JITTERED: u32 = 1 << 2;
const FFX_DEPTH_INVERTED: u32 = 1 << 3;
const FFX_AUTO_EXPOSURE: u32 = 1 << 5;

// NGX constants (`nvsdk_ngx_defs.h`).
const NGX_VERSION_API: u32 = 0x15;
const NGX_ENGINE_CUSTOM: i32 = 0;
const NGX_FEATURE_SUPER_SAMPLING: i32 = 1;
const NGX_FEATURE_SUPER_SAMPLING_DENOISING: i32 = 13;
const DLSS_IS_HDR: i32 = 1 << 0;
const DLSS_MV_LOW_RES: i32 = 1 << 1;
const DLSS_MV_JITTERED: i32 = 1 << 2;
const DLSS_DEPTH_INVERTED: i32 = 1 << 3;
const DLSS_AUTO_EXPOSURE: i32 = 1 << 6;
/// `NVSDK_NGX_DLSS_Hint_Render_Preset_K`: DLSS 4's first transformer
/// model; kept as the fallback where a runtime refuses [`PRESET_M`].
const PRESET_K: u32 = 11;
/// `NVSDK_NGX_DLSS_Hint_Render_Preset_M`: DLSS 4.5's second-generation
/// transformer, the preset requested by default on an RTX 40 or 50
/// (larp-more-better v0.6.3, GPL-3.0-or-later; [`preset_by_card`]).
/// `LARP_DLSS_PRESET` still picks any other.
const PRESET_M: u32 = 13;
/// `NVSDK_NGX_RayReconstruction_Hint_Render_Preset_E` / `_F`: RR's
/// transformer of DLSS 4, and the second generation that came with DLSS 4.5.
const RR_PRESET_E: u32 = 5;
const RR_PRESET_F: u32 = 6;

/// `NVSDK_NGX_SUCCEED`.
pub(crate) fn succeeded(result: u32) -> bool {
    result & 0xFFF0_0000 != 0xBAD0_0000
}

// The core's exports (`nvsdk_ngx.h`; `__cdecl`, the Win64 convention).
type InitProjectId = unsafe extern "C" fn(
    project: *const u8,
    engine: i32,
    engine_version: *const u8,
    data_path: *const u16,
    device: *mut c_void,
    version: u32,
    info: *const CommonInfo,
) -> u32;
pub(crate) type GetParams = unsafe extern "C" fn(out: *mut *mut Params) -> u32;
pub(crate) type DestroyParams = unsafe extern "C" fn(params: *mut Params) -> u32;
pub(crate) type CreateFeature =
    unsafe extern "C" fn(list: *mut c_void, feature: i32, params: *mut Params, handle: *mut *mut c_void) -> u32;
pub(crate) type EvaluateFeature =
    unsafe extern "C" fn(list: *mut c_void, handle: *const c_void, params: *const Params, progress: *const c_void) -> u32;
pub(crate) type ReleaseFeature = unsafe extern "C" fn(handle: *mut c_void) -> u32;
type LogCallback = unsafe extern "C" fn(message: *const u8, level: u32, feature: i32);

/// `NVSDK_NGX_FeatureCommonInfo`.
#[repr(C)]
struct CommonInfo {
    paths: *const *const u16,
    path_count: u32,
    internal: *mut c_void,
    log: Option<LogCallback>,
    log_level: u32,
    other_sinks_off: bool,
}

/// `NVSDK_NGX_Parameter`: a C++ object, its virtual function table first.
#[repr(C)]
pub(crate) struct Params {
    vtable: *const usize,
}

/// Where each `Set` and `Get` overload of `NVSDK_NGX_Parameter` is in its
/// table. Declared: `Set` for u64, f32, f64, u32, i32, D3D11, D3D12,
/// pointer, the same eight `Get`, then `Reset`. MSVC places the overloads
/// of one name in reverse order of declaration; which layout the core has
/// is found at start ([`probe`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Layout {
    set_u32: usize,
    set_i32: usize,
    set_f32: usize,
    set_d3d12: usize,
    set_pointer: usize,
    get_u32: usize,
    get_i32: usize,
    get_f32: usize,
    name: &'static str,
}

const LAYOUTS: [Layout; 2] = [
    Layout {
        set_u32: 4,
        set_i32: 3,
        set_f32: 6,
        set_d3d12: 1,
        set_pointer: 0,
        get_u32: 12,
        get_i32: 11,
        get_f32: 14,
        name: "overloads in reverse order",
    },
    Layout {
        set_u32: 3,
        set_i32: 4,
        set_f32: 1,
        set_d3d12: 6,
        set_pointer: 7,
        get_u32: 11,
        get_i32: 12,
        get_f32: 9,
        name: "overloads in declared order",
    },
];

/// A parameter map of NGX's and the layout of its table.
#[derive(Clone, Copy)]
pub(crate) struct Map {
    pub(crate) params: *mut Params,
    pub(crate) layout: Layout,
}

impl Map {
    fn slot(&self, index: usize) -> usize {
        // SAFETY: a live map from the core; its table has 17 entries and
        // every index here is below that.
        unsafe { (*self.params).vtable.add(index).read() }
    }

    pub(crate) fn set_u32(&self, name: &std::ffi::CStr, value: u32) {
        // SAFETY: the table's entry for this overload ([`Layout`]).
        let f: unsafe extern "C" fn(*mut Params, *const u8, u32) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_u32)) };
        // SAFETY: a live map and a terminated name.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    pub(crate) fn set_i32(&self, name: &std::ffi::CStr, value: i32) {
        // SAFETY: as `set_u32`.
        let f: unsafe extern "C" fn(*mut Params, *const u8, i32) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_i32)) };
        // SAFETY: as `set_u32`.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    pub(crate) fn set_f32(&self, name: &std::ffi::CStr, value: f32) {
        // SAFETY: as `set_u32`.
        let f: unsafe extern "C" fn(*mut Params, *const u8, f32) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_f32)) };
        // SAFETY: as `set_u32`.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    pub(crate) fn set_resource(&self, name: &std::ffi::CStr, value: *mut c_void) {
        // SAFETY: as `set_u32`.
        let f: unsafe extern "C" fn(*mut Params, *const u8, *mut c_void) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_d3d12)) };
        // SAFETY: as `set_u32`; NGX holds no reference to the resource.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    pub(crate) fn set_pointer(&self, name: &std::ffi::CStr, value: *const c_void) {
        // SAFETY: this is the void-pointer setter, with a live map and a terminated name.
        let f: unsafe extern "C" fn(*mut Params, *const u8, *const c_void) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_pointer)) };
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    /// A `Get` overload into eight bytes (wider than any of the kinds read).
    fn get(&self, index: usize, name: &std::ffi::CStr) -> Option<u64> {
        let mut out = 0u64;
        // SAFETY: the table's entry; every overload takes a pointer to at
        // most eight bytes.
        let f: unsafe extern "C" fn(*const Params, *const u8, *mut u64) -> u32 =
            unsafe { std::mem::transmute(self.slot(index)) };
        // SAFETY: a live map, a terminated name and eight writable bytes.
        let result = unsafe { f(self.params, name.as_ptr().cast(), &mut out) };
        succeeded(result).then_some(out)
    }

    pub(crate) fn get_i32(&self, name: &std::ffi::CStr) -> Option<i32> {
        self.get(self.layout.get_i32, name).map(|v| v as u32 as i32)
    }

    pub(crate) fn get_u32(&self, name: &std::ffi::CStr) -> Option<u32> {
        self.get(self.layout.get_u32, name).map(|v| v as u32)
    }
}

/// The core's functions and what init gave.
pub(crate) struct Ngx {
    pub(crate) allocate: GetParams,
    /// `NVSDK_NGX_D3D12_GetCapabilityParameters`: a map of the caller's own
    /// with the core's capabilities in it ([`crate::dlss::nr`] makes its
    /// feature with one).
    pub(crate) capability: GetParams,
    /// Keep the model directory distinct from the other NGX search paths.
    model_dir: Option<String>,
    extra_dirs: Vec<String>,
    pub(crate) destroy: DestroyParams,
    pub(crate) create: CreateFeature,
    pub(crate) evaluate: EvaluateFeature,
    pub(crate) release: ReleaseFeature,
    pub(crate) layout: Layout,
    preset: u32,
    negate_jitter: bool,
    rr_available: bool,
}

// SAFETY: function pointers into the core, and plain values.
unsafe impl Send for Ngx {}
// SAFETY: as above; calls into NGX go under [`LOCK`].
unsafe impl Sync for Ngx {}

static NGX: OnceLock<Ngx> = OnceLock::new();

/// The core, once [`prepare`] made it ready.
pub(crate) fn ngx() -> Option<&'static Ngx> {
    NGX.get()
}

pub fn rr_available() -> bool {
    NGX.get().is_some_and(|ngx| ngx.rr_available)
}

/// Whether startup would use DLSS with the RR runtime available.
pub fn rr_at_start() -> bool {
    rr_available() && asked_upscaler() == DLSS
}

/// NGX's calls are not thread-safe: every one goes under this.
static LOCK: Mutex<()> = Mutex::new(());

pub(crate) fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// [`lock`], if nothing of NGX runs now.
pub(crate) fn try_lock() -> Option<std::sync::MutexGuard<'static, ()>> {
    match LOCK.try_lock() {
        Ok(guard) => Some(guard),
        Err(std::sync::TryLockError::Poisoned(e)) => Some(e.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => None,
    }
}

/// A UTF-16 string, terminated.
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// The folders the registry names for NGX's core, in the order NVIDIA's
/// own loader reads them (`nvsdk_ngx_loader.h`): the driver's keys (a
/// driver installed into the driver store), then the older location, which
/// is the one Wine and Proton set. The loader's first source, a query of
/// the adapter for the same path, is not made.
fn core_folders() -> Vec<String> {
    [
        (r"SYSTEM\CurrentControlSet\Services\nvlddmkm\Parameters\NGXCore", "NGXPath"),
        (r"SYSTEM\CurrentControlSet\Services\nvlddmkm\NGXCore", "NGXPath"),
        (r"SOFTWARE\NVIDIA Corporation\Global\NGXCore", "FullPath"),
    ]
    .into_iter()
    .filter_map(|(key, value)| registry_text(key, value))
    .collect()
}

/// A text value under `HKEY_LOCAL_MACHINE`.
pub(super) fn registry_text(key: &str, value: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let key = wide(key);
    let value = wide(value);
    let mut buffer = vec![0u16; 1024];
    let mut bytes = (buffer.len() * 2) as u32;
    // SAFETY: terminated strings and a buffer of `bytes` bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != 0 {
        return None;
    }
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..len]))
}

/// Loads NGX's core: from the registry's folders, else by name.
fn load_core() -> Result<(usize, String), String> {
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
    let mut tried = Vec::new();
    let named = core_folders().into_iter().map(|folder| format!(r"{}\_nvngx.dll", folder.trim_end_matches('\\')));
    for path in named.chain(["_nvngx.dll".to_owned(), "nvngx.dll".to_owned()]) {
        let w = wide(&path);
        // SAFETY: a terminated path.
        let module = unsafe { LoadLibraryW(w.as_ptr()) };
        if !module.is_null() {
            return Ok((module as usize, path));
        }
        tried.push(path);
    }
    Err(format!("no NGX core ({})", tried.join(", ")))
}

fn export(module: usize, name: &std::ffi::CStr) -> Result<usize, String> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    // SAFETY: a loaded module and a terminated name.
    match unsafe { GetProcAddress(module as _, name.as_ptr().cast()) } {
        Some(f) => Ok(f as usize),
        None => Err(format!("the NGX core has no {}", name.to_string_lossy())),
    }
}

/// NGX's own log lines (`LARP_DLSS_LOG=1`).
unsafe extern "C" fn ngx_log(message: *const u8, _level: u32, _feature: i32) {
    if message.is_null() {
        return;
    }
    // SAFETY: NGX passes a terminated string, valid for the call.
    let text = unsafe { std::ffi::CStr::from_ptr(message.cast()) };
    tracing::debug!("NGX: the library says: {}", text.to_string_lossy().trim_end());
}

/// Which layout the core's parameter maps have: an integer and a float set
/// and read back on a map of its own. None if neither layout reads them.
fn probe(allocate: GetParams, destroy: DestroyParams) -> Option<Layout> {
    for layout in LAYOUTS {
        let mut params = std::ptr::null_mut();
        // SAFETY: the core's export; it writes the map's pointer.
        if !succeeded(unsafe { allocate(&mut params) }) || params.is_null() {
            return None;
        }
        let map = Map { params, layout };
        map.set_u32(c"larp.probe.u32", 0x1234_5678);
        map.set_f32(c"larp.probe.f32", 2.5);
        let whole = map.get_u32(c"larp.probe.u32") == Some(0x1234_5678)
            && map.get(layout.get_f32, c"larp.probe.f32").map(|v| v as u32) == Some(2.5f32.to_bits());
        // SAFETY: a map from `allocate`.
        unsafe { destroy(params) };
        if whole {
            return Some(layout);
        }
    }
    None
}

/// The NVIDIA driver's release in hundredths (580.00 = 58000), by
/// NvAPI_SYS_GetDriverAndBranchVersion (`nvapi_interface.h`).
pub(crate) fn driver_version() -> Option<u32> {
    let query = crate::reflex::interface().ok()?;
    // SAFETY: NvAPI's initialized query interface, no reference taken.
    let ptr = unsafe { query(0x2926_AAAD) };
    if ptr.is_null() {
        return None;
    }
    let mut version = 0;
    let mut branch = [0u8; 64];
    // SAFETY: NvU32* and NvAPI_ShortString outputs of this query.
    let get: unsafe extern "C" fn(*mut u32, *mut u8) -> i32 = unsafe { std::mem::transmute(ptr) };
    // SAFETY: both outputs have the sizes declared by NVAPI.
    let status = unsafe { get(&mut version, branch.as_mut_ptr()) };
    (status == 0 && version != 0).then_some(version)
}

/// The preset asked (`LARP_DLSS_PRESET`: a letter or the number), else the
/// card's ([`preset_by_card`]).
fn preset() -> u32 {
    use crate::framewarp::mfg::{Arch, arch};
    parse_preset(std::env::var("LARP_DLSS_PRESET").ok().as_deref())
        .unwrap_or_else(|| preset_by_card(arch() == Arch::AmpereTuring, crate::streamline::dlss_int8_wanted()))
}

/// The preset for a card with nothing asked: M, and K on an RTX 20 or 30.
/// Those compute M without FP8, which takes 14 to 24 % of their frame rate and
/// twice the memory of K (press tests; an RTX 3080 Ti at 4K, Quality: 42 fps
/// with K, 32 with M). The INT8 package brings them kernels of its own for M.
// The split by card is VODKA v0.9.1's (a7faaf53, skuzadev), GPL-3.0-or-later.
const fn preset_by_card(without_fp8: bool, int8_kernels: bool) -> u32 {
    if without_fp8 && !int8_kernels { PRESET_K } else { PRESET_M }
}

/// `LARP_DLSS_PRESET` as a preset number: a letter `A`..`O` or the number;
/// `None` for unset or unreadable (the default, [`preset_by_card`]).
fn parse_preset(raw: Option<&str>) -> Option<u32> {
    let v = raw?.trim();
    match v.parse::<u32>() {
        Ok(n) => Some(n),
        Err(_) => match v.to_ascii_uppercase().as_bytes() {
            [c @ b'A'..=b'O'] => Some(u32::from(c - b'A') + 1),
            _ => None,
        },
    }
}

/// The Super Resolution presets to make a feature with, in turn: the one
/// asked, then (only for the default M, never an explicit user choice) K,
/// for a DLSS runtime older than 310.4 that has no preset M.
fn sr_presets(asked: u32, explicit: bool) -> Vec<u32> {
    let mut presets = vec![asked];
    if !explicit && asked == PRESET_M {
        presets.push(PRESET_K);
    }
    presets
}

fn preset_explicit() -> bool {
    static EXPLICIT: OnceLock<bool> = OnceLock::new();
    *EXPLICIT.get_or_init(|| parse_preset(std::env::var("LARP_DLSS_PRESET").ok().as_deref()).is_some())
}

/// The first NVIDIA driver that has RR's preset F (580.00, in hundredths).
// The check is VODKA v0.9.1's (07f9db80, skuzadev), GPL-3.0-or-later.
const RR_F_DRIVER: u32 = 58_000;

/// Whether the driver is known and too old for RR's preset F.
fn rr_f_missing() -> bool {
    static MISSING: OnceLock<bool> = OnceLock::new();
    *MISSING.get_or_init(|| {
        let old = driver_version().filter(|&v| v < RR_F_DRIVER);
        if let Some(v) = old {
            tracing::warn!("DLSS RR: NVIDIA driver {}.{:02} is older than 580.00 and has no preset F: preset E stands in for it", v / 100, v % 100);
        }
        old.is_some()
    })
}

/// Whether NGX perf-quality value `quality` ([`perf_quality`]) is a
/// performance mode: MaxPerf (0) or UltraPerformance (3).
const fn performance_mode(quality: i32) -> bool {
    matches!(quality, 0 | 3)
}

/// RR's preset for a mode: the one asked, else (0, the default) D, avoiding the road and tail-light ghosting reported with E and F.
/// E and F remain selectable explicitly; E stands in for F where the driver lacks it (`f_missing`, [`rr_f_missing`]).
const fn rr_render_preset(preset: u32, _performance_mode: bool, f_missing: bool) -> u32 {
    const RR_PRESET_D: u32 = 4;
    match preset {
        0 => RR_PRESET_D,
        RR_PRESET_F if f_missing => RR_PRESET_E,
        preset => preset,
    }
}

/// Ray Reconstruction's six hints for `preset` ([`rr_render_preset`]), one a
/// mode: without them `nvngx_dlssd.dll` picks by itself. After
/// larp-more-better v0.6.3 (GPL-3.0-or-later).
fn rr_preset_hints(preset: u32, f_missing: bool) -> [(&'static std::ffi::CStr, u32); 6] {
    [
        (c"RayReconstruction.Hint.Render.Preset.DLAA", false),
        (c"RayReconstruction.Hint.Render.Preset.UltraQuality", false),
        (c"RayReconstruction.Hint.Render.Preset.Quality", false),
        (c"RayReconstruction.Hint.Render.Preset.Balanced", false),
        (c"RayReconstruction.Hint.Render.Preset.Performance", true),
        (c"RayReconstruction.Hint.Render.Preset.UltraPerformance", true),
    ]
    .map(|(mode, performance)| (mode, rr_render_preset(preset, performance, f_missing)))
}

fn preset_name(preset: u32) -> String {
    match preset {
        0 => "default".to_owned(),
        1..=15 => char::from(b'A' + (preset - 1) as u8).to_string(),
        n => n.to_string(),
    }
}

/// The preset of the Super Resolution feature made last (0: none yet).
static SR_PRESET: AtomicU32 = AtomicU32::new(0);
/// Publish the kind and accepted preset together. SR preset 0 is a valid
/// request, distinct from no evaluation and from a standby SR creation.
static ACTIVE_PRESET: AtomicU64 = AtomicU64::new(0);
const ACTIVE_SR: u64 = 1 << 32;
const ACTIVE_RR: u64 = 2 << 32;

fn resolve_active_preset(active: u64, sr: u32, configured: u32) -> u32 {
    if active != 0 {
        active as u32
    } else if sr != 0 {
        sr
    } else {
        configured
    }
}

pub(crate) fn active_preset() -> Option<String> {
    NGX.get().filter(|_| upscaler() == DLSS).map(|ngx| {
        preset_name(resolve_active_preset(ACTIVE_PRESET.load(Relaxed), SR_PRESET.load(Relaxed), ngx.preset))
    })
}

pub(crate) fn log_state(reason: &str) {
    // A settings change may precede device selection. Don't probe or cache
    // the adapter just to report an as-yet undecided SR default.
    let sr = NGX.get().map(|ngx| ngx.preset).or_else(|| parse_preset(std::env::var("LARP_DLSS_PRESET").ok().as_deref()));
    let active = ACTIVE_PRESET.load(Relaxed);
    tracing::info!(
        target: "dlss_state",
        reason,
        rt_mode = %std::env::var("LARP_RT").unwrap_or_else(|_| "unset".to_owned()),
        rr_asked = crate::rr::asked(),
        rr_available = rr_available(),
        rr_vram_deferred = crate::rr::is_vram_deferred(),
        rr_forced = crate::rr::forced(),
        firefly_bias_fix = bias_mask::firefly_fix(),
        sr_preset = %sr.map_or_else(|| "auto".to_owned(), preset_name),
        rr_preset = %preset_name(crate::rr::preset()),
        active_preset = %preset_name(resolve_active_preset(active, SR_PRESET.load(Relaxed), sr.unwrap_or_default())),
        active_rr = active & ACTIVE_RR != 0,
        "dlss/rr state"
    );
}

/// NGX searches the executable and the optional model directory. An
/// already-loaded runtime can also come from the driver or an interposer.
fn rr_runtime_present(model: Option<&str>) -> bool {
    const DLL: &str = "nvngx_dlssd.dll";
    let name = wide(DLL);
    // SAFETY: the module name is terminated; this lookup leaves NGX in charge of loading it.
    let loaded = unsafe { windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(name.as_ptr()) };
    !loaded.is_null()
        || model.is_some_and(|dir| std::path::Path::new(dir).join(DLL).is_file())
        || std::env::current_exe().ok().is_some_and(|exe| exe.with_file_name(DLL).is_file())
        || std::path::Path::new(DLL).is_file()
}

/// Makes NGX ready on the host device, before the title runs: loads the
/// core, initialises it with a project identifier, asks whether DLSS is
/// there and checks the parameter maps' layout. Ok: the line to print;
/// Err: why DLSS is not used.
pub fn prepare() -> Result<String, String> {
    let _zone = larp_tracy::zone!("upscaler: prepare");
    let host = crate::host::host().ok_or("no host D3D12 device")?;
    if !larp_shader::emit::host_nvidia() {
        return Err("DLSS requires an NVIDIA adapter".to_owned());
    }
    let (module, core) = load_core()?;
    let init = export(module, c"NVSDK_NGX_D3D12_Init_ProjectID")?;
    let get_capability = export(module, c"NVSDK_NGX_D3D12_GetCapabilityParameters")?;
    let allocate = export(module, c"NVSDK_NGX_D3D12_AllocateParameters")?;
    let destroy = export(module, c"NVSDK_NGX_D3D12_DestroyParameters")?;
    let create = export(module, c"NVSDK_NGX_D3D12_CreateFeature")?;
    let evaluate = export(module, c"NVSDK_NGX_D3D12_EvaluateFeature")?;
    let release = export(module, c"NVSDK_NGX_D3D12_ReleaseFeature")?;
    // SAFETY: the core's exports, of these signatures (`nvsdk_ngx.h`).
    let (init, get_capability, allocate, destroy, create, evaluate, release): (
        InitProjectId,
        GetParams,
        GetParams,
        DestroyParams,
        CreateFeature,
        EvaluateFeature,
        ReleaseFeature,
    ) = unsafe {
        (
            std::mem::transmute::<usize, InitProjectId>(init),
            std::mem::transmute::<usize, GetParams>(get_capability),
            std::mem::transmute::<usize, GetParams>(allocate),
            std::mem::transmute::<usize, DestroyParams>(destroy),
            std::mem::transmute::<usize, CreateFeature>(create),
            std::mem::transmute::<usize, EvaluateFeature>(evaluate),
            std::mem::transmute::<usize, ReleaseFeature>(release),
        )
    };
    // The model's folder (plus any Reflex 2 latewarp folder), searched after the program's own.
    let model = std::env::var("LARP_DLSS_PATH").ok().filter(|p| !p.trim().is_empty());
    let mut extra_dirs: Vec<String> = Vec::new();
    for extra in [
        std::env::var("LARP_LATEWARP_PATH").ok(),
        std::env::var("LARP_STREAMLINE_DIR").ok(),
        crate::framewarp::latewarp_search_dir(),
    ]
    .into_iter()
    .flatten()
    {
        let t = extra.trim();
        if !t.is_empty() && !model.iter().chain(&extra_dirs).any(|d| d.eq_ignore_ascii_case(t)) {
            extra_dirs.push(t.to_owned());
        }
    }
    // Kept for the run: NGX may look in these folders after init returns.
    let paths: &'static [*const u16] = Box::leak(
        model
            .iter()
            .chain(&extra_dirs)
            .map(|p| Box::leak(wide(p).into_boxed_slice()).as_ptr())
            .collect::<Vec<_>>()
            .into_boxed_slice(),
    );
    let log = std::env::var_os("LARP_DLSS_LOG").is_some_and(|v| v == "1");
    let info: &'static CommonInfo = Box::leak(Box::new(CommonInfo {
        paths: if paths.is_empty() { std::ptr::null() } else { paths.as_ptr() },
        path_count: paths.len() as u32,
        internal: std::ptr::null_mut(),
        log: log.then_some(ngx_log as LogCallback),
        log_level: u32::from(log),
        other_sinks_off: false,
    }));
    // NGX writes its own files (logs) under this folder.
    let data = wide(&std::env::temp_dir().to_string_lossy());
    // A project identifier of ours (GUID form), engine "custom".
    const PROJECT: &std::ffi::CStr = c"6e0c1f52-5b0a-4c1e-9d63-2f1a7c9b4d10";
    // SAFETY: the export, with terminated strings, the live host device and
    // an information block that outlives the call.
    let result = unsafe {
        init(
            PROJECT.as_ptr().cast(),
            NGX_ENGINE_CUSTOM,
            c"1.0".as_ptr().cast(),
            data.as_ptr(),
            host.device.as_raw(),
            NGX_VERSION_API,
            info,
        )
    };
    if !succeeded(result) {
        return Err(format!("NGX init refused ({result:#x}; core {core})"));
    }
    let held = lock();
    let layout = probe(allocate, destroy).ok_or("NGX's parameter maps have neither known layout")?;
    let mut caps = std::ptr::null_mut();
    // SAFETY: the export; it writes the map's pointer.
    let result = unsafe { get_capability(&mut caps) };
    if !succeeded(result) || caps.is_null() {
        return Err(format!("NGX gave no capability parameters ({result:#x})"));
    }
    let map = Map { params: caps, layout };
    let available = map.get_i32(c"SuperSampling.Available");
    let old_driver = map.get_i32(c"SuperSampling.NeedsUpdatedDriver");
    let init_result = map.get_i32(c"SuperSampling.FeatureInitResult");
    let rr_capable = map.get_i32(c"SuperSamplingDenoising.Available") == Some(1);
    let rr_available = rr_capable && rr_runtime_present(model.as_deref());
    // SAFETY: a map from `get_capability`, which the caller destroys.
    unsafe { destroy(caps) };
    drop(held);
    if old_driver.is_some_and(|v| v != 0) {
        return Err("DLSS needs a newer driver".to_owned());
    }
    if available != Some(1) {
        return Err(format!(
            "DLSS is not available (SuperSampling.Available {available:?}, FeatureInitResult {init_result:?}; \
             model folder {})",
            model.as_deref().unwrap_or("none: LARP_DLSS_PATH unset")
        ));
    }
    let preset = preset();
    let negate_jitter = std::env::var("LARP_DLSS_JITTER").as_deref() == Ok("negate");
    let _ = NGX.set(Ngx {
        allocate,
        capability: get_capability,
        model_dir: model.clone(),
        extra_dirs,
        destroy,
        create,
        evaluate,
        release,
        layout,
        preset,
        negate_jitter,
        rr_available,
    });
    log_state("init");
    Ok(format!(
        "NGX core {core}, model folder {}, preset {}, RR {}, parameter maps with {}{}",
        model.as_deref().unwrap_or("none (the program's own)"),
        preset_name(preset),
        if rr_available { "available" } else { "unavailable" },
        layout.name,
        if negate_jitter { ", jitter negated (LARP_DLSS_JITTER=negate)" } else { "" }
    ))
}

/// The title's mode pick went through the detour: `picked` is what the
/// title's function gave, `answered` what the title is told.
pub fn mode_picked(picked: u32, answered: u32) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if picked != answered && !SAID.swap(true, Relaxed) {
        tracing::debug!(picked, answered, "upscaler: the title's mode pick answered with FidelityFX in place of its own, run by DLSS or FSR");
    }
    FORCED.fetch_add(u64::from(picked != answered), Relaxed);
}

/// A DLSS feature and the parameter map it is evaluated with. Released
/// when the last share goes: the context's, and each host list's that
/// evaluated it ([`crate::host::HostList::hold`]), let go once it has run.
struct Feature {
    handle: usize,
    params: usize,
    /// Render and output size it was made for.
    render: [u32; 2],
    output: [u32; 2],
    quality: i32,
    /// Made to find the exposure itself (the context's flag, or a dispatch
    /// without an exposure texture).
    auto_exposure: bool,
    /// None for Super Resolution, or whether RR packs roughness with normals.
    packed: Option<bool>,
    /// Preset accepted when this feature was created (SR or RR).
    preset: u32,
    last_evaluated: AtomicU64,
    idle_release: AtomicBool,
}

impl Feature {
    fn evaluated(&self) {
        let active = u64::from(self.preset) | if self.packed.is_some() { ACTIVE_RR } else { ACTIVE_SR };
        if ACTIVE_PRESET.swap(active, Relaxed) != active {
            log_state("eval_switch");
        }
    }
}

impl Drop for Feature {
    fn drop(&mut self) {
        let Some(ngx) = NGX.get() else { return };
        let host = crate::host::host();
        // SAFETY: read-only device health query on a live host device.
        let device_healthy = host.is_none_or(|h| unsafe { h.device.GetDeviceRemovedReason() }.is_ok());
        let measured = if self.idle_release.load(Relaxed) && device_healthy { host } else { None };
        let _held = lock();
        let before = measured.and_then(|host| host.video_memory_groups());
        // SAFETY: a handle and a map from the core, used by nothing that is
        // still to run (every list that evaluated it held a share); skipped
        // cleanly if the D3D12 device was already removed or reset.
        if device_healthy {
            unsafe {
                if self.handle != 0 {
                    let result = (ngx.release)(self.handle as *mut c_void);
                    if !succeeded(result) {
                        tracing::warn!(result = format_args!("{result:#x}"), "DLSS: a feature could not be released");
                    }
                }
                if self.params != 0 {
                    (ngx.destroy)(self.params as *mut Params);
                }
            }
        }
        let after = measured.filter(|_| before.is_some()).and_then(|host| host.video_memory_groups());
        drop(_held);
        RELEASED.fetch_add(1, Relaxed);
        if let (Some(before), Some(after)) = (before, after) {
            log_idle_release_video_memory(before, after);
        }
    }
}

fn log_idle_release_video_memory(before: [[u64; 4]; 2], after: [[u64; 4]; 2]) {
    let segment = |i: usize| {
        let initial = before[i][1];
        let current = after[i][1];
        let delta_mib = ((i128::from(current) - i128::from(initial)) / (1 << 20)) as i64;
        (initial >> 20, current >> 20, delta_mib)
    };
    let (local_before, local_after, local_delta) = segment(0);
    let (nonlocal_before, nonlocal_after, nonlocal_delta) = segment(1);
    tracing::info!(
        target: "vram_telemetry",
        feature = "upscaler",
        local_mib_before = local_before,
        local_mib_after = local_after,
        local_mib_delta = local_delta,
        nonlocal_mib_before = nonlocal_before,
        nonlocal_mib_after = nonlocal_after,
        nonlocal_mib_delta = nonlocal_delta,
        "vram_feature_idle_release"
    );
}

/// Dispatch limit for a brief RR miss while SR is released (0 disables).
/// A separate two-present limit applies even with a larger override.
fn rr_hold_frames() -> u32 {
    static FRAMES: OnceLock<u32> = OnceLock::new();
    *FRAMES.get_or_init(|| {
        std::env::var("LARP_RR_HOLD_FRAMES")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(8)
            .min(60)
    })
}

/// `LARP_RR_BRIEF_MISS` (3 unless said, 0 off, 60 at most): the dispatches
/// after the last by Ray Reconstruction that go up plain when its guides are
/// missing and no Super Resolution feature is there. The first frame after
/// the pause menu or a cut has no G-buffer yet, and the next one has: on a
/// card past its target, Super Resolution was made for that one frame and let
/// go after it, a stop of 170 to 375 ms for a picture that had no history to
/// upscale from either. A longer miss makes the feature.
fn rr_brief_miss() -> u64 {
    static MISSES: OnceLock<u64> = OnceLock::new();
    *MISSES.get_or_init(|| {
        std::env::var("LARP_RR_BRIEF_MISS").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(3).min(60)
    })
}

static RR_HELD: AtomicU64 = AtomicU64::new(0);
/// Frames that went up plain in a brief miss ([`rr_brief_miss`]).
static RR_PLAIN: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy)]
struct RrPicture {
    dispatch: u64,
    last_rr_present: u64,
    output: usize,
}

impl RrPicture {
    fn can_hold(self, hold: u64, dispatch: u64, present: u64, output: usize, rr_ready: bool, sr_resident: bool) -> bool {
        // A loading screen can present hundreds of frames without a single
        // upscale dispatch. Never extend either window on a held picture.
        rr_ready
            && !sr_resident
            && output == self.output
            && dispatch.checked_sub(self.dispatch).is_some_and(|gap| (1..=hold).contains(&gap))
            && present.checked_sub(self.last_rr_present).is_some_and(|gap| gap <= 2)
    }

    /// Whether a miss at `dispatch` is among the first `most` since.
    fn missed_briefly(self, most: u64, dispatch: u64) -> bool {
        dispatch.checked_sub(self.dispatch).is_some_and(|gap| (1..=most).contains(&gap))
    }
}

/// A context the title made.
struct Context {
    flags: u32,
    max_render: [u32; 2],
    max_upscale: [u32; 2],
    feature: Mutex<FeatureSlot>,
    rr_feature: Mutex<FeatureSlot>,
    /// The feature in `rr_feature` was made ahead ([`make_ahead`]), and no
    /// dispatch has taken it yet.
    rr_ahead: AtomicBool,
    dispatches: AtomicU64,
    last_rr: Mutex<Option<RrPicture>>,
    /// Made for FSR: the runtime's side ([`crate::fsr`]); none, for DLSS.
    fsr: Option<crate::fsr::Context>,
    /// Made for XeSS: the runtime's side ([`crate::xess`]).
    xess: Option<crate::xess::Context>,
}

/// The contexts the title has now.
static OPEN: AtomicU64 = AtomicU64::new(0);

/// Whether the title has an upscaler context, so that a frame may come that
/// is dispatched through one.
fn has_context() -> bool {
    OPEN.load(Relaxed) != 0
}

/// Since the start: features made and released, the detour's answers that
/// were not the title's.
static CREATED: AtomicU64 = AtomicU64::new(0);
static RELEASED: AtomicU64 = AtomicU64::new(0);
static FORCED: AtomicU64 = AtomicU64::new(0);
/// Since the last report: evaluations, failed evaluations or creations,
/// resets asked, dispatches with nothing recorded (no host list or
/// resource), dispatches without an exposure texture, queries by type
/// (phase count, jitter, memory, other), and descriptions not known.
static EVALUATED: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU64 = AtomicU64::new(0);
static RESETS: AtomicU64 = AtomicU64::new(0);
static SKIPPED: AtomicU64 = AtomicU64::new(0);
static NO_EXPOSURE: AtomicU64 = AtomicU64::new(0);
static QUERIES: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// One snapshot so the overlay never mixes two dispatches during a resize.
static SIZES: AtomicU64 = AtomicU64::new(0);

/// For `crate::cutlog`: features made and released, histories begun again,
/// frames without Ray Reconstruction's guides that went up plain, and those
/// that kept its last picture.
pub(crate) fn cut_counts() -> [u64; 5] {
    [&CREATED, &RELEASED, &RESETS, &RR_PLAIN, &RR_HELD].map(|n| n.load(Relaxed))
}

fn pack_sizes(sizes: [u32; 4]) -> u64 {
    if sizes.iter().any(|&side| side == 0 || side > u16::MAX as u32) {
        return 0;
    }
    sizes.into_iter().fold(0, |bits, side| (bits << 16) | u64::from(side))
}

fn unpack_sizes(bits: u64) -> [u32; 4] {
    [48, 32, 16, 0].map(|shift| ((bits >> shift) & 0xffff) as u32)
}

pub(crate) fn dispatch_sizes() -> Option<[u32; 4]> {
    let bits = SIZES.load(Relaxed);
    (bits != 0).then(|| unpack_sizes(bits))
}

/// Whether Ray Reconstruction failed (creation or evaluation) at least once
/// this boot. Latched; the Beer raw route stays off for the rest of the boot.
pub(crate) fn rr_broken() -> bool {
    crate::rr::ever_failed()
}

/// Whether Ray Reconstruction is actually denoising: wanted, usable, and the
/// last evaluation was taken by RR rather than SR.
pub(crate) fn rr_denoising() -> bool {
    crate::rr::ready() && crate::rr::denoising_sustained()
}

/// The live render and output sizes of the running upscaler.
pub(crate) fn live_sizes() -> Option<([u32; 2], [u32; 2])> {
    dispatch_sizes().map(|[rw, rh, ow, oh]| ([rw, rh], [ow, oh]))
}

/// The live render size used by the raw reflection route.
pub(crate) fn raw_render() -> Option<[u32; 2]> {
    dispatch_sizes().map(|[rw, rh, _, _]| [rw, rh])
}

/// A left-handed, row-vector perspective projection (`w = +z`), as the RR
/// feature wants it for the raw reflection route. `None` for degenerate planes.
fn perspective_lh(near: f64, far: f64, fov: f64, aspect: f64, depth_inverted: bool) -> Option<[[f64; 4]; 4]> {
    const FAR_LIMIT: f64 = 1e30;
    if !(near.is_finite()
        && !far.is_nan()
        && near > 0.0
        && near < far.min(FAR_LIMIT)
        && fov.is_finite()
        && fov > 0.01
        && fov < 3.1
        && aspect.is_finite()
        && aspect > 0.1
        && aspect < 10.0)
    {
        return None;
    }
    let sy = 1.0 / (fov * 0.5).tan();
    let sx = sy / aspect;
    let (a, b) = match (far >= FAR_LIMIT, depth_inverted) {
        (false, false) => (far / (far - near), -near * far / (far - near)),
        (false, true) => (-near / (far - near), near * far / (far - near)),
        (true, false) => (1.0, -near),
        (true, true) => (0.0, near),
    };
    let to_clip = [[sx, 0.0, 0.0, 0.0], [0.0, sy, 0.0, 0.0], [0.0, 0.0, a, 1.0], [0.0, 0.0, b, 0.0]];
    to_clip.iter().flatten().all(|v| v.is_finite()).then_some(to_clip)
}

fn gpu_camera_matrices(
    cam: crate::rrhit::GpuCamera,
    render: [u32; 2],
    planes: [f32; 2],
    fov: f32,
    depth_inverted: bool,
) -> Option<[[[f32; 4]; 4]; 2]> {
    if planes.iter().any(|p| p.is_nan()) || render[0] == 0 || render[1] == 0 {
        return None;
    }
    let near = f64::from(planes[0].min(planes[1]));
    let far = f64::from(planes[0].max(planes[1]));
    let aspect = if cam.scale[0] > 0.0 && cam.scale[1] > 0.0 {
        f64::from(cam.scale[1] / cam.scale[0])
    } else {
        f64::from(render[0]) / f64::from(render[1])
    };
    let to_clip = perspective_lh(near, far, f64::from(fov), aspect, depth_inverted)?;
    Some([cam.world_to_view_lh, to_clip.map(|row| row.map(|v| v as f32))])
}

/// Converts the raw trace pose through the same handedness and translation
/// path as the stock resolve camera (Beer RR). The trace decoder has already
/// converted the title's origin offset.
pub(crate) fn raw_trace_camera_matrices(
    camera: crate::rrraw::hit::Camera,
    render: [u32; 2],
    planes: [f32; 2],
    fov: f32,
    depth_inverted: bool,
) -> Option<[[[f32; 4]; 4]; 2]> {
    if (camera.projection[3][2] > 0.0) != depth_inverted {
        return None;
    }
    let scale = [camera.projection[0][0], camera.projection[1][1]];
    let camera = crate::rrhit::GpuCamera::from_rh_pose(camera.world_to_view, camera.position, scale)?;
    gpu_camera_matrices(camera, render, planes, fov, depth_inverted)
}

/// Wait for the actual dispatch size when an upscaler is running.
pub(crate) fn output_size() -> Option<(u32, u32)> {
    if on() {
        dispatch_sizes().map(|[_, _, w, h]| (w, h))
    } else {
        BUDGETED_OUTPUT.get().copied()
    }
}

/// The jitter passed since the last report: x and y, least and most.
static JITTER: Mutex<Option<[f32; 4]>> = Mutex::new(None);
/// Diagnostics: the pre-exposure passed since the last report, least and
/// most, and how many were not finite.
#[cfg(feature = "diagnostics")]
static PRE_EXPOSURE: Mutex<Option<([f32; 2], u64)>> = Mutex::new(None);

/// Diagnostics: what a dispatch asks, as far as it stays the same from
/// frame to frame: the five resources (colour, depth, motion vectors,
/// exposure, output), the render and output sizes, a reset, and whether
/// the pre-exposure and the frame's time are finite and above 0.
#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Asked {
    resources: [usize; 5],
    sizes: [u32; 4],
    reset: bool,
    sound: [bool; 2],
}

/// Diagnostics: a line at each dispatch that asks something other than the
/// one before it ([`Asked`]), the first 200: the log then has the frame at
/// which the title changed a resource, asked a reset or passed a value no
/// evaluation can use (a picture that goes black and stays so after a
/// change of scene is one of these, or is not the upscaler's).
#[cfg(feature = "diagnostics")]
fn asked(now: Asked, pre_exposure: f32, frame_ms: f32) {
    static LAST: Mutex<Option<Asked>> = Mutex::new(None);
    static SAID: AtomicU64 = AtomicU64::new(0);
    {
        let mut p = PRE_EXPOSURE.lock().unwrap_or_else(|e| e.into_inner());
        let p = p.get_or_insert(([f32::MAX, f32::MIN], 0));
        if pre_exposure.is_finite() {
            p.0 = [p.0[0].min(pre_exposure), p.0[1].max(pre_exposure)];
        } else {
            p.1 += 1;
        }
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last == Some(now) {
        return;
    }
    let first = last.is_none();
    *last = Some(now);
    drop(last);
    if first || SAID.fetch_add(1, Relaxed) >= 200 {
        return;
    }
    let [colour, depth, vectors, exposure, output] = now.resources;
    tracing::debug!(
        frame = crate::frame::current(),
        colour = format_args!("{colour:#x}"),
        depth = format_args!("{depth:#x}"),
        motion_vectors = format_args!("{vectors:#x}"),
        exposure = format_args!("{exposure:#x}"),
        output = format_args!("{output:#x}"),
        render = format_args!("{}x{}", now.sizes[0], now.sizes[1]),
        upscale = format_args!("{}x{}", now.sizes[2], now.sizes[3]),
        reset = now.reset,
        pre_exposure,
        frame_ms,
        "upscaler: a dispatch asks other than the one before it"
    );
}

fn header_type(desc: *const u8) -> u64 {
    // SAFETY: the title passes a description, its type first.
    unsafe { desc.cast::<u64>().read_unaligned() }
}

fn read<T: Copy>(desc: *const u8, offset: usize) -> T {
    // SAFETY: a field of the description the title passed, by the layout
    // of `ffx_upscale.h`.
    unsafe { desc.add(offset).cast::<T>().read_unaligned() }
}

/// `ffxCreateContext(context, description, allocator)`: a context for the
/// upscaler taken ([`upscaler_of`]), fixed for its life; with the title's
/// own taken (the title took the FidelityFX path itself), for the default.
/// A context is written whatever the runtime answered: the title does not
/// test the result (`gctx_ffx_fsr_create_context_q`).
pub extern "system" fn create_context(context: *mut *mut c_void, desc: *const u8, _alloc: *const c_void) -> u32 {
    let _zone = larp_tracy::zone!("upscaler: create context");
    if context.is_null() || desc.is_null() {
        return FFX_PARAMETER;
    }
    if header_type(desc) != CREATE_UPSCALE {
        once_unknown("create", header_type(desc));
        return FFX_UNKNOWN_DESCTYPE;
    }
    let taken = taken();
    let upscaler = match upscaler_of(taken) {
        OWN => [DLSS, FSR].into_iter().find(|&u| ready(u)).unwrap_or(DLSS),
        u => u,
    };
    let (fsr, xess, code) = match upscaler {
        FSR => {
            let (fsr, code) = crate::fsr::create(desc, taken & FSR_3_1 != 0);
            (Some(fsr), None, code)
        }
        XESS => {
            let (xess, code) = crate::xess::create(desc);
            (None, Some(xess), code)
        }
        _ => (None, None, FFX_OK),
    };
    let ctx = Context {
        flags: read(desc, 0x10),
        max_render: [read(desc, 0x14), read(desc, 0x18)],
        max_upscale: [read(desc, 0x1C), read(desc, 0x20)],
        feature: Mutex::default(),
        rr_feature: Mutex::default(),
        rr_ahead: AtomicBool::new(false),
        dispatches: AtomicU64::new(0),
        last_rr: Mutex::new(None),
        fsr,
        xess,
    };
    tracing::info!(
        upscaler = name(upscaler),
        flags = format_args!("{:#x}", ctx.flags),
        hdr = ctx.flags & FFX_HDR != 0,
        depth_inverted = ctx.flags & FFX_DEPTH_INVERTED != 0,
        auto_exposure = ctx.flags & FFX_AUTO_EXPOSURE != 0,
        max_render = format_args!("{}x{}", ctx.max_render[0], ctx.max_render[1]),
        max_upscale = format_args!("{}x{}", ctx.max_upscale[0], ctx.max_upscale[1]),
        "upscaler: the title made its FidelityFX context"
    );
    crate::rayregen::note_depth_inverted(ctx.flags & FFX_DEPTH_INVERTED != 0);
    if upscaler == DLSS {
        crate::rr::make_ahead();
        menu::make_ahead();
    }
    let ctx = Arc::new(ctx);
    if upscaler == DLSS && crate::enabled_by_default("LARP_UPSCALER_AHEAD") {
        make_ahead(&ctx);
    }
    // SAFETY: the title's slot for the context.
    unsafe { context.write(Arc::into_raw(ctx).cast_mut().cast()) };
    OPEN.fetch_add(1, Relaxed);
    code
}

/// `ffxDestroyContext(context, allocator)`.
pub extern "system" fn destroy_context(context: *mut *mut c_void, _alloc: *const c_void) -> u32 {
    if context.is_null() {
        return FFX_PARAMETER;
    }
    // SAFETY: the title's slot, holding what `create_context` wrote.
    let ctx = unsafe { context.read() };
    if ctx.is_null() {
        return FFX_PARAMETER;
    }
    // SAFETY: made by `create_context`; the title destroys it once.
    let ctx = unsafe { Arc::from_raw(ctx.cast_const().cast::<Context>()) };
    for slot in [&ctx.feature, &ctx.rr_feature] {
        if let Some(feature) = take_feature(slot) {
            retire_feature(feature);
        }
    }
    reap_completed_leases(crate::frame::current(), crate::host::submissions());
    drop(ctx);
    // Fence-retired; the next combine remakes the ring.
    mask_combine::clear();
    sanitize::clear();
    // SAFETY: the title's slot.
    unsafe { context.write(std::ptr::null_mut()) };
    OPEN.fetch_sub(1, Relaxed);
    tracing::debug!("upscaler: the title destroyed its FidelityFX context");
    FFX_OK
}

/// The slot's feature, for a context that goes. None if a thread is making
/// one ahead ([`feature_ahead`]): no dispatch has used that one, and it goes
/// with that thread's share of the context.
fn take_feature<T>(slot: &Mutex<FeatureSlot<T>>) -> Option<Arc<T>> {
    match slot.try_lock() {
        Ok(mut slot) => slot.feature.take(),
        Err(TryLockError::Poisoned(e)) => e.into_inner().feature.take(),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// What must be free on the card for a feature to be made ahead: it takes
/// some 0.8 GB at an output of 3840x2160, beside what the title is loading.
const AHEAD_ROOM: u64 = 2 << 30;

/// Whether the card has [`AHEAD_ROOM`]. Unknown figures: it has not.
fn room_ahead(figures: Option<crate::cardmem::Figures>) -> bool {
    figures.is_some_and(|f| f.budget != 0 && f.budget.saturating_sub(f.used) >= AHEAD_ROOM)
}

/// What the context's dispatches ask for while the title renders at the
/// largest size it made the context for, and gives an exposure texture or
/// leaves the exposure to DLSS by the context's flag.
fn request_ahead(
    console: Console,
    native_output: Option<(u32, u32)>,
    flags: u32,
    max_render: [u32; 2],
    max_upscale: [u32; 2],
) -> FeatureRequest {
    feature_request(console, native_output, max_render, max_render, max_upscale, flags & FFX_AUTO_EXPOSURE != 0)
}

/// Makes what the context's first dispatch would stop for, on a thread of
/// its own: Ray Reconstruction's feature with Super Resolution's as its
/// standby, or the latter alone, and the pipelines of the passes around them.
/// The title makes its context as it begins to load, 14 to 39 s before the
/// first frame of the world, and some 3 s before the next one after a change
/// of its render size; that frame's list stood 205 ms at the dispatch while
/// all this was made. The features are the ones the dispatch would make. One
/// that asks for another (a smaller render size) makes it as before, as does
/// one that finds none. `LARP_UPSCALER_AHEAD=0` leaves all of it to the
/// dispatch.
fn make_ahead(ctx: &Arc<Context>) {
    let ctx = Arc::clone(ctx);
    let begun = crate::pipeline::worker_builder().name("larp-dlss-ahead".into()).spawn(move || {
        let (Some(ngx), Some(host)) = (NGX.get(), crate::host::host()) else { return };
        let started = Instant::now();
        let native_output = BUDGETED_OUTPUT.get().copied().filter(|_| f32::from_bits(selection() as u32) == 1.0);
        let sr = request_ahead(crate::console::current(), native_output, ctx.flags, ctx.max_render, ctx.max_upscale);
        let rr = crate::rr::ready().then(crate::rr::packed).flatten().map(|packed| FeatureRequest { packed: Some(packed), ..sr });
        let first = room_ahead(crate::cardmem::fresh_figures()) && feature_ahead(host, ngx, &ctx, rr.unwrap_or(sr));
        // The standby under the first dispatch's own conditions.
        let keep = keep_sr_with_rr();
        let standby = first
            && rr.is_some()
            && keep != Some(false)
            && (keep == Some(true) || sr_room_now(ctx.max_render, ctx.max_upscale) == SrRoom::Resident)
            && crate::enabled_by_default("LARP_RR_PREWARM_SR")
            && crate::cardmem::fresh_figures()
                .is_some_and(|m| should_prewarm_sr(m.budget, m.used, true, Instant::now(), &SR_BACKOFF))
            && feature_ahead(host, ngx, &ctx, sr);
        let features_ms = started.elapsed().as_secs_f64() * 1e3;
        sanitize::make_ahead(&host.device);
        crate::sharpen::make_ahead(&host.device, ctx.flags & FFX_HDR != 0);
        tracing::info!(
            ray_reconstruction = first && rr.is_some(),
            super_resolution = standby || first && rr.is_none(),
            features_ms,
            ms = started.elapsed().as_secs_f64() * 1e3,
            "DLSS: made ahead of the context's first frame (LARP_UPSCALER_AHEAD)"
        );
    });
    if let Err(error) = begun {
        tracing::warn!(%error, "DLSS: no thread to make the features ahead on; the first dispatch makes them");
    }
}

/// Makes the feature `request` asks for into its empty slot, on a list of
/// ours, and returns once the card has run that. A dispatch that needs the
/// feature meanwhile waits at the slot, for less than it would take to make
/// it; its list goes to the card behind ours. False where none was made: the
/// slot is then as it was, for the dispatch.
fn feature_ahead(host: &crate::host::Host, ngx: &Ngx, ctx: &Arc<Context>, request: FeatureRequest) -> bool {
    use windows::Win32::Graphics::Direct3D12::*;
    let rr = request.packed.is_some();
    let slot = if rr { &ctx.rr_feature } else { &ctx.feature };
    let mut slot = slot.lock().unwrap_or_else(|e| e.into_inner());
    // A dispatch was here first, or the title has let the context go.
    if slot.feature.is_some() || slot.refused.is_some() || Arc::strong_count(ctx) == 1 {
        return false;
    }
    let kind = D3D12_COMMAND_LIST_TYPE_DIRECT;
    // SAFETY: plain creation of objects of our own.
    let ours = unsafe {
        (|| -> windows::core::Result<_> {
            let allocator: ID3D12CommandAllocator = host.device.CreateCommandAllocator(kind)?;
            let list: ID3D12GraphicsCommandList = host.device.CreateCommandList(0, kind, &allocator, None)?;
            let fence: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
            Ok((allocator, list, fence))
        })()
    };
    let (allocator, list, fence) = match ours {
        Ok(ours) => ours,
        Err(error) => {
            tracing::warn!(%error, "DLSS: no list to make a feature ahead on");
            return false;
        }
    };
    let made = {
        let _held = lock();
        make_feature(ngx, ctx, list.as_raw(), request).map(Arc::new)
    };
    let Some(feature) = made else { return false };
    // SAFETY: an open list of ours.
    if let Err(error) = unsafe { list.Close() } {
        tracing::warn!(%error, "DLSS: a feature made ahead did not record");
        return false;
    }
    if let Err(error) = host.run_own_over_picture(&list, &fence, 1) {
        tracing::warn!(%error, "DLSS: a feature made ahead could not be followed");
        // The card may still run the list: nothing it names goes.
        std::mem::forget((allocator, list, feature));
        return false;
    }
    slot.feature = Some(Arc::clone(&feature));
    if rr {
        ctx.rr_ahead.store(true, Relaxed);
    }
    drop(slot);
    // SAFETY: our fence.
    while unsafe { fence.GetCompletedValue() } < 1 {
        std::thread::sleep(Duration::from_millis(1));
    }
    // What the list named is let go of only now.
    drop((allocator, list, feature));
    true
}

/// FSR's Halton number (`ffx_fsr3upscaler.cpp` `halton`).
fn halton(index: i32, base: i32) -> f32 {
    let (mut f, mut result) = (1.0f32, 0.0f32);
    let mut current = index;
    while current > 0 {
        f /= base as f32;
        result += f * (current % base) as f32;
        current = (current as f32 / base as f32).floor() as i32;
    }
    result
}

/// `ffxQuery(context, description)`: on an FSR context the runtime's
/// answer ([`crate::fsr::query`]), else answered here.
pub extern "system" fn query(context: *mut *mut c_void, desc: *mut u8) -> u32 {
    if desc.is_null() {
        return FFX_PARAMETER;
    }
    // SAFETY: the title's slot, holding what `create_context` wrote.
    let ctx = if context.is_null() { std::ptr::null_mut() } else { unsafe { context.read() } };
    if !ctx.is_null() {
        // SAFETY: made by `create_context`, alive until the title destroys
        // it.
        let ctx = unsafe { &*ctx.cast::<Context>() };
        if let Some(fsr) = &ctx.fsr
            && let Some(code) = crate::fsr::query(fsr, desc)
        {
            let kind = header_type(desc);
            if kind == QUERY_JITTER_OFFSET && code == FFX_OK {
                let (x, y): (*const f32, *const f32) = (read(desc.cast_const(), 0x18), read(desc.cast_const(), 0x20));
                if !x.is_null() && !y.is_null() {
                    // SAFETY: `fsr::query` returned `FFX_OK` and populated both non-null out pointers.
                    crate::rayregen::note_jitter(unsafe { [x.read_unaligned(), y.read_unaligned()] });
                }
            }
            let i = match kind {
                QUERY_PHASE_COUNT => 0,
                QUERY_JITTER_OFFSET => 1,
                _ => 2,
            };
            QUERIES[i].fetch_add(1, Relaxed);
            return code;
        }
    }
    let desc = desc.cast_const();
    match header_type(desc) {
        QUERY_PHASE_COUNT => {
            QUERIES[0].fetch_add(1, Relaxed);
            let render: u32 = read(desc, 0x10);
            let display: u32 = read(desc, 0x14);
            let out: *mut i32 = read(desc, 0x18);
            if render == 0 || out.is_null() {
                return FFX_PARAMETER;
            }
            // (A DLSS context's: FSR's answered above, XeSS has no Ray
            // Reconstruction.)
            // SAFETY: made by `create_context`, alive until the title
            // destroys it.
            let other = !ctx.is_null() && unsafe { (*ctx.cast::<Context>()).xess.is_some() };
            let rr = !other && upscaler() == DLSS && crate::rr::ready();
            let count = jitter_phases(render, display, rr);
            // SAFETY: the title's out pointer.
            unsafe { out.write(count) };
            FFX_OK
        }
        QUERY_JITTER_OFFSET => {
            QUERIES[1].fetch_add(1, Relaxed);
            let index: i32 = read(desc, 0x10);
            let count: i32 = read(desc, 0x14);
            let (x, y): (*mut f32, *mut f32) = (read(desc, 0x18), read(desc, 0x20));
            if count <= 0 || x.is_null() || y.is_null() {
                return FFX_PARAMETER;
            }
            let i = index.rem_euclid(count) + 1;
            let (jx, jy) = (halton(i, 2) - 0.5, halton(i, 3) - 0.5);
            // SAFETY: the title's out pointers.
            unsafe {
                x.write(jx);
                y.write(jy);
            }
            crate::rayregen::note_jitter([jx, jy]);
            FFX_OK
        }
        QUERY_GPU_MEMORY => {
            QUERIES[2].fetch_add(1, Relaxed);
            let out: *mut u64 = read(desc, 0x10);
            if out.is_null() {
                return FFX_PARAMETER;
            }
            // SAFETY: `FfxApiEffectMemoryUsage`: total, aliasable.
            unsafe {
                out.write_unaligned(0);
                out.add(1).write_unaligned(0);
            }
            FFX_OK
        }
        other => {
            QUERIES[3].fetch_add(1, Relaxed);
            once_unknown("query", other);
            FFX_UNKNOWN_DESCTYPE
        }
    }
}

fn once_unknown(call: &str, kind: u64) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::warn!(call, kind = format_args!("{kind:#x}"), "DLSS: a FidelityFX description of a kind not answered (said once)");
    }
}

fn once_failed(what: &str, result: u32) {
    FAILED.fetch_add(1, Relaxed);
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::error!(
            what,
            result = format_args!("{result:#x}"),
            "DLSS: a call failed; the title's upscaled picture is not written (said once; counted)"
        );
    }
}

/// Ray Reconstruction gathers its picture over at least so many jitter
/// positions, also where few pixels or none are left out (Darner #1229).
const RR_PHASES: i32 = 32;

/// The jitter positions for a render width and a display width. As FSR: 8
/// times the ratio of pixel areas.
fn jitter_phases(render: u32, display: u32, rr: bool) -> i32 {
    let count = (8.0f32 * (display as f32 / render as f32).powf(2.0)) as i32;
    if rr { count.max(RR_PHASES) } else { count }
}

/// What a feature is made with, of the context's flags. Ray Reconstruction
/// never has auto exposure (Darner #1229).
fn creation_flags(ctx_flags: u32, auto_exposure: bool, rr: bool) -> i32 {
    let mut flags = 0;
    if ctx_flags & FFX_HDR != 0 {
        flags |= DLSS_IS_HDR;
    }
    if ctx_flags & FFX_DISPLAY_RESOLUTION_MV == 0 {
        flags |= DLSS_MV_LOW_RES;
    }
    if ctx_flags & FFX_MV_JITTERED != 0 {
        flags |= DLSS_MV_JITTERED;
    }
    if ctx_flags & FFX_DEPTH_INVERTED != 0 {
        flags |= DLSS_DEPTH_INVERTED;
    }
    if auto_exposure && !rr {
        flags |= DLSS_AUTO_EXPOSURE;
    }
    flags
}

/// The perf-quality value for a render-to-output ratio. Ultra Quality (0.77) is told as MaxQuality: NGX has a value for
/// UltraQuality (4) but refuses to make a feature with it (0xBAD00010,
/// for DLSS and Ray Reconstruction alike), and takes any render size up to
/// the output's under MaxQuality.
fn perf_quality(ratio: f32) -> i32 {
    match ratio {
        r if r >= NATIVE => 5, // DLAA
        r if r >= 0.65 => 2,   // MaxQuality (0.667; Ultra Quality's 0.77 too)
        r if r >= 0.57 => 1,   // Balanced (0.58)
        r if r >= 0.49 => 0,   // MaxPerf (0.5)
        _ => 3,                // UltraPerformance (0.333)
    }
}

/// Makes a feature on `list` for a render size up to `render` and an output
/// of `output`.
fn make_feature(
    ngx: &Ngx,
    ctx: &Context,
    list: *mut c_void,
    request: FeatureRequest,
) -> Option<Feature> {
    let FeatureRequest { render, output, quality, auto_exposure, packed } = request;
    let auto_exposure = auto_exposure && packed.is_none();
    let _zone = larp_tracy::zone!("upscaler: make the feature");
    let mut params = std::ptr::null_mut();
    // SAFETY: the export; it writes the map's pointer.
    let result = unsafe { (ngx.allocate)(&mut params) };
    if !succeeded(result) || params.is_null() {
        once_failed("allocating a parameter map", result);
        return None;
    }
    let map = Map { params, layout: ngx.layout };
    let flags = creation_flags(ctx.flags, auto_exposure, packed.is_some());
    map.set_u32(c"CreationNodeMask", 1);
    map.set_u32(c"VisibilityNodeMask", 1);
    map.set_u32(c"Width", render[0]);
    map.set_u32(c"Height", render[1]);
    map.set_u32(c"OutWidth", output[0]);
    map.set_u32(c"OutHeight", output[1]);
    map.set_i32(c"PerfQualityValue", quality);
    map.set_i32(c"DLSS.Feature.Create.Flags", flags);
    map.set_i32(c"DLSS.Enable.Output.Subrects", 0);
    map.set_i32(c"FreeMemOnReleaseFeature", 1);
    // Each preset to try, in turn, with its six hints: RR's one, or SR's
    // asked preset then K for a runtime without M.
    let tries: Vec<(u32, [(&'static std::ffi::CStr, u32); 6])> = if let Some(is_packed) = packed {
        map.set_i32(c"DLSS.Denoise.Mode", 1);
        map.set_i32(c"DLSS.Roughness.Mode", i32::from(is_packed));
        map.set_i32(c"DLSS.Use.HW.Depth", 1);
        let (asked, performance) = (crate::rr::preset(), performance_mode(quality));
        let f_missing = rr_render_preset(asked, performance, false) == RR_PRESET_F && rr_f_missing();
        vec![(rr_render_preset(asked, performance, f_missing), rr_preset_hints(asked, f_missing))]
    } else {
        sr_presets(ngx.preset, preset_explicit())
            .into_iter()
            .map(|p| {
                (
                    p,
                    [
                        (c"DLSS.Hint.Render.Preset.DLAA", p),
                        (c"DLSS.Hint.Render.Preset.Quality", p),
                        (c"DLSS.Hint.Render.Preset.Balanced", p),
                        (c"DLSS.Hint.Render.Preset.Performance", p),
                        (c"DLSS.Hint.Render.Preset.UltraPerformance", p),
                        (c"DLSS.Hint.Render.Preset.UltraQuality", p),
                    ],
                )
            })
            .collect()
    };
    let feature_id = if packed.is_some() { NGX_FEATURE_SUPER_SAMPLING_DENOISING } else { NGX_FEATURE_SUPER_SAMPLING };
    let mut handle = std::ptr::null_mut();
    // (What the feature takes of the card is in no pool of the account:
    // the system's figures around its making say it.)
    let memory = |when| {
        if let Some(host) = crate::host::host() {
            host.log_video_memory(when);
        }
    };
    memory(if packed.is_some() {
        "right before the DLSS Ray Reconstruction feature is made"
    } else {
        "right before the DLSS feature is made"
    });
    let mut result = 0xBAD0_0000;
    let mut preset_val = tries.first().map_or(0, |t| t.0);
    for (i, (preset, hints)) in tries.iter().enumerate() {
        for (hint, value) in hints {
            map.set_u32(hint, *value);
        }
        handle = std::ptr::null_mut();
        preset_val = *preset;
        // SAFETY: an open host list, a map of the core's and its out pointer.
        result = unsafe { (ngx.create)(list, feature_id, params, &mut handle) };
        if succeeded(result) && !handle.is_null() {
            break;
        }
        if let Some((next, _)) = tries.get(i + 1) {
            tracing::warn!(
                result = format_args!("{result:#x}"),
                preset = preset_name(*preset),
                next = preset_name(*next),
                "DLSS: the runtime refused this preset (a DLSS runtime older than 310.4 has no preset M); trying the next"
            );
        }
    }
    memory(if packed.is_some() {
        "right after the DLSS Ray Reconstruction feature is made"
    } else {
        "right after the DLSS feature is made"
    });
    if !succeeded(result) || handle.is_null() {
        // SAFETY: a map from `allocate`.
        unsafe { (ngx.destroy)(params) };
        once_failed(if packed.is_some() { "creating Ray Reconstruction feature" } else { "creating the feature" }, result);
        return None;
    }
    CREATED.fetch_add(1, Relaxed);
    if packed.is_none() {
        SR_PRESET.store(preset_val, Relaxed);
    }
    tracing::info!(
        render = format_args!("{}x{}", render[0], render[1]),
        output = format_args!("{}x{}", output[0], output[1]),
        perf_quality = quality,
        preset = preset_name(preset_val),
        flags = format_args!("{flags:#x}"),
        ray_reconstruction = packed.is_some(),
        packed_roughness = packed,
        "DLSS: feature made"
    );
    Some(Feature {
        handle: handle as usize,
        params: params as usize,
        render,
        output,
        quality,
        auto_exposure,
        packed,
        preset: preset_val,
        last_evaluated: AtomicU64::new(0),
        idle_release: AtomicBool::new(false),
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FeatureRequest {
    render: [u32; 2],
    output: [u32; 2],
    quality: i32,
    auto_exposure: bool,
    packed: Option<bool>,
}

/// Choose the NGX mode from the active rectangle, never the allocation ceiling.
/// A near-native or one-axis match is still super resolution.
fn feature_request(
    console: Console,
    native_output: Option<(u32, u32)>,
    maximum: [u32; 2],
    render: [u32; 2],
    output: [u32; 2],
    auto_exposure: bool,
) -> FeatureRequest {
    let native = render == output
        && !output.contains(&0)
        && native_allowed(console, DLSS, native_output)
        && (console == Console::SeriesX || native_output == Some((output[0], output[1])));
    let quality = match perf_quality(render[0] as f32 / output[0].max(1) as f32) {
        5 if !native => 2,
        mode => mode,
    };
    FeatureRequest {
        render: if native { render } else { std::array::from_fn(|i| maximum[i].min(output[i]).max(render[i])) },
        output,
        quality,
        auto_exposure,
        packed: None,
    }
}

struct FeatureSlot<T = Feature> {
    feature: Option<Arc<T>>,
    /// A refused creation is only retried with a different request.
    refused: Option<FeatureRequest>,
    idle: SrIdle<T>,
}

impl<T> Default for FeatureSlot<T> {
    fn default() -> Self {
        Self { feature: None, refused: None, idle: SrIdle::default() }
    }
}

struct SrIdle<T = Feature> {
    frames: u32,
    released: bool,
    sr_dispatch: u64,
    draining: Option<(Weak<T>, u64)>,
}

impl<T> Default for SrIdle<T> {
    fn default() -> Self {
        Self { frames: 0, released: false, sr_dispatch: 0, draining: None }
    }
}

const SR_DRAIN_MOST_DISPATCHES: u64 = 8;

enum SrHandoff<T> {
    Clear(Option<Arc<T>>),
    Draining(Option<Arc<T>>),
}

fn sr_still_draining<T>(draining: &Option<(Weak<T>, u64)>, dispatch: u64) -> bool {
    draining
        .as_ref()
        .is_some_and(|(sr, since)| sr.strong_count() > 0 && dispatch.saturating_sub(*since) < SR_DRAIN_MOST_DISPATCHES)
}

fn hand_off_sr<T>(
    feature: &mut Option<Arc<T>>,
    draining: &mut Option<(Weak<T>, u64)>,
    dispatch: u64,
) -> SrHandoff<T> {
    if sr_still_draining(draining, dispatch) {
        return SrHandoff::Draining(None);
    }
    *draining = None;
    let Some(sr) = feature.take() else { return SrHandoff::Clear(None) };
    if Arc::strong_count(&sr) == 1 {
        return SrHandoff::Clear(Some(sr));
    }
    *draining = Some((Arc::downgrade(&sr), dispatch));
    SrHandoff::Draining(Some(sr))
}

fn sr_drain_notice() {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::info!(
            "DLSS: Ray Reconstruction is made once the submissions using Super Resolution have finished, so the two \
             never hold scratch memory together; the upscale waits a few frames (said once)"
        );
    }
}

const SR_IDLE_GRACE_FRAMES: [u32; 3] = [180, 600, 1800];
const SR_FLIP_WINDOW: Duration = Duration::from_secs(60);
const SR_FLIPS_TO_PIN: usize = 3;

static SR_BACKOFF: Mutex<SrBackoff> = Mutex::new(SrBackoff::new());

struct SrBackoff {
    step: usize,
    recreated: VecDeque<Instant>,
    pinned: bool,
    released_at: Option<Instant>,
}

#[derive(Debug, PartialEq, Eq)]
enum SrRecreate {
    Stepped { grace: u32 },
    Pinned,
}

impl SrBackoff {
    const fn new() -> Self {
        Self { step: 0, recreated: VecDeque::new(), pinned: false, released_at: None }
    }

    fn grace(&self) -> u32 {
        SR_IDLE_GRACE_FRAMES[self.step.min(SR_IDLE_GRACE_FRAMES.len() - 1)]
    }

    fn note_released(&mut self, now: Instant) {
        self.released_at = Some(now);
    }

    fn recreated(&mut self, now: Instant) -> Option<SrRecreate> {
        if self.pinned {
            return None;
        }
        self.step = (self.step + 1).min(SR_IDLE_GRACE_FRAMES.len() - 1);
        self.recreated.retain(|&at| now.saturating_duration_since(at) <= SR_FLIP_WINDOW);
        self.recreated.push_back(now);
        if self.recreated.len() >= SR_FLIPS_TO_PIN {
            self.pinned = true;
            return Some(SrRecreate::Pinned);
        }
        Some(SrRecreate::Stepped { grace: self.grace() })
    }
}

fn sr_idle_release_flag(value: Option<&std::ffi::OsStr>) -> bool {
    value
        .and_then(|raw| sr_override(&raw.to_string_lossy()))
        .unwrap_or(true)
}

fn sr_idle_release_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = sr_idle_release_flag(std::env::var_os("LARP_DLSS_SR_IDLE_RELEASE").as_deref());
        tracing::info!(on, "DLSS: idle Super Resolution release under Ray Reconstruction (LARP_DLSS_SR_IDLE_RELEASE)");
        on
    })
}

const SR_RESIDENT_LEAST_MIB: u64 = 14 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Headroom {
    Unreported,
    NearTarget,
    Clear,
    PastTarget,
}

impl Headroom {
    fn of(figures: Option<crate::cardmem::Figures>) -> Self {
        match figures {
            Some(f) if f.budget == 0 || f.used == 0 => Self::Unreported,
            Some(f) if f.used > f.target() => Self::PastTarget,
            Some(f) if f.used.saturating_add(f.reserve()) >= f.target() => Self::NearTarget,
            Some(_) => Self::Clear,
            None => Self::Unreported,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SrRoom {
    Resident,
    Release,
    Pressed,
}

fn sr_room(low_memory: bool, dedicated_mib: u64, headroom: Headroom, vram_tight: bool) -> SrRoom {
    match headroom {
        Headroom::PastTarget => SrRoom::Pressed,
        Headroom::Clear if !low_memory && !vram_tight && dedicated_mib > SR_RESIDENT_LEAST_MIB => SrRoom::Resident,
        _ => SrRoom::Release,
    }
}

fn low_memory_flag(value: Option<&std::ffi::OsStr>) -> bool {
    value
        .and_then(|raw| sr_override(&raw.to_string_lossy()))
        .unwrap_or(false)
}

fn low_memory_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let low_memory = low_memory_flag(std::env::var_os("LARP_LOW_MEMORY").as_deref());
        let dedicated_mib = dedicated_mib();
        tracing::info!(
            low_memory,
            dedicated_mib,
            resident_above_mib = SR_RESIDENT_LEAST_MIB,
            resident = sr_room(low_memory, dedicated_mib, Headroom::Clear, false) == SrRoom::Resident,
            "DLSS: an idle Super Resolution feature under Ray Reconstruction stays resident only while the card's \
             headroom is verified (more than the resident floor, no LARP_LOW_MEMORY, budget and use reported and clear \
             of the VRAM target, not Native/DLAA on a tight card); past the target it is freed at once"
        );
        low_memory
    })
}

fn dedicated_mib() -> u64 {
    crate::cardmem::dedicated_bytes() >> 20
}

fn sr_room_now(render: [u32; 2], upscale: [u32; 2]) -> SrRoom {
    let dedicated_mib = dedicated_mib();
    sr_room(
        low_memory_on(),
        dedicated_mib,
        Headroom::of(crate::cardmem::figures()),
        vram_tight_for(render, upscale, dedicated_mib),
    )
}

const RR_IDLE_GRACE_FRAMES: u32 = 300;
const RR_IDLE_GRACE_FRAMES_TIGHT_VRAM: u32 = 8;
const TIGHT_VRAM_MIB: u64 = 17_408;

fn near_native(render: [u32; 2], upscale: [u32; 2]) -> bool {
    u64::from(render[0]) * 10 >= u64::from(upscale[0].max(1)) * 9
}

fn vram_tight_for(render: [u32; 2], upscale: [u32; 2], dedicated_mib: u64) -> bool {
    near_native(render, upscale) && dedicated_mib > 0 && dedicated_mib <= TIGHT_VRAM_MIB
}

fn rr_idle_grace(vram_tight: bool) -> u32 {
    if vram_tight { RR_IDLE_GRACE_FRAMES_TIGHT_VRAM } else { RR_IDLE_GRACE_FRAMES }
}

fn sr_hand_off_on_rr_create(backoff: &Mutex<SrBackoff>, vram_tight: bool, room: SrRoom) -> bool {
    match room {
        SrRoom::Pressed => true,
        SrRoom::Resident => vram_tight,
        SrRoom::Release => vram_tight || !backoff.lock().unwrap_or_else(|e| e.into_inner()).pinned,
    }
}

fn sr_dispatched<T>(slot: &mut FeatureSlot<T>, dispatch: u64) {
    slot.idle.frames = 0;
    slot.idle.sr_dispatch = slot.idle.sr_dispatch.max(dispatch);
}

fn sr_made<T>(slot: &mut FeatureSlot<T>, backoff: &Mutex<SrBackoff>, now: impl FnOnce() -> Instant) -> Option<SrRecreate> {
    if !std::mem::take(&mut slot.idle.released) {
        return None;
    }
    backoff.lock().unwrap_or_else(|e| e.into_inner()).recreated(now())
}

fn install<T>(
    slot: &mut FeatureSlot<T>,
    rr: bool,
    asked: FeatureRequest,
    made: Option<Arc<T>>,
    backoff: &Mutex<SrBackoff>,
    now: impl FnOnce() -> Instant,
) -> (Option<Arc<T>>, Option<SrRecreate>) {
    slot.refused = made.is_none().then_some(asked);
    let recreate = if rr || made.is_none() { None } else { sr_made(slot, backoff, now) };
    (std::mem::replace(&mut slot.feature, made), recreate)
}

fn detach_idle_sr(
    slot: &Mutex<FeatureSlot>,
    backoff: &Mutex<SrBackoff>,
    enabled: bool,
    room: SrRoom,
    dispatch: u64,
) -> Option<(Arc<Feature>, u32)> {
    if !enabled {
        return None;
    }
    let mut slot = slot.lock().unwrap_or_else(|e| e.into_inner());
    if slot.feature.is_none() || dispatch <= slot.idle.sr_dispatch {
        return None;
    }
    if room == SrRoom::Resident {
        slot.idle.frames = 0;
        return None;
    }
    slot.idle.frames = slot.idle.frames.saturating_add(1);
    if room == SrRoom::Release {
        let backoff = backoff.lock().unwrap_or_else(|e| e.into_inner());
        if backoff.pinned || slot.idle.frames < backoff.grace() {
            return None;
        }
    }
    let feature = slot.feature.take()?;
    let idle_frames = std::mem::take(&mut slot.idle.frames);
    slot.idle.released = true;
    feature.idle_release.store(true, Relaxed);
    backoff.lock().unwrap_or_else(|e| e.into_inner()).note_released(Instant::now());
    Some((feature, idle_frames))
}

fn retire_idle_sr(feature: Arc<Feature>, idle_frames: u32, card_past_target: bool) {
    tracing::info!(
        idle_frames,
        card_past_target,
        render = format_args!("{}x{}", feature.render[0], feature.render[1]),
        output = format_args!("{}x{}", feature.output[0], feature.output[1]),
        "DLSS: Super Resolution feature idle under Ray Reconstruction; released after the submissions using it finish"
    );
    retire_feature(feature);
}

fn detach_idle_rr(slot: &Mutex<FeatureSlot>, enabled: bool, immediate: bool, grace: u32) -> Option<Arc<Feature>> {
    if !enabled && !immediate {
        return None;
    }
    let mut slot = slot.lock().unwrap_or_else(|e| e.into_inner());
    slot.feature.as_ref()?;
    if !immediate {
        slot.idle.frames = slot.idle.frames.saturating_add(1);
        if slot.idle.frames < grace {
            return None;
        }
    }
    slot.idle.frames = 0;
    slot.refused = None;
    let feature = slot.feature.take()?;
    feature.idle_release.store(true, Relaxed);
    Some(feature)
}

struct FeatureLeaseEntry<T = Feature> {
    frame: u64,
    started_after: u64,
    lease: Arc<Mutex<Option<Arc<T>>>>,
}

static ACTIVE_LEASES: Mutex<Vec<FeatureLeaseEntry>> = Mutex::new(Vec::new());

fn reap_completed_leases_in<T>(
    leases: &mut Vec<FeatureLeaseEntry<T>>,
    current_frame: u64,
    (now_started, now_finished): (u64, u64),
) -> Vec<Arc<T>> {
    let mut released = Vec::new();
    leases.retain_mut(|entry| {
        if entry.started_after == u64::MAX && current_frame >= entry.frame.saturating_add(2) {
            entry.started_after = now_started;
        }
        if now_finished >= entry.started_after {
            if let Some(f) = entry.lease.lock().unwrap_or_else(|e| e.into_inner()).take() {
                released.push(f);
            }
            false
        } else {
            Arc::strong_count(&entry.lease) > 1
        }
    });
    released
}

fn reap_completed_leases(current_frame: u64, submissions: (u64, u64)) {
    let released = {
        let mut guard = ACTIVE_LEASES.lock().unwrap_or_else(|e| e.into_inner());
        reap_completed_leases_in(&mut guard, current_frame, submissions)
    };
    for feature in released {
        retire_feature(feature);
    }
}

fn hold_feature_on_list(list: &crate::host::HostList, feature: Arc<Feature>) {
    let frame = crate::frame::current();
    reap_completed_leases(frame, crate::host::submissions());
    let lease = Arc::new(Mutex::new(Some(feature)));
    ACTIVE_LEASES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(FeatureLeaseEntry {
            frame,
            started_after: u64::MAX,
            lease: Arc::clone(&lease),
        });
    list.hold(Box::new(lease));
}

fn sr_recreate_notice(recreate: SrRecreate) {
    match recreate {
        SrRecreate::Stepped { grace } => tracing::info!(
            next_grace_frames = grace,
            "DLSS: Super Resolution needed again after an idle release; feature made again"
        ),
        SrRecreate::Pinned => tracing::info!(
            "DLSS: Super Resolution made again {SR_FLIPS_TO_PIN} times within {} s; kept resident for the rest of the session",
            SR_FLIP_WINDOW.as_secs()
        ),
    }
}

fn feature_matches(f: &Feature, render: [u32; 2], request: FeatureRequest) -> bool {
    f.output == request.output
        && f.quality == request.quality
        && render[0] <= f.render[0]
        && render[1] <= f.render[1]
        // (RR is made without it whatever is asked.)
        && (f.auto_exposure || !request.auto_exposure || request.packed.is_some())
        && f.packed == request.packed
}

enum RrEnsure {
    Ready { feature: Arc<Feature>, made: bool, handed_off_sr: bool },
    Draining,
    Failed { made: bool },
}

fn ensure_rr_feature(
    ngx: &Ngx,
    ctx: &Context,
    raw: *mut c_void,
    render: [u32; 2],
    request: FeatureRequest,
    dispatch: u64,
    handoff_sr: bool,
) -> RrEnsure {
    let mut slot = ctx.rr_feature.lock().unwrap_or_else(|e| e.into_inner());
    slot.idle.frames = 0;
    if slot.feature.as_ref().is_some_and(|f| feature_matches(f, render, request)) {
        // One made ahead counts as made here at its first frame: the standby
        // is made then if it was not made ahead too.
        let made = ctx.rr_ahead.swap(false, Relaxed);
        return RrEnsure::Ready { feature: slot.feature.clone().unwrap(), made, handed_off_sr: false };
    }
    if slot.refused == Some(request) {
        return RrEnsure::Failed { made: false };
    }
    let mut handed_off_sr = false;
    if handoff_sr {
        let mut sr_slot = ctx.feature.lock().unwrap_or_else(|e| e.into_inner());
        let sr = &mut *sr_slot;
        let (taken, waiting) = match hand_off_sr(&mut sr.feature, &mut sr.idle.draining, dispatch) {
            SrHandoff::Clear(taken) => (taken, false),
            SrHandoff::Draining(taken) => (taken, true),
        };
        if let Some(old_sr) = &taken {
            sr.idle.frames = 0;
            sr.idle.released = true;
            old_sr.idle_release.store(true, Relaxed);
            SR_BACKOFF.lock().unwrap_or_else(|e| e.into_inner()).note_released(Instant::now());
            handed_off_sr = true;
        }
        drop(sr_slot);
        if let Some(old_sr) = taken {
            retire_feature(old_sr);
        }
        if waiting {
            drop(slot);
            sr_drain_notice();
            return RrEnsure::Draining;
        }
    }
    let feature = {
        let _held = lock();
        make_feature(ngx, ctx, raw, request).map(Arc::new)
    };
    let (old, _) = install(&mut slot, true, request, feature.clone(), &SR_BACKOFF, Instant::now);
    drop(slot);
    if let Some(old) = old {
        retire_feature(old);
    }
    match feature {
        Some(feature) => RrEnsure::Ready { feature, made: true, handed_off_sr },
        None => RrEnsure::Failed { made: true },
    }
}

fn ensure_sr_feature(
    ngx: &Ngx,
    ctx: &Context,
    raw: *mut c_void,
    render: [u32; 2],
    request: FeatureRequest,
    dispatch: u64,
    sr_release_enabled: bool,
) -> (Option<Arc<Feature>>, bool) {
    let mut slot = ctx.feature.lock().unwrap_or_else(|e| e.into_inner());
    sr_dispatched(&mut slot, dispatch);
    if slot.feature.as_ref().is_some_and(|f| feature_matches(f, render, request)) {
        return (slot.feature.clone(), false);
    }
    // A refused request can coexist with a different, prewarmed SR
    // feature. A cache hit on the refusal must leave that fallback intact.
    if slot.refused == Some(request) {
        return (None, false);
    }
    if sr_release_enabled && sr_still_draining(&slot.idle.draining, dispatch) {
        let draining_sr = slot
            .idle
            .draining
            .as_ref()
            .and_then(|(weak, _)| weak.upgrade())
            .filter(|f| feature_matches(f, render, request));
        return (draining_sr, false);
    }
    let feature = {
        let _held = lock();
        make_feature(ngx, ctx, raw, request).map(Arc::new)
    };
    let (old, recreate) = install(&mut slot, false, request, feature.clone(), &SR_BACKOFF, Instant::now);
    // Dropping the last share calls NGX and takes its lock: deferred until
    // the submissions running now have finished, so `ReleaseFeature` never
    // frees scratch memory a list on the card still reads.
    drop(slot);
    if let Some(old) = old {
        retire_feature(old);
    }
    if let Some(recreate) = recreate {
        sr_recreate_notice(recreate);
    }
    (feature, true)
}

/// Lets an NGX feature's share go only once the submissions running now
/// have finished ([`crate::host::retire`]): the last share's drop calls
/// `ReleaseFeature`, which frees the feature's scratch memory at once.
/// Lists still being recorded hold their own share. Ported from
/// larp-more-better v0.6.3 (GPL-3.0-or-later).
fn retire_feature<T: 'static>(feature: Arc<T>) {
    crate::host::retire(feature);
}

fn sr_override(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => Some(true),
        "0" | "false" | "off" | "no" => Some(false),
        _ => None,
    }
}

/// LARP_DLSS_KEEP_SR: 1/true/on/yes keeps SR resident, 0/false/off/no
/// releases it on the first RR success. Unset or unrecognized selects auto.
fn keep_sr_with_rr() -> Option<bool> {
    static KEEP: OnceLock<Option<bool>> = OnceLock::new();
    *KEEP.get_or_init(|| std::env::var("LARP_DLSS_KEEP_SR").ok().and_then(|s| sr_override(&s)))
}

// Tequila 94e3ef8: RR can first succeed well after dispatch one. Prepare
// SR on that creation if there's room and the fallback slot is vacant.
// Check vacancy under the same lock as creation so a concurrent SR
// evaluation can never lose its feature or its refusal history.
fn standby_request(rr: FeatureRequest, resident: bool, refused: Option<FeatureRequest>) -> Option<FeatureRequest> {
    let sr = FeatureRequest { packed: None, ..rr };
    (!resident && refused != Some(sr)).then_some(sr)
}

/// The dispatches after a context's first in which the world's textures are
/// still arriving.
const FILLING: u64 = 600;

/// Room for a Super Resolution feature nothing asks for yet. `filling`: what
/// is free now is about to be taken by the world's textures ([`FILLING`]):
/// the feature (0.8 GB at a 4K output) would stand in their way, and be let
/// go for them seconds later.
fn prewarm_room(budget: u64, used: u64, filling: bool) -> bool {
    budget >= 10 << 30 && budget.saturating_sub(used) >= if filling { 8 << 30 } else { 2 << 30 }
}

// VODKA v0.8.0 #3238: a fresh RR context can briefly have room for a standby
// just after we released SR. Creating it now would waste scratch VRAM and
// cause thrashing without a single SR fallback. Real SR requests bypass this.
fn should_prewarm_sr(budget: u64, used: u64, filling: bool, now: Instant, backoff: &Mutex<SrBackoff>) -> bool {
    if !prewarm_room(budget, used, filling) {
        return false;
    }
    let state = backoff.lock().unwrap_or_else(|e| e.into_inner());
    !matches!(state.released_at, Some(at) if now.saturating_duration_since(at) < SR_FLIP_WINDOW)
}

// Only the feature changes on success. A prior refusal belongs to the
// real SR request and must survive either outcome of this speculative one.
impl<T> FeatureSlot<T> {
    fn install_standby(&mut self, standby: &Option<Arc<T>>) {
        debug_assert!(self.feature.is_none());
        self.feature.clone_from(standby);
    }
}

// Adapted from vaststudios #672 (e52c97c1). Return the reset NGX actually
// used only on success. A failed RR attempt leaves SR's history independent.
fn evaluate_with_history(
    last_evaluated: &AtomicU64,
    dispatch: u64,
    reset: bool,
    evaluate: impl FnOnce(bool) -> u32,
) -> Result<bool, u32> {
    let reset = reset || last_evaluated.load(Relaxed).checked_add(1) != Some(dispatch);
    let result = evaluate(reset);
    if succeeded(result) {
        last_evaluated.store(dispatch, Relaxed);
        Ok(reset)
    } else {
        last_evaluated.store(0, Relaxed);
        Err(result)
    }
}

fn view_to_clip(planes: [f32; 2], fov: f32, aspect: f32, depth_inverted: bool) -> Option<[[f32; 4]; 4]> {
    let near = planes[0].min(planes[1]);
    let far = planes[0].max(planes[1]);
    if !(near > 0.0 && far > near && far.is_finite() && fov > 0.01 && fov < 3.1 && aspect > 0.1 && aspect < 10.0) {
        return None;
    }
    let sx = 1.0 / ((fov / 2.0).tan() * aspect);
    let sy = 1.0 / (fov / 2.0).tan();
    let (a, b) = if depth_inverted {
        (near / (far - near), near * far / (far - near))
    } else {
        (far / (near - far), near * far / (near - far))
    };
    Some([[sx, 0.0, 0.0, 0.0], [0.0, sy, 0.0, 0.0], [0.0, 0.0, a, -1.0], [0.0, 0.0, b, 0.0]])
}

#[allow(clippy::too_many_arguments)]
fn set_eval_common(
    map: &Map,
    color: *mut c_void,
    out: *mut c_void,
    depth: *mut c_void,
    vectors: *mut c_void,
    exposure: Option<*mut c_void>,
    jitter: [f32; 2],
    scale: [f32; 2],
    render: [u32; 2],
    frame_ms: f32,
    pre_exposure: f32,
    reset: bool,
) {
    map.set_resource(c"Color", color);
    map.set_resource(c"Output", out);
    map.set_resource(c"Depth", depth);
    map.set_resource(c"MotionVectors", vectors);
    map.set_resource(c"ExposureTexture", exposure.unwrap_or(std::ptr::null_mut()));
    map.set_f32(c"Jitter.Offset.X", jitter[0]);
    map.set_f32(c"Jitter.Offset.Y", jitter[1]);
    map.set_f32(c"MV.Scale.X", if scale[0] == 0.0 { 1.0 } else { scale[0] });
    map.set_f32(c"MV.Scale.Y", if scale[1] == 0.0 { 1.0 } else { scale[1] });
    map.set_i32(c"Reset", i32::from(reset));
    map.set_f32(c"Sharpness", 0.0);
    map.set_u32(c"DLSS.Render.Subrect.Dimensions.Width", render[0]);
    map.set_u32(c"DLSS.Render.Subrect.Dimensions.Height", render[1]);
    map.set_f32(c"DLSS.Pre.Exposure", sanitize_pre_exposure(pre_exposure));
    map.set_f32(c"DLSS.Exposure.Scale", 1.0);
    map.set_f32(c"FrameTimeDeltaInMsec", frame_ms);
}

/// A dispatch's scalar inputs as the evaluation takes them.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sanitized {
    jitter: [f32; 2],
    scale: [f32; 2],
    frame_ms: f32,
    pre_exposure: f32,
}

/// The title's jitter, motion vector scale, frame time and pre-exposure
/// with every non-finite value replaced (larp-more-better v0.6.3,
/// GPL-3.0-or-later): jitter 0, a scale of 0 or non-finite 1, a frame time
/// below 0 or non-finite 16.667 ms, a pre-exposure not finite and above 0 1.
fn sanitize_inputs(jitter: [f32; 2], scale: [f32; 2], frame_ms: f32, pre_exposure: f32) -> Sanitized {
    Sanitized {
        jitter: jitter.map(|j| if j.is_finite() { j } else { 0.0 }),
        scale: scale.map(|s| if s.is_finite() && s != 0.0 { s } else { 1.0 }),
        frame_ms: if frame_ms.is_finite() && frame_ms >= 0.0 { frame_ms } else { 16.667 },
        pre_exposure: sanitize_pre_exposure(pre_exposure),
    }
}

/// The title's pre-exposure where DLSS can use it (finite and above 0),
/// else 1: a NaN, an infinity, a 0 or a negative one would darken or blank
/// the picture DLSS hands back.
fn sanitize_pre_exposure(pre_exposure: f32) -> f32 {
    if pre_exposure.is_finite() && pre_exposure > 0.0 { pre_exposure } else { 1.0 }
}

/// A title resource's host copy, made readable as a draw's shader view is
/// (`draw.rs` `readable`): the title hands its upscaler inputs in a layout
/// shaders read them in.
fn input(list: &crate::host::HostList, resource: This) -> Option<*mut c_void> {
    input_resource(list, resource).map(ID3D12Resource::as_raw)
}

/// As [`input`], the host copy itself (for [`crate::fsr`]).
pub(crate) fn input_resource<'a>(list: &crate::host::HostList, resource: This) -> Option<&'a ID3D12Resource> {
    resolved_input(list, resource, crate::resource::alias_of(resource))
}

pub(crate) fn resolved_input<'a>(
    list: &crate::host::HostList,
    resource: This,
    source: Option<This>,
) -> Option<&'a ID3D12Resource> {
    const NON_PIXEL_SHADER_RESOURCE: u32 = 0x40;
    if resource.is_null() {
        return None;
    }
    let aliased = source.is_some_and(|source| crate::texture::alias(list, resource, source));
    #[cfg(feature = "diagnostics")]
    if !aliased
        && let Some(t) = crate::resource::host_resource(resource)
        && crate::texture::title_written(t)
    {
        crate::texture::used(resource);
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = aliased;
    crate::list::uses(list, resource, NON_PIXEL_SHADER_RESOURCE);
    crate::resource::host_resource(resource)
}

/// Whether FSR and XeSS read cleaned inputs, as DLSS does (`LARP_UPSCALER_SANITIZE`, default on;
/// `LARP_DLSS_SANITIZE=0` turns the cleaning off for all three).
fn cleans_for_others() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::renderopt::enabled_by_default("LARP_UPSCALER_SANITIZE");
        tracing::info!(on, "upscaler: FSR and XeSS read cleaned colour and motion vectors, as DLSS does (LARP_UPSCALER_SANITIZE)");
        on
    })
}

/// The area of the motion vectors an upscaler reads, by the title's context flags.
fn vector_area(ctx_flags: u32, render: [u32; 2], upscale: [u32; 2]) -> [u32; 2] {
    if ctx_flags & FFX_DISPLAY_RESOLUTION_MV != 0 { upscale } else { render }
}

/// The colour and the motion vectors a dispatch hands FSR or XeSS, without
/// their broken texels ([`sanitize`]): FSR makes a NaN black, and what either
/// keeps in its history stays in the picture. `None` for one that is bound as
/// it is. Both are in a layout compute shaders read, the copies as well.
pub(crate) fn cleaned_inputs(
    list: &crate::host::HostList,
    state: &mut crate::draw::State,
    ctx_flags: u32,
    color: &ID3D12Resource,
    vectors: &ID3D12Resource,
    render: [u32; 2],
    upscale: [u32; 2],
) -> [Option<ID3D12Resource>; 2] {
    if !cleans_for_others() {
        return [None, None];
    }
    let area = vector_area(ctx_flags, render, upscale);
    let (color, vectors) = sanitize::record_pair(list, state, color.as_raw(), render, vectors.as_raw(), area);
    // SAFETY: a pooled copy, alive: the list holds it until it has run.
    [color, vectors].map(|copy| copy.and_then(|raw| unsafe { ID3D12Resource::from_raw_borrowed(&raw) }.cloned()))
}

/// The output's host copy: the title hands its upscaler an output in the
/// unordered access layout.
fn output(list: &crate::host::HostList, resource: This) -> Option<*mut c_void> {
    output_resource(list, resource).map(ID3D12Resource::as_raw)
}

/// As [`output`], the host copy itself (for [`crate::fsr`]).
pub(crate) fn output_resource<'a>(list: &crate::host::HostList, resource: This) -> Option<&'a ID3D12Resource> {
    const UNORDERED_ACCESS: u32 = 0x8;
    if resource.is_null() {
        return None;
    }
    crate::list::uses(list, resource, UNORDERED_ACCESS);
    crate::resource::host_resource(resource)
}

// Adapted from ZerefDragnee1l's LarpCity #1558. The title can leave the
// reactive mask in its producer's UAV layout. input() tracks use, while
// transitions on title textures must be recorded as enhanced barriers.
const MASK_READ: u32 = 0x40; // D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE
const MASK_OFFSET: usize = 0xD8;
const MASK_STATE: usize = MASK_OFFSET + std::mem::offset_of!(crate::ffx::Resource, state);
const _: () = assert!(MASK_STATE == 0x100);
// The title's transparency/composition mask (rain, particles, vehicle glass), as LMB v0.7.0 reads it.
const TRANSPARENCY_OFFSET: usize = 0x108;
const TRANSPARENCY_STATE: usize = TRANSPARENCY_OFFSET + std::mem::offset_of!(crate::ffx::Resource, state);
const _: () = assert!(TRANSPARENCY_STATE == 0x130);

fn rr_mask_format(
    desc: &windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC,
    render: [u32; 2],
) -> Option<DXGI_FORMAT> {
    use windows::Win32::Graphics::{Direct3D12::*, Dxgi::Common::*};
    if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D || desc.DepthOrArraySize != 1
        || desc.SampleDesc.Count != 1 || desc.Flags.contains(D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE)
        || desc.Width < u64::from(render[0]) || desc.Height < render[1]
    {
        return None;
    }
    match desc.Format {
        DXGI_FORMAT_R8_TYPELESS | DXGI_FORMAT_R8_UNORM => Some(DXGI_FORMAT_R8_UNORM),
        DXGI_FORMAT_R16_UNORM | DXGI_FORMAT_R16_FLOAT | DXGI_FORMAT_R32_FLOAT => Some(desc.Format),
        _ => None,
    }
}

/// Only substitute the converted mask when glass adds a readable input
/// and the conversion can preserve any existing title mask. Otherwise
/// NGX receives the original title resource, even for an unsupported SRV.
fn rr_mask_pair<T, U>(reactive: Option<T>, glass: Option<T>, view: impl Fn(T) -> Option<U>) -> Option<[Option<U>; 2]> {
    let glass = view(glass?)?;
    let title = match reactive {
        Some(texture) => Some(view(texture)?),
        None => None,
    };
    Some([title, Some(glass)])
}

pub(crate) type RrMasks = [Option<(ID3D12Resource, DXGI_FORMAT)>; 2];

// The synchronous guide gather can fall back before reaching conversion.
// Limit the two extra inputs to this call on this recording thread. Never
// carry them into another list, including on early return or nested gathers.
thread_local! {
    static RR_MASKS: std::cell::Cell<RrMasks> = const { std::cell::Cell::new([None, None]) };
}

fn with_rr_masks<T>(masks: RrMasks, gather: impl FnOnce() -> T) -> T {
    struct Restore(RrMasks);
    impl Drop for Restore {
        fn drop(&mut self) {
            RR_MASKS.set(std::mem::take(&mut self.0));
        }
    }
    let _restore = Restore(RR_MASKS.replace(masks));
    gather()
}

pub(crate) fn take_rr_masks() -> RrMasks {
    RR_MASKS.take()
}

pub(crate) use sanitize::{CLEAN_HLSL, Pair as CleanPair, fold as fold_clean};

// The clean copies the guide conversion may write (`LARP_RR_FOLD_CLEAN`),
// reached as the masks above are, and under the same limits.
thread_local! {
    static RR_CLEAN: std::cell::Cell<Option<CleanPair>> = const { std::cell::Cell::new(None) };
}

/// Runs `gather` with `pair` for its conversion to take; also returns the pair if it was not taken.
fn with_rr_clean<T>(pair: Option<CleanPair>, gather: impl FnOnce() -> T) -> (T, Option<CleanPair>) {
    struct Restore(Option<CleanPair>);
    impl Drop for Restore {
        fn drop(&mut self) {
            RR_CLEAN.set(self.0.take());
        }
    }
    let _restore = Restore(RR_CLEAN.replace(pair));
    let result = gather();
    (result, RR_CLEAN.take())
}

pub(crate) fn take_rr_clean() -> Option<CleanPair> {
    RR_CLEAN.take()
}

/// RR and its SR fallback borrow the same title texture. Restore the
/// producer's layout once, including on a failed fallback's early return.
struct RestoreMask<F: Fn(u32, u32)> {
    transition: F,
    before: u32,
}

impl<F: Fn(u32, u32)> Drop for RestoreMask<F> {
    fn drop(&mut self) {
        (self.transition)(MASK_READ, self.before);
    }
}

fn reactive_input<T, F: Fn(u32, u32)>(
    state: Option<u32>,
    placed_alias: bool,
    transition: F,
    input: impl FnOnce() -> Option<T>,
) -> (Option<T>, Option<RestoreMask<F>>) {
    let Some(state) = state else { return (None, None) };
    let Some(before) = crate::ffx::texture_legacy_state(state) else {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                state = format_args!("{state:#x}"),
                "DLSS: skipping title reactive mask with unsupported texture state (said once)"
            );
        }
        return (None, None);
    };
    // For a format alias the input path copies into an untracked placed
    // texture in COMMON. The producer layout does not describe that copy.
    let restore = (!placed_alias && before & MASK_READ == 0).then(|| {
        transition(before, MASK_READ);
        RestoreMask { transition, before }
    });
    match input() {
        Some(resource) => (Some(resource), restore),
        None => (None, None), // drop any restore guard before returning
    }
}

/// `ffxDispatch(context, description)`: on an FSR context the runtime's
/// dispatch ([`crate::fsr::dispatch`]), else DLSS evaluated where the
/// title's list stands.
pub extern "system" fn dispatch(context: *mut *mut c_void, desc: *const u8) -> u32 {
    let _zone = larp_tracy::zone!("upscaler: evaluate");
    if context.is_null() || desc.is_null() {
        return FFX_PARAMETER;
    }
    if header_type(desc) != DISPATCH_UPSCALE {
        once_unknown("dispatch", header_type(desc));
        return FFX_UNKNOWN_DESCTYPE;
    }
    // SAFETY: the title's slot, holding what `create_context` wrote.
    let ctx = unsafe { context.read() };
    if ctx.is_null() {
        return FFX_PARAMETER;
    }
    // SAFETY: made by `create_context`, alive until the title destroys it.
    let ctx = unsafe { &*ctx.cast::<Context>() };
    let title_list = read::<usize>(desc, 0x10) as This;
    // `FfxApiResource`: the resource first, 0x30 bytes each.
    let resource = |offset: usize| read::<usize>(desc, offset) as This;
    let (color, depth, vectors, exposure, out) =
        (resource(0x18), resource(0x48), resource(0x78), resource(0xA8), resource(0x138));
    let title_mask = resource(MASK_OFFSET);
    let title_transparency = resource(TRANSPARENCY_OFFSET);
    let jitter = signed_jitter(
        [read(desc, 0x168), read(desc, 0x16C)],
        dlss_negates(ctx.fsr.is_some(), ctx.xess.is_some(), NGX.get().map(|ngx| ngx.negate_jitter)),
    );
    let raw_scale: [f32; 2] = [read(desc, 0x170), read(desc, 0x174)];
    let render: [u32; 2] = [read(desc, 0x178), read(desc, 0x17C)];
    let upscale: [u32; 2] = [read(desc, 0x180), read(desc, 0x184)];
    let raw_frame_ms: f32 = read(desc, 0x190);
    let raw_pre_exposure: f32 = read(desc, 0x194);
    // Sanitize non-finite inputs before any evaluation so a single NaN or
    // infinity cannot poison temporal history (pink/white blobs).
    let Sanitized { jitter, scale, frame_ms, pre_exposure } =
        sanitize_inputs(jitter, raw_scale, raw_frame_ms, raw_pre_exposure);
    let reset = read::<u8>(desc, 0x198) != 0;
    let dispatch_flags: u32 = read(desc, 0x1AC);
    if dispatch_flags != 0 && ctx.fsr.is_none() && ctx.xess.is_none() {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(flags = format_args!("{dispatch_flags:#x}"), "DLSS: a dispatch has FidelityFX flags DLSS has no input for (said once)");
        }
    }
    SIZES.store(pack_sizes([render[0], render[1], upscale[0], upscale[1]]), Relaxed);
    crate::cutlog::upscaling(reset, render, upscale);
    if upscale[0] > 0 && render[0] > 0 {
        crate::mip_bias::set_scale(Some(render[0] as f32 / upscale[0] as f32));
    }
    {
        let mut j = JITTER.lock().unwrap_or_else(|e| e.into_inner());
        let j = j.get_or_insert([f32::MAX, f32::MIN, f32::MAX, f32::MIN]);
        *j = [j[0].min(jitter[0]), j[1].max(jitter[0]), j[2].min(jitter[1]), j[3].max(jitter[1])];
    }
    {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::debug!(
                render = format_args!("{}x{}", render[0], render[1]),
                upscale = format_args!("{}x{}", upscale[0], upscale[1]),
                jitter = format_args!("{} {}", jitter[0], jitter[1]),
                motion_scale = format_args!("{} {}", scale[0], scale[1]),
                frame_ms,
                pre_exposure,
                reset,
                exposure_given = !exposure.is_null(),
                upscaler = if ctx.fsr.is_some() {
                    "FSR"
                } else if ctx.xess.is_some() {
                    "XeSS"
                } else {
                    "DLSS"
                },
                "upscaler: the title's first upscaler dispatch"
            );
        }
    }
    #[cfg(feature = "diagnostics")]
    asked(
        Asked {
            resources: [color, depth, vectors, exposure, out].map(|r| r as usize),
            sizes: [render[0], render[1], upscale[0], upscale[1]],
            reset,
            sound: [raw_pre_exposure.is_finite() && raw_pre_exposure > 0.0, raw_frame_ms.is_finite() && raw_frame_ms > 0.0],
        },
        raw_pre_exposure,
        raw_frame_ms,
    );
    if let Some(fsr) = &ctx.fsr {
        return crate::fsr::dispatch(fsr, ctx.flags, desc, title_list);
    }
    if let Some(xess) = &ctx.xess {
        let mut code = FFX_ERROR;
        let mut ran = false;
        crate::list::with_state(title_list, |list, state| {
            ran = true;
            let asked = crate::xess::Dispatch {
                color,
                depth,
                vectors,
                exposure,
                output: out,
                jitter,
                vectors_scale: scale,
                render,
                upscale,
                pre_exposure,
                reset,
            };
            let Ok(recorded) = crate::xess::dispatch(xess, list, state, &asked) else {
                crate::dlssfg::missed_upscale(Some(title_list));
                return;
            };
            code = FFX_OK;
            crate::dlssfg::dispatched(
                list,
                title_list,
                &crate::dlssfg::Dispatched {
                    depth,
                    vectors,
                    render,
                    upscale,
                    vectors_scale: scale,
                    jitter: recorded.jitter,
                    reset: recorded.reset,
                    planes: [read(desc, 0x19C), read(desc, 0x1A0)],
                    fov: read(desc, 0x1A4),
                    depth_inverted: ctx.flags & FFX_DEPTH_INVERTED != 0,
                    vectors_jittered: ctx.flags & FFX_MV_JITTERED != 0,
                    vectors_at_output: ctx.flags & FFX_DISPLAY_RESOLUTION_MV != 0,
                },
            );
        });
        if !ran {
            xess.skipped();
            crate::dlssfg::missed_upscale(None);
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    list = format_args!("{:#x}", title_list as usize),
                    "XeSS: a dispatch recorded nothing; the list the title named has no host list (said once)"
                );
            }
        }
        return code;
    }
    let Some(ngx) = NGX.get() else { return FFX_ERROR };
    let mut evaluated_reset = None;
    let mut ran = false;
    let mut idle_sr: Option<(Arc<Feature>, u32, bool)> = None;
    let mut idle_rr: Option<Arc<Feature>> = None;
    let (title_color, title_depth, title_vectors) = (color, depth, vectors);
    let dispatch = ctx.dispatches.fetch_add(1, Relaxed) + 1;
    crate::rr::gbuffer::dispatching();
    // Beer RR (`crate::rrraw`, off by default): the raw frame this evaluate answers for. A frame
    // Ray Reconstruction does not evaluate with its raw hit distance is reported unevaluated on
    // the way out, and the next raw evaluate restarts the history.
    let boot_raw = if crate::rr::ready() { crate::rrraw::state::boot_frame() } else { None };
    let mut raw_exit = RawExit(boot_raw);
    let reset = reset || (boot_raw.is_some() && crate::rrraw::state::boot_eval_reset());
    let title_jitter = [read::<f32>(desc, 0x168), read::<f32>(desc, 0x16C)].map(|j| if j.is_finite() { j } else { 0.0 });
    // Under Beer RR a cut keeps the G-buffer addresses: recording runs ahead of the presents, so
    // this frame's binding may carry the frame before, and dropping it sends the raw frame to
    // DLSS SR undenoised. The guides' own age limit still applies.
    if reset {
        if boot_raw.is_some() {
            BEER_RESETS.fetch_add(1, Relaxed);
        } else {
            crate::rr::reset_guides(Some(crate::queue::presented() + 1));
        }
    }
    if boot_raw.is_some() {
        beer_report();
    }
    crate::list::with_state(title_list, |list, state| {
        ran = true;
        // The colour's host copy once, for the upscaler and Ray Reconstruction both.
        let color_res = input_resource(list, title_color).cloned();
        let found = (color_res.as_ref().map(Interface::as_raw), input(list, depth), input(list, vectors), output(list, out));
        let (Some(color), Some(depth), Some(vectors), Some(out)) = found else {
            SKIPPED.fetch_add(1, Relaxed);
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    colour = found.0.is_some(),
                    depth = found.1.is_some(),
                    motion_vectors = found.2.is_some(),
                    output = found.3.is_some(),
                    "DLSS: a dispatch recorded nothing; a resource the title named has no host copy (false), and the \
                     output keeps what it had (said once; counted)"
                );
            }
            return;
        };
        reap_completed_leases(crate::frame::current(), crate::host::submissions());
        colour_check::record(list, state, color, render);
        // Tequila 0.4.3: DLSS reads clean copies of the colour and the motion
        // vectors; a NaN/Inf texel there spreads through DLSS's history into
        // the black squares seen below Native and in the sky. Both are
        // cleaned in one pass (one flush, one heap bind, one state reset).
        let vector_area = if ctx.flags & FFX_DISPLAY_RESOLUTION_MV != 0 { upscale } else { render };
        let title_inputs = (color, vectors);
        let rr_ready = crate::rr::ready();
        // Under `LARP_RR_FOLD_CLEAN` the guide conversion writes the copies; what it leaves is recorded below.
        let mut to_fold = rr_ready.then(|| sanitize::plan_fold(list, color, vectors, vector_area, render)).flatten();
        let (clean_color, clean_vectors) = match &to_fold {
            Some(pair) => pair.copies(),
            None => sanitize::record_pair(list, state, color, render, vectors, vector_area),
        };
        let mut color = clean_color.unwrap_or(color);
        let mut vectors = clean_vectors.unwrap_or(vectors);
        let exposure = input(list, exposure);
        let mask_state = (bias_mask::use_title()
            && !title_mask.is_null()
            && crate::resource::host_side(title_mask).is_some())
            .then(|| read::<u32>(desc, MASK_STATE));
        let mask_alias = mask_state.and_then(|_| crate::resource::alias_of(title_mask));
        let (reactive_tex, restore_mask) = reactive_input(
            mask_state,
            mask_alias.is_some(),
            |from, to| crate::barriers::title_transition(list, title_mask as usize, u32::MAX, from, to),
            || resolved_input(list, title_mask, mask_alias),
        );
        // LMB v0.7.0 `mask_combine`: with a distinct transparency/composition
        // mask, bind the DLSS guide's binary `max(reactive, transparency) >= 0.5`.
        let transparency_state = (bias_mask::combine_allowed()
            && mask_combine::enabled()
            && !title_transparency.is_null()
            && title_transparency != title_mask
            && crate::resource::host_side(title_transparency).is_some())
        .then(|| read::<u32>(desc, TRANSPARENCY_STATE));
        let transparency_alias = transparency_state.and_then(|_| crate::resource::alias_of(title_transparency));
        let (transparency_tex, restore_transparency) = reactive_input(
            transparency_state,
            transparency_alias.is_some(),
            |from, to| crate::barriers::title_transition(list, title_transparency as usize, u32::MAX, from, to),
            || resolved_input(list, title_transparency, transparency_alias),
        );
        // Keep the standalone LMB combiner for SR-only runs. RR folds
        // continuous mask weights into conversion, with no extra dispatch.
        // A failed RR attempt falls back to SR with its original title mask.
        let reactive = reactive_tex.map(Interface::as_raw);
        let masks = if rr_ready {
            rr_mask_pair(reactive_tex, transparency_tex, |texture| {
                // SAFETY: live title inputs for this recording.
                let format = rr_mask_format(&unsafe { texture.GetDesc() }, render)?;
                Some((texture.clone(), format))
            })
        } else {
            None
        };
        let combining = masks.is_some();
        let sr_mask = if !rr_ready && transparency_tex.is_some() {
            mask_combine::record(list, state, reactive_tex, transparency_tex, render, ctx.max_render).or(reactive)
        } else {
            reactive
        };
        if exposure.is_none() {
            NO_EXPOSURE.fetch_add(1, Relaxed);
        }
        let raw = list.list.as_raw();
        let auto_exposure = ctx.flags & FFX_AUTO_EXPOSURE != 0 || exposure.is_none();
        let native_output = BUDGETED_OUTPUT.get().copied().filter(|_| f32::from_bits(selection() as u32) == 1.0);
        let request = feature_request(crate::console::current(), native_output, ctx.max_render, render, upscale, auto_exposure);
        let hdr = ctx.flags & FFX_HDR != 0;
        let planes = [read(desc, 0x19C), read(desc, 0x1A0)];
        let fov = read(desc, 0x1A4);
        let depth_inverted = ctx.flags & FFX_DEPTH_INVERTED != 0;
        let sharpen_src = crate::sharpen::prepare_dlss_target(out, hdr);
        let dlss_out = sharpen_src.as_ref().map_or(out, |(r, _, _)| {
            list.keep(r);
            r.as_raw()
        });

        let keep = keep_sr_with_rr();
        let idle_release_on = sr_idle_release_on();
        let sr_release_enabled = idle_release_on && keep != Some(true);
        let vram_tight = vram_tight_for(render, upscale, dedicated_mib());
        let room = sr_room_now(render, upscale);
        let handoff_sr = keep == Some(false)
            || (sr_release_enabled && sr_hand_off_on_rr_create(&SR_BACKOFF, vram_tight, room));
        let mut rr_draining = false;
        let depth_res = crate::resource::host_resource(title_depth);
        let rr_depth = crate::rr::DepthGuide::of(depth_res, planes, depth_inverted);
        // Tequila 0.4.4: a refused RR request stays refused until the request
        // changes (`ensure_rr_feature`), so its guides are not converted (five
        // render-size passes) only to be dropped every frame.
        let rr_refused = crate::rr::ready() && {
            let rr_request = FeatureRequest { packed: crate::rr::packed(), ..request };
            ctx.rr_feature.lock().unwrap_or_else(|e| e.into_inner()).refused == Some(rr_request)
        };
        if rr_refused {
            crate::rr::refused_for_now();
        }
        let (guides, stale_gap) = if rr_refused {
            (None, None)
        } else {
            let (gathered, left) = with_rr_clean(to_fold.take(), || {
                crate::rr::gbuffer::gather_with_gap(|| {
                    let (masks, bias_color) = bias_mask::rr_inputs(masks.unwrap_or_default(), color_res.as_ref());
                    with_rr_masks(masks, || {
                        crate::rr::gather(list, render, ctx.flags, bias_color, rr_depth)
                    })
                })
            });
            to_fold = left;
            gathered
        };
        drop(restore_transparency);
        // No conversion ran: the copies' own pass, before anything reads them.
        if let Some(pair) = to_fold
            && !sanitize::record(list, state, &pair)
        {
            (color, vectors) = title_inputs;
        }
        let missed_guides = guides.is_none() && !rr_refused;
        if let Some(guides) = guides {
            let request = FeatureRequest { packed: Some(guides.packed), ..request };
            'rr: {
            match ensure_rr_feature(ngx, ctx, raw, render, request, dispatch, handoff_sr) {
                RrEnsure::Ready { feature, made, handed_off_sr } => {
                    // Beer RR: the raw hit distance written over the converted guide, and the trace
                    // pose's camera; a refused frame takes DLSS SR.
                    let raw_guides = boot_raw.map(|frame| {
                        let stock = guides.view.map(|v| v.world_to_view).zip(view_to_clip(planes, fov, render[0] as f32 / render[1].max(1) as f32, depth_inverted));
                        let raw_guides = record_raw_guides(list, frame, &guides, title_depth, render, title_jitter, [planes, [fov, 0.0]], depth_inverted, stock);
                        if let Err(why) = raw_guides {
                            crate::rrraw::state::boot_refused(frame, why);
                            state.after_foreign(list);
                            // Tequila has no camera hook: a frame without any camera still goes to Ray
                            // Reconstruction (stock hit distance) rather than to DLSS SR, which would show
                            // the raw frame undenoised and restart RR's history on the way back.
                            // So does any frame while no SR feature is at hand (its memory given back, or
                            // never made): making one here, beside Ray Reconstruction, is a hitch. (Beer
                            // refuses before it records anything: the stock guides are whole.)
                            // The raw frame itself stays unevaluated, as on the SR path.
                            let keep_rr = why == RR_NO_CAMERA
                                || ctx.feature.lock().unwrap_or_else(|e| e.into_inner()).feature.is_none();
                            raw_rr_failed(why, keep_rr);
                            if keep_rr {
                                if let Some(frame) = raw_exit.0.take() {
                                    crate::rrraw::state::boot_evaluated(frame, false, false, false);
                                }
                                let n = RAW_REFUSED_KEPT_RR.fetch_add(1, Relaxed) + 1;
                                if n.is_power_of_two() {
                                    tracing::info!(n, why, "Beer RR: refused frames kept on Ray Reconstruction with the stock hit distance");
                                }
                                return Ok(None);
                            }
                        }
                        raw_guides
                    });
                    if matches!(raw_guides, Some(Err(_))) {
                        // Refused: DLSS SR below. This list may have recorded the feature's creation.
                        hold_feature_on_list(list, feature);
                        break 'rr;
                    }
                    let raw_camera = raw_guides.and_then(Result::ok).flatten();
                    crate::cardzones::own(list, "layer: DLSS Ray Reconstruction");
                    let map = Map { params: feature.params as *mut Params, layout: ngx.layout };
                    let wtv = raw_camera.map(|m| m[0]).or_else(|| guides.view.map(|v| v.world_to_view));
                    let vtc = raw_camera.map(|m| m[1]).or_else(|| view_to_clip(planes, fov, render[0] as f32 / render[1].max(1) as f32, depth_inverted));
                    let rr_reset = reset || crate::rr::switching(true);
                    let generated = guides.reactive.as_ref().map(Interface::as_raw);
                    let title = if combining && guides.converted { generated.or(reactive) } else { reactive };
                    let rr_reactive = bias_mask::for_dispatch(true, title, generated);
                    let result = {
                        let _held = lock();
                        evaluate_with_history(&feature.last_evaluated, dispatch, rr_reset, |reset| {
                            set_eval_common(&map, color, dlss_out, depth, vectors, exposure, jitter, scale, render, frame_ms, pre_exposure, reset);
                            map.set_resource(c"DLSS.Input.DiffuseAlbedo", guides.albedo.as_raw());
                            map.set_resource(c"DLSS.Input.SpecularAlbedo", guides.specular.as_raw());
                            map.set_resource(c"GBuffer.Normals", guides.normals.as_raw());
                            map.set_resource(c"GBuffer.Roughness", guides.roughness.as_ref().map_or(std::ptr::null_mut(), Interface::as_raw));
                            map.set_resource(c"DLSSD.SpecularHitDistance", guides.hit.as_ref().map_or(std::ptr::null_mut(), Interface::as_raw));
                            map.set_resource(c"DLSS.Input.Bias.Current.Color.Mask", rr_reactive.unwrap_or(std::ptr::null_mut()));
                            map.set_resource(c"GBuffer.SpecularMvec", guides.specular_mv.as_ref().map_or(std::ptr::null_mut(), Interface::as_raw));
                            map.set_pointer(c"WorldToViewMatrix", wtv.as_ref().map_or(std::ptr::null(), |m| m.as_ptr().cast()));
                            map.set_pointer(c"ViewToClipMatrix", vtc.as_ref().map_or(std::ptr::null(), |m| m.as_ptr().cast()));
                            // SAFETY: open host list, live RR feature, guide textures and parameter map.
                            unsafe { (ngx.evaluate)(raw, feature.handle as *const c_void, map.params, std::ptr::null()) }
                        }).inspect(|_| feature.evaluated())
                    };
                    state.after_foreign(list);
                    hold_feature_on_list(list, feature);
                    evaluated_reset = result.map_err(|code| {
                        crate::raw_shadows::stopped();
                        crate::rr::eval_failed(code)
                    }).ok();
                    if evaluated_reset.is_some() {
                        *ctx.last_rr.lock().unwrap_or_else(|e| e.into_inner()) = Some(RrPicture {
                            dispatch,
                            last_rr_present: crate::queue::presented(),
                            output: out as usize,
                        });
                        idle_sr = if keep == Some(false) {
                            detach_idle_sr(&ctx.feature, &SR_BACKOFF, true, SrRoom::Pressed, dispatch)
                                .map(|(feature, idle_frames)| (feature, idle_frames, false))
                        } else {
                            detach_idle_sr(&ctx.feature, &SR_BACKOFF, sr_release_enabled, room, dispatch)
                                .map(|(feature, idle_frames)| (feature, idle_frames, room == SrRoom::Pressed))
                        };
                        if idle_sr.is_none()
                            && keep != Some(false)
                            && !handed_off_sr
                            && (keep == Some(true) || room == SrRoom::Resident)
                            && made
                            && crate::enabled_by_default("LARP_RR_PREWARM_SR")
                        {
                            let mut slot = ctx.feature.lock().unwrap_or_else(|e| e.into_inner());
                            if let Some(sr) = standby_request(request, slot.feature.is_some(), slot.refused)
                                && crate::cardmem::fresh_figures().is_some_and(|m| {
                                    should_prewarm_sr(m.budget, m.used, dispatch < FILLING, Instant::now(), &SR_BACKOFF)
                                })
                            {
                                let standby = {
                                    let _held = lock();
                                    make_feature(ngx, ctx, raw, sr).map(Arc::new)
                                };
                                // A speculative failure must not poison a real SR request.
                                slot.install_standby(&standby);
                                drop(slot);
                                state.after_foreign(list);
                                if let Some(feature) = standby {
                                    hold_feature_on_list(list, feature);
                                }
                            }
                        }
                        crate::raw_shadows::took(true);
                        crate::rr::took(true);
                        crate::rr::eval_succeeded();
                        if let Some(frame) = raw_exit.0.take() {
                            list.after_signal(move |fence| {
                                let submitted = fence.queue == crate::queues::GRAPHICS && fence.value != u64::MAX;
                                crate::rrraw::state::boot_evaluated(frame, submitted, submitted, submitted);
                            });
                        }
                    } else {
                        // A failed RR evaluation may have recorded partial UAV writes
                        // to the same output that SR will use on this list.
                        // SAFETY: query the live host device before recording the retry.
                        if !crate::host::host().is_some_and(|h| unsafe { h.device.GetDeviceRemovedReason() }.is_ok()) {
                            return;
                        }
                        crate::barriers::compute_uav(list);
                    }
                }
                RrEnsure::Draining => {
                    rr_draining = true;
                    if guides.converted {
                        state.after_foreign(list);
                    }
                }
                RrEnsure::Failed { made } => {
                    if made || guides.converted {
                        state.after_foreign(list);
                    }
                    crate::raw_shadows::stopped();
                    crate::rr::creation_failed();
                }
            }
            }
        }

        // Only a guide miss leaves the previous output intact. A failed
        // evaluation may have written part of it and must retry through SR.
        if missed_guides && crate::rr::ready() && crate::rr::switching(false) {
            let last_rr = *ctx.last_rr.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(last) = last_rr
                && ctx.feature.lock().unwrap_or_else(|e| e.into_inner()).feature.is_none()
            {
                let present = crate::queue::presented();
                if !reset && last.can_hold(u64::from(rr_hold_frames()), dispatch, present, out as usize, true, false) {
                    let held = RR_HELD.fetch_add(1, Relaxed) + 1;
                    if held <= 5 || held.is_multiple_of(100) {
                        tracing::info!(held, presents_since_rr = present - last.last_rr_present, "DLSS: held the last RR picture");
                    }
                    return;
                }
                let brief = last.missed_briefly(rr_brief_miss(), dispatch);
                if (brief || !reset && menu::enabled(stale_gap)) && let Some(title) = color_res.as_ref() {
                    // The clean copy, as DLSS reads it: this pass keeps no history, but the title's
                    // bloom takes what an endless texel becomes here for light.
                    let clean = (color != title_inputs.0).then_some(color);
                    // SAFETY: a pooled copy, alive: the list holds it until it has run.
                    let clean = clean.and_then(|raw| unsafe { ID3D12Resource::from_raw_borrowed(&raw) }.cloned());
                    let color = clean.as_ref().unwrap_or(title);
                    // SAFETY: the list holds either texture throughout dispatch.
                    let own = unsafe { color.GetDesc() }.Format;
                    let format = if crate::rr::typeless(own.0 as u32) {
                        crate::resource::view_format(title_color).map_or(own, |f| DXGI_FORMAT(f as i32))
                    } else {
                        own
                    };
                    if menu::plain_upscale(list, color, format, dlss_out, render, upscale) {
                        if brief {
                            let plain = RR_PLAIN.fetch_add(1, Relaxed) + 1;
                            if plain <= 5 || plain.is_multiple_of(100) {
                                tracing::info!(plain, reset, "DLSS: a frame without Ray Reconstruction's guides went up plain");
                            }
                        }
                        state.after_foreign(list);
                        evaluated_reset = Some(reset);
                    }
                }
            }
        }

        if evaluated_reset.is_none() {
            if !rr_draining {
                if let Some(rr_feat) = detach_idle_rr(&ctx.rr_feature, idle_release_on, !crate::rr::asked(), rr_idle_grace(vram_tight)) {
                    idle_rr = Some(rr_feat);
                    crate::raw_shadows::stopped();
                    crate::rr::release_guides();
                    if crate::rrraw::armed() {
                        crate::rrraw::clear();
                    }
                } else if !crate::rr::ready()
                    && ctx.rr_feature.lock().unwrap_or_else(|e| e.into_inner()).feature.is_none()
                {
                    crate::rr::release_unused_targets();
                }
            }
            let (feature, made) = ensure_sr_feature(ngx, ctx, raw, render, request, dispatch, sr_release_enabled);
            let Some(feature) = feature else {
                if made {
                    state.after_foreign(list);
                }
                return;
            };
            let map = Map { params: feature.params as *mut Params, layout: ngx.layout };
            crate::cardzones::own(list, "layer: DLSS upscale");
            let sr_reset = reset || crate::rr::switching(false);
            let sr_reactive = bias_mask::for_dispatch(false, sr_mask, None);
            let result = {
                let _held = lock();
                evaluate_with_history(&feature.last_evaluated, dispatch, sr_reset, |reset| {
                    set_eval_common(&map, color, dlss_out, depth, vectors, exposure, jitter, scale, render, frame_ms, pre_exposure, reset);
                    map.set_resource(c"DLSS.Input.Bias.Current.Color.Mask", sr_reactive.unwrap_or(std::ptr::null_mut()));
                    // SAFETY: an open host list, a live feature and its map.
                    unsafe { (ngx.evaluate)(raw, feature.handle as *const c_void, map.params, std::ptr::null()) }
                }).inspect(|_| feature.evaluated())
            };
            state.after_foreign(list);
            hold_feature_on_list(list, feature);
            evaluated_reset = result.map_err(|result| once_failed("evaluating", result)).ok();
            if evaluated_reset.is_some() {
                *ctx.last_rr.lock().unwrap_or_else(|e| e.into_inner()) = None;
                crate::raw_shadows::took(false);
                crate::rr::took(false);
            }
        }

        drop(restore_mask);
        if let Some(reset) = evaluated_reset {
            EVALUATED.fetch_add(1, Relaxed);
            RESETS.fetch_add(u64::from(reset), Relaxed);
            if dispatch == 1 {
                tracing::info!(
                    input = format_args!("{}x{}", render[0], render[1]),
                    output = format_args!("{}x{}", upscale[0], upscale[1]),
                    perf_quality = request.quality,
                    "DLSS: first frame evaluated"
                );
            }
            if let Some((src, strength, mode)) = sharpen_src {
                crate::sharpen::record_from(list, state, &src, out, hdr, strength, mode);
            }
            // The frame's depth, motion vectors and camera, for the frame
            // generated at its present.
            crate::dlssfg::dispatched(
                list,
                title_list,
                &crate::dlssfg::Dispatched {
                    depth: title_depth,
                    vectors: title_vectors,
                    render,
                    upscale,
                    vectors_scale: scale,
                    jitter,
                    reset,
                    planes,
                    fov,
                    depth_inverted,
                    vectors_jittered: ctx.flags & FFX_MV_JITTERED != 0,
                    vectors_at_output: ctx.flags & FFX_DISPLAY_RESOLUTION_MV != 0,
                },
            );
        }
    });
    if let Some((feature, idle_frames, card_past_target)) = idle_sr {
        retire_idle_sr(feature, idle_frames, card_past_target);
    }
    if let Some(rr_feat) = idle_rr {
        tracing::info!(
            render = format_args!("{}x{}", rr_feat.render[0], rr_feat.render[1]),
            output = format_args!("{}x{}", rr_feat.output[0], rr_feat.output[1]),
            "DLSS: Ray Reconstruction feature idle under Super Resolution; released after in-flight submissions finish"
        );
        retire_feature(rr_feat);
    }
    if !ran {
        SKIPPED.fetch_add(1, Relaxed);
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                list = format_args!("{:#x}", title_list as usize),
                "DLSS: a dispatch recorded nothing; the list the title named has no host list, and the output keeps \
                 what it had (said once; counted)"
            );
        }
    }
    drop(raw_exit);
    if evaluated_reset.is_some() {
        FFX_OK
    } else {
        crate::dlssfg::missed_upscale(ran.then_some(title_list));
        FFX_ERROR
    }
}

/// Beer RR: a raw frame this evaluate did not reconstruct with its raw hit distance, reported
/// unevaluated when the evaluate returns.
struct RawExit(Option<crate::rrraw::state::BootFrame>);

impl Drop for RawExit {
    fn drop(&mut self) {
        if let Some(frame) = self.0.take() {
            crate::rrraw::state::boot_evaluated(frame, false, false, false);
        }
    }
}

const RR_NO_CAMERA: &str = "no matching camera record (camera hook)";
/// Beer RR frames refused (no camera, or no DLSS SR at hand) that Ray Reconstruction still denoised
/// (stock hit distance).
static RAW_REFUSED_KEPT_RR: AtomicU64 = AtomicU64::new(0);

fn raw_rr_failed(why: &'static str, kept_rr: bool) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        let takes = if kept_rr { "Ray Reconstruction with the stock hit distance" } else { "DLSS SR" };
        tracing::warn!("LARP_RR_RAW_RR_FAILED why=\"{why}\" (said once; the frame takes {takes})");
    }
}

/// Beer RR: writes the raw hit distance of `frame` into the converted guides and gives the trace
/// pose's camera matrices (none: the stock camera stays). `lens` is the planes and the field of view.
#[allow(clippy::too_many_arguments)]
fn record_raw_guides(
    list: &crate::host::HostList,
    frame: crate::rrraw::state::BootFrame,
    guides: &crate::rr::Guides,
    depth: This,
    render: [u32; 2],
    title_jitter: [f32; 2],
    [planes, [fov, _]]: [[f32; 2]; 2],
    depth_inverted: bool,
    stock: Option<([[f32; 4]; 4], [[f32; 4]; 4])>,
) -> Result<Option<[[[f32; 4]; 4]; 2]>, &'static str> {
    if !guides.converted {
        return Err("the raw evaluate needs the converted guides");
    }
    let hit = guides.hit.as_ref().ok_or("the raw evaluate has no hit distance target")?;
    let depth = input_resource(list, depth).ok_or("the raw evaluate has no scene depth")?;
    let trace_camera = crate::rrraw::boot_trace_camera(frame, depth, render, title_jitter);
    let trace_matrices = trace_camera.and_then(|camera| raw_trace_camera_matrices(camera, render, planes, fov, depth_inverted));
    // The pass Tequila reads the title's view from (`rrhit::RESOLVE`) does not run under Beer:
    // without the trace's own pose, the viewport camera frame generation uses stands in, then the
    // title's view. Both are given left-handed, as the trace's is.
    let viewport = || {
        let (rotation, position, scale) = crate::dlssfg::viewport_pose(planes, fov)?;
        let camera = crate::rrhit::GpuCamera::from_rh_pose(rotation, position, scale)?;
        gpu_camera_matrices(camera, render, planes, fov, depth_inverted)
    };
    let (matrices, source) = if trace_matrices.is_some() {
        (trace_matrices, 0)
    } else if let Some(matrices) = viewport() {
        (Some(matrices), 1)
    } else {
        (stock.map(|(wtv, vtc)| left_handed([wtv, vtc])), 2)
    };
    let camera = trace_camera.or_else(|| matrices.map(crate::rrraw::hit::Camera::from_lh));
    BEER_CAMERAS[if camera.is_some() { source } else { 3 }].fetch_add(1, Relaxed);
    let camera = camera.ok_or(RR_NO_CAMERA)?;
    let trace = crate::rrraw::boot_hit_trace(frame, depth, render, camera)?;
    let targets = crate::rrraw::guides::Targets { specular: &guides.specular, normals: &guides.normals, hit };
    crate::rrraw::record_surface_chain(list, &trace, depth, &guides.albedo, targets, title_jitter, frame.token, None)?;
    Ok(matrices)
}

/// A right-handed row-vector `[world to view, view to clip]` pair as the equal left-handed one.
fn left_handed([mut to_view, mut to_clip]: [[[f32; 4]; 4]; 2]) -> [[[f32; 4]; 4]; 2] {
    for row in &mut to_view {
        row[2] = -row[2];
    }
    for v in &mut to_clip[2] {
        *v = -*v;
    }
    [to_view, to_clip]
}

/// Beer RR: resets asked, and where each raw frame's camera came from (the trace, the viewport,
/// the title's view, none).
static BEER_RESETS: AtomicU64 = AtomicU64::new(0);
static BEER_CAMERAS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Beer RR's counts over the last 300 raw dispatches.
fn beer_report() {
    static DISPATCHES: AtomicU64 = AtomicU64::new(0);
    if (DISPATCHES.fetch_add(1, Relaxed) + 1).is_multiple_of(300) {
        let [trace, viewport, view, none] = [0, 1, 2, 3].map(|i: usize| BEER_CAMERAS[i].swap(0, Relaxed));
        let (used, fell_back, switches) = crate::rr::totals();
        tracing::info!(
            resets = BEER_RESETS.swap(0, Relaxed), trace, viewport, view, none, used, fell_back, switches,
            "Beer RR: last 300 raw dispatches (used, fell_back and switches since the start)"
        );
    }
}

// SAFETY: two integers that name NGX objects; they are used under `LOCK`.
unsafe impl Send for Feature {}
// SAFETY: as above.
unsafe impl Sync for Feature {}

/// The report's line (diagnostics builds): what was counted since the last.
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    if NGX.get().is_none() && !crate::fsr::ready() && !crate::xess::ready() {
        return;
    }
    let per = |v: &AtomicU64| v.swap(0, Relaxed) as f64 / frames;
    let jitter = JITTER.lock().unwrap_or_else(|e| e.into_inner()).take();
    let jitter = jitter.map_or("none".to_owned(), |j| format!("x {:.3}..{:.3}, y {:.3}..{:.3}", j[0], j[1], j[2], j[3]));
    let s = unpack_sizes(SIZES.load(Relaxed));
    let pre = PRE_EXPOSURE.lock().unwrap_or_else(|e| e.into_inner()).take();
    let pre = pre.map_or("none".to_owned(), |(p, bad)| format!("{}..{}, {bad} not finite", p[0], p[1]));
    let fsr = crate::fsr::report(frames);
    let xess = crate::xess::report(frames);
    tracing::debug!(
        "  upscaler (LARP_UPSCALER) per frame: DLSS {:.2} evaluated, {:.2} failed, {:.2} resets, {:.2} dispatches \
         with nothing recorded (no host list or resource), {:.2} without an exposure texture; {fsr}; {xess}; queries {:.2} \
         phase counts, {:.2} jitters, {:.2} memory, {:.2} other; jitter passed {jitter}; pre-exposure passed {pre}; \
         last render {}x{}, output {}x{}; since the start {} DLSS features made, {} released, {} mode picks answered \
         with FidelityFX",
        per(&EVALUATED),
        per(&FAILED),
        per(&RESETS),
        per(&SKIPPED),
        per(&NO_EXPOSURE),
        per(&QUERIES[0]),
        per(&QUERIES[1]),
        per(&QUERIES[2]),
        per(&QUERIES[3]),
        s[0],
        s[1],
        s[2],
        s[3],
        CREATED.load(Relaxed),
        RELEASED.load(Relaxed),
        FORCED.load(Relaxed),
    );
}

fn dlss_negates(fsr: bool, xess: bool, ngx: Option<bool>) -> bool {
    !fsr && !xess && ngx == Some(true)
}

pub(crate) fn signed_jitter(jitter: [f32; 2], negate: bool) -> [f32; 2] {
    if negate { [-jitter[0], -jitter[1]] } else { jitter }
}

#[cfg(test)]
mod tests {
    #[test]
    fn motion_vectors_are_cleaned_over_the_area_the_context_says() {
        let (render, upscale) = ([1280, 720], [1920, 1080]);
        assert_eq!(super::vector_area(super::FFX_HDR, render, upscale), render);
        let at_output = super::FFX_HDR | super::FFX_DISPLAY_RESOLUTION_MV;
        assert_eq!(super::vector_area(at_output, render, upscale), upscale);
    }

    #[test]
    fn jitter_overrides_apply_only_to_the_selected_backend() {
        let j = [0.25, -0.5];
        for ngx in [None, Some(false), Some(true)] {
            for local in [false, true] {
                for (fsr, xess) in [(true, false), (false, true), (false, false)] {
                    let parsed = super::signed_jitter(j, super::dlss_negates(fsr, xess, ngx));
                    let actual = super::signed_jitter(parsed, xess && local);
                    let flip = if xess { local } else { !fsr && ngx == Some(true) };
                    assert_eq!(actual, if flip { [-0.25, 0.5] } else { j });
                }
            }
        }
    }

    use super::{
        Console, DLSS, Duration, FSR, Instant, Mutex, OWN, QUALITY, SrBackoff, XESS,
        feature_request, scaled_size, native_allowed, perf_quality,
        resolved_scale, sanitize_pre_exposure,
    };

    #[test]
    fn unavailable_reports_only_the_selected_runtime_error() {
        use super::{DEFAULT, OnceLock, unavailable};
        let errors = ["ngx", "ffx", "intel"].map(|s| OnceLock::from(s.to_owned()));
        for (backend, detail) in [(DLSS, "DLSS: ngx"), (FSR, "FSR: ffx"), (XESS, "XeSS: intel")] {
            assert_eq!(unavailable(backend, "none", &errors), format!("Not there: none. {detail}."));
        }
        for backend in [DEFAULT, OWN, 4] {
            assert_eq!(unavailable(backend, "none", &errors), "Not there: none.");
        }
        assert_eq!(unavailable(DLSS, "no hooks", &[OnceLock::new()]), "Not there: no hooks.");
    }

    #[test]
    fn frame_history_forwards_the_evaluated_reset_across_gaps_and_switches() {
        use super::{AtomicU64, evaluate_with_history};
        let sr = AtomicU64::new(0);
        let rr = AtomicU64::new(0);
        // The caller supplies the title reset or a change of mode. A gap
        // in this feature's dispatch numbers can also force a reset.
        for (feature, dispatch, requested, expected) in [
            (&sr, 1, false, false),
            (&sr, 2, false, false),
            (&sr, 4, false, true),
            (&sr, 5, false, false),
            (&sr, 6, true, true),
            (&rr, 7, true, true),
            (&rr, 8, false, false),
            (&sr, 9, true, true),
            (&sr, 10, false, false),
        ] {
            let published = evaluate_with_history(feature, dispatch, requested, |reset| {
                assert_eq!(reset, expected, "NGX dispatch {dispatch}");
                1
            });
            assert_eq!(published, Ok(expected), "generation dispatch {dispatch}");
        }
    }

    #[test]
    fn frame_history_only_publishes_the_successful_fallback() {
        use super::{AtomicU64, evaluate_with_history};
        const FAILED: u32 = 0xBAD0_0001;
        // A failed switch away from continuous SR must not reset SR.
        // Conversely, falling back from continuous RR must reset SR.
        for was_rr in [false, true] {
            let rr = AtomicU64::new(if was_rr { 5 } else { 4 });
            let sr = AtomicU64::new(if was_rr { 4 } else { 5 });
            let attempt = evaluate_with_history(&rr, 6, !was_rr, |reset| {
                assert_eq!(reset, !was_rr);
                FAILED
            });
            assert_eq!(attempt, Err(FAILED));
            assert_eq!(evaluate_with_history(&sr, 6, was_rr, |_| 1), Ok(was_rr));
            assert_eq!(evaluate_with_history(&sr, 7, false, |_| 1), Ok(false));
        }
        let sr = AtomicU64::new(5);
        assert_eq!(evaluate_with_history(&sr, 6, false, |_| FAILED), Err(FAILED));
        assert_eq!(evaluate_with_history(&sr, 7, false, |_| 1), Ok(true));
    }

    #[test]
    fn reactive_mask_missing_or_invalid_does_not_bind_or_transition() {
        // None covers an opt-out, null resource or absent host copy. The
        // unsupported state must not accidentally turn into COMMON.
        for state in [None, Some(0), Some(1 << 7), Some(1 << 6), Some(0x8000_0004), Some(2 | 4)] {
            let (input, restore) = super::reactive_input::<u32, _>(
                state,
                false,
                |_, _| panic!("unexpected barrier"),
                || panic!("unexpected input"),
            );
            assert_eq!(input, None);
            assert!(restore.is_none());
        }
    }

    #[test]
    fn reactive_mask_alias_keeps_the_copy_destination_in_common() {
        let (input, restore) = super::reactive_input(
            Some(crate::ffx::STATE_UNORDERED_ACCESS),
            true,
            |_, _| panic!("producer state does not apply to the alias"),
            || Some(7),
        );
        assert_eq!(input, Some(7));
        assert!(restore.is_none());
    }

    #[test]
    fn reactive_mask_compute_read_needs_no_transition() {
        for state in [4, 4 | 8, 4 | 16] {
            let (input, restore) = super::reactive_input(
                Some(state),
                false,
                |_, _| panic!("unexpected barrier"),
                || Some(7),
            );
            assert_eq!(input, Some(7));
            assert!(restore.is_none());
        }
    }

    #[test]
    fn reactive_mask_scopes_both_evaluations_and_restores_on_early_exit() {
        use std::cell::RefCell;
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Step { Barrier(u32, u32), Lookup, Rr, Sr }
        use Step::*;
        for (state, before) in [(1, 0), (2, 8), (8, 0x80), (16, 0x800), (32, 0x400), (256, 4), (512, 0x10)] {
            for (found, rr_ok, sr_ready) in [(false, false, false), (true, true, false), (true, false, false), (true, false, true)] {
                let trace = RefCell::new(Vec::new());
                let execute = || {
                    let (input, restore) = super::reactive_input(
                        Some(state),
                        false,
                        |from, to| trace.borrow_mut().push(Barrier(from, to)),
                        || {
                            trace.borrow_mut().push(Lookup);
                            found.then_some(7)
                        },
                    );
                    if !found {
                        assert_eq!(input, None);
                        assert!(restore.is_none());
                        return;
                    }
                    assert_eq!(input, Some(7));
                    trace.borrow_mut().push(Rr);
                    if !rr_ok {
                        if !sr_ready {
                            return; // failure to create the fallback feature
                        }
                        trace.borrow_mut().push(Sr);
                    }
                    drop(restore);
                };
                execute();
                let mut expected = vec![Barrier(before, 0x40), Lookup];
                if found { expected.push(Rr); }
                if sr_ready { expected.push(Sr); }
                expected.push(Barrier(0x40, before));
                assert_eq!(trace.into_inner(), expected);
            }
        }
    }

    #[test]
    fn auto_follows_the_profile_and_explicit_scales_survive_switches() {
        use super::{ASKED_SCALE, DEFAULT, Relaxed, TAKEN, ask_scale, render_size, request_for, upscaler_of};
        // Keep the process-wide console, live selection and mip bias private.
        const CHILD: &str = "LARP_TEST_UPSCALER_PROFILES";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
                .env(CHILD, "1")
                .output().unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success() && stdout.contains("1 passed;"), "{stdout}{}", String::from_utf8_lossy(&output.stderr));
            return;
        }
        assert_eq!(ASKED_SCALE.load(Relaxed), DEFAULT);
        for backend in [DLSS, FSR, XESS] {
            for console in [Console::SeriesX, Console::SeriesS, Console::SeriesX] {
                crate::console::set(console);
                let series_s = console == Console::SeriesS;
                // Supply an available backend without loading a vendor runtime.
                let take = || {
                    let selection = request_for(console, backend, ASKED_SCALE.load(Relaxed), Some((1920, 1080)));
                    assert_eq!(upscaler_of(selection), backend);
                    TAKEN.store(selection, Relaxed);
                    f32::from_bits(selection as u32)
                };
                assert_eq!(take(), QUALITY);
                let (w, h, expected) = if series_s {
                    (1920, 1080, (1280, 720))
                } else {
                    (3840, 2160, (2560, 1440))
                };
                assert_eq!(render_size(w, h), expected);
                for explicit in [0.77, 2.0 / 3.0, 0.58, 1.0 / 3.0, 0.5] {
                    ask_scale(Some(explicit));
                    assert_eq!(take(), explicit as f32);
                }
                assert_eq!(render_size(1920, 1080), (960, 544));
                assert_eq!(render_size(3440, 1440), (1728, 720));
                if backend == DLSS {
                    ask_scale(Some(1.0));
                    assert_eq!(take(), 1.0);
                }
                ask_scale(None);
                assert_eq!(take(), QUALITY);
                assert_eq!(render_size(w, h), expected);
            }
        }
    }

    #[test]
    fn the_fsr_version_is_part_of_what_is_taken_with_fsr_alone() {
        use super::{FSR_3_1, NOT_TAKEN, upscaler_of, with_fsr_version};
        for backend in [OWN, DLSS, FSR, XESS] {
            let request = super::request_for(Console::SeriesX, backend, super::DEFAULT, None);
            assert_eq!(with_fsr_version(request, false), request);
            let three = with_fsr_version(request, true);
            // A difference is what has the title asked for its frame reset.
            assert_eq!(three != request, backend == FSR, "{backend}");
            assert_eq!(three & FSR_3_1 != 0, backend == FSR);
            assert_eq!((upscaler_of(three), three as u32), (backend, request as u32));
            assert_ne!(three, NOT_TAKEN);
        }
    }

    #[test]
    fn both_profiles_default_to_quality_not_performance() {
        for console in [Console::SeriesS, Console::SeriesX] {
            assert_eq!(super::default_scale(console), QUALITY);
            for backend in [DLSS, FSR, XESS] {
                let selection = super::request_for(console, backend, super::DEFAULT, Some((1920, 1080)));
                assert_eq!(f32::from_bits(selection as u32), QUALITY, "{console:?} {backend}");
            }
        }
    }

    #[test]
    fn taau_ignores_host_modes_even_across_profile_changes() {
        let own = super::request_for(Console::SeriesX, OWN, super::DEFAULT, None);
        assert_eq!(super::upscaler_of(own), OWN);
        assert_eq!(super::dlss_mip_scale(own, None), None);
        for console in [Console::SeriesS, Console::SeriesX] {
            for bits in [super::DEFAULT, QUALITY.to_bits(), 0.5_f32.to_bits(), 1.0_f32.to_bits()] {
                assert_eq!(super::request_for(console, OWN, bits, Some((1920, 1080))), own);
            }
        }
    }

    #[test]
    fn aligned_dlss_sizes_and_ngx_modes_do_not_depend_on_capacity() {
        for (scale, expected, mode) in [
            (1.0, (1920, 1080), 5), (0.77, (1472, 832), 2), (QUALITY, (1280, 720), 2),
            (0.58, (1120, 624), 1), (0.5, (960, 544), 0), (1.0 / 3.0, (640, 368), 3),
        ] {
            let (w, h) = scaled_size(1920, 1080, scale, DLSS);
            assert_eq!((w, h), expected);
            for console in [Console::SeriesS, Console::SeriesX] {
                let request = feature_request(console, Some((1920, 1080)), [1920, 1088], [w as u32, h as u32], [1920, 1080], true);
                assert_eq!(request.quality, mode);
                assert_eq!(request.render, [1920, 1080]);
            }
        }
        for backend in [FSR, XESS] {
            assert_eq!(scaled_size(1920, 1080, 0.5, backend), (960, 544));
        }
    }

    #[test]
    fn scaled_reflection_buffers_have_no_partial_tiles() {
        assert_eq!(scaled_size(3440, 1440, 0.58, DLSS), (2000, 832));
        assert_eq!(scaled_size(2560, 1440, 0.58, DLSS), (1488, 832));
        assert_eq!(scaled_size(3440, 1440, 0.6003, DLSS), (2064, 864));
        for (width, height) in [(1920, 1080), (2560, 1440), (3440, 1440), (3840, 2160)] {
            for scale in [0.77, QUALITY, 0.58, 0.5, 1.0 / 3.0] {
                let (w, h) = scaled_size(width, height, scale, DLSS);
                assert_eq!((w % 16, h % 16), (0, 0));
                assert!(w <= width && h <= height);
            }
            assert_eq!(scaled_size(width, height, 1.0, DLSS), (width, height));
        }
    }

    #[test]
    fn overlay_reads_one_complete_dispatch() {
        let sizes = [1707, 960, 2560, 1440];
        assert_eq!(super::unpack_sizes(super::pack_sizes(sizes)), sizes);
        assert_eq!(super::pack_sizes([1920, 0, 1920, 1080]), 0);
        assert_eq!(super::pack_sizes([65536, 720, 1920, 1080]), 0);
    }

    #[test]
    fn series_s_native_requires_checked_pools_dlss_and_an_exact_supported_output() {
        let s = Console::SeriesS;
        for (w, h) in [(1280, 720), (1280, 800), (1664, 936), (1680, 1050), (1920, 1080), (1920, 1200), (2560, 1440)] {
            assert_eq!(resolved_scale(1.0, s, DLSS, Some((w, h))), 1.0);
            assert_eq!(scaled_size(w as i32, h as i32, 1.0, DLSS), (w as i32, h as i32));
        }
        for output in [None, Some((0, 0)), Some((2560, 1600)), Some((3840, 2160))] {
            assert!(!native_allowed(s, DLSS, output));
            assert_eq!(resolved_scale(1.0, s, DLSS, output), QUALITY);
        }
        let ok = Some((1280, 720));
        for backend in [OWN, FSR, XESS] {
            assert_eq!(resolved_scale(1.0, s, backend, ok), QUALITY);
        }
        for scale in [0.98, 0.99] {
            assert_eq!(resolved_scale(scale, s, DLSS, ok), QUALITY);
        }
        for scale in [0.77, QUALITY, 0.58, 0.5, 1.0 / 3.0] {
            assert_eq!(resolved_scale(scale, s, DLSS, None), scale);
        }
        assert_eq!(resolved_scale(1.0, Console::SeriesX, DLSS, None), 1.0);
        assert_eq!(resolved_scale(1.0, Console::SeriesX, FSR, None), 1.0);
    }

    #[test]
    fn series_s_ngx_does_not_infer_dlaa_from_capacity_or_width_alone() {
        let output = [1280, 720];
        for render in [[1280, 704], [1264, 720], [848, 480]] {
            let request = feature_request(Console::SeriesS, Some((1280, 720)), output, render, output, false);
            assert_eq!(request.quality, 2);
        }
        for budget in [None, Some((1280, 800))] {
            let request = feature_request(Console::SeriesS, budget, output, output, output, false);
            assert_eq!(request.quality, 2);
        }
    }

    #[test]
    fn early_mip_scale_tracks_only_dlss_then_uses_the_aligned_width() {
        let selected = |backend: u32| (u64::from(backend) << super::UPSCALER_SHIFT) | u64::from(QUALITY.to_bits());
        assert_eq!(super::dlss_mip_scale(selected(DLSS), None), Some(QUALITY));
        let measured = 848.0 / 1280.0;
        assert_eq!(super::dlss_mip_scale(selected(DLSS), Some(measured)), Some(measured));
        for invalid in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(super::dlss_mip_scale(selected(DLSS), Some(invalid)), None);
        }
        for backend in [OWN, FSR, XESS] {
            assert_eq!(super::dlss_mip_scale(selected(backend), None), None);
            assert_eq!(super::dlss_mip_scale(selected(backend), Some(measured)), None);
        }
    }

    #[test]
    fn late_rr_creation_only_prepares_a_vacant_non_refused_sr_request() {
        let output = [1920, 1080];
        let sr = feature_request(Console::SeriesX, None, output, [1280, 720], output, true);
        for packed in [true, false] {
            let rr = super::FeatureRequest { packed: Some(packed), ..sr };
            assert!(super::standby_request(rr, false, None) == Some(sr));
            assert!(super::standby_request(rr, true, None).is_none());
            assert!(super::standby_request(rr, false, Some(sr)).is_none());
            let other = super::FeatureRequest { quality: 0, ..sr };
            let refused = Some(other);
            assert!(super::standby_request(rr, false, refused) == Some(sr));
            let mut slot = super::FeatureSlot { refused, ..Default::default() };
            slot.install_standby(&None);
            assert!(slot.feature.is_none() && slot.refused == refused);
            slot.install_standby(&Some(std::sync::Arc::new(sr)));
            assert!(slot.feature.as_deref() == Some(&sr));
            assert!(super::standby_request(other, false, slot.refused).is_none());
        }
    }

    #[test]
    fn ray_reconstruction_has_at_least_32_jitter_positions() {
        use super::jitter_phases;
        // Quality, Ultra Quality, Native (DLAA).
        for render in [1707, 1971, 2560] {
            assert_eq!(jitter_phases(render, 2560, true), 32, "{render}");
            assert!(jitter_phases(render, 2560, false) < 32, "{render}");
        }
        assert_eq!(jitter_phases(2560, 2560, false), 8);
        // Ultra Performance has more already.
        assert_eq!(jitter_phases(853, 2560, true), jitter_phases(853, 2560, false));
        assert!(jitter_phases(853, 2560, true) > 32);
    }

    #[test]
    fn ray_reconstruction_never_has_auto_exposure_and_sr_is_as_before() {
        use super::{
            DLSS_AUTO_EXPOSURE, FFX_DEPTH_INVERTED, FFX_HDR, FeatureRequest, creation_flags, feature_matches,
        };
        let flags = FFX_HDR | FFX_DEPTH_INVERTED;
        let without = creation_flags(flags, false, false);
        assert_eq!(without & DLSS_AUTO_EXPOSURE, 0);
        assert_eq!(creation_flags(flags, true, false), without | DLSS_AUTO_EXPOSURE);
        assert_eq!([creation_flags(flags, true, true), creation_flags(flags, false, true)], [without; 2]);
        // An SR feature without it is made again for a frame that needs it; an
        // RR feature is not, or it would be at every frame.
        let feature = dummy_feature(TEST_ASKED.render, TEST_ASKED.output);
        let wanted = FeatureRequest { auto_exposure: true, ..TEST_ASKED };
        assert!(!feature_matches(&feature, TEST_ASKED.render, wanted));
        let mut rr = dummy_feature(TEST_ASKED.render, TEST_ASKED.output);
        rr.packed = Some(true);
        assert!(feature_matches(&rr, TEST_ASKED.render, FeatureRequest { packed: Some(true), ..wanted }));
        assert!(!feature_matches(&rr, TEST_ASKED.render, wanted), "not for SR");
    }

    #[test]
    fn a_feature_made_ahead_is_the_one_the_dispatch_asks_for() {
        use super::{FFX_AUTO_EXPOSURE, FeatureRequest, feature_matches, request_ahead};
        let made = |r: FeatureRequest| {
            let mut feature = dummy_feature(r.render, r.output);
            (feature.quality, feature.auto_exposure, feature.packed) = (r.quality, r.auto_exposure, r.packed);
            feature
        };
        let output = [3840, 2160];
        for (console, native) in [(Console::SeriesX, None), (Console::SeriesS, None), (Console::SeriesS, Some((3840, 2160)))] {
            for render in [[3840, 2160], [2960, 1664], [2560, 1440], [2240, 1264], [1920, 1080], [1280, 720]] {
                for flags in [0, FFX_AUTO_EXPOSURE] {
                    let ahead = request_ahead(console, native, flags, render, output);
                    let asked = |auto_exposure| feature_request(console, native, render, render, output, auto_exposure);
                    let first = asked(flags != 0);
                    assert!(ahead == first, "{render:?}");
                    for packed in [None, Some(false), Some(true)] {
                        let (ahead, first) = (FeatureRequest { packed, ..ahead }, FeatureRequest { packed, ..first });
                        assert!(feature_matches(&made(ahead), render, first));
                    }
                    // No flag and no exposure texture: made again at the dispatch.
                    assert_eq!(feature_matches(&made(ahead), render, asked(true)), flags != 0);
                }
            }
        }
        // The title renders smaller than it said, of another mode.
        let ahead = request_ahead(Console::SeriesX, None, FFX_AUTO_EXPOSURE, [2560, 1440], output);
        let smaller = feature_request(Console::SeriesX, None, [2560, 1440], [1920, 1080], output, true);
        assert!(!feature_matches(&made(ahead), [1920, 1080], smaller));
    }

    #[test]
    fn a_context_that_goes_leaves_a_feature_being_made_ahead_to_its_maker() {
        use std::sync::Arc;
        let slot = Mutex::new(super::FeatureSlot::<u32>::default());
        assert!(super::take_feature(&slot).is_none());
        {
            let mut making = slot.lock().unwrap();
            making.feature = Some(Arc::new(7));
            assert!(super::take_feature(&slot).is_none());
        }
        assert_eq!(super::take_feature(&slot).as_deref(), Some(&7));
        assert!(slot.lock().unwrap().feature.is_none());
    }

    #[test]
    fn a_feature_is_made_ahead_only_with_room_on_the_card() {
        use super::{AHEAD_ROOM, room_ahead};
        let figures = |budget, used| Some(crate::cardmem::Figures { budget, system: budget, used });
        let budget = 14 << 30;
        assert!(room_ahead(figures(budget, budget - AHEAD_ROOM)));
        assert!(!room_ahead(figures(budget, budget - AHEAD_ROOM + 1)));
        assert!(!room_ahead(figures(budget, budget + 1)));
        assert!(!room_ahead(figures(0, 0)) && !room_ahead(None));
    }

    fn dummy_feature(render: [u32; 2], output: [u32; 2]) -> super::Feature {
        super::Feature {
            handle: 0,
            params: 0,
            render,
            output,
            quality: 2,
            auto_exposure: false,
            packed: None,
            preset: 0,
            last_evaluated: super::AtomicU64::new(0),
            idle_release: super::AtomicBool::new(false),
        }
    }

    const TEST_ASKED: super::FeatureRequest = super::FeatureRequest {
        render: [2560, 1440],
        output: [3840, 2160],
        quality: 2,
        auto_exposure: false,
        packed: None,
    };

    const TEST_RESIZED: super::FeatureRequest = super::FeatureRequest {
        render: [1920, 1080],
        ..TEST_ASKED
    };

    struct TestCtx<'a> {
        slot: Mutex<super::FeatureSlot>,
        backoff: &'a Mutex<SrBackoff>,
        dispatches: std::cell::Cell<u64>,
    }

    impl<'a> TestCtx<'a> {
        fn empty(backoff: &'a Mutex<SrBackoff>) -> Self {
            Self { slot: Mutex::new(super::FeatureSlot::default()), backoff, dispatches: std::cell::Cell::new(0) }
        }

        fn resident(backoff: &'a Mutex<SrBackoff>) -> Self {
            Self {
                slot: Mutex::new(super::FeatureSlot {
                    feature: Some(std::sync::Arc::new(dummy_feature(TEST_ASKED.render, TEST_ASKED.output))),
                    refused: None,
                    idle: super::SrIdle::default(),
                }),
                backoff,
                dispatches: std::cell::Cell::new(0),
            }
        }

        fn next(&self) -> u64 {
            self.dispatches.set(self.dispatches.get() + 1);
            self.dispatches.get()
        }

        fn rr(&self, enabled: bool) -> Option<(std::sync::Arc<super::Feature>, u32)> {
            self.rr_in(enabled, super::SrRoom::Release)
        }

        fn rr_in(&self, enabled: bool, room: super::SrRoom) -> Option<(std::sync::Arc<super::Feature>, u32)> {
            super::detach_idle_sr(&self.slot, self.backoff, enabled, room, self.next())
        }

        fn rr_frames(&self, enabled: bool, frames: u32) -> u32 {
            self.rr_frames_in(super::SrRoom::Release, enabled, frames)
        }

        fn rr_frames_in(&self, room: super::SrRoom, enabled: bool, frames: u32) -> u32 {
            (0..frames).map(|_| u32::from(self.rr_in(enabled, room).is_some())).sum()
        }

        fn until_release(&self, limit: u32) -> Option<u32> {
            (1..=limit).find(|_| self.rr(true).is_some())
        }

        fn sr_at(&self, dispatch: u64, now: Instant, asked: super::FeatureRequest, made: bool) -> Option<super::SrRecreate> {
            let mut slot = self.slot.lock().unwrap();
            super::sr_dispatched(&mut slot, dispatch);
            if slot.feature.is_some() || slot.refused == Some(asked) {
                return None;
            }
            let made = made.then(|| std::sync::Arc::new(dummy_feature(asked.render, asked.output)));
            super::install(&mut slot, false, asked, made, self.backoff, || now).1
        }

        fn sr(&self, now: Instant, asked: super::FeatureRequest, made: bool) -> Option<super::SrRecreate> {
            let dispatch = self.next();
            self.sr_at(dispatch, now, asked, made)
        }

        fn resident_now(&self) -> bool {
            self.slot.lock().unwrap().feature.is_some()
        }
    }

    #[test]
    fn an_idle_sr_is_released_before_rr_is_made_and_an_in_flight_sr_defers_rr() {
        use std::sync::Arc;
        use super::{SR_DRAIN_MOST_DISPATCHES, SrHandoff, hand_off_sr, sr_still_draining};
        let mut feature = Some(Arc::new(7u32));
        let mut draining = None;
        let SrHandoff::Clear(Some(idle)) = hand_off_sr(&mut feature, &mut draining, 1) else {
            panic!("an idle SR is handed back to release before RR is made");
        };
        assert_eq!(Arc::strong_count(&idle), 1);
        assert!(feature.is_none() && draining.is_none());

        let sr = Arc::new(8u32);
        let held_by_submitted_list = Arc::clone(&sr);
        let mut feature = Some(sr);
        let SrHandoff::Draining(Some(retiring)) = hand_off_sr(&mut feature, &mut draining, 10) else {
            panic!("an SR a submitted list holds defers RR");
        };
        assert!(feature.is_none());
        drop(retiring);
        assert!(matches!(hand_off_sr(&mut feature, &mut draining, 11), SrHandoff::Draining(None)));
        assert!(sr_still_draining(&draining, 11), "no SR is made again while the old one drains");
        assert_eq!(Arc::strong_count(&held_by_submitted_list), 1);
        drop(held_by_submitted_list);
        assert!(!sr_still_draining(&draining, 12));
        assert!(matches!(hand_off_sr(&mut feature, &mut draining, 12), SrHandoff::Clear(None)));
        assert!(draining.is_none());

        let sr = Arc::new(9u32);
        let _held_forever = Arc::clone(&sr);
        let mut feature = Some(sr);
        let mut draining = None;
        assert!(matches!(hand_off_sr(&mut feature, &mut draining, 100), SrHandoff::Draining(Some(_))));
        assert!(sr_still_draining(&draining, 100 + SR_DRAIN_MOST_DISPATCHES - 1));
        assert!(!sr_still_draining(&draining, 100 + SR_DRAIN_MOST_DISPATCHES));
        assert!(matches!(hand_off_sr(&mut feature, &mut draining, 100 + SR_DRAIN_MOST_DISPATCHES), SrHandoff::Clear(None)));
    }

    #[test]
    fn rr_idle_grace_keeps_rr_resident_except_on_tight_vram_at_native() {
        assert_eq!(super::rr_idle_grace(false), 300);
        assert_eq!(super::rr_idle_grace(true), 8);
        assert!(super::vram_tight_for([3840, 2160], [3840, 2160], 16_303));
        assert!(super::vram_tight_for([3456, 1944], [3840, 2160], 12_282));
        assert!(!super::vram_tight_for([3840, 2160], [3840, 2160], 32_607), "a 32 GiB card is never tight");
        assert!(!super::vram_tight_for([2560, 1440], [3840, 2160], 16_303), "Quality mode is not near native");
        assert!(!super::vram_tight_for([3840, 2160], [3840, 2160], 0), "unknown VRAM keeps the long grace");
    }

    #[test]
    fn idle_rr_detaches_on_mode_switch_or_after_sr_fallback_grace() {
        use std::sync::Arc;
        use super::{Relaxed, detach_idle_rr, rr_idle_grace};
        let slot = Mutex::new(super::FeatureSlot {
            feature: Some(Arc::new(dummy_feature([2560, 1440], [3840, 2160]))),
            refused: None,
            idle: super::SrIdle::default(),
        });
        let grace = rr_idle_grace(false);
        for _ in 1..grace {
            assert!(detach_idle_rr(&slot, true, false, grace).is_none());
        }
        let detached = detach_idle_rr(&slot, true, false, grace).expect("RR detached at grace");
        assert!(detached.idle_release.load(Relaxed));
        assert!(slot.lock().unwrap().feature.is_none());

        slot.lock().unwrap().feature = Some(detached);
        assert!(detach_idle_rr(&slot, false, true, grace).is_some());
        assert!(slot.lock().unwrap().feature.is_none());
    }

    #[test]
    fn rr_creation_keeps_pinned_or_roomy_sr_resident_unless_tight_or_pressed() {
        use super::{SrRoom, sr_hand_off_on_rr_create};
        let backoff = Mutex::new(SrBackoff::new());
        assert!(!sr_hand_off_on_rr_create(&backoff, false, SrRoom::Resident));
        assert!(sr_hand_off_on_rr_create(&backoff, false, SrRoom::Release));
        assert!(sr_hand_off_on_rr_create(&backoff, true, SrRoom::Resident));
        backoff.lock().unwrap().pinned = true;
        assert!(!sr_hand_off_on_rr_create(&backoff, false, SrRoom::Release));
        assert!(sr_hand_off_on_rr_create(&backoff, true, SrRoom::Release));
        assert!(sr_hand_off_on_rr_create(&backoff, false, SrRoom::Pressed));
    }

    #[test]
    fn rr_frames_release_idle_sr_at_escalating_grace_and_pin_within_60s() {
        let backoff = Mutex::new(SrBackoff::new());
        let ctx = TestCtx::resident(&backoff);
        let start = Instant::now();
        assert_eq!(ctx.rr_frames(true, 179), 0);
        let (feature, grace) = ctx.rr(true).unwrap();
        assert_eq!(grace, 180);
        assert!(feature.idle_release.load(super::Relaxed));
        assert!(!ctx.resident_now());
        assert!(ctx.slot.lock().unwrap().idle.released);
        // Failed creation keeps the released marker and does not step grace.
        assert_eq!(ctx.sr(start, TEST_ASKED, false), None);
        assert_eq!(backoff.lock().unwrap().grace(), 180);
        assert_eq!(ctx.sr(start + Duration::from_secs(1), TEST_RESIZED, true), Some(super::SrRecreate::Stepped { grace: 600 }));
        assert_eq!(ctx.until_release(10_000), Some(600));
        assert_eq!(ctx.sr(start + Duration::from_secs(20), TEST_ASKED, true), Some(super::SrRecreate::Stepped { grace: 1800 }));
        assert_eq!(ctx.until_release(10_000), Some(1800));
        assert_eq!(ctx.sr(start + Duration::from_secs(40), TEST_ASKED, true), Some(super::SrRecreate::Pinned));
        assert!(backoff.lock().unwrap().pinned);
        assert_eq!(ctx.rr_frames(true, 100_000), 0);
        assert!(ctx.resident_now());
        assert!(ctx.rr_in(true, super::SrRoom::Pressed).is_some(), "pressure overrides the session pin");
        assert!(!ctx.resident_now());
    }

    #[test]
    fn sr_recreates_more_than_60s_apart_never_pin_and_step_stops_at_1800() {
        let backoff = Mutex::new(SrBackoff::new());
        let ctx = TestCtx::resident(&backoff);
        let start = Instant::now();
        for at in [0, 61, 122, 183, 244] {
            assert!(ctx.until_release(10_000).is_some());
            assert!(matches!(ctx.sr(start + Duration::from_secs(at), TEST_ASKED, true), Some(super::SrRecreate::Stepped { .. })));
        }
        assert!(!backoff.lock().unwrap().pinned);
        assert_eq!(ctx.until_release(10_000), Some(1800));

        let mut edge = SrBackoff::new();
        edge.recreated(start);
        edge.recreated(start + Duration::from_secs(30));
        assert_eq!(edge.recreated(start + Duration::from_secs(60)), Some(super::SrRecreate::Pinned));
        let mut past = SrBackoff::new();
        past.recreated(start);
        past.recreated(start + Duration::from_secs(30));
        assert!(matches!(past.recreated(start + Duration::from_secs(61)), Some(super::SrRecreate::Stepped { .. })));
        assert!(!past.pinned);
    }

    #[test]
    fn sr_evaluation_and_earlier_rr_dispatch_never_advance_idle_count() {
        let backoff = Mutex::new(SrBackoff::new());
        let ctx = TestCtx::empty(&backoff);
        let earlier = ctx.next();
        let later = ctx.next();
        assert_eq!(ctx.sr_at(later, Instant::now(), TEST_ASKED, true), None);
        assert!(super::detach_idle_sr(&ctx.slot, &backoff, true, super::SrRoom::Release, earlier).is_none());
        assert!(super::detach_idle_sr(&ctx.slot, &backoff, true, super::SrRoom::Release, later).is_none());
        assert_eq!(ctx.slot.lock().unwrap().idle.frames, 0);
        assert_eq!(ctx.rr_frames_in(super::SrRoom::Resident, true, 10_000), 0);
        assert_eq!(ctx.rr_frames_in(super::SrRoom::Release, true, 179), 0);
        assert_eq!(ctx.sr(Instant::now(), TEST_ASKED, true), None);
        assert_eq!(ctx.slot.lock().unwrap().idle.frames, 0);
        assert_eq!(ctx.until_release(10_000), Some(180));
    }

    #[test]
    fn sr_room_requires_over_14_gib_verified_headroom_and_no_low_memory_or_tight_dlaa() {
        use super::{Headroom, SrRoom, sr_room, vram_tight_for};
        use crate::cardmem::Figures;
        const GIB: u64 = 1 << 30;
        let card = |budget: u64, used: u64| Figures { budget, system: budget, used };
        let roomy = card(32 * GIB, 16 * GIB);
        assert_eq!(Headroom::of(None), Headroom::Unreported);
        assert_eq!(Headroom::of(Some(card(0, 16 * GIB))), Headroom::Unreported);
        assert_eq!(Headroom::of(Some(card(32 * GIB, 0))), Headroom::Unreported);
        assert_eq!(Headroom::of(Some(roomy)), Headroom::Clear);
        assert_eq!(Headroom::of(Some(card(32 * GIB, roomy.target() - roomy.reserve() - 1))), Headroom::Clear);
        assert_eq!(Headroom::of(Some(card(32 * GIB, roomy.target() - roomy.reserve()))), Headroom::NearTarget);
        assert_eq!(Headroom::of(Some(card(32 * GIB, roomy.target() + 1))), Headroom::PastTarget);

        for (low_memory, dedicated_mib, headroom, tight, room) in [
            (false, 32_187, Headroom::Clear, false, SrRoom::Resident),
            (false, 16_303, Headroom::Clear, false, SrRoom::Resident),
            (false, 14_337, Headroom::Clear, false, SrRoom::Resident),
            (false, 14_336, Headroom::Clear, false, SrRoom::Release),
            (false, 12_282, Headroom::Clear, false, SrRoom::Release),
            (false, 8_188, Headroom::Clear, false, SrRoom::Release),
            (false, 0, Headroom::Clear, false, SrRoom::Release),
            (true, 32_187, Headroom::Clear, false, SrRoom::Release),
            (false, 32_187, Headroom::NearTarget, false, SrRoom::Release),
            (false, 32_187, Headroom::Unreported, false, SrRoom::Release),
            (false, 16_303, Headroom::Clear, true, SrRoom::Release),
            (false, 32_187, Headroom::PastTarget, false, SrRoom::Pressed),
            (true, 32_187, Headroom::PastTarget, false, SrRoom::Pressed),
            (false, 12_282, Headroom::PastTarget, false, SrRoom::Pressed),
            (false, 16_303, Headroom::PastTarget, true, SrRoom::Pressed),
        ] {
            assert_eq!(sr_room(low_memory, dedicated_mib, headroom, tight), room);
        }
        assert_eq!(sr_room(false, 16_303, Headroom::Clear, vram_tight_for([3840, 2160], [3840, 2160], 16_303)), SrRoom::Release);
        assert_eq!(sr_room(false, 16_303, Headroom::Clear, vram_tight_for([2560, 1440], [3840, 2160], 16_303)), SrRoom::Resident);
    }

    #[test]
    fn idle_release_and_low_memory_flags_match_lmb_defaults() {
        use std::ffi::OsStr;
        for value in [None, Some(""), Some("1"), Some("on"), Some("true"), Some("yes"), Some("maybe")] {
            assert!(super::sr_idle_release_flag(value.map(OsStr::new)), "{value:?}");
        }
        for value in ["0", "off", "false", "no", " OFF ", "No"] {
            assert!(!super::sr_idle_release_flag(Some(OsStr::new(value))), "{value:?}");
        }
        for value in ["1", "on", "true", "yes", " ON ", "Yes"] {
            assert!(super::low_memory_flag(Some(OsStr::new(value))), "{value:?}");
        }
        for value in [None, Some(""), Some("0"), Some("off"), Some("auto"), Some("maybe")] {
            assert!(!super::low_memory_flag(value.map(OsStr::new)), "{value:?}");
        }
    }

    #[test]
    fn reap_completed_leases_releases_only_after_two_frames_and_submission_completion() {
        use std::sync::Arc;
        use super::{FeatureLeaseEntry, reap_completed_leases_in};
        let feature = Arc::new(42u32);
        let weak = Arc::downgrade(&feature);
        let lease = Arc::new(Mutex::new(Some(feature)));
        let list_holder = Arc::clone(&lease);
        let mut leases = vec![FeatureLeaseEntry { frame: 10, started_after: u64::MAX, lease }];

        // Before frame 12, started_after stays unstamped and lease stays alive.
        assert!(reap_completed_leases_in(&mut leases, 11, (5, 5)).is_empty());
        assert_eq!(leases.len(), 1);
        assert_eq!(leases[0].started_after, u64::MAX);

        // At frame 12, started_after is stamped to 7; not yet finished at 6.
        assert!(reap_completed_leases_in(&mut leases, 12, (7, 6)).is_empty());
        assert_eq!(leases.len(), 1);
        assert_eq!(leases[0].started_after, 7);

        // At finished == 7, the lease is reaped and the feature handed back to retire.
        let released = reap_completed_leases_in(&mut leases, 12, (8, 7));
        assert!(leases.is_empty());
        assert_eq!(released.len(), 1);
        assert!(list_holder.lock().unwrap().is_none());
        drop(released);
        assert!(weak.upgrade().is_none());

        // Dropped list holders are pruned cleanly even before completion.
        let dropped_lease = Arc::new(Mutex::new(Some(Arc::new(99u32))));
        let mut leases = vec![FeatureLeaseEntry { frame: 20, started_after: 50, lease: dropped_lease }];
        assert!(reap_completed_leases_in(&mut leases, 20, (50, 49)).is_empty());
        assert!(leases.is_empty());
    }

    #[test]
    fn sr_standby_resumes_after_flip_window_and_keeps_budget_checks() {
        let start = Instant::now();
        let gb = 1u64 << 30;
        let allowed = |released_at, ms, used| {
            let mut backoff = SrBackoff::new();
            backoff.released_at = released_at;
            super::should_prewarm_sr(11 * gb, used, false, start + Duration::from_millis(ms), &Mutex::new(backoff))
        };
        assert!(allowed(None, 0, 9 * gb));
        assert!(!allowed(Some(start), 59_999, 9 * gb));
        assert!(allowed(Some(start), 60_000, 9 * gb));
        assert!(!allowed(Some(start), 60_000, 9 * gb + 1));
    }

    #[test]
    fn sr_explicit_overrides_parse_and_standby_room_holds() {
        for (value, keep) in [
            ("1", true), (" true ", true), ("ON", true), ("Yes", true),
            ("0", false), ("False", false), ("off", false), (" no ", false),
        ] {
            assert_eq!(super::sr_override(value), Some(keep));
        }
        assert_eq!(super::sr_override(""), None);
        assert_eq!(super::sr_override("auto"), None);
        assert!(!super::prewarm_room(8 << 30, 1 << 30, false));
        assert!(!super::prewarm_room(11 << 30, 10 << 30, false));
        assert!(!super::prewarm_room(11 << 30, 12 << 30, false));
        assert!(super::prewarm_room(11 << 30, 9 << 30, false));
        // A 16 GB card at the world's first frame: 4 GB free, and spoken for.
        assert!(!super::prewarm_room(14 << 30, 10 << 30, true));
        assert!(super::prewarm_room(22 << 30, 10 << 30, true));
    }

    #[test]
    fn sanitize_pre_exposure_guards_non_finite_and_non_positive() {
        assert_eq!(sanitize_pre_exposure(0.0), 1.0);
        assert_eq!(sanitize_pre_exposure(-0.0), 1.0);
        assert_eq!(sanitize_pre_exposure(-2.5), 1.0);
        assert_eq!(sanitize_pre_exposure(f32::NAN), 1.0);
        assert_eq!(sanitize_pre_exposure(f32::INFINITY), 1.0);
        assert_eq!(sanitize_pre_exposure(f32::NEG_INFINITY), 1.0);
        assert_eq!(sanitize_pre_exposure(f32::MIN_POSITIVE), f32::MIN_POSITIVE);
        assert_eq!(sanitize_pre_exposure(0.25), 0.25);
        assert_eq!(sanitize_pre_exposure(4.0), 4.0);
    }

    /// Each mode's render width on the title's grid, at the common output
    /// widths, gives that mode's perf-quality value.
    #[test]
    fn perf_quality_by_mode_on_the_grid() {
        let modes = [(1.0, 5), (0.77, 2), (2.0 / 3.0, 2), (0.58, 1), (0.5, 0), (1.0 / 3.0, 3)];
        for output in [1280, 1920, 2560, 3440, 3840] {
            for (scale, expected) in modes {
                let lines = (f64::from(output) * scale / 16.0 + 0.5).floor() as i32;
                let width = lines.min(output / 16).max(1) * 16;
                assert_eq!(perf_quality(width as f32 / output as f32), expected, "{output} at {scale}");
            }
        }
    }

    #[test]
    fn default_sr_preset_is_m_with_k_fallback_and_explicit_choices_stand() {
        use super::{PRESET_K, PRESET_M, parse_preset, preset_name, sr_presets};
        assert_eq!(PRESET_M, 13);
        assert_eq!(preset_name(PRESET_M), "M");
        assert_eq!(parse_preset(None), None);
        assert_eq!(parse_preset(Some(" m ")), Some(13));
        assert_eq!(parse_preset(Some("k")), Some(11));
        assert_eq!(parse_preset(Some("11")), Some(11));
        assert_eq!(parse_preset(Some("??")), None);
        // Unset: M, then K for a runtime without M. Explicit: only what was asked.
        assert_eq!(sr_presets(PRESET_M, false), vec![PRESET_M, PRESET_K]);
        assert_eq!(sr_presets(PRESET_M, true), vec![PRESET_M]);
        assert_eq!(sr_presets(PRESET_K, true), vec![PRESET_K]);
        assert_eq!(sr_presets(6, false), vec![6]);
    }

    #[test]
    fn active_preset_prefers_last_evaluated_over_sr_preset() {
        use super::{ACTIVE_RR, ACTIVE_SR, PRESET_K, PRESET_M, RR_PRESET_E, RR_PRESET_F, preset_name, resolve_active_preset};
        let last = |kind, preset| preset_name(resolve_active_preset(kind | u64::from(preset), PRESET_M, PRESET_K));
        assert_eq!(last(ACTIVE_RR, RR_PRESET_E), "E");
        assert_eq!(last(ACTIVE_RR, RR_PRESET_F), "F");
        assert_eq!(last(ACTIVE_SR, PRESET_K), "K");
        assert_eq!(last(ACTIVE_SR, 0), "default");
        assert_eq!(preset_name(resolve_active_preset(0, PRESET_M, PRESET_K)), "M");
        assert_eq!(preset_name(resolve_active_preset(0, 0, PRESET_K)), "K");
    }

    #[test]
    fn an_rtx_20_or_30_gets_k_unless_the_int8_kernels_are_there() {
        use super::{PRESET_K, PRESET_M, preset_by_card};
        assert_eq!(preset_by_card(false, false), PRESET_M);
        assert_eq!(preset_by_card(false, true), PRESET_M);
        assert_eq!(preset_by_card(true, false), PRESET_K);
        assert_eq!(preset_by_card(true, true), PRESET_M);
    }

    #[test]
    fn ray_reconstruction_runs_d_unless_asked_otherwise() {
        use super::{RR_PRESET_E, RR_PRESET_F, performance_mode, perf_quality, rr_preset_hints, rr_render_preset};
        const RR_PRESET_D: u32 = 4;
        for ratio in [1.0, 0.667, 0.58, 0.5, 0.333] {
            assert_eq!(rr_render_preset(0, performance_mode(perf_quality(ratio)), false), RR_PRESET_D, "{ratio}");
            assert_eq!(rr_render_preset(0, performance_mode(perf_quality(ratio)), true), RR_PRESET_D, "{ratio}");
        }
        for asked in [4u32, 5, 6] {
            for performance in [false, true] {
                assert_eq!(rr_render_preset(asked, performance, false), asked);
                assert_eq!(rr_render_preset(asked, performance, true), asked.min(RR_PRESET_E));
            }
        }
        let hints = rr_preset_hints(0, false);
        assert!(hints.iter().all(|&(_, v)| v == RR_PRESET_D));
        assert!(rr_preset_hints(RR_PRESET_F, false).iter().all(|&(_, v)| v == RR_PRESET_F));
        assert_eq!(hints.iter().map(|&(mode, _)| mode).collect::<std::collections::HashSet<_>>().len(), 6);
    }

    #[test]
    fn non_finite_dispatch_inputs_are_sanitized_before_evaluation() {
        use super::{Sanitized, sanitize_inputs};
        let sound = sanitize_inputs([0.25, -0.5], [2.0, -3.0], 8.3, 0.7);
        assert_eq!(sound, Sanitized { jitter: [0.25, -0.5], scale: [2.0, -3.0], frame_ms: 8.3, pre_exposure: 0.7 });
        let bad = sanitize_inputs([f32::NAN, f32::INFINITY], [f32::NAN, 0.0], f32::NAN, f32::NAN);
        assert_eq!(bad, Sanitized { jitter: [0.0, 0.0], scale: [1.0, 1.0], frame_ms: 16.667, pre_exposure: 1.0 });
        let worse = sanitize_inputs([f32::NEG_INFINITY, 0.0], [f32::INFINITY, f32::NEG_INFINITY], -1.0, 0.0);
        assert_eq!(worse, Sanitized { jitter: [0.0, 0.0], scale: [1.0, 1.0], frame_ms: 16.667, pre_exposure: 1.0 });
        assert_eq!(sanitize_inputs([0.0; 2], [1.0; 2], 0.0, -2.0).frame_ms, 0.0, "a 0 ms step is sound");
        assert_eq!(sanitize_inputs([0.0; 2], [1.0; 2], 0.0, f32::INFINITY).pre_exposure, 1.0);
    }

    #[test]
    fn native_render_sizes_cap_the_long_side_at_4096() {
        use super::{DLSS, FSR, lit_scale, scaled_size};
        let rendered = |w: i32, h: i32, scale: f32, backend: u32| scaled_size(w, h, lit_scale(w, h, scale), backend);
        for (width, height, expected) in [
            (5120, 1440, (4096, 1152)),
            (5120, 2160, (4096, 1728)),
            (1440, 5120, (1152, 4096)),
            (5120, 5120, (4096, 4096)),
            (4096, 1440, (4096, 1440)),
        ] {
            let got = rendered(width, height, 1.0, FSR);
            assert_eq!(got, expected, "{width}x{height}");
            assert!(rendered(width, height, 1.0, DLSS).0 <= 4096 && rendered(width, height, 1.0, DLSS).1 <= 4096);
        }
        assert_eq!(rendered(7680, 2160, 2.0 / 3.0, FSR), (4096, 1152));
        // Below the cap nothing changes.
        assert_eq!(lit_scale(3840, 2160, 1.0), 1.0);
        assert_eq!(lit_scale(3840, 2160, 0.667), 0.667);
    }

    #[test]
    fn jitter_guard_only_yields_to_explicit_taa_off_for_external_backends() {
        assert!(!super::jitter_required(false, None));
        assert!(super::jitter_required(true, None));
        assert!(super::jitter_required(true, Some("0")));
        assert!(!super::jitter_required(true, Some(" 1 ")));
    }

    #[test]
    fn rr_mask_views_require_readable_single_sample_textures_covering_render() {
        use windows::Win32::Graphics::{Direct3D12::*, Dxgi::Common::*};
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: 1920, Height: 1080, DepthOrArraySize: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Format: DXGI_FORMAT_R8_TYPELESS,
            ..Default::default()
        };
        let view = |d| super::rr_mask_format(&d, [1920, 1080]);
        assert_eq!(view(desc), Some(DXGI_FORMAT_R8_UNORM));
        for d in [
            D3D12_RESOURCE_DESC { Width: 1919, ..desc },
            D3D12_RESOURCE_DESC { Height: 720, ..desc },
            D3D12_RESOURCE_DESC { DepthOrArraySize: 2, ..desc },
            D3D12_RESOURCE_DESC { SampleDesc: DXGI_SAMPLE_DESC { Count: 4, Quality: 0 }, ..desc },
            D3D12_RESOURCE_DESC { Flags: D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE, ..desc },
            D3D12_RESOURCE_DESC { Format: DXGI_FORMAT_R8_UINT, ..desc },
        ] {
            assert_eq!(view(d), None);
        }
    }

    #[test]
    fn rr_mask_pair_never_replaces_an_unreadable_title_mask_with_glass() {
        use windows::Win32::Graphics::{Direct3D12::*, Dxgi::Common::*};
        let view = |format| {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: 1280, Height: 720, DepthOrArraySize: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Format: format,
                ..Default::default()
            };
            super::rr_mask_format(&desc, [1280, 720])
        };
        let title = Some(DXGI_FORMAT_R16_FLOAT);
        let glass = Some(DXGI_FORMAT_R8_UNORM);
        let invalid = Some(DXGI_FORMAT_R8_UINT);
        assert_eq!(super::rr_mask_pair(invalid, glass, view), None);
        assert_eq!(super::rr_mask_pair(title, invalid, view), None);
        assert_eq!(super::rr_mask_pair(title, None, view), None);
        assert_eq!(super::rr_mask_pair(title, glass, view), Some([title, glass]));
        assert_eq!(super::rr_mask_pair(None, glass, view), Some([None, glass]));
    }

    #[test]
    fn rr_miss_hold_only_takes_short_misses_while_sr_is_released() {
        let last = super::RrPicture { dispatch: 100, last_rr_present: 200, output: 1 };
        assert!(last.can_hold(8, 101, 201, 1, true, false));
        assert!(last.can_hold(8, 102, 202, 1, true, false));
        assert!(!last.can_hold(8, 103, 203, 1, true, false));
        // The next dispatch after 210 black/2D presents is still only one dispatch later.
        assert!(!last.can_hold(60, 101, 410, 1, true, false));
        assert!(!last.can_hold(8, 109, 201, 1, true, false));
        assert!(!last.can_hold(8, 101, 201, 2, true, false));
        assert!(!last.can_hold(8, 101, 201, 1, true, true));
        assert!(!last.can_hold(0, 101, 201, 1, true, false));
        assert!(!last.can_hold(8, 101, 201, 1, false, false));
        assert!(!last.can_hold(8, 101, 199, 1, true, false));
        // The first frames of a miss, whatever was presented meanwhile.
        assert!(last.missed_briefly(3, 101) && last.missed_briefly(3, 103));
        assert!(!last.missed_briefly(3, 104) && !last.missed_briefly(3, 100) && !last.missed_briefly(3, 99));
        assert!(!last.missed_briefly(0, 101));
    }
}
