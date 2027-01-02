//! What stays in a register. One way to a join can bring something that is no
//! number, the word of a descriptor or half of a saved lane mask, where the
//! others bring numbers: the register held it where the program had nothing for
//! the variable yet. No source reads such a word as a number, so that way
//! brings nothing, if it is proved that nobody asks for it there: from the edge
//! on, what is known decides every branch and every effect without it.

use crate::hash::Set as HashSet;
use std::collections::BTreeMap;

use super::*;
use crate::clean::{Compare};

/// What a value is on a way that goes on from an edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Is {
    Sure(u32),
    /// It hangs on what was left out.
    Left,
}

use Is::{Left, Sure};

/// A set that was left out: from which node, to which, of which join.
pub type Gone = (usize, usize, Join);

impl Draft {
    /// Takes what is no number out of the joins. `gone` are the sides that are
    /// left out already, and why. A join that has nothing else stays without a
    /// value, and so does one whose missing side somebody reads.
    pub(super) fn left_over(&mut self, gone: Vec<(Gone, Refused)>) {
        // Joins that may be without a value: until something gives them one.
        let mut none: HashMap<Join, Refused> = self.broken.drain(..).collect();
        none.extend(gone.iter().map(|(g, why)| (g.2, why.clone())));
        if none.is_empty() {
            return;
        }
        let mut gone: HashMap<Gone, Refused> = gone.into_iter().collect();
        let sets = self.nodes.iter().flat_map(|n| &n.sets);
        let sets: Vec<(Join, Vec<Join>)> = sets.map(|s| (s.1, joins_of(&self.p, s.2))).collect();
        loop {
            let before = none.len();
            for (j, of) in &sets {
                if let Some(why) = of.iter().find_map(|k| none.get(k)).cloned() {
                    none.entry(*j).or_insert(why);
                }
            }
            if none.len() == before {
                break;
            }
        }
        let bad = |none: &HashMap<Join, Refused>, of: &[Join]| of.iter().find_map(|k| none.get(k)).cloned();
        while let Some((j, _)) = sets.iter().find(|(j, of)| none.contains_key(j) && bad(&none, of).is_none()) {
            none.remove(j);
        }
        let mut of = sets.iter().map(|s| &s.1);
        for (n, node) in self.nodes.iter_mut().enumerate() {
            node.sets.retain(|&(to, j, _)| match of.next().and_then(|of| bad(&none, of)) {
                Some(why) if !none.contains_key(&j) => {
                    gone.insert((n, to, j), why);
                    false
                }
                _ => true,
            });
        }
        gone.retain(|g, _| !none.contains_key(&g.2));
        if !gone.is_empty() {
            let mut edges: Vec<(usize, usize)> = gone.keys().map(|g| (g.0, g.1)).collect();
            edges.sort_unstable();
            edges.dedup();
            let mut walk = Walk { d: self, gone: &gone, alive: alive(self), clear: HashMap::default() };
            edges.retain(|&(from, to)| walk.asks(from, to));
            let asked = gone.iter().filter(|(g, _)| edges.contains(&(g.0, g.1)));
            self.broken.extend(asked.map(|(g, why)| (g.2, why.clone())));
        }
        self.broken.extend(none);
    }

    /// Why `v` is a number in one half alone.
    pub(super) fn half_of_nobody(&self, v: Value) -> Option<&Refused> {
        let d = self.p.def(v);
        d.args.iter().take(2).find_map(|a| self.nobodys.get(a)).filter(|_| d.op == Op::PackHalves)
    }

    /// Of the sides that bring half a number, those nobody asks for on the way
    /// they come go with the ones that bring none; the others stay.
    pub(super) fn leave_unasked(&mut self, gone: &mut Vec<(Gone, Refused)>, doubtful: Vec<((Gone, Refused), Value)>) {
        let has_more = |j: Join| self.nodes.iter().flat_map(|n| &n.sets).any(|s| s.1 == j);
        let (left, kept): (Vec<_>, Vec<_>) = doubtful.into_iter().partition(|((g, _), _)| has_more(g.2));
        let all: HashMap<Gone, Refused> = gone.iter().chain(left.iter().map(|x| &x.0)).cloned().collect();
        let alive = if left.is_empty() { vec![] } else { alive(self) };
        let mut walk = Walk { d: self, gone: &all, alive, clear: HashMap::default() };
        let (asked, unasked): (Vec<_>, Vec<_>) = left.into_iter().partition(|((g, _), _)| walk.asks(g.0, g.1));
        gone.extend(unasked.into_iter().map(|x| x.0));
        for (((from, to, j), _), v) in asked.into_iter().chain(kept) {
            self.nodes[from].sets.push((to, j, v));
        }
    }

    /// The same behind [`super::super::rays`], for what was no number before
    /// it. The walks took nodes away: a way that is new and brings nothing to
    /// one of these joins stands for theirs.
    pub fn left_behind_walks(&mut self) {
        let why: HashMap<Join, Refused> = self.left.iter().map(|(g, why)| (g.2, why.clone())).collect();
        if why.is_empty() && self.broken.is_empty() {
            return;
        }
        let g = &self.graph;
        let is_way = |from: usize, to: usize| g.before.get(to).is_some_and(|b| b.contains(&from));
        let old = std::mem::take(&mut self.left);
        let first_new = self.first_of_walks;
        let mut gone: Vec<(Gone, Refused)> = old.into_iter().filter(|((from, to, _), _)| is_way(*from, *to)).collect();
        for &n in &g.order {
            for line in &self.nodes[n].lines {
                let Stmt::Let(v) = *line else { continue };
                let Op::Join(j) = self.p.def(v).op else { continue };
                let Some(why) = why.get(&j) else { continue };
                let brings = |from: usize| self.nodes[from].sets.iter().any(|s| (s.0, s.1) == (n, j));
                let ways = g.before[n].iter().filter(|&&from| from >= first_new && !brings(from));
                gone.extend(ways.map(|&from| ((from, n, j), why.clone())));
            }
        }
        let mut stands = vec![false; self.nodes.len()];
        g.order.iter().for_each(|&n| stands[n] = true);
        self.nodes.iter_mut().zip(stands).filter(|n| !n.1).for_each(|n| n.0.sets.clear());
        self.broken.retain(|b| !why.contains_key(&b.0));
        self.left_over(gone);
    }
}

/// The joins `v` is made from.
fn joins_of(p: &Clean, v: Value) -> Vec<Join> {
    let (mut open, mut seen, mut joins) = (vec![v], HashSet::from_iter([v]), vec![]);
    while let Some(v) = open.pop() {
        if let Op::Join(j) = p.def(v).op {
            joins.push(j);
        }
        p.each_arg(v, |a| if seen.insert(a) { open.push(a) });
    }
    joins
}

/// An operation whose result other lanes see, or that changes memory.
fn shows(p: &Clean, v: Value) -> bool {
    p.def(v).op.lanes().is_some() || writes(p, v)
}

/// An operation that changes memory: it counts though nobody asks for its result.
pub(super) fn writes(p: &Clean, v: Value) -> bool {
    matches!(p.def(v).op, Op::Access(a) if p.access(a).writes())
}

/// What a lane knows at one place; a value that is not here is any number.
type Known = BTreeMap<Value, Is>;

/// The ways that go on from one edge.
struct Walk<'a> {
    d: &'a Draft,
    gone: &'a HashMap<Gone, Refused>,
    alive: Vec<Vec<u64>>,
    /// Where walks that ended without a question came by: another edge that
    /// comes there with as much known needs no walk of its own from there on.
    clear: Met,
}

/// Per node, and what is lacking there, what was known on the ways that came by.
type Met = HashMap<(usize, Vec<Value>), Vec<Known>>;

/// Whether a way that knew no more than `known` is among `met`: what was seen
/// with less known holds for this one too.
fn seen(met: &[Known], known: &Known) -> bool {
    met.iter().any(|old| old.iter().all(|(v, is)| known.get(v) == Some(is)))
}

/// How many times a node is looked at before a walk is given up. The longest
/// one that proves something in a program of the title takes 22,000.
const STEPS: usize = 200_000;

/// How many turns of a loop stay apart, each with its own numbers: enough for
/// the short ones that fill an array whose first content is nothing.
const TURNS: usize = 16;

impl Walk<'_> {
    /// Whether an effect or a branch past the edge hangs on what was left out.
    /// Ways that differ in what they lack stay apart, for what one knows says
    /// why it does not ask, and so do the turns of a short loop. One that lacks
    /// nothing any more is done.
    fn asks(&mut self, from: usize, to: usize) -> bool {
        let lacks = |k: &Known| k.iter().filter(|x| *x.1 == Left).map(|x| *x.0).collect::<Vec<_>>();
        let mut met = Met::default();
        let mut open = vec![(to, self.enter(from, to, &self.before(from, to)))];
        let mut steps = 0;
        while let Some((n, mut known)) = open.pop() {
            let lack = lacks(&known);
            if lack.is_empty() {
                continue;
            }
            let place = (n, lack);
            if self.clear.get(&place).is_some_and(|met| seen(met, &known)) {
                continue;
            }
            let met = met.entry(place).or_default();
            if seen(met, &known) {
                continue;
            }
            if met.len() < TURNS {
                met.push(known.clone());
            } else if let Some(last) = met.last_mut() {
                last.retain(|v, is| known.get(v) == Some(is));
                known.clone_from(last);
            }
            steps += 1;
            if steps > STEPS || !self.lines(n, &mut known) {
                return true;
            }
            match self.d.nodes[n].exit {
                DraftExit::All(t) => open.push((t, self.enter(n, t, &known))),
                DraftExit::Split { when, yes, no } => {
                    let is = self.get(when, &known, 0);
                    if is == Some(Left) {
                        return true;
                    }
                    for (t, answer) in [(yes, 1), (no, 0)] {
                        if is.is_none_or(|is| is == Sure(answer)) {
                            let mut known = known.clone();
                            self.suppose(when, answer, &mut known);
                            open.push((t, self.enter(n, t, &known)));
                        }
                    }
                }
                DraftExit::End => {}
            }
        }
        for (place, ways) in met {
            self.clear.entry(place).or_default().extend(ways);
        }
        false
    }

    /// The lines of node `n`; `false` where one shows what was left out.
    fn lines(&self, n: usize, known: &mut Known) -> bool {
        for line in &self.d.nodes[n].lines {
            let (Stmt::Let(v) | Stmt::Do(v)) = *line else { continue };
            // What the joins hold came with the edge.
            if matches!(self.d.p.def(v).op, Op::Join(_)) {
                continue;
            }
            known.remove(&v);
            let Some(is) = self.value(v, known, 0) else { continue };
            if is == Left && (matches!(line, Stmt::Do(_)) || shows(&self.d.p, v)) {
                return false;
            }
            known.insert(v, is);
        }
        true
    }

    /// What is known when the edge is taken: every way to it passed the nodes
    /// above, and a split of these whose one side leads here has its answer.
    fn before(&self, from: usize, to: usize) -> Known {
        let g = &self.d.graph;
        let mut above = vec![to, from];
        while let Some(&n) = above.last()
            && n != 0
        {
            above.push(g.above[n]);
        }
        let mut known = Known::new();
        for (k, pair) in above.windows(2).enumerate() {
            let (t, n) = (pair[0], pair[1]);
            if let DraftExit::Split { when, yes, no } = self.d.nodes[n].exit
                && yes != no
                && (t == yes || t == no)
                && (k == 0 || g.before[t][..] == [n])
            {
                self.suppose(when, u32::from(t == yes), &mut known);
            }
        }
        known
    }

    /// `v` is `bits`, and so is known what it was made of.
    fn suppose(&self, v: Value, bits: u32, known: &mut Known) {
        let p = &self.d.p;
        let d = p.def(v);
        if p.constant(v).is_some() {
            return;
        }
        known.insert(v, Sure(bits));
        match d.op {
            Op::BoolNot => self.suppose(d.args[0], u32::from(bits == 0), known),
            Op::BoolAnd if bits != 0 => d.args[..2].iter().for_each(|&a| self.suppose(a, 1, known)),
            Op::BoolOr if bits == 0 => d.args[..2].iter().for_each(|&a| self.suppose(a, 0, known)),
            Op::Compare(how @ (Compare::IntEq | Compare::IntNe)) if (how == Compare::IntEq) == (bits != 0) => {
                for (a, b) in [(0, 1), (1, 0)] {
                    if let Some(x) = p.constant(d.args[b]) {
                        self.suppose(d.args[a], x, known);
                    }
                }
            }
            _ => {}
        }
    }

    /// What is known past an edge, of what somebody reads there.
    fn enter(&self, from: usize, to: usize, known: &Known) -> Known {
        let mut held: HashMap<Join, Option<Is>> = HashMap::default();
        for s in self.d.nodes[from].sets.iter().filter(|s| s.0 == to) {
            held.insert(s.1, self.get(s.2, known, 0));
        }
        held.extend(self.gone.keys().filter(|g| (g.0, g.1) == (from, to)).map(|g| (g.2, Some(Left))));
        let alive = |v: Value| self.alive[to][v.0 as usize / 64] >> (v.0 % 64) & 1 == 1;
        let mut now: Known = known.iter().filter(|x| alive(*x.0)).map(|(&v, &is)| (v, is)).collect();
        for line in &self.d.nodes[to].lines {
            if let Stmt::Let(v) = *line
                && let Op::Join(j) = self.d.p.def(v).op
            {
                match held.get(&j) {
                    Some(&Some(is)) => _ = now.insert(v, is),
                    _ => _ = now.remove(&v),
                }
            }
        }
        now
    }

    /// What `v` is; made again from its operands, `deep` of them down, for a
    /// branch can have told more of these since.
    fn get(&self, v: Value, known: &Known, deep: u8) -> Option<Is> {
        match self.d.p.def(v).op {
            Op::Constant(bits) => Some(Sure(bits)),
            _ => known.get(&v).copied().or_else(|| if deep < 6 { self.value(v, known, deep + 1) } else { None }),
        }
    }

    fn value(&self, v: Value, known: &Known, deep: u8) -> Option<Is> {
        let p = &self.d.p;
        let d = p.def(v);
        if matches!(d.op, Op::Access(_)) {
            let mut left = false;
            p.each_arg(v, |a| left = left || self.get(a, known, deep) == Some(Left));
            return left.then_some(Left);
        }
        let mut args = [None; 4];
        let mut n = 0;
        for &a in d.args.iter().filter(|&&a| a != Value::NONE) {
            args[n] = self.get(a, known, deep);
            n += 1;
        }
        let args = &args[..n];
        let has = |x: Is| args[..2].contains(&Some(x));
        match (d.op, args) {
            (Op::And | Op::IntMul | Op::BoolAnd, _) if has(Sure(0)) => Some(Sure(0)),
            (Op::BoolOr, _) if has(Sure(1)) => Some(Sure(1)),
            (Op::Or, _) if d.ty == Ty::U32 && has(Sure(u32::MAX)) => Some(Sure(u32::MAX)),
            // One lane that says yes is enough.
            (Op::AnyLane, &[Some(Sure(1))]) => Some(Sure(1)),
            (Op::Select, &[Some(Sure(c)), yes, no]) => if c != 0 { yes } else { no },
            _ if args.contains(&Some(Left)) => Some(Left),
            (Op::BoolNot, &[Some(Sure(a))]) => Some(Sure(u32::from(a == 0))),
            (Op::Bits, &[Some(Sure(a))]) if d.ty.width == 1 => Some(Sure(a)),
            (Op::And | Op::BoolAnd, &[Some(Sure(a)), Some(Sure(b))]) => Some(Sure(a & b)),
            (Op::Or | Op::BoolOr, &[Some(Sure(a)), Some(Sure(b))]) => Some(Sure(a | b)),
            (Op::IntAdd, &[Some(Sure(a)), Some(Sure(b))]) if d.ty == Ty::U32 => Some(Sure(a.wrapping_add(b))),
            (Op::Compare(how), &[Some(Sure(a)), Some(Sure(b))]) => {
                let is = match how {
                    Compare::IntEq => a == b,
                    Compare::IntNe => a != b,
                    Compare::UnsignedLt => a < b,
                    Compare::UnsignedLe => a <= b,
                    Compare::SignedLt => (a as i32) < b as i32,
                    Compare::SignedLe => a as i32 <= b as i32,
                    _ => return None,
                };
                Some(Sure(u32::from(is)))
            }
            _ => None,
        }
    }
}

/// The values read in or past each node that are made before it.
fn alive(d: &Draft) -> Vec<Vec<u64>> {
    let mut alive = vec![vec![0; d.p.values.len().div_ceil(64)]; d.nodes.len()];
    let bit = |v: Value| (v.0 as usize / 64, 1u64 << (v.0 % 64));
    loop {
        let mut changed = false;
        for &n in d.graph.order.iter().rev() {
            let mut now = alive[n].clone();
            for &t in &d.graph.after[n] {
                now.iter_mut().zip(&alive[t]).for_each(|(a, b)| *a |= b);
            }
            let mut read = |v: Value| now[bit(v).0] |= bit(v).1;
            d.nodes[n].sets.iter().for_each(|s| read(s.2));
            if let DraftExit::Split { when, .. } = d.nodes[n].exit {
                read(when);
            }
            for line in d.nodes[n].lines.iter().rev() {
                let (Stmt::Let(v) | Stmt::Do(v)) = *line else { continue };
                // A join is read where the edge brings it.
                if !matches!(d.p.def(v).op, Op::Join(_)) {
                    now[bit(v).0] &= !bit(v).1;
                }
                d.p.each_arg(v, |a| now[bit(a).0] |= bit(a).1);
            }
            changed |= now != alive[n];
            alive[n] = now;
        }
        if !changed {
            return alive;
        }
    }
}

#[cfg(test)]
#[path = "lift_left_tests.rs"]
mod tests;
