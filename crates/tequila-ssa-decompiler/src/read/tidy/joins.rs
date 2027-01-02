//! Fewer joins: two that never hold different things at once are one, and what
//! both arms of an `if` store is stored before it. Registers had made two of
//! what the source has as one variable.

use crate::clean::{Body, Clean, Join, Loop, Op, Stmt, Value};
use crate::hash::Map;
use crate::live::{Set, add, has, put};

fn each(s: &Set) -> impl Iterator<Item = usize> + '_ {
    s.iter().enumerate().flat_map(|(w, &bits)| {
        std::iter::successors(Some(bits), |&b| Some(b & b.wrapping_sub(1))).take_while(|&b| b != 0).map(move |b| w * 64 + b.trailing_zeros() as usize)
    })
}

/// Whether two values are one: the same, or equal constants.
pub(super) fn alike(p: &Clean, a: Value, b: Value) -> bool {
    a == b || p.constant(a).is_some() && p.constant(a) == p.constant(b) && p.ty(a) == p.ty(b)
}

struct Live<'a> {
    p: &'a Clean,
    /// Per open loop: what is live after it and at its start.
    open: Vec<(Loop, Set, Set)>,
    /// Joins that hold different things at one time, each with the other; empty
    /// where nobody asks.
    apart: Vec<Set>,
    /// Per body the joins set somewhere in it, where `apart` is asked for.
    inside: Vec<Set>,
    /// Per body the joins somebody reads after its start as they are there.
    start: Vec<Set>,
    /// Room for [`Live::part`], which every `Set` asks.
    room: [Set; 2],
}

/// Per body the joins whose value at its start is still read, in it or after
/// it: another value put there before would be seen.
pub(super) fn read_from_start(p: &Clean) -> impl Fn(Body, Join) -> bool + use<> {
    let empty = vec![0; p.joins.len().div_ceil(64)];
    let mut l = Live { p, open: vec![], apart: vec![], inside: vec![], start: vec![empty.clone(); p.bodies.len()], room: Default::default() };
    l.body(p.main, empty);
    let start = l.start;
    move |b, j| has(&start[b.0 as usize], j.0 as usize)
}

impl Live<'_> {
    /// What is live before `b`, from what is live after it.
    fn body(&mut self, b: Body, mut live: Set) -> Set {
        let lines = self.p.body(b);
        for (i, s) in lines.iter().enumerate().rev() {
            match *s {
                Stmt::Let(v) => {
                    if let Op::Join(j) = self.p.def(v).op {
                        put(&mut live, j.0 as usize, true);
                    }
                }
                Stmt::Do(_) => {}
                Stmt::Set(j, v) => {
                    let j = j.0 as usize;
                    put(&mut live, j, false);
                    if !self.apart.is_empty() {
                        self.part(&lines[..i], j, v, &live);
                    }
                }
                Stmt::If { then, other, .. } => {
                    let mut before = self.body(then, live.clone());
                    add(&mut before, &self.body(other, live));
                    live = before;
                }
                Stmt::Loop { name, body } => {
                    let mut start = vec![0; live.len()];
                    loop {
                        self.open.push((name, live.clone(), start.clone()));
                        let before = self.body(body, start.clone());
                        self.open.pop();
                        if before == start {
                            break;
                        }
                        start = before;
                    }
                    live = start;
                }
                Stmt::Break(l) | Stmt::Continue(l) => {
                    if let Some(o) = self.open.iter().rev().find(|o| o.0 == l) {
                        live = if matches!(s, Stmt::Break(_)) { o.1.clone() } else { o.2.clone() };
                    }
                }
                Stmt::Return => live = vec![0; live.len()],
                // The lines behind a kill go on, for the neighbours.
                Stmt::Kill => {}
            }
        }
        self.start[b.0 as usize].clone_from(&live);
        live
    }

    /// Join `j` is set to `v` after `before`: those of `live` that are not known
    /// to hold `v` too are apart from it.
    fn part(&mut self, before: &[Stmt], j: usize, v: Value, live: &Set) {
        let [mut open, mut other] = std::mem::take(&mut self.room);
        open.clone_from(live);
        other.clear();
        other.resize(open.len(), 0);
        for s in before.iter().rev() {
            match *s {
                Stmt::Set(k, w) if has(&open, k.0 as usize) => {
                    put(&mut open, k.0 as usize, false);
                    put(&mut other, k.0 as usize, !alike(self.p, v, w));
                }
                Stmt::Let(r) if r == v => {
                    if let Op::Join(k) = self.p.def(r).op {
                        put(&mut open, k.0 as usize, false);
                    }
                    break;
                }
                Stmt::If { then, other: rest, .. } => {
                    [then, rest].iter().for_each(|b| take(&mut open, &self.inside[b.0 as usize], &mut other));
                }
                Stmt::Loop { body, .. } => take(&mut open, &self.inside[body.0 as usize], &mut other),
                _ => {}
            }
        }
        add(&mut other, &open);
        other.iter_mut().zip(&self.apart[j]).for_each(|(a, b)| *a &= !b);
        for k in each(&other) {
            put(&mut self.apart[k], j, true);
        }
        add(&mut self.apart[j], &other);
        self.room = [open, other];
    }
}

/// Moves what `from` and `these` share to `to`.
fn take(from: &mut Set, these: &Set, to: &mut Set) {
    for ((a, b), t) in from.iter_mut().zip(these).zip(to) {
        *t |= *a & b;
        *a &= !b;
    }
}

/// The joins set in `lines` and in the bodies in them, whose own are known.
fn set_in(lines: &[Stmt], inside: &[Set], empty: &Set) -> Set {
    let mut all = empty.clone();
    for s in lines {
        match *s {
            Stmt::Set(j, _) => put(&mut all, j.0 as usize, true),
            Stmt::If { then, other, .. } => [then, other].iter().for_each(|b| add(&mut all, &inside[b.0 as usize])),
            Stmt::Loop { body, .. } => add(&mut all, &inside[body.0 as usize]),
            _ => {}
        }
    }
    all
}

/// The same for `b` and each body in it.
fn all_set_in(p: &Clean, b: Body, inside: &mut [Set], empty: &Set) {
    for s in p.body(b) {
        match *s {
            Stmt::If { then, other, .. } => [then, other].iter().for_each(|&b| all_set_in(p, b, inside, empty)),
            Stmt::Loop { body, .. } => all_set_in(p, body, inside, empty),
            _ => {}
        }
    }
    inside[b.0 as usize] = set_in(p.body(b), inside, empty);
}

/// Whether join `j` is known to hold `v` after `before`.
fn holds(p: &Clean, before: &[Stmt], inside: &[Set], j: usize, v: Value) -> bool {
    let sets = |b: Body| has(&inside[b.0 as usize], j);
    for s in before.iter().rev() {
        match *s {
            Stmt::Set(k, w) if k.0 as usize == j => return alike(p, v, w),
            Stmt::Let(r) if r == v => return p.def(r).op == Op::Join(Join(j as u32)),
            Stmt::If { then, other, .. } if sets(then) || sets(other) => return false,
            Stmt::Loop { body, .. } if sets(body) => return false,
            _ => {}
        }
    }
    false
}

pub(super) fn one_name(p: &mut Clean) -> bool {
    let n = p.joins.len();
    if n < 2 {
        return tidy_sets(p);
    }
    let empty = vec![0; n.div_ceil(64)];
    let mut inside = vec![empty.clone(); p.bodies.len()];
    all_set_in(p, p.main, &mut inside, &empty);
    let mut l = Live { p, open: vec![], apart: vec![empty.clone(); n], inside, start: vec![vec![]; p.bodies.len()], room: Default::default() };
    l.body(p.main, empty);
    let mut apart = l.apart;
    // Those that are set to one value, or one to the other, are worth it.
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    // The joins set to a value, the last one first: each with the one before it.
    let mut given: Vec<(usize, Option<usize>)> = Vec::new();
    let mut last: Map<Value, usize> = Map::default();
    for s in p.bodies.iter().flatten() {
        let Stmt::Set(j, v) = *s else { continue };
        let j = j.0 as usize;
        if let Op::Join(from) = p.def(v).op {
            pairs.push((from.0 as usize, j));
        } else if p.constant(v).is_none() {
            let before = last.insert(v, given.len());
            let from = pairs.len();
            let same = std::iter::successors(before, |&n| given[n].1).map(|n| given[n].0);
            pairs.extend(same.filter(|&k| k != j).map(|k| (k, j)));
            pairs[from..].reverse();
            given.push((j, before));
        }
    }
    let mut now: Vec<usize> = (0..n).collect();
    let root = |now: &[usize], mut j: usize| {
        while now[j] != j {
            j = now[j];
        }
        j
    };
    for (a, b) in pairs {
        let (a, b) = (root(&now, a), root(&now, b));
        let (a, b) = (a.min(b), a.max(b));
        if a == b || p.joins[a] != p.joins[b] || has(&apart[a], b) {
            continue;
        }
        now[b] = a;
        let more = apart[b].clone();
        add(&mut apart[a], &more);
        for k in each(&more) {
            put(&mut apart[k], a, true);
        }
    }
    let mut changed = false;
    let to: Vec<Join> = (0..n).map(|j| Join(root(&now, j) as u32)).collect();
    for d in &mut p.values {
        if let Op::Join(j) = &mut d.op {
            changed |= to[j.0 as usize] != *j;
            *j = to[j.0 as usize];
        }
    }
    for s in p.bodies.iter_mut().flatten() {
        if let Stmt::Set(j, _) = s {
            *j = to[j.0 as usize];
        }
    }
    changed | tidy_sets(p)
}

/// A join set to what it holds, or set twice in a row, is set once.
fn tidy_sets(p: &mut Clean) -> bool {
    let main = p.main;
    let empty = vec![0; p.joins.len().div_ceil(64)];
    once(p, main, &mut vec![], &mut vec![empty.clone(); p.bodies.len()], &empty)
}

/// The same in one body, `before` the lines that run before it; `inside` has the
/// joins set in each body that is done.
fn once(p: &mut Clean, b: Body, before: &mut Vec<Stmt>, inside: &mut [Set], empty: &Set) -> bool {
    let mut changed = false;
    let from = before.len();
    let lines = std::mem::take(&mut p.bodies[b.0 as usize]);
    for (i, &s) in lines.iter().enumerate() {
        match s {
            Stmt::Set(j, v) => {
                let again = matches!(lines.get(i + 1), Some(Stmt::Set(k, _)) if *k == j);
                if again || holds(p, before, inside, j.0 as usize, v) {
                    changed = true;
                    continue;
                }
            }
            Stmt::If { then, other, .. } => {
                for arm in [then, other] {
                    changed |= once(p, arm, before, inside, empty);
                }
            }
            Stmt::Loop { body, .. } => changed |= once(p, body, &mut vec![], inside, empty),
            _ => {}
        }
        before.push(s);
    }
    let lines = before.split_off(from);
    inside[b.0 as usize] = set_in(&lines, inside, empty);
    p.bodies[b.0 as usize] = lines;
    changed
}

/// What both arms store before anybody reads it goes before the `if`.
pub(super) fn before(p: &mut Clean) -> bool {
    let mut changed = false;
    for b in 0..p.bodies.len() {
        let lines = std::mem::take(&mut p.bodies[b]);
        let mut out = Vec::with_capacity(lines.len());
        for s in lines {
            if let Stmt::If { then, other, .. } = s {
                while let Some((x, y)) = both(p, then, other) {
                    let set = p.bodies[then.0 as usize].remove(x);
                    p.bodies[other.0 as usize].remove(y);
                    out.push(set);
                    changed = true;
                }
            }
            out.push(s);
        }
        p.bodies[b] = out;
    }
    changed
}

/// The places in both arms of one store that may move up.
fn both(p: &Clean, then: Body, other: Body) -> Option<(usize, usize)> {
    let free = |b: Body, i: usize, j: Join| {
        let mut touched = false;
        for s in &p.body(b)[..i] {
            let mut one = |s: &Stmt| {
                touched |= match *s {
                    Stmt::Let(v) => p.def(v).op == Op::Join(j),
                    Stmt::Set(k, _) => k == j,
                    _ => false,
                }
            };
            one(s);
            match *s {
                Stmt::If { then, other, .. } => {
                    crate::clean::each_line(p, then, &mut |s| one(&s));
                    crate::clean::each_line(p, other, &mut |s| one(&s));
                }
                Stmt::Loop { body, .. } => crate::clean::each_line(p, body, &mut |s| one(&s)),
                // The rest does not run in every lane.
                Stmt::Break(_) | Stmt::Continue(_) | Stmt::Return | Stmt::Kill => touched = true,
                _ => {}
            }
        }
        !touched
    };
    let made = |b: Body, v: Value| p.body(b).contains(&Stmt::Let(v));
    p.body(then).iter().enumerate().find_map(|(x, s)| {
        let Stmt::Set(j, v) = *s else { return None };
        let same = |s: &Stmt| matches!(*s, Stmt::Set(k, w) if k == j && alike(p, v, w));
        let y = p.body(other).iter().position(same)?;
        (!made(then, v) && !made(other, v) && free(then, x, j) && free(other, y, j)).then_some((x, y))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::Build;
    use crate::clean::{Input, Ty};

    /// A count that a second join takes out of the loop.
    #[test]
    fn a_count_and_its_last_value_are_one() {
        let mut b = Build::new([8, 8, 1]);
        let (most, zero, one) = (b.input(Input::GroupIndex, Ty::U32), b.u32(0), b.u32(1));
        let (i, last) = (b.join(zero), b.join(zero));
        b.turns(|b, l| {
            let now = b.read(i);
            let next = b.make(Op::IntAdd, Ty::U32, &[now, one]);
            let more = b.less(next, most);
            b.choose(more, |b| b.line(Stmt::Set(i, next)), |b| {
                b.line(Stmt::Set(last, next));
                b.line(Stmt::Break(l));
            });
        });
        let v = b.read(last);
        let mut p = b.finish();
        while one_name(&mut p) | before(&mut p) {}
        assert_eq!(p.def(v).op, Op::Join(i));
        let sets = p.bodies.iter().flatten().filter(|s| matches!(s, Stmt::Set(..))).count();
        assert_eq!(sets, 2);
    }

    /// Two that are read at one time stay two.
    #[test]
    fn a_value_and_the_one_before_stay_apart() {
        let mut b = Build::new([8, 8, 1]);
        let (most, zero, one) = (b.input(Input::GroupIndex, Ty::U32), b.u32(0), b.u32(1));
        let (i, old) = (b.join(zero), b.join(one));
        b.turns(|b, l| {
            let (now, before) = (b.read(i), b.read(old));
            let next = b.make(Op::IntAdd, Ty::U32, &[now, before]);
            b.line(Stmt::Set(old, now));
            b.line(Stmt::Set(i, next));
            let more = b.less(next, most);
            b.choose(more, |_| {}, |b| b.line(Stmt::Break(l)));
        });
        let mut p = b.finish();
        one_name(&mut p);
        let joins = |p: &Clean| p.bodies.iter().flatten().filter(|s| matches!(s, Stmt::Set(..))).count();
        assert_eq!(joins(&p), 4);
    }

    /// A lane that is killed goes on for its neighbours: they read what it holds.
    #[test]
    fn two_that_part_in_front_of_a_kill_stay_apart() {
        let joins = |kill: bool| {
            let mut b = Build::new([8, 8, 1]);
            let (n, one, two) = (b.input(Input::GroupIndex, Ty::U32), b.u32(1), b.u32(2));
            let (i, old) = (b.join(n), b.join(n));
            let small = b.less(n, two);
            b.choose(small, |b| {
                b.line(Stmt::Set(i, one));
                b.line(if kill { Stmt::Kill } else { Stmt::Return });
            }, |_| {});
            b.read(i);
            b.read(old);
            let mut p = b.finish();
            one_name(&mut p);
            let mut left: Vec<_> = p.bodies.iter().flatten().filter_map(|s| if let Stmt::Set(j, _) = s { Some(*j) } else { None }).collect();
            left.sort_unstable();
            left.dedup();
            left.len()
        };
        assert_eq!(joins(true), 2);
        // Nobody reads anything behind a return.
        assert_eq!(joins(false), 1);
    }
}
