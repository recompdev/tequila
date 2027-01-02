use super::*;
use crate::build::{Build, bytes, entry, whole};
use crate::clean::{Bound, Compare, Input, Shape, Ty, check};
use crate::run::{Memory, run};

/// What stands in and between two questions.
#[derive(Clone, Copy, PartialEq, Debug)]
enum With {
    Nothing,
    /// The second is made anew, of the same.
    Anew,
    /// The second is the first turned round.
    Turned,
    /// The second is about another number.
    Another,
    /// A join both arms fill gets its default between them.
    Default,
    /// The line between needs the first, and the second does not need it.
    Behind,
    /// And the second needs it.
    Needed,
    /// The first arm writes what is read between them.
    Written,
    /// A store stands between them.
    Store,
    /// Lanes leave the first arm, or the second.
    Leaves,
    LeavesTheSecond,
    /// The same, with a line that has to go behind.
    LeavesBehind,
    /// Three of them.
    Third,
    /// Another question stands between them, and the second reads again what the
    /// first has read.
    Past,
    /// The second reads something else.
    PastToOthers,
    /// The one between needs the first, and the second needs it.
    PastNeeded,
    /// It writes.
    PastStore,
}

fn program(with: With) -> Clean {
    let mut b = Build::new([64, 1, 1]);
    let out = b.resource(Class::Write, Shape::Bytes, entry(0));
    let list = b.resource(Class::Read, Shape::Bytes, Bound::Table { slot: 1, dword: 8, count: Some(2) });
    let lane = b.input(Input::GroupIndex, Ty::U32);
    let [zero, one, two, seven, twenty] = [0, 1, 2, 7, 20].map(|k| b.u32(k));
    let word = b.make(Op::ShiftLeft, Ty::U32, &[lane, two]);
    let [first, second, third] = [zero, one, two].map(|v| b.join(v));
    let few = b.less(lane, twenty);
    let more = b.make(Op::IntAdd, Ty::U32, &[word, seven]);
    b.choose(
        few,
        |b| {
            let x = b.load(whole(list), bytes(word, 0), Ty::U32);
            b.line(Stmt::Set(first, x));
            if with == With::Leaves {
                b.line(Stmt::Return);
            }
            if with == With::Written {
                b.store(whole(out), bytes(word, 1024), x);
            }
        },
        |b| b.line(Stmt::Set(first, more)),
    );
    if with == With::Default {
        b.line(Stmt::Set(second, seven));
    }
    let between = match with {
        With::Behind | With::Needed | With::LeavesBehind => {
            let x = b.read(first);
            b.make(Op::IntAdd, Ty::U32, &[x, seven])
        }
        With::Written => b.load(whole(out), bytes(word, 1024), Ty::U32),
        _ => b.make(Op::IntMul, Ty::U32, &[more, seven]),
    };
    if with == With::Store {
        b.store(whole(out), bytes(word, 512), between);
    }
    if matches!(with, With::Past | With::PastToOthers | With::PastNeeded | With::PastStore) {
        let odd = b.less(seven, lane);
        b.choose(
            odd,
            |b| {
                let x = if with == With::PastNeeded { b.read(first) } else { b.load(whole(list), bytes(word, 8), Ty::U32) };
                b.line(Stmt::Set(third, x));
                if with == With::PastStore {
                    b.store(whole(out), bytes(word, 1280), x);
                }
            },
            |_| {},
        );
    }
    let when = match with {
        With::Anew => b.less(lane, twenty),
        With::Another => b.less(lane, seven),
        With::Turned => b.make(Op::BoolNot, Ty::BOOL, &[few]),
        _ => few,
    };
    let reads = |b: &mut Build| {
        let again = matches!(with, With::Past | With::PastNeeded | With::PastStore);
        let x = b.load(whole(list), bytes(word, if again { 0 } else { 4 }), Ty::U32);
        let x = if with == With::PastNeeded {
            let y = b.read(third);
            b.make(Op::IntAdd, Ty::U32, &[x, y])
        } else {
            x
        };
        let x = if matches!(with, With::Needed | With::Written | With::Nothing) { b.make(Op::Xor, Ty::U32, &[x, between]) } else { x };
        b.line(Stmt::Set(second, x));
        if matches!(with, With::LeavesTheSecond | With::LeavesBehind) {
            b.line(Stmt::Return);
        }
    };
    if with == With::Turned { b.choose(when, |_| {}, reads) } else { b.choose(when, reads, |_| {}) }
    if with == With::Third {
        b.choose(few, |b| b.line(Stmt::Set(third, more)), |_| {});
    }
    let all = [first, second, third].map(|j| b.read(j));
    for (n, v) in (0..).zip(all.into_iter().chain([between])) {
        b.store(whole(out), bytes(word, 256 * n), v);
    }
    let mut p = b.finish();
    uniform(&mut p);
    p
}

fn questions(p: &Clean) -> usize {
    let mut n = 0;
    each_line(p, p.main, &mut |s| n += usize::from(matches!(s, Stmt::If { .. })));
    n
}

#[test]
fn a_question_is_asked_once() {
    for (with, joins) in [
        (With::Nothing, true),
        (With::Anew, true),
        (With::Turned, true),
        (With::Another, false),
        (With::Default, true),
        (With::Behind, true),
        (With::Needed, false),
        (With::Written, false),
        (With::Store, false),
        (With::Leaves, false),
        (With::LeavesTheSecond, true),
        (With::LeavesBehind, false),
        (With::Third, true),
        (With::Past, true),
        (With::PastToOthers, false),
        (With::PastNeeded, false),
        (With::PastStore, false),
    ] {
        let plain = program(with);
        let mut p = plain.clone();
        check::check(&p).unwrap();
        assert_eq!(again(&mut p), joins, "{with:?}");
        check::check(&p).unwrap();
        let one = 1 + usize::from(with == With::Past);
        assert_eq!(questions(&p), if joins { one } else { questions(&plain) }, "{with:?}");
        assert!(!again(&mut p), "{with:?}");
        let [x, y] = [&plain, &p].map(|p| {
            let words = |n: u32| (0..n).map(|k| k.wrapping_mul(0x9E37_79B9) >> 7).collect();
            let mut memory = Memory { buffers: vec![vec![0; 512], words(512)], ..Memory::default() };
            run(p, [1, 1, 1], &mut memory).unwrap();
            memory
        });
        assert_eq!(x, y, "{with:?}");
    }
}

/// A float compared with a number that is none has no opposite.
#[test]
fn an_opposite_compare_is_another_question() {
    let mut b = Build::new([1; 3]);
    let x = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::F32);
    let zero = b.f32(0.0);
    let j = b.join(zero);
    for op in [Compare::FloatLt, Compare::FloatLe] {
        let (one, two) = if op == Compare::FloatLt { (x, zero) } else { (zero, x) };
        let when = b.make(Op::Compare(op), Ty::BOOL, &[one, two]);
        b.choose(when, |b| b.line(Stmt::Set(j, x)), |_| {});
    }
    assert!(!again(&mut b.finish()));
}
