// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! Every lane of the group at every meeting, by a judge that counts them.

use super::*;
use crate::build::{Build, bytes, entry, whole};
use crate::clean::*;
use crate::run::{Memory, run as execute};
use crate::write::dxil::{Faults, tests::OPTIONS};

const CARD: Options = Options { faults: Faults::NVIDIA, ..OPTIONS };

/// How some lanes miss the second meeting.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Way {
    /// They end first, in a branch in a branch.
    End,
    /// The meeting is in a branch they do not take, with lines after it.
    Branch,
    /// Both, and one meeting more in the other arm.
    Both,
}

/// 64 threads, each with its number in group memory, that read a neighbour's
/// behind each meeting. What a stretch reads was made before the last meeting.
fn program(way: Way) -> Clean {
    let mut b = Build::new([64, 1, 1]);
    b.p.group_bytes = 256;
    let out = b.resource(Class::Write, Shape::Bytes, entry(0));
    let n = b.input(Input::GroupIndex, Ty::U32);
    let [zero, one, three, four, last, most] = [0, 1, 3, 4, 63, 40].map(|k| b.u32(k));
    let own = b.make(Op::IntMul, Ty::U32, &[n, four]);
    b.store(None, bytes(own, 0), n);
    b.effect(Op::GroupBarrier { meets: true });
    let low = b.make(Op::And, Ty::U32, &[n, three]);
    let some = b.less(zero, low);
    let few = b.less(n, most);
    let work = move |b: &mut Build| {
        let next = b.make(Op::IntAdd, Ty::U32, &[n, one]);
        let next = b.make(Op::And, Ty::U32, &[next, last]);
        let next = b.make(Op::IntMul, Ty::U32, &[next, four]);
        let x = b.load(None, bytes(next, 0), Ty::U32);
        b.effect(Op::GroupBarrier { meets: true });
        b.store(None, bytes(own, 0), x);
        b.effect(Op::GroupBarrier { meets: true });
        // Both from other stretches.
        let y = b.load(None, bytes(next, 0), Ty::U32);
        let sum = b.make(Op::IntAdd, Ty::U32, &[x, y]);
        b.store(whole(out), bytes(own, 0), sum);
    };
    let end = move |b: &mut Build| {
        b.choose(
            some,
            |b| {
                b.choose(
                    few,
                    |b| {
                        b.store(whole(out), bytes(own, 256), n);
                        b.line(Stmt::Return);
                    },
                    |_| {},
                );
                b.store(whole(out), bytes(own, 512), n);
            },
            |_| {},
        );
    };
    match way {
        Way::End => {
            end(&mut b);
            work(&mut b);
        }
        Way::Branch => b.choose(some, work, |_| {}),
        Way::Both => b.choose(
            some,
            |b| {
                end(b);
                work(b);
            },
            |b| {
                b.effect(Op::GroupBarrier { meets: true });
                b.store(whole(out), bytes(own, 768), n);
            },
        ),
    }
    b.store(whole(out), bytes(own, 1024), n);
    b.finish()
}

fn left(p: &Clean) -> Vec<u32> {
    let mut memory = Memory { buffers: vec![vec![0; 5 * 64]], group_is_held: true, ..Memory::default() };
    execute(p, [1; 3], &mut memory).unwrap();
    memory.buffers.swap_remove(0)
}

#[test]
fn every_lane_comes_to_every_meeting() {
    for way in [Way::End, Way::Branch, Way::Both] {
        let before = program(way);
        let mut after = before.clone();
        run(&mut after, &CARD, None).unwrap();
        check::check(&after).unwrap();
        assert!(all_come(&after, &Plan::of_group(&after), after.main, true, &mut false), "{way:?}");
        // In the main body, where nothing stands round it.
        let main = after.body(after.main).iter().filter(|&&s| is_meeting(&after, s)).count();
        assert_eq!(main, if way == Way::Both { 4 } else { 3 });
        assert_eq!(left(&after), left(&before), "{way:?}");
        run(&mut before.clone(), &OPTIONS, None).unwrap();
    }
}

/// A meeting under what all lanes of the group have the same of, or none that
/// waits.
#[test]
fn a_program_whose_lanes_all_come_stays() {
    let mut b = Build::new([64, 1, 1]);
    let (k, zero, one) = (b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32), b.u32(0), b.u32(1));
    let some = b.less(zero, k);
    b.choose(some, |b| b.effect(Op::GroupBarrier { meets: true }), |_| {});
    let turns = b.join(zero);
    b.turns(|b, name| {
        let n = b.read(turns);
        let more = b.less(n, k);
        b.choose(more, |_| {}, |b| b.line(Stmt::Break(name)));
        b.effect(Op::GroupBarrier { meets: true });
        let n = b.make(Op::IntAdd, Ty::U32, &[n, one]);
        b.line(Stmt::Set(turns, n));
    });
    let p = b.finish();
    let mut after = p.clone();
    run(&mut after, &CARD, None).unwrap();
    assert_eq!(p, after);
}

#[test]
fn a_loop_that_lanes_leave_one_by_one_has_no_such_form() {
    let mut b = Build::new([64, 1, 1]);
    let (n, zero, one) = (b.input(Input::GroupIndex, Ty::U32), b.u32(0), b.u32(1));
    let turns = b.join(zero);
    b.turns(|b, name| {
        let k = b.read(turns);
        let more = b.less(k, n);
        b.choose(more, |_| {}, |b| b.line(Stmt::Break(name)));
        b.effect(Op::GroupBarrier { meets: true });
        let k = b.make(Op::IntAdd, Ty::U32, &[k, one]);
        b.line(Stmt::Set(turns, k));
    });
    assert!(run(&mut b.finish(), &CARD, None).is_err());
}
