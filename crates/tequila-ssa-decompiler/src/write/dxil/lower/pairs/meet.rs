// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! A console wave of 64 as two waves of the card that meet where it is in step.
//!
//! Each half runs the program as it stands, with the registers of one lane. Where
//! the console has an answer of all 64 lanes, each half writes its part of it to
//! group memory, the group meets, and each reads the other's ([`Exchange`]).
//! Where a line may see what lanes of the other half stored, or may not see it
//! yet, the group meets in front of that line ([`Order::meetings`]).
//!
//! More meetings of the group than the title has change nothing: they only wait.
//! That every lane comes to each of them is the work of `nvidia::meets`, which
//! has no form for a meeting in a loop that lanes leave one by one. A program
//! with a question in there, or a store the other half may see, stays a pair.

use super::order::Order;
use super::plan::Plan;
use super::{HALF, crosses, lanes, own_answers, saves_work};
use crate::clean::{
    Access, AccessId, Address, Body, Clean, Compare, Def, Input, Offset, Op, Scalar, Stmt, Ty, Value, What, each_line,
};
use crate::write::pc_forms;

/// The most group memory D3D12 gives a group.
const MOST_MEMORY: u32 = 0x8000;
const YES: Ty = Ty::BOOL;
const WORD: Ty = Ty::U32;

/// Makes `p` a program of two waves that meet, and answers what the whole group
/// has the same of; `None`, and `p` as it was, where it has no such form.
pub(super) fn run(p: &mut Clean, group: u32) -> Option<Plan> {
    // A last wave of one half would wait for the answers of none.
    if group > 64 && (1..=HALF).contains(&(group % 64)) {
        return None;
    }
    let mut new = p.clone();
    let title = new.accesses.len();
    let mut plan = Plan::of_meeting(&new, group <= 64, saves_work(&new));
    let own = own_answers(&new, &plan);
    Exchange::new(&mut new, &plan, &own, group).run()?;
    plan.stretch(&new);
    let order = Order::of_meeting(&new, plan, title);
    let meetings = order.meetings()?;
    plan = order.into_plan();
    for (body, at, stores) in meetings {
        // From the last line to the first.
        let mut lines = vec![];
        for op in stores.then_some(Op::DeviceBarrier).into_iter().chain([Op::GroupBarrier { meets: true }]) {
            lines.push(Stmt::Do(new.add(plain(op, WORD, &[]))));
        }
        new.bodies[body.0 as usize].splice(at..at, lines);
    }
    super::ask_half(&mut new, &own);
    plan.stretch(&new);
    *p = new;
    Some(plan)
}

fn plain(op: Op, ty: Ty, args: &[Value]) -> Def {
    let mut all = [Value::NONE; 4];
    all[..args.len()].copy_from_slice(args);
    Def { op, ty, args: all, uniform: false, precise: false, place: u32::MAX }
}

/// An answer that waits for the other half's part.
struct Waits {
    v: Value,
    with: With,
}

/// How the wave's answer is made of what this half knows and what is in group
/// memory. A word of each half stands beside that of the other.
enum With {
    /// `op(own, other)`, which of the two is which does not show.
    Other { op: Op, own: Value, at: u32 },
    /// The lower half's, and what it makes of this one's in the upper half.
    Lower { op: Op, own: Value, at: u32 },
    /// The lower half's where it has a lane here, else this one's: `runs`, `of`.
    First { own: Value, runs: u32, of: u32 },
    /// The word of half `n`.
    Half { n: u32, at: u32 },
    /// The value of a lane by its number: a word of each lane from `of` on, and
    /// the lanes that run here. `None`: only whether that lane does.
    Lane { lane: Value, of: Option<u32>, runs: u32 },
}

struct Exchange<'a> {
    p: &'a mut Clean,
    plan: &'a Plan,
    own: &'a [bool],
    group: u32,
    /// The first byte of group memory that nobody has.
    free: u32,
    lines: Vec<Stmt>,
    waits: Vec<Waits>,
    /// The thread's number in its group, and the byte of its half's words.
    thread: Value,
    mine: Value,
    upper: Value,
}

/// What the lines at hand know of who runs them.
struct Here<'a> {
    /// Every lane of the group comes by.
    all: bool,
    /// Lines for all lanes, in front of the branch this is in. `None`: every
    /// half has a lane here.
    front: Option<&'a mut Vec<Stmt>>,
    /// Round these lines stands a loop.
    turns: bool,
}

impl<'a> Exchange<'a> {
    fn new(p: &'a mut Clean, plan: &'a Plan, own: &'a [bool], group: u32) -> Self {
        let none = Value::NONE;
        Exchange { p, plan, own, group, free: 0, lines: vec![], waits: vec![], thread: none, mine: none, upper: none }
    }

    fn asks(&self, s: Stmt) -> bool {
        matches!(s, Stmt::Let(v) | Stmt::Do(v) if self.own.get(v.0 as usize) == Some(&false) && crosses(self.p.def(v).op))
    }

    fn any_asks(&self, b: Body) -> bool {
        let mut asks = false;
        each_line(self.p, b, &mut |s| asks |= self.asks(s));
        asks
    }

    fn run(mut self) -> Option<()> {
        if !self.any_asks(self.p.main) {
            return Some(());
        }
        if self.p.group_bytes > 0 {
            if self.in_halves_of_words() {
                return None;
            }
            // Past its end the title's memory is none, not our words.
            pc_forms::group_memory(self.p, None);
        }
        self.free = self.p.group_bytes.next_multiple_of(4);
        self.thread = self.p.add(plain(Op::Input(Input::GroupIndex), WORD, &[]));
        let (five, two) = (self.word(5), self.word(2));
        let half = self.make(Op::ShiftRight, WORD, &[self.thread, five]);
        self.mine = self.make(Op::ShiftLeft, WORD, &[half, two]);
        let bit = self.with_word(Op::And, self.thread, HALF);
        let zero = self.word(0);
        self.upper = self.make(Op::Compare(Compare::IntNe), YES, &[bit, zero]);
        let mut first = std::mem::take(&mut self.lines);
        let main = self.p.main;
        // Where lanes end before others, a half may have none left.
        if self.plan.leaves {
            let mut front = vec![];
            self.body(main, Here { all: false, front: Some(&mut front), turns: false })?;
            first.append(&mut front);
        } else {
            self.body(main, Here { all: true, front: None, turns: false })?;
        }
        self.p.bodies[main.0 as usize].splice(0..0, first);
        if self.free > MOST_MEMORY {
            return None;
        }
        self.p.group_bytes = self.free;
        Some(())
    }

    /// Whether the title's group memory is one of halves of words: group memory
    /// is of one kind.
    fn in_halves_of_words(&self) -> bool {
        self.p.values.iter().any(|d| {
            let Op::Access(id) = d.op else { return false };
            let a = self.p.access(id);
            let ty = if let What::Store { data, .. } | What::Atomic { data, .. } = a.what { self.p.ty(data) } else { d.ty };
            a.on.is_none() && ty.scalar.bits() != 32
        })
    }

    fn body(&mut self, b: Body, mut here: Here) -> Option<()> {
        let old = std::mem::take(&mut self.p.bodies[b.0 as usize]);
        let round = std::mem::take(&mut self.lines);
        for s in old {
            let inner: &[Body] = match &s {
                Stmt::If { then, other, .. } => &[*then, *other],
                Stmt::Loop { body, .. } => &[*body],
                _ => &[],
            };
            if matches!(s, Stmt::Let(_) | Stmt::Do(_) | Stmt::Set(..)) && !self.reads_what_waits(s) {
                match s {
                    Stmt::Let(v) | Stmt::Do(v) if self.asks(s) => self.ask(v, &mut here)?,
                    _ => self.lines.push(s),
                }
                continue;
            }
            self.meet();
            if let Stmt::Let(v) | Stmt::Do(v) = s && self.asks(s) {
                self.ask(v, &mut here)?;
                continue;
            }
            if !inner.iter().any(|&b| self.any_asks(b)) {
                self.lines.push(s);
                continue;
            }
            let (step, turns) = match s {
                Stmt::If { when, .. } => (self.plan.one[when.0 as usize], here.turns),
                Stmt::Loop { name, .. } => (!self.plan.wide[name.0 as usize], true),
                _ => (false, here.turns),
            };
            let all = here.all && step;
            if matches!(s, Stmt::Loop { .. }) && !all {
                return None;
            }
            for &b in inner {
                if all {
                    self.body(b, Here { all, front: None, turns })?;
                } else if let Some(front) = here.front.as_deref_mut() {
                    self.body(b, Here { all, front: Some(front), turns })?;
                } else {
                    let mut front = vec![];
                    self.body(b, Here { all, front: Some(&mut front), turns })?;
                    self.lines.append(&mut front);
                }
            }
            self.lines.push(s);
        }
        self.meet();
        self.p.bodies[b.0 as usize] = std::mem::replace(&mut self.lines, round);
        Some(())
    }

    fn reads_what_waits(&self, s: Stmt) -> bool {
        let waits = |v: Value| self.waits.iter().any(|w| w.v == v);
        match s {
            Stmt::Let(v) | Stmt::Do(v) => {
                let mut reads = false;
                self.p.each_arg(v, |a| reads |= waits(a));
                reads
            }
            Stmt::Set(_, v) => waits(v),
            _ => true,
        }
    }

    /// This half's part of the answer `v`, for the other one.
    fn ask(&mut self, v: Value, here: &mut Here) -> Option<()> {
        let d = *self.p.def(v);
        let a = d.args[0];
        let with = match d.op {
            Op::LaneIndex => {
                let last = self.word(63);
                self.p.values[v.0 as usize] = Def { op: Op::And, args: [self.thread, last, Value::NONE, Value::NONE], ..d };
                self.lines.push(Stmt::Let(v));
                return Some(());
            }
            Op::AnyLane => {
                let own = self.make(d.op, YES, &[a]);
                With::Other { op: Op::BoolOr, own, at: self.give(own, 0, here)? }
            }
            Op::CountLanes => {
                let own = self.make(d.op, WORD, &[a]);
                With::Other { op: Op::IntAdd, own, at: self.give(own, 0, here)? }
            }
            Op::Reduce(how) => {
                let own = self.make(d.op, d.ty, &[a]);
                With::Other { op: lanes::fold(how), own, at: self.give(own, lanes::nothing(how, d.ty.scalar), here)? }
            }
            Op::CountBelow => {
                let (own, all) = (self.make(d.op, WORD, &[a]), self.make(Op::CountLanes, WORD, &[a]));
                With::Lower { op: Op::IntAdd, own, at: self.give(all, 0, here)? }
            }
            Op::ScanBelow(how) => {
                let (own, all) = (self.make(d.op, d.ty, &[a]), self.make(Op::Reduce(how), d.ty, &[a]));
                With::Lower { op: lanes::fold(how), own, at: self.give(all, lanes::nothing(how, d.ty.scalar), here)? }
            }
            Op::IsFirstLane => {
                let own = self.make(d.op, YES, &[]);
                let yes = self.yes();
                With::Lower { op: Op::BoolAnd, own, at: self.give(yes, 0, here)? }
            }
            Op::FirstLane => {
                let own = self.make(d.op, d.ty, &[a]);
                let yes = self.yes();
                With::First { own, runs: self.give(yes, 0, here)?, of: self.give(own, 0, here)? }
            }
            Op::Ballot(n) => {
                let own = self.make(Op::Ballot(0), WORD, &[a]);
                With::Half { n: n.into(), at: self.give(own, 0, here)? }
            }
            Op::LaneRuns => With::Lane { lane: a, of: None, runs: self.running(here)? },
            Op::LaneAt => {
                let word = self.as_word(a)?;
                let of = self.free;
                self.free += 4 * self.group;
                let own = self.with_word(Op::ShiftLeft, self.thread, 2);
                let store = self.store(own, of, word);
                self.lines.push(store);
                With::Lane { lane: d.args[1], of: Some(of), runs: self.running(here)? }
            }
            _ => return None,
        };
        // Nobody reads it if its type has no word.
        self.of_word_possible(d.ty)?;
        self.waits.push(Waits { v, with });
        Some(())
    }

    fn of_word_possible(&self, ty: Ty) -> Option<()> {
        (ty.width == 1 && (ty.scalar == Scalar::Bool || ty.scalar.bits() == 32)).then_some(())
    }

    fn running(&mut self, here: &mut Here) -> Option<u32> {
        let yes = self.yes();
        let lanes = self.make(Op::Ballot(0), WORD, &[yes]);
        self.give(lanes, 0, here)
    }

    /// Writes this half's word, and in front of a branch what it is where the
    /// half has no lane in there. Answers the byte of the first half's.
    fn give(&mut self, v: Value, nothing: u32, here: &mut Here) -> Option<u32> {
        let at = self.free;
        self.free += 4 * self.group.div_ceil(HALF);
        if let Some(front) = here.front.as_deref_mut() {
            // In front of the whole program is not in front of each turn.
            if self.plan.leaves && here.turns {
                return None;
            }
            let nothing = self.word(nothing);
            front.push(self.store(self.mine, at, nothing));
        }
        let word = self.as_word(v)?;
        let store = self.store(self.mine, at, word);
        self.lines.push(store);
        Some(at)
    }

    /// The group meets, and what waits for it is read.
    fn meet(&mut self) {
        if self.waits.is_empty() {
            return;
        }
        let meets = self.p.add(plain(Op::GroupBarrier { meets: true }, WORD, &[]));
        self.lines.push(Stmt::Do(meets));
        for Waits { v, with } in std::mem::take(&mut self.waits) {
            let d = *self.p.def(v);
            let (op, args) = match with {
                With::Other { op, own, at } => {
                    let other = self.with_word(Op::Xor, self.mine, 4);
                    let other = self.load(other, at, d.ty);
                    // The same two in the same order, whoever asks.
                    (op, vec![own, other])
                }
                With::Lower { op, own, at } => {
                    let first = self.first_half();
                    let of = if op == Op::BoolAnd { YES } else { d.ty };
                    let lower = self.load(first, at, of);
                    let both = if op == Op::BoolAnd {
                        // The first lane of the upper half is one where the lower has none.
                        let none = self.make(Op::BoolNot, YES, &[lower]);
                        self.make(op, YES, &[none, own])
                    } else {
                        self.make(op, d.ty, &[lower, own])
                    };
                    (Op::Select, vec![self.upper, both, own])
                }
                With::First { own, runs, of } => {
                    let first = self.first_half();
                    let runs = self.load(first, runs, YES);
                    let lower = self.load(first, of, d.ty);
                    (Op::Select, vec![runs, lower, own])
                }
                With::Half { n, at } => {
                    let first = self.first_half();
                    let of = self.with_word(Op::Or, first, 4 * n);
                    (Op::Access(self.access(of, at, What::Load { mask: 1, level: None })), vec![])
                }
                With::Lane { lane, of, runs } => {
                    let there = self.runs(lane, runs);
                    match of {
                        None => (Op::BoolAnd, vec![there, there]),
                        Some(of) => {
                            let wave = self.with_word(Op::And, self.thread, !63);
                            let lane = self.with_word(Op::And, lane, 63);
                            let lane = self.make(Op::IntAdd, WORD, &[wave, lane]);
                            let at = self.with_word(Op::ShiftLeft, lane, 2);
                            let found = self.load(at, of, d.ty);
                            let zero = self.p.add(Def { uniform: true, ..plain(Op::Constant(0), d.ty, &[]) });
                            (Op::Select, vec![there, found, zero])
                        }
                    }
                }
            };
            self.p.values[v.0 as usize] = Def { place: d.place, precise: d.precise, ..plain(op, d.ty, &args) };
            self.lines.push(Stmt::Let(v));
        }
    }

    /// Whether the console's lane `lane` runs here.
    fn runs(&mut self, lane: Value, at: u32) -> Value {
        let first = self.first_half();
        let half = self.with_word(Op::ShiftRight, lane, 5);
        let half = self.with_word(Op::And, half, 1);
        let half = self.with_word(Op::ShiftLeft, half, 2);
        let of = self.make(Op::IntAdd, WORD, &[first, half]);
        let lanes = self.load_word(of, at);
        let bit = self.make(Op::ShiftRight, WORD, &[lanes, lane]);
        let bit = self.with_word(Op::And, bit, 1);
        let (zero, all) = (self.word(0), self.word(2 * HALF));
        let set = self.make(Op::Compare(Compare::IntNe), YES, &[bit, zero]);
        let there = self.make(Op::Compare(Compare::UnsignedLt), YES, &[lane, all]);
        self.make(Op::BoolAnd, YES, &[there, set])
    }

    /// The byte of the words of the lower half of this lane's wave.
    fn first_half(&mut self) -> Value {
        self.with_word(Op::And, self.mine, !4)
    }

    fn make(&mut self, op: Op, ty: Ty, args: &[Value]) -> Value {
        let v = self.p.add(plain(op, ty, args));
        self.lines.push(Stmt::Let(v));
        v
    }

    fn with_word(&mut self, op: Op, a: Value, b: u32) -> Value {
        let b = self.word(b);
        self.make(op, WORD, &[a, b])
    }

    fn word(&mut self, bits: u32) -> Value {
        self.p.add(Def { uniform: true, ..plain(Op::Constant(bits), WORD, &[]) })
    }

    fn yes(&mut self) -> Value {
        self.p.add(Def { uniform: true, ..plain(Op::Constant(1), YES, &[]) })
    }

    /// The bits of `v` as a word; `None` for what is not 32 bits wide.
    fn as_word(&mut self, v: Value) -> Option<Value> {
        let ty = self.p.ty(v);
        self.of_word_possible(ty)?;
        Some(match ty.scalar {
            Scalar::U32 => v,
            Scalar::Bool => {
                let (one, zero) = (self.word(1), self.word(0));
                self.make(Op::Select, WORD, &[v, one, zero])
            }
            _ => self.make(Op::Bits, WORD, &[v]),
        })
    }

    fn load(&mut self, at: Value, fixed: u32, ty: Ty) -> Value {
        let word = self.load_word(at, fixed);
        match ty.scalar {
            Scalar::U32 => word,
            Scalar::Bool => {
                let zero = self.word(0);
                self.make(Op::Compare(Compare::IntNe), YES, &[word, zero])
            }
            _ => self.make(Op::Bits, ty, &[word]),
        }
    }

    fn load_word(&mut self, at: Value, fixed: u32) -> Value {
        let id = self.access(at, fixed, What::Load { mask: 1, level: None });
        self.make(Op::Access(id), WORD, &[])
    }

    fn store(&mut self, at: Value, fixed: u32, data: Value) -> Stmt {
        let id = self.access(at, fixed, What::Store { mask: 1, data });
        Stmt::Do(self.p.add(plain(Op::Access(id), WORD, &[])))
    }

    fn access(&mut self, at: Value, fixed: u32, what: What) -> AccessId {
        let at = Address::Bytes(Offset { value: Some(at), fixed });
        self.p.accesses.push(Access { on: None, at, what, field: None, coherent: false });
        AccessId(self.p.accesses.len() as u32 - 1)
    }
}
