//! Whole sums taken apart: what is added and taken away again, the rest of a
//! division, and the thread that is the group's number less.

use super::lines::Walk;
use super::made::Ask;
use super::number::{ROUND, Range};
use crate::clean::{Input, Op, Value};

/// How many products a sum is taken apart into.
const TERMS: usize = 12;

/// How many operations a product with constants is followed back.
const DEPTH: u32 = 6;

/// A part of a sum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    One,
    /// A coordinate of the thread in its group.
    Thread(u8),
    Of(Value),
}

impl Walk<'_> {
    /// The divisor where `x - taken` is the rest of a division of `x`, which
    /// is written `x - x / 10 * 10`.
    pub(super) fn rest_of(&mut self, x: Value, taken: Value) -> Option<u32> {
        let (quotient, times) = self.multiple(taken, DEPTH);
        let d = *self.p.def(quotient);
        let divided = d.op == Op::UnsignedDiv || d.op == Op::SignedDiv && self.whole(x).signed().0 >= 0;
        if !divided || self.origin(d.args[0]) != self.origin(x) {
            return None;
        }
        self.p.constant(d.args[1]).filter(|&by| by == times && (1..1 << 31).contains(&by))
    }

    /// `v` as a sum of products with constants: what is added and taken away
    /// again is no part of it, and `x` less `width` times the number of the group
    /// is the thread in it.
    pub(super) fn sum(&mut self, v: Value) -> Range {
        let Some(mut parts) = self.parts(v) else { return Range::ANY };
        let threads = self.p.stage.threads();
        for n in 0..parts.len() {
            let (Part::Of(whole), k) = parts[n] else { continue };
            if let (Op::Input(Input::DispatchThread(axis)), Some(threads)) = (self.p.def(whole).op, threads) {
                parts[n].0 = Part::Thread(axis);
                let group = |part: Part| matches!(part, Part::Of(g) if self.p.def(g).op == Op::Input(Input::GroupId(axis)));
                let more = k.wrapping_mul(threads[usize::from(axis)]);
                match parts.iter_mut().find(|part| group(part.0)) {
                    Some(group) => group.1 = group.1.wrapping_add(more),
                    None => return Range::ANY,
                }
            }
        }
        let mut sum = Range::exact(0);
        for (part, k) in parts.into_iter().filter(|part| part.1 != 0) {
            let of = match part {
                Part::One => Range::exact(1),
                Part::Thread(axis) => self.thread(axis, threads.map_or(1, |t| t[usize::from(axis)])),
                Part::Of(v) => self.whole(v),
            };
            sum = sum.plus(of.times(Range::exact(k)));
        }
        sum
    }

    /// The parts of a sum, each with its constant, modulo 2^32.
    fn parts(&self, v: Value) -> Option<Vec<(Part, u32)>> {
        let (mut parts, mut left) = (Vec::<(Part, u32)>::new(), vec![(v, 1u32)]);
        for _ in 0..2 * TERMS {
            let Some((v, k)) = left.pop() else { return Some(parts) };
            let v = self.origin(v);
            let d = self.p.def(v);
            let known = |n: usize| self.p.constant(d.args[n]);
            let whole = d.ty.width == 1 && d.ty.scalar.bits() == 32;
            let (part, k) = match d.op {
                Op::Constant(c) if whole => (Part::One, c.wrapping_mul(k)),
                Op::IntAdd if whole => {
                    left.extend([(d.args[0], k), (d.args[1], k)]);
                    continue;
                }
                Op::IntSub if whole => {
                    left.extend([(d.args[0], k), (d.args[1], k.wrapping_neg())]);
                    continue;
                }
                Op::IntMul | Op::ShiftLeft if whole && let Some((n, by)) = product(d.op, [known(0), known(1)]) => {
                    left.push((d.args[n], k.wrapping_mul(by)));
                    continue;
                }
                _ => (Part::Of(v), k),
            };
            match parts.iter_mut().find(|p| p.0 == part) {
                Some(there) => there.1 = there.1.wrapping_add(k),
                None => parts.push((part, k)),
            }
        }
        None
    }

    /// A coordinate in the group, and what was asked of it.
    fn thread(&self, axis: u8, count: u32) -> Range {
        Range::up_to(count - 1).meet(self.told_of(Input::ThreadInGroup(axis)))
    }

    /// `y * width + x`: a question about a coordinate says something of it too.
    pub(super) fn group_index(&self) -> Range {
        let Some(threads) = self.p.stage.threads() else { return Range::ANY };
        let (mut sum, mut step) = (Range::exact(0), 1);
        for (n, count) in (0..).zip(threads) {
            sum = sum.plus(self.thread(n, count).times(Range::exact(step)));
            step *= count;
        }
        sum
    }

    /// A number `v` is a multiple of: of one that goes round 2^32 on the way that
    /// is not said.
    pub(super) fn step(&mut self, v: Value) -> u32 {
        let (of, times) = self.multiple(v, DEPTH);
        let high = i64::from(self.range(of).unsigned().1);
        let stays = high.checked_mul(times.into()).is_some_and(|high| high < ROUND);
        if stays { times.max(1) } else { 1 }
    }

    /// `v` as a value and the constant it is multiplied by.
    fn multiple(&self, v: Value, depth: u32) -> (Value, u32) {
        let v = self.origin(v);
        let d = self.p.def(v);
        let Some(depth) = depth.checked_sub(1).filter(|_| matches!(d.op, Op::IntMul | Op::ShiftLeft | Op::IntAdd))
        else {
            return (v, 1);
        };
        let known = |n: usize| self.p.constant(d.args[n]);
        if let Some((n, by)) = product(d.op, [known(0), known(1)]) {
            let (of, times) = self.multiple(d.args[n], depth);
            return (of, times.wrapping_mul(by));
        }
        if d.op == Op::IntAdd && known(0).is_none() && known(1).is_none() {
            let [a, b] = [0, 1].map(|n| self.multiple(d.args[n], depth));
            if a.0 == b.0 {
                return (a.0, a.1.wrapping_add(b.1));
            }
        }
        (v, 1)
    }
}

/// Which operand of a product with a constant is the other one, and the
/// constant.
fn product(op: Op, known: [Option<u32>; 2]) -> Option<(usize, u32)> {
    match (op, known) {
        (Op::IntMul, [_, Some(k)]) => Some((0, k)),
        (Op::IntMul, [Some(k), _]) => Some((1, k)),
        (Op::ShiftLeft, [_, Some(k)]) => Some((0, 1 << (k & 31))),
        _ => None,
    }
}
