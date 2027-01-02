//! Samples on the edge between two texels, on a sampler that cuts.

use super::*;
use crate::build::{Build, bytes, entry, whole};
use crate::clean::*;
use crate::run::{Memory, Texture, run as execute};
use crate::write::dxil::{Faults, tests::OPTIONS};

const CARD: Options = Options { faults: Faults::NVIDIA, ..OPTIONS };
const SHAPE: Shape = Shape::Texture1D { array: false };
/// Threads, more than the first level has texels.
const N: u32 = 96;

fn sampler(rounds: bool) -> Sampler {
    Sampler {
        min: Filter::Point,
        mag: Filter::Point,
        mip: Filter::Point,
        anisotropy: 1,
        wrap: [Wrap::Clamp; 3],
        least_lod: 0,
        most_lod: 0xFFF,
        lod_bias: 0,
        fold: Fold::Average,
        test: Test::Never,
        border: Border::TransparentBlack,
        rounds,
    }
}

/// Thread `n` samples at `(n + off) * (1 / texels)`, `off` a root constant or
/// nothing, and writes the texel it gets.
fn program(level: Option<u32>, rounds: bool, off: bool) -> Clean {
    let mut b = Build::new([N, 1, 1]);
    let on = b.resource(Class::Read, SHAPE, entry(0));
    b.p.resources[0].channels = 1;
    let out = b.resource(Class::Write, Shape::Bytes, entry(1));
    let s = b.resource(Class::Sampler, Shape::Sampler { compares: false }, Bound::Fixed(sampler(rounds)));
    let (n, four) = (b.input(Input::GroupIndex, Ty::U32), b.u32(4));
    let step = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::F32);
    let to = b.make(Op::IntMul, Ty::U32, &[n, four]);
    let mut x = b.make(Op::UnsignedToFloat, Ty::F32, &[n]);
    if off {
        let by = b.input(Input::RootConstant { slot: 0, word: 1 }, Ty::F32);
        x = b.make(Op::FloatAdd, Ty::F32, &[x, by]);
    }
    let x = b.make(Op::FloatMul, Ty::F32, &[x, step]);
    let level = level.map_or(Level::Zero, |k| Level::Exact(b.f32(k as f32)));
    let how = Sampling { sampler: whole(s), level, against: None, offset: [None; 3], least: None };
    let v = b.access(Some(whole(on)), Address::Texel([Some(x), None, None, None]), What::Sample { mask: 1, how }, Ty::F32);
    b.line(Stmt::Let(v));
    b.store(whole(out), bytes(to, 0), v);
    b.finish()
}

/// The texels each thread gets of a level with `texels`.
fn taken(p: &Clean, texels: u32) -> Vec<u32> {
    let level = |size: u32| (0..size).map(|n| (n as f32).to_bits()).collect();
    let texture = Texture { size: [83, 1, 1], channels: 1, whole: false, levels: [83, 41, 20].map(level).to_vec() };
    let root = vec![vec![(1.0 / texels as f32).to_bits(), 0.5f32.to_bits()]];
    let mut memory = Memory { buffers: vec![vec![], vec![0; N as usize], vec![]], textures: vec![(0, texture)], root, ..Memory::default() };
    execute(p, [1; 3], &mut memory).unwrap();
    memory.buffers[1].iter().map(|&x| f32::from_bits(x) as u32).collect()
}

#[test]
fn a_place_that_counts_texels_gives_the_texel_it_counts() {
    for (level, texels) in [(None, 83), (Some(0), 83), (Some(1), 41)] {
        let before = program(level, true, false);
        let mut after = before.clone();
        assert!(run(&mut after, &CARD));
        check::check(&after).unwrap();
        let wanted: Vec<u32> = (0..N).map(|n| n.min(texels - 1)).collect();
        assert_ne!(taken(&before, texels), wanted, "no place is a digit low");
        assert_eq!(taken(&after, texels), wanted);
    }
}

#[test]
fn other_samples_stay() {
    // A sampler that cuts on the console too, a place that need not be an edge.
    for (rounds, off) in [(false, false), (true, true)] {
        assert!(!run(&mut program(Some(1), rounds, off), &CARD));
    }
    assert!(!run(&mut program(Some(1), true, false), &OPTIONS));
}
