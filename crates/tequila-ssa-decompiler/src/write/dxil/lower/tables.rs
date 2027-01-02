//! Reads of the arrays a program holds itself (`static const`).
//!
//! At a known place it is the numbers themselves. Of two or three elements the
//! index picks one: the driver writes less for that than for memory. Small
//! whole numbers that fit in one word together are bits of a constant where
//! lanes read different ones; one read for the whole wave costs next to
//! nothing. The others stay an array, as a PC compiler has them, and the read is held inside
//! it: past its end lies whatever the driver put there.

use super::addresses::at_most;
use crate::clean::{Address, Bound, Clean, Compare, Offset, Op, Scalar, Shape, Stmt, Ty, Value, What};
use crate::edit::{Edit, each_line};
use crate::write::dxil::Options;

/// The most elements that are picked by compares.
const FEW: u32 = 3;

pub(super) fn run(p: &mut Clean, _: &Options) -> bool {
    // Copies: the lines change while the words are read.
    let words = |b: &Bound| if let Bound::Held(words) = b { Some(words.clone()) } else { None };
    let tables: Vec<Option<Vec<u32>>> = p.resources.iter().map(|r| words(&r.bound)).collect();
    if tables.iter().all(Option::is_none) {
        return false;
    }
    each_line(p, |e, line| {
        let Stmt::Let(v) = *line else { return false };
        let d = *e.p.def(v);
        let Op::Access(id) = d.op else { return false };
        let a = *e.p.access(id);
        let Some(on) = a.on else { return false };
        let Some(words) = &tables[on.resource.0 as usize] else { return false };
        // `emit` has no rule for what is left alone here.
        if !matches!(a.what, What::Load { level: None, .. }) || d.ty.scalar.bits() != 32 {
            return false;
        }
        let read = Read { v, ty: d.ty, words };
        let end = 4 * words.len() as u32;
        let size = 4 * u32::from(d.ty.width);
        let at = match (a.at, e.p.resources[on.resource.0 as usize].shape) {
            (Address::Bytes(at), _) => at,
            (Address::Element { index, byte }, Shape::Structured { stride }) if stride != 0 => {
                let rows = end / stride;
                match e.p.constant(index) {
                    Some(n) => Offset { fixed: n.wrapping_mul(stride).wrapping_add(byte.fixed), ..byte },
                    None if rows <= FEW && byte.value.is_none() => {
                        read.pick(e, index, (0..rows).map(|n| n * stride + byte.fixed));
                        return true;
                    }
                    None if stride == 4 && byte.value.is_none() && read.bits(e, index, byte.fixed) => return true,
                    None => {
                        let times = e.constant(Scalar::U32, stride);
                        let mut start = e.make(Op::IntMul, Ty::U32, &[index, times], v);
                        if let Some(more) = byte.value {
                            start = e.make(Op::IntAdd, Ty::U32, &[start, more], v);
                        }
                        Offset { value: Some(start), fixed: byte.fixed }
                    }
                }
            }
            _ => return false,
        };
        let Some(value) = at.value else {
            let of = read.element(e, at.fixed);
            let is = e.def(Op::Vector, d.ty, &of, v);
            e.p.values[v.0 as usize] = is;
            return true;
        };
        let held = match end.checked_sub(size).and_then(|last| last.checked_sub(at.fixed)) {
            Some(last) => Offset { value: Some(at_most(e, value, last & !3, v)), fixed: at.fixed },
            None => Offset { value: None, fixed: 0 },
        };
        e.p.accesses[id.0 as usize].at = Address::Bytes(held);
        true
    })
}

/// A read of an array and the words of it.
struct Read<'a> {
    v: Value,
    ty: Ty,
    words: &'a [u32],
}

impl Read<'_> {
    /// What stands from byte `at` on; 0 past the end, where nobody reads.
    fn element(&self, e: &mut Edit, at: u32) -> Vec<Value> {
        let first = at as usize / 4;
        let of = |n: usize| self.words.get(first + n).copied().unwrap_or(0);
        (0..usize::from(self.ty.width)).map(|n| e.constant(self.ty.scalar, of(n))).collect()
    }

    /// An array of small whole numbers as one constant, the element at `index`
    /// shifted down to its low bits; `false` where they do not fit in a word or
    /// the wave reads one of them. One number throughout is that number.
    fn bits(&self, e: &mut Edit, index: Value, from: u32) -> bool {
        if self.words.iter().all(|w| *w == self.words[0]) {
            let one = vec![e.constant(self.ty.scalar, self.words[0]); usize::from(self.ty.width)];
            e.p.values[self.v.0 as usize] = e.def(Op::Vector, self.ty, &one, self.v);
            return true;
        }
        if e.p.def(index).uniform {
            return false;
        }
        let whole = matches!(self.ty.scalar, Scalar::U32 | Scalar::I32) && self.ty.width == 1;
        let rows = self.words.len() as u32;
        let most = self.words.iter().max().map_or(0, |w| u32::BITS - w.leading_zeros());
        // Four bits where there is room: the shift is then the place in bytes,
        // which is often there.
        let each = [4, 1, 2, 8].into_iter().find(|&each| most <= each && rows * each <= u32::BITS);
        let (true, Some(each)) = (whole && from.is_multiple_of(4) && from / 4 < rows, each) else { return false };
        let packed = self.words.iter().rev().fold(0, |all, w| all << (each & 31) | w);
        let [packed, times, mask] =
            [packed >> (from / 4 * each), each, (1 << each) - 1].map(|k| e.constant(Scalar::U32, k));
        let shift = e.make(Op::IntMul, Ty::U32, &[index, times], self.v);
        let low = e.make(Op::ShiftRight, Ty::U32, &[packed, shift], self.v);
        let one = e.make(Op::And, Ty::U32, &[low, mask], self.v);
        let whole = if self.ty == Ty::U32 { *e.p.def(one) } else { e.def(Op::Bits, self.ty, &[one], self.v) };
        e.p.values[self.v.0 as usize] = whole;
        true
    }

    /// One of the elements at `places`, by its number; the last for all others.
    fn pick(&self, e: &mut Edit, index: Value, places: impl DoubleEndedIterator<Item = u32>) {
        let elements: Vec<Vec<Value>> = places.map(|at| self.element(e, at)).collect();
        let (last, others) = elements.split_last().expect("an array has elements");
        let is: Vec<Value> = (0..others.len() as u32)
            .map(|n| {
                let n = e.constant(Scalar::U32, n);
                e.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[index, n], self.v)
            })
            .collect();
        let one = Ty::one(self.ty.scalar);
        let parts: Vec<Value> = (0..last.len())
            .map(|part| {
                let mut x = last[part];
                for (is, element) in is.iter().zip(others).rev() {
                    // Columns that hold one number need no question.
                    if e.p.constant(element[part]) != e.p.constant(x) {
                        x = e.make(Op::Select, one, &[*is, element[part], x], self.v);
                    }
                }
                x
            })
            .collect();
        let whole = e.def(Op::Vector, self.ty, &parts, self.v);
        e.p.values[self.v.0 as usize] = whole;
    }
}

#[cfg(test)]
#[path = "tables_tests.rs"]
mod tests;
