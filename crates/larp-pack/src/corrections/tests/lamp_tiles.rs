// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
use super::super::lamp_tiles;
use crate::corrections::build::{Build, bytes, whole};
use crate::corrections::run::{Memory, Shaded, shade};
use tequila_ssa_decompiler::{clean::*, improve::improve};

const LANES: u32 = 120;

fn first(b: &mut Build, fixed: u32) -> Address {
    Address::Element { index: b.u32(0), byte: Offset { value: None, fixed } }
}

/// Stores the four edges of the tile that a pixel is, as shares of the picture.
fn edges() -> Clean {
    let mut b = Build::new([1; 3]);
    b.p.stage = Stage::Pixel { early_depth: false };
    let interpolation = Interpolation::Smooth { at: At::Center, perspective: true };
    let place = Some(Place { row: 0, column: 0 });
    b.p.interface.inputs.push(Parameter { semantic: Semantic::Position, index: 0, ty: Ty::of(Scalar::F32, 4), interpolation, place });
    let view = b.resource(Class::Read, Shape::Structured { stride: 288 }, Bound::Root { slot: 0 });
    let picture = b.resource(Class::Read, Shape::Structured { stride: 2048 }, Bound::Root { slot: 1 });
    let to = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 2 });
    let at = first(&mut b, 16);
    let ray = b.load(whole(view), at, Ty::F32);
    b.p.values[ray.0 as usize].uniform = true;
    let (one, sixteen) = (b.f32(1.0), b.u32(16));
    let pixel = [0, 1].map(|n| {
        let x = b.input(Input::Position(n), Ty::F32);
        b.make(Op::FloatToUnsigned, Ty::U32, &[x])
    });
    let sum = b.make(Op::IntAdd, Ty::U32, &[pixel[0], pixel[1]]);
    let row = b.make(Op::IntMul, Ty::U32, &[sum, sixteen]);
    for (n, pixel) in pixel.into_iter().enumerate() {
        let at = first(&mut b, 1292 + 4 * n as u32);
        let tiles = b.load(whole(picture), at, Ty::U32);
        b.p.values[tiles.0 as usize].uniform = true;
        let tiles = b.make(Op::UnsignedToFloat, Ty::F32, &[tiles]);
        let share = b.make(Op::ReciprocalInteger, Ty::F32, &[tiles]);
        let near = b.make(Op::UnsignedToFloat, Ty::F32, &[pixel]);
        let far = b.make(Op::FloatAdd, Ty::F32, &[one, near]);
        for (k, edge) in [near, far].into_iter().enumerate() {
            let edge = b.make(Op::FloatMulZero, Ty::F32, &[edge, share]);
            let edge = b.make(Op::FloatMul, Ty::F32, &[edge, ray]);
            b.store(whole(to), bytes(row, 8 * n as u32 + 4 * k as u32), edge);
        }
    }
    let mut p = b.finish();
    improve(&mut p).unwrap();
    p
}

/// The edges of the tiles of a picture of `size`, with `at` a lane's tile.
fn stored(p: &Clean, size: [u32; 2], at: impl Fn(u32) -> [u32; 2]) -> Vec<[u32; 4]> {
    let (mut view, mut picture) = (vec![0; 72], vec![0; 512]);
    view[4] = 1.0f32.to_bits();
    for n in 0..2 {
        view[17 + n] = (size[n] as f32).to_bits();
        picture[323 + n] = size[n].div_ceil(32);
    }
    picture[326] = 32;
    let mut memory = Memory { buffers: vec![view, picture, vec![0; 4 * LANES as usize]], ..Default::default() };
    let position = |n| {
        let [x, y] = at(n).map(|c| (c as f32 + 0.5).to_bits());
        [x, y, 0, 0]
    };
    let given = Shaded { inputs: vec![(0..LANES).map(position).collect()], live: vec![true; LANES as usize], ..Default::default() };
    shade(p, LANES as usize, given, &mut memory).unwrap();
    memory.buffers[2].chunks(4).map(|c| c.try_into().unwrap()).collect()
}

#[test]
fn a_lamp_is_sought_in_the_tile_of_its_pixels() {
    let title = edges();
    let mut p = title.clone();
    assert!(lamp_tiles::repair(&mut p));
    check::check(&p).unwrap();
    // The number of a lane's tile is the sum of its two: a row, then a column.
    let across = |n| [n, 0];
    let down = |n| [0, n];
    // The size divides: the same to the bit.
    for size in [[2560, 1440], [1280, 1440], [3840, 2176], [1920, 960]] {
        assert_eq!(stored(&p, size, across), stored(&title, size, across), "{size:?}");
        assert_eq!(stored(&p, size, down), stored(&title, size, down), "{size:?}");
    }
    for size in [[1920u32, 1080u32], [3840, 2160], [1706, 960], [1506, 847], [1280, 720]] {
        for (n, way) in [across as fn(u32) -> [u32; 2], down].into_iter().enumerate() {
            let pixels = |p: &Clean| {
                let all = stored(p, size, way).into_iter().take(size[n].div_ceil(32) as usize);
                all.map(|e| [e[2 * n], e[2 * n + 1]].map(|x| f32::from_bits(x) * size[n] as f32)).collect::<Vec<_>>()
            };
            for (tile, [near, far]) in pixels(&p).into_iter().enumerate() {
                let own = 32.0 * tile as f32;
                assert!((near - own).abs() < 0.01 && (far - own - 32.0).abs() < 0.01, "{size:?}, tile {tile}: {near} to {far}");
            }
            // The title's last tile ends where the picture does, not at its own edge.
            let [_, last] = *pixels(&title).last().unwrap();
            assert!((last - size[n] as f32).abs() < 0.01);
        }
    }
}

#[test]
fn a_program_without_the_two_counts_is_refused() {
    let mut p = edges();
    let count = p.accesses.iter_mut().find(|a| matches!(a.at, Address::Element { byte, .. } if byte.fixed == 1296)).unwrap();
    let Address::Element { byte, .. } = &mut count.at else { unreachable!() };
    byte.fixed = 1300;
    let before = p.clone();
    assert!(!lamp_tiles::repair(&mut p));
    assert_eq!(p, before);
}
