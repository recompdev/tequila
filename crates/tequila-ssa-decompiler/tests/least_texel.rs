//! The least texel of a box in a picture, as a program that culls asks for it:
//! the DXIL has one read through a minimum filter where the console gathers
//! four texels. Every size of box, at every level, in the picture, over its
//! edges and outside, from places anywhere in the first texel. What is right is
//! told from the texels of the box, by no runner.
#![cfg(windows)]

#[allow(dead_code, reason = "shared with the unit tests")]
#[path = "common/build.rs"]
mod build;
#[allow(dead_code, reason = "shared with the tests of single operations")]
#[path = "common/compute.rs"]
mod compute;
#[path = "common/culling.rs"]
mod culling;
#[path = "common/host.rs"]
#[allow(dead_code, reason = "shared with the tool")]
mod host;
#[allow(dead_code, reason = "shared with the tests that draw")]
#[path = "common/run.rs"]
mod run;
#[allow(dead_code, reason = "shared with the tests that draw")]
#[path = "common/warp.rs"]
mod warp;

use culling::{But, IN, THREADS};
use tequila_ssa_decompiler::clean::Shape;
use tequila_ssa_decompiler::write::dxil::Writer;
use run::{Memory, Texture, size_at};
use warp::Warp;

const D2: Shape = Shape::Texture2D { array: false, samples: false };

/// Where in the first texel of the box a place is, from its middle, along both
/// axes. The last but one is the end of the texel, less than what a gather
/// rounds away; the last is before its start, by less than that.
const WITHIN: [[f32; 2]; 6] =
    [[0.0, 0.0], [0.5, 0.25], [0.499, 0.501], [0.003, 0.996], [0.996, 0.0], [-1.0 / 1024.0, -1.0 / 1024.0]];

/// A box: its first texel, the texels across and down, the level.
struct Box {
    first: [i32; 2],
    texels: [i32; 2],
    level: usize,
}

/// The first texels along an axis: those near both edges and outside, and one
/// in the middle.
fn starts(size: u32) -> Vec<i32> {
    let size = size as i32;
    let mut all: Vec<i32> = (-6..=2).chain([size / 2]).chain(size - 6..=size + 2).collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// The boxes of a picture with their words for a thread.
fn boxes(size: [u32; 3], levels: usize) -> (Vec<Box>, Vec<u32>) {
    let (mut all, mut words) = (Vec::new(), Vec::new());
    for level in 0..levels {
        let [w, h, _] = size_at(D2, size, level);
        for (x, y) in starts(w).into_iter().flat_map(|x| starts(h).into_iter().map(move |y| (x, y))) {
            for n in 0..16 * WITHIN.len() {
                let (texels, within) = ([n as i32 % 4 + 1, n as i32 / 4 % 4 + 1], WITHIN[n / 16]);
                let at = |first: i32, within: f32, size: u32| ((first as f32 + 0.5 + within) * (1.0 / size as f32)).to_bits();
                words.extend([at(x, within[0], w), at(y, within[1], h), texels[0] as u32, texels[1] as u32, (level as f32).to_bits()]);
                all.push(Box { first: [x, y], texels, level });
            }
        }
    }
    (all, words)
}

/// The least of the box and 1; a texel outside the picture is 0.
fn least(picture: &Texture, of: &Box) -> f32 {
    let [w, h, _] = size_at(D2, picture.size, of.level);
    let mut all = 1.0f32;
    for y in of.first[1]..of.first[1] + of.texels[1] {
        for x in of.first[0]..of.first[0] + of.texels[0] {
            let inside = (0..w as i32).contains(&x) && (0..h as i32).contains(&y);
            all = all.min(if inside { f32::from_bits(picture.levels[of.level][y as usize * w as usize + x as usize]) } else { 0.0 });
        }
    }
    all
}

fn every_box_has_its_least_texel(device: &Warp) {
    let p = culling::program(But::Nothing);
    let shader = Writer::default().write(&p, &warp::HOST.with_samplers(&p), &host::OPTIONS).unwrap();
    let mut dice = 0x1234_5678u32;
    let mut number = || {
        dice ^= dice << 13;
        dice ^= dice >> 17;
        dice ^= dice << 5;
        (0.001 + 0.99 * (dice >> 8) as f32 / (1 << 24) as f32).to_bits()
    };
    // As the pyramid of depths is, one that is no power of two, and the picture
    // in its place where there is none.
    let mut near_none = 0;
    for (size, levels, nothing) in [([64, 32, 1], 6, false), ([32, 64, 1], 6, false), ([61, 37, 1], 5, false), ([1, 1, 1], 1, true)] {
        let picture = Texture::new(D2, size, levels, 1, false, || if nothing { 0 } else { number() });
        let (boxes, mut words) = boxes(size, levels);
        let groups = boxes.len().div_ceil(THREADS);
        words.resize(groups * THREADS * IN, 0);
        let buffers = vec![vec![], words, vec![0xABCD; groups * THREADS], vec![]];
        let mut memory = Memory { buffers, textures: vec![(0, picture)], ..Memory::default() };
        device.run(&p, &shader, [groups as u32, 1, 1], &mut memory);
        let picture = &memory.textures[0].1;
        let mut wrong = 0;
        for (n, (one, got)) in boxes.iter().zip(&memory.buffers[2]).enumerate() {
            let (got, known) = (f32::from_bits(*got), least(picture, one));
            near_none += usize::from(known > 0.0);
            if got != known {
                wrong += 1;
                if wrong < 9 {
                    let what = if got > known { "a texel is lost" } else { "a texel too many" };
                    println!("{size:?} level {} from {:?}, {:?} texels, {}: {got}, not {known}: {what}", one.level, one.first, one.texels, n / 16 % 6);
                }
            }
        }
        println!("{size:?}, {levels} levels: {} boxes, {wrong} wrong", boxes.len());
        assert_eq!(wrong, 0, "{size:?}");
    }
    assert!(near_none > 10_000, "{near_none} boxes inside a picture");
}

#[test]
fn a_box_has_its_least_texel() {
    every_box_has_its_least_texel(&Warp::new());
}
