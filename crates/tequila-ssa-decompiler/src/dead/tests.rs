//! Halves nobody reads, one form a test.

use super::*;
use crate::build::{Build, bytes, entry, whole};
use crate::clean::{Class, Input, Scalar, Shape, Ty, check};
use crate::run::{Memory, run};

const HALF: Ty = Ty::one(Scalar::U16);
const FLOAT_HALF: Ty = Ty::one(Scalar::F16);

/// Each of 64 lanes makes two halves of its number and writes the one that `f`
/// makes of them; `f` also gets a condition that holds in some lanes.
fn program(f: impl FnOnce(&mut Build, [Value; 2], Value) -> Value) -> Clean {
    let mut b = Build::new([64, 1, 1]);
    let out = b.resource(Class::Write, Shape::Bytes, entry(0));
    let lane = b.input(Input::GroupIndex, Ty::U32);
    let [two, three, twenty] = [2, 3, 20].map(|k| b.u32(k));
    let halves = [two, three].map(|k| {
        let x = b.make(Op::IntMul, Ty::U32, &[lane, k]);
        let x = b.make(Op::UnsignedToFloat, Ty::F32, &[x]);
        let x = b.make(Op::ToHalf, FLOAT_HALF, &[x]);
        b.make(Op::Bits, HALF, &[x])
    });
    let when = b.less(lane, twenty);
    let v = f(&mut b, halves, when);
    let v = b.make(Op::FromHalf, Ty::F32, &[v]);
    let v = b.make(Op::Bits, Ty::U32, &[v]);
    let to = b.make(Op::ShiftLeft, Ty::U32, &[lane, two]);
    b.store(whole(out), bytes(to, 0), v);
    b.finish()
}

/// What it leaves in memory.
fn leaves(p: &Clean) -> Memory {
    let mut memory = Memory { buffers: vec![vec![0; 64]], ..Memory::default() };
    run(p, [1, 1, 1], &mut memory).unwrap();
    memory
}

/// Runs the pass until it finds nothing; the program stays valid and leaves
/// the same. Whether there was something.
fn cleaned(p: &mut Clean) -> bool {
    check::check(p).unwrap();
    let before = leaves(p);
    assert!(before.buffers[0].iter().any(|&w| w != 0));
    let changed = dead(p);
    check::check(p).unwrap();
    assert_eq!(leaves(p), before);
    assert!(!dead(p), "one walk is enough");
    changed
}

fn lines(p: &Clean, op: Op) -> usize {
    p.bodies.iter().flatten().filter(|s| matches!(s, Stmt::Let(v) if p.def(*v).op == op)).count()
}

/// The operands of the only word put together.
fn packed(p: &Clean) -> [Option<u32>; 2] {
    let is = |s: &Stmt| if let Stmt::Let(v) = *s { (p.def(v).op == Op::PackHalves).then_some(v) } else { None };
    let v = p.bodies.iter().flatten().find_map(is).expect("one word");
    [0, 1].map(|k| p.constant(p.def(v).args[k]))
}

#[test]
fn a_half_nobody_reads_behind_a_join_is_0_and_its_lines_go() {
    for (k, left) in [(0, [None, Some(0)]), (1, [Some(0), None])] {
        let mut p = program(|b, [x, y], when| {
            let old = b.u32(0x3C00_3C00);
            let j = b.join(old);
            b.choose(
                when,
                |b| {
                    let w = b.make(Op::PackHalves, Ty::U32, &[x, y]);
                    b.line(Stmt::Set(j, w));
                },
                |_| {},
            );
            let r = b.read(j);
            b.make(Op::Half(k), FLOAT_HALF, &[r])
        });
        assert_eq!(lines(&p, Op::ToHalf), 2);
        assert!(cleaned(&mut p));
        assert_eq!((packed(&p), lines(&p, Op::ToHalf)), (left, 1));
    }
}

#[test]
fn a_half_read_in_another_place_stays() {
    let mut p = program(|b, [x, y], when| {
        let old = b.u32(0);
        let j = b.join(old);
        let w = b.make(Op::PackHalves, Ty::U32, &[x, y]);
        b.line(Stmt::Set(j, w));
        let r = b.read(j);
        let other = b.make(Op::Select, Ty::U32, &[when, r, old]);
        let low = b.make(Op::Half(0), FLOAT_HALF, &[r]);
        let high = b.make(Op::Half(1), FLOAT_HALF, &[other]);
        b.make(Op::FloatAdd, FLOAT_HALF, &[low, high])
    });
    assert!(!cleaned(&mut p));
    assert_eq!(packed(&p), [None, None]);
}

#[test]
fn a_word_read_whole_keeps_both() {
    // The sum carries out of the low half into the high one.
    let mut p = program(|b, [x, y], _| {
        let w = b.make(Op::PackHalves, Ty::U32, &[x, y]);
        let one = b.u32(1);
        let sum = b.make(Op::IntAdd, Ty::U32, &[w, one]);
        b.make(Op::Half(1), FLOAT_HALF, &[sum])
    });
    // The condition alone has no reader.
    assert!(cleaned(&mut p));
    assert_eq!(packed(&p), [None, None]);
}

#[test]
fn a_half_that_only_feeds_itself_round_a_loop_goes() {
    let mut p = program(|b, [x, y], _| {
        let first = b.make(Op::PackHalves, Ty::U32, &[x, y]);
        let [zero, one, three] = [0, 1, 3].map(|k| b.u32(k));
        let (j, turn) = (b.join(first), b.join(zero));
        b.turns(|b, name| {
            let n = b.read(turn);
            let next = b.make(Op::IntAdd, Ty::U32, &[n, one]);
            b.line(Stmt::Set(turn, next));
            let r = b.read(j);
            let [low, high] = [0, 1].map(|k| b.make(Op::Half(k), FLOAT_HALF, &[r]));
            let low = b.make(Op::FloatAdd, FLOAT_HALF, &[low, low]);
            let high = b.make(Op::FloatMul, FLOAT_HALF, &[high, high]);
            let [low, high] = [low, high].map(|h| b.make(Op::Bits, HALF, &[h]));
            let w = b.make(Op::PackHalves, Ty::U32, &[low, high]);
            b.line(Stmt::Set(j, w));
            let more = b.less(next, three);
            b.choose(more, |_| {}, |b| b.line(Stmt::Break(name)));
        });
        let r = b.read(j);
        b.make(Op::Half(1), FLOAT_HALF, &[r])
    });
    // The low half is read by the line that makes the next low half, so it
    // takes a walk from what is written out to see that nobody needs it.
    assert!(cleaned(&mut p));
    assert_eq!((lines(&p, Op::FloatAdd), lines(&p, Op::FloatMul)), (0, 1));
}

#[test]
fn a_choice_and_other_types_of_the_same_bits_are_seen_through() {
    let mut p = program(|b, [x, y], when| {
        let w = b.make(Op::PackHalves, Ty::U32, &[x, y]);
        let zero = b.u32(0);
        let w = b.make(Op::Select, Ty::U32, &[when, w, zero]);
        let w = b.make(Op::Bits, Ty::F32, &[w]);
        let w = b.make(Op::Bits, Ty::U32, &[w]);
        b.make(Op::Half(0), FLOAT_HALF, &[w])
    });
    assert!(cleaned(&mut p));
    assert_eq!(packed(&p), [None, Some(0)]);
}

#[test]
fn a_half_read_through_shifts_and_masks_alone_is_seen() {
    // Three bits of the low half, and the high one by a shift: as the lines
    // stand once a writer has taken the halves apart.
    for (by, mask, left) in [(5, 7, [None, Some(0)]), (16, 0xFFFF, [Some(0), None]), (14, 7, [None, None])] {
        let mut p = program(|b, [x, y], when| {
            let w = b.make(Op::PackHalves, Ty::U32, &[x, y]);
            let [by, mask, zero] = [by, mask, 0].map(|k| b.u32(k));
            let w = b.make(Op::ShiftRight, Ty::U32, &[w, by]);
            let w = b.make(Op::And, Ty::U32, &[w, mask]);
            let w = b.make(Op::Select, Ty::U32, &[when, zero, w]);
            b.make(Op::Half(0), FLOAT_HALF, &[w])
        });
        let changed = cleaned(&mut p);
        assert_eq!((packed(&p), changed), (left, left != [None, None]));
    }
}
