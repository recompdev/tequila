//! A register that the request for room leaves behind. The corners of the
//! triangle that is not drawn stay in it, and the compiler reads it again for
//! a vertex of a lane that has no triangle, where the author gave no value:
//!
//! ```text
//! if (index == 0) {
//!     ask for the counts;
//!     if (bad) { ...; r = not drawn; } else { r = bad ? 1 : v; }
//! } else { r = bad ? 1 : v; }
//! ```
//!
//! Where the counts are good every lane has `v` in it.

use super::{chosen_plain, reads_any};
use crate::clean::{Body, Clean, Join, Op, Stmt, Value};

/// Makes every `r = bad ? 1 : n` the `r = n` that it is where the counts are
/// good. False, with nothing changed, if more than the outputs of the group
/// hangs on such a register: where the counts are no good there are no outputs,
/// and what it has there is nobody's.
pub(super) fn as_if_good(p: &mut Clean, bad: Value) -> bool {
    let mut from = vec![];
    crate::clean::each_line(p, p.main, &mut |s| {
        if let Stmt::Set(j, v) = s
            && chosen_plain(p, v, bad).is_some()
        {
            from.push(j);
        }
    });
    if !only_in_outputs(p, from) {
        return false;
    }
    for b in 0..p.bodies.len() {
        for n in 0..p.bodies[b].len() {
            if let Stmt::Set(j, v) = p.bodies[b][n]
                && let Some(plain) = chosen_plain(p, v, bad)
            {
                p.bodies[b][n] = Stmt::Set(j, plain);
            }
        }
    }
    true
}

/// What the lines after the request read of it: the same for the lane that
/// asks and for the others, else `None`. `good` are the bodies of the lane
/// that asks, `other` that of the others.
pub(super) fn same_for_all(p: &Clean, good: &[Body], other: Body) -> Option<Vec<Stmt>> {
    let of = |bodies: &[Body]| {
        let mut sets: Vec<(Join, Value)> = vec![];
        for s in bodies.iter().flat_map(|&b| p.body(b)) {
            if let Stmt::Set(j, v) = *s {
                sets.retain(|&(k, _)| k != j);
                sets.push((j, v));
            }
        }
        sets.sort_by_key(|&(j, _)| j.0);
        sets
    };
    let sets = of(good);
    (sets == of(&[other])).then(|| sets.into_iter().map(|(j, v)| Stmt::Set(j, v)).collect())
}

/// Whether nothing but outputs hangs on these registers.
fn only_in_outputs(p: &Clean, mut from: Vec<Join>) -> bool {
    loop {
        let (known, mut fine) = (from.len(), true);
        crate::clean::each_line(p, p.main, &mut |s| match s {
            Stmt::Set(j, v) if !from.contains(&j) && reads_any(p, v, &from) => from.push(j),
            Stmt::Do(v) if !is_output(p.def(v).op) => fine &= !reads_any(p, v, &from),
            Stmt::If { when, .. } => fine &= !reads_any(p, when, &from),
            _ => {}
        });
        if !fine || from.len() == known {
            return fine;
        }
    }
}

fn is_output(op: Op) -> bool {
    matches!(op, Op::Triangle | Op::VertexOutput(_) | Op::PrimitiveOutput(_))
}
