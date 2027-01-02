//! A byte address in a buffer of elements, taken apart: which element, and
//! which byte of it. The console's address is one sum,
//!
//! `index * stride + place of the field + number in a list * its step`,
//!
//! and its compiler puts the constants together and leaves out an index of 0,
//! which is how a buffer of one large structure is read. A term belongs to the
//! index when it is a multiple of the stride, whatever its number is.

use super::*;
use crate::clean::Offset;
use crate::range::{low_zeros, top};

/// `value * by`, one term of a sum.
#[derive(Debug, Clone, Copy)]
struct Term {
    value: Value,
    by: u32,
}

impl Lift<'_, '_> {
    /// The terms of `v * by`; constants go to `fixed`. A number of elements of
    /// `stride` bytes stays as it is.
    fn terms(&mut self, v: Value, by: u32, stride: u32, fixed: &mut u32, out: &mut Vec<Term>) {
        let mut d = *self.d.p.def(v);
        if matches!(d.op, Op::And | Op::IntMul) && self.known(d.args[0]).is_some() {
            d.args.swap(0, 1);
        }
        let right = Some(d.args[1]).filter(|&k| k != Value::NONE).and_then(|k| self.known(k));
        match (d.op, right) {
            (Op::Constant(k), _) => *fixed = fixed.wrapping_add(k.wrapping_mul(by)),
            _ if by != 0 && by.is_multiple_of(stride) => out.push(Term { value: v, by }),
            (Op::IntAdd, _) => d.args[..2].iter().for_each(|&a| self.terms(a, by, stride, fixed, out)),
            (Op::ShiftLeft, Some(k)) if k < 32 => self.terms(d.args[0], by << k, stride, fixed, out),
            (Op::IntMul, Some(k)) => self.terms(d.args[0], by.wrapping_mul(k), stride, fixed, out),
            // Bits put into zeros are added to them.
            (Op::Or, _) if self.apart(d.args[0], d.args[1]) => {
                d.args[..2].iter().for_each(|&a| self.terms(a, by, stride, fixed, out));
            }
            (Op::And, Some(mask)) if mask != 0 && mask & 1 == 0 => {
                let zeros = mask.trailing_zeros();
                let value = self.bits_from(d.args[0], zeros, mask >> zeros);
                out.push(Term { value, by: by << zeros });
            }
            _ => out.push(Term { value: v, by }),
        }
    }

    /// Whether no bit is in both.
    fn apart(&self, a: Value, b: Value) -> bool {
        let below = |a, b| u64::from(top(&self.d.p, a)) < 1 << low_zeros(&self.d.p, b).min(32);
        below(a, b) || below(b, a)
    }

    /// `v >> down & mask`, where `v` is itself moved as one move. It is right
    /// but for bits that go when it is moved up by `down` again.
    fn bits_from(&mut self, v: Value, down: u32, mask: u32) -> Value {
        let d = *self.d.p.def(v);
        let by = Some(d.args[1]).filter(|&k| k != Value::NONE).and_then(|k| self.known(k));
        let (op, from, by) = match (d.op, by) {
            (Op::ShiftRight, Some(k)) if k + down < 32 => (Op::ShiftRight, d.args[0], k + down),
            (Op::ShiftLeft, Some(k)) if (down..32).contains(&k) => (Op::ShiftLeft, d.args[0], k - down),
            (Op::ShiftLeft, Some(k)) if k < down => (Op::ShiftRight, d.args[0], down - k),
            _ => (Op::ShiftRight, v, down),
        };
        let k = self.word(by);
        let moved = self.int(op, &[from, k]);
        let there = u32::MAX >> down & if op == Op::ShiftRight { u32::MAX >> by } else { u32::MAX << by };
        if mask & there == there {
            return moved;
        }
        let mask = self.word(mask);
        self.int(Op::And, &[moved, mask])
    }

    /// The terms as one value again, each divided by `over`.
    fn sum(&mut self, terms: &[Term], over: u32) -> Option<Value> {
        let mut all = None;
        for t in terms {
            let v = self.times(t.value, t.by / over);
            all = Some(match all {
                Some(a) => self.int(Op::IntAdd, &[a, v]),
                None => v,
            });
        }
        all
    }

    fn times(&mut self, v: Value, by: u32) -> Value {
        let (op, k) = if by.is_power_of_two() { (Op::ShiftLeft, by.ilog2()) } else { (Op::IntMul, by) };
        let k = self.word(k);
        self.int(op, &[v, k])
    }

    /// Where `at` bytes from the start of element `index` are in a buffer of
    /// elements of `stride`; without an index from the start of the buffer.
    pub(super) fn element_at(&mut self, stride: u32, index: Option<Value>, at: Offset) -> Address {
        let (mut fixed, mut terms) = (at.fixed, Vec::new());
        if let Some(v) = at.value {
            self.terms(v, 1, stride, &mut fixed, &mut terms);
        }
        let (mut of, mut byte): (Vec<Term>, Vec<Term>) =
            terms.into_iter().partition(|t| t.by != 0 && t.by.is_multiple_of(stride));
        // A constant below 0 belongs to a number in a list, as in `list[i - 1]`.
        let (whole, fixed) = if fixed >> 31 == 1 { (0, fixed) } else { (fixed / stride, fixed % stride) };
        // An element of a few words whose word is chosen: the compiler makes
        // one move of `buffer[i / 4][i % 4]`, and a PC holds the element and the
        // word against their ends apart.
        if let [Term { value, by }] = byte[..]
            && matches!(stride, 8 | 16)
            && (index, fixed) == (None, 0)
            && by.is_power_of_two()
            && by < stride
            && u64::from(top(&self.d.p, value)) * u64::from(by) >= u64::from(stride)
        {
            let own = stride / by;
            let k = self.word(own.ilog2());
            of.push(Term { value: self.int(Op::ShiftRight, &[value, k]), by: stride });
            let mask = self.word(own - 1);
            byte = vec![Term { value: self.int(Op::And, &[value, mask]), by }];
        }
        of.extend(index.map(|value| Term { value, by: stride }));
        let index = match self.sum(&of, stride) {
            None => self.word(whole),
            Some(v) if whole == 0 => v,
            Some(v) => {
                let whole = self.word(whole);
                self.int(Op::IntAdd, &[v, whole])
            }
        };
        let value = self.sum(&byte, 1);
        Address::Element { index, byte: Offset { value, fixed } }
    }
}
