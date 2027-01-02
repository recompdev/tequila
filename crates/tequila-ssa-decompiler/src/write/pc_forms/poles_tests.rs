use super::*;
use crate::build::{Build, bytes, whole};
use crate::clean::{Bound, Class, Compare, Def, ResourceId, Shape, check};
use crate::run::{Memory, run as compute};
use crate::write::pc_forms::products;

const INFINITY: f32 = f32::INFINITY;

/// Three floats from a buffer that the program writes to; its first word is what
/// comes out.
fn begin() -> (Build, ResourceId, [Value; 3]) {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
    let x = [0, 4, 8].map(|at| b.load(whole(out), bytes(None, at), Ty::F32));
    (b, out, x)
}

fn make(b: &mut Build, op: Op, args: &[Value]) -> Value {
    b.make(op, Ty::F32, args)
}

fn after(p: &Clean, x: [f32; 3]) -> f32 {
    let mut memory = Memory { buffers: vec![x.map(f32::to_bits).to_vec()], ..Memory::default() };
    compute(p, [1; 3], &mut memory).unwrap();
    f32::from_bits(memory.buffers[0][0])
}

/// The program that writes `f`, as the console runs it and with its products in
/// their PC form.
fn both(f: impl Fn(&mut Build, [Value; 3]) -> Value) -> [Clean; 2] {
    let (mut b, out, x) = begin();
    let r = f(&mut b, x);
    b.store(whole(out), bytes(None, 0), r);
    let console = b.finish();
    let mut ours = console.clone();
    products(&mut ours);
    check::check(&ours).unwrap();
    [console, ours]
}

fn count(p: &Clean, op: Op) -> usize {
    let lines = p.bodies.iter().flatten();
    lines.filter(|s| matches!(s, Stmt::Let(v) if p.def(*v).op == op)).count()
}

/// How many lines hold a value below a limit of this pass.
fn limits(p: &Clean) -> usize {
    let limit = |&a: &Value| a != Value::NONE && p.constant(a).is_some_and(|k| f32::from_bits(k).abs() == MOST);
    let holds = |d: &Def| matches!(d.op, Op::FloatMin | Op::FloatMax) && d.args.iter().any(limit);
    p.bodies.iter().flatten().filter(|s| matches!(s, Stmt::Let(v) if holds(p.def(*v)))).count()
}

#[track_caller]
fn alike([console, ours]: &[Clean; 2], x: [f32; 3]) {
    let (a, b) = (after(console, x), after(ours, x));
    assert!(a == b || a.is_nan() && b == 0.0 || (a - b).abs() <= 1e-6 * a.abs(), "{x:?}: {a} {b}");
}

/// `x * 0.5 + 0.5`.
fn half_up(b: &mut Build, x: Value) -> Value {
    let half = b.f32(0.5);
    make(b, Op::Fused, &[x, half, half])
}

#[test]
fn a_clamp_behind_an_offset_sees_the_0() {
    let p = both(|b, [x, y, _]| {
        let over = make(b, Op::Reciprocal, &[y]);
        let u = make(b, Op::FloatMulZero, &[x, over]);
        let u = half_up(b, u);
        make(b, Op::Saturate, &[u])
    });
    assert_eq!(([Op::Select, Op::FloatAdd].map(|op| count(&p[1], op)), limits(&p[1])), ([0, 1], 0));
    assert_eq!(after(&p[1], [0.0; 3]), 0.5);
    for x in [[0.0, -0.0, 0.0], [3.0, 0.0, 0.0], [-3.0, 0.0, 0.0], [-0.25, 0.5, 0.0], [0.0, INFINITY, 0.0], [0.5, f32::NAN, 0.0]] {
        alike(&p, x);
    }
}

/// What is only written is what the console writes: the infinity, not a limit.
#[test]
fn a_division_that_is_written_is_left() {
    let p = both(|b, [x, y, z]| {
        let over = make(b, Op::Reciprocal, &[y]);
        let u = make(b, Op::FloatMulZero, &[x, over]);
        make(b, Op::FloatAdd, &[u, z])
    });
    assert_eq!((count(&p[1], Op::FloatAdd), limits(&p[1])), (1, 0));
    assert_eq!(after(&p[1], [2.0, 0.0, 7.0]), INFINITY);
}

/// For 0 and for no number these are 0.
#[test]
fn where_nothing_is_lost_nothing_is_added() {
    for clamp in [false, true] {
        let p = both(|b, [x, y, z]| {
            let over = make(b, Op::Reciprocal, &[y]);
            let u = make(b, Op::FloatMulZero, &[x, over]);
            let u = make(b, Op::FloatMul, &[u, z]);
            if clamp { make(b, Op::Saturate, &[u]) } else { u }
        });
        assert_eq!(count(&p[1], Op::FloatAdd), 0);
        [[0.0, 0.0, 2.0], [1.0, 4.0, 2.0]].into_iter().for_each(|x| alike(&p, x));
    }
}

/// `y / dot(x, x)`: the least number goes into the first product.
#[test]
fn a_sum_of_squares_costs_nothing() {
    for (op, least) in [(Op::Reciprocal, 1.0 / MOST), (Op::ReciprocalRoot, f32::MIN_POSITIVE)] {
        let p = both(|b, [x, y, z]| {
            let first = make(b, Op::FloatMulZero, &[x, x]);
            let sum = make(b, Op::Fused, &[y, y, first]);
            let over = make(b, op, &[sum]);
            let u = make(b, Op::FloatMulZero, &[z, over]);
            let u = half_up(b, u);
            make(b, Op::Saturate, &[u])
        });
        assert_eq!(([Op::Select, Op::FloatAdd, Op::Fused].map(|op| count(&p[1], op)), limits(&p[1])), ([0, 0, 3], 0));
        assert!(p[1].values.iter().any(|d| d.op == Op::Constant(least.to_bits())));
        assert_eq!(after(&p[1], [0.0; 3]), 0.5);
        [[3.0, 4.0, 5.0], [1e-3, 0.0, 1.0], [f32::NAN, 1.0, 1.0]].into_iter().for_each(|x| alike(&p, x));
    }
}

/// `r * x` is 0 on the console for an infinite `r` and no `x`, and `r * x + 0.5`
/// as one line is no number.
#[test]
fn a_reader_where_no_zero_wins_sees_the_infinity() {
    let p = both(|b, [x, y, z]| {
        let y = make(b, Op::Saturate, &[y]);
        let over = make(b, Op::ReciprocalRoot, &[y]);
        let u = make(b, Op::FloatMulZero, &[x, over]);
        let u = half_up(b, u);
        let u = make(b, Op::Saturate, &[u]);
        let half = b.f32(0.5);
        let w = make(b, Op::Fused, &[x, over, half]);
        let w = make(b, Op::Saturate, &[w]);
        make(b, Op::Fused, &[w, z, u])
    });
    assert_eq!(limits(&p[1]), 1);
    assert_eq!(after(&p[0], [0.0, 0.0, 10.0]), 0.5);
    [[0.0, 0.0, 10.0], [0.5, 4.0, 10.0], [1.0, 0.0, 10.0]].into_iter().for_each(|x| alike(&p, x));
}

/// The same root of an `x` that may be below 0: no number then, in both readers.
#[test]
fn a_root_of_what_is_below_0_is_made_twice() {
    let p = both(|b, [x, y, z]| {
        let over = make(b, Op::ReciprocalRoot, &[y]);
        let u = make(b, Op::FloatMulZero, &[x, over]);
        let u = half_up(b, u);
        let u = make(b, Op::Saturate, &[u]);
        let w = make(b, Op::Fused, &[z, over, u]);
        make(b, Op::Saturate, &[w])
    });
    assert_eq!((count(&p[1], Op::ReciprocalRoot), limits(&p[1])), (2, 0));
    [[0.0, 0.0, 1.0], [0.0, 0.0, -1.0], [1.0, -1.0, 1.0], [0.5, 4.0, 0.25]].into_iter().for_each(|x| alike(&p, x));
}

/// `min(pow(x, y), 0.75)` is 0.75 for an `x` below 0. A limit would hide that.
#[test]
fn what_the_program_makes_no_number_stays_that() {
    let p = both(|b, [x, y, _]| {
        let log = make(b, Op::Log2, &[x]);
        let u = make(b, Op::FloatMulZero, &[log, y]);
        let u = make(b, Op::Exp2, &[u]);
        let most = b.f32(0.75);
        make(b, Op::FloatMin, &[u, most])
    });
    assert_eq!(limits(&p[1]), 0);
    [[-1.0, 2.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 0.0], [0.5, 2.0, 0.0]].into_iter().for_each(|x| alike(&p, x));
}

/// `pow(x, y)` of an `x` that is not below 0: 0 to the 0 is 1.
#[test]
fn a_power_of_no_number_below_0_has_a_limit() {
    let p = both(|b, [x, y, _]| {
        let size = make(b, Op::Saturate, &[x]);
        let log = make(b, Op::Log2, &[size]);
        let u = make(b, Op::FloatMulZero, &[log, y]);
        make(b, Op::Exp2, &[u])
    });
    assert_eq!((count(&p[1], Op::Select), limits(&p[1])), (0, 1));
    for x in [0.0, 1e-30, 0.25, 1.0] {
        [0.0, 0.01, 2.2, -1.0].into_iter().for_each(|y| alike(&p, [x, y, 0.0]));
    }
}

/// A picture has no `exp2(200)`; a branch may.
#[test]
fn a_power_of_two_is_held_for_a_branch() {
    let of = |b: &mut Build, [x, y, _]: [Value; 3]| {
        let power = make(b, Op::Exp2, &[y]);
        let u = make(b, Op::FloatMulZero, &[x, power]);
        half_up(b, u)
    };
    let picture = both(|b, x| {
        let (u, most) = (of(b, x), b.f32(9.0));
        make(b, Op::FloatMin, &[u, most])
    });
    assert_eq!(limits(&picture[1]), 0);
    let (mut b, out, x) = begin();
    let x = [make(&mut b, Op::Saturate, &[x[0]]), make(&mut b, Op::FloatMax, &[x[1], x[2]]), x[2]];
    let u = of(&mut b, x);
    let k = b.f32(0.25);
    let more = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[k, u]);
    b.choose(more, |b| b.store(whole(out), bytes(None, 0), k), |_| {});
    let console = b.finish();
    let mut ours = console.clone();
    products(&mut ours);
    let p = [console, ours];
    assert_eq!((count(&p[1], Op::Select), limits(&p[1])), (0, 1));
    for x in [[0.0, 200.0, 0.0], [1.0, 200.0, 0.0], [0.5, 1.0, 0.0]] {
        assert_eq!(after(&p[0], x), after(&p[1], x), "{x:?}");
    }
}

/// `1 / -|x|` is the infinity below 0.
#[test]
fn what_is_not_above_0_gets_less() {
    let p = both(|b, [x, y, _]| {
        let size = make(b, Op::FloatAbs, &[y]);
        let less = make(b, Op::FloatNeg, &[size]);
        let over = make(b, Op::Reciprocal, &[less]);
        let u = make(b, Op::FloatMulZero, &[x, over]);
        let u = half_up(b, u);
        make(b, Op::Saturate, &[u])
    });
    [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0; 3], [0.5, 2.0, 0.0]].into_iter().for_each(|x| alike(&p, x));
}

/// `p = x / (k * 2.88)`, `saturate(sign(p) * sqrt(|p|) * 0.5 + 0.5)`: a material
/// whose `k` is 0 has 0.5, the middle, where a plain product gave 0.
#[test]
fn a_material_number_of_0_gives_the_middle() {
    let p = both(|b, [x, k, _]| {
        let size = b.f32(2.879521);
        let below = make(b, Op::FloatMulZero, &[k, size]);
        let over = make(b, Op::Reciprocal, &[below]);
        let u = make(b, Op::FloatMulZero, &[x, over]);
        let size = make(b, Op::FloatAbs, &[u]);
        let root = make(b, Op::Root, &[size]);
        let bits = [u, root].map(|v| b.make(Op::Bits, Ty::U32, &[v]));
        let sign = b.u32(1 << 31);
        let word = b.make(Op::SelectBits, Ty::U32, &[sign, bits[0], bits[1]]);
        let signed = make(b, Op::Bits, &[word]);
        let u = half_up(b, signed);
        make(b, Op::Saturate, &[u])
    });
    assert_eq!(after(&p[1], [0.0; 3]), 0.5);
    [[0.1, 0.0, 0.0], [-0.1, 0.0, 0.0], [0.1, 0.5, 0.0], [-0.1, 0.5, 0.0]].into_iter().for_each(|x| alike(&p, x));
}
