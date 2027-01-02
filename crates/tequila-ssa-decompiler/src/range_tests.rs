use super::*;
use crate::build::{Build, bytes, whole};
use crate::clean::{Bound, Class, Def, Scalar, Shape, Ty, check};
use crate::edit::{Edit, each_line as each_line_to_change};
use crate::run::{Memory, run};
use crate::write::pc_forms::group_memory;

const SIDE: u32 = 8;

/// A group of 8 by 8 cells of one word, that stores for each thread the cell
/// `at` gives the byte of. The answers are those of the program as it was, and
/// no read is outside; how many are compared with the end.
fn compared(at: impl Fn(&mut Build, [Value; 3]) -> (Value, Value, u32)) -> usize {
    let mut b = Build::new([SIDE, SIDE, 1]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
    b.p.group_bytes = 4 * SIDE * SIDE;
    let [x, y] = [0, 1].map(|n| b.input(Input::ThreadInGroup(n), Ty::U32));
    let thread = b.input(Input::GroupIndex, Ty::U32);
    let four = b.u32(4);
    let own = b.make(Op::IntMul, Ty::U32, &[thread, four]);
    let cell = b.make(Op::IntAdd, Ty::U32, &[thread, four]);
    b.store(None, bytes(own, 0), cell);
    b.effect(Op::GroupBarrier { meets: true });
    let (when, place, fixed) = at(&mut b, [x, y, own]);
    b.choose(
        when,
        |b| {
            let r = b.load(None, bytes(place, fixed), Ty::U32);
            b.store(whole(out), bytes(own, 0), r);
        },
        |_| {},
    );
    let before = b.finish();
    let compares = |p: &Clean| p.values.iter().filter(|d| matches!(d.op, Op::Compare(Compare::UnsignedLt))).count();
    let mut after = before.clone();
    group_memory(&mut after, None);
    check::check(&after).unwrap();
    let room = (SIDE * SIDE) as usize;
    let answers = [(&before, false), (&after, true)].map(|(p, held)| {
        let mut memory = Memory { buffers: vec![vec![0; room]], group_is_held: held, ..Memory::default() };
        run(p, [1; 3], &mut memory).unwrap();
        memory.buffers.remove(0)
    });
    assert_eq!(answers[0], answers[1]);
    compares(&after) - compares(&before)
}

fn compare(b: &mut Build, how: Compare, x: Value, k: u32) -> Value {
    let k = b.u32(k);
    b.make(Op::Compare(how), Ty::BOOL, &[x, k])
}

/// The four neighbours of a cell behind the author's questions.
#[test]
fn a_neighbour_that_was_asked_for_is_inside() {
    let last = SIDE - 1;
    let row = 4 * SIDE;
    // The coordinate, the question, and the step to the neighbour.
    let sides = [
        (1, Compare::IntNe, 0, row.wrapping_neg()),
        (1, Compare::UnsignedLt, last, row),
        (1, Compare::SignedLt, last, row),
        (1, Compare::IntNe, last, row),
    ];
    for (axis, how, k, step) in sides {
        let asked = |fixed: bool| {
            compared(|b, of| {
                let when = compare(b, how, of[axis], k);
                if fixed {
                    return (when, of[2], step);
                }
                let step = b.u32(step);
                (when, b.make(Op::IntAdd, Ty::U32, &[of[2], step]), 0)
            })
        };
        assert_eq!([asked(true), asked(false)], [0, 0], "{how:?} {k}");
        // The other coordinate says nothing of it.
        let other = compared(|b, of| (compare(b, how, of[1 - axis], k), of[2], step));
        assert_eq!(other, 1, "{how:?} {k}");
    }
}

/// Every question with every bound, one way and the other, with sums, products
/// and shifts on the way: none makes a read go outside.
#[test]
fn no_question_says_too_much() {
    use Compare::*;
    let mut proved = 0;
    for how in [IntEq, IntNe, UnsignedLt, UnsignedLe, SignedLt, SignedLe] {
        for k in [0, 1, 3, 6, 7, 8, u32::MAX] {
            for turned in [false, true] {
                for not in [false, true] {
                    for (row, column) in [(0, 0), (1, 0), (u32::MAX, 0), (0, 1), (0, u32::MAX), (2, 3)] {
                        proved += usize::from(0 == compared(|b, [x, y, _]| {
                            let bound = b.u32(k);
                            let args = if turned { [bound, y] } else { [y, bound] };
                            let mut when = b.make(Op::Compare(how), Ty::BOOL, &args);
                            if not {
                                when = b.make(Op::BoolNot, Ty::BOOL, &[when]);
                            }
                            let [row, column, three, four] = [row, column, 3, 4].map(|k| b.u32(k));
                            let y = b.make(Op::IntAdd, Ty::U32, &[y, row]);
                            let rows = b.make(Op::ShiftLeft, Ty::U32, &[y, three]);
                            let x = b.make(Op::IntAdd, Ty::U32, &[x, column]);
                            let cell = b.make(Op::IntAdd, Ty::U32, &[rows, x]);
                            (when, b.make(Op::IntMul, Ty::U32, &[cell, four]), 0)
                        }));
                    }
                }
            }
        }
    }
    assert!(proved > 200, "{proved}");
}

/// Two questions in one, and one that is answered by leaving.
#[test]
fn questions_add_up() {
    let both = |of: Op| {
        compared(|b, [x, y, own]| {
            let [a, c] = [x, y].map(|v| compare(b, Compare::IntNe, v, 0));
            let step = b.u32(4 * SIDE + 4);
            (b.make(of, Ty::BOOL, &[a, c]), b.make(Op::IntSub, Ty::U32, &[own, step]), 0)
        })
    };
    assert_eq!([both(Op::BoolAnd), both(Op::BoolOr)], [0, 1]);

    let mut b = Build::new([SIDE, SIDE, 1]);
    b.p.group_bytes = 4 * SIDE * SIDE;
    let y = b.input(Input::ThreadInGroup(1), Ty::U32);
    let thread = b.input(Input::GroupIndex, Ty::U32);
    let four = b.u32(4);
    let own = b.make(Op::IntMul, Ty::U32, &[thread, four]);
    let first = compare(&mut b, Compare::IntEq, y, 0);
    b.choose(first, |b| b.line(Stmt::Return), |_| {});
    let r = b.load(None, bytes(own, (4 * SIDE).wrapping_neg()), Ty::U32);
    assert_eq!(group_addresses(&b.finish())[&r].span, (i64::from(4 * SIDE), i64::from(4 * (SIDE * SIDE - 1))));
}

/// Compares with the end for the two accesses of [`counted`].
const COMPARED: usize = 2;
/// The turns after which a loop here leaves whatever its count says.
const ENOUGH: u32 = 20;

/// What a loop of [`counted`] is made with.
struct Counter {
    j: Join,
    /// This many turns were begun, this one too.
    turn: Value,
    name: Loop,
    /// The first root constant.
    given: Value,
    /// Another place, which holds 0 before the loop.
    also: Join,
    seven: Value,
    eight: Value,
    nine: Value,
}

impl Counter {
    fn step(&self, b: &mut Build, by: u32) -> Value {
        let (i, by) = (b.read(self.j), b.u32(by));
        let next = b.make(Op::IntAdd, Ty::U32, &[i, by]);
        b.line(Stmt::Set(self.j, next));
        next
    }

    /// Leaves where `x` against `k` is `answer`.
    fn leave(&self, b: &mut Build, how: Compare, x: Value, k: u32, answer: bool) {
        let when = compare(b, how, x, k);
        self.leave_if(b, when, answer);
    }

    fn leave_if(&self, b: &mut Build, when: Value, answer: bool) {
        let leave = |b: &mut Build| b.line(Stmt::Break(self.name));
        if answer { b.choose(when, leave, |_| {}) } else { b.choose(when, |_| {}, leave) }
    }

    /// As a limit of ours does it: no end of the title's.
    fn enough(&self, b: &mut Build) {
        self.leave(b, Compare::UnsignedLt, self.turn, ENOUGH, false);
    }
}

/// Reads and writes the cell `i + fixed` of `cells`.
fn touch(b: &mut Build, sum: Join, i: Value, fixed: u32) {
    let four = b.u32(4);
    let at = b.make(Op::IntMul, Ty::U32, &[i, four]);
    let r = b.load(None, bytes(at, fixed.wrapping_mul(4)), Ty::U32);
    let old = b.read(sum);
    let new = b.make(Op::IntAdd, Ty::U32, &[old, r]);
    b.line(Stmt::Set(sum, new));
    let own = b.make(Op::IntAdd, Ty::U32, &[new, i]);
    b.store(None, bytes(at, fixed.wrapping_mul(4)), own);
}

/// The index a thread makes of its coordinates, up to the last cell, and `k`
/// cells on: how many compares each has. One cell past the end is one.
fn reached(index: impl Fn(&mut Build, [Value; 2]) -> Value) -> [usize; 2] {
    [0, 1].map(|k| {
        compared(|b, [x, y, _]| {
            let (index, k, four) = (index(b, [x, y]), b.u32(k), b.u32(4));
            let cell = b.make(Op::IntAdd, Ty::U32, &[index, k]);
            let (yes, at) = (b.constant(Scalar::Bool, 1), b.make(Op::IntMul, Ty::U32, &[cell, four]));
            (yes, at, 0)
        })
    })
}

/// Row and column, each held by the author between 0 and 7, whatever they were.
#[test]
fn a_coordinate_held_between_two_numbers_is_inside() {
    let index = |b: &mut Build, of: [Value; 2]| {
        let [zero, three, last, five] = [0, 3, SIDE - 1, 5].map(|k| b.u32(k));
        let [x, y] = of.map(|v| {
            let moved = b.make(Op::IntMul, Ty::U32, &[v, five]);
            let moved = b.make(Op::IntSub, Ty::U32, &[moved, five]);
            let above = b.make(Op::SignedMax, Ty::U32, &[moved, zero]);
            b.make(Op::SignedMin, Ty::U32, &[above, last])
        });
        let row = b.make(Op::ShiftLeft, Ty::U32, &[y, three]);
        b.make(Op::IntAdd, Ty::U32, &[row, x])
    };
    assert_eq!(reached(index), [0, 1]);
}

/// The number of the thread less that of the group's first one, taken in parts.
#[test]
fn a_thread_less_its_group_is_the_thread_in_it() {
    let index = |b: &mut Build, _: [Value; 2]| {
        let [three, two] = [3, 2].map(|k| b.u32(k));
        let [x, y] = [0, 1].map(|n| {
            let [thread, group] = [Input::DispatchThread(n), Input::GroupId(n)].map(|i| b.input(i, Ty::U32));
            let first = b.make(Op::ShiftLeft, Ty::U32, &[group, three]);
            let on = b.make(Op::IntAdd, Ty::U32, &[thread, two]);
            let from = b.make(Op::IntSub, Ty::U32, &[on, first]);
            b.make(Op::IntSub, Ty::U32, &[from, two])
        });
        let row = b.make(Op::ShiftLeft, Ty::U32, &[y, three]);
        b.make(Op::IntAdd, Ty::U32, &[row, x])
    };
    assert_eq!(reached(index), [0, 1]);
    // Of another axis, or with groups of another size, it says nothing.
    for (axis, by) in [(1, 3), (0, 2)] {
        let other = |b: &mut Build, _: [Value; 2]| {
            let by = b.u32(by);
            let [thread, group] = [Input::DispatchThread(0), Input::GroupId(axis)].map(|i| b.input(i, Ty::U32));
            let first = b.make(Op::ShiftLeft, Ty::U32, &[group, by]);
            b.make(Op::IntSub, Ty::U32, &[thread, first])
        };
        assert_eq!(reached(other)[0], 1, "{axis} {by}");
    }
}

/// `(int)((float)x + 1.0) - 1`, and what is no whole number on the way.
#[test]
fn a_whole_number_that_was_a_float_is_inside() {
    let moved = |by: f32| {
        move |b: &mut Build, of: [Value; 2]| {
            let [three, one] = [3, 1].map(|k| b.u32(k));
            let by = b.f32(by);
            let [x, y] = of.map(|v| {
                let float = b.make(Op::SignedToFloat, Ty::F32, &[v]);
                let on = b.make(Op::FloatAdd, Ty::F32, &[float, by]);
                let whole = b.make(Op::FloatToSigned, Ty::U32, &[on]);
                b.make(Op::IntSub, Ty::U32, &[whole, one])
            });
            let row = b.make(Op::ShiftLeft, Ty::U32, &[y, three]);
            b.make(Op::IntAdd, Ty::U32, &[row, x])
        }
    };
    assert_eq!(reached(moved(1.0)), [0, 1]);
    // Cut towards 0, and up to 1 less than the next.
    assert_eq!(reached(moved(1.96875)), [0, 1]);
    assert_eq!(reached(moved(2.0))[0], 1);
    assert_eq!(reached(moved(0.96875))[0], 1);
}

/// What is added and taken away again, and a mask that all its bits pass.
#[test]
fn a_sum_is_worth_what_is_left_of_it() {
    let index = |b: &mut Build, [x, y]: [Value; 2]| {
        let [one, two, three, low] = [1, 2, 3, 0xFF_FFFF].map(|k| b.u32(k));
        // `y * 32 - y * 16`, then half of it.
        let [y4, y2] = [two, one].map(|k| b.make(Op::ShiftLeft, Ty::U32, &[y, k]));
        let y2 = b.make(Op::IntSub, Ty::U32, &[y4, y2]);
        let row = b.make(Op::ShiftLeft, Ty::U32, &[y2, two]);
        let much = b.make(Op::IntAdd, Ty::U32, &[row, x]);
        let much = b.make(Op::And, Ty::U32, &[much, low]);
        let more = b.make(Op::ShiftLeft, Ty::U32, &[x, three]);
        let sum = b.make(Op::IntAdd, Ty::U32, &[much, more]);
        b.make(Op::IntSub, Ty::U32, &[sum, more])
    };
    assert_eq!(reached(index), [0, 1]);
}

/// Two halves of the memory that change their parts each turn, and the width of
/// a butterfly that doubles with it.
#[test]
fn halves_that_are_handed_round_stay_inside() {
    let turn = |turns: u32| {
        move |b: &mut Build, c: &Counter, sum: Join| {
            let [one, two, turns] = [1, 2, turns].map(|k| b.u32(k));
            let turn = b.make(Op::IntSub, Ty::U32, &[c.turn, one]);
            let (own, other) = (b.read(c.j), b.read(c.also));
            let width = b.make(Op::ShiftLeft, Ty::U32, &[two, turn]);
            let half = b.make(Op::ShiftRight, Ty::U32, &[width, one]);
            for base in [own, other] {
                let row = b.make(Op::ShiftLeft, Ty::U32, &[base, two]);
                let cell = b.make(Op::IntAdd, Ty::U32, &[row, half]);
                touch(b, sum, cell, 0);
            }
            b.line(Stmt::Set(c.j, other));
            b.line(Stmt::Set(c.also, own));
            let over = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[c.turn, turns]);
            b.choose(over, |b| b.line(Stmt::Break(c.name)), |_| {});
        }
    };
    // Rows 0 and 1 of 4 cells, up to 4 cells on: a read and a write of each.
    assert_eq!(counted(9, 1, 0, turn(3)), 0);
    assert_eq!(counted(8, 1, 0, turn(3)), 4);
    assert_eq!(counted(9, 2, 0, turn(3)), 4);
    assert_eq!(counted(9, 1, 0, turn(4)), 4);
}

/// An element of three words at a place only a loop knows: the words share one
/// end, and with it one compare, if no product went round 2^32 on the way.
#[test]
fn an_element_of_a_place_in_a_loop_has_one_end() {
    let compares = |all: bool| {
        let mut b = Build::new([1; 3]);
        b.p.group_bytes = 12 * 128;
        let given = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32);
        let [zero, one, two, three, low] = [0, 1, 2, 3, 0xFFFF].map(|k| b.u32(k));
        let given = if all { given } else { b.make(Op::And, Ty::U32, &[given, low]) };
        let [i, turns] = [zero; 2].map(|k| b.join(k));
        b.turns(|b, name| {
            let (at, turn) = (b.read(i), b.read(turns));
            let [eight, four] = [three, two].map(|k| b.make(Op::ShiftLeft, Ty::U32, &[at, k]));
            let place = b.make(Op::IntAdd, Ty::U32, &[eight, four]);
            b.load(None, bytes(place, 0), Ty::of(Scalar::U32, 3));
            b.line(Stmt::Set(i, given));
            let turn = b.make(Op::IntAdd, Ty::U32, &[turn, one]);
            b.line(Stmt::Set(turns, turn));
            let over = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[turn, three]);
            b.choose(over, |b| b.line(Stmt::Break(name)), |_| {});
        });
        let p = b.finish();
        let spans = group_addresses(&p);
        spans.values().map(|k| k.step).collect::<Vec<_>>()
    };
    assert_eq!([compares(false), compares(true)], [[12], [1]]);
}

/// How many accesses of a loop over `cells` words are compared with the end.
/// Its counter starts at `start`; `turn` makes one turn. The held program
/// answers as the first one does, and no access of it is outside.
fn counted(cells: u32, start: u32, given: u32, turn: impl FnOnce(&mut Build, &Counter, Join)) -> usize {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
    b.p.group_bytes = 4 * cells;
    let given_word = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32);
    let (zero, one, start) = (b.u32(0), b.u32(1), b.u32(start));
    let [sum, turns, also, j] = [zero, zero, zero, start].map(|k| b.join(k));
    let [seven, eight, nine] = [7, 8, 9].map(|k| b.u32(k));
    b.turns(|b, name| {
        let begun = b.read(turns);
        let begun = b.make(Op::IntAdd, Ty::U32, &[begun, one]);
        b.line(Stmt::Set(turns, begun));
        turn(b, &Counter { j, turn: begun, name, given: given_word, also, seven, eight, nine }, sum);
    });
    let sum = b.read(sum);
    b.store(whole(out), bytes(None, 0), sum);
    let before = b.finish();
    let compares = |p: &Clean| p.values.iter().filter(|d| matches!(d.op, Op::Compare(Compare::UnsignedLt))).count();
    let mut after = before.clone();
    group_memory(&mut after, None);
    check::check(&after).unwrap();
    let answers = [(&before, false), (&after, true)].map(|(p, held)| {
        let root = vec![vec![given]];
        let mut memory = Memory { buffers: vec![vec![0]], root, group_is_held: held, ..Memory::default() };
        run(p, [1; 3], &mut memory).unwrap();
        memory.buffers.remove(0)
    });
    assert_eq!(answers[0], answers[1]);
    compares(&after) - compares(&before)
}

/// The loops an author writes over all of an array. One cell less and each
/// access has its compare again.
#[test]
fn a_counter_with_an_end_is_inside() {
    type Turn = fn(&mut Build, &Counter, Join);
    let head: Turn = |b, c, sum| {
        let i = b.read(c.j);
        c.leave(b, Compare::UnsignedLt, i, 8, false);
        touch(b, sum, i, 0);
        c.step(b, 1);
    };
    let foot: Turn = |b, c, sum| {
        let i = b.read(c.j);
        touch(b, sum, i, 0);
        let next = c.step(b, 1);
        c.leave(b, Compare::SignedLt, next, 8, false);
    };
    let old: Turn = |b, c, sum| {
        let i = b.read(c.j);
        touch(b, sum, i, 0);
        c.leave(b, Compare::IntEq, i, 7, true);
        c.step(b, 1);
    };
    let fours: Turn = |b, c, sum| {
        let i = b.read(c.j);
        touch(b, sum, i, 3);
        let next = c.step(b, 4);
        c.leave(b, Compare::IntEq, next, 8, true);
    };
    let down: Turn = |b, c, sum| {
        let i = b.read(c.j);
        touch(b, sum, i, 0);
        c.leave(b, Compare::IntNe, i, 0, false);
        c.step(b, u32::MAX);
    };
    // Every way to the next turn asks.
    let two_ways: Turn = |b, c, sum| {
        let i = b.read(c.j);
        touch(b, sum, i, 0);
        let odd = compare(b, Compare::IntEq, c.given, 1);
        b.choose(
            odd,
            |b| {
                let next = c.step(b, 1);
                c.leave(b, Compare::UnsignedLe, next, 7, false);
                b.line(Stmt::Continue(c.name));
            },
            |_| {},
        );
        let next = c.step(b, 2);
        c.leave(b, Compare::UnsignedLt, next, 8, false);
    };
    // A loop inside that goes on from the count of the outer one.
    let nested: Turn = |b, c, sum| {
        let i = b.read(c.j);
        let k = b.join(i);
        b.turns(|b, name| {
            let inner = Counter { j: k, name, ..*c };
            let i = b.read(k);
            touch(b, sum, i, 0);
            let next = inner.step(b, 1);
            inner.leave(b, Compare::IntEq, next, 8, true);
        });
        let next = c.step(b, 1);
        c.leave(b, Compare::IntEq, next, 8, true);
    };
    let signed_down: Turn = |b, c, sum| {
        let i = b.read(c.j);
        touch(b, sum, i, 0);
        let next = c.step(b, u32::MAX);
        c.leave(b, Compare::SignedLt, next, 0, true);
    };
    // The cells round one: the count begins at -1.
    let round_one: Turn = |b, c, sum| {
        let i = b.read(c.j);
        let six = b.u32(6);
        let at = b.make(Op::IntAdd, Ty::U32, &[six, i]);
        touch(b, sum, at, 0);
        let next = c.step(b, 1);
        c.leave(b, Compare::IntEq, next, 2, true);
    };
    // One turn for each 64 lanes: the last count is above the bound by 64.
    let back: Turn = |b, c, sum| {
        let i = b.read(c.j);
        touch(b, sum, i, 0);
        let far = b.u32(8u32.wrapping_neg());
        let before = b.make(Op::IntAdd, Ty::U32, &[i, far]);
        b.line(Stmt::Set(c.j, i));
        c.leave(b, Compare::UnsignedLt, before, 8u32.wrapping_neg(), true);
        c.step(b, 1);
        c.enough(b);
        let same = b.make(Op::IntAdd, Ty::U32, &[before, c.eight]);
        b.line(Stmt::Set(c.j, same));
    };
    // The index is made of the count of the turn before.
    let derived: Turn = |b, c, sum| {
        let i = b.read(c.j);
        let [zero, two, four] = [0, 2, 4].map(|k| b.u32(k));
        let first = compare(b, Compare::UnsignedLe, c.turn, 1);
        b.choose(first, |b| b.line(Stmt::Set(c.also, zero)), |_| {});
        let of = b.read(c.also);
        touch(b, sum, of, 0);
        let next = c.step(b, 1);
        c.leave(b, Compare::IntEq, next, 3, true);
        let twice = b.make(Op::IntMul, Ty::U32, &[i, two]);
        let more = b.make(Op::IntAdd, Ty::U32, &[twice, four]);
        let more = b.make(Op::IntAdd, Ty::U32, &[more, c.given]);
        let more = b.make(Op::UnsignedMin, Ty::U32, &[more, c.seven]);
        b.line(Stmt::Set(c.also, more));
    };
    // A row and a column of one number, the way the console's compiler writes
    // the rest: `x - ((x / 3 << 1) + x / 3)`.
    let rows: Turn = |b, c, sum| {
        let i = b.read(c.j);
        let [one, three] = [1, 3].map(|k| b.u32(k));
        let row = b.make(Op::UnsignedDiv, Ty::U32, &[i, three]);
        let twice = b.make(Op::ShiftLeft, Ty::U32, &[row, one]);
        let taken = b.make(Op::IntAdd, Ty::U32, &[twice, row]);
        let column = b.make(Op::IntSub, Ty::U32, &[i, taken]);
        let columns = b.make(Op::IntMul, Ty::U32, &[column, three]);
        let cell = b.make(Op::IntAdd, Ty::U32, &[columns, row]);
        touch(b, sum, cell, 0);
        let next = c.step(b, 1);
        c.leave(b, Compare::UnsignedLt, next, 6, false);
    };
    // The bound is read at run time and held by the author.
    let least: Turn = |b, c, sum| {
        let i = b.read(c.j);
        touch(b, sum, i, 0);
        let next = c.step(b, 1);
        let many = b.make(Op::IntMul, Ty::U32, &[c.given, c.nine]);
        let bound = b.make(Op::UnsignedMin, Ty::U32, &[many, c.eight]);
        let on = b.make(Op::Compare(Compare::UnsignedLt), Ty::BOOL, &[next, bound]);
        c.leave_if(b, on, false);
    };
    let loops = [
        (0, head),
        (0, foot),
        (0, old),
        (0, fours),
        (7, down),
        (0, two_ways),
        (0, nested),
        (7, signed_down),
        (u32::MAX, round_one),
        (7, back),
        (0, derived),
        (0, rows),
        (0, least),
    ];
    for (n, (start, turn)) in loops.into_iter().enumerate() {
        for given in [0, 1] {
            assert_eq!([8, 7].map(|cells| counted(cells, start, given, turn)), [0, COMPARED], "loop {n}");
        }
    }
}

/// Each of these comes to a cell that is not there, or could: the count has no
/// end that holds on every way.
#[test]
fn a_counter_without_an_end_is_compared() {
    type Turn = fn(&mut Build, &Counter, Join);
    // Over the end by one step, and round through 2^32.
    let jumps_over: Turn = |b, c, sum| {
        let i = b.read(c.j);
        touch(b, sum, i, 0);
        c.enough(b);
        let next = c.step(b, 3);
        c.leave(b, Compare::IntEq, next, 8, true);
    };
    let wraps: Turn = |b, c, sum| {
        let i = b.read(c.j);
        touch(b, sum, i, 0);
        c.enough(b);
        let next = c.step(b, u32::MAX);
        c.leave(b, Compare::SignedLt, next, 8, false);
    };
    // Changed again behind the question.
    let changed: Turn = |b, c, sum| {
        let i = b.read(c.j);
        touch(b, sum, i, 0);
        c.enough(b);
        let next = c.step(b, 1);
        c.leave(b, Compare::UnsignedLt, next, 8, false);
        c.step(b, 1);
    };
    let from_outside: Turn = |b, c, sum| {
        let i = b.read(c.j);
        touch(b, sum, i, 0);
        c.enough(b);
        let next = c.step(b, 1);
        c.leave(b, Compare::UnsignedLt, next, 8, false);
        b.line(Stmt::Set(c.j, c.given));
    };
    // By one way to the next turn nobody asks.
    let goes_past: Turn = |b, c, sum| {
        let i = b.read(c.j);
        touch(b, sum, i, 0);
        c.enough(b);
        let next = c.step(b, 1);
        let past = compare(b, Compare::IntEq, c.given, 9);
        b.choose(past, |b| b.line(Stmt::Continue(c.name)), |_| {});
        c.leave(b, Compare::UnsignedLt, next, 8, false);
    };
    let asked_in_an_arm: Turn = |b, c, sum| {
        let i = b.read(c.j);
        touch(b, sum, i, 0);
        c.enough(b);
        let next = c.step(b, 1);
        let asks = compare(b, Compare::IntNe, c.given, 9);
        b.choose(asks, |b| c.leave(b, Compare::UnsignedLt, next, 8, false), |_| {});
    };
    // A loop inside goes on with the same count.
    let changed_inside: Turn = |b, c, sum| {
        let i = b.read(c.j);
        touch(b, sum, i, 0);
        c.enough(b);
        let next = c.step(b, 1);
        c.leave(b, Compare::UnsignedLt, next, 8, false);
        b.turns(|b, name| {
            let inner = Counter { name, ..*c };
            let next = inner.step(b, 1);
            inner.leave(b, Compare::UnsignedLt, next, 12, false);
        });
    };
    // The limit of ours alone, and in a bound that is read at run time.
    let ours: Turn = |b, c, sum| {
        let i = b.read(c.j);
        touch(b, sum, i, 0);
        c.enough(b);
        c.step(b, 1);
    };
    let ours_in_the_bound: Turn = |b, c, sum| {
        let i = b.read(c.j);
        touch(b, sum, i, 0);
        let next = c.step(b, 1);
        let most = b.u32(super::OURS + 1);
        let bound = b.make(Op::UnsignedMin, Ty::U32, &[c.given, most]);
        let on = b.make(Op::Compare(Compare::UnsignedLt), Ty::BOOL, &[next, bound]);
        c.leave_if(b, on, false);
    };
    // Another way brings a number that no step comes to.
    let off_the_steps: Turn = |b, c, sum| {
        let i = b.read(c.j);
        touch(b, sum, i, 3);
        c.enough(b);
        let other = compare(b, Compare::IntEq, c.given, 9);
        let five = b.u32(5);
        b.choose(
            other,
            |b| {
                b.line(Stmt::Set(c.j, five));
                b.line(Stmt::Continue(c.name));
            },
            |_| {},
        );
        let next = c.step(b, 4);
        c.leave(b, Compare::IntEq, next, 8, true);
    };
    let loops = [
        jumps_over,
        wraps,
        changed,
        from_outside,
        goes_past,
        asked_in_an_arm,
        changed_inside,
        ours,
        ours_in_the_bound,
        off_the_steps,
    ];
    for (n, turn) in loops.into_iter().enumerate() {
        for given in [0, 9, u32::MAX] {
            assert_eq!(counted(8, 0, given, turn), COMPARED, "loop {n}");
        }
    }
    // The loop inside brings 12.
    assert_eq!(counted(12, 0, 0, changed_inside), COMPARED);
    // Where the array has a cell for each turn ours allows, it still is no end.
    assert_eq!(counted(ENOUGH, 0, u32::MAX, ours), COMPARED);
    assert_eq!(counted(super::OURS + 1, 0, u32::MAX, ours_in_the_bound), COMPARED);
}

/// `i - i / 3 * by` of six numbers, in three cells: the rest of the division,
/// or not.
#[test]
fn a_rest_is_of_one_divisor() {
    let compared = |how: Op, start: u32, by: u32| {
        counted(3, start, 0, |b, c, sum| {
            let i = b.read(c.j);
            let [three, by] = [3, by].map(|k| b.u32(k));
            let row = b.make(how, Ty::U32, &[i, three]);
            let taken = b.make(Op::IntMul, Ty::U32, &[row, by]);
            let rest = b.make(Op::IntSub, Ty::U32, &[i, taken]);
            touch(b, sum, rest, 0);
            let next = c.step(b, 1);
            c.leave(b, Compare::IntEq, next, 6, true);
        })
    };
    for how in [Op::UnsignedDiv, Op::SignedDiv] {
        assert_eq!([3, 2].map(|by| compared(how, 0, by)), [0, COMPARED], "{how:?}");
    }
    // The rest of a number below 0 is below 0.
    assert_eq!([Op::UnsignedDiv, Op::SignedDiv].map(|how| compared(how, -2i32 as u32, 3)), [0, COMPARED]);
}

/// The lane that leaves a loop is the one the question did not hold for.
#[test]
fn what_a_loop_asked_is_not_known_behind_it() {
    let compared = |far: u32| {
        counted(8, 0, 1, |b, c, sum| {
            let near = compare(b, Compare::IntEq, c.given, 0);
            let [two, far, five] = [2, far, 5].map(|k| b.u32(k));
            let k = b.join(two);
            b.choose(near, |_| {}, |b| b.line(Stmt::Set(k, far)));
            b.turns(|b, name| {
                let inner = Counter { name, ..*c };
                let first = compare(b, Compare::IntNe, c.given, 5);
                b.choose(
                    first,
                    |b| {
                        let v = b.read(k);
                        let on = b.make(Op::Compare(Compare::UnsignedLt), Ty::BOOL, &[v, five]);
                        inner.leave_if(b, on, false);
                    },
                    |b| b.line(Stmt::Break(name)),
                );
                c.enough(b);
            });
            let v = b.read(k);
            touch(b, sum, v, 0);
            b.line(Stmt::Break(c.name));
        })
    };
    assert_eq!([7, 10].map(compared), [0, COMPARED]);
}

/// Every start, step, question and bound, asked at the head or at the foot of
/// the turn, of the count or of the next one: what is taken for inside is.
#[test]
fn no_counter_is_trusted_too_far() {
    use Compare::*;
    let asks = |how, a: u32, b: u32| match how {
        IntEq => a == b,
        IntNe => a != b,
        UnsignedLt => a < b,
        UnsignedLe => a <= b,
        SignedLt => (a as i32) < b as i32,
        _ => a as i32 <= b as i32,
    };
    // Of the loops with a second turn that stay inside and end by themselves.
    let (mut proved, mut inside) = (0, 0);
    for how in [IntEq, IntNe, UnsignedLt, UnsignedLe, SignedLt, SignedLe] {
        for start in [0, 1, 6, 7, u32::MAX] {
            for step in [1, 2, 3, 4, u32::MAX, u32::MAX - 1, 1 << 31] {
                for k in [0, 1, 7, 8, u32::MAX] {
                    for (at_head, next, answer) in (0..8).map(|n| (n & 1 != 0, n & 2 != 0, n & 4 != 0)) {
                        let leaves = |i: u32| asks(how, if next { i.wrapping_add(step) } else { i }, k) == answer;
                        let counts = (0..ENOUGH - 1).map(|n| start.wrapping_add(step.wrapping_mul(n)));
                        let end = counts.clone().position(leaves);
                        let mut touched = counts.take(end.map_or(0, |end| end + usize::from(!at_head)));
                        let stays = end.is_some_and(|end| end > 0) && touched.all(|i| i < 8);
                        let compared = counted(8, start, 0, |b, c, sum| {
                            let i = b.read(c.j);
                            let by = b.u32(step);
                            let after = b.make(Op::IntAdd, Ty::U32, &[i, by]);
                            let asked = if next { after } else { i };
                            c.enough(b);
                            if at_head {
                                c.leave(b, how, asked, k, answer);
                            }
                            touch(b, sum, i, 0);
                            if !at_head {
                                c.leave(b, how, asked, k, answer);
                            }
                            b.line(Stmt::Set(c.j, after));
                        });
                        inside += usize::from(stays);
                        proved += usize::from(stays && compared == 0);
                    }
                }
            }
        }
    }
    assert!(inside > 800 && proved > 550, "{proved} of {inside}");
}

/// Makes programs of loops, questions, jumps and three counters by chance.
struct Chance {
    seed: u32,
    places: [Join; 3],
    sum: Join,
    /// A number the program was given, for one that is made of more operations.
    given: Option<Value>,
    /// The loops round this line.
    round: Vec<Loop>,
    /// Lines there is still room for.
    room: u32,
}

impl Chance {
    fn below(&mut self, n: u32) -> u32 {
        self.seed = self.seed.wrapping_mul(0x0019_660D).wrapping_add(0x3C6E_F35F);
        (self.seed >> 16) % n
    }

    fn place(&mut self) -> Join {
        self.places[self.below(3) as usize]
    }

    fn word(&mut self, b: &mut Build) -> Value {
        let of = self.place();
        let v = b.read(of);
        let k = b.u32([0, 0, 1, 1, 2, 4, u32::MAX][self.below(7) as usize]);
        let more = b.make(Op::IntAdd, Ty::U32, &[v, k]);
        let three = b.u32(3);
        if let Some(given) = self.given.filter(|_| self.below(2) == 0) {
            const OPS: [Op; 14] = [
                Op::And, Op::Or, Op::Xor, Op::ShiftLeft, Op::ShiftRight, Op::ShiftRightSigned, Op::IntMul, Op::IntSub,
                Op::SignedMin, Op::SignedMax, Op::UnsignedMin, Op::UnsignedMax, Op::UnsignedMulHigh, Op::IntAdd,
            ];
            let k = [1, 4, 5, 31, 0xFF, 0x1_0000, 1 << 31, u32::MAX - 6][self.below(8) as usize];
            let k = b.u32(k);
            let other = [k, k, given, more][self.below(4) as usize];
            let op = OPS[self.below(OPS.len() as u32) as usize];
            let first = [v, more, given][self.below(3) as usize];
            return b.make(op, Ty::U32, &[first, other]);
        }
        match self.below(11) {
            0 => {
                let how = [Op::UnsignedDiv, Op::SignedDiv][self.below(2) as usize];
                let by = b.make(how, Ty::U32, &[more, three]);
                let taken = b.make(Op::IntMul, Ty::U32, &[by, three]);
                b.make(Op::IntSub, Ty::U32, &[more, taken])
            }
            1 => b.make(Op::IntSub, Ty::U32, &[three, more]),
            2 => b.make(Op::UnsignedMin, Ty::U32, &[more, three]),
            3 => b.make(Op::UnsignedMax, Ty::U32, &[more, three]),
            4 => b.make(Op::ShiftRight, Ty::U32, &[more, three]),
            5 => {
                let when = self.question_of(b, more);
                b.make(Op::Select, Ty::U32, &[when, v, three])
            }
            // Operations of one operand.
            6 => {
                let bits = b.make(Op::CountBits, Ty::U32, &[v]);
                b.make(Op::IntSub, Ty::U32, &[more, bits])
            }
            7 => {
                let bits = b.make(Op::LowestBit, Ty::U32, &[v]);
                b.make(Op::IntAdd, Ty::U32, &[bits, more])
            }
            _ => more,
        }
    }

    fn question(&mut self, b: &mut Build) -> Value {
        let v = self.word(b);
        self.question_of(b, v)
    }

    fn question_of(&mut self, b: &mut Build, v: Value) -> Value {
        use Compare::*;
        let how = [IntEq, IntNe, UnsignedLt, UnsignedLe, SignedLt, SignedLe][self.below(6) as usize];
        let k = [0, 1, 2, 3, 4, 7, 8, 12, u32::MAX, 1 << 31][self.below(10) as usize];
        compare(b, how, v, k)
    }

    /// Some lines; whether control comes to the end of them.
    fn lines(&mut self, b: &mut Build) -> bool {
        for _ in 0..1 + self.below(4) {
            let Some(room) = self.room.checked_sub(1) else { return true };
            self.room = room;
            match self.below(12) {
                0 | 1 => {
                    let (to, k) = (self.place(), self.below(8));
                    let k = b.u32(k);
                    b.line(Stmt::Set(to, k));
                }
                2..=4 => {
                    let (to, v) = (self.place(), self.word(b));
                    b.line(Stmt::Set(to, v));
                }
                5 | 6 => {
                    let i = self.word(b);
                    let fixed = [0, 0, 1, 1 << 30, u32::MAX >> 2][self.below(5) as usize];
                    touch(b, self.sum, i, fixed);
                }
                7 | 8 => {
                    let when = self.question(b);
                    let arms = std::cell::RefCell::new((&mut *self, false));
                    let arm = |b: &mut Build| {
                        let mut arms = arms.borrow_mut();
                        let ends = arms.0.lines(b);
                        arms.1 |= ends;
                    };
                    b.choose(when, arm, arm);
                    if !arms.into_inner().1 {
                        return false;
                    }
                }
                9 | 10 if self.round.len() < 2 => {
                    let zero = b.u32(0);
                    let turns = b.join(zero);
                    b.turns(|b, name| {
                        let (begun, one) = (b.read(turns), b.u32(1));
                        let begun = b.make(Op::IntAdd, Ty::U32, &[begun, one]);
                        b.line(Stmt::Set(turns, begun));
                        let over = compare(b, Compare::IntEq, begun, 12);
                        b.choose(over, |b| b.line(Stmt::Break(name)), |_| {});
                        self.round.push(name);
                        if self.lines(b) {
                            let when = self.question(b);
                            b.choose(when, |b| b.line(Stmt::Break(name)), |_| {});
                            self.lines(b);
                        }
                        self.round.pop();
                    });
                }
                _ if !self.round.is_empty() => {
                    let to = self.below(self.round.len() as u32);
                    let to = self.round[to as usize];
                    let leaves = self.below(2) == 0;
                    b.line(if leaves { Stmt::Break(to) } else { Stmt::Continue(to) });
                    return false;
                }
                _ => {}
            }
        }
        true
    }
}

/// Whatever the loops and the jumps are: an access without a compare is
/// inside, and the program answers as before.
#[test]
fn no_way_through_a_program_goes_outside() {
    let (mut free, mut all) = (0, 0);
    for seed in 0..3000 {
        let mut b = Build::new([1; 3]);
        let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
        b.p.group_bytes = 4 * 12;
        let zero = b.u32(0);
        let [x, y, z, sum] = [zero; 4].map(|k| b.join(k));
        let mut by = Chance { seed: seed * 7919 + 1, places: [x, y, z], sum, given: None, round: vec![], room: 24 };
        by.lines(&mut b);
        by.lines(&mut b);
        let sum = b.read(sum);
        b.store(whole(out), bytes(None, 0), sum);
        let before = b.finish();
        let mut after = before.clone();
        group_memory(&mut after, None);
        check::check(&after).unwrap();
        let held = |p: &Clean| p.values.iter().filter(|d| matches!(d.op, Op::Compare(Compare::UnsignedLt))).count();
        let accesses = before.accesses.len() - 1;
        all += accesses;
        free += accesses - (held(&after) - held(&before)).min(accesses);
        let answers = [(&before, false), (&after, true)].map(|(p, held)| {
            let mut memory = Memory { buffers: vec![vec![0]], group_is_held: held, ..Memory::default() };
            run(p, [1; 3], &mut memory).unwrap();
            memory.buffers.remove(0)
        });
        assert_eq!(answers[0], answers[1], "program {seed}");
    }
    assert!(5 * free > 2 * all && free < all, "{free} of {all}");
}

/// `bad` gets a 1 where `v` is not in `range`.
fn watch(e: &mut Edit, v: Value, range: Range, bad: Join) {
    let ((low, high), ones, zeros) = (range.span(), range.must(), !range.may());
    let [low, wide, ones, zeros, one, none] = [low as u32, (high - low) as u32, ones, zeros, 1, 0].map(|k| e.constant(Scalar::U32, k));
    let mut make = |op, ty, a, b| e.make(op, ty, &[a, b], v);
    let from = make(Op::IntSub, Ty::U32, v, low);
    let past = make(Op::Compare(Compare::UnsignedLt), Ty::BOOL, wide, from);
    let [has, wrong] = [ones, zeros].map(|mask| make(Op::And, Ty::U32, v, mask));
    let lacks = make(Op::Compare(Compare::IntNe), Ty::BOOL, has, ones);
    let wrong = make(Op::Compare(Compare::IntNe), Ty::BOOL, wrong, none);
    let any = make(Op::BoolOr, Ty::BOOL, past, lacks);
    let any = make(Op::BoolOr, Ty::BOOL, any, wrong);
    let was = e.effect(Def { op: Op::Join(bad), args: [Value::NONE; 4], uniform: false, ..*e.p.def(v) });
    let now = e.make(Op::Select, Ty::U32, &[any, one, was], v);
    e.line(Stmt::Set(bad, now));
}

/// No run of any program makes or reads a number outside what is said of it.
#[test]
fn no_run_leaves_a_range() {
    let said = std::cell::Cell::new([0usize; 2]);
    for seed in 0..300 {
        let mut b = Build::new([1; 3]);
        let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
        b.p.group_bytes = 4 * 12;
        let zero = b.u32(0);
        let [x, y, z, sum, bad] = [zero; 5].map(|k| b.join(k));
        let given = b.load(whole(out), bytes(None, 0), Ty::U32);
        let mut by = Chance { seed: seed * 7919 + 1, places: [x, y, z], sum, given: Some(given), round: vec![], room: 24 };
        by.lines(&mut b);
        by.lines(&mut b);
        let bad_now = b.read(bad);
        b.store(whole(out), bytes(None, 4), bad_now);
        let before = b.finish();
        let claims = Claims::new(&before);
        let mut after = before.clone();
        let known = |v: Value| before.ty(v) == Ty::U32 && !matches!(before.def(v).op, Op::Join(j) if j == bad);
        each_line_to_change(&mut after, |e, line| {
            let (Stmt::Let(v) | Stmt::Do(v)) = *line else { return false };
            let (reads, makes): (Vec<_>, Vec<_>) = claims.said[v.0 as usize].iter().filter(|s| known(s.0)).partition(|s| s.0 != v);
            for (a, range) in reads {
                watch(e, a, range, bad);
            }
            if matches!(line, Stmt::Let(_)) && known(v) {
                e.line(*line);
                e.drop_line();
                let [all, some] = said.get();
                said.set([all + 1, some + makes.len()]);
                for (_, range) in makes {
                    watch(e, v, range, bad);
                }
            }
            true
        });
        check::check(&after).unwrap();
        for given in [0, 1, 5, 64, 0x7FFF_FFFF, 1 << 31, 0xFFFF_FFFB, 0x1234_5678] {
            let mut memory = Memory { buffers: vec![vec![given, 0]], ..Memory::default() };
            run(&after, [1; 3], &mut memory).unwrap();
            assert_eq!(memory.buffers[0][1], 0, "program {seed} with {given:#x}");
        }
    }
    let [all, some] = said.get();
    assert!(3 * some > all, "something is said of {some} of {all}");
}
