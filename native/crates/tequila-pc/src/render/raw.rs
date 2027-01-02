//! Max Ray Tracing ("Beer RR", the setting `beer_rr` or `LARP_RR_RAW_TITLE=beer`): Ray Reconstruction gets every ray of what the world mirrors as it
//! came, where it otherwise gets the engine's smoothed picture of a quarter of them.
//!
//! The title is changed for it before it runs ([`super::raw_title`]), so the choice counts at the next start. Then, while Ray Reconstruction makes the
//! pictures:
//!
//! * the four programs that say which rays are traced and which random numbers they use ([`PROGRAMS`]) run in another form ([`REFLECTIONS`]);
//!   the material mask program (`f0c91b4d2578f5bf`) stays in its usual form so worn, rough and skin surfaces keep their stochastic IGN probe blend
//!   instead of breaking into hard-edged flakes and raw-ray speckles (Darner PR #1300 / #1161, GPL-3.0-or-later);
//! * behind the engine's pass that lays the reflections of solid things over those before, a program of ours writes this frame's rays in the place of
//!   its result, weighed as its own passes would have on average (`shaders/raw_energy.hlsl`); behind those of water and glass, plainly
//!   (`shaders/raw_layers.hlsl`);
//! * what it finds on the screen itself has its light from a picture that does not shake ([`super::raw_seen`]);
//! * how far each ray went is copied where it is traced, and is what Ray Reconstruction is told of that (`shaders/raw_distance.hlsl`).
//!
//! In between (a menu, Ray Reconstruction switched off) the engine's programs run as they are. If something is missing the title stays as it is,
//! and the log says what.
//!
//! From Tequila's `crates/larp-gpu/src/rrraw.rs` and `rrraw/` and `crates/larp-hle/src/rrtitle.rs`, after larp-more-better v0.8.1 (Beer) and
//! Foxhound's beer (GPL-3.0-or-later). (That the engine frees two of its lists twice when nothing is made larger, see `engine/ultra.rs`, and that water
//! turns to squares if the size changes in play, which it never does here, LarpSandwich Native by MochaMishu has found too.)
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::desc::Stage;
use super::dlss::{GONE, held};
use super::engine::Pipe;
use super::pack::{Pack, REFLECTIONS};
use super::passes::{Batch, Is, Pass, Seen, texture, turn_batch, turn_pair};
use super::programs::Programs;
use super::raw_title::{self, Refused};
use super::recorder::Recorder;
use super::records::Says;
use super::rr::{self, View};
use super::textures::Tex;
use super::upscaler::{self, Who};

// ---- Whether it is wanted ------------------------------------------------------------------------------------------------------------------------

static ASKED: AtomicBool = AtomicBool::new(false);

/// The player's choice in the settings; it counts at the next start.
pub(crate) fn ask(on: bool) {
    ASKED.store(on, Relaxed);
}

/// What the switches and the setting come to, and what is to be said of the switches. `title`, `raw`: `LARP_RR_RAW_TITLE`, which goes before the
/// setting, and `LARP_RR_RAW`, which can only take it back.
fn wants(title: Option<&str>, raw: Option<&str>, setting: bool) -> (bool, Option<String>) {
    let said = |v: Option<&str>| v.map(|v| v.trim().to_ascii_lowercase()).filter(|v| !v.is_empty());
    let (title, raw) = (said(title), said(raw));
    let (on, why) = match title.as_deref() {
        None => (setting, None),
        Some("beer") => (true, None),
        Some("0" | "off") => (false, None),
        Some(other) => (false, Some(format!("LARP_RR_RAW_TITLE={other}: only `beer` is known here; it stays off"))),
    };
    let taken_back = on && raw.as_deref().is_some_and(|raw| !matches!(raw, "1" | "arm"));
    if taken_back { (false, Some("LARP_RR_RAW says no; it stays off".into())) } else { (on, why) }
}

/// [`wants`], but never where rays find nothing: the buffers it would hand on are empty then. (`rays` is asked only if it is wanted at all.)
fn wants_with_rays((on, why): (bool, Option<String>), rays: impl FnOnce() -> bool) -> (bool, Option<String>) {
    if on && !rays() { (false, Some("ray tracing is off; it stays off".into())) } else { (on, why) }
}

/// What this start is to have, of the switches, the setting and ray tracing.
fn decided() -> (bool, Option<String>) {
    let of = |name| std::env::var(name).ok();
    wants_with_rays(wants(of("LARP_RR_RAW_TITLE").as_deref(), of("LARP_RR_RAW").as_deref(), ASKED.load(Relaxed)), super::light::rays)
}

/// Whether this start is to have it.
pub(super) fn wanted() -> bool {
    decided().0
}

/// How rough a surface may be and still have its raw rays (1.0: all surfaces).
/// Off by default because Max Ray Tracing turns off the engine's own reflection smoother and temporal accumulation,
/// so skipping rough surfaces leaves un-denoised boiling reflections on rough leather/paint; opt in with `LARP_RR_RAW_ROUGH`.
const ROUGH: f32 = 1.0;

/// `LARP_RR_RAW_ROUGH`: a roughness between 0 and 1 (default: off / `1.0`, every surface gets its raw rays); `1`, `all` or `off` disable the cutoff. And what is to
/// be said of it.
fn rough_from(said: Option<&str>) -> (f32, Option<String>) {
    let Some(said) = said.map(|v| v.trim().to_ascii_lowercase()).filter(|v| !v.is_empty()) else { return (ROUGH, None) };
    if matches!(said.as_str(), "all" | "off") {
        return (1.0, None);
    }
    match said.parse::<f32>() {
        Ok(v) if v >= 1.0 => (1.0, None),
        Ok(v) if v > 0.0 => (v, None),
        _ => (ROUGH, Some(format!("LARP_RR_RAW_ROUGH={said}: a roughness between 0 and 1, or `all`, is known; {ROUGH} it is"))),
    }
}

/// How many of the 81 pixels around one (itself among them) must face and shine as it does for its raw rays (0: off by default).
/// Opt in with `LARP_RR_RAW_ALIKE` (e.g. `20`).
const ALIKE: u32 = 0;

/// `LARP_RR_RAW_ALIKE`: 0 to 81 (default: `0` / off, every surface gets its raw rays); 0 or `off` disable the cutoff. And what is to be said of it.
fn alike_from(said: Option<&str>) -> (u32, Option<String>) {
    let Some(said) = said.map(|v| v.trim().to_ascii_lowercase()).filter(|v| !v.is_empty()) else { return (ALIKE, None) };
    if said == "off" {
        return (0, None);
    }
    match said.parse::<u32>() {
        Ok(n) if n <= 81 => (n, None),
        _ => (ALIKE, Some(format!("LARP_RR_RAW_ALIKE={said}: a number from 0 to 81, or `off`, is known; {ALIKE} it is"))),
    }
}

/// What [`alike_from`] comes to in this run.
fn alike() -> u32 {
    static ALIKE_NOW: OnceLock<u32> = OnceLock::new();
    *ALIKE_NOW.get_or_init(|| {
        let (alike, why) = alike_from(std::env::var("LARP_RR_RAW_ALIKE").ok().as_deref());
        if let Some(why) = why {
            tracing::warn!("Max Ray Tracing: {why}");
        }
        alike
    })
}

/// What [`rough_from`] comes to in this run.
fn rough() -> f32 {
    static ROUGHEST: OnceLock<f32> = OnceLock::new();
    *ROUGHEST.get_or_init(|| {
        let (rough, why) = rough_from(std::env::var("LARP_RR_RAW_ROUGH").ok().as_deref());
        if let Some(why) = why {
            tracing::warn!("Max Ray Tracing: {why}");
        }
        rough
    })
}

/// The programs that say which rays are traced and which random numbers they use.
/// `f0c9_1b4d_2578_f5bf` (material masks) intentionally stays in its usual form (0): its `REFLECTIONS` form replaced the eight IGN dither
/// comparisons (`max(t2, t1) > ign`) with `>= 1.0`, forcing rough, worn and skin pixels that should blend with probes to trace single raw RT rays
/// and sparkle. Its matching probe-history guard lives in `shaders/programs/34fb51b8a0312e82.compute.hlsl` (Darner PR #1300 / #1161, GPL-3.0-or-later).
const OPAQUE: u64 = 0xfd83_93c7_f4e0_e3da;
const CULL: u64 = 0x03e3_e267_83a5_799b;
const PROGRAMS: [u64; 4] = [OPAQUE, 0x0494_59e0_c78e_0d50, 0x1127_6d0c_8bbe_180a, CULL];

/// The pipelines it takes, by hash and form.
pub(super) fn forms() -> Vec<(u64, u8)> {
    PROGRAMS.into_iter().map(|hash| (hash, REFLECTIONS)).collect()
}

static ARMED: AtomicBool = AtomicBool::new(false);
const MOST: u32 = 120;
static BACKOFF: rr::Backoff = rr::Backoff::new(MOST);
static REFUSED: AtomicBool = AtomicBool::new(false);
/// It is refused for want of a program in the pack.
static NOT_MADE: AtomicBool = AtomicBool::new(false);

/// The title is changed for it.
#[inline]
pub(crate) fn armed() -> bool {
    ARMED.load(Relaxed)
}

/// Whether the pack has every program it takes, or what of them is not there.
fn in_pack(pack: &Pack) -> Result<(), String> {
    forms().into_iter().try_for_each(|(hash, form)| match pack.second(hash, Stage::Compute, form) {
        Some(there) => there.map(drop),
        None => Err(format!("the pack has no form {form} of program {hash:016x}")),
    })
}

/// So long the start of the game waits for ANR. (The first time on a PC it took a weak card half a minute.)
const ANR_BEGINS: std::time::Duration = std::time::Duration::from_secs(90);

/// Changes the title for it, if it is wanted and all it needs is there; else the log says what is not, and everything is as without it. An error: the
/// title must not be started.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet. Behind [`upscaler::install`].
pub(super) unsafe fn install(base: usize, pack: &Pack, device: &ID3D12Device) -> Result<(), String> {
    let of = |name| std::env::var(name).ok();
    let (on, why) = decided();
    if let Some(why) = why {
        tracing::warn!("Max Ray Tracing: {why}");
    }
    if !on {
        return Ok(());
    }
    for name in ["LARP_RR_RAW_KEEP", "LARP_RR_RAW_GUIDES"] {
        if of(name).is_some_and(|v| !v.trim().is_empty()) {
            tracing::warn!("Max Ray Tracing: {name} does nothing here");
        }
    }
    let there = || {
        // (ANR takes a while to begin, and this is decided once: it is waited for.)
        let by_anr = upscaler::wants_anr() && rr::asked() && super::anr::rays_after(ANR_BEGINS).inspect_err(|why| tracing::warn!("Max Ray Tracing: {why}")).is_ok();
        if !by_anr && upscaler::wish() != Who::Dlss {
            return Err("it needs DLSS or ANR, which is not chosen or not to be had".to_owned());
        }
        // The title patch is permanent. Keep its own denoisers on a card where RR may step aside.
        if !(if by_anr { rr::enabled_by_anr() } else { rr::enabled() }) {
            return Err("it needs Ray Reconstruction, which is not switched on or not to be had".to_owned());
        }
        let room = super::card::memory_used().map_or(0, |[_, budget]| budget);
        if !rr::enough_card_for_raw(room, rr::force_enabled()) {
            return Err(format!(
                "the {} MiB budget can force Ray Reconstruction to step aside, leaving raw rays undenoised (Ray Reconstruction on \"force on\" overrides)",
                room >> 20
            ));
        }
        in_pack(pack).inspect_err(|_| NOT_MADE.store(true, Relaxed))?;
        make_passes(device)
    };
    // SAFETY: the caller's.
    let done = there().map_err(Refused::AsItWas).and_then(|()| unsafe { raw_title::change(base) });
    match done {
        Ok(()) => {
            if !rr::enough_card_for_raw(super::card::memory_used().map_or(0, |[_, budget]| budget), false) {
                rr::hold_force();
            }
            ARMED.store(true, Relaxed);
            tracing::info!("Max Ray Tracing: the engine is changed for it: Ray Reconstruction gets every ray of what is mirrored as it came");
            super::dlss::log_state("raw_install");
            Ok(())
        }
        Err(Refused::AsItWas(why)) => {
            REFUSED.store(true, Relaxed);
            tracing::warn!("Max Ray Tracing: not in this run, Ray Reconstruction works as without it: {why}");
            super::dlss::log_state("raw_install");
            Ok(())
        }
        Err(Refused::InPart(why)) => Err(format!("Max Ray Tracing left the engine changed in part: {why}")),
    }
}

/// What the engine's setting `key` is to have, whatever the player chose (none: his choice): its reflections are at their best with this.
pub(crate) fn holds(key: &str) -> Option<f64> {
    const ULTRA: f64 = 3.0;
    if key != "reflection_quality" || !armed() {
        return None;
    }
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::info!("Max Ray Tracing: the quality of reflections stays at its highest");
    }
    Some(ULTRA)
}

/// The upscaler that is had for `wish`: the engine is changed for Ray Reconstruction, so one that has it stays until the next start.
pub(super) fn held_by(wish: Who) -> Who {
    static SAID: AtomicBool = AtomicBool::new(false);
    if wish == Who::Dlss || !armed() {
        return wish;
    }
    let is = stays(wish, || Who::Dlss.there(), || super::anr::rays() && Who::Anr.there());
    if is != wish && !SAID.swap(true, Relaxed) {
        tracing::warn!("Max Ray Tracing: an upscaler without Ray Reconstruction needs a restart of the game; {is:?} stays until then");
    }
    is
}

/// Who that is for `wish`, by whether DLSS and ANR (with its Ray Reconstruction) are to be had.
fn stays(wish: Who, dlss: impl Fn() -> bool, anr: impl Fn() -> bool) -> Who {
    match wish {
        Who::Dlss => wish,
        Who::Anr if anr() => wish,
        _ if dlss() => Who::Dlss,
        _ if anr() => Who::Anr,
        _ => wish,
    }
}

pub(crate) const LOW_VRAM: &str = "Paused: low VRAM for Ray Reconstruction (lower texture detail, disable Frame Generation, or set it to force on).";

/// RR can be paused without Max Ray Tracing having been requested at all.
pub(crate) fn rr_paused() -> bool {
    rr::enabled() && rr::no_room_active()
}

/// How it stands, for the menu.
pub(crate) fn status() -> &'static str {
    if NOT_MADE.load(Relaxed) {
        "Not active: a shader it needs is missing. Delete native\\render.pack, then press Prepare Shaders."
    } else if REFUSED.load(Relaxed) || BACKOFF.permanent() {
        "Not active: turn on DLSS (or ANR) and Ray Reconstruction, then restart the game. The log says what was missing."
    } else if !armed() {
        if wanted() { "Counts from the next start of the game." } else { "Off." }
    } else if rr::enabled() && !rr::no_room_active() && (backing_off() || rr::backing_off()) {
        "Paused temporarily after missing frames; retrying automatically."
    } else {
        armed_status(rr::asked(), rr::enabled(), rr::no_room_active(), goes())
    }
}

fn armed_status(asked: bool, enabled: bool, paused: bool, goes: bool) -> &'static str {
    // GOES reflects the last opaque dispatch. A budget change can precede the next one.
    if !asked {
        "Waiting for Ray Reconstruction: turn it on to use Max Ray Tracing."
    } else if !enabled {
        "Ray Reconstruction is unavailable. Check the log for details."
    } else if paused {
        LOW_VRAM
    } else if goes {
        "Active: Ray Reconstruction gets the raw reflection rays."
    } else {
        "Ready, not used in this picture."
    }
}

// ---- Which frames have it ------------------------------------------------------------------------------------------------------------------------

static GOES: AtomicBool = AtomicBool::new(false);
static LAST_OPAQUE_FRAME: AtomicU64 = AtomicU64::new(0);

#[inline]
fn backing_off() -> bool {
    BACKOFF.waiting(rr::now_ms)
}

pub(super) fn paused() -> bool {
    BACKOFF.paused()
}

pub(super) fn reset_backoff() {
    BACKOFF.reset(None);
}

/// The rays of the frame that is recorded are raw.
#[inline]
pub(super) fn goes() -> bool {
    GOES.load(Relaxed) && (!rr::recover() || (rr::on() && !backing_off()))
}

/// The form a dispatch of `hash` is to have, asked right before it. All of a frame go one way: the first of its programs decides.
#[inline]
pub(super) fn form(hash: u64, programs: &Programs) -> u8 {
    if !armed() || !PROGRAMS.contains(&hash) {
        return 0;
    }
    if hash == OPAQUE {
        let there = || PROGRAMS.iter().all(|&hash| programs.second(hash, REFLECTIONS).is_some());
        let goes = rr::on() && !backing_off() && matches!(upscaler::who(), Who::Dlss | Who::Anr) && there();
        if GOES.swap(goes, Relaxed) != goes {
            if !goes {
                LAST_OPAQUE_FRAME.store(0, Relaxed);
            } else if rr::recover() {
                BACKOFF.restart_count();
            }
            static CHANGES: AtomicU32 = AtomicU32::new(0);
            let n = CHANGES.fetch_add(1, Relaxed) + 1;
            if n <= 10 || n.is_multiple_of(100) {
                tracing::info!(n, "Max Ray Tracing: {}", if goes { "the rays go to Ray Reconstruction as they came" } else { "the engine's own reflections" });
            }
        }
    }
    if goes() { REFLECTIONS } else { 0 }
}

/// Of the last picture Ray Reconstruction made: 1 its rays were smoothed, 2 raw; nought: it made none.
static PICTURE: AtomicU8 = AtomicU8::new(0);
static WARNED_WITHOUT_RR: AtomicBool = AtomicBool::new(false);

/// A permanent title patch can outlive an RR evaluation, a VRAM pause or
/// even the setting itself. Warn once until RR actually makes another picture.
pub(super) fn without_rr(reason: &str) {
    if armed() && !WARNED_WITHOUT_RR.swap(true, Relaxed) {
        tracing::warn!(
            target: "dlss_state",
            reason,
            "Max Ray Tracing disabled the game's reflection denoisers. Ray Reconstruction is inactive, so reflections may look noisy. \
             Enable Ray Reconstruction or disable Max Ray Tracing and restart."
        );
    }
}

/// Whether what it knows of the frames before is of the other kind of rays.
pub(super) fn begins() -> bool {
    armed() && PICTURE.load(Relaxed) != 1 + u8::from(goes())
}

/// Whether this is the first picture after a warning. The log has to say so: the warning alone reads as if
/// Ray Reconstruction stayed away for the rest of the run.
fn back(warned: &AtomicBool) -> bool {
    warned.load(Relaxed) && warned.swap(false, Relaxed)
}

/// The last picture was made of raw rays, for the panels.
pub(super) fn runs() -> bool {
    armed() && PICTURE.load(Relaxed) == 2
}

/// It made a picture, or did not.
pub(super) fn made(it: bool) {
    PICTURE.store(if it { 1 + u8::from(goes()) } else { 0 }, Relaxed);
    if it {
        if back(&WARNED_WITHOUT_RR) {
            tracing::info!(target: "dlss_state", "Ray Reconstruction makes the pictures again");
        }
    } else {
        without_rr("sr_fallback");
    }
}

/// GOES can stay set across menus. Only charge a failed pass to a frame that
/// actually traced opaque rays. Optional inputs have no failed pass to charge.
fn count_failure(backoff: &rr::Backoff, frame: Option<u64>, opaque: u64, now_ms: u64, recover: bool) -> Option<u64> {
    if !recover {
        return backoff.fail(now_ms, false, None);
    }
    if opaque == 0 || frame != Some(opaque) {
        return None;
    }
    backoff.fail(now_ms, true, frame)
}

fn fails(frame: Option<u64>, why: &str) {
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut said = held(&SAID);
    if said.len() < 20 && !said.iter().any(|s| s == why) {
        tracing::warn!("Max Ray Tracing: a frame without a part of it: {why}");
        said.push(why.to_owned());
    }
    drop(said);
    if let Some(seconds) = count_failure(&BACKOFF, frame, LAST_OPAQUE_FRAME.load(Relaxed), rr::now_ms(), rr::recover()) {
        if rr::recover() {
            tracing::warn!("Max Ray Tracing: temporarily stepped aside after repeated missing frames; retrying in {seconds}s");
        } else {
            tracing::warn!("Max Ray Tracing: given up until the game ends; Ray Reconstruction goes on with the engine's own reflections");
        }
        super::dlss::log_state("raw_refused");
    }
}

// ---- What is kept of a frame -----------------------------------------------------------------------------------------------------------------------

/// For so many frames it still counts: lists of a frame are recorded beside each other, so what is told may be of the frame before, while the card has
/// this frame's in the same texture by then.
const FRESH: u64 = 4;
/// Pictures with a depth of their own whose rays are kept.
const PICTURES: usize = 4;

/// Textures of ours, at home, and when they were written.
struct Kept<const N: usize> {
    textures: [ID3D12Resource; N],
    size: [u32; 2],
    depth: u32,
    frame: u64,
}

struct Frames {
    /// The words of the rays of the frame that is recorded, before they are sorted out, which writes over them.
    pending: Option<(Arc<Tex>, u64)>,
    words: Option<Kept<1>>,
    /// How far rays went, and whose they are.
    traces: Vec<Kept<2>>,
    /// Those that lists on their way may still use.
    left: Vec<(Instant, ID3D12Resource)>,
}

// SAFETY: D3D12's objects are free-threaded.
unsafe impl Send for Frames {}

static FRAMES: Mutex<Frames> = Mutex::new(Frames { pending: None, words: None, traces: Vec::new(), left: Vec::new() });

/// The last resize may also have been the last use of this path.
pub(crate) fn prune() {
    held(&FRAMES).prune();
    super::raw_seen::prune();
}

const WORDS: DXGI_FORMAT = DXGI_FORMAT_R32_UINT;
const TRACED: [DXGI_FORMAT; 2] = [DXGI_FORMAT_R16G16_FLOAT, DXGI_FORMAT_R32_UINT];

impl Frames {
    fn prune(&mut self) {
        self.left.retain(|(since, _)| since.elapsed() < GONE);
    }

    fn leave(&mut self, old: impl IntoIterator<Item = ID3D12Resource>) {
        if !super::dlss_inputs::vram_trim() {
            self.prune();
        }
        self.left.extend(old.into_iter().map(|t| (Instant::now(), t)));
    }

    /// Where the words of the rays go.
    fn place_words(&mut self, device: &ID3D12Device, size: [u32; 2], frame: u64) -> Result<ID3D12Resource, String> {
        if self.words.as_ref().is_none_or(|w| w.size != size) {
            let made = Kept { textures: [texture(device, size, WORDS)?], size, depth: 0, frame };
            let old = self.words.replace(made);
            self.leave(old.into_iter().flat_map(|o| o.textures));
        }
        let words = self.words.as_mut().ok_or("no words")?;
        words.frame = frame;
        Ok(words.textures[0].clone())
    }

    /// Where the rays of the picture with this depth go.
    fn place_trace(&mut self, device: &ID3D12Device, size: [u32; 2], depth: u32, frame: u64) -> Result<[ID3D12Resource; 2], String> {
        if let Some(there) = self.traces.iter_mut().find(|t| t.depth == depth && t.size == size) {
            there.frame = frame;
            return Ok(there.textures.clone());
        }
        let [a, b] = TRACED.map(|format| texture(device, size, format));
        let textures = [a?, b?];
        // (One of a picture that is no more, or the oldest.)
        let oldest = self.traces.iter().enumerate().min_by_key(|(_, t)| (t.depth != depth, t.frame)).map(|(i, _)| i);
        if let Some(i) = oldest.filter(|&i| self.traces[i].depth == depth || self.traces.len() >= PICTURES) {
            let old = self.traces.swap_remove(i);
            self.leave(old.textures);
        }
        self.traces.push(Kept { textures: textures.clone(), size, depth, frame });
        Ok(textures)
    }
}

#[test]
fn the_last_resize_releases_expired_words_and_traces_without_another_resize() {
    let Some(gpu) = super::testgpu::Gpu::get() else { return };
    let mut frames = Frames { pending: None, words: None, traces: Vec::new(), left: Vec::new() };
    for size in [[8, 8], [4, 4]] {
        frames.place_words(&gpu.device, size, 1).unwrap();
        frames.place_trace(&gpu.device, size, 1, 1).unwrap();
    }
    assert_eq!(frames.left.len(), 3);
    frames.left[0].0 -= GONE;
    frames.left[1].0 -= GONE;
    frames.prune();
    assert_eq!(frames.left.len(), 1);
    frames.left[0].0 -= GONE;
    frames.prune();
    assert!(frames.left.is_empty());
    assert_eq!(frames.words.unwrap().size, [4, 4]);
    assert_eq!(frames.traces[0].size, [4, 4]);
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

// ---- Our programs ----------------------------------------------------------------------------------------------------------------------------------

struct Passes {
    energy: Pass,
    layers: Pass,
    distance: Pass,
}

static PASSES: Mutex<Option<Passes>> = Mutex::new(None);

fn make_passes(device: &ID3D12Device) -> Result<(), String> {
    let mut passes = held(&PASSES);
    if passes.is_none() {
        *passes = Some(Passes {
            energy: Pass::with_buffers(device, include_bytes!("../../shaders/raw_energy.dxil"), 8, 4, 2, 3)?,
            layers: Pass::with_buffers(device, include_bytes!("../../shaders/raw_layers.dxil"), 4, 2, 2, 1)?,
            distance: Pass::shared(device, include_bytes!("../../shaders/raw_distance.dxil"), 18, 4, 1)?,
        });
    }
    super::raw_seen::make_passes(device)
}

/// Does something with textures that are at home, and are written by programs meanwhile.
fn written(list: &ID3D12GraphicsCommandList7, [a, b]: [&ID3D12Resource; 2], f: impl FnOnce()) {
    let all = [Some(a), (a != b).then_some(b)];
    turn_pair(list, all, Is::Home, Is::Written);
    f();
    turn_pair(list, all, Is::Written, Is::Home);
}

/// What [`energy`] is made of, all at home.
struct Energy<'a> {
    /// Samples, ray ownership, and surface normals and roughness.
    reads: [Seen<'a>; 3],
    exposure: Option<Seen<'a>>,
    writes: [Seen<'a>; 2],
    /// The card's addresses of two of the engine's constants, and of the numbers of groups of its dispatch, if the card counted them.
    scales: u64,
    frame: u64,
    counted: Option<u64>,
    size: [u32; 2],
    half: bool,
    /// [`finite_only`].
    finite: bool,
    /// Rougher surfaces keep the engine's own (1: none).
    rough: f32,
    /// What has fewer pixels alike around it keeps the engine's own (0: none).
    alike: u32,
}

/// `LARP_RR_RAW_FINITE=0`: a pixel in a place without traced rays keeps an endless sample, as before. It is packed as the brightest there is: a white dot.
fn finite_only() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_RR_RAW_FINITE"))
}

/// `LARP_RR_RAW_GLASS=0`: leaves the engine's glass reflection resolve untouched instead of writing raw samples into it.
fn raw_glass() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = super::dlss_inputs::says("LARP_RR_RAW_GLASS");
        if !on {
            tracing::info!("Max Ray Tracing: LARP_RR_RAW_GLASS=0, leaving the engine's glass reflection resolve");
        }
        on
    })
}

/// `LARP_RR_RAW_SPECMV=1`: drives camera-only specular motion vectors from the raw hit-distance guide.
pub(super) fn specmv() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = super::dlss_inputs::asks("LARP_RR_RAW_SPECMV");
        if on {
            tracing::info!("Max Ray Tracing: LARP_RR_RAW_SPECMV=1, using camera-only specular motion vectors");
        }
        on
    })
}

fn energy(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, e: &Energy) -> Result<(), String> {
    let mut passes = held(&PASSES);
    let pass = &mut passes.as_mut().ok_or("no programs of ours")?.energy;
    let [first, second] = e.writes;
    let words = [
        e.size[0],
        e.size[1],
        e.half.into(),
        (first.0 != second.0).into(),
        e.counted.is_some().into(),
        e.finite.into(),
        e.rough.to_bits(),
        e.alike,
    ];
    let buffers = [e.scales, e.frame, e.counted.unwrap_or(e.scales)];
    let [samples, rays, surfaces] = e.reads;
    let reads = [Some(samples), Some(rays), Some(surfaces), e.exposure];
    written(list, [first.0, second.0], || pass.run_with(device, &Batch::new(list), &words, &reads, &e.writes, &buffers, e.size.map(|n| n.div_ceil(16))));
    Ok(())
}

/// For tries while the game runs, `LARP_RR_RAW_WATER_TRY`: a file with `guides=1 motion=0 smooth=0 cap=0 keep=0 spread=0 even=0 waves=0 gain=0`, read again and again. Without it those count.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Tries {
    /// Ray Reconstruction is told of the water.
    pub(super) guides: bool,
    /// And of how what is mirrored moves.
    pub(super) motion: bool,
    /// Over how many pixels each way the water's rays are evened out.
    smooth: u32,
    /// No ray of the water's counts for more than two to the power of this times what is usual around it (0: all count in full).
    cap: u32,
    /// What it had above that is gathered over 6 << `keep` frames (0: it is lost), and `spread` fifths of it go to what is around in each.
    keep: u32,
    spread: u32,
    /// How readily that of few rays is spread along the reflection, in halves (0: never).
    even: u32,
    /// How much the waves of now shape the light, in halves (0: not at all).
    waves: u32,
    /// How much brighter than it is that light is shown, in quarters.
    gain: u32,
}

impl Tries {
    const USUAL: Tries = Tries { guides: true, motion: false, smooth: 0, cap: 0, keep: 0, spread: 0, even: 0, waves: 0, gain: 0 };

    fn read(text: &str) -> Tries {
        let of = |name: &str| text.split_whitespace().filter_map(|w| w.split_once('=')).find(|(k, _)| *k == name).and_then(|(_, v)| v.parse::<u32>().ok());
        Tries { guides: of("guides").unwrap_or(1) != 0, motion: of("motion").unwrap_or(0) != 0, smooth: of("smooth").unwrap_or(0).min(7), cap: of("cap").unwrap_or(0).min(7), keep: of("keep").unwrap_or(0).min(3), spread: of("spread").unwrap_or(0).min(3), even: of("even").unwrap_or(0).min(7), waves: of("waves").unwrap_or(0).min(7), gain: of("gain").unwrap_or(0).min(12) }
    }

    /// As the settings say. A level that is steadier cuts what one ray may bring sooner and gathers it for longer; a sharper one spreads less
    /// and has more of the waves' shape.
    fn chosen([steady, gain, sharp]: [u32; 3]) -> Tries {
        let (cap, keep) = [(0, 0), (3, 2), (2, 3), (1, 3)][steady.min(3) as usize];
        let (even, waves) = [(7, 0), (6, 2), (4, 4), (2, 6), (0, 7)][sharp.min(4) as usize];
        if cap == 0 { Tries::USUAL } else { Tries { cap, keep, even, waves, gain, ..Tries::USUAL } }
    }

    /// Whether [`rr::glow`] is asked for.
    pub(super) fn glows(self) -> bool {
        self.cap != 0 && self.keep != 0
    }

    /// As [`layer`] takes them.
    fn evens(self) -> u32 {
        self.smooth | self.cap << 3
    }
}

/// What the player chose for the lamps in water: how steady (0: not at all), how many quarters brighter, how sharp.
static WATER: [AtomicU32; 3] = [AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(2)];

pub(crate) fn ask_water_steady(level: u32) {
    WATER[0].store(level, Relaxed);
}

/// So many times as bright as they are.
pub(crate) fn ask_water_brightness(times: f64) {
    WATER[1].store(((times - 1.0) * 4.0).round().clamp(0.0, 12.0) as u32, Relaxed);
}

pub(crate) fn ask_water_sharpness(level: u32) {
    WATER[2].store(level, Relaxed);
}

/// Why a choice for the lamps in water has no effect now, for its row in the menu. `needs_steady`: it is not the one that turns them steady.
pub(crate) fn water_status(needs_steady: bool) -> &'static str {
    if !armed() {
        "No effect now: Max Ray Tracing is off."
    } else if !rr::knows_water() {
        "No effect now: turn on Water in Ray Reconstruction in the launcher."
    } else if needs_steady && !tries().glows() {
        "No effect now: Steady water lights is off."
    } else {
        ""
    }
}

/// What `LARP_RR_RAW_WATER_TRY` says, if it is given: it goes before the settings.
fn tried() -> Option<Tries> {
    static NOW: OnceLock<Option<&'static Mutex<Tries>>> = OnceLock::new();
    let now = NOW.get_or_init(|| {
        static SAID: Mutex<Tries> = Mutex::new(Tries::USUAL);
        let path = std::env::var("LARP_RR_RAW_WATER_TRY").ok()?;
        tracing::info!("Max Ray Tracing: water is tried as {path} says");
        let _ = std::thread::Builder::new().name("water tries".into()).spawn(move || loop {
            if let Ok(text) = std::fs::read_to_string(&path) {
                let tries = Tries::read(&text);
                if std::mem::replace(&mut *held(&SAID), tries) != tries {
                    tracing::info!("Max Ray Tracing: water is tried with {tries:?}");
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
        });
        Some(&SAID)
    });
    now.map(|said| *held(said))
}

pub(super) fn tries() -> Tries {
    tried().unwrap_or_else(|| Tries::chosen(WATER.each_ref().map(|w| w.load(Relaxed))))
}

/// The samples of what water or glass mirrors, and whose they are, go into the two targets of the engine's. `counted`: as [`Energy::counted`];
/// `nothing`: an address of noughts; `water`: keeps the engine's result where a water pixel was filled from history.
fn layer(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, reads: [Seen; 2], writes: [Seen; 2], size: [u32; 2], counted: Option<u64>, nothing: u64, water: Option<u32>) -> Result<(), String> {
    let mut passes = held(&PASSES);
    let pass = &mut passes.as_mut().ok_or("no programs of ours")?.layers;
    let flags = u32::from(counted.is_some()) | (u32::from(water.is_some()) << 1) | (water.unwrap_or(0) << 2);
    let words = [size[0], size[1], (writes[0].0 != writes[1].0).into(), flags];
    written(list, [writes[0].0, writes[1].0], || pass.run_with(device, &Batch::new(list), &words, &reads.map(Some), &writes, &[counted.unwrap_or(nothing)], size.map(|n| n.div_ceil(8))));
    Ok(())
}

/// Snapshot the exact inputs before deciding to omit the ordinary distance guide. A
/// later recording can replace a trace or change GOES between the two dispatches.
#[cfg_attr(test, derive(Clone))]
pub(super) struct Distance<'a> {
    depth: Seen<'a>,
    trace: [ID3D12Resource; 2],
    words: [u32; 18],
}

pub(super) fn has_distance<'a>(
    depth: (Seen<'a>, u32),
    view: (Option<&View>, [f32; 2]),
    render: [u32; 2],
    now: u64,
) -> Option<Distance<'a>> {
    distance_for(depth, view, render, now, goes(), LAST_OPAQUE_FRAME.load(Relaxed))
}

fn expects_distance(now: u64, opaque: u64, has_view: bool) -> bool {
    opaque != 0 && now.saturating_sub(opaque) <= FRESH && has_view
}

fn distance_for<'a>(
    (depth, of): (Seen<'a>, u32),
    (view, jitter): (Option<&View>, [f32; 2]),
    render: [u32; 2],
    now: u64,
    active: bool,
    opaque: u64,
) -> Option<Distance<'a>> {
    // Menus and cutscenes can keep asking for RR long after the last reflection dispatch.
    if !active || (rr::recover() && !expects_distance(now, opaque, view.is_some())) {
        return None;
    }
    let frames = held(&FRAMES);
    let kept = frames.traces.iter().find(|t| t.depth == of && now.abs_diff(t.frame) <= FRESH && (t.size == render || t.size == half(render)));
    let (Some(kept), Some(view)) = (kept, view) else {
        // RR can still make this picture with its ordinary distance guide.
        fails(None, "how far the rays of this picture went is not known");
        return None;
    };
    let lens = view.lens();
    let mut words = [0u32; 18];
    words[..4].copy_from_slice(&[render[0], render[1], kept.size[0], kept.size[1]]);
    words[4..17].copy_from_slice(&lens.map(f32::to_bits));
    // (With the camera of another frame no ray would be found where it is looked for.)
    words[17] = view.moved(jitter, render).into();
    Some(Distance { depth, trace: kept.textures.clone(), words })
}

impl Distance<'_> {
    #[cfg(test)]
    pub(super) fn test_untraced<'a>(device: &ID3D12Device, depth: Seen<'a>, size: [u32; 2]) -> Distance<'a> {
        make_passes(device).unwrap();
        let trace = TRACED.map(|format| texture(device, size, format).unwrap());
        let mut words = [0; 18];
        words[..4].copy_from_slice(&[size[0], size[1], size[0], size[1]]);
        Distance { depth, trace, words }
    }

    /// With another camera's jitter, raw_distance only distinguishes sky from surfaces.
    pub(super) fn untraced(&self) -> bool {
        self.words[17] == 0
    }

    /// The guide converter left both views in the UAV layout, but wrote only the normals.
    /// Make those readable and leave the distance writable until the last batch of barriers.
    pub(super) fn record(self, device: &ID3D12Device, batch: &Batch, facing: Seen, out: Seen) -> Result<(), String> {
        let reads = [Some(facing), Some((&self.trace[0], TRACED[0])), Some((&self.trace[1], TRACED[1])), Some(self.depth)];
        let groups = [self.words[0], self.words[1]].map(|n| n.div_ceil(8));
        turn_batch(batch.list, &[(facing.0, Is::Written, Is::Read)]);
        let mut passes = held(&PASSES);
        let pass = &mut passes.as_mut().ok_or("no programs of ours")?.distance;
        pass.run_with(device, batch, &self.words, &reads, &[out], &[], groups);
        Ok(())
    }
}

#[cfg(test)]
fn distance(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList7,
    facing: Seen,
    depth: (Seen, u32),
    out: Seen,
    view: (Option<&View>, [f32; 2]),
    render: [u32; 2],
    now: u64,
) -> Result<(), String> {
    // This fixture supplies the trace directly, without an NGX device or an opaque dispatch.
    let Some(raw) = distance_for(depth, view, render, now, GOES.load(Relaxed), now) else { return Ok(()) };
    turn_batch(list, &[(facing.0, Is::Home, Is::Written), (out.0, Is::Home, Is::Written)]);
    let done = raw.record(device, &Batch::new(list), facing, out);
    turn_batch(list, &[(facing.0, Is::Read, Is::Home), (out.0, Is::Written, Is::Home)]);
    done
}

fn half(size: [u32; 2]) -> [u32; 2] {
    size.map(|n| n.div_ceil(2))
}

// ---- Where it stands in the engine's frame ---------------------------------------------------------------------------------------------------------

/// A place in the engine's tables: the table among the root's parameters, and the entry.
type Place = (u8, u32);

/// What every program can read: its scales of light, how bright the picture is, depth, and the frame's constants.
const SCALES: Place = (0, 22);
const EXPOSURE: Place = (0, 86);
const DEPTH: Place = (0, 94);
const FRAME: Place = (0, 129);
const FRAME_BYTES: u32 = 0x194;
/// The words of the rays, which [`OPAQUE`] writes.
const RAYS: Place = (1, 17);

/// The passes that lay reflections over those before: of solid things, of water, and of glass.
const RESOLVE: u64 = 0x4031_c6c0_5fa7_ec48;
const LAYERS: [u64; 2] = [0x441c_0b39_40dd_fa2d, 0x1069_ceb5_74bc_92ca];
const SAMPLES: Place = (1, 6);
const SURFACES: Place = (1, 12);
const OUTPUTS: [Place; 2] = [(1, 15), (1, 17)];
const LAYER_SAMPLES: Place = (1, 9);
const LAYER_OWNERS: Place = (1, 5);
/// (Either may be missing.)
const LAYER_OUTPUTS: [Place; 2] = [(1, 10), (1, 11)];

/// The passes behind the rays, which read how far they went and whose they are: a dispatch, and a draw by its two programs.
const BEHIND: u64 = 0x6338_1c32_50b2_87fa;
const BEHIND_DRAWN: (u64, [u64; 2]) = (0x66d4_8483_2187_660b, [0xb0b1_3939_3368_8a5a, 0x791a_92af_b55b_daf6]);
const TRACE: [Place; 2] = [(1, 2), (1, 4)];
const TRACE_DRAWN: [Place; 2] = [(1, 1), (1, 4)];

/// What a view of the engine's shows.
pub(super) struct Shown {
    pub(super) tex: Arc<Tex>,
    pub(super) format: DXGI_FORMAT,
}

/// Entry 86 is a texture SRV, distinct from the scales buffer at entry 22.
/// A plain uploaded texture lives with its view and needs no render-target transitions.
enum Exposure {
    Target(Shown),
    Uploaded(ID3D12Resource, DXGI_FORMAT),
    Null,
}

impl Exposure {
    fn seen(&self) -> Option<Seen<'_>> {
        match self {
            Self::Target(t) => Some(t.seen()),
            Self::Uploaded(resource, format) => Some((resource, *format)),
            Self::Null => None,
        }
    }
}

impl Shown {
    fn size(&self) -> [u32; 2] {
        [self.tex.title.width as u32, self.tex.title.height]
    }

    fn seen(&self) -> Seen<'_> {
        (&self.tex.resource, self.format)
    }

    fn is(self, format: DXGI_FORMAT, what: &str) -> Result<Shown, String> {
        if self.format == format { Ok(self) } else { Err(format!("{what}: a view of format {} where {} is known", self.format.0, format.0)) }
    }
}

impl Recorder {
    /// A flat texture an entry of a table shows, all of its first level as it is.
    ///
    /// # Safety
    /// As [`Self::says`].
    pub(super) unsafe fn shown(&mut self, pipe: Pipe, place: Place, what: &str) -> Result<Shown, String> {
        // SAFETY: the caller's.
        unsafe { self.shown_if_present(pipe, place, what) }?.ok_or_else(|| format!("{what} is not there"))
    }

    /// As above, distinguishing an absent input from an invalid view.
    unsafe fn shown_if_present(&mut self, pipe: Pipe, (slot, entry): Place, what: &str) -> Result<Option<Shown>, String> {
        // SAFETY: the caller's.
        let says = unsafe { self.says(pipe, slot, entry) };
        self.shown_record(says, what)
    }

    pub(super) fn shown_record(&self, says: Option<Says>, what: &str) -> Result<Option<Shown>, String> {
        let textures = &self.shared().textures;
        let (object, words, unordered) = match says {
            Some(Says::Shader { resource, desc }) => (Some(resource.object), desc, false),
            Some(Says::Unordered { resource, desc }) => (Some(resource.object), desc, true),
            Some(Says::Placed { resource, desc, unordered }) if resource[0] != D3D12_RESOURCE_DIMENSION_BUFFER.0 as u32 => {
                let address = self.shared().space.title_address(u64::from(desc[10]) | u64::from(desc[11]) << 32);
                (textures.target_at(address).or_else(|| textures.copied_at(address)), desc[..10].try_into().ok(), unordered)
            }
            _ => (None, None, false),
        };
        let Some(tex) = object.and_then(|object| textures.get(object)) else { return Ok(None) };
        Self::flat_view(tex, words.as_ref(), unordered, what).map(Some)
    }

    fn flat_view(tex: Arc<Tex>, words: Option<&[u32; 10]>, unordered: bool, what: &str) -> Result<Shown, String> {
        const FLAT: u32 = D3D12_SRV_DIMENSION_TEXTURE2D.0 as u32;
        let (words, part) = tex.view(words, unordered).ok_or_else(|| format!("{what} is a view that the card cannot have"))?;
        // (`D3D12_UAV_DIMENSION_TEXTURE2D` is the same number. Another order of the colours is a view our programs do not know.)
        let colours = match words[0] {
            2 | 10 | 24 | 28 | 29 => 0xfff,
            26 => 0x1ff,
            _ => 7,
        };
        let in_order = unordered || (words[2] ^ D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING) & colours == 0;
        let plain = words[1] == FLAT && part.first_mip == 0 && part.plane == 0 && in_order;
        if !plain || tex.title.samples > 1 {
            return Err(format!("{what} is not all of a flat texture ({words:x?})"));
        }
        Ok(Shown { tex, format: DXGI_FORMAT(words[0] as i32) })
    }

    /// Resolve the current dispatch's view, never an exposure from a previous picture.
    /// A persistent view can keep the texture after its object or address has left Textures.
    /// None: there is no such texture (any more), which is no failure.
    unsafe fn exposure(&mut self, pipe: Pipe) -> Result<Option<Exposure>, String> {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if !*ON.get_or_init(|| super::dlss_inputs::says("LARP_RR_RAW_EXPOSURE")) {
            // SAFETY: as for raw_solid.
            return Ok(unsafe { self.shown_if_present(pipe, EXPOSURE, "how bright the picture is") }?.map(Exposure::Target));
        }
        // SAFETY: the resolve's tables still belong to this recorder.
        let (record, slot) = unsafe { self.bound_entry(pipe, EXPOSURE.0, EXPOSURE.1) }.ok_or("missing exposure table entry")?;
        let views = &self.shared().views;
        // SAFETY: a nonzero record from this dispatch is readable until the next engine call.
        let says = if record == 0 { None } else { unsafe { views.read(record) } };
        let desc = match &says {
            // A null SRV reads zero. raw_energy's invalid-parameter path then preserves
            // traced samples without applying a made-up exposure or reusing stale history.
            None if record == 0 => return Ok(Some(Exposure::Null)),
            Some(Says::Shader { resource, .. }) if resource.object == 0 => return Ok(Some(Exposure::Null)),
            Some(Says::Shader { desc, .. }) => desc.as_ref(),
            Some(Says::Placed { unordered: false, resource, desc }) if resource[0] == D3D12_RESOURCE_DIMENSION_TEXTURE2D.0 as u32 => {
                if desc[10] == 0 && desc[11] == 0 {
                    return Ok(Some(Exposure::Null));
                }
                desc[..10].try_into().ok()
            }
            _ => return Err("invalid exposure SRV at table 0 entry 86".into()),
        };
        if let Some((resource, words, tex)) = views.texture_shown(slot) {
            if let Some(tex) = tex {
                return Self::flat_view(tex, desc, false, "exposure").map(|t| Some(Exposure::Target(t)));
            }
            // Uploaded textures keep their actual (possibly remapped) view words.
            if words[1] != D3D12_SRV_DIMENSION_TEXTURE2D.0 as u32 || words[2] & 7 != 0 || words[4] != 0 || words[6] != 0 {
                return Err("invalid uploaded exposure view".into());
            }
            return Ok(Some(Exposure::Uploaded(resource, DXGI_FORMAT(words[0] as i32))));
        }
        // Views::own_with installs a null SRV until the first write creates a target.
        // Only accept that state for a live, single-texel exposure target. A stale
        // name must never resolve to a new object that happens to share its address.
        if let Some(Says::Shader { resource, .. }) = &says {
            let Some(super::resources::What::Texture { desc: shape, .. }) = resource.what() else {
                return Err("exposure SRV no longer names a texture".into());
            };
            let shape = super::textures::Shape::of(&shape);
            if slot < super::views::TITLE && views.texture_in(slot) == 0 && shape.drawn()
                && (shape.dimension, shape.width, shape.height, shape.depth, shape.samples) == (3, 1, 1, 1, 1)
                && desc.is_none_or(|d| d[1] == D3D12_SRV_DIMENSION_TEXTURE2D.0 as u32)
                && self.shared().textures.id_of(resource.object).is_none()
            {
                return Ok(Some(Exposure::Null));
            }
        }
        // Ring views have no persistent keeper. Decode their original record as usual.
        Ok(self.shown_record(says, "exposure")?.map(Exposure::Target))
    }

    #[cfg(test)]
    pub(super) unsafe fn exposure_for_test(&mut self, pipe: Pipe) -> Result<Option<ID3D12Resource>, String> {
        // SAFETY: the fixture owns the context and its records.
        Ok(unsafe { self.exposure(pipe) }?.and_then(|e| e.seen().map(|(resource, _)| resource.clone())))
    }

    /// The card's address of at least so many bytes of constants. (The scales of light lie in a buffer: the engine has the card write them.)
    ///
    /// # Safety
    /// As [`Self::says`].
    pub(super) unsafe fn constants_shown(&mut self, pipe: Pipe, (slot, entry): Place, bytes: u32, what: &str) -> Result<u64, String> {
        // SAFETY: the caller's, both times.
        let Some((address, size)) = (unsafe { self.bytes_at(pipe, slot, entry) }) else {
            let says = unsafe { self.says(pipe, slot, entry) };
            return Err(format!("{what} are not there ({says:x?})"));
        };
        let space = &self.shared().space;
        let va = if size >= bytes.into() && space.backed(address, bytes.into()) { space.va(address) } else { 0 };
        if va == 0 { Err(format!("{what} are too few ({size}) or without memory")) } else { Ok(va) }
    }

    /// The last dispatch or draw may be one behind which something of ours stands. `counted`: the title's address of the numbers of groups, where the
    /// card counted them.
    ///
    /// # Safety
    /// As [`Self::draw`] and [`Self::dispatch`], right behind it. (Our list may be another one afterwards.)
    pub(super) unsafe fn follow_raw(&mut self, pipe: Pipe, counted: Option<u64>) {
        let [compute, vertex, pixel] = self.hashes();
        // SAFETY: the caller's.
        let done = unsafe {
            match (compute, vertex, pixel) {
                (Some(OPAQUE), ..) => self.remember_rays(pipe),
                (Some(CULL), ..) => self.keep_words(),
                (Some(super::raw_seen::HALVES), ..) => return self.seen_from(pipe),
                (Some(RESOLVE), ..) => self.raw_solid(pipe, counted),
                (Some(c), ..) if LAYERS.contains(&c) => {
                    if c == LAYERS[1] && !raw_glass() {
                        return;
                    }
                    self.raw_layer(pipe, counted, c == LAYERS[0])
                }
                (Some(BEHIND), ..) => self.keep_trace(pipe, TRACE),
                (None, Some(v), Some(p)) if v == BEHIND_DRAWN.0 && BEHIND_DRAWN.1.contains(&p) => self.keep_trace(pipe, TRACE_DRAWN),
                _ => return,
            }
        };
        if let Err(why) = done {
            fails(Some(self.shared().space.frames()), &why);
        }
    }

    unsafe fn remember_rays(&mut self, pipe: Pipe) -> Result<(), String> {
        let now = self.shared().space.frames();
        LAST_OPAQUE_FRAME.store(now, Relaxed);
        // SAFETY: the caller's, here and in the next ones.
        let rays = unsafe { self.shown(pipe, RAYS, "the words of the rays") }?.is(WORDS, "the words of the rays")?;
        held(&FRAMES).pending = Some((rays.tex, now));
        Ok(())
    }

    /// (Of three such dispatches in a frame the first is that of solid things.)
    unsafe fn keep_words(&mut self) -> Result<(), String> {
        let r = self.shared();
        let now = r.space.frames();
        let Some((rays, _)) = held(&FRAMES).pending.take().filter(|(_, frame)| now.saturating_sub(*frame) <= 1) else { return Ok(()) };
        let size = [rays.title.width as u32, rays.title.height];
        let ours = held(&FRAMES).place_words(&r.device, size, now)?;
        // SAFETY: as above; ours stays while a list may use it.
        let done = unsafe { self.aside_at(std::slice::from_ref(&rays), &[], |list| super::rr_hit::copy(list, &rays.resource, &ours, size)) };
        if done { Ok(()) } else { Err("no list to be had".into()) }
    }

    unsafe fn keep_trace(&mut self, pipe: Pipe, places: [Place; 2]) -> Result<(), String> {
        let r = self.shared();
        // SAFETY: as above.
        unsafe {
            let depth = self.shown(pipe, DEPTH, "depth")?;
            if pipe == Pipe::Graphics {
                let viewport: [u32; 6] = crate::title::get(self.ctx() + super::engine::at::VIEWPORT);
                let [x, y, w, h, ..] = viewport.map(f32::from_bits);
                if [x, y] != [0.0; 2] || [w, h].map(|n| n.round() as u32) != depth.size() {
                    // (Another picture's.)
                    return Ok(());
                }
            }
            let far = self.shown(pipe, places[0], "how far rays went")?.is(TRACED[0], "how far rays went")?;
            let owners = self.shown(pipe, places[1], "whose rays they are")?.is(TRACED[1], "whose rays they are")?;
            let size = far.size();
            if owners.size() != size || size != depth.size() && size != half(depth.size()) {
                return Err(format!("the rays are {size:?} and {:?} for a picture of {:?}", owners.size(), depth.size()));
            }
            let ours = held(&FRAMES).place_trace(&r.device, size, depth.tex.id, r.space.frames())?;
            let done = self.aside_at(&[far.tex.clone(), owners.tex.clone()], &[], |list| {
                super::rr_hit::copies(list, [(&far.tex.resource, &ours[0]), (&owners.tex.resource, &ours[1])], size);
            });
            if done { Ok(()) } else { Err("no list to be had".into()) }
        }
    }

    unsafe fn raw_solid(&mut self, pipe: Pipe, counted: Option<u64>) -> Result<(), String> {
        let r = self.shared();
        let now = r.space.frames();
        // SAFETY: as above.
        unsafe {
            let samples = self.shown(pipe, SAMPLES, "the samples of what is mirrored")?.is(DXGI_FORMAT_R11G11B10_FLOAT, "the samples of what is mirrored")?;
            let surfaces = self.shown(pipe, SURFACES, "how surfaces face")?;
            // Some pictures have no exposure. Leave the engine's result in place
            // as before, without treating this as either a failure or a recovery.
            let Some(exposure) = self.exposure(pipe)? else {
                fails(None, "how bright the picture is is not there");
                return Ok(());
            };
            let [a, b] = [0, 1].map(|i| self.shown(pipe, OUTPUTS[i], "a place for what is mirrored").and_then(|t| t.is(WORDS, "a place for what is mirrored")));
            let outputs = [a?, b?];
            let scales = self.constants_shown(pipe, SCALES, 8, "the scales of light")?;
            let frame = self.constants_shown(pipe, FRAME, FRAME_BYTES, "the frame's constants")?;
            // (The size of a picture is that of all it has.)
            let size = samples.size();
            if [&surfaces, &outputs[0], &outputs[1]].iter().any(|t| t.size() != size) {
                return Err(format!("what is mirrored has other sizes: {size:?}, {:?}, {:?}, {:?}", surfaces.size(), outputs[0].size(), outputs[1].size()));
            }
            // (If they were not sorted out in this frame they are where they were.)
            let (rays, theirs) = {
                let mut frames = held(&FRAMES);
                match frames.pending.take().filter(|(_, frame)| now.saturating_sub(*frame) <= 1) {
                    Some((rays, _)) => (Some((rays.resource.clone(), [rays.title.width as u32, rays.title.height])), Some(rays)),
                    None => (frames.words.as_ref().filter(|w| now.abs_diff(w.frame) <= FRESH).map(|w| (w.textures[0].clone(), w.size)), None),
                }
            };
            let (rays, grid) = rays.ok_or("the words of the rays were not kept")?;
            if grid != size && grid != half(size) {
                return Err(format!("the rays are {grid:?} for a picture of {size:?}"));
            }
            let counted = self.groups_at(counted);
            let target = match &exposure { Exposure::Target(t) => Some(t.tex.clone()), _ => None };
            let read: Vec<_> = [samples.tex.clone(), surfaces.tex.clone()].into_iter().chain(target).chain(theirs).collect();
            let written = outputs.each_ref().map(|t| t.tex.clone());
            let what = Energy {
                reads: [samples.seen(), (&rays, WORDS), surfaces.seen()],
                exposure: exposure.seen(),
                writes: [outputs[0].seen(), outputs[1].seen()],
                scales,
                frame,
                counted,
                size,
                half: grid != size,
                finite: finite_only(),
                rough: rough(),
                alike: alike(),
            };
            let mut done = Err("no list to be had".to_owned());
            let buffers = [(scales, 8), (frame, u64::from(FRAME_BYTES)), (counted.unwrap_or(0), 12)];
            self.aside_reading(&read, &written, &buffers[..2 + usize::from(counted.is_some())], |list| done = energy(&r.device, list, &what));
            done.inspect(|()| {
                if BACKOFF.reset(rr::recover().then_some(now)) {
                    tracing::info!("Max Ray Tracing: active again");
                    super::dlss::log_state("raw_resumed");
                }
            })
        }
    }

    unsafe fn raw_layer(&mut self, pipe: Pipe, counted: Option<u64>, water: bool) -> Result<(), String> {
        let r = self.shared();
        // SAFETY: as above.
        unsafe {
            let [a, b] = [0, 1].map(|i| self.shown(pipe, LAYER_OUTPUTS[i], "a place for a layer").and_then(|t| t.is(WORDS, "a place for a layer")));
            let outputs = match (&a, &b) {
                (Ok(a), Ok(b)) => [a, b],
                (Ok(one), Err(_)) | (Err(_), Ok(one)) => [one, one],
                (Err(why), Err(_)) => return Err(why.clone()),
            };
            let samples = self.shown(pipe, LAYER_SAMPLES, "the samples of a layer")?;
            if ![DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R32G32B32A32_FLOAT].contains(&samples.format) {
                return Err(format!("the samples of a layer have format {}", samples.format.0));
            }
            let owners = self.shown(pipe, LAYER_OWNERS, "whose samples a layer has")?.is(WORDS, "whose samples a layer has")?;
            if outputs.iter().any(|o| [samples.tex.id, owners.tex.id].contains(&o.tex.id)) {
                return Err("a layer is written where it is read".into());
            }
            let size = samples.size();
            if [&owners, outputs[0], outputs[1]].iter().any(|t| t.size() != size) {
                return Err(format!("a layer has other sizes: {size:?}, {:?}, {:?}, {:?}", owners.size(), outputs[0].size(), outputs[1].size()));
            }
            let (counted, nothing) = (self.groups_at(counted), r.nothing.va);
            let (read, written) = ([samples.tex.clone(), owners.tex.clone()], outputs.map(|t| t.tex.clone()));
            let mut done = Err("no list to be had".to_owned());
            let buffers = counted.map(|va| (va, 12));
            self.aside_reading(&read, &written, buffers.as_slice(), |list| {
                let (tries, writes) = (tries(), [outputs[0].seen(), outputs[1].seen()]);
                if water && tries.glows() {
                    let of = rr::glow::Layer { samples: samples.seen(), owners: owners.seen(), writes, size, counted, nothing };
                    let how = rr::glow::How { times: (1 << tries.cap) as f32, frames: (6 << tries.keep) as f32, spread: tries.spread as f32 * 0.2, evenly: tries.even as f32 * 0.5, waves: tries.waves as f32 * 0.5, gain: 1.0 + tries.gain as f32 * 0.25 };
                    match rr::glow::record(&r.device, list, r.space.frames(), &of, how) {
                        Ok(true) => return done = Ok(()),
                        Ok(false) => {}
                        Err(why) => return done = Err(why),
                    }
                }
                done = layer(&r.device, list, [samples.seen(), owners.seen()], writes, size, counted, nothing, water.then(|| tries.evens()));
            });
            done
        }
    }

    /// The card's address of the numbers of groups at a title address.
    fn groups_at(&self, counted: Option<u64>) -> Option<u64> {
        let space = &self.shared().space;
        counted.map(|address| space.va(space.title_address(address))).filter(|&va| va != 0)
    }
}

#[cfg(test)]
#[path = "raw_tests.rs"]
mod tests;

#[cfg(test)]
mod status_tests {
    use super::*;

    #[test]
    fn whoever_has_ray_reconstruction_stays_while_the_engine_is_changed() {
        let stays = |wish, dlss: bool, anr: bool| stays(wish, || dlss, || anr);
        for wish in [Who::Own, Who::Fsr, Who::Xess] {
            // (As it was before there was ANR: DLSS if it is there.)
            assert_eq!([stays(wish, true, false), stays(wish, true, true)], [Who::Dlss; 2], "{wish:?}");
            assert_eq!([stays(wish, false, true), stays(wish, false, false)], [Who::Anr, wish]);
        }
        assert_eq!([stays(Who::Dlss, true, true), stays(Who::Anr, true, true)], [Who::Dlss, Who::Anr]);
        assert_eq!(stays(Who::Anr, true, false), Who::Dlss, "one that does no Ray Reconstruction here");
    }

    #[test]
    fn a_return_is_said_once_after_each_warning() {
        let warned = AtomicBool::new(false);
        assert!(!back(&warned));
        for _ in 0..2 {
            warned.store(true, Relaxed);
            assert!(back(&warned));
            assert!(!back(&warned));
        }
    }

    #[test]
    fn no_reflections_or_no_camera_is_not_a_missing_trace() {
        let backoff = rr::Backoff::new(MOST);
        assert!(!expects_distance(1, 0, true));
        assert!(expects_distance(1 + FRESH, 1, true));
        for now in 2 + FRESH..602 + FRESH {
            for (opaque, view) in [(1, true), (now, false)] {
                if expects_distance(now, opaque, view) {
                    count_failure(&backoff, Some(now), opaque, now * 16, true);
                }
            }
        }
        assert_eq!(backoff.failed(), 0);
        assert!(!backoff.waiting(|| 0));
    }

    #[test]
    fn five_failed_passes_count_once_and_retries_slow_until_success() {
        let backoff = rr::Backoff::new(MOST);
        let mut frame = 0;
        let mut ms = 0;
        for (attempt, seconds) in [10, 30, 60, 60, 10].into_iter().enumerate() {
            for bad in 1..=MOST {
                frame += 1;
                ms += 16;
                for pass in 0..5 {
                    let pause = count_failure(&backoff, Some(frame), frame, ms, true);
                    assert_eq!(pause, (bad == MOST && pass == 0).then_some(seconds));
                }
                assert_eq!(backoff.failed(), bad % MOST);
            }
            assert!(backoff.waiting(|| ms + seconds * 1000 - 1));
            ms += seconds * 1000;
            assert!(!backoff.waiting(|| ms));
            assert_eq!(backoff.failed(), 0);
            // A new opaque run clears a partial streak, but keeps the accumulated delay.
            frame += 1;
            assert_eq!(count_failure(&backoff, Some(frame), frame, ms, true), None);
            assert_eq!(backoff.failed(), 1);
            backoff.restart_count();
            assert_eq!(backoff.failed(), 0);
            if attempt == 3 {
                assert!(backoff.reset(Some(frame)));
                assert!(!backoff.reset(Some(frame)));
            }
        }
    }

    #[test]
    fn a_budget_pause_overrides_the_previous_frames_dispatch() {
        for goes in [true, false] {
            assert_eq!(armed_status(true, true, true, goes), LOW_VRAM);
            assert!(armed_status(false, false, true, goes).contains("turn it on"));
            assert!(armed_status(true, false, true, goes).contains("unavailable"));
        }
    }

    #[test]
    fn recovery_waits_for_raw_rays_before_reporting_active() {
        assert!(armed_status(true, true, false, false).starts_with("Ready,"));
        assert!(armed_status(true, true, false, true).starts_with("Active:"));
        assert!(armed_status(false, false, false, false).starts_with("Waiting"));
    }
}
