//! The address of an access against the console's, computed over edge values.

use super::*;
use crate::build::{Build, whole};
use crate::clean::{Access, Bound, Input};
use crate::compute::compute;

const EDGES: [u32; 18] = [
    0, 1, 2, 3, 4, 7, 0x1000, 0x0CCC_CCCC, 0x0CCC_CCCD, 0x3FFF_FFFF, 0x4000_0000, 0x7FFF_F000, 0x7FFF_FFFF, 0x8000_0000,
    0xFFFF_F000, 0xFFFF_FFFC, 0xFFFF_FFFD, 0xFFFF_FFFF,
];

/// The value of `v` where the two root constants are `inputs`.
fn run(p: &Clean, v: Value, inputs: [u32; 2]) -> u32 {
    let d = p.def(v);
    if let Op::Input(Input::RootConstant { word, .. }) = d.op {
        return inputs[usize::from(word)];
    }
    let args: Vec<u32> = d.args.iter().filter(|&&a| a != Value::NONE).map(|&a| run(p, a, inputs)).collect();
    compute(d.op, Scalar::U32, Scalar::U32, &args).unwrap()
}

/// Lowers a load of `words` words at `at` and compares every address with the
/// sum the console makes: below 2 GiB the same, else past every buffer, with
/// room for the start of the view and the words of the access.
fn holds(shape: Shape, words: u8, at: impl Fn(Value, Value) -> Address, sum: impl Fn(u64, u64) -> u64) {
    let mut b = Build::new([1; 3]);
    let r = b.resource(Class::Read, shape, Bound::Heap);
    let [x, y] = [0, 1].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::U32));
    b.load(whole(r), at(x, y), Ty::of(Scalar::U32, words));
    let mut p = b.finish();
    while super::run(&mut p, &crate::write::dxil::tests::OPTIONS) {}
    let &[Access { at: Address::Bytes(at), .. }] = &p.accesses[..] else { panic!("{:?}", p.accesses) };
    for x in EDGES {
        for y in EDGES {
            let made = u64::from(at.value.map_or(0, |v| run(&p, v, [x, y]))) + u64::from(at.fixed);
            let console = sum(x.into(), y.into()) & !3;
            let end = made + u64::from(START) + 4 * u64::from(words);
            assert!(end <= 1 << 32, "{x:x} {y:x}: {made:x} wraps");
            let past = made >= u64::from(LAST_OF_TWO) - 0x1000 && console >= u64::from(LAST_OF_TWO) - 0x1000;
            assert!(made == console || past, "{x:x} {y:x}: {made:x}, the console {console:x}");
        }
    }
}

#[test]
fn an_address_never_wraps_into_the_buffer() {
    for stride in [4, 20, 64, 2048] {
        let shape = Shape::Structured { stride };
        for fixed in [0, 4, 12] {
            let element = |index, value| Address::Element { index, byte: Offset { value, fixed } };
            let start = |x: u64| x * u64::from(stride) + u64::from(fixed);
            holds(shape, 4, |x, _| element(x, None), |x, _| start(x));
            holds(shape, 1, |x, y| element(x, Some(y)), |x, y| start(x) + y);
        }
    }
    for fixed in [0, 1, 4, 6, 0x1000, 0x12_3456] {
        let at = |x, _| Address::Bytes(Offset { value: Some(x), fixed });
        holds(Shape::Bytes, 4, at, |x, _| x + u64::from(fixed));
    }
}

#[test]
fn fields_of_an_element_share_its_bound() {
    let mut b = Build::new([64, 1, 1]);
    let r = b.resource(Class::Read, Shape::Structured { stride: 48 }, Bound::Heap);
    let index = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32);
    let small = b.input(Input::GroupIndex, Ty::U32);
    for fixed in [0, 16, 32] {
        b.load(whole(r), Address::Element { index, byte: Offset { value: None, fixed } }, Ty::U32);
    }
    b.load(whole(r), Address::Element { index: small, byte: Offset::default() }, Ty::U32);
    let mut p = b.finish();
    while super::run(&mut p, &crate::write::dxil::tests::OPTIONS) {}
    // The same bound each time, the field left as a constant; none where the
    // index is known to be small.
    let bounds: Vec<u32> = p.values.iter().filter(|d| d.op == Op::UnsignedMin).map(|d| p.constant(d.args[1]).unwrap()).collect();
    assert_eq!(bounds, [LAST / 48; 3]);
    let fixed: Vec<u32> = p.accesses.iter().map(|a| if let Address::Bytes(o) = a.at { o.fixed } else { u32::MAX }).collect();
    assert_eq!(fixed, [0, 16, 32, 0]);
}

#[test]
fn a_buffer_without_a_size_has_no_limit() {
    let of = |bound: Bound| {
        let mut b = Build::new([1; 3]);
        let list = b.resource(Class::Read, Shape::Structured { stride: 48 }, bound.clone());
        let bytes = b.resource(Class::Write, Shape::Bytes, bound);
        let [x, y] = [0, 1].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::U32));
        b.load(whole(list), Address::Element { index: x, byte: Offset { value: Some(y), fixed: 4 } }, Ty::U32);
        b.load(whole(bytes), Address::Bytes(Offset { value: Some(x), fixed: 6 }), Ty::U32);
        let mut p = b.finish();
        while super::run(&mut p, &crate::write::dxil::tests::OPTIONS) {}
        p
    };
    let limits = |p: &Clean| p.values.iter().filter(|d| d.op == Op::UnsignedMin).count();
    assert_eq!(limits(&of(Bound::Heap)), 3);
    let p = of(Bound::Root { slot: 1 });
    assert_eq!(limits(&p), 0);
    // The console's sum, modulo 2^32, without its low bits.
    for x in EDGES {
        for y in EDGES {
            let made = |n: usize| {
                let Address::Bytes(at) = p.accesses[n].at else { panic!("{:?}", p.accesses[n]) };
                run(&p, at.value.unwrap(), [x, y]).wrapping_add(at.fixed)
            };
            assert_eq!(made(0), (x.wrapping_mul(48).wrapping_add(y) & !3).wrapping_add(4), "{x:x} {y:x}");
            assert_eq!(made(1), x.wrapping_add(6) & !3, "{x:x}");
        }
    }
}
