//! AMD's frame generation (`amd_fidelityfx_framegeneration_dx12.dll` beside the library of [`super::fsr`]): one picture between two of the engine's, on
//! any card. The library takes the newest version the card has: FSR 4's where it can, FSR 3.1's elsewhere.
//!
//! It is driven by hand: AMD's own swap chain is not made, because the pictures are shown by us (`screen_generated.rs`), and the library is told so.
//! A frame is given to it by three calls, all recorded into the list of ours that copies the picture: how it is to work, the frame's depth, movements
//! and camera, and the picture itself with a place for the one before it. All three name one number; any step but one begins anew.
//!
//! From Tequila's `crates/larp-gpu/src/fsrfg.rs` and `ffx.rs` (GPL-3.0-or-later), which have the falling back to FSR 3 from larp-more-better v0.6.3.
use std::ffi::c_void;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use super::dlssg::Work;
use super::fsr::{self, BACKEND, Backend, CREATE_GENERATOR, Header, Library, NONE, Named, THIS_VERSION, alone, describe};

#[path = "fg_motion.rs"]
mod guard;

const CONFIGURE: u64 = 0x2_0002;
const GENERATE: u64 = 0x2_0003;
const PREPARE: u64 = 0x2_000C;
const VERSION: u64 = 0x2_000E;
/// The headers these descriptions are from (4.0.2).
const HEADERS: u32 = 4 << 22 | 2;

// What a context is made for.
const VECTORS_AT_OUTPUT: u32 = 1 << 1;
const VECTORS_JITTERED: u32 = 1 << 2;
const DEPTH_INVERTED: u32 = 1 << 3;
const BRIGHT: u32 = 1 << 5;
/// There is no swap chain of the library's to be told of anything.
const NO_SWAP_CHAIN: u32 = 1 << 3;

#[repr(C)]
struct Create {
    header: Header,
    marks: u32,
    shown: [u32; 2],
    drawn: [u32; 2],
    format: u32,
}

/// Of the headers, or of a version of the library's.
#[repr(C)]
struct Headers {
    header: Header,
    version: u32,
}

#[repr(C)]
pub(super) struct This {
    pub(super) header: Header,
    pub(super) version: u64,
}

#[repr(C)]
struct Configure {
    header: Header,
    chain: *mut c_void,
    calls: [*mut c_void; 4],
    on: bool,
    /// Work beside the graphics queue's.
    apart: bool,
    without_interface: Named,
    marks: u32,
    only_generated: bool,
    part: [i32; 4],
    frame: u64,
}

#[repr(C)]
struct Prepare {
    header: Header,
    frame: u64,
    marks: u32,
    list: *mut c_void,
    render: [u32; 2],
    jitter: [f32; 2],
    vectors_scale: [f32; 2],
    milliseconds: f32,
    reset: bool,
    near: f32,
    far: f32,
    fov: f32,
    meters: f32,
    depth: Named,
    vectors: Named,
    at: [f32; 3],
    up: [f32; 3],
    right: [f32; 3],
    forward: [f32; 3],
}

#[repr(C)]
struct Generate {
    header: Header,
    list: *mut c_void,
    picture: Named,
    into: [Named; 4],
    count: u32,
    reset: bool,
    transfer: u32,
    light: [f32; 2],
    part: [i32; 4],
    frame: u64,
}

const _: () = assert!(size_of::<Create>() == 40 && size_of::<Configure>() == 144 && size_of::<Prepare>() == 232 && size_of::<Generate>() == 312);

/// What a context is made for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct For {
    pub(super) size: [u32; 2],
    pub(super) format: DXGI_FORMAT,
    pub(super) render: [u32; 2],
    marks: u32,
}

impl For {
    /// `bright`: the picture is made for a screen in HDR.
    pub(super) fn of(size: [u32; 2], format: DXGI_FORMAT, said: &super::generate::Said, bright: bool) -> For {
        let marks = [
            (said.inverted, DEPTH_INVERTED),
            (said.vectors_jittered, VECTORS_JITTERED),
            (said.vectors_size != said.render, VECTORS_AT_OUTPUT),
            (bright, BRIGHT),
        ];
        For { size, format, render: said.render, marks: marks.iter().filter(|m| m.0).map(|m| m.1).sum() }
    }

    /// Why the library is not asked. (It does not always answer such a question with an error.)
    fn unfit(&self) -> Option<String> {
        let ([w, h], [rw, rh]) = (self.size, self.render);
        if [w, h, rw, rh].contains(&0) {
            return Some("a size of nothing".into());
        }
        if rw > w || rh > h {
            return Some("more is drawn than shown".into());
        }
        (fsr::number(self.format) == 0).then(|| "the library has no name for the picture's format".into())
    }

    /// Why a frame is not given to a context made for this: the library would read or write beside a texture.
    fn does_not_fit(&self, render: [u32; 2], [depth, vectors, picture, into]: [[u32; 2]; 4]) -> Option<String> {
        let inside = |part: [u32; 2], of: [u32; 2]| part[0] <= of[0] && part[1] <= of[1];
        let fits = picture == self.size && into == self.size && !render.contains(&0) && inside(render, self.render) && inside(render, depth) && inside(render, vectors);
        (!fits).then(|| format!("{render:?} drawn, depth {depth:?}, movements {vectors:?}, picture {picture:?} and {into:?} do not fit {self:?}"))
    }
}

/// Which versions are tried, one after the other: the library's own choice, then each of FSR 3, which runs on every card. (It may name a newer one and
/// then not make it, for want of a driver, a card or memory.)
pub(super) fn tried(offered: &[(u64, String)]) -> Vec<Option<u64>> {
    std::iter::once(None).chain(offered.iter().filter(|(_, name)| name.starts_with("3.")).map(|(id, _)| Some(*id))).collect()
}

/// A context of the library's: for one thread at a time, whoever has the screen. It goes when the last list that used it has run: whoever records
/// with it keeps it until then.
pub(super) struct Context {
    guard: Option<guard::Guard>,
    handle: *mut c_void,
    next: u64,
    pub(super) of: For,
}

// SAFETY: the library's name for something, used under the screen's lock.
unsafe impl Send for Context {}

impl Drop for Context {
    fn drop(&mut self) {
        if let Some(fsr) = fsr::library() {
            // SAFETY: made by the library, and no list uses it any more.
            unsafe { (fsr.destroy)(&mut self.handle, std::ptr::null()) };
        }
    }
}

fn size_of_texture(texture: &ID3D12Resource) -> [u32; 2] {
    // SAFETY: a plain query.
    let desc = unsafe { texture.GetDesc() };
    [u32::try_from(desc.Width).unwrap_or(u32::MAX), desc.Height]
}

impl Context {
    pub(super) fn new(device: &ID3D12Device, of: For) -> Result<Context, String> {
        let fsr = fsr::library().ok_or("AMD's library is not there")?;
        if let Some(why) = of.unfit() {
            return Err(format!("{of:?} is not asked for: {why}"));
        }
        let offered = fsr::versions(fsr, device, CREATE_GENERATOR);
        let mut why = String::from("no version of it");
        for version in tried(&offered) {
            match Self::making(fsr, device, of, version) {
                Ok(mut handle) => {
                    let provider = fsr::provider(fsr, &mut handle);
                    tracing::info!("frame generation: FSR's is made for {of:?}: {provider}");
                    let guard = if guard::Guard::requested(&provider, of.marks) {
                        guard::Guard::new(device, of.render, true)
                            .map_err(|why| tracing::warn!("FSR FG motion guard unavailable: {why}")).ok()
                    } else { None };
                    return Ok(Context { handle, guard, next: 0, of });
                }
                Err(said) => {
                    why = format!("{of:?} is refused ({said})");
                    let name = version.and_then(|v| offered.iter().find(|o| o.0 == v)).map_or("the library's choice", |o| o.1.as_str());
                    tracing::warn!("frame generation: FSR's, {name}: {why}");
                }
            }
        }
        Err(why)
    }

    fn making(fsr: &Library, device: &ID3D12Device, of: For, version: Option<u64>) -> Result<*mut c_void, u32> {
        let mut this = This { header: alone(THIS_VERSION), version: version.unwrap_or(0) };
        let mut backend = Backend { header: alone(BACKEND), device: device.as_raw() };
        if version.is_some() {
            backend.header.next = &mut this.header;
        }
        let mut headers = Headers { header: Header { kind: VERSION, next: &mut backend.header }, version: HEADERS };
        let mut create = Create { header: Header { kind: CREATE_GENERATOR, next: &mut headers.header }, marks: of.marks, shown: of.size, drawn: of.render, format: fsr::number(of.format) };
        let mut made = std::ptr::null_mut();
        // SAFETY: a chain of descriptions, there for the call.
        let said = unsafe { (fsr.create)(&mut made, &mut create.header, std::ptr::null()) };
        if said == 0 && !made.is_null() { Ok(made) } else { Err(said) }
    }

    /// Records the picture between the last frame's and this one's. `milliseconds`: what the frame took.
    ///
    /// # Safety
    /// As [`super::dlssg::Feature::record`], but all textures lie at home, and are left there.
    pub(super) unsafe fn record(&mut self, list: &ID3D12GraphicsCommandList7, work: &Work, milliseconds: f32) -> Result<(), String> {
        let fsr = fsr::library().ok_or("AMD's library is not there")?;
        let [into] = work.into else { return Err(format!("it makes one picture, not {}", work.into.len())) };
        let (said, copies) = (&work.inputs.said, &work.inputs.copies);
        if let Some(why) = self.of.does_not_fit(said.render, [&copies.depth, &copies.vectors, work.picture, into].map(size_of_texture)) {
            return Err(why);
        }
        let frame = self.next;
        self.next += 1;
        let part = [0, 0, self.of.size[0] as i32, self.of.size[1] as i32];
        let configure = Configure {
            header: alone(CONFIGURE),
            chain: std::ptr::null_mut(),
            calls: [std::ptr::null_mut(); 4],
            on: true,
            apart: false,
            without_interface: NONE,
            marks: NO_SWAP_CHAIN,
            only_generated: false,
            part,
            frame,
        };
        let [right, up, forward, at] = work.view.axes();
        let or_one = |v: f32| if v == 0.0 { 1.0 } else { v };
        let vectors = self.guard.as_ref().and_then(|guard| {
            // SAFETY: this context and both input copies stay with the submitted list.
            unsafe { guard.filter(list, &copies.depth, &copies.vectors, said.render, said.vectors_scale) }
        });
        if frame == 0 && self.guard.is_some() {
            tracing::info!("FSR FG motion guard: Native, first frame filtered={}", vectors.is_some());
        }
        let prepare = Prepare {
            header: alone(PREPARE),
            frame,
            marks: NO_SWAP_CHAIN,
            list: list.as_raw(),
            render: said.render,
            jitter: said.jitter,
            vectors_scale: said.vectors_scale.map(or_one),
            milliseconds,
            reset: work.reset,
            near: said.planes[0],
            far: said.planes[1],
            fov: said.fov,
            // (The library's own unit, as AMD's sample has it.)
            meters: 0.0,
            depth: describe(&copies.depth),
            vectors: describe(vectors.unwrap_or(&copies.vectors)),
            at,
            up,
            right,
            forward,
        };
        // (How the colours are kept: as an ordinary screen's, as HDR10's, as light with white at 80 nits.)
        let (transfer, light) = match self.of.format {
            DXGI_FORMAT_R16G16B16A16_FLOAT => (2, [0.0, 80.0]),
            _ if work.bright => (1, [0.0, 10000.0]),
            _ => (0, [0.0; 2]),
        };
        let generate = Generate {
            header: alone(GENERATE),
            list: list.as_raw(),
            picture: describe(work.picture),
            into: [describe(into), NONE, NONE, NONE],
            count: 1,
            reset: work.reset,
            transfer,
            light,
            part,
            frame,
        };
        let went = |said: u32, what| if said == 0 { Ok(()) } else { Err(format!("the library refuses {what} ({said})")) };
        // SAFETY: a context of the library's and descriptions that are there for the calls; the rest is the caller's.
        unsafe {
            went((fsr.configure)(&mut self.handle, &configure.header), "how it is to work")?;
            went((fsr.dispatch)(&mut self.handle, &prepare.header), "the frame")?;
            went((fsr.dispatch)(&mut self.handle, &generate.header), "a picture")
        }
    }
}

#[cfg(test)]
#[path = "fsrfg_tests.rs"]
pub(super) mod tests;
