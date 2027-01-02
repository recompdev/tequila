// The entries of `by_hash::CODE`: data only, read by the code there (which says what
// an entry means); not part of the translator's identity (`crate::sources`): each
// program's cache key takes what applies to it (`crate::emit::rules_for`).
{
// PS_PedTexturedCutOutTint_Zero's entry into its ordered section with no earlier wave to
// wait for: the stretch of the entries of its ten builds below, from the first read of
// s18 (+0x00) to the last read of the exiting wave's id (+0x88). The words are those of
// the title's code but the nine marked.
const POPS_NOTHING_TO_WAIT_FOR: &[u32] = &[
    0xBE81_0380, // +0x00 s_mov_b32 s1, 0 (s_bfe_u32 s1, s18, 28, 2 in the title's code: the packer)
    0xBF80_0000, // +0x04 s_nop 0 (the literal of the s_bfe_u32)
    0x7E18_0F0C, // +0x08 v_cvt_u32_f32 v12, v12
    0x7E1C_0F0E, // +0x0c v_cvt_u32_f32 v14, v14
    0xBE82_0381, // +0x10 s_mov_b32 s2, 1 (s_bfe_u32 s2, s18, 0, 10: the wave's own id)
    0xBF80_0000, // +0x14 s_nop 0
    0x7E16_0F0B, // +0x18 v_cvt_u32_f32 v11, v11
    0x8F01_8101, // +0x1c s_lshl_b32 s1, s1, 1
    0x3418_1886, // +0x20 v_lshlrev_b32 v12, 6, v12
    0x341C_1C8B, // +0x24 v_lshlrev_b32 v14, 11, v14
    0xBE85_0380, // +0x28 s_mov_b32 s5, 0 (s_bfe_u32 s5, s18, 16, 10: the newest overlapped wave's id)
    0xBF80_0000, // +0x2c s_nop 0
    0xBE84_0702, // +0x30 s_not_b32 s4, s2
    0xBE80_0380, // +0x34 s_mov_b32 s0, 0 (s_lshr_b32 s0, s18, 31: whether an earlier wave overlaps)
    0x8801_8101, // +0x38 s_or_b32 s1, s1, 1
    0x8105_0405, // +0x3c s_add_i32 s5, s5, s4
    0xD772_000B, // +0x40 v_or3_b32 v11, v12, v11, v14
    0x043A_170C, // +0x44
    0x7E08_0F04, // +0x48 v_cvt_u32_f32 v4, v4
    0xBF06_8000, // +0x4c s_cmp_eq_u32 s0, 0
    0xB981_1019, // +0x50 s_setreg_b32 hwreg(HW_REG_POPS_PACKER, 0, 3), s1
    0x8580_807E, // +0x54 s_cselect_b64 s[0:1], exec, 0
    0x8102_0481, // +0x58 s_add_i32 s2, 1, s4 (src_pops_exiting_wave_id for the 1)
    0x3418_1690, // +0x5c v_lshlrev_b32 v12, 16, v11
    0x3616_08FF, // +0x60 v_and_b32 v11, lit(0x0000ffff), v4
    0x0000_FFFF, // +0x64
    0xBF08_0502, // +0x68 s_cmp_gt_u32 s2, s5
    0x8582_807E, // +0x6c s_cselect_b64 s[2:3], exec, 0
    0xD76F_0004, // +0x70 v_lshl_or_b32 v4, v11, 4, 15
    0x023D_090B, // +0x74
    0x8880_0200, // +0x78 s_or_b64 s[0:1], s[0:1], s[2:3]
    0x87EA_007E, // +0x7c s_and_b64 vcc, exec, s[0:1]
    0xBF87_0004, // +0x80 s_cbranch_vccnz to +0x94 (past the wait)
    0xBF8E_FFFF, // +0x84 s_sleep 0xffff
    0x8100_0481, // +0x88 s_add_i32 s0, 1, s4 (src_pops_exiting_wave_id for the 1)
];

// CS_ShadowRenderTiledCascades{Alpha,}CB. Each 8x16 group starts two
// full 64-lane waves. No earlier instruction narrows EXEC, so ff1(EXEC)
// at 0x58 is zero and mbcnt(-1) is the lane number. The compare at 0x70
// always elects just lane zero and the branch at 0x74 never fires.
const CASCADE_ELECT: &[u32] = &[0xBEFE_0481]; // s_mov_b64 exec, 1

// Keep the masked tile load at 0xc0. Read its one lane explicitly and
// unpack straight to the destinations of the three readfirstlanes after
// the EXEC restore at 0xfc. Keep the masked write to v4. v6 and v5 are
// overwritten at 0x11c and 0x12c before any other use.
const CASCADE_TILE: &[u32] = &[
    0xD760_0007, 0x0001_0104, // v_readlane_b32 s7, v4, 0
    0x93D6_FF07, 0x0008_0000, // s_bfe_u32 s86, s7, 0, 8
    0x93D7_FF07, 0x0008_0008, // s_bfe_u32 s87, s7, 8, 8
    0x93D4_FF07, 0x0010_0010, // s_bfe_u32 s84, s7, 16, 16
    0x8F57_8457, // s_lshl_b32 s87, s87, 4
    0x8F56_8456, // s_lshl_b32 s86, s86, 4
    0x7E08_0254, // v_mov_b32 v4, s84
];
const CASCADE_SHIFT: &[u32] = &[0xBF80_0000, 0xBF80_0000, 0x340C_0081]; // v6 = v0 << 1

// CS_ApplyCombinedDeferred. Both fallback loops address the same nine
// float2s at 0x17a8 (0x6cc + 0x10dc and 0x121c + 0x58c). The base index
// starts at zero, advances by three and exits above eight or earlier.
// For each column below, select the exact result of doubling the table
// entry (+0, +/-0.5) before the original coordinate FMAs:
//
//     base       tap 0       tap 1       tap 2
//       0       (-1, 1)     ( 1, 1)     ( 1,-1)
//       3       (-1,-1)     (-1, 0)     ( 0, 1)
//       6       ( 1, 0)     ( 0,-1)     ( 0, 0)
//
// Reuse the table pointer s6:s7 as base index and temporary. Each tap
// retains its s0:3 sampler setup. SCC dies at the following mask update,
// and the tap-2 index in s72 / s64 still feeds the original increment.
const DEFERRED_FIRST: &[u32] = &[
    0xB000_0092, 0xBE81_03FF, 0x00C0_0000, 0xBE82_0BA8, 0xBE83_0380,
    0xBF06_8606, // s_cmp_eq_u32 s6, 6
    0x8507_F3F2, // s7 = 6 == base ? 1.0 : -1.0
    0x7E22_0207, // v17 = s7
    0x8507_F380, // s7 = 6 == base ? 0 : -1.0
    0xBF06_8006, // s_cmp_eq_u32 s6, 0
    0x8507_07F2, // s7 = 0 == base ? 1.0 : s7
    0x7E24_0207, // v18 = s7
];
const DEFERRED_SECOND: &[u32] = &[
    0xB000_0092, 0xBE81_03FF, 0x00C0_0000, 0xBE82_0BA8, 0xBE83_0380,
    0xBF06_8306, // s_cmp_eq_u32 s6, 3
    0x8507_80F3, // s7 = 3 == base ? -1.0 : 0
    0xBF06_8006, // s_cmp_eq_u32 s6, 0
    0x8507_07F2, // s7 = 0 == base ? 1.0 : s7
    0x7E22_0207, // v17 = s7
    0x8507_F3F2, // s7 = 0 == base ? 1.0 : -1.0
    0xBF06_8306, // s_cmp_eq_u32 s6, 3
    0x8507_0780, // s7 = 3 == base ? 0 : s7
    0x7E24_0207, // v18 = s7
];
const DEFERRED_THIRD: &[u32] = &[
    0xBE81_03FF, 0x00C0_0000, 0xBE82_0BA8, 0xBE83_0380, // s0 set before the second index add
    0xBF06_8006, // s_cmp_eq_u32 s6, 0
    0x8507_80F2, // s7 = 0 == base ? 1.0 : 0
    0x7E22_0207, // v17 = s7
    0x8507_80F3, // s7 = 0 == base ? -1.0 : 0
    0xBF06_8306, // s_cmp_eq_u32 s6, 3
    0x8507_07F2, // s7 = 3 == base ? 1.0 : s7
    0x7E24_0207, // v18 = s7
];

// The two cascade builds (twice each) and GenerateShadowMasks all
// map a five-bit material ID to the same flags. These are the original
// cases in ID order, including 28/29 (tested before 13) and the default.
const MATERIAL_FLAGS: [u32; 32] = [
    0, 1, 4, 2, 64, 16, 128, 8,
    0x1000, 0x200, 0x4000, 0x8000, 0x18000, 5, 0x8001, 0x18001,
    3, 0x1001, 12, 44, 10, 0x422, 0x622, 0x240,
    0x8040, 0x8200, 0x21000, 0x21010, 0x40000, 0x2020, 0, 0,
];

// Transpose the table at compile time. Bit i of each literal is the
// corresponding flag of material i. Extract it with v_bfe_u32 and
// append it with v_lshl_or_b32, skipping the two empty columns (11, 8).
// The first bit goes straight to dst. No memory or wave operations.
const fn material_flags(id: u32, dst: u32, tmp: u32) -> [u32; 83] {
    let mut words = [0; 3 + 16 * 5];
    let mut at = 0;
    let mut prev = 18;
    let mut bit = 19;
    while bit > 0 {
        bit -= 1;
        let mut column = 0;
        let mut i = 0;
        while i < MATERIAL_FLAGS.len() {
            column |= ((MATERIAL_FLAGS[i] >> bit) & 1) << i;
            i += 1;
        }
        if column == 0 {
            continue;
        }
        words[at] = 0xD548_0000 | if at == 0 { dst } else { tmp };
        words[at + 1] = 0x0206_00FF | (id << 9); // lit, v[id], 1
        words[at + 2] = column;
        at += 3;
        if bit != 18 {
            words[at] = 0xD76F_0000 | dst;
            words[at + 1] = 0x0401_0100 | (tmp << 18) | ((prev - bit) << 9) | dst;
            at += 2;
        }
        prev = bit;
    }
    assert!(at == words.len() && prev == 0);
    words
}

// CS_ShadowRenderTiledCascades{Alpha,}CB, after material_flags. The
// preceding gates exclude flags & 0x2480. For the other IDs the nested
// EXEC tests have just two outputs: bit 4 of flags and a channel value.
// IDs 18..20 (flags & 12 == 12 or flags & 10 == 10) set the bit for
// x > 0 but copy x unconditionally. ID 5 also copies x, with bit 4
// already set. ID 27 alone has both 0x20000 and 0x10 under the 0x1000
// gate. The earlier test for 27 on the other side of that gate is dead.
//
// Keep the ordered comparison and select the original bits of x (even
// -0 or NaN) for unconditional copies. Only ID 27 runs the original
// nibble conversion, including the legacy multiplies in the second copy.
// The saved channel (v53/52 or v45/46) equals x on entry and is written
// from out at 0x105c/1064 or 0xbc9c/9934. The other arm of the 0x2400
// gate still sees its original registers. s26:27 and the outer EXEC
// restores stay in place. The inner EXEC saves and VCC are dead there.
const SET_IF_POSITIVE: u32 = 0x101c_189c;
const ALWAYS_COPY: u32 = 0x001c_0020;

const fn cascade_channel(id: u32, flags: u32, x: u32, out: u32, tmp: u32, legacy: bool) -> [u32; 24] {
    let bit = 0x0206_00ff | (id << 9);
    let mul = (if legacy { 0x0e00_00ff } else { 0x1000_00ff }) | (out << 17);
    [
        0xD548_0000 | tmp, bit, SET_IF_POSITIVE, // v_bfe_u32 tmp, mask, id, 1
        0x7C02_0080 | (x << 9), // v_cmp_lt_f32 vcc, 0, x
        0x0200_0080 | (tmp << 17) | (tmp << 9), // v_cndmask_b32 tmp, 0, tmp, vcc
        0xD76F_0000 | flags, 0x0401_0900 | (flags << 18) | tmp, // flags |= tmp << 4
        0xD548_0000 | out, bit, ALWAYS_COPY,
        0x3800_0100 | (out << 17) | (out << 9) | tmp, // out |= tmp
        0x7D8A_0080 | (out << 9), // v_cmp_ne_u32 vcc, 0, out
        0x0200_0080 | (out << 17) | (x << 9), // out = vcc ? x : 0
        0xBE80_047E, // s_mov_b64 s[0:1], exec
        0x7DA4_009B | (id << 9), // v_cmpx_eq_u32 exec, 27, id
        mul | (x << 9), 0x437f_0000,
        0x7E00_0F00 | (out << 17) | out, // v_cvt_u32_f32
        0xD548_0000 | out, 0x0211_0900 | out, // v_bfe_u32 out, out, 4, 4
        0x7E00_2300 | (out << 17) | out, // v_cvt_f32_ubyte0
        mul | (out << 9), 0x3d88_8889,
        0xBEFE_0400, // s_mov_b64 exec, s[0:1]
    ]
}

// Both counts fit 1..=128 iff their decremented values have no bits
// above bit 6. A zero wraps to UINT_MAX. Test both scalars together
// and select the allocation counts directly. Keep the original masks
// for the null export and for the two guarded output sections.
const fn mesh_counts(vertices: u32, primitives: u32) -> [u32; 9] {
    [
        0x8106_C100 | vertices, // s_add_i32 s6, vertices, -1
        0x8107_C100 | primitives,
        0x8806_0706, // s_or_b32 s6, s6, s7
        0xB586_007F, // s_cmpk_gt_u32 s6, 127
        0xBE80_047E, // s_mov_b64 s[0:1], exec
        0x8582_807E, // s_cselect_b64 s[2:3], exec, 0
        0x8506_0081 | (vertices << 8), // s_cselect_b32 s6, 1, vertices
        0x8507_0081 | (primitives << 8),
        0x8984_C102, // s_xor_b64 s[4:5], s[2:3], -1
    ]
}

// Both counts are seven-bit fields plus one (1..=128), so the null allocation
// and its degenerate export are unreachable.
const fn mesh_counts_128(vertices: u32, primitives: u32, null_pair_lo: u32) -> [u32; 5] {
    [
        0xBE80_047E, // s_mov_b64 s[0:1], exec
        0xBE80_0480 | (null_pair_lo << 16), // s_mov_b64 s[null:null+1], 0
        0xBE84_04C1, // s_mov_b64 s[4:5], -1
        0xBE86_0300 | vertices, // s_mov_b32 s6, vertices
        0xBE87_0300 | primitives, // s_mov_b32 s7, primitives
    ]
}

// Wave32 twin of `cascade_channel`, writing the updated flags to a separate
// VGPR so the original flags register stays intact for the disjoint arm.
// Uses VOP3 compares into s0 because vcc_lo stays live from 0x7bc to 0x13b0.
const fn cascade_channel_w32(id: u32, flags_in: u32, flags_out: u32, x: u32, out: u32, tmp: u32) -> [u32; 28] {
    let bit = 0x0206_00ff | (id << 9);
    let mul = 0x0e00_00ff | (out << 17);
    [
        0xD548_0000 | tmp, bit, SET_IF_POSITIVE, // v_bfe_u32 tmp, mask, id, 1
        0xD401_0000, 0x0002_0080 | (x << 9), // v_cmp_lt_f32 s0, 0, x
        0xD501_0000 | tmp, 0x0002_0080 | (tmp << 9), // v_cndmask_b32 tmp, 0, tmp, s0
        0xD76F_0000 | flags_out, 0x0401_0900 | (flags_in << 18) | tmp, // flags_out = flags_in | (tmp << 4)
        0xD548_0000 | out, bit, ALWAYS_COPY,
        0x3800_0100 | (out << 17) | (out << 9) | tmp, // out |= tmp
        0xD4C5_0000, 0x0002_0080 | (out << 9), // v_cmp_ne_u32 s0, 0, out
        0xD501_0000 | out, 0x0002_0080 | (x << 9), // v_cndmask_b32 out, 0, x, s0
        0xBE80_037E, // s_mov_b32 s0, exec_lo
        0x7DA4_009B | (id << 9), // v_cmpx_eq_u32 exec_lo, 27, id
        mul | (x << 9), 0x437f_0000,
        0x7E00_0F00 | (out << 17) | out, // v_cvt_u32_f32
        0xD548_0000 | out, 0x0211_0900 | out, // v_bfe_u32 out, out, 4, 4
        0x7E00_2300 | (out << 17) | out, // v_cvt_f32_ubyte0
        mul | (out << 9), 0x3d88_8889,
        0xBEFE_0300, // s_mov_b32 exec_lo, s0
    ]
}

// Reject a primitive iff its largest unsigned ten-bit index is out of
// range. All three index temporaries die here. Keep the original packed
// word, invalid sentinel, export and enclosing lane mask.
const fn mesh_bounds(count: u32, a: u32, b: u32, c: u32) -> [u32; 4] {
    [
        0xD556_0000 | a, 0x0402_0100 | (c << 18) | (b << 9) | a, // v_max3_u32
        0xD4C3_0000, 0x0002_0000 | (a << 9) | count, // v_cmp_le_u32 s[0:1], count, max
    ]
}

// This file is included as a const expression, so run the table tests
// at compile time in test builds. Check the encoded fields as well as
// the values: a wrong VGPR or shift also changes a material's flags.
#[cfg(test)]
const _: () = {
    const fn check_flags(id: u32, dst: u32, tmp: u32) {
        let words = material_flags(id, dst, tmp);
        let mut i = 0;
        while i < MATERIAL_FLAGS.len() {
            let mut flags = 0;
            let mut at = 0;
            while at < words.len() {
                assert!(words[at] == 0xD548_0000 + if at == 0 { dst } else { tmp });
                assert!(words[at + 1] == 255 + ((256 + id) << 9) + (129 << 18));
                let bit = (words[at + 2] >> i) & 1;
                if at == 0 {
                    flags = bit;
                    at += 3;
                } else {
                    assert!(words[at + 3] == 0xD76F_0000 + dst);
                    let args = words[at + 4];
                    assert!(args & 511 == 256 + dst && args >> 18 == 256 + tmp);
                    flags = (flags << (((args >> 9) & 511) - 128)) | bit;
                    at += 5;
                }
            }
            assert!(flags == MATERIAL_FLAGS[i]);
            i += 1;
        }
    }
    check_flags(35, 27, 14);
    check_flags(44, 26, 9);
    check_flags(34, 28, 29);
    check_flags(34, 28, 18);

    // Replay the post-switch gates for both outcomes of the ordered
    // comparison. Compare the source of the value, so even an input
    // of -0 or NaN must take the copy path when the original did.
    let mut i = 0;
    while i < MATERIAL_FLAGS.len() {
        let f = MATERIAL_FLAGS[i];
        if f & 0x2480 == 0 {
            let mut positive = 0;
            while positive <= 1 {
                let (set, copy, nibble) = if f & 5 == 5 || f & 0x8001 == 0x8001
                    || f & 3 == 3 || f & 0x1001 == 0x1001
                {
                    (false, false, false)
                } else if f & 12 == 12 || f & 10 == 10 {
                    (positive != 0, true, false)
                } else if f & 0x8040 == 0x8040 {
                    (false, false, false)
                } else if f & 0x1000 != 0 {
                    (false, false, f & 0x20010 == 0x20010)
                } else if f & 16 != 0 {
                    (false, i != 27, i == 27)
                } else {
                    let take = f & 0x4201 == 0 && f != 0 && positive != 0;
                    (take, take, false)
                };
                let bit = (SET_IF_POSITIVE >> i) & positive;
                assert!(set == (bit != 0));
                assert!(copy == (bit | ((ALWAYS_COPY >> i) & 1) != 0));
                assert!(nibble == (i == 27));
                positive += 1;
            }
        }
        i += 1;
    }

    // Interpret just the cmp/cselect/mov tails against the nine pairs
    // at 0x17a8, expressed in half units. Check both components in order.
    let taps = [DEFERRED_FIRST, DEFERRED_SECOND, DEFERRED_THIRD];
    let expected = [[-1, 1], [1, 1], [1, -1], [-1, -1], [-1, 0], [0, 1], [1, 0], [0, -1], [0, 0]];
    let mut i = 0;
    while i < expected.len() {
        let words = taps[i % 3];
        let mut at = if i % 3 == 2 { 4 } else { 5 };
        let mut scc = false;
        let mut s7 = 2;
        let mut component = 0;
        while at < words.len() {
            let w = words[at];
            match w >> 16 {
                0xBF06 => {
                    assert!(w & 255 == 6);
                    scc = (w >> 8) & 255 == 128 + (i / 3 * 3) as u32;
                }
                0x8507 => {
                    s7 = match (if scc { w } else { w >> 8 }) & 255 {
                        7 => s7, 128 => 0, 242 => 1, 243 => -1, _ => panic!("unexpected tap operand"),
                    };
                }
                _ => {
                    assert!(w == 0x7E22_0207 + (component << 17));
                    assert!(s7 == expected[i][component as usize]);
                    component += 1;
                }
            }
            at += 1;
        }
        assert!(component == 2);
        i += 1;
    }
};

&[
    // MSNC_VS_PropFoliageSkinDeferred (89a622617919c92a) and
    // MS_VS_TransformTerrainNormalTint (df4b2c7798c14c90).
    Code { len: 32576, fnv: 0x54cd_7ebf_a450_65d9, every_host: false, from: 0x7c88, to: 0x7cf0,
        words: &mesh_counts(78, 79) },
    Code { len: 32576, fnv: 0x54cd_7ebf_a450_65d9, every_host: false, from: 0x7d60, to: 0x7d7c,
        words: &mesh_bounds(78, 1, 2, 3) },
    Code { len: 22080, fnv: 0xa18d_c6bb_2ddb_3ff6, every_host: false, from: 0x5430, to: 0x5498,
        words: &mesh_counts(88, 89) },
    Code { len: 22080, fnv: 0xa18d_c6bb_2ddb_3ff6, every_host: false, from: 0x5508, to: 0x5524,
        words: &mesh_bounds(88, 1, 2, 3) },

    // MST_DS_TerrainTransform (56a84ca73fca9a9c): same count for both.
    Code { len: 10752, fnv: 0x760e_080e_e1ab_c87d, every_host: false, from: 0x27dc, to: 0x2824,
        words: &mesh_counts(8, 8) },
    Code { len: 10752, fnv: 0x760e_080e_e1ab_c87d, every_host: false, from: 0x2898, to: 0x28b4,
        words: &mesh_bounds(8, 1, 2, 20) },

    // MS_VS_BreakableGlassNoCrack (a56a584996afb040). s42 and s44
    // are seven-bit fields (0x194, 0x1a0) plus one (0x1ac, 0xaf4),
    // so the null allocation is impossible.
    Code { len: 3392, fnv: 0x67b3_087a_e493_748b, every_host: false, from: 0xb50, to: 0xbb8,
        words: &[0xBE80_047E, 0xBE82_0480, 0xBE84_04C1, 0xBE86_032A, 0xBE87_032C] },
    Code { len: 3392, fnv: 0x67b3_087a_e493_748b, every_host: false, from: 0xc28, to: 0xc44,
        words: &mesh_bounds(42, 6, 7, 13) },

    Code { len: 85120, fnv: 0xdf3a_5dc8_4c08_1844, every_host: false, from: 0x898, to: 0xa58,
        words: &cascade_channel(44, 26, 37, 7, 8, false) },
    Code { len: 85120, fnv: 0xdf3a_5dc8_4c08_1844, every_host: false, from: 0xb4e4, to: 0xb6a4,
        words: &cascade_channel(34, 28, 33, 31, 22, true) },
    Code { len: 71424, fnv: 0xd4ad_cd05_ee09_9342, every_host: false, from: 0x8a0, to: 0xa60,
        words: &cascade_channel(44, 26, 51, 7, 8, false) },
    Code { len: 71424, fnv: 0xd4ad_cd05_ee09_9342, every_host: false, from: 0x917c, to: 0x933c,
        words: &cascade_channel(34, 28, 33, 31, 15, true) },

    // Both mesh prologues read dword zero, then unconditionally read
    // dwords 0 and 1 of the same header through the unchanged s[0:3].
    // Load that pair once into s[34:35], unused across the intervening
    // branches. The low 17 bits still feed the division and both words
    // still feed the index base. The original waits precede both uses.
    Code { len: 32576, fnv: 0x54cd_7ebf_a450_65d9, every_host: false, from: 0xc8, to: 0xd0,
        words: &[0xF424_0880, 0xFA00_0000] },
    Code { len: 32576, fnv: 0x54cd_7ebf_a450_65d9, every_host: false, from: 0x1e4, to: 0x1ec,
        words: &[0x8704_FF22, 0x0001_FFFF] },
    Code { len: 32576, fnv: 0x54cd_7ebf_a450_65d9, every_host: false, from: 0x2ac, to: 0x2b4,
        words: &[0xBE84_0322, 0xBE85_0323] },
    Code { len: 22080, fnv: 0xa18d_c6bb_2ddb_3ff6, every_host: false, from: 0xa0, to: 0xa8,
        words: &[0xF424_0880, 0xFA00_0000] },
    Code { len: 22080, fnv: 0xa18d_c6bb_2ddb_3ff6, every_host: false, from: 0x1e8, to: 0x1f0,
        words: &[0x8704_FF22, 0x0001_FFFF] },
    Code { len: 22080, fnv: 0xa18d_c6bb_2ddb_3ff6, every_host: false, from: 0x2b8, to: 0x2c0,
        words: &[0xBE84_0322, 0xBE85_0323] },

    // TerrainTransform selects the triangle corner (v2 & 3, with 3
    // mapped to 0 at 0x228). Extract only that seven-bit field. VCC
    // is next set at 0x338, v6 and v7 at 0x398 and 0x488.
    Code { len: 10752, fnv: 0x760e_080e_e1ab_c87d, every_host: false, from: 0x234, to: 0x238, words: &[] },
    Code { len: 10752, fnv: 0x760e_080e_e1ab_c87d, every_host: false, from: 0x2e0, to: 0x304,
        words: &[
            0x1608_0A87, // v_mul_u32_u24 v4, 7, v5
            0xD548_0004, 0x021E_0906, // v_bfe_u32 v4, v6, v4, 7
        ] },

    // PS_BreakableGlassNoCrack (5630e9f88a7bf24d). Within one light
    // iteration s98 and s[40:43] stay fixed. Save the dword read at
    // +24 (0x1fd4) across the clipping loop. Then keep the +16 load
    // in the same unused s100 across the two nested shading paths.
    // Each reuse is dominated by the identical scalar load and wait.
    // Keep these separate from the wider read at +0 (different bounds).
    Code { len: 25920, fnv: 0x0ec8_5304_869e_2e06, every_host: false, from: 0x202c, to: 0x2030,
        words: &[0xBEE4_0306] }, // s100 = s6
    Code { len: 25920, fnv: 0x0ec8_5304_869e_2e06, every_host: false, from: 0x20d8, to: 0x20e0,
        words: &[0xBE84_0364] }, // s4 = s100
    Code { len: 25920, fnv: 0x0ec8_5304_869e_2e06, every_host: false, from: 0x215c, to: 0x2164,
        words: &[0xF420_1914, 0x0800_0000] }, // s_buffer_load_dword s100, s[40:43], s4
    Code { len: 25920, fnv: 0x0ec8_5304_869e_2e06, every_host: false, from: 0x216c, to: 0x2170,
        words: &[0x938A_0664] }, // s_bfe_u32 s10, s100, s6
    Code { len: 25920, fnv: 0x0ec8_5304_869e_2e06, every_host: false, from: 0x27b8, to: 0x27c0,
        words: &[0xBE84_0364] },
    Code { len: 25920, fnv: 0x0ec8_5304_869e_2e06, every_host: false, from: 0x4080, to: 0x4088,
        words: &[0xBE95_0364] }, // s21 = s100

    // Cascade coordinates: an eight-bit tile component << 4 plus a
    // four-bit intra-tile offset (0x128..0x144). Flipping bit 0 for
    // the other checkerboard sample stays within the tile. All three
    // i32 -> f32 -> u32 round trips are identities on 0..4095. Keep
    // the float conversions for the arithmetic that also consumes them.
    Code { len: 85120, fnv: 0xdf3a_5dc8_4c08_1844, every_host: false, from: 0x198, to: 0x1a0,
        words: &[0x7E44_0301, 0x7E0A_0300] }, // v34 = v1, v5 = v0
    Code { len: 71424, fnv: 0xd4ad_cd05_ee09_9342, every_host: false, from: 0x198, to: 0x1a0,
        words: &[0x7E48_0301, 0x7E0A_0300] }, // v36 = v1, v5 = v0
    Code { len: 85120, fnv: 0xdf3a_5dc8_4c08_1844, every_host: false, from: 0xaec4, to: 0xaec8,
        words: &[0x7E3C_0314] }, // v30 = v20
    Code { len: 71424, fnv: 0xd4ad_cd05_ee09_9342, every_host: false, from: 0x8b5c, to: 0x8b60,
        words: &[0x7E3C_0310] }, // v30 = v16

    // CS_GenerateShadowMasks_Checkerboard_NoHair (5cf00dc39042edaf).
    // v35 = v8 & 31 at 0x29c. Keep the short paths for IDs 0..3. 0x5cc
    // restores EXEC from s1, then v14 and VCC are overwritten.
    Code { len: 35712, fnv: 0xb6e6_48d7_6401_6f9a, every_host: false, from: 0x3f8, to: 0x5cc,
        words: &material_flags(35, 27, 14) },
    // Same post-classification tree as `cascade_channel` in Wave32 (`exec_lo`),
    // entered when `v27 & 0x80 == 0` and `v27 & 0x2400 == 0` (outer `s30` saved at 0x7e0),
    // with `v38 == v26` on entry (0x5e8). Keeps `v27` intact for the disjoint arm at 0xa14,
    // writes updated flags to `v42` (copied to `v27` at 0x104c) and channel to `v38` (read
    // at 0x1120). `s0` is dead on entry and rewritten at 0xadc / 0x1074; `vcc_lo` stays
    // untouched for 0x13b0. `v24` and `v25` are overwritten at 0x1044..0x1048; no external
    // branch enters inside 0x7ec..0xa14.
    Code { len: 35712, fnv: 0xb6e6_48d7_6401_6f9a, every_host: false, from: 0x7ec, to: 0xa14,
        words: &cascade_channel_w32(35, 27, 42, 26, 38, 24) },

    // Downtown Vice City mesh shaders (8 paired meshes): both vertex and primitive
    // counts are seven-bit fields (`& 0x7f` / `bfe 7,7`) plus 1 (always 1..=128), so
    // the null allocation and its degenerate export are unreachable. Replace the
    // count check with direct scalar setup (removing 3 `v_readfirstlane`s and the dead
    // null branch) and collapse the 3-way primitive index compare with `v_max3_u32`.
    // 674e860f9713b8ce (s72=0x198+0x1b0, s74=0x1a4+0x1dcc, null mask s[2:3])
    Code { len: 8256, fnv: 0xe24e_9a0b_e755_8999, every_host: false, from: 0x1e28, to: 0x1e90,
        words: &mesh_counts_128(72, 74, 2) },
    Code { len: 8256, fnv: 0xe24e_9a0b_e755_8999, every_host: false, from: 0x1f00, to: 0x1f1c,
        words: &mesh_bounds(72, 10, 17, 18) },
    // dbbc6ccc56963935 (s72=0x198+0x1b0, s74=0x1a4+0x221c, null mask s[2:3])
    Code { len: 9344, fnv: 0x800a_232e_1ee0_e0e0, every_host: false, from: 0x2278, to: 0x22e0,
        words: &mesh_counts_128(72, 74, 2) },
    Code { len: 9344, fnv: 0x800a_232e_1ee0_e0e0, every_host: false, from: 0x2350, to: 0x236c,
        words: &mesh_bounds(72, 10, 17, 18) },
    // da22b2adfd4f76d3 (s76=0x13c+0x154, s78=0x148+0x9d8, null mask s[2:3])
    Code { len: 3200, fnv: 0x341c_6a6c_dba8_3002, every_host: false, from: 0x0a34, to: 0x0a9c,
        words: &mesh_counts_128(76, 78, 2) },
    Code { len: 3200, fnv: 0x341c_6a6c_dba8_3002, every_host: false, from: 0x0b0c, to: 0x0b28,
        words: &mesh_bounds(76, 33, 37, 60) },
    // 3c067b199b10fea2 (s82=0x18c+0x1a4, s84=0x198+0xac8, null mask s[14:15])
    Code { len: 3392, fnv: 0xb4d3_3e4d_b74a_1092, every_host: false, from: 0x0b24, to: 0x0b8c,
        words: &mesh_counts_128(82, 84, 14) },
    Code { len: 3392, fnv: 0xb4d3_3e4d_b74a_1092, every_host: false, from: 0x0c00, to: 0x0c1c,
        words: &mesh_bounds(82, 20, 21, 32) },
    // 0a2ea81ca59d6510 (s72=0x188+0x1a0, s74=0x194+0x1180, null mask s[2:3])
    Code { len: 5120, fnv: 0x2394_a868_4b6d_c08e, every_host: false, from: 0x11dc, to: 0x1244,
        words: &mesh_counts_128(72, 74, 2) },
    Code { len: 5120, fnv: 0x2394_a868_4b6d_c08e, every_host: false, from: 0x12b4, to: 0x12d0,
        words: &mesh_bounds(72, 10, 17, 18) },
    // ba8d52f4ea1a1bac (s44=0x1b4+0x1c0, s46=0x1c4+0xa20, null mask s[2:3])
    Code { len: 3200, fnv: 0x097f_e919_6880_ab95, every_host: false, from: 0x0a80, to: 0x0ae8,
        words: &mesh_counts_128(44, 46, 2) },
    Code { len: 3200, fnv: 0x097f_e919_6880_ab95, every_host: false, from: 0x0b58, to: 0x0b74,
        words: &mesh_bounds(44, 2, 7, 16) },
    // 99daf52a34e3b6a4 (s78=0x1d0+0x1e8, s80=0x1dc+0x16dc, null mask s[2:3])
    Code { len: 6528, fnv: 0x2cbf_f27c_9df3_bed6, every_host: false, from: 0x1738, to: 0x17a0,
        words: &mesh_counts_128(78, 80, 2) },
    Code { len: 6528, fnv: 0x2cbf_f27c_9df3_bed6, every_host: false, from: 0x1810, to: 0x182c,
        words: &mesh_bounds(78, 24, 25, 29) },
    // 792314eae4f7da77 (s82=0x18c+0x1a4, s84=0x198+0xc0c, null mask s[14:15])
    Code { len: 3776, fnv: 0x1a8b_3395_2a60_4777, every_host: false, from: 0x0c68, to: 0x0cd0,
        words: &mesh_counts_128(82, 84, 14) },
    Code { len: 3776, fnv: 0x1a8b_3395_2a60_4777, every_host: false, from: 0x0d44, to: 0x0d60,
        words: &mesh_bounds(82, 16, 31, 39) },
    // Downtown Vice City TransformSkinD_NoDeform meshes (paired with 2af15279 / b3d05023):
    // both counts are seven-bit fields plus 1 (always 1..=128), so the null export is dead.
    // fd08d25a8c755b78 (s72=0x188+0x1a0, s74=0x194+0x1248, null mask s[2:3])
    Code { len: 5312, fnv: 0x6c2e_8c1e_6b79_6062, every_host: false, from: 0x12a4, to: 0x130c,
        words: &mesh_counts_128(72, 74, 2) },
    Code { len: 5312, fnv: 0x6c2e_8c1e_6b79_6062, every_host: false, from: 0x137c, to: 0x1398,
        words: &mesh_bounds(72, 10, 17, 18) },
    // 18bbb989c875c8fb (s72=0x188+0x1a0, s74=0x194+0x1694, null mask s[2:3])
    Code { len: 6400, fnv: 0x07ac_afcb_4c3f_5d18, every_host: false, from: 0x16f0, to: 0x1758,
        words: &mesh_counts_128(72, 74, 2) },
    Code { len: 6400, fnv: 0x07ac_afcb_4c3f_5d18, every_host: false, from: 0x17c8, to: 0x17e4,
        words: &mesh_bounds(72, 10, 17, 18) },
    // b68376181e9c8b2f (s78=0x1d0+0x1e8, s80=0x1dc+0x16dc, null mask s[2:3])
    Code { len: 6528, fnv: 0xe2e9_6157_7632_74c1, every_host: false, from: 0x1738, to: 0x17a0,
        words: &mesh_counts_128(78, 80, 2) },
    Code { len: 6528, fnv: 0xe2e9_6157_7632_74c1, every_host: false, from: 0x1810, to: 0x182c,
        words: &mesh_bounds(78, 24, 25, 29) },
    // bad29c92addfa881 (MS_VS_Transform_0c91b99b, paired with 26319e68): s54/s55 scale the
    // 7-bit+1 counts by instance count s0 (0x3d4..0x3f0), so use checked `mesh_counts`.
    Code { len: 4416, fnv: 0xe857_bbed_be05_ccb1, every_host: false, from: 0x0f08, to: 0x0f70,
        words: &mesh_counts(54, 55) },
    Code { len: 4416, fnv: 0xe857_bbed_be05_ccb1, every_host: false, from: 0x0fe4, to: 0x1000,
        words: &mesh_bounds(54, 1, 2, 3) },

    // The cascade switches otherwise need a wave vote for each case
    // across both halves. v44 is masked at 0x350, v34 at 0xb0b8 /
    // 0x8d48. Each switch rejoins at the restore of EXEC from s[0:1].
    // Its intermediate EXEC saves are dead, as are VCC and the scratch
    // VGPR (next written at 0x650 / 0x62c, 0xb2fc / 0x8f94).
    Code { len: 85120, fnv: 0xdf3a_5dc8_4c08_1844, every_host: false, from: 0x41c, to: 0x628,
        words: &material_flags(44, 26, 9) },
    Code { len: 85120, fnv: 0xdf3a_5dc8_4c08_1844, every_host: false, from: 0xb0ec, to: 0xb2f8,
        words: &material_flags(34, 28, 29) },
    Code { len: 71424, fnv: 0xd4ad_cd05_ee09_9342, every_host: false, from: 0x41c, to: 0x628,
        words: &material_flags(44, 26, 9) },
    Code { len: 71424, fnv: 0xd4ad_cd05_ee09_9342, every_host: false, from: 0x8d84, to: 0x8f90,
        words: &material_flags(34, 28, 18) },

    // CS_ShadowRenderTiledCascadesAlphaCB (922e1d0ee1e19a85) and
    // CS_ShadowRenderTiledCascadesCB (be6ce5d849d51127).
    Code { len: 85120, fnv: 0xdf3a_5dc8_4c08_1844, every_host: false, from: 0x70, to: 0x78, words: CASCADE_ELECT },
    Code { len: 85120, fnv: 0xdf3a_5dc8_4c08_1844, every_host: false, from: 0xcc, to: 0xfc, words: CASCADE_TILE },
    Code { len: 85120, fnv: 0xdf3a_5dc8_4c08_1844, every_host: false, from: 0x114, to: 0x124, words: CASCADE_SHIFT },
    Code { len: 71424, fnv: 0xd4ad_cd05_ee09_9342, every_host: false, from: 0x70, to: 0x78, words: CASCADE_ELECT },
    Code { len: 71424, fnv: 0xd4ad_cd05_ee09_9342, every_host: false, from: 0xcc, to: 0xfc, words: CASCADE_TILE },
    Code { len: 71424, fnv: 0xd4ad_cd05_ee09_9342, every_host: false, from: 0x114, to: 0x124, words: CASCADE_SHIFT },

    // CS_ApplyCombinedDeferred (577248728544d74b). Drop the PC-relative
    // pointer setup. Copy the loop index at each back-edge target.
    Code { len: 6272, fnv: 0x548e_8f85_db5f_8d19, every_host: false, from: 0x6c8, to: 0x6d8, words: &[] },
    Code { len: 6272, fnv: 0x548e_8f85_db5f_8d19, every_host: false, from: 0x6f0, to: 0x6f4, words: &[0xBE86_034A] },
    Code { len: 6272, fnv: 0x548e_8f85_db5f_8d19, every_host: false, from: 0x6f4, to: 0x734, words: DEFERRED_FIRST },
    Code { len: 6272, fnv: 0x548e_8f85_db5f_8d19, every_host: false, from: 0x7d4, to: 0x818, words: DEFERRED_SECOND },
    Code { len: 6272, fnv: 0x548e_8f85_db5f_8d19, every_host: false, from: 0x8c8, to: 0x908, words: DEFERRED_THIRD },
    Code { len: 6272, fnv: 0x548e_8f85_db5f_8d19, every_host: false, from: 0x1218, to: 0x1228, words: &[] },
    Code { len: 6272, fnv: 0x548e_8f85_db5f_8d19, every_host: false, from: 0x1240, to: 0x1244, words: &[0xBE86_0342] },
    Code { len: 6272, fnv: 0x548e_8f85_db5f_8d19, every_host: false, from: 0x1244, to: 0x1284, words: DEFERRED_FIRST },
    Code { len: 6272, fnv: 0x548e_8f85_db5f_8d19, every_host: false, from: 0x1324, to: 0x1368, words: DEFERRED_SECOND },
    Code { len: 6272, fnv: 0x548e_8f85_db5f_8d19, every_host: false, from: 0x1418, to: 0x1458, words: DEFERRED_THIRD },
    // CS_TemporalResolve2_Water (9a33a94e28209a2f). Nerr/larp-nerr
    // f73e22b, via aqu1nex (VODKA #533). Full resolution dispatches
    // four groups per tile. Half resolution still doubles coordinates.
    Code {
        len: 78528,
        fnv: 0x50dd_1599_dd20_8467,
        from: 0x88,
        to: 0xe0,
        every_host: true,
        words: &[
            0x9007_814B, // s7 = s75 >> 1 (half: 0, full: 1)
            0x8F08_8107, // s8 = s7 << 1
            0x9006_080A, // s6 = group >> s8
            0x8111_C110, // s17 = s75 * s75 - 1
            0x8711_110A, // s17 = group & s17
            0x81E0_0781, // s96 = 1 - s7
        ],
    },
    Code {
        len: 78528,
        fnv: 0x50dd_1599_dd20_8467,
        from: 0x1d0,
        to: 0x1d8,
        every_host: true,
        words: &[
            0x3402_1660, // v1 = v11 << s96
            0x3400_1460, // v0 = v10 << s96
        ],
    },
    // PoolBoyVI, VODKA #1285. The nine history candidates are in-bounds
    // integer pixels (0x11e5c..0x11e88). The original multiplies both axes
    // by 0.5 even when equal widths (s[6:7], 0x1b8) skip reconstruction
    // of the previous frame's pixel at 0x11ea8..0x11f48. Convert first
    // and halve only on that reconstruction path. For nonnegative pixels
    // uint(p) >> 1 equals uint(p * 0.5). The last word is s_nop padding.
    Code {
        len: 78528,
        fnv: 0x50dd_1599_dd20_8467,
        from: 0x11e8c,
        to: 0x11ea8,
        every_host: true,
        words: &[
            0x87EA_067E, // s_and_b64 vcc, exec, s[6:7]
            0x7E1C_0F0E, // v_cvt_u32_f32 v14, v14
            0x7E1E_0F0F, // v_cvt_u32_f32 v15, v15
            0xBF87_002B, // s_cbranch_vccnz 0x11f48
            0x2C1C_1C81, // v_lshrrev_b32 v14, 1, v14
            0x2C1E_1E81, // v_lshrrev_b32 v15, 1, v15
        ],
    },
    // Both output formats join at the first store. The three following
    // stores at (+1,0), (0,+1), (+1,+1) belong only to a half-resolution
    // ray. At full resolution they race the lanes for those pixels, even
    // across tile boundaries. The first store is the lane's own pixel.
    // s96 still holds the shift above. Use the nop at 0x12f8c and the
    // waitcnt (a no-op in translation) to branch after that store. Leave
    // VCC for the next format choice at 0x12fa4 unchanged.
    Code {
        len: 78528,
        fnv: 0x50dd_1599_dd20_8467,
        from: 0x12f7c,
        to: 0x12f80,
        every_host: true,
        words: &[0xBF82_0003], // packed output joins at 0x12f8c
    },
    Code {
        len: 78528,
        fnv: 0x50dd_1599_dd20_8467,
        from: 0x12f8c,
        to: 0x12fa4,
        every_host: true,
        words: &[
            0x4A0C_0081, // v_add_nc_u32 v6, 1, v0
            0x87EA_087E, // s_and_b64 vcc, exec, s[8:9]
            0xBF06_8060, // s_cmp_eq_u32 s96, 0
            0xF020_1F08, // image_store at (v0, v1), originally 0x12f9c
            0x0000_0D00,
            0xBF85_008C, // s_cbranch_scc1 0x131d4 (s_endpgm)
        ],
    },
    // Full-resolution reflections (temporal resolves and spatial filters) by zeldapkmn,
    // LarpCity #5225. Backported by MarkPorohnja in VODKA #902.
    // The reflections' temporal resolves, CS_TemporalResolve2_Opaque_FrameStatistics
    // (71883e40620a567a) and TemporalResolve1_Alpha (34992f2b65a789a5): the cache of reflection
    // texels a thread group keeps in LDS, made to hold what a group reads when the reflections
    // are traced at the screen's resolution (`global_illumination_quality` ultra). The console
    // runs both with the reflections at half resolution only, and its builds of them have the
    // cache that fits that.
    //
    // 71883e40620a567a. A group is 8 x 8 pixels, a quarter of a tile. `s46` is
    // `round(screen width / reflection width)` (0x168-0x198): 2 on the console, 1 at ultra. The
    // cache starts at texel `v8, v9 = (pixel & -8) / s46 - 2` (0x16c-0x25c): the group's texels
    // and two more on each side, for the neighbourhood a pixel filters. The fill (0x2a0-0x48c,
    // `for (i = thread; i < 64; i += 64)`: one pass) takes the texel at (x, y) = (i & 7, i >> 3)
    // from there and stores it as entry `x * 8 + y`: the colour's three dwords at
    // 260 + 12 * entry, the sample's position at 4 + 4 * entry. A pixel then reads the entry of
    // its own texel, `x, y = v12, v11 = texel - v8, v9` (0x624, 0x630; the read at 0x668-0x684,
    // made by every pixel when `s52 == s40`, 0x58c), and those of the texels up to two away
    // (0x6c4-0xc1c: `s12` = -2..2 on x, five reads on y), each as `(x << 3) + y`.
    //
    // At half resolution a group lies on 4 x 4 texels: x and y are 2..5, with the neighbours
    // 0..7, the 64 entries. At full resolution it lies on 8 x 8: x and y are 2..9, with the
    // neighbours 0..11. A pixel in the group's columns 6 and 7 then reads entries 66 and up,
    // which nothing wrote, as its own texel, and one in rows 6 and 7 reads
    // `(x + 1) * 8 + (y - 8)`, the texel a column on and eight rows up; a position read at
    // 4 + 4 * entry from entry 64 on is a colour's dword. On the screen: dark vertical lines and
    // fainter horizontal ones every 8 pixels of the render resolution, on every surface with
    // reflections (issue #1474).
    //
    // The layer's cache has 16 entries a column: entry `x * 16 + y`, with (x, y) =
    // (i & 15, i >> 4) for i below 192 (three passes: x 0..15, y 0..11), which holds the texels
    // either resolution reads, each at the (x, y) the console's code has it at. The colours stay
    // at 260 + 12 * entry (entries to 255: up to byte 3332) and the positions go behind them, at
    // 3332 + 4 * entry (up to 4356); `LDS_BYTES` gives both programs the 4,608 bytes that takes
    // (their headers allocate 1,536). The words changed are the fill's two that make (x, y), its
    // test, every `<< 3` that makes an entry of an x (not the `<< 3` of `entry * 12`, which
    // follows a `v_lshlrev_b32 .., 2, entry` each time), and the offset of every access to a
    // position; the stores and reads of colours, and LDS[0], are as they were.
    //
    // The fill's test, `v_cmpx_gt_u32 exec, 0xffffffc0, v7` (0x480), puts in EXEC the threads
    // that leave the loop (those whose index plus 64 does not wrap: all, after the first pass);
    // `v_cmpx_le_u32 exec, 128, v7` puts them there in the pass of index 128 + thread, so every
    // thread makes three passes. `v7` then holds that index, and is next written at 0x4a4 with
    // nothing reading it before. A group fills 192 entries where it filled 64, at half
    // resolution too, where it reads 64 of them.
    //
    // 34992f2b65a789a5: the same cache and layout, filled at 0x2c8-0x484 ((x, y) at 0x2d0 and
    // 0x2d4, the entry at 0x39c, the test at 0x478; `v6`, the index, is next written at 0x490).
    // Its texels are the reflection's (`s10`, 0x150-0x194, is the screen's width over the
    // reflection's), or every second one of them when LDS[0], a bit for each 2 x 2 block of the
    // group's pixels (0x110-0x138), has fewer than five bits set (`s30` = 2, 0x164-0x198). The
    // cache starts at `v1, v10 = (pixel & -8) / (s10 * s30) - 2` (0x19c-0x270), and a pixel's own
    // entry is at `x, y = v7, v8 = (texel >> (s30 - 1)) - v1, v10` (0x770-0x79c): 2..9 when
    // `s10 * s30` is 1. The reads: the pixel's own (0x8c8); three a pass of `s10` = -1..1 (0xa48,
    // 0xb6c, 0xc98: x and y up to two away); and those of the passes of `s14` and `s10` = -1..1
    // at 0xdc0-0x1340 (one or two away: `v26` and `v25` are a pass's two `x << 3`, 0xdd8 and
    // 0xddc, and the position's entry is made at 0x1008 and 0x12b8).
    //
    // 71883e40620a567a: the fill's (x, y).
    Code {
        len: 8512,
        fnv: 0x425f_4f8e_ab8c_7578,
        from: 0x2a8,
        to: 0x2b0,
        every_host: true,
        words: &[
            0x3616_0E8F, // 2a8 v_and_b32 v11, 15, v7 (7): x
            0x2C18_0E84, // 2ac v_lshrrev_b32 v12, 4, v7 (3): y
        ],
    },
    Code {
        len: 8512,
        fnv: 0x425f_4f8e_ab8c_7578,
        from: 0x3a8,
        to: 0x3b0,
        every_host: true,
        words: &[
            0xD746_000B, // 3a8 v_lshl_add_u32 v11, v11, 4, v12 (3): the entry written
            0x0431_090B,
        ],
    },
    // The position's store, and the fill's test: three passes.
    Code {
        len: 8512,
        fnv: 0x425f_4f8e_ab8c_7578,
        from: 0x478,
        to: 0x488,
        every_host: true,
        words: &[
            0xD834_0D04, // 478 ds_write_b32 v19, v12 offset:3332 (offset:4): the position
            0x0000_0C13,
            0x7DA6_0EFF, // 480 v_cmpx_le_u32 exec, 128, v7 (v_cmpx_gt_u32 exec, 0xffffffc0, v7)
            0x0000_0080,
        ],
    },
    // The reads.
    Code {
        len: 8512,
        fnv: 0x425f_4f8e_ab8c_7578,
        from: 0x668,
        to: 0x670,
        every_host: true,
        words: &[
            0xD746_0006, // 668 v_lshl_add_u32 v6, v12, 4, v11 (3): the pixel's own entry
            0x042D_090C,
        ],
    },
    Code {
        len: 8512,
        fnv: 0x425f_4f8e_ab8c_7578,
        from: 0x7e8,
        to: 0x7f0,
        every_host: true,
        words: &[
            0xD747_0027, // 7e8 v_add_lshl_u32 v39, s12, v12, 4 (3): the entries of column x + s12
            0x0212_180C,
        ],
    },
    Code {
        len: 8512,
        fnv: 0x425f_4f8e_ab8c_7578,
        from: 0x868,
        to: 0x870,
        every_host: true,
        words: &[
            0xD8D8_0D04, // 868 ds_read_b32 v43, v43 offset:3332 (offset:4)
            0x2B00_002B,
        ],
    },
    Code {
        len: 8512,
        fnv: 0x425f_4f8e_ab8c_7578,
        from: 0x938,
        to: 0x940,
        every_host: true,
        words: &[
            0xD8D8_0D04, // 938 ds_read_b32 v43, v43 offset:3332 (offset:4)
            0x2B00_002B,
        ],
    },
    Code {
        len: 8512,
        fnv: 0x425f_4f8e_ab8c_7578,
        from: 0xa08,
        to: 0xa10,
        every_host: true,
        words: &[
            0xD8D8_0D04, // a08 ds_read_b32 v43, v43 offset:3332 (offset:4)
            0x2B00_002B,
        ],
    },
    Code {
        len: 8512,
        fnv: 0x425f_4f8e_ab8c_7578,
        from: 0xad8,
        to: 0xae0,
        every_host: true,
        words: &[
            0xD8D8_0D04, // ad8 ds_read_b32 v43, v43 offset:3332 (offset:4)
            0x2B00_002B,
        ],
    },
    Code {
        len: 8512,
        fnv: 0x425f_4f8e_ab8c_7578,
        from: 0xba4,
        to: 0xbac,
        every_host: true,
        words: &[
            0xD8D8_0D04, // ba4 ds_read_b32 v42, v42 offset:3332 (offset:4)
            0x2A00_002A,
        ],
    },
    // 34992f2b65a789a5: the fill's (x, y).
    Code {
        len: 9728,
        fnv: 0x4a91_3b36_d8c4_f41d,
        from: 0x2d0,
        to: 0x2d8,
        every_host: true,
        words: &[
            0x361C_0C8F, // 2d0 v_and_b32 v14, 15, v6 (7): x
            0x2C1E_0C84, // 2d4 v_lshrrev_b32 v15, 4, v6 (3): y
        ],
    },
    Code {
        len: 9728,
        fnv: 0x4a91_3b36_d8c4_f41d,
        from: 0x39c,
        to: 0x3a4,
        every_host: true,
        words: &[
            0xD746_000E, // 39c v_lshl_add_u32 v14, v14, 4, v15 (3): the entry written
            0x043D_090E,
        ],
    },
    // The position's store, and the fill's test: three passes.
    Code {
        len: 9728,
        fnv: 0x4a91_3b36_d8c4_f41d,
        from: 0x470,
        to: 0x480,
        every_host: true,
        words: &[
            0xD834_0D04, // 470 ds_write_b32 v21, v15 offset:3332 (offset:4): the position
            0x0000_0F15,
            0x7DA6_0CFF, // 478 v_cmpx_le_u32 exec, 128, v6 (v_cmpx_gt_u32 exec, 0xffffffc0, v6)
            0x0000_0080,
        ],
    },
    // The reads.
    Code {
        len: 9728,
        fnv: 0x4a91_3b36_d8c4_f41d,
        from: 0x8c8,
        to: 0x8d0,
        every_host: true,
        words: &[
            0xD746_0009, // 8c8 v_lshl_add_u32 v9, v7, 4, v8 (3): the pixel's own entry
            0x0421_0907,
        ],
    },
    Code {
        len: 9728,
        fnv: 0x4a91_3b36_d8c4_f41d,
        from: 0xa48,
        to: 0xa50,
        every_host: true,
        words: &[
            0xD747_001B, // a48 v_add_lshl_u32 v27, v27, v7, 4 (3)
            0x0212_0F1B,
        ],
    },
    Code {
        len: 9728,
        fnv: 0x4a91_3b36_d8c4_f41d,
        from: 0xab0,
        to: 0xab8,
        every_host: true,
        words: &[
            0xD8D8_0D04, // ab0 ds_read_b32 v30, v30 offset:3332 (offset:4)
            0x1E00_001E,
        ],
    },
    Code {
        len: 9728,
        fnv: 0x4a91_3b36_d8c4_f41d,
        from: 0xb6c,
        to: 0xb74,
        every_host: true,
        words: &[
            0xD746_001E, // b6c v_lshl_add_u32 v30, v27, 4, v8 (3)
            0x0421_091B,
        ],
    },
    Code {
        len: 9728,
        fnv: 0x4a91_3b36_d8c4_f41d,
        from: 0xbd0,
        to: 0xbd8,
        every_host: true,
        words: &[
            0xD8D8_0D04, // bd0 ds_read_b32 v30, v30 offset:3332 (offset:4)
            0x1E00_001E,
        ],
    },
    Code {
        len: 9728,
        fnv: 0x4a91_3b36_d8c4_f41d,
        from: 0xc98,
        to: 0xca0,
        every_host: true,
        words: &[
            0xD747_001C, // c98 v_add_lshl_u32 v28, v28, v7, 4 (3)
            0x0212_0F1C,
        ],
    },
    Code {
        len: 9728,
        fnv: 0x4a91_3b36_d8c4_f41d,
        from: 0xd00,
        to: 0xd08,
        every_host: true,
        words: &[
            0xD8D8_0D04, // d00 ds_read_b32 v30, v30 offset:3332 (offset:4)
            0x1E00_001E,
        ],
    },
    Code {
        len: 9728,
        fnv: 0x4a91_3b36_d8c4_f41d,
        from: 0xdd8,
        to: 0xde0,
        every_host: true,
        words: &[
            0x3434_2E84, // dd8 v_lshlrev_b32 v26, 4, v23 (3): column x + s14
            0x3432_3084, // ddc v_lshlrev_b32 v25, 4, v24 (3): column x + 2 * s14
        ],
    },
    Code {
        len: 9728,
        fnv: 0x4a91_3b36_d8c4_f41d,
        from: 0x1008,
        to: 0x100c,
        every_host: true,
        words: &[
            0x343E_3E84, // 1008 v_lshlrev_b32 v31, 4, v31 (3): the column of the position read
        ],
    },
    Code {
        len: 9728,
        fnv: 0x4a91_3b36_d8c4_f41d,
        from: 0x1020,
        to: 0x1028,
        every_host: true,
        words: &[
            0xD8D8_0D04, // 1020 ds_read_b32 v27, v27 offset:3332 (offset:4)
            0x1B00_001B,
        ],
    },
    Code {
        len: 9728,
        fnv: 0x4a91_3b36_d8c4_f41d,
        from: 0x12b8,
        to: 0x12bc,
        every_host: true,
        words: &[
            0x343E_3E84, // 12b8 v_lshlrev_b32 v31, 4, v31 (3): the same in the pass's second half
        ],
    },
    Code {
        len: 9728,
        fnv: 0x4a91_3b36_d8c4_f41d,
        from: 0x12d0,
        to: 0x12d8,
        every_host: true,
        words: &[
            0xD8D8_0D04, // 12d0 ds_read_b32 v27, v27 offset:3332 (offset:4)
            0x1B00_001B,
        ],
    },
    // The three TemporalResolve1 siblings below and the SpatialFilter full-resolution gather /
    // store rules after them: adapted from NEAT v0.2.0
    // (clemthohere/NEAT-Xbox-compatibility-layer, 0a8b11c), GPL-3.0-or-later. Every replaced
    // word was checked against the title's code in shaders.rpf (Wave 12C, 2026-12-18): each
    // differs from the original only where the comments say (constants, LDS offsets, the
    // fill loop's bound), and the fill index is overwritten after its loop (0x424 / 0x414 /
    // 0x3a4) as stated.
    // 0ffd3b911e35e7d0 (CS_TemporalResolve1_Opaque_FrameStatistics): same 8x8 -> 16x12 LDS
    // cache widening as 71883e40620a567a. Colours at 260 + 12*entry (LDS[0] at 0), positions
    // moved from offset:4 to offset:3332. Fill index `v1` is overwritten at 0x424 (image_load)
    // before any read after the loop.
    Code {
        len: 8512,
        fnv: 0x7e3c_ed6b_269c_dc97,
        from: 0x230,
        to: 0x238,
        every_host: true,
        words: &[
            0x3616_028F, // 230 v_and_b32 v11, 15, v1 (7): x
            0x2C18_0284, // 234 v_lshrrev_b32 v12, 4, v1 (3): y
        ],
    },
    Code {
        len: 8512,
        fnv: 0x7e3c_ed6b_269c_dc97,
        from: 0x330,
        to: 0x338,
        every_host: true,
        words: &[
            0xD746_000B, // 330 v_lshl_add_u32 v11, v11, 4, v12 (3): the entry written
            0x0431_090B,
        ],
    },
    Code {
        len: 8512,
        fnv: 0x7e3c_ed6b_269c_dc97,
        from: 0x400,
        to: 0x410,
        every_host: true,
        words: &[
            0xD834_0D04, // 400 ds_write_b32 v19, v12 offset:3332 (offset:4): the position
            0x0000_0C13,
            0x7DA6_02FF, // 408 v_cmpx_le_u32 exec, 128, v1 (v_cmpx_gt_u32 exec, 0xffffffc0, v1)
            0x0000_0080,
        ],
    },
    Code {
        len: 8512,
        fnv: 0x7e3c_ed6b_269c_dc97,
        from: 0x5a0,
        to: 0x5a8,
        every_host: true,
        words: &[
            0xD746_0001, // 5a0 v_lshl_add_u32 v1, v12, 4, v13 (3): the pixel's own entry
            0x0435_090C,
        ],
    },
    Code {
        len: 8512,
        fnv: 0x7e3c_ed6b_269c_dc97,
        from: 0x710,
        to: 0x718,
        every_host: true,
        words: &[
            0xD747_0019, // 710 v_add_lshl_u32 v25, s7, v12, 4 (3): column x + s7
            0x0212_1807,
        ],
    },
    Code {
        len: 8512,
        fnv: 0x7e3c_ed6b_269c_dc97,
        from: 0x770,
        to: 0x778,
        every_host: true,
        words: &[
            0xD8D8_0D04, // 770 ds_read_b32 v30, v30 offset:3332 (offset:4)
            0x1E00_001E,
        ],
    },
    Code {
        len: 8512,
        fnv: 0x7e3c_ed6b_269c_dc97,
        from: 0x840,
        to: 0x848,
        every_host: true,
        words: &[
            0xD8D8_0D04, // 840 ds_read_b32 v30, v30 offset:3332 (offset:4)
            0x1E00_001E,
        ],
    },
    Code {
        len: 8512,
        fnv: 0x7e3c_ed6b_269c_dc97,
        from: 0x910,
        to: 0x918,
        every_host: true,
        words: &[
            0xD8D8_0D04, // 910 ds_read_b32 v30, v30 offset:3332 (offset:4)
            0x1E00_001E,
        ],
    },
    Code {
        len: 8512,
        fnv: 0x7e3c_ed6b_269c_dc97,
        from: 0x9e0,
        to: 0x9e8,
        every_host: true,
        words: &[
            0xD8D8_0D04, // 9e0 ds_read_b32 v30, v30 offset:3332 (offset:4)
            0x1E00_001E,
        ],
    },
    Code {
        len: 8512,
        fnv: 0x7e3c_ed6b_269c_dc97,
        from: 0xab0,
        to: 0xab8,
        every_host: true,
        words: &[
            0xD8D8_0D04, // ab0 ds_read_b32 v32, v32 offset:3332 (offset:4)
            0x2000_0020,
        ],
    },
    // 6547aeeef562cc81 (CS_TemporalResolve1_Opaque): same 8x8 -> 16x12 LDS cache widening.
    // No LDS[0] stats word: colours at 256 + 12*entry (up to 3328), positions moved from
    // offset:0 to offset:3332 (up to 4356 <= 4608). Fill index `v8` is overwritten at 0x414.
    Code {
        len: 7168,
        fnv: 0x1b47_fc62_14f0_1eab,
        from: 0x220,
        to: 0x228,
        every_host: true,
        words: &[
            0x3616_108F, // 220 v_and_b32 v11, 15, v8 (7): x
            0x2C18_1084, // 224 v_lshrrev_b32 v12, 4, v8 (3): y
        ],
    },
    Code {
        len: 7168,
        fnv: 0x1b47_fc62_14f0_1eab,
        from: 0x320,
        to: 0x328,
        every_host: true,
        words: &[
            0xD746_000B, // 320 v_lshl_add_u32 v11, v11, 4, v12 (3): the entry written
            0x0431_090B,
        ],
    },
    Code {
        len: 7168,
        fnv: 0x1b47_fc62_14f0_1eab,
        from: 0x3f0,
        to: 0x400,
        every_host: true,
        words: &[
            0xD834_0D04, // 3f0 ds_write_b32 v19, v12 offset:3332 (offset:0): the position
            0x0000_0C13,
            0x7DA6_10FF, // 3f8 v_cmpx_le_u32 exec, 128, v8 (v_cmpx_gt_u32 exec, 0xffffffc0, v8)
            0x0000_0080,
        ],
    },
    Code {
        len: 7168,
        fnv: 0x1b47_fc62_14f0_1eab,
        from: 0x594,
        to: 0x59c,
        every_host: true,
        words: &[
            0xD746_0008, // 594 v_lshl_add_u32 v8, v6, 4, v7 (3): the pixel's own entry
            0x041D_0906,
        ],
    },
    Code {
        len: 7168,
        fnv: 0x1b47_fc62_14f0_1eab,
        from: 0x700,
        to: 0x708,
        every_host: true,
        words: &[
            0xD747_001D, // 700 v_add_lshl_u32 v29, s7, v6, 4 (3): column x + s7
            0x0212_0C07,
        ],
    },
    Code {
        len: 7168,
        fnv: 0x1b47_fc62_14f0_1eab,
        from: 0x760,
        to: 0x768,
        every_host: true,
        words: &[
            0xD8D8_0D04, // 760 ds_read_b32 v33, v33 offset:3332 (offset:0)
            0x2100_0021,
        ],
    },
    Code {
        len: 7168,
        fnv: 0x1b47_fc62_14f0_1eab,
        from: 0x830,
        to: 0x838,
        every_host: true,
        words: &[
            0xD8D8_0D04, // 830 ds_read_b32 v33, v33 offset:3332 (offset:0)
            0x2100_0021,
        ],
    },
    Code {
        len: 7168,
        fnv: 0x1b47_fc62_14f0_1eab,
        from: 0x900,
        to: 0x908,
        every_host: true,
        words: &[
            0xD8D8_0D04, // 900 ds_read_b32 v33, v33 offset:3332 (offset:0)
            0x2100_0021,
        ],
    },
    Code {
        len: 7168,
        fnv: 0x1b47_fc62_14f0_1eab,
        from: 0x9d0,
        to: 0x9d8,
        every_host: true,
        words: &[
            0xD8D8_0D04, // 9d0 ds_read_b32 v33, v33 offset:3332 (offset:0)
            0x2100_0021,
        ],
    },
    Code {
        len: 7168,
        fnv: 0x1b47_fc62_14f0_1eab,
        from: 0xaa0,
        to: 0xaa8,
        every_host: true,
        words: &[
            0xD8D8_0D04, // aa0 ds_read_b32 v32, v32 offset:3332 (offset:0)
            0x2000_0020,
        ],
    },
    // cdaa46da629ca631 (CS_TemporalResolve1_Water): same 8x8 -> 16x12 LDS cache widening.
    // Colours at 256 + 12*entry, positions moved from offset:0 to offset:3332. Its 3x3 filter
    // loop (`s7` = -1..1) is unrolled 2x along X (column shifts at 0x838 and 0xad0, three
    // position reads per X half = 6 reads). Fill index `v9` is overwritten at 0x3a4.
    Code {
        len: 6272,
        fnv: 0x9182_a516_b505_e2ab,
        from: 0x210,
        to: 0x218,
        every_host: true,
        words: &[
            0x3618_128F, // 210 v_and_b32 v12, 15, v9 (7): x
            0x2C1A_1284, // 214 v_lshrrev_b32 v13, 4, v9 (3): y
        ],
    },
    Code {
        len: 6272,
        fnv: 0x9182_a516_b505_e2ab,
        from: 0x2b4,
        to: 0x2bc,
        every_host: true,
        words: &[
            0xD746_000C, // 2b4 v_lshl_add_u32 v12, v12, 4, v13 (3): the entry written
            0x0435_090C,
        ],
    },
    Code {
        len: 6272,
        fnv: 0x9182_a516_b505_e2ab,
        from: 0x388,
        to: 0x398,
        every_host: true,
        words: &[
            0xD834_0D04, // 388 ds_write_b32 v19, v13 offset:3332 (offset:0): the position
            0x0000_0D13,
            0x7DA6_12FF, // 390 v_cmpx_le_u32 exec, 128, v9 (v_cmpx_gt_u32 exec, 0xffffffc0, v9)
            0x0000_0080,
        ],
    },
    Code {
        len: 6272,
        fnv: 0x9182_a516_b505_e2ab,
        from: 0x688,
        to: 0x690,
        every_host: true,
        words: &[
            0xD746_0006, // 688 v_lshl_add_u32 v6, v8, 4, v9 (3): the pixel's own entry
            0x0425_0908,
        ],
    },
    Code {
        len: 6272,
        fnv: 0x9182_a516_b505_e2ab,
        from: 0x838,
        to: 0x840,
        every_host: true,
        words: &[
            0xD747_001D, // 838 v_add_lshl_u32 v29, s7, v8, 4 (3): first unrolled X column
            0x0212_1007,
        ],
    },
    Code {
        len: 6272,
        fnv: 0x9182_a516_b505_e2ab,
        from: 0x8a0,
        to: 0x8a8,
        every_host: true,
        words: &[
            0xD8D8_0D04, // 8a0 ds_read_b32 v33, v33 offset:3332 (offset:0)
            0x2100_0021,
        ],
    },
    Code {
        len: 6272,
        fnv: 0x9182_a516_b505_e2ab,
        from: 0x978,
        to: 0x980,
        every_host: true,
        words: &[
            0xD8D8_0D04, // 978 ds_read_b32 v33, v33 offset:3332 (offset:0)
            0x2100_0021,
        ],
    },
    Code {
        len: 6272,
        fnv: 0x9182_a516_b505_e2ab,
        from: 0xa50,
        to: 0xa58,
        every_host: true,
        words: &[
            0xD8D8_0D04, // a50 ds_read_b32 v32, v32 offset:3332 (offset:0)
            0x2000_0020,
        ],
    },
    Code {
        len: 6272,
        fnv: 0x9182_a516_b505_e2ab,
        from: 0xad0,
        to: 0xad8,
        every_host: true,
        words: &[
            0xD747_001D, // ad0 v_add_lshl_u32 v29, s7, v8, 4 (3): second unrolled X column
            0x0212_1007,
        ],
    },
    Code {
        len: 6272,
        fnv: 0x9182_a516_b505_e2ab,
        from: 0xb38,
        to: 0xb40,
        every_host: true,
        words: &[
            0xD8D8_0D04, // b38 ds_read_b32 v33, v33 offset:3332 (offset:0)
            0x2100_0021,
        ],
    },
    Code {
        len: 6272,
        fnv: 0x9182_a516_b505_e2ab,
        from: 0xc10,
        to: 0xc18,
        every_host: true,
        words: &[
            0xD8D8_0D04, // c10 ds_read_b32 v33, v33 offset:3332 (offset:0)
            0x2100_0021,
        ],
    },
    Code {
        len: 6272,
        fnv: 0x9182_a516_b505_e2ab,
        from: 0xce8,
        to: 0xcf0,
        every_host: true,
        words: &[
            0xD8D8_0D04, // ce8 ds_read_b32 v32, v32 offset:3332 (offset:0)
            0x2000_0020,
        ],
    },
    // The reflections' spatial filters, SpatialFilter_Std (63381c3250b287fa) and SpatialFilter
    // (ff6fdf23ce0b9048): where they store a texel's filtered colour when the reflections are
    // traced at the screen's resolution (`global_illumination_quality` ultra), which the console
    // does not do. The two builds have the same head and the same end; the offsets are
    // SpatialFilter_Std's, with SpatialFilter's in brackets.
    //
    // A thread is one reflection texel, `v0, v1` (0x118, 0x124), of a group of 8 x 8: one group
    // for a 16 x 16 tile of the screen at half resolution and, as these builds read the group's
    // number, four at full (`s6` = 1 or 2, 0x50-0x60, from the reflection's width against the
    // screen's; the number is taken apart with it, 0x64-0x124. The tiles the title runs them
    // for at full resolution are another rule's, below). The filter stores two things:
    // - at the texel, `v0, v1`, its hit distance and hit vector (0x14d4 [0x3764]);
    // - at the screen's pixels, its colour (0x13a4-0x14b4 [0x3634-0x3744]): it gathers a word
    //   of each of four pixels at `(v0 + 0.5, v1 + 0.5) / reflection size` (0x23c-0x264), at
    //   half resolution the texel's 2 x 2 pixels, and stores the colour at each of them whose
    //   word is set without its bit 2: at `(2 * v0 + i, 2 * v1 + j)`.
    // CS_TemporalResolve2_Opaque_FrameStatistics (71883e40620a567a, above) loads both: the hit
    // distance and vector at a pixel's texel, `pixel / s46` (its 0x55c), and a texel's colour
    // at `texel * s46 + the texel's sample offset` (its 0x2dc-0x390), which at half resolution
    // is the pixel of the texel's four that was traced. (That the resolve's two are the
    // filter's two is read from what the chain's programs store and load, not from the title's
    // tables of views, which no shader holds: before the resolve, the filters alone store a
    // colour by the screen's pixels; every other store of the opaque reflections' programs is
    // by texels.)
    //
    // At full resolution `s46` is 1, a texel is a pixel, and the resolve loads texel (x, y)'s
    // colour at (x, y), while these builds still store it at `(2 * x + i, 2 * y + j)`. The
    // resolve then takes, for pixel (x, y), the colour filtered for texel (x / 2, y / 2), or,
    // where nothing stored one this frame, what an earlier frame left there. The hit distance
    // and vector it takes are the pixel's own.
    //
    // The rule: `s90`, which neither build writes or reads, is `2 - s6`, 1 at half resolution
    // and 0 at full. It is made where a `s_waitcnt` was (0xcc: after `s6` is read from its
    // lane, 0x60, and before 1 is taken from it, 0xfc; SCC, which `s_sub_i32` sets, is next
    // written at 0xd4 with nothing reading it before; the first branch is at 0x144).
    //
    // At half resolution (`s90` = 1, `s6` = 1), all four stores run as in the title's code:
    // `(2 * v0 + i, 2 * v1 + j)` gated by each of the four `image_gather4_lz` channels.
    // At full resolution (`s90` = 0, `s6` = 2), running all four stores at `(v0, v1)` bleeds
    // filtered colour onto non-reflective pixels adjacent to reflective ones whenever any of
    // the three neighbour channels is set. To gate strictly on the thread's own pixel `(v0, v1)`:
    // - `s97, s98` (unused SGPRs, computed at 0x98..0xb4 in the pass-setup slack) hold
    //   `0.5 * inv_w, 0.5 * inv_h` (IEEE exponent - 1: `s58/s59 [s70/s71] - 0x00800000`) when
    //   `s6 == 2`, and `0` when `s6 == 1`.
    // - At 0x254 [0x260], `v_fma_f32 v2, inv_w, v7, s97` / `v_fma_f32 v3, inv_h, v8, s98`
    //   keeps `v7, v8` (`v0 + 0.5, v1 + 0.5`, live across the filter kernel) untouched while
    //   biasing the gather4 UV by `+0.5` texel at full resolution (`(v0 + 1.0) / W`). That puts
    //   the gather4 bilinear footprint dead center at `t = v0 + 0.5` (0.5 texel margin on every
    //   resolution, clamp-safe at `v0 = W - 1`), guaranteeing channel `w` (`v5`, Store 4) is
    //   unambiguously the thread's own pixel `(v0, v1)`. At half resolution `s97 = s98 = 0`,
    //   so the UV is bit-identical to the title's code.
    // - At 0x13ac [0x363c], the hit-vector `v15` calculation (originally interleaved with Store
    //   1's condition) completes first; then `s_cmp_eq_u32 s90, 0; s_cbranch_scc1 0x1488 [0x3718]`
    //   skips the three neighbour stores at full resolution and runs only Store 4 (whose coords
    //   `v << s90` at 0x14a4 [0x3734] write `(v0, v1)` when `s90 == 0` and `(2*v0, 2*v1)` when
    //   `s90 == 1`). At half resolution Stores 1..3 keep the title's original `1` shifts.
    //
    // Checked against the title's code (Wave 12C): s58/s59 [s68..s71] come from the
    // `s_buffer_load_dwordx4` at 0x3c, waited at 0x4c, on every pass (the pass loop re-enters
    // at 0x28); neither build reads or writes s96-s99; the original 0x254 [0x260] block is
    // `v_mul_f32 v2, s58, v7`, `v_mul_f32 v3, s59, v8`, `s_mov_b32 s3, 0`, two `s_waitcnt`s and
    // the gather (the waits mean nothing to the translation); Store 4 at 0x1488 [0x3718] makes
    // its own EXEC mask from the full EXEC, and after it only `image_store v[15:18]` at
    // `(v0, v1)` runs, so skipping Stores 1..3 leaves nothing unset (VCC and SCC are rewritten
    // before any read).
    //
    // 63381c3250b287fa: `s90`, gather4 UV FMA, full-res neighbour-store skip, and Store 4 shift.
    Code {
        len: 5504,
        fnv: 0x5760_82ff_a6c8_171c,
        from: 0xcc,
        to: 0xd0,
        every_host: true,
        words: &[
            0x81DA_0682, // cc s_sub_i32 s90, 2, s6 (s_waitcnt vmcnt(0))
        ],
    },
    Code {
        len: 5504,
        fnv: 0x5760_82ff_a6c8_171c,
        from: 0x254,
        to: 0x270,
        every_host: true,
        words: &[
            0xD54B_0002, // 254 v_fma_f32 v2, s58, v7, s97
            0x0186_0E3A,
            0xD54B_0003, // 25c v_fma_f32 v3, s59, v8, s98
            0x018A_103B,
            0xBE83_0380, // 264 s_mov_b32 s3, 0
            0xF11C_0208, // 268 image_gather4_lz v[2:5], v[2:3], s[8:15], s[0:3] dmask:0x2 dim:SQ_RSRC_IMG_2D
            0x0002_0202,
        ],
    },
    // Reorder `v15` before the full-res skip branch so `v15` is computed on both paths.
    Code {
        len: 5504,
        fnv: 0x5760_82ff_a6c8_171c,
        from: 0x13ac,
        to: 0x13bc,
        every_host: true,
        words: &[
            0x7D8A_0E80, // 13ac v_cmp_ne_u32 vcc, 0, v7
            0xD501_000A, // 13b0 v_cndmask_b32 v10, 1.0, -1.0, vcc
            0x01A9_E6F2,
            0x0E1E_1517, // 13b8 v_mul_legacy_f32 v15, v23, v10
        ],
    },
    // Skip neighbour stores 1..3 at full resolution (`s90 == 0`); at half resolution run Store 1
    // with the exact same `exec & (v2 != 0) & ((v2 & 4) == 0)` mask via VOPC32 `v_cmpx`.
    Code {
        len: 5504,
        fnv: 0x5760_82ff_a6c8_171c,
        from: 0x13bc,
        to: 0x13d4,
        every_host: true,
        words: &[
            0xBF06_805A, // 13bc s_cmp_eq_u32 s90, 0
            0xBF85_0031, // 13c0 s_cbranch_scc1 0x1488 (Store 4, own pixel v5)
            0x3610_0484, // 13c4 v_and_b32 v8, 4, v2
            0xBE80_047E, // 13c8 s_mov_b64 s[0:1], exec
            0x7DAA_0480, // 13cc v_cmpx_ne_u32 exec, 0, v2
            0x7DA4_1080, // 13d0 v_cmpx_eq_u32 exec, 0, v8
        ],
    },
    // Store 4 (own pixel `(0, 0)` from `v5`): `(v0 << s90, v1 << s90)`.
    Code {
        len: 5504,
        fnv: 0x5760_82ff_a6c8_171c,
        from: 0x14a4,
        to: 0x14ac,
        every_host: true,
        words: &[
            0x3406_025A, // 14a4 v_lshlrev_b32 v3, s90, v1 (1)
            0x3404_005A, // 14a8 v_lshlrev_b32 v2, s90, v0 (1)
        ],
    },
    // ff6fdf23ce0b9048: the same.
    Code {
        len: 14336,
        fnv: 0x0af3_8db4_05c5_9ec3,
        from: 0xcc,
        to: 0xd0,
        every_host: true,
        words: &[
            0x81DA_0682, // cc s_sub_i32 s90, 2, s6 (s_waitcnt vmcnt(0))
        ],
    },
    Code {
        len: 14336,
        fnv: 0x0af3_8db4_05c5_9ec3,
        from: 0x260,
        to: 0x27c,
        every_host: true,
        words: &[
            0xD54B_0002, // 260 v_fma_f32 v2, s70, v7, s97
            0x0186_0E46,
            0xD54B_0003, // 268 v_fma_f32 v3, s71, v8, s98
            0x018A_1047,
            0xBE83_0380, // 270 s_mov_b32 s3, 0
            0xF11C_0208, // 274 image_gather4_lz v[2:5], v[2:3], s[8:15], s[0:3] dmask:0x2 dim:SQ_RSRC_IMG_2D
            0x0002_0202,
        ],
    },
    Code {
        len: 14336,
        fnv: 0x0af3_8db4_05c5_9ec3,
        from: 0x363c,
        to: 0x364c,
        every_host: true,
        words: &[
            0x7D8A_1480, // 363c v_cmp_ne_u32 vcc, 0, v10
            0xD501_000A, // 3640 v_cndmask_b32 v10, 1.0, -1.0, vcc
            0x01A9_E6F2,
            0x0E1E_1513, // 3648 v_mul_legacy_f32 v15, v19, v10
        ],
    },
    Code {
        len: 14336,
        fnv: 0x0af3_8db4_05c5_9ec3,
        from: 0x364c,
        to: 0x3664,
        every_host: true,
        words: &[
            0xBF06_805A, // 364c s_cmp_eq_u32 s90, 0
            0xBF85_0031, // 3650 s_cbranch_scc1 0x3718 (Store 4, own pixel v5)
            0x3616_0484, // 3654 v_and_b32 v11, 4, v2
            0xBE80_047E, // 3658 s_mov_b64 s[0:1], exec
            0x7DAA_0480, // 365c v_cmpx_ne_u32 exec, 0, v2
            0x7DA4_1680, // 3660 v_cmpx_eq_u32 exec, 0, v11
        ],
    },
    Code {
        len: 14336,
        fnv: 0x0af3_8db4_05c5_9ec3,
        from: 0x3734,
        to: 0x373c,
        every_host: true,
        words: &[
            0x3406_025A, // 3734 v_lshlrev_b32 v3, s90, v1 (1)
            0x3404_005A, // 3738 v_lshlrev_b32 v2, s90, v0 (1)
        ],
    },
    // The same two filters: the tiles they are run for when the reflections are traced at the
    // screen's resolution. (Offsets as above: SpatialFilter_Std's, SpatialFilter's in brackets.)
    //
    // CS_Tiling_Generate_Opaque (2cc4c197ee29e291) lists the 16 x 16 tiles of the screen that
    // hold a pixel with reflections, in two forms: a tile's corner in pixels over two, counted
    // once a tile, and its corner in pixels, counted four times a tile. It makes them for the
    // passes that take every tile (its table +0x100 and +0x160, counted at +0x80 +64 and +0:
    // 0x4fc-0x6d0, the first only at half resolution, 0x520-0x52c) and, at either resolution,
    // for each of the tiles' two kinds (LDS[0], 0x474-0x488; 0x73c-0x858: the lists at +0x120
    // and +0x60, counted at +0x140 +0 and +32, and those at +0xa0 and +0xe0, counted at +64 and
    // +96). A pass that goes by tiles takes a tile's corner from its list as its texels' and
    // its group's number as `tile * s6 * s6 + the group in the tile` (here 0x64-0x124): the
    // first form fits it at half resolution, the second at full.
    //
    // The list and the count are the title's to give. At full resolution it gives every other
    // such pass of the reflections the second form, and these two the first, as at half. (A
    // diagnostics capture of a frame at `global_illumination_quality` high and of one at ultra,
    // 2656 x 1104, names each pass's views and the address of its dispatch's arguments. At
    // ultra the prepass, the budget, the ray bins and the resolve have the tiling's +0x160 list
    // and the count at +0x80 +0, the shader bins the count at +32, the alpha chain's passes
    // their tiling's likewise; SpatialFilter_Std and SpatialFilter have the lists at +0x120 and
    // +0x60 and the counts at +0x140 +0 and +32, at ultra as at high. No pass has the lists at
    // +0xa0 and +0xe0.) At full resolution a filter then runs a quarter of the groups its
    // tiles take, for the first quarter of its list, and a group filters 8 x 8 texels of the
    // 16 x 16 at half of its tile's place. A texel with reflections has its colour stored in
    // a frame that lists, in that quarter, a tile at twice the texel's place, and keeps an
    // earlier frame's in every other: no other program stores the colour of a pixel with
    // reflections (34fb51b8a0312e82, before the filters, stores that of a pixel without, its
    // 0x11ec-0x1750: by bit 2 of the word the filters gather). The texels of the screen's
    // right and lower halves are never filtered. On the screen: a reflection stays as it was
    // until something with reflections is at twice its place.
    //
    // The rule: a group is one tile at either resolution, as the title lists and counts them,
    // and at full resolution a thread filters four texels, one of each 8 x 8 of the tile, in
    // four passes of the program. Registers neither build names hold what a pass needs of the
    // one before: `s91` the pass; `s92` the group's number (`s10`, which the title's head
    // also uses as scratch, 0x9c, and the body loads over, 0x148); `s93` the passes,
    // `s6 * s6`; `s[94:95]` EXEC as the program is entered; `s96` the title's `s4` (`s5` is 0
    // from the head on, and the body loads over both).
    // - 0x0-0x18: the head's three moves (the title's 0x1c-0x24), then those registers. (The 28
    //   bytes before 0x1c were two `v_nop` of three words and an `s_inst_prefetch`.)
    // - 0x28-0x60, the title's, starts a pass: the constants, and `s6`.
    // - 0x64-0x6c: `s93`; the tile, `s9`, is the group's number. (The title's division of the
    //   number by `s6 * s6`, 0x64-0xbc, is gone; at half resolution its quotient was the number.)
    // - 0x70-0x94, jumped over on the way in and reached from the program's two ends (0x29c
    //   [0x2a8], where no pixel of the group's texels has reflections, and 0x14dc [0x376c]:
    //   each an `s_endpgm` in the title's code): the next pass, or the end. For a pass EXEC is
    //   the entry's again, `v0, v1` are the thread's place in its group again (`& 7`, with
    //   EXEC restored first: they hold the texel from 0x118 and 0x124, nothing else writes
    //   them, and a group's first texel is a multiple of 8 on both axes) and `s4, s5` are
    //   the head's.
    // - 0xf0-0xfc: the group in the tile, `s0`, is the pass, where the title had the
    //   division's remainder, and the tile's corner, `s3, s2`, is shifted left by `s6 - 1`
    //   (the title's `s6 - 1`, moved up from 0xfc): by 1 at full resolution, to texels.
    // At half resolution `s93` is 1 and the shift 0: one pass, the title's code. A pass reads
    // nothing an earlier one wrote but the registers above and the table's address, `s[64:65]`
    // [`s[76:77]`], which only the head writes: the title's code, one pass, reads no register
    // it has not written but its inputs (`s4`, `s5`, `s10`, `v0`, `v1`), and the two reads of
    // a lane's value for the wave (0x60, 0xd0) are of values every lane and every pass has
    // alike. With the list in the second form and its count the rule would be wrong: the
    // title gives these two programs that at neither setting.
    //
    // 63381c3250b287fa.
    Code {
        len: 5504,
        fnv: 0x5760_82ff_a6c8_171c,
        from: 0x0,
        to: 0x28,
        every_host: true,
        words: &[
            0xBEC0_0305, // 0 s_mov_b32 s64, s5 (the title's 0x1c)
            0xBE85_0380, // 4 s_mov_b32 s5, 0 (0x20)
            0xBEC1_0380, // 8 s_mov_b32 s65, 0 (0x24)
            0xBEE0_0304, // c s_mov_b32 s96, s4
            0xBEDE_047E, // 10 s_mov_b64 s[94:95], exec
            0xBEDC_030A, // 14 s_mov_b32 s92, s10: the group
            0xBEDB_0380, // 18 s_mov_b32 s91, 0: the pass
        ],
    },
    // The tile and the passes; then, jumped over, what follows a pass.
    Code {
        len: 5504,
        fnv: 0x5760_82ff_a6c8_171c,
        from: 0x64,
        to: 0x98,
        every_host: true,
        words: &[
            0x935D_0606, // 64 s_mul_i32 s93, s6, s6: the passes, 1 or 4
            0xBE89_035C, // 68 s_mov_b32 s9, s92: the tile is the group
            0xBF82_000A, // 6c s_branch 0x98
            0x815B_815B, // 70 s_add_i32 s91, s91, 1
            0xBF0A_5D5B, // 74 s_cmp_lt_u32 s91, s93
            0xBF84_0006, // 78 s_cbranch_scc0 0x94
            0xBEFE_045E, // 7c s_mov_b64 exec, s[94:95]
            0x3600_0087, // 80 v_and_b32 v0, 7, v0: the thread in its group again
            0x3602_0287, // 84 v_and_b32 v1, 7, v1
            0xBE84_0360, // 88 s_mov_b32 s4, s96
            0xBE85_0380, // 8c s_mov_b32 s5, 0
            0xBF82_FFE5, // 90 s_branch 0x28
            0xBF81_0000, // 94 s_endpgm
        ],
    },
    // Half-texel gather4 UV bias at full resolution (`s6 == 2`): 0.5 * inv_size, else 0.
    // Falls through to 0xc0 (`s_nop` padding at 0xb4..0xc0; SCC is dead at 0xc0).
    Code {
        len: 5504,
        fnv: 0x5760_82ff_a6c8_171c,
        from: 0x98,
        to: 0xc0,
        every_host: true,
        words: &[
            0x81E1_FF3A, // 98 s_sub_i32 s97, s58, lit(0x00800000)
            0x0080_0000,
            0x81E2_FF3B, // a0 s_sub_i32 s98, s59, lit(0x00800000)
            0x0080_0000,
            0xBF06_8206, // a8 s_cmp_eq_u32 s6, 2
            0x8561_8061, // ac s_cselect_b32 s97, s97, 0
            0x8562_8062, // b0 s_cselect_b32 s98, s98, 0
        ],
    },
    // The group in the tile is the pass, and the tile's corner is in texels.
    Code {
        len: 5504,
        fnv: 0x5760_82ff_a6c8_171c,
        from: 0xf0,
        to: 0x100,
        every_host: true,
        words: &[
            0xBE80_035B, // f0 s_mov_b32 s0, s91
            0x8106_C106, // f4 s_add_i32 s6, s6, -1 (the title's 0xfc)
            0x8F03_0603, // f8 s_lshl_b32 s3, s3, s6: x
            0x8F02_0602, // fc s_lshl_b32 s2, s2, s6: y
        ],
    },
    // The program's two ends.
    Code {
        len: 5504,
        fnv: 0x5760_82ff_a6c8_171c,
        from: 0x29c,
        to: 0x2a0,
        every_host: true,
        words: &[
            0xBF82_FF74, // 29c s_branch 0x70 (s_endpgm)
        ],
    },
    Code {
        len: 5504,
        fnv: 0x5760_82ff_a6c8_171c,
        from: 0x14dc,
        to: 0x14e0,
        every_host: true,
        words: &[
            0xBF82_FAE4, // 14dc s_branch 0x70 (s_endpgm)
        ],
    },
    // ff6fdf23ce0b9048: the same, its table's address in `s[76:77]`.
    Code {
        len: 14336,
        fnv: 0x0af3_8db4_05c5_9ec3,
        from: 0x0,
        to: 0x28,
        every_host: true,
        words: &[
            0xBECC_0305, // 0 s_mov_b32 s76, s5 (the title's 0x1c)
            0xBE85_0380, // 4 s_mov_b32 s5, 0 (0x20)
            0xBECD_0380, // 8 s_mov_b32 s77, 0 (0x24)
            0xBEE0_0304, // c s_mov_b32 s96, s4
            0xBEDE_047E, // 10 s_mov_b64 s[94:95], exec
            0xBEDC_030A, // 14 s_mov_b32 s92, s10: the group
            0xBEDB_0380, // 18 s_mov_b32 s91, 0: the pass
        ],
    },
    // The tile and the passes; then, jumped over, what follows a pass.
    Code {
        len: 14336,
        fnv: 0x0af3_8db4_05c5_9ec3,
        from: 0x64,
        to: 0x98,
        every_host: true,
        words: &[
            0x935D_0606, // 64 s_mul_i32 s93, s6, s6: the passes, 1 or 4
            0xBE89_035C, // 68 s_mov_b32 s9, s92: the tile is the group
            0xBF82_000A, // 6c s_branch 0x98
            0x815B_815B, // 70 s_add_i32 s91, s91, 1
            0xBF0A_5D5B, // 74 s_cmp_lt_u32 s91, s93
            0xBF84_0006, // 78 s_cbranch_scc0 0x94
            0xBEFE_045E, // 7c s_mov_b64 exec, s[94:95]
            0x3600_0087, // 80 v_and_b32 v0, 7, v0: the thread in its group again
            0x3602_0287, // 84 v_and_b32 v1, 7, v1
            0xBE84_0360, // 88 s_mov_b32 s4, s96
            0xBE85_0380, // 8c s_mov_b32 s5, 0
            0xBF82_FFE5, // 90 s_branch 0x28
            0xBF81_0000, // 94 s_endpgm
        ],
    },
    // Half-texel gather4 UV bias at full resolution (`s6 == 2`): 0.5 * inv_size, else 0.
    // Falls through to 0xc0 (`s_nop` padding at 0xb4..0xc0; SCC is dead at 0xc0).
    Code {
        len: 14336,
        fnv: 0x0af3_8db4_05c5_9ec3,
        from: 0x98,
        to: 0xc0,
        every_host: true,
        words: &[
            0x81E1_FF46, // 98 s_sub_i32 s97, s70, lit(0x00800000)
            0x0080_0000,
            0x81E2_FF47, // a0 s_sub_i32 s98, s71, lit(0x00800000)
            0x0080_0000,
            0xBF06_8206, // a8 s_cmp_eq_u32 s6, 2
            0x8561_8061, // ac s_cselect_b32 s97, s97, 0
            0x8562_8062, // b0 s_cselect_b32 s98, s98, 0
        ],
    },
    // The group in the tile is the pass, and the tile's corner is in texels.
    Code {
        len: 14336,
        fnv: 0x0af3_8db4_05c5_9ec3,
        from: 0xf0,
        to: 0x100,
        every_host: true,
        words: &[
            0xBE80_035B, // f0 s_mov_b32 s0, s91
            0x8106_C106, // f4 s_add_i32 s6, s6, -1 (the title's 0xfc)
            0x8F03_0603, // f8 s_lshl_b32 s3, s3, s6: x
            0x8F02_0602, // fc s_lshl_b32 s2, s2, s6: y
        ],
    },
    // The program's two ends.
    Code {
        len: 14336,
        fnv: 0x0af3_8db4_05c5_9ec3,
        from: 0x2a8,
        to: 0x2ac,
        every_host: true,
        words: &[
            0xBF82_FF71, // 2a8 s_branch 0x70 (s_endpgm)
        ],
    },
    Code {
        len: 14336,
        fnv: 0x0af3_8db4_05c5_9ec3,
        from: 0x376c,
        to: 0x3770,
        every_host: true,
        words: &[
            0xBF82_F240, // 376c s_branch 0x70 (s_endpgm)
        ],
    },
    // CS_DefragHeap_ComputeRelocations: thread groups of 128, two console waves, LDS.
    //
    // What the program does, between its `s_barrier`s (LDS offsets in bytes):
    //   0x000-0x0b0  thread 0 zeroes LDS[0], [4], [8] and copies six constants to [12]..[32].
    //   0x0b4-0x5e4  the scan. Threads 0..63 (`v_cmpx_gt_u32 64, v0` at 0xcc: console wave 0)
    //                walk the heap's blocks up from the first (LDS[20]) and list the free ones
    //                of two units or more: tag word to LDS[0x2024 + 4n], footer offset to
    //                LDS[0x3024 + 4n], count in LDS[4]. Threads 64..127 (the other lanes, 0x34c:
    //                wave 1) walk down from the last block's footer (LDS[16]) and list the used
    //                ones: tag word to LDS[0x24 + 4n], header offset to LDS[0x1024 + 4n], count
    //                in LDS[0].
    //   0x5e8-0x618  thread 0 clamps both counts to the lists' capacity (LDS[12]).
    //   0x61c-0x8f4  every thread t takes the used blocks t, t + 128, ... and looks for room in
    //                the free blocks in list order, claiming it with `ds_cmpst_rtn_b32` on the
    //                free block's word (retried until it holds or the room is gone); a block
    //                that found room takes a slot of the output with `ds_add_rtn_u32` on LDS[8].
    //   0x8f8-0xa68  per thread: the lists' tags written back to the heap.
    //   0xa6c-       thread 0 writes (LDS[8], 1, 1), the number of moves, to a buffer of its
    //                own (by its shape the arguments of a later dispatch).
    //
    // What the two console waves of a group share through LDS. In the scan: nothing but the
    // constants thread 0 wrote before the first barrier. Wave 0 reads and writes LDS[4] and the
    // lists at 0x2024 and 0x3024 only; wave 1 LDS[0] and the lists at 0x24 and 0x1024 only.
    // After the barrier at 0x5e4 they share everything, and the code is written for that: the
    // counts and the lists are only read (0x624-0x6cc, 0x8cc, 0x900-0xa28) except the free
    // blocks' words, which change by compare-and-store alone (0x7a4), and LDS[8], by atomic
    // add alone (0x898). No lane relies on what another lane of its wave did an instruction
    // earlier, so from 0x5e4 on the program is right a lane at a time, as every multi-wave
    // program with LDS is translated; the order in which threads win a free block or an output
    // slot is as open on the console (its two waves race) as on the host.
    //
    // The scan is the part that needs a wave of 64, and no exchange between host waves can
    // give it one: the two console waves run different loops for different numbers of rounds,
    // so a group barrier inside either would wait for threads that never come. But the scan is
    // a serial walk that the console only spreads over a wave. Each round takes the next 64
    // blocks: lane i walks i blocks on from the round's first (0x15c-0x1d0, the loop that ends
    // for a lane when `s21 >= v0`) and holds block i, or -1 once the walk passes the heap's
    // end (0x154, 0x1c8); the lanes whose block qualifies (0x214-0x234) take the list slots
    // LDS[4] + `v_mbcnt` (0x24c-0x26c) and store while the slot is below the capacity
    // (0x274-0x288); lane 63 adds `s_bcnt1_i32_b64` of them to LDS[4] (0x2b4-0x2c4) and, if
    // it held a block, the list is not full and the heap not at its end, steps to block 64
    // (0x2d8-0x31c), which `v_readlane_b32 ..., 63` hands the next round as its first
    // (0x32c-0x348). So block n of the walk is lane n % 64 of round n / 64, its list slot is
    // the number of qualifying blocks before it, and the walk goes on, round by round, to the
    // heap's end or to the first round's end at which the count has reached the capacity
    // (blocks that qualify past the capacity are counted and not stored; the clamp at 0x5e8
    // takes the count back). Wave 1's scan (0x34c-0x5d8) is the same downwards with `v0 - 64`
    // for the lane, a signed compare against the first block (0x3f4, 0x468, 0x578) and "used"
    // (0x4b8) for the test.
    //
    // The replacement is that walk, done once by one lane for each console wave (thread 0
    // for wave 0, thread 64 for wave 1; all other threads skip it): the same blocks' tags
    // loaded (each once, where the console's lanes load it up to 64 times over) and no
    // other dword of the heap, the same words to the same LDS dwords, the same final counts.
    // It keeps the console's rounds (an inner loop of 64, an outer one), so no loop runs
    // more often than the console's, which matters where the translation cuts loops short
    // (`lower::LOOP_LIMIT`). It has no cross-lane instruction, and it is itself valid console
    // code with the same result. Registers: it writes v5..v12 and s2, s3, which the code after
    // 0x5dc sets before reading (the console's scan leaves v2, v5..v11, v14, v15 and
    // s2..s7, s14, s18..s25 behind as scratch too); it reads v0, v4, v24, v25 and the heap's
    // descriptor (s8..s11) and touches no other register.
    //
    // Checked outside the translator by interpreting both codes, the console's in waves of 64
    // and the replacement a lane at a time, on well-formed and on arbitrary heaps: LDS after
    // the scan and the heap dwords read are identical, and so are the program's final outputs
    // wherever the order of the atomics is fixed.
    // The program 02384a60fda6f2d0 (the first 16 hex digits of its container's BLAKE3).
    Code {
        len: 2880,
        fnv: 0xbb0a_7864_d480_5479,
        from: 0xcc,
        to: 0x5dc,
        every_host: false,
        words: DEFRAG_SCAN,
    },
    // The same program in another build, 22338086ea4c5364: 2880 bytes too, and outside
    // 0xcc..0x5dc its instruction words are those of 02384a60fda6f2d0 but for the payloads of the
    // two `v_nop`s at 0x0 and 0xc. Inside, the compiler ordered independent instructions
    // otherwise: the moves at 0x130/0x138, 0x208/0x20c and 0x3d4/0x3d8 swapped, the operands of
    // `s_and_b64` at 0x230 commuted. So what the replacement reads (v0, v4, v24, v25, s8..s11,
    // set before 0xcc) and what the code after 0x5dc reads of it are the same.
    Code {
        len: 2880,
        fnv: 0xd18d_1f34_9527_02ae,
        from: 0xcc,
        to: 0x5dc,
        every_host: false,
        words: DEFRAG_SCAN,
    },
    // CalcChunkOffsets (the tessellation's compute pass): the mesh dispatch record it writes.
    //
    // A mesh dispatch of the console has one dimension. Its indirect signature is a single
    // mesh argument of 12 bytes (the title's descriptor at 0x1424794E8), its direct call is
    // always (x, 1, 1) (`gctx_dispatch_mesh` 0x14555E640), and the console's mesh programs
    // read the group's x alone: a record means x groups whatever its second and third
    // dwords hold. On the host the same 12 bytes are the three counts of `DispatchMesh`, and
    // the dispatch runs x * y * z groups. The host reads the record itself, so the rule
    // "x groups" can be kept only where a record is written. Every writer of mesh records
    // stores (x, 1, 1) (the batch cull's InitArgs; the frame heap's defaults, the title's
    // constant at 0x14615D5E0) but this program: at 0x24c it stores v[4:7] = (the groups of
    // the three chunk sizes summed at 0x224, 0, 0, 0), the record
    // `pass_meshlet_tess_draw_groups_q` 0x14325B330 executes, which on the host is a dispatch
    // of x * 0 * 0 groups: every tessellated draw empty.
    //
    // The replacement stores (x, 1, 1, 0): the two moves of 0 into v5 and v6 at 0x1c4 and
    // 0x1c8 become moves of 1. Nothing reads v5 or v6 between them and the store at 0x24c
    // (the stores at 0x230-0x240 take v[14:17], v[0:3] and v[10:13]), and v7, the record's
    // fourth dword, stays 0. On the console the code is as valid and draws the same.
    // The program 792af18f4ca4c474 (the first 16 hex digits of its container's BLAKE3).
    Code {
        len: 768,
        fnv: 0x89a2_528d_b866_59d0,
        from: 0x1c4,
        to: 0x1cc,
        every_host: true,
        words: &[
            0x7E0A_0281, // 1c4 v_mov_b32 v5, 1
            0x7E0C_0281, // 1c8 v_mov_b32 v6, 1
        ],
    },
    // PS_PedTexturedCutOutTint_Zero, ten builds: the console's lowering of rasterizer-ordered
    // views (primitive-ordered pixel shading). Their stage word SPI_SHADER_PGM_RSRC2_PS (stage
    // data +0x128) has LOAD_COLLISION_WAVEID (bit 25) set, the only ten of the title's pixel
    // programs with it, so the hardware loads the collision wave id into s18, the register
    // after the user registers. The stretch (`POPS_NOTHING_TO_WAIT_FOR`, at 0x2d3c in the
    // builds of 12,544 bytes of code and at 0x2f94 in those of 13,120; the same words in all
    // ten) decodes it: bits 28-29 the packer, written to HW_REG_POPS_PACKER (+0x50); bits 0-9
    // the wave's own id; bits 16-25 the newest earlier wave that covers a pixel of this one;
    // bit 31 whether there is one. With bit 31 clear, s[0:1] = EXEC (+0x54) and the branch at
    // +0x80 skips the wait; else, unless the newest overlapped wave has already gone, the wave
    // sleeps at +0x84 and reads src_pops_exiting_wave_id (operand 239) until it has. Behind
    // the stretch the program reads and writes three UAVs at the pixel (the images of the
    // table at 0x1de0, 0x1e00, 0x1e60: loads with glc dlc, stores with glc) and sends
    // MSG_ORDERED_PS_DONE.
    //
    // The host has neither value, and the translator refuses both. The replacement decodes
    // the collision wave id 1 (wave 1, packer 0, nothing overlapping: bit 31 clear) and reads
    // 1 for the exiting wave. For a wave that has nothing to wait for, that is the title's own
    // path: s[0:1] = EXEC, the branch skips the wait. What differs is only in values nothing
    // reads behind the stretch: s1, s2, s4, s5, SCC and the packer's field (s[0:1], s[4:5] and
    // VCC are written right after it, s[2:3] before any read on either way on, the fall-through
    // and the branch to the end of the section). The exiting id is 1 and not 0 so that the
    // loop, if it were entered, would leave after one round (1 + !1 = 0xffffffff is above
    // s5 = 0 + !1); with 0 it would never leave.
    //
    // Every wave so runs the section at once, with no wait of its own: the ordering the
    // console's wait gives comes from the three UAVs declared rasterizer ordered
    // (`by_hash::ORDERED_VIEWS`), under which the host orders the accesses of overlapping
    // fragments at one pixel in primitive order.
    // The program 8c5ae9ea0f2158eb (the first 16 hex digits of its container's BLAKE3).
    Code {
        len: 12544,
        fnv: 0xc0b5_fee4_8189_eac6,
        from: 0x2d3c,
        to: 0x2dc8,
        every_host: true,
        words: POPS_NOTHING_TO_WAIT_FOR,
    },
    // The same, a76619e2dcb45652.
    Code {
        len: 12544,
        fnv: 0x0d3d_a701_c314_2bfc,
        from: 0x2d3c,
        to: 0x2dc8,
        every_host: true,
        words: POPS_NOTHING_TO_WAIT_FOR,
    },
    // The same, aafcf40b30b9df18.
    Code {
        len: 12544,
        fnv: 0x9dae_2159_b3ba_f2da,
        from: 0x2d3c,
        to: 0x2dc8,
        every_host: true,
        words: POPS_NOTHING_TO_WAIT_FOR,
    },
    // The same, c1dacd75698a5db8.
    Code {
        len: 12544,
        fnv: 0x360c_f888_fda3_ba53,
        from: 0x2d3c,
        to: 0x2dc8,
        every_host: true,
        words: POPS_NOTHING_TO_WAIT_FOR,
    },
    // The same, c94ff21793ffd81e.
    Code {
        len: 12544,
        fnv: 0xb9e3_5213_7512_6957,
        from: 0x2d3c,
        to: 0x2dc8,
        every_host: true,
        words: POPS_NOTHING_TO_WAIT_FOR,
    },
    // The same, f0296ce9fbe481cb.
    Code {
        len: 12544,
        fnv: 0x6e52_c079_642e_05b6,
        from: 0x2d3c,
        to: 0x2dc8,
        every_host: true,
        words: POPS_NOTHING_TO_WAIT_FOR,
    },
    // The same, 09cee52e3ebbdf51.
    Code {
        len: 13120,
        fnv: 0xafe8_a8de_c021_bf16,
        from: 0x2f94,
        to: 0x3020,
        every_host: true,
        words: POPS_NOTHING_TO_WAIT_FOR,
    },
    // The same, 1b1bee1ab00a82b5.
    Code {
        len: 13120,
        fnv: 0x666d_e27d_4f9d_bbb1,
        from: 0x2f94,
        to: 0x3020,
        every_host: true,
        words: POPS_NOTHING_TO_WAIT_FOR,
    },
    // The same, 5ac9e7769a54e90c.
    Code {
        len: 13120,
        fnv: 0x05f9_7ee1_33cf_94b3,
        from: 0x2f94,
        to: 0x3020,
        every_host: true,
        words: POPS_NOTHING_TO_WAIT_FOR,
    },
    // The same, bb3f113d13bd2788.
    Code {
        len: 13120,
        fnv: 0x3865_f318_9dcb_baa7,
        from: 0x2f94,
        to: 0x3020,
        every_host: true,
        words: POPS_NOTHING_TO_WAIT_FOR,
    },
    // PS_VoxelizeVisiblity: v56 is a park for scalars, lanes 0-4 (`v_writelane_b32` /
    // `v_readlane_b32`, and no other instruction names v56). The lane mask s[34:35] is parked
    // in lanes 3 and 4 at 0xa18/0xa38 and taken back at 0xe44/0xe4c; later, in the block
    // 0x2dac-0x31f0, which only the fall-through enters and leaves (no branch from outside
    // lands in 0x2dfc-0x3188 and none inside leaves it), s59 alone is parked in lane 3
    // (0x2df8) and taken back (0x3184). Where the two ways meet behind that block (0x3378),
    // the translator holds lane 3 as a mask on one edge and an opaque scalar on the other, and
    // refuses the program at 0x1020 ("an opaque lane mask"), though nothing reads lane 3 after
    // 0x3184 (the only later read of v56 is lane 0, at 0x3c6c, and no branch goes back to
    // 0xe44).
    //
    // The replacement parks s59 in lane 5, which no instruction of the program writes or
    // reads: the lane operand of the `v_writelane_b32` at 0x2df8 (its second word, 0x2dfc) and
    // of the `v_readlane_b32` at 0x3184 (0x3188). The write dominates the read and nothing
    // between writes lane 5, so s59 comes back the same, and lane 3 keeps the mask's low word,
    // which nothing reads either. On the console the code is as valid and does the same. The
    // stretch is every word from 0x2df8 to 0x3188 (whole instructions, from the
    // `v_writelane_b32` to the `v_readlane_b32`), the title's but those two.
    // The program 405bfb31f54125ae (the first 16 hex digits of its container's BLAKE3).
    Code {
        len: 17024,
        fnv: 0xa936_ffd2_ae90_59be,
        from: 0x2df8,
        to: 0x318c,
        every_host: true,
        words: &[
                0xD761_0038, // 2df8 v_writelane_b32 v56, s59 (the lane in the next word)
                0x0001_0A3B, // 2dfc the lane of v_writelane_b32 v56, s59 at 0x2df8: 5 (3 in the title's code)
                0xF408_1504, // 2e00 s_load_dwordx4 s[84:87], s[8:9], 0x000060
                0xFA00_0060, // 2e04
                0x812E_FF68, // 2e08 s_add_i32 s46, s104, lit(0x00000850)
                0x0000_0850, // 2e0c
                0xBE80_045E, // 2e10 s_mov_b64 s[0:1], s[94:95]
                0xBF8C_C07F, // 2e14 s_waitcnt lgkmcnt(0)
                0xF430_052A, // 2e18 s_buffer_load_dwordx16 s[20:35], s[84:87], s31
                0x3E00_0000, // 2e1c
                0xF430_0C2A, // 2e20 s_buffer_load_dwordx16 s[48:63], s[84:87], s92
                0xB800_0000, // 2e24
                0xBF8C_C07F, // 2e28 s_waitcnt lgkmcnt(0)
                0x7E10_0218, // 2e2c v_mov_b32 v8, s24
                0x0210_1014, // 2e30 v_cndmask_b32 v8, s20, v8, vcc
                0xD501_0008, // 2e34 v_cndmask_b32 v8, v8, s28, s[2:3]
                0x0008_3908, // 2e38
                0xD501_0008, // 2e3c v_cndmask_b32 v8, v8, s32, s[4:5]
                0x0010_4108, // 2e40
                0xD501_0008, // 2e44 v_cndmask_b32 v8, v8, s48, s[6:7]
                0x0018_6108, // 2e48
                0xF430_092A, // 2e4c s_buffer_load_dwordx16 s[36:51], s[84:87], s46
                0x5C00_0000, // 2e50
                0xD501_0008, // 2e54 v_cndmask_b32 v8, v8, s52, s[18:19]
                0x0048_6908, // 2e58
                0xD501_0008, // 2e5c v_cndmask_b32 v8, v8, s56, s[12:13]
                0x0030_7108, // 2e60
                0xD501_0008, // 2e64 v_cndmask_b32 v8, v8, s60, s[16:17]
                0x0040_7908, // 2e68
                0xF430_0D2A, // 2e6c s_buffer_load_dwordx16 s[52:67], s[84:87], s88
                0xB000_0000, // 2e70
                0xBF8C_C07F, // 2e74 s_waitcnt lgkmcnt(0)
                0xBEC2_047E, // 2e78 s_mov_b64 s[66:67], exec
                0x3412_1084, // 2e7c v_lshlrev_b32 v9, 4, v8
                0x7E10_0238, // 2e80 v_mov_b32 v8, s56
                0x0210_1034, // 2e84 v_cndmask_b32 v8, s52, v8, vcc
                0xD501_0008, // 2e88 v_cndmask_b32 v8, v8, s60, s[2:3]
                0x0008_7908, // 2e8c
                0xD501_0008, // 2e90 v_cndmask_b32 v8, v8, s64, s[4:5]
                0x0010_8108, // 2e94
                0xBEC0_047E, // 2e98 s_mov_b64 s[64:65], exec
                0xD501_0008, // 2e9c v_cndmask_b32 v8, v8, s36, s[6:7]
                0x0018_4908, // 2ea0
                0xD501_0008, // 2ea4 v_cndmask_b32 v8, v8, s40, s[18:19]
                0x0048_5108, // 2ea8
                0xD501_0008, // 2eac v_cndmask_b32 v8, v8, s44, s[12:13]
                0x0030_5908, // 2eb0
                0xD501_0008, // 2eb4 v_cndmask_b32 v8, v8, s48, s[16:17]
                0x0040_6108, // 2eb8
                0x341C_1085, // 2ebc v_lshlrev_b32 v14, 5, v8
                0x7E28_0509, // 2ec0 v_readfirstlane_b32 s20, v9
                0x7DA4_1214, // 2ec4 v_cmpx_eq_u32 exec, s20, v9
                0xBEC4_047E, // 2ec8 s_mov_b64 s[68:69], exec
                0xBEC6_047E, // 2ecc s_mov_b64 s[70:71], exec
                0x7E30_050E, // 2ed0 v_readfirstlane_b32 s24, v14
                0x7DA4_1C18, // 2ed4 v_cmpx_eq_u32 exec, s24, v14
                0xF408_0F07, // 2ed8 s_load_dwordx4 s[60:63], s[14:15], s20
                0x2800_0000, // 2edc
                0xF40C_0D31, // 2ee0 s_load_dwordx8 s[52:59], s[98:99], s24
                0x3000_0000, // 2ee4
                0xBF8C_C07F, // 2ee8 s_waitcnt lgkmcnt(0)
                0xBF80_0000, // 2eec s_nop 0x0000
                0xBF80_0000, // 2ef0 s_nop 0x0000
                0xF080_010A, // 2ef4 image_sample v8, [v28,v29], s[52:59], s[60:63] dim:SQ_RSRC_IMG_2D
                0x01ED_081C, // 2ef8
                0x0000_001D, // 2efc
                0xBEC6_3A46, // 2f00 s_andn2_wrexec_b64 s[70:71], s[70:71]
                0xBF89_FFF2, // 2f04 s_cbranch_execnz label_2ED0
                0xBEFE_0444, // 2f08 s_mov_b64 exec, s[68:69]
                0xBEC2_3A42, // 2f0c s_andn2_wrexec_b64 s[66:67], s[66:67]
                0xBF89_FFEB, // 2f10 s_cbranch_execnz label_2EC0
                0xBEFE_0440, // 2f14 s_mov_b64 exec, s[64:65]
                0xF430_112A, // 2f18 s_buffer_load_dwordx16 s[68:83], s[84:87], s88
                0xB000_0000, // 2f1c
                0x7E12_0219, // 2f20 v_mov_b32 v9, s25
                0xF430_0D2A, // 2f24 s_buffer_load_dwordx16 s[52:67], s[84:87], s92
                0xB800_0000, // 2f28
                0xBE98_047E, // 2f2c s_mov_b64 s[24:25], exec
                0x0212_1215, // 2f30 v_cndmask_b32 v9, s21, v9, vcc
                0xBE94_047E, // 2f34 s_mov_b64 s[20:21], exec
                0xD501_0009, // 2f38 v_cndmask_b32 v9, v9, s29, s[2:3]
                0x0008_3B09, // 2f3c
                0xD501_0009, // 2f40 v_cndmask_b32 v9, v9, s33, s[4:5]
                0x0010_4309, // 2f44
                0xBF8C_C07F, // 2f48 s_waitcnt lgkmcnt(0)
                0x7E1C_0249, // 2f4c v_mov_b32 v14, s73
                0xD501_0009, // 2f50 v_cndmask_b32 v9, v9, s53, s[6:7]
                0x0018_6B09, // 2f54
                0x021C_1C45, // 2f58 v_cndmask_b32 v14, s69, v14, vcc
                0xD501_0009, // 2f5c v_cndmask_b32 v9, v9, s57, s[18:19]
                0x0048_7309, // 2f60
                0xD501_000E, // 2f64 v_cndmask_b32 v14, v14, s77, s[2:3]
                0x0008_9B0E, // 2f68
                0xD501_0009, // 2f6c v_cndmask_b32 v9, v9, s61, s[12:13]
                0x0030_7B09, // 2f70
                0xD501_000E, // 2f74 v_cndmask_b32 v14, v14, s81, s[4:5]
                0x0010_A30E, // 2f78
                0xD501_0009, // 2f7c v_cndmask_b32 v9, v9, s65, s[16:17]
                0x0040_8309, // 2f80
                0xD501_000E, // 2f84 v_cndmask_b32 v14, v14, s37, s[6:7]
                0x0018_4B0E, // 2f88
                0xD501_000E, // 2f8c v_cndmask_b32 v14, v14, s41, s[18:19]
                0x0048_530E, // 2f90
                0xD501_000E, // 2f94 v_cndmask_b32 v14, v14, s45, s[12:13]
                0x0030_5B0E, // 2f98
                0xD501_000F, // 2f9c v_cndmask_b32 v15, v14, s49, s[16:17]
                0x0040_630E, // 2fa0
                0x341C_1284, // 2fa4 v_lshlrev_b32 v14, 4, v9
                0x341E_1E85, // 2fa8 v_lshlrev_b32 v15, 5, v15
                0xBF80_0000, // 2fac s_nop 0x0000
                0x7E38_050E, // 2fb0 v_readfirstlane_b32 s28, v14
                0x7DA4_1C1C, // 2fb4 v_cmpx_eq_u32 exec, s28, v14
                0xF408_0F07, // 2fb8 s_load_dwordx4 s[60:63], s[14:15], s28
                0x3800_0000, // 2fbc
                0xBE9C_047E, // 2fc0 s_mov_b64 s[28:29], exec
                0xBEA0_047E, // 2fc4 s_mov_b64 s[32:33], exec
                0x7E48_050F, // 2fc8 v_readfirstlane_b32 s36, v15
                0x7DA4_1E24, // 2fcc v_cmpx_eq_u32 exec, s36, v15
                0xF40C_0D31, // 2fd0 s_load_dwordx8 s[52:59], s[98:99], s36
                0x4800_0000, // 2fd4
                0xBF8C_C07F, // 2fd8 s_waitcnt lgkmcnt(0)
                0xBF80_0000, // 2fdc s_nop 0x0000
                0xBF80_0000, // 2fe0 s_nop 0x0000
                0xBF80_0000, // 2fe4 s_nop 0x0000
                0xF080_010A, // 2fe8 image_sample v9, [v26,v27], s[52:59], s[60:63] dim:SQ_RSRC_IMG_2D
                0x01ED_091A, // 2fec
                0x0000_001B, // 2ff0
                0xBEA0_3A20, // 2ff4 s_andn2_wrexec_b64 s[32:33], s[32:33]
                0xBF89_FFF3, // 2ff8 s_cbranch_execnz label_2FC8
                0xBF80_0000, // 2ffc s_nop 0x0000
                0xBEFE_041C, // 3000 s_mov_b64 exec, s[28:29]
                0xBE98_3A18, // 3004 s_andn2_wrexec_b64 s[24:25], s[24:25]
                0xBF89_FFE9, // 3008 s_cbranch_execnz label_2FB0
                0xBEFE_0414, // 300c s_mov_b64 exec, s[20:21]
                0xF430_112A, // 3010 s_buffer_load_dwordx16 s[68:83], s[84:87], s88
                0xB000_0000, // 3014
                0x7E1C_021A, // 3018 v_mov_b32 v14, s26
                0xF430_0D2A, // 301c s_buffer_load_dwordx16 s[52:67], s[84:87], s92
                0xB800_0000, // 3020
                0xBE94_047E, // 3024 s_mov_b64 s[20:21], exec
                0xBE98_047E, // 3028 s_mov_b64 s[24:25], exec
                0x021C_1C16, // 302c v_cndmask_b32 v14, s22, v14, vcc
                0xD501_000E, // 3030 v_cndmask_b32 v14, v14, s30, s[2:3]
                0x0008_3D0E, // 3034
                0xD501_000E, // 3038 v_cndmask_b32 v14, v14, s34, s[4:5]
                0x0010_450E, // 303c
                0xBF8C_C07F, // 3040 s_waitcnt lgkmcnt(0)
                0x7E1E_024A, // 3044 v_mov_b32 v15, s74
                0xD501_000E, // 3048 v_cndmask_b32 v14, v14, s54, s[6:7]
                0x0018_6D0E, // 304c
                0x021E_1E46, // 3050 v_cndmask_b32 v15, s70, v15, vcc
                0xD501_000E, // 3054 v_cndmask_b32 v14, v14, s58, s[18:19]
                0x0048_750E, // 3058
                0xD501_000F, // 305c v_cndmask_b32 v15, v15, s78, s[2:3]
                0x0008_9D0F, // 3060
                0xD501_000E, // 3064 v_cndmask_b32 v14, v14, s62, s[12:13]
                0x0030_7D0E, // 3068
                0xD501_000F, // 306c v_cndmask_b32 v15, v15, s82, s[4:5]
                0x0010_A50F, // 3070
                0xD501_000E, // 3074 v_cndmask_b32 v14, v14, s66, s[16:17]
                0x0040_850E, // 3078
                0xD501_000F, // 307c v_cndmask_b32 v15, v15, s38, s[6:7]
                0x0018_4D0F, // 3080
                0xD501_000F, // 3084 v_cndmask_b32 v15, v15, s42, s[18:19]
                0x0048_550F, // 3088
                0xD501_000F, // 308c v_cndmask_b32 v15, v15, s46, s[12:13]
                0x0030_5D0F, // 3090
                0xD501_0010, // 3094 v_cndmask_b32 v16, v15, s50, s[16:17]
                0x0040_650F, // 3098
                0x341E_1C84, // 309c v_lshlrev_b32 v15, 4, v14
                0x3420_2085, // 30a0 v_lshlrev_b32 v16, 5, v16
                0xBF80_0000, // 30a4 s_nop 0x0000
                0x7E2C_050F, // 30a8 v_readfirstlane_b32 s22, v15
                0x7DA4_1E16, // 30ac v_cmpx_eq_u32 exec, s22, v15
                0xF408_1707, // 30b0 s_load_dwordx4 s[92:95], s[14:15], s22
                0x2C00_0000, // 30b4
                0xBE9C_047E, // 30b8 s_mov_b64 s[28:29], exec
                0xBEA0_047E, // 30bc s_mov_b64 s[32:33], exec
                0x7E2C_0510, // 30c0 v_readfirstlane_b32 s22, v16
                0x7DA4_2016, // 30c4 v_cmpx_eq_u32 exec, s22, v16
                0xF40C_1531, // 30c8 s_load_dwordx8 s[84:91], s[98:99], s22
                0x2C00_0000, // 30cc
                0xBF8C_C07F, // 30d0 s_waitcnt lgkmcnt(0)
                0xBF80_0000, // 30d4 s_nop 0x0000
                0xBF80_0000, // 30d8 s_nop 0x0000
                0xBF80_0000, // 30dc s_nop 0x0000
                0xF080_0108, // 30e0 image_sample v14, v[12:13], s[84:91], s[92:95] dim:SQ_RSRC_IMG_2D
                0x02F5_0E0C, // 30e4
                0xBEA0_3A20, // 30e8 s_andn2_wrexec_b64 s[32:33], s[32:33]
                0xBF89_FFF4, // 30ec s_cbranch_execnz label_30C0
                0xBEFE_041C, // 30f0 s_mov_b64 exec, s[28:29]
                0xBE98_3A18, // 30f4 s_andn2_wrexec_b64 s[24:25], s[24:25]
                0xBF89_FFEB, // 30f8 s_cbranch_execnz label_30A8
                0xBEFE_0414, // 30fc s_mov_b64 exec, s[20:21]
                0x7E18_021B, // 3100 v_mov_b32 v12, s27
                0x7E1A_024B, // 3104 v_mov_b32 v13, s75
                0xBEDE_0400, // 3108 s_mov_b64 s[94:95], s[0:1]
                0x0218_1817, // 310c v_cndmask_b32 v12, s23, v12, vcc
                0x021A_1A47, // 3110 v_cndmask_b32 v13, s71, v13, vcc
                0xD501_000C, // 3114 v_cndmask_b32 v12, v12, s31, s[2:3]
                0x0008_3F0C, // 3118
                0xD501_000D, // 311c v_cndmask_b32 v13, v13, s79, s[2:3]
                0x0008_9F0D, // 3120
                0xBE82_047E, // 3124 s_mov_b64 s[2:3], exec
                0xD501_000C, // 3128 v_cndmask_b32 v12, v12, s35, s[4:5]
                0x0010_470C, // 312c
                0xD501_000D, // 3130 v_cndmask_b32 v13, v13, s83, s[4:5]
                0x0010_A70D, // 3134
                0xD501_000C, // 3138 v_cndmask_b32 v12, v12, s55, s[6:7]
                0x0018_6F0C, // 313c
                0xD501_000D, // 3140 v_cndmask_b32 v13, v13, s39, s[6:7]
                0x0018_4F0D, // 3144
                0xD501_000C, // 3148 v_cndmask_b32 v12, v12, s59, s[18:19]
                0x0048_770C, // 314c
                0xD501_000D, // 3150 v_cndmask_b32 v13, v13, s43, s[18:19]
                0x0048_570D, // 3154
                0xD501_000C, // 3158 v_cndmask_b32 v12, v12, s63, s[12:13]
                0x0030_7F0C, // 315c
                0xD501_000D, // 3160 v_cndmask_b32 v13, v13, s47, s[12:13]
                0x0030_5F0D, // 3164
                0xBE8C_047E, // 3168 s_mov_b64 s[12:13], exec
                0xD501_000C, // 316c v_cndmask_b32 v12, v12, s67, s[16:17]
                0x0040_870C, // 3170
                0xD501_000F, // 3174 v_cndmask_b32 v15, v13, s51, s[16:17]
                0x0040_670D, // 3178
                0x341A_1884, // 317c v_lshlrev_b32 v13, 4, v12
                0x341E_1E85, // 3180 v_lshlrev_b32 v15, 5, v15
                0xD760_003B, // 3184 v_readlane_b32 s59, v56, 5 (3 in the title's code)
                0x0001_0B38, // 3188
        ],
    },
    // CS_TV_Tiled (transmission volumetrics for water): thread groups of 8x8, one console
    // wave; v0, v1 the thread's x and y in the tile. The lanes taken out of EXEC on the way in
    // (outside the image at 0x94; the dry pixels at 0x128, by the test of the two gathers at
    // 0x118 with s6, which store nothing; and at 0x1f0 the lanes whose four texels picked at
    // 0x130-0x148 are all zero, which have stored their defaults at 0x1d4-0x1e4) are never put
    // back but for the wave sums of 0x570-0x6f0, which touch no LDS; each of those
    // `s_cbranch_execz` goes to the `s_endpgm` at 0x3834. So
    // from 0x1f0 (`s_andn2_b64 exec`) EXEC holds the tile's water lanes, or a part of them, at
    // every LDS access below. The tile's shared words: at 0x21c-0x238 thread 0 alone
    // (`v_or_b32 v19, v1, v0`, `v_cmpx_eq_u32 exec, 0, v19` at 0x224, EXEC put back from
    // s[10:11] at 0x238) writes LDS[0] = 0 and LDS[4] = -1 (`ds_write2_b32` at 0x230): the
    // identities of the `ds_max_u32` into LDS[0] at 0x440 and the `ds_min_u32` into LDS[4] at
    // 0x408, whose values are the f16 of a depth over the lane's y and x bytes (0x39c,
    // 0x3ec-0x3fc, 0x434-0x43c). The `ds_read2_b32` at 0x4c4 reads both words back, and
    // 0x4fc-0x530 pick the max lane and the min lane by those coordinate bytes. Nothing else
    // in the program touches LDS.
    //
    // When thread 0 of a tile is a dry pixel and other lanes are water, nothing writes the two
    // words: the min, the max and the two lanes picked from them come from whatever the memory
    // held, which on the host is undefined (a group's shared memory starts with no value). The
    // replacement is the `v_cmpx` at 0x224, so that every water lane writes the same two
    // constants to the same two dwords: the title's initial values in every tile that goes on
    // to use them, since EXEC at 0x408, 0x440 and 0x4c4 is a part of EXEC at 0x230. Nothing
    // between 0x224 and 0x238 reads EXEC but the store, v19 and v20 are written again at 0x24c
    // and 0x254 before any read, and the `v_cmpx` writes no other register. Where thread 0 is
    // water the words get the values they got before. On the console the code is as valid and
    // gives the same words.
    // The program 5dc3b25986622949 (the first 16 hex digits of its container's BLAKE3).
    Code {
        len: 14528,
        fnv: 0xdd96_a4a9_16a1_62b7,
        from: 0x224,
        to: 0x228,
        every_host: true,
        words: &[
            0xBF80_0000, // 224 s_nop 0 (v_cmpx_eq_u32 exec, 0, v19 in the title's code)
        ],
    },
    // TV_Tiled_LocalLights 6f225b641c5b0708: the same tile and the same words as
    // CS_TV_Tiled 5dc3b25986622949 above. EXEC holds the water lanes from 0x200
    // (`s_andn2_b64 exec`; the lanes taken out on the way in are put back only for the wave
    // sums of 0x580-0x700, which touch no LDS, and their `s_cbranch_execz` go to the
    // `s_endpgm` at 0x5794); thread 0 alone (`v_cmpx_eq_u32 exec, 0, v19` at 0x238, EXEC put
    // back at 0x24c) writes LDS[0] = 0 and LDS[4] = -1 (0x244); `ds_min_u32` at 0x41c,
    // `ds_max_u32` at 0x454, `ds_read2_b32` at 0x4e4, the lanes picked by the coordinate bytes
    // from 0x520. The replacement is the `v_cmpx` at 0x238, for the same reason; v19 and v20
    // are written again at 0x260 and 0x268.
    Code {
        len: 22592,
        fnv: 0x8ea4_3934_218a_8a8f,
        from: 0x238,
        to: 0x23c,
        every_host: true,
        words: &[
            0xBF80_0000, // 238 s_nop 0 (v_cmpx_eq_u32 exec, 0, v19 in the title's code)
        ],
    },
    // TV_Tiled_LocalLights 6f225b641c5b0708 again (a second stretch of the same code): the loop
    // over the light bits of one word, 0x3038-0x48bc, inside the loop over the words
    // 0x2f50-0x48c4 ([`WHOLE`]). On entry s0 is the word's bits in range (0x301c: the
    // exchanged first-lane read at 0x3018 ANDed with the wave OR at 0x2fe4), and the compiler
    // carries the bits still to visit through a VGPR: `v_mov_b32 v105, s0` (0x3030) or
    // `v_mov_b32 v105, s6` (0x3038, s6 = s89 ^ s88 from 0x48b4) and back with
    // `v_readfirstlane_b32 s88, v105` (0x3040). The loop ends when one bit is left
    // (`s_cmp_eq_u32 s88, s89`, 0x48b8; s89 = 1 << ff1(s88), 0x3048-0x3050), after at most 32
    // rounds. EXEC at 0x3030 and 0x3038 is the lanes of the region at 0x2ea4 (none taken out
    // until 0x3058; 0x48b0 puts back EXEC of 0x3044), never empty there, so the console's s88
    // is s0, then s6: scalars of the wave. On a host of 32-lane waves the read at 0x3040 stands
    // where not every lane runs and is the host wave's own first lane; a host wave with no lane
    // of the region (the other one has them, or the region's lanes skip at 0x3028 when s0 is 0
    // while the others go round) reads a thread whose v105 the v_movs never wrote. Its s88
    // then never changes, and unless that stale number has one bit set the loop goes to the
    // iteration limit and the wave leaves the program before its stores at 0x5774-0x578c.
    // The replacement moves the scalar itself: s_mov_b32 s88, s0 and s88, s6 in place of the
    // two v_movs, and no read at 0x3040. v105 is written again at 0x3054 under the same EXEC
    // before any other read (0x3058; 0x4880 on), so no lane's v105 changes for anything that
    // reads it. On the console the code gives the same s88.
    Code {
        len: 22592,
        fnv: 0x8ea4_3934_218a_8a8f,
        from: 0x3030,
        to: 0x3044,
        every_host: false,
        words: &[
            0xBED8_0300, // 3030 s_mov_b32 s88, s0 (v_mov_b32 v105, s0 in the title's code)
            0xBF82_0002, // 3034 s_branch 2 (to 0x3040, as in the title's code)
            0xBED8_0306, // 3038 s_mov_b32 s88, s6 (v_mov_b32 v105, s6)
            // 303c s_nop 0; 3040 s_nop 0 (v_readfirstlane_b32 s88, v105)
        ],
    },
    // CS_TransmissionVolumetrics 6871d6e4b3ac9a10, the transmission volumetrics for water
    // run over the whole half-size image (8x8 groups, one console wave, group ids x and y
    // from s7 and s8), where CS_TV_Tiled 5dc3b25986622949 runs over a tile list: the title
    // dispatches it directly at ceil(W/8) x ceil(H/8) of the half-size image (140x79 at a
    // render size of 2227x1252). Each lane gathers two depths at 0xc0
    // and 0xc8: table +0x160 (the water depth) and +0x100 (a 1x1 fallback texture in the
    // runs looked at). At 0x100 the lanes whose first gather is all zero branch to 0x108; of them those
    // whose second is all zero too store their defaults at 0x178-0x180 and leave, the rest
    // run the first copy of the body (0x194 to 0x587c); the other lanes, those with water,
    // run the second copy (from 0x5880, EXEC from `s_andn2_b64 exec, s[80:81]`). The two
    // copies are the same code. Each begins as CS_TV_Tiled's tile does: thread 0 alone
    // (`v_or_b32 v20, v1, v0`, `v_cmpx_eq_u32 exec, 0, v20`, EXEC put back from s[14:15]
    // after the store) writes LDS[0] = 0 and LDS[4] = -1 (`ds_write2_b32`, 0x1cc and
    // 0x58c4), the identities of the `ds_min_u32` into LDS[4] (0x3c0, 0x5ac0) and the
    // `ds_max_u32` into LDS[0] (0x414, 0x5b18), and the `ds_read2_b32` (0x4b4, 0x5ba8)
    // reads both back to pick the group's min and max lanes. Nothing else touches LDS.
    //
    // A group whose thread 0 is a dry pixel and whose other lanes are water runs the second
    // copy with nothing having written the two words: the min, the max and the lanes picked
    // come from undefined memory, and the group's texels of the transmission data are
    // wrong (CS_Transmission cad2edef5ecea3ba then finds no weight at its taps and writes
    // black 16x16 blocks of render pixels along the waterline). The replacement is each
    // `v_cmpx`, as for CS_TV_Tiled: every lane of the copy writes the same two constants
    // to the same two dwords before its `ds_min`/`ds_max`, since EXEC at those is a part of
    // EXEC at the store. The first copy has no lanes where the second gather reads a zero
    // texture, so no group runs both copies and inherits words from the other; where thread
    // 0 runs the copy the words are those it wrote before. v19 and v20 are written again
    // before any read (0x1d8 and 0x1e0; 0x5934 and 0x5a88), the `v_cmpx` writes no other
    // register, and nothing between it and the EXEC restore reads EXEC but the store.
    Code {
        len: 44800,
        fnv: 0x19f9_5310_bb6c_3a94,
        from: 0x1c0,
        to: 0x1c4,
        every_host: true,
        words: &[
            0xBF80_0000, // 1c0 s_nop 0 (v_cmpx_eq_u32 exec, 0, v20 in the title's code)
        ],
    },
    // CS_TransmissionVolumetrics 6871d6e4b3ac9a10 again: the second copy's thread 0 store.
    Code {
        len: 44800,
        fnv: 0x19f9_5310_bb6c_3a94,
        from: 0x58b8,
        to: 0x58bc,
        every_host: true,
        words: &[
            0xBF80_0000, // 58b8 s_nop 0 (v_cmpx_eq_u32 exec, 0, v20 in the title's code)
        ],
    },
    // CS_TransmissionVolumetrics_VolumePortalsOnly a10179ab7eda0dc3: the same program with
    // the same two copies and the same words (first copy `v_cmpx_eq_u32 exec, 0, v19` at
    // 0x1c0 before the `ds_write2_b32` at 0x1cc, v19 and v20 written again at 0x1e0 and
    // 0x1e8; second copy from 0x5714, the `v_cmpx` at 0x5728 before the store at 0x5734, v19
    // and v20 written again at 0x5748 and 0x57b8). The replacement is each `v_cmpx`, for the
    // same reason.
    Code {
        len: 44032,
        fnv: 0x3167_8bb5_96b1_579e,
        from: 0x1c0,
        to: 0x1c4,
        every_host: true,
        words: &[
            0xBF80_0000, // 1c0 s_nop 0 (v_cmpx_eq_u32 exec, 0, v19 in the title's code)
        ],
    },
    Code {
        len: 44032,
        fnv: 0x3167_8bb5_96b1_579e,
        from: 0x5728,
        to: 0x572c,
        every_host: true,
        words: &[
            0xBF80_0000, // 5728 s_nop 0 (v_cmpx_eq_u32 exec, 0, v19 in the title's code)
        ],
    },
    // VS_WaterResolveTiled_Variant 24abbd85477b8da6, the vertex program of the four water surface
    // draws (PS_ResolveDeferred_0..3): six vertices for each 128x128 block of the screen, the
    // block the vertex number / 6, two triangles that cover it. The corner comes from bits 1
    // and 0 of the vertex number, after `v_cndmask_b32 v0, v0, v7, vcc` at 0x1d8 adds 2 to it
    // (v7 = v0 + 2 at 0x1a4) for the vertices whose place in the block, v3 = v0 - 6 * block at
    // 0x1c8, is above 2 (`v_cmp_lt_u32 vcc, 2, v3` at 0x1cc): places 0..5 take the corners of
    // vertex numbers 0, 1, 2, 5, 6, 7 of the block's start, and the two triangles cover the
    // block. The translation rebuilds vcc at 0x1cc from the mask tests whose results vcc held
    // before (a chain of i1 selects over the block masks' bits and the user data flags, which
    // reduces to the compare wherever a lane reaches it), and the host runs it as if the compare
    // were false: in PIX's vertex outputs of a capture (frame at 2304x1296, the first of the four
    // draws, 1188 vertices) places 3..5 take the corners of numbers 3, 4, 5, the second triangle
    // of each block crosses the first, and half-blocks along a diagonal are never covered: the
    // water's stencil and colour have diamond and rectangle holes there.
    //
    // The replacement computes the same number without vcc: v3 = ((place + 1) >> 1) & 2 (2 for
    // places 3, 4, 5, 0 for 0, 1, 2) added to v0, with 6 * block as one `v_mul_u32_u24` (the
    // block is below 2^24) in place of the shift and `v_lshl_add_u32`, so that the stretch keeps
    // its length. The other instructions are the title's, in its order but the block product
    // before the second `v_rcp_f32` that reuses v4. vcc and v7 are read nowhere after 0x1d8, and
    // v3 and v4 are written again before any other read (0x1dc and 0x1d0).
    Code {
        len: 704,
        fnv: 0x38bf_6bf8_a176_2414,
        from: 0x1a4,
        to: 0x1dc,
        every_host: true,
        words: &[
            0x7E0A_540F, // 1a4 v_rcp_f32 v5, s15 (the title's at 0x1a8)
            0x7E02_0D01, // 1a8 v_cvt_f32_u32 v1, v1 (0x1ac)
            0x7E04_0D02, // 1ac v_cvt_f32_u32 v2, v2 (0x1b0)
            0x2C06_0682, // 1b0 v_lshrrev_b32 v3, 2, v3 (0x1b4): the block
            0x1608_0686, // 1b4 v_mul_u32_u24 v4, 6, v3 (0x1b8 and 0x1bc: 6 * block)
            0x4C06_0900, // 1b8 v_sub_nc_u32 v3, v0, v4 (0x1c8: the place in the block)
            0x7E08_540E, // 1bc v_rcp_f32 v4, s14 (0x1c4)
            0x4A06_0681, // 1c0 v_add_nc_u32 v3, 1, v3
            0x2C06_0681, // 1c4 v_lshrrev_b32 v3, 1, v3
            0x3606_0682, // 1c8 v_and_b32 v3, 2, v3
            0x4A00_0700, // 1cc v_add_nc_u32 v0, v0, v3 (0x1d8, without vcc and v7)
            0x0E08_08FF, // 1d0 v_mul_legacy_f32 v4, lit(0x43800000), v4 (0x1d0)
            0x4380_0000, // 1d4
            // 1d8 s_nop 0
        ],
    },
    // TV_GenerateTiles (#1aa247ed3653b616), the water's tile lists: dark blocks on the water.
    // Each of its two tile-list allocations (`buffer_atomic_add` of the counter buffer's
    // dwords 0 and 8) elects one lane (`v_cmpx_eq_i32 exec, s14, v6` with s14 the first lane of
    // EXEC), adds the lane count (`s_bcnt1_i32_b64`) and hands each lane base + its rank
    // (`v_readfirstlane_b32` and `v_mbcnt`). On a host of 32-lane waves the lanes of one console
    // wave reach the allocation on different loop passes: a part without the elected lane takes
    // slots another part reserved, so tiles are overwritten and lose their light. Here every
    // lane takes its own slot: no election, an add of 1, and the atomic's own result as its
    // slot (base 0, rank the result). The rest is the title's code; the stretches keep their
    // lengths (an 8-byte `v_mbcnt` becomes `v_mov_b32` and `s_nop`), so no branch moves.
    Code {
        len: 2112,
        fnv: 0x377a_8d97_4fb8_631f,
        from: 0x6c8,
        to: 0x700,
        every_host: false,
        words: &[
            0xBF80_0000, // 6c8 s_nop 0 (v_cmpx_eq_i32 exec, s14, v6: the election)
            0xBF88_0005, // 6cc s_cbranch_execz
            0xBE82_0381, // 6d0 s_mov_b32 s2, 1 (s_bcnt1_i32_b64 s2, s[2:3])
            0x7E0A_0202, // 6d4 v_mov_b32 v5, s2
            0xBF80_0000, // 6d8 s_nop 0
            0xE0C8_4000, // 6dc buffer_atomic_add v5, off, s[36:39], 0 glc (dword 0)
            0x8009_0500, // 6e0
            0xBEFE_040C, // 6e4 s_mov_b64 exec, s[12:13]
            0x7E0C_0280, // 6e8 v_mov_b32 v6, 0 (v_mbcnt_lo_u32_b32 v6, exec_lo, 0)
            0xBF80_0000, // 6ec s_nop 0
            0xBF8C_3F70, // 6f0 s_waitcnt vmcnt(0)
            0xBE82_0380, // 6f4 s_mov_b32 s2, 0 (v_readfirstlane_b32 s2, v5)
            0x7E0A_0305, // 6f8 v_mov_b32 v5, v5 (v_mbcnt_hi_u32_b32 v5, exec_hi, v6)
            // 6fc s_nop 0; 700 v_add_nc_u32 v5, s2, v5: the lane's own slot
        ],
    },
    // TV_GenerateTiles' second allocation (dword 8): see the first.
    Code {
        len: 2112,
        fnv: 0x377a_8d97_4fb8_631f,
        from: 0x72c,
        to: 0x76c,
        every_host: false,
        words: &[
            0xBF80_0000, // 72c s_nop 0 (v_cmpx_eq_i32 exec, s14, v6: the election)
            0xBF88_0005, // 730 s_cbranch_execz
            0xBE82_0381, // 734 s_mov_b32 s2, 1 (s_bcnt1_i32_b64 s2, s[2:3])
            0x7E0A_0202, // 738 v_mov_b32 v5, s2
            0xBF80_0000, // 73c s_nop 0
            0xE0C8_4020, // 740 buffer_atomic_add v5, off, s[36:39], 0 offset:32 glc (dword 8)
            0x8009_0500, // 744
            0xBEFE_040C, // 748 s_mov_b64 exec, s[12:13]
            0xF420_008E, // 74c s_buffer_load_dword s2, s[28:31], 0xbc
            0xFA00_00BC, // 750
            0x7E0C_0280, // 754 v_mov_b32 v6, 0 (v_mbcnt_lo_u32_b32 v6, exec_lo, 0)
            0xBF80_0000, // 758 s_nop 0
            0xBF8C_3F70, // 75c s_waitcnt vmcnt(0)
            0xBE83_0380, // 760 s_mov_b32 s3, 0 (v_readfirstlane_b32 s3, v5)
            0x7E0A_0305, // 764 v_mov_b32 v5, v5 (v_mbcnt_hi_u32_b32 v5, exec_hi, v6)
            // 768 s_nop 0; 76c v_add_nc_u32 v5, s3, v5: the lane's own slot
        ],
    },
    // The shadow-mask atlas of the ray-traced local shadows' constant-cost path (issue #2806):
    // 8x8 tiles of bytes that the tiled lighting (TL_PS_*, e.g. 1cd9bc634417a981) reads as a
    // plain visibility, byte / 255 (or two 4-bit ones), and that the passes of that path write
    // as `min(class, 3) << 6 | round(63 sqrt(v))` and read back the same way. A fully shadowed
    // pixel (class 3, value 0: 0xC0) is then lit at 192/255, so in tiles with an atlas block the
    // shadow is lost and only the tiles whose table entry is 0 stay dark: the 16x16 screen-pixel
    // blocks around local lights at `rt_local_shadows` medium and above. Here every writer
    // stores the visibility itself, from 0 to 255 and without the square root, and every reader
    // takes it: the seven replacements of the path (shaders/replace: 96ccb14ef981fd85,
    // 0e64f14fae060d04, 002e93a6cc2aa355, 07c93bfb77fecebb, dbdbf36298727135, b1eb5db361c10621,
    // c07823591d4c66c0; what they do with the class is in shadow_atlas.hlsli there) and the two
    // translated programs below. Found by the instructions the layout is made of, in every
    // compute program the title built in a run at that setting: the store
    // `v_fma_f32 x, 63.0, sqrt, 0.5` / `v_min_u32 c, 3, k` / `v_lshl_or_b32 d, c, 6, x` (those
    // eight programs and no other) and the read `v_and_b32 v, 63, b` / `v_bfe_u32 b, b, 6, 2`
    // (the seven replaced ones). Two translated programs also store `round(63 sqrt(v))` alone,
    // class 0 (below): e6ac855a4cddb16d beside its encoded store, and eb9a057a81d18c42 only.
    // Every `v_fma_f32 x, 63.0, y, 0.5` of a `v_sqrt_f32` result among those programs is in one
    // of these nine.
    //
    // eb9a057a81d18c42, CS_TraceShadowRays_ScreenSpaceOnlyFullRes: it binds the atlas at table 1
    // +0x160 and its twin at +0x140 (`s_load_dwordx8` at 0x63f0 and 0x6344) and stores into both,
    // at 0x6404 and 0x6410, `v[5:8]`: v5 = `v_cvt_u32_f32` of `v_fma_f32 v5, 63.0, sqrt, 0.5`
    // (0x60d0-0x60ec), copied to v6..v8 (0x63b8-0x63d0) and not written in between. v5 is within
    // 0..1 before the root.
    Code {
        len: 29632,
        fnv: 0x40c3_10aa_bce1_82f4,
        from: 0x60d0,
        to: 0x60d4,
        every_host: true,
        words: &[
            0xBF80_0000, // 60d0 s_nop 0 (v_sqrt_f32 v5, v5)
        ],
    },
    Code {
        len: 29632,
        fnv: 0x40c3_10aa_bce1_82f4,
        from: 0x60e0,
        to: 0x60ec,
        every_host: true,
        words: &[
            0xD54B_0005, // 60e0 v_fma_f32 v5, 255.0, v5, 0.5 (63.0)
            0x03C2_0AFF,
            0x437F_0000,
        ],
    },
    // e6ac855a4cddb16d, CS_TraceShadowRays_ScreenSpaceOnlyCheckerboard (it reads the atlas
    // nowhere). It stores two values into the atlas and its twin (table 1 +0x160 and +0x140, at
    // 0x70a8-0x70c4), one for each pixel of a checkerboard pair, chosen by `v_cndmask_b32` at
    // 0x7078 and 0x7084: the lane's own, v5 = `v_cvt_u32_f32` of `v_fma_f32 v9, 63.0, sqrt, 0.5`
    // (0x6ccc-0x6cec); and the other pixel's, v6 at 0x704c, either a neighbour's v5 (`quad_perm`
    // copies at 0x6f5c, 0x6f64, 0x6f9c) or the root of v7 (0x6f50-0x6f84) below a class, which is
    // left out (0x6f94). Both are within 0..1 before the root. (v7, the class, is written again
    // at 0x6f9c before anything else reads it.)
    Code {
        len: 32896,
        fnv: 0x342a_9848_c7dc_1377,
        from: 0x6ccc,
        to: 0x6cd0,
        every_host: true,
        words: &[
            0xBF80_0000, // 6ccc s_nop 0 (v_sqrt_f32 v9, v9)
        ],
    },
    Code {
        len: 32896,
        fnv: 0x342a_9848_c7dc_1377,
        from: 0x6ce0,
        to: 0x6cec,
        every_host: true,
        words: &[
            0xD54B_0009, // 6ce0 v_fma_f32 v9, 255.0, v9, 0.5 (63.0)
            0x03C2_12FF,
            0x437F_0000,
        ],
    },
    Code {
        len: 32896,
        fnv: 0x342a_9848_c7dc_1377,
        from: 0x6f50,
        to: 0x6f54,
        every_host: true,
        words: &[
            0x7E0C_0307, // 6f50 v_mov_b32 v6, v7 (v_sqrt_f32 v6, v7)
        ],
    },
    Code {
        len: 32896,
        fnv: 0x342a_9848_c7dc_1377,
        from: 0x6f74,
        to: 0x6f80,
        every_host: true,
        words: &[
            0xD54B_0006, // 6f74 v_fma_f32 v6, 255.0, v6, 0.5 (63.0)
            0x03C2_0CFF,
            0x437F_0000,
        ],
    },
    Code {
        len: 32896,
        fnv: 0x342a_9848_c7dc_1377,
        from: 0x6f94,
        to: 0x6f9c,
        every_host: true,
        words: &[
            0xBF80_0000, // 6f94 s_nop 0 (v_lshl_or_b32 v6, v7, 6, v6)
        ],
    },
    // 2620618869072a85, CS_RTConstantCostShadowsTileClassificationNormalCones: which lights of a
    // 16x16-pixel tile are traced, and with how many rays. It has room for the weights of 16
    // lights with a shadow (the halves of v23..v30) and leaves out the others (0x255c). Nothing
    // then writes their entries of the shadow mask's table, which stay at the clear's
    // 0xffff_ffff; the lighting (48e74d16cbfa45e3 at 0x1c54) takes that for a block of the atlas,
    // outside the texture, and reads 0: dark boxes where a night road has many headlights. The
    // lights past the sixteenth are now traced as the dimmest are, one ray in eight pixels. Found
    // and first done by Fidelity (808squigg, GPL-3.0-or-later), there in the translator.
    //
    // v38 counts the lights and is read nowhere else than at 0x255c, 0x25cc..0x26c4 and 0x26cc.
    // The light's weight v42 is picked from the halves by fifteen compares and moves; done as
    // seven and a shift, there is room to give the lights past the count what follows from:
    // - v42 = 65504, so v43 = v42 * v32 (0.75 or 2) is over the least light (0x275c), and not
    //   below 0, the mark of a light that gets all rays (0x26e0);
    // - v44 = v43 * v44 = 0.02 or 0.05 of the tile's light, so the fewest rays (0x2714..0x2734)
    //   and no mark of a light that matters (0x2764).
    // The least share (0x2754, from the constants) is left out for them by the s_andn2_b64, in
    // the place of the title's s_nop at 0x271c. Between 0x25cc and 0x2788 nothing is branched
    // into, v45 and v46 are written (0x26f0, 0x26f4) before the title reads them, and s[8:9] is
    // written at 0x2770 before it does.
    Code {
        len: 12544,
        fnv: 0xb65c_23c4_01d0_60aa,
        from: 0x255c,
        to: 0x2564,
        every_host: true,
        words: &[
            0xBE82_04C1, // 255c s_mov_b64 s[2:3], -1 (v_cmp_gt_i32 s[2:3], 16, v38)
        ],
    },
    Code {
        len: 12544,
        fnv: 0xb65c_23c4_01d0_60aa,
        from: 0x25cc,
        to: 0x26d8,
        every_host: true,
        words: &[
            0x2C54_4C81, // 25cc v_lshrrev_b32 v42, 1, v38: which two halves
            0x3456_4C84, // 25d0 v_lshlrev_b32 v43, 4, v38: 16 more for the upper one (the low five bits count)
            0x7E5A_0317, // 25d4 v_mov_b32 v45, v23
            0xD4C2_0000, // 25d8 v_cmp_eq_u32 s[0:1], 1, v42
            0x0002_5481,
            0xD501_002D, // 25e0 v_cndmask_b32 v45, v45, v24, s[0:1]
            0x0002_312D,
            0xD4C2_0000, // 25e8 v_cmp_eq_u32 s[0:1], 2, v42
            0x0002_5482,
            0xD501_002D, // 25f0 v_cndmask_b32 v45, v45, v25, s[0:1]
            0x0002_332D,
            0xD4C2_0000, // 25f8 v_cmp_eq_u32 s[0:1], 3, v42
            0x0002_5483,
            0xD501_002D, // 2600 v_cndmask_b32 v45, v45, v26, s[0:1]
            0x0002_352D,
            0xD4C2_0000, // 2608 v_cmp_eq_u32 s[0:1], 4, v42
            0x0002_5484,
            0xD501_002D, // 2610 v_cndmask_b32 v45, v45, v27, s[0:1]
            0x0002_372D,
            0xD4C2_0000, // 2618 v_cmp_eq_u32 s[0:1], 5, v42
            0x0002_5485,
            0xD501_002D, // 2620 v_cndmask_b32 v45, v45, v28, s[0:1]
            0x0002_392D,
            0xD4C2_0000, // 2628 v_cmp_eq_u32 s[0:1], 6, v42
            0x0002_5486,
            0xD501_002D, // 2630 v_cndmask_b32 v45, v45, v29, s[0:1]
            0x0002_3B2D,
            0xD4C2_0000, // 2638 v_cmp_eq_u32 s[0:1], 7, v42
            0x0002_5487,
            0xD501_002D, // 2640 v_cndmask_b32 v45, v45, v30, s[0:1]
            0x0002_3D2D,
            0x2C54_5B2B, // 2648 v_lshrrev_b32 v42, v43, v45: the weight
            0xD483_0008, // 264c v_cmp_le_i32 s[8:9], 16, v38: past the count
            0x0002_4C90,
            0x4A4C_4C81, // 2654 v_add_nc_u32 v38, 1, v38 (the title's at 0x26cc)
            0xD501_002A, // 2658 v_cndmask_b32 v42, v42, 0x7bff, s[8:9]
            0x0021_FF2A,
            0x0000_7BFF,
            0xD501_002C, // 2664 v_cndmask_b32 v44, v44, 4e-7, s[8:9]
            0x0021_FF2C,
            0x34D6_BF95,
        ],
    },
    Code {
        len: 12544,
        fnv: 0xb65c_23c4_01d0_60aa,
        from: 0x271c,
        to: 0x275c,
        every_host: true,
        words: &[
            0xD404_0002, // 271c v_cmp_gt_f32 s[2:3], 0.25, v44 (the title's at 0x2720)
            0x0002_58FF,
            0x3E80_0D1B,
            0xD501_0029, // 2728 v_cndmask_b32 v41, 4, 8, s[2:3]
            0x0009_1084,
            0xD404_0002, // 2730 v_cmp_gt_f32 s[2:3], 0.5, v44
            0x0002_58FF,
            0x3F00_068E,
            0xD501_002E, // 273c v_cndmask_b32 v46, 2, v41, s[2:3]
            0x000A_5282,
            0xBEFE_0404, // 2744 s_mov_b64 exec, s[4:5]
            0x4A50_0728, // 2748 v_add_nc_u32 v40, v40, v3
            0x4A52_5502, // 274c v_add_nc_u32 v41, v2, v42
            0xD406_0002, // 2750 v_cmp_ge_f32 s[2:3], s78, v44
            0x0002_584E,
            0x8A82_0802, // 2758 s_andn2_b64 s[2:3], s[2:3], s[8:9]
        ],
    },
    // geektechniquestudios (larpcity/larp #2998), via rinsrevenge (VODKA #404).
    // CS_GenerateRayCoords (022eb4531da1421b), the atmospheric fog's classifier (issue #271,
    // larp #2998): rectangular patches of the previous frame's sky while panning past a bright
    // sky. Each group emits a 2x2 block of fog reconstruction tiles into one of two compacted
    // lists (an atomic reservation, then a store of the packed x:y). The final group can extend
    // one tile past the visible grid on either axis; a padded lane then takes a list slot, and
    // valid tiles are left out of the indirect reconstruction work. Padding must never take a
    // slot from either list: each lane past the grid is masked after the barriers and the
    // intermediate texture writes and before the reservation, with the same dimensions as the
    // list stride (s[12:13], the constants at 0xb90). A 16384x16384 D3D12 fog image has at most
    // 2048x2048 8x8 tiles, so even two lists of width*height entries fit signed 32-bit indices.
    // Surviving lanes keep the title's list selection, descriptor, index and packed coordinate.
    // The last instruction keeps its original offset: the code is followed by a PC-relative
    // lookup table read during the preceding texture work. (crates/larp-shader/tests/
    // fog_tile_bounds.rs decodes the guard and runs it on synthetic grids.)
    Code {
        len: 2240,
        fnv: 0x344d_95a2_00f6_26b7,
        from: 0x708,
        to: 0x718,
        every_host: true,
        words: &[
            0xBF88_002A, // 708 s_cbranch_execz 0x7b4 (the same exit, after the last barrier)
            0xF424_0318, // 70c s_buffer_load_dwordx2 s[12:13], s[48:51], 0xb90 (width, height)
            0xFA00_0B90, // 710
            0xBF8C_C07F, // 714 s_waitcnt lgkmcnt(0)
        ],
    },
    Code {
        len: 2240,
        fnv: 0x344d_95a2_00f6_26b7,
        from: 0x750,
        to: 0x75c,
        every_host: true,
        words: include!("fog_tile_bounds.rs"),
    },
    Code {
        len: 2240,
        fnv: 0x344d_95a2_00f6_26b7,
        from: 0x76c,
        to: 0x780,
        every_host: true,
        words: &[
            0xD501_0002, // 76c v_cndmask_b32 v2, 1, 0, s4 (folds the list-select XOR)
            0x0011_0081, // 770
            0xD76F_0000, // 774 v_lshl_or_b32 v0, v0, 16, v5 (packs x:y)
            0x0415_2100, // 778
            0x7E02_0280, // 77c v_mov_b32 v1, 0 (an unused output channel)
        ],
    },
    Code {
        len: 2240,
        fnv: 0x344d_95a2_00f6_26b7,
        from: 0x798,
        to: 0x79c,
        every_host: true,
        words: &[
            0x9304_0D0C, // 798 s_mul_i32 s4, s12, s13 (the list stride)
        ],
    },
    // Ported from larp-more-better v0.6.3 (GPL-3.0-or-later), its native fix of the four tiled
    // shadow classifiers: CS_CalcRasterClassificationListCounts (eae3498e6553afa8),
    // CS_CalcRTClassificationListCounts (67353810417f6c19), CS_WriteRasterClassificationResults
    // (b8f3f7979d6bbc50) and its RT sibling (4e9b58cc637d9272). Each group is 1024 threads, one
    // 16 x 16-pixel tile a thread (16 console waves of 64). On the console a wave with no live
    // tile ends (`s_endpgm` right after the liveness test) and thread 0 clears the group's
    // counts and makes their sums only when its own tile is live. On a host of 32-lane waves,
    // and whenever the tile grid's row pitch is padded (dynamic resolution inside a wider tile
    // buffer), thread 0 can lie in the right-margin padding while hundreds of later threads
    // wrap onto live rows: the counts of those groups were never cleared or summed, so the
    // class lists took stale slots and their tiles lost (or doubled) their shadows in 16 x 16
    // blocks. Here:
    // - the wave's end for a wave with no live lane is an `s_nop`: every wave reaches the
    //   group's barriers and thread 0's work (`shadow_classifier_tests`, `wave_end`);
    // - thread 0 is chosen from every lane (`s_or_saveexec_b64 s[0:1], -1` and
    //   `v_cmp_eq_u32 vcc, 0, v0`) for the clear of the counts and for their sums, whether or
    //   not its own tile is live;
    // - the counts add up the live lanes only (the lane masks saved before the clear);
    // - the two count kernels mark the group live (LDS dword 784, inside the cleared counts and
    //   apart from every class's 16 wave dwords) from any live lane, and store the group's 25
    //   counts only for a marked group (`ds_read_b32` of the mark, `v_cmpx_ne_u32`, the skip to
    //   `s_endpgm`), so a group with no live tile leaves the counts the write kernels read as
    //   they were.
    // Every stretch keeps its length: no branch moves.
    Code { len: 4864, fnv: 0x42c4_d6d2_d42c_eca5, every_host: true, from: 0x138, to: 0x13c,
        words: &[
            0xBF80_0000, // 138 s_nop 0 (s_endpgm: a wave with no live tile stays)
        ],
    },
    Code { len: 4864, fnv: 0x42c4_d6d2_d42c_eca5, every_host: true, from: 0x278, to: 0x2b0,
        words: &[
            0xD76F_0002, 0x0406_0681, 0xD501_0001, 0x0002_0501,
            0xBE80_25C1, 0x7D84_0080, 0xBEFE_046A, 0xBF88_0326,
            0x7E04_02FF, 0x0000_0400, 0x4A06_0502, 0x4A08_0702,
            0x7E0A_0280,
        ],
    },
    Code { len: 4864, fnv: 0x42c4_d6d2_d42c_eca5, every_host: true, from: 0xf44, to: 0xf48,
        words: &[
            0x7E08_02C0, // f44 v_mov_b32 v4, 64 (the group's live mark)
        ],
    },
    Code { len: 4864, fnv: 0x42c4_d6d2_d42c_eca5, every_host: true, from: 0xf74, to: 0xf98,
        words: &[
            0x8F04_8505, 0xBE80_1000, 0xD747_0002, 0x0208_0900,
            0x7E06_0200, 0xD834_0000, 0x0000_0302, 0xD834_0C00,
            0x0000_0404,
        ],
    },
    Code { len: 4864, fnv: 0x42c4_d6d2_d42c_eca5, every_host: true, from: 0xfb0, to: 0xfbc,
        words: &[
            0xBE80_047E, 0xBEFE_046A, 0xBF88_00A1,
        ],
    },
    Code { len: 4864, fnv: 0x42c4_d6d2_d42c_eca5, every_host: true, from: 0x102c, to: 0x1044,
        words: &[
            0xD8D8_0BE0, 0x0000_0001, 0xBF8C_C07F, 0x7DAA_0080,
            0xBF88_0080, 0xB004_0C80,
        ],
    },
    Code { len: 4800, fnv: 0xf674_d57a_15df_1e2c, every_host: true, from: 0x138, to: 0x13c,
        words: &[
            0xBF80_0000, // 138 s_nop 0 (s_endpgm: a wave with no live tile stays)
        ],
    },
    Code { len: 4800, fnv: 0xf674_d57a_15df_1e2c, every_host: true, from: 0x268, to: 0x2a0,
        words: &[
            0xD76F_0002, 0x0406_0681, 0xD501_0001, 0x0002_0501,
            0xBE80_25C1, 0x7D84_0080, 0xBEFE_046A, 0xBF88_0326,
            0x7E04_02FF, 0x0000_0400, 0x4A06_0502, 0x4A08_0702,
            0x7E0A_0280,
        ],
    },
    Code { len: 4800, fnv: 0xf674_d57a_15df_1e2c, every_host: true, from: 0xf34, to: 0xf38,
        words: &[
            0x7E08_02C0, // f34 v_mov_b32 v4, 64 (the group's live mark)
        ],
    },
    Code { len: 4800, fnv: 0xf674_d57a_15df_1e2c, every_host: true, from: 0xf64, to: 0xf88,
        words: &[
            0x8F04_8505, 0xBE80_1000, 0xD747_0002, 0x0208_0900,
            0x7E06_0200, 0xD834_0000, 0x0000_0302, 0xD834_0C00,
            0x0000_0404,
        ],
    },
    Code { len: 4800, fnv: 0xf674_d57a_15df_1e2c, every_host: true, from: 0xfa0, to: 0xfac,
        words: &[
            0xBE80_047E, 0xBEFE_046A, 0xBF88_00A1,
        ],
    },
    Code { len: 4800, fnv: 0xf674_d57a_15df_1e2c, every_host: true, from: 0x101c, to: 0x1034,
        words: &[
            0xD8D8_0BE0, 0x0000_0001, 0xBF8C_C07F, 0x7DAA_0080,
            0xBF88_0080, 0xB004_0C80,
        ],
    },
    Code { len: 4544, fnv: 0xd906_e19b_df67_973c, every_host: true, from: 0x134, to: 0x138,
        words: &[
            0xBF80_0000, // 134 s_nop 0 (s_endpgm: a wave with no live tile stays)
        ],
    },
    Code { len: 4544, fnv: 0xd906_e19b_df67_973c, every_host: true, from: 0x274, to: 0x2ac,
        words: &[
            0xD76F_0006, 0x0412_0A81, 0xD501_0004, 0x0002_0D04,
            0xBE80_25C1, 0x7D84_0080, 0xBEFE_046A, 0xBF88_0326,
            0x7E0A_02FF, 0x0000_0400, 0x4A0C_0B05, 0x4A0E_0D05,
            0x7E10_0280,
        ],
    },
    Code { len: 4544, fnv: 0xd906_e19b_df67_973c, every_host: true, from: 0xfc0, to: 0xfd8,
        words: &[
            0xBE84_047E, 0xBEFE_046A, 0xBF88_0022, 0xF408_0008,
            0xFA00_0040, 0xBE89_0380,
        ],
    },
    Code { len: 4544, fnv: 0x4fdb_e2f0_c8d3_ea21, every_host: true, from: 0x134, to: 0x138,
        words: &[
            0xBF80_0000, // 134 s_nop 0 (s_endpgm: a wave with no live tile stays)
        ],
    },
    Code { len: 4544, fnv: 0x4fdb_e2f0_c8d3_ea21, every_host: true, from: 0x264, to: 0x29c,
        words: &[
            0xD76F_0006, 0x0412_0A81, 0xD501_0004, 0x0002_0D04,
            0xBE80_25C1, 0x7D84_0080, 0xBEFE_046A, 0xBF88_0326,
            0x7E0A_02FF, 0x0000_0400, 0x4A0C_0B05, 0x4A0E_0D05,
            0x7E10_0280,
        ],
    },
    Code { len: 4544, fnv: 0x4fdb_e2f0_c8d3_ea21, every_host: true, from: 0xfb0, to: 0xfc8,
        words: &[
            0xBE84_047E, 0xBEFE_046A, 0xBF88_0022, 0xF408_0008,
            0xFA00_0040, 0xBE8D_0380,
        ],
    },
    // Power cables, drawn as a strip of triangles along the wire. The mesh programs make a thin one up to
    // half a pixel wider than it is (`w += 0.5 * saturate(w)`, for this frame and for the last one), and the
    // pixel programs take pixels back out of it by a noise that changes with every frame, against its
    // coverage. The console's own TAA smooths that; DLSS, FSR and XeSS get loose pixels for a wire and make
    // a frayed, crawling rope of them. Here a cable keeps its own width but is never drawn thinner than one
    // pixel: a thinner strip misses the centers of pixels, and the wire comes out as dashes. Its coverage,
    // which goes by the width it really has, counts twice: from a half on no pixel goes, and what is thinner
    // still, far away, fades as the title has it. `w` is half the strip's width in pixels, so the least is
    // 0.5. The mirror's, the forward pass's (which blends by the coverage) and the shadows' programs stay as
    // they are.
    // After PengVIn c9d6c639 (crates/pengvin-gpu/src/d3d12x/cables.rs), GPL-3.0-or-later, which patches the
    // pipelines' own copies of these programs and keeps every pixel (far away that is a dark band, of cables
    // thinner than a pixel); the places were found anew in these.
    // PS_Cable_Deferred (d42a2d8a9d2c954a, and ff25dd14b2e3c94b for the tessellated ones).
    Code {
        len: 2240,
        fnv: 0x9843_5f7c_a605_b139,
        from: 0x50,
        to: 0x54,
        every_host: true,
        words: &[0x060E_0F07], // v_add_f32 v7, v7, v7: twice the coverage (s_waitcnt, which does nothing here)
    },
    Code {
        len: 2240,
        fnv: 0x3391_05b6_bb65_7ffe,
        from: 0x50,
        to: 0x54,
        every_host: true,
        words: &[0x060E_0F07], // v_add_f32 v7, v7, v7
    },
    // MSNC_VS_Cable (38ad582f523fd7cf) and MSTS_VS_PNTri, the tessellated one (124a1580cd80cde1).
    Code {
        len: 2880,
        fnv: 0x1ad5_558d_f03f_1eee,
        from: 0x538,
        to: 0x53c,
        every_host: true,
        words: &[0x203E_3EF0], // v_max_f32 v31, 0.5, v31 (v_fmac_f32 v31, 0.5, v22: this frame's width)
    },
    Code {
        len: 2880,
        fnv: 0x1ad5_558d_f03f_1eee,
        from: 0x724,
        to: 0x728,
        every_host: true,
        words: &[0x2024_24F0], // v_max_f32 v18, 0.5, v18 (v_fmac_f32 v18, 0.5, v31: the last frame's)
    },
    Code {
        len: 4096,
        fnv: 0xa3b5_3569_7c89_38e3,
        from: 0x530,
        to: 0x534,
        every_host: true,
        words: &[0x2040_40F0], // v_max_f32 v32, 0.5, v32
    },
    Code {
        len: 4096,
        fnv: 0xa3b5_3569_7c89_38e3,
        from: 0x768,
        to: 0x76c,
        every_host: true,
        words: &[0x2068_68F0], // v_max_f32 v52, 0.5, v52
    },
    // Light probes: the program that places them and sends out their rays. It asks whether one of the eight cells about a point is free, in two places,
    // and gives the flags 8 if so. The title's compiler has written that question out for every way the eight can be inside, outside, used and free, which
    // makes 13,500 of the program's 13,900 blocks and 320 of its 326 KiB. AMD's compiler runs out of registers over them and keeps 5.6 KB a lane in
    // memory instead, for the whole program: 3 ms a frame on an RX 6600. Here the eight are asked in a loop, as the title asks them: a cell outside is
    // passed over, the first free one ends it. Up to the four numbers of the first lane (the point's cell and the level) the words are the title's. Nothing
    // but the flags is read behind either place. (The rest of the title's stretch stays, and nothing leads there. Other code of the program lies in it.)
    Code {
        len: 333760,
        fnv: 0x8631_d364_a1b0_2e46,
        from: 0x23c8,
        to: 0x24fc,
        every_host: true,
        words: &[
            0xF408_0302, 0xFA00_0380, // +0x00 s_load_dwordx4 s[12:15], s[4:5], 0x000380
            0xD54B_001B, 0x03C1_E10E, // +0x08 v_fma_f32 v27, v14, 0.5, 0.5
            0xD54B_0015, 0x03C1_E117, // +0x10 v_fma_f32 v21, v23, 0.5, 0.5
            0xD54B_0014, 0x03C1_E118, // +0x18 v_fma_f32 v20, v24, 0.5, 0.5
            0x7E1A_0D0D, // +0x20 v_cvt_f32_u32 v13, v13
            0x7E1A_0F0D, // +0x24 v_cvt_u32_f32 v13, v13
            0x7E96_050D, // +0x28 v_readfirstlane_b32 s75, v13
            0xBF8C_C07F, // +0x2c s_waitcnt lgkmcnt(0)
            0xF424_1706, 0xFA00_0408, // +0x30 s_buffer_load_dwordx2 s[92:93], s[12:15], 0x000408
            0xBF8C_C07F, // +0x38 s_waitcnt lgkmcnt(0)
            0x7E2C_0C5C, // +0x3c v_cvt_f32_u32 v22, s92
            0x7E2E_0C5D, // +0x40 v_cvt_f32_u32 v23, s93
            0xD54B_000E, 0x03C6_3716, // +0x44 v_fma_f32 v14, v22, v27, -0.5
            0xD54B_0015, 0x03C6_2B16, // +0x4c v_fma_f32 v21, v22, v21, -0.5
            0xD54B_0014, 0x03C6_2917, // +0x54 v_fma_f32 v20, v23, v20, -0.5
            0x7E1C_110E, // +0x5c v_cvt_i32_f32 v14, v14
            0x7EA0_050E, // +0x60 v_readfirstlane_b32 s80, v14
            0x7E1C_1115, // +0x64 v_cvt_i32_f32 v14, v21
            0x7EB4_050E, // +0x68 v_readfirstlane_b32 s90, v14
            0x7E1C_1114, // +0x6c v_cvt_i32_f32 v14, v20
            0x7E24_050E, // +0x70 v_readfirstlane_b32 s18, v14
            0xF408_0302, 0xFA00_0640, // +0x74 s_load_dwordx4 s[12:15], s[4:5], 0x000640
            0x934B_5C4B, // +0x7c s_mul_i32 s75, s75, s92
            0xBE88_0B84, // +0x80 s_brev_b32 s8, 4
            0xBE93_0380, // +0x84 s_mov_b32 s19, 0
            0x874C_8113, // +0x88 s_and_b32 s76, s19, 1 (the next cell: its place across)
            0x814C_4C50, // +0x8c s_add_i32 s76, s80, s76
            0xBF0B_4C5C, // +0x90 s_cmp_le_u32 s92, s76 (outside: the one after)
            0xBF85_001B, // +0x94 s_cbranch_scc1 label_24CC
            0x904D_8113, // +0x98 s_lshr_b32 s77, s19, 1 (its row)
            0x874D_814D, // +0x9c s_and_b32 s77, s77, 1
            0x814D_4D5A, // +0xa0 s_add_i32 s77, s90, s77
            0xBF0B_4D5C, // +0xa4 s_cmp_le_u32 s92, s77
            0xBF85_0016, // +0xa8 s_cbranch_scc1 label_24CC
            0x904E_8213, // +0xac s_lshr_b32 s78, s19, 2 (its height)
            0x814E_4E12, // +0xb0 s_add_i32 s78, s18, s78
            0xBF0B_4E5D, // +0xb4 s_cmp_le_u32 s93, s78
            0xBF85_0012, // +0xb8 s_cbranch_scc1 label_24CC
            0x8807_4D4C, // +0xbc s_or_b32 s7, s76, s77 (past the sign it is outside too)
            0x8807_4E07, // +0xc0 s_or_b32 s7, s7, s78
            0xBF04_8007, // +0xc4 s_cmp_lt_i32 s7, 0
            0xBF85_000E, // +0xc8 s_cbranch_scc1 label_24CC
            0x8107_4C4B, // +0xcc s_add_i32 s7, s75, s76 (its number: ((level * wide + x) * wide + y) * high + z)
            0x9307_5C07, // +0xd0 s_mul_i32 s7, s7, s92
            0x8107_4D07, // +0xd4 s_add_i32 s7, s7, s77
            0x9307_5D07, // +0xd8 s_mul_i32 s7, s7, s93
            0x8107_4E07, // +0xdc s_add_i32 s7, s7, s78
            0x7E1A_0207, // +0xe0 v_mov_b32 v13, s7
            0xBF8C_C07F, // +0xe4 s_waitcnt lgkmcnt(0)
            0xE000_2000, 0x8003_0D0D, // +0xe8 buffer_load_format_x v13, v13, s[12:15], 0 idxen
            0xBF8C_3F70, // +0xf0 s_waitcnt vmcnt(0)
            0x7E0E_050D, // +0xf4 v_readfirstlane_b32 s7, v13
            0x8707_0807, // +0xf8 s_and_b32 s7, s7, s8 (the bit of one that is used)
            0xBF06_8007, // +0xfc s_cmp_eq_u32 s7, 0
            0xBF85_0005, // +0x100 s_cbranch_scc1 label_24E0
            0x8113_8113, // +0x104 s_add_i32 s19, s19, 1
            0xBF0A_8813, // +0x108 s_cmp_lt_u32 s19, 8
            0xBF85_FFDE, // +0x10c s_cbranch_scc1 label_2450
            0xBE87_031B, // +0x110 s_mov_b32 s7, s27 (none is free: the flags as they were)
            0xBF82_0001, // +0x114 s_branch label_24E4
            0x8807_881B, // +0x118 s_or_b32 s7, s27, 8 (one is free)
            0x7E28_0207, // +0x11c v_mov_b32 v20, s7
            0xBE8C_1F00, // +0x120 s_getpc_b64 s[12:13] (on, where the title goes on)
            0x800C_FF0C, 0x0002_7B7C, // +0x124 s_add_u32 s12, s12, lit(0x00027b7c)
            0x820D_800D, // +0x12c s_addc_u32 s13, s13, 0
            0xBE80_200C, // +0x130 s_setpc_b64 s[12:13]
        ],
    },
    Code {
        len: 333760,
        fnv: 0x8631_d364_a1b0_2e46,
        from: 0x2b358,
        to: 0x2b48c,
        every_host: true,
        words: &[
            0xF408_0302, 0xFA00_0380, // +0x00 s_load_dwordx4 s[12:15], s[4:5], 0x000380
            0xD54B_0011, 0x03C1_E115, // +0x08 v_fma_f32 v17, v21, 0.5, 0.5
            0xD54B_0013, 0x03C1_E113, // +0x10 v_fma_f32 v19, v19, 0.5, 0.5
            0xD54B_0014, 0x03C1_E114, // +0x18 v_fma_f32 v20, v20, 0.5, 0.5
            0x7E24_0D12, // +0x20 v_cvt_f32_u32 v18, v18
            0xBF8C_C07F, // +0x24 s_waitcnt lgkmcnt(0)
            0xF424_1506, 0xFA00_0408, // +0x28 s_buffer_load_dwordx2 s[84:85], s[12:15], 0x000408
            0xBF8C_C07F, // +0x30 s_waitcnt lgkmcnt(0)
            0x7E2A_0C54, // +0x34 v_cvt_f32_u32 v21, s84
            0x7E2C_0C55, // +0x38 v_cvt_f32_u32 v22, s85
            0xD54B_0013, 0x03C6_2715, // +0x3c v_fma_f32 v19, v21, v19, -0.5
            0xD54B_0014, 0x03C6_2915, // +0x44 v_fma_f32 v20, v21, v20, -0.5
            0xD54B_0011, 0x03C6_2316, // +0x4c v_fma_f32 v17, v22, v17, -0.5
            0x7E26_1113, // +0x54 v_cvt_i32_f32 v19, v19
            0x7E22_1111, // +0x58 v_cvt_i32_f32 v17, v17
            0x7E96_0513, // +0x5c v_readfirstlane_b32 s75, v19
            0x7E26_1114, // +0x60 v_cvt_i32_f32 v19, v20
            0x7E24_0511, // +0x64 v_readfirstlane_b32 s18, v17
            0x7E22_0F12, // +0x68 v_cvt_u32_f32 v17, v18
            0x7E34_0513, // +0x6c v_readfirstlane_b32 s26, v19
            0x7E36_0511, // +0x70 v_readfirstlane_b32 s27, v17
            0xF408_0302, 0xFA00_0640, // +0x74 s_load_dwordx4 s[12:15], s[4:5], 0x000640
            0x931B_541B, // +0x7c s_mul_i32 s27, s27, s84
            0xBE88_0B84, // +0x80 s_brev_b32 s8, 4
            0xBE93_0380, // +0x84 s_mov_b32 s19, 0
            0x874C_8113, // +0x88 s_and_b32 s76, s19, 1
            0x814C_4C4B, // +0x8c s_add_i32 s76, s75, s76
            0xBF0B_4C54, // +0x90 s_cmp_le_u32 s84, s76
            0xBF85_001B, // +0x94 s_cbranch_scc1 label_2B45C
            0x904D_8113, // +0x98 s_lshr_b32 s77, s19, 1
            0x874D_814D, // +0x9c s_and_b32 s77, s77, 1
            0x814D_4D1A, // +0xa0 s_add_i32 s77, s26, s77
            0xBF0B_4D54, // +0xa4 s_cmp_le_u32 s84, s77
            0xBF85_0016, // +0xa8 s_cbranch_scc1 label_2B45C
            0x904E_8213, // +0xac s_lshr_b32 s78, s19, 2
            0x814E_4E12, // +0xb0 s_add_i32 s78, s18, s78
            0xBF0B_4E55, // +0xb4 s_cmp_le_u32 s85, s78
            0xBF85_0012, // +0xb8 s_cbranch_scc1 label_2B45C
            0x8807_4D4C, // +0xbc s_or_b32 s7, s76, s77
            0x8807_4E07, // +0xc0 s_or_b32 s7, s7, s78
            0xBF04_8007, // +0xc4 s_cmp_lt_i32 s7, 0
            0xBF85_000E, // +0xc8 s_cbranch_scc1 label_2B45C
            0x8107_4C1B, // +0xcc s_add_i32 s7, s27, s76
            0x9307_5407, // +0xd0 s_mul_i32 s7, s7, s84
            0x8107_4D07, // +0xd4 s_add_i32 s7, s7, s77
            0x9307_5507, // +0xd8 s_mul_i32 s7, s7, s85
            0x8107_4E07, // +0xdc s_add_i32 s7, s7, s78
            0x7E22_0207, // +0xe0 v_mov_b32 v17, s7
            0xBF8C_C07F, // +0xe4 s_waitcnt lgkmcnt(0)
            0xE000_2000, 0x8003_1111, // +0xe8 buffer_load_format_x v17, v17, s[12:15], 0 idxen
            0xBF8C_3F70, // +0xf0 s_waitcnt vmcnt(0)
            0x7E0E_0511, // +0xf4 v_readfirstlane_b32 s7, v17
            0x8707_0807, // +0xf8 s_and_b32 s7, s7, s8
            0xBF06_8007, // +0xfc s_cmp_eq_u32 s7, 0
            0xBF85_0005, // +0x100 s_cbranch_scc1 label_2B470
            0x8113_8113, // +0x104 s_add_i32 s19, s19, 1
            0xBF0A_8813, // +0x108 s_cmp_lt_u32 s19, 8
            0xBF85_FFDE, // +0x10c s_cbranch_scc1 label_2B3E0
            0xBE87_0318, // +0x110 s_mov_b32 s7, s24
            0xBF82_0001, // +0x114 s_branch label_2B474
            0x8807_8818, // +0x118 s_or_b32 s7, s24, 8
            0x7E22_0207, // +0x11c v_mov_b32 v17, s7
            0xBE8C_1F00, // +0x120 s_getpc_b64 s[12:13]
            0x800C_FF0C, 0x0002_528C, // +0x124 s_add_u32 s12, s12, lit(0x0002528c)
            0x820D_800D, // +0x12c s_addc_u32 s13, s13, 0
            0xBE80_200C, // +0x130 s_setpc_b64 s[12:13]
        ],
    },
    // A lens's pictures (binoculars, scopes) on a screen wider than 16:9. Each is square, and
    // the title spreads it over the screen's width: its rows are picked at height / width
    // about the middle, so on 32:9 it is twice as large as on 16:9 and its rim leaves the
    // picture's smeared ends in sight. Here both coordinates are divided about the middle by
    // m = min(1, height / width * 16 / 9): the picture keeps the size it has on a 16:9 screen
    // of this height. At 16:9 and narrower m is 1. The words are the title's, but those of
    // the coordinates; the console's leading words, which do nothing, make the room.
    // PS_BlackOverlay_Clamp_WithMask_53fd901f (4feb144b)
    Code {
        len: 448,
        fnv: 0xbebc0b7fcb19f686,
        from: 0,
        to: 0x100,
        every_host: true,
        words: &[
            0xbf800000, 0xbf800000, 0xbf800000, 0xbf800000, 0xbf800000, 0xbfa00003,
            0xbe880309, 0xbe890380, 0xbefc030a, 0xf40c0304, 0xfa000020, 0xf40c0004,
            0xfa000040, 0xf4080604, 0xfa000000, 0xf4080504, 0xfa000060, 0xf4080704,
            0xfa000080, 0xc8080000, 0xc8000100, 0xbe8a03ff, 0x14500000, 0xbe8b0380,
            0xc8090001, 0xc8010101, 0xbf8cc07f, 0xf424020e, 0xfa000000, 0xf424060c,
            0xfa000048, 0xbf8cc07f, 0xd5070005, 0x00003218, 0x0e020aff, 0x3fe38e39,
            0x1e0202f2, 0x7e025501, 0x060404f1, 0x0e040302, 0x060404f0, 0x060000f1,
            0x0e000300, 0x0e000b00, 0x060000f0, 0x06060408, 0x060c0009, 0xb0080092,
            0xbe8903ff, 0x00c00000, 0xf09c010a, 0x00430303, 0x00000006, 0xf424030a,
            0xfa000000, 0xbf8cc07f, 0x060e000d, 0x0608040c, 0xf09c010a, 0x00400004,
            0x00000007, 0xbf8c3f70, 0x0e040700, 0x7e060280,
        ],
    },
    // PS_Overlay_BorderTransparentBlack_WithMask_53fd901f (c5ed13ea)
    Code {
        len: 448,
        fnv: 0x3c4272770e90b152,
        from: 0,
        to: 0xf8,
        every_host: true,
        words: &[
            0xbf800000, 0xbf800000, 0xbf800000, 0xbf800000, 0xbf800000, 0xbfa00003,
            0xbe880309, 0xbe890380, 0xbefc030a, 0xf40c0304, 0xfa000020, 0xf40c0004,
            0xfa000040, 0xf4080604, 0xfa000000, 0xf4080504, 0xfa000060, 0xf4080704,
            0xfa000080, 0xc8080000, 0xc8000100, 0xbe8a03ff, 0x18500000, 0xbe8b0380,
            0xc8090001, 0xc8010101, 0xbf8cc07f, 0xf424020e, 0xfa000000, 0xf424060c,
            0xfa000048, 0xbf8cc07f, 0xd5070005, 0x00003218, 0x0e020aff, 0x3fe38e39,
            0x1e0202f2, 0x7e025501, 0x060404f1, 0x0e040302, 0x060404f0, 0x060000f1,
            0x0e000300, 0x0e000b00, 0x060000f0, 0x06060408, 0x060c0009, 0xb00801b6,
            0xbe8903ff, 0x00c00000, 0xf09c010a, 0x00430403, 0x00000006, 0xf424030a,
            0xfa000000, 0xbf8cc07f, 0x0606000d, 0x0604040c, 0xf09c0f08, 0x00400002,
            0xbf8c3f70, 0x0e0e0903,
        ],
    },
    // PS_Overlay_Clamp_53fd901f (768b3b09)
    Code {
        len: 384,
        fnv: 0x4e838529bccc0319,
        from: 0,
        to: 0xb0,
        every_host: true,
        words: &[
            0xbfa00003, 0xbe880309, 0xbe890380, 0xbefc030a, 0xf40c0004, 0xfa000040,
            0xf4080304, 0xfa000000, 0xf4080404, 0xfa000060, 0xc8080000, 0xc8000100,
            0xc8090001, 0xc8010101, 0xbf8cc07f, 0xf4240288, 0xfa000000, 0xf4240206,
            0xfa000048, 0xbf8cc07f, 0xd5070005, 0x00001208, 0x0e020aff, 0x3fe38e39,
            0x1e0202f2, 0x7e025501, 0x060404f1, 0x0e040302, 0x060404f0, 0x060000f1,
            0x0e000300, 0x0e000b00, 0x060000f0, 0x0606000b, 0x0604040a, 0xb0080092,
            0xbe8a03ff, 0x14500000, 0xbe8b0380, 0xbe8903ff, 0x00c00000, 0xf09c0f08,
            0x00400002, 0xbf8c3f70,
        ],
    },
    // PS_CopyWithMask_5876bead (d7754b8e)
    Code {
        len: 448,
        fnv: 0xe58a7edc2d951432,
        from: 0,
        to: 0xbc,
        every_host: true,
        words: &[
            0xbf800000, 0xbfa00003, 0xbe900309, 0xbe910380, 0xbefc030a, 0xf40c0008,
            0xfa000020, 0xf4080308, 0xfa000060, 0xc81c0000, 0xc8180100, 0xbe92047e,
            0xc81d0001, 0xc8190101, 0xbf8cc07f, 0xf4240206, 0xfa000000, 0xbf8cc07f,
            0xf4080308, 0xfa000000, 0xbf8cc07f, 0xf4240386, 0xfa000048, 0xbe8a03ff,
            0x18500000, 0xbe8b0380, 0xbf8cc07f, 0xd5070002, 0x00001e0e, 0x0e0204ff,
            0x3fe38e39, 0x1e0202f2, 0x7e025501, 0x06060ef1, 0x0e060303, 0x060606f0,
            0x06080cf1, 0x0e080304, 0x0e080504, 0x060808f0, 0x06060608, 0x06080809,
            0xb00801b6, 0xbe8903ff, 0x00c00000, 0xf09c0108, 0x00400103,
        ],
    },
    // PS_LensDistortion_69cf700d (9932994f)
    Code {
        len: 1088,
        fnv: 0x034d950b8851e23d,
        from: 0,
        to: 0x118,
        every_host: true,
        words: &[
            0xbf800000, 0xbf800000, 0xbf800000, 0xbf800000, 0xbf800000, 0xbf800000,
            0xbf800000, 0xbfa00003, 0xbeb0047e, 0xbefe0a7e, 0xbeb20309, 0xbeb30380,
            0xbefc030a, 0xf40c0419, 0xfa000080, 0xf40c0619, 0xfa000040, 0xf40c0819,
            0xfa000020, 0xf40c0019, 0xfa000060, 0xf4080b19, 0xfa000000, 0xf4080a19,
            0xfa0000c0, 0xc8280100, 0xc8100000, 0xc8290101, 0xc8110001, 0xbf8cc07f,
            0xf42c0214, 0xfa000000, 0xf4240d16, 0xfa000048, 0xb02c01b6, 0xbead03ff,
            0x00c00000, 0xbeae03ff, 0x18500000, 0xbeaf0380, 0xbf8cc07f, 0xd5070005,
            0x00006a34, 0x0e0c0aff, 0x3fe38e39, 0x1e0c0cf2, 0x7e0c5506, 0x061608f1,
            0x0e160d0b, 0x061616f0, 0x061a14f1, 0x0e1a0d0d, 0x0e1a0b0d, 0x061a1af0,
            0xd503000c, 0x0001e009, 0x060e1608, 0x06101a09, 0xf09c0108, 0x01680007,
            0x06101a0b, 0x060e160a, 0xf09c0108, 0x01660307, 0x06101a0d, 0x060e160c,
            0xbe8c047e, 0xf09c0108, 0x01640207, 0xbf8c3f72,
        ],
    },
    // PS_Overlay_BorderTransparentBlack_53fd901f (67f588b1)
    Code {
        len: 384,
        fnv: 0x9c59a45ae5beea9b,
        from: 0,
        to: 0xb0,
        every_host: true,
        words: &[
            0xbfa00003, 0xbe880309, 0xbe890380, 0xbefc030a, 0xf40c0004, 0xfa000040,
            0xf4080304, 0xfa000000, 0xf4080404, 0xfa000060, 0xc8080000, 0xc8000100,
            0xc8090001, 0xc8010101, 0xbf8cc07f, 0xf4240288, 0xfa000000, 0xf4240206,
            0xfa000048, 0xbf8cc07f, 0xd5070005, 0x00001208, 0x0e020aff, 0x3fe38e39,
            0x1e0202f2, 0x7e025501, 0x060404f1, 0x0e040302, 0x060404f0, 0x060000f1,
            0x0e000300, 0x0e000b00, 0x060000f0, 0x0606000b, 0x0604040a, 0xb00801b6,
            0xbe8a03ff, 0x18500000, 0xbe8b0380, 0xbe8903ff, 0x00c00000, 0xf09c0f08,
            0x00400002, 0xbf8c3f70,
        ],
    },
    // PS_BlackOverlay_BorderTransparentBlack_53fd901f (d70ec263)
    Code {
        len: 384,
        fnv: 0xce9121cb8767210d,
        from: 0,
        to: 0xb0,
        every_host: true,
        words: &[
            0xbfa00003, 0xbe880309, 0xbe890380, 0xbefc030a, 0xf40c0004, 0xfa000040,
            0xf4080304, 0xfa000000, 0xf4080404, 0xfa000060, 0xc8080000, 0xc8000100,
            0xc8090001, 0xc8010101, 0xbf8cc07f, 0xf4240288, 0xfa000000, 0xf4240206,
            0xfa000048, 0xbf8cc07f, 0xd5070005, 0x00001208, 0x0e020aff, 0x3fe38e39,
            0x1e0202f2, 0x7e025501, 0x060404f1, 0x0e040302, 0x060404f0, 0x060000f1,
            0x0e000300, 0x0e000b00, 0x060000f0, 0x0606000b, 0x0604040a, 0xb00801b6,
            0xbe8a03ff, 0x18500000, 0xbe8b0380, 0xbe8903ff, 0x00c00000, 0xf09c0108,
            0x00400202, 0x7e060280,
        ],
    },
    // PS_BlackOverlay_Clamp_53fd901f (640b1ce3)
    Code {
        len: 384,
        fnv: 0x54225e9e732407da,
        from: 0,
        to: 0xb0,
        every_host: true,
        words: &[
            0xbfa00003, 0xbe880309, 0xbe890380, 0xbefc030a, 0xf40c0004, 0xfa000040,
            0xf4080304, 0xfa000000, 0xf4080404, 0xfa000060, 0xc8080000, 0xc8000100,
            0xc8090001, 0xc8010101, 0xbf8cc07f, 0xf4240288, 0xfa000000, 0xf4240206,
            0xfa000048, 0xbf8cc07f, 0xd5070005, 0x00001208, 0x0e020aff, 0x3fe38e39,
            0x1e0202f2, 0x7e025501, 0x060404f1, 0x0e040302, 0x060404f0, 0x060000f1,
            0x0e000300, 0x0e000b00, 0x060000f0, 0x0606000b, 0x0604040a, 0xb0080092,
            0xbe8a03ff, 0x14500000, 0xbe8b0380, 0xbe8903ff, 0x00c00000, 0xf09c0108,
            0x00400202, 0x7e060280,
        ],
    },
    // PS_BlackOverlay_BorderTransparentBlack_WithMask_53fd901f (48753c13)
    Code {
        len: 448,
        fnv: 0x06b98b8b3e29bc83,
        from: 0,
        to: 0x100,
        every_host: true,
        words: &[
            0xbf800000, 0xbf800000, 0xbf800000, 0xbf800000, 0xbf800000, 0xbfa00003,
            0xbe880309, 0xbe890380, 0xbefc030a, 0xf40c0304, 0xfa000020, 0xf40c0004,
            0xfa000040, 0xf4080604, 0xfa000000, 0xf4080504, 0xfa000060, 0xf4080704,
            0xfa000080, 0xc8080000, 0xc8000100, 0xbe8a03ff, 0x18500000, 0xbe8b0380,
            0xc8090001, 0xc8010101, 0xbf8cc07f, 0xf424020e, 0xfa000000, 0xf424060c,
            0xfa000048, 0xbf8cc07f, 0xd5070005, 0x00003218, 0x0e020aff, 0x3fe38e39,
            0x1e0202f2, 0x7e025501, 0x060404f1, 0x0e040302, 0x060404f0, 0x060000f1,
            0x0e000300, 0x0e000b00, 0x060000f0, 0x06060408, 0x060c0009, 0xb00801b6,
            0xbe8903ff, 0x00c00000, 0xf09c010a, 0x00430303, 0x00000006, 0xf424030a,
            0xfa000000, 0xbf8cc07f, 0x060e000d, 0x0608040c, 0xf09c010a, 0x00400004,
            0x00000007, 0xbf8c3f70, 0x0e040700, 0x7e060280,
        ],
    },
    // PS_Overlay_Clamp_WithMask_53fd901f (0fe2a2b5)
    Code {
        len: 448,
        fnv: 0x045086e41b2cf679,
        from: 0,
        to: 0xf8,
        every_host: true,
        words: &[
            0xbf800000, 0xbf800000, 0xbf800000, 0xbf800000, 0xbf800000, 0xbfa00003,
            0xbe880309, 0xbe890380, 0xbefc030a, 0xf40c0304, 0xfa000020, 0xf40c0004,
            0xfa000040, 0xf4080604, 0xfa000000, 0xf4080504, 0xfa000060, 0xf4080704,
            0xfa000080, 0xc8080000, 0xc8000100, 0xbe8a03ff, 0x14500000, 0xbe8b0380,
            0xc8090001, 0xc8010101, 0xbf8cc07f, 0xf424020e, 0xfa000000, 0xf424060c,
            0xfa000048, 0xbf8cc07f, 0xd5070005, 0x00003218, 0x0e020aff, 0x3fe38e39,
            0x1e0202f2, 0x7e025501, 0x060404f1, 0x0e040302, 0x060404f0, 0x060000f1,
            0x0e000300, 0x0e000b00, 0x060000f0, 0x06060408, 0x060c0009, 0xb0080092,
            0xbe8903ff, 0x00c00000, 0xf09c010a, 0x00430403, 0x00000006, 0xf424030a,
            0xfa000000, 0xbf8cc07f, 0x0606000d, 0x0604040c, 0xf09c0f08, 0x00400002,
            0xbf8c3f70, 0x0e0e0903,
        ],
    },
    // The blur around a lens: its mask is spread like the lens's pictures above, by a scale and
    // an offset the title gives (1, height / width), and gets the same m from them. Room: the
    // leading words, the loop's alignment, and two literals that a register already holds.
    // PS_GaussianSeparableHorizontalWithMask_c7c1a839 (a8c15d25)
    Code {
        len: 832,
        fnv: 0x8ef316e9ad1b1c54,
        from: 0,
        to: 0x260,
        every_host: true,
        words: &[
            0xbf800000, 0xbfa00003, 0xbe820309, 0xbe890380, 0xbefc0302, 0xf40c0504,
            0xfa000040, 0xf40c0304, 0xfa0000a0, 0xf4080104, 0xfa0000c0, 0xc83c0000,
            0xc8400100, 0xb01c0092, 0xbe9d03ff, 0x00c00000, 0xbe9e03ff, 0x14500000,
            0xc83d0001, 0xc8410101, 0xbe9f0380, 0xbf8cc07f, 0xf4280002, 0xfa000080,
            0xf4240282, 0xfa000090, 0xbf8cc07f, 0x7e0a5403, 0x0e0a0a02, 0x0e0a0aff,
            0x3f100000, 0x200a0af2, 0xd54b0000, 0x03c20af1, 0xd54b0001, 0x04021f05,
            0x56002105, 0xd54b0003, 0x002a0202, 0xd54b0002, 0x002e0003, 0xd4050002,
            0x00010001, 0xf09c070a, 0x00e50303, 0x00000002, 0x87ea027e, 0xbf870008,
            0xbf8c3f70, 0x0e0408ff, 0x3f372474, 0x560406ff, 0x3e59999a, 0x56040aff,
            0x3d93a92a, 0x7e060302, 0xf4200042, 0xfa000014, 0xbf8c3f70, 0xd5108001,
            0x00020703, 0xd5048003, 0x000206f2, 0xd405006a, 0x00010000, 0xbe98047e,
            0x02020701, 0xbf8cc07f, 0xd5078001, 0x00000301, 0x7c2802ff, 0x38d1b717,
            0xbf880007, 0xb0280092, 0xbea9031d, 0xbeaa0ba8, 0xbeab0380, 0xf09c0708,
            0x0143010f, 0xbf8c3f70, 0x8afe7e18, 0xbf880049, 0xf4080504, 0xfa000020,
            0xf4280002, 0xfa000000, 0x0e0202f0, 0xbf8cc07f, 0xd5030003, 0x000006ff,
            0xc0400000, 0xbe82047e, 0x0e020701, 0x7e021101, 0x4a060281, 0xe0302000,
            0x80050101, 0xe0302000, 0x80050403, 0x7e060280, 0x7e260303, 0x7e0c0303,
            0xbf8c3f70, 0x7d220901, 0xbf88002f, 0xf4200042, 0xfa000078, 0xf4080104,
            0xfa000000, 0x7e060280, 0xbe94047e, 0xbe96047e, 0xbe8a031e, 0xbe8b0380,
            0x7e260303, 0x7e0c0303, 0xbf8cc07f, 0x7e1c0201, 0xbf820001, 0x87fe1608,
            0xe0302000, 0x80010801, 0xe0302004, 0x80011101, 0xb0080092, 0xbe8903ff,
            0x00c00000, 0x4a020281, 0xbf8c3f71, 0xd54b0009, 0x043c0108, 0xd54b000b,
            0x443e1000, 0xf090070a, 0x00430809, 0x00000e10, 0xf090070a, 0x00430b0b,
            0x00000e10, 0x7e000000, 0xbe88047e, 0xbf8c3f70, 0x0610110b, 0x0604130c,
            0x0614150d, 0x560c2308, 0x56262302, 0x5606230a, 0x7da40901, 0xbf800000,
            0x8a967e16, 0xbf85ffdf,
        ],
    },
    // PS_GaussianSeparableVerticalWithMask_c7c1a839 (467e87cc)
    Code {
        len: 832,
        fnv: 0x8dcbda3bf141feb8,
        from: 0,
        to: 0x260,
        every_host: true,
        words: &[
            0xbf800000, 0xbfa00003, 0xbe820309, 0xbe890380, 0xbefc0302, 0xf40c0504,
            0xfa000040, 0xf40c0304, 0xfa0000a0, 0xf4080104, 0xfa0000c0, 0xc83c0000,
            0xc8480100, 0xb01c0092, 0xbe9d03ff, 0x00c00000, 0xbe9e03ff, 0x14500000,
            0xc83d0001, 0xc8490101, 0xbe9f0380, 0xbf8cc07f, 0xf4280002, 0xfa000080,
            0xf4240282, 0xfa000090, 0xbf8cc07f, 0x7e0a5403, 0x0e0a0a02, 0x0e0a0aff,
            0x3f100000, 0x200a0af2, 0xd54b0000, 0x03c20af1, 0xd54b0001, 0x04021f05,
            0x56002505, 0xd54b0003, 0x002a0202, 0xd54b0004, 0x002e0003, 0xd4050002,
            0x00010001, 0xf09c0708, 0x00e50303, 0x87ea027e, 0xbf870008, 0xbf8c3f70,
            0x0e0408ff, 0x3f372474, 0x560406ff, 0x3e59999a, 0x56040aff, 0x3d93a92a,
            0x7e060302, 0xf4200042, 0xfa000014, 0xbf8c3f70, 0xd5108001, 0x00020703,
            0xd5048003, 0x000206f2, 0xd405006a, 0x00010000, 0xbe98047e, 0x02020701,
            0xbf8cc07f, 0xd5078001, 0x00000301, 0x7c2802ff, 0x38d1b717, 0xbf880008,
            0xb0280092, 0xbea9031d, 0xbeaa0ba8, 0xbeab0380, 0xf09c070a, 0x0143010f,
            0x00000012, 0xbf8c3f70, 0x8afe7e18, 0xbf880049, 0xf4080504, 0xfa000020,
            0xf4280002, 0xfa000004, 0x0e0202f0, 0xbf8cc07f, 0xd5030003, 0x000004ff,
            0xc0400000, 0xbe82047e, 0x0e020701, 0x7e021101, 0x4a060281, 0xe0302000,
            0x80050101, 0xe0302000, 0x80050403, 0x7e060280, 0x7e0e0303, 0x7e0c0303,
            0xbf8c3f70, 0x7d220901, 0xbf88002f, 0xf4200042, 0xfa000078, 0xf4080104,
            0xfa000000, 0x7e060280, 0xbe94047e, 0xbe96047e, 0xbe8a031e, 0xbe8b0380,
            0x7e0e0303, 0x7e0c0303, 0xbf8cc07f, 0x7e040201, 0xbf820001, 0x87fe1608,
            0xe0302000, 0x80010801, 0xe0302004, 0x80011101, 0xb0080092, 0xbe8903ff,
            0x00c00000, 0x4a020281, 0xbf8c3f71, 0xd54b0009, 0x04480108, 0xd54b000d,
            0x444a1000, 0xf090070a, 0x0043080f, 0x00000209, 0xf090070a, 0x00430b0f,
            0x0000020d, 0x7e000000, 0xbe88047e, 0xbf8c3f70, 0x0610110b, 0x061c130c,
            0x0614150d, 0x560c2308, 0x560e230e, 0x5606230a, 0x7da40901, 0xbf800000,
            0x8a967e16, 0xbf85ffdf,
        ],
    },
    // PS_PostFXFootage_LinearDodge_TexSingleRGBA_24ae57cf (46cb8297)
    // The "PAUSE" of the phone's camera on a screen wider than 16:9: its picture stands in the
    // 16:9 middle (`larp-wide` `overlays`: the scale across it, s16, is then above 1) and its
    // edges are carried on to the sides. Its first 31 columns of 2048 are the bright noise of a
    // tape's edge; the picture starts after them there, so that they are not carried on.
    Code {
        len: 1280,
        fnv: 0x00d9bd1b642960bf,
        from: 0,
        to: 0x88,
        every_host: true,
        words: &[
            0xbf800000, 0xbfa00003, 0xbea8047e, 0xbefe0a7e, 0xbe880309, 0xbe890380,
            0xbe82030b, 0xf4080704, 0xfa0000a0, 0xf40c0504, 0xfa000040, 0xbe8b0380,
            0xbefc0302, 0xc8100000, 0xc81c0100, 0xc8200200, 0xc82c0300, 0xc8110001,
            0xc81d0101, 0xc8210201, 0xc82d0301, 0xbf8cc07f, 0xf42c030e, 0xfa000050,
            0xf428080e, 0xfa000190, 0xbf8cc07f, 0xd54b0004, 0x004a0810, 0xd54b8000,
            0x03ddec10, 0x0e0000ff, 0x3c780000, 0x20080900,
        ],
    },
    // CS_UIOverlayAlphaCompensation_a4006c24 (47631473)
    // The title raises the interface's alpha to a power in the opening credits, for the way the
    // console's display lays one plane over another. Here it is laid over the scene by one minus
    // that alpha, on an HDR output raised to a power of the layer's own for every picture, and the
    // title's only darkens what is behind a soft glow, up to a hard edge. The alpha is left as it
    // is: no log, product and exp.
    Code {
        len: 256,
        fnv: 0xfd98614a5020d51d,
        from: 0x4c,
        to: 0x58,
        every_host: true,
        words: &[0xbf800000, 0xbf800000, 0xbf800000],
    },
]
}
