//! Conditions as text: compares, their opposites, and one question asked of
//! every component of a vector.

use super::expr::{ATOM, CHOICE, EQUAL, LESS, SHIFT, Text, UNARY};
use super::*;
use crate::clean::Compare;

fn sign(c: Compare) -> Option<&'static str> {
    Some(match c {
        Compare::FloatLt | Compare::SignedLt | Compare::UnsignedLt => "<",
        Compare::FloatLe | Compare::SignedLe | Compare::UnsignedLe => "<=",
        Compare::FloatEq | Compare::IntEq => "==",
        // The console compiler makes this of a plain `!=`, as if no NaN came.
        Compare::FloatNe | Compare::FloatLtGt | Compare::IntNe => "!=",
        Compare::FloatOrdered => return None,
    })
}

/// The sign that is true where this one is not. A float compare has none: a
/// NaN fails both.
fn sign_against(c: Compare) -> Option<&'static str> {
    Some(match c {
        Compare::SignedLt | Compare::UnsignedLt => ">=",
        Compare::SignedLe | Compare::UnsignedLe => ">",
        Compare::FloatEq | Compare::IntEq => "!=",
        Compare::FloatNe | Compare::FloatLtGt | Compare::IntNe => "==",
        _ => return None,
    })
}

/// The sign with the operands exchanged.
fn turned(sign: &'static str) -> &'static str {
    match sign {
        "<" => ">",
        ">" => "<",
        "<=" => ">=",
        ">=" => "<=",
        s => s,
    }
}

fn signed(c: Compare) -> bool {
    matches!(c, Compare::SignedLt | Compare::SignedLe)
}

impl Writer<'_> {
    /// The opposite of a condition.
    pub(super) fn opposite(&self, v: Value) -> Result<String, Unwritten> {
        let d = self.p.def(v);
        if self.pc.is_none() && !self.name.contains_key(&v) {
            match d.op {
                Op::BoolNot => return self.text(d.args[0], CHOICE),
                Op::BoolOr => {
                    if let Some(t) = self.any(v)? {
                        return Ok(format!("!{t}"));
                    }
                }
                Op::Hit { query, hit: Hit::Any, .. } => {
                    return Ok(format!("{}.CommittedStatus() == COMMITTED_NOTHING", rays::name(query)));
                }
                Op::Compare(c) if sign_against(c).is_some() => return Ok(self.compare(c, v, true)?.0),
                _ => {}
            }
        }
        Ok(format!("!{}", self.text(v, UNARY)?))
    }

    /// The compare `v`, or its opposite.
    pub(super) fn compare(&self, c: Compare, v: Value, against: bool) -> Text {
        let [a, b, ..] = self.p.def(v).args;
        let sign = if against { sign_against(c) } else { sign(c) };
        let (x, y) = (self.side(a, signed(c))?, self.side(b, signed(c))?);
        if let Some(op) = sign {
            let own = if matches!(op, "==" | "!=") { EQUAL } else { LESS };
            return Ok(if self.second_first(v) {
                (format!("{y} {} {x}", turned(op)), own)
            } else {
                (format!("{x} {op} {y}"), own)
            });
        }
        Ok(match c {
            Compare::FloatOrdered if a == b => (format!("!isnan({x})"), UNARY),
            _ => (format!("({x} == {x} && {y} == {y})"), ATOM),
        })
    }

    /// Whether the text has the second operand of a compare first: as the
    /// source had it, but a constant stands last.
    fn second_first(&self, v: Value) -> bool {
        let [a, b, ..] = self.p.def(v).args;
        match (self.p.constant(a), self.p.constant(b)) {
            (Some(_), None) => true,
            (None, Some(_)) => false,
            _ => self.p.turned.contains(&v),
        }
    }

    /// The answers a chain of `||` is made of, in the order of the source:
    /// the console compiler puts the last one first.
    fn answers(&self, v: Value, out: &mut Vec<Value>) {
        let d = self.p.def(v);
        if d.op != Op::BoolOr || self.name.contains_key(&v) {
            return out.push(v);
        }
        let chain = |v: Value| self.p.def(v).op == Op::BoolOr && !self.name.contains_key(&v);
        let [a, b, ..] = d.args;
        let (first, last) = if chain(b) { (b, a) } else { (a, b) };
        self.answers(first, out);
        self.answers(last, out);
    }

    /// `any(a < b)` where every answer is the same question. `||` in a source
    /// becomes other lines: branches, or the opposite questions.
    fn any(&self, v: Value) -> Result<Option<String>, Unwritten> {
        let mut all = vec![];
        self.answers(v, &mut all);
        all.sort_by_key(|&v| self.p.def(v).place);
        let Op::Compare(c) = self.p.def(all[0]).op else { return Ok(None) };
        let same = |&v: &Value| self.p.def(v).op == Op::Compare(c) && !self.name.contains_key(&v);
        let Some(op) = sign(c).filter(|_| all.len() <= 4 && all.iter().all(same)) else { return Ok(None) };
        let side = |k: usize| {
            let list: Vec<Value> = all.iter().map(|&v| self.p.def(v).args[k]).collect();
            if list.iter().all(|&x| x == list[0]) {
                return self.side(list[0], signed(c));
            }
            let (t, own) = self.composed(&list)?;
            let t = if own > if signed(c) { UNARY } else { SHIFT } { format!("({t})") } else { t };
            Ok(if signed(c) { format!("({}{}){t}", expr::signed(self.p.ty(list[0])), list.len()) } else { t })
        };
        let (l, r) = (side(0)?, side(1)?);
        Ok(Some(if self.second_first(all[0]) { format!("any({r} {} {l})", turned(op)) } else { format!("any({l} {op} {r})") }))
    }

    /// One side of a compare.
    pub(super) fn side(&self, v: Value, signed: bool) -> Result<String, Unwritten> {
        if !signed {
            return self.text(v, SHIFT);
        }
        Ok(match self.p.constant(v) {
            Some(b) if self.p.ty(v).scalar == Scalar::U16 => (b as u16 as i16).to_string(),
            Some(b) => (b as i32).to_string(),
            None => self.whole(v)?,
        })
    }
}
