use super::super::blocks::blocks;
use super::super::numbered;
use super::*;

/// The conditions of a wave of 32, with the console instructions as words.
fn of(words: &[u32]) -> Result<Vec<Vec<Cond>>, Refused> {
    let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let b = blocks(&code, false)?;
    let g = numbered(&b)?;
    let l = lanes(&g, &b, false)?;
    Ok(l.runs)
}

/// What the lines of a wave of 32 that count lanes take, and how.
fn counted(words: &[u32]) -> Vec<(Over, Option<Cond>)> {
    let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let b = blocks(&code, false).unwrap();
    let g = numbered(&b).unwrap();
    let mut l = lanes(&g, &b, false).unwrap();
    let mut all = vec![];
    for (n, block) in b.iter().enumerate() {
        for (i, x) in block.insts.iter().enumerate() {
            if x.name().starts_with("s_bcnt1_") || x.name().starts_with("v_mbcnt_") {
                let uses = l.uses(n, i);
                all.push((uses.over, uses.conds[0]));
            }
        }
    }
    all
}

/// The compiler's way to add for a whole wave at once: the first lane counts
/// the lanes that ran before it was alone.
#[test]
fn a_mask_is_counted_where_its_lanes_are() {
    let start = [
        0x7DAA_0080, // v_cmpx_ne_u32 exec, 0, v0
        0xBE80_037E, // s_mov_b32 s0, exec_lo
        0x7DA4_0280, // v_cmpx_eq_u32 exec, 0, v1
        0xBF88_0002, // s_cbranch_execz +2
    ];
    let count = |mask: u32| {
        let mut words = start.to_vec();
        words.extend([0xBE81_0F00 | mask, 0x7E04_0201, 0xBF81_0000]); // s_bcnt1_i32_b32 s1, mask; v_mov_b32 v2, s1
        counted(&words)[0]
    };
    assert!(matches!(count(0), (Over::There(_), _)));
    assert_eq!(count(126), (Over::Here, Some(Cond::ALWAYS)));
}

/// `v_mbcnt_lo_u32_b32 v2, mask, 0`: the number of the lane only where the mask
/// has the lanes that never ran.
#[test]
fn lanes_below_are_no_lane_number() {
    let below = |mask: u32| counted(&[0x7DAA_0080, 0xD765_0002, 0x0001_0000 | mask, 0xBF81_0000])[0];
    assert_eq!(below(193).0, Over::Every);
    assert_eq!(below(126), (Over::Here, Some(Cond::ALWAYS)));
}

#[test]
fn lanes_switched_on_and_back_are_the_same_lanes() {
    // s_or_saveexec_b32 s4, -1; s_mov_b32 exec_lo, s4; v_mov_b32 v1, v2
    let runs = of(&[0xBE84_3DC1, 0xBEFE_0304, 0x7E02_0302, 0xBF81_0000]).unwrap();
    assert_eq!(runs[0][2], Cond::ALWAYS);
}

/// The loop is walked twice, and the line after it runs for all.
#[test]
fn a_loop_that_lanes_leave_is_walked_again_from_its_start() {
    let words = [
        0xBE80_037E, // s_mov_b32 s0, exec_lo
        0x7DA8_0300, // v_cmpx_gt_u32 exec, v0, v1
        0x7E00_0301, // v_mov_b32 v0, v1
        0xBF89_FFFD, // s_cbranch_execnz -3
        0xBEFE_0300, // s_mov_b32 exec_lo, s0
        0x7E02_0302, // v_mov_b32 v1, v2
        0xBF81_0000,
    ];
    let runs = of(&words).unwrap();
    assert_ne!(runs[1][1], Cond::ALWAYS);
    assert_eq!(runs[2][1], Cond::ALWAYS);
}

/// What `v_mov_b32 v1, v2` and `v_mov_b32 v3, v4` run for, in this order.
fn of_moves(words: &[u32]) -> Vec<Cond> {
    let runs = of(words).unwrap();
    let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let b = blocks(&code, false).unwrap();
    let moves = |m: u32| {
        let at = |n: usize| b[n].insts.iter().position(|i| code[i.offset()..i.offset() + 4] == m.to_le_bytes()).map(|i| (n, i));
        (0..b.len()).find_map(at)
    };
    [0x7E02_0302, 0x7E06_0304].into_iter().filter_map(moves).map(|(n, i)| runs[n][i]).collect()
}

/// `s0 = exec; do { v_cmpx_gt_u32 v0, v1; if (!exec) break; v_cmpx_gt_u32 v0,
/// v2; } while (exec); nop; exec = s0`: behind the filler is the same place.
#[test]
fn filler_behind_a_loop_is_no_second_place_to_leave_it_for() {
    let runs = of_moves(&[
        0xBE80_037E, // s_mov_b32 s0, exec_lo
        0x7DA8_0300, // v_cmpx_gt_u32 exec, v0, v1
        0xBF88_0003, // s_cbranch_execz +3
        0x7DA8_0500, // v_cmpx_gt_u32 exec, v0, v2
        0xBF89_FFFC, // s_cbranch_execnz -4
        0xBF80_0000, // s_nop
        0xBEFE_0300, // s_mov_b32 exec_lo, s0
        0x7E02_0302,
        0xBF81_0000,
    ]);
    assert_eq!(runs, [Cond::ALWAYS]);
}

/// The same loop, which the whole wave leaves as well when `s4 == 3`, for a
/// line of its own before the common end. A lane that left behind that branch
/// was in the mask of its last turn, and is not in that of the wave's.
#[test]
fn a_lane_gone_in_an_earlier_turn_is_not_in_the_last_ones_mask() {
    let runs = of_moves(&[
        0xBE80_037E, // s_mov_b32 s0, exec_lo
        0x7DA8_0300, // v_cmpx_gt_u32 exec, v0, v1
        0xBF88_0004, // s_cbranch_execz +4
        0xBF06_8304, // s_cmp_eq_u32 s4, 3
        0xBF85_0005, // s_cbranch_scc1 +5
        0x7DA8_0500, // v_cmpx_gt_u32 exec, v0, v2
        0xBF89_FFFA, // s_cbranch_execnz -6
        0xBEFE_0300, // s_mov_b32 exec_lo, s0
        0x7E02_0302,
        0xBF81_0000,
        0x7E06_0304,
        0xBF82_FFFB, // s_branch -5
    ]);
    assert_eq!(runs[0], Cond::ALWAYS);
    assert_ne!(runs[1], Cond::ALWAYS);
}

/// The lanes at the side place are those of the last turn, whether its start
/// or its end led there.
#[test]
fn a_side_place_two_lines_of_a_loop_lead_to() {
    let runs = of_moves(&[
        0xBE80_037E, // s_mov_b32 s0, exec_lo
        0xBF06_8304, // s_cmp_eq_u32 s4, 3
        0xBF85_0004, // s_cbranch_scc1 +4
        0x7DA8_0300, // v_cmpx_gt_u32 exec, v0, v1
        0xBF88_0003, // s_cbranch_execz +3
        0xBF06_8305, // s_cmp_eq_u32 s5, 3
        0xBF84_FFFA, // s_cbranch_scc0 -6
        0x7E02_0302,
        0xBEFE_0300, // s_mov_b32 exec_lo, s0
        0x7E06_0304,
        0xBF81_0000,
    ]);
    assert!(![Cond::ALWAYS, Cond::NEVER].contains(&runs[0]));
    assert_eq!(runs[1], Cond::ALWAYS);
}

/// The lines that make its address are no place where lanes do something else.
#[test]
fn an_end_too_far_for_a_branch_is_the_end() {
    let words = [
        0x7DA8_0300u32, // v_cmpx_gt_u32 exec, v0, v1
        0xBF89_0005,    // s_cbranch_execnz +5
        0xBE80_1F00,    // s_getpc_b64 s[0:1]
        0x8000_FF00,    // s_add_u32 s0, s0, 20
        20,
        0x8201_8001, // s_addc_u32 s1, s1, 0
        0xBE80_2000, // s_setpc_b64 s[0:1]
        0x7E02_0302, // v_mov_b32 v1, v2
        0xBF81_0000,
    ];
    let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let b = blocks(&code, false).unwrap();
    assert!(b.iter().flat_map(|b| &b.insts).all(|i| !i.name().starts_with("s_") || i.name().starts_with("s_cbranch")));
    let g = numbered(&b).unwrap();
    assert!(matches!(lanes(&g, &b, false).unwrap().decided[0], Decision::Lanes { .. }));
}

/// The lanes put together again after the loop are lanes that came to it, and
/// no others.
#[test]
fn a_mask_gathered_in_a_loop_has_no_lane_that_stayed_out() {
    let runs = of_moves(&[
        0xBE80_037E, // s_mov_b32 s0, exec_lo
        0x7DAA_0080, // v_cmpx_ne_u32 exec, 0, v0
        0xBF88_0008, // s_cbranch_execz +8
        0xBE82_0380, // s_mov_b32 s2, 0
        0x7D88_0300, // v_cmp_gt_u32 vcc, v0, v1
        0x8802_026A, // s_or_b32 s2, vcc_lo, s2
        0x8A7E_027E, // s_andn2_b32 exec_lo, exec_lo, s2
        0xBF89_FFFC, // s_cbranch_execnz -4
        0x887E_027E, // s_or_b32 exec_lo, exec_lo, s2
        0x7DAA_0680, // v_cmpx_ne_u32 exec, 0, v3
        0x7E02_0302,
        0xBEFE_0300, // s_mov_b32 exec_lo, s0
        0x7E06_0304,
        0xBF81_0000,
    ]);
    assert_ne!(runs[0], Cond::ALWAYS);
    assert_eq!(runs[1], Cond::ALWAYS);
}

/// `if (any lane has v0 != 0) scc = s4 == 3; else scc = false; if (!scc) v1 =
/// v2`, where the bit comes of the mask itself on the way round.
#[test]
fn a_bit_that_the_way_round_leaves_from_the_mask() {
    let runs = of_moves(&[
        0x7D8A_0080, // v_cmp_ne_u32 vcc, 0, v0
        0xBE81_3C6A, // s_and_saveexec_b32 s1, vcc_lo
        0xBF88_0002, // s_cbranch_execz +2
        0x7E06_0304,
        0xBF06_8304, // s_cmp_eq_u32 s4, 3
        0xBEFE_0301, // s_mov_b32 exec_lo, s1
        0xBF85_0001, // s_cbranch_scc1 +1
        0x7E02_0302,
        0xBF81_0000,
    ]);
    assert_eq!(runs[0], Cond::ALWAYS);
    assert_ne!(runs[1], Cond::ALWAYS);
}

/// A way for the whole wave, with two places that lead to it.
#[test]
fn a_line_two_questions_of_the_wave_lead_to_runs_for_all() {
    let runs = of_moves(&[
        0x7D8A_0080, // v_cmp_ne_u32 vcc, 0, v0
        0xBF87_0002, // s_cbranch_vccnz +2
        0x7D88_0300, // v_cmp_gt_u32 vcc, v0, v1
        0xBF86_0001, // s_cbranch_vccz +1
        0x7E02_0302,
        0x7E06_0304,
        0xBF81_0000,
    ]);
    assert_eq!(runs, [Cond::ALWAYS; 2]);
}

/// When some leave in the arm, those that went round it are in the mask as
/// well.
#[test]
fn lanes_leave_from_an_arm_while_others_wait_behind_it() {
    let runs = of_moves(&[
        0xBE80_037E, // s_mov_b32 s0, exec_lo
        0xBE81_037E, // s_mov_b32 s1, exec_lo
        0xBE82_037E, // s_mov_b32 s2, exec_lo
        0x7DAA_0080, // v_cmpx_ne_u32 exec, 0, v0
        0xBF88_0003, // s_cbranch_execz +3
        0x7DAA_0680, // v_cmpx_ne_u32 exec, 0, v3
        0x8A01_7E01, // s_andn2_b32 s1, s1, exec_lo
        0xBF84_0006, // s_cbranch_scc0 +6
        0x877E_0102, // s_and_b32 exec_lo, s2, s1
        0x7DA8_0300, // v_cmpx_gt_u32 exec, v0, v1
        0x8A01_7E01, // s_andn2_b32 s1, s1, exec_lo
        0xBF84_0002, // s_cbranch_scc0 +2
        0x877E_0102, // s_and_b32 exec_lo, s2, s1
        0xBF82_FFF4, // s_branch -12
        0xBEFE_0300, // s_mov_b32 exec_lo, s0
        0x7E02_0302,
        0xBF81_0000,
    ]);
    assert_eq!(runs, [Cond::ALWAYS]);
}

/// A mask round a loop that is what it was, for the lanes still there.
#[test]
fn a_mask_that_only_loses_the_lanes_that_leave() {
    let runs = of_moves(&[
        0xBE80_037E, // s_mov_b32 s0, exec_lo
        0xBF06_8304, // s_cmp_eq_u32 s4, 3
        0x8501_80C1, // s_cselect_b32 s1, -1, 0
        0x876A_017E, // s_and_b32 vcc_lo, exec_lo, s1
        0xBF86_0001, // s_cbranch_vccz +1
        0x7E02_0302,
        0x7DA8_0300, // v_cmpx_gt_u32 exec, v0, v1
        0x876A_017E, // s_and_b32 vcc_lo, exec_lo, s1
        0xBF89_FFFB, // s_cbranch_execnz -5
        0xBEFE_0300, // s_mov_b32 exec_lo, s0
        0x7E06_0304,
        0xBF81_0000,
    ]);
    assert_ne!(runs[0], Cond::ALWAYS);
    assert_eq!(runs[1], Cond::ALWAYS);
}

/// Whether some lane has the mask is asked of those still in the loop.
#[test]
fn a_question_for_the_wave_round_a_loop_that_lanes_leave() {
    let runs = of_moves(&[
        0xBE80_037E, // s_mov_b32 s0, exec_lo
        0x7D88_0500, // v_cmp_gt_u32 vcc, v0, v2
        0xBE81_036A, // s_mov_b32 s1, vcc_lo
        0x876A_017E, // s_and_b32 vcc_lo, exec_lo, s1
        0xBF86_0001, // s_cbranch_vccz +1
        0x7E02_0302,
        0x7DA8_0300, // v_cmpx_gt_u32 exec, v0, v1
        0x876A_017E, // s_and_b32 vcc_lo, exec_lo, s1
        0xBF89_FFFB, // s_cbranch_execnz -5
        0xBEFE_0300, // s_mov_b32 exec_lo, s0
        0x7E06_0304,
        0xBF81_0000,
    ]);
    assert_eq!(runs[1], Cond::ALWAYS);
}

/// All lanes come into the loop, those without the mask as well.
#[test]
fn a_loop_all_lanes_enter_when_one_asks_for_it() {
    let words = [
        0xBE80_037E, // s_mov_b32 s0, exec_lo
        0x7D88_0500, // v_cmp_gt_u32 vcc, v0, v2
        0xBF86_0003, // s_cbranch_vccz +3
        0x7E02_0302,
        0x7DA8_0300, // v_cmpx_gt_u32 exec, v0, v1
        0xBF89_FFFD, // s_cbranch_execnz -3
        0xBEFE_0300, // s_mov_b32 exec_lo, s0
        0x7E06_0304,
        0xBF81_0000,
    ];
    let code: Vec<u8> = words.iter().flat_map(|w: &u32| w.to_le_bytes()).collect();
    let b = blocks(&code, false).unwrap();
    let g = numbered(&b).unwrap();
    let mut l = lanes(&g, &b, false).unwrap();
    let Way::Split { when, .. } = l.way_out(0) else { panic!("no branch") };
    let atoms = l.conds.atoms(when);
    assert!(atoms.iter().all(|&a| matches!(l.atoms[a as usize], Atom::Any { .. })), "{atoms:?}");
}

/// The lanes without the mask do not run in it.
#[test]
fn lanes_that_pass_through_a_loop_do_not_run_in_it() {
    let words = [
        0xBE80_037E, // s_mov_b32 s0, exec_lo
        0x7DAA_0680, // v_cmpx_ne_u32 exec, 0, v3
        0x7E02_0302,
        0x7DA8_0300, // v_cmpx_gt_u32 exec, v0, v1
        0xBF89_FFFD, // s_cbranch_execnz -3
        0xBEFE_0300, // s_mov_b32 exec_lo, s0
        0x7E06_0304,
        0xBF81_0000,
    ];
    let code: Vec<u8> = words.iter().flat_map(|w: &u32| w.to_le_bytes()).collect();
    let b = blocks(&code, false).unwrap();
    let g = numbered(&b).unwrap();
    let l = lanes(&g, &b, false).unwrap();
    let asked = l.conds.atoms(l.runs[1][0]);
    assert!(asked.iter().any(|&a| l.atoms[a as usize] == Atom::Line { block: 0, line: 1 }), "{asked:?}");
}

/// One answer for the wave, another in each turn, while lanes leave.
#[test]
fn a_bit_of_the_wave_carried_round_a_loop() {
    let runs = of_moves(&[
        0xBE80_037E, // s_mov_b32 s0, exec_lo
        0xBF06_8305, // s_cmp_eq_u32 s5, 3
        0xBF84_0001, // s_cbranch_scc0 +1
        0x7E02_0302,
        0x7DA8_0300, // v_cmpx_gt_u32 exec, v0, v1
        0x8105_8105, // s_add_i32 s5, s5, 1
        0xBF06_8305, // s_cmp_eq_u32 s5, 3
        0xBF89_FFFA, // s_cbranch_execnz -6
        0xBEFE_0300, // s_mov_b32 exec_lo, s0
        0x7E06_0304,
        0xBF81_0000,
    ]);
    assert_ne!(runs[0], Cond::ALWAYS);
    assert_eq!(runs[1], Cond::ALWAYS);
}

/// `s1 = wqm(-1); exec = exec & s1`: all lanes, also where a word can be a number.
#[test]
fn the_quads_of_all_lanes_are_all_lanes() {
    // s_wqm_b32 s1, -1; s_and_b32 exec_lo, exec_lo, s1
    assert_eq!(of_moves(&[0xBE81_09C1, 0x877E_017E, 0x7E02_0302, 0xBF81_0000]), [Cond::ALWAYS]);
}

#[test]
fn a_line_no_lane_comes_to_is_left_out() {
    let words = [
        0xBEFE_0380u32, // s_mov_b32 exec_lo, 0
        0x7E02_0302,    // v_mov_b32 v1, v2
        0xBEFE_03C1,    // s_mov_b32 exec_lo, -1
        0x7E02_0303,    // v_mov_b32 v1, v3
        0xBF81_0000,
    ];
    let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let b = blocks(&code, false).unwrap();
    let g = numbered(&b).unwrap();
    let mut l = lanes(&g, &b, false).unwrap();
    assert_eq!(l.runs[0][1], Cond::NEVER);
    let f = crate::read::flow::flow(&b, &g, &mut l).unwrap();
    let copies = f.nodes.iter().flat_map(|n| &n.items);
    let lines: Vec<usize> = copies
        .filter_map(|i| match i {
            crate::read::flow::Item::Line { line, .. } if b[0].insts[*line].is_vector() => Some(*line),
            _ => None,
        })
        .collect();
    assert_eq!(lines, [3]);
}

/// `v_cvt_f16_f32 v13, v2` into the upper half: whether it reads `v13`.
#[test]
fn a_half_keeps_the_other_one_only_where_the_line_says_so() {
    let reads = |unused: u32| {
        let words = [0x7E00_00F9 | 13 << 17 | 10 << 9, 2 | 5 << 8 | unused << 11 | 6 << 16, 0xBF81_0000];
        let code: Vec<u8> = words.iter().flat_map(|w: &u32| w.to_le_bytes()).collect();
        let b = blocks(&code, false).unwrap();
        assert_eq!(b[0].insts[0].name(), "v_cvt_f16_f32");
        b[0].insts[0].touched.reads.contains(&Reg::vector(13))
    };
    assert!(!reads(0));
    assert!(reads(2));
}

/// A lane mask read as a number is not what the register held before it.
#[test]
fn a_mask_read_as_a_number_is_named() {
    let words = [
        0xBE80_0385, // s_mov_b32 s0, 5
        0x7DAA_0080, // v_cmpx_ne_u32 exec, 0, v0
        0xBE80_037E, // s_mov_b32 s0, exec_lo
        0x7E04_0200, // v_mov_b32 v2, s0
        0xBF81_0000,
    ];
    let code: Vec<u8> = words.iter().flat_map(|w: &u32| w.to_le_bytes()).collect();
    let b = blocks(&code, false).unwrap();
    let g = numbered(&b).unwrap();
    let mut l = lanes(&g, &b, false).unwrap();
    let uses = l.uses(0, 3);
    let s0 = Reg::scalar(0);
    assert!(!uses.regs.contains(&s0) && uses.masks.iter().any(|m| m.reg == s0), "{uses:?}");
}

/// Nobody comes to either side, and the mask behind the first is a mask all the
/// same.
#[test]
fn a_mask_joined_where_no_lane_comes_is_known() {
    let runs = of(&[
        0xBE80_037E, // s_mov_b32 s0, exec_lo
        0xBF88_0002, // s_cbranch_execz +2
        0x7E02_0302, // v_mov_b32 v1, v2
        0xBF81_0000,
        0x7DA8_0300, // v_cmpx_gt_u32 exec, v0, v1
        0xBF88_0004, // s_cbranch_execz +4
        0xBE82_037E, // s_mov_b32 s2, exec_lo
        0x7DA8_0500, // v_cmpx_gt_u32 exec, v0, v2
        0x7E02_0302, // v_mov_b32 v1, v2
        0xBEFE_0302, // s_mov_b32 exec_lo, s2
        0x8A7E_7E00, // s_andn2_b32 exec_lo, s0, exec_lo
        0xBF88_0001, // s_cbranch_execz +1
        0x7E06_0304, // v_mov_b32 v3, v4
        0xBEFE_0300, // s_mov_b32 exec_lo, s0
        0xBF81_0000,
    ]);
    assert_eq!(runs.unwrap()[0][0], Cond::ALWAYS);
}

/// In front of the inner `else` it is not back where no lane took the first arm,
/// and then the wave never passes by the second.
#[test]
fn a_mask_given_back_only_where_the_wave_goes_on_from() {
    let words = |back: u32| {
        [
            0xBE80_037E, // s_mov_b32 s0, exec_lo
            0x7DA8_0300, // v_cmpx_gt_u32 exec, v0, v1
            0xBF88_000C, // s_cbranch_execz +12
            0xBE82_0300, // s_mov_b32 s2, s0
            0xBE80_0385, // s_mov_b32 s0, 5
            0x7D88_0500, // v_cmp_gt_u32 vcc, v0, v2
            0xBE81_3C6A, // s_and_saveexec_b32 s1, vcc_lo
            0xBF88_0002, // s_cbranch_execz +2
            0x7E02_0302, // v_mov_b32 v1, v2
            back,
            0x8A7E_7E01, // s_andn2_b32 exec_lo, s1, exec_lo
            0xBF88_0002, // s_cbranch_execz +2
            0x7E06_0304, // v_mov_b32 v3, v4
            0xBE80_0302, // s_mov_b32 s0, s2
            0xBEFE_0301, // s_mov_b32 exec_lo, s1
            0x8A7E_7E00, // s_andn2_b32 exec_lo, s0, exec_lo
            0xBF88_0001, // s_cbranch_execz +1
            0x7E02_0302, // v_mov_b32 v1, v2
            0xBF81_0000,
        ]
    };
    let runs = of(&words(0xBE80_0302)).unwrap(); // s_mov_b32 s0, s2
    assert_eq!(runs[0][0], Cond::ALWAYS);
    // Not given back at the end of the first arm either: no mask.
    assert!(of(&words(0xBF80_0000)).is_err());
}

/// Each lane leaves with its bit set, so all that came in go on.
#[test]
fn a_mask_that_every_lane_leaves_a_loop_with() {
    let runs = of(&[
        0xBE80_0380, // s_mov_b32 s0, 0
        0x7D88_0300, // v_cmp_gt_u32 vcc, v0, v1
        0x7E00_0301, // v_mov_b32 v0, v1
        0x8800_006A, // s_or_b32 s0, vcc_lo, s0
        0x8A7E_007E, // s_andn2_b32 exec_lo, exec_lo, s0
        0xBF89_FFFB, // s_cbranch_execnz -5
        0x887E_007E, // s_or_b32 exec_lo, exec_lo, s0
        0x7E04_0301, // v_mov_b32 v2, v1
        0xBF81_0000,
    ]);
    assert_eq!(runs.unwrap()[2][1], Cond::ALWAYS);
}

/// In a program too large for the way there, the block that all come to stands
/// for it.
#[test]
fn a_long_way_that_all_lanes_come_by_is_one_condition() {
    let many = 70;
    let mut words: Vec<u32> = (0..many).flat_map(|k| [0xBF06_8001 + k, 0xBF85_0000 + 2 * (many - k) - 1]).collect(); // s_cmp_eq_u32 s, 0; s_cbranch_scc1
    words.extend([
        0xBF81_0000,
        0xBF07_8000, // s_cmp_lg_u32 s0, 0
        0xBF84_0001, // s_cbranch_scc0 +1
        0x7E04_0301, // v_mov_b32 v2, v1
        0xBF81_0000,
    ]);
    let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let b = blocks(&code, false).unwrap();
    let g = numbered(&b).unwrap();
    let at = b.iter().position(|b| b.insts.first().is_some_and(|x| x.name() == "s_cmp_lg_u32")).unwrap();
    let mut l = Lanes::new(&g, &b, 1);
    l.settle().unwrap();
    assert!(l.conds.larger(l.reach[at], LONG));
    let mut l = Lanes::new(&g, &b, 1);
    l.anew = true;
    l.settle().unwrap();
    assert_eq!((l.reach[at], l.facts[at]), (l.atom(Atom::Here { block: at }), l.reach[at]));
    // Behind it only its own question is asked.
    let Way::Split { when, .. } = l.way_out(at) else { panic!("no question") };
    assert!(!l.conds.larger(when, 1));
}
