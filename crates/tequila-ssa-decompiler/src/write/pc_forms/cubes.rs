//! The face of a cube a direction goes through, and where. The four answers
//! ask the same questions; a driver asks them once.

use crate::clean::{Compare, Op};
use crate::rules::{A as X, B as Y, C as Z, Rule, Term, condition, float, number, op, real, word};

const SIZE_X: Term = float(Op::FloatAbs, &[X]);
const SIZE_Y: Term = float(Op::FloatAbs, &[Y]);
const SIZE_Z: Term = float(Op::FloatAbs, &[Z]);
const X_IN_Z: Term = condition(Op::Compare(Compare::FloatLe), &[SIZE_X, SIZE_Z]);
const Y_IN_Z: Term = condition(Op::Compare(Compare::FloatLe), &[SIZE_Y, SIZE_Z]);
/// z is the longest, and else y is.
const ON_Z: Term = condition(Op::BoolAnd, &[X_IN_Z, Y_IN_Z]);
const ON_Y: Term = condition(Op::Compare(Compare::FloatLe), &[SIZE_X, SIZE_Y]);

const LESS_X: Term = float(Op::FloatNeg, &[X]);

const fn pick(args: &'static [Term; 3]) -> Term {
    float(Op::Select, args)
}

const LONGEST: Term = pick(&[ON_Z, Z, pick(&[ON_Y, Y, X])]);
/// The face is the second of its axis.
const BELOW: Term = condition(Op::Compare(Compare::FloatLt), &[LONGEST, real(0.0)]);
const NOT_ON_X: Term = condition(Op::BoolOr, &[ON_Z, ON_Y]);
const ONLY_Y: Term = condition(Op::BoolAnd, &[ON_Y, condition(Op::BoolNot, &[ON_Z])]);

const SIGN: Term = number(0x8000_0000);
/// The sign that turns z on the faces of x and y, and x on those of z. Of a
/// choice between a number and its negative a driver makes one of a sign all the
/// same: here one is chosen for both coordinates, where each had two compares
/// of its own.
const TURN: Term = word(Op::And, &[word(Op::Bits, &[pick(&[NOT_ON_X, LONGEST, LESS_X])]), SIGN]);

pub(super) const TABLE: &[Rule] = &[
    Rule::new(
        "the face",
        op(Op::CubeFace, &[X, Y, Z]),
        float(
            Op::FloatAdd,
            &[pick(&[ON_Z, real(4.0), pick(&[ON_Y, real(2.0), real(0.0)])]), pick(&[BELOW, real(1.0), real(0.0)])],
        ),
    ),
    Rule::new(
        "s",
        op(Op::CubeS, &[X, Y, Z]),
        float(
            Op::Bits,
            &[word(Op::Xor, &[word(Op::Bits, &[pick(&[NOT_ON_X, X, Z])]), word(Op::Select, &[ONLY_Y, number(0), TURN])])],
        ),
    ),
    Rule::new(
        "t",
        op(Op::CubeT, &[X, Y, Z]),
        float(
            Op::Bits,
            &[word(Op::Xor, &[word(Op::Bits, &[pick(&[ONLY_Y, Z, Y])]), word(Op::Select, &[ONLY_Y, TURN, SIGN])])],
        ),
    ),
    Rule::new("twice the longest", op(Op::CubeMajor, &[X, Y, Z]), float(Op::FloatMul, &[LONGEST, real(2.0)])),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::tests::holds;

    #[test]
    fn faces_and_coordinates() {
        holds(TABLE);
    }
}
