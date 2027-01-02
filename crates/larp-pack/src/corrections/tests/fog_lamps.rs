// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
use super::super::fog_lamps;
use crate::corrections::build::{Build, bytes, whole};
use crate::corrections::run::{Memory, run};
use tequila_ssa_decompiler::{clean::*, improve::improve};

/// For every pixel of the fog's, of a row and of a column: the tile whose lamps
/// are read.
fn gather() -> Clean {
    let mut b = Build::new([64, 1, 1]);
    let constants = b.resource(Class::Constants, Shape::Bytes, Bound::Root { slot: 0 });
    let picture = b.resource(Class::Read, Shape::Structured { stride: 2048 }, Bound::Root { slot: 1 });
    let to = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 2 });
    let view = b.resource(Class::Read, Shape::Structured { stride: 288 }, Bound::Root { slot: 3 });
    let (zero, half, eight) = (b.u32(0), b.f32(0.5), b.u32(8));
    let id = b.input(Input::DispatchThread(0), Ty::U32);
    let row = b.make(Op::IntMul, Ty::U32, &[id, eight]);
    let place = b.make(Op::UnsignedToFloat, Ty::F32, &[id]);
    let middle = b.make(Op::FloatAdd, Ty::F32, &[half, place]);
    for n in 0..2 {
        let one = b.load(whole(constants), bytes(None, 4 * n), Ty::F32);
        let at = Address::Element { index: zero, byte: Offset { value: None, fixed: 1292 + 4 * n } };
        let tiles = b.load(whole(picture), at, Ty::U32);
        for v in [one, tiles] {
            b.p.values[v.0 as usize].uniform = true;
        }
        let count = b.make(Op::UnsignedToFloat, Ty::F32, &[tiles]);
        let share = b.make(Op::FloatMulZero, Ty::F32, &[one, middle]);
        let tile = b.make(Op::FloatMulZero, Ty::F32, &[count, share]);
        let tile = b.make(Op::FloatToUnsigned, Ty::U32, &[tile]);
        b.store(whole(to), bytes(row, 4 * n), tile);
        // The number of tiles has another reader, the place in the list.
        b.store(whole(to), bytes(None, 1 << 20), tiles);
    }
    // The rays of the fog.
    let ray = b.load(whole(view), Address::Element { index: zero, byte: Offset { value: None, fixed: 16 } }, Ty::F32);
    b.store(whole(to), bytes(None, (1 << 20) + 4), ray);
    let mut p = b.finish();
    improve(&mut p).unwrap();
    p
}

/// The title's size of the fog for a picture of `size`: a half, or three eighths,
/// and up to the next four.
fn fog(size: [u32; 2], eighths: u32) -> [u32; 2] {
    size.map(|n| (n * eighths / 8).next_multiple_of(4))
}

/// The tile, across and down, that each pixel of a fog of `own` pixels reads the
/// lamps of, for a picture of `size`.
fn tiles(p: &Clean, size: [u32; 2], own: [u32; 2]) -> Vec<[u32; 2]> {
    let groups = own[0].max(own[1]).div_ceil(64);
    let (mut picture, mut view) = (vec![0; 512], vec![0; 72]);
    for n in 0..2 {
        picture[323 + n] = size[n].div_ceil(32);
        view[17 + n] = (size[n] as f32).to_bits();
    }
    picture[326] = 32;
    let constants = own.map(|n| (1.0 / n as f32).to_bits());
    let constants = vec![constants[0], constants[1], 0, 0];
    let mut memory = Memory { buffers: vec![constants, picture, vec![0; 128 * groups as usize], view], ..Default::default() };
    run(p, [groups, 1, 1], &mut memory).unwrap();
    memory.buffers[2].chunks(2).map(|t| [t[0], t[1]]).collect()
}

/// How many pixels of the fog read a tile, across or down, other than the one
/// that their middle is in.
fn wrong(p: &Clean, size: [u32; 2], own: [u32; 2]) -> [usize; 2] {
    let read = tiles(p, size, own);
    let its = |pixel: u32, n: usize| (2 * pixel + 1) * size[n] / (2 * own[n] * 32);
    [0, 1].map(|n| (0..own[n]).filter(|&pixel| read[pixel as usize][n] != its(pixel, n)).count())
}

#[test]
fn the_fog_reads_the_lamps_of_its_own_tile() {
    let title = gather();
    let mut p = title.clone();
    assert!(fog_lamps::repair(&mut p));
    check::check(&p).unwrap();
    for size in [[2560, 1440], [3840, 2176], [1920, 960]] {
        for own in [size, fog(size, 4), fog(size, 3)] {
            assert_eq!(tiles(&p, size, own), tiles(&title, size, own), "{size:?} {own:?}");
            assert_eq!(wrong(&p, size, own), [0; 2], "{size:?} {own:?}");
        }
    }
    for size in [[1920, 1080], [3840, 2160], [1706, 960], [1506, 847], [1280, 720]] {
        for own in [size, fog(size, 4), fog(size, 3)] {
            assert_ne!(wrong(&title, size, own), [0; 2], "{size:?} {own:?}");
            assert_eq!(wrong(&p, size, own), [0; 2], "{size:?} {own:?}");
        }
    }
}

/// At a half of 1080 lines the last line of the fog is in the last tile, not in the
/// one at half the height.
#[test]
fn a_fog_of_half_the_size_reaches_the_last_tile() {
    let mut p = gather();
    assert!(fog_lamps::repair(&mut p));
    let read = tiles(&p, [1920, 1080], [960, 540]);
    assert_eq!([read[959][0], read[539][1]], [59, 33]);
}

#[test]
fn a_fog_without_the_view_is_refused() {
    let mut p = gather();
    let view = p.resources.iter_mut().find(|r| r.shape == Shape::Structured { stride: 288 }).unwrap();
    view.shape = Shape::Structured { stride: 292 };
    let before = p.clone();
    assert!(!fog_lamps::repair(&mut p));
    assert_eq!(p, before);
}

#[test]
fn a_fog_without_the_two_counts_is_refused() {
    let mut p = gather();
    let count = p.accesses.iter_mut().find(|a| matches!(a.at, Address::Element { byte, .. } if byte.fixed == 1296)).unwrap();
    let Address::Element { byte, .. } = &mut count.at else { unreachable!() };
    byte.fixed = 1300;
    let before = p.clone();
    assert!(!fog_lamps::repair(&mut p));
    assert_eq!(p, before);
}
