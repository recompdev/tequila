//! Functions of the source that the console's compiler took apart, known again
//! by the lines it makes of them: which function a value belongs to says which
//! numbers come out of it, and what it is at its edges.
//!
//! A pattern is the whole function: the same operand wherever the function has
//! it, and nobody else reads what stands inside where that would matter. What
//! nearly fits is none.

use crate::clean::{Clean, Def, Op, Stmt, Ty, Value, each_line};

/// Who reads each value.
pub(crate) struct Readers {
    /// Where the readers of a value start in `lines`; one more at the end.
    starts: Vec<u32>,
    lines: Vec<Value>,
    /// A branch, a join, or the address or data of an access reads it.
    others: Vec<bool>,
}

impl Readers {
    pub fn new(p: &Clean) -> Self {
        let mut others = vec![false; p.values.len()];
        let mut starts = vec![0; p.values.len() + 1];
        let mut pairs = Vec::new();
        each_line(p, p.main, &mut |s| match s {
            Stmt::Let(v) | Stmt::Do(v) => {
                let d = p.def(v);
                for &a in d.args.iter().filter(|&&a| a != Value::NONE) {
                    pairs.push((a, v));
                    starts[a.0 as usize] += 1;
                }
                if let Op::Access(a) = d.op {
                    p.access(a).each_value(|a| others[a.0 as usize] = true);
                }
            }
            Stmt::Set(_, v) | Stmt::If { when: v, .. } => others[v.0 as usize] = true,
            _ => {}
        });
        // The ends, then each reader from its end down: what stays are starts.
        let mut end = 0;
        for start in &mut starts {
            end += *start;
            *start = end;
        }
        let mut lines = vec![Value::NONE; pairs.len()];
        for (a, v) in pairs.into_iter().rev() {
            let at = &mut starts[a.0 as usize];
            *at -= 1;
            lines[*at as usize] = v;
        }
        Readers { starts, lines, others }
    }

    /// The lines that read `v`, an operand each time, where nothing else does.
    pub fn of(&self, v: Value) -> Option<&[Value]> {
        let [from, to] = [0, 1].map(|n| self.starts[v.0 as usize + n] as usize);
        (!self.others[v.0 as usize]).then_some(&self.lines[from..to])
    }

    pub fn one(&self, v: Value) -> bool {
        self.of(v).is_some_and(|all| all.len() == 1)
    }
}

fn product(d: &Def) -> bool {
    matches!(d.op, Op::FloatMul | Op::FloatMulZero)
}

fn sum(d: &Def) -> bool {
    matches!(d.op, Op::Fused | Op::FusedZero | Op::MulAdd | Op::MulAddZero)
}

/// The factors of `v` beside `of`.
fn beside(d: &Def, of: Value) -> Option<Value> {
    match d.args {
        [a, b, ..] if a == of && b != of => Some(b),
        [a, b, ..] if b == of && a != of => Some(a),
        _ => None,
    }
}

/// `dot(v, v)` with a `v` of 2 to 4 components.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Square {
    /// In the order they are added up.
    pub parts: Vec<Value>,
    /// The first product.
    pub first: Value,
    /// Nobody reads the sums on the way.
    pub alone: bool,
}

pub(crate) fn square(p: &Clean, readers: &Readers, v: Value) -> Option<Square> {
    let (mut parts, mut at, mut alone) = (Vec::new(), v, readers.one(v));
    loop {
        let d = p.def(at);
        if d.ty != Ty::F32 || !(product(d) || sum(d)) || d.args[0] != d.args[1] || parts.len() == 4 {
            return None;
        }
        parts.push(d.args[0]);
        if product(d) {
            break;
        }
        at = d.args[2];
        alone &= readers.one(at);
    }
    parts.reverse();
    (parts.len() > 1).then_some(Square { parts, first: at, alone })
}

/// `normalize(v)`, whole or some of its components, also times something that
/// the compiler multiplied with `v` first. `root` is `rsqrt(dot(v, v))`.
///
/// A component of the zero vector is 0, for each reader of the root is a
/// product in which a zero wins and that has a component of `v` in it.
pub(crate) fn normalize(p: &Clean, readers: &Readers, root: Value) -> Option<Square> {
    let d = p.def(root);
    if d.op != Op::ReciprocalRoot || d.ty != Ty::F32 {
        return None;
    }
    let square = square(p, readers, d.args[0])?;
    let part = |v: Value| {
        let d = p.def(v);
        square.parts.contains(&v) || d.op == Op::FloatNeg && square.parts.contains(&d.args[0])
    };
    let all = readers.of(root)?;
    let fits = |&v: &Value| {
        let d = p.def(v);
        d.op == Op::FloatMulZero
            && beside(d, root).is_some_and(|x| {
                let by = p.def(x);
                part(x) || product(by) && by.args[..2].iter().any(|&a| part(a))
            })
    };
    (!all.is_empty() && all.iter().all(fits)).then_some(square)
}

/// The sum under the root where the product `d` is one part of a vector over its
/// length: `x * rsqrt(x * x + ...)`, all of the sum squares or a constant that
/// is not below 0. In which a zero wins: of an infinite `x` it is 0.
pub(crate) fn over_length(p: &Clean, d: &Def) -> Option<Value> {
    if d.op != Op::FloatMulZero {
        return None;
    }
    let root = d.args[..2].iter().copied().find(|&a| p.def(a).op == Op::ReciprocalRoot)?;
    let mut x = beside(d, root)?;
    if p.def(x).op == Op::FloatNeg {
        x = p.def(x).args[0];
    }
    let below = p.def(root).args[0];
    let (mut at, mut has) = (below, false);
    loop {
        let d = p.def(at);
        if let Op::Constant(k) = d.op {
            return (has && d.ty == Ty::F32 && f32::from_bits(k) >= 0.0).then_some(below);
        }
        if !(product(d) || sum(d)) || d.args[0] != d.args[1] {
            return None;
        }
        has |= d.args[0] == x;
        if product(d) {
            return has.then_some(below);
        }
        at = d.args[2];
    }
}

/// Whether the product `v` is the one inside `pow(x, y)`: `log2(x) * y`, which
/// only powers of two read.
pub(crate) fn is_pow(p: &Clean, readers: &Readers, v: Value) -> bool {
    let d = p.def(v);
    let logs = || d.args[..2].iter().filter(|&&a| p.def(a).op == Op::Log2).count();
    let powers = |all: &[Value]| !all.is_empty() && all.iter().all(|&r| p.def(r).op == Op::Exp2);
    d.op == Op::FloatMulZero && logs() == 1 && readers.of(v).is_some_and(powers)
}

#[cfg(test)]
#[path = "functions_tests.rs"]
mod tests;
