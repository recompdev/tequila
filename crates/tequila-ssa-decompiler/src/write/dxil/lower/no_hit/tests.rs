// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
use super::*;
use crate::build::{Build, entry, whole};
use crate::clean::{Address, Bound, Class, Input, ResourceId, Shape, Trace, check};
use crate::write::dxil::tests::OPTIONS;

const SCENE: ResourceId = ResourceId(0);
const Q: Query = Query(0);

fn begin() -> Build {
    let mut b = Build::new([8, 1, 1]);
    assert_eq!(b.resource(Class::Read, Shape::Scene, entry(0)), SCENE);
    b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
    b
}

/// A ray and its walk, which takes every triangle.
fn trace(b: &mut Build) {
    let ray = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 9.0].map(|x| b.f32(x));
    let mask = b.u32(0xFF);
    let what = What::Trace(Trace { query: Q, flags: 0, more: None, mask, ray, limit: None });
    let v = b.access(whole(SCENE).into(), Address::Whole, what, Ty::U32);
    b.line(Stmt::Do(v));
    b.turns(|b, name| {
        let more = b.make(Op::Proceed(Q), Ty::BOOL, &[]);
        b.choose(more, |b| b.effect(Op::Commit(Q)), |b| b.line(Stmt::Break(name)));
    });
}

fn hit(b: &mut Build, hit: Hit) -> Value {
    b.make(Op::Hit { query: Q, which: Which::Committed, hit }, Ty::one(hit.scalar()), &[])
}

fn write(b: &mut Build, v: Value) {
    b.store(whole(ResourceId(1)), crate::build::bytes(None, 0), v);
}

/// The program behind the pass; whether it changed something, and per number of
/// a hit whether it stands right under a question for one.
fn after(mut p: Clean) -> (bool, Vec<bool>) {
    let changed = run(&mut p, &OPTIONS);
    check::check(&p).unwrap();
    assert!(!run(&mut p.clone(), &OPTIONS), "a second time finds nothing");
    let question = |v: Value| matches!(p.def(v).op, Op::Hit { hit: Hit::Any, .. });
    let under: Vec<Body> = p.bodies.iter().flatten().filter_map(|s| match *s {
        Stmt::If { when, then, .. } if question(when) => Some(then),
        _ => None,
    }).collect();
    let mut all = vec![];
    for (n, lines) in p.bodies.iter().enumerate() {
        let numbers = lines.iter().filter(|s| matches!(**s, Stmt::Let(v) if matches!(asks(p.def(v).op), Some((_, false)))));
        all.extend(numbers.map(|_| under.contains(&Body(n as u32))));
    }
    (changed, all)
}

/// `hit ? number : other` asks for the number with no hit too.
#[test]
fn both_sides_of_a_choice_are_asked_for() {
    let mut b = begin();
    trace(&mut b);
    let (any, zero) = (hit(&mut b, Hit::Any), b.u32(0));
    for part in [Hit::Primitive, Hit::Geometry] {
        let v = hit(&mut b, part);
        let v = b.make(Op::Select, Ty::U32, &[any, v, zero]);
        write(&mut b, v);
    }
    let whole = b.finish();
    let mut p = whole.clone();
    run(&mut p, &OPTIONS);
    let questions = p.bodies.iter().flatten().filter(|s| matches!(s, Stmt::If { when, .. } if *when == any));
    assert_eq!(questions.count(), 1, "one question for both, the title's own");
    assert_eq!(after(whole), (true, vec![true, true]));
}

/// All the numbers there are, asked for with no question in front.
#[test]
fn every_number_of_a_hit_is_one() {
    for chosen in [false, true] {
        let (changed, behind) = after(crate::queries::asked_ahead(chosen));
        assert!(changed);
        // All but the length of the ray.
        assert_eq!(behind, vec![true; crate::queries::hits().len() - 1]);
    }
}

/// Through a slot the program computes there may have been no ray: its length is
/// asked for behind a hit alone then, and is its end without one.
#[test]
fn the_length_of_a_ray_that_may_not_be_traced_is_its_end() {
    for chosen in [false, true] {
        let mut p = crate::queries::asked_ahead(chosen);
        let time = |p: &Clean, s: &Stmt| matches!(*s, Stmt::Let(v) if matches!(asks(p.def(v).op), Some((_, true))));
        let main = p.main.0 as usize;
        let at = p.bodies[main].iter().position(|s| time(&p, s)).unwrap();
        let Stmt::Let(v) = p.bodies[main][at] else { unreachable!() };
        let end = p.accesses.iter().find_map(|a| if let What::Trace(t) = a.what { Some(t.ray[7]) } else { None }).unwrap();
        run(&mut p, &OPTIONS);
        assert_eq!(p.bodies[main].iter().any(|s| time(&p, s)), !chosen);
        let Op::Join(j) = p.def(v).op else {
            assert!(!chosen);
            continue;
        };
        let ends = p.bodies.iter().flatten().filter(|s| matches!(**s, Stmt::Set(to, x) if to == j && x == end));
        assert_eq!((chosen, ends.count()), (true, 1));
    }
}

#[test]
fn a_number_behind_a_question_stays() {
    let mut b = begin();
    trace(&mut b);
    let any = hit(&mut b, Hit::Any);
    b.choose(any, |b| { let v = hit(b, Hit::Primitive); write(b, v) }, |_| {});
    assert_eq!(after(b.finish()), (false, vec![true]));
}

/// The length of the ray is its end where nothing was hit.
#[test]
fn the_length_of_the_ray_is_always_there() {
    let mut b = begin();
    trace(&mut b);
    let v = hit(&mut b, Hit::Time);
    write(&mut b, v);
    assert_eq!(after(b.finish()), (false, vec![]));
}

/// A question for the ray before says nothing of this one, nor does one that was
/// answered before the walk.
#[test]
fn a_question_is_for_its_own_ray() {
    let mut b = begin();
    trace(&mut b);
    let any = hit(&mut b, Hit::Any);
    b.choose(any, |b| { trace(b); let v = hit(b, Hit::Primitive); write(b, v) }, |_| {});
    let v = hit(&mut b, Hit::Geometry);
    write(&mut b, v);
    assert_eq!(after(b.finish()), (true, vec![true, true]));
}

/// Who left where there was no hit does not come to the lines behind.
#[test]
fn a_way_out_without_a_hit_is_a_question() {
    let mut b = begin();
    let thread = b.input(Input::GroupIndex, Ty::U32);
    b.turns(|b, name| {
        trace(b);
        let any = hit(b, Hit::Any);
        b.choose(any, |_| {}, |b| b.line(Stmt::Break(name)));
        let v = hit(b, Hit::Primitive);
        write(b, v);
        let zero = b.u32(0);
        let end = b.less(zero, thread);
        b.choose(end, |b| b.line(Stmt::Break(name)), |_| {});
    });
    let mut p = b.finish();
    assert!(!run(&mut p, &OPTIONS));
}

/// Behind a triangle that was taken there is a hit.
#[test]
fn a_taken_triangle_is_a_hit() {
    let mut b = begin();
    trace(&mut b);
    let one = b.u32(1);
    let two = b.input(Input::GroupIndex, Ty::U32);
    let some = b.less(two, one);
    b.choose(some, |b| { b.effect(Op::Commit(Q)); let v = hit(b, Hit::Primitive); write(b, v) }, |_| {});
    let mut p = b.finish();
    assert!(!run(&mut p, &OPTIONS));
}
