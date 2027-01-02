//! What the branches and the loops around a line say of its whole numbers.
//!
//! A neighbour of a cell is read behind the author's own question whether there
//! is one: `if (x != 0) old = cells[i - 1]`. [`of`](super::of) knows the
//! operations alone; here the questions count too, and what they say of the
//! numbers they are made of.
//!
//! What a place ([`Join`]) holds counts too: the number that was put there, or
//! in a loop what every way to the next turn brings ([`Walk::turns`]), and
//! behind it what the ways out bring. It is the title's own end that counts,
//! never the limit `turns` gives a loop.
//!
//! A rule for every later pass: a group access that is inside by a branch alone
//! is never moved out of that branch.

use super::made::{self, Ask, Ends};
use super::number::{LEAST, ROUND, Range, Span, full, near};
use super::top;
use crate::clean::{Address, Body, Clean, Compare, Input, Join, Loop, Op, Stmt, Value, each_line};
use crate::hash::Map;
use crate::uses::sets;

/// How many operations are looked at for one answer.
const LOOKS: u32 = 64;

/// How far a question is followed back to what it was made of.
const BACK: u32 = 6;

/// How many ends are tried for the counters of one loop.
const ENDS: usize = 32;

/// The least limit the lowering of loops puts into a bound that is read at run
/// time. Only a bound below it is the title's own.
pub(crate) const OURS: u32 = 255;

/// The computed part of an address.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Computed {
    pub span: Span,
    /// It is a multiple of this one, and did not go round 2^32 to become it.
    pub step: u32,
}

/// The computed part of the address of each line that reads or writes group
/// memory, by the value of the line.
pub(crate) fn group_addresses(p: &Clean) -> Map<Value, Computed> {
    if p.group_bytes == 0 {
        return Map::default();
    }
    let mut walk = Walk::new(p);
    walk.lines(p.main);
    walk.found
}

/// What each value of the program is wherever it is read, by its number: of a
/// place, what the branches and the loops in front bring there.
pub(crate) fn everywhere(p: &Clean) -> Vec<Range> {
    let mut walk = Walk::new(p);
    walk.lines(p.main);
    walk.made.into_iter().map(|(range, _)| range).collect()
}

/// The questions about whole numbers with one answer wherever they stand, and
/// the minima and maxima that give the same side each time.
pub(crate) fn decided(p: &Clean) -> Map<Value, Same> {
    let mut walk = Walk { same: Some(Map::default()), ..Walk::new(p) };
    walk.lines(p.main);
    let mut same = walk.same.take().unwrap_or_default();
    let sets = sets(p);
    same.retain(|&v, s| match *s {
        // What goes round 2^32 and comes out small is held low all the same: a
        // card may add up an address with more bits than the program has.
        Same::Side(side) => p.def(v).op != Op::UnsignedMin || !p.def(v).args.contains(&side) || !limit(p, v) || walk.never_round(side, &sets),
        Same::Answer(_) => true,
    });
    same
}

/// Whether `v` is a least of something and a number no smaller than the limits
/// the lowering puts into a loop and before an address.
pub(crate) fn limit(p: &Clean, v: Value) -> bool {
    let d = p.def(v);
    matches!(d.op, Op::UnsignedMin | Op::SignedMin) && d.args[..2].iter().any(|&k| p.constant(k).is_some_and(|k| k >= OURS))
}

/// What is said of the whole numbers of a program, for who runs it to see
/// whether it holds.
#[derive(Debug)]
pub struct Claims {
    /// By line: the numbers it reads or makes that not every run may give it.
    said: Vec<Vec<(Value, Range)>>,
}

impl Claims {
    pub fn new(p: &Clean) -> Self {
        let mut walk = Walk { read_as: Some(Map::default()), ..Walk::new(p) };
        walk.lines(p.main);
        let mut said = vec![Vec::new(); p.values.len()];
        for (n, &(made, _)) in walk.made.iter().enumerate().filter(|(_, m)| m.0 != Range::ANY) {
            said[n].push((Value(n as u32), made));
        }
        for (&(line, v), &range) in walk.read_as.iter().flatten() {
            // Where it says no more than the line that made it, that one is asked.
            if range != Range::ANY && range != walk.made[v.0 as usize].0 && p.constant(v).is_none() {
                said[line.0 as usize].push((v, range));
            }
        }
        Claims { said }
    }

    /// A number the line of `v` read or made that is not in its range, as `now`
    /// tells them.
    pub fn broken<E>(&self, v: Value, mut now: impl FnMut(Value) -> Result<u32, E>) -> Result<Option<(Value, u32)>, E> {
        for &(of, range) in &self.said[v.0 as usize] {
            let x = now(of)?;
            if !range.holds(x) {
                return Ok(Some((of, x)));
            }
        }
        Ok(None)
    }
}

/// What a line gives whenever it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Same {
    Side(Value),
    Answer(bool),
}

/// What a place holds at a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Holds {
    Value(Value),
    Within(Range),
}

/// Something a question said, and the number of the one before it that is about
/// the same value.
struct Fact {
    of: Value,
    is: Range,
    before: u32,
}

/// The places whose first range is said of the head of each turn of a loop, and
/// what the ways to the next turn bring.
struct Tried {
    of: Loop,
    next: Vec<(Join, Option<Range>)>,
}

/// The lines of a loop, those of the loops inside it too.
#[derive(Default)]
struct Inside {
    sets: Vec<(Join, Value)>,
    made: Map<Value, ()>,
}

impl Inside {
    fn steps(&self, walk: &Walk, j: Join) -> impl Iterator<Item = Option<i64>> {
        self.sets.iter().filter(move |s| s.0 == j).map(move |s| walk.beyond(s.1, j, self))
    }

    /// The longest step of a counter.
    fn step(&self, walk: &Walk, j: Join) -> Option<i64> {
        self.steps(walk, j).flatten().max_by_key(|k| k.abs())
    }

    /// The low bits of `first` that no step has: every turn keeps them, wrap
    /// and all.
    fn kept(&self, walk: &Walk, j: Join, first: Range) -> Range {
        let zeros = self.steps(walk, j).map(|k| k.map_or(0, i64::trailing_zeros)).min().unwrap_or(0).min(31);
        let same = (!first.may() | first.must()).trailing_ones().min(zeros);
        let mask = (1 << same) - 1;
        Range::bits(!first.must() & mask, first.must() & mask)
    }
}

pub(super) struct Walk<'a> {
    pub(super) p: &'a Clean,
    /// What holds at this line, the innermost question last.
    known: Vec<Fact>,
    /// The number of the last one about each value, counted from 1.
    last: Vec<u32>,
    /// The first value of each input: what is asked of one is asked of all.
    inputs: Map<Input, Value>,
    /// What each value was found to be at its own line, and there is no more to
    /// say while the questions are the same.
    made: Vec<(Range, u32)>,
    /// A number for the questions that hold now, never given twice.
    asked: u32,
    /// What each place holds at this line.
    now: Vec<Holds>,
    /// Old states of the places, for their memory ([`Walk::as_now`]).
    spare: Vec<Vec<Holds>>,
    /// What the places held where they were read.
    pub(super) read: Map<Value, Holds>,
    /// While an end is tried nothing else is asked of the loops inside.
    tried: Option<Tried>,
    /// The loops round this line, and what the ways out bring.
    leaves: Vec<(Loop, Vec<(Join, Option<Range>)>)>,
    /// How many operations may still be looked at.
    looks: u32,
    /// Who asks takes the whole sum the value is a part of apart by itself.
    in_sum: bool,
    found: Map<Value, Computed>,
    /// The lines with one answer, if they are asked for.
    same: Option<Map<Value, Same>>,
    /// The sums and products that may go round 2^32, asked with `same`.
    round: Vec<bool>,
    /// What each line finds its operands to be, if that is asked for.
    read_as: Option<Map<(Value, Value), Range>>,
}

impl<'a> Walk<'a> {
    pub(super) fn new(p: &'a Clean) -> Self {
        let mut inputs = Map::default();
        for (n, d) in p.values.iter().enumerate() {
            if let Op::Input(input) = d.op {
                inputs.entry(input).or_insert(Value(n as u32));
            }
        }
        Walk {
            p,
            known: Vec::new(),
            last: vec![0; p.values.len()],
            inputs,
            made: p.values.iter().map(|d| (made::any(d.ty), u32::MAX)).collect(),
            asked: 0,
            now: p.joins.iter().map(|&ty| Holds::Within(made::any(ty))).collect(),
            read: Map::default(),
            tried: None,
            leaves: Vec::new(),
            looks: 0,
            in_sum: false,
            found: Map::default(),
            same: None,
            round: vec![false; p.values.len()],
            read_as: None,
            spare: Vec::new(),
        }
    }

    /// What the places hold now, to come back to: each arm and each turn asks for
    /// it, so the memory is used again.
    fn as_now(&mut self) -> Vec<Holds> {
        let mut copy = self.spare.pop().unwrap_or_default();
        copy.clone_from(&self.now);
        copy
    }

    /// The places hold this from here on; what they held.
    fn hold(&mut self, now: Vec<Holds>) -> Vec<Holds> {
        std::mem::replace(&mut self.now, now)
    }

    /// Whether control comes to the end of `b`. What was learned there still
    /// holds: who calls it takes that back.
    fn lines(&mut self, b: Body) -> bool {
        let p = self.p;
        for &s in p.body(b) {
            match s {
                Stmt::Let(v) | Stmt::Do(v) => self.line(v),
                Stmt::Set(j, v) => self.now[j.0 as usize] = Holds::Value(v),
                Stmt::If { when, then, other } => {
                    let before = self.as_now();
                    let first = self.arm(when, true, then, &before);
                    let after = self.as_now();
                    self.now.copy_from_slice(&before);
                    let second = self.arm(when, false, other, &before);
                    self.spare.push(before);
                    match (first, second) {
                        (true, true) => {
                            for (n, &a) in after.iter().enumerate() {
                                if self.now[n] != a {
                                    let (a, b) = (self.within(a), self.within(self.now[n]));
                                    self.now[n] = Holds::Within(a.or_else(b));
                                }
                            }
                        }
                        // Who comes past an arm that leaves went the other way.
                        (true, false) => {
                            self.now.copy_from_slice(&after);
                            self.ask(when, true);
                        }
                        (false, true) => self.ask(when, false),
                        (false, false) => {
                            self.spare.push(after);
                            return false;
                        }
                    }
                    self.spare.push(after);
                }
                Stmt::Loop { name, body } => self.turns(name, body),
                Stmt::Continue(l) => {
                    self.again(l);
                    return false;
                }
                Stmt::Break(l) => {
                    self.leave(l);
                    return false;
                }
                Stmt::Return => return false,
                // The lane goes on, for its neighbours in the quad.
                Stmt::Kill => {}
            }
        }
        true
    }

    fn line(&mut self, v: Value) {
        let p = self.p;
        let op = p.def(v).op;
        if let Op::Join(j) = op {
            let holds = &mut self.now[j.0 as usize];
            self.read.insert(v, *holds);
            // The next read gives the same number.
            if let Holds::Within(_) = holds {
                *holds = Holds::Value(v);
            }
        }
        if p.ty(v).scalar.is_int() {
            // What was found for the last turn is no longer true.
            self.made[v.0 as usize] = (made::any(p.ty(v)), u32::MAX);
            self.made[v.0 as usize] = (self.range(v), self.asked);
        }
        if self.read_as.is_some() && self.tried.is_none() {
            let mut operands = Vec::new();
            p.each_arg(v, |a| operands.push(a));
            for a in operands.into_iter().filter(|&a| p.ty(a).scalar.is_int() && p.ty(a).width == 1) {
                let range = self.range(a);
                self.read_as.as_mut().expect("asked above").insert((v, a), range);
            }
        }
        match op {
            Op::Access(a) => {
                if let (None, Address::Bytes(at)) = (p.access(a).on, p.access(a).at)
                    && let Some(value) = at.value
                {
                    let computed = Computed { span: self.range(value).span(), step: self.step(value) };
                    self.found.insert(v, computed);
                }
            }
            _ if self.same.is_some() && self.tried.is_none() => {
                self.round[v.0 as usize] = self.goes_round(v);
                let same = self.same_as(v);
                let all = self.same.as_mut().expect("asked above");
                match same {
                    Some(same) => _ = all.insert(v, same),
                    None => _ = all.remove(&v),
                }
            }
            _ => {}
        }
    }

    /// The lines of an arm. What it puts somewhere is told with what holds in
    /// it.
    fn arm(&mut self, when: Value, holds: bool, arm: Body, before: &[Holds]) -> bool {
        let outside = self.known.len();
        self.ask(when, holds);
        let ends = self.lines(arm);
        for (n, before) in before.iter().enumerate().filter(|_| ends) {
            if self.now[n] != *before {
                self.now[n] = Holds::Within(self.within(self.now[n]));
            }
        }
        self.forget(outside);
        ends
    }

    /// A loop: what holds at the head of every turn of the places it changes,
    /// and behind it.
    fn turns(&mut self, name: Loop, body: Body) {
        let mut inside = Inside::default();
        each_line(self.p, body, &mut |s| match s {
            Stmt::Set(j, v) => inside.sets.push((j, v)),
            Stmt::Let(v) => _ = inside.made.insert(v, ()),
            _ => {}
        });
        let mut changed: Vec<Join> = inside.sets.iter().map(|s| s.0).collect();
        changed.sort_unstable();
        changed.dedup();
        let mut open: Vec<(Join, Range)> = changed.iter().map(|&j| (j, self.held(j))).collect();
        for &(j, first) in &open {
            let any = made::any(self.p.joins[j.0 as usize]);
            self.now[j.0 as usize] = Holds::Within(any.meet(inside.kept(self, j, first)));
        }
        let mut behind = self.as_now();
        if self.tried.is_none() {
            self.handed_round(&inside, &mut open);
            self.brought(name, body, &inside, &mut open);
            let was = open.len();
            open.retain(|&(j, first)| {
                let before = self.now[j.0 as usize];
                let range = self.counter(name, body, &inside, j, first);
                self.now[j.0 as usize] = range.map_or(before, Holds::Within);
                range.is_none()
            });
            if open.len() != was {
                self.brought(name, body, &inside, &mut open);
            }
        }
        self.leaves.push((name, changed.into_iter().map(|j| (j, None)).collect()));
        self.turn(name, body);
        for (j, out) in self.leaves.pop().map_or(Vec::new(), |l| l.1) {
            if let Some(out) = out {
                behind[j.0 as usize] = Holds::Within(out);
            }
        }
        // What the last lines asked does not hold for a lane that left.
        let inside = self.hold(behind);
        self.spare.push(inside);
    }

    fn turn(&mut self, name: Loop, body: Body) {
        let outside = self.known.len();
        if self.lines(body) {
            self.again(name);
        }
        self.forget(outside);
    }

    /// A way to the next turn of `l`.
    fn again(&mut self, l: Loop) {
        let Some(mut tried) = self.tried.take() else { return };
        for (j, next) in tried.next.iter_mut().filter(|_| tried.of == l) {
            let range = self.held(*j);
            *next = Some(next.map_or(range, |next| next.or_else(range)));
        }
        self.tried = Some(tried);
    }

    /// A way out of `l`.
    fn leave(&mut self, l: Loop) {
        let Some(at) = self.leaves.iter().rposition(|of| of.0 == l) else { return };
        let mut places = std::mem::take(&mut self.leaves[at].1);
        for (j, out) in &mut places {
            let range = self.held(*j);
            *out = Some(out.map_or(range, |out| out.or_else(range)));
        }
        self.leaves[at].1 = places;
    }

    /// What the ways to the next turn bring to each of `places`, from a turn
    /// that begins with what is said of them now.
    fn next(&mut self, name: Loop, body: Body, places: impl Iterator<Item = Join>) -> Vec<(Join, Option<Range>)> {
        let now = self.as_now();
        self.tried = Some(Tried { of: name, next: places.map(|j| (j, None)).collect() });
        self.turn(name, body);
        let after = self.hold(now);
        self.spare.push(after);
        self.tried.take().map_or(Vec::new(), |t| t.next)
    }

    /// Takes the places out of `open` that only pass numbers round, as the two
    /// halves of a buffer that change their parts each turn: every line that
    /// sets one gives it a constant, or what another such place held.
    fn handed_round(&mut self, inside: &Inside, open: &mut Vec<(Join, Range)>) {
        let from = |j: Join| inside.sets.iter().filter(move |s| s.0 == j).map(|s| (self.p.def(s.1).op, s.1));
        let mut found = Vec::new();
        for &(j, _) in open.iter() {
            let (mut round, mut range) = (vec![j], None);
            let mut n = 0;
            while let Some(&of) = round.get(n) {
                n += 1;
                let mut take = |more: Range| range = Some(range.map_or(more, |range: Range| range.or_else(more)));
                match open.iter().find(|o| o.0 == of) {
                    Some(&(_, first)) => take(first),
                    None => take(Range::ANY),
                }
                for (op, v) in from(of) {
                    match op {
                        Op::Join(k) if inside.made.contains_key(&v) => {
                            if !round.contains(&k) {
                                round.push(k);
                            }
                        }
                        Op::Constant(k) => take(Range::exact(k)),
                        _ => take(Range::ANY),
                    }
                }
            }
            if let Some(range) = range.filter(|range| !range.full()) {
                found.push((j, range));
            }
        }
        for &(j, range) in &found {
            self.now[j.0 as usize] = Holds::Within(range);
        }
        open.retain(|o| found.iter().all(|f| f.0 != o.0));
    }

    /// Takes the places out of `open` that are given a number in some span
    /// whatever they held before. Twice: one may be made of another.
    fn brought(&mut self, name: Loop, body: Body, inside: &Inside, open: &mut Vec<(Join, Range)>) {
        for _ in 0..2 {
            let next = self.next(name, body, open.iter().map(|o| o.0));
            let mut next = next.into_iter();
            let was = open.len();
            open.retain(|&(j, first)| {
                let kept = inside.kept(self, j, first);
                let next = next.next().and_then(|n| n.1).map_or(first, |next| first.or_else(next.meet(kept)));
                if !next.full() {
                    self.now[j.0 as usize] = Holds::Within(next.meet(kept));
                }
                // Of a counter that is no answer yet: it goes one way only.
                let ((low, high), (first_low, first_high)) = (near(first.span(), next.span()), first.span());
                let wide = high - low >= ROUND / 2 - 1 || low < first_low && high > first_high;
                next.full() || wide && inside.step(self, j).is_some()
            });
            if open.len() == was || open.is_empty() {
                return;
            }
        }
    }

    /// The same for a counter that leaves where it equals its end. The numbers
    /// the loop compares it with say where that may be; one is right if a turn
    /// that begins with no more brings no more to the next, on every way there.
    fn counter(&mut self, name: Loop, body: Body, inside: &Inside, j: Join, first: Range) -> Option<Range> {
        let step = inside.step(self, j)?;
        if first.full() {
            return None;
        }
        let kept = inside.kept(self, j, first);
        let first_span = first.span();
        let mut ends = Vec::new();
        for &v in inside.made.keys() {
            let d = self.p.def(v);
            let Op::Compare(how) = d.op else { continue };
            for (at, end) in [(d.args[0], d.args[1]), (d.args[1], d.args[0])] {
                let known = || self.p.constant(end).or_else(|| Some(top(self.p, end)).filter(|&top| top < OURS));
                if let (false, Some(more), Some(end)) = (how.on_floats(), self.beyond(at, j, inside), known()) {
                    let end = i64::from(end as i32) - more;
                    ends.extend([end, end + step]);
                }
            }
        }
        let far = |end: i64| if step > 0 { end - first_span.1 } else { first_span.0 - end };
        ends.retain(|&end| far(end) >= 0);
        ends.sort_unstable_by_key(|&end| (far(end), end));
        ends.dedup();
        ends.truncate(ENDS);
        for end in ends {
            let span = (first_span.0.min(end), first_span.1.max(end));
            if full(span) {
                continue;
            }
            self.now[j.0 as usize] = Holds::Within(Range::new(span.0, span.1).meet(kept));
            let next = self.next(name, body, std::iter::once(j)).pop().and_then(|n| n.1);
            let next = next.map_or(first, |next| next.meet(kept));
            let brought = near(span, next.span());
            if brought.0 >= span.0 && brought.1 <= span.1 {
                return Some(first.or_else(next));
            }
        }
        None
    }

    /// `k` where `v` is `j + k`, by what the loop itself read of `j`.
    fn beyond(&self, v: Value, j: Join, inside: &Inside) -> Option<i64> {
        let (mut v, mut more) = (v, 0u32);
        for _ in 0..LOOKS {
            let d = self.p.def(v);
            let known = |n: usize| self.p.constant(d.args[n]);
            match d.op {
                Op::Join(of) => return (of == j && inside.made.contains_key(&v)).then_some(i64::from(more as i32)),
                Op::IntAdd if let Some(k) = known(1) => (v, more) = (d.args[0], more.wrapping_add(k)),
                Op::IntAdd if let Some(k) = known(0) => (v, more) = (d.args[1], more.wrapping_add(k)),
                Op::IntSub if let Some(k) = known(1) => (v, more) = (d.args[0], more.wrapping_sub(k)),
                _ => return None,
            }
        }
        None
    }

    /// The value that was read, where `v` reads it from a place, and the first
    /// one of an input.
    pub(super) fn origin(&self, mut v: Value) -> Value {
        while let Some(&Holds::Value(of)) = self.read.get(&v) {
            v = of;
        }
        if let Op::Input(input) = self.p.def(v).op { self.inputs.get(&input).copied().unwrap_or(v) } else { v }
    }

    fn held(&mut self, j: Join) -> Range {
        self.within(self.now[j.0 as usize])
    }

    fn within(&mut self, holds: Holds) -> Range {
        match holds {
            Holds::Value(v) => self.range(v),
            Holds::Within(range) => range,
        }
    }

    /// Takes in that `when` is `holds`.
    fn ask(&mut self, when: Value, holds: bool) {
        self.looks = LOOKS;
        self.learn(when, holds);
    }

    /// Takes back all but the first `count` things that were learned.
    fn forget(&mut self, count: usize) {
        while self.known.len() > count {
            let fact = self.known.pop().expect("one more than none");
            self.last[fact.of.0 as usize] = fact.before;
            self.asked += 1;
        }
    }

    /// What the questions say of `v`.
    pub(super) fn told(&self, v: Value) -> Range {
        let (mut range, mut at) = (Range::ANY, self.last[v.0 as usize]);
        while let Some(fact) = at.checked_sub(1).map(|n| &self.known[n as usize]) {
            range = range.meet(fact.is);
            at = fact.before;
        }
        range
    }

    /// The same of an input.
    pub(super) fn told_of(&self, input: Input) -> Range {
        self.inputs.get(&input).map_or(Range::ANY, |&v| self.told(v))
    }

    fn learn(&mut self, when: Value, holds: bool) {
        let Some(looks) = self.looks.checked_sub(1) else { return };
        self.looks = looks;
        let d = self.p.def(self.origin(when));
        let [a, b, ..] = d.args;
        match d.op {
            Op::BoolNot => self.learn(a, !holds),
            Op::BoolAnd if holds => [a, b].into_iter().for_each(|c| self.learn(c, true)),
            Op::BoolOr if !holds => [a, b].into_iter().for_each(|c| self.learn(c, false)),
            Op::Compare(how) if !how.on_floats() && self.p.ty(a).scalar.bits() == 32 && self.p.ty(a).width == 1 => {
                let (of_a, of_b) = (self.bound(a), self.bound(b));
                match (how, holds) {
                    (Compare::IntEq, true) | (Compare::IntNe, false) => {
                        self.know(a, of_b, BACK);
                        self.know(b, of_a, BACK);
                    }
                    (Compare::IntEq, false) | (Compare::IntNe, true) => {
                        self.know(a, of_a.but(of_b), BACK);
                        self.know(b, of_b.but(of_a), BACK);
                    }
                    (Compare::UnsignedLt, _) => self.less([a, b], [of_a, of_b], holds, 0),
                    (Compare::UnsignedLe, _) => self.less([b, a], [of_b, of_a], !holds, 0),
                    (Compare::SignedLt, _) => self.less([a, b], [of_a, of_b], holds, LEAST),
                    (Compare::SignedLe, _) => self.less([b, a], [of_b, of_a], !holds, LEAST),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// The range of a side of a question, but nothing of a bound that may hold a
    /// limit of ours: that is no end of the title's.
    fn bound(&mut self, v: Value) -> Range {
        if limit(self.p, self.origin(v)) { Range::ANY } else { self.whole(v) }
    }

    /// `a < b`, or that it is not, of numbers that begin at `least`.
    fn less(&mut self, [a, b]: [Value; 2], [of_a, of_b]: [Range; 2], holds: bool, least: i64) {
        let ends = |of: Range| {
            let ((low, high), (least_one, most_one)) = (of.unsigned(), of.signed());
            if least == 0 { (i64::from(low), i64::from(high)) } else { (i64::from(least_one), i64::from(most_one)) }
        };
        let (of_a, of_b) = (ends(of_a), ends(of_b));
        let most = least + ROUND - 1;
        let (is_a, is_b) = if holds {
            ((least, (of_b.1 - 1).max(least)), ((of_a.0 + 1).min(most), most))
        } else {
            ((of_b.0, most), (least, of_a.1))
        };
        self.know(a, Range::new(is_a.0, is_a.1), BACK);
        self.know(b, Range::new(is_b.0, is_b.1), BACK);
    }

    /// Takes in that `v` is in `range`, and what that says of the numbers it is
    /// made of.
    fn know(&mut self, v: Value, range: Range, back: u32) {
        let v = self.origin(v);
        let d = *self.p.def(v);
        if range.full() || matches!(d.op, Op::Constant(_)) {
            return;
        }
        self.asked += 1;
        self.known.push(Fact { of: v, is: range, before: self.last[v.0 as usize] });
        self.last[v.0 as usize] = self.known.len() as u32;
        let Some(back) = back.checked_sub(1).filter(|_| d.ty.scalar.bits() == 32 && d.ty.width == 1) else { return };
        let known = |n: usize| if d.args[n] == Value::NONE { None } else { self.p.constant(d.args[n]).map(Range::exact) };
        let any = u32::MAX;
        match (d.op, known(0), known(1)) {
            (Op::IntAdd, None, Some(k)) => self.know(d.args[0], range.minus(k), back),
            (Op::IntAdd, Some(k), None) => self.know(d.args[1], range.minus(k), back),
            (Op::IntSub, None, Some(k)) => self.know(d.args[0], range.plus(k), back),
            (Op::IntSub, Some(k), None) => self.know(d.args[1], k.minus(range), back),
            (Op::And, None, Some(k)) | (Op::And, Some(k), None) => {
                let mask = k.must();
                let of = d.args[usize::from(known(0).is_some())];
                self.know(of, Range::bits(!range.may() & mask, range.must() & mask), back);
            }
            (Op::Or, ..) if range.is() == Some(0) => {
                self.know(d.args[0], range, back);
                self.know(d.args[1], range, back);
            }
            (Op::ShiftRight, None, Some(k)) => {
                let by = k.must() & 31;
                let (low, high) = range.unsigned();
                if high <= any >> by {
                    let above = (i64::from(high) << by) + (1 << by) - 1;
                    self.know(d.args[0], Range::new(i64::from(low) << by, above), back);
                }
            }
            // Of one that does not go round.
            (Op::ShiftLeft | Op::IntMul, None, Some(k)) => {
                let times = if d.op == Op::ShiftLeft { 1 << (k.must() & 31) } else { k.must() };
                let most = self.whole(d.args[0]).unsigned().1;
                if times != 0 && most.checked_mul(times).is_some() {
                    let (low, high) = range.unsigned();
                    let (low, high) = (low.div_ceil(times), high / times);
                    if low <= high {
                        self.know(d.args[0], Range::new(low.into(), high.into()), back);
                    }
                }
            }
            _ => {}
        }
    }

    /// What `v` gives at this line, if its operands leave no choice.
    fn same_as(&mut self, v: Value) -> Option<Same> {
        use Compare::{IntEq, IntNe, SignedLe, SignedLt, UnsignedLe, UnsignedLt};
        let d = self.p.def(v);
        let [a, b, ..] = d.args;
        let signed = match d.op {
            Op::Compare(IntEq | IntNe | UnsignedLt | UnsignedLe) | Op::UnsignedMin | Op::UnsignedMax => false,
            Op::Compare(SignedLt | SignedLe) | Op::SignedMin | Op::SignedMax => true,
            _ => return None,
        };
        if self.p.ty(a).width != 1 || self.p.ty(a).scalar.bits() != 32 {
            return None;
        }
        let ranges = [a, b].map(|v| self.range(v));
        let ends = |of: Range| {
            let ((low, high), (least, most)) = (of.unsigned(), of.signed());
            if signed { (i64::from(least), i64::from(most)) } else { (i64::from(low), i64::from(high)) }
        };
        let [x, y] = ranges.map(ends);
        let side = |first: bool| {
            (x.1 <= y.0)
                .then_some(first)
                .or((y.1 <= x.0).then_some(!first))
                .map(|a_is| Same::Side(if a_is { a } else { b }))
        };
        let answer = match d.op {
            Op::UnsignedMin | Op::SignedMin => return side(true),
            Op::UnsignedMax | Op::SignedMax => return side(false),
            Op::Compare(UnsignedLt | SignedLt) => (x.1 < y.0).then_some(true).or((x.0 >= y.1).then_some(false)),
            Op::Compare(UnsignedLe | SignedLe) => (x.1 <= y.0).then_some(true).or((x.0 > y.1).then_some(false)),
            Op::Compare(how) => {
                let bits = ranges[0].must() & !ranges[1].may() | ranges[1].must() & !ranges[0].may();
                let (apart, one) = (x.1 < y.0 || y.1 < x.0 || bits != 0, x.0 == x.1 && x == y);
                (apart || one).then_some(one == (how == IntEq))
            }
            _ => None,
        };
        answer.map(Same::Answer)
    }

    /// Whether a run may make a sum or a product `v` that 32 bits do not hold.
    fn goes_round(&mut self, v: Value) -> bool {
        let d = self.p.def(v);
        if !matches!(d.op, Op::IntAdd | Op::IntSub | Op::IntMul | Op::ShiftLeft) {
            return false;
        }
        if d.ty.width != 1 {
            return true;
        }
        let ((least, a), (_, b)) = (self.range(d.args[0]).unsigned(), self.range(d.args[1]).unsigned());
        match d.op {
            Op::IntAdd => a.checked_add(b).is_none(),
            Op::IntSub => least < b && self.rest_of(d.args[0], d.args[1]).is_none(),
            Op::IntMul => a.checked_mul(b).is_none(),
            _ => u64::from(a) << b.min(31) > u32::MAX.into(),
        }
    }

    /// Whether `v` is made without a sum or a product that goes round, whichever
    /// way it came.
    fn never_round(&self, v: Value, sets: &[Vec<Value>]) -> bool {
        let (mut open, mut seen) = (vec![v], Map::default());
        while let Some(v) = open.pop() {
            if seen.insert(v, ()).is_some() {
                continue;
            }
            if self.round[v.0 as usize] {
                return false;
            }
            let d = self.p.def(v);
            match d.op {
                Op::Join(j) => open.extend(&sets[j.0 as usize]),
                Op::Select => open.extend(&d.args[1..3]),
                Op::IntAdd | Op::IntSub | Op::IntMul | Op::ShiftLeft | Op::UnsignedMin | Op::UnsignedMax => open.extend(&d.args[..2]),
                Op::FirstLane => open.push(d.args[0]),
                _ => {}
            }
        }
        true
    }

    /// What `v` may be at this line.
    pub(super) fn range(&mut self, v: Value) -> Range {
        self.looks = LOOKS;
        self.in_sum = false;
        self.whole(v)
    }

    fn operation(&mut self, v: Value) -> Range {
        let d = *self.p.def(v);
        let outer = self.in_sum;
        let sum = matches!(d.op, Op::IntAdd | Op::IntSub);
        self.in_sum = sum || outer && matches!(d.op, Op::IntMul | Op::ShiftLeft);
        let mut range = match d.op {
            Op::Join(_) => match self.read.get(&v) {
                Some(&Holds::Within(range)) => range,
                _ => Range::ANY,
            },
            Op::Input(Input::GroupIndex) => self.group_index(),
            // Each side counts where it is taken.
            Op::Select if d.ty.width == 1 => {
                let count = self.known.len();
                let [a, b] = [(1, true), (2, false)].map(|(n, holds)| {
                    self.learn(d.args[0], holds);
                    let range = self.whole(d.args[n]);
                    self.forget(count);
                    range
                });
                a.or_else(b)
            }
            _ => made::made(self, v),
        };
        self.in_sum = false;
        if d.op == Op::IntSub && let Some(by) = self.rest_of(d.args[0], d.args[1]) {
            range = range.meet(Range::up_to(by - 1));
        }
        if sum && !outer {
            range = range.meet(self.sum(v));
        }
        self.in_sum = outer;
        range
    }
}

impl<'a> Ask<'a> for Walk<'a> {
    fn program(&self) -> &'a Clean {
        self.p
    }

    fn whole(&mut self, v: Value) -> Range {
        let v = self.origin(v);
        let d = self.p.def(v);
        if let Op::Constant(k) = d.op {
            return Range::exact(k);
        }
        if d.ty.width != 1 || !d.ty.scalar.is_int() {
            return made::any(d.ty);
        }
        let (made, asked) = self.made[v.0 as usize];
        let known = made.meet(self.told(v));
        let Some(looks) = self.looks.checked_sub(1).filter(|_| asked != self.asked) else { return known };
        self.looks = looks;
        known.meet(self.operation(v))
    }

    fn real(&mut self, v: Value) -> Option<Ends> {
        self.looks = self.looks.checked_sub(1)?;
        let v = self.origin(v);
        made::real(self, v)
    }
}

#[cfg(test)]
#[path = "../range_tests.rs"]
mod tests;
