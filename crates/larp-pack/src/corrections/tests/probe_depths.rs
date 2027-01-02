// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
use super::super::probe_depths;
use crate::corrections::build::{Build, bytes, whole};
use crate::corrections::run::{Memory, Texture, run};
use tequila_ssa_decompiler::{clean::*, improve::improve};

/// The pixels of the picture's side, a whole number of cells of 32.
const PICTURE: u32 = 64;

fn texture(b: &mut Build, slot: u8) -> Binding {
    let r = b.resource(Class::Read, Shape::Texture2D { array: false, samples: false }, Bound::Root { slot });
    (b.p.resources[r.0 as usize].element, b.p.resources[r.0 as usize].channels) = (Element::Float, 1);
    whole(r)
}

fn at(x: Value, y: Value) -> Address {
    Address::Texel([Some(x), Some(y), None, None])
}

/// The cell's side, and what the program reads and writes: the constants, the
/// output, the picture's depths and the maps.
fn begin(threads: [u32; 3], byte: u32) -> (Build, Value, ResourceId, [Binding; 4]) {
    let mut b = Build::new(threads);
    let constants = b.resource(Class::Constants, Shape::Bytes, Bound::Root { slot: 0 });
    let to = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 1 });
    let maps = [2, 3, 4, 5].map(|slot| texture(&mut b, slot));
    let cell = b.load(whole(constants), bytes(None, byte), Ty::U32);
    b.p.values[cell.0 as usize].uniform = true;
    (b, cell, to, maps)
}

fn done(b: Build) -> Clean {
    let mut p = b.finish();
    improve(&mut p).unwrap();
    p
}

/// A probe for each cell: it stands in the middle, and where that is far from
/// the nearest depth, or else from the farthest, at the pixel of it.
fn stand(byte: u32) -> Clean {
    let (mut b, cell, to, [picture, pixels, nearest, farthest]) = begin([8, 8, 1], byte);
    let u = Ty::U32;
    let [x, y] = [0, 1].map(|n| b.input(Input::DispatchThread(n), u));
    let pixels = b.load(pixels, at(x, y), u);
    let first = [x, y].map(|n| b.make(Op::IntMul, u, &[cell, n]));
    let one = b.u32(1);
    let half = b.make(Op::ShiftRight, u, &[cell, one]);
    let middle = first.map(|n| b.make(Op::IntAdd, u, &[n, half]));
    let own = b.load(picture, at(middle[0], middle[1]), Ty::F32);
    let over = b.make(Op::Reciprocal, Ty::F32, &[own]);
    let (zero, eighth) = (b.u32(0), b.f32(0.125));
    let far = [nearest, farthest].map(|map| {
        let depth = b.load(map, at(x, y), Ty::F32);
        let less = b.make(Op::FloatNeg, Ty::F32, &[depth]);
        let distance = b.make(Op::FloatAdd, Ty::F32, &[own, less]);
        let distance = b.make(Op::FloatAbs, Ty::F32, &[distance]);
        let share = b.make(Op::FloatMul, Ty::F32, &[distance, over]);
        let far = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[eighth, share]);
        b.make(Op::Select, u, &[far, one, zero])
    });
    let [near, far] = far.map(|n| b.make(Op::Compare(Compare::IntNe), Ty::BOOL, &[n, zero]));
    let (four, eight) = (b.u32(4), b.u32(8));
    let row = b.make(Op::IntMul, u, &[y, eight]);
    let row = b.make(Op::IntAdd, u, &[row, x]);
    let row = b.make(Op::ShiftLeft, u, &[row, four]);
    for n in 0..2 {
        let [a, z] = [24 - 8 * n, 8 - 8 * n].map(|from| {
            let from = b.u32(from);
            let place = b.make(Op::UnsignedField, u, &[pixels, from, eight]);
            b.make(Op::IntAdd, u, &[place, first[n as usize]])
        });
        let v = b.make(Op::Select, u, &[far, z, middle[n as usize]]);
        let v = b.make(Op::Select, u, &[near, a, v]);
        b.store(whole(to), bytes(row, 4 * n), v);
    }
    done(b)
}

/// Every eighth pixel of a row of the picture: the two depths a ray is given.
fn trace() -> Clean {
    let (mut b, cell, to, [_, _, nearest, farthest]) = begin([8, 1, 1], 72);
    let u = Ty::U32;
    let (eight, twenty) = (b.u32(8), b.u32(20));
    let x = b.input(Input::DispatchThread(0), u);
    let row = b.make(Op::IntMul, u, &[x, eight]);
    let pixel = [row, twenty];
    let number = pixel.map(|n| b.make(Op::UnsignedDiv, u, &[n, cell]));
    for (n, map) in [nearest, farthest].into_iter().enumerate() {
        let depth = b.load(map, at(number[0], number[1]), Ty::F32);
        b.store(whole(to), bytes(row, 4 * n as u32), depth);
    }
    done(b)
}

/// A post three pixels wide in front of a wall.
fn depth(x: u32, _y: u32) -> f32 {
    if (41..44).contains(&x) { 2.0 } else { 10.0 }
}

/// The maps, a texel for `side` pixels: the places, the nearest, the farthest.
fn maps(side: u32) -> [Vec<u32>; 3] {
    let texels = (0..(PICTURE / side).pow(2)).map(|n| {
        let first = [n % (PICTURE / side) * side, n / (PICTURE / side) * side];
        let pixels = || (0..side * side).map(|n| [n % side, n / side]);
        let of = |[x, y]: [u32; 2]| depth(first[0] + x, first[1] + y);
        let near = pixels().min_by(|&a, &b| of(a).total_cmp(&of(b))).unwrap();
        let far = pixels().min_by(|&a, &b| of(b).total_cmp(&of(a))).unwrap();
        [near[0] << 24 | near[1] << 16 | far[0] << 8 | far[1], of(near).to_bits(), of(far).to_bits()]
    });
    let texels: Vec<[u32; 3]> = texels.collect();
    [0, 1, 2].map(|k| texels.iter().map(|t| t[k]).collect())
}

/// What `p` writes with cells of `cell` pixels and texels of `side`.
fn output(p: &Clean, cell: u32, side: u32) -> Vec<u32> {
    let texture = |side: u32, whole, words| Texture { size: [side, side, 1], channels: 1, whole, levels: vec![words] };
    let picture = (0..PICTURE * PICTURE).map(|n| depth(n % PICTURE, n / PICTURE).to_bits()).collect();
    let [pixels, nearest, farthest] = maps(side);
    let n = PICTURE / side;
    let all = [texture(PICTURE, false, picture), texture(n, true, pixels), texture(n, false, nearest), texture(n, false, farthest)];
    let mut constants = vec![0; 20];
    constants[18] = cell;
    let textures = all.into_iter().enumerate().map(|(n, t)| (n + 2, t)).collect();
    let mut memory = Memory { buffers: vec![constants, vec![0; 256], vec![], vec![], vec![], vec![]], textures, ..Default::default() };
    run(p, [1; 3], &mut memory).unwrap();
    memory.buffers.swap_remove(1)
}

/// Where each probe stands.
fn stands(p: &Clean, cell: u32, side: u32) -> Vec<([u32; 2], [u32; 2])> {
    let (words, n) = (output(p, cell, side), PICTURE / cell);
    (0..n * n).map(|k| ([k % n, k / n], [0, 1].map(|a| words[4 * (k / n * 8 + k % n) as usize + a]))).collect()
}

#[test]
fn a_probe_of_a_small_cell_stands_in_it_and_finds_what_is_in_front() {
    let title = stand(72);
    let mut p = title.clone();
    assert!(probe_depths::repair(&mut p));
    check::check(&p).unwrap();
    let inside = |&(id, at): &([u32; 2], [u32; 2])| (0..2).all(|n| at[n] / 8 == id[n]);
    let [old, new] = [&title, &p].map(|p| stands(p, 8, 16));
    assert!(!old.iter().all(inside));
    assert!(new.iter().all(inside));
    for (id, [x, y]) in new {
        // The post is in the sixth column of cells, beside the middle of them;
        // the fifth has the same 16 pixels and not the post. Its nearest pixel
        // is one alone, in the upper row of cells of the two.
        assert_eq!(depth(x, y), if id[0] == 5 && id[1] % 2 == 0 { 2.0 } else { 10.0 }, "{id:?}");
    }
    // Cells of 32 have maps of their own, with nothing to change.
    assert_eq!(output(&title, 32, 32), output(&p, 32, 32));
    assert_eq!(stands(&p, 32, 32)[1].1[0], 41);
}

#[test]
fn a_ray_of_a_small_cell_gets_the_depths_around_its_pixel() {
    let title = trace();
    let mut p = title.clone();
    assert!(probe_depths::repair(&mut p));
    check::check(&p).unwrap();
    let depths = |p: &Clean, cell, side| -> Vec<[f32; 2]> {
        output(p, cell, side)[..16].chunks(2).map(|d| [0, 1].map(|n| f32::from_bits(d[n]))).collect()
    };
    let (wall, post) = ([10.0; 2], [2.0, 10.0]);
    assert_eq!(depths(&p, 8, 16), [wall, wall, wall, wall, post, post, wall, wall]);
    assert_ne!(depths(&title, 8, 16), depths(&p, 8, 16));
    assert_eq!(depths(&title, 32, 32), depths(&p, 32, 32));
}

#[test]
fn a_program_with_other_constants_is_refused() {
    let mut p = stand(76);
    let before = p.clone();
    assert!(!probe_depths::repair(&mut p));
    assert_eq!(p, before);
}
