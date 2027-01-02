//! `precise` sums of products, in one rounding where the host has an operation
//! for it.
//!
//! The console adds a product to a number in one instruction that rounds twice.
//! A card of today has none: a product and a sum are two instructions. It has
//! one that rounds once, and nobody asks a `precise` value for the second
//! rounding: what counts is that two passes that compute one position agree to
//! the bit. So the choice is a rule on the sum alone, which gives the same
//! expression the same form in every program:
//!
//! - of a product and a number, the product goes into the sum, whether the
//!   console had it there, or apart because someone else reads it too;
//! - of two products the console may take either, and one program is not like the
//!   other: the one with the number that stands further on in one buffer goes in,
//!   as of the rows of one matrix;
//! - a value from several arms may be a product in one of them.
//!
//! How a program types, groups or addresses the numbers is no part of the sum:
//! a word that somebody also reads as a whole number stands where it stood.
//!
//! Where nothing tells two products apart, or one may hide there, the sum stays
//! a product, a product and a sum if it is part of a position. No other value is
//! computed by two passes that must agree: there the first one goes in.
//!
//! A sum that becomes a place alone stays as the console rounds it.

use crate::clean::{Address, Clean, Join, Offset, Op, ResourceId, Scalar, Stmt, Value};
use crate::edit::each_line;
use crate::numbers::numbers;
use crate::uses::{goes, sets};

/// How often names and signs of a value are looked through.
const LOOKS: u32 = 4;

/// What one side of a sum is.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    /// A `precise` product, and whether its sign is turned.
    Product(Value, bool),
    /// Perhaps one: it is not seen from here.
    Perhaps,
    Number,
}

/// A number straight from memory: its resource, what is computed of its address
/// and what is fixed.
type Stands = (ResourceId, [Option<Value>; 2], u32);

struct Sums {
    sets: Vec<Vec<Value>>,
}

impl Sums {
    fn side(&self, p: &Clean, v: Value, looks: u32) -> Side {
        let d = p.def(v);
        let Some(looks) = looks.checked_sub(1) else { return Side::Perhaps };
        let hidden = |v: &Value| self.side(p, *v, looks) != Side::Number;
        match d.op {
            Op::FloatMul => Side::Product(v, false),
            Op::FloatNeg => match self.side(p, d.args[0], looks) {
                Side::Product(v, turned) => Side::Product(v, !turned),
                other => other,
            },
            // The bits of a word are the word: a product that went by as a whole
            // number is the same one.
            Op::Bits if word(p, v) && word(p, d.args[0]) => self.side(p, d.args[0], looks),
            Op::Bits if hidden(&d.args[0]) => Side::Perhaps,
            Op::Part(n) if p.def(d.args[0]).op == Op::Vector => self.side(p, p.def(d.args[0]).args[usize::from(n)], looks),
            Op::Part(_) if matches!(p.def(d.args[0]).op, Op::Join(_) | Op::Select) => Side::Perhaps,
            Op::Join(Join(j)) if self.sets[j as usize].iter().any(hidden) => Side::Perhaps,
            Op::Select if d.args[1..3].iter().any(hidden) => Side::Perhaps,
            _ => Side::Number,
        }
    }

    /// The operands of the sum `v`: the product that goes into it, whether its
    /// sign is turned, and what it is added to. Where nothing tells which one it
    /// is, it is the first if the sum is `free`: no position hangs on it.
    fn inside(&self, p: &Clean, v: Value, free: bool) -> Option<(Value, bool, Value)> {
        let [a, b, ..] = p.def(v).args;
        let sides = [a, b].map(|v| self.side(p, v, LOOKS));
        let first = match sides {
            [Side::Product(..), Side::Number] => true,
            [Side::Number, Side::Product(..)] => false,
            [Side::Product(x, _), Side::Product(y, _)] => later(p, x, y).or(free.then_some(true))?,
            [Side::Product(..), Side::Perhaps] if free => true,
            [Side::Perhaps, Side::Product(..)] if free => false,
            _ => return None,
        };
        let (side, more) = if first { (sides[0], b) } else { (sides[1], a) };
        let Side::Product(product, turned) = side else { return None };
        Some((product, turned, more))
    }
}

/// Whether the numbers of the product `x` stand behind those of `y`, as those of
/// the next row or column do. `None` where no two of them are of one object, or
/// one says this and one that.
fn later(p: &Clean, x: Value, y: Value) -> Option<bool> {
    let [of_x, of_y] = [x, y].map(|v| [0, 1].map(|n| stands(p, p.def(v).args[n])));
    let mut said = None;
    for a in of_x.into_iter().flatten() {
        for b in of_y.into_iter().flatten() {
            if a.0 != b.0 || a.2 == b.2 || !a.1.iter().zip(b.1).all(|(a, b)| same(p, *a, b)) {
                continue;
            }
            if said.replace(a.2 > b.2).is_some_and(|before| before != (a.2 > b.2)) {
                return None;
            }
        }
    }
    said
}

/// Whether two numbers are one, or computed alike: that nobody has put them
/// together says nothing of the sum.
fn same(p: &Clean, a: Option<Value>, b: Option<Value>) -> bool {
    fn alike(p: &Clean, a: Value, b: Value, looks: u32) -> bool {
        let (x, y) = (p.def(a), p.def(b));
        let here = x.op == y.op && x.ty == y.ty && x.op.pure();
        a == b || here && looks > 0 && x.args.iter().zip(y.args).all(|(&a, b)| {
            a == b || a != Value::NONE && b != Value::NONE && alike(p, a, b, looks - 1)
        })
    }
    match (a, b) {
        (Some(a), Some(b)) => alike(p, a, b, LOOKS),
        (a, b) => a == b,
    }
}

/// Whether `v` is one component of 32 bits.
fn word(p: &Clean, v: Value) -> bool {
    let ty = p.ty(v);
    ty.width == 1 && ty.scalar.bits() == 32
}

/// Where a number stands that comes straight from memory. Another program may
/// read the same word as a whole number, in a wider read or with a part of the
/// address computed, so none of that may change the answer.
fn stands(p: &Clean, v: Value) -> Option<Stands> {
    let (mut from, mut n) = (v, None);
    let a = loop {
        let d = p.def(from);
        if d.ty.scalar.bits() != 32 {
            return None;
        }
        match (d.op, n) {
            (Op::Bits | Op::FirstLane, _) => from = d.args[0],
            (Op::Part(part), None) => (from, n) = (d.args[0], Some(part)),
            (Op::Vector, Some(part)) => (from, n) = (d.args[usize::from(part)], None),
            (Op::Access(a), _) => break p.access(a),
            _ => return None,
        }
    };
    let (index, byte) = match a.at {
        Address::Bytes(o) => (None, o),
        Address::Element { index, byte } => (Some(index), byte),
        _ => return None,
    };
    let (value, fixed) = apart(p, byte);
    Some((a.on?.resource, [index, value], fixed.wrapping_add(4 * n.map_or(0, u32::from))))
}

/// An address as what is computed of it and what is fixed, wherever the sum of
/// the two stands.
fn apart(p: &Clean, Offset { mut value, mut fixed }: Offset) -> (Option<Value>, u32) {
    while let Some(d) = value.map(|v| p.def(v)).filter(|d| d.op == Op::IntAdd) {
        let [x, y, ..] = d.args;
        let Some((more, by)) = p.constant(y).map(|by| (x, by)).or(p.constant(x).map(|by| (y, by))) else { break };
        (value, fixed) = (Some(more), fixed.wrapping_add(by));
    }
    (value, fixed)
}

pub(super) fn run(p: &mut Clean) -> bool {
    if !p.values.iter().any(|d| matches!(d.op, Op::MulAdd | Op::FloatMul) && d.ty.scalar == Scalar::F32) {
        return false;
    }
    let goes = goes(p, &numbers(p));
    let place = |v: Value| goes.get(v.0 as usize).is_some_and(|g| g.place && !g.position);
    let positioned = |v: Value| goes.get(v.0 as usize).is_some_and(|g| g.position);
    // One form first: what the console adds in one instruction is a product and
    // a sum like any other.
    each_line(p, |e, line| {
        let &mut Stmt::Let(v) = line else { return false };
        let d = *e.p.def(v);
        if d.op != Op::MulAdd || d.ty.scalar != Scalar::F32 || place(v) {
            return false;
        }
        let [a, b, c, _] = d.args;
        let product = e.make(Op::FloatMul, d.ty, &[a, b], v);
        e.p.values[v.0 as usize] = e.def(Op::FloatAdd, d.ty, &[product, c], v);
        true
    });
    let sums = Sums { sets: sets(p) };
    let inside: Vec<_> = (0..p.values.len() as u32)
        .map(Value)
        .map(|v| {
            let d = p.def(v);
            (d.op == Op::FloatAdd && d.ty.scalar == Scalar::F32 && !place(v)).then(|| sums.inside(p, v, !positioned(v))).flatten()
        })
        .collect();
    each_line(p, |e, line| {
        let &mut Stmt::Let(v) = line else { return false };
        let Some((product, turned, more)) = inside.get(v.0 as usize).copied().flatten() else { return false };
        let ty = e.p.ty(v);
        let [mut a, b, ..] = e.p.def(product).args;
        if turned {
            a = e.make(Op::FloatNeg, ty, &[a], v);
        }
        e.p.values[v.0 as usize] = e.def(Op::Fused, ty, &[a, b, more], v);
        true
    });
    true
}

/// Where the host has no fused sum by name: a sum on the way to a position that
/// the console fuses is the one it rounds twice, a product and a sum
/// ([`super::products`]). A `mad` leaves the rounding to the driver, and another
/// pass may have the same sum `precise`.
pub(super) fn twice(p: &mut Clean) -> bool {
    if !p.values.iter().any(|d| matches!(d.op, Op::Fused | Op::FusedZero)) {
        return false;
    }
    let goes = goes(p, &numbers(p));
    each_line(p, |e, line| {
        let &mut Stmt::Let(v) = line else { return false };
        let op = match e.p.def(v).op {
            Op::Fused => Op::MulAdd,
            Op::FusedZero => Op::MulAddZero,
            _ => return false,
        };
        let on_the_way = goes.get(v.0 as usize).is_some_and(|g| g.position);
        if on_the_way {
            e.p.values[v.0 as usize].op = op;
        }
        on_the_way
    })
}

#[cfg(test)]
#[path = "sums_tests.rs"]
mod tests;
