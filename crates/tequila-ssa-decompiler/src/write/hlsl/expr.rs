//! Values as expressions.

use super::*;
use crate::clean::{Address, Input, Scan};

/// How tightly an expression binds: a smaller number stands without brackets
/// where a larger one is allowed.
pub(super) const ATOM: u8 = 0;
pub(super) const UNARY: u8 = 1;
pub(super) const MUL: u8 = 2;
pub(super) const ADD: u8 = 3;
pub(super) const SHIFT: u8 = 4;
pub(super) const LESS: u8 = 5;
pub(super) const EQUAL: u8 = 6;
pub(super) const AND: u8 = 7;
pub(super) const XOR: u8 = 8;
pub(super) const OR: u8 = 9;
pub(super) const BOTH: u8 = 10;
pub(super) const EITHER: u8 = 11;
pub(super) const CHOICE: u8 = 12;

pub(super) type Text = Result<(String, u8), Unwritten>;

/// The plain number that times `unit` gives the constant `bits`: what stood in
/// the source before the compiler folded the two.
fn plain(bits: u32, unit: f64) -> Option<f32> {
    let k = f64::from(f32::from_bits(bits));
    let short = |digits: usize| format!("{:.*e}", digits, k / unit).parse::<f64>().ok();
    let near = |x: f32| x.to_bits().abs_diff(bits) <= 1;
    let fits = |f: f64| f != 0.0 && (near((f * unit) as f32) || near(f as f32 * unit as f32));
    (0..=5).filter_map(short).find(|&f| fits(f)).map(|f| f as f32)
}

/// The factor of a sine whose operand in turns is `x * bits`.
fn radians(bits: u32) -> Option<f32> {
    plain(bits, 1.0 / std::f64::consts::TAU)
}

/// The number a half holds; `None` for what is written by its bits.
fn half(bits: u16) -> Option<f32> {
    let (exponent, rest) = (i32::from(bits >> 10 & 31), f32::from(bits & 0x3FF) / 1024.0);
    let sign = if bits >> 15 == 1 { -1.0 } else { 1.0 };
    match exponent {
        0 if bits == 0 => Some(0.0),
        0 | 31 => None,
        e => Some(sign * (1.0 + rest) * 2f32.powi(e - 15)),
    }
}

/// The integers without and with a sign that are as wide as `ty`.
fn bare(ty: Ty) -> &'static str {
    if matches!(ty.scalar, Scalar::U16 | Scalar::I16 | Scalar::F16) { "uint16_t" } else { "uint" }
}

pub(super) fn signed(ty: Ty) -> &'static str {
    &bare(ty)[1..]
}

impl Writer<'_> {
    /// The value where at most `loose` may stand without brackets.
    pub(super) fn text(&self, v: Value, loose: u8) -> Result<String, Unwritten> {
        let (t, own) = self.named(v)?;
        Ok(if own > loose { format!("({t})") } else { t })
    }

    /// Its name, or the expression where it has none.
    pub(super) fn named(&self, v: Value) -> Text {
        if let Some(n) = self.name.get(&v) {
            return Ok((n.clone(), ATOM));
        }
        self.expr(v)
    }

    pub(super) fn constant(bits: u32, s: Scalar) -> String {
        match s {
            Scalar::Bool => (bits != 0).to_string(),
            Scalar::U32 if bits < 1 << 16 => bits.to_string(),
            Scalar::U32 => format!("0x{bits:x}"),
            Scalar::I32 => (bits as i32).to_string(),
            Scalar::F32 => {
                let f = f32::from_bits(bits);
                if !f.is_finite() || f.is_subnormal() || bits == 0x8000_0000 {
                    return format!("asfloat(0x{bits:x}u)");
                }
                let t = format!("{f:?}");
                if f < 0.0 { format!("({t})") } else { t }
            }
            Scalar::U16 => format!("(uint16_t){bits}"),
            Scalar::I16 => format!("(int16_t){}", bits as i16),
            Scalar::F16 => match half(bits as u16) {
                Some(f) => format!("float16_t({f:?})"),
                None => format!("asfloat16((uint16_t)0x{bits:x})"),
            },
        }
    }

    fn call(&self, name: &str, args: &[Value]) -> Text {
        let args = args.iter().map(|&a| self.text(a, CHOICE)).collect::<Result<Vec<_>, _>>()?;
        Ok((format!("{name}({})", args.join(", ")), ATOM))
    }

    fn two(&self, op: &str, own: u8, a: Value, b: Value) -> Text {
        // The right operand binds one step tighter: `a - (b - c)`.
        Ok((format!("{} {op} {}", self.text(a, own)?, self.text(b, own - 1)?), own))
    }

    /// The operand of a negation, for a sum to be written as a difference.
    fn negated(&self, v: Value) -> Option<Value> {
        let d = self.p.def(v);
        (d.op == Op::FloatNeg && !self.name.contains_key(&v)).then_some(d.args[0])
    }

    /// `a * b`, or the quotient it was made from.
    fn product(&self, a: Value, b: Value) -> Text {
        if let Some(t) = self.call_of(a, b)? {
            return Ok(t);
        }
        let below = |v: Value| {
            let d = self.p.def(v);
            (d.op == Op::Reciprocal && !self.name.contains_key(&v)).then_some(d.args[0])
        };
        match (below(a), below(b)) {
            (_, Some(y)) => self.two("/", MUL, a, y),
            (Some(y), _) => self.two("/", MUL, b, y),
            _ => self.two("*", MUL, a, b),
        }
    }

    /// A sum of at least two products, not in a variable of its own.
    fn products(&self, v: Value) -> bool {
        let here = |v: Value| (!self.name.contains_key(&v)).then(|| self.p.def(v));
        here(v).is_some_and(|d| {
            matches!(d.op, Op::Fused | Op::FusedZero)
                && here(d.args[2])
                    .is_some_and(|c| matches!(c.op, Op::Fused | Op::FusedZero | Op::FloatMul | Op::FloatMulZero))
        })
    }

    /// The end of `end - start`, where `d` is that.
    fn less(&self, d: Value, start: Value) -> Option<Value> {
        let x = self.p.def(d);
        let [a, b, ..] = x.args;
        if x.op != Op::FloatAdd || self.name.contains_key(&d) {
            return None;
        }
        if self.negated(b) == Some(start) {
            return Some(a);
        }
        if self.negated(a) == Some(start) {
            return Some(b);
        }
        let opposite = |v: Value| self.p.constant(v).zip(self.p.constant(start)).is_some_and(|(x, y)| x == y ^ 1 << 31);
        if opposite(b) {
            return Some(a);
        }
        opposite(a).then_some(b)
    }

    /// `2^v`, which stands for `pow` and `exp` too.
    fn power(&self, v: Value) -> Text {
        let d = self.p.def(v);
        if matches!(d.op, Op::FloatMul | Op::FloatMulZero) && !self.name.contains_key(&v) {
            for (x, k) in [(d.args[0], d.args[1]), (d.args[1], d.args[0])] {
                let l = self.p.def(x);
                if l.op == Op::Log2 && !self.name.contains_key(&x) {
                    return self.call("pow", &[l.args[0], k]);
                }
                // log2(e)
                match self.p.constant(k).and_then(|k| plain(k, std::f64::consts::LOG2_E)) {
                    Some(1.0) => return self.call("exp", &[x]),
                    Some(-1.0) => return Ok((format!("exp(-{})", self.text(x, UNARY)?), ATOM)),
                    _ => {}
                }
            }
        }
        if let Op::ScaleExact(k) = d.op
            && !self.name.contains_key(&v)
            && let l = self.p.def(d.args[0])
            && l.op == Op::Log2
            && !self.name.contains_key(&d.args[0])
        {
            let by = ["", "2.0", "4.0", "0.5"][usize::from(k & 3)];
            return Ok((format!("pow({}, {by})", self.text(l.args[0], CHOICE)?), ATOM));
        }
        self.call("exp2", &[v])
    }

    fn sum(&self, a: (String, u8), b: Value) -> Text {
        let left = if a.1 > ADD { format!("({})", a.0) } else { a.0 };
        if let Some(x) = self.negated(b) {
            return Ok((format!("{left} - {}", self.text(x, MUL)?), ADD));
        }
        if let (Some(bits), Scalar::F32) = (self.p.constant(b), self.p.ty(b).scalar)
            && f32::from_bits(bits) < 0.0
        {
            return Ok((format!("{left} - {}", Self::constant(bits ^ 0x8000_0000, Scalar::F32)), ADD));
        }
        Ok((format!("{left} + {}", self.text(b, MUL)?), ADD))
    }

    /// A given name's text for an operation.
    fn outside(&self, key: &str, args: &[Value]) -> Result<Option<(String, u8)>, Unwritten> {
        let Some(t) = self.names.0.get(key) else { return Ok(None) };
        let mut t = t.clone();
        for (k, &a) in args.iter().enumerate() {
            t = t.replace(&format!("{{{k}}}"), &self.typed(a)?);
        }
        Ok(Some((t, ATOM)))
    }

    /// An argument whose type picks the function: a bare number has none.
    fn typed(&self, v: Value) -> Result<String, Unwritten> {
        let t = self.text(v, CHOICE)?;
        Ok(if self.p.constant(v).is_some() { format!("{}({t})", scalar_name(self.p.ty(v).scalar)) } else { t })
    }

    pub(super) fn input(&self, i: Input) -> Result<String, Unwritten> {
        const AXES: [&str; 4] = ["x", "y", "z", "w"];
        let (name, axis) = match i {
            Input::GroupId(k) => ("group", Some(k)),
            Input::ThreadInGroup(k) => ("thread", Some(k)),
            Input::DispatchThread(k) => ("id", Some(k)),
            Input::GroupIndex => ("index", None),
            Input::RootConstant { slot, word } => return Ok(format!("rc{slot}_{word}")),
            Input::PrimitiveId if matches!(self.p.stage, Stage::Geometry { .. }) => ("primitive", None),
            _ => return self.declared_part(i).ok_or_else(|| Unwritten(format!("the input {i:?}"))),
        };
        self.inputs.borrow_mut().insert(name);
        Ok(axis.map_or(name.to_string(), |k| format!("{name}.{}", AXES[usize::from(k)])))
    }

    /// The parameters of `main`, after the body has been written.
    pub(super) fn inputs(&self) -> String {
        let one = |n: &&'static str| match *n {
            "group" => "uint3 group : SV_GroupID",
            "thread" => "uint3 thread : SV_GroupThreadID",
            "id" => "uint3 id : SV_DispatchThreadID",
            "primitive" => "uint primitive : SV_PrimitiveID",
            _ => "uint index : SV_GroupIndex",
        };
        self.inputs.borrow().iter().map(one).collect::<Vec<_>>().join(", ")
    }

    pub(super) fn expr(&self, v: Value) -> Text {
        if let Some(pc) = self.pc {
            return self.pc_expr(pc, v);
        }
        let d = self.p.def(v);
        let [mut a, mut b, c, _] = d.args;
        if matches!(d.op, Op::IntAdd | Op::IntMul | Op::And | Op::Or | Op::Xor | Op::FloatMul | Op::FloatMulZero | Op::Fused | Op::FusedZero | Op::MulAdd | Op::MulAddZero)
            && self.p.constant(a).is_none()
            && self.p.constant(b).is_none()
        {
            // The console compiler puts the operand made later first.
            (a, b) = (b, a);
        }
        if matches!(d.op, Op::IntAdd | Op::IntMul) && self.p.constant(a).is_some() {
            // A constant stands last, as people write it.
            (a, b) = (b, a);
        }
        if let Some(t) = self.rest_of(v) {
            return t;
        }
        let args: Vec<Value> = d.args.iter().copied().filter(|&a| a != Value::NONE).collect();
        let key = format!("{:?}", d.op);
        if let Some(t) = self.outside(key.split(['(', ' ']).next().unwrap_or(&key), &args)? {
            return Ok(t);
        }
        let unary = |op: &str| Ok((format!("{op}{}", self.text(a, UNARY)?), UNARY));
        match d.op {
            Op::Constant(bits) => Ok((Self::constant(bits, d.ty.scalar), ATOM)),
            Op::Input(i) => Ok((self.input(i)?, ATOM)),
            Op::Join(j) => Ok((self.join(j), ATOM)),
            Op::Undefined => Ok((format!("({})0", type_name(d.ty)), UNARY)),
            Op::Hit { hit: Hit::Any, .. } => Ok((self.answer(v).unwrap_or_default(), EQUAL)),
            Op::Access(_) => Err(Unwritten("an access without a line".into())),
            Op::Vector => self.composed(&args),
            Op::Part(k) => match self.p.ty(a).width {
                1 => self.named(a),
                _ => Ok((format!("{}.{}", self.text(a, ATOM)?, &"xyzw"[usize::from(k)..=usize::from(k)]), ATOM)),
            },
            Op::Bits => {
                let name = match d.ty.scalar {
                    Scalar::F32 => "asfloat",
                    Scalar::U32 => "asuint",
                    Scalar::I32 => "asint",
                    Scalar::F16 => "asfloat16",
                    Scalar::U16 => "asuint16",
                    _ => return Err(Unwritten("bits of this type".into())),
                };
                self.call(name, &args)
            }
            // Two bare numbers would be a choice of doubles.
            Op::Select if d.ty == Ty::F32 && self.p.constant(b).is_some() && self.p.constant(c).is_some() => Ok((
                format!("{} ? {} : (float){}", self.text(a, EITHER)?, self.text(b, EITHER)?, self.text(c, UNARY)?),
                CHOICE,
            )),
            Op::Select => Ok((
                format!("{} ? {} : {}", self.text(a, EITHER)?, self.text(b, EITHER)?, self.text(c, EITHER)?),
                CHOICE,
            )),
            Op::And if self.p.constant(a).is_some() => self.two("&", AND, b, a),
            Op::Or if self.p.constant(a).is_some() => self.two("|", OR, b, a),
            Op::And => self.two("&", AND, a, b),
            Op::Or => self.two("|", OR, a, b),
            Op::Xor => self.two("^", XOR, a, b),
            Op::Not => unary("~"),
            Op::BoolAnd => self.two("&&", BOTH, a, b),
            Op::BoolOr => self.two("||", EITHER, a, b),
            Op::BoolNot => Ok((self.opposite(a)?, CHOICE)),
            Op::Compare(c) => self.compare(c, v, false),
            Op::IsClass(mask) => match mask {
                0x003 => self.call("isnan", &args),
                0x204 => self.call("isinf", &args),
                0x1F8 => self.call("isfinite", &args),
                0x207 => Ok((format!("!isfinite({})", self.text(a, CHOICE)?), UNARY)),
                _ => Err(Unwritten(format!("the float class {mask:#x}"))),
            },
            Op::IntAdd => match self.p.constant(b) {
                Some(n) if n >> 31 == 1 && n.wrapping_neg() < 1 << 16 => {
                    Ok((format!("{} - {}", self.text(a, ADD)?, n.wrapping_neg()), ADD))
                }
                _ => self.two("+", ADD, a, b),
            },
            Op::IntSub => self.two("-", ADD, a, b),
            Op::IntMul => self.two("*", MUL, a, b),
            Op::ShiftLeft => match self.p.constant(a) {
                // A plain number would be signed.
                Some(n) if d.ty == Ty::U32 => Ok((format!("{n}u << {}", self.text(b, ADD)?), SHIFT)),
                _ => self.two("<<", SHIFT, a, b),
            },
            // The elements of a buffer, of which the program has the bytes.
            Op::ShiftRight | Op::UnsignedDiv if self.counts_elements(d) => Ok((format!("{}_0", self.text(a, ATOM)?), ATOM)),
            Op::ShiftRight => self.two(">>", SHIFT, a, b),
            Op::ShiftRightSigned => {
                Ok((format!("({})({} >> {})", bare(d.ty), self.whole(a)?, self.text(b, ADD)?), UNARY))
            }
            Op::UnsignedMul24 => {
                Ok((format!("({} & 0xffffff) * ({} & 0xffffff)", self.text(a, AND)?, self.text(b, AND)?), MUL))
            }
            Op::SignedMul24 => {
                let x = |v| Ok::<_, Unwritten>(format!("((int)({} << 8) >> 8)", self.text(v, SHIFT)?));
                Ok((format!("(uint)({} * {})", x(a)?, x(b)?), UNARY))
            }
            Op::UnsignedMulHigh => Ok((
                format!("(uint)(((uint64_t){} * (uint64_t){}) >> 32)", self.text(a, UNARY)?, self.text(b, UNARY)?),
                UNARY,
            )),
            Op::SignedMulHigh => Ok((
                format!(
                    "(uint)(((int64_t)(int){} * (int64_t)(int){}) >> 32)",
                    self.text(a, UNARY)?,
                    self.text(b, UNARY)?
                ),
                UNARY,
            )),
            Op::UnsignedDiv => self.two("/", MUL, a, b),
            Op::UnsignedRem => self.two("%", MUL, a, b),
            Op::SignedDiv | Op::SignedRem => {
                let op = if d.op == Op::SignedDiv { "/" } else { "%" };
                let whole = |v: Value| match self.p.constant(v) {
                    Some(k) => Ok((k as i32).to_string()),
                    None => self.whole(v),
                };
                Ok((format!("(uint)({} {op} {})", whole(a)?, whole(b)?), UNARY))
            }
            Op::UnsignedMin | Op::FloatMin => self.call("min", &args),
            Op::UnsignedMax | Op::FloatMax => self.call("max", &args),
            Op::SignedMin | Op::SignedMax => {
                let name = if d.op == Op::SignedMin { "min" } else { "max" };
                Ok((format!("({}){name}({}, {})", bare(d.ty), self.side(a, true)?, self.side(b, true)?), UNARY))
            }
            Op::SignedAbs => Ok((format!("({})abs({})", bare(d.ty), self.whole(a)?), UNARY)),
            Op::UnsignedField | Op::SignedField => self.field(d.op == Op::SignedField, a, b, c),
            Op::SelectBits => {
                let m = self.text(a, UNARY)?;
                Ok((format!("({m} & {}) | (~{m} & {})", self.text(b, EQUAL)?, self.text(c, EQUAL)?), OR))
            }
            Op::BitMask if self.p.constant(b) == Some(0) => Ok((format!("(1u << {}) - 1", self.text(a, ADD)?), ADD)),
            Op::BitMask => Ok((format!("((1u << {}) - 1) << {}", self.text(a, ADD)?, self.text(b, ADD)?), SHIFT)),
            // A bare number has 64 bits there: `reversebits(1)` is 0 as a word.
            Op::ReverseBits => match self.p.constant(a) {
                Some(bits) => Ok((format!("reversebits({}u)", Self::constant(bits, Scalar::U32)), ATOM)),
                None => self.call("reversebits", &args),
            },
            Op::CountBits => self.call("countbits", &args),
            Op::LowestBit => self.call("firstbitlow", &args),
            Op::LeadingZeros => {
                let x = self.text(a, CHOICE)?;
                Ok((format!("({x}) != 0 ? 31 - firstbithigh({x}) : 0xffffffff"), CHOICE))
            }
            Op::AddCarries => Ok((format!("{} + {} < {}", self.text(a, ADD)?, self.text(b, MUL)?, self.text(a, ADD)?), LESS)),
            Op::SubBorrows => self.two("<", LESS, a, b),

            // A constant stands last, as people write it.
            Op::FloatAdd if self.p.constant(a).is_some() && self.negated(b).is_none() => self.sum(self.named(b)?, a),
            // The code has what all lanes share first, whatever the source does.
            // Behind brackets the compiler would fuse it into the products.
            Op::FloatAdd if self.p.def(a).uniform && self.negated(a).is_none() && self.products(b) => {
                self.sum(self.named(b)?, a)
            }
            Op::FloatAdd => match (self.negated(a), self.negated(b)) {
                (Some(x), None) => Ok((format!("{} - {}", self.text(b, ADD)?, self.text(x, MUL)?), ADD)),
                _ => self.sum(self.named(a)?, b),
            },
            // In a source `*` is the product the console compiler chooses.
            Op::FloatMul | Op::FloatMulZero => self.product(a, b),
            Op::Fused | Op::FusedZero if self.kept[v.0 as usize] => self.call("mad", &[a, b, c]),
            Op::Fused | Op::FusedZero | Op::MulAdd | Op::MulAddZero => {
                if let Some(t) = self.dot(v)? {
                    return Ok(t);
                }
                if let Some(x) = self.negated(a) {
                    // `c - a * b`
                    let product = self.product(x, b)?.0;
                    return Ok((format!("{} - {product}", self.text(c, ADD)?), ADD));
                }
                if let Some(x) = self.negated(b) {
                    let product = self.product(a, x)?.0;
                    return Ok((format!("{} - {product}", self.text(c, ADD)?), ADD));
                }
                // `lerp` is written `(b - a) * t + a`.
                for (d, t) in [(a, b), (b, a)] {
                    if let Some(end) = self.less(d, c) {
                        return self.call("lerp", &[c, end, t]);
                    }
                }
                let sum = |v: Value| {
                    let op = self.p.def(v).op;
                    let fused = matches!(op, Op::Fused | Op::FusedZero | Op::FloatAdd | Op::FloatMul | Op::FloatMulZero);
                    fused && !self.name.contains_key(&v)
                };
                if sum(c) {
                    // A sum of products in the order it grows.
                    let first = self.named(c)?;
                    let left = if first.1 > ADD { format!("({})", first.0) } else { first.0 };
                    for (x, k) in [(b, a), (a, b)] {
                        if let (Some(bits), Scalar::F32) = (self.p.constant(k), self.p.ty(k).scalar)
                            && f32::from_bits(bits) < 0.0
                        {
                            let k = Self::constant(bits ^ 1 << 31, Scalar::F32);
                            return Ok((format!("{left} - {k} * {}", self.text(x, UNARY)?), ADD));
                        }
                    }
                    return Ok((format!("{left} + {}", self.product(a, b)?.0), ADD));
                }
                self.sum(self.product(a, b)?, c)
            }
            Op::FloatNeg => unary("-"),
            Op::FloatAbs => self.call("abs", &args),
            Op::Saturate => {
                // The console compiler clamps the whole of `1 - saturate(a * b)`.
                let x = self.p.def(a);
                if x.op == Op::MulAddZero && !self.name.contains_key(&a) && self.p.constant(x.args[2]) == Some(0x3F80_0000) {
                    for (m, n) in [(x.args[0], x.args[1]), (x.args[1], x.args[0])] {
                        if let Some(m) = self.negated(m) {
                            return Ok((format!("1.0 - saturate({})", self.product(m, n)?.0), ADD));
                        }
                    }
                }
                self.call("saturate", &args)
            }
            Op::FloatMedian => self.call("clamp", &args),
            Op::Reciprocal | Op::ReciprocalInteger => Ok((format!("1.0 / {}", self.text(a, UNARY)?), MUL)),
            Op::ReciprocalRoot => self.call("rsqrt", &args),
            Op::Root => self.root(a),
            Op::Log2 => self.call("log2", &args),
            Op::Exp2 => self.power(a),
            Op::SinTurns | Op::CosTurns => {
                let name = if d.op == Op::SinTurns { "sin" } else { "cos" };
                let x = self.p.def(a);
                if matches!(x.op, Op::FloatMul | Op::FloatMulZero) && !self.name.contains_key(&a) {
                    for (v, k) in [(x.args[0], x.args[1]), (x.args[1], x.args[0])] {
                        match self.p.constant(k).and_then(radians) {
                            Some(1.0) => return self.call(name, &[v]),
                            Some(f) => return Ok((format!("{name}({} * {f:?})", self.text(v, MUL)?), ATOM)),
                            None => {}
                        }
                    }
                }
                Ok((format!("{name}({} * 6.2831855)", self.text(a, MUL)?), ATOM))
            }
            Op::Fraction => self.call("frac", &args),
            Op::Floor => self.call("floor", &args),
            Op::Ceil => self.call("ceil", &args),
            Op::Truncate => self.call("trunc", &args),
            Op::RoundEven => self.call("round", &args),
            Op::ScaleByPower => Ok((format!("ldexp({}, (int){})", self.text(a, CHOICE)?, self.text(b, UNARY)?), ATOM)),
            Op::ScaleExact(k) => {
                let by = ["", "2.0", "4.0", "0.5"][usize::from(k & 3)];
                Ok((format!("{} * {by}", self.text(a, MUL)?), MUL))
            }
            Op::UnsignedToFloat => unary(&format!("({})", type_name(d.ty))),
            Op::SignedToFloat => Ok((format!("({}){}", type_name(d.ty), self.whole(a)?), UNARY)),
            Op::ByteToFloat(0) => Ok((format!("(float)({} & 255)", self.text(a, AND)?), UNARY)),
            Op::ByteToFloat(3) => Ok((format!("(float)({} >> 24)", self.text(a, SHIFT)?), UNARY)),
            Op::ByteToFloat(k) => Ok((format!("(float)({} >> {} & 255)", self.text(a, SHIFT)?, 8 * k), UNARY)),
            Op::FloatToUnsigned => unary(&format!("({})", bare(d.ty))),
            Op::FloatToSigned => unary(&format!("({})({})", bare(d.ty), signed(d.ty))),
            Op::FloorToSigned => Ok((format!("(uint)(int)floor({})", self.text(a, CHOICE)?), UNARY)),
            Op::ToHalf => unary("(float16_t)"),
            Op::FromHalf => {
                // The word it is half of, if it is written here.
                let h = self.p.def(a);
                match h.op {
                    Op::Half(k) if h.ty.scalar == Scalar::F16 && !self.name.contains_key(&a) && !self.element(h.args[0]) => {
                        let word = h.args[0];
                        let x = if k == 0 { self.text(word, CHOICE)? } else { format!("{} >> 16", self.text(word, SHIFT)?) };
                        Ok((format!("f16tof32({x})"), ATOM))
                    }
                    _ => unary("(float)"),
                }
            }
            Op::Half(k) => {
                let x = if k == 0 { self.text(a, UNARY)? } else { format!("({} >> 16)", self.text(a, SHIFT)?) };
                let word = format!("(uint16_t){x}");
                Ok(match d.ty.scalar {
                    Scalar::F16 => (format!("asfloat16({word})"), ATOM),
                    _ => (word, UNARY),
                })
            }
            Op::PackHalves => match self.p.constant(b) {
                _ if self.made_half(a).is_some() && (self.made_half(b).is_some() || self.p.constant(b) == Some(0)) => {
                    let low = |v| Ok::<_, Unwritten>(format!("f32tof16({})", self.text(v, CHOICE)?));
                    let first = low(self.made_half(a).unwrap_or(a))?;
                    match self.made_half(b) {
                        Some(y) => Ok((format!("{first} | {} << 16", low(y)?), OR)),
                        None => Ok((first, ATOM)),
                    }
                }
                Some(0) => unary("(uint)"),
                _ => Ok((format!("(uint){} | (uint){} << 16", self.text(a, UNARY)?, self.text(b, UNARY)?), OR)),
            },

            Op::LaneIndex => self.call("WaveGetLaneIndex", &[]),
            Op::CountBelow => self.call("WavePrefixCountBits", &args),
            Op::CountLanes => self.call("WaveActiveCountBits", &args),
            Op::Ballot(word) => Ok((format!("WaveActiveBallot({}).{}", self.text(a, CHOICE)?, if word == 0 { "x" } else { "y" }), ATOM)),
            Op::AnyLane => self.call("WaveActiveAnyTrue", &args),
            Op::FirstLane => self.call("WaveReadLaneFirst", &args),
            Op::IsHelper => self.call("IsHelperLane", &[]),
            Op::IsFirstLane => self.call("WaveIsFirstLane", &[]),
            Op::LaneAt => self.call("WaveReadLaneAt", &args),
            Op::QuadSwizzle(0xB1) => self.call("QuadReadAcrossX", &args),
            Op::QuadSwizzle(0x4E) => self.call("QuadReadAcrossY", &args),
            Op::QuadSwizzle(0x1B) => self.call("QuadReadAcrossDiagonal", &args),
            Op::QuadSwizzle(k) if k % 0x55 == 0 => {
                Ok((format!("QuadReadLaneAt({}, {})", self.text(a, CHOICE)?, k / 0x55), ATOM))
            }
            Op::LaneSwizzle { and, or, xor } => {
                let Some(t) = self.names.0.get(super::SWIZZLE) else { return Err(Unwritten(key)) };
                let bits = u32::from(and) | u32::from(or) << 5 | u32::from(xor) << 10;
                Ok((t.replace("{0}", &self.typed(a)?).replace("{1}", &bits.to_string()), ATOM))
            }
            Op::LaneRuns => {
                let word = match self.p.wave {
                    0..=32 => ".x".to_string(),
                    _ => format!("[{} >> 5]", self.text(a, SHIFT)?),
                };
                Ok((format!("(WaveActiveBallot(true){word} >> ({} & 31) & 1) != 0", self.text(a, AND)?), EQUAL))
            }
            Op::CoarseDx => self.call("ddx_coarse", &args),
            Op::CoarseDy => self.call("ddy_coarse", &args),
            Op::FineDx => self.call("ddx_fine", &args),
            Op::FineDy => self.call("ddy_fine", &args),
            Op::Reduce(s) | Op::ScanBelow(s) => {
                let name = match s {
                    Scan::FloatAdd | Scan::IntAdd => "Sum",
                    Scan::FloatMin | Scan::UnsignedMin => "Min",
                    Scan::FloatMax | Scan::UnsignedMax => "Max",
                    Scan::And => "BitAnd",
                    Scan::Or => "BitOr",
                    Scan::Xor => "BitXor",
                    Scan::SignedMin | Scan::SignedMax => return Err(Unwritten(key)),
                };
                let wave = if matches!(d.op, Op::Reduce(_)) { "WaveActive" } else { "WavePrefix" };
                self.call(&format!("{wave}{name}"), &args)
            }
            _ => Err(Unwritten(format!("the operation {key}"))),
        }
    }

    /// Whether a word is a field of an element: two halves in it are halves in
    /// the source too, not a word it takes apart.
    fn element(&self, v: Value) -> bool {
        let d = self.p.def(v);
        let on = |v: Value| if let Op::Access(a) = self.p.def(v).op { Some(self.p.access(a).at) } else { None };
        let from = if let Op::Part(_) = d.op { d.args[0] } else { v };
        matches!(on(from), Some(Address::Element { .. }))
    }

    /// The float a half is made from, if that is written here.
    fn made_half(&self, v: Value) -> Option<Value> {
        let d = self.p.def(v);
        (d.op == Op::ToHalf && !self.name.contains_key(&v)).then_some(d.args[0])
    }

    /// `v` as a signed number.
    pub(super) fn whole(&self, v: Value) -> Result<String, Unwritten> {
        let t = self.text(v, UNARY)?;
        // These are signed, and turned to `uint` only for what follows.
        let made = matches!(
            self.p.def(v).op,
            Op::ShiftRightSigned | Op::SignedDiv | Op::SignedRem | Op::SignedMin | Op::SignedMax | Op::SignedAbs
                | Op::SignedField | Op::SignedMul24 | Op::FloatToSigned | Op::FloorToSigned
        );
        let ty = self.p.ty(v);
        Ok(match t.strip_prefix(&format!("({})", bare(ty))) {
            Some(own) if made && !self.name.contains_key(&v) => own.into(),
            _ => format!("({}){t}", signed(ty)),
        })
    }

    fn field(&self, signed: bool, a: Value, first: Value, count: Value) -> Text {
        let (Some(at), Some(n)) = (self.p.constant(first), self.p.constant(count)) else {
            // `x >> n & mask`; an unknown width of 0 leaves nothing.
            if signed {
                return Err(Unwritten("a signed bit field of changing width".into()));
            }
            let mask = match self.p.constant(count) {
                Some(n) => Self::constant((1 << (n & 31)) - 1, Scalar::U32),
                None => format!("((1u << {}) - 1)", self.text(count, ADD)?),
            };
            let x = match self.p.constant(first).map(|n| n & 31) {
                Some(0) => self.text(a, EQUAL)?,
                _ => format!("({} >> {})", self.text(a, SHIFT)?, self.text(first, ADD)?),
            };
            return Ok((format!("{x} & {mask}"), AND));
        };
        let (at, n) = (at & 31, n & 31);
        if n == 0 {
            return Ok(("0".into(), ATOM));
        }
        let up = 32u32.saturating_sub(at + n);
        if signed {
            let x = if up == 0 { self.text(a, UNARY)? } else { format!("({} << {up})", self.text(a, SHIFT)?) };
            return Ok((format!("(uint)((int){x} >> {})", up + at), UNARY));
        }
        let x = if at == 0 { self.text(a, EQUAL)? } else { format!("({} >> {at})", self.text(a, SHIFT)?) };
        Ok(if up == 0 { (x, ATOM) } else { (format!("{x} & {}", Self::constant((1 << n) - 1, Scalar::U32)), AND) })
    }

    /// Parts of one vector written as `v.xyz`.
    pub(super) fn swizzle(&self, args: &[Value]) -> Result<Option<String>, Unwritten> {
        if let Some(t) = self.declared_parts(args) {
            return Ok(Some(t));
        }
        let from = |v: Value| {
            let d = self.p.def(v);
            match d.op {
                Op::Part(k) => Some((d.args[0], k)),
                Op::Input(Input::GroupId(k)) => Some((Value(u32::MAX - 1), k)),
                Op::Input(Input::ThreadInGroup(k)) => Some((Value(u32::MAX - 2), k)),
                Op::Input(Input::DispatchThread(k)) => Some((Value(u32::MAX - 3), k)),
                _ => None,
            }
        };
        let Some(all) = args.iter().map(|&a| from(a)).collect::<Option<Vec<_>>>() else { return Ok(None) };
        let own = all[0].0;
        if all.iter().any(|x| x.0 != own) {
            return Ok(None);
        }
        let parts: String = all.iter().map(|x| ['x', 'y', 'z', 'w'][usize::from(x.1)]).collect();
        if own.0 >= u32::MAX - 3 {
            let one = self.text(args[0], ATOM)?;
            let one = one.split('.').next().unwrap_or("");
            return Ok(Some(if parts == "xyz" { one.into() } else { format!("{one}.{parts}") }));
        }
        if self.p.ty(own).width == 1 {
            return Ok(None);
        }
        let whole = usize::from(self.p.ty(own).width) == args.len() && parts == "xyzw"[..args.len()];
        let name = self.text(own, ATOM)?;
        Ok(Some(if whole { name } else { format!("{name}.{parts}") }))
    }
}

#[cfg(test)]
mod tests {
    use super::radians;

    #[test]
    fn a_folded_turn_gives_the_plain_factor_back() {
        let turn = 1.0f32 / std::f32::consts::TAU;
        for f in [1.0f32, 2.0, 0.5, 12.9898, 78.233, -3.0] {
            assert_eq!(radians((f * turn).to_bits()), Some(f));
        }
        assert_eq!(radians(1.0f32.to_bits()), None);
    }
}
