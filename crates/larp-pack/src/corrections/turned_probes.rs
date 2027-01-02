// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! A direction that all four light probes around it look past is not black.
//!
//! The program lights a pixel's probe, direction by direction, from the four
//! probes of the picture around it. The weight of each is made of two: how near
//! its depth is, 0.0001 at the least, and how well what it saw lies in the
//! direction asked for, which is 0 from about 18 degrees on. With all four at 0
//! nothing is added up, and nothing is what is written, unless the lights of the
//! frame before, looked for in a second search, have something.
//!
//! Now the second weight has a least value as well. It is far below any other:
//! a weight above 0 is 0.000001 or more, as a number near 1 has steps of
//! 0.00000006, and the two weights together stay above a hundred-billionth. So
//! where one probe looks the right way the others add less than the last bit,
//! also with lights a million times as bright. Where none does it goes out of
//! the sum again, and the depths and distances alone share the light.
//!
//! 0.0001, the least of the depths, is not taken: a probe that looks away at the
//! right depth would weigh as much as one that looks here at a wrong one.

use tequila_ssa_decompiler::clean::{Clean, Op, Scalar, Stmt, Ty, Value};
use tequila_ssa_decompiler::edit;

/// The cosine from which a probe has a weight, and what brings it to 1 at 1.
const FROM: f32 = 0.95;
const RISE: f32 = 19.999_996;
/// The least weight. A ten-thousandth of it, and one over that, are plain numbers.
const LEAST: f32 = 1e-25;

/// The other operand of `v`, where one is the constant `k`.
fn beside(p: &Clean, v: Value, k: f32) -> Option<Value> {
    let [a, b] = [p.def(v).args[0], p.def(v).args[1]];
    let known = |v| p.constant(v) == Some(k.to_bits());
    if known(a) { Some(b) } else { known(b).then_some(a) }
}

/// Whether `v` is the weight of a direction.
fn weight(p: &Clean, v: Value) -> bool {
    let of = |v: Value, ops: &[Op], k| ops.contains(&p.def(v).op).then(|| beside(p, v, k)).flatten();
    p.def(v).op == Op::Saturate
        && of(p.def(v).args[0], &[Op::FloatMul, Op::FloatMulZero], RISE).is_some_and(|v| of(v, &[Op::FloatAdd], -FROM).is_some())
}

pub(super) fn repair(p: &mut Clean) -> bool {
    let lines = p.bodies.iter().flatten().filter_map(|s| if let Stmt::Let(v) = *s { Some(v) } else { None });
    let weights: Vec<_> = lines.filter(|&v| weight(p, v)).collect();
    let [weight] = weights[..] else { return false };
    // Once is enough.
    let held = |v: Value| p.def(v).op == Op::FloatMax && beside(p, v, LEAST) == Some(weight);
    if p.bodies.iter().flatten().any(|s| matches!(*s, Stmt::Let(v) if held(v))) {
        return false;
    }
    edit::each_line(p, |e, line| {
        let Stmt::Let(v) = *line else { return false };
        if v != weight {
            return false;
        }
        let least = e.constant(Scalar::F32, LEAST.to_bits());
        let rise = e.p.def(v).args[0];
        let title = e.make(Op::Saturate, Ty::F32, &[rise], v);
        e.p.values[v.0 as usize] = e.def(Op::FloatMax, Ty::F32, &[title, least], v);
        true
    })
}
