//! Every rule against the operation itself: a bit that is said to be unread
//! may be anything, and the bits that are read of the answer stay.

use super::*;
use crate::build::Build;
use crate::clean::{Input, Scalar};
use crate::compute::compute;

const SHORT: Ty = Ty::one(Scalar::U16);

/// Numbers in no order, the same ones each time.
struct Numbers(u32);

impl Numbers {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    /// Edges and masks more often than chance has them.
    fn word(&mut self) -> u32 {
        let by = self.next() & 31;
        match self.next() % 8 {
            0 => 0,
            1 => u32::MAX,
            2 => 1 << by,
            3 => u32::MAX >> by,
            4 => 0xFFFF << (by & 16),
            _ => self.next(),
        }
    }
}

/// Asks the rule of `op` for operands of these types, of which the ones in
/// `known` are constants, and turns bits that it calls unread.
fn holds(op: Op, ty: Ty, of: &[Ty], known: u32, numbers: &mut Numbers) {
    let mut unread = 0;
    for _ in 0..4000 {
        let words: Vec<u32> = of.iter().map(|&t| numbers.word() & whole(t)).collect();
        let mut b = Build::new([1; 3]);
        let args: Vec<Value> = (0..of.len())
            .map(|k| if known >> k & 1 == 1 { b.constant(of[k].scalar, words[k]) } else { b.input(Input::GroupIndex, of[k]) })
            .collect();
        let v = b.make(op, ty, &args);
        let p = b.finish();
        let read = numbers.word() & whole(ty);
        let Some(bits) = operands(&p, p.def(v), read) else { continue };
        let turned: Vec<u32> = (0..of.len())
            .map(|k| words[k] ^ if known >> k & 1 == 1 { 0 } else { numbers.next() & !bits[k] & whole(of[k]) })
            .collect();
        unread += u32::from(turned != words);
        let [first, second] = [&words, &turned].map(|a| compute(op, of[0].scalar, ty.scalar, a).unwrap());
        assert_eq!(first & read, second & read, "{op:?} of {words:x?} and {turned:x?}, read {read:x}");
        assert!(bits[of.len()..].iter().all(|&b| b == 0));
    }
    assert!(unread > 100, "{op:?} was hardly asked");
}

#[test]
fn a_bit_that_is_not_read_may_be_anything() {
    let mut numbers = Numbers(0x9E37_79B9);
    for ty in [Ty::U32, SHORT] {
        for op in [Op::And, Op::Or, Op::Xor, Op::IntAdd, Op::IntSub, Op::IntMul, Op::ShiftLeft, Op::ShiftRight, Op::ShiftRightSigned] {
            for known in 0..3 {
                holds(op, ty, &[ty, ty], known, &mut numbers);
            }
        }
        holds(Op::Not, ty, &[ty], 0, &mut numbers);
        holds(Op::Bits, ty, &[ty], 0, &mut numbers);
        holds(Op::Select, ty, &[Ty::BOOL, ty, ty], 0, &mut numbers);
    }
    for op in [Op::UnsignedMul24, Op::SignedMul24] {
        holds(op, Ty::U32, &[Ty::U32, Ty::U32], 0, &mut numbers);
    }
    for op in [Op::UnsignedField, Op::SignedField] {
        holds(op, Ty::U32, &[Ty::U32; 3], 6, &mut numbers);
    }
    for known in [0, 1] {
        holds(Op::SelectBits, Ty::U32, &[Ty::U32; 3], known, &mut numbers);
    }
    for k in [0, 1] {
        holds(Op::Half(k), SHORT, &[Ty::U32], 0, &mut numbers);
    }
    holds(Op::PackHalves, Ty::U32, &[SHORT, SHORT], 0, &mut numbers);
}

#[test]
fn an_operation_without_a_rule_reads_all() {
    let mut b = Build::new([1; 3]);
    let x = b.input(Input::GroupIndex, Ty::U32);
    let least = b.make(Op::UnsignedMin, Ty::U32, &[x, x]);
    // A count that is not known.
    let field = b.make(Op::UnsignedField, Ty::U32, &[x, x, x]);
    let p = b.finish();
    assert!([least, field].iter().all(|&v| operands(&p, p.def(v), 1).is_none()));
}
