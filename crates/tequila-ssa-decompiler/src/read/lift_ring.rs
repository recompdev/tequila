//! What goes from a vertex program to the geometry program behind it, and what
//! that one gives. The console passes both through group memory: a vertex, or a
//! vertex given, is there with its signature row by row, 16 bytes each. Where a
//! thread's own part starts is the business of the console alone, so it starts
//! at 0 here, and what is left of an address says which vertex, row and column.

use super::*;
use crate::read::gfx10::Fields;
use crate::read::stages::Record;

/// The scalar register with the wave's number, and the field of it by which the
/// vertex program finds its place.
const WAVE: Reg = Reg::scalar(3);
const WAVE_FIELD: u32 = 24 | 4 << 16;
/// The console's own address, and where behind it stands the part of a
/// geometry program.
const OWN: Reg = Reg::scalar(8);
const OWN_PART: i32 = 0xB8;
/// The scalar register with the wave's place in that part.
const PLACE: Reg = Reg::scalar(2);

/// The vector registers of a geometry program: the places of two vertices each,
/// in words, and what else it starts with.
const CORNERS: [u16; 3] = [0, 1, 4];
const PRIMITIVE_ID: u16 = 2;
const INSTANCE: u16 = 3;

const ROW: u32 = 16;

/// The two messages of a geometry program.
const GIVES: u16 = 2;
const DONE: u16 = 3;

/// What a thread has given so far.
#[derive(Debug, Default)]
pub(super) struct Ring {
    /// By its byte in the thread's part, a word and the node that wrote it.
    words: HashMap<u32, (Value, usize)>,
    /// Whole vertices given.
    vertices: u32,
    /// The nodes that gave one, or ended a strip.
    said: Vec<usize>,
    /// The node being read.
    pub(super) node: usize,
}

impl Lift<'_, '_> {
    fn is_geometry(&self) -> bool {
        self.native.stage == Record::Geometry
    }

    fn feeds(&self) -> bool {
        matches!(&self.native.stage, Record::Vertex(v) if v.feeds)
    }

    /// Bytes of a vertex of these parameters.
    fn vertex_bytes(list: &[crate::clean::Parameter]) -> u32 {
        list.iter().filter_map(|p| p.place).map(|at| u32::from(at.row) + 1).max().unwrap_or(0) * ROW
    }

    /// What vector register `n` of a geometry program starts with.
    pub(super) fn geometry_begins(&mut self, n: u16) -> Result<Value, Refused> {
        if let Some(k) = CORNERS.iter().position(|&c| c == n) {
            let words = Self::vertex_bytes(&self.d.p.interface.inputs) / 4;
            let k = 2 * k as u32;
            return Ok(self.word(k * words | (k + 1) * words << 16));
        }
        match n {
            PRIMITIVE_ID => self.entry(Input::PrimitiveId),
            INSTANCE => self.refuse("a geometry program with several instances"),
            _ => Ok(self.define(Op::Undefined, Ty::U32, &[], None)),
        }
    }

    /// The scalar register that is 0 where a thread's part starts at 0.
    pub(super) fn ring_start(&mut self, r: Reg) -> Option<Value> {
        (r == PLACE && self.is_geometry()).then(|| self.word(0))
    }

    /// Reads a line that only one of these two programs has; `false` for any
    /// other.
    pub(super) fn ring_line(&mut self, inst: &Inst, line: &Line) -> Result<bool, Refused> {
        let geometry = self.is_geometry();
        if !geometry && !self.feeds() {
            return Ok(false);
        }
        match &inst.fields {
            Fields::Sop { dst: Some(dst), src, .. }
                if !geometry
                    && inst.name() == "s_bfe_u32"
                    && self.is_start(&src[0], line, WAVE)
                    && Self::literal(&src[1]) == Some(WAVE_FIELD) =>
            {
                let none = self.word(0);
                self.result(dst, &[none], line);
            }
            Fields::Smem { data: Some(dst), base: Operand::Scalar { code, .. }, offset: OWN_PART, .. }
                if geometry && inst.name() == "s_load_dword" && self.is_own(line.read(Reg::scalar(*code))) =>
            {
                let none = self.word(0);
                self.result(dst, &[none], line);
            }
            // The console waits for what the other program reads.
            Fields::Sopp { .. } if inst.name() == "s_barrier" => {}
            Fields::Sopp { imm } if geometry && inst.name() == "s_sendmsg" => self.message(*imm)?,
            Fields::Ds { dst, addr: Some(addr), data, offset0, offset1, gds: false } => {
                let name = inst.name();
                let (bytes, count) = match name {
                    "ds_read_b32" | "ds_write_b32" => (4, 1),
                    "ds_read_b64" | "ds_write_b64" => (8, 1),
                    "ds_read2_b32" | "ds_write2_b32" => (4, 2),
                    "ds_read2_b64" | "ds_write2_b64" => (8, 2),
                    _ => return self.refuse(format!("the group memory line {name}")),
                };
                let base = self.operand(addr, 0, line)?;
                let Some((lanes, base)) = self.byte_of(base) else {
                    return self.refuse("a vertex at a place that the program computes");
                };
                let whole = u32::from(*offset0) | u32::from(*offset1) << 8;
                let starts = if count == 1 { [whole; 2] } else { [offset0, offset1].map(|&o| u32::from(o) * bytes) };
                for (k, start) in starts.into_iter().enumerate().take(count) {
                    for word in 0..bytes / 4 {
                        let at = base.wrapping_add(start + 4 * word);
                        if let Some(Operand::Vector { reg, .. }) = *dst {
                            if !geometry || lanes != 0 {
                                return self.refuse("a read of a vertex already given");
                            }
                            let v = self.corner(at)?;
                            let to = reg + (k as u32 * bytes / 4 + word) as u16;
                            self.result(&Operand::Vector { reg: to, dwords: 1 }, &[v], line);
                        } else {
                            let v = self.operand(&data[k], word as u8, line)?;
                            self.keep(lanes, at, v)?;
                        }
                    }
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Whether a number is the first word of the console's own address, moved
    /// or not.
    fn is_own(&self, mut n: Option<Num>) -> bool {
        while let Some(num) = n.filter(|&n| n != NEVER) {
            match self.flow.graph.origin[num.0 as usize] {
                Origin::Entry(r) => return r == OWN,
                Origin::Line { block, line } => {
                    let Some(Item::Line { block: b, line: i, .. }) = self.flow.nodes[block].items.get(line) else { return false };
                    let reads = &self.flow.graph.lines[block][line].reads;
                    n = match (self.blocks[*b].insts[*i].name(), &reads[..]) {
                        ("s_mov_b32", [one]) => Some(one.1),
                        _ => return false,
                    };
                }
                Origin::Phi { .. } => return false,
            }
        }
        false
    }

    /// An address as `lanes * the lane's number + bytes`.
    fn byte_of(&self, v: Value) -> Option<(u32, u32)> {
        let d = self.d.p.def(v);
        let of = |k: usize| self.byte_of(d.args[k]);
        let fixed = |k: usize| of(k).filter(|a| a.0 == 0).map(|a| a.1);
        Some(match d.op {
            Op::Constant(k) => (0, k),
            Op::LaneIndex => (1, 0),
            Op::Bits => of(0)?,
            Op::IntAdd => {
                let (a, b) = (of(0)?, of(1)?);
                (a.0.wrapping_add(b.0), a.1.wrapping_add(b.1))
            }
            Op::ShiftLeft => {
                let (a, by) = (of(0)?, fixed(1)? & 31);
                (a.0 << by, a.1 << by)
            }
            // The number of a lane is below 2^24, so is any place.
            Op::IntMul | Op::UnsignedMul24 => {
                let (a, by) = of(0).zip(fixed(1)).or_else(|| of(1).zip(fixed(0)))?;
                (a.0.wrapping_mul(by), a.1.wrapping_mul(by))
            }
            Op::ShiftRight => (0, fixed(0)? >> (fixed(1)? & 31)),
            Op::And => (0, fixed(0)? & fixed(1)?),
            Op::Or => (0, fixed(0)? | fixed(1)?),
            Op::UnsignedField => {
                let (first, count) = (fixed(1)? & 31, fixed(2)? & 31);
                (0, fixed(0)? >> first & ((1 << count) - 1))
            }
            _ => return None,
        })
    }

    /// The word at a byte of the vertices a geometry program is given.
    fn corner(&mut self, at: u32) -> Result<Value, Refused> {
        let inputs = &self.d.p.interface.inputs;
        let one = Self::vertex_bytes(inputs).max(1);
        let (vertex, row, column) = (at / one, at % one / ROW, (at % ROW / 4) as u8);
        let here = |p: &crate::clean::Parameter| {
            p.place.is_some_and(|to| u32::from(to.row) == row && (to.column..to.column + p.ty.width).contains(&column))
        };
        let Some(number) = inputs.iter().position(here).filter(|_| at.is_multiple_of(4)) else {
            return self.refuse("a value of a vertex that the signature does not list");
        };
        if inputs[number].ty.scalar.bits() != 32 {
            return self.refuse("a vertex row of halves");
        }
        let part = column - inputs[number].place.map_or(0, |to| to.column);
        self.entry(Input::AtVertex { number: number as u8, vertex: vertex as u8, part })
    }

    /// The bytes of all the vertices a thread gives.
    fn part_bytes(&self) -> u32 {
        let one = Self::vertex_bytes(&self.d.p.interface.outputs);
        match self.d.p.stage {
            Stage::Geometry { vertices, .. } => one * vertices,
            _ => one,
        }
    }

    fn keep(&mut self, lanes: u32, at: u32, v: Value) -> Result<(), Refused> {
        if lanes != self.part_bytes() || at >= lanes || !at.is_multiple_of(4) {
            return self.refuse("a vertex outside the thread's own part");
        }
        if at < self.ring.vertices * Self::vertex_bytes(&self.d.p.interface.outputs) {
            return self.refuse("a vertex that changes after it was given");
        }
        self.ring.words.insert(at, (v, self.ring.node));
        Ok(())
    }

    /// `s_sendmsg` of a geometry program: a vertex is given, a strip ends.
    fn message(&mut self, imm: u16) -> Result<(), Refused> {
        let (what, how, stream) = (imm & 15, imm >> 4 & 3, imm >> 8 & 3);
        if what == DONE && how == 0 {
            return Ok(());
        }
        if what != GIVES || how == 0 {
            return self.refuse("a message to the console");
        }
        if stream != 0 {
            return self.refuse("a geometry program that gives to several streams");
        }
        // How many vertices came before has to be the same on every way here.
        let (g, n) = (&self.flow.graph, self.ring.node);
        if g.inner[n].is_some() || !self.ring.said.iter().all(|&s| g.dominates(s, n)) {
            return self.refuse("vertices that a geometry program gives on some of its ways");
        }
        self.ring.said.push(n);
        if how & 2 != 0 {
            self.give_kept(self.ring.vertices)?;
            self.ring.vertices += 1;
            self.gives(Op::Emit, Ty::U32, &[]);
        }
        if how & 1 != 0 {
            self.gives(Op::Cut, Ty::U32, &[]);
        }
        Ok(())
    }

    /// What a vertex program in front of a geometry program gives, at its end.
    pub(super) fn ring_end(&mut self) -> Result<(), Refused> {
        if self.feeds() { self.give_kept(0) } else { Ok(()) }
    }

    /// The outputs, from the words of vertex `k`.
    fn give_kept(&mut self, k: u32) -> Result<(), Refused> {
        let (start, n) = (k * Self::vertex_bytes(&self.d.p.interface.outputs), self.ring.node);
        for number in 0..self.d.p.interface.outputs.len() {
            let p = &self.d.p.interface.outputs[number];
            let Some(at) = p.place else { return self.refuse("a value of a vertex without a place") };
            if p.ty.scalar.bits() != 32 {
                return self.refuse("a vertex row of halves");
            }
            let unwritten = self.native.signature.unwritten[number];
            let mut words = [None; 4];
            for (k, to) in words.iter_mut().enumerate().take(usize::from(p.ty.width)).filter(|(k, _)| unwritten >> k & 1 == 0) {
                let byte = start + u32::from(at.row) * ROW + 4 * (u32::from(at.column) + k as u32);
                let made = self.ring.words.get(&byte).filter(|w| self.flow.graph.dominates(w.1, n));
                let Some(&(v, _)) = made else { return self.refuse("a vertex that is given before it is whole") };
                *to = Some(v);
            }
            // One that no line writes: a geometry program says it all the same,
            // as after a vertex nothing is left of the last.
            if words != [None; 4] || self.is_geometry() {
                self.give(number, words);
            }
        }
        Ok(())
    }
}
