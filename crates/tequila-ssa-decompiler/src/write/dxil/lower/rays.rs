//! What D3D12 leaves open of a ray and the console does not, and the limit of
//! steps a title sets on a walk.
//!
//! A ray whose start is behind its end, or that holds a NaN or an infinity
//! where it starts or where it goes, hits nothing on the console. D3D12 gives
//! anything for it, and a card may hang. Such a ray becomes one of no length
//! that no instance is asked about: the query finds nothing. A start below 0
//! is 0: the console finds nothing behind the origin.

use crate::clean::{Clean, Compare, Def, Hit, Join, Op, Scalar, Stmt, Ty, Value, What};
use crate::edit::{Edit, each_line};
use crate::write::dxil::Options;

/// What a count down from 0 leaves.
const RAN_OUT: u32 = u32::MAX;

pub(super) fn run(p: &mut Clean, _: &Options) -> bool {
    let left = counters(p);
    let mut changed = false;
    changed |= each_line(p, |e, line| match *line {
        Stmt::Do(v) => {
            let Op::Access(id) = e.p.def(v).op else { return false };
            let What::Trace(mut t) = e.p.access(id).what else { return false };
            let before = t;
            guard(e, &mut t.ray, &mut t.mask, v);
            if let Some(limit) = t.limit.take()
                && let Some(left) = of(&left, t.query.0)
            {
                e.line(Stmt::Set(left, limit));
            }
            e.p.accesses[id.0 as usize].what = What::Trace(t);
            before != t
        }
        Stmt::Let(v) => match e.p.def(v).op {
            Op::Proceed(q) => of(&left, q.0).is_some_and(|left| count(e, v, left)),
            Op::Hit { query, hit: Hit::Limit, .. } => of(&left, query.0).is_some_and(|left| {
                let now = holds(e, left, v);
                let out = e.constant(Scalar::U32, RAN_OUT);
                e.p.values[v.0 as usize] = e.def(Op::Compare(Compare::IntEq), Ty::BOOL, &[now, out], v);
                true
            }),
            _ => false,
        },
        _ => false,
    });
    changed
}

/// The queries whose walk has a limit, each with the place for the turns that
/// are left.
fn counters(p: &mut Clean) -> Vec<(u32, Join)> {
    let limited = |w: &What| if let What::Trace(t) = w { t.limit.map(|_| t.query.0) } else { None };
    let mut queries: Vec<u32> = p.accesses.iter().filter_map(|a| limited(&a.what)).collect();
    queries.sort_unstable();
    queries.dedup();
    let mut place = |q| {
        p.joins.push(Ty::U32);
        (q, Join(p.joins.len() as u32 - 1))
    };
    queries.into_iter().map(&mut place).collect()
}

fn of(left: &[(u32, Join)], query: u32) -> Option<Join> {
    left.iter().find(|l| l.0 == query).map(|l| l.1)
}

/// What `j` holds here, each lane its own.
fn holds(e: &mut Edit, j: Join, for_: Value) -> Value {
    let place = e.p.def(for_).place;
    e.effect(Def { op: Op::Join(j), ty: Ty::U32, args: [Value::NONE; 4], uniform: false, precise: false, place })
}

/// A walk goes on while there is a triangle and turns are left. The turn that
/// finds none left has asked for a triangle nobody looks at.
fn count(e: &mut Edit, v: Value, left: Join) -> bool {
    let asked = *e.p.def(v);
    let turns = holds(e, left, v);
    let (zero, less) = (e.constant(Scalar::U32, 0), e.constant(Scalar::U32, u32::MAX));
    let next = e.make(Op::IntAdd, Ty::U32, &[turns, less], v);
    e.line(Stmt::Set(left, next));
    let some = e.make(Op::Compare(Compare::IntNe), Ty::BOOL, &[turns, zero], v);
    let more = e.effect(asked);
    e.p.values[v.0 as usize] = e.def(Op::BoolAnd, Ty::BOOL, &[more, some], v);
    true
}

/// `ray`: origin, start, direction, end.
fn guard(e: &mut Edit, ray: &mut [Value; 8], mask: &mut Value, at: Value) {
    let float = |e: &Edit, v| e.p.constant(v).map(f32::from_bits);
    let zero = e.constant(Scalar::F32, 0);
    if !float(e, ray[3]).is_some_and(|k| k >= 0.0) {
        let below = e.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[ray[3], zero], at);
        ray[3] = e.make(Op::Select, Ty::F32, &[below, zero, ray[3]], at);
    }
    let known = float(e, ray[3]).zip(float(e, ray[7])).is_some_and(|(from, to)| from < to);
    let mut ok = (!known).then(|| e.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[ray[3], ray[7]], at));
    for n in [0, 1, 2, 4, 5, 6] {
        if float(e, ray[n]).is_some_and(f32::is_finite) {
            continue;
        }
        let number = e.make(Op::IS_FINITE, Ty::BOOL, &[ray[n]], at);
        ok = Some(ok.map_or(number, |ok| e.make(Op::BoolAnd, Ty::BOOL, &[ok, number], at)));
    }
    let Some(ok) = ok else { return };
    let one = e.constant(Scalar::F32, 1.0f32.to_bits());
    for (n, part) in ray.iter_mut().enumerate() {
        let empty = if n == 6 { one } else { zero };
        if *part != empty {
            *part = e.make(Op::Select, Ty::F32, &[ok, *part, empty], at);
        }
    }
    let ty = e.p.ty(*mask);
    let nobody = e.constant(ty.scalar, 0);
    *mask = e.make(Op::Select, ty, &[ok, *mask, nobody], at);
}

#[cfg(test)]
#[path = "rays_tests.rs"]
mod tests;
