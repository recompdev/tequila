//! The three corners of a triangle. The console exports them in one word, ten
//! bits each; the author gives three numbers. The compiler may have had the
//! word from memory already, or carried it through joins.

use crate::hash::Map as HashMap;

use super::{FORM, arms, is_not_drawn, made, refuse, same, word};
use crate::clean::{Clean, Compare, Join, Op, Stmt, Ty, Value};
use crate::range::top;
use crate::read::Refused;

/// Bits of a corner.
const BITS: u32 = 10;

/// Takes the guard off each triangle: one with a corner that is no vertex is
/// not drawn.
pub(super) fn unguarded(p: &mut Clean, vertices: Value) -> Result<(), Refused> {
    for v in triangles(p) {
        let [_, packed, ..] = p.def(v).args;
        let d = *p.def(packed);
        let [when, none, corners, _] = d.args;
        if d.op != Op::Select || !is_not_drawn(p, none) || !asks_all(p, when, corners, vertices) {
            return refuse(p, v, FORM);
        }
        p.values[v.0 as usize].args[1] = corners;
    }
    Ok(())
}

fn triangles(p: &Clean) -> Vec<Value> {
    let mut found = vec![];
    crate::clean::each_line(p, p.main, &mut |s| {
        if let Stmt::Do(v) = s
            && p.def(v).op == Op::Triangle
        {
            found.push(v);
        }
    });
    found
}

/// Whether `when` is `vertices <= corner` of any of the three.
fn asks_all(p: &Clean, when: Value, corners: Value, vertices: Value) -> bool {
    let mut seen = [false; 3];
    for a in arms(p, when) {
        let d = p.def(a);
        let [n, corner, ..] = d.args;
        let asks = match d.op {
            Op::Compare(Compare::UnsignedLe) => same(p, n, vertices),
            Op::Compare(Compare::UnsignedLt) => p.constant(n).zip(p.constant(vertices)).is_some_and(|(n, v)| n.checked_add(1) == Some(v)),
            _ => false,
        };
        let Some(k) = Some(corner).filter(|_| asks).and_then(|c| corner_of(p, c, corners)) else { return false };
        seen[k] = true;
    }
    seen == [true; 3]
}

/// Which corner of the word `v` is.
fn corner_of(p: &Clean, v: Value, corners: Value) -> Option<usize> {
    let d = p.def(v);
    let [a, b, c, _] = d.args;
    if let (Some(x), Some(y)) = (p.constant(v), p.constant(corners)) {
        return (0..3).find(|k| y >> (BITS * k) & 0x3FF == x).map(|k| k as usize);
    }
    let known = |v: Value| Some(v).filter(|&v| v != Value::NONE).and_then(|v| p.constant(v));
    match d.op {
        Op::And if known(a) == Some(0x3FF) && same(p, b, corners) || known(b) == Some(0x3FF) && same(p, a, corners) => Some(0),
        Op::UnsignedField if same(p, a, corners) && known(c) == Some(BITS) => {
            [0, BITS, 2 * BITS].iter().position(|&at| known(b) == Some(at))
        }
        _ => None,
    }
}

/// Gives every triangle its three corners as numbers.
pub(super) fn split(p: &mut Clean) -> Result<(), Refused> {
    let mut s = Split { p, joins: HashMap::default(), todo: vec![], lines: vec![] };
    for v in triangles(s.p) {
        let [which, packed, ..] = s.p.def(v).args;
        let three = s.corners(packed);
        s.p.values[v.0 as usize].args = [which, three[0], three[1], three[2]];
        s.put_before(Stmt::Do(v));
    }
    // What the word was stored as is stored as three, everywhere.
    while let Some(j) = s.todo.pop() {
        let to = s.joins[&j];
        for b in 0..s.p.bodies.len() {
            let old = std::mem::take(&mut s.p.bodies[b]);
            let mut new = Vec::with_capacity(old.len());
            for line in old {
                // Beside the word itself: a register that holds it on one way
                // may hold a number of its own on another.
                new.push(line);
                let Stmt::Set(k, v) = line else { continue };
                if k != j {
                    continue;
                }
                let three = s.corners(v);
                new.append(&mut s.lines);
                new.extend(to.iter().zip(three).map(|(&j, v)| Stmt::Set(j, v)));
            }
            s.p.bodies[b] = new;
        }
    }
    Ok(())
}

struct Split<'a> {
    p: &'a mut Clean,
    /// The three joins that stand for one of the whole word.
    joins: HashMap<Join, [Join; 3]>,
    todo: Vec<Join>,
    /// New lines, not placed yet.
    lines: Vec<Stmt>,
}

impl Split<'_> {
    fn put_before(&mut self, line: Stmt) {
        for b in &mut self.p.bodies {
            if let Some(n) = b.iter().position(|s| *s == line) {
                b.splice(n..n, self.lines.drain(..));
                return;
            }
        }
    }

    fn make(&mut self, op: Op, args: &[Value], near: Value) -> Value {
        let place = self.p.def(near).place;
        let v = made(self.p, op, Ty::U32, args, place);
        self.lines.push(Stmt::Let(v));
        v
    }

    fn corners(&mut self, packed: Value) -> [Value; 3] {
        if let Some(three) = self.side_by_side(packed) {
            return three;
        }
        [0, 1, 2].map(|k| self.field(packed, BITS * k, BITS, k as usize))
    }

    /// `a | b << 10 | c << 20`: the compiler packed three numbers. It lets a
    /// number that is too large spill into the next one; no vertex has such a
    /// number, so the author's three are these.
    fn side_by_side(&mut self, packed: Value) -> Option<[Value; 3]> {
        let mut found = [None; 3];
        for part in parts(self.p, packed) {
            let d = self.p.def(part);
            let up = Some(d).filter(|d| d.op == Op::ShiftLeft).and_then(|d| self.p.constant(d.args[1]));
            let masked = d.op == Op::And || self.p.constant(part).is_some();
            let (k, v) = match up {
                Some(BITS) => (1, d.args[0]),
                Some(k) if k == 2 * BITS => (2, d.args[0]),
                // A mask that reaches into the second corner: they came packed.
                _ if masked && top(self.p, part) >= 1 << BITS => return None,
                _ => (0, part),
            };
            if found[k].replace(v).is_some() {
                return None;
            }
        }
        found[1].or(found[2])?;
        let zero = word(self.p, 0);
        Some(found.map(|v| v.unwrap_or(zero)))
    }

    /// The `count` bits of `v` from bit `at` on, as a number. `part` is the
    /// corner that is asked for.
    fn field(&mut self, v: Value, at: u32, count: u32, part: usize) -> Value {
        let d = *self.p.def(v);
        let [a, b, c, _] = d.args;
        let mask = ((1u64 << count) - 1) as u32;
        let known = |s: &Self, v: Value| Some(v).filter(|&v| v != Value::NONE).and_then(|v| s.p.constant(v));
        if let Op::Constant(k) = d.op {
            return word(self.p, k >> at & mask);
        }
        if top(self.p, v) >> at == 0 {
            return word(self.p, 0);
        }
        match d.op {
            Op::Undefined => return v,
            Op::Join(j) if (at, count) == (BITS * part as u32, BITS) => return self.joined(j, v, part),
            Op::Or => {
                let (x, y) = (self.field(a, at, count, part), self.field(b, at, count, part));
                return match (known(self, x), known(self, y)) {
                    (Some(0), _) => y,
                    (_, Some(0)) => x,
                    _ => self.make(Op::Or, &[x, y], v),
                };
            }
            Op::Select => {
                let (x, y) = (self.field(b, at, count, part), self.field(c, at, count, part));
                return self.make(Op::Select, &[a, x, y], v);
            }
            Op::ShiftLeft => {
                if let Some(k) = known(self, b).map(|k| k & 31) {
                    if k >= at + count {
                        return word(self.p, 0);
                    }
                    if k <= at {
                        return self.field(a, at - k, count, part);
                    }
                }
            }
            Op::ShiftRight => {
                if let Some(k) = known(self, b).map(|k| k & 31)
                    && at + k + count <= 32
                {
                    return self.field(a, at + k, count, part);
                }
            }
            Op::And => {
                let masked = known(self, a).map(|k| (b, k)).or(known(self, b).map(|k| (a, k)));
                if let Some((x, k)) = masked {
                    let own = k >> at & mask;
                    if own == 0 {
                        return word(self.p, 0);
                    }
                    if (own + 1).is_power_of_two() {
                        return self.field(x, at, own.count_ones(), part);
                    }
                }
            }
            _ => {}
        }
        let most = top(self.p, v);
        if at == 0 && most <= mask {
            return v;
        }
        let (first, bits) = (word(self.p, at), word(self.p, count));
        if at > 0 && (at + count == 32 || most >> at <= mask) {
            return self.make(Op::ShiftRight, &[v, first], v);
        }
        if at == 0 {
            let mask = word(self.p, mask);
            return self.make(Op::And, &[v, mask], v);
        }
        self.make(Op::UnsignedField, &[v, first, bits], v)
    }

    /// The part of a join that holds the word.
    fn joined(&mut self, j: Join, v: Value, part: usize) -> Value {
        let to = *self.joins.entry(j).or_insert_with(|| {
            self.todo.push(j);
            [0; 3].map(|_| {
                self.p.joins.push(Ty::U32);
                Join(self.p.joins.len() as u32 - 1)
            })
        });
        self.make(Op::Join(to[part]), &[], v)
    }
}

/// The numbers a word is put together from, by `|` or `+`. A sum with nothing
/// moved up in it is one of them.
fn parts(p: &Clean, v: Value) -> Vec<Value> {
    fn packs(p: &Clean, v: Value) -> bool {
        let d = p.def(v);
        match d.op {
            Op::ShiftLeft => matches!(p.constant(d.args[1]), Some(k) if k == BITS || k == 2 * BITS),
            Op::Or | Op::IntAdd => d.args[..2].iter().any(|&a| packs(p, a)),
            _ => false,
        }
    }
    let (mut open, mut out) = (vec![v], vec![]);
    while let Some(v) = open.pop() {
        let d = p.def(v);
        if d.op != Op::ShiftLeft && packs(p, v) { open.extend(&d.args[..2]) } else { out.push(v) }
    }
    out
}
