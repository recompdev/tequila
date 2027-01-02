//! Functions of which the console code keeps several values: what each line of
//! it computes stands for nothing else, so none of them has a line in the text.

use super::expr::{ATOM, CHOICE, MUL, Text};
use super::*;

/// The scalars one function call gives, one for each component.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Call {
    /// Component `part` of `normalize(v)`.
    Normalize { of: Vec<Value>, part: usize },
    Smoothstep { from: Edge, to: Edge, x: Value },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Edge {
    Value(Value),
    Number(f32),
}

/// The calls found in a program.
#[derive(Debug, Default)]
pub(super) struct Known {
    /// Products that are a call, by their two factors.
    products: HashMap<(Value, Value), Call>,
    /// `x % y` by its value.
    rests: HashMap<Value, (Value, Value)>,
}

const ONE: f32 = 1.0;

impl Writer<'_> {
    /// Finds the calls and marks what they take in.
    pub(super) fn know(&mut self) {
        let n = self.p.values.len();
        // Who reads a value, where only expressions do.
        let mut readers: Vec<Vec<Value>> = vec![vec![]; n];
        let mut lines = vec![];
        for s in self.p.bodies.iter().flatten() {
            if let Stmt::Let(v) = *s {
                self.p.each_arg(v, |a| readers[a.0 as usize].push(v));
                lines.push(v);
            }
        }
        for v in lines {
            let found = match self.p.def(v).op {
                Op::ReciprocalRoot => self.normalized(v, &readers),
                Op::Saturate => self.smoothed(v, &readers),
                Op::Fused | Op::FusedZero | Op::MulAdd | Op::MulAddZero => self.rest(v),
                _ => None,
            };
            for t in found.into_iter().flatten() {
                self.taken[t.0 as usize] = true;
            }
        }
    }

    fn all_readers<'r>(&self, v: Value, readers: &'r [Vec<Value>]) -> Option<&'r [Value]> {
        let all = &readers[v.0 as usize];
        let here = all.iter().all(|r| self.made[r.0 as usize] == self.made[v.0 as usize]);
        (all.len() == self.uses[v.0 as usize] as usize && here).then_some(all)
    }

    fn product_of(&self, v: Value) -> Option<(Value, Value)> {
        let d = self.p.def(v);
        let product = matches!(
            d.op,
            Op::FloatMul | Op::FloatMulZero | Op::Fused | Op::FusedZero | Op::MulAdd | Op::MulAddZero
        );
        (product && !self.kept[v.0 as usize]).then_some((d.args[0], d.args[1]))
    }

    fn product_known(&mut self, a: Value, b: Value, c: Call) {
        self.known.products.insert((a, b), c.clone());
        self.known.products.insert((b, a), c);
    }

    /// `v * rsqrt(dot(v, v))`, where nothing else reads the root.
    fn normalized(&mut self, root: Value, readers: &[Vec<Value>]) -> Option<Vec<Value>> {
        let square = self.p.def(root).args[0];
        if self.uses[square.0 as usize] != 1 {
            return None;
        }
        let of = self.squared(square)?;
        let all = self.all_readers(root, readers)?;
        let mut parts = vec![];
        for &r in all {
            let (a, b) = self.product_of(r)?;
            let other = if a == root { b } else { a };
            parts.push(of.iter().position(|&c| c == other)?);
        }
        parts.sort_unstable();
        parts.dedup();
        if parts.len() < 2 {
            return None;
        }
        for k in parts {
            self.product_known(root, of[k], Call::Normalize { of: of.clone(), part: k });
        }
        Some(vec![root])
    }

    /// `t * t * (3 - 2 * t)` with `t` a clamped place between two edges.
    fn smoothed(&mut self, t: Value, readers: &[Vec<Value>]) -> Option<Vec<Value>> {
        let all = self.all_readers(t, readers)?;
        let number = |v: Value| self.p.constant(v).map(f32::from_bits);
        let [a, b, c] = all else { return None };
        let square = *[a, b, c].into_iter().find(|&&r| self.product_of(r) == Some((t, t)))?;
        let line = *[a, b, c].into_iter().find(|&&r| r != square)?;
        let d = self.p.def(line);
        let (x, y) = self.product_of(line)?;
        let by = if x == t { y } else { x };
        if number(by) != Some(-2.0) || d.args[2] == Value::NONE || number(d.args[2]) != Some(3.0) {
            return None;
        }
        if self.uses[square.0 as usize] != 1 || self.uses[line.0 as usize] != 1 {
            return None;
        }
        let whole = readers[square.0 as usize].first()?;
        if readers[line.0 as usize].first() != Some(whole) {
            return None;
        }
        let (from, to, x) = self.between(self.p.def(t).args[0])?;
        self.product_known(square, line, Call::Smoothstep { from, to, x });
        Some(vec![t, line, square])
    }

    /// `(x - from) / (to - from)`.
    fn between(&self, v: Value) -> Option<(Edge, Edge, Value)> {
        let d = self.p.def(v);
        let less = |v: Value| {
            let d = self.p.def(v);
            if d.op != Op::FloatAdd {
                return None;
            }
            let [a, b, ..] = d.args;
            for (x, y) in [(a, b), (b, a)] {
                if self.p.def(y).op == Op::FloatNeg {
                    return Some((x, Edge::Value(self.p.def(y).args[0])));
                }
                if let Some(k) = self.p.constant(y) {
                    return Some((x, Edge::Number(-f32::from_bits(k))));
                }
            }
            None
        };
        let (x, by) = match d.op {
            Op::FloatMul | Op::FloatMulZero => (d.args[0], d.args[1]),
            Op::ScaleExact(k) if k & 3 != 0 => {
                let (x, from) = less(d.args[0])?;
                return self.fixed(from, [ONE, 2.0, 4.0, 0.5][usize::from(k & 3)]).map(|(a, b)| (a, b, x));
            }
            _ => return None,
        };
        for (x, by) in [(x, by), (by, x)] {
            let r = self.p.def(by);
            if r.op == Op::Reciprocal {
                match less(r.args[0]) {
                    Some((to, from)) => {
                        if let Some((x, _)) = less(x).filter(|l| l.1 == from) {
                            let to = self.p.constant(to).map_or(Edge::Value(to), |k| Edge::Number(f32::from_bits(k)));
                            return Some((from, to, x));
                        }
                    }
                    None => return Some((Edge::Number(0.0), Edge::Value(r.args[0]), x)),
                }
            } else if let (Some(k), Some((x, from))) = (self.p.constant(by), less(x)) {
                return self.fixed(from, f32::from_bits(k)).map(|(a, b)| (a, b, x));
            }
        }
        None
    }

    /// Two edges that are numbers, from the first and the folded factor.
    fn fixed(&self, from: Edge, by: f32) -> Option<(Edge, Edge)> {
        let Edge::Number(a) = from else { return None };
        let to = f64::from(a) + 1.0 / f64::from(by);
        let fits = |b: f32| (1.0 / (b - a)).to_bits().abs_diff(by.to_bits()) <= 1;
        let short = |digits: usize| format!("{to:.digits$}").parse::<f32>().ok();
        let b = (0..=6).filter_map(short).find(|&b| fits(b))?;
        Some((from, Edge::Number(b)))
    }

    /// `x - trunc(x / y) * y`, which the compiler makes of `x % y`.
    fn rest(&mut self, v: Value) -> Option<Vec<Value>> {
        let d = self.p.def(v);
        let [a, b, x, _] = d.args;
        for (turns, y) in [(a, b), (b, a)] {
            let neg = self.p.def(turns);
            if neg.op != Op::FloatNeg {
                continue;
            }
            let whole = self.p.def(neg.args[0]);
            if whole.op != Op::Truncate {
                continue;
            }
            let quotient = whole.args[0];
            let (p, q) = self.product_of(quotient).filter(|_| self.p.def(quotient).args[2] == Value::NONE)?;
            let below = |r: Value| self.p.def(r).op == Op::Reciprocal && self.p.def(r).args[0] == y;
            if !(p == x && below(q) || q == x && below(p)) || !self.p.def(quotient).precise {
                return None;
            }
            self.known.rests.insert(v, (x, y));
            return Some(if self.uses[quotient.0 as usize] == 1 { vec![quotient, neg.args[0], turns] } else { vec![] });
        }
        None
    }

    fn edge(&self, e: Edge) -> Result<String, Unwritten> {
        match e {
            Edge::Value(v) => self.text(v, CHOICE),
            Edge::Number(f) => Ok(Self::constant(f.to_bits(), Scalar::F32)),
        }
    }

    /// The call that `a * b` is.
    pub(super) fn call_of(&self, a: Value, b: Value) -> Result<Option<(String, u8)>, Unwritten> {
        Ok(Some((
            match self.known.products.get(&(a, b)) {
                None => return Ok(None),
                Some(Call::Normalize { of, part }) => {
                    let call = format!("normalize({})", self.vector(of)?);
                    self.calls.borrow_mut().insert(call.clone(), of.len() as u8);
                    format!("{call}.{}", ["x", "y", "z", "w"][*part])
                }
                Some(Call::Smoothstep { from, to, x }) => {
                    format!("smoothstep({}, {}, {})", self.edge(*from)?, self.edge(*to)?, self.text(*x, CHOICE)?)
                }
            },
            ATOM,
        )))
    }

    /// `x % y`.
    pub(super) fn rest_of(&self, v: Value) -> Option<Text> {
        let &(x, y) = self.known.rests.get(&v)?;
        Some(self.text(x, MUL).and_then(|x| Ok((format!("{x} % {}", self.text(y, MUL - 1)?), MUL))))
    }
}
