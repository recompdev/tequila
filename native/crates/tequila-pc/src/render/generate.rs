//! Generated pictures between the engine's frames: how many are wanted and by whom, what of a frame they are made of, and when each is shown.
//!
//! A generator needs three things of each frame: its depth and how its points moved, which the engine names when it has its picture made as large as
//! the screen and may write again before that is shown, so they are copied there ([`copied`]); its camera, read at the same place ([`camera`]); and
//! the picture itself, at the present (`screen_generated.rs`). The engine records the next frame while this one is still to be shown: what was
//! gathered waits until the list it belongs to goes to the card ([`ran`]), which the thread that shows frames does. From Darner's `dlssfg.rs`
//! (GPL-3.0-or-later). NVIDIA's ([`super::dlssg`]) and AMD's ([`super::fsrfg`]) and ANR's ([`super::anrfg`]) make them for our window; Intel's shows them by itself
//! ([`super::xefg`]), as NVIDIA's does where its Streamline is there ([`super::streamline`]).
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use larp_game::hooks::{Hooks, Viewports};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use super::textures::Tex;
use crate::d3d::err;

/// The most there are to each of the engine's frames, by anybody but ANR and DLSS by itself.
pub(super) const MOST: u32 = 3;
/// DLSS's most (6x), on a card whose driver or Streamline says that it makes so many: an RTX 50. What the card says is the limit, this is only the
/// end of the scale ([`super::unlock::cap`]: fewer with a player's library).
pub(super) const MOST_BY_DLSS: u32 = 5;
/// ANR's most.
const MOST_BY_ANR: u32 = tequila_anr::MOST_BETWEEN;

fn held<T>(lock: &'static Mutex<T>) -> MutexGuard<'static, T> {
    lock.lock().unwrap_or_else(|e| e.into_inner())
}

// ---- What is wanted -----------------------------------------------------------------------------------------------------------------------

/// Who makes the pictures.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Generator {
    Dlss,
    /// AMD's, on any card ([`super::fsrfg`]).
    Fsr,
    /// Intel's, in the window's own buffers ([`super::xefg`]).
    Xess,
    /// Apex Neural Rendering's, on any card, experimental ([`super::anrfg`]).
    Anr,
}

impl Generator {
    pub(super) fn name(self) -> &'static str {
        match self {
            Generator::Dlss => "DLSS",
            Generator::Fsr => "FSR",
            Generator::Xess => "XeSS",
            Generator::Anr => "ANR",
        }
    }
}

static ASKED: AtomicU32 = AtomicU32::new(0);
/// As the settings have it: 1 DLSS, 2 FSR, 3 XeSS, 4 ANR; 0: DLSS where the card has it, else FSR.
static WHO: AtomicU32 = AtomicU32::new(0);
/// The launcher's XeSS count applies until the first live generator or count change.
static XESS_START: AtomicU32 = AtomicU32::new(u32::MAX);

// Tequila's larp-gpu/src/xefg.rs::parse_asked. A nonempty invalid override
// disables Intel's proxy without turning off a different generator.
fn xess_start(value: &str, who: u32) -> Option<u32> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    match value.trim_end_matches(['x', 'X']).trim().parse::<u32>() {
        Ok(n @ 2..=4) => Some(n - 1),
        _ => (who == 3).then_some(0),
    }
}

pub(crate) fn at_start() {
    if let Ok(value) = std::env::var("LARP_XESS_FG")
        && let Some(count) = xess_start(&value, WHO.load(Relaxed))
    {
        WHO.store(3, Relaxed);
        XESS_START.store(count, Relaxed);
    }
}

/// How it stands with one whose pictures the window shows by itself, DLSS or FSR.
struct Stands {
    /// How many it makes at the most on this card, or why none.
    offered: OnceLock<Result<u32, String>>,
    gave_up: OnceLock<String>,
}

static DLSS: Stands = Stands { offered: OnceLock::new(), gave_up: OnceLock::new() };
static FSR: Stands = Stands { offered: OnceLock::new(), gave_up: OnceLock::new() };
static ANR: Stands = Stands { offered: OnceLock::new(), gave_up: OnceLock::new() };

impl Stands {
    fn offers(&self) -> Result<u32, String> {
        match (self.gave_up.get(), self.offered.get()) {
            (Some(why), _) => Err(why.clone()),
            (None, Some(offered)) => offered.clone(),
            (None, None) => Err("nobody but the engine makes its picture as large as the screen, and what is needed of a frame comes from there".into()),
        }
    }
}

/// So many pictures to each of the engine's frames from its next present on (0: none).
pub fn ask(count: u32) {
    ASKED.store(count.min(MOST_BY_ANR), Relaxed);
    XESS_START.store(u32::MAX, Relaxed);
}

pub fn ask_generator(who: Option<u32>) {
    WHO.store(who.unwrap_or(0), Relaxed);
    XESS_START.store(u32::MAX, Relaxed);
}

/// The one that is chosen; if nobody chose: DLSS where it is to be had, else FSR where that is.
fn generator() -> Generator {
    match WHO.load(Relaxed) {
        1 => Generator::Dlss,
        2 => Generator::Fsr,
        // (Rather FSR's than none where Intel's cannot be had, as in Tequila's `xefg.rs`; the menu says so.)
        3 if super::xefg::why_not().is_some() && FSR.offers().is_ok() => Generator::Fsr,
        3 => Generator::Xess,
        // (While it gets ready there are none. Once it is clear that it does not come, another's are better than none.)
        4 if !anr_is_out() => Generator::Anr,
        _ if DLSS.offers().is_err() && FSR.offers().is_ok() => Generator::Fsr,
        _ => Generator::Dlss,
    }
}

/// ANR is the generator that is chosen, whether or not any are made.
pub(crate) fn anr_is_chosen() -> bool {
    WHO.load(Relaxed) == 4
}

/// ANR's pictures are asked for.
pub(super) fn wants_anr() -> bool {
    anr_is_chosen() && ASKED.load(Relaxed) > 0
}

/// It makes none in this run, or its files are not there.
fn anr_is_out() -> bool {
    ANR.gave_up.get().is_some() || matches!(ANR.offered.get(), Some(Err(_))) || !super::anr::may_come()
}

fn anr_offers() -> Result<u32, String> {
    if ANR.offered.get().is_none() && ANR.gave_up.get().is_none() { Err(super::anr::stands()) } else { ANR.offers() }
}

/// What ANR says of its own. (The first answer counts.)
pub(super) fn offered_by_anr(most: Result<u32, String>) {
    match &most {
        Ok(most) => tracing::info!("frame generation: ANR makes up to {most} pictures to a frame here"),
        Err(why) => tracing::info!("frame generation: none by ANR here: {why}"),
    }
    let _ = ANR.offered.set(most.map(|most| most.min(MOST_BY_ANR)));
}

/// So many the driver offers of DLSS's for the card by itself, and so many are asked for at the most since it refused more.
static BY_ITSELF: AtomicU32 = AtomicU32::new(0);
static REFUSED_ABOVE: AtomicU32 = AtomicU32::new(MOST_BY_DLSS);

/// How many DLSS makes to a frame, and how many of them the driver offers for the card by itself ([`super::unlock`]).
pub(super) fn offered(most: Result<(u32, u32), String>) {
    match &most {
        Ok((most, itself)) if most > itself => tracing::info!("frame generation: DLSS makes up to {most} pictures to a frame here; the driver offers {itself} for this card"),
        Ok((most, _)) => tracing::info!("frame generation: DLSS makes up to {most} pictures to a frame here"),
        Err(why) => tracing::info!("frame generation: none by DLSS here: {why}"),
    }
    BY_ITSELF.store(most.as_ref().map_or(0, |m| m.1), Relaxed);
    let _ = DLSS.offered.set(most.map(|m| m.0));
}

/// `each` pictures to a frame are refused: whether fewer are left to ask for, which are no more than the driver offers.
pub(super) fn fewer(who: Generator, each: u32, why: &str) -> bool {
    let itself = BY_ITSELF.load(Relaxed);
    let fewer = who == Generator::Dlss && itself > 0 && each > itself;
    if fewer {
        REFUSED_ABOVE.store(itself, Relaxed);
        tracing::warn!("frame generation: DLSS does not make {each} pictures to a frame ({why}): {itself} from here on, as the driver offers");
    }
    fewer
}

/// It failed too often with `each` pictures to a frame: whether 4x is left to try before it is given up, where the driver offered more.
pub(super) fn rather_4x(who: Generator, each: u32, why: &str) -> bool {
    let less = who == Generator::Dlss && each > MOST;
    if less {
        REFUSED_ABOVE.store(MOST, Relaxed);
        tracing::warn!("frame generation: DLSS fails with {each} pictures to a frame ({why}): {MOST} from here on");
    }
    less
}

#[cfg(test)]
pub(super) fn offers() -> (Result<u32, String>, u32) {
    (DLSS.offers(), BY_ITSELF.load(Relaxed))
}

/// DLSS's pictures are made past what the driver offers for the card.
pub(super) fn unlocked() -> bool {
    let (count, who) = asked();
    // Streamline learns the card's maximum after its first present, later than offered().
    count > 0 && who == Generator::Dlss && super::unlock::at_work(wanted().unwrap_or(0), super::streamline::most(BY_ITSELF.load(Relaxed)))
}

/// How many pictures to a frame the driver offers for the card by itself.
pub(super) fn by_itself() -> u32 {
    BY_ITSELF.load(Relaxed)
}

/// DLSS's pictures are asked for, and the player's library makes them with Intel's XeSS instead.
pub(super) fn by_xemfg() -> bool {
    let (count, who) = asked();
    count > 0 && who == Generator::Dlss && super::unlock::xemfg_makes()
}

/// What AMD's library says of its own: the versions there are for this card. (The first answer counts.)
pub(super) fn offered_by_amd(versions: Result<String, String>) {
    if FSR.offered.get().is_some() {
        return;
    }
    match &versions {
        Ok(versions) => tracing::info!("frame generation: FSR makes one picture to a frame here; versions: {versions}"),
        Err(why) => tracing::info!("frame generation: none by FSR here: {why}"),
    }
    let _ = FSR.offered.set(versions.map(|_| 1));
}

/// It failed too often.
pub(super) fn give_up(who: Generator, why: String) {
    tracing::warn!("frame generation by {}: given up until the next start: {why}", who.name());
    match who {
        Generator::Dlss => _ = DLSS.gave_up.set(why),
        Generator::Fsr => _ = FSR.gave_up.set(why),
        Generator::Anr => _ = ANR.gave_up.set(why),
        Generator::Xess => super::xefg::fails(&why),
    }
}

/// What Streamline showed lately where that is not what it was asked for: the one times 16, and the other, both as many times the engine's frames
/// (0: it shows what it is asked for, or nobody knows).
static OTHERWISE: AtomicU32 = AtomicU32::new(0);
/// What Streamline showed last, whether it is what was asked for or not: as [`OTHERWISE`], and 0 while nothing was counted.
static COUNTED: AtomicU32 = AtomicU32::new(0);

/// Streamline showed `shown` pictures with `frames` of the engine's, for each of which `asked` were to be made.
pub(super) fn showed(asked: u32, frames: u32, shown: u32) {
    let Some(now) = otherwise(asked, frames, shown) else { return };
    COUNTED.store(if now == 0 { (asked + 1) << 4 | (asked + 1) } else { now }, Relaxed);
    if OTHERWISE.swap(now, Relaxed) != now && now != 0 {
        let unlocker = super::unlock::loaded();
        // When the unlocker holds fewer frames than asked, `unlock::held_back()` logs the warning with its settings and log lines once sustained.
        if unlocker && (now & 15) < (now >> 4) {
            tracing::info!("frame generation: {}x is asked for, and DLSS shows {}x{}", now >> 4, now & 15, holds(unlocker, now));
        } else {
            tracing::warn!("frame generation: {}x is asked for, and DLSS shows {}x{}", now >> 4, now & 15, holds(unlocker, now));
        }
    }
}

fn otherwise(asked: u32, frames: u32, shown: u32) -> Option<u32> {
    /// A few say nothing new: it begins, the number was another a moment ago, or a menu is open (which may be the one that shows this).
    const ENOUGH: u32 = 30;
    let (asked, shows) = (asked + 1, (shown + frames / 2) / frames.max(1));
    (frames >= ENOUGH).then(|| if shows == asked { 0 } else { asked << 4 | shows.min(15) })
}

/// Who has the say then, and what a player can do. (From 1.8 on it also holds an RTX 20 or 30 at 2x until the next start, where that began with 2x.)
fn holds(unlocker: bool, other: u32) -> &'static str {
    match unlocker {
        true if other & 15 < other >> 4 => ": the MFG Unlocker holds it there. Choose \"Follow game\" in its own menu, or start the game again",
        true => ", as the MFG Unlocker's own menu has it",
        false => "",
    }
}

/// No pictures are generated while a cutscene plays, if the player wants that (`LARP_CUTSCENE_GATE=1`, the setting `cutscene_gate`).
static NOT_IN_CUTSCENES: AtomicBool = AtomicBool::new(false);

pub(crate) fn rest_in_cutscenes(on: bool) {
    NOT_IN_CUTSCENES.store(on, Relaxed);
}

#[cfg(test)]
pub(crate) fn rests_in_cutscenes() -> bool {
    NOT_IN_CUTSCENES.load(Relaxed)
}

/// What a player is told where somebody makes the pictures in DLSS's place. `optiscaler`: with what it makes them. It puts a number of its
/// own in the place of ours, in Streamline: what it shows is `counted` there, and before that there is only what the launcher `set` it to.
/// Without Streamline it gets ours. The unlocker has a number of its own too.
fn in_place_of_dlss(asked: u32, optiscaler: Option<&str>, xemfg: bool, counted: Option<u32>, set: Option<u32>) -> Option<String> {
    Some(match (optiscaler, counted, set) {
        (Some(with), Some(shows), _) if shows == asked => format!("Frame generation: {shows}x shown by OptiScaler with {with}"),
        (Some(_), Some(shows), _) => format!("Frame generation: {asked}x is asked for, OptiScaler shows {shows}x"),
        (Some(_), None, Some(set)) => format!("Frame generation: {asked}x asked for; OptiScaler is set to {set}x, not counted yet"),
        (Some(with), None, None) => format!("Frame generation: {asked}x asked for; OptiScaler makes them with {with}"),
        (None, ..) if xemfg => format!("Frame generation: {asked}x asked for; MFG Unlocker makes them with Intel XeSS"),
        _ => return None,
    })
}

/// How many times the engine's frames were counted in Streamline's window, where `asked` times were to be shown.
fn counted(asked: u32, of: u32) -> Option<u32> {
    (of != 0 && of >> 4 == asked).then_some(of & 15)
}

/// What it does now, for the menu.
pub(crate) fn status() -> String {
    let ((asked, who), wanted) = (self::asked(), wanted());
    let optiscaler = who == Generator::Dlss && super::unlock::optiscaler_xefg_active();
    let xemfg = by_xemfg();
    let name = if optiscaler { "OptiScaler" } else if xemfg { "XeMFG" } else { who.name() };
    // (What is needed of a frame is only there where one of ours makes it as large as the screen.)
    let own = super::upscaler::who() == super::upscaler::Who::Own;
    let instead = || match super::xefg::why_not() {
        Some(why) if who == Generator::Fsr && WHO.load(Relaxed) == 3 => format!(" in the place of XeSS ({why})"),
        _ if anr_is_chosen() && who != Generator::Anr => format!(" in the place of ANR ({})", ANR.offers().err().filter(|_| ANR.offered.get().is_some() || ANR.gave_up.get().is_some()).unwrap_or_else(super::anr::stands)),
        _ => String::new(),
    };
    let other = OTHERWISE.load(Relaxed);
    match wanted {
        Ok(made) if !own && who == Generator::Dlss && super::streamline::has_window() && other >> 4 == made + 1 => {
            format!("Frame generation: {}x is asked for, {name} shows {}x{}", made + 1, other & 15, holds(super::unlock::loaded(), other))
        }
        _ if asked == 0 => "Frame generation is off".into(),
        Ok(0) => "Frame generation rests while a cutscene plays".into(),
        Ok(_) if own => "No frame generation: it needs DLSS, FSR, XeSS or ANR as the upscaler".into(),
        Ok(_) if who == Generator::Anr && super::anrfg::comes() => "Frame generation: ANR gets ready. The first time can take a minute.".into(),
        Ok(made) if optiscaler || xemfg => {
            let through = super::streamline::has_window();
            let (counted, set) = (counted(made + 1, COUNTED.load(Relaxed)), super::unlock::optiscaler_set_to());
            in_place_of_dlss(made + 1, optiscaler.then(super::unlock::optiscaler_makes_with), xemfg, counted.filter(|_| through), set.filter(|_| through)).unwrap_or_default()
        }
        Ok(made) if made < asked => format!("Frame generation: {}x by {name}, the most it does on this card{}", made + 1, instead()),
        Ok(made) => format!("Frame generation: {}x by {name}{}", made + 1, instead()),
        Err(why) => format!("No frame generation: {name}: {why}"),
    }
}

/// Who makes fewer pictures than `count` to a frame, and how many times as many are shown then: for the menu's row, which has what the player chose.
pub(crate) fn fewer_than(count: u32) -> Option<String> {
    wanted().ok().and_then(|made| fewer_by(count, made, asked().1))
}

fn fewer_by(count: u32, made: u32, who: Generator) -> Option<String> {
    (0 < made && made < count).then(|| format!("{}: {}x", who.name(), made + 1))
}

/// What the player asks for.
pub(super) fn asked() -> (u32, Generator) {
    let count = match XESS_START.load(Relaxed) {
        u32::MAX => ASKED.load(Relaxed),
        n => n,
    };
    if wants_anr() {
        super::anr::begin();
    }
    let who = generator();
    (count.min(cap(who)), who)
}

/// The end of each one's scale. How many it makes on this card is another matter ([`wanted_by`]).
fn cap(who: Generator) -> u32 {
    match who {
        Generator::Anr => MOST_BY_ANR,
        Generator::Dlss => super::unlock::cap(),
        Generator::Fsr | Generator::Xess => MOST,
    }
}

/// How many DLSS makes to a frame on this card, as far as is known now.
fn dlss_most() -> Result<u32, String> {
    DLSS.offers().map(|most| super::streamline::most(most).min(REFUSED_ABOVE.load(Relaxed)))
}

/// Whether the one that is chosen makes `count` pictures to a frame, more than [`MOST`], for the menu: ANR, or DLSS by itself on a card that says so.
/// (OptiScaler puts a number of its own in the place of ours.)
pub(crate) fn makes_past_4x(count: u32) -> bool {
    let by_dlss = || generator() == Generator::Dlss && !super::unlock::optiscaler_xefg_active() && dlss_most().is_ok_and(|most| count <= most);
    anr_is_chosen() || by_dlss()
}

/// Intel's are asked for, and can be had: the window's buffers are to be its. (Also while none are made: it is not made anew for each cutscene.)
pub(super) fn by_intel() -> bool {
    intel_chain(asked(), || super::xefg::why_not().is_none())
}

pub(super) fn intel_chain((count, who): (u32, Generator), available: impl FnOnce() -> bool) -> bool {
    count > 0 && who == Generator::Xess && available()
}

/// How many are made to each frame, or why none.
pub(super) fn wanted() -> Result<u32, String> {
    wanted_by(asked())
}

pub(super) fn wanted_by((count, who): (u32, Generator)) -> Result<u32, String> {
    if count > 0 && NOT_IN_CUTSCENES.load(Relaxed) && crate::trainer::cutscene_plays() {
        return Ok(0);
    }
    allowed(count, || match who {
        Generator::Dlss => dlss_most(),
        Generator::Fsr => FSR.offers(),
        Generator::Anr => anr_offers(),
        Generator::Xess => super::xefg::why_not().map_or_else(|| Ok(super::xefg::most()), Err),
    })
}

fn allowed(count: u32, offered: impl FnOnce() -> Result<u32, String>) -> Result<u32, String> {
    if count == 0 { Ok(0) } else { offered().map(|most| count.min(most)) }
}

// ---- The camera ---------------------------------------------------------------------------------------------------------------------------

/// The engine's camera: its matrix (rows right, up, back and place), how near and far it sees, the angle from top to bottom in degrees, and width by
/// height.
#[derive(Clone, Copy, Debug)]
struct Camera {
    matrix: [[f32; 4]; 4],
    near: f32,
    far: f32,
    degrees: f32,
    aspect: f32,
}

static VIEWPORTS: OnceLock<(Viewports, usize)> = OnceLock::new();

/// Where the camera is found in this build, whose program is at `base`.
pub(super) fn camera_is(base: usize, hooks: &Hooks) {
    if let Some(viewports) = hooks.viewports {
        let _ = VIEWPORTS.set((viewports, base));
    }
}

/// The camera of the frame this thread of the engine's records: the one its upscaler's description is made of, picked as the engine picks it.
fn camera() -> Option<Camera> {
    let (v, base) = VIEWPORTS.get()?;
    let block = crate::engine::thread_block();
    if block == 0 {
        return None;
    }
    // SAFETY: a thread of the engine's with its block; globals of the program, and a record within their table.
    unsafe {
        let flags = ((block + v.thread_flags) as *const u32).read_unaligned();
        let index = ((base + v.index[usize::from(flags & v.thread_mask != 0)]) as *const i32).read_volatile();
        if !(0..16).contains(&index) {
            return None;
        }
        let record = base + v.table + index as usize * v.record;
        let matrix = ((record + v.camera) as *const [[f32; 4]; 4]).read_volatile();
        let [near, far, degrees, aspect] = ((record + v.perspective) as *const [f32; 4]).read_volatile();
        Some(Camera { matrix, near, far, degrees, aspect })
    }
}

#[path = "../journal/taps/generate.rs"]
pub(crate) mod tap;

pub(super) type M4 = [[f64; 4]; 4];

fn mul(a: &M4, b: &M4) -> M4 {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..4).map(|k| a[i][k] * b[k][j]).sum()))
}

pub(super) fn single(m: &M4) -> [[f32; 4]; 4] {
    m.map(|row| row.map(|v| v as f32))
}

/// A camera as generators want it. Vectors are rows, and a matrix stands to their right.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct View {
    pub(super) to_world: M4,
    pub(super) from_world: M4,
    /// To where it is on the screen (without the picture's movement by parts of a pixel), and back.
    pub(super) to_clip: M4,
    pub(super) from_clip: M4,
    pub(super) near: f32,
    pub(super) far: f32,
    /// Radians.
    pub(super) fov: f32,
    pub(super) aspect: f32,
}

impl View {
    /// None: that is not the camera the upscaler's description (`planes`, `fov` in radians) was made of.
    fn of(camera: &Camera, planes: [f32; 2], fov: f32, inverted: bool) -> Option<View> {
        let [right, up, back, at] = camera.matrix.map(|row| [0, 1, 2].map(|i| f64::from(row[i])));
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let unit = |a| (dot(a, a) - 1.0).abs() < 0.02;
        let square = |a, b| dot(a, b).abs() < 0.02;
        let axes = unit(right) && unit(up) && unit(back) && square(right, up) && square(up, back) && square(back, right);
        if !axes || !at.iter().all(|v| v.is_finite()) {
            return None;
        }
        let ordered = |a: f32, b: f32| (f64::from(a.min(b)), f64::from(a.max(b)));
        let ((near, far), (least, most)) = (ordered(camera.near, camera.far), ordered(planes[0], planes[1]));
        let (angle, aspect) = (f64::from(camera.degrees).to_radians(), f64::from(camera.aspect));
        let sane = near > 0.0 && far > near && far.is_finite() && angle > 0.01 && angle < 3.1 && aspect > 0.1 && aspect < 10.0;
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-3 * a.abs().max(b.abs());
        if !(sane && close(near, least) && close(far, most) && close(angle, f64::from(fov))) {
            return None;
        }
        let row = |a: [f64; 3], w| [a[0], a[1], a[2], w];
        let to_world = [row(right, 0.0), row(up, 0.0), row(back, 0.0), row(at, 1.0)];
        let column = |i: usize| [right[i], up[i], back[i], 0.0];
        let from_world = [column(0), column(1), column(2), [-dot(at, right), -dot(at, up), -dot(at, back), 1.0]];
        // It looks down its third axis the other way.
        let (sx, sy) = (1.0 / ((angle / 2.0).tan() * aspect), 1.0 / (angle / 2.0).tan());
        let (a, b) = if inverted { (near / (far - near), near * far / (far - near)) } else { (far / (near - far), near * far / (near - far)) };
        let to_clip = [[sx, 0.0, 0.0, 0.0], [0.0, sy, 0.0, 0.0], [0.0, 0.0, a, -1.0], [0.0, 0.0, b, 0.0]];
        let from_clip = [[1.0 / sx, 0.0, 0.0, 0.0], [0.0, 1.0 / sy, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0 / b], [0.0, 0.0, -1.0, a / b]];
        Some(View { to_world, from_world, to_clip, from_clip, near: near as f32, far: far as f32, fov: angle as f32, aspect: aspect as f32 })
    }

    /// From this one's screen to `other`'s.
    pub(super) fn to(&self, other: &View) -> M4 {
        mul(&mul(&mul(&self.from_clip, &self.to_world), &other.from_world), &other.to_clip)
    }

    /// Right, up, forward, and where it is.
    pub(super) fn axes(&self) -> [[f32; 3]; 4] {
        let row = |i: usize, sign: f64| [0, 1, 2].map(|j| (self.to_world[i][j] * sign) as f32);
        [row(0, 1.0), row(1, 1.0), row(2, -1.0), row(3, 1.0)]
    }
}

// ---- What a frame gives --------------------------------------------------------------------------------------------------------------------

/// What the engine says to its upscaler of a frame.
#[derive(Clone, Copy)]
pub(super) struct Said {
    pub(super) render: [u32; 2],
    /// The part of the movements' texture that is used.
    pub(super) vectors_size: [u32; 2],
    pub(super) vectors_scale: [f32; 2],
    /// In pixels as drawn.
    pub(super) jitter: [f32; 2],
    pub(super) reset: bool,
    pub(super) planes: [f32; 2],
    /// Radians.
    pub(super) fov: f32,
    pub(super) inverted: bool,
    pub(super) vectors_jittered: bool,
}

/// Ours of a frame's depth and movements. Whoever names them in a list keeps them until it has run.
pub(super) struct Copies {
    pub(super) depth: ID3D12Resource,
    pub(super) vectors: ID3D12Resource,
    pub(super) of: [CopyShape; 2],
}

/// CopyResource requires the same subresources even if the active area
/// and pixel format did not change when the engine changed targets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct CopyShape {
    width: u64,
    height: u32,
    format: i32,
    mips: u16,
    depth_stencil: bool,
}

#[cfg(test)]
impl Copies {
    pub(super) fn for_tests(depth: ID3D12Resource, vectors: ID3D12Resource) -> Copies {
        Copies { depth, vectors, of: Default::default() }
    }
}

pub(super) struct Inputs {
    pub(super) copies: Arc<Copies>,
    /// The movements were copied too.
    pub(super) moves: bool,
    pub(super) said: Said,
    pub(super) view: Option<View>,
    /// What the engine had taken of the mouse and the stick when its camera was read, for [`super::warp`].
    pub(super) consumed: super::warp::ConsumedInput,
}

/// Rotating `(depth, vectors)` copy slots, matching `streamline.rs`'s `KEPT = 4`
/// so in-flight frames never overwrite depth or motion vectors while frame generation
/// reads an earlier frame's tagged resources.
const COPIES_RING: usize = 4;

struct Ring<const N: usize, T> {
    slots: [Option<T>; N],
    next: usize,
}

impl<const N: usize, T: Clone> Ring<N, T> {
    const fn new() -> Self {
        Self { slots: [const { None }; N], next: 0 }
    }

    fn take_slot<K: PartialEq>(&mut self, of: &K, key: impl Fn(&T) -> &K) -> (usize, Option<T>, Vec<T>) {
        let idx = self.next % N;
        self.next = self.next.wrapping_add(1);
        let prev = self.slots[idx].take();
        if let Some(item) = prev.as_ref().filter(|item| key(item) == of) {
            return (idx, Some(item.clone()), Vec::new());
        }
        // Only retire already-filled slots when the shape/format changes, never during cold fill.
        let mut retired = Vec::new();
        if prev.as_ref().is_some_and(|item| key(item) != of)
            || self.slots.iter().any(|s| s.as_ref().is_some_and(|item| key(item) != of))
        {
            retired.extend(prev);
            for s in &mut self.slots {
                retired.extend(s.take());
            }
        }
        (idx, None, retired)
    }

    fn drain(&mut self) -> Vec<T> {
        self.next = 0;
        self.slots.iter_mut().filter_map(Option::take).collect()
    }
}

static COPIES: Mutex<Ring<COPIES_RING, Arc<Copies>>> = Mutex::new(Ring::new());
/// Copies nobody makes any more, which lists on their way may still use.
static LEFT: Mutex<Vec<(Instant, Arc<Copies>)>> = Mutex::new(Vec::new());

/// How a texture lies, for a list of ours. All rest [`Lie::Home`].
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Lie {
    Home,
    CopiedInto,
    Read,
    Written,
}

impl Lie {
    fn api(self) -> (D3D12_BARRIER_SYNC, D3D12_BARRIER_ACCESS, D3D12_BARRIER_LAYOUT) {
        match self {
            Lie::Home => (D3D12_BARRIER_SYNC_ALL, D3D12_BARRIER_ACCESS_COMMON, D3D12_BARRIER_LAYOUT_COMMON),
            Lie::CopiedInto => (D3D12_BARRIER_SYNC_COPY, D3D12_BARRIER_ACCESS_COPY_DEST, D3D12_BARRIER_LAYOUT_COPY_DEST),
            Lie::Read => (D3D12_BARRIER_SYNC_COMPUTE_SHADING, D3D12_BARRIER_ACCESS_SHADER_RESOURCE, D3D12_BARRIER_LAYOUT_SHADER_RESOURCE),
            Lie::Written => (D3D12_BARRIER_SYNC_COMPUTE_SHADING, D3D12_BARRIER_ACCESS_UNORDERED_ACCESS, D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS),
        }
    }
}

/// # Safety
/// An open list; the textures lie as `from` says and live until it has run.
pub(super) unsafe fn turn(list: &ID3D12GraphicsCommandList7, textures: &[&ID3D12Resource], from: Lie, to: Lie) {
    let ((sync, access, layout), (next, wants, then)) = (from.api(), to.api());
    let one = |texture: &&ID3D12Resource| D3D12_TEXTURE_BARRIER {
        SyncBefore: sync,
        SyncAfter: next,
        AccessBefore: access,
        AccessAfter: wants,
        LayoutBefore: layout,
        LayoutAfter: then,
        // SAFETY: a borrowed pointer the barrier never releases.
        pResource: unsafe { std::mem::transmute_copy(*texture) },
        Subresources: D3D12_BARRIER_SUBRESOURCE_RANGE { IndexOrFirstMipLevel: u32::MAX, ..Default::default() },
        Flags: D3D12_TEXTURE_BARRIER_FLAG_NONE,
    };
    let all: Vec<_> = textures.iter().map(one).collect();
    if all.is_empty() {
        return;
    }
    let group = D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_TEXTURE, NumBarriers: all.len() as u32, Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: all.as_ptr() } };
    // SAFETY: the caller's.
    unsafe { list.Barrier(&[group]) };
}

/// A texture of ours, at home.
pub(super) fn texture(device: &ID3D12Device, desc: &D3D12_RESOURCE_DESC1) -> Result<ID3D12Resource, String> {
    let device: ID3D12Device10 = device.cast().map_err(err("a device that knows layouts"))?;
    let made = super::placed_rt::create(&device, desc, D3D12_BARRIER_LAYOUT_COMMON, None, &[]).map_err(err("a texture of ours"))?;
    made.ok_or_else(|| "no texture".into())
}

/// What a picture of ours is like.
pub(super) fn plain([width, height]: [u32; 2], format: DXGI_FORMAT, flags: D3D12_RESOURCE_FLAGS) -> D3D12_RESOURCE_DESC1 {
    D3D12_RESOURCE_DESC1 {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: width.into(),
        Height: height,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: flags,
        ..Default::default()
    }
}

fn copies(device: &ID3D12Device, depth: &ID3D12Resource, vectors: &ID3D12Resource) -> Result<Arc<Copies>, String> {
    let of = Copies::are(depth, vectors)?;
    let (idx, existing, retired) = held(&COPIES).take_slot(&of, |c| &c.of);
    if !retired.is_empty() {
        let now = Instant::now();
        held(&LEFT).extend(retired.into_iter().map(|old| (now, old)));
    }
    if let Some(copies) = existing {
        held(&COPIES).slots[idx] = Some(copies.clone());
        return Ok(copies);
    }
    let made = Arc::new(Copies::new(device, of)?);
    if idx == 0 {
        tracing::info!("copies of a frame's depth and movement ({COPIES_RING}-slot ring): {of:?}");
    }
    let replaced = held(&COPIES).slots[idx].replace(made.clone());
    if let Some(old) = replaced {
        held(&LEFT).push((Instant::now(), old));
    }
    Ok(made)
}

impl Copies {
    fn are(depth: &ID3D12Resource, vectors: &ID3D12Resource) -> Result<[CopyShape; 2], String> {
        // SAFETY: plain questions about live textures.
        let descs = [depth, vectors].map(|t| unsafe { t.GetDesc() });
        if descs.iter().any(|d| d.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D || d.DepthOrArraySize != 1 || d.SampleDesc.Count != 1) {
            return Err("frame inputs must be single-sample 2D textures".into());
        }
        Ok(descs.map(|d| CopyShape {
            width: d.Width, height: d.Height, format: d.Format.0, mips: d.MipLevels,
            depth_stencil: d.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL),
        }))
    }

    /// New ones for two such textures, at home.
    pub(super) fn like(device: &ID3D12Device, depth: &ID3D12Resource, vectors: &ID3D12Resource) -> Result<Copies, String> {
        Self::new(device, Self::are(depth, vectors)?)
    }

    fn new(device: &ID3D12Device, of: [CopyShape; 2]) -> Result<Copies, String> {
        let like = |d: CopyShape| D3D12_RESOURCE_DESC1 {
            MipLevels: d.mips,
            ..plain([d.width as u32, d.height], DXGI_FORMAT(d.format), if d.depth_stencil { D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL } else { D3D12_RESOURCE_FLAG_NONE })
        };
        Ok(Copies { depth: texture(device, &like(of[0]))?, vectors: texture(device, &like(of[1]))?, of })
    }

    /// Records a copy of these into others like them, both at home before and after.
    ///
    /// # Safety
    /// An open list; both live until it has run.
    pub(super) unsafe fn copy_to(&self, list: &ID3D12GraphicsCommandList7, to: &Copies) {
        let ours = [&to.depth, &to.vectors];
        // SAFETY: the caller's.
        unsafe {
            turn(list, &ours, Lie::Home, Lie::CopiedInto);
            list.CopyResource(&to.depth, &self.depth);
            list.CopyResource(&to.vectors, &self.vectors);
            turn(list, &ours, Lie::CopiedInto, Lie::Home);
        }
    }
}

/// Copies the frame's depth, and its movements if they are `wanted`, behind what is in `list`, which is open.
pub(super) fn copy(list: &ID3D12GraphicsCommandList7, depth: &Tex, vectors: &Tex, wanted: bool) -> Result<Arc<Copies>, String> {
    copy_resources(list, &depth.resource, &vectors.resource, wanted)
}

pub(super) fn copy_resources(list: &ID3D12GraphicsCommandList7, depth: &ID3D12Resource, vectors: &ID3D12Resource, wanted: bool) -> Result<Arc<Copies>, String> {
    let mut device: Option<ID3D12Device> = None;
    // SAFETY: a plain question.
    unsafe { depth.GetDevice(&mut device) }.map_err(err("the card of a texture"))?;
    let copies = copies(&device.ok_or("a texture without a card")?, depth, vectors)?;
    let ours = &[&copies.depth, &copies.vectors][..1 + usize::from(wanted)];
    // SAFETY: an open list; the engine's two textures are at home, where copies read them, and kept with it; ours are kept long enough ([`LEFT`]).
    unsafe {
        turn(list, ours, Lie::Home, Lie::CopiedInto);
        list.CopyResource(&copies.depth, depth);
        if wanted {
            list.CopyResource(&copies.vectors, vectors);
        }
        turn(list, ours, Lie::CopiedInto, Lie::Home);
    }
    Ok(copies)
}

/// The upscaler's work is in `list`, which is open: the frame's depth and movements are copied behind it. Nothing, if nobody wants them.
/// [`recorded`] has to follow.
pub(super) fn copied(list: &ID3D12GraphicsCommandList7, depth: &Tex, vectors: &Tex, said: Said) -> Option<Inputs> {
    copied_with_motion(list, depth, &vectors.resource, said)
}

/// Use the same finite motion field NGX saw. The sanitize pass has already
/// returned it to COMMON with COPY_SOURCE access before this copy.
pub(super) fn copied_with_motion(list: &ID3D12GraphicsCommandList7, depth: &Tex, vectors: &ID3D12Resource, said: Said) -> Option<Inputs> {
    let generates = matches!(wanted(), Ok(1..));
    if !generates && !super::warp::wanted() {
        return None;
    }
    // (Frame Warp turns a picture by its depth alone.)
    let moves = generates || super::neural::asked();
    let copies = match copy_resources(list, &depth.resource, vectors, moves) {
        Ok(copies) => copies,
        Err(why) => {
            give_up(generator(), why);
            return None;
        }
    };
    let camera = camera();
    let view = camera.as_ref().and_then(|c| View::of(c, said.planes, said.fov, said.inverted));
    static SAID: AtomicBool = AtomicBool::new(false);
    if view.is_none() && !SAID.swap(true, Relaxed) {
        tracing::warn!("frame generation: a frame without: the camera is not the one of the upscaler: {camera:?}, planes {:?}, angle {}", said.planes, said.fov);
    }
    let consumed = super::warp::seen(view.filter(|_| !said.reset));
    Some(Inputs { copies, moves, said, view, consumed })
}

/// What was gathered, on its way to a present.
struct Way {
    /// By the number of the list it was recorded in.
    pending: Vec<(u64, Inputs)>,
    /// Its list went to the card, and no present took it yet.
    ran: Option<Inputs>,
    /// Another submitted frame was replaced before the window could present it.
    dropped: bool,
}

static WAY: Mutex<Way> = Mutex::new(Way { pending: Vec::new(), ran: None, dropped: false });
static ANY: AtomicBool = AtomicBool::new(false);

impl Way {
    fn recorded(&mut self, list: u64, inputs: Inputs) {
        // (Lists that never go to the card leave theirs here.)
        if self.pending.len() >= 8 {
            self.pending.remove(0);
        }
        self.pending.push((list, inputs));
    }

    fn ran(&mut self, list: u64) {
        let Some(i) = self.pending.iter().position(|&(of, _)| of == list) else { return };
        let mut inputs = self.pending.remove(i).1;
        self.dropped = self.ran.is_some();
        // (Nobody showed the one before: that the picture has nothing before it still counts.)
        inputs.said.reset |= self.ran.as_ref().is_some_and(|before| before.said.reset);
        self.ran = Some(inputs);
    }

    fn take(&mut self) -> (Option<Inputs>, bool) {
        (self.ran.take(), std::mem::take(&mut self.dropped))
    }
}

/// They were recorded in the list of this number.
pub(super) fn recorded(list: u64, inputs: Inputs) {
    held(&WAY).recorded(list, inputs);
    ANY.store(true, Release);
}

/// The list of this number goes to the card.
#[inline]
pub(super) fn ran(list: u64) {
    if ANY.load(Acquire) {
        let mut way = held(&WAY);
        way.ran(list);
        ANY.store(!way.pending.is_empty(), Release);
    }
}

/// What the frame that is shown now is made of; none: nothing was made as large as the screen for it (a menu, a film, a load).
pub(super) fn take() -> Option<Inputs> {
    take_for_streamline().0
}

/// Only Streamline needs to restart its warmup when one set of inputs overtakes another.
pub(super) fn take_for_streamline() -> (Option<Inputs>, bool) {
    held(&WAY).take()
}

/// Copies left long ago go. (Once a frame.)
pub(super) fn sweep() {
    held(&LEFT).retain(|(since, _)| !super::dlss::retired(*since));
}

/// Nobody wants any more pictures.
pub(super) fn let_go() {
    let mut way = held(&WAY);
    way.pending.clear();
    way.take();
    drop(way);
    copies_go();
}

/// Nobody wants the copies; who still does has them made anew.
pub(super) fn copies_go() {
    let retired = held(&COPIES).drain();
    if !retired.is_empty() {
        let now = Instant::now();
        held(&LEFT).extend(retired.into_iter().map(|old| (now, old)));
    }
}

// ---- When each is shown --------------------------------------------------------------------------------------------------------------------

/// One of a frame's pictures.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum One {
    Generated(usize),
    /// The engine's own.
    Real,
}

/// `LARP_FG_HITCH_RESET=1` (off unless asked for): a frame that takes three times as long as usual has nothing made before it either.
fn hitch_reset() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_FG_HITCH_RESET").is_ok_and(|v| !matches!(v.trim(), "" | "0" | "off" | "false" | "no")))
}

/// How long the engine's frames usually take, to tell one that stands out: a picture between two moments far apart would show neither. From Tequila's
/// `dlssfg.rs` (`stalled`; GPL-3.0-or-later).
#[derive(Default)]
struct Usual(Duration);

impl Usual {
    /// Always one that took longer than this.
    const STALL: Duration = Duration::from_millis(100);
    /// A frame that catches up after a hitch says nothing of what is usual.
    const LEAST: Duration = Duration::from_millis(8);

    /// Behind such a one it begins anew: a rate that stays lower is one stall, not many.
    fn stalled(&mut self, took: Duration, hitches: bool) -> bool {
        if took > Self::STALL || hitches && !self.0.is_zero() && took > self.0 * 3 {
            self.0 = Duration::ZERO;
            return true;
        }
        if took >= Self::LEAST {
            self.0 = if self.0.is_zero() { took } else { (self.0 * 7 + took) / 8 };
        }
        false
    }
}

/// The distance between a frame's pictures where the card had the first one too late for the usual steps: `others` follow it, `took` after the
/// present, `delay` what it takes counting how long it took lately. They share what is left of the frame, and stay apart from each other as long
/// as any of it is left: two due at once would leave one out.
fn closer(every: Duration, others: u32, took: Duration, delay: Duration) -> Duration {
    let others = others.max(1);
    let spare = (every / (others + 1) / 4).min(Duration::from_millis(1));
    let least = (every.saturating_sub(took) / (others + 1)).min(spare);
    (every.saturating_sub(spare + delay) / others).max(least)
}

/// The pictures of a frame that wait for their time. The first generated one is shown a step after the last picture before it, or at once if that is
/// past; the others and the engine's own follow at even steps.
///
/// (Shown at once always, all that one frame takes less than another came between two pictures: with frames of 20 ms that vary by 3 the time between
/// pictures varied by 2.2 ms, and now by 1.4, for 1.9 ms more until the engine's own is seen; steady frames wait for nothing. `generate_tests.rs` has the
/// comparison. After `later.rs` of LarpSandwich Native by MochaMishu, GPL-3.0-or-later, which does not count how long the card takes.)
#[derive(Default)]
pub(super) struct Pace {
    usual: Usual,
    waiting: VecDeque<(Instant, One)>,
    last: Option<Instant>,
    /// How long a frame takes lately.
    every: Duration,
    /// Until the card has made the first one the steps do not begin: the present's signal, and when it was sent.
    first: Option<(u64, Instant)>,
    /// How long the card has been taking for the first one, from its present on.
    late: Duration,
    /// When the engine's own was last shown.
    shown: Option<Instant>,
    /// The engine's own may still wait when its next frame is here: the first picture has all the time the card needs.
    pub(super) patient: bool,
}

impl Pace {
    /// The engine shows a frame: how long after its last one, and whether that was so long that nothing is made between the two ([`Usual`]).
    pub(super) fn frame(&mut self, now: Instant) -> (Duration, bool) {
        let Some(last) = self.last.replace(now) else { return (Duration::ZERO, false) };
        let since = now.saturating_duration_since(last);
        // (Neither a hitch nor two frames at once say how long the next takes.)
        let took = since.clamp(Duration::from_millis(4), Duration::from_millis(160));
        self.every = if self.every.is_zero() { took } else { (self.every * 3 + took.min(self.every * 2)) / 4 };
        (since, self.usual.stalled(since, hitch_reset()))
    }

    /// How long the first of `each` pictures waits so that it comes a step after the last one. Never more than half a step, and a little less than
    /// asked for: otherwise the latest frame of all would have a say for good. (`LARP_FRAME_GENERATION_EVEN=0`: not at all.)
    pub(super) fn waits(&self, now: Instant, each: u32) -> Duration {
        static EVEN: OnceLock<bool> = OnceLock::new();
        /// Not worth another thread's while.
        const LITTLE: Duration = Duration::from_micros(200);
        if !*EVEN.get_or_init(|| std::env::var("LARP_FRAME_GENERATION_EVEN").map_or(true, |v| v.trim() != "0")) {
            return Duration::ZERO;
        }
        let step = self.every / (each + 1);
        let wait = self.shown.map_or(Duration::ZERO, |last| (last + step).saturating_duration_since(now + self.late)).min(step / 2) * 9 / 10;
        if wait < LITTLE { Duration::ZERO } else { wait }
    }

    /// All of `each` pictures wait, the first until `at`.
    pub(super) fn later(&mut self, at: Instant, each: u32) {
        let step = self.every / (each + 1);
        self.waiting = (0..each).map(|k| (at + step * k, One::Generated(k as usize))).chain([(at + step * each, One::Real)]).collect();
        self.first = None;
    }

    /// The first that waited is on its way with signal `n`.
    pub(super) fn sent(&mut self, now: Instant, n: u64) {
        self.first = Some((n, now));
    }

    /// The engine's own is shown.
    pub(super) fn ends(&mut self, now: Instant) {
        self.shown = Some(now);
    }

    /// The first of `each` pictures is on its way with signal `n`; the others wait.
    pub(super) fn plan(&mut self, now: Instant, each: u32, n: u64) {
        let step = self.every / (each + 1);
        self.waiting = (1..each).map(|k| (now + step * k, One::Generated(k as usize))).chain([(now + step * each, One::Real)]).collect();
        self.first = Some((n, now));
    }

    /// The card has come to `done`: as soon as the first is made, the others are put off by so long. False: it has to be asked again.
    ///
    /// The engine's own has to be out before its next frame, which leaves a step for that. A card that takes longer (at 4x a quarter of a frame is
    /// enough) gets the others closer together, in what is left of the frame ([`closer`]). Handed over at their old times they would all have waited
    /// behind the first and come at once with it: 3x and 4x that look like 2x. The distance of a late group goes by how late the card was lately
    /// too, so that it does not widen again with each frame that is a little less late.
    pub(super) fn begins(&mut self, done: u64, now: Instant) -> bool {
        let Some((n, since)) = self.first else { return true };
        // (The engine's own stays ahead of its next frame, unless that waits its turn.)
        let others = self.waiting.len() as u32;
        let step = self.every / (others + 1);
        let spare = (step / 4).min(Duration::from_millis(1));
        let most = if self.patient { self.every } else { step.saturating_sub(spare) };
        let took = now.saturating_duration_since(since);
        // (All are handed over before that frame, however late the card is: with V-Sync the screen takes them one after the other.)
        let last = if self.patient { self.every } else { self.every.saturating_sub(spare * (others + 1)) };
        if done < n && took < last {
            return false;
        }
        super::frames::first_made(now);
        if took <= most {
            self.waiting.iter_mut().for_each(|(at, _)| *at += took);
        } else {
            let apart = closer(self.every, others, took, took.max(self.late));
            self.waiting.iter_mut().zip(1..).for_each(|((at, _), k)| *at = now + apart * k);
        }
        self.late = (self.late * 3 + took.min(last)) / 4;
        self.first = None;
        true
    }

    pub(super) fn next(&self) -> Option<Instant> {
        self.waiting.front().map(|&(at, _)| at)
    }

    /// The one whose time has come. Generated ones that the next has overtaken are left out, the engine's own never.
    pub(super) fn due(&mut self, now: Instant) -> Option<One> {
        while let Some(&(at, one)) = self.waiting.front().filter(|&&(at, _)| at <= now) {
            debug_assert!(at <= now);
            self.waiting.pop_front();
            if one == One::Real || self.next().is_none_or(|next| next > now) {
                return Some(one);
            }
        }
        None
    }

    /// The next frame is here, or the window changes: whether the engine's own picture was still to be shown.
    pub(super) fn over(&mut self) -> bool {
        self.first = None;
        std::mem::take(&mut self.waiting).iter().any(|&(_, one)| one == One::Real)
    }
}

#[cfg(test)]
#[path = "generate_tests.rs"]
pub(super) mod tests;

#[cfg(test)]
mod group_tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    fn pace(late: Duration, patient: bool) -> (Pace, Instant) {
        let now = Instant::now();
        let mut pace = Pace { every: 28 * MS, late, patient, ..Pace::default() };
        pace.plan(now, 3, 1);
        (pace, now)
    }

    fn after(pace: &Pace, from: Instant) -> Vec<Duration> {
        pace.waiting.iter().map(|&(at, _)| at - from).collect()
    }

    #[test]
    fn a_late_group_is_evenly_apart_and_inside_its_frame() {
        assert_eq!(closer(28 * MS, 3, 12 * MS, 12 * MS), 5 * MS);
        assert_eq!(closer(28 * MS, 3, 12 * MS, 18 * MS), 3 * MS);
        // Almost nothing is left: still apart, and before the next frame.
        let apart = closer(28 * MS, 3, 27 * MS, 27 * MS);
        assert!(!apart.is_zero() && 27 * MS + apart * 3 < 28 * MS, "{apart:?}");
        assert_eq!(closer(28 * MS, 3, 30 * MS, 30 * MS), Duration::ZERO);
    }

    #[test]
    fn the_distance_goes_by_how_late_the_card_was_lately() {
        let (mut pace, now) = pace(18 * MS, false);
        assert!(pace.begins(1, now + 12 * MS));
        assert_eq!(after(&pace, now + 12 * MS), [3 * MS, 6 * MS, 9 * MS]);
        assert_eq!(pace.late, 16 * MS + MS / 2);
    }

    #[test]
    fn a_card_on_time_or_a_picture_that_may_wait_keeps_the_steps() {
        for (late, patient, took) in [(Duration::ZERO, false, 2), (18 * MS, false, 2), (18 * MS, true, 12), (Duration::ZERO, true, 26)] {
            let (mut pace, now) = pace(late, patient);
            assert!(pace.begins(1, now + took * MS));
            assert_eq!(after(&pace, now + took * MS), [7 * MS, 14 * MS, 21 * MS], "{late:?} {patient} {took}");
        }
    }
}
