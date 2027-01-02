// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! What the writer makes of small programs, read from the listing of the
//! module. `tests/valid.rs` asks the validator.

mod aligned;
#[path = "../../../tests/common/host.rs"]
pub(crate) mod host;

use super::Place as At;
use super::*;
use crate::build::{Build, bytes, entry, sums, whole};
use crate::clean::*;
use host::Engine;
pub(crate) use host::OPTIONS;

fn listing(p: &Clean, host: &Engine) -> String {
    let mut w = Writer::default();
    w.build(p, host, &OPTIONS).unwrap();
    w.module.serialise(false).unwrap();
    w.module.listing()
}

fn count(text: &str, what: &str) -> usize {
    text.matches(what).count()
}

/// The operands of the lines that do `what`.
fn lines<'a>(text: &'a str, what: &str) -> Vec<&'a str> {
    text.lines().filter_map(|l| l.split_once(&format!("= {what} ")).map(|l| l.1)).collect()
}

/// An element any number chooses, of an array that ends with a block of the
/// card or behind it.
#[test]
fn group_memory_is_left_to_the_card_that_ends_as_the_console_does() {
    for (group_bytes, group_block, compares) in [(1024, Some(512), 0), (1024, None, 2), (1200, Some(512), 2)] {
        let mut b = Build::new([1; 3]);
        b.p.group_bytes = group_bytes;
        let (n, four) = (b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32), b.u32(4));
        let at = b.make(Op::IntMul, Ty::U32, &[n, four]);
        b.store(None, bytes(at, 0), n);
        b.effect(Op::GroupBarrier { meets: true });
        let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
        let x = b.load(None, bytes(at, 256), Ty::U32);
        b.store(whole(out), bytes(None, 0), x);
        let mut w = Writer::default();
        w.build(&b.finish(), &Engine::default(), &Options { group_block, ..OPTIONS }).unwrap();
        w.module.serialise(false).unwrap();
        let text = w.module.listing();
        assert_eq!(count(&text, "= Cmp "), compares, "{group_bytes} bytes, {group_block:?}:\n{text}");
    }
}

#[test]
fn a_branch_never_hangs_on_a_negated_condition() {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
    let thread = b.input(Input::GroupIndex, Ty::U32);
    let (one, two) = (b.u32(1), b.u32(2));
    // An order of floats: it has no opposite.
    let (x, most) = (b.make(Op::Bits, Ty::F32, &[thread]), b.constant(Scalar::F32, 1));
    let small = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[x, most]);
    let not = b.make(Op::BoolNot, Ty::BOOL, &[small]);
    b.choose(not, |b| b.store(whole(out), bytes(None, 0), one), |b| b.store(whole(out), bytes(None, 0), two));
    let text = listing(&b.finish(), &Engine::default());
    let compare = text.lines().find(|l| l.contains("Cmp Olt")).unwrap().trim().split(' ').next().unwrap();
    assert!(text.contains(&format!("  if {compare} b1 else b2")), "{text}");
    // The arm of "is small" comes first now: it stores 2.
    assert!(lines(&text, "rawBufferStore.i32")[0].contains("0, ?, 2,"), "{text}");
}

/// The validator lets no line read an undefined value, as a mask is that only
/// the other way makes.
#[test]
fn what_nothing_was_stored_in_reads_as_zero() {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
    b.p.joins.push(Ty::U32);
    let k = b.read(Join(0));
    b.store(whole(out), bytes(None, 0), k);
    let text = listing(&b.finish(), &Engine::default());
    assert!(lines(&text, "rawBufferStore.i32")[0].contains("0, ?, 0,"), "{text}");
}

/// Stored on one way only, then read after the ways meet: it is 0 on the other.
/// As a number, one that was there before is taken as it is; as the index of a
/// descriptor the 0 counts, for the card may read ahead of the test.
#[test]
fn an_index_nothing_was_stored_in_is_zero_where_the_ways_meet() {
    let phis = |names: bool, before: bool| -> Vec<String> {
        let mut b = Build::new([1; 3]);
        let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
        let heap = b.resource(Class::Read, Shape::Bytes, Bound::Heap);
        let thread = b.input(Input::GroupIndex, Ty::U32);
        let nine = b.u32(9);
        let small = b.less(thread, nine);
        b.p.joins.push(Ty::U32);
        b.choose(small, |b| {
            let more = if before { thread } else { b.make(Op::IntAdd, Ty::U32, &[thread, nine]) };
            b.line(Stmt::Set(Join(0), more));
        }, |_| {});
        let k = b.read(Join(0));
        let one = b.u32(1);
        let next = b.make(Op::IntAdd, Ty::U32, &[k, one]);
        let x = if names { b.load(Binding { resource: heap, index: Some(next), per_lane: true }, bytes(None, 0), Ty::U32) } else { next };
        b.store(whole(out), bytes(None, 0), x);
        let text = listing(&b.finish(), &Engine::default());
        lines(&text, "Phi").into_iter().map(str::to_owned).collect()
    };
    for (names, before) in [(false, false), (true, false), (true, true)] {
        let [phi] = &phis(names, before)[..] else { panic!("{names} {before}: {:?}", phis(names, before)) };
        assert!(phi.contains(", 0 b") && !phi.contains('?'), "{names} {before}: {phi}");
    }
    assert!(phis(false, true).is_empty());
}

/// What a join holds where ways meet needs a phi only for a reader, and none
/// where every way that brings something brings what was there before.
#[test]
fn ways_that_meet_have_a_phi_for_a_reader_with_a_choice() {
    let phis = |both: bool, again: bool| {
        let mut b = Build::new([1; 3]);
        let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
        let thread = b.input(Input::GroupIndex, Ty::U32);
        let (one, nine) = (b.u32(1), b.u32(9));
        let next = b.make(Op::IntAdd, Ty::U32, &[thread, one]);
        let small = b.less(thread, nine);
        b.p.joins.push(Ty::U32);
        b.choose(small, |b| b.line(Stmt::Set(Join(0), next)), |b| if both { b.line(Stmt::Set(Join(0), thread)) });
        if again {
            b.line(Stmt::Set(Join(0), one));
        }
        let k = b.read(Join(0));
        b.store(whole(out), bytes(None, 0), k);
        lines(&listing(&b.finish(), &Engine::default()), "Phi").len()
    };
    assert_eq!(phis(true, false), 1);
    assert_eq!(phis(true, true), 0);
    assert_eq!(phis(false, false), 0);
}

/// A value the way itself makes is not there on the other one.
#[test]
fn a_value_made_on_one_way_keeps_its_phi() {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
    let thread = b.input(Input::GroupIndex, Ty::U32);
    let (one, nine) = (b.u32(1), b.u32(9));
    let small = b.less(thread, nine);
    b.p.joins.push(Ty::U32);
    b.choose(small, |b| {
        let next = b.make(Op::IntAdd, Ty::U32, &[thread, one]);
        b.line(Stmt::Set(Join(0), next));
    }, |_| {});
    let k = b.read(Join(0));
    b.store(whole(out), bytes(None, 0), k);
    assert_eq!(lines(&listing(&b.finish(), &Engine::default()), "Phi").len(), 1);
}

#[test]
fn a_loop_has_one_jump_back() {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
    let thread = b.input(Input::GroupIndex, Ty::U32);
    let (zero, one, nine) = (b.u32(0), b.u32(1), b.u32(9));
    let n = b.join(zero);
    b.turns(|b, name| {
        let k = b.read(n);
        let next = b.make(Op::IntAdd, Ty::U32, &[k, one]);
        b.line(Stmt::Set(n, next));
        let early = b.less(k, thread);
        b.choose(early, |b| b.line(Stmt::Continue(name)), |_| {});
        let last = b.less(nine, k);
        b.choose(last, |b| b.line(Stmt::Break(name)), |_| {});
    });
    let n = b.read(n);
    b.store(whole(out), bytes(None, 0), n);
    let text = listing(&b.finish(), &Engine::default());
    // Block 1 is the head: from above, and from the latch.
    assert_eq!(text.lines().filter(|l| *l == "  go b1").count(), 2, "{text}");
    assert_eq!(count(lines(&text, "Phi")[0], " b"), 2, "{text}");
}

/// The words of a program that reads one element of `shape` through `bound`.
fn one_read(shape: Shape, bound: Bound, index: Option<u32>, per_lane: bool) -> String {
    let mut b = Build::new([64, 1, 1]);
    let r = b.resource(Class::Read, shape, bound);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
    let which = b.input(Input::RootConstant { slot: 2, word: 0 }, Ty::U32);
    let on = Binding { resource: r, index: index.map(|_| which), per_lane };
    let x = b.load(on, bytes(None, 0), Ty::U32);
    b.store(whole(out), bytes(None, 0), x);
    listing(&b.finish(), &Engine::default())
}

#[test]
fn a_start_word_is_read_where_a_view_can_start_off_16() {
    let words = |shape, bound, index| count(&one_read(shape, bound, index, false), "(255 255 1 0)");
    assert_eq!(words(Shape::Structured { stride: 20 }, entry(3), None), 1);
    assert_eq!(words(Shape::Structured { stride: 32 }, entry(3), None), 0);
    assert_eq!(words(Shape::Bytes, entry(3), None), 0);
    assert_eq!(words(Shape::Structured { stride: 20 }, Bound::Heap, Some(0)), 0);
    let exact = Engine { starts_on_16: false, ..Default::default() };
    assert_eq!(count(&listing(&sums(), &exact), "(255 255 1 0)"), 0);
}

/// The host's view is larger than the console's by what stands in front of its
/// first byte: with elements of 4 bytes up to three more would be counted.
#[test]
fn the_bytes_in_front_of_a_view_are_not_counted() {
    let size = |stride, bound| {
        let mut b = Build::new([64, 1, 1]);
        let r = b.resource(Class::Read, Shape::Structured { stride }, bound);
        let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
        let bytes_there = b.access(Some(whole(r)), Address::Whole, What::Size { level: None, mask: 1 }, Ty::U32);
        b.line(Stmt::Let(bytes_there));
        b.store(whole(out), bytes(None, 0), bytes_there);
        listing(&b.finish(), &Engine::default())
    };
    for (stride, bound) in [(16, entry(3)), (4, Bound::Heap)] {
        assert_eq!(count(&size(stride, bound), "= Sub "), 0);
    }
    let text = size(4, entry(3));
    let start = text.lines().find(|l| l.contains("= And ") && l.ends_with(", 15")).unwrap();
    let start = start.trim().split(' ').next().unwrap();
    let more = text.lines().find(|l| l.contains("binary.i32 39, ") && l.ends_with(&format!(", {start}"))).unwrap();
    let more = more.trim().split(' ').next().unwrap();
    assert_eq!(lines(&text, "Sub"), [format!("{more}, {start}")], "{text}");
}

/// A row is there for the lines behind its read, also under a branch, and not
/// for those behind the branch it was read under.
#[test]
fn a_row_of_constants_is_read_once_for_all_who_see_it() {
    let rows = |first: bool| {
        let mut b = Build::new([64, 1, 1]);
        let r = b.resource(Class::Constants, Shape::Bytes, entry(3));
        let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
        let (group, nine) = (b.input(Input::GroupIndex, Ty::U32), b.u32(9));
        let copy = |b: &mut Build, word: u32| {
            let x = b.load(whole(r), bytes(None, 64 + 4 * word), Ty::U32);
            b.store(whole(out), bytes(None, 4 * word), x);
        };
        if first {
            copy(&mut b, 0);
        }
        let small = b.less(group, nine);
        b.choose(small, |b| copy(b, 1), |b| copy(b, 2));
        copy(&mut b, 3);
        lines(&listing(&b.finish(), &Engine::default()), "cbufferLoadLegacy.i32").len()
    };
    assert_eq!([rows(true), rows(false)], [1, 3]);
}

/// The word of the slot says them: bits 0 to 25, one read for size and start.
#[test]
fn the_bytes_of_an_element_the_program_does_not_name_are_asked_of_the_descriptor() {
    let read = |bound| {
        let mut b = Build::new([64, 1, 1]);
        let r = b.resource(Class::Read, Shape::Structured { stride: 0 }, bound);
        let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
        let index = b.input(Input::RootConstant { slot: 2, word: 0 }, Ty::U32);
        let on = Binding { resource: r, index: None, per_lane: false };
        let x = b.load(on, Address::Element { index, byte: Offset { value: None, fixed: 12 } }, Ty::U32);
        b.store(whole(out), bytes(None, 0), x);
        b.finish()
    };
    for (bound, reads) in [(Bound::Heap, 0), (entry(3), 1)] {
        let text = listing(&read(bound), &Engine::default());
        assert_eq!(lines(&text, "And").iter().filter(|l| l.ends_with(", 67108863")).count(), 1, "{text}");
        assert_eq!(lines(&text, "And").iter().filter(|l| l.ends_with(", 15")).count(), reads, "{text}");
        assert_eq!(lines(&text, "binaryWithTwoOuts.i32").len(), 1, "{text}");
        assert!(lines(&text, "Add").iter().any(|l| l.ends_with(", 12")), "{text}");
        // The word of the slot, and the element.
        assert_eq!(lines(&text, "rawBufferLoad.i32").len(), 2, "{text}");
    }
}

#[test]
fn the_slot_of_a_view_is_held_before_its_word_is_read() {
    let text = one_read(Shape::Structured { stride: 20 }, entry(3), None, false);
    let slot = lines(&text, "LShr")[0];
    assert!(slot.ends_with(", 5"), "the table word in bytes, over 32: {text}");
    let name = |line: &str| line.trim().split(' ').next().unwrap().to_owned();
    let held = name(text.lines().find(|l| l.contains("binary.i32 40, ")).unwrap());
    assert!(text.contains(", 2097148"), "the last slot, less the entry: {text}");
    let slot = format!("Add {held}, 3");
    let slot = name(text.lines().find(|l| l.contains(&slot)).unwrap());
    assert_eq!(lines(&text, "Shl"), [format!("{slot}, 2")], "{text}");
    assert_eq!(lines(&text, "createHandleFromHeap"), [format!("218, {slot}, 0, 0")], "{text}");
}

/// The furthest entry decides, whatever the order; an index that the program
/// makes is held behind its sum, and so is every entry of a table that may end
/// outside the heap.
#[test]
fn the_entries_of_a_table_share_one_limit() {
    let limits = |chosen: bool, whole_tables: bool| -> Vec<String> {
        let mut b = Build::new([64, 1, 1]);
        let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
        let which = b.input(Input::RootConstant { slot: 2, word: 0 }, Ty::U32);
        let entries = [(3, None), (40, None), (7, None), (100, Some(which))];
        for &(n, index) in &entries[..if chosen { 4 } else { 3 }] {
            let resource = b.resource(Class::Read, Shape::Structured { stride: 20 }, entry(n));
            let x = b.load(Binding { resource, index, per_lane: false }, bytes(None, 0), Ty::U32);
            b.store(whole(out), bytes(None, 4 * n), x);
        }
        let text = listing(&b.finish(), &Engine { whole_tables, ..Default::default() });
        let held = text.lines().filter(|l| l.contains("binary.i32 40, "));
        held.map(|l| l.rsplit(", ").next().unwrap().to_owned()).collect()
    };
    assert_eq!(limits(false, true), ["2097111"]);
    assert_eq!(limits(true, true), ["2097111", "2097151"]);
    assert_eq!(limits(true, false), ["2097151"; 4]);
}

#[test]
fn only_an_index_that_differs_between_lanes_is_marked() {
    for per_lane in [false, true] {
        let text = one_read(Shape::Bytes, Bound::Heap, Some(0), per_lane);
        let end = if per_lane { ", 0, -1" } else { ", 0, 0" };
        assert!(lines(&text, "createHandleFromHeap")[0].ends_with(end), "{text}");
    }
}

#[test]
fn what_is_read_is_bound_and_nothing_else() {
    let register = |class, space, index| RootBinding { class, register: Register { space, index } };
    let mut p = sums();
    p.resources.push(Resource { bound: Bound::Root { slot: 9 }, ..p.resources[3].clone() });
    let shader = Writer::default().write(&p, &Engine::default(), &OPTIONS).unwrap();
    let expected = [
        // Root constants 0, the word of table 1, its constant view at entry 0.
        register(BindingClass::Constants, 2, 0),
        register(BindingClass::Constants, 3, 1),
        register(BindingClass::Constants, 0x101, 0),
        register(BindingClass::Read, 1, 2),
        register(BindingClass::Read, 1, 255),
    ];
    assert_eq!(shader.bindings, expected);
}

#[test]
fn the_output_depends_on_the_arguments_alone() {
    let mut used = Writer::default();
    let mut write = |p: &Clean| used.write(p, &Engine::default(), &OPTIONS).unwrap();
    let first = write(&sums());
    let mut other = Build::new([4, 1, 1]);
    let out = other.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 3 });
    let seven = other.u32(7);
    other.store(whole(out), bytes(None, 0), seven);
    write(&other.finish());
    assert_eq!(write(&sums()), first);
    let elsewhere = std::thread::spawn(|| Writer::default().write(&sums(), &Engine::default(), &OPTIONS));
    assert_eq!(elsewhere.join().unwrap().unwrap(), first);
}

/// A thread that does `what` with a 2D texture of `channels`, bound at entry 3,
/// at texel or place (0, 0).
fn one_look(class: Class, shape: Shape, channels: u8, ty: Ty, what: impl FnOnce(&mut Build, Binding) -> What) -> Clean {
    let mut b = Build::new([64, 1, 1]);
    let r = b.resource(class, shape, entry(3));
    b.p.resources[0].channels = channels;
    let sampler = b.resource(Class::Sampler, Shape::Sampler { compares: false }, Bound::Heap);
    let index = Some(b.u32(6));
    let what = what(&mut b, Binding { resource: sampler, index, per_lane: false });
    let samples = matches!(what, What::Sample { .. } | What::Gather { .. });
    let zero = if samples { b.f32(0.0) } else { b.u32(0) };
    let at = Address::Texel(std::array::from_fn(|k| (k < shape.coordinates()).then_some(zero)));
    let v = b.access(Some(whole(r)), at, what, ty);
    if matches!(what, What::Store { .. }) {
        b.line(Stmt::Do(v));
        return b.finish();
    }
    b.line(Stmt::Let(v));
    let first = if ty.width == 1 { v } else { b.make(Op::Part(0), Ty::one(ty.scalar), &[v]) };
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
    b.store(whole(out), bytes(None, 0), first);
    b.finish()
}

const PLAIN: Shape = Shape::Texture2D { array: false, samples: false };

#[test]
fn a_view_of_whole_numbers_says_so() {
    for (of, number) in [(Scalar::F32, 9), (Scalar::F16, 8), (Scalar::U32, 5), (Scalar::I32, 4), (Scalar::U16, 3)] {
        let load = |_: &mut Build, _| What::Load { mask: 3, level: None };
        let text = listing(&one_look(Class::Read, PLAIN, 2, Ty::of(of, 2), load), &Engine::default());
        assert_eq!(count(&text, &format!(", (2 {})", number | 2 << 8)), 1, "{text}");
    }
    let store = |b: &mut Build, _| What::Store { mask: 1, data: b.u32(1) };
    let text = listing(&one_look(Class::Write, PLAIN, 1, Ty::U32, store), &Engine::default());
    assert_eq!(count(&text, &format!(", (4098 {})", 5 | 1 << 8)), 1, "{text}");
}

/// The title's views of its networks' numbers are `R16_UINT` and
/// `R16G16B16A16_UINT`: a float declared over them is undefined.
#[test]
fn halves_in_a_typed_buffer_go_as_whole_numbers() {
    const TYPED_BUFFER: u32 = 10;
    const WRITTEN: u32 = 1 << 12;
    for (class, written) in [(Class::Read, 0), (Class::Write, WRITTEN)] {
        for (channels, mask) in [(1, 1), (4, 15)] {
            let load = |_: &mut Build, _| What::Load { mask, level: None };
            for (of, number, name) in [(Scalar::F16, 5, "bufferLoad.i32"), (Scalar::F32, 9, "bufferLoad.f32")] {
                let ty = Ty::of(of, channels);
                let text = listing(&one_look(class, Shape::Texels, channels, ty, load), &Engine::default());
                let props = format!(", ({} {})", TYPED_BUFFER | written, number | u32::from(channels) << 8);
                assert_eq!(count(&text, &props), 1, "{text}");
                assert_eq!(lines(&text, name).len(), 1, "{text}");
            }
        }
    }
    let store = |b: &mut Build, _| What::Store { mask: 1, data: b.constant(Scalar::F16, 0x3C00) };
    let text = listing(&one_look(Class::Write, Shape::Texels, 1, Ty::one(Scalar::F16), store), &Engine::default());
    assert_eq!(count(&text, &format!(", ({} {})", TYPED_BUFFER | WRITTEN, 5 | 1 << 8)), 1, "{text}");
    assert_eq!(lines(&text, "bufferStore.i32").len(), 1, "{text}");
}

fn exact(b: &mut Build, sampler: Binding) -> Sampling {
    Sampling { sampler, level: Level::Exact(b.f32(1.0)), against: None, offset: [None; 3], least: None }
}

#[test]
fn a_sampler_of_the_heap_is_held_inside_it() {
    let sample = |b: &mut Build, s| What::Sample { mask: 15, how: exact(b, s) };
    let p = one_look(Class::Read, PLAIN, 4, Ty::of(Scalar::F32, 4), sample);
    let text = listing(&p, &Engine::default().with_samplers(&p));
    assert!(lines(&text, "createHandleFromHeap")[1].ends_with(", -1, 0"), "{text}");
    assert_eq!(lines(&text, "binary.i32"), ["40, %4, 2097148", "40, 6, 1023"], "{text}");
}

#[test]
fn what_no_operation_does_is_refused_by_name() {
    let refused = |p: &Clean| Writer::default().write(p, &Engine::default(), &OPTIONS).unwrap_err().to_string();
    let four = Ty::of(Scalar::F32, 4);
    let load = |_: &mut Build, _| What::Load { mask: 15, level: None };
    let cube = Shape::Cube { array: false };
    assert_eq!(refused(&one_look(Class::Read, cube, 4, four, load)), "a cube read texel by texel");
    let some = |b: &mut Build, _| What::Store { mask: 1, data: b.u32(1) };
    let p = one_look(Class::Write, PLAIN, 4, Ty::U32, some);
    assert_eq!(refused(&p), "a store of some components of a texel");
    let finest = |b: &mut Build, s| {
        let how = exact(b, s);
        What::Sample { mask: 15, how: Sampling { least: Some(b.f32(1.0)), ..how } }
    };
    let p = one_look(Class::Read, PLAIN, 4, four, finest);
    assert_eq!(refused(&p), "a finest level beside a level the program names");
    let gather = |b: &mut Build, s| What::Gather { channel: 0, how: exact(b, s) };
    let p = one_look(Class::Read, PLAIN, 4, four, gather);
    assert_eq!(refused(&p), "a gather at a level of its own, and a sampler without a black border");
}

#[test]
fn an_operation_without_a_rule_is_refused_by_name() {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
    let x = b.u32(1);
    let least = b.make(Op::ScanBelow(Scan::UnsignedMin), Ty::U32, &[x]);
    b.store(whole(out), bytes(None, 0), least);
    let refused = Writer::default().write(&b.finish(), &Engine::default(), &OPTIONS).unwrap_err();
    assert_eq!(refused.to_string(), "the operation ScanBelow(UnsignedMin)");
}

/// The least and the most lanes of a wave, as the module says them.
fn lanes_named(p: &Clean, options: &Options) -> [u32; 2] {
    let dxil = Writer::default().write(p, &Engine::default().with_samplers(p), options).unwrap().dxil;
    let part = dxil.windows(4).position(|w| w == b"PSV0").unwrap() + 8 + 4 + 16;
    [0, 4].map(|n| u32::from_le_bytes(dxil[part + n..][..4].try_into().unwrap()))
}

#[test]
fn a_wave_is_named_in_the_module_and_beside_it() {
    let mut p = sums();
    assert_eq!(lanes_named(&p, &OPTIONS), [0, u32::MAX]);
    p.wave = 32;
    assert_eq!(lanes_named(&p, &OPTIONS), [32, 32]);
}

/// Each asks its quad and nothing else of other lanes; the passes make reads of
/// lanes by number of it, and number the threads by the lanes.
#[test]
fn a_program_that_asks_its_quad_names_the_consoles_wave() {
    let asks: [fn(&mut Build, Value) -> Value; 3] = [
        |b, x| {
            let texels = b.resource(Class::Read, PLAIN, entry(3));
            let sampler = b.resource(Class::Sampler, Shape::Sampler { compares: false }, Bound::Heap);
            let index = Some(b.u32(6));
            let sampler = Binding { resource: sampler, index, per_lane: false };
            let how = Sampling { sampler, level: Level::Implicit, against: None, offset: [None; 3], least: None };
            let at = Address::Texel(std::array::from_fn(|k| (k < 2).then_some(x)));
            let v = b.access(Some(whole(texels)), at, What::Sample { mask: 1, how }, Ty::F32);
            b.line(Stmt::Let(v));
            v
        },
        |b, x| b.make(Op::CoarseDx, Ty::F32, &[x]),
        |b, x| b.make(Op::QuadSwizzle(0xB1), Ty::F32, &[x]),
    ];
    for (n, ask) in asks.into_iter().enumerate() {
        let mut b = Build::new([8, 8, 1]);
        let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
        let thread = b.input(Input::GroupIndex, Ty::U32);
        let x = b.make(Op::UnsignedToFloat, Ty::F32, &[thread]);
        let v = ask(&mut b, x);
        let four = b.u32(4);
        let own = b.make(Op::IntMul, Ty::U32, &[thread, four]);
        b.store(whole(out), bytes(own, 0), v);
        let p = b.finish();
        assert_eq!((p.wave, p.looks_across()), (64, false));
        assert_eq!(lanes_named(&p, &OPTIONS), [64, 64], "way {n}");
        // A card without that size runs it in waves of 32, which hold whole
        // quads too.
        let small = Options { waves: Waves { most: 32, ..OPTIONS.waves }, ..OPTIONS };
        assert_eq!(lanes_named(&p, &small), [32, 32], "way {n}");
    }
}

#[test]
fn a_value_that_is_not_made_where_it_is_read_is_refused() {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, entry(0));
    let thread = b.input(Input::DispatchThread(0), Ty::U32);
    let one = b.u32(1);
    let first = b.less(thread, one);
    let mut inside = one;
    b.choose(first, |b| inside = b.make(Op::IntAdd, Ty::U32, &[thread, one]), |_| {});
    b.store(whole(out), bytes(None, 0), inside);
    let why = Writer::default().write(&b.finish(), &Engine::default(), &OPTIONS).unwrap_err();
    assert!(why.to_string().contains("outside the block that makes it"), "{why}");
}

/// Through a slot the program computes a ray is traced only where the slot
/// holds a scene, and so is every question whether there is a triangle.
#[test]
fn a_scene_of_a_computed_slot_is_asked_for_first() {
    let known = listing(&crate::queries::program(false, None, false), &Engine::default());
    let chosen = listing(&crate::queries::program(true, None, false), &Engine::default());
    let branches = |t: &str| t.lines().filter(|l| l.trim_start().starts_with("if ")).count();
    for (text, traced) in [(&known, 0), (&chosen, 3)] {
        assert_eq!(["TraceRayInline", "Proceed"].map(|what| count(text, what)), [1, 1], "{text}");
        assert_eq!(branches(text), 3 + traced, "{text}");
    }
    assert!(!known.contains(&0xC000_0000u32.to_string()));
    let word = [0xC000_0000u32.to_string(), (0xC000_0000u32 as i32).to_string()];
    assert!(word.iter().any(|w| chosen.contains(w)), "{chosen}");
}

#[test]
fn a_ray_in_one_branch_and_its_walk_behind_it_is_refused() {
    let mut p = crate::queries::program(false, None, false);
    let main = p.main.0 as usize;
    let trace = |p: &Clean, s: &Stmt| matches!(*s, Stmt::Do(v) if matches!(p.def(v).op, Op::Access(a) if matches!(p.access(a).what, What::Trace(_))));
    let at = p.bodies[main].iter().position(|s| trace(&p, s)).unwrap();
    let line = p.bodies[main][at];
    let yes = p.add(Def { op: Op::Constant(1), ty: Ty::BOOL, args: [Value::NONE; 4], uniform: true, precise: false, place: 0 });
    p.bodies.extend([vec![line], vec![]]);
    let n = p.bodies.len() as u32;
    p.bodies[main][at] = Stmt::If { when: yes, then: Body(n - 2), other: Body(n - 1) };
    let why = Writer::default().write(&p, &Engine::default(), &OPTIONS).unwrap_err();
    assert!(why.to_string().contains("may not be traced"), "{why}");
}

/// The host of the tool, with a register for each view at a fixed entry too.
struct Registers(Engine);

impl Host for Registers {
    fn root_constants(&self, slot: u8) -> Register {
        self.0.root_constants(slot)
    }

    fn place(&self, r: &Resource, chosen: bool) -> Result<At, &'static str> {
        Ok(match self.0.place(r, chosen)? {
            At::Slot(slot) if !chosen && slot.table.is_some() && r.class != Class::Sampler => {
                At::Entry { register: Register { space: 0x101, index: slot.entry }, slot }
            }
            place => place,
        })
    }
}

/// The handles of `p` from registers of table 1, and from the heap; whether
/// the start of the table was read; the features.
fn found(p: &Clean) -> (usize, usize, bool, u64) {
    let mut w = Writer::default();
    let entry = w.build(p, &Registers(Engine::default()), &OPTIONS).unwrap();
    w.module.serialise(false).unwrap();
    let text = w.module.listing();
    let of = |what: &str, holds: &str| lines(&text, what).iter().filter(|l| l.contains(holds)).count();
    (of("createHandleFromBinding", " 257 "), of("createHandleFromHeap", ""), count(&text, "(1 1 3 2)") > 0, entry.flags)
}

/// The driver finds it from the table alone: no sum, no shift, and the start of
/// the table is not read.
#[test]
fn a_view_at_a_fixed_entry_is_taken_from_its_register() {
    let load = |_: &mut Build, _| What::Load { mask: 3, level: None };
    let picture = one_look(Class::Read, PLAIN, 2, Ty::of(Scalar::F32, 2), load);
    let store = |b: &mut Build, _| What::Store { mask: 1, data: b.u32(1) };
    let written = one_look(Class::Write, PLAIN, 1, Ty::U32, store);
    for (p, class) in [(picture, BindingClass::Read), (written, BindingClass::Write)] {
        let (registers, heap, start, flags) = found(&p);
        assert_eq!((registers, heap, start), (1, 0, false));
        // No raw buffer but the one the first program writes to by its root.
        assert_eq!(flags >> 4 & 1, u64::from(class == BindingClass::Read));
        let shader = Writer::default().write(&p, &Registers(Engine::default()), &OPTIONS).unwrap();
        assert!(shader.bindings.contains(&RootBinding { class, register: Register { space: 0x101, index: 3 } }));
    }
}

/// The word of the slot is as far from that of the table's first as the entry
/// says. It needs no slot, and no bound: there are words behind every table.
#[test]
fn the_start_of_a_view_with_a_register_is_read_without_its_slot() {
    let mut b = Build::new([64, 1, 1]);
    let r = b.resource(Class::Read, Shape::Structured { stride: 20 }, entry(3));
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
    let x = b.load(whole(r), bytes(None, 0), Ty::U32);
    b.store(whole(out), bytes(None, 0), x);
    let p = b.finish();
    let (registers, heap, start, _) = found(&p);
    assert_eq!((registers, heap, start), (1, 0, true));
    let mut w = Writer::default();
    w.build(&p, &Registers(Engine::default()), &OPTIONS).unwrap();
    w.module.serialise(false).unwrap();
    let text = w.module.listing();
    let ends = |what: &str, end: &str| lines(&text, what).iter().filter(|l| l.ends_with(end)).count();
    // The byte of the table by 32 for the slot, by 4 for its word.
    assert_eq!((ends("LShr", ", 3"), ends("LShr", ", 5"), ends("Add", ", 12")), (1, 0, 1), "{text}");
    assert_eq!((ends("LShr", ", 26"), ends("And", ", 15"), count(&text, "binary.i32 40, ")), (1, 1, 0), "{text}");
}

/// A register is declared once, with one type.
#[test]
fn a_view_read_as_two_types_takes_one_of_them_from_the_heap() {
    let mut b = Build::new([64, 1, 1]);
    let r = b.resource(Class::Read, PLAIN, entry(3));
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
    let zero = b.u32(0);
    for (n, scalar) in [Scalar::F32, Scalar::F16, Scalar::F32].into_iter().enumerate() {
        let at = Address::Texel([Some(zero), Some(zero), None, None]);
        let v = b.access(Some(whole(r)), at, What::Load { mask: 1, level: None }, Ty::one(scalar));
        b.line(Stmt::Let(v));
        let v = if scalar == Scalar::F16 { b.make(Op::FromHalf, Ty::F32, &[v]) } else { v };
        b.store(whole(out), bytes(None, 4 * n as u32), v);
    }
    let (registers, heap, start, _) = found(&b.finish());
    assert_eq!((registers, heap, start), (1, 1, true));
}

#[test]
fn more_than_eight_written_registers_are_a_feature() {
    let many = |count: u32| {
        let mut b = Build::new([1; 3]);
        let one = b.u32(1);
        for n in 0..count {
            let r = b.resource(Class::Write, Shape::Bytes, entry(n));
            b.store(whole(r), bytes(None, 0), one);
        }
        found(&b.finish()).3 >> 15 & 1
    };
    assert_eq!([8, 9].map(many), [0, 1]);
}

/// A row of root constants and one of a constant view by their numbers, and one
/// that a number of the view chooses.
fn rows(stage: Stage) -> Clean {
    let mut b = Build::new([1; 3]);
    b.p.stage = stage;
    let view = b.resource(Class::Constants, Shape::Bytes, Bound::Root { slot: 1 });
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
    let x = b.input(Input::RootConstant { slot: 2, word: 5 }, Ty::U32);
    let y = b.load(whole(view), bytes(None, 32), Ty::U32);
    let sixteen = b.u32(16);
    let at = b.make(Op::IntMul, Ty::U32, &[y, sixteen]);
    let z = b.load(whole(view), bytes(at, 0), Ty::U32);
    for (n, v) in (0..).zip([x, y, z]) {
        b.store(whole(out), bytes(None, 4 * n), v);
    }
    b.finish()
}

#[test]
fn a_card_with_stale_rows_is_not_told_which_row_it_reads() {
    let card = Options { faults: Faults::NVIDIA, ..OPTIONS };
    // The rows that the listing has as numbers.
    let known = |p: &Clean, options: &Options| {
        let mut w = Writer::default();
        w.build(p, &Engine::default(), options).unwrap();
        w.module.serialise(false).unwrap();
        let text = w.module.listing();
        let rows = lines(&text, "cbufferLoadLegacy.i32");
        let row = |l: &str| l.rsplit(", ").next().unwrap().trim_end_matches(')').to_owned();
        (rows.len(), rows.iter().filter(|l| !row(l).starts_with('%')).count())
    };
    // The one that is left is the row of the unknown 0 itself.
    assert_eq!(known(&rows(Stage::Vertex), &card), (4, 1));
    assert_eq!(known(&rows(Stage::Vertex), &OPTIONS), (3, 2));
    assert_eq!(known(&rows(Stage::Compute { threads: [1; 3] }), &card), (3, 2));
    let why = Writer::default().write(&rows(Stage::Vertex), &Registers(Engine::default()), &card).unwrap_err();
    assert!(why.to_string().contains("the driver may not know"), "{why}");
}
