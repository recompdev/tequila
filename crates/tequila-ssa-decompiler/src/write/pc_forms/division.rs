//! Division of whole numbers by a number of the run, through the reciprocal:
//! what the AMD compilers wrote for the console, shorter than what the PC
//! driver makes of a division. By a constant the driver does well.
//!
//! The estimate of `2^32 / y` is never too large, for a reciprocal one off in its
//! last digit from the rounded one, and one step makes it good enough for the
//! quotient to miss by two at most.
//!
//! A number below 2^21 is divided as a float, and nothing is corrected: `x + 0.5`
//! is at least `0.5 / y` from every whole multiple of `y`, on both sides, and the
//! reciprocal and the product together miss by less than a part in 2^22.
//!
//! One below 2^23 too, with one more step: `x + 0.5` is still a float, two fused
//! sums make its quotient the nearest one, and no whole number is as near as
//! that. It takes a sum that surely rounds once.

use crate::clean::{Clean, Compare, Def, Op, Scalar, Stmt, Ty, Value};
use crate::edit::{Edit, each_line};
use crate::range::{everywhere, top};

/// `2^32 - 1024`, so much below 2^32 that no estimate is above `2^32 / y`: too
/// large a one takes more than there is, and the rest wraps. The usual number
/// is 512 nearer, which leaves no room for a reciprocal rounded up and one off.
const SCALE: u32 = 0x4F7F_FFFC;

/// The greatest dividend whose quotient one product of floats gives.
const SHORT: u32 = (1 << 21) - 1;

/// The greatest one that two fused sums divide.
const FUSED: u32 = (1 << 23) - 1;

/// The greatest number of 24 bits, which the short multiply takes.
const FACTOR: u32 = (1 << 24) - 1;

/// How a dividend is divided.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Short,
    Fused,
}

pub(super) fn run(p: &mut Clean, fused: bool) -> bool {
    let varies = |d: &Def| matches!(d.op, Op::UnsignedDiv | Op::UnsignedRem) && p.constant(d.args[1]).is_none();
    if !p.values.iter().any(varies) {
        return false;
    }
    // Of what comes from a branch or a loop too.
    let ranges = everywhere(p);
    each_line(p, |e, line| {
        let &mut Stmt::Let(v) = line else { return false };
        let d = *e.p.def(v);
        let rest = match d.op {
            Op::UnsignedDiv => false,
            Op::UnsignedRem => true,
            _ => return false,
        };
        let [x, y, ..] = d.args;
        if e.p.constant(y).is_some() || d.ty != Ty::U32 {
            return false;
        }
        let last = match top(e.p, x).min(ranges[x.0 as usize].unsigned().1) {
            0..=SHORT => divide_real(e, v, x, y, rest, Way::Short),
            0..=FUSED if fused => divide_real(e, v, x, y, rest, Way::Fused),
            _ => divide(e, v, x, y, rest),
        };
        e.p.values[v.0 as usize] = last;
        true
    })
}

/// The same for an `x` that is at most [`SHORT`] or [`FUSED`], and any `y`: one
/// that a float does not hold is so much above `x` that the quotient is 0 all
/// the same.
fn divide_real(e: &mut Edit, line: Value, x: Value, y: Value, rest: bool, way: Way) -> Def {
    let half = e.constant(Scalar::F32, 0.5f32.to_bits());
    let [above, over] = [x, y].map(|v| e.make(Op::UnsignedToFloat, Ty::F32, &[v], line));
    let above = e.make(Op::FloatAdd, Ty::F32, &[above, half], line);
    let rate = e.make(Op::Reciprocal, Ty::F32, &[over], line);
    let mut quotient = e.make(Op::FloatMul, Ty::F32, &[above, rate], line);
    if way == Way::Fused {
        // What is left is exact, and no compiler may find that it is 0.
        let mut exact = |op, args: &[Value]| {
            let def = e.def(op, Ty::F32, args, line);
            e.effect(Def { precise: true, ..def })
        };
        let less = exact(Op::FloatNeg, &[quotient]);
        let left = exact(Op::Fused, &[less, over, above]);
        quotient = exact(Op::Fused, &[left, rate, quotient]);
    }
    if !rest {
        return e.def(Op::FloatToUnsigned, Ty::U32, &[quotient], line);
    }
    let quotient = e.make(Op::FloatToUnsigned, Ty::U32, &[quotient], line);
    // Where the quotient is not 0, `y` is no more than `x`.
    let y = if e.p.def(line).uniform || top(e.p, y) <= FACTOR {
        y
    } else {
        let mask = e.constant(Scalar::U32, FACTOR);
        e.make(Op::And, Ty::U32, &[y, mask], line)
    };
    let taken = e.make(Op::IntMul, Ty::U32, &[quotient, y], line);
    e.def(Op::IntSub, Ty::U32, &[x, taken], line)
}

/// The quotient, or the rest, as the last operation of its making.
fn divide(e: &mut Edit, line: Value, x: Value, y: Value, rest: bool) -> Def {
    let word = |e: &mut Edit, op, args: &[Value]| e.make(op, Ty::U32, args, line);
    let real = |e: &mut Edit, op, args: &[Value]| e.make(op, Ty::F32, args, line);
    let scale = e.constant(Scalar::F32, SCALE);
    let [zero, one] = [0, 1].map(|n| e.constant(Scalar::U32, n));

    let over = real(e, Op::UnsignedToFloat, &[y]);
    let over = real(e, Op::Reciprocal, &[over]);
    let over = real(e, Op::FloatMul, &[over, scale]);
    let over = word(e, Op::FloatToUnsigned, &[over]);
    let minus = word(e, Op::IntSub, &[zero, y]);
    let off = word(e, Op::IntMul, &[minus, over]);
    let off = word(e, Op::UnsignedMulHigh, &[over, off]);
    let over = word(e, Op::IntAdd, &[over, off]);

    let mut quotient = word(e, Op::UnsignedMulHigh, &[x, over]);
    let taken = word(e, Op::IntMul, &[quotient, y]);
    let mut left = word(e, Op::IntSub, &[x, taken]);
    for step in 0..2 {
        let more = e.make(Op::Compare(Compare::UnsignedLe), Ty::BOOL, &[y, left], line);
        let (old, by) = if rest { (left, y) } else { (quotient, one) };
        let new = word(e, if rest { Op::IntSub } else { Op::IntAdd }, &[old, by]);
        if step == 1 {
            return e.def(Op::Select, Ty::U32, &[more, new, old], line);
        }
        if !rest {
            quotient = word(e, Op::Select, &[more, new, old]);
        }
        let less = if rest { new } else { word(e, Op::IntSub, &[left, y]) };
        left = word(e, Op::Select, &[more, less, left]);
    }
    unreachable!("the second step returns")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::Build;
    use crate::clean::{Input, check};
    use crate::compute::compute;

    /// The value of `v`, with each reciprocal off by `off` in its last digit.
    fn value(p: &Clean, v: Value, inputs: [u32; 2], off: i32, known: &mut Vec<Option<u32>>) -> u32 {
        if let Some(x) = known[v.0 as usize] {
            return x;
        }
        let d = p.def(v);
        let made = if let Op::Input(Input::RootConstant { word, .. }) = d.op {
            inputs[usize::from(word)]
        } else {
            let args: Vec<Value> = d.args.iter().copied().filter(|&a| a != Value::NONE).collect();
            let of = args.first().map_or(d.ty.scalar, |&a| p.ty(a).scalar);
            let args: Vec<u32> = args.into_iter().map(|a| value(p, a, inputs, off, known)).collect();
            let made = compute(d.op, of, d.ty.scalar, &args).unwrap();
            if d.op == Op::Reciprocal { made.wrapping_add_signed(off) } else { made }
        };
        known[v.0 as usize] = Some(made);
        made
    }

    /// The same of a dividend of at most `most`: around every multiple of every
    /// small divisor, and at the edges of the great ones. By 0 the quotient is
    /// `by_0`, and all of the dividend is left.
    fn real_ones(most: u32, fused: bool, by_0: u32) {
        let mut b = Build::new([1; 3]);
        let [x, y] = [0, 1].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::U32));
        let mask = b.u32(most);
        let x = b.make(Op::And, Ty::U32, &[x, mask]);
        let answers = [Op::UnsignedDiv, Op::UnsignedRem].map(|op| b.make(op, Ty::U32, &[x, y]));
        let mut p = b.finish();
        assert!(run(&mut p, fused));
        assert!(!run(&mut p, fused));
        check::check(&p).unwrap();
        assert!(p.values.iter().all(|d| d.op != Op::UnsignedMulHigh));
        assert!(p.values.iter().all(|d| d.precise == matches!(d.op, Op::Fused | Op::FloatNeg)));

        let mut divisors: Vec<u32> = (1..200).collect();
        divisors.extend((7..32).flat_map(|n| [(1 << n) - 1, 1 << n, (1 << n) + 1]));
        divisors.extend([u32::MAX, 0xAAAA_AAAB, 1_000_003, 699_051]);
        for y in divisors {
            let turns = most / y;
            for turn in (0..=turns).step_by((turns as usize / 40).max(1)).chain(turns.saturating_sub(40)..=turns) {
                for x in [turn * y, (turn * y).wrapping_sub(1) & most, most] {
                    for off in [-1, 0, 1] {
                        let mut known = vec![None; p.values.len()];
                        let got = answers.map(|v| value(&p, v, [x, y], off, &mut known));
                        assert_eq!(got, [x / y, x % y], "{x} by {y}, off by {off}");
                    }
                }
            }
        }
        for x in [0, 1, most] {
            let mut known = vec![None; p.values.len()];
            assert_eq!(answers.map(|v| value(&p, v, [x, 0], 0, &mut known)), [by_0, x]);
        }
    }

    #[test]
    fn a_short_division_is_exact_for_every_reciprocal_a_card_may_give() {
        real_ones(SHORT, false, u32::MAX);
    }

    #[test]
    fn a_fused_division_is_exact_for_every_reciprocal_a_card_may_give() {
        real_ones(FUSED, true, 0);
    }

    /// A dividend is short by what the arms give it, where every one is; without
    /// a fused sum one of 23 bits stays long.
    #[test]
    fn a_dividend_from_two_arms_is_as_short_as_both() {
        let long = |bits: u32, fused: bool| {
            let mut b = Build::new([1; 3]);
            let [x, y, when] = [0, 1, 2].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::U32));
            let [zero, few, mask] = [0, 7, (1 << bits) - 1].map(|k| b.u32(k));
            let when = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[when, zero]);
            let few = b.make(Op::And, Ty::U32, &[x, few]);
            let j = b.join(few);
            b.choose(
                when,
                |b| {
                    let more = b.make(Op::And, Ty::U32, &[x, mask]);
                    b.line(Stmt::Set(j, more));
                },
                |_| {},
            );
            let x = b.read(j);
            b.make(Op::UnsignedDiv, Ty::U32, &[x, y]);
            let mut p = b.finish();
            assert!(run(&mut p, fused));
            check::check(&p).unwrap();
            p.values.iter().any(|d| d.op == Op::UnsignedMulHigh)
        };
        assert_eq!([21, 23, 24].map(|bits| long(bits, true)), [false, false, true]);
        assert_eq!([21, 22].map(|bits| long(bits, false)), [false, true]);
    }

    #[test]
    fn a_division_is_exact_for_every_reciprocal_a_card_may_give() {
        let mut b = Build::new([1; 3]);
        let [x, y] = [0, 1].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::U32));
        let answers = [Op::UnsignedDiv, Op::UnsignedRem].map(|op| b.make(op, Ty::U32, &[x, y]));
        let mut p = b.finish();
        assert!(run(&mut p, true));
        assert!(!run(&mut p, true));
        check::check(&p).unwrap();

        let mut numbers: Vec<u32> = (0..32).flat_map(|n| [(1 << n) - 1, 1 << n, (1 << n) + 1]).collect();
        numbers.extend([u32::MAX, u32::MAX - 1, 0xFFFF_FF00, 0xFFFF_FF7F, 0xFFFF_FF80, 0x7FFF_FF80, 0xAAAA_AAAB, 1_000_003]);
        let mut dice = 1u32;
        numbers.extend((0..120).map(|n| {
            dice = dice.wrapping_mul(0x0019_660D).wrapping_add(0x3C6E_F35F);
            dice >> (n % 24)
        }));
        for &y in numbers.iter().filter(|&&y| y != 0) {
            // Beside the edges: the last number of a quotient and the next one's first.
            let turn = (u32::MAX / y).wrapping_mul(y);
            for &x in numbers.iter().chain(&[turn, turn.wrapping_sub(1), y - 1, y, y.wrapping_mul(3), y.wrapping_mul(3).wrapping_sub(1)]) {
                for off in [-1, 0, 1] {
                    let mut known = vec![None; p.values.len()];
                    let got = answers.map(|v| value(&p, v, [x, y], off, &mut known));
                    assert_eq!(got, [x / y, x % y], "{x} by {y}, off by {off}");
                }
            }
        }
    }
}
