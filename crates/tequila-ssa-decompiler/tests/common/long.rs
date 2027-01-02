//! Atomics on texels that are one number of 64 bits, with answers worked out
//! by hand.

use crate::build::{Build, bytes, entry, whole};
use tequila_ssa_decompiler::clean::{Address, Atomic, Class, Clean, Element, Op, Scalar, Shape, Stmt, Ty, What};

/// What is done to one texel, the number to compare with, and what was there
/// before: a word that is done alone goes wrong in each.
pub const STEPS: [(Atomic, u64, Option<u64>, Option<u64>); 13] = [
    (Atomic::Swap, 0x1_0000_0005, None, None),
    (Atomic::Add, 0xFFFF_FFFF, None, Some(0x1_0000_0005)),
    (Atomic::UnsignedMax, 0x1_FFFF_FFFF, None, Some(0x2_0000_0004)),
    (Atomic::CompareSwap, 0x7, Some(0x2_0000_0005), Some(0x2_0000_0004)),
    (Atomic::CompareSwap, 0x8000_0000_0000_0007, Some(0x2_0000_0004), Some(0x2_0000_0004)),
    (Atomic::SignedMin, 0, None, Some(0x8000_0000_0000_0007)),
    (Atomic::UnsignedMin, 0x9_0000_0000, None, Some(0x8000_0000_0000_0007)),
    (Atomic::Sub, 1, None, Some(0x9_0000_0000)),
    (Atomic::Xor, 0x1_0000_000F, None, Some(0x8_FFFF_FFFF)),
    (Atomic::And, 0xF_FFFF_0000, None, Some(0x9_FFFF_FFF0)),
    (Atomic::Or, 0x10_0000_0001, None, Some(0x9_FFFF_0000)),
    (Atomic::SignedMax, 0xF000_0000_0000_0000, None, Some(0x19_FFFF_0001)),
    (Atomic::Add, 0, None, Some(0x19_FFFF_0001)),
];

/// The steps one after the other, and each old number stored as two words. The
/// last is asked for nothing: what is behind the others is one more effect.
pub fn atomics() -> Clean {
    let mut b = Build::new([1, 1, 1]);
    let on = b.resource(Class::Write, Shape::Texture2D { array: false, samples: false }, entry(32));
    let r = &mut b.p.resources[on.0 as usize];
    (r.element, r.channels) = (Element::Long, 2);
    let out = b.resource(Class::Write, Shape::Bytes, entry(33));
    let two = Ty::of(Scalar::U32, 2);
    let place = b.u32(1);
    let at = Address::Texel([Some(place), Some(place), None, None]);
    for (n, (op, data, against, _)) in STEPS.into_iter().enumerate() {
        let [data, against] = [Some(data), against].map(|x| {
            x.map(|x| {
                let words = [x as u32, (x >> 32) as u32].map(|w| b.u32(w));
                b.make(Op::Vector, two, &words)
            })
        });
        let what = What::Atomic { op, data: data.expect("a number"), against };
        let old = b.access(Some(whole(on)), at, what, two);
        b.line(Stmt::Let(old));
        b.store(whole(out), bytes(None, 8 * n as u32), old);
    }
    let zero = b.u32(0);
    let data = b.make(Op::Vector, two, &[zero, zero]);
    let last = b.access(Some(whole(on)), at, What::Atomic { op: Atomic::Or, data, against: None }, two);
    b.line(Stmt::Do(last));
    b.finish()
}
