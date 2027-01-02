//! The signatures: every value that goes into a stage and comes out of it, with
//! name, type, place and interpolation, also those the program never reads.

use super::super::Refused;
use super::super::container::{bad, bytes, part, u32_at};
use crate::clean::{At, Corners, Interface, Interpolation, Parameter, Place, Scalar, Semantic, Stage, Strip, Ty};

/// The most a signature lists.
const MOST: usize = 128;
/// Native 16-bit types, in the feature flags.
const HALVES: u32 = 0x4_0000;
/// Barycentrics, or a value at one vertex.
const CORNERS: u32 = 0x2_0000;

/// The interface, and which components of an output no line writes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Signature {
    pub interface: Interface,
    /// A mask of components for each output.
    pub unwritten: Vec<u8>,
    pub native_halves: bool,
    /// The stage of a geometry program, which says there what it takes and
    /// gives.
    pub geometry: Option<Stage>,
}

struct Element<'a> {
    name: &'a str,
    index: Vec<u32>,
    row: Option<u8>,
    column: u8,
    width: u8,
    kind: u8,
    scalar: u8,
    mode: u8,
}

pub fn signature(file: &[u8]) -> Result<Signature, Refused> {
    let facts = part(file, &[b"PSV0"])?.ok_or(bad("no pipeline facts in it"))?;
    let [inputs, outputs, primitives] = elements(facts)?;
    let mut s = Signature {
        native_halves: match part(file, &[b"SFI0"])? {
            Some(flags) => u32_at(flags, 0)? & HALVES != 0,
            None => false,
        },
        geometry: geometry(facts)?,
        ..Signature::default()
    };
    let masks = match part(file, &[b"OSG1"])? {
        Some(list) => masks(list)?,
        None => vec![],
    };
    for e in inputs {
        parameters(&e, &mut s.interface.inputs)?;
    }
    for e in outputs {
        let from = s.interface.outputs.len();
        parameters(&e, &mut s.interface.outputs)?;
        for p in &s.interface.outputs[from..] {
            let row = p.place.map(|at| u32::from(at.row));
            let own = masks.iter().find(|m| row.map_or(m.row == u32::MAX, |r| m.row == r) && m.is(p, e.kind));
            let first = p.place.map_or(0, |at| at.column);
            s.unwritten.push(own.map_or(0, |m| m.unwritten >> first & ((1 << p.ty.width) - 1)));
        }
    }
    for e in primitives {
        parameters(&e, &mut s.interface.primitives)?;
    }
    Ok(s)
}

/// Whether a pixel program asks which vertex a value comes from: by its
/// barycentrics or at one vertex.
pub fn asks_for_corners(file: &[u8]) -> Result<bool, Refused> {
    let flags = part(file, &[b"SFI0"])?.map_or(Ok(0), |flags| u32_at(flags, 0))?;
    Ok(flags & CORNERS != 0)
}

/// What the pipeline facts say of a geometry program: which vertices it is
/// given, what it gives and at most how many vertices.
fn geometry(facts: &[u8]) -> Result<Option<Stage>, Refused> {
    const GEOMETRY: u8 = 2;
    let info = bytes(facts, 4, u64::from(u32_at(facts, 0)?))?;
    if info.get(24) != Some(&GEOMETRY) {
        return Ok(None);
    }
    let [takes, gives, streams] = [0, 4, 8].map(|at| u32_at(info, at));
    let takes = match takes? {
        1 => Corners::Point,
        2 => Corners::Line,
        3 => Corners::Triangle,
        6 => Corners::LineAdjacency,
        7 => Corners::TriangleAdjacency,
        _ => return Err(bad("a primitive the reader does not know")),
    };
    let gives = match gives? {
        1 => Strip::Points,
        3 => Strip::Lines,
        5 => Strip::Triangles,
        _ => return Err(bad("a strip the reader does not know")),
    };
    if streams? != 1 {
        return Err(Refused::not_yet(0, "a geometry program that gives to several streams"));
    }
    let vertices = info.get(26..28).ok_or(bad("pipeline facts of an old form"))?;
    Ok(Some(Stage::Geometry { takes, vertices: u16::from_le_bytes([vertices[0], vertices[1]]).into(), gives }))
}

/// The three lists of the pipeline facts.
fn elements(facts: &[u8]) -> Result<[Vec<Element<'_>>; 3], Refused> {
    let info = u32_at(facts, 0)? as usize;
    if info < 36 {
        return Err(bad("pipeline facts of an old form"));
    }
    let head = bytes(facts, 4, info as u64)?;
    let counts = [head[28], head[29], head[30]].map(usize::from);
    let mut at = 4 + info;
    let mut next = |size: usize| {
        at += size;
        at - size
    };
    let resources = u32_at(facts, next(4))? as usize;
    if resources > 1 << 16 {
        return Err(bad("implausible resource count"));
    }
    if resources > 0 {
        let size = u32_at(facts, next(4))? as usize;
        next(size.checked_mul(resources).filter(|s| *s < 1 << 24).ok_or(bad("implausible resource size"))?);
    }
    let size = u32_at(facts, next(4))? as usize;
    let names = bytes(facts, next(size) as u64, size as u64)?;
    let count = u32_at(facts, next(4))? as usize;
    let numbers = bytes(facts, next(4 * count.min(1 << 16)) as u64, 4 * count as u64)?;
    if counts.iter().sum::<usize>() == 0 {
        return Ok(Default::default());
    }
    if counts.iter().any(|&n| n > MOST) {
        return Err(bad("implausible signature"));
    }
    let size = u32_at(facts, next(4))? as usize;
    if !(15..=64).contains(&size) {
        return Err(bad("implausible signature element"));
    }
    let mut out = [vec![], vec![], vec![]];
    for (list, n) in out.iter_mut().zip(counts) {
        for _ in 0..n {
            let e = bytes(facts, next(size) as u64, size as u64)?;
            let first = u32_at(e, 4)? as usize;
            let index = (0..usize::from(e[8])).map(|k| u32_at(numbers, 4 * (first + k))).collect::<Result<_, _>>()?;
            list.push(Element {
                name: text(names, u32_at(e, 0)? as usize)?,
                index,
                row: (e[10] >> 6 & 1 == 1).then_some(e[9]),
                column: e[10] >> 4 & 3,
                width: e[10] & 15,
                kind: e[11],
                scalar: e[12],
                mode: e[13],
            });
        }
    }
    Ok(out)
}

fn text(all: &[u8], at: usize) -> Result<&str, Refused> {
    let rest = all.get(at..).ok_or(bad("a name outside its table"))?;
    let end = rest.iter().position(|&b| b == 0).ok_or(bad("a name without an end"))?;
    std::str::from_utf8(&rest[..end]).map_err(|_| bad("a name that is no text"))
}

fn parameters(e: &Element, out: &mut Vec<Parameter>) -> Result<(), Refused> {
    let semantic = match e.kind {
        0 => Semantic::Named(e.name.into()),
        1 => Semantic::VertexId,
        2 => Semantic::InstanceId,
        3 => Semantic::Position,
        4 => Semantic::Layer,
        5 => Semantic::Viewport,
        6 => Semantic::ClipDistance,
        7 => Semantic::CullDistance,
        10 => Semantic::PrimitiveId,
        12 => Semantic::SampleIndex,
        13 => Semantic::FrontFace,
        14 => Semantic::Coverage,
        16 => Semantic::Target,
        17 => Semantic::Depth,
        18 => Semantic::DepthLessEqual,
        19 => Semantic::DepthGreaterEqual,
        20 => Semantic::StencilReference,
        28 => Semantic::Barycentrics,
        30 => Semantic::CullPrimitive,
        _ => return Err(bad("a system value the reader does not know")),
    };
    let scalar = match (&semantic, e.scalar) {
        (Semantic::FrontFace | Semantic::CullPrimitive, _) => Scalar::Bool,
        (_, 1) => Scalar::U32,
        (_, 2) => Scalar::I32,
        (_, 3) => Scalar::F32,
        (_, 4) => Scalar::U16,
        (_, 5) => Scalar::I16,
        (_, 6) => Scalar::F16,
        _ => return Err(bad("a signature type the reader does not know")),
    };
    let smooth = |perspective, at| Interpolation::Smooth { perspective, at };
    let interpolation = match e.mode {
        0 => Interpolation::None,
        1 => Interpolation::Flat,
        2 => smooth(true, At::Center),
        3 => smooth(true, At::Centroid),
        4 => smooth(false, At::Center),
        5 => smooth(false, At::Centroid),
        6 => smooth(true, At::Sample),
        7 => smooth(false, At::Sample),
        _ => return Err(bad("an interpolation the reader does not know")),
    };
    for (k, &index) in e.index.iter().enumerate() {
        let place = e.row.filter(|_| semantic.has_place()).map(|row| Place { row: row + k as u8, column: e.column });
        out.push(Parameter { semantic: semantic.clone(), index, ty: Ty::of(scalar, e.width), interpolation, place });
    }
    Ok(())
}

/// A row of the output signature: what the program never writes of it.
struct Mask<'a> {
    name: &'a str,
    index: u32,
    row: u32,
    unwritten: u8,
}

impl Mask<'_> {
    fn is(&self, p: &Parameter, kind: u8) -> bool {
        self.index == p.index
            && match p.semantic {
                _ if kind == 0 => p.semantic == Semantic::Named(self.name.into()),
                // These two stand side by side in one row.
                Semantic::ClipDistance => self.name == "SV_ClipDistance",
                Semantic::CullDistance => self.name == "SV_CullDistance",
                _ => self.name.starts_with("SV_"),
            }
    }
}

fn masks(list: &[u8]) -> Result<Vec<Mask<'_>>, Refused> {
    let count = u32_at(list, 0)? as usize;
    let at = u32_at(list, 4)? as usize;
    if count > MOST {
        return Err(bad("implausible signature"));
    }
    let one = |k: usize| {
        let e = bytes(list, (at + 32 * k) as u64, 32)?;
        Ok(Mask {
            name: text(list, u32_at(e, 4)? as usize)?,
            index: u32_at(e, 8)?,
            row: u32_at(e, 20)?,
            unwritten: e[25],
        })
    };
    (0..count).map(one).collect()
}
