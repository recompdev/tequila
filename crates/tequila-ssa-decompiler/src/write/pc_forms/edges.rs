//! `normalize(0)` is 0 on the console, whose products let a zero win, and no
//! number on a PC. Right by itself neither a guard on each product nor a 0 at
//! the write has to mend it ([`super::products`]).
//!
//! The least normal float is added to `dot(v, v)`, which changes the square of
//! no length above 1e-15. It goes into the first product of the sum, so it
//! costs nothing. The root is finite then, and what is no number stays none: a
//! root held below a limit would make a huge number of it, a bright spot.

use crate::clean::{Clean, Op, Scalar, Stmt, Value};
use crate::edit::each_line;
use crate::functions::{Readers, normalize};
use crate::hash::Set as HashSet;

pub(super) fn run(p: &mut Clean) -> bool {
    let roots: Vec<Value> = (0..p.values.len() as u32).map(Value).filter(|&v| p.def(v).op == Op::ReciprocalRoot).collect();
    if roots.is_empty() {
        return false;
    }
    let readers = Readers::new(p);
    // The first products, and the roots of a sum that others read too.
    let mut lines = HashSet::default();
    for root in roots {
        let number = |&part: &Value| p.constant(part).is_some_and(|k| f32::from_bits(k).abs() > 1e-15);
        if let Some(square) = normalize(p, &readers, root)
            && !square.parts.iter().any(number)
        {
            lines.insert(if square.alone { square.first } else { root });
        }
    }
    each_line(p, |e, line| {
        let &mut Stmt::Let(v) = line else { return false };
        if !lines.contains(&v) {
            return false;
        }
        let d = *e.p.def(v);
        let least = e.constant(Scalar::F32, f32::MIN_POSITIVE.to_bits());
        let d = if d.op == Op::ReciprocalRoot {
            let sum = e.make(Op::FloatAdd, d.ty, &[d.args[0], least], v);
            e.def(d.op, d.ty, &[sum], v)
        } else {
            e.def(Op::Fused, d.ty, &[d.args[0], d.args[0], least], v)
        };
        e.p.values[v.0 as usize] = d;
        true
    })
}

#[cfg(test)]
#[path = "edges_tests.rs"]
mod tests;
