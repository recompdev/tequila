//! Scalar lines, and vector lines on whole words.

use super::*;
use crate::clean::Compare as C;

/// The compare a name asks for, whether its operands change places, and
/// whether the answer is the opposite.
pub(super) fn compare_of(cond: &str, ty: &str) -> Option<(C, bool, bool)> {
    let float = ty.starts_with('f');
    let signed = ty.starts_with('i');
    let lt = if float { C::FloatLt } else if signed { C::SignedLt } else { C::UnsignedLt };
    let le = if float { C::FloatLe } else if signed { C::SignedLe } else { C::UnsignedLe };
    Some(match cond {
        "lt" => (lt, false, false),
        "le" => (le, false, false),
        "gt" => (lt, true, false),
        "ge" => (le, true, false),
        "eq" => (if float { C::FloatEq } else { C::IntEq }, false, false),
        "ne" | "lg" if !float => (C::IntNe, false, false),
        "lg" => (C::FloatLtGt, false, false),
        "neq" => (C::FloatNe, false, false),
        "nlt" => (lt, false, true),
        "nle" => (le, false, true),
        "ngt" => (lt, true, true),
        "nge" => (le, true, true),
        "nlg" => (C::FloatLtGt, false, true),
        "o" => (C::FloatOrdered, false, false),
        "u" => (C::FloatOrdered, false, true),
        _ => return None,
    })
}

impl Lift<'_, '_> {
    /// `swapped`: the console compiler has put the operands the other way
    /// round than the source.
    pub(super) fn compared(
        &mut self,
        (cond, ty): (&str, &str),
        s: Scalar,
        a: Value,
        b: Value,
        swapped: bool,
    ) -> Result<Value, Refused> {
        let Some((c, turned, not)) = compare_of(cond, ty) else { return self.refuse(format!("the compare {cond}_{ty}")) };
        let (a, b) = if turned { (b, a) } else { (a, b) };
        let v = self.compare(c, s, a, b);
        if turned != swapped {
            self.d.p.turned.insert(v);
        }
        Ok(if not { self.negated(v) } else { v })
    }

    /// Whether two integers of 64 bits are the same: both halves are.
    pub(super) fn compared_long(
        &mut self,
        name: &str,
        (cond, ty): (&str, &str),
        src: &[Operand],
        line: &Line,
    ) -> Result<Value, Refused> {
        let op = match (cond, ty) {
            ("eq", "u64" | "i64") => C::IntEq,
            ("ne" | "lg", "u64" | "i64") => C::IntNe,
            _ => return self.ordered_long(name, (cond, ty), src, line),
        };
        let mut both = [Value::NONE; 2];
        for (k, half) in (0..).zip(&mut both) {
            let (a, b) = (self.operand(&src[0], k, line)?, self.operand(&src[1], k, line)?);
            // A number stands second in a source.
            let (a, b) = if self.known(a).is_some() { (b, a) } else { (a, b) };
            *half = self.compare(op, Scalar::U32, a, b);
        }
        Ok(self.push(if op == C::IntEq { Op::BoolAnd } else { Op::BoolOr }, Ty::BOOL, &both, None))
    }

    /// `(a OP b)` for the operations that scalar and vector lines share.
    pub(super) fn plain_int(&mut self, stem: &str, a: Value, b: Value) -> Option<Value> {
        let op = match stem {
            "add" | "add_nc" => Op::IntAdd,
            "sub" | "sub_nc" => Op::IntSub,
            "subrev_nc" | "subrev" => return Some(self.int(Op::IntSub, &[b, a])),
            "and" => Op::And,
            "or" => Op::Or,
            "xor" => Op::Xor,
            "min_u32" => Op::UnsignedMin,
            "max_u32" => Op::UnsignedMax,
            "min_i32" => Op::SignedMin,
            "max_i32" => Op::SignedMax,
            "lshl" => Op::ShiftLeft,
            "lshr" => Op::ShiftRight,
            "ashr" => Op::ShiftRightSigned,
            "lshlrev" => return Some(self.int(Op::ShiftLeft, &[b, a])),
            "lshrrev" => return Some(self.int(Op::ShiftRight, &[b, a])),
            "ashrrev" => return Some(self.int(Op::ShiftRightSigned, &[b, a])),
            "mul_lo_u32" | "mul_lo_i32" | "mul_i32" => Op::IntMul,
            "mul_hi_u32" => Op::UnsignedMulHigh,
            "mul_hi_i32" => Op::SignedMulHigh,
            "mul_u32_u24" => Op::UnsignedMul24,
            "mul_i32_i24" => Op::SignedMul24,
            "bfm" => Op::BitMask,
            "andn2" => {
                let n = self.int(Op::Not, &[b]);
                return Some(self.int(Op::And, &[a, n]));
            }
            "orn2" => {
                let n = self.int(Op::Not, &[b]);
                return Some(self.int(Op::Or, &[a, n]));
            }
            "xnor" | "nand" | "nor" => {
                let op = [("xnor", Op::Xor), ("nand", Op::And), ("nor", Op::Or)].into_iter().find(|o| o.0 == stem)?.1;
                let r = self.int(op, &[a, b]);
                return Some(self.int(Op::Not, &[r]));
            }
            _ => return None,
        };
        Some(self.int(op, &[a, b]))
    }

    fn unary_int(&mut self, stem: &str, a: Value) -> Option<Value> {
        if let ("brev" | "bfrev", Some(k)) = (stem, self.known(a)) {
            return Some(self.word(k.reverse_bits()));
        }
        let op = match stem {
            "not" => Op::Not,
            "brev" | "bfrev" => Op::ReverseBits,
            "ff1_i32" | "ffbl" => Op::LowestBit,
            "flbit_i32" | "ffbh_u32" => Op::LeadingZeros,
            "bcnt1_i32" => Op::CountBits,
            "abs" => Op::SignedAbs,
            _ => return None,
        };
        Some(self.int(op, &[a]))
    }

    pub(super) fn scalar(
        &mut self,
        name: &str,
        dst: Option<&Operand>,
        src: &[Operand],
        imm: Option<u16>,
        line: &Line,
        uses: &Uses,
    ) -> Result<(), Refused> {
        let stem = &name[2..];
        let wide = match dst {
            Some(&Operand::Scalar { dwords, .. }) => dwords,
            _ => 1,
        };
        // On lanes: a mask is the operand.
        if stem == "bcnt1_i32_b64" || stem == "bcnt1_i32_b32" && !uses.conds.is_empty() {
            if uses.conds.is_empty() {
                return self.refuse("bits counted in 64 bits");
            }
            let r = self.counted(Counts::All, uses, line)?;
            if self.answers(line) {
                // Some lane is counted.
                let some = if self.d.p.def(r).op == Op::CountLanes {
                    let c = self.d.p.def(r).args[0];
                    self.push(Op::AnyLane, Ty::BOOL, &[c], None)
                } else {
                    let zero = self.word(0);
                    self.compare(C::IntNe, Scalar::U32, r, zero)
                };
                self.answer(line, some);
            }
            return self.scalar_done(dst, &[r], line);
        }
        if stem.starts_with("ff1_i32") && !uses.conds.is_empty() {
            let r = self.counted(Counts::First, uses, line)?;
            return self.scalar_done(dst, &[r], line);
        }
        if stem.starts_with("ff1_i32") && wide == 1 && stem.ends_with("b64") {
            return self.refuse("the number of the first lane");
        }
        let mut args = Vec::new();
        for s in src {
            args.push(self.operand(s, 0, line)?);
        }
        if let Some(i) = imm {
            let i = self.word(i32::from(i as i16) as u32);
            return self.scalar_constant(stem, dst, &args, i, line, uses);
        }
        if stem.starts_with("cmp_") || stem.starts_with("bitcmp") {
            let mut parts = stem.split('_').skip(1);
            let (cond, ty) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            if ty.ends_with("64") {
                let v = self.compared_long(name, (cond, ty), src, line)?;
                self.answer(line, v);
                return Ok(());
            }
            let v = if let Some(kind) = stem.strip_prefix("bitcmp") {
                let bit = self.int(Op::ShiftRight, &args);
                let one = self.word(1);
                let bit = self.int(Op::And, &[bit, one]);
                let want = self.word(u32::from(kind.starts_with('1')));
                self.compare(C::IntEq, Scalar::U32, bit, want)
            } else {
                self.compared((cond, ty), Scalar::U32, args[0], args[1], self.selects)?
            };
            self.answer(line, v);
            return Ok(());
        }
        let (stem2, bits) = stem.rsplit_once('_').unwrap_or((stem, ""));
        if stem2 == "mov" || stem2 == "cselect" {
            let when = if stem2 == "cselect" { Some(self.taken(uses, line)?) } else { None };
            let mut all = Vec::new();
            for k in 0..wide {
                let a = self.operand(&src[0], k, line)?;
                all.push(match when {
                    Some(c) => {
                        let b = self.operand(&src[1], k, line)?;
                        self.select(c, a, b)
                    }
                    None => a,
                });
            }
            return self.scalar_done(dst, &all, line);
        }
        if let ("bitset0" | "bitset1", "b32", Some(dst)) = (stem2, bits, dst) {
            // One bit of what the register holds.
            let old = self.operand(dst, 0, line)?;
            let one = self.word(1);
            let bit = match self.known(args[0]) {
                Some(k) => self.word(1 << (k & 31)),
                None => self.int(Op::ShiftLeft, &[one, args[0]]),
            };
            let r = match (stem2, self.known(bit)) {
                ("bitset1", _) => self.int(Op::Or, &[old, bit]),
                (_, Some(k)) => {
                    let rest = self.word(!k);
                    self.int(Op::And, &[old, rest])
                }
                _ => {
                    let rest = self.int(Op::Not, &[bit]);
                    self.int(Op::And, &[old, rest])
                }
            };
            return self.scalar_done(Some(dst), &[r], line);
        }
        let logic = ["and", "or", "xor", "andn2", "orn2", "not", "nand", "nor", "xnor"].contains(&stem2);
        if bits.ends_with("64") && !logic {
            if self.scalar_long(stem2, dst, src, line)?.is_some() {
                return Ok(());
            }
            return self.refuse(format!("the 64-bit line {name}"));
        }
        let mut all = Vec::new();
        for k in 0..wide {
            let a = self.operand(&src[0], k, line)?;
            let r = match src.get(1) {
                Some(s) => {
                    let b = self.operand(s, k, line)?;
                    self.scalar_two(stem, stem2, a, b, line, uses)?
                }
                None => match self.unary_int(stem2, a) {
                    Some(v) => v,
                    None if stem.starts_with("sext_i32_") => {
                        let (zero, n) = (self.word(0), self.word(if stem.ends_with("i8") { 8 } else { 16 }));
                        self.int(Op::SignedField, &[a, zero, n])
                    }
                    None => return self.refuse(name),
                },
            };
            all.push(r);
        }
        if self.answers(line) && !line.writes.iter().any(|w| w.0.is_flag() && self.of[w.1.0 as usize].is_some()) {
            let zero = self.word(0);
            let mut some = all[0];
            for &w in &all[1..] {
                some = self.int(Op::Or, &[some, w]);
            }
            let v = self.compare(C::IntNe, Scalar::U32, some, zero);
            self.answer(line, v);
        }
        self.scalar_done(dst, &all, line)
    }

    /// One word of a scalar line on two operands, with its answer where that
    /// is not "the result is not zero".
    fn scalar_two(
        &mut self,
        stem: &str,
        stem2: &str,
        a: Value,
        b: Value,
        line: &Line,
        uses: &Uses,
    ) -> Result<Value, Refused> {
        let asked = self.answers(line);
        Ok(match stem {
            "bfe_u32" | "bfe_i32" => {
                // The place in the low half, the width in the high one.
                let d = *self.d.p.def(b);
                let small = |s: &Self, v: Value| crate::range::top(&s.d.p, v) < 1 << 16;
                // `x & ((1 << n) - 1)`: the lowest bits, as many as `n`.
                if stem == "bfe_u32"
                    && d.op == Op::ShiftLeft
                    && self.known(d.args[1]) == Some(16)
                    && crate::range::top(&self.d.p, d.args[0]) < 32
                {
                    let none = self.word(0);
                    let mask = self.int(Op::BitMask, &[d.args[0], none]);
                    return Ok(self.int(Op::And, &[a, mask]));
                }
                let (first, count) = match self.known(b) {
                    Some(field) => (self.word(field & 31), self.word(field >> 16 & 127)),
                    None if d.op == Op::Or && small(self, d.args[0]) => match self.known(d.args[1]) {
                        Some(k) if k & 0xFFFF == 0 => (d.args[0], self.word(k >> 16 & 127)),
                        _ => return self.moving_field(stem, a, b),
                    },
                    None => return self.moving_field(stem, a, b),
                };
                let op = if stem == "bfe_u32" { Op::UnsignedField } else { Op::SignedField };
                self.int(op, &[a, first, count])
            }
            "lshl1_add_u32" | "lshl2_add_u32" | "lshl3_add_u32" | "lshl4_add_u32" => {
                let by = self.word(u32::from(stem.as_bytes()[4] - b'0'));
                let a = self.int(Op::ShiftLeft, &[a, by]);
                if asked {
                    return self.refuse("the carry of a shifted sum");
                }
                self.int(Op::IntAdd, &[a, b])
            }
            "addc_u32" => {
                let c = self.taken(uses, line)?;
                self.sum_with_carry(a, b, c, line)
            }
            "pack_ll_b32_b16" | "pack_lh_b32_b16" | "pack_hh_b32_b16" => {
                let (x, y) = (stem.as_bytes()[5] == b'h', stem.as_bytes()[6] == b'h');
                let (a, b) = (self.half(a, x, Scalar::U16), self.half(b, y, Scalar::U16));
                self.push(Op::PackHalves, Ty::U32, &[a, b], Some(Scalar::U16))
            }
            "absdiff_i32" => {
                let d = self.int(Op::IntSub, &[a, b]);
                self.int(Op::SignedAbs, &[d])
            }
            _ => {
                let long = stem2.starts_with("min") || stem2.starts_with("max") || stem2.starts_with("mul");
                let Some(v) = self.plain_int(if long { stem } else { stem2 }, a, b) else {
                    return self.refuse(format!("s_{stem}"));
                };
                if asked {
                    let answer = match stem {
                        "add_u32" => self.push(Op::AddCarries, Ty::BOOL, &[a, b], Some(Scalar::U32)),
                        "sub_u32" => self.push(Op::SubBorrows, Ty::BOOL, &[a, b], Some(Scalar::U32)),
                        "add_i32" | "sub_i32" => return self.refuse("the overflow of a signed sum"),
                        "min_u32" => self.compare(C::UnsignedLt, Scalar::U32, a, b),
                        "min_i32" => self.compare(C::SignedLt, Scalar::U32, a, b),
                        "max_u32" => self.compare(C::UnsignedLt, Scalar::U32, b, a),
                        "max_i32" => self.compare(C::SignedLt, Scalar::U32, b, a),
                        _ => return Ok(v),
                    };
                    self.answer(line, answer);
                }
                v
            }
        })
    }

    pub(super) fn sum_with_carry(&mut self, a: Value, b: Value, c: Value, line: &Line) -> Value {
        let s = self.int(Op::IntAdd, &[a, b]);
        let (one, zero) = (self.word(1), self.word(0));
        let c = self.push(Op::Select, Ty::U32, &[c, one, zero], None);
        let r = self.int(Op::IntAdd, &[s, c]);
        if self.answers(line) {
            let x = self.push(Op::AddCarries, Ty::BOOL, &[a, b], Some(Scalar::U32));
            let y = self.push(Op::AddCarries, Ty::BOOL, &[s, c], Some(Scalar::U32));
            let v = self.push(Op::BoolOr, Ty::BOOL, &[x, y], None);
            self.answer(line, v);
        }
        r
    }

    /// The forms with a 16-bit constant.
    fn scalar_constant(
        &mut self,
        stem: &str,
        dst: Option<&Operand>,
        args: &[Value],
        imm: Value,
        line: &Line,
        uses: &Uses,
    ) -> Result<(), Refused> {
        if let Some(rest) = stem.strip_prefix("cmpk_") {
            let (cond, ty) = rest.split_once('_').unwrap_or((rest, ""));
            let bits = self.known(imm).unwrap_or(0);
            let imm = if ty.starts_with('u') { self.word(bits & 0xFFFF) } else { imm };
            let v = self.compared((cond, ty), Scalar::U32, args[0], imm, false)?;
            self.answer(line, v);
            return Ok(());
        }
        let Some(to) = dst else { return self.refuse(format!("s_{stem}")) };
        let v = match stem {
            "movk_i32" => imm,
            "cmovk_i32" => {
                let old = self.operand(to, 0, line)?;
                let c = self.taken(uses, line)?;
                self.select(c, imm, old)
            }
            "addk_i32" | "mulk_i32" => {
                if self.answers(line) {
                    return self.refuse("the overflow of a signed sum");
                }
                let old = self.operand(to, 0, line)?;
                self.int(if stem == "addk_i32" { Op::IntAdd } else { Op::IntMul }, &[old, imm])
            }
            _ => return self.refuse(format!("s_{stem}")),
        };
        self.scalar_done(dst, &[v], line)
    }

    fn scalar_done(&mut self, dst: Option<&Operand>, all: &[Value], line: &Line) -> Result<(), Refused> {
        if let Some(d) = dst {
            self.result(d, all, line);
        }
        Ok(())
    }

    /// Vector lines on whole words; `None` where the name is none of them.
    pub(super) fn vector_int(&mut self, stem: &str, a: &[Value]) -> Result<Option<Value>, Refused> {
        let long = ["min_", "max_", "mul_"].iter().any(|p| stem.starts_with(p));
        let (stem2, bits) = stem.rsplit_once('_').unwrap_or((stem, ""));
        if !matches!(bits, "b32" | "u32" | "i32" | "u24" | "i24") {
            return Ok(None);
        }
        if let [x, y] = *a
            && let Some(v) = self.plain_int(if long { stem } else { stem2 }, x, y)
        {
            return Ok(Some(v));
        }
        if let [x] = *a
            && stem == "ffbh_i32"
        {
            // From the top the first bit that is not the sign.
            let k = self.word(31);
            let sign = self.int(Op::ShiftRightSigned, &[x, k]);
            let rest = self.int(Op::Xor, &[x, sign]);
            return Ok(Some(self.int(Op::LeadingZeros, &[rest])));
        }
        if let [x] = *a {
            return Ok(self.unary_int(if stem == "ffbh_u32" { stem } else { stem2 }, x));
        }
        let mut two = |f: Op, s: Op, x: [Value; 3]| {
            let r = self.int(f, &[x[0], x[1]]);
            self.int(s, &[r, x[2]])
        };
        let three = |a: &[Value]| [a[0], a[1], a[2]];
        Ok(Some(match stem {
            "lshl_add_u32" => two(Op::ShiftLeft, Op::IntAdd, three(a)),
            "add_lshl_u32" => two(Op::IntAdd, Op::ShiftLeft, three(a)),
            "lshl_or_b32" => two(Op::ShiftLeft, Op::Or, three(a)),
            "and_or_b32" => two(Op::And, Op::Or, three(a)),
            "or3_b32" => two(Op::Or, Op::Or, three(a)),
            "add3_u32" => two(Op::IntAdd, Op::IntAdd, three(a)),
            "xor3_b32" => two(Op::Xor, Op::Xor, three(a)),
            "xad_u32" => two(Op::Xor, Op::IntAdd, three(a)),
            "mad_u32_u24" => two(Op::UnsignedMul24, Op::IntAdd, three(a)),
            "mad_i32_i24" => two(Op::SignedMul24, Op::IntAdd, three(a)),
            "min3_u32" => two(Op::UnsignedMin, Op::UnsignedMin, three(a)),
            "max3_u32" => two(Op::UnsignedMax, Op::UnsignedMax, three(a)),
            "min3_i32" => two(Op::SignedMin, Op::SignedMin, three(a)),
            "max3_i32" => two(Op::SignedMax, Op::SignedMax, three(a)),
            "perm_b32" => {
                let Some(picks) = self.known(a[2]) else { return self.refuse("bytes picked by a word that changes") };
                self.bytes_of(a[0], a[1], picks)?
            }
            "bcnt_u32_b32" => {
                let n = self.int(Op::CountBits, &[a[0]]);
                self.int(Op::IntAdd, &[n, a[1]])
            }
            "bfe_u32" => self.int(Op::UnsignedField, a),
            "bfe_i32" => self.int(Op::SignedField, a),
            "bfi_b32" => self.int(Op::SelectBits, a),
            "med3_u32" => self.middle(a, Op::UnsignedMin, Op::UnsignedMax),
            "med3_i32" => self.middle(a, Op::SignedMin, Op::SignedMax),
            "alignbit_b32" | "alignbyte_b32" => {
                let by = self.known(a[2]).map(|n| if stem == "alignbit_b32" { n & 31 } else { (n & 3) * 8 });
                let Some(by) = by else {
                    let three = self.word(3);
                    let by = if stem == "alignbit_b32" { a[2] } else { self.int(Op::ShiftLeft, &[a[2], three]) };
                    return Ok(Some(self.between(a[0], a[1], by)));
                };
                if by == 0 {
                    return Ok(Some(a[1]));
                }
                let (up, down) = (self.word(32 - by), self.word(by));
                let high = self.int(Op::ShiftLeft, &[a[0], up]);
                let low = self.int(Op::ShiftRight, &[a[1], down]);
                self.int(Op::Or, &[high, low])
            }
            _ => return Ok(None),
        }))
    }

    /// The word each byte of which is a byte of `high` (4 to 7), of `low` (0 to
    /// 3), or 0 (12).
    fn bytes_of(&mut self, high: Value, low: Value, picks: u32) -> Result<Value, Refused> {
        let half = |p: u32| match p {
            0x0100 => Some((low, false)),
            0x0302 => Some((low, true)),
            0x0504 => Some((high, false)),
            0x0706 => Some((high, true)),
            _ => None,
        };
        if let (Some(l), Some(h)) = (half(picks & 0xFFFF), half(picks >> 16)) {
            let (l, h) = (self.half(l.0, l.1, Scalar::U16), self.half(h.0, h.1, Scalar::U16));
            return Ok(self.halves(l, h));
        }
        // Bytes of one word that move by the same way are one part of it.
        let mut parts: Vec<(Value, i32, u32)> = Vec::new();
        for (k, from) in picks.to_le_bytes().into_iter().enumerate() {
            let (word, byte) = match from {
                0..4 => (low, from),
                4..8 => (high, from - 4),
                12 => continue,
                _ => return self.refuse("bytes picked by their signs"),
            };
            let (up, own) = (8 * (k as i32 - i32::from(byte)), 0xFF << (8 * k));
            match parts.iter_mut().find(|p| (p.0, p.1) == (word, up)) {
                Some(p) => p.2 |= own,
                None => parts.push((word, up, own)),
            }
        }
        parts.sort_by_key(|p| p.0 != high);
        let mut all = None;
        for (word, up, kept) in parts {
            let by = self.word(up.unsigned_abs());
            let (moved, whole) = match up {
                0 => (word, u32::MAX),
                1.. => (self.int(Op::ShiftLeft, &[word, by]), u32::MAX << up),
                _ => (self.int(Op::ShiftRight, &[word, by]), u32::MAX >> -up),
            };
            let kept = self.word(kept);
            let part = if self.known(kept) == Some(whole) { moved } else { self.int(Op::And, &[moved, kept]) };
            all = Some(all.map_or(part, |v| self.int(Op::Or, &[v, part])));
        }
        Ok(all.unwrap_or_else(|| self.word(0)))
    }

    /// `old` with byte `at` the float `x`, rounded and held to 0..255.
    pub(super) fn byte_into(&mut self, x: Value, at: u32, old: Value) -> Value {
        let (most, by) = (self.word(255), self.word(8 * at));
        let whole = self.float(Op::RoundEven, Scalar::F32, &[x]);
        let whole = self.push(Op::FloatToUnsigned, Ty::U32, &[whole], Some(Scalar::F32));
        let held = self.int(Op::UnsignedMin, &[whole, most]);
        let own = self.int(Op::ShiftLeft, &[held, by]);
        if self.known(old) == Some(0) {
            return own;
        }
        let below = crate::range::top(&self.d.p, old);
        let rest = if below.checked_shr(8 * at) == Some(0) {
            old
        } else {
            let others = self.word(!(0xFF << (8 * at)));
            self.int(Op::And, &[old, others])
        };
        self.int(Op::Or, &[rest, own])
    }

    /// The middle of three: a clamp where two are constants.
    fn middle(&mut self, a: &[Value], min: Op, max: Op) -> Value {
        let fixed: Vec<usize> = (0..3).filter(|&k| self.known(a[k]).is_some()).collect();
        if let [x, y] = fixed[..] {
            let (p, q) = (self.known(a[x]).unwrap_or(0), self.known(a[y]).unwrap_or(0));
            let in_order = if min == Op::SignedMin { (p as i32) <= q as i32 } else { p <= q };
            let (lo, hi) = if in_order { (a[x], a[y]) } else { (a[y], a[x]) };
            let v = self.int(max, &[a[3 - x - y], lo]);
            return self.int(min, &[v, hi]);
        }
        let (low, high) = (self.int(min, &[a[0], a[1]]), self.int(max, &[a[0], a[1]]));
        let high = self.int(min, &[high, a[2]]);
        self.int(max, &[low, high])
    }
}
