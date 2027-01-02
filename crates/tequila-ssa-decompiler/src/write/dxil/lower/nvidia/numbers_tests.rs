//! Questions about floats that may be no number, on a compiler that takes each
//! for one.

use super::*;
use crate::build::{Build, bytes, entry, whole};
use crate::clean::*;
use crate::edit::each_line;
use crate::run::{Memory, run as execute};
use crate::write::dxil::{Faults, tests::OPTIONS};

const CARD: Options = Options { faults: Faults::NVIDIA, ..OPTIONS };

/// Of each kind of number one or more, as a float and as a half.
const FLOATS: [u32; 14] = [
    0, 1 << 31, 0x3F80_0000, 0xBF80_0000, 0x7F7F_FFFF, 0x0080_0000, 0x7F80_0000, 0xFF80_0000, 0x7F80_0001, 0x7FC0_0000, 0xFFC0_0000,
    0xFFFF_FFFF, 0x7FFF_FFFF, 0x4000_0000,
];
const HALVES: [u32; 14] =
    [0, 0x8000, 0x3C00, 0xBC00, 0x7BFF, 0x0400, 0x7C00, 0xFC00, 0x7C01, 0x7E00, 0xFE00, 0xFFFF, 0x7FFF, 0x03FF];

const COMPARES: [Compare; 6] =
    [Compare::FloatLt, Compare::FloatLe, Compare::FloatEq, Compare::FloatNe, Compare::FloatLtGt, Compare::FloatOrdered];
const CLASSES: [Op; 4] = [Op::IS_NAN, Op::IS_FINITE, Op::IS_INFINITE, Op::IS_NORMAL];

const COUNT: u32 = FLOATS.len() as u32;

/// Asks every question of every pair out of memory the program writes too.
fn program(of: Scalar) -> Clean {
    let mut b = Build::new([COUNT, COUNT, 1]);
    let list = b.resource(Class::Write, Shape::Bytes, entry(0));
    let out = b.resource(Class::Write, Shape::Bytes, entry(1));
    let n = b.input(Input::GroupIndex, Ty::U32);
    let [zero, one, four, line] = [0, 1, 4, 4 * 32].map(|k| b.u32(k));
    let to = b.make(Op::IntMul, Ty::U32, &[n, line]);
    let [x, y] = [0, 1].map(|c| {
        let n = b.input(Input::ThreadInGroup(c), Ty::U32);
        let at = b.make(Op::IntMul, Ty::U32, &[n, four]);
        b.load(whole(list), bytes(at, 0), Ty::one(of))
    });
    let mut place = 0;
    let mut keep = |b: &mut Build, v| {
        let v = b.make(Op::Select, Ty::U32, &[v, one, zero]);
        b.store(whole(out), bytes(to, 4 * place), v);
        place += 1;
    };
    for how in COMPARES {
        for pair in [[x, y], [x, x]] {
            let v = b.make(Op::Compare(how), Ty::BOOL, &pair);
            keep(&mut b, v);
        }
    }
    // Two at once, one of them known to be a number.
    let known = b.constant(of, if of == Scalar::F16 { 0x3C00 } else { 0x3F80_0000 });
    let [left, right] = [[x, y], [y, known]].map(|pair| b.make(Op::Vector, Ty::of(of, 2), &pair));
    let both = b.make(Op::Compare(Compare::FloatLe), Ty::of(Scalar::Bool, 2), &[left, right]);
    for k in 0..2 {
        let v = b.make(Op::Part(k), Ty::BOOL, &[both]);
        keep(&mut b, v);
    }
    for class in CLASSES {
        let v = b.make(class, Ty::BOOL, &[x]);
        keep(&mut b, v);
    }
    b.finish()
}

fn answers(p: &Clean, of: Scalar) -> Vec<u32> {
    let list = if of == Scalar::F16 { HALVES } else { FLOATS };
    let mut memory = Memory { buffers: vec![list.to_vec(), vec![0; (COUNT * COUNT * 32) as usize]], ..Memory::default() };
    execute(p, [1; 3], &mut memory).unwrap();
    memory.buffers.swap_remove(1)
}

/// The program as such a compiler has it: a compare is the opposite of the
/// opposite one, all are ordered, and nothing is no number.
fn blind(p: &Clean) -> Clean {
    let mut p = p.clone();
    each_line(&mut p, |e, line| {
        let &mut Stmt::Let(v) = line else { return false };
        let d = *e.p.def(v);
        let [a, b, ..] = d.args;
        let opposite = match d.op {
            Op::Compare(Compare::FloatLt) => (Compare::FloatLe, [b, a]),
            Op::Compare(Compare::FloatLe) => (Compare::FloatLt, [b, a]),
            Op::Compare(Compare::FloatLtGt) => (Compare::FloatEq, [a, b]),
            Op::Compare(Compare::FloatNe) => (Compare::FloatEq, [a, b]),
            Op::Compare(Compare::FloatOrdered) => (Compare::IntNe, [a, a]),
            Op::IS_NAN => {
                e.p.values[v.0 as usize] = Def { op: Op::Constant(0), args: [Value::NONE; 4], ..d };
                e.drop_line();
                return true;
            }
            _ => return false,
        };
        let args = if opposite.0 == Compare::IntNe {
            let ty = Ty::of(if e.p.ty(a).scalar == Scalar::F16 { Scalar::U16 } else { Scalar::U32 }, e.p.ty(a).width);
            [e.make(Op::Bits, ty, &[a], v); 2]
        } else {
            opposite.1
        };
        let other = e.make(Op::Compare(opposite.0), d.ty, &args, v);
        e.p.values[v.0 as usize] = e.def(Op::BoolNot, d.ty, &[other], v);
        true
    });
    p
}

#[test]
fn a_question_about_a_float_survives_a_compiler_without_nans() {
    for of in [Scalar::F32, Scalar::F16] {
        let before = program(of);
        let wanted = answers(&before, of);
        assert_ne!(answers(&blind(&before), of), wanted);
        let mut after = before.clone();
        assert!(run(&mut after, &CARD));
        check::check(&after).unwrap();
        assert_eq!(answers(&after, of), wanted, "{of:?}");
        assert_eq!(answers(&blind(&after), of), wanted, "{of:?} on the blind compiler");
    }
}

#[test]
fn a_compare_of_numbers_gets_nothing() {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, entry(0));
    let [x, y] = [0, 1].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::F32));
    let less = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[x, y]);
    let v = b.make(Op::Select, Ty::F32, &[less, x, y]);
    b.store(whole(out), bytes(None, 0), v);
    assert!(!run(&mut b.finish(), &CARD));
    assert!(!run(&mut program(Scalar::F32), &OPTIONS));
}
