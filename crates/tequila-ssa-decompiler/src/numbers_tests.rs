use super::*;
use crate::build::{Build, bytes, whole};
use crate::clean::{Address, Bound, Input, Shape};

/// Some of each sort: the ends, and what is near them.
const SAMPLES: [f32; 23] = [
    f32::NEG_INFINITY, -1e30, -3.0, -1.0000001, -1.0, -0.999, -0.5, -1e-30, -0.0, 0.0, 1e-40, 1e-30, 0.25, 0.5, 0.999, 1.0,
    1.0000001, 2.0, 3.0, 1e30, f32::INFINITY, f32::NAN, 1024.0,
];

fn sort(x: f32) -> Numbers {
    Numbers::constant(Scalar::F32, x.to_bits())
}

/// What the console makes of two numbers, a small result counted as 0.
fn holds(what: &str, set: Numbers, x: f32, from: &[f32]) {
    // A finite sum or product that overflows is not looked at.
    if x.is_infinite() && from.iter().all(|x| x.is_finite()) && what != "reciprocal" && what != "logarithm" {
        return;
    }
    assert_eq!(sort(x).without(set), Numbers::default(), "{what} {from:?} = {x}");
}

#[test]
fn a_set_holds_what_the_operation_gives() {
    let flush = |x: f32| if x.abs() < f32::MIN_POSITIVE { 0.0 * x } else { x };
    for a in SAMPLES.map(flush) {
        let is = sort(a);
        let one = |what, set, x| holds(what, set, x, &[a]);
        one("minus", is.negated(), -a);
        one("size", is.size(), a.abs());
        one("saturate", is.saturated(), a.max(0.0).min(1.0));
        one("floor", is.same_side(), a.floor());
        one("half as much", is.same_side(), a * 0.5);
        one("reciprocal", is.reciprocal(), 1.0 / a);
        one("root", is.root(), a.sqrt());
        one("logarithm", is.logarithm(), a.log2());
        one("power of 2", is.power(), a.exp2());
        one("square", is.times(is, true, false), a * a);
        for b in SAMPLES.map(flush) {
            let other = sort(b);
            let two = |what, set, x| holds(what, set, x, &[a, b]);
            two("sum", is.plus(other), a + b);
            two("product", is.times(other, false, false), a * b);
            let zero_wins = if a == 0.0 || b == 0.0 { 0.0 } else { a * b };
            two("product where 0 wins", is.times(other, false, true), zero_wins);
            two("minimum", is.pick(other, false), a.min(b));
            two("maximum", is.pick(other, true), a.max(b));
            for c in [f32::NAN, -2.0, 0.0, 0.5, f32::INFINITY] {
                let x = if a.is_nan() || b.is_nan() || c.is_nan() {
                    a.min(b).min(c)
                } else {
                    a.min(b).max(a.max(b).min(c))
                };
                holds("median", median([is, other, sort(c)]), x, &[a, b, c]);
            }
        }
    }
}

#[test]
fn what_is_known_of_sorts() {
    let (one, share) = (Numbers::ONE, Numbers::SHARE);
    assert_eq!(one.plus(share.negated()), share, "1 - share");
    assert_eq!(share.times(share, false, false), share);
    assert!(share.plus(one).never_zero());
    assert!(!Numbers::FINITE.times(Numbers::FINITE, true, false).any(Numbers::BELOW), "a square");
    // Held from both sides, what memory holds is a number.
    assert!(!Numbers::ALL.pick(one, false).pick(Numbers::ZERO, true).infinite());
    assert!(Numbers::ALL.pick(one, false).infinite(), "from above alone");
    assert!(!median([Numbers::ALL, Numbers::ZERO, one]).infinite());
    assert!(Numbers::ALL.plus(Numbers::ALL).any(Numbers::NOT_ONE));
}

/// A program of one line after another, and what is said of each value.
fn said(build: impl Fn(&mut Build) -> Vec<Value>) -> Vec<[bool; 2]> {
    let mut b = Build::new([8, 8, 1]);
    let asked = build(&mut b);
    let known = numbers(&b.finish());
    asked.iter().map(|&v| known.of(v)).map(|n| [n.infinite(), n.never_zero()]).collect()
}

const MAY_BE_ZERO: [bool; 2] = [false, false];
const NEVER_ZERO: [bool; 2] = [false, true];
const INFINITE: [bool; 2] = [true, false];
/// A reciprocal of what may be 0.
const INFINITE_NOT_ZERO: [bool; 2] = [true, true];

#[test]
fn what_memory_and_the_operations_on_it_give() {
    let said = said(|b| {
        let constants = b.resource(Class::Constants, Shape::Bytes, Bound::Heap);
        let bones = b.resource(Class::Read, Shape::Bytes, Bound::Heap);
        let history = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
        let x = b.load(whole(constants), bytes(None, 0), Ty::F32);
        let bone = b.load(whole(bones), bytes(None, 0), Ty::F32);
        let old = b.load(whole(history), bytes(None, 0), Ty::F32);
        let count = b.load(whole(history), bytes(None, 4), Ty::U32);
        let count = b.make(Op::UnsignedToFloat, Ty::F32, &[count]);
        let over = b.make(Op::Reciprocal, Ty::F32, &[x]);
        let scaled = b.make(Op::FloatMul, Ty::F32, &[over, count]);
        let held = b.make(Op::Saturate, Ty::F32, &[scaled]);
        // `1 / (x * x + 1)`, `log2(max(old, small))`.
        let (one, small) = (b.f32(1.0), b.f32(1e-6));
        let more = b.make(Op::Fused, Ty::F32, &[x, x, one]);
        let less = b.make(Op::Reciprocal, Ty::F32, &[more]);
        let above = b.make(Op::FloatMax, Ty::F32, &[x, small]);
        let log = b.make(Op::Log2, Ty::F32, &[above]);
        // An array of the program: 1, 2 and 4.
        let own = b.resource(Class::Read, Shape::Bytes, Bound::Held([1.0f32, 2.0, 4.0].map(f32::to_bits).to_vec()));
        let own = b.load(whole(own), bytes(None, 0), Ty::F32);
        vec![x, bone, old, count, over, scaled, held, more, less, log, own]
    });
    let [zero, never, wild] = [MAY_BE_ZERO, NEVER_ZERO, INFINITE];
    assert_eq!(said, [zero, zero, wild, zero, INFINITE_NOT_ZERO, wild, zero, never, never, zero, never]);
}

/// Raw, typed or of records. What can be written is not, nor a texture.
#[test]
fn a_buffer_that_is_only_read_is_the_engines() {
    let flat = Shape::Texture2D { array: false, samples: false };
    let said = said(|b| {
        let mut load = |class, shape, at| {
            let r = b.resource(class, shape, Bound::Heap);
            b.p.resources[r.0 as usize].element = if shape == Shape::Bytes { Element::None } else { Element::Float };
            let what = What::Load { mask: 1, level: None };
            let v = b.access(Some(whole(r)), at, what, Ty::F32);
            b.line(Stmt::Let(v));
            v
        };
        let one = Address::Texel([None; 4]);
        vec![
            load(Class::Read, Shape::Bytes, bytes(None, 0)),
            load(Class::Read, Shape::Texels, one),
            load(Class::Write, Shape::Texels, one),
            load(Class::Read, flat, one),
        ]
    });
    assert_eq!(said, [MAY_BE_ZERO, MAY_BE_ZERO, INFINITE, INFINITE]);
}

#[test]
fn whole_numbers_that_are_never_zero() {
    let said = said(|b| {
        let one = b.u32(1);
        let four = b.u32(4);
        let thread = b.input(Input::ThreadInGroup(0), Ty::U32);
        let any = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32);
        let next = b.make(Op::IntAdd, Ty::U32, &[thread, one]);
        let wraps = b.make(Op::IntAdd, Ty::U32, &[any, one]);
        let times = b.make(Op::ShiftLeft, Ty::U32, &[next, four]);
        let least = b.make(Op::UnsignedMax, Ty::U32, &[any, one]);
        [thread, next, wraps, times, least].map(|n| b.make(Op::UnsignedToFloat, Ty::F32, &[n])).to_vec()
    });
    assert_eq!(said, [MAY_BE_ZERO, NEVER_ZERO, MAY_BE_ZERO, NEVER_ZERO, NEVER_ZERO]);
}

/// A number that a loop lets grow from 1 stays above 0; one it divides may
/// become 0 and then infinite.
#[test]
fn a_loop_is_followed_until_nothing_changes() {
    let said = said(|b| {
        let one = b.f32(1.0);
        let x = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::F32);
        let (grows, turns) = (b.join(one), b.join(one));
        let (mut k, mut n) = (one, one);
        b.turns(|b, name| {
            (k, n) = (b.read(grows), b.read(turns));
            let next = b.make(Op::Fused, Ty::F32, &[x, x, k]);
            b.line(Stmt::Set(grows, next));
            let next = b.make(Op::Reciprocal, Ty::F32, &[n]);
            let next = b.make(Op::FloatAdd, Ty::F32, &[next, x]);
            b.line(Stmt::Set(turns, next));
            let done = b.make(Op::Compare(crate::clean::Compare::FloatLt), Ty::BOOL, &[x, k]);
            b.choose(done, |b| b.line(Stmt::Break(name)), |_| {});
        });
        vec![k, n]
    });
    assert_eq!(said, [NEVER_ZERO, INFINITE]);
}
