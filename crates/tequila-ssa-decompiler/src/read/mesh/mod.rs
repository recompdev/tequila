//! Takes off what the console's compiler adds round the outputs of a mesh
//! program. The card has no room for a group that makes nothing, and none for
//! more than it was told of, so every program ends in the same lines:
//!
//! ```text
//! bad = first(v == 0 || t == 0 || v > 128 || t > 128)
//! if (index == 0) {
//!     ask for bad ? 1 : v vertices and bad ? 1 : t triangles;
//!     if (bad) { wait for the group; make a triangle that is not drawn; }
//! }
//! wait for the group;
//! if (!bad && index < t) triangle = some corner >= v ? not drawn : corners;
//! if (!bad && index < v) vertex = ...;
//! ```
//!
//! What is left is what the author wrote: `SetMeshOutputCounts(v, t)`, then the
//! outputs. A count of 0 or above the most draws nothing; a writer for the PC
//! sees to it.
//!
//! The lines are known by what they compute, not by where they stand: the
//! scheduler mixes them with the author's.

mod corners;
mod leftover;
mod outputs;

use super::Refused;
use crate::clean::{Clean, Compare, Def, Input, Op, Scalar, Stmt, Ty, Value};

/// The bit of a triangle that is not drawn.
const NOT_DRAWN: u32 = 1 << 31;

/// The counts, and the condition that they are no good, where the compiler
/// could not tell before.
struct Counts {
    vertices: Value,
    triangles: Value,
    bad: Option<Value>,
}

pub(super) fn ending(p: &mut Clean) -> Result<(), Refused> {
    let counts = take_request(p)?;
    if let Some(bad) = counts.bad {
        without(p, bad)?;
    }
    corners::unguarded(p, counts.vertices)?;
    outputs::placed(p, &counts);
    corners::split(p)
}

fn refuse<T>(p: &Clean, near: Value, what: &'static str) -> Result<T, Refused> {
    let at = Some(p.def(near).place).filter(|&at| at != u32::MAX);
    Err(Refused::not_yet(at.unwrap_or(0) as usize, what))
}

const FORM: &str = "an ending of a mesh program of an unknown form";

/// Finds the request, checks it and takes it off, with the wait after it.
fn take_request(p: &mut Clean) -> Result<Counts, Refused> {
    let main = p.main.0 as usize;
    let of = |p: &Clean, s: &Stmt| match *s {
        Stmt::If { when, then, other } => {
            let asked = p.body(then).iter().find_map(|s| match *s {
                Stmt::Do(v) if p.def(v).op == Op::MeshCounts => Some(v),
                _ => None,
            })?;
            Some((when, then, other, asked))
        }
        _ => None,
    };
    let lines = &p.bodies[main];
    let Some((at, (when, then, others, asked))) = lines.iter().enumerate().find_map(|(n, s)| Some((n, of(p, s)?))) else {
        return Err(Refused::not_yet(0, FORM));
    };
    let [v, t, ..] = p.def(asked).args;
    if !is_zero_index(p, when) {
        return refuse(p, asked, FORM);
    }
    let null = p.body(then).iter().find_map(|s| match *s {
        Stmt::If { when, then, other } => Some((when, then, other)),
        _ => None,
    });
    let only = |s: &Stmt| sets(p, s) || *s == Stmt::Do(asked);
    let rest = p.body(then).iter().filter(|s| !only(s)).count();
    let plain = |b: crate::clean::Body| p.body(b).iter().all(|s| sets(p, s));
    if !plain(others) || null.is_some_and(|n| !plain(n.2)) {
        return refuse(p, asked, FORM);
    }
    let counts = match null {
        None if rest == 0 => Counts { vertices: first(p, v), triangles: first(p, t), bad: None },
        Some((bad, then, _)) if rest == 1 && draws_nothing(p, then) => {
            let (vertices, triangles) = (chosen(p, v, bad), chosen(p, t, bad));
            let (Some(vertices), Some(triangles)) = (vertices, triangles) else { return refuse(p, asked, FORM) };
            if !says_bad(p, bad, vertices, triangles) {
                return refuse(p, asked, FORM);
            }
            Counts { vertices, triangles, bad: Some(bad) }
        }
        _ => return refuse(p, asked, FORM),
    };
    let good: Vec<_> = [Some(then), null.map(|n| n.2)].into_iter().flatten().collect();
    if counts.bad.is_some_and(|bad| !leftover::as_if_good(p, bad)) {
        return refuse(p, asked, FORM);
    }
    let Some(left) = leftover::same_for_all(p, &good, others) else { return refuse(p, asked, FORM) };
    let lines = &p.bodies[main];
    let waits = |s: &Stmt| matches!(*s, Stmt::Do(v) if is_wait(p, v));
    let Some(wait) = lines[at..].iter().position(waits) else { return refuse(p, asked, FORM) };
    let lines = &mut p.bodies[main];
    lines.remove(at + wait);
    lines.splice(at..=at, left);
    for b in good.into_iter().chain([others]).chain(null.map(|n| n.1)) {
        p.bodies[b.0 as usize].clear();
    }
    Ok(counts)
}

/// A line that computes, or keeps what was computed in a register.
fn sets(p: &Clean, s: &Stmt) -> bool {
    matches!(*s, Stmt::Set(..)) || matches!(*s, Stmt::Let(v) if p.def(v).op.pure())
}

fn is_wait(p: &Clean, v: Value) -> bool {
    p.def(v).op == (Op::GroupBarrier { meets: true })
}

fn is(p: &Clean, v: Value, input: Input) -> bool {
    p.def(v).op == Op::Input(input)
}

/// `index == 0`.
fn is_zero_index(p: &Clean, v: Value) -> bool {
    let d = p.def(v);
    let [a, b, ..] = d.args;
    let zero = |z: Value, i: Value| p.constant(z) == Some(0) && is(p, i, Input::GroupIndex);
    d.op == Op::Compare(Compare::IntEq) && (zero(a, b) || zero(b, a))
}

/// The same number by the way it is made.
fn same(p: &Clean, a: Value, b: Value) -> bool {
    fn deep(p: &Clean, a: Value, b: Value, depth: u32) -> bool {
        let (x, y) = (p.def(a), p.def(b));
        a == b
            || depth > 0
                && x.op == y.op
                && x.ty == y.ty
                && x.op.pure()
                && x.op != Op::Undefined
                && x.args.iter().zip(&y.args).all(|(&a, &b)| a == b || a != Value::NONE && b != Value::NONE && deep(p, a, b, depth - 1))
    }
    deep(p, a, b, 6)
}

/// The number behind the reading of it in the first lane.
fn first(p: &Clean, v: Value) -> Value {
    let d = p.def(v);
    if d.op == Op::FirstLane { d.args[0] } else { v }
}

/// `n` of `first(bad ? 1 : n)`.
fn chosen(p: &Clean, v: Value, bad: Value) -> Option<Value> {
    chosen_plain(p, first(p, v), bad)
}

/// `n` of `bad ? 1 : n`.
fn chosen_plain(p: &Clean, v: Value, bad: Value) -> Option<Value> {
    let d = p.def(v);
    let [when, one, n, _] = d.args;
    (d.op == Op::Select && same(p, when, bad) && p.constant(one) == Some(1)).then_some(n)
}

/// The body that makes the one triangle that is not drawn.
fn draws_nothing(p: &Clean, b: crate::clean::Body) -> bool {
    let mut made = 0;
    let known = p.body(b).iter().all(|s| match *s {
        Stmt::Do(v) => match p.def(v).op {
            Op::GroupBarrier { meets: true } => true,
            Op::Triangle => {
                made += 1;
                is_not_drawn(p, p.def(v).args[1])
            }
            _ => false,
        },
        _ => sets(p, s),
    });
    known && made == 1
}

fn is_not_drawn(p: &Clean, v: Value) -> bool {
    let d = p.def(v);
    p.constant(v) == Some(NOT_DRAWN) || d.op == Op::ReverseBits && p.constant(d.args[0]) == Some(1)
}

/// The arms of `a || b || ...`.
fn arms(p: &Clean, v: Value) -> Vec<Value> {
    let (mut open, mut out) = (vec![v], vec![]);
    while let Some(v) = open.pop() {
        let d = p.def(v);
        if d.op == Op::BoolOr { open.extend(&d.args[..2]) } else { out.push(v) }
    }
    out
}

/// Whether `bad` asks of both counts whether they are 0 or above the most, and
/// nothing else. A question whose answer the counts show may be missing.
fn says_bad(p: &Clean, bad: Value, vertices: Value, triangles: Value) -> bool {
    let Some(asked) = lane_answer(p, bad) else { return false };
    let crate::clean::Stage::Mesh { vertices: v_most, primitives: t_most, .. } = p.stage else { return false };
    let mut seen = [[false; 2]; 2];
    for a in arms(p, asked) {
        let d = p.def(a);
        let [x, y, ..] = d.args;
        let mut known = false;
        for (k, (n, most)) in [(vertices, v_most), (triangles, t_most)].into_iter().enumerate() {
            let empty = d.op == Op::Compare(Compare::IntEq)
                && (same(p, x, n) && p.constant(y) == Some(0) || same(p, y, n) && p.constant(x) == Some(0));
            let above = same(p, y, n)
                && match d.op {
                    Op::Compare(Compare::UnsignedLt) => p.constant(x) == Some(most),
                    Op::Compare(Compare::UnsignedLe) => p.constant(x) == Some(most + 1),
                    _ => false,
                };
            seen[k][0] |= empty;
            seen[k][1] |= above;
            known |= empty || above;
        }
        if !known {
            return false;
        }
    }
    let shown = |n: Value, most: u32| p.constant(n).map_or([false, crate::range::top(p, n) <= most], |k| [k != 0, k <= most]);
    let shown = [shown(vertices, v_most), shown(triangles, t_most)];
    (0..2).all(|k| (0..2).all(|q| seen[k][q] || shown[k][q]))
}

/// The condition of `(first(condition ? 1 : 0) & 1) == 1`.
fn lane_answer(p: &Clean, bad: Value) -> Option<Value> {
    let d = p.def(bad);
    let one = |v: Value| p.constant(v) == Some(1);
    let other = |d: &Def| if one(d.args[0]) { Some(d.args[1]) } else { Some(d.args[0]).filter(|_| one(d.args[1])) };
    let bit = Some(d).filter(|d| d.op == Op::Compare(Compare::IntEq)).and_then(other)?;
    let d = p.def(bit);
    let word = if d.op == Op::And { other(d)? } else { bit };
    let d = p.def(word);
    let d = p.def(Some(d.args[0]).filter(|_| d.op == Op::FirstLane)?);
    (d.op == Op::Select && one(d.args[1]) && p.constant(d.args[2]) == Some(0)).then_some(d.args[0])
}

/// Every condition of the program as if `bad` were never true. Nothing else may
/// read it.
fn without(p: &mut Clean, bad: Value) -> Result<(), Refused> {
    let not_bad = |p: &Clean, v: Value| p.def(v).op == Op::BoolNot && same(p, p.def(v).args[0], bad);
    let kept = |p: &Clean, mut v: Value| loop {
        let d = p.def(v);
        let [a, b, ..] = d.args;
        v = match d.op {
            Op::BoolAnd if not_bad(p, a) => b,
            Op::BoolAnd if not_bad(p, b) => a,
            _ => return v,
        };
    };
    for b in 0..p.bodies.len() {
        for n in 0..p.bodies[b].len() {
            if let Stmt::If { when, then, other } = p.bodies[b][n] {
                let when = kept(p, when);
                p.bodies[b][n] = Stmt::If { when, then, other };
            }
        }
    }
    let mut left = None;
    crate::clean::each_line(p, p.main, &mut |s| {
        if let Stmt::Do(v) | Stmt::If { when: v, .. } | Stmt::Set(_, v) = s
            && reads(p, v, bad)
        {
            left = Some(v);
        }
    });
    left.map_or(Ok(()), |v| refuse(p, v, FORM))
}

/// Whether `v` is made of `of`, through operations alone.
fn reads(p: &Clean, v: Value, of: Value) -> bool {
    made_of(p, v, |v| v == of)
}

/// Whether `v` is made of one of these registers.
fn reads_any(p: &Clean, v: Value, of: &[crate::clean::Join]) -> bool {
    made_of(p, v, |v| matches!(p.def(v).op, Op::Join(j) if of.contains(&j)))
}

fn made_of(p: &Clean, v: Value, is: impl Fn(Value) -> bool) -> bool {
    let (mut seen, mut open) = (vec![false; p.values.len()], vec![v]);
    while let Some(v) = open.pop() {
        if is(v) {
            return true;
        }
        if !std::mem::replace(&mut seen[v.0 as usize], true) {
            p.each_arg(v, |a| open.push(a));
        }
    }
    false
}

fn made(p: &mut Clean, op: Op, ty: Ty, args: &[Value], place: u32) -> Value {
    let mut all = [Value::NONE; 4];
    all[..args.len()].copy_from_slice(args);
    p.add(Def { op, ty, args: all, uniform: false, precise: false, place })
}

fn word(p: &mut Clean, bits: u32) -> Value {
    made(p, Op::Constant(bits), Ty::one(Scalar::U32), &[], u32::MAX)
}

#[cfg(test)]
mod tests;
