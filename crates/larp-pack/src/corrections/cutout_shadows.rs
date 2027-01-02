// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! What has holes in its picture casts the shadow of the picture.
//!
//! A ray for the sun's shadow stops at every triangle that may have holes, and
//! the program says whether it hits. The title's does so for the flat cards of
//! far trees alone, whose picture it reads. Of the others it takes a triangle
//! of foliage as a whole, so each leaf casts the square it is drawn on, and
//! none of the rest: fences and railings cast nothing. The settings of this
//! console never run these programs; High for the sun's rays does here.
//!
//! Now the picture is read at the hit, by the title's own record of the
//! geometry: the engine writes there the picture, what its coordinates are
//! multiplied by and what is added, and how much of it has to be there. That
//! last number is 0 where the material has no holes, and there the title's own
//! answer stays; so it does for tinted glass and for what has no triangles of
//! its own. The picture is read in its first level, as the title reads the
//! cards'.

use tequila_ssa_decompiler::clean::{
    Address, Binding, Body, Bound, Class, Clean, Compare, Def, Element, Filter, Fold, Hit, Join, Level, Offset, Op, Query,
    Resource, ResourceId, Sampler, Sampling, Scalar, Shape, Stmt, Test, Ty, Value, What, Which, Wrap, Border,
};
use tequila_ssa_decompiler::triangle::{Buffers, FIRST, FLAGS, INDICES, Lines, NO_BUFFERS, RECORD, VERTICES, of_the_heap};

/// What the geometry is made of: the kind in the lowest bits, and bits that
/// say it is tinted glass.
const MATERIAL: u32 = 0;
const FOLIAGE: u32 = 3;
const GLASS: u32 = 0x3C000;
/// Of [`FLAGS`]: a flat card, a strand of hair.
const CARD: u32 = 0x20;
const STRAND: u32 = 8;
const PICTURE: u32 = 52;
/// Two factors and two numbers to add.
const PLACED: u32 = 68;
/// The least alpha that is there.
const LEAST: u32 = 84;

/// In front of the vertices: how the coordinates are kept, and their scale.
const COORDINATES: u32 = 12;
const SCALE: u32 = 124;
/// Two whole floats; else two numbers of 16 bits.
const FLOATS: u32 = 2;

/// The bits of a slot of the heap in a word of the record.
const SLOT: u32 = 0x07FF_FFFF;

/// The one the title draws such pictures with, without its anisotropy.
const REPEATS: Sampler = Sampler {
    min: Filter::Linear,
    mag: Filter::Linear,
    mip: Filter::Linear,
    anisotropy: 1,
    wrap: [Wrap::Wrap; 3],
    least_lod: 0,
    most_lod: 3072,
    lod_bias: 0,
    fold: Fold::Average,
    test: Test::Never,
    border: Border::TransparentBlack,
    rounds: false,
};

/// Where the title answers without a picture.
struct Answer {
    body: Body,
    /// All ones for a hit.
    says: Join,
    query: Query,
    records: Binding,
    record: Value,
    flags: Value,
    material: Value,
    place: u32,
}

/// `v` is `op` of the constant `k` and of the value it gives.
fn with(p: &Clean, v: Value, op: Op, k: u32) -> Option<Value> {
    let d = p.def(v);
    let [a, b] = [d.args[0], d.args[1]];
    if d.op != op {
        return None;
    }
    [(a, b), (b, a)].into_iter().find_map(|(c, v)| (p.constant(c) == Some(k)).then_some(v))
}

/// The table and the number of the record that `v` is word `byte / 4` of.
fn of_record(p: &Clean, v: Value, byte: u32) -> Option<(Binding, Value)> {
    let Op::Access(a) = p.def(v).op else { return None };
    let a = p.access(a);
    let (Some(on), What::Load { .. }, Address::Element { index, byte: at }) = (a.on, a.what, a.at) else { return None };
    let record = p.resources[on.resource.0 as usize].shape == Shape::Structured { stride: RECORD };
    (record && at == Offset { value: None, fixed: byte } && p.ty(v) == Ty::U32).then_some((on, index))
}

/// The query whose candidate the record `v` is of.
fn candidate(p: &Clean, v: Value) -> Option<Query> {
    let d = p.def(v);
    let of = |v| with(p, v, Op::And, 0x3FFF).map(|v| p.def(v).op);
    match (d.op, d.args[..2].iter().find_map(|&v| of(v))) {
        (Op::IntAdd, Some(Op::Hit { query, which: Which::Candidate, hit: Hit::Contribution })) => Some(query),
        _ => None,
    }
}

fn answer(p: &Clean, when: Value, then: Body, other: Body) -> Option<Answer> {
    let flags = with(p, with(p, when, Op::Compare(Compare::IntEq), 0)?, Op::And, CARD)?;
    let (records, record) = of_record(p, flags, FLAGS)?;
    let query = candidate(p, record)?;
    let last = |b: Body| if let Some(&Stmt::Set(j, v)) = p.body(b).last() { Some((j, v)) } else { None };
    let ((says, whole), (card, _)) = (last(then)?, last(other)?);
    let &Def { op: Op::Select, args: [foliage, yes, no, _], place, .. } = p.def(whole) else { return None };
    let answers = [yes, no].map(|v| p.constant(v)) == [Some(u32::MAX), Some(0)];
    let material = with(p, with(p, foliage, Op::Compare(Compare::IntEq), FOLIAGE)?, Op::And, 7)?;
    let same = of_record(p, material, MATERIAL)? == (records, record);
    (says == card && answers && same).then_some(Answer { body: then, says, query, records, record, flags, material, place })
}

struct Own {
    buffers: Buffers,
    picture: ResourceId,
    sampler: ResourceId,
}

pub(super) fn repair(p: &mut Clean) -> bool {
    let lines = || p.bodies.iter().flatten();
    let found: Vec<_> = lines()
        .filter_map(|s| if let Stmt::If { when, then, other } = *s { answer(p, when, then, other) } else { None })
        .collect();
    let walks = lines().filter(|s| matches!(s, Stmt::Let(v) if matches!(p.def(*v).op, Op::Proceed(_)))).count();
    if found.is_empty() || found.len() != walks {
        return false;
    }
    let buffers = Buffers::add(p);
    let picture = of_the_heap(p, Shape::Texture2D { array: false, samples: false }, Element::Float, 4);
    let (shape, bound) = (Shape::Sampler { compares: false }, Bound::Fixed(REPEATS));
    let sampler = p.resources.iter().position(|r| r.shape == shape && r.bound == bound).unwrap_or_else(|| {
        let class = Class::Sampler;
        p.resources.push(Resource { class, shape, element: Element::None, channels: 0, bound, layout: vec![], register: None, ordered: false });
        p.resources.len() - 1
    });
    let own = Own { buffers, picture, sampler: ResourceId(sampler as u32) };
    for a in found {
        let lines = std::mem::take(&mut p.bodies[a.body.0 as usize]);
        let mut m = Lines { p, lines, place: a.place };
        own.ask(&mut m, &a);
        let lines = m.lines;
        p.bodies[a.body.0 as usize] = lines;
    }
    true
}

impl Own {
    /// Another answer behind the title's, where the picture has holes.
    fn ask(&self, m: &mut Lines, a: &Answer) {
        let at = |fixed| Address::Element { index: a.record, byte: Offset { value: None, fixed } };
        let load = |m: &mut Lines, byte| m.access(a.records, at(byte), What::Load { mask: 1, level: None }, Ty::F32);
        let least = load(m, LEAST);
        let nothing = m.constant(Scalar::F32, 0);
        let holes = m.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[nothing, least]);
        let clear = [(a.material, GLASS), (a.flags, NO_BUFFERS | STRAND)].map(|(word, not)| {
            let bits = m.by(Op::And, word, not);
            m.is(Compare::IntEq, bits, 0)
        });
        let when = clear.into_iter().fold(holes, |all, one| m.make(Op::BoolAnd, Ty::BOOL, &[all, one]));
        let then = m.body(|m| {
            let records = a.records.resource;
            let [indices, vertices] = m.read(records, None, at(INDICES));
            const { assert!(VERTICES == INDICES + 4) };
            let [first] = m.read(records, None, at(FIRST));
            let [picture] = m.read(records, None, at(PICTURE));
            let [indices, vertices, picture] = [indices, vertices, picture].map(|v| m.by(Op::And, v, SLOT));
            let placed: [Value; 4] = m.read(records, None, at(PLACED));
            let placed = placed.map(|v| m.make(Op::Bits, Ty::F32, &[v]));
            let triangle = m.ask(a.query, Which::Candidate, Hit::Primitive);
            let corners = m.corners(self.buffers, a.flags, indices, first, triangle);
            let on = self.coordinates(m, vertices, corners);
            let [u, v] = across(m, a.query, on);
            let [u, v] = [(u, 0), (v, 1)].map(|(x, k)| m.make(Op::MulAdd, Ty::F32, &[placed[k], x, placed[k + 2]]));
            let sampler = Binding { resource: self.sampler, index: None, per_lane: false };
            let how = Sampling { sampler, level: Level::Zero, against: None, offset: [None; 3], least: None };
            let on = Binding { resource: self.picture, index: Some(picture), per_lane: true };
            let alpha = m.access(on, Address::Texel([Some(u), Some(v), None, None]), What::Sample { mask: 8, how }, Ty::F32);
            let there = m.make(Op::Compare(Compare::FloatLe), Ty::BOOL, &[least, alpha]);
            let [yes, no] = [u32::MAX, 0].map(|k| m.k(k));
            let says = m.pick(there, yes, no);
            m.lines.push(Stmt::Set(a.says, says));
        });
        let other = m.body(|_| {});
        m.lines.push(Stmt::If { when, then, other });
    }

    /// The two coordinates of each corner.
    fn coordinates(&self, m: &mut Lines, vertices: Value, corners: [Value; 3]) -> [Value; 6] {
        let of = self.buffers;
        let head = m.k(0);
        let [kept] = m.words(of, vertices, head, COORDINATES);
        let start = m.by(Op::ShiftRight, kept, 7);
        let start = m.by(Op::And, start, 0x01FF_FFFC);
        let apart = m.by(Op::ShiftRight, kept, 3);
        let apart = m.by(Op::And, apart, 60);
        let places = corners.map(|n| {
            let at = m.word(Op::IntMul, n, apart);
            m.word(Op::IntAdd, start, at)
        });
        let kind = m.by(Op::And, kept, 15);
        let floats = m.is(Compare::IntEq, kind, FLOATS);
        m.either(
            floats,
            Ty::F32,
            |m| {
                let all = places.map(|at| m.words::<2>(of, vertices, at, 0));
                std::array::from_fn(|n| m.make(Op::Bits, Ty::F32, &[all[n / 2][n % 2]]))
            },
            |m| {
                let [scale] = m.words(of, vertices, head, SCALE);
                let scale = m.make(Op::Bits, Ty::F32, &[scale]);
                let [step, least] = [1.0 / 32767.0, -1.0f32].map(|x| m.constant(Scalar::F32, x.to_bits()));
                let all = places.map(|at| m.words::<1>(of, vertices, at, 0)[0]);
                std::array::from_fn(|n| {
                    let [bit, count] = [16 * (n as u32 % 2), 16].map(|k| m.k(k));
                    let own = m.make(Op::SignedField, Ty::I32, &[all[n / 2], bit, count]);
                    let own = m.make(Op::SignedToFloat, Ty::F32, &[own]);
                    let own = m.make(Op::FloatMul, Ty::F32, &[own, step]);
                    let own = m.make(Op::FloatMax, Ty::F32, &[own, least]);
                    m.make(Op::FloatMul, Ty::F32, &[own, scale])
                })
            },
        )
    }
}

/// The coordinates where the ray meets the triangle.
fn across(m: &mut Lines, query: Query, on: [Value; 6]) -> [Value; 2] {
    let [second, third] = [0, 1].map(|n| m.ask(query, Which::Candidate, Hit::Barycentric(n)));
    [0, 1].map(|k| {
        let [a, b, c] = [on[k], on[k + 2], on[k + 4]];
        let [ab, ac] = [b, c].map(|v| {
            let minus = m.make(Op::FloatNeg, Ty::F32, &[a]);
            m.make(Op::FloatAdd, Ty::F32, &[v, minus])
        });
        let x = m.make(Op::MulAdd, Ty::F32, &[second, ab, a]);
        m.make(Op::MulAdd, Ty::F32, &[third, ac, x])
    })
}
