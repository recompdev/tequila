// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! What the lines of a raw buffer promise of their address.

use crate::build::{Build, bytes, entry, whole};
use crate::clean::*;
use crate::savings::Savings;
use crate::write::dxil::{Options, Writer};
use super::{OPTIONS, host::Engine};

/// The last operand of each load and store of `p`'s raw buffers.
fn promised(p: &Clean, host: &Engine, aligned: bool) -> Vec<u32> {
    let savings = if aligned { Savings::NONE.with("aligned", true).unwrap() } else { Savings::NONE };
    let mut w = Writer::default();
    w.build(p, host, &Options { savings, ..OPTIONS }).unwrap();
    w.module.serialise(false).unwrap();
    let text = w.module.listing();
    let raw = text.lines().filter(|l| l.contains("rawBufferLoad.") || l.contains("rawBufferStore."));
    raw.map(|l| l.trim_end().rsplit(", ").next().unwrap().parse().unwrap()).collect()
}

const FOUR: Ty = Ty { scalar: Scalar::U32, width: 4 };

/// A read of `ty` at `number * times + fixed` of a buffer at `bound`, and its
/// store to a buffer of a table at the same place.
fn copy(bound: Bound, ty: Ty, times: u32, fixed: u32) -> Clean {
    let mut b = Build::new([8, 8, 1]);
    let from = b.resource(Class::Read, Shape::Bytes, bound);
    let to = b.resource(Class::Write, Shape::Bytes, entry(4));
    let n = b.input(Input::GroupIndex, Ty::U32);
    let times = b.u32(times);
    let at = b.make(Op::IntMul, Ty::U32, &[n, times]);
    let v = b.load(whole(from), bytes(at, fixed), ty);
    b.store(whole(to), bytes(at, fixed), v);
    b.finish()
}

#[test]
fn a_line_promises_what_its_offset_shows() {
    let host = Engine::default();
    for (times, fixed, on) in [(16, 0, 16), (64, 32, 16), (16, 8, 8), (8, 0, 8), (8, 16, 8), (4, 16, 4), (16, 4, 4), (3, 0, 4), (1, 0, 4)] {
        let p = copy(entry(3), FOUR, times, fixed);
        assert_eq!(promised(&p, &host, true), [on, on], "{times} n + {fixed}");
        assert_eq!(promised(&p, &host, false), [4, 4]);
    }
}

/// One word is never wider than its own size.
#[test]
fn one_word_says_no_more_than_its_size() {
    assert_eq!(promised(&copy(entry(3), Ty::U32, 16, 0), &Engine::default(), true), [4, 4]);
}

/// A root address is one of a word, whatever stands behind it.
#[test]
fn a_root_view_is_on_a_word() {
    let p = copy(Bound::Root { slot: 2 }, FOUR, 16, 0);
    assert_eq!(promised(&p, &Engine::default(), true), [4, 16]);
}

/// With a driver whose views start where the console's do no start is on more.
#[test]
fn a_view_that_starts_where_the_consoles_does_is_on_a_word() {
    let exact = Engine { starts_on_16: false, ..Default::default() };
    assert_eq!(promised(&copy(entry(3), FOUR, 16, 0), &exact, true), [4, 4]);
}

/// The bytes the descriptor's word says stand in front are of no known number,
/// and neither is an element whose size it says. Elements of 16 bytes start on
/// 16, or the host refuses them.
#[test]
fn what_the_descriptor_says_is_no_promise() {
    for (stride, on) in [(0, 4), (24, 4), (16, 16), (32, 16)] {
        let mut b = Build::new([8, 8, 1]);
        let from = b.resource(Class::Read, Shape::Structured { stride }, entry(3));
        let to = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
        let n = b.input(Input::GroupIndex, Ty::U32);
        let v = b.load(whole(from), Address::Element { index: n, byte: Offset::default() }, FOUR);
        b.store(whole(to), bytes(None, 0), v);
        let all = promised(&b.finish(), &Engine::default(), true);
        assert_eq!(all.iter().max(), Some(&on), "stride {stride}: {all:?}");
    }
}
