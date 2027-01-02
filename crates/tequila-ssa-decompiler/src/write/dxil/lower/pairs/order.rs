// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! Whether lanes that do not run a line together may see it: a line that reads
//! what another one stores. The console runs each line for 64 lanes at once.

use crate::clean::{AccessId, Address, Atomic, Body, Class, Clean, Input, Offset, Op, ResourceId, Shape, Stage, Stmt, Value, What};
use super::plan::{Plan, each_line_of};
use crate::uniform::plainly;

/// What a line does to memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Does {
    Read,
    Store,
    /// Of one kind they give the same in any order, but for who gets which.
    Atomic(Atomic),
}

/// Which bytes, as the first and the one behind the last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bytes {
    Any,
    /// Of the resource.
    Named(u32, u32),
    /// Of an element, whichever it is.
    OfElement(u32, u32),
}

impl Bytes {
    fn apart(self, other: Self) -> bool {
        match (self, other) {
            (Bytes::Named(a, b), Bytes::Named(c, d)) | (Bytes::OfElement(a, b), Bytes::OfElement(c, d)) => b <= c || d <= a,
            _ => false,
        }
    }
}

/// Some memory touched since the group last met.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Touched {
    /// `None`: group memory.
    on: Option<ResourceId>,
    does: Does,
    /// The line that stores.
    line: Option<Value>,
    bytes: Bytes,
    /// Words of our own in group memory, by their first byte.
    ours: Option<u32>,
}

impl Touched {
    /// Whether others may look for it outside of group memory.
    pub fn stored_outside(&self) -> bool {
        self.on.is_some() && self.does != Does::Read
    }
}

/// Which pairs of lines count.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Ask {
    /// A read behind a store, as `wave::size` asks for more than one wave: the
    /// author had no promise of any order the other way round.
    StoreThenRead,
    /// Both ways: the group was one wave, and its meetings may be gone from
    /// the program; or the two halves would run a body one after the other.
    Both,
}

pub(super) struct Order<'a> {
    pub p: &'a Clean,
    ask: Ask,
    /// Of the resources each thread touches at its own place alone, the place.
    own: Vec<Option<Address>>,
    /// What the whole group has the same of, where that is asked for.
    plan: Option<Plan>,
    /// The accesses from this one on are ours, with which the halves of a wave
    /// answer each other.
    title: usize,
}

impl<'a> Order<'a> {
    pub fn new(p: &'a Clean, ask: Ask) -> Self {
        Order { p, ask, own: own(p), plan: None, title: p.accesses.len() }
    }

    /// The same, by what the whole group does alike: it goes one way of two, and
    /// meets in a loop it leaves together. Both ways in a larger group too: the
    /// halves of one of its waves were in step, whatever the other waves did.
    pub fn by(p: &'a Clean, plan: Plan) -> Self {
        Order { plan: Some(plan), ..Self::new(p, Ask::Both) }
    }

    /// The same of a program in waves that meet: the title's accesses are the
    /// first `title`.
    pub fn of_meeting(p: &'a Clean, plan: Plan, title: usize) -> Self {
        Order { title, ..Self::by(p, plan) }
    }

    pub fn into_plan(self) -> Plan {
        self.plan.expect("the order of a program that meets has one")
    }

    /// Whether some line of the program needs the lanes in step.
    pub fn counts(&self) -> bool {
        self.walk(self.p.main, &mut Vec::new(), true)
    }

    /// Whether it shows when one half of the wave runs all these lines before
    /// the other half does.
    pub fn counts_apart(&self, lines: &[Stmt]) -> bool {
        let mut touched: Vec<Touched> = Vec::new();
        for &s in lines {
            each_line_of(self.p, s, &mut |s| {
                if let Stmt::Let(v) | Stmt::Do(v) = s
                    && let Op::Access(a) = self.p.def(v).op
                    && let Some(now) = self.touches(a, v)
                    && !touched.contains(&now)
                {
                    touched.push(now);
                }
            });
        }
        touched.iter().any(|&a| touched.iter().any(|&b| self.collide(a, b)))
    }

    pub fn plan(&self) -> &Plan {
        self.plan.as_ref().expect("the order of a program that meets has one")
    }

    /// Whether `s`, a branch or a loop, is right without a meeting in it.
    pub fn in_step(&self, s: Stmt) -> bool {
        !self.line(s, &mut Vec::new(), false)
    }

    /// `all`: every lane of the group comes by this body.
    fn walk(&self, b: Body, touched: &mut Vec<Touched>, all: bool) -> bool {
        self.p.body(b).iter().any(|&s| self.line(s, touched, all))
    }

    fn line(&self, s: Stmt, touched: &mut Vec<Touched>, all: bool) -> bool {
        match s {
            Stmt::Let(v) | Stmt::Do(v) => match self.p.def(v).op {
                Op::GroupBarrier { meets: true } if all => touched.clear(),
                Op::Access(a) => {
                    let Some(now) = self.touches(a, v) else { return false };
                    if touched.iter().any(|&before| self.collide(before, now)) {
                        return true;
                    }
                    if !touched.contains(&now) {
                        touched.push(now);
                    }
                }
                _ => {}
            },
            Stmt::If { when, then, other } => {
                let one = self.plan.as_ref().is_some_and(|plan| plan.one[when.0 as usize]);
                if self.ask == Ask::Both && !one {
                    return self.walk(then, touched, false) || self.walk(other, touched, false);
                }
                let mut o = touched.clone();
                // No lane goes one way while another goes the other.
                if self.walk(then, touched, all && one) || self.walk(other, &mut o, all && one) {
                    return true;
                }
                o.retain(|t| !touched.contains(t));
                touched.append(&mut o);
            }
            // Twice: a turn reads what the one before it wrote.
            Stmt::Loop { name, body } => {
                let step = self.plan.as_ref().is_some_and(|plan| !plan.wide[name.0 as usize]);
                return (0..2).any(|_| self.walk(body, touched, all && step));
            }
            _ => {}
        }
        false
    }

    pub fn touches(&self, id: AccessId, v: Value) -> Option<Touched> {
        let a = self.p.access(id);
        let on = a.on.map(|b| b.resource);
        if on.is_some_and(|r| self.p.resources[r.0 as usize].class != Class::Write) {
            return None;
        }
        let does = match a.what {
            What::Size { .. } => return None,
            What::Store { .. } => Does::Store,
            What::Atomic { op, .. } => Does::Atomic(op),
            _ => Does::Read,
        };
        let size = {
            let ty = if let What::Store { data, .. } | What::Atomic { data, .. } = a.what { self.p.ty(data) } else { self.p.ty(v) };
            u32::from(ty.width) * ty.scalar.bits() / 8
        };
        let bytes = match (self.plan.is_some(), a.at) {
            (true, Address::Bytes(Offset { value: None, fixed })) => Bytes::Named(fixed, fixed.saturating_add(size)),
            (true, Address::Element { byte: Offset { value: None, fixed }, .. })
                if on.is_some_and(|r| matches!(self.p.resources[r.0 as usize].shape, Shape::Structured { stride } if fixed.saturating_add(size) <= stride)) =>
            {
                Bytes::OfElement(fixed, fixed + size)
            }
            _ => Bytes::Any,
        };
        let ours = match a.at {
            Address::Bytes(at) if id.0 as usize >= self.title => Some(at.fixed),
            _ => None,
        };
        Some(Touched { on, does, line: (does == Does::Store).then_some(v), bytes, ours })
    }

    pub fn collide(&self, before: Touched, now: Touched) -> bool {
        use Does::*;
        if before.ours.is_some() || now.ours.is_some() {
            // A half writes its own word, and reads what the other wrote.
            return before.ours == now.ours && before.does != now.does;
        }
        if before.on == now.on && before.bytes.apart(now.bytes) {
            return false;
        }
        let order = match (before.does, now.does) {
            (Atomic(a), Atomic(b)) => a != b && self.ask == Ask::Both,
            (Read, Read) => false,
            // The later line's stays. One line stores for all lanes at once.
            (Store, Store) => self.plan.is_some() && before.on == now.on && before.line != now.line,
            (Store | Atomic(_), Read) | (Store, Atomic(_)) => true,
            // Of one resource: a meeting that is gone from the program stood
            // between lines the author knew to share something.
            (Read, _) | (Atomic(_), Store) => self.ask == Ask::Both && before.on == now.on,
        };
        order && self.meet(before.on, now.on)
    }

    /// Whether the two may name the same bytes from different lanes. Two views
    /// may show the same memory, but not as another kind of thing.
    fn meet(&self, a: Option<ResourceId>, b: Option<ResourceId>) -> bool {
        match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) if a == b => self.own[a.0 as usize].is_none(),
            (Some(a), Some(b)) => kind(self.p, a) == kind(self.p, b) && !(self.plan.is_some() && self.one_texel(a, b)),
            _ => false,
        }
    }

    /// Whether each thread touches the same texel of both and no other. Two
    /// views of one texture then show it the same bytes, two of different parts
    /// of it never. Not of slices: the views may begin at different ones.
    fn one_texel(&self, a: ResourceId, b: ResourceId) -> bool {
        let flat = |r: ResourceId| matches!(self.p.resources[r.0 as usize].shape, Shape::Texture2D { array: false, .. });
        let (Some(Address::Texel(x)), Some(Address::Texel(y))) = (self.own[a.0 as usize], self.own[b.0 as usize]) else {
            return false;
        };
        let same = |v: Option<Value>, w: Option<Value>| match (v, w) {
            (Some(v), Some(w)) => v == w || matches!(self.p.def(v).op, Op::Input(_)) && self.p.def(v).op == self.p.def(w).op,
            (v, w) => v == w,
        };
        flat(a) && flat(b) && x.into_iter().zip(y).all(|(v, w)| same(v, w))
    }
}

/// What two views of may be the same memory.
pub(super) fn kind(p: &Clean, r: ResourceId) -> u8 {
    match p.resources[r.0 as usize].shape {
        Shape::Texture1D { .. } => 1,
        Shape::Texture2D { .. } | Shape::Cube { .. } => 2,
        Shape::Texture3D => 3,
        _ => 0,
    }
}

/// For each resource the place all its accesses are at, where it is one that is
/// another one in each thread.
fn own(p: &Clean) -> Vec<Option<Address>> {
    let mut place: Vec<Option<Address>> = vec![None; p.resources.len()];
    let mut own = vec![true; p.resources.len()];
    for a in &p.accesses {
        let Some(on) = a.on else { continue };
        let n = on.resource.0 as usize;
        // Of an element, whatever of it: another thread has another one.
        let at = match a.at {
            Address::Element { index, .. } => Address::Element { index, byte: Default::default() },
            at => at,
        };
        own[n] &= on.index.is_none() && *place[n].get_or_insert(at) == at;
    }
    place.into_iter().zip(own).map(|(at, own)| at.filter(|&at| own && of_one_thread(p, at))).collect()
}

fn of_one_thread(p: &Clean, at: Address) -> bool {
    let Stage::Compute { threads } = p.stage else { return false };
    let mut left: Vec<u8> = (0..3).filter(|&c| threads[c as usize] > 1).collect();
    let mut numbers = |v: Value| match p.def(v).op {
        Op::Input(Input::GroupIndex) => left.clear(),
        Op::Input(Input::DispatchThread(c) | Input::ThreadInGroup(c)) => left.retain(|&k| k != c),
        _ => {}
    };
    // A number that is the same for all may be added.
    let mut ask = |v: Value| match *p.def(v) {
        crate::clean::Def { op: Op::IntAdd, args: [a, b, ..], .. } if plainly(p, b) => numbers(a),
        crate::clean::Def { op: Op::IntAdd, args: [a, b, ..], .. } if plainly(p, a) => numbers(b),
        _ => numbers(v),
    };
    match at {
        Address::Element { index, .. } => ask(index),
        Address::Texel(at) => at.iter().flatten().for_each(|&v| ask(v)),
        _ => return false,
    }
    left.is_empty()
}
