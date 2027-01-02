//! Memory in halves of a word, beside whole ones: a program for the tests.

use crate::build::{Build, bytes, entry, whole};
use tequila_ssa_decompiler::clean::*;

/// More than a wave, which would else be named and which WARP has not.
pub const LANES: u32 = 128;
/// Bytes of group memory: a half for each lane, a word for each lane, and room.
pub const GROUP: u32 = 6 * LANES + 12;
/// Words of the input, and of the output for each lane.
pub const IN: usize = 2 * LANES as usize;
pub const OUT: usize = 12;

/// Two lanes store to one word at once, in the output and in group memory. The
/// input holds for each lane a place, which may be outside, and a number. If
/// `words`, group memory is read and written as words too.
pub fn program(words: bool) -> Clean {
    let mut b = Build::new([LANES, 1, 1]);
    b.p.group_bytes = GROUP;
    let input = b.resource(Class::Read, Shape::Bytes, entry(0));
    let halves = b.resource(Class::Write, Shape::Bytes, entry(1));
    let out = b.resource(Class::Write, Shape::Bytes, entry(2));
    let (word, short, float) = (Ty::U32, Ty::one(Scalar::U16), Ty::one(Scalar::F16));
    let n = b.input(Input::GroupIndex, Ty::U32);
    let [one, two, three, even, whole_word, stride] = [1, 2, 3, !1, !3, 4 * OUT as u32].map(|k| b.u32(k));
    let at_half = b.make(Op::ShiftLeft, word, &[n, one]);
    let at_word = b.make(Op::ShiftLeft, word, &[n, two]);
    let from = b.make(Op::ShiftLeft, word, &[n, three]);
    let to = b.make(Op::IntMul, word, &[n, stride]);
    let any = b.load(whole(input), bytes(from, 0), word);
    let any = b.make(Op::And, word, &[any, even]);
    let number = b.load(whole(input), bytes(from, 4), word);
    let mut place = 0;
    let mut keep = |b: &mut Build, v: Value| {
        for k in 0..b.p.ty(v).width {
            let Ty { scalar, width } = b.p.ty(v);
            let part = if width == 1 { v } else { b.make(Op::Part(k), Ty::one(scalar), &[v]) };
            let part = match scalar {
                Scalar::F16 => b.make(Op::FromHalf, Ty::F32, &[part]),
                Scalar::U16 => {
                    let none = b.constant(Scalar::U16, 0);
                    b.make(Op::PackHalves, word, &[part, none])
                }
                _ => part,
            };
            b.store(whole(out), bytes(to, place), part);
            place += 4;
        }
    };

    // Buffers: a place that is any, one that is not a whole word, three in a row.
    let seen = b.load(whole(input), bytes(any, 2), short);
    keep(&mut b, seen);
    let seen = b.load(whole(input), bytes(at_half, 6), Ty::of(Scalar::U16, 3));
    keep(&mut b, seen);
    let low = b.make(Op::Half(0), short, &[number]);
    b.store(whole(halves), bytes(at_half, 0), low);

    // Group memory: halves first, words behind them.
    let small = b.make(Op::UnsignedToFloat, float, &[n]);
    b.store(None, bytes(at_half, 0), small);
    let high = b.make(Op::Half(1), short, &[number]);
    if words {
        b.store(None, bytes(at_word, 2 * LANES), number);
    } else {
        let both = b.make(Op::Vector, Ty::of(Scalar::U16, 2), &[low, high]);
        b.store(None, bytes(at_word, 2 * LANES), both);
    }
    let rest = b.make(Op::Vector, Ty::of(Scalar::U16, 3), &[low, high, low]);
    let first = b.make(Op::Compare(Compare::UnsignedLt), Ty::BOOL, &[n, one]);
    b.choose(first, |b| {
        b.store(None, bytes(None, 6 * LANES), rest);
        b.store(None, bytes(None, 6 * LANES + 6), rest);
    }, |_| {});
    b.effect(Op::GroupBarrier { meets: true });
    let seen = b.load(None, bytes(any, 2), short);
    keep(&mut b, seen);
    let seen = b.load(None, bytes(at_half, 4), float);
    keep(&mut b, seen);
    if words {
        let holds = b.make(Op::And, word, &[at_half, whole_word]);
        let seen = b.load(None, bytes(holds, 0), word);
        keep(&mut b, seen);
    }
    b.effect(Op::GroupBarrier { meets: true });
    // Some of them past the end.
    b.store(None, bytes(at_half, GROUP - 40), low);
    b.effect(Op::GroupBarrier { meets: true });
    let seen = b.load(None, bytes(None, GROUP - 2), short);
    keep(&mut b, seen);
    let seen = b.load(None, bytes(at_half, GROUP - 48), Ty::of(Scalar::U16, 2));
    keep(&mut b, seen);
    b.finish()
}

pub fn input(mut roll: impl FnMut() -> u32) -> Vec<u32> {
    (0..LANES)
        .flat_map(|_| {
            let n = roll();
            let near = (n >> 8) % (GROUP + 16);
            [if n & 7 == 0 { n } else { near }, roll()]
        })
        .collect()
}
