// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! The light under skin finds the tile of its own pixel.
//!
//! Before a sample of the light around a pixel is read, a mask says whether its
//! tile of 16 by 16 pixels has skin at all: a bit for each tile, sixteen in a
//! texel. The tiles are made by the pixel's place over 16. The five programs
//! that gather the light find the tile by the place in the picture, 0 to 1,
//! times the whole number of tiles. Where the picture's size does not divide by
//! 16 that number is rounded up, 1080 lines are 67.5 tiles and count as 68, and
//! the tile that is asked runs ahead of the pixel, by half of one at the bottom.
//! A sample of skin is then left out beside a tile without any, and the edge of
//! the tile shows on the skin.
//!
//! Now it is the place times the picture's size over 16, which the programs have
//! at hand. Where the size divides, that is the same number.

use tequila_ssa_decompiler::clean::{Access, Address, Clean, Class, Offset, Op, Scalar, Shape, Stmt, Ty, Value, What};
use tequila_ssa_decompiler::edit;

/// The bytes of the pass's constants: the tiles across and down.
const TILES: [u32; 2] = [20, 24];
/// The bytes of a view's record, and in it the picture's width and height as
/// floats.
const VIEW: u32 = 288;
const SIZE: [u32; 2] = [68, 72];
/// 1 over the pixels of a tile's side.
const SHARE: f32 = 1.0 / 16.0;

fn lines(p: &Clean) -> impl Iterator<Item = Value> {
    p.bodies.iter().flatten().filter_map(|s| if let Stmt::Let(v) = *s { Some(v) } else { None })
}

fn access(p: &Clean, v: Value) -> Option<&Access> {
    let Op::Access(a) = p.def(v).op else { return None };
    let a = p.access(a);
    matches!(a.what, What::Load { .. }).then_some(a)
}

/// Whether `v` is the picture's size on axis `n`, read before anything else runs.
fn size(p: &Clean, v: Value, n: usize) -> bool {
    let first = |index| p.constant(index) == Some(0);
    access(p, v).is_some_and(|a| {
        let there = matches!(a.at, Address::Element { index, byte: Offset { value: None, fixed } } if first(index) && fixed == SIZE[n]);
        there && a.on.is_some_and(|on| p.resources[on.resource.0 as usize].shape == Shape::Structured { stride: VIEW })
    })
}

/// Whether `v` is the number of tiles on axis `n`.
fn tiles(p: &Clean, v: Value, n: usize) -> bool {
    access(p, v).is_some_and(|a| {
        let there = matches!(a.at, Address::Bytes(Offset { value: None, fixed }) if fixed == TILES[n]);
        there && a.on.is_some_and(|on| p.resources[on.resource.0 as usize].class == Class::Constants)
    })
}

/// The factor of the place that `v`, the number of a tile, is the whole part of:
/// the count as a float.
fn count(p: &Clean, v: Value, n: usize) -> Option<Value> {
    let d = p.def(v);
    if d.op != Op::Floor || p.def(d.args[0]).op != Op::FloatMulZero {
        return None;
    }
    let product = p.def(d.args[0]);
    product.args[..2].iter().copied().find(|&f| p.def(f).op == Op::UnsignedToFloat && tiles(p, p.def(f).args[0], n))
}

pub(super) fn repair(p: &mut Clean) -> bool {
    let mut change = [None; 2];
    for (n, change) in change.iter_mut().enumerate() {
        let mut counts = lines(p).filter_map(|v| count(p, v, n));
        let mut sizes = p.body(p.main).iter().filter_map(|s| if let Stmt::Let(v) = *s { Some(v) } else { None }).filter(|&v| size(p, v, n));
        let (Some(count), None, Some(size)) = (counts.next(), counts.next(), sizes.next()) else { return false };
        *change = Some((count, size));
    }
    let change = change.map(|c| c.expect("both axes are found"));
    edit::each_line(p, |e, line| {
        let Stmt::Let(v) = *line else { return false };
        let Some(&(_, size)) = change.iter().find(|c| c.0 == v) else { return false };
        let share = e.constant(Scalar::F32, SHARE.to_bits());
        e.p.values[v.0 as usize] = e.def(Op::FloatMul, Ty::F32, &[size, share], v);
        true
    })
}
