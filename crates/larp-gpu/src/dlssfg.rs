//! Frame generation between the title's presented frames, by one of two
//! generators: NVIDIA's DLSS frame generation, through NVIDIA Streamline
//! ([`crate::streamline`]), or AMD's FSR frame generation
//! ([`crate::fsrfg`]). How many frames are generated to each of
//! the title's (none, or one, two or three: 2x to 4x) and by which
//! generator are asked for at any time ([`ask`], [`ask_generator`], from the
//! layer's settings: at the start and from its menu), within what the
//! generator offers ([`offered`]: DLSS up to three, FSR one); off until
//! asked. Unless one is named, DLSS generates where Streamline is loaded
//! and offers it, else FSR where AMD's runtime does. Either generator works
//! with either of the layer's upscalers: both answer the title's upscaler
//! dispatch, which gives frame generation its inputs.
//!
//! The two differ in who shows the frames. With DLSS, Streamline does: the
//! swap chain is its proxy, a frame's camera and inputs are given to it
//! ([`streamline_frame`]) and the title's present, made as it always is,
//! becomes the generated frames and the title's own, each shown at its time
//! by Streamline's pacing. With FSR the layer does: the context is made and
//! driven through AMD's runtime ([`crate::ffx`]), it writes into pictures of
//! ours, and a thread of ours shows them (below). Both need the same three
//! things of each of the title's frames:
//!
//! - its depth and motion vectors, which the title names in its upscaler
//!   dispatch and may write again before its present: [`dispatched`] copies
//!   them, in the title's list where the dispatch stands, into textures of
//!   ours;
//! - its camera, read from the title's viewport record at the same point
//!   (through what `apps/larp` set with [`set_camera_source`]);
//! - its final picture, which is what the title presents: [`present`].
//!
//! The title records a frame's dispatch, submits its lists and presents on
//! different threads, and it records the next frame while this one is still
//! to be presented; so what [`dispatched`] gathers waits by title list until
//! that list is submitted ([`submitted`], on the thread that also presents).
//!
//! With FSR, at a present the frames between the last picture and this one
//! are generated on a list of ours and the first is shown at once; the others
//! and the title's own picture, kept in a texture of ours, are shown at
//! even steps of the title's frame time by a thread of ours ([`pacer`]).
//! An early next present waits for the kept picture before reusing its textures.
//!
//! Where the title presents more planes than its picture (`crate::planes`:
//! its interface, of another size), frames are generated from the picture
//! alone, at its own size. The other planes are copied into textures of
//! ours at the present, since the title draws into its own again before
//! the last of the frame's pictures is shown, and every picture shown is
//! drawn over the window with those copies blended over it: the generated
//! ones carry the interface of the frame they lead up to, and no interface
//! goes through the generation.
//!
//! A count asked for is taken at the title's next present ([`switch`]),
//! the one point where nothing of ours is between two of its frames but
//! what still waits to be shown of the last, which every present catches
//! up with:
//!
//! - FSR on: the presenting side ([`Presenting`]) is made there and the
//!   pacer started; inputs gathered before are let go, so the first frame
//!   generated to is one whose dispatch was copied after; the context is
//!   made at the first frame with inputs;
//! - FSR off: what waits of the last frame is caught up with, our lists are
//!   retired as their fences complete, and the presenting side, our pictures and
//!   input copies are released; the title's presents go the plain way, as
//!   in a run that never had frame generation;
//! - DLSS on, off, or from one count to another: Streamline is given the
//!   new options ([`crate::streamline::dlssg`]); temporary pauses retain resources,
//!   disabling or changing generators releases them;
//! - from one generator to the other: the one before goes off first, then
//!   the other comes on as above; the generation starts anew.
//!
//! FSR given up after failures ([`give_up`]) goes off at the next
//! present and stays off: a count asked of it later is not taken, and
//! [`offered`] says why. A context AMD's runtime refuses to make is not
//! asked of it again for the same picture, render size and flags; FSR
//! steps aside meanwhile, and DLSS does not take over.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::{Acquire, Relaxed, Release}};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_FENCE_FLAG_NONE, D3D12_HEAP_FLAG_NONE, D3D12_HEAP_PROPERTIES,
    D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_TEXTURE2D,
    D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_FLAG_NONE,
    D3D12_RESOURCE_STATE_COMMON,
    D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
    D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_RENDER_TARGET,
    D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATES, ID3D12CommandAllocator, ID3D12Fence,
    ID3D12GraphicsCommandList, ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_R8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGISwapChain3;
use windows::core::Interface;

use crate::host::{Host, HostList, transition};
use crate::object::This;

#[path = "slfg.rs"]
mod slfg;
pub use slfg::{menu_fg_pause_active, set_menu_fg_pause};

// Host calls present and take_for_framewarp on the same presenting thread.
thread_local! {
    static DIRECT_UI_PLANE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The most frames generated to one of the title's (a 4x rate).
const MOST_GENERATED: u32 = 3;

/// The state our input copies are in between the lists that use them.
const INPUT_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;

/// The state our pictures (the kept frame and the generated ones) are in
/// between the lists that use them: the two they are shown from, a copy
/// where a picture has the window's size and nothing lies over it, a draw
/// where not.
const PICTURE_REST: D3D12_RESOURCE_STATES =
    D3D12_RESOURCE_STATES(D3D12_RESOURCE_STATE_COPY_SOURCE.0 | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE.0);

/// The state the HUD-less picture for Streamline is in between lists, and at
/// the present, where Streamline may read it itself ([`tags_last`]): without
/// the pixel shader's part of [`PICTURE_REST`], which a compute queue cannot
/// take it out of.
pub(crate) const HUDLESS_REST: D3D12_RESOURCE_STATES =
    D3D12_RESOURCE_STATES(D3D12_RESOURCE_STATE_COPY_SOURCE.0 | D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE.0);

/// The state our copies of the planes over the picture are in between the
/// lists that use them: the one they are drawn from.
const OVER_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;

/// Evaluations that fail in a row before a generator is given up for the
/// run.
const FAILURES_TO_GIVE_UP: u32 = 8;

/// The frames FSR generates to one of the title's: the one between two of
/// them (`frame-interpolation.md`).
const FSR_MOST: u32 = 1;

/// What generates the frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Generator {
    /// NVIDIA's, through Streamline ([`crate::streamline`]), which also
    /// shows the frames.
    Dlss,
    /// AMD's, through its FidelityFX runtime ([`crate::fsrfg`]).
    Fsr,
}

impl Generator {
    const BOTH: [Generator; 2] = [Generator::Dlss, Generator::Fsr];

    fn index(self) -> usize {
        self as usize
    }

    pub fn name(self) -> &'static str {
        match self {
            Generator::Dlss => "DLSS",
            Generator::Fsr => "FSR",
        }
    }
}

/// The count last given to [`ask`].
static ASKED: AtomicU32 = AtomicU32::new(0);

/// The generator last given to [`ask_generator`]: 1 DLSS, 2 FSR, 3 XeSS,
/// 0 the default.
static ASKED_GENERATOR: AtomicU32 = AtomicU32::new(0);

/// [`prepare`]'s findings by generator: the most frames it generates to one
/// of the title's, or why it is not there.
static OFFERED: [OnceLock<Result<u32, String>>; 2] = [OnceLock::new(), OnceLock::new()];

/// The versions of FSR frame generation AMD's runtime offers on the card,
/// newest first; and the one it runs for the last context made.
static FSR_VERSIONS: OnceLock<Vec<String>> = OnceLock::new();
static FSR_RUNS: Mutex<Option<String>> = Mutex::new(None);

/// Why a generator was given up for the run, once it was.
static GAVE_UP: [OnceLock<String>; 2] = [OnceLock::new(), OnceLock::new()];

/// Frame generation does without [`prepare`] only where the layer does not
/// answer the title's upscaler.
const NO_UPSCALER: &str =
    "the layer does not answer the title's upscaler, and the frame's depth and motion vectors come from its dispatch";

const NO_CAMERA_HOOK: &str = "no hook for this build (the title's viewport records): no camera";

/// `generator` can generate in this run.
fn can(generator: Generator) -> bool {
    GAVE_UP[generator.index()].get().is_none() && matches!(OFFERED[generator.index()].get(), Some(Ok(_)))
}

/// The most frames `generator` can generate to one of the title's, or why
/// it cannot in this run.
fn offered_by(generator: Generator) -> Result<u32, String> {
    if let Some(why) = GAVE_UP[generator.index()].get() {
        return Err(format!("given up for the rest of the run: {why}"));
    }
    OFFERED[generator.index()]
        .get()
        .cloned()
        .unwrap_or_else(|| Err(NO_UPSCALER.to_owned()))
        .map(|most| most_now(generator, most))
}

/// The most frames DLSS generates to one of the title's, the highest
/// Streamline has said with its frame generation on (0: not said yet).
/// [`prepare`] asks before the swap chain is made, when Streamline may not
/// know. Only ever raised ([`raise_most`]), while an explicit driver step-down
/// cap (`streamline::stepped_down_max`) acts as a hard ceiling.
static DLSS_MOST: AtomicU32 = AtomicU32::new(0);

/// Takes `most`, a count Streamline just said, into `known` only where it
/// is more: a transient 1 (or 0) on resume or on a first poll never lowers
/// a 4x it said before.
fn raise_most(known: &AtomicU32, most: u32) {
    if most > known.load(Relaxed) {
        known.fetch_max(most, Relaxed);
    }
}

/// `offered`, what [`prepare`] found for `generator`, or for DLSS what
/// Streamline has said since (capped only if Streamline explicitly stepped down).
fn most_now(generator: Generator, offered: u32) -> u32 {
    let base = most_for(generator, offered, DLSS_MOST.load(Relaxed));
    match (generator, crate::streamline::stepped_down_max()) {
        (Generator::Dlss, Some(cap)) => base.min(cap),
        _ => base,
    }
}

/// For DLSS the more of `offered` and `said` (what Streamline has said,
/// 0 not yet), held to [`MOST_GENERATED`]: a later lower report never takes
/// back an offered multiplier. For FSR `offered`.
fn most_for(generator: Generator, offered: u32, said: u32) -> u32 {
    match generator {
        Generator::Dlss => offered.max(said).min(MOST_GENERATED),
        Generator::Fsr => offered,
    }
}

/// The generator [`ask_generator`] named; unless it named one, DLSS where it
/// can generate, else FSR where it can.
fn chosen() -> Generator {
    match ASKED_GENERATOR.load(Relaxed) {
        1 => Generator::Dlss,
        2 => Generator::Fsr,
        _ if !can(Generator::Dlss) && can(Generator::Fsr) => Generator::Fsr,
        _ => Generator::Dlss,
    }
}

/// The generator that generates when frames are asked for, and the most
/// frames it can generate to one of the title's (DLSS 1 to 3, FSR 1); or
/// why there is no frame generation in this run (no upscaler of the
/// layer's, no camera hook, no Streamline, no AMD runtime, given up after
/// failures, ...).
pub fn offered() -> Result<(Generator, u32), String> {
    let generator = chosen();
    offered_by(generator).map(|most| (generator, most)).map_err(|why| {
        if ASKED_GENERATOR.load(Relaxed) == 0 {
            let fsr = offered_by(Generator::Fsr).err().unwrap_or_default();
            format!("DLSS: {why}; FSR: {fsr}")
        } else {
            format!("{}: {why}", generator.name())
        }
    })
}

/// Asks for `count` frames generated to each of the title's (0: off), from
/// any thread at any time; taken at the title's next present. What will be
/// generated: `count` within what [`offered`] says, 0 where it offers none.
pub fn ask(count: u32) -> u32 {
    ASKED.store(count.min(MOST_GENERATED), Relaxed);
    wanted().1
}

/// Asks for a generator (1 DLSS, 2 FSR, 3 XeSS; `None`: the default, DLSS
/// where it can generate, else FSR), from any thread at any time; taken at the
/// title's next present (XeSS is picked up at startup by [`crate::xefg`]).
pub fn ask_generator(which: Option<u32>) {
    ASKED_GENERATOR.store(
        match which {
            Some(n @ (1..=3)) => n,
            _ => 0,
        },
        Relaxed,
    );
}

/// Multiplier (`2..=4`) requested via `settings.ini` when `frame_generator = xess`
/// (`3`) and `frame_generation` is non-zero (`1..=3` generated frames), else `0`.
pub(crate) fn asked_xess_multiplier() -> u32 {
    if ASKED_GENERATOR.load(Relaxed) != 3 {
        return 0;
    }
    let generated = ASKED.load(Relaxed);
    if (1..=3).contains(&generated) { generated + 1 } else { 0 }
}

fn unavailable_status(why: &str) -> String {
    if let Some(reason) = why
        .strip_prefix("DLSS: ")
        .and_then(|s| s.strip_prefix(crate::streamline::SUPPORT_RESULT))
    {
        return format!("DLSS error {reason}.");
    }
    format!("Not there: {why}.")
}

/// For the settings menu: how frame generation stands against what was
/// asked for, and which generator generates; empty while none is asked for.
pub fn status() -> String {
    if crate::xefg::presents() {
        let cap_note = match crate::xefg::capped() {
            Some((req, cap)) => format!(" ({req}x requested; Intel caps XeSS FG at {cap}x on non-Intel GPUs — 3x/4x require Intel Arc)"),
            None => String::new(),
        };
        return match crate::xefg::status() {
            Some((version, shown)) => {
                format!("Intel XeSS {version} {shown}x generates (chosen at startup){cap_note}; these entries count in a run without it.")
            }
            None => format!("Intel XeSS frame generation is on (chosen at startup){cap_note}, waiting for the upscaler's frames; these entries count in a run without it."),
        };
    }
    let asked = asked();
    if asked == 0 {
        return String::new();
    }
    if ASKED_GENERATOR.load(Relaxed) == 3 {
        return "XeSS frame generation is unavailable. Enable it at startup with libxess_fg.dll and libxell.dll installed.".to_owned();
    }
    let (generator, most) = match offered() {
        Ok(found) => found,
        Err(why) => return unavailable_status(&why),
    };
    // The layer's upscaler, whose dispatch gives the inputs: as the title
    // was last told, without fixing what it is told first.
    if !crate::dlss::on() {
        return "Needs the layer's upscaler (DLSS or FSR) on.".to_owned();
    }
    let count = asked.min(most);
    let active = (running(), generated_each()) == (Some(generator), count);
    if generator == Generator::Dlss {
        return dlss_status(asked, most, active.then(|| SL_PRESENTS.load(Relaxed)));
    }
    let mut said = if active {
        format!("FSR generates {count} to each frame ({}x), by {}.", count + 1, fsr_version())
    } else {
        format!("{}: taken at the title's next present.", generator.name())
    };
    if asked > most {
        said.push_str(&format!(" Its most is {}x.", most + 1));
    }
    said
}

/// The version of FSR frame generation that runs: the one AMD's runtime
/// named for the last context made, else the newest it offers, which it
/// makes unless told otherwise.
fn fsr_version() -> String {
    held(&FSR_RUNS).clone().unwrap_or_else(|| {
        FSR_VERSIONS.get().and_then(|v| v.first()).map_or_else(|| "?".to_owned(), |v| format!("{v} (offered)"))
    })
}

/// What was asked for.
fn asked() -> u32 {
    ASKED.load(Relaxed)
}

/// Whether something asked for makes another picture of the one the title
/// presents, and an interface drawn into that would go along with it: frame
/// generation, frame warp or neural rendering. In a plane of its own the
/// interface stays out of it (`larp_hle::settings::ui_plane_at_4k`).
pub fn takes_the_interface_along() -> bool {
    asked() != 0 || crate::xefg::on() || crate::framewarp::active() || crate::dlss::nr::asked()
}

/// The generator asked for, and the count asked for within what it offers.
/// For XeSS, 0 (FSR's, which turns the layer's generation off): that is
/// Intel's swap chain (`crate::xefg`), taken at startup, and the layer's
/// own generators never stand in for it.
fn wanted() -> (Generator, u32) {
    if ASKED_GENERATOR.load(Relaxed) == 3 {
        return (Generator::Fsr, 0);
    }
    let generator = chosen();
    match OFFERED[generator.index()].get() {
        Some(Ok(most)) if can(generator) => (generator, asked().min(most_now(generator, *most))),
        _ => (generator, 0),
    }
}

/// Whether DLSS Frame Generation through Streamline is currently requested.
pub(crate) fn dlss_wanted() -> bool {
    dlss_wanted_count() != 0
}

// Adapted from VODKA v0.8.0 (GPL-3.0-or-later).
/// Requested DLSS frames per real frame, limited to what the runtime offers
/// (0: DLSS FG is not asked for, or XeSS presents).
pub(crate) fn dlss_wanted_count() -> u32 {
    if crate::xefg::on() {
        return 0;
    }
    match wanted() {
        (Generator::Dlss, count) => count,
        (Generator::Fsr, _) => 0,
    }
}

/// The frames generated to each of the title's as of its last present (0:
/// off), and the generator (its index and one; 0: off). A stopped side
/// can still own in-flight submissions.
static GENERATED_EACH: AtomicU32 = AtomicU32::new(0);
static RUNNING: AtomicU32 = AtomicU32::new(0);

/// The frames generated to each of the title's now (0: off).
pub fn generated_each() -> u32 {
    GENERATED_EACH.load(Relaxed)
}

/// Updates [`GENERATED_EACH`] and synchronizes the FG-active barrier safety gate
/// (`perf_flags::set_fg_active`) and pre-UI hudless capture interest (`hudless::update_wanted`).
#[inline]
fn set_generated_each(count: u32) {
    GENERATED_EACH.store(count, Relaxed);
    crate::perf_flags::set_fg_active(count != 0 || crate::xefg::on());
    crate::hudless::update_wanted();
}

/// The generator that generates now.
pub fn running() -> Option<Generator> {
    Generator::BOTH.into_iter().find(|g| g.index() as u32 + 1 == RUNNING.load(Relaxed))
}

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The title's camera for the frame it is drawing: its camera matrix (rows
/// right, up, back and position in the world; a point of the camera's
/// space times the matrix is the point in the world) and its projection's
/// near and far distance, vertical field of view in degrees and aspect.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub matrix: [[f32; 4]; 4],
    pub near: f32,
    pub far: f32,
    pub fov_degrees: f32,
    pub aspect: f32,
}

static CAMERA_SOURCE: OnceLock<fn() -> Option<Camera>> = OnceLock::new();

/// Sets what reads the title's camera on the thread that records its
/// upscaler dispatch. Without one no frame is generated.
pub fn set_camera_source(source: fn() -> Option<Camera>) {
    let _ = CAMERA_SOURCE.set(source);
}

/// Reads the title's current camera from the installed camera source, if any.
pub(crate) fn title_camera() -> Option<Camera> {
    CAMERA_SOURCE.get().and_then(|read| read())
}

/// The title's viewport camera on the thread that records its upscaler dispatch, as Beer RR's
/// fallback pose: world-to-view rotation (right-handed, `-Z` forward), position and lens scale.
/// `None` where there is no record, or it is of another lens than the dispatch's.
pub(crate) fn viewport_pose(planes: [f32; 2], fov: f32) -> Option<([[f32; 4]; 4], [f32; 3], [f32; 2])> {
    pose_of(&CAMERA_SOURCE.get().and_then(|read| read())?, planes, fov)
}

fn pose_of(camera: &Camera, planes: [f32; 2], fov: f32) -> Option<([[f32; 4]; 4], [f32; 3], [f32; 2])> {
    let m = camera.matrix;
    if !m.iter().flatten().all(|v| v.is_finite()) {
        return None;
    }
    let dot = |a: usize, b: usize| (0..3).map(|k| m[a][k] * m[b][k]).sum::<f32>();
    if !(0..3).all(|i| (0..3).all(|j| (dot(i, j) - f32::from(u8::from(i == j))).abs() < 0.02)) {
        return None;
    }
    let close = |a: f32, b: f32| (a - b).abs() <= 1e-3 * a.abs().max(b.abs());
    let camera_fov = camera.fov_degrees.to_radians();
    if !(close(camera.near.min(camera.far), planes[0].min(planes[1]))
        && close(camera.near.max(camera.far), planes[0].max(planes[1]))
        && close(camera_fov, fov)
        && camera.aspect > 0.1
        && camera.aspect < 10.0)
    {
        return None;
    }
    let mut rotation = [[0.0; 4]; 4];
    for (r, row) in rotation.iter_mut().take(3).enumerate() {
        *row = [m[0][r], m[1][r], m[2][r], 0.0];
    }
    rotation[3][3] = 1.0;
    let sy = 1.0 / (camera_fov * 0.5).tan();
    Some((rotation, [m[3][0], m[3][1], m[3][2]], [sy / camera.aspect, sy]))
}

/// Asks each generator whether it is there, and keeps the answers for
/// [`offered`]: Streamline, set up when the host device was made, and AMD's
/// runtime, once [`crate::ffx::prepare`] loaded it. The lines to print:
/// each generator's answer, and what frame generation starts with.
pub fn prepare() -> Vec<String> {
    let mut lines = Vec::new();
    for generator in Generator::BOTH {
        let found = OFFERED[generator.index()]
            .get_or_init(|| match generator {
                Generator::Dlss => available_dlss(),
                Generator::Fsr => available_fsr(),
            })
            .clone();
        let name = generator.name();
        lines.push(match found {
            Ok(most) => format!(
                "frame generation by {name} available: at most {most} generated to each frame of the title ({}x){}",
                most + 1,
                match generator {
                    Generator::Dlss => String::new(),
                    Generator::Fsr => format!("; versions {}", FSR_VERSIONS.get().map_or(String::new(), |v| v.join(", "))),
                }
            ),
            Err(why) => format!("frame generation by {name} not there: {why}"),
        });
    }
    let ((generator, start), asked) = (wanted(), asked());
    let name = generator.name();
    lines.push(format!(
        "frame generation {}; changed in the layer's menu, made at the first present it is on for",
        match start {
            0 => "off at the start".to_owned(),
            n if n < asked => format!("by {name} at the start, {n} generated to each frame ({}x; asked {}x)", n + 1, asked + 1),
            n => format!("by {name} at the start, {n} generated to each frame ({}x)", n + 1),
        },
    ));
    lines
}

/// The most frames DLSS generates to one of the title's, or why it is not
/// there: Streamline with its frame generation, which it loads only on a
/// card and driver that support it.
fn available_dlss() -> Result<u32, String> {
    if !crate::streamline::active() {
        return Err(crate::streamline::status().unwrap_or_else(|| "Streamline is not set up".to_owned()));
    }
    if CAMERA_SOURCE.get().is_none() {
        return Err(NO_CAMERA_HOOK.to_owned());
    }
    // The MFG Unlocker generates up to 4x whatever Streamline reports (#198).
    if crate::streamline::mfg_unlocker_loaded() {
        return Ok(MOST_GENERATED);
    }
    // One until Streamline says more ([`DLSS_MOST`]).
    Ok(crate::streamline::dlssg_state().map_or(1, |(_, _, most)| most.clamp(1, MOST_GENERATED)))
}

/// The most frames FSR generates to one of the title's, or why it is not
/// there: AMD's runtime, and a version of its frame generation for the card.
fn available_fsr() -> Result<u32, String> {
    crate::ffx::prepare().map_err(|why| format!("AMD's FidelityFX runtime is not there: {why}"))?;
    if CAMERA_SOURCE.get().is_none() {
        return Err(NO_CAMERA_HOOK.to_owned());
    }
    let versions: Vec<String> = crate::ffx::versions(crate::ffx::CREATE_FRAMEGENERATION).into_iter().map(|(_, name)| name).collect();
    if versions.is_empty() {
        return Err("AMD's FidelityFX runtime offers no frame generation on this card".to_owned());
    }
    let _ = FSR_VERSIONS.set(versions);
    Ok(FSR_MOST)
}

/// What the layer's answer to the title's upscaler dispatch (DLSS's or
/// FSR's) knows of the frame.
pub(crate) struct Dispatched {
    /// The title's depth and motion vector textures.
    pub depth: This,
    pub vectors: This,
    pub render: [u32; 2],
    pub upscale: [u32; 2],
    pub vectors_scale: [f32; 2],
    /// As passed to the upscaler, in render pixels.
    pub jitter: [f32; 2],
    pub reset: bool,
    /// The two plane distances of the description (the title swaps them
    /// when its depth is inverted) and its vertical field of view, radians.
    pub planes: [f32; 2],
    pub fov: f32,
    pub depth_inverted: bool,
    pub vectors_jittered: bool,
    pub vectors_at_output: bool,
}

/// Our copies of a frame's depth and motion vectors. Whoever names them in
/// a list holds a share until the list has run.
struct InputCopies {
    depth: ID3D12Resource,
    vectors: ID3D12Resource,
    made_for: [D3D12_RESOURCE_DESC; 2],
    /// The number of its last write ([`in_turn`]), 0 where that was not on
    /// the graphics queue.
    written: AtomicU64,
}

/// A frame's inputs, from its dispatch to its present.
struct Inputs {
    copies: Arc<InputCopies>,
    render: [u32; 2],
    /// The part of the motion vector texture the frame uses.
    vectors_size: [u32; 2],
    vectors_scale: [f32; 2],
    jitter: [f32; 2],
    reset: bool,
    planes: [f32; 2],
    fov: f32,
    depth_inverted: bool,
    vectors_jittered: bool,
    vectors_at_output: bool,
    camera: Option<Camera>,
    consumed: crate::framewarp::ConsumedInput,
    // An NR activation and its dispatch. Zero means NR was inactive.
    serial: u64,
    nr_epoch: u64,
}

/// A slot with no references outside the pool is safe to write again.
/// Sized with headroom for record-ahead lists, submitted inputs, and pacer/SL holds.
const COPY_SLOTS: usize = 12;
static COPIES: Mutex<Vec<Arc<InputCopies>>> = Mutex::new(Vec::new());

/// The pairs of a shape after which they are written in turn ([`in_turn`]):
/// the one of the frame before stays whole beside the one being recorded.
const PAIRS_IN_TURN: usize = 2;

/// Opt-in `LARP_FG_PAIRS_IN_TURN=1`: with no idle pair, the pair written
/// longest ago is written again ([`in_turn`]) instead of a further one made.
fn pairs_in_turn() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    crate::abtest::pick("LARP_FG_PAIRS_IN_TURN", *ON.get_or_init(|| crate::renderopt::enabled("LARP_FG_PAIRS_IN_TURN")))
}

/// The pair that fits and was written longest ago, once there are
/// [`PAIRS_IN_TURN`]. It may still be held by a list or a present in flight:
/// those are on the graphics queue, as the new write is, and were sent
/// before it, so the queue's order alone keeps them apart. Pairs last
/// written elsewhere (`written` 0) are left to [`copy_slot`].
fn in_turn<T>(pool: &[Arc<T>], fits: impl Fn(&T) -> bool, written: impl Fn(&T) -> u64) -> Option<usize> {
    let fitting = || pool.iter().enumerate().filter(|(_, pair)| fits(pair) && written(pair) != 0);
    if fitting().count() < PAIRS_IN_TURN {
        return None;
    }
    fitting().min_by_key(|(_, pair)| written(pair)).map(|(index, _)| index)
}

#[derive(Debug, PartialEq, Eq)]
enum CopySlot {
    Reuse(usize),
    Replace(usize),
    New,
}

fn copy_slot<T>(pool: &[Arc<T>], fits: impl Fn(&T) -> bool) -> Option<CopySlot> {
    let mut idle = None;
    for (index, copies) in pool.iter().enumerate() {
        if Arc::strong_count(copies) == 1 {
            if fits(copies) {
                return Some(CopySlot::Reuse(index));
            }
            idle = Some(index);
        }
    }
    idle.map(CopySlot::Replace).or_else(|| (pool.len() < COPY_SLOTS).then_some(CopySlot::New))
}

impl Drop for InputCopies {
    /// Streamline may still read them for the last present ([`tags_last`]):
    /// they go behind everything the title has sent since.
    fn drop(&mut self) {
        crate::host::retire(self.depth.clone());
        crate::host::retire(self.vectors.clone());
    }
}

/// Opt-in `LARP_SL_TAGS_LAST=1`: Streamline reads our copies of the depth,
/// the motion vectors and the HUD-less picture themselves at the present, as
/// its guide asks for (`eValidUntilPresent`), instead of a copy of its own of
/// each, whole, on every frame, of which it keeps two frames' worth (177 MB
/// at 2960x1664 to 4K). Ours keep their contents that long: the next write to
/// any of them is on the graphics queue behind this present, and that queue
/// waits at a present until the frames made for it are done
/// (`DLSSGQueueParallelismMode::eBlockPresentingClientQueue`, the default).
fn tags_last() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    crate::abtest::pick("LARP_SL_TAGS_LAST", *ON.get_or_init(|| crate::renderopt::enabled("LARP_SL_TAGS_LAST")))
}

/// Opt-in `LARP_FG_CAMERA=projection`: send identity prev/curr clip matrices
/// and origin/unit axes (looking down -Z) so DLSS-G relies purely on motion
/// vectors (adapted from LMB v0.8.1 `82a3657`, GPL-3.0-or-later). Default stays
/// `real`.
fn projection_camera() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    let default = *ON.get_or_init(|| {
        matches!(
            std::env::var("LARP_FG_CAMERA").ok().as_deref().map(|s| s.trim().to_ascii_lowercase()).as_deref(),
            Some("projection" | "proj")
        )
    });
    crate::abtest::pick("LARP_FG_CAMERA", default)
}

/// Optional `LARP_FG_DEPTH_SEPARATION` (float, default 40.0 per NVIDIA
/// `sl_consts.h`): minimum relative linear depth object separation.
fn depth_separation() -> f32 {
    static VAL: OnceLock<f32> = OnceLock::new();
    *VAL.get_or_init(|| {
        std::env::var("LARP_FG_DEPTH_SEPARATION")
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(40.0)
    })
}

/// A list of the compute queue has written input copies of ours, or one may
/// have, unseen (its lists are told only by a type of their own,
/// `crate::queues::async_compute`): the copies' next write is then not known
/// to be behind the present ([`tags_last`]).
static COPIED_ON_COMPUTE: AtomicBool = AtomicBool::new(false);

/// Inputs by title list until submission, or `None` if the upscale or
/// the input copy failed.
static PENDING: Mutex<Vec<(usize, Option<Inputs>)>> = Mutex::new(Vec::new());
static PENDING_ANY: AtomicBool = AtomicBool::new(false);

// Deferred retirement and capture epochs adapted from @fantastic-candy, #2918.
// PENDING serializes queue changes and pose publication, in that order.
// COPIES never nests with PENDING. A recorder may outlive a generator switch.
static INPUT_EPOCH: AtomicU64 = AtomicU64::new(0);
static CAPTURE_DIRTY: AtomicBool = AtomicBool::new(false);
static TRIM: AtomicBool = AtomicBool::new(false);

fn current_inputs<'a, T>(lock: &'a Mutex<T>, epoch: &AtomicU64, captured: u64) -> Option<MutexGuard<'a, T>> {
    let guard = held(lock);
    (epoch.load(Acquire) == captured).then_some(guard)
}

/// The last submitted dispatch, until present. Some(None) is an explicit
/// miss: a recovery before that same present cannot reuse pre-miss history.
static SUBMITTED: Mutex<Option<Option<Inputs>>> = Mutex::new(None);

fn take_submitted() -> Option<Inputs> {
    let submitted = held(&SUBMITTED).take();
    if matches!(submitted, Some(None)) && crate::framewarp::active() {
        crate::framewarp::missed_present();
    }
    submitted.flatten()
}

/// `None` means no earlier dispatch. A failed copy, like an explicit cut,
/// breaks continuity even if a later dispatch supplies usable resources.
fn carry_reset<T>(
    previous: Option<&mut Option<T>>,
    next: &mut Option<T>,
    reset: impl Fn(&mut T) -> &mut bool,
) {
    if let (Some(prior), Some(input)) = (previous, next) {
        *reset(input) |= prior.as_mut().is_none_or(|earlier| *reset(earlier));
    }
}

// Since the last report.
/// By generator ([`Generator::index`]).
static GENERATED: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static GENERATED_PRESENTED: AtomicU64 = AtomicU64::new(0);
static ATTEMPTS: AtomicU64 = AtomicU64::new(0);
static STATUS: AtomicU64 = AtomicU64::new(0);
static ERRORS: AtomicU64 = AtomicU64::new(0);
static CANCELED: AtomicU64 = AtomicU64::new(0);
static UNDELIVERED: AtomicU64 = AtomicU64::new(0);
static PRESENTED: AtomicU64 = AtomicU64::new(0);
static TITLE_FRAMES: AtomicU64 = AtomicU64::new(0);
/// By generator.
static FAILED: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static NO_INPUTS: AtomicU64 = AtomicU64::new(0);
static NO_CAMERA: AtomicU64 = AtomicU64::new(0);
static STEPPED_ASIDE: AtomicU64 = AtomicU64::new(0);
static RESETS: AtomicU64 = AtomicU64::new(0);
static LATE: AtomicU64 = AtomicU64::new(0);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static COPIED: AtomicU64 = AtomicU64::new(0);
static UNSUBMITTED: AtomicU64 = AtomicU64::new(0);
/// Since the start; by generator.
static FEATURES: AtomicU64 = AtomicU64::new(0);
static COPIES_MADE: AtomicU64 = AtomicU64::new(0);

/// For `crate::cutlog`: presents without inputs, those with inputs that
/// DLSS-G stayed off for after them, and resets.
pub(crate) fn cut_counts() -> [u64; 3] {
    [&NO_INPUTS, &SL_REARM_HELD, &RESETS].map(|n| n.load(Relaxed))
}

fn describe(texture: &ID3D12Resource) -> (D3D12_RESOURCE_DESC, (u64, u32, i32)) {
    // SAFETY: a live resource.
    let desc = unsafe { texture.GetDesc() };
    (desc, (desc.Width, desc.Height, desc.Format.0))
}

/// A texture of ours like `desc`, in `state`.
pub(crate) fn texture(desc: &D3D12_RESOURCE_DESC, state: D3D12_RESOURCE_STATES) -> Option<ID3D12Resource> {
    let host = crate::host::host()?;
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    let _zone = larp_tracy::zone!("driver: frame generation texture made");
    // SAFETY: plain creation of a texture.
    match unsafe { host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut made) } {
        Ok(()) => made.inspect(|t| crate::hostmem::committed(crate::hostmem::Pool::FrameGen, &heap, t)),
        Err(e) => {
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    error = %e,
                    width = desc.Width,
                    height = desc.Height,
                    format = desc.Format.0,
                    "frame generation: a texture of ours could not be made (said once)"
                );
            }
            None
        }
    }
}

// Immutable metadata only. Weak keys keep the allocation addresses unique
// even after destruction, without retaining a title texture or its VRAM.
// Never cache layouts, guide contents or Streamline's frame-scoped tags.
struct GuidePair<T> {
    depth: Weak<T>,
    vectors: Weak<T>,
    descs: [D3D12_RESOURCE_DESC; 2],
    distinct: bool,
}

fn guide_pair<T>(
    cache: &mut [Option<GuidePair<T>>; 4],
    depth: &Arc<T>,
    vectors: &Arc<T>,
    query: impl FnOnce() -> ([D3D12_RESOURCE_DESC; 2], bool),
) -> ([D3D12_RESOURCE_DESC; 2], bool) {
    if let Some(pair) = cache.iter().flatten().find(|p| {
        p.depth.as_ptr() == Arc::as_ptr(depth) && p.vectors.as_ptr() == Arc::as_ptr(vectors)
    }) {
        return (pair.descs, pair.distinct);
    }
    let (descs, distinct) = query();
    cache.rotate_right(1);
    cache[0] = Some(GuidePair {
        depth: Arc::downgrade(depth),
        vectors: Arc::downgrade(vectors),
        descs,
        distinct,
    });
    (descs, distinct)
}

/// Reuses idle copies of the same shape, or makes a pair in a free slot.
/// If all slots are held by lists or presents, this frame skips generation.
/// `ordered`: every use of them is on the graphics queue ([`in_turn`]).
fn input_copies(epoch: u64, descs: [D3D12_RESOURCE_DESC; 2], ordered: bool) -> Option<Arc<InputCopies>> {
    // As the title's, less what only its own use needs: a copy is written
    // by copies and read by the feature.
    let like = |mut desc: D3D12_RESOURCE_DESC| {
        desc.Alignment = 0;
        desc.Flags &= D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL;
        desc
    };
    let made_for = descs.map(like);
    let mut pool = current_inputs(&COPIES, &INPUT_EPOCH, epoch)?;
    if !wants_inputs() {
        return None;
    }
    // Arm before allocation, including reuse and failed or stale recordings.
    TRIM.store(true, Release);
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let written = if ordered { WRITES.fetch_add(1, Relaxed) + 1 } else { 0 };
    let fits = |copies: &InputCopies| copies.made_for == made_for;
    let turn = if ordered && pairs_in_turn() { in_turn(&pool, fits, |copies| copies.written.load(Relaxed)) } else { None };
    let slot = match turn {
        Some(index) => CopySlot::Reuse(index),
        None => copy_slot(&pool, fits)?,
    };
    let replace = match slot {
        CopySlot::Reuse(index) => {
            pool[index].written.store(written, Relaxed);
            return Some(pool[index].clone());
        }
        CopySlot::Replace(index) => Some(index),
        CopySlot::New => None,
    };
    let made = Arc::new(InputCopies {
        depth: texture(&made_for[0], INPUT_REST)?,
        vectors: texture(&made_for[1], INPUT_REST)?,
        made_for,
        written: AtomicU64::new(written),
    });
    COPIES_MADE.fetch_add(1, Relaxed);
    tracing::debug!(
        depth = format_args!("{}x{} format {}", descs[0].Width, descs[0].Height, descs[0].Format.0),
        motion_vectors = format_args!("{}x{} format {}", descs[1].Width, descs[1].Height, descs[1].Format.0),
        "frame generation: copies of the frame's depth and motion vectors made"
    );
    if let Some(index) = replace {
        pool[index] = made.clone();
    } else {
        pool.push(made.clone());
    }
    Some(made)
}

fn wants_inputs() -> bool {
    generated_each() != 0 || shared_inputs()
}

fn shared_inputs() -> bool {
    crate::xefg::presents() || crate::framewarp::wants_inputs() || crate::dlss::nr::epoch() != 0
}

fn capture_epoch() -> Option<u64> {
    let epoch = INPUT_EPOCH.load(Acquire);
    if !wants_inputs() {
        return None;
    }
    CAPTURE_DIRTY.store(true, Release);
    Some(epoch)
}

// CopyResource reads every mip, slice and plane. The submitted layout alone
// can be stale at this dispatch, even when it covers the whole texture.
fn guide_transitions(
    [mips, slices, planes]: [u32; 3],
    mut layout_now: impl FnMut(u32) -> Option<u32>,
    mut transition: impl FnMut([u32; 6], u32),
) -> Option<()> {
    for index in 0..mips.checked_mul(slices)?.checked_mul(planes)? {
        let layout = layout_now(index)?;
        if !crate::barriers::holds(layout, crate::barriers::ACCESS_COPY_SOURCE) {
            transition([index, 0, 0, 0, 0, 0], layout);
        }
    }
    Some(())
}

/// The title's upscaler dispatch was answered on `list`, the host side of
/// `title_list`: the frame's depth and motion vectors are copied where the
/// dispatch stands, and its camera is read.
pub(crate) fn dispatched(list: &HostList, title_list: This, d: &Dispatched) {
    let Some(epoch) = capture_epoch() else { return };
    let _zone = larp_tracy::zone!("frame generation: copy the frame's inputs");
    let (Some(depth), Some(vectors)) = (crate::resource::host_copy(d.depth), crate::resource::host_copy(d.vectors)) else {
        missed_upscale_for(epoch, Some(title_list));
        return;
    };
    // A small per-recorder ring covers rotating guide buffers. COM identity
    // (which can require two QueryInterface calls) is also stable for the pair.
    thread_local! {
        static GUIDES: std::cell::RefCell<[Option<GuidePair<crate::resource::HostTexture>>; 4]> =
            const { std::cell::RefCell::new([const { None }; 4]) };
    }
    let (descs, distinct) = GUIDES.with_borrow_mut(|cache| {
        guide_pair(cache, &depth, &vectors, || {
            ([describe(&depth.texture).0, describe(&vectors.texture).0], depth.texture != vectors.texture)
        })
    });
    // Intel's generation reads them on a queue of its own, and the compute
    // queue's lists are told only where they have a type of their own.
    let ordered = !list.compute && crate::queues::async_compute() && !crate::xefg::presents();
    let Some(copies) = input_copies(epoch, descs, ordered) else {
        missed_upscale_for(epoch, Some(title_list));
        return;
    };
    use crate::barriers::{ACCESS_COPY_SOURCE, ACCESS_SHADER_RESOURCE, around, holds, record_textures};
    let mut read = smallvec::SmallVec::<[crate::barriers::Texture; 4]>::new();
    let mut restore = smallvec::SmallVec::<[crate::barriers::Texture; 4]>::new();
    let distinct_vectors = distinct.then_some(&vectors);
    for source in std::iter::once(&depth).chain(distinct_vectors) {
        // HostList::uses manages legacy states for layer-owned resources.
        if source.rest().is_some() {
            continue;
        }
        let result = guide_transitions(source.shape(), |i| list.layout_of_now(source, i), |sub, layout| {
            let [mut to, mut back] = around(&source.texture, sub, layout, ACCESS_COPY_SOURCE);
            if holds(layout, ACCESS_SHADER_RESOURCE) {
                to.access[0] = ACCESS_SHADER_RESOURCE;
                back.access[1] = ACCESS_SHADER_RESOURCE;
            }
            read.push(to);
            restore.push(back);
        });
        if result.is_none() {
            missed_upscale_for(epoch, Some(title_list));
            return;
        }
    }
    list.uses(d.depth, &depth, ACCESS_COPY_SOURCE);
    list.uses(d.vectors, &vectors, ACCESS_COPY_SOURCE);
    list.flush_pending_barriers();
    record_textures(&list.list, &read);
    // SAFETY: both guides are copy-readable here. Every list returns our
    // destinations to their resting state and restores the guides below.
    unsafe {
        list.list.ResourceBarrier(&[
            transition(&copies.depth, INPUT_REST, D3D12_RESOURCE_STATE_COPY_DEST),
            transition(&copies.vectors, INPUT_REST, D3D12_RESOURCE_STATE_COPY_DEST),
        ]);
        list.list.CopyResource(&copies.depth, &depth.texture);
        list.list.CopyResource(&copies.vectors, &vectors.texture);
        list.list.ResourceBarrier(&[
            transition(&copies.depth, D3D12_RESOURCE_STATE_COPY_DEST, INPUT_REST),
            transition(&copies.vectors, D3D12_RESOURCE_STATE_COPY_DEST, INPUT_REST),
        ]);
    }
    record_textures(&list.list, &restore);
    list.hold(Box::new(copies.clone()));
    if list.compute || !crate::queues::async_compute() {
        COPIED_ON_COMPUTE.store(true, Relaxed);
    }
    COPIED.fetch_add(1, Relaxed);
    // COPIED resets at each diagnostics report and cannot identify a frame.
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let nr_epoch = crate::dlss::nr::epoch();
    let serial = if nr_epoch == 0 { 0 } else { SERIAL.fetch_add(1, Relaxed) + 1 };
    let inputs = Inputs {
        copies,
        render: d.render,
        vectors_size: if d.vectors_at_output { d.upscale } else { d.render },
        vectors_scale: d.vectors_scale,
        jitter: d.jitter,
        reset: d.reset,
        planes: d.planes,
        fov: d.fov,
        depth_inverted: d.depth_inverted,
        vectors_jittered: d.vectors_jittered,
        vectors_at_output: d.vectors_at_output,
        camera: CAMERA_SOURCE.get().and_then(|read| read()),
        consumed: crate::framewarp::snapshot_consumed(),
        serial,
        nr_epoch,
    };
    let warp = crate::framewarp::active().then(|| {
        let view = inputs.camera.as_ref().filter(|_| !inputs.reset).and_then(|c| View::of(c, &inputs));
        (view, inputs.consumed)
    });
    pending_input(epoch, Some(title_list), Some(inputs), warp);
}

/// A miss replaces only this recording. An abandoned list cannot erase
/// a previous submission, and a missing list publishes no queue entry.
pub(crate) fn missed_upscale(title_list: Option<This>) {
    if let Some(epoch) = capture_epoch() {
        missed_upscale_for(epoch, title_list);
    }
}

fn missed_upscale_for(epoch: u64, title_list: Option<This>) {
    let warp = crate::framewarp::active().then(|| (None, crate::framewarp::snapshot_consumed()));
    pending_input(epoch, title_list, None, warp);
}

#[derive(Debug, PartialEq, Eq)]
enum Publication {
    Stale,
    Accepted { cut: bool },
}

fn pending_input(
    epoch: u64,
    title_list: Option<This>,
    mut inputs: Option<Inputs>,
    warp: Option<(Option<View>, crate::framewarp::ConsumedInput)>,
) -> Publication {
    let key = title_list.filter(|list| !list.is_null()).map_or(0, |list| crate::list::submitted_as(list) as usize);
    publish_current(&PENDING, &INPUT_EPOCH, epoch, wants_inputs, |pending| {
        CAPTURE_DIRTY.store(true, Release);
        let cut = if key == 0 {
            true
        } else {
            let prior = pending.iter_mut().find(|(k, _)| *k == key).map(|(_, item)| item);
            carry_reset(prior, &mut inputs, |i| &mut i.reset);
            let cut = inputs.as_ref().is_none_or(|i| i.reset);
            record_pending(pending, key, inputs);
            PENDING_ANY.store(true, Relaxed);
            cut
        };
        if let Some((view, consumed)) = warp {
            crate::framewarp::publish_view(view.filter(|_| !cut), consumed);
        }
        cut
    })
}

fn publish_current<T>(
    lock: &Mutex<T>,
    epoch: &AtomicU64,
    captured: u64,
    demand: impl FnOnce() -> bool,
    publish: impl FnOnce(&mut T) -> bool,
) -> Publication {
    let Some(mut pending) = current_inputs(lock, epoch, captured) else {
        return Publication::Stale;
    };
    if !demand() {
        return Publication::Stale;
    }
    let cut = publish(&mut pending);
    Publication::Accepted { cut }
}

fn discard_pending<T>(pending: &mut Vec<(usize, Option<T>)>, key: usize) {
    pending.retain(|(k, _)| *k != key);
}

/// A discarded recording never reaches submitted(). Its pointer can be
/// reused for a list with no upscale at all, including a recycled back list.
pub(crate) fn discard_recording(list: This) {
    if PENDING_ANY.load(Relaxed) {
        let mut pending = held(&PENDING);
        let before = pending.len();
        discard_pending(&mut pending, list as usize);
        if pending.len() < before {
            UNSUBMITTED.fetch_add(1, Relaxed);
        }
        PENDING_ANY.store(!pending.is_empty(), Relaxed);
    }
}

fn record_pending<T>(pending: &mut Vec<(usize, Option<T>)>, key: usize, inputs: Option<T>) {
    // One entry per live recording, removed at submit, list reset or drop.
    // The copy pool limits the GPU resources. Misses still need their list
    // identity, since other recordings can be submitted first or abandoned.
    discard_pending(pending, key);
    pending.push((key, inputs));
}

/// The title submits `lists`, in this order, on the thread that presents:
/// on the card's queue now, or held by their queue and run by the next
/// present at the latest (`crate::queue::release_held`).
pub(crate) fn submitted(lists: &[This]) {
    if !PENDING_ANY.load(Relaxed) {
        return;
    }
    let mut pending = held(&PENDING);
    submit_pending(&mut pending, lists, |mut inputs| {
        let mut submitted = held(&SUBMITTED);
        // A dispatch no present took: its reset still counts.
        carry_reset(submitted.as_mut(), &mut inputs, |i| &mut i.reset);
        *submitted = Some(inputs);
    });
    PENDING_ANY.store(!pending.is_empty(), Relaxed);
}

fn submit_pending<T>(pending: &mut Vec<(usize, Option<T>)>, lists: &[This], mut submit: impl FnMut(Option<T>)) {
    for &list in lists {
        if let Some(i) = pending.iter().position(|(k, _)| *k == list as usize) {
            submit(pending.remove(i).1);
        }
    }
}

/// What XeSS frame generation ([`crate::xefg`]) takes of the frame the title presents next.
pub(crate) struct XefgInputs {
    pub(crate) depth: ID3D12Resource,
    pub(crate) vectors: ID3D12Resource,
    pub(crate) vectors_size: [u32; 2],
    pub(crate) vectors_scale: [f32; 2],
    pub(crate) jitter: [f32; 2],
    pub(crate) reset: bool,
    pub(crate) depth_inverted: bool,
    pub(crate) vectors_jittered: bool,
    pub(crate) vectors_at_output: bool,
    pub(crate) camera: Option<([[f32; 4]; 4], [[f32; 4]; 4])>,
}

/// What neural rendering ([`crate::dlss::nr`]) reads of the frame the title
/// presents next.
pub(crate) struct NrInputs {
    pub(crate) depth: ID3D12Resource,
    pub(crate) vectors: ID3D12Resource,
    /// The part of the depth texture the frame uses.
    pub(crate) render: [u32; 2],
    /// The part of the motion vector texture the frame uses.
    pub(crate) vectors_size: [u32; 2],
    pub(crate) vectors_scale: [f32; 2],
    pub(crate) reset: bool,
    pub(crate) depth_inverted: bool,
    /// Which dispatch they are of ([`Inputs::serial`]).
    pub(crate) serial: u64,
    /// The share of the copies: kept until the list that names them has
    /// run, or the pool writes them again.
    pub(crate) hold: Box<dyn std::any::Any + Send>,
}

/// The inputs of the last frame submitted, for neural rendering, which
/// runs at the present before any generator or Frame Warp: left where they
/// are, for the generator or warp that takes them at the same present, and
/// taken where none will (so a reset no present took is not counted
/// twice). Our copies rest in [`INPUT_REST`] between lists.
pub(crate) fn peek_for_nr(epoch: u64) -> Option<NrInputs> {
    let taken_later = crate::xefg::presents()
        || wanted().1 != 0
        || generated_each() != 0
        || crate::framewarp::active();
    // Pin the pool slot before releasing SUBMITTED. COM AddRef and the
    // list's lifetime allocation can then run outside the submission lock.
    let (copies, render, vectors_size, vectors_scale, reset, depth_inverted, serial) =
        read_nr(&mut held(&SUBMITTED), taken_later, |i| {
            (i.nr_epoch == epoch).then(|| (
                i.copies.clone(), i.render, i.vectors_size, i.vectors_scale, i.reset, i.depth_inverted, i.serial,
            ))
        })?;
    Some(NrInputs {
        depth: copies.depth.clone(),
        vectors: copies.vectors.clone(),
        render,
        vectors_size,
        vectors_scale,
        reset,
        depth_inverted,
        serial,
        hold: Box::new(copies),
    })
}

// Preserve both the input and an explicit miss for a later consumer.
// In particular take_submitted must still notify Frame Warp on a miss.
fn read_nr<T, R>(submitted: &mut Option<Option<T>>, shared: bool, read: impl FnOnce(&T) -> Option<R>) -> Option<R> {
    let result = submitted.as_ref().and_then(Option::as_ref).and_then(read);
    if !shared {
        *submitted = None;
    }
    result
}

pub(crate) fn release_nr_inputs() {
    TRIM.store(true, Release);
    clean_idle_inputs();
}

/// The inputs of the last frame submitted, taken. Our copies rest in [`INPUT_REST`] between lists.
pub(crate) fn take_for_xefg() -> Option<XefgInputs> {
    let i = take_submitted()?;
    let camera = i
        .camera
        .as_ref()
        .and_then(|c| View::of(c, &i))
        .map(|v| (single(&v.from_world), single(&v.to_clip)));
    Some(XefgInputs {
        depth: i.copies.depth.clone(),
        vectors: i.copies.vectors.clone(),
        vectors_size: i.vectors_size,
        vectors_scale: i.vectors_scale,
        jitter: i.jitter,
        reset: i.reset,
        depth_inverted: i.depth_inverted,
        vectors_jittered: i.vectors_jittered,
        vectors_at_output: i.vectors_at_output,
        camera,
    })
}

/// Takes the submitted upscaler depth + camera inputs for Reflex 2 Frame Warp
/// when frame generation is not consuming them.
pub(crate) fn take_for_framewarp() -> Option<crate::framewarp::WarpFrameInputs> {
    let i = crate::framewarp::direct_inputs(DIRECT_UI_PLANE.replace(false), take_submitted())?;
    let view = i.camera.as_ref().and_then(|c| View::of(c, &i))?;
    Some(crate::framewarp::WarpFrameInputs {
        depth: i.copies.depth.clone(),
        depth_size: i.render,
        depth_inverted: i.depth_inverted,
        reset: i.reset,
        view,
        consumed: i.consumed,
    })
}

/// Warped HUDless texture produced inside `streamline_frame` when Frame Warp is
/// active alongside DLSS FG / MFG-Unlocker, consumed immediately by `host::present`
/// so Streamline's `HUDLessColor` tag and the swapchain backbuffer stay identical.
static SL_WARPED: Mutex<Option<ID3D12Resource>> = Mutex::new(None);

pub(crate) fn take_streamline_warped() -> Option<ID3D12Resource> {
    held(&SL_WARPED).take()
}

/// The state our input copies rest in between lists.
pub(crate) const XEFG_INPUT_STATE: D3D12_RESOURCE_STATES = INPUT_REST;

type M4 = [[f64; 4]; 4];

fn mul(a: &M4, b: &M4) -> M4 {
    let mut out = [[0.0; 4]; 4];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

fn single(m: &M4) -> [[f32; 4]; 4] {
    m.map(|row| row.map(|v| v as f32))
}

/// A camera as the feature wants it. Vectors are rows and a matrix stands
/// to their right, as in the title: translation in the fourth row.
#[derive(Clone, Copy)]
pub(crate) struct View {
    /// Camera space to the world, and back.
    pub(crate) to_world: M4,
    pub(crate) from_world: M4,
    /// Camera space to clip space without jitter, and back.
    pub(crate) to_clip: M4,
    pub(crate) from_clip: M4,
    pub(crate) near: f32,
    pub(crate) far: f32,
    /// Radians.
    pub(crate) fov: f32,
    pub(crate) aspect: f32,
}

impl View {
    /// From the title's camera, if it is one: finite, its axes of length
    /// one and at right angles, and its projection the one the dispatch
    /// names.
    fn of(camera: &Camera, inputs: &Inputs) -> Option<View> {
        let m = camera.matrix;
        let axis = |i: usize| [f64::from(m[i][0]), f64::from(m[i][1]), f64::from(m[i][2])];
        let (right, up, back, at) = (axis(0), axis(1), axis(2), axis(3));
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let all = [right, up, back, at];
        if !all.iter().flatten().all(|v| v.is_finite()) {
            return None;
        }
        let unit = |a: [f64; 3]| (dot(a, a) - 1.0).abs() < 0.02;
        let square = |a: [f64; 3], b: [f64; 3]| dot(a, b).abs() < 0.02;
        if !(unit(right) && unit(up) && unit(back) && square(right, up) && square(up, back) && square(back, right)) {
            return None;
        }
        // Whichever way round the record has them (the title swaps the
        // dispatch's two when its depth is inverted).
        let (near, far) = (f64::from(camera.near.min(camera.far)), f64::from(camera.near.max(camera.far)));
        let fov = f64::from(camera.fov_degrees).to_radians();
        let aspect = f64::from(camera.aspect);
        if !(near > 0.0 && far > near && far.is_finite() && fov > 0.01 && fov < 3.1 && aspect > 0.1 && aspect < 10.0) {
            return None;
        }
        // The dispatch's planes and field of view come from this record.
        let (least, most) = (f64::from(inputs.planes[0].min(inputs.planes[1])), f64::from(inputs.planes[0].max(inputs.planes[1])));
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-3 * a.abs().max(b.abs());
        if !(close(near, least) && close(far, most) && close(fov, f64::from(inputs.fov))) {
            return None;
        }
        let to_world = [
            [right[0], right[1], right[2], 0.0],
            [up[0], up[1], up[2], 0.0],
            [back[0], back[1], back[2], 0.0],
            [at[0], at[1], at[2], 1.0],
        ];
        // The inverse of a rotation and a translation.
        let from_world = [
            [right[0], up[0], back[0], 0.0],
            [right[1], up[1], back[1], 0.0],
            [right[2], up[2], back[2], 0.0],
            [-dot(at, right), -dot(at, up), -dot(at, back), 1.0],
        ];
        // The camera looks down its negative third axis; depth runs from 0
        // at the near plane to 1 at the far one, or the other way round.
        let (sx, sy) = (1.0 / ((fov / 2.0).tan() * aspect), 1.0 / (fov / 2.0).tan());
        let (a, b) = if inputs.depth_inverted {
            (near / (far - near), near * far / (far - near))
        } else {
            (far / (near - far), near * far / (near - far))
        };
        let to_clip = [[sx, 0.0, 0.0, 0.0], [0.0, sy, 0.0, 0.0], [0.0, 0.0, a, -1.0], [0.0, 0.0, b, 0.0]];
        let from_clip = [[1.0 / sx, 0.0, 0.0, 0.0], [0.0, 1.0 / sy, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0 / b], [0.0, 0.0, -1.0, a / b]];
        Some(View { to_world, from_world, to_clip, from_clip, near: near as f32, far: far as f32, fov: fov as f32, aspect: aspect as f32 })
    }

    /// This camera's clip space to `other`'s.
    pub(crate) fn clip_to_clip_of(&self, other: &View) -> M4 {
        mul(&mul(&mul(&self.from_clip, &self.to_world), &other.from_world), &other.to_clip)
    }

    // On a reset both transforms must use the current camera, even if a
    // previous present left a view behind (vaststudios #672, e52c97c1).
    fn set_history(&self, constants: &mut crate::streamline::Constants, earlier: Option<&View>, reset: bool) -> bool {
        let previous = earlier.filter(|_| !reset);
        let before = previous.unwrap_or(self);
        constants.clip_to_prev_clip = single(&self.clip_to_clip_of(before));
        constants.prev_clip_to_clip = single(&before.clip_to_clip_of(self));
        constants.reset = u8::from(previous.is_none());
        previous.is_none()
    }

    /// The camera in the world: its right, up and forward axes and its
    /// position.
    fn axes(&self) -> [[f32; 3]; 4] {
        let row = |i: usize, sign: f64| [0, 1, 2].map(|j| (self.to_world[i][j] * sign) as f32);
        [row(0, 1.0), row(1, 1.0), row(2, -1.0), row(3, 1.0)]
    }
}

/// A list of ours and its allocator, and our fence's value behind its
/// last run.
struct OwnList {
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    sent: u64,
}

/// The pictures of ours a frame goes through: the title's own, kept until
/// it is shown, and the generated ones; and our copies of the planes the
/// title lays over its picture, each with the format it is read in.
struct Pictures {
    kept: ID3D12Resource,
    generated: Vec<ID3D12Resource>,
    over: Vec<(ID3D12Resource, DXGI_FORMAT)>,
    made_for: (u32, u32, i32),
    /// Width, height and format of each of the title's planes over it.
    over_for: Vec<(u64, u32, i32)>,
}

/// What FSR's context is made for: one is made again when any of it
/// changes.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Made {
    /// The pictures' width, height and format.
    picture: (u32, u32, i32),
    render: [u32; 2],
    /// FSR's creation flags ([`crate::fsrfg::flags`]).
    flags: u32,
}

/// FSR's context, AMD's runtime's, and what it was made for.
struct Feature {
    context: crate::fsrfg::Context,
    made_for: Made,
}

/// One of our pictures to show.
#[derive(Clone, Copy, PartialEq)]
enum Shown {
    Generated(usize),
    Kept,
}

// As in dlss/nr.rs, a removed device completes no work, even at sent zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Finished(u64);

fn completion(value: u64) -> Option<Finished> {
    (value != u64::MAX).then_some(Finished(value))
}

fn next_signal(sent: u64) -> Option<u64> {
    sent.checked_add(1).filter(|&n| n != u64::MAX)
}

fn retire_completed<T>(holds: &mut Vec<(u64, T)>, finished: Finished) {
    holds.retain(|(target, _)| *target > finished.0);
}

#[derive(Debug, PartialEq, Eq)]
enum ResizeError {
    Removed(usize),
    TimedOut([u64; 2]),
}

// Sample time before observing both owners so the boundary always gets a final poll.
fn preflight(
    sent: [u64; 2],
    deadline: Instant,
    mut now: impl FnMut() -> Instant,
    mut observe: impl FnMut() -> [u64; 2],
    mut sleep: impl FnMut(Duration),
) -> Result<[Finished; 2], ResizeError> {
    loop {
        let at = now();
        let values = observe();
        let done = [
            completion(values[0]).ok_or(ResizeError::Removed(0))?,
            completion(values[1]).ok_or(ResizeError::Removed(1))?,
        ];
        if done[0].0 >= sent[0] && done[1].0 >= sent[1] {
            return Ok(done);
        }
        if at >= deadline {
            return Err(ResizeError::TimedOut(values));
        }
        sleep((deadline - at).min(Duration::from_micros(200)));
    }
}

/// 75/25 EMA of the title's frame interval (`(previous * 3 + step) / 4`):
/// one long frame moves the generated frame's place a quarter of its
/// excess, not half (larp-more-better v0.6.3, GPL-3.0-or-later, after AMER
/// v5.2.3).
fn smooth_interval(previous: Duration, step: Duration) -> Duration {
    (previous * 3 + step) / 4
}

#[derive(Default)]
struct Cadence {
    arrival: Option<Instant>,
    interval: Option<Duration>,
    kept: Option<Instant>,
    paired: bool,
}

impl Cadence {
    fn arrive(&mut self, now: Instant, focused: bool) -> Option<Duration> {
        if !focused {
            *self = Self::default();
            return None;
        }
        let step = now.saturating_duration_since(self.arrival.replace(now)?);
        if step > Duration::from_millis(100) {
            *self = Self { arrival: Some(now), ..Self::default() };
            return None;
        }
        let sample = step.max(Duration::from_millis(4));
        self.interval = Some(self.interval.map_or(sample, |prev| smooth_interval(prev, sample)));
        Some(step)
    }

    fn permit(&self, now: Instant, caught_up: bool) -> bool {
        let Some(interval) = self.interval else { return false };
        if caught_up { return false; }
        let Some(kept) = self.kept else { return true };
        let elapsed = now.saturating_duration_since(kept);
        let tolerance = interval / 4;
        // A real-only recovery breaks the pair. Its next arrival may be a
        // full interval later, so only enforce the lower bound in that case.
        elapsed >= tolerance && (!self.paired || elapsed <= interval - tolerance)
    }

    fn earliest_real(&self) -> Option<Instant> {
        self.kept?.checked_add(self.interval? / 4)
    }
}

#[derive(Clone, Copy, Debug)]
enum Show {
    NotSubmitted,
    Called { entered: Instant, returned: Instant, hr: i32 },
}

impl Show {
    fn due(self, interval: Duration) -> Option<Instant> {
        match self {
            Self::Called { entered, hr: 0, .. } => entered.checked_add(interval / 2),
            _ => None,
        }
    }
}

fn focused_window(swap_chain: &IDXGISwapChain3) -> bool {
    // SAFETY: query the live chain and compare window handles without taking focus.
    unsafe {
        swap_chain.GetHwnd().ok().is_none_or(|hwnd| {
            let fg = windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow();
            fg.0.is_null() || fg == hwnd
        })
    }
}

/// Everything the presenting side has, under one lock: the thread that
/// presents the title's frames and [`pacer`] take turns.
struct Presenting {
    owner: Generator,
    swap_chain: IDXGISwapChain3,
    /// The size and format of the swap chain's buffers.
    window: ([u32; 2], DXGI_FORMAT),
    fence: ID3D12Fence,
    /// The value last signalled behind a list of ours.
    sent: u64,
    lists: Vec<OwnList>,
    pictures: Option<Arc<Pictures>>,
    feature: Option<Arc<Feature>>,
    /// What a feature that could not be made was asked for: not asked again.
    refused: Option<Made>,
    warp_field: Option<crate::framewarp::field::Field>,
    field_refused: bool,
    stretched: Option<(ID3D12Resource, [u32; 2], i32)>,
    /// How much the interface covers of each pixel ([`sl_cover`]).
    cover: Option<(ID3D12Resource, [u32; 2], i32)>,
    /// Things lists of ours name, each until our fence passes its value.
    retiring: Vec<(u64, Box<dyn std::any::Any + Send>)>,
    /// FSR 2x queues exactly one real picture per successful generated call.
    waiting: Option<Instant>,
    cadence: Cadence,
    /// Dedicated `COMPUTE` queue runner for FSR generation (`LARP_FG_QUEUE=1|high`).
    beside: Option<crate::fgqueue::Runner>,
    /// Fence point on `beside` that `GRAPHICS` must wait behind before reading
    /// the generated frame or reusing shared textures.
    beside_wait: Option<crate::fgqueue::Ready>,
    /// The last frame's camera, if the frame before this one was generated to.
    earlier: Option<View>,
    /// The next evaluation starts anew: the frame before it was not given
    /// to the feature.
    anew: bool,
    failures: u32,
    kept_failures: u32,
}

// SAFETY: host objects that are free-threaded (a swap chain, a fence, lists
// used by whoever holds the lock) and plain values.
unsafe impl Send for Presenting {}

static PRESENTING: Mutex<Option<Presenting>> = Mutex::new(None);

/// Told when [`Presenting::waiting`] gains a picture.
static WAITING: Condvar = Condvar::new();

impl Presenting {
    fn new(owner: Generator, host: &Host, swap_chain: &IDXGISwapChain3, window: ([u32; 2], DXGI_FORMAT)) -> Option<Presenting> {
        // SAFETY: plain object creation.
        let fence = unsafe { host.device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE) }.ok()?;
        let beside = (owner == Generator::Fsr).then(|| crate::fgqueue::generation(&host.device)).flatten();
        Some(Presenting {
            owner,
            swap_chain: swap_chain.clone(),
            window,
            fence,
            sent: 0,
            lists: Vec::new(),
            pictures: None,
            feature: None,
            refused: None,
            warp_field: None,
            field_refused: false,
            stretched: None,
            cover: None,
            retiring: Vec::new(),
            waiting: None,
            cadence: Cadence::default(),
            beside,
            beside_wait: None,
            earlier: None,
            anew: true,
            failures: 0,
            kept_failures: 0,
        })
    }

    /// The state our pictures rest in between lists (`COMMON` when crossing
    /// between `GRAPHICS` and the dedicated `COMPUTE` queue).
    fn rest(&self) -> D3D12_RESOURCE_STATES {
        if self.beside.is_some() { D3D12_RESOURCE_STATE_COMMON } else { PICTURE_REST }
    }

    fn observe(&self) -> u64 {
        // SAFETY: a live fence belonging to this owner.
        unsafe { self.fence.GetCompletedValue() }
    }

    fn reap(&mut self) -> Finished {
        let value = self.observe();
        let Some(done) = completion(value) else {
            // COORDINATOR (VODKA #3716): switch to crate::host::fail_hr(DXGI_ERROR_DEVICE_REMOVED, ..) once host.rs has it (DRED reason).
            crate::host::fail(format_args!("{:?} reap: device removed, sent {}, observed {value}", self.owner, self.sent));
        };
        if self.owner == Generator::Dlss {
            crate::framewarp::finish_private(&self.fence, done.0);
        }
        retire_completed(&mut self.retiring, done);
        done
    }

    // Streamline may still read the HUD-less picture for the last present
    // ([`tags_last`]), which our own fence does not tell.
    fn release_images(&mut self) {
        if let Some(pictures) = self.pictures.take() {
            crate::host::retire(pictures);
        }
        self.warp_field = None;
        retire_stretched(&mut self.stretched, crate::host::retire);
        if self.cover.is_some() {
            retire_stretched(&mut self.cover, crate::host::retire);
            crate::streamline::no_cover();
        }
    }

    fn resize_ready(&mut self, done: Finished) {
        retire_completed(&mut self.retiring, done);
        if self.waiting.take().is_some() {
            CANCELED.fetch_add(1, Relaxed);
        }
        self.beside_wait = None;
        if let Some(runner) = self.beside.as_mut() {
            match runner.wait_until(Instant::now() + Duration::from_secs(2)) {
                crate::fgqueue::WaitStatus::Complete => {}
                crate::fgqueue::WaitStatus::Removed => crate::host::fail(format_args!(
                    "FSR compute queue resize: device removed, sent {}",
                    runner.sent()
                )),
                crate::fgqueue::WaitStatus::TimedOut => crate::host::fail(format_args!(
                    "FSR compute queue resize timed out after 2 s, sent {}, observed {}",
                    runner.sent(),
                    runner.observe()
                )),
            }
        }
        self.reset_cadence();
        self.release_images();
        self.field_refused = false;
        self.feature = None;
        self.refused = None;
    }

    /// Records with `record` into a list of ours whose last run has
    /// finished (a new one if none has), runs it on the graphics queue and
    /// signals our fence behind it. False if there was no list or it did
    /// not run. Pass the completion from this owner's reap under the same
    /// lock. A submission number alone is never proof of completion.
    fn run_if(
        &mut self,
        host: &Host,
        finished: Finished,
        record: impl FnOnce(&ID3D12GraphicsCommandList),
        submit: impl FnOnce(&Cadence) -> bool,
    ) -> bool {
        let index = match self.lists.iter().position(|l| l.sent <= finished.0) {
            Some(i) => i,
            None => {
                // SAFETY: plain object creation.
                let made = unsafe {
                    (|| -> windows::core::Result<OwnList> {
                        let allocator: ID3D12CommandAllocator = host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
                        let list: ID3D12GraphicsCommandList =
                            host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)?;
                        list.Close()?;
                        Ok(OwnList { allocator, list, sent: 0 })
                    })()
                };
                match made {
                    Ok(list) => {
                        self.lists.push(list);
                        self.lists.len() - 1
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "frame generation: no host list");
                        return false;
                    }
                }
            }
        };
        let own = &mut self.lists[index];
        // SAFETY: the list's last run has finished and `record` records into an open list.
        let recorded = unsafe {
            (|| -> windows::core::Result<()> {
                own.allocator.Reset()?;
                own.list.Reset(&own.allocator, None)?;
                record(&own.list);
                own.list.Close()
            })()
        };
        if let Err(error) = recorded {
            tracing::warn!(%error, "frame generation: a list of ours did not record");
            return false;
        }
        // Recording the back-buffer copy may itself have missed the spacing window.
        if !submit(&self.cadence) {
            return false;
        }
        // The queue may have accepted the list before signaling failed.
        // Its resources cannot be reclaimed without a completion fence.
        let Some(next) = next_signal(self.sent) else {
            crate::host::fail(format_args!("{:?} signal exhausted at {}", self.owner, self.sent));
        };
        if let Err(error) = host.run_own(&own.list, &self.fence, next) {
            // COORDINATOR (VODKA #3716): switch to crate::host::fail_hr(error.code(), ..) once host.rs has it.
            crate::host::fail(format_args!("frame generation: a submitted list could not be tracked ({error})"));
        }
        self.sent = next;
        own.sent = self.sent;
        true
    }

    /// Keeps `thing` until the list of ours run last has finished.
    fn retire(&mut self, thing: Box<dyn std::any::Any + Send>) {
        self.retiring.push((self.sent, thing));
    }

    /// Shows one of our pictures: put into the swap chain's buffer on a
    /// list of ours, with the planes over it, then presented.
    fn show(&mut self, host: &Host, shown: Shown) -> Show {
        let Some(pictures) = self.pictures.clone() else { return Show::NotSubmitted };
        if let Some(ready) = self.beside_wait.take()
            && let Err(error) = host.graphics_wait_behind(&ready.fence, ready.value)
        {
            tracing::warn!(%error, "FSR compute queue: graphics queue could not wait behind generation");
            return Show::NotSubmitted;
        }
        let source = match shown {
            Shown::Kept => &pictures.kept,
            Shown::Generated(i) => &pictures.generated[i],
        };
        let rest = self.rest();
        // SAFETY: our swap chain.
        let back = unsafe {
            let index = self.swap_chain.GetCurrentBackBufferIndex();
            self.swap_chain.GetBuffer::<ID3D12Resource>(index)
        };
        let Ok(back) = back else { return Show::NotSubmitted };
        let (size, format) = self.window;
        // Copied where it has the window's size, drawn stretched where not.
        let whole = [pictures.made_for.0, pictures.made_for.1] == size;
        let scene = (whole && pictures.over.len() == 1).then_some(source);
        // The layer's panel over the picture, if one shows: its buffer.
        let mut panel = None;
        let finished = self.reap();
        let ran = self.run_if(host, finished, |list| {
            let mut state = D3D12_RESOURCE_STATE_PRESENT;
            let to = |state: &mut D3D12_RESOURCE_STATES, next: D3D12_RESOURCE_STATES| {
                if *state != next {
                    // SAFETY: an open list of ours and the swap chain's
                    // current buffer, in the state the list left it in.
                    unsafe { list.ResourceBarrier(&[transition(&back, *state, next)]) };
                    *state = next;
                }
            };
            // SAFETY: an open list of ours, the swap chain's current buffer
            // and textures of ours in their states of rest.
            unsafe {
                if rest != PICTURE_REST {
                    list.ResourceBarrier(&[transition(source, rest, PICTURE_REST)]);
                }
                if whole {
                    to(&mut state, D3D12_RESOURCE_STATE_COPY_DEST);
                    list.CopyResource(&back, source);
                }
                if !whole || !pictures.over.is_empty() {
                    to(&mut state, D3D12_RESOURCE_STATE_RENDER_TARGET);
                    if !whole {
                        crate::planes::record(host, list, &back, size, format, source, DXGI_FORMAT(pictures.made_for.2), false, None);
                    }
                    for (plane, viewed) in &pictures.over {
                        crate::planes::record(host, list, &back, size, format, plane, *viewed, true, scene);
                    }
                }
                if crate::overlay::shown() {
                    to(&mut state, D3D12_RESOURCE_STATE_COPY_DEST);
                    panel = crate::overlay::record(host, list, &back, format, size[0], size[1]);
                }
                if rest != PICTURE_REST {
                    list.ResourceBarrier(&[transition(source, PICTURE_REST, rest)]);
                }
                to(&mut state, D3D12_RESOURCE_STATE_PRESENT);
            }
        }, |cadence| shown == Shown::Kept || cadence.permit(Instant::now(), false));
        if let Some(panel) = panel {
            // Until that list has run (or at once, if it did not).
            self.retire(Box::new(panel));
        }
        if !ran {
            crate::overlay::unsubmitted();
            return Show::NotSubmitted;
        }
        let _zone = larp_tracy::zone!("frame generation: swap chain Present");
        crate::antilag::frame_type(matches!(shown, Shown::Generated(_)));
        let (sync_interval, flags) = crate::host::present_params();
        let entered = Instant::now();
        // SAFETY: the submitted list fills the current buffer of this swap chain.
        let hr = unsafe { self.swap_chain.Present(sync_interval, flags) };
        let returned = Instant::now();
        crate::host::presented(hr);
        ATTEMPTS.fetch_add(1, Relaxed);
        if hr.0 == 0 && matches!(shown, Shown::Generated(_)) {
            GENERATED_PRESENTED.fetch_add(1, Relaxed);
        }
        match hr.0 {
            0 => &PRESENTED,
            n if n > 0 => &STATUS,
            _ => &ERRORS,
        }.fetch_add(1, Relaxed);
        tracing::trace!(?entered, ?returned, kept = shown == Shown::Kept, hr = hr.0, "FSR Present");
        Show::Called { entered, returned, hr: hr.0 }
    }

    fn cut(&mut self) {
        self.earlier = None;
        self.anew = true;
    }

    fn reset_cadence(&mut self) {
        self.cut();
        self.cadence = Cadence::default();
        self.kept_failures = 0;
    }

    fn real_only(&mut self, host: &Host, reason: &'static str) -> bool {
        tracing::trace!(reason, "FSR real frame only");
        self.cut();
        if let Some(at) = self.cadence.earliest_real() {
            wait_for_picture(at);
        }
        self.kept(host, false)
    }

    fn kept(&mut self, host: &Host, paired: bool) -> bool {
        match deliver_kept(paired, || self.show(host, Shown::Kept)) {
            Show::Called { entered, hr, .. } => {
                self.cadence.kept = Some(entered);
                self.cadence.paired = paired && hr == 0;
                self.kept_failures = if hr < 0 { self.kept_failures.saturating_add(1) } else { 0 };
                if self.kept_failures >= FAILURES_TO_GIVE_UP {
                    give_up(Generator::Fsr, format_args!("repeated real Present failures ({hr})"));
                }
                if hr != 0 {
                    self.cut();
                    UNDELIVERED.fetch_add(1, Relaxed);
                    tracing::warn!(hr, "FSR real Present did not succeed, suppressing replay");
                }
                true
            }
            Show::NotSubmitted => {
                self.cut();
                if paired {
                    UNDELIVERED.fetch_add(1, Relaxed);
                    give_up(Generator::Fsr, format_args!("kept picture undelivered after retry"));
                }
                false
            }
        }
    }

    // Both claimants hold PRESENTING through the deadline and DXGI call.
    fn catch_up(&mut self, host: &Host) -> bool {
        let Some(due) = self.waiting else { return false };
        self.reap();
        self.waiting = None;
        wait_for_picture(due);
        LATE.fetch_add(1, Relaxed);
        tracing::trace!(?due, wake = ?Instant::now(), "FSR kept picture claimed by title");
        self.kept(host, true);
        true
    }

    /// Our pictures for a frame of this size and format, with `count`
    /// generated ones, and our copies for the planes `over` it.
    fn pictures_for(&mut self, size: [u32; 2], format: DXGI_FORMAT, count: usize, over: &[Over]) -> Option<Arc<Pictures>> {
        let key = (size[0], size[1], format.0);
        let (over_descs, over_for): (Vec<_>, Vec<_>) = over.iter().map(|plane| describe(&plane.0.texture)).unzip();
        if let Some(p) =
            self.pictures.as_ref().filter(|p| p.made_for == key && p.generated.len() == count && p.over_for == over_for)
        {
            return Some(p.clone());
        }
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(size[0]),
            Height: size[1],
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let streamline = self.owner == Generator::Dlss;
        let rest = self.rest();
        let kept = texture(&desc, if streamline { HUDLESS_REST } else { rest })?;
        let generated = (0..count).map(|_| texture(&desc, rest)).collect::<Option<Vec<_>>>()?;
        // As the title's, less what only its own use needs: a copy is
        // written by copies and read by the draw.
        let over = over_descs
            .into_iter()
            .zip(over)
            .map(|(mut desc, plane)| {
                desc.Alignment = 0;
                desc.Flags = D3D12_RESOURCE_FLAG_NONE;
                Some((texture(&desc, OVER_REST)?, plane.1))
            })
            .collect::<Option<Vec<_>>>()?;
        let made = Arc::new(Pictures { kept, generated, over, made_for: key, over_for });
        match self.pictures.replace(made.clone()) {
            // (As in `release_images`.)
            Some(old) if streamline => crate::host::retire(old),
            Some(old) => self.retire(Box::new(old)),
            None => {}
        }
        Some(made)
    }
}

/// Makes FSR's context for `made`.
fn make_feature(made: Made) -> Option<Feature> {
    let _zone = larp_tracy::zone!("frame generation: make the feature");
    let (picture, render) = (made.picture, made.render);
    // (What the context takes of the card is in no pool of the account:
    // the system's figures around its making say it.)
    let memory = |when| {
        if let Some(host) = crate::host::host() {
            host.log_video_memory(when);
        }
    };
    memory("right before the frame generation feature is made");
    let context = crate::fsrfg::Context::make([picture.0, picture.1], DXGI_FORMAT(picture.2), render, made.flags);
    memory("right after the frame generation feature is made");
    let context = match context {
        Ok(context) => context,
        Err(why) => {
            tracing::error!(
                picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
                render = format_args!("{}x{}", render[0], render[1]),
                flags = format_args!("{:#x}", made.flags),
                "FSR frame generation: {why}; the title's frames are presented as they are"
            );
            return None;
        }
    };
    FEATURES.fetch_add(1, Relaxed);
    *held(&FSR_RUNS) = Some(context.provider.clone());
    tracing::info!(
        picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
        render = format_args!("{}x{}", render[0], render[1]),
        flags = format_args!("{:#x}", made.flags),
        version = %context.provider,
        card_memory_mb = context.memory / (1 << 20),
        "FSR frame generation: context made"
    );
    Some(Feature { context, made_for: made })
}

/// A plane the title lays over its picture (a title texture's host copy)
/// and the format it is read in.
pub(crate) type Over<'a> = (&'a crate::resource::HostTexture, DXGI_FORMAT);

/// `generator` goes off at the title's next present ([`switch`]) and stays
/// off: what failed would fail again.
fn give_up(generator: Generator, why: std::fmt::Arguments) {
    if GAVE_UP[generator.index()].set(why.to_string()).is_ok() {
        let after = if ASKED_GENERATOR.load(Relaxed) == 0 {
            "the other generator takes over where it can"
        } else {
            "the title's frames are presented as they are"
        };
        tracing::error!("{} frame generation is off for the rest of the run: {why}; {after}", generator.name());
    }
}

/// No swap chain could be made through Streamline.
pub(crate) fn no_swap_chain() {
    give_up(Generator::Dlss, format_args!("no swap chain could be made through Streamline"));
}

fn keep_inputs(boundary: bool, active: u32, shared: bool, requested: u32) -> bool {
    active != 0 || shared || (!boundary && requested != 0)
}

// A generator boundary invalidates unshared history even when another
// generator is requested. Idle cleanup must also respect a pending start.
fn invalidate_inputs(boundary: bool) {
    let mut pending = held(&PENDING);
    if keep_inputs(boundary, generated_each(), shared_inputs(), wanted().1) {
        return;
    }
    if !CAPTURE_DIRTY.swap(false, Acquire) && !boundary {
        return;
    }
    INPUT_EPOCH.fetch_add(1, Release);
    let old = std::mem::take(&mut *pending);
    PENDING_ANY.store(false, Relaxed);
    let submitted = held(&SUBMITTED).take();
    crate::framewarp::clear_view();
    TRIM.store(true, Release);
    drop(pending);
    drop((old, submitted));
}

fn trim_copies<T>(pool: &Mutex<Vec<Arc<T>>>, retry: &AtomicBool, idle: impl FnOnce() -> bool) {
    let mut pool = match pool.try_lock() {
        Ok(pool) => pool,
        Err(std::sync::TryLockError::WouldBlock) => return,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
    };
    if !idle() {
        return;
    }
    let detached: smallvec::SmallVec<[Arc<T>; COPY_SLOTS]> =
        pool.extract_if(.., |pair| Arc::strong_count(pair) == 1).collect();
    retry.store(!pool.is_empty(), Release);
    drop(pool);
    drop(detached);
}

/// Idle copy pairs of the current shape kept beside the ones in use while
/// frame generation runs and the card is short of memory: enough for a
/// frame or two more in flight without making a pair at a present.
const KEEP_IDLE_COPIES: usize = 3;

/// Which idle slots of a running pool go (`slots`: idle, shape). Idle
/// pairs of another shape than the ones in use go always (a resolution
/// change or a scene that rolled the render size back: they are only ever
/// replaced one by one otherwise); with `pressure`, idle pairs past
/// [`KEEP_IDLE_COPIES`] go too, as [`clean_idle_inputs`] lets all go once
/// generation stops. Pairs in use are never named.
fn surplus_copies<K: PartialEq>(slots: &[(bool, K)], pressure: bool) -> smallvec::SmallVec<[usize; COPY_SLOTS]> {
    let current = slots.iter().find(|(idle, _)| !idle).map(|(_, shape)| shape);
    let mut kept = 0;
    let mut surplus = smallvec::SmallVec::new();
    for (index, (idle, shape)) in slots.iter().enumerate() {
        if !idle {
            continue;
        }
        if current.is_some_and(|c| c != shape) || (pressure && kept >= KEEP_IDLE_COPIES) {
            surplus.push(index);
        } else {
            kept += 1;
        }
    }
    surplus
}

/// While frame generation (or a shared reader) runs: lets the copy pool's
/// surplus idle pairs go ([`surplus_copies`]), pressure from the card
/// memory's recovery. Never waits for the pool; a slot taken under its lock
/// is no longer idle, so nothing a list or present holds is released.
fn trim_running_copies() {
    let pressure = crate::cardmem::recovering();
    let detached = {
        let mut pool = match COPIES.try_lock() {
            Ok(pool) => pool,
            Err(std::sync::TryLockError::WouldBlock) => return,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        };
        let slots: smallvec::SmallVec<[_; COPY_SLOTS]> =
            pool.iter().map(|pair| (Arc::strong_count(pair) == 1, pair.made_for)).collect();
        let surplus = surplus_copies(&slots, pressure);
        if surplus.is_empty() {
            return;
        }
        // From the back, so the indices left stay valid.
        surplus.iter().rev().map(|&index| pool.swap_remove(index)).collect::<smallvec::SmallVec<[_; COPY_SLOTS]>>()
    };
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::info!(
            released = detached.len(),
            pressure,
            "frame generation: idle input copies of a stale size or past the working set released while running (said once)"
        );
    }
    drop(detached);
}

fn clean_idle_inputs() {
    if generated_each() != 0 || shared_inputs() || wanted().1 != 0 {
        return;
    }
    if CAPTURE_DIRTY.load(Acquire) {
        invalidate_inputs(false);
    }
    if TRIM.load(Acquire) {
        let epoch = INPUT_EPOCH.load(Acquire);
        trim_copies(&COPIES, &TRIM, || {
            INPUT_EPOCH.load(Acquire) == epoch && !wants_inputs() && wanted().1 == 0
        });
    }
}

/// Releases stopped FSR state only after its last submitted list finishes.
fn drop_finished(presenting: &mut Option<Presenting>) {
    if presenting.as_mut().is_some_and(|p| {
        p.reap().0 >= p.sent
            && p.beside.as_mut().is_none_or(|b| b.reap() == crate::fgqueue::WaitStatus::Complete)
    }) {
        *presenting = None;
    }
}

fn wait_for_picture(at: Instant) {
    let remaining = at.saturating_duration_since(Instant::now());
    if !remaining.is_zero() {
        std::thread::sleep(remaining);
    }
}

fn deliver_kept(paired: bool, mut show: impl FnMut() -> Show) -> Show {
    let first = show();
    if paired && matches!(first, Show::NotSubmitted) { show() } else { first }
}

fn start_worker(
    slot: &OnceLock<Result<(), String>>,
    spawn: impl FnOnce() -> Result<(), String>,
) -> Result<(), &str> {
    slot.get_or_init(spawn).as_ref().map(|_| ()).map_err(String::as_str)
}

/// Takes up `wanted`, the generator and count asked for, at this present
/// of the title's where they are not the ones in use (the module's comment
/// says what each change does); the count in use after.
fn switch(
    presenting: &mut Option<Presenting>,
    host: &Host,
    swap_chain: &IDXGISwapChain3,
    window: ([u32; 2], DXGI_FORMAT),
    (generator, wanted): (Generator, u32),
) -> u32 {
    let current = generated_each();
    if wanted == current && (wanted == 0 || running() == Some(generator)) {
        return current;
    }
    if wanted == 0 {
        if let Some(p) = presenting.as_mut() {
            // Show the last frame's own picture before the caller presents this one.
            p.catch_up(host);
        }
        set_generated_each(0);
        RUNNING.store(0, Relaxed);
        invalidate_inputs(true);
        tracing::info!("frame generation: off; the title's frames are presented as they are");
        return 0;
    }
    match presenting {
        Some(p) => {
            p.reset_cadence();
            p.failures = 0;
        }
        None => {
            let Some(made) = Presenting::new(Generator::Fsr, host, swap_chain, window) else {
                give_up(generator, format_args!("no fence"));
                return 0;
            };
            static PACER: OnceLock<Result<(), String>> = OnceLock::new();
            if let Err(reason) = start_worker(&PACER, || {
                let host = crate::host::host().ok_or("no gameplay host")?;
                std::thread::Builder::new().name("larp-frame-pacer".into())
                    .spawn(move || pacer(host)).map(|_| ()).map_err(|e| e.to_string())
            }) {
                give_up(generator, format_args!("pacer startup failed: {reason}"));
                return 0;
            }
            *presenting = Some(made);
        }
    }
    invalidate_inputs(true);
    set_generated_each(wanted);
    RUNNING.store(generator.index() as u32 + 1, Relaxed);
    tracing::info!(
        generated_each = wanted,
        "{} frame generation: on, {wanted} generated to each frame of the title ({}x)",
        generator.name(),
        wanted + 1
    );
    wanted
}

fn selected((generator, count): (Generator, u32)) -> Option<Generator> {
    (count != 0).then_some(generator)
}

/// The title presents `shown` (a title texture's host copy of `size`)
/// with the planes `over` it, in a window of `window`; `format` is the
/// swap chain's, which fits `shown`. True: its picture is shown by us,
/// after the frames generated before it. False: the caller presents it as
/// it always did (`plain`: it has to, the frame is read back at once), and
/// nothing of ours waits to be shown.
pub(crate) fn present(
    host: &Host,
    swap_chain: &IDXGISwapChain3,
    shown: &crate::resource::HostTexture,
    over: &[Over],
    size: [u32; 2],
    window: [u32; 2],
    format: DXGI_FORMAT,
    plain: bool,
) -> bool {
    let arrival = Instant::now();
    DIRECT_UI_PLANE.set(!over.is_empty());
    crate::framewarp::note_plane(!over.is_empty());
    crate::framewarp::finish_direct(host);
    *held(&SL_WARPED) = None;
    if crate::xefg::presents() {
        return false;
    }
    let target = wanted();
    let next = selected(target);
    // Resolve the old owner before starting another. Both inactive sides
    // keep draining even on the selected generator's zero-count route.
    if next != Some(Generator::Dlss) && running() == Some(Generator::Dlss) {
        streamline_off();
    }
    if next != Some(Generator::Fsr) {
        let mut fsr = held(&PRESENTING);
        if running() == Some(Generator::Fsr) {
            switch(&mut fsr, host, swap_chain, (window, format), (Generator::Fsr, 0));
        }
        drop_finished(&mut fsr);
    }
    if next == Some(Generator::Dlss) {
        slfg::release_if_idle(true, false);
    } else {
        let mut side = held(&SL_SIDE);
        let idle = side.as_mut().is_none_or(|p| p.reap().0 >= p.sent);
        // Once the last list is through, all go, dropped without the lock.
        let mut lists = Vec::new();
        if idle && let Some(p) = side.as_mut() {
            p.release_images();
            lists = std::mem::take(&mut p.lists);
        }
        drop(side);
        drop(lists);
        slfg::release_if_idle(false, idle);
    }
    if next.is_none() {
        clean_idle_inputs();
        return false;
    }
    trim_running_copies();
    if target.0 == Generator::Dlss {
        return streamline_frame(host, swap_chain, shown, over, size, window, format, plain, target.1);
    }
    let mut presenting = held(&PRESENTING);
    tracing::trace!(?arrival, acquired = ?Instant::now(), "FSR title presenter lock");
    let _zone = larp_tracy::zone!("frame generation: present");
    let each = switch(&mut presenting, host, swap_chain, (window, format), target);
    if each == 0 {
        return false;
    }
    let generator = target.0;
    if crate::framewarp::active() {
        // FSR FG takes no distortion field, and this path records no warp.
        crate::framewarp::note(crate::framewarp::WarpState::BlockedByFg);
    }
    let Some(p) = presenting.as_mut() else { return false };
    let caught_up = p.catch_up(host);
    let finished = p.reap();
    if GAVE_UP[Generator::Fsr.index()].get().is_some() {
        return false;
    }
    if p.swap_chain != *swap_chain {
        p.swap_chain = swap_chain.clone();
        p.reset_cadence();
    }
    p.window = (window, format);
    TITLE_FRAMES.fetch_add(1, Relaxed);
    let step = p.cadence.arrive(arrival, focused_window(swap_chain));
    let inputs = take_submitted();
    // Why this frame is presented as it is, if it is.
    let aside = |p: &mut Presenting, counter: &AtomicU64| {
        counter.fetch_add(1, Relaxed);
        p.cut();
        if let Some(at) = p.cadence.earliest_real() {
            wait_for_picture(at);
        }
        p.cadence.paired = false;
        false
    };
    if plain {
        return aside(p, &STEPPED_ASIDE);
    }
    let Some(step) = step else {
        tracing::trace!("FSR warm-up or discontinuity, presenting real frame");
        p.cut();
        return false;
    };
    let Some(inputs) = inputs else { return aside(p, &NO_INPUTS) };
    let Some(view) = inputs.camera.as_ref().and_then(|camera| View::of(camera, &inputs)) else {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                camera = ?inputs.camera,
                planes = ?inputs.planes,
                fov = inputs.fov,
                "frame generation: the title's viewport record is not the camera of its upscaler dispatch (no \
                 record, axes not of length one and at right angles, or other planes or field of view); such frames \
                 are presented as they are (said once; counted)"
            );
        }
        return aside(p, &NO_CAMERA);
    };
    {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::debug!(
                camera = ?inputs.camera,
                render = format_args!("{}x{}", inputs.render[0], inputs.render[1]),
                motion_vectors = format_args!("{}x{} scale {} {}", inputs.vectors_size[0], inputs.vectors_size[1], inputs.vectors_scale[0], inputs.vectors_scale[1]),
                jitter = format_args!("{} {}", inputs.jitter[0], inputs.jitter[1]),
                depth_inverted = inputs.depth_inverted,
                picture = format_args!("{}x{} format {}", size[0], size[1], format.0),
                window = format_args!("{}x{}", window[0], window[1]),
                planes_over = over.len(),
                "frame generation: the first frame with inputs"
            );
        }
    }
    let failed = &FAILED[generator.index()];
    let picture = (size[0], size[1], format.0);
    let wanted = Made {
        picture,
        render: inputs.render,
        flags: crate::fsrfg::flags(inputs.depth_inverted, inputs.vectors_jittered, inputs.vectors_at_output, format),
    };
    if p.refused == Some(wanted) {
        return aside(p, failed);
    }
    let Some(pictures) = p.pictures_for(size, format, each as usize, over) else {
        give_up(generator, format_args!("no textures for the generated frames"));
        return aside(p, failed);
    };
    let reset = p.anew || inputs.reset || p.earlier.is_none();
    let mut feature = p.feature.clone().filter(|f| f.made_for == wanted);
    let mut made = None;
    // Why the generation failed, if it did.
    let mut failure: Option<String> = None;
    let swap_chain = p.swap_chain.as_raw();
    let frame_ms = step.as_secs_f32() * 1000.0;
    if let Some(runner) = p.beside.as_mut()
        && runner.reap() == crate::fgqueue::WaitStatus::Removed
    {
        crate::host::fail(format_args!("FSR compute queue reap: device removed, sent {}", runner.sent()));
    }
    if let Some(ready) = p.beside_wait.take() {
        let _ = host.graphics_wait_behind(&ready.fence, ready.value);
    }
    let (rest, beside) = (p.rest(), p.beside.is_some());
    let generate = |list: &ID3D12GraphicsCommandList, context: &crate::fsrfg::Context| {
        // FSR 2x has exactly one generated output.
        let output = &pictures.generated[0];
        let [right, up, forward, position] = view.axes();
        let frame = crate::fsrfg::Frame {
            swap_chain,
            depth: &inputs.copies.depth,
            vectors: &inputs.copies.vectors,
            picture: &pictures.kept,
            output,
            size,
            format,
            render: inputs.render,
            jitter: inputs.jitter,
            vectors_scale: inputs.vectors_scale,
            planes: inputs.planes,
            fov: inputs.fov,
            frame_ms,
            reset,
            position,
            up,
            right,
            forward,
        };
        // SAFETY: an open list of ours and textures of ours in `rest`.
        unsafe {
            list.ResourceBarrier(&[
                transition(&pictures.kept, rest, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE),
                transition(output, rest, D3D12_RESOURCE_STATE_UNORDERED_ACCESS),
            ]);
        }
        let result = context.generate(list, &frame);
        // SAFETY: restore textures to `rest` so either queue may take them next.
        unsafe {
            list.ResourceBarrier(&[
                transition(output, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, rest),
                transition(&pictures.kept, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, rest),
            ]);
        }
        result
    };
    let ran = p.run_if(host, finished, |list| {
        if feature.is_none() {
            made = Some(make_feature(wanted).map(Arc::new));
            feature = made.clone().flatten();
        }
        // SAFETY: an open list of ours; the title's textures, read where
        // the layouts they have hold a copy's read or bracketed to where
        // one does (`crate::barriers::bracket`); our pictures and copies in
        // their states of rest, which they are left in.
        unsafe {
            let (mut read, mut unread) = crate::barriers::bracket(shown, crate::barriers::ACCESS_COPY_SOURCE);
            for plane in over {
                let (there, from) = crate::barriers::bracket(plane.0, crate::barriers::ACCESS_COPY_SOURCE);
                read.extend(there);
                unread.extend(from);
            }
            crate::barriers::record_textures(list, &read);
            list.ResourceBarrier(&[transition(&pictures.kept, rest, D3D12_RESOURCE_STATE_COPY_DEST)]);
            list.CopyResource(&pictures.kept, &shown.texture);
            for ((ours, _), plane) in pictures.over.iter().zip(over) {
                list.ResourceBarrier(&[transition(ours, OVER_REST, D3D12_RESOURCE_STATE_COPY_DEST)]);
                list.CopyResource(ours, &plane.0.texture);
                list.ResourceBarrier(&[transition(ours, D3D12_RESOURCE_STATE_COPY_DEST, OVER_REST)]);
            }
            crate::barriers::record_textures(list, &unread);
            list.ResourceBarrier(&[transition(&pictures.kept, D3D12_RESOURCE_STATE_COPY_DEST, rest)]);
        }
        if !beside
            && let Some(feature) = &feature
        {
            failure = generate(list, &feature.context).err();
        }
    }, |_| true);
    if ran
        && let Some(runner) = p.beside.as_mut()
        && let Some(feature) = &feature
    {
        let ran_compute = runner.behind(&p.fence, p.sent)
            && runner.run(&host.device, |list| {
                failure = generate(list, &feature.context).err();
            });
        if ran_compute {
            runner.hold(Box::new((pictures.clone(), inputs.copies.clone(), feature.clone())));
            p.beside_wait = Some(runner.ready());
        } else {
            failure = Some("the list on the compute queue did not run".to_owned());
        }
    }
    // What the list names, until it has run.
    p.retire(Box::new((pictures.clone(), inputs.copies.clone(), feature.clone())));
    // NR can release its output on the very next present. Its own fence
    // covers evaluation, while this list has a later, independent fence.
    if shown.rest().is_some() {
        p.retire(Box::new(shown.texture.clone()));
    }
    match made {
        Some(Some(new)) => {
            if let Some(old) = p.feature.replace(new) {
                if let Some(runner) = p.beside.as_mut() {
                    runner.hold(Box::new(old.clone()));
                }
                p.retire(Box::new(old));
            }
        }
        Some(None) => p.refused = Some(wanted),
        None => {}
    }
    if !ran {
        // Nothing of ours ran: the caller's copy shows the frame.
        give_up(generator, format_args!("a list of ours did not run"));
        return aside(p, failed);
    }
    if feature.is_none() || failure.is_some() {
        failed.fetch_add(1, Relaxed);
        if let Some(why) = failure {
            static SAID: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];
            if !SAID[generator.index()].swap(true, Relaxed) {
                tracing::error!(
                    "{} frame generation: {why}; the frame is presented as it is (said once; counted)",
                    generator.name()
                );
            }
            p.failures += 1;
            if p.failures >= FAILURES_TO_GIVE_UP {
                give_up(generator, format_args!("{FAILURES_TO_GIVE_UP} generations failed in a row, the last: {why}"));
            }
        }
        // The title's picture is in ours: shown from there, once.
        return p.real_only(host, "generation failed");
    }
    p.failures = 0;
    p.anew = false;
    p.earlier = Some(view);
    RESETS.fetch_add(u64::from(reset), Relaxed);
    GENERATED[generator.index()].fetch_add(u64::from(each), Relaxed);
    debug_assert_eq!(each, 1);
    if !p.cadence.permit(Instant::now(), caught_up) {
        DROPPED.fetch_add(1, Relaxed);
        return p.real_only(host, if caught_up { "catch-up" } else { "spacing" });
    }
    let first = p.show(host, Shown::Generated(0));
    let Some(due) = p.cadence.interval.and_then(|interval| first.due(interval)) else {
        DROPPED.fetch_add(1, Relaxed);
        p.cut();
        return match first {
            Show::Called { hr, .. } if hr > 0 => {
                // Occlusion and other statuses are ambiguous. Do not replay.
                UNDELIVERED.fetch_add(1, Relaxed);
                true
            }
            _ => p.real_only(host, "generated picture rejected or unavailable"),
        };
    };
    if let Show::Called { returned, .. } = first {
        tracing::trace!(?due, ?returned, already_due = returned >= due, "FSR kept deadline");
    }
    p.waiting = Some(due);
    drop(presenting);
    wake_pacer();
    true
}

/// DLSS, through Streamline: the frames generated to each of the title's
/// as last given to it (0: off); the camera of the last frame given to
/// DLSS-G; our lists (and the HUD-less picture) for the tags, which are not
/// shown by us and start no pacer.
static SL_EACH: AtomicU32 = AtomicU32::new(0);
static SL_SIDE: Mutex<Option<Presenting>> = Mutex::new(None);
static SL_WAS_ON: AtomicBool = AtomicBool::new(false);

/// Consecutive presents DLSS-G was wanted on and had no tagged inputs for.
static SL_UNTAGGED: AtomicU32 = AtomicU32::new(0);
/// Presents held on by the tag-drop grace since the start.
static SL_GRACE_HELD: AtomicU64 = AtomicU64::new(0);
/// Tagged presents DLSS-G still stays off for after an untagged one switched
/// it off ([`rearm_wait`]).
static SL_REARM_WAIT: AtomicU32 = AtomicU32::new(0);
/// Tagged presents kept off by [`SL_REARM_WAIT`] since the start.
static SL_REARM_HELD: AtomicU64 = AtomicU64::new(0);
/// When the last present reached Streamline, in microseconds since
/// [`sl_clock_us`]'s start (0: none yet).
static SL_LAST_US: AtomicU64 = AtomicU64::new(0);
/// The usual time between two of them, in microseconds ([`stalled`]; 0: none
/// yet, or the last one was a stall).
static SL_STEP_US: AtomicU64 = AtomicU64::new(0);

/// `LARP_SL_TAG_DROP_GRACE` (0..=8, default 0): consecutive transient
/// untagged presents (no inputs, no camera, a refused tag) DLSS-G is held on
/// across, instead of `slDLSSGSetOptions(Off)`. Opt-in only: a held present
/// carries neither this frame's constants nor its depth and motion vector
/// tags, so Streamline's DLSS-G present logs `Failed to find global tag
/// 'kBufferTypeDepth'`/`'kBufferTypeMotionVectors'` and `Unable to find
/// 'common' constants`, and skips the sync present (`dlfgPresent.cpp:1553`,
/// a 0.4.3 support bundle's minigame and cutscene frames). VODKA v0.8.1
/// (GPL-3.0-or-later) switches DLSS-G off at the first untagged present, as
/// the default now does. Ported from larp-more-better v0.6.3
/// (GPL-3.0-or-later, `slfg.rs`).
fn parse_tag_drop_grace(raw: Option<&str>) -> u32 {
    raw.and_then(|v| v.trim().parse::<u32>().ok()).map_or(0, |n| n.min(8))
}

/// Tagged presents DLSS-G waits after an untagged one switched it off, so a
/// minigame, cutscene or interface phase whose frames come with and without
/// depth and motion vectors in turn does not toggle `slDLSSGSetOptions`
/// every present.
const SL_REARM_AFTER_UNTAGGED: u32 = 2;

/// A tagged present while [`SL_REARM_WAIT`] is `wait`: whether DLSS-G stays
/// off for it, and the wait after it.
const fn rearm_wait(wait: u32) -> (bool, u32) {
    if wait == 0 { (false, 0) } else { (true, wait - 1) }
}

/// A frame interval past this resets DLSS-G's history: Streamline resets its
/// own frame timer there (`dlfgPresent.cpp:1323`, "Frame rate over 100.00ms"),
/// and frames generated across such a stall would blend two moments apart.
const SL_STALL_US: u64 = 100_000;

/// An interval below this is not counted for the usual one: a frame that
/// catches up 1 to 3 ms after a hitch would make the one after it a hitch too.
const SL_STEP_LEAST_US: u64 = 8_000;

/// `LARP_FG_HITCH_RESET=1` (off unless asked for): a frame that comes three
/// times later than usual resets DLSS-G's history too, not only one past
/// [`SL_STALL_US`].
fn hitch_reset() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::renderopt::enabled("LARP_FG_HITCH_RESET"))
}

/// Microseconds since the first call (never 0 after it).
fn sl_clock_us() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    (START.get_or_init(Instant::now).elapsed().as_micros() as u64).max(1)
}

/// Whether the present at `now_us` comes more than [`SL_STALL_US`] after the
/// one at `previous_us` (0: none before it), or, with `hitches`, more than
/// three times the `usual` interval, a moving mean. That begins anew behind
/// such a one: a frame rate that stays lower is one stall, not many.
// Adapted from VODKA a73b329eb (there from larp-more-better v0.8.0), GPL-3.0-or-later.
fn stalled(usual: &AtomicU64, hitches: bool, previous_us: u64, now_us: u64) -> bool {
    if previous_us == 0 {
        return false;
    }
    let interval = now_us.saturating_sub(previous_us);
    let step = usual.load(Relaxed);
    if interval > SL_STALL_US || (hitches && step != 0 && interval > step * 3) {
        usual.store(0, Relaxed);
        return true;
    }
    if interval >= SL_STEP_LEAST_US {
        usual.store(if step == 0 { interval } else { (step * 7 + interval) / 8 }, Relaxed);
    }
    false
}

fn tag_drop_grace() -> u32 {
    static GRACE: OnceLock<u32> = OnceLock::new();
    *GRACE.get_or_init(|| {
        let grace = parse_tag_drop_grace(std::env::var("LARP_SL_TAG_DROP_GRACE").ok().as_deref());
        if grace > 0 {
            tracing::info!(
                grace_frames = grace,
                "Streamline: transient tag-drop grace active (LARP_SL_TAG_DROP_GRACE; history reset on return)"
            );
        }
        grace
    })
}

/// What an untagged present does to DLSS-G ([`decide_tag_drop`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TagDrop {
    /// DLSS-G stays on for this present (no `slDLSSGSetOptions`).
    hold_on: bool,
    /// The untagged streak after this present.
    next_streak: u32,
}

/// An untagged present: DLSS-G, on (`currently_on`) and with a Reflex frame
/// (`has_frame`), is held on while the streak of untagged presents is
/// within `grace`; past it, or off, or without a frame, it goes off.
const fn decide_tag_drop(currently_on: bool, has_frame: bool, untagged_streak: u32, grace: u32) -> TagDrop {
    if !has_frame {
        return TagDrop { hold_on: false, next_streak: 0 };
    }
    let next_streak = untagged_streak.saturating_add(1);
    TagDrop { hold_on: currently_on && next_streak <= grace, next_streak }
}

/// `DLSSG.ColorBuffersHDR` for a picture of `format`: half-float scRGB, or
/// HDR10 (`R10G10B10A2`) only while the title runs HDR output: SDR RGB10 is
/// not HDR (larp-more-better v0.6.3, GPL-3.0-or-later). Streamline sets the
/// flag itself from the back buffer it is tagged with; it is said here so a
/// status of 4 ("HDR format") names what DLSS-G was given.
fn color_buffers_hdr(format: DXGI_FORMAT) -> bool {
    crate::fsrfg::hdr(format)
}

// The presentation thread keeps the last eight valid Streamline counts, one
// per byte. F10 can read a single snapshot without another SDK call or lock.
static SL_PRESENTS: AtomicU64 = AtomicU64::new(0);

// Streamline reports the preceding present. Clear the old history on a
// reset and discard the reset present itself when its count arrives.
fn continuous_interval(skip_previous: &AtomicBool, reset: bool) -> bool {
    !skip_previous.swap(reset, Relaxed) && !reset
}

fn recent_presents(previous: u64, continuous: bool, state: Option<(u32, u32, u32)>) -> u64 {
    match state {
        Some((0, n @ 1..=255, _)) if continuous => (previous << 8) | u64::from(n),
        _ => 0,
    }
}

/// Counts are generated frames. Streamline's observations include the real
/// frame too. None means the requested mode hasn't taken effect yet.
fn dlss_status(asked: u32, most: u32, recent: Option<u64>) -> String {
    let configured = asked.min(most) + 1;
    let mut said = match recent {
        None => "DLSS: taken at the title's next present.".to_owned(),
        Some(0) => format!("DLSS {configured}x configured, waiting for samples."),
        Some(history) => {
            let counts = history.to_ne_bytes();
            let samples = counts.iter().filter(|&&n| n != 0).count();
            let shown: u32 = counts.into_iter().map(u32::from).sum();
            let average = f64::from(shown) / samples as f64;
            format!("DLSS {configured}x configured, recent average {average:.1}x.")
        }
    };
    if asked > most {
        said.push_str(&format!(" {}x requested, cap {}x.", asked + 1, most + 1));
    }
    said
}

// The side queue holds its own reference through its fence. Release the
// cache's reference through the host once, even if teardown repeats.
fn retire_stretched<T>(cache: &mut Option<(T, [u32; 2], i32)>, retire: impl FnOnce(T)) {
    if let Some((picture, _, _)) = cache.take() {
        retire(picture);
    }
}

/// Streamline's frame generation off. A one-frame pause keeps the target.
fn streamline_off() {
    if crate::streamline::dlssg(false, 1).is_some() {
        slfg::leaving();
    }
    *held(&slfg::RECOVERY) = slfg::Recovery::default();
    SL_PRESENTS.store(0, Relaxed);
    SL_EACH.store(0, Relaxed);
    set_generated_each(0);
    RUNNING.store(0, Relaxed);
    invalidate_inputs(true);
    SL_WAS_ON.store(false, Relaxed);
    SL_UNTAGGED.store(0, Relaxed);
    SL_REARM_WAIT.store(0, Relaxed);
    SL_LAST_US.store(0, Relaxed);
    SL_STEP_US.store(0, Relaxed);
    if let Some(p) = held(&SL_SIDE).as_mut() {
        p.cut();
    }
    tracing::info!("DLSS frame generation: off; the title's frames are presented as they are");
}

/// The HUD-less picture for Streamline where the title's picture is
/// stretched to the window: a render target of the window's size and
/// format, in [`HUDLESS_REST`] between uses, made again when either changes.
fn sl_stretched(side: &mut Presenting, window: [u32; 2], format: DXGI_FORMAT) -> Option<ID3D12Resource> {
    if let Some((t, w, f)) = side.stretched.as_ref()
        && *w == window
        && *f == format.0
    {
        return Some(t.clone());
    }
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(window[0]),
        Height: window[1],
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        ..Default::default()
    };
    let t = texture(&desc, HUDLESS_REST)?;
    // The one made before may still be read by lists in flight, and by
    // Streamline behind them.
    retire_stretched(&mut side.stretched, crate::host::retire);
    side.stretched = Some((t.clone(), window, format.0));
    Some(t)
}

/// `LARP_FG_UI_ALPHA` (default on): DLSS-G is told how much the interface
/// covers of each pixel where the title has it in planes of its own, and
/// moves it apart from the scene. Off: it makes the interface out by itself,
/// from the picture without it and the one presented, and bends what it
/// misses with the scene.
fn ui_alpha_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::renderopt::enabled_by_default("LARP_FG_UI_ALPHA"))
}

/// How much the interface covers of each pixel, for Streamline: a render
/// target of the window's size with one channel, made and kept as the
/// picture of [`sl_stretched`] is.
fn sl_cover(side: &mut Presenting, window: [u32; 2]) -> Option<ID3D12Resource> {
    std::mem::swap(&mut side.stretched, &mut side.cover);
    let cover = sl_stretched(side, window, DXGI_FORMAT_R8_UNORM);
    std::mem::swap(&mut side.stretched, &mut side.cover);
    cover
}

/// Draws into `cover` ([`sl_cover`]) how much of the picture the title's
/// planes `over` it hide, by their alpha as they are laid over it, then the
/// layer's own panels: the text on them is not to move either. Returns the
/// buffers read for those, to be kept until the list has run.
///
/// `scene` is that picture as Streamline is given it, of the window's size:
/// where a plane is laid over it in light (`crate::planes::in_light`), how
/// much it hides of the picture's codes depends on them.
///
/// # Safety
/// `list` is an open list of ours, and `cover` and `scene` in their state of
/// rest in it.
unsafe fn record_cover(
    host: &Host,
    list: &ID3D12GraphicsCommandList,
    cover: &ID3D12Resource,
    window: [u32; 2],
    over: &[Over],
    scene: Option<&ID3D12Resource>,
) -> Vec<ID3D12Resource> {
    let scene = scene.filter(|_| over.len() == 1 && crate::planes::in_light(window));
    let (mut read, mut unread) = (Vec::new(), Vec::new());
    for (plane, _) in over {
        let (there, back) = crate::barriers::bracket(plane, crate::barriers::ACCESS_SHADER_RESOURCE);
        read.extend(there);
        unread.extend(back);
    }
    let target = host.rtv(0, Some(cover), None);
    crate::barriers::record_textures(list, &read);
    // SAFETY: the caller's list and texture, and a view of that texture.
    let panels = unsafe {
        list.ResourceBarrier(&[transition(cover, HUDLESS_REST, D3D12_RESOURCE_STATE_RENDER_TARGET)]);
        list.ClearRenderTargetView(target, &[0.0; 4], None);
        if let Some(scene) = scene {
            list.ResourceBarrier(&[transition(scene, HUDLESS_REST, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE)]);
        }
        for (plane, viewed) in over {
            crate::planes::record(host, list, cover, window, DXGI_FORMAT_R8_UNORM, &plane.texture, *viewed, true, scene);
        }
        if let Some(scene) = scene {
            list.ResourceBarrier(&[transition(scene, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE, HUDLESS_REST)]);
        }
        // (The panels take it in a copy's state, as they do the back buffer.)
        list.ResourceBarrier(&[transition(cover, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_DEST)]);
        let panels = crate::overlay::record_cover(host, list, cover, window);
        list.ResourceBarrier(&[transition(cover, D3D12_RESOURCE_STATE_COPY_DEST, HUDLESS_REST)]);
        panels
    };
    crate::barriers::record_textures(list, &unread);
    panels
}

// A field describes this frame's warp only. An unsuccessful warp can still
// have recorded GPU work, but its output must never reach either picture.
fn use_warped_picture(path: Option<crate::framewarp::WarpPath>, warped: bool, recorded: bool) -> bool {
    use crate::framewarp::WarpPath;
    warped && match path {
        Some(WarpPath::FrameGeneration) => true,
        Some(WarpPath::RotationField) => recorded,
        _ => false,
    }
}

/// The title presents a frame with DLSS chosen, `count` frames to be
/// generated to each. Its camera and inputs are given to Streamline
/// for the present the caller then makes as it always does (false: the
/// caller presents), which Streamline turns into the generated frames and
/// this one, each shown at its time. A frame without inputs (a menu, the
/// loading screen, one read back at once) has DLSS-G off for its present.
#[allow(clippy::too_many_arguments)]
fn streamline_frame(
    host: &Host,
    swap_chain: &IDXGISwapChain3,
    shown: &crate::resource::HostTexture,
    over: &[Over],
    size: [u32; 2],
    window: [u32; 2],
    format: DXGI_FORMAT,
    plain: bool,
    count: u32,
) -> bool {
    let _zone = larp_tracy::zone!("frame generation: Streamline's inputs");
    if running() != Some(Generator::Dlss) {
        invalidate_inputs(true);
    }
    debug_assert_ne!(count, 0);
    let changed = count != SL_EACH.load(Relaxed);
    if changed {
        SL_PRESENTS.store(0, Relaxed);
        SL_EACH.store(count, Relaxed);
        set_generated_each(count);
        RUNNING.store(Generator::Dlss.index() as u32 + 1, Relaxed);
        tracing::info!(
            generated_each = count,
            "DLSS frame generation: on, {count} generated to each frame of the title ({}x); Streamline presents \
             and paces",
            count + 1
        );
    }
    TITLE_FRAMES.fetch_add(1, Relaxed);
    let inputs = take_submitted();
    let frame = crate::reflex::presenting_frame();
    let now_us = sl_clock_us();
    let stall = stalled(&SL_STEP_US, hitch_reset(), SL_LAST_US.swap(now_us, Relaxed), now_us);
    let mut side = held(&SL_SIDE);
    // Reap even on a pause. No submission can intervene under SL_SIDE,
    // so the same completion is safe for list reuse below.
    // Take history first: only a successful frame publishes a new view.
    let finished = side.as_mut().map(Presenting::reap);
    let earlier = side.as_mut().and_then(|p| p.earlier.take());
    let focused = focused_window(swap_chain);
    let focus_regained = held(&slfg::RECOVERY).focus(focused);
    let off = |counter: &AtomicU64, reason: &'static str| {
        counter.fetch_add(1, Relaxed);
        SL_PRESENTS.store(0, Relaxed);
        SL_UNTAGGED.store(0, Relaxed);
        held(&slfg::RECOVERY).pause();
        if SL_WAS_ON.swap(false, Relaxed) {
            tracing::info!(reason, "DLSS frame generation: paused for frame");
        }
        crate::streamline::dlssg(false, count);
        false
    };
    // An untagged present: off, and the next tagged ones wait
    // (`SL_REARM_AFTER_UNTAGGED`) before DLSS-G is on again. Held on only
    // within an opted-in grace (`LARP_SL_TAG_DROP_GRACE`).
    let untagged = |counter: &AtomicU64, reason: &'static str| {
        let drop = decide_tag_drop(SL_WAS_ON.load(Relaxed), frame != 0, SL_UNTAGGED.load(Relaxed), tag_drop_grace());
        if !drop.hold_on {
            SL_REARM_WAIT.store(SL_REARM_AFTER_UNTAGGED, Relaxed);
            return off(counter, reason);
        }
        SL_UNTAGGED.store(drop.next_streak, Relaxed);
        counter.fetch_add(1, Relaxed);
        SL_GRACE_HELD.fetch_add(1, Relaxed);
        SL_PRESENTS.store(0, Relaxed);
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::info!(
                reason,
                streak = drop.next_streak,
                grace = tag_drop_grace(),
                "DLSS frame generation: an untagged present held on by the tag-drop grace (said once; counted)"
            );
        }
        false
    };
    if plain {
        return off(&STEPPED_ASIDE, "plain");
    }
    // Pause DLSS-G while the F10 settings menu is open so Optical Flow never
    // interpolates/smears menu tabs across generated frames (F9 HUD stays on).
    if menu_fg_pause_active() {
        static MENU_ASIDE: AtomicU64 = AtomicU64::new(0);
        return off(&MENU_ASIDE, "menu");
    }
    let Some(inputs) = inputs else {
        let shown = untagged(&NO_INPUTS, "no_inputs");
        // (Behind it: Streamline has DLSS-G's options by now.)
        slfg::make_ahead(&mut side, finished, host, swap_chain, (window, format));
        return shown;
    };
    let Some(view) = inputs.camera.as_ref().and_then(|camera| View::of(camera, &inputs)) else {
        return untagged(&NO_CAMERA, "no_camera");
    };
    if frame == 0 {
        // No Reflex marker carries this present: its constants would
        // match none.
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!("DLSS frame generation: a present without a Reflex frame; such frames are not generated to (said once)");
        }
        return off(&FAILED[Generator::Dlss.index()], "no_reflex");
    }
    let [right, up, forward, position] = view.axes();
    let scale = |v: f32| if v == 0.0 { 1.0 } else { v };
    let mut constants = crate::streamline::Constants::default();
    constants.view_to_clip = single(&view.to_clip);
    constants.clip_to_view = single(&view.from_clip);
    // After a stall, or while DLSS-G was off, nothing is interpolated from
    // the frame before.
    let reset = view.set_history(&mut constants, earlier.as_ref(), inputs.reset || focus_regained || stall);
    let proj_only = projection_camera();
    if proj_only {
        const IDENTITY: [[f32; 4]; 4] = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        constants.clip_to_prev_clip = IDENTITY;
        constants.prev_clip_to_clip = IDENTITY;
    }
    constants.jitter = inputs.jitter;
    // Streamline wants the vectors normalised (a screen's width is 1): the
    // upscaler's scale (to pixels of the vectors' texture) over that size,
    // as Darner gives it.
    constants.mvec_scale = [
        scale(inputs.vectors_scale[0]) / inputs.vectors_size[0].max(1) as f32,
        scale(inputs.vectors_scale[1]) / inputs.vectors_size[1].max(1) as f32,
    ];
    {
        // Once per run, at info so a release build shows it: the motion
        // vector scale Streamline is given (a suspected cause of double
        // images when it is not one texel per unit; Streamline issue 63).
        static SAID_SCALE: AtomicBool = AtomicBool::new(false);
        if !SAID_SCALE.load(Relaxed) && !SAID_SCALE.swap(true, Relaxed) {
            tracing::info!(
                render = format_args!("{}x{}", inputs.render[0], inputs.render[1]),
                vectors = format_args!("{}x{}", inputs.vectors_size[0], inputs.vectors_size[1]),
                game_scale = format_args!("{} {}", inputs.vectors_scale[0], inputs.vectors_scale[1]),
                mvec_scale = format_args!("{} {}", constants.mvec_scale[0], constants.mvec_scale[1]),
                picture = format_args!("{}x{}", size[0], size[1]),
                "DLSS frame generation: motion vector scale given to Streamline (said once)"
            );
        }
    }
    if proj_only {
        // Our projection looks down -Z (right-handed), unlike LMB's +Z.
        constants.position = [0.0, 0.0, 0.0];
        constants.up = [0.0, 1.0, 0.0];
        constants.right = [1.0, 0.0, 0.0];
        constants.forward = [0.0, 0.0, -1.0];
    } else {
        constants.position = position;
        constants.up = up;
        constants.right = right;
        constants.forward = forward;
    }
    constants.near = view.near;
    constants.far = view.far;
    constants.fov = view.fov;
    constants.aspect = view.aspect;
    constants.depth_inverted = u8::from(inputs.depth_inverted);
    constants.camera_motion_included = 1;
    constants.motion_vectors_3d = 0;
    constants.motion_vectors_jittered = u8::from(inputs.vectors_jittered);
    constants.min_relative_linear_depth_object_separation = depth_separation();
    if !crate::streamline::set_constants(frame, &constants) {
        return off(&FAILED[Generator::Dlss.index()], "set_constants");
    }
    if side.is_none() {
        *side = Presenting::new(Generator::Dlss, host, swap_chain, (window, format));
    }
    let Some(p) = side.as_mut() else { return off(&FAILED[Generator::Dlss.index()], "presenting_new") };
    // A brand-new fence can already report device removal at sent zero.
    let finished = finished.unwrap_or_else(|| p.reap());
    // The HUD-less colour, at the back buffer's size: the title's picture
    // before its interface planes and our panel go over it (a copy where it
    // has the window's size, drawn stretched where not). With it DLSS-G
    // leaves the interface and the panel out of what it moves.
    // At a 4K output the title has no plane for its interface and draws it
    // into the picture: there it is the copy made in front of that draw
    // (`crate::hudless`), or the interface would be bent with the scene.
    let before_interface = (over.is_empty() && size == window)
        .then(|| crate::hudless::take_for_frame(&shown.texture, size, format))
        .flatten();
    let hudless: Option<ID3D12Resource> = if let Some(before) = before_interface.as_deref() {
        Some(before.clone())
    } else if size == window {
        p.pictures_for(size, format, 0, &[]).map(|pictures| pictures.kept.clone())
    } else {
        sl_stretched(p, window, format)
    };
    let stretch = size != window;
    let inputs_last = tags_last() && !COPIED_ON_COMPUTE.load(Relaxed);
    let mut tagged = false;
    let mut warped_for_present: Option<ID3D12Resource> = None;
    let has_ui_plane = !over.is_empty();
    // Once there is one it is given with every frame, empty for one without
    // the planes: DLSS-G would be made anew at each change.
    let cover = (ui_alpha_on() && hudless.is_some() && (has_ui_plane || p.cover.is_some()))
        .then(|| sl_cover(p, window))
        .flatten();
    let mut panels = Vec::new();
    let path = crate::framewarp::generation_path(has_ui_plane, p.field_refused);
    if crate::framewarp::active() {
        // Say why no warp is recorded under DLSS-G; a recorded one says its own.
        use crate::framewarp::{WarpState, note};
        if !has_ui_plane {
            note(WarpState::Ready);
        } else if hudless.is_some() && stretch {
            note(WarpState::Stretched);
        } else if path.is_none() {
            note(if p.field_refused { WarpState::FieldRefused } else { WarpState::BlockedByFg });
        }
    }
    let mut work = crate::framewarp::WarpWork::default();
    let mut field = p.warp_field.take();
    let mut field_recorded = false;
    let mut field_failed = false;
    let ran = p.run_if(host, finished, |list| {
        // SAFETY: an open list of ours; the title's picture read where its
        // layout holds a copy's read or bracketed to where one does; our
        // picture and input copies in their states of rest, left in them.
        unsafe {
            if let Some(before) = before_interface.as_deref() {
                list.ResourceBarrier(&[transition(before, D3D12_RESOURCE_STATE_COPY_DEST, PICTURE_REST)]);
            } else if let Some(kept) = &hudless {
                if stretch {
                    let (read, unread) = crate::barriers::bracket(shown, crate::barriers::ACCESS_SHADER_RESOURCE);
                    crate::barriers::record_textures(list, &read);
                    list.ResourceBarrier(&[transition(kept, HUDLESS_REST, D3D12_RESOURCE_STATE_RENDER_TARGET)]);
                    crate::planes::record(host, list, kept, window, format, &shown.texture, format, false, None);
                    list.ResourceBarrier(&[transition(kept, D3D12_RESOURCE_STATE_RENDER_TARGET, HUDLESS_REST)]);
                    crate::barriers::record_textures(list, &unread);
                } else {
                    let target = path.and_then(|path| {
                        let fw_in = crate::framewarp::WarpFrameInputs {
                            depth: inputs.copies.depth.clone(),
                            depth_size: inputs.render,
                            depth_inverted: inputs.depth_inverted,
                            reset,
                            view,
                            consumed: inputs.consumed,
                        };
                        crate::framewarp::record_warp(
                            host,
                            list,
                            shown,
                            window,
                            format,
                            &fw_in,
                            path,
                            &mut work,
                        )
                    });
                    // After the first warp explicitly write a zero field on
                    // still frames. Never recycle the preceding rotation.
                    if path == Some(crate::framewarp::WarpPath::RotationField) && (target.is_some() || field.is_some()) {
                        // Keep the old identity alive across replacement so its
                        // address cannot be recycled by the new allocation.
                        let old = field.as_ref().map(|f| f.texture.clone());
                        match crate::framewarp::field::Field::ensure(&mut field, &host.device, window) {
                            Ok(()) => {
                                crate::framewarp::tag_new(old.as_ref(), field.as_ref().map(|f| &f.texture), |texture| {
                                    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
                                    crate::hostmem::committed(crate::hostmem::Pool::FrameGen, &heap, texture);
                                });
                                drop(old);
                                field_recorded = field.as_ref().is_some_and(|f| {
                                    f.record(list, &view, &target.unwrap_or(view), constants.mvec_scale)
                                });
                                field_failed = !field_recorded;
                            }
                            Err(error) => {
                                tracing::warn!(%error, "frame warp: could not create the DLSS-G distortion field");
                                field_failed = true;
                            }
                        }
                    }
                    let fw_src = work.output.as_ref().filter(|_| use_warped_picture(path, target.is_some(), field_recorded));
                    let (read, unread) = if fw_src.is_none() {
                        crate::barriers::bracket(shown, crate::barriers::ACCESS_COPY_SOURCE)
                    } else {
                        Default::default()
                    };
                    crate::barriers::record_textures(list, &read);
                    list.ResourceBarrier(&[transition(kept, HUDLESS_REST, D3D12_RESOURCE_STATE_COPY_DEST)]);
                    list.CopyResource(kept, fw_src.unwrap_or(&shown.texture));
                    list.ResourceBarrier(&[transition(kept, D3D12_RESOURCE_STATE_COPY_DEST, HUDLESS_REST)]);
                    crate::barriers::record_textures(list, &unread);
                    if fw_src.is_some() {
                        warped_for_present = Some(kept.clone());
                    }
                }
            }
            if let Some(cover) = &cover {
                let scene = hudless.as_ref().filter(|_| before_interface.is_none() && !stretch);
                panels = record_cover(host, list, cover, window, over, scene);
            }
        }
        let extent = |w: u32, h: u32| crate::streamline::Extent { top: 0, left: 0, width: w, height: h };
        // Tags belong to this frame token (and those that do not last to
        // this recording). Reusing a texture does not carry its contents
        // across frames.
        let _zone = larp_tracy::zone!("frame generation: slSetTagForFrame");
        tagged = crate::streamline::tag(
            frame,
            list,
            crate::streamline::Tag {
                texture: &inputs.copies.depth,
                state: INPUT_REST.0 as u32,
                extent: extent(inputs.render[0], inputs.render[1]),
                lasts: inputs_last,
            },
            crate::streamline::Tag {
                texture: &inputs.copies.vectors,
                state: INPUT_REST.0 as u32,
                extent: extent(inputs.vectors_size[0], inputs.vectors_size[1]),
                lasts: inputs_last,
            },
            hudless.as_ref().map(|kept| crate::streamline::Tag {
                texture: kept,
                // (The copy from in front of the interface goes back to the
                // title's list below: it does not last to the present.)
                state: if before_interface.is_some() { PICTURE_REST } else { HUDLESS_REST }.0 as u32,
                extent: extent(window[0], window[1]),
                lasts: tags_last() && before_interface.is_none(),
            }),
            cover.as_ref().map(|cover| crate::streamline::Tag {
                texture: cover,
                state: HUDLESS_REST.0 as u32,
                extent: extent(window[0], window[1]),
                lasts: tags_last(),
            }),
            field.as_ref().filter(|_| field_recorded).map(|f| crate::streamline::Tag {
                texture: &f.texture,
                state: crate::framewarp::field::REST.0 as u32,
                extent: extent(f.size[0], f.size[1]),
                lasts: false,
            }),
        );
        if let Some(before) = before_interface.as_deref() {
            // SAFETY: as above; back to the state it was taken in.
            unsafe { list.ResourceBarrier(&[transition(before, PICTURE_REST, D3D12_RESOURCE_STATE_COPY_DEST)]) };
        }
    }, |_| true);
    work.bind_private(&p.fence, p.sent, ran);
    let has_hudless = hudless.is_some();
    let has_cover = cover.is_some();
    // NR can release its output on the very next present. Its own fence
    // covers evaluation, while this list has a later, independent fence.
    let nr_output = shown.rest().map(|_| shown.texture.clone());
    p.retire(Box::new((hudless, cover, panels, inputs.copies, nr_output)));
    if work.output.is_some() || field_recorded {
        p.retire(Box::new((work, field.as_ref().filter(|_| field_recorded).cloned())));
    }
    let interface_apart = has_ui_plane || before_interface.is_some();
    if let Some(before) = before_interface {
        p.retire(Box::new(before));
    }
    if field_failed || (field_recorded && !tagged) {
        p.field_refused = true;
        crate::framewarp::note(crate::framewarp::WarpState::FieldRefused);
        tracing::warn!("frame warp: distortion field unavailable, leaving DLSS-G unwarped until resize");
    } else {
        p.warp_field = field;
    }
    if !ran || !tagged {
        drop(side);
        if ran && SL_WAS_ON.load(Relaxed) {
            // This frame's camera went to Streamline before its tags were
            // refused: say it again as a reset, so a grace-held DLSS-G does
            // not interpolate from the last frame's inputs.
            constants.reset = 1;
            let _ = crate::streamline::set_constants(frame, &constants);
        }
        return untagged(&FAILED[Generator::Dlss.index()], "tag_failed");
    }
    SL_UNTAGGED.store(0, Relaxed);
    if warped_for_present.is_some() {
        *held(&SL_WARPED) = warped_for_present;
    }
    // Tagged, but soon after an untagged present switched DLSS-G off: it stays
    // off (the options are cached, so Streamline is not called again). No view
    // is kept, so the first present it is on for again starts with a reset.
    let (wait_off, wait_next) = rearm_wait(SL_REARM_WAIT.load(Relaxed));
    if wait_off && !focus_regained {
        SL_REARM_WAIT.store(wait_next, Relaxed);
        SL_REARM_HELD.fetch_add(1, Relaxed);
        SL_PRESENTS.store(0, Relaxed);
        drop(side);
        crate::streamline::dlssg(false, count);
        return false;
    }
    SL_REARM_WAIT.store(0, Relaxed);
    static SKIP_PREVIOUS: AtomicBool = AtomicBool::new(false);
    let continuous = continuous_interval(&SKIP_PREVIOUS, reset);
    let rearm = |requested| {
        SL_PRESENTS.store(0, Relaxed);
        SKIP_PREVIOUS.store(true, Relaxed);
        let result = crate::streamline::dlssg_rearm(requested);
        if let Some(actual) = result {
            SL_EACH.store(actual, Relaxed);
            set_generated_each(actual);
        }
        result
    };
    let active_count = if focus_regained {
        let Some(rearmed) = rearm(count) else {
            // Focus recovery already cleared the previous view and tried Off.
            // Do not send a second slDLSSGSetOptions on this frame (#227).
            FAILED[Generator::Dlss.index()].fetch_add(1, Relaxed);
            SL_WAS_ON.store(false, Relaxed);
            tracing::warn!(
                requested = count,
                "DLSS frame generation: window focus regained; re-arm failed, will retry on the next eligible present"
            );
            return false;
        };
        tracing::info!(
            generated_each = rearmed,
            "DLSS frame generation: window focus regained; DLSS-G re-enable scheduled"
        );
        held(&slfg::RECOVERY).rearmed(Instant::now());
        rearmed
    } else {
        let Some(active) = crate::streamline::dlssg(true, count) else {
            return off(&FAILED[Generator::Dlss.index()], "dlssg_on_failed");
        };
        active
    };
    SL_WAS_ON.store(true, Relaxed);
    if active_count != count {
        SL_EACH.store(active_count, Relaxed);
        set_generated_each(active_count);
    }
    let continuous = continuous && focused && !changed && active_count == count;
    p.earlier = Some(view);
    drop(side);
    if reset {
        RESETS.fetch_add(1, Relaxed);
    }
    GENERATED[Generator::Dlss.index()].fetch_add(u64::from(active_count), Relaxed);
    // How DLSS-G stands (as of the last present), each frame: a change of
    // status is said at once, the rest every ten seconds or so.
    let state = {
        let _zone = larp_tracy::zone!("frame generation: slDLSSGGetState");
        crate::streamline::dlssg_state()
    };
    // This reading covers the preceding interval. Exclude transitions.
    SL_PRESENTS.store(recent_presents(SL_PRESENTS.load(Relaxed), continuous, state), Relaxed);
    let (status, presented) = if let Some((status, presented, most)) = state {
        // The panel's shown rate (F9) counts only the frames Streamline reports as
        // presented. Tequila: no estimate from the requested count after a re-arm
        // (VODKA 0.7.0 added `active_count` for 5 presents); a window the SDK
        // reports as one frame reads as 1x until it reports more (BuildWatch, item E).
        let extra = presented.saturating_sub(1);
        crate::overlay::perf::presented_more(u64::from(extra));
        // What the menu offers and a count asked for is held to (monotonic: a
        // transient 1 on resume never downgrades an offered 4x).
        raise_most(&DLSS_MOST, most);
        static STATUS: AtomicU32 = AtomicU32::new(0);
        if STATUS.load(Relaxed) != status {
            STATUS.store(status, Relaxed);
            tracing::warn!(
                status = format_args!("{status:#x}"),
                "DLSS frame generation: DLSS-G status changed (0 fine; bits: 1 resolution too low, \
                 2 Reflex not seen, 4 HDR format, 8 constants invalid, 16 GetCurrentBackBufferIndex not called)"
            );
        }
        static LAST: Mutex<Option<Instant>> = Mutex::new(None);
        let mut last = held(&LAST);
        if last.is_none_or(|t| t.elapsed() >= Duration::from_secs(10)) {
            *last = Some(Instant::now());
            tracing::info!(
                status = format_args!("{status:#x}"),
                presented_each = presented,
                most_generated = most,
                hudless = has_hudless,
                interface_cover = has_cover,
                tags_last = inputs_last,
                color_buffers_hdr = color_buffers_hdr(format),
                grace_held = SL_GRACE_HELD.load(Relaxed),
                rearm_held = SL_REARM_HELD.load(Relaxed),
                interface_apart,
                "DLSS frame generation: running"
            );
        }
        (status, presented)
    } else {
        // Issue #205: persistent slDLSSGGetState failures must still feed stuck-FG recovery
        // rather than silently bypassing it.
        (u32::MAX, 1)
    };
    // (Without the title's own frames one shown to a present is no stall.)
    let whole = !crate::streamline::only_generated();
    if whole && !focus_regained && held(&slfg::RECOVERY).stalled(presented, status, Instant::now()) {
        if let Some(p) = held(&SL_SIDE).as_mut() {
            p.cut();
        }
        let scheduled = rearm(active_count).is_some();
        tracing::warn!(scheduled, status, "DLSS-G stall watchdog requested a re-arm");
    }
    false
}

/// The swap chain's buffers are about to be made again: nothing of ours
/// waits to be shown, and no list of ours that names a buffer still runs.
pub(crate) fn before_resize() {
    // Host presenter -> PRESENTING (exclude pacer) -> SL_SIDE. Neither
    // sent value may move until the two-owner transaction is committed.
    {
        let mut fsr = held(&PRESENTING);
        let mut dlss = held(&SL_SIDE);
        let owners = [fsr.as_ref(), dlss.as_ref()];
        let sent = owners.map(|p| p.map_or(0, |p| p.sent));
        let start = Instant::now();
        let deadline = start.checked_add(Duration::from_secs(2)).unwrap_or(start);
        let done = match preflight(sent, deadline, Instant::now,
            || owners.map(|p| p.map_or(0, Presenting::observe)), std::thread::sleep) {
            Ok(done) => done,
            // COORDINATOR (VODKA #3716): switch to crate::host::fail_hr(DXGI_ERROR_DEVICE_REMOVED, ..) once host.rs has it (DRED reason).
            Err(ResizeError::Removed(i)) => crate::host::fail(format_args!(
                "{} resize: device removed, sent {}, observed {}", ["FSR", "DLSS"][i], sent[i], u64::MAX)),
            Err(ResizeError::TimedOut(values)) => crate::host::fail(format_args!(
                "frame generation resize timed out after 2 s: FSR/DLSS sent {sent:?}, observed {values:?}")),
        };
        // The host settled its own copy lists before entering this hook.
        crate::framewarp::discard_timing();
        if let Some(p) = fsr.as_mut() { p.resize_ready(done[0]); }
        if let Some(p) = dlss.as_mut() { p.resize_ready(done[1]); }
    }
    *held(&SL_WARPED) = None;
    SL_WAS_ON.store(false, Relaxed);
    SL_UNTAGGED.store(0, Relaxed);
    SL_REARM_WAIT.store(0, Relaxed);
    SL_LAST_US.store(0, Relaxed);
    SL_STEP_US.store(0, Relaxed);
    crate::framewarp::clear_field_refused();
    if crate::streamline::active() && SL_EACH.load(Relaxed) != 0 {
        crate::streamline::resizing();
        SL_PRESENTS.store(0, Relaxed);
    }
}

/// The swap chain goes for another one ([`before_resize`] ran): neither
/// side keeps it. Each is made again when its generator next runs.
pub(crate) fn let_swap_chain_go() {
    *held(&PRESENTING) = None;
    *held(&SL_SIDE) = None;
}

/// The pacer's wake event (auto-reset, made by the pacer; 0: none), set
/// with [`WAITING`] whenever [`Presenting::waiting`] changes.
static PACER_WAKE: OnceLock<usize> = OnceLock::new();

/// Wakes the pacer: a picture waits, or the one waiting changed.
fn wake_pacer() {
    WAITING.notify_one();
    if let Some(&wake) = PACER_WAKE.get().filter(|&&wake| wake != 0) {
        // SAFETY: a process-lifetime auto-reset event.
        unsafe { windows_sys::Win32::System::Threading::SetEvent(wake as _) };
    }
}

/// `LARP_FG_SPIN_US` (0..=500, default 500): maximum spin at the end of
/// the FSR worker's wait. Zero keeps the whole wait interruptible.
fn parse_fg_spin_us(raw: Option<&str>) -> u64 {
    let max = crate::pacing::MAX_FG_SPIN.as_micros() as u64;
    raw.and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(max).min(max)
}

fn fg_spin_margin() -> Duration {
    static MARGIN: OnceLock<Duration> = OnceLock::new();
    *MARGIN.get_or_init(|| {
        let raw = std::env::var("LARP_FG_SPIN_US").ok();
        let us = parse_fg_spin_us(raw.as_deref());
        if raw.is_some() {
            tracing::info!(spin_us = us, "frame generation pacer: spin tail configured (LARP_FG_SPIN_US)");
        }
        Duration::from_micros(us)
    })
}

/// A high-resolution waitable timer (`CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`,
/// ~0.5 ms instead of the 1-15.6 ms scheduler tick a condition variable's
/// timeout sleeps to). Ported from larp-more-better v0.6.3
/// (GPL-3.0-or-later, `dlssfg.rs` `PacerTimer`).
struct PacerTimer(windows_sys::Win32::Foundation::HANDLE);

impl PacerTimer {
    fn new() -> Option<Self> {
        use windows_sys::Win32::System::Threading::{
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, TIMER_ALL_ACCESS,
        };
        // SAFETY: an unnamed auto-reset timer without security attributes.
        let handle = unsafe {
            CreateWaitableTimerExW(std::ptr::null(), std::ptr::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS)
        };
        (!handle.is_null()).then_some(Self(handle))
    }

    /// Sleeps until `deadline` less the spin tail (or until `wake` is set),
    /// then spins to it. Returns early, unspun, when woken.
    fn wait(&self, deadline: Instant, wake: usize) {
        use windows_sys::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
        use windows_sys::Win32::System::Threading::{INFINITE, SetWaitableTimer, WaitForMultipleObjects};
        let margin = fg_spin_margin();
        loop {
            // Recheck QPC even on timer success. An early wake must never
            // turn the entire remaining interval into a busy wait.
            let remaining = deadline.saturating_duration_since(Instant::now());
            let (sleep, _) = crate::pacing::fg_wait_parts(remaining, margin);
            if sleep.is_zero() {
                break;
            }
            let ticks = -(sleep.as_nanos().div_ceil(100) as i64);
            // SAFETY: a relative due time; both handles live for the wait.
            let result = unsafe {
                if SetWaitableTimer(self.0, &ticks, 0, None, std::ptr::null(), 0) != 0 {
                    Some(WaitForMultipleObjects(2, [self.0, wake as HANDLE].as_ptr(), 0, INFINITE))
                } else {
                    None
                }
            };
            match result {
                Some(WAIT_OBJECT_0) => continue,
                Some(n) if n == WAIT_OBJECT_0 + 1 => return,
                // An invalid wait must not turn into a tight retry loop.
                _ => std::thread::sleep(sleep),
            }
        }
        // Instant is QPC on Windows.
        while Instant::now() < deadline {
            std::hint::spin_loop();
        }
    }
}

impl Drop for PacerTimer {
    fn drop(&mut self) {
        // SAFETY: the timer's only owner.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

/// The thread that shows the pictures that wait, each at its time: at
/// `THREAD_PRIORITY_HIGHEST`, sleeping on a high-resolution timer to the
/// spin tail before each and spinning the rest, so a generated picture is
/// shown within microseconds of its place rather than a scheduler tick late.
fn pacer(host: &'static Host) {
    crate::host::frame_thread();
    // HIGHEST (+2): above the heap-ahead (+1) and the normal or
    // boosted workers, so background work never jitters the flip.
    // SAFETY: the current thread's own pseudo handle.
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    }
    let wake = *PACER_WAKE.get_or_init(|| {
        // SAFETY: an unnamed, unsignaled auto-reset event, kept for the process.
        unsafe { windows_sys::Win32::System::Threading::CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) as usize }
    });
    let timer = (wake != 0).then(PacerTimer::new).flatten();
    if timer.is_none() {
        tracing::warn!("frame generation pacer: no high-resolution timer; pacing with a condition variable");
    }
    let mut presenting = held(&PRESENTING);
    loop {
        let due = presenting.as_ref().and_then(|p| p.waiting);
        presenting = match due {
            None => WAITING.wait(presenting).unwrap_or_else(|e| e.into_inner()),
            Some(at) => {
                let now = Instant::now();
                if at > now {
                    let guard = if let Some(timer) = &timer {
                        drop(presenting);
                        timer.wait(at, wake);
                        held(&PRESENTING)
                    } else {
                        WAITING.wait_timeout(presenting, at - now).unwrap_or_else(|e| e.into_inner()).0
                    };
                    tracing::trace!(due = ?at, wake_and_reacquire = ?Instant::now(), "FSR pacer");
                    guard
                } else {
                    if let Some(p) = presenting.as_mut()
                        && p.waiting.is_some()
                    {
                        let _zone = larp_tracy::zone!("frame generation: show a waiting picture");
                        p.reap();
                        p.waiting = None;
                        tracing::trace!(due = ?at, late_us = (now - at).as_micros() as u64, "FSR worker kept picture");
                        p.kept(host, true);
                    }
                    presenting
                }
            }
        };
    }
}

/// The report's line (diagnostics builds): what was counted since the last;
/// inactive owners remain visible until their outstanding work drains.
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let seconds = held(&LAST).replace(Instant::now()).map_or(0.0, |last| last.elapsed().as_secs_f64());
    // Telemetry observes only. Never poll fences or wait behind a presenter.
    let outstanding = |side: &Mutex<Option<Presenting>>| {
        side.try_lock().ok().map(|p| p.as_ref().map_or(0, |p| p.retiring.len()))
    };
    let fsr_holds = outstanding(&PRESENTING);
    let dlss_holds = outstanding(&SL_SIDE);
    if generated_each() == 0 && TITLE_FRAMES.load(Relaxed) == 0
        && fsr_holds == Some(0) && dlss_holds == Some(0)
        && [&ATTEMPTS, &CANCELED, &UNDELIVERED].iter().all(|n| n.load(Relaxed) == 0)
    {
        return;
    }
    let take = |v: &AtomicU64| v.swap(0, Relaxed) as f64;
    let per_second = |v: f64| if seconds > 0.0 { v / seconds } else { 0.0 };
    let [dlss, fsr] = [Generator::Dlss, Generator::Fsr].map(|g| g.index());
    let (presented, title) = (take(&PRESENTED), take(&TITLE_FRAMES));
    tracing::debug!(?fsr_holds, ?dlss_holds, attempts = take(&ATTEMPTS), successes = presented,
        generated_successes = take(&GENERATED_PRESENTED), statuses = take(&STATUS),
        errors = take(&ERRORS), resize_canceled = take(&CANCELED), undelivered = take(&UNDELIVERED),
        "FSR presentation outcomes");
    tracing::debug!(
        "  frame generation {}: per second {:.1} frames generated by DLSS and {:.1} by FSR, {:.1} presented by \
         it, {:.1} of the title's frames; per frame of the title {:.2} input copies, {:.2} presented as they are \
         for no submitted dispatch, {:.2} for no camera, {:.2} read back at once, {:.2} failed with DLSS and \
         {:.2} with FSR (generation, feature or list), {:.2} resets, {:.2} of its own pictures shown late (the \
         next frame was there), {:.2} generated pictures let go; {} inputs of lists never submitted; since the \
         start {} FSR contexts made, {} input copy pairs",
        match (running(), generated_each()) {
            (Some(generator), n) if n != 0 => format!("{} {}x", generator.name(), n + 1),
            _ => "off".to_owned(),
        },
        per_second(take(&GENERATED[dlss])),
        per_second(take(&GENERATED[fsr])),
        per_second(presented),
        per_second(title),
        take(&COPIED) / frames,
        take(&NO_INPUTS) / frames,
        take(&NO_CAMERA) / frames,
        take(&STEPPED_ASIDE) / frames,
        take(&FAILED[dlss]) / frames,
        take(&FAILED[fsr]) / frames,
        take(&RESETS) / frames,
        take(&LATE) / frames,
        take(&DROPPED) / frames,
        UNSUBMITTED.swap(0, Relaxed),
        FEATURES.load(Relaxed),
        COPIES_MADE.load(Relaxed),
    );
}

#[cfg(test)]
mod tests {
    use super::{Arc, AtomicBool, COPY_SLOTS, CopySlot, continuous_interval, copy_slot, dlss_status, recent_presents};

    #[test]
    fn viewport_pose_puts_the_eye_at_the_origin_and_forward_on_positive_z() {
        let (sin, cos) = 0.6f32.sin_cos();
        let camera = super::Camera {
            matrix: [[cos, sin, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [sin, -cos, 0.0, 0.0], [10.0, -20.0, 5.0, 1.0]],
            near: 0.1, far: 5000.0, fov_degrees: 50.0, aspect: 2.4,
        };
        let fov = 50f32.to_radians();
        let (rotation, position, scale) = super::pose_of(&camera, [5000.0, 0.1], fov).unwrap();
        let lh = crate::rrhit::GpuCamera::from_rh_pose(rotation, position, scale).unwrap().world_to_view_lh;
        let at = |p: [f32; 3]| -> [f32; 3] { std::array::from_fn(|j| (0..3).map(|i| p[i] * lh[i][j]).sum::<f32>() + lh[3][j]) };
        assert!(at(position).iter().all(|v| v.abs() < 1e-4));
        // One unit ahead is against the record's `back` row; one unit right is along its first.
        let ahead = at([10.0 - sin, -20.0 + cos, 5.0]);
        assert!(ahead[0].abs() < 1e-4 && ahead[1].abs() < 1e-4 && (ahead[2] - 1.0).abs() < 1e-4, "{ahead:?}");
        let right = at([10.0 + cos, -20.0 + sin, 5.0]);
        assert!((right[0] - 1.0).abs() < 1e-4 && right[2].abs() < 1e-4, "{right:?}");
        assert!((scale[1] / scale[0] - 2.4).abs() < 1e-4);
        assert!(super::pose_of(&camera, [5000.0, 0.1], fov * 1.1).is_none(), "another lens");
    }

    #[test]
    fn stretched_teardown_retires_once_and_preserves_in_flight_references() {
        let in_flight = Arc::new(7);
        let mut cache = Some((in_flight.clone(), [3840, 2160], 28));
        let mut retired = Vec::new();
        super::retire_stretched(&mut cache, |picture| retired.push(picture));
        assert!(cache.is_none());
        super::retire_stretched(&mut cache, |_| panic!("retired twice"));
        assert_eq!(retired.len(), 1);
        assert!(Arc::ptr_eq(&retired[0], &in_flight));
        drop(retired);
        assert_eq!(Arc::strong_count(&in_flight), 1);
    }

    // Streamline may take what it is given out of its state of rest on a
    // compute queue, which knows no pixel shader state.
    #[test]
    fn what_streamline_reads_rests_where_any_queue_takes_it() {
        use super::*;
        for rest in [INPUT_REST, HUDLESS_REST] {
            assert_ne!(rest.0 & D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE.0, 0);
            assert_eq!(rest.0 & D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE.0, 0);
        }
        // The present copies a warped picture out of it as it rests.
        assert_ne!(HUDLESS_REST.0 & D3D12_RESOURCE_STATE_COPY_SOURCE.0, 0);
    }

    #[test]
    fn resize_requires_both_owners_before_any_commit() {
        use super::{Finished, ResizeError, preflight, retire_completed};
        use std::time::{Instant, Duration};
        let now = Instant::now();
        for (sent, seen, error) in [
            ([7, 7], [7, 6], ResizeError::TimedOut([7, 6])),
            ([7, 7], [6, 7], ResizeError::TimedOut([6, 7])),
            ([7, 7], [u64::MAX, 6], ResizeError::Removed(0)),
            ([7, 7], [7, u64::MAX], ResizeError::Removed(1)),
            ([0, 0], [u64::MAX, 0], ResizeError::Removed(0)),
            ([0, 7], [0, 6], ResizeError::TimedOut([0, 6])),
            ([7, 0], [6, 0], ResizeError::TimedOut([6, 0])),
        ] {
            let mut holds = vec![(7, Arc::new(7))];
            let weak = Arc::downgrade(&holds[0].1);
            let mut commit = |done: [Finished; 2]| retire_completed(&mut holds, done[0]);
            let first = preflight(sent, now, || now, || seen, |_| panic!()).map(&mut commit);
            assert_eq!(first, Err(error));
            assert!(weak.upgrade().is_some());
            preflight(sent, now, || now, || [7, 8], |_| panic!()).map(commit).unwrap();
            assert!(weak.upgrade().is_none());
        }
        for sent in [[0, 0], [0, 7], [7, 0], [7, 7]] {
            assert_eq!(preflight(sent, now, || now, || sent, |_| panic!()), Ok(sent.map(Finished)));
        }
        let t = std::cell::Cell::new(now);
        let deadline = now + Duration::from_micros(250);
        let mut sleeps = Vec::new();
        let done = preflight([7, 7], deadline, || t.get(),
            || [7, if t.get() == deadline { 7 } else { 6 }],
            |d| { sleeps.push(d.as_micros()); t.set(t.get() + d); });
        assert_eq!(sleeps, [200, 50]);
        assert_eq!(done, Ok([Finished(7); 2]));
    }

    #[test]
    fn stopped_lists_drain_once_before_nonblocking_pool_trim() {
        use super::{completion, next_signal, retire_completed, trim_copies, Relaxed};
        use std::sync::Mutex;
        let retry = AtomicBool::new(true);
        let pair = Arc::new(7);
        let pool = Mutex::new(vec![pair.clone()]);
        let mut retiring = vec![(7, pair.clone())];
        let weak = Arc::downgrade(&pair);
        for value in [6, 6, u64::MAX, 7, 7, 8] {
            if let Some(done) = completion(value) {
                retire_completed(&mut retiring, done);
                assert_eq!(done.0 >= 7, retiring.is_empty());
            } else {
                assert_eq!(retiring.len(), 1);
            }
            trim_copies(&pool, &retry, || true);
            assert!(retry.load(Relaxed));
        }
        drop(pair);
        let guard = pool.lock().unwrap();
        trim_copies(&pool, &retry, || panic!());
        assert!(retry.load(Relaxed));
        drop(guard);
        trim_copies(&pool, &retry, || false);
        assert!(weak.upgrade().is_some());
        trim_copies(&pool, &retry, || true);
        assert!(weak.upgrade().is_none());
        assert!(!retry.load(Relaxed));
        assert_eq!(next_signal(6), Some(7));
        assert_eq!(next_signal(u64::MAX - 1), None);
        assert_eq!(next_signal(u64::MAX), None);
    }

    #[test]
    fn transitions_and_shared_only_capture_preserve_live_readers() {
        use super::{Generator, keep_inputs, selected};
        for generator in Generator::BOTH {
            assert_eq!(selected((generator, 0)), None);
            assert_eq!(selected((generator, 1)), Some(generator));
            for requested in [0, 1] {
                assert!(keep_inputs(true, 0, true, requested));
                assert!(!keep_inputs(true, 0, false, requested));
                assert!(keep_inputs(false, 1, false, requested));
                assert_eq!(keep_inputs(false, 0, false, requested), requested > 0);
            }
        }
    }

    #[test]
    fn stale_success_or_miss_cannot_overwrite_a_new_pose() {
        use super::{AtomicU64, Publication, Release, current_inputs, publish_current};
        use std::sync::Mutex;
        let epoch = AtomicU64::new(7);
        let pending = Mutex::new((None, None));
        let pool = Mutex::new(Vec::<u8>::new());
        let publish = |captured, key, pose| publish_current(&pending, &epoch, captured, || true, |state| {
            if key != 0 { state.0 = pose; }
            state.1 = pose;
            pose.is_none()
        });
        assert_eq!(publish(7, 1, Some(1)), Publication::Accepted { cut: false });
        {
            let mut queue = pending.lock().unwrap();
            epoch.fetch_add(1, Release);
            *queue = (None, None);
        }
        assert_eq!(publish(8, 2, Some(2)), Publication::Accepted { cut: false });
        assert!(current_inputs(&pool, &epoch, 7).is_none());
        for (key, pose) in [(1, Some(1)), (1, None), (0, None)] {
            assert_eq!(publish(7, key, pose), Publication::Stale);
            assert_eq!(*pending.lock().unwrap(), (Some(2), Some(2)));
        }
        assert_eq!(publish(8, 0, None), Publication::Accepted { cut: true });
        assert_eq!(*pending.lock().unwrap(), (Some(2), None));
    }

    #[test]
    fn pacer_startup_is_cached_including_failure() {
        for result in [Ok(()), Err("no gameplay host"), Err("OS spawn error")] {
            let slot = std::sync::OnceLock::new();
            assert_eq!(super::start_worker(&slot, || result.map_err(str::to_owned)), result);
            assert_eq!(super::start_worker(&slot, || panic!()), result);
        }
    }

    #[test]
    fn pair_deadline_is_relative_to_actual_entry_even_when_present_blocks() {
        use super::{Cadence, Duration, Instant, Show};
        let us = Duration::from_micros;
        let t = Instant::now();
        for period in [33334, 25000, 16668] {
            for prep in [0, 6000, 9000] {
                let mut cadence = Cadence::default();
                assert_eq!(cadence.arrive(t, true), None);
                assert!(!cadence.permit(t, false));
                let entry = t + us(period + prep);
                assert_eq!(cadence.arrive(t + us(period), true), Some(us(period)));
                assert!(cadence.permit(entry, false));
                for block in [0, period / 2, period / 2 + 2000] {
                    let show = Show::Called { entered: entry, returned: entry + us(block), hr: 0 };
                    let due = show.due(us(period)).unwrap();
                    assert_eq!(due - entry, us(period / 2));
                    if period == 16668 && prep == 9000 { assert_eq!(due - (t + us(period)), us(17334)); }
                    assert_eq!(due.saturating_duration_since(entry + us(block)), us((period / 2).saturating_sub(block)));
                    cadence.kept = Some(due);
                    cadence.paired = true;
                    assert!(!cadence.permit(due, false));
                    assert!(!cadence.permit(due + us(period / 2), true));
                    assert!(cadence.permit(entry + us(period), false));
                    assert!(!cadence.permit(due + us(period), false));
                }
            }
        }
    }

    #[test]
    fn pause_focus_and_recovery_reseed_the_estimate() {
        use super::{Cadence, Duration, Instant};
        let mut c = Cadence::default();
        let t = Instant::now();
        let ms = Duration::from_millis;
        assert_eq!(c.arrive(t, true), None);
        assert_eq!(c.arrive(t + ms(20), true), Some(ms(20)));
        assert_eq!(c.arrive(t + ms(50), true), Some(ms(30)));
        // 75/25: (20 * 3 + 30) / 4.
        assert_eq!(c.interval, Some(Duration::from_micros(22_500)));
        assert_eq!(c.arrive(t + ms(151), true), None);
        assert_eq!(c.interval, None);
        assert_eq!(c.arrive(t + ms(152), true), Some(ms(1)));
        assert_eq!(c.interval, Some(ms(4)));
        assert_eq!(c.arrive(t + ms(153), false), None);
        assert_eq!(c.arrive(t + ms(200), true), None);
        assert_eq!(c.arrive(t + ms(216), true), Some(ms(16)));
        assert_eq!(c.interval, Some(ms(16)));
    }

    #[test]
    fn kept_retries_only_before_a_call_and_never_creates_a_failed_pair() {
        use super::{Duration, Instant, Show, deliver_kept};
        let t = Instant::now();
        for hr in [-1, 0, 1] {
            let mut calls = 0;
            let show = deliver_kept(true, || {
                calls += 1;
                Show::Called { entered: t, returned: t, hr }
            });
            assert_eq!(calls, 1);
            assert_eq!(show.due(Duration::from_millis(20)).is_some(), hr == 0);
        }
        for paired in [true, false] {
            let mut calls = 0;
            let show = deliver_kept(paired, || { calls += 1; Show::NotSubmitted });
            assert_eq!(calls, if paired { 2 } else { 1 });
            assert!(show.due(Duration::from_millis(20)).is_none());
        }
    }

    #[test]
    fn guide_copy_brackets_queue_specific_srvs_on_the_recording_list() {
        use crate::barriers::{ACCESS_SHADER_RESOURCE, holds, resolve_subresource_layout};
        let shape = [2, 2, 2];
        let entries = [([1, 0, 0, 0, 0, 0], 21), ([7, 0, 0, 0, 0, 0], 27)];
        let mut changes = Vec::new();
        super::guide_transitions(
            shape,
            |i| resolve_subresource_layout(shape, if i < 4 { 19 } else { 25 }, entries, i),
            |sub, layout| changes.push((sub[0], layout)),
        ).unwrap();
        assert_eq!(changes, [(1, 21), (7, 27)]);
        assert!(changes.iter().all(|&(_, layout)| holds(layout, ACCESS_SHADER_RESOURCE)));
    }

    #[test]
    fn frame_history_ignores_the_old_camera_on_reset_then_resumes_motion() {
        use super::View;
        let translation = |x| [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [x, 0.0, 0.0, 1.0]];
        let camera = |x: f64| View {
            to_world: translation(x),
            from_world: translation(-x),
            to_clip: translation(0.0),
            from_clip: translation(0.0),
            near: 0.1,
            far: 100.0,
            fov: 1.0,
            aspect: 1.0,
        };
        let mut constants = crate::streamline::Constants::default();
        let mut earlier = None;
        for (x, requested, expected_reset, motion) in [
            (2.0, false, true, 0.0),
            (5.0, false, false, 3.0),
            (90.0, true, true, 0.0),
            (91.0, false, false, 1.0),
        ] {
            let current = camera(x);
            assert_eq!(current.set_history(&mut constants, earlier.as_ref(), requested), expected_reset);
            assert_eq!(constants.reset, u8::from(expected_reset));
            assert_eq!(constants.clip_to_prev_clip, super::single(&translation(motion)));
            assert_eq!(constants.prev_clip_to_clip, super::single(&translation(-motion)));
            earlier = Some(current);
        }
    }

    #[test]
    fn rotating_guide_pairs_reuse_metadata_without_allocating_or_retaining_textures() {
        let mut cache = [const { None }; 4];
        let depth = Arc::new(1);
        let vectors = [Arc::new(2), Arc::new(3), Arc::new(4)];
        let mut queries = 0;
        let (_, allocations) = crate::pacing::counting::allocations(|| {
            for v in vectors.iter().cycle().take(120) {
                let (descs, distinct) = super::guide_pair(&mut cache, &depth, v, || {
                    queries += 1;
                    let mut descs = [super::D3D12_RESOURCE_DESC::default(); 2];
                    descs[1].Width = **v;
                    (descs, true)
                });
                assert!(distinct);
                assert_eq!(descs[1].Width, **v);
            }
        });
        assert_eq!((queries, allocations), (3, 0));
        assert_eq!(Arc::strong_count(&depth), 1);
        let old = Arc::downgrade(&depth);
        drop(depth);
        assert!(old.upgrade().is_none());
        let (_, distinct) = super::guide_pair(&mut cache, &vectors[0], &vectors[0], || {
            (Default::default(), false)
        });
        assert!(!distinct);
    }

    #[test]
    fn nr_snapshot_pins_the_slot_after_fg_takes_the_same_submission() {
        let pool = [Arc::new(7)];
        let mut slot = Some(Some(pool[0].clone()));
        let snapshot = super::read_nr(&mut slot, true, |pair| Some(pair.clone())).unwrap();
        let fg = slot.take().flatten().unwrap();
        assert!(Arc::ptr_eq(&fg, &snapshot));
        drop(fg);
        assert_eq!(copy_slot(&pool, |_| true), Some(CopySlot::New));
        drop(snapshot);
        assert_eq!(copy_slot(&pool, |_| true), Some(CopySlot::Reuse(0)));
    }

    #[test]
    fn nr_preserves_warp_only_inputs_and_explicit_misses() {
        for value in [Some(7), None] {
            let mut slot = Some(value);
            assert_eq!(super::read_nr(&mut slot, true, |i| Some(*i)), value);
            assert_eq!(slot, Some(value));
            assert_eq!(super::read_nr(&mut slot, false, |i| Some(*i)), value);
            assert_eq!(slot, None);
            assert_eq!(super::read_nr(&mut slot, false, |i| Some(*i)), None);
        }
    }

    #[test]
    fn distortion_field_and_warped_picture_are_paired() {
        use crate::framewarp::WarpPath::{FrameGeneration, RotationField};
        for recorded in [false, true] {
            assert!(!super::use_warped_picture(None, true, recorded));
            assert!(!super::use_warped_picture(Some(RotationField), false, recorded));
            assert!(!super::use_warped_picture(Some(FrameGeneration), false, recorded));
            assert!(super::use_warped_picture(Some(FrameGeneration), true, recorded));
            assert_eq!(super::use_warped_picture(Some(RotationField), true, recorded), recorded);
        }
    }

    #[test]
    fn dlss_support_status_fits_f10_and_preserves_other_failures() {
        // settings/menu.rs reserves one column at each edge of its 76-column panel.
        for code in [2, 3, 4, 6, 7, 42, i32::MIN, i32::MAX] {
            let why = format!("DLSS: {}", crate::streamline::support_error(code));
            let text = super::unavailable_status(&why);
            assert!(text.starts_with(&format!("DLSS error {code} - ")));
            assert!(text.chars().count() <= 74, "{text}");
            assert!(super::unavailable_status(&format!("{why}; FSR: missing")).ends_with("; FSR: missing."));
        }
        for why in ["FSR: missing", "DLSS: no camera", "DLSS: no camera; FSR: missing"] {
            assert_eq!(super::unavailable_status(why), format!("Not there: {why}."));
        }
    }

    #[test]
    fn abandoned_recording_cannot_clear_or_replay_inputs_after_pointer_reuse() {
        use super::{This, discard_pending, record_pending, submit_pending};
        let ids = [0u32; 2];
        let [a, b]: [This; 2] = ids.each_ref().map(|id| std::ptr::from_ref(id).cast());
        for stale in [None, Some("discarded")] {
            let mut pending = Vec::new();
            record_pending(&mut pending, a as usize, stale);
            record_pending(&mut pending, b as usize, Some("valid"));
            discard_pending(&mut pending, a as usize);
            let mut seen = Vec::new();
            submit_pending(&mut pending, &[b, a], |input| seen.push(input));
            assert_eq!(seen, [Some("valid")]);
        }
    }

    #[test]
    fn frame_history_recovers_after_a_missed_copy_with_one_reset() {
        use super::{This, carry_reset, discard_pending, record_pending, submit_pending};

        let ids = [0u32; 2];
        let [a, b]: [This; 2] = ids.each_ref().map(|id| std::ptr::from_ref(id).cast());
        // The bool represents the input's reset flag, without GPU resources.
        let mut pending = Vec::new();
        let record = |p: &mut Vec<(usize, Option<bool>)>, list: This, mut next: Option<bool>| {
            let key = list as usize;
            let prior = p.iter_mut().find(|(k, _)| *k == key).map(|(_, input)| input);
            carry_reset(prior, &mut next, |flag| flag);
            record_pending(p, key, next);
        };
        let present = |p: &mut Vec<(usize, Option<bool>)>, lists: &[This]| {
            let mut submitted: Option<Option<bool>> = None;
            for list in lists {
                submit_pending(p, std::slice::from_ref(list), |mut input| {
                    carry_reset(submitted.as_mut(), &mut input, |flag| flag);
                    submitted = Some(input);
                });
            }
            submitted.flatten()
        };
        for previous in [None, Some(true), Some(false)] {
            for same in [true, false] {
                record(&mut pending, a, previous);
                record(&mut pending, if same { a } else { b }, Some(false));
                assert_eq!(present(&mut pending, &[a, b]), Some(previous.unwrap_or(true)));
                record(&mut pending, b, Some(false));
                assert_eq!(present(&mut pending, &[b]), Some(false));
            }
        }
        record(&mut pending, a, None);
        discard_pending(&mut pending, a as usize);
        record(&mut pending, a, Some(false));
        assert_eq!(present(&mut pending, &[a]), Some(false));
        record(&mut pending, a, Some(true));
        record(&mut pending, b, None);
        assert_eq!(present(&mut pending, &[a, b]), None);
        let others = [0u32; COPY_SLOTS];
        record(&mut pending, a, None);
        for id in &others {
            record(&mut pending, std::ptr::from_ref(id).cast(), Some(false));
        }
        record(&mut pending, b, Some(false));
        assert_eq!(present(&mut pending, &[a, b]), Some(true));
        assert_eq!(pending.len(), COPY_SLOTS);
        record(&mut pending, a, None);
        record(&mut pending, b, Some(false));
        assert_eq!(present(&mut pending, &[b, a]), None);
    }

    #[test]
    fn missed_upscale_invalidates_only_the_matching_submission() {
        use super::{This, record_pending, submit_pending};

        // Only addresses are compared. No command list or GPU resources are needed.
        let ids = [0u32; 3];
        let [a, b, unrelated]: [This; 3] = ids.each_ref().map(|id| std::ptr::from_ref(id).cast());
        let mut pending = Vec::new();
        let mut submitted = Some("previous");
        record_pending(&mut pending, a as usize, Some("stale"));
        record_pending(&mut pending, b as usize, Some("other"));
        record_pending(&mut pending, a as usize, None);
        submit_pending(&mut pending, &[unrelated], |input| submitted = input);
        assert_eq!(submitted, Some("previous"));
        submit_pending(&mut pending, &[b], |input| submitted = input);
        assert_eq!(submitted, Some("other"));
        submit_pending(&mut pending, &[a], |input| submitted = input);
        assert_eq!(submitted, None);
        assert!(pending.is_empty());

        // A later success on the same list supersedes a miss. Submission order wins.
        record_pending(&mut pending, a as usize, None);
        record_pending(&mut pending, a as usize, Some("recovered"));
        record_pending(&mut pending, b as usize, None);
        let mut events = Vec::new();
        submit_pending(&mut pending, &[b, a, b], |input| events.push(input));
        assert_eq!(events, [None, Some("recovered")]);
        assert!(pending.is_empty());
    }

    #[test]
    fn dlss_status_separates_configured_and_reported_frames() {
        assert_eq!(dlss_status(3, 1, None), "DLSS: taken at the title's next present. 4x requested, cap 2x.");
        let mut seen = 0;
        assert!(dlss_status(1, 3, Some(seen)).contains("waiting for samples"));
        // A reported 1 stays 1 even during F9's five-present grace period.
        for _ in 0..5 {
            seen = recent_presents(seen, true, Some((0, 1, 1)));
        }
        assert_eq!(dlss_status(1, 3, Some(seen)), "DLSS 2x configured, recent average 1.0x.");
        assert_eq!(
            dlss_status(3, 1, Some(seen)),
            "DLSS 2x configured, recent average 1.0x. 4x requested, cap 2x."
        );
        for _ in 0..4 {
            seen = recent_presents(seen, true, Some((0, 2, 1)));
        }
        assert!(dlss_status(1, 3, Some(seen)).ends_with("1.5x."));
        for _ in 0..4 {
            seen = recent_presents(seen, true, Some((0, 2, 1)));
        }
        assert!(dlss_status(1, 3, Some(seen)).ends_with("2.0x."));
    }

    #[test]
    fn reset_present_is_discarded_when_its_count_arrives() {
        let skip = AtomicBool::new(false);
        let mut history = 0;
        for (reset, count, expected) in [(false, 3, 3), (true, 3, 0), (false, 1, 0), (false, 3, 3)] {
            history = recent_presents(history, continuous_interval(&skip, reset), Some((0, count, 3)));
            assert_eq!(history, expected);
        }
    }

    #[test]
    fn dlss_status_discards_stale_and_unavailable_counts() {
        let prior = recent_presents(0, true, Some((0, 4, 3)));
        assert!(dlss_status(3, 3, Some(prior)).ends_with("4.0x."));
        assert_eq!(recent_presents(prior, false, Some((0, 4, 3))), 0);
        for invalid in [None, Some((1, 2, 1)), Some((0, 0, 1)), Some((0, u32::MAX, 1))] {
            assert_eq!(recent_presents(prior, true, invalid), 0);
        }
    }

    #[test]
    fn input_copy_pool_uses_only_idle_slots() {
        let pool: Vec<_> = (0..COPY_SLOTS).map(Arc::new).collect();
        let mut in_flight = pool.clone();
        assert_eq!(copy_slot(&pool[..COPY_SLOTS - 1], |_| true), Some(CopySlot::New));
        assert_eq!(copy_slot(&pool, |_| true), None);

        let last = COPY_SLOTS - 1;
        in_flight.pop();
        assert_eq!(copy_slot(&pool, |&key| key == last), Some(CopySlot::Reuse(last)));
        assert_eq!(copy_slot(&pool, |&key| key == 0), Some(CopySlot::Replace(last)));
    }

    #[test]
    fn pairs_in_turn_take_the_one_written_longest_ago() {
        // Shape and number of the last write.
        let pool = [(1, 5), (1, 4), (2, 1), (1, 0)].map(|pair: (u32, u64)| Arc::new(pair));
        let turn = |pairs: usize, shape| super::in_turn(&pool[..pairs], |pair| pair.0 == shape, |pair| pair.1);
        assert_eq!(turn(1, 1), None, "a second pair is made first");
        assert_eq!(turn(2, 1), Some(1));
        assert_eq!(turn(4, 1), Some(1), "one written on another queue is not taken by order");
        assert_eq!(turn(4, 2), None);
    }

    #[test]
    fn ema_75_25_damps_single_frame_spike_and_settles_quickly() {
        use super::{Duration, smooth_interval};
        let steady = Duration::from_micros(33_300);
        let after_spike = smooth_interval(steady, Duration::from_millis(90));
        // (33.3 * 3 + 90) / 4 = 47.475 ms (61.65 ms under 50/50).
        assert!(after_spike >= Duration::from_micros(47_400) && after_spike <= Duration::from_micros(47_600), "{after_spike:?}");
        let mut cur = after_spike;
        for _ in 0..8 {
            cur = smooth_interval(cur, steady);
        }
        assert!(cur.abs_diff(steady) < Duration::from_millis(2), "{cur:?}");
    }

    #[test]
    fn fg_spin_us_parses_default_and_clamps_range() {
        use super::parse_fg_spin_us;
        assert_eq!(parse_fg_spin_us(None), 500);
        assert_eq!(parse_fg_spin_us(Some("")), 500);
        assert_eq!(parse_fg_spin_us(Some("bad")), 500);
        assert_eq!(parse_fg_spin_us(Some(" 0 ")), 0);
        assert_eq!(parse_fg_spin_us(Some("125")), 125);
        assert_eq!(parse_fg_spin_us(Some("1200")), 500);
        assert_eq!(parse_fg_spin_us(Some("99999")), 500);
    }

    #[test]
    fn sl_tag_drop_grace_parses_safely_with_a_conservative_default() {
        use super::parse_tag_drop_grace;
        // Off by default: a held present reaches Streamline without this
        // frame's depth and motion vector tags.
        assert_eq!(parse_tag_drop_grace(None), 0);
        assert_eq!(parse_tag_drop_grace(Some("0")), 0);
        assert_eq!(parse_tag_drop_grace(Some(" 2 ")), 2);
        assert_eq!(parse_tag_drop_grace(Some("99")), 8);
        assert_eq!(parse_tag_drop_grace(Some("x")), 0);
    }

    #[test]
    fn missing_depth_or_vectors_switch_dlssg_off_by_default() {
        use super::{TagDrop, decide_tag_drop, parse_tag_drop_grace};
        let grace = parse_tag_drop_grace(None);
        // DLSS-G on, a Reflex frame, but no tagged depth/MV: never held on, so
        // Streamline's present never looks for tags that were not given.
        for streak in [0, 1, 7] {
            assert!(!decide_tag_drop(true, true, streak, grace).hold_on, "streak {streak}");
        }
        assert_eq!(decide_tag_drop(false, true, 0, grace), TagDrop { hold_on: false, next_streak: 1 });
    }

    #[test]
    fn dlssg_rearms_only_after_tagged_presents_follow_an_untagged_one() {
        use super::{SL_REARM_AFTER_UNTAGGED, rearm_wait};
        // An untagged present arms the wait; each tagged one after it stays off
        // until the wait has run out, then DLSS-G is on again.
        let mut wait = SL_REARM_AFTER_UNTAGGED;
        let mut held = 0;
        while let (true, next) = rearm_wait(wait) {
            held += 1;
            wait = next;
        }
        assert_eq!(held, SL_REARM_AFTER_UNTAGGED);
        assert_eq!(rearm_wait(0), (false, 0));
        // Frames that come with and without inputs in turn never re-arm.
        let mut toggles = 0;
        let mut on = false;
        let mut wait = 0;
        for tagged in (0..60).map(|i| i % 2 == 0) {
            let now_on = if tagged {
                let (off, next) = rearm_wait(wait);
                wait = next;
                !off
            } else {
                wait = SL_REARM_AFTER_UNTAGGED;
                false
            };
            toggles += u32::from(now_on != on);
            on = now_on;
        }
        assert!(toggles <= 2, "{toggles} slDLSSGSetOptions toggles across alternating frames");
    }

    #[test]
    fn running_pool_releases_only_idle_stale_or_surplus_copies() {
        use super::{KEEP_IDLE_COPIES, surplus_copies};
        // (idle, shape): two in use at shape 1, idle ones at shapes 1 and 0.
        let pool = [(false, 1), (true, 0), (true, 1), (true, 1), (false, 1), (true, 1), (true, 1), (true, 0)];
        // A stale shape goes even without pressure; the current one stays.
        assert_eq!(surplus_copies(&pool, false).as_slice(), &[1, 7]);
        // Under pressure only KEEP_IDLE_COPIES idle pairs of the current shape stay.
        let under = surplus_copies(&pool, true);
        assert_eq!(under.as_slice(), &[1, 6, 7]);
        let kept_idle = pool.iter().enumerate().filter(|(i, (idle, _))| *idle && !under.contains(i)).count();
        assert_eq!(kept_idle, KEEP_IDLE_COPIES);
        // Pairs in use are never named, and with none in use no shape is stale.
        assert!(surplus_copies(&[(false, 0), (false, 1)], true).is_empty());
        assert!(surplus_copies(&[(true, 0), (true, 1)], false).is_empty());
    }

    #[test]
    fn a_present_after_a_stall_resets_dlssg_history() {
        use super::{SL_STALL_US, stalled};
        use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
        for hitches in [false, true] {
            let stalled = |previous, now| stalled(&AtomicU64::new(0), hitches, previous, now);
            assert!(!stalled(0, 5_000_000), "the first present has nothing to stall from");
            assert!(!stalled(1_000, 1_000 + 16_667));
            assert!(!stalled(1_000, 1_000 + SL_STALL_US));
            assert!(stalled(1_000, 1_000 + SL_STALL_US + 1));
            assert!(!stalled(5_000, 1_000), "a clock that went back is not a stall");
        }
        // One step after the other, in microseconds: what is a stall, and the usual step behind it.
        let run = |hitches, steps: &[(u64, bool, u64)]| {
            let (usual, mut now) = (AtomicU64::new(0), 1);
            for &(step, stall, after) in steps {
                let was = now;
                now += step;
                assert_eq!(stalled(&usual, hitches, was, now), stall, "{step}");
                assert_eq!(usual.load(Relaxed), after, "{step}");
            }
        };
        run(true, &[
            (16_000, false, 16_000),
            (48_000, false, 20_000),
            (60_001, true, 0),
            // The new rate is the usual one from here.
            (40_000, false, 40_000),
            (100_000, false, 47_500),
            (100_001, true, 0),
            (200_000, true, 0),
            // The frame that catches up is no measure for the next.
            (1_100, false, 0),
            (28_000, false, 28_000),
            (2_000, false, 28_000),
            (84_001, true, 0),
        ]);
        run(false, &[(16_000, false, 16_000), (99_000, false, 26_375), (100_001, true, 0)]);
    }

    #[test]
    fn sl_tag_drop_grace_holds_dlssg_on_across_short_drops_only() {
        use super::{TagDrop, decide_tag_drop};
        // Grace 2: the first two untagged presents hold DLSS-G on, the third switches it off.
        assert_eq!(decide_tag_drop(true, true, 0, 2), TagDrop { hold_on: true, next_streak: 1 });
        assert_eq!(decide_tag_drop(true, true, 1, 2), TagDrop { hold_on: true, next_streak: 2 });
        assert_eq!(decide_tag_drop(true, true, 2, 2), TagDrop { hold_on: false, next_streak: 3 });
        // Grace 0 (legacy): off at the first.
        assert!(!decide_tag_drop(true, true, 0, 0).hold_on);
        // Never turned on from off, and never held without a Reflex frame.
        assert!(!decide_tag_drop(false, true, 0, 8).hold_on);
        assert_eq!(decide_tag_drop(true, false, 1, 8), TagDrop { hold_on: false, next_streak: 0 });
        // The streak saturates.
        assert_eq!(decide_tag_drop(true, true, u32::MAX, 8).next_streak, u32::MAX);
    }

    #[test]
    fn color_buffers_hdr_follows_the_picture_format() {
        use super::color_buffers_hdr;
        use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R8G8B8A8_UNORM};
        assert!(color_buffers_hdr(DXGI_FORMAT_R16G16B16A16_FLOAT));
        assert!(!color_buffers_hdr(DXGI_FORMAT_R8G8B8A8_UNORM));
    }
}
