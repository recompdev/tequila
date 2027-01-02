//! What a bound makes of no number is a number, and nobody behind it sees that
//! it was none: `min(65000, x)` is 65000 then, a pixel as bright as there is,
//! where the console has 0.
//!
//! So where a product that is written plain ([`super::products`]) may stand in
//! front of a minimum, or of a clamp from below 0, it is a number first. Not
//! where 0 gives the same: `max(x, 0)`, a clamp from 0 up. What else a bound may
//! give is dark, and left: a maximum with a number below 0, a clamp between two
//! numbers of the run. So is the least of two such products, as over the pixels
//! round one: no number drops out, and the value of a neighbour stays. And so is
//! what the console's program may make no number itself, `sqrt(x)` of an `x`
//! below 0: there the bound comes out on the console too. A product of such a
//! one has a guard ([`needed`]); the infinities of the program are gone by then
//! ([`super::poles`]).

use crate::clean::{Clean, Compare, Def, Op, Stmt, Ty, Value, each_line};
use crate::functions::Readers;
use crate::numbers::Known;
use crate::uses::{asks_the_same, spread, up_to_bounds};
use crate::hash::Set as HashSet;

fn args(d: &Def) -> impl Iterator<Item = Value> + Clone {
    d.args.into_iter().filter(|&a| a != Value::NONE)
}

/// The constant `v`.
fn end(p: &Clean, v: Value) -> Option<f32> {
    p.constant(v).filter(|_| p.ty(v) == Ty::F32).map(f32::from_bits)
}

/// The one operand of `d` that is no constant, and the others.
fn bounds(p: &Clean, d: &Def) -> Option<(Value, Vec<(f32, Value)>)> {
    let ends: Vec<_> = args(d).filter_map(|a| Some((end(p, a)?, a))).collect();
    let mut others = args(d).filter(|&a| end(p, a).is_none());
    let x = others.next()?;
    (others.next().is_none() && ends.iter().all(|e| !e.0.is_nan())).then_some((x, ends))
}

/// One clamp for a minimum with a clamp from 0 up behind it, which gives its low
/// end for no number, as the console does: `clamp(x, 0, min(a, b))` for
/// `clamp(min(x, a), 0, b)`. Where nobody else reads the minimum.
///
/// `plain`: the products, by their number, of which the console would have a 0.
/// `own`: what is known where all memory holds numbers.
pub(super) fn one_clamp(p: &mut Clean, plain: &[bool], own: &Known) {
    if !plain.contains(&true) {
        return;
    }
    let of = spread(p, plain);
    let readers = Readers::new(p);
    let mut made = Vec::new();
    each_line(p, p.main, &mut |s| {
        let Stmt::Let(least) = s else { return };
        if p.def(least).op != Op::FloatMin {
            return;
        }
        let Some((x, highs)) = bounds(p, p.def(least)) else { return };
        let Some(&[clamp]) = readers.of(least) else { return };
        let d = p.def(clamp);
        if d.op != Op::FloatMedian || !of[x.0 as usize] || own.of(x).no_number() {
            return;
        }
        let Some((_, mut ends)) = bounds(p, d).filter(|b| b.1.len() == 2) else { return };
        ends.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (low, high) = (ends[0], if highs[0].0 < ends[1].0 { highs[0] } else { ends[1] });
        if (0.0..=high.0).contains(&low.0) {
            made.push((least, clamp, [x, low.1, high.1]));
        }
    });
    if made.is_empty() {
        return;
    }
    for (_, clamp, args) in &made {
        p.values[clamp.0 as usize].args[..3].copy_from_slice(args);
    }
    let gone: HashSet<Value> = made.into_iter().map(|m| m.0).collect();
    p.bodies.iter_mut().for_each(|lines| lines.retain(|s| !matches!(s, Stmt::Let(v) if gone.contains(v))));
}

/// The products, by their number, that a bound behind them needs a number of
/// where the program itself may make the operand of the bound none: a 0 in front
/// of the bound would hide that, so it has to be the product itself.
pub(super) fn needed(p: &Clean, known: &Known, own: &Known, plain: &[bool]) -> Vec<bool> {
    let mut from = Vec::new();
    wrong(p, known, &spread(p, plain), &mut |_, v| {
        if own.of(v).no_number() {
            from.push(v);
        }
    });
    up_to_bounds(p, from).into_iter().zip(plain).map(|(by, plain)| *plain && (by[0] || by[1])).collect()
}

/// The operands that have to be a number for a bound, each with the line that
/// reads it. `of`: the values that may be none because of a plain product.
pub(super) fn wrong(p: &Clean, known: &Known, of: &[bool], f: &mut impl FnMut(Value, Value)) {
    each_line(p, p.main, &mut |s| {
        let Stmt::Let(line) = s else { return };
        let d = p.def(line);
        match d.op {
            Op::FloatMin => {
                // Such a one too, or the least of some: what is left is a
                // neighbour's value, not the bound.
                let one = |b: Value| of[b.0 as usize];
                let near = |b: Value| one(b) || p.def(b).op == Op::FloatMin && args(p.def(b)).any(one);
                let bound = |b: Value| !near(b) && !known.of(b).never_above();
                let passed = |a: Value| args(d).any(|b| a != b && bound(b));
                args(d).filter(|&a| one(a) && passed(a)).for_each(|a| f(line, a));
            }
            Op::FloatMedian => {
                if let Some((x, ends)) = bounds(p, d)
                    && of[x.0 as usize]
                    && ends.iter().any(|e| e.0 < 0.0)
                {
                    f(line, x);
                }
            }
            // `x < k ? x : k`: for no number the compare says no.
            Op::Select => {
                let [when, x, ..] = d.args;
                let asks = p.def(when);
                if matches!(asks.op, Op::Compare(Compare::FloatLt | Compare::FloatLe))
                    && of[x.0 as usize]
                    && let Some(n) = asks.args[..2].iter().position(|&a| a == x)
                    && !asks_the_same(asks, n, known)
                {
                    f(when, x);
                    f(line, x);
                }
            }
            _ => {}
        }
    });
}

#[cfg(test)]
#[path = "bounds_tests.rs"]
mod tests;
