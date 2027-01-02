//! Reads of a neighbour of the quad.

use super::*;

/// `v_mov_b32 v2, v1` from the lane that `ctrl` names, with the flags for
/// lanes that do not run.
fn from_lane(ctrl: u32, flags: u32) -> Vec<u32> {
    vec![v1("v_mov_b32", 2, 0xFA)[0], 0xFF00_0000 | flags << 18 | ctrl << 8 | 1]
}

#[test]
fn a_neighbour_read_wherever_it_is_is_the_authors_read_across_the_quad() {
    let text = |ctrl, flags| read(&writes(&[v1("v_mov_b32", 1, V), from_lane(ctrl, flags)]), vec![out()]);
    for (ctrl, call) in [(0xB1, "QuadReadAcrossX("), (0x4E, "QuadReadAcrossY("), (0x1B, "QuadReadAcrossDiagonal(")] {
        has(&text(ctrl, 3).unwrap(), &[call]);
    }
    // One flag alone gives 0 for a lane that does not run: no call does.
    assert!(text(0xB1, 2).is_err());
}
