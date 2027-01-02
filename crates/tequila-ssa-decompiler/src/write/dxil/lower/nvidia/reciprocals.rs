//! `1 / a` where the card is off in the last digits, and somebody would see it.
//!
//! D3D12 lets a reciprocal be one unit off in the last place and a division two
//! and a half. The console's own is the nearest one in the programs this was seen
//! in: `ceil(w * (1 / (w / 2)))` is 2 there and 3 on the card, a whole step for
//! one digit, and a picture gets squares of 4 by 4 pixels.
//!
//! So a reciprocal that is made whole soon after becomes the nearest one. With
//! `m` for the digits as whole numbers, `m(a) * m(1/a)` is a power of two for the
//! exact answer. The low 32 bits of that product say how far off this one is, in
//! steps of `m(a)`, and the nearest one is off by no more than half a step. Three
//! steps are enough for a division as far off as it may be.
//!
//! The divisions of whole numbers are right without it
//! (`write::pc_forms`, `division`).

use super::super::super::Options;
use crate::clean::{Clean, Compare, Def, Op, Scalar, Stmt, Ty, Value, each_line as each};
use crate::edit::{Edit, each_line};

/// The most operations between a reciprocal and the rounding: `ceil(w * r)` has
/// one. Behind more the last digit is as likely wrong on the console.
const FAR: u32 = 1;

const STEPS: u32 = 3;

/// The exponents a reciprocal is mended for, less one: past them it has, or may
/// step to, fewer digits than others.
const EXPONENTS: u32 = 251;

pub(in super::super) fn run(p: &mut Clean, options: &Options) -> bool {
    if !options.faults.reciprocals_off || !p.values.iter().any(|d| is_one(d)) {
        return false;
    }
    let readers = Readers::of(p);
    each_line(p, |e, line| {
        let &mut Stmt::Let(v) = line else { return false };
        let d = *e.p.def(v);
        if !is_one(&d) || !made_whole(e.p, &readers, v) {
            return false;
        }
        let near = e.make(d.op, d.ty, &[d.args[0]], v);
        e.p.values[v.0 as usize] = nearest(e, v, d.args[0], near);
        true
    })
}

fn is_one(d: &Def) -> bool {
    matches!(d.op, Op::Reciprocal | Op::ReciprocalInteger) && d.ty.scalar == Scalar::F32
}

/// The lines and joins that read each value; those that read each join.
struct Readers {
    lines: Vec<Vec<Value>>,
    joins: Vec<Vec<u32>>,
    of_join: Vec<Vec<Value>>,
}

impl Readers {
    fn of(p: &Clean) -> Self {
        let mut r = Readers {
            lines: vec![vec![]; p.values.len()],
            joins: vec![vec![]; p.values.len()],
            of_join: vec![vec![]; p.joins.len()],
        };
        each(p, p.main, &mut |s| match s {
            Stmt::Let(v) | Stmt::Do(v) => {
                let d = p.def(v);
                if let Op::Join(j) = d.op {
                    r.of_join[j.0 as usize].push(v);
                }
                d.args.iter().filter(|&&a| a != Value::NONE).for_each(|a| r.lines[a.0 as usize].push(v));
            }
            Stmt::Set(j, v) => r.joins[v.0 as usize].push(j.0),
            _ => {}
        });
        r
    }
}

/// Whether a rounding to a whole number reads `v` behind [`FAR`] operations or
/// fewer.
fn made_whole(p: &Clean, readers: &Readers, v: Value) -> bool {
    let mut open = vec![(v, 0)];
    // The nearest each value was found.
    let mut seen: Vec<Option<u32>> = vec![None; p.values.len()];
    while let Some((v, far)) = open.pop() {
        if seen[v.0 as usize].is_some_and(|before| before <= far) {
            continue;
        }
        seen[v.0 as usize] = Some(far);
        for &r in &readers.lines[v.0 as usize] {
            use Op::*;
            let more = match p.def(r).op {
                Fraction | Floor | Ceil | Truncate | RoundEven | FloatToUnsigned | FloatToSigned | FloorToSigned => return true,
                FloatMul | FloatMulZero | MulAdd | MulAddZero | Fused | FusedZero | FloatAdd | FloatMin | FloatMax => 1,
                Select | Bits | Vector | Part(_) | FirstLane | FloatNeg | FloatAbs | Saturate | ScaleExact(_) => 0,
                _ => continue,
            };
            if far + more <= FAR {
                open.push((r, far + more));
            }
        }
        for &j in &readers.joins[v.0 as usize] {
            open.extend(readers.of_join[j as usize].iter().map(|&r| (r, far)));
        }
    }
    false
}

/// `near`, a few digits off, moved to the nearest `1 / a`. A zero, what is no
/// number and an answer of fewer digits stay as they are.
fn nearest(e: &mut Edit, v: Value, a: Value, near: Value) -> Def {
    let width = e.p.ty(near).width;
    let words = Ty::of(Scalar::U32, width);
    let conditions = Ty::of(Scalar::Bool, width);
    let word = |e: &mut Edit, op, args: &[Value]| e.make(op, words, args, v);
    let [digits, first, zero, one] = [0x7F_FFFF, 0x80_0000, 0, 1].map(|k| e.constant(Scalar::U32, k));

    let of_a = e.make(Op::Bits, Ty::of(Scalar::U32, e.p.ty(a).width), &[a], v);
    let digits_of = |e: &mut Edit, bits| {
        let m = word(e, Op::And, &[bits, digits]);
        word(e, Op::Or, &[m, first])
    };
    let step = digits_of(e, of_a);
    let back = word(e, Op::IntSub, &[zero, step]);
    let mut bits = word(e, Op::Bits, &[near]);
    for _ in 0..STEPS {
        let own = digits_of(e, bits);
        let off = word(e, Op::IntMul, &[step, own]);
        let twice = word(e, Op::ShiftLeft, &[off, one]);
        let above = e.make(Op::Compare(Compare::SignedLt), conditions, &[step, twice], v);
        let below = e.make(Op::Compare(Compare::SignedLt), conditions, &[twice, back], v);
        let down = word(e, Op::Select, &[above, one, zero]);
        let up = word(e, Op::Select, &[below, one, zero]);
        bits = word(e, Op::IntSub, &[bits, down]);
        bits = word(e, Op::IntAdd, &[bits, up]);
    }

    let [at, mask, most] = [23, 0xFF, EXPONENTS].map(|k| e.constant(Scalar::U32, k));
    let exponent = word(e, Op::ShiftRight, &[of_a, at]);
    let exponent = word(e, Op::And, &[exponent, mask]);
    let exponent = word(e, Op::IntSub, &[exponent, one]);
    let whole = e.make(Op::Compare(Compare::UnsignedLt), conditions, &[exponent, most], v);
    let ty = e.p.ty(near);
    let mended = e.make(Op::Bits, ty, &[bits], v);
    e.def(Op::Select, ty, &[whole, mended, near], v)
}

#[cfg(test)]
#[path = "reciprocals_tests.rs"]
mod tests;
