//! How a loop ends by itself.
//!
//! A question ends it if no way through the body leads to the next turn once
//! the question has the answer it gets in the end ([`super::walk`]); that answer
//! comes for sure if the ways that do go on bring the question nearer to it:
//! a count that only grows, a word that only loses bits. Of several such
//! questions the first to be answered holds.

use super::walk::{Held, Stood, Turn, Ways, compared};
use crate::clean::{Address, Body, Clean, Compare, Join, Loop, Op, Stage, Stmt, Value, What, each_line};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ends {
    /// The title's own exit is taken on this turn at the latest, whatever the
    /// memory holds.
    AtMost(u32),
    /// Each turn takes the lowest bit off a word and the last one leaves none:
    /// 32 turns for each word, and it needs no limit. No driver unrolls it.
    Bits(u32),
    /// Each turn at least the first lane leaves that runs it.
    Lanes,
    /// A ray query is asked for its next triangle and has none: a walk through
    /// a finite structure, which needs no limit either.
    Query,
    /// The bound is read at run time: the loop ends, but a garbage bound
    /// allows 2^32 turns.
    Counted,
    /// It follows a list in memory to its end marker. The load of the link,
    /// where the link alone says which word the next turn reads: such a walk
    /// ends or reads no word twice.
    Listed(Option<Value>),
}

impl Ends {
    /// Whether the loop needs no limit of ours.
    pub fn alone(self) -> bool {
        matches!(self, Ends::Bits(_) | Ends::Lanes | Ends::Query)
    }
}

/// The exit of a counted loop, where the limit fits into its bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Fold {
    pub compare: Value,
    pub bound: Value,
    pub counter: Join,
    /// The value tested on turn `t`, from 1, is
    /// `counter before the loop + first + step * (t - 1)`.
    pub first: i64,
    pub step: i64,
    pub meets: Meets,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Meets {
    /// The count leaves where it equals the bound; the step is 1 or -1.
    Equal,
    /// It leaves where it has reached or, `past`, where it has passed the
    /// bound. The value tested on the first turn is this constant.
    Order { start: u32, past: bool, signed: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct End {
    pub ends: Ends,
    pub fold: Option<Fold>,
}

/// The most turns of [`Ends::Lanes`]: as many as a wave has lanes.
pub(super) const LANES: u32 = 128;
/// The most turns of [`Ends::Bits`] for one word: 32, one that finds no bit, and
/// one more for a word that is 0 at the start, where `x ^ 1 << first bit` sets
/// the last.
pub(super) const BITS: u32 = 34;

/// An `if` that every turn comes to which leads to another, and that leaves the
/// loop on one side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Exit {
    /// The body it stands in, the loop's own or an arm in it, and its line.
    pub body: Body,
    pub at: usize,
    pub when: Value,
    /// The condition that leaves.
    pub leaves: bool,
    /// Its last line is a break of this loop: the lane goes on after it.
    pub breaks: bool,
}

/// The largest start, bound and offset of a loop with uneven steps that counts
/// as proven: far below where any 32-bit sum of them could wrap.
const SMALL: i64 = 1 << 24;
/// The most turns that are counted through: the largest limit and the turn that
/// leaves at it.
const COUNTED_THROUGH: u32 = (1 << 16) + 1;
/// How far a start may be from 0 for a bound to hold the limit.
const NEAR: u32 = 1 << 20;
/// How many questions of a loop are looked at.
const ASKED: usize = 64;

impl Turn<'_> {
    /// Whether some way leads to a second turn.
    pub fn repeats(&self) -> bool {
        self.all.next.is_some()
    }

    /// The exits every turn comes to, in order.
    pub fn exits(&self) -> Vec<Exit> {
        let mut found = Vec::new();
        self.exits_of(self.body, &mut found);
        found
    }

    /// Those of `b`; whether every turn that goes on comes to its end.
    fn exits_of(&self, b: Body, found: &mut Vec<Exit>) -> bool {
        for (at, &line) in self.p.body(b).iter().enumerate() {
            if let Stmt::If { when, then, other } = line {
                let arms = [(then, other, true), (other, then, false)];
                if let Some(&(arm, on, leaves)) = arms.iter().find(|a| self.never_returns(a.0)) {
                    let breaks = self.p.body(arm).last() == Some(&Stmt::Break(self.name));
                    found.push(Exit { body: b, at, when, leaves, breaks });
                    // What goes on goes through the other arm.
                    if !self.exits_of(on, found) {
                        return false;
                    }
                    continue;
                }
            }
            if has(self.p, line, |s| s == Stmt::Continue(self.name)) {
                return false;
            }
        }
        true
    }

    /// Whether no way through `b` comes to its end or to the next turn.
    fn never_returns(&self, b: Body) -> bool {
        let again = |s| s == Stmt::Continue(self.name);
        !falls_through(self.p, b) && !self.p.body(b).iter().any(|&s| has(self.p, s, again))
    }

    /// The answer of a compare that finds no bit left in a word each turn takes
    /// one off.
    fn bits(&self, on: &Ways, compare: Value) -> Option<(bool, End)> {
        let d = self.p.def(compare);
        let past = match d.op {
            Op::Compare(Compare::IntEq) => true,
            Op::Compare(Compare::IntNe) => false,
            _ => return None,
        };
        let [a, b, ..] = d.args;
        let held = on.view(self);
        // The word is its lowest bit: the same as none left behind it.
        let alone = |x, bit| held.began(x).filter(|&j| held.lowest(bit) == Some(j));
        let of = match (self.p.constant(a), self.p.constant(b)) {
            (None, None) => alone(a, b).or(alone(b, a))?,
            (Some(_), Some(_)) => return None,
            (at, k) => match (at.or(k)?, if at.is_none() { a } else { b }) {
                (0, word) if let Held::Fewer { of, .. } = held.what(word) => of,
                (0, word) => held.began(word)?,
                (u32::MAX, word) => held.first_bit(word)?,
                _ => return None,
            },
        };
        // A word that is 0 at the start is its lowest bit only once the turn has
        // set the highest one: `x & x - 1` leaves it 0 for ever.
        let last = self.p.constant(a).is_none() && self.p.constant(b).is_none();
        let fewer = matches!(on.next(self, of)?, Held::Fewer { of: same, sets } if same == of && (sets || !last));
        fewer.then_some((past, End { ends: Ends::Bits(BITS), fold: None }))
    }

    /// A word that every turn shifts has nothing of it left after 32: the answer
    /// is `past` for the 0 or, by the sign, the all ones that stay.
    fn halved(&self, on: &Ways, compare: Value, past: bool) -> Option<(bool, End)> {
        let d = self.p.def(compare);
        let Op::Compare(how) = d.op else { return None };
        for (word, other) in [(0, 1), (1, 0)] {
            let Held::Known(other) = on.view(self).what(d.args[other]) else { continue };
            let (of, asked) = match on.view(self).what(d.args[word]) {
                Held::Moved { of, least: 0, most: 0, exact: true, first: false } => (of, None),
                Held::Halved { of, by } => (of, Some(by)),
                _ => continue,
            };
            let Some(Held::Halved { of: same, by }) = on.next(self, of) else { continue };
            let ends = |x: u32| {
                let (a, b) = if word == 0 { (x, other) } else { (other, x) };
                compared(how, a, b) == past
            };
            if same == of && !how.on_floats() && ends(0) && (by != Op::ShiftRightSigned || ends(u32::MAX) && asked.is_none_or(|a| a == by)) {
                return Some((past, End { ends: Ends::AtMost(33), fold: None }));
            }
        }
        None
    }

    /// Whether this lane has what the first one has: that one leaves, as every
    /// lane that goes on was answered no. A pixel's helper lanes may find no
    /// first lane, so the end is proved for the other stages alone.
    fn lanes(&self, compare: Value) -> Option<(bool, End)> {
        let d = self.p.def(compare);
        let past = match d.op {
            Op::Compare(Compare::IntEq) => true,
            Op::Compare(Compare::IntNe) => false,
            _ => return None,
        };
        let [a, b, ..] = d.args;
        // Asked again each turn: a first lane from before the loop leaves once.
        let first = |v: Value, of| self.made_here(v) && self.p.def(v).op == Op::FirstLane && self.p.def(v).args[0] == of;
        let is = (first(a, b) || first(b, a)) && !matches!(self.p.stage, Stage::Pixel { .. });
        is.then_some((past, End { ends: Ends::Lanes, fold: None }))
    }

    /// A query that is asked for its next triangle and has none, unless the
    /// loop itself starts it again.
    fn query(&self, asked: Value) -> Option<(bool, End)> {
        let Op::Proceed(q) = self.p.def(asked).op else { return None };
        let mut again = false;
        each_line(self.p, self.body, &mut |s| {
            if let Stmt::Do(v) = s
                && let Op::Access(a) = self.p.def(v).op
            {
                again |= matches!(self.p.access(a).what, What::Trace(t) if t.query == q);
            }
        });
        (!again).then_some((false, End { ends: Ends::Query, fold: None }))
    }

    /// How the loop ends. `start`: the constant a place holds before the loop.
    pub fn end(&self, start: impl Fn(Join) -> Option<u32>) -> Option<End> {
        if !self.repeats() {
            return Some(End { ends: Ends::AtMost(1), fold: None });
        }
        let mut found: Option<End> = None;
        let asked: Vec<_> = self.asked.iter().copied().filter(|&v| self.may_end(v)).take(ASKED).collect();
        let stood = self.stood(&asked);
        for (n, &compare) in asked.iter().enumerate() {
            if stood.goes_round(&[n]) {
                continue;
            }
            for past in [true, false] {
                let Some(out) = self.ended_by(&[(compare, past)]) else { continue };
                // What the turns bring that go on.
                let on = self.ways(&[(compare, !past)]);
                let found_by = self.lanes(compare)
                    .or_else(|| self.bits(&on, compare))
                    .or_else(|| self.halved(&on, compare, past))
                    .or_else(|| self.query(compare))
                    .or_else(|| self.count(&on, compare, past, &start).map(|c| (past, c.0)))
                    .or_else(|| self.list(&on, compare));
                let Some((_, new)) = found_by.filter(|f| f.0 == past) else { continue };
                let new = End { fold: new.fold.filter(|_| !out.elsewhere), ..new };
                let (ends, fold) = match (found.map(|f| f.ends), new.ends) {
                    (Some(Ends::Bits(a)), Ends::Bits(b)) => (Ends::Bits(a.min(b)), None),
                    (Some(kept @ Ends::Bits(_)), _) | (_, kept @ Ends::Bits(_)) => (kept, None),
                    (Some(Ends::Lanes), _) | (_, Ends::Lanes) => (Ends::Lanes, None),
                    (Some(Ends::Query), _) | (_, Ends::Query) => (Ends::Query, None),
                    (Some(Ends::AtMost(a)), Ends::AtMost(b)) => (Ends::AtMost(a.min(b)), None),
                    (Some(kept @ Ends::AtMost(_)), _) | (_, kept @ Ends::AtMost(_)) => (kept, None),
                    (Some(Ends::Counted), _) | (_, Ends::Counted) => {
                        (Ends::Counted, found.and_then(|f| f.fold).or(new.fold))
                    }
                    (_, listed) => (listed, None),
                };
                found = Some(End { ends, fold });
            }
        }
        let words = || (0..asked.len()).find_map(|empty| self.words(empty, &asked, &stood, &start));
        found.or_else(words).or_else(|| asked.iter().find_map(|&first| self.pending(first)))
    }

    /// The lanes stay together until none has something left to do: each turn the
    /// first of those that ask is done, and a lane that is done neither stands
    /// before the others again nor has something left.
    fn pending(&self, first: Value) -> Option<End> {
        let (yes, end) = self.lanes(first)?;
        let done = self.ways(&[(first, yes)]);
        let later = self.after(&done, &[(first, yes)])?;
        let stays = done.next.iter().flatten().zip(later.next.iter().flatten()).all(|(a, b)| !matches!(a, Held::Known(_)) || a == b);
        let asks = self.p.def(first).args[..2].iter().any(|&v| self.p.def(v).op == Op::FirstLane && later.runs(self, v));
        if asks || !stays {
            return None;
        }
        let ends = |&&any: &&Value| {
            let left = self.p.def(any).args[0];
            let none = |ways: &Ways| ways.view(self).what(left) == Held::Known(0);
            none(&done) && none(&later) && self.ended_by(&[(any, false)]).is_some()
        };
        self.any.iter().find(ends).map(|_| end)
    }

    /// A walk of the bits of several words: a word that is `empty` makes way for
    /// the next one, and a count of the words ends the loop.
    fn words(&self, first: usize, asked: &[Value], stood: &Stood, start: &impl Fn(Join) -> Option<u32>) -> Option<End> {
        let empty = asked[first];
        let past = matches!(self.p.def(empty).op, Op::Compare(Compare::IntEq));
        let bit = self.ways(&[(empty, !past)]);
        self.bits(&bit, empty)?;
        for (n, &compare) in asked.iter().enumerate() {
            if n == first || stood.goes_round(&[first, n]) {
                continue;
            }
            for last in [true, false] {
                if self.ended_by(&[(empty, past), (compare, last)]).is_none() {
                    continue;
                }
                let word = self.ways(&[(empty, past), (compare, !last)]);
                let Some((counted, of)) = self.count(&word, compare, last, start) else { continue };
                // The turns between two words leave the count alone.
                if bit.next(self, of) != Some(Held::Moved { of, least: 0, most: 0, exact: true, first: false }) {
                    continue;
                }
                let ends = match counted.ends {
                    Ends::AtMost(words) => Ends::Bits(words.checked_mul(BITS)?),
                    ends => ends,
                };
                return Some(End { ends, fold: None });
            }
        }
        None
    }

    /// Whether `asked` is a question that the turns may bring to one answer.
    fn may_end(&self, asked: Value) -> bool {
        let d = self.p.def(asked);
        if let Op::Proceed(_) = d.op {
            return true;
        }
        let held = self.all.view(self);
        let moves = |v: Value| match held.what(v) {
            Held::Moved { of, .. } => self.sets(of),
            Held::Fewer { .. } | Held::Halved { .. } | Held::Read(_) => true,
            Held::Known(_) | Held::Unknown => held.first_bit(v).is_some() || self.p.def(v).op == Op::FirstLane,
        };
        d.args[..2].iter().any(|&v| moves(v))
    }

    /// A count that comes to the answer `past` of a compare with a bound, and the
    /// count.
    fn count(&self, on: &Ways, compare: Value, past: bool, start: &impl Fn(Join) -> Option<u32>) -> Option<(End, Join)> {
        let d = self.p.def(compare);
        let Op::Compare(how) = d.op else { return None };
        for operand in [1, 0] {
            let bound = d.args[operand];
            let Held::Moved { of, least, most, exact, first: lane } = on.view(self).what(d.args[1 - operand]) else { continue };
            let known = match on.view(self).what(bound) {
                Held::Known(bits) => Some(bits),
                _ => None,
            };
            if known.is_none() && !self.steady(bound) {
                continue;
            }
            let Held::Moved { of: same, least: low, most: high, exact: steps, first: other } = on.next(self, of)? else {
                continue;
            };
            if same != of || low <= 0 && high >= 0 {
                continue;
            }
            // In the terms of a count that grows: does it leave at the bound,
            // does it leave above it, and which answer it comes to.
            let turned = (operand == 0) != (high < 0);
            let (equal, above, comes) = match how {
                Compare::FloatLt | Compare::SignedLt | Compare::UnsignedLt => (!turned, true, turned),
                Compare::FloatLe | Compare::SignedLe | Compare::UnsignedLe => (turned, true, turned),
                Compare::FloatEq | Compare::IntEq => (true, false, true),
                Compare::FloatNe | Compare::FloatLtGt | Compare::IntNe => (true, false, false),
                Compare::FloatOrdered => return None,
            };
            // The first lane's count is this lane's where all begin at one
            // constant and take the same steps.
            if (lane || other) && (start(of).is_none() || low != high || !steps) {
                continue;
            }
            let whole = self.p.joins[of.0 as usize].scalar.is_int();
            let first = start(of);
            let mut end = End { ends: Ends::Counted, fold: None };
            if exact && steps && !how.on_floats() {
                let even = least == most && low == high;
                if let Some(known) = known {
                    let turns = match first {
                        Some(first) if even => {
                            let answer = |x: u32| {
                                let (a, b) = if operand == 1 { (x, known) } else { (known, x) };
                                compared(how, a, b)
                            };
                            counted_through(first.wrapping_add(least as u32), low as u32, |x| answer(x) == past)
                        }
                        Some(first) if above && low > 0 && comes == past => {
                            uneven(how, first, known, equal, [least, most], [low, high])
                        }
                        _ => None,
                    };
                    let turns = turns.or_else(|| within(how, known, operand == 1, past, [low, high]).filter(|_| least == most));
                    end.ends = turns.map_or(Ends::Counted, Ends::AtMost);
                }
                let open = end.ends == Ends::Counted && (known.is_none() || first.is_none());
                if open && even && whole && !self.made_here(bound) {
                    let meets = if !above {
                        (low.abs() == 1).then_some(Meets::Equal)
                    } else {
                        let signed = matches!(how, Compare::SignedLt | Compare::SignedLe);
                        let start = first.and_then(|f| u32::try_from(i64::from(f as i32) + least).ok());
                        let start = start.filter(|&s| s <= NEAR && low > 0 && low <= 1 << 8);
                        start.map(|start| Meets::Order { start, past: !equal, signed })
                    };
                    end.fold = meets.map(|meets| Fold { compare, bound, counter: of, first: least, step: low, meets });
                }
            }
            if comes != past && !matches!(end.ends, Ends::AtMost(_)) {
                continue;
            }
            return Some((end, of));
        }
        None
    }

    /// The answer of a compare at the end of a list: a word that was read (or a
    /// field of it) against a constant marker, where the address of the read
    /// goes back to a word an earlier turn read.
    fn list(&self, on: &Ways, compare: Value) -> Option<(bool, End)> {
        let d = self.p.def(compare);
        let past = match d.op {
            Op::Compare(Compare::IntEq) => true,
            Op::Compare(Compare::IntNe) => false,
            _ => return None,
        };
        let word = match (self.p.constant(d.args[0]), self.p.constant(d.args[1])) {
            (None, Some(_)) => d.args[0],
            (Some(_), None) => d.args[1],
            _ => return None,
        };
        let held = on.view(self);
        let link = match held.what(word) {
            Held::Read(link) => link,
            // The test stands before the read: it sees what the last turn read.
            Held::Moved { of, .. } => match on.next(self, of)? {
                Held::Read(link) => link,
                _ => return None,
            },
            Held::Known(_) | Held::Fewer { .. } | Held::Halved { .. } | Held::Unknown => return None,
        };
        // Back from the address to the places the turn began with.
        let (mut links, mut alone) = (0, true);
        let mut todo = Vec::new();
        self.p.each_arg(link, |v| todo.push(v));
        let mut seen = Vec::new();
        while let Some(v) = todo.pop() {
            if !self.made_here(v) || seen.contains(&v) {
                continue;
            }
            seen.push(v);
            match self.p.def(v).op {
                Op::Join(j) if !self.sets(j) => {}
                Op::Join(_) => match held.what(v) {
                    Held::Moved { of, .. } => match on.next(self, of)? {
                        Held::Read(from) => {
                            links += 1;
                            alone &= from == link;
                        }
                        Held::Moved { of: same, least: 0, most: 0, exact: true, .. } if same == of => {}
                        _ => alone = false,
                    },
                    _ => alone = false,
                },
                _ => self.p.each_arg(v, |a| todo.push(a)),
            }
        }
        let ends = Ends::Listed((links > 0 && alone).then_some(link));
        (links > 0).then_some((past, End { ends, fold: None }))
    }

    /// Whether every turn computes the same `v`.
    pub fn fixed(&self, v: Value, depth: u32) -> bool {
        if !self.made_here(v) {
            // From before the loop.
            return true;
        }
        let d = self.p.def(v);
        let Some(depth) = depth.checked_sub(1) else { return false };
        let repeats = match d.op {
            Op::Join(j) => return !self.sets(j),
            Op::Access(a) => matches!(self.p.access(a).what, What::Load { .. }) && !matches!(self.p.access(a).at, Address::Whole),
            op => op.pure(),
        };
        let mut all = repeats;
        self.p.each_arg(v, |a| all = all && self.fixed(a, depth));
        all
    }
}

/// Whether `line` or a line inside it is one `f` looks for.
pub(super) fn has(p: &Clean, line: Stmt, f: impl Fn(Stmt) -> bool) -> bool {
    let mut found = f(line);
    match line {
        Stmt::If { then, other, .. } => [then, other].iter().for_each(|&b| each_line(p, b, &mut |s| found |= f(s))),
        Stmt::Loop { body, .. } => each_line(p, body, &mut |s| found |= f(s)),
        _ => {}
    }
    found
}

/// Whether some way leads out of loop `name`: to its end, out of a loop round
/// it or into the next turn of one, or out of the program.
pub(super) fn leaves(p: &Clean, name: Loop, body: Body) -> bool {
    let mut inside = vec![name];
    each_line(p, body, &mut |s| {
        if let Stmt::Loop { name, .. } = s {
            inside.push(name);
        }
    });
    let mut out = false;
    each_line(p, body, &mut |s| {
        out |= match s {
            Stmt::Break(l) => l == name || !inside.contains(&l),
            Stmt::Continue(l) => !inside.contains(&l),
            Stmt::Return => true,
            _ => false,
        }
    });
    out
}

fn falls_through(p: &Clean, b: Body) -> bool {
    match p.body(b).last() {
        Some(Stmt::Break(_) | Stmt::Continue(_) | Stmt::Return) => false,
        Some(&Stmt::If { then, other, .. }) => falls_through(p, then) || falls_through(p, other),
        _ => true,
    }
}

/// The turn on which `leaves` holds first.
fn counted_through(mut x: u32, step: u32, leaves: impl Fn(u32) -> bool) -> Option<u32> {
    for turn in 1..=COUNTED_THROUGH {
        if leaves(x) {
            return Some(turn);
        }
        x = x.wrapping_add(step);
    }
    None
}

/// The same for a count whose turns add from `low` to `high`: the latest.
fn uneven(how: Compare, first: u32, bound: u32, equal: bool, tested: [i64; 2], step: [i64; 2]) -> Option<u32> {
    let signed = matches!(how, Compare::SignedLt | Compare::SignedLe);
    let wide = |x: u32| if signed { i64::from(x as i32) } else { i64::from(x) };
    let (from, bound) = (wide(first) + tested[0], wide(bound));
    let small = |x: i64| (0..=SMALL).contains(&x);
    if !small(wide(first)) || !small(from) || !small(bound) || tested[1] > SMALL || step[1] > 1 << 16 {
        return None;
    }
    let need = if equal { bound } else { bound + 1 };
    let more = (need - from).max(0);
    u32::try_from((more + step[0] - 1) / step[0] + 1).ok().filter(|&n| n <= COUNTED_THROUGH)
}

/// The latest turn that leaves whatever the count begins at: how many values go
/// on, in a row on the circle of all 2^32, and how fast the count is through
/// them. A step past all that leave could stay in for ever.
fn within(how: Compare, bound: u32, count_first: bool, past: bool, step: [i64; 2]) -> Option<u32> {
    let all = 1i64 << 32;
    let place = match how {
        Compare::SignedLt | Compare::SignedLe => i64::from(bound as i32) - i64::from(i32::MIN),
        _ => i64::from(bound),
    };
    // The values for which the compare holds.
    let hold = match how {
        Compare::IntEq => 1,
        Compare::IntNe => all - 1,
        Compare::SignedLt | Compare::UnsignedLt if count_first => place,
        Compare::SignedLe | Compare::UnsignedLe if count_first => place + 1,
        Compare::SignedLt | Compare::UnsignedLt => all - 1 - place,
        Compare::SignedLe | Compare::UnsignedLe => all - place,
        _ => return None,
    };
    let on = if past { all - hold } else { hold };
    let [slow, fast] = if step[0] > 0 { step } else { [-step[1], -step[0]] };
    if fast > all - on {
        return None;
    }
    u32::try_from((on + slow - 1) / slow + 1).ok().filter(|&n| n <= COUNTED_THROUGH)
}
