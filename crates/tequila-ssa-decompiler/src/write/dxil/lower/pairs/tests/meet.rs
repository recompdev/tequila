// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! A wave of 64 as two of 32 that meet, against the wave itself: in step, and
//! with one wave always as far ahead of the others as its next meeting.

use super::super::super::nvidia::meets;
use super::*;
use crate::write::dxil::Faults;

fn card() -> Options {
    Options { savings: Savings::NONE.with("meetings", true).unwrap(), faults: Faults::NVIDIA, ..CARD }
}

fn lines(p: &Clean, op: Op) -> usize {
    let mut n = 0;
    each_line(p, p.main, &mut |s| n += usize::from(matches!(s, Stmt::Do(v) if p.def(v).op == op)));
    n
}

/// `p` in waves that meet, every lane at every meeting; `None`: it has no such
/// form, and is a pair.
pub(super) fn met(p: &Clean) -> Option<Clean> {
    let mut after = p.clone();
    let Done { plan, .. } = run(&mut after, &card()).unwrap();
    check::check(&after).unwrap_or_else(|e| panic!("{e} {}", text::print(&after)));
    let Some(plan) = plan else {
        assert_eq!(after, halves(p), "a pair like any other");
        return None;
    };
    meets::run(&mut after, &card(), Some(plan)).unwrap();
    check::check(&after).unwrap_or_else(|e| panic!("{e} {}", text::print(&after)));
    assert_eq!((after.wave, threads_of(&after)), (32, threads_of(p)));
    assert!(stored(p) == stored(&after), "in step\n{}\n{}", text::print(p), text::print(&after));
    let words = || Memory { buffers: vec![vec![0; 8192], (0..8192).map(|k| k * 7).collect()], ..Memory::default() };
    let (mut a, mut b) = (words(), words());
    compute(p, [1; 3], &mut a).unwrap();
    run_by_waves(&after, 32, &mut b).unwrap_or_else(|e| panic!("{e}\n{}", text::print(&after)));
    assert!(a == b, "by waves\n{}\n{}", text::print(p), text::print(&after));
    Some(after)
}

#[test]
fn the_halves_answer_each_other() {
    for threads in GROUPS {
        let mut t = Test::new(threads);
        t.asks();
        let after = met(&t.finish()).unwrap();
        assert!(after.group_bytes > 0);
    }
}

/// Questions that wait for nothing of each other share a meeting, and their
/// answers one behind the other do not.
#[test]
fn questions_side_by_side_share_a_meeting() {
    for (chained, meetings) in [(false, 1), (true, 3)] {
        let mut t = Test::new([64, 1, 1]);
        let mut all = vec![];
        for k in 0..3 {
            let of = t.word(Op::IntAdd, t.n, k);
            let before = all.last().copied().filter(|_| chained);
            let of = before.map_or(of, |v| t.b.make(Op::Xor, Ty::U32, &[of, v]));
            all.push(t.b.make(Op::Reduce(Scan::UnsignedMax), Ty::U32, &[of]));
        }
        let sum = t.b.make(Op::IntAdd, Ty::U32, &[all[0], all[1]]);
        let sum = t.b.make(Op::IntAdd, Ty::U32, &[sum, all[2]]);
        t.keep(sum);
        let after = met(&t.finish()).unwrap();
        assert_eq!(lines(&after, Op::GroupBarrier { meets: true }), meetings, "{}", text::print(&after));
        assert_eq!(lines(&after, Op::DeviceBarrier), 0);
    }
}

/// The lanes of one half are not in the branch, or none is, or have ended.
#[test]
fn a_half_without_a_lane_there_answers_nothing() {
    for threads in GROUPS {
        for mask in [2, 32, 31, 0, 64] {
            for ends in [false, true] {
                let mut t = Test::new(threads);
                let n = t.n;
                let when = t.has(n, mask);
                let zero = t.b.u32(0);
                let j = t.b.join(zero);
                let ask = |b: &mut Build| {
                    let sum = b.make(Op::Reduce(Scan::IntAdd), Ty::U32, &[n]);
                    let least = b.make(Op::Reduce(Scan::UnsignedMin), Ty::U32, &[n]);
                    let first = b.make(Op::FirstLane, Ty::U32, &[n]);
                    let most = b.make(Op::IntAdd, Ty::U32, &[least, first]);
                    let sum = b.make(Op::IntAdd, Ty::U32, &[sum, most]);
                    b.line(Stmt::Set(j, sum));
                };
                if ends {
                    t.b.choose(when, |b| b.line(Stmt::Return), |_| {});
                    ask(&mut t.b);
                } else {
                    t.b.choose(when, ask, |_| {});
                }
                let v = t.b.read(j);
                t.keep(v);
                met(&t.finish()).unwrap();
            }
        }
    }
}

/// A lane that reads what one of the other half stores waits for it, and one
/// that stores waits for those that still read. Outside of group memory the
/// store has to be seen too.
#[test]
fn the_halves_meet_where_they_see_each_others_stores() {
    for (group, read_first) in [(true, false), (true, true), (false, false), (false, true)] {
        let after = met(&neighbour([64, 1, 1], group, false, read_first)).unwrap();
        assert!(lines(&after, Op::GroupBarrier { meets: true }) > 0);
        assert!(lines(&after, Op::DeviceBarrier) > 0);
    }
}

/// So do those of a wave in a larger group: a line that reads a neighbour's word
/// comes in front of the one that stores its own, for all 64 lanes.
#[test]
fn the_halves_of_each_wave_of_a_group_meet() {
    for read_first in [false, true] {
        let mut t = Test::new([128, 1, 1]);
        t.b.p.group_bytes = 4 * 128;
        let n = t.n;
        // The wave is asked something, or the program would stand as it is.
        let all = t.b.make(Op::Reduce(Scan::IntAdd), Ty::U32, &[n]);
        let own = t.word(Op::IntMul, n, 4);
        let next = t.word(Op::Xor, own, 4 * 32);
        t.b.store(None, bytes(own, 0), n);
        t.b.effect(Op::GroupBarrier { meets: true });
        let j = t.b.join(all);
        let twice = t.word(Op::IntAdd, n, 1000);
        if !read_first {
            t.b.store(None, bytes(own, 0), twice);
        }
        let v = t.b.load(None, bytes(next, 0), Ty::U32);
        t.b.line(Stmt::Set(j, v));
        if read_first {
            t.b.store(None, bytes(own, 0), twice);
        }
        let v = t.b.read(j);
        let sum = t.b.make(Op::IntAdd, Ty::U32, &[all, v]);
        t.keep(sum);
        met(&t.finish()).unwrap();
    }
}

/// A loop all leave together has its questions in it.
#[test]
fn a_question_in_each_turn() {
    for threads in GROUPS {
        let mut t = Test::new(threads);
        let n = t.n;
        let (zero, one, six) = (t.b.u32(0), t.b.u32(1), t.b.u32(6));
        let (turn, sum) = (t.b.join(zero), t.b.join(n));
        t.b.turns(|b, l| {
            let k = b.read(turn);
            let done = b.make(Op::Compare(Compare::UnsignedLe), Ty::BOOL, &[six, k]);
            b.choose(done, |b| b.line(Stmt::Break(l)), |_| {});
            let was = b.read(sum);
            let all = b.make(Op::Reduce(Scan::Xor), Ty::U32, &[was]);
            let now = b.make(Op::IntAdd, Ty::U32, &[was, all]);
            b.line(Stmt::Set(sum, now));
            let k = b.make(Op::IntAdd, Ty::U32, &[k, one]);
            b.line(Stmt::Set(turn, k));
        });
        let v = t.b.read(sum);
        t.keep(v);
        met(&t.finish()).unwrap();
    }
}

/// Lanes that leave a loop one by one would miss a meeting in it; a last wave of
/// 32 lanes or fewer has no other half.
#[test]
fn what_has_no_such_form_stays_a_pair() {
    let mut t = Test::new([64, 1, 1]);
    let (n, zero) = (t.n, t.b.u32(0));
    let sum = t.b.join(zero);
    t.b.turns(|b, l| {
        let first = b.make(Op::FirstLane, Ty::U32, &[n]);
        let mine = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[first, n]);
        b.choose(
            mine,
            |b| {
                b.line(Stmt::Set(sum, first));
                b.line(Stmt::Break(l));
            },
            |_| {},
        );
    });
    let v = t.b.read(sum);
    t.keep(v);
    assert_eq!(met(&t.finish()), None);
    for (threads, fits) in [([96, 1, 1], false), ([97, 1, 1], true), ([65, 1, 1], false), ([128, 1, 1], true)] {
        let mut t = Test::new(threads);
        let sum = t.b.make(Op::Reduce(Scan::IntAdd), Ty::U32, &[t.n]);
        t.keep(sum);
        assert_eq!(met(&t.finish()).is_some(), fits, "{threads:?}");
    }
}

/// Our words stand behind the title's and inside what a group may have.
#[test]
fn the_words_of_the_halves_fit_behind_the_titles() {
    for (bytes_there, fits) in [(0, true), (1000, true), (0x8000 - 8, true), (0x8000 - 4, false), (0x8000, false)] {
        let mut t = Test::new([64, 1, 1]);
        t.b.p.group_bytes = bytes_there;
        let own = t.word(Op::IntMul, t.n, 4);
        if bytes_there > 0 {
            t.b.store(None, bytes(own, 0), t.n);
        }
        let sum = t.b.make(Op::Reduce(Scan::IntAdd), Ty::U32, &[t.n]);
        t.keep(sum);
        let p = t.finish();
        let after = met(&p);
        assert_eq!(after.is_some(), fits, "{bytes_there}");
        if let Some(after) = after {
            assert_eq!(after.group_bytes, bytes_there + 8);
        }
    }
}

/// The judge itself: a wave that leaves one meeting out is found.
#[test]
fn a_wave_that_misses_a_meeting_shows() {
    let mut t = Test::new([64, 1, 1]);
    let high = t.has(t.n, 32);
    t.b.choose(high, |b| b.effect(Op::GroupBarrier { meets: true }), |_| {});
    t.keep(t.n);
    let p = t.finish();
    let mut m = Memory { buffers: vec![vec![0; 8192]; 2], ..Memory::default() };
    assert!(run_by_waves(&p, 32, &mut m).is_err());
    assert!(run_by_waves(&p, 64, &mut m.clone()).is_err(), "half of its lanes");
}
