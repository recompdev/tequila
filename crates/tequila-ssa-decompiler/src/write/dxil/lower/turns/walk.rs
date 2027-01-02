//! One turn of a loop, walked line by line.
//!
//! What a place ([`Join`]) holds is told against what it held when the turn
//! began; on the ways to the next turn that says what each turn does to it.
//!
//! The walk can take one compare as answered. Where no way then leads to the
//! next turn, that answer ends the loop, through whatever the program puts
//! between the two: arms, other loops, a flag that is asked later. And as a way
//! that does not ask the compare would still be open, every turn that goes on
//! has asked it and got the other answer.
//!
//! The idea is that of an exit count for each exit, the least of which holds:
//! ScalarEvolution of LLVM, <https://llvm.org/doxygen/classllvm_1_1ScalarEvolution.html>
//! and `nir_loop_analyze.c` of Mesa,
//! <https://gitlab.freedesktop.org/mesa/mesa/-/blob/main/src/compiler/nir/nir_loop_analyze.c>.
//!
//! A turn is walked for each question and each answer, and the lines of a loop
//! inside it several times each time. So a way carries only what a line still
//! reads ([`super::room`]), and walks use one memory.

use super::room::Room;
use crate::clean::{Body, Class, Clean, Compare, Join, Loop, Op, Scalar, Stage, Stmt, Value, What, each_line};
use crate::write::dxil::lower::opposites::opposite;
use std::cell::{Cell, RefCell};

/// What a value or a place holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Held {
    /// These bits; of a condition, 0 or 1.
    Known(u32),
    /// What place `of` held when the turn began, and `least` to `most` more. Not
    /// `exact`: a number that goes the same way as that one. `first`: what it held
    /// in the first lane that runs the line.
    Moved { of: Join, least: i64, most: i64, exact: bool, first: bool },
    /// What place `of` held when the turn began, without its lowest bit; where
    /// it held 0, that or, if it `sets` one, the highest bit alone.
    Fewer { of: Join, sets: bool },
    /// What place `of` held when the turn began, shifted `by` one bit or more,
    /// always the same way.
    Halved { of: Join, by: Op },
    /// A word this turn read, or a field of one.
    Read(Value),
    Unknown,
}

/// As far as a count can go: what a loop inside this one adds in many turns.
const FAR: i64 = 1 << 40;

impl Held {
    pub fn or(self, other: Held) -> Held {
        match (self, other) {
            (Held::Moved { of, least, most, exact, first }, Held::Moved { of: o, least: l, most: m, exact: e, first: f }) if of == o => {
                Held::Moved { of, least: least.min(l), most: most.max(m), exact: exact && e, first: first || f }
            }
            (a, b) if a == b => a,
            _ => Held::Unknown,
        }
    }

    /// `self` at the head of a loop whose turns bring `again` back: all that any
    /// number of them can bring.
    fn grown(self, again: Held) -> Held {
        match (self, self.or(again)) {
            (Held::Moved { least, most, .. }, Held::Moved { of, least: l, most: m, exact, first }) => Held::Moved {
                of,
                least: if l < least { -FAR } else { least },
                most: if m > most { FAR } else { most },
                exact,
                first,
            },
            (_, both) => both,
        }
    }

    fn plus(self, by: i64, exactly: bool) -> Held {
        let add = |x: i64| if x.abs() >= FAR { x } else { x + by };
        match self {
            Held::Moved { of, least, most, exact, first } => {
                Held::Moved { of, least: add(least), most: add(most), exact: exact && exactly, first }
            }
            _ => Held::Unknown,
        }
    }

    /// The answer, of a condition.
    fn answer(self) -> Option<bool> {
        match self {
            Held::Known(bits) => Some(bits != 0),
            _ => None,
        }
    }
}

pub(super) const NO: u32 = u32::MAX;

/// One loop, and what of it the ways out hang on.
pub(super) struct Turn<'a> {
    pub p: &'a Clean,
    pub name: Loop,
    pub body: Body,
    /// The values made in the body.
    here: Vec<bool>,
    /// The joins the loop sets.
    set: Vec<bool>,
    /// The values and joins the ways out hang on, by number.
    values: Vec<u32>,
    joins: Vec<u32>,
    kept: Vec<Join>,
    /// How many values that are.
    count: usize,
    /// The bodies with nothing in them that matters here.
    idle: Vec<bool>,
    /// What a way keeps while it is walked.
    room: Room,
    /// The answers of [`Turn::steady`] so far.
    steady: Vec<Cell<Option<bool>>>,
    /// The memory of the walks: each uses what the last one left.
    spare: RefCell<Spare>,
    /// The questions the ways out hang on that a turn asks once at most, the
    /// nearest to a way out first.
    pub asked: Vec<Value>,
    /// The questions among them to all lanes at once.
    pub any: Vec<Value>,
    /// All ways through a turn.
    pub all: Ways,
}

/// Which questions stood on each way to the next turn, a bit for each one.
pub(super) struct Stood(Vec<u64>);

impl Stood {
    /// Whether a way to the next turn comes by none of these questions, given
    /// by their numbers. Then no answer to them ends the loop: a walk with them
    /// answered knows no more on that way than one without, so it goes the same
    /// way.
    pub fn goes_round(&self, questions: &[usize]) -> bool {
        let these = questions.iter().fold(0, |all, n| all | 1u64 << n);
        self.0.iter().any(|stood| stood & these == 0)
    }
}

/// What the ways through one turn bring.
#[derive(Default)]
pub(super) struct Ways {
    /// What each value held, on any way.
    held: Vec<Held>,
    /// What the ways to the next turn bring; `None`: there is no such way.
    pub next: Option<Vec<Held>>,
    /// Some way out behind the answered compare is no break of this loop.
    pub elsewhere: bool,
    /// Whether some way comes to the line of each value.
    ran: Vec<bool>,
}

/// One way through the turn, up to a line: where [`Spare::held`] has what the
/// places and the values hold on it.
#[derive(Clone, Copy)]
struct Way {
    at: usize,
    /// The questions that stand on this way: the answered ones, or those of
    /// [`Turn::stood`], a bit for each.
    asked: u64,
}

/// The memory of a walk: the ways that are over make room for new ones.
#[derive(Default)]
struct Spare {
    held: Vec<Held>,
    free: Vec<usize>,
    lists: Vec<Vec<Way>>,
}

/// How many ways are kept apart.
const APART: usize = 8;

impl<'a> Turn<'a> {
    pub fn of(p: &'a Clean, name: Loop, body: Body) -> Self {
        let mut t = Turn {
            p,
            name,
            body,
            here: vec![false; p.values.len()],
            set: vec![false; p.joins.len()],
            values: vec![NO; p.values.len()],
            joins: vec![NO; p.joins.len()],
            kept: Vec::new(),
            count: 0,
            idle: vec![false; p.bodies.len()],
            room: Room::default(),
            steady: vec![Cell::new(None); p.values.len()],
            spare: RefCell::default(),
            asked: Vec::new(),
            any: Vec::new(),
            all: Ways::default(),
        };
        each_line(p, body, &mut |s| match s {
            Stmt::Let(v) | Stmt::Do(v) => t.here[v.0 as usize] = true,
            Stmt::Set(j, _) => t.set[j.0 as usize] = true,
            _ => {}
        });
        t.keep();
        t.is_idle(body);
        t.room = Room::of(p, body, &t.values, &t.joins, t.kept.len(), &t.idle);
        t.ask(body);
        let values = &t.values;
        t.asked.sort_unstable_by_key(|v| values[v.0 as usize]);
        t.all = t.ways(&[]);
        t
    }

    /// Numbers what the ways out hang on.
    fn keep(&mut self) {
        let p = self.p;
        // Each join with the values it is set to, and what asks for that.
        let mut sets: Vec<(Join, Value)> = Vec::new();
        let mut open = Vec::new();
        self.guards(self.body, &mut Vec::new(), &mut sets, &mut open);
        sets.sort_unstable_by_key(|s| s.0.0);
        // The nearest to a way out first.
        let mut at = 0;
        while let Some(&v) = open.get(at) {
            at += 1;
            let at = v.0 as usize;
            if !self.here[at] || self.values[at] != NO {
                continue;
            }
            self.values[at] = self.count as u32;
            self.count += 1;
            p.each_arg(v, |a| open.push(a));
            if let Op::Join(j) = p.def(v).op
                && self.set[j.0 as usize]
                && self.joins[j.0 as usize] == NO
            {
                self.joins[j.0 as usize] = self.kept.len() as u32;
                self.kept.push(j);
                let from = sets.partition_point(|s| s.0.0 < j.0);
                open.extend(sets[from..].iter().take_while(|s| s.0 == j).map(|s| s.1));
            }
        }
    }

    /// The conditions round the ways out of `b`, and with each set join its
    /// value and the conditions round it.
    fn guards(&self, b: Body, round: &mut Vec<Value>, sets: &mut Vec<(Join, Value)>, open: &mut Vec<Value>) {
        for &line in self.p.body(b) {
            match line {
                Stmt::Set(j, v) => {
                    sets.push((j, v));
                    sets.extend(round.iter().map(|&when| (j, when)));
                }
                Stmt::Break(_) | Stmt::Continue(_) | Stmt::Return => open.extend(&*round),
                Stmt::If { when, then, other } => {
                    round.push(when);
                    self.guards(then, round, sets, open);
                    self.guards(other, round, sets, open);
                    round.pop();
                }
                Stmt::Loop { body, .. } => self.guards(body, round, sets, open),
                _ => {}
            }
        }
    }

    fn is_idle(&mut self, b: Body) -> bool {
        let p = self.p;
        let mut idle = true;
        for &line in p.body(b) {
            idle &= match line {
                Stmt::Let(v) => self.values[v.0 as usize] == NO,
                Stmt::Do(_) | Stmt::Kill => true,
                Stmt::Set(j, _) => self.joins[j.0 as usize] == NO,
                Stmt::If { then, other, .. } => self.is_idle(then) & self.is_idle(other),
                Stmt::Loop { body, .. } => self.is_idle(body),
                Stmt::Break(_) | Stmt::Continue(_) | Stmt::Return => false,
            };
        }
        self.idle[b.0 as usize] = idle;
        idle
    }

    /// Finds [`Turn::asked`]: not in a loop inside this one, which asks often.
    fn ask(&mut self, b: Body) {
        let p = self.p;
        for &line in p.body(b) {
            match line {
                Stmt::Let(v) if self.values[v.0 as usize] != NO && matches!(p.def(v).op, Op::Compare(_) | Op::Proceed(_)) => {
                    self.asked.push(v);
                }
                Stmt::Let(v) if self.values[v.0 as usize] != NO && p.def(v).op == Op::AnyLane => self.any.push(v),
                Stmt::If { then, other, .. } => {
                    self.ask(then);
                    self.ask(other);
                }
                _ => {}
            }
        }
    }

    /// The ways through a turn with these compares answered so.
    pub fn ways(&self, answers: &[(Value, bool)]) -> Ways {
        self.walked(&self.start(), answers, false)
    }

    /// The same for a turn that begins with what `before` brings it.
    pub fn after(&self, before: &Ways, answers: &[(Value, bool)]) -> Option<Ways> {
        Some(self.walked(before.next.as_ref()?, answers, false))
    }

    /// The ways out, where no way leads to the next turn with these compares
    /// answered so. What the values held is not kept.
    pub fn ended_by(&self, answers: &[(Value, bool)]) -> Option<Ways> {
        let ways = self.walked(&self.start(), answers, true);
        ways.next.is_none().then_some(ways)
    }

    /// Which of `questions`, 64 at most, stand on the ways to the next turn.
    pub fn stood(&self, questions: &[Value]) -> Stood {
        let mut marks = vec![0; self.count];
        each_line(self.p, self.body, &mut |s| {
            if let Stmt::Let(v) = s
                && let Some(n) = self.number(v)
            {
                let same = |&(_, &q): &(usize, &Value)| v == q || twin(self.p, v, q).is_some();
                marks[n] = questions.iter().enumerate().filter(same).fold(0, |all, (bit, _)| all | 1u64 << bit);
            }
        });
        let mut w = Walk { marks: &marks, ..self.walk(&[], false) };
        w.whole(&self.start());
        let mut stood = std::mem::take(&mut w.stood);
        self.spare.replace(w.spare);
        stood.sort_unstable();
        stood.dedup();
        Stood(stood)
    }

    fn start(&self) -> Vec<Held> {
        self.kept.iter().map(|&j| self.began(j)).collect()
    }

    fn walk<'t>(&'t self, answers: &'t [(Value, bool)], first: bool) -> Walk<'t> {
        let held = if first { Vec::new() } else { vec![None; self.count] };
        let spare = self.spare.take();
        Walk { t: self, answers, marks: &[], first, inner: Vec::new(), held, ways: Ways::default(), stood: Vec::new(), spare }
    }

    fn walked(&self, joins: &[Held], answers: &[(Value, bool)], first: bool) -> Ways {
        let mut w = self.walk(answers, first);
        w.whole(joins);
        self.spare.replace(w.spare);
        let ran = w.held.iter().map(Option::is_some).collect();
        let held = w.held.iter().map(|h| h.unwrap_or(Held::Unknown)).collect();
        Ways { held, ran, ..w.ways }
    }

    /// [`Turn::fixed`] for a value beside a count.
    pub fn steady(&self, v: Value) -> bool {
        let known = &self.steady[v.0 as usize];
        known.get().unwrap_or_else(|| {
            let is = self.fixed(v, 6);
            known.set(Some(is));
            is
        })
    }

    fn began(&self, of: Join) -> Held {
        let ty = self.p.joins[of.0 as usize];
        if ty.width == 1 {
            Held::Moved { of, least: 0, most: 0, exact: true, first: false }
        } else {
            Held::Unknown
        }
    }

    pub fn made_here(&self, v: Value) -> bool {
        self.here[v.0 as usize]
    }

    pub fn sets(&self, j: Join) -> bool {
        self.set[j.0 as usize]
    }
}

impl Ways {
    /// What a turn brings the next one in `j`.
    pub fn next(&self, t: &Turn, j: Join) -> Option<Held> {
        let next = self.next.as_ref()?;
        Some(match t.joins[j.0 as usize] {
            NO if t.sets(j) => Held::Unknown,
            NO => t.began(j),
            n => next[n as usize],
        })
    }

    pub fn runs(&self, t: &Turn, v: Value) -> bool {
        t.number(v).is_some_and(|n| self.ran[n])
    }

    pub fn view<'t>(&'t self, t: &'t Turn<'t>) -> View<'t> {
        View { t, at: &t.values, values: &self.held }
    }
}

struct Walk<'t> {
    t: &'t Turn<'t>,
    answers: &'t [(Value, bool)],
    /// The questions each value is, for [`Turn::stood`]; else empty.
    marks: &'t [u64],
    /// Stop at the first way to the next turn: whether there is one is all that
    /// is asked.
    first: bool,
    /// The loops inside this one round the line: what leaves each and what
    /// begins it again.
    inner: Vec<(Loop, Vec<Way>, Vec<Way>)>,
    held: Vec<Option<Held>>,
    ways: Ways,
    /// [`Way::asked`] of the ways to the next turn, with `marks`.
    stood: Vec<u64>,
    spare: Spare,
}

impl Walk<'_> {
    /// The whole turn, from what the places hold at its beginning.
    fn whole(&mut self, joins: &[Held]) {
        // The size of a way is another in each loop.
        self.spare.held.clear();
        self.spare.free.clear();
        let at = self.room();
        self.spare.held[at..at + joins.len()].copy_from_slice(joins);
        let mut ways = self.list();
        ways.push(Way { at, asked: 0 });
        self.body(self.t.body, &mut ways);
        self.again(&mut ways);
        self.spare.lists.push(ways);
    }

    /// Room for one way.
    fn room(&mut self) -> usize {
        self.spare.free.pop().unwrap_or_else(|| {
            let at = self.spare.held.len();
            self.spare.held.resize(at + self.t.room.size, Held::Unknown);
            at
        })
    }

    fn list(&mut self) -> Vec<Way> {
        self.spare.lists.pop().unwrap_or_default()
    }

    fn copy(&mut self, way: Way) -> Way {
        let at = self.room();
        self.spare.held.copy_within(way.at..way.at + self.t.room.size, at);
        Way { at, ..way }
    }

    /// These ways are over.
    fn over(&mut self, ways: &mut Vec<Way>) {
        self.spare.free.extend(ways.drain(..).map(|w| w.at));
    }

    /// `a` or `b`, in the place of `a`.
    fn or(&mut self, a: &mut Way, b: Way) {
        for n in 0..self.t.room.size {
            let other = self.spare.held[b.at + n];
            let held = &mut self.spare.held[a.at + n];
            if *held != other {
                *held = held.or(other);
            }
        }
        a.asked |= b.asked;
        self.spare.free.push(b.at);
    }

    /// Ways that meet. Those with a flag that tells them apart stay so, for the
    /// line that asks it: what else they left behind goes with the flag.
    fn meet(&mut self, ways: &mut Vec<Way>) {
        let mut met = 0;
        for n in 0..ways.len() {
            let way = ways[n];
            let full = met == APART;
            match (0..met).rev().find(|&m| full || !self.apart(ways[m], way)) {
                Some(m) => self.or(&mut ways[m], way),
                None => {
                    ways[met] = way;
                    met += 1;
                }
            }
        }
        ways.truncate(met);
    }

    fn apart(&self, a: Way, b: Way) -> bool {
        let joins = |w: Way| &self.spare.held[w.at..w.at + self.t.kept.len()];
        let differ = |(x, y): (&Held, &Held)| matches!((x, y), (Held::Known(_), _) | (_, Held::Known(_))) && x != y;
        joins(a).iter().zip(joins(b)).any(differ)
    }

    fn one(&mut self, ways: &mut Vec<Way>) -> Option<Way> {
        let mut ways = ways.drain(..);
        let mut all = ways.next()?;
        ways.for_each(|w| self.or(&mut all, w));
        Some(all)
    }

    /// These ways lead to the next turn.
    fn again(&mut self, ways: &mut Vec<Way>) {
        for w in &*ways {
            let joins = &self.spare.held[w.at..w.at + self.t.kept.len()];
            match &mut self.ways.next {
                _ if self.first => self.ways.next = Some(Vec::new()),
                Some(next) => next.iter_mut().zip(joins).for_each(|(a, &b)| *a = a.or(b)),
                none => *none = Some(joins.to_vec()),
            }
            if !self.marks.is_empty() && !self.stood.contains(&w.asked) {
                self.stood.push(w.asked);
            }
        }
        self.over(ways);
    }

    /// Walks `b` on each of the ways to it, and leaves those that come to its
    /// end.
    fn body(&mut self, b: Body, ways: &mut Vec<Way>) {
        let p = self.t.p;
        for &line in p.body(b) {
            if ways.is_empty() || self.first && self.ways.next.is_some() {
                break;
            }
            match line {
                Stmt::Let(v) => {
                    if let Some(n) = self.t.number(v) {
                        let at = self.t.room.at[v.0 as usize];
                        for w in &mut *ways {
                            let held = self.made(v, n, w);
                            if at != NO {
                                self.spare.held[w.at + at as usize] = held;
                            }
                            if !self.first {
                                self.held[n] = Some(self.held[n].map_or(held, |a| a.or(held)));
                            }
                        }
                    }
                }
                // The lane goes on after a kill, for its neighbours in the quad.
                Stmt::Do(_) | Stmt::Kill => {}
                Stmt::Set(j, v) => {
                    let n = self.t.joins[j.0 as usize];
                    if n != NO {
                        for w in &*ways {
                            self.spare.held[w.at + n as usize] = self.view(*w).what(v);
                        }
                    }
                }
                Stmt::If { when, then, other } => {
                    if self.t.idle[then.0 as usize] && self.t.idle[other.0 as usize] {
                        continue;
                    }
                    let (mut yes, mut no) = (self.list(), self.list());
                    for w in ways.drain(..) {
                        match self.view(w).what(when).answer() {
                            Some(true) => yes.push(w),
                            Some(false) => no.push(w),
                            None => {
                                yes.push(self.copy(w));
                                no.push(w);
                            }
                        }
                    }
                    // The arm knows what was asked.
                    let at = self.t.room.at[when.0 as usize];
                    if at != NO {
                        yes.iter().for_each(|w| self.spare.held[w.at + at as usize] = Held::Known(1));
                        no.iter().for_each(|w| self.spare.held[w.at + at as usize] = Held::Known(0));
                    }
                    self.body(then, &mut yes);
                    self.body(other, &mut no);
                    ways.append(&mut yes);
                    ways.append(&mut no);
                    self.spare.lists.extend([yes, no]);
                    self.meet(ways);
                }
                Stmt::Loop { name, body } => {
                    if !self.t.idle[body.0 as usize]
                        && let Some(head) = self.one(ways)
                    {
                        self.turns(name, body, head, ways);
                    }
                }
                Stmt::Continue(l) => match self.inner.iter_mut().find(|i| i.0 == l) {
                    Some(i) => i.2.append(ways),
                    None if l == self.t.name => self.again(ways),
                    None => self.elsewhere(ways),
                },
                Stmt::Break(l) => match self.inner.iter_mut().find(|i| i.0 == l) {
                    Some(i) => i.1.append(ways),
                    None if l == self.t.name => self.over(ways),
                    None => self.elsewhere(ways),
                },
                Stmt::Return => self.elsewhere(ways),
            }
        }
        if self.first && self.ways.next.is_some() {
            self.over(ways);
        }
    }

    fn elsewhere(&mut self, ways: &mut Vec<Way>) {
        self.ways.elsewhere |= ways.iter().any(|w| w.asked != 0);
        self.over(ways);
    }

    /// Any number of turns of a loop inside this one, and what leaves it.
    fn turns(&mut self, name: Loop, body: Body, mut head: Way, ways: &mut Vec<Way>) {
        let t = self.t;
        let live = t.room.live.iter().find(|l| l.0 == body).map_or(&[][..], |l| &l.1);
        loop {
            let (left, more) = (self.list(), self.list());
            self.inner.push((name, left, more));
            let mut again = self.list();
            again.push(self.copy(head));
            self.body(body, &mut again);
            let (_, mut left, mut more) = self.inner.pop().expect("the loop put there");
            again.append(&mut more);
            let mut grows = false;
            if let Some(w) = self.one(&mut again) {
                for n in (0..t.kept.len()).chain(live.iter().map(|&n| n as usize)) {
                    let held = self.spare.held[head.at + n];
                    let grown = held.grown(self.spare.held[w.at + n]);
                    grows |= grown != held;
                    self.spare.held[head.at + n] = grown;
                }
                grows |= head.asked | w.asked != head.asked;
                head.asked |= w.asked;
                self.spare.free.push(w.at);
            }
            if grows {
                self.over(&mut left);
            } else {
                ways.append(&mut left);
            }
            self.spare.lists.extend([left, more, again]);
            if !grows {
                self.spare.free.push(head.at);
                return self.meet(ways);
            }
        }
    }

    fn view(&self, w: Way) -> View<'_> {
        View { t: self.t, at: &self.t.room.at, values: &self.spare.held[w.at..w.at + self.t.room.size] }
    }

    /// What value `v`, by number `n`, holds on way `w`.
    fn made(&self, v: Value, n: usize, w: &mut Way) -> Held {
        let p = self.t.p;
        for &(compare, answer) in self.answers {
            if let Some(same) = if v == compare { Some(true) } else { twin(p, v, compare) } {
                w.asked = 1;
                return Held::Known((same == answer).into());
            }
        }
        w.asked |= self.marks.get(n).copied().unwrap_or(0);
        match p.def(v).op {
            Op::Join(j) => match self.t.joins[j.0 as usize] {
                NO if self.t.sets(j) => Held::Unknown,
                NO => self.t.began(j),
                n => self.spare.held[w.at + n as usize],
            },
            _ => self.view(*w).made(v),
        }
    }
}

/// The values of a turn, on one way or on any.
#[derive(Clone, Copy)]
pub(super) struct View<'t> {
    t: &'t Turn<'t>,
    /// Where each value is in `values`.
    at: &'t [u32],
    values: &'t [Held],
}

impl View<'_> {
    pub fn what(&self, v: Value) -> Held {
        match self.t.p.def(v).op {
            Op::Constant(bits) => Held::Known(bits),
            _ => match self.at[v.0 as usize] {
                NO => Held::Unknown,
                n => self.values[n as usize],
            },
        }
    }

    fn made(&self, v: Value) -> Held {
        let p = self.t.p;
        let d = p.def(v);
        if d.ty.width != 1 && !matches!(d.op, Op::Access(_)) {
            return Held::Unknown;
        }
        let word = d.ty.scalar.bits() == 32;
        let of = |n: usize| self.what(d.args[n]);
        let known = |n: usize| match of(n) {
            Held::Known(bits) => Some(bits),
            _ => None,
        };
        let field = |held| if matches!(held, Held::Read(_)) { held } else { Held::Unknown };
        match d.op {
            Op::Access(a) => match p.access(a) {
                a if !matches!(a.what, What::Load { .. }) => Held::Unknown,
                a if a.on.is_some_and(|on| p.resources[on.resource.0 as usize].class != Class::Constants) => Held::Read(v),
                _ => Held::Unknown,
            },
            // A pixel's helper lanes take no part in either.
            Op::FirstLane | Op::AnyLane if matches!(p.stage, Stage::Pixel { .. }) => Held::Unknown,
            Op::FirstLane => match of(0) {
                Held::Moved { of, least, most, exact, .. } => Held::Moved { of, least, most, exact, first: true },
                held @ Held::Known(_) if self.t.is_the_same(d.args[0]) => held,
                _ => Held::Unknown,
            },
            // This lane is one of them.
            Op::AnyLane if of(0) == Held::Known(1) => Held::Known(1),
            Op::AnyLane if self.t.is_the_same(d.args[0]) => of(0),
            Op::BoolNot => of(0).answer().map_or(Held::Unknown, |x| Held::Known((!x).into())),
            // The value that decides alone: false for `and`, true for `or`.
            Op::BoolAnd | Op::BoolOr => {
                let alone = d.op == Op::BoolOr;
                match (of(0).answer(), of(1).answer()) {
                    (Some(x), _) | (_, Some(x)) if x == alone => Held::Known(alone.into()),
                    (Some(_), Some(_)) => Held::Known((!alone).into()),
                    _ => Held::Unknown,
                }
            }
            Op::Select => match of(0).answer() {
                Some(when) => of(if when { 1 } else { 2 }),
                None => of(1).or(of(2)),
            },
            // A value against itself: a loop that is there for its first turn.
            Op::Compare(how) if !how.on_floats() && d.args[0] == d.args[1] => Held::Known(compared(how, 0, 0).into()),
            Op::Compare(how) if !how.on_floats() && p.ty(d.args[0]).scalar.bits() == 32 => match (known(0), known(1)) {
                (Some(a), Some(b)) => Held::Known(compared(how, a, b).into()),
                _ => Held::Unknown,
            },
            Op::IntAdd if word => match (known(0), known(1)) {
                (Some(a), Some(b)) => Held::Known(a.wrapping_add(b)),
                (None, Some(k)) => of(0).plus(i64::from(k as i32), true),
                (Some(k), None) => of(1).plus(i64::from(k as i32), true),
                // A count beside a number that no turn changes goes its way.
                _ if self.t.steady(d.args[1]) => of(0).plus(0, false),
                _ if self.t.steady(d.args[0]) => of(1).plus(0, false),
                _ => Held::Unknown,
            },
            Op::IntSub if word => match (known(0), known(1)) {
                (Some(a), Some(b)) => Held::Known(a.wrapping_sub(b)),
                (None, Some(k)) => of(0).plus(-i64::from(k as i32), true),
                _ if self.t.steady(d.args[1]) => of(0).plus(0, false),
                _ => Held::Unknown,
            },
            Op::UnsignedToFloat | Op::SignedToFloat | Op::FloatToUnsigned | Op::FloatToSigned => of(0).plus(0, false),
            Op::FloatAdd if d.ty.scalar == Scalar::F32 => {
                // The sign of the step is what counts.
                let step = |k: u32| Some(f32::from_bits(k)).filter(|k| *k != 0.0 && k.abs() <= 65536.0).map(|k| if k > 0.0 { 1 } else { -1 });
                match (known(0).and_then(step), known(1).and_then(step)) {
                    (None, Some(by)) => of(0).plus(by, false),
                    (Some(by), None) => of(1).plus(by, false),
                    _ => Held::Unknown,
                }
            }
            // A float may keep a word: only steps of a float are none of its bits.
            Op::Bits if p.ty(d.args[0]).scalar.bits() == d.ty.scalar.bits() => match of(0) {
                Held::Moved { exact: false, .. } => Held::Unknown,
                held => held,
            },
            Op::Bits | Op::Part(_) => field(of(0)),
            Op::And if self.without_lowest(d.args[0], d.args[1]).is_some() || self.without_lowest(d.args[1], d.args[0]).is_some() => {
                let of = self.without_lowest(d.args[0], d.args[1]).or(self.without_lowest(d.args[1], d.args[0]));
                of.map_or(Held::Unknown, |of| Held::Fewer { of, sets: false })
            }
            Op::Xor if let (Some(a), Some(b)) = (known(0), known(1)) => Held::Known(a ^ b),
            Op::Xor => {
                let pairs = [(0, 1), (1, 0)].into_iter();
                let mut of = pairs.filter_map(|(x, bit)| self.began(d.args[x]).filter(|&j| self.lowest(d.args[bit]) == Some(j)));
                of.next().map_or(Held::Unknown, |of| Held::Fewer { of, sets: true })
            }
            Op::ShiftLeft | Op::ShiftRight | Op::ShiftRightSigned if word && known(1).is_some_and(|k| (1..32).contains(&k)) => {
                match of(0) {
                    held @ Held::Halved { by, .. } if by == d.op => held,
                    held => self.began(d.args[0]).map_or(field(held), |of| Held::Halved { of, by: d.op }),
                }
            }
            Op::And if known(0).is_some() => field(of(1)),
            Op::And if known(1).is_some() => field(of(0)),
            Op::UnsignedField if known(1).is_some() && known(2).is_some() => field(of(0)),
            _ => Held::Unknown,
        }
    }

    /// The place that held `v` when the turn began.
    pub fn began(&self, v: Value) -> Option<Join> {
        match self.what(v) {
            Held::Moved { of, least: 0, most: 0, exact: true, first: false } => Some(of),
            _ => None,
        }
    }

    /// The place whose lowest bit alone is set in `v`: `1 << first bit`.
    pub fn lowest(&self, v: Value) -> Option<Join> {
        let p = self.t.p;
        let d = p.def(v);
        let is = |v, k| p.constant(v) == Some(k);
        let mut count = match d.op {
            Op::Bits => return self.lowest(d.args[0]),
            Op::ShiftLeft | Op::BitMask if is(d.args[0], 1) => d.args[1],
            _ => return None,
        };
        // The shift does the same itself.
        let c = p.def(count);
        if c.op == Op::And && (is(c.args[0], 31) || is(c.args[1], 31)) {
            count = c.args[usize::from(is(c.args[0], 31))];
        }
        self.first_bit(count)
    }

    /// The place whose first set bit `v` is.
    pub fn first_bit(&self, v: Value) -> Option<Join> {
        let d = self.t.p.def(v);
        match d.op {
            Op::Bits => self.first_bit(d.args[0]),
            Op::LowestBit => self.began(d.args[0]),
            _ => None,
        }
    }

    /// `x & x - 1`, or `x & ~(1 << first bit of x)`: the place that held `x`.
    fn without_lowest(&self, x: Value, mask: Value) -> Option<Join> {
        let of = self.began(x)?;
        let d = self.t.p.def(mask);
        let less = self.what(mask) == Held::Moved { of, least: -1, most: -1, exact: true, first: false };
        (less || d.op == Op::Not && self.lowest(d.args[0]) == Some(of)).then_some(of)
    }
}

impl Turn<'_> {
    /// Whether `v` is the same in all lanes that run its line.
    fn is_the_same(&self, v: Value) -> bool {
        self.p.constant(v).is_some() || self.p.def(v).uniform
    }

    fn number(&self, v: Value) -> Option<usize> {
        Some(self.values[v.0 as usize]).filter(|&n| n != NO).map(|n| n as usize)
    }
}

/// Whether compare `v` asks what `other` asks, `Some(true)`, or the opposite. A
/// condition may hold both: one of them stood behind a `not`.
pub(super) fn twin(p: &Clean, v: Value, other: Value) -> Option<bool> {
    let (a, b) = (p.def(v), p.def(other));
    let (Op::Compare(how), Op::Compare(of)) = (a.op, b.op) else { return None };
    let [x, y] = [a.args[0], a.args[1]];
    if how == of && b.args[..2] == [x, y] {
        return Some(true);
    }
    let (how, turned) = opposite(how)?;
    (how == of && b.args[..2] == if turned { [y, x] } else { [x, y] }).then_some(false)
}

pub(super) fn compared(how: Compare, a: u32, b: u32) -> bool {
    match how {
        Compare::SignedLt => (a as i32) < b as i32,
        Compare::SignedLe => a as i32 <= b as i32,
        Compare::UnsignedLt => a < b,
        Compare::UnsignedLe => a <= b,
        Compare::IntNe => a != b,
        _ => a == b,
    }
}
