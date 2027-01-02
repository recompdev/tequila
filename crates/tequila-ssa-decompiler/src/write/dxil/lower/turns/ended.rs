//! The last look at the loops, on the program as it is written: each one has
//! an end of its own or a limit. It trusts nothing of the passes before it and
//! reads both from the lines. A loop with neither is not written.

use super::ends::{Ends, Fold, LANES, Meets};
use super::{Found, find};
use crate::clean::{Clean, Join, Op, Stmt, Value};
use crate::range::top;

/// The most turns each loop of `p` takes, an outer loop before those in it, or
/// the place of the first that nothing ends.
pub(in crate::write::dxil) fn ended(p: &Clean) -> Result<Vec<u32>, u32> {
    let mut loops = Vec::new();
    find(p, p.main, &mut Vec::new(), &mut loops);
    loops.iter().map(|l| most(p, l).ok_or_else(|| place(p, l))).collect()
}

fn most(p: &Clean, l: &Found) -> Option<u32> {
    let Some(end) = l.end else { return Some(1) };
    let end = end?;
    match (end.ends, end.fold) {
        (Ends::AtMost(n), _) => Some(n),
        (Ends::Bits(n), _) => Some(n),
        (Ends::Lanes, _) => Some(LANES),
        // As many as there are triangles, which the scene alone knows.
        (Ends::Query, _) => Some(u32::MAX),
        (_, Some(fold)) => folded(p, l, fold),
        _ => None,
    }
}

/// The turns to a bound that is made in front of the loop and has a top.
fn folded(p: &Clean, l: &Found, f: Fold) -> Option<u32> {
    let turns = |far: u32, step: u64| u32::try_from(u64::from(far) / step + 2).ok();
    match f.meets {
        Meets::Order { signed, .. } => {
            let least = |v: Value| match p.def(v).op {
                Op::SignedMin => p.def(v).args[..2].iter().filter_map(|&a| p.constant(a)).min_by_key(|&k| k as i32),
                _ => None,
            };
            let top = if signed { least(f.bound) } else { Some(top(p, f.bound)) }?;
            // A count that would wrap in front of the bound does not end there.
            let step = f.step as u64;
            let last = if signed { i32::MAX as u32 } else { u32::MAX };
            let far = if (top as i32) < 0 && signed { 0 } else { top };
            (u64::from(far) + step < u64::from(last)).then(|| turns(far, step))?
        }
        // `start + n` or `start - n`, whichever way it counts, for the start
        // this loop has and an `n` with a top.
        Meets::Equal => {
            let d = p.def(f.bound);
            let down = match d.op {
                Op::IntAdd => false,
                Op::IntSub => true,
                _ => return None,
            };
            let own = |v: Value| starts(p, l, f.counter, v).is_some_and(|k| k == f.first);
            let far = if own(d.args[0]) { d.args[1] } else { return None };
            let far = (down == (f.step < 0)).then(|| top(p, far))?;
            (far < u32::MAX / 2).then(|| turns(far, 1))?
        }
    }
}

/// How far `v` is above what `counter` holds when loop `l` begins.
fn starts(p: &Clean, l: &Found, counter: Join, v: Value) -> Option<i64> {
    let d = p.def(v);
    if d.op == Op::IntAdd {
        let k = p.constant(d.args[1])?;
        return starts(p, l, counter, d.args[0]).map(|by| by + i64::from(k as i32));
    }
    let lines = p.body(l.around);
    let own = |s: &Stmt| matches!(s, Stmt::Loop { body, .. } if *body == l.body);
    let to = lines.iter().position(own)?;
    let at = lines[..to].iter().position(|&s| s == Stmt::Let(v))?;
    let same = lines[at..to].iter().all(|s| matches!(s, Stmt::Let(_) | Stmt::Do(_)) || matches!(s, Stmt::Set(j, _) if *j != counter));
    (d.op == Op::Join(counter) && same).then_some(0)
}

/// Where the first line of the loop that knows its place comes from.
fn place(p: &Clean, l: &Found) -> u32 {
    let mut at = u32::MAX;
    crate::clean::each_line(p, l.body, &mut |s| {
        if let Stmt::Let(v) | Stmt::Do(v) = s
            && at == u32::MAX
        {
            at = p.def(v).place;
        }
    });
    at
}
