//! Memory read again where the answer is still there.
//!
//! Two reads of one place give one value if every lane that does the second
//! has done the first, and nothing may have changed the memory in between. A
//! view for reading changes only where the program waits for the writes of
//! others: a store without a barrier behind it promises such a view nothing.
//! A view that can be written is not trusted past any write of the program,
//! through whatever view, nor into a loop, which may be waiting for another
//! group; a coherent one and group memory are never trusted.
//!
//! The same holds for words beside each other: where a later line reads another
//! part of a record, the first load takes that part too, up to the four words
//! one load can have. The view answers 0 for a word past its end, so the wider
//! load is safe where the later one would not have run; a buffer that is a bare
//! address has no end, and its loads stay as they are.
//!
//! The first read stays where it is. None is moved in front of a condition.

use crate::hash::Map as HashMap;
use std::ops::Range;

use crate::clean::{
    Access, AccessId, Address, Body, Bound, Class, Clean, Def, Level, Op, Scalar, Shape, Stmt, Ty, Value, What, each_line,
};
use crate::edit::{Edit, each_line as edit_each_line, replace};

/// The most components of one load.
const MOST: u32 = 4;

/// Lines between two parts of a record that is loaded at once: over a longer
/// way the words cost more in registers than the second load does.
const FAR: u32 = 200;

/// Lines of a program whose loads for the whole wave are made wider for those
/// in other bodies. A longer one has its scalar registers full, and the driver
/// would load its constants again to make room.
const SMALL: usize = 2000;

pub(super) fn run(p: &mut Clean) -> bool {
    let mut w = Walk::new(p);
    w.body(p.main);
    let Walk { first, mut records, .. } = w;
    records.iter_mut().for_each(Record::close);
    let mut part_of: HashMap<Value, usize> = HashMap::default();
    for (n, r) in records.iter().enumerate().filter(|(_, r)| r.parts.len() > 1) {
        part_of.extend(r.parts.iter().map(|l| (l.v, n)));
    }
    let widened = !part_of.is_empty();
    if widened {
        let mut whole: HashMap<usize, Value> = HashMap::default();
        edit_each_line(p, |e, s| {
            if let Stmt::Let(v) = *s
                && let Some(&n) = part_of.get(&v)
                && records[n].parts[0].v == v
            {
                whole.insert(n, records[n].load(e, v));
            }
            false
        });
        edit_each_line(p, |e, s| {
            if let Stmt::Let(v) = *s
                && let Some(n) = part_of.get(&v)
            {
                let l = records[*n].parts.iter().find(|l| l.v == v).expect("one of its parts");
                records[*n].take(e, l, whole[n]);
            }
            false
        });
    }
    replace(p, |v| first.get(v.0 as usize).copied().flatten()) | widened
}

/// A load of words of a record.
struct Part {
    v: Value,
    first: u32,
    count: u32,
    /// In the body of the first one.
    beside: bool,
}

impl Part {
    fn words(&self) -> Range<u32> {
        self.first..self.first + self.count
    }
}

/// Loads that differ in the fixed part of the address alone, behind the first
/// of them.
struct Record {
    /// The access of the first, by its own values.
    access: Access,
    scalar: Scalar,
    /// The components one load has for all.
    from: u32,
    to: u32,
    parts: Vec<Part>,
    /// What loads of other types beside it read.
    others: Vec<Range<u32>>,
}

impl Record {
    /// Leaves out the loads beside the first one, in its body, with a word in
    /// between that a load of another type reads: the driver makes one of all
    /// three, and could not with a load that has the word already.
    fn close(&mut self) {
        let mut all = self.parts[0].words();
        let grow = |all: &mut Range<u32>, l: &Part| *all = all.start.min(l.first)..all.end.max(l.words().end);
        self.parts.iter().filter(|l| !l.beside).for_each(|l| grow(&mut all, l));
        let inside = |all: &Range<u32>, l: &Part| l.first >= all.start && l.words().end <= all.end;
        while let Some(l) = self.parts.iter().find(|l| {
            let between = l.words().end.min(all.end)..l.first.max(all.start);
            !inside(&all, l) && !self.others.iter().any(|o| o.start < between.end && between.start < o.end)
        }) {
            grow(&mut all, l);
        }
        self.parts.retain(|l| inside(&all, l));
        (self.from, self.to) = (all.start, all.end);
    }

    /// The load for all, in front of `v`, the first of them.
    fn load(&self, e: &mut Edit, v: Value) -> Value {
        let count = self.to - self.from;
        let mut a = self.access;
        a.what = What::Load { mask: (1 << count) - 1, level: None };
        a.field = None;
        if let Address::Bytes(o) | Address::Element { byte: o, .. } = &mut a.at {
            o.fixed = self.from * (self.scalar.bits() / 8);
        }
        e.p.accesses.push(a);
        let id = AccessId(e.p.accesses.len() as u32 - 1);
        let ty = Ty { scalar: self.scalar, width: count as u8 };
        e.effect(Def { op: Op::Access(id), ty, ..*e.p.def(v) })
    }

    /// Makes `l` of the words of `whole`.
    fn take(&self, e: &mut Edit, l: &Part, whole: Value) {
        let old = *e.p.def(l.v);
        let (one, own) = (Ty::one(self.scalar), Ty::one(old.ty.scalar));
        let mut word = |n: u32| {
            let w = e.make(Op::Part((l.first - self.from + n) as u8), one, &[whole], l.v);
            if one == own { w } else { e.make(Op::Bits, own, &[w], l.v) }
        };
        let words: Vec<Value> = (0..l.count).map(&mut word).collect();
        let new = if let [w] = words[..] { *e.p.def(w) } else { e.def(Op::Vector, old.ty, &words, l.v) };
        e.p.values[l.v.0 as usize] = Def { precise: old.precise, ..new };
    }
}

/// What a line without a memory of its own computes, its operands by number.
type Line = (Op, Ty, [Value; 4], bool);

/// A read some later line may ask for again.
struct Read {
    /// Its values by number, and without what does not change the answer.
    access: Access,
    ty: Ty,
    /// What had been written, or waited for, that counts for it.
    at: u32,
    /// Where the differences across the quad are part of it: which lanes ran.
    lanes: u32,
    value: Value,
}

/// The first load of a record, for the lines that can see it.
struct Seen {
    /// The access by number, with a fixed part of 0.
    of: Access,
    at: u32,
    /// The body it stands in.
    body: Body,
    /// The line of its last part.
    line: u32,
    record: usize,
}

struct Walk<'a> {
    p: &'a Clean,
    /// Values with one number are equal: that of the first one seen.
    number: Vec<Value>,
    /// The number of what each join holds, where it is known.
    held: Vec<Option<Value>>,
    /// The lines and reads that every lane here has come past.
    lines: HashMap<Line, Value>,
    order: Vec<Line>,
    reads: Vec<Read>,
    seen: Vec<Seen>,
    records: Vec<Record>,
    /// The body the walk is in.
    here: Body,
    /// How many lines it has come past.
    line: u32,
    small: bool,
    /// Goes up with each write and with each barrier.
    writes: u32,
    barriers: u32,
    /// Another one wherever other lanes may run.
    lanes: u32,
    /// The earlier read each repeated one is.
    first: Vec<Option<Value>>,
}

impl<'a> Walk<'a> {
    fn new(p: &'a Clean) -> Self {
        Walk {
            p,
            number: (0..p.values.len() as u32).map(Value).collect(),
            held: vec![None; p.joins.len()],
            lines: HashMap::default(),
            order: vec![],
            reads: vec![],
            seen: vec![],
            records: vec![],
            here: p.main,
            line: 0,
            small: p.bodies.iter().map(Vec::len).sum::<usize>() <= SMALL,
            writes: 0,
            barriers: 0,
            lanes: 0,
            first: vec![None; p.values.len()],
        }
    }

    /// The number of `v`; constants and inputs have no line that gave them one.
    fn of(&mut self, v: Value) -> Value {
        let d = self.p.def(v);
        if matches!(d.op, Op::Constant(_) | Op::Input(_)) {
            return *self.lines.entry((d.op, d.ty, [Value::NONE; 4], false)).or_insert(v);
        }
        self.number[v.0 as usize]
    }

    fn body(&mut self, b: Body) {
        let (order, reads, seen) = (self.order.len(), self.reads.len(), self.seen.len());
        self.lanes += 1;
        for &s in self.p.body(b) {
            self.here = b;
            match s {
                Stmt::Let(v) | Stmt::Do(v) => self.line(v),
                Stmt::Set(j, v) => self.held[j.0 as usize] = Some(self.of(v)),
                Stmt::If { then, other, .. } => {
                    let held = self.held.clone();
                    self.body(then);
                    self.held.clone_from(&held);
                    self.body(other);
                    self.held = held;
                    self.changed_in(&[then, other]);
                }
                Stmt::Loop { body, .. } => {
                    // What a turn does stands before the next one.
                    self.changed_in(&[body]);
                    self.effects_in(body);
                    self.writes += 1;
                    self.body(body);
                    self.changed_in(&[body]);
                    self.writes += 1;
                }
                Stmt::Kill => self.lanes += 1,
                Stmt::Break(_) | Stmt::Continue(_) | Stmt::Return => {}
            }
        }
        self.lanes += 1;
        for line in self.order.drain(order..) {
            self.lines.remove(&line);
        }
        self.reads.truncate(reads);
        self.seen.truncate(seen);
    }

    /// Joins set in `bodies` hold what is not known.
    fn changed_in(&mut self, bodies: &[Body]) {
        for &b in bodies {
            each_line(self.p, b, &mut |s| {
                if let Stmt::Set(j, _) = s {
                    self.held[j.0 as usize] = None;
                }
            });
        }
    }

    fn effects_in(&mut self, b: Body) {
        let p = self.p;
        each_line(p, b, &mut |s| {
            if let Stmt::Let(v) | Stmt::Do(v) = s {
                self.effect(v);
            }
        });
    }

    /// Counts a line that writes or waits.
    fn effect(&mut self, v: Value) {
        match self.p.def(v).op {
            Op::Access(a) if self.p.access(a).writes() => self.writes += 1,
            Op::GroupBarrier { .. } | Op::DeviceBarrier => {
                self.writes += 1;
                self.barriers += 1;
            }
            _ => {}
        }
    }

    fn line(&mut self, v: Value) {
        self.line += 1;
        self.effect(v);
        let d = *self.p.def(v);
        match d.op {
            Op::Join(j) => {
                if let Some(n) = self.held[j.0 as usize] {
                    self.number[v.0 as usize] = n;
                } else {
                    self.held[j.0 as usize] = Some(v);
                }
            }
            Op::Access(a) => self.read(v, *self.p.access(a)),
            Op::Undefined => {}
            op if op.pure() => {
                let mut args = d.args.map(|a| if a == Value::NONE { a } else { self.of(a) });
                if op.info().swaps {
                    args[..2].sort_unstable();
                }
                let line = (op, d.ty, args, d.precise);
                if let Some(&n) = self.lines.get(&line) {
                    self.number[v.0 as usize] = n;
                } else {
                    self.lines.insert(line, v);
                    self.order.push(line);
                }
            }
            _ => {}
        }
    }

    fn read(&mut self, v: Value, own: Access) {
        let mut access = own;
        let Some(on) = &mut access.on else { return };
        // The descriptor is the same whichever way it is fetched. A load made
        // for several is fetched as the first of them.
        on.per_lane = false;
        let class = self.p.resources[on.resource.0 as usize].class;
        let (slopes, sized) = match &mut access.what {
            What::Load { .. } => (false, false),
            What::Size { .. } => (false, true),
            What::Lod { how } | What::Sample { how, .. } | What::Gather { how, .. } => {
                how.sampler.per_lane = false;
                (matches!(how.level, Level::Implicit | Level::Bias(_)), false)
            }
            What::Store { .. } | What::Atomic { .. } | What::Trace(_) => return,
        };
        let slopes = slopes || matches!(access.what, What::Lod { .. });
        let at = match class {
            _ if sized => 0,
            Class::Constants => 0,
            Class::Read => self.barriers,
            Class::Write if !access.coherent => self.writes,
            Class::Write | Class::Sampler => return,
        };
        let lanes = if slopes { self.lanes } else { 0 };
        access.field = None;
        access.each_value_mut(|a| *a = self.of(*a));
        let ty = self.p.ty(v);
        // What a line says of all lanes is said where fewer may run.
        let uniform = |w: Value| self.p.def(w).uniform || !self.p.def(v).uniform;
        if let Some((of, from)) = plain(self.p, &access, ty) {
            return self.word(v, own, of, from, at);
        }
        let known = self.reads.iter().rev().find(|r| {
            (r.at, r.lanes, r.ty) == (at, lanes, ty) && r.access == access && uniform(r.value)
        });
        if let Some(r) = known {
            self.first[v.0 as usize] = Some(r.value);
            self.number[v.0 as usize] = r.value;
        } else {
            self.reads.push(Read { access, ty, at, lanes, value: v });
        }
    }

    /// A load of components of a record from `from` on; `of`: what it has in
    /// common with the others.
    fn word(&mut self, v: Value, own: Access, of: Access, from: u32, at: u32) {
        let d = *self.p.def(v);
        let to = from + u32::from(d.ty.width);
        let bare = matches!(self.p.resources[of.on.expect("a view").resource.0 as usize].bound, Bound::Root { .. });
        for s in self.seen.iter_mut().rev() {
            let r = &mut self.records[s.record];
            let (low, high) = (r.from.min(from), r.to.max(to));
            // The words for the whole wave that stand together the driver joins.
            let grows = !bare && (!d.uniform || self.small && s.body != self.here);
            let fits = high - low <= if grows { MOST } else { r.to - r.from };
            let uniform = self.p.def(r.parts[0].v).uniform || !d.uniform;
            if s.body == self.here && s.of == of && s.at == at && r.scalar != d.ty.scalar {
                r.others.push(from..to);
                continue;
            }
            // In one body `neighbours` has joined them, or the driver does.
            let same = r.scalar == d.ty.scalar || (s.body != self.here && r.scalar.bits() == 32 && d.ty.scalar.bits() == 32);
            if !(s.of == of && s.at == at && same && fits && uniform && self.line - s.line <= FAR) {
                continue;
            }
            s.line = self.line;
            let l = &r.parts[0];
            if l.words() == (from..to) && self.p.ty(l.v) == d.ty {
                self.first[v.0 as usize] = Some(l.v);
                self.number[v.0 as usize] = l.v;
            } else {
                (r.from, r.to) = (low, high);
                r.parts.push(Part { v, first: from, count: to - from, beside: s.body == self.here });
            }
            return;
        }
        let parts = vec![Part { v, first: from, count: to - from, beside: true }];
        self.records.push(Record { access: own, scalar: d.ty.scalar, from, to, parts, others: vec![] });
        self.seen.push(Seen { of, at, body: self.here, line: self.line, record: self.records.len() - 1 });
    }
}

/// What a load of a raw or structured buffer has in common with those of other
/// words of the record, and its first component.
fn plain(p: &Clean, a: &Access, ty: Ty) -> Option<(Access, u32)> {
    let r = &p.resources[a.on?.resource.0 as usize];
    let buffer = matches!(r.class, Class::Read | Class::Write) && matches!(r.shape, Shape::Bytes | Shape::Structured { .. });
    if !buffer || matches!(r.bound, Bound::Held(_)) || !matches!(a.what, What::Load { .. }) {
        return None;
    }
    let mut of = Access { what: What::Load { mask: 1, level: None }, ..*a };
    let (Address::Bytes(o) | Address::Element { byte: o, .. }) = &mut of.at else { return None };
    let bytes = ty.scalar.bits() / 8;
    let fixed = std::mem::take(&mut o.fixed);
    fixed.is_multiple_of(bytes).then_some((of, fixed / bytes))
}

#[cfg(test)]
#[path = "repeats_tests.rs"]
mod tests;
