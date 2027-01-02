//! What is no number is not written: memory, which the next frame may read and
//! where it would stay for ever, and a colour get +0 in its place. What goes to
//! the next stage takes what comes: it ends at a pixel, which writes with care.
//!
//! Only where a product stands behind the value in which the console lets a zero
//! win and which is written plain ([`super::products`]). What the console's
//! program makes no number itself is written as before. Once, at the line that
//! writes, also for group memory: so a load never has one of ours.
//!
//! In front of some minimums and clamps too ([`bounds`]).

use super::{bounds, products::number};
use crate::clean::{Clean, Join, Op, Semantic, Stmt, Value, What, each_line as every};
use crate::edit::{Edit, each_line};
use crate::numbers::Known;
use crate::uses::{sets, spread};
use crate::hash::{Map as HashMap, Set as HashSet};

/// What a line puts into memory or into a colour. A depth has its guards.
fn written(p: &Clean, v: Value) -> Option<Value> {
    let d = p.def(v);
    match d.op {
        Op::Access(a) => match p.access(a).what {
            What::Store { data, .. } | What::Atomic { data, .. } => Some(data),
            _ => None,
        },
        Op::Output(n) => (p.interface.outputs[usize::from(n)].semantic == Semantic::Target).then_some(d.args[0]),
        _ => None,
    }
}

/// The floats to look at, each with the line that reads it: the one that writes,
/// or the one that takes the float as bits for it.
///
/// `plain`: the products, by their number, of which the console would have a 0.
/// `own`: what is known where all memory holds numbers.
pub(super) fn places(p: &Clean, plain: &[bool], known: &Known, own: &Known) -> HashSet<(Value, Value)> {
    if !plain.contains(&true) {
        return HashSet::default();
    }
    let of = spread(p, plain);
    let sets = sets(p);
    let mut work = Vec::new();
    every(p, p.main, &mut |s| {
        if let Stmt::Let(v) | Stmt::Do(v) = s {
            work.extend(written(p, v).map(|data| (v, data)));
        }
    });
    let (mut found, mut seen) = (HashSet::default(), HashSet::default());
    bounds::wrong(p, known, &of, &mut |line, v| {
        if !own.of(v).no_number() {
            found.insert((line, v));
        }
    });
    while let Some((line, v)) = work.pop() {
        if !of[v.0 as usize] || !seen.insert((line, v)) {
            continue;
        }
        let d = p.def(v);
        match d.op {
            _ if d.ty.scalar.is_float() && d.op != Op::Vector => drop(found.insert((line, v))),
            Op::Join(Join(j)) => work.extend(sets[j as usize].iter().map(|&w| (v, w))),
            _ => work.extend(d.args.iter().filter(|&&a| a != Value::NONE).map(|&a| (v, a))),
        }
    }
    found
}

/// Puts a number at each of the [`places`], which were asked, as `known` was,
/// before the products got their guards.
pub(super) fn run(p: &mut Clean, places: &HashSet<(Value, Value)>, known: &Known) {
    if places.is_empty() {
        return;
    }
    let mut numbers = (usize::MAX, HashMap::default());
    each_line(p, |e, line| {
        let (Stmt::Let(line) | Stmt::Do(line)) = *line else { return false };
        if numbers.0 != e.body {
            numbers = (e.body, HashMap::default());
        }
        let mut held = |e: &mut Edit, v: Value| {
            if !places.contains(&(line, v)) {
                return v;
            }
            *numbers.1.entry(v).or_insert_with(|| {
                let d = number(e, v, known.of(v), v);
                e.effect(d)
            })
        };
        let mut d = *e.p.def(line);
        for n in 0..d.args.len() {
            d.args[n] = held(e, d.args[n]);
        }
        e.p.values[line.0 as usize].args = d.args;
        if let Op::Access(a) = d.op
            && let What::Store { mut data, .. } | What::Atomic { mut data, .. } = e.p.access(a).what
        {
            data = held(e, data);
            if let What::Store { data: to, .. } | What::Atomic { data: to, .. } = &mut e.p.accesses[a.0 as usize].what {
                *to = data;
            }
        }
        true
    });
}

#[cfg(test)]
#[path = "stored_tests.rs"]
mod tests;
