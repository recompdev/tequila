//! The texts of all that a line and the head of a program are made of.

use super::{Read, Reader, Text, Writer, choice, record};
use crate::clean::*;
use std::fmt::Write as _;

/// The first 32 bits that say an infinity or a NaN.
const NO_NUMBER: u32 = 0x7F80_0000;

macro_rules! numbers {
    ($($of:ty),+) => { $(
        impl Text for $of {
            fn print(&self, w: &mut Writer) {
                w.number(self);
            }

            fn parse(r: &mut Reader) -> Read<Self> {
                let word = r.word();
                word.parse().or_else(|_| r.fault(format!("{word:?} where a number is expected")))
            }
        }
    )+ };
}

numbers!(u8, u16, u32, i16);

impl Text for bool {
    fn print(&self, w: &mut Writer) {
        w.number(self);
    }

    fn parse(r: &mut Reader) -> Read<Self> {
        match r.word() {
            "true" => Ok(true),
            "false" => Ok(false),
            other => r.fault(format!("{other:?} where true or false is expected")),
        }
    }

    fn left_out() -> Option<Self> {
        Some(false)
    }
}

/// A name, as a language with such names would have it.
impl Text for String {
    fn print(&self, w: &mut Writer) {
        w.put(self);
    }

    fn parse(r: &mut Reader) -> Read<Self> {
        let word = r.word();
        if word.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
            Ok(word.into())
        } else {
            r.fault(format!("{word:?} where a name is expected"))
        }
    }
}

impl<T: Text> Text for Option<T> {
    fn print(&self, w: &mut Writer) {
        match self {
            Some(x) => x.print(w),
            None => w.put("none"),
        }
    }

    fn parse(r: &mut Reader) -> Read<Self> {
        if r.takes("none") { Ok(None) } else { T::parse(r).map(Some) }
    }

    fn left_out() -> Option<Self> {
        Some(None)
    }
}

fn list<T: Text>(list: &[T], w: &mut Writer) {
    w.put("[");
    for (n, x) in list.iter().enumerate() {
        w.put(if n == 0 { "" } else { ", " });
        x.print(w);
    }
    w.put("]");
}

impl<T: Text> Text for Vec<T> {
    fn print(&self, w: &mut Writer) {
        list(self, w);
    }

    fn parse(r: &mut Reader) -> Read<Self> {
        let mut list = Vec::new();
        r.expect("[")?;
        while !r.takes("]") {
            list.push(T::parse(r)?);
            if !r.takes(",") {
                r.expect("]")?;
                break;
            }
        }
        Ok(list)
    }

    fn left_out() -> Option<Self> {
        Some(Vec::new())
    }
}

/// As long as it is; where every element may be left out, the last ones may.
impl<T: Text, const N: usize> Text for [T; N] {
    fn print(&self, w: &mut Writer) {
        let nothing = T::left_out();
        let said = self.iter().rposition(|x| nothing.as_ref() != Some(x)).map_or(0, |n| n + 1);
        list(&self[..said], w);
    }

    fn parse(r: &mut Reader) -> Read<Self> {
        let mut list = Vec::<T>::parse(r)?;
        while let (true, Some(nothing)) = (list.len() < N, T::left_out()) {
            list.push(nothing);
        }
        let count = list.len();
        list.try_into().or_else(|_| r.fault(format!("{count} elements where {N} are expected")))
    }
}

impl Text for (u32, u32) {
    fn print(&self, w: &mut Writer) {
        list(&[self.0, self.1], w);
    }

    fn parse(r: &mut Reader) -> Read<Self> {
        <[u32; 2]>::parse(r).map(|[a, b]| (a, b))
    }
}

macro_rules! names {
    ($($of:ident $sign:literal),+) => { $(
        impl Text for $of {
            fn print(&self, w: &mut Writer) {
                w.put($sign);
                w.number(self.0);
            }

            fn parse(r: &mut Reader) -> Read<Self> {
                r.numbered($sign).map($of)
            }
        }
    )+ };
}

names!(ResourceId "r", Join "j", Loop "L", Query "q");

impl Text for Scalar {
    fn print(&self, w: &mut Writer) {
        w.put(match self {
            Scalar::Bool => "bool",
            Scalar::U32 => "u32",
            Scalar::I32 => "i32",
            Scalar::F32 => "f32",
            Scalar::U16 => "u16",
            Scalar::I16 => "i16",
            Scalar::F16 => "f16",
        });
    }

    fn parse(r: &mut Reader) -> Read<Self> {
        let word = r.word();
        scalar(word).map_or_else(|| r.fault(format!("no type {word:?}")), Ok)
    }
}

fn scalar(word: &str) -> Option<Scalar> {
    Some(match word {
        "bool" => Scalar::Bool,
        "u32" => Scalar::U32,
        "i32" => Scalar::I32,
        "f32" => Scalar::F32,
        "u16" => Scalar::U16,
        "i16" => Scalar::I16,
        "f16" => Scalar::F16,
        _ => return None,
    })
}

/// `f32`, `f32x4`.
impl Text for Ty {
    fn print(&self, w: &mut Writer) {
        self.scalar.print(w);
        if self.width != 1 {
            w.put("x");
            w.number(self.width);
        }
    }

    fn parse(r: &mut Reader) -> Read<Self> {
        let word = r.word();
        let (kind, width) = word.split_once('x').map_or((word, Some(1)), |(kind, n)| (kind, n.parse().ok()));
        match (scalar(kind), width) {
            (Some(scalar), Some(width)) => Ok(Ty { scalar, width }),
            _ => r.fault(format!("no type {word:?}")),
        }
    }
}

/// The definition of a constant that stands where it is read.
pub(super) fn constant(scalar: Scalar, bits: u32) -> Def {
    let (op, ty) = (Op::Constant(bits), Ty::one(scalar));
    Def { op, ty, args: [Value::NONE; 4], uniform: true, precise: false, place: u32::MAX }
}

/// `%5`, or a constant: `true`, `5u`, `-1i`, `1.5f`, `7us`, `-7is`, and as bits
/// `0x3C00_h` and every float that is no number.
impl Text for Value {
    fn print(&self, w: &mut Writer) {
        let known = w.p.values.get(self.0 as usize).copied();
        if let Some(Def { op: Op::Constant(bits), ty: Ty { scalar, .. }, .. }) = known
            && known == Some(constant(scalar, bits))
        {
            let written = match scalar {
                Scalar::Bool if bits < 2 => write!(w.out, "{}", bits != 0),
                Scalar::Bool => write!(w.out, "{bits:#X}_b"),
                Scalar::U32 => write!(w.out, "{bits}u"),
                Scalar::I32 => write!(w.out, "{}i", bits as i32),
                Scalar::F32 if bits & NO_NUMBER == NO_NUMBER => write!(w.out, "{bits:#X}_f"),
                Scalar::F32 => write!(w.out, "{:?}f", f32::from_bits(bits)),
                Scalar::U16 => write!(w.out, "{bits}us"),
                Scalar::I16 if bits >> 16 == 0 => write!(w.out, "{}is", bits as u16 as i16),
                Scalar::I16 => write!(w.out, "{bits:#X}_is"),
                Scalar::F16 => write!(w.out, "{bits:#X}_h"),
            };
            return written.expect("a string takes all");
        }
        let next = w.numbers.len() as u32;
        let n = *w.numbers.entry(*self).or_insert(next);
        w.put("%");
        w.number(n);
    }

    fn parse(r: &mut Reader) -> Read<Self> {
        if r.peek().starts_with('%') {
            let n = r.numbered("%")?;
            if let Some(&(v, _)) = r.values.get(&n) {
                return Ok(v);
            }
            // Its line may come later in a program that breaks the rules.
            let v = r.p.add(Def { op: Op::Undefined, ..constant(Scalar::U32, 0) });
            r.values.insert(n, (v, false));
            return Ok(v);
        }
        let word = r.word();
        let Some(known) = literal(word) else { return r.fault(format!("{word:?} is no value")) };
        let p = &mut r.p;
        Ok(*r.constants.entry(known).or_insert_with(|| p.add(constant(known.0, known.1))))
    }
}

fn literal(word: &str) -> Option<(Scalar, u32)> {
    if let Some(hex) = word.strip_prefix("0x") {
        let (digits, kind) = hex.split_once('_')?;
        let scalar = match kind {
            "b" => Scalar::Bool,
            "f" => Scalar::F32,
            "h" => Scalar::F16,
            "is" => Scalar::I16,
            _ => return None,
        };
        return Some((scalar, u32::from_str_radix(digits, 16).ok()?));
    }
    let end = word.trim_end_matches(|c: char| c.is_ascii_alphabetic()).len();
    let (number, kind) = word.split_at(end);
    Some(match (number, kind) {
        ("", "true") => (Scalar::Bool, 1),
        ("", "false") => (Scalar::Bool, 0),
        (n, "u") => (Scalar::U32, n.parse().ok()?),
        (n, "i") => (Scalar::I32, n.parse::<i32>().ok()? as u32),
        (n, "f") => (Scalar::F32, n.parse::<f32>().ok()?.to_bits()),
        (n, "us") => (Scalar::U16, n.parse().ok()?),
        (n, "is") => (Scalar::I16, n.parse::<i16>().ok()? as u16 as u32),
        _ => return None,
    })
}

/// `at %3 + 16`, `at %3`, `16`: the number alone is no value.
impl Text for Offset {
    fn print(&self, w: &mut Writer) {
        if let Some(value) = self.value {
            w.put("at ");
            value.print(w);
            if self.fixed == 0 {
                return;
            }
            w.put(" + ");
        }
        w.number(self.fixed);
    }

    fn parse(r: &mut Reader) -> Read<Self> {
        if !r.takes("at") {
            return Ok(Offset { value: None, fixed: u32::parse(r)? });
        }
        let value = Some(Value::parse(r)?);
        let fixed = if r.takes("+") { u32::parse(r)? } else { 0 };
        Ok(Offset { value, fixed })
    }

    fn left_out() -> Option<Self> {
        Some(Offset::default())
    }
}

/// An access stands in the line that does it.
impl Text for AccessId {
    fn print(&self, w: &mut Writer) {
        match w.p.accesses.get(self.0 as usize) {
            Some(access) => access.print(w),
            None => w.put("none"),
        }
    }

    fn parse(r: &mut Reader) -> Read<Self> {
        let access = Access::parse(r)?;
        r.p.accesses.push(access);
        Ok(AccessId(r.p.accesses.len() as u32 - 1))
    }
}

record!(Access { on, at, what, field, coherent });
record!(Binding { resource, index, per_lane });
record!(Sampling { sampler, level, against, offset, least });
record!(Trace { query, flags, more, mask, ray, limit });
record!(FloatMode { keep_denormals_32, keep_denormals_16 });
record!(Sampler { min, mag, mip, anisotropy, wrap, least_lod, most_lod, lod_bias, fold, test, border, rounds });
record!(Field { at, scalar, shape, array });
record!(Resource { class, shape, element, channels, bound, layout, register, ordered });
record!(RootSlot { slot, kind, user_data, words, register });

choice!(Address { Bytes(Offset), Element { index, byte }, Texel([Option<Value>; 4]), Whole });
choice!(Atomic { Add, Sub, And, Or, Xor, UnsignedMin, UnsignedMax, SignedMin, SignedMax, Swap, CompareSwap });
choice!(Level { Implicit, Bias(Value), Exact(Value), Zero, Slopes([Option<Value>; 6]) });
choice!(What {
    Load { mask, level },
    Store { mask, data },
    Atomic { op, data, against },
    Sample { mask, how },
    Gather { channel, how },
    Lod { how },
    Size { level, mask },
    Trace(Trace),
});
choice!(Stage {
    Compute { threads },
    Vertex,
    Pixel { early_depth },
    Mesh { threads, vertices, primitives },
    Geometry { takes, vertices, gives },
});
choice!(Corners { Point, Line, Triangle, LineAdjacency, TriangleAdjacency });
choice!(Strip { Points, Lines, Triangles });
record!(Parameter { semantic, index, ty, interpolation, place });
record!(Place { row, column });
choice!(At { Center, Centroid, Sample });
choice!(Interpolation { None, Flat, Smooth { perspective, at } });
choice!(Semantic {
    Named(String),
    Position,
    ClipDistance,
    CullDistance,
    Layer,
    Viewport,
    VertexId,
    InstanceId,
    PrimitiveId,
    FrontFace,
    SampleIndex,
    Coverage,
    Barycentrics,
    Target,
    Depth,
    DepthGreaterEqual,
    DepthLessEqual,
    StencilReference,
    CullPrimitive,
});
choice!(Class { Constants, Read, Write, Sampler });
choice!(Shape {
    Bytes,
    Structured { stride },
    Texels,
    Texture1D { array },
    Texture2D { array, samples },
    Texture3D,
    Cube { array },
    Sampler { compares },
    Scene,
});
choice!(Element { None, Float, Normal, Unsigned, Signed, Long });
choice!(Bound { Table { slot, dword, count }, Root { slot }, Heap, Fixed(Sampler), Held(Vec<u32>) });
choice!(Filter { Point, Linear, Anisotropic });
choice!(Wrap { Wrap, Mirror, Clamp, MirrorOnce, Border });
choice!(Fold { Average, Minimum, Maximum });
choice!(Test { Never, Less, Equal, LessEqual, Greater, NotEqual, GreaterEqual, Always });
choice!(Border { TransparentBlack, OpaqueBlack, OpaqueWhite });
choice!(FieldShape { Vector(u8), Matrix { rows, columns, row_major } });
choice!(RootKind { Constants { words }, Address, Table, StaticSampler, ResourceHeap, SamplerHeap });
choice!(Compare {
    FloatLt,
    FloatLe,
    FloatEq,
    FloatNe,
    FloatLtGt,
    FloatOrdered,
    SignedLt,
    SignedLe,
    UnsignedLt,
    UnsignedLe,
    IntEq,
    IntNe,
});
choice!(Which { Candidate, Committed });
choice!(Hit {
    Any,
    Limit,
    Time,
    Barycentric(u8),
    FrontFace,
    InstanceId,
    InstanceIndex,
    Contribution,
    Geometry,
    Primitive,
    ObjectToWorld { row, column },
    WorldToObject { row, column },
    Corner { corner, axis },
});
choice!(Scan { FloatAdd, FloatMin, FloatMax, IntAdd, UnsignedMin, UnsignedMax, SignedMin, SignedMax, And, Or, Xor });
choice!(Input {
    GroupId(u8),
    ThreadInGroup(u8),
    DispatchThread(u8),
    GroupIndex,
    RootConstant { slot, word },
    Position(u8),
    VertexId,
    InstanceId,
    PrimitiveId,
    Layer,
    Viewport,
    Parameter { number, part },
    AtVertex { number, vertex, part },
    FrontFace,
    SampleIndex,
    Coverage,
});
