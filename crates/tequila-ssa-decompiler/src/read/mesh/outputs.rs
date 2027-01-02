//! Puts the counts and the outputs where the author has them. The console
//! exports last: what a lane computed for its vertex waits in registers until
//! then, and the lane asks once more whether it has a vertex. The author says
//! the counts, then gives each value where it is made.

use crate::hash::Map as HashMap;

use super::{Counts, first, made, same};
use crate::clean::{Body, Clean, Join, Op, Stmt, Ty, Value};

/// The counts as early as they are known, then each block of outputs at the end
/// of the block that makes its values, where there is one.
pub(super) fn placed(p: &mut Clean, counts: &Counts) {
    let first_output = p.body(p.main).iter().position(|s| makes(p, s)).unwrap_or(p.body(p.main).len());
    let mut from = 0;
    for v in [counts.vertices, counts.triangles] {
        from = from.max(fixed_until(p, v, first_output));
    }
    let main = p.main.0 as usize;
    let mut lines = std::mem::take(&mut p.bodies[main]);
    let mut early = vec![];
    for v in [counts.vertices, counts.triangles] {
        pull(p, v, &mut lines, from, &mut early);
    }
    let args = [counts.vertices, counts.triangles];
    let say = made(p, Op::MeshCounts, Ty::U32, &args, u32::MAX);
    early.push(Stmt::Do(say));
    lines.splice(from..from, early);
    p.bodies[main] = lines;
    let mut n = from;
    while n < p.bodies[main].len() {
        if !moved(p, from, n) {
            n += 1;
        }
    }
}

fn makes(p: &Clean, s: &Stmt) -> bool {
    match *s {
        Stmt::Do(v) => matches!(p.def(v).op, Op::VertexOutput(_) | Op::PrimitiveOutput(_) | Op::Triangle),
        Stmt::If { then, other, .. } => [then, other].iter().any(|&b| p.body(b).iter().any(|s| makes(p, s))),
        Stmt::Loop { body, .. } => p.body(body).iter().any(|s| makes(p, s)),
        _ => false,
    }
}

/// The line of the main body from which on `v` can be made: after the last line
/// it needs that cannot move.
fn fixed_until(p: &Clean, v: Value, before: usize) -> usize {
    let lines = &p.body(p.main)[..before];
    let (mut open, mut at) = (vec![v], 0);
    while let Some(v) = open.pop() {
        let Some(n) = lines.iter().position(|s| *s == Stmt::Let(v)) else { continue };
        if p.def(v).op.pure() { p.each_arg(v, |a| open.push(a)) } else { at = at.max(n + 1) }
    }
    at
}

/// Takes the lines that make `v` out of `lines` from `from` on, into `out`.
fn pull(p: &Clean, v: Value, lines: &mut Vec<Stmt>, from: usize, out: &mut Vec<Stmt>) {
    let Some(n) = lines[from..].iter().position(|s| *s == Stmt::Let(v)) else { return };
    let line = lines.remove(from + n);
    p.each_arg(v, |a| pull(p, a, lines, from, out));
    out.push(line);
}

/// Moves the outputs of line `n` of the main body to the end of an earlier
/// block, not before line `from`, that runs for the same lanes.
fn moved(p: &mut Clean, from: usize, n: usize) -> bool {
    let lines = p.body(p.main);
    let Stmt::If { when, then: own, other } = lines[n] else { return false };
    let only_outputs = |s: &Stmt| match *s {
        Stmt::Let(v) => p.def(v).op.pure(),
        s => makes(p, &s) && matches!(s, Stmt::Do(_)),
    };
    if !p.body(other).is_empty() || !lines[n..=n].iter().any(|s| makes(p, s)) || !p.body(own).iter().all(only_outputs) {
        return false;
    }
    let earlier = |k: &usize| matches!(lines[*k], Stmt::If { when: w, then, .. } if for_the_same(p, w, when) && !ends(p, then));
    let Some(k) = (from..n).rev().find(earlier) else { return false };
    let Stmt::If { then, .. } = lines[k] else { return false };
    let mut copy = Copy { p, block: then, k, n, now: HashMap::default(), lines: vec![] };
    let mut out = vec![];
    for s in copy.p.body(own).to_vec() {
        let (Stmt::Let(v) | Stmt::Do(v)) = s else { return false };
        let mut d = *copy.p.def(v);
        for a in d.args.iter_mut().filter(|a| **a != Value::NONE) {
            match copy.value(*a) {
                Some(b) => *a = b,
                None => return false,
            }
        }
        out.append(&mut copy.lines);
        let new = copy.p.add(d);
        copy.now.insert(v, new);
        out.push(if let Stmt::Let(_) = s { Stmt::Let(new) } else { Stmt::Do(new) });
    }
    p.bodies[then.0 as usize].extend(out);
    p.bodies[own.0 as usize].clear();
    p.bodies[p.main.0 as usize].remove(n);
    true
}

/// Whether two conditions let the same lanes in. A count is one for the group,
/// so the first lane's is each lane's own.
fn for_the_same(p: &Clean, a: Value, b: Value) -> bool {
    let (x, y) = (p.def(a), p.def(b));
    let counted = matches!(x.op, Op::Compare(_)) && x.op == y.op;
    same(p, a, b) || counted && (0..2).all(|k| same(p, first(p, x.args[k]), first(p, y.args[k])))
}

fn ends(p: &Clean, b: Body) -> bool {
    matches!(p.body(b).last(), Some(Stmt::Return | Stmt::Kill | Stmt::Break(_) | Stmt::Continue(_)))
}

/// Values of the main body between lines `k` and `n` as the end of `block`, the
/// arm of line `k`, has them.
struct Copy<'a> {
    p: &'a mut Clean,
    block: Body,
    k: usize,
    n: usize,
    now: HashMap<Value, Value>,
    lines: Vec<Stmt>,
}

impl Copy<'_> {
    fn value(&mut self, v: Value) -> Option<Value> {
        if let Some(&w) = self.now.get(&v) {
            return Some(w);
        }
        let at = self.p.body(self.p.main).iter().position(|s| *s == Stmt::Let(v));
        // Of an earlier line, or of none.
        let Some(at) = at.filter(|&at| at > self.k) else { return Some(v) };
        let mut d = *self.p.def(v);
        let new = match d.op {
            Op::Join(j) => {
                if at >= self.n || self.set_between(j) {
                    return None;
                }
                match self.stored(j) {
                    Some(v) => v,
                    None => self.line(d),
                }
            }
            op if op.pure() => {
                for a in d.args.iter_mut().filter(|a| **a != Value::NONE) {
                    *a = self.value(*a)?;
                }
                self.line(d)
            }
            _ => return None,
        };
        self.now.insert(v, new);
        Some(new)
    }

    fn line(&mut self, d: crate::clean::Def) -> Value {
        let v = self.p.add(d);
        self.lines.push(Stmt::Let(v));
        v
    }

    /// What the block itself stores in `j` last.
    fn stored(&self, j: Join) -> Option<Value> {
        for s in self.p.body(self.block).iter().rev() {
            match *s {
                Stmt::Set(k, v) if k == j => return Some(v),
                Stmt::Let(_) | Stmt::Do(_) | Stmt::Set(..) => {}
                _ => return None,
            }
        }
        None
    }

    fn set_between(&self, j: Join) -> bool {
        fn sets(p: &Clean, lines: &[Stmt], j: Join) -> bool {
            lines.iter().any(|s| match *s {
                Stmt::Set(k, _) => k == j,
                Stmt::If { then, other, .. } => sets(p, p.body(then), j) || sets(p, p.body(other), j),
                Stmt::Loop { body, .. } => sets(p, p.body(body), j),
                _ => false,
            })
        }
        sets(self.p, &self.p.body(self.p.main)[self.k + 1..self.n], j)
    }
}
