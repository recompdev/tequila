//! Ends that are taken for one only where they are: what asks before the loop,
//! what begins without a bit, what is shifted in another way than it is asked.

use super::*;

/// The first lane is asked in front of the loop: it leaves on the first turn,
/// and then nobody does.
#[test]
fn a_first_lane_from_before_the_loop_ends_it_for_one_lane_alone() {
    let program = |before: bool| {
        for_each_lane(|b, me, turns| {
            let first = b.make(Op::FirstLane, Ty::U32, &[me]);
            b.turns(|b, name| {
                one_more(b, turns);
                let first = if before { first } else { b.make(Op::FirstLane, Ty::U32, &[me]) };
                let is = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[first, me]);
                b.choose(is, |b| b.line(Stmt::Break(name)), |_| {});
            });
        })
    };
    assert_eq!([true, false].map(|before| loops(&program(before))[0].ends), [By::Unknown, By::Itself]);
    assert!(ended(&program(true)).is_err() && ended(&limited(&program(true))).is_ok());
}

/// `x == 1 << low(x)` as the last question, for an `x` of 0: only a turn that
/// sets the highest bit of it comes to that answer.
#[test]
fn a_walk_that_begins_without_a_bit_ends_or_has_a_limit() {
    for form in 0..3 {
        let (mut b, out, _) = begin();
        let start = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32);
        let (zero, one, less) = (b.u32(0), b.u32(1), b.u32(u32::MAX));
        let (word, turns) = (b.join(start), b.join(zero));
        b.turns(|b, name| {
            one_more(b, turns);
            let w = b.read(word);
            let low = b.make(Op::LowestBit, Ty::U32, &[w]);
            let bit = b.make(Op::ShiftLeft, Ty::U32, &[one, low]);
            let next = match form {
                0 => b.make(Op::Xor, Ty::U32, &[w, bit]),
                1 => {
                    let mask = b.make(Op::IntAdd, Ty::U32, &[w, less]);
                    b.make(Op::And, Ty::U32, &[w, mask])
                }
                _ => {
                    let mask = b.make(Op::Not, Ty::U32, &[bit]);
                    b.make(Op::And, Ty::U32, &[w, mask])
                }
            };
            b.line(Stmt::Set(word, next));
            let last = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[w, bit]);
            b.choose(last, |b| b.line(Stmt::Break(name)), |_| {});
        });
        let t = b.read(turns);
        b.store(whole(out), bytes(None, 0), t);
        let p = b.finish();
        assert_eq!(loops(&p)[0].ends, if form == 0 { By::Bits } else { By::Unknown }, "form {form}");
        let held = limited(&p);
        assert!(ran(&held, [0, 0], vec![]).0 <= ended(&held).unwrap()[0], "form {form}");
    }
}

/// A signed shift leaves all ones of a negative word, and another shift of that
/// is no longer all ones.
#[test]
fn a_word_is_asked_as_it_is_shifted() {
    let ends = |asked: Op| {
        let (mut b, _, _) = begin();
        let start = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32);
        let one = b.u32(1);
        let word = b.join(start);
        b.turns(|b, name| {
            let w = b.read(word);
            let half = b.make(asked, Ty::U32, &[w, one]);
            let next = b.make(Op::ShiftRightSigned, Ty::U32, &[w, one]);
            b.line(Stmt::Set(word, next));
            let done = b.make(Op::Compare(Compare::SignedLt), Ty::BOOL, &[half, one]);
            b.choose(done, |b| b.line(Stmt::Break(name)), |_| {});
        });
        loops(&b.finish())[0].ends
    };
    assert_eq!([Op::ShiftRightSigned, Op::ShiftRight].map(ends), [By::Itself, By::Unknown]);
}
