use super::*;
use crate::build::{Build, bytes, whole};
use crate::clean::{Binding, Bound, Class, Compare, Input, Interpolation, Level, Parameter, Sampling, Shape, Stage, Ty};
use crate::numbers::numbers;

fn of(p: &Clean) -> Vec<Goes> {
    goes(p, &numbers(p))
}

/// Where no number would lead elsewhere, if every value but the constants might
/// be none.
fn steer(p: &Clean) -> Vec<bool> {
    let all: Vec<bool> = p.values.iter().map(|d| !matches!(d.op, Op::Constant(_))).collect();
    steers(p, &numbers(p), &spread(p, &all))
}

#[test]
fn a_value_is_what_it_becomes_part_of() {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
    let [x, y, z] = [0, 1, 2].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::F32));
    // An address, by way of a clamp; a question that picks what is stored.
    let four = b.u32(4);
    let held = b.make(Op::Saturate, Ty::F32, &[x]);
    let index = b.make(Op::FloatToUnsigned, Ty::U32, &[held]);
    let at = b.make(Op::IntMul, Ty::U32, &[index, four]);
    let less = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[y, z]);
    let one = b.f32(1.0);
    let data = b.make(Op::Select, Ty::F32, &[less, z, one]);
    b.store(whole(out), bytes(at, 0), data);
    let p = b.finish();
    let goes = of(&p);
    for v in [x, held, index, at] {
        assert_eq!(goes[v.0 as usize], Goes { place: true, position: false });
    }
    assert!([y, z, less].iter().all(|v| goes[v.0 as usize] == Goes::default()));
    // The view has a size, and a wrong pick is a number.
    assert!([x, y, z].iter().all(|v| !steer(&p)[v.0 as usize]));
}

/// A colour, a position and a value for the next stage take what comes; a depth
/// does not.
#[test]
fn an_output_steers_only_as_a_depth() {
    let mut b = Build::new([1; 3]);
    b.p.stage = Stage::Vertex;
    let all = [Semantic::Position, Semantic::Named("UV".into()), Semantic::Target, Semantic::Depth];
    b.p.interface.outputs = all.map(|semantic| Parameter { semantic, index: 0, ty: Ty::F32, interpolation: Interpolation::None, place: None }).into();
    let x = [0, 1, 2, 3].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::F32));
    for (n, v) in (0..).zip(x) {
        b.write(Op::Output(n), &[v]);
    }
    let p = b.finish();
    assert_eq!(x.map(|v| steer(&p)[v.0 as usize]), [false, false, false, true]);
    // Two passes compute both.
    assert_eq!(x.map(|v| of(&p)[v.0 as usize].position), [true, false, false, true]);
}

/// Which descriptor, and an address that no size holds in: no number made whole
/// is 0, as the console's 0 is.
#[test]
fn a_place_asks_for_nothing() {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 1 });
    let texture = b.resource(Class::Read, Shape::Texture2D { array: false, samples: false }, Bound::Heap);
    let x = [0, 1, 2, 3].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::F32));
    let [index, at] = [x[0], x[1]].map(|x| b.make(Op::FloatToUnsigned, Ty::U32, &[x]));
    let on = Binding { resource: texture, index: Some(index), per_lane: false };
    let how = Sampling { sampler: Binding { resource: texture, index: None, per_lane: false }, level: Level::Zero, against: None, offset: [None; 3], least: None };
    let r = b.access(Some(on), Address::Texel([Some(x[2]), Some(x[3]), None, None]), What::Sample { mask: 1, how }, Ty::F32);
    b.line(Stmt::Let(r));
    b.store(whole(out), bytes(at, 0), index);
    let all = steer(&b.finish());
    assert!(x.iter().all(|v| !all[v.0 as usize]));
}

#[test]
fn a_loop_that_a_float_ends_is_decided_through_its_join() {
    let mut b = Build::new([1; 3]);
    let (zero, one) = (b.f32(0.0), b.f32(1.0));
    let x = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::F32);
    let j = b.join(zero);
    b.turns(|b, name| {
        let k = b.read(j);
        let next = b.make(Op::FloatAdd, Ty::F32, &[k, x]);
        b.line(Stmt::Set(j, next));
        let done = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[one, k]);
        b.choose(done, |b| b.line(Stmt::Break(name)), |_| {});
    });
    assert!(steer(&b.finish())[x.0 as usize]);
}

/// `x` as 0 and as no number to each kind of reader: a guard is needed where the
/// answers differ, and nowhere else.
#[test]
fn a_reader_with_one_answer_for_0_and_no_number_asks_for_nothing() {
    use Compare::*;
    let asks = |reader: &dyn Fn(&mut Build, Value) -> Value| {
        let mut b = Build::new([1; 3]);
        let out = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
        let x = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::F32);
        let y = b.make(Op::FloatMulZero, Ty::F32, &[x, x]);
        let r = reader(&mut b, y);
        let is = if b.p.ty(r) == Ty::BOOL {
            r
        } else {
            let two = b.f32(2.0);
            b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[r, two])
        };
        let one = b.u32(1);
        b.choose(is, |b| b.store(whole(out), bytes(None, 0), one), |_| {});
        steer(&b.finish())[y.0 as usize]
    };
    // The answers of a card, no number on the side that is told.
    let answer = |how: Compare, x: f32, k: f32, first: bool| {
        let [a, b] = if first { [x, k] } else { [k, x] };
        match how {
            FloatLt => a < b,
            FloatLe => a <= b,
            FloatEq => a == b,
            FloatNe => a != b,
            FloatLtGt => a < b || a > b,
            FloatOrdered => !a.is_nan() && !b.is_nan(),
            _ => unreachable!(),
        }
    };
    for how in [FloatLt, FloatLe, FloatEq, FloatNe, FloatLtGt, FloatOrdered] {
        for k in [-2.0, 0.0, 3.0] {
            for (first, not) in [(false, false), (false, true), (true, false), (true, true)] {
                let needs = asks(&|b, y| {
                    let k = b.f32(k);
                    let args = if first { [y, k] } else { [k, y] };
                    let is = b.make(Op::Compare(how), Ty::BOOL, &args);
                    if not { b.make(Op::BoolNot, Ty::BOOL, &[is]) } else { is }
                });
                let differ = answer(how, 0.0, k, first) != answer(how, f32::NAN, k, first);
                let what = format!("{how:?} {k}, first: {first}, not: {not}");
                assert!(needs || !differ, "{what}: a guard is missing");
                // These two are never asked of a product that may be none.
                assert!(!needs || differ || matches!(how, FloatLtGt | FloatOrdered), "{what}: a guard too many");
            }
        }
    }
    // A sum hands it on; what gives a number does not, though it may be another
    // one than for 0.
    let with = |op: Op, k: f32| {
        asks(&move |b, y| {
            let k = b.f32(k);
            b.make(op, Ty::F32, &[y, k])
        })
    };
    assert_eq!([Op::FloatAdd, Op::FloatMul, Op::FloatMax, Op::FloatMin].map(|op| with(op, -1.0)), [true, true, false, false]);
    assert!(!asks(&|b, y| b.make(Op::Saturate, Ty::F32, &[y])));
    // The smaller of two that are both none is none.
    assert!(asks(&|b, y| {
        let less = b.make(Op::FloatNeg, Ty::F32, &[y]);
        b.make(Op::FloatMin, Ty::F32, &[y, less])
    }));
}

/// `0 < x` and `x < 1`, both asked by a branch: the second needs the guard.
#[test]
fn one_reader_that_sees_it_is_enough() {
    let asked = |both: bool| {
        let mut b = Build::new([1; 3]);
        let out = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
        let x = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::F32);
        let y = b.make(Op::FloatMulZero, Ty::F32, &[x, x]);
        let (zero, one) = (b.f32(0.0), b.f32(1.0));
        let above = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[zero, y]);
        let below = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[y, one]);
        let is = if both { b.make(Op::BoolAnd, Ty::BOOL, &[above, below]) } else { above };
        b.choose(is, |b| b.store(whole(out), bytes(None, 0), one), |_| {});
        steer(&b.finish())[y.0 as usize]
    };
    assert_eq!([false, true].map(asked), [false, true]);
}

/// A question may stand in a register as 1 or 0 before a branch asks it.
#[test]
fn a_question_goes_through_a_choice_of_words() {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
    let x = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::F32);
    let (one, zero, word) = (b.f32(1.0), b.u32(0), b.u32(1));
    let less = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[x, one]);
    let kept = b.make(Op::Select, Ty::U32, &[less, word, zero]);
    let is = b.make(Op::Compare(Compare::IntNe), Ty::BOOL, &[kept, zero]);
    b.choose(is, |b| b.store(whole(out), bytes(None, 0), word), |_| {});
    assert!(steer(&b.finish())[x.0 as usize]);
}
