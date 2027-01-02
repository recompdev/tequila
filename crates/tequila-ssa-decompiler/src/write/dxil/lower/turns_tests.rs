//! Loops with and without an end of their own, run with their limit against a
//! model of the title's loop.

use super::*;
use crate::build::{Build, begin, bytes, walk, whole};
use crate::clean::*;
use crate::pass::{Pass, once};
use crate::run::{Memory, Shaded, run as execute, shade};
use crate::write::dxil::tests::OPTIONS;

#[path = "turns_ends_tests.rs"]
mod ends;

fn limited(p: &Clean) -> Clean {
    let mut p = p.clone();
    once(&mut p, &OPTIONS, &[Pass::new("turns", |p, _| run(p, &[]))]).unwrap();
    p
}

/// The turns the limited program takes and what it wrote.
fn ran(p: &Clean, root: [u32; 2], list: Vec<u32>) -> (u32, Vec<u32>) {
    let mut memory = Memory { buffers: vec![vec![0; 2], list], root: vec![root.to_vec()], ..Memory::default() };
    let turns = execute(p, [1; 3], &mut memory).unwrap();
    (turns, memory.buffers.swap_remove(0))
}

#[derive(Clone, Copy, PartialEq)]
enum From {
    Constant(u32),
    /// A root constant with this content.
    Read(u32),
}

#[derive(Clone, Copy)]
struct Count {
    start: From,
    bound: From,
    step: u32,
    /// The loop goes on while this holds.
    while_: Compare,
    bound_first: bool,
    /// The test comes before the step.
    test_first: bool,
    /// Another exit, on a value that never comes.
    second_exit: bool,
    /// More operations in a turn than a small loop has.
    large: bool,
}

const UP: Count = Count {
    start: From::Constant(0),
    bound: From::Constant(10),
    step: 1,
    while_: Compare::UnsignedLt,
    bound_first: false,
    test_first: true,
    second_exit: false,
    large: false,
};

fn holds(how: Compare, a: u32, b: u32) -> bool {
    crate::compute::compute(Op::Compare(how), Scalar::U32, Scalar::Bool, &[a, b]).unwrap() != 0
}

impl Count {
    fn program(&self) -> Clean {
        let (mut b, out, _) = begin();
        let mut get = |from, word| match from {
            From::Constant(k) => b.u32(k),
            From::Read(_) => b.input(Input::RootConstant { slot: 0, word }, Ty::U32),
        };
        let (start, bound) = (get(self.start, 0), get(self.bound, 1));
        let (step, zero, one) = (b.u32(self.step), b.u32(0), b.u32(1));
        let n = b.join(start);
        let sum = b.join(zero);
        b.turns(|b, name| {
            let test = |b: &mut Build| {
                let k = b.read(n);
                let pair = if self.bound_first { [bound, k] } else { [k, bound] };
                let more = b.make(Op::Compare(self.while_), Ty::BOOL, &pair);
                b.choose(more, |_| {}, |b| b.line(Stmt::Break(name)));
            };
            if self.test_first {
                test(b);
            }
            let mut s = b.read(sum);
            for _ in 0..if self.large { 17 } else { 1 } {
                s = b.make(Op::IntAdd, Ty::U32, &[s, one]);
            }
            if self.second_exit {
                let never = b.less(s, zero);
                b.choose(never, |b| b.line(Stmt::Break(name)), |_| {});
            }
            b.line(Stmt::Set(sum, s));
            let k = b.read(n);
            let next = b.make(Op::IntAdd, Ty::U32, &[k, step]);
            b.line(Stmt::Set(n, next));
            if !self.test_first {
                test(b);
            }
        });
        let k = b.read(n);
        b.store(whole(out), bytes(None, 0), k);
        let s = b.read(sum);
        b.store(whole(out), bytes(None, 4), s);
        b.finish()
    }

    /// The turn on which the title's own test leaves, up to `most`.
    fn turns(&self, most: u32) -> u32 {
        let of = |from| match from {
            From::Constant(k) | From::Read(k) => k,
        };
        let (mut k, bound) = (of(self.start), of(self.bound));
        let on = |k| if self.bound_first { holds(self.while_, bound, k) } else { holds(self.while_, k, bound) };
        for turn in 1..=most {
            if !self.test_first {
                k = k.wrapping_add(self.step);
            }
            if !on(k) {
                return turn;
            }
            if self.test_first {
                k = k.wrapping_add(self.step);
            }
        }
        most
    }

    /// The limited loop takes the title's turns, or `limit + 1` where those are
    /// more, and the lane goes on after it.
    fn is_held_at(&self, limit: u32) -> Clean {
        let p = limited(&self.program());
        let most = ended(&p).expect("an end or a limit");
        // The last look rounds up.
        assert!(most[0] <= limit + 4, "{most:?} turns");
        let of = |from| match from {
            From::Constant(k) | From::Read(k) => k,
        };
        let (turns, wrote) = ran(&p, [of(self.start), of(self.bound)], vec![]);
        let expected = self.turns(limit + 1);
        assert_eq!(turns, expected, "start {} bound {}", of(self.start), of(self.bound));
        let steps = expected - u32::from(self.test_first);
        let each = if self.large { 17 } else { 1 };
        assert_eq!(wrote, [of(self.start).wrapping_add(self.step.wrapping_mul(steps)), each * steps]);
        p
    }
}

/// Whether the limit has a count of its own.
fn counts(p: &Clean, before: &Clean) -> bool {
    p.joins.len() > before.joins.len()
}

#[test]
fn a_loop_with_its_own_end_runs_up_to_it() {
    let least = 1 << 12;
    for count in [
        UP,
        Count { bound: From::Constant(10_000), ..UP },
        Count { bound: From::Constant(10_000), test_first: false, second_exit: true, ..UP },
        Count { bound: From::Constant(60_000), step: 7, while_: Compare::SignedLe, ..UP },
        Count { start: From::Constant(9_000), bound: From::Constant(0), step: u32::MAX, while_: Compare::IntNe, ..UP },
        Count { start: From::Constant(9_000), bound: From::Constant(2), step: 0u32.wrapping_sub(3), bound_first: true, ..UP },
    ] {
        let p = count.is_held_at(1 << 16);
        assert!(counts(&p, &count.program()), "without a count the driver unrolls the loop");
    }
    // Never met: the step passes over the bound for ever.
    let wrong = Count { bound: From::Constant(7), step: 2, while_: Compare::IntNe, large: true, ..UP };
    wrong.is_held_at(least);
    let endless = Count { step: 0, large: true, ..UP };
    endless.is_held_at(least);
}

/// Each turn puts `7 * n + 1` in row `n` of an array of registers.
#[test]
fn a_short_loop_that_asks_for_its_turn_is_left_to_the_driver() {
    let program = |turns: u32, asks: bool| {
        let (mut b, out, _) = begin();
        let [zero, one, seven, bound] = [0, 1, 7, turns].map(|k| b.u32(k));
        let n = b.join(zero);
        let rows = [(); 6].map(|()| b.join(zero));
        b.turns(|b, name| {
            let k = b.read(n);
            let made = b.make(Op::IntMul, Ty::U32, &[k, seven]);
            let made = b.make(Op::IntAdd, Ty::U32, &[made, one]);
            for (row, number) in rows.into_iter().zip(0..) {
                let old = b.read(row);
                let number = b.u32(number);
                let here = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[if asks { k } else { made }, number]);
                let new = b.make(Op::Select, Ty::U32, &[here, made, old]);
                b.line(Stmt::Set(row, new));
            }
            let next = b.make(Op::IntAdd, Ty::U32, &[k, one]);
            b.line(Stmt::Set(n, next));
            let more = b.less(next, bound);
            b.choose(more, |_| {}, |b| b.line(Stmt::Break(name)));
        });
        for (row, at) in rows.into_iter().zip([0, 4]) {
            let v = b.read(row);
            b.store(whole(out), bytes(None, at), v);
        }
        b.finish()
    };
    for (turns, asks, open) in [(4, true, true), (32, true, true), (33, true, false), (4, false, false)] {
        let before = program(turns, asks);
        let p = limited(&before);
        assert_eq!(counts(&p, &before), !open, "{turns} turns, asks: {asks}");
        assert_eq!(ran(&p, [0; 2], vec![0; 2]), ran(&before, [0; 2], vec![0; 2]));
    }
}

#[test]
fn a_bound_read_at_run_time_holds_the_limit() {
    let near = |limit| vec![0, 1, 2, limit - 1, limit, limit + 1, limit + 2, 70_000, 0x7FFF_FFFF, 0x8000_0000, u32::MAX];
    // The small loop has 2^16 turns: one bound past them is enough.
    for (large, limit, bounds) in [(true, 1 << 12, near(1 << 12)), (false, 1 << 16, vec![5, u32::MAX])] {
        for test_first in [false, true] {
            for bound in bounds.iter().copied().map(From::Read) {
                let count = Count { bound, large, test_first, ..UP };
                for count in [
                    count,
                    Count { start: From::Constant(3), step: 2, while_: Compare::UnsignedLe, ..count },
                    Count { while_: Compare::SignedLt, ..count },
                    Count { while_: Compare::SignedLe, step: 5, second_exit: true, ..count },
                    Count { while_: Compare::IntNe, start: From::Read(4), ..count },
                    Count { while_: Compare::IntNe, bound_first: true, step: u32::MAX, ..count },
                    Count { start: bound, bound: From::Constant(0), while_: Compare::IntNe, step: u32::MAX, ..count },
                ] {
                    let p = count.is_held_at(limit);
                    assert!(!counts(&p, &count.program()), "a second count in every turn");
                }
                // A start of any size against an ordered bound: its own count.
                let far = Count { start: From::Read(7), ..count };
                assert!(counts(&far.is_held_at(limit), &far.program()));
            }
        }
    }
}

#[test]
fn a_walk_of_a_list_is_held_by_the_words_of_its_view() {
    let list = |entries: u32, last: u32| -> Vec<u32> {
        (0..entries).flat_map(|n| [if n + 1 == entries { last } else { n + 1 }, 0]).collect()
    };
    for test_first in [false, true] {
        let p = limited(&walk(test_first, Bound::Heap));
        for entries in [1, 33, 1500, 3000] {
            assert_eq!(ran(&p, [0; 2], list(entries, u32::MAX)).1[0], entries);
        }
        // A ring, and a view of zeros, end after a round of their words.
        for (view, words) in [(list(100, 0), 200), (vec![0; 64], 64), (vec![], 0)] {
            let (turns, _) = ran(&p, [0; 2], view);
            assert_eq!(turns, words + 2);
        }
        // Not with more than a counted loop may do.
        assert_eq!(ran(&p, [0; 2], vec![0; 200_000]).0, (1 << 16) + 1);
        // A root address has no size to ask for.
        let p = limited(&walk(test_first, Bound::Root { slot: 1 }));
        assert!(!p.accesses.iter().any(|a| a.at == Address::Whole));
        assert_eq!(ran(&p, [0; 2], list(1500, u32::MAX)).1[0], 1500);
        assert_eq!(ran(&p, [0; 2], vec![0; 2]).0, (1 << 16) + 1);
    }
}

#[test]
fn both_loops_of_a_branch_with_two_jumps_back_are_held() {
    // Every turn of the inner loop goes to the next turn of one of the two;
    // neither ends by itself, but for bits that never come.
    for to_outer in [0, 1, 0x0F0F_0F0F] {
        let (mut b, out, _) = begin();
        let bits = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32);
        let (zero, one, all) = (b.u32(0), b.u32(1), b.u32(31));
        let n = b.join(zero);
        b.turns(|b, outer| {
            let last = b.u32(u32::MAX);
            let never = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[bits, last]);
            b.choose(never, |b| b.line(Stmt::Break(outer)), |_| {});
            b.turns(|b, inner| {
                let k = b.read(n);
                let next = b.make(Op::IntAdd, Ty::U32, &[k, one]);
                b.line(Stmt::Set(n, next));
                let bit = b.make(Op::And, Ty::U32, &[k, all]);
                let bit = b.make(Op::ShiftRight, Ty::U32, &[bits, bit]);
                let bit = b.make(Op::And, Ty::U32, &[bit, one]);
                let there = b.make(Op::Compare(Compare::IntNe), Ty::BOOL, &[bit, zero]);
                b.choose(there, |b| b.line(Stmt::Continue(outer)), |b| b.line(Stmt::Continue(inner)));
            });
        });
        b.store(whole(out), bytes(None, 0), one);
        // 2^12 turns of each at most, one in the other: too many to run here,
        // so the limits are made small.
        let mut p = limited(&b.finish());
        let mut held = 0;
        for d in &mut p.values {
            if d.op == Op::Constant(1 << 12) {
                (d.op, held) = (Op::Constant(20), held + 1);
            }
        }
        assert_eq!(held, 2);
        let (turns, wrote) = ran(&p, [to_outer, 0], vec![]);
        assert!(turns <= 21 * 23, "{turns}");
        assert_eq!(wrote[0], 1, "the lane goes on after both");
    }
}

#[test]
fn a_small_loop_in_another_open_one_has_no_room_of_its_own() {
    let (mut b, _, _) = begin();
    let bounds = [0, 1].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::U32));
    let (zero, one) = (b.u32(0), b.u32(1));
    fn nest(b: &mut Build, bounds: &[Value], zero: Value, one: Value) {
        let [bound, rest @ ..] = bounds else { return };
        let n = b.join(zero);
        b.turns(|b, name| {
            let k = b.read(n);
            let more = b.less(k, *bound);
            b.choose(more, |_| {}, |b| b.line(Stmt::Break(name)));
            nest(b, rest, zero, one);
            let next = b.make(Op::IntAdd, Ty::U32, &[k, one]);
            b.line(Stmt::Set(n, next));
        });
    }
    nest(&mut b, &bounds, zero, one);
    let p = limited(&b.finish());
    let limits = |k| p.values.iter().filter(|d| d.op == Op::Constant(k)).count();
    assert_eq!((limits(1 << 12), limits(1 << 16)), (2, 0));
}

#[test]
fn a_loop_with_neither_an_end_nor_a_limit_is_found() {
    let endless = Count { step: 0, ..UP };
    let read = Count { bound: From::Read(5), ..UP };
    let far = Count { start: From::Read(5), ..read };
    let equal = Count { while_: Compare::IntNe, ..far };
    for (n, count) in [endless, read, far, equal].into_iter().enumerate() {
        assert!(ended(&count.program()).is_err(), "{n}");
        assert!(ended(&limited(&count.program())).is_ok(), "{n}");
    }
    assert_eq!(ended(&UP.program()), Ok(vec![11]));
    assert!(ended(&walk(true, Bound::Heap)).is_err());
    assert!(ended(&limited(&walk(true, Bound::Heap))).is_ok());
}

/// A loop we read wrong: a limit would end it and say nothing.
#[test]
fn a_loop_that_nothing_leaves_is_not_written() {
    #[derive(Debug, Clone, Copy)]
    enum Way {
        None,
        /// Out of a loop inside it, and no farther.
        Inner,
        Own,
        Outer,
        OuterAgain,
        Program,
    }
    let program = |way: Way| {
        let (mut b, out, _) = begin();
        let [stop, bound] = [0, 1].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::U32));
        let zero = b.u32(0);
        let n = b.join(zero);
        b.turns(|b, outer| {
            b.turns(|b, name| {
                let k = b.read(n);
                b.store(whole(out), bytes(None, 0), k);
                let when = b.less(stop, bound);
                b.choose(
                    when,
                    |b| match way {
                        Way::None => {}
                        Way::Inner => b.turns(|b, inner| b.line(Stmt::Break(inner))),
                        Way::Own => b.line(Stmt::Break(name)),
                        Way::Outer => b.line(Stmt::Break(outer)),
                        Way::OuterAgain => b.line(Stmt::Continue(outer)),
                        Way::Program => b.line(Stmt::Return),
                    },
                    |_| {},
                );
            });
            b.line(Stmt::Break(outer));
        });
        b.finish()
    };
    for (way, written) in [
        (Way::None, false),
        (Way::Inner, false),
        (Way::Own, true),
        (Way::Outer, true),
        (Way::OuterAgain, true),
        (Way::Program, true),
    ] {
        assert_eq!(ended(&limited(&program(way))).is_ok(), written, "{way:?}");
    }
}

/// A pixel that is thrown away stays in the loop: what the arm does after that
/// counts, and an arm that does not count on is no end.
#[test]
fn a_pixel_thrown_away_in_a_loop_leaves_it_too() {
    for steps in [false, true] {
        let (mut b, _, _) = begin();
        b.p.stage = Stage::Pixel { early_depth: false };
        let bound = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32);
        let (zero, one) = (b.u32(0), b.u32(1));
        let n = b.join(zero);
        b.turns(|b, name| {
            let k = b.read(n);
            let more = b.less(k, bound);
            b.choose(more, |_| {}, |b| b.line(Stmt::Break(name)));
            let next = b.make(Op::IntAdd, Ty::U32, &[k, one]);
            let gone = b.less(k, one);
            let step = |b: &mut Build| b.line(Stmt::Set(n, next));
            b.choose(gone, |b| { b.line(Stmt::Kill); if steps { step(b) } }, step);
        });
        let p = b.finish();
        assert_eq!(loops(&p)[0].ends, if steps { By::Count } else { By::Unknown });
        // As much work as a counted loop may do: nothing says it needs less.
        assert_eq!(loops(&p)[0].most, 1 << 12);
        let p = limited(&p);
        assert!(ended(&p).is_ok());
        let mut memory = Memory { buffers: vec![vec![0; 2], vec![]], root: vec![vec![9]], ..Memory::default() };
        let given = Shaded { live: vec![true], ..Shaded::default() };
        shade(&p, 1, given, &mut memory).expect("it ends");
    }
}

/// The ways to take the lowest bit off a word, and to see that none is left.
#[test]
fn a_walk_of_the_bits_of_a_word_needs_no_limit() {
    for form in 0..4 {
        let (mut b, out, _) = begin();
        let bits = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32);
        let (zero, one, all, last) = (b.u32(0), b.u32(1), b.u32(u32::MAX), b.u32(31));
        let word = b.join(bits);
        let sum = b.join(zero);
        b.turns(|b, name| {
            let leave = |b: &mut Build, how, x, y| {
                let done = b.make(Op::Compare(how), Ty::BOOL, &[x, y]);
                b.choose(done, |b| b.line(Stmt::Break(name)), |_| {});
            };
            let w = b.read(word);
            let first = b.make(Op::LowestBit, Ty::U32, &[w]);
            if form == 1 {
                leave(b, Compare::IntEq, first, all);
            }
            let at = b.make(Op::And, Ty::U32, &[first, last]);
            let bit = b.make(Op::ShiftLeft, Ty::U32, &[one, at]);
            let s = b.read(sum);
            let s = b.make(Op::IntAdd, Ty::U32, &[s, bit]);
            b.line(Stmt::Set(sum, s));
            let rest = match form {
                0 | 3 => b.make(Op::Xor, Ty::U32, &[w, bit]),
                1 => {
                    let not = b.make(Op::Not, Ty::U32, &[bit]);
                    b.make(Op::And, Ty::U32, &[not, w])
                }
                _ => {
                    let less = b.make(Op::IntAdd, Ty::U32, &[w, all]);
                    b.make(Op::And, Ty::U32, &[w, less])
                }
            };
            b.line(Stmt::Set(word, rest));
            match form {
                0 => leave(b, Compare::IntEq, w, bit),
                1 => {}
                _ => leave(b, Compare::IntEq, rest, zero),
            }
        });
        let s = b.read(sum);
        b.store(whole(out), bytes(None, 0), s);
        let p = b.finish();
        assert_eq!(loops(&p)[0].ends, By::Bits, "form {form}");
        assert_eq!(limited(&p), p, "form {form}");
        for bits in [0, 1, 1 << 31, 0xF0F0, u32::MAX] {
            let (turns, wrote) = ran(&p, [bits, 0], vec![]);
            assert!(turns <= ended(&p).unwrap()[0]);
            assert!(wrote[0] == bits || bits == 0, "{:#x} of {bits:#x}", wrote[0]);
        }
    }
    // One that leaves a bit where it is may turn for ever.
    let (mut b, _, _) = begin();
    let bits = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32);
    let (zero, one, two) = (b.u32(0), b.u32(1), b.u32(2));
    let word = b.join(bits);
    b.turns(|b, name| {
        let w = b.read(word);
        let done = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[w, zero]);
        b.choose(done, |b| b.line(Stmt::Break(name)), |_| {});
        let odd = b.less(w, two);
        let first = b.make(Op::LowestBit, Ty::U32, &[w]);
        let bit = b.make(Op::ShiftLeft, Ty::U32, &[one, first]);
        let rest = b.make(Op::Xor, Ty::U32, &[w, bit]);
        b.choose(odd, |_| {}, |b| b.line(Stmt::Set(word, rest)));
    });
    let p = b.finish();
    assert_eq!(loops(&p)[0].ends, By::Unknown);
    assert!(ended(&p).is_err());
}

/// The test of the count stands in the arm that goes on.
#[test]
fn an_exit_behind_another_one_is_one_that_every_turn_comes_to() {
    for bound in [5, u32::MAX] {
        let (mut b, out, _) = begin();
        let [most, stop] = [0, 1].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::U32));
        let (zero, one) = (b.u32(0), b.u32(1));
        let n = b.join(zero);
        b.turns(|b, name| {
            let k = b.read(n);
            let found = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[k, stop]);
            b.choose(
                found,
                |b| b.line(Stmt::Break(name)),
                |b| {
                    let next = b.make(Op::IntAdd, Ty::U32, &[k, one]);
                    let more = b.less(next, most);
                    b.choose(more, |b| b.line(Stmt::Set(n, next)), |b| b.line(Stmt::Break(name)));
                },
            );
        });
        let k = b.read(n);
        b.store(whole(out), bytes(None, 0), k);
        let p = b.finish();
        assert_eq!(loops(&p)[0].ends, By::Count);
        let limit = loops(&p)[0].most;
        let held = limited(&p);
        assert!(!counts(&held, &p), "the bound holds it");
        assert!(ended(&held).is_ok());
        for stop in [2, u32::MAX] {
            let (turns, wrote) = ran(&held, [bound, stop], vec![]);
            assert_eq!(turns, if stop == 2 { 3 } else { bound.min(limit + 1) });
            assert_eq!(wrote[0], if stop == 2 { 2 } else { turns - 1 });
        }
    }
}

/// `a ? (b ? stop : last) : last`, where `last` is the title's end of the count:
/// a march that leaves where all channels are dark, or on its last turn.
#[test]
fn an_end_in_both_arms_of_a_choice_is_seen() {
    let program = |bound: u32, both: bool| {
        let (mut b, out, _) = begin();
        let [first, second] = [0, 1].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::U32));
        let (zero, one, most) = (b.u32(0), b.u32(1), b.u32(bound));
        let n = b.join(zero);
        b.turns(|b, name| {
            let k = b.read(n);
            let next = b.make(Op::IntAdd, Ty::U32, &[k, one]);
            b.line(Stmt::Set(n, next));
            let [dark, darker] = [first, second].map(|at| b.make(Op::Compare(Compare::UnsignedLe), Ty::BOOL, &[at, next]));
            let last = b.make(Op::Compare(Compare::SignedLt), Ty::BOOL, &[most, next]);
            let stop = b.make(Op::BoolOr, Ty::BOOL, &[darker, last]);
            // Without the end in one arm nothing bounds the loop.
            let other = if both { last } else { darker };
            let inner = b.make(Op::Select, Ty::BOOL, &[darker, stop, other]);
            let leave = b.make(Op::Select, Ty::BOOL, &[dark, inner, other]);
            b.choose(leave, |b| b.line(Stmt::Break(name)), |_| {});
        });
        let k = b.read(n);
        b.store(whole(out), bytes(None, 0), k);
        b.finish()
    };
    let p = program(9_999, true);
    assert_eq!((loops(&p)[0].ends, loops(&p)[0].most), (By::Itself, 10_000));
    let held = limited(&p);
    assert!(ended(&held).is_ok());
    for (root, turns) in [([u32::MAX; 2], 10_000), ([5, 7], 7), ([7, 5], 7), ([5, u32::MAX], 10_000)] {
        let (ran, wrote) = ran(&held, root, vec![]);
        assert_eq!((ran, wrote[0]), (turns, turns), "{root:?}");
    }
    assert_ne!(loops(&program(9_999, false))[0].ends, By::Itself);
}

/// `a ? !(b || n >= count) : n < count`: the passes before this one make the
/// opposite compare where a `not` stood, so one exit hangs on two of them.
#[test]
fn a_count_asked_both_ways_holds_the_limit() {
    let program = || {
        let (mut b, out, _) = begin();
        let [other, count] = [0, 1].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::U32));
        let (zero, one, seven) = (b.u32(0), b.u32(1), b.u32(7));
        let n = b.join(zero);
        b.turns(|b, name| {
            let k = b.read(n);
            let [is, seventh] = [zero, seven].map(|x| b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[if x == zero { other } else { k }, x]));
            let past = b.make(Op::Compare(Compare::UnsignedLe), Ty::BOOL, &[count, k]);
            let below = b.make(Op::Compare(Compare::UnsignedLt), Ty::BOOL, &[k, count]);
            let either = b.make(Op::BoolOr, Ty::BOOL, &[seventh, past]);
            let neither = b.make(Op::BoolNot, Ty::BOOL, &[either]);
            let on = b.make(Op::Select, Ty::BOOL, &[is, neither, below]);
            b.choose(
                on,
                |b| {
                    let next = b.make(Op::IntAdd, Ty::U32, &[k, one]);
                    b.line(Stmt::Set(n, next));
                },
                |b| b.line(Stmt::Break(name)),
            );
        });
        let k = b.read(n);
        b.store(whole(out), bytes(None, 0), k);
        b.finish()
    };
    let p = program();
    let most = loops(&p)[0].most;
    assert_eq!(loops(&p)[0].ends, By::Count);
    let held = limited(&p);
    assert!(ended(&held).is_ok());
    // A garbage count ends at the limit, whichever arm the lane takes.
    for (root, count) in [([1, 5], 5), ([0, 5], 5), ([0, 9], 7), ([1, 9], 9), ([1, u32::MAX], most)] {
        assert_eq!(ran(&held, root, vec![]).1[0], count, "{root:?}");
    }
}

#[test]
fn a_loop_that_never_turns_gets_no_limit() {
    let (mut b, _, _) = begin();
    b.turns(|b, name| b.line(Stmt::Break(name)));
    let p = b.finish();
    assert_eq!(limited(&p), p);
}

/// The walk of a ray ends by itself, with the title's own limit of steps too;
/// one that starts its query again on each turn does not.
#[test]
fn a_ray_walk_gets_no_limit() {
    for limit in [None, Some(9)] {
        let mut p = crate::queries::program(true, limit, false);
        super::super::rays::run(&mut p, &OPTIONS);
        assert_eq!(loops(&p)[0].ends, By::Query);
        assert_eq!(limited(&p), p);
        assert!(ended(&p).is_ok());
    }
    let mut p = crate::queries::program(true, None, false);
    let is_trace = |p: &Clean, s: &Stmt| matches!(*s, Stmt::Do(v) if matches!(p.def(v).op, Op::Access(a) if matches!(p.access(a).what, What::Trace(_))));
    let at = p.body(p.main).iter().position(|s| is_trace(&p, s)).unwrap();
    let main = p.main.0 as usize;
    let trace = p.bodies[main].remove(at);
    let Some(&Stmt::Loop { body, .. }) = p.body(p.main).iter().find(|s| matches!(s, Stmt::Loop { .. })) else { panic!("a loop") };
    p.bodies[body.0 as usize].insert(0, trace);
    assert_eq!(loops(&p)[0].ends, By::Unknown);
    assert!(ended(&p).is_err());
    assert!(ended(&limited(&p)).is_ok());
}

/// A count whose test stands under a question of the title's and goes into a
/// flag, which the end of the turn asks: `flag = 0; if other { flag = n < most ?
/// -1 : 0 }; if flag == -1 { n + 1 } else { break }`.
fn behind_a_flag(b: &mut Build, most: Value, other: Value, every: bool) -> Join {
    let (zero, one, all) = (b.u32(0), b.u32(1), b.u32(u32::MAX));
    let (n, flag) = (b.join(zero), b.join(zero));
    b.turns(|b, name| {
        let k = b.read(n);
        // Where some turn goes on without the test, nothing bounds the loop.
        b.line(Stmt::Set(flag, if every { zero } else { all }));
        let asks = b.less(k, other);
        b.choose(
            asks,
            |b| {
                let below = b.less(k, most);
                let on = b.make(Op::Select, Ty::U32, &[below, all, zero]);
                b.line(Stmt::Set(flag, on));
            },
            |_| {},
        );
        let now = b.read(flag);
        let on = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[now, all]);
        b.choose(
            on,
            |b| {
                let next = b.make(Op::IntAdd, Ty::U32, &[k, one]);
                b.line(Stmt::Set(n, next));
            },
            |b| b.line(Stmt::Break(name)),
        );
    });
    n
}

#[test]
fn a_count_behind_a_flag_ends_the_loop() {
    let program = |constant: Option<u32>, every: bool| {
        let (mut b, out, _) = begin();
        let [most, other] = [0, 1].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::U32));
        let most = constant.map_or(most, |k| b.u32(k));
        let n = behind_a_flag(&mut b, most, other, every);
        let k = b.read(n);
        b.store(whole(out), bytes(None, 0), k);
        b.finish()
    };
    let p = program(Some(20), true);
    assert_eq!((loops(&p)[0].ends, loops(&p)[0].most), (By::Itself, 21));
    let p = program(None, true);
    assert_eq!(loops(&p)[0].ends, By::Count);
    let limit = loops(&p)[0].most;
    let held = limited(&p);
    assert!(!counts(&held, &p), "the bound holds it");
    assert!(ended(&held).is_ok());
    for (most, other) in [(5, 9), (9, 5), (0, 3), (u32::MAX, u32::MAX)] {
        assert_eq!(ran(&held, [most, other], vec![]).1[0], most.min(other).min(limit), "{most} {other}");
    }
    for constant in [None, Some(20)] {
        assert_eq!(loops(&program(constant, false))[0].ends, By::Unknown);
    }
}

/// A test in a loop inside this one that goes on with the outer: that way asks
/// the outer count too, or the outer loop has no end.
#[test]
fn a_way_on_out_of_an_inner_loop_is_seen() {
    let program = |asks: bool| {
        let (mut b, out, _) = begin();
        let [stop, _] = [0, 1].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::U32));
        let (zero, one, three, ten) = (b.u32(0), b.u32(1), b.u32(3), b.u32(10));
        let (n, m, sum) = (b.join(zero), b.join(zero), b.join(zero));
        b.turns(|b, outer| {
            let k = b.read(n);
            let next = b.make(Op::IntAdd, Ty::U32, &[k, one]);
            b.line(Stmt::Set(n, next));
            let past = b.make(Op::Compare(Compare::UnsignedLe), Ty::BOOL, &[ten, k]);
            if asks {
                b.choose(past, |b| b.line(Stmt::Break(outer)), |_| {});
            }
            b.line(Stmt::Set(m, zero));
            b.turns(|b, inner| {
                let s = b.read(sum);
                let more = b.make(Op::IntAdd, Ty::U32, &[s, one]);
                b.line(Stmt::Set(sum, more));
                let i = b.read(m);
                let next = b.make(Op::IntAdd, Ty::U32, &[i, one]);
                b.line(Stmt::Set(m, next));
                let early = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[i, stop]);
                b.choose(early, |b| b.line(Stmt::Continue(outer)), |_| {});
                let last = b.make(Op::Compare(Compare::UnsignedLe), Ty::BOOL, &[three, next]);
                b.choose(last, |b| b.line(Stmt::Break(inner)), |_| {});
            });
            if !asks {
                b.choose(past, |b| b.line(Stmt::Break(outer)), |_| {});
            }
        });
        let s = b.read(sum);
        b.store(whole(out), bytes(None, 0), s);
        b.finish()
    };
    let p = program(true);
    assert_eq!((loops(&p)[0].ends, loops(&p)[0].most), (By::Itself, 11));
    assert_eq!([9, 0].map(|stop| ran(&limited(&p), [stop, 0], vec![]).1[0]), [30, 10]);
    assert_eq!(loops(&program(false))[0].ends, By::Unknown);
}

/// A word that is empty makes way for the next one, `words` of them; `kept`: the
/// number of the word goes on while bits are left too.
fn several_words(words: Option<u32>, kept: bool) -> Clean {
    let (mut b, out, list) = begin();
    let (zero, one, last, three) = (b.u32(0), b.u32(1), b.u32(31), b.u32(3));
    let most = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32);
    let most = words.map_or(most, |k| b.u32(k));
    let first = b.load(whole(list), bytes(None, 0), Ty::U32);
    let (word, n, sum) = (b.join(first), b.join(zero), b.join(zero));
    b.turns(|b, name| {
        let w = b.read(word);
        let k = b.read(n);
        let empty = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[w, zero]);
        b.choose(
            empty,
            |b| {
                let next = b.make(Op::IntAdd, Ty::U32, &[k, one]);
                let past = b.make(Op::Compare(Compare::UnsignedLe), Ty::BOOL, &[most, next]);
                b.choose(past, |b| b.line(Stmt::Break(name)), |_| {});
                let at = b.make(Op::And, Ty::U32, &[next, three]);
                let two = b.u32(2);
                let at = b.make(Op::ShiftLeft, Ty::U32, &[at, two]);
                let w = b.load(whole(list), bytes(at, 0), Ty::U32);
                b.line(Stmt::Set(word, w));
                b.line(Stmt::Set(n, next));
            },
            |b| {
                let at = b.make(Op::LowestBit, Ty::U32, &[w]);
                let at = b.make(Op::And, Ty::U32, &[at, last]);
                let bit = b.make(Op::ShiftLeft, Ty::U32, &[one, at]);
                let s = b.read(sum);
                let s = b.make(Op::IntAdd, Ty::U32, &[s, one]);
                b.line(Stmt::Set(sum, s));
                let rest = b.make(Op::Xor, Ty::U32, &[w, bit]);
                b.line(Stmt::Set(word, rest));
                if !kept {
                    let back = b.make(Op::IntSub, Ty::U32, &[k, one]);
                    b.line(Stmt::Set(n, back));
                }
            },
        );
    });
    let s = b.read(sum);
    b.store(whole(out), bytes(None, 0), s);
    b.finish()
}

#[test]
fn a_walk_of_the_bits_of_several_words_needs_no_limit() {
    let p = several_words(Some(4), true);
    assert_eq!(loops(&p)[0].ends, By::Bits);
    assert_eq!(limited(&p), p);
    for list in [vec![u32::MAX; 4], vec![0; 4], vec![1, 0, 1 << 31, 6]] {
        let (turns, wrote) = ran(&p, [0; 2], list.clone());
        assert_eq!(wrote[0], list.iter().map(|w| w.count_ones()).sum::<u32>());
        assert!(turns <= ended(&p).unwrap()[0]);
    }
    // As many words as somebody wrote down.
    let p = several_words(None, true);
    assert_eq!(loops(&p)[0].ends, By::Count);
    assert!(ended(&p).is_err());
    assert!(ended(&limited(&p)).is_ok());
    // The count goes back for every bit.
    assert_eq!(loops(&several_words(Some(4), false))[0].ends, By::Unknown);
}

/// The console's registers have no type: the word of the bits may be kept as a
/// float.
#[test]
fn a_word_kept_as_a_float_is_a_word() {
    let (mut b, out, _) = begin();
    let bits = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32);
    let (zero, one, all) = (b.u32(0), b.u32(1), b.u32(u32::MAX));
    let start = b.make(Op::Bits, Ty::F32, &[bits]);
    let word = b.join(start);
    let sum = b.join(zero);
    b.turns(|b, name| {
        let f = b.read(word);
        let w = b.make(Op::Bits, Ty::U32, &[f]);
        let done = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[w, zero]);
        b.choose(done, |b| b.line(Stmt::Break(name)), |_| {});
        let less = b.make(Op::IntAdd, Ty::U32, &[w, all]);
        let rest = b.make(Op::And, Ty::U32, &[w, less]);
        let rest = b.make(Op::Bits, Ty::F32, &[rest]);
        b.line(Stmt::Set(word, rest));
        let s = b.read(sum);
        let s = b.make(Op::IntAdd, Ty::U32, &[s, one]);
        b.line(Stmt::Set(sum, s));
    });
    let s = b.read(sum);
    b.store(whole(out), bytes(None, 0), s);
    let p = b.finish();
    assert_eq!(loops(&p)[0].ends, By::Bits);
    assert_eq!(ran(&limited(&p), [0xF0F0, 0], vec![]), (9, vec![8, 0]));
}

/// `go = true; if more { if other { n = next; go = false } }; if go { n = k }`:
/// the count is set on every way, which only the flag tells. `lost`: one way
/// leaves the count to an unknown number.
#[test]
fn what_a_flag_says_goes_with_the_count() {
    let program = |bound: Option<u32>, lost: bool| {
        let (mut b, out, _) = begin();
        let [most, garbage] = [0, 1].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::U32));
        let most = bound.map_or(most, |k| b.u32(k));
        let (zero, one, seven) = (b.u32(0), b.u32(1), b.u32(7));
        let [yes, no] = [1, 0].map(|k| b.constant(Scalar::Bool, k));
        let (n, turns) = (b.join(zero), b.join(zero));
        let (go, now) = (b.join(yes), b.join(garbage));
        b.turns(|b, name| {
            let k = b.read(n);
            let next = b.make(Op::IntAdd, Ty::U32, &[k, one]);
            let done = b.make(Op::Compare(Compare::UnsignedLe), Ty::BOOL, &[most, k]);
            b.choose(done, |b| b.line(Stmt::Break(name)), |_| {});
            b.line(Stmt::Set(go, yes));
            b.line(Stmt::Set(now, garbage));
            let t = b.read(turns);
            let t = b.make(Op::IntAdd, Ty::U32, &[t, one]);
            b.line(Stmt::Set(turns, t));
            let other = b.make(Op::Compare(Compare::IntNe), Ty::BOOL, &[k, seven]);
            b.choose(
                other,
                |b| {
                    b.line(Stmt::Set(now, next));
                    b.line(Stmt::Set(go, no));
                },
                |_| {},
            );
            let ask = b.read(go);
            b.choose(ask, |b| if !lost { b.line(Stmt::Set(now, next)) }, |_| {});
            let k = b.read(now);
            b.line(Stmt::Set(n, k));
        });
        let t = b.read(turns);
        b.store(whole(out), bytes(None, 0), t);
        b.finish()
    };
    let p = program(Some(12), false);
    assert_eq!((loops(&p)[0].ends, loops(&p)[0].most), (By::Itself, 13));
    assert_eq!(ran(&limited(&p), [0; 2], vec![]).1[0], 12);
    assert_eq!(loops(&program(None, false))[0].ends, By::Count);
    assert_eq!(loops(&program(Some(12), true))[0].ends, By::Unknown);
}

/// A count from anywhere against a constant: only so many values go on.
#[test]
fn a_constant_bound_ends_a_count_from_anywhere() {
    use Compare::{IntNe, SignedLt, UnsignedLe, UnsignedLt};
    // Goes on while `count how bound`, or `bound how count`; the turns.
    let cases = [
        (UnsignedLt, 8, false, 1, Some(9)),
        (UnsignedLe, 8, false, 3, Some(4)),
        // The last 64 values, then round 2^32.
        (UnsignedLe, 0xffff_ffc0, true, 64, Some(2)),
        (UnsignedLt, 5, true, u32::MAX, None),
        (SignedLt, 8, false, 1, None),
        (SignedLt, 0x8000_0010, false, 1, Some(17)),
        // It may step over the only value that leaves.
        (IntNe, 6, false, 0x4000_0000, None),
    ];
    for (while_, bound, bound_first, step, turns) in cases {
        for start in [0, 5, 0x7fff_ffff, 0x8000_0002, 0xffff_ffc1, u32::MAX] {
            let count = Count { start: From::Read(start), bound: From::Constant(bound), while_, bound_first, step, ..UP };
            let p = count.program();
            let found = loops(&p)[0];
            assert_eq!((found.ends == By::Itself).then_some(found.most), turns, "{while_:?} {bound} {step}");
            if let Some(most) = turns {
                assert!(ran(&limited(&p), [start, 0], vec![]).0 <= most);
            }
        }
    }
}

/// Runs `p` for a wave of 64 lanes: the turns of its longest loop and the words
/// it wrote.
fn crowd(p: &Clean) -> Vec<u32> {
    let mut memory = Memory { buffers: vec![vec![0; 64], vec![0; 4]], root: vec![vec![0; 2]], ..Memory::default() };
    execute(p, [1; 3], &mut memory).unwrap();
    memory.buffers.swap_remove(0)
}

/// Each lane stores its turns at its own word.
fn for_each_lane(f: impl FnOnce(&mut Build, Value, Join)) -> Clean {
    let mut b = Build::new([64, 1, 1]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
    let me = b.input(Input::GroupIndex, Ty::U32);
    let (zero, two) = (b.u32(0), b.u32(2));
    let turns = b.join(zero);
    f(&mut b, me, turns);
    let t = b.read(turns);
    let at = b.make(Op::ShiftLeft, Ty::U32, &[me, two]);
    b.store(whole(out), bytes(at, 0), t);
    b.finish()
}

fn one_more(b: &mut Build, turns: Join) {
    let one = b.u32(1);
    let t = b.read(turns);
    let t = b.make(Op::IntAdd, Ty::U32, &[t, one]);
    b.line(Stmt::Set(turns, t));
}

/// One group of lanes with the same number a turn. `stale`: the lanes compare
/// another number than the one they take the first of.
#[test]
fn a_loop_that_one_lane_leaves_each_turn_ends() {
    let program = |stale: bool| {
        for_each_lane(|b, me, turns| {
            let three = b.u32(3);
            let group = b.make(Op::ShiftRight, Ty::U32, &[me, three]);
            b.turns(|b, name| {
                one_more(b, turns);
                let first = b.make(Op::FirstLane, Ty::U32, &[group]);
                let is = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[first, if stale { me } else { group }]);
                b.choose(is, |b| b.line(Stmt::Break(name)), |_| {});
            });
        })
    };
    let p = program(false);
    assert_eq!(loops(&p)[0].ends, By::Itself);
    assert_eq!(limited(&p), p);
    assert_eq!(crowd(&p), (0..64).map(|lane| lane / 8 + 1).collect::<Vec<_>>());
    assert_eq!(loops(&program(true))[0].ends, By::Unknown);
}

/// The next count is the first lane's plus one: this lane's too, where all begin
/// at one constant.
#[test]
fn a_count_of_the_first_lane_is_that_of_all() {
    let program = |together: bool| {
        for_each_lane(|b, me, turns| {
            let (zero, one, nine) = (b.u32(0), b.u32(1), b.u32(9));
            let n = b.join(if together { zero } else { me });
            b.turns(|b, name| {
                one_more(b, turns);
                let k = b.read(n);
                let first = b.make(Op::FirstLane, Ty::U32, &[k]);
                let done = b.make(Op::Compare(Compare::UnsignedLe), Ty::BOOL, &[nine, first]);
                b.choose(done, |b| b.line(Stmt::Break(name)), |_| {});
                let next = b.make(Op::IntAdd, Ty::U32, &[first, one]);
                b.line(Stmt::Set(n, next));
            });
        })
    };
    let p = program(true);
    assert_eq!((loops(&p)[0].ends, loops(&p)[0].most), (By::Itself, 10));
    assert_eq!(crowd(&limited(&p)), vec![10; 64]);
    assert_eq!(loops(&program(false))[0].ends, By::Unknown);
}

/// Nothing is left of a word that every turn shifts.
#[test]
fn a_word_that_every_turn_shifts_ends_the_loop() {
    use Compare::{IntEq, SignedLt, UnsignedLt};
    let program = |by: Op, how, bound: u32, both: bool| {
        let (mut b, out, _) = begin();
        let [start, odd] = [0, 1].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::U32));
        let (zero, one, bound) = (b.u32(0), b.u32(1), b.u32(bound));
        let (word, turns) = (b.join(start), b.join(zero));
        b.turns(|b, name| {
            one_more(b, turns);
            let w = b.read(word);
            let less = b.make(by, Ty::U32, &[w, one]);
            let done = b.make(Op::Compare(how), Ty::BOOL, &[less, bound]);
            b.line(Stmt::Set(word, less));
            b.choose(done, |b| b.line(Stmt::Break(name)), |_| {});
            if both {
                let back = b.make(Op::ShiftLeft, Ty::U32, &[w, one]);
                let up = b.less(zero, odd);
                b.choose(up, |b| b.line(Stmt::Set(word, back)), |_| {});
            }
        });
        let t = b.read(turns);
        b.store(whole(out), bytes(None, 0), t);
        b.finish()
    };
    let ends = |by, how, bound, both| loops(&program(by, how, bound, both))[0].ends;
    for (by, how, bound) in [(Op::ShiftRight, IntEq, 0), (Op::ShiftRight, UnsignedLt, 3), (Op::ShiftRightSigned, SignedLt, 1), (Op::ShiftLeft, IntEq, 0)] {
        let p = program(by, how, bound, false);
        assert_eq!(loops(&p)[0].ends, By::Itself, "{by:?}");
        for start in [0, 1, 1 << 31, u32::MAX] {
            let (turns, wrote) = ran(&limited(&p), [start, 0], vec![]);
            assert!(turns <= loops(&p)[0].most && turns == wrote[0], "{turns}");
        }
    }
    // The sign stays, and so does what goes both ways.
    assert_eq!(ends(Op::ShiftRightSigned, IntEq, 0, false), By::Unknown);
    assert_eq!(ends(Op::ShiftRight, IntEq, 0, true), By::Unknown);
}

/// A count that is asked beside a number no turn changes, as a float, or in
/// steps of a part: it goes its way to the bound, how far nobody can say.
#[test]
fn a_count_in_a_sum_or_as_a_float_is_a_count() {
    for form in 0..3 {
        let (mut b, out, _) = begin();
        let [bound, base] = [0, 1].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::U32));
        let (zero, one) = (b.u32(0), b.u32(1));
        let (none, tenth) = (b.f32(0.0), b.f32(0.25));
        let (n, x) = (b.join(zero), b.join(none));
        b.turns(|b, name| {
            let k = b.read(n);
            let next = b.make(Op::IntAdd, Ty::U32, &[k, one]);
            b.line(Stmt::Set(n, next));
            let limit = b.make(Op::UnsignedToFloat, Ty::F32, &[bound]);
            let done = match form {
                0 => {
                    let at = b.make(Op::IntAdd, Ty::U32, &[base, next]);
                    b.make(Op::Compare(Compare::UnsignedLe), Ty::BOOL, &[bound, at])
                }
                1 => {
                    let at = b.make(Op::UnsignedToFloat, Ty::F32, &[next]);
                    b.make(Op::Compare(Compare::FloatLe), Ty::BOOL, &[limit, at])
                }
                _ => {
                    let at = b.read(x);
                    let at = b.make(Op::FloatAdd, Ty::F32, &[at, tenth]);
                    b.line(Stmt::Set(x, at));
                    b.make(Op::Compare(Compare::FloatLe), Ty::BOOL, &[limit, at])
                }
            };
            b.choose(done, |b| b.line(Stmt::Break(name)), |_| {});
        });
        let k = b.read(n);
        b.store(whole(out), bytes(None, 0), k);
        let p = b.finish();
        assert_eq!(loops(&p)[0].ends, By::Count, "form {form}");
        let held = limited(&p);
        assert!(counts(&held, &p), "the bound cannot hold the limit");
        assert!(ended(&held).is_ok());
        assert_eq!(ran(&held, [9, 4], vec![]).1[0], [5, 9, 36][form]);
    }
}

/// `if x == x { break }`: some compilers write a block that is left early so.
#[test]
fn a_loop_that_asks_a_value_for_itself_has_one_turn() {
    for (how, turns) in [(Compare::IntEq, Some(1)), (Compare::UnsignedLe, Some(1)), (Compare::IntNe, None)] {
        let (mut b, _, _) = begin();
        let x = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32);
        b.turns(|b, name| {
            let same = b.make(Op::Compare(how), Ty::BOOL, &[x, x]);
            b.choose(same, |b| b.line(Stmt::Break(name)), |_| {});
        });
        let p = b.finish();
        assert_eq!((loops(&p)[0].ends == By::Itself).then_some(loops(&p)[0].most), turns);
        assert_eq!(limited(&p) == p, turns.is_some());
    }
}

/// All lanes turn until none is left: each turn those are done that have the
/// number of the first one that is not. `early`: the first of all lanes is
/// taken, done or not, which may be a lane that is done for ever.
#[test]
fn a_loop_for_all_lanes_ends_when_each_had_its_turn() {
    let program = |early: bool| {
        for_each_lane(|b, me, turns| {
            let (zero, one, four) = (b.u32(0), b.u32(1), b.u32(4));
            let group = b.make(Op::ShiftRight, Ty::U32, &[me, four]);
            let left = b.join(one);
            b.turns(|b, name| {
                one_more(b, turns);
                let l = b.read(left);
                let waits = b.make(Op::Compare(Compare::IntNe), Ty::BOOL, &[l, zero]);
                b.line(Stmt::Set(left, zero));
                let of_all = early.then(|| b.make(Op::FirstLane, Ty::U32, &[group]));
                b.choose(
                    waits,
                    |b| {
                        let first = of_all.unwrap_or_else(|| b.make(Op::FirstLane, Ty::U32, &[group]));
                        let mine = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[first, group]);
                        let done = b.make(Op::Select, Ty::U32, &[mine, one, zero]);
                        let not = b.make(Op::Xor, Ty::U32, &[one, done]);
                        b.line(Stmt::Set(left, not));
                    },
                    |_| {},
                );
                let l = b.read(left);
                let mine = b.make(Op::Compare(Compare::IntNe), Ty::BOOL, &[l, zero]);
                let any = b.make(Op::AnyLane, Ty::BOOL, &[mine]);
                b.choose(any, |_| {}, |b| b.line(Stmt::Break(name)));
            });
        })
    };
    let p = program(false);
    assert_eq!(loops(&p)[0].ends, By::Itself);
    assert_eq!(limited(&p), p);
    assert_eq!(crowd(&p), vec![4; 64]);
    assert_eq!(loops(&program(true))[0].ends, By::Unknown);
}
