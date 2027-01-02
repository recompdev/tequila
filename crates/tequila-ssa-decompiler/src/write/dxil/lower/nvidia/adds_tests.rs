//! Negated additions to group memory against their loops.

use super::super::super::turns;
use super::*;
use crate::build::{Build, bytes, entry, whole};
use crate::clean::*;
use crate::pass::{Pass, once};
use crate::run::{Memory, run as execute};
use crate::write::dxil::{Faults, tests::OPTIONS};

const CARD: Options = Options { faults: Faults::NVIDIA, ..OPTIONS };

#[derive(Debug, Clone, Copy, PartialEq)]
enum Way {
    FromZero,
    TimesMinusOne,
    NotPlusOne,
    Sub,
    /// These the driver takes.
    FromSeven,
    Plain,
    SubConstant,
}
use Way::*;

/// 64 threads that take their number, and more, from one of three words, and
/// keep what was there where `kept` says so.
fn program(way: Way, kept: bool) -> Clean {
    let mut b = Build::new([64, 1, 1]);
    b.p.group_bytes = 16;
    let out = b.resource(Class::Write, Shape::Bytes, entry(0));
    let n = b.input(Input::GroupIndex, Ty::U32);
    let [zero, one, three, four, seven, minus] = [0, 1, 3, 4, 7, u32::MAX].map(|k| b.u32(k));
    for word in 0..3 {
        b.store(None, bytes(None, 4 * word), seven);
    }
    b.effect(Op::GroupBarrier { meets: true });
    let place = b.make(Op::UnsignedRem, Ty::U32, &[n, three]);
    let place = b.make(Op::IntMul, Ty::U32, &[place, four]);
    let x = b.make(Op::IntAdd, Ty::U32, &[n, three]);
    let (op, data) = match way {
        FromZero => (Atomic::Add, b.make(Op::IntSub, Ty::U32, &[zero, x])),
        TimesMinusOne => (Atomic::Add, b.make(Op::IntMul, Ty::U32, &[x, minus])),
        NotPlusOne => {
            let not = b.make(Op::Not, Ty::U32, &[x]);
            (Atomic::Add, b.make(Op::IntAdd, Ty::U32, &[not, one]))
        }
        Sub => (Atomic::Sub, x),
        FromSeven => (Atomic::Add, b.make(Op::IntSub, Ty::U32, &[seven, x])),
        Plain => (Atomic::Add, x),
        SubConstant => (Atomic::Sub, three),
    };
    if kept {
        let old = b.atomic(None, bytes(place, 0), op, data, None);
        let at = b.make(Op::IntMul, Ty::U32, &[n, four]);
        b.store(whole(out), bytes(at, 0), old);
    } else {
        let v = b.access(None, bytes(place, 0), What::Atomic { op, data, against: None }, Ty::U32);
        b.line(Stmt::Do(v));
    }
    b.effect(Op::GroupBarrier { meets: true });
    for word in 0..3 {
        let sum = b.load(None, bytes(None, 4 * word), Ty::U32);
        b.store(whole(out), bytes(None, 4 * (64 + word)), sum);
    }
    b.finish()
}

fn left(p: &Clean) -> Vec<u32> {
    let mut memory = Memory { buffers: vec![vec![0; 67]], group_is_held: true, ..Memory::default() };
    execute(p, [1; 3], &mut memory).unwrap();
    memory.buffers.swap_remove(0)
}

/// Whether an addition is left that the driver refuses.
fn refused(p: &Clean) -> bool {
    p.accesses.iter().enumerate().any(|(n, a)| {
        let used = p.bodies.iter().flatten().any(|s| matches!(*s, Stmt::Let(v) | Stmt::Do(v) if p.def(v).op == Op::Access(AccessId(n as u32))));
        used && matches!(a.what, What::Atomic { op: Atomic::Add, data, .. } if is_negated(p, data))
            || used && matches!(a.what, What::Atomic { op: Atomic::Sub, .. })
    })
}

#[test]
fn a_negated_addition_is_a_loop_that_leaves_the_same() {
    for way in [FromZero, TimesMinusOne, NotPlusOne, Sub] {
        for kept in [true, false] {
            let before = program(way, kept);
            assert!(refused(&before));
            let mut after = before.clone();
            let passes = [Pass::new("adds", run), Pass::new("turns", |p, _| turns::run(p, &[]))];
            once(&mut after, &CARD, &passes).unwrap();
            check::check(&after).unwrap();
            assert!(!refused(&after), "{way:?}");
            turns::ended(&after).unwrap();
            assert_eq!(left(&after), left(&before), "{way:?}, the old number kept: {kept}");
        }
    }
}

#[test]
fn what_the_driver_takes_stays() {
    for way in [FromSeven, Plain, SubConstant] {
        assert!(!run(&mut program(way, true), &CARD), "{way:?}");
    }
    assert!(!run(&mut program(FromZero, true), &OPTIONS));
}
