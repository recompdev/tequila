//! Programs by hand, with the lines the console compiler makes of a function,
//! and the text they become.

use super::{Names, print};
use crate::build::{Build, bytes, entry, whole};
use crate::clean::*;

/// A program whose answers `f` makes of two vectors of `n`, `a` and
/// `b` in the text.
fn text(n: u8, f: impl FnOnce(&mut Build, &[Value], &[Value]) -> Vec<Value>) -> String {
    let mut b = Build::new([8, 8, 1]);
    let read = b.resource(Class::Read, Shape::Bytes, entry(0));
    let write = b.resource(Class::Write, Shape::Bytes, entry(1));
    let thread = b.input(Input::DispatchThread(0), Ty::U32);
    let mut vector = |at| {
        let v = b.load(whole(read), bytes(thread, at), Ty::of(Scalar::F32, n));
        (0..n).map(|k| b.make(Op::Part(k), Ty::F32, &[v])).collect::<Vec<_>>()
    };
    let (x, y) = (vector(0), vector(32));
    for (k, v) in f(&mut b, &x, &y).into_iter().enumerate() {
        b.store(whole(write), bytes(thread, 4 * k as u32), v);
    }
    let p = b.finish();
    check::check(&p).unwrap();
    let text = print(&p, &Names::default()).unwrap();
    // Their lines stand in the order the writer finds best.
    let name = |end: &str| text.lines().find(|l| l.ends_with(end)).and_then(|l| l.split_whitespace().nth(1)).unwrap_or("none");
    let (a, b) = (name("(id.x));"), name("(id.x + 32));"));
    text.replace(a, "a").replace(b, "b")
}

/// The products of `order`, added up from the first.
fn sum(b: &mut Build, x: &[Value], y: &[Value], order: &[usize]) -> Value {
    let first = b.make(Op::FloatMul, Ty::F32, &[x[order[0]], y[order[0]]]);
    order[1..].iter().fold(first, |all, &k| b.make(Op::Fused, Ty::F32, &[x[k], y[k], all]))
}

#[track_caller]
fn has(text: &str, line: &str) {
    assert!(text.contains(line), "no `{line}` in\n{text}");
}

#[test]
fn products_in_the_order_of_a_dot_are_one() {
    let orders: [&[usize]; 3] = [&[1, 0], &[1, 0, 2], &[1, 0, 3, 2]];
    for order in orders {
        has(&text(order.len() as u8, |b, x, y| vec![sum(b, x, y, order)]), "dot(a, b)");
    }
}

#[test]
fn products_in_another_order_are_a_sum() {
    let t = text(3, |b, x, y| vec![sum(b, x, y, &[0, 1, 2])]);
    assert!(!t.contains("dot("), "{t}");
}

#[test]
fn a_dot_with_a_one_at_its_end() {
    let t = text(3, |b, x, y| {
        // z, 1, y, x: `dot(float4(a, 1), ...)` with a plain 1 times the last.
        let last = b.make(Op::Fused, Ty::F32, &[x[2], y[2], x[0]]);
        let two = b.make(Op::Fused, Ty::F32, &[x[1], y[1], last]);
        vec![b.make(Op::Fused, Ty::F32, &[x[0], y[0], two])]
    });
    // `a.x` is no part `w`, so this is none.
    assert!(!t.contains("dot("), "{t}");
    let t = text(4, |b, x, y| {
        let last = b.make(Op::Fused, Ty::F32, &[x[2], y[2], x[3]]);
        let two = b.make(Op::Fused, Ty::F32, &[x[1], y[1], last]);
        vec![b.make(Op::Fused, Ty::F32, &[x[0], y[0], two])]
    });
    has(&t, "dot(a, float4(b.xyz, 1.0))");
}

#[test]
fn the_root_of_a_square_is_a_length() {
    let order = [1, 0, 2];
    let root = |b: &mut Build, s| vec![b.make(Op::Root, Ty::F32, &[s])];
    has(
        &text(3, |b, x, _| {
            let s = sum(b, x, x, &order);
            root(b, s)
        }),
        "length(a)",
    );
    has(
        &text(3, |b, x, y| {
            let s = sum(b, x, y, &order);
            root(b, s)
        }),
        "sqrt(dot(a, b))",
    );
}

#[test]
fn a_vector_by_the_root_of_its_square_is_normalized() {
    let order = [1, 0, 2];
    let by = |b: &mut Build, x: &[Value], s| {
        let r = b.make(Op::ReciprocalRoot, Ty::F32, &[s]);
        x.iter().map(|&x| b.make(Op::FloatMul, Ty::F32, &[r, x])).collect::<Vec<_>>()
    };
    let t = text(3, |b, x, _| {
        let s = sum(b, x, x, &order);
        by(b, x, s)
    });
    has(&t, "normalize(a)");
    assert!(!t.contains("rsqrt"), "{t}");
    // By the root of another one.
    let t = text(3, |b, x, y| {
        let s = sum(b, y, y, &order);
        by(b, x, s)
    });
    has(&t, "rsqrt(dot(b, b))");
}

fn number(b: &mut Build, f: f32) -> Value {
    b.constant(Scalar::F32, f.to_bits())
}

/// `t * t * (three - 2 t)` of the place of `x` between 1 and 3.
fn curve(b: &mut Build, x: Value, three: f32) -> Value {
    let less = number(b, -1.0);
    let half = number(b, 0.5);
    let place = b.make(Op::FloatAdd, Ty::F32, &[x, less]);
    let place = b.make(Op::FloatMul, Ty::F32, &[place, half]);
    let t = b.make(Op::Saturate, Ty::F32, &[place]);
    let (two, three) = (number(b, -2.0), number(b, three));
    let line = b.make(Op::Fused, Ty::F32, &[t, two, three]);
    let square = b.make(Op::FloatMul, Ty::F32, &[t, t]);
    b.make(Op::FloatMul, Ty::F32, &[square, line])
}

#[test]
fn a_curve_between_two_edges_is_a_smoothstep() {
    has(&text(2, |b, x, _| vec![curve(b, x[0], 3.0)]), "smoothstep(1.0, 3.0, a.x)");
    let t = text(2, |b, x, _| vec![curve(b, x[0], 2.5)]);
    assert!(!t.contains("smoothstep"), "{t}");
}

#[test]
fn what_is_left_of_a_division() {
    for precise in [true, false] {
        let t = text(2, |b, x, y| {
            let below = b.make(Op::Reciprocal, Ty::F32, &[y[0]]);
            let quotient = b.make(Op::FloatMul, Ty::F32, &[x[0], below]);
            b.p.values[quotient.0 as usize].precise = precise;
            let whole = b.make(Op::Truncate, Ty::F32, &[quotient]);
            let less = b.make(Op::FloatNeg, Ty::F32, &[whole]);
            let v = b.make(Op::Fused, Ty::F32, &[less, y[0], x[0]]);
            b.p.values[v.0 as usize].precise = precise;
            vec![v]
        });
        assert_eq!(t.contains("a.x % b.x"), precise, "{t}");
    }
}

#[test]
fn a_variable_of_four_keeps_its_order() {
    let t = text(4, |b, x, y| {
        let joins: Vec<Join> = x.iter().map(|&v| b.join(v)).collect();
        let when = b.make(Op::IsFirstLane, Ty::BOOL, &[]);
        let sums: Vec<Value> = x.iter().zip(y).map(|(&x, &y)| b.make(Op::FloatAdd, Ty::F32, &[x, y])).collect();
        let set = |b: &mut Build| joins.iter().zip(&sums).for_each(|(&j, &v)| b.line(Stmt::Set(j, v)));
        b.choose(when, set, |_| {});
        joins.iter().map(|&j| b.read(j)).collect()
    });
    has(&t, " = a;");
    has(&t, " = a + b;");
}

#[test]
fn a_bare_number_is_a_word_before_its_bits_are_reversed() {
    let mut b = Build::new([8, 8, 1]);
    let write = b.resource(Class::Write, Shape::Bytes, entry(0));
    let thread = b.input(Input::DispatchThread(0), Ty::U32);
    let one = b.u32(1);
    let v = b.make(Op::ReverseBits, Ty::U32, &[one]);
    b.store(whole(write), bytes(thread, 0), v);
    has(&print(&b.finish(), &Names::default()).unwrap(), "reversebits(1u)");
}
