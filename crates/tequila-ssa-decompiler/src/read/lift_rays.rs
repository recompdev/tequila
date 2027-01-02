//! What the walk of a ray does that no other code does: node tests, reads by
//! address, 64-bit addresses. They stay beside the program, each with a number
//! that stands for nothing, until [`super::super::rays`] has read the walk. A
//! number that is still read after that is refused by its name.

use super::super::gfx10::Fields;
use super::super::rays::{NodeTest, Raw, Scene};
use super::super::container::{Kind, Used};
use super::resources::{Pointer, Source};
use super::*;
use crate::clean::{Bound, Class, Element, Resource, Shape};

impl Lift<'_, '_> {
    /// Whether the program walks a structure at all.
    pub(super) fn traces(blocks: &[Block]) -> bool {
        blocks.iter().flat_map(|b| &b.insts).any(|i| i.name().starts_with("image_bvh"))
    }

    /// A line that is not understood in a program with walks: its numbers stand
    /// for nothing, and so does what it does.
    pub(super) fn unread(&mut self, inst: &Inst, line: &Line, why: &Refused) {
        if inst.has_effect() {
            let v = self.nothing(why.clone());
            self.now.push(Stmt::Do(v));
        }
        for w in &line.writes {
            if self.is_live(w.1) && self.of[w.1.0 as usize].is_none() {
                let mut v = self.nothing(why.clone());
                if w.0.is_flag() {
                    v = self.push(Op::Compare(Compare::IntNe), Ty::BOOL, &[v, v], None);
                }
                self.of[w.1.0 as usize] = Some(v);
            }
        }
    }

    /// A number that stands for nothing, and why.
    pub(super) fn nothing(&mut self, why: Refused) -> Value {
        let v = self.no_value();
        if let Some(last) = self.d.broken.last_mut() {
            last.1 = why;
        }
        v
    }

    /// A lane mask as a word: which lanes have it, one bit each. A walk keeps
    /// the lanes of a node in its stack.
    pub(super) fn mask_word(&mut self, reg: Reg, line: &Line) -> Result<Value, Refused> {
        let Some(&held) = self.held.iter().find(|h| h.reg == reg) else {
            return self.refuse("a lane mask read as a number");
        };
        if !self.traces && held.word.is_none() {
            return self.refuse("a lane mask read as a number where some of its lanes are elsewhere");
        }
        let asked = self.condition(held.cond, line)?;
        if let Some(word) = held.word.filter(|_| !self.traces) {
            return Ok(self.push(Op::Ballot(word), Ty::U32, &[asked], None));
        }
        let v = self.nothing(Refused::not_yet(self.at, "a lane mask read as a number"));
        self.d.rays.masks.insert(v, asked);
        Ok(v)
    }

    /// The walk's own lines; `false` for any other.
    pub(super) fn ray_line(&mut self, inst: &Inst, line: &Line) -> Result<bool, Refused> {
        let name = inst.name();
        match &inst.fields {
            Fields::Image { data: Operand::Vector { reg, .. }, addr, rsrc, .. } if name.starts_with("image_bvh") => {
                let mut words = Vec::new();
                for op in addr {
                    let Operand::Vector { dwords, .. } = *op else { return self.refuse(name) };
                    for k in 0..dwords {
                        words.push(self.operand(op, k, line)?);
                    }
                }
                let base = [self.operand(rsrc, 0, line)?, self.operand(rsrc, 1, line)?];
                let why = Refused::not_yet(self.at, "a node test outside a walk that is known");
                let gives = [(); 4].map(|()| self.nothing(why.clone()));
                for (k, &v) in gives.iter().enumerate() {
                    if let Some(n) = line.write(Reg::vector(*reg + k as u16)) {
                        self.of[n.0 as usize] = Some(v);
                    }
                }
                let wide = name.contains("bvh64");
                self.d.rays.tests.push(NodeTest { place: self.at, node: self.node, wide, words, base, gives });
                Ok(true)
            }
            Fields::Flat { dst: Some(dst), addr: Some(addr), data: None, saddr, offset, .. } => {
                let own = self.operand(addr, 0, line)?;
                let (low, high) = match saddr {
                    Some(s @ Operand::Scalar { code, .. }) if *code != NULL => {
                        let (low, high) = (self.operand(s, 0, line)?, self.operand(s, 1, line)?);
                        (self.int(Op::IntAdd, &[low, own]), high)
                    }
                    _ => (own, self.operand(addr, 1, line)?),
                };
                self.raw(dst, low, high, i32::from(*offset), line);
                Ok(true)
            }
            Fields::Smem { data: Some(data), base, offset, soffset, .. }
                if name.starts_with("s_load_") && self.pointer(base, line).is_err() =>
            {
                let (low, high) = (self.operand(base, 0, line)?, self.operand(base, 1, line)?);
                let by = self.operand(soffset, 0, line)?;
                let low = if self.known(by) == Some(0) { low } else { self.int(Op::IntAdd, &[low, by]) };
                self.raw(data, low, high, *offset, line);
                Ok(true)
            }
            _ => self.long_shift(inst, line),
        }
    }

    fn raw(&mut self, to: &Operand, low: Value, high: Value, offset: i32, line: &Line) {
        let why = Refused::not_yet(self.at, "a read by address outside a walk that is known");
        let (first, dwords) = match *to {
            Operand::Scalar { code, dwords } => (Reg::scalar(code), dwords),
            Operand::Vector { reg, dwords } => (Reg::vector(reg), dwords),
            _ => return,
        };
        for k in 0..u16::from(dwords) {
            let Some(n) = line.write(Reg(first.0 + k)).filter(|&n| self.is_live(n)) else { continue };
            let v = self.nothing(why.clone());
            self.d.rays.raw.insert(v, Raw { low, high, at: offset + 4 * i32::from(k), place: self.at });
            self.of[n.0 as usize] = Some(v);
        }
    }

    /// Two words moved as one number by a known amount.
    fn long_shift(&mut self, inst: &Inst, line: &Line) -> Result<bool, Refused> {
        let (dst, value, by, left) = match (&inst.fields, inst.name()) {
            (Fields::Sop { dst: Some(d), src, .. }, "s_lshl_b64") => (d, &src[0], &src[1], true),
            (Fields::Sop { dst: Some(d), src, .. }, "s_lshr_b64") => (d, &src[0], &src[1], false),
            (Fields::Valu(v), "v_lshlrev_b64") => (v.dst.as_ref().ok_or_else(|| self.odd())?, &v.src[1], &v.src[0], true),
            (Fields::Valu(v), "v_lshrrev_b64") => (v.dst.as_ref().ok_or_else(|| self.odd())?, &v.src[1], &v.src[0], false),
            _ => return Ok(false),
        };
        let by = self.operand(by, 0, line)?;
        let Some(by) = self.known(by).filter(|b| (1..32).contains(b)) else { return Ok(false) };
        let (low, high) = (self.operand(value, 0, line)?, self.operand(value, 1, line)?);
        let (by, rest) = (self.word(by), self.word(32 - by));
        let (own, other) = if left { (low, high) } else { (high, low) };
        let (same, against) = if left { (Op::ShiftLeft, Op::ShiftRight) } else { (Op::ShiftRight, Op::ShiftLeft) };
        let plain = self.int(same, &[own, by]);
        let moved = self.int(same, &[other, by]);
        let over = self.int(against, &[own, rest]);
        let both = self.int(Op::Or, &[moved, over]);
        self.result(dst, &if left { [plain, both] } else { [both, plain] }, line);
        Ok(true)
    }

    fn odd(&self) -> Refused {
        Refused::not_yet(self.at, "a 64-bit shift without a result")
    }

    /// Word 0 or 1 of the descriptor of a ray tracing structure as a number:
    /// a walk makes the structure's address of them.
    pub(super) fn scene_word(&mut self, n: Num) -> Result<Option<Value>, Refused> {
        let Some((bound, register, index, word)) = self.scene_at(n)? else { return Ok(None) };
        let v = self.no_value();
        let resource = Resource {
            class: Class::Read,
            shape: Shape::Scene,
            element: Element::None,
            channels: 0,
            bound,
            layout: vec![],
            register,
            ordered: false,
        };
        self.d.rays.words.insert(v, Scene { resource, index, word });
        Ok(Some(v))
    }

    fn scene_at(&mut self, n: Num) -> Result<Option<(Bound, Option<u32>, Option<Value>, u8)>, Refused> {
        let Source::Loaded(p) = self.source_of(n)? else { return Ok(None) };
        let word = (p.fixed.rem_euclid(32) / 4) as u8;
        let slot = p.param.slot;
        let first = Pointer { fixed: p.fixed - 4 * i64::from(word), ..p };
        if word > 1 || p.fixed < 0 || p.per_lane || self.seen_as(|s, n| s.source_of(n) == Ok(Source::Loaded(first))).is_some() {
            return Ok(None);
        }
        if p.param.root == Root::ResourceHeap {
            let fixed = self.word((p.fixed / 32) as u32);
            let index = match p.more {
                Some(v) if p.fixed < 32 => self.divided(v, 32)?,
                Some(v) => {
                    let v = self.divided(v, 32)?;
                    self.int(Op::IntAdd, &[v, fixed])
                }
                None => fixed,
            };
            return Ok(Some((Bound::Heap, None, Some(index), word)));
        }
        if p.param.root != Root::Table || p.more.is_some() {
            return Ok(None);
        }
        let dword = (first.fixed / 4) as u32;
        let named = |u: &&Used| u.kind == Kind::Srv && u.root == Root::Table && u.slot == slot && u.table_dword == dword;
        let register = self.native.used.iter().find(named).map(|u| u.register);
        Ok(Some((Bound::Table { slot, dword, count: Some(1) }, register, None, word)))
    }

    /// A way that is decided by what is not understood.
    pub(super) fn nothing_asked(&mut self, why: Refused) -> Value {
        let v = self.nothing(why);
        self.push(Op::Compare(Compare::IntNe), Ty::BOOL, &[v, v], None)
    }
}
