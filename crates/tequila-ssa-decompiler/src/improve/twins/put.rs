//! Writes two pieces as one, behind the `if` whose arms had them.

use crate::hash::Map as HashMap;
use std::collections::VecDeque;

use super::map::At;
use super::{Piece, args, same, within};
use crate::clean::{AccessId, Body, Clean, Def, Join, Op, Stmt, Ty, Value};

/// Joins to fill, behind the line of a value or (`None`) at the end.
type Fill = HashMap<Option<Value>, Vec<Stmt>>;

/// What the one piece needs from the two ways.
struct Bring<'a> {
    piece: &'a Piece,
    /// The arm of the first.
    arm: Body,
    joins: HashMap<(Value, Value), Value>,
    copies: HashMap<Value, Value>,
    first: Fill,
    second: Fill,
    /// The lines the piece starts with.
    start: Vec<Stmt>,
}

impl Bring<'_> {
    /// The operand that is `v` by the first way and `w` by the second.
    fn operand(&mut self, p: &mut Clean, v: Value, w: Value) -> Value {
        if v == w || self.piece.of.contains_key(&v) {
            return v;
        }
        if same(p, v, w) {
            return self.copy(p, v);
        }
        if let Some(&known) = self.joins.get(&(v, w)) {
            return known;
        }
        let j = Join(p.joins.len() as u32);
        p.joins.push(p.ty(v));
        let m = &self.piece.m;
        for (v, end, fill) in [(v, self.piece.a, &mut self.first), (w, self.piece.b, &mut self.second)] {
            // Only a line in an `if` of the piece is out of sight at its end.
            let deep = m.made_in(v, end) && m.home[v.0 as usize] != Some(end);
            fill.entry(deep.then_some(v)).or_default().push(Stmt::Set(j, v));
        }
        let read = p.add(Def { op: Op::Join(j), args: [Value::NONE; 4], uniform: false, ..*p.def(v) });
        self.start.push(Stmt::Let(read));
        self.joins.insert((v, w), read);
        read
    }

    /// The same value, made by lines of the piece.
    fn copy(&mut self, p: &mut Clean, v: Value) -> Value {
        if !self.piece.m.made_in(v, self.arm) {
            return v;
        }
        if let Some(&known) = self.copies.get(&v) {
            return known;
        }
        let new: Vec<Value> = args(p, v).into_iter().map(|a| self.copy(p, a)).collect();
        let mut d = *p.def(v);
        if let Op::Access(a) = d.op {
            p.accesses.push(*p.access(a));
            d.op = Op::Access(AccessId(p.accesses.len() as u32 - 1));
        }
        let copy = p.add(d);
        give(p, copy, new);
        self.start.push(Stmt::Let(copy));
        self.copies.insert(v, copy);
        copy
    }
}

/// Gives the line of `v` other operands, in the order of [`args`].
fn give(p: &mut Clean, v: Value, new: Vec<Value>) {
    let mut new = new.into_iter();
    let mut next = || new.next().expect("as many as before");
    let mut d = *p.def(v);
    d.args.iter_mut().filter(|a| **a != Value::NONE).for_each(|a| *a = next());
    if let Op::Access(a) = d.op {
        p.accesses[a.0 as usize].each_value_mut(|a| *a = next());
    }
    p.values[v.0 as usize] = d;
}

fn keep(s: Stmt, fill: &Fill, stay: &mut Vec<Stmt>) {
    stay.push(s);
    if let Stmt::Let(v) = s {
        stay.extend(fill.get(&Some(v)).into_iter().flatten());
    }
}

fn body(p: &mut Clean, lines: Vec<Stmt>) -> Body {
    p.bodies.push(lines);
    Body(p.bodies.len() as u32 - 1)
}

fn sorted<T: Ord>(all: impl Iterator<Item = T>) -> Vec<T> {
    let mut all: Vec<T> = all.collect();
    all.sort_unstable();
    all
}

/// The operands the lines of the piece have in the end.
struct Taken {
    whens: HashMap<At, Value>,
    /// In the order of the lines.
    sets: HashMap<Join, VecDeque<Value>>,
    fill: Fill,
}

impl Piece {
    pub(super) fn join(self, p: &mut Clean) {
        let (round, at) = self.split;
        let Stmt::If { then, other, .. } = p.body(round)[at] else { unreachable!() };
        let new = || Default::default();
        let mut bring =
            Bring { piece: &self, arm: then, joins: HashMap::default(), copies: HashMap::default(), first: new(), second: new(), start: vec![] };
        let mut sets = HashMap::default();
        // In the order of the program: the new joins are numbered as they come.
        for (j, k) in sorted(self.out.iter().map(|&j| (j, j)).chain(self.own.iter().map(|(&j, &k)| (j, k)))) {
            let to = self.filled(j, k).into_iter().map(|(v, w)| bring.operand(p, v, w)).collect();
            sets.insert(j, to);
        }
        let twins = sorted(self.of.iter().map(|(&v, w)| (v, w[0])));
        for (v, w) in twins.into_iter().chain(self.acts.iter().copied()) {
            let new = args(p, v).into_iter().zip(args(p, w)).map(|(v, w)| bring.operand(p, v, w)).collect();
            give(p, v, new);
        }
        let mut whens = HashMap::default();
        for (at, to) in sorted(self.rounds.iter().map(|(&at, &to)| (at, to))) {
            if let (Stmt::If { when: v, .. }, Stmt::If { when: w, .. }) = (p.body(at.0)[at.1], p.body(to.0)[to.1]) {
                whens.insert(at, bring.operand(p, v, w));
            }
        }
        let Bring { first, second, start: mut lines, .. } = bring;
        self.take(p, self.a, &mut Taken { whens, sets, fill: first }, &mut lines);
        self.leave(p, self.b, &second);
        if (self.a, self.b) == (then, other) {
            p.bodies[round.0 as usize].splice(at + 1..at + 1, lines);
            return;
        }
        let flag = Join(p.joins.len() as u32);
        p.joins.push(Ty::BOOL);
        let [no, yes, when] = [Op::Constant(0), Op::Constant(1), Op::Join(flag)].map(|op| {
            let uniform = !matches!(op, Op::Join(_));
            p.add(Def { op, ty: Ty::BOOL, args: [Value::NONE; 4], uniform, precise: false, place: u32::MAX })
        });
        for b in [self.a, self.b] {
            p.bodies[b.0 as usize].push(Stmt::Set(flag, yes));
        }
        let (then, other) = (body(p, lines), body(p, vec![]));
        let to = &mut p.bodies[round.0 as usize];
        to.splice(at + 1..at + 1, [Stmt::Let(when), Stmt::If { when, then, other }]);
        to.insert(at, Stmt::Set(flag, no));
    }

    /// Moves the lines of the first piece in `b` to `to`.
    fn take(&self, p: &mut Clean, b: Body, taken: &mut Taken, to: &mut Vec<Stmt>) {
        let mut stay = vec![];
        for (i, s) in std::mem::take(&mut p.bodies[b.0 as usize]).into_iter().enumerate() {
            match s {
                Stmt::Set(j, _) if self.moves_first(s) => {
                    let v = taken.sets.get_mut(&j).and_then(VecDeque::pop_front).expect("as many as there were");
                    to.push(Stmt::Set(j, v));
                }
                _ if self.moves_first(s) => to.push(s),
                Stmt::Loop { name, body: inner } if self.rounds.contains_key(&(b, i)) => {
                    let mut moved = vec![];
                    self.take(p, inner, taken, &mut moved);
                    if moved.is_empty() {
                        stay.push(s);
                    } else {
                        to.push(Stmt::Loop { name, body: body(p, moved) });
                    }
                }
                Stmt::If { then, other, .. } if self.rounds.contains_key(&(b, i)) => {
                    let [then, other] = [then, other].map(|arm| {
                        let mut moved = vec![];
                        self.take(p, arm, taken, &mut moved);
                        moved
                    });
                    if !then.is_empty() || !other.is_empty() {
                        let (then, other) = (body(p, then), body(p, other));
                        to.push(Stmt::If { when: taken.whens[&(b, i)], then, other });
                    }
                    self.rest(p, s, &mut stay);
                }
                _ => keep(s, &taken.fill, &mut stay),
            }
        }
        if b == self.a {
            stay.extend(taken.fill.get(&None).into_iter().flatten());
        }
        p.bodies[b.0 as usize] = stay;
    }

    /// Takes the lines of the second piece away.
    fn leave(&self, p: &mut Clean, b: Body, fill: &Fill) {
        let mut stay = vec![];
        for (i, s) in std::mem::take(&mut p.bodies[b.0 as usize]).into_iter().enumerate() {
            match s {
                _ if self.moves_second(s) => {}
                Stmt::If { .. } | Stmt::Loop { .. } if self.rounds_back.contains_key(&(b, i)) => {
                    within(s).for_each(|b| self.leave(p, b, fill));
                    self.rest(p, s, &mut stay);
                }
                _ => keep(s, fill, &mut stay),
            }
        }
        if b == self.b {
            stay.extend(fill.get(&None).into_iter().flatten());
        }
        p.bodies[b.0 as usize] = stay;
    }

    /// An `if` or a loop some lines of which have gone stays for the others.
    fn rest(&self, p: &Clean, s: Stmt, stay: &mut Vec<Stmt>) {
        if within(s).any(|b| !p.body(b).is_empty()) {
            stay.push(s);
        }
    }
}
