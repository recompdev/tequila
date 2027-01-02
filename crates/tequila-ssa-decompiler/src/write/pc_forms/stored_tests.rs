use super::*;
use crate::build::{Build, bytes, whole};
use crate::clean::{Atomic, Bound, Class, Compare, Interpolation, Parameter, Place, ResourceId, Scalar, Shape, Stage, Ty, check};
use crate::run::{Memory, run as compute};
use crate::write::pc_forms::products;

/// The program with its products in their PC form, and the +0 it has got.
fn passed(b: Build) -> (Clean, usize) {
    let mut p = b.finish();
    products(&mut p);
    check::check(&p).unwrap();
    let n = p.values.iter().filter(|d| d.op == Op::FloatMin).count();
    (p, n)
}

/// `x * (1 / y)`, no number for two zeros, with the two in front.
fn begin() -> (Build, ResourceId, [Value; 3]) {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
    let [x, y] = [0, 4].map(|at| b.load(whole(out), bytes(None, at), Ty::F32));
    let over = b.make(Op::Reciprocal, Ty::F32, &[y]);
    let r = b.make(Op::FloatMulZero, Ty::F32, &[x, over]);
    (b, out, [x, y, r])
}

fn after(p: &Clean, x: [f32; 2]) -> Vec<u32> {
    let mut memory = Memory { buffers: vec![x.map(f32::to_bits).to_vec()], ..Memory::default() };
    compute(p, [1; 3], &mut memory).unwrap();
    memory.buffers.remove(0)
}

#[test]
fn a_nan_is_written_as_0_once() {
    let (mut b, out, [_, _, r]) = begin();
    for at in [0, 4] {
        b.store(whole(out), bytes(None, at), r);
    }
    let (p, n) = passed(b);
    assert_eq!(n, 1);
    assert_eq!(after(&p, [0.0, 0.0]), [0; 2]);
    assert_eq!(after(&p, [3.0, 2.0]), [1.5f32.to_bits(); 2]);
}

/// What the console's program makes no number, or a clamp makes one, is left.
#[test]
fn only_what_a_plain_product_made_is_cleaned() {
    let (mut b, out, [x, y, r]) = begin();
    let root = b.make(Op::Root, Ty::F32, &[x]);
    let sum = b.make(Op::FloatAdd, Ty::F32, &[root, y]);
    b.store(whole(out), bytes(None, 0), sum);
    let held = b.make(Op::Saturate, Ty::F32, &[r]);
    b.store(whole(out), bytes(None, 4), held);
    let (p, n) = passed(b);
    assert_eq!(n, 0);
    assert!(f32::from_bits(after(&p, [-1.0, 0.0])[0]).is_nan());
}

/// Two halves of a word, one of them from a product; joined over a branch.
#[test]
fn a_float_that_is_written_as_bits_is_cleaned_as_a_float() {
    let (mut b, out, [x, y, r]) = begin();
    let short = Ty::one(Scalar::U16);
    let zero = b.u32(0);
    let j = b.join(zero);
    let half = b.make(Op::ToHalf, Ty::one(Scalar::F16), &[r]);
    let other = b.make(Op::ToHalf, Ty::one(Scalar::F16), &[x]);
    let [low, high] = [half, other].map(|v| b.make(Op::Bits, short, &[v]));
    let word = b.make(Op::PackHalves, Ty::U32, &[low, high]);
    let nothing = b.f32(0.0);
    let is = b.make(Op::Compare(Compare::FloatLe), Ty::BOOL, &[nothing, y]);
    b.choose(is, |b| b.line(Stmt::Set(j, word)), |_| {});
    let word = b.read(j);
    b.store(whole(out), bytes(None, 0), word);
    b.atomic(whole(out), bytes(None, 4), Atomic::Or, word, None);
    let (p, n) = passed(b);
    assert_eq!(n, 1, "the half of the product alone");
    assert_eq!(after(&p, [0.0, 0.0]), [0; 2]);
    assert_eq!(after(&p, [1.0, 1.0])[0], 0x3C00_3C00);
}

/// Round a loop: the sum of the turn before stands in a join.
#[test]
fn a_nan_goes_round_a_loop() {
    let (mut b, out, [_, _, r]) = begin();
    let zero = b.f32(0.0);
    let j = b.join(zero);
    let none = b.u32(0);
    let turn = b.join(none);
    b.turns(|b, name| {
        let (sum, n) = (b.read(j), b.read(turn));
        b.store(whole(out), bytes(None, 0), sum);
        let next = b.make(Op::FloatAdd, Ty::F32, &[sum, r]);
        b.line(Stmt::Set(j, next));
        let (one, two) = (b.u32(1), b.u32(2));
        let more = b.make(Op::IntAdd, Ty::U32, &[n, one]);
        b.line(Stmt::Set(turn, more));
        let done = b.make(Op::Compare(Compare::UnsignedLe), Ty::BOOL, &[two, n]);
        b.choose(done, |b| b.line(Stmt::Break(name)), |_| {});
    });
    let (p, n) = passed(b);
    assert_eq!(n, 1);
    assert_eq!(after(&p, [0.0, 0.0])[0], 0);
    assert_eq!(after(&p, [3.0, 2.0])[0], 3.0f32.to_bits());
}

/// A colour, not what goes to the next stage.
#[test]
fn a_colour_is_cleaned() {
    let made = |stage: Stage, semantic: Semantic, interpolation: Interpolation| {
        let (mut b, _, [_, y, r]) = begin();
        let place = Some(Place { row: 0, column: 0 });
        b.p.stage = stage;
        b.p.interface.outputs = vec![Parameter { semantic, index: 0, ty: Ty::F32, interpolation, place }];
        let sum = b.make(Op::FloatAdd, Ty::F32, &[r, y]);
        b.write(Op::Output(0), &[sum]);
        let (p, _) = passed(b);
        let written = p.values.iter().find(|d| d.op == Op::Output(0)).unwrap();
        p.def(written.args[0]).op == Op::FloatMax
    };
    let pixel = Stage::Pixel { early_depth: false };
    assert!(made(pixel, Semantic::Target, Interpolation::None));
    assert!(!made(Stage::Vertex, Semantic::Named("UV".into()), Interpolation::Flat));
    assert!(!made(Stage::Vertex, Semantic::Position, Interpolation::Flat));
}
