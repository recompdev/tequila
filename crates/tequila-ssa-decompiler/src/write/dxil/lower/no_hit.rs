// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! What a ray hit is asked for only where the ray hit something.
//!
//! The console's walk is lines of the title: before a triangle is taken its
//! numbers are those the title began with, so a line may stand with no question
//! in front. A query has none then: by D3D12's table all but the status, the
//! length of the ray and the ray itself may be asked for only behind a hit
//! (<https://microsoft.github.io/DirectX-Specs/d3d/Raytracing.html>, "RayQuery
//! intrinsics", by `CommittedStatus`). A choice between a number of the hit and
//! another one asks for both.
//!
//! Such a line goes under a question of its own, with the others up to the next
//! change of the query. Without a hit its value is 0, which nobody had a right to
//! read.
//!
//! How far the ray went may be asked for without a hit, but not of a query that
//! has no ray: where the program computes the slot of the scene, and the slot
//! holds none, nothing was traced (`emit::rays`). There it stands under the
//! question too, and without a hit it is the end of the ray, as D3D12 has it.

use crate::clean::{Body, Clean, Def, Hit, Join, Op, Query, Stmt, Ty, Value, What, Which};
use crate::write::dxil::Options;

pub(super) fn run(p: &mut Clean, _: &Options) -> bool {
    if !p.values.iter().any(|d| asks(d.op).is_some()) {
        return false;
    }
    let mut walk = Walk { p, changed: false };
    walk.body(walk.p.main, Known::default());
    walk.changed
}

/// The query whose nearest hit `op` asks a number of, and whether that is the
/// length of the ray.
fn asks(op: Op) -> Option<(Query, bool)> {
    match op {
        Op::Hit { hit: Hit::Any | Hit::Limit, .. } => None,
        Op::Hit { query, which: Which::Committed, hit } => Some((query, hit == Hit::Time)),
        _ => None,
    }
}

/// What holds at a line.
#[derive(Clone, Default)]
struct Known {
    /// Queries that have a hit.
    hit: Vec<Query>,
    /// The end of the ray of a query that may not have been traced.
    end: Vec<(Query, Value)>,
    /// The answers to "is there a hit" of the ray a query has now; whether a
    /// line behind may have found one.
    asked: Vec<(Query, Value, bool)>,
    /// The two sides of our own question, while its answer is that of now.
    open: Vec<(Query, Body, Body)>,
}

impl Known {
    /// Another ray.
    fn traced(&mut self, q: Query) {
        self.hit.retain(|&x| x != q);
        self.end.retain(|x| x.0 != q);
        self.asked.retain(|x| x.0 != q);
        self.open.retain(|x| x.0 != q);
    }

    /// Its walk went on.
    fn moved(&mut self, q: Query) {
        self.asked.iter_mut().filter(|x| x.0 == q).for_each(|x| x.2 = true);
        self.open.retain(|x| x.0 != q);
    }

    fn line(&mut self, p: &Clean, op: Op) {
        match op {
            Op::Proceed(q) | Op::Commit(q) => self.moved(q),
            Op::Access(id) => {
                if let What::Trace(t) = p.access(id).what {
                    self.traced(t.query);
                }
            }
            _ => {}
        }
    }

    /// What the lines of `b` do, whichever of them run.
    fn lines(&mut self, p: &Clean, b: Body) {
        crate::clean::each_line(p, b, &mut |s| {
            if let Stmt::Let(v) | Stmt::Do(v) = s {
                self.line(p, p.def(v).op);
            }
        });
    }

    /// `when` is `is` from here on.
    fn learn(&mut self, p: &Clean, when: Value, is: bool) {
        let d = p.def(when);
        match d.op {
            Op::BoolNot => self.learn(p, d.args[0], !is),
            Op::BoolAnd if is => d.args[..2].iter().for_each(|&a| self.learn(p, a, true)),
            Op::BoolOr if !is => d.args[..2].iter().for_each(|&a| self.learn(p, a, false)),
            // A hit stays one until the next ray.
            _ if is => self.hit.extend(self.asked.iter().find(|x| x.1 == when).map(|x| x.0)),
            _ => {}
        }
    }
}

struct Walk<'a> {
    p: &'a mut Clean,
    changed: bool,
}

impl Walk<'_> {
    fn body(&mut self, b: Body, mut known: Known) {
        let lines = std::mem::take(&mut self.p.bodies[b.0 as usize]);
        let mut new = Vec::with_capacity(lines.len());
        for s in lines {
            match s {
                Stmt::Let(v) | Stmt::Do(v) => {
                    let op = self.p.def(v).op;
                    let end = |q| known.end.iter().find(|x| x.0 == q).map(|x| x.1);
                    match asks(op) {
                        Some((q, false)) if !known.hit.contains(&q) => self.ask(q, v, None, &mut known, &mut new),
                        Some((q, true)) if !known.hit.contains(&q) && end(q).is_some() => {
                            self.ask(q, v, end(q), &mut known, &mut new);
                        }
                        _ => known.line(self.p, op),
                    }
                    match op {
                        Op::Access(id) => {
                            let a = self.p.access(id);
                            if let What::Trace(t) = a.what
                                && a.on.is_some_and(|on| on.index.is_some())
                            {
                                known.end.push((t.query, t.ray[7]));
                            }
                        }
                        Op::Commit(q) => known.hit.push(q),
                        Op::Hit { query, which: Which::Committed, hit: Hit::Any } => known.asked.push((query, v, false)),
                        _ => {}
                    }
                }
                Stmt::If { when, then, other } => {
                    for (side, is) in [(then, true), (other, false)] {
                        let mut within = Known { open: vec![], ..known.clone() };
                        within.learn(self.p, when, is);
                        self.body(side, within);
                    }
                    known.lines(self.p, then);
                    known.lines(self.p, other);
                    // One side alone comes to the next line.
                    match (leaves(self.p, then), leaves(self.p, other)) {
                        (true, false) => known.learn(self.p, when, false),
                        (false, true) => known.learn(self.p, when, true),
                        _ => {}
                    }
                }
                Stmt::Loop { body, .. } => {
                    // Of a turn before this one too.
                    known.lines(self.p, body);
                    self.body(body, Known { open: vec![], ..known.clone() });
                }
                _ => {}
            }
            new.push(s);
        }
        self.p.bodies[b.0 as usize] = new;
    }

    /// Puts the number `v` of a hit of `q` under a question for the hit; without
    /// one it is `none`, or 0.
    fn ask(&mut self, q: Query, v: Value, none: Option<Value>, known: &mut Known, new: &mut Vec<Stmt>) {
        self.changed = true;
        let d = *self.p.def(v);
        let (then, other) = known.open.iter().find(|x| x.0 == q).map(|x| (x.1, x.2)).unwrap_or_else(|| {
            let any = Op::Hit { query: q, which: Which::Committed, hit: Hit::Any };
            let when = known.asked.iter().rev().find(|x| x.0 == q && !x.2).map(|x| x.1).unwrap_or_else(|| {
                let v = self.p.add(Def { op: any, ty: Ty::BOOL, args: [Value::NONE; 4], uniform: false, ..d });
                new.push(Stmt::Let(v));
                known.asked.push((q, v, false));
                v
            });
            let sides = [0, 1].map(|_| {
                self.p.bodies.push(vec![]);
                Body(self.p.bodies.len() as u32 - 1)
            });
            new.push(Stmt::If { when, then: sides[0], other: sides[1] });
            known.open.push((q, sides[0], sides[1]));
            (sides[0], sides[1])
        });
        self.p.joins.push(d.ty);
        let join = Join(self.p.joins.len() as u32 - 1);
        let asked = self.p.add(d);
        let zero = Def { op: Op::Constant(0), args: [Value::NONE; 4], uniform: true, precise: false, place: u32::MAX, ..d };
        let none = none.unwrap_or_else(|| self.p.add(zero));
        self.p.bodies[then.0 as usize].extend([Stmt::Let(asked), Stmt::Set(join, asked)]);
        self.p.bodies[other.0 as usize].push(Stmt::Set(join, none));
        self.p.values[v.0 as usize] = Def { op: Op::Join(join), args: [Value::NONE; 4], uniform: false, ..d };
    }
}

/// Whether no lane comes out at the end of `b`.
fn leaves(p: &Clean, b: Body) -> bool {
    match p.body(b).last() {
        Some(Stmt::Break(_) | Stmt::Continue(_) | Stmt::Return) => true,
        Some(&Stmt::If { then, other, .. }) => leaves(p, then) && leaves(p, other),
        _ => false,
    }
}

#[cfg(test)]
mod tests;
