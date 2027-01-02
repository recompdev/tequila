//! The forms of one program that the pipelines of the host ask for. Each is a
//! change of the clean program between reading and writing: the same program,
//! with one thing more or less in front of the rasteriser.

use crate::clean::{
    Access, AccessId, Address, At, Binding, Body, Bound, Class, Clean, Compare, Def, Element, FloatMode, Input, Interface, Interpolation,
    Join, Offset, Op, Parameter, Place, Resource, ResourceId, Scalar, Semantic, Shape, Stage, Stmt, Ty, Value, What,
};
use crate::hash::Map as HashMap;

/// The root constant with the four bits of [`PixelForm::quad_mask`], as the root
/// slot the layout knows it by. The title has no slot of this number.
pub(super) const QUAD_MASK_SLOT: u8 = 247;
/// The root view with the groups of [`MeshForm::limited`]: `t248 space1`.
pub(super) const GROUP_LIMIT_SLOT: u8 = 248;

/// What is asked of a program beside what the container says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Form<'a> {
    #[default]
    Plain,
    Pixel(PixelForm),
    Mesh(MeshForm<'a>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PixelForm {
    /// The title's flag on its shader object: the depth test the program asks
    /// for stays in front of it, whatever it kills or stores.
    pub forced_order: bool,
    pub quad_mask: Option<QuadMask>,
    /// Behind a mesh program whose outputs are too many: only the inputs that
    /// are read, and of each no more than its last part read.
    pub linked: bool,
}

/// Of each 2x2 pixels only those run whose bit is set in a root constant,
/// `b0 space 0xE000`, bit `(x & 1) | (y & 1) << 1`. The others write nothing,
/// no depth either.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QuadMask {
    /// Where the stage in front has the position in its signature, for a
    /// program that does not read it. `None`: behind the program's own rows.
    pub position_row: Option<u8>,
    /// The program's own early depth test stays: right only where the pipeline
    /// writes neither depth nor stencil.
    pub keeps_early: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MeshForm<'a> {
    /// A group whose number is not below the word at `t248 space1` does nothing
    /// and draws nothing.
    pub limited: bool,
    pub linked: Option<Behind<'a>>,
}

/// Which outputs of a mesh program anybody reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Behind<'a> {
    /// No pixel program.
    Nobody,
    /// The DXIL of the pixel program, in its linked form.
    Pixel(&'a [u8]),
}

/// Makes the form of `p`. `early`: the console's own depth order of the pixel
/// program is an early one. An error is a refusal by name.
pub(super) fn make(p: &mut Clean, form: &Form, early: bool) -> Result<(), &'static str> {
    match (form, p.stage) {
        (Form::Plain, _) => Ok(()),
        (Form::Pixel(form), Stage::Pixel { .. }) => pixel(p, form, early),
        (Form::Mesh(form), Stage::Mesh { .. }) => {
            if let Some(behind) = form.linked {
                keep_outputs(p, &read_by(behind)?);
            }
            if form.limited { limit_groups(p) } else { Ok(()) }
        }
        _ => Err("a form of another stage"),
    }
}

fn pixel(p: &mut Clean, form: &PixelForm, early: bool) -> Result<(), &'static str> {
    if form.forced_order && early {
        let own = |a: &Parameter| a.semantic.is_depth() || matches!(a.semantic, Semantic::StencilReference | Semantic::Coverage);
        if p.interface.outputs.iter().any(own) {
            return Err("a forced depth order of a program that writes depth, stencil or coverage");
        }
        p.stage = Stage::Pixel { early_depth: true };
    }
    if let Some(mask) = form.quad_mask {
        quad_mask(p, mask)?;
    }
    if form.linked {
        keep_inputs(p);
    }
    Ok(())
}

/// A program of the host's own, before it has a line.
pub(super) fn without_lines(stage: Stage, interface: Interface) -> Clean {
    Clean {
        stage,
        interface,
        wave: 64,
        float: FloatMode::default(),
        helpers: false,
        helpers_count: false,
        root: vec![],
        resources: vec![],
        group_bytes: 0,
        joins: vec![],
        values: vec![],
        accesses: vec![],
        bodies: vec![vec![]],
        main: Body(0),
        routed: 0,
        turned: Default::default(),
    }
}

/// Lines in front of the program, or behind some part of it.
pub(super) struct Lines<'a> {
    pub p: &'a mut Clean,
    pub lines: Vec<Stmt>,
}

impl Lines<'_> {
    pub fn add(&mut self, op: Op, ty: Ty, args: &[Value], uniform: bool) -> Value {
        let mut all = [Value::NONE; 4];
        all[..args.len()].copy_from_slice(args);
        self.p.add(Def { op, ty, args: all, uniform, precise: false, place: u32::MAX })
    }

    fn u32(&mut self, k: u32) -> Value {
        self.add(Op::Constant(k), Ty::U32, &[], true)
    }

    pub fn make(&mut self, op: Op, ty: Ty, args: &[Value]) -> Value {
        let uniform = args.iter().all(|&a| self.p.def(a).uniform);
        let v = self.add(op, ty, args, uniform);
        self.lines.push(Stmt::Let(v));
        v
    }

    pub fn effect(&mut self, op: Op, ty: Ty, args: &[Value]) {
        let v = self.add(op, ty, args, false);
        self.lines.push(Stmt::Do(v));
    }

    /// The first word of a buffer of the host's own.
    fn word(&mut self, class: Class, slot: u8) -> Value {
        let bound = Bound::Root { slot };
        let r = Resource { class, shape: Shape::Bytes, element: Element::None, channels: 0, bound, layout: vec![], register: None, ordered: false };
        self.p.resources.push(r);
        let resource = ResourceId(self.p.resources.len() as u32 - 1);
        self.p.accesses.push(Access {
            on: Some(Binding { resource, index: None, per_lane: false }),
            at: Address::Bytes(Offset::default()),
            what: What::Load { mask: 1, level: None },
            field: None,
            coherent: false,
        });
        self.make(Op::Access(AccessId(self.p.accesses.len() as u32 - 1)), Ty::U32, &[])
    }

    fn zero(&mut self, ty: Ty) -> Value {
        let one = self.add(Op::Constant(0), Ty::one(ty.scalar), &[], true);
        if ty.width == 1 { one } else { self.make(Op::Vector, ty, &[one; 4][..ty.width.into()]) }
    }
}

fn body(p: &mut Clean, lines: Vec<Stmt>) -> Body {
    p.bodies.push(lines);
    Body(p.bodies.len() as u32 - 1)
}

fn quad_mask(p: &mut Clean, mask: QuadMask) -> Result<(), &'static str> {
    if !mask.keeps_early {
        // A test in front of the program would write the depth of the pixels
        // that are left out.
        p.stage = Stage::Pixel { early_depth: false };
    }
    if !p.interface.inputs.iter().any(|a| a.semantic == Semantic::Position) {
        let rows = || p.interface.inputs.iter().filter_map(|a| a.place).map(|at| at.row);
        let row = match mask.position_row {
            Some(row) if rows().any(|r| r == row) => return Err("a quad mask whose position row holds an input"),
            Some(row) => row,
            None => rows().max().map_or(0, |last| last + 1),
        };
        p.interface.inputs.push(Parameter {
            semantic: Semantic::Position,
            index: 0,
            ty: Ty::of(Scalar::F32, 4),
            interpolation: Interpolation::Smooth { perspective: false, at: At::Center },
            place: Some(Place { row, column: 0 }),
        });
    }
    let mut l = Lines { p, lines: Vec::new() };
    let one = l.u32(1);
    let [x, y] = [0, 1].map(|axis| {
        let at = l.add(Op::Input(Input::Position(axis)), Ty::F32, &[], false);
        let whole = l.make(Op::FloatToUnsigned, Ty::U32, &[at]);
        l.make(Op::And, Ty::U32, &[whole, one])
    });
    let y = l.make(Op::ShiftLeft, Ty::U32, &[y, one]);
    let place = l.make(Op::Or, Ty::U32, &[x, y]);
    let bits = l.word(Class::Constants, QUAD_MASK_SLOT);
    let bit = l.make(Op::ShiftRight, Ty::U32, &[bits, place]);
    let bit = l.make(Op::And, Ty::U32, &[bit, one]);
    let none = l.u32(0);
    let left_out = l.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[bit, none]);
    let mut lines = l.lines;
    let (then, other) = (body(p, vec![Stmt::Kill]), body(p, vec![]));
    lines.push(Stmt::If { when: left_out, then, other });
    p.bodies[p.main.0 as usize].splice(0..0, lines);
    Ok(())
}

/// Calls `f` with every value a line in `lines` or below reads.
fn each_read(p: &mut Clean, lines: &[Stmt], f: &mut impl FnMut(&mut Value)) {
    for &line in lines {
        if let Stmt::Let(v) | Stmt::Do(v) = line {
            let d = &mut p.values[v.0 as usize];
            d.args.iter_mut().filter(|a| **a != Value::NONE).for_each(&mut *f);
            if let Op::Access(a) = d.op {
                p.accesses[a.0 as usize].each_value_mut(&mut *f);
            }
        }
        for inside in inside(line) {
            let mut lines = std::mem::take(&mut p.bodies[inside.0 as usize]);
            each_read(p, &lines, f);
            conditions(&mut lines, f);
            p.bodies[inside.0 as usize] = lines;
        }
    }
}

/// What the lines themselves read, not the values they make.
fn conditions(lines: &mut [Stmt], f: &mut impl FnMut(&mut Value)) {
    for line in lines {
        if let Stmt::Set(_, v) | Stmt::If { when: v, .. } = line {
            f(v);
        }
    }
}

fn inside(line: Stmt) -> impl Iterator<Item = Body> {
    let two = match line {
        Stmt::If { then, other, .. } => [Some(then), Some(other)],
        Stmt::Loop { body, .. } => [Some(body), None],
        _ => [None, None],
    };
    two.into_iter().flatten()
}

/// The program goes into two arms of one question, the lines in front of its
/// counts and those behind, and the counts stand between them: D3D12 wants them
/// said on every way, and the AMD driver takes the counts of a group that says
/// none out of memory nobody wrote. The question has one answer for the group,
/// so its barriers still meet.
fn limit_groups(p: &mut Clean) -> Result<(), &'static str> {
    let mut before = std::mem::take(&mut p.bodies[p.main.0 as usize]);
    let says = |s: &Stmt| matches!(*s, Stmt::Do(v) if p.def(v).op == Op::MeshCounts);
    let Some(at) = before.iter().position(says) else {
        return Err("a mesh program that does not say its counts in its main body");
    };
    let mut behind = before.split_off(at);
    let Stmt::Do(counts) = behind.remove(0) else { unreachable!("the line was found by it") };

    // What the first arm makes and the lines after it read goes through a join.
    let made: Vec<Value> = before.iter().filter_map(|s| if let Stmt::Let(v) = s { Some(*v) } else { None }).collect();
    let mut wanted: HashMap<Value, Option<Value>> = made.iter().map(|&v| (v, None)).collect();
    let mut order = Vec::new();
    let mut ask = |v: &mut Value| {
        if let Some(None) = wanted.get(v)
            && !order.contains(v)
        {
            order.push(*v);
        }
    };
    each_read(p, &[Stmt::Do(counts)], &mut ask);
    each_read(p, &behind, &mut ask);
    conditions(&mut behind, &mut ask);

    let mut l = Lines { p, lines: Vec::new() };
    let group = l.add(Op::Input(Input::GroupId(0)), Ty::U32, &[], true);
    let groups = l.word(Class::Read, GROUP_LIMIT_SLOT);
    let drawn = l.make(Op::Compare(Compare::UnsignedLt), Ty::BOOL, &[group, groups]);
    let mut main = std::mem::take(&mut l.lines);
    let mut reads = Vec::new();
    for &v in &order {
        let Def { ty, uniform, .. } = *l.p.def(v);
        l.p.joins.push(ty);
        let j = Join(l.p.joins.len() as u32 - 1);
        before.push(Stmt::Set(j, v));
        let zero = l.zero(ty);
        l.lines.push(Stmt::Set(j, zero));
        let read = l.add(Op::Join(j), ty, &[], uniform);
        reads.push(Stmt::Let(read));
        wanted.insert(v, Some(read));
    }
    let not_drawn = std::mem::take(&mut l.lines);
    // A count that is no value of the first arm is 0 too where nothing is drawn.
    let zero = l.u32(0);
    let said = l.p.def(counts).args;
    let said = [said[0], said[1]].map(|n| match wanted.get(&n) {
        Some(Some(read)) => *read,
        _ => l.make(Op::Select, Ty::U32, &[drawn, n, zero]),
    });
    reads.append(&mut l.lines);
    let args = &mut p.values[counts.0 as usize].args;
    (args[0], args[1]) = (said[0], said[1]);
    let mut replace = |v: &mut Value| {
        if let Some(Some(read)) = wanted.get(v) {
            *v = *read;
        }
    };
    each_read(p, &behind, &mut replace);
    conditions(&mut behind, &mut replace);

    let (then, other) = (body(p, before), body(p, not_drawn));
    main.push(Stmt::If { when: drawn, then, other });
    main.append(&mut reads);
    main.push(Stmt::Do(counts));
    let (then, other) = (body(p, behind), body(p, vec![]));
    main.push(Stmt::If { when: drawn, then, other });
    p.bodies[p.main.0 as usize] = main;
    Ok(())
}

/// Leaves out the parts of the author's own inputs that no line reads, from the
/// last one back; an input without any goes. System values stay.
fn keep_inputs(p: &mut Clean) {
    let mut read = vec![0; p.interface.inputs.len()];
    for d in &p.values {
        if let Op::Input(Input::Parameter { number, part } | Input::AtVertex { number, part, .. }) = d.op {
            let width = &mut read[usize::from(number)];
            *width = u8::max(*width, part + 1);
        }
    }
    let numbers = keep(&mut p.interface.inputs, |n, _| read[n]);
    for d in &mut p.values {
        if let Op::Input(Input::Parameter { number, .. } | Input::AtVertex { number, .. }) = &mut d.op {
            *number = numbers[usize::from(*number)].expect("an input that is read stays");
        }
    }
}

/// Narrows each parameter of the author's own to the width `f` says; 0 leaves it
/// out. The new number of each.
fn keep(list: &mut Vec<Parameter>, f: impl Fn(usize, &Parameter) -> u8) -> Vec<Option<u8>> {
    let (mut old, mut next) = (0, 0);
    let mut numbers = Vec::new();
    list.retain_mut(|a| {
        if matches!(a.semantic, Semantic::Named(_)) {
            a.ty.width = a.ty.width.min(f(old, a));
        }
        old += 1;
        let stays = a.ty.width > 0;
        numbers.push(stays.then_some(next));
        next += u8::from(stays);
        stays
    });
    numbers
}

/// An input of the pixel program: name, number, and how many of its parts are up to
/// the last one read.
type Read = (String, u32, u8);

fn read_by(behind: Behind) -> Result<Vec<Read>, &'static str> {
    let Behind::Pixel(dxil) = behind else { return Ok(Vec::new()) };
    inputs_read(dxil).ok_or("a pixel program behind a mesh without its input signature")
}

/// The input signature of a DXIL container: `n` elements of 32 bytes behind two
/// words, each with its name's place, its number, its parts and those read.
fn inputs_read(dxil: &[u8]) -> Option<Vec<Read>> {
    let word = |b: &[u8], at: usize| Some(u32::from_le_bytes(*b.get(at..)?.first_chunk()?));
    if !dxil.starts_with(b"DXBC") {
        return None;
    }
    let part = (0..word(dxil, 28)? as usize).find_map(|n| {
        let at = word(dxil, 32 + 4 * n)? as usize;
        let size = word(dxil, at + 4)? as usize;
        (dxil.get(at..at + 4)? == b"ISG1").then(|| dxil.get(at + 8..at + 8 + size))?
    })?;
    let first = word(part, 4)? as usize;
    let element = |n: usize| {
        let e = part.get(first + 32 * n..)?.get(..32)?;
        let name = part.get(word(e, 4)? as usize..)?.split(|c| *c == 0).next()?;
        let read = e[25] >> e[24].trailing_zeros().min(7);
        Some((String::from_utf8(name.to_vec()).ok()?, word(e, 8)?, 8 - read.leading_zeros() as u8))
    };
    (0..word(part, 0)? as usize).map(element).collect()
}

/// Leaves out what of the outputs nobody reads, and the lines that write it.
fn keep_outputs(p: &mut Clean, read: &[Read]) {
    let parts = |a: &Parameter| {
        let Semantic::Named(name) = &a.semantic else { return a.ty.width };
        let same = |r: &&Read| r.1 == a.index && r.0.eq_ignore_ascii_case(name);
        read.iter().filter(same).map(|r| r.2).max().unwrap_or(0)
    };
    let vertex = keep(&mut p.interface.outputs, |_, a| parts(a));
    let primitive = keep(&mut p.interface.primitives, |_, a| parts(a));
    crate::edit::each_line(p, |e, line| {
        let Stmt::Do(v) = *line else { return false };
        let Def { op, ty, args, .. } = *e.p.def(v);
        let (numbers, list, n) = match op {
            Op::VertexOutput(n) => (&vertex, &e.p.interface.outputs, n),
            Op::PrimitiveOutput(n) => (&primitive, &e.p.interface.primitives, n),
            _ => return false,
        };
        let Some(new) = numbers[usize::from(n)] else {
            e.drop_line();
            return true;
        };
        let now = list[usize::from(new)].ty;
        if now != ty {
            let one = Ty::one(now.scalar);
            let parts: Vec<Value> = (0..now.width).map(|k| e.make(Op::Part(k), one, &[args[1]], v)).collect();
            let value = if let [one] = parts[..] { one } else { e.make(Op::Vector, now, &parts, v) };
            e.p.values[v.0 as usize].args[1] = value;
        }
        let d = &mut e.p.values[v.0 as usize];
        d.ty = now;
        d.op = if matches!(op, Op::VertexOutput(_)) { Op::VertexOutput(new) } else { Op::PrimitiveOutput(new) };
        true
    });
}

#[cfg(test)]
#[path = "forms_tests.rs"]
mod tests;
