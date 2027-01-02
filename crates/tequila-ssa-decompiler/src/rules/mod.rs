//! Rewrites of arithmetic as lines of data: a pattern and what stands for it.
//!
//! A line is right or wrong by itself. The test computes both sides of every
//! line of a table over many values ([`tests::holds`]), whole numbers to the
//! bit and floats within a small error, so a new line needs no test of its own.

#[cfg(test)]
pub(crate) mod tests;

use std::mem::{Discriminant, discriminant};

use crate::clean::{Clean, Def, Op, Scalar, Stmt, Ty, Value};
use crate::edit::{Edit, each_line};
use crate::hash::Map;

/// A piece of a pattern or of a result.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Term {
    /// Operand `n` of the rule, anything. The same `n` twice: the same value.
    Any(u8),
    /// A constant.
    Bits(Scalar, u32),
    /// An operation on terms. Its type: `None` is the type of the whole.
    Op(Op, Option<Scalar>, &'static [Term]),
}

/// The operands of a rule.
pub(crate) const A: Term = Term::Any(0);
pub(crate) const B: Term = Term::Any(1);
pub(crate) const C: Term = Term::Any(2);

/// An operation whose type is that of the whole.
pub(crate) const fn op(op: Op, args: &'static [Term]) -> Term {
    Term::Op(op, None, args)
}

pub(crate) const fn word(op: Op, args: &'static [Term]) -> Term {
    Term::Op(op, Some(Scalar::U32), args)
}

pub(crate) const fn float(op: Op, args: &'static [Term]) -> Term {
    Term::Op(op, Some(Scalar::F32), args)
}

pub(crate) const fn condition(op: Op, args: &'static [Term]) -> Term {
    Term::Op(op, Some(Scalar::Bool), args)
}

pub(crate) const fn number(n: u32) -> Term {
    Term::Bits(Scalar::U32, n)
}

pub(crate) const fn real(x: f32) -> Term {
    Term::Bits(Scalar::F32, x.to_bits())
}

pub(crate) type When = fn(&Clean, &[Value; 4]) -> bool;

pub(crate) struct Rule {
    /// What the rule says, where its test fails.
    #[cfg_attr(not(test), expect(dead_code, reason = "for the test of the tables"))]
    pub name: &'static str,
    pub from: Term,
    pub to: Term,
    /// Asked with the operands; `None`: always.
    pub when: Option<When>,
    /// The bits of the first operand.
    pub bits: u32,
}

impl Rule {
    /// A rule for operands of 32 bits.
    pub const fn new(name: &'static str, from: Term, to: Term) -> Self {
        Rule { name, from, to, when: None, bits: 32 }
    }

    pub const fn when(self, when: When) -> Self {
        Rule { when: Some(when), ..self }
    }

    pub const fn of_16_bits(self) -> Self {
        Rule { bits: 16, ..self }
    }
}

/// Puts the first rule that fits in place of every value once; whether one
/// did. A result may fit another rule: run it until it answers false.
pub(crate) fn rewrite(p: &mut Clean, tables: &[&[Rule]]) -> bool {
    // The rules by the operation they start from, each list in the order of
    // the tables: a line is asked those of its own operation, not all of them.
    // One that starts from no operation is in every list.
    let mut by_op: Map<Discriminant<Op>, Vec<&Rule>> = Map::default();
    let mut of_any: Vec<&Rule> = Vec::new();
    for rule in tables.iter().copied().flatten() {
        match rule.from {
            Term::Op(op, ..) => by_op.entry(discriminant(&op)).or_insert_with(|| of_any.clone()).push(rule),
            _ => {
                by_op.values_mut().for_each(|rules| rules.push(rule));
                of_any.push(rule);
            }
        }
    }
    each_line(p, |e, line| {
        let &mut Stmt::Let(v) = line else { return false };
        let d = e.p.def(v);
        let bits = first_bits(e.p, d);
        let rules = by_op.get(&discriminant(&d.op)).unwrap_or(&of_any);
        for rule in rules.iter().filter(|rule| rule.bits == bits) {
            let mut operands = [Value::NONE; 4];
            if fits(e.p, &rule.from, v, &mut operands) && rule.when.is_none_or(|when| when(e.p, &operands)) {
                put(e, &rule.to, v, &operands);
                return true;
            }
        }
        false
    })
}

/// Whether a table lowers the operation of `d` whatever its operands are, so
/// that [`rewrite`] leaves none.
pub(crate) fn lowers(tables: &[&[Rule]], p: &Clean, d: &Def) -> bool {
    tables.iter().copied().flatten().any(|rule| {
        let Term::Op(op, scalar, args) = rule.from else { return false };
        let always = rule.when.is_none() && args.iter().all(|t| matches!(t, Term::Any(_)));
        always && op == d.op && rule.bits == first_bits(p, d) && scalar.is_none_or(|s| s == d.ty.scalar)
    })
}

/// The bits of the first operand, or of the value where it has none.
fn first_bits(p: &Clean, d: &Def) -> u32 {
    if d.args[0] == Value::NONE { d.ty.scalar.bits() } else { p.ty(d.args[0]).scalar.bits() }
}

fn fits(p: &Clean, term: &Term, v: Value, operands: &mut [Value; 4]) -> bool {
    let d = p.def(v);
    match *term {
        Term::Any(n) => {
            let known = &mut operands[usize::from(n)];
            if *known == Value::NONE {
                *known = v;
            }
            *known == v
        }
        Term::Bits(scalar, bits) => d.op == Op::Constant(bits) && d.ty.scalar == scalar,
        Term::Op(op, scalar, args) => {
            d.op == op
                && scalar.is_none_or(|s| s == d.ty.scalar)
                && args.iter().zip(d.args).all(|(t, a)| fits(p, t, a, operands))
        }
    }
}

/// Makes the values `to` needs in front of the line and `v` their result.
pub(crate) fn put(e: &mut Edit, to: &Term, v: Value, operands: &[Value; 4]) {
    let Term::Op(op, scalar, args) = *to else { unreachable!("a rule makes an operation") };
    let mut maker = Maker { v, operands, made: Vec::new() };
    let made = maker.all(e, args);
    let ty = maker.ty(e, scalar);
    let def = e.def(op, ty, &made[..args.len()], v);
    e.p.values[v.0 as usize] = def;
}

struct Maker<'a> {
    v: Value,
    operands: &'a [Value; 4],
    /// A term that stands twice in a result is one value.
    made: Vec<(Term, Value)>,
}

impl Maker<'_> {
    /// `None`: the type of the whole.
    fn ty(&self, e: &Edit, scalar: Option<Scalar>) -> Ty {
        let whole = e.p.ty(self.v);
        Ty::of(scalar.unwrap_or(whole.scalar), whole.width)
    }

    fn all(&mut self, e: &mut Edit, terms: &[Term]) -> [Value; 4] {
        let mut made = [Value::NONE; 4];
        for (m, t) in made.iter_mut().zip(terms) {
            *m = self.one(e, t);
        }
        made
    }

    fn one(&mut self, e: &mut Edit, term: &Term) -> Value {
        if let Some(&(_, v)) = self.made.iter().find(|(t, _)| t == term) {
            return v;
        }
        let v = match *term {
            Term::Any(n) => return self.operands[usize::from(n)],
            // One component serves all.
            Term::Bits(scalar, bits) => e.constant(scalar, bits),
            Term::Op(op, scalar, args) => {
                let made = self.all(e, args);
                let args = &made[..args.len()];
                let ty = self.ty(e, scalar);
                match folded(e.p, op, ty, args) {
                    Some(bits) => e.constant(ty.scalar, bits),
                    None => e.make(op, ty, args, self.v),
                }
            }
        };
        self.made.push((*term, v));
        v
    }
}

/// A count or a mask that a rule computes from constants, so that the result
/// reads as an author writes it.
fn folded(p: &Clean, op: Op, ty: Ty, args: &[Value]) -> Option<u32> {
    let &[a, b] = args else { return None };
    let (a, b) = (p.constant(a)?, p.constant(b)?);
    if !matches!(ty.scalar, Scalar::U32 | Scalar::I32) {
        return None;
    }
    Some(match op {
        Op::And => a & b,
        Op::IntAdd => a.wrapping_add(b),
        Op::IntSub => a.wrapping_sub(b),
        Op::ShiftLeft => a << (b & 31),
        Op::ShiftRight => a >> (b & 31),
        _ => return None,
    })
}
