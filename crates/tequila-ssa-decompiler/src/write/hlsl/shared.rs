//! Group memory as the arrays of a source. The console code has one memory and
//! byte addresses; which arrays there were is told by where each access can
//! reach: accesses that can meet are of one array, others are not. An array has
//! one size of element, so words and halves are never of the same: a half that
//! is read where no half is written is half of a word (`g[i] >> 16`).

use super::Unwritten;
use crate::clean::{Address, Clean, Op, Scalar, Stmt, What};
use crate::range::top;

/// An array from byte `start` up to the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Shared {
    pub start: u32,
    pub end: u32,
    pub scalar: Scalar,
}

impl Shared {
    /// Bytes of an element.
    pub(super) fn unit(self) -> u32 {
        self.scalar.bits() / 8
    }

    pub(super) fn count(self) -> u32 {
        (self.end - self.start).div_ceil(self.unit())
    }
}

/// Where one access can reach, and as what.
struct Reach {
    start: u32,
    end: u32,
    scalar: Scalar,
    /// Atomics work on whole numbers only.
    whole: bool,
    /// It changes the memory.
    writes: bool,
    /// Where it ends when nothing is added to its place. `end` is only a limit:
    /// the lanes that get there may be sent away before.
    least: u32,
}

impl Reach {
    fn half(&self) -> bool {
        self.scalar.bits() == 16
    }

    fn meets(&self, other: &Self) -> bool {
        self.start < other.end && other.start < self.end
    }
}

pub(super) fn shared(p: &Clean) -> Result<Vec<Shared>, Unwritten> {
    let end = p.group_bytes.next_multiple_of(4);
    if end == 0 {
        return Ok(vec![]);
    }
    let mut all: Vec<Reach> = p.bodies.iter().flatten().filter_map(|s| reach(p, s, end)).collect();
    let written = |r: &Reach, half: bool| all.iter().any(|w| w.writes && w.half() == half && w.meets(r));
    let of_word: Vec<bool> = all.iter().map(|r| r.half() && written(r, false) && !written(r, true)).collect();
    for (r, _) in all.iter_mut().zip(of_word).filter(|x| x.1) {
        *r = Reach { start: r.start & !3, end: r.end.next_multiple_of(4), scalar: Scalar::U32, ..*r };
    }
    all.sort_by_key(|r| r.start);
    let mut arrays: Vec<(Shared, i32)> = vec![];
    // Where the accesses of an array end that one of the other size cut short.
    // Another of its own size in front of there could be the same array.
    let mut cut: Option<(u32, u32)> = None;
    let mut least = 0;
    let mixed = || Unwritten("group memory in words and in halves at one place".into());
    for r in all {
        let like = |s: Shared| s.scalar.bits() == r.scalar.bits();
        let vote = if r.whole { -1000 } else if r.scalar.is_float() { 1 } else { -1 };
        match arrays.last_mut() {
            Some((s, _)) if r.start < s.end && !like(*s) => {
                if r.start < least || cut.is_some_and(|c| c.0 != s.scalar.bits()) {
                    return Err(mixed());
                }
                cut = Some((s.scalar.bits(), s.end.max(cut.map_or(0, |c| c.1))));
            }
            _ => {}
        }
        if cut.is_some_and(|(bits, end)| bits == r.scalar.bits() && r.start < end) {
            return Err(mixed());
        }
        match arrays.last_mut() {
            Some((s, votes)) if r.start < s.end && like(*s) => {
                s.end = s.end.max(r.end);
                *votes += vote;
                least = least.max(r.least);
            }
            _ => {
                arrays.push((Shared { start: r.start, end: r.end, scalar: r.scalar }, vote));
                least = r.least;
            }
        }
    }
    // The size of the whole is rounded up: the last one ends where it is used.
    let last = arrays.last().map(|a| a.0.end);
    let starts: Vec<u32> = arrays.iter().map(|a| a.0.start).skip(1).chain(last).collect();
    if let Some(first) = arrays.first_mut() {
        first.0.start = 0;
    }
    let typed = arrays.into_iter().zip(starts).map(|((s, votes), next)| {
        let scalar = match (s.scalar.bits(), votes > 0) {
            (16, true) => Scalar::F16,
            (16, false) => Scalar::U16,
            (_, true) => Scalar::F32,
            (_, false) => Scalar::U32,
        };
        Shared { end: next, scalar, ..s }
    });
    Ok(typed.collect())
}

fn reach(p: &Clean, s: &Stmt, end: u32) -> Option<Reach> {
    let (Stmt::Let(v) | Stmt::Do(v)) = *s else { return None };
    let Op::Access(a) = p.def(v).op else { return None };
    let a = p.access(a);
    let (None, Address::Bytes(at)) = (a.on, a.at) else { return None };
    let ty = if let What::Store { data, .. } | What::Atomic { data, .. } = a.what { p.ty(data) } else { p.ty(v) };
    let bytes = u32::from(ty.width) * ty.scalar.bits() / 8;
    let most = at.value.map_or(0, |v| top(p, v));
    // One that wraps can be anywhere.
    let (start, last) = match at.fixed.checked_add(most).and_then(|x| x.checked_add(bytes)) {
        Some(last) if at.fixed < end => (at.fixed, last.min(end)),
        _ if at.fixed < end => (at.fixed, end),
        _ => (0, end),
    };
    let whole = matches!(a.what, What::Atomic { .. });
    let writes = whole || matches!(a.what, What::Store { .. });
    Some(Reach { start, end: last, scalar: ty.scalar, whole, writes, least: start + bytes })
}

#[cfg(test)]
#[path = "shared_tests.rs"]
mod tests;
