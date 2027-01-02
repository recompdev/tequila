// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! The light of the four probes around a pixel, where they look past it too.

use super::super::turned_probes;
use super::*;

/// Mixes the lights of four probes by how near each is and how well it looks
/// this way: for each a cosine, a nearness and a light. Stores the light, the
/// sum of the weights, and whether it is more than a hundredth.
fn mix(from: f32) -> Clean {
    let mut b = Build::new([1; 3]);
    let probes = buffer(&mut b, Class::Read);
    let to = buffer(&mut b, Class::Write);
    let [none, from, rise, one, hundredth] = [0.0, -from, 19.999_996, 1.0, 0.01].map(|x| b.f32(x));
    let [zero, next, size, count] = [0, 1, 12, 4].map(|n| b.u32(n));
    let (sum, lights, turn) = (b.join(none), b.join(none), b.join(zero));
    b.turns(|b, name| {
        let n = b.read(turn);
        let more = b.less(n, count);
        let done = b.make(Op::BoolNot, Ty::BOOL, &[more]);
        b.choose(done, |b| b.line(Stmt::Break(name)), |_| {});
        let probe = b.make(Op::IntMul, Ty::U32, &[n, size]);
        let [cosine, near, own] = [0, 4, 8].map(|at| b.load(probes, bytes(probe, at), Ty::F32));
        let past = b.make(Op::FloatAdd, Ty::F32, &[from, cosine]);
        let rises = b.make(Op::FloatMulZero, Ty::F32, &[rise, past]);
        let looks = b.make(Op::Saturate, Ty::F32, &[rises]);
        let weight = b.make(Op::FloatMulZero, Ty::F32, &[near, looks]);
        let part = b.make(Op::FloatMulZero, Ty::F32, &[weight, own]);
        for (join, more) in [(sum, weight), (lights, part)] {
            let held = b.read(join);
            let held = b.make(Op::FloatAdd, Ty::F32, &[more, held]);
            b.line(Stmt::Set(join, held));
        }
        let n = b.make(Op::IntAdd, Ty::U32, &[n, next]);
        b.line(Stmt::Set(turn, n));
    });
    let (all, light) = (b.read(sum), b.read(lights));
    let less = |b: &mut Build, x, y| b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[x, y]);
    let some = less(&mut b, none, all);
    let over = b.make(Op::Reciprocal, Ty::F32, &[all]);
    let mean = b.make(Op::FloatMulZero, Ty::F32, &[light, over]);
    let light = b.make(Op::Select, Ty::F32, &[some, mean, light]);
    let much = less(&mut b, hundredth, all);
    let much = b.make(Op::Select, Ty::F32, &[much, one, none]);
    for (n, v) in [light, all, much].into_iter().enumerate() {
        b.store(to, bytes(None, 4 * n as u32), v);
    }
    improved(b)
}

/// The three words for four probes, each a cosine, a nearness and a light.
fn mixed(p: &Clean, probes: [[f32; 3]; 4]) -> [f32; 3] {
    let mut memory = Memory { buffers: vec![probes.as_flattened().iter().map(|x| x.to_bits()).collect(), vec![0; 3]], ..Default::default() };
    run(p, [1; 3], &mut memory).unwrap();
    [0, 1, 2].map(|n| f32::from_bits(memory.buffers[1][n]))
}

#[test]
fn four_probes_that_look_past_a_pixel_still_light_it() {
    let title = mix(0.95);
    let mut p = title.clone();
    assert!(turned_probes::repair(&mut p));
    check::check(&p).unwrap();

    // All four look away: black for the title, else the mean by nearness.
    let away = [[0.9, 1.0, 2.0], [-1.0, 0.5, 4.0], [0.95, 0.0001, 600.0], [0.0, 0.5, 8.0]];
    assert_eq!(mixed(&title, away), [0.0; 3]);
    let [light, all, much] = mixed(&p, away);
    let mean = (2.0 + 2.0 + 0.06 + 4.0) / 2.0001;
    assert!((light - mean).abs() < 1e-5 && all > 0.0 && much == 0.0, "{light} {all}");
    // No probe is there at all: nothing to take light from.
    let none = away.map(|[cosine, _, light]| [cosine, 0.0, light]);
    assert_eq!([mixed(&title, none), mixed(&p, none)], [[0.0; 3]; 2]);

    // One that looks here, also by the least step and at the worst depth, among
    // three at the right depth that do not: the last bit at most.
    let least = f32::from_bits(0.95f32.to_bits() + 1);
    for cosine in [least, 0.951, 0.96, 0.99, 1.0] {
        for near in [0.000_03, 0.0001, 0.01, 1.0] {
            for place in 0..4 {
                let mut probes = [[0.9, 1.0, 60_000.0], [0.0, 1.0, 1.0], [-1.0, 1.0, 0.0], [0.949, 1.0, 9.0]];
                probes[place] = [cosine, near, 3.0];
                let ([before, all, much], after) = (mixed(&title, probes), mixed(&p, probes));
                assert!((before - after[0]).abs() <= before * 2.0 * f32::EPSILON, "{cosine} {near}: {before} {}", after[0]);
                assert!((all - after[1]).abs() <= all * f32::EPSILON && much == after[2]);
            }
        }
    }
    assert!(!turned_probes::repair(&mut p), "it is changed once");
    assert!(!turned_probes::repair(&mut mix(0.9)));
}
