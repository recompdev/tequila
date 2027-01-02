use super::*;
use crate::build::{Build, bytes, entry, whole};
use crate::clean::{Address, Bound, Class, Clean, Query, Shape, Trace};
use crate::queries;
use crate::write::dxil::tests::OPTIONS;

fn trace(p: &Clean) -> Trace {
    let of = |w: &What| if let What::Trace(t) = w { Some(*t) } else { None };
    p.accesses.iter().find_map(|a| of(&a.what)).unwrap()
}

/// A ray of known numbers, but for those at `read`.
fn guarded(numbers: [f32; 8], read: &[usize]) -> Clean {
    let mut b = Build::new([1; 3]);
    let scene = b.resource(Class::Read, Shape::Scene, entry(0));
    let list = b.resource(Class::Read, Shape::Bytes, Bound::Root { slot: 2 });
    let ray = std::array::from_fn(|n| {
        if read.contains(&n) { b.load(whole(list), bytes(None, 4 * n as u32), Ty::F32) } else { b.f32(numbers[n]) }
    });
    let mask = b.u32(0xFF);
    let what = What::Trace(Trace { query: Query(0), flags: 0, more: None, mask, ray, limit: None });
    let v = b.access(whole(scene).into(), Address::Whole, what, Ty::U32);
    b.line(Stmt::Do(v));
    let mut p = b.finish();
    run(&mut p, &OPTIONS);
    crate::clean::check::check(&p).unwrap();
    p
}

const GOOD: [f32; 8] = [1.0, 2.0, 3.0, 0.0, 0.0, 0.0, 1.0, 100.0];

/// The operations a value is made of, itself first.
fn made_of(p: &Clean, v: Value) -> Vec<Op> {
    let mut all = vec![p.def(v).op];
    p.each_arg(v, |a| all.extend(made_of(p, a)));
    all
}

#[test]
fn a_ray_that_is_known_to_be_good_is_left_alone() {
    let p = guarded(GOOD, &[]);
    let t = trace(&p);
    assert!(t.ray.iter().zip(GOOD).all(|(&v, k)| p.constant(v) == Some(k.to_bits())));
    assert_eq!(p.constant(t.mask), Some(0xFF));
}

/// Each number that is read is asked about, and all of the ray hangs on it.
#[test]
fn a_ray_that_may_be_none_asks_no_instance() {
    for n in [0, 1, 2, 4, 5, 6] {
        let p = guarded(GOOD, &[n]);
        let t = trace(&p);
        let mask = p.def(t.mask);
        assert_eq!((mask.op, p.constant(mask.args[1]), p.constant(mask.args[2])), (Op::Select, Some(0xFF), Some(0)));
        assert_eq!(p.def(mask.args[0]).op, Op::IS_FINITE, "{n}");
        assert!(made_of(&p, t.ray[7]).contains(&Op::IS_FINITE));
        // The empty ray still has a direction.
        let along = p.def(t.ray[6]);
        assert!(along.op == Op::Constant(1.0f32.to_bits()) || p.constant(along.args[2]) == Some(1.0f32.to_bits()));
    }
}

#[test]
fn a_ray_starts_at_0_or_later_and_before_its_end() {
    let p = guarded(GOOD, &[3]);
    let t = trace(&p);
    let start = made_of(&p, t.ray[3]);
    assert_eq!(start.iter().filter(|&&op| op == Op::Compare(Compare::FloatLt)).count(), 3, "{start:?}");
    // Backwards, whatever else is known.
    let mut back = GOOD;
    (back[3], back[7]) = (5.0, 5.0);
    let p = guarded(back, &[]);
    assert!(made_of(&p, trace(&p).mask).contains(&Op::Compare(Compare::FloatLt)));
    let mut below = GOOD;
    below[3] = f32::NAN;
    assert!(made_of(&guarded(below, &[]), trace(&guarded(below, &[])).mask).contains(&Op::Compare(Compare::FloatLt)));
}

/// The limit is a count down beside the question for the next triangle.
#[test]
fn a_limit_of_steps_is_a_count() {
    let mut p = queries::program(false, Some(5), false);
    run(&mut p, &OPTIONS);
    crate::clean::check::check(&p).unwrap();
    assert_eq!(trace(&p).limit, None);
    let hit = |d: &&Def| matches!(d.op, Op::Hit { hit: Hit::Limit, .. });
    assert_eq!(p.values.iter().filter(hit).count(), 0);
    let both = p.values.iter().find(|d| d.op == Op::BoolAnd && matches!(p.def(d.args[0]).op, Op::Proceed(_)));
    assert_eq!(p.def(both.expect("asks both").args[1]).op, Op::Compare(Compare::IntNe));
}
