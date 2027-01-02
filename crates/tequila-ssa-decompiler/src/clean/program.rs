//! What surrounds the body: stage, resources, root signature.

use super::Scalar;

/// An index into [`super::Clean::resources`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ResourceId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Threads in a group.
    Compute { threads: [u32; 3] },
    Vertex,
    /// `early_depth`: the author asked for the depth test in front of the
    /// program (`[earlydepthstencil]`).
    Pixel { early_depth: bool },
    /// Threads in a group, and the most vertices and triangles it makes.
    Mesh { threads: [u32; 3], vertices: u32, primitives: u32 },
    /// What it is given at once, and the most vertices it gives.
    Geometry { takes: Corners, vertices: u32, gives: Strip },
}

/// The vertices a geometry program is given at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Corners {
    Point,
    Line,
    Triangle,
    /// A line between its two neighbours.
    LineAdjacency,
    /// A triangle, each corner followed by the neighbour behind it.
    TriangleAdjacency,
}

impl Corners {
    pub fn count(self) -> u8 {
        match self {
            Corners::Point => 1,
            Corners::Line => 2,
            Corners::Triangle => 3,
            Corners::LineAdjacency => 4,
            Corners::TriangleAdjacency => 6,
        }
    }
}

/// What the vertices of a geometry program are put together to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strip {
    Points,
    Lines,
    Triangles,
}

impl Stage {
    /// Threads in a group, where the stage has groups.
    pub fn threads(self) -> Option<[u32; 3]> {
        match self {
            Stage::Compute { threads } | Stage::Mesh { threads, .. } => Some(threads),
            Stage::Vertex | Stage::Pixel { .. } | Stage::Geometry { .. } => None,
        }
    }
}

/// How the program's arithmetic treats denormals; it always rounds to nearest
/// even. `None` where the container does not say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FloatMode {
    /// 32-bit denormals are kept (`true`) or read and made as 0.
    pub keep_denormals_32: Option<bool>,
    pub keep_denormals_16: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Class {
    Constants,
    Read,
    Write,
    Sampler,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shape {
    /// A constant buffer or a raw one: bytes.
    Bytes,
    /// Elements of `stride` bytes; 0: the program does not say, its heap slot
    /// does.
    Structured { stride: u32 },
    /// A typed buffer.
    Texels,
    Texture1D { array: bool },
    Texture2D { array: bool, samples: bool },
    Texture3D,
    /// Coordinates are the direction, then the cube of an array.
    Cube { array: bool },
    Sampler { compares: bool },
    /// A structure rays are traced through.
    Scene,
}

impl Shape {
    /// The axes texels follow each other on, the three of a cube's direction.
    pub fn axes(self) -> usize {
        match self {
            Shape::Bytes | Shape::Structured { .. } | Shape::Sampler { .. } | Shape::Scene => 0,
            Shape::Texels | Shape::Texture1D { .. } => 1,
            Shape::Texture2D { .. } => 2,
            Shape::Texture3D | Shape::Cube { .. } => 3,
        }
    }

    /// The numbers that name a texel: the axes, the slice, the sample.
    pub fn coordinates(self) -> usize {
        use Shape::*;
        let array = matches!(self, Texture1D { array: true } | Texture2D { array: true, .. } | Cube { array: true });
        let samples = matches!(self, Texture2D { samples: true, .. });
        self.axes() + usize::from(array) + usize::from(samples)
    }
}

/// What a texel's components are to the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Element {
    /// Not a texel.
    None,
    Float,
    /// Float, and the console code asks for values in 0..1 or -1..1.
    Normal,
    Unsigned,
    Signed,
    /// The two words of a texel are one whole number of 64 bits, the low one
    /// first. Only atomics want it so.
    Long,
}

/// Where the descriptor is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Bound {
    /// In the table of a root slot, `dword` words from its start. `count`
    /// descriptors follow each other, `None` where the program does not say.
    Table { slot: u8, dword: u32, count: Option<u32> },
    /// The root parameter is the buffer's address.
    Root { slot: u8 },
    /// In the directly indexed resource or sampler heap; the access has the
    /// index.
    Heap,
    /// A sampler the program holds itself.
    Fixed(Sampler),
    /// Words the program holds itself: a `static const` array.
    Held(Vec<u32>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Filter {
    Point,
    Linear,
    Anisotropic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Wrap {
    Wrap,
    Mirror,
    Clamp,
    MirrorOnce,
    Border,
}

/// How a sampler folds the texels it picks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fold {
    Average,
    Minimum,
    Maximum,
}

/// The test of a comparison sampler: reference against texel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Test {
    Never,
    Less,
    Equal,
    LessEqual,
    Greater,
    NotEqual,
    GreaterEqual,
    Always,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Border {
    TransparentBlack,
    OpaqueBlack,
    OpaqueWhite,
}

/// A decoded sampler. Lods are in 1/256.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Sampler {
    pub min: Filter,
    pub mag: Filter,
    pub mip: Filter,
    pub anisotropy: u8,
    pub wrap: [Wrap; 3],
    pub least_lod: u16,
    pub most_lod: u16,
    pub lod_bias: i16,
    pub fold: Fold,
    pub test: Test,
    pub border: Border,
    /// Of a point sampler: the place is rounded to 1/256 of a texel before the
    /// texel is taken. Else it is cut.
    pub rounds: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FieldShape {
    /// 1 to 4 components.
    Vector(u8),
    Matrix { rows: u8, columns: u8, row_major: bool },
}

/// A piece of a constant buffer or of a structure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Field {
    /// Bytes from the start of the buffer or of the element.
    pub at: u32,
    pub scalar: Scalar,
    pub shape: FieldShape,
    /// Elements of an array and the bytes from one to the next.
    pub array: Option<(u32, u32)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    pub class: Class,
    pub shape: Shape,
    pub element: Element,
    /// Components of a texel.
    pub channels: u8,
    pub bound: Bound,
    /// What its bytes hold, by place, as far as the program shows it. Empty for
    /// texels and samplers.
    pub layout: Vec<Field>,
    /// The register number the source gave it (its space is not kept).
    /// `None`: the container does not name it.
    pub register: Option<u32>,
    /// Pixels that lie over each other use it one after the other, in the order
    /// of their triangles.
    pub ordered: bool,
}

impl Resource {
    /// Whether it holds the engine's own data: constants, and a buffer that the
    /// program can only read. A texture comes from another pass as often as not.
    pub fn is_the_engines(&self) -> bool {
        let buffer = matches!(self.shape, Shape::Bytes | Shape::Structured { .. } | Shape::Texels);
        self.class == Class::Constants || self.class == Class::Read && buffer
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RootKind {
    Constants { words: u32 },
    /// A buffer's address.
    Address,
    Table,
    StaticSampler,
    ResourceHeap,
    SamplerHeap,
}

/// One root parameter as the container lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RootSlot {
    pub slot: u8,
    pub kind: RootKind,
    /// The first word of the console's user data that holds it, and how many.
    pub user_data: u8,
    pub words: u32,
    pub register: u32,
}
