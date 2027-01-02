// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! Rain drops on a surface can stand still for a frame.
//!
//! The program keeps the drops of the rain in four textures of 8 bits. In every
//! frame it fades each of them: what is there times a constant, and a step of the
//! texture less at the least. So at 120 frames a second drops go four times as
//! fast as at 30, and no constant holds them: the least step is written here.
//!
//! Now a constant of 1 takes no step. The hook of `fix_drop_fade` gives 1 in the
//! frames in which no thirtieth of a second ends; with the title's constants, all
//! below 1, every value is the one of before.

use tequila_ssa_decompiler::clean::{Clean, Compare, Op, Scalar, Stmt, Ty, Value};
use tequila_ssa_decompiler::edit;

/// One step of 8 bits less.
const STEP: f32 = -1.0 / 255.0;
/// The fades of the program: one for each of the four textures.
const FADES: usize = 4;

/// A fade of a texel.
struct Fade {
    /// The line with what is there one step less.
    less: Value,
    there: Value,
    /// The constant.
    by: Value,
}

/// The other operand, where one of the two of `v` is `known`.
fn beside(p: &Clean, v: Value, known: impl Fn(Value) -> bool) -> Option<Value> {
    let [a, b] = [p.def(v).args[0], p.def(v).args[1]];
    if known(a) { Some(b) } else { known(b).then_some(a) }
}

/// The fade whose end `line` is: the smaller of `there * by` and `there - 1/255`.
fn fade(p: &Clean, line: Value) -> Option<Fade> {
    if p.def(line).op != Op::FloatMin {
        return None;
    }
    let of = |times: Value, less: Value| {
        if p.def(less).op != Op::FloatAdd || !matches!(p.def(times).op, Op::FloatMul | Op::FloatMulZero) {
            return None;
        }
        let there = beside(p, less, |v| p.constant(v) == Some(STEP.to_bits()))?;
        Some(Fade { less, there, by: beside(p, times, |v| v == there)? })
    };
    let [a, b] = [p.def(line).args[0], p.def(line).args[1]];
    of(a, b).or_else(|| of(b, a))
}

pub(super) fn repair(p: &mut Clean) -> bool {
    let lines = p.bodies.iter().flatten().filter_map(|s| if let Stmt::Let(v) = *s { Some(v) } else { None });
    let fades: Vec<_> = lines.filter_map(|v| fade(p, v)).collect();
    if fades.len() != FADES {
        return false;
    }
    edit::each_line(p, |e, line| {
        let Stmt::Let(v) = *line else { return false };
        let Some(f) = fades.iter().find(|f| f.less == v) else { return false };
        let [one, none, step] = [1.0, 0.0, STEP].map(|x: f32| e.constant(Scalar::F32, x.to_bits()));
        let holds = e.make(Op::Compare(Compare::FloatLe), Ty::BOOL, &[one, f.by], v);
        let step = e.make(Op::Select, Ty::F32, &[holds, none, step], v);
        e.p.values[v.0 as usize] = e.def(Op::FloatAdd, Ty::F32, &[f.there, step], v);
        true
    })
}
