// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! Fog in a light that moves, with less of the pattern of the texels that wait: an
//! option of the player's, and another picture.
//!
//! The fog is marched for one texel of each two by two a picture, and a pattern
//! that comes back every fourth picture says which. The title's step that puts
//! the fog together gives that texel a part of the new light, and leaves the other
//! three on what they had. In a light that stands this is right. In one that moves
//! the marched texel is ahead of its three neighbours, and as the pattern has a
//! period of four texels, so has the fog: the lattice in the beam of a car.
//!
//! Here the other three take their part too, as large as the marched texel's, from
//! the average that the title makes for them anyway of the new light around. But
//! only where the light did change. An average is softer than what was there, so in
//! a light that stands they keep what they had, as before. Whether it changed is
//! asked at the marched texels, where the new light can be held against the old one
//! of the same place: a change is there where the mean of these differences over
//! the title's seventeen neighbours stands out of their scatter. An edge that
//! stands, however sharp, makes no difference at any of them; noise makes some of
//! either sign.
//!
//! What it costs: a sample of the old fog and a load of the motion for each cell
//! while the group's memory is filled, a word more for a cell there, a load of it
//! and two sums for a neighbour. All is by the title's own weights, and no texture
//! is read that the program did not read.
//!
//! The form, and what the row takes of it:
//! - the fill: where the new light and the number of the marched texel are loaded
//!   at one place and stored to the group's memory, the light by the exposure;
//! - the sums: where the light of a neighbour is added by `1 / (2 d² + 1)`, for
//!   the mean and the scatter that bound the old light, with the count of them;
//! - the weight of the old light: `1 - 1 / n` for the marched texel and 1 for the
//!   others. That 1 is what changes.
//!
//! The views have their numbers from the file of these programs, so no other gets
//! the row.

use tequila_ssa_decompiler::clean::{
    Access, AccessId, Address, Binding, Bound, Class, Clean, Compare, Def, Filter, Join, Level, Offset, Op, Sampling, Scalar, Stmt, Ty, Value,
    What, Wrap,
};
use tequila_ssa_decompiler::edit::{Edit, each_line};

/// The numbers of the views in the file of these programs: which texel of a cell
/// was marched, its light, how the picture moved there, the fog of before.
const MARCHED: u32 = 266;
const LIGHT: u32 = 310;
const MOTION: u32 = 314;
const BEFORE: u32 = 340;
/// The exposure of the new light, and what brings the old light to it.
const EXPOSURE: u32 = 90;
const CHANGE: u32 = 91;
/// The view's constants, and in them the size of a texel of the fog.
const VIEW: u32 = 11;
const TEXEL: [u32; 2] = [432, 436];

/// Red, green and blue in the brightness that the title asks its own question by.
const BRIGHT: [f32; 3] = [0.2125, 0.7154, 0.0721];
/// The mean difference counts from this many times the scatter on, and in full
/// from one time more.
const FROM: f32 = 0.75;
/// The least scatter, as a part of the light: what stands to a rounding stands.
const LEAST: f32 = 0.005;

/// Bytes a cell has in the title's two blocks of the group's memory, how many
/// cells there are, and the second block's start. The third is behind them.
const CELL: u32 = 16;
const CELLS: u32 = 64;
const SECOND: u32 = CELLS * CELL;
const THIRD: u32 = 2 * SECOND;
/// The cell of a thread stands two rows and two columns into the memory.
const OWN: u32 = 18;

/// Where the marched texel of a cell stands in it, by its number: the start of
/// the title's table.
const PLACES: [u32; 8] = [0, 0, 1, 0, 1, 1, 0, 1];

/// The new light of a cell, when it is put into the group's memory.
struct Fill {
    /// The store that this goes in front of, the last of the light's.
    before: Value,
    cell: Value,
    at: [Value; 2],
    marched: Value,
    light: [Value; 3],
}

/// Where a neighbour is added.
struct Sum {
    /// The line that adds to the count.
    line: (Join, Value),
    weight: Value,
    cell: Value,
}

/// What the whole program has once.
struct Form {
    fill: Fill,
    sums: Vec<Sum>,
    count: Join,
    light: [Join; 3],
    motion: Binding,
    old: Binding,
    linear: Binding,
    texel: [AccessId; 2],
    change: AccessId,
    /// The weight of the old light, and the `1 / n` in it.
    weight: Value,
    part: Value,
}

/// How many places a neighbour is added in: the loop has two turns in one, and each
/// asks about the depth in two ways.
const SUMS: usize = 4;

fn access(p: &Clean, v: Value) -> Option<&Access> {
    if let Op::Access(a) = p.def(v).op { Some(p.access(a)) } else { None }
}

/// Whether `on` is the one with this number of its class.
fn is(p: &Clean, on: Option<Binding>, class: Class, register: u32) -> bool {
    on.is_some_and(|b| {
        let r = &p.resources[b.resource.0 as usize];
        b.index.is_none() && r.class == class && r.register == Some(register)
    })
}

/// The one view with the number `register`.
fn view(p: &Clean, register: u32) -> Option<Binding> {
    let mut all = p.accesses.iter().filter_map(|a| a.on).filter(|&b| is(p, Some(b), Class::Read, register));
    let first = all.next()?;
    all.all(|b| b == first).then_some(first)
}

/// Both orders of the two operands.
fn either_way(p: &Clean, v: Value, op: Op) -> Option<[(Value, Value); 2]> {
    let d = p.def(v);
    (d.op == op).then_some([(d.args[0], d.args[1]), (d.args[1], d.args[0])])
}

/// What `op` puts to the constant `bits`.
fn with(p: &Clean, v: Value, op: Op, bits: u32) -> Option<Value> {
    either_way(p, v, op)?.into_iter().find_map(|(k, x)| (p.constant(k) == Some(bits)).then_some(x))
}

/// The number of a cell, where `v` is where its bytes start in the second block,
/// `more` cells on.
fn cell(p: &Clean, v: Value, more: u32) -> Option<Value> {
    let start = with(p, v, Op::IntAdd, SECOND + more * CELL)?;
    let d = p.def(start);
    (d.op == Op::ShiftLeft && p.constant(d.args[1]) == Some(CELL.ilog2())).then_some(d.args[0])
}

/// The bytes of the group's memory, where `a` is of it.
fn group(a: &Access) -> Option<(Value, u32)> {
    match (a.on, a.at) {
        (None, Address::Bytes(Offset { value: Some(v), fixed })) => Some((v, fixed)),
        _ => None,
    }
}

/// The place of the texel, where `v` is a component of a load of the view with this
/// number: which component.
fn texel(p: &Clean, v: Value, register: u32) -> Option<([Value; 2], u8)> {
    let d = p.def(v);
    let Op::Part(n) = d.op else { return None };
    let a = access(p, d.args[0])?;
    match (a.at, a.what) {
        (Address::Texel([Some(x), Some(y), None, None]), What::Load { mask: 3 | 7, .. }) if is(p, a.on, Class::Read, register) => Some(([x, y], n)),
        _ => None,
    }
}

/// The new light by its exposure: the channel, and where it was loaded.
fn exposed(p: &Clean, v: Value) -> Option<([Value; 2], u8)> {
    either_way(p, v, Op::FloatMulZero)?.into_iter().find_map(|(by, light)| {
        let by = access(p, by).is_some_and(|a| is(p, a.on, Class::Read, EXPOSURE));
        if by { texel(p, light, LIGHT) } else { None }
    })
}

fn fill(p: &Clean, lines: &[Stmt]) -> Option<Fill> {
    let mut light = [None; 3];
    let mut marched = None;
    let mut last = None;
    for line in lines {
        let Stmt::Do(v) = *line else { continue };
        let Some(a) = access(p, v) else { continue };
        let (What::Store { data, .. }, Some((start, fixed))) = (a.what, group(a)) else { continue };
        let Some(cell) = cell(p, start, 0) else { continue };
        if let Some((at, channel)) = exposed(p, data) {
            if fixed != u32::from(channel) * 4 {
                return None;
            }
            light[usize::from(channel)] = Some((data, at, cell));
            last = Some(v);
        } else if let (12, Some((at, 0))) = (fixed, texel(p, data, MARCHED)) {
            marched = Some((data, at, cell));
        }
    }
    let ([Some(r), Some(g), Some(b)], Some(marched)) = (light, marched) else { return None };
    let one_place = [g, b, marched].iter().all(|x| (x.1, x.2) == (r.1, r.2));
    one_place.then_some(Fill { before: last?, cell: r.2, at: r.1, marched: marched.0, light: [r.0, g.0, b.0] })
}

/// `1 / (2 d² + 1)`.
fn is_weight(p: &Clean, v: Value) -> bool {
    let d = p.def(v);
    if d.op != Op::Reciprocal {
        return false;
    }
    let below = p.def(d.args[0]);
    below.op == Op::Fused && [1, 2].map(|n| p.constant(below.args[n])) == [2f32, 1f32].map(|k| Some(k.to_bits()))
}

/// The neighbour that a body adds: the sum, the joins of its light and its count.
fn sum(p: &Clean, lines: &[Stmt]) -> Option<(Sum, [Join; 3], Join)> {
    let sets = || lines.iter().filter_map(|s| if let Stmt::Set(j, v) = *s { Some((j, v)) } else { None });
    let adds = |j: Join, v: Value| p.def(v).op == Op::Join(j);
    let (count, more, weight) = sets().find_map(|(j, v)| {
        let (weight, _) = either_way(p, v, Op::FloatAdd)?.into_iter().find(|&(w, old)| is_weight(p, w) && adds(j, old))?;
        Some((j, v, weight))
    })?;
    let mut light = [None; 3];
    let mut from = None;
    for (j, v) in sets() {
        let d = p.def(v);
        if d.op != Op::Fused || !adds(j, d.args[2]) {
            continue;
        }
        let Some(of) = [(0, 1), (1, 0)].into_iter().find_map(|(w, of)| (d.args[w] == weight).then_some(d.args[of])) else { continue };
        let Some((start, fixed @ (0 | 4 | 8))) = access(p, of).and_then(group) else { continue };
        let Some(cell) = cell(p, start, OWN) else { continue };
        if *from.get_or_insert(cell) != cell || light[fixed as usize / 4].replace(j).is_some() {
            return None;
        }
    }
    let [Some(r), Some(g), Some(b)] = light else { return None };
    Some((Sum { line: (count, more), weight, cell: from? }, [r, g, b], count))
}

/// The `1 / n`, where `v` is the weight of the old light: 1 for all but the
/// marched texel, which has `1 - 1 / n`.
fn weight(p: &Clean, v: Value) -> Option<Value> {
    let d = p.def(v);
    if d.op != Op::Select || p.constant(d.args[2]) != Some(1f32.to_bits()) {
        return None;
    }
    let minus = p.def(with(p, d.args[1], Op::FloatAdd, 1f32.to_bits())?);
    if minus.op != Op::FloatNeg || p.def(minus.args[0]).op != Op::ReciprocalInteger {
        return None;
    }
    let n = p.def(minus.args[0]).args[0];
    (p.def(n).op == Op::SignedToFloat).then_some(minus.args[0])
}

/// A linear sampler that stops at the picture's edge.
fn linear(p: &Clean) -> Option<Binding> {
    let fits = |b: &Binding| {
        let Bound::Fixed(s) = p.resources[b.resource.0 as usize].bound else { return false };
        [s.min, s.mag] == [Filter::Linear; 2] && s.wrap[..2] == [Wrap::Clamp; 2]
    };
    p.accesses.iter().filter_map(|a| a.sampling()).map(|s| s.sampler).find(fits)
}

/// The first load of the four bytes at `fixed` of the one with this number.
fn loaded(p: &Clean, class: Class, register: u32, fixed: u32) -> Option<AccessId> {
    let place = Offset { value: None, fixed };
    let fits = |a: &Access| {
        let at = match a.at {
            Address::Bytes(o) => o == place,
            Address::Element { index, byte } => p.constant(index) == Some(0) && byte == place,
            _ => false,
        };
        at && a.what == What::Load { mask: 1, level: None } && is(p, a.on, class, register)
    };
    p.accesses.iter().position(fits).map(|n| AccessId(n as u32))
}

fn table_starts(p: &Clean) -> bool {
    p.resources.iter().any(|r| matches!(&r.bound, Bound::Held(words) if words.starts_with(&PLACES)))
}

/// The only one.
fn one<T>(mut all: impl Iterator<Item = T>) -> Option<T> {
    let first = all.next();
    if all.next().is_some() { None } else { first }
}

fn form(p: &Clean) -> Option<Form> {
    if p.group_bytes != THIRD || !table_starts(p) {
        return None;
    }
    let fill = one(p.bodies.iter().filter_map(|b| fill(p, b)))?;
    let found: Vec<_> = p.bodies.iter().filter_map(|b| sum(p, b)).collect();
    let (light, count) = (found.first()?.1, found.first()?.2);
    if found.len() != SUMS || found.iter().any(|f| (f.1, f.2) != (light, count)) {
        return None;
    }
    let lines = || p.bodies.iter().flatten();
    let (weight, part) = one(lines().filter_map(|s| if let Stmt::Let(v) = *s { Some((v, weight(p, v)?)) } else { None }))?;
    // The count starts once, at nothing.
    one(lines().filter(|s| matches!(**s, Stmt::Set(j, v) if j == count && p.constant(v) == Some(0))))?;
    Some(Form {
        fill,
        sums: found.into_iter().map(|f| f.0).collect(),
        count,
        light,
        motion: view(p, MOTION)?,
        old: view(p, BEFORE)?,
        linear: linear(p)?,
        texel: [loaded(p, Class::Constants, VIEW, TEXEL[0])?, loaded(p, Class::Constants, VIEW, TEXEL[1])?],
        change: loaded(p, Class::Read, CHANGE, 0)?,
        weight,
        part,
    })
}

/// Writes lines that stand for the instruction of one line.
struct Lines<'a, 'b> {
    e: &'a mut Edit<'b>,
    for_: Value,
}

impl Lines<'_, '_> {
    fn f(&mut self, op: Op, args: &[Value]) -> Value {
        self.e.make(op, Ty::F32, args, self.for_)
    }

    fn u(&mut self, op: Op, args: &[Value]) -> Value {
        self.e.make(op, Ty::U32, args, self.for_)
    }

    fn k(&mut self, x: f32) -> Value {
        self.e.constant(Scalar::F32, x.to_bits())
    }

    fn n(&mut self, n: u32) -> Value {
        self.e.constant(Scalar::U32, n)
    }

    fn def(&self, op: Op, ty: Ty, uniform: bool) -> Def {
        Def { op, ty, args: [Value::NONE; 4], uniform, precise: false, place: self.e.p.def(self.for_).place }
    }

    fn access(&mut self, a: Access, ty: Ty, uniform: bool) -> Def {
        self.e.p.accesses.push(a);
        self.def(Op::Access(AccessId(self.e.p.accesses.len() as u32 - 1)), ty, uniform)
    }

    fn load(&mut self, a: Access, ty: Ty, uniform: bool) -> Value {
        let d = self.access(a, ty, uniform);
        self.e.effect(d)
    }

    /// Loads what the title loads elsewhere for all lanes.
    fn again(&mut self, a: AccessId) -> Value {
        let a = *self.e.p.access(a);
        self.load(a, Ty::F32, true)
    }

    fn part(&mut self, v: Value, n: u8) -> Value {
        self.f(Op::Part(n), &[v])
    }

    fn join(&mut self, j: Join) -> Value {
        let d = self.def(Op::Join(j), Ty::F32, false);
        self.e.effect(d)
    }

    fn bright(&mut self, rgb: [Value; 3]) -> Value {
        let k = BRIGHT.map(|k| self.k(k));
        let x = self.f(Op::FloatMul, &[k[0], rgb[0]]);
        let x = self.f(Op::Fused, &[k[1], rgb[1], x]);
        self.f(Op::Fused, &[k[2], rgb[2], x])
    }

    /// Where the third block has the word of a cell, `more` cells on.
    fn third(&mut self, cell: Value, more: u32) -> Address {
        let two = self.n(2);
        let value = Some(self.u(Op::ShiftLeft, &[cell, two]));
        Address::Bytes(Offset { value, fixed: THIRD + more * 4 })
    }

    /// The new light of a cell less the old one of the same place.
    fn difference(&mut self, f: &Form) {
        let fill = &f.fill;
        let (one, half, zero) = (self.n(1), self.k(0.5), self.k(0.0));
        let number = self.u(Op::FloatToUnsigned, &[fill.marched]);
        // Where it stands in the cell, as the start of the title's table has it.
        let down = self.u(Op::ShiftRight, &[number, one]);
        let across = self.u(Op::Xor, &[number, down]);
        let across = self.u(Op::And, &[one, across]);
        let at = Address::Texel([Some(fill.at[0]), Some(fill.at[1]), None, None]);
        let plain = |on, at, what| Access { on, at, what, field: None, coherent: false };
        let moved = self.load(plain(Some(f.motion), at, What::Load { mask: 3, level: None }), Ty::of(Scalar::F32, 2), false);
        let mut place = [across, down];
        let inside = [0, 1].map(|n| {
            let start = self.u(Op::ShiftLeft, &[fill.at[n], one]);
            let x = self.u(Op::IntAdd, &[start, place[n]]);
            let x = self.f(Op::SignedToFloat, &[x]);
            let x = self.f(Op::FloatAdd, &[half, x]);
            let (size, by) = (self.again(f.texel[n]), self.part(moved, n as u8));
            place[n] = self.f(Op::Fused, &[size, x, by]);
            let kept = self.f(Op::Saturate, &[place[n]]);
            self.e.make(Op::Compare(Compare::FloatEq), Ty::BOOL, &[place[n], kept], self.for_)
        });
        let inside = self.e.make(Op::BoolAnd, Ty::BOOL, &inside, self.for_);
        let how = Sampling { sampler: f.linear, level: Level::Zero, against: None, offset: [None; 3], least: None };
        let at = Address::Texel([Some(place[0]), Some(place[1]), None, None]);
        let old = self.load(plain(Some(f.old), at, What::Sample { mask: 7, how }), Ty::of(Scalar::F32, 3), false);
        let old = [0, 1, 2].map(|n| self.part(old, n));
        let (old, new) = (self.bright(old), self.bright(fill.light));
        let change = self.again(f.change);
        let minus = self.f(Op::FloatNeg, &[change]);
        let more = self.f(Op::Fused, &[minus, old, new]);
        // What was not in the picture says nothing.
        let more = self.f(Op::Select, &[inside, more, zero]);
        let at = self.third(fill.cell, 0);
        let store = self.access(plain(None, at, What::Store { mask: 1, data: more }), Ty::U32, false);
        let store = self.e.p.add(store);
        self.e.line(Stmt::Do(store));
    }

    /// Adds the difference of a neighbour, and its square.
    fn add(&mut self, s: &Sum, sums: [Join; 2]) {
        let at = self.third(s.cell, OWN);
        let a = Access { on: None, at, what: What::Load { mask: 1, level: None }, field: None, coherent: false };
        let more = self.load(a, Ty::F32, false);
        let square = self.f(Op::FloatMul, &[more, more]);
        for (j, x) in sums.into_iter().zip([more, square]) {
            let old = self.join(j);
            let new = self.f(Op::Fused, &[s.weight, x, old]);
            self.e.line(Stmt::Set(j, new));
        }
    }

    /// The weight of the old light in a texel that was not marched: `1 - g / n`, `g`
    /// how sure it is that the light changed.
    fn rest(&mut self, f: &Form, sums: [Join; 2]) -> Value {
        let count = self.join(f.count);
        let by = self.f(Op::Reciprocal, &[count]);
        let light = f.light.map(|j| self.join(j));
        let light = self.bright(light);
        let [more, square] = sums.map(|j| {
            let sum = self.join(j);
            self.f(Op::FloatMul, &[by, sum])
        });
        let minus = self.f(Op::FloatNeg, &[more]);
        let scatter = self.f(Op::Fused, &[minus, more, square]);
        let scatter = self.f(Op::FloatAbs, &[scatter]);
        let scatter = self.f(Op::Root, &[scatter]);
        let least = self.k(LEAST);
        let least = self.f(Op::FloatMul, &[least, by]);
        let scatter = self.f(Op::Fused, &[least, light, scatter]);
        let scatter = self.f(Op::Reciprocal, &[scatter]);
        let size = self.f(Op::FloatAbs, &[more]);
        let (from, one) = (self.k(-FROM), self.k(1.0));
        // Nothing over nothing is nothing.
        let sure = self.f(Op::FusedZero, &[size, scatter, from]);
        let sure = self.f(Op::Saturate, &[sure]);
        let minus = self.f(Op::FloatNeg, &[sure]);
        self.f(Op::Fused, &[minus, f.part, one])
    }
}

/// Lets the texels that were not marched follow a light that changes.
pub(super) fn follow(p: &mut Clean) -> bool {
    let Some(f) = form(p) else { return false };
    p.group_bytes += CELLS * 4;
    let sums = [0, 1].map(|n| Join((p.joins.len() + n) as u32));
    p.joins.extend([Ty::F32; 2]);
    each_line(p, |e, line| {
        match *line {
            Stmt::Do(v) if v == f.fill.before => Lines { e, for_: v }.difference(&f),
            Stmt::Set(j, v) if j == f.count => match f.sums.iter().find(|s| s.line == (j, v)) {
                Some(s) => Lines { e, for_: v }.add(s, sums),
                // The start.
                None => sums.iter().for_each(|&j| e.line(Stmt::Set(j, v))),
            },
            Stmt::Let(v) if v == f.weight => {
                let rest = Lines { e: &mut *e, for_: f.part }.rest(&f, sums);
                e.p.values[v.0 as usize].args[2] = rest;
            }
            _ => return false,
        }
        true
    })
}
