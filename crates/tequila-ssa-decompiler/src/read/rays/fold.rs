//! What is known of an operation when some of its operands are: only what
//! turns up where the numbers of a walk become answers.

use crate::clean::{Clean, Compare, Op, Scalar, Ty, Value};

pub(super) enum Folded {
    Same(Value),
    /// The bits of a constant.
    Number(u32),
    Not(Value),
    /// The same choice between other values.
    Again(Value, [Value; 2]),
}

pub(super) fn fold(p: &Clean, op: Op, ty: Ty, args: &[Value]) -> Option<Folded> {
    use Folded::*;
    let k = |n: usize| args.get(n).and_then(|&a| p.constant(a));
    let one = |n: usize| args.get(n).copied().map(Same);
    let against = |a: Value, b: Value| p.def(a).op == Op::BoolNot && p.def(a).args[0] == b;
    match op {
        Op::Bits => match k(0) {
            Some(b) => Some(Number(b)),
            None => {
                let d = p.def(args[0]);
                if d.ty == ty {
                    return one(0);
                }
                (d.op == Op::Bits && p.ty(d.args[0]) == ty).then_some(Same(d.args[0]))
            }
        },
        Op::BoolNot => match k(0) {
            Some(b) => Some(Number(u32::from(b == 0))),
            None => Some(p.def(args[0])).filter(|d| d.op == Op::BoolNot).map(|d| Same(d.args[0])),
        },
        Op::BoolAnd | Op::BoolOr => {
            let stays = u32::from(op == Op::BoolAnd);
            match (k(0), k(1)) {
                (Some(a), _) if a == stays => one(1),
                (_, Some(b)) if b == stays => one(0),
                (Some(_), _) | (_, Some(_)) => Some(Number(1 - stays)),
                _ if args[0] == args[1] => one(0),
                _ if against(args[0], args[1]) || against(args[1], args[0]) => Some(Number(1 - stays)),
                _ => None,
            }
        }
        Op::Select => {
            let d = p.def(args[0]);
            if d.op == Op::BoolNot {
                return Some(Again(d.args[0], [args[2], args[1]]));
            }
            if let Some(c) = k(0) {
                return one(if c != 0 { 1 } else { 2 });
            }
            if args[1] == args[2] || k(1).is_some() && k(1) == k(2) {
                return one(1);
            }
            // Asked again in an arm, the answer is known.
            for (n, arm) in [(1, 1), (2, 2)] {
                let d = p.def(args[n]);
                if d.op == Op::Select && d.args[0] == args[0] {
                    return Some(Again(args[0], [args[1], args[2]].map(|a| if a == args[n] { d.args[arm] } else { a })));
                }
            }
            match (ty.scalar == Scalar::Bool, k(1), k(2)) {
                (true, Some(1), Some(0)) => one(0),
                (true, Some(0), Some(1)) => Some(Not(args[0])),
                _ => None,
            }
        }
        Op::And if k(0) == Some(0) || k(1) == Some(0) => Some(Number(0)),
        Op::Or | Op::Xor | Op::IntAdd if ty.scalar == Scalar::U32 => match (k(0), k(1)) {
            (Some(0), _) => one(1),
            (_, Some(0)) => one(0),
            _ => None,
        },
        Op::Compare(how) => compared(p, how, args[0], args[1]),
        _ => None,
    }
}

fn compared(p: &Clean, how: Compare, a: Value, b: Value) -> Option<Folded> {
    let answer = |a: u32, b: u32| {
        Some(match how {
            Compare::IntEq => a == b,
            Compare::IntNe => a != b,
            Compare::UnsignedLt => a < b,
            Compare::UnsignedLe => a <= b,
            Compare::SignedLt => (a as i32) < b as i32,
            Compare::SignedLe => a as i32 <= b as i32,
            _ => return None,
        })
    };
    if let (Some(a), Some(b)) = (p.constant(a), p.constant(b)) {
        return answer(a, b).map(|r| Folded::Number(u32::from(r)));
    }
    // One of two numbers against a third asks what chose between them.
    let (x, k, left) = match (p.constant(a), p.constant(b)) {
        (None, Some(k)) => (a, k, true),
        (Some(k), None) => (b, k, false),
        _ => return None,
    };
    let d = p.def(x);
    if d.op != Op::Select {
        return None;
    }
    let (yes, no) = (p.constant(d.args[1])?, p.constant(d.args[2])?);
    let ask = |v: u32| if left { answer(v, k) } else { answer(k, v) };
    Some(match (ask(yes)?, ask(no)?) {
        (true, false) => Folded::Same(d.args[0]),
        (false, true) => Folded::Not(d.args[0]),
        (r, _) => Folded::Number(u32::from(r)),
    })
}
