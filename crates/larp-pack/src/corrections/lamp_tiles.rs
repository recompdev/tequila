// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! A lamp is sought in the tile of the picture that its light falls into.
//!
//! The picture is cut into tiles of 32 by 32 pixels, each with a list of its
//! lamps. The program runs once for each tile that a lamp's outline touches,
//! and asks for each slice of depth whether the light reaches it. For that it
//! takes the tile's edges in the picture, and takes them as shares of the whole
//! number of tiles. Where the picture's size does not divide by 32 the last
//! tiles stand out of it: 1080 lines are 33.75 tiles, and the title makes 34. So
//! the edges fall short of the tile's own, by 8 lines at the bottom of 1080, by
//! 16 of 2160 and by 22 columns at the right of 1706, and a small or far lamp
//! there is left out of the tile that it lights.
//!
//! The title knows better in two places. Its four programs of the outlines
//! stretch them by the picture's size over that of all the tiles, and whoever
//! reads a list finds it by the pixel over 32. Now the edges are the tile's
//! place in pixels over the picture's size, which is read from where the outlines
//! have it. Where the size divides, that is the same number to the bit: the two
//! differ by a power of two.

use tequila_ssa_decompiler::clean::{Access, AccessId, Address, Clean, Def, Offset, Op, Scalar, Shape, Stage, Stmt, Ty, Value, What};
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

fn stride(p: &Clean, a: &Access) -> Option<u32> {
    match a.on.map(|on| &p.resources[on.resource.0 as usize].shape) {
        Some(&Shape::Structured { stride }) => Some(stride),
        _ => None,
    }
}

/// The read of the first record at `byte` that `v` is, for all lanes alike.
fn read(p: &Clean, v: Value, byte: u32) -> Option<&Access> {
    let Op::Access(a) = p.def(v).op else { return None };
    let a = p.access(a);
    let first = |index| p.constant(index) == Some(0);
    let there = matches!(a.at, Address::Element { index, byte: Offset { value: None, fixed } } if first(index) && fixed == byte);
    (there && p.def(v).uniform && matches!(a.what, What::Load { .. }) && stride(p, a) == Some(PICTURE)).then_some(a)
}

/// The lines with 1 over the tiles across and down, each with the read of that
/// number, and a read of the view's record.
fn find(p: &Clean) -> Option<([(Value, Access); 2], Access)> {
    let (Stage::Pixel { .. }, main) = (&p.stage, p.body(p.main)) else { return None };
    let mut found = [None; 2];
    for s in main {
        let Stmt::Let(v) = *s else { continue };
        let d = p.def(v);
        if d.op != Op::ReciprocalInteger || p.def(d.args[0]).op != Op::UnsignedToFloat {
            continue;
        }
        let count = p.def(d.args[0]).args[0];
        for (n, byte) in TILES.into_iter().enumerate() {
            if let Some(a) = read(p, count, byte) && found[n].replace((v, *a)).is_some() {
                return None;
            }
        }
    }
    let views = |a: &&Access| stride(p, a) == Some(VIEW) && matches!(a.at, Address::Element { index, .. } if p.constant(index) == Some(0));
    let view = *p.accesses.iter().find(views)?;
    Some(([found[0]?, found[1]?], view))
}

pub(super) fn repair(p: &mut Clean) -> bool {
    let Some((counts, view)) = find(p) else { return false };
    edit::each_line(p, |e, line| {
        let Stmt::Let(v) = *line else { return false };
        let Some(n) = counts.iter().position(|c| c.0 == v) else { return false };
        let mut load = |from: Access, fixed: u32, ty: Ty| {
            let Address::Element { index, .. } = from.at else { unreachable!("a record has elements") };
            let at = Address::Element { index, byte: Offset { value: None, fixed } };
            let what = What::Load { mask: 1, level: None };
            e.p.accesses.push(Access { at, what, field: None, ..from });
            let op = Op::Access(AccessId(e.p.accesses.len() as u32 - 1));
            let place = e.p.def(v).place;
            e.effect(Def { op, ty, args: [Value::NONE; 4], uniform: true, precise: false, place })
        };
        let side = load(counts[n].1, SIDE, Ty::U32);
        let size = load(view, SIZE[n], Ty::one(Scalar::F32));
        let side = e.make(Op::UnsignedToFloat, Ty::F32, &[side], v);
        let one = e.make(Op::ReciprocalInteger, Ty::F32, &[size], v);
        e.p.values[v.0 as usize] = e.def(Op::FloatMul, Ty::F32, &[side, one], v);
        true
    })
}
