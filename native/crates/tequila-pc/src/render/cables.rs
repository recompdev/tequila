//! Power cables are as wide as they are, also in the engine's own pipeline for them.
//!
//! A cable is a strip of triangles. Of its pipelines the one that draws it in the picture's G-buffer without culling asks for conservative
//! rasterization: every pixel the strip only touches is drawn, one to 1.4 pixels more across, however thin the cable is. In the game as it is its
//! pixel program takes most of a thin one's pixels out again by its coverage. The programs of our pack keep them, as upscalers need it
//! (`larp-shader`'s `by_hash/code.rs`, "Power cables"), and mean a strip of the cable's own width. With that state half a pixel of cable came out as
//! 1.8 where the game has 1.0, and nothing was thinner than that. So it is left out here. A cable thinner than a pixel is in some of an upscaler's
//! jittered pictures only, like any other thin thing.
//!
//! `LARP_PC_CABLE_WIDTH=0`: the engine's state stays. (The two kinds of pipeline have their own names on disk.)
//!
//! EngineHook (GPL-3.0-or-later) leaves the same state out on RDNA 3, where AMD's driver was seen to hang in these draws.
use std::sync::LazyLock;

use windows::Win32::Graphics::Direct3D12::D3D12_CONSERVATIVE_RASTERIZATION_MODE_OFF;

use super::desc::Pipeline;

/// `PS_Cable_Deferred`, and the one of tessellated cables: those the pack has with twice the coverage.
const PROGRAMS: [u64; 2] = [0xd42a_2d8a_9d2c_954a, 0xff25_dd14_b2e3_c94b];

static ON: LazyLock<bool> = LazyLock::new(|| super::dlss_inputs::says("LARP_PC_CABLE_WIDTH"));

/// For each description of the engine's as it is read: what it is called, kept as and made from all follow.
pub(super) fn settle(of: &mut Pipeline) {
    settle_if(of, || *ON);
}

fn settle_if(of: &mut Pipeline, on: impl FnOnce() -> bool) {
    if of.pixel.is_some_and(|p| PROGRAMS.contains(&p))
        && let Some(g) = of.graphics.as_mut()
        && on()
    {
        g.rasterizer.ConservativeRaster = D3D12_CONSERVATIVE_RASTERIZATION_MODE_OFF;
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Graphics::Direct3D12::D3D12_CONSERVATIVE_RASTERIZATION_MODE_ON;

    use super::super::{created, pipelines::key};
    use super::*;

    fn asks(pixel: u64) -> Pipeline {
        let mut g = created::plain();
        g.rasterizer.ConservativeRaster = D3D12_CONSERVATIVE_RASTERIZATION_MODE_ON;
        Pipeline { compute: None, mesh: Some(0x38ad_582f_523f_d7cf), vertex: None, pixel: Some(pixel), graphics: Some(g), form: 0 }
    }

    #[test]
    fn cables_alone_lose_the_wider_rasterization() {
        for program in PROGRAMS {
            let (stock, mut ours) = (asks(program), asks(program));
            settle_if(&mut ours, || true);
            assert_eq!(ours.graphics.as_ref().unwrap().rasterizer.ConservativeRaster, D3D12_CONSERVATIVE_RASTERIZATION_MODE_OFF);
            assert_ne!(key(&ours, false), key(&stock, false), "what is kept of the one is not taken for the other");
            // That is all: it is the pipeline the engine has for the same cable without that state.
            let mut plain = stock.clone();
            plain.graphics.as_mut().unwrap().rasterizer.ConservativeRaster = D3D12_CONSERVATIVE_RASTERIZATION_MODE_OFF;
            assert_eq!(key(&ours, false), key(&plain, false));
            // Turned off, nothing changes.
            let mut left = stock.clone();
            settle_if(&mut left, || false);
            assert_eq!(key(&left, false), key(&stock, false));
        }
        // Another program with that state keeps it, and nobody asks for the switch.
        let (stock, mut other) = (asks(1), asks(1));
        settle_if(&mut other, || unreachable!());
        assert_eq!(key(&other, false), key(&stock, false));
    }

    /// Through the description the engine's pipelines and the list beside the pack both come by.
    #[test]
    fn a_description_is_read_without_it() {
        let state = asks(PROGRAMS[0]).graphics.unwrap().rasterizer;
        // SAFETY: a plain structure of numbers, without gaps.
        let bytes = unsafe { std::slice::from_raw_parts((&raw const state).cast::<u8>(), size_of_val(&state)) };
        let words = |pixel: u64| {
            let mut w = vec![1u8, 1];
            w.extend(pixel.to_le_bytes());
            w.push(1);
            w.extend([10u32, bytes.len() as u32].iter().flat_map(|n| n.to_le_bytes()));
            w.extend(bytes);
            created::pipeline(&w).unwrap().graphics.unwrap().rasterizer.ConservativeRaster
        };
        assert_eq!(words(PROGRAMS[0]), D3D12_CONSERVATIVE_RASTERIZATION_MODE_OFF);
        assert_eq!(words(0x1234), D3D12_CONSERVATIVE_RASTERIZATION_MODE_ON);
    }
}
