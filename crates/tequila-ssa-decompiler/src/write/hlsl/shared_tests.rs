use super::shared;
use crate::build::{Build, bytes, entry, whole};
use crate::clean::*;

const WORD: Ty = Ty::U32;
const HALF: Ty = Ty::one(Scalar::U16);

/// Group memory of 512 bytes; a thread number below 64, and it in words.
fn start() -> (Build, Value, Value) {
    let mut b = Build::new([64, 1, 1]);
    b.p.group_bytes = 512;
    let thread = b.input(Input::GroupIndex, WORD);
    let two = b.u32(2);
    let at = b.make(Op::ShiftLeft, WORD, &[thread, two]);
    (b, thread, at)
}

fn arrays(b: Build) -> Vec<(u32, Scalar, u32)> {
    let p = b.finish();
    shared(&p).unwrap().iter().map(|s| (s.start, s.scalar, s.count())).collect()
}

/// The lines of a program that name group memory.
fn lines(mut b: Build, seen: &[Value]) -> Vec<String> {
    let out = b.resource(Class::Write, Shape::Bytes, entry(0));
    let none = b.constant(Scalar::U16, 0);
    for (k, &v) in seen.iter().enumerate() {
        let v = if b.p.ty(v).scalar.bits() == 16 { b.make(Op::PackHalves, WORD, &[v, none]) } else { v };
        b.store(whole(out), bytes(None, 4 * k as u32), v);
    }
    let text = crate::write::hlsl::print(&b.finish(), &crate::write::hlsl::Names::default()).unwrap();
    text.lines().map(str::trim).filter(|l| l.contains("g[") || l.contains(" g") || l.starts_with('g')).map(String::from).collect()
}

#[test]
fn accesses_that_never_meet_are_of_two_arrays() {
    let (mut b, _, at) = start();
    let x = b.f32(1.0);
    let one = b.u32(1);
    b.store(None, bytes(at, 0), one);
    b.store(None, bytes(at, 256), x);
    assert_eq!(arrays(b), [(0, Scalar::U32, 64), (256, Scalar::F32, 64)]);
}

#[test]
fn accesses_that_can_meet_are_of_one() {
    let (mut b, thread, at) = start();
    let one = b.u32(1);
    b.store(None, bytes(at, 0), one);
    b.load(None, bytes(at, 128), WORD);
    // Three words at once end behind the last of the others.
    let three = b.u32(12);
    let far = b.make(Op::IntMul, WORD, &[thread, three]);
    b.load(None, bytes(far, 0), Ty::of(Scalar::U32, 3));
    assert_eq!(arrays(b), [(0, Scalar::U32, 128)]);
}

/// Nothing is known of where it ends, or it wraps: it can be anywhere behind.
#[test]
fn a_place_without_a_limit_reaches_the_end() {
    let (mut b, _, at) = start();
    let one = b.u32(1);
    b.store(None, bytes(at, 0), one);
    let any = b.load(None, bytes(at, 0), WORD);
    b.load(None, bytes(any, 128), WORD);
    b.store(None, bytes(at, 256), one);
    assert_eq!(arrays(b), [(0, Scalar::U32, 128)]);
    let (mut b, _, at) = start();
    let one = b.u32(1);
    b.store(None, bytes(at, 256), one);
    b.load(None, bytes(at, 0u32.wrapping_sub(16)), WORD);
    assert_eq!(arrays(b), [(0, Scalar::U32, 128)]);
}

/// The size of the whole is rounded up; the last array ends where it is used.
#[test]
fn atomics_are_whole_numbers_and_the_end_is_the_last_use() {
    let (mut b, _, at) = start();
    let (one, x) = (b.u32(1), b.f32(1.0));
    b.store(None, bytes(None, 4), x);
    b.store(None, bytes(None, 4), x);
    b.atomic(None, bytes(None, 4), Atomic::Add, one, None);
    b.store(None, bytes(at, 8), x);
    assert_eq!(arrays(b), [(0, Scalar::U32, 2), (8, Scalar::F32, 64)]);
}

/// Words of no known end stop where halves of their own begin: an array has
/// one size of element.
#[test]
fn halves_that_are_written_are_an_array() {
    let (mut b, _, at) = start();
    let (one, half) = (b.u32(1), b.constant(Scalar::U16, 1));
    b.store(None, bytes(at, 0), one);
    let any = b.load(None, bytes(at, 0), WORD);
    let word = b.load(None, bytes(any, 0), WORD);
    b.store(None, bytes(None, 256), half);
    let seen = b.load(None, bytes(None, 256), HALF);
    let text = lines(b, &[word, seen]);
    assert_eq!(text[..2], ["groupshared uint g0[64];", "groupshared uint16_t g1[1];"], "{text:?}");
    assert!(text.iter().any(|l| l == "g1[0] = (uint16_t)1;"), "{text:?}");
}

#[test]
fn a_half_that_is_only_read_is_half_of_a_word() {
    let (mut b, _, at) = start();
    let one = b.u32(1);
    b.store(None, bytes(at, 0), one);
    let low = b.load(None, bytes(at, 4), HALF);
    let high = b.load(None, bytes(at, 6), HALF);
    let text = lines(b, &[low, high]);
    let expected = [
        "groupshared uint g[65];",
        "g[index] = 1;",
        "uint16_t v1 = (uint16_t)g[index + 1];",
        "uint16_t v2 = (uint16_t)(g[index + 1] >> 16);",
    ];
    assert_eq!(text, expected);
}

/// Behind the halves the first words could go on, and words that hold the
/// halves are not of another array.
#[test]
fn words_on_both_sides_of_halves_are_refused() {
    let why = |b: Build| shared(&b.finish()).unwrap_err().0;
    let (mut b, _, at) = start();
    let (one, half) = (b.u32(1), b.constant(Scalar::U16, 1));
    let any = b.load(None, bytes(at, 0), WORD);
    b.store(None, bytes(any, 0), one);
    b.store(None, bytes(None, 256), half);
    b.store(None, bytes(None, 260), one);
    assert_eq!(why(b), "group memory in words and in halves at one place");
    let (mut b, _, at) = start();
    let (one, half) = (b.u32(1), b.constant(Scalar::U16, 1));
    b.store(None, bytes(at, 128), one);
    b.store(None, bytes(None, 130), half);
    assert_eq!(why(b), "group memory in words and in halves at one place");
}

#[test]
fn words_and_halves_written_at_one_place_have_no_source() {
    let (mut b, _, at) = start();
    let (one, half) = (b.u32(1), b.constant(Scalar::U16, 1));
    b.store(None, bytes(at, 0), one);
    b.store(None, bytes(at, 0), half);
    let p = b.finish();
    assert_eq!(shared(&p).unwrap_err().0, "group memory in words and in halves at one place");
}
