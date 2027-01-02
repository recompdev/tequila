//! An infinity that the program makes itself, taken away where it is made.
//!
//! `1 / x`, `rsqrt(x)` and `log2(x)` of 0 are infinite, `exp2(x)` of a large
//! number is; on the console 0 times that is 0. One line at the source does for
//! every product behind it: no product needs a guard then, and each may still be
//! fused with a sum. What is below the line gets the least number that matters:
//! in a sum of parts that are not below 0 it goes into the first product and
//! costs nothing, and what is no number stays none. Such a number is lost in any
//! other, so nothing changes but at the pole itself.
//!
//! A reader in which no zero wins makes no number of 0 and an infinity on the
//! console too, and has to see the infinity. Where there is one, the products
//! alone read a copy of the line that is held below a limit; where the program
//! itself may make the line no number, one that is made again from what gets the
//! least number, for a limit would make a number of it.
//!
//! Done where a product would be guarded for it ([`uses::steers`]), and where a
//! number of the console's is lost otherwise ([`uses::told_apart`]):
//! `saturate(0 / 0 * 0.5 + 0.5)` is 0.5 there. So where a bound needs the product
//! itself to be a number ([`bounds::needed`]). That a power of two may be
//! infinite is a reason in the first case alone: it takes numbers no picture has.

use super::bounds;
use super::products::{wild, wins};
use crate::clean::{Clean, Join, Op, Scalar, Stmt, Ty, Value};
use crate::edit::{Edit, each_line};
use crate::functions::{Readers, is_pow};
use crate::numbers::{Known, numbers, own_numbers};
use crate::uses;
use crate::hash::{Map as HashMap, Set as HashSet};

/// The limit, and one over it: 2 to the power of 100. Some numbers fit between
/// it and an infinity, for the products behind it.
const MOST: f32 = (1u128 << 100) as f32;

/// How the infinity of a line is taken away.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Way {
    /// By a least number in this product, the first of a sum below the line.
    First(Value),
    /// By one more sum below the line.
    Sum,
    /// The same below a second line, for the products alone.
    Again,
    /// By limits, for the products alone.
    Limits { low: Option<f32>, high: Option<f32> },
}

fn is_pole(op: Op) -> bool {
    matches!(op, Op::Reciprocal | Op::ReciprocalRoot | Op::Log2 | Op::Exp2)
}

/// What is added below a line: a root of the least normal number is far from
/// any limit.
fn least(op: Op) -> f32 {
    if op == Op::ReciprocalRoot { f32::MIN_POSITIVE } else { 1.0 / MOST }
}

/// The first product of the sum `v`, of which no part is below 0 and that only
/// one line reads, as all sums on the way.
fn first(p: &Clean, readers: &Readers, known: &Known, mut v: Value) -> Option<Value> {
    let above = |v: Value| known.of(v).never_below();
    loop {
        let d = p.def(v);
        let [a, b, c, _] = d.args;
        let product = matches!(d.op, Op::FloatMul | Op::FloatMulZero);
        let sum = matches!(d.op, Op::Fused | Op::FusedZero | Op::MulAdd | Op::MulAddZero);
        if d.ty != Ty::F32 || !readers.one(v) || !(product || sum) || a != b && !(above(a) && above(b)) {
            return None;
        }
        if product {
            return Some(v);
        }
        if !above(c) {
            return None;
        }
        v = c;
    }
}

/// The lines whose infinity a product that asks for it sees, each with its way.
fn poles(p: &Clean, known: &Known) -> HashMap<Value, Way> {
    let own = own_numbers(p);
    let wild: Vec<_> = p.values.iter().map(|d| wild(p, d, &own)).collect();
    let may: Vec<bool> = wild.iter().map(|w| w.contains(&true)).collect();
    if !may.contains(&true) {
        return HashMap::default();
    }
    let (sets, readers) = (uses::sets(p), Readers::new(p));
    let mut steers = uses::steers(p, known, &uses::spread(p, &may));
    // The product inside a power has a guard always: `pow(0, 0)` is 1.
    (0..).map(Value).zip(&mut steers).for_each(|(v, steers)| *steers |= is_pow(p, &readers, v));
    let way = |v: Value| {
        let d = p.def(v);
        let (is, none) = (known.of(v), own.of(v).no_number());
        let below = matches!(d.op, Op::Reciprocal | Op::ReciprocalRoot);
        if below && readers.of(v).is_some_and(|all| all.iter().all(|&r| wins(p.def(r)))) {
            return Some(first(p, &readers, known, d.args[0]).map_or(Way::Sum, Way::First));
        }
        let (low, high) = match d.op {
            _ if none => return below.then_some(Way::Again),
            Op::Log2 => (Some(-MOST), None),
            // A root that memory makes no number is 0.
            Op::ReciprocalRoot => (is.no_number().then_some(0.0), Some(MOST)),
            Op::Exp2 => (None, Some(MOST)),
            _ => ((!is.never_below()).then_some(-MOST), (!is.never_above()).then_some(MOST)),
        };
        Some(Way::Limits { low, high })
    };
    let mut poles = HashMap::default();
    for (asks, powers) in [(steers, true), (uses::told_apart(p), false), (bounds::needed(p, known, &own, &may), false)] {
        let mut seen = HashSet::default();
        let mut work: Vec<Value> = Vec::new();
        for ((d, wild), _) in p.values.iter().zip(&wild).zip(&asks).filter(|x| *x.1) {
            work.extend(d.args.iter().zip(wild).filter(|x| *x.1).map(|x| *x.0));
        }
        while let Some(v) = work.pop() {
            if !own.of(v).infinite() || !seen.insert(v) {
                continue;
            }
            let d = p.def(v);
            if is_pole(d.op) && d.ty == Ty::F32 && (powers || d.op != Op::Exp2)
                && let Some(way) = way(v)
            {
                poles.insert(v, way);
            }
            if let Op::Join(Join(j)) = d.op {
                work.extend(&sets[j as usize]);
            }
            work.extend(d.args.iter().filter(|&&a| a != Value::NONE && p.ty(a).scalar.is_float()));
        }
    }
    poles
}

pub(super) fn run(p: &mut Clean) -> bool {
    if !p.values.iter().any(|d| is_pole(d.op)) {
        return false;
    }
    let known = numbers(p);
    let poles = poles(p, &known);
    if poles.is_empty() {
        return false;
    }
    let number = |e: &mut Edit, x: f32| e.constant(Scalar::F32, x.to_bits());
    let firsts: HashMap<Value, f32> = poles.iter().filter_map(|(&v, &way)| if let Way::First(f) = way { Some((f, least(p.def(v).op))) } else { None }).collect();
    let mut held = HashMap::default();
    each_line(p, |e, line| {
        let &mut Stmt::Let(v) = line else { return false };
        let d = *e.p.def(v);
        if let Some(&least) = firsts.get(&v) {
            let least = number(e, least);
            let op = if d.op == Op::FloatMul { Op::Fused } else { Op::FusedZero };
            e.p.values[v.0 as usize] = e.def(op, d.ty, &[d.args[0], d.args[1], least], v);
        }
        match poles.get(&v) {
            Some(way @ (Way::Sum | Way::Again)) => {
                let least = least(d.op);
                let least = number(e, if known.of(d.args[0]).never_above() { -least } else { least });
                let sum = e.make(Op::FloatAdd, d.ty, &[d.args[0], least], v);
                if *way == Way::Sum {
                    e.p.values[v.0 as usize] = e.def(d.op, d.ty, &[sum], v);
                } else {
                    held.insert(v, e.make(d.op, d.ty, &[sum], v));
                }
            }
            Some(&Way::Limits { low, high }) => {
                e.line(Stmt::Let(v));
                e.drop_line();
                let mut at = v;
                for (op, limit) in [(Op::FloatMax, low), (Op::FloatMin, high)] {
                    if let Some(limit) = limit {
                        let limit = number(e, limit);
                        at = e.make(op, d.ty, &[at, limit], v);
                    }
                }
                held.insert(v, at);
            }
            _ => {}
        }
        true
    });
    for d in p.values.iter_mut().filter(|d| wins(d)) {
        for a in &mut d.args[..2] {
            *a = *held.get(a).unwrap_or(a);
        }
    }
    true
}

#[cfg(test)]
#[path = "poles_tests.rs"]
mod tests;
