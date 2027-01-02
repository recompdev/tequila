//! Small programs of masks, as the compiler lays them out.

use super::super::super::blocks::blocks;
use super::*;

const VCC: u32 = 106;
const ALL_ONES: u32 = 193;
const RUNS: u32 = EXEC as u32;
const LIVE: u32 = 4;

fn one(op: u32, to: u32, from: u32) -> u32 {
    0xBE80_0000 | to << 16 | op << 8 | from
}

fn two(op: u32, to: u32, a: u32, b: u32) -> u32 {
    0x8000_0000 | op << 23 | to << 16 | b << 8 | a
}

fn keep(to: u32, from: u32) -> u32 {
    one(0x04, to, from)
}

fn wide() -> u32 {
    one(0x0A, RUNS, RUNS)
}

fn and(to: u32, a: u32, b: u32) -> u32 {
    two(0x0F, to, a, b)
}

fn and_not(to: u32, a: u32, b: u32) -> u32 {
    two(0x15, to, a, b)
}

const END: u32 = 0xBF81_0000;

/// What is left of a program: each line's name and operands.
fn left(code: &[u32]) -> Result<Vec<String>, String> {
    of(code, false)
}

fn of(code: &[u32], kills: bool) -> Result<Vec<String>, String> {
    let bytes: Vec<u8> = code.iter().chain([&END]).flat_map(|w| w.to_le_bytes()).collect();
    let mut b = blocks(&bytes, true).unwrap();
    crate::read::spills::unspill(&mut b).unwrap();
    drop_live_mask(&mut b, true, kills).map_err(|e| e.name())?;
    let line = |i: &Inst| match &i.fields {
        Fields::Sop { dst, src, .. } => format!("{} {dst:?} {src:?}", i.name()),
        Fields::Helper { of, dst } => format!("helper {dst:?} {of:?}"),
        f => format!("{f:?}"),
    };
    Ok(b.iter().flat_map(|b| &b.insts).map(line).collect())
}

#[test]
fn a_fold_over_live_lanes_is_one_over_all() {
    let with = left(&[keep(LIVE, RUNS), wide(), and(8, LIVE, 10), and(RUNS, RUNS, LIVE)]).unwrap();
    let plain = left(&[keep(LIVE, RUNS), wide(), and(8, ALL_ONES, 10)]).unwrap();
    assert_eq!(with, plain);
}

#[test]
fn a_copy_holds_the_mask_until_something_else_is_there() {
    let code = |last| [keep(LIVE, RUNS), wide(), keep(6, LIVE), keep(LIVE, 10), and(8, last, 12)];
    let copied = left(&code(6)).unwrap();
    assert!(copied[4].contains("Const(193)"), "{copied:?}");
    let other = left(&code(LIVE)).unwrap();
    assert!(!other[4].contains("Const(193)"), "{other:?}");
}

/// `v_writelane_b32 v5, s[from], lane` and back into `s[to]`.
fn put(lane: u32, from: u32) -> [u32; 2] {
    [0xD761_0005, 128 + lane << 9 | from]
}

fn take(to: u32, lane: u32) -> [u32; 2] {
    [0xD760_0000 | to, 128 + lane << 9 | 256 + 5]
}

#[test]
fn a_mask_kept_in_the_lanes_of_a_register_is_the_mask_when_it_comes_back() {
    let code = |high| [&[keep(LIVE, RUNS), wide()], &put(0, LIVE)[..], &put(1, LIVE + 1), &[keep(LIVE, 10)], &take(6, 0), &take(7, high), &[and(8, 6, 12)]].concat();
    let back = left(&code(1)).unwrap();
    assert!(back.last().unwrap().contains("Const(193)"), "{back:?}");
    // The first half twice is no mask.
    let twice = left(&code(0)).unwrap();
    assert!(!twice.last().unwrap().contains("Const(193)"), "{twice:?}");
}

#[test]
fn a_question_about_helpers_stays() {
    let seen = left(&[keep(LIVE, RUNS), wide(), and_not(VCC, RUNS, LIVE)]).unwrap();
    assert!(seen[2].starts_with("helper"), "{seen:?}");
}

#[test]
fn a_program_that_asks_no_neighbour_is_left_alone() {
    let code = [keep(LIVE, RUNS), and(8, LIVE, 10)];
    assert!(!left(&code).unwrap()[1].contains("Const"));
}

#[test]
fn another_use_of_the_mask_is_refused() {
    let or = two(0x11, 8, LIVE, 10);
    let why = left(&[keep(LIVE, RUNS), wide(), or]).unwrap_err();
    assert_eq!(why, "the mask of live pixels in a line of another kind");
}

/// `s_cbranch_scc0` over `n` words.
fn unless(n: u32) -> u32 {
    0xBF84_0000 | n
}

/// `exp null off, off, off, off done vm`.
const NOTHING: [u32; 2] = [0xF800_1890, 0];

#[test]
fn a_pixel_thrown_away_leaves_the_mask() {
    let kill = [keep(LIVE, RUNS), wide(), and_not(LIVE, LIVE, 10), unless(3), keep(8, LIVE), keep(9, 11), END];
    let seen = of(&[&kill[..], &NOTHING].concat(), true).unwrap();
    assert!(seen[2].starts_with("Kill { mask: Scalar { code: 10"), "{seen:?}");
    // No branch behind it, and its own copies of the mask are the mask.
    assert!(seen[3].starts_with("s_mov_b64") && seen[3].contains("Const(193)"), "{seen:?}");
}

#[test]
fn what_dead_pixels_do_is_refused_and_so_is_a_kill_nobody_told_of() {
    let mut code = vec![keep(LIVE, RUNS), and_not(LIVE, LIVE, 10), unless(2), keep(9, 11), END, keep(12, 14)];
    assert_eq!(of(&code, true).unwrap_err(), "a way for dead pixels that does something");
    code.truncate(5);
    code[2] = keep(12, 14);
    assert_eq!(of(&code[..3], false).map(|s| s.len()), Ok(3));
    assert_eq!(of(&code[2..3], true).unwrap_err(), "a pixel thrown away in a way the reader does not know");
    let wide = [&[keep(LIVE, RUNS), wide()], &code[1..3]].concat();
    assert_eq!(of(&wide, false).unwrap_err(), "pixels thrown away that the record does not tell of");
}

/// `if (a) {} else {}`: the lanes of the branch are kept in a copy of the mask.
#[test]
fn the_other_side_of_a_branch_throws_no_pixel_away() {
    let sides = [keep(LIVE, RUNS), keep(12, RUNS), and(RUNS, RUNS, 10), and_not(RUNS, 12, RUNS), keep(RUNS, 12)];
    let seen = of(&[&sides[..], &[and_not(LIVE, LIVE, 14), unless(1), END]].concat(), true).unwrap();
    let kills: Vec<usize> = (0..seen.len()).filter(|&k| seen[k].starts_with("Kill")).collect();
    assert!(seen[3].starts_with("s_andn2_b64") && seen[3].contains("Const(193)"), "{seen:?}");
    assert!(kills == [5] && seen[5].contains("code: 14"), "{seen:?}");
}
