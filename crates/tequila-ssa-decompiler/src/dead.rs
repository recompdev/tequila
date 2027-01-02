//! Lines nobody needs: values without a reader, joins never read, empty `if`s.
//!
//! Where a line reads no bit of an operand, 0 takes its place: the lines that
//! only made it, such as one half of a word nobody takes, go too.

use crate::bits_read::{bits_read, operands};
use crate::clean::{Clean, Def, Op, Stmt, Value};

pub fn dead(p: &mut Clean) -> bool {
    let read = bits_read(p);
    let mut changed = false;
    for (v, &bits) in read.values.iter().enumerate() {
        let d = p.values[v];
        let Some(of) = (bits != 0).then(|| operands(p, &d, bits)).flatten() else { continue };
        for (k, _) in of.iter().enumerate().filter(|b| *b.1 == 0) {
            if d.args[k] == Value::NONE || matches!(p.def(d.args[k]).op, Op::Constant(_) | Op::Undefined) {
                continue;
            }
            let ty = p.ty(d.args[k]);
            let zero = Def { op: Op::Constant(0), ty, args: [Value::NONE; 4], uniform: true, precise: false, place: u32::MAX };
            p.values[v].args[k] = p.add(zero);
            changed = true;
        }
    }
    // Inner bodies come after the ones round them, so empty ones show first.
    for b in (0..p.bodies.len()).rev() {
        let mut lines = std::mem::take(&mut p.bodies[b]);
        let before = lines.len();
        lines.retain(|s| match *s {
            Stmt::Let(v) => read.values[v.0 as usize] != 0,
            Stmt::Set(j, _) => read.joins[j.0 as usize] != 0,
            Stmt::If { then, other, .. } => !(p.body(then).is_empty() && p.body(other).is_empty()),
            _ => true,
        });
        changed |= lines.len() != before;
        p.bodies[b] = lines;
    }
    changed
}

#[cfg(test)]
mod tests;
