//! Loops over what the wave holds, with helper lanes that hold something else.

use super::*;
use crate::build::Build;
use crate::clean::*;
use crate::run::{Memory, Shaded, shade};
use crate::write::dxil::{Faults, tests::OPTIONS};

const CARD: Options = Options { faults: Faults::NVIDIA, ..OPTIONS };

#[derive(Debug, Clone, Copy, PartialEq)]
enum Leaves {
    /// `first(x) == x`.
    Equal,
    /// The same, kept in a join and asked behind it.
    Joined,
    /// The first lane's number itself is what is kept.
    Kept,
    /// Where no lane is left that wants more.
    NoneLeft,
}

/// Each lane goes round until its own number was the first one's, and writes
/// what it found.
fn program(leaves: Leaves) -> Clean {
    let place = Some(Place { row: 0, column: 0 });
    let own = Parameter { semantic: Semantic::Named("ID".into()), index: 0, ty: Ty::U32, interpolation: Interpolation::Flat, place };
    let target = Parameter { semantic: Semantic::Target, interpolation: Interpolation::None, ..own.clone() };
    let mut b = Build::new([1; 3]);
    b.p.stage = Stage::Pixel { early_depth: false };
    b.p.helpers = true;
    b.p.interface = Interface { inputs: vec![own], outputs: vec![target], primitives: vec![] };
    let x = b.input(Input::Parameter { number: 0, part: 0 }, Ty::U32);
    let (zero, one) = (b.u32(0), b.u32(1));
    let (found, left) = (b.join(zero), b.join(x));
    let no = b.constant(Scalar::Bool, 0);
    let kept = b.join(no);
    b.turns(|b, name| {
        let done = if leaves == Leaves::NoneLeft {
            let n = b.read(left);
            let more = b.make(Op::Compare(Compare::IntNe), Ty::BOOL, &[n, zero]);
            let any = b.make(Op::AnyLane, Ty::BOOL, &[more]);
            b.choose(
                more,
                |b| {
                    let less = b.make(Op::IntSub, Ty::U32, &[n, one]);
                    b.line(Stmt::Set(left, less));
                    let sum = b.read(found);
                    let sum = b.make(Op::IntAdd, Ty::U32, &[sum, one]);
                    b.line(Stmt::Set(found, sum));
                },
                |_| {},
            );
            b.make(Op::BoolNot, Ty::BOOL, &[any])
        } else {
            let mut first = b.make(Op::FirstLane, Ty::U32, &[x]);
            if leaves == Leaves::Kept {
                b.line(Stmt::Set(left, first));
                first = b.read(left);
            }
            let mine = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[first, x]);
            b.choose(mine, |b| b.line(Stmt::Set(found, first)), |_| {});
            mine
        };
        if leaves == Leaves::Joined {
            b.line(Stmt::Set(kept, done));
            let done = b.read(kept);
            b.choose(done, |b| b.line(Stmt::Break(name)), |_| {});
        } else {
            b.choose(done, |b| b.line(Stmt::Break(name)), |_| {});
        }
    });
    let found = b.read(found);
    b.write(Op::Output(0), &[found]);
    b.finish()
}

/// What the live pixels write. The others hold numbers that no live one has.
fn drawn(p: &Clean) -> Result<Vec<u32>, &'static str> {
    let numbers = [3, 91, 5, 92, 3, 5, 7, 7];
    let given = Shaded {
        inputs: vec![numbers.iter().map(|&n| [n, 0, 0, 0]).collect()],
        live: numbers.iter().map(|&n| n < 90).collect(),
        ..Shaded::default()
    };
    let shaded = shade(p, 8, given, &mut Memory::default())?;
    Ok(shaded.outputs[0].iter().map(|o| o[0]).collect())
}

#[test]
fn a_helper_lane_leaves_by_its_own_value() {
    // By the live lanes' value one that has none of theirs stays for ever.
    for leaves in [Leaves::Equal, Leaves::Joined, Leaves::Kept, Leaves::NoneLeft] {
        let mut after = program(leaves);
        assert!(run(&mut after, &CARD));
        check::check(&after).unwrap();
        assert_eq!(drawn(&after).unwrap(), [3, 0, 5, 0, 3, 5, 7, 7], "{leaves:?}");
    }
}

#[test]
fn where_the_helpers_count_nothing_changes() {
    let mut p = program(Leaves::Equal);
    assert!(!run(&mut p.clone(), &OPTIONS));
    p.helpers_count = true;
    assert!(!run(&mut p, &CARD));
}

/// The lanes that find themselves first read by their own index, which is the
/// first one's: a helper that finds itself has another.
#[test]
fn behind_its_branch_the_handle_is_each_lanes_own() {
    let mut p = program(Leaves::Equal);
    p.resources.push(Resource {
        class: Class::Read,
        shape: Shape::Bytes,
        element: Element::None,
        channels: 0,
        bound: Bound::Heap,
        layout: vec![],
        register: None,
        ordered: false,
    });
    let is_x = |d: &Def| d.op == Op::Input(Input::Parameter { number: 0, part: 0 });
    let x = Value(p.values.iter().position(is_x).unwrap() as u32);
    let on = Some(Binding { resource: ResourceId(0), index: Some(x), per_lane: false });
    let at = Address::Bytes(Offset { value: None, fixed: 0 });
    p.accesses.push(Access { on, at, what: What::Load { mask: 1, level: None }, field: None, coherent: false });
    let load = p.add(Def { op: Op::Access(AccessId(0)), ..*p.def(x) });
    let arm = p.bodies.iter().position(|lines| matches!(lines[..], [Stmt::Set(..)])).unwrap();
    p.bodies[arm].insert(0, Stmt::Let(load));
    assert!(run(&mut p, &CARD));
    check::check(&p).unwrap();
    assert!(p.accesses[0].on.unwrap().per_lane);
}
