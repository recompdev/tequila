use super::*;
use crate::build::{Build, bytes, whole};
use crate::clean::{Bound, Class, ResourceId, Shape, check};
use crate::run::{Memory, run as compute};
use crate::write::pc_forms::products;

const NONE: [f32; 2] = [0.0, 0.0];

/// `x * (1 / y)`, no number for two zeros, in front of what `made` makes of it
/// and of a third word, which is stored.
fn stored(made: impl Fn(&mut Build, Value, Value) -> Value) -> (Clean, ResourceId) {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
    let [x, y, z] = [0, 4, 8].map(|at| b.load(whole(out), bytes(None, at), Ty::F32));
    let over = b.make(Op::Reciprocal, Ty::F32, &[y]);
    let r = b.make(Op::FloatMulZero, Ty::F32, &[x, over]);
    let v = made(&mut b, r, z);
    b.store(whole(out), bytes(None, 0), v);
    (b.finish(), out)
}

fn after(p: &Clean, [x, y]: [f32; 2], z: f32) -> f32 {
    let mut memory = Memory { buffers: vec![[x, y, z].map(f32::to_bits).to_vec()], ..Memory::default() };
    compute(p, [1; 3], &mut memory).unwrap();
    f32::from_bits(memory.buffers[0][0])
}

/// The program in its PC form gives what the console's gives, for no number and
/// for some; the lines it got.
fn same(made: impl Fn(&mut Build, Value, Value) -> Value) -> isize {
    let (console, _) = stored(&made);
    let mut p = console.clone();
    let count = |p: &Clean| {
        let mut n = 0;
        each_line(p, p.main, &mut |s| n += isize::from(matches!(s, Stmt::Let(_))));
        n
    };
    let before = count(&p);
    products(&mut p);
    check::check(&p).unwrap();
    for z in [-3.0, 0.5, 0.0, 7.0] {
        for xy in [NONE, [3.0, 2.0], [-3.0, 2.0], [9.0, 1.0], [0.0, 2.0]] {
            assert_eq!(after(&p, xy, z), after(&console, xy, z), "{xy:?}, {z}");
        }
    }
    count(&p) - before
}

fn k(b: &mut Build, op: Op, x: Value, k: f32) -> Value {
    let k = b.f32(k);
    b.make(op, Ty::F32, &[k, x])
}

#[test]
fn a_minimum_is_not_its_bound_for_no_number() {
    assert!(same(|b, r, _| k(b, Op::FloatMin, r, 65000.0)) > 0);
    assert!(same(|b, r, z| b.make(Op::FloatMin, Ty::F32, &[r, z])) > 0);
}

/// The least over some pixels, one of them no number: the value of another one
/// stays, and the bound behind them all asks once.
#[test]
fn no_number_drops_out_of_a_least() {
    let least = |b: &mut Build, r, z| {
        let zero = b.f32(0.0);
        let other = b.make(Op::Reciprocal, Ty::F32, &[zero]);
        let other = b.make(Op::FloatMulZero, Ty::F32, &[z, other]);
        b.make(Op::FloatMin, Ty::F32, &[other, r])
    };
    let lines = |made: &dyn Fn(&mut Build, Value, Value) -> Value| {
        let (console, _) = stored(made);
        let mut p = console;
        products(&mut p);
        let of = |v: Value| p.def(v).op == Op::FloatMul;
        let least = p.values.iter().find(|d| d.op == Op::FloatMin && args(d).all(of));
        assert!(least.is_some());
        let mut n = 0;
        each_line(&p, p.main, &mut |s| n += isize::from(matches!(s, Stmt::Let(v) if p.def(v).op == Op::FloatMax)));
        assert_eq!(after(&p, [3.0, 2.0], 0.0), 1.5);
        assert_eq!(after(&p, NONE, 0.0), 0.0);
        n
    };
    assert_eq!(lines(&least), 1);
    assert_eq!(lines(&|b, r, z| {
        let v = least(b, r, z);
        k(b, Op::FloatMin, v, 65000.0)
    }), 1);
    // The bound in front of the first.
    assert_eq!(lines(&|b, r, z| {
        let (v, first) = (least(b, r, z), k(b, Op::FloatMin, r, 1.5));
        b.make(Op::FloatMin, Ty::F32, &[first, v])
    }), 1);
}

fn median(b: &mut Build, x: Value, low: f32, high: f32) -> Value {
    let [low, high] = [low, high].map(|k| b.f32(k));
    b.make(Op::FloatMedian, Ty::F32, &[x, low, high])
}

#[test]
fn a_clamp_from_below_0_is_not_its_low_end_for_no_number() {
    assert!(same(|b, r, _| median(b, r, -1.0, 8.0)) > 0);
    // From 0 up the low end is what the console has.
    assert_eq!(same(|b, r, _| median(b, r, 0.0, 8.0)), 0);
    assert_eq!(same(|b, r, _| median(b, r, 0.25, 8.0)), 0);
}

/// `clamp(min(x, 6), 0, 8)`, and with the ends the other way round.
#[test]
fn a_minimum_in_front_of_a_clamp_is_its_high_end() {
    let made = |least: f32, low: f32, high: f32| {
        let of = move |b: &mut Build, r: Value, _: Value| {
            let v = k(b, Op::FloatMin, r, least);
            median(b, v, low, high)
        };
        let reads = |p: &Clean| {
            let clamp = p.values.iter().find(|d| d.op == Op::FloatMedian).unwrap();
            p.def(clamp.args[0]).op == Op::FloatMin
        };
        let mut p = stored(of).0;
        products(&mut p);
        (same(of), reads(&p))
    };
    assert_eq!(made(6.0, 0.0, 8.0), (-1, false));
    assert_eq!(made(8.0, 0.25, 6.0), (-1, false));
    // A low end below 0, or above what the minimum leaves.
    assert!(matches!(made(6.0, -1.0, 8.0), (1.., true)));
    assert!(matches!(made(0.25, 0.5, 8.0), (1.., true)));
    // Another reads the minimum.
    let both = |b: &mut Build, r: Value, z: Value| {
        let v = k(b, Op::FloatMin, r, 6.0);
        let held = median(b, v, 0.0, 8.0);
        let other = b.make(Op::FloatMulZero, Ty::F32, &[z, v]);
        b.make(Op::FloatAdd, Ty::F32, &[held, other])
    };
    assert!(same(both) > 0);
}

#[test]
fn a_choice_of_the_smaller_is_a_minimum() {
    let smaller = |how: Compare, from: f32| move |b: &mut Build, r, _| {
        let bound = b.f32(from);
        let less = b.make(Op::Compare(how), Ty::BOOL, &[r, bound]);
        b.make(Op::Select, Ty::F32, &[less, r, bound])
    };
    assert!(same(smaller(Compare::FloatLt, 8.0)) > 0);
    assert!(same(smaller(Compare::FloatLe, 8.0)) > 0);
    // No is the answer for 0 too.
    same(smaller(Compare::FloatLt, -1.0));
}

/// What gives the console's number by itself, or is no product of ours.
#[test]
fn a_bound_that_0_does_not_pass_costs_nothing() {
    assert_eq!(same(|b, r, _| k(b, Op::FloatMin, r, -2.0)), 0);
    assert_eq!(same(|b, r, _| k(b, Op::FloatMax, r, 0.0)), 0);
    assert_eq!(same(|b, r, _| b.make(Op::Saturate, Ty::F32, &[r])), 0);
    assert_eq!(same(|b, _, z| k(b, Op::FloatMin, z, 65000.0)), 0);
}

/// `min(sqrt(z) * x / y, 0.18)` is 0.18 for a `z` below 0, on the console too.
#[test]
fn what_the_console_makes_no_number_too_gives_the_bound() {
    same(|b, r, z| {
        let root = b.make(Op::Root, Ty::F32, &[z]);
        let r = b.make(Op::FloatMulZero, Ty::F32, &[r, root]);
        k(b, Op::FloatMin, r, 0.18)
    });
}
