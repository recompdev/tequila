//! Values read from other lanes by a pattern: a program for the tests.

use crate::build::{Build, bytes, entry, whole};
use tequila_ssa_decompiler::clean::*;

pub const PATTERNS: [Op; 7] = [
    Op::LaneSwizzle { and: 31, or: 0, xor: 1 },
    Op::LaneSwizzle { and: 31, or: 0, xor: 16 },
    Op::LaneSwizzle { and: 28, or: 2, xor: 9 },
    Op::QuadSwizzle(0b10_11_00_01),
    Op::QuadSwizzle(0b11_11_01_01),
    Op::QuadSwizzle(0b10_10_10_10),
    Op::QuadSwizzle(0b00_10_11_01),
];

/// Each lane of a group writes what it reads by each pattern, some lanes only
/// if `some`.
pub fn program(threads: u32, wave: u8, some: bool) -> Clean {
    let mut b = Build::new([threads, 1, 1]);
    b.p.wave = wave;
    let out = b.resource(Class::Write, Shape::Bytes, entry(0));
    let n = b.input(Input::GroupIndex, Ty::U32);
    let (many, five) = (b.u32(4 * PATTERNS.len() as u32), b.u32(5));
    let at = b.make(Op::IntMul, Ty::U32, &[n, many]);
    let data = b.make(Op::Not, Ty::U32, &[n]);
    let reads = |b: &mut Build| {
        for (k, op) in PATTERNS.into_iter().enumerate() {
            let v = b.make(op, Ty::U32, &[data]);
            b.store(whole(out), bytes(at, 4 * k as u32), v);
        }
    };
    if some {
        let bit = b.make(Op::IntMul, Ty::U32, &[n, five]);
        let four = b.u32(4);
        let bit = b.make(Op::And, Ty::U32, &[bit, four]);
        let zero = b.u32(0);
        let on = b.make(Op::Compare(Compare::IntNe), Ty::BOOL, &[bit, zero]);
        b.choose(on, reads, |_| {});
    } else {
        reads(&mut b);
    }
    b.finish()
}
