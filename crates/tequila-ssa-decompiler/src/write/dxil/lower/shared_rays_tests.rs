use super::*;
use crate::build::{Build, entry, whole};
use crate::clean::{Address, Class, Hit, Input, Join, ResourceId, Shape, Value, Which, check};

const SCENE: ResourceId = ResourceId(0);
/// Where the distances read go.
const OUT: Join = Join(0);

fn begin() -> Build {
    let mut b = Build::new([8, 1, 1]);
    assert_eq!(b.resource(Class::Read, Shape::Scene, entry(0)), SCENE);
    let none = b.f32(0.0);
    assert_eq!(b.join(none), OUT);
    b
}

fn trace(b: &mut Build, q: u32, flags: u32, more: Option<Value>) {
    let ray = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 9.0].map(|x| b.f32(x));
    let mask = b.u32(0xFF);
    let what = What::Trace(Trace { query: Query(q), flags, more, mask, ray, limit: None });
    let v = b.access(whole(SCENE).into(), Address::Whole, what, Ty::U32);
    b.line(Stmt::Do(v));
}

fn walk(b: &mut Build, q: u32) {
    b.turns(|b, name| {
        let more = b.make(Op::Proceed(Query(q)), Ty::BOOL, &[]);
        b.choose(more, |b| b.effect(Op::Commit(Query(q))), |b| b.line(Stmt::Break(name)));
    });
}

fn read(b: &mut Build, q: u32) {
    let v = b.make(Op::Hit { query: Query(q), which: Which::Committed, hit: Hit::Time }, Ty::F32, &[]);
    b.line(Stmt::Set(OUT, v));
}

fn all(b: &mut Build, q: u32) {
    trace(b, q, 0, None);
    walk(b, q);
    read(b, q);
}

fn small(b: &mut Build) -> Value {
    let (thread, three) = (b.input(Input::GroupIndex, Ty::U32), b.u32(3));
    b.less(thread, three)
}

fn traces(p: &Clean) -> Vec<Trace> {
    p.accesses.iter().filter_map(|a| traced(&a.what)).collect()
}

/// The program with the pass run, and the object of each trace.
fn shared(b: Build) -> (Clean, Vec<u32>) {
    let mut p = b.finish();
    run(&mut p);
    check::check(&p).unwrap();
    assert!(!run(&mut p), "a second run finds nothing");
    let objects = traces(&p).iter().map(|t| t.query.0).collect();
    (p, objects)
}

#[test]
fn walks_behind_each_other_share_an_object() {
    let mut b = begin();
    (0..3).for_each(|q| all(&mut b, q));
    let (p, objects) = shared(b);
    assert_eq!(objects, [0, 0, 0]);
    // All that ask it follow.
    crate::clean::each_line(&p, p.main, &mut |s| {
        if let Stmt::Let(v) | Stmt::Do(v) = s
            && let Op::Proceed(q) | Op::Commit(q) | Op::Hit { query: q, .. } = p.def(v).op
        {
            assert_eq!(q, Query(0));
        }
    });
}

#[test]
fn a_hit_read_behind_the_next_trace_keeps_its_object() {
    let mut b = begin();
    for q in [0, 1] {
        trace(&mut b, q, 0, None);
        walk(&mut b, q);
    }
    read(&mut b, 0);
    read(&mut b, 1);
    // Both are out of use by now.
    all(&mut b, 2);
    assert_eq!(shared(b).1, [0, 1, 0]);
}

/// Read behind the `if`: on the way through the arm it is still wanted.
#[test]
fn a_query_asked_behind_an_if_is_in_use_in_its_arms() {
    let arms = |behind: bool| {
        let mut b = begin();
        trace(&mut b, 0, 0, None);
        let small = small(&mut b);
        b.choose(small, |b| all(b, 1), |b| read(b, 0));
        if behind {
            read(&mut b, 0);
        }
        shared(b).1
    };
    assert_eq!((arms(true), arms(false)), (vec![0, 1], vec![0, 0]));
}

/// The first line of a loop asks what was traced before it, in every turn.
#[test]
fn a_query_asked_in_the_next_turn_stays_in_use() {
    let around = |asked: bool| {
        let mut b = begin();
        trace(&mut b, 0, 0, None);
        read(&mut b, 0);
        let small = small(&mut b);
        b.turns(|b, name| {
            if asked {
                read(b, 0);
            }
            all(b, 1);
            b.choose(small, |_| {}, |b| b.line(Stmt::Break(name)));
        });
        shared(b).1
    };
    assert_eq!((around(true), around(false)), (vec![0, 1], vec![0, 0]));
}

/// What all rays ask stays with the object, the rest goes with each ray.
#[test]
fn no_flag_of_a_ray_is_lost() {
    let mut b = begin();
    let word = b.input(Input::GroupIndex, Ty::U32);
    for (q, flags, more) in [(0, 0x202, None), (1, 0x210, Some(word))] {
        trace(&mut b, q, flags, more);
        walk(&mut b, q);
    }
    let (p, objects) = shared(b);
    let t = traces(&p);
    assert_eq!((objects, t[0].flags, t[1].flags), (vec![0, 0], 0x200, 0x200));
    assert_eq!(p.constant(t[0].more.unwrap()), Some(0x2));
    let more = p.def(t[1].more.unwrap());
    assert_eq!((more.op, more.args[0], p.constant(more.args[1])), (Op::Or, word, Some(0x10)));
}
