//! The rules of a stage: what its interface may hold, and that a line reads
//! and writes what is declared, in the way its stage can.

use super::{Checked, Checker, broken};
use crate::clean::{At, Body, Clean, Def, Input, Interpolation, Lanes, Op, Parameter, Scalar, Semantic, Stage, Stmt, Ty, Value};

/// The most parameters of a list: a number is 8 bits, and a signature has 32
/// rows of four.
const MOST: usize = 128;

pub(super) fn interface(p: &Clean) -> Checked {
    let i = &p.interface;
    let (inputs, outputs, primitives) = match p.stage {
        Stage::Compute { .. } => (false, false, false),
        Stage::Vertex | Stage::Pixel { .. } | Stage::Geometry { .. } => (true, true, false),
        Stage::Mesh { .. } => (false, true, true),
    };
    for (list, allowed) in [(&i.inputs, inputs), (&i.outputs, outputs), (&i.primitives, primitives)] {
        if !allowed && !list.is_empty() {
            return Err(broken("a parameter in a list its stage has not", None));
        }
        if list.len() > MOST {
            return Err(broken("more parameters than a signature holds", None));
        }
        for (n, a) in list.iter().enumerate() {
            parameter(a)?;
            for b in &list[..n] {
                if a.semantic == b.semantic && a.index == b.index {
                    return Err(broken("two parameters of one name", None));
                }
                together(a, b)?;
            }
        }
    }
    if p.helpers && !matches!(p.stage, Stage::Pixel { .. }) || p.helpers_count && !p.helpers {
        return Err(broken("helper lanes counted where none run", None));
    }
    // The card promises such a depth only for a position inside the triangle.
    let bounded = |a: &Parameter| matches!(a.semantic, Semantic::DepthGreaterEqual | Semantic::DepthLessEqual);
    let middle = |a: &Parameter| matches!(a.interpolation, Interpolation::Smooth { at: At::Center, .. });
    if i.outputs.iter().any(bounded) && i.inputs.iter().any(|a| a.semantic == Semantic::Position && middle(a)) {
        return Err(broken("a bounded depth beside a position at the pixel's middle", None));
    }
    // Between the vertices the rasteriser has to know what to do.
    let raster = match p.stage {
        Stage::Pixel { .. } => &i.inputs,
        Stage::Vertex | Stage::Mesh { .. } | Stage::Geometry { .. } => &i.outputs,
        Stage::Compute { .. } => return Ok(()),
    };
    if raster.iter().any(|a| a.interpolation == Interpolation::None && a.semantic.has_place()) {
        return Err(broken("a value between the vertices without an interpolation", None));
    }
    if raster.iter().any(|a| !a.ty.scalar.is_float() && matches!(a.interpolation, Interpolation::Smooth { .. })) {
        return Err(broken("a whole number between the vertices", None));
    }
    Ok(())
}

fn parameter(a: &Parameter) -> Checked {
    if !(1..=4).contains(&a.ty.width) {
        return Err(broken("a parameter whose width is not 1 to 4", None));
    }
    if a.ty.scalar == Scalar::Bool && a.semantic != Semantic::FrontFace && a.semantic != Semantic::CullPrimitive {
        return Err(broken("a condition as a parameter", None));
    }
    match a.place {
        Some(at) if !a.semantic.has_place() || at.row > 31 || at.column + a.ty.width > 4 => {
            Err(broken("a parameter with a place it cannot have", None))
        }
        // A geometry program is given the number beside its vertices.
        None if a.semantic.has_place() && a.semantic != Semantic::PrimitiveId => Err(broken("a parameter without its place", None)),
        _ => Ok(()),
    }
}

/// Two parameters of one list.
fn together(a: &Parameter, b: &Parameter) -> Checked {
    let (Some(x), Some(y)) = (a.place, b.place) else { return Ok(()) };
    if x.row != y.row {
        return Ok(());
    }
    if x.column < y.column + b.ty.width && y.column < x.column + a.ty.width {
        return Err(broken("two parameters in one place", None));
    }
    if a.interpolation != b.interpolation {
        return Err(broken("two interpolations in one row", None));
    }
    if (a.ty.scalar.bits() == 16) != (b.ty.scalar.bits() == 16) {
        return Err(broken("half words and words in one row", None));
    }
    Ok(())
}

impl Checker<'_> {
    /// An input against its declaration.
    pub(super) fn input(&self, v: Value, d: &Def, input: Input) -> Checked {
        use Input::*;
        let wrong = |rule| Err(broken(rule, v));
        let stage = self.p.stage;
        match input {
            GroupId(_) | ThreadInGroup(_) | DispatchThread(_) | GroupIndex if stage.threads().is_none() => {
                return wrong("a thread of a stage without groups");
            }
            GroupId(_) | ThreadInGroup(_) | DispatchThread(_) | GroupIndex | RootConstant { .. } => return Ok(()),
            _ => {}
        }
        let Some((number, part)) = self.p.interface.input(input) else {
            return wrong("an input that is not declared");
        };
        let of = &self.p.interface.inputs[usize::from(number)];
        if part >= of.ty.width || d.ty != Ty::one(of.ty.scalar) {
            return wrong("an input read as another type");
        }
        match input {
            AtVertex { vertex, .. } if let Stage::Geometry { takes, .. } = stage => {
                if vertex < takes.count() { Ok(()) } else { wrong("a vertex that the program is not given") }
            }
            // The system gives it beside the vertices.
            PrimitiveId => Ok(()),
            _ if matches!(stage, Stage::Geometry { .. }) => wrong("a value of a vertex that does not say which"),
            Parameter { .. } if by_name(&of.semantic) => wrong("a system value read by its number"),
            AtVertex { vertex, .. } if vertex > 2 || of.interpolation != Interpolation::Flat || !matches!(stage, Stage::Pixel { .. }) => {
                wrong("a value at a vertex that the pixel cannot see")
            }
            _ => Ok(()),
        }
    }

    /// An operation that only some stages have.
    pub(super) fn of_stage(&self, v: Value, d: &Def) -> Checked {
        let i = &self.p.interface;
        if d.op.lanes() == Some(Lanes::Quad) && matches!(self.p.stage, Stage::Pixel { .. }) && !self.p.helpers {
            return Err(broken("a read across the quad where no helper lane runs", v));
        }
        let (fits, list) = match d.op {
            Op::Output(_) => (matches!(self.p.stage, Stage::Vertex | Stage::Pixel { .. } | Stage::Geometry { .. }), &i.outputs),
            Op::Emit | Op::Cut => (matches!(self.p.stage, Stage::Geometry { .. }), &i.outputs),
            Op::VertexOutput(_) => (matches!(self.p.stage, Stage::Mesh { .. }), &i.outputs),
            Op::PrimitiveOutput(_) => (matches!(self.p.stage, Stage::Mesh { .. }), &i.primitives),
            Op::MeshCounts | Op::Triangle => (matches!(self.p.stage, Stage::Mesh { .. }), &i.outputs),
            Op::IsHelper => (matches!(self.p.stage, Stage::Pixel { .. }), &i.outputs),
            _ => return Ok(()),
        };
        if !fits {
            return Err(broken("an operation of another stage", v));
        }
        let (Op::Output(n) | Op::VertexOutput(n) | Op::PrimitiveOutput(n)) = d.op else { return Ok(()) };
        match list.get(usize::from(n)) {
            None => Err(broken("an output that is not declared", v)),
            Some(a) if a.ty != d.ty => Err(broken("an output written as another type", v)),
            Some(_) => Ok(()),
        }
    }
}

/// Whether an input of this semantic is read by its own name.
fn by_name(s: &Semantic) -> bool {
    use Input::*;
    [Position(0), FrontFace, SampleIndex, Coverage, VertexId, InstanceId, PrimitiveId, Layer, Viewport]
        .iter()
        .any(|i| i.semantic().as_ref() == Some(s))
}

/// A mesh program says how much it makes once, in the main body, before it
/// makes anything and before any way ends it: so every way comes by it.
pub(super) fn counts(p: &Clean) -> Checked {
    let is_counts = |line: &Stmt| matches!(line, Stmt::Do(v) if p.def(*v).op == Op::MeshCounts);
    let lines = p.body(p.main);
    let mut found = lines.iter().enumerate().filter(|(_, line)| is_counts(line)).map(|(n, _)| n);
    let Some(at) = found.next() else {
        return Err(broken("a mesh program that does not say its counts in its main body", None));
    };
    let makes = |line: &Stmt| match line {
        Stmt::Do(v) => matches!(p.def(*v).op, Op::VertexOutput(_) | Op::PrimitiveOutput(_) | Op::Triangle),
        Stmt::Return => true,
        _ => false,
    };
    if has(p, &lines[..at], &makes) {
        return Err(broken("a mesh program that makes something or ends before its counts", None));
    }
    if has(p, &lines[..at], &is_counts) || has(p, &lines[at + 1..], &is_counts) {
        return Err(broken("a mesh program that says its counts twice", None));
    }
    Ok(())
}

fn has(p: &Clean, lines: &[Stmt], what: &impl Fn(&Stmt) -> bool) -> bool {
    let inside = |b: Body| has(p, p.body(b), what);
    lines.iter().any(|line| match line {
        Stmt::If { then, other, .. } => inside(*then) || inside(*other),
        Stmt::Loop { body, .. } => inside(*body),
        line => what(line),
    })
}

#[cfg(test)]
#[path = "stage_tests.rs"]
mod tests;
