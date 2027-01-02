//! An atomic that one lane does for its wave. The AMD driver gathers what the
//! lanes give to one address: it counts them, lets the first do the atomic and
//! hands each its part back. Where the program has done that itself, all of it
//! is made a second time, for one lane. An address that the driver takes for
//! another in each lane is left alone. The number of the lane from the first
//! that runs is one, and is 0 where a single lane runs.

use crate::clean::{Access, Address, Atomic, Body, Clean, Compare, Def, Offset, Op, Stmt, Ty, Value, What};
use crate::edit::each_line;
use crate::write::dxil::Options;

pub(super) fn run(p: &mut Clean, options: &Options) -> bool {
    if !options.gathers_atomics || !p.accesses.iter().any(|a| gathered(p, a)) {
        return false;
    }
    let alone = alone(p);
    if !alone.contains(&true) {
        return false;
    }
    each_line(p, |e, line| {
        let (Stmt::Let(v) | Stmt::Do(v)) = *line else { return false };
        let Op::Access(id) = e.p.def(v).op else { return false };
        let mut a = *e.p.access(id);
        if !alone[e.body] || !gathered(e.p, &a) {
            return false;
        }
        let place = e.p.def(v).place;
        let whole = Def { op: Op::LaneIndex, ty: Ty::U32, args: [Value::NONE; 4], uniform: false, precise: false, place };
        let me = e.effect(whole);
        let first = e.effect(Def { op: Op::FirstLane, args: [me, Value::NONE, Value::NONE, Value::NONE], uniform: true, ..whole });
        let none = e.make(Op::IntSub, Ty::U32, &[me, first], v);
        match &mut a.at {
            Address::Bytes(Offset { value, .. }) => {
                *value = Some(value.map_or(none, |by| e.make(Op::IntAdd, Ty::U32, &[by, none], v)));
            }
            Address::Element { index, .. } => *index = e.make(Op::IntAdd, Ty::U32, &[*index, none], v),
            _ => return false,
        }
        e.p.accesses[id.0 as usize] = a;
        true
    })
}

/// An atomic the driver gathers: of a view, at one address for the wave, and
/// one whose parts make a whole.
fn gathered(p: &Clean, a: &Access) -> bool {
    let whole = matches!(a.what, What::Atomic { op, .. } if !matches!(op, Atomic::Swap | Atomic::CompareSwap));
    let one = |v: Value| p.def(v).uniform;
    whole
        && a.on.is_some()
        && match a.at {
            Address::Bytes(Offset { value, .. }) => value.is_none_or(one),
            Address::Element { index, .. } => one(index),
            _ => false,
        }
}

/// The bodies that one lane of a wave runs at the most: those under the
/// question whether the lane is the first, and all in them.
fn alone(p: &Clean) -> Vec<bool> {
    let mut alone = vec![false; p.bodies.len()];
    let mut within: Vec<Body> = Vec::new();
    for s in p.bodies.iter().flatten() {
        if let Stmt::If { when, then, .. } = *s
            && is_first(p, when)
        {
            within.push(then);
        }
    }
    while let Some(b) = within.pop() {
        if std::mem::replace(&mut alone[b.0 as usize], true) {
            continue;
        }
        for s in p.body(b) {
            match *s {
                Stmt::If { then, other, .. } => within.extend([then, other]),
                Stmt::Loop { body, .. } => within.push(body),
                _ => {}
            }
        }
    }
    alone
}

/// Whether `when` asks if the lane is the first, or the one a first lane named:
/// no two lanes have the same number, so one at the most says yes.
fn is_first(p: &Clean, when: Value) -> bool {
    let own = |v: Value| p.def(v).op == Op::LaneIndex;
    let first = |v: Value| p.def(v).op == Op::FirstLane && own(p.def(v).args[0]);
    let &Def { op, args: [a, b, ..], .. } = p.def(when);
    op == Op::IsFirstLane || op == Op::Compare(Compare::IntEq) && (first(a) && own(b) || first(b) && own(a))
}

#[cfg(test)]
#[path = "one_lane_tests.rs"]
mod tests;
