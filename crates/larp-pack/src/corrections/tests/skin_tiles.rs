// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
use super::super::skin_tiles;
use crate::corrections::build::{Build, bytes, whole};
use crate::corrections::run::{Memory, run};
use tequila_ssa_decompiler::{clean::*, improve::improve};

/// For every pixel of a row and of a column: the number of the tile that is
/// asked for the place of its middle.
fn gather() -> Clean {
    let mut b = Build::new([64, 1, 1]);
    let constants = b.resource(Class::Constants, Shape::Bytes, Bound::Root { slot: 0 });
    let view = b.resource(Class::Read, Shape::Structured { stride: 288 }, Bound::Root { slot: 1 });
    let to = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 2 });
    let zero = b.u32(0);
    let record = |b: &mut Build, fixed| {
        let v = b.load(whole(view), Address::Element { index: zero, byte: Offset { value: None, fixed } }, Ty::F32);
        b.p.values[v.0 as usize].uniform = true;
        v
    };
    let [width, height, one_wide, one_high] = [68, 72, 76, 80].map(|at| record(&mut b, at));
    let (half, eight) = (b.f32(0.5), b.u32(8));
    let id = b.input(Input::DispatchThread(0), Ty::U32);
    let row = b.make(Op::IntMul, Ty::U32, &[id, eight]);
    let place = b.make(Op::UnsignedToFloat, Ty::F32, &[id]);
    let middle = b.make(Op::FloatAdd, Ty::F32, &[half, place]);
    for (n, (size, one)) in [(width, one_wide), (height, one_high)].into_iter().enumerate() {
        let n = n as u32;
        let count = b.load(whole(constants), bytes(None, 20 + 4 * n), Ty::U32);
        b.p.values[count.0 as usize].uniform = true;
        let count = b.make(Op::UnsignedToFloat, Ty::F32, &[count]);
        let share = b.make(Op::FloatMul, Ty::F32, &[one, middle]);
        let tile = b.make(Op::FloatMulZero, Ty::F32, &[count, share]);
        let tile = b.make(Op::Floor, Ty::F32, &[tile]);
        let tile = b.make(Op::FloatToUnsigned, Ty::U32, &[tile]);
        b.store(whole(to), bytes(row, 4 * n), tile);
        // The picture's size has another reader.
        let texel = b.make(Op::FloatMul, Ty::F32, &[size, share]);
        b.store(whole(to), bytes(None, 1 << 20), texel);
    }
    let mut p = b.finish();
    improve(&mut p).unwrap();
    p
}

/// The pixels of a picture whose tile across, or down, is not their own.
fn wrong(p: &Clean, size: [u32; 2]) -> [usize; 2] {
    let groups = size[0].max(size[1]).div_ceil(64);
    let mut view = vec![0; 72];
    for n in 0..2 {
        view[17 + n] = (size[n] as f32).to_bits();
        view[19 + n] = (1.0 / size[n] as f32).to_bits();
    }
    let counts = size.map(|n| n.div_ceil(16));
    let constants = vec![0, 0, 0, 0, 0, counts[0], counts[1], 0];
    let mut memory = Memory { buffers: vec![constants, view, vec![0; 128 * groups as usize]], ..Default::default() };
    run(p, [groups, 1, 1], &mut memory).unwrap();
    [0, 1].map(|n| (0..size[n] as usize).filter(|&pixel| memory.buffers[2][2 * pixel + n] != pixel as u32 / 16).count())
}

#[test]
fn a_pixel_of_skin_asks_its_own_tile() {
    let title = gather();
    let mut p = title.clone();
    assert!(skin_tiles::repair(&mut p));
    check::check(&p).unwrap();
    for size in [[2560, 1440], [3840, 2160], [1280, 720]] {
        assert_eq!([wrong(&title, size), wrong(&p, size)], [[0; 2]; 2], "{size:?}");
    }
    for size in [[1920, 1080], [1706, 960], [1506, 847], [2227, 1253], [2259, 1271]] {
        assert_ne!(wrong(&title, size), [0; 2], "{size:?}");
        assert_eq!(wrong(&p, size), [0; 2], "{size:?}");
    }
    // A quarter of the lines of 1080.
    let [none, lines] = wrong(&title, [1920, 1080]);
    assert!(none == 0 && (260..=280).contains(&lines), "{lines}");
}

#[test]
fn a_program_with_other_constants_is_refused() {
    let mut p = gather();
    let count = p.accesses.iter_mut().find(|a| a.at == bytes(None, 24)).unwrap();
    count.at = bytes(None, 28);
    let before = p.clone();
    assert!(!skin_tiles::repair(&mut p));
    assert_eq!(p, before);
}
