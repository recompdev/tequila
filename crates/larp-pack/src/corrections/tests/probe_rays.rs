// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
use super::super::probe_rays;
use crate::corrections::build::{Build, bytes, whole};
use crate::corrections::run::{Memory, run};
use tequila_ssa_decompiler::{clean::*, improve::improve};

const LANES: u32 = 32;

fn finish(b: Build) -> Clean {
    let mut p = b.finish();
    improve(&mut p).unwrap();
    p
}

/// The byte of a lane's word.
fn own_word(b: &mut Build) -> Address {
    let (lane, four) = (b.input(Input::ThreadInGroup(0), Ty::U32), b.u32(4));
    bytes(b.make(Op::IntMul, Ty::U32, &[lane, four]), 0)
}

/// Each lane stores the word of a ray, from the one of the root constant on.
fn sort(above: u32) -> Clean {
    let mut b = Build::new([LANES, 1, 1]);
    let to = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 1 });
    let first = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32);
    let lane = b.input(Input::ThreadInGroup(0), Ty::U32);
    let [seven, rays, above] = [7, 127, above].map(|n| b.u32(n));
    let thread = b.make(Op::IntAdd, Ty::U32, &[first, lane]);
    let ray = b.make(Op::And, Ty::U32, &[thread, rays]);
    let probe = b.make(Op::ShiftRight, Ty::U32, &[thread, seven]);
    let ray = b.make(Op::ShiftLeft, Ty::U32, &[ray, above]);
    let word = b.make(Op::Or, Ty::U32, &[ray, probe]);
    let at = own_word(&mut b);
    b.store(whole(to), at, word);
    finish(b)
}

/// What a reader asks before it takes a word for one of a probe.
#[derive(Clone, Copy, PartialEq)]
enum Asks {
    Nothing,
    /// Whether the kind is one of pixels, or whether it is none.
    Pixels,
    Probes,
}

/// Each lane stores the place that its word names, or both numbers of a pixel.
fn take(asks: Asks, rays: u32) -> Clean {
    let mut b = Build::new([LANES, 1, 1]);
    let from = b.resource(Class::Read, Shape::Bytes, Bound::Root { slot: 1 });
    let to = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 2 });
    let kind = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32);
    b.p.values[kind.0 as usize].uniform = true;
    let (count, lane) = (b.input(Input::RootConstant { slot: 0, word: 1 }, Ty::U32), b.input(Input::ThreadInGroup(0), Ty::U32));
    let [none, low, sixteen, rays, minus, two] = [0, 65_535, 16, rays, 4u32.wrapping_neg(), 2].map(|n| b.u32(n));
    let at = own_word(&mut b);
    let (probe, ray) = (b.join(none), b.join(none));
    let more = b.less(lane, count);
    b.choose(
        more,
        |b| {
            let word = b.load(whole(from), at, Ty::U32);
            let above = b.make(Op::ShiftRight, Ty::U32, &[word, sixteen]);
            let below = b.make(Op::And, Ty::U32, &[low, word]);
            b.line(Stmt::Set(probe, below));
            b.line(Stmt::Set(ray, above));
        },
        |_| {},
    );
    let (probe, ray) = (b.read(probe), b.read(ray));
    let place = |b: &mut Build| {
        let first = b.make(Op::ShiftLeft, Ty::U32, &[probe, rays]);
        let place = b.make(Op::IntAdd, Ty::U32, &[first, ray]);
        b.store(whole(to), at, place);
    };
    let pixel = |b: &mut Build| {
        let of = b.u32(100_000);
        let row = b.make(Op::IntMul, Ty::U32, &[ray, of]);
        let both = b.make(Op::IntAdd, Ty::U32, &[row, probe]);
        b.store(whole(to), at, both);
    };
    if asks == Asks::Nothing {
        place(&mut b);
    } else {
        let number = b.make(Op::IntAdd, Ty::U32, &[kind, minus]);
        let probes = b.less(two, number);
        if asks == Asks::Probes {
            b.choose(probes, place, pixel);
        } else {
            let pixels = b.make(Op::BoolNot, Ty::BOOL, &[probes]);
            b.choose(pixels, pixel, place);
        }
    }
    finish(b)
}

/// The words of 32 rays, and what a reader of the kind makes of words.
fn sorted(p: &Clean, first: u32) -> Vec<u32> {
    let mut memory = Memory { buffers: vec![vec![0; 32]], root: vec![vec![first, 0]], ..Default::default() };
    run(p, [1; 3], &mut memory).unwrap();
    memory.buffers.remove(0)
}

fn taken(p: &Clean, kind: u32, words: Vec<u32>) -> Vec<u32> {
    let mut memory = Memory { buffers: vec![words, vec![0; 32]], root: vec![vec![kind, LANES]], ..Default::default() };
    run(p, [1; 3], &mut memory).unwrap();
    memory.buffers.remove(1)
}

fn repaired(p: &Clean, repair: fn(&mut Clean) -> bool) -> Clean {
    let mut p = p.clone();
    assert!(repair(&mut p));
    check::check(&p).unwrap();
    p
}

/// The first rays of a probe, by its number.
const PROBES: [(u32, bool); 6] = [(0, true), (57_599, true), (65_535, true), (65_536, false), (129_599, false), (230_399, false)];

#[test]
fn a_list_names_the_rays_of_every_probe_at_4k() {
    let title = sort(16);
    let ours = repaired(&title, probe_rays::list);
    for asks in [Asks::Nothing, Asks::Pixels, Asks::Probes] {
        let old = take(asks, 7);
        let new = repaired(&old, if asks == Asks::Nothing { probe_rays::list } else { probe_rays::hit });
        for (probe, right) in PROBES {
            for ray in [0, 96] {
                let first = probe * 128 + ray;
                let want: Vec<u32> = (first..first + LANES).collect();
                assert_eq!(taken(&old, 7, sorted(&title, first)) == want, right, "{probe}");
                assert_eq!(taken(&new, 7, sorted(&ours, first)), want, "{probe}");
            }
        }
    }
}

#[test]
fn a_word_of_pixels_stays_as_it_is() {
    let words: Vec<u32> = (0..LANES).map(|n| (3_839 - n) | (2_159 - n) << 16).collect();
    let want: Vec<u32> = (0..LANES).map(|n| (2_159 - n) * 100_000 + 3_839 - n).collect();
    for asks in [Asks::Pixels, Asks::Probes] {
        let old = take(asks, 7);
        let new = repaired(&old, probe_rays::hit);
        for kind in [4, 5, 6] {
            assert_eq!(taken(&old, kind, words.clone()), want);
            assert_eq!(taken(&new, kind, words.clone()), want);
        }
    }
}

#[test]
fn a_program_with_another_word_is_refused() {
    let refused = |p: Clean, repair: fn(&mut Clean) -> bool| {
        let mut q = p.clone();
        assert!(!repair(&mut q));
        assert_eq!(p, q);
    };
    // The ray somewhere else, a word cut already, and one of 64 rays.
    refused(sort(17), probe_rays::list);
    refused(repaired(&sort(16), probe_rays::list), probe_rays::list);
    refused(take(Asks::Nothing, 6), probe_rays::list);
    refused(take(Asks::Pixels, 6), probe_rays::hit);
    // A reader of pixels too where none is expected, and none where one is.
    refused(take(Asks::Probes, 7), probe_rays::list);
    refused(take(Asks::Nothing, 7), probe_rays::hit);
    refused(sort(16), probe_rays::hit);
    refused(repaired(&take(Asks::Pixels, 7), probe_rays::hit), probe_rays::hit);
}
