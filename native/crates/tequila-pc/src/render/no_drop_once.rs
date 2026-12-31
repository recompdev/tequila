//! Which draws may be left out while their pipeline is made (`docs/PC_RENDER.md`, "Draws that are never left out").
//!
//! A draw whose pipeline is not there waits for it, and in the world only as long as the frame's budget lasts ([`super::programs`],
//! `LARP_PIPELINE_WAIT_MS`). What is left out then has to come again by itself. The engine draws many things once and keeps the result: the tables its
//! lights are read from, a character's skin and clothes, pages of the ground's virtual texture, the far cascades of the sun's shadow, portraits.
//! It never looks whether they were drawn. One of them left out is missing until it is made anew, for the lights' tables until the game ends:
//! walls, roads and cars stay black.
//!
//! So only what is known to be drawn again with the next frame may be left out: the geometry of the picture itself, by the targets it is drawn into.
//! Everything else waits for its pipeline, however long the driver takes, also what nobody knows.
//!
//! The finding and the rule (a draw waits for a pipeline that was put off) are EngineHook's (`dfd0ad8`,
//! `enginehook-adapter/src/pipeline_deferred` and `enginehook-d3d12/src/pipeline/prepare/deferred.rs`, GPL-3.0-or-later). That passes are told
//! apart by what lasts is as in Tequila's classic version (`larp-gpu/src/pipeline/make.rs`, `lasting` and `blocks_draw`).
use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::D3D12_DEPTH_WRITE_MASK_ZERO;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_D32_FLOAT_S8X24_UINT as SCENE_DEPTH, DXGI_FORMAT_R8_UNORM as COVER, DXGI_FORMAT_R8G8_UNORM as TWO, DXGI_FORMAT_R8G8B8A8_UNORM as FOUR,
    DXGI_FORMAT_R8G8B8A8_UNORM_SRGB as COLOUR, DXGI_FORMAT_R11G11B10_FLOAT as SMALL_LIGHT, DXGI_FORMAT_R16G16_FLOAT as MOTION,
    DXGI_FORMAT_R16G16B16A16_FLOAT as LIGHT, DXGI_FORMAT_R32_FLOAT as DISTANCE,
};

use super::desc::Pipeline;

/// Pixel programs that draw into targets like the picture's, and of which nobody saw that they come again with each frame.
const ONCE: [u64; 28] = [
    // `PS_StudioPedTextured_Eight`: eyes, hair and glasses of a portrait.
    0x0429_7025_d4d1_c7d2,
    0x0b9a_d6a0_7878_9b24,
    0x1144_bd85_b1f7_8e34,
    0x1c84_5098_7aed_28b6,
    0x22c4_b783_40fa_88a9,
    0x2624_06e2_8964_8ab3,
    0x2d39_d042_e9ec_c70b,
    0x41d8_54e1_f62a_9f0d,
    0x48dc_b306_9bb2_10f3,
    0x7acd_6341_e708_697d,
    0x8375_dadb_5040_7c89,
    0x8eba_26d4_abcc_f2ce,
    0x9ad9_5969_0b63_ad02,
    0xa188_c075_47fd_55ee,
    0xa8e5_2249_9f27_7924,
    0xb052_0949_34bf_e924,
    0xb462_78f4_cb06_2906,
    0xb8ae_dbc6_a86e_4ce3,
    0xc097_2624_5601_78bc,
    0xdd28_5116_21aa_ada8,
    0xddf7_cf09_5c49_366e,
    0xed87_48e4_50d5_57e0,
    0xf27e_a913_3bda_91a1,
    0xf6de_be38_acf4_52d0,
    // The sky in a cube that reflections read: `ps_sky_`, `ps_stars_`, `ps_moon_cube_reflection`, `ps_sun_cube_reflection_scattering`.
    0xeab0_2da2_8f1c_99d9,
    0x6937_95a7_3217_af97,
    0x7cbe_3422_3b09_04e4,
    0xabb9_2437_6e6c_f494,
];

/// `LARP_PC_NO_DROP_ONCE=0`: every draw in the world is left out once the frame's budget is spent, as in 0.8.3-rc2.
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = super::dlss_inputs::says("LARP_PC_NO_DROP_ONCE");
        tracing::info!(on, "PC renderer: draws the engine may make only once wait for their pipeline and are never left out (LARP_PC_NO_DROP_ONCE)");
        on
    })
}

/// Whether the engine makes a draw with this pipeline again in the next frame, so that one may be left out: it draws the scene's geometry into the
/// picture's own targets, tested against the picture's own depth.
///
/// Of the title's 103,887 graphics pipelines these are 15,845, and all of them are of materials, foliage, mirrors, glass, effects, lights' volumes,
/// decals, footage or masks of things. The tables, the bakes and the caches all have other targets or no such depth. (By the programs' names.)
#[cold]
pub(super) fn comes_again(of: &Pipeline) -> bool {
    let Some(g) = &of.graphics else { return false };
    if g.depth_format != SCENE_DEPTH || !g.depth.DepthEnable.as_bool() {
        return false;
    }
    let Some(targets) = g.targets.RTFormats.get(..g.targets.NumRenderTargets as usize) else { return false };
    let only_tested = g.depth.DepthWriteMask == D3D12_DEPTH_WRITE_MASK_ZERO;
    let of_the_picture = match targets {
        // What things are made of, and the small form of it for foliage, far trees and terrain.
        [COLOUR, FOUR, FOUR, FOUR, FOUR | MOTION, FOUR] | [COLOUR, FOUR, MOTION] => true,
        // Which thing a pixel shows.
        [FOUR, TWO] => true,
        // How far away what one sees through is.
        [DISTANCE, COVER, COVER] => only_tested,
        // What is lit as it is drawn: glass, hair, smoke, sparks. (What writes depth there resolves a whole layer.)
        [LIGHT | SMALL_LIGHT] => only_tested,
        // Depth alone among the rest: shadow maps are kept, and what culls reads the picture's.
        _ => false,
    };
    of_the_picture && of.pixel.is_none_or(|p| !ONCE.contains(&p))
}

#[cfg(test)]
pub(super) mod tests {
    use windows::Win32::Graphics::Direct3D12::D3D12_DEPTH_WRITE_MASK_ALL;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;

    use super::*;

    /// The engine's words for a pipeline of one vertex and one pixel program (`created.rs`), with these targets, depth and depth test and write.
    pub(in super::super) fn words([vertex, pixel]: [u64; 2], targets: &[u32], depth: u32, tests: bool, writes: bool) -> Vec<u8> {
        let mut record = vec![2, 0];
        record.extend(vertex.to_le_bytes());
        record.push(1);
        record.extend(pixel.to_le_bytes());
        record.push(1);
        let mut part = |kind: u32, words: &[u32]| {
            record.extend([kind, 4 * words.len() as u32].iter().chain(words).flat_map(|w| w.to_le_bytes()));
        };
        let mut formats = [0; 9];
        formats[..targets.len()].copy_from_slice(targets);
        formats[8] = targets.len() as u32;
        // (Triangles.)
        part(14, &[3]);
        part(15, &formats);
        part(16, &[depth]);
        // Test, write, "always", no stencil; and no test of depth bounds.
        part(21, &[tests.into(), writes.into(), 8, 0, 0xffff, 1, 1, 1, 8, 1, 1, 1, 8, 0]);
        record
    }

    /// A material of the scene, as the G-buffer has it.
    pub(in super::super) const MATERIAL: &[u32] = &[29, 28, 28, 28, 34, 28];

    fn pipeline(pixel: u64, targets: &[u32], depth: u32, tests: bool, writes: bool) -> Pipeline {
        super::super::created::pipeline(&words([1, pixel], targets, depth, tests, writes)).unwrap()
    }

    /// Each with the targets, the depth and the depth test the title's own list has it with.
    #[test]
    fn what_is_made_once_or_not_known_to_come_again_is_never_left_out() {
        type Pass = (&'static str, u64, &'static [u32], u32, bool, bool);
        let passes: [Pass; 19] = [
            ("the lights' table", 0, &[10], 0, false, false),
            ("the same after Beckmann, and of iridescence", 0, &[26], 0, false, false),
            ("the same of thin films", 0, &[34], 0, false, false),
            ("light of areas", 0, &[35], 0, false, false),
            ("clothes baked", 0xc0a7_fe77_b186_2e10, &[29, 28, 28, 28, 28], 0, false, false),
            ("clothes baked, their mask", 0xc0a7_fe77_b186_2e10, &[], 20, false, false),
            ("clothes blended", 0x0d15_75a3_96df_e513, &[29, 28, 28, 28, 28], 0, false, false),
            ("a page of the ground", 0, &[28, 28, 28], 0, false, false),
            ("a kept cascade of the sun's shadow", 0, &[], 55, true, true),
            ("a lamp's kept shadow", 0, &[], 118, true, true),
            ("a coloured shadow", 0, &[86, 56], 55, true, true),
            ("where puddles are", 0, &[41], 55, true, true),
            ("where water flows", 0, &[28], 0, true, true),
            ("trails in the grass", 0, &[49], 0, false, false),
            ("light of a portrait", 0, &[10, 42], 55, true, false),
            ("light of the scene, by tiles", 0, &[10, 42], 118, true, false),
            ("the map", 0, &[87, 87], 20, true, true),
            ("depth ahead of the rest", 0, &[], 20, true, true),
            ("a layer of water resolved", 0, &[10], 20, true, true),
        ];
        for (what, pixel, targets, depth, tests, writes) in passes {
            assert!(!comes_again(&pipeline(pixel, targets, depth, tests, writes)), "{what}");
        }
    }

    #[test]
    fn the_geometry_of_the_picture_may_come_a_little_later() {
        let passes: [(&str, u64, &[u32], bool); 8] = [
            // (Programs whose draws were left out in players' sessions with 0.8.3-rc2: these six.)
            ("PS_DeferredTextured", 0xf87d_da0c_8e09_d11c, MATERIAL, true),
            ("PS_MirrorReflectionTexturedDeferred", 0xd17d_6624_933a_8856, MATERIAL, true),
            ("PS_Textured_Eight", 0x4c1d_7c40_575a_dd7a, &[10], false),
            ("PS_MirrorReflectionTextured_Eight", 0x91a5_b54d_36e8_407d, &[26], false),
            ("PS_AlphaPrepass", 0x70b9_d663_8d0e_4af4, &[41, 61, 61], false),
            ("PS_PedEntityMaskD", 0x11b1_da4f_fbca_172b, &[28, 49], false),
            ("a decal on it", 0, &[29, 28, 28, 28, 28, 28], false),
            ("foliage", 0, &[29, 28, 34], true),
        ];
        for (what, pixel, targets, writes) in passes {
            assert!(comes_again(&pipeline(pixel, targets, 20, true, writes)), "{what}");
            // The same into targets of another kind, or without the picture's depth, is not known to come again.
            for (depth, tests) in [(20, false), (55, true), (118, true), (0, true)] {
                assert!(!comes_again(&pipeline(pixel, targets, depth, tests, writes)), "{what} with depth {depth}");
            }
        }
    }

    #[test]
    fn programs_that_look_like_it_and_are_not_known_to_come_again_wait() {
        for pixel in ONCE {
            for targets in [&[10][..], &[26]] {
                assert!(!comes_again(&pipeline(pixel, targets, 20, true, false)), "{pixel:016x}");
            }
        }
        let mut different = ONCE.to_vec();
        different.sort_unstable();
        different.dedup();
        assert_eq!(different.len(), ONCE.len());
    }

    #[test]
    fn dispatches_and_descriptions_without_sense_wait() {
        assert!(!comes_again(&Pipeline::compute(7, 0)));
        let mut of = pipeline(7, MATERIAL, 20, true, true);
        let without = super::super::programs::without_depth(&of).unwrap();
        assert!(comes_again(&of) && !comes_again(&without), "the same drawn without a depth buffer");
        if let Some(g) = &mut of.graphics {
            g.targets.NumRenderTargets = 9;
        }
        assert!(!comes_again(&of), "more targets than there are");
    }

    #[test]
    fn the_words_are_read_as_they_are_meant() {
        let of = pipeline(7, MATERIAL, 20, true, true);
        let g = of.graphics.as_ref().unwrap();
        assert_eq!((of.vertex, of.pixel, g.depth_format), (Some(1), Some(7), SCENE_DEPTH));
        assert_eq!(g.targets.RTFormats[..6], [29, 28, 28, 28, 34, 28].map(DXGI_FORMAT));
        assert_eq!((g.targets.NumRenderTargets, g.depth.DepthEnable.as_bool(), g.depth.DepthWriteMask), (6, true, D3D12_DEPTH_WRITE_MASK_ALL));
    }
}
