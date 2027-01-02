//! Differences over the quad in a compute program. The console's quad is four
//! lanes that follow each other, whatever the shape of the group; D3D12's is
//! 2x2 threads, which is another one in a group of more than one row. So the
//! lanes are read by number: the AMD driver makes the same quad reads of it.

use crate::clean::{Clean, Def, Op, Scalar, Stage, Stmt, Ty, Value};
use crate::edit::{Edit, each_line};
use crate::together::together;

/// Which lanes are taken from each other: `(me & keep) | or`, the first from
/// the second.
fn ends(op: Op) -> Option<[(u32, u32); 2]> {
    Some(match op {
        Op::CoarseDx => [(!3, 0), (!3, 1)],
        Op::CoarseDy => [(!3, 0), (!3, 2)],
        Op::FineDx => [(!1, 0), (!0, 1)],
        Op::FineDy => [(!2, 0), (!0, 2)],
        _ => return None,
    })
}

/// A lane outside the line has no value to show, for `held` asks where there is
/// one: there is then no difference.
pub(super) fn run(p: &mut Clean) -> bool {
    let Stage::Compute { threads } = p.stage else { return false };
    if !p.values.iter().any(|d| ends(d.op).is_some()) {
        return false;
    }
    let whole = together(p);
    let full = threads.iter().product::<u32>().is_multiple_of(4);
    let me = p.add(Def {
        op: Op::LaneIndex,
        ty: Ty::U32,
        args: [Value::NONE; 4],
        uniform: false,
        precise: false,
        place: u32::MAX,
    });
    let changed = each_line(p, |e, line| {
        let Stmt::Let(v) = *line else { return false };
        let d = *e.p.def(v);
        let Some(ends) = ends(d.op) else { return false };
        let runs = whole[v.0 as usize] && full;
        let lanes = ends.map(|end| lane(e, me, end, v));
        let [from, to] = lanes.map(|lane| ask(e, Op::LaneAt, d.ty, &[d.args[0], lane], v));
        let less = e.def(Op::FloatNeg, d.ty, &[from], v);
        let less = e.effect(less);
        let sum = e.def(Op::FloatAdd, d.ty, &[to, less], v);
        e.p.values[v.0 as usize] = if runs {
            sum
        } else {
            let sum = e.effect(sum);
            let [a, b] = lanes.map(|lane| ask(e, Op::LaneRuns, Ty::BOOL, &[lane], v));
            let on = e.make(Op::BoolAnd, Ty::BOOL, &[a, b], v);
            let zero = e.constant(d.ty.scalar, 0);
            e.def(Op::Select, d.ty, &[on, sum, zero], v)
        };
        true
    });
    if changed {
        p.bodies[p.main.0 as usize].insert(0, Stmt::Let(me));
    }
    changed
}

fn lane(e: &mut Edit, me: Value, (keep, or): (u32, u32), line: Value) -> Value {
    [(Op::And, keep, !0), (Op::Or, or, 0)].into_iter().fold(me, |lane, (op, k, nothing)| {
        if k == nothing {
            return lane;
        }
        let k = e.constant(Scalar::U32, k);
        e.make(op, Ty::U32, &[lane, k], line)
    })
}

/// A question about the lanes, which are not one for the wave.
fn ask(e: &mut Edit, op: Op, ty: Ty, args: &[Value], line: Value) -> Value {
    let mut all = [Value::NONE; 4];
    all[..args.len()].copy_from_slice(args);
    e.effect(Def { op, ty, args: all, uniform: false, ..*e.p.def(line) })
}

#[cfg(test)]
#[path = "quads_tests.rs"]
mod tests;
