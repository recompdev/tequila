// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! The points of the triangle a ray hit.
//!
//! The console reads them out of its structure. D3D12 gives them back from
//! shader model 6.10 on only, so they come from the buffers the structure was
//! built from: the title's own record of the hit geometry, which the program
//! already binds, names these, and the host knows the two that no record names.
//!
//! All nine numbers of a triangle are read once, where the first is asked for.
//! Nothing is read where there is no hit: a record of no hit names any slot.

use crate::clean::{
    Address, Body, Class, Clean, Compare, Def, Element, Hit, Offset, Op, Query, Resource, ResourceId, Scalar, Shape, Stmt,
    Ty, Value, What, Which, Bound, each_line,
};
use crate::triangle::{Buffers, FIRST, FLAGS, INDICES, Lines, NO_BUFFERS, RECORD, of_the_heap};
use crate::write::dxil::{HitPoints, Host, Place, Refused, no_rule};

/// Every program masks the number of the record with this.
const LAST_RECORD: u32 = 0x3FFF;
/// Four words: the slots of the indices, of the points and of the deformed
/// normals, 0 of a geometry at rest, and the first index.
const SLOTS: u32 = INDICES;
const _: () = assert!(FIRST == SLOTS + 12);
/// Two words: where the points start, and how far apart they are.
const PLACE: u32 = 28;

const STRANDS: u32 = 8;
/// Points of three floats.
const PLAIN: u32 = 12;
/// Points of four 16-bit numbers. In front of the first one stand 32 bytes:
/// three floats to add and the order of the axes, then three to multiply by.
const SMALL: u32 = 8;

/// The nine numbers, corner by corner.
type Points = [Value; 9];

/// Lowers every [`Hit::Corner`]. The answer is the resource that has the
/// host's words, and where it is.
pub(in crate::write::dxil) fn run(p: &mut Clean, host: &dyn Host) -> Result<Option<(ResourceId, Place)>, Refused> {
    let asks = |d: &&Def| matches!(d.op, Op::Hit { hit: Hit::Corner { .. }, .. });
    let Some(place) = p.values.iter().find(asks).map(|d| d.place) else { return Ok(None) };
    let Some(HitPoints { words, deformed, strands }) = host.hit_points() else {
        return no_rule("a point of the triangle a ray hit, which the host says nothing of", place);
    };
    let is_record = |r: &Resource| r.class == Class::Read && r.shape == (Shape::Structured { stride: RECORD }) && matches!(r.bound, Bound::Table { .. });
    let mut found = (0..).zip(&p.resources).filter(|(_, r)| is_record(r)).map(|(n, _)| ResourceId(n));
    let (Some(records), None) = (found.next(), found.next()) else {
        return no_rule("a point of the triangle a ray hit without the one table of geometries", place);
    };
    let buffers = Buffers::add(p);
    let own = Own { records, buffers, words: of_the_heap(p, Shape::Bytes, Element::None, 0), deformed, strands };
    let main = p.main;
    Walk { p, own }.body(main, &mut Vec::new());
    Ok(Some((own.words, Place::Register(words))))
}

/// The buffers the points come from.
#[derive(Clone, Copy)]
struct Own {
    records: ResourceId,
    buffers: Buffers,
    /// The host's words, and which of them name the shared buffers.
    words: ResourceId,
    deformed: u32,
    strands: u32,
}

struct Walk<'a> {
    p: &'a mut Clean,
    own: Own,
}

type Known = Vec<(Query, Which, Points)>;

impl Walk<'_> {
    /// `known`: the triangles read before this body that are still the same.
    fn body(&mut self, b: Body, known: &mut Known) {
        let lines = std::mem::take(&mut self.p.bodies[b.0 as usize]);
        let mut out = Vec::with_capacity(lines.len());
        for line in lines {
            let mut other = Vec::new();
            self.moves(line, &mut other);
            known.retain(|k| !other.contains(&k.0));
            match line {
                Stmt::If { then, other, .. } => {
                    self.body(then, &mut known.clone());
                    self.body(other, &mut known.clone());
                }
                Stmt::Loop { body, .. } => self.body(body, &mut known.clone()),
                Stmt::Let(v) => {
                    if let Op::Hit { query, which, hit: Hit::Corner { corner, axis } } = self.p.def(v).op {
                        let points = match known.iter().find(|k| (k.0, k.1) == (query, which)) {
                            Some(k) => k.2,
                            None => {
                                let place = self.p.def(v).place;
                                let mut m = Lines { p: &mut *self.p, lines: std::mem::take(&mut out), place };
                                let points = self.own.points(&mut m, query, which);
                                out = m.lines;
                                known.push((query, which, points));
                                points
                            }
                        };
                        let point = points[usize::from(corner) * 3 + usize::from(axis)];
                        let d = &mut self.p.values[v.0 as usize];
                        (d.op, d.args) = (Op::Bits, [point, Value::NONE, Value::NONE, Value::NONE]);
                    }
                }
                _ => {}
            }
            out.push(line);
        }
        self.p.bodies[b.0 as usize] = out;
    }

    /// The queries a line, or one inside it, brings to another triangle.
    fn moves(&self, line: Stmt, out: &mut Vec<Query>) {
        let mut look = |s: Stmt| {
            let (Stmt::Let(v) | Stmt::Do(v)) = s else { return };
            out.extend(match self.p.def(v).op {
                Op::Proceed(q) | Op::Commit(q) => Some(q),
                Op::Access(a) => if let What::Trace(t) = self.p.access(a).what { Some(t.query) } else { None },
                _ => None,
            });
        };
        look(line);
        let bodies = match line {
            Stmt::If { then, other, .. } => vec![then, other],
            Stmt::Loop { body, .. } => vec![body],
            _ => vec![],
        };
        bodies.into_iter().for_each(|b| each_line(self.p, b, &mut look));
    }
}

impl Own {
    /// The points of the triangle, in the order it was built in: the first
    /// barycentric is that of the second one.
    fn points(self, m: &mut Lines, query: Query, which: Which) -> Points {
        let any = m.ask(query, which, Hit::Any);
        m.either(
            any,
            Ty::F32,
            |m| {
                let first = m.ask(query, which, Hit::Contribution);
                let geometry = m.ask(query, which, Hit::Geometry);
                let triangle = m.ask(query, which, Hit::Primitive);
                let record = m.word(Op::IntAdd, first, geometry);
                let record = m.by(Op::And, record, LAST_RECORD);
                self.of_record(m, record, triangle)
            },
            none,
        )
    }

    fn of_record(self, m: &mut Lines, index: Value, triangle: Value) -> Points {
        let Own { records, buffers, .. } = self;
        let at = |fixed| Address::Element { index, byte: Offset { value: None, fixed } };
        let [flags] = m.read(records, None, at(FLAGS));
        let [indices, points, deformed, first] = m.read(records, None, at(SLOTS));
        let [start, apart] = m.read(records, None, at(PLACE));
        let nothing = m.has(flags, NO_BUFFERS);
        m.either(nothing, Ty::F32, none, |m| {
            let corners = m.corners(buffers, flags, indices, first, triangle);
            let strands = m.has(flags, STRANDS);
            let deformed = m.is(Compare::IntNe, deformed, 0);
            // Geometries share these buffers: the record has the first point.
            let shared = m.make(Op::BoolOr, Ty::BOOL, &[strands, deformed]);
            let [slot, start, apart] = m.either(
                shared,
                Ty::U32,
                |m| {
                    let [of_strands, of_deformed] = [self.strands, self.deformed].map(|word| m.k(4 * word));
                    let word = m.pick(strands, of_strands, of_deformed);
                    let [slot] = m.read(self.words, None, Address::Bytes(Offset { value: Some(word), fixed: 0 }));
                    [slot, m.by(Op::IntMul, start, PLAIN), m.k(PLAIN)]
                },
                |_| [points, start, apart],
            );
            let small = m.is(Compare::IntEq, apart, SMALL);
            m.either(small, Ty::F32, |m| self.small(m, slot, start, corners), |m| self.plain(m, slot, start, apart, corners))
        })
    }

    fn plain(self, m: &mut Lines, slot: Value, start: Value, apart: Value, corners: [Value; 3]) -> Points {
        let points = corners.map(|n| {
            let at = m.word(Op::IntMul, n, apart);
            let at = m.word(Op::IntAdd, start, at);
            m.words::<3>(self.buffers, slot, at, 0).map(|w| m.make(Op::Bits, Ty::F32, &[w]))
        });
        std::array::from_fn(|n| points[n / 3][n % 3])
    }

    fn small(self, m: &mut Lines, slot: Value, start: Value, corners: [Value; 3]) -> Points {
        let head = m.by(Op::IntSub, start, 32);
        let [x, y, z, order] = m.words(self.buffers, slot, head, 0);
        let more = [x, y, z].map(|w| m.make(Op::Bits, Ty::F32, &[w]));
        let times = m.words::<3>(self.buffers, slot, head, 16).map(|w| m.make(Op::Bits, Ty::F32, &[w]));
        // 0: z, y, x. 1: y, z, x. Else x, y, z.
        let [zyx, yzx] = [0, 1].map(|k| m.is(Compare::IntEq, order, k));
        let points = corners.map(|n| {
            let at = m.by(Op::IntMul, n, SMALL);
            let at = m.word(Op::IntAdd, start, at);
            let [a, b] = m.words(self.buffers, slot, at, 0);
            // 24 bits, 24 bits with the lowest ones first, 16 bits.
            let x = m.by(Op::ShiftRight, a, 8);
            let y = m.by(Op::And, b, 0xFFFF);
            let y = m.by(Op::ShiftLeft, y, 8);
            let low = m.by(Op::And, a, 0xFF);
            let y = m.word(Op::Or, y, low);
            let z = m.by(Op::ShiftRight, b, 16);
            let own: [Value; 3] = std::array::from_fn(|k| {
                let q = m.make(Op::UnsignedToFloat, Ty::F32, &[[x, y, z][k]]);
                let far = m.make(Op::FloatMul, Ty::F32, &[times[k], q]);
                m.make(Op::FloatAdd, Ty::F32, &[more[k], far])
            });
            [[2, 1, 0], [1, 2, 1], [0, 0, 2]].map(|[of_zyx, of_yzx, of_xyz]: [usize; 3]| {
                let other = m.pick(yzx, own[of_yzx], own[of_xyz]);
                m.pick(zyx, own[of_zyx], other)
            })
        });
        std::array::from_fn(|n| points[n / 3][n % 3])
    }
}

fn none(m: &mut Lines) -> Points {
    [m.constant(Scalar::F32, 0); 9]
}

#[cfg(test)]
#[path = "points_tests.rs"]
mod tests;
