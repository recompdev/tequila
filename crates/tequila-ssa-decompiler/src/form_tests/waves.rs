//! One operation over the wave, folded lane by lane.

use super::*;

const SAVED: u32 = 20;

/// Every lane on, `start` for those that were off, and the steps to one number
/// for all, in `v3`.
fn folded(name: &str, start: u32) -> Vec<Vec<u32>> {
    let eights = [[1, 0, 3, 2, 5, 4, 7, 6], [2, 2, 0, 0, 6, 6, 4, 4], [4, 4, 4, 4, 0, 0, 0, 0u32]];
    let lanes = |w: [u32; 8]| w.iter().enumerate().fold(0, |s, (n, l)| s | l << (3 * n)) << 8;
    let step = |how, more: u32| [v2(name, 3, how, 3), vec![more | 3]].concat();
    let mut lines = vec![s1("s_or_saveexec_b32", SAVED, 193), vec![0xD501_0003, start | V << 9 | SAVED << 18]];
    lines.extend(eights.map(|e| step(0xE9, lanes(e))));
    lines.push(step(0xFA, 0xFF08_0000 | 0x140 << 8));
    lines.push(v3("v_permlanex16_b32", 4, V + 3, 128, 128, None));
    lines.push(v2(name, 3, V + 4, 3));
    lines
}

/// The number of the first lane, and the lanes as they were.
fn given() -> Vec<Vec<u32>> {
    vec![v3("v_readlane_b32", 5, V + 3, 128, 0, None), s1("s_mov_b32", EXEC, SAVED)]
}

/// `group.x == 0 ? WaveActiveMin(x) : WaveActiveMax(x)`: one end for both.
pub(super) fn folds() -> Vec<Vec<u32>> {
    let (least, most) = (folded("v_min_u32", 193), folded("v_max_u32", 128));
    let words = |l: &[Vec<u32>]| l.iter().map(Vec::len).sum::<usize>() as i16;
    let start = [compare("s_cmp_eq_u32", 4, 128), jump("s_cbranch_scc0", words(&least) + 1)];
    let over = jump("s_branch", words(&most));
    [start.to_vec(), least, vec![over], most, given(), vec![v1("v_mov_b32", 2, 5)]].concat()
}

#[test]
fn two_folds_that_share_their_end() {
    let text = read(&writes(&folds()), vec![out()]).unwrap();
    has(&text, &["WaveActiveMin(thread.x)", "WaveActiveMax(thread.x)"]);
}

#[test]
fn a_sum_of_halves_over_the_wave() {
    let lines = [folded("v_add_f16", 128), given(), vec![v1("v_cvt_f32_f16", 2, 5)]].concat();
    let text = read(&writes(&lines), vec![out()]).unwrap();
    has(&text, &["WaveActiveSum(asfloat16("]);
}

/// `(float)WaveActiveSum(x)` of a number of 64 bits, whose high word is `high`:
/// both words are moved, then added as one.
fn sum_of_doubles(high: u32) -> Vec<Vec<u32>> {
    let eights = [[1, 0, 3, 2, 5, 4, 7, 6], [2, 2, 0, 0, 6, 6, 4, 4], [4, 4, 4, 4, 0, 0, 0, 0u32]];
    let lanes = |w: [u32; 8]| w.iter().enumerate().fold(0, |s, (n, l)| s | l << (3 * n)) << 8;
    let both = |line: &dyn Fn(u32) -> Vec<u32>| vec![line(0), line(1)];
    let chosen = |k: u32| vec![0xD501_0008 + k, V + 8 + k | (V + 6 + k) << 9 | SAVED << 18];
    let add = || v3("v_add_f64", 8, V + 10, V + 8, 0, None);
    let step = |how, more: u32| [both(&|k| [v1("v_mov_b32", 10 + k, how), vec![more | 8 + k]].concat()), vec![add()]].concat();
    let mut lines = vec![v1("v_mov_b32", 6, 128), [v1("v_mov_b32", 7, 255), vec![high]].concat()];
    lines.push(s1("s_or_saveexec_b32", SAVED, 193));
    lines.extend(both(&|k| v1("v_mov_b32", 8 + k, 128)));
    lines.extend(both(&chosen));
    lines.extend(eights.iter().flat_map(|e| step(0xE9, lanes(*e))));
    lines.extend(step(0xFA, 0xFF08_0000 | 0x140 << 8));
    lines.extend(both(&|k| v3("v_permlanex16_b32", 10 + k, V + 8 + k, 128, 128, None)));
    lines.push(add());
    lines.extend(both(&|k| v3("v_readlane_b32", 6 + k, V + 8 + k, 128, 0, None)));
    lines.extend(both(&|k| s1("s_mov_b32", 8 + k, 6 + k)));
    lines.push(s1("s_mov_b32", EXEC, SAVED));
    lines.push(v1("v_cvt_f32_f64", 2, 8));
    lines
}

#[test]
fn lanes_counted_as_a_sum_of_ones_with_64_bits() {
    let text = read(&writes(&sum_of_doubles(0x3FF0_0000)), vec![out()]).unwrap();
    has(&text, &["WaveActiveSum(1.0)"]);
    // Of another number the sum has more digits than 32 bits hold.
    let other = read(&writes(&sum_of_doubles(0x3FF1_0000)), vec![out()]);
    assert!(other.unwrap_err().to_string().contains("a sum over the wave with 64 bits"));
}

/// The console takes as many bits of the lane's number as the wave needs. A
/// number that has no more says nothing of it.
#[test]
fn the_number_of_a_read_lane_comes_round() {
    let lane = |more: &[Vec<u32>], from: u32| {
        let lines = [more.to_vec(), vec![v3("v_readlane_b32", 5, V, from, 0, None), v1("v_mov_b32", 2, 5)]].concat();
        read(&writes(&lines), vec![out()]).unwrap()
    };
    has(&lane(&[], 4), &["WaveReadLaneAt(thread.x, group.x & 31)"]);
    has(&lane(&[s2("s_and_b32", 6, 4, 128 + 15)], 6), &["WaveReadLaneAt(thread.x, group.x & 15)"]);
}
