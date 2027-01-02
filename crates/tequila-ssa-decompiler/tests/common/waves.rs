//! What a lane learns of the whole wave: a program for the tests.

use crate::build::{Build, bytes, entry, whole};
use tequila_ssa_decompiler::clean::*;

const CONDITION: Scalar = Scalar::Bool;
const WORD: Scalar = Scalar::U32;
const FLOAT: Scalar = Scalar::F32;
const HALF: Scalar = Scalar::F16;

/// Each operation, and what it is asked about.
pub const QUESTIONS: [(Op, Scalar); 28] = [
    (Op::AnyLane, CONDITION),
    (Op::CountLanes, CONDITION),
    (Op::CountBelow, CONDITION),
    (Op::Ballot(0), CONDITION),
    (Op::Ballot(1), CONDITION),
    (Op::FirstLane, CONDITION),
    (Op::FirstLane, WORD),
    (Op::FirstLane, FLOAT),
    (Op::FirstLane, HALF),
    (Op::Reduce(Scan::IntAdd), WORD),
    (Op::Reduce(Scan::UnsignedMin), WORD),
    (Op::Reduce(Scan::UnsignedMax), WORD),
    (Op::Reduce(Scan::SignedMin), WORD),
    (Op::Reduce(Scan::SignedMax), WORD),
    (Op::Reduce(Scan::And), WORD),
    (Op::Reduce(Scan::Or), WORD),
    (Op::Reduce(Scan::Xor), WORD),
    (Op::Reduce(Scan::FloatAdd), FLOAT),
    (Op::Reduce(Scan::FloatMin), FLOAT),
    (Op::Reduce(Scan::FloatMax), FLOAT),
    (Op::Reduce(Scan::FloatAdd), HALF),
    (Op::Reduce(Scan::FloatMin), HALF),
    (Op::Reduce(Scan::FloatMax), HALF),
    (Op::ScanBelow(Scan::IntAdd), WORD),
    (Op::ScanBelow(Scan::FloatAdd), FLOAT),
    (Op::ScanBelow(Scan::FloatAdd), HALF),
    (Op::LaneIndex, WORD),
    (Op::IsFirstLane, CONDITION),
];

/// Each lane asks every question of its own numbers and writes the answers; if
/// `some`, only every third lane. Sums of these floats are exact in any order.
pub fn program(threads: u32, wave: u8, some: bool) -> Clean {
    let mut b = Build::new([threads, 1, 1]);
    b.p.wave = wave;
    let out = b.resource(Class::Write, Shape::Bytes, entry(0));
    let n = b.input(Input::GroupIndex, Ty::U32);
    let [zero, one, three, stride, mix, shift] = [0, 1, 3, 4 * QUESTIONS.len() as u32, 0x9E37_79B9, 27].map(|k| b.u32(k));
    let at = b.make(Op::IntMul, Ty::U32, &[n, stride]);
    let word = b.make(Op::IntMul, Ty::U32, &[n, mix]);
    let small = b.make(Op::ShiftRight, Ty::U32, &[word, shift]);
    let float = b.make(Op::UnsignedToFloat, Ty::F32, &[small]);
    let ten = b.f32(-10.0);
    let float = b.make(Op::FloatAdd, Ty::F32, &[float, ten]);
    let half = b.make(Op::ToHalf, Ty::one(HALF), &[float]);
    let odd = b.make(Op::And, Ty::U32, &[small, one]);
    let odd = b.make(Op::Compare(Compare::IntNe), Ty::BOOL, &[odd, zero]);
    let asks = |b: &mut Build| {
        for (k, (op, of)) in QUESTIONS.into_iter().enumerate() {
            let own = match of {
                Scalar::Bool => odd,
                Scalar::F32 => float,
                Scalar::F16 => half,
                _ => word,
            };
            let args: &[Value] = if op.arity() == Some(0) { &[] } else { &[own] };
            let to = match op {
                Op::CountLanes | Op::CountBelow | Op::Ballot(_) => WORD,
                _ => of,
            };
            let v = b.make(op, Ty::one(to), args);
            let v = match to {
                Scalar::Bool => b.make(Op::Select, Ty::U32, &[v, one, zero]),
                Scalar::F16 => b.make(Op::FromHalf, Ty::F32, &[v]),
                _ => v,
            };
            b.store(whole(out), bytes(at, 4 * k as u32), v);
        }
    };
    if some {
        let third = b.make(Op::UnsignedMulHigh, Ty::U32, &[n, mix]);
        let third = b.make(Op::And, Ty::U32, &[third, three]);
        let on = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[third, one]);
        b.choose(on, asks, |_| {});
    } else {
        asks(&mut b);
    }
    b.finish()
}
