//! What goes into a pixel program and comes out of it. The code interpolates in
//! two steps, by the number of an attribute, and exports to a target's number;
//! the author reads a parameter and gives a value back.

use super::*;
use crate::clean::{At, Interpolation, Parameter, Semantic};
use crate::read::gfx10::Fields;
use crate::read::gfx10::Valu;
use crate::read::stages::{Attribute, Begins, Pixel, Record, live, params};

/// Which component of which parameter an interpolation makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Wanted {
    number: u8,
    part: u8,
}

const DEPTH: u8 = 8;
const NOTHING: u8 = 9;

impl Clean {
    /// What the record and the signature say of the stage.
    pub(super) fn of_stage(&mut self, native: &Native, blocks: &[Block]) {
        self.interface = native.signature.interface.clone();
        match &native.stage {
            Record::Pixel(p) => {
                self.stage = Stage::Pixel { early_depth: p.early_depth };
                self.helpers = blocks.iter().flat_map(|b| &b.insts).any(live::widens);
            }
            Record::Vertex(_) => self.stage = Stage::Vertex,
            Record::Geometry => self.stage = native.signature.geometry.unwrap_or(self.stage),
            Record::Compute | Record::Mesh(_) => {}
        }
        if let Record::Mesh(m) = &native.stage {
            self.of_mesh(m);
        }
    }
}

impl Lift<'_, '_> {
    fn pixel(&self) -> Result<&Pixel, Refused> {
        match &self.native.stage {
            Record::Pixel(p) => Ok(p),
            _ => self.refuse("a line of a pixel in another stage"),
        }
    }

    /// Whether a number is a place in the triangle, which only an interpolation
    /// can read.
    pub(super) fn is_place(&self, n: Num) -> bool {
        let Some(&Origin::Entry(r)) = self.flow.graph.origin.get(n.0 as usize) else { return false };
        let begins = |p: &Pixel| p.begins.get(usize::from(r.0 - Reg::vector(0).0)).copied();
        r.is_vector() && matches!(self.pixel().ok().and_then(begins), Some(Begins::Place { .. }))
    }

    /// What vector register `n` of a graphics program starts with.
    pub(super) fn begins(&mut self, n: u16) -> Result<Value, Refused> {
        if let Record::Vertex(v) = &self.native.stage {
            return self.vertex_begins(v, n);
        }
        if self.native.stage == Record::Geometry {
            return self.geometry_begins(n);
        }
        let of = self.pixel()?.begins.get(usize::from(n)).copied();
        let input = match of {
            // A register the program starts without: the half a line keeps of
            // a word whose other half it writes, never what somebody reads.
            None => return Ok(self.define(Op::Undefined, Ty::U32, &[], None)),
            Some(Begins::Place { .. }) => return self.refuse("a place in the triangle read as a number"),
            Some(Begins::Other(what)) => return self.refuse(what),
            Some(Begins::Position(k)) => Input::Position(k),
            Some(Begins::FrontFace) => Input::FrontFace,
        };
        let v = self.entry(input)?;
        if input != Input::FrontFace {
            return Ok(v);
        }
        let (one, zero) = (self.word(1), self.word(0));
        Ok(self.select(v, one, zero))
    }

    /// An input as its parameter has it. It has no line.
    pub(super) fn entry(&mut self, input: Input) -> Result<Value, Refused> {
        let interface = &self.d.p.interface;
        let Some((number, _)) = interface.input(input) else {
            return self.refuse("an input that the signature does not list");
        };
        let ty = Ty::one(interface.inputs[usize::from(number)].ty.scalar);
        let v = self.define(Op::Input(input), ty, &[], None);
        self.d.p.values[v.0 as usize].place = u32::MAX;
        Ok(v)
    }

    /// The place in the triangle a register holds, through plain moves.
    fn place(&self, op: &Operand, line: &Line) -> Result<(bool, At, u8), Refused> {
        let Operand::Vector { reg, .. } = *op else { return self.refuse("an interpolation without its place") };
        let mut n = line.read(Reg::vector(reg));
        while let Some(num) = n.filter(|&n| n != NEVER) {
            match self.flow.graph.origin[num.0 as usize] {
                Origin::Entry(r) if r.is_vector() => {
                    let k = usize::from(r.0 - Reg::vector(0).0);
                    let Some(&Begins::Place { perspective, at, part }) = self.pixel()?.begins.get(k) else { break };
                    return Ok((perspective, at, part));
                }
                Origin::Line { block, line } => {
                    let Some(Item::Line { block: b, line: i, .. }) = self.flow.nodes[block].items.get(line) else { break };
                    let plain = matches!(&self.blocks[*b].insts[*i].fields, Fields::Valu(v) if v.dpp.is_none() && v.sdwa.is_none());
                    if self.blocks[*b].insts[*i].name() != "v_mov_b32" || !plain {
                        break;
                    }
                    n = self.flow.graph.lines[block][line].reads.iter().find(|r| r.0.is_vector()).map(|r| r.1);
                }
                _ => break,
            }
        }
        self.refuse("an interpolation at a place the program computed")
    }

    /// The parameter behind an attribute's channel: a word, or half of one.
    fn wanted(&self, attr: &Operand, high: bool) -> Result<(Wanted, Attribute), Refused> {
        let Operand::Attr { index, chan, .. } = *attr else { return self.refuse("an interpolation of no attribute") };
        let Some(&a) = self.pixel()?.attributes.get(usize::from(index)) else {
            return self.refuse("an attribute that the record does not list");
        };
        if high && a.second.is_none() {
            return self.refuse("the upper half of an attribute that is not packed");
        }
        let inputs = &self.d.p.interface.inputs;
        let held = self.native.places.get(usize::from(index)).into_iter().flatten();
        let here = |h: &params::Held| (0..inputs[usize::from(h.number)].ty.width).find(|&part| h.at(part) == (chan, high));
        let found = held.into_iter().find_map(|h| Some(Wanted { number: h.number, part: here(h)? }));
        match found {
            Some(w) => Ok((w, a)),
            None => self.refuse("an attribute that the signature does not list"),
        }
    }

    fn parameter(&self, w: Wanted) -> &Parameter {
        &self.d.p.interface.inputs[usize::from(w.number)]
    }

    /// The input by its number, or by its name where the system makes it.
    fn read_whole(&mut self, w: Wanted) -> Result<Value, Refused> {
        self.entry(match self.parameter(w).semantic {
            Semantic::PrimitiveId => Input::PrimitiveId,
            Semantic::Layer => Input::Layer,
            Semantic::Viewport => Input::Viewport,
            _ => Input::Parameter { number: w.number, part: w.part },
        })
    }

    /// `v_interp_*_f32`.
    pub(super) fn interpolate(&mut self, name: &str, dst: &Operand, src: &Operand, attr: &Operand, line: &Line) -> Result<(), Refused> {
        let v = match name {
            "v_interp_mov_f32" => self.uninterpolated(src, attr)?,
            _ => {
                let (w, a) = self.wanted(attr, false)?;
                if a.half {
                    return self.refuse("a half between the vertices read as a word");
                }
                self.at_place(w, src, attr, dst, line, name.starts_with("v_interp_p1"))?;
                self.read_whole(w)?
            }
        };
        self.result(dst, &[v], line);
        Ok(())
    }

    /// `v_interp_p1ll_f16` and `v_interp_p2_f16`.
    pub(super) fn interpolate_half(&mut self, name: &str, v: &Valu, line: &Line) -> Result<(), Refused> {
        let Operand::Attr { high, .. } = v.src[0] else { return self.refuse("an interpolation of no attribute") };
        let (w, a) = self.wanted(&v.src[0], high)?;
        if !a.half || v.neg | v.abs != 0 {
            return self.refuse("a word between the vertices read as a half");
        }
        let first = name.starts_with("v_interp_p1");
        let before = if first { &v.src[1] } else { &v.src[2] };
        self.at_place(w, &v.src[1], &v.src[0], before, line, first)?;
        let x = self.read_whole(w)?;
        self.vector_done(name, v, x, line)
    }

    /// Whether this step takes the place that the declaration says, and the
    /// second step what the first one made of the same channel.
    fn at_place(&mut self, w: Wanted, src: &Operand, attr: &Operand, before: &Operand, line: &Line, first: bool) -> Result<(), Refused> {
        let (perspective, at, part) = self.place(src, line)?;
        if self.parameter(w).interpolation != (Interpolation::Smooth { perspective, at }) || part != u8::from(!first) {
            return self.refuse("an interpolation at another place than declared");
        }
        if first {
            let made = line.writes.iter().filter(|w| w.0.is_vector()).map(|w| (w.1, *attr));
            self.halfway.extend(made);
            return self.refuse("the first half of an interpolation read as a number");
        }
        let Operand::Vector { reg, .. } = *before else { return self.refuse("an interpolation without its first half") };
        if !line.read(Reg::vector(reg)).is_some_and(|n| self.first_step_of(n, attr)) {
            return self.refuse("an interpolation without its first half");
        }
        Ok(())
    }

    /// Whether `n` is the first step for `attr`, on every way that brings it: a
    /// block that was written once for each of its ways makes the step in each.
    fn first_step_of(&self, n: Num, attr: &Operand) -> bool {
        let (mut open, mut seen, mut found) = (vec![n], vec![], false);
        while let Some(n) = open.pop() {
            if n == NEVER || seen.contains(&n) {
                continue;
            }
            seen.push(n);
            match self.flow.graph.origin[n.0 as usize] {
                Origin::Phi { block, phi } => open.extend(&self.flow.graph.phis[block][phi].args),
                _ if self.halfway.get(&n) == Some(attr) => found = true,
                _ => return false,
            }
        }
        found
    }

    /// `v_interp_mov_f32`: the value of one vertex.
    fn uninterpolated(&mut self, src: &Operand, attr: &Operand) -> Result<Value, Refused> {
        let Operand::Const(from) = *src else { return self.refuse("an interpolation of no attribute") };
        let one = |l: &mut Self, high: bool| {
            let (w, a) = l.wanted(attr, high)?;
            if l.parameter(w).interpolation != Interpolation::Flat {
                return l.refuse("the value of a vertex where one between them is declared");
            }
            match from {
                0..=2 if a.by_vertex => {
                    let vertex = (from + 1) % 3;
                    l.entry(Input::AtVertex { number: w.number, vertex, part: w.part })
                }
                2 => l.read_whole(w),
                _ => l.refuse("the difference between two vertices"),
            }
        };
        let (_, a) = self.wanted(attr, false)?;
        if !a.half {
            return one(self, false);
        }
        let low = one(self, false)?;
        // The other half of a row's odd last channel is nobody's.
        let high = match self.wanted(attr, true) {
            Ok(_) => one(self, true)?,
            Err(_) => self.constant(0, Scalar::U16),
        };
        let word = self.halves(low, high);
        Ok(word)
    }

    /// The compiler holds a depth that is never less than the triangle's own to
    /// that promise itself.
    fn bounded(&self, semantic: &Semantic, v: Value) -> Value {
        let held = match semantic {
            Semantic::DepthGreaterEqual => Op::FloatMax,
            Semantic::DepthLessEqual => Op::FloatMin,
            _ => return v,
        };
        let bare = |mut v: Value| {
            while self.d.p.def(v).op == Op::Bits {
                v = self.d.p.def(v).args[0];
            }
            v
        };
        let d = self.d.p.def(bare(v));
        let own = |a: Value| self.d.p.def(bare(a)).op == Op::Input(Input::Position(2));
        match d.args {
            [a, b, ..] if d.op == held && own(b) => a,
            [a, b, ..] if d.op == held && own(a) => b,
            _ => v,
        }
    }

    /// `exp`: a whole output.
    pub(super) fn export(&mut self, target: u8, src: &[Option<Operand>; 4], compressed: bool, line: &Line) -> Result<(), Refused> {
        if let Record::Vertex(v) = &self.native.stage {
            return self.vertex_export(v, target, src, compressed, line);
        }
        self.pixel()?;
        let outputs = &self.d.p.interface.outputs;
        let numbered = |is: &dyn Fn(&Parameter) -> bool| -> Vec<(u32, usize)> {
            let mut all: Vec<_> = outputs.iter().enumerate().filter(|(_, p)| is(p)).map(|(n, p)| (p.index, n)).collect();
            all.sort_unstable();
            all
        };
        let number = match target {
            NOTHING => return Ok(()),
            0..DEPTH => numbered(&|p| p.semantic == Semantic::Target).get(usize::from(target)).copied(),
            DEPTH if src[1..].iter().all(Option::is_none) => numbered(&|p| p.semantic.is_depth()).first().copied(),
            DEPTH => return self.refuse("a pixel that exports more than its depth"),
            _ => return self.refuse(format!("an export to target {target}")),
        };
        let Some((_, number)) = number else { return self.refuse("an export that the signature does not list") };
        if compressed {
            return self.refuse("an export of packed halves");
        }
        let (ty, semantic) = (outputs[number].ty, outputs[number].semantic.clone());
        let mut words = [None; 4];
        for (to, s) in words.iter_mut().zip(&src[..usize::from(ty.width)]) {
            let Some(s) = s else { continue };
            let word = self.operand(s, 0, line)?;
            let word = self.bounded(&semantic, word);
            *to = Some(if ty.scalar.bits() == 16 { self.half(word, false, ty.scalar) } else { word });
        }
        self.give(number, words);
        Ok(())
    }

    /// Output `number` gets these words; `None` for what nobody makes.
    pub(super) fn give(&mut self, number: usize, words: [Option<Value>; 4]) {
        let ty = self.d.p.interface.outputs[number].ty;
        let part = |l: &mut Self, w: &Option<Value>| match *w {
            Some(w) => l.read_as(w, ty.scalar),
            None => l.define(Op::Undefined, Ty::one(ty.scalar), &[], None),
        };
        let parts: Vec<Value> = words[..usize::from(ty.width)].iter().map(|w| part(self, w)).collect();
        let whole = match parts[..] {
            [one] => one,
            _ => self.push(Op::Vector, ty, &parts, None),
        };
        let v = self.define(Op::Output(number as u8), ty, &[whole], None);
        self.now.push(Stmt::Do(v));
    }
}
