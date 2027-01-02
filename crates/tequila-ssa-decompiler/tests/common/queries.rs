// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! A program that traces a ray for each thread and writes down what it hit.

use crate::build::{Build, bytes, entry, whole};
use tequila_ssa_decompiler::clean::*;

/// Words of a ray in the first buffer: origin, start, direction, end, the
/// instances it asks about, and the slot of the scene where that is computed.
pub const RAY: u32 = 16;
/// Words of an answer in the second: whether there is a hit, the candidates
/// looked at, whether the walk was stopped, 0, then each of [`hits`].
pub const ANSWER: u32 = 48;

const Q: Query = Query(0);

pub fn hits() -> Vec<Hit> {
    let mut all = vec![
        Hit::Time,
        Hit::Barycentric(0),
        Hit::Barycentric(1),
        Hit::FrontFace,
        Hit::InstanceId,
        Hit::InstanceIndex,
        Hit::Contribution,
        Hit::Geometry,
        Hit::Primitive,
    ];
    let places = || (0..3).flat_map(|row| (0..4).map(move |column| (row, column)));
    all.extend(places().map(|(row, column)| Hit::ObjectToWorld { row, column }));
    all.extend(places().map(|(row, column)| Hit::WorldToObject { row, column }));
    all
}

/// `chosen`: the slot of the scene comes from memory. A candidate is taken
/// where its first barycentric is below a half. `limit`: the most candidates.
/// `points`: it asks for those of the triangle too, last of all.
pub fn program(chosen: bool, limit: Option<u32>, points: bool) -> Clean {
    let mut b = Build::new([8, 1, 1]);
    let scene = b.resource(Class::Read, Shape::Scene, if chosen { Bound::Heap } else { entry(4) });
    let rays = b.resource(Class::Read, Shape::Bytes, Bound::Root { slot: 2 });
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 3 });
    if points {
        b.resource(Class::Read, Shape::Structured { stride: 116 }, entry(5));
    }
    let thread = b.input(Input::DispatchThread(0), Ty::U32);
    let (zero, one, size, step) = (b.u32(0), b.u32(1), b.u32(4 * RAY), b.u32(4 * ANSWER));
    let from = b.make(Op::IntMul, Ty::U32, &[thread, size]);
    let to = b.make(Op::IntMul, Ty::U32, &[thread, step]);
    let ray = std::array::from_fn(|n| b.load(whole(rays), bytes(from, 4 * n as u32), Ty::F32));
    let mask = b.load(whole(rays), bytes(from, 32), Ty::U32);
    let slot = b.load(whole(rays), bytes(from, 36), Ty::U32);
    let limit = limit.map(|n| b.u32(n));
    let on = Binding { resource: scene, index: chosen.then_some(slot), per_lane: chosen };
    let what = What::Trace(Trace { query: Q, flags: 0x200, more: None, mask, ray, limit });
    let trace = b.access(Some(on), Address::Whole, what, Ty::U32);
    b.line(Stmt::Do(trace));
    let count = b.join(zero);
    b.turns(|b, name| {
        let more = b.make(Op::Proceed(Q), Ty::BOOL, &[]);
        b.choose(
            more,
            |b| {
                let old = b.read(count);
                let new = b.make(Op::IntAdd, Ty::U32, &[old, one]);
                b.line(Stmt::Set(count, new));
                let hit = Op::Hit { query: Q, which: Which::Candidate, hit: Hit::Barycentric(0) };
                let (u, half) = (b.make(hit, Ty::F32, &[]), b.f32(0.5));
                let inside = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[u, half]);
                b.choose(inside, |b| b.effect(Op::Commit(Q)), |_| {});
            },
            |b| b.line(Stmt::Break(name)),
        );
    });
    let ask = |b: &mut Build, hit: Hit| {
        let v = b.make(Op::Hit { query: Q, which: Which::Committed, hit }, Ty::one(hit.scalar()), &[]);
        match hit.scalar() {
            Scalar::Bool => b.make(Op::Select, Ty::U32, &[v, one, zero]),
            _ => v,
        }
    };
    let count = b.read(count);
    b.store(whole(out), bytes(to, 4), count);
    if limit.is_some() {
        let stopped = ask(&mut b, Hit::Limit);
        b.store(whole(out), bytes(to, 8), stopped);
    }
    let any = b.make(Op::Hit { query: Q, which: Which::Committed, hit: Hit::Any }, Ty::BOOL, &[]);
    b.choose(
        any,
        |b| {
            b.store(whole(out), bytes(to, 0), one);
            let corners = (0..9).filter(|_| points).map(|n| Hit::Corner { corner: n / 3, axis: n % 3 });
            for (n, hit) in (4..).zip(hits().into_iter().chain(corners)) {
                let v = ask(b, hit);
                b.store(whole(out), bytes(to, 4 * n), v);
            }
        },
        |_| {},
    );
    b.finish()
}

/// What [`asked_ahead`] puts in place of number `n` where nothing was hit.
pub fn first(n: u32) -> u32 {
    0xABC0_0000 + n
}

/// As a walk of the console leaves it: each number of the hit is asked for with
/// no question in front, and one of the program's own takes its place where
/// there is no hit. The answer is laid out as [`program`]'s, but without the
/// candidates, and the length of the ray is written as it is.
pub fn asked_ahead(chosen: bool) -> Clean {
    let mut b = Build::new([8, 1, 1]);
    let scene = b.resource(Class::Read, Shape::Scene, if chosen { Bound::Heap } else { entry(4) });
    let rays = b.resource(Class::Read, Shape::Bytes, Bound::Root { slot: 2 });
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 3 });
    let thread = b.input(Input::DispatchThread(0), Ty::U32);
    let (zero, one, size, step) = (b.u32(0), b.u32(1), b.u32(4 * RAY), b.u32(4 * ANSWER));
    let from = b.make(Op::IntMul, Ty::U32, &[thread, size]);
    let to = b.make(Op::IntMul, Ty::U32, &[thread, step]);
    let ray = std::array::from_fn(|n| b.load(whole(rays), bytes(from, 4 * n as u32), Ty::F32));
    let mask = b.load(whole(rays), bytes(from, 32), Ty::U32);
    let slot = b.load(whole(rays), bytes(from, 36), Ty::U32);
    let on = Binding { resource: scene, index: chosen.then_some(slot), per_lane: chosen };
    // Every triangle is a solid one.
    let what = What::Trace(Trace { query: Q, flags: 0x201, more: None, mask, ray, limit: None });
    let trace = b.access(Some(on), Address::Whole, what, Ty::U32);
    b.line(Stmt::Do(trace));
    b.turns(|b, name| {
        let more = b.make(Op::Proceed(Q), Ty::BOOL, &[]);
        b.choose(more, |_| {}, |b| b.line(Stmt::Break(name)));
    });
    let numbers: Vec<Value> = hits()
        .into_iter()
        .map(|hit| {
            let v = b.make(Op::Hit { query: Q, which: Which::Committed, hit }, Ty::one(hit.scalar()), &[]);
            match hit.scalar() {
                Scalar::Bool => b.make(Op::Select, Ty::U32, &[v, one, zero]),
                Scalar::F32 => b.make(Op::Bits, Ty::U32, &[v]),
                _ => v,
            }
        })
        .collect();
    let any = b.make(Op::Hit { query: Q, which: Which::Committed, hit: Hit::Any }, Ty::BOOL, &[]);
    let hit = b.make(Op::Select, Ty::U32, &[any, one, zero]);
    b.store(whole(out), bytes(to, 0), hit);
    for (n, number) in (4..).zip(numbers) {
        let mut v = number;
        if n > 4 {
            let own = b.u32(first(n));
            v = b.make(Op::Select, Ty::U32, &[any, number, own]);
        }
        b.store(whole(out), bytes(to, 4 * n), v);
    }
    b.finish()
}

/// Words of an answer of [`behind_each_other`]: of each of its two queries
/// whether there is a hit, its distance and its triangle.
pub const TWO: u32 = 8;

/// Traces the ray of each thread with one query and then with another. The
/// first takes every triangle for a solid one, the second takes one that is not
/// where its first barycentric is below a half.
pub fn behind_each_other() -> Clean {
    let mut b = Build::new([8, 1, 1]);
    let scene = b.resource(Class::Read, Shape::Scene, entry(4));
    let rays = b.resource(Class::Read, Shape::Bytes, Bound::Root { slot: 2 });
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 3 });
    let thread = b.input(Input::DispatchThread(0), Ty::U32);
    let (one, size, step) = (b.u32(1), b.u32(4 * RAY), b.u32(4 * TWO));
    let from = b.make(Op::IntMul, Ty::U32, &[thread, size]);
    let to = b.make(Op::IntMul, Ty::U32, &[thread, step]);
    let ray = std::array::from_fn(|n| b.load(whole(rays), bytes(from, 4 * n as u32), Ty::F32));
    let mask = b.load(whole(rays), bytes(from, 32), Ty::U32);
    for (n, flags) in [0x201, 0x200].into_iter().enumerate() {
        let query = Query(n as u32);
        let what = What::Trace(Trace { query, flags, more: None, mask, ray, limit: None });
        let trace = b.access(whole(scene).into(), Address::Whole, what, Ty::U32);
        b.line(Stmt::Do(trace));
        b.turns(|b, name| {
            let more = b.make(Op::Proceed(query), Ty::BOOL, &[]);
            b.choose(
                more,
                |b| {
                    let u = b.make(Op::Hit { query, which: Which::Candidate, hit: Hit::Barycentric(0) }, Ty::F32, &[]);
                    let half = b.f32(0.5);
                    let inside = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[u, half]);
                    b.choose(inside, |b| b.effect(Op::Commit(query)), |_| {});
                },
                |b| b.line(Stmt::Break(name)),
            );
        });
        let any = b.make(Op::Hit { query, which: Which::Committed, hit: Hit::Any }, Ty::BOOL, &[]);
        b.choose(
            any,
            |b| {
                let at = 16 * n as u32;
                b.store(whole(out), bytes(to, at), one);
                for (k, hit) in (1..).zip([Hit::Time, Hit::Primitive]) {
                    let v = b.make(Op::Hit { query, which: Which::Committed, hit }, Ty::one(hit.scalar()), &[]);
                    b.store(whole(out), bytes(to, at + 4 * k), v);
                }
            },
            |_| {},
        );
    }
    b.finish()
}
