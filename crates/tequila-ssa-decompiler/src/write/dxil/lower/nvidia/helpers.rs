//! What an operation of the wave gives a helper lane, where a loop waits for it.
//!
//! A loop over what the wave holds takes the first lane's value in each turn and
//! lets the lanes go that have the same. D3D12 does not say what a helper lane
//! gets there, unless the program asks for it to be counted
//! ([`Clean::helpers_count`]), which it does where a value of the loop goes to
//! the quad. AMD's cards give it the live lanes' value. Others may give it
//! anything: it never finds itself, takes every turn up to the limit, and a draw
//! takes a second.
//!
//! In a loop a helper lane decides by its own value: it has the same as itself,
//! and leaves in its first turn. Nobody reads what it leaves without. Only what
//! decides a branch in a loop, or is kept to decide one, asks by its own; an index
//! of a descriptor stays the wave's, for one handle serves all its lanes. Behind
//! such a branch a helper may have another index than the live lanes, which were
//! proved to have one: there the handle is each lane's own.

use super::super::super::Options;
use crate::clean::{Body, Clean, Def, Op, Scalar, Stage, Stmt, Ty, Value};
use crate::edit::{Edit, each_line};
use crate::uniform::{for_all, uniform};
use crate::hash::Map as HashMap;

pub(in super::super) fn run(p: &mut Clean, options: &Options) -> bool {
    if !options.faults.helpers_get_nothing || !matches!(p.stage, Stage::Pixel { .. }) || p.helpers_count {
        return false;
    }
    let mut turns = Turns { bodies: vec![false; p.bodies.len()], values: vec![false; p.values.len()] };
    turns.walk(p, p.main, false);
    if !turns.values.iter().zip(&p.values).any(|(&inside, d)| inside && own(d).is_some()) {
        return false;
    }
    let asked = asked(p, &turns);
    let changed = each_line(p, |e, line| {
        if !turns.bodies[e.body] {
            return false;
        }
        let v = match line {
            Stmt::If { when, .. } => when,
            Stmt::Set(j, v) if asked[j.0 as usize] => v,
            _ => return false,
        };
        let mut decides = Decides { turns: &turns, helper: None, known: HashMap::default(), line: *v };
        let new = decides.by_itself(e, *v);
        std::mem::replace(v, new) != new
    });
    if changed {
        uniform(p);
        for v in (0..turns.values.len()).filter(|&v| turns.values[v]).map(|v| Value(v as u32)) {
            if let Op::Access(_) = p.def(v).op {
                for_all(p, v);
            }
        }
    }
    changed
}

/// What stands in a loop.
struct Turns {
    bodies: Vec<bool>,
    values: Vec<bool>,
}

impl Turns {
    fn walk(&mut self, p: &Clean, b: Body, inside: bool) {
        self.bodies[b.0 as usize] = inside;
        for &s in p.body(b) {
            match s {
                Stmt::Let(v) | Stmt::Do(v) => self.values[v.0 as usize] = inside,
                Stmt::If { then, other, .. } => [then, other].into_iter().for_each(|b| self.walk(p, b, inside)),
                Stmt::Loop { body, .. } => self.walk(p, body, true),
                _ => {}
            }
        }
    }
}

/// The joins that a branch in a loop hangs on, and no descriptor: those have to
/// stay one for the wave.
fn asked(p: &Clean, turns: &Turns) -> Vec<bool> {
    let branches = p.bodies.iter().zip(&turns.bodies).filter(|(_, inside)| **inside).flat_map(|(lines, _)| lines);
    let branches = branches.filter_map(|s| if let Stmt::If { when, .. } = s { Some(*when) } else { None });
    let samplers = p.accesses.iter().filter_map(|a| a.sampling()).map(|how| how.sampler);
    let indices = p.accesses.iter().filter_map(|a| a.on).chain(samplers).filter_map(|on| on.index);
    let (asked, named) = (behind(p, branches.collect()), behind(p, indices.collect()));
    asked.iter().zip(named).map(|(&asked, named)| asked && !named).collect()
}

/// The joins that the values `open` hang on, one that hangs on another too.
fn behind(p: &Clean, mut open: Vec<Value>) -> Vec<bool> {
    let mut behind = vec![false; p.joins.len()];
    let mut seen = vec![false; p.values.len()];
    while let Some(v) = open.pop() {
        if std::mem::replace(&mut seen[v.0 as usize], true) {
            continue;
        }
        let d = p.def(v);
        if let Op::Join(j) = d.op
            && !std::mem::replace(&mut behind[j.0 as usize], true)
        {
            open.extend(p.bodies.iter().flatten().filter_map(|s| if let Stmt::Set(to, v) = s { (*to == j).then_some(*v) } else { None }));
        }
        if d.op.pure() {
            open.extend(d.args.iter().filter(|&&a| a != Value::NONE));
        }
    }
    behind
}

/// What a lane alone in its wave would get.
enum Own {
    Its(Value),
    Yes,
}

fn own(d: &Def) -> Option<Own> {
    match d.op {
        Op::FirstLane | Op::LaneAt | Op::AnyLane | Op::Reduce(_) => Some(Own::Its(d.args[0])),
        Op::IsFirstLane => Some(Own::Yes),
        _ => None,
    }
}

/// The making of one condition.
struct Decides<'a> {
    turns: &'a Turns,
    helper: Option<Value>,
    known: HashMap<Value, Value>,
    line: Value,
}

impl Decides<'_> {
    /// `v` with a helper lane's own values in it; `v` itself where the wave has
    /// no part in it.
    fn by_itself(&mut self, e: &mut Edit, v: Value) -> Value {
        if let Some(&new) = self.known.get(&v) {
            return new;
        }
        let d = *e.p.def(v);
        let new = match own(&d) {
            _ if !self.turns.values.get(v.0 as usize).is_some_and(|&inside| inside) => v,
            Some(own) => {
                let helper = self.helper(e);
                match own {
                    Own::Its(own) if d.ty.scalar != Scalar::Bool => e.make(Op::Select, d.ty, &[helper, own, v], self.line),
                    // For a condition that is `helper ? own : v`.
                    Own::Its(own) => {
                        let live = e.make(Op::BoolNot, Ty::BOOL, &[helper], self.line);
                        let of_wave = e.make(Op::BoolAnd, Ty::BOOL, &[live, v], self.line);
                        let own = e.make(Op::BoolAnd, Ty::BOOL, &[helper, own], self.line);
                        e.make(Op::BoolOr, Ty::BOOL, &[of_wave, own], self.line)
                    }
                    Own::Yes => e.make(Op::BoolOr, Ty::BOOL, &[helper, v], self.line),
                }
            }
            None if d.op.pure() => {
                let mut args = d.args;
                args.iter_mut().filter(|a| **a != Value::NONE).for_each(|a| *a = self.by_itself(e, *a));
                if args == d.args {
                    v
                } else {
                    let n = args.iter().take_while(|&&a| a != Value::NONE).count();
                    e.make(d.op, d.ty, &args[..n], v)
                }
            }
            None => v,
        };
        self.known.insert(v, new);
        new
    }

    fn helper(&mut self, e: &mut Edit) -> Value {
        let place = e.p.def(self.line).place;
        let is = Def { op: Op::IsHelper, ty: Ty::BOOL, args: [Value::NONE; 4], uniform: false, precise: false, place };
        *self.helper.get_or_insert_with(|| e.effect(is))
    }
}

#[cfg(test)]
#[path = "helpers_tests.rs"]
mod tests;
