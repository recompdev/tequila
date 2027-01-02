use crate::read::Refused;
use crate::read::blocks::{Exit, blocks};

/// Opens, asks whether it has to wait, waits, reads, closes, goes on.
const PART: [u32; 13] = [
    0xB981_1019, // s_setreg_b32 of the waves it is about, s1
    0x8102_04EF, // s_add_i32 s2, the last wave that is through, s4
    0xBF08_0502, // s_cmp_gt_u32 s2, s5
    0xBF85_0004, // s_cbranch_scc1 past the loop
    0xBF8E_FFFF, // s_sleep
    0x8100_04EF, // s_add_i32 s0, the last wave that is through, s4
    0xBF0A_0005, // s_cmp_lt_u32 s5, s0
    0xBF84_FFFC, // s_cbranch_scc0 to the sleep
    0x7E00_0301, // v_mov_b32 v0, v1
    0xBBFD_0000, // s_waitcnt_vscnt
    0xBF90_0007, // s_sendmsg: the ordered part is over
    0x7E04_0303, // v_mov_b32 v2, v3
    0xBF81_0000,
];

fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

#[test]
fn an_ordered_part_loses_its_wait_and_marks_its_lines() {
    let found = blocks(&bytes(&PART), true).unwrap();
    assert!(found.iter().all(|b| !matches!(b.exit, Exit::Branch { .. })), "nobody waits any more");
    let lines: Vec<_> = found.iter().flat_map(|b| &b.insts).collect();
    assert!(lines.iter().all(|i| !matches!(i.name(), "s_setreg_b32" | "s_sendmsg" | "s_waitcnt_vscnt")));
    let moves: Vec<_> = lines.iter().filter(|i| i.name() == "v_mov_b32").map(|i| (i.offset(), i.ordered)).collect();
    assert_eq!(moves, [(0x20, true), (0x2C, false)]);
}

#[test]
fn an_ordered_part_that_waits_otherwise_is_refused() {
    let mut other = PART;
    other[4] = 0xBF80_0000;
    let Err(Refused::NotYet { offset: 0, what }) = blocks(&bytes(&other), true) else { panic!("read") };
    assert_eq!(what, "an ordered part that waits in an unknown way");
}
