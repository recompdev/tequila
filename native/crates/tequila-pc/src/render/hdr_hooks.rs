//! mqhaji v0.8.1-renodx.4, larp-shader-abi/src/emit/hdr_join.rs.
//! Matches the packer's 160 supported programs. A matching hash alone never
//! opts into a CBV. VSH5 bit 2 must also confirm the actual DXIL binding.
use super::desc::Stage;

pub(super) const PROGRAMS: &[u64] = &[
    0x7c64_9c42_2f62_08e4, 0x0416_2eae_d327_d750, 0x0d51_6ef9_c316_e80e, 0x21da_915f_3071_c7a5,
    0x31d2_5b75_128c_30a0, 0x5970_ee6d_bc47_ec61, 0x6318_f669_e4f1_7d65, 0x7a5b_7c59_1df6_8abf,
    0x7e42_3c68_e634_6a24, 0xbe9c_4e35_19c1_360a, 0xbfd6_18d6_a92d_6fbd, 0xedc1_d860_ca8c_db6f,
];

pub(super) const BLITS: &[u64] = &[
    0x76cf_2130_6691_cd0c, 0x6c94_8c6e_5643_0fb7,
];

pub(super) const LUT_BAKERS: &[u64] = &[
    0x9cf3_5ba0_2ea5_89f6, 0x56a4_ccd7_485c_a6c1,
];

pub(super) const UI_BLITS: &[u64] = &[
    0x6cf6_4d35_bc43_3830,
];

pub(super) const CALIBRATION: &[u64] = &[
    0xef40_c3ef_fec7_60ba,
];

pub(super) const SCREENSHOTS: &[u64] = &[
    0x6cab_b2ec_53ed_114d,
];

pub(super) const UI_BLURS: &[u64] = &[
    0xa253_0e1f_5fec_64a3, 0xb70b_f456_4303_b0ee,
];

pub(super) const LATE_COMPOSITES: &[u64] = &[
    0x5b9e_e955_5f84_d178,
];

pub(super) const BILATERAL_GRIDS: &[u64] = &[
    0xfd46_5200_3220_8bed,
];

pub(super) const FOOTAGE: &[u64] = &[
    0x007e_40d7_0587_a1b1, 0x0181_ff0a_1b0a_dbd7, 0x01fa_5b10_74b0_1cb5, 0x02f2_74e0_8d89_6d67,
    0x0371_0110_445d_d3f0, 0x0488_901e_d30c_2d25, 0x07aa_b853_44f9_1b56, 0x07d0_9ef0_f23e_da72,
    0x08b5_06b5_6d76_c1d4, 0x094e_02b2_ba47_565a, 0x0bad_1613_e415_5aca, 0x0c5a_ce3f_dbc4_3c6f,
    0x0cda_dc33_b6fb_eb35, 0x1136_c06c_01cc_c8d2, 0x1b44_d533_f50d_4835, 0x1c59_1db9_3172_aa02,
    0x233a_9426_95b3_a16d, 0x23c0_5049_9041_b44f, 0x243e_72cc_38ed_acd9, 0x24b9_25df_e700_331d,
    0x25d2_404f_0ede_785f, 0x27d8_2d52_010d_7b1c, 0x27f7_7c42_79a3_1ead, 0x2aa0_6caf_cc9b_e3ea,
    0x2bcf_98b4_8652_e35b, 0x2bd0_e023_2ddb_dbba, 0x303f_634b_db66_b653, 0x33f6_5d12_e28a_ab79,
    0x35cd_5d17_870e_4f31, 0x3611_f5bf_2e53_a23c, 0x3a53_9f99_8fb5_bd97, 0x3a70_6a61_7e07_9d90,
    0x3d46_c77e_d1fc_79c4, 0x427a_aa2f_e040_6a0f, 0x42a8_a4ec_55e6_de76, 0x438d_1406_9fe2_84a3,
    0x4479_6931_6901_a209, 0x44c9_1386_11e1_541c, 0x4601_7ea7_90ed_462b, 0x46cb_8297_277a_177f,
    0x46e2_b7ce_96f7_8e48, 0x4723_30ad_3116_5746, 0x472c_2b1f_c48e_32e3, 0x48c9_a7e3_88b1_2ac4,
    0x49b3_486b_5151_72f4, 0x4f8a_ca5d_df82_daf6, 0x5067_e33d_c8ca_8120, 0x5214_cf55_2d1d_b684,
    0x526b_113a_835e_d9ea, 0x5360_41fa_5801_b245, 0x5389_fd0e_b39b_7d0c, 0x5538_a24a_629c_4fdb,
    0x5681_feea_dbda_b38b, 0x5891_2183_103a_4951, 0x5b53_e400_ff00_c55b, 0x5b66_81af_7072_d1b1,
    0x5d98_b8bb_1734_b4a9, 0x5ee8_2d34_cf44_eb71, 0x62ea_706a_3042_a7f5, 0x6307_2f2b_3949_7197,
    0x6aaf_4772_728f_4739, 0x6bdb_4eb6_9a83_d54f, 0x711f_df99_a662_5e1c, 0x75df_5906_9f8d_6a0f,
    0x76f2_991e_eb51_010a, 0x7ac4_84b2_69b4_8741, 0x7af6_9964_aec4_6ab5, 0x7d2e_e2bb_ee71_ce75,
    0x7da5_b354_cbc2_04ef, 0x7f8f_fd06_745f_5a03, 0x8029_2e42_ba94_7d8b, 0x83b7_b8f2_4ddd_d4da,
    0x8dae_1156_2852_5b6a, 0x8ea2_e278_6d42_2167, 0x907c_a2d9_45bc_4418, 0x91a6_82a8_20e3_c128,
    0x91aa_b1b7_bdd6_c1f3, 0x9321_d342_fcbe_447f, 0x9498_33c1_67a2_2fe4, 0x9b09_53fb_0b77_687c,
    0x9b78_d661_7e4d_b70d, 0x9d08_9002_f646_775a, 0x9dfb_aed4_8d5f_f8b3, 0x9eb4_dd19_4d0d_237d,
    0xa1d2_346e_94ef_39f2, 0xa280_94de_33bd_8404, 0xa2ae_758e_6085_fdc0, 0xa633_393a_1139_6254,
    0xa6a5_9a08_2b64_2ca9, 0xa709_86e3_746e_e630, 0xa75a_1fb6_875d_b9bd, 0xa867_2fa5_1700_9d0a,
    0xa8df_fa00_b7c9_6705, 0xa8f9_1d17_ab29_2cf3, 0xab4d_30e5_afee_8b4a, 0xabcb_0f95_07a6_d41b,
    0xb142_06ea_33d3_480b, 0xb3b0_ef41_db9e_b581, 0xb41c_7861_d683_d949, 0xb4db_9830_8c63_f121,
    0xb561_fe27_b6e1_2b7e, 0xb57f_2972_98fb_171f, 0xbb2a_dcb1_0664_6e45, 0xbf8c_43a2_30c5_fc71,
    0xbfcb_76de_d358_bbdd, 0xc07c_a62f_39a1_6770, 0xc216_2df4_11b4_7c16, 0xc387_8e7e_ee5a_e6e5,
    0xc45e_2d3a_bb11_d55e, 0xc7e5_45d7_fc81_bc15, 0xcb13_3ce2_4a97_23b1, 0xce54_d176_dbb5_1187,
    0xce95_736d_bd76_c98e, 0xd2b6_da7d_02bd_1925, 0xd39e_e287_b59f_50ec, 0xd3d7_d120_d10d_4ce2,
    0xd46e_36cf_4c37_bd3a, 0xd4e3_b8d4_c644_9c5f, 0xd4fa_c2b3_fa41_4fce, 0xd5bb_ca1d_04f0_c51b,
    0xd731_20f9_de2c_6a9a, 0xda8a_0f5d_4e59_6d02, 0xdc75_aacd_ee00_949b, 0xdde8_6dea_c4a4_e595,
    0xe1fc_199c_4ced_e67f, 0xe7ef_d3b0_67aa_6319, 0xeaa4_5030_82cf_5d84, 0xeba6_7f4b_e6ee_270c,
    0xed64_e809_b8cf_4ec3, 0xee47_3255_7ba1_0a12, 0xefb0_123a_5316_1dac, 0xf36d_6338_7e0b_d72a,
    0xf825_ad61_b5cb_bcbd, 0xf84b_231d_540e_6deb, 0xf876_7e34_ca0f_8ab2, 0xfaae_a52c_612f_153a,
    0xfea2_7da1_835f_17f4,
];

pub(super) fn accepts(hash: u64, stage: Stage) -> bool {
    match stage {
        Stage::Compute => LUT_BAKERS.contains(&hash) || BILATERAL_GRIDS.contains(&hash),
        Stage::Pixel | Stage::Quad => {
            [PROGRAMS, BLITS, UI_BLITS, CALIBRATION, SCREENSHOTS, UI_BLURS, LATE_COMPOSITES].iter().any(|group| group.contains(&hash))
                || FOOTAGE.binary_search(&hash).is_ok()
        }
        _ => false,
    }
}

#[test]
fn reno4_hooks_match_reference() {
    let groups = [PROGRAMS, BLITS, UI_BLITS, CALIBRATION, SCREENSHOTS, UI_BLURS, LATE_COMPOSITES, FOOTAGE];
    let mut hashes = std::collections::HashSet::new();
    for &hash in groups.into_iter().flatten() {
        assert!(hashes.insert(hash));
        assert!(accepts(hash, Stage::Pixel) && accepts(hash, Stage::Quad) && !accepts(hash, Stage::Compute));
    }
    for &hash in LUT_BAKERS.iter().chain(BILATERAL_GRIDS) {
        assert!(hashes.insert(hash));
        assert!(accepts(hash, Stage::Compute) && !accepts(hash, Stage::Pixel));
    }
    assert_eq!(hashes.len(), 160);
}
