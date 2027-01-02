//! Group memory in every use of it: a program for the tests.

use crate::build::{Build, bytes, entry, whole};
use tequila_ssa_decompiler::clean::*;

pub const LANES: u32 = 128;
/// Words each lane reads of its own, and writes.
pub const IN: usize = 8;
pub const OUT: usize = 32;

const COMMON: [Atomic; 9] = [
    Atomic::Add,
    Atomic::Sub,
    Atomic::And,
    Atomic::Or,
    Atomic::Xor,
    Atomic::SignedMin,
    Atomic::SignedMax,
    Atomic::UnsignedMin,
    Atomic::UnsignedMax,
];

/// Each lane fills 16 bytes, reads and changes bytes at places that its input
/// names, many of them outside, and writes what it saw and what is there last.
/// The input: two places, then data. No lane depends on which comes first.
pub fn program(group_bytes: u32) -> Clean {
    let mut b = Build::new([LANES, 1, 1]);
    b.p.group_bytes = group_bytes;
    let input = b.resource(Class::Read, Shape::Bytes, entry(0));
    let out = b.resource(Class::Write, Shape::Bytes, entry(1));
    let four = Ty::of(Scalar::U32, 4);
    let n = b.input(Input::GroupIndex, Ty::U32);
    let [four_bits, in_bytes, out_bytes] = [4, 4 * IN as u32, 4 * OUT as u32].map(|k| b.u32(k));
    let own = b.make(Op::ShiftLeft, Ty::U32, &[n, four_bits]);
    let from = b.make(Op::IntMul, Ty::U32, &[n, in_bytes]);
    let to = b.make(Op::IntMul, Ty::U32, &[n, out_bytes]);
    let first = b.load(whole(input), bytes(from, 0), four);
    let data = b.load(whole(input), bytes(from, 16), four);
    let [near, far, x, y] = [0, 1, 2, 3].map(|k| b.make(Op::Part(k), Ty::U32, &[first]));
    let mut place = 0;
    let mut keep = |b: &mut Build, v: Value| {
        b.store(whole(out), bytes(to, place), v);
        place += 4 * u32::from(b.p.ty(v).width);
    };

    let zero = b.u32(0);
    let none = b.make(Op::Vector, four, &[zero; 4]);
    b.store(None, bytes(own, 0), none);
    b.store(None, bytes(own, 16 * LANES), none);
    b.effect(Op::GroupBarrier { meets: true });
    b.store(None, bytes(own, 0), data);
    b.effect(Op::GroupBarrier { meets: true });

    // Floats, words that straddle the end, and a sum that wraps.
    let seen = b.load(None, bytes(near, 0), Ty::of(Scalar::F32, 3));
    keep(&mut b, seen);
    let seen = b.load(None, bytes(far, 8), four);
    keep(&mut b, seen);
    let seen = b.load(None, bytes(None, group_bytes - 8), four);
    keep(&mut b, seen);
    b.effect(Op::GroupBarrier { meets: true });

    // The first lanes are in front of the memory, or behind its end.
    let less = b.u32(0u32.wrapping_sub(512));
    let before = b.make(Op::IntAdd, Ty::U32, &[own, less]);
    let pair = b.make(Op::Vector, Ty::of(Scalar::U32, 2), &[x, y]);
    b.store(None, bytes(before, 264), pair);
    b.effect(Op::GroupBarrier { meets: true });
    b.store(None, bytes(own, group_bytes - 72), pair);

    for op in COMMON {
        b.effect(Op::GroupBarrier { meets: true });
        b.atomic(None, bytes(near, 4), op, x, None);
    }
    b.effect(Op::GroupBarrier { meets: true });
    let old = b.atomic(None, bytes(before, 520), Atomic::Swap, y, None);
    keep(&mut b, old);
    let old = b.atomic(None, bytes(own, 12), Atomic::Add, y, None);
    keep(&mut b, old);
    // One that finds what it looks for, and one that does not.
    let sum = b.make(Op::IntAdd, Ty::U32, &[old, y]);
    for against in [sum, y] {
        let old = b.atomic(None, bytes(own, 12), Atomic::CompareSwap, x, Some(against));
        keep(&mut b, old);
    }
    b.effect(Op::GroupBarrier { meets: false });
    b.effect(Op::DeviceBarrier);
    b.effect(Op::GroupBarrier { meets: true });

    let last = b.load(None, bytes(own, 0), four);
    keep(&mut b, last);
    let last = b.load(None, bytes(own, 16 * LANES), four);
    keep(&mut b, last);
    b.finish()
}

/// Its input: places near the memory's end, near 0 from both sides, and any.
pub fn input(group_bytes: u32, mut roll: impl FnMut() -> u32) -> Vec<u32> {
    let mut words = Vec::new();
    for lane in 0..LANES {
        for _ in 0..2 {
            let n = roll();
            let step = 4 * (n >> 8 & 7);
            words.push(match n & 3 {
                0 => (group_bytes - 16).wrapping_add(step),
                1 => 0u32.wrapping_sub(step),
                2 => ((n >> 8) % group_bytes) & !3,
                _ => n & !3,
            });
        }
        words.extend((2..IN as u32).map(|k| (lane as f32 + k as f32 / 8.0).to_bits()));
    }
    words
}
