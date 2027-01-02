// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! A meeting of the group that not every lane comes to.
//!
//! The console does not wait for a wave that has ended, and a wave whose lanes
//! all went another way had its own reason to. D3D12 has no such rule: every lane
//! of a group comes to every meeting, or the group hangs, or the waves answer
//! each other's meetings in the wrong turn.
//!
//! So the lines between two meetings get a branch of their own, for the lanes
//! that would have come by, and the meetings stand outside of all of them. A lane
//! that ended goes on with nothing to do. What one stretch of lines made and
//! another reads goes through a join. More meetings than there were change
//! nothing: they only wait.

use super::super::super::Options;
use super::super::pairs::plan::Plan;
use crate::clean::{Body, Clean, Def, Join, Loop, Op, Scalar, Stage, Stmt, Ty, Value, each_line};
use crate::hash::Map as HashMap;

/// `known`: what the whole group has the same of, where the pass that put the
/// meetings there knows more of it than the lines show. An error names what has
/// no such form.
pub(in super::super) fn run(p: &mut Clean, options: &Options, known: Option<Plan>) -> Result<(), &'static str> {
    let Stage::Compute { threads } = p.stage else { return Ok(()) };
    if !options.faults.meets_all || !meets(p, p.main) {
        return Ok(());
    }
    let one_wave = threads.iter().product::<u32>() <= options.waves.least.into();
    let plan = known.unwrap_or_else(|| if one_wave { Plan::new(p) } else { Plan::of_group(p) });
    if all_come(p, &plan, p.main, true, &mut false) {
        return Ok(());
    }
    let mut names = 0;
    each_line(p, p.main, &mut |s| {
        if let Stmt::Loop { name, .. } = s {
            names = names.max(name.0 + 1);
        }
    });
    let here = plan.leaves.then(|| join(p));
    let mut parts = Parts { plan, here, names, made: HashMap::default(), kept: HashMap::default(), stretches: 0 };
    let mut lines = Vec::new();
    if let Some(here) = here {
        let yes = constant(p, true);
        lines.push(Stmt::Set(here, yes));
    }
    let old = std::mem::take(&mut p.bodies[p.main.0 as usize]);
    parts.level(p, old, None, &mut lines)?;
    p.bodies[p.main.0 as usize] = lines;
    for lines in &mut p.bodies {
        *lines = lines.drain(..).flat_map(|s| {
            let kept = if let Stmt::Let(v) = s { parts.kept.get(&v).map(|&j| Stmt::Set(j, v)) } else { None };
            std::iter::once(s).chain(kept)
        }).collect();
    }
    crate::uniform::uniform(p);
    Ok(())
}

fn is_meeting(p: &Clean, s: Stmt) -> bool {
    matches!(s, Stmt::Let(v) | Stmt::Do(v) if p.def(v).op == Op::GroupBarrier { meets: true })
}

fn meets(p: &Clean, b: Body) -> bool {
    let mut meets = false;
    each_line(p, b, &mut |s| meets |= is_meeting(p, s));
    meets
}

fn has_meeting(p: &Clean, s: Stmt) -> bool {
    match s {
        Stmt::If { then, other, .. } => meets(p, then) || meets(p, other),
        Stmt::Loop { body, .. } => meets(p, body),
        s => is_meeting(p, s),
    }
}

/// Whether every lane of the group comes to each meeting, as often as the
/// others. `left`: lanes may have ended before.
fn all_come(p: &Clean, plan: &Plan, b: Body, whole: bool, left: &mut bool) -> bool {
    p.body(b).iter().all(|&s| match s {
        Stmt::Return => {
            *left |= !whole;
            true
        }
        Stmt::If { when, then, other } => {
            let whole = whole && plan.one[when.0 as usize];
            all_come(p, plan, then, whole, left) & all_come(p, plan, other, whole, left)
        }
        Stmt::Loop { name, body } => all_come(p, plan, body, whole && !plan.wide[name.0 as usize], left),
        s => !is_meeting(p, s) || whole && !*left,
    })
}

fn add(p: &mut Clean, op: Op, args: &[Value]) -> Value {
    let mut all = [Value::NONE; 4];
    all[..args.len()].copy_from_slice(args);
    p.add(Def { op, ty: Ty::BOOL, args: all, uniform: false, precise: false, place: u32::MAX })
}

fn constant(p: &mut Clean, yes: bool) -> Value {
    p.add(Def {
        op: Op::Constant(yes.into()),
        ty: Ty::one(Scalar::Bool),
        args: [Value::NONE; 4],
        uniform: true,
        precise: false,
        place: u32::MAX,
    })
}

fn join(p: &mut Clean) -> Join {
    p.joins.push(Ty::BOOL);
    Join(p.joins.len() as u32 - 1)
}

fn body(p: &mut Clean, lines: Vec<Stmt>) -> Body {
    p.bodies.push(lines);
    Body(p.bodies.len() as u32 - 1)
}

struct Parts {
    plan: Plan,
    /// Whether the lane has not ended, where some end before others.
    here: Option<Join>,
    names: u32,
    /// The stretch that makes a value.
    made: HashMap<Value, u32>,
    /// The join of a value that another stretch reads.
    kept: HashMap<Value, Join>,
    stretches: u32,
}

impl Parts {
    /// Puts `lines` where every lane comes by, those between meetings for the
    /// lanes that are `on`.
    fn level(&mut self, p: &mut Clean, lines: Vec<Stmt>, on: Option<Join>, out: &mut Vec<Stmt>) -> Result<(), &'static str> {
        let mut stretch = Vec::new();
        for s in lines {
            if !has_meeting(p, s) {
                stretch.push(s);
                continue;
            }
            let all = on.is_none() && self.here.is_none();
            match s {
                Stmt::If { when, then, other } if all && self.plan.one[when.0 as usize] => {
                    out.append(&mut stretch);
                    for arm in [then, other] {
                        let old = std::mem::take(&mut p.bodies[arm.0 as usize]);
                        let mut new = Vec::new();
                        self.level(p, old, None, &mut new)?;
                        p.bodies[arm.0 as usize] = new;
                    }
                    out.push(s);
                }
                Stmt::If { when, then, other } => {
                    // Both are asked before either arm can change what is asked.
                    let not = add(p, Op::BoolNot, &[when]);
                    let arms = [(then, when), (other, not)].map(|(arm, when)| (arm, when, join(p)));
                    let no = constant(p, false);
                    out.extend(arms.map(|(.., goes)| Stmt::Set(goes, no)));
                    stretch.push(Stmt::Let(not));
                    stretch.extend(arms.map(|(_, when, goes)| Stmt::Set(goes, when)));
                    self.close(p, &mut stretch, on, out);
                    for (arm, _, goes) in arms {
                        let old = std::mem::take(&mut p.bodies[arm.0 as usize]);
                        self.level(p, old, Some(goes), out)?;
                    }
                }
                Stmt::Loop { name, body } if all && !self.plan.wide[name.0 as usize] => {
                    out.append(&mut stretch);
                    let old = std::mem::take(&mut p.bodies[body.0 as usize]);
                    let mut new = Vec::new();
                    self.level(p, old, None, &mut new)?;
                    p.bodies[body.0 as usize] = new;
                    out.push(s);
                }
                Stmt::Loop { .. } => return Err("a meeting of the group in a loop that its lanes leave one by one"),
                _ => {
                    self.close(p, &mut stretch, on, out);
                    out.push(s);
                }
            }
        }
        self.close(p, &mut stretch, on, out);
        Ok(())
    }

    /// Ends a stretch of lines: a branch for the lanes that run it.
    fn close(&mut self, p: &mut Clean, stretch: &mut Vec<Stmt>, on: Option<Join>, out: &mut Vec<Stmt>) {
        let mut lines = std::mem::take(stretch);
        if lines.is_empty() || on.is_none() && self.here.is_none() {
            out.append(&mut lines);
            return;
        }
        self.stretches += 1;
        if let Some(here) = self.here {
            lines = self.stay(p, lines, here);
        }
        let lines = self.carry(p, lines);
        let mut when = None;
        for j in [self.here, on].into_iter().flatten() {
            let goes = add(p, Op::Join(j), &[]);
            out.push(Stmt::Let(goes));
            when = Some(match when {
                None => goes,
                Some(before) => {
                    let both = add(p, Op::BoolAnd, &[before, goes]);
                    out.push(Stmt::Let(both));
                    both
                }
            });
        }
        let (then, other) = (body(p, lines), body(p, vec![]));
        out.push(Stmt::If { when: when.expect("one of the two"), then, other });
    }

    /// `lines` with each end of the program an end of these lines alone: they
    /// become a loop of one turn that such a lane leaves.
    fn stay(&mut self, p: &mut Clean, mut lines: Vec<Stmt>, here: Join) -> Vec<Stmt> {
        let name = Loop(self.names);
        let no = constant(p, false);
        let ends = |lines: &mut Vec<Stmt>| {
            let ends = lines.last() == Some(&Stmt::Return);
            if ends {
                lines.pop();
                lines.extend([Stmt::Set(here, no), Stmt::Break(name)]);
            }
            ends
        };
        let mut any = ends(&mut lines);
        let mut open = inner(&lines);
        while let Some(b) = open.pop() {
            any |= ends(&mut p.bodies[b.0 as usize]);
            open.extend(inner(&p.bodies[b.0 as usize]));
        }
        if !any {
            return lines;
        }
        self.names += 1;
        if !matches!(lines.last(), Some(Stmt::Break(_))) {
            lines.push(Stmt::Break(name));
        }
        let body = body(p, lines);
        vec![Stmt::Loop { name, body }]
    }

    /// Notes what `lines` make, and gives them what other stretches made
    /// through joins.
    fn carry(&mut self, p: &mut Clean, mut lines: Vec<Stmt>) -> Vec<Stmt> {
        let mut bodies = inner(&lines);
        let mut at = 0;
        while at < bodies.len() {
            bodies.extend(inner(p.body(bodies[at])));
            at += 1;
        }
        // The lines themselves have no body yet.
        let top = Body(u32::MAX);
        let mut read: HashMap<Value, Value> = HashMap::default();
        let mut first = Vec::new();
        for b in std::iter::once(top).chain(bodies.iter().copied()) {
            let of = if b == top { &lines } else { p.body(b) };
            self.made.extend(of.iter().filter_map(|s| if let Stmt::Let(v) = *s { Some((v, self.stretches)) } else { None }));
        }
        for b in std::iter::once(top).chain(bodies) {
            let mut of = if b == top { std::mem::take(&mut lines) } else { std::mem::take(&mut p.bodies[b.0 as usize]) };
            for s in &mut of {
                match s {
                    Stmt::Let(v) | Stmt::Do(v) => {
                        let mut d = *p.def(*v);
                        for a in d.args.iter_mut().filter(|a| **a != Value::NONE) {
                            *a = self.elsewhere(p, *a, &mut read, &mut first);
                        }
                        p.values[v.0 as usize].args = d.args;
                        if let Op::Access(id) = d.op {
                            let mut a = *p.access(id);
                            a.each_value_mut(|a| *a = self.elsewhere(p, *a, &mut read, &mut first));
                            p.accesses[id.0 as usize] = a;
                        }
                    }
                    Stmt::Set(_, v) | Stmt::If { when: v, .. } => *v = self.elsewhere(p, *v, &mut read, &mut first),
                    _ => {}
                }
            }
            if b == top { lines = of } else { p.bodies[b.0 as usize] = of }
        }
        first.extend(lines);
        first
    }

    /// `v` as this stretch has it.
    fn elsewhere(&mut self, p: &mut Clean, v: Value, read: &mut HashMap<Value, Value>, first: &mut Vec<Stmt>) -> Value {
        if self.made.get(&v).is_none_or(|&stretch| stretch == self.stretches) {
            return v;
        }
        if let Some(&new) = read.get(&v) {
            return new;
        }
        let ty = p.ty(v);
        let joins = &mut p.joins;
        let j = *self.kept.entry(v).or_insert_with(|| {
            joins.push(ty);
            Join(joins.len() as u32 - 1)
        });
        let new = p.add(Def { op: Op::Join(j), args: [Value::NONE; 4], uniform: false, ..*p.def(v) });
        first.push(Stmt::Let(new));
        read.insert(v, new);
        new
    }
}

/// The bodies right inside `lines`.
fn inner(lines: &[Stmt]) -> Vec<Body> {
    lines
        .iter()
        .flat_map(|s| match *s {
            Stmt::If { then, other, .. } => vec![then, other],
            Stmt::Loop { body, .. } => vec![body],
            _ => vec![],
        })
        .collect()
}

#[cfg(test)]
#[path = "meets_tests.rs"]
mod tests;
