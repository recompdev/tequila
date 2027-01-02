// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! The step that puts the fog together, by hand: a cell for each thread, four
//! neighbours in the four places that add one, and the weight of the old light.

use crate::corrections::build::{Build, bytes, whole};
use super::super::moving_light::follow;
use crate::corrections::run::{Memory, Texture, run};
use tequila_ssa_decompiler::clean::*;

#[derive(Clone, Copy, PartialEq)]
enum Other {
    Nothing,
    /// A cell starts elsewhere in the second block.
    Place,
    /// Another view gives the light.
    View,
    /// The neighbours are added in three places.
    Three,
    /// The marched texel has another weight.
    Weight,
    /// The table starts with another texel.
    Table,
}

const FLAT: Shape = Shape::Texture2D { array: false, samples: false };
/// The cells are 8 by 8, and the fog's texels 16 by 16.
const FOG: f32 = 16.0;
/// How many cells a neighbour is from the one before.
const APART: u32 = 9;

struct Views {
    marched: usize,
    light: usize,
    motion: usize,
    before: usize,
    exposure: usize,
    change: usize,
    view: usize,
    out: usize,
}

fn program(other: Other) -> (Clean, Views) {
    let mut b = Build::new([8, 8, 1]);
    b.p.group_bytes = 2048;
    let mut slot = 0;
    let mut named = |b: &mut Build, class, shape, register, channels| {
        slot += 1;
        let r = b.resource(class, shape, Bound::Root { slot });
        let of = &mut b.p.resources[r.0 as usize];
        (of.register, of.channels) = (Some(register), channels);
        if channels > 0 {
            of.element = Element::Float;
        }
        r
    };
    let marched = named(&mut b, Class::Read, FLAT, 266, 2);
    let light = named(&mut b, Class::Read, FLAT, if other == Other::View { 311 } else { 310 }, 3);
    let motion = named(&mut b, Class::Read, FLAT, 314, 4);
    let before = named(&mut b, Class::Read, FLAT, 340, 3);
    let exposure = named(&mut b, Class::Read, Shape::Structured { stride: 16 }, 90, 0);
    let change = named(&mut b, Class::Read, Shape::Structured { stride: 16 }, 91, 0);
    let view = named(&mut b, Class::Constants, Shape::Bytes, 11, 0);
    let out = named(&mut b, Class::Write, Shape::Bytes, 1, 0);
    let table = vec![0, 0, 1, 0, 1, u32::from(other != Other::Table), 0, 1, 7, 7];
    b.resource(Class::Read, Shape::Structured { stride: 4 }, Bound::Held(table));
    let linear = Sampler {
        min: Filter::Linear,
        mag: Filter::Linear,
        mip: Filter::Linear,
        anisotropy: 1,
        wrap: [Wrap::Clamp; 3],
        least_lod: 0,
        most_lod: 3072,
        lod_bias: 0,
        fold: Fold::Average,
        test: Test::Never,
        border: Border::TransparentBlack,
        rounds: false,
    };
    let sampler = whole(b.resource(Class::Sampler, Shape::Sampler { compares: false }, Bound::Fixed(linear)));

    let lane = b.input(Input::GroupIndex, Ty::U32);
    let ([zero, three, four, seven, fifteen], [no, one, two]) = ([0, 3, 4, 7, 15].map(|n| b.u32(n)), [0.0, 1.0, 2.0].map(|x| b.f32(x)));
    let first = |r| (whole(r), Address::Element { index: zero, byte: Offset { value: None, fixed: 0 } });
    let texel = |[x, y]: [Value; 2]| Address::Texel([Some(x), Some(y), None, None]);
    let parts = |b: &mut Build, v: Value, n: u8| (0..n).map(|n| b.make(Op::Part(n), Ty::F32, &[v])).collect::<Vec<_>>();
    let second = |b: &mut Build, start: Value, more: u32| {
        let k = b.u32(1024 + more + if other == Other::Place { 16 } else { 0 });
        b.make(Op::IntAdd, Ty::U32, &[k, start])
    };
    let own = b.make(Op::ShiftLeft, Ty::U32, &[lane, four]);
    // What is loaded for other ends: the size of a texel, the motion, the change of the exposure.
    for (n, fixed) in [432, 436].into_iter().enumerate() {
        let size = b.load(whole(view), bytes(None, fixed), Ty::F32);
        b.store(whole(out), bytes(own, 4 * n as u32 + 4), size);
    }
    let (on, at) = first(change);
    let grown = b.load(on, at, Ty::F32);
    b.store(whole(out), bytes(own, 12), grown);

    // The fill.
    let cell = [three, seven].map(|n| b.make(if n == three { Op::ShiftRight } else { Op::And }, Ty::U32, &[lane, n]));
    let any = b.less(lane, lane);
    let all = b.make(Op::BoolNot, Ty::BOOL, &[any]);
    b.choose(all, |b| {
        let new = b.load(whole(light), texel(cell), Ty::of(Scalar::F32, 3));
        let new = parts(b, new, 3);
        let which = b.load(whole(marched), texel(cell), Ty::of(Scalar::F32, 2));
        let which = parts(b, which, 2);
        let (on, at) = first(exposure);
        let by = b.load(on, at, Ty::F32);
        let start = second(b, own, 0);
        b.store(None, bytes(start, 12), which[0]);
        for n in [2, 0, 1] {
            let x = b.make(Op::FloatMulZero, Ty::F32, &[by, new[n]]);
            b.store(None, bytes(start, 4 * n as u32), x);
        }
        b.store(None, bytes(own, 12), which[1]);
    }, |_| {});
    b.effect(Op::GroupBarrier { meets: true });

    // Four neighbours, at the squares 0, 1, 2 and 3 of their distance.
    let sums = [no; 4].map(|v| b.join(v));
    let column = b.make(Op::And, Ty::U32, &[lane, fifteen]);
    for n in 0..if other == Other::Three { 3 } else { 4 } {
        b.choose(all, |b| {
            let (apart, square) = (b.u32(APART * n), b.f32(n as f32));
            let from = b.make(Op::IntAdd, Ty::U32, &[column, apart]);
            let from = b.make(Op::ShiftLeft, Ty::U32, &[from, four]);
            let from = second(b, from, 18 * 16);
            let moved = b.load(whole(motion), texel(cell), Ty::of(Scalar::F32, 3));
            let moved = parts(b, moved, 3);
            b.store(whole(out), bytes(own, 8), moved[2]);
            let below = b.make(Op::Fused, Ty::F32, &[square, two, one]);
            let weight = b.make(Op::Reciprocal, Ty::F32, &[below]);
            let old = sums.map(|j| b.read(j));
            let count = b.make(Op::FloatAdd, Ty::F32, &[weight, old[3]]);
            for k in 0..3 {
                let x = b.load(None, bytes(from, 4 * k as u32), Ty::F32);
                let x = b.make(Op::Fused, Ty::F32, &[weight, x, old[k]]);
                b.line(Stmt::Set(sums[k], x));
            }
            b.line(Stmt::Set(sums[3], count));
        }, |_| {});
    }

    // The old light, and its weight.
    let half = b.f32(0.5);
    let how = Sampling { sampler, level: Level::Zero, against: None, offset: [None; 3], least: None };
    let old = b.access(Some(whole(before)), texel([half; 2]), What::Sample { mask: 7, how }, Ty::of(Scalar::F32, 3));
    b.line(Stmt::Let(old));
    let old = parts(&mut b, old, 3);
    b.store(whole(out), bytes(own, 8), old[0]);
    let n = b.make(Op::And, Ty::U32, &[lane, three]);
    let ones = b.u32(1);
    let n = b.make(Op::IntAdd, Ty::U32, &[n, ones]);
    let n = b.make(Op::SignedToFloat, Ty::F32, &[n]);
    let part = b.make(Op::ReciprocalInteger, Ty::F32, &[n]);
    let part = b.make(if other == Other::Weight { Op::FloatAbs } else { Op::FloatNeg }, Ty::F32, &[part]);
    let kept = b.make(Op::FloatAdd, Ty::F32, &[one, part]);
    let mine = b.less(lane, seven);
    let weight = b.make(Op::Select, Ty::F32, &[mine, kept, one]);
    b.store(whole(out), bytes(own, 0), weight);
    let views = [marched, light, motion, before, exposure, change, view, out].map(|r| r.0 as usize);
    let [marched, light, motion, before, exposure, change, view, out] = views;
    (b.finish(), Views { marched, light, motion, before, exposure, change, view, out })
}

/// What the program is given: the new light at the place of a texel, the old one, how
/// far the picture moved, in texels.
struct Given {
    new: fn(f32, f32) -> f32,
    old: fn(f32, f32) -> f32,
    moved: f32,
}

const EXPOSURE: f32 = 2.0;
const CHANGE: f32 = 0.5;
const TINT: [f32; 3] = [1.0, 0.5, 0.25];

/// Which texel of its cell is marched, and where that is.
fn marched(cell: usize) -> (usize, [f32; 2]) {
    let (x, y) = (cell >> 3, cell & 7);
    let which = (x + 3 * y) % 4;
    let (dx, dy) = [(0, 0), (1, 0), (1, 1), (0, 1)][which];
    (which, [2 * x + dx, 2 * y + dy].map(|n| n as f32))
}

/// The weights that the program writes, a lane after the other.
fn weights(p: &Clean, v: &Views, given: &Given) -> Vec<f32> {
    let texture = |size: usize, channels: usize, f: &dyn Fn(usize, usize) -> [f32; 4]| {
        let words = (0..size * size).flat_map(|i| f(i % size, i / size).into_iter().take(channels)).map(f32::to_bits).collect();
        Texture { size: [size as u32, size as u32, 1], channels, whole: false, levels: vec![words] }
    };
    let tinted = |x: f32| [x * TINT[0], x * TINT[1], x * TINT[2], 0.0];
    let textures = vec![
        (v.marched, texture(8, 2, &|x, y| [marched(8 * x + y).0 as f32, 50.0, 0.0, 0.0])),
        (v.light, texture(8, 3, &|x, y| {
            let [x, y] = marched(8 * x + y).1;
            tinted((given.new)(x, y) / EXPOSURE)
        })),
        (v.motion, texture(8, 4, &|_, _| [given.moved / FOG, 0.0, 0.0, 1.0])),
        (v.before, texture(16, 3, &|x, y| tinted((given.old)(x as f32, y as f32) / CHANGE))),
    ];
    let mut buffers = vec![vec![]; p.resources.len()];
    buffers[v.exposure] = vec![EXPOSURE.to_bits(); 4];
    buffers[v.change] = vec![CHANGE.to_bits(); 4];
    buffers[v.view] = vec![(1.0 / FOG).to_bits(); 128];
    buffers[v.out] = vec![7; 256];
    let mut m = Memory { buffers, textures, ..Memory::default() };
    run(p, [1, 1, 1], &mut m).unwrap();
    m.buffers[v.out].chunks(4).map(|c| f32::from_bits(c[0])).collect()
}

/// The same by the words of the row: the weight of a lane that did not march.
fn expected(lane: usize, given: &Given) -> f32 {
    let n = ((lane & 3) + 1) as f32;
    let bright = |x: f32| x * (0.2125 * TINT[0] + 0.7154 * TINT[1] + 0.0721 * TINT[2]);
    let (mut sums, mut count) = ([0.0; 3], 0.0);
    for near in 0..4 {
        let [x, y] = marched((lane & 15) + APART as usize * near + 18).1;
        let weight = 1.0 / (2.0 * near as f32 + 1.0);
        let new = bright((given.new)(x, y));
        let more = if x + 0.5 + given.moved <= FOG { new - bright((given.old)(x + given.moved, y)) } else { 0.0 };
        for (sum, x) in sums.iter_mut().zip([more, more * more, new]) {
            *sum += weight * x;
        }
        count += weight;
    }
    let [more, square, light] = sums.map(|sum| sum / count);
    let scatter = (square - more * more).abs().sqrt() + 0.005 * light;
    1.0 - (more.abs() / scatter - 0.75).clamp(0.0, 1.0) / n
}

fn check_all(given: &Given) -> Vec<f32> {
    let (p, v) = program(Other::Nothing);
    let mut after = p.clone();
    assert!(follow(&mut after));
    check::check(&after).unwrap();
    let [title, ours] = [&p, &after].map(|p| weights(p, &v, given));
    for lane in 0..64 {
        let n = ((lane & 3) + 1) as f32;
        if lane < 7 {
            assert_eq!((title[lane], ours[lane]), (1.0 - 1.0 / n, 1.0 - 1.0 / n), "the marched texel's is the title's");
        } else {
            assert_eq!(title[lane], 1.0);
            let own = expected(lane, given);
            assert!((ours[lane] - own).abs() < 1e-3, "lane {lane}: {} for {own}", ours[lane]);
        }
    }
    ours
}

fn edge(x: f32, y: f32) -> f32 {
    if x + y > 15.0 { 9.0 } else { 0.5 }
}

#[test]
fn a_light_that_stands_leaves_the_old_fog_as_it_is() {
    for moved in [0.0, 2.0] {
        let still = Given { new: edge, old: if moved == 0.0 { edge } else { |x, y| edge(x - 2.0, y) }, moved };
        assert!(check_all(&still)[7..].iter().all(|w| *w == 1.0), "however sharp it is, and where the picture moved with it");
    }
}

#[test]
fn a_light_that_grows_or_goes_out_is_followed_by_all_texels() {
    for new in [|x, y| 1.1 * edge(x, y), |_, _| 0.0] as [fn(f32, f32) -> f32; 2] {
        let ours = check_all(&Given { new, old: |_, _| 1.0, moved: 0.0 });
        assert!(ours[7..].iter().any(|w| *w < 1.0));
    }
    let ours = check_all(&Given { new: |_, _| 1.2, old: |_, _| 1.0, moved: 0.0 });
    for (lane, w) in ours.iter().enumerate().skip(7) {
        assert!((w - (1.0 - 1.0 / ((lane & 3) + 1) as f32)).abs() < 1e-5, "all of it: as large a part as the marched texel's");
    }
}

#[test]
fn noise_of_either_sign_is_no_change() {
    // Every neighbour is off to the other side than the one before.
    let ours = check_all(&Given { new: |_, y| if y as u32 / 2 % 2 == 0 { 1.1 } else { 0.9 }, old: |_, _| 1.0, moved: 0.0 });
    assert!(ours[7..].iter().all(|w| *w == 1.0));
}

#[test]
fn what_was_not_in_the_picture_says_nothing() {
    let ours = check_all(&Given { new: |_, _| 5.0, old: |_, _| 1.0, moved: 40.0 });
    assert!(ours[7..].iter().all(|w| *w == 1.0));
}

#[test]
fn another_form_is_left_alone() {
    for other in [Other::Place, Other::View, Other::Three, Other::Weight, Other::Table] {
        let mut p = program(other).0;
        let before = p.clone();
        assert!(!follow(&mut p));
        assert_eq!(p, before);
    }
}
