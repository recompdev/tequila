//! The bodies of a program in pairs.
//!
//! A branch that all lanes of the wave take together stays one, and so does a
//! loop they leave together. Of any other the pair runs a line while one of
//! its lanes does, and a condition for each half says which.

use super::make::{HALVES, Make, On};
use super::order::{Ask, Order};
use super::plan::Plan;
use super::super::turns::{self, By, Limits, Turns};
use crate::clean::{Body, Clean, Join, Loop, Op, Scalar, Stmt, Ty, Value, each_line};
use crate::hash::Map as HashMap;

/// A loop round the lines at hand.
#[derive(Clone, Copy)]
struct Round {
    old: Loop,
    new: Loop,
    /// Of a loop whose lanes leave one without the other.
    wide: Option<Wide>,
}

/// Whether each half's lane is still in the loop, and in this turn of it.
#[derive(Clone, Copy)]
struct Wide {
    stays: [Join; 2],
    turn: [Join; 2],
}

struct Way {
    round: Vec<Round>,
    /// Whether each half's lane has not ended, where they end one without the
    /// other.
    alive: Option<[Join; 2]>,
}

impl Way {
    /// Where a lane that left shows.
    fn here(&self) -> Option<[Join; 2]> {
        self.round.iter().rev().find_map(|r| r.wide).map(|w| w.turn).or(self.alive)
    }
}

/// The program in pairs, and the limits its loops keep of the console's form.
pub(super) fn halves(p: &Clean, threads: [u32; 3]) -> Result<(Clean, Limits), String> {
    let plan = Plan::new(p);
    let leaves = plan.leaves;
    let mut m = Make::new(p, Order::new(p, Ask::Both), plan);
    let on = m.start(threads);
    let alive = leaves.then(|| {
        on.map(|on| {
            let (j, on) = (m.join(Ty::BOOL), m.whether(on));
            m.set(j, on);
            j
        })
    });
    m.lines_of(p.body(p.main), on, true, &mut Way { round: Vec::new(), alive })?;
    m.new.bodies[0] = std::mem::take(&mut m.lines);
    let limits = kept(p, &m.new, &m.loops);
    Ok((m.new, limits))
}

/// The limits of the console's loops, for those of the pair whose own end
/// `turns` does not see. A pair is in a loop while one of its lanes is, and
/// both began it together: it takes no more turns than the lane that stays
/// longest. So what holds for the console's loop holds for the pair's, though
/// its lines, where a flag for each half says which lane is still in, do not
/// show it any more.
fn kept(p: &Clean, new: &Clean, loops: &[Loop]) -> Limits {
    if loops.is_empty() {
        return Limits::new();
    }
    let (old, new) = (turns_of(p), turns_of(new));
    let of = |(n, of): (u32, &Loop)| {
        let (to, of) = (Loop(n), old.get(of)?);
        let open = matches!(new.get(&to)?.ends, By::Count | By::List | By::Unknown);
        // A ray's walk has no limit there.
        (open && of.ends != By::Query).then_some((to, of.most))
    };
    (0..).zip(loops).filter_map(of).collect()
}

fn turns_of(p: &Clean) -> HashMap<Loop, Turns> {
    let mut names = Vec::new();
    each_line(p, p.main, &mut |s| {
        if let Stmt::Loop { name, .. } = s {
            names.push(name);
        }
    });
    // Both have an outer loop before those in it.
    names.into_iter().zip(turns::loops(p)).collect()
}

impl Make<'_> {
    /// `whole`: every lane that has not ended comes by here.
    fn lines_of(&mut self, lines: &[Stmt], on: On, whole: bool, way: &mut Way) -> Result<(), String> {
        let masked = on.iter().any(|on| on.is_some());
        let mut next = 0;
        while let Some(&s) = lines.get(next) {
            let n = next;
            next += 1;
            if masked && let Some(end) = self.run_from(lines, n) {
                self.run(&lines[n..end], on)?;
                next = end;
                continue;
            }
            match s {
                Stmt::Let(v) => self.line(v, on, whole, true)?,
                Stmt::Do(v) => self.line(v, on, whole, false)?,
                Stmt::Set(j, v) => self.set_where(j, v, on),
                Stmt::If { .. } | Stmt::Loop { .. } => {
                    let step = match s {
                        Stmt::If { when, .. } => self.plan.one[when.0 as usize],
                        Stmt::Loop { name, .. } => !self.plan.wide[name.0 as usize],
                        _ => false,
                    };
                    if !step && self.plan.apart(self.old, s) && !self.order.counts_apart(&[s]) {
                        for h in HALVES {
                            self.alone(&[s], h, &mut Vec::new())?;
                        }
                        continue;
                    }
                    match s {
                        Stmt::If { when, then, other } => self.branch(when, [then, other], on, whole && step, way)?,
                        Stmt::Loop { name, body } => self.turns(name, body, on, whole && step, way)?,
                        _ => {}
                    }
                    if self.leaves(s, way) {
                        // Behind it, only the lanes that did not leave.
                        let Some(here) = way.here() else { continue };
                        let rest = &lines[n + 1..];
                        if rest.is_empty() {
                            return Ok(());
                        }
                        let on = HALVES.map(|h| {
                            let here = self.read(here[h]);
                            Some(self.both(on[h], here))
                        });
                        let some = self.some(on);
                        return self.where_on(some, |m| m.lines_of(rest, on, false, way));
                    }
                }
                Stmt::Break(to) | Stmt::Continue(to) => {
                    let from = way.round.iter().position(|r| r.old == to).ok_or("a way out of no loop")?;
                    if way.round[from..].iter().all(|r| r.wide.is_none()) {
                        let to = way.round[from].new;
                        self.lines.push(if matches!(s, Stmt::Break(_)) { Stmt::Break(to) } else { Stmt::Continue(to) });
                        return Ok(());
                    }
                    let ends = matches!(s, Stmt::Break(_));
                    for (k, r) in way.round[from..].iter().enumerate() {
                        let w = r.wide.ok_or("a loop that one lane of a pair leaves for one round it")?;
                        self.off(w.turn, on);
                        if ends || k > 0 {
                            self.off(w.stays, on);
                        }
                    }
                }
                Stmt::Return if whole && way.round.iter().all(|r| r.wide.is_none()) => self.lines.push(s),
                Stmt::Return => {
                    self.off(way.alive.ok_or("an end that not every lane comes to")?, on);
                    for r in &way.round {
                        let w = r.wide.ok_or("a loop that a lane ends in without the others")?;
                        self.off(w.turn, on);
                        self.off(w.stays, on);
                    }
                }
                Stmt::Kill => return Err("the end of a pixel in a compute program".into()),
            }
        }
        Ok(())
    }

    /// Whether lanes that run `s` may not come by the line behind it, though
    /// others do.
    fn leaves(&self, s: Stmt, way: &Way) -> bool {
        let mut leaves = false;
        let mut ask = |s: Stmt| {
            leaves |= match s {
                Stmt::Break(l) | Stmt::Continue(l) => way.round.iter().any(|r| r.old == l && r.wide.is_some()),
                Stmt::Return => way.alive.is_some(),
                _ => false,
            }
        };
        match s {
            Stmt::If { then, other, .. } => [then, other].map(|b| each_line(self.old, b, &mut ask)).len(),
            Stmt::Loop { body, .. } => [body].map(|b| each_line(self.old, b, &mut ask)).len(),
            _ => 0,
        };
        leaves
    }

    fn off(&mut self, j: [Join; 2], on: On) {
        let no = self.constant(Scalar::Bool, 0);
        for h in HALVES {
            let to = match on[h] {
                None => no,
                Some(on) => {
                    let (is, gone) = (self.read(j[h]), self.bool(Op::BoolNot, &[on]));
                    self.bool(Op::BoolAnd, &[is, gone])
                }
            };
            self.set(j[h], to);
        }
    }

    fn set_where(&mut self, j: Join, v: Value, on: On) {
        let (to, of) = (self.joins(j), self.of(v));
        if to[0] == to[1] {
            return self.set(to[0], of[0]);
        }
        for h in HALVES {
            let of = match on[h] {
                None => of[h],
                Some(on) => {
                    let had = self.read(to[h]);
                    self.select(on, of[h], had)
                }
            };
            self.set(to[h], of);
        }
    }

    /// `whole`: every lane comes to it, and all go one way.
    fn branch(&mut self, when: Value, ways: [Body; 2], on: On, whole: bool, way: &mut Way) -> Result<(), String> {
        let of = self.of(when);
        let old = self.old;
        if self.plan.one[when.0 as usize] {
            let [then, other] = ways.map(|b| self.body(|m| m.lines_of(old.body(b), on, whole, way)));
            self.lines.push(Stmt::If { when: of[0], then: then?, other: other? });
            return Ok(());
        }
        let not = of.map(|of| self.bool(Op::BoolNot, &[of]));
        for (b, of) in ways.into_iter().zip([of, not]) {
            if old.body(b).is_empty() {
                continue;
            }
            let on = HALVES.map(|h| Some(self.both(on[h], of[h])));
            let some = self.some(on);
            self.where_on(some, |m| m.lines_of(old.body(b), on, false, way))?;
        }
        Ok(())
    }

    fn turns(&mut self, old: Loop, body: Body, on: On, whole: bool, way: &mut Way) -> Result<(), String> {
        let new = self.loop_name(old);
        let lines = self.old.body(body);
        if !self.plan.wide[old.0 as usize] {
            way.round.push(Round { old, new, wide: None });
            let body = self.body(|m| m.lines_of(lines, on, whole, way));
            way.round.pop();
            self.lines.push(Stmt::Loop { name: new, body: body? });
            return Ok(());
        }
        let [stays, turn] = [(); 2].map(|()| [(); 2].map(|()| self.join(Ty::BOOL)));
        for h in HALVES {
            let on = self.whether(on[h]);
            self.set(stays[h], on);
        }
        way.round.push(Round { old, new, wide: Some(Wide { stays, turn }) });
        let body = self.body(|m| {
            let on = stays.map(|j| m.read(j));
            for h in HALVES {
                m.set(turn[h], on[h]);
            }
            m.lines_of(lines, on.map(Some), false, way)?;
            let on = stays.map(|j| m.read(j));
            let some = m.bool(Op::BoolOr, &on);
            let none = m.bool(Op::BoolNot, &[some]);
            m.where_on(Some(none), |m| {
                m.lines.push(Stmt::Break(new));
                Ok(())
            })
        });
        way.round.pop();
        self.lines.push(Stmt::Loop { name: new, body: body? });
        Ok(())
    }

    /// Lines that one half runs by itself, as they stand.
    pub(super) fn alone(&mut self, lines: &[Stmt], half: usize, round: &mut Vec<(Loop, Loop)>) -> Result<(), String> {
        let old = self.old;
        for &s in lines {
            let named = |l: Loop| round.iter().find(|r| r.0 == l).map(|r| r.1).ok_or("a way out of no loop");
            let new = match s {
                Stmt::Let(v) => {
                    self.line_of(v, half, true);
                    continue;
                }
                Stmt::Do(v) => {
                    self.line_of(v, half, false);
                    continue;
                }
                Stmt::Set(j, v) => Stmt::Set(self.joins(j)[half], self.of(v)[half]),
                Stmt::If { when, then, other } => {
                    let when = self.of(when)[half];
                    let [then, other] = [then, other].map(|b| self.body(|m| m.alone(old.body(b), half, round)));
                    Stmt::If { when, then: then?, other: other? }
                }
                Stmt::Loop { name, body } => {
                    let new = self.loop_name(name);
                    round.push((name, new));
                    let body = self.body(|m| m.alone(old.body(body), half, round));
                    round.pop();
                    Stmt::Loop { name: new, body: body? }
                }
                Stmt::Break(l) => Stmt::Break(named(l)?),
                Stmt::Continue(l) => Stmt::Continue(named(l)?),
                Stmt::Return | Stmt::Kill => return Err("an end in a body of one half".into()),
            };
            self.lines.push(new);
        }
        Ok(())
    }
}
