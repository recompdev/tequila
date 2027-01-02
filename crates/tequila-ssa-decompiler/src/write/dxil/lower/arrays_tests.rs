use super::*;
use crate::build::{Build, bytes, whole};
use crate::clean::{Bound, Input, Shape, check};
use crate::run::{Memory, run as compute};
use crate::write::dxil::tests::OPTIONS;

/// What stands in the registers before and behind a list.
#[derive(Clone, Copy)]
enum Beside {
    /// Other lists.
    Lists,
    /// A number the program computes.
    Computed,
}

/// `list[i + first]` for each of `lists`: `count` floats 8 bytes apart from the
/// byte it names on, as picks among them and what is beside.
fn program(class: Class, count: u32, first: u32, lists: &[(u32, Beside)]) -> Clean {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
    let list = b.resource(class, Shape::Bytes, Bound::Heap);
    let [index, x] = [0, 1].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::U32));
    let other = b.make(Op::UnsignedToFloat, Ty::F32, &[x]);
    for (n, &(from, beside)) in (0u32..).zip(lists) {
        let mut row = |from: u32, count: u32| -> Vec<Value> {
            (0..count).map(|n| b.load(whole(list), bytes(None, from + 8 * n), Ty::F32)).collect()
        };
        let own = row(from, count);
        let (before, behind) = match beside {
            Beside::Lists => (row(200, 2), row(240, 2)),
            Beside::Computed => (vec![other; 2], vec![other; 2]),
        };
        let low = (first + before.len() as u32).wrapping_neg();
        let mut at = b.make(Op::FloatNeg, Ty::F32, &[other]);
        for (k, one) in (0u32..).zip(before.into_iter().chain(own).chain(behind)) {
            let k = b.u32(k.wrapping_add(low));
            let is = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[index, k]);
            at = b.make(Op::Select, Ty::F32, &[is, one, at]);
        }
        b.store(whole(out), bytes(None, 4 * n), at);
    }
    b.finish()
}

fn answers(p: &Clean, index: u32) -> [f32; 2] {
    let list = (0..64).map(|n| (n as f32).to_bits()).collect();
    let mut memory = Memory { buffers: vec![vec![0; 2], list], root: vec![vec![index, 100]], ..Memory::default() };
    compute(p, [1; 3], &mut memory).unwrap();
    [0, 1].map(|n| f32::from_bits(memory.buffers[0][n]))
}

fn passed(p: &Clean) -> Option<Clean> {
    let mut after = p.clone();
    let changed = run(&mut after, &OPTIONS);
    check::check(&after).unwrap();
    changed.then_some(after)
}

fn picks(p: &Clean) -> usize {
    p.bodies.iter().flatten().filter(|s| matches!(s, Stmt::Let(v) if p.def(*v).op == Op::Select)).count()
}

#[test]
fn an_array_in_registers_is_read_from_memory() {
    for first in [0, 1, 3] {
        let before = program(Class::Read, 6, first, &[(4, Beside::Lists)]);
        let after = passed(&before).unwrap();
        assert_eq!(picks(&after), 0);
        for n in 0..6u32 {
            let index = n.wrapping_sub(first);
            assert_eq!([&before, &after].map(|p| answers(p, index)[0]), [1.0 + 2.0 * n as f32; 2], "{first} {n}");
        }
        // Nothing the author has: the last one.
        assert_eq!(answers(&after, 6 - first)[0], 11.0);
        assert_eq!(answers(&after, 1 << 30)[0], 11.0);
    }
}

/// `{ a[0].x, .., a[5].x, y }[i]` and `i == 0 ? a[0].x : .. : y`: the last is no
/// element of the list, and the author asks for it.
#[test]
fn a_member_that_is_no_element_of_the_list_stays() {
    for first in [0, 1] {
        let before = program(Class::Read, 6, first, &[(4, Beside::Computed)]);
        let after = passed(&before).unwrap_or_else(|| before.clone());
        for n in 0..10u32 {
            let index = n.wrapping_sub(first + 2);
            assert_eq!(answers(&after, index), answers(&before, index), "{first} {n}");
        }
    }
}

/// The x of an array is followed by its y, the y by some other register.
#[test]
fn the_fields_of_an_array_end_together() {
    let after = passed(&program(Class::Read, 6, 0, &[(4, Beside::Lists), (8, Beside::Computed)])).unwrap();
    assert_eq!(picks(&after), 0);
    assert_eq!(answers(&after, 3), [7.0, 8.0]);
    // Of a list elsewhere it says nothing.
    let mut other = program(Class::Read, 6, 0, &[(4, Beside::Lists), (60, Beside::Computed)]);
    assert!(run(&mut other, &OPTIONS));
    assert_ne!(picks(&other), 0);
}

/// Memory that is written may have changed since; of a few the picks stay.
#[test]
fn other_picks_stay() {
    assert!(passed(&program(Class::Write, 6, 0, &[(4, Beside::Lists)])).is_none());
    assert!(passed(&program(Class::Read, 3, 0, &[(4, Beside::Lists)])).is_none());
}
