use crate::build::{Build, entry, whole};
use crate::clean::*;
use crate::write::hlsl::{Names, print};

const Q: Query = Query(0);

fn hit(b: &mut Build, which: Which, hit: Hit) -> Value {
    b.make(Op::Hit { query: Q, which, hit }, Ty::one(hit.scalar()), &[])
}

/// A ray down the z axis; `body` tests each triangle, `after` looks at the
/// nearest hit.
fn text(flags: u32, limit: bool, body: impl FnOnce(&mut Build), after: impl FnOnce(&mut Build) -> Value) -> Result<String, String> {
    let mut b = Build::new([8, 8, 1]);
    let scene = b.resource(Class::Read, Shape::Scene, entry(0));
    let out = b.resource(Class::Write, Shape::Bytes, entry(1));
    let (zero, one, far, mask) = (b.f32(0.0), b.f32(1.0), b.f32(100.0), b.u32(0xFF));
    let ray = [zero, zero, zero, zero, zero, zero, one, far];
    let limit = limit.then_some(mask);
    let what = What::Trace(Trace { query: Q, flags, more: None, mask, ray, limit });
    let trace = b.access(whole(scene).into(), Address::Whole, what, Ty::U32);
    b.line(Stmt::Do(trace));
    b.turns(|b, name| {
        let more = b.make(Op::Proceed(Q), Ty::BOOL, &[]);
        b.choose(more, body, |b| b.line(Stmt::Break(name)));
    });
    let v = after(&mut b);
    b.store(whole(out), Address::Bytes(Offset::default()), v);
    print(&b.finish(), &Names::default()).map_err(|e| e.to_string())
}

fn near(b: &mut Build) -> Value {
    hit(b, Which::Committed, Hit::Time)
}

#[test]
fn a_walk_is_a_while_round_proceed() {
    let body = |b: &mut Build| {
        let (u, half) = (hit(b, Which::Candidate, Hit::Barycentric(0)), b.f32(0.5));
        let inside = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[u, half]);
        b.choose(inside, |b| b.effect(Op::Commit(Q)), |_| {});
    };
    let t = text(0x204, false, body, near).unwrap();
    let lines: Vec<&str> = t.lines().map(str::trim).collect();
    let at = |what: &str| lines.iter().position(|l| *l == what).unwrap_or_else(|| panic!("no {what} in\n{t}"));
    at("RayQuery<RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH | RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> q0;");
    let trace = at("q0.TraceRayInline(t0, RAY_FLAG_NONE, 0xff, ray0);");
    let (turn, test) = (at("while (q0.Proceed())"), at("if (q0.CandidateTriangleBarycentrics().x < 0.5)"));
    let (take, read) = (at("q0.CommitNonOpaqueTriangleHit();"), t.find("q0.CommittedRayT()").unwrap());
    assert!(trace < turn && turn < test && test < take && read > t.find("q0.Commit").unwrap(), "{t}");
}

/// A query answers for the nearest hit so far: read before the hit is taken,
/// it is another number than behind it.
#[test]
fn an_answer_does_not_move_past_the_hit_that_changes_it() {
    let body = |b: &mut Build| {
        let old = hit(b, Which::Committed, Hit::Time);
        b.effect(Op::Commit(Q));
        let out = ResourceId(1);
        b.store(whole(out), Address::Bytes(Offset { value: None, fixed: 4 }), old);
    };
    let t = text(0, false, body, near).unwrap();
    assert!(t.find("= q0.CommittedRayT();").unwrap() < t.find("CommitNonOpaque").unwrap(), "{t}");
}

#[test]
fn a_corner_is_a_point_of_the_hit_triangle() {
    let corner = |b: &mut Build| hit(b, Which::Committed, Hit::Corner { corner: 2, axis: 1 });
    assert!(text(0, false, |_| {}, corner).unwrap().contains("q0.CommittedTriangleObjectPositions().p2.y"));
}

/// A walk with a limit counts its turns down, and knows whether it ran out.
#[test]
fn a_limit_ends_the_while() {
    let far = |b: &mut Build| {
        let (t, over) = (hit(b, Which::Committed, Hit::Time), hit(b, Which::Committed, Hit::Limit));
        let none = b.f32(0.0);
        b.make(Op::Select, Ty::F32, &[over, none, t])
    };
    let t = text(0, true, |_| {}, far).unwrap();
    let place = |what: &str| t.find(what).unwrap_or_else(|| panic!("no {what} in\n{t}"));
    assert!(place("uint left0;") < place("left0 = "), "{t}");
    assert!(place("left0 = ") < place("while (left0-- != 0 && q0.Proceed())"), "{t}");
    assert!(place("while (") < place("(left0 == 0xffffffff) ?"), "{t}");
}
