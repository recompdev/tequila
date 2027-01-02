//! The nearest reciprocal out of one that is off, on the processor.

use super::*;
use crate::build::{Build, bytes, entry, whole};
use crate::clean::*;
use crate::edit::each_line;
use crate::run::{Memory, run as execute};
use crate::write::dxil::{Faults, tests::OPTIONS};

const CARD: Options = Options { faults: Faults::NVIDIA, ..OPTIONS };

/// A thread for each word of the lists: a number, and its reciprocal as a card
/// gives it. The bits of what becomes of it.
fn mended(numbers: Vec<u32>, given: Vec<u32>) -> Vec<u32> {
    let count = numbers.len() as u32;
    let mut b = Build::new([count, 1, 1]);
    let [numbers_, given_] = [0, 1].map(|n| b.resource(Class::Read, Shape::Bytes, entry(n)));
    let out = b.resource(Class::Write, Shape::Bytes, entry(2));
    let (n, four) = (b.input(Input::GroupIndex, Ty::U32), b.u32(4));
    let at = b.make(Op::IntMul, Ty::U32, &[n, four]);
    let a = b.load(whole(numbers_), bytes(at, 0), Ty::F32);
    let near = b.load(whole(given_), bytes(at, 0), Ty::F32);
    let v = b.make(Op::Reciprocal, Ty::F32, &[a]);
    b.store(whole(out), bytes(at, 0), v);
    let mut p = b.finish();
    assert!(each_line(&mut p, |e, line| {
        let found = matches!(*line, Stmt::Let(l) if l == v);
        if found {
            e.p.values[v.0 as usize] = nearest(e, v, a, near);
        }
        found
    }));
    check::check(&p).unwrap();
    let mut memory = Memory { buffers: vec![numbers, given, vec![0; count as usize]], ..Memory::default() };
    execute(&p, [1; 3], &mut memory).unwrap();
    memory.buffers.swap_remove(2)
}

/// Digits at both ends, whole numbers, and some of everywhere.
fn digits() -> Vec<u32> {
    let mut all: Vec<u32> = (0..20).chain((1 << 23) - 20..1 << 23).collect();
    all.extend((1..100u32).map(|n| (n as f32).to_bits() & 0x7F_FFFF));
    all.extend((0..150u32).map(|n| n.wrapping_mul(0x9E37_79B1) >> 9));
    all
}

#[test]
fn a_reciprocal_a_few_digits_off_becomes_the_nearest() {
    for exponent in [1, 126, 127, 128, 251] {
        for sign in [0, 1 << 31] {
            let numbers: Vec<u32> = digits().into_iter().map(|m| sign | exponent << 23 | m).collect();
            let right: Vec<u32> = numbers.iter().map(|&a| (1.0 / f32::from_bits(a)).to_bits()).collect();
            for off in -3i32..=3 {
                let given = right.iter().map(|r| r.wrapping_add_signed(off)).collect();
                let got = mended(numbers.clone(), given);
                for ((a, got), right) in numbers.iter().zip(got).zip(&right) {
                    assert_eq!(got, *right, "1 / {} given {off} off", f32::from_bits(*a));
                }
            }
        }
    }
}

#[test]
fn what_has_no_digits_to_mend_stays() {
    let numbers = vec![0, 1 << 31, 1, f32::INFINITY.to_bits(), f32::NEG_INFINITY.to_bits(), f32::NAN.to_bits(), f32::MAX.to_bits()];
    let given: Vec<u32> = (0..numbers.len() as u32).map(|n| 0x7F80_0000 - n).collect();
    assert_eq!(mended(numbers, given.clone()), given);
}

/// `last(w * (1 / a))` behind `between` more additions; whether it is mended.
fn asked(last: Op, between: u32, options: &Options) -> bool {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, entry(0));
    let [a, w] = [0, 1].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::F32));
    let mut x = b.make(Op::Reciprocal, Ty::F32, &[a]);
    for _ in 0..between {
        x = b.make(Op::FloatMul, Ty::F32, &[w, x]);
    }
    let x = b.make(last, Ty::F32, &[x]);
    b.store(whole(out), bytes(None, 0), x);
    let mut p = b.finish();
    let changed = run(&mut p, options);
    check::check(&p).unwrap();
    changed
}

#[test]
fn only_what_is_made_whole_soon_is_mended() {
    for last in [Op::Ceil, Op::Floor, Op::Fraction] {
        assert_eq!([0, 1, 2].map(|between| asked(last, between, &CARD)), [true, true, false]);
        assert!(!asked(last, 1, &OPTIONS));
    }
    assert!(!asked(Op::FloatAbs, 1, &CARD));
}
