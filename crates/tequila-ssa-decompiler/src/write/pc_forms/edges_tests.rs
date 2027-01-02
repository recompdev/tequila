use super::*;
use crate::build::{Build, bytes, whole};
use crate::clean::{Bound, Class, Compare, ResourceId, Shape, Ty, check};
use crate::run::{Memory, run as compute};
use crate::write::pc_forms::products;

const INFINITY: f32 = f32::INFINITY;

/// Four floats from a buffer that the program writes to.
fn begin() -> (Build, ResourceId, [Value; 4]) {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
    let x = [0, 4, 8, 12].map(|at| b.load(whole(out), bytes(None, at), Ty::F32));
    (b, out, x)
}

fn make(b: &mut Build, op: Op, args: &[Value]) -> Value {
    b.make(op, Ty::F32, args)
}

fn after(p: &Clean, x: [f32; 4]) -> [f32; 4] {
    let mut memory = Memory { buffers: vec![x.map(f32::to_bits).to_vec()], ..Memory::default() };
    compute(p, [1; 3], &mut memory).unwrap();
    let words = memory.buffers.remove(0);
    [0, 1, 2, 3].map(|n| f32::from_bits(words[n]))
}

/// The program as the console runs it, and with its products in their PC form.
fn both(b: Build) -> [Clean; 2] {
    let console = b.finish();
    let mut ours = console.clone();
    products(&mut ours);
    check::check(&ours).unwrap();
    [console, ours]
}

fn alike(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(&a, b)| a == b || a.is_nan() && b.is_nan() || (a - b).abs() <= 1e-6 * a.abs().max(b.abs()))
}

fn count(p: &Clean, op: Op) -> usize {
    p.values.iter().filter(|d| d.op == op).count()
}

/// `normalize(x.xyz) * 0.5 + 0.5`; `length`: and the length in the last word.
fn unit(length: bool) -> [Clean; 2] {
    let (mut b, out, x) = begin();
    let half = b.f32(0.5);
    let first = make(&mut b, Op::FloatMulZero, &[x[1], x[1]]);
    let sum = make(&mut b, Op::Fused, &[x[0], x[0], first]);
    let sum = make(&mut b, Op::Fused, &[x[2], x[2], sum]);
    let root = make(&mut b, Op::ReciprocalRoot, &[sum]);
    for n in 0..3 {
        let part = make(&mut b, Op::FloatMulZero, &[root, x[n]]);
        let part = make(&mut b, Op::Fused, &[part, half, half]);
        b.store(whole(out), bytes(None, 4 * n as u32), part);
    }
    if length {
        let size = make(&mut b, Op::Root, &[sum]);
        b.store(whole(out), bytes(None, 12), size);
    }
    both(b)
}

#[test]
fn the_vector_with_no_length_is_0() {
    for length in [false, true] {
        let [console, ours] = unit(length);
        // In the first product, or a line of its own: the length stays 0.
        assert_eq!(count(&ours, Op::FloatAdd), usize::from(length));
        assert_eq!(after(&ours, [0.0; 4]), [0.5, 0.5, 0.5, 0.0]);
        for x in [[3.0, 0.0, -4.0], [1e-14, 0.0, 0.0], [0.0, 1e18, 1e18], [0.0, 0.0, -1.0]] {
            let x = [x[0], x[1], x[2], 0.0];
            assert!(alike(after(&console, x), after(&ours, x)), "{x:?}");
        }
    }
}

/// Not made a number that is wrong: a huge one, or a bright spot.
#[test]
fn a_vector_that_is_no_number_has_no_direction() {
    let (mut b, out, x) = begin();
    let first = make(&mut b, Op::FloatMulZero, &[x[1], x[1]]);
    let sum = make(&mut b, Op::Fused, &[x[0], x[0], first]);
    let root = make(&mut b, Op::ReciprocalRoot, &[sum]);
    let part = make(&mut b, Op::FloatMulZero, &[root, x[0]]);
    b.store(whole(out), bytes(None, 0), part);
    let [_, ours] = both(b);
    assert_eq!(after(&ours, [2.0, f32::NAN, 0.0, 0.0])[0], 0.0);
}

/// A root that somebody else reads is an infinity to him, as on the console.
#[test]
fn one_over_the_length_stays_infinite() {
    let (mut b, out, x) = begin();
    let first = make(&mut b, Op::FloatMulZero, &[x[1], x[1]]);
    let sum = make(&mut b, Op::Fused, &[x[0], x[0], first]);
    let root = make(&mut b, Op::ReciprocalRoot, &[sum]);
    let part = make(&mut b, Op::FloatMulZero, &[root, x[0]]);
    b.store(whole(out), bytes(None, 0), part);
    b.store(whole(out), bytes(None, 4), root);
    let [_, ours] = both(b);
    assert_eq!(after(&ours, [0.0; 4])[..2], [0.0, INFINITY]);
}

/// `pow(x, y) * z`: the logarithm is 0 where `y` is, for this power alone.
#[test]
fn a_power_of_0_is_1() {
    let (mut b, out, x) = begin();
    let log = make(&mut b, Op::Log2, &[x[0]]);
    let y = make(&mut b, Op::FloatMulZero, &[log, x[1]]);
    let power = make(&mut b, Op::Exp2, &[y]);
    let r = make(&mut b, Op::FloatMul, &[power, x[2]]);
    b.store(whole(out), bytes(None, 0), r);
    let [console, ours] = both(b);
    for x in [-2.0, 0.0, 0.25, 1.0, 3.0, INFINITY] {
        for y in [0.0, 0.5, 2.0, -1.0] {
            let of = [x, y, 7.0, 0.0];
            assert!(alike(after(&console, of), after(&ours, of)), "pow({x}, {y})");
        }
    }
    assert_eq!(after(&ours, [0.0, 0.0, 7.0, 0.0])[0], 7.0);
}

#[test]
fn a_power_that_has_no_edge_is_left() {
    let guards = |x: Option<f32>, y: Option<f32>| {
        let (mut b, out, v) = begin();
        let x = x.map_or(v[0], |k| b.f32(k));
        let y = match y {
            Some(k) => b.f32(k),
            None => make(&mut b, Op::Saturate, &[v[1]]),
        };
        let log = make(&mut b, Op::Log2, &[x]);
        let y = make(&mut b, Op::FloatMulZero, &[log, y]);
        let r = make(&mut b, Op::Exp2, &[y]);
        b.store(whole(out), bytes(None, 0), r);
        let [_, ours] = both(b);
        count(&ours, Op::Select)
    };
    assert_eq!([guards(None, None), guards(None, Some(2.2)), guards(Some(2.0), None)], [1, 0, 0]);
}

/// A branch on the length of nothing: no guard where the root is finite, for
/// parts that are numbers.
#[test]
fn a_direction_that_steers_needs_no_guard() {
    let (mut b, out, x) = begin();
    let v = [x[0], x[1]].map(|x| make(&mut b, Op::Saturate, &[x]));
    let first = make(&mut b, Op::FloatMulZero, &[v[1], v[1]]);
    let sum = make(&mut b, Op::Fused, &[v[0], v[0], first]);
    let root = make(&mut b, Op::ReciprocalRoot, &[sum]);
    let part = make(&mut b, Op::FloatMulZero, &[root, v[0]]);
    let half = b.f32(0.5);
    let less = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[part, half]);
    b.choose(less, |b| b.store(whole(out), bytes(None, 0), half), |_| {});
    let [console, ours] = both(b);
    assert_eq!(count(&ours, Op::Select), 0);
    for x in [[0.0; 4], [1.0, 0.0, 0.0, 0.0], [0.1, 0.9, 0.0, 0.0]] {
        assert_eq!(after(&console, x), after(&ours, x));
    }
}
