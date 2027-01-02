use super::*;
use crate::build::{Build, bytes, entry, whole};
use crate::clean::{Input, Ty, check};
use crate::run::{Memory, run};

/// What stands in the arms beside the piece.
#[derive(Clone, Copy, PartialEq, Debug)]
enum With {
    Nothing,
    /// The first arm asks once more in front of the piece.
    Question,
    /// All lanes go one way.
    OneWay,
    /// The second arm waits for the memory of others.
    Barrier,
    /// The second arm writes what the piece reads.
    Store,
    /// The buffer is another one of a table in each arm.
    Table,
    /// The first arm needs what it read for something else.
    Other,
    /// Lanes leave in the middle of the piece.
    Leaves,
    /// The piece reads in turns too.
    Turns,
    /// The first arm makes twice what the second makes once.
    Again,
    /// The piece asks the other lanes.
    Asks,
}

/// Each of 64 lanes comes to a piece by `if (a) { if (b) piece } else piece`.
/// The piece reads, asks a question of its own, reads again behind it, and
/// leaves two values.
fn program(with: With) -> Clean {
    let mut b = Build::new([64, 1, 1]);
    let class = if with == With::Store { Class::Write } else { Class::Read };
    let out = b.resource(Class::Write, crate::clean::Shape::Bytes, entry(0));
    let list = b.resource(class, crate::clean::Shape::Bytes, crate::clean::Bound::Table { slot: 1, dword: 8, count: Some(2) });
    let lane = b.input(Input::GroupIndex, Ty::U32);
    let group = b.input(Input::GroupId(0), Ty::U32);
    let [zero, one, two, three, twenty, forty] = [0, 1, 2, 3, 20, 40].map(|k| b.u32(k));
    let (left, right) = (b.join(zero), b.join(three));
    let way = b.less(if with == With::OneWay { group } else { lane }, twenty);
    let piece = |b: &mut Build, first: bool| {
        // The same sum, of other lines.
        let step = if first { two } else { three };
        let at = b.make(Op::IntAdd, Ty::U32, &[lane, step]);
        let at = b.make(Op::ShiftLeft, Ty::U32, &[at, two]);
        let index = (with == With::Table).then_some(if first { zero } else { one });
        let on = crate::clean::Binding { index, ..whole(list) };
        let x = b.load(on, bytes(at, 0), Ty::U32);
        let odd = b.make(Op::And, Ty::U32, &[x, one]);
        let odd = b.less(zero, odd);
        let more = b.join(one);
        b.choose(
            odd,
            |b| {
                let mut twice = b.make(Op::IntMul, Ty::U32, &[lane, step]);
                if with == With::Again {
                    let other = if first { b.make(Op::IntMul, Ty::U32, &[lane, step]) } else { twice };
                    twice = b.make(Op::IntAdd, Ty::U32, &[twice, other]);
                }
                let twice = b.make(Op::ShiftLeft, Ty::U32, &[twice, two]);
                let y = b.load(on, bytes(twice, 4), Ty::U32);
                let y = b.make(Op::IntAdd, Ty::U32, &[y, x]);
                b.line(Stmt::Set(more, y));
            },
            |b| {
                if with == With::Leaves {
                    b.line(Stmt::Return);
                }
            },
        );
        let mut y = b.read(more);
        if with == With::Turns {
            let (k, all) = (b.join(zero), b.join(y));
            b.turns(|b, name| {
                let n = b.read(k);
                let go = b.less(n, step);
                b.choose(go, |_| {}, |b| b.line(Stmt::Break(name)));
                let at = b.make(Op::IntAdd, Ty::U32, &[n, lane]);
                let at = b.make(Op::ShiftLeft, Ty::U32, &[at, two]);
                let z = b.load(on, bytes(at, 8), Ty::U32);
                let held = b.read(all);
                let held = b.make(Op::IntAdd, Ty::U32, &[held, z]);
                b.line(Stmt::Set(all, held));
                let next = b.make(Op::IntAdd, Ty::U32, &[n, one]);
                b.line(Stmt::Set(k, next));
            });
            y = b.read(all);
        }
        if with == With::Asks {
            let any = b.make(Op::AnyLane, Ty::BOOL, &[odd]);
            y = b.make(Op::Select, Ty::U32, &[any, y, x]);
        }
        let sum = b.make(Op::IntMul, Ty::U32, &[y, x]);
        b.line(Stmt::Set(left, sum));
        b.line(Stmt::Set(right, y));
        if with == With::Other && first {
            b.store(whole(out), bytes(None, 1024), x);
        }
    };
    b.choose(
        way,
        |b| {
            if with == With::Question {
                let k = b.less(three, lane);
                b.choose(k, |b| piece(b, true), |b| b.line(Stmt::Set(left, forty)));
            } else {
                piece(b, true);
            }
        },
        |b| {
            match with {
                With::Barrier => b.effect(Op::DeviceBarrier),
                With::Store => b.store(whole(list), bytes(None, 4), one),
                _ => {}
            }
            piece(b, false);
        },
    );
    let to = b.make(Op::ShiftLeft, Ty::U32, &[lane, three]);
    for (n, j) in [left, right].into_iter().enumerate() {
        let v = b.read(j);
        b.store(whole(out), bytes(to, 4 * n as u32), v);
    }
    let mut p = b.finish();
    uniform(&mut p);
    p
}

fn leaves(p: &Clean) -> Memory {
    let words = |n: u32| (0..n).map(|k| k.wrapping_mul(0x9E37_79B9) >> 7).collect();
    let mut memory = Memory { buffers: vec![vec![0; 512], words(512)], ..Memory::default() };
    run(p, [2, 1, 1], &mut memory).unwrap();
    memory
}

#[test]
fn a_piece_that_two_ways_end_with_is_written_once() {
    for (with, reads) in [
        (With::Nothing, [4, 2]),
        (With::Question, [4, 2]),
        (With::OneWay, [4, 4]),
        (With::Barrier, [4, 4]),
        (With::Store, [4, 4]),
        (With::Table, [4, 4]),
        // Only the read behind the question goes.
        (With::Other, [4, 3]),
        (With::Leaves, [4, 4]),
        (With::Turns, [6, 3]),
        (With::Again, [4, 2]),
        (With::Asks, [4, 4]),
    ] {
        let plain = program(with);
        let mut p = plain.clone();
        check::check(&p).unwrap();
        assert_eq!(twins(&mut p), reads[0] != reads[1], "{with:?}");
        check::check(&p).unwrap();
        assert_eq!([&plain, &p].map(|p| forms(p, p.main).len()), reads, "{with:?}");
        if with != With::Table {
            assert_eq!(leaves(&plain), leaves(&p), "{with:?}");
        }
    }
}

/// Five reads, each by a number of its own arm: the tables of the pass have
/// another order each time, the joins they need may not.
#[test]
fn a_program_comes_out_the_same_each_time() {
    let mut b = Build::new([64, 1, 1]);
    let out = b.resource(Class::Write, crate::clean::Shape::Bytes, entry(0));
    let list = b.resource(Class::Read, crate::clean::Shape::Bytes, entry(1));
    let lane = b.input(Input::GroupIndex, Ty::U32);
    let [zero, two, twenty] = [0, 2, 20].map(|k| b.u32(k));
    let all = b.join(zero);
    let way = b.less(lane, twenty);
    let arm = |b: &mut Build, from: u32| {
        let mut sum = zero;
        for k in from..from + 5 {
            let k = b.u32(k);
            let at = b.make(Op::Xor, Ty::U32, &[lane, k]);
            let at = b.make(Op::ShiftLeft, Ty::U32, &[at, two]);
            let x = b.load(whole(list), bytes(at, 0), Ty::U32);
            sum = b.make(Op::IntAdd, Ty::U32, &[sum, x]);
        }
        b.line(Stmt::Set(all, sum));
    };
    b.choose(way, |b| arm(b, 8), |b| arm(b, 16));
    let sum = b.read(all);
    let to = b.make(Op::ShiftLeft, Ty::U32, &[lane, two]);
    b.store(whole(out), bytes(to, 0), sum);
    let mut p = b.finish();
    uniform(&mut p);
    let [first, second] = [(); 2].map(|()| {
        let mut p = p.clone();
        assert!(twins(&mut p));
        p
    });
    assert_eq!(forms(&first, first.main).len(), 5);
    assert_eq!(first, second);
}

#[test]
fn a_store_that_both_ways_end_with_goes_with_the_piece() {
    let mut b = Build::new([64, 1, 1]);
    let out = b.resource(Class::Write, crate::clean::Shape::Bytes, entry(0));
    let list = b.resource(Class::Read, crate::clean::Shape::Bytes, entry(1));
    let lane = b.input(Input::GroupIndex, Ty::U32);
    let [two, five, twenty] = [2, 5, 20].map(|k| b.u32(k));
    let way = b.less(lane, twenty);
    let arm = |b: &mut Build, k: Value| {
        let at = b.make(Op::Xor, Ty::U32, &[lane, k]);
        let at = b.make(Op::ShiftLeft, Ty::U32, &[at, two]);
        let x = b.load(whole(list), bytes(at, 0), Ty::U32);
        let to = b.make(Op::ShiftLeft, Ty::U32, &[lane, two]);
        b.store(whole(out), bytes(to, 0), x);
    };
    b.choose(way, |b| arm(b, five), |b| arm(b, two));
    let mut p = b.finish();
    uniform(&mut p);
    let before = leaves(&p);
    assert!(twins(&mut p));
    check::check(&p).unwrap();
    assert_eq!((forms(&p, p.main).len(), Does::of(&p, p.main).acts.len()), (1, 1));
    assert_eq!(leaves(&p), before);
}
