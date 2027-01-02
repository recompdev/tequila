// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! At the finest setting of the bounced light the probes find the depths of
//! their own place.
//!
//! The probes that gather the bounced light stand in a grid on the picture, one
//! for each cell of 32 by 32 pixels, and of 8 by 8 at the finest setting. Two of
//! their programs look into three small maps of the picture's depths: the
//! nearest, the farthest, and at which pixel each of them is. The maps hold one
//! texel for 16 by 16 pixels. For the cells of 32 the title makes maps of one
//! texel for a cell out of them, and for smaller ones it does not, yet both
//! programs ask the texel by the number of the cell in either case. With cells
//! of 8 a probe is given the depths of twice its own place in the picture, and
//! behind the middle nothing. What stands in front of something else is then
//! missed there, and its light runs over its edge.
//!
//! Now a cell smaller than 16 pixels asks the texel that it lies in. The pixel
//! with the nearest or the farthest depth of 16 by 16 may lie in the cell beside:
//! a probe moves there only where it is in its own cell. Cells of 16 and more
//! take the way of the title to the bit.

use tequila_ssa_decompiler::clean::{AccessId, Address, Clean, Class, Compare, Def, Input, Offset, Op, Scalar, Shape, Stmt, Ty, Value, What};
use tequila_ssa_decompiler::edit::{self, Edit};

/// The pixels of a side that a texel of the maps stands for.
const SIDE: u32 = 16;
/// The byte of the pass's constants with the pixels of a cell's side.
const CELL: u32 = 72;

fn lines(p: &Clean) -> impl Iterator<Item = Value> {
    p.bodies.iter().flatten().filter_map(|s| if let Stmt::Let(v) = *s { Some(v) } else { None })
}

/// The texel of a texture that `v` is the read of one number at.
fn texel(p: &Clean, v: Value) -> Option<[Value; 2]> {
    let Op::Access(a) = p.def(v).op else { return None };
    let a = p.access(a);
    let shape = &p.resources[a.on?.resource.0 as usize].shape;
    match (shape, a.at, a.what) {
        (Shape::Texture2D { .. }, Address::Texel([Some(x), Some(y), None, None]), What::Load { mask: 1, .. }) => Some([x, y]),
        _ => None,
    }
}

/// Reads of three maps at the number of the probe itself.
struct Probe {
    cell: Value,
    id: [Value; 2],
    pixels: Value,
    /// The nearest depth and the farthest.
    depths: [Value; 2],
    /// For each depth, 1 where the probe's own is far from it.
    far: [Value; 2],
}

/// Whether `v` is the constant `x`.
fn is(p: &Clean, v: Value, x: u32) -> bool {
    p.constant(v) == Some(x)
}

/// Whether `v` asks how far a depth is from `depth`: over an eighth of itself.
fn asks(p: &Clean, v: Value, depth: Value) -> bool {
    let of = |v: Value, op: Op| (p.def(v).op == op).then(|| p.def(v).args);
    let found = || {
        let [eighth, share, ..] = of(v, Op::Compare(Compare::FloatLt))?;
        let [distance, ..] = of(share, Op::FloatMul)?;
        let [difference, ..] = of(distance, Op::FloatAbs)?;
        let [_, less, ..] = of(difference, Op::FloatAdd)?;
        let [from, ..] = of(less, Op::FloatNeg)?;
        Some(is(p, eighth, 0.125f32.to_bits()) && from == depth)
    };
    found().unwrap_or(false)
}

fn probe(p: &Clean) -> Option<Probe> {
    let cell = lines(p).find(|&v| {
        let Op::Access(a) = p.def(v).op else { return false };
        let a = p.access(a);
        let there = matches!(a.at, Address::Bytes(Offset { value: None, fixed: CELL }));
        there && a.on.is_some_and(|on| p.resources[on.resource.0 as usize].class == Class::Constants) && p.def(v).ty == Ty::U32
    })?;
    let own = |v: Value, n| p.def(v).op == Op::Input(Input::DispatchThread(n));
    let reads = |ty| lines(p).filter(move |&v| p.def(v).ty == ty && texel(p, v).is_some_and(|[x, y]| own(x, 0) && own(y, 1)));
    let (mut pixels, mut depths) = (reads(Ty::U32), reads(Ty::F32));
    let (place, both) = (pixels.next()?, [depths.next()?, depths.next()?]);
    if pixels.next().is_some() || depths.next().is_some() {
        return None;
    }
    let far = |depth| {
        let mut found = lines(p).filter(|&v| {
            let d = p.def(v);
            d.op == Op::Select && is(p, d.args[1], 1) && is(p, d.args[2], 0) && asks(p, d.args[0], depth)
        });
        found.next().filter(|_| found.next().is_none())
    };
    Some(Probe { cell, id: texel(p, place)?, pixels: place, depths: both, far: [far(both[0])?, far(both[1])?] })
}

/// Reads of two depths at a pixel over the cell's side, both at the same place.
fn ray(p: &Clean) -> Option<[Value; 2]> {
    let cell = |v: Value| (p.def(v).op == Op::UnsignedDiv).then(|| p.def(v).args[1]);
    let mut reads = lines(p).filter(|&v| {
        texel(p, v).is_some_and(|[x, y]| p.def(v).ty == Ty::F32 && cell(x).is_some() && cell(x) == cell(y))
    });
    let two = [reads.next()?, reads.next()?];
    (reads.next().is_none() && texel(p, two[0]) == texel(p, two[1])).then_some(two)
}

/// The read `v` at another texel.
fn moved(e: &mut Edit, v: Value, [x, y]: [Value; 2]) -> Op {
    let Op::Access(a) = e.p.def(v).op else { unreachable!("it was found as a read") };
    let mut access = *e.p.access(a);
    access.at = Address::Texel([Some(x), Some(y), None, None]);
    e.p.accesses.push(access);
    Op::Access(AccessId(e.p.accesses.len() as u32 - 1))
}

/// Whether the cell is smaller than what a texel stands for.
fn small(e: &mut Edit, cell: Value, v: Value) -> Value {
    let side = e.constant(Scalar::U32, SIDE);
    e.make(Op::Compare(Compare::UnsignedLt), Ty::BOOL, &[cell, side], v)
}

pub(super) fn repair(p: &mut Clean) -> bool {
    match (probe(p), ray(p)) {
        (Some(found), None) => probes(p, &found),
        (None, Some(found)) => rays(p, found),
        _ => false,
    }
}

/// The first pixel of the probe's cell, and the texel that it lies in.
fn place(e: &mut Edit, cell: Value, small: Value, id: [Value; 2], v: Value) -> [[Value; 2]; 2] {
    let four = e.constant(Scalar::U32, SIDE.ilog2());
    let first = id.map(|n| e.make(Op::IntMul, Ty::U32, &[cell, n], v));
    let texel = [0, 1].map(|n| {
        let texel = e.make(Op::ShiftRight, Ty::U32, &[first[n], four], v);
        e.make(Op::Select, Ty::U32, &[small, texel, id[n]], v)
    });
    [first, texel]
}

fn probes(p: &mut Clean, found: &Probe) -> bool {
    let &Probe { cell, id, pixels, depths, far } = found;
    // For the nearest and the farthest: whether its pixel is in another cell.
    let mut beside = None;
    edit::each_line(p, |e, line| {
        let Stmt::Let(v) = *line else { return false };
        if v != pixels {
            return false;
        }
        let small = small(e, cell, v);
        let [first, texel] = place(e, cell, small, id, v);
        let (op, read) = (moved(e, v, texel), *e.p.def(v));
        let pixels = e.effect(Def { op, ..read });
        // The bits of a place that say which cell of the 16 pixels it is in.
        let side = e.constant(Scalar::U32, SIDE);
        let bits = e.make(Op::IntSub, Ty::U32, &[side, cell], v);
        beside = Some([[24, 16], [8, 0]].map(|bytes| {
            let [x, y] = [0, 1].map(|n| {
                let [from, long] = [bytes[n], 8].map(|k| e.constant(Scalar::U32, k));
                let place = e.make(Op::UnsignedField, Ty::U32, &[pixels, from, long], v);
                e.make(Op::Xor, Ty::U32, &[place, first[n]], v)
            });
            let both = e.make(Op::Or, Ty::U32, &[x, y], v);
            let both = e.make(Op::And, Ty::U32, &[both, bits], v);
            let zero = e.constant(Scalar::U32, 0);
            let other = e.make(Op::Compare(Compare::IntNe), Ty::BOOL, &[both, zero], v);
            e.make(Op::BoolAnd, Ty::BOOL, &[small, other], v)
        }));
        // The place in the cell, in all four bytes.
        let (minus, all) = (e.constant(Scalar::U32, u32::MAX), e.constant(Scalar::U32, 0x0101_0101));
        let last = e.make(Op::IntAdd, Ty::U32, &[cell, minus], v);
        let last = e.make(Op::IntMul, Ty::U32, &[last, all], v);
        let inside = e.make(Op::And, Ty::U32, &[pixels, last], v);
        e.p.values[v.0 as usize] = e.def(Op::Select, Ty::U32, &[small, inside, pixels], v);
        true
    });
    let beside = beside.expect("the read of the pixels is a line");
    edit::each_line(p, |e, line| {
        let Stmt::Let(v) = *line else { return false };
        if depths.contains(&v) {
            let small = small(e, cell, v);
            let [_, texel] = place(e, cell, small, id, v);
            e.p.values[v.0 as usize].op = moved(e, v, texel);
            return true;
        }
        let Some(n) = far.iter().position(|&f| f == v) else { return false };
        let args = e.p.def(v).args;
        let old = e.make(Op::Select, Ty::U32, &args[..3], v);
        e.p.values[v.0 as usize] = e.def(Op::Select, Ty::U32, &[beside[n], args[2], old], v);
        true
    })
}

fn rays(p: &mut Clean, reads: [Value; 2]) -> bool {
    edit::each_line(p, |e, line| {
        let Stmt::Let(v) = *line else { return false };
        if !reads.contains(&v) {
            return false;
        }
        let at = texel(e.p, v).expect("it was found as a read");
        let small = small(e, e.p.def(at[0]).args[1], v);
        let four = e.constant(Scalar::U32, SIDE.ilog2());
        let at = at.map(|old| {
            let pixel = e.p.def(old).args[0];
            let texel = e.make(Op::ShiftRight, Ty::U32, &[pixel, four], v);
            e.make(Op::Select, Ty::U32, &[small, texel, old], v)
        });
        let op = moved(e, v, at);
        e.p.values[v.0 as usize].op = op;
        true
    })
}
