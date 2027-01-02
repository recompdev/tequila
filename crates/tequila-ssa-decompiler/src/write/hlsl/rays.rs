//! Ray queries: the query as a variable, its walk as a `while`, what it knows
//! of a triangle as its methods.

use super::*;
use crate::clean::{Hit, Loop, Query, Trace, What, Which};

/// The flags D3D12 gives a query, lowest first.
const FLAGS: [&str; 10] = [
    "FORCE_OPAQUE",
    "FORCE_NON_OPAQUE",
    "ACCEPT_FIRST_HIT_AND_END_SEARCH",
    "SKIP_CLOSEST_HIT_SHADER",
    "CULL_BACK_FACING_TRIANGLES",
    "CULL_FRONT_FACING_TRIANGLES",
    "CULL_OPAQUE",
    "CULL_NON_OPAQUE",
    "SKIP_TRIANGLES",
    "SKIP_PROCEDURAL_PRIMITIVES",
];

pub(super) fn name(q: Query) -> String {
    format!("q{}", q.0)
}

impl Writer<'_> {
    /// The queries as variables, each with the flags it always has.
    pub(super) fn queries(&self) -> String {
        let mut out = String::new();
        let mut all: Vec<Trace> = vec![];
        each_line(self.p, self.p.main, &mut |s| {
            if let Stmt::Do(v) = s
                && let Op::Access(a) = self.p.def(v).op
                && let What::Trace(t) = self.p.access(a).what
            {
                all.push(t);
            }
        });
        all.sort_by_key(|t| t.query);
        for t in all {
            let set = FLAGS.iter().enumerate().filter(|(n, _)| t.flags >> n & 1 == 1).map(|(_, f)| format!("RAY_FLAG_{f}"));
            let set: Vec<String> = set.collect();
            let flags = if set.is_empty() { "RAY_FLAG_NONE".into() } else { set.join(" | ") };
            let _ = writeln!(out, "    RayQuery<{flags}> {};", name(t.query));
            if t.limit.is_some() {
                let _ = writeln!(out, "    uint left{};", t.query.0);
            }
        }
        out
    }

    pub(super) fn trace(&self, on: &str, t: &Trace) -> Result<Vec<String>, Unwritten> {
        let q = name(t.query);
        let mut r = vec![];
        for v in t.ray {
            r.push(self.text(v, expr::CHOICE)?);
        }
        let more = t.more.map_or(Ok("RAY_FLAG_NONE".into()), |v| self.text(v, expr::CHOICE))?;
        let mask = match self.p.constant(t.mask) {
            Some(k) => format!("0x{k:x}"),
            None => self.text(t.mask, expr::CHOICE)?,
        };
        let mut lines = vec![
            format!("RayDesc ray{};", t.query.0),
            format!("ray{}.Origin = float3({}, {}, {});", t.query.0, r[0], r[1], r[2]),
            format!("ray{}.TMin = {};", t.query.0, r[3]),
            format!("ray{}.Direction = float3({}, {}, {});", t.query.0, r[4], r[5], r[6]),
            format!("ray{}.TMax = {};", t.query.0, r[7]),
            format!("{q}.TraceRayInline({on}, {more}, {mask}, ray{});", t.query.0),
        ];
        if let Some(n) = t.limit {
            lines.push(format!("left{} = {};", t.query.0, self.text(n, expr::CHOICE)?));
        }
        Ok(lines)
    }

    /// Asks a query for its next triangle. A walk with a limit takes no more
    /// turns than that; its turns are triangles, of which a walk meets fewer
    /// than boxes, so it stops no earlier than the one the limit is for.
    pub(super) fn proceed(&self, q: Query) -> String {
        let go = format!("{}{}.Proceed()", self.if_traced(q), name(q));
        if self.limited(q) { format!("left{}-- != 0 && {go}", q.0) } else { go }
    }

    /// Of a query whose ray may not be traced, on a PC: no to every question.
    fn if_traced(&self, q: Query) -> String {
        if self.pc.is_some_and(|pc| pc.chosen == Some(q)) { format!("traced{} && ", q.0) } else { String::new() }
    }

    fn limited(&self, q: Query) -> bool {
        self.p.accesses.iter().any(|a| matches!(&a.what, What::Trace(t) if t.query == q && t.limit.is_some()))
    }

    /// The text of what a query answers, `None` for any other value.
    pub(super) fn answer(&self, v: Value) -> Option<String> {
        let (query, which, hit) = match self.p.def(v).op {
            Op::Proceed(q) => return Some(format!("({})", self.proceed(q))),
            Op::Hit { query, which, hit } => (query, which, hit),
            _ => return None,
        };
        let of = if which == Which::Committed { "Committed" } else { "Candidate" };
        let axis = |n: u8| ["x", "y", "z"][usize::from(n % 3)];
        let what = match hit {
            Hit::Any if which == Which::Committed => {
                return Some(format!("{}{}.CommittedStatus() != COMMITTED_NOTHING", self.if_traced(query), name(query)));
            }
            Hit::Any => return Some("true".into()),
            Hit::Limit => return self.limited(query).then(|| format!("(left{} == 0xffffffff)", query.0)),
            // From shader model 6.10 on.
            Hit::Corner { corner, axis: n } => format!("TriangleObjectPositions().p{corner}.{}", axis(n)),
            Hit::Time if which == Which::Candidate => "TriangleRayT()".into(),
            Hit::Time => "RayT()".into(),
            Hit::Barycentric(n) => format!("TriangleBarycentrics().{}", axis(n)),
            Hit::FrontFace => "TriangleFrontFace()".into(),
            Hit::InstanceId => "InstanceID()".into(),
            Hit::InstanceIndex => "InstanceIndex()".into(),
            Hit::Contribution => "InstanceContributionToHitGroupIndex()".into(),
            Hit::Geometry => "GeometryIndex()".into(),
            Hit::Primitive => "PrimitiveIndex()".into(),
            Hit::ObjectToWorld { row, column } => format!("ObjectToWorld3x4()[{row}][{column}]"),
            Hit::WorldToObject { row, column } => format!("WorldToObject3x4()[{row}][{column}]"),
        };
        Some(format!("{}.{of}{what}", name(query)))
    }

    /// Whether the answer stays what it is as long as the value may be read:
    /// a hit changes at the loop's next turn, the nearest one inside its loop.
    pub(super) fn stays(&self, v: Value) -> bool {
        match self.p.def(v).op {
            // As our DXIL: asked where the line stands.
            _ if self.pc.is_some() => false,
            Op::Hit { query, hit: Hit::Limit, .. } => !self.in_walk(v, query),
            Op::Hit { which: Which::Candidate, .. } => true,
            Op::Hit { query, .. } => {
                let mut takes = false;
                each_line(self.p, self.p.main, &mut |s| {
                    takes |= matches!(s, Stmt::Do(v) if self.p.def(v).op == Op::Commit(query));
                });
                !takes || !self.in_walk(v, query)
            }
            _ => false,
        }
    }

    fn in_walk(&self, v: Value, q: Query) -> bool {
        let mut found = false;
        each_line(self.p, self.p.main, &mut |s| {
            if let Stmt::Loop { body, .. } = s
                && self.walked(body).is_some_and(|w| w.0 == q)
            {
                each_line(self.p, body, &mut |s| found |= matches!(s, Stmt::Let(x) if x == v));
            }
        });
        found
    }

    /// The query a loop walks with, the variables it reads first, what it does
    /// at each triangle and what it leaves by: a loop that starts by asking
    /// whether to go on and ends where the answer is no.
    fn walked(&self, body: Body) -> Option<(Query, Vec<Stmt>, Body, Body)> {
        let is = |s: &Stmt, fits: fn(Op) -> bool| matches!(*s, Stmt::Let(v) if fits(self.p.def(v).op));
        let [first @ .., Stmt::If { when, then, other }] = self.p.body(body) else { return None };
        let Op::Proceed(q) = self.p.def(*when).op else { return None };
        let reads: Vec<Stmt> = first.iter().filter(|&&s| s != Stmt::Let(*when)).copied().collect();
        let [leaves @ .., Stmt::Break(_)] = self.p.body(*other) else { return None };
        let fits = reads.iter().all(|s| is(s, |op| matches!(op, Op::Join(_))))
            && reads.len() + 1 == first.len()
            && leaves.iter().all(|s| matches!(s, Stmt::Set(..)))
            && (leaves.is_empty() || reads.iter().all(|s| matches!(*s, Stmt::Let(v) if self.alias[v.0 as usize])))
            && self.uses[when.0 as usize] == 1;
        fits.then_some((q, reads, *then, *other))
    }

    /// `while (q.Proceed())` for a loop that is one.
    pub(super) fn walk(&mut self, _name: Loop, body: Body, deep: usize, out: &mut String) -> Result<bool, Unwritten> {
        let Some((q, reads, then, leaves)) = self.walked(body).filter(|_| self.pc.is_none()) else { return Ok(false) };
        let pad = "    ".repeat(deep);
        let _ = writeln!(out, "{pad}while ({})\n{pad}{{", self.proceed(q));
        for s in reads {
            self.line(s, deep + 1, out)?;
        }
        self.body(then, deep + 1, out)?;
        let _ = writeln!(out, "{pad}}}");
        for i in 0..self.p.body(leaves).len() - 1 {
            self.grouped(leaves, i, deep, out)?;
        }
        Ok(true)
    }
}

#[cfg(test)]
#[path = "rays_tests.rs"]
mod tests;
