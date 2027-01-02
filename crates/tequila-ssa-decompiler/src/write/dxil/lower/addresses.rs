//! Every access to a raw or structured buffer by one byte address that DXIL
//! takes: a multiple of 4, or of 2 for halves, that does not wrap where the
//! view has a size.
//!
//! The console compares element and offset with the size before it adds them,
//! so what is past the end stays there. Here a sum could wrap back into the
//! buffer: its terms are held low enough that it cannot, and high enough that
//! the address is still past every buffer. The bound of the view answers the
//! rest: a read gives 0, a write is dropped.
//!
//! A buffer bound by its address alone has no size, so nothing would drop what
//! is past its end: a limit would only move a wrong access almost 4 GiB away.
//! Its sums stay as the program has them.

use crate::clean::{Address, Bound, Class, Clean, Def, Offset, Op, Scalar, Shape, Stmt, Ty, Value, What};
use crate::edit::{Edit, each_line};
use crate::range::{low_zeros, top};
use crate::write::dxil::Options;

/// The most bytes a host view starts before the console's
/// ([`crate::write::dxil::StartWords`]).
const START: u32 = 15;

/// The last address a computed part may have when little is added to it. No
/// buffer reaches the 4 KiB above. One number for all fields of an element, so
/// that they share the operation.
const LAST: u32 = !0xFFF;

/// The last value of each of two computed parts: half the range, which is more
/// than any buffer has.
const LAST_OF_TWO: u32 = LAST / 2;

pub(super) fn run(p: &mut Clean, _: &Options) -> bool {
    each_line(p, |e, line| {
        let (Stmt::Let(v) | Stmt::Do(v)) = *line else { return false };
        let Op::Access(id) = e.p.def(v).op else { return false };
        let a = *e.p.access(id);
        let Some(on) = a.on else { return false };
        let r = &e.p.resources[on.resource.0 as usize];
        if !matches!(r.class, Class::Read | Class::Write) || matches!(r.bound, Bound::Held(_)) {
            return false;
        }
        let sized = !matches!(r.bound, Bound::Root { .. });
        let at = match (a.at, r.shape) {
            (Address::Element { index, byte }, Shape::Structured { stride }) if stride != 0 => {
                Some(element(e, v, index, byte, stride, sized))
            }
            (Address::Bytes(o), Shape::Bytes | Shape::Structured { .. }) => {
                let ty = e.p.ty(if let What::Store { data, .. } = a.what { data } else { v });
                held(e, v, o, ty.scalar.bits() / 8, ty.width.into(), sized)
            }
            _ => None,
        };
        let Some(at) = at else { return false };
        e.p.accesses[id.0 as usize].at = Address::Bytes(at);
        true
    })
}

pub(super) fn gone(p: &Clean, d: &Def, _: &Options) -> bool {
    let Op::Access(a) = d.op else { return false };
    let a = p.access(a);
    let shape = a.on.map(|on| p.resources[on.resource.0 as usize].shape);
    matches!(a.at, Address::Element { .. }) && shape != Some(Shape::Structured { stride: 0 })
}

/// `min(v, last)`, or `v` where it is never more.
pub(super) fn at_most(e: &mut Edit, v: Value, last: u32, line: Value) -> Value {
    if top(e.p, v) <= last {
        return v;
    }
    let last = e.constant(Scalar::U32, last);
    e.make(Op::UnsignedMin, Ty::U32, &[v, last], line)
}

/// Element and offset as one offset. The index is held, not the product: one
/// operation for both, and the product is right for every index.
fn element(e: &mut Edit, line: Value, index: Value, byte: Offset, stride: u32, sized: bool) -> Offset {
    if let Some(n) = e.p.constant(index) {
        let start = n.checked_mul(stride).and_then(|start| start.checked_add(byte.fixed));
        return Offset { value: byte.value, fixed: start.unwrap_or(LAST_OF_TWO) };
    }
    let last = if byte.value.is_some() { LAST_OF_TWO } else { LAST };
    let index = if sized { at_most(e, index, last / stride, line) } else { index };
    let times = e.constant(Scalar::U32, stride);
    let mut start = e.make(Op::IntMul, Ty::U32, &[index, times], line);
    if let Some(more) = byte.value {
        let more = if sized { at_most(e, more, LAST_OF_TWO, line) } else { more };
        start = e.make(Op::IntAdd, Ty::U32, &[start, more], line);
    }
    Offset { value: Some(start), fixed: byte.fixed }
}

/// `o` with a computed part that is a multiple of `unit` and, in a view with a
/// size, low enough for `width` of them; `None` where it is already.
fn held(e: &mut Edit, line: Value, o: Offset, unit: u32, width: u32, sized: bool) -> Option<Offset> {
    let mut value = o.value?;
    let mut fixed = o.fixed;
    if low_zeros(e.p, value) < unit.trailing_zeros() {
        // The console drops the low bits of the whole sum.
        if !fixed.is_multiple_of(unit) {
            let kept = if sized { at_most(e, value, LAST.checked_sub(fixed)?, line) } else { value };
            let part = e.constant(Scalar::U32, fixed);
            value = e.make(Op::IntAdd, Ty::U32, &[kept, part], line);
            fixed = 0;
        }
        let whole = e.constant(Scalar::U32, !(unit - 1));
        value = e.make(Op::And, Ty::U32, &[value, whole], line);
    }
    if sized {
        let above = fixed.checked_add(unit * width + START)?;
        let last = if above <= !LAST { LAST } else { !above & !3 };
        value = at_most(e, value, last, line);
    }
    let new = Offset { value: Some(value), fixed };
    (new != o).then_some(new)
}

#[cfg(test)]
#[path = "addresses_tests.rs"]
mod tests;
