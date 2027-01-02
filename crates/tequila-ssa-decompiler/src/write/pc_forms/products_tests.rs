use super::*;
use crate::build::{Build, bytes, whole};
use crate::clean::{At, Atomic, Bound, Class, Input, Interpolation, Parameter, Place, ResourceId, Semantic, Shape, Stage, check};
use crate::run::{Memory, run as compute};

/// A program that reads two floats and may write one.
fn begin() -> (Build, [Value; 2], ResourceId) {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
    let x = [0, 1].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::F32));
    (b, x, out)
}

fn answer(p: &Clean, x: [f32; 2]) -> f32 {
    let mut memory = Memory { buffers: vec![vec![0]], root: vec![x.map(f32::to_bits).to_vec()], ..Memory::default() };
    compute(p, [1; 3], &mut memory).unwrap();
    f32::from_bits(memory.buffers[0][0])
}

/// The program after the pass, with it checked.
fn passed(p: &Clean) -> Clean {
    let mut p = p.clone();
    assert!(run(&mut p));
    check::check(&p).unwrap();
    p
}

/// The operations of the lines, in order.
fn lines(p: &Clean) -> Vec<Op> {
    p.body(p.main).iter().filter_map(|s| if let Stmt::Let(v) = s { Some(p.def(*v).op) } else { None }).collect()
}

/// The choices, and the products held by the smaller of them and 0.
fn guards(p: &Clean) -> usize {
    let held = |d: &Def| d.op == Op::FloatMin && p.def(d.args[0]).op == Op::FloatMul && p.constant(d.args[1]) == Some(0);
    p.values.iter().filter(|d| d.op == Op::Select || held(d)).count()
}

/// A branch that asks `v`, with nothing to see: a product behind `v` is guarded.
fn decides(b: &mut Build, out: ResourceId, v: Value) {
    let (k, zero) = (b.f32(2.5), b.f32(0.0));
    let less = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[v, k]);
    b.choose(less, |b| b.store(whole(out), bytes(None, 1 << 20), zero), |_| {});
}

/// `(x * (1 / y) + 5) * w`: a guard on the whole would make it 0.
#[test]
fn a_guard_is_on_the_product_itself() {
    let (mut b, [x, y], out) = begin();
    let (five, w) = (b.f32(5.0), b.f32(3.0));
    let over = b.make(Op::Reciprocal, Ty::F32, &[y]);
    let u = b.make(Op::FloatMulZero, Ty::F32, &[x, over]);
    let u = b.make(Op::FloatAdd, Ty::F32, &[u, five]);
    let r = b.make(Op::FloatMulZero, Ty::F32, &[u, w]);
    b.store(whole(out), bytes(None, 0), r);
    decides(&mut b, out, r);
    let p = b.finish();
    let p = passed(&p);
    assert_eq!(answer(&p, [0.0, 0.0]), 15.0);
    assert_eq!(answer(&p, [2.0, 4.0]), 16.5);
}

/// An infinity times what is never 0 is no NaN, on either side of the product.
#[test]
fn a_factor_that_is_never_zero_needs_no_guard() {
    let guarded = |factor: fn(&mut Build, Value) -> Value| {
        let (mut b, [x, y], out) = begin();
        let log = b.make(Op::Log2, Ty::F32, &[x]);
        let other = factor(&mut b, y);
        let r = b.make(Op::FloatMulZero, Ty::F32, &[other, log]);
        let r = b.make(Op::FusedZero, Ty::F32, &[r, other, y]);
        decides(&mut b, out, r);
        guards(&passed(&b.finish()))
    };
    assert_eq!(guarded(|b, _| b.f32(-0.5)), 0);
    // The first product is 0 then, and the second one has no infinity.
    assert_eq!(guarded(|b, _| b.f32(0.0)), 1);
    assert_eq!(guarded(|b, _| b.f32(1e-40)), 1);
    assert_eq!(guarded(|_, y| y), 2);
    let (mut b, [x, y], out) = begin();
    let log = b.make(Op::Log2, Ty::F32, &[x]);
    for k in [0.0, -1.0, 0.5] {
        let k = b.f32(k);
        let other = b.make(Op::FloatMax, Ty::F32, &[y, k]);
        let r = b.make(Op::FloatMulZero, Ty::F32, &[log, other]);
        decides(&mut b, out, r);
    }
    assert_eq!(guards(&passed(&b.finish())), 2, "a maximum above 0 alone is never 0");
}

/// The first part of a dot product of a vector with itself.
#[test]
fn a_square_needs_no_guard() {
    let (mut b, [x, _], out) = begin();
    let over = b.make(Op::Reciprocal, Ty::F32, &[x]);
    let less = b.make(Op::FloatNeg, Ty::F32, &[over]);
    let r = b.make(Op::FloatMulZero, Ty::F32, &[less, over]);
    let r = b.make(Op::MulAddZero, Ty::F32, &[over, over, r]);
    b.store(whole(out), bytes(None, 0), r);
    decides(&mut b, out, r);
    let p = b.finish();
    let after = passed(&p);
    assert_eq!(guards(&after), 0);
    for x in [2.0, f32::INFINITY, 0.25] {
        assert_eq!(answer(&after, [x, 0.0]).to_bits(), answer(&p, [x, 0.0]).to_bits());
    }
}

/// `x * (1 / y) * z * |w|`, all of which may be 0 or no number: one choice at
/// the end, and a product that another line reads too keeps its own.
#[test]
fn a_chain_of_products_has_one_choice() {
    let chain = |seen: bool| {
        let (mut b, [x, y], out) = begin();
        let [z, w] = [4, 8].map(|at| b.load(whole(out), bytes(None, at), Ty::F32));
        let over = b.make(Op::Reciprocal, Ty::F32, &[y]);
        let product = |b: &mut Build, x, y| b.make(Op::FloatMulZero, Ty::F32, &[x, y]);
        let first = product(&mut b, x, over);
        let second = product(&mut b, z, first);
        let third = product(&mut b, second, w);
        b.store(whole(out), bytes(None, 0), third);
        decides(&mut b, out, third);
        if seen {
            b.store(whole(out), bytes(None, 4), first);
        }
        b.finish()
    };
    assert_eq!([false, true].map(|seen| guards(&passed(&chain(seen)))), [1, 2]);
    const SOME: [f32; 6] = [0.0, -0.0, 0.5, -3.0, f32::INFINITY, f32::NAN];
    for seen in [false, true] {
        let before = chain(seen);
        let after = passed(&before);
        for n in 0..6 * 6 * 6 * 6 {
            let [x, y, z, w] = [1, 6, 36, 216].map(|by| SOME[n / by % 6]);
            let [a, b] = [&before, &after].map(|p| {
                let root = vec![[x, y].map(f32::to_bits).to_vec()];
                let mut memory = Memory { buffers: vec![[0.0, z, w].map(f32::to_bits).to_vec()], root, ..Memory::default() };
                compute(p, [1; 3], &mut memory).unwrap();
                memory.buffers.remove(0).into_iter().map(f32::from_bits).collect::<Vec<_>>()
            });
            let same = a.iter().zip(&b).all(|(a, b)| a == b || a.is_nan() && b.is_nan());
            // An input counts as a number that is not infinite. No number in
            // memory is 0 behind a guard, and what a store gets is one.
            let held = [z, w].iter().any(|x| x.is_nan()) && a.iter().zip(&b).all(|(a, b)| a.is_nan() && (*b == 0.0 || b.is_nan()) || a == b);
            assert!(same || held || !x.is_finite() || !y.is_finite(), "{x} {y} {z} {w}: {a:?} {b:?}");
        }
    }
}

/// An infinity in the history times a weight of 0. Plain, the NaN is written
/// and read again in every frame after; here a 0 is, and the next frame is right.
#[test]
fn a_nan_does_not_stay_in_the_history() {
    let (mut b, [weight, new], out) = begin();
    let old = b.load(whole(out), bytes(None, 0), Ty::F32);
    let r = b.make(Op::MulAddZero, Ty::F32, &[weight, old, new]);
    b.store(whole(out), bytes(None, 0), r);
    let p = b.finish();
    let frame = |p: &Clean, old: f32| {
        let root = vec![[0.0, 0.25].map(f32::to_bits).to_vec()];
        let mut memory = Memory { buffers: vec![vec![old.to_bits()]], root, ..Memory::default() };
        compute(p, [1; 3], &mut memory).unwrap();
        f32::from_bits(memory.buffers[0][0])
    };
    let pc = passed(&p);
    assert_eq!(frame(&pc, f32::INFINITY), 0.0);
    assert_eq!(frame(&pc, 0.0), 0.25);
    let mut plain = p.clone();
    each_line(&mut plain, |e, line| {
        let &mut Stmt::Let(v) = line else { return false };
        let d = *e.p.def(v);
        gone(&d) && {
            put(e, &FUSED, v, &d.args);
            true
        }
    });
    assert!(frame(&plain, f32::INFINITY).is_nan());
}

/// The product of two inputs; one with a clamped factor; one that only a
/// clamp reads: all plain, and nothing to clean at the store.
#[test]
fn a_product_without_a_reason_is_plain() {
    let (mut b, [x, y], out) = begin();
    let r = b.make(Op::FloatMulZero, Ty::F32, &[x, y]);
    let over = b.make(Op::Reciprocal, Ty::F32, &[y]);
    let held = b.make(Op::Saturate, Ty::F32, &[over]);
    let r = b.make(Op::MulAddZero, Ty::F32, &[x, held, r]);
    let wild = b.make(Op::FloatMulZero, Ty::F32, &[x, over]);
    let zero = b.f32(0.0);
    let tame = b.make(Op::FloatMax, Ty::F32, &[wild, zero]);
    let r = b.make(Op::FloatAdd, Ty::F32, &[r, tame]);
    b.store(whole(out), bytes(None, 0), r);
    let p = b.finish();
    assert_eq!(guards(&passed(&p)), 0);
}

/// The smaller of two products that are both no number is no number either, and
/// `min(x * (1 / y), 1)` is 0 on the console for zeros, not 1.
#[test]
fn a_minimum_does_not_hide_what_is_no_number() {
    let (mut b, [x, y], out) = begin();
    let over = b.make(Op::ReciprocalRoot, Ty::F32, &[y]);
    let two = b.f32(2.0);
    let twice = b.make(Op::FloatMul, Ty::F32, &[x, two]);
    let [one, other] = [x, twice].map(|x| b.make(Op::FloatMulZero, Ty::F32, &[x, over]));
    let least = b.make(Op::FloatMin, Ty::F32, &[one, other]);
    let end = b.f32(1.75);
    let under = b.make(Op::FloatMin, Ty::F32, &[other, end]);
    let r = b.make(Op::FloatAdd, Ty::F32, &[least, under]);
    b.store(whole(out), bytes(None, 0), r);
    decides(&mut b, out, least);
    let p = b.finish();
    assert_eq!(answer(&passed(&p), [0.0, 0.0]), 0.0);
    assert_eq!(answer(&passed(&p), [3.0, 4.0]), 3.25);
}

/// `x * rsqrt(y) < 1` chooses an arm: a NaN would take the other one.
#[test]
fn a_product_that_decides_is_guarded() {
    let (mut b, [x, y], out) = begin();
    let (one, two) = (b.f32(1.0), b.f32(2.0));
    let over = b.make(Op::ReciprocalRoot, Ty::F32, &[y]);
    let r = b.make(Op::FloatMulZero, Ty::F32, &[x, over]);
    let less = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[r, one]);
    b.choose(less, |b| b.store(whole(out), bytes(None, 0), one), |b| b.store(whole(out), bytes(None, 0), two));
    let p = b.finish();
    assert_eq!(answer(&passed(&p), [0.0, 0.0]), 1.0);
}

/// `(uint)(x * y - 1)` where the exact product is just below 1 and the rounded
/// one is 1: fused, the float is below 0.
#[test]
fn a_sum_made_into_a_whole_number_is_rounded_as_the_console_does() {
    let (x, y) = (1.0 + f32::EPSILON, 1.0 - f32::EPSILON);
    let build = |whole_number: bool| {
        let (mut b, [x, y], out) = begin();
        let less = b.f32(-1.0);
        let r = b.make(Op::MulAdd, Ty::F32, &[x, y, less]);
        let r = if whole_number {
            let r = b.make(Op::FloorToSigned, Ty::I32, &[r]);
            b.make(Op::SignedToFloat, Ty::F32, &[r])
        } else {
            r
        };
        b.store(whole(out), bytes(None, 0), r);
        b.finish()
    };
    let p = passed(&build(true));
    assert_eq!(lines(&p)[..2], [Op::FloatMul, Op::FloatAdd]);
    assert_eq!(answer(&p, [x, y]), 0.0);
    // Only a colour: the driver may fuse it, and the last bit differs.
    let p = passed(&build(false));
    assert_eq!(lines(&p), [Op::Fused]);
    assert!(answer(&p, [x, y]) < 0.0);
}

/// Two programs compute one position; one of them also has other uses for
/// it. What `precise` marks has one form in both.
#[test]
fn a_precise_sum_has_one_form_in_every_program() {
    let build = |more: bool| {
        let (mut b, [x, y], out) = begin();
        let r = b.make(Op::MulAdd, Ty::F32, &[x, y, y]);
        b.p.values[r.0 as usize].precise = true;
        b.store(whole(out), bytes(None, 0), r);
        if more {
            let at = b.make(Op::FloatToUnsigned, Ty::U32, &[r]);
            b.store(whole(out), bytes(None, 4), at);
        }
        b.finish()
    };
    let [depth, colour] = [false, true].map(|more| passed(&build(more)));
    assert_eq!(lines(&depth), [Op::FloatMul, Op::FloatAdd]);
    assert_eq!(lines(&colour)[..2], lines(&depth));
    assert!(depth.values.iter().filter(|d| lines(&depth).contains(&d.op)).all(|d| d.precise));
}

/// What a program of two floats stores, on the console and with its products
/// in their PC form.
struct Both {
    console: Clean,
    pc: Clean,
}

impl Both {
    fn new(build: impl Fn(&mut Build, [Value; 2]) -> Value) -> Self {
        Self::of(false, build)
    }

    /// The same where a branch asks what is stored.
    fn asked(build: impl Fn(&mut Build, [Value; 2]) -> Value) -> Self {
        Self::of(true, build)
    }

    fn of(asked: bool, build: impl Fn(&mut Build, [Value; 2]) -> Value) -> Self {
        let mut b = Build::new([1; 3]);
        let out = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
        let x = [0, 4].map(|at| b.load(whole(out), bytes(None, at), Ty::F32));
        let r = build(&mut b, x);
        b.store(whole(out), bytes(None, 0), r);
        if asked {
            decides(&mut b, out, r);
        }
        let console = b.finish();
        let mut pc = console.clone();
        run(&mut pc);
        check::check(&pc).unwrap();
        Self { console, pc }
    }

    fn answers(&self, x: [f32; 2]) -> [f32; 2] {
        [&self.console, &self.pc].map(|p| {
            let mut memory = Memory { buffers: vec![x.map(f32::to_bits).to_vec()], ..Memory::default() };
            compute(p, [1; 3], &mut memory).unwrap();
            f32::from_bits(memory.buffers[0][0])
        })
    }
}

fn op(b: &mut Build, op: Op, args: &[Value]) -> Value {
    b.make(op, Ty::F32, args)
}

const X: [f32; 9] = [f32::NEG_INFINITY, -4.0, -0.5, 0.0, 0.25, 1.0, 3.0, f32::INFINITY, f32::NAN];

/// Where the console's answer is a number, so is this one, and the same, if a
/// branch asks it.
#[test]
fn a_number_stays_what_it_is() {
    let programs: [(&str, fn(&mut Build, [Value; 2]) -> Value); 6] = [
        ("x / y", |b, [x, y]| {
            let over = op(b, Op::Reciprocal, &[y]);
            op(b, Op::FloatMulZero, &[x, over])
        }),
        ("pow(x, y)", |b, [x, y]| {
            let log = op(b, Op::Log2, &[x]);
            let times = op(b, Op::FloatMulZero, &[y, log]);
            op(b, Op::Exp2, &[times])
        }),
        ("x * rsqrt(y) + y", |b, [x, y]| {
            let over = op(b, Op::ReciprocalRoot, &[y]);
            op(b, Op::FusedZero, &[x, over, y])
        }),
        ("saturate(x * sqrt(y))", |b, [x, y]| {
            let root = op(b, Op::Root, &[y]);
            let times = op(b, Op::FloatMulZero, &[x, root]);
            op(b, Op::Saturate, &[times])
        }),
        ("x * y * 0.5", |b, [x, y]| {
            let half = b.f32(0.5);
            let r = op(b, Op::FloatMulZero, &[x, y]);
            op(b, Op::FloatMulZero, &[r, half])
        }),
        ("(1 / x) * (1 / y)", |b, [x, y]| {
            let over = [x, y].map(|x| op(b, Op::Reciprocal, &[x]));
            op(b, Op::FloatMulZero, &over)
        }),
    ];
    for (what, build) in programs {
        let both = Both::asked(build);
        for x in X {
            for y in X {
                let [console, pc] = both.answers([x, y]);
                if console.is_finite() {
                    assert!((console - pc).abs() <= console.abs() * 1e-6, "{what} of {x}, {y}: {console}, {pc}");
                }
            }
        }
    }
}

/// The program asks its own number whether it is one: it gets the answer it had,
/// also where a product stands in between.
#[test]
fn a_question_of_the_program_sees_what_memory_holds() {
    for between in [false, true] {
        let both = Both::asked(|b, [x, y]| {
            let r = op(b, Op::FloatMulZero, &[x, y]);
            let is = b.make(Op::IS_NAN, Ty::BOOL, &[if between { r } else { x }]);
            let five = b.f32(5.0);
            op(b, Op::Select, &[is, five, r])
        });
        for x in X {
            for y in X {
                let [console, pc] = both.answers([x, y]);
                assert_eq!(console == 5.0, pc == 5.0, "{between} {x} {y}");
                assert!(!console.is_finite() || console == pc, "{between} {x} {y}: {console}, {pc}");
            }
        }
    }
}

/// A normal of zeros: the product with `1 / 0` is 0, the plain product no
/// number, and what is packed from it the same on both sides.
#[test]
fn a_plain_product_sees_what_the_console_has() {
    let both = Both::new(|b, [x, y]| {
        let over = op(b, Op::Reciprocal, &[y]);
        let side = op(b, Op::FloatMulZero, &[x, over]);
        let r = op(b, Op::Fused, &[x, over, side]);
        let k = b.f32(2047.5);
        let packed = op(b, Op::Fused, &[k, r, k]);
        let packed = b.make(Op::FloatToUnsigned, Ty::U32, &[packed]);
        b.make(Op::Bits, Ty::F32, &[packed])
    });
    for x in X {
        for y in [0.0, 1.0, -2.0] {
            let [console, pc] = both.answers([x, y]).map(f32::to_bits);
            assert_eq!(console, pc, "{x} {y}");
        }
    }
}

/// The corner of a triangle in a cage without a volume: a plain product of 0 and
/// `1 / 0` is no number, and a zero-wins product with it and another factor than
/// 0 is none either. A position keeps that and the triangle is not drawn. No
/// product on the way has a guard: the last one is no number too where the
/// console has a 0.
#[test]
fn a_position_that_is_no_number_stays_that() {
    let mut b = Build::new([1; 3]);
    b.p.stage = Stage::Vertex;
    let output = Parameter { semantic: Semantic::Position, index: 0, ty: Ty::F32, interpolation: Interpolation::None, place: None };
    b.p.interface.outputs = vec![output];
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
    let [x, y, z] = [0, 4, 8].map(|at| b.load(whole(out), bytes(None, at), Ty::F32));
    let over = op(&mut b, Op::Reciprocal, &[y]);
    let plain = op(&mut b, Op::FloatMul, &[x, over]);
    let r = op(&mut b, Op::FloatMulZero, &[plain, z]);
    let zero = b.u32(0);
    b.write(Op::VertexOutput(0), &[zero, r]);
    let mut p = b.finish();
    run(&mut p);
    let made = |op: Op| p.body(p.main).iter().filter(|s| matches!(s, Stmt::Let(v) if p.def(*v).op == op)).count();
    assert_eq!([Op::FloatMin, Op::FloatMax, Op::Select].map(made), [0; 3]);
}

/// No number in memory counts as 0 where a branch or a depth asks a product with
/// it; what only goes to a position is plain.
#[test]
fn no_number_of_memory_is_0_for_a_branch_and_a_depth() {
    let made = |semantic: Semantic, asked: bool| {
        let mut b = Build::new([1; 3]);
        b.p.stage = Stage::Vertex;
        let output = Parameter { semantic, index: 0, ty: Ty::F32, interpolation: Interpolation::Flat, place: None };
        b.p.interface.outputs = vec![output];
        let out = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
        let [x, y] = [0, 4].map(|at| b.load(whole(out), bytes(None, at), Ty::F32));
        let r = op(&mut b, Op::FloatMulZero, &[x, y]);
        if asked {
            decides(&mut b, out, r);
        }
        b.write(Op::Output(0), &[r]);
        let mut p = b.finish();
        run(&mut p);
        [Op::FloatMax, Op::Select].map(|op| lines(&p).iter().filter(|&&o| o == op).count())
    };
    let uv = || Semantic::Named("UV".into());
    let all = [(uv(), false), (Semantic::Position, false), (uv(), true), (Semantic::Position, true), (Semantic::Depth, false)];
    assert_eq!(all.map(|(semantic, asked)| made(semantic, asked)), [[0, 0], [0, 0], [1, 0], [1, 0], [1, 0]]);
}

/// A choice goes to a product and to a compare, which sees the infinity.
#[test]
fn who_is_no_product_reads_the_infinity() {
    let both = Both::new(|b, [x, y]| {
        let over = op(b, Op::Reciprocal, &[y]);
        let less = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[x, y]);
        let one = op(b, Op::Select, &[less, over, x]);
        let r = op(b, Op::FloatMulZero, &[x, one]);
        let far = b.f32(1e30);
        let is = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[far, one]);
        op(b, Op::Select, &[is, far, r])
    });
    assert_eq!(both.answers([-1.0, 0.0]), [1e30, 1e30]);
    assert_eq!(both.answers([0.0, 0.0]), [0.0, 0.0]);
}

/// `1 - exp2(143)` times 0. And `pow(x, 0.1) * strength` behind a choice, x below
/// 0 and the strength 0: the choice may go wrong, what it picks is a number.
#[test]
fn a_strength_of_zero_switches_off() {
    let fog = Both::asked(|b, [x, y]| {
        let power = op(b, Op::Exp2, &[x]);
        let (one, less) = (b.f32(1.0), op(b, Op::FloatNeg, &[power]));
        let fog = op(b, Op::FloatAdd, &[less, one]);
        op(b, Op::FloatMulZero, &[fog, y])
    });
    assert_eq!(fog.answers([143.0, 0.0]), [0.0, 0.0]);
    let choice = Both::new(|b, [x, y]| {
        let log = op(b, Op::Log2, &[x]);
        let part = op(b, Op::FloatMulZero, &[log, y]);
        let (zero, five) = (b.f32(0.0), b.f32(5.0));
        let is = b.make(Op::Compare(Compare::FloatLe), Ty::BOOL, &[zero, part]);
        op(b, Op::Select, &[is, five, zero])
    });
    assert_eq!(choice.answers([-1.0, 0.0]), [5.0, 0.0]);
    assert_eq!(guards(&choice.pc), 1, "its own");
}

/// `x / y` and `x * y` without a question: whatever of the two is 0, infinite or
/// too large for the product, it is what the console has. With a sign that is known one
/// operation does.
#[test]
fn a_zero_times_an_infinity_needs_no_question() {
    let any = Both::asked(|b, [x, y]| {
        let y = op(b, Op::Reciprocal, &[y]);
        op(b, Op::FloatMulZero, &[x, y])
    });
    let above = Both::asked(|b, [x, y]| {
        let (x, y) = (op(b, Op::Saturate, &[x]), op(b, Op::FloatAbs, &[y]));
        op(b, Op::FloatMulZero, &[x, y])
    });
    let below = Both::asked(|b, [x, y]| {
        let y = op(b, Op::FloatAbs, &[y]);
        let (x, y) = (op(b, Op::Saturate, &[x]), op(b, Op::FloatNeg, &[y]));
        op(b, Op::FloatMulZero, &[x, y])
    });
    let made = |both: &Both| [Op::FloatMin, Op::FloatMax, Op::Select].map(|op| lines(&both.pc).iter().filter(|&&o| o == op).count());
    assert_eq!([&any, &above, &below].map(made), [[1, 1, 0], [0, 1, 0], [1, 0, 0]]);
    for x in [f32::NEG_INFINITY, -3e38, -4.0, -0.0, 0.0, 0.25, 3e38, f32::INFINITY] {
        for y in [f32::NEG_INFINITY, -2.0, -0.0, 0.0, 1e-30, 0.5, f32::INFINITY] {
            for both in [&any, &above, &below] {
                let [console, pc] = both.answers([x, y]);
                assert_eq!(console, pc, "{x} {y}");
            }
        }
    }
}

/// A root of what may be below 0 is no number on the console, where another
/// product beside it is: the guard is a question, which keeps both. The same
/// where the 0 of the product is divided by.
#[test]
fn a_number_the_program_makes_none_stays_that() {
    let root = Both::asked(|b, [x, y]| {
        let y = op(b, Op::Saturate, &[y]);
        let root = op(b, Op::ReciprocalRoot, &[x]);
        op(b, Op::FloatMulZero, &[root, y])
    });
    assert!(root.answers([-1.0, 0.5]).iter().all(|x| x.is_nan()));
    assert_eq!(root.answers([0.0, 0.0]), [0.0; 2]);
    let over = Both::asked(|b, [x, y]| {
        let product = op(b, Op::FloatMulZero, &[x, y]);
        op(b, Op::Reciprocal, &[product])
    });
    assert_eq!(over.answers([-1.0, 0.0]), [f32::INFINITY; 2]);
}

/// The three channels of a colour times one strength ask it once, where a
/// question is needed: a logarithm may be no number.
#[test]
fn products_with_one_zero_ask_it_once() {
    let both = Both::asked(|b, [x, y]| {
        let y = op(b, Op::Saturate, &[y]);
        let parts = [Op::Root, Op::ReciprocalRoot, Op::Log2].map(|f| op(b, f, &[x]));
        let [r, g, a] = parts.map(|part| op(b, Op::FloatMulZero, &[part, y]));
        let sum = op(b, Op::FloatAdd, &[r, g]);
        op(b, Op::FloatAdd, &[sum, a])
    });
    let ask = both.pc.values.iter().filter(|d| d.op == Op::Compare(Compare::FloatEq)).count();
    assert_eq!((ask, guards(&both.pc)), (1, 3));
}

/// `1 / (x * -9.8)` of an empty texel is +infinity on the console, where a plain
/// product is -0. Asked only where that is so of every 0, and one divides by it.
#[test]
fn a_zero_times_a_constant_below_it_is_above() {
    let over = |by: f32| {
        Both::new(move |b, [x, _]| {
            let by = b.f32(by);
            let product = op(b, Op::FloatMulZero, &[x, by]);
            op(b, Op::Reciprocal, &[product])
        })
    };
    let below = over(-9.8);
    assert_eq!(below.answers([0.0, 0.0]), [f32::INFINITY; 2]);
    assert_eq!(below.answers([0.5, 0.0]), [1.0 / -4.9; 2]);
    assert_eq!([guards(&below.pc), guards(&over(9.8).pc)], [1, 0]);
    let unknown = Both::new(|b, [x, y]| {
        let product = op(b, Op::FloatMulZero, &[x, y]);
        op(b, Op::Reciprocal, &[product])
    });
    // Its one question is about a zero that wins over an infinity.
    assert!(!lines(&unknown.pc).contains(&Op::Bits));
    let stored = Both::new(|b, [x, _]| {
        let by = b.f32(-9.8);
        op(b, Op::FloatMulZero, &[x, by])
    });
    assert_eq!(guards(&stored.pc), 0);
}

/// Through a choice and a negation; a sum with what is never 0 is no 0.
#[test]
fn the_sign_of_a_zero_goes_through_what_moves_it() {
    let both = |more: f32| {
        Both::new(move |b, [x, y]| {
            let (by, more, zero) = (b.f32(-2.0), b.f32(more), b.f32(0.0));
            let product = op(b, Op::FloatMulZero, &[x, by]);
            let sum = op(b, Op::FloatAdd, &[product, more]);
            let is = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[zero, y]);
            let picked = op(b, Op::Select, &[is, product, sum]);
            let less = op(b, Op::FloatNeg, &[picked]);
            op(b, Op::Reciprocal, &[less])
        })
    };
    assert_eq!(both(1.0).answers([0.0, 1.0]), [f32::NEG_INFINITY; 2]);
    let sum = Both::new(|b, [x, _]| {
        let (by, more) = (b.f32(-2.0), b.f32(1.0));
        let product = op(b, Op::FloatMulZero, &[x, by]);
        let sum = op(b, Op::FloatAdd, &[product, more]);
        op(b, Op::Reciprocal, &[sum])
    });
    assert_eq!(guards(&sum.pc), 0);
}

/// The least of the lanes' products by their bits: a 0 is below all, and -0 above.
#[test]
fn a_zero_is_the_least_of_all_words() {
    let least = |square: bool| {
        Both::new(move |b, [x, y]| {
            let out = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
            let product = op(b, Op::FloatMulZero, &[x, if square { x } else { y }]);
            let word = b.make(Op::Bits, Ty::U32, &[product]);
            b.atomic(whole(out), bytes(None, 0), Atomic::UnsignedMin, word, None);
            product
        })
    };
    let both = least(false);
    for p in [&both.console, &both.pc] {
        let start = 5.0f32.to_bits();
        let mut memory = Memory { buffers: vec![vec![0, (-3.0f32).to_bits()], vec![start]], ..Memory::default() };
        compute(p, [1; 3], &mut memory).unwrap();
        assert_eq!(memory.buffers[1][0], 0);
    }
    assert!(lines(&both.pc).iter().filter(|&&op| op == Op::Bits).count() > 1);
    assert_eq!(lines(&least(true).pc).iter().filter(|&&op| op == Op::Bits).count(), 1);
}

/// `if (strength != 0)` with a strength of 0 times what is below 0, asked of its
/// word: the 1 behind it is for a strength alone.
#[test]
fn whether_a_product_is_zero_is_a_question_for_floats() {
    for (ask, zero, other) in [(Compare::IntNe, 0.0, 1.0), (Compare::IntEq, 1.0, 0.0)] {
        let both = Both::new(move |b, [x, y]| {
            let strength = op(b, Op::FloatMulZero, &[x, y]);
            let word = b.make(Op::Bits, Ty::U32, &[strength]);
            let none = b.u32(0);
            let is = b.make(Op::Compare(ask), Ty::BOOL, &[none, word]);
            let (one, nothing) = (b.f32(1.0), b.f32(0.0));
            op(b, Op::Select, &[is, one, nothing])
        });
        assert_eq!(both.answers([-4.0, 0.0]), [zero; 2]);
        assert_eq!(both.answers([0.0, 0.0]), [zero; 2]);
        assert_eq!(both.answers([-4.0, 0.5]), [other; 2]);
        assert_eq!(both.answers([f32::NAN, 1.0]), [other; 2]);
    }
}

/// `1 / (scale * density)` of two numbers that the whole wave has from the
/// engine, the density 0 and the scale below it.
#[test]
fn a_zero_of_the_whole_wave_is_above() {
    let over = |uniform: bool| {
        Both::new(move |b, [x, y]| {
            let product = op(b, Op::FloatMulZero, &[x, y]);
            b.p.values[product.0 as usize].uniform = uniform;
            op(b, Op::Reciprocal, &[product])
        })
    };
    for x in [[0.0, -0.96], [-0.96, 0.0], [0.0, 0.96]] {
        assert_eq!(over(true).answers(x), [f32::INFINITY; 2]);
    }
    assert_eq!(over(true).answers([-2.0, 0.25]), [-2.0; 2]);
    assert!(!lines(&over(false).pc).contains(&Op::Bits));
}

/// `1 / ((1 - strength) * x)`, where the engine gives a strength for an object;
/// one between the vertices is another matter.
#[test]
fn one_less_a_flat_strength_may_be_below_zero() {
    let asks = |interpolation: Interpolation, less: bool| {
        let mut b = Build::new([1; 3]);
        b.p.stage = Stage::Pixel { early_depth: false };
        let place = Some(Place { row: 0, column: 0 });
        let input = Parameter { semantic: Semantic::Named("A".into()), index: 0, ty: Ty::of(Scalar::F32, 2), interpolation, place };
        b.p.interface.inputs = vec![input];
        let out = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
        let [strength, x] = [0, 1].map(|part| b.input(Input::Parameter { number: 0, part }, Ty::F32));
        let (one, minus) = (b.f32(1.0), op(&mut b, Op::FloatNeg, &[strength]));
        let factor = if less { op(&mut b, Op::FloatAdd, &[one, minus]) } else { strength };
        let product = op(&mut b, Op::FloatMulZero, &[factor, x]);
        let over = op(&mut b, Op::Reciprocal, &[product]);
        b.store(whole(out), bytes(None, 0), over);
        lines(&passed(&b.finish())).contains(&Op::Bits)
    };
    let smooth = Interpolation::Smooth { perspective: true, at: At::Center };
    assert_eq!([asks(Interpolation::Flat, true), asks(Interpolation::Flat, false), asks(smooth, true)], [true, false, false]);
}
