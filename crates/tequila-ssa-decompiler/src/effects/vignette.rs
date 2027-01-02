//! The composite's darker corners: the colour is drawn towards the vignette's
//! by a weight of the constant buffer, times what a curve gives for the place.
//! The program goes past all of it where the weight is 0: that way is taken.

use super::{always, ifs};
use crate::clean::{Body, Clean, Compare, Op, ResourceId, Stmt, Value, each_line};
use crate::constants::word;

/// The vignette's words in the composites' constant buffer: its colour, and
/// behind it the weight.
const COLOUR: [u32; 3] = [136, 137, 138];
const WEIGHT: u32 = 139;

/// The buffer whose weight `when` compares with 0, and whether it holds where
/// the weight is not 0.
fn asks(p: &Clean, when: Value) -> Option<(ResourceId, bool)> {
    let d = p.def(when);
    let not_zero = match d.op {
        Op::BoolNot => return asks(p, d.args[0]).map(|(on, holds)| (on, !holds)),
        Op::Compare(Compare::IntNe) => true,
        Op::Compare(Compare::IntEq) => false,
        _ => return None,
    };
    let [a, b] = [d.args[0], d.args[1]];
    let weight = if p.constant(b) == Some(0) { a } else { (p.constant(a) == Some(0)).then_some(b)? };
    word(p, weight).filter(|w| w.1 == WEIGHT).map(|w| (w.0, not_zero))
}

/// Whether the lines of `arm` blend towards the colour by the weight.
fn draws(p: &Clean, arm: Body, on: ResourceId) -> bool {
    let (mut weighs, mut colours) = (false, [false; 3]);
    each_line(p, arm, &mut |s| {
        let (Stmt::Let(v) | Stmt::Set(_, v)) = s else { return };
        let d = p.def(v);
        weighs |= matches!(d.op, Op::FloatMul | Op::FloatMulZero)
            && d.args[..2].iter().any(|&a| word(p, a) == Some((on, WEIGHT)));
        p.each_arg(v, |a| {
            for (has, n) in colours.iter_mut().zip(COLOUR) {
                *has |= word(p, a) == Some((on, n));
            }
        });
    });
    weighs && colours == [true; 3]
}

pub(super) fn leave_out(p: &mut Clean) -> bool {
    let found = ifs(p).filter_map(|(body, line, [then, other], when)| {
        let (on, not_zero) = asks(p, when)?;
        let (arm, past) = if not_zero { (then, other) } else { (other, then) };
        draws(p, arm, on).then_some((body, line, past))
    });
    let found: Vec<_> = found.collect();
    let [(body, line, past)] = found[..] else { return false };
    always(p, body, line, past);
    true
}
