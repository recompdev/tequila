//! Where the lanes of a quad still have a value: a line in a branch cannot ask
//! a neighbour that is not in it, but the value was made before.

use crate::clean::{Body, Clean, Def, Join, Op, Stmt, Ty, Value};
use crate::together::{goes, together};
use std::collections::BTreeMap;

/// A place in front of a line.
type Place = (Body, usize);

/// A question about a value, the type of the answer, and the lines that need it.
pub(super) struct Ask {
    pub of: Value,
    pub op: Op,
    pub ty: Ty,
    pub for_: Vec<Value>,
}

/// Asks each question while the lanes that made the value are still together,
/// and gives the answers in order. As late as that allows: the value is one
/// register up to there, its answers are several.
pub(super) fn ask_early(p: &mut Clean, asks: &[Ask]) -> Vec<Value> {
    let lines = Lines::new(p);
    let mut readers: BTreeMap<Value, Vec<Value>> = BTreeMap::new();
    for a in asks {
        readers.entry(a.of).or_default().extend(&a.for_);
    }
    let mut new: BTreeMap<Place, Vec<Stmt>> = BTreeMap::new();
    let mut last: Option<(Value, Value)> = None;
    let mut answers = Vec::with_capacity(asks.len());
    for &Ask { of: asked, op, ty, .. } in asks {
        let (from, steps) = source(p, asked);
        let to = new.entry(lines.latest(p, from, &readers[&asked])).or_default();
        let mut add = |def| {
            let v = p.add(def);
            to.push(Stmt::Let(v));
            v
        };
        let v = match last {
            Some((of, v)) if of == asked => v,
            _ => {
                // The value has to be there: a join is read again, and the
                // steps from it are made again.
                let held = lines.of(from).is_some_and(|l| l.join.is_some());
                let start = if held { add(lines.defs[from.0 as usize]) } else { from };
                steps.iter().rev().fold(start, |v, &step| {
                    let mut d = lines.defs[step.0 as usize];
                    d.args[0] = v;
                    add(d)
                })
            }
        };
        last = Some((asked, v));
        let args = [v, Value::NONE, Value::NONE, Value::NONE];
        answers.push(add(Def { op, args, ty, ..lines.defs[asked.0 as usize] }));
    }
    for (b, old) in p.bodies.iter_mut().enumerate() {
        let mut lines = Vec::with_capacity(old.len());
        for n in 0..=old.len() {
            lines.extend(new.remove(&(Body(b as u32), n)).unwrap_or_default());
            lines.extend(old.get(n));
        }
        *old = lines;
    }
    answers
}

/// Lanes that ask a neighbour of the quad in a branch: the console reads its
/// register, whether or not it is there. The question goes in front of the
/// branch: a neighbour that made the value answers, though it took no part in it.
/// One that never made it has nothing to say on either side, and HLSL leaves
/// open what is read of it. In a compute program too, where the partners are
/// then read by number (`lanes`).
pub(super) fn run(p: &mut Clean) -> bool {
    let asks_quad = |d: &Def| matches!(d.op, Op::QuadSwizzle(_) | Op::CoarseDx | Op::CoarseDy | Op::FineDx | Op::FineDy);
    if !p.values.iter().any(asks_quad) {
        return false;
    }
    let mut late: Vec<Value> = Vec::new();
    let whole = together(p);
    crate::clean::each_line(p, p.main, &mut |s| {
        if let Stmt::Let(v) = s
            && asks_quad(p.def(v))
            && !whole[v.0 as usize]
        {
            late.push(v);
        }
    });
    if late.is_empty() {
        return false;
    }
    let asks: Vec<_> = late.iter().map(|&v| Ask { of: p.def(v).args[0], op: p.def(v).op, ty: p.ty(v), for_: vec![v] }).collect();
    for (v, early) in late.into_iter().zip(ask_early(p, &asks)) {
        let args = [early, Value::NONE, Value::NONE, Value::NONE];
        p.values[v.0 as usize] = Def { op: Op::Bits, args, ..*p.def(v) };
    }
    true
}

/// What a value is taken from, and the lines that only take it out, the
/// last first.
fn source(p: &Clean, mut v: Value) -> (Value, Vec<Value>) {
    let mut steps = Vec::new();
    loop {
        let d = p.def(v);
        match d.op {
            Op::Part(n) if p.def(d.args[0]).op == Op::Vector => v = p.def(d.args[0]).args[usize::from(n)],
            Op::Part(_) | Op::Bits => {
                steps.push(v);
                v = d.args[0];
            }
            _ => return (v, steps),
        }
    }
}

/// Where the lines are.
struct Lines {
    /// Every value as it was.
    defs: Vec<Def>,
    line: Vec<Option<Line>>,
    /// The statement a body is in.
    around: Vec<Option<(Place, bool)>>,
}

#[derive(Clone, Copy)]
struct Line {
    place: Place,
    /// Of a line that reads one.
    join: Option<Join>,
}

impl Lines {
    fn new(p: &Clean) -> Self {
        let mut l = Lines { defs: p.values.clone(), line: vec![None; p.values.len()], around: vec![None; p.bodies.len()] };
        for (b, lines) in p.bodies.iter().enumerate() {
            for (n, &s) in lines.iter().enumerate() {
                let place = (Body(b as u32), n);
                match s {
                    Stmt::Let(v) | Stmt::Do(v) => {
                        let join = if let Op::Join(j) = p.def(v).op { Some(j) } else { None };
                        l.line[v.0 as usize] = Some(Line { place, join });
                    }
                    Stmt::If { then, other, .. } => {
                        for b in [then, other] {
                            l.around[b.0 as usize] = Some((place, false));
                        }
                    }
                    Stmt::Loop { body, .. } => l.around[body.0 as usize] = Some((place, true)),
                    _ => {}
                }
            }
        }
        l
    }

    fn of(&self, v: Value) -> Option<Line> {
        self.line[v.0 as usize]
    }

    /// The last place in front of the lines `for_` where every lane still runs
    /// that ran where `v` was there first.
    fn latest(&self, p: &Clean, v: Value, for_: &[Value]) -> Place {
        let (b, first) = self.place(p, v);
        let mut last = p.body(b).len();
        // What a join holds may be set again behind the line that reads it.
        let join = self.of(v).filter(|l| l.join.is_some()).map(|_| v);
        for &reader in for_.iter().chain(&join) {
            let mut at = self.of(reader).map(|l| l.place);
            while let Some((inside, _)) = at.filter(|at| at.0 != b) {
                at = self.around[inside.0 as usize].map(|a| a.0);
            }
            last = last.min(at.map_or(first, |at| at.1));
        }
        let last = last.max(first);
        let gone = p.body(b)[first..last].iter().position(|&s| goes(p, s));
        (b, gone.map_or(last, |n| first + n))
    }

    /// Where `v` is there first: behind its line, or at the program's start.
    /// For what a join holds, behind the last line in front that sets it.
    fn place(&self, p: &Clean, v: Value) -> Place {
        let Some(line) = self.of(v) else { return (p.main, 0) };
        let (mut b, mut n) = line.place;
        let Some(j) = line.join else { return (b, n + 1) };
        loop {
            if let Some(set) = p.body(b)[..n].iter().rposition(|&s| sets(p, s, j)) {
                return (b, set + 1);
            }
            match self.around[b.0 as usize] {
                Some((outside, false)) => (b, n) = outside,
                // Another turn may set it.
                Some((_, true)) | None => return (b, 0),
            }
        }
    }
}

/// Whether a statement can change what a join holds.
fn sets(p: &Clean, s: Stmt, j: Join) -> bool {
    let inside = |b: Body| p.body(b).iter().any(|&s| sets(p, s, j));
    match s {
        Stmt::Set(k, _) => k == j,
        Stmt::If { then, other, .. } => inside(then) || inside(other),
        Stmt::Loop { body, .. } => inside(body),
        _ => false,
    }
}

#[cfg(test)]
#[path = "held_tests.rs"]
mod tests;
