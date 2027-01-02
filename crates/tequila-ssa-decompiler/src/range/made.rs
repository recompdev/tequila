//! What each operation makes of the ranges of its operands: one table for
//! everyone who asks, whatever he knows of the operands.

use super::number::{LEAST, Range};
use crate::clean::{Access, Bound, Clean, Input, Op, Scan, Stage, Ty, Value, What};

/// The most groups D3D12 names for one axis.
const GROUPS: u32 = 65_535;

/// The most groups of a compute program along x: the title asks for more than
/// D3D12 names, and the host lets them through up to this count.
const WIDE_GROUPS: u32 = 1 << 20;

/// The least and the greatest number a float may be; it is always a number.
pub(super) type Ends = (f32, f32);

/// How many groups may stand along the axis `n`.
fn groups(p: &Clean, n: u8) -> u32 {
    if n == 0 && matches!(p.stage, Stage::Compute { .. }) { WIDE_GROUPS } else { GROUPS }
}

/// Who knows something of the operands.
pub(super) trait Ask<'a> {
    fn program(&self) -> &'a Clean;
    fn whole(&mut self, v: Value) -> Range;
    /// `None`: nothing is known, or it may be no number.
    fn real(&mut self, v: Value) -> Option<Ends>;
}

/// All that a value of the type may be.
pub(super) fn any(ty: Ty) -> Range {
    if ty.scalar.bits() == 16 { Range::up_to(0xFFFF) } else { Range::ANY }
}

/// The range of the whole number `v`, which is no join.
pub(super) fn made<'a>(ask: &mut impl Ask<'a>, v: Value) -> Range {
    let p = ask.program();
    let d = *p.def(v);
    if let Op::Constant(k) = d.op {
        return Range::exact(k);
    }
    let any = any(d.ty);
    if d.ty.width != 1 || !d.ty.scalar.is_int() {
        return any;
    }
    let half = d.ty.scalar.bits() == 16;
    let wave = u32::from(p.wave);
    let threads = p.stage.threads();
    // What another lane gives a helper lane is nobody's value.
    let lanes_count = !p.helpers || p.helpers_count;
    match d.op {
        Op::Input(input) => return given(p, input, threads).unwrap_or(any),
        Op::Access(a) => return if half { any } else { accessed(p, p.access(a), None) },
        Op::Part(n) => {
            let of = p.def(d.args[0]);
            return match of.op {
                Op::Vector => {
                    let part = of.args[usize::from(n)];
                    ask.whole(part)
                }
                Op::Access(a) if !half => accessed(p, p.access(a), Some(n)),
                _ => any,
            };
        }
        Op::Bits if !p.ty(d.args[0]).scalar.is_int() => return any,
        Op::FloatToSigned | Op::FloatToUnsigned | Op::FloorToSigned => {
            return if half { any } else { cut_off(ask, d.op, d.args[0]) };
        }
        Op::LaneIndex | Op::CountBelow => return Range::up_to(wave - 1),
        Op::CountLanes => return Range::up_to(wave),
        Op::FirstLane | Op::LaneAt | Op::LaneSwizzle { .. } | Op::Reduce(_) | Op::ScanBelow(_) if !lanes_count => return any,
        _ => {}
    }
    let mut of = |n: usize| ask.whole(d.args[n]);
    // A count of a shift of 16 bits has four.
    let count = |by: Range| if half { by.low(4) } else { by };
    let signed = |x: Range| if half { x.with_sign(16) } else { x };
    let made = match d.op {
        Op::Bits | Op::FirstLane => of(0),
        Op::LaneAt | Op::LaneSwizzle { .. } => of(0).or_else(Range::exact(0)),
        Op::Select => {
            let a = of(1);
            a.or_else(of(2))
        }
        Op::And => {
            let a = of(0);
            a.and(of(1))
        }
        Op::Or => {
            let a = of(0);
            a.or(of(1))
        }
        Op::Xor => {
            let a = of(0);
            a.xor(of(1))
        }
        Op::Not => of(0).not(),
        Op::IntAdd => {
            let a = of(0);
            a.plus(of(1))
        }
        Op::IntSub => {
            let a = of(0);
            a.minus(of(1))
        }
        Op::IntMul => {
            let a = of(0);
            a.times(of(1))
        }
        Op::UnsignedMul24 => {
            let a = of(0).low(24);
            a.times(of(1).low(24))
        }
        Op::SignedMul24 => {
            let a = of(0).with_sign(24);
            a.times(of(1).with_sign(24))
        }
        Op::UnsignedMulHigh | Op::SignedMulHigh => {
            let a = of(0);
            a.times_high(of(1), d.op == Op::SignedMulHigh)
        }
        Op::UnsignedDiv | Op::SignedDiv => {
            let a = of(0);
            a.over(of(1), d.op == Op::SignedDiv)
        }
        Op::UnsignedRem | Op::SignedRem => {
            let a = of(0);
            a.rest(of(1), d.op == Op::SignedRem)
        }
        Op::ShiftLeft => {
            let a = of(0);
            a.left(count(of(1)))
        }
        Op::ShiftRight => {
            let a = of(0);
            a.right(count(of(1)))
        }
        Op::ShiftRightSigned => {
            let a = signed(of(0));
            a.right_signed(count(of(1)))
        }
        Op::UnsignedMin | Op::UnsignedMax => {
            let a = of(0);
            a.pick(of(1), d.op == Op::UnsignedMax, false)
        }
        Op::SignedMin | Op::SignedMax => {
            let a = signed(of(0));
            a.pick(signed(of(1)), d.op == Op::SignedMax, true)
        }
        Op::SignedAbs => of(0).size(),
        Op::UnsignedField => {
            let (a, from, count) = (of(0), of(1), of(2).low(5));
            field(a, from, count)
        }
        Op::SignedField => {
            let (a, from, count) = (of(0), of(1), of(2).low(5));
            match count.is() {
                Some(0) => Range::exact(0),
                // Past the highest bit there are more of the sign.
                Some(n) => a.right_signed(from).with_sign(n),
                None => {
                    let half = 1i64 << (count.unsigned().1 - 1);
                    Range::new(-half, half - 1)
                }
            }
        }
        Op::SelectBits => {
            let (mask, a, b) = (of(0), of(1), of(2));
            mask.and(a).or(mask.not().and(b))
        }
        Op::BitMask => {
            let (few, many) = of(0).low(5).unsigned();
            Range::new((1 << few) - 1, (1 << many) - 1).left(of(1))
        }
        Op::ReverseBits => of(0).reversed(),
        Op::CountBits => of(0).counted(),
        Op::LowestBit => of(0).lowest(),
        Op::LeadingZeros => of(0).leading(),
        Op::Half(n) => of(0).right(Range::exact(16 * u32::from(n))),
        Op::PackHalves => {
            let low = of(0);
            of(1).left(Range::exact(16)).or(low)
        }
        Op::Reduce(how) => scanned(of(0), how, (1, wave)),
        Op::ScanBelow(how) => scanned(of(0), how, (0, wave - 1)),
        _ => any,
    };
    if half { made.low(16) } else { made }
}

/// `count` bits of `a` from `from` on, where the shift takes low bits of both.
fn field(a: Range, from: Range, count: Range) -> Range {
    let mask = Range::up_to((1 << count.unsigned().1) - 1);
    let mask = count.is().map_or(mask, |n| Range::exact((1 << n) - 1));
    a.right(from).and(mask)
}

/// What the lanes make together, from `few` to `many` of them.
fn scanned(a: Range, how: Scan, (few, many): (u32, u32)) -> Range {
    let bits = |ones: u32| Range::bits(!a.may(), a.must() & ones);
    let (all, of_none) = match how {
        Scan::IntAdd => return a.times(Range::new(few.into(), many.into())),
        Scan::UnsignedMin => (a, u32::MAX),
        Scan::UnsignedMax => (a, 0),
        Scan::SignedMin => (a, i32::MAX as u32),
        Scan::SignedMax => (a, i32::MIN as u32),
        Scan::And => (bits(!0), u32::MAX),
        Scan::Or => (bits(!0), 0),
        Scan::Xor => (bits(0), 0),
        Scan::FloatAdd | Scan::FloatMin | Scan::FloatMax => return Range::ANY,
    };
    if few == 0 { all.or_else(Range::exact(of_none)) } else { all }
}

fn given(p: &Clean, input: Input, threads: Option<[u32; 3]>) -> Option<Range> {
    let threads = threads?;
    let count = match input {
        Input::GroupId(n) => groups(p, n),
        Input::ThreadInGroup(n) => threads[usize::from(n)],
        Input::DispatchThread(n) => groups(p, n) * threads[usize::from(n)],
        Input::GroupIndex => threads.iter().product(),
        _ => return None,
    };
    Some(Range::up_to(count - 1))
}

/// What a line reads: component `part` of it, or all it reads if that is one.
fn accessed(p: &Clean, a: &Access, part: Option<u8>) -> Range {
    let Some(on) = a.on else { return Range::ANY };
    let r = &p.resources[on.resource.0 as usize];
    match (&a.what, &r.bound) {
        // Past the end there may be a 0.
        (What::Load { .. }, Bound::Held(words)) if part.is_none() => {
            words.iter().fold(Range::exact(0), |all, &k| all.or_else(Range::exact(k)))
        }
        _ => Range::ANY,
    }
}

/// A whole number that is made a float, moved by some others, and made one
/// again: `(int)((float)x + 6.0)`.
fn cut_off<'a>(ask: &mut impl Ask<'a>, op: Op, v: Value) -> Range {
    let Some((low, high)) = ask.real(v) else { return Range::ANY };
    let whole = |x: f32| if op == Op::FloorToSigned { x.floor() } else { x.trunc() };
    let (low, high) = (whole(low), whole(high));
    let least = if op == Op::FloatToUnsigned { 0.0 } else { LEAST as f32 };
    if low >= least && high < -LEAST as f32 { Range::new(low as i64, high as i64) } else { Range::ANY }
}

/// The ends of a float of 32 bits. Rounding keeps the order.
pub(super) fn real<'a>(ask: &mut impl Ask<'a>, v: Value) -> Option<Ends> {
    let p = ask.program();
    let d = *p.def(v);
    if d.ty != Ty::F32 {
        return None;
    }
    let word = || p.ty(d.args[0]).scalar.bits() == 32;
    let ends = match d.op {
        Op::Constant(k) => (f32::from_bits(k), f32::from_bits(k)),
        Op::SignedToFloat if word() => {
            let (low, high) = ask.whole(d.args[0]).signed();
            (low as f32, high as f32)
        }
        Op::UnsignedToFloat if word() => {
            let (low, high) = ask.whole(d.args[0]).unsigned();
            (low as f32, high as f32)
        }
        Op::FloatAdd => {
            let (a, b) = (ask.real(d.args[0])?, ask.real(d.args[1])?);
            (a.0 + b.0, a.1 + b.1)
        }
        Op::FloatNeg => ask.real(d.args[0]).map(|a| (-a.1, -a.0))?,
        Op::Floor => ask.real(d.args[0]).map(|a| (a.0.floor(), a.1.floor()))?,
        Op::Truncate => ask.real(d.args[0]).map(|a| (a.0.trunc(), a.1.trunc()))?,
        Op::FloatMin => {
            let (a, b) = (ask.real(d.args[0])?, ask.real(d.args[1])?);
            (a.0.min(b.0), a.1.min(b.1))
        }
        Op::FloatMax => {
            let (a, b) = (ask.real(d.args[0])?, ask.real(d.args[1])?);
            (a.0.max(b.0), a.1.max(b.1))
        }
        _ => return None,
    };
    (ends.0.is_finite() && ends.1.is_finite()).then_some(ends)
}
