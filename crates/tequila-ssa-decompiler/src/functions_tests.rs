use super::*;
use crate::build::{Build, bytes, whole};
use crate::clean::{Bound, Class, Input, Shape};

fn begin(width: u8) -> (Build, Vec<Value>) {
    let mut b = Build::new([1; 3]);
    let x = (0..width).map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::F32)).collect();
    (b, x)
}

fn make(b: &mut Build, op: Op, args: &[Value]) -> Value {
    b.make(op, Ty::F32, args)
}

/// `dot(v, v)` as the compiler adds it up: y, x, z.
fn dot(b: &mut Build, v: &[Value]) -> Value {
    let mut order = v.to_vec();
    order.swap(0, 1);
    let first = make(b, Op::FloatMulZero, &[order[0]; 2]);
    order[1..].iter().fold(first, |sum, &c| make(b, Op::Fused, &[c, c, sum]))
}

/// What `f` makes of a vector, its square and the root of that, asked.
fn asked(f: impl FnOnce(&mut Build, &[Value], Value, Value)) -> Option<Square> {
    let (mut b, v) = begin(5);
    let sum = dot(&mut b, &v[..3]);
    let root = make(&mut b, Op::ReciprocalRoot, &[sum]);
    f(&mut b, &v, sum, root);
    let p = b.finish();
    normalize(&p, &Readers::new(&p), root)
}

#[test]
fn a_vector_over_its_length_is_known() {
    let known = asked(|b, v, _, root| {
        for &c in &v[..3] {
            make(b, Op::FloatMulZero, &[root, c]);
        }
    });
    let known = known.unwrap();
    assert_eq!((known.parts.len(), known.alone), (3, true));
    // One component, turned round, and times another number.
    assert!(asked(|b, v, _, root| {
        let minus = make(b, Op::FloatNeg, &[v[2]]);
        make(b, Op::FloatMulZero, &[minus, root]);
        let more = make(b, Op::FloatMulZero, &[v[0], v[4]]);
        make(b, Op::FloatMulZero, &[more, root]);
    })
    .is_some());
    // The length itself is asked for too.
    let known = asked(|b, v, sum, root| {
        make(b, Op::FloatMulZero, &[root, v[0]]);
        make(b, Op::Root, &[sum]);
    });
    assert!(!known.unwrap().alone);
}

#[test]
fn what_nearly_is_a_vector_over_its_length_is_none() {
    // Nobody reads it; another number over the length; the plain product, in
    // which the console has no number; the root by itself; its square.
    assert_eq!(asked(|_, _, _, _| {}), None);
    assert_eq!(asked(|b, v, _, root| { make(b, Op::FloatMulZero, &[root, v[3]]); }), None);
    assert_eq!(asked(|b, v, _, root| { make(b, Op::FloatMul, &[root, v[0]]); }), None);
    assert_eq!(asked(|b, _, _, root| { make(b, Op::FloatMulZero, &[root, root]); }), None);
    let also = |f: fn(&mut Build, Value)| {
        asked(move |b, v, _, root| {
            make(b, Op::FloatMulZero, &[root, v[0]]);
            f(b, root);
        })
    };
    assert!(also(|_, _| {}).is_some());
    assert_eq!(also(|b, root| { make(b, Op::Saturate, &[root]); }), None);
    assert_eq!(also(|b, root| { b.join(root); }), None);
    assert_eq!(
        also(|b, root| {
            let out = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
            b.store(whole(out), bytes(None, 0), root);
        }),
        None
    );
    // `dot(v, w)`, and a sum with something else in it.
    let of = |f: fn(&mut Build, &[Value]) -> Value| {
        let (mut b, v) = begin(3);
        let sum = f(&mut b, &v);
        let root = make(&mut b, Op::ReciprocalRoot, &[sum]);
        make(&mut b, Op::FloatMulZero, &[root, v[0]]);
        let p = b.finish();
        normalize(&p, &Readers::new(&p), root)
    };
    assert!(of(dot).is_some());
    assert_eq!(
        of(|b, v| {
            let first = make(b, Op::FloatMulZero, &[v[1], v[2]]);
            make(b, Op::Fused, &[v[0], v[0], first])
        }),
        None
    );
    assert_eq!(of(|b, v| make(b, Op::Fused, &[v[0], v[0], v[2]])), None);
    assert_eq!(of(|b, v| make(b, Op::FloatMulZero, &[v[0], v[0]])), None);
}

#[test]
fn a_power_is_known_by_all_its_readers() {
    let asked = |f: fn(&mut Build, &[Value]) -> Value| {
        let (mut b, v) = begin(3);
        let v = f(&mut b, &v);
        let p = b.finish();
        is_pow(&p, &Readers::new(&p), v)
    };
    assert!(asked(|b, v| {
        let log = make(b, Op::Log2, &[v[0]]);
        let y = make(b, Op::FloatMulZero, &[v[1], log]);
        make(b, Op::Exp2, &[y]);
        y
    }));
    // Read by a sum too; no power; the logarithm of no factor; a square of one.
    assert!(!asked(|b, v| {
            let log = make(b, Op::Log2, &[v[0]]);
            let y = make(b, Op::FloatMulZero, &[v[1], log]);
            make(b, Op::Exp2, &[y]);
            make(b, Op::FloatAdd, &[y, v[2]]);
            y
        }));
    assert!(!asked(|b, v| {
            let log = make(b, Op::Log2, &[v[0]]);
            make(b, Op::FloatMulZero, &[v[1], log])
        }));
    assert!(!asked(|b, v| {
            let y = make(b, Op::FloatMulZero, &[v[1], v[0]]);
            make(b, Op::Exp2, &[y]);
            y
        }));
    assert!(!asked(|b, v| {
            let log = make(b, Op::Log2, &[v[0]]);
            let y = make(b, Op::FloatMulZero, &[log, log]);
            make(b, Op::Exp2, &[y]);
            y
        }));
}

#[test]
fn a_part_over_the_length_names_the_sum() {
    let asked = |sum: &dyn Fn(&mut Build, &[Value]) -> Value, op: Op, part: usize| {
        let (mut b, v) = begin(3);
        let sum = sum(&mut b, &v);
        let root = make(&mut b, Op::ReciprocalRoot, &[sum]);
        let n = make(&mut b, op, &[v[part], root]);
        let p = b.finish();
        over_length(&p, p.def(n)).map(|s| s == sum)
    };
    let squares = |b: &mut Build, v: &[Value]| dot(b, &v[..2]);
    assert_eq!(asked(&squares, Op::FloatMulZero, 0), Some(true));
    assert_eq!(asked(&squares, Op::FloatMulZero, 2), None);
    assert_eq!(asked(&squares, Op::FloatMul, 0), None);
    let and = |k: f32| {
        move |b: &mut Build, v: &[Value]| {
            let k = b.f32(k);
            make(b, Op::Fused, &[v[0], v[0], k])
        }
    };
    assert_eq!(asked(&and(0.01), Op::FloatMulZero, 0), Some(true));
    // Below the square, or nobody knows.
    assert_eq!(asked(&and(-0.01), Op::FloatMulZero, 0), None);
    assert_eq!(asked(&|b, v| make(b, Op::Fused, &[v[0], v[0], v[1]]), Op::FloatMulZero, 0), None);
}
