//! Apex Neural Rendering (ANR) in the place of the engine's upscaler, with Ray Reconstruction where the player has that on, on cards of every maker.
//! Experimental. Its pictures between frames are [`super::anrfg`].
//!
//! The library is not a part of Tequila: its makers do not let others pass it on. The player gets it (<https://github.com/apex-compute/ANR>) and puts it
//! into the folder `anr` beside `tequila.exe`, or the one `LARP_ANR_PATH` names. [`tequila_anr`] calls it; here is what it has to do with the engine.
//!
//! **It gets ready beside the game.** To begin takes it seconds, the first time on a PC up to minutes. So a thread of ours does that as soon as somebody
//! wants it, and until then it counts as not there: the upscaler of before (or the best one there is) makes the pictures. Once it has what the picture
//! of now takes, the engine is reset as for any change of the upscaler ([`super::upscaler::frame_begins`]). If it fails, it is not there any more, and
//! the same way leads back.
//!
//! **A list of its own.** The library watches the card's lists, and moves what a list does after its work into one of its own. So its work is the last
//! of a list of ours: what it reads is made ready in the list before, and what is done to its picture goes into the one behind.
//!
//! What the engine says is read by [`super::dlss`], which calls [`picture`].
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::*};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use tequila_anr::{Feature, Kind, Level, Library};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::Interface;

use super::dlss::{self, held};
use super::dlss_inputs::{self, Masks, Numbers, done_with, room};
use super::generate::Said;
use super::passes::{Batch, Is, plain, turn, turn_batch, turn_pair};
use super::recorder::{Recorder, Renderer};
use super::textures::Tex;
use super::{anr_light, card, raw, raw_shadows, rr, sharpen};

// ---- The library --------------------------------------------------------------------------------------------------------------------------

/// How far it is: nobody asked, it begins, it has begun, it failed.
static STAGE: AtomicU8 = AtomicU8::new(ASLEEP);
const ASLEEP: u8 = 0;
const BEGINS: u8 = 1;
const BEGUN: u8 = 2;
const FAILED: u8 = 3;

static LIBRARY: OnceLock<Arc<Library>> = OnceLock::new();
/// Why it is not to be had for the rest of this run.
static WHY: OnceLock<String> = OnceLock::new();
/// Why it does not take the noise out of rays, once that is known.
static NO_RAYS: OnceLock<String> = OnceLock::new();
/// It has what the picture of now takes, and may take over.
static UP: AtomicBool = AtomicBool::new(false);
/// Since when what the first picture takes is being made.
static WARMS: Mutex<Option<Instant>> = Mutex::new(None);
/// Whether the plain one was made in this run, and that with the rays.
static MADE: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];

fn tell(level: Level, text: &str) {
    match level {
        Level::Error => tracing::error!(target: "anr", "ANR says: {text}"),
        Level::Warning => tracing::warn!(target: "anr", "ANR says: {text}"),
        Level::Info => tracing::info!(target: "anr", "ANR says: {text}"),
    }
}

/// The folder it is in: the one somebody names, else `anr` beside `tequila.exe`.
fn folder() -> Option<PathBuf> {
    let named = std::env::var("LARP_ANR_PATH").ok().map(|p| p.trim().to_owned()).filter(|p| !p.is_empty()).map(PathBuf::from);
    named.or_else(|| crate::mods::beside("anr"))
}

/// Whether the player has put it there. (Looked at every other second: they may do it while the game runs.)
fn put_there() -> bool {
    static SEEN: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut seen = held(&SEEN);
    if let Some((at, there)) = *seen
        && at.elapsed() < Duration::from_secs(2)
    {
        return there;
    }
    let there = folder().is_some_and(|f| f.join(tequila_anr::LIBRARY).is_file());
    *seen = Some((Instant::now(), there));
    there
}

/// Somebody wants it: it begins on a thread of its own, once in a run.
pub(super) fn begin() {
    if STAGE.load(Acquire) != ASLEEP || !put_there() {
        return;
    }
    let Some(card) = card::get() else { return };
    if STAGE.compare_exchange(ASLEEP, BEGINS, AcqRel, Acquire).is_err() {
        return;
    }
    let work = move || {
        let began = Instant::now();
        let folder = folder().unwrap_or_default();
        tracing::info!("ANR (experimental): begins, from {}", folder.display());
        // SAFETY: the card's device stays until the program ends.
        match unsafe { Library::begin(&folder, card.device.as_raw(), tell) } {
            Ok(library) => {
                for kind in [Kind::Upscaler, Kind::Rays, Kind::Frames] {
                    match library.able(kind) {
                        Ok(able) => tracing::info!("ANR: {kind:?}: to be had on {} by its way \"{}\"{}{}", able.card, able.path, if able.note.is_empty() { "" } else { ": " }, able.note),
                        Err(why) => {
                            tracing::warn!("ANR: {kind:?}: not to be had: {why}");
                            if kind == Kind::Rays {
                                let _ = NO_RAYS.set(why);
                            }
                        }
                    }
                }
                super::generate::offered_by_anr(library.able(Kind::Frames).map(|able| able.most_between));
                tracing::info!("ANR: begun in {:.1} s", began.elapsed().as_secs_f32());
                let _ = LIBRARY.set(library);
                STAGE.store(BEGUN, Release);
            }
            Err(why) => {
                super::generate::offered_by_anr(Err(why.clone()));
                fails(why);
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("ANR begins".into()).spawn(work) {
        fails(format!("no thread for it: {e}"));
    }
}

fn fails(why: String) {
    tracing::error!("ANR: not to be had in this run: {why}. Another upscaler takes its place");
    let _ = WHY.set(why);
    UP.store(false, Release);
    STAGE.store(FAILED, Release);
}

/// Once it has begun; none while it does, or if it failed.
pub(super) fn library() -> Option<Arc<Library>> {
    (STAGE.load(Acquire) == BEGUN).then(|| LIBRARY.get().cloned()).flatten()
}

/// Whether it can make the engine's picture now. Asked for each frame while it is chosen, which is what gets it ready.
pub(super) fn there() -> bool {
    if UP.load(Acquire) {
        return true;
    }
    begin();
    let Some(library) = library() else { return false };
    let shape = *held(&SHAPE);
    match shape {
        Some(shape) => {
            warm(library, shape);
            false
        }
        // (The engine has not begun with any: it can as well begin with this one, which gets ready while it loads.)
        None => true,
    }
}

/// Whether it does Ray Reconstruction here, as far as is known.
pub(super) fn rays() -> bool {
    STAGE.load(Acquire) == BEGUN && NO_RAYS.get().is_none()
}

/// It is chosen and may yet come: what takes the engine's calls has to be in place for it.
pub(super) fn may_come() -> bool {
    STAGE.load(Acquire) != FAILED && put_there()
}

/// Waits until it has begun or failed, for so long at the most: whether it does Ray Reconstruction. For a choice that holds for the whole run.
pub(super) fn rays_after(most: Duration) -> Result<(), String> {
    let began = Instant::now();
    begin();
    while STAGE.load(Acquire) == BEGINS && began.elapsed() < most {
        std::thread::sleep(Duration::from_millis(20));
    }
    match STAGE.load(Acquire) {
        BEGUN => NO_RAYS.get().map_or(Ok(()), |why| Err(format!("ANR does no Ray Reconstruction here: {why}"))),
        ASLEEP => Err("ANR is chosen, and its files are not in the folder anr beside tequila.exe".into()),
        BEGINS => Err("ANR is not ready yet. The first time on a PC takes it long: start the game again".into()),
        _ => Err(format!("ANR failed: {}", WHY.get().map_or("", String::as_str))),
    }
}

/// How it stands, for a player who chose it and does not see it.
pub(super) fn stands() -> String {
    match STAGE.load(Acquire) {
        ASLEEP => "ANR (experimental) is not in the folder anr. The launcher's Runtimes page says how to get it.".into(),
        BEGINS => "ANR (experimental) gets ready. The first time can take minutes.".into(),
        BEGUN if UP.load(Acquire) => "ANR (experimental) is ready.".into(),
        BEGUN => "ANR (experimental) is ready soon: it takes over by itself.".into(),
        _ => format!("ANR failed, until the next start: {}", WHY.get().map_or("the log says why", String::as_str)),
    }
}

/// The library's version is only in its files; the one this was made for stands in the panels.
pub(super) fn version() -> Option<String> {
    LIBRARY.get().map(|_| tequila_anr::TRIED_WITH.to_owned())
}

// ---- What it makes the pictures with -------------------------------------------------------------------------------------------------------

/// What the engine said of its upscaler: its marks (`FFX_UPSCALE_ENABLE_*`), what it draws at the most, and what is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    marks: u32,
    render: [u32; 2],
    output: [u32; 2],
}

const HDR: u32 = 1;
const VECTORS_AT_OUTPUT: u32 = 1 << 1;
const VECTORS_JITTERED: u32 = 1 << 2;
const DEPTH_INVERTED: u32 = 1 << 3;
const AUTO_EXPOSURE: u32 = 1 << 5;

/// The library's marks for the engine's.
fn marks(engine: u32, rays: bool) -> u32 {
    let has = |bit: u32| engine & bit != 0;
    let all = [
        (has(HDR), tequila_anr::HDR),
        (!has(VECTORS_AT_OUTPUT), tequila_anr::VECTORS_AS_DRAWN),
        (has(VECTORS_JITTERED), tequila_anr::VECTORS_JITTERED),
        (has(DEPTH_INVERTED), tequila_anr::DEPTH_INVERTED),
        (has(AUTO_EXPOSURE), tequila_anr::AUTO_EXPOSURE),
        // (`shaders/guides.hlsl` tells it as it is painted, which is what NVIDIA's takes.)
        (rays, tequila_anr::ROUGHNESS_AS_PAINTED),
    ];
    all.into_iter().filter(|(on, _)| *on).map(|(_, bit)| bit).sum()
}

struct Made {
    feature: Feature,
    shape: Shape,
}

fn make(library: &Arc<Library>, shape: Shape, rays: bool) -> Result<Made, String> {
    let began = Instant::now();
    let Shape { marks: engine, render, output } = shape;
    let feature = library.upscaler(rays, render, output, marks(engine, rays))?;
    let info = feature.info().map_or_else(String::new, |i| format!(": {}, {}, {}, {} MiB", i.model, i.path, i.precision, i.bytes >> 20));
    tracing::info!("ANR: {} made for {render:?} to {output:?} in {:?}{info}", if rays { "Ray Reconstruction" } else { "the upscaler" }, began.elapsed());
    MADE[usize::from(rays)].store(true, Relaxed);
    Ok(Made { feature, shape })
}

/// Features no picture uses any more, which lists on their way may.
static LEFT: Mutex<Vec<(Instant, Made)>> = Mutex::new(Vec::new());

fn leave(made: Option<Made>) {
    held(&LEFT).extend(made.map(|made| (Instant::now(), made)));
}

/// Lets go of those the card is through with. Each picture does it, and [`dlss::sweep`] once no context of ours is left: after a change to another
/// upscaler no picture comes here any more, and what stayed took room on the card until the game ended.
pub(super) fn sweep(through: impl Fn(Instant) -> bool) {
    // (They go outside the lock: that calls the library.)
    let gone: Vec<_> = held(&LEFT).extract_if(.., |(since, _)| through(*since)).collect();
    if gone.is_empty() {
        return;
    }
    let bytes: u64 = gone.iter().filter_map(|(_, made)| made.feature.info()).map(|info| info.bytes).sum();
    let many = gone.len();
    drop(gone);
    tracing::info!("ANR: {many} let go, {} MiB", bytes >> 20);
}

/// What the engine said last, whoever does it, and the features made for that before the engine is told to change: the first picture has them.
static SHAPE: Mutex<Option<Shape>> = Mutex::new(None);
static READY: Mutex<Vec<(bool, Made)>> = Mutex::new(Vec::new());

/// The engine begins with an upscaler, be it this one or another.
pub(super) fn describes(marks: u32, render: [u32; 2], output: [u32; 2]) {
    if !render.contains(&0) && !output.contains(&0) {
        *held(&SHAPE) = Some(Shape { marks, render, output });
    }
}

/// Our own programs around the library's work, before a picture needs them.
fn prepares(hdr: bool) {
    let Some(card) = card::get() else { return };
    dlss_inputs::ahead(&card.device);
    sharpen::ahead(&card.device, hdr);
    if rr::asked()
        && let Err(why) = rr::ahead(&card.device)
    {
        tracing::warn!("Ray Reconstruction: its program: {why}");
    }
}

/// Makes what the picture of now takes, on a thread of its own, and then lets it take over.
fn warm(library: Arc<Library>, shape: Shape) {
    {
        let mut warms = held(&WARMS);
        if let Some(since) = *warms {
            // (Two of them may be made, one after the other.)
            if since.elapsed() >= 2 * late(rr::asked() && rays()) {
                fails("what makes its pictures did not come".into());
            }
            return;
        }
        *warms = Some(Instant::now());
    }
    let work = move || {
        prepares(shape.marks & HDR != 0);
        // Ray Reconstruction first: with it the plain one is only for menus, and is made when one asks.
        let wants_rays = rr::asked() && rays();
        let made = if wants_rays { make(&library, shape, true).map(|m| (true, m)) } else { make(&library, shape, false).map(|m| (false, m)) };
        match made {
            Ok(made) => held(&READY).push(made),
            Err(why) if wants_rays => {
                tracing::warn!("ANR: Ray Reconstruction is not made: {why}");
                let _ = NO_RAYS.set(why);
                match make(&library, shape, false) {
                    Ok(made) => held(&READY).push((false, made)),
                    Err(why) => return fails(why),
                }
            }
            Err(why) => return fails(why),
        }
        UP.store(true, Release);
    };
    if let Err(e) = std::thread::Builder::new().name("ANR warms".into()).spawn(work) {
        fails(format!("no thread for it: {e}"));
    }
}

/// The engine goes over to another upscaler. If ANR is chosen again, what it takes is made anew before that takes over, as the first time: it came to pass
/// that one was never made, and the picture trembled for as long as ANR was chosen.
pub(super) fn rests() {
    if UP.swap(false, AcqRel) {
        *held(&WARMS) = None;
        let ready = std::mem::take(&mut *held(&READY));
        ready.into_iter().for_each(|(_, made)| leave(Some(made)));
    }
}

/// What is not there by then does not come any more. The first of a kind took up to half a minute on a new PC, each after that less than five seconds.
fn late(rays: bool) -> Duration {
    Duration::from_secs(if MADE[usize::from(rays)].load(Relaxed) { 15 } else { 60 })
}

/// One of the two things that make pictures: not there, on its way, or there.
#[derive(Default)]
enum Side {
    #[default]
    None,
    Coming(Shape, Receiver<Result<Made, String>>, Instant),
    There(Made),
}

impl Side {
    fn there(&self) -> bool {
        matches!(self, Side::There(_))
    }

    /// Has it made for this if it is not. It comes on a thread of its own: pictures go on meanwhile.
    fn wants(&mut self, shape: Shape, rays: bool) {
        if matches!(self, Side::Coming(of, ..) if *of == shape) || matches!(self, Side::There(made) if made.shape == shape) {
            return;
        }
        self.goes();
        let ready = {
            let mut ready = held(&READY);
            let mine = ready.iter().position(|(r, made)| *r == rays && made.shape == shape).map(|i| ready.remove(i).1);
            // (Of what else was made for the change nobody has any use.)
            ready.extract_if(.., |(r, _)| *r == rays).for_each(|(_, made)| leave(Some(made)));
            mine
        };
        if let Some(made) = ready {
            *self = Side::There(made);
            return;
        }
        let Some(library) = library() else { return };
        let (tx, rx) = mpsc::sync_channel(1);
        let work = move || {
            // (If the engine let go of its upscaler meanwhile nobody takes it.)
            if let Err(mpsc::SendError(Ok(made))) = tx.send(make(&library, shape, rays)) {
                leave(Some(made));
            }
        };
        if std::thread::Builder::new().name("ANR makes".into()).spawn(work).is_ok() {
            *self = Side::Coming(shape, rx, Instant::now());
        }
    }

    /// What was on its way may be there now; an error: it is not made, and why.
    fn poll(&mut self) -> Result<(), String> {
        let Side::Coming(_, rx, _) = self else { return Ok(()) };
        match rx.try_recv() {
            Ok(Ok(made)) => *self = Side::There(made),
            Err(TryRecvError::Empty) => {}
            Ok(Err(why)) => {
                *self = Side::None;
                return Err(why);
            }
            Err(TryRecvError::Disconnected) => {
                *self = Side::None;
                return Err("the thread that makes it is gone".into());
            }
        }
        Ok(())
    }

    fn is_late(&self, rays: bool) -> bool {
        matches!(self, Side::Coming(_, _, since) if since.elapsed() >= late(rays))
    }

    fn goes(&mut self) {
        match std::mem::take(self) {
            Side::There(made) => leave(Some(made)),
            // (One that is there already, and that nobody took.)
            Side::Coming(_, rx, _) => leave(rx.try_recv().ok().and_then(Result::ok)),
            Side::None => {}
        }
    }
}

/// So many pictures in a row are refused until it is given up, and so many go by before what nobody uses goes.
const ENOUGH: u32 = 30;
const UNWANTED: u32 = 300;
/// Without the engine's surfaces for so many pictures it is no menu that just opened: the plain one is made for them.
const LONG: u32 = 20;

/// Ours for one of the engine's contexts.
pub(super) struct Context {
    marks: u32,
    output: [u32; 2],
    up: Side,
    rays: Side,
    /// Who made the picture before this one (that with the rays: `true`); none: the next has nothing before it.
    last: Option<bool>,
    last_frame: Option<u64>,
    /// Pictures in a row without the surfaces, without a wish for the rays, without the plain one, and refused.
    missed: u32,
    unwanted: [u32; 2],
    refused: u32,
    reflection: Option<(u64, [u32; 2], rr::View)>,
    used: Vec<Arc<Tex>>,
}

impl Drop for Context {
    fn drop(&mut self) {
        self.ends();
    }
}

/// Who makes a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    Rays,
    Up,
    /// It is only made large, evenly, until one of the two is there.
    Plainly,
}

fn does(surfaces: bool, rays: bool, up: bool) -> Does {
    match (surfaces && rays, up) {
        (true, _) => Does::Rays,
        (_, true) => Does::Up,
        _ => Does::Plainly,
    }
}

impl Context {
    /// The engine let go of it: no list that begins from here on uses what it made.
    pub(super) fn ends(&mut self) {
        self.up.goes();
        self.rays.goes();
    }

    pub(super) fn new(marks: u32, most: [u32; 2], output: [u32; 2]) -> Result<Context, String> {
        if library().is_none() {
            return Err("it is not there".into());
        }
        if most.contains(&0) || output.contains(&0) {
            return Err(format!("{most:?} to {output:?} is no size"));
        }
        let mut context = Context {
            marks,
            output,
            up: Side::None,
            rays: Side::None,
            last: None,
            last_frame: None,
            missed: 0,
            unwanted: [0; 2],
            refused: 0,
            reflection: None,
            used: Vec::new(),
        };
        // (Before the picture asks.)
        let shape = Shape { marks, render: most, output };
        if rr::on() { context.rays.wants(shape, true) } else { context.up.wants(shape, false) }
        if !UP.swap(true, AcqRel) {
            let _ = std::thread::Builder::new().name("ANR ahead".into()).spawn(move || prepares(marks & HDR != 0));
        }
        Ok(context)
    }

    /// The library made the last picture.
    #[cfg(test)]
    pub(super) fn is_at_work(&self) -> bool {
        self.last.is_some()
    }

    /// Asks for what the next pictures take, and lets go of what they do not.
    fn provides(&mut self, shape: Shape, wants_rays: bool) {
        if let Err(why) = self.rays.poll() {
            tracing::warn!("ANR: Ray Reconstruction is not made, it goes on without: {why}");
            let _ = NO_RAYS.set(why);
        }
        if let Err(why) = self.up.poll() {
            fails(why);
        }
        // (Until then the picture is only made large, and trembles.)
        if library().is_some() && (self.up.is_late(false) || self.rays.is_late(true)) {
            fails("what makes its pictures did not come".into());
        }
        self.unwanted = [if wants_rays { 0 } else { self.unwanted[0].saturating_add(1) }, if wants_rays && self.missed == 0 { self.unwanted[1].saturating_add(1) } else { 0 }];
        if wants_rays {
            self.rays.wants(shape, true);
        } else if self.unwanted[0] >= UNWANTED || self.rays.there() && card::short() {
            self.rays.goes();
        }
        if !wants_rays || self.missed >= LONG {
            self.up.wants(shape, false);
        } else if self.unwanted[1] >= UNWANTED && card::short() {
            self.up.goes();
        }
    }
}

static LAST_WAS_RAYS: AtomicBool = AtomicBool::new(false);

/// Whether its last picture was one of Ray Reconstruction's, for the panels.
pub(super) fn last_was_rays() -> bool {
    LAST_WAS_RAYS.load(Relaxed)
}

/// What the engine says of a picture.
pub(super) struct Engines<'a> {
    pub(super) color: &'a Arc<Tex>,
    pub(super) depth: &'a Arc<Tex>,
    pub(super) vectors: &'a Arc<Tex>,
    pub(super) out: &'a Arc<Tex>,
    pub(super) exposure: Option<&'a Arc<Tex>>,
    pub(super) masks: [Option<Arc<Tex>>; 2],
    pub(super) output: [u32; 2],
    pub(super) numbers: Numbers,
    pub(super) said: Said,
}

fn no_list<T>() -> Result<T, String> {
    Err("no list to be had".into())
}

/// Records a picture.
///
/// # Safety
/// The recorder's context is this thread's.
pub(super) unsafe fn picture(context: &mut Context, r: &mut Recorder, renderer: &Arc<Renderer>, e: &Engines) -> Result<(), String> {
    sweep(dlss::retired);
    let Said { render, .. } = e.said;
    let device = &renderer.device;
    let hdr = context.marks & HDR != 0;
    let sizes = [(e.color, render), (e.depth, render), (e.vectors, e.said.vectors_size), (e.out, e.output)];
    if e.output != context.output || !sizes.into_iter().all(|(t, size)| dlss_inputs::fits(t, size)) || [e.color, e.depth, e.vectors].iter().any(|t| t.resource == e.out.resource) {
        context.last = None;
        return Err("a texture of the engine's is not as large as it says".into());
    }
    let frame = renderer.space.frames();
    let gap = context.last_frame.replace(frame).is_some_and(|last| frame.abs_diff(last) > 1);
    if e.said.reset || gap {
        context.last = None;
    }
    rr::shows(render, e.output);
    let wants_rays = rr::on();
    let wanted = rr::Wanted { render, jitter: e.said.jitter, depth: e.depth, vectors: e.vectors, hdr, vectors_at_output: context.marks & VECTORS_AT_OUTPUT != 0 };
    let mut found = if wants_rays { rr::find(renderer, &wanted).ok() } else { None };
    context.missed = if wants_rays && found.is_none() { context.missed.saturating_add(1) } else { 0 };
    context.provides(Shape { marks: context.marks, render, output: e.output }, wants_rays);
    let mut does = does(found.is_some(), context.rays.there(), context.up.there());
    if does != Does::Rays {
        found = None;
    }
    let previous = context.reflection.take();
    if let Some(found) = &mut found
        && context.last == Some(true)
        && !raw::begins()
        && context.marks & (VECTORS_JITTERED | DEPTH_INVERTED) == DEPTH_INVERTED
    {
        found.previous(previous, frame, render, e.numbers.vectors_scale);
    }
    let reset = match does {
        Does::Rays => context.last != Some(true) || raw::begins(),
        Does::Up => context.last != Some(false),
        Does::Plainly => true,
    };
    let said = Said { reset, ..e.said };
    let mut masks = e.masks.clone();
    for (mask, wants) in masks.iter_mut().zip(Masks::now().wants()) {
        mask.take_if(|t| !wants || t.resource == e.out.resource || dlss_inputs::mask_format(t, render).is_none());
    }
    if masks[1].as_ref().is_some_and(|b| masks[0].as_ref().is_some_and(|a| a.id == b.id)) {
        masks[1] = None;
    }
    let exposure = e.exposure.filter(|t| context.marks & AUTO_EXPOSURE == 0 && t.resource != e.out.resource && dlss_inputs::exposure(t));
    let mut used = room(&mut context.used);
    used.extend([e.color, e.depth, e.vectors, e.out].into_iter().chain(exposure).chain(masks.iter().flatten()).chain(found.iter().flat_map(|f| f.textures())).cloned());
    used.sort_by_key(|t| t.id);
    used.dedup_by_key(|t| t.id);

    // What it reads, and what others want of the frame.
    let (mut clean, mut guides, mut inputs, mut neural) = ([None, None], None, None, None);
    let seen = |t: &Tex| plain(DXGI_FORMAT(t.format as i32));
    let made_large = |list: &ID3D12GraphicsCommandList7, source: &ID3D12Resource| {
        turn_pair(list, [Some(&e.out.resource), None], Is::Home, Is::Written);
        let done = dlss_inputs::large(device, list, (source, seen(e.color)), (&e.out.resource, seen(e.out)), render, e.output);
        turn_pair(list, [Some(&e.out.resource), None], Is::Written, Is::Home);
        if done { Ok(()) } else { Err("the plain pass is not there".to_owned()) }
    };
    let mut large = None;
    // What the picture is told to be multiplied with, beside what the engine says, and whether that is new.
    let mut light = (1.0, false);
    // SAFETY: the caller's.
    let listed = unsafe {
        r.aside(&used, |list| {
            let batch = Batch::new(list);
            let standalone = || dlss_inputs::clean(device, &batch, [(e.color, render), (e.vectors, e.said.vectors_size)]);
            let joint = found.is_some() && dlss_inputs::joint_guides();
            let mut together = None;
            if let Some(found) = &found {
                let of = (e.color, &masks, e.said.planes, e.said.inverted);
                guides = Some(dlss::rays_guides(renderer, &batch, found, of, render, e.said.jitter, joint.then_some((e.vectors, &mut together)), false));
            }
            clean = together.unwrap_or_else(standalone);
            if does == Does::Rays {
                let (picture, rests) = clean[0].as_ref().map_or((&e.color.resource, Is::Home), |c| (c, dlss_inputs::input_home()));
                turn(list, picture, rests, Is::Read);
                light = anr_light::measure(device, &batch, (picture, seen(e.color)), render, e.numbers.before_exposure);
                turn(list, picture, Is::Read, rests);
            }
            if does == Does::Plainly {
                large = Some(made_large(list, clean[0].as_ref().unwrap_or(&e.color.resource)));
            }
            inputs = super::generate::copied_with_motion(list, e.depth, clean[1].as_ref().unwrap_or(&e.vectors.resource), said);
            neural = super::neural::copied(list, e.depth, e.vectors, said, inputs.as_ref().map(|i| &i.copies));
        })
    };
    if let Some(inputs) = inputs {
        super::generate::recorded(r.last(), inputs);
    }
    if let Some(inputs) = neural {
        super::neural::recorded(r.last(), inputs);
    }
    if !listed {
        done_with(&mut context.used, used);
        return no_list();
    }
    let color = clean[0].as_ref().unwrap_or(&e.color.resource);
    let vectors = clean[1].as_ref().unwrap_or(&e.vectors.resource);

    // Its picture, the last work of a list.
    let prepared = if does == Does::Plainly { None } else { sharpen::between(device, e.out, e.output, hdr) };
    let target = prepared.as_ref().map_or(&e.out.resource, |p| &p.texture);
    let mut made = large.unwrap_or_else(no_list);
    if does != Does::Plainly {
        let guides = guides.transpose();
        let surfaces = match (&found, &guides) {
            (Some(found), Ok(Some(guides))) => {
                let [diffuse, specular, normals, distance] = guides.surfaces;
                Some(Reads { diffuse, specular, normals, distance, mirrored: found.specular_motion(), camera: found.view.as_ref().map(|v| (v.of_world(), v.projection)) })
            }
            _ => None,
        };
        let numbers = Numbers { before_exposure: e.numbers.before_exposure * light.0, ..e.numbers };
        let reset = reset || light.1;
        let one = One { color, depth: &e.depth.resource, vectors, exposure: exposure.map(|t| &t.resource), out: target, render, numbers: &numbers, planes: e.said.planes, reset };
        let side = if does == Does::Rays { &mut context.rays } else { &mut context.up };
        made = match (guides, side) {
            (Err(why), _) => Err(why),
            (_, Side::There(made)) => {
                let mut said = None;
                // SAFETY: the caller's; the feature stays until the lists are through ([`LEFT`]).
                unsafe { r.aside(&used, |list| said = Some(one.record(list, &mut made.feature, surfaces.as_ref(), clean.each_ref().map(Option::as_ref)))) };
                said.unwrap_or_else(no_list)
            }
            _ => Err("it is not made".into()),
        };
        // What is done to it, or a picture in its place.
        if made.is_err() || prepared.is_some() {
            let well = made.is_ok();
            let mut stands_in = Ok(());
            // SAFETY: the caller's.
            unsafe {
                r.aside(&used, |list| {
                    if well {
                        turn_pair(list, [Some(&e.out.resource), prepared.as_ref().map(|p| &p.texture)], Is::Home, Is::Written);
                        sharpen::finish(device, list, prepared.as_ref(), e.out, true);
                    } else {
                        stands_in = made_large(list, color);
                    }
                })
            };
            if let Err(why) = &made {
                refused(context, does, why);
                does = Does::Plainly;
                made = stands_in;
            }
        }
    }
    done_with(&mut context.used, used);
    if let Err(why) = made {
        context.last = None;
        return Err(why);
    }
    if does != Does::Plainly {
        context.refused = 0;
        first(does);
    }
    LAST_WAS_RAYS.store(does == Does::Rays, Relaxed);
    match does {
        Does::Rays => {
            context.last = Some(true);
            context.reflection = found.as_ref().and_then(|f| f.history(frame, render));
            rr::made();
            raw::made(true);
            raw_shadows::took(true, frame);
        }
        Does::Up | Does::Plainly => {
            context.last = (does == Does::Up).then_some(false);
            raw::made(false);
            raw_shadows::took(false, 0);
        }
    }
    Ok(())
}

/// The first picture of each kind is said.
fn first(does: Does) {
    static SAID: AtomicU32 = AtomicU32::new(0);
    let bit = 1 << does as u32;
    if SAID.fetch_or(bit, Relaxed) & bit == 0 {
        tracing::info!("ANR: makes the pictures now{}", if does == Does::Rays { ", with Ray Reconstruction" } else { "" });
    }
}

/// The library refuses a picture.
fn refused(context: &mut Context, does: Does, why: &str) {
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut said = held(&SAID);
    if said.len() < 20 && !said.iter().any(|s| s == why) {
        tracing::warn!("ANR: a picture without it ({}): {why}", if does == Does::Rays { "Ray Reconstruction" } else { "the upscaler" });
        said.push(why.to_owned());
    }
    drop(said);
    context.refused += 1;
    match does {
        // (That steps aside by itself, and tries again.)
        Does::Rays => rr::refused(why),
        _ if context.refused >= ENOUGH => fails(format!("it refused {ENOUGH} pictures in a row: {why}")),
        _ => {}
    }
}

/// What Ray Reconstruction reads on top, all at home.
struct Reads<'a> {
    diffuse: &'a ID3D12Resource,
    specular: &'a ID3D12Resource,
    normals: &'a ID3D12Resource,
    distance: &'a ID3D12Resource,
    mirrored: Option<&'a ID3D12Resource>,
    camera: Option<([[f32; 4]; 4], [[f32; 4]; 4])>,
}

/// A picture for the library, everything at home.
struct One<'a> {
    color: &'a ID3D12Resource,
    depth: &'a ID3D12Resource,
    vectors: &'a ID3D12Resource,
    exposure: Option<&'a ID3D12Resource>,
    out: &'a ID3D12Resource,
    render: [u32; 2],
    numbers: &'a Numbers,
    planes: [f32; 2],
    reset: bool,
}

impl One<'_> {
    /// Records it. `clean`: which of those read are private copies, which rest in a way of their own.
    fn record(&self, list: &ID3D12GraphicsCommandList7, feature: &mut Feature, reads: Option<&Reads>, clean: [Option<&ID3D12Resource>; 2]) -> Result<(), String> {
        let mut changes = vec![(self.out, Is::Home, Is::Written)];
        let more = reads.into_iter().flat_map(|r| [Some(r.diffuse), Some(r.specular), Some(r.normals), Some(r.distance), r.mirrored]);
        for texture in [Some(self.color), Some(self.depth), Some(self.vectors), self.exposure].into_iter().chain(more).flatten() {
            if !changes.iter().any(|&(seen, ..)| seen == texture) {
                let rests = if clean.contains(&Some(texture)) { dlss_inputs::input_home() } else { Is::Home };
                changes.push((texture, rests, Is::Read));
            }
        }
        turn_batch(list, &changes);
        let or_none = |t: Option<&ID3D12Resource>| t.map_or(std::ptr::null_mut(), |t| t.as_raw());
        let picture = tequila_anr::Picture {
            color: self.color.as_raw(),
            depth: self.depth.as_raw(),
            vectors: self.vectors.as_raw(),
            exposure: or_none(self.exposure),
            out: self.out.as_raw(),
            render: self.render,
            jitter: self.numbers.jitter,
            vectors_scale: self.numbers.vectors_scale,
            before_exposure: self.numbers.before_exposure,
            planes: self.planes,
            reset: self.reset,
        };
        // SAFETY: an open list of ours of the card's device; all are as the crate wants them, and stay with the list.
        let done = unsafe {
            match reads {
                None => feature.upscale(list.as_raw(), &picture),
                Some(r) => {
                    let surfaces = tequila_anr::Surfaces {
                        diffuse: r.diffuse.as_raw(),
                        specular: r.specular.as_raw(),
                        normals: r.normals.as_raw(),
                        distance: r.distance.as_raw(),
                        mirrored: or_none(r.mirrored),
                        camera: r.camera,
                    };
                    feature.reconstruct(list.as_raw(), &picture, &surfaces)
                }
            }
        };
        for (_, before, after) in &mut changes {
            std::mem::swap(before, after);
        }
        turn_batch(list, &changes);
        done
    }
}

#[cfg(test)]
#[path = "anr_tests.rs"]
pub(super) mod tests;
