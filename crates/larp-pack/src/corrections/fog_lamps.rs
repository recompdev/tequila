// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! The fog reads the lamps of the tile that its pixel is in.
//!
//! The fog gathers the lamps' light along the view, and takes the lamps from
//! the lists by tiles of 32 by 32 pixels. It finds the tile by the place in the
//! picture, 0 to 1, times the whole number of tiles, which is rounded up where
//! the picture's size does not divide by 32: at 1080 lines the tile runs ahead
//! of the pixel, by a quarter of one at the bottom. The program that makes the
//! lists took their edges in the same way, so the two agreed on a wrong tile;
//! `lamp_tiles` puts the lists right, and here the tile is the place times the
//! picture's own size over the tile's side.
//!
//! The fog has a picture of its own, a half or three eighths as wide and as high,
//! so the pixel that it counts is not one of those that the tiles are made of:
//! only its place, a share of either picture, is good for both. The size is that
//! of the view, from the record that gives the fog its rays.
//!
//! Where the size divides, the number is the title's to the bit.

use tequila_ssa_decompiler::clean::{Access, AccessId, Address, Clean, Def, Offset, Op, Shape, Stmt, Ty, Value, What};
use tequila_ssa_decompiler::edit;

/// The bytes of a picture's record: the tiles across, those down, and the pixels
/// of a tile's side.
const TILES: [u32; 2] = [1292, 1296];
const SIDE: u32 = 1304;
/// The bytes of a view's record: the picture's width and height, as floats.
const SIZE: [u32; 2] = [68, 72];
/// How long the two records are.
const PICTURE: u32 = 2048;
const VIEW: u32 = 288;

/// Whether `a` reads the first of the records that are `stride` bytes long.
fn first(p: &Clean, a: &Access, stride: u32) -> bool {
    let record = a.on.is_some_and(|on| p.resources[on.resource.0 as usize].shape == Shape::Structured { stride });
    record && matches!(a.what, What::Load { .. }) && matches!(a.at, Address::Element { index, .. } if p.constant(index) == Some(0))
}

/// The read of the picture's record at `byte` that `v` is, for all lanes alike.
fn read(p: &Clean, v: Value, byte: u32) -> Option<Access> {
    let Op::Access(a) = p.def(v).op else { return None };
    let a = p.access(a);
    let there = matches!(a.at, Address::Element { byte: Offset { value: None, fixed }, .. } if fixed == byte);
    (there && p.def(v).uniform && first(p, a, PICTURE)).then_some(*a)
}

/// The two factors of the product `v`, in both orders.
fn factors(p: &Clean, v: Value) -> [Option<[Value; 2]>; 2] {
    let d = p.def(v);
    let two = (d.op == Op::FloatMulZero).then_some([d.args[0], d.args[1]]);
    [two, two.map(|[a, b]| [b, a])]
}

/// Where `v` is a pixel's place in the picture times the tiles on axis `n`: the
/// place, and the read of the tiles.
fn tile(p: &Clean, v: Value, n: usize) -> Option<(Value, Access)> {
    factors(p, v).into_iter().flatten().find_map(|[count, place]| {
        let d = p.def(count);
        let tiles = (d.op == Op::UnsignedToFloat).then(|| read(p, d.args[0], TILES[n]))??;
        let half = |v| p.constant(v) == Some(0.5f32.to_bits());
        let middle = |v: Value| p.def(v).op == Op::FloatAdd && p.def(v).args[..2].iter().any(|&a| half(a));
        let share = factors(p, place).into_iter().flatten().any(|[one, at]| p.def(one).uniform && middle(at));
        share.then_some((place, tiles))
    })
}

pub(super) fn repair(p: &mut Clean) -> bool {
    let mut found = [None; 2];
    for s in p.bodies.iter().flatten() {
        let Stmt::Let(v) = *s else { continue };
        for (n, found) in found.iter_mut().enumerate() {
            if let Some((place, tiles)) = tile(p, v, n)
                && found.replace((v, place, tiles)).is_some()
            {
                return false;
            }
        }
    }
    let [Some(across), Some(down)] = found else { return false };
    let Some(view) = p.accesses.iter().find(|a| first(p, a, VIEW)).copied() else { return false };
    let found = [across, down];
    edit::each_line(p, |e, line| {
        let Stmt::Let(v) = *line else { return false };
        let Some(n) = found.iter().position(|f| f.0 == v) else { return false };
        let (_, place, tiles) = found[n];
        let mut load = |from: Access, fixed: u32, ty: Ty| {
            let Address::Element { index, .. } = from.at else { unreachable!("a record has elements") };
            let at = Address::Element { index, byte: Offset { value: None, fixed } };
            e.p.accesses.push(Access { at, what: What::Load { mask: 1, level: None }, field: None, ..from });
            let op = Op::Access(AccessId(e.p.accesses.len() as u32 - 1));
            let place = e.p.def(v).place;
            e.effect(Def { op, ty, args: [Value::NONE; 4], uniform: true, precise: false, place })
        };
        let side = load(tiles, SIDE, Ty::U32);
        let size = load(view, SIZE[n], Ty::F32);
        let side = e.make(Op::UnsignedToFloat, Ty::F32, &[side], v);
        let one = e.make(Op::ReciprocalInteger, Ty::F32, &[side], v);
        let count = e.make(Op::FloatMul, Ty::F32, &[size, one], v);
        e.p.values[v.0 as usize] = e.def(Op::FloatMulZero, Ty::F32, &[count, place], v);
        true
    })
}
