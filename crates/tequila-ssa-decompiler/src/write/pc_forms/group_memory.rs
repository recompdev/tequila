//! Group memory past its end. The console reads 0 there and drops what is
//! written; a PC promises nothing, and another group's memory may be there.
//!
//! The computed part of the address is compared with the end, unless what is
//! known of it says that it is below. Words of one access with one end share
//! the compare: of an address that is a multiple of the element's size, every
//! field has the same. Of one that may go round 2^32 they have not; there the
//! words that stand side by side in one element and are read or written together
//! are inside together or not at all. Words of two elements are not: at the first
//! element the last field of the one before it is outside.
//!
//! A card that reserves group memory in whole blocks, and does past the last one
//! what the console does, needs no compare where the memory ends with a block.
//! AMD's have blocks of 512 bytes: tried on RDNA2 and RDNA3 with the Windows
//! driver 26.12.1, for reads, writes and atomics, also of addresses that go round
//! 2^32, and no other group's memory was touched. D3D12 does not promise it, so a
//! new driver needs a new try. An end inside a block leaves a rest behind it that
//! can be read and written: there the compare stays.

use crate::clean::{
    Access, AccessId, Address, Body, Clean, Compare, Def, Join, Offset, Op, Scalar, Stage, Stmt, Ty, Value, What,
};
use crate::edit::{Edit, each_line};
use crate::hash::Map;
use crate::range::{Computed, factor, group_addresses, low_zeros, step};

/// What is known of a word of an access.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Inside {
    Always,
    Never,
    /// Where the computed part of the address and `add` are below `end`.
    Below { add: u32, end: u32 },
}

/// Units of an access, 2 or 4 bytes, that follow each other and share the
/// answer.
#[derive(Clone, Copy)]
struct Run {
    first: u8,
    count: u8,
    inside: Inside,
    /// What stands for a computed part that is outside, where others share it.
    safe: Option<u32>,
}

/// Larger elements than this are none: a row of cells, or a table.
const ELEMENT: u32 = 64;

/// `block`: the bytes the card reserves at a time, where it holds an access
/// inside the last block by itself.
pub(super) fn run(p: &mut Clean, block: Option<u32>) -> bool {
    let spread = constants_apart(p);
    let spans = group_addresses(p);
    let by_card = held_by_the_card(p, block);
    let mut shared = if by_card { Map::default() } else { shared(p, &spans) };
    let held = each_line(p, |e, line| {
        let (Stmt::Let(v) | Stmt::Do(v)) = *line else { return false };
        let d = *e.p.def(v);
        let Op::Access(id) = d.op else { return false };
        let a = *e.p.access(id);
        let (None, Address::Bytes(at)) = (a.on, a.at) else { return false };
        let ty = if let What::Store { data, .. } = a.what { e.p.ty(data) } else { d.ty };
        let unit = ty.scalar.bits() / 8;
        let runs = match shared.remove(&v) {
            Some(runs) => runs,
            None => runs(e.p, at, spans.get(&v).copied(), unit, ty.width, by_card),
        };
        if let [Run { inside: Inside::Always, .. }] = runs[..] {
            return false;
        }
        let it = Line { v, id, at, unit };
        match a.what {
            What::Store { data, .. } => it.store(e, line, data, &runs),
            What::Atomic { .. } => it.atomic(e, line, runs[0].inside),
            _ => it.load(e, &runs),
        }
        true
    });
    held | spread
}

/// Whether the memory ends where a block of the card does. Asked of compute
/// programs alone: a mesh program shares the memory with what the driver keeps
/// there.
fn held_by_the_card(p: &Clean, block: Option<u32>) -> bool {
    let end = p.group_bytes.next_multiple_of(4);
    matches!(p.stage, Stage::Compute { .. }) && end != 0 && block.is_some_and(|block| end.is_multiple_of(block))
}

/// Moves what is added to an address, or taken away, into its fixed part: the
/// neighbours of a cell are then one address and the offsets the card has for
/// free.
fn constants_apart(p: &mut Clean) -> bool {
    let mut changed = false;
    for n in 0..p.accesses.len() {
        let Access { on: None, at: Address::Bytes(mut at), .. } = p.accesses[n] else { continue };
        while let Some(v) = at.value {
            let d = p.def(v);
            let known = |n: usize| p.constant(d.args[n]);
            let (value, more) = match d.op {
                Op::IntAdd if let Some(k) = known(0) => (d.args[1], k),
                Op::IntAdd if let Some(k) = known(1) => (d.args[0], k),
                Op::IntSub if let Some(k) = known(1) => (d.args[0], k.wrapping_neg()),
                _ => break,
            };
            at = Offset { value: Some(value), fixed: at.fixed.wrapping_add(more) };
            changed = true;
        }
        p.accesses[n].at = Address::Bytes(at);
    }
    changed
}

/// A read or a write that has to be compared, between two places where lanes
/// may part or the group meets.
struct Near {
    line: Value,
    at: Offset,
    /// Where it begins and ends, from the computed part.
    from: i64,
    to: i64,
    unit: u32,
    width: u8,
}

/// The accesses that take the answer of the whole piece of an element they
/// belong to, where the words alone would have different ones.
fn shared(p: &Clean, spans: &Map<Value, Computed>) -> Map<Value, Vec<Run>> {
    let mut found = Map::default();
    let mut near: Vec<Near> = Vec::new();
    for lines in &p.bodies {
        for &s in lines {
            let (Stmt::Let(line) | Stmt::Do(line)) = s else {
                if !matches!(s, Stmt::Set(..)) {
                    pieces(p, spans, &mut near, &mut found);
                }
                continue;
            };
            let Op::Access(id) = p.def(line).op else {
                if let Op::GroupBarrier { .. } = p.def(line).op {
                    pieces(p, spans, &mut near, &mut found);
                }
                continue;
            };
            let a = p.access(id);
            let ty = match a.what {
                What::Store { data, .. } => p.ty(data),
                What::Load { .. } => p.def(line).ty,
                _ => continue,
            };
            let (None, Address::Bytes(at @ Offset { value: Some(_), fixed })) = (a.on, a.at) else { continue };
            let (from, unit) = (i64::from(fixed as i32), ty.scalar.bits() / 8);
            near.push(Near { line, at, from, to: from + i64::from(unit * u32::from(ty.width)), unit, width: ty.width });
        }
        pieces(p, spans, &mut near, &mut found);
    }
    found
}

/// Takes `near` apart into pieces without a hole, none longer than an element.
fn pieces(p: &Clean, spans: &Map<Value, Computed>, near: &mut Vec<Near>, found: &mut Map<Value, Vec<Run>>) {
    near.sort_by_key(|n| (n.at.value, n.unit, n.from, n.to));
    let mut rest = &near[..];
    // The lines without a hole between them that the piece belongs to.
    let mut row = 0..0;
    while let Some(first) = rest.first() {
        let line = near.len() - rest.len();
        if line >= row.end {
            let mut to = first.to;
            let on = |n: &&Near| {
                let joins = n.at.value == first.at.value && n.unit == first.unit && n.from <= to;
                to = to.max(n.to);
                joins
            };
            row = line..line + rest.iter().take_while(on).count();
        }
        let element = factor(p, first.at.value.expect("a computed part"), 8).1;
        let (mut to, mut count) = (first.to, 1);
        for n in &rest[1..] {
            let joins = n.at.value == first.at.value && n.unit == first.unit && n.from <= to;
            if !joins || n.to.max(to) - first.from > i64::from(element) {
                break;
            }
            (to, count) = (n.to.max(to), count + 1);
        }
        let (piece, others) = rest.split_at(count);
        rest = others;
        let bytes = (to - first.from) as u32;
        let units = |x: i64| x % i64::from(first.unit) == 0;
        if element > ELEMENT || bytes > element || bytes == first.unit || !units(element.into()) || !units(first.from) {
            continue;
        }
        let answers = |n: &Near| runs(p, n.at, spans.get(&n.line).copied(), n.unit, n.width, false);
        let open = |runs: &[Run]| runs.iter().any(|r| r.inside != Inside::Always);
        let asked: Vec<_> = piece.iter().map(|n| (n, answers(n))).filter(|(_, runs)| open(runs)).collect();
        let Some(one) = asked.first().map(|(_, runs)| runs[0].inside) else { continue };
        if asked.iter().all(|(_, runs)| runs.iter().all(|r| r.inside == one)) {
            continue;
        }
        // Where it cannot go round, each word keeps its own end.
        let more = first.from.max(0) + i64::from(bytes);
        let round = |c: &Computed| c.span.0 < 0 || c.span.1 + more > i64::from(u32::MAX);
        let end = p.group_bytes.next_multiple_of(4);
        if bytes > end || !spans.get(&first.line).is_none_or(round) {
            continue;
        }
        // Where an end of the memory can fall into the piece it may have the last
        // field of one element and the first of the next: they answer apart.
        // Lines that are whole elements, in memory that begins with something
        // else, are taken for just that: such an element is none of the array.
        let row = &near[row.clone()];
        let (low, high) = (row[0].from, row.iter().map(|n| n.to).max().expect("a line"));
        let whole = (high - low) % i64::from(element) == 0 && !(first.from < 0 && 0 < to);
        let mut cuts = [0, end].map(|end| (i64::from(end) - first.from).rem_euclid(element.into()));
        cuts.sort_unstable();
        let mut parts = Vec::new();
        let mut from = first.from;
        for next in cuts.map(|cut| first.from + cut).into_iter().filter(|&cut| !whole && cut < to).chain([to]) {
            if next > from {
                parts.push(from..next);
                from = next;
            }
        }
        for (n, _) in asked {
            let unit = i64::from(n.unit);
            let runs = parts.iter().filter(|part| part.start < n.to && n.from < part.end).map(|part| {
                // All words are inside if the first is, by as much as the last is on.
                let (start, room) = (part.start as u32, end - (part.end - part.start) as u32);
                let (own, last) = (part.start.max(n.from), part.end.min(n.to));
                Run {
                    first: ((own - n.from) / unit) as u8,
                    count: ((last - own) / unit) as u8,
                    inside: Inside::Below { add: start, end: room + n.unit },
                    safe: Some(if start <= room { 0 } else { start.wrapping_neg() }),
                }
            });
            found.insert(n.line, runs.collect());
        }
    }
    near.clear();
}

/// `by_card`: what may be outside is left to the card. What always is stays out
/// of the program: a constant place outside is no program.
fn runs(p: &Clean, at: Offset, known: Option<Computed>, unit: u32, width: u8, by_card: bool) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for first in 0..width {
        let inside = match inside(p, at, known, unit * u32::from(first)) {
            Inside::Below { .. } if by_card => Inside::Always,
            inside => inside,
        };
        match runs.last_mut() {
            Some(run) if run.inside == inside => run.count += 1,
            _ => runs.push(Run { first, count: 1, inside, safe: None }),
        }
    }
    runs
}

/// The unit `more` bytes on from `at`. The console adds as `u32` does, wrap and all.
/// `known`: what is said of the computed part.
fn inside(p: &Clean, at: Offset, known: Option<Computed>, more: u32) -> Inside {
    let end = p.group_bytes.next_multiple_of(4);
    let start = at.fixed.wrapping_add(more);
    let Some(v) = at.value.filter(|_| end != 0) else {
        return if start < end { Inside::Always } else { Inside::Never };
    };
    // One turn round 2^32 more or less is the same address.
    let (low, high) = known.map_or((0, u32::MAX.into()), |k| k.span);
    let first = low + i64::from(start as i32);
    let round = first.rem_euclid(1 << 32) - first;
    if first + round + (high - low) < i64::from(end) {
        return Inside::Always;
    }
    if low == high {
        return Inside::Never;
    }
    let top = if low >= 0 { u32::try_from(high).unwrap_or(u32::MAX) } else { u32::MAX };
    match top {
        top if top <= u32::MAX - start && top != u32::MAX => {
            let Some(room) = end.checked_sub(start).filter(|&room| room != 0) else { return Inside::Never };
            // Only whole steps count, so the last of them may as well end later.
            let step = u64::from(step(p, v).max(known.map_or(1, |k| k.step)));
            let end = u64::from(room).div_ceil(step) * step;
            Inside::Below { add: 0, end: end.min(u32::MAX.into()) as u32 }
        }
        // The low bits that are 0 in `v` and in the end do not decide.
        _ => {
            let zeros = low_zeros(p, v).min(end.trailing_zeros()).min(31);
            Inside::Below { add: start >> zeros << zeros, end }
        }
    }
}

/// The line of an access.
struct Line {
    v: Value,
    id: AccessId,
    at: Offset,
    unit: u32,
}

impl Line {
    fn below(&self, e: &mut Edit, add: u32, end: u32) -> Value {
        let mut value = self.at.value.expect("a computed part is compared");
        if add != 0 {
            let add = e.constant(Scalar::U32, add);
            value = e.make(Op::IntAdd, Ty::U32, &[value, add], self.v);
        }
        let end = e.constant(Scalar::U32, end);
        e.make(Op::Compare(Compare::UnsignedLt), Ty::BOOL, &[value, end], self.v)
    }

    /// The value of a line that does `what` at another address, or with other
    /// words.
    fn like(&self, e: &mut Edit, value: Option<Value>, first: u8, what: What, ty: Ty) -> Value {
        let at = Address::Bytes(Offset { value, fixed: self.at.fixed.wrapping_add(self.unit * u32::from(first)) });
        e.p.accesses.push(Access { at, what, ..*e.p.access(self.id) });
        let op = Op::Access(AccessId(e.p.accesses.len() as u32 - 1));
        e.p.add(Def { op, ty, ..*e.p.def(self.v) })
    }

    /// Reads inside where it is outside, and takes a 0 for what it read.
    fn load(&self, e: &mut Edit, runs: &[Run]) {
        let ty = e.p.ty(self.v);
        let zero = e.constant(ty.scalar, 0);
        let mut parts = Vec::new();
        for run in runs {
            let wide = Ty::of(ty.scalar, run.count);
            let what = What::Load { mask: (1 << run.count) - 1, level: None };
            let read = match run.inside {
                Inside::Never => {
                    parts.extend((0..run.count).map(|_| zero));
                    continue;
                }
                Inside::Always => {
                    let read = self.like(e, self.at.value, run.first, what, wide);
                    e.line(Stmt::Let(read));
                    read
                }
                Inside::Below { add, end } => {
                    let inside = self.below(e, add, end);
                    // The first words if the fixed part alone is outside.
                    let start = self.at.fixed.wrapping_add(self.unit * u32::from(run.first));
                    let room = e.p.group_bytes.saturating_sub(self.unit * u32::from(run.count - 1));
                    let safe = run.safe.unwrap_or(if start < room { 0 } else { start.wrapping_neg() });
                    let start = e.constant(Scalar::U32, safe);
                    let value = self.at.value.expect("a computed part is compared");
                    let held = e.make(Op::Select, Ty::U32, &[inside, value, start], self.v);
                    let read = self.like(e, Some(held), run.first, what, wide);
                    e.line(Stmt::Let(read));
                    if runs.len() == 1 {
                        let def = e.def(Op::Select, ty, &[inside, read, zero], self.v);
                        e.p.values[self.v.0 as usize] = def;
                        return;
                    }
                    e.make(Op::Select, wide, &[inside, read, zero], self.v)
                }
            };
            parts.extend(words(e, read, 0..run.count, self.v));
        }
        let def = e.def(Op::Vector, ty, &parts, self.v);
        e.p.values[self.v.0 as usize] = def;
    }

    fn store(&self, e: &mut Edit, line: &mut Stmt, data: Value, runs: &[Run]) {
        let mut lines = Vec::new();
        for run in runs {
            let written = if runs.len() == 1 {
                self.v
            } else {
                let ty = Ty::of(e.p.ty(data).scalar, run.count);
                let words = words(e, data, run.first..run.first + run.count, self.v);
                let data = if let [one] = words[..] { one } else { e.make(Op::Vector, ty, &words, self.v) };
                self.like(e, self.at.value, run.first, What::Store { mask: (1 << run.count) - 1, data }, ty)
            };
            match run.inside {
                Inside::Always => lines.push(Stmt::Do(written)),
                Inside::Never => {}
                Inside::Below { add, end } => {
                    let when = self.below(e, add, end);
                    lines.push(only_if(e.p, when, vec![Stmt::Do(written)]));
                }
            }
        }
        match lines.pop() {
            Some(last) => *line = last,
            None => e.drop_line(),
        }
        lines.into_iter().for_each(|s| e.line(s));
    }

    /// Outside nothing is changed, and the old value is 0.
    fn atomic(&self, e: &mut Edit, line: &mut Stmt, inside: Inside) {
        let read = matches!(line, Stmt::Let(_));
        let ty = e.p.ty(self.v);
        let zero = e.constant(ty.scalar, 0);
        let (add, end) = match inside {
            Inside::Always => unreachable!("left as it is"),
            Inside::Below { add, end } => (add, end),
            Inside::Never if read => {
                let def = e.def(Op::Vector, ty, &[zero], self.v);
                e.p.values[self.v.0 as usize] = def;
                return;
            }
            Inside::Never => return e.drop_line(),
        };
        let when = self.below(e, add, end);
        if !read {
            return *line = only_if(e.p, when, vec![Stmt::Do(self.v)]);
        }
        let old = e.p.add(*e.p.def(self.v));
        e.p.joins.push(ty);
        let join = Join(e.p.joins.len() as u32 - 1);
        e.line(Stmt::Set(join, zero));
        let inner = only_if(e.p, when, vec![Stmt::Let(old), Stmt::Set(join, old)]);
        e.line(inner);
        e.p.values[self.v.0 as usize].op = Op::Join(join);
    }
}

/// Some components of `v` as values of their own.
fn words(e: &mut Edit, v: Value, of: std::ops::Range<u8>, line: Value) -> Vec<Value> {
    let Ty { scalar, width } = e.p.ty(v);
    of.map(|n| if width == 1 { v } else { e.make(Op::Part(n), Ty::one(scalar), &[v], line) }).collect()
}

fn only_if(p: &mut Clean, when: Value, lines: Vec<Stmt>) -> Stmt {
    p.bodies.extend([lines, Vec::new()]);
    let last = p.bodies.len() as u32 - 1;
    Stmt::If { when, then: Body(last - 1), other: Body(last) }
}

#[cfg(test)]
#[path = "group_memory_tests.rs"]
mod tests;
