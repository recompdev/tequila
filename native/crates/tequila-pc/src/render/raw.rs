//! Max Ray Tracing ("Beer RR", the setting `beer_rr` or `LARP_RR_RAW_TITLE=beer`): Ray Reconstruction gets every ray of what the world mirrors as it
//! came, where it otherwise gets the engine's smoothed picture of a quarter of them.
//!
//! The title is changed for it before it runs ([`super::raw_title`]), so the choice counts at the next start. Then, while Ray Reconstruction makes the
//! pictures:
//!
//! * the five programs that say which rays are traced, and for what surfaces ([`PROGRAMS`]), run in another form ([`REFLECTIONS`]);
//! * behind the engine's pass that lays the reflections of solid things over those before, a program of ours writes this frame's rays in the place of
//!   its result, weighed as its own passes would have on average (`shaders/raw_energy.hlsl`); behind those of water and glass, plainly
//!   (`shaders/raw_layers.hlsl`);
//! * how far each ray went is copied where it is traced, and is what Ray Reconstruction is told of that (`shaders/raw_distance.hlsl`).
//!
//! In between (a menu, Ray Reconstruction switched off) the engine's programs run as they are, but for the one that writes which surfaces are smooth
//! enough: that one is in the form that goes beside ours ([`TITLES`]). If something is missing the title stays as it is, and the log says what.
//!
//! From Tequila's `crates/larp-gpu/src/rrraw.rs` and `rrraw/` and `crates/larp-hle/src/rrtitle.rs`, after larp-more-better v0.8.1 (Beer) and
//! Foxhound's beer (GPL-3.0-or-later). (That the engine frees two of its lists twice when nothing is made larger, see `engine/ultra.rs`, and that water
//! turns to squares if the size changes in play, which it never does here, LarpSandwich Native by MochaMishu has found too.)
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::*};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::desc::Stage;
use super::dlss::{GONE, held};
use super::engine::Pipe;
use super::pack::{Pack, REFLECTIONS, TITLES};
use super::passes::{Is, Pass, Seen, texture, turn};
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

/// Whether this start is to have it.
pub(super) fn wanted() -> bool {
    let of = |name| std::env::var(name).ok();
    wants(of("LARP_RR_RAW_TITLE").as_deref(), of("LARP_RR_RAW").as_deref(), ASKED.load(Relaxed)).0
}

/// The programs that say which rays are traced, and for what surfaces. The last writes how smooth surfaces are.
const OPAQUE: u64 = 0xfd83_93c7_f4e0_e3da;
const CULL: u64 = 0x03e3_e267_83a5_799b;
const MATERIAL: u64 = 0xf0c9_1b4d_2578_f5bf;
const PROGRAMS: [u64; 5] = [OPAQUE, 0x0494_59e0_c78e_0d50, 0x1127_6d0c_8bbe_180a, CULL, MATERIAL];

/// The pipelines it takes, by hash and form.
pub(super) fn forms() -> Vec<(u64, u8)> {
    PROGRAMS.into_iter().map(|hash| (hash, REFLECTIONS)).chain([(MATERIAL, TITLES)]).collect()
}

static ARMED: AtomicBool = AtomicBool::new(false);
static GIVEN_UP: AtomicBool = AtomicBool::new(false);
static REFUSED: AtomicBool = AtomicBool::new(false);

/// The title is changed for it.
#[inline]
pub(crate) fn armed() -> bool {
    ARMED.load(Relaxed)
}

/// Changes the title for it, if it is wanted and all it needs is there; else the log says what is not, and everything is as without it. An error: the
/// title must not be started.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet. Behind [`upscaler::install`].
pub(super) unsafe fn install(base: usize, pack: &Pack, device: &ID3D12Device) -> Result<(), String> {
    let of = |name| std::env::var(name).ok();
    let (on, why) = wants(of("LARP_RR_RAW_TITLE").as_deref(), of("LARP_RR_RAW").as_deref(), ASKED.load(Relaxed));
    if let Some(why) = why {
        tracing::warn!("Max Ray Tracing: {why}");
    }
    if !on {
        return Ok(());
    }
    for name in ["LARP_RR_RAW_KEEP", "LARP_RR_RAW_GUIDES", "LARP_RR_RAW_SPECMV"] {
        if of(name).is_some_and(|v| !v.trim().is_empty()) {
            tracing::warn!("Max Ray Tracing: {name} does nothing here");
        }
    }
    let there = || {
        if upscaler::wish() != Who::Dlss {
            return Err("it needs DLSS, which is not chosen or not to be had".to_owned());
        }
        if !rr::on() {
            return Err("it needs Ray Reconstruction, which is not switched on or not to be had".to_owned());
        }
        let room = super::card::memory_used().map_or(0, |[_, room]| room);
        if !rr::enough_card_for_raw(room, rr::forced()) {
            return Err(format!(
                "this card has {} MiB of memory, where Ray Reconstruction steps aside under frame generation or memory pressure, leaving Max Ray Tracing without a denoiser (LARP_RR_FORCE=1 overrides)",
                room >> 20
            ));
        }
        for (hash, form) in forms() {
            match pack.second(hash, Stage::Compute, form) {
                Some(Ok(_)) => {}
                Some(Err(why)) => return Err(why),
                None => return Err(format!("the pack has no form {form} of program {hash:016x}")),
            }
        }
        make_passes(device)
    };
    // SAFETY: the caller's.
    let done = there().map_err(Refused::AsItWas).and_then(|()| unsafe { raw_title::change(base) });
    match done {
        Ok(()) => {
            ARMED.store(true, Relaxed);
            tracing::info!("Max Ray Tracing: the engine is changed for it: Ray Reconstruction gets every ray of what is mirrored as it came");
            Ok(())
        }
        Err(Refused::AsItWas(why)) => {
            REFUSED.store(true, Relaxed);
            tracing::warn!("Max Ray Tracing: not in this run, Ray Reconstruction works as without it: {why}");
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

/// The upscaler that is had for `wish`: the engine is changed for Ray Reconstruction, so DLSS stays until the next start.
pub(super) fn held_by(wish: Who) -> Who {
    static SAID: AtomicBool = AtomicBool::new(false);
    if wish == Who::Dlss || !armed() || !Who::Dlss.there() {
        return wish;
    }
    if !SAID.swap(true, Relaxed) {
        tracing::warn!("Max Ray Tracing: another upscaler needs a restart of the game; DLSS stays until then");
    }
    Who::Dlss
}

/// How it stands, for the menu.
pub(crate) fn status() -> &'static str {
    if REFUSED.load(Relaxed) || GIVEN_UP.load(Relaxed) {
        "Not active: turn on DLSS and Ray Reconstruction, then restart the game. The log says what was missing."
    } else if !armed() {
        if wanted() { "Counts from the next start of the game." } else { "Off." }
    } else if goes() {
        "Active: Ray Reconstruction gets the raw reflection rays."
    } else if !rr::on() {
        "Waiting for Ray Reconstruction: turn it on to use Max Ray Tracing."
    } else {
        "Ready, not used in this picture."
    }
}

// ---- Which frames have it ------------------------------------------------------------------------------------------------------------------------

static GOES: AtomicBool = AtomicBool::new(false);

/// The rays of the frame that is recorded are raw.
#[inline]
pub(super) fn goes() -> bool {
    GOES.load(Relaxed)
}

/// The form a dispatch of `hash` is to have, asked right before it. All of a frame go one way: the first of its programs decides.
#[inline]
pub(super) fn form(hash: u64, programs: &Programs) -> u8 {
    if !armed() || !PROGRAMS.contains(&hash) {
        return 0;
    }
    if hash == OPAQUE {
        let there = || PROGRAMS.iter().all(|&hash| programs.second(hash, REFLECTIONS).is_some());
        let goes = rr::on() && !GIVEN_UP.load(Relaxed) && upscaler::who() == Who::Dlss && there();
        if GOES.swap(goes, Relaxed) != goes {
            static CHANGES: AtomicU32 = AtomicU32::new(0);
            let n = CHANGES.fetch_add(1, Relaxed) + 1;
            if n <= 10 || n.is_multiple_of(100) {
                tracing::info!(n, "Max Ray Tracing: {}", if goes { "the rays go to Ray Reconstruction as they came" } else { "the engine's own reflections" });
            }
        }
    }
    match (goes(), hash) {
        (true, _) => REFLECTIONS,
        (false, MATERIAL) => TITLES,
        _ => 0,
    }
}

/// Of the last picture Ray Reconstruction made: 1 its rays were smoothed, 2 raw; nought: it made none.
static PICTURE: AtomicU8 = AtomicU8::new(0);

/// Whether what it knows of the frames before is of the other kind of rays.
pub(super) fn begins() -> bool {
    armed() && PICTURE.load(Relaxed) != 1 + u8::from(goes())
}

/// It made a picture, or did not.
pub(super) fn made(it: bool) {
    PICTURE.store(if it { 1 + u8::from(goes()) } else { 0 }, Relaxed);
}

static FAILED: AtomicU32 = AtomicU32::new(0);

/// A part of a frame is not as it should be. After so many in a row the engine's own reflections are back.
fn fails(why: &str) {
    const MOST: u32 = 120;
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut said = held(&SAID);
    if said.len() < 20 && !said.iter().any(|s| s == why) {
        tracing::warn!("Max Ray Tracing: a frame without a part of it: {why}");
        said.push(why.to_owned());
    }
    if FAILED.fetch_add(1, Relaxed) + 1 >= MOST && !GIVEN_UP.swap(true, Relaxed) {
        tracing::warn!("Max Ray Tracing: given up until the game ends; Ray Reconstruction goes on with the engine's own reflections");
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

const WORDS: DXGI_FORMAT = DXGI_FORMAT_R32_UINT;
const TRACED: [DXGI_FORMAT; 2] = [DXGI_FORMAT_R16G16_FLOAT, DXGI_FORMAT_R32_UINT];

impl Frames {
    fn leave(&mut self, old: impl IntoIterator<Item = ID3D12Resource>) {
        self.left.retain(|(since, _)| since.elapsed() < GONE);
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
            energy: Pass::with_buffers(device, include_bytes!("../../shaders/raw_energy.dxil"), 5, 4, 2, 3)?,
            layers: Pass::with_buffers(device, include_bytes!("../../shaders/raw_layers.dxil"), 4, 2, 2, 1)?,
            distance: Pass::new(device, include_bytes!("../../shaders/raw_distance.dxil"), 18, 4, 1)?,
        });
    }
    Ok(())
}

/// Does something with textures that are at home, and are written by programs meanwhile.
fn written(list: &ID3D12GraphicsCommandList7, [a, b]: [&ID3D12Resource; 2], f: impl FnOnce()) {
    let all = [Some(a), (a != b).then_some(b)];
    all.iter().flatten().for_each(|t| turn(list, t, Is::Home, Is::Written));
    f();
    all.iter().flatten().for_each(|t| turn(list, t, Is::Written, Is::Home));
}

/// What [`energy`] is made of, all at home.
struct Energy<'a> {
    /// The samples of the rays; which ray each pixel has; how surfaces face and how smooth they are; how bright the picture is.
    reads: [Seen<'a>; 4],
    writes: [Seen<'a>; 2],
    /// The card's addresses of two of the engine's constants, and of the numbers of groups of its dispatch, if the card counted them.
    scales: u64,
    frame: u64,
    counted: Option<u64>,
    size: [u32; 2],
    half: bool,
}

fn energy(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, e: &Energy) -> Result<(), String> {
    let mut passes = held(&PASSES);
    let pass = &mut passes.as_mut().ok_or("no programs of ours")?.energy;
    let [first, second] = e.writes;
    let words = [e.size[0], e.size[1], e.half.into(), (first.0 != second.0).into(), e.counted.is_some().into()];
    let buffers = [e.scales, e.frame, e.counted.unwrap_or(e.scales)];
    written(list, [first.0, second.0], || pass.run_with(device, list, &words, &e.reads.map(Some), &e.writes, &buffers, e.size.map(|n| n.div_ceil(16))));
    Ok(())
}

/// The samples of what water or glass mirrors, and whose they are, go into the two targets of the engine's. `counted`: as [`Energy::counted`];
/// `nothing`: an address of noughts.
fn layer(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, reads: [Seen; 2], writes: [Seen; 2], size: [u32; 2], counted: Option<u64>, nothing: u64) -> Result<(), String> {
    let mut passes = held(&PASSES);
    let pass = &mut passes.as_mut().ok_or("no programs of ours")?.layers;
    let words = [size[0], size[1], (writes[0].0 != writes[1].0).into(), counted.is_some().into()];
    written(list, [writes[0].0, writes[1].0], || pass.run_with(device, list, &words, &reads.map(Some), &writes, &[counted.unwrap_or(nothing)], size.map(|n| n.div_ceil(8))));
    Ok(())
}

/// Tells how far mirrored light went from the rays themselves, in the place of what the engine's filter left: into `out`, by the way surfaces face
/// (`facing`) and `depth`. All of them are at home, before and after. (Nothing is done where no ray of this picture was kept.)
pub(super) fn distance(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList7,
    facing: Seen,
    (depth, of): (Seen, u32),
    out: Seen,
    (view, jitter): (Option<&View>, [f32; 2]),
    render: [u32; 2],
    now: u64,
) -> Result<(), String> {
    if !goes() {
        return Ok(());
    }
    let frames = held(&FRAMES);
    let kept = frames.traces.iter().find(|t| t.depth == of && now.abs_diff(t.frame) <= FRESH && (t.size == render || t.size == half(render)));
    let (Some(kept), Some(view)) = (kept, view) else {
        fails("how far the rays of this picture went is not known");
        return Ok(());
    };
    let lens = view.lens();
    let mut words = [0u32; 18];
    words[..4].copy_from_slice(&[render[0], render[1], kept.size[0], kept.size[1]]);
    words[4..17].copy_from_slice(&lens.map(f32::to_bits));
    // (With the camera of another frame no ray would be found where it is looked for.)
    words[17] = view.moved(jitter, render).into();
    let reads = [Some(facing), Some((&kept.textures[0], TRACED[0])), Some((&kept.textures[1], TRACED[1])), Some(depth)];
    let mut passes = held(&PASSES);
    let pass = &mut passes.as_mut().ok_or("no programs of ours")?.distance;
    turn(list, out.0, Is::Home, Is::Written);
    pass.run(device, list, &words, &reads, &[out], render.map(|n| n.div_ceil(8)));
    turn(list, out.0, Is::Written, Is::Home);
    Ok(())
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
struct Shown {
    tex: Arc<Tex>,
    format: DXGI_FORMAT,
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
    unsafe fn shown(&mut self, pipe: Pipe, (slot, entry): Place, what: &str) -> Result<Shown, String> {
        const FLAT: u32 = D3D12_SRV_DIMENSION_TEXTURE2D.0 as u32;
        // SAFETY: the caller's.
        let says = unsafe { self.says(pipe, slot, entry) };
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
        let tex = object.and_then(|object| textures.get(object)).ok_or_else(|| format!("{what} is not there"))?;
        let (words, part) = tex.view(words.as_ref(), unordered).ok_or_else(|| format!("{what} is a view that the card cannot have"))?;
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

    /// The card's address of at least so many bytes of constants. (The scales of light lie in a buffer: the engine has the card write them.)
    ///
    /// # Safety
    /// As [`Self::says`].
    unsafe fn constants_shown(&mut self, pipe: Pipe, (slot, entry): Place, bytes: u32, what: &str) -> Result<u64, String> {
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
                (Some(RESOLVE), ..) => self.raw_solid(pipe, counted).inspect(|()| FAILED.store(0, Relaxed)),
                (Some(c), ..) if LAYERS.contains(&c) => self.raw_layer(pipe, counted),
                (Some(BEHIND), ..) => self.keep_trace(pipe, TRACE),
                (None, Some(v), Some(p)) if v == BEHIND_DRAWN.0 && BEHIND_DRAWN.1.contains(&p) => self.keep_trace(pipe, TRACE_DRAWN),
                _ => return,
            }
        };
        if let Err(why) = done {
            fails(&why);
        }
    }

    unsafe fn remember_rays(&mut self, pipe: Pipe) -> Result<(), String> {
        // SAFETY: the caller's, here and in the next ones.
        let rays = unsafe { self.shown(pipe, RAYS, "the words of the rays") }?.is(WORDS, "the words of the rays")?;
        held(&FRAMES).pending = Some((rays.tex, self.shared().space.frames()));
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
                super::rr_hit::copy(list, &far.tex.resource, &ours[0], size);
                super::rr_hit::copy(list, &owners.tex.resource, &ours[1], size);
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
            let exposure = self.shown(pipe, EXPOSURE, "how bright the picture is")?;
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
            let read: Vec<_> = [&samples, &surfaces, &exposure].iter().map(|t| t.tex.clone()).chain(theirs).collect();
            let written = outputs.each_ref().map(|t| t.tex.clone());
            let what = Energy {
                reads: [samples.seen(), (&rays, WORDS), surfaces.seen(), exposure.seen()],
                writes: [outputs[0].seen(), outputs[1].seen()],
                scales,
                frame,
                counted,
                size,
                half: grid != size,
            };
            let mut done = Err("no list to be had".to_owned());
            self.aside_at(&read, &written, |list| done = energy(&r.device, list, &what));
            done
        }
    }

    unsafe fn raw_layer(&mut self, pipe: Pipe, counted: Option<u64>) -> Result<(), String> {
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
            self.aside_at(&read, &written, |list| done = layer(&r.device, list, [samples.seen(), owners.seen()], [outputs[0].seen(), outputs[1].seen()], size, counted, nothing));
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
