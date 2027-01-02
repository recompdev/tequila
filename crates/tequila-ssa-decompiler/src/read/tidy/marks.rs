//! The number of a descriptor loses the engine's marks at each load of the
//! console. Here it does once, right behind the line that makes the number:
//! one descriptor that two arms read stays one, for whoever compares numbers.

use crate::hash::Map as HashMap;

use crate::clean::{Clean, Op, Stmt, Value, each_line};
use crate::edit::replace;

/// A mask of a number of descriptors, or of one of some in a row, has more
/// ones than this.
const LEAST: u32 = 0xFF_FFFF;

pub(super) fn marks(p: &mut Clean) -> bool {
    // The number, its mask, and the line that is kept of those that put it on.
    let mut kept: Vec<(Value, u32, Value)> = Vec::new();
    let mut other: HashMap<Value, Value> = HashMap::default();
    // Of lines alone: what was put in place of an access leaves it in the list.
    let mut indices = Vec::new();
    each_line(p, p.main, &mut |s| {
        if let Stmt::Let(v) | Stmt::Do(v) = s
            && let Op::Access(a) = p.def(v).op
        {
            indices.extend(p.access(a).bindings().filter_map(|on| on.index));
        }
    });
    for index in indices {
        let Some((masked, number, mask)) = masked(p, index) else { continue };
        match kept.iter().find(|k| (k.0, k.1) == (number, mask)) {
            None => kept.push((number, mask, masked)),
            Some(&(.., one)) if one != masked => _ = other.insert(masked, one),
            Some(_) => {}
        }
    }
    if other.is_empty() {
        return false;
    }
    kept.retain(|k| other.values().any(|&one| one == k.2));
    let behind = |number: Option<Value>, p: &Clean| -> Vec<Stmt> {
        // An input is there before the first line.
        let of = |k: Value| number.map_or(matches!(p.def(k).op, Op::Input(_)), |v| v == k);
        kept.iter().filter(|k| of(k.0)).map(|k| Stmt::Let(k.2)).collect()
    };
    let main = p.main.0 as usize;
    for b in 0..p.bodies.len() {
        let mut lines = if b == main { behind(None, p) } else { Vec::new() };
        for s in std::mem::take(&mut p.bodies[b]) {
            match s {
                Stmt::Let(v) if kept.iter().any(|k| k.2 == v) => {}
                Stmt::Let(v) => {
                    lines.push(s);
                    lines.extend(behind(Some(v), p));
                }
                _ => lines.push(s),
            }
        }
        p.bodies[b] = lines;
    }
    replace(p, |v| other.get(&v).copied())
}

/// The mask in the number of a descriptor, what it is put on, and its ones.
fn masked(p: &Clean, mut v: Value) -> Option<(Value, Value, u32)> {
    while matches!(p.def(v).op, Op::ShiftLeft | Op::FirstLane) {
        v = p.def(v).args[0];
    }
    let d = p.def(v);
    let ones = |&m: &u32| m > LEAST && m.leading_zeros() + m.trailing_ones() == 32;
    if d.op != Op::And || matches!(p.def(d.args[0]).op, Op::Constant(_) | Op::Undefined) {
        return None;
    }
    Some((v, d.args[0], p.constant(d.args[1]).filter(ones)?))
}

#[cfg(test)]
#[path = "marks_tests.rs"]
mod tests;
