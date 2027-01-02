//! A question asked again right behind its answer, once.
//!
//! The console compiler writes one `if` for each thing its source asks, and
//! drops the answer in between: the lanes part and meet again, and what the
//! arms read the driver reads again for each, since it does not look from one
//! arm into the next. Here what stands in the second goes behind what stands in
//! the first.
//!
//! The lines between the two go in front of both where nothing of the first arm
//! is in them, or behind both where the second needs nothing of them. A line
//! with an effect does not move, and none past an arm that lanes leave or that
//! waits.
//!
//! Another question may stand between them, but then only where the second reads
//! what the first has read: past what the other one makes the values wait in
//! registers, and that costs more than a branch.

use crate::hash::Set as HashSet;

use super::twins::map::Does;
use crate::clean::{Body, Class, Clean, Join, Op, Stmt, Value, each_line};
use crate::uniform::uniform;

pub(super) fn again(p: &mut Clean) -> bool {
    let changed = body(p, p.main);
    if changed {
        uniform(p);
    }
    changed
}

fn body(p: &mut Clean, b: Body) -> bool {
    let mut changed = false;
    let mut n = 0;
    while n < p.body(b).len() {
        match p.body(b)[n] {
            Stmt::If { then, other, .. } => {
                while let Some(joined) = join(p, b, n) {
                    changed = true;
                    n = joined;
                }
                changed |= body(p, then) | body(p, other);
            }
            Stmt::Loop { body: turn, .. } => changed |= body(p, turn),
            _ => {}
        }
        n += 1;
    }
    changed
}

/// How often a question is looked into: what it is made of may be written again
/// too.
const LOOKS: u32 = 6;

/// Whether two values are one in every run, by how they are made.
fn same(p: &Clean, a: Value, b: Value, looks: u32) -> bool {
    let (x, y) = (p.def(a), p.def(b));
    a == b
        || looks > 0
            && x.op == y.op
            && x.ty == y.ty
            && x.op.pure()
            && x.op != Op::Undefined
            && x.args.iter().zip(y.args).all(|(&a, b)| a == b || a != Value::NONE && b != Value::NONE && same(p, a, b, looks - 1))
}

/// Whether an arm of the second question reads what the same arm of the first
/// has read.
fn reads_again(p: &Clean, first: [Body; 2], second: [Body; 2]) -> bool {
    let reads = |b: Body| {
        let mut out = vec![];
        each_line(p, b, &mut |s| {
            if let Stmt::Let(v) = s
                && let Op::Access(a) = p.def(v).op
                && !p.access(a).acts()
                && p.access(a).on.is_some_and(|on| p.resources[on.resource.0 as usize].class != Class::Constants)
            {
                let mut values = vec![];
                let mut a = *p.access(a);
                a.each_value_mut(|v| values.push(std::mem::replace(v, Value::NONE)));
                out.push((a, values));
            }
        });
        out
    };
    first.into_iter().zip(second).any(|(b, c)| {
        let known = reads(b);
        reads(c).iter().any(|(a, x)| known.iter().any(|(b, y)| a == b && x.iter().zip(y).all(|(&x, &y)| same(p, x, y, LOOKS))))
    })
}

/// The question without a `not` in front, and whether there was one.
fn bare(p: &Clean, v: Value) -> (Value, bool) {
    if p.def(v).op == Op::BoolNot { (p.def(v).args[0], true) } else { (v, false) }
}

/// What some lines use and do.
#[derive(Default)]
struct Arms {
    sets: HashSet<Join>,
    reads: HashSet<Join>,
    values: HashSet<Value>,
    /// They read what a program may write.
    loads: bool,
    writes: bool,
    acts: bool,
    /// Lanes leave them, or wait there.
    parts: bool,
}

impl Arms {
    fn of(p: &Clean, arms: [Body; 2]) -> Arms {
        let mut a = Arms::default();
        for b in arms {
            let does = Does::of(p, b);
            a.writes |= !does.written.is_empty();
            a.acts |= !does.acts.is_empty();
            a.parts |= does.leaves || does.holds;
            each_line(p, b, &mut |s| a.line(p, s));
        }
        a
    }

    /// Of one line, and what stands in it.
    fn of_line(p: &Clean, s: Stmt) -> Arms {
        let mut a = if let Stmt::If { then, other, .. } = s { Arms::of(p, [then, other]) } else { Arms::default() };
        a.line(p, s);
        a
    }

    fn line(&mut self, p: &Clean, s: Stmt) {
        match s {
            Stmt::Let(v) | Stmt::Do(v) => {
                match p.def(v).op {
                    Op::Join(j) => _ = self.reads.insert(j),
                    Op::Access(a) => {
                        let a = p.access(a);
                        self.acts |= a.acts();
                        self.loads |= a.on.is_none_or(|on| p.resources[on.resource.0 as usize].class == Class::Write);
                    }
                    op => self.acts |= op.info().effect,
                }
                p.each_arg(v, |v| _ = self.values.insert(v));
            }
            Stmt::Set(j, v) => {
                self.sets.insert(j);
                self.values.insert(v);
            }
            Stmt::If { when, .. } => _ = self.values.insert(when),
            _ => {}
        }
    }

    /// Whether these lines, that write nothing, and the `others` may change
    /// places.
    fn apart(&self, others: &Arms) -> bool {
        !(self.loads && others.writes)
            && self.sets.is_disjoint(&others.sets)
            && self.sets.is_disjoint(&others.reads)
            && self.reads.is_disjoint(&others.sets)
    }
}

/// Joins the question at `n` with the next one, where that asks the same;
/// where it stands then.
fn join(p: &mut Clean, b: Body, n: usize) -> Option<usize> {
    let Stmt::If { when, then, other } = p.body(b)[n] else { return None };
    let (one, turned) = bare(p, when);
    let mut k = n + 1;
    let (yes, no, back) = loop {
        match *p.body(b).get(k)? {
            Stmt::Let(_) | Stmt::Set(..) | Stmt::Do(_) => {}
            Stmt::If { when: next, then: yes, other: no } => {
                let (two, back) = bare(p, next);
                if same(p, one, two, LOOKS) {
                    break (yes, no, back);
                }
            }
            _ => return None,
        }
        k += 1;
    };
    let (yes, no) = if turned == back { (yes, no) } else { (no, yes) };
    let (first, second) = (Arms::of(p, [then, other]), Arms::of(p, [yes, no]));
    let lines = &p.body(b)[n + 1..k];
    let far = lines.iter().any(|s| matches!(s, Stmt::If { .. }));
    if first.parts || far && !reads_again(p, [then, other], [yes, no]) {
        return None;
    }
    // Between the two alone the values need not wait for the second. A question
    // in between goes in front of both where it can: what the first arm makes
    // then does not wait for it.
    let (front, behind) = [!far, far].into_iter().find_map(|lazy| sides(p, lines, &first, &second, lazy))?;
    for (to, from) in [(then, yes), (other, no)] {
        let mut lines = std::mem::take(&mut p.bodies[from.0 as usize]);
        p.bodies[to.0 as usize].append(&mut lines);
    }
    let at = n + front.len();
    let question = p.body(b)[n];
    let lines = front.into_iter().chain([question]).chain(behind);
    p.bodies[b.0 as usize].splice(n..=k, lines);
    Some(at)
}

/// The lines between two questions that go in front of both, and those that go
/// behind both. One that may stand on both sides goes behind for the `lazy`, in
/// front for the others.
fn sides(p: &Clean, lines: &[Stmt], first: &Arms, second: &Arms, lazy: bool) -> Option<(Vec<Stmt>, Vec<Stmt>)> {
    let (mut front, mut behind) = (vec![], vec![]);
    // What the lines behind are.
    let mut late = Arms::default();
    let mut made = HashSet::default();
    for &s in lines {
        let of = Arms::of_line(p, s);
        if of.acts || of.writes || of.parts {
            return None;
        }
        let v = if let Stmt::Let(v) = s { Some(v) } else { None };
        let early = of.values.is_disjoint(&made) && of.apart(first) && of.apart(&late);
        let after = v.is_none_or(|v| !second.values.contains(&v)) && of.apart(second) && !second.parts;
        if early && !(lazy && after) {
            front.push(s);
        } else if after {
            made.extend(v);
            late.sets.extend(of.sets);
            late.reads.extend(of.reads);
            behind.push(s);
        } else {
            return None;
        }
    }
    Some((front, behind))
}

#[cfg(test)]
#[path = "again_tests.rs"]
mod tests;
