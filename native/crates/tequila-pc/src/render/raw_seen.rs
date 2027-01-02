//! What mirrors show of the picture itself, with Max Ray Tracing ([`super::raw`]).
//!
//! Where a ray meets something that is on the screen, the engine takes its light from the last frame's picture ([`LIT`]): the one it drew, before the
//! upscaler, at half its size. That picture is moved by another part of a pixel each frame, and so is the place the engine looks up. Its own smoothing of
//! reflections hid that, and with raw rays there is none: what is mirrored shook, with steps at its edges.
//!
//! So the drawn picture is mixed with those before it as Ray Reconstruction begins (`shaders/seen_keep.hlsl`), at its full size and without the part of a
//! pixel. The next frame moves that by its own part, scales it as the engine does (`shaders/seen_show.hlsl`), and the engine's program is shown it in the
//! place of its own. (Ray Reconstruction's picture would do as well, but the next frame would have to wait for it: `overlap.rs`.)
//!
//! Where there is no such picture of the frame before (a cut, a menu, another size) the program reads the engine's.
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::dlss::{GONE, held};
use super::engine::Pipe;
use super::passes::{Batch, Is, Pass, Seen, texture, turn};
use super::recorder::Recorder;
use super::records::Says;
use super::rr::VIEW;

/// Lights what rays met.
pub(super) const LIT: u64 = 0x130d_3d04_172e_5456;
/// Makes the engine's picture of half the size, from the last frame's.
pub(super) const HALVES: u64 = 0xe6d8_226a_6870_f577;

type Place = (u8, u32);
/// Of [`HALVES`]: the picture it is made from.
const FROM: Place = (1, 1);
/// Of [`LIT`]: where it finds that picture (for glass, and for the rest), how it is scaled, and the camera.
const PICTURES: [Place; 2] = [(1, 10), (1, 12)];
const SCALES: Place = (0, 22);
const CAMERA: Place = (1, 18);

/// So many frames later there is a gap in between. (One is told of a frame before or after it: see [`Pictures`].)
const FRESH: u64 = 2;

const STEADY: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;
const SHOWN: DXGI_FORMAT = DXGI_FORMAT_R11G11B10_FLOAT;

/// The number of the texture the engine made its picture from last.
static SOURCE: AtomicU32 = AtomicU32::new(0);

struct Passes {
    keep: Pass,
    show: Pass,
}

/// The steady picture: about which frame it is of, the number of the texture that was drawn, and how bright that was.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Of {
    frame: u64,
    source: u32,
    bright: f32,
}

struct Pictures {
    size: [u32; 2],
    /// Always the last one that the card made, and where it makes the next. (Lists of two frames are recorded beside each other, so numbers of frames do
    /// not say which picture is the one before: only the card's order does. With the wrong one what is mirrored lags.)
    steady: ID3D12Resource,
    next: ID3D12Resource,
    of: Option<Of>,
    shown: ID3D12Resource,
}

struct All {
    passes: Option<Passes>,
    pictures: Option<Pictures>,
    /// Those that lists on their way may still use.
    left: Vec<(Instant, ID3D12Resource)>,
}

// SAFETY: D3D12's objects are free-threaded.
unsafe impl Send for All {}

static ALL: Mutex<All> = Mutex::new(All { passes: None, pictures: None, left: Vec::new() });

pub(super) fn make_passes(device: &ID3D12Device) -> Result<(), String> {
    let mut all = held(&ALL);
    if all.passes.is_none() {
        all.passes = Some(Passes {
            keep: Pass::shared(device, include_bytes!("../../shaders/seen_keep.dxil"), 8, 4, 1)?,
            show: Pass::with_buffers(device, include_bytes!("../../shaders/seen_show.dxil"), 4, 1, 1, 1)?,
        });
    }
    Ok(())
}

pub(super) fn prune() {
    held(&ALL).left.retain(|(since, _)| since.elapsed() < GONE);
}

/// What was drawn, as Ray Reconstruction is told of it; all at home.
pub(super) struct Drawn<'a> {
    pub(super) color: Seen<'a>,
    pub(super) vectors: Seen<'a>,
    pub(super) depth: Seen<'a>,
    pub(super) size: [u32; 2],
    pub(super) jitter: [f32; 2],
    pub(super) vectors_scale: [f32; 2],
    pub(super) bright: f32,
    pub(super) inverted: bool,
    /// It has nothing to do with the picture before.
    pub(super) reset: bool,
    pub(super) frame: u64,
    /// The number of the engine's texture.
    pub(super) source: u32,
}

/// Mixes it with those before.
pub(super) fn keep(device: &ID3D12Device, batch: &Batch, d: &Drawn) -> Result<(), String> {
    let mut all = held(&ALL);
    let All { passes: Some(passes), pictures, left } = &mut *all else { return Err("no programs for what mirrors show of the picture".into()) };
    if pictures.as_ref().is_none_or(|p| p.size != d.size) {
        let new = |format| texture(device, d.size, format);
        let made = Pictures { size: d.size, steady: new(STEADY)?, next: new(STEADY)?, of: None, shown: new(SHOWN)? };
        if let Some(old) = pictures.replace(made) {
            left.extend([old.steady, old.next, old.shown].map(|t| (Instant::now(), t)));
        }
    }
    let Some(p) = pictures else { return Ok(()) };
    let last = p.of.filter(|l| !d.reset && d.frame.abs_diff(l.frame) <= FRESH && l.bright > 0.0);
    let before = last.map_or(0.0, |l| d.bright / l.bright);
    let words = [
        d.size[0],
        d.size[1],
        d.jitter[0].to_bits(),
        d.jitter[1].to_bits(),
        d.vectors_scale[0].to_bits(),
        d.vectors_scale[1].to_bits(),
        before.to_bits(),
        d.inverted.into(),
    ];
    let reads = [Some(d.color), Some(d.vectors), Some(d.depth), last.map(|_| (&p.steady, STEADY))];
    turn(batch.list, &p.next, Is::Home, Is::Written);
    passes.keep.run_with(device, batch, &words, &reads, &[(&p.next, STEADY)], &[], d.size.map(|n| n.div_ceil(8)));
    turn(batch.list, &p.next, Is::Written, Is::Home);
    // SAFETY: an open list; both are at home, of one kind, and stay while a list may use them.
    unsafe { super::rr_hit::copy(batch.list, &p.next, &p.steady, d.size) };
    p.of = Some(Of { frame: d.frame, source: d.source, bright: d.bright });
    Ok(())
}

/// By how many pixels the camera's rows from the world to the picture move it, across and down.
fn moved(rows: &[[f32; 4]; 3], size: [u32; 2]) -> Option<[f32; 2]> {
    let along = |i: usize, j: usize| rows.iter().map(|r| r[i] * r[j]).sum::<f32>();
    // (The last column is the way the camera looks. What is not at a right angle to it is the shift.)
    let sound = rows.iter().flatten().all(|v| v.is_finite()) && (along(3, 3) - 1.0).abs() < 1e-3;
    let by = [along(0, 3) * 0.5 * size[0] as f32, along(1, 3) * -0.5 * size[1] as f32];
    (sound && by.iter().all(|b| b.abs() <= 2.0)).then_some(by)
}

/// Textures of the engine's, by their numbers, in whose place a program is shown the view in a slot.
#[derive(Clone, Copy)]
pub(super) struct Instead {
    pub(super) textures: [u32; 2],
    pub(super) slot: u32,
}

impl Recorder {
    /// Behind [`HALVES`]: what it was made from.
    ///
    /// # Safety
    /// As [`Self::follow_raw`].
    pub(super) unsafe fn seen_from(&mut self, pipe: Pipe) {
        // SAFETY: the caller's.
        let from = unsafe { self.shown(pipe, FROM, "the last picture") }.map_or(0, |t| t.tex.id);
        SOURCE.store(from, Relaxed);
    }

    /// In front of [`LIT`]: the steady picture as this frame wants it, and whose place it takes. (Our list may be another one afterwards.)
    ///
    /// # Safety
    /// As [`Self::dispatch`], with the tables of the dispatch that comes.
    pub(super) unsafe fn seen_steady(&mut self, pipe: Pipe) -> Option<([u32; 2], ID3D12Resource)> {
        let r = self.shared();
        let now = r.space.frames();
        let (size, steady, shown) = {
            let all = held(&ALL);
            let p = all.pictures.as_ref()?;
            p.of.filter(|of| now.abs_diff(of.frame) <= FRESH && of.source == SOURCE.load(Relaxed))?;
            (p.size, p.steady.clone(), p.shown.clone())
        };
        // SAFETY: the caller's, all the way down.
        unsafe {
            let textures = PICTURES.map(|place| {
                let there = self.shown(pipe, place, "the last picture at half its size").ok();
                there.filter(|t| [t.tex.title.width as u32, t.tex.title.height].iter().zip(size).all(|(n, whole)| n.abs_diff(whole / 2) <= 1)).map_or(0, |t| t.tex.id)
            });
            if textures == [0; 2] {
                return None;
            }
            let Says::Constant { address, size: bytes } = self.says(pipe, CAMERA.0, CAMERA.1)? else { return None };
            let mut camera = [0u8; VIEW];
            if (bytes as usize) < VIEW || !r.space.read(r.space.title_address(address), camera.as_mut_ptr(), VIEW as u64) {
                return None;
            }
            let word = |i: usize| f32::from_le_bytes([camera[4 * i], camera[4 * i + 1], camera[4 * i + 2], camera[4 * i + 3]]);
            let by = moved(&std::array::from_fn(|row| std::array::from_fn(|c| word(4 * (22 + row) + c))), size)?;
            let scales = self.constants_shown(pipe, SCALES, 8, "the scales of light").ok()?;
            let words = [size[0], size[1], by[0].to_bits(), by[1].to_bits()];
            let done = self.aside_reading(&[], &[], &[(scales, 8)], |list| {
                let mut all = held(&ALL);
                let Some(passes) = &mut all.passes else { return };
                turn(list, &shown, Is::Home, Is::Written);
                passes.show.run_with(&r.device, &Batch::new(list), &words, &[Some((&steady, STEADY))], &[(&shown, SHOWN)], &[scales], size.map(|n| n.div_ceil(8)));
                turn(list, &shown, Is::Written, Is::Home);
            });
            done.then_some((textures, shown))
        }
    }

    /// The slot a program is to see in the place of `slot`, if it shows one of `instead`.
    #[inline]
    pub(super) fn seen_instead(&self, instead: Option<Instead>, slot: u32) -> Option<u32> {
        let instead = instead?;
        let texture = self.shared().views.texture_in(slot);
        (texture != 0 && instead.textures.contains(&texture)).then_some(instead.slot)
    }
}

#[cfg(test)]
#[path = "raw_seen_tests.rs"]
mod tests;
