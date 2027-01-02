//! Whole numbers: fields, masks, carries, 24-bit products. Exact for every
//! operand. Offsets and counts use their low five bits.

use crate::clean::{Clean, Compare, Op, Value};
use crate::rules::{A, B, C, Rule, Term, number, op, word};

/// Offset and count of a field, where both are known.
fn place(p: &Clean, v: &[Value; 4]) -> Option<(u32, u32)> {
    Some((p.constant(v[1])? & 31, p.constant(v[2])? & 31))
}

const ONE: Term = number(1);

// A field of C bits from bit B on, and the place of its left end from the top.
const ABOVE: Term = word(Op::ShiftLeft, &[ONE, C]);
const SIGN: Term = word(Op::ShiftRight, &[ABOVE, ONE]);
const FIELD: Term = word(Op::And, &[word(Op::ShiftRightSigned, &[A, B]), word(Op::IntSub, &[ABOVE, ONE])]);
const FROM_TOP: Term = word(Op::IntSub, &[number(32), word(Op::And, &[C, number(31)])]);
const TO_TOP: Term = word(Op::IntSub, &[FROM_TOP, word(Op::And, &[B, number(31)])]);

const LOW_24: u32 = 0xFF_FFFF;

pub(super) const TABLE: &[Rule] = &[
    Rule::new("a field up to the top bit", op(Op::UnsignedField, &[A, B, C]), op(Op::ShiftRight, &[A, B]))
        .when(|p, v| place(p, v).is_some_and(|(offset, count)| offset + count == 32)),
    Rule::new(
        "a field",
        op(Op::UnsignedField, &[A, B, C]),
        op(Op::And, &[word(Op::ShiftRight, &[A, B]), word(Op::IntSub, &[ABOVE, ONE])]),
    ),
    Rule::new(
        "a signed field at a known place",
        op(Op::SignedField, &[A, B, C]),
        op(Op::ShiftRightSigned, &[word(Op::ShiftLeft, &[A, TO_TOP]), FROM_TOP]),
    )
    .when(|p, v| place(p, v).is_some_and(|(offset, count)| count != 0 && offset + count <= 32)),
    // The sign bit is flipped and taken away again: a count of 0 needs no
    // question.
    Rule::new("a signed field", op(Op::SignedField, &[A, B, C]), op(Op::IntSub, &[word(Op::Xor, &[FIELD, SIGN]), SIGN])),
    Rule::new(
        "the bits of b where the mask a is set, else of c",
        op(Op::SelectBits, &[A, B, C]),
        op(Op::Or, &[word(Op::And, &[A, B]), word(Op::And, &[word(Op::Not, &[A]), C])]),
    ),
    Rule::new(
        "a mask of a bits from bit b on",
        op(Op::BitMask, &[A, B]),
        op(Op::ShiftLeft, &[word(Op::IntSub, &[word(Op::ShiftLeft, &[ONE, A]), ONE]), B]),
    ),
    Rule::new(
        "a + b carries",
        op(Op::AddCarries, &[A, B]),
        op(Op::Compare(Compare::UnsignedLt), &[word(Op::IntAdd, &[A, B]), A]),
    ),
    Rule::new("a - b borrows", op(Op::SubBorrows, &[A, B]), op(Op::Compare(Compare::UnsignedLt), &[A, B])),
    Rule::new("abs(a)", op(Op::SignedAbs, &[A]), op(Op::SignedMax, &[A, word(Op::IntSub, &[number(0), A])])),
    // The masks stay where an operand is known to be small: with them the
    // driver takes the short product.
    Rule::new(
        "a * b, 24 bits",
        op(Op::UnsignedMul24, &[A, B]),
        op(Op::IntMul, &[word(Op::And, &[A, number(LOW_24)]), word(Op::And, &[B, number(LOW_24)])]),
    ),
    Rule::new(
        "a * b, 24 bits signed",
        op(Op::SignedMul24, &[A, B]),
        op(
            Op::IntMul,
            &[
                word(Op::ShiftRightSigned, &[word(Op::ShiftLeft, &[A, number(8)]), number(8)]),
                word(Op::ShiftRightSigned, &[word(Op::ShiftLeft, &[B, number(8)]), number(8)]),
            ],
        ),
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::tests::holds;

    #[test]
    fn whole_numbers_are_exact() {
        holds(TABLE);
    }
}
