//! `max(x * (1 / 32767), -1)`: what a unit that reads 16 bits with a sign makes
//! of them. The bound is there for one of the 65,536 words, -32768, which no
//! packer of a unit number writes and which is -1.00003 without it. It goes where
//! a number that near to -1 does the same.
//!
//! It stays where the word would make something else than a number beside it: no
//! number, in a root or a logarithm of what is not proved to be 0 or above; the
//! next whole number; the other answer to a question whether something is -1 or
//! 1, or is equal; and on the way to a position, which has one spelling in every
//! program.

use crate::clean::{Clean, Compare, Def, Join, Op, Scalar, Stmt, Value, each_line};
use crate::numbers::{Known, numbers};
use crate::uses;

const PART: f32 = 1.0 / 32767.0;

/// The number that `v` is the larger of, it and -1, if it is one of 16 bits.
fn bounded(p: &Clean, v: Value) -> Option<Value> {
    let d = p.def(v);
    let is = |v: Value, k: f32| p.constant(v) == Some(k.to_bits());
    let pair = |v: Value, k: f32| {
        let [a, b, ..] = p.def(v).args;
        if is(b, k) { Some(a) } else { is(a, k).then_some(b) }
    };
    if d.op != Op::FloatMax || d.ty.scalar != Scalar::F32 {
        return None;
    }
    let x = pair(v, -1.0)?;
    let whole = matches!(p.def(x).op, Op::FloatMulZero | Op::FloatMul).then(|| pair(x, PART))??;
    let word = (p.def(whole).op == Op::SignedToFloat).then(|| p.def(whole).args[0])?;
    let from = p.def(word);
    let bits = match from.op {
        Op::ShiftRightSigned => 32 - p.constant(from.args[1])?,
        Op::SignedField => p.constant(from.args[2])?,
        _ => return None,
    };
    (bits == 16).then_some(x)
}

/// Whether `d` tells -1.00003 from -1 in what it makes of its operands.
fn tells(p: &Clean, d: &Def, known: &Known) -> bool {
    match d.op {
        Op::Root | Op::ReciprocalRoot | Op::Log2 => !known.of(d.args[0]).never_below(),
        Op::Fraction | Op::Floor | Op::Ceil | Op::Truncate | Op::RoundEven => true,
        Op::Compare(Compare::FloatEq | Compare::FloatNe) => true,
        Op::Compare(_) => d.args[..2].iter().any(|&a| p.constant(a).is_some_and(|k| f32::from_bits(k).abs() == 1.0)),
        _ => false,
    }
}

/// The values that something is made of which tells the two apart.
fn told(p: &Clean, known: &Known) -> Vec<bool> {
    let sets = uses::sets(p);
    let mut work: Vec<Value> = Vec::new();
    each_line(p, p.main, &mut |s| {
        if let Stmt::Let(v) | Stmt::Do(v) = s
            && tells(p, p.def(v), known)
        {
            work.extend(p.def(v).args);
        }
    });
    let mut told = vec![false; p.values.len()];
    while let Some(v) = work.pop() {
        if v == Value::NONE || std::mem::replace(&mut told[v.0 as usize], true) {
            continue;
        }
        match p.def(v).op {
            Op::Access(_) => {}
            Op::Join(Join(j)) => work.extend(&sets[j as usize]),
            _ => work.extend(p.def(v).args),
        }
    }
    told
}

pub(super) fn run(p: &mut Clean) -> bool {
    let all: Vec<(usize, Def)> = (0..p.values.len())
        .filter_map(|n| {
            let x = bounded(p, Value(n as u32))?;
            let args = [x, Value::NONE, Value::NONE, Value::NONE];
            Some((n, Def { op: Op::Bits, args, ..p.values[n] }))
        })
        .collect();
    if all.is_empty() {
        return false;
    }
    // What the numbers are is asked of the program without the bounds.
    let was: Vec<Def> = all.iter().map(|&(n, without)| std::mem::replace(&mut p.values[n], without)).collect();
    let known = numbers(p);
    let (told, goes) = (told(p, &known), uses::goes(p, &known));
    let mut gone = false;
    for ((n, _), was) in all.into_iter().zip(was) {
        if told[n] || goes[n].place || goes[n].position {
            p.values[n] = was;
        } else {
            gone = true;
        }
    }
    gone
}

#[cfg(test)]
#[path = "norms_tests.rs"]
mod tests;
