// Adapted from mqhaji/larp-more-better v0.8.1-renodx.4, GPL-3.0-or-later.
//! Runtime hooks for composite grading, vignette strength, footage blends and the output shoulder.

mod footage;
mod code;
mod composite;
mod passes;
mod sdr_effects;

use code::{Code, descriptor, find_cb_load, logged, scalar, unique};
use composite::{find, find_bilateral_effects, find_bilateral_vignette, find_blit, find_composite_effects, find_tint, find_vignette};
use footage::find_footage;
use passes::{find_calibration, find_lut_baker, find_screenshot, find_ui_blit, find_ui_blur};
use sdr_effects::{find_composite_sdr_effects, find_late_composite_sdr_effects};

use crate::gfx10::{Fields, NULL, Operand};
use crate::ir::{Inst, Program, Reg, Value};
use std::sync::OnceLock;

pub const PROGRAMS: &[u64] = &[
    0x7c64_9c42_2f62_08e4,
    0x0416_2eae_d327_d750,
    0x0d51_6ef9_c316_e80e,
    0x21da_915f_3071_c7a5,
    0x31d2_5b75_128c_30a0,
    0x5970_ee6d_bc47_ec61,
    0x6318_f669_e4f1_7d65,
    0x7a5b_7c59_1df6_8abf,
    0x7e42_3c68_e634_6a24,
    0xbe9c_4e35_19c1_360a,
    0xbfd6_18d6_a92d_6fbd,
    0xedc1_d860_ca8c_db6f,
];

pub const BLITS: &[u64] = &[0x76cf_2130_6691_cd0c, 0x6c94_8c6e_5643_0fb7];

/// The 64^3 `TonemapOnly` QuasiLog compute LUT builders:
/// `CS_BakeACESWithGamutCompressTonemapOnlyLUT_QuasiLogShaper` and
/// `CS_BakeCESTonemapOnlyLUT_QuasiLogShaper`.
pub const LUT_BAKERS: &[u64] = &[0x9cf3_5ba0_2ea5_89f6, 0x56a4_ccd7_485c_a6c1];

/// SDR UI blit to HDR backbuffer (`PS_BlitUISDRToBackbuffer`).
pub const UI_BLITS: &[u64] = &[0x6cf6_4d35_bc43_3830];

/// HDR calibration menu paper-white preview (`PS_BlitHDRPaperwhiteCalibration`).
pub const CALIBRATION: &[u64] = &[0xef40_c3ef_fec7_60ba];

/// HDR-to-SDR game screenshot blit (`PS_BlitHDRGameScreenshotToSRGB`).
pub const SCREENSHOTS: &[u64] = &[0x6cab_b2ec_53ed_114d];

/// UI blur copy passes (`PS_PassthroughCopyWithTonemapping`,
/// `PS_GaussianPyramidAnalysisWithTonemapping`).
pub const UI_BLURS: &[u64] = &[0xa253_0e1f_5fec_64a3, 0xb70b_f456_4303_b0ee];

/// Late composite pass (`PS_LateComposite`): vignette and film grain after menu blur.
pub const LATE_COMPOSITES: &[u64] = &[0x5b9e_e955_5f84_d178];

/// Local-exposure luminance bilateral grid compute shader (`CS_ComputeLuminanceBilateralGrid`).
pub const BILATERAL_GRIDS: &[u64] = &[0xfd46_5200_3220_8bed];

pub const FOOTAGE: &[(u64, u8, u8)] = &[
    (0x007e_40d7_0587_a1b1, 0x04, 1),
    (0x0181_ff0a_1b0a_dbd7, 0x03, 4),
    (0x01fa_5b10_74b0_1cb5, 0x03, 1),
    (0x02f2_74e0_8d89_6d67, 0x01, 5),
    (0x0371_0110_445d_d3f0, 0x02, 23),
    (0x0488_901e_d30c_2d25, 0x02, 9),
    (0x07aa_b853_44f9_1b56, 0x02, 26),
    (0x07d0_9ef0_f23e_da72, 0x02, 24),
    (0x08b5_06b5_6d76_c1d4, 0x04, 15),
    (0x094e_02b2_ba47_565a, 0x02, 3),
    (0x0bad_1613_e415_5aca, 0x02, 2),
    (0x0c5a_ce3f_dbc4_3c6f, 0x02, 25),
    (0x0cda_dc33_b6fb_eb35, 0x01, 22),
    (0x1136_c06c_01cc_c8d2, 0x00, 1),
    (0x1b44_d533_f50d_4835, 0x00, 3),
    (0x1c59_1db9_3172_aa02, 0x04, 21),
    (0x233a_9426_95b3_a16d, 0x00, 15),
    (0x23c0_5049_9041_b44f, 0x01, 12),
    (0x243e_72cc_38ed_acd9, 0x04, 0),
    (0x24b9_25df_e700_331d, 0x02, 0),
    (0x25d2_404f_0ede_785f, 0x00, 0),
    (0x27d8_2d52_010d_7b1c, 0x00, 11),
    (0x27f7_7c42_79a3_1ead, 0x01, 6),
    (0x2aa0_6caf_cc9b_e3ea, 0x00, 8),
    (0x2bcf_98b4_8652_e35b, 0x00, 16),
    (0x2bd0_e023_2ddb_dbba, 0x04, 18),
    (0x303f_634b_db66_b653, 0x03, 26),
    (0x33f6_5d12_e28a_ab79, 0x04, 11),
    (0x35cd_5d17_870e_4f31, 0x00, 25),
    (0x3611_f5bf_2e53_a23c, 0x02, 20),
    (0x3a53_9f99_8fb5_bd97, 0x01, 24),
    (0x3a70_6a61_7e07_9d90, 0x03, 8),
    (0x3d46_c77e_d1fc_79c4, 0x04, 22),
    (0x427a_aa2f_e040_6a0f, 0x00, 17),
    (0x42a8_a4ec_55e6_de76, 0x04, 14),
    (0x438d_1406_9fe2_84a3, 0x00, 13),
    (0x4479_6931_6901_a209, 0x03, 22),
    (0x44c9_1386_11e1_541c, 0x03, 23),
    (0x4601_7ea7_90ed_462b, 0x01, 0),
    (0x46cb_8297_277a_177f, 0x00, 10),
    (0x46e2_b7ce_96f7_8e48, 0x10, 0),
    (0x4723_30ad_3116_5746, 0x01, 17),
    (0x472c_2b1f_c48e_32e3, 0x03, 11),
    (0x48c9_a7e3_88b1_2ac4, 0x03, 5),
    (0x49b3_486b_5151_72f4, 0x04, 7),
    (0x4f8a_ca5d_df82_daf6, 0x04, 4),
    (0x5067_e33d_c8ca_8120, 0x04, 26),
    (0x5214_cf55_2d1d_b684, 0x01, 1),
    (0x526b_113a_835e_d9ea, 0x02, 8),
    (0x5360_41fa_5801_b245, 0x00, 9),
    (0x5389_fd0e_b39b_7d0c, 0x00, 6),
    (0x5538_a24a_629c_4fdb, 0x00, 5),
    (0x5681_feea_dbda_b38b, 0x03, 16),
    (0x5891_2183_103a_4951, 0x01, 19),
    (0x5b53_e400_ff00_c55b, 0x04, 3),
    (0x5b66_81af_7072_d1b1, 0x04, 17),
    (0x5d98_b8bb_1734_b4a9, 0x00, 2),
    (0x5ee8_2d34_cf44_eb71, 0x01, 13),
    (0x62ea_706a_3042_a7f5, 0x01, 9),
    (0x6307_2f2b_3949_7197, 0x04, 19),
    (0x6aaf_4772_728f_4739, 0x02, 13),
    (0x6bdb_4eb6_9a83_d54f, 0x04, 25),
    (0x711f_df99_a662_5e1c, 0x04, 23),
    (0x75df_5906_9f8d_6a0f, 0x01, 15),
    (0x76f2_991e_eb51_010a, 0x03, 24),
    (0x7ac4_84b2_69b4_8741, 0x02, 7),
    (0x7af6_9964_aec4_6ab5, 0x03, 14),
    (0x7d2e_e2bb_ee71_ce75, 0x01, 11),
    (0x7da5_b354_cbc2_04ef, 0x04, 20),
    (0x7f8f_fd06_745f_5a03, 0x03, 18),
    (0x8029_2e42_ba94_7d8b, 0x01, 7),
    (0x83b7_b8f2_4ddd_d4da, 0x02, 11),
    (0x8dae_1156_2852_5b6a, 0x02, 15),
    (0x8ea2_e278_6d42_2167, 0x01, 4),
    (0x907c_a2d9_45bc_4418, 0x03, 10),
    (0x91a6_82a8_20e3_c128, 0x02, 1),
    (0x91aa_b1b7_bdd6_c1f3, 0x01, 3),
    (0x9321_d342_fcbe_447f, 0x01, 18),
    (0x9498_33c1_67a2_2fe4, 0x04, 13),
    (0x9b09_53fb_0b77_687c, 0x03, 2),
    (0x9b78_d661_7e4d_b70d, 0x03, 0),
    (0x9d08_9002_f646_775a, 0x02, 21),
    (0x9dfb_aed4_8d5f_f8b3, 0x00, 14),
    (0x9eb4_dd19_4d0d_237d, 0x04, 8),
    (0xa1d2_346e_94ef_39f2, 0x03, 19),
    (0xa280_94de_33bd_8404, 0x04, 12),
    (0xa2ae_758e_6085_fdc0, 0x03, 20),
    (0xa633_393a_1139_6254, 0x04, 24),
    (0xa6a5_9a08_2b64_2ca9, 0x00, 21),
    (0xa709_86e3_746e_e630, 0x00, 12),
    (0xa75a_1fb6_875d_b9bd, 0x02, 18),
    (0xa867_2fa5_1700_9d0a, 0x00, 18),
    (0xa8df_fa00_b7c9_6705, 0x03, 7),
    (0xa8f9_1d17_ab29_2cf3, 0x04, 16),
    (0xab4d_30e5_afee_8b4a, 0x03, 15),
    (0xabcb_0f95_07a6_d41b, 0x04, 6),
    (0xb142_06ea_33d3_480b, 0x02, 10),
    (0xb3b0_ef41_db9e_b581, 0x00, 26),
    (0xb41c_7861_d683_d949, 0x01, 21),
    (0xb4db_9830_8c63_f121, 0x02, 12),
    (0xb561_fe27_b6e1_2b7e, 0x02, 4),
    (0xb57f_2972_98fb_171f, 0x00, 19),
    (0xbb2a_dcb1_0664_6e45, 0x02, 22),
    (0xbf8c_43a2_30c5_fc71, 0x03, 6),
    (0xbfcb_76de_d358_bbdd, 0x02, 6),
    (0xc07c_a62f_39a1_6770, 0x00, 22),
    (0xc216_2df4_11b4_7c16, 0x01, 16),
    (0xc387_8e7e_ee5a_e6e5, 0x00, 0),
    (0xc45e_2d3a_bb11_d55e, 0x03, 13),
    (0xc7e5_45d7_fc81_bc15, 0x01, 23),
    (0xcb13_3ce2_4a97_23b1, 0x03, 21),
    (0xce54_d176_dbb5_1187, 0x03, 9),
    (0xce95_736d_bd76_c98e, 0x02, 14),
    (0xd2b6_da7d_02bd_1925, 0x01, 25),
    (0xd39e_e287_b59f_50ec, 0x01, 20),
    (0xd3d7_d120_d10d_4ce2, 0x03, 25),
    (0xd46e_36cf_4c37_bd3a, 0x00, 7),
    (0xd4e3_b8d4_c644_9c5f, 0x01, 8),
    (0xd4fa_c2b3_fa41_4fce, 0x00, 20),
    (0xd5bb_ca1d_04f0_c51b, 0x03, 3),
    (0xd731_20f9_de2c_6a9a, 0x02, 5),
    (0xda8a_0f5d_4e59_6d02, 0x04, 10),
    (0xdc75_aacd_ee00_949b, 0x01, 10),
    (0xdde8_6dea_c4a4_e595, 0x00, 4),
    (0xe1fc_199c_4ced_e67f, 0x02, 19),
    (0xe7ef_d3b0_67aa_6319, 0x02, 16),
    (0xeaa4_5030_82cf_5d84, 0x04, 5),
    (0xeba6_7f4b_e6ee_270c, 0x01, 2),
    (0xed64_e809_b8cf_4ec3, 0x00, 23),
    (0xee47_3255_7ba1_0a12, 0x01, 26),
    (0xefb0_123a_5316_1dac, 0x04, 9),
    (0xf36d_6338_7e0b_d72a, 0x03, 17),
    (0xf825_ad61_b5cb_bcbd, 0x04, 2),
    (0xf84b_231d_540e_6deb, 0x02, 17),
    (0xf876_7e34_ca0f_8ab2, 0x00, 24),
    (0xfaae_a52c_612f_153a, 0x01, 14),
    (0xfea2_7da1_835f_17f4, 0x03, 12),
];
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub join: bool,
    pub vignette_off: bool,
}

pub fn footage_entry(hash: u64) -> Option<(u8, u8)> {
    FOOTAGE
        .binary_search_by_key(&hash, |&(h, _, _)| h)
        .ok()
        .map(|i| (FOOTAGE[i].1, FOOTAGE[i].2))
}

pub fn joined(hash: u64) -> bool {
    matches!(cache_tag(hash), Some(41 | 42 | 44 | 45 | 46 | 47 | 48 | 49 | 51 | 53))
}

pub fn vignette_only(hash: u64) -> bool {
    matches!(cache_tag(hash), Some(43 | 50 | 52))
}

pub fn needs_layer_constants(hash: u64) -> bool {
    cache_tag(hash).is_some()
}

pub fn tag(hash: u64, settings: Settings) -> Option<u64> {
    if PROGRAMS.contains(&hash) {
        if settings.join {
            Some(41)
        } else if settings.vignette_off {
            Some(43)
        } else {
            None
        }
    } else if settings.join && BLITS.contains(&hash) {
        Some(42)
    } else if settings.join && LUT_BAKERS.contains(&hash) {
        Some(44)
    } else if settings.join && UI_BLITS.contains(&hash) {
        Some(45)
    } else if settings.join && CALIBRATION.contains(&hash) {
        Some(46)
    } else if settings.join && SCREENSHOTS.contains(&hash) {
        Some(47)
    } else if settings.join && UI_BLURS.contains(&hash) {
        Some(48)
    } else if LATE_COMPOSITES.contains(&hash) {
        if settings.join {
            Some(49)
        } else if settings.vignette_off {
            Some(50)
        } else {
            None
        }
    } else if BILATERAL_GRIDS.contains(&hash) {
        if settings.join {
            Some(51)
        } else if settings.vignette_off {
            Some(52)
        } else {
            None
        }
    } else if settings.join && footage_entry(hash).is_some() {
        Some(53)
    } else {
        None
    }
}

pub fn cache_tag(hash: u64) -> Option<u64> {
    tag(hash, Settings { join: true, vignette_off: false })
}

pub const UI_BLIT: u64 = UI_BLITS[0];

/// Compatibility with old launcher startup calls. Cache contents now support
/// live switching in either direction. The GPU supplies the gating constants.
pub fn set_ui_blit(_enabled: bool) {}


/// True for cache tags whose lowering replays one or more `.ll` join IRs from
/// `shaders/hdr/` (composite, LUT baker, calibration, screenshot, UI blur,
/// late composite, and footage blends).
pub(super) fn uses_join_ir(tag: u64) -> bool {
    matches!(tag, 41 | 44 | 46 | 47 | 48 | 49 | 53)
}

type Place = (usize, usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LutBaker {
    pub params_site: Place,
    pub lut_site: Place,
    pub store_site: Place,
    pub gamut_compress: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct UiBlit {
    pub scale: Place,
    pub reg: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Calibration {
    pub params_site: Place,
    pub sample: Place,
    pub scene: [Value; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Screenshot {
    pub sample: Place,
    pub frame: [Value; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct UiBlur {
    pub export: Place,
    pub ap1: [Value; 3],
    pub gamma: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FilmGrain {
    /// `s_buffer_load_dwordx8 s[data..data+8], params, 0x70`.
    pub blend_load: Place,
    pub strength_reg: u8,
    pub compress_reg: u8,
    pub soft_light: Value,
    pub overlay: Value,
    pub sqrts: [(Place, u8, Value); 3],
    pub darks: [(Place, u8, Value, Value, Value); 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SdrEffects {
    /// `use_luts` SGPR value (`s_buffer_load_dword` at 0x514 of params) in `PS_Composite*`.
    pub use_luts: Option<Value>,
    /// `s_buffer_load_dwordx8 s[data..data+8], params, 0x230` (vignette `white` at `data + 6`).
    pub vig_white: (Place, u8),
    /// Present on the 8 `*Noise` `PS_Composite*` variants and `PS_LateComposite`.
    pub film_grain: Option<FilmGrain>,
    /// In `PS_Composite*`: decode site right before the final `ComputeExposureLuminance`.
    pub composite_decode: Option<(Place, [Value; 3])>,
    /// In `PS_LateComposite`: encode site right after the 2D scene `image_sample`.
    pub late_encode: Option<(Place, [Value; 3])>,
    /// In `PS_LateComposite`: decode site at `exp mrt0`.
    pub late_export: Option<Place>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DynamicGradient {
    /// Three final `(tmp * gh)` multiplies: `(place, dst_reg, scene, gv, gh)`.
    pub muls: [(Place, u8, Value, Value, Value); 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LocalExposure {
    pub load: Place,
    /// SGPRs holding `[shadow_contrast, highlight_contrast, detail_contrast]`.
    pub regs: [u8; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CompositeEffects {
    pub dynamic_gradient: DynamicGradient,
    /// Clamped `v_fma_f32` producing `bloom_weight` and its destination VGPR.
    pub bloom_weight: (Place, u8),
    /// Pre-tonemap vignette `v_mul_legacy_f32` feeding bloom (separate from `find_tint`).
    pub bloom_vignette: Option<(Place, u8)>,
    /// `PS_Composite*` only: lens flare params load and intensity SGPR (`0x40.x`).
    pub lens_flare: Option<(Place, u8)>,
    /// `PS_Composite*` only: local exposure contrast load (`0x3c4.xyz` or `0x3c0.yzw`).
    pub local_exposure: Option<LocalExposure>,
    /// `PS_Composite*` only: clamped `v_fma_f32` producing `scotopic_weight`.
    pub scotopic_weight: Option<(Place, u8)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Footage {
    pub tex_set: u8,
    pub mode: u8,
    /// `s_buffer_load_dwordx4 s[d..d+4], params, 0x190` in BB0 and `d` (`is_hdr` SGPR).
    pub mode_samplers: (Place, u8),
    /// First `s_buffer_load_dword s_, params, 0x1a8` (`reference_white`).
    pub white_load: Place,
    /// `tex_set == 0` only: `0x1b0` load + SGPR and the 3 gamma-2.2 `v_exp_f32` sites paired with pre-log src.
    pub gamma22: Option<((Place, u8), [(Place, u8, Value); 3])>,
    /// `tex_set == 4` only: last `v_mul_legacy_f32` place and `[R, G, B]` `(dst_vreg, pre_fg, post_fg)`.
    pub ictcp_scale: Option<(Place, [(u8, Value, Value); 3])>,
    /// `blend_alpha` SSA value from `v_cmpx_ge_f32 exec, 0, v_alpha` in BB0.
    pub blend_alpha: Value,
    /// Pre-Reinhard `fg` `[R, G, B]` SSA values after invert.
    pub fg_rgb: [Value; 3],
    /// Raw background `[R, G, B]` SSA values from `image_sample dmask:0x7`.
    pub bg_rgb: [Value; 3],
    /// `exp mrt0` site for non-entity-masked variants.
    pub export: Option<Place>,
    /// Entity-masked variant: `(first_cndmask_place, [blended_r, blended_g, blended_b])`.
    pub entity_mask: Option<(Place, [Value; 3])>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Sites {
    pub lut: Option<Site>,
    pub blit: Option<Blit>,
    pub lut_baker: Option<LutBaker>,
    pub ui_blit: Option<UiBlit>,
    pub calibration: Option<Calibration>,
    pub screenshot: Option<Screenshot>,
    pub ui_blur: Option<UiBlur>,
    pub sdr_effects: Option<SdrEffects>,
    pub composite_effects: Option<CompositeEffects>,
    pub footage: Option<Footage>,
    pub masks: [Option<(usize, usize, u8)>; 2],
    pub hdr_flag: Option<Place>,
    pub bloom: Option<Place>,
    pub finite_adds: Option<[Place; 3]>,
}


/// The blit's shoulder: the instruction (block, place) that makes the factor the picture is
/// scaled by, the register it writes, and the title's transfer mode (0 gamma, 1 sRGB, 2 scRGB,
/// 3 PQ).
///
/// The shape, as in 76cf21306691cd0c: `v_mul_legacy_f32 f, a, b` whose result the next three
/// instructions each multiply a channel by (`v_mul_legacy_f32 x, f, c`), and the mode the
/// first dword of `s_buffer_load_dwordx2 .., .., 0x000058`.
#[derive(Clone, Copy)]
pub(super) struct Blit {
    pub shoulder: Place,
    pub reg: u8,
    pub mode: Value,
    pub brightness: Option<[(Place, u8, Value); 3]>,
}

/// Where the join goes in a composite and what it is handed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Site {
    /// The LUT's sample (`image_sample_lz`, 3-D).
    pub sample: Place,
    /// The picture before the grade: red, green, blue.
    pub ungraded: [Value; 3],
    /// The three values scaled by 14 on the way to the LUT's coordinates.
    pub grade_log: [Value; 3],
    /// The coordinate's scale and offset.
    pub lut_scale: Value,
    pub lut_offset: Value,
    /// The composite's own read of its HDR flag (`s_buffer_load_dword`, byte 12 of the
    /// constants at table +0x500): block and place.
    pub hdr_flag: Option<Place>,
}

pub(super) fn finite_composite(hash: u64) -> bool {
    matches!(hash, 0x6318_f669_e4f1_7d65 | 0x7c64_9c42_2f62_08e4)
}

pub(super) fn sites(p: &Program, hash: u64) -> Sites {
    let tag = cache_tag(hash);
    let finite = finite_composite(hash);
    if tag.is_none() && !finite {
        return Sites::default();
    }

    let code = Code::new(p);
    let mut sites = Sites::default();
    if matches!(tag, Some(41 | 43)) {
        sites.masks = [
            logged(hash, find_vignette(&code)),
            logged(hash, find_tint(&code)),
        ];
    }
    if tag == Some(41) {
        sites.hdr_flag =
            find_cb_load(&code, 0x500, "s_buffer_load_dword", 12, None).map(|(site, _, _)| site);
        sites.composite_effects = logged(hash, find_composite_effects(&code));
    }
    if tag == Some(41) || finite {
        if let Some((mut lut, adds)) = logged(hash, find(&code)) {
            if finite {
                sites.finite_adds = Some(adds);
            }
            if tag == Some(41) {
                lut.hdr_flag = sites.hdr_flag;
                sites.lut = (lut.hdr_flag.is_some()).then_some(lut);
                if lut.hdr_flag.is_none() {
                    eprintln!("HDR-JOIN {hash:016x}: not joined: composite HDR flag is absent");
                }
            }
        }
    }
    if tag == Some(41) {
        sites.sdr_effects = logged(
            hash,
            find_composite_sdr_effects(&code, sites.lut.map(|s| s.sample)),
        );
    }
    if tag == Some(42) {
        sites.blit = logged(hash, find_blit(&code, hash));
    }
    if tag == Some(44) {
        sites.lut_baker = logged(hash, find_lut_baker(&code));
    }
    if tag == Some(45) {
        sites.ui_blit = logged(hash, find_ui_blit(&code));
    }
    if tag == Some(46) {
        sites.calibration = logged(hash, find_calibration(&code));
    }
    if tag == Some(47) {
        sites.screenshot = logged(hash, find_screenshot(&code));
    }
    if tag == Some(48) {
        sites.ui_blur = logged(hash, find_ui_blur(&code));
    }
    if matches!(tag, Some(49 | 50)) {
        sites.masks[0] = logged(hash, find_vignette(&code));
    }
    if tag == Some(49) {
        sites.sdr_effects = logged(hash, find_late_composite_sdr_effects(&code));
    }
    if matches!(tag, Some(51 | 52)) {
        sites.masks[0] = logged(hash, find_bilateral_vignette(&code));
    }
    if tag == Some(51) {
        sites.composite_effects = logged(hash, find_bilateral_effects(&code));
    }
    if tag == Some(53)
        && let Some((layout_flags, mode)) = footage_entry(hash)
    {
        sites.footage = logged(hash, find_footage(&code, layout_flags, mode));
    }
    if finite {
        sites.bloom = unique(code.insts().filter_map(|(b, i, inst, _)| {
            let Fields::Image {
                rsrc,
                dim: 1,
                dmask,
                ..
            } = inst.fields
            else {
                return None;
            };
            (inst.name() == "image_sample"
                && dmask & 7 == 7
                && descriptor(&code, inst, scalar(rsrc)?, 0x4e0).is_some())
            .then_some((b, i))
        }));
    }
    sites
}

/// What a joined program's cache key takes: all join function texts.
pub(super) fn digest() -> &'static [u8; 32] {
    static DIGEST: OnceLock<[u8; 32]> = OnceLock::new();
    DIGEST.get_or_init(|| {
        let mut h = blake3::Hasher::new();
        h.update(super::join::HDR.as_bytes());
        h.update(super::join::HDR_LUT.as_bytes());
        h.update(super::join::HDR_CALIBRATION.as_bytes());
        h.update(super::join::HDR_SCREENSHOT.as_bytes());
        h.update(super::join::HDR_BLUR.as_bytes());
        h.update(super::join::HDR_SDR_ENCODE.as_bytes());
        h.update(super::join::HDR_SDR_DECODE.as_bytes());
        h.update(super::join::HDR_FOOTAGE.as_bytes());
        h.update(super::join::HDR_FOOTAGE_ICTCP.as_bytes());
        *h.finalize().as_bytes()
    })
}
