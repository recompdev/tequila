use super::*;
use crate::build::Build;
use crate::clean::{Interpolation, Stage, check};
use stages::{SMOOTH, named, part, pixel, target};

#[allow(dead_code, reason = "shared with the tests that draw")]
#[path = "../../../tests/common/stages.rs"]
mod stages;

fn passed(mut p: Clean) -> Clean {
    assert!(between(&mut p));
    crate::dead::dead(&mut p);
    check::check(&p).unwrap();
    p
}

fn between(p: &mut Clean) -> bool {
    super::run(p)
}

fn count(p: &Clean, op: Op) -> usize {
    let mut n = 0;
    crate::clean::each_line(p, p.main, &mut |s| n += usize::from(matches!(s, Stmt::Let(v) if p.def(v).op == op)));
    n
}

const HALF: Ty = Ty::one(Scalar::F16);

/// A vertex program with two fetched floats, which gives two halves.
fn vertex(f: impl FnOnce(&mut Build, [Value; 2]) -> [Value; 2]) -> Clean {
    let mut b = Build::new([1; 3]);
    b.p.stage = Stage::Vertex;
    b.p.interface.inputs = vec![named("IN", 0, Ty::of(Scalar::F32, 2), Interpolation::None, 0, 0)];
    b.p.interface.outputs = vec![named("HALF", 0, Ty::of(Scalar::F16, 2), SMOOTH, 0, 0)];
    let given = [0, 1].map(|n| part(&mut b, 0, n));
    let halves = f(&mut b, given);
    let pair = b.make(Op::Vector, Ty::of(Scalar::F16, 2), &halves);
    b.write(Op::Output(0), &[pair]);
    b.finish()
}

/// What goes out: the parts of the one output.
fn given(p: &Clean) -> [Value; 2] {
    let mut out = None;
    crate::clean::each_line(p, p.main, &mut |s| {
        if let Stmt::Do(v) = s {
            out = Some(p.def(v).args[0]);
        }
    });
    let pair = p.def(out.unwrap());
    assert_eq!((pair.op, pair.ty), (Op::Vector, Ty::of(Scalar::F32, 2)));
    [pair.args[0], pair.args[1]]
}

fn is_input(p: &Clean, v: Value) -> bool {
    matches!(p.def(v).op, Op::Input(_))
}

#[test]
fn a_float_is_not_rounded_for_the_way() {
    let p = passed(vertex(|b, given| given.map(|x| b.make(Op::ToHalf, HALF, &[x]))));
    assert_eq!(p.interface.outputs[0].ty.scalar, Scalar::F32);
    assert!(given(&p).into_iter().all(|v| is_input(&p, v)));
    assert_eq!(count(&p, Op::ToHalf), 0);
}

/// Packed into a word on the way, and one half of it a number that was made in
/// halves: that one stays what it is.
#[test]
fn a_word_of_two_halves_is_taken_apart() {
    let p = passed(vertex(|b, [x, y]| {
        let [x, y] = [x, y].map(|v| b.make(Op::ToHalf, HALF, &[v]));
        let y = b.make(Op::FloatAdd, HALF, &[y, y]);
        let short = Ty::one(Scalar::U16);
        let [low, high] = [x, y].map(|v| b.make(Op::Bits, short, &[v]));
        let word = b.make(Op::PackHalves, Ty::U32, &[low, high]);
        [0, 1].map(|k| {
            let half = b.make(Op::Half(k), short, &[word]);
            b.make(Op::Bits, HALF, &[half])
        })
    }));
    assert_eq!(count(&p, Op::PackHalves), 0);
    let [x, y] = given(&p);
    assert!(is_input(&p, x));
    assert_eq!((p.def(y).op, count(&p, Op::ToHalf)), (Op::FromHalf, 1));
}

/// A colour that leaves a pixel program as a half goes to no other stage, and
/// the halves it is given are not this pass's.
#[test]
fn a_target_stays_a_half() {
    let given = named("HALF", 0, Ty::of(Scalar::F16, 2), SMOOTH, 1, 0);
    let mut p = pixel(vec![given], vec![target(0, HALF)], |b| {
        let [x, y] = [0, 1].map(|n| part(b, 0, n));
        let sum = b.make(Op::FloatAdd, HALF, &[x, y]);
        b.write(Op::Output(0), &[sum]);
    });
    let before = p.clone();
    assert!(!between(&mut p));
    assert_eq!(p, before);
}

/// What the input assembler gives a vertex program is fetched as a half, and a
/// whole number of 16 bits arrives as it is.
#[test]
fn what_is_fetched_or_whole_stays() {
    let mut b = Build::new([1; 3]);
    b.p.stage = Stage::Vertex;
    b.p.interface.inputs = vec![named("IN", 0, HALF, Interpolation::None, 0, 0)];
    b.p.interface.outputs = vec![named("SHORT", 0, Ty::one(Scalar::U16), Interpolation::Flat, 0, 0)];
    let x = part(&mut b, 0, 0);
    let bits = b.make(Op::Bits, Ty::one(Scalar::U16), &[x]);
    b.write(Op::Output(0), &[bits]);
    let mut p = b.finish();
    let before = p.clone();
    assert!(!between(&mut p));
    assert_eq!(p, before);
}
