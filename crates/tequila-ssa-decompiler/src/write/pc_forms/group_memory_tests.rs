use super::*;
use crate::build::{Build, bytes};
use crate::clean::check::check;
use crate::clean::{Atomic, Input};
use crate::groups::{self, IN, LANES, OUT};
use crate::halves;
use crate::run::{Memory, run as execute};

fn compares(p: &Clean) -> usize {
    let is = |s: &&Stmt| matches!(s, Stmt::Let(v) if matches!(p.def(*v).op, Op::Compare(_)));
    p.bodies.iter().flatten().filter(is).count()
}

fn memory(group_bytes: u32) -> Memory {
    let mut n = 0x1234_5678u32;
    let roll = || {
        n = n.wrapping_mul(0x0019_660D).wrapping_add(0x3C6E_F35F);
        n ^ n >> 16
    };
    let input = groups::input(group_bytes, roll);
    Memory { buffers: vec![input, vec![0; OUT * LANES as usize]], ..Memory::default() }
}

/// The same answers, and no access outside. The end is a multiple of 16, of 4,
/// and in front of what the lanes fill.
#[test]
fn every_access_is_held_inside() {
    for group_bytes in [2048 + 48, 2048 + 52, 1024] {
        let before = groups::program(group_bytes);
        let mut after = before.clone();
        assert!(run(&mut after, None));
        check(&after).unwrap();
        let (mut a, mut b) = (memory(group_bytes), memory(group_bytes));
        assert_eq!(a.buffers[0].len(), IN * LANES as usize);
        execute(&before, [1; 3], &mut a).unwrap();
        b.group_is_held = true;
        execute(&after, [1; 3], &mut b).unwrap();
        for (n, (a, b)) in a.buffers[1].iter().zip(&b.buffers[1]).enumerate() {
            assert_eq!(a, b, "word {} of lane {}, {group_bytes} bytes", n % OUT, n / OUT);
        }
    }
}

/// The same for halves, alone and beside words, where they become steps on
/// words.
#[test]
fn halves_are_held_and_find_their_words() {
    for words in [false, true] {
        let before = halves::program(words);
        let mut after = before.clone();
        assert!(run(&mut after, None));
        assert_eq!(super::super::group_halves::run(&mut after), words);
        check(&after).unwrap();
        let mut n = 0u32;
        let roll = || {
            n = n.wrapping_mul(0x0019_660D).wrapping_add(0x3C6E_F35F);
            n ^ n >> 16
        };
        let lanes = halves::LANES as usize;
        let buffers = vec![halves::input(roll), vec![0; lanes / 2], vec![0; halves::OUT * lanes]];
        assert_eq!(buffers[0].len(), halves::IN);
        let mut a = Memory { buffers, ..Memory::default() };
        let mut b = Memory { group_is_held: true, ..a.clone() };
        execute(&before, [1; 3], &mut a).unwrap();
        execute(&after, [1; 3], &mut b).unwrap();
        assert_eq!(a.buffers, b.buffers);
    }
}

/// A read of `width` words at `v + fixed` of `group_bytes`, held inside; `v`
/// is the lane's number or any, times `step`.
fn held(any: bool, step: u32, fixed: u32, width: u8, group_bytes: u32) -> Clean {
    let mut b = Build::new([64, 1, 1]);
    b.p.group_bytes = group_bytes;
    let input = if any { Input::RootConstant { slot: 0, word: 0 } } else { Input::GroupIndex };
    let (n, step) = (b.input(input, Ty::U32), b.u32(step));
    let at = b.make(Op::IntMul, Ty::U32, &[n, step]);
    b.load(None, bytes(at, fixed), Ty::of(Scalar::F32, width));
    let mut p = b.finish();
    run(&mut p, None);
    check(&p).unwrap();
    p
}

#[test]
fn a_compare_is_made_only_where_it_decides() {
    // 64 lanes of 12 bytes fit, or do not: one compare for the three words.
    assert_eq!(compares(&held(false, 12, 0, 3, 768)), 0);
    assert_eq!(compares(&held(false, 12, 0, 3, 720)), 1);
    // Any element, though the product may wrap: of 16 bytes, of 12, of 12
    // behind another array. Two elements of one word are two.
    assert_eq!(compares(&held(true, 16, 0, 4, 1024)), 1);
    assert_eq!(compares(&held(true, 12, 0, 3, 768)), 1);
    assert_eq!(compares(&held(true, 12, 260, 3, 1536)), 1);
    assert_eq!(compares(&held(true, 4, 0, 2, 1024)), 2);
    // Words of two arrays.
    assert_eq!(compares(&held(false, 4, 1020, 1, 1024)), 1);
}

/// Elements of three words, written and read as two words and one, at the
/// places round both ends of the memory and where the product goes round 2^32:
/// never outside, and as before for each element that is inside or outside
/// whole. One that is partly outside reads 0 and is not written.
#[test]
fn an_element_is_inside_as_a_whole() {
    const TIMES: u32 = 12;
    let end = 1536;
    let place = |index: u32, base: u32| index.wrapping_mul(TIMES).wrapping_add(base);
    for base in [0, 256, 260] {
        let mut b = Build::new([1; 3]);
        b.p.group_bytes = end;
        let out = b.resource(crate::clean::Class::Write, crate::clean::Shape::Bytes, crate::build::entry(0));
        let index = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32);
        // `x * 8 + x * 4`, as the console has it.
        let [two, three, k] = [2, 3, 7].map(|k| b.u32(k));
        let [a, c] = [three, two].map(|k| b.make(Op::ShiftLeft, Ty::U32, &[index, k]));
        let at = b.make(Op::IntAdd, Ty::U32, &[a, c]);
        let pair = b.make(Op::Vector, Ty::of(Scalar::U32, 2), &[k, k]);
        b.store(None, bytes(at, base), pair);
        b.store(None, bytes(at, base + 8), k);
        b.effect(Op::GroupBarrier { meets: true });
        let seen = b.load(None, bytes(at, base), Ty::of(Scalar::U32, 2));
        let last = b.load(None, bytes(at, base + 8), Ty::U32);
        b.store(crate::build::whole(out), bytes(None, 0), seen);
        b.store(crate::build::whole(out), bytes(None, 8), last);
        let before = b.finish();
        let mut after = before.clone();
        assert!(run(&mut after, None));
        check(&after).unwrap();
        assert_eq!(compares(&after), 4, "one for each line");
        let first_past = (end - base) / TIMES;
        let round = u32::MAX / TIMES;
        let places = [0, 1, first_past - 1, first_past, first_past + 1, round, round + 1, round + 2, u32::MAX, u32::MAX - 21, u32::MAX - 22];
        for index in places.into_iter().chain((0..200).map(|n| u32::wrapping_mul(n, 0x0923_4567))) {
            let answers = [(&before, false), (&after, true)].map(|(p, held)| {
                let mut memory = Memory { buffers: vec![vec![0; 3]], root: vec![vec![index]], group_is_held: held, ..Memory::default() };
                execute(p, [1; 3], &mut memory).unwrap();
                memory.buffers.remove(0)
            });
            let inside = [0, 4, 8].map(|n| place(index, base).wrapping_add(n) < end);
            let whole = if inside == [true; 3] { [7; 3] } else { [0; 3] };
            assert_eq!(answers[0], inside.map(|is| if is { 7 } else { 0 }), "{index:#x}");
            assert_eq!(answers[1], whole, "{index:#x}");
        }
    }
}

#[test]
fn what_is_always_outside_is_not_there() {
    let mut b = Build::new([1; 3]);
    b.p.group_bytes = 8;
    let one = b.u32(1);
    let at = bytes(None, 8);
    b.store(None, at, one);
    b.atomic(None, at, Atomic::Add, one, None);
    b.load(None, bytes(None, 4), Ty::of(Scalar::U32, 2));
    let mut p = b.finish();
    assert!(run(&mut p, None));
    check(&p).unwrap();
    let places = p.body(p.main).iter().filter_map(|s| match s {
        Stmt::Let(v) | Stmt::Do(v) => match p.def(*v).op {
            Op::Access(id) => Some(p.access(id).at),
            _ => None,
        },
        _ => None,
    });
    assert_eq!(places.collect::<Vec<_>>(), [bytes(None, 4)]);
}

/// Where the memory ends with a block of the card nothing is compared, and the
/// program answers what the console does past the end: the runner reads 0 there.
/// Where it does not, and on a card that promises nothing, all is as before.
#[test]
fn a_card_that_ends_as_the_console_does_is_not_asked() {
    const BLOCK: u32 = 512;
    let held = |p: &Clean, block| {
        let mut p = p.clone();
        run(&mut p, block);
        check(&p).unwrap();
        p
    };
    for (group_bytes, none) in [(3072, true), (2560, true), (1200, false), (2048 + 52, false)] {
        let before = groups::program(group_bytes);
        let after = held(&before, Some(BLOCK));
        assert_eq!(compares(&after) == compares(&before), none, "{group_bytes} bytes");
        assert!(compares(&held(&before, None)) > compares(&before), "another card");
        let (mut a, mut b) = (memory(group_bytes), memory(group_bytes));
        execute(&before, [1; 3], &mut a).unwrap();
        b.group_is_held = !none;
        execute(&after, [1; 3], &mut b).unwrap();
        assert_eq!(a.buffers, b.buffers, "{group_bytes} bytes");
    }
    // A mesh program is not alone in its memory.
    let mut mesh = groups::program(3072);
    mesh.stage = Stage::Mesh { threads: [LANES, 1, 1], vertices: 1, primitives: 1 };
    assert!(!held_by_the_card(&mesh, Some(BLOCK)));
}

/// The last word is inside; the first past the end, and one a computed number
/// always gives, are no places of the array, whatever the card does there.
#[test]
fn a_constant_place_outside_is_left_to_no_card() {
    for (place, there) in [(508, true), (512, false), (4u32.wrapping_neg(), false)] {
        let mut b = Build::new([1; 3]);
        b.p.group_bytes = 512;
        let half = b.u32(place / 2);
        let sum = b.make(Op::IntAdd, Ty::U32, &[half, half]);
        let k = b.u32(place);
        for at in [bytes(None, place), bytes(k, 0), bytes(sum, 0)] {
            let one = b.u32(1);
            b.store(None, at, one);
            b.load(None, at, Ty::U32);
        }
        let mut p = b.finish();
        run(&mut p, Some(512));
        check(&p).unwrap();
        let accesses = p.body(p.main).iter().filter(|s| match s {
            Stmt::Let(v) | Stmt::Do(v) => matches!(p.def(*v).op, Op::Access(_)),
            _ => false,
        });
        assert_eq!(accesses.count(), if there { 6 } else { 0 }, "{place:#x}");
        assert_eq!(compares(&p), 0);
    }
}

/// A row of cells: the neighbours are one address and a fixed part, and the
/// author's question whether there is one is enough.
#[test]
fn a_neighbour_is_the_cell_and_a_fixed_part() {
    let mut b = Build::new([64, 1, 1]);
    b.p.group_bytes = 256;
    let x = b.input(Input::GroupIndex, Ty::U32);
    let (zero, four, last) = (b.u32(0), b.u32(4), b.u32(63));
    let cell = b.make(Op::IntMul, Ty::U32, &[x, four]);
    for (how, end, step) in [(Compare::IntNe, zero, Op::IntSub), (Compare::UnsignedLt, last, Op::IntAdd)] {
        let there = b.make(Op::Compare(how), Ty::BOOL, &[x, end]);
        let at = b.make(step, Ty::U32, &[cell, four]);
        b.choose(there, |b| _ = b.load(None, bytes(at, 0), Ty::one(Scalar::F32)), |_| {});
    }
    let mut p = b.finish();
    assert!(run(&mut p, None));
    check(&p).unwrap();
    // The two questions of the author alone.
    assert_eq!(compares(&p), 2);
    let at = p.accesses.iter().map(|a| a.at).collect::<Vec<_>>();
    assert_eq!(at, [bytes(cell, 4u32.wrapping_neg()), bytes(cell, 4)]);
}

/// The last field of a record and fields of the next, in one stretch: at the
/// first record and behind the last one of them is inside and the other is not.
#[test]
fn two_records_do_not_share_an_answer() {
    // The bytes of a record, where the array begins, the end of the memory, and
    // how many words from the last of the record before on.
    for (times, base, end, words) in
        [(8u32, 0u32, 1024u32, 2u32), (12, 0, 1536, 2), (12, 0, 1536, 3), (12, 0, 1536, 4), (12, 4, 1540, 2), (12, 4, 1536, 4)]
    {
        let mut b = Build::new([1; 3]);
        b.p.group_bytes = end;
        let out = b.resource(crate::clean::Class::Write, crate::clean::Shape::Bytes, crate::build::entry(0));
        let index = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32);
        let (by, seven) = (b.u32(times), b.u32(7));
        let at = b.make(Op::IntMul, Ty::U32, &[index, by]);
        let places: Vec<u32> = (0..words).map(|n| base.wrapping_sub(4).wrapping_add(4 * n)).collect();
        places.iter().for_each(|&fixed| b.store(None, bytes(at, fixed), seven));
        b.effect(Op::GroupBarrier { meets: true });
        let seen: Vec<Value> = places.iter().map(|&fixed| b.load(None, bytes(at, fixed), Ty::U32)).collect();
        (0..).zip(seen).for_each(|(n, v)| b.store(crate::build::whole(out), bytes(None, 4 * n), v));
        let before = b.finish();
        let mut after = before.clone();
        assert!(run(&mut after, None));
        check(&after).unwrap();
        let last = (end - base) / times;
        for index in [0, 1, last - 1, last, last + 1] {
            let [a, b] = [(&before, false), (&after, true)].map(|(p, held)| {
                let buffers = vec![vec![0; words as usize]];
                let mut memory = Memory { buffers, root: vec![vec![index]], group_is_held: held, ..Memory::default() };
                execute(p, [1; 3], &mut memory).unwrap();
                memory.buffers.remove(0)
            });
            assert_eq!(a, b, "record {index} of {times} bytes behind {base}, {end} bytes");
        }
    }
}
