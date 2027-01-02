//! Shifts. Past the last bit LLVM leaves one open; the clean program takes the
//! low bits of the count.

use crate::clean::{Clean, Def, Op, Scalar};
use crate::range;
use crate::rules::{A, B, Rule, Term, op, rewrite};
use crate::write::dxil::Options;

const COUNT: Term = Term::Op(Op::And, Some(Scalar::U32), &[B, Term::Bits(Scalar::U32, 31)]);
const COUNT_16: Term = Term::Op(Op::And, Some(Scalar::U16), &[B, Term::Bits(Scalar::U16, 15)]);

/// A count that is made has its mask also where it is never past 31: the card
/// takes the low bits by itself, so the driver drops it, and what it knows of the
/// count through it gives fewer registers and moves than none.
const fn shift(name: &'static str, from: Term, to: Term) -> Rule {
    Rule::new(name, from, to).when(|p, v| {
        let made = !matches!(p.def(v[1]).op, Op::Constant(_) | Op::And);
        made || range::top(p, v[1]) > 31
    })
}

const fn shift_16(name: &'static str, from: Term, to: Term) -> Rule {
    Rule::new(name, from, to).when(|p, v| range::top(p, v[1]) > 15).of_16_bits()
}

const TABLE: &[Rule] = &[
    shift("a << b", op(Op::ShiftLeft, &[A, B]), op(Op::ShiftLeft, &[A, COUNT])),
    shift("a >> b", op(Op::ShiftRight, &[A, B]), op(Op::ShiftRight, &[A, COUNT])),
    shift("signed a >> b", op(Op::ShiftRightSigned, &[A, B]), op(Op::ShiftRightSigned, &[A, COUNT])),
    shift_16("a << b, 16 bits", op(Op::ShiftLeft, &[A, B]), op(Op::ShiftLeft, &[A, COUNT_16])),
    shift_16("a >> b, 16 bits", op(Op::ShiftRight, &[A, B]), op(Op::ShiftRight, &[A, COUNT_16])),
    shift_16("signed a >> b, 16 bits", op(Op::ShiftRightSigned, &[A, B]), op(Op::ShiftRightSigned, &[A, COUNT_16])),
];

pub(super) fn run(p: &mut Clean, _: &Options) -> bool {
    rewrite(p, &[TABLE])
}

pub(super) fn gone(p: &Clean, d: &Def, _: &Options) -> bool {
    let shifts = matches!(d.op, Op::ShiftLeft | Op::ShiftRight | Op::ShiftRightSigned);
    shifts && range::top(p, d.args[1]) >= d.ty.scalar.bits()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::tests::holds;

    #[test]
    fn a_shift_takes_the_low_bits_of_its_count() {
        holds(TABLE);
    }
}
