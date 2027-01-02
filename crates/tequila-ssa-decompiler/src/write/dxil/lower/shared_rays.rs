//! Ray queries that are never in use together are one object, started again.
//!
//! Mesa's driver for AMD keeps the stack of a walk in group memory, 16 entries
//! deep where the program has a single object and 8 where it has more. A walk
//! that runs out of them finds its way back through the parents. The Windows
//! driver makes the same of both forms.
//!
//! A query is in use from its trace to the last line that may still ask it,
//! whichever way control takes there. What a lane does while another one is in
//! a loop is nothing to it: each lane has its own object.

use crate::clean::{Body, Clean, Loop, Op, Query, Scalar, Stmt, Trace, Ty, What};
use crate::edit::{Edit, each_line};

/// Queries by number.
type Set = u64;

const MOST: usize = Set::BITS as usize;

pub(super) fn run(p: &mut Clean) -> bool {
    let mut queries: Vec<Query> = p.accesses.iter().filter_map(|a| traced(&a.what)).map(|t| t.query).collect();
    queries.sort_unstable();
    queries.dedup();
    if queries.len() < 2 || queries.len() > MOST {
        return false;
    }
    let mut walk = Walk { p, queries: &queries, beside: vec![0; queries.len()], open: vec![] };
    walk.body(p.main, 0);
    let objects = objects(&walk.beside);
    if objects.iter().enumerate().all(|(n, &o)| n == o) {
        return false;
    }
    let number = |q: Query| queries.iter().position(|&x| x == q);
    // What all rays of an object ask is known when the program is compiled,
    // the rest of a ray's flags where it starts.
    let mut always = vec![u32::MAX; queries.len()];
    for t in p.accesses.iter().filter_map(|a| traced(&a.what)) {
        if let Some(n) = number(t.query) {
            always[objects[n]] &= t.flags;
        }
    }
    let object = |q: Query| number(q).map_or(q, |n| queries[objects[n]]);
    each_line(p, |e, line| {
        let (Stmt::Let(v) | Stmt::Do(v)) = *line else { return false };
        let op = match e.p.def(v).op {
            Op::Proceed(q) => Op::Proceed(object(q)),
            Op::Commit(q) => Op::Commit(object(q)),
            Op::Abort(q) => Op::Abort(object(q)),
            Op::Hit { query, which, hit } => Op::Hit { query: object(query), which, hit },
            Op::Access(id) => {
                let Some(mut t) = traced(&e.p.access(id).what) else { return false };
                let Some(n) = number(t.query) else { return false };
                own(e, &mut t, always[objects[n]], v);
                t.query = object(t.query);
                e.p.accesses[id.0 as usize].what = What::Trace(t);
                return true;
            }
            _ => return false,
        };
        e.p.values[v.0 as usize].op = op;
        true
    })
}

fn traced(w: &What) -> Option<Trace> {
    if let What::Trace(t) = w { Some(*t) } else { None }
}

/// Leaves `always` with the object, and what else `t` asks with its ray.
fn own(e: &mut Edit, t: &mut Trace, always: u32, at: crate::clean::Value) {
    let rest = t.flags & !always;
    t.flags = always;
    if rest != 0 {
        let rest = e.constant(Scalar::U32, rest);
        t.more = Some(t.more.map_or(rest, |more| e.make(Op::Or, Ty::U32, &[more, rest], at)));
    }
}

/// The object of each query: the first whose queries are all out of use while
/// this one is in use.
fn objects(beside: &[Set]) -> Vec<usize> {
    let mut held: Vec<(usize, Set)> = vec![];
    let mut out = vec![];
    for (n, &others) in beside.iter().enumerate() {
        let at = held.iter().position(|h| h.1 & others == 0).unwrap_or_else(|| {
            held.push((n, 0));
            held.len() - 1
        });
        held[at].1 |= 1 << n;
        out.push(held[at].0);
    }
    out
}

/// Goes through the lines from the last to the first with the queries that are
/// still asked.
struct Walk<'a> {
    p: &'a Clean,
    queries: &'a [Query],
    /// Of each query those that are in use where it starts, or the other way
    /// round.
    beside: Vec<Set>,
    /// Per open loop what is asked behind it and from its start on.
    open: Vec<(Loop, Set, Set)>,
}

impl Walk<'_> {
    fn number(&self, q: Query) -> Option<usize> {
        self.queries.iter().position(|&x| x == q)
    }

    fn line(&mut self, op: Op, asked: Set) -> Set {
        match op {
            Op::Proceed(q) | Op::Commit(q) | Op::Abort(q) | Op::Hit { query: q, .. } => {
                self.number(q).map_or(asked, |n| asked | 1 << n)
            }
            Op::Access(id) => {
                let Some(n) = traced(&self.p.access(id).what).and_then(|t| self.number(t.query)) else { return asked };
                let others = asked & !(1 << n);
                self.beside[n] |= others;
                for (k, b) in self.beside.iter_mut().enumerate() {
                    *b |= (others >> k & 1) << n;
                }
                others
            }
            _ => asked,
        }
    }

    /// What is asked from the start of `b` on, from what is asked behind it.
    fn body(&mut self, b: Body, mut asked: Set) -> Set {
        for &s in self.p.body(b).iter().rev() {
            asked = match s {
                Stmt::Let(v) | Stmt::Do(v) => self.line(self.p.def(v).op, asked),
                Stmt::If { then, other, .. } => self.body(then, asked) | self.body(other, asked),
                Stmt::Loop { name, body } => {
                    let mut start = 0;
                    loop {
                        self.open.push((name, asked, start));
                        let before = self.body(body, start) | start;
                        self.open.pop();
                        if before == start {
                            break start;
                        }
                        start = before;
                    }
                }
                Stmt::Break(l) | Stmt::Continue(l) => {
                    let o = self.open.iter().rev().find(|o| o.0 == l).expect("checked: inside the loop it names");
                    if matches!(s, Stmt::Break(_)) { o.1 } else { o.2 }
                }
                Stmt::Return => 0,
                // The lines behind a kill go on, for the neighbours.
                Stmt::Kill | Stmt::Set(..) => asked,
            };
        }
        asked
    }
}

#[cfg(test)]
#[path = "shared_rays_tests.rs"]
mod tests;
