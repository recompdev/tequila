//! `y + (y >= 0 ? -t : t)` with a `t` that is never below 0: the lower half of
//! an octahedron folded out, which stands in every program that unpacks a normal
//! of two numbers.
//!
//! It is `y` less `t` with the sign of `y`, and that is one bit: a card has an
//! operation for it. Of the choice a driver makes a question, a choice of the
//! sign, the sign and a sum for each of the two numbers.

use crate::clean::{Clean, Compare, Op, Scalar, Value};
use crate::rules::{A as Y, B as T, Rule, Term, condition, float, number, op, real, word};

const LESS: Term = float(Op::FloatNeg, &[T]);
const ABOVE: Term = condition(Op::Compare(Compare::FloatLe), &[real(0.0), Y]);
const BELOW: Term = condition(Op::Compare(Compare::FloatLt), &[Y, real(0.0)]);
const ONE: Term = float(Op::Select, &[ABOVE, LESS, T]);
const OTHER: Term = float(Op::Select, &[BELOW, T, LESS]);

const SIGN: Term = word(Op::And, &[word(Op::Bits, &[Y]), number(0x8000_0000)]);
const FOLDED: Term =
    op(Op::FloatAdd, &[Y, float(Op::FloatNeg, &[float(Op::Bits, &[word(Op::Or, &[SIGN, word(Op::Bits, &[T])])])])]);

const fn fold(from: Term) -> Rule {
    Rule::new("y - copysign(t, y)", from, FOLDED).when(fits)
}

/// Whether a value is a sum with a number that is not 0. Such a one is never -0,
/// which the question takes for a number above and the sign for one below.
fn never_minus_zero(p: &Clean, v: Value) -> bool {
    let d = p.def(v);
    if let Op::Constant(k) = d.op {
        return k != 1 << 31;
    }
    let number = |v: Value| p.constant(v).is_some_and(|k| f32::from_bits(k) != 0.0);
    match d.op {
        Op::FloatAdd => d.args[..2].iter().any(|&a| number(a)),
        Op::Fused | Op::FusedZero | Op::MulAdd | Op::MulAddZero => number(d.args[2]),
        _ => false,
    }
}

fn fits(p: &Clean, v: &[Value; 4]) -> bool {
    let [y, t, ..] = *v;
    let never_below = match p.def(t).op {
        Op::Constant(k) => k >> 31 == 0,
        Op::Saturate | Op::FloatAbs => true,
        _ => false,
    };
    p.ty(y).scalar == Scalar::F32 && never_minus_zero(p, y) && never_below
}

pub(super) const TABLE: &[Rule] = &[
    fold(op(Op::FloatAdd, &[ONE, Y])),
    fold(op(Op::FloatAdd, &[Y, ONE])),
    fold(op(Op::FloatAdd, &[OTHER, Y])),
    fold(op(Op::FloatAdd, &[Y, OTHER])),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::Build;
    use crate::clean::{Input, Ty};
    use crate::rules::{rewrite, tests::holds};

    #[test]
    fn a_fold_is_the_choice_of_its_sign() {
        holds(TABLE);
    }

    /// `y` as it comes may be -0, and `t` without a bound below 0.
    #[test]
    fn a_fold_asks_what_its_numbers_are() {
        let folds = |moved: bool, held: bool| {
            let mut b = Build::new([1; 3]);
            let [mut y, mut t] = [0, 1].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::F32));
            let (zero, one) = (b.f32(0.0), b.f32(-1.0));
            if moved {
                y = b.make(Op::FloatAdd, Ty::F32, &[y, one]);
            }
            if held {
                t = b.make(Op::Saturate, Ty::F32, &[t]);
            }
            let less = b.make(Op::FloatNeg, Ty::F32, &[t]);
            let above = b.make(Op::Compare(Compare::FloatLe), Ty::BOOL, &[zero, y]);
            let part = b.make(Op::Select, Ty::F32, &[above, less, t]);
            b.make(Op::FloatAdd, Ty::F32, &[part, y]);
            rewrite(&mut b.finish(), &[TABLE])
        };
        assert_eq!([folds(true, true), folds(false, true), folds(true, false)], [true, false, false]);
    }
}
