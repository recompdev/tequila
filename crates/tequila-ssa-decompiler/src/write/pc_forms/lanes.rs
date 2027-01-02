//! Values of other lanes: a PC reads the lane of a number. What it reads of a
//! lane that does not run the line is anything; the console's programs count
//! on 0. So the lane is asked, unless the whole wave runs the line. The question
//! looks at a bit of a mask, and a number past the wave would find the bit of
//! another lane: where one may come, it is asked for too.
//!
//! A partner in the quad is another matter: the console reads its register
//! though it is elsewhere. `held` asks where the value is made; one that never
//! made it leaves the asker with its own.

use crate::clean::{Clean, Compare, Def, Op, Scalar, Stage, Stmt, Ty, Value};
use crate::edit::{Edit, each_line};
use crate::range;
use crate::together::together;

pub(super) fn run(p: &mut Clean) -> bool {
    if !p.values.iter().any(|d| gone(p, d) || matches!(d.op, Op::LaneAt)) {
        return false;
    }
    let whole = together(p);
    // Without groups any lane of a wave may be missing.
    let group = p.stage.threads().map_or(1, |threads| threads.iter().product::<u32>());
    let pixel = matches!(p.stage, Stage::Pixel { .. });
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
        // The lanes among which it looks: a whole wave has all of them.
        let (lane, among) = match d.op {
            Op::LaneSwizzle { and, or, xor } => {
                let keep = !31 | u32::from(and);
                (lane(e, me, Pattern { keep, or: or.into(), xor: xor.into() }, v), 32)
            }
            Op::QuadSwizzle(_) if pixel => return false,
            Op::QuadSwizzle(pairs) => (partner(e, me, pairs, v), 4),
            Op::LaneAt => match e.p.constant(d.args[1]) {
                Some(k) if k < u32::from(e.p.wave) => (d.args[1], e.p.wave.into()),
                _ => (d.args[1], u32::MAX),
            },
            _ => return false,
        };
        let runs = whole[v.0 as usize] && group % among == 0;
        if runs && d.op == Op::LaneAt {
            return false;
        }
        let args = [d.args[0], lane, Value::NONE, Value::NONE];
        let read = Def { op: Op::LaneAt, args, ..d };
        e.p.values[v.0 as usize] = if runs {
            read
        } else {
            let read = e.effect(read);
            let args = [lane, Value::NONE, Value::NONE, Value::NONE];
            let mut on = e.effect(Def { op: Op::LaneRuns, ty: Ty::BOOL, args, uniform: false, ..d });
            let wave = u32::from(e.p.wave);
            if range::top(e.p, lane) >= wave {
                let wave = e.constant(Scalar::U32, wave);
                let there = e.make(Op::Compare(Compare::UnsignedLt), Ty::BOOL, &[lane, wave], v);
                on = e.make(Op::BoolAnd, Ty::BOOL, &[there, on], v);
            }
            let none = if among == 4 { d.args[0] } else { e.constant(d.ty.scalar, 0) };
            Def { uniform: d.uniform, ..e.def(Op::Select, d.ty, &[on, read, none], v) }
        };
        true
    });
    // Its number is the same on every line.
    if changed {
        p.bodies[p.main.0 as usize].insert(0, Stmt::Let(me));
    }
    changed
}

/// The quad of a pixel is D3D12's own, helper lanes and all: its lanes are read
/// as such.
pub(super) fn gone(p: &Clean, d: &Def) -> bool {
    match d.op {
        Op::LaneSwizzle { .. } => true,
        Op::QuadSwizzle(_) => !matches!(p.stage, Stage::Pixel { .. }),
        _ => false,
    }
}

/// The lane `((me & keep) | or) ^ xor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pattern {
    keep: u32,
    or: u32,
    xor: u32,
}

fn lane(e: &mut Edit, me: Value, Pattern { keep, or, xor }: Pattern, line: Value) -> Value {
    [(Op::And, keep, !0), (Op::Or, or, 0), (Op::Xor, xor, 0)].into_iter().fold(me, |lane, (op, k, nothing)| {
        if k == nothing {
            return lane;
        }
        let k = e.constant(Scalar::U32, k);
        e.make(op, Ty::U32, &[lane, k], line)
    })
}

/// The lane of the quad that `pairs` names, two bits for each: a quad of a
/// compute program is four lanes that follow each other.
fn partner(e: &mut Edit, me: Value, pairs: u8, line: Value) -> Value {
    if let Some(pattern) = by_bits(pairs) {
        return lane(e, me, pattern, line);
    }
    let [three, others, one, all] = [3, !3, 1, pairs.into()].map(|k| e.constant(Scalar::U32, k));
    let own = e.make(Op::And, Ty::U32, &[me, three], line);
    let shift = e.make(Op::ShiftLeft, Ty::U32, &[own, one], line);
    let pair = e.make(Op::ShiftRight, Ty::U32, &[all, shift], line);
    let pair = e.make(Op::And, Ty::U32, &[pair, three], line);
    let first = e.make(Op::And, Ty::U32, &[me, others], line);
    e.make(Op::Or, Ty::U32, &[first, pair], line)
}

/// The pattern that does the same, where each bit of the partner's number is
/// made of the same bit of the lane's: along a row, along a column, across, or
/// one lane for all.
fn by_bits(pairs: u8) -> Option<Pattern> {
    let mut pattern = Pattern { keep: !0, or: 0, xor: 0 };
    let partner = |lane: u32| u32::from(pairs) >> (2 * lane) & 3;
    for bit in [1, 2] {
        let other = bit ^ 3;
        let of = |lane: u32| partner(lane) & bit;
        if of(0) != of(other) || of(bit) != of(3) {
            return None;
        }
        match (of(0) != 0, of(bit) != 0) {
            (false, true) => {}
            (true, false) => pattern.xor |= bit,
            (false, false) => pattern.keep &= !bit,
            (true, true) => pattern.or |= bit,
        }
    }
    Some(pattern)
}

#[cfg(test)]
#[path = "lanes_tests.rs"]
mod tests;
