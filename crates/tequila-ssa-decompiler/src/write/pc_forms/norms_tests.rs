use super::*;
use crate::build::{Build, bytes, whole};
use crate::clean::{At, Bound, Class, Interpolation, Parameter, Place, Semantic, Shape, Stage, Ty, check};
use crate::run::{Memory, run as compute};

type Make = fn(&mut Build, Value) -> Value;

/// The numbers of both halves of a word, as the read of the console gives them.
fn halves(b: &mut Build, word: Value) -> [Value; 2] {
    let sixteen = b.constant(Scalar::U32, 16);
    let zero = b.constant(Scalar::U32, 0);
    let low = b.make(Op::SignedField, Ty::I32, &[word, zero, sixteen]);
    let high = b.make(Op::ShiftRightSigned, Ty::I32, &[word, sixteen]);
    [low, high].map(|x| {
        let x = b.make(Op::SignedToFloat, Ty::F32, &[x]);
        let by = b.constant(Scalar::F32, PART.to_bits());
        let x = b.make(Op::FloatMulZero, Ty::F32, &[x, by]);
        larger(b, x, -1.0)
    })
}

fn number(b: &mut Build, x: f32) -> Value {
    b.constant(Scalar::F32, x.to_bits())
}

fn larger(b: &mut Build, x: Value, than: f32) -> Value {
    let than = number(b, than);
    b.make(Op::FloatMax, Ty::F32, &[x, than])
}

/// A compute program that stores what `f` makes of the two numbers, before and
/// after.
fn both(f: impl FnOnce(&mut Build, [Value; 2]) -> Value) -> [Clean; 2] {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
    let word = b.load(whole(out), bytes(None, 0), Ty::U32);
    let x = halves(&mut b, word);
    let r = f(&mut b, x);
    b.store(whole(out), bytes(None, 0), r);
    let was = b.finish();
    let mut p = was.clone();
    run(&mut p);
    check::check(&p).unwrap();
    [was, p]
}

fn bounds(p: &Clean) -> usize {
    let is = |s: &&Stmt| matches!(s, Stmt::Let(v) if bounded(p, *v).is_some());
    p.bodies.iter().flatten().filter(is).count()
}

fn after(p: &Clean, word: u32) -> f32 {
    let mut memory = Memory { buffers: vec![vec![word]], ..Memory::default() };
    compute(p, [1; 3], &mut memory).unwrap();
    f32::from_bits(memory.buffers[0][0])
}

fn sum(b: &mut Build, [x, y]: [Value; 2]) -> Value {
    b.make(Op::FloatAdd, Ty::F32, &[x, y])
}

#[test]
fn a_number_of_16_bits_has_no_bound() {
    let [was, p] = both(sum);
    assert_eq!([bounds(&was), bounds(&p)], [2, 0]);
    for word in [0, 0x7FFF_7FFF, 0x8001_8001, 0x8001_7FFF, 0xFFFF_0001, 0x1234_ABCD] {
        assert_eq!(after(&was, word).to_bits(), after(&p, word).to_bits(), "{word:x}");
    }
    // The one word it is there for.
    assert_eq!((after(&was, 0x8000), after(&p, 0x8000)), (-1.0, -32768.0 * PART));
}

/// `sqrt(1 - x * x)` is no number for the one word; behind `max(.., 0)`, and of
/// a sum of squares, it is one.
#[test]
fn a_root_keeps_the_bound_it_needs() {
    let rest = |b: &mut Build, x: Value| {
        let one = number(b, 1.0);
        let square = b.make(Op::FloatMul, Ty::F32, &[x, x]);
        let less = b.make(Op::FloatNeg, Ty::F32, &[square]);
        b.make(Op::FloatAdd, Ty::F32, &[one, less])
    };
    let bare = both(|b, x| {
        let rest = rest(b, x[0]);
        b.make(Op::Root, Ty::F32, &[rest])
    });
    assert_eq!(bounds(&bare[1]), 1);
    assert_eq!(after(&bare[1], 0x8000), 0.0);
    let held = both(|b, x| {
        let rest = rest(b, x[0]);
        let rest = larger(b, rest, 0.0);
        b.make(Op::Root, Ty::F32, &[rest])
    });
    assert_eq!(bounds(&held[1]), 0);
    assert_eq!(after(&held[1], 0x8000), 0.0);
    let length = both(|b, [x, y]| {
        let squares = [x, y].map(|x| b.make(Op::FloatMul, Ty::F32, &[x, x]));
        let squares = sum(b, squares);
        b.make(Op::ReciprocalRoot, Ty::F32, &[squares])
    });
    assert_eq!(bounds(&length[1]), 0);
}

#[test]
fn what_tells_the_two_apart_keeps_the_bound() {
    let tells: [Make; 4] = [
        |b, x| b.make(Op::Floor, Ty::F32, &[x]),
        |b, x| ask(b, Compare::FloatEq, x, 0.5),
        |b, x| ask(b, Compare::FloatLt, x, -1.0),
        |b, x| {
            let whole = b.make(Op::FloatToSigned, Ty::I32, &[x]);
            b.make(Op::SignedToFloat, Ty::F32, &[whole])
        },
    ];
    for (n, f) in tells.into_iter().enumerate() {
        assert_eq!(bounds(&both(|b, x| f(b, x[0]))[1]), 1, "{n}");
    }
    assert_eq!(bounds(&both(|b, x| ask(b, Compare::FloatLt, x[0], 0.0))[1]), 0);
}

fn ask(b: &mut Build, how: Compare, x: Value, other: f32) -> Value {
    let other = number(b, other);
    let is = b.make(Op::Compare(how), Ty::BOOL, &[x, other]);
    b.make(Op::Select, Ty::F32, &[is, x, other])
}

#[test]
fn another_bound_stays() {
    let [_, p] = both(|b, [x, _]| {
        let half = number(b, 0.5);
        let x = b.make(Op::FloatMul, Ty::F32, &[x, half]);
        larger(b, x, -1.0)
    });
    let left = p.bodies.iter().flatten().filter(|s| matches!(s, Stmt::Let(v) if p.def(*v).op == Op::FloatMax));
    // The other number of the word, which nobody reads, has none.
    assert_eq!((bounds(&p), left.count()), (0, 1));
}

#[test]
fn a_position_has_one_spelling_with_its_bound() {
    for (semantic, left) in [(Semantic::Position, 2), (Semantic::Named("TEXCOORD".into()), 0)] {
        let mut b = Build::new([1; 3]);
        b.p.stage = Stage::Vertex;
        let interpolation = Interpolation::Smooth { perspective: false, at: At::Center };
        let place = Some(Place { row: 0, column: 0 });
        b.p.interface.outputs = vec![Parameter { semantic, index: 0, ty: Ty::F32, interpolation, place }];
        let from = b.resource(Class::Read, Shape::Bytes, Bound::Heap);
        let word = b.load(whole(from), bytes(None, 0), Ty::U32);
        let x = halves(&mut b, word);
        let r = sum(&mut b, x);
        b.write(Op::Output(0), &[r]);
        let mut p = b.finish();
        run(&mut p);
        check::check(&p).unwrap();
        assert_eq!(bounds(&p), left);
    }
}
