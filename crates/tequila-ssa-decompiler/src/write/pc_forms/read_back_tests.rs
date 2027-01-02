use super::*;
use crate::build::{Build, bytes, whole};
use crate::clean::check::check;

fn view(b: &mut Build, shape: Shape, n: u32) -> crate::clean::Binding {
    let bound = crate::build::entry(n);
    whole(b.resource(Class::Write, shape, bound))
}

/// How many barriers for the device, and how many loads that see others.
fn after(p: &Clean) -> (usize, usize) {
    let mut q = p.clone();
    let changed = run(&mut q);
    check(&q).unwrap();
    let waits = q.bodies.iter().flatten().filter(|s| matches!(s, Stmt::Do(v) if q.def(*v).op == Op::DeviceBarrier)).count();
    let loads = q.accesses.iter().filter(|a| a.coherent).count();
    if !changed {
        assert_eq!(p, &q);
    }
    (waits, loads)
}

/// Stores through one view, meets, and loads through another.
fn program(threads: u32, meets: bool, shape: Shape) -> Clean {
    let mut b = Build::new([threads, 1, 1]);
    let (out, again) = (view(&mut b, Shape::Bytes, 0), view(&mut b, shape, 1));
    let x = b.u32(7);
    b.store(out, bytes(None, 0), x);
    b.effect(Op::GroupBarrier { meets });
    let at = if shape == Shape::Bytes { bytes(None, 4) } else { crate::clean::Address::Texel([Some(x), Some(x), Some(x), None]) };
    let v = b.load(again, at, Ty::U32);
    b.store(out, bytes(None, 8), v);
    b.finish()
}

#[test]
fn a_group_sees_what_it_stored_before_it_met() {
    assert_eq!(after(&program(64, true, Shape::Bytes)), (1, 1));
    // One wave is on one unit.
    assert_eq!(after(&program(32, true, Shape::Bytes)), (1, 0));
    // Nobody waits.
    assert_eq!(after(&program(64, false, Shape::Bytes)), (0, 0));
    // The whole group is one named wave.
    let mut one = program(64, true, Shape::Bytes);
    one.group_bytes = 16;
    assert_eq!(after(&one), (0, 0));
    // Other bytes.
    assert_eq!(after(&program(64, true, Shape::Texture3D)), (1, 0));
}

/// A barrier with nothing stored in front of it stays as it is, and so does
/// one with the author's own beside it.
#[test]
fn a_barrier_with_nothing_to_wait_for_stays() {
    let mut b = Build::new([64, 1, 1]);
    let out = view(&mut b, Shape::Bytes, 0);
    b.effect(Op::GroupBarrier { meets: true });
    let v = b.load(out, bytes(None, 4), Ty::U32);
    b.store(out, bytes(None, 8), v);
    assert_eq!(after(&b.finish()), (0, 0));

    let mut b = Build::new([64, 1, 1]);
    let out = view(&mut b, Shape::Bytes, 0);
    let x = b.u32(7);
    b.store(out, bytes(None, 0), x);
    b.effect(Op::DeviceBarrier);
    b.effect(Op::GroupBarrier { meets: true });
    let v = b.load(out, bytes(None, 4), Ty::U32);
    b.store(out, bytes(None, 8), v);
    assert_eq!(after(&b.finish()), (1, 1));
}

/// The store of one turn and the load of the next.
#[test]
fn a_loop_brings_the_store_round() {
    let mut b = Build::new([64, 1, 1]);
    let out = view(&mut b, Shape::Bytes, 0);
    let x = b.u32(7);
    b.turns(|b, name| {
        let v = b.load(out, bytes(None, 4), Ty::U32);
        b.effect(Op::GroupBarrier { meets: true });
        b.store(out, bytes(None, 0), v);
        let end = b.less(x, v);
        b.choose(end, |b| b.line(Stmt::Break(name)), |_| {});
    });
    assert_eq!(after(&b.finish()), (1, 1));
}
