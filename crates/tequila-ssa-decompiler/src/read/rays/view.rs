//! Questions about a draft: who makes a value, what a value may be once joins
//! are looked through, what an address points to.

use std::cell::{OnceCell, RefCell};
use crate::hash::Map as HashMap;
use std::collections::BTreeSet;

use super::super::lift::{Draft, DraftExit};
use crate::clean::{Compare, Def, Join, Op, Stmt, Ty, Value};

pub(super) struct View<'a> {
    pub d: &'a Draft,
    /// The node that makes a value; `None` for constants and inputs.
    home: HashMap<Value, usize>,
    /// Per join: from, to and what is stored on that way.
    pub sets: HashMap<Join, Vec<(usize, usize, Value)>>,
    /// Per join: the node it is read in.
    pub at: HashMap<Join, usize>,
    same: RefCell<HashMap<Value, Value>>,
    keys: RefCell<HashMap<Value, u32>>,
    known_keys: RefCell<HashMap<(Op, Ty, [u32; 4]), u32>>,
    users: OnceCell<HashMap<Value, Vec<User>>>,
}

/// Who reads a value.
#[derive(Debug, Clone, Copy)]
enum User {
    Made(Value),
    Kept(Join),
    /// An access, a line that acts or a question.
    Other,
}

/// The start of a structure in memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) enum Base {
    /// The scene whose descriptor's first word is this value.
    Scene(Value),
    /// The structure of an instance: the word that holds its address.
    Part(Value),
    /// A walk with one loop has both in one register.
    Either,
}

/// A place in a structure: a node's 64 bytes, and bytes from there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Place {
    pub base: Base,
    /// The number the start was read from.
    pub from: Value,
    /// The node pointer; `None`: the header.
    pub node: Option<Value>,
    pub at: u32,
    /// Four bytes on for each number of the node's type.
    pub typed: bool,
    /// Twelve bytes on for each number of this one: one of the points of a
    /// node of triangles, chosen by the triangle.
    pub point: Option<Value>,
}

/// An address as far as it is read.
#[derive(Default, Clone, Copy, PartialEq)]
struct Terms {
    base: Option<(Base, Value)>,
    node: Option<Value>,
    at: u32,
    typed: Option<Value>,
    point: Option<Value>,
}

impl<'a> View<'a> {
    pub fn new(d: &'a Draft) -> Self {
        let mut home = HashMap::default();
        let mut sets: HashMap<Join, Vec<(usize, usize, Value)>> = HashMap::default();
        let mut at = HashMap::default();
        for &n in &d.graph.order {
            for s in &d.nodes[n].lines {
                if let Stmt::Let(v) | Stmt::Do(v) = *s {
                    home.insert(v, n);
                    if let Op::Join(j) = d.p.def(v).op {
                        at.insert(j, n);
                    }
                }
            }
            for &(to, j, v) in &d.nodes[n].sets {
                sets.entry(j).or_default().push((n, to, v));
            }
        }
        View {
            d,
            home,
            sets,
            at,
            same: RefCell::default(),
            keys: RefCell::default(),
            known_keys: RefCell::default(),
            users: OnceCell::new(),
        }
    }

    pub fn def(&self, v: Value) -> &'a Def {
        self.d.p.def(v)
    }

    pub fn op(&self, v: Value) -> Op {
        self.def(v).op
    }

    pub fn args(&self, v: Value) -> &'a [Value] {
        let a = &self.def(v).args;
        &a[..a.iter().position(|&x| x == Value::NONE).unwrap_or(4)]
    }

    pub fn home(&self, v: Value) -> Option<usize> {
        self.home.get(&v).copied()
    }

    pub fn known(&self, v: Value) -> Option<u32> {
        self.d.p.constant(v)
    }

    /// The same number for two values made alike of the same values.
    pub fn key(&self, v: Value) -> u32 {
        if let Some(&k) = self.keys.borrow().get(&v) {
            return k;
        }
        let d = self.def(v);
        let k = if d.op.pure() {
            let mut args = [u32::MAX; 4];
            for (a, &v) in args.iter_mut().zip(self.args(v)) {
                *a = self.key(v);
            }
            if d.op.info().swaps && args[0] > args[1] {
                args.swap(0, 1);
            }
            *self.known_keys.borrow_mut().entry((d.op, d.ty, args)).or_insert(v.0)
        } else {
            v.0
        };
        self.keys.borrow_mut().insert(v, k);
        k
    }

    fn users(&self) -> &HashMap<Value, Vec<User>> {
        self.users.get_or_init(|| {
            let mut users: HashMap<Value, Vec<User>> = HashMap::default();
            for n in &self.d.nodes {
                for s in &n.lines {
                    let (Stmt::Let(x) | Stmt::Do(x)) = *s else { continue };
                    let pure = matches!(s, Stmt::Let(_)) && self.op(x).pure();
                    let user = if pure { User::Made(x) } else { User::Other };
                    self.args(x).iter().for_each(|&a| users.entry(a).or_default().push(user));
                    if let Op::Access(a) = self.op(x) {
                        self.d.p.access(a).each_value(|a| users.entry(a).or_default().push(User::Other));
                    }
                }
                n.sets.iter().for_each(|&(_, j, x)| users.entry(x).or_default().push(User::Kept(j)));
                if let DraftExit::Split { when, .. } = n.exit {
                    users.entry(when).or_default().push(User::Other);
                }
            }
            users
        })
    }

    /// Whether nobody asks for more than the low `bits` bits of `v`.
    pub fn low_only(&self, v: Value, bits: u32) -> bool {
        let (mut seen, mut open) = (BTreeSet::new(), vec![(v, bits)]);
        while let Some((v, bits)) = open.pop() {
            if !seen.insert((v, bits)) {
                continue;
            }
            for &u in self.users().get(&v).into_iter().flatten() {
                match u {
                    User::Other => return false,
                    User::Kept(j) => {
                        let Some(&n) = self.at.get(&j) else { continue };
                        open.extend(self.lines_of(n).filter(|&x| self.op(x) == Op::Join(j)).map(|x| (x, bits)));
                    }
                    User::Made(x) => match (self.op(x), self.args(x)) {
                        (Op::And, _) if self.with_constant(x, Op::And).is_some_and(|c| c.1 >> bits == 0) => {}
                        (Op::ShiftLeft, &[a, by]) if a == v && self.known(by).is_some_and(|k| k < 32 && k + bits >= 32) => {}
                        (Op::UnsignedField | Op::SignedField, &[a, at, n])
                            if a == v && self.known(at).zip(self.known(n)).is_some_and(|(at, n)| n > 0 && at + n <= bits) => {}
                        // Moved down, fewer of its bits are the low ones.
                        (Op::ShiftRight, &[a, by]) if a == v && self.known(by).is_some_and(|k| k < bits) => {
                            open.push((x, bits - self.known(by).unwrap_or(0)));
                        }
                        (Op::And | Op::Or | Op::Xor | Op::IntAdd | Op::IntSub | Op::IntMul | Op::FirstLane, _) => open.push((x, bits)),
                        (Op::Select, &[when, ..]) if when != v => open.push((x, bits)),
                        _ => return false,
                    },
                }
            }
        }
        true
    }

    fn lines_of(&self, n: usize) -> impl Iterator<Item = Value> + '_ {
        self.d.nodes[n].lines.iter().filter_map(|s| if let Stmt::Let(v) = *s { Some(v) } else { None })
    }

    /// Lines of the nodes in `has`.
    pub fn lines<'s>(&'s self, has: &'s [bool]) -> impl Iterator<Item = (usize, Value)> + 's {
        let nodes = self.d.graph.order.iter().copied().filter(|&n| has[n]);
        nodes.flat_map(move |n| {
            self.d.nodes[n].lines.iter().filter_map(move |s| match *s {
                Stmt::Let(v) | Stmt::Do(v) => Some((n, v)),
                _ => None,
            })
        })
    }

    /// The same bits, whatever their type and lane: a walk over the whole wave
    /// copies words from its first lane.
    pub fn plain(&self, mut v: Value) -> Value {
        loop {
            let args = self.args(v);
            let first = |v: Value| self.op(v) == Op::FirstLane && self.op(self.args(v)[0]) == Op::LaneIndex;
            match self.op(v) {
                Op::Bits | Op::FirstLane => v = args[0],
                Op::LaneAt if first(args[1]) => v = args[0],
                _ => return v,
            }
        }
    }

    /// What `v` may be: joins and, where `chosen`, selects looked through. A
    /// join that `stop` names stays.
    pub fn sources(&self, v: Value, chosen: bool, stop: &dyn Fn(Join) -> bool) -> BTreeSet<Value> {
        self.sources_in(v, chosen, None, stop)
    }

    /// The same, down to what stands outside the nodes in `has`.
    pub fn sources_in(&self, v: Value, chosen: bool, has: Option<&[bool]>, stop: &dyn Fn(Join) -> bool) -> BTreeSet<Value> {
        let (mut seen, mut out, mut open) = (BTreeSet::new(), BTreeSet::new(), vec![v]);
        while let Some(v) = open.pop() {
            let v = self.plain(v);
            if !seen.insert(v) {
                continue;
            }
            let outside = has.is_some_and(|has| self.home(v).is_none_or(|n| !has[n]));
            match self.op(v) {
                _ if outside => {
                    out.insert(v);
                }
                Op::Join(j) if !stop(j) && self.sets.contains_key(&j) => open.extend(self.sets[&j].iter().map(|s| s.2)),
                Op::Select if chosen => open.extend(&self.args(v)[1..3]),
                _ => {
                    out.insert(v);
                }
            }
        }
        out
    }

    /// `v`, or the one value every way brings where it is a join.
    pub fn one(&self, v: Value) -> Value {
        let v = self.plain(v);
        if !matches!(self.op(v), Op::Join(_)) {
            return v;
        }
        if let Some(&s) = self.same.borrow().get(&v) {
            return s;
        }
        let all = self.sources(v, false, &|_| false);
        let s = if all.len() == 1 { all.into_iter().next().unwrap_or(v) } else { v };
        self.same.borrow_mut().insert(v, s);
        s
    }

    /// `Some` where `v` is `op` of a value and a constant, in either order.
    pub fn with_constant(&self, v: Value, op: Op) -> Option<(Value, u32)> {
        let v = self.one(v);
        if self.op(v) != op {
            return None;
        }
        let [a, b] = *self.args(v) else { return None };
        match (self.known(a), self.known(b)) {
            (_, Some(k)) => Some((a, k)),
            (Some(k), None) if op.info().swaps => Some((b, k)),
            _ => None,
        }
    }

    /// A condition kept as one of two numbers: the condition and both.
    pub fn flag(&self, v: Value) -> Option<(Value, u32, u32)> {
        let v = self.one(v);
        if let Some((x, k)) = self.with_constant(v, Op::And) {
            return self.flag(x).map(|(when, yes, no)| (when, yes & k, no & k));
        }
        match (self.op(v), self.args(v)) {
            (Op::Select, &[when, yes, no]) => Some((when, self.known(yes)?, self.known(no)?)),
            _ => None,
        }
    }

    /// Whether `x` counts turns: 0 and one more each time.
    pub fn counts(&self, x: Value) -> bool {
        let (mut seen, mut open, mut adds) = (BTreeSet::new(), vec![x], false);
        while let Some(x) = open.pop() {
            for s in self.sources(x, true, &|_| false) {
                if !seen.insert(s) || self.known(s) == Some(0) {
                    continue;
                }
                let Some((x, 1)) = self.with_constant(s, Op::IntAdd) else { return false };
                adds = true;
                open.push(x);
            }
        }
        adds
    }

    /// Word 0 of a scene's descriptor in `v`, as itself or in the form a walk
    /// keeps it: the address in units of 256 bytes.
    pub fn scene(&self, v: Value) -> Option<Value> {
        let v = self.one(v);
        let first = |v: Value| self.d.rays.words.get(&self.one(v)).is_some_and(|w| w.word == 0).then(|| self.one(v));
        match self.op(v) {
            Op::And => self.with_constant(v, Op::And).filter(|x| x.1 == 0xFFFF_FF00).and_then(|x| first(x.0)),
            Op::Or => {
                let [a, b] = *self.args(v) else { return None };
                [a, b].into_iter().find_map(|x| {
                    self.with_constant(x, Op::ShiftRight).filter(|x| x.1 == 8).and_then(|x| first(x.0))
                })
            }
            _ => None,
        }
    }

    /// What the low word of an address points to.
    pub fn place(&self, low: Value) -> Option<Place> {
        self.any_place(low).filter(|p| p.point.is_none())
    }

    /// The same, or a point of a triangle.
    pub fn any_place(&self, low: Value) -> Option<Place> {
        let mut t = Terms::default();
        self.terms(low, &mut t)?;
        let same = t.typed.is_none_or(|p| t.node.is_some_and(|n| self.key(self.one(n)) == self.key(self.one(p))));
        same.then_some(Place { base: t.base?.0, from: t.base?.1, node: t.node, at: t.at, typed: t.typed.is_some(), point: t.point })
    }

    /// The pointer whose type `v` is.
    pub fn type_of(&self, v: Value) -> Option<Value> {
        self.with_constant(v, Op::And).filter(|x| x.1 == 7).map(|x| self.plain(x.0))
    }

    fn base_of(&self, v: Value) -> Option<Base> {
        if let Some(s) = self.scene(v) {
            return Some(Base::Scene(s));
        }
        let v = self.one(v);
        if self.d.rays.raw.contains_key(&v) {
            return Some(Base::Part(v));
        }
        // A register that holds other things on ways where nobody reads it
        // brings those too.
        let all = self.sources(v, true, &|_| false);
        if all.len() > 1 && all.iter().any(|&s| self.scene(s).is_some()) {
            return Some(Base::Either);
        }
        all.iter().any(|s| self.d.rays.raw.contains_key(s)).then_some(Base::Part(v))
    }

    fn terms(&self, v: Value, out: &mut Terms) -> Option<()> {
        let v = self.one(v);
        if let Some(k) = self.known(v) {
            out.at = out.at.wrapping_add(k);
            return Some(());
        }
        if let Some(s) = self.scene(v) {
            return out.base.replace((Base::Scene(s), v)).is_none().then_some(());
        }
        let args = self.args(v);
        match (self.op(v), args) {
            (Op::IntAdd | Op::Or, &[a, b]) => {
                self.terms(a, out)?;
                self.terms(b, out)
            }
            // A node pointer is its place in units of 8 bytes, with its type
            // in the low bits.
            (Op::ShiftLeft, &[a, b]) if self.known(b) == Some(6) => {
                let (p, by) = self.with_constant(a, Op::ShiftRight)?;
                (by == 3 && out.node.replace(self.plain(p)).is_none()).then_some(())
            }
            (Op::ShiftLeft, &[a, b]) if self.known(b) == Some(8) => {
                let base = self.base_of(a)?;
                out.base.replace((base, a)).is_none().then_some(())
            }
            // The number of a triangle stands by the triangle's place in its
            // node, which is the node's type; only two fit.
            (Op::ShiftLeft, &[a, b]) if self.known(b) == Some(2) => {
                let p = self.type_of(a)?;
                out.typed.replace(p).is_none().then_some(())
            }
            (Op::UnsignedMul24 | Op::IntMul, &[a, b]) if [a, b].into_iter().any(|x| self.known(x) == Some(12)) => {
                let n = if self.known(b) == Some(12) { a } else { b };
                out.point.replace(n).is_none().then_some(())
            }
            (Op::Select, &[when, yes, no]) => {
                let (mut a, mut b) = (Terms::default(), Terms::default());
                self.terms(yes, &mut a)?;
                self.terms(no, &mut b)?;
                let two = |c| {
                    let (how, x, y) = self.compare(self.one(c))?;
                    (how == Compare::UnsignedLt && self.known(y) == Some(2)).then(|| self.type_of(x)).flatten()
                };
                let add = |out: &mut Terms, t: Terms| {
                    let fits = !(t.base.is_some() && out.base.is_some() || t.node.is_some() && out.node.is_some());
                    let fits = fits && t.point.is_none();
                    out.base = out.base.or(t.base);
                    out.node = out.node.or(t.node);
                    out.at = out.at.wrapping_add(t.at);
                    out.typed = out.typed.or(t.typed);
                    fits.then_some(())
                };
                if a.typed.is_some() && (Terms { typed: None, ..a }) == b && two(when) == a.typed {
                    return add(out, a);
                }
                // The words of an instance start 48 bytes into its node.
                ((a.base, a.node, a.point) == (b.base, b.node, b.point) && a.at == b.at + 48).then(|| add(out, a)).flatten()
            }
            // The scenes of several walks.
            (Op::Join(_), _) => {
                let all = self.sources(v, true, &|_| false);
                let scenes = !all.is_empty() && all.iter().all(|&s| self.scene(s).is_some());
                (scenes && out.base.replace((Base::Either, v)).is_none()).then_some(())
            }
            _ => None,
        }
    }

    /// The condition and the ways of a split.
    pub fn split(&self, n: usize) -> Option<(Value, usize, usize)> {
        match self.d.nodes[n].exit {
            DraftExit::Split { when, yes, no } => Some((when, yes, no)),
            _ => None,
        }
    }

    pub fn compare(&self, v: Value) -> Option<(Compare, Value, Value)> {
        let Op::Compare(c) = self.op(v) else { return None };
        let [a, b] = *self.args(v) else { return None };
        Some((c, a, b))
    }
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
