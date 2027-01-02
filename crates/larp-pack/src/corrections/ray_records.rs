// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! The place of a ray's record is counted in whole numbers.
//!
//! The traced reflections keep a record of three words for each of their pixels,
//! row after row, and the programs that light a reflection from what it hit read
//! fourteen bytes for each. The place is `3 * (row * width + column)`, and the
//! title computes all of it as a float. A float holds each whole number up to
//! 2^24 only: with the product by 3 that is the first 5,592,405 pixels. Of those
//! behind them it gives every other one the place next to its own, so two pixels
//! write into each other's record. Reflections of the picture's size at 3840 by
//! 2160 have 8,294,400 pixels: the fault starts at row 1456. By 14, whose places
//! are even, it starts at the pixel 2,396,745.
//!
//! The pixel's number alone is a whole float up to 2^24 pixels. So it is made an
//! integer first and multiplied then: up to the limit above that is the same
//! place. Who writes a record and who reads it have the same row here, for the
//! two have to change together.

use tequila_ssa_decompiler::clean::{Clean, Op, Scalar, Stmt, Ty, Value};
use tequila_ssa_decompiler::edit;

fn is_product(op: Op) -> bool {
    matches!(op, Op::FloatMul | Op::FloatMulZero)
}

/// Whether `v` is a whole number, or a vector of them, made a float.
fn whole(p: &Clean, v: Value) -> bool {
    let d = p.def(v);
    match d.op {
        Op::UnsignedToFloat => true,
        Op::Part(_) => whole(p, d.args[0]),
        Op::Vector => d.args.iter().filter(|&&a| a != Value::NONE).all(|&a| whole(p, a)),
        _ => false,
    }
}

/// Whether `v` is `row * width + column`.
fn number(p: &Clean, v: Value) -> bool {
    let d = p.def(v);
    let [a, b, c, _] = d.args;
    match d.op {
        Op::FloatAdd => [(a, b), (b, a)].into_iter().any(|(product, column)| {
            let d = p.def(product);
            is_product(d.op) && (whole(p, d.args[0]) || whole(p, d.args[1])) && whole(p, column)
        }),
        Op::Fused | Op::FusedZero | Op::MulAdd | Op::MulAddZero => (whole(p, a) || whole(p, b)) && whole(p, c),
        _ => false,
    }
}

/// The pixel's number and the size of a record, where `v` is the place of one.
fn place(p: &Clean, v: Value) -> Option<(Value, u32)> {
    let d = p.def(v);
    let product = (d.op == Op::FloatToUnsigned && d.ty == Ty::U32).then(|| p.def(d.args[0]))?;
    if !is_product(product.op) {
        return None;
    }
    let [a, b] = [product.args[0], product.args[1]];
    let (n, size) = [(a, b), (b, a)].into_iter().find_map(|(n, size)| Some((n, f32::from_bits(p.constant(size)?))))?;
    let size = (size > 1.0 && size < 256.0 && size.fract() == 0.0).then_some(size as u32)?;
    number(p, n).then_some((n, size))
}

pub(super) fn repair(p: &mut Clean) -> bool {
    edit::each_line(p, |e, line| {
        let Stmt::Let(v) = *line else { return false };
        let Some((n, size)) = place(e.p, v) else { return false };
        let n = e.make(Op::FloatToUnsigned, Ty::U32, &[n], v);
        let size = e.constant(Scalar::U32, size);
        let place = e.def(Op::IntMul, Ty::U32, &[n, size], v);
        e.p.values[v.0 as usize] = place;
        true
    })
}
