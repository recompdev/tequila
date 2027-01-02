//! Loads of neighbouring words as one load of up to four. The clean program
//! reads field by field, as its source does; the driver does not join what it
//! is given apart, and finds the view again for each.
//!
//! Each load may have worked out its address for itself: addresses that are the
//! same sum of the same values are one address.
//!
//! Fields of 32 bits of different types are one load too: it has the words, and
//! each field is their bits in its own type. Not what one load has for the whole
//! wave: the driver joins those of all types itself, and where a wider one is in
//! its way it loads more.

use crate::hash::Map as HashMap;

use crate::clean::{
    Access, AccessId, Address, Body, Bound, Class, Clean, Def, Op, Scalar, Shape, Stmt, Ty, Value, What, each_line,
};
use crate::write::dxil::Options;

/// The most components of one load.
const MOST: u32 = 4;

struct Load {
    line: usize,
    v: Value,
    /// Its first component in the element, and how many it has.
    first: u32,
    count: u32,
}

/// Loads that differ in the fixed part of the address alone, with no write
/// between them.
struct Group {
    /// What they have in common: the access with a fixed part of 0, by the
    /// values of the first load.
    of: Access,
    /// The same by number.
    key: Access,
    /// What a component is; of a load of each lane its size alone counts.
    word: Scalar,
    loads: Vec<Load>,
}

pub(super) fn run(p: &mut Clean, _: &Options) -> bool {
    let number = numbers(p);
    let mut changed = false;
    for b in 0..p.bodies.len() as u32 {
        changed |= body(p, Body(b), &number);
    }
    changed
}

/// Values with one number are equal: that of the first one that computes the
/// same.
fn numbers(p: &Clean) -> Vec<Value> {
    let mut number: Vec<Value> = (0..p.values.len() as u32).map(Value).collect();
    let mut first = HashMap::default();
    let mut enter = |number: &mut [Value], v: Value| {
        let d = p.def(v);
        let args = d.args.map(|a| if a == Value::NONE { a } else { number[a.0 as usize] });
        number[v.0 as usize] = *first.entry((d.op, d.ty, args, d.precise)).or_insert(v);
    };
    // These have no line.
    for v in (0..p.values.len() as u32).map(Value) {
        if matches!(p.def(v).op, Op::Constant(_)) {
            enter(&mut number, v);
        }
    }
    each_line(p, p.main, &mut |s| {
        if let Stmt::Let(v) = s
            && p.def(v).op.pure()
            && !matches!(p.def(v).op, Op::Join(_) | Op::Undefined | Op::Access(_))
        {
            enter(&mut number, v);
        }
    });
    number
}

fn body(p: &mut Clean, b: Body, number: &[Value]) -> bool {
    let mut groups: Vec<Group> = Vec::new();
    // From here on no load moves in front of this line.
    let mut open = 0;
    for (line, &s) in p.body(b).iter().enumerate() {
        let (Stmt::Let(v) | Stmt::Do(v)) = s else {
            open = groups.len();
            continue;
        };
        let Op::Access(id) = p.def(v).op else {
            // Of the operations without an access the barriers alone order
            // memory; those are the ones with an effect of their own.
            if matches!(p.def(v).op, Op::GroupBarrier { .. } | Op::DeviceBarrier) {
                open = groups.len();
            }
            continue;
        };
        let a = *p.access(id);
        if matches!(a.what, What::Store { .. } | What::Atomic { .. }) && a.on.is_some() {
            open = groups.len();
            continue;
        }
        let ty = p.ty(v);
        let Some((of, first)) = plain(p, &a, ty) else { continue };
        let load = Load { line, v, first, count: ty.width.into() };
        let word = if ty.scalar.bits() == 32 && !p.def(v).uniform { Scalar::U32 } else { ty.scalar };
        let mut key = of;
        // What a load of an earlier body put in has no number.
        key.each_value_mut(|a| *a = number.get(a.0 as usize).copied().unwrap_or(*a));
        match groups[open..].iter_mut().find(|g| g.key == key && g.word == word) {
            Some(g) => g.loads.push(load),
            None => groups.push(Group { of, key, word, loads: vec![load] }),
        }
    }

    let mut before: Vec<(usize, Stmt)> = Vec::new();
    for g in &mut groups {
        g.loads.sort_by_key(|l| l.first);
        let mut rest = &g.loads[..];
        while let Some(start) = rest.first() {
            let mut end = start.first + start.count;
            let mut taken = 1;
            for l in &rest[1..] {
                let far = end.max(l.first + l.count);
                if l.first > end || far - start.first > MOST {
                    break;
                }
                end = far;
                taken += 1;
            }
            let (one, others) = rest.split_at(taken);
            rest = others;
            if taken > 1 {
                join(p, g, one, end - start.first, &mut before);
            }
        }
    }
    if before.is_empty() {
        return false;
    }
    before.sort_by_key(|&(line, _)| line);
    let old = std::mem::take(&mut p.bodies[b.0 as usize]);
    let mut new = Vec::with_capacity(old.len() + before.len());
    let mut before = before.into_iter().peekable();
    for (line, s) in old.into_iter().enumerate() {
        while let Some((_, s)) = before.next_if(|&(at, _)| at == line) {
            new.push(s);
        }
        new.push(s);
    }
    p.bodies[b.0 as usize] = new;
    true
}

/// What a load of a raw or structured buffer has in common with its
/// neighbours, and its first component. Not one that has to see the writes of
/// others: two such loads may differ.
fn plain(p: &Clean, a: &Access, ty: Ty) -> Option<(Access, u32)> {
    let on = a.on?;
    let r = &p.resources[on.resource.0 as usize];
    let buffer = matches!(r.class, Class::Read | Class::Write) && matches!(r.shape, Shape::Bytes | Shape::Structured { .. });
    let ours = matches!(r.bound, Bound::Held(_));
    if !buffer || ours || a.coherent || !matches!(a.what, What::Load { .. }) {
        return None;
    }
    let mut of = Access { what: What::Load { mask: 1, level: None }, field: None, ..*a };
    let (Address::Bytes(o) | Address::Element { byte: o, .. }) = &mut of.at else { return None };
    let bytes = ty.scalar.bits() / 8;
    let fixed = std::mem::take(&mut o.fixed);
    fixed.is_multiple_of(bytes).then_some((of, fixed / bytes))
}

/// One load of `count` components for all of `loads`, in front of the first
/// line of them; each becomes its part. Loads of one type keep it.
fn join(p: &mut Clean, g: &Group, loads: &[Load], count: u32, before: &mut Vec<(usize, Stmt)>) {
    let start = loads[0].first;
    let top = loads.iter().min_by_key(|l| l.line).expect("a load");
    let own = |l: &Load| p.ty(l.v).scalar;
    let scalar = if loads.iter().all(|l| own(l) == own(top)) { own(top) } else { g.word };
    let mut a = g.of;
    a.what = What::Load { mask: (1 << count) - 1, level: None };
    if let Address::Bytes(o) | Address::Element { byte: o, .. } = &mut a.at {
        o.fixed = start * (g.word.bits() / 8);
    }
    p.accesses.push(a);
    let id = AccessId(p.accesses.len() as u32 - 1);
    let ty = Ty { scalar, width: count as u8 };
    let whole = p.add(Def { op: Op::Access(id), ty, ..*p.def(top.v) });
    before.push((top.line, Stmt::Let(whole)));
    for l in loads {
        let old = *p.def(l.v);
        let one = |op: Op, scalar: Scalar, of: Value| {
            let mut args = [Value::NONE; 4];
            args[0] = of;
            Def { op, ty: Ty::one(scalar), args, ..old }
        };
        let field = |p: &mut Clean, before: &mut Vec<(usize, Stmt)>, n: u32| {
            let part = one(Op::Part((l.first - start + n) as u8), scalar, whole);
            if scalar == old.ty.scalar {
                return part;
            }
            let word = p.add(part);
            before.push((l.line, Stmt::Let(word)));
            one(Op::Bits, old.ty.scalar, word)
        };
        let new = if l.count == 1 {
            field(p, before, 0)
        } else {
            let mut args = [Value::NONE; 4];
            for (n, arg) in (0..l.count).zip(&mut args) {
                let def = field(p, before, n);
                *arg = p.add(def);
                before.push((l.line, Stmt::Let(*arg)));
            }
            Def { op: Op::Vector, args, ..old }
        };
        p.values[l.v.0 as usize] = new;
    }
}

#[cfg(test)]
#[path = "neighbours_tests.rs"]
mod tests;
