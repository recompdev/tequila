//! Point samples whose place lies on the edge between two texels.
//!
//! The console's sampler rounds a place to 1/256 of a texel before it takes the
//! texel, if it is one that says so ([`Sampler::rounds`]). D3D12 has had both rules,
//! and a device may say that it cuts the place; NVIDIA's do whatever they say. For a
//! place in a texel both give that texel. A place that counts whole texels,
//! `n * (1 / w)`, is a digit below the edge for most `n` unless `w` is a power of
//! two, and there the card gives texel `n - 1`: a pyramid of depths made that way
//! is one texel off, and its tiles are lit where they are in shadow.
//!
//! Such a place goes half of the console's step further, 1/512 of a texel of the
//! level the sample reads.
//!
//! [`Sampler::rounds`]: crate::clean::Sampler::rounds

use super::super::super::Options;
use crate::clean::{
    Access, AccessId, Address, Binding, Bound, Clean, Def, Filter, Level, Op, Sampler, Sampling, Scalar, Shape, Stmt, Ty, Value, What,
};
use crate::edit::{Edit, each_line};

const HALF_A_STEP: f32 = 1.0 / 512.0;

/// The levels of a texture and the texels on each axis of one, as floats.
struct Size {
    on: Binding,
    level: Option<Value>,
    by: Vec<Value>,
}

pub(in super::super) fn run(p: &mut Clean, options: &Options) -> bool {
    if !options.faults.points_cut {
        return false;
    }
    let mut body = usize::MAX;
    let mut sizes: Vec<Size> = Vec::new();
    each_line(p, |e, line| {
        if e.body != body {
            body = e.body;
            sizes.clear();
        }
        let &mut Stmt::Let(v) = line else { return false };
        let Some((id, how, sampler)) = asked(e.p, v) else { return false };
        let a = *e.p.access(id);
        let (Some(on), Address::Texel(mut at)) = (a.on, a.at) else { return false };
        let axes = e.p.resources[on.resource.0 as usize].shape.axes();
        if !at[..axes].iter().flatten().any(|&x| counts_texels(e.p, x)) {
            return false;
        }
        let level = if let Level::Exact(level) = how.level { Some(level) } else { None };
        let known = sizes.iter().position(|s| s.on == on && s.level == level);
        let known = known.unwrap_or_else(|| {
            let by = steps(e, v, &a, level, &sampler, axes);
            sizes.push(Size { on, level, by });
            sizes.len() - 1
        });
        for (x, &by) in at.iter_mut().zip(&sizes[known].by) {
            *x = x.map(|x| e.make(Op::FloatAdd, Ty::F32, &[x, by], v));
        }
        e.p.accesses[id.0 as usize].at = Address::Texel(at);
        true
    })
}

/// A sample of one level through a point sampler of the program's own that
/// rounds.
fn asked(p: &Clean, v: Value) -> Option<(AccessId, Sampling, Sampler)> {
    let Op::Access(id) = p.def(v).op else { return None };
    let a = p.access(id);
    let What::Sample { how, .. } = a.what else { return None };
    let shape = p.resources[a.on?.resource.0 as usize].shape;
    let flat = matches!(shape, Shape::Texture1D { .. } | Shape::Texture2D { samples: false, .. } | Shape::Texture3D);
    let Bound::Fixed(s) = p.resources[how.sampler.resource.0 as usize].bound else { return None };
    let point = [s.min, s.mag, s.mip] == [Filter::Point; 3];
    (flat && point && s.rounds && matches!(how.level, Level::Exact(_) | Level::Zero)).then_some((id, how, s))
}

/// Whether `v` is a whole number times something, or by something: the place of
/// an edge, where that is the size of a texel.
fn counts_texels(p: &Clean, v: Value) -> bool {
    let d = p.def(v);
    match d.op {
        Op::FloatMul | Op::FloatMulZero => is_whole(p, d.args[0], 8) || is_whole(p, d.args[1], 8),
        Op::Part(_) => counts_texels(p, d.args[0]),
        Op::Vector => d.args.iter().filter(|&&a| a != Value::NONE).any(|&a| counts_texels(p, a)),
        _ => false,
    }
}

fn is_whole(p: &Clean, v: Value, deep: u32) -> bool {
    let d = p.def(v);
    let all = |n: usize| deep > 0 && d.args[..n].iter().all(|&a| is_whole(p, a, deep - 1));
    match d.op {
        Op::UnsignedToFloat | Op::SignedToFloat | Op::ByteToFloat(_) | Op::Floor | Op::Ceil | Op::Truncate | Op::RoundEven => true,
        Op::Constant(bits) => d.ty.scalar == Scalar::F32 && f32::from_bits(bits).fract() == 0.0,
        Op::FloatAdd | Op::FloatMul => all(2),
        Op::Fused | Op::MulAdd => all(3),
        Op::FloatNeg | Op::Part(_) => all(1),
        Op::Vector => all(usize::from(d.ty.width)),
        _ => false,
    }
}

/// Half a step on each axis, in front of line `v`.
fn steps(e: &mut Edit, v: Value, a: &Access, level: Option<Value>, s: &Sampler, axes: usize) -> Vec<Value> {
    let size = |e: &mut Edit, level, mask: u8| {
        e.p.accesses.push(Access { at: Address::Whole, what: What::Size { level, mask }, field: None, ..*a });
        let op = Op::Access(AccessId(e.p.accesses.len() as u32 - 1));
        let ty = Ty::of(Scalar::U32, mask.count_ones() as u8);
        let place = e.p.def(v).place;
        e.effect(Def { op, ty, args: [Value::NONE; 4], uniform: false, precise: false, place })
    };
    let one = e.constant(Scalar::U32, 1);
    // The level the sampler takes: moved, in its range, the nearest there is.
    let level = level.map(|level| {
        let [bias, least, most] =
            [f32::from(s.lod_bias), s.least_lod.into(), s.most_lod.into()].map(|x| e.constant(Scalar::F32, (x / 256.0).to_bits()));
        let mut lod = level;
        for (op, by) in [(Op::FloatAdd, bias), (Op::FloatMax, least), (Op::FloatMin, most)] {
            lod = e.make(op, Ty::F32, &[lod, by], v);
        }
        let lod = e.make(Op::RoundEven, Ty::F32, &[lod], v);
        let lod = e.make(Op::FloatToUnsigned, Ty::U32, &[lod], v);
        let levels = size(e, None, 8);
        let last = e.make(Op::IntSub, Ty::U32, &[levels, one], v);
        e.make(Op::UnsignedMin, Ty::U32, &[lod, last], v)
    });
    let texels = size(e, level, (1 << axes) - 1);
    let half = e.constant(Scalar::F32, HALF_A_STEP.to_bits());
    let of = |e: &mut Edit, k: usize| {
        let n = if axes == 1 { texels } else { e.make(Op::Part(k as u8), Ty::U32, &[texels], v) };
        let n = e.make(Op::UnsignedToFloat, Ty::F32, &[n], v);
        let by = e.make(Op::Reciprocal, Ty::F32, &[n], v);
        e.make(Op::FloatMul, Ty::F32, &[half, by], v)
    };
    (0..axes).map(|k| of(e, k)).collect()
}

#[cfg(test)]
#[path = "points_tests.rs"]
mod tests;
