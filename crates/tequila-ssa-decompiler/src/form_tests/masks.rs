//! Masks of lanes that become questions of one lane.

use super::*;

const VCC: u32 = 106;

/// `bool c = false; if (id < 9) c = id == 3; x = c ? id : 7`: the lanes that
/// go round the branch have no answer to its question, and need none.
#[test]
fn a_question_that_some_lanes_never_come_to() {
    let lines = [
        s1("s_mov_b32", VCC, 128),
        s1("s_mov_b32", 20, EXEC),
        only("v_cmpx_gt_u32", 128 + 9, 0),
        jump("s_cbranch_execz", 1),
        only("v_cmp_eq_u32", 128 + 3, 0),
        s1("s_mov_b32", EXEC, 20),
        v2("v_cndmask_b32", 2, 128 + 7, 0),
    ];
    let text = read(&writes(&lines), vec![out()]).unwrap();
    has(&text, &["bool v0 = thread.x < 9;", "j0 = thread.x == 3;", "v0 && j0 ? thread.x : 7"]);
}

/// `uint x; if (group != 0) x = 5; return group != 0 ? x : 0;`: a scalar
/// register that nobody filled is empty. One that is read on every way is not
/// taken for it.
#[test]
fn a_register_that_only_one_way_fills() {
    let set = [compare("s_cmp_eq_u32", 4, 128), jump("s_cbranch_scc1", 1), s1("s_mov_b32", 30, 128 + 5)];
    let take = v1("v_mov_b32", 2, 30);
    let asked = [v1("v_mov_b32", 2, 128), compare("s_cmp_eq_u32", 4, 128), jump("s_cbranch_scc1", 1), take.clone()];
    let text = |rest: &[Vec<u32>]| read(&writes(&[&set[..], rest].concat()), vec![out()]);
    has(&text(&asked).unwrap(), &["5"]);
    assert_eq!(text(&[take]).unwrap_err().name(), "a scalar register read before it is written");
}

/// `if (id < 9) x = any(id == 3) ? 1 : 0`: the question goes to the wave, but
/// not before each lane has its answer.
#[test]
fn a_count_waits_for_the_answers_it_counts() {
    let lines = [
        v1("v_mov_b32", 2, 128),
        only("v_cmp_gt_u32", 128 + 9, 0),
        s1("s_and_saveexec_b32", 20, VCC),
        v1("v_mov_b32", 3, V),
        only("v_cmp_eq_u32", 128 + 3, 0),
        s2("s_and_b32", 5, VCC, EXEC),
        s1("s_bcnt1_i32_b32", 5, 5),
        s2("s_cselect_b32", 5, 129, 128),
        v1("v_mov_b32", 2, 5),
        s1("s_mov_b32", EXEC, 20),
    ];
    let text = read(&writes(&lines), vec![out()]).unwrap();
    has(&text, &["thread.x < 9", "thread.x == 3"]);
}

/// Of the wave's sum of a number of two words the low word is a sum of words.
/// `reads`: which word the program reads.
fn long_sum(reads: u32) -> Result<String, Refused> {
    let eights = [[1, 0, 3, 2, 5, 4, 7, 6], [2, 2, 0, 0, 6, 6, 4, 4], [4, 4, 4, 4, 0, 0, 0, 0u32]];
    let lanes = |w: [u32; 8]| w.iter().enumerate().fold(0, |s, (n, l)| s | l << (3 * n)) << 8;
    let mut lines = vec![
        s1("s_or_saveexec_b32", 20, 128 + 65),
        v1("v_mov_b32", 3, 128),
        v1("v_mov_b32", 4, 128),
        vec![0xD501_0003, (V + 3) | V << 9 | 20 << 18],
        vec![0xD501_0004, (V + 4) | (128 + 5) << 9 | 20 << 18],
    ];
    let add = || [v3("v_add_co_u32", 3 | VCC << 8, V + 5, V + 3, 0, None), v2("v_add_co_ci_u32", 4, V + 6, 4)];
    let steps = eights.map(|e| (0xE9, lanes(e))).into_iter().chain([(0xFA, 0xFF08_0000 | 0x140 << 8)]);
    for (how, more) in steps {
        lines.extend([5, 6].map(|d| [v1("v_mov_b32", d, how), vec![more | (d - 2)]].concat()));
        lines.extend(add());
    }
    lines.extend([5, 6].map(|d| v3("v_permlanex16_b32", d, V + d - 2, 128, 128, None)));
    lines.extend(add());
    lines.extend([5, 6].map(|d| v3("v_readlane_b32", d, V + d - 2, 128, 0, None)));
    lines.extend([s1("s_mov_b32", EXEC, 20), v1("v_mov_b32", 2, reads)]);
    read(&writes(&lines), vec![out()])
}

#[test]
fn a_sum_of_two_words_is_a_sum_of_its_low_words() {
    has(&long_sum(5).unwrap(), &["WaveActiveSum(thread.x)"]);
    assert!(long_sum(6).unwrap_err().to_string().contains("leaves over"));
}

/// `WaveActiveBallot(id == 3).x`: a mask read as a number, where all its lanes
/// are. In a branch it still has the lanes that did not come along.
#[test]
fn a_mask_read_as_a_number_is_a_ballot() {
    let (asked, read_it) = (only("v_cmp_eq_u32", 128 + 3, 0), v1("v_mov_b32", 2, VCC));
    has(&stored(&[asked.clone(), read_it.clone()]), &["WaveActiveBallot(thread.x == 3).x"]);
    let lines = [
        v1("v_mov_b32", 2, 128),
        asked,
        s1("s_mov_b32", 20, EXEC),
        only("v_cmpx_gt_u32", 128 + 9, 0),
        read_it,
        s1("s_mov_b32", EXEC, 20),
    ];
    let why = read(&writes(&lines), vec![out()]).unwrap_err().to_string();
    assert!(why.contains("where some of its lanes are elsewhere"), "{why}");
}
