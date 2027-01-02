//! The operations on one component: whole numbers to the bit, floats as the
//! nearest one to the exact answer.

use tequila_ssa_decompiler::clean::{Compare, Op, Scalar};

/// A half as a number.
pub fn from_half(bits: u32) -> f64 {
    let part = f64::from(bits & 0x3FF);
    let size = match bits >> 10 & 31 {
        0 => part * 2f64.powi(-24),
        31 if part == 0.0 => f64::INFINITY,
        31 => f64::NAN,
        e => (1024.0 + part) * 2f64.powi(e as i32 - 25),
    };
    if bits & 0x8000 == 0 { size } else { -size }
}

/// The nearest half, the even one of two.
pub fn to_half(x: f64) -> u32 {
    let sign = if x.is_sign_negative() { 0x8000 } else { 0 };
    let size = x.abs();
    if x.is_nan() {
        return 0x7E00;
    }
    if size >= 65520.0 {
        return sign | 0x7C00;
    }
    let e = ((size.to_bits() >> 52) as i32 - 1023).max(-14);
    let steps = (size * 2f64.powi(10 - e)).round_ties_even() as u32;
    // What passes 2047 steps carries into the exponent.
    let exponent = if steps < 1024 { 0 } else { (e + 14) as u32 };
    sign | ((exponent << 10) + steps)
}

/// The number that the bits of an `of` are.
pub fn number(of: Scalar, bits: u32) -> f64 {
    match of {
        Scalar::F16 => from_half(bits),
        _ => flushed(f32::from_bits(bits)).into(),
    }
}

/// Graphics processors take a float of 32 bits below the smallest normal one
/// for 0, and answer 0 for it.
fn flushed(x: f32) -> f32 {
    if x.is_subnormal() { 0f32.copysign(x) } else { x }
}

/// `x` as the bits of a `to`.
fn made(to: Scalar, x: f64) -> u32 {
    match to {
        Scalar::F16 => to_half(x),
        _ => flushed(x as f32).to_bits(),
    }
}

/// A sine or cosine of turns: exactly 0 where the curve crosses, which a
/// number in radians just misses.
pub fn wave(x: f64) -> f64 {
    if x.abs() < 1e-12 { 0.0 } else { x }
}

/// A minimum or a maximum: of a number and a NaN the number.
fn chosen(a: f64, b: f64, first: bool) -> f64 {
    if a.is_nan() || !b.is_nan() && !first { b } else { a }
}

fn class(of: Scalar, bits: u32) -> u16 {
    let (sign, quiet, largest) = match of {
        Scalar::F16 => (0x8000, 0x200, 0x7C00),
        _ => (1 << 31, 1 << 22, 0x7F80_0000),
    };
    let (minus, size) = (bits & sign != 0, bits & (sign - 1));
    let (below, above) = match size {
        _ if size > largest => return 1 << u16::from(size & quiet != 0),
        _ if size == largest => (2, 9),
        0 => (5, 6),
        _ if size & largest == 0 => (4, 7),
        _ => (3, 8),
    };
    1 << if minus { below } else { above }
}

/// Face, s, t and twice the major axis of a direction.
fn cube([x, y, z]: [f64; 3]) -> [f64; 4] {
    let turn = |v: f64, by: f64| if by < 0.0 { -v } else { v };
    let face = |first: f64, by: f64| if by < 0.0 { first + 1.0 } else { first };
    if z.abs() >= x.abs() && z.abs() >= y.abs() {
        [face(4.0, z), turn(x, z), -y, 2.0 * z]
    } else if y.abs() >= x.abs() {
        [face(2.0, y), x, turn(z, y), 2.0 * y]
    } else {
        [face(0.0, x), turn(-z, x), -y, 2.0 * x]
    }
}

/// The answer as bits, 1 for true; `None` for an operation that is no function
/// of numbers. `of` is the type of the first operand, `to` the answer's.
pub fn compute(op: Op, of: Scalar, to: Scalar, a: &[u32]) -> Option<u32> {
    let bits = of.bits();
    let mask = |x: u32| if to.bits() == 16 { x & 0xFFFF } else { x };
    let f = |n: usize| number(of, a[n]);
    let s = |n: usize| if bits == 16 { i32::from(a[n] as u16 as i16) } else { a[n] as i32 };
    let count = |n: usize| a[n] & if bits == 16 { 15 } else { 31 };
    let float = |x: f64| made(to, x);
    let is = u32::from;
    let mul_add = |zero_wins: bool| {
        if zero_wins && (f(0) == 0.0 || f(1) == 0.0) {
            return a[2];
        }
        match of {
            Scalar::F16 => float(f(0) * f(1) + f(2)),
            _ => flushed((f(0) as f32).mul_add(f(1) as f32, f(2) as f32)).to_bits(),
        }
    };
    let product = |zero_wins: bool| if zero_wins && (f(0) == 0.0 || f(1) == 0.0) { 0 } else { float(f(0) * f(1)) };
    let field = |n: u32| (1u32 << (n & 31)) - 1;
    let pack = |low: f64, most: f64| {
        let one = |n: usize| ((f(n).max(low).min(1.0) * most) as f32).round_ties_even() as i32 as u32 & 0xFFFF;
        one(0) | one(1) << 16
    };
    let turns = |n: usize| (f(n) - f(n).round_ties_even()) * std::f64::consts::TAU;
    Some(match op {
        Op::Constant(bits) => bits,
        Op::Bits => a[0],
        Op::Select => if a[0] != 0 { a[1] } else { a[2] },
        Op::And | Op::BoolAnd => a[0] & a[1],
        Op::Or | Op::BoolOr => a[0] | a[1],
        Op::Xor => a[0] ^ a[1],
        Op::Not => mask(!a[0]),
        Op::BoolNot => a[0] ^ 1,
        Op::Compare(how) => is(match how {
            Compare::FloatLt => f(0) < f(1),
            Compare::FloatLe => f(0) <= f(1),
            Compare::FloatEq => f(0) == f(1),
            Compare::FloatNe => f(0) != f(1),
            Compare::FloatLtGt => f(0) < f(1) || f(0) > f(1),
            Compare::FloatOrdered => !f(0).is_nan() && !f(1).is_nan(),
            Compare::SignedLt => s(0) < s(1),
            Compare::SignedLe => s(0) <= s(1),
            Compare::UnsignedLt => a[0] < a[1],
            Compare::UnsignedLe => a[0] <= a[1],
            Compare::IntEq => a[0] == a[1],
            Compare::IntNe => a[0] != a[1],
        }),
        Op::IsClass(set) => is(set & class(of, a[0]) != 0),
        Op::IntAdd => mask(a[0].wrapping_add(a[1])),
        Op::IntSub => mask(a[0].wrapping_sub(a[1])),
        Op::IntMul => mask(a[0].wrapping_mul(a[1])),
        Op::UnsignedMul24 => (a[0] & 0xFF_FFFF).wrapping_mul(a[1] & 0xFF_FFFF),
        Op::SignedMul24 => ((s(0) << 8) >> 8).wrapping_mul((s(1) << 8) >> 8) as u32,
        Op::UnsignedMulHigh => ((u64::from(a[0]) * u64::from(a[1])) >> 32) as u32,
        Op::SignedMulHigh => ((i64::from(s(0)) * i64::from(s(1))) >> 32) as u32,
        // Nobody divides by zero.
        Op::UnsignedDiv => return a[0].checked_div(a[1]),
        Op::UnsignedRem => return a[0].checked_rem(a[1]),
        Op::SignedDiv => return s(0).checked_div(s(1)).map(|x| x as u32),
        Op::SignedRem => return s(0).checked_rem(s(1)).map(|x| x as u32),
        Op::ShiftLeft => mask(a[0] << count(1)),
        Op::ShiftRight => a[0] >> count(1),
        Op::ShiftRightSigned => mask((s(0) >> count(1)) as u32),
        Op::UnsignedMin => a[0].min(a[1]),
        Op::UnsignedMax => a[0].max(a[1]),
        Op::SignedMin => mask(s(0).min(s(1)) as u32),
        Op::SignedMax => mask(s(0).max(s(1)) as u32),
        Op::SignedAbs => s(0).unsigned_abs(),
        Op::UnsignedField => a[0] >> count(1) & field(a[2]),
        Op::SignedField => {
            let n = a[2] & 31;
            let x = (s(0) >> count(1)) as u32 & field(n);
            if n != 0 && x >> (n - 1) == 1 { x | !field(n) } else { x }
        }
        Op::SelectBits => a[0] & a[1] | !a[0] & a[2],
        Op::BitMask => field(a[0]) << count(1),
        Op::ReverseBits => a[0].reverse_bits(),
        Op::CountBits => a[0].count_ones(),
        Op::LowestBit => if a[0] == 0 { u32::MAX } else { a[0].trailing_zeros() },
        Op::LeadingZeros => if a[0] == 0 { u32::MAX } else { a[0].leading_zeros() },
        Op::AddCarries => is(a[0].checked_add(a[1]).is_none()),
        Op::SubBorrows => is(a[0] < a[1]),
        Op::FloatNeg => a[0] ^ 1 << (bits - 1),
        Op::FloatAbs => a[0] & !(1 << (bits - 1)),
        Op::FloatAdd => float(f(0) + f(1)),
        Op::FloatMul => product(false),
        Op::FloatMulZero => product(true),
        Op::Fused => mul_add(false),
        Op::FusedZero => mul_add(true),
        Op::MulAdd => float(number(to, product(false)) + f(2)),
        Op::MulAddZero => float(number(to, product(true)) + f(2)),
        Op::Saturate => float(if f(0) > 0.0 { f(0).min(1.0) } else { 0.0 }),
        Op::FloatMin => float(chosen(f(0), f(1), f(0) < f(1))),
        Op::FloatMax => float(chosen(f(0), f(1), f(0) > f(1))),
        Op::FloatMedian => {
            let mut all = [f(0), f(1), f(2)];
            all.sort_by(f64::total_cmp);
            let least = all.into_iter().fold(f64::NAN, f64::min);
            float(if all.iter().any(|x| x.is_nan()) { least } else { all[1] })
        }
        Op::Reciprocal | Op::ReciprocalInteger => float(1.0 / f(0)),
        Op::ReciprocalRoot => float(1.0 / f(0).sqrt()),
        Op::Root => float(f(0).sqrt()),
        Op::Log2 => float(f(0).log2()),
        Op::Exp2 => float(f(0).exp2()),
        Op::ScaleByPower => float(f(0) * f64::from(a[1] as i32).exp2()),
        Op::SinTurns => float(wave(turns(0).sin())),
        Op::CosTurns => float(wave(turns(0).cos())),
        Op::Sin => float(f(0).sin()),
        Op::Cos => float(f(0).cos()),
        Op::Fraction => float(f(0) - f(0).floor()),
        Op::Floor => float(f(0).floor()),
        Op::Ceil => float(f(0).ceil()),
        Op::Truncate => float(f(0).trunc()),
        Op::RoundEven => float(f(0).round_ties_even()),
        Op::ScaleExact(n) => float(f(0) * [1.0, 2.0, 4.0, 0.5][usize::from(n)]),
        Op::CubeFace => float(cube([f(0), f(1), f(2)])[0]),
        Op::CubeS => float(cube([f(0), f(1), f(2)])[1]),
        Op::CubeT => float(cube([f(0), f(1), f(2)])[2]),
        Op::CubeMajor => float(cube([f(0), f(1), f(2)])[3]),
        Op::UnsignedToFloat => float(a[0].into()),
        Op::SignedToFloat => float(s(0).into()),
        Op::ByteToFloat(n) => float((a[0] >> (8 * n) & 255).into()),
        Op::FloatToUnsigned => (f(0) as u32).min(if to.bits() == 16 { 0xFFFF } else { u32::MAX }),
        Op::FloatToSigned if to.bits() == 16 => mask((f(0) as i32).clamp(-0x8000, 0x7FFF) as u32),
        Op::FloatToSigned => f(0) as i32 as u32,
        Op::FloorToSigned => f(0).floor() as i32 as u32,
        Op::ToHalf | Op::FromHalf => float(f(0)),
        Op::Half(n) => a[0] >> (16 * n) & 0xFFFF,
        Op::PackHalves => a[0] | a[1] << 16,
        Op::PackUnorm16 => pack(0.0, 65535.0),
        Op::PackSnorm16 => pack(-1.0, 32767.0),
        _ => return None,
    })
}
