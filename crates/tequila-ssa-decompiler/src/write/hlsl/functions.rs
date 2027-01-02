//! Functions the console compiler has taken apart, by the lines it makes of
//! them and of nothing else that is written so.

use super::expr::{ATOM, CHOICE, Text};
use super::vectors::laid;
use super::*;

/// `x * y`; `None` for a factor of 1.
type Term = (Value, Option<Value>);

/// The component that each product of a `dot` is of, in the order the console
/// compiler adds them up. With a 1 as the last component the constant stands
/// second.
const DOTS: [&[usize]; 3] = [&[1, 0], &[1, 0, 2], &[1, 0, 3, 2]];
const DOTS_AND_ONE: [&[usize]; 3] = [&[], &[1, 2, 0], &[2, 3, 1, 0]];

impl Writer<'_> {
    fn here(&self, v: Value) -> bool {
        !self.name.contains_key(&v) && !self.p.def(v).precise
    }

    /// The products `v` adds up, from the first.
    fn terms(&self, v: Value, out: &mut Vec<Term>) -> bool {
        let d = self.p.def(v);
        match d.op {
            Op::Fused | Op::FusedZero | Op::MulAdd | Op::MulAddZero if !self.kept[v.0 as usize] => {
                let below = d.args[2];
                let more = matches!(
                    self.p.def(below).op,
                    Op::Fused | Op::FusedZero | Op::MulAdd | Op::MulAddZero | Op::FloatMul | Op::FloatMulZero
                );
                if more && self.here(below) {
                    if !self.terms(below, out) {
                        return false;
                    }
                    out.push((d.args[0], Some(d.args[1])));
                } else {
                    out.extend([(d.args[0], Some(d.args[1])), (below, None)]);
                }
            }
            Op::FloatMul | Op::FloatMulZero => out.push((d.args[0], Some(d.args[1]))),
            _ => return false,
        }
        out.len() <= 4
    }

    /// The vector whose square `v` is.
    pub(super) fn squared(&self, v: Value) -> Option<Vec<Value>> {
        let mut terms = vec![];
        if !self.terms(v, &mut terms) || !(2..=4).contains(&terms.len()) {
            return None;
        }
        let mut all = vec![Value::NONE; terms.len()];
        for (&(x, y), &k) in terms.iter().zip(DOTS[terms.len() - 2]) {
            all[k] = if y == Some(x) { x } else { return None };
        }
        Some(all)
    }

    /// The two sides of the `dot` that `v` is.
    fn sides(&self, v: Value) -> Result<Option<(String, String)>, Unwritten> {
        let mut terms = vec![];
        if !self.terms(v, &mut terms) || !(2..=4).contains(&terms.len()) {
            return Ok(None);
        }
        let n = terms.len();
        let ones: Vec<usize> = (0..n).filter(|&k| terms[k].1.is_none()).collect();
        let order = match ones[..] {
            [] => DOTS[n - 2],
            [1] => DOTS_AND_ONE[n - 2],
            _ => return Ok(None),
        };
        if order.is_empty() {
            return Ok(None);
        }
        let mut all = vec![terms[0]; n];
        for (t, &k) in terms.iter().zip(order) {
            all[k] = *t;
        }
        // The factors stand in any order; the 1 is on the second side.
        let whole = n - ones.len();
        let mut found = None;
        for turn in 0..1u32 << whole {
            let pick = |k: usize| match all[k] {
                (x, Some(y)) if turn >> k & 1 == 1 => (y, Some(x)),
                t => t,
            };
            let (left, right): (Vec<Value>, Vec<Option<Value>>) = (0..n).map(pick).unzip();
            let texts = |l: &[Value]| l.iter().map(|&v| self.text(v, CHOICE)).collect::<Result<Vec<_>, _>>();
            let first = |t: &[String]| laid(t, |_| None).is_some_and(|x| x.1[..] == ['x', 'y', 'z', 'w'][..t.len()]);
            if !first(&texts(&left)?) {
                continue;
            }
            let given: Vec<Value> = right.iter().flatten().copied().collect();
            let both = whole > 1 && first(&texts(&given)?);
            if found.is_none() || both {
                let mut other = self.vector(&given)?;
                if whole < n {
                    // Without a vector inside the vector.
                    let bare = other.strip_prefix(&format!("float{whole}(")).and_then(|t| t.strip_suffix(')'));
                    other = format!("float{n}({}, 1.0)", bare.unwrap_or(&other));
                }
                found = Some((self.vector(&left)?, other));
            }
            if both {
                break;
            }
        }
        Ok(found)
    }

    /// `dot(a, b)`.
    pub(super) fn dot(&self, v: Value) -> Result<Option<(String, u8)>, Unwritten> {
        Ok(self.sides(v)?.map(|(a, b)| (format!("dot({a}, {b})"), ATOM)))
    }

    /// `sqrt(v)`, or the length it is.
    pub(super) fn root(&self, v: Value) -> Text {
        if self.here(v)
            && let Some((a, b)) = self.sides(v)?
            && a == b
        {
            return Ok((format!("length({a})"), ATOM));
        }
        Ok((format!("sqrt({})", self.text(v, CHOICE)?), ATOM))
    }
}

#[cfg(test)]
#[path = "functions_tests.rs"]
mod tests;
