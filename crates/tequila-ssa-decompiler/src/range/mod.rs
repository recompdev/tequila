//! What is known of a whole number without running the program: one answer for
//! everyone who asks.
//!
//! - `number`: a range, its ends with a sign and without, the bits every run
//!   has the same, and the arithmetic on them.
//! - `made`: what each operation makes of the ranges of its operands.
//! - `lines`: a walk through the program that knows the branches and the loops
//!   round each line.
//!
//! [`of`], [`top`] and [`low_zeros`] look at the operations alone. They may be
//! asked of a program that is still being made, and hold at every line.

mod lines;
mod made;
mod number;
mod sums;

pub use lines::Claims;
pub(crate) use lines::{Computed, OURS, Same, decided, everywhere, group_addresses, limit};
pub(crate) use number::Range;

use crate::clean::{Clean, Op, Value};
use made::{Ask, Ends};

/// How many operations in a row are followed back for a common step.
const DEPTH: u32 = 8;

/// How many operations are looked at for one answer: more than any index the
/// title makes, step by step, of its bits.
const LOOKS: u32 = 128;

/// What the operations before `v` say of it.
pub(crate) fn of(p: &Clean, v: Value) -> Range {
    Alone { p, looks: LOOKS }.whole(v)
}

/// No run gives the unsigned `v` a value above this.
pub(crate) fn top(p: &Clean, v: Value) -> u32 {
    of(p, v).unsigned().1
}

/// How many low bits of the 32-bit `v` are 0 in every run.
pub(crate) fn low_zeros(p: &Clean, v: Value) -> u32 {
    of(p, v).low_zeros()
}

/// Knows the operations and nothing of the lines they stand in.
struct Alone<'a> {
    p: &'a Clean,
    looks: u32,
}

impl<'a> Ask<'a> for Alone<'a> {
    fn program(&self) -> &'a Clean {
        self.p
    }

    fn whole(&mut self, v: Value) -> Range {
        let d = self.p.def(v);
        // Free: a bound put on a long expression counts whatever stands before it.
        if let Op::Constant(k) = d.op {
            return Range::exact(k);
        }
        let Some(left) = self.looks.checked_sub(1) else { return made::any(d.ty) };
        self.looks = left;
        made::made(self, v)
    }

    fn real(&mut self, v: Value) -> Option<Ends> {
        self.looks = self.looks.checked_sub(1)?;
        made::real(self, v)
    }
}

/// Whether no run of the sum or the product `v` goes round 2^32.
pub(crate) fn stays(p: &Clean, v: Value) -> bool {
    let d = p.def(v);
    let most = |n: usize| top(p, d.args[n]);
    match d.op {
        Op::IntAdd => most(0).checked_add(most(1)).is_some(),
        Op::IntMul => most(0).checked_mul(most(1)).is_some(),
        Op::ShiftLeft => u64::from(most(0)) << most(1).min(31) <= u32::MAX.into(),
        _ => false,
    }
}

/// A number every value of the 32-bit `v` is a multiple of, at least 1.
pub(crate) fn step(p: &Clean, v: Value) -> u32 {
    step_in(p, v, DEPTH).max(1)
}

fn step_in(p: &Clean, v: Value, depth: u32) -> u32 {
    let d = p.def(v);
    // A sum or a product that wraps is a multiple of powers of two alone.
    let by_bits = 1 << low_zeros(p, v).min(31);
    let Some(depth) = depth.checked_sub(1) else { return by_bits };
    let of = |n: usize| step_in(p, d.args[n], depth);
    let common = |mut a: u32, mut b: u32| {
        while b != 0 {
            (a, b) = (b, a % b);
        }
        a
    };
    // `x * 8 + x * 4` is one product.
    let (of_it, times) = factor(p, v, depth);
    let whole = match d.op {
        _ if of_it != v => {
            if top(p, of_it).checked_mul(times).is_none() {
                return by_bits;
            }
            step_in(p, of_it, depth).saturating_mul(times)
        }
        Op::Constant(k) => k,
        Op::Select => common(of(1), of(2)),
        Op::IntAdd if stays(p, v) => common(of(0), of(1)),
        Op::IntMul if stays(p, v) => of(0).saturating_mul(of(1)),
        _ => 1,
    };
    whole.max(by_bits)
}

/// `v` as a value and the constant it is multiplied by, modulo 2^32: the sum of
/// two products of one value is one too.
pub(crate) fn factor(p: &Clean, v: Value, depth: u32) -> (Value, u32) {
    let d = p.def(v);
    let whole = matches!(d.op, Op::IntMul | Op::ShiftLeft | Op::IntAdd | Op::IntSub) && d.ty.width == 1 && d.ty.scalar.bits() == 32;
    let Some(depth) = depth.checked_sub(1).filter(|_| whole) else { return (v, 1) };
    let known = |n: usize| p.constant(d.args[n]);
    let (n, by) = match (d.op, known(0), known(1)) {
        (Op::IntMul, _, Some(k)) => (0, k),
        (Op::IntMul, Some(k), _) => (1, k),
        (Op::ShiftLeft, _, Some(k)) => (0, 1 << (k & 31)),
        (Op::IntAdd | Op::IntSub, None, None) => {
            let [a, b] = [0, 1].map(|n| factor(p, d.args[n], depth));
            let by = if d.op == Op::IntAdd { a.1.wrapping_add(b.1) } else { a.1.wrapping_sub(b.1) };
            return if a.0 == b.0 { (a.0, by) } else { (v, 1) };
        }
        _ => return (v, 1),
    };
    let (of, times) = factor(p, d.args[n], depth);
    (of, times.wrapping_mul(by))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::Build;
    use crate::clean::{Input, Scalar, Ty};
    use crate::compute::compute;

    /// Every operation on numbers up to the tops of its operands stays below
    /// the top said for it.
    #[test]
    fn no_number_is_above_its_top() {
        let two = [
            Op::And, Op::Or, Op::Xor, Op::UnsignedMin, Op::UnsignedMax, Op::IntAdd, Op::IntMul, Op::UnsignedMulHigh, Op::UnsignedDiv,
            Op::UnsignedRem, Op::ShiftRight, Op::ShiftLeft, Op::CountBits,
        ];
        let masks = [0, 1, 6, 0x1F, 0x3FF, 0x8000, 0xFFFF, 0x10_0000, 0x7FFF_FFFF, u32::MAX];
        for op in two {
            for a in masks {
                for (b, fixed) in masks.iter().flat_map(|&b| [(b, false), (b, true)]) {
                    let mut build = Build::new([1; 3]);
                    let [x, y] = [0, 1].map(|word| build.input(Input::RootConstant { slot: 0, word }, Ty::U32));
                    let [ka, kb] = [a, b].map(|k| build.u32(k));
                    let x = build.make(Op::And, Ty::U32, &[x, ka]);
                    let y = if fixed { kb } else { build.make(Op::And, Ty::U32, &[y, kb]) };
                    let args = &[x, y][..op.arity().unwrap()];
                    let v = build.make(op, Ty::U32, args);
                    let top = top(&build.finish(), v);
                    for x in [0, 1, 5, a >> 1, a.wrapping_sub(1), a, 0x5555_5555].map(|x| x & a) {
                        for y in [0, 1, 5, b >> 1, b.wrapping_sub(1), b, 0x3333_3333].map(|y| if fixed { b } else { y & b }) {
                            // Nobody divides by zero.
                            if let Some(made) = compute(op, Scalar::U32, Scalar::U32, &[x, y]) {
                                assert!(made <= top, "{op:?} of {x:#x} and {y:#x} is {made:#x}, above {top:#x}");
                            }
                        }
                    }
                }
            }
        }
    }

    /// The last ray of the widest dispatch the host lets through: its number,
    /// the probe it is for, and a mask that a count of 65,535 would drop.
    #[test]
    fn a_group_may_stand_past_what_d3d12_names() {
        let mut b = Build::new([32, 1, 1]);
        let group = [0, 1, 2].map(|n| b.input(Input::GroupId(n), Ty::U32));
        let ray = b.input(Input::DispatchThread(0), Ty::U32);
        let [five, seven, half] = [5, 7, 0xFFFF].map(|k| b.u32(k));
        let first = b.make(Op::ShiftLeft, Ty::U32, &[group[0], five]);
        let probe = b.make(Op::ShiftRight, Ty::U32, &[first, seven]);
        let low = b.make(Op::And, Ty::U32, &[group[0], half]);
        let p = b.finish();
        assert_eq!(group.map(|v| top(&p, v)), [(1 << 20) - 1, 65_534, 65_534]);
        assert_eq!([ray, probe, low].map(|v| top(&p, v)), [(1 << 25) - 1, ((1 << 20) - 1) >> 2, 0xFFFF]);
    }

    /// `x * 8 + x * 4` and its like are one product, and every number is one of
    /// its multiples.
    #[test]
    fn a_sum_of_products_has_their_common_step() {
        let mut b = Build::new([1; 3]);
        let word = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32);
        let [mask, one, two, three] = [0xFFFF, 1, 2, 3].map(|k| b.u32(k));
        let x = b.make(Op::And, Ty::U32, &[word, mask]);
        let [x2, x4, x8] = [one, two, three].map(|k| b.make(Op::ShiftLeft, Ty::U32, &[x, k]));
        let x12 = b.make(Op::IntAdd, Ty::U32, &[x8, x4]);
        let x24 = b.make(Op::ShiftLeft, Ty::U32, &[x12, one]);
        let x6 = b.make(Op::IntSub, Ty::U32, &[x8, x2]);
        let none = b.make(Op::IntSub, Ty::U32, &[x8, x8]);
        // Two different numbers have only the step both have.
        let other = b.make(Op::ShiftRight, Ty::U32, &[word, three]);
        let other = b.make(Op::And, Ty::U32, &[other, mask]);
        let y4 = b.make(Op::ShiftLeft, Ty::U32, &[other, two]);
        let both = b.make(Op::IntAdd, Ty::U32, &[x8, y4]);
        // One that may go round 2^32 is a multiple of powers of two alone.
        let wide = [three, two].map(|k| b.make(Op::ShiftLeft, Ty::U32, &[word, k]));
        let wide = b.make(Op::IntAdd, Ty::U32, &wide);
        let p = b.finish();
        assert_eq!([x12, x24, both, wide].map(|v| step(&p, v)), [12, 24, 4, 4]);
        assert_eq!([x12, x24, x6, wide].map(|v| factor(&p, v, 8).1), [12, 24, 6, 12]);
        assert_eq!([x12, x24, x6, wide].map(|v| factor(&p, v, 8).0), [x, x, x, word]);
        assert_eq!(factor(&p, none, 8), (x, 0));
        assert!(step(&p, none) >= 1);
    }

    /// The bits of a row and a column that do not touch, and one that is put
    /// together from every other bit.
    #[test]
    fn a_number_is_not_above_the_bits_it_may_have() {
        let mut b = Build::new([16, 16, 1]);
        let [x, y] = [0, 1].map(|n| b.input(Input::ThreadInGroup(n), Ty::U32));
        let [one, six, sixteen, odd, pairs] = [1, 6, 16, 0x5555, 0x3333].map(|k| b.u32(k));
        let row = b.make(Op::ShiftLeft, Ty::U32, &[y, six]);
        let row = b.make(Op::Or, Ty::U32, &[row, sixteen]);
        let cell = b.make(Op::IntAdd, Ty::U32, &[row, x]);
        let index = b.input(Input::GroupIndex, Ty::U32);
        let few = b.make(Op::And, Ty::U32, &[index, odd]);
        let moved = b.make(Op::ShiftRight, Ty::U32, &[few, one]);
        let near = b.make(Op::Or, Ty::U32, &[few, moved]);
        let near = b.make(Op::And, Ty::U32, &[near, pairs]);
        let p = b.finish();
        assert_eq!([row, cell, few, near].map(|v| top(&p, v)), [15 * 64 + 16, 15 * 64 + 31, 0x55, 0x33]);
    }

    #[test]
    fn an_index_made_bit_by_bit_has_a_top() {
        let mut b = Build::new([1; 3]);
        let x = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::BOOL);
        let (zero, one) = (b.u32(0), b.u32(1));
        let mut index = one;
        for _ in 0..7 {
            let bit = b.make(Op::Select, Ty::U32, &[x, one, zero]);
            let high = b.make(Op::ShiftLeft, Ty::U32, &[index, one]);
            index = b.make(Op::Or, Ty::U32, &[bit, high]);
        }
        assert_eq!(top(&b.finish(), index), 255);
    }
    /// Else `lower` would put the bound there again and again.
    #[test]
    fn a_bound_counts_behind_the_longest_expression() {
        let mut b = Build::new([1; 3]);
        let mut x = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32);
        for _ in 0..LOOKS {
            x = b.make(Op::Xor, Ty::U32, &[x, x]);
        }
        let five = b.u32(5);
        let held = b.make(Op::UnsignedMin, Ty::U32, &[x, five]);
        assert_eq!(top(&b.finish(), held), 5);
    }
}
