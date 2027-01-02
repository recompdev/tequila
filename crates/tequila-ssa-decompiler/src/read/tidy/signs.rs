//! What the console does on a float's bits and a source writes as arithmetic.

use crate::clean::{Clean, Op, Scalar, Ty, Value};
use crate::rules::{Rule, Term, rewrite};

const X: Term = Term::Any(0);
const SIGN: Term = Term::Bits(Scalar::U32, 1 << 31);
const REST: Term = Term::Bits(Scalar::U32, !(1 << 31));
const WORD: Term = Term::Op(Op::Bits, Some(Scalar::U32), &[X]);
const ABS: Term = Term::Op(Op::FloatAbs, None, &[X]);

/// The float whose bits are `word` changed.
const fn float(word: &'static [Term]) -> Term {
    Term::Op(Op::Bits, Some(Scalar::F32), word)
}

const fn word(op: Op, args: &'static [Term]) -> Term {
    Term::Op(op, Some(Scalar::U32), args)
}

fn of_float(p: &Clean, v: &[Value; 4]) -> bool {
    p.ty(v[0]) == Ty::F32
}

const RULES: &[Rule] = &[
    Rule::new("|x|", float(&[word(Op::And, &[WORD, REST])]), ABS).when(of_float),
    Rule::new("|x|, mask first", float(&[word(Op::And, &[REST, WORD])]), ABS).when(of_float),
    Rule::new("-|x|", float(&[word(Op::Or, &[WORD, SIGN])]), Term::Op(Op::FloatNeg, None, &[ABS])).when(of_float),
    Rule::new("-|x|, mask first", float(&[word(Op::Or, &[SIGN, WORD])]), Term::Op(Op::FloatNeg, None, &[ABS]))
        .when(of_float),
    Rule::new("-x", float(&[word(Op::Xor, &[WORD, SIGN])]), Term::Op(Op::FloatNeg, None, &[X])).when(of_float),
    Rule::new("-x, mask first", float(&[word(Op::Xor, &[SIGN, WORD])]), Term::Op(Op::FloatNeg, None, &[X]))
        .when(of_float),
];

pub(super) fn signs(p: &mut Clean) -> bool {
    rewrite(p, &[RULES])
}

#[cfg(test)]
mod tests {
    #[test]
    fn rules_that_always_hold() {
        crate::rules::tests::holds(super::RULES);
    }
}
