//! Arrays a program holds behind its code.

use super::*;
use crate::read::gfx10::opcodes::{GLOBAL, SOP2};

const LITERAL: u32 = 255;
const END: u32 = 0xBF81_0000;
/// Marks the word that gets the way from the code to its arrays.
const PLACE: u32 = 0xABCD;

fn s2(name: &str, d: u32, a: u32, b: u32) -> Vec<u32> {
    vec![0x8000_0000 | op(SOP2, name) << 23 | d << 16 | b << 8 | a]
}

/// Reads into `to` the word `at` bytes behind the code's end plus the group's
/// column, of `most` at most where given, moved up by `by`.
fn read_at(at: u32, by: u32, most: Option<u32>, to: u32) -> Vec<Vec<u32>> {
    vec![
        most.map_or_else(|| s1("s_mov_b32", 6, 4), |m| s2("s_min_u32", 6, 4, 128 + m)),
        s1("s_mov_b32", 7, 128),
        s2("s_lshl_b64", 6, 6, 128 + by),
        s1("s_getpc_b64", 8, 0),
        [s2("s_add_u32", 8, 8, LITERAL), vec![PLACE << 16 | at]].concat(),
        s2("s_addc_u32", 9, 9, 128),
        s2("s_add_u32", 6, 6, 8),
        s2("s_addc_u32", 7, 7, 9),
        load("s_load_dword", to, 6, 0, NULL),
    ]
}

fn with_words(reads: &[Vec<Vec<u32>>], words: &[u32]) -> Result<String, Refused> {
    let mut lines = reads.concat();
    lines.push(v1("v_mov_b32", 2, 20));
    if reads.len() > 1 {
        lines.push(v2("v_add_nc_u32", 2, 21, 2));
    }
    let mut n = native(&writes(&lines), vec![out()]);
    let mut code: Vec<u32> = n.code.chunks(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect();
    let first = 4 * (code.len() as u32 + 1);
    for (k, word) in code.iter_mut().enumerate().filter(|w| *w.1 >> 16 == PLACE) {
        // The line that asked for its place ends one word before.
        *word = first + (*word & 0xFFFF) - 4 * (k as u32 - 1);
    }
    code.push(words.len() as u32);
    code.extend(words);
    code.push(END);
    n.code = code.iter().flat_map(|w| w.to_le_bytes()).collect();
    let p = clean(&n)?;
    crate::clean::check::check(&p).unwrap();
    Ok(print(&p, &Names::default()).unwrap())
}

#[test]
fn an_array_behind_the_code_is_a_static_const() {
    let text = with_words(&[read_at(4, 3, None, 20)], &[1, 2, 3, 4]).unwrap();
    has(&text, &["static const uint2 k0[2] =\n{\n    { 1, 2 },\n    { 3, 4 },\n};", "].y"]);
}

#[test]
fn two_arrays_are_apart_where_no_read_leaves_the_first() {
    let words = [1, 2, 3, 4, 5, 6];
    let text = with_words(&[read_at(0, 2, Some(1), 20), read_at(8, 3, None, 21)], &words).unwrap();
    has(&text, &["static const uint k0[2] =", "static const uint2 k1[2] ="]);
    // Any index: it may be one of the second's, counted from the first.
    let text = with_words(&[read_at(0, 2, None, 20), read_at(8, 3, None, 21)], &words).unwrap();
    has(&text, &["static const uint k0[6] ="]);
    assert!(!text.contains("k1"), "{text}");
}

#[test]
fn an_array_of_halves_is_read_by_its_words() {
    let mut read = read_at(2, 1, None, 20);
    // In place of the scalar load; the same in all lanes.
    let half = vec![0xDC00_0000 | op(GLOBAL, "global_load_ushort") << 18 | 2 << 14, 3 << 24 | NULL << 16 | 6];
    read.splice(8.., [v1("v_mov_b32", 6, 6), v1("v_mov_b32", 7, 7), half, v1("v_readfirstlane_b32", 20, V + 3)]);
    let text = with_words(&[read], &[0x3C00_4000, 0x4200_0000]).unwrap();
    // The array starts at the second half of its first word.
    has(&text, &["static const uint k0[2] =", "group.x + 1", ">> 1]", "& 1) << 4) & 65535"]);
}

#[test]
fn a_read_of_the_code_itself_is_refused() {
    assert!(with_words(&[read_at(64, 2, None, 20)], &[1, 2]).is_err());
}

/// The compiler takes a register for a half while the high word of an address
/// is still in it. The other half is nobody's, unless somebody reads it.
#[test]
fn a_half_written_over_the_high_word_of_an_address() {
    let with = |last: Vec<u32>| {
        let lines = [s1("s_getpc_b64", 8, 0), v1("v_mov_b32", 3, 9), v1("v_cvt_f16_f32", 3, V), last];
        read(&writes(&lines), vec![out()])
    };
    has(&with(v1("v_cvt_f32_f16", 2, V + 3)).unwrap(), &["asuint("]);
    let low = v2("v_and_b32", 2, 255, 3).into_iter().chain([0xFFFF]).collect();
    has(&with(low).unwrap(), &["65535"]);
    let why = with(v1("v_mov_b32", 2, V + 3)).unwrap_err();
    assert_eq!(why.name(), "a descriptor or an address read as a number");
}

/// One lane's word of an address, whose answer goes nowhere, is what a ray
/// query leaves of its walk: nobody reads it.
#[test]
fn a_word_of_an_address_that_one_lane_reads_for_nobody() {
    let with = |mask: u32| {
        let half = [v1("v_mov_b32", 3, 9), v1("v_cvt_f16_f32", 3, V), v1("v_readfirstlane_b32", 20, V + 3)];
        let lines = [vec![s1("s_getpc_b64", 8, 0)], half.to_vec(), vec![v1("v_mov_b32", 4, mask), v2("v_and_b32", 2, 20, 4)]].concat();
        read(&writes(&lines), vec![out()])
    };
    // No bit of the answer is kept, or the first six.
    has(&with(128).unwrap(), &["Store"]);
    assert_eq!(with(128 + 63).unwrap_err().name(), "a descriptor or an address read as a number");
}

/// `group.x == 0 ? t + i : &t[4] + i`, and one read: from the later place the
/// other one is some elements below zero.
#[test]
fn a_place_in_front_of_another_one_is_below_it() {
    for places in [[4, 20], [20, 4]] {
        let [one, other] = places.map(|at| {
            let mut lines = read_at(at, 2, None, 20);
            lines.pop();
            lines
        });
        let words = |l: &[Vec<u32>]| l.iter().map(Vec::len).sum::<usize>() as i16;
        let start = vec![compare("s_cmp_eq_u32", 4, 128), jump("s_cbranch_scc0", words(&one) + 1)];
        let read = load("s_load_dword", 20, 6, 0, NULL);
        let lines = [start, one, vec![jump("s_branch", words(&other))], other, vec![read]].concat();
        let text = with_words(&[lines], &[1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
        assert!(text.contains("k0[") && !text.contains("0x3fff") && !text.contains("107374"), "{text}");
    }
}
