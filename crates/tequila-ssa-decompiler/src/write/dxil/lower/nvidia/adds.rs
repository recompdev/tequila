//! An addition to group memory of a number with its sign turned.
//!
//! The driver refuses the pipeline of a program that has one (`0x8007000E`),
//! however it is spelled: `0 - x`, `x * -1`, `~x + 1`, or a subtraction of `x`. It
//! takes the same program with `7 - x` or a constant there, and with the loop
//! that is written here: read, add, and put it back unless another lane was
//! faster.
//!
//! In each turn some lane of the group is done, so a lane takes no more turns
//! than the group has threads, far below the limit that `turns` gives the loop.

use super::super::super::Options;
use crate::clean::{Access, AccessId, Atomic, Body, Clean, Compare, Def, Join, Loop, Op, Stmt, Ty, Value, What};
use crate::edit::{Edit, each_line};

pub(in super::super) fn run(p: &mut Clean, options: &Options) -> bool {
    if !options.faults.negated_adds {
        return false;
    }
    let names = p.bodies.iter().flatten().filter_map(|s| if let Stmt::Loop { name, .. } = s { Some(name.0 + 1) } else { None });
    let mut name = names.max().unwrap_or(0);
    each_line(p, |e, line| {
        let (Stmt::Let(v) | Stmt::Do(v)) = *line else { return false };
        let Op::Access(id) = e.p.def(v).op else { return false };
        let a = *e.p.access(id);
        let What::Atomic { op, data, .. } = a.what else { return false };
        let turned = match op {
            Atomic::Sub => e.p.constant(data).is_none(),
            Atomic::Add => is_negated(e.p, data),
            _ => false,
        };
        if a.on.is_some() || !turned || e.p.ty(data).width != 1 {
            return false;
        }
        let old = exchanged(e, v, &a, if op == Atomic::Sub { Op::IntSub } else { Op::IntAdd }, data, Loop(name));
        name += 1;
        if matches!(line, Stmt::Do(_)) {
            e.drop_line();
        } else {
            let d = &mut e.p.values[v.0 as usize];
            (d.op, d.args, d.uniform) = (Op::Join(old), [Value::NONE; 4], false);
        }
        true
    })
}

fn is_negated(p: &Clean, v: Value) -> bool {
    let d = p.def(v);
    let is = |v: Value, k: u32| p.constant(v) == Some(k);
    let [a, b, ..] = d.args;
    let not = |v: Value| p.def(v).op == Op::Not;
    match d.op {
        Op::IntSub => is(a, 0),
        Op::IntMul => is(a, u32::MAX) || is(b, u32::MAX),
        Op::IntAdd => not(a) && is(b, 1) || not(b) && is(a, 1),
        Op::Bits => is_negated(p, a),
        _ => false,
    }
}

/// `op` of what is at the place of `a` and `data`; the join has the old number
/// behind the loop.
fn exchanged(e: &mut Edit, v: Value, a: &Access, op: Op, data: Value, name: Loop) -> Join {
    let ty = e.p.ty(data);
    let place = e.p.def(v).place;
    let line = |e: &mut Edit, op: Op, ty: Ty, args: &[Value]| {
        let mut all = [Value::NONE; 4];
        all[..args.len()].copy_from_slice(args);
        e.p.add(Def { op, ty, args: all, uniform: false, precise: false, place })
    };
    let access = |e: &mut Edit, what: What| {
        e.p.accesses.push(Access { what, ..*a });
        let id = AccessId(e.p.accesses.len() as u32 - 1);
        line(e, Op::Access(id), ty, &[])
    };
    e.p.joins.push(ty);
    let old = Join(e.p.joins.len() as u32 - 1);
    let first = access(e, What::Load { mask: 1, level: None });
    e.line(Stmt::Let(first));
    e.line(Stmt::Set(old, first));

    let had = line(e, Op::Join(old), ty, &[]);
    let new = line(e, op, ty, &[had, data]);
    let found = access(e, What::Atomic { op: Atomic::CompareSwap, data: new, against: Some(had) });
    let done = line(e, Op::Compare(Compare::IntEq), Ty::BOOL, &[found, had]);
    let leave = Body(e.p.bodies.len() as u32);
    e.p.bodies.extend([vec![Stmt::Break(name)], vec![]]);
    let turn = [had, new, found].map(Stmt::Let).into_iter().chain([
        Stmt::Set(old, found),
        Stmt::Let(done),
        Stmt::If { when: done, then: leave, other: Body(leave.0 + 1) },
    ]);
    let body = Body(e.p.bodies.len() as u32);
    e.p.bodies.push(turn.collect());
    e.line(Stmt::Loop { name, body });
    old
}

#[cfg(test)]
#[path = "adds_tests.rs"]
mod tests;
