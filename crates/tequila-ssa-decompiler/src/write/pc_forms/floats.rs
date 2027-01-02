//! Floats: what the console has as one instruction, as an author writes it.
//!
//! Where the plain form answers otherwise than the console:
//! - an angle of many turns loses its last bits in the product by two pi;
//! - a float outside the range of the whole number it becomes: the console
//!   holds it to the range, D3D12 leaves it to the card.

use crate::clean::{Clean, Op, Scalar, Value};
use crate::rules::{A, B, C, Rule, Term, float, number, op, real, word};

/// The factor the console's compiler writes in front of a sine: one turn is 1.
const PER_RADIAN: Term = Term::Bits(Scalar::F32, 0x3E22_F983);
const RADIANS: Term = float(Op::FloatMul, &[A, real(std::f32::consts::TAU)]);

/// The least of the largest of each two: the middle one, and with a NaN among
/// them the smallest of the others, as on the console. The form with two of each
/// has one operation less and does so for a NaN in one place alone.
const HIGH: Term = op(Op::FloatMax, &[A, B]);
const MEDIAN: Term =
    op(Op::FloatMin, &[HIGH, op(Op::FloatMin, &[op(Op::FloatMax, &[A, C]), op(Op::FloatMax, &[B, C])])]);

/// B and C are the ends of a range.
fn range(p: &Clean, v: &[Value; 4]) -> bool {
    let end = |v: Value| p.constant(v).map(f32::from_bits);
    matches!((end(v[1]), end(v[2])), (Some(low), Some(high)) if low <= high)
}

const CLAMP: Term = op(Op::FloatMin, &[HIGH, C]);

/// HLSL's `ldexp`.
const SCALED: Term = op(Op::FloatMul, &[A, op(Op::Exp2, &[float(Op::SignedToFloat, &[B])])]);

/// A power that is known has to be a float's; one that is not is trusted.
fn a_float_power(p: &Clean, v: &[Value; 4]) -> bool {
    p.constant(v[1]).is_none_or(|k| (-126..=127).contains(&(k as i32)))
}

const fn clamp(from: Term) -> Rule {
    Rule::new("clamp(a, b, c)", from, CLAMP).when(range)
}

/// A float in 0 to 1, or in -1 to 1, as the nearest of the whole numbers up to
/// `most`.
macro_rules! nearest {
    ($to:ident, $held:expr, $most:expr) => {
        word(Op::$to, &[float(Op::RoundEven, &[float(Op::FloatMul, &[$held, real($most)])])])
    };
}
macro_rules! signed_unit {
    ($x:ident) => {
        float(Op::FloatMin, &[float(Op::FloatMax, &[$x, real(-1.0)]), real(1.0)])
    };
}
macro_rules! snorm {
    ($x:ident) => {
        nearest!(FloatToSigned, signed_unit!($x), 32767.0)
    };
}
macro_rules! unorm {
    ($x:ident) => {
        nearest!(FloatToUnsigned, float(Op::Saturate, &[$x]), 65535.0)
    };
}

pub(super) const TABLE: &[Rule] = &[
    Rule::new("sin(a)", op(Op::SinTurns, &[op(Op::FloatMul, &[A, PER_RADIAN])]), op(Op::Sin, &[A])),
    Rule::new("sin(a)", op(Op::SinTurns, &[op(Op::FloatMul, &[PER_RADIAN, A])]), op(Op::Sin, &[A])),
    Rule::new("cos(a)", op(Op::CosTurns, &[op(Op::FloatMul, &[A, PER_RADIAN])]), op(Op::Cos, &[A])),
    Rule::new("cos(a)", op(Op::CosTurns, &[op(Op::FloatMul, &[PER_RADIAN, A])]), op(Op::Cos, &[A])),
    Rule::new("sin(a turns)", op(Op::SinTurns, &[A]), op(Op::Sin, &[RADIANS])),
    Rule::new("cos(a turns)", op(Op::CosTurns, &[A]), op(Op::Cos, &[RADIANS])),
    // The console's median of a range in any order of the operands.
    clamp(op(Op::FloatMedian, &[A, B, C])),
    clamp(op(Op::FloatMedian, &[A, C, B])),
    clamp(op(Op::FloatMedian, &[B, A, C])),
    clamp(op(Op::FloatMedian, &[C, A, B])),
    clamp(op(Op::FloatMedian, &[B, C, A])),
    clamp(op(Op::FloatMedian, &[C, B, A])),
    Rule::new("the median", op(Op::FloatMedian, &[A, B, C]), MEDIAN),
    Rule::new("1 / a, for a whole number", op(Op::ReciprocalInteger, &[A]), op(Op::Reciprocal, &[A])),
    Rule::new("a * 2^b", op(Op::ScaleByPower, &[A, B]), SCALED).when(a_float_power),
    Rule::new("a * 2", op(Op::ScaleExact(1), &[A]), op(Op::FloatMul, &[A, real(2.0)])),
    Rule::new("a * 4", op(Op::ScaleExact(2), &[A]), op(Op::FloatMul, &[A, real(4.0)])),
    Rule::new("a / 2", op(Op::ScaleExact(3), &[A]), op(Op::FloatMul, &[A, real(0.5)])),
    Rule::new("byte 0", op(Op::ByteToFloat(0), &[A]), op(Op::UnsignedToFloat, &[word(Op::And, &[A, number(255)])])),
    Rule::new(
        "byte 1",
        op(Op::ByteToFloat(1), &[A]),
        op(Op::UnsignedToFloat, &[word(Op::And, &[word(Op::ShiftRight, &[A, number(8)]), number(255)])]),
    ),
    Rule::new(
        "byte 2",
        op(Op::ByteToFloat(2), &[A]),
        op(Op::UnsignedToFloat, &[word(Op::And, &[word(Op::ShiftRight, &[A, number(16)]), number(255)])]),
    ),
    Rule::new(
        "byte 3",
        op(Op::ByteToFloat(3), &[A]),
        op(Op::UnsignedToFloat, &[word(Op::ShiftRight, &[A, number(24)])]),
    ),
    Rule::new("(int)floor(a)", op(Op::FloorToSigned, &[A]), op(Op::FloatToSigned, &[float(Op::Floor, &[A])])),
    Rule::new(
        "two unorm halves",
        op(Op::PackUnorm16, &[A, B]),
        op(Op::Or, &[unorm!(A), word(Op::ShiftLeft, &[unorm!(B), number(16)])]),
    ),
    Rule::new(
        "two snorm halves",
        op(Op::PackSnorm16, &[A, B]),
        op(Op::Or, &[word(Op::And, &[snorm!(A), number(0xFFFF)]), word(Op::ShiftLeft, &[snorm!(B), number(16)])]),
    ),
    // Halves.
    Rule::new("the median, 16 bits", op(Op::FloatMedian, &[A, B, C]), MEDIAN).of_16_bits(),
    // Two pi has too few digits as a half.
    Rule::new(
        "sin(a turns), 16 bits",
        op(Op::SinTurns, &[A]),
        op(Op::ToHalf, &[float(Op::SinTurns, &[float(Op::FromHalf, &[A])])]),
    )
    .of_16_bits(),
    Rule::new(
        "cos(a turns), 16 bits",
        op(Op::CosTurns, &[A]),
        op(Op::ToHalf, &[float(Op::CosTurns, &[float(Op::FromHalf, &[A])])]),
    )
    .of_16_bits(),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clean::Scalar::{F16, F32};
    use crate::rules::tests::{holds, near, side};

    #[test]
    fn plain_forms_come_near() {
        holds(TABLE);
    }

    #[test]
    fn a_median_passes_over_what_is_no_number() {
        let x = f32::NAN;
        // By hand: the middle of three, the smaller of two, the one there is.
        let cases = [
            ([1.0, 2.0, 5.0], 2.0),
            ([5.0, 1.0, 2.0], 2.0),
            ([2.0, 5.0, 1.0], 2.0),
            ([2.0, 2.0, 1.0], 2.0),
            ([x, 2.0, 5.0], 2.0),
            ([x, 5.0, 2.0], 2.0),
            ([5.0, x, 2.0], 2.0),
            ([2.0, x, 5.0], 2.0),
            ([5.0, 2.0, x], 2.0),
            ([2.0, 5.0, x], 2.0),
            ([x, x, 2.0], 2.0),
            ([x, 2.0, x], 2.0),
            ([2.0, x, x], 2.0),
            ([x, x, x], x),
        ];
        let half = |x: f32| match x {
            1.0 => 0x3C00,
            2.0 => 0x4000,
            5.0 => 0x4500,
            _ => 0x7E00,
        };
        for (of, is) in cases {
            for term in [&op(Op::FloatMedian, &[A, B, C]), &MEDIAN] {
                let made = side(term, F32, &of.map(|x| (F32, x.to_bits()))).1;
                assert!(near(f32::from_bits(made), is), "{of:?}");
                let made = side(term, F16, &of.map(|x| (F16, half(x)))).1;
                assert!(made == half(is) || is.is_nan() && made & 0x7FFF > 0x7C00, "{of:?} as halves: {made:x}");
            }
        }
    }
}
