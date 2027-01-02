//! What the renderer knows of itself that the player's panel of figures shows (`crate::panels`, "overlay"). Asked twice a second while that is open.
use std::sync::OnceLock;
use std::sync::atomic::Ordering::Relaxed;

use windows::Win32::Graphics::Dxgi::*;

pub(crate) use super::card::segments;
use super::slow::{self, KINDS};
use super::{card, frames, handles, hdr, hooks, reflex, upscaler};

/// Counted since the start.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Counted {
    pub(crate) frames: u64,
    pub(crate) draws: u64,
    /// Draws left out because their pipeline was not made yet.
    pub(crate) late: u64,
    pub(crate) pipelines: u64,
    /// What may have held a frame up ([`slow::On`]), in nanoseconds of all threads.
    pub(crate) held: [u64; KINDS],
}

pub(crate) fn counted() -> Counted {
    let [draws, late, pipelines] = hooks::drawn().unwrap_or_default();
    Counted { frames: frames::so_far(), draws, late, pipelines, held: slow::sums() }
}

/// What the picture is made with.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Made {
    /// The upscaler in the place of the engine's own and the size the engine draws in for it.
    pub(crate) upscaler: Option<(&'static str, [u32; 2])>,
    pub(crate) hdr: bool,
    /// 0: off, 1: on, 2: with the card at its highest clock.
    pub(crate) reflex: u8,
    pub(crate) rays: bool,
}

/// For a picture of this size.
pub(crate) fn made(size: [u32; 2]) -> Made {
    Made { upscaler: upscaler::draws_for(size), hdr: hdr::on(), reflex: reflex::now(), rays: hooks::rays() }
}

/// Bytes of the card's memory by what they are for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Kept {
    /// Textures of the game's files, and what is free in the heaps they lie in.
    pub(crate) files: u64,
    pub(crate) free: u64,
    /// Textures the engine makes itself, most of them to draw into.
    pub(crate) drawn: u64,
    /// The title's memory that the card reads: buffers, and the frames' data.
    pub(crate) buffers: u64,
    /// Structures rays are traced through.
    pub(crate) rays: u64,
}

pub(crate) fn kept() -> Kept {
    let (all, free) = handles::files().map_or((0, 0), |files| files.memory());
    let [drawn, buffers, rays] = hooks::kept().unwrap_or_default();
    Kept { files: all - free, free, drawn, buffers, rays }
}

/// The renderer, for the journal ([`crate::journal`]), which only reads its counters.
pub(crate) fn renderer() -> Option<&'static super::recorder::Renderer> {
    hooks::pt_renderer()
}

/// The textures of the game's files, for the same.
pub(crate) fn files() -> Option<&'static super::files::Files> {
    handles::files().map(|files| &**files)
}

fn adapter() -> Option<&'static IDXGIAdapter3> {
    static ADAPTER: OnceLock<Option<IDXGIAdapter3>> = OnceLock::new();
    let device = &card::get()?.device;
    let find = || {
        // SAFETY: plain creations and questions.
        unsafe { CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?.EnumAdapterByLuid(device.GetAdapterLuid()).ok() }
    };
    ADAPTER.get_or_init(find).as_ref()
}

/// What the game has, and what Windows gives it: of the card's own memory, and of the PC's that the card reads.
pub(crate) fn memory() -> Option<[[u64; 2]; 2]> {
    let of = |kind| {
        let mut said = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        // SAFETY: a plain question, with room for the answer.
        unsafe { adapter()?.QueryVideoMemoryInfo(0, kind, &mut said) }.ok()?;
        Some([said.CurrentUsage, said.Budget])
    };
    Some([of(DXGI_MEMORY_SEGMENT_GROUP_LOCAL)?, of(DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL)?])
}

/// The card's name as Windows has it.
pub(crate) fn card_name() -> Option<String> {
    // SAFETY: a plain question.
    let said = unsafe { adapter()?.GetDesc1() }.ok()?;
    Some(String::from_utf16_lossy(said.Description.split(|&c| c == 0).next()?))
}

/// The card's maker, its number and its board's.
pub(crate) fn card_ids() -> Option<(u32, u32, u32)> {
    // SAFETY: a plain question.
    let said = unsafe { adapter()?.GetDesc1() }.ok()?;
    Some((said.VendorId, said.DeviceId, said.SubSysId))
}

/// [`hooks::kept`] and [`hooks::drawn`] of a renderer.
impl super::recorder::Renderer {
    pub(super) fn drawn(&self) -> [u64; 3] {
        [self.counts.draws.load(Relaxed), self.programs.late(), self.programs.made()]
    }

    pub(super) fn bytes_kept(&self) -> [u64; 3] {
        [self.textures.bytes_there(), self.space.bytes_on_card(), self.rays.bytes_there()]
    }
}
