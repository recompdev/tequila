// What is wrong and how it is put right are from EngineHook (GPL-3.0-or-later); the code is Tequila's own.
//! The maps of the simulated water are read and made by the side of their own texels.
//!
//! The water near the player is a square of 64 metres with 128, 256, 512 or 1024
//! cells a side, by `water_simulation` from Low to Ultra: the title makes it with
//! `64 << (level + 1)` cells of `64 / cells` metres. The maps that everything else
//! reads have 512 texels a side at every level, a number in its code; a pass in
//! front puts the cells on the texels where the two are not as many. Two kinds of
//! program work on the maps with the side of a cell all the same:
//!
//! * what makes them (`CS_ExtractHeightAndVelXYZ`, and the one of its kind that
//!   keeps the divergence as well) divides the difference of the flow between two
//!   texels by it. The water rises and falls at a quarter of its speed at Low,
//!   at half of it at Medium, and twice as fast at Ultra;
//! * what looks up the height at a place (`CS_ResolveHeightLookUps`) counts in
//!   cells from the corner of the square. It reads the texel a quarter or half of the
//!   way there, or twice as far.
//!
//! Only at High is a texel a cell; that is how the console has it. The coarse
//! square around, 256 of both with a metre each, is right too.
//!
//! Here the side is that of a texel: a cell's, times the cells, by the texels.
//! The first kind is told the texels where they are not as many as the cells; the
//! second asks the map, and counts up to its texels. Where the two numbers are the
//! same the title's side is taken, bit for bit.
//!
//! The first kind also asks whether a cell has half a metre or more, for how it
//! shapes the height. That stays a question about the cell.

use tequila_ssa_decompiler::clean::{Access, AccessId, Address, Binding, Class, Clean, Compare, Def, Op, Scalar, Shape, Stmt, Ty, Value, What};
use tequila_ssa_decompiler::edit::{self, Edit};

/// The square in its constants, two words each: how many cells, and the side of one.
const CELLS: u32 = 16;
const SIDE: u32 = 24;

/// A word of a constant buffer that is always at the same byte.
fn constant(p: &Clean, v: Value) -> Option<(Binding, u32)> {
    let Op::Access(a) = p.def(v).op else { return None };
    let &Access { on: Some(from), at: Address::Bytes(at), what: What::Load { .. }, .. } = p.access(a) else { return None };
    let plain = from.index.is_none() && at.value.is_none() && p.resources[from.resource.0 as usize].class == Class::Constants;
    (plain && p.ty(v).width == 1).then_some((from, at.fixed))
}

/// What both kinds have: for each axis one over the side, and the side.
struct Square {
    constants: Binding,
    over: [Value; 2],
    side: [Value; 2],
}

fn lines(p: &Clean) -> impl Iterator<Item = Value> + '_ {
    p.bodies.iter().flatten().filter_map(|s| if let Stmt::Let(v) = *s { Some(v) } else { None })
}

/// The one of `all`.
fn only<T>(mut all: impl Iterator<Item = T>) -> Option<T> {
    all.next().filter(|_| all.next().is_none())
}

fn square(p: &Clean) -> Option<Square> {
    let over = |at: u32| {
        only(lines(p).filter_map(|v| {
            let side = (p.def(v).op == Op::Reciprocal).then(|| p.def(v).args[0])?;
            constant(p, side).filter(|c| c.1 == at).map(|c| (c.0, v, side))
        }))
    };
    let [(constants, a, across), (other, b, down)] = [over(SIDE)?, over(SIDE + 4)?];
    (constants == other).then_some(Square { constants, over: [a, b], side: [across, down] })
}

/// What an [`Op::Select`] picks the side of a texel on one axis from, in front of the line of `for_`.
fn texels_side(e: &mut Edit, side: Value, cells: Value, texels: Value, for_: Value) -> [Value; 3] {
    let f = Ty::F32;
    let all = e.make(Op::UnsignedToFloat, f, &[cells], for_);
    let count = e.make(Op::UnsignedToFloat, f, &[texels], for_);
    let over = e.make(Op::Reciprocal, f, &[count], for_);
    let all = e.make(Op::FloatMul, f, &[side, all], for_);
    let own = e.make(Op::FloatMul, f, &[all, over], for_);
    let same = e.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[cells, texels], for_);
    [same, side, own]
}

/// The program that makes the maps.
struct Made {
    square: Square,
    /// Loads of the cells.
    cells: [Value; 2],
    /// Not 0 where the texels are not as many, and how many they are then.
    other: Value,
    texels: Value,
}

fn made(p: &Clean) -> Option<Made> {
    let square = square(p)?;
    let own = |at: u32| lines(p).find(|&v| constant(p, v) == Some((square.constants, at)));
    let asked = |v: Value| {
        let d = p.def(v);
        let zero = matches!(d.op, Op::Compare(Compare::IntEq)) && p.constant(d.args[1]) == Some(0);
        zero.then_some(d.args[0]).filter(|&v| constant(p, v).is_some_and(|(from, at)| from != square.constants && at == 0))
    };
    let other = only(lines(p).filter_map(asked))?;
    let (from, _) = constant(p, other)?;
    let texels = only(lines(p).filter(|&v| constant(p, v) == Some((from, 4))))?;
    Some(Made { cells: [own(CELLS)?, own(CELLS + 4)?], square, other, texels })
}

fn make(p: &mut Clean, m: &Made) {
    edit::each_line(p, |e, line| {
        let Stmt::Let(v) = *line else { return false };
        let Some(n) = m.square.over.iter().position(|&over| over == v) else { return false };
        let none = e.constant(Scalar::U32, 0);
        let cells = e.effect(*e.p.def(m.cells[n]));
        let as_many = e.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[m.other, none], v);
        let texels = e.make(Op::Select, Ty::U32, &[as_many, cells, m.texels], v);
        let side = texels_side(e, m.square.side[n], cells, texels, v);
        e.p.values[v.0 as usize].args[0] = e.make(Op::Select, Ty::F32, &side, v);
        true
    });
}

/// The program that looks the height up.
struct Asked {
    square: Square,
    cells: [Value; 2],
    /// The cells as numbers with a point.
    count: [Value; 2],
    map: Binding,
}

fn asked(p: &Clean) -> Option<Asked> {
    let square = square(p)?;
    let count = |at: u32| {
        only(lines(p).filter_map(|v| {
            let cells = (p.def(v).op == Op::UnsignedToFloat).then(|| p.def(v).args[0])?;
            (constant(p, cells) == Some((square.constants, at))).then_some((cells, v))
        }))
    };
    let [(a, across), (b, down)] = [count(CELLS)?, count(CELLS + 4)?];
    // A map is read at a whole number that was worked out with a point.
    let map = lines(p).find_map(|v| {
        let Op::Access(a) = p.def(v).op else { return None };
        let &Access { on: Some(on), at: Address::Texel([Some(x), Some(y), None, None]), what: What::Load { level: None, .. }, .. } = p.access(a) else { return None };
        let flat = matches!(p.resources[on.resource.0 as usize].shape, Shape::Texture2D { array: false, samples: false });
        (flat && on.index.is_none() && [x, y].iter().all(|&v| p.def(v).op == Op::FloatToSigned)).then_some(on)
    })?;
    // The cells are there before their side, and both before they are counted.
    let place = |v: Value| p.bodies.iter().enumerate().find_map(|(n, b)| Some((n, b.iter().position(|s| *s == Stmt::Let(v))?)));
    let order = [a, b, square.side[0], square.side[1], across, down].map(place);
    let [first, ..] = order;
    let rising = order.iter().all(|at| at.is_some() && at.map(|at| at.0) == first.map(|at| at.0)) && order[..2].iter().max() < order[2..4].iter().min() && order[2..4].iter().max() < order[4..].iter().min();
    rising.then_some(Asked { square, cells: [a, b], count: [across, down], map })
}

fn ask(p: &mut Clean, m: &Asked) {
    let mut texels = [Value::NONE; 2];
    edit::each_line(p, |e, line| {
        let Stmt::Let(v) = *line else { return false };
        if let Some(n) = m.count.iter().position(|&count| count == v) {
            e.p.values[v.0 as usize].args[0] = texels[n];
            return true;
        }
        let Some(n) = m.square.side.iter().position(|&side| side == v) else { return false };
        let none = e.constant(Scalar::U32, 0);
        let size = Access { on: Some(m.map), at: Address::Whole, what: What::Size { level: Some(none), mask: 3 }, field: None, coherent: false };
        e.p.accesses.push(size);
        let size = Op::Access(AccessId(e.p.accesses.len() as u32 - 1));
        let size = e.effect(Def { op: size, ty: Ty::of(Scalar::U32, 2), ..*e.p.def(v) });
        let size = e.make(Op::Part(n as u8), Ty::U32, &[size], v);
        // (A map that is not there has none; it reads as 0 wherever it is asked.)
        let missing = e.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[size, none], v);
        texels[n] = e.make(Op::Select, Ty::U32, &[missing, m.cells[n], size], v);
        let title = e.effect(*e.p.def(v));
        let side = texels_side(e, title, m.cells[n], texels[n], v);
        // The title's side is the new one for whoever reads it.
        e.p.values[v.0 as usize] = e.def(Op::Select, Ty::F32, &side, v);
        true
    });
}

pub(super) fn repair(p: &mut Clean) -> bool {
    if let Some(m) = made(p) {
        make(p, &m);
    } else if let Some(m) = asked(p) {
        ask(p, &m);
    } else {
        return false;
    }
    true
}
