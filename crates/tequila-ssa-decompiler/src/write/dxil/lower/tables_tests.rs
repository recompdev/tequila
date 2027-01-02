use super::*;
use crate::build::{Build, bytes, whole};
use crate::clean::{Class, Input, check};
use crate::run::{Memory, run as compute};
use crate::tables;
use crate::write::dxil::tests::OPTIONS;

fn passed(p: &Clean) -> Clean {
    let mut after = p.clone();
    assert!(run(&mut after, &OPTIONS));
    check::check(&after).unwrap();
    after
}

fn count(p: &Clean, is: impl Fn(&Op) -> bool) -> usize {
    let mut n = 0;
    crate::clean::each_line(p, p.main, &mut |s| {
        if let Stmt::Let(v) = s {
            n += usize::from(is(&p.def(v).op));
        }
    });
    n
}

fn loads(p: &Clean) -> usize {
    count(p, |op| matches!(op, Op::Access(_)))
}

#[test]
fn every_element_is_the_one_it_was() {
    for (rows, words) in tables::SIZES {
        let p = tables::program(rows, words);
        let after = passed(&p);
        let room = tables::THREADS as usize * 16;
        let memory = Memory { buffers: vec![tables::holds(rows, words), vec![0; room]], ..Memory::default() };
        let answers = [&p, &after].map(|p| {
            let mut memory = memory.clone();
            compute(p, [1; 3], &mut memory).unwrap();
            memory.buffers[1].clone()
        });
        assert_eq!(answers[0], answers[1], "{rows} of {words}");
        // One more read each, of the second word; none of element 0.
        let left = if rows <= FEW { 0 } else { 2 + usize::from(words > 1) };
        assert_eq!(loads(&after), left, "{rows} of {words}");
    }
}

/// The index is held where nothing says how large it is, and only there.
#[test]
fn a_read_stays_inside() {
    let held = |input: Input| {
        let mut b = Build::new([4, 1, 1]);
        let table = b.resource(Class::Read, Shape::Structured { stride: 16 }, Bound::Held((0..16).collect()));
        let out = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
        let index = b.input(input, Ty::U32);
        let at = Address::Element { index, byte: Offset { value: None, fixed: 4 } };
        let r = b.load(whole(table), at, Ty::U32);
        b.store(whole(out), bytes(None, 0), r);
        let p = passed(&b.finish());
        let answer = |word: u32| {
            let mut memory = Memory { buffers: vec![(0..16).collect(), vec![0]], root: vec![vec![word]], ..Memory::default() };
            compute(&p, [1; 3], &mut memory).unwrap();
            memory.buffers[1][0]
        };
        (count(&p, |op| *op == Op::UnsignedMin), [2, 4, 1000].map(answer))
    };
    assert_eq!(held(Input::ThreadInGroup(0)).0, 0);
    assert_eq!(held(Input::RootConstant { slot: 0, word: 0 }), (1, [9, 15, 15]));
}

/// A column with one number in it is that number.
#[test]
fn a_question_that_changes_nothing_is_not_asked() {
    let mut b = Build::new([4, 1, 1]);
    let table = b.resource(Class::Read, Shape::Structured { stride: 8 }, Bound::Held(vec![1, 7, 2, 7, 3, 7]));
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
    let index = b.input(Input::ThreadInGroup(0), Ty::U32);
    let at = Address::Element { index, byte: Offset { value: None, fixed: 0 } };
    let r = b.load(whole(table), at, Ty { width: 2, ..Ty::U32 });
    b.store(whole(out), bytes(None, 0), r);
    let p = passed(&b.finish());
    assert_eq!([loads(&p), count(&p, |op| *op == Op::Select)], [0, 2]);
}

/// Small whole numbers are bits of one constant, the others stay in memory.
#[test]
fn small_numbers_need_no_memory() {
    let answers = |words: &[u32], fixed: u32, uniform: bool| {
        let mut b = Build::new([32, 1, 1]);
        let table = b.resource(Class::Read, Shape::Structured { stride: 4 }, Bound::Held(words.to_vec()));
        let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
        let thread = b.input(Input::GroupIndex, Ty::U32);
        let count = b.u32(words.len() as u32 - fixed / 4);
        let index = b.make(Op::UnsignedRem, Ty::U32, &[thread, count]);
        b.p.values[index.0 as usize].uniform = uniform;
        let r = b.load(whole(table), Address::Element { index, byte: Offset { value: None, fixed } }, Ty::U32);
        let size = b.u32(4);
        let to = b.make(Op::IntMul, Ty::U32, &[thread, size]);
        b.store(whole(out), bytes(to, 0), r);
        let p = b.finish();
        let after = passed(&p);
        let [old, new] = [&p, &after].map(|p| {
            let mut memory = Memory { buffers: vec![words.to_vec(), vec![0; 32]], ..Memory::default() };
            compute(p, [1; 3], &mut memory).unwrap();
            memory.buffers[1].clone()
        });
        assert_eq!(old, new, "{words:?}");
        loads(&after)
    };
    let flags: Vec<u32> = (0..32).map(|n| n * n / 3 & 1).collect();
    for (words, fixed) in [(&[0, 1, 2, 1, 3, 2][..], 0), (&[0, 2, 1, 3], 4), (&[70_000; 9], 0), (&[200, 1, 255, 0], 0), (&flags, 0)] {
        assert_eq!(answers(words, fixed, false), 0);
    }
    for words in [&[0, 1, 2, 16, 3][..], &[1, 2, 3, u32::MAX], &[4, 4, 4, 4, 4, 4, 4, 4, 5]] {
        assert_eq!(answers(words, 0, false), 1);
    }
    // One read for the wave is as cheap.
    assert_eq!(answers(&[0, 2, 1, 3], 0, true), 1);
}
