// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! What of a program is one for the whole wave, or the whole group, and which
//! loops and lines two halves of a wave may run by themselves.

use super::crosses;
use super::lines::is_meeting;
use super::order::kind;
use crate::clean::{Access, Body, Class, Clean, Input, Lanes, Level, Loop, Op, Stage, Stmt, Value, What, each_line};

/// Which lanes have the same of what a [`Plan`] calls one.
#[derive(Clone, Default)]
struct Of {
    /// It is the lanes of one wave, or of a group that is one: what the wave
    /// answers is the same for all of them. Where not, each wave is told its own.
    wave: bool,
    /// One half of a wave may be far ahead of the other.
    halves: bool,
    /// Questions each half is asked by itself, and may answer otherwise.
    apart: Vec<bool>,
}

pub(in super::super) struct Plan {
    of: Of,
    /// Values both halves have the same of: computed once.
    pub one: Vec<bool>,
    pub one_join: Vec<bool>,
    /// By the loop's name: lanes leave it, or a turn of it, one without the
    /// other. It then runs as long as one half has a lane in it.
    pub wide: Vec<bool>,
    /// Lanes end the program one without the other.
    pub leaves: bool,
}

/// A loop round a line, and whether every lane that runs the loop comes by.
type Round = Vec<(Loop, bool)>;

impl Plan {
    pub fn new(p: &Clean) -> Self {
        Self::of(p, Of { wave: true, ..Of::default() })
    }

    /// The same of all lanes of a group, which may be several waves.
    pub fn of_group(p: &Clean) -> Self {
        Self::of(p, Of::default())
    }

    /// [`Self::of_group`] of a program that runs as it stands in waves of half
    /// the console's lanes. It holds where no line shows that they do
    /// ([`super::order::Order::counts`]).
    pub fn of_halves(p: &Clean) -> Self {
        Self::of(p, Of { halves: true, ..Of::default() })
    }

    /// The same where the halves meet to answer the wave's questions together,
    /// all but those in `apart`. `one_wave`: the group is one wave of the console.
    pub fn of_meeting(p: &Clean, one_wave: bool, apart: Vec<bool>) -> Self {
        Self::of(p, Of { wave: one_wave, halves: true, apart })
    }

    /// The plan of a program that has more values, joins and loops now.
    pub fn stretch(&mut self, p: &Clean) {
        self.one.resize(p.values.len(), false);
        self.one_join.resize(p.joins.len(), false);
    }

    fn of(p: &Clean, of: Of) -> Self {
        let mut names = 0;
        each_line(p, p.main, &mut |s| {
            if let Stmt::Loop { name, .. } = s {
                names = names.max(name.0 as usize + 1);
            }
        });
        // One until something shows it is not.
        let mut plan = Plan {
            of,
            one: vec![true; p.values.len()],
            one_join: vec![true; p.joins.len()],
            wide: vec![false; names],
            leaves: false,
        };
        while plan.values(p) | plan.walk(p, p.main, true, &mut Vec::new()) {}
        plan
    }

    /// Takes back what is not one after all; whether something was.
    fn values(&mut self, p: &Clean) -> bool {
        let mut changed = false;
        let mut more = true;
        while more {
            more = false;
            for n in 0..p.values.len() {
                if self.one[n] && !self.is_one(p, Value(n as u32)) {
                    self.one[n] = false;
                    (more, changed) = (true, true);
                }
            }
        }
        changed
    }

    fn is_one(&self, p: &Clean, v: Value) -> bool {
        let one = |v: Value| self.one[v.0 as usize];
        let all = || {
            let mut all = true;
            p.each_arg(v, |a| all &= one(a));
            all
        };
        let d = p.def(v);
        match d.op {
            Op::Constant(_) | Op::Undefined => true,
            _ if self.of.apart.get(v.0 as usize) == Some(&true) => false,
            // Every wave has a lane to ask.
            Op::AnyLane | Op::FirstLane if !self.of.wave => one(d.args[0]),
            // The one asked for may not run here, and be of the other half.
            Op::LaneAt if !self.of.wave && !self.of.halves => one(d.args[0]),
            op if !self.of.wave && op.lanes().is_some() => false,
            _ if self.of.halves && of_the_group(p, v) => true,
            Op::Input(i) => !super::of_thread(i),
            Op::Join(j) => self.one_join[j.0 as usize],
            Op::Access(a) => {
                let a = p.access(a);
                let still = !self.of.halves || stays(p, a);
                still && !a.acts() && !from_quad(a.sampling().map(|how| how.level)) && !matches!(a.what, What::Lod { .. }) && all()
            }
            Op::CountLanes | Op::Ballot(_) | Op::AnyLane | Op::FirstLane | Op::Reduce(_) => true,
            Op::LaneRuns => one(d.args[0]),
            Op::LaneAt => one(d.args[1]),
            op => op.pure() && all(),
        }
    }

    /// `whole`: every lane that has not ended comes by this body.
    fn walk(&mut self, p: &Clean, b: Body, whole: bool, round: &mut Round) -> bool {
        let mut changed = false;
        for &s in p.body(b) {
            match s {
                Stmt::Set(j, v) => {
                    let one = whole && self.one[v.0 as usize];
                    changed |= !one && std::mem::replace(&mut self.one_join[j.0 as usize], false);
                }
                Stmt::If { when, then, other } => {
                    let one = self.one[when.0 as usize];
                    let mut inside: Round = round.iter().map(|&(l, all)| (l, all && one)).collect();
                    changed |= self.walk(p, then, whole && one, &mut inside);
                    changed |= self.walk(p, other, whole && one, &mut inside);
                }
                Stmt::Loop { name, body } => {
                    let step = !self.wide[name.0 as usize];
                    let mut inside: Round = round.iter().map(|&(l, all)| (l, all && step)).collect();
                    inside.push((name, step));
                    changed |= self.walk(p, body, whole && step, &mut inside);
                }
                Stmt::Break(to) | Stmt::Continue(to) => {
                    let from = round.iter().position(|&(l, _)| l == to).unwrap_or(0);
                    if round[from..].iter().any(|&(_, all)| !all) {
                        for &(l, _) in &round[from..] {
                            changed |= !std::mem::replace(&mut self.wide[l.0 as usize], true);
                        }
                    }
                }
                Stmt::Return if !whole => {
                    changed |= !std::mem::replace(&mut self.leaves, true);
                    for &(l, _) in &*round {
                        changed |= !std::mem::replace(&mut self.wide[l.0 as usize], true);
                    }
                }
                _ => {}
            }
        }
        changed
    }

    /// Whether each half may run `s` by itself, its lanes apart from those of
    /// the other: nothing in it asks the other half, meets it, or leaves for a
    /// place outside. What they store is another question (`Order`).
    pub fn apart(&self, p: &Clean, s: Stmt) -> bool {
        let mut inside: Vec<Loop> = vec![];
        each_line_of(p, s, &mut |s| {
            if let Stmt::Loop { name, .. } = s {
                inside.push(name);
            }
        });
        let mut fits = true;
        each_line_of(p, s, &mut |s| {
            fits &= match s {
                Stmt::Let(v) | Stmt::Do(v) => {
                    let op = p.def(v).op;
                    (!crosses(op) || op == Op::LaneIndex) && !is_meeting(op)
                }
                // One place for both halves would be used twice.
                Stmt::Set(j, _) => !self.one_join[j.0 as usize],
                Stmt::Break(l) | Stmt::Continue(l) => inside.contains(&l),
                Stmt::Return | Stmt::Kill => false,
                _ => true,
            }
        });
        fits
    }
}

/// Whether the thread's number says no more here than the group's does.
fn of_the_group(p: &Clean, v: Value) -> bool {
    let Stage::Compute { threads } = p.stage else { return false };
    // How many low bits of the number count threads, where it is a number of one.
    let inside = |v: Value| match p.def(v).op {
        Op::Input(Input::DispatchThread(c)) => {
            let n = threads[usize::from(c)];
            n.is_power_of_two().then_some(n.trailing_zeros())
        }
        Op::Input(Input::ThreadInGroup(c)) if threads[usize::from(c)] == 1 => Some(0),
        _ => None,
    };
    let d = p.def(v);
    let constant = |v: Value| if let Op::Constant(k) = p.def(v).op { Some(k) } else { None };
    match d.op {
        Op::Input(_) => inside(v) == Some(0),
        Op::ShiftRight => inside(d.args[0]).is_some_and(|bits| constant(d.args[1]).is_some_and(|by| by & 31 >= bits)),
        _ => false,
    }
}

/// Whether what `a` reads is the same when one wave comes by long after the
/// other: no line of the program writes what may be the same memory. What the
/// access itself names may be written where the group is one wave of the
/// console, as `Order` then counts a write behind a read too.
fn stays(p: &Clean, a: &Access) -> bool {
    let one_wave = p.stage.threads().is_some_and(|t| t.iter().product::<u32>() <= 64);
    let Some(on) = a.on else { return one_wave };
    if p.resources[on.resource.0 as usize].class != Class::Write || matches!(a.what, What::Size { .. }) {
        return true;
    }
    p.accesses.iter().filter(|w| w.writes()).filter_map(|w| w.on).all(|w| {
        kind(p, w.resource) != kind(p, on.resource) || w.resource == on.resource && one_wave
    })
}

/// `s` and every line inside it.
pub(super) fn each_line_of(p: &Clean, s: Stmt, f: &mut impl FnMut(Stmt)) {
    f(s);
    match s {
        Stmt::If { then, other, .. } => {
            each_line(p, then, f);
            each_line(p, other, f);
        }
        Stmt::Loop { body, .. } => each_line(p, body, f),
        _ => {}
    }
}

/// Whether the line takes a level from the lanes of its quad.
pub(super) fn asks_quad(p: &Clean, op: Op) -> bool {
    match op {
        Op::Access(a) => from_quad(p.access(a).sampling().map(|how| how.level)),
        op => op.lanes() == Some(Lanes::Quad),
    }
}

fn from_quad(level: Option<Level>) -> bool {
    matches!(level, Some(Level::Implicit | Level::Bias(_)))
}
