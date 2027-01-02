//! Loads, stores, atomics and group memory.

use super::super::gfx10::Fields;
use super::resources::Asked;
use super::*;
use crate::clean::{Atomic, Binding, Class, Element, Offset, Shape};

fn atomic_of(name: &str) -> Option<Atomic> {
    let kind = name.split('_').skip(1).find(|t| !matches!(*t, "atomic" | "rtn"))?;
    let signed = name.contains("_i32");
    Some(match kind {
        "add" => Atomic::Add,
        "sub" => Atomic::Sub,
        "and" => Atomic::And,
        "or" => Atomic::Or,
        "xor" => Atomic::Xor,
        "umin" => Atomic::UnsignedMin,
        "umax" => Atomic::UnsignedMax,
        "smin" => Atomic::SignedMin,
        "smax" => Atomic::SignedMax,
        "min" if signed => Atomic::SignedMin,
        "max" if signed => Atomic::SignedMax,
        "min" => Atomic::UnsignedMin,
        "max" => Atomic::UnsignedMax,
        "swap" | "wrxchg" => Atomic::Swap,
        "cmpswap" | "cmpst" => Atomic::CompareSwap,
        _ => return None,
    })
}

const LOAD: What = What::Load { mask: 1, level: None };

impl Lift<'_, '_> {
    /// An access whose result goes to registers, one component each, or two
    /// where they are halves.
    pub(super) fn loaded(&mut self, a: Access, n: u8, half: bool, data: &Operand, line: &Line) {
        let s = if half { Scalar::F16 } else { Scalar::U32 };
        let v = self.access(a, Ty::of(s, n));
        self.now.push(Stmt::Let(v));
        let mut parts = vec![v];
        if n > 1 {
            parts = (0..n).map(|k| self.push(Op::Part(k), Ty::one(s), &[v], None)).collect();
        }
        if half {
            let zero = self.constant(0, Scalar::U16);
            parts = parts.chunks(2).map(|c| self.halves(c[0], c.get(1).copied().unwrap_or(zero))).collect();
        }
        self.result(data, &parts, line);
    }

    /// The registers of a store as one value.
    pub(super) fn stored(&mut self, data: &Operand, n: u8, half: bool, line: &Line) -> Result<Value, Refused> {
        self.stored_from(data, 0, n, half, line)
    }

    fn stored_from(&mut self, data: &Operand, first: u8, n: u8, half: bool, line: &Line) -> Result<Value, Refused> {
        let mut parts = Vec::new();
        for k in first..first + n {
            parts.push(if half {
                let w = self.operand(data, k / 2, line)?;
                self.half(w, k % 2 == 1, Scalar::F16)
            } else {
                self.operand(data, k, line)?
            });
        }
        if n == 1 {
            return Ok(parts[0]);
        }
        let s = if half { Scalar::F16 } else { Scalar::U32 };
        Ok(self.push(Op::Vector, Ty::of(s, n), &parts, Some(s)))
    }

    pub(super) fn effect(&mut self, a: Access) {
        let ty = if let What::Atomic { data, .. } = a.what { self.d.p.ty(data) } else { Ty::U32 };
        let v = self.access(a, ty);
        self.now.push(Stmt::Do(v));
    }

    /// `words`: of one number.
    pub(super) fn atomic(&mut self, a: Access, words: u8, old: Option<&Operand>, line: &Line) {
        match old {
            Some(d) if line.writes.iter().any(|w| self.is_live(w.1)) => self.loaded(a, words, false, d, line),
            _ => self.effect(a),
        }
    }

    /// The value to compare with is behind the new one. `words`: of one number.
    pub(super) fn atomic_what(&mut self, name: &str, data: &Operand, words: u8, line: &Line) -> Result<What, Refused> {
        let Some(op) = atomic_of(name) else { return self.refuse(name) };
        if name.ends_with("_x2") || name.contains("64") {
            return self.refuse("a 64-bit atomic");
        }
        let value = self.stored_from(data, 0, words, false, line)?;
        let two = op == Atomic::CompareSwap && !name.starts_with("ds_");
        let against = if two { Some(self.stored_from(data, words, words, false, line)?) } else { None };
        Ok(What::Atomic { op, data: value, against })
    }

    pub(super) fn memory(&mut self, inst: &Inst, line: &Line) -> Result<(), Refused> {
        let name = inst.name();
        match &inst.fields {
            Fields::Smem { data: Some(data), base, offset, soffset, .. } => {
                self.scalar_load(name, data, base, *offset, soffset, line)
            }
            Fields::Ds { .. } => self.group_memory(inst, line),
            Fields::Buffer { .. } => self.buffer(inst, line),
            Fields::Image { .. } => self.image(inst, line),
            _ => self.refuse(name),
        }
    }

    fn scalar_load(
        &mut self,
        name: &str,
        data: &Operand,
        base: &Operand,
        offset: i32,
        soffset: &Operand,
        line: &Line,
    ) -> Result<(), Refused> {
        let mut at = Offset { value: None, fixed: offset as u32 };
        let on = if name.starts_with("s_buffer_load") {
            self.resource(base, line, Asked::BYTES)?
        } else {
            // A descriptor: whoever uses it follows it back by itself.
            let Some((on, from)) = self.root_buffer(base, line)? else { return Ok(()) };
            at = Offset { value: from.more, fixed: at.fixed.wrapping_add(from.fixed as u32) };
            on
        };
        let by = self.operand(soffset, 0, line)?;
        self.add_offset(&mut at, by);
        let Operand::Scalar { code, dwords } = *data else { return self.refuse(name) };
        let rows = self.d.p.resources[on.resource.0 as usize].class == Class::Constants;
        for k in 0..dwords {
            let Some(n) = line.write(Reg::scalar(code + k)).filter(|&n| self.is_live(n)) else { continue };
            // The place of each word is a value of its own: the row is told
            // where it is used, and not the bytes in front of all of them.
            let value = at.value.map(|v| match *self.d.p.def(v) {
                Def { op: op @ (Op::ShiftLeft | Op::IntMul), args, .. } if rows => self.int(op, &args[..2]),
                _ => v,
            });
            let own = Offset { value, fixed: at.fixed.wrapping_add(4 * u32::from(k)) };
            let at = self.place_in(on, own)?;
            let v = self.access(Access { on: Some(on), at, what: LOAD, field: None, coherent: false }, Ty::U32);
            self.now.push(Stmt::Let(v));
            self.of[n.0 as usize] = Some(v);
        }
        Ok(())
    }

    /// `v + constant`: with `+`, with `|` into zero bits, or either moved up.
    fn constant_part(&mut self, by: Value) -> Option<(Value, u32)> {
        let d = *self.d.p.def(by);
        let k = Some(d.args[1]).filter(|&k| k != Value::NONE).and_then(|k| self.known(k))?;
        let into_zeros = || k.checked_shr(crate::range::low_zeros(&self.d.p, d.args[0])).unwrap_or(0) == 0;
        match d.op {
            Op::IntAdd if k >> 31 == 0 => Some((d.args[0], k)),
            Op::Or if into_zeros() => Some((d.args[0], k)),
            Op::ShiftLeft if k < 31 => {
                let (v, more) = self.constant_part(d.args[0])?;
                let by = more.checked_mul(1 << k).filter(|b| b >> 31 == 0)?;
                let moved = match self.d.p.def(v) {
                    // `x << 3 << 4` is one move.
                    Def { op: Op::ShiftLeft, args, .. } if self.known(args[1]).is_some_and(|n| n + k < 32) => {
                        let (x, n) = (args[0], self.known(args[1])? + k);
                        let n = self.word(n);
                        self.int(Op::ShiftLeft, &[x, n])
                    }
                    _ => self.int(Op::ShiftLeft, &[v, d.args[1]]),
                };
                Some((moved, by))
            }
            _ => None,
        }
    }

    /// `at + by`. A constant part belongs to the fixed place, where the sum
    /// cannot pass 2^32 unseen only when nothing else says so: the console
    /// checks the whole sum, and so does [`Offset`].
    pub(super) fn add_offset(&mut self, at: &mut Offset, mut by: Value) {
        while let Some((v, k)) = self.constant_part(by) {
            at.fixed = at.fixed.wrapping_add(k);
            by = v;
        }
        match (self.known(by), at.value) {
            (Some(b), _) => at.fixed = at.fixed.wrapping_add(b),
            (None, None) => at.value = Some(by),
            (None, Some(v)) => at.value = Some(self.int(Op::IntAdd, &[v, by])),
        }
    }

    /// A byte address in a buffer: in one of elements, the element and the byte
    /// in it.
    fn place_in(&mut self, on: Binding, at: Offset) -> Result<Address, Refused> {
        let Shape::Structured { stride } = self.d.p.resources[on.resource.0 as usize].shape else {
            return Ok(Address::Bytes(at));
        };
        if stride == 0 {
            return self.refuse("a byte address in a buffer of elements");
        }
        Ok(self.element_at(stride, None, at))
    }

    fn buffer(&mut self, inst: &Inst, line: &Line) -> Result<(), Refused> {
        let name = inst.name();
        let Fields::Buffer { data: Some(data), addr, rsrc, soffset, offset, offen, idxen, cache, format, .. } = &inst.fields
        else {
            return self.refuse(name);
        };
        let (atomic, store) = (name.contains("_atomic_"), name.contains("_store"));
        let (typed, half) = (name.contains("_format") && format.is_none(), name.contains("d16"));
        let n = match name.rsplit('_').next() {
            _ if atomic => 1,
            Some("x" | "dword") => 1,
            Some("xy" | "dwordx2") => 2,
            Some("xyz" | "dwordx3") => 3,
            Some("xyzw" | "dwordx4") => 4,
            _ => return self.refuse(format!("the narrow access {name}")),
        };
        // The format is the instruction's own: the buffer holds bytes.
        let packed = format.map(|f| super::packed::Packed::new(f).and_then(|p| Some((p, p.words(n)?))));
        let (packed, n, parts) = match packed {
            Some(Some((p, words))) if !store && !half => (Some(p), words, n),
            Some(_) => return self.refuse("a buffer read or written in this format of the instruction's own"),
            None => (None, n, n),
        };
        let texels = Asked { shape: Some(Shape::Texels), element: Element::Float, channels: n, ..Asked::BYTES };
        let ask = Asked { writes: atomic || store, elements: *idxen, ..if typed { texels } else { Asked::BYTES } };
        let on = self.resource(rsrc, line, ask)?;
        let mut at = Offset { value: None, fixed: u32::from(*offset) };
        if *offen {
            let v = self.operand(addr, u8::from(*idxen), line)?;
            self.add_offset(&mut at, v);
        }
        let s = self.operand(soffset, 0, line)?;
        self.add_offset(&mut at, s);
        let resource = &self.d.p.resources[on.resource.0 as usize];
        let (class, shape) = (resource.class, resource.shape);
        let index = if *idxen { Some(self.operand(addr, 0, line)?) } else { None };
        let place = match index {
            Some(index) if !typed && let Shape::Structured { stride } = shape => match stride {
                0 => Address::Element { index, byte: at },
                _ => self.element_at(stride, Some(index), at),
            },
            _ if typed && at != Offset::default() => return self.refuse("a typed buffer read at a byte address"),
            Some(i) if typed => Address::Texel([Some(i), None, None, None]),
            None if typed => Address::Texel([Some(self.word(0)), None, None, None]),
            // Constants are rows of 16 bytes there.
            Some(row) if class == Class::Constants => {
                let four = self.word(4);
                let row = self.int(Op::ShiftLeft, &[row, four]);
                self.add_offset(&mut at, row);
                Address::Bytes(at)
            }
            Some(_) => return self.refuse("an element of a buffer without a stride"),
            None => self.place_in(on, at)?,
        };
        let mask = ((1u16 << n) - 1) as u8;
        let coherent = self.sees_others(inst, on.resource, cache.glc && !atomic && !store);
        let mut a = Access { on: Some(on), at: place, what: What::Load { mask, level: None }, field: None, coherent };
        if atomic {
            a.what = self.atomic_what(name, data, 1, line)?;
            self.atomic(a, 1, cache.glc.then_some(data), line);
        } else if store {
            a.what = What::Store { mask, data: self.stored(data, n, half, line)? };
            self.effect(a);
        } else if let Some(form) = packed {
            self.unpacked(a, form, parts, data, line);
        } else {
            self.loaded(a, n, half, data, line);
        }
        Ok(())
    }

    /// The lane that a permutation names by four times its number.
    fn lane_at(&mut self, by: Value, more: u32) -> Value {
        let d = *self.d.p.def(by);
        let is = |s: &Self, k: usize, n: u32| s.known(d.args[k]) == Some(n);
        let times = match d.op {
            Op::SignedMul24 | Op::UnsignedMul24 | Op::IntMul if is(self, 0, 4) => Some(d.args[1]),
            Op::SignedMul24 | Op::UnsignedMul24 | Op::IntMul if is(self, 1, 4) => Some(d.args[0]),
            Op::ShiftLeft if is(self, 1, 2) => Some(d.args[0]),
            _ => None,
        };
        let lane = match times {
            Some(n) if more == 0 => n,
            _ => {
                let (more, two) = (self.word(more), self.word(2));
                let at = if self.known(more) == Some(0) { by } else { self.int(Op::IntAdd, &[by, more]) };
                self.int(Op::ShiftRight, &[at, two])
            }
        };
        let last = self.word(31);
        self.int(Op::And, &[lane, last])
    }

    fn group_memory(&mut self, inst: &Inst, line: &Line) -> Result<(), Refused> {
        let name = inst.name();
        let Fields::Ds { dst, addr: Some(addr), data, offset0, offset1, .. } = &inst.fields else {
            return self.refuse(name);
        };
        let whole = u32::from(*offset0) | u32::from(*offset1) << 8;
        let base = self.operand(addr, 0, line)?;
        if let ("ds_swizzle_b32", Some(d)) = (name, dst) {
            let bits = |at: u32| (whole >> at & 31) as u8;
            let op = if whole >> 15 == 1 {
                Op::QuadSwizzle(whole as u8)
            } else {
                Op::LaneSwizzle { and: bits(0), or: bits(5), xor: bits(10) }
            };
            let v = self.push(op, Ty::U32, &[base], Some(Scalar::U32));
            self.result(d, &[v], line);
            return Ok(());
        }
        if let ("ds_bpermute_b32", Some(d), [from, ..]) = (name, dst, &data[..]) {
            if self.native.wave64 {
                return self.refuse("a lane named within its half of the wave");
            }
            let value = self.operand(from, 0, line)?;
            let index = self.lane_at(base, whole);
            let v = self.push(Op::LaneAt, Ty::U32, &[value, index], Some(Scalar::U32));
            self.result(d, &[v], line);
            return Ok(());
        }
        let halves = matches!(name, "ds_read_u16" | "ds_read_u16_d16" | "ds_read_u16_d16_hi" | "ds_write_b16" | "ds_write_b16_d16_hi");
        if name.ends_with("64") || !halves && ["_b8", "16", "u8", "i8"].iter().any(|t| name.contains(t)) {
            return self.refuse(format!("the group memory line {name}"));
        }
        let access = |s: &mut Self, fixed: u32, what: What| {
            let mut at = Offset { value: None, fixed };
            s.add_offset(&mut at, base);
            Access { on: None, at: Address::Bytes(at), what, field: None, coherent: false }
        };
        let step = if name.contains("st64") { 256 } else { 4 };
        let pair = [u32::from(*offset0) * step, u32::from(*offset1) * step];
        match (name, *dst) {
            ("ds_read_b32", Some(d)) => {
                let a = access(self, whole, LOAD);
                self.loaded(a, 1, false, &d, line);
            }
            ("ds_read2_b32" | "ds_read2st64_b32", Some(Operand::Vector { reg, .. })) => {
                for (k, at) in pair.into_iter().enumerate() {
                    let a = access(self, at, LOAD);
                    self.loaded(a, 1, false, &Operand::Vector { reg: reg + k as u16, dwords: 1 }, line);
                }
            }
            ("ds_read_u16" | "ds_read_u16_d16" | "ds_read_u16_d16_hi", Some(d)) => {
                let a = access(self, whole, LOAD);
                let v = self.access(a, Ty::one(Scalar::U16));
                self.now.push(Stmt::Let(v));
                let high = name.ends_with("_hi");
                let other = if name == "ds_read_u16" {
                    self.constant(0, Scalar::U16)
                } else {
                    let old = self.operand(&d, 0, line)?;
                    self.half(old, !high, Scalar::U16)
                };
                let word = if high { self.halves(other, v) } else { self.halves(v, other) };
                self.result(&d, &[word], line);
            }
            ("ds_write_b16" | "ds_write_b16_d16_hi", _) => {
                let word = self.operand(&data[0], 0, line)?;
                let data = self.half(word, name.ends_with("_hi"), Scalar::U16);
                let a = access(self, whole, What::Store { mask: 1, data });
                self.effect(a);
            }
            ("ds_write_b32", _) => {
                let data = self.operand(&data[0], 0, line)?;
                let a = access(self, whole, What::Store { mask: 1, data });
                self.effect(a);
            }
            ("ds_write2_b32" | "ds_write2st64_b32", _) => {
                for (d, at) in data.iter().zip(pair) {
                    let data = self.operand(d, 0, line)?;
                    let a = access(self, at, What::Store { mask: 1, data });
                    self.effect(a);
                }
            }
            _ => {
                let mut what = self.atomic_what(name, &data[0], 1, line)?;
                if let What::Atomic { op: Atomic::CompareSwap, data: new, against } = &mut what {
                    // Here the value to compare with comes first.
                    let second = self.operand(&data[1], 0, line)?;
                    (*new, *against) = (second, Some(*new));
                }
                let a = access(self, whole, what);
                self.atomic(a, 1, dst.as_ref(), line);
            }
        }
        Ok(())
    }
}
