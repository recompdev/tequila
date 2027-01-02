//! Whole numbers of 64 bits in two registers.

use super::*;

/// `(group.x | group.x << 32) >> by`, its low word.
fn shifted(by: u32) -> String {
    let lines = [
        s1("s_mov_b32", 6, 4),
        s1("s_mov_b32", 7, 4),
        s2("s_lshr_b64", 8, 6, by),
        v1("v_mov_b32", 2, 8),
    ];
    read(&writes(&lines), vec![out()]).unwrap()
}

#[test]
fn a_shift_takes_bits_from_the_other_word() {
    has(&shifted(128 + 8), &["group.x >> 8", "group.x << 24"]);
    has(&shifted(128 + 40), &["group.x >> 8"]);
    // By a number nobody knows: 32 more and the other word is the answer.
    has(&shifted(4), &["group.x & 32", "group.x << 1"]);
}

#[test]
fn two_numbers_are_in_order_by_their_high_words_first() {
    let lines = [
        v1("v_mov_b32", 4, 4),
        v1("v_mov_b32", 5, V),
        v1("v_mov_b32", 6, V),
        v1("v_mov_b32", 7, 4),
        only("v_cmp_lt_u64", V + 4, 6),
        v2("v_cndmask_b32", 2, 128 + 7, 0),
    ];
    let text = read(&writes(&lines), vec![out()]).unwrap();
    has(&text, &["thread.x < group.x ||", "thread.x == group.x && group.x < thread.x"]);
}
