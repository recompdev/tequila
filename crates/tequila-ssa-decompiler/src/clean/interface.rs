//! What goes into a graphics program and comes out of it, as its
//! author declares it. How each is read and written is in [`super::Op`].

use super::{Input, Ty};

/// What a parameter is for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Semantic {
    /// A name of the author's own, without its number.
    Named(String),
    Position,
    ClipDistance,
    CullDistance,
    /// The slice of the target array.
    Layer,
    Viewport,
    VertexId,
    InstanceId,
    PrimitiveId,
    FrontFace,
    SampleIndex,
    Coverage,
    Barycentrics,
    /// A colour. The number is that of the target.
    Target,
    Depth,
    /// A depth that is never less than the triangle's own.
    DepthGreaterEqual,
    DepthLessEqual,
    StencilReference,
    /// The primitive of a mesh is not drawn.
    CullPrimitive,
}

/// Where in the pixel an input is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum At {
    Center,
    Centroid,
    Sample,
}

/// What the rasteriser does with a value between the vertices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Interpolation {
    /// It never comes to the rasteriser: a vertex input, a target, a value of
    /// a primitive.
    None,
    /// The first vertex gives it (`nointerpolation`).
    Flat,
    Smooth { perspective: bool, at: At },
}

/// The place of a parameter in its signature. Two stages are linked by it, and
/// each is written alone: so it is kept as the container has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Place {
    pub row: u8,
    /// The first component, 0 to 3.
    pub column: u8,
}

/// One value of the interface. An array or a matrix is one for each row.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Parameter {
    pub semantic: Semantic,
    /// The number behind the name: 3 in `TEXCOORD3`.
    pub index: u32,
    pub ty: Ty,
    pub interpolation: Interpolation,
    /// `None` for what has no place there: a depth, a coverage, a sample's
    /// number, barycentrics, the primitive's number in a geometry program.
    pub place: Option<Place>,
}

/// The parameters of a program that is no compute program.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Interface {
    pub inputs: Vec<Parameter>,
    /// Of a mesh: the values of a vertex.
    pub outputs: Vec<Parameter>,
    /// The values of a primitive of a mesh.
    pub primitives: Vec<Parameter>,
}

impl Semantic {
    /// Whether it has a place in the signature; the others are read and
    /// written by what they are.
    pub fn has_place(&self) -> bool {
        use Semantic::*;
        !matches!(
            self,
            SampleIndex
                | Coverage
                | Barycentrics
                | Depth
                | DepthGreaterEqual
                | DepthLessEqual
                | StencilReference
                | CullPrimitive
        )
    }

    pub fn is_depth(&self) -> bool {
        matches!(self, Semantic::Depth | Semantic::DepthGreaterEqual | Semantic::DepthLessEqual)
    }
}

impl Input {
    /// What the system makes one of is read by its own name. Its declaration
    /// has this semantic.
    pub fn semantic(self) -> Option<Semantic> {
        Some(match self {
            Input::Position(_) => Semantic::Position,
            Input::FrontFace => Semantic::FrontFace,
            Input::SampleIndex => Semantic::SampleIndex,
            Input::Coverage => Semantic::Coverage,
            Input::VertexId => Semantic::VertexId,
            Input::InstanceId => Semantic::InstanceId,
            Input::PrimitiveId => Semantic::PrimitiveId,
            Input::Layer => Semantic::Layer,
            Input::Viewport => Semantic::Viewport,
            _ => return None,
        })
    }
}

impl Interface {
    /// The parameter an input is a part of: its number, the part and, of a
    /// value at one vertex, which. `None` for one that is no parameter, or not
    /// declared.
    pub fn input(&self, input: Input) -> Option<(u8, u8)> {
        match input {
            Input::Parameter { number, part } | Input::AtVertex { number, part, .. } => {
                (usize::from(number) < self.inputs.len()).then_some((number, part))
            }
            _ => {
                let semantic = input.semantic()?;
                let number = self.inputs.iter().position(|p| p.semantic == semantic)?;
                Some((number as u8, if let Input::Position(part) = input { part } else { 0 }))
            }
        }
    }
}
