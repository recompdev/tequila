//! Which bits of each value the lines that matter read.
//!
//! The walk goes from the lines with an effect to their operands, through
//! joins and round loops, and carries the bits that are read: a mask reads its
//! operand where it is 1, a half reads 16 bits, a sum nothing above the highest
//! bit that is read of it. An operation without a rule here reads all of its
//! operands. LLVM does the same for its bit-tracking dead code elimination
//! (`DemandedBits.cpp`), Mesa in `nir_def_bits_used`.

use crate::clean::{Clean, Def, Op, Stmt, Ty, Value};

/// The bits that are read of each value and of each join; none: nobody needs
/// it. A line with an effect counts as read.
pub(crate) struct BitsRead {
    pub values: Vec<u32>,
    pub joins: Vec<u32>,
}

pub(crate) fn bits_read(p: &Clean) -> BitsRead {
    let mut read = BitsRead { values: vec![0; p.values.len()], joins: vec![0; p.joins.len()] };
    let mut set: Vec<Vec<Value>> = vec![Vec::new(); p.joins.len()];
    let mut open: Vec<(Value, u32)> = Vec::new();
    for s in p.bodies.iter().flatten() {
        match *s {
            // A write to memory stays, with or without a reader.
            Stmt::Let(v) if effect(p, v) => open.push((v, u32::MAX)),
            Stmt::Do(v) => open.push((v, u32::MAX)),
            Stmt::If { when, .. } => open.push((when, u32::MAX)),
            Stmt::Set(j, v) => set[j.0 as usize].push(v),
            _ => {}
        }
    }
    while let Some((v, bits)) = open.pop() {
        let d = p.def(v);
        let old = read.values[v.0 as usize];
        let now = old | bits & whole(d.ty);
        if now == old {
            continue;
        }
        read.values[v.0 as usize] = now;
        if let Op::Join(j) = d.op {
            let all = &mut read.joins[j.0 as usize];
            if *all | now != *all {
                *all |= now;
                open.extend(set[j.0 as usize].iter().map(|&s| (s, *all)));
            }
        } else if let Some(bits) = operands(p, d, now) {
            open.extend(d.args.into_iter().zip(bits).filter(|a| a.1 != 0));
        } else if old == 0 {
            p.each_arg(v, |a| open.push((a, u32::MAX)));
        }
    }
    read
}

/// The bits of each operand that the bits `read` of the answer rest on, 0 also
/// where there is no operand; `None`: no rule, all of them.
pub(crate) fn operands(p: &Clean, d: &Def, read: u32) -> Option<[u32; 4]> {
    if d.ty.width != 1 {
        return None;
    }
    let constant = |n: usize| p.constant(d.args[n]);
    // No bit of a sum or a product rests on a higher one of its operands.
    let below = u32::MAX.checked_shr(read.leading_zeros()).unwrap_or(0);
    Some(match d.op {
        Op::And => [read & constant(1).unwrap_or(u32::MAX), read & constant(0).unwrap_or(u32::MAX), 0, 0],
        Op::Or => [read & !constant(1).unwrap_or(0), read & !constant(0).unwrap_or(0), 0, 0],
        Op::Xor => [read, read, 0, 0],
        Op::Not | Op::FirstLane => [read, 0, 0, 0],
        Op::Bits if p.ty(d.args[0]).width == 1 && whole(p.ty(d.args[0])) == whole(d.ty) => [read, 0, 0, 0],
        Op::Select => [1, read, read, 0],
        Op::SelectBits => {
            let mask = constant(0);
            [read, read & mask.unwrap_or(u32::MAX), read & !mask.unwrap_or(0), 0]
        }
        Op::IntAdd | Op::IntSub | Op::IntMul => [below, below, 0, 0],
        Op::UnsignedMul24 | Op::SignedMul24 => [below & 0xFF_FFFF, below & 0xFF_FFFF, 0, 0],
        Op::ShiftLeft | Op::ShiftRight | Op::ShiftRightSigned => {
            let all = whole(d.ty);
            let count = d.ty.scalar.bits() - 1;
            let value = match (d.op, constant(1).map(|by| by & count)) {
                (_, None) => all,
                (Op::ShiftLeft, Some(by)) => read >> by,
                (Op::ShiftRight, Some(by)) => read << by & all,
                // The bits that come in are copies of the highest.
                (_, Some(by)) => read << by & all | if read & !(all >> by) == 0 { 0 } else { all ^ all >> 1 },
            };
            [value, count, 0, 0]
        }
        Op::UnsignedField | Op::SignedField => {
            let (Some(from), Some(count)) = (constant(1), constant(2)) else { return None };
            let (from, count) = (from & 31, count & 31);
            if count == 0 || from + count > 32 {
                return None;
            }
            let field = (1 << count) - 1;
            let sign = if d.op == Op::SignedField && read & !field != 0 { 1 << (count - 1) } else { 0 };
            [(read & field | sign) << from, 31, 31, 0]
        }
        Op::Half(k) => [read << (16 * u32::from(k)), 0, 0, 0],
        Op::PackHalves => [read & 0xFFFF, read >> 16, 0, 0],
        _ => return None,
    })
}

/// All bits of a value.
fn whole(ty: Ty) -> u32 {
    match (ty.width, ty.scalar.bits()) {
        (1, bits @ (1 | 16)) => (1 << bits) - 1,
        _ => u32::MAX,
    }
}

/// A line that does something beside giving its value: an atomic whose result
/// is read, the next step of a ray query.
fn effect(p: &Clean, v: Value) -> bool {
    match p.def(v).op {
        Op::Access(a) => p.access(a).acts(),
        op => op.info().effect,
    }
}

#[cfg(test)]
mod tests;
