use super::*;
use crate::build::{Build, bytes, entry, whole};
use crate::clean::{Address, Binding, Bound, Compare, Input, Sampling, Shape, Stage, check};
use crate::run::{Memory, run};

/// What stands in the arms beside the two reads.
#[derive(Clone, Copy, PartialEq, Debug)]
enum With {
    Nothing,
    /// All lanes go one way.
    OneWay,
    /// The second arm waits for the memory of others in front of its reads.
    Barrier,
    /// The first arm waits behind its reads.
    BarrierBehind,
    /// The list can be written.
    Writable,
    /// The second arm writes to it, behind its reads.
    Store,
    /// The first arm reads behind a question of its own.
    Question,
    /// So does the second, behind the same lines, and both arms of it.
    BothOfTheSecond,
    /// Some lanes of the second arm leave in front of its reads.
    Leaves,
    /// A loop with an end of its own stands in front of them.
    Turns,
    /// The second reads at another place first.
    Elsewhere,
    /// The buffer is another one of a table in each arm.
    Table,
    /// The arm fills the join that its address is.
    Filled,
}

/// Each of 64 lanes reads by a list, and then by what it found there.
fn program(with: With) -> Clean {
    let mut b = Build::new([64, 1, 1]);
    let class = if matches!(with, With::Writable | With::Store) { Class::Write } else { Class::Read };
    let out = b.resource(Class::Write, Shape::Bytes, entry(0));
    let list = b.resource(class, Shape::Bytes, Bound::Table { slot: 1, dword: 8, count: Some(2) });
    let lane = b.input(Input::GroupIndex, Ty::U32);
    let group = b.input(Input::GroupId(0), Ty::U32);
    let [zero, one, two, seven, twenty] = [0, 1, 2, 7, 20].map(|k| b.u32(k));
    let (left, place) = (b.join(zero), b.join(lane));
    let way = b.less(if with == With::OneWay { group } else { lane }, twenty);
    let reads = |b: &mut Build, first: bool| {
        if with == With::Filled {
            b.line(Stmt::Set(place, if first { lane } else { one }));
        }
        let from = b.read(place);
        // Operands that change places are the same sum.
        let at = b.make(Op::IntAdd, Ty::U32, &if first { [from, two] } else { [two, from] });
        let at = if with == With::Elsewhere && !first { b.make(Op::IntAdd, Ty::U32, &[at, one]) } else { at };
        let at = b.make(Op::ShiftLeft, Ty::U32, &[at, two]);
        let index = (with == With::Table).then_some(if first { zero } else { one });
        let on = Binding { index, ..whole(list) };
        let x = b.load(on, bytes(at, 0), Ty::U32);
        let x = b.make(Op::And, Ty::U32, &[x, seven]);
        let next = b.make(Op::ShiftLeft, Ty::U32, &[x, two]);
        let y = b.load(on, bytes(next, 4), Ty::U32);
        let sum = b.make(if first { Op::IntMul } else { Op::Xor }, Ty::U32, &[y, x]);
        b.line(Stmt::Set(left, sum));
    };
    b.choose(
        way,
        |b| {
            if with == With::Question {
                let k = b.less(two, lane);
                b.choose(k, |b| reads(b, true), |_| {});
            } else {
                reads(b, true);
            }
            if with == With::BarrierBehind {
                b.effect(Op::DeviceBarrier);
            }
        },
        |b| {
            let some = b.less(lane, twenty);
            match with {
                With::Barrier => b.effect(Op::DeviceBarrier),
                With::Leaves => b.choose(some, |b| b.line(Stmt::Return), |_| {}),
                With::Turns => b.turns(|b, name| b.line(Stmt::Break(name))),
                With::BothOfTheSecond => return b.choose(some, |b| reads(b, false), |b| reads(b, true)),
                _ => {}
            }
            reads(b, false);
            if with == With::Store {
                b.store(whole(list), bytes(None, 1024), one);
            }
        },
    );
    let to = b.make(Op::ShiftLeft, Ty::U32, &[lane, two]);
    let v = b.read(left);
    b.store(whole(out), bytes(to, 0), v);
    let mut p = b.finish();
    uniform(&mut p);
    p
}

/// Reads anywhere in a body, and right in it.
fn reads(p: &Clean) -> (usize, usize) {
    let mut n = 0;
    each_line(p, p.main, &mut |s| n += usize::from(matches!(s, Stmt::Let(v) if worth(p, v))));
    (n, p.body(p.main).iter().filter(|&&s| matches!(s, Stmt::Let(v) if worth(p, v))).count())
}

#[test]
fn what_both_arms_read_is_read_once_in_front() {
    for (with, before, after) in [
        (With::Nothing, 4, (2, 2)),
        (With::OneWay, 4, (4, 0)),
        (With::Barrier, 4, (4, 0)),
        (With::BarrierBehind, 4, (2, 2)),
        (With::Writable, 4, (2, 2)),
        (With::Store, 4, (4, 0)),
        (With::Question, 4, (4, 0)),
        (With::BothOfTheSecond, 6, (2, 2)),
        (With::Leaves, 4, (4, 0)),
        (With::Turns, 4, (2, 2)),
        (With::Elsewhere, 4, (4, 0)),
        (With::Table, 4, (4, 0)),
        (With::Filled, 4, (4, 0)),
    ] {
        let plain = program(with);
        let mut p = plain.clone();
        check::check(&p).unwrap();
        assert_eq!(arms(&mut p), before != after.0, "{with:?}");
        check::check(&p).unwrap();
        assert_eq!((reads(&plain).0, reads(&p)), (before, after), "{with:?}");
        assert!(!arms(&mut p), "{with:?}");
        // The run knows no tables.
        if with == With::Table {
            continue;
        }
        let [x, y] = [&plain, &p].map(|p| {
            let words = |n: u32| (0..n).map(|k| k.wrapping_mul(0x9E37_79B9) >> 7).collect();
            let mut memory = Memory { buffers: vec![vec![0; 512], words(512)], ..Memory::default() };
            run(p, [2, 1, 1], &mut memory).unwrap();
            memory
        });
        assert_eq!(x, y, "{with:?}");
    }
}

/// One that looks at its quad has other neighbours in front; one at a level of
/// its own does not mind.
#[test]
fn a_sample_by_the_quad_stays_in_its_arm() {
    for (level, moves) in [(Level::Zero, true), (Level::Implicit, false)] {
        let mut b = Build::new([1; 3]);
        b.p.stage = Stage::Pixel { early_depth: false };
        let picture = b.resource(Class::Read, Shape::Texture2D { array: false, samples: false }, entry(0));
        let sampler = whole(b.resource(Class::Sampler, Shape::Sampler { compares: false }, entry(1)));
        let (x, half) = (b.input(Input::Position(0), Ty::F32), b.f32(0.5));
        let zero = b.f32(0.0);
        let (color, way) = (b.join(zero), b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[x, half]));
        let arm = |b: &mut Build| {
            let how = Sampling { sampler, level, against: None, offset: [None; 3], least: None };
            let at = Address::Texel([Some(x), Some(half), None, None]);
            let v = b.access(Some(whole(picture)), at, What::Sample { mask: 1, how }, Ty::F32);
            b.line(Stmt::Let(v));
            b.line(Stmt::Set(color, v));
        };
        b.choose(way, arm, arm);
        let mut p = b.finish();
        uniform(&mut p);
        assert_eq!((arms(&mut p), reads(&p)), (moves, if moves { (1, 1) } else { (2, 0) }));
    }
}
