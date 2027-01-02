//! Native pack rules from EngineHook (GPL-3.0-or-later, see ATTRIBUTION.md).
//!
//! Active by default at pack creation (`LARP_PACK_EH_TUNING=0` opts out and
//! restores the stock fog recipe). Only a translated usual compute form can be changed. The
//! tests retain the complete cross-reference, including incompatible rows.
//! In particular the 240 lamp readers expect six light bits and two history
//! bits in EngineHook. Tequila has eight light bits and separate history.
//!
//! Of 329 distinct containers, 26 have DLL builtins and six more have
//! Native HLSL. Of the rest, 230 are lamp readers, 62 have other Tequila
//! paths, four are unported hair solves and one is the fog rule below.

use super::{Made, Stage, USUAL, bindings, emit, ours};
use larp_shader::{
    Container, HwStage, NativeProgram, ResourceType, RootType, gfx10, io, ir, resource, spill,
    structure,
};
use std::sync::OnceLock;

struct Rule {
    // Big-endian BLAKE3 words. Only the first is used to find a candidate.
    hash: [u64; 4],
    digest: u128,
    run: fn(&NativeProgram, &mut ir::Program, &resource::Resources) -> Option<()>,
}

const FOG: u64 = 0xe9f0_44cc_2135_ac16;
const RULES: &[Rule] = &[Rule {
    hash: [
        FOG,
        0x5695_3391_96a5_9da8,
        0x1ed9_b3eb_562d_ae9b,
        0x6286_0c21_0aba_f586,
    ],
    digest: 0x76e419dd_e536350b_d0175078_9904a413,
    run: one_level,
}];

fn opt_in(value: Option<&str>) -> bool {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        None | Some("") | Some("1") | Some("on") | Some("true") => true,
        Some("0") | Some("off") | Some("false") | Some("none") => false,
        _ => false,
    }
}

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| opt_in(std::env::var("LARP_PACK_EH_TUNING").ok().as_deref()))
}

// The DLL is built separately. Check its actual hash literals at compile time
// so adding a builtin for a candidate disables it even on another vendor.
// Neither the renderer source nor a second list of builtins ships in the pack.
const DLL: &str = include_str!("../../../native/crates/tequila-pc/src/render/pack.rs");

const fn listed(source: &str, hash: u64) -> bool {
    let s = source.as_bytes();
    let mut i = 0;
    while i + 1 < s.len() {
        if s[i] != b'0' || s[i + 1] != b'x' {
            i += 1;
            continue;
        }
        i += 2;
        let mut value = 0u64;
        let mut digits = 0;
        while i < s.len() {
            let digit = match s[i] {
                b'0'..=b'9' => s[i] - b'0',
                b'a'..=b'f' => s[i] - b'a' + 10,
                b'A'..=b'F' => s[i] - b'A' + 10,
                b'_' => {
                    i += 1;
                    continue;
                }
                _ => break,
            };
            value = (value << 4) | digit as u64;
            digits += 1;
            i += 1;
        }
        if digits == 16 && value == hash {
            return true;
        }
    }
    false
}

/// Whether the renderer has a program of its own for `hash`.
#[cfg(test)]
pub(super) fn has_builtin(hash: u64) -> bool {
    listed(DLL, hash)
}

const fn available() -> [bool; RULES.len()] {
    let mut yes = [false; RULES.len()];
    let mut i = 0;
    while i < RULES.len() {
        yes[i] = !listed(DLL, RULES[i].hash[0]);
        i += 1;
    }
    yes
}

fn rules(on: bool, only: Option<u64>) -> impl Iterator<Item = &'static Rule> {
    const FREE: [bool; RULES.len()] = available();
    RULES.iter().zip(FREE).filter_map(move |(rule, free)| {
        let h = rule.hash[0];
        (on && free
            && only.is_none_or(|id| h == id)
            && !emit::hdr_join::needs_layer_constants(h)
            && !emit::rr_raw(h)
            && !super::strands::HASHES.contains(&h)
            && !super::SUN_TILES.contains(&h)
            && ours::of(h, HwStage::Cs).is_none()
            && ours::native(h, HwStage::Cs).is_none()
            && ours::raw(h).is_none()
            && ours::without_rays(h).is_none())
        .then_some(rule)
    })
}

pub(super) fn recipe(out: &mut String) {
    append(out, enabled());
}

fn append(out: &mut String, on: bool) {
    // Before::changed sees both addition and removal of a line. Leave the
    // common digest alone, including when a builtin supersedes a rule.
    for rule in rules(on, None) {
        let version = blake3::hash(include_bytes!("eh_tuning_rows.rs"));
        out.push_str(&format!(
            "\n{:016x} {}",
            rule.hash[0],
            &version.to_hex()[..16]
        ));
    }
}

impl Rule {
    fn recognizes(&self, digest: [u8; 16], hash: &[u8; 32]) -> bool {
        self.digest.to_be_bytes() == digest
            && self
                .hash
                .iter()
                .flat_map(|w| w.to_be_bytes())
                .eq(hash.iter().copied())
    }

    fn translate(&self, container: &[u8], native: &NativeProgram, base: &Made) -> Option<Vec<u8>> {
        let c = Container::parse(container).ok()?;
        if !self.recognizes(c.digest, blake3::hash(container).as_bytes()) {
            return None;
        }
        let mut p = spill::build(native).ok()?;
        let st = structure::structure(&p).ok()?;
        let res = resource::track(&p, &native.layout, native.stage, Some(&st)).ok()?;
        (self.run)(native, &mut p, &res)?;
        let io = io::raise(&p, native).ok()?;
        let host = emit::emit(&c, native, &p, &st, &io, &res).ok()?;
        if host.unbounded_promoted_cbv().is_some()
            || bindings::written_for(&host, native, Some(base.hash)).ok()? != base.bindings
        {
            return None;
        }
        Some(host.dxil)
    }
}

fn selected(on: bool, stage: HwStage, base: &Made) -> Option<&'static Rule> {
    if !on
        || stage != HwStage::Cs
        || base.stage != Stage::Compute
        || base.form != USUAL
        || base.ours
    {
        return None;
    }
    rules(on, Some(base.hash)).next()
}

pub(super) fn tune(container: &[u8], native: &NativeProgram, base: &mut Made) {
    let Some(rule) = selected(enabled(), native.stage, base) else {
        return;
    };
    // Keep the successful ordinary translation on a missed form or converter error.
    let changed = super::guarded(|| {
        Ok(structure::without_live_quads(|| {
            rule.translate(container, native, base)
        }))
    });
    if let Ok(Some(code)) = changed {
        base.code = code;
    }
}

// one_level::at_level_0. These three single-mip views are specific to this
// container. The other fog shader (577248728544d74b) has Native HLSL.
// Resolve the descriptor via the tracked scalar load, never a VGPR number.
const VIEWS: [u32; 3] = [338, 340, 341];
const PLACES: usize = 14;

fn view(native: &NativeProgram, res: &resource::Resources, site: resource::Site) -> Option<usize> {
    let desc = res
        .descriptors
        .iter()
        .find(|d| d.site == site && d.role == resource::Role::Resource)?;
    let resource::Source::Loaded { load, first } = desc.source else {
        return None;
    };
    let (_, a) = res.scalar.iter().find(|(s, _)| *s == load)?;
    let root = native.layout.get(a.param)?;
    if root.root != RootType::Table || a.dynamic.is_some() || a.offset % 4 != 0 {
        return None;
    }
    let offset = a.offset / 4 + u32::from(first);
    let used = native.used.iter().find(|u| {
        u.slot == root.slot && u.root == RootType::Table && u.table_offset_dwords == offset
    })?;
    if used.kind != ResourceType::Srv || used.dwords != 8 {
        return None;
    }
    VIEWS.iter().position(|&v| v == used.lower_bound)
}

fn one_level(native: &NativeProgram, p: &mut ir::Program, res: &resource::Resources) -> Option<()> {
    let mut counts = [0; 3];
    let mut sites = Vec::new();
    for (b, block) in p.blocks.iter().enumerate() {
        for (i, inst) in block.insts.iter().enumerate() {
            if inst.name() != "image_sample" {
                continue;
            }
            let v = view(native, res, (b, i))?;
            let mask = if v == 0 { 1 } else { 7 };
            if !matches!(inst.fields, gfx10::Fields::Image { dim: 1, dmask, unorm: false, .. } if dmask == mask)
            {
                return None;
            }
            counts[v] += 1;
            // Same operands and control flow, hence the same SSA, structure
            // and resources. Verify all instructions before changing any.
            let mut replacement = inst.machine.clone();
            replacement.opcode = 0x27;
            *replacement.words.first_mut()? |= 7 << 18;
            if replacement.name() != Some("image_sample_lz")
                || replacement.fields(p.wave64) != inst.fields
            {
                return None;
            }
            sites.push((b, i, replacement));
        }
    }
    if counts != [PLACES; 3] {
        return None;
    }
    for (b, i, replacement) in sites {
        p.blocks[b].insts[i].machine = replacement;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Before, Card, Tight};
    use std::collections::{BTreeSet, HashSet};
    use std::path::Path;

    // Union of a0f91fc, d20f72b (+lamp-tiles, raw-rays) and 8246067
    // (+hair-strands, hair-blur). Each ID is the big-endian BLAKE3 prefix
    // from containers.rs, joined by digest to the actual program lists.
    // Keep exclusions out of the executable. An absent DLL entry does not
    // imply the shader is eligible for another pass.
    #[rustfmt::skip]
    const ROWS: &[(&str, &[u64])] = &[
        // emit/by_hash/code.rs already repairs the dispatch, fog bounds, water
        // initialization, reflection LDS and stores, and shadow classifiers.
        ("repair-mesh-record", &[0x792a_f18f_4ca4_c474]),
        ("repair-fog-tiles", &[0x022e_b453_1da1_421b]),
        // 559d and 926c also have dedicated edge and water replacements.
        ("repair-tile-edges", &[0x559d_9f01_84e1_5fe3]),
        ("repair-start-values", &[
            0x5dc3_b259_8662_2949, 0x6f22_5b64_1c5b_0708, 0x6871_d6e4_b3ac_9a10, 0xa101_79ab_7eda_0dc3,
        ]),
        ("repair-reflection-tile", &[
            0x7188_3e40_620a_567a, 0x0ffd_3b91_1e35_e7d0, 0x6547_aeee_f562_cc81, 0x3499_2f2b_65a7_89a5,
            0xcdaa_46da_629c_a631,
        ]),
        ("repair-full-reflections", &[0x6338_1c32_50b2_87fa, 0xff6f_df23_ce0b_9048, 0x9a33_a94e_2820_9a2f]),
        ("repair-water-columns", &[0x926c_46ba_b3b8_6bd6]),
        ("repair-tiles-outside", &[
            0xeae3_498e_6553_afa8, 0x6735_3810_417f_6c19, 0xb8f3_f797_9d6b_bc50, 0x4e9b_58cc_637d_9272,
        ]),
        // All eleven belong to the DLL at load time (untraced_rays_opt.rs).
        ("repair-untraced-rays", &[
            0x5bd8_c98d_531f_1ffb, 0xc2e7_9432_ea3a_a5fe, 0xb1ef_93ea_4cf2_4e66, 0xc6e2_5bcb_f786_246b,
            0xefa0_8e9c_39dd_660b, 0x70b2_05a9_bd63_b9f0, 0xcdaa_46da_629c_a631, 0x1069_ceb5_74bc_92ca,
            0x3499_2f2b_65a7_89a5, 0x441c_0b39_40dd_fa2d, 0xa1e3_9804_6e06_4c21,
        ]),
        // Incompatible atlas format. All 240 stay with Tequila.
        ("repair-lamp-shadows", &[
            0x6495_2657_564a_c80b, 0x6779_f6d8_f122_374e, 0x3406_fa59_069f_6845, 0x54d2_09e7_e321_ba05,
            0x7b53_bfb9_08e6_00dc, 0xa054_e7d6_0e88_2066, 0x05a8_a301_c000_3780, 0xcf56_badd_6a32_cc9d,
            0x53ee_2d90_5216_5a37, 0xfd90_18fe_6521_9125, 0x70f2_1bca_39f8_ad66, 0x28c7_0aed_4966_6625,
            0x8017_57b6_b310_456b, 0x657f_de7e_6b7c_5022, 0x346e_ad06_ac8c_69f3, 0x7394_89f7_26fc_39f8,
            0xc27f_b374_4d62_85f9, 0x5c32_8c66_aebf_35c2, 0xfccd_4ff7_9c0c_664d, 0xbf18_e271_8c0d_440e,
            0xbb7f_9baf_4d30_9834, 0xf51f_10b8_8479_4568, 0xfab9_4469_0f73_6227, 0x6118_bc6c_af96_212f,
            0x355d_c0e2_e6c6_be4e, 0x252d_7d19_1838_2b30, 0xbebb_ced6_b695_d236, 0x0390_f221_4e12_203c,
            0xd36c_1d9b_2c71_eb0e, 0x7e61_ded8_e3ae_2371, 0x8dc0_57ff_021f_c7f1, 0x40bb_5387_94d4_2890,
            0xe5a6_ec76_5799_0b89, 0x8087_9448_645a_5770, 0xf53c_e312_34b7_4ced, 0x0ec9_2cc4_249a_78bb,
            0xa4d6_fe2c_1450_281b, 0xcfa4_81f1_3ee3_3032, 0xe719_b4c6_e4da_60b5, 0x2891_d4c7_23a1_1554,
            0x823f_b457_5dce_e101, 0x7359_cd38_fb6f_4e5f, 0xa2f4_056b_2111_5d43, 0x56f4_61b6_8c70_d514,
            0x611b_6752_059e_35b4, 0xb3ce_e404_a043_4d80, 0x76c4_1221_2231_2996, 0xea9a_83af_99e2_36cf,
            0x5af7_70c4_5604_f8ce, 0xd224_d52e_1668_c641, 0x7d60_80c4_c5f3_ac28, 0xeb85_ee57_dc64_978f,
            0x995b_a081_f7e2_b0cd, 0xf9ee_2986_6711_515f, 0xc98e_bb5a_3f6d_dddf, 0x91c9_a011_3a71_a427,
            0x5654_7b83_7d99_25bd, 0x0d95_a0ce_b34f_c6f1, 0x8efe_fcb5_85ea_794b, 0x1cfc_0a25_5885_7e87,
            0x92ef_2381_790a_1276, 0x70b3_df80_90a4_7177, 0x04fd_4201_76be_05c1, 0xbe64_0574_342f_9145,
            0x19fa_793c_5888_7164, 0x5d6f_2241_0f59_49b7, 0xc486_b5b0_9986_94d8, 0xa36c_8b66_17d1_f517,
            0x1126_0829_9bba_6140, 0x48e7_4d16_cbfa_45e3, 0xa9e0_8165_2a1a_ef19, 0xe9dc_7a3a_cfe9_caae,
            0x0199_9631_eaaf_e981, 0x68f0_5ab8_6267_6b0d, 0xea32_2c53_00aa_2796, 0x05e6_6d0b_e49e_027a,
            0x323b_3764_101b_1296, 0x2b4c_2361_1363_ca49, 0x9ea0_bbe2_3e1d_1aad, 0x1cd9_bc63_4417_a981,
            0x4683_848e_8495_2ab8, 0x5911_a3b7_0901_99fb, 0xe976_a8bd_c0d7_f6a6, 0x7fb7_50dd_1165_07fe,
            0xbc2a_04b3_6a53_0fb6, 0x9c51_ec9a_d7c1_e018, 0xd750_4152_0a65_6dbf, 0xef4b_e25f_16f1_9a5e,
            0xf582_38fa_543d_5ce3, 0x45fe_0471_e151_b08b, 0x0296_ce70_9dc0_1870, 0x0ee1_af2a_410b_17d8,
            0xfd94_0a43_c740_ed46, 0xcf9d_724b_b881_53e6, 0x7f17_32ff_a615_9eb1, 0x5a53_c4e2_b914_4bea,
            0xc37f_4bac_82b9_a6a2, 0xb98a_0ae5_593e_6369, 0x509c_6f56_87ee_4a8a, 0x039c_f97c_b388_5bc0,
            0xc18d_e7d1_04e5_6b65, 0xceb1_dd7a_bc4d_2de3, 0x21e7_1a82_55a2_3fba, 0x15a5_b58a_3a22_df2a,
            0xc8c9_598f_8c4d_a0f7, 0x7e39_ed4b_9938_3eeb, 0xb73d_6a34_ed8d_2839, 0xc544_60b5_beb4_c89e,
            0x911d_7fc4_b8c8_a0f2, 0xf3a9_177b_ae9c_d87f, 0xaebd_bf9c_e0be_6d84, 0x60b2_2761_0d3c_32bc,
            0x3be5_dacd_1837_226a, 0x9508_8e9d_d852_95fd, 0x78a7_a69c_077e_cfdc, 0x6f6b_8d4b_aad1_8e0c,
            0xe3bc_c531_6b65_b7b0, 0xc018_9175_9d6c_4f2f, 0xe96f_7139_032f_8f5d, 0x2c8d_5098_0feb_b198,
            0xfd7e_2d86_959f_135e, 0xaad4_5a3a_bf2d_d14e, 0xd45b_2b89_640b_f050, 0x49e7_7957_4d61_06dd,
            0xe6f7_b6d9_e22c_d324, 0xc269_316a_8fb1_aef4, 0xc3b4_b080_90e2_5acf, 0x20ff_9e83_8425_56e7,
            0xa236_7198_83c0_b1d8, 0xebc7_7e1c_efd4_3d5f, 0x5b9c_0195_37e6_1e8c, 0xdbba_add2_8af3_826d,
            0xae6c_afce_2e78_5964, 0x4757_c84d_e337_930b, 0x7db0_b7db_e919_8665, 0x81e8_9c94_c362_212c,
            0x612d_f297_5f09_11b8, 0x2b12_548e_a9a2_6733, 0xc27a_93c9_25d7_e8ae, 0xde68_993b_ba6a_d983,
            0x63fc_f180_886f_3ee9, 0xa526_d35f_b055_216b, 0x92b0_b849_091e_5555, 0x9f4f_b3cf_c4b1_ade5,
            0x4966_9a09_b183_ba66, 0xb091_1551_ad45_65d9, 0x3002_60ed_d287_4f2d, 0x3186_77e7_a4d2_85a0,
            0xc268_a62e_75a6_e6cd, 0x1dfc_591b_e994_933e, 0x926a_a2a3_78c4_5939, 0x8be3_f98f_633e_3561,
            0x3d47_9ec7_04a1_73fa, 0x3ba6_df7a_0d8c_e9cc, 0xce94_0b37_ace9_1453, 0xd935_5e2a_cf83_e22b,
            0xdc17_f8b8_8d0e_48a4, 0xd319_5a49_f853_9847, 0x2e51_149d_58cc_6777, 0xe3c5_c6e1_a15f_4cd2,
            0x677e_a27c_05f1_a634, 0x2df9_f97c_d658_6068, 0xba7e_8d0c_6d4f_e972, 0xeb4f_145a_7e05_68ee,
            0x0267_1957_78c9_df59, 0xecdb_5b42_6197_607e, 0x017e_20bf_5d2a_2258, 0xc0a9_1bf2_b86b_59ba,
            0xbb51_a45b_65f3_68b0, 0x785e_c243_9886_00c6, 0xa852_22ef_f5bb_9244, 0xd1ca_004e_d00c_1243,
            0x6714_207e_d48b_0464, 0xa9a0_b814_cd93_8ec0, 0x1b14_318c_a02e_eada, 0x19a0_f73f_65b2_12da,
            0xf7bf_a8a4_15de_8b34, 0x344e_3044_52dc_72d5, 0x3e7b_4f54_2f8d_f12c, 0x71fd_4098_91c4_0b7a,
            0x839a_71b2_ae1e_d3cc, 0xc599_cd4c_00f9_42b6, 0x5c05_25c0_cfb4_9a4c, 0xc9fd_5909_b862_647c,
            0x1702_071f_810b_ed34, 0x8e7b_d6d0_b2ec_dc6f, 0xbd8c_9aae_0855_b150, 0x0e44_bcc5_4eae_be5f,
            0x9d61_1ede_930e_5962, 0x98c5_128c_42d1_40fe, 0xedb2_f543_cc59_a381, 0x6992_feba_843e_3b84,
            0xa944_b2f7_3276_0372, 0xaf2e_b4e9_bca1_2fb6, 0x187f_0537_19d2_206e, 0xd1ba_b293_b985_5d7a,
            0xbd0f_6e95_fd36_67a0, 0x3e8a_d598_8701_d3f6, 0xc78c_8809_1754_e7c2, 0x960a_7c70_6257_ea0b,
            0x0aab_f997_8d6c_1976, 0xa243_de59_b2d0_11e6, 0xa9dc_a163_0af9_a7e2, 0x4ce2_1947_72fb_9fec,
            0xb2b2_4814_c181_f319, 0x0add_7758_6f25_189d, 0x84b8_a5a6_f75d_51ab, 0x4208_aa08_680e_120d,
            0x0d17_116c_ce6c_d5e3, 0x2c06_2bc4_2807_dc97, 0x7de7_af88_0c99_a7e4, 0x8c75_41bd_c15a_9357,
            0x1776_1234_145a_d256, 0xf785_6b17_a664_eb79, 0x7199_6c11_7964_b3e3, 0x6520_59bb_ff01_b947,
            0x5681_f3ef_ec02_7bb3, 0xb83c_0eb3_6755_cd84, 0x2383_3b14_3a9d_f9a1, 0x78f8_80b1_5bdf_527c,
            0x1a7d_bcfb_216e_d984, 0x9ae1_a9db_f3fb_93b7, 0x1fa4_9769_1eb7_c266, 0x60aa_3af5_24b8_e3d4,
            0x2374_acfc_10e2_856d, 0x4f09_104d_af5b_a5ca, 0x6207_4820_24c5_fd9b, 0xad88_120e_5ccc_108a,
            0xebe3_cfbb_7f58_9b5a, 0xaad1_9532_d778_0c6c, 0xec91_1cb3_a92d_21b4, 0x50a3_7379_dcc6_c285,
            0x5257_b845_b0f2_3ebc, 0xbb12_6ca8_a9cf_fa15, 0xb9bc_79bf_d027_7e66, 0xa836_ba3b_d6a5_b237,
            0xab5a_4fcf_d339_7eff, 0x88e2_0064_7897_70e2, 0x4707_2c7c_53d0_5ebc, 0xbfba_e74e_9628_64b5,
        ]),
        // Native replacement filters already average the nine samples.
        ("repair-lamp-filter", &[0xb1eb_5db3_61c1_0621, 0xc078_2359_1d4c_66c0]),
        ("hair-search", &[0x4842_6bae_580a_080c]),
        // New candidates only. EngineHook relies on Clean control-flow and
        // record proofs for capsule and swept-box rejection. No verified
        // equivalent in the pack IR. Never discard a collision on hash alone.
        ("hair-shapes", &[
            0xc47e_03e0_e394_6741, 0xf38a_fa09_3088_35a3, 0x4a05_640e_c167_18ad, 0x251d_57fa_0adf_0b53,
        ]),
        ("one-fill", &[0x488b_12f5_81b3_7bfc]),
        // Source-owned sibling first, then the verified compute rule.
        ("one-level", &[0x5772_4872_8544_d74b, 0xe9f0_44cc_2135_ac16]),
        ("one-texel", &[0x2dc3_64df_5d32_78b8, 0x940c_2635_dc13_12f4]),
        // Both replacements use ray_bin_offsets.hlsli.
        ("ray-jobs", &[0x2809_db6c_31de_483d, 0x9d1d_228b_02e5_6a96]),
        // Upstream optional schedules, all with existing replacements.
        ("sun-march", &[
            0x0a4e_ca09_cad1_51c0, 0xe500_8781_a83e_9e6d, 0xce30_cb33_0ef3_4306, 0x90f6_6a7c_e8cd_6085,
            0x481d_8caa_494c_661c, 0x87df_9971_1607_dd60, 0xa764_02b7_1586_13cf, 0xdf3a_ef23_e6df_0b24,
            0x919b_afe0_17d5_9512, 0xb307_7d23_eaff_71b8, 0x5d31_643f_fcd8_4085, 0x915e_d81e_a580_a276,
            0x776d_835d_a5ff_a646, 0xede5_9e0c_382b_d4d9, 0x8bbc_bda6_008e_aa37, 0x037b_a4fa_5aec_bf89,
        ]),
        ("step-reads-cloud", &[
            0x0a4e_ca09_cad1_51c0, 0xe500_8781_a83e_9e6d, 0xce30_cb33_0ef3_4306, 0x90f6_6a7c_e8cd_6085,
            0x481d_8caa_494c_661c, 0x87df_9971_1607_dd60, 0xa764_02b7_1586_13cf, 0xdf3a_ef23_e6df_0b24,
            0x919b_afe0_17d5_9512, 0xb307_7d23_eaff_71b8, 0x5d31_643f_fcd8_4085, 0x915e_d81e_a580_a276,
            0x776d_835d_a5ff_a646, 0xede5_9e0c_382b_d4d9, 0x8bbc_bda6_008e_aa37, 0x037b_a4fa_5aec_bf89,
        ]),
        ("step-reads-clear", &[
            0x0184_869d_6e47_e5fa, 0x8a7b_6807_6089_f7a8, 0x7c14_19b5_888b_6d38, 0xdd1a_1a81_67ae_636e,
            0x2862_e80a_e0bf_bd1f, 0x84ea_fa50_504b_c9ef, 0x756f_a3f4_e4b4_e935, 0xbc6c_a78d_5425_c179,
            0xc331_4946_6b53_52ed, 0xdb18_772f_ff8e_2c62, 0xc7fe_ccae_4e01_e454, 0x26cf_79a8_14c4_a7c8,
            0xbba9_0b2f_0ff2_eada, 0x85f8_e9ab_a7fd_e2a6, 0x9c66_37ef_8c1f_1d96, 0xb493_9788_e50c_1ed7,
        ]),
        // All four early_reads programs have builtins, as do one-fill,
        // hair-search and both one-texel programs.
        ("reads-antialias", &[0xdf11_dcd0_12cd_7382]),
        ("reads-temporal", &[0x34fb_51b8_a031_2e82]),
        ("reads-reflections", &[0x7188_3e40_620a_567a]),
        ("samples-later-air", &[0x731a_3917_1b56_8298]),
        ("late-lines-lights", &[0x1cd9_bc63_4417_a981, 0x6118_bc6c_af96_212f, 0x48e7_4d16_cbfa_45e3]),
        // Gamerviciado's dev row. Native producers already use the tile mean.
        ("repair-lamp-tiles", &[
            0x96cc_b14e_f981_fd85, 0x0e64_f14f_ae06_0d04, 0x002e_93a6_cc2a_a355, 0x07c9_3bfb_77fe_cebb,
            0xdbdb_f362_9872_7135,
        ]),
        // Beer RR, form 80. No independent roughness change.
        ("raw-rays", &[
            0xfd83_93c7_f4e0_e3da, 0x0494_59e0_c78e_0d50, 0x1127_6d0c_8bbe_180a, 0x03e3_e267_83a5_799b,
        ]),
        // Volteone fine_hair pair, already handled together by strands.rs.
        ("hair-strands", &[0x1df9_1ec8_1a67_8fd0]),
        ("hair-blur", &[0x3c0e_9845_3749_9224]),
    ];
    #[rustfmt::skip]
    const BUILTINS: &[u64] = &[
            0x002e_93a6_cc2a_a355, 0x07c9_3bfb_77fe_cebb, 0x0e64_f14f_ae06_0d04, 0x1702_071f_810b_ed34,
            0x2dc3_64df_5d32_78b8, 0x34fb_51b8_a031_2e82, 0x481d_8caa_494c_661c, 0x4842_6bae_580a_080c,
            0x488b_12f5_81b3_7bfc, 0x48e7_4d16_cbfa_45e3, 0x60aa_3af5_24b8_e3d4, 0x612d_f297_5f09_11b8,
            0x6495_2657_564a_c80b, 0x7188_3e40_620a_567a, 0x731a_3917_1b56_8298, 0x776d_835d_a5ff_a646,
            0x7c14_19b5_888b_6d38, 0x8bbc_bda6_008e_aa37, 0x90f6_6a7c_e8cd_6085, 0x940c_2635_dc13_12f4,
            0x96cc_b14e_f981_fd85, 0x9a33_a94e_2820_9a2f, 0xc7fe_ccae_4e01_e454, 0xdbdb_f362_9872_7135,
            0xdf11_dcd0_12cd_7382, 0xe5a6_ec76_5799_0b89,
        ];
    #[rustfmt::skip]
    const SOURCE_ONLY: &[u64] = &[
            0x0d95_a0ce_b34f_c6f1, 0x1cd9_bc63_4417_a981, 0x5772_4872_8544_d74b, 0x6118_bc6c_af96_212f,
            0x6f22_5b64_1c5b_0708, 0xa9a0_b814_cd93_8ec0,
        ];

    fn all() -> BTreeSet<u64> {
        ROWS.iter()
            .flat_map(|(_, ids)| ids.iter().copied())
            .collect()
    }

    #[test]
    fn existing_special_paths_keep_their_programs() {
        let row = |name| ROWS.iter().find(|r| r.0 == name).unwrap().1;
        let lamps = row("repair-lamp-shadows");
        assert_eq!(lamps.len(), 240);
        assert_eq!(
            lamps
                .iter()
                .filter(|h| !BUILTINS.contains(h) && !SOURCE_ONLY.contains(h))
                .count(),
            230
        );
        assert_eq!(
            [row("hair-strands")[0], row("hair-blur")[0]],
            crate::strands::HASHES
        );
        assert!(row("raw-rays").iter().all(|&h| emit::rr_raw(h)));
        let rays =
            include_str!("../../../native/crates/tequila-pc/src/render/untraced_rays_opt.rs");
        assert!(row("repair-untraced-rays").iter().all(|&h| listed(rays, h)));
        assert!(rules(true, None).all(|r| !emit::hdr_join::needs_layer_constants(r.hash[0])));
    }

    #[test]
    fn every_row_accounted_for() {
        assert_eq!(ROWS.len(), 29);
        assert_eq!(ROWS.iter().map(|(_, ids)| ids.len()).sum::<usize>(), 351);
        assert_eq!(all().len(), 329);
        let mut names = HashSet::new();
        for &(name, ids) in ROWS {
            assert!(names.insert(name));
            assert_eq!(ids.iter().collect::<HashSet<_>>().len(), ids.len());
            for &id in ids {
                let eligible = rules(true, Some(id)).next().is_some();
                assert_eq!(
                    eligible,
                    name == "one-level" && id == FOG,
                    "{name} {id:016x}"
                );
            }
        }
        assert_eq!(
            rules(true, None).map(|r| r.hash[0]).collect::<Vec<_>>(),
            [FOG]
        );
    }

    #[test]
    fn check_current_dll_and_hlsl_even_for_other_vendors_and_stages() {
        let ids = all();
        let mut dll = BTreeSet::new();
        let mut count = 0;
        for row in DLL
            .split("const BUILTIN_NATIVE:")
            .nth(1)
            .unwrap()
            .split("];")
            .next()
            .unwrap()
            .split("native_overrides/")
            .skip(1)
        {
            let hash = u64::from_str_radix(&row[..16], 16).unwrap();
            assert!(listed(DLL, hash), "missing hash literal {hash:016x}");
            dll.insert(hash);
            count += 1;
        }
        assert!(count >= 247);
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/native");
        let hlsl: BTreeSet<_> = dir
            .read_dir()
            .unwrap()
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                (p.extension()?.to_str()? == "hlsl").then_some(())?;
                u64::from_str_radix(p.file_name()?.to_str()?.split('.').next()?, 16).ok()
            })
            .collect();
        assert_eq!(
            dll.intersection(&ids).copied().collect::<Vec<_>>(),
            BUILTINS
        );
        assert_eq!(
            hlsl.intersection(&ids)
                .filter(|h| !dll.contains(h))
                .copied()
                .collect::<Vec<_>>(),
            SOURCE_ONLY
        );
        let replacements = ours::digests(true);
        for rule in rules(true, None) {
            let h = rule.hash[0];
            assert!(!dll.contains(&h) && !hlsl.contains(&h) && !replacements.contains_key(&h));
        }
        assert!(listed(
            "BuiltinNative { hash: 0xE9F0_44CC_2135_AC16, stage: Stage::Quad }",
            FOG
        ));
        assert!(!listed("0xe9f044cc2135ac17", FOG));
    }

    #[test]
    fn only_ordinary_translated_compute_forms_can_be_selected() {
        let mut made = Made {
            hash: FOG,
            stage: Stage::Compute,
            bindings: vec![],
            code: vec![],
            ours: false,
            form: USUAL,
            note: None,
        };
        assert!(selected(true, HwStage::Cs, &made).is_some());
        assert!(selected(false, HwStage::Cs, &made).is_none());
        assert!(selected(true, HwStage::Ps, &made).is_none());
        for form in [
            crate::RAW,
            crate::REFLECTIONS,
            crate::TITLES,
            crate::NATIVE,
            crate::NATIVE_PACKED,
            crate::PACKED,
            crate::JOINED,
            85,
        ] {
            made.form = form;
            assert!(selected(true, HwStage::Cs, &made).is_none());
        }
        made.form = USUAL;
        made.ours = true;
        assert!(selected(true, HwStage::Cs, &made).is_none());
        made.ours = false;
        made.stage = Stage::Quad;
        assert!(selected(true, HwStage::Cs, &made).is_none());
    }

    #[test]
    fn opt_in_and_rollback_invalidate_only_the_changed_shader() {
        for value in [None, Some(""), Some(" 1 "), Some("on"), Some("true")] {
            assert!(opt_in(value), "{value:?}");
        }
        for value in [Some("0"), Some("off"), Some("false"), Some("none"), Some("01")] {
            assert!(!opt_in(value), "{value:?}");
        }
        let mut off = String::from("all same\n0000000000000001 2");
        let mut on = off.clone();
        append(&mut off, false);
        append(&mut on, true);
        assert_eq!(off, "all same\n0000000000000001 2");
        assert_eq!(on.lines().count(), 3);
        for (old, new) in [(&off, &on), (&on, &off)] {
            let before = Before {
                pack: Path::new("unused"),
                recipe: old,
            };
            assert_eq!(before.changed(new), Some(HashSet::from([FOG])));
            assert_eq!(before.changed(old), Some(HashSet::new()));
        }
    }

    #[test]
    fn prefix_and_container_digest_are_not_enough() {
        let rule = &RULES[0];
        let mut digest = rule.digest.to_be_bytes();
        let mut hash = [0; 32];
        for (part, word) in hash.chunks_exact_mut(8).zip(rule.hash) {
            part.copy_from_slice(&word.to_be_bytes());
        }
        assert!(rule.recognizes(digest, &hash));
        for byte in 8..32 {
            hash[byte] ^= 1;
            assert!(!rule.recognizes(digest, &hash));
            hash[byte] ^= 1;
        }
        digest[15] ^= 1;
        assert!(!rule.recognizes(digest, &hash));
    }

    // An IR fixture with three resource loads and interleaved samples.
    fn fog() -> (NativeProgram, ir::Program, resource::Resources) {
        use larp_shader::{RootParam, UsedResource};
        let mut res = resource::Resources::default();
        let mut words = Vec::new();
        let mut used = Vec::new();
        for (i, lower_bound) in VIEWS.into_iter().enumerate() {
            let offset = i as u32 * 8;
            used.push(UsedResource {
                kind: ResourceType::Srv,
                root: RootType::Table,
                table_offset_dwords: offset,
                lower_bound,
                stride: 4,
                dwords: 8,
                user_data: 5,
                slot: 1,
            });
            res.scalar.push((
                (1, i),
                resource::Address {
                    param: 0,
                    offset: offset * 4,
                    dynamic: None,
                },
            ));
        }
        for i in 0..PLACES * 3 {
            let v = i % 3;
            words.extend([
                if v == 0 { 0xf080_0108u32 } else { 0xf080_0708 },
                3 << 21 | 4 << 16 | 1,
            ]);
            res.descriptors.push(resource::Descriptor {
                site: (0, i),
                role: resource::Role::Resource,
                source: resource::Source::Loaded {
                    load: (1, v),
                    first: 0,
                },
            });
        }
        words.push(0xbf81_0000);
        let code: Vec<_> = words.into_iter().flat_map(u32::to_le_bytes).collect();
        let p = ir::build(&code, true, 16).unwrap();
        let n = NativeProgram {
            stage: HwStage::Cs,
            wave64: true,
            vgprs: 16,
            layout: vec![RootParam {
                root: RootType::Table,
                table_offset_dwords: 0,
                sgprs: 1,
                base_register: 0,
                user_data: 5,
                slot: 1,
            }],
            used,
            io: Default::default(),
            code,
        };
        (n, p, res)
    }

    #[test]
    fn only_the_42_level_operands_change() {
        let (n, mut p, r) = fog();
        let mut expected = p.clone();
        for inst in expected
            .blocks
            .iter_mut()
            .flat_map(|b| &mut b.insts)
            .filter(|i| i.name() == "image_sample")
        {
            inst.machine.words[0] += 7 << 18;
            inst.machine.opcode = 0x27;
        }
        assert_eq!(one_level(&n, &mut p, &r), Some(()));
        assert_eq!(p, expected);
        assert_eq!(one_level(&n, &mut p, &r), None);
        assert_eq!(p, expected);
    }

    #[test]
    fn unknown_views_dynamic_indices_and_wrong_counts_leave_ir_intact() {
        for case in 0..5 {
            let (mut n, mut p, mut r) = fog();
            match case {
                0 => n.used[2].lower_bound = 339,
                1 => r.scalar[1].1.dynamic = Some(ir::Value(1)),
                2 => {
                    r.descriptors.last_mut().unwrap().source = resource::Source::Loaded {
                        load: (1, 1),
                        first: 0,
                    }
                }
                3 => n.used[0].kind = ResourceType::Uav,
                _ => {
                    r.descriptors.pop();
                }
            }
            let old = p.clone();
            assert_eq!(one_level(&n, &mut p, &r), None);
            assert_eq!(p, old);
        }
    }

    #[test]
    #[ignore = "reads the local game shader archive and requires the Windows SDK DXIL validator"]
    fn archive_and_pack() {
        use crate::ssa_passes::{Driver, Savings, optimise};

        let game = std::path::PathBuf::from(std::env::var_os("TEQUILA_EH_TEST_GAME").unwrap());
        let files = larp_archive::files(&game).unwrap();
        let ids = all();
        let mut found = std::sync::Mutex::new(std::collections::BTreeMap::new());
        larp_archive::each(&files, 2, |s| {
            if ids.contains(&s.hash) {
                found.lock().unwrap().insert(s.hash, s.container.to_vec());
            }
        })
        .unwrap();
        let data = found.get_mut().unwrap();
        assert_eq!(data.len(), ids.len());
        // Concatenated (DXBC digest, full BLAKE3) pairs from the three
        // containers.rs lists, once per ID in ascending order.
        let mut sum = blake3::Hasher::new();
        for c in data.values() {
            sum.update(&Container::parse(c).unwrap().digest)
                .update(blake3::hash(c).as_bytes());
        }
        assert_eq!(
            sum.finalize().to_hex().as_str(),
            "4c940cea9397f79d6dfc42821eb5b9d38bac7b154a97b3146813fc37bd4184da"
        );
        let c = &data[&FOG];
        let native = crate::native(c).unwrap();
        let mut validator =
            emit::validator::Validator::load(emit::validator::Validator::default_path().as_deref())
                .unwrap();
        for card in [
            Card {
                nvidia: true,
                half: true,
                lanes: 32,
                ..Card::default()
            },
            Card {
                amd: true,
                lanes: 64,
                half: true,
                ..Card::default()
            },
        ] {
            crate::set_card(card);
            let usual = crate::chosen(c, false).unwrap().0;
            let base = Made {
                hash: FOG,
                stage: Stage::Compute,
                form: USUAL,
                ours: false,
                note: None,
                bindings: bindings::written_for(&usual, &native, Some(FOG)).unwrap(),
                code: usual.dxil,
            };
            let mut changed =
                structure::without_live_quads(|| RULES[0].translate(c, &native, &base)).unwrap();
            assert_ne!(base.code, changed);
            let tight = Tight::of(std::iter::empty(), card);
            let mut made = crate::program(FOG, c, &tight);
            assert_eq!(made.len(), 1);
            let mut made = made.pop().unwrap().unwrap();
            assert_eq!(made.bindings, base.bindings);
            // The pack applies the driver's SSA passes after choosing the fog translation.
            let source = if enabled() { &changed } else { &base.code };
            let savings = Savings::of_environment(Driver::of(card));
            let expected = optimise(source, savings);
            assert_eq!(&made.code, expected.as_ref().map_or(source, |(code, _)| code));
            validator.validate(&mut changed).unwrap();
            validator.validate(&mut made.code).unwrap();
        }
    }
}
