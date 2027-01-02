use super::super::blocks::blocks;
use super::super::numbered;
use super::*;

/// `s_mov_b32 m0, s0` and `v_movreld_b32 v4, v20`.
const PUT: [u32; 2] = [0xBEFC_0300, 0x7E08_8514];
const END: u32 = 0xBF81_0000;

/// The first and the last register that the line of `words` with an array may
/// write or read.
fn of(words: &[u32]) -> (u16, u16) {
    let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let mut b = blocks(&code, false).unwrap();
    extents(&mut b, numbered).unwrap();
    let inst = b.iter().flat_map(|b| &b.insts).find(|i| array(i).is_some()).unwrap();
    let of = if array(inst).unwrap().1 { &inst.touched.writes } else { &inst.touched.reads };
    let all: Vec<u16> = of.iter().filter(|r| r.is_vector()).map(|r| r.0 - Reg::vector(0).0).collect();
    (*all.iter().min().unwrap(), *all.iter().max().unwrap())
}

#[test]
fn a_counter_leads_to_the_registers_of_its_turns() {
    // s0 from 1, one more each turn, until it is 13.
    let [put, write] = PUT;
    let up = [0xBE80_0381, put, write, 0x8100_8100, 0xBF06_8D00, 0xBF84_FFFB, END];
    assert_eq!(of(&up), (5, 16));
    // `s_cmp_lt_u32 s0, 13` and `s_cbranch_scc1`: the same turns.
    let below = [0xBE80_0381, put, write, 0x8100_8100, 0xBF0A_8D00, 0xBF85_FFFB, END];
    assert_eq!(of(&below), (5, 16));
    // From 15, 4 less each turn, until it is 3: `s_add_i32 s0, s0, -4`.
    let down = [0xBE80_038F, put, write, 0x8100_C400, 0xBF06_8300, 0xBF84_FFFB, END];
    assert_eq!(of(&down), (11, 19));
}

/// Every lane counts for itself, v30 from 1, and leaves when it is past 12.
#[test]
fn a_counter_of_each_lane_leads_there_too() {
    let [put, write] = PUT;
    let turns = |masks: u32| {
        let start = [0x7E3C_0281, 0xBE84_037E];
        // `v_readfirstlane_b32 s0, v30`, the array, one more.
        let turn = [0x7E00_051E, put, write, 0x4A3C_3C81];
        // `s_mov_b32 s6, exec`, `v_cmpx_lt_u32 12, v30`, `s_andn2_b32 s4, s4, exec`.
        let leave = [0xBE86_037E, 0x7DA2_3C8C, 0x8A04_7E04, 0xBF84_0002];
        [&start[..], &turn, &leave, &[masks, 0xBF82_FFF6, END]].concat()
    };
    // Back with `s_and_b32 exec, s6, s4`: who stayed.
    assert_eq!(of(&turns(0x877E_0406)), (5, 16));
    // With `s_and_b32 exec, s6, s6` those who left come back.
    assert_eq!(of(&turns(0x877E_0606)), (0, 30));
}

#[test]
fn a_number_nobody_knows_leads_to_every_register() {
    // `s_mov_b32 m0, s1`.
    assert_eq!(of(&[0xBEFC_0301, PUT[1], END]), (0, 20));
    // `s_and_b32 m0, s1, 7`.
    assert_eq!(of(&[0x877C_8701, PUT[1], END]), (4, 11));
    // `v_movrels_b32 v20, v4`: the array is read.
    assert_eq!(of(&[0x877C_8701, 0x7E28_8704, END]), (4, 11));
}
