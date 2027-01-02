//! Vector lines: operand forms, floats, conversions, lanes.

use super::super::gfx10::{Dpp, Valu};
use super::*;

/// How a line reads an operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum As {
    Word,
    Float,
    Half,
    /// An integer of 16 bits.
    Short,
}

/// The type at the end of a name says how its operands are read.
fn operands_of(name: &str) -> As {
    if name.starts_with("v_cvt_") {
        return match name {
            "v_cvt_f16_f32" | "v_cvt_u32_f32" | "v_cvt_i32_f32" | "v_cvt_flr_i32_f32" | "v_cvt_rpi_i32_f32" => As::Float,
            _ if name.ends_with("_f16") => As::Half,
            _ if name.ends_with("_f32") => As::Float,
            "v_cvt_f16_u16" | "v_cvt_f16_i16" => As::Short,
            _ => As::Word,
        };
    }
    let wider = ["v_mad_u32_", "v_mad_i32_", "v_dot", "v_pack_"].iter().any(|n| name.starts_with(n));
    match name.trim_end_matches("_e64").rsplit('_').next() {
        Some("f32") => As::Float,
        Some("f16") => As::Half,
        Some("u16" | "i16" | "b16") if !wider => As::Short,
        _ => As::Word,
    }
}

impl Lift<'_, '_> {
    /// A 16-bit half of a word.
    pub(super) fn half(&mut self, v: Value, high: bool, s: Scalar) -> Value {
        if let Some(bits) = self.known(v) {
            return self.constant(bits >> (16 * u32::from(high)) & 0xFFFF, s);
        }
        let d = *self.d.p.def(v);
        if d.op == Op::PackHalves {
            let part = d.args[usize::from(high)];
            return self.read_as(part, s);
        }
        self.push(Op::Half(u8::from(high)), Ty::one(s), &[v], Some(Scalar::U32))
    }

    /// Two halves as a word.
    pub(super) fn halves(&mut self, low: Value, high: Value) -> Value {
        if let (Some(l), Some(h)) = (self.known(low), self.known(high)) {
            return self.word(l & 0xFFFF | h << 16);
        }
        self.push(Op::PackHalves, Ty::U32, &[low, high], Some(Scalar::U16))
    }

    /// The lane that `v_readlane_b32` reads: the console takes the low bits of the
    /// number, as many as the wave needs, so one past the wave comes round. Said
    /// only where the number may be past it.
    fn lane_number(&mut self, number: Value) -> Value {
        let last = if self.native.wave64 { 63 } else { 31 };
        let p = &self.d.p;
        let d = p.def(number);
        // The first lane that runs is one, whatever helper lanes make of it.
        let first = d.op == Op::FirstLane && p.def(d.args[0]).op == Op::LaneIndex;
        if first || crate::range::top(p, number) <= last {
            return number;
        }
        let last = self.word(last);
        self.int(Op::And, &[number, last])
    }

    /// Operand `k` with everything the line does to it first.
    fn source(&mut self, name: &str, v: &Valu, k: usize, line: &Line, how: As) -> Result<Value, Refused> {
        let mut x = self.operand(&v.src[k], 0, line)?;
        if k == 0 {
            match v.dpp {
                None => {}
                // Both flags: the register of a lane that does not run is read
                // too, which is what the author's read across the quad gives.
                // Neither: a difference across the quad.
                Some(Dpp::Row { ctrl, bound_ctrl, fi, row_mask: 15, bank_mask: 15 }) if ctrl < 0x100 && bound_ctrl == fi => {
                    x = self.push(Op::QuadSwizzle(ctrl as u8), Ty::U32, &[x], Some(Scalar::U32));
                }
                Some(_) => return self.refuse("a word taken from another lane of the row"),
            }
        }
        let half_constant = matches!(v.src[k], Operand::Const(240..=248));
        if let Some(s) = v.sdwa.filter(|_| k < 2) {
            let sel = s.src_sel[k];
            let signed = s.sext >> k & 1 == 1;
            x = match (sel, how) {
                (6, _) => x,
                (4 | 5, As::Half | As::Short) => return self.signs(v, k, x, sel == 5, half_constant, how),
                _ => {
                    let (first, count) = if sel < 4 { (8 * u32::from(sel), 8) } else { (16 * u32::from(sel - 4), 16) };
                    let (first, count) = (self.word(first), self.word(count));
                    self.int(if signed { Op::SignedField } else { Op::UnsignedField }, &[x, first, count])
                }
            };
        }
        let _ = name;
        let high = v.sdwa.is_none() && v.opsel >> k & 1 == 1;
        self.signs(v, k, x, high, half_constant, how)
    }

    fn signs(&mut self, v: &Valu, k: usize, x: Value, high: bool, half: bool, how: As) -> Result<Value, Refused> {
        let (abs, neg) = (v.abs >> k & 1 == 1, v.neg >> k & 1 == 1);
        let (mut x, s) = match how {
            As::Word if abs || neg => (x, Scalar::F32),
            As::Word => return Ok(x),
            As::Float => (x, Scalar::F32),
            As::Half => (self.half_source(x, high, half), Scalar::F16),
            As::Short if abs || neg || half => return self.refuse("a sign or a float on an integer of 16 bits"),
            As::Short => return Ok(self.half(x, high, Scalar::U16)),
        };
        if abs {
            x = self.float(Op::FloatAbs, s, &[x]);
        }
        if neg {
            x = self.float(Op::FloatNeg, s, &[x]);
        }
        Ok(x)
    }

    /// A 16-bit float operand. The constants of the code stand for themselves,
    /// not for the low half of a 32-bit float.
    fn half_source(&mut self, x: Value, high: bool, constant: bool) -> Value {
        match self.known(x).filter(|_| constant) {
            Some(bits) => {
                let f = f32::from_bits(bits);
                let half = [
                    (0.5, 0x3800),
                    (1.0, 0x3C00),
                    (2.0, 0x4000),
                    (4.0, 0x4400),
                ];
                let own = half.iter().find(|h| h.0 == f.abs()).map_or(0x3118, |h| h.1);
                self.constant(own | u32::from(f < 0.0) << 15, Scalar::F16)
            }
            None => self.half(x, high, Scalar::F16),
        }
    }

    /// One operation over the lanes that run here.
    pub(super) fn over_wave(
        &mut self,
        name: &str,
        below: bool,
        src: &Operand,
        dst: &Operand,
        line: &Line,
        uses: &Uses,
    ) -> Result<(), Refused> {
        let c = self.taken(uses, line)?;
        if uses.over != Over::Here || self.known(c) != Some(1) {
            return self.refuse("an operation over some of the lanes that run");
        }
        if name == "v_add_f64" && !below {
            return self.count_as_double(src, dst, line);
        }
        let (how, s) = match name {
            "v_add_f32" => (Scan::FloatAdd, Scalar::F32),
            "v_min_f32" => (Scan::FloatMin, Scalar::F32),
            "v_max_f32" => (Scan::FloatMax, Scalar::F32),
            "v_add_f16" => (Scan::FloatAdd, Scalar::F16),
            "v_min_f16" => (Scan::FloatMin, Scalar::F16),
            "v_max_f16" => (Scan::FloatMax, Scalar::F16),
            // With a carry it is the low word of a longer sum.
            "v_add_nc_u32" | "v_add_co_u32" => (Scan::IntAdd, Scalar::U32),
            "v_min_u32" => (Scan::UnsignedMin, Scalar::U32),
            "v_max_u32" => (Scan::UnsignedMax, Scalar::U32),
            "v_min_i32" => (Scan::SignedMin, Scalar::U32),
            "v_max_i32" => (Scan::SignedMax, Scalar::U32),
            "v_and_b32" => (Scan::And, Scalar::U32),
            "v_or_b32" => (Scan::Or, Scalar::U32),
            "v_xor_b32" => (Scan::Xor, Scalar::U32),
            _ => return self.refuse(name),
        };
        let mut x = self.operand(src, 0, line)?;
        if s == Scalar::F16 {
            x = self.half(x, false, s);
        }
        let mut r = self.push(if below { Op::ScanBelow(how) } else { Op::Reduce(how) }, Ty::one(s), &[x], Some(s));
        if s == Scalar::F16 {
            let none = self.constant(0, Scalar::U16);
            r = self.halves(r, none);
        }
        // What the steps leave in their registers is nobody's number.
        for w in &line.writes {
            let left = Refused::not_yet(self.at, "a word a step over the wave leaves over");
            self.missing.insert(w.1, left);
        }
        self.result(dst, &[r], line);
        Ok(())
    }

    pub(super) fn vector(&mut self, name: &str, v: &Valu, line: &Line, uses: &Uses) -> Result<(), Refused> {
        if name.starts_with("v_cmp") {
            return self.vector_compare(name, v, line);
        }
        if name.starts_with("v_pk_") {
            return self.packed(name, v, line);
        }
        if name.starts_with("v_fma_mix") {
            return self.mixed(name, v, line);
        }
        if name.starts_with("v_mbcnt_") {
            return self.lanes_below(name, v, line, uses);
        }
        if name == "v_cvt_f32_f64" {
            return self.from_double(v, line);
        }
        if self.vector_long(name, v, line)?.is_some() {
            return Ok(());
        }
        let stem = &name[2..];
        let stem = stem.strip_suffix("_e64").unwrap_or(stem);
        let how = operands_of(name);
        let Some(dst) = &v.dst else { return self.refuse(name) };
        if stem == "swap_b32" {
            let (own, other) = (self.operand(dst, 0, line)?, self.operand(&v.src[0], 0, line)?);
            self.result(dst, &[other], line);
            self.result(&v.src[0], &[own], line);
            return Ok(());
        }
        if stem == "cndmask_b32" {
            let (no, yes) = (self.source(name, v, 0, line, how)?, self.source(name, v, 1, line, how)?);
            let c = self.taken(uses, line)?;
            let r = self.select(c, yes, no);
            return self.vector_done(name, v, r, line);
        }
        if stem.ends_with("_co_u32") || stem.ends_with("_co_ci_u32") {
            return self.with_carry(stem, v, line, uses);
        }
        let mut a = Vec::new();
        for k in 0..v.src.len() {
            a.push(self.source(name, v, k, line, how)?);
        }
        if super::super::registers::adds_to_result(name) && !name.ends_with("mk_f32") && !name.ends_with("ak_f32") {
            let old = self.operand(dst, 0, line)?;
            a.push(if how == As::Half { self.half(old, false, Scalar::F16) } else { old });
        }
        let r = match stem {
            "mov_b32" => a[0],
            "readfirstlane_b32" | "readlane_b32" => {
                let op = if let Some(lane) = a.get_mut(1) {
                    *lane = self.lane_number(*lane);
                    Op::LaneAt
                } else {
                    Op::FirstLane
                };
                self.push(op, Ty::U32, &a, Some(Scalar::U32))
            }
            _ if how == As::Short && !stem.starts_with("cvt_") => match self.short_int(stem, &a) {
                Some(r) => r,
                None => return self.refuse(name),
            },
            _ => match self.vector_int(stem, &a)? {
                Some(r) => r,
                None => match self.conversion(stem, &a)? {
                    Some(r) => r,
                    None => match self.vector_float(stem, &a)? {
                        Some(r) => r,
                        None => return self.refuse(name),
                    },
                },
            },
        };
        self.vector_done(name, v, r, line)
    }

    /// Clamp, scale and place the result.
    pub(super) fn vector_done(&mut self, name: &str, v: &Valu, mut r: Value, line: &Line) -> Result<(), Refused> {
        let Some(dst) = &v.dst else { return self.refuse(name) };
        let s = self.d.p.ty(r).scalar;
        let float = matches!(s, Scalar::F32 | Scalar::F16);
        if (v.omod != 0 || v.clamp) && !float {
            return self.refuse("an integer result that is clamped");
        }
        if v.omod != 0 {
            r = self.float(Op::ScaleExact(v.omod), s, &[r]);
        }
        if v.clamp {
            r = self.float(Op::Saturate, s, &[r]);
        }
        let small = matches!(s, Scalar::F16 | Scalar::U16 | Scalar::I16);
        if small {
            let high = v.opsel >> 3 & 1 == 1 || v.sdwa.is_some_and(|s| s.dst_sel == 5);
            if v.sdwa.is_some_and(|s| s.dst_sel < 4 || s.dst_sel < 6 && s.dst_unused == 1) {
                return self.refuse("a half written as a byte or with its sign carried on");
            }
            // A line that names a part of the register says what becomes of the
            // rest; the register may be there as an operand all the same.
            let keeps = v.sdwa.is_none_or(|s| s.dst_sel < 6 && s.dst_unused == 2);
            let old = match line.read(self.vector_register(dst)).filter(|_| keeps) {
                Some(n) => self.other_half(n, self.vector_register(dst), high)?,
                None => self.constant(0, Scalar::U16),
            };
            r = if high { self.halves(old, r) } else { self.halves(r, old) };
        } else if let Some(s) = v.sdwa.filter(|s| s.dst_sel < 6) {
            let (first, count) =
                if s.dst_sel < 4 { (8 * u32::from(s.dst_sel), 8) } else { (16 * u32::from(s.dst_sel - 4), 16) };
            let (at, mask) = (self.word(first), ((1u32 << count) - 1) << first);
            let moved = self.int(Op::ShiftLeft, &[r, at]);
            let mask = self.word(mask);
            r = match s.dst_unused {
                0 => self.int(Op::And, &[moved, mask]),
                2 => {
                    let old = self.operand(dst, 0, line)?;
                    self.int(Op::SelectBits, &[mask, moved, old])
                }
                _ => return self.refuse("a part of a word written with its sign carried on"),
            };
        }
        self.result(dst, &[r], line);
        Ok(())
    }

    /// The half a register keeps where a line writes the high or the low one.
    /// Where the register has no number, it is of whatever was left there: a
    /// place in the triangle, the high word of an address.
    fn other_half(&mut self, n: Num, reg: Reg, high: bool) -> Result<Value, Refused> {
        match self.number(n, reg) {
            Ok(old) => Ok(self.half(old, !high, Scalar::U16)),
            Err(why) => {
                let v = self.define(Op::Undefined, Ty::one(Scalar::U16), &[], None);
                self.d.nobodys.insert(v, why);
                Ok(v)
            }
        }
    }

    fn vector_register(&self, op: &Operand) -> Reg {
        match *op {
            Operand::Vector { reg, .. } => Reg::vector(reg),
            _ => Reg::SCC,
        }
    }

    fn vector_compare(&mut self, name: &str, v: &Valu, line: &Line) -> Result<(), Refused> {
        let rest = name.trim_start_matches("v_cmpx_").trim_start_matches("v_cmp_");
        if let Some((cond, ty)) = rest.split_once('_').filter(|r| r.1 == "u64" || r.1 == "i64") {
            let r = self.compared_long(name, (cond, ty), &v.src, line)?;
            self.answer(line, r);
            return Ok(());
        }
        let how = operands_of(name);
        let s = match how {
            As::Float => Scalar::F32,
            As::Half => Scalar::F16,
            As::Word => Scalar::U32,
            As::Short => Scalar::U16,
        };
        let a = self.source(name, v, 0, line, how)?;
        if let Some(ty) = rest.strip_prefix("class_") {
            let mask = self.operand(&v.src[1], 0, line)?;
            let Some(mask) = self.known(mask) else { return self.refuse("a float class taken from a register") };
            let s = if ty == "f16" { Scalar::F16 } else { Scalar::F32 };
            let r = self.push(Op::IsClass(mask as u16 & 0x3FF), Ty::BOOL, &[a], Some(s));
            self.answer(line, r);
            return Ok(());
        }
        let b = self.source(name, v, 1, line, how)?;
        let (cond, ty) = rest.split_once('_').unwrap_or((rest, ""));
        if ty.ends_with("64") {
            return self.refuse(format!("the compare {name}"));
        }
        // A scalar operand has to stand first there.
        let forced = !matches!(v.src[0], Operand::Vector { .. });
        let r = self.compared((cond, ty), s, a, b, forced)?;
        self.answer(line, r);
        Ok(())
    }

    fn with_carry(&mut self, stem: &str, v: &Valu, line: &Line, uses: &Uses) -> Result<(), Refused> {
        let (a, b) = (self.source("", v, 0, line, As::Word)?, self.source("", v, 1, line, As::Word)?);
        let r = match stem {
            "add_co_u32" => {
                if self.answers(line) {
                    let c = self.push(Op::AddCarries, Ty::BOOL, &[a, b], Some(Scalar::U32));
                    self.answer(line, c);
                }
                self.int(Op::IntAdd, &[a, b])
            }
            "add_co_ci_u32" => {
                let c = self.taken(uses, line)?;
                self.sum_with_carry(a, b, c, line)
            }
            "sub_co_ci_u32" | "subrev_co_ci_u32" => {
                if self.answers(line) {
                    return self.refuse("the borrow of a difference with a borrow");
                }
                let (a, b) = if stem == "sub_co_ci_u32" { (a, b) } else { (b, a) };
                let c = self.taken(uses, line)?;
                let (one, zero) = (self.word(1), self.word(0));
                let c = self.push(Op::Select, Ty::U32, &[c, one, zero], None);
                let d = self.int(Op::IntSub, &[a, b]);
                self.int(Op::IntSub, &[d, c])
            }
            "sub_co_u32" | "subrev_co_u32" => {
                let (a, b) = if stem == "sub_co_u32" { (a, b) } else { (b, a) };
                if self.answers(line) {
                    let c = self.push(Op::SubBorrows, Ty::BOOL, &[a, b], Some(Scalar::U32));
                    self.answer(line, c);
                }
                self.int(Op::IntSub, &[a, b])
            }
            _ => return self.refuse(format!("v_{stem}")),
        };
        self.vector_done(stem, v, r, line)
    }

    fn conversion(&mut self, stem: &str, a: &[Value]) -> Result<Option<Value>, Refused> {
        let (f, u) = (Some(Scalar::F32), Some(Scalar::U32));
        let (op, ty, want) = match stem {
            "cvt_f32_u32" => (Op::UnsignedToFloat, Ty::F32, u),
            "cvt_f32_i32" => (Op::SignedToFloat, Ty::F32, u),
            "cvt_u32_f32" => (Op::FloatToUnsigned, Ty::U32, f),
            "cvt_i32_f32" => (Op::FloatToSigned, Ty::U32, f),
            "cvt_flr_i32_f32" => (Op::FloorToSigned, Ty::U32, f),
            "cvt_f32_ubyte0" => (Op::ByteToFloat(0), Ty::F32, u),
            "cvt_f32_ubyte1" => (Op::ByteToFloat(1), Ty::F32, u),
            "cvt_f32_ubyte2" => (Op::ByteToFloat(2), Ty::F32, u),
            "cvt_f32_ubyte3" => (Op::ByteToFloat(3), Ty::F32, u),
            "cvt_f16_f32" => (Op::ToHalf, Ty::one(Scalar::F16), f),
            "cvt_f16_u16" => (Op::UnsignedToFloat, Ty::one(Scalar::F16), Some(Scalar::U16)),
            "cvt_f16_i16" => (Op::SignedToFloat, Ty::one(Scalar::F16), Some(Scalar::U16)),
            "cvt_u16_f16" => (Op::FloatToUnsigned, Ty::one(Scalar::U16), Some(Scalar::F16)),
            "cvt_i16_f16" => (Op::FloatToSigned, Ty::one(Scalar::U16), Some(Scalar::F16)),
            "cvt_f32_f16" => (Op::FromHalf, Ty::F32, Some(Scalar::F16)),
            "cvt_pknorm_u16_f32" => (Op::PackUnorm16, Ty::U32, f),
            "cvt_pknorm_i16_f32" => (Op::PackSnorm16, Ty::U32, f),
            "cubeid_f32" => (Op::CubeFace, Ty::F32, f),
            "cubesc_f32" => (Op::CubeS, Ty::F32, f),
            "cubetc_f32" => (Op::CubeT, Ty::F32, f),
            "cubema_f32" => (Op::CubeMajor, Ty::F32, f),
            "ldexp_f32" => {
                let a = [self.read_as(a[0], Scalar::F32), self.read_as(a[1], Scalar::U32)];
                return Ok(Some(self.push(Op::ScaleByPower, Ty::F32, &a, None)));
            }
            "cvt_pk_u8_f32" => {
                let x = self.read_as(a[0], Scalar::F32);
                let Some(at) = self.known(a[1]) else { return self.refuse("a byte put at a place that changes") };
                return Ok(Some(self.byte_into(x, at & 3, a[2])));
            }
            "pack_b32_f16" => return Ok(Some(self.halves(a[0], a[1]))),
            _ => return Ok(None),
        };
        Ok(Some(self.push(op, ty, a, want)))
    }

    fn vector_float(&mut self, stem: &str, a: &[Value]) -> Result<Option<Value>, Refused> {
        let Some((op, bits)) = stem.rsplit_once('_') else { return Ok(None) };
        let s = match bits {
            "f32" => Scalar::F32,
            "f16" => Scalar::F16,
            _ => return Ok(None),
        };
        self.float_op(op, s, a)
    }

    fn float_op(&mut self, op: &str, s: Scalar, a: &[Value]) -> Result<Option<Value>, Refused> {
        let one = match op {
            "rcp" => Some(Op::Reciprocal),
            "rcp_iflag" => Some(Op::ReciprocalInteger),
            "rsq" => Some(Op::ReciprocalRoot),
            "sqrt" => Some(Op::Root),
            "log" => Some(Op::Log2),
            "exp" => Some(Op::Exp2),
            "sin" => Some(Op::SinTurns),
            "cos" => Some(Op::CosTurns),
            "fract" => Some(Op::Fraction),
            "floor" => Some(Op::Floor),
            "ceil" => Some(Op::Ceil),
            "trunc" => Some(Op::Truncate),
            "rndne" => Some(Op::RoundEven),
            "add" => Some(Op::FloatAdd),
            "mul" => Some(Op::FloatMul),
            "mul_legacy" => Some(Op::FloatMulZero),
            "min" => Some(Op::FloatMin),
            "max" => Some(Op::FloatMax),
            "fma" | "fmac" => Some(Op::Fused),
            "fma_legacy" | "fmac_legacy" => Some(Op::FusedZero),
            "mad" | "mac" => Some(Op::MulAdd),
            "mad_legacy" | "mac_legacy" => Some(Op::MulAddZero),
            "med3" => Some(Op::FloatMedian),
            _ => None,
        };
        if let Some(op) = one {
            return Ok(Some(self.float(op, s, a)));
        }
        Ok(Some(match op {
            "fmaak" => self.float(Op::Fused, s, a),
            "madak" => self.float(Op::MulAdd, s, a),
            "fmamk" => self.float(Op::Fused, s, a),
            "madmk" => self.float(Op::MulAdd, s, a),
            "sub" | "subrev" => {
                let (x, y) = if op == "sub" { (a[0], a[1]) } else { (a[1], a[0]) };
                let y = match self.known(y) {
                    Some(b) => self.constant(b ^ if s == Scalar::F16 { 0x8000 } else { 0x8000_0000 }, s),
                    None => self.float(Op::FloatNeg, s, &[y]),
                };
                self.float(Op::FloatAdd, s, &[x, y])
            }
            "min3" | "max3" => {
                let op = if op == "min3" { Op::FloatMin } else { Op::FloatMax };
                let r = self.float(op, s, &[a[0], a[1]]);
                self.float(op, s, &[r, a[2]])
            }
            _ => return Ok(None),
        }))
    }

    /// The same operation on both halves of the words.
    fn packed(&mut self, name: &str, v: &Valu, line: &Line) -> Result<(), Refused> {
        let stem = &name[5..];
        let Some((op, bits)) = stem.rsplit_once('_') else { return self.refuse(name) };
        if matches!(bits, "u16" | "i16" | "b16") {
            return self.packed_int(name, v, line);
        }
        if bits != "f16" {
            return self.refuse(format!("the paired line {name}"));
        }
        let mut both = [Value::NONE; 2];
        for (h, out) in both.iter_mut().enumerate() {
            let mut a = Vec::new();
            for k in 0..v.src.len() {
                let x = self.operand(&v.src[k], 0, line)?;
                let (sel, neg) = if h == 0 { (v.opsel, v.neg) } else { (v.opsel_hi, v.neg_hi) };
                let constant = matches!(v.src[k], Operand::Const(240..=248));
                let mut x = self.half_source(x, sel >> k & 1 == 1, constant);
                if neg >> k & 1 == 1 {
                    x = self.float(Op::FloatNeg, Scalar::F16, &[x]);
                }
                a.push(x);
            }
            if op == "fmac" {
                let Some(dst) = &v.dst else { return self.refuse(name) };
                let old = self.operand(dst, 0, line)?;
                a.push(self.half(old, h == 1, Scalar::F16));
            }
            let Some(mut r) = self.float_op(op, Scalar::F16, &a)? else { return self.refuse(name) };
            if v.clamp {
                r = self.float(Op::Saturate, Scalar::F16, &[r]);
            }
            *out = r;
        }
        let r = self.halves(both[0], both[1]);
        if let Some(d) = &v.dst {
            self.result(d, &[r], line);
        }
        Ok(())
    }

    /// An operation on integers of 16 bits, by its name.
    fn short_int(&mut self, stem: &str, a: &[Value]) -> Option<Value> {
        let (op, ty) = stem.rsplit_once('_')?;
        let (first, then) = match (op.trim_end_matches("_nc"), ty) {
            ("add", _) => (Op::IntAdd, None),
            ("sub", _) => (Op::IntSub, None),
            ("mul_lo", _) => (Op::IntMul, None),
            ("mad", _) => (Op::IntMul, Some(Op::IntAdd)),
            ("lshlrev", _) => (Op::ShiftLeft, None),
            ("lshrrev", _) => (Op::ShiftRight, None),
            ("ashrrev", _) => (Op::ShiftRightSigned, None),
            ("min", "u16") => (Op::UnsignedMin, None),
            ("max", "u16") => (Op::UnsignedMax, None),
            ("min", "i16") => (Op::SignedMin, None),
            ("max", "i16") => (Op::SignedMax, None),
            ("min3", "u16") => (Op::UnsignedMin, Some(Op::UnsignedMin)),
            ("max3", "u16") => (Op::UnsignedMax, Some(Op::UnsignedMax)),
            ("min3", "i16") => (Op::SignedMin, Some(Op::SignedMin)),
            ("max3", "i16") => (Op::SignedMax, Some(Op::SignedMax)),
            _ => return None,
        };
        // The count of a shift stands first.
        let two = if op.ends_with("rev") { [*a.get(1)?, a[0]] } else { [a[0], *a.get(1)?] };
        let mut int = |op, args: &[Value]| self.push(op, Ty::one(Scalar::U16), args, Some(Scalar::U16));
        let r = int(first, &two);
        match then {
            Some(op) => Some(int(op, &[r, *a.get(2)?])),
            None => Some(r),
        }
    }

    /// The same operation on the integers in both halves.
    fn packed_int(&mut self, name: &str, v: &Valu, line: &Line) -> Result<(), Refused> {
        let float = v.src.iter().any(|x| matches!(x, Operand::Const(240..=248)));
        if v.clamp || v.neg != 0 || v.neg_hi != 0 || float {
            return self.refuse(format!("the paired line {name} with more to do to its operands"));
        }
        let mut both = [Value::NONE; 2];
        for (h, out) in both.iter_mut().enumerate() {
            let mut a = Vec::new();
            for k in 0..v.src.len() {
                let x = self.operand(&v.src[k], 0, line)?;
                let sel = if h == 0 { v.opsel } else { v.opsel_hi };
                a.push(self.half(x, sel >> k & 1 == 1, Scalar::U16));
            }
            let Some(r) = self.short_int(&name[5..], &a) else { return self.refuse(format!("the paired line {name}")) };
            *out = r;
        }
        let r = self.halves(both[0], both[1]);
        if let Some(d) = &v.dst {
            self.result(d, &[r], line);
        }
        Ok(())
    }

    /// `a * b + c` whose operands are 32-bit floats or halves of words.
    fn mixed(&mut self, name: &str, v: &Valu, line: &Line) -> Result<(), Refused> {
        let mut a = Vec::new();
        for k in 0..3 {
            let mut x = self.operand(&v.src[k], 0, line)?;
            if v.opsel_hi >> k & 1 == 1 {
                let constant = matches!(v.src[k], Operand::Const(240..=248));
                let h = self.half_source(x, v.opsel >> k & 1 == 1, constant);
                x = self.push(Op::FromHalf, Ty::F32, &[h], Some(Scalar::F16));
            }
            if v.neg_hi >> k & 1 == 1 {
                x = self.float(Op::FloatAbs, Scalar::F32, &[x]);
            }
            if v.neg >> k & 1 == 1 {
                x = self.float(Op::FloatNeg, Scalar::F32, &[x]);
            }
            a.push(x);
        }
        let mut r = self.float(Op::Fused, Scalar::F32, &a);
        if v.clamp {
            r = self.float(Op::Saturate, Scalar::F32, &[r]);
        }
        let Some(dst) = &v.dst else { return self.refuse(name) };
        if name != "v_fma_mix_f32" {
            // The half it does not write is read back from the register.
            let high = name == "v_fma_mixhi_f16";
            let Some(n) = line.read(self.vector_register(dst)) else { return self.refuse(name) };
            let old = self.other_half(n, self.vector_register(dst), high)?;
            let h = self.push(Op::ToHalf, Ty::one(Scalar::F16), &[r], Some(Scalar::F32));
            r = if high { self.halves(old, h) } else { self.halves(h, old) };
        }
        self.result(dst, &[r], line);
        Ok(())
    }

    /// The lanes with a lower number, counted in one line or, in a wave of 64,
    /// in two.
    fn lanes_below(&mut self, name: &str, v: &Valu, line: &Line, uses: &Uses) -> Result<(), Refused> {
        let Some(dst) = &v.dst else { return self.refuse(name) };
        // The lines agree on the mask by its condition, or by the count of it.
        let c = match uses.over {
            Over::There(_) => self.counted(Counts::Below, uses, line)?,
            _ => self.taken(uses, line)?,
        };
        let first = name == "v_mbcnt_lo_u32_b32";
        let from = match v.src[1] {
            Operand::Vector { reg, .. } if !first => {
                line.read(Reg::vector(reg)).and_then(|n| self.counts.get(&n).cloned())
            }
            _ => None,
        };
        let same = |of: &[Option<Cond>], counted| {
            of == uses.conds || counted == c || self.known(c).is_some() && self.known(counted) == self.known(c)
        };
        let start = match from {
            Some((counted, start, over, of)) if over == uses.over && same(&of, counted) => start,
            _ if first => self.operand(&v.src[1], 0, line)?,
            _ => return self.refuse("half of a lane count"),
        };
        if first && self.native.wave64 {
            if let Some(n) = line.write(self.vector_register(dst)) {
                self.counts.insert(n, (c, start, uses.over, uses.conds.clone()));
                if self.is_a_number(n) {
                    self.of[n.0 as usize] = Some(self.lower_half(c, start, uses.over)?);
                }
            }
            return Ok(());
        }
        let mut r = match uses.over {
            Over::Here => self.count(Counts::Below, c)?,
            _ => self.counted(Counts::Below, uses, line)?,
        };
        if self.known(start) != Some(0) {
            r = self.int(Op::IntAdd, &[r, start]);
        }
        self.result(dst, &[r], line);
        Ok(())
    }

    /// Whether somebody takes the first line of a lane count for a number of its
    /// own, and not as the start of the second.
    fn is_a_number(&self, n: Num) -> bool {
        let g = &self.flow.graph;
        let joined = g.phis.iter().flatten().any(|p| self.is_live(p.num) && p.args.contains(&n));
        joined
            || g.order.iter().any(|&b| {
                let items = &self.flow.nodes[b].items;
                g.lines[b].iter().enumerate().any(|(k, l)| {
                    let second = matches!(items.get(k), Some(Item::Line { block, line, .. })
                        if self.blocks[*block].insts[*line].name().starts_with("v_mbcnt_hi"));
                    !second && l.reads.iter().any(|r| r.1 == n)
                })
            })
    }

    /// What that line says in a wave of 64: only the first 32 lanes count.
    fn lower_half(&mut self, c: Value, start: Value, over: Over) -> Result<Value, Refused> {
        let (own, half) = (self.push(Op::LaneIndex, Ty::U32, &[], None), self.word(32));
        let r = match over {
            Over::Every => self.int(Op::UnsignedMin, &[own, half]),
            Over::Here => {
                let low = self.compare(Compare::UnsignedLt, Scalar::U32, own, half);
                let both = self.push(Op::BoolAnd, Ty::BOOL, &[c, low], None);
                self.count(Counts::Below, both)?
            }
            _ => return self.refuse("half of a lane count"),
        };
        Ok(if self.known(start) == Some(0) { r } else { self.int(Op::IntAdd, &[r, start]) })
    }
}
