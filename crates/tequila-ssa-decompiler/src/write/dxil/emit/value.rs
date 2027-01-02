//! One rule for each operation DXIL has. What it has not, `lower` has put in
//! its words before; anything else is refused by name.

use super::{Emit, NOTHING, Parts};
use crate::clean::{Compare, Def, Input, Lanes, Op, Scalar, Stage, Value};
use crate::write::dxil::format::{Attr, Bin, Cast, Module, Pred, Ty, V};
use crate::write::dxil::{Refused, no_rule};

impl Emit<'_> {
    /// Component `n` of a value that is made, or needs no line.
    pub fn part(&mut self, v: Value, n: usize) -> V {
        let d = self.p.def(v);
        let m = &mut *self.o.m;
        match (d.op, d.ty.scalar) {
            (Op::Constant(bits), Scalar::Bool) => m.bool(bits != 0),
            (Op::Constant(bits), s) if s.is_float() => {
                let ty = component(m, s);
                m.float_const(ty, u64::from(bits))
            }
            (Op::Constant(bits), s) if s.bits() == 16 => {
                let ty = component(m, s);
                m.int_const(ty, i64::from(bits as u16 as i16))
            }
            (Op::Constant(bits), _) => m.i32(bits),
            (Op::Undefined, s) => zero(m, s),
            _ => {
                let made = self.made[v.0 as usize][n];
                debug_assert_ne!(made, NOTHING, "{v:?} is not made here");
                made
            }
        }
    }

    /// Makes the value a line names, or does its effect.
    pub fn define(&mut self, v: Value) -> Result<(), Refused> {
        let p = self.p;
        let d = p.def(v);
        let parts = match d.op {
            Op::Access(a) => self.access(d, p.access(a))?,
            Op::Proceed(_) | Op::Commit(_) | Op::Abort(_) | Op::Hit { .. } => self.ask(d)?,
            // On a way where nothing was stored in it yet.
            Op::Join(j) => {
                let s = d.ty.scalar;
                let of = component(self.o.m, s);
                let nobody = self.o.m.undef(of);
                self.held(j).map(|v| if v == nobody { zero(self.o.m, s) } else { v })
            }
            Op::GroupBarrier { meets: true } => [self.o.barrier(super::ops::Ops::GROUP_MEETS), NOTHING, NOTHING, NOTHING],
            Op::GroupBarrier { meets: false } => [self.o.barrier(super::ops::Ops::GROUP_SEEN), NOTHING, NOTHING, NOTHING],
            Op::DeviceBarrier => [self.o.barrier(super::ops::Ops::STORES_SEEN), NOTHING, NOTHING, NOTHING],
            Op::Vector => std::array::from_fn(|n| match d.args[n] {
                Value::NONE => NOTHING,
                a => self.part(a, 0),
            }),
            Op::Part(n) => [self.part(d.args[0], usize::from(n)), NOTHING, NOTHING, NOTHING],
            _ if let Some(parts) = self.interface(d) => parts,
            _ => {
                let mut parts: Parts = [NOTHING; 4];
                for (n, part) in parts.iter_mut().enumerate().take(usize::from(d.ty.width)) {
                    *part = self.operation(d, n)?;
                }
                parts
            }
        };
        self.made[v.0 as usize] = parts;
        Ok(())
    }

    /// Component `n` of an operation that works component by component. An
    /// operand of one component serves all of them.
    fn operation(&mut self, d: &Def, n: usize) -> Result<V, Refused> {
        let mut args = [NOTHING; 3];
        let count = d.args.iter().take_while(|&&v| v != Value::NONE).count();
        for (a, &v) in args.iter_mut().zip(&d.args[..count]) {
            *a = self.part(v, if self.p.ty(v).width == 1 { 0 } else { n });
        }
        let [a, b, c] = args;
        let to = component(self.o.m, d.ty.scalar);
        let of = if count == 0 { d.ty.scalar } else { self.p.ty(d.args[0]).scalar };
        if let Some(lanes) = d.op.lanes() {
            let made = match (lanes, self.p.stage) {
                (Lanes::Quad, Stage::Pixel { .. }) => self.between_pixels(d.op, of, to, a),
                _ => self.between_lanes(d.op, of, to, &args[..count]),
            };
            return made.map_or_else(|| no_rule(format!("the operation {:?}", d.op), d.place), Ok);
        }
        let by_name = self.says.fused_by_name && d.op == Op::Fused;
        let o = &mut self.o;
        if let Some((family, code)) = call(d.op) {
            // `fma`: the AMD driver splits `mad` in these stages.
            let code = if by_name { 47 } else { code };
            return match family.named(of) {
                Some(name) => Ok(o.op(name, to, Attr::ReadNone, code, &args[..count])),
                None => no_rule(format!("the operation {:?} on {of:?}", d.op), d.place),
            };
        }
        if let Some(bin) = instruction(d.op) {
            return Ok(o.m.bin(bin, a, b));
        }
        Ok(match d.op {
            Op::Bits if (of == Scalar::Bool) != (d.ty.scalar == Scalar::Bool) => {
                return no_rule("a condition as bits", d.place);
            }
            Op::Bits if of.is_float() == d.ty.scalar.is_float() => a,
            Op::Bits => o.m.cast(Cast::Bitcast, a, to),
            Op::Select => o.m.select(a, b, c),
            Op::Not | Op::BoolNot => {
                let ones = o.m.int_const(to, -1);
                o.m.bin(Bin::Xor, a, ones)
            }
            Op::Compare(how) => o.m.cmp(predicate(how), a, b),
            Op::UnsignedMulHigh | Op::SignedMulHigh => {
                let code = if d.op == Op::SignedMulHigh { 41 } else { 42 };
                let two = o.m.named_struct("dx.types.twoi32", vec![to; 2]);
                let both = o.op("dx.op.binaryWithTwoOuts.i32", two, Attr::ReadNone, code, &[a, b]);
                o.m.extract(both, 0)
            }
            // LLVM's own spelling of a sign that is turned.
            Op::FloatNeg => {
                let zero = o.m.float_const(to, 1 << (d.ty.scalar.bits() - 1));
                o.m.bin(Bin::Sub, zero, a)
            }
            Op::Reciprocal => {
                let one = o.m.float_const(to, if d.ty.scalar == Scalar::F16 { 0x3C00 } else { 0x3F80_0000 });
                o.m.bin(Bin::SDiv, one, a)
            }
            Op::UnsignedToFloat => o.m.cast(Cast::UiToFp, a, to),
            Op::SignedToFloat => o.m.cast(Cast::SiToFp, a, to),
            Op::FloatToUnsigned => o.m.cast(Cast::FpToUi, a, to),
            Op::FloatToSigned => o.m.cast(Cast::FpToSi, a, to),
            Op::ToHalf => o.m.cast(Cast::FpTrunc, a, to),
            Op::FromHalf => o.m.cast(Cast::FpExt, a, to),
            Op::Half(high) => {
                let sixteen = o.m.i32(16);
                let word = if high == 0 { a } else { o.m.bin(Bin::LShr, a, sixteen) };
                let short = o.m.int(16);
                let short = o.m.cast(Cast::Trunc, word, short);
                if d.ty.scalar == Scalar::F16 { o.m.cast(Cast::Bitcast, short, to) } else { short }
            }
            Op::PackHalves => {
                let [low, high] = [a, b].map(|x| o.m.cast(Cast::ZExt, x, to));
                let sixteen = o.m.i32(16);
                let high = o.m.bin(Bin::Shl, high, sixteen);
                o.m.bin(Bin::Or, low, high)
            }
            other => return no_rule(format!("the operation {other:?}"), d.place),
        })
    }

    /// Makes the inputs some line reads, in the block every line comes after.
    pub fn inputs(&mut self, read: &[Value]) -> Result<(), Refused> {
        let mut root = Vec::new();
        for &v in read {
            let d = self.p.def(v);
            let Op::Input(input) = d.op else { continue };
            let one = match input {
                Input::RootConstant { slot, word } => {
                    root.push((slot, word, v));
                    continue;
                }
                Input::DispatchThread(n) => self.numbered("dx.op.threadId.i32", 93, n),
                Input::GroupId(n) => self.numbered("dx.op.groupId.i32", 94, n),
                Input::ThreadInGroup(n) => self.numbered("dx.op.threadIdInGroup.i32", 95, n),
                Input::GroupIndex => {
                    self.o.op("dx.op.flattenedThreadIdInGroup.i32", self.o.t.i32, Attr::ReadNone, 96, &[])
                }
                _ => {
                    self.made[v.0 as usize][0] = self.parameter(input, d.ty.scalar);
                    continue;
                }
            };
            self.input(v, one)?;
        }
        root.sort_unstable();
        for of_slot in root.chunk_by(|a, b| a.0 == b.0) {
            let (slot, last, _) = of_slot[of_slot.len() - 1];
            let h = self.views.words(&mut self.o, self.host.root_constants(slot), u32::from(last) + 1);
            for of_row in of_slot.chunk_by(|a, b| a.1 / 4 == b.1 / 4) {
                let row = self.o.m.i32(u32::from(of_row[0].1 / 4));
                let row = self.o.constant_row(h, row, false);
                for &(_, word, v) in of_row {
                    let one = self.o.m.extract(row, u32::from(word % 4));
                    self.input(v, one)?;
                }
            }
        }
        Ok(())
    }

    fn numbered(&mut self, name: &'static str, code: u32, n: u8) -> V {
        let n = self.o.m.i32(u32::from(n));
        self.o.op(name, self.o.t.i32, Attr::ReadNone, code, &[n])
    }

    /// Keeps the word `one` as input `v`, in the type the program gives it.
    fn input(&mut self, v: Value, one: V) -> Result<(), Refused> {
        let d = self.p.def(v);
        self.made[v.0 as usize][0] = match d.ty.scalar {
            Scalar::U32 | Scalar::I32 => one,
            Scalar::F32 => self.o.as_float(one),
            _ => return no_rule("an input that is no word", d.place),
        };
        Ok(())
    }
}

/// The type of one component.
pub(super) fn component(m: &mut Module, s: Scalar) -> Ty {
    match s {
        Scalar::Bool => m.int(1),
        Scalar::U32 | Scalar::I32 => m.int(32),
        Scalar::U16 | Scalar::I16 => m.int(16),
        Scalar::F32 => m.float(),
        Scalar::F16 => m.half(),
    }
}

/// What a value nobody made reads as, since DXIL lets no line read one: 0, as
/// the text says.
pub(super) fn zero(m: &mut Module, s: Scalar) -> V {
    let ty = component(m, s);
    if s.is_float() { m.float_const(ty, 0) } else { m.int_const(ty, 0) }
}

/// The operation of LLVM on two operands that says all of `op`. No fast-math
/// flag goes with one: the driver fuses and reorders nothing here.
fn instruction(op: Op) -> Option<Bin> {
    Some(match op {
        Op::And | Op::BoolAnd => Bin::And,
        Op::Or | Op::BoolOr => Bin::Or,
        Op::Xor => Bin::Xor,
        Op::IntAdd | Op::FloatAdd => Bin::Add,
        Op::IntSub => Bin::Sub,
        Op::IntMul | Op::FloatMul => Bin::Mul,
        Op::UnsignedDiv => Bin::UDiv,
        Op::UnsignedRem => Bin::URem,
        Op::SignedDiv => Bin::SDiv,
        Op::SignedRem => Bin::SRem,
        Op::ShiftLeft => Bin::Shl,
        Op::ShiftRight => Bin::LShr,
        Op::ShiftRightSigned => Bin::AShr,
        _ => return None,
    })
}

/// The operation of DXIL that says all of `op`: its family and its number.
fn call(op: Op) -> Option<(Family, u32)> {
    use Family::*;
    Some(match op {
        Op::FloatAbs => (Unary, 6),
        Op::Saturate => (Unary, 7),
        Op::IS_NAN => (Special, 8),
        Op::IS_INFINITE => (Special, 9),
        Op::IS_FINITE => (Special, 10),
        Op::IS_NORMAL => (Special, 11),
        Op::Cos => (Unary, 12),
        Op::Sin => (Unary, 13),
        Op::Exp2 => (Unary, 21),
        Op::Fraction => (Unary, 22),
        Op::Log2 => (Unary, 23),
        Op::Root => (Unary, 24),
        Op::ReciprocalRoot => (Unary, 25),
        Op::RoundEven => (Unary, 26),
        Op::Floor => (Unary, 27),
        Op::Ceil => (Unary, 28),
        Op::Truncate => (Unary, 29),
        Op::ReverseBits => (Unary, 30),
        Op::CountBits => (Bits, 31),
        Op::LowestBit => (Bits, 32),
        Op::LeadingZeros => (Bits, 33),
        Op::FloatMax => (Binary, 35),
        Op::FloatMin => (Binary, 36),
        Op::SignedMax => (Binary, 37),
        Op::SignedMin => (Binary, 38),
        Op::UnsignedMax => (Binary, 39),
        Op::UnsignedMin => (Binary, 40),
        // `mad`: the driver may round once or twice.
        Op::Fused => (Tertiary, 46),
        _ => return None,
    })
}

/// The functions DXIL sorts its operations into, one for each type of the
/// operands.
#[derive(Clone, Copy)]
enum Family {
    Unary,
    Bits,
    Special,
    Binary,
    Tertiary,
}

impl Family {
    fn named(self, of: Scalar) -> Option<&'static str> {
        use Family::*;
        Some(match (self, of) {
            (Unary, Scalar::F32) => "dx.op.unary.f32",
            (Unary, Scalar::F16) => "dx.op.unary.f16",
            (Unary, Scalar::U32 | Scalar::I32) => "dx.op.unary.i32",
            (Bits, Scalar::U32 | Scalar::I32) => "dx.op.unaryBits.i32",
            (Special, Scalar::F32) => "dx.op.isSpecialFloat.f32",
            (Special, Scalar::F16) => "dx.op.isSpecialFloat.f16",
            (Binary, Scalar::F32) => "dx.op.binary.f32",
            (Binary, Scalar::F16) => "dx.op.binary.f16",
            (Binary, Scalar::U32 | Scalar::I32) => "dx.op.binary.i32",
            (Binary, Scalar::U16 | Scalar::I16) => "dx.op.binary.i16",
            (Tertiary, Scalar::F32) => "dx.op.tertiary.f32",
            (Tertiary, Scalar::F16) => "dx.op.tertiary.f16",
            _ => return None,
        })
    }
}

fn predicate(how: Compare) -> Pred {
    match how {
        Compare::FloatLt => Pred::Olt,
        Compare::FloatLe => Pred::Ole,
        Compare::FloatEq => Pred::Oeq,
        Compare::FloatNe => Pred::Une,
        Compare::FloatLtGt => Pred::One,
        Compare::FloatOrdered => Pred::Ord,
        Compare::SignedLt => Pred::Slt,
        Compare::SignedLe => Pred::Sle,
        Compare::UnsignedLt => Pred::IUlt,
        Compare::UnsignedLe => Pred::IUle,
        Compare::IntEq => Pred::Eq,
        Compare::IntNe => Pred::Ne,
    }
}
