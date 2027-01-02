//! Textures and typed buffers, one rule for each kind of access.

use super::ops::Props;
use super::value::component;
use super::{Emit, NOTHING, Parts};
use crate::clean::{
    Access, Address, Binding, Class, Clean, Def, Element, Level, Op, Sampling, Scalar, Shape, Stmt, Ty, Value, What,
    each_line,
};
use crate::write::dxil::format::{Attr, Cast, V};
use crate::write::dxil::{Refused, no_rule};

/// The numbers a texel offset may be in an operation that samples.
const OFFSETS: std::ops::RangeInclusive<i32> = -8..=7;

/// How the components of a resource's texels go over: what a view of it is
/// declared with. The descriptor decides on some cards and the declaration on
/// others, so a view of whole numbers says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::write) enum Texel {
    Float,
    Unsigned,
    Signed,
    /// Whole numbers of 16 bits, each in a word: a load keeps the low half, and a
    /// store has nothing above it. Not shorts: WARP widens one that it stores with
    /// the sign, and the view then keeps 0xFFFF of each with the high bit.
    Halves,
    /// Two words that are one number.
    Long,
}

/// The answer for each resource: what the program says of it, else what its
/// lines use it as. Bits that some lines take for floats stay floats.
///
/// But for a typed buffer of halves: the title keeps the numbers of its networks
/// in one, and its views of it are of whole numbers, `R16_UINT` and
/// `R16G16B16A16_UINT`. The console moves 16 bits and asks for no kind; D3D12
/// leaves a float declared over such a view undefined, and a card that hands out
/// the number in 32 bits makes a denormal of it, and 0 of that.
pub(in crate::write) fn texels(p: &Clean) -> Vec<Texel> {
    #[derive(Clone, Copy, Default)]
    struct Used {
        float: bool,
        half: bool,
        signed: bool,
        unsigned: bool,
        atomic: bool,
    }
    let mut used = vec![Used::default(); p.resources.len()];
    each_line(p, p.main, &mut |s| {
        let (Stmt::Let(v) | Stmt::Do(v)) = s else { return };
        let Op::Access(a) = p.def(v).op else { return };
        let a = p.access(a);
        let (Some(on), Address::Texel(_)) = (a.on, a.at) else { return };
        let used = &mut used[on.resource.0 as usize];
        let scalar = match a.what {
            What::Store { data, .. } => p.ty(data).scalar,
            What::Atomic { data, .. } => {
                used.atomic = true;
                p.ty(data).scalar
            }
            What::Sample { .. } | What::Lod { .. } => Scalar::F32,
            _ => p.ty(v).scalar,
        };
        match scalar {
            Scalar::U32 | Scalar::U16 => used.unsigned = true,
            Scalar::I32 | Scalar::I16 => used.signed = true,
            Scalar::F16 => used.half = true,
            _ => used.float = true,
        }
    });
    let answer = |(r, used): (&crate::clean::Resource, Used)| match r.element {
        Element::Unsigned => Texel::Unsigned,
        Element::Signed => Texel::Signed,
        Element::Long => Texel::Long,
        _ if used.half && !used.float && r.shape == Shape::Texels => Texel::Halves,
        _ if (used.float || used.half) && !used.atomic => Texel::Float,
        _ if used.signed && !used.unsigned => Texel::Signed,
        _ if used.unsigned || used.atomic => Texel::Unsigned,
        _ => Texel::Float,
    };
    p.resources.iter().zip(used).map(answer).collect()
}

/// One function for each type of the components.
macro_rules! typed {
    ($name:literal) => {
        [
            concat!("dx.op.", $name, ".i16"),
            concat!("dx.op.", $name, ".i32"),
            concat!("dx.op.", $name, ".f16"),
            concat!("dx.op.", $name, ".f32"),
        ]
    };
}

type Names = [&'static str; 4];
const LOAD: Names = typed!("textureLoad");
const STORE: Names = typed!("textureStore");
const BUFFER_LOAD: Names = typed!("bufferLoad");
const BUFFER_STORE: Names = typed!("bufferStore");
const SAMPLE: Names = typed!("sample");
const SAMPLE_BIAS: Names = typed!("sampleBias");
const SAMPLE_LEVEL: Names = typed!("sampleLevel");
const SAMPLE_GRAD: Names = typed!("sampleGrad");
const SAMPLE_CMP: Names = typed!("sampleCmp");
const SAMPLE_CMP_ZERO: Names = typed!("sampleCmpLevelZero");
const GATHER: Names = typed!("textureGather");
const GATHER_CMP: Names = typed!("textureGatherCmp");
const ANSWER: Names = [
    "dx.types.ResRet.i16",
    "dx.types.ResRet.i32",
    "dx.types.ResRet.f16",
    "dx.types.ResRet.f32",
];

/// The place of a type in [`Names`].
fn number(of: Scalar) -> usize {
    match of {
        Scalar::U16 | Scalar::I16 => 0,
        Scalar::F16 => 2,
        Scalar::F32 => 3,
        _ => 1,
    }
}

/// Whether a shape is read and written by texels.
pub(in crate::write) fn has_texels(shape: Shape) -> bool {
    !matches!(shape, Shape::Bytes | Shape::Structured { .. } | Shape::Sampler { .. } | Shape::Scene)
}

/// The number of a shape among DXIL's resources.
fn kind(shape: Shape) -> u32 {
    match shape {
        Shape::Texture1D { array: false } => 1,
        Shape::Texture2D { array: false, samples: false } => 2,
        Shape::Texture2D { array: false, samples: true } => 3,
        Shape::Texture3D => 4,
        Shape::Cube { array: false } => 5,
        Shape::Texture1D { array: true } => 6,
        Shape::Texture2D { array: true, samples: false } => 7,
        Shape::Texture2D { array: true, samples: true } => 8,
        Shape::Cube { array: true } => 9,
        Shape::Texels => 10,
        Shape::Bytes => 11,
        Shape::Structured { .. } => 12,
        Shape::Sampler { .. } => 14,
        Shape::Scene => 16,
    }
}

impl Emit<'_> {
    /// The type a line's components go over as: the kind is the view's, the
    /// size the line's own.
    fn passes_as(&self, on: Binding, own: Scalar) -> Scalar {
        match (self.views.texels[on.resource.0 as usize], own.bits() == 16) {
            (Texel::Float, false) => Scalar::F32,
            (Texel::Float, true) => Scalar::F16,
            (Texel::Unsigned | Texel::Long, false) | (Texel::Halves, _) => Scalar::U32,
            (Texel::Unsigned | Texel::Long, true) => Scalar::U16,
            (Texel::Signed, false) => Scalar::I32,
            (Texel::Signed, true) => Scalar::I16,
        }
    }

    /// What the view of a texture or a typed buffer is made for.
    pub(super) fn texel_props(&self, d: &Def, a: &Access, on: Binding) -> Props {
        let r = &self.p.resources[on.resource.0 as usize];
        let own = if let What::Store { data, .. } | What::Atomic { data, .. } = a.what { self.p.ty(data) } else { d.ty };
        // A size has no type: that of the other lines.
        let own = if matches!(a.what, What::Size { .. } | What::Lod { .. }) { Scalar::F32 } else { own.scalar };
        let long = r.element == Element::Long;
        let component = match self.passes_as(on, own) {
            _ if long => 7,
            Scalar::I16 => 2,
            Scalar::U16 => 3,
            Scalar::I32 => 4,
            Scalar::U32 => 5,
            Scalar::F16 => 8,
            _ => 9,
        };
        let written = (r.class == Class::Write).then(|| self.written(on.resource));
        Props::texels(kind(r.shape), written, component, if long { 1 } else { r.channels.clamp(1, 4) })
    }

    /// Two undefined words are what an operation gets for what it has no use
    /// for.
    fn nothing(&mut self) -> [V; 2] {
        [self.o.m.undef(self.o.t.i32), self.o.m.undef(self.o.t.f32)]
    }

    /// `v` with the bits of `from` as a `to`: of the same size, or the low half of
    /// a word.
    fn same_bits(&mut self, v: V, from: Scalar, to: Scalar) -> V {
        if from.bits() != to.bits() {
            let short = component(self.o.m, Scalar::U16);
            if from.bits() == 16 {
                let v = self.same_bits(v, from, Scalar::U16);
                return self.o.m.cast(Cast::ZExt, v, self.o.t.i32);
            }
            let v = self.o.m.cast(Cast::Trunc, v, short);
            return self.same_bits(v, Scalar::U16, to);
        }
        if from.is_float() == to.is_float() {
            return v;
        }
        let to = component(self.o.m, to);
        self.o.m.cast(Cast::Bitcast, v, to)
    }

    /// The fields of an answer, as the line wants them.
    fn answer(&mut self, answer: V, fields: impl Iterator<Item = u32>, from: Scalar, to: Scalar) -> Parts {
        let mut parts = [NOTHING; 4];
        for (part, n) in parts.iter_mut().zip(fields) {
            let one = self.o.m.extract(answer, n);
            *part = self.same_bits(one, from, to);
        }
        parts
    }

    /// An operation that answers with four components and a status.
    fn four(&mut self, names: &Names, of: Scalar, code: u32, args: &[V]) -> V {
        let one = component(self.o.m, of);
        let answer = self.o.m.named_struct(ANSWER[number(of)], vec![one, one, one, one, self.o.t.i32]);
        self.o.op(names[number(of)], answer, Attr::ReadOnly, code, args)
    }

    pub(super) fn texel_access(&mut self, d: &Def, a: &Access, on: Binding) -> Result<Parts, Refused> {
        let r = &self.p.resources[on.resource.0 as usize];
        let (shape, written) = (r.shape, r.class == Class::Write);
        if let What::Size { level, mask } = a.what {
            return self.size(d, a, on, level, mask);
        }
        let Address::Texel(at) = a.at else { return no_rule("a texture without coordinates", d.place) };
        let ty = if let What::Store { data, .. } | What::Atomic { data, .. } = a.what { self.p.ty(data) } else { d.ty };
        if ty.scalar == Scalar::Bool {
            return no_rule("a condition in a texture", d.place);
        }
        let of = self.passes_as(on, ty.scalar);
        if a.sampling().is_some() && (written || shape == Shape::Texels) {
            return no_rule("a sample of what is no texture to read", d.place);
        }
        match a.what {
            What::Load { mask, level } => self.texel_load(d, a, on, at, of, mask, level),
            What::Store { mask, data } if written => self.texel_store(d, a, on, at, of, mask, data, ty),
            What::Atomic { op, data, against } if written && ty.scalar.bits() == 32 => {
                let samples = matches!(shape, Shape::Texture2D { samples: true, .. });
                if of.is_float() || samples || matches!(shape, Shape::Cube { .. }) {
                    return no_rule(format!("an atomic on {shape:?} of {of:?}"), d.place);
                }
                let view = self.view(on, d, a)?;
                let at = self.texel(at);
                let word = |s: &mut Self, v: Value, k: usize| {
                    let from = s.p.ty(v).scalar;
                    let v = s.part(v, k);
                    s.same_bits(v, from, of)
                };
                if r.element == Element::Long {
                    self.views.long_atomics = true;
                    let [data, against] = [Some(data), against].map(|v| v.map(|v| [0, 1].map(|k| word(self, v, k))));
                    let old = self.o.view_atomic_long(view.handle, at, op, data.expect("an operand"), against);
                    let [low, high] = old.map(|v| self.same_bits(v, of, d.ty.scalar));
                    return Ok([low, high, NOTHING, NOTHING]);
                }
                let data = word(self, data, 0);
                let against = against.map(|v| word(self, v, 0));
                let old = self.o.view_atomic(view.handle, at, op, data, against);
                Ok([self.same_bits(old, of, d.ty.scalar), NOTHING, NOTHING, NOTHING])
            }
            What::Sample { mask, how } => self.sample(d, a, on, at, of, mask, &how),
            What::Gather { channel, how } => self.gather(d, a, on, at, of, channel, &how),
            What::Lod { how } => self.lod(d, a, on, at, &how),
            _ => no_rule(format!("a texture access {:?}", a.what), d.place),
        }
    }

    /// Whole coordinates, undefined past the last.
    fn texel(&mut self, at: [Option<Value>; 4]) -> [V; 3] {
        let [none, _] = self.nothing();
        std::array::from_fn(|k| at[k].map_or(none, |v| self.part(v, 0)))
    }

    #[expect(clippy::too_many_arguments, reason = "the parts of one access")]
    fn texel_load(
        &mut self,
        d: &Def,
        a: &Access,
        on: Binding,
        mut at: [Option<Value>; 4],
        of: Scalar,
        mask: u8,
        level: Option<Value>,
    ) -> Result<Parts, Refused> {
        let r = &self.p.resources[on.resource.0 as usize];
        let (shape, written, channels) = (r.shape, r.class == Class::Write, r.channels);
        if matches!(shape, Shape::Cube { .. }) {
            return no_rule("a cube read texel by texel", d.place);
        }
        let samples = matches!(shape, Shape::Texture2D { samples: true, .. });
        let levels = !(written || samples || shape == Shape::Texels);
        if level.is_some() && !levels {
            return no_rule("a level of what has none", d.place);
        }
        let view = self.view(on, d, a)?;
        if written && channels > 1 {
            self.views.typed_loads = true;
        }
        let [none, _] = self.nothing();
        let answer = if shape == Shape::Texels {
            let [index, ..] = self.texel(at);
            self.four(&BUFFER_LOAD, of, 68, &[view.handle, index, none])
        } else {
            let which = match if samples { at[shape.coordinates() - 1].take() } else { level } {
                Some(v) => self.part(v, 0),
                None if levels => self.o.m.i32(0),
                None => none,
            };
            let [x, y, z] = self.texel(at);
            self.four(&LOAD, of, 66, &[view.handle, which, x, y, z, none, none, none])
        };
        Ok(self.answer(answer, picked(mask), of, d.ty.scalar))
    }

    #[expect(clippy::too_many_arguments, reason = "the parts of one access")]
    fn texel_store(
        &mut self,
        d: &Def,
        a: &Access,
        on: Binding,
        at: [Option<Value>; 4],
        of: Scalar,
        mask: u8,
        data: Value,
        ty: Ty,
    ) -> Result<Parts, Refused> {
        let r = &self.p.resources[on.resource.0 as usize];
        let shape = r.shape;
        if matches!(shape, Shape::Cube { .. } | Shape::Texture2D { samples: true, .. }) {
            return no_rule(format!("a store to {shape:?}"), d.place);
        }
        if u32::from(mask) != (1 << ty.width) - 1 || r.channels != ty.width {
            return no_rule("a store of some components of a texel", d.place);
        }
        let view = self.view(on, d, a)?;
        let [none, _] = self.nothing();
        let mut parts = [NOTHING; 4];
        for (n, part) in parts.iter_mut().enumerate() {
            // DXIL writes four; the texel has no more than the author names.
            let one = self.part(data, if n < usize::from(ty.width) { n } else { 0 });
            *part = self.same_bits(one, ty.scalar, of);
        }
        let [p0, p1, p2, p3] = parts;
        let all = self.o.m.i8(0xF);
        let at = self.texel(at);
        let void = self.o.t.void;
        if shape == Shape::Texels {
            let args = [view.handle, at[0], none, p0, p1, p2, p3, all];
            self.o.op(BUFFER_STORE[number(of)], void, Attr::NoUnwind, 69, &args);
        } else {
            let args = [view.handle, at[0], at[1], at[2], p0, p1, p2, p3, all];
            self.o.op(STORE[number(of)], void, Attr::NoUnwind, 67, &args);
        }
        Ok([NOTHING; 4])
    }

    /// Handle, sampler and the four coordinates of an operation that samples.
    fn sampled(&mut self, d: &Def, a: &Access, on: Binding, at: [Option<Value>; 4], how: &Sampling) -> Result<[V; 6], Refused> {
        let view = self.view(on, d, a)?;
        let sampler = self.sampler(how.sampler, how.against.is_some(), d.place)?;
        let [_, none] = self.nothing();
        let [x, y, z, w] = at.map(|v| v.map_or(none, |v| self.part(v, 0)));
        Ok([view.handle, sampler, x, y, z, w])
    }

    /// The offsets of `shape`: 0 where the line has none, undefined past the
    /// axes and for a cube. `fixed`: DXIL wants small constants.
    fn offsets(&mut self, d: &Def, shape: Shape, how: &Sampling, fixed: bool) -> Result<[V; 3], Refused> {
        let [none, _] = self.nothing();
        let cube = matches!(shape, Shape::Cube { .. });
        let some = how.offset.iter().any(|v| v.is_some_and(|v| self.p.constant(v) != Some(0)));
        if cube {
            return if some { no_rule("an offset on a cube", d.place) } else { Ok([none; 3]) };
        }
        let mut out = [none; 3];
        for (to, v) in out.iter_mut().zip(how.offset).take(shape.axes()) {
            let known = v.map_or(Some(0), |v| self.p.constant(v).map(|n| n as i32));
            *to = match (known, v) {
                (Some(n), _) if !fixed || OFFSETS.contains(&n) => self.o.m.i32(n as u32),
                (None, Some(v)) if !fixed => self.part(v, 0),
                _ => return no_rule("an offset that is no small constant, at a level the program does not name", d.place),
            };
        }
        Ok(out)
    }

    #[expect(clippy::too_many_arguments, reason = "the parts of one access")]
    fn sample(
        &mut self,
        d: &Def,
        a: &Access,
        on: Binding,
        at: [Option<Value>; 4],
        of: Scalar,
        mask: u8,
        how: &Sampling,
    ) -> Result<Parts, Refused> {
        let shape = self.p.resources[on.resource.0 as usize].shape;
        if matches!(shape, Shape::Texture2D { samples: true, .. }) {
            return no_rule("a filter over a texture with samples", d.place);
        }
        if !of.is_float() {
            return no_rule("a filter over whole numbers", d.place);
        }
        if how.least.is_some() && matches!(how.level, Level::Zero | Level::Exact(_)) {
            return no_rule("a finest level beside a level the program names", d.place);
        }
        if matches!(how.level, Level::Implicit | Level::Bias(_)) && !self.has_quads() {
            return no_rule("a level from the quad in a program without quads", d.place);
        }
        let first = self.sampled(d, a, on, at, how)?;
        let offsets = self.offsets(d, shape, how, true)?;
        let [_, none] = self.nothing();
        let least = how.least.map_or(none, |v| self.part(v, 0));
        let mut args = Vec::with_capacity(16);
        args.extend(first);
        args.extend(offsets);
        let (names, code) = match (how.against, how.level) {
            (Some(against), level) => {
                args.push(self.part(against, 0));
                match level {
                    Level::Implicit => {
                        args.push(least);
                        (&SAMPLE_CMP, 64)
                    }
                    Level::Zero => (&SAMPLE_CMP_ZERO, 65),
                    _ => return no_rule("a comparison at a level of its own", d.place),
                }
            }
            (None, Level::Implicit) => {
                args.push(least);
                (&SAMPLE, 60)
            }
            (None, Level::Bias(bias)) => {
                args.extend([self.part(bias, 0), least]);
                (&SAMPLE_BIAS, 61)
            }
            (None, Level::Zero) => {
                args.push(self.o.m.float_const(self.o.t.f32, 0));
                (&SAMPLE_LEVEL, 62)
            }
            (None, Level::Exact(level)) => {
                args.push(self.part(level, 0));
                (&SAMPLE_LEVEL, 62)
            }
            (None, Level::Slopes(all)) => {
                for half in all.chunks(shape.axes()).take(2) {
                    for k in 0..3 {
                        args.push(half.get(k).copied().flatten().map_or(none, |v| self.part(v, 0)));
                    }
                }
                args.push(least);
                (&SAMPLE_GRAD, 63)
            }
        };
        let answer = self.four(names, of, code, &args);
        // A comparison has one answer.
        let mask = if how.against.is_some() { 1 } else { mask };
        Ok(self.answer(answer, picked(mask), of, d.ty.scalar))
    }

    #[expect(clippy::too_many_arguments, reason = "the parts of one access")]
    fn gather(
        &mut self,
        d: &Def,
        a: &Access,
        on: Binding,
        at: [Option<Value>; 4],
        of: Scalar,
        channel: u8,
        how: &Sampling,
    ) -> Result<Parts, Refused> {
        let shape = self.p.resources[on.resource.0 as usize].shape;
        if !matches!(shape, Shape::Texture2D { samples: false, .. } | Shape::Cube { .. }) {
            return no_rule(format!("a gather from {shape:?}"), d.place);
        }
        if how.level != Level::Zero || how.least.is_some() {
            return no_rule("a gather at a level of its own, and a sampler without a black border", d.place);
        }
        let first = self.sampled(d, a, on, at, how)?;
        let [x, y, _] = self.offsets(d, shape, how, false)?;
        let channel = self.o.m.i32(channel.into());
        let mut args = Vec::with_capacity(10);
        args.extend(first);
        args.extend([x, y, channel]);
        let (names, code) = match how.against {
            Some(against) => {
                args.push(self.part(against, 0));
                (&GATHER_CMP, 74)
            }
            None => (&GATHER, 73),
        };
        let answer = self.four(names, of, code, &args);
        Ok(self.answer(answer, 0..4, of, d.ty.scalar))
    }

    fn lod(&mut self, d: &Def, a: &Access, on: Binding, at: [Option<Value>; 4], how: &Sampling) -> Result<Parts, Refused> {
        if !self.has_quads() {
            return no_rule("the lod of a sample in a program without quads", d.place);
        }
        let shape = self.p.resources[on.resource.0 as usize].shape;
        let [_, none] = self.nothing();
        let [view, sampler, x, y, z, _] = self.sampled(d, a, on, at, how)?;
        let mut args = [view, sampler, x, y, z, none];
        // The slice has no part in it.
        args[2 + shape.axes()..5].fill(none);
        let mut parts = [NOTHING; 4];
        for (part, clamped) in parts.iter_mut().zip([true, false]).take(d.ty.width.into()) {
            args[5] = self.o.m.bool(clamped);
            *part = self.o.op("dx.op.calculateLOD.f32", self.o.t.f32, Attr::ReadOnly, 81, &args);
        }
        Ok(parts)
    }

    fn size(&mut self, d: &Def, a: &Access, on: Binding, level: Option<Value>, mask: u8) -> Result<Parts, Refused> {
        let r = &self.p.resources[on.resource.0 as usize];
        let (shape, written) = (r.shape, r.class == Class::Write);
        let samples = matches!(shape, Shape::Texture2D { samples: true, .. });
        let levels = !(written || samples || shape == Shape::Texels);
        let view = self.view(on, d, a)?;
        let [none, _] = self.nothing();
        let level = match level {
            _ if !levels => none,
            Some(v) => self.part(v, 0),
            None => self.o.m.i32(0),
        };
        let answer = self.o.dimensions(view.handle, level);
        let mut parts = [NOTHING; 4];
        for (part, k) in parts.iter_mut().zip(picked(mask)) {
            let array = shape.coordinates() - usize::from(samples) > shape.axes();
            let field = match (shape, k) {
                // The slices of a one-dimensional array are behind its width,
                // and a cube of any size has two axes.
                (Shape::Texture1D { array: true }, 1 | 2) => Some(1),
                (Shape::Cube { .. }, 0 | 1) => Some(k),
                (_, 2) if array => Some(2),
                (Shape::Cube { .. }, 2) => None,
                (_, 3) => (levels || samples).then_some(3),
                _ => (k < shape.axes() as u32).then_some(k),
            };
            // What a resource has not, it has once.
            *part = match field {
                Some(n) => self.o.m.extract(answer, n),
                None => self.o.m.i32(1),
            };
        }
        Ok(parts)
    }
}

/// The components a mask picks, in order.
fn picked(mask: u8) -> impl Iterator<Item = u32> {
    (0..4).filter(move |k| mask >> k & 1 == 1)
}
