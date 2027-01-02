//! Elements of an array that the console's compiler copied from memory into
//! registers, picked there by a number of the run.
//!
//! Read as it stands such a line is a chain of picks among all registers the
//! number could lead to: hundreds of compares in a loop, and in waves of 64 more
//! masks than the card has scalar registers for. Its author wrote `list[i]`. So
//! where the elements round the one the line names are loads that follow each
//! other in memory nobody writes, the element is loaded from there. Past the ends
//! of the list, where the author has nothing and the console some other register,
//! it is the last element.
//!
//! That the author has nothing there must be seen: `{ a[0], a[1], a[2], a[3], x }`
//! and `i == 0 ? a[0] : ... : x` are such chains too, and `x` is what they are
//! for. The list ends where the registers go on with another one like it.

use crate::clean::{Access, AccessId, Address, Class, Clean, Compare, Def, Op, Scalar, Stmt, Ty, Value, What};
use crate::dead::dead;
use crate::edit::{Edit, each_line};
use crate::write::dxil::Options;
use crate::hash::{Map as HashMap, Set as HashSet};

/// Fewer elements are cheaper as picks than as a load.
const LEAST: i64 = 4;

pub(super) fn run(p: &mut Clean, _: &Options) -> bool {
    let mut inner = HashSet::default();
    let mut chains = Vec::new();
    // The outer picks of a chain stand behind the inner ones.
    for s in p.bodies.iter().flatten().rev() {
        let &Stmt::Let(v) = s else { continue };
        if inner.contains(&v) || pick(p, v).is_none() {
            continue;
        }
        let chain = Chain::of(p, v, &mut inner);
        if let Some(list) = List::of(p, &chain.elements) {
            chains.push((v, chain, list));
        }
    }
    // The x, y, z and w of an array have one length: where one ends, all do.
    let ends = |chain: &Chain, list: &List, up: bool| {
        chains.iter().any(|(_, c, l)| c.index == chain.index && l.beside(p, list) && l.another_behind(p, &c.elements, up))
    };
    let taken = |(_, chain, list): &&(Value, Chain, List)| [true, false].into_iter().all(|up| ends(chain, list, up));
    let chains: HashMap<Value, (Value, List)> = chains.iter().filter(taken).map(|(v, c, l)| (*v, (c.index, *l))).collect();
    if chains.is_empty() {
        return false;
    }
    each_line(p, |e, line| {
        let Stmt::Let(v) = *line else { return false };
        let Some((index, list)) = chains.get(&v) else { return false };
        list.load(e, *index, v);
        true
    });
    dead(p);
    true
}

/// `index == k ? yes : no`.
fn pick(p: &Clean, v: Value) -> Option<(Value, u32, [Value; 2])> {
    let d = p.def(v);
    if d.op != Op::Select || d.ty != Ty::F32 {
        return None;
    }
    let is = p.def(d.args[0]);
    if is.op != Op::Compare(Compare::IntEq) {
        return None;
    }
    let [a, b, ..] = is.args;
    let (index, k) = [(a, b), (b, a)].into_iter().find_map(|(i, k)| p.constant(k).map(|k| (i, k)))?;
    (p.ty(index) == Ty::U32).then_some((index, k, [d.args[1], d.args[2]]))
}

/// Picks by one number.
struct Chain {
    index: Value,
    /// What it gives for each number, read as a signed one.
    elements: HashMap<i64, Value>,
}

impl Chain {
    /// The chain that ends with the pick `v`. Its other picks go into `inner`.
    fn of(p: &Clean, v: Value, inner: &mut HashSet<Value>) -> Self {
        let (index, ..) = pick(p, v).expect("a pick");
        let (mut rest, mut elements) = (v, HashMap::default());
        while let Some((i, k, [yes, no])) = pick(p, rest)
            && i == index
        {
            // The first to ask has the word.
            elements.entry(i64::from(k as i32)).or_insert(yes);
            inner.insert(no);
            rest = no;
        }
        Chain { index, elements }
    }
}

/// Elements in memory, `step` bytes from one to the next.
#[derive(Clone, Copy)]
struct List {
    /// The load of the first, and the number that picks it.
    first: Value,
    low: i64,
    count: i64,
    step: i64,
}

/// A load of a float from memory nobody writes, and its byte.
fn load(p: &Clean, v: Value) -> Option<(&Access, i64)> {
    let Op::Access(a) = p.def(v).op else { return None };
    let a = p.access(a);
    let read = p.resources[a.on?.resource.0 as usize].class == Class::Read && !a.coherent;
    let byte = match a.at {
        Address::Bytes(at) => at,
        Address::Element { byte, .. } => byte,
        Address::Texel(_) | Address::Whole => return None,
    };
    (read && matches!(a.what, What::Load { level: None, .. })).then_some((a, i64::from(byte.fixed)))
}

/// `a` at byte 0 of what is known of its place.
fn place(a: &Access) -> Address {
    let mut at = a.at;
    if let Address::Bytes(byte) | Address::Element { byte, .. } = &mut at {
        byte.fixed = 0;
    }
    at
}

impl List {
    /// The list that the element for 0 is one of: the line names that register.
    fn of(p: &Clean, elements: &HashMap<i64, Value>) -> Option<Self> {
        let of = |k: i64| load(p, *elements.get(&k)?);
        let (a, start) = of(0)?;
        let step = of(1)?.1 - start;
        let in_it = |k: &i64| of(*k).is_some_and(|(b, at)| b.on == a.on && place(b) == place(a) && at == start + k * step);
        let high = (1..).take_while(in_it).last()?;
        let low = (1..).map(|k: i64| -k).take_while(in_it).last().unwrap_or(0);
        let list = List { first: elements[&low], low, count: high - low + 1, step };
        (step > 0 && step % 4 == 0 && list.count >= LEAST).then_some(list)
    }

    /// Whether the two are fields of the same elements.
    fn beside(&self, p: &Clean, other: &List) -> bool {
        let [Some((a, from)), Some((b, to))] = [self, other].map(|l| load(p, l.first)) else { return false };
        let same = |l: &List| (l.low, l.count, l.step);
        same(self) == same(other) && a.on == b.on && place(a) == place(b) && (from - to).abs() < self.step
    }

    /// Whether other elements as far apart as these follow behind the last one
    /// (`up`) or stand before the first.
    fn another_behind(&self, p: &Clean, elements: &HashMap<i64, Value>, up: bool) -> bool {
        let near = if up { [0, 1].map(|n| self.low + self.count + n) } else { [2, 1].map(|n| self.low - n) };
        let [Some((a, from)), Some((b, to))] = near.map(|k| load(p, *elements.get(&k)?)) else { return false };
        a.on == b.on && place(a) == place(b) && to - from == self.step
    }

    /// Makes `v` the element for `index`.
    fn load(&self, e: &mut Edit, index: Value, v: Value) {
        let word = |e: &mut Edit, x: i64| e.constant(Scalar::U32, x as u32);
        let mut n = index;
        if self.low != 0 {
            let less = word(e, -self.low);
            n = e.make(Op::IntAdd, Ty::U32, &[n, less], v);
        }
        let last = word(e, self.count - 1);
        n = e.make(Op::UnsignedMin, Ty::U32, &[n, last], v);
        let step = word(e, self.step);
        let mut at = e.make(Op::IntMul, Ty::U32, &[n, step], v);
        let first = *e.p.def(self.first);
        let Op::Access(id) = first.op else { unreachable!("a load") };
        let mut a = Access { field: None, ..*e.p.access(id) };
        if let Address::Bytes(byte) | Address::Element { byte, .. } = &mut a.at {
            if let Some(before) = byte.value {
                at = e.make(Op::IntAdd, Ty::U32, &[before, at], v);
            }
            byte.value = Some(at);
        }
        e.p.accesses.push(a);
        let op = Op::Access(AccessId(e.p.accesses.len() as u32 - 1));
        let uniform = first.uniform && e.p.def(index).uniform;
        e.p.values[v.0 as usize] = Def { op, uniform, ..first };
    }
}

#[cfg(test)]
#[path = "arrays_tests.rs"]
mod tests;
