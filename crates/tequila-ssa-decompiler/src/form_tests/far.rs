//! Ways back that are too long for a branch.

use super::*;
use crate::clean::Class;
use crate::run::{Memory, run};

const LITERAL: u32 = 255;

/// `x < 0 ? x & 0xffff : x` for each thread, where the arm for the lanes below
/// zero goes back to the other one by a computed distance, `more` bytes longer
/// than the way is. `filler`: the way into the arm has an `s_nop` behind it.
fn halves(filler: bool, more: u32) -> Vec<u32> {
    let over = 1 + i16::from(filler);
    let lines = [
        load("s_load_dwordx4", 8, 2, 32, NULL),
        v2("v_lshlrev_b32", 0, 128 + 2, 0),
        buffer("buffer_load_dword", 3, 0, 8, OFFEN),
        s1("s_mov_b32", 15, EXEC),
        only("v_cmpx_gt_i32", 128, 3),
        jump("s_cbranch_execz", over),
        jump("s_branch", 4 + i16::from(filler)),
        vec![0xBF80_0000; filler.into()],
        // The other side, and over the arm to the common end.
        s2("s_andn2_b32", EXEC, 15, EXEC),
        jump("s_cbranch_execz", 9),
        v1("v_mov_b32", 2, V + 3),
        jump("s_branch", 7),
        // The arm, and back to the other side.
        [v2("v_and_b32", 2, LITERAL, 3), vec![0xFFFF]].concat(),
        s1("s_getpc_b64", 12, 0),
        [s2("s_sub_u32", 12, 12, LITERAL), vec![28 + more]].concat(),
        s2("s_subb_u32", 13, 13, 128),
        s1("s_setpc_b64", 0, 12),
        s1("s_mov_b32", EXEC, 15),
    ];
    let p = clean(&native(&writes(&lines), vec![out(), buffer_at(8, Kind::Srv, 0)])).unwrap();
    crate::clean::check::check(&p).unwrap();
    assert!(!print(&p, &Names::default()).unwrap().contains("for (;;)"));
    let of = |class| p.resources.iter().position(|r| r.class == class).unwrap();
    let mut memory = Memory { buffers: vec![vec![0; 32]; 2], ..Memory::default() };
    memory.buffers[of(Class::Read)] = WORDS.to_vec();
    run(&p, [1; 3], &mut memory).unwrap();
    memory.buffers.swap_remove(of(Class::Write))
}

const WORDS: [u32; 32] = {
    let mut words = [0; 32];
    let mut i = 0;
    while i < 32 {
        // Every other one is below zero.
        words[i] = (i as u32) << 31 | 0x1234_5600 + i as u32;
        i += 1;
    }
    words
};

/// The console's assembler makes some of them 8 bytes too long: a lane that
/// goes the arm still comes to the other side, and out with its own value.
#[test]
fn an_arm_whose_way_back_is_too_long_gives_its_value() {
    let right = WORDS.map(|x| if (x as i32) < 0 { x & 0xFFFF } else { x });
    for filler in [false, true] {
        for more in [0, 8] {
            assert_eq!(halves(filler, more), right, "{filler} {more}");
        }
    }
}
