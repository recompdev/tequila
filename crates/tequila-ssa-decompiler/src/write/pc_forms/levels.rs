//! The level a sample takes from its quad, where a PC has no quad to take it
//! from: in a compute program, whose console quad is four lanes that follow
//! each other and D3D12's is 2x2 threads; and in a branch that some pixels do
//! not enter, where the neighbours' coordinates are gone. The differences are
//! made where the coordinate is, and the sample gets them as slopes.

use super::held::{Ask, ask_early};
use crate::clean::{AccessId, Address, Clean, Level, Op, Scalar, Stage, Stmt, Ty, Value, What, each_line as each};
use crate::edit::{Edit, each_line};
use crate::together::together;
use std::collections::BTreeMap;

/// The differences in x and in y of the coordinates that have some.
type Slopes = BTreeMap<Value, [Value; 2]>;

pub(super) fn run(p: &mut Clean) -> bool {
    let mut samples = Vec::new();
    each(p, p.main, &mut |s| {
        let (Stmt::Let(v) | Stmt::Do(v)) = s else { return };
        let Op::Access(a) = p.def(v).op else { return };
        if let What::Sample { how, .. } = p.access(a).what
            && matches!(how.level, Level::Implicit | Level::Bias(_))
        {
            samples.push((v, a));
        }
    });
    let pixels = matches!(p.stage, Stage::Pixel { .. });
    if pixels && !samples.is_empty() {
        let whole = together(p);
        samples.retain(|(v, _)| !whole[v.0 as usize]);
    }
    if samples.is_empty() {
        return false;
    }
    // Other stages have no quad: level 0.
    let quads = pixels || matches!(p.stage, Stage::Compute { .. });
    let slopes = if quads { slopes(p, &samples) } else { Slopes::new() };
    if pixels {
        // A coordinate made in the branch is as good in the sample itself.
        let whole = together(p);
        let early = |at: &Value| slopes.get(at).is_none_or(|s| whole[s[0].0 as usize]);
        samples.retain(|&(_, id)| axes(p, id).iter().all(early));
    }
    each_line(p, |e, line| {
        let (Stmt::Let(v) | Stmt::Do(v)) = *line else { return false };
        let Some(&(_, id)) = samples.iter().find(|s| s.0 == v) else { return false };
        sloped(e, v, id, &slopes);
        true
    })
}

/// The coordinates a sample differs in over the quad.
fn axes(p: &Clean, id: AccessId) -> Vec<Value> {
    let a = p.access(id);
    let (Some(on), Address::Texel(at)) = (a.on, a.at) else { return Vec::new() };
    let axes = p.resources[on.resource.0 as usize].shape.axes();
    at.into_iter().flatten().take(axes).collect()
}

/// Gives the sample of line `v` the differences of its coordinates, times
/// `2^bias`.
fn sloped(e: &mut Edit, v: Value, id: AccessId, slopes: &Slopes) {
    let mut a = *e.p.access(id);
    let axes = axes(e.p, id);
    let What::Sample { how, .. } = &mut a.what else { return };
    let bias = if let Level::Bias(bias) = how.level { Some(bias) } else { None };
    how.level = if axes.iter().all(|at| !slopes.contains_key(at)) {
        // One place for the whole wave.
        Level::Zero
    } else {
        let scale = bias.map(|bias| match e.p.constant(bias) {
            Some(bits) => e.constant(Scalar::F32, f32::from_bits(bits).exp2().to_bits()),
            None => e.make(Op::Exp2, Ty::F32, &[bias], v),
        });
        let mut all = [None; 6];
        for (n, slope) in all.iter_mut().enumerate().take(2 * axes.len()) {
            let one = match slopes.get(&axes[n % axes.len()]) {
                Some(both) => both[n / axes.len()],
                None => {
                    *slope = Some(e.constant(Scalar::F32, 0));
                    continue;
                }
            };
            *slope = Some(match scale {
                Some(scale) => e.make(Op::FloatMul, Ty::F32, &[one, scale], v),
                None => one,
            });
        }
        Level::Slopes(all)
    };
    e.p.accesses.push(a);
    e.p.values[v.0 as usize].op = Op::Access(AccessId(e.p.accesses.len() as u32 - 1));
}

/// Makes the differences of every coordinate that differs between lanes.
fn slopes(p: &mut Clean, samples: &[(Value, AccessId)]) -> Slopes {
    let mut places: Vec<Value> = samples.iter().flat_map(|&(_, id)| axes(p, id)).collect();
    places.retain(|&at| !p.def(at).uniform && p.constant(at).is_none());
    places.sort_unstable();
    places.dedup();
    let ask = |of, op| {
        let for_ = samples.iter().filter(|s| axes(p, s.1).contains(&of)).map(|s| s.0).collect();
        Ask { of, op, ty: Ty::F32, for_ }
    };
    let asks: Vec<_> = places.iter().flat_map(|&at| [Op::CoarseDx, Op::CoarseDy].map(|op| ask(at, op))).collect();
    let made = ask_early(p, &asks);
    places.into_iter().zip(made.chunks_exact(2)).map(|(at, both)| (at, [both[0], both[1]])).collect()
}

#[cfg(test)]
#[path = "levels_tests.rs"]
mod tests;
