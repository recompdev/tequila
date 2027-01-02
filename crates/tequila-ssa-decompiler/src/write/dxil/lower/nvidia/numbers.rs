//! Whether a float is a number, asked of its bits.
//!
//! The driver compiles as if no float were a NaN, and may leave a question about
//! one out or turn a compare round: `!(a < b)` into `a >= b`. The title's own
//! guards then let a NaN into what the next frame reads, and there it grows into
//! black blocks. Whole numbers it leaves alone. So a compare of floats that may
//! be none is the compare *and* that both are numbers, by their bits.
//!
//! What may be none is what [`crate::numbers`] says: the engine's own data holds
//! numbers, and a compare of such gets nothing.

use super::super::super::Options;
use crate::clean::{Clean, Compare, Def, Op, Scalar, Stmt, Ty, Value};
use crate::edit::{Edit, each_line};
use crate::numbers::{Known, numbers};

pub(in super::super) fn run(p: &mut Clean, options: &Options) -> bool {
    let asks = |op: Op| matches!(op, Op::Compare(how) if how.on_floats()) || matches!(op, Op::IsClass(_));
    if !options.faults.nans_dropped || !p.values.iter().any(|d| asks(d.op)) {
        return false;
    }
    let known = numbers(p);
    each_line(p, |e, line| {
        let &mut Stmt::Let(v) = line else { return false };
        match e.p.def(v).op {
            Op::Compare(how) if how.on_floats() => compare(e, &known, v, how),
            Op::IsClass(_) => class(e, v),
            _ => false,
        }
    })
}

/// What is asked of a float by its size, the bits without the sign.
#[derive(Clone, Copy)]
enum Asks {
    Number,
    NoNumber,
    Finite,
    Infinite,
    Normal,
}

fn compare(e: &mut Edit, known: &Known, v: Value, how: Compare) -> bool {
    let d = *e.p.def(v);
    let [a, b, ..] = d.args;
    let mut doubtful: Vec<Value> = [a, b].into_iter().filter(|&x| known.of(x).no_number()).collect();
    doubtful.dedup();
    if doubtful.is_empty() {
        return false;
    }
    // All that `Ordered` asks, and `a != a`.
    let only_that = how == Compare::FloatOrdered || how == Compare::FloatNe && a == b;
    // `a != b` is true for what is no number, all others are false for it.
    let (how, op, asks) = match how {
        Compare::FloatNe => (Compare::FloatLtGt, Op::BoolOr, Asks::NoNumber),
        how => (how, Op::BoolAnd, Asks::Number),
    };
    let first = (!only_that).then(|| e.make(Op::Compare(how), d.ty, &[a, b], v));
    let (&last, others) = doubtful.split_last().expect("one at least");
    let mut all = first;
    for &x in others {
        let one = by_size(e, v, x, asks);
        let one = line(e, one);
        all = Some(all.map_or(one, |all| e.make(op, d.ty, &[all, one], v)));
    }
    let one = by_size(e, v, last, asks);
    let one = match all {
        None => one,
        Some(all) => {
            let one = line(e, one);
            e.def(op, d.ty, &[all, one], v)
        }
    };
    e.p.values[v.0 as usize] = Def { ty: d.ty, ..one };
    true
}

/// The four classes that DXIL has a question for; `classes` has asked all
/// others of the bits.
fn class(e: &mut Edit, v: Value) -> bool {
    let d = *e.p.def(v);
    let asks = match d.op {
        Op::IS_NAN => Asks::NoNumber,
        Op::IS_FINITE => Asks::Finite,
        Op::IS_INFINITE => Asks::Infinite,
        Op::IS_NORMAL => Asks::Normal,
        _ => return false,
    };
    e.p.values[v.0 as usize] = by_size(e, v, d.args[0], asks);
    true
}

fn line(e: &mut Edit, d: Def) -> Value {
    let v = e.p.add(d);
    e.line(Stmt::Let(v));
    v
}

/// The question as the last of the lines it needs.
fn by_size(e: &mut Edit, v: Value, x: Value, asks: Asks) -> Def {
    let ty = e.p.ty(x);
    let (scalar, mask, infinity, normal) = match ty.scalar {
        Scalar::F16 => (Scalar::U16, 0x7FFF, 0x7C00, 0x0400),
        _ => (Scalar::U32, 0x7FFF_FFFF, 0x7F80_0000, 0x0080_0000),
    };
    let words = Ty::of(scalar, ty.width);
    let bits = e.make(Op::Bits, words, &[x], v);
    let mask = e.constant(scalar, mask);
    let mut size = e.make(Op::And, words, &[bits, mask], v);
    let mut edge = infinity;
    if let Asks::Normal = asks {
        // One range that starts at 0.
        let least = e.constant(scalar, normal);
        size = e.make(Op::IntSub, words, &[size, least], v);
        edge -= normal;
    }
    let edge = e.constant(scalar, edge);
    let (how, args) = match asks {
        Asks::Number => (Compare::UnsignedLe, [size, edge]),
        Asks::NoNumber => (Compare::UnsignedLt, [edge, size]),
        Asks::Finite | Asks::Normal => (Compare::UnsignedLt, [size, edge]),
        Asks::Infinite => (Compare::IntEq, [size, edge]),
    };
    // Its width is that of the float also where the answer has more.
    e.def(Op::Compare(how), Ty::of(Scalar::Bool, ty.width), &args, v)
}

#[cfg(test)]
#[path = "numbers_tests.rs"]
mod tests;
