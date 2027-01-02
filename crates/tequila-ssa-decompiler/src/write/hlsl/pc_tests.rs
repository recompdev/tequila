// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! The PC text of small programs: what our DXIL does, in the words of HLSL.

#[path = "../../../tests/common/host.rs"]
#[allow(dead_code, reason = "the tool uses all of it")]
mod host;

use super::pc;
use crate::build::{Build, bytes, whole};
use crate::clean::*;
use crate::write::dxil::Writer;
use crate::write::hlsl::{Names, print};
use host::{Engine, OPTIONS};

fn text(p: &Clean) -> String {
    let host = Engine::default().with_samplers(p);
    // Never one of them alone.
    Writer::default().write(p, &host, &OPTIONS).unwrap();
    pc(p, &host, &OPTIONS).unwrap()
}

/// A program that stores what `f` makes of the words 0 and 1 of a root view.
fn of_floats(f: impl FnOnce(&mut Build, Value, Value) -> Value) -> String {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
    let from = b.resource(Class::Read, Shape::Bytes, Bound::Root { slot: 1 });
    let [x, y] = [0, 4].map(|at| b.load(whole(from), bytes(None, at), Ty::F32));
    let made = f(&mut b, x, y);
    b.store(whole(out), bytes(None, 0), made);
    text(&b.finish())
}

/// The index of a descriptor starts at 0 where another join starts with
/// nothing, and the slot is held inside the heap.
#[test]
fn an_index_nothing_was_stored_in_is_zero() {
    let program = |names: bool| {
        let mut b = Build::new([1; 3]);
        let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
        let heap = b.resource(Class::Read, Shape::Bytes, Bound::Heap);
        let thread = b.input(Input::GroupIndex, Ty::U32);
        let nine = b.u32(9);
        let small = b.less(thread, nine);
        b.p.joins.push(Ty::U32);
        b.choose(small, |b| b.line(Stmt::Set(Join(0), thread)), |_| {});
        let k = b.read(Join(0));
        let on = Binding { resource: heap, index: Some(k), per_lane: true };
        let x = if names { b.load(on, bytes(None, 0), Ty::U32) } else { k };
        b.store(whole(out), bytes(None, 0), x);
        text(&b.finish())
    };
    assert!(program(false).contains("    uint j0;\n"), "{}", program(false));
    let named = program(true);
    assert!(named.contains("    uint j0 = (uint)0;\n"), "{named}");
    assert!(named.contains("_at = min("), "{named}");
    assert!(named.contains("ResourceDescriptorHeap[NonUniformResourceIndex("), "{named}");
}

/// On a way where nothing was stored the read itself is 0, as in DXIL.
#[test]
fn a_join_nobody_set_reads_as_zero() {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
    b.p.joins.push(Ty::U32);
    let k = b.read(Join(0));
    b.store(whole(out), bytes(None, 0), k);
    let text = text(&b.finish());
    assert!(text.contains("u0_1.Store<uint>(0u, (uint)(0));"), "{text}");
}

/// One operation for one: no function is found again in the lines, and no word
/// of HLSL is taken that says a little more.
#[test]
fn a_value_is_what_dxil_makes_of_it() {
    let sum = of_floats(|b, x, y| b.make(Op::Fused, Ty::F32, &[x, y, x]));
    assert!(sum.contains("mad(") && sum.contains("-Gis"), "{sum}");
    let apart = of_floats(|b, x, y| {
        let not = b.make(Op::Compare(Compare::FloatLtGt), Ty::BOOL, &[x, y]);
        let less = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[x, y]);
        let both = b.make(Op::BoolAnd, Ty::BOOL, &[not, less]);
        b.make(Op::Select, Ty::F32, &[both, x, y])
    });
    // `!=` holds for a NaN, and `&&` and `? :` are branches.
    assert!(!apart.contains("!=") && !apart.contains("&&") && !apart.contains('?'), "{apart}");
    assert!(apart.contains("select(and(or("), "{apart}");
}

#[test]
fn the_console_text_has_none_of_it() {
    let mut b = Build::new([1; 3]);
    let from = b.resource(Class::Read, Shape::Bytes, Bound::Table { slot: 1, dword: 8, count: Some(1) });
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
    let x = b.load(whole(from), bytes(None, 0), Ty::U32);
    b.store(whole(out), bytes(None, 0), x);
    let p = b.finish();
    assert!(text(&p).contains("DescriptorHeap[") && !text(&p).contains("RootSignature"));
    let text = print(&p, &Names::default()).unwrap();
    assert!(text.contains("RootSignature") && !text.contains("DescriptorHeap["), "{text}");
}

/// What follows a branch that ends stays in its own arm of a chain.
#[test]
fn the_rest_behind_an_else_if_that_returns_is_not_run_by_the_first_arm() {
    let mut b = Build::new([64, 1, 1]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
    let thread = b.input(Input::GroupIndex, Ty::U32);
    let [one, two, three, four] = [1, 2, 3, 4].map(|k| b.u32(k));
    let first = b.less(thread, one);
    let second = b.less(thread, two);
    b.choose(first, |b| b.store(whole(out), bytes(None, 0), one), |b| {
        b.choose(
            second,
            |b| {
                b.store(whole(out), bytes(None, 4), three);
                b.line(Stmt::Return);
            },
            |b| b.store(whole(out), bytes(None, 8), four),
        );
    });
    let p = b.finish();
    for text in [text(&p), print(&p, &Names::default()).unwrap()] {
        let rest = text.split("return;\n").nth(1).unwrap();
        assert!(rest.trim_start().starts_with("}\n    else\n    {\n"), "{text}");
    }
}
