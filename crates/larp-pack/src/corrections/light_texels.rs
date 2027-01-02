// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! What gathers the light of a probe of the light cache holds all its texels.
//!
//! The program reads the light that a probe gets from every direction, a square
//! of texels, into group memory. From there it makes the two smaller squares
//! that rough reflections read, and adds the light up for the nine numbers that
//! what is matt reads. The square has 16 by 16 texels at the levels Low to High
//! of the indirect light and 32 by 32 at Ultra. The program reads the size, but
//! its table is 16 by 16: a row starts 16 texels after the one before, and the
//! sums stand right behind the 256th texel. At Ultra the texels of two rows meet
//! in one place, and those of the last rows lie on the sums and past the end of
//! group memory. The smaller squares then have the light of other directions,
//! or halves of sums read as a colour. The nine numbers come out right: each
//! thread adds its texels up before it keeps them there.
//!
//! The other programs of the cache that hold a probe's texels have room for 32
//! by 32. Now this one has it as well: a row starts 32 texels after the one
//! before, and the sums are behind 1024 texels. At the other levels the same
//! texels are found, at other places. The new places are values of their own:
//! whoever else reads a part of an old one has what it had.

use tequila_ssa_decompiler::clean::{AccessId, Address, Clean, Op, Scalar, Stage, Stmt, Value, What};
use tequila_ssa_decompiler::edit;

/// The texels of a side that the title has room for, and those there are at Ultra.
const HELD: u32 = 16;
const SIDE: u32 = 32;
/// The bytes of a texel's colour.
const COLOUR: u32 = 12;
/// How far the sums move.
const MORE: u32 = (SIDE * SIDE - HELD * HELD) * COLOUR;
/// What a group may hold at most (D3D12).
const MOST: u32 = 32 * 1024;

/// The place of a texel in group memory, as the title makes it.
struct Texel {
    /// The first byte: 12 times the sum of the two below.
    byte: Value,
    /// Its number in the row, and the number of the row.
    column: Value,
    row: Value,
    /// The accesses there.
    at: Vec<AccessId>,
}

struct Table {
    texels: Vec<Texel>,
    /// The accesses to the sums.
    sums: Vec<AccessId>,
}

/// `v` is `op` of something and the constant `k`: the something.
fn by(p: &Clean, v: Value, op: Op, k: u32) -> Option<Value> {
    let d = p.def(v);
    (d.op == op && p.constant(d.args[1]) == Some(k)).then_some(d.args[0])
}

/// The column and the row of the texel at byte `v`.
fn texel(p: &Clean, v: Value) -> Option<[Value; 2]> {
    let sum = |v| {
        let d = p.def(v);
        (d.op == Op::IntAdd).then_some([d.args[0], d.args[1]])
    };
    let [a, b] = sum(v)?;
    let twelve = |a, b| by(p, a, Op::ShiftLeft, 3).filter(|n| by(p, b, Op::ShiftLeft, 2) == Some(*n));
    let [a, b] = sum(twelve(a, b).or_else(|| twelve(b, a))?)?;
    match [a, b].map(|v| by(p, v, Op::ShiftLeft, HELD.ilog2())) {
        [None, Some(row)] => Some([a, row]),
        [Some(row), None] => Some([b, row]),
        _ => None,
    }
}

fn find(p: &Clean) -> Option<Table> {
    let Stage::Compute { threads: [32, 1, 1] } = p.stage else { return None };
    let first = HELD * HELD * COLOUR;
    // The sums may have their start in the value.
    let behind = |v: Value| {
        let d = p.def(v);
        d.op == Op::IntAdd && d.args[..2].iter().any(|&a| p.constant(a).is_some_and(|k| (first..p.group_bytes).contains(&k)))
    };
    let mut table = Table { texels: vec![], sums: vec![] };
    let mut stores = false;
    for s in p.bodies.iter().flatten() {
        let (Stmt::Let(v) | Stmt::Do(v)) = *s else { continue };
        let Op::Access(id) = p.def(v).op else { continue };
        let a = p.access(id);
        if a.on.is_some() {
            continue;
        }
        let Address::Bytes(at) = a.at else { return None };
        if at.fixed < COLOUR
            && let Some(byte) = at.value
            && let Some([column, row]) = texel(p, byte)
        {
            stores |= matches!(a.what, What::Store { .. });
            match table.texels.iter_mut().find(|t| t.byte == byte) {
                Some(t) => t.at.push(id),
                None => table.texels.push(Texel { byte, column, row, at: vec![id] }),
            }
        } else if (first..p.group_bytes).contains(&at.fixed) || at.value.is_some_and(behind) {
            table.sums.push(id);
        } else {
            return None;
        }
    }
    // It is filled, read by others, and there is room.
    (stores && table.texels.len() > 1 && !table.sums.is_empty() && p.group_bytes + MORE <= MOST).then_some(table)
}

pub(super) fn repair(p: &mut Clean) -> bool {
    let Some(t) = find(p) else { return false };
    p.group_bytes += MORE;
    for a in &t.sums {
        if let Address::Bytes(at) = &mut p.accesses[a.0 as usize].at {
            at.fixed += MORE;
        }
    }
    // The title's place stays for whoever else reads a part of it.
    edit::each_line(p, |e, line| {
        let Stmt::Let(v) = *line else { return false };
        let Some(t) = t.texels.iter().find(|t| t.byte == v) else { return false };
        let ty = e.p.def(v).ty;
        let [side, two, three] = [SIDE.ilog2(), 2, 3].map(|k| e.constant(Scalar::U32, k));
        let row = e.make(Op::ShiftLeft, ty, &[t.row, side], v);
        let number = e.make(Op::IntAdd, ty, &[t.column, row], v);
        let [four, eight] = [two, three].map(|by| e.make(Op::ShiftLeft, ty, &[number, by], v));
        let byte = e.make(Op::IntAdd, ty, &[four, eight], v);
        for a in &t.at {
            if let Address::Bytes(at) = &mut e.p.accesses[a.0 as usize].at {
                at.value = Some(byte);
            }
        }
        true
    })
}
