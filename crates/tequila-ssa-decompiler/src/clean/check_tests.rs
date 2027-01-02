use super::*;
use crate::clean::{FloatMode, Interface, Stage};

fn program() -> Clean {
    Clean {
        stage: Stage::Compute { threads: [8, 8, 1] },
        interface: Interface::default(),
        wave: 64,
        float: FloatMode::default(),
        helpers: false,
        helpers_count: false,
        root: vec![],
        resources: vec![],
        group_bytes: 0,
        joins: vec![Ty::F32],
        values: vec![],
        accesses: vec![],
        bodies: vec![vec![]; 3],
        main: Body(0),
        routed: 0,
        turned: Default::default(),
    }
}

fn def(op: Op, ty: Ty, args: &[Value]) -> Def {
    let mut all = [Value::NONE; 4];
    all[..args.len()].copy_from_slice(args);
    Def { op, ty, args: all, uniform: false, precise: false, place: u32::MAX }
}

#[test]
fn a_value_is_not_seen_outside_its_block() {
    let mut p = program();
    let one = p.add(def(Op::Constant(1), Ty::F32, &[]));
    let yes = p.add(def(Op::Compare(crate::clean::Compare::FloatLt), Ty::BOOL, &[one, one]));
    let sum = p.add(def(Op::FloatAdd, Ty::F32, &[one, one]));
    p.bodies[0] = vec![Stmt::Let(yes), Stmt::If { when: yes, then: Body(1), other: Body(2) }];
    p.bodies[1] = vec![Stmt::Let(sum), Stmt::Set(Join(0), sum)];
    assert_eq!(check(&p), Ok(()));
    p.bodies[0].push(Stmt::Set(Join(0), sum));
    assert_eq!(check(&p).unwrap_err().value, Some(sum));
}

#[test]
fn breaks_types_and_arity_are_checked() {
    let mut p = program();
    p.bodies[0] = vec![Stmt::Break(Loop(0))];
    assert!(check(&p).is_err());
    let one = p.add(def(Op::Constant(1), Ty::U32, &[]));
    let bad = p.add(def(Op::FloatAdd, Ty::F32, &[one, one]));
    p.bodies[0] = vec![Stmt::Let(bad)];
    assert_eq!(check(&p).unwrap_err().rule, "an operand of a type the operation does not take");
    let short = p.add(def(Op::IntAdd, Ty::U32, &[one]));
    p.bodies[0] = vec![Stmt::Let(short)];
    assert_eq!(check(&p).unwrap_err().rule, "a wrong number of operands");
    p.bodies[0] = vec![Stmt::Return, Stmt::Return];
    assert_eq!(check(&p).unwrap_err().rule, "a line nothing reaches");
}

#[test]
fn the_table_holds_together() {
    for op in Op::plain() {
        let info = op.info();
        assert!(!info.swaps || info.takes[0] == info.takes[1] || op.lanes().is_some(), "{} swaps unlike operands", info.name);
        assert!(info.takes.len() <= 4 && info.gives != crate::clean::Kind::Result, "{}", info.name);
        assert!(info.pure || info.takes.is_empty() || info.lanes.is_some() || info.effect, "{}", info.name);
    }
}

#[test]
fn two_operands_of_a_compare_are_of_one_kind() {
    let mut p = program();
    let (one, half) = (p.add(def(Op::Constant(1), Ty::U32, &[])), p.add(def(Op::Constant(1), Ty::one(Scalar::U16), &[])));
    let signed = p.add(def(Op::Constant(1), Ty::I32, &[]));
    for (other, fits) in [(signed, true), (half, false)] {
        let v = p.add(def(Op::Compare(crate::clean::Compare::IntEq), Ty::BOOL, &[one, other]));
        p.bodies[0] = vec![Stmt::Let(v)];
        assert_eq!(check(&p).is_ok(), fits);
    }
}

#[test]
fn a_texture_has_the_coordinates_of_its_shape() {
    use crate::clean::{Bound, Class, Element, Resource, ResourceId};
    let mut p = program();
    let shape = Shape::Texture2D { array: true, samples: false };
    let bound = Bound::Table { slot: 0, dword: 0, count: None };
    let (class, element) = (Class::Read, Element::Float);
    p.resources.push(Resource { class, shape, element, channels: 4, bound, layout: vec![], register: None, ordered: false });
    let one = Some(p.add(def(Op::Constant(1), Ty::U32, &[])));
    let on = Some(super::super::Binding { resource: ResourceId(0), index: None, per_lane: false });
    let what = What::Load { mask: 1, level: None };
    for (at, right) in [([one, one, one, None], true), ([one, one, None, None], false), ([one, one, None, one], false)] {
        p.accesses.push(Access { on, at: Address::Texel(at), what, field: None, coherent: false });
        let id = crate::clean::AccessId(p.accesses.len() as u32 - 1);
        let load = p.add(def(Op::Access(id), Ty::F32, &[]));
        p.bodies[0] = vec![Stmt::Let(load)];
        let wanted = if right { None } else { Some("coordinates of another shape") };
        assert_eq!(check(&p).err().map(|e| e.rule), wanted);
    }
}
