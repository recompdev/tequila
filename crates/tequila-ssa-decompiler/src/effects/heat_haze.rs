//! Heat haze: three layers of moving noise push the place that a pixel is read
//! from. The program adds the layers up where the push of some layer is more
//! than nothing, all of it inside an `if` whose other side is that of a picture,
//! or a tile, without haze. That side is always taken.

use super::{always, ifs};
use crate::clean::{Body, Clean, Compare, Op, Stmt, Value};
use crate::constants::word;

/// The least push that is one.
const LEAST: f32 = 1e-5;
/// Two directions of three layers.
const PUSHES: usize = 6;

/// Whether `v` asks for the largest of the six pushes to be more than nothing.
fn asks(p: &Clean, v: Value) -> bool {
    let d = p.def(v);
    let [a, b] = [d.args[0], d.args[1]];
    let largest = match d.op {
        Op::BoolNot => return asks(p, d.args[0]),
        Op::Compare(Compare::FloatLt | Compare::FloatLe) if p.constant(a) == Some(LEAST.to_bits()) => b,
        Op::Compare(Compare::FloatLt | Compare::FloatLe) if p.constant(b) == Some(LEAST.to_bits()) => a,
        _ => return false,
    };
    let mut pushes = Vec::new();
    sizes(p, largest, &mut pushes);
    pushes.sort_unstable();
    pushes.dedup();
    let strength = |&v: &Value| {
        let d = p.def(v);
        let times = matches!(d.op, Op::FloatMul | Op::FloatMulZero);
        times && d.args[..2].iter().any(|&a| word(p, a).is_some())
    };
    pushes.len() == PUSHES && pushes.iter().all(strength)
}

/// The values whose sizes `v` is the largest of.
fn sizes(p: &Clean, v: Value, out: &mut Vec<Value>) {
    let d = p.def(v);
    match d.op {
        Op::FloatMax => d.args[..2].iter().for_each(|&a| sizes(p, a, out)),
        Op::FloatAbs => out.push(d.args[0]),
        _ => out.push(v),
    }
}

/// Whether the lines of `body` itself make the question.
fn holds(p: &Clean, body: Body) -> bool {
    p.body(body).iter().any(|s| matches!(*s, Stmt::Let(v) if asks(p, v)))
}

pub(super) fn leave_out(p: &mut Clean) -> bool {
    let found = ifs(p).filter_map(|(body, line, [then, other], _)| match (holds(p, then), holds(p, other)) {
        (true, false) => Some((body, line, other)),
        (false, true) => Some((body, line, then)),
        _ => None,
    });
    let found: Vec<_> = found.collect();
    let [(body, line, past)] = found[..] else { return false };
    always(p, body, line, past);
    true
}
