//! Values as plain operations, each the one its name says: nothing is folded
//! into a function of the language, and every operand has the type it is read
//! as. Without this HLSL picks a type itself, for a bare number most of all.

use super::super::expr::{ATOM, Text};
pub(super) use super::super::expr::UNARY;
use super::super::*;
use super::Pc;
use crate::clean::{Compare, Input, Scan};

pub(super) fn constant(bits: u32, s: Scalar) -> String {
    match s {
        Scalar::Bool => (bits != 0).to_string(),
        Scalar::U32 => format!("{bits}u"),
        Scalar::I32 => format!("asint({bits}u)"),
        Scalar::F32 => {
            let f = f32::from_bits(bits);
            if !f.is_finite() || f.is_subnormal() || f.is_sign_negative() && f == 0.0 {
                return format!("asfloat({bits}u)");
            }
            if f < 0.0 { format!("({f:?}f)") } else { format!("{f:?}f") }
        }
        Scalar::U16 => format!("uint16_t({}u)", bits & 0xFFFF),
        Scalar::I16 => format!("asint16(uint16_t({}u))", bits & 0xFFFF),
        Scalar::F16 => format!("asfloat16(uint16_t({}u))", bits & 0xFFFF),
    }
}

/// `text` of `from` as `to`, bits unchanged; both have one size.
pub(super) fn same_bits(text: String, from: Scalar, to: Scalar) -> String {
    let name = match to {
        _ if from == to => return text,
        Scalar::F32 => "asfloat",
        Scalar::I32 => "asint",
        Scalar::F16 => "asfloat16",
        Scalar::U16 => "asuint16",
        Scalar::I16 => "asint16",
        _ => "asuint",
    };
    format!("{name}({text})")
}

pub(super) fn sign(s: Scalar, signed: bool) -> Scalar {
    match (s.bits() == 16, signed) {
        (true, true) => Scalar::I16,
        (true, false) => Scalar::U16,
        (false, true) => Scalar::I32,
        (false, false) => Scalar::U32,
    }
}

impl Writer<'_> {
    /// `v` with the bits of its components read as `of`, `width` of them.
    pub(in super::super) fn as_of(&self, v: Value, of: Scalar, width: u8) -> Result<String, Unwritten> {
        let ty = self.p.ty(v);
        let text = match self.p.constant(v) {
            Some(bits) if ty.width == 1 => constant(bits, of),
            _ => same_bits(self.text(v, UNARY)?, ty.scalar, of),
        };
        Ok(if ty.width == width { text } else { format!("({})({text})", type_name(Ty::of(of, width))) })
    }

    pub(in super::super) fn pc_expr(&self, pc: &Pc, v: Value) -> Text {
        let d = self.p.def(v);
        let (to, width) = (d.ty.scalar, d.ty.width);
        let [a, b, c, _] = d.args;
        let of = if a == Value::NONE { to } else { self.p.ty(a).scalar };
        // Operands and answer are of one type, and the answer has the bits of
        // the line's.
        let made = |text: String, of: Scalar| -> Text {
            Ok(if of == to { (text, UNARY + 1) } else { (same_bits(text, of, to), ATOM) })
        };
        let two = |sign: &str, of: Scalar| made(format!("{} {sign} {}", self.as_of(a, of, width)?, self.as_of(b, of, width)?), of);
        let call = |name: &str, of: Scalar| {
            let args = d.args.iter().filter(|&&x| x != Value::NONE).map(|&x| self.as_of(x, of, width));
            Ok::<_, Unwritten>(format!("{name}({})", args.collect::<Result<Vec<_>, _>>()?.join(", ")))
        };
        let same = |name: &str, of: Scalar| Ok((same_bits(call(name, of)?, of, to), ATOM));
        let one = |of: Scalar| self.as_of(a, of, width);
        let turned = |text: String| Ok((format!("({})({text})", type_name(d.ty)), UNARY));
        match d.op {
            Op::Constant(bits) => Ok((constant(bits, to), ATOM)),
            Op::Input(i @ Input::RootConstant { .. }) => Ok((same_bits(self.input(i)?, Scalar::U32, to), ATOM)),
            Op::Input(i) => {
                let text = self.input(i)?;
                let given = self.p.interface.input(i).map(|(n, _)| self.p.interface.inputs[usize::from(n)].ty.scalar);
                Ok(if to == Scalar::F16 && given == Some(Scalar::F32) { (format!("(float16_t){text}"), UNARY) } else { (text, ATOM) })
            }
            Op::Join(_) if pc.unset[v.0 as usize] => turned("0".into()),
            Op::Join(j) => Ok((join_name(j), ATOM)),
            Op::Undefined => turned("0".into()),
            Op::Vector => {
                let list: Vec<Value> = d.args.iter().copied().filter(|&x| x != Value::NONE).collect();
                self.pc_vector(&list)
            }
            Op::Part(k) if self.p.ty(a).width > 1 => Ok((format!("{}.{}", self.text(a, ATOM)?, ["x", "y", "z", "w"][usize::from(k)]), ATOM)),
            Op::Part(_) => self.named(a),
            Op::Bits if of != Scalar::Bool && to != Scalar::Bool => Ok((one(to)?, ATOM)),
            Op::Select => {
                let args = [self.as_of(a, Scalar::Bool, width)?, self.as_of(b, to, width)?, self.as_of(c, to, width)?];
                Ok((format!("select({})", args.join(", ")), ATOM))
            }
            Op::And => two("&", to),
            Op::Or => two("|", to),
            Op::Xor => two("^", to),
            Op::Not => Ok((format!("~{}", one(to)?), UNARY)),
            // `&&` and `||` would be branches.
            Op::BoolAnd => same("and", to),
            Op::BoolOr => same("or", to),
            Op::BoolNot => Ok((format!("!{}", one(to)?), UNARY)),
            Op::Compare(how) => {
                let (sign, of) = match how {
                    Compare::FloatLt => ("<", of),
                    Compare::FloatLe => ("<=", of),
                    Compare::FloatEq => ("==", of),
                    Compare::FloatNe => ("!=", of),
                    Compare::SignedLt => ("<", sign(of, true)),
                    Compare::SignedLe => ("<=", sign(of, true)),
                    Compare::UnsignedLt => ("<", sign(of, false)),
                    Compare::UnsignedLe => ("<=", sign(of, false)),
                    Compare::IntEq => ("==", of),
                    Compare::IntNe => ("!=", of),
                    // No sign of HLSL is false for a NaN here.
                    Compare::FloatLtGt | Compare::FloatOrdered => {
                        let (x, y) = (self.as_of(a, of, width)?, self.as_of(b, of, width)?);
                        return Ok((if how == Compare::FloatLtGt { format!("or({x} < {y}, {x} > {y})") } else { format!("and({x} == {x}, {y} == {y})") }, ATOM));
                    }
                };
                Ok((format!("{} {sign} {}", self.as_of(a, of, width)?, self.as_of(b, of, width)?), UNARY + 1))
            }
            Op::IS_NAN => Ok((format!("isnan({})", one(of)?), ATOM)),
            Op::IS_INFINITE => Ok((format!("isinf({})", one(of)?), ATOM)),
            Op::IS_FINITE => Ok((format!("isfinite({})", one(of)?), ATOM)),
            // The exponent is neither the first nor the last.
            Op::IS_NORMAL if of == Scalar::F32 => {
                Ok((format!("(asuint({}) & 0x7f800000u) - 0x00800000u < 0x7f000000u", one(of)?), UNARY + 1))
            }
            Op::IntAdd => two("+", to),
            Op::IntSub => two("-", to),
            Op::IntMul => two("*", to),
            Op::ShiftLeft => two("<<", to),
            Op::ShiftRight => two(">>", sign(to, false)),
            Op::ShiftRightSigned => two(">>", sign(to, true)),
            Op::UnsignedDiv => two("/", sign(to, false)),
            Op::UnsignedRem => two("%", sign(to, false)),
            Op::SignedDiv => two("/", sign(to, true)),
            Op::SignedRem => two("%", sign(to, true)),
            Op::UnsignedMin => same("min", sign(to, false)),
            Op::UnsignedMax => same("max", sign(to, false)),
            Op::SignedMin => same("min", sign(to, true)),
            Op::SignedMax => same("max", sign(to, true)),
            Op::UnsignedMulHigh | Op::SignedMulHigh => {
                let signed = d.op == Op::SignedMulHigh;
                let (wide, of) = (if signed { "int64_t" } else { "uint64_t" }, sign(to, signed));
                let [x, y] = [a, b].map(|x| self.as_of(x, of, 1));
                turned(format!("(({wide}){} * ({wide}){}) >> 32", x?, y?))
            }
            Op::ReverseBits => same("reversebits", Scalar::U32),
            Op::CountBits => same("countbits", Scalar::U32),
            Op::LowestBit => same("firstbitlow", Scalar::U32),
            // The language counts from the other end.
            Op::LeadingZeros => {
                let x = one(Scalar::U32)?;
                Ok((same_bits(format!("select({x} != 0u, 31u - firstbithigh({x}), 0xffffffffu)"), Scalar::U32, to), ATOM))
            }
            Op::FloatAdd => two("+", to),
            Op::FloatMul => two("*", to),
            Op::Fused => same("mad", to),
            Op::FloatNeg => Ok((format!("-{}", one(to)?), UNARY + 1)),
            Op::Reciprocal => Ok((format!("{} / {}", constant(if to == Scalar::F16 { 0x3C00 } else { 0x3F80_0000 }, to), one(to)?), UNARY + 1)),
            Op::FloatAbs => same("abs", to),
            Op::Saturate => same("saturate", to),
            Op::FloatMin => same("min", to),
            Op::FloatMax => same("max", to),
            Op::ReciprocalRoot => same("rsqrt", to),
            Op::Root => same("sqrt", to),
            Op::Log2 => same("log2", to),
            Op::Exp2 => same("exp2", to),
            Op::Sin => same("sin", to),
            Op::Cos => same("cos", to),
            Op::Fraction => same("frac", to),
            Op::Floor => same("floor", to),
            Op::Ceil => same("ceil", to),
            Op::Truncate => same("trunc", to),
            Op::RoundEven => same("round", to),
            Op::UnsignedToFloat => turned(one(sign(of, false))?),
            Op::SignedToFloat => turned(one(sign(of, true))?),
            Op::FloatToUnsigned | Op::FloatToSigned => {
                let whole = sign(to, d.op == Op::FloatToSigned);
                Ok((same_bits(format!("({})({})", type_name(Ty::of(whole, width)), one(of)?), whole, to), UNARY))
            }
            Op::ToHalf | Op::FromHalf => turned(one(of)?),
            Op::Half(high) => {
                let word = one(Scalar::U32)?;
                let word = if high == 0 { word } else { format!("({word} >> 16u)") };
                Ok((same_bits(format!("(uint16_t){word}"), Scalar::U16, to), UNARY))
            }
            Op::PackHalves => {
                let [low, high] = [a, b].map(|x| self.as_of(x, Scalar::U16, 1));
                made(format!("(uint){} | ((uint){} << 16u)", low?, high?), Scalar::U32)
            }
            Op::IsHelper => Ok(("IsHelperLane()".into(), ATOM)),
            Op::LaneIndex => Ok(("WaveGetLaneIndex()".into(), ATOM)),
            Op::IsFirstLane => Ok(("WaveIsFirstLane()".into(), ATOM)),
            Op::AnyLane => same("WaveActiveAnyTrue", of),
            Op::CountLanes => Ok((format!("WaveActiveCountBits({})", one(of)?), ATOM)),
            Op::CountBelow => Ok((format!("WavePrefixCountBits({})", one(of)?), ATOM)),
            Op::FirstLane => same("WaveReadLaneFirst", to),
            Op::LaneAt => Ok((format!("WaveReadLaneAt({}, {})", one(to)?, self.as_of(b, Scalar::U32, 1)?), ATOM)),
            Op::Ballot(word) => Ok((format!("WaveActiveBallot({}).{}", one(of)?, if word == 0 { "x" } else { "y" }), ATOM)),
            Op::LaneRuns => {
                let (lane, here) = (one(Scalar::U32)?, "WaveActiveBallot(true)");
                let word = if self.p.wave > 32 { format!("select({lane} < 32u, {here}.x, {here}.y)") } else { format!("{here}.x") };
                Ok((format!("({word} & (1u << ({lane} & 31u))) != 0u"), UNARY + 1))
            }
            Op::Reduce(how) | Op::ScanBelow(how) => {
                let below = matches!(d.op, Op::ScanBelow(_));
                let (name, of) = match how {
                    Scan::FloatAdd => ("Sum", to),
                    Scan::IntAdd => ("Sum", sign(to, false)),
                    Scan::FloatMin => ("Min", to),
                    Scan::FloatMax => ("Max", to),
                    Scan::UnsignedMin => ("Min", sign(to, false)),
                    Scan::UnsignedMax => ("Max", sign(to, false)),
                    Scan::SignedMin => ("Min", sign(to, true)),
                    Scan::SignedMax => ("Max", sign(to, true)),
                    Scan::And => ("BitAnd", sign(to, false)),
                    Scan::Or => ("BitOr", sign(to, false)),
                    Scan::Xor => ("BitXor", sign(to, false)),
                };
                if below && name != "Sum" {
                    return Err(Unwritten(format!("the operation {:?}", d.op)));
                }
                same(&format!("Wave{}{name}", if below { "Prefix" } else { "Active" }), of)
            }
            Op::CoarseDx => same("ddx_coarse", to),
            Op::CoarseDy => same("ddy_coarse", to),
            Op::FineDx => same("ddx_fine", to),
            Op::FineDy => same("ddy_fine", to),
            Op::QuadSwizzle(0xE4) => self.named(a),
            Op::QuadSwizzle(0xB1) => same("QuadReadAcrossX", to),
            Op::QuadSwizzle(0x4E) => same("QuadReadAcrossY", to),
            Op::QuadSwizzle(0x1B) => same("QuadReadAcrossDiagonal", to),
            Op::QuadSwizzle(k) if k % 0x55 == 0 => Ok((format!("QuadReadLaneAt({}, {}u)", one(to)?, k & 3), ATOM)),
            op => Err(Unwritten(format!("the operation {op:?}"))),
        }
    }

    pub(in super::super) fn pc_vector(&self, all: &[Value]) -> Text {
        if let [one] = all {
            return self.named(*one);
        }
        let of = self.p.ty(all[0]).scalar;
        let parts = all.iter().map(|&v| self.as_of(v, of, 1)).collect::<Result<Vec<_>, _>>()?;
        Ok((format!("{}({})", type_name(Ty::of(of, all.len() as u8)), parts.join(", ")), ATOM))
    }
}
