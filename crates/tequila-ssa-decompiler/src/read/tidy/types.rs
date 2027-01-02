//! Types of words that only move about. A register has no type, so a program
//! just read passes floats round as integers: a load, a join, a select says
//! `U32` and its reader takes the bits as something else. Here each of them
//! gets the type most of its neighbours use, all the words of one field the
//! same, and the `Bits` between goes away.

use crate::hash::Map as HashMap;

use crate::clean::{
    Access, AccessId, Address, Clean, Def, Kind, Op, Scalar, Shape, Stmt, Ty, Value, What,
};

/// What a type is decided for: component `k` of a value, a join, a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Place {
    Part(Value, u8),
    Join(u32),
    /// Every texel of a resource.
    Texels(u32),
    /// Bytes at a fixed place of a buffer, of one of its elements, or past a
    /// moving address.
    Field { resource: u32, moving: bool, byte: u32 },
}

#[derive(Default)]
struct Votes {
    ids: HashMap<Place, usize>,
    up: Vec<usize>,
    float: Vec<u32>,
    whole: Vec<u32>,
    /// A constant that is a round float and an odd integer goes there.
    looks: Vec<bool>,
}

impl Votes {
    fn id(&mut self, p: Place) -> usize {
        let next = self.up.len();
        let id = *self.ids.entry(p).or_insert(next);
        if id == next {
            self.up.push(next);
            self.float.push(0);
            self.whole.push(0);
            self.looks.push(false);
        }
        self.root(id)
    }

    fn root(&self, mut i: usize) -> usize {
        while self.up[i] != i {
            i = self.up[i];
        }
        i
    }

    fn same(&mut self, a: Place, b: Place) {
        let (a, b) = (self.id(a), self.id(b));
        if a != b {
            self.up[b] = a;
            self.float[a] += self.float[b];
            self.whole[a] = self.whole[a].saturating_add(self.whole[b]);
            self.looks[a] |= self.looks[b];
        }
    }

    fn vote(&mut self, p: Place, s: Scalar, weight: u32) {
        let i = self.id(p);
        match s {
            Scalar::F32 => self.float[i] += weight,
            _ => self.whole[i] = self.whole[i].saturating_add(weight),
        }
    }

    fn of(&mut self, p: Place) -> Scalar {
        let i = self.id(p);
        let looks = self.looks[i] && self.float[i] == self.whole[i];
        if looks || self.float[i] > self.whole[i] { Scalar::F32 } else { Scalar::U32 }
    }

    /// The type that readers and writers ask for, without the look of the
    /// constants: no reason to take an access apart.
    fn asked(&mut self, p: Place) -> Scalar {
        let i = self.id(p);
        if self.float[i] > self.whole[i] { Scalar::F32 } else { Scalar::U32 }
    }
}

/// Whether an operation only moves its operands or a word of memory about, so
/// that their type is no business of its own.
fn only_moves(op: Op) -> bool {
    matches!(op, Op::Join(_) | Op::Access(_) | Op::Vector | Op::Part(_) | Op::Select)
        || matches!(op, Op::FirstLane | Op::LaneAt | Op::LaneSwizzle { .. } | Op::QuadSwizzle(_))
}

fn wide(s: Scalar) -> bool {
    matches!(s, Scalar::U32 | Scalar::I32 | Scalar::F32)
}

/// A value whose type is the neighbours' business.
fn moves(p: &Clean, v: Value) -> bool {
    let d = p.def(v);
    let size = |a: AccessId| matches!(p.access(a).what, What::Size { .. } | What::Lod { .. });
    only_moves(d.op) && wide(d.ty.scalar) && !matches!(d.op, Op::Access(a) if size(a))
}

/// The value a chain of `Bits` starts from.
fn bare(p: &Clean, mut v: Value) -> Value {
    while p.def(v).op == Op::Bits && wide(p.ty(v).scalar) && wide(p.ty(p.def(v).args[0]).scalar) {
        v = p.def(v).args[0];
    }
    v
}

pub fn types(p: &mut Clean) -> bool {
    let mut votes = Votes::default();
    let lines = p.bodies.concat();
    for s in &lines {
        match *s {
            Stmt::Let(v) | Stmt::Do(v) => line(p, v, &mut votes),
            Stmt::Set(j, v) if wide(p.joins[j.0 as usize].scalar) => {
                (0..p.joins[j.0 as usize].width).for_each(|k| given(p, v, k, Place::Join(j.0), &mut votes));
            }
            _ => {}
        }
    }
    if split(p, &mut votes, &lines) {
        return true;
    }
    let mut changed = false;
    for (j, ty) in p.joins.iter_mut().enumerate().filter(|(_, t)| wide(t.scalar)) {
        let s = votes.of(Place::Join(j as u32));
        changed |= ty.scalar != s;
        ty.scalar = s;
    }
    // The type each operand was read as stays what it was; only the values
    // that move words change.
    let old: Vec<Ty> = p.values.iter().map(|d| d.ty).collect();
    for v in (0..p.values.len() as u32).map(Value) {
        if !moves(p, v) {
            continue;
        }
        let d = *p.def(v);
        let mut of = (0..d.ty.width).map(|k| votes.of(Place::Part(v, k)));
        let first = of.next().expect("a value has a part");
        let s = if of.fold(true, |all, s| all & (s == first)) { first } else { Scalar::U32 };
        let s = if matches!(d.op, Op::Part(_)) { p.ty(bare(p, d.args[0])).scalar } else { s };
        changed |= d.ty.scalar != s;
        p.values[v.0 as usize].ty.scalar = s;
    }
    // Parts may stand before their vector in the array.
    for v in 0..p.values.len() {
        if let Op::Part(_) = p.values[v].op {
            p.values[v].args[0] = bare(p, p.values[v].args[0]);
            p.values[v].ty.scalar = p.ty(p.values[v].args[0]).scalar;
        }
    }
    if changed {
        read_again(p, &old);
    }
    changed
}

/// One access to words of different types becomes one per type: fields of a
/// structure that the console read together.
fn split(p: &mut Clean, votes: &mut Votes, lines: &[Stmt]) -> bool {
    let mut extra: HashMap<Value, Vec<Stmt>> = HashMap::default();
    for s in lines {
        let (Stmt::Let(v) | Stmt::Do(v)) = *s else { continue };
        let Op::Access(id) = p.def(v).op else { continue };
        let a = *p.access(id);
        let (data, width) = match a.what {
            What::Load { .. } => (None, p.ty(v).width),
            What::Store { data, .. } if p.def(data).op == Op::Vector => (Some(data), p.ty(data).width),
            _ => continue,
        };
        let on = data.unwrap_or(v);
        let fixed = matches!(a.at, Address::Bytes(_) | Address::Element { .. });
        if !fixed || width == 1 || !wide(p.ty(on).scalar) {
            continue;
        }
        let of: Vec<Scalar> = (0..width).map(|k| votes.asked(Place::Part(on, k))).collect();
        let mut starts: Vec<u8> = (0..width).filter(|&k| k == 0 || of[usize::from(k)] != of[usize::from(k) - 1]).collect();
        if starts.len() == 1 {
            continue;
        }
        starts.push(width);
        let mut made = vec![];
        for w in starts.windows(2) {
            let (from, n) = (w[0], w[1] - w[0]);
            let mut own = a;
            match &mut own.at {
                Address::Bytes(o) | Address::Element { byte: o, .. } => {
                    o.fixed = o.fixed.wrapping_add(4 * u32::from(from));
                }
                _ => {}
            }
            let mask = (1 << n) - 1;
            own.what = match data {
                None => What::Load { mask, level: None },
                Some(d) => {
                    let mut args = [Value::NONE; 4];
                    args[..usize::from(n)].copy_from_slice(&p.def(d).args[usize::from(from)..usize::from(w[1])]);
                    let data = if n == 1 {
                        args[0]
                    } else {
                        let ty = Ty { width: n, ..p.ty(d) };
                        let part = p.add(Def { ty, args, ..*p.def(d) });
                        made.push(Stmt::Let(part));
                        part
                    };
                    What::Store { mask, data }
                }
            };
            p.accesses.push(own);
            let op = Op::Access(AccessId(p.accesses.len() as u32 - 1));
            let ty = if data.is_some() { p.ty(v) } else { Ty { width: n, ..p.ty(v) } };
            let new = p.add(Def { op, ty, ..*p.def(v) });
            made.push(if data.is_some() { Stmt::Do(new) } else { Stmt::Let(new) });
            for d in p.values.iter_mut().filter(|d| data.is_none() && d.args[0] == v) {
                if let Op::Part(k) = d.op
                    && (from..w[1]).contains(&k)
                {
                    (d.op, d.args[0]) = (Op::Part(k - from), new);
                }
            }
        }
        extra.insert(v, made);
    }
    if extra.is_empty() {
        return false;
    }
    for b in &mut p.bodies {
        *b = b
            .iter()
            .flat_map(|s| match s {
                Stmt::Let(v) | Stmt::Do(v) if extra.contains_key(v) => extra[v].clone(),
                s => vec![*s],
            })
            .collect();
    }
    true
}

/// Whether nobody would write these bits as an integer: a float between
/// 2^-20 and 2^21.
fn looks_float(bits: u32) -> bool {
    (107..148).contains(&(bits >> 23 & 255))
}

/// Component `k` of `v` goes to `to`.
fn given(p: &Clean, v: Value, k: u8, to: Place, votes: &mut Votes) {
    let from = bare(p, v);
    if moves(p, from) {
        votes.same(to, Place::Part(from, k));
    } else if let Some(bits) = p.constant(from) {
        if looks_float(bits) {
            let i = votes.id(to);
            votes.looks[i] = true;
        }
    } else if !matches!(p.def(from).op, Op::Undefined | Op::Input(_)) {
        votes.vote(to, p.ty(from).scalar, 1);
    }
}

fn line(p: &Clean, v: Value, votes: &mut Votes) {
    let d = *p.def(v);
    let args = || d.args.into_iter().filter(|&a| a != Value::NONE);
    if let Op::Access(a) = d.op {
        return access(p, v, p.access(a), votes);
    }
    if !moves(p, v) {
        if d.op == Op::Bits {
            return;
        }
        // The operand's type as it stands is what the operation wants.
        for a in args().filter(|&a| wide(p.ty(a).scalar)) {
            let from = bare(p, a);
            if moves(p, from) {
                (0..p.ty(from).width).for_each(|k| votes.vote(Place::Part(from, k), p.ty(a).scalar, 1));
            }
        }
        return;
    }
    match d.op {
        Op::Join(j) => (0..d.ty.width).for_each(|k| votes.same(Place::Part(v, k), Place::Join(j.0))),
        Op::Part(k) => given(p, d.args[0], k, Place::Part(v, 0), votes),
        Op::Vector => args().zip(0..).for_each(|(a, k)| given(p, a, 0, Place::Part(v, k), votes)),
        Op::Select => {
            for k in 0..d.ty.width {
                given(p, d.args[1], k, Place::Part(v, k), votes);
                given(p, d.args[2], k, Place::Part(v, k), votes);
            }
        }
        _ => (0..d.ty.width).for_each(|k| given(p, d.args[0], k, Place::Part(v, k), votes)),
    }
}

/// The place in memory of component `k` of an access.
fn place(p: &Clean, a: &Access, k: u8) -> Option<Place> {
    let resource = a.on?.resource.0;
    if matches!(p.resources[resource as usize].shape, Shape::Sampler { .. }) {
        return None;
    }
    Some(match a.at {
        Address::Texel(_) | Address::Whole => Place::Texels(resource),
        Address::Bytes(o) | Address::Element { byte: o, .. } => {
            Place::Field { resource, moving: o.value.is_some(), byte: o.fixed.wrapping_add(4 * u32::from(k)) }
        }
    })
}

/// An access without what it stores, and that: the same value can be the place
/// it goes to, and is then read in two ways.
fn without_data(mut a: Access) -> (Access, Option<Value>) {
    let data = match &mut a.what {
        What::Store { data, .. } => Some(std::mem::replace(data, Value::NONE)),
        _ => None,
    };
    (a, data)
}

fn access(p: &Clean, v: Value, a: &Access, votes: &mut Votes) {
    // Group memory: a word at a fixed place is one field.
    let at = |k: u8| match (a.on, a.at) {
        (None, Address::Bytes(o)) => {
            Some(Place::Field { resource: u32::MAX, moving: o.value.is_some(), byte: o.fixed + 4 * u32::from(k) })
        }
        _ => place(p, a, k),
    };
    let own = p.ty(v);
    match a.what {
        What::Load { .. } | What::Sample { .. } | What::Gather { .. } if wide(own.scalar) => {
            for k in 0..own.width {
                if let Some(at) = at(k) {
                    votes.same(Place::Part(v, k), at);
                }
                if matches!(a.what, What::Sample { .. }) {
                    votes.vote(Place::Part(v, k), Scalar::F32, 1);
                }
            }
        }
        What::Store { data, .. } if wide(p.ty(data).scalar) => {
            for k in 0..p.ty(data).width {
                if let Some(at) = at(k) {
                    given(p, data, k, at, votes);
                }
            }
        }
        What::Atomic { data, against, .. } => {
            for k in 0..own.width {
                let place = at(k).unwrap_or(Place::Part(v, k));
                votes.same(Place::Part(v, k), place);
                votes.vote(place, Scalar::U32, 1 << 20);
                for x in [Some(data), against].into_iter().flatten() {
                    let x = bare(p, x);
                    if moves(p, x) {
                        votes.vote(Place::Part(x, k), Scalar::U32, 1);
                    }
                }
            }
        }
        _ => {}
    }
    // Addresses are read as what they are.
    let mut others = vec![];
    without_data(*a).0.each_value(|x| others.push(x));
    for x in others.into_iter().filter(|&x| x != Value::NONE) {
        let from = bare(p, x);
        if moves(p, from) && wide(p.ty(x).scalar) {
            votes.vote(Place::Part(from, 0), p.ty(x).scalar, 1);
        }
    }
}

/// Puts `Bits` where an operand is no longer of the type its reader takes, and
/// takes it away where it is.
fn read_again(p: &mut Clean, old: &[Ty]) {
    for b in 0..p.bodies.len() {
        let lines = std::mem::take(&mut p.bodies[b]);
        let mut out = Vec::with_capacity(lines.len());
        let mut known: HashMap<(Value, Scalar), Value> = HashMap::default();
        for s in lines {
            let mut read = |p: &mut Clean, v: Value, want: Scalar, out: &mut Vec<Stmt>| {
                let from = bare(p, v);
                let ty = p.ty(from);
                if ty.scalar == want || !wide(want) || !wide(ty.scalar) {
                    return if wide(want) && wide(ty.scalar) { from } else { v };
                }
                if let Op::Constant(bits) = p.def(from).op {
                    return p.add(Def { op: Op::Constant(bits), ty: Ty::one(want), ..*p.def(from) });
                }
                *known.entry((from, want)).or_insert_with(|| {
                    let mut args = [Value::NONE; 4];
                    args[0] = from;
                    let place = p.def(from).place;
                    let r = p.add(Def { op: Op::Bits, ty: Ty { scalar: want, ..ty }, args, uniform: p.def(from).uniform, precise: false, place });
                    out.push(Stmt::Let(r));
                    r
                })
            };
            let s = match s {
                Stmt::Set(j, v) => {
                    let want = p.joins[j.0 as usize].scalar;
                    Stmt::Set(j, read(p, v, want, &mut out))
                }
                Stmt::Let(v) | Stmt::Do(v) => {
                    let mut d = *p.def(v);
                    let own = matches!(d.op, Op::Vector | Op::Select | Op::FirstLane | Op::LaneAt)
                        || matches!(d.op, Op::LaneSwizzle { .. } | Op::QuadSwizzle(_) | Op::Part(_));
                    let takes = d.op.info().takes;
                    for (k, a) in d.args.iter_mut().enumerate().filter(|(_, a)| **a != Value::NONE) {
                        let kind = takes.get(k).copied().unwrap_or(Kind::Result);
                        let want = match kind {
                            Kind::Result if own => d.ty.scalar,
                            Kind::Any => continue,
                            _ => old.get(a.0 as usize).map_or(p.ty(*a).scalar, |t| t.scalar),
                        };
                        *a = read(p, *a, want, &mut out);
                    }
                    if d.op == Op::Bits && wide(d.ty.scalar) {
                        // From whatever it starts from.
                        d.args[0] = bare(p, d.args[0]);
                    }
                    if let Op::Access(id) = d.op {
                        let (mut a, data) = without_data(*p.access(id));
                        a.each_value_mut(|x| {
                            if *x != Value::NONE {
                                *x = read(p, *x, old[x.0 as usize].scalar, &mut out);
                            }
                        });
                        if let (What::Store { data: to, .. }, Some(x)) = (&mut a.what, data) {
                            // What is stored keeps the type found for it.
                            let want = p.ty(bare(p, x)).scalar;
                            *to = read(p, x, want, &mut out);
                        }
                        p.accesses[id.0 as usize] = a;
                    }
                    p.values[v.0 as usize] = d;
                    s
                }
                s => s,
            };
            out.push(s);
        }
        p.bodies[b] = out;
    }
}
