//! `TextureCube.SampleGrad`. A source gives slopes of the direction, the
//! console's texture unit takes slopes on the face. The compiler makes these
//! with one fixed sum for each slope `x` of the direction `d`:
//!
//! `m = |major(d)| / 2`, `(s(x) * m - s(d) * major(x) / 2) / 2 / (m * m)`,
//!
//! where `major` is twice the longest part, of `x` its own. No PC language can
//! give slopes on a face, so any other sum has no source here.
//!
//! Parts of the sum that come from a `d` that all lanes share are kept in
//! scalar registers, through the first lane. No source can ask for the first
//! lane in the middle of this sum, so it only says that the lanes are alike.
//!
//! And `TextureCubeArray`: for the console an array of faces, with the place on
//! the face from 1 to 2 where an author's own array of faces has it from 0 to 1,
//! and eight slices from cube to cube where a PC view has six.

use super::*;

const HALF: u32 = 0x3F00_0000;
const ONE_AND_A_HALF: u32 = 0x3FC0_0000;
const EIGHT: u32 = 0x4100_0000;

impl Lift<'_, '_> {
    /// The slope of the direction `d` that `on_face`, s and t, was made from.
    pub(super) fn slope_of_direction(&self, d: [Value; 3], on_face: [Value; 2]) -> Option<[Value; 3]> {
        let x = self.one_slope(d, on_face[0], Op::CubeS)?;
        let y = self.one_slope(d, on_face[1], Op::CubeT)?;
        self.all_alike(x, y).then_some(x)
    }

    /// The direction and the number of the cube, where the three coordinates of
    /// an array are the console's of a `TextureCubeArray`.
    pub(super) fn cube_of_an_array(&mut self, c: [Value; 3]) -> Result<Option<([Value; 3], Value)>, Refused> {
        let bare = |s: &Self, mut v: Value| {
            while matches!(s.d.p.def(v).op, Op::FirstLane | Op::Bits) {
                v = s.d.p.def(v).args[0];
            }
            v
        };
        // The factors and what is added to them.
        let sum = |s: &Self, v: Value| -> Option<([Value; 2], Value)> {
            let product = |v: Value| {
                let d = s.d.p.def(bare(s, v));
                matches!(d.op, Op::FloatMul | Op::FloatMulZero).then(|| [d.args[0], d.args[1]])
            };
            let d = s.d.p.def(bare(s, v));
            match d.op {
                Op::MulAdd | Op::MulAddZero => Some(([d.args[0], d.args[1]], d.args[2])),
                Op::FloatAdd => product(d.args[0]).map(|p| (p, d.args[1])).or_else(|| product(d.args[1]).map(|p| (p, d.args[0]))),
                _ => None,
            }
        };
        let of = |s: &Self, v: Value, op: Op| {
            let d = s.d.p.def(bare(s, v));
            (d.op == op).then(|| [d.args[0], d.args[1], d.args[2]])
        };
        let side = |s: &Self, v: Value, op: Op| {
            let (factors, more) = sum(s, v)?;
            let own = factors.into_iter().find_map(|f| of(s, f, op))?;
            (s.known(bare(s, more)) == Some(ONE_AND_A_HALF)).then_some(own)
        };
        let (Some(d), Some(other)) = (side(self, c[0], Op::CubeS), side(self, c[1], Op::CubeT)) else { return Ok(None) };
        let same = |s: &Self, v: Value| of(s, v, Op::CubeFace).is_some_and(|own| s.all_alike(own, d));
        let slice = bare(self, c[2]);
        let number = if same(self, slice) {
            Some(self.constant(0, Scalar::F32))
        } else if let Some((factors, face)) = sum(self, slice) {
            let eight = |v: &Value| self.known(bare(self, *v)) == Some(EIGHT);
            let k = factors.iter().position(eight).filter(|_| same(self, face));
            k.map(|k| self.read_as(bare(self, factors[1 - k]), Scalar::F32))
        } else if self.d.p.def(slice).op == Op::FloatAdd {
            let [a, b, ..] = self.d.p.def(slice).args;
            let more = if same(self, a) { b } else { a };
            let first = self.known(bare(self, more)).map(f32::from_bits);
            let first = first.filter(|&x| x >= 0.0 && x % 8.0 == 0.0 && (same(self, a) || same(self, b)));
            first.map(|x| self.constant((x / 8.0).to_bits(), Scalar::F32))
        } else {
            None
        };
        match number {
            Some(n) if self.all_alike(other, d) => Ok(Some((d, n))),
            _ => self.refuse("a cube of an array whose number is not known"),
        }
    }

    fn one_slope(&self, d: [Value; 3], v: Value, side: Op) -> Option<[Value; 3]> {
        // The scalar register holds the number's bits.
        let bare = |mut v: Value| {
            while matches!(self.d.p.def(v).op, Op::FirstLane | Op::Bits) {
                v = self.d.p.def(v).args[0];
            }
            v
        };
        let of = |v: Value, op: Op| Some(self.d.p.def(bare(v))).filter(|x| x.op == op).map(|x| x.args);
        let on = |v: Value, op: Op| of(v, op).map(|a| [a[0], a[1], a[2]]);
        // The operand that `f` knows, and the other one.
        fn either<T>(ab: [Value; 2], f: impl Fn(Value) -> Option<T>) -> Option<(T, Value)> {
            let [a, b] = ab;
            f(a).map(|t| (t, b)).or_else(|| f(b).map(|t| (t, a)))
        }
        let product = |v: Value| of(v, Op::FloatMul).or_else(|| of(v, Op::FloatMulZero)).map(|a| [a[0], a[1]]);
        let half = |v: Value| either(product(v)?, |k| (self.known(k) == Some(HALF)).then_some(())).map(|x| x.1);
        let (square, n) = either(product(v)?, |r| product(of(r, Op::Reciprocal)?[0]))?;
        let long = of(half(square[0])?, Op::FloatAbs)?[0];
        let long_half = bare(square[0]);
        if long_half != bare(square[1]) || !self.all_alike(on(long, Op::CubeMajor)?, d) {
            return None;
        }
        let [a, b, less, _] = of(half(n)?, Op::MulAdd)?;
        let (x, m) = either([a, b], |v| on(v, side))?;
        let less = product(of(less, Op::FloatNeg)?[0])?;
        let (own, major) = either(less, |v| on(v, side))?;
        let major = on(half(major)?, Op::CubeMajor)?;
        (bare(m) == long_half && self.all_alike(own, d) && self.all_alike(major, x)).then_some(x)
    }

    /// The same three values; a sign that several lines ask for is a value of
    /// its own in each.
    fn all_alike(&self, a: [Value; 3], b: [Value; 3]) -> bool {
        let alike = |a: Value, b: Value| {
            let (x, y) = (self.d.p.def(a), self.d.p.def(b));
            a == b || matches!(x.op, Op::FloatNeg | Op::FloatAbs | Op::Constant(_)) && x.op == y.op && x.args == y.args && x.ty == y.ty
        };
        a.into_iter().zip(b).all(|(a, b)| alike(a, b))
    }
}
