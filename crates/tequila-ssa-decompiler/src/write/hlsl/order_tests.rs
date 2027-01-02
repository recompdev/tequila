use super::order;
use crate::build::{Build, bytes, entry, whole};
use crate::clean::*;

fn lines(b: Build) -> Vec<Stmt> {
    let mut p = b.finish();
    order(&mut p);
    p.bodies[0].clone()
}

fn at(lines: &[Stmt], v: Value) -> usize {
    lines.iter().position(|s| matches!(*s, Stmt::Let(w) | Stmt::Do(w) if w == v)).expect("the line stays")
}

/// A buffer read, one written, and a thread number.
fn start() -> (Build, ResourceId, ResourceId, Value) {
    let mut b = Build::new([8, 8, 1]);
    let read = b.resource(Class::Read, Shape::Bytes, entry(0));
    let write = b.resource(Class::Write, Shape::Bytes, entry(1));
    let thread = b.input(Input::DispatchThread(0), Ty::U32);
    (b, read, write, thread)
}

#[test]
fn a_value_stands_before_the_statement_that_asks_for_it() {
    let (mut b, read, write, thread) = start();
    let second = b.load(whole(read), bytes(thread, 16), Ty::U32);
    let first = b.load(whole(read), bytes(thread, 0), Ty::U32);
    b.store(whole(write), bytes(thread, 0), first);
    b.store(whole(write), bytes(thread, 32), second);
    let after = lines(b);
    assert!(at(&after, first) < at(&after, second));
    assert!(matches!(after[1], Stmt::Do(_)), "the first store comes before the second read");
}

/// The compiler puts the operand made later first, so `a + b` was `b + a`.
#[test]
fn a_sum_tells_the_order_of_its_reads() {
    let (mut b, read, write, thread) = start();
    let x = b.load(whole(read), bytes(thread, 0), Ty::F32);
    let y = b.load(whole(read), bytes(thread, 64), Ty::F32);
    let sum = b.make(Op::FloatAdd, Ty::F32, &[x, y]);
    b.store(whole(write), bytes(thread, 0), sum);
    let after = lines(b);
    assert!(at(&after, y) < at(&after, x));
}

/// It leaves a sum of halves as it was written.
#[test]
fn a_sum_of_halves_keeps_its_order() {
    let half = Ty::one(Scalar::F16);
    let (mut b, read, write, thread) = start();
    let y = b.load(whole(read), bytes(thread, 64), half);
    let x = b.load(whole(read), bytes(thread, 0), half);
    let sum = b.make(Op::FloatAdd, half, &[x, y]);
    b.store(whole(write), bytes(thread, 0), sum);
    let after = lines(b);
    assert!(at(&after, x) < at(&after, y));
}

#[test]
fn a_read_stays_before_a_write_it_could_see() {
    let (mut b, _, write, thread) = start();
    let zero = b.u32(0);
    let old = b.load(whole(write), bytes(thread, 0), Ty::U32);
    b.store(whole(write), bytes(thread, 0), zero);
    b.effect(Op::GroupBarrier { meets: true });
    b.store(whole(write), bytes(thread, 32), old);
    let after = lines(b);
    assert_eq!(at(&after, old), 0);
}

#[test]
fn a_join_is_read_before_its_next_value() {
    let (mut b, _, write, thread) = start();
    let j = b.join(thread);
    let old = b.read(j);
    let zero = b.u32(0);
    b.line(Stmt::Set(j, zero));
    b.store(whole(write), bytes(thread, 0), old);
    let after = lines(b);
    let next = after.iter().position(|s| *s == Stmt::Set(j, zero)).unwrap();
    assert!(at(&after, old) < next);
}

#[test]
fn nothing_goes_behind_a_branch() {
    let (mut b, read, write, thread) = start();
    let one = b.u32(1);
    let x = b.load(whole(read), bytes(thread, 0), Ty::U32);
    let few = b.less(thread, one);
    b.choose(few, |b| b.line(Stmt::Return), |_| {});
    b.store(whole(write), bytes(thread, 0), x);
    let after = lines(b);
    let branch = after.iter().position(|s| matches!(s, Stmt::If { .. })).unwrap();
    assert!(at(&after, x) < branch);
}

/// One store of two words, as one statement of a source.
#[test]
fn parts_of_one_store_stay_together() {
    let (mut b, read, write, thread) = start();
    let x = b.load(whole(read), bytes(thread, 0), Ty::U32);
    b.store(whole(write), bytes(thread, 0), x);
    let y = b.load(whole(read), bytes(thread, 64), Ty::U32);
    b.store(whole(write), bytes(thread, 4), y);
    for d in &mut b.p.values {
        if matches!(d.op, Op::Access(a) if b.p.accesses[a.0 as usize].writes()) {
            d.place = 7;
        }
    }
    let after = lines(b);
    assert!(after[..2].iter().all(|s| matches!(s, Stmt::Let(_))));
    assert!(after[2..].iter().all(|s| matches!(s, Stmt::Do(_))));
}

/// A difference and a constant buffer say nothing: the code's order stays.
#[test]
fn what_the_compiler_does_not_sort_is_no_evidence() {
    let (mut b, read, write, thread) = start();
    let y = b.load(whole(read), bytes(thread, 64), Ty::F32);
    let x = b.load(whole(read), bytes(thread, 0), Ty::F32);
    let minus = b.make(Op::FloatNeg, Ty::F32, &[y]);
    let difference = b.make(Op::FloatAdd, Ty::F32, &[x, minus]);
    b.store(whole(write), bytes(thread, 0), difference);
    let after = lines(b);
    assert!(at(&after, y) < at(&after, x));

    let (mut b, read, write, thread) = start();
    let constants = b.resource(Class::Constants, Shape::Bytes, entry(2));
    let y = b.load(whole(read), bytes(thread, 64), Ty::F32);
    let k = b.load(whole(constants), bytes(None, 0), Ty::F32);
    let product = b.make(Op::FloatMul, Ty::F32, &[y, k]);
    b.store(whole(write), bytes(thread, 0), product);
    let after = lines(b);
    assert!(at(&after, y) < at(&after, k));
}

/// The arrays of group memory are laid out against the order of their first
/// use: of stores side by side the one of the last array was the first.
#[test]
fn stores_to_two_arrays_begin_with_the_last() {
    let mut b = Build::new([64, 1, 1]);
    b.p.group_bytes = 512;
    let thread = b.input(Input::GroupIndex, Ty::U32);
    let two = b.u32(2);
    let at_byte = b.make(Op::ShiftLeft, Ty::U32, &[thread, two]);
    b.store(None, bytes(at_byte, 0), two);
    b.store(None, bytes(at_byte, 256), thread);
    let mut p = b.finish();
    // One line of the console stored both.
    p.values.iter_mut().for_each(|d| d.place = 7);
    order(&mut p);
    let fixed = |s: &Stmt| match *s {
        Stmt::Do(v) => match p.def(v).op {
            Op::Access(a) => match p.access(a).at {
                Address::Bytes(at) => Some(at.fixed),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    };
    assert_eq!(p.bodies[0].iter().filter_map(fixed).collect::<Vec<_>>(), [256, 0]);
}
