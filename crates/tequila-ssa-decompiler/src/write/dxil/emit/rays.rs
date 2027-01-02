//! Ray queries. A query is one object of the whole program, made in the first
//! block; a trace starts it.
//!
//! Where the program computes the slot of the scene, the ray is traced only if
//! the slot holds one. The query may then have no ray: who asks it for a
//! triangle is told there is none, and the query is not asked.

use super::{Emit, NOTHING, Parts};
use crate::clean::{Access, Binding, Def, Hit, Op, Query, Trace, What, Which};
use crate::write::dxil::format::{Attr, Pred, Term, V};
use crate::write::dxil::{Refused, no_rule};

/// What is known of a query where the lines stand.
pub(super) struct Asked {
    query: Query,
    object: V,
    ray: Ray,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ray {
    /// No line before this one traced it, or one in a branch.
    Unknown,
    Traced,
    /// Traced where this holds.
    Where(V),
}

const COMMITTED_NOTHING: u32 = 0;

impl Emit<'_> {
    /// Makes the queries, in the first block.
    pub fn queries(&mut self, accesses: &[(&Access, &Def)]) {
        for (a, _) in accesses {
            if let What::Trace(t) = a.what
                && self.queries.iter().all(|q| q.query != t.query)
            {
                let flags = self.o.m.i32(t.flags);
                let object = self.o.op("dx.op.allocateRayQuery", self.o.t.i32, Attr::NoUnwind, 178, &[flags]);
                self.queries.push(Asked { query: t.query, object, ray: Ray::Unknown });
            }
        }
    }

    /// What is known of the rays where a body begins, for its end.
    pub fn traces_known(&self) -> Vec<Ray> {
        self.queries.iter().map(|q| q.ray).collect()
    }

    /// Behind a body: a ray it traced may not have been traced.
    pub fn forget_traces(&mut self, before: &[Ray]) {
        for (q, &before) in self.queries.iter_mut().zip(before) {
            if q.ray != before {
                q.ray = Ray::Unknown;
            }
        }
    }

    fn query(&mut self, q: Query) -> &mut Asked {
        self.queries.iter_mut().find(|a| a.query == q).expect("made for every trace")
    }

    pub fn trace(&mut self, d: &Def, a: &Access, on: Binding, t: &Trace) -> Result<Parts, Refused> {
        if t.limit.is_some() {
            return no_rule("a limit of steps `lower` leaves open", d.place);
        }
        let view = self.view(on, d, a)?;
        let more = if let Some(more) = t.more { self.part(more, 0) } else { self.o.m.i32(0) };
        let mut args = [NOTHING; 12];
        args[..4].copy_from_slice(&[self.query(t.query).object, view.handle, more, self.part(t.mask, 0)]);
        for (arg, &v) in args[4..].iter_mut().zip(&t.ray) {
            *arg = self.part(v, 0);
        }
        let void = self.o.t.void;
        let after = view.scene.map(|scene| {
            let (then, after) = (self.o.m.new_block(), self.o.m.new_block());
            self.o.m.end(Term::CondBr(scene, then, after));
            self.o.m.begin(then);
            after
        });
        self.o.op("dx.op.rayQuery_TraceRayInline", void, Attr::NoUnwind, 179, &args);
        if let Some(after) = after {
            self.o.m.end(Term::Br(after));
            self.o.m.begin(after);
        }
        self.query(t.query).ray = view.scene.map_or(Ray::Traced, Ray::Where);
        Ok([NOTHING; 4])
    }

    /// The yes or no of a query with a ray; no for one without.
    fn if_traced(&mut self, q: Query, place: u32, ask: impl FnOnce(&mut Self, V) -> V) -> Result<V, Refused> {
        let &mut Asked { object, ray, .. } = self.query(q);
        let scene = match ray {
            Ray::Unknown => return no_rule("a ray query whose ray may not be traced", place),
            Ray::Traced => return Ok(ask(self, object)),
            Ray::Where(scene) => scene,
        };
        let from = self.o.m.current();
        let (then, after) = (self.o.m.new_block(), self.o.m.new_block());
        self.o.m.end(Term::CondBr(scene, then, after));
        self.o.m.begin(then);
        let answer = ask(self, object);
        self.o.m.end(Term::Br(after));
        self.o.m.begin(after);
        let (ty, no) = (self.o.m.type_of(answer), self.o.m.bool(false));
        let phi = self.o.m.phi(ty);
        self.o.m.set_phi(phi, &[(no, from), (answer, then)]);
        Ok(phi)
    }

    /// The operations on a query beside its trace.
    pub fn ask(&mut self, d: &Def) -> Result<Parts, Refused> {
        let void = self.o.t.void;
        let answer = match d.op {
            Op::Proceed(q) => self.if_traced(q, d.place, |e, object| {
                let bool = e.o.m.int(1);
                e.o.op("dx.op.rayQuery_Proceed.i1", bool, Attr::NoUnwind, 180, &[object])
            })?,
            Op::Abort(q) | Op::Commit(q) => {
                let object = self.query(q).object;
                let (name, code) = match d.op {
                    Op::Abort(_) => ("dx.op.rayQuery_Abort", 181),
                    _ => ("dx.op.rayQuery_CommitNonOpaqueTriangleHit", 182),
                };
                self.o.op(name, void, Attr::NoUnwind, code, &[object]);
                NOTHING
            }
            Op::Hit { query, which, hit } => self.hit(query, which, hit, d.place)?,
            _ => return no_rule(format!("the operation {:?}", d.op), d.place),
        };
        Ok([answer, NOTHING, NOTHING, NOTHING])
    }

    fn hit(&mut self, q: Query, which: Which, hit: Hit, place: u32) -> Result<V, Refused> {
        let near = which == Which::Committed;
        let object = self.query(q).object;
        // The number of the operation: of the candidate, of the nearest hit.
        let (name, codes, more) = match hit {
            Hit::Any if near => {
                return self.if_traced(q, place, |e, object| {
                    let status = e.state("dx.op.rayQuery_StateScalar.i32", 184, &[object]);
                    let nothing = e.o.m.i32(COMMITTED_NOTHING);
                    e.o.m.cmp(Pred::Ne, status, nothing)
                });
            }
            Hit::Any => return Ok(self.o.m.bool(true)),
            Hit::Limit => return no_rule("a question for the limit of a walk that has none", place),
            // D3D12 has it from shader model 6.10 on.
            Hit::Corner { .. } => return no_rule("a point of the triangle a ray hit", place),
            Hit::Time => ("dx.op.rayQuery_StateScalar.f32", [199, 200], vec![]),
            Hit::Barycentric(n) => ("dx.op.rayQuery_StateVector.f32", [193, 194], vec![self.o.m.i8(n)]),
            Hit::FrontFace => ("dx.op.rayQuery_StateScalar.i1", [191, 192], vec![]),
            Hit::InstanceIndex => ("dx.op.rayQuery_StateScalar.i32", [201, 207], vec![]),
            Hit::InstanceId => ("dx.op.rayQuery_StateScalar.i32", [202, 208], vec![]),
            Hit::Geometry => ("dx.op.rayQuery_StateScalar.i32", [203, 209], vec![]),
            Hit::Primitive => ("dx.op.rayQuery_StateScalar.i32", [204, 210], vec![]),
            Hit::Contribution => ("dx.op.rayQuery_StateScalar.i32", [214, 215], vec![]),
            Hit::ObjectToWorld { row, column } | Hit::WorldToObject { row, column } => {
                let codes = if matches!(hit, Hit::ObjectToWorld { .. }) { [186, 188] } else { [187, 189] };
                ("dx.op.rayQuery_StateMatrix.f32", codes, vec![self.o.m.i32(row.into()), self.o.m.i8(column)])
            }
        };
        let args: Vec<V> = [object].into_iter().chain(more).collect();
        Ok(self.state(name, codes[usize::from(near)], &args))
    }

    fn state(&mut self, name: &'static str, code: u32, args: &[V]) -> V {
        let answer = match name.rsplit('.').next() {
            Some("f32") => self.o.t.f32,
            Some("i1") => self.o.m.int(1),
            _ => self.o.t.i32,
        };
        self.o.op(name, answer, Attr::ReadOnly, code, args)
    }
}
