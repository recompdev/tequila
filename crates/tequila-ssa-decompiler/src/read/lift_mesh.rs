//! What goes into a mesh program and comes out of it. The console starts one
//! lane for each vertex and each triangle; a lane asks for the room, then
//! exports a vertex and a triangle under its own number in the group. The
//! ending the compiler adds is still there: [`super::super::mesh`] takes it off.

use super::*;
use crate::clean::Semantic;
use crate::read::gfx10::Fields;
use crate::read::stages::{Mesh, Record};

/// The scalar register with the wave's number in its group, and the field.
const WAVE: Reg = Reg::scalar(3);
const WAVE_FIELD: u32 = 24 | 4 << 16;
/// The vector register with the group's number, times the lanes the console
/// makes for a group.
const GROUP: Reg = Reg::vector(5);
/// `s_sendmsg`: room for so many vertices and triangles.
const ALLOCATE: u16 = 9;
/// The most vertices or triangles of a group, and its bits in a request and in
/// a triangle.
const COUNT_BITS: u32 = 12;

const POSITION: u8 = 12;
const DISTANCES: u8 = 13;
const TRIANGLE: u8 = 20;
const VALUES: std::ops::Range<u8> = 32..64;

/// What has been found of the registers a mesh program starts with.
#[derive(Debug, Default)]
pub(super) struct Starts {
    /// The wave's number in the group.
    wave: Option<Num>,
    /// The group's number, times the lanes of a group.
    group: Option<Num>,
}

impl Clean {
    /// What the record says of a mesh program.
    pub(super) fn of_mesh(&mut self, m: &Mesh) {
        self.stage = Stage::Mesh { threads: [m.threads, 1, 1], vertices: m.vertices, primitives: m.primitives };
        self.group_bytes = m.group_bytes;
    }
}

impl Lift<'_, '_> {
    fn mesh(&self) -> Option<&Mesh> {
        if let Record::Mesh(m) = &self.native.stage { Some(m) } else { None }
    }

    /// The number of `op` in `line`, where the program starts with it.
    fn starts_as(&self, op: &Operand, line: &Line) -> Option<Num> {
        match *op {
            Operand::Scalar { code, dwords: 1 } => line.read(Reg::scalar(code)),
            Operand::Vector { reg, dwords: 1 } => line.read(Reg::vector(reg)),
            _ => None,
        }
    }

    pub(super) fn is_start(&self, op: &Operand, line: &Line, of: Reg) -> bool {
        let n = self.starts_as(op, line);
        n.filter(|&n| n != NEVER).is_some_and(|n| self.flow.graph.origin[n.0 as usize] == Origin::Entry(of))
    }

    /// Whether a mesh program starts with its group's number as `n`. A way that
    /// brings it to a join left the register as it was, and nobody reads it.
    pub(super) fn is_group_start(&self, n: Num) -> bool {
        self.mesh().is_some() && n != NEVER && self.flow.graph.origin[n.0 as usize] == Origin::Entry(GROUP)
    }

    pub(super) fn literal(op: &Operand) -> Option<u32> {
        match *op {
            Operand::Literal(x) => Some(x),
            Operand::Const(c @ 128..=192) => Some(u32::from(c) - 128),
            _ => None,
        }
    }

    /// Reads a line that a mesh program alone has; `false` for any other.
    pub(super) fn mesh_line(&mut self, inst: &Inst, line: &Line) -> Result<bool, Refused> {
        let Some(m) = self.mesh() else { return Ok(false) };
        let (threads, most) = (m.threads, m.threads.max(m.vertices).max(m.primitives));
        let written = line.writes.first().map(|w| w.1);
        match &inst.fields {
            Fields::Sopp { imm } if inst.name() == "s_sendmsg" => {
                if *imm != ALLOCATE {
                    return self.refuse("a message to the console");
                }
                self.request(line)?;
            }
            Fields::Exp { target, src, compr, .. } => self.mesh_export(*target, src, *compr, line)?,
            Fields::Sop { src, .. }
                if inst.name() == "s_bfe_u32" && self.is_start(&src[0], line, WAVE) && Self::literal(&src[1]) == Some(WAVE_FIELD) =>
            {
                self.mesh.wave = written;
                return self.refuse("the wave's number in its group");
            }
            // `wave * 64 + lane`: with the lanes of the group in order, that is
            // the thread's number in it.
            Fields::Valu(v)
                if inst.name() == "v_lshl_add_u32"
                    && self.mesh.wave.is_some()
                    && self.starts_as(&v.src[0], line) == self.mesh.wave
                    && Self::literal(&v.src[1]) == Some(if self.native.wave64 { 6 } else { 5 }) =>
            {
                let lane = self.operand(&v.src[2], 0, line)?;
                if self.d.p.def(lane).op != Op::LaneIndex {
                    return self.refuse("the wave's number in its group");
                }
                let index = self.group_index();
                v.dst.iter().for_each(|to| self.result(to, &[index], line));
            }
            Fields::Valu(v) if inst.name() == "v_readfirstlane_b32" && self.is_start(&v.src[0], line, GROUP) => {
                self.mesh.group = written;
                return self.refuse("the group's number times its lanes");
            }
            Fields::Sop { dst: Some(dst), src, .. }
                if inst.name() == "s_lshr_b32" && self.mesh.group.is_some() && self.starts_as(&src[0], line) == self.mesh.group =>
            {
                if !most.is_power_of_two() || Self::literal(&src[1]) != Some(most.ilog2()) || threads > most {
                    return self.refuse("the group's number times its lanes");
                }
                let v = self.define(Op::Input(Input::GroupId(0)), Ty::U32, &[], None);
                self.d.p.values[v.0 as usize].place = u32::MAX;
                self.result(dst, &[v], line);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn group_index(&mut self) -> Value {
        let v = self.define(Op::Input(Input::GroupIndex), Ty::U32, &[], None);
        self.d.p.values[v.0 as usize].place = u32::MAX;
        v
    }

    pub(super) fn gives(&mut self, op: Op, ty: Ty, args: &[Value]) {
        let v = self.define(op, ty, args, None);
        self.now.push(Stmt::Do(v));
    }

    /// The room asked for: vertices and, above them, triangles.
    fn request(&mut self, line: &Line) -> Result<(), Refused> {
        let word = self.operand(&Operand::Scalar { code: super::super::registers::M0, dwords: 1 }, 0, line)?;
        let d = *self.d.p.def(word);
        let above = |v: Value| {
            let d = self.d.p.def(v);
            (d.op == Op::ShiftLeft && self.known(d.args[1]) == Some(COUNT_BITS)).then_some(d.args[0])
        };
        let (vertices, triangles) = match d.op {
            Op::Constant(k) => (self.word(k & ((1 << COUNT_BITS) - 1)), self.word(k >> COUNT_BITS)),
            Op::Or | Op::IntAdd => match (above(d.args[0]), above(d.args[1])) {
                (Some(t), None) => (d.args[1], t),
                (None, Some(t)) => (d.args[0], t),
                _ => return self.refuse("a request for vertices of an unknown form"),
            },
            _ => return self.refuse("a request for vertices of an unknown form"),
        };
        self.gives(Op::MeshCounts, Ty::U32, &[vertices, triangles]);
        Ok(())
    }

    fn mesh_export(&mut self, target: u8, src: &[Option<Operand>; 4], compressed: bool, line: &Line) -> Result<(), Refused> {
        if compressed {
            return self.refuse("an export of packed halves");
        }
        let mut words = [None; 4];
        for (to, s) in words.iter_mut().zip(src) {
            *to = s.as_ref().map(|s| self.operand(s, 0, line)).transpose()?;
        }
        match target {
            // The empty vertex of the ending.
            POSITION if words == [None; 4] => {}
            POSITION => {
                let outputs = &self.d.p.interface.outputs;
                let Some(number) = outputs.iter().position(|p| p.semantic == Semantic::Position) else {
                    return self.refuse("an export that the signature does not list");
                };
                self.vertex(number, words)?;
            }
            DISTANCES if self.distances.clips.is_empty() => self.distances.clips.extend(words.iter().flatten()),
            TRIANGLE => {
                let Some(word) = words[0].filter(|_| words[1..] == [None; 3]) else {
                    return self.refuse("values of a triangle");
                };
                let which = self.group_index();
                self.gives(Op::Triangle, Ty::U32, &[which, word]);
            }
            _ if VALUES.contains(&target) => self.values(target - VALUES.start, words)?,
            _ => return self.refuse(format!("an export to target {target}")),
        }
        Ok(())
    }

    /// `exp param`: the values of the signature it holds.
    fn values(&mut self, param: u8, words: [Option<Value>; 4]) -> Result<(), Refused> {
        for (n, own) in self.outputs(param, words)? {
            if vertex::is_distance(&self.d.p.interface.outputs[n]) {
                self.distances.given.extend(own.iter().flatten());
            }
            self.vertex(n, own)?;
        }
        Ok(())
    }

    /// Output `number` of the lane's vertex, whole.
    fn vertex(&mut self, number: usize, words: [Option<Value>; 4]) -> Result<(), Refused> {
        let ty = self.d.p.interface.outputs[number].ty;
        let words = &words[..usize::from(ty.width)];
        if words.iter().all(Option::is_none) {
            return Ok(());
        }
        let parts: Vec<Value> = words
            .iter()
            .map(|w| match w {
                Some(w) => self.read_as(*w, ty.scalar),
                None => self.define(Op::Undefined, Ty::one(ty.scalar), &[], None),
            })
            .collect();
        let whole = match parts[..] {
            [one] => one,
            _ => self.push(Op::Vector, ty, &parts, None),
        };
        let which = self.group_index();
        self.gives(Op::VertexOutput(number as u8), ty, &[which, whole]);
        Ok(())
    }
}
