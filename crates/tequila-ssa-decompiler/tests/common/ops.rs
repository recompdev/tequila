//! One program that computes many operations on many operands.

use crate::build::{Build, bytes, whole};
use tequila_ssa_decompiler::clean::*;

/// An operation on operands of these types.
#[derive(Debug, Clone, Copy)]
pub struct Case {
    pub op: Op,
    pub of: &'static [Scalar],
    pub to: Scalar,
}

pub const fn case(op: Op, of: &'static [Scalar], to: Scalar) -> Case {
    Case { op, of, to }
}

/// Threads of a group, one for each choice of operands.
pub const THREADS: u32 = 64;

/// Which word of the input holds operand `k` of choice `n` of a case.
pub fn place(case: usize, choices: usize, n: usize, k: usize) -> usize {
    (case * choices + n) * 3 + k
}

/// For each case and each of `choices` choices a word: the answer. The
/// operands are words of the input, a half in the low bits, a condition as 0
/// or not.
pub fn program(cases: &[Case], choices: usize) -> Clean {
    let mut b = Build::new([THREADS, 1, 1]);
    let list = b.resource(Class::Read, Shape::Bytes, Bound::Root { slot: 0 });
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 1 });
    let thread = b.input(Input::DispatchThread(0), Ty::U32);
    let (twelve, four, zero, one) = (b.u32(12), b.u32(4), b.u32(0), b.u32(1));
    let from = b.make(Op::IntMul, Ty::U32, &[thread, twelve]);
    let to = b.make(Op::IntMul, Ty::U32, &[thread, four]);
    for (n, case) in cases.iter().enumerate() {
        let args: Vec<Value> = (0..case.of.len())
            .map(|k| {
                let (s, at) = (case.of[k], bytes(from, 4 * place(n, choices, 0, k) as u32));
                if s.bits() == 32 {
                    return b.load(whole(list), at, Ty::one(s));
                }
                let word = b.load(whole(list), at, Ty::U32);
                match s {
                    Scalar::Bool => b.make(Op::Compare(Compare::IntNe), Ty::BOOL, &[word, zero]),
                    _ => b.make(Op::Half(0), Ty::one(s), &[word]),
                }
            })
            .collect();
        let answer = b.make(case.op, Ty::one(case.to), &args);
        let answer = match case.to {
            Scalar::Bool => b.make(Op::Select, Ty::U32, &[answer, one, zero]),
            s if s.bits() == 16 => {
                let short = if s == Scalar::F16 { b.make(Op::Bits, Ty::one(Scalar::U16), &[answer]) } else { answer };
                let none = b.constant(Scalar::U16, 0);
                b.make(Op::PackHalves, Ty::U32, &[short, none])
            }
            _ => answer,
        };
        b.store(whole(out), bytes(to, 4 * (n * choices) as u32), answer);
    }
    b.finish()
}

const F: Scalar = Scalar::F32;
const U: Scalar = Scalar::U32;
const H: Scalar = Scalar::F16;
const S: Scalar = Scalar::U16;
const B: Scalar = Scalar::Bool;

/// Whole numbers and bits: exact.
pub const WHOLE: &[Case] = &[
    case(Op::And, &[U, U], U),
    case(Op::Or, &[U, U], U),
    case(Op::Xor, &[U, U], U),
    case(Op::Not, &[U], U),
    case(Op::Select, &[B, U, U], U),
    case(Op::BoolAnd, &[B, B], B),
    case(Op::BoolOr, &[B, B], B),
    case(Op::BoolNot, &[B], B),
    case(Op::Compare(Compare::SignedLt), &[U, U], B),
    case(Op::Compare(Compare::SignedLe), &[U, U], B),
    case(Op::Compare(Compare::UnsignedLt), &[U, U], B),
    case(Op::Compare(Compare::UnsignedLe), &[U, U], B),
    case(Op::Compare(Compare::IntEq), &[U, U], B),
    case(Op::Compare(Compare::IntNe), &[U, U], B),
    case(Op::IntAdd, &[U, U], U),
    case(Op::IntSub, &[U, U], U),
    case(Op::IntMul, &[U, U], U),
    case(Op::UnsignedMul24, &[U, U], U),
    case(Op::SignedMul24, &[U, U], U),
    case(Op::UnsignedMulHigh, &[U, U], U),
    case(Op::SignedMulHigh, &[U, U], U),
    case(Op::ShiftLeft, &[U, U], U),
    case(Op::ShiftRight, &[U, U], U),
    case(Op::ShiftRightSigned, &[U, U], U),
    case(Op::UnsignedMin, &[U, U], U),
    case(Op::UnsignedMax, &[U, U], U),
    case(Op::SignedMin, &[U, U], U),
    case(Op::SignedMax, &[U, U], U),
    case(Op::SignedAbs, &[U], U),
    case(Op::UnsignedField, &[U, U, U], U),
    case(Op::SignedField, &[U, U, U], U),
    case(Op::SelectBits, &[U, U, U], U),
    case(Op::BitMask, &[U, U], U),
    case(Op::ReverseBits, &[U], U),
    case(Op::CountBits, &[U], U),
    case(Op::LowestBit, &[U], U),
    case(Op::LeadingZeros, &[U], U),
    case(Op::AddCarries, &[U, U], B),
    case(Op::SubBorrows, &[U, U], B),
    case(Op::ByteToFloat(0), &[U], F),
    case(Op::ByteToFloat(1), &[U], F),
    case(Op::ByteToFloat(2), &[U], F),
    case(Op::ByteToFloat(3), &[U], F),
    case(Op::Half(0), &[U], S),
    case(Op::Half(1), &[U], S),
    case(Op::PackHalves, &[S, S], U),
    case(Op::IntAdd, &[S, S], S),
    case(Op::IntSub, &[S, S], S),
    case(Op::IntMul, &[S, S], S),
    case(Op::ShiftLeft, &[S, S], S),
    case(Op::ShiftRight, &[S, S], S),
    case(Op::ShiftRightSigned, &[S, S], S),
    case(Op::UnsignedMin, &[S, S], S),
    case(Op::SignedMax, &[S, S], S),
    case(Op::Compare(Compare::SignedLt), &[S, S], B),
    case(Op::Compare(Compare::IntNe), &[S, S], B),
];

/// Divisions of whole numbers: exact, by anything but zero.
pub const DIVISIONS: &[Case] = &[
    case(Op::UnsignedDiv, &[U, U], U),
    case(Op::UnsignedRem, &[U, U], U),
    case(Op::SignedDiv, &[U, U], U),
    case(Op::SignedRem, &[U, U], U),
];

/// Questions about a float, NaN and infinities among them: exact.
pub const QUESTIONS: &[Case] = &[
    case(Op::Compare(Compare::FloatLt), &[F, F], B),
    case(Op::Compare(Compare::FloatLe), &[F, F], B),
    case(Op::Compare(Compare::FloatEq), &[F, F], B),
    case(Op::Compare(Compare::FloatNe), &[F, F], B),
    case(Op::Compare(Compare::FloatLtGt), &[F, F], B),
    case(Op::Compare(Compare::FloatOrdered), &[F, F], B),
    case(Op::Compare(Compare::FloatLt), &[H, H], B),
    case(Op::IS_NAN, &[F], B),
    case(Op::IS_INFINITE, &[F], B),
    case(Op::IS_FINITE, &[F], B),
    case(Op::IS_NORMAL, &[F], B),
    case(Op::IsClass(0x3FC), &[F], B),
    // Negative or no number; +infinity.
    case(Op::IsClass(0x01F), &[F], B),
    case(Op::IsClass(0x200), &[F], B),
];

/// Floats: nearly the same.
pub const FLOATS: &[Case] = &[
    case(Op::FloatAdd, &[F, F], F),
    case(Op::FloatMul, &[F, F], F),
    case(Op::FloatMulZero, &[F, F], F),
    case(Op::Fused, &[F, F, F], F),
    case(Op::MulAdd, &[F, F, F], F),
    case(Op::MulAddZero, &[F, F, F], F),
    case(Op::FloatNeg, &[F], F),
    case(Op::FloatAbs, &[F], F),
    case(Op::Saturate, &[F], F),
    case(Op::FloatMin, &[F, F], F),
    case(Op::FloatMax, &[F, F], F),
    case(Op::FloatMedian, &[F, F, F], F),
    case(Op::Reciprocal, &[F], F),
    case(Op::ReciprocalInteger, &[F], F),
    case(Op::ReciprocalRoot, &[F], F),
    case(Op::Root, &[F], F),
    case(Op::Log2, &[F], F),
    case(Op::Exp2, &[F], F),
    case(Op::SinTurns, &[F], F),
    case(Op::CosTurns, &[F], F),
    case(Op::Sin, &[F], F),
    case(Op::Cos, &[F], F),
    case(Op::Fraction, &[F], F),
    case(Op::Floor, &[F], F),
    case(Op::Ceil, &[F], F),
    case(Op::Truncate, &[F], F),
    case(Op::RoundEven, &[F], F),
    case(Op::ScaleExact(1), &[F], F),
    case(Op::ScaleExact(2), &[F], F),
    case(Op::ScaleExact(3), &[F], F),
    case(Op::CubeFace, &[F, F, F], F),
    case(Op::CubeS, &[F, F, F], F),
    case(Op::CubeT, &[F, F, F], F),
    case(Op::CubeMajor, &[F, F, F], F),
    // Of numbers that are not negative.
    case(Op::FloatToUnsigned, &[F], U),
    case(Op::FloatToSigned, &[F], U),
    case(Op::FloorToSigned, &[F], U),
    case(Op::PackUnorm16, &[F, F], U),
    case(Op::PackSnorm16, &[F, F], U),
    case(Op::ToHalf, &[F], H),
    case(Op::FromHalf, &[H], F),
    case(Op::FloatAdd, &[H, H], H),
    case(Op::FloatMul, &[H, H], H),
    case(Op::Fused, &[H, H, H], H),
    case(Op::FloatNeg, &[H], H),
    case(Op::FloatAbs, &[H], H),
    case(Op::Saturate, &[H], H),
    case(Op::FloatMin, &[H, H], H),
    case(Op::FloatMax, &[H, H], H),
    case(Op::FloatMedian, &[H, H, H], H),
    case(Op::Reciprocal, &[H], H),
    case(Op::ReciprocalRoot, &[H], H),
    case(Op::Root, &[H], H),
    case(Op::Exp2, &[H], H),
    case(Op::SinTurns, &[H], H),
    case(Op::CosTurns, &[H], H),
    case(Op::Truncate, &[H], H),
];

/// Words to floats, and a float that is no negative to a whole number.
pub const CONVERSIONS: &[Case] = &[
    case(Op::UnsignedToFloat, &[U], F),
    case(Op::SignedToFloat, &[U], F),
    case(Op::UnsignedToFloat, &[S], H),
    case(Op::SignedToFloat, &[S], F),
];
