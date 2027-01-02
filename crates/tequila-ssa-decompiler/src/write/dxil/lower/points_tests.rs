//! What is read, and when. What the numbers are: `tests/rays.rs`.

use super::*;
use crate::build::{Build, bytes, entry, whole};
use crate::clean::Trace;
use crate::write::dxil::tests::host::Engine;

const Q: Query = Query(0);

/// A query, and what `f` does behind its trace; the record of the geometries
/// as often as `tables`.
fn program(tables: u32, f: impl FnOnce(&mut Build)) -> Clean {
    let mut b = Build::new([1; 3]);
    let scene = b.resource(Class::Read, Shape::Scene, entry(0));
    b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 3 });
    for n in 0..tables {
        b.resource(Class::Read, Shape::Structured { stride: RECORD }, entry(5 + n));
    }
    let (ray, mask) = ([b.f32(1.0); 8], b.u32(0xFF));
    let what = What::Trace(Trace { query: Q, flags: 0, more: None, mask, ray, limit: None });
    let trace = b.access(whole(scene).into(), Address::Whole, what, Ty::U32);
    b.line(Stmt::Do(trace));
    f(&mut b);
    b.finish()
}

fn ask(b: &mut Build, which: Which, corner: u8, axis: u8) {
    let v = b.make(Op::Hit { query: Q, which, hit: Hit::Corner { corner, axis } }, Ty::F32, &[]);
    b.store(whole(ResourceId(1)), bytes(None, 4 * u32::from(3 * corner + axis)), v);
}

fn lowered(p: &Clean) -> Clean {
    let mut p = p.clone();
    run(&mut p, &Engine::default()).unwrap();
    crate::clean::check::check(&p).unwrap();
    assert!(!p.values.iter().any(|d| matches!(d.op, Op::Hit { hit: Hit::Corner { .. }, .. })));
    p
}

fn some(b: &mut Build) -> Value {
    let (a, c) = (b.u32(1), b.u32(2));
    b.less(a, c)
}

/// How often the record of a hit is looked for.
fn times(p: &Clean) -> usize {
    p.values.iter().filter(|d| matches!(d.op, Op::Hit { hit: Hit::Contribution, .. })).count()
}

#[test]
fn a_triangle_is_read_once_and_again_after_the_next_one() {
    use Which::{Candidate, Committed};
    let all = |b: &mut Build| (0..9).for_each(|n| ask(b, Committed, n / 3, n % 3));
    assert_eq!(times(&lowered(&program(1, all))), 1);
    // The candidate is another triangle.
    let both = |b: &mut Build| [Candidate, Committed].into_iter().for_each(|w| ask(b, w, 0, 0));
    assert_eq!(times(&lowered(&program(1, both))), 2);
    for (op, count) in [(Op::Commit(Q), 2), (Op::Commit(Query(1)), 1)] {
        let taken = |b: &mut Build| {
            ask(b, Committed, 0, 0);
            let when = some(b);
            b.choose(when, |b| b.effect(op), |_| {});
            ask(b, Committed, 0, 1);
        };
        assert_eq!(times(&lowered(&program(1, taken))), count);
    }
    // What one arm read, the other has not.
    let arms = |b: &mut Build| {
        let when = some(b);
        b.choose(when, |b| ask(b, Committed, 0, 0), |b| ask(b, Committed, 0, 0));
    };
    assert_eq!(times(&lowered(&program(1, arms))), 2);
}

/// A record of no hit names any slot of the heap.
#[test]
fn nothing_is_read_without_a_hit() {
    let p = lowered(&program(1, |b| ask(b, Which::Committed, 2, 1)));
    let loads = |b: Body| p.body(b).iter().filter(|s| matches!(**s, Stmt::Let(v) if matches!(p.def(v).op, Op::Access(_)))).count();
    assert_eq!(loads(p.main), 0);
}

#[test]
fn points_nobody_can_find_are_refused() {
    struct Silent;
    impl Host for Silent {
        fn root_constants(&self, slot: u8) -> crate::write::dxil::Register {
            Engine::default().root_constants(slot)
        }
        fn place(&self, r: &Resource, chosen: bool) -> Result<Place, &'static str> {
            Engine::default().place(r, chosen)
        }
    }
    let asks = |b: &mut Build| ask(b, Which::Committed, 0, 0);
    assert!(run(&mut program(1, asks), &Silent).is_err());
    for tables in [0, 2] {
        assert!(run(&mut program(tables, asks), &Engine::default()).is_err());
    }
    let mut p = program(0, |_| {});
    let before = p.clone();
    assert_eq!(run(&mut p, &Silent), Ok(None));
    assert_eq!(p, before);
}
