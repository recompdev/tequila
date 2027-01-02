//! The order of the lines, as an author's expressions give it.
//!
//! The console compiler lays the lines of a block out anew, so their order in
//! the code is its own, not the source's. A source computes a value where a
//! statement asks for it, from left to right. So the lines with an effect stay
//! as they are, and each value stands before the first that needs it, unless
//! something it must not pass comes earlier: a write to the memory it reads, a
//! new value of the join it reads, lanes that leave.

use crate::hash::Map as HashMap;

use super::shared::{Shared, shared};
use crate::clean::{Access, Address, Body, Class, Clean, Compare, Def, Level, Op, Scalar, Stmt, Value, What};

pub(super) fn order(p: &mut Clean) {
    // Where the arrays cannot be told, the writer says so later.
    let shared = shared(p).unwrap_or_default();
    for b in 0..p.bodies.len() {
        let lines = std::mem::take(&mut p.bodies[b]);
        let mut o = Order { p, shared: &shared, lines: &lines, waits: vec![false; p.values.len()], out: Vec::with_capacity(lines.len()) };
        let until: Vec<usize> = (0..lines.len()).map(|i| o.until(&lines, i)).collect();
        for s in &lines {
            if let Stmt::Let(v) = *s {
                o.waits[v.0 as usize] = true;
            }
        }
        let mut i = 0;
        while i < lines.len() {
            if o.moves(&lines[i]) {
                i += 1;
                continue;
            }
            let from = o.out.len();
            let mut group = o.group(i);
            let last = *group.last().expect("the line itself");
            // The compiler lays the arrays of group memory out against the
            // order in which they are used first.
            group.sort_by_key(|&k| std::cmp::Reverse(o.array(&lines[k])));
            group.iter().for_each(|&k| o.needs(lines[k]));
            for (earlier, &end) in lines[..last].iter().zip(&until) {
                if let (Stmt::Let(v), true) = (*earlier, end <= last) {
                    o.place(v);
                }
            }
            o.settle(from);
            o.out.extend(group.iter().map(|&k| lines[k]));
            i = last + 1;
        }
        // What nobody in this body needs, if there is any.
        for s in &lines {
            if let Stmt::Let(v) = *s {
                o.place(v);
            }
        }
        let out = o.out;
        p.bodies[b] = out;
    }
}

fn product(op: Op) -> bool {
    matches!(op, Op::FloatMul | Op::FloatMulZero)
}

struct Order<'a> {
    p: &'a Clean,
    shared: &'a [Shared],
    lines: &'a [Stmt],
    /// Lines of this body that are not written yet.
    waits: Vec<bool>,
    out: Vec<Stmt>,
}

impl Order<'_> {
    /// Whether a line only makes a value, so that it may stand elsewhere.
    fn moves(&self, s: &Stmt) -> bool {
        let Stmt::Let(v) = *s else { return false };
        match self.p.def(v).op {
            Op::Access(a) => !self.p.access(a).writes(),
            op => !op.info().effect,
        }
    }

    /// The lines that stay behind each other from line `i` on, the values
    /// between them before all: the parts of one store, and variables that get
    /// their values with the line behind them.
    fn group(&self, i: usize) -> Vec<usize> {
        let mut all = vec![i];
        for (k, later) in self.lines.iter().enumerate().skip(i + 1) {
            let joins = matches!(*later, Stmt::Let(v) if matches!(self.p.def(v).op, Op::Join(_)));
            if self.moves(later) && !joins {
                continue;
            }
            let last = &self.lines[all[all.len() - 1]];
            if joins || !matches!(last, Stmt::Set(..)) && !self.one_access(last, later) {
                break;
            }
            all.push(k);
        }
        all
    }

    /// Which array of group memory a line writes; 0 for any other line.
    fn array(&self, s: &Stmt) -> usize {
        let (Stmt::Let(v) | Stmt::Do(v)) = *s else { return 0 };
        let Op::Access(a) = self.p.def(v).op else { return 0 };
        let a = self.p.access(a);
        let (None, Address::Bytes(at)) = (a.on, a.at) else { return 0 };
        self.shared.iter().rposition(|s| s.start <= at.fixed).unwrap_or(0)
    }

    /// The line that line `i` has to stand before, or one past the last.
    fn until(&self, lines: &[Stmt], i: usize) -> usize {
        let (Stmt::Let(v), true) = (lines[i], self.moves(&lines[i])) else { return usize::MAX };
        let op = self.p.def(v).op;
        let reads_written = match op {
            Op::Access(a) => {
                let a = self.p.access(a);
                !matches!(a.what, What::Size { .. })
                    && a.on.is_none_or(|b| self.p.resources[b.resource.0 as usize].class == Class::Write)
            }
            _ => false,
        };
        // Behind a branch or a loop it would be another place for the compiler
        // too, and other lanes may run there.
        let asks = matches!(op, Op::Hit { .. });
        let walks = |w: Value| match self.p.def(w).op {
            Op::Access(a) => matches!(self.p.access(a).what, What::Trace(_)),
            op => matches!(op, Op::Proceed(_) | Op::Commit(_)),
        };
        let stops = |s: &Stmt| match *s {
            Stmt::Set(j, _) => op == Op::Join(j),
            Stmt::Do(w) | Stmt::Let(w) if asks => walks(w),
            Stmt::Do(w) | Stmt::Let(w) => {
                reads_written
                    && match self.p.def(w).op {
                        Op::Access(a) => self.p.access(a).writes(),
                        op => matches!(op, Op::GroupBarrier { .. } | Op::DeviceBarrier),
                    }
            }
            _ => true,
        };
        lines[i + 1..].iter().position(stops).map_or(lines.len(), |k| i + 1 + k)
    }

    /// Writes the line that makes `v`, behind those it needs.
    fn place(&mut self, v: Value) {
        if v == Value::NONE || !std::mem::take(&mut self.waits[v.0 as usize]) {
            return;
        }
        self.operands(v);
        self.out.push(Stmt::Let(v));
        // So do parts of one read.
        if let Op::Access(_) = self.p.def(v).op {
            for s in self.lines {
                if let Stmt::Let(w) = *s
                    && self.one_access(&Stmt::Let(v), s)
                {
                    self.place(w);
                }
            }
        }
    }

    /// Puts the reads among the lines from `from` on in the order the code
    /// tells, and the rest round them.
    fn settle(&mut self, from: usize) {
        let new = self.out.split_off(from);
        let read = |s: &Stmt| match *s {
            Stmt::Let(v) if matches!(self.p.def(v).op, Op::Access(_)) => Some(v),
            _ => None,
        };
        let reads = self.in_order(self.lines.iter().filter(|s| new.contains(s)).filter_map(read).collect());
        for s in &new {
            if let Stmt::Let(v) = *s {
                self.waits[v.0 as usize] = true;
            }
        }
        let mut reads = reads.into_iter();
        for s in new {
            match (read(&s), s) {
                (Some(v), _) => {
                    let v = reads.next().unwrap_or(v);
                    self.place(v);
                }
                (None, Stmt::Let(v)) => self.place(v),
                _ => self.out.push(s),
            }
        }
    }

    /// Reads that come in the order of the code, but where the operands of a
    /// sum or a product tell that the source had another: the compiler puts the
    /// one made later first.
    fn in_order(&self, reads: Vec<Value>) -> Vec<Value> {
        let n = reads.len();
        if n < 2 {
            return reads;
        }
        // Per value the reads it is made of, and which must wait for which.
        let mut of: HashMap<Value, Vec<bool>> = HashMap::default();
        let mut waits: Vec<Vec<bool>> = reads.iter().map(|&r| self.reads_of(r, &reads, &mut of)).collect();
        for (k, w) in waits.iter_mut().enumerate() {
            w[k] = false;
        }
        let mut told: Vec<(usize, usize)> = vec![];
        for s in self.lines {
            let Stmt::Let(v) = *s else { continue };
            for (first, second) in self.sorted(v).into_iter().flatten() {
                let last = |x: &[bool]| x.iter().rposition(|&b| b);
                let (a, b) = (self.reads_of(first, &reads, &mut of), self.reads_of(second, &reads, &mut of));
                if let (Some(later), Some(earlier)) = (last(&a), last(&b))
                    && later != earlier
                    && !self.constants(reads[earlier])
                    && !self.constants(reads[later])
                {
                    told.push((later, earlier));
                }
            }
        }
        for (later, earlier) in told {
            // Not against what is known already.
            let mut before = vec![false; n];
            let mut open = vec![earlier];
            while let Some(k) = open.pop() {
                if !std::mem::replace(&mut before[k], true) {
                    open.extend((0..n).filter(|&j| waits[k][j]));
                }
            }
            if !before[later] {
                waits[later][earlier] = true;
            }
        }
        let mut done = vec![false; n];
        let mut out = Vec::with_capacity(n);
        while let Some(k) = (0..n).find(|&k| !done[k] && (0..n).all(|j| !waits[k][j] || done[j])) {
            done[k] = true;
            out.push(reads[k]);
        }
        out
    }

    /// Pairs of values, the one the compiler takes for made later first, that
    /// an operation tells of. It sorts the parts of a sum or a product: the two
    /// made first are added first, the later of them in front, and the others
    /// behind.
    fn sorted(&self, v: Value) -> [Option<(Value, Value)>; 2] {
        let d = self.p.def(v);
        let [a, b, c, _] = d.args;
        let pair = if self.goes_on(d, a) && !self.goes_on(d, b) { (b, a) } else { (a, b) };
        match d.op {
            Op::FloatAdd if d.ty.scalar == Scalar::F16 => [Some((b, a)), None],
            // Nor does it turn a difference round.
            Op::FloatAdd if self.difference(d) => [None, None],
            Op::IntAdd | Op::IntMul | Op::And | Op::Or | Op::Xor | Op::BoolAnd | Op::BoolOr => [Some(pair), None],
            Op::FloatAdd | Op::FloatMul | Op::FloatMulZero => [Some(pair), None],
            Op::Fused | Op::FusedZero if self.goes_on(d, c) || product(self.p.def(c).op) => {
                [Some((a, b)), Some((a, c))]
            }
            Op::Fused | Op::FusedZero => [Some((a, b)), None],
            _ => [None, None],
        }
    }

    /// Whether `v` reads a constant buffer. The compiler takes such a read for
    /// made at the top, wherever the source has it, so it tells nothing.
    fn constants(&self, v: Value) -> bool {
        let Op::Access(a) = self.p.def(v).op else { return false };
        self.p.access(a).on.is_some_and(|b| self.p.resources[b.resource.0 as usize].class == Class::Constants)
    }

    /// Whether `d` is `x - y` alone, not in a longer sum.
    fn difference(&self, d: &Def) -> bool {
        let [a, b, ..] = d.args;
        let minus = |v: Value| self.p.def(v).op == Op::FloatNeg;
        d.op == Op::FloatAdd && minus(a) != minus(b) && !self.goes_on(d, a) && !self.goes_on(d, b)
    }

    /// Whether `part` is a sum in the sum `d`, or a product in a product.
    fn goes_on(&self, d: &Def, part: Value) -> bool {
        if part == Value::NONE {
            return false;
        }
        let sum = |op: Op| matches!(op, Op::FloatAdd | Op::Fused | Op::FusedZero);
        let op = self.p.def(part).op;
        op == d.op && op != Op::Fused || sum(op) && sum(d.op) || product(op) && product(d.op)
    }

    fn reads_of(&self, v: Value, reads: &[Value], of: &mut HashMap<Value, Vec<bool>>) -> Vec<bool> {
        if let Some(known) = of.get(&v) {
            return known.clone();
        }
        let mut all: Vec<bool> = reads.iter().map(|&r| r == v).collect();
        self.p.each_arg(v, |a| {
            let more = self.reads_of(a, reads, of);
            all.iter_mut().zip(more).for_each(|(x, y)| *x |= y);
        });
        of.insert(v, all.clone());
        all
    }

    /// Whether two lines were one memory instruction.
    fn one_access(&self, a: &Stmt, b: &Stmt) -> bool {
        let (Stmt::Let(a) | Stmt::Do(a), Stmt::Let(b) | Stmt::Do(b)) = (*a, *b) else { return false };
        let (a, b) = (self.p.def(a), self.p.def(b));
        let access = |d: &Def| matches!(d.op, Op::Access(_));
        access(a) && access(b) && a.place == b.place && a.place != u32::MAX
    }

    /// Writes what a statement reads.
    fn needs(&mut self, s: Stmt) {
        match s {
            Stmt::Let(v) | Stmt::Do(v) => {
                self.waits[v.0 as usize] = false;
                self.operands(v);
            }
            Stmt::Set(_, v) => self.place(v),
            Stmt::If { when, then, other } => {
                self.place(when);
                self.inside(then);
                self.inside(other);
            }
            Stmt::Loop { body, .. } => self.inside(body),
            Stmt::Break(_) | Stmt::Continue(_) | Stmt::Return | Stmt::Kill => {}
        }
    }

    /// What the lines of a body need from outside.
    fn inside(&mut self, b: Body) {
        for i in 0..self.p.body(b).len() {
            match self.p.body(b)[i] {
                Stmt::Let(v) | Stmt::Do(v) => self.operands(v),
                Stmt::Set(_, v) => self.place(v),
                Stmt::If { when, then, other } => {
                    self.place(when);
                    self.inside(then);
                    self.inside(other);
                }
                Stmt::Loop { body, .. } => self.inside(body),
                _ => {}
            }
        }
    }

    /// The operands of `v` in the order the source computes them.
    fn operands(&mut self, v: Value) {
        let d = *self.p.def(v);
        let [a, b, c, e] = d.args;
        let fixed = |v: Value| self.p.constant(v).is_some();
        let sum = |v: Value| self.goes_on(&d, v) || v != Value::NONE && product(self.p.def(v).op);
        let order = match d.op {
            Op::Access(id) => return self.access(*self.p.access(id)),
            // See `expr`: the code has the operand made later first.
            Op::IntAdd | Op::IntMul | Op::And | Op::Or | Op::Xor | Op::FloatMul | Op::FloatMulZero
                if !fixed(a) && !fixed(b) =>
            {
                if self.goes_on(&d, a) && !self.goes_on(&d, b) { d.args } else { [b, a, c, e] }
            }
            Op::Fused | Op::FusedZero | Op::MulAdd | Op::MulAddZero => {
                let (x, y) = if fixed(a) || fixed(b) { (a, b) } else { (b, a) };
                if sum(c) { [c, x, y, e] } else { [x, y, c, e] }
            }
            // The compiler sorts a sum of floats, not one of halves.
            Op::FloatAdd if self.p.ty(v).scalar == Scalar::F16 => d.args,
            Op::FloatAdd if self.difference(&d) && self.p.def(b).op == Op::FloatNeg => d.args,
            Op::FloatAdd if !sum(a) || sum(b) => [b, a, c, e],
            Op::Compare(how) if self.p.turned.contains(&v) && how != Compare::FloatOrdered => [b, a, c, e],
            _ => d.args,
        };
        order.into_iter().for_each(|v| self.place(v));
    }

    fn access(&mut self, a: Access) {
        // The value of an assignment comes before its place.
        if let What::Store { data, .. } = a.what {
            self.place(data);
        }
        let maybe = |o: &mut Self, v: Option<Value>| o.place(v.unwrap_or(Value::NONE));
        maybe(self, a.on.and_then(|b| b.index));
        if let What::Sample { how, .. } | What::Gather { how, .. } | What::Lod { how } = a.what {
            maybe(self, how.sampler.index);
        }
        match a.at {
            Address::Bytes(o) => maybe(self, o.value),
            Address::Element { index, byte } => {
                self.place(index);
                maybe(self, byte.value);
            }
            Address::Texel(at) => at.into_iter().for_each(|v| maybe(self, v)),
            Address::Whole => {}
        }
        match a.what {
            What::Load { level, .. } | What::Size { level, .. } => maybe(self, level),
            What::Store { .. } => {}
            What::Trace(t) => {
                maybe(self, t.more);
                self.place(t.mask);
                t.ray.into_iter().for_each(|v| self.place(v));
                maybe(self, t.limit);
            }
            What::Atomic { data, against, .. } => {
                maybe(self, against);
                self.place(data);
            }
            What::Sample { how, .. } | What::Gather { how, .. } | What::Lod { how } => {
                maybe(self, how.against);
                match how.level {
                    Level::Implicit | Level::Zero => {}
                    Level::Bias(v) | Level::Exact(v) => self.place(v),
                    Level::Slopes(s) => s.into_iter().for_each(|v| maybe(self, v)),
                }
                how.offset.into_iter().for_each(|v| maybe(self, v));
                maybe(self, how.least);
            }
        }
    }
}

#[cfg(test)]
#[path = "order_tests.rs"]
mod tests;
