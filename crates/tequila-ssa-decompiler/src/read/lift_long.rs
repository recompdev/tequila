//! Whole numbers of 64 bits, as the two words the console keeps them in.

use super::super::gfx10::Valu;
use super::*;
use crate::clean::Compare as C;

/// The low word first.
type Long = [Value; 2];

impl Lift<'_, '_> {
    fn long(&mut self, op: &Operand, line: &Line) -> Result<Long, Refused> {
        Ok([self.operand(op, 0, line)?, self.operand(op, 1, line)?])
    }

    /// Two numbers in order: the high words decide unless they are the same.
    pub(super) fn ordered_long(&mut self, name: &str, (cond, ty): (&str, &str), src: &[Operand], line: &Line) -> Result<Value, Refused> {
        let high = match ty {
            "u64" => C::UnsignedLt,
            "i64" => C::SignedLt,
            _ => return self.refuse(format!("the compare {name}")),
        };
        let (a, b) = (self.long(&src[0], line)?, self.long(&src[1], line)?);
        // `a > b` is `b < a`, `a >= b` is `b <= a`.
        let (a, b, low) = match cond {
            "lt" => (a, b, C::UnsignedLt),
            "le" => (a, b, C::UnsignedLe),
            "gt" => (b, a, C::UnsignedLt),
            "ge" => (b, a, C::UnsignedLe),
            _ => return self.refuse(format!("the compare {name}")),
        };
        let less = self.compare(high, Scalar::U32, a[1], b[1]);
        let same = self.compare(C::IntEq, Scalar::U32, a[1], b[1]);
        let rest = self.compare(low, Scalar::U32, a[0], b[0]);
        let rest = self.push(Op::BoolAnd, Ty::BOOL, &[same, rest], None);
        Ok(self.push(Op::BoolOr, Ty::BOOL, &[less, rest], None))
    }

    /// The bits that cross from one word to the other when both move by `by`,
    /// which is under 32: none of them for 0.
    fn across(&mut self, x: Value, by: Value, up: bool) -> Value {
        let (one, all) = (self.word(1), self.word(31));
        let rest = self.int(Op::Xor, &[by, all]);
        let op = if up { Op::ShiftRight } else { Op::ShiftLeft };
        let x = self.int(op, &[x, one]);
        self.int(op, &[x, rest])
    }

    /// The low word of two that move down by less than 32.
    pub(super) fn between(&mut self, high: Value, low: Value, by: Value) -> Value {
        let own = self.int(Op::ShiftRight, &[low, by]);
        let last = self.word(31);
        let by = self.int(Op::And, &[by, last]);
        let more = self.across(high, by, false);
        self.int(Op::Or, &[own, more])
    }

    /// `stem`: "lshl", "lshr" or "ashr".
    fn shifted_long(&mut self, stem: &str, [low, high]: Long, by: Value) -> Option<Long> {
        let (up, down) = (stem == "lshl", if stem == "ashr" { Op::ShiftRightSigned } else { Op::ShiftRight });
        if !["lshl", "lshr", "ashr"].contains(&stem) {
            return None;
        }
        // What is left where a whole word has moved out.
        let empty = |l: &mut Self| {
            let last = l.word(31);
            if stem == "ashr" { l.int(down, &[high, last]) } else { l.word(0) }
        };
        if let Some(n) = self.known(by).map(|n| n & 63) {
            let k = self.word(n & 31);
            return Some(match (n, up) {
                (0, _) => [low, high],
                (32.., true) => [self.word(0), self.int(Op::ShiftLeft, &[low, k])],
                (32.., false) => [self.int(down, &[high, k]), empty(self)],
                (_, true) => {
                    let back = self.word(32 - n);
                    let more = self.int(Op::ShiftRight, &[low, back]);
                    let own = self.int(Op::ShiftLeft, &[high, k]);
                    [self.int(Op::ShiftLeft, &[low, k]), self.int(Op::Or, &[own, more])]
                }
                (_, false) => {
                    let back = self.word(32 - n);
                    let more = self.int(Op::ShiftLeft, &[high, back]);
                    let own = self.int(Op::ShiftRight, &[low, k]);
                    [self.int(Op::Or, &[own, more]), self.int(down, &[high, k])]
                }
            });
        }
        let (last, half, zero) = (self.word(31), self.word(32), self.word(0));
        let (k, far) = (self.int(Op::And, &[by, last]), self.int(Op::And, &[by, half]));
        let far = self.compare(C::IntNe, Scalar::U32, far, zero);
        Some(if up {
            let own = self.int(Op::ShiftLeft, &[low, k]);
            let more = self.across(low, k, true);
            let above = self.int(Op::ShiftLeft, &[high, k]);
            let above = self.int(Op::Or, &[above, more]);
            [self.select(far, zero, own), self.select(far, own, above)]
        } else {
            let own = self.int(down, &[high, k]);
            let more = self.across(high, k, false);
            let below = self.int(Op::ShiftRight, &[low, k]);
            let below = self.int(Op::Or, &[below, more]);
            let empty = empty(self);
            [self.select(far, own, below), self.select(far, empty, own)]
        })
    }

    /// The scalar shifts; `None` where the line is none.
    pub(super) fn scalar_long(&mut self, stem: &str, dst: Option<&Operand>, src: &[Operand], line: &Line) -> Result<Option<()>, Refused> {
        if !["lshl", "lshr", "ashr"].contains(&stem) {
            return Ok(None);
        }
        let (x, by) = (self.long(&src[0], line)?, self.operand(&src[1], 0, line)?);
        let Some(r) = self.shifted_long(stem, x, by) else { return Ok(None) };
        if self.answers(line) {
            let (any, zero) = (self.int(Op::Or, &r), self.word(0));
            let c = self.compare(C::IntNe, Scalar::U32, any, zero);
            self.answer(line, c);
        }
        if let Some(d) = dst {
            self.result(d, &r, line);
        }
        Ok(Some(()))
    }

    /// The vector lines with a result of two words; `None` where it is none.
    pub(super) fn vector_long(&mut self, name: &str, v: &Valu, line: &Line) -> Result<Option<()>, Refused> {
        let shift = match name {
            "v_lshlrev_b64" => Some("lshl"),
            "v_lshrrev_b64" => Some("lshr"),
            "v_ashrrev_i64" => Some("ashr"),
            "v_mad_u64_u32" => None,
            _ => return Ok(None),
        };
        if (v.neg, v.abs, v.omod, v.clamp) != (0, 0, 0, false) {
            return self.refuse(format!("{name} with more than its operands"));
        }
        let made = match shift {
            Some(stem) => {
                let (by, x) = (self.operand(&v.src[0], 0, line)?, self.long(&v.src[1], line)?);
                self.shifted_long(stem, x, by)
            }
            None if self.answers(line) => return self.refuse("the carry of a sum with a product"),
            None => {
                let (a, b) = (self.operand(&v.src[0], 0, line)?, self.operand(&v.src[1], 0, line)?);
                let c = self.long(&v.src[2], line)?;
                let low = self.int(Op::IntMul, &[a, b]);
                let high = self.int(Op::UnsignedMulHigh, &[a, b]);
                let carry = self.push(Op::AddCarries, Ty::BOOL, &[low, c[0]], Some(Scalar::U32));
                let sum = self.int(Op::IntAdd, &[low, c[0]]);
                Some([sum, self.sum_with_carry(high, c[1], carry, line)])
            }
        };
        if let (Some(r), Some(d)) = (made, &v.dst) {
            self.result(d, &r, line);
        }
        Ok(Some(()))
    }

    /// The sum of 1.0 with 64 bits over the wave: how many lanes there are. Such
    /// a small number has a first word of zeros, and its other word is the one
    /// of the same number in 32 bits with a wider exponent.
    pub(super) fn count_as_double(&mut self, src: &Operand, dst: &Operand, line: &Line) -> Result<(), Refused> {
        let x = [self.operand(src, 0, line)?, self.operand(src, 1, line)?];
        if x.map(|w| self.known(w)) != [Some(0), Some(0x3FF0_0000)] {
            return self.refuse("a sum over the wave with 64 bits");
        }
        let one = self.constant(0x3F80_0000, Scalar::F32);
        let count = self.push(Op::Reduce(Scan::FloatAdd), Ty::F32, &[one], Some(Scalar::F32));
        let bits = self.read_as(count, Scalar::U32);
        let (three, wider, none) = (self.word(3), self.word(0x3800_0000), self.word(0));
        let part = self.int(Op::ShiftRight, &[bits, three]);
        let high = self.int(Op::IntAdd, &[part, wider]);
        for w in &line.writes {
            let left = Refused::not_yet(self.at, "a word a step over the wave leaves over");
            self.missing.insert(w.1, left);
        }
        self.result(dst, &[none, high], line);
        self.doubles.insert(high, count);
        Ok(())
    }

    /// Back to 32 bits, of a number that was made from them.
    pub(super) fn from_double(&mut self, v: &Valu, line: &Line) -> Result<(), Refused> {
        let x = [self.operand(&v.src[0], 0, line)?, self.operand(&v.src[0], 1, line)?];
        let made = self.doubles.get(&x[1]).copied().filter(|_| self.known(x[0]) == Some(0));
        match made {
            Some(r) if (v.neg, v.abs) == (0, 0) => self.vector_done("cvt_f32_f64", v, r, line),
            _ => self.refuse("a number of 64 bits with a fraction"),
        }
    }
}
