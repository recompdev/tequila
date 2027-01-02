//! The parameters of a program as the elements of DXIL's signatures.

use crate::clean::{At, Clean, Interpolation, Parameter, Scalar, Semantic, Stage};
use crate::write::dxil::format::Element;
use crate::write::dxil::{Refused, no_rule};

/// The three signatures, by the order of the parameters.
#[derive(Debug, Clone, Default)]
pub(super) struct Signatures {
    pub inputs: Vec<Element>,
    pub outputs: Vec<Element>,
    pub primitives: Vec<Element>,
}

/// D3D12's most for all that a mesh group makes.
const MESH_BYTES: u64 = 32 * 1024;

impl Signatures {
    pub fn of(p: &Clean) -> Result<Self, Refused> {
        let i = &p.interface;
        let outputs = i.outputs.iter().map(|a| element(a, false)).collect();
        // A triangle has one value; what the author said beside it is nothing.
        let one = |a| Element { interpolation: interpolation(Interpolation::Flat), ..element(a, false) };
        let primitives = i.primitives.iter().map(one).collect();
        let inputs = listed(p).map(|a| element(a, comes_wide(a, p.stage))).collect();
        let s = Signatures { inputs, outputs, primitives };
        if let Stage::Mesh { vertices, primitives, .. } = p.stage {
            if vertices > 256 || primitives > 256 {
                return no_rule("a mesh of more than 256 vertices or triangles", u32::MAX);
            }
            if mesh_bytes(&s.outputs, vertices) + mesh_bytes(&s.primitives, primitives) > MESH_BYTES {
                return no_rule("a mesh whose outputs take more than 32 KiB", u32::MAX);
            }
        }
        Ok(s)
    }
}

/// Whether an input that is a half comes as a `float`, and is rounded here: the
/// stage in front gives it so ([`crate::write::pc_forms`], `between`).
pub(in crate::write) fn comes_wide(a: &Parameter, stage: Stage) -> bool {
    a.ty.scalar == Scalar::F16 && matches!(a.semantic, Semantic::Named(_)) && stage != Stage::Vertex
}

/// The coverage a pixel is given has an operation of its own and no element.
fn listed(p: &Clean) -> impl Iterator<Item = &Parameter> {
    p.interface.inputs.iter().filter(|a| a.semantic != Semantic::Coverage)
}

/// The element of input parameter `number`, which has one.
pub(super) fn number(p: &Clean, number: u8) -> u8 {
    let without = p.interface.inputs[..usize::from(number)].iter().filter(|a| a.semantic == Semantic::Coverage);
    number - without.count() as u8
}

/// A component is a word, and `most` counts in steps of 32.
fn mesh_bytes(list: &[Element], most: u32) -> u64 {
    let components: u64 = list.iter().map(|e| u64::from(e.width)).sum();
    4 * components * u64::from(most).next_multiple_of(32)
}

fn element(a: &Parameter, wide: bool) -> Element {
    let (name, kind, system) = names(&a.semantic);
    let (component, part_component) = match a.ty.scalar {
        Scalar::Bool if a.semantic == Semantic::CullPrimitive => (1, 1),
        Scalar::U32 | Scalar::Bool => (5, 1),
        Scalar::I32 => (4, 2),
        Scalar::F16 if wide => (9, 3),
        Scalar::F32 => (9, 3),
        Scalar::U16 => (3, 4),
        Scalar::I16 => (2, 5),
        Scalar::F16 => (8, 6),
    };
    Element {
        name: name.into(),
        index: a.index,
        kind,
        system,
        component,
        part_component,
        interpolation: interpolation(a.interpolation),
        place: a.place.map(|p| (p.row, p.column)),
        width: a.ty.width,
        used: 0,
    }
}

fn interpolation(how: Interpolation) -> u8 {
    match how {
        Interpolation::None => 0,
        Interpolation::Flat => 1,
        Interpolation::Smooth { perspective: true, at: At::Center } => 2,
        Interpolation::Smooth { perspective: true, at: At::Centroid } => 3,
        Interpolation::Smooth { perspective: false, at: At::Center } => 4,
        Interpolation::Smooth { perspective: false, at: At::Centroid } => 5,
        Interpolation::Smooth { perspective: true, at: At::Sample } => 6,
        Interpolation::Smooth { perspective: false, at: At::Sample } => 7,
    }
}

/// The name, the kind in DXIL, and the system value's number in a signature
/// part.
fn names(s: &Semantic) -> (&str, u8, u32) {
    match s {
        Semantic::Named(name) => (name, 0, 0),
        Semantic::VertexId => ("SV_VertexID", 1, 6),
        Semantic::InstanceId => ("SV_InstanceID", 2, 8),
        Semantic::Position => ("SV_Position", 3, 1),
        Semantic::Layer => ("SV_RenderTargetArrayIndex", 4, 4),
        Semantic::Viewport => ("SV_ViewportArrayIndex", 5, 5),
        Semantic::ClipDistance => ("SV_ClipDistance", 6, 2),
        Semantic::CullDistance => ("SV_CullDistance", 7, 3),
        Semantic::PrimitiveId => ("SV_PrimitiveID", 10, 7),
        Semantic::SampleIndex => ("SV_SampleIndex", 12, 10),
        Semantic::FrontFace => ("SV_IsFrontFace", 13, 9),
        Semantic::Coverage => ("SV_Coverage", 14, 66),
        Semantic::Target => ("SV_Target", 16, 64),
        Semantic::Depth => ("SV_Depth", 17, 65),
        Semantic::DepthLessEqual => ("SV_DepthLessEqual", 18, 68),
        Semantic::DepthGreaterEqual => ("SV_DepthGreaterEqual", 19, 67),
        Semantic::StencilReference => ("SV_StencilRef", 20, 69),
        Semantic::Barycentrics => ("SV_Barycentrics", 28, 23),
        Semantic::CullPrimitive => ("SV_CullPrimitive", 30, 25),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clean::{Place, Ty};

    fn wide(count: u8) -> Vec<Element> {
        let one = |row| {
            element(&Parameter {
                semantic: Semantic::Named("TEXCOORD".into()),
                index: row,
                ty: Ty::of(Scalar::F32, 4),
                interpolation: Interpolation::Flat,
                place: Some(Place { row: row as u8, column: 0 }),
            }, false)
        };
        (0..count.into()).map(one).collect()
    }

    /// Sixteen rows of 128 vertices are the most; counts go in steps of 32.
    #[test]
    fn the_outputs_of_a_mesh_are_counted_in_steps() {
        assert_eq!(mesh_bytes(&wide(16), 128), MESH_BYTES);
        assert_eq!(mesh_bytes(&wide(16), 97), MESH_BYTES);
        assert_eq!(mesh_bytes(&wide(16), 96), MESH_BYTES / 4 * 3);
    }
}
