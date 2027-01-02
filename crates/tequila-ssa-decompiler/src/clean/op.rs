//! The operations: one per meaning. Two that round or treat zero, NaN or
//! overflow differently are two operations.
//!
//! What is to know of an operation stands once, in its line of the table
//! ([`Op::info`]): the check, the rules, the printer and the writers read it
//! there.

use super::{AccessId, Join, Scalar};

/// `Float…` compares are false when an operand is NaN, except `FloatNe`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Compare {
    FloatLt,
    FloatLe,
    FloatEq,
    /// Unequal, or an operand is NaN: the `!=` of HLSL.
    FloatNe,
    /// Less or greater: false for a NaN.
    FloatLtGt,
    /// Neither operand is NaN.
    FloatOrdered,
    SignedLt,
    SignedLe,
    UnsignedLt,
    UnsignedLe,
    IntEq,
    IntNe,
}

/// What a program starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Input {
    /// Component 0 to 2.
    GroupId(u8),
    ThreadInGroup(u8),
    /// `GroupId * threads + ThreadInGroup`, component 0 to 2.
    DispatchThread(u8),
    /// The thread's number in its group.
    GroupIndex,
    /// A word of a root constant range: root slot, word.
    RootConstant { slot: u8, word: u8 },
    /// `SV_Position` component; 3 is w itself, not its reciprocal.
    Position(u8),
    FrontFace,
    SampleIndex,
    Coverage,
    VertexId,
    InstanceId,
    PrimitiveId,
    Layer,
    Viewport,
    /// Component `part` of a parameter of [`super::Interface::inputs`] that
    /// has no name above.
    Parameter { number: u8, part: u8 },
    /// The same at one vertex. Of a pixel: of a flat parameter; `vertex` is the
    /// one the barycentric of that component belongs to. Of a geometry program,
    /// which reads all its parameters so, system values too: by its number.
    AtVertex { number: u8, vertex: u8, part: u8 },
}

/// The lanes an operation looks at beside its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lanes {
    /// The four lanes of a 2x2 quad.
    Quad,
    /// The lanes of the wave that run this line.
    Wave,
}

/// What a wave operation does with the lanes it looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scan {
    FloatAdd,
    FloatMin,
    FloatMax,
    IntAdd,
    UnsignedMin,
    UnsignedMax,
    SignedMin,
    SignedMax,
    And,
    Or,
    Xor,
}

/// A ray query of the program, by number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Query(pub u32);

/// Whose hit a query is asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Which {
    /// The triangle the loop round [`Op::Proceed`] stands at.
    Candidate,
    /// The nearest one taken so far. All but [`Hit::Any`] and [`Hit::Limit`]
    /// have a meaning only where there is one.
    Committed,
}

/// What a query knows of a triangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hit {
    /// There is one.
    Any,
    /// The walk stopped at its limit of steps.
    Limit,
    /// How far along the ray.
    Time,
    /// Barycentric 0 or 1.
    Barycentric(u8),
    FrontFace,
    InstanceId,
    /// The instance's number in its structure.
    InstanceIndex,
    /// The instance's part of the hit group's index.
    Contribution,
    Geometry,
    Primitive,
    /// Row 0 to 2, column 0 to 3.
    ObjectToWorld { row: u8, column: u8 },
    WorldToObject { row: u8, column: u8 },
    /// Component 0 to 2 of corner 0 to 2, in the space of the object.
    Corner { corner: u8, axis: u8 },
}

impl Hit {
    pub fn scalar(self) -> Scalar {
        match self {
            Hit::Any | Hit::Limit | Hit::FrontFace => Scalar::Bool,
            Hit::InstanceId | Hit::InstanceIndex | Hit::Contribution | Hit::Geometry | Hit::Primitive => Scalar::U32,
            _ => Scalar::F32,
        }
    }
}

/// What an operand or a result may be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Any,
    Bool,
    /// Bits, signed or not: nothing hangs on the sign of the type.
    Word,
    Short,
    /// 16 bits of any kind.
    Any16,
    /// An integer of either size.
    Int,
    F32,
    F16,
    /// A float of either size.
    Float,
    /// An operand: the type of the result.
    Result,
    /// An operand: an integer as wide as the result.
    Wide,
    /// An operand: as the first one, in kind and size.
    First,
}

impl Kind {
    /// Whether `s` is one, beside the result and the first operand.
    pub fn takes(self, s: Scalar, result: Scalar, first: Scalar) -> bool {
        use Scalar::*;
        let alike = |a: Scalar, b: Scalar| a == b || a.is_int() && b.is_int() && a.bits() == b.bits();
        match self {
            Kind::Any => true,
            Kind::Bool => s == Bool,
            Kind::Word => matches!(s, U32 | I32),
            Kind::Short => matches!(s, U16 | I16),
            Kind::Any16 => s.bits() == 16,
            Kind::Int => s.is_int(),
            Kind::F32 => s == F32,
            Kind::F16 => s == F16,
            Kind::Float => matches!(s, F32 | F16),
            Kind::Result => s == result,
            Kind::Wide => s.is_int() && s.bits() == result.bits(),
            Kind::First => alike(s, first),
        }
    }
}

/// The line of an operation in the table.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Info {
    pub name: &'static str,
    /// The operands. An access lists none: it has its own.
    pub takes: &'static [Kind],
    pub gives: Kind,
    /// The first two operands may change places.
    pub swaps: bool,
    /// The other lanes it looks at.
    pub lanes: Option<Lanes>,
    /// The value depends on nothing but the operands.
    pub pure: bool,
    /// The line is there for what it does, and gives nothing.
    pub effect: bool,
}

macro_rules! operations {
    ($($(#[$doc:meta])* $name:ident $(($field:ty))? $({ $($part:ident: $of:ty),+ })? :
        [$($takes:ident),*] -> $gives:ident $(, $is:ident)*;)+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Op {
            $($(#[$doc])* $name $(($field))? $({ $($part: $of),+ })?,)+
        }

        impl Op {
            /// What the table says. The line of a compare or of a fold hangs on
            /// its kind too.
            pub fn info(self) -> Info {
                let mut info = match self {
                    $(Op::$name { .. } => Info {
                        name: stringify!($name),
                        takes: &[$(Kind::$takes),*],
                        gives: Kind::$gives,
                        ..operations!(@is $($is)*)
                    },)+
                };
                match self {
                    Op::Compare(how) if how.on_floats() => info.takes = &[Kind::Float, Kind::First],
                    Op::Reduce(how) | Op::ScanBelow(how) if how.on_floats() => info.gives = Kind::Float,
                    _ => {}
                }
                if let Op::Compare(how) = self {
                    info.swaps = how.swaps();
                }
                info
            }

            /// Every operation without a number in it.
            pub fn plain() -> impl Iterator<Item = Op> {
                [$(operations!(@plain $name $(($field))? $({ $($part)+ })?)),+].into_iter().flatten()
            }
        }

        super::text::choice!(Op { $($name $(($field))? $({ $($part: $of),+ })?),+ });
    };
    // The words after a line.
    (@is $($is:ident)*) => {{
        #[allow(unused_mut, reason = "a line without words")]
        let mut info = Info { name: "", takes: &[], gives: Kind::Any, swaps: false, lanes: None, pure: true, effect: false };
        $(operations!(@word info $is);)*
        info
    }};
    (@word $info:ident swaps) => { $info.swaps = true };
    (@word $info:ident wave) => { ($info.lanes, $info.pure) = (Some(Lanes::Wave), false) };
    (@word $info:ident quad) => { ($info.lanes, $info.pure) = (Some(Lanes::Quad), false) };
    (@word $info:ident here) => { $info.pure = false };
    (@word $info:ident effect) => { ($info.effect, $info.pure) = (true, false) };
    (@plain $name:ident) => { Some(Op::$name) };
    (@plain $name:ident $more:tt) => { None };
}

// operation: [operands] -> result, then what else is true of it: `swaps`, looks
// at the `wave` or the `quad`, or stands `here` (its line may not move, though
// it looks at no other lane), or is there for its `effect`.
operations! {
    // Sources.
    /// The bits of one component.
    Constant(u32): [] -> Any;
    Input(Input): [] -> Any;
    /// The present content of a join.
    Join(Join): [] -> Any, here;
    /// Nobody may depend on it.
    Undefined: [] -> Any;
    /// A memory access; its operands are in the access.
    Access(AccessId): [] -> Any, here;

    // Vectors.
    /// The components, in order: as many operands as the type is wide.
    Vector: [] -> Any;
    /// Component `n` of the operand.
    Part(u8): [Result] -> Any;

    // Bits.
    /// The same bits as another type.
    Bits: [Any] -> Any;
    /// `args[0] ? args[1] : args[2]`.
    Select: [Bool, Result, Result] -> Any;
    And: [Wide, Wide] -> Int, swaps;
    Or: [Wide, Wide] -> Int, swaps;
    Xor: [Wide, Wide] -> Int, swaps;
    Not: [Wide] -> Int;

    // Lane conditions.
    BoolAnd: [Bool, Bool] -> Bool, swaps;
    BoolOr: [Bool, Bool] -> Bool, swaps;
    BoolNot: [Bool] -> Bool;
    Compare(Compare): [Int, First] -> Bool;
    /// The float is of a class whose bit is set: signalling NaN, quiet NaN,
    /// -infinity, -normal, -denormal, -0, +0, +denormal, +normal, +infinity.
    IsClass(u16): [Float] -> Bool;

    // Integers, modulo 2^32, or 2^16 for the 16-bit types.
    IntAdd: [Wide, Wide] -> Int, swaps;
    IntSub: [Wide, Wide] -> Int;
    IntMul: [Wide, Wide] -> Int, swaps;
    /// The low 24 bits of each operand, multiplied; the low 32 bits.
    UnsignedMul24: [Word, Word] -> Word, swaps;
    SignedMul24: [Word, Word] -> Word, swaps;
    /// The high 32 bits of the 64-bit product.
    UnsignedMulHigh: [Word, Word] -> Word, swaps;
    SignedMulHigh: [Word, Word] -> Word, swaps;
    /// Whole division towards zero; nobody divides by zero.
    UnsignedDiv: [Word, Word] -> Word;
    UnsignedRem: [Word, Word] -> Word;
    SignedDiv: [Word, Word] -> Word;
    SignedRem: [Word, Word] -> Word;
    /// Shifts use the low 5 bits of the count, 4 for the 16-bit types.
    ShiftLeft: [Wide, Wide] -> Int;
    ShiftRight: [Wide, Wide] -> Int;
    ShiftRightSigned: [Wide, Wide] -> Int;
    UnsignedMin: [Wide, Wide] -> Int, swaps;
    UnsignedMax: [Wide, Wide] -> Int, swaps;
    SignedMin: [Wide, Wide] -> Int, swaps;
    SignedMax: [Wide, Wide] -> Int, swaps;
    SignedAbs: [Word] -> Word;
    /// `(value, first bit, count)`, the counts modulo 32.
    UnsignedField: [Word, Word, Word] -> Word;
    SignedField: [Word, Word, Word] -> Word;
    /// `(mask, a, b)`: `a` where the mask is 1, else `b`.
    SelectBits: [Word, Word, Word] -> Word;
    /// `((1 << args[0]) - 1) << args[1]`, the counts modulo 32.
    BitMask: [Word, Word] -> Word;
    ReverseBits: [Word] -> Word;
    CountBits: [Word] -> Word;
    /// The lowest set bit, all ones for 0.
    LowestBit: [Word] -> Word;
    /// How many zeros stand above the highest set bit, all ones for 0.
    LeadingZeros: [Word] -> Word;
    /// The sum passed 2^32.
    AddCarries: [Word, Word] -> Bool, swaps;
    /// `args[0] < args[1]` as unsigned: the difference borrows.
    SubBorrows: [Word, Word] -> Bool;

    // Floats, as the console computes them. A writer takes the plain form of its
    // language: the last bit, denormals and operands no author thought of are
    // not promised.
    FloatAdd: [Result, Result] -> Float, swaps;
    FloatMul: [Result, Result] -> Float, swaps;
    /// 0 times anything, infinity and NaN too, is +0.
    FloatMulZero: [Result, Result] -> Float, swaps;
    /// `args[0] * args[1] + args[2]`, rounded once.
    Fused: [Result, Result, Result] -> Float, swaps;
    /// The same where 0 times anything is +0.
    FusedZero: [Result, Result, Result] -> Float, swaps;
    /// The product is rounded, then the sum.
    MulAdd: [Result, Result, Result] -> Float, swaps;
    MulAddZero: [Result, Result, Result] -> Float, swaps;
    FloatNeg: [Result] -> Float;
    FloatAbs: [Result] -> Float;
    /// To 0..1; a NaN gives 0.
    Saturate: [Result] -> Float;
    /// A NaN operand gives the other one.
    FloatMin: [Result, Result] -> Float, swaps;
    FloatMax: [Result, Result] -> Float, swaps;
    /// The middle of three; with a NaN the minimum of the others.
    FloatMedian: [Result, Result, Result] -> Float, swaps;
    /// One ulp.
    Reciprocal: [Result] -> Float;
    /// The same, for the division of integers: raises nothing.
    ReciprocalInteger: [Result] -> Float;
    ReciprocalRoot: [Result] -> Float;
    Root: [Result] -> Float;
    Log2: [Result] -> Float;
    Exp2: [Result] -> Float;
    /// The operand is in turns, not radians.
    SinTurns: [Result] -> Float;
    CosTurns: [Result] -> Float;
    /// The operand is in radians.
    Sin: [Result] -> Float;
    Cos: [Result] -> Float;
    /// `x - floor(x)`, below 1.
    Fraction: [Result] -> Float;
    Floor: [Result] -> Float;
    Ceil: [Result] -> Float;
    Truncate: [Result] -> Float;
    /// Halves go to the even integer.
    RoundEven: [Result] -> Float;
    /// `args[0] * 2^args[1]`, the exponent a signed integer.
    ScaleByPower: [Result, Int] -> Float;
    /// `args[0]` times 2, 4 or a half, for the numbers 1, 2 and 3.
    ScaleExact(u8): [Result] -> Float;

    // Cubemaps, of a direction (x, y, z). Of equal sizes z wins over y, y over
    // x. Faces: +x, -x, +y, -y, +z, -z.
    CubeFace: [F32, F32, F32] -> F32;
    CubeS: [F32, F32, F32] -> F32;
    CubeT: [F32, F32, F32] -> F32;
    /// Twice the major axis, with its sign.
    CubeMajor: [F32, F32, F32] -> F32;

    // Conversions.
    UnsignedToFloat: [Int] -> Float;
    SignedToFloat: [Int] -> Float;
    /// Byte `n` of the operand as a float.
    ByteToFloat(u8): [Word] -> F32;
    /// Towards zero, clamped to the range; a NaN gives 0.
    FloatToUnsigned: [Float] -> Int;
    FloatToSigned: [Float] -> Int;
    /// The nearest integer below, then as `FloatToSigned`.
    FloorToSigned: [Float] -> Int;
    /// 32 to 16 bits of float, to nearest even.
    ToHalf: [F32] -> F16;
    /// 16 to 32 bits of float, exact.
    FromHalf: [F16] -> F32;
    /// A 16-bit half of a word: 0 low, 1 high.
    Half(u8): [Word] -> Any16;
    /// Two 16-bit values as one word, the low one first.
    PackHalves: [Short, Short] -> Word;
    /// Two floats as two normalised 16-bit integers in one word.
    PackUnorm16: [F32, F32] -> Word;
    PackSnorm16: [F32, F32] -> Word;

    // Between lanes.
    /// This lane's number in the wave.
    LaneIndex: [] -> Word, wave;
    /// The wave has lanes 0 to 63 for one group of 64 threads and so on: the
    /// lanes running here with a lower number for which `args[0]` holds.
    CountBelow: [Bool] -> Word, wave;
    /// The lanes running here for which `args[0]` holds, counted.
    CountLanes: [Bool] -> Word, wave;
    /// Word 0 or 1 of a mask with a bit for each lane, lane 0 lowest: set
    /// where the lane runs here and has `args[0]`.
    Ballot(u8): [Bool] -> Word, wave;
    /// Some lane running here has `args[0]`.
    AnyLane: [Bool] -> Bool, wave;
    /// The value of the first lane running here.
    FirstLane: [Result] -> Any, wave;
    /// This is the first lane running here.
    IsFirstLane: [] -> Bool, wave;
    /// Lane `args[0]` runs this line.
    LaneRuns: [Word] -> Bool, wave;
    /// The value of lane `args[1]`, 0 where that lane does not run this line,
    /// as in the two below.
    LaneAt: [Result, Word] -> Any, wave;
    /// The value of the lane `((lane & and) | or) ^ xor` in this lane's 32.
    LaneSwizzle { and: u8, or: u8, xor: u8 }: [Result] -> Any, wave;
    /// The value of each quad lane's partner: two bits per lane, lane 0 lowest.
    /// What a partner that is elsewhere had last; where it had none, the own.
    QuadSwizzle(u8): [Result] -> Any, quad;
    /// All the lanes running here, folded.
    Reduce(Scan): [Result] -> Any, wave;
    /// The lanes running here with a lower number, folded.
    ScanBelow(Scan): [Result] -> Any, wave;
    /// Screen-space differences, one per quad.
    CoarseDx: [Result] -> Float, quad;
    CoarseDy: [Result] -> Float, quad;
    FineDx: [Result] -> Float, quad;
    FineDy: [Result] -> Float, quad;

    // Effects without memory.
    /// The group's writes to group memory before this line are seen after it.
    /// `meets`: and every thread waits here for the whole group.
    GroupBarrier { meets: bool }: [] -> Any, effect;
    /// What this thread stored outside the group is there for the others.
    DeviceBarrier: [] -> Any, effect;

    // The interface of a graphics program. An output is written
    // whole, with the type of its parameter; written again, the last one counts.
    /// This pixel is a helper: outside the triangle, or killed before this line.
    IsHelper: [] -> Bool, here;
    /// Parameter `n` of [`super::Interface::outputs`].
    Output(u8): [Result] -> Any, effect;
    /// How many vertices and triangles the group of a mesh program makes, the
    /// same in all its threads. Once, before every other output.
    MeshCounts: [Word, Word] -> Any, effect;
    /// `(which vertex, value)`.
    VertexOutput(u8): [Word, Result] -> Any, effect;
    /// `(which triangle, value)`: parameter `n` of
    /// [`super::Interface::primitives`].
    PrimitiveOutput(u8): [Word, Result] -> Any, effect;
    /// `(which triangle, its three vertices)`.
    Triangle: [Word, Word, Word, Word] -> Any, effect;
    /// A geometry program gives a vertex: the outputs as they were written
    /// since the last one. Each is written again before the next.
    Emit: [] -> Any, effect;
    /// The next vertex starts a new strip.
    Cut: [] -> Any, effect;

    // Rays. A query starts with the access [`super::What::Trace`].
    /// Goes on to the next triangle the program has to decide on; false when
    /// there is none. Nearer opaque ones are taken on the way.
    Proceed(Query): [] -> Bool, effect;
    /// Takes the candidate as the nearest hit.
    Commit(Query): [] -> Any, effect;
    /// Ends the walk: the next `Proceed` is false.
    Abort(Query): [] -> Any, effect;
    Hit { query: Query, which: Which, hit: Hit }: [] -> Any, here;
}

impl Op {
    pub const IS_NAN: Op = Op::IsClass(0x003);
    pub const IS_INFINITE: Op = Op::IsClass(0x204);
    pub const IS_FINITE: Op = Op::IsClass(0x1F8);
    /// Finite, and neither 0 nor a denormal.
    pub const IS_NORMAL: Op = Op::IsClass(0x108);

    /// How many operands it takes, `None` where the type says it (`Vector`).
    pub fn arity(self) -> Option<usize> {
        (self != Op::Vector).then(|| self.info().takes.len())
    }

    /// The other lanes it looks at.
    pub fn lanes(self) -> Option<Lanes> {
        self.info().lanes
    }

    /// Whether the value depends on nothing but its operands, so the line may
    /// move, be joined with an equal one or go when nobody reads it.
    pub fn pure(self) -> bool {
        self.info().pure
    }
}

impl Compare {
    /// The operands are floats; else integers.
    pub fn on_floats(self) -> bool {
        use Compare::*;
        matches!(self, FloatLt | FloatLe | FloatEq | FloatNe | FloatLtGt | FloatOrdered)
    }

    pub fn swaps(self) -> bool {
        use Compare::*;
        matches!(self, FloatEq | FloatNe | FloatLtGt | FloatOrdered | IntEq | IntNe)
    }
}

impl Scan {
    pub fn on_floats(self) -> bool {
        matches!(self, Scan::FloatAdd | Scan::FloatMin | Scan::FloatMax)
    }
}
