//! Which joins are still read, and where.
//!
//! A program often reads a variable only where a flag says that it was set. A
//! way that comes with the flag off brings nothing for it, though the variable
//! still holds something there. So what is read is kept with what has to hold
//! for the read to be reached; where that is denied, nobody reads it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::clean::{Body, Clean, Compare, Join, Loop, Op, Scalar, Stmt, Value};
use crate::hash::Map;

/// A set of joins.
pub(crate) type Set = Vec<u64>;

pub(crate) fn has(s: &Set, j: usize) -> bool {
    s[j / 64] >> (j % 64) & 1 == 1
}

pub(crate) fn put(s: &mut Set, j: usize, on: bool) {
    let bit = 1 << (j % 64);
    if on { s[j / 64] |= bit } else { s[j / 64] &= !bit }
}

pub(crate) fn add(s: &mut Set, more: &Set) {
    s.iter_mut().zip(more).for_each(|(a, b)| *a |= b);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Name {
    Join(Join),
    Value(Value),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum How {
    Is(u32),
    Not(u32),
}

impl How {
    fn allows(self, bits: u32) -> bool {
        match self {
            How::Is(k) => k == bits,
            How::Not(k) => k != bits,
        }
    }

    fn denies(self, other: How) -> bool {
        match (self, other) {
            (How::Is(a), How::Is(b)) => a != b,
            (How::Is(a), How::Not(b)) | (How::Not(a), How::Is(b)) => a == b,
            _ => false,
        }
    }
}

type Ask = (Name, How);

/// What has to hold for a read to be reached, in order: a list in [`Lists`].
/// Leaving one out is always right: more is read then.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Asks(u32);

impl Asks {
    /// Nothing has to.
    const NONE: Asks = Asks(0);
}

/// What is read from a place on.
type Reads = Map<Name, Asks>;

/// Asks kept for one read.
const MOST: usize = 12;
/// How deep a condition is taken apart.
const DEEP: u8 = 4;

/// The joins some line needs before another value is put in them, by place.
///
/// A line that reads a join and is not named here may still stand behind the
/// place, where the way from there does not come to it.
pub(crate) struct Live {
    /// At the start of each body; of a loop's, whichever turn it is.
    pub start: Vec<Set>,
    /// Behind the statement each body belongs to.
    pub after: Vec<Set>,
}

struct Walk<'a> {
    p: &'a Clean,
    live: Live,
    /// Per open loop what is read behind it and at its start.
    open: Vec<(Loop, Reads, Reads)>,
    /// The values something was ever asked of: few, and the others need no look.
    asked: Vec<Cell<bool>>,
    lists: RefCell<Lists>,
}

pub(crate) fn live(p: &Clean) -> Live {
    let empty = vec![0; p.joins.len().div_ceil(64)];
    let live = Live { start: vec![empty.clone(); p.bodies.len()], after: vec![empty; p.bodies.len()] };
    let mut w = Walk { p, live, open: vec![], asked: vec![Cell::new(false); p.values.len()], lists: RefCell::new(Lists::new()) };
    w.body(p.main, Reads::default());
    w.live
}

/// Every list of asks of a program, each once. Thousands of reads share a few
/// of them, so a state of the walk is small numbers and is copied as such, and
/// what becomes of a list is worked out once for all that have it.
struct Lists {
    all: Vec<Rc<[Ask]>>,
    known: Map<Rc<[Ask]>, Asks>,
    /// What two of them both ask.
    both: Map<(Asks, Asks), Asks>,
}

/// A list while it is made.
struct New {
    asks: [Ask; MOST],
    len: usize,
}

impl New {
    fn of(asks: impl Iterator<Item = Ask>) -> New {
        let mut new = New { asks: [(Name::Join(Join(0)), How::Is(0)); MOST], len: 0 };
        for a in asks {
            new.asks[new.len] = a;
            new.len += 1;
        }
        new
    }

    /// `more` too; whether the two do not deny each other.
    fn add(&mut self, more: &[Ask]) -> bool {
        for &(n, how) in more {
            let all = &self.asks[..self.len];
            if all.iter().any(|&(m, other)| m == n && how.denies(other)) {
                return false;
            }
            if let Err(at) = all.binary_search(&(n, how))
                && self.len < MOST
            {
                self.asks.copy_within(at..self.len, at + 1);
                self.asks[at] = (n, how);
                self.len += 1;
            }
        }
        true
    }
}

impl Lists {
    fn new() -> Lists {
        let none: Rc<[Ask]> = Rc::new([]);
        Lists { all: vec![none.clone()], known: Map::from_iter([(none, Asks::NONE)]), both: Map::default() }
    }

    fn of(&self, asks: Asks) -> &[Ask] {
        &self.all[asks.0 as usize]
    }

    fn put(&mut self, new: &New) -> Asks {
        let list = &new.asks[..new.len];
        if let Some(&asks) = self.known.get(list) {
            return asks;
        }
        let (list, asks) = (Rc::<[Ask]>::from(list), Asks(self.all.len() as u32));
        self.all.push(list.clone());
        self.known.insert(list, asks);
        asks
    }

    /// `asks` and `more`; `None` where the two deny each other.
    fn with(&mut self, asks: Asks, more: &[Ask]) -> Option<Asks> {
        let mut new = New::of(self.of(asks).iter().copied());
        new.add(more).then(|| self.put(&new))
    }

    /// What both ask.
    fn both(&mut self, a: Asks, b: Asks) -> Asks {
        if a == b || a == Asks::NONE || b == Asks::NONE {
            return if a == b { a } else { Asks::NONE };
        }
        if let Some(&both) = self.both.get(&(a, b)) {
            return both;
        }
        let too = |x: &Ask| self.of(b).binary_search(x).is_ok();
        let new = New::of(self.of(a).iter().copied().filter(too));
        let both = self.put(&new);
        self.both.insert((a, b), both);
        both
    }

    /// `n` is read where `asks` hold too: what both reads ask is left.
    fn read(&mut self, all: &mut Reads, n: Name, asks: Asks) {
        all.entry(n).and_modify(|old| *old = self.both(*old, asks)).or_insert(asks);
    }

    fn merge(&mut self, into: &mut Reads, from: &Reads) {
        from.iter().for_each(|(&n, &asks)| self.read(into, n, asks));
    }

    /// `more` holds too for all of `reads`; one that it denies goes.
    fn with_all(&mut self, reads: &mut Reads, more: &[Ask]) {
        let mut done = Map::default();
        reads.retain(|_, asks| {
            let now = *done.entry(*asks).or_insert_with(|| self.with(*asks, more));
            now.map(|now| *asks = now).is_some()
        });
    }

    /// Puts what `to` says of it in place of each thing `asks` ask of `name`;
    /// `None` where that cannot be.
    fn change(&mut self, asks: Asks, name: Name, to: &impl Fn(How) -> Option<Vec<Ask>>) -> Option<Asks> {
        let old = self.of(asks);
        let mut new = New::of(old.iter().copied().filter(|a| a.0 != name));
        for a in old.iter().filter(|a| a.0 == name) {
            if !new.add(&to(a.1)?) {
                return None;
            }
        }
        Some(self.put(&new))
    }

    /// The same in all of `reads`; one that cannot be reached goes.
    fn change_all(&mut self, reads: &mut Reads, name: Name, to: impl Fn(How) -> Option<Vec<Ask>>) {
        let mut done = Map::default();
        reads.retain(|_, asks| {
            if !self.of(*asks).iter().any(|a| a.0 == name) {
                return true;
            }
            let now = *done.entry(*asks).or_insert_with(|| self.change(*asks, name, &to));
            now.map(|now| *asks = now).is_some()
        });
    }
}

impl Walk<'_> {
    /// What can be asked: of one number, not of a vector.
    fn asks(&self, mut more: Vec<Ask>) -> Vec<Ask> {
        more.retain(|&(n, _)| match n {
            Name::Join(j) => self.p.joins[j.0 as usize].width == 1,
            Name::Value(v) => {
                self.asked[v.0 as usize].set(true);
                self.p.ty(v).width == 1
            }
        });
        more
    }

    /// What `v` being so says of its operands.
    fn means(&self, v: Value, how: How) -> Vec<Ask> {
        let d = self.p.def(v);
        let yes = d.ty.scalar == Scalar::Bool && how.allows(1);
        let bit = |v, on: bool| (Name::Value(v), How::Is(u32::from(on)));
        let [a, b, ..] = d.args;
        self.asks(match d.op {
            Op::Join(j) => vec![(Name::Join(j), how)],
            Op::BoolNot => vec![bit(a, !yes)],
            Op::BoolAnd if yes => vec![bit(a, true), bit(b, true)],
            Op::BoolOr if !yes => vec![bit(a, false), bit(b, false)],
            Op::Compare(c @ (Compare::IntEq | Compare::IntNe)) => {
                let same = (c == Compare::IntEq) == yes;
                let of = |x, k| (Name::Value(x), if same { How::Is(k) } else { How::Not(k) });
                match (self.p.constant(a), self.p.constant(b)) {
                    (None, Some(k)) => vec![of(a, k)],
                    (Some(k), None) => vec![of(b, k)],
                    _ => vec![],
                }
            }
            _ => vec![],
        })
    }

    /// What holds in the arm of an `if` taken where `v` is so. A join that was
    /// read for it can hold another thing by now.
    fn arm(&self, v: Value, how: How, out: &mut Vec<Ask>, deep: u8) {
        out.extend(self.asks(vec![(Name::Value(v), how)]));
        if deep > 0 {
            for (n, how) in self.means(v, how) {
                if let Name::Value(v) = n {
                    self.arm(v, how, out, deep - 1);
                }
            }
        }
    }

    fn needs(&self, all: &mut Reads, v: Value, asks: Asks) {
        if self.p.constant(v).is_none() {
            self.lists.borrow_mut().read(all, Name::Value(v), asks);
        }
    }

    /// The line that makes `v`, in front of what `live` says.
    fn made(&self, v: Value, live: &mut Reads) {
        let d = self.p.def(v);
        let asks = live.remove(&Name::Value(v));
        if self.asked[v.0 as usize].get() {
            self.lists.borrow_mut().change_all(live, Name::Value(v), |how| Some(self.means(v, how)));
        }
        let asks = match asks {
            // Memory may be read before a test that guards it, and what this
            // lane does not need of an operation on many another one can need.
            _ if !d.op.pure() || d.op.lanes().is_some() => Asks::NONE,
            Some(asks) => asks,
            None => return,
        };
        match d.op {
            Op::Join(j) => self.lists.borrow_mut().read(live, Name::Join(j), asks),
            Op::Select => {
                self.needs(live, d.args[0], asks);
                for (n, on) in [(1, 1), (2, 0)] {
                    let more = self.asks(vec![(Name::Value(d.args[0]), How::Is(on))]);
                    let asks = self.lists.borrow_mut().with(asks, &more);
                    if let Some(asks) = asks {
                        self.needs(live, d.args[n], asks);
                    }
                }
            }
            _ => self.p.each_arg(v, |a| self.needs(live, a, asks)),
        }
    }

    /// `v` is put in `j`: what was asked of the join is asked of the value.
    fn set(&self, j: Join, v: Value, live: &mut Reads) {
        let asks = live.remove(&Name::Join(j));
        let to = |how: How| match self.p.constant(v) {
            Some(bits) => how.allows(bits).then(Vec::new),
            None => Some(self.asks(vec![(Name::Value(v), how)])),
        };
        let mut lists = self.lists.borrow_mut();
        lists.change_all(live, Name::Join(j), to);
        let asks = asks.and_then(|a| lists.change(a, Name::Join(j), &to));
        drop(lists);
        if let Some(asks) = asks {
            self.needs(live, v, asks);
        }
    }

    /// The joins of `live`.
    fn joins(&self, live: &Reads) -> Set {
        let mut out = vec![0; self.p.joins.len().div_ceil(64)];
        for n in live.keys() {
            if let Name::Join(j) = n {
                put(&mut out, j.0 as usize, true);
            }
        }
        out
    }

    /// What is read from the start of `b` on, from what is read behind it.
    fn body(&mut self, b: Body, mut live: Reads) -> Reads {
        self.live.after[b.0 as usize] = self.joins(&live);
        for &s in self.p.body(b).iter().rev() {
            match s {
                Stmt::Let(v) | Stmt::Do(v) => self.made(v, &mut live),
                Stmt::Set(j, v) => self.set(j, v, &mut live),
                Stmt::If { when, then, other } => {
                    let mut arm = |b, live, on| {
                        let mut from = self.body(b, live);
                        let mut more = vec![];
                        self.arm(when, How::Is(on), &mut more, DEEP);
                        self.lists.borrow_mut().with_all(&mut from, &more);
                        from
                    };
                    let mut before = arm(then, live.clone(), 1);
                    let from = arm(other, live, 0);
                    self.lists.borrow_mut().merge(&mut before, &from);
                    self.needs(&mut before, when, Asks::NONE);
                    live = before;
                }
                Stmt::Loop { name, body } => {
                    let mut start = Reads::default();
                    loop {
                        self.open.push((name, live.clone(), start.clone()));
                        let mut before = self.body(body, start.clone());
                        self.open.pop();
                        self.lists.borrow_mut().merge(&mut before, &start);
                        if before == start {
                            break;
                        }
                        start = before;
                    }
                    self.live.after[body.0 as usize] = self.joins(&live);
                    live = start;
                }
                Stmt::Break(l) | Stmt::Continue(l) => {
                    let o = self.open.iter().rev().find(|o| o.0 == l).expect("checked: inside the loop it names");
                    live.clone_from(if matches!(s, Stmt::Break(_)) { &o.1 } else { &o.2 });
                }
                Stmt::Return => live.clear(),
                // The lines behind a kill go on, for the neighbours.
                Stmt::Kill => {}
            }
        }
        self.live.start[b.0 as usize] = self.joins(&live);
        live
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::Build;
    use crate::clean::{Input, Ty};

    /// A counter is read at the start of each turn, not behind the loop; what a
    /// kill stands in front of is read all the same.
    #[test]
    fn a_join_is_read_until_it_is_set_again() {
        let mut b = Build::new([8, 8, 1]);
        let (most, zero, one) = (b.input(Input::GroupIndex, Ty::U32), b.u32(0), b.u32(1));
        let (count, last) = (b.join(zero), b.join(zero));
        b.turns(|b, l| {
            let now = b.read(count);
            let next = b.make(Op::IntAdd, Ty::U32, &[now, one]);
            b.line(Stmt::Set(count, next));
            let more = b.less(next, most);
            b.choose(more, |_| {}, |b| {
                b.line(Stmt::Set(last, now));
                b.line(Stmt::Kill);
                b.line(Stmt::Break(l));
            });
        });
        b.read(last);
        let p = b.finish();
        let l = live(&p);
        let of = |s: &Set| [count, last].map(|j| has(s, j.0 as usize));
        let body = p.body(p.main).iter().find_map(|s| if let Stmt::Loop { body, .. } = s { Some(*body) } else { None }).unwrap();
        assert_eq!(of(&l.start[p.main.0 as usize]), [false, false]);
        assert_eq!(of(&l.start[body.0 as usize]), [true, false]);
        assert_eq!(of(&l.after[body.0 as usize]), [false, true]);
    }

    /// Whether a join set in one arm is read at the start of the program, that
    /// is where the arm is not taken. `f` gets the join, the flag that says it
    /// was set, and the values to write.
    fn kept(f: impl FnOnce(&mut Build, Join, Join)) -> bool {
        let mut b = Build::new([8, 8, 1]);
        let (thread, zero, one, nine) = (b.input(Input::GroupIndex, Ty::U32), b.u32(0), b.u32(1), b.u32(9));
        b.p.joins.extend([Ty::U32, Ty::U32]);
        let (found, flag) = (Join(0), Join(1));
        b.line(Stmt::Set(flag, zero));
        let small = b.less(thread, nine);
        b.choose(small, |b| {
            b.line(Stmt::Set(found, thread));
            b.line(Stmt::Set(flag, one));
        }, |_| {});
        f(&mut b, found, flag);
        let p = b.finish();
        has(&live(&p).start[p.main.0 as usize], found.0 as usize)
    }

    fn when(b: &mut Build, flag: Join, is: Compare, k: u32, then: impl FnOnce(&mut Build)) {
        let (now, k) = (b.read(flag), b.u32(k));
        let on = b.make(Op::Compare(is), Ty::BOOL, &[now, k]);
        b.choose(on, then, |_| {});
    }

    #[test]
    fn what_a_flag_denies_is_not_read() {
        assert!(!kept(|b, found, flag| when(b, flag, Compare::IntEq, 1, |b| { b.read(found); })));
        assert!(!kept(|b, found, flag| when(b, flag, Compare::IntNe, 0, |b| { b.read(found); })));
        // Both have to hold: the one that says so is enough.
        assert!(!kept(|b, found, flag| {
            let (now, one, nine) = (b.read(flag), b.u32(1), b.u32(9));
            let set = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[now, one]);
            let few = b.less(nine, now);
            let both = b.make(Op::BoolAnd, Ty::BOOL, &[few, set]);
            b.choose(both, |b| { b.read(found); }, |_| {});
        }));
    }

    #[test]
    fn what_no_flag_denies_is_read() {
        assert!(kept(|b, found, _| { b.read(found); }));
        // The other way round, and a flag that says nothing.
        assert!(kept(|b, found, flag| when(b, flag, Compare::IntEq, 0, |b| { b.read(found); })));
        assert!(kept(|b, found, flag| when(b, flag, Compare::IntNe, 7, |b| { b.read(found); })));
        // The flag is set again in between: it is another one.
        assert!(kept(|b, found, flag| {
            let one = b.u32(1);
            b.line(Stmt::Set(flag, one));
            when(b, flag, Compare::IntEq, 1, |b| { b.read(found); });
        }));
        // Either is enough to come there.
        assert!(kept(|b, found, flag| {
            let (now, one, nine) = (b.read(flag), b.u32(1), b.u32(9));
            let set = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[now, one]);
            let few = b.less(now, nine);
            let any = b.make(Op::BoolOr, Ty::BOOL, &[few, set]);
            b.choose(any, |b| { b.read(found); }, |_| {});
        }));
        // Read in front of the test: another lane may ask for it.
        assert!(kept(|b, found, flag| {
            let x = b.read(found);
            let first = b.make(Op::FirstLane, Ty::U32, &[x]);
            when(b, flag, Compare::IntEq, 1, |b| b.line(Stmt::Set(flag, first)));
        }));
    }
}
