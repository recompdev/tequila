//! DLSS Ray Reconstruction: what it wants to know besides the picture, found in what the engine draws, and brought into the shape it takes.
//!
//! The model that makes the picture large takes the noise out of traced light as well if it knows the surfaces: their colours, the way they face,
//! how rough they are, how far away what they mirror is, and the camera. The engine has all that, and nothing but its programs says where:
//!
//! * the **surfaces** are the last six targets bound at once with the depth texture the picture has, by their formats ([`SURFACES`]);
//! * the **camera** is in the constants of the draw that writes how everything moved, or of the dispatches that trace what is mirrored ([`View`]);
//! * **what is mirrored** is copied where the engine lays its reflections over those before ([`super::rr_hit`]).
//!
//! Recorders tell of those ([`targets`], [`Recorder::tell_of_rays`]); [`find`] takes what fits the picture that is to be made. Without surfaces, which
//! is said once, DLSS makes the picture alone. From Darner's `dlss/rr.rs` and Tequila's `rr.rs`, `rr/convert.rs`, `rrdecode.rs` (GPL-3.0-or-later).
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::dlss::{GONE, held};
use super::dlss_inputs::{self, Masks};
use super::engine::Pipe;
use super::layouts::Bound;
use super::passes::{Is, Pass, plain, texture, turn};
use super::recorder::{Recorder, Renderer};
use super::records::Says;
use super::textures::Tex;
use crate::title::get;

static ASKED: AtomicBool = AtomicBool::new(false);
static THERE: AtomicBool = AtomicBool::new(false);
static GIVEN_UP: AtomicBool = AtomicBool::new(false);

/// The player wants it, or not any more.
pub(crate) fn ask(on: bool) {
    ASKED.store(on, Relaxed);
}

static MODEL: AtomicU32 = AtomicU32::new(0);

/// The model the player wants, by the library's number (0: its own choice).
pub(crate) fn ask_model(model: u32) {
    MODEL.store(model, Relaxed);
}

pub(super) fn model() -> u32 {
    MODEL.load(Relaxed)
}

/// Whether the library has it for this card (`why`: what it says otherwise).
pub(super) fn offered(there: bool, why: &str) {
    THERE.store(there, Relaxed);
    if there {
        tracing::info!("Ray Reconstruction: to be had");
    } else {
        tracing::info!("Ray Reconstruction: not to be had ({why})");
    }
}

/// The player wants it, whether or not it is to be had.
pub(super) fn asked() -> bool {
    ASKED.load(Relaxed)
}

/// Whether it is to make the pictures.
#[inline]
pub(super) fn on() -> bool {
    ASKED.load(Relaxed) && THERE.load(Relaxed) && !GIVEN_UP.load(Relaxed) && !NO_ROOM.load(Relaxed)
}

/// The card has too little memory for it just now.
static NO_ROOM: AtomicBool = AtomicBool::new(false);
/// On a card with less than this what it needs does not fit beside generated pictures, nor while memory is short. (One of 10 GB has some 9.3 GiB for us.)
pub(super) const NEEDS_CARD: u64 = 19 << 29;
/// So long after that was so last it stays away: it is not to come and go.
const STAYS_AWAY_MS: u64 = 15_000;

/// Whether `LARP_RR_FORCE` keeps Ray Reconstruction on even on small cards.
pub(super) fn forced() -> bool {
    static FORCED: OnceLock<bool> = OnceLock::new();
    *FORCED.get_or_init(|| std::env::var("LARP_RR_FORCE").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")))
}

/// Whether Max Ray Tracing (`beer_rr`) can safely patch the title at startup:
/// on cards below [`NEEDS_CARD`] Ray Reconstruction steps aside under frame
/// generation or VRAM pressure, which would leave raw rays without a denoiser.
pub(super) fn enough_card_for_raw(room: u64, forced: bool) -> bool {
    forced || room == 0 || room >= NEEDS_CARD
}

/// Whether there is no room for it: `was` and `last` (when that was so last, in milliseconds) from the look before.
fn no_room(room: u64, generates: bool, short: bool, was: bool, now: u64, last: u64) -> (bool, u64) {
    if room != 0 && room < NEEDS_CARD && (generates || short) { (true, now) } else { (was && now.saturating_sub(last) < STAYS_AWAY_MS, last) }
}

/// A frame ended, and so much of the card's memory is ours to use. On a small card Super Resolution and the engine's own filters take its place while
/// pictures are generated or memory is short. (`LARP_RR_FORCE=1`: never.) From Tequila's `rr.rs` (GPL-3.0-or-later).
pub(super) fn has_room(room: u64, short: bool) {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    static LAST: AtomicU64 = AtomicU64::new(0);
    if !ASKED.load(Relaxed) || !THERE.load(Relaxed) || room == 0 {
        return;
    }
    if forced() {
        return;
    }
    let now = BEGAN.get_or_init(Instant::now).elapsed().as_millis() as u64;
    let was = NO_ROOM.load(Relaxed);
    if room >= NEEDS_CARD && !was {
        return;
    }
    let generates = super::generate::wanted().is_ok_and(|n| n > 0);
    let (is, last) = no_room(room, generates, short, was, now, LAST.load(Relaxed));
    LAST.store(last, Relaxed);
    NO_ROOM.store(is, Relaxed);
    match (was, is) {
        (false, true) => tracing::info!(
            "Ray Reconstruction: {} MiB of the card's memory are less than it needs while {}: Super Resolution takes its place (LARP_RR_FORCE=1: it does not)",
            room >> 20,
            if generates { "pictures are generated" } else { "memory is short" }
        ),
        (true, false) => tracing::info!("Ray Reconstruction: there has been room for it for {} s: it is back", STAYS_AWAY_MS / 1000),
        _ => {}
    }
}

/// Which of the engine's own filters `LARP_TITLE_DENOISERS` leaves out: none unless it is said. Without them the model has rawer light to see, but
/// windows of cars take on red reflections, and pictures full of reflections take the card up to a third longer (Tequila's `run.rs`). What Ray
/// Reconstruction is told of the distance of mirrored light is their work too. So it can be switched at any time, and the engine stays as it is.
fn left_out(value: &str) -> [bool; 2] {
    let value = value.trim();
    [value == "0" || value.eq_ignore_ascii_case("reflections"), value == "0"]
}

/// Leaves them out: only at the start.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn filters_off(base: usize) {
    let Some(build) = larp_game::identify(crate::title::BUILD) else { return };
    let which = left_out(&std::env::var("LARP_TITLE_DENOISERS").unwrap_or_default());
    for p in [build.denoiser_filters, build.denoiser_histories].into_iter().zip(which).filter(|(_, off)| *off).flat_map(|(all, _)| all) {
        // SAFETY: by contract; the bytes are compared.
        match unsafe { larp_loader::patch(base + p.rva, p.expect, p.write) } {
            Ok(()) => tracing::info!("LARP_TITLE_DENOISERS: the engine's {}", p.name),
            Err(e) => tracing::warn!("LARP_TITLE_DENOISERS: the engine's filter stays ({} at +{:#x}): {e}", p.name, p.rva),
        }
    }
}

// ---- The camera ---------------------------------------------------------------------------------------------------------------------------

type Matrix = [[f32; 4]; 4];

/// The engine's camera, as its constants of 480 bytes have it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct View {
    /// From the world's axes to the camera's, and back.
    turned: Matrix,
    back: Matrix,
    eye: [f32; 3],
    /// By how much the picture is moved.
    jitter: [f32; 2],
    /// From the camera to the picture, which is not moved here.
    pub(super) projection: Matrix,
}

pub(super) const VIEW: usize = 480;

impl View {
    /// `None`: they are no camera's.
    pub(super) fn of(bytes: &[u8; VIEW]) -> Option<View> {
        let word = |i: usize| f32::from_le_bytes([bytes[4 * i], bytes[4 * i + 1], bytes[4 * i + 2], bytes[4 * i + 3]]);
        let block = |at: usize| -> Matrix { std::array::from_fn(|r| std::array::from_fn(|c| word(at + 4 * r + c))) };
        let (turned, mut projection, back) = (block(0), block(16), block(32));
        let along = |i: usize, j: usize| (0..3).map(|k| turned[i][k] * turned[j][k]).sum::<f32>();
        let axes = (0..3).all(|i| (0..3).all(|j| (along(i, j) - f32::from(u8::from(i == j))).abs() < 1e-3 && (turned[i][j] - back[j][i]).abs() < 1e-4));
        let last = [0.0, 0.0, 0.0, 1.0];
        let still = [&turned, &back].iter().all(|m| (0..3).all(|i| m[i][3] == 0.0) && m[3] == last);
        let offset = [word(48), word(49), word(50)];
        let numbers = offset.iter().chain(projection.iter().flatten()).all(|v| v.is_finite());
        if !(axes && still && numbers && projection[0][0] > 0.0 && projection[1][1] > 0.0 && projection[2][3] == -1.0 && projection[3][3] == 0.0) {
            return None;
        }
        let jitter = [projection[2][0], projection[2][1]];
        (projection[2][0], projection[2][1]) = (0.0, 0.0);
        Some(View { turned, back, eye: offset.map(|v| -v), jitter, projection })
    }

    /// From the world to the camera, with where it is.
    pub(super) fn of_world(&self) -> Matrix {
        let mut m = self.turned;
        for (axis, to) in m[3][..3].iter_mut().enumerate() {
            *to = -(0..3).map(|i| self.eye[i] * self.turned[i][axis]).sum::<f32>();
        }
        m
    }

    /// Its three axes in the world, right, up and back, with how it makes a picture and depth behind them.
    pub(super) fn lens(&self) -> [f32; 13] {
        let ([right, up, back, _], p) = (&self.back, &self.projection);
        let axis = |a: &[f32; 4], last: f32| [a[0], a[1], a[2], last];
        let mut all = [p[2][2]; 13];
        [axis(right, p[0][0]), axis(up, p[1][1]), axis(back, p[3][2])].iter().enumerate().for_each(|(i, row)| all[4 * i..4 * i + 4].copy_from_slice(row));
        all
    }

    /// Whether a picture drawn with it is moved by so many pixels.
    pub(super) fn moved(&self, jitter: [f32; 2], render: [u32; 2]) -> bool {
        (0..2).all(|a| (self.jitter[a] * render[a] as f32 * [-0.5, 0.5][a] - jitter[a]).abs() < 0.015)
    }
}

// ---- What recorders tell -------------------------------------------------------------------------------------------------------------------

/// The formats the surfaces' targets are seen in. The first has the colours, the second how smooth they are (red) and the way they face (the other
/// three), the third what they mirror head on, in a way
/// of its own (`shaders/guides.hlsl`). The engine draws its world into two sets of targets that differ in the fifth: with how things moved, and without.
const SURFACES: [[u32; 6]; 2] = [[29, 28, 28, 28, 34, 28], [29, 28, 28, 28, 28, 28]];
const COLOUR: u32 = 29;
const NUMBERS: u32 = 28;

struct Surfaces {
    frame: u64,
    depth: u32,
    size: [u32; 2],
    textures: [Weak<Tex>; 3],
}

struct Camera {
    frame: u64,
    depth: u32,
    size: [u32; 2],
    /// It is the one the picture is drawn with for sure, and not one of before.
    drawn: bool,
    view: View,
}

#[derive(Default)]
struct Told {
    surfaces: VecDeque<Surfaces>,
    cameras: VecDeque<Camera>,
}

static TOLD: Mutex<Told> = Mutex::new(Told { surfaces: VecDeque::new(), cameras: VecDeque::new() });

fn keep<T>(all: &mut VecDeque<T>, one: T) {
    if all.len() >= 32 {
        all.pop_front();
    }
    all.push_back(one);
}

fn size(tex: &Tex) -> [u32; 2] {
    [tex.title.width as u32, tex.title.height]
}

/// These are bound, seen in these formats, the colours first and depth behind them.
pub(super) fn targets(formats: &[u32], bound: &[Bound], frame: u64) {
    let count = SURFACES[0].len();
    if !SURFACES.iter().any(|of| formats == of) || bound.len() <= count {
        return;
    }
    let (all, depth) = (&bound[..count], &bound[count].tex);
    if !depth.depth() || all.iter().any(|b| size(&b.tex) != size(depth)) {
        return;
    }
    let one = Surfaces { frame, depth: depth.id, size: size(depth), textures: [0, 1, 2].map(|i| Arc::downgrade(&all[i].tex)) };
    let mut told = held(&TOLD);
    told.surfaces.retain(|s| s.depth != one.depth);
    keep(&mut told.surfaces, one);
}

/// The draw that writes how everything moved: its programs.
const MOVED: [u64; 2] = [0x4adc_feaa_24ae_6450, 0x9ab9_6b7a_002d_6ac8];
/// Dispatches that trace what is mirrored.
const TRACED: [u64; 2] = [0x7168_dd78_1ca7_efb9, 0xfd83_93c7_f4e0_e3da];
/// The engine's filters of traced light: a draw's program before its pixels, those of its pixels, and a dispatch.
const FILTERED: u64 = 0x66d4_8483_2187_660b;
const FILTERED_PIXELS: [u64; 2] = [0xb0b1_3939_3368_8a5a, 0x791a_92af_b55b_daf6];
const FILTERED_GROUPS: u64 = 0x6338_1c32_50b2_87fa;
/// Where depth is among what every program can read.
const DEPTH: (u8, u32) = (0, 94);

impl Recorder {
    /// The last draw or dispatch may be one of those that say something of the camera or of traced light.
    ///
    /// # Safety
    /// As [`Recorder::draw`], right behind it.
    pub(super) unsafe fn tell_of_rays(&mut self, pipe: Pipe) {
        let draw = pipe == Pipe::Graphics;
        let [compute, vertex, pixel] = self.hashes();
        // Where the camera's constants are, and whether its picture is the one that is drawn for sure.
        let (camera, drawn) = match (compute, vertex, pixel) {
            // SAFETY: the caller's.
            (Some(super::rr_hit::RESOLVE), ..) => return unsafe { self.keep_distance(pipe) },
            (Some(c), ..) if TRACED.contains(&c) => ((1, 18), false),
            (Some(FILTERED_GROUPS), ..) => ((1, 11), false),
            (None, Some(v), Some(p)) if [v, p] == MOVED || [p, v] == MOVED => ((1, 1), true),
            (None, Some(FILTERED), Some(p)) if FILTERED_PIXELS.contains(&p) => ((1, 12), false),
            _ => return,
        };
        // SAFETY: the caller's, all the way down.
        unsafe {
            let Some(Says::Constant { address, size: bytes }) = self.says(pipe, camera.0, camera.1) else { return };
            let r = self.shared();
            let mut constants = [0u8; VIEW];
            if (bytes as usize) < VIEW || !r.space.read(r.space.title_address(address), constants.as_mut_ptr(), VIEW as u64) {
                return;
            }
            let Some(view) = View::of(&constants) else { return };
            let depth = if drawn {
                self.bound_depth()
            } else {
                match self.says(pipe, DEPTH.0, DEPTH.1) {
                    Some(Says::Shader { resource, .. }) => r.textures.get(resource.object),
                    _ => None,
                }
            };
            let Some(depth) = depth else { return };
            let picture = if draw {
                let viewport: [u32; 6] = get(self.ctx() + super::engine::at::VIEWPORT);
                [viewport[2], viewport[3]].map(|v| f32::from_bits(v).round() as u32)
            } else {
                size(&depth)
            };
            keep(&mut held(&TOLD).cameras, Camera { frame: r.space.frames(), depth: depth.id, size: picture, drawn, view });
        }
    }
}

// ---- What there is for a picture ------------------------------------------------------------------------------------------------------------

/// What was told so many frames ago still counts: lists of a frame are recorded beside each other, and a picture may come before what is told of it.
const FRESH: u64 = 12;

/// The picture that is to be made.
#[derive(Clone, Copy)]
pub(super) struct Wanted<'a> {
    pub(super) render: [u32; 2],
    pub(super) jitter: [f32; 2],
    pub(super) depth: &'a Arc<Tex>,
    pub(super) vectors: &'a Arc<Tex>,
    /// It is of light, not of colours from 0 to 1; how things moved is as large as it is shown.
    pub(super) hdr: bool,
    pub(super) vectors_at_output: bool,
}

/// What there is for it.
pub(super) struct Found {
    pub(super) view: Option<View>,
    surfaces: [Arc<Tex>; 3],
    /// How far mirrored light went: ours, at home.
    mirrored: Option<(ID3D12Resource, DXGI_FORMAT, [u32; 2])>,
    pub(super) depth: Arc<Tex>,
}

impl Found {
    /// All that is read of the engine's.
    pub(super) fn textures(&self) -> impl Iterator<Item = &Arc<Tex>> {
        self.surfaces.iter()
    }
}

/// Why there is not enough for a picture, and how many frames ago there was, if the surfaces of then are still known.
#[derive(Debug)]
pub(super) struct Missing {
    why: String,
    pub(super) since: Option<u64>,
}

impl Missing {
    pub(super) fn why(&self) -> &str {
        &self.why
    }
}

impl<T: Into<String>> From<T> for Missing {
    fn from(why: T) -> Missing {
        Missing { why: why.into(), since: None }
    }
}

fn camera(told: &Told, w: &Wanted, now: u64) -> Option<View> {
    let fits = |c: &&Camera| c.depth == w.depth.id && c.size == w.render && now.abs_diff(c.frame) <= FRESH;
    let of = |ok: &dyn Fn(&&Camera) -> bool| told.cameras.iter().rev().filter(fits).find(ok).map(|c| c.view);
    let moved = |c: &&Camera| c.view.moved(w.jitter, w.render);
    // (One of the frame before is a frame off, and is better than a picture made another way in between.)
    of(&|c| c.drawn && moved(c)).or_else(|| of(&moved)).or_else(|| of(&|c| c.drawn)).or_else(|| of(&|_| true))
}

/// What there is for the picture at frame `now`; an error says what is missing.
fn look(told: &Told, w: &Wanted, now: u64) -> Result<Found, Missing> {
    if !w.hdr {
        return Err("the engine's picture is not one of light".into());
    }
    if w.vectors_at_output || size(w.vectors).iter().zip(w.render).any(|(s, r)| *s < r) {
        return Err("what the engine says of movement is of another size".into());
    }
    let surfaces = told.surfaces.iter().find(|s| s.depth == w.depth.id).ok_or("the engine's surfaces are not found")?;
    if surfaces.size != w.render {
        return Err(format!("the engine's surfaces are {:?}, the picture is {:?}", surfaces.size, w.render).into());
    }
    let since = now.abs_diff(surfaces.frame);
    if since > FRESH {
        return Err(Missing { why: "the engine draws no surfaces".into(), since: Some(since) });
    }
    let [a, b, c] = surfaces.textures.each_ref().map(Weak::upgrade);
    let textures = a.zip(b).zip(c).map(|((a, b), c)| [a, b, c]).ok_or("the engine's surfaces are gone")?;
    let view = camera(told, w, now);
    if view.is_none() {
        without("the engine's camera is not found: it goes on with the surfaces");
    }
    Ok(Found { view, surfaces: textures, mirrored: super::rr_hit::kept(w.depth.id, now), depth: w.depth.clone() })
}

/// The last frame in which the engine drew surfaces.
pub(super) fn surfaces_drawn() -> Option<u64> {
    held(&TOLD).surfaces.iter().map(|s| s.frame).max()
}

static USED: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU32 = AtomicU32::new(0);

/// What there is for a picture. Not enough: the log says why.
pub(super) fn find(r: &Renderer, wanted: &Wanted) -> Result<Found, Missing> {
    look(&held(&TOLD), wanted, r.space.frames()).inspect_err(|missing| without(&missing.why))
}

fn without(why: &str) {
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut said = held(&SAID);
    if said.len() < 20 && !said.iter().any(|s| s == why) {
        tracing::warn!("Ray Reconstruction: a picture without it or without a part of what it wants: {why}");
        said.push(why.to_owned());
    }
}

/// It made a picture.
pub(super) fn made() {
    FAILED.store(0, Relaxed);
    if USED.fetch_add(1, Relaxed) == 0 {
        tracing::info!("Ray Reconstruction: makes the pictures now");
    }
}

/// It refused one. After thirty in a row it is not asked any more.
pub(super) fn refused(why: &str) {
    without(why);
    if FAILED.fetch_add(1, Relaxed) + 1 >= 30 && !GIVEN_UP.swap(true, Relaxed) {
        tracing::warn!("Ray Reconstruction: given up until the game ends");
    }
}

// ---- The shape it takes ---------------------------------------------------------------------------------------------------------------------

const PROGRAM: &[u8] = include_bytes!("../../shaders/guides.dxil");
const WORDS: usize = 20;
const READS: u32 = 9;

/// Colours; what is mirrored head on; the way surfaces face and how rough they are; how far what they mirror is; where the picture of now counts.
const FORMATS: [DXGI_FORMAT; 5] =
    [DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16_FLOAT, DXGI_FORMAT_R8_UNORM];
type Made5 = [ID3D12Resource; 5];

/// What Ray Reconstruction is given beside the picture. All of them are at home.
pub(super) struct Guides {
    /// The first four of [`FORMATS`].
    pub(super) surfaces: [ID3D12Resource; 4],
    pub(super) mask: Option<ID3D12Resource>,
}

impl Guides {
    /// The first four as programs see them.
    pub(super) fn seen(&self) -> [super::passes::Seen<'_>; 4] {
        [0, 1, 2, 3].map(|i| (&self.surfaces[i], FORMATS[i]))
    }
}

/// What else the guides are made of.
pub(super) struct Beside<'a> {
    pub(super) color: &'a Arc<Tex>,
    /// The engine's masks: where light of its own is, and what is seen through.
    pub(super) masks: [Option<&'a Arc<Tex>>; 2],
    pub(super) planes: [f32; 2],
    pub(super) inverted: bool,
}

#[derive(Default)]
struct Made {
    pass: Option<Pass>,
    guides: Option<([u32; 2], Made5)>,
    /// Those that lists on their way may still use.
    left: Vec<(Instant, Made5)>,
}

// SAFETY: D3D12's objects are free-threaded.
unsafe impl Send for Made {}

static MADE: Mutex<Option<Made>> = Mutex::new(None);

/// Nobody makes guides any more: their memory goes back.
pub(super) fn forget_guides() {
    if let Some(all) = held(&MADE).as_mut() {
        all.left.retain(|(since, _)| since.elapsed() < GONE);
        all.left.extend(all.guides.take().map(|g| (Instant::now(), g.1)));
    }
}

/// Makes the program before a picture needs it.
pub(super) fn ahead(device: &ID3D12Device) -> Result<(), String> {
    let mut all = held(&MADE);
    let all = all.get_or_insert_default();
    if all.pass.is_none() {
        all.pass = Some(Pass::new(device, PROGRAM, WORDS as u32, READS, FORMATS.len() as u32)?);
    }
    Ok(())
}

// What the program is told is there ([`words`]'s last but one word).
const HAS_DISTANCE: u32 = 1;
const HAS_MASK: u32 = 1 << 1;
const HAS_DEPTH: u32 = 1 << 2;
const DEPTH_INVERTED: u32 = 1 << 3;
const HAS_LIGHT: u32 = 1 << 4;
const HAS_THROUGH: u32 = 1 << 5;
/// Two pixels each way lie over one of how far mirrored light went.
const HALF: u32 = 1 << 10;

/// The two distances the engine gives in either order, the nearer one first, if depth can be made a distance by them.
fn near_and_far(planes: [f32; 2]) -> Option<[f32; 2]> {
    let (near, far) = (planes[0].min(planes[1]), planes[0].max(planes[1]));
    (near.is_finite() && far.is_finite() && near > 0.0 && far > near).then_some([near, far])
}

/// What the program is told: the size, which way it looks at a surface without a camera, the camera, what is there, and how far depth reaches.
fn words(render: [u32; 2], view: Option<&View>, flags: u32, distance: [u32; 2], planes: [f32; 2]) -> [u32; WORDS] {
    let mut w = [0; WORDS];
    w[..4].copy_from_slice(&[render[0], render[1], 0.5f32.to_bits(), view.is_some().into()]);
    if let Some(view) = view {
        for (row, axis) in view.back.iter().take(3).enumerate() {
            w[4 + 4 * row..7 + 4 * row].copy_from_slice(&[axis[0], axis[1], axis[2]].map(f32::to_bits));
        }
        (w[7], w[11]) = (view.projection[0][0].to_bits(), view.projection[1][1].to_bits());
    }
    w[15] = flags;
    w[16..].copy_from_slice(&[distance[0], distance[1], planes[0].to_bits(), planes[1].to_bits()]);
    w
}

/// Records what makes the guides of what was found, whose textures are at home. The guides are too, before and after.
pub(super) fn guides(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, found: &Found, render: [u32; 2], beside: &Beside) -> Result<Guides, String> {
    ahead(device)?;
    let mut all = held(&MADE);
    let all = all.get_or_insert_default();
    all.left.retain(|(since, _)| since.elapsed() < GONE);
    if all.guides.as_ref().is_some_and(|g| g.0 != render) {
        all.left.extend(all.guides.take().map(|g| (Instant::now(), g.1)));
    }
    if all.guides.is_none() {
        let [a, b, c, d, e] = FORMATS.map(|f| texture(device, render, f));
        all.guides = Some((render, [a?, b?, c?, d?, e?]));
    }
    let (Some(pass), Some((_, guides))) = (&mut all.pass, &all.guides) else { return Err("no guides".into()) };
    let seen = |t: &'_ Arc<Tex>, format: u32| t.view_format(format, false, 0).map(|f| DXGI_FORMAT(f as i32)).unwrap_or_else(|| plain(DXGI_FORMAT(t.format as i32)));
    let [colour, facing, head_on] = &found.surfaces;
    let planes = near_and_far(beside.planes);
    let depth = planes.and_then(|_| found.depth.view_format(0, false, 0)).map(|f| (&found.depth.resource, DXGI_FORMAT(f as i32)));
    let policy = Masks::now();
    let [light, through] = beside.masks.map(|m| m.and_then(|t| Some((&t.resource, dlss_inputs::mask_format(t, render)?))));
    // (One of the engine's that our program cannot read goes to the model as it is.)
    let unread = beside.masks[0].filter(|_| light.is_none());
    let masked = unread.is_none() && (light.is_some() || through.is_some() || policy.by_brightness());
    let distance = found.mirrored.as_ref();
    let size = distance.map_or([0; 2], |d| d.2);
    let flags = [
        (distance.is_some(), HAS_DISTANCE),
        (masked, HAS_MASK),
        (depth.is_some(), HAS_DEPTH),
        (beside.inverted, DEPTH_INVERTED),
        (light.is_some(), HAS_LIGHT),
        (through.is_some(), HAS_THROUGH),
        (distance.is_some() && size.map(|s| 2 * s) == render, HALF),
    ];
    let flags = flags.into_iter().filter(|(on, _)| *on).map(|(_, bit)| bit).sum();
    let reads = [
        Some((&colour.resource, seen(colour, COLOUR))),
        Some((&facing.resource, seen(facing, NUMBERS))),
        Some((&facing.resource, seen(facing, NUMBERS))),
        Some((&head_on.resource, seen(head_on, NUMBERS))),
        distance.map(|d| (&d.0, d.1)),
        Some((&beside.color.resource, plain(DXGI_FORMAT(beside.color.format as i32)))),
        depth,
        light,
        through,
    ];
    let writes = [0, 1, 2, 3, 4].map(|i| (&guides[i], FORMATS[i]));
    guides.iter().for_each(|g| turn(list, g, Is::Home, Is::Written));
    let words = words(render, found.view.as_ref(), flags, size, planes.unwrap_or_default());
    pass.run(device, list, &words, &reads, &writes, render.map(|s| s.div_ceil(8)));
    guides.iter().for_each(|g| turn(list, g, Is::Written, Is::Home));
    let [a, b, c, d, mask] = guides.clone();
    let mask = if masked { Some(mask) } else { unread.map(|t| t.resource.clone()) };
    Ok(Guides { surfaces: [a, b, c, d], mask })
}

#[cfg(test)]
#[path = "rr_tests.rs"]
mod tests;
