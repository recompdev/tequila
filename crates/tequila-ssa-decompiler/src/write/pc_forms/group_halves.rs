//! Halves of a word in group memory that is read as words too. A PC has arrays
//! of halves and arrays of words, not one memory seen as both.
//!
//! A half is read out of its word. It is stored in two atomic steps, so that
//! the lane that stores the other half loses nothing. Between the two the half
//! is 0, and of two lanes that store different numbers to one half neither
//! wins: both need a barrier on the console too. Where every access takes
//! halves there is nothing to do.

use crate::clean::{Access, AccessId, Address, Atomic, Clean, Def, Offset, Op, Scalar, Stmt, Ty, Value, What};
use crate::edit::{Edit, each_line};
use crate::range::low_zeros;

pub(super) fn run(p: &mut Clean) -> bool {
    let mut sizes = [false; 2];
    for d in &p.values {
        let Op::Access(id) = d.op else { continue };
        let a = p.access(id);
        if a.on.is_none() {
            let of = if let What::Store { data, .. } | What::Atomic { data, .. } = a.what { p.ty(data) } else { d.ty };
            sizes[usize::from(of.scalar.bits() == 16)] = true;
        }
    }
    sizes == [true; 2] && each_line(p, half)
}

fn half(e: &mut Edit, line: &mut Stmt) -> bool {
    let (Stmt::Let(v) | Stmt::Do(v)) = *line else { return false };
    let d = *e.p.def(v);
    let Op::Access(id) = d.op else { return false };
    let a = *e.p.access(id);
    let (None, Address::Bytes(at)) = (a.on, a.at) else { return false };
    match a.what {
        What::Load { .. } if d.ty.scalar.bits() == 16 => {
            let parts: Vec<Value> = (0..d.ty.width).map(|k| load(e, v, &a, place(at, k), d.ty.scalar)).collect();
            e.p.values[v.0 as usize] = e.def(Op::Vector, d.ty, &parts, v);
        }
        What::Store { data, .. } if e.p.ty(data).scalar.bits() == 16 => {
            for k in 0..e.p.ty(data).width {
                store(e, v, &a, place(at, k), data, k);
            }
            e.drop_line();
        }
        _ => return false,
    }
    true
}

fn place(at: Offset, k: u8) -> Offset {
    Offset { fixed: at.fixed.wrapping_add(2 * u32::from(k)), ..at }
}

/// Where the half is in its word.
enum Bit {
    High(bool),
    /// 0 or 16.
    At(Value),
}

fn bit(e: &mut Edit, at: Offset, line: Value) -> Bit {
    let Some(value) = at.value.filter(|&v| low_zeros(e.p, v) < 2) else { return Bit::High(at.fixed & 2 != 0) };
    let mut byte = value;
    if at.fixed & 2 != 0 {
        let fixed = e.constant(Scalar::U32, at.fixed);
        byte = e.make(Op::IntAdd, Ty::U32, &[value, fixed], line);
    }
    let [two, three] = [2, 3].map(|k| e.constant(Scalar::U32, k));
    let high = e.make(Op::And, Ty::U32, &[byte, two], line);
    Bit::At(e.make(Op::ShiftLeft, Ty::U32, &[high, three], line))
}

/// The line of `a` on the word that holds `at`.
fn whole(e: &mut Edit, line: Value, a: &Access, at: Offset, what: What) -> Value {
    e.p.accesses.push(Access { at: Address::Bytes(at), what, ..*a });
    let op = Op::Access(AccessId(e.p.accesses.len() as u32 - 1));
    e.p.add(Def { op, ty: Ty::U32, ..*e.p.def(line) })
}

fn load(e: &mut Edit, line: Value, a: &Access, at: Offset, of: Scalar) -> Value {
    let word = whole(e, line, a, at, What::Load { mask: 1, level: None });
    e.line(Stmt::Let(word));
    match bit(e, at, line) {
        Bit::High(high) => e.make(Op::Half(high.into()), Ty::one(of), &[word], line),
        Bit::At(count) => {
            let word = e.make(Op::ShiftRight, Ty::U32, &[word, count], line);
            e.make(Op::Half(0), Ty::one(of), &[word], line)
        }
    }
}

fn store(e: &mut Edit, line: Value, a: &Access, at: Offset, data: Value, k: u8) {
    let Ty { scalar, width } = e.p.ty(data);
    let mut half = if width == 1 { data } else { e.make(Op::Part(k), Ty::one(scalar), &[data], line) };
    if scalar == Scalar::F16 {
        half = e.make(Op::Bits, Ty::one(Scalar::U16), &[half], line);
    }
    let none = e.constant(Scalar::U16, 0);
    let (keep, set) = match bit(e, at, line) {
        Bit::High(false) => (e.constant(Scalar::U32, 0xFFFF_0000), e.make(Op::PackHalves, Ty::U32, &[half, none], line)),
        Bit::High(true) => (e.constant(Scalar::U32, 0xFFFF), e.make(Op::PackHalves, Ty::U32, &[none, half], line)),
        Bit::At(count) => {
            let low = e.constant(Scalar::U32, 0xFFFF);
            let here = e.make(Op::ShiftLeft, Ty::U32, &[low, count], line);
            let word = e.make(Op::PackHalves, Ty::U32, &[half, none], line);
            (e.make(Op::Not, Ty::U32, &[here], line), e.make(Op::ShiftLeft, Ty::U32, &[word, count], line))
        }
    };
    for (op, data) in [(Atomic::And, keep), (Atomic::Or, set)] {
        let step = whole(e, line, a, at, What::Atomic { op, data, against: None });
        e.line(Stmt::Do(step));
    }
}
