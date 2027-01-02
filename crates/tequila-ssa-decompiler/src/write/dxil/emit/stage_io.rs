//! What a graphics program is given and what it leaves.

use super::signature::comes_wide;
use super::{Emit, NOTHING, Parts};
use crate::clean::{Def, Input, Op, Scalar, Semantic, Stage, Stmt, Value, each_line};
use crate::write::dxil::format::{Attr, Cast, Pred, Ty, V};
use crate::write::dxil::{Refused, no_rule};

/// The functions of one operation, by the type of a component.
macro_rules! by_type {
    ($name:literal) => {
        [
            concat!("dx.op.", $name, ".i16"),
            concat!("dx.op.", $name, ".i32"),
            concat!("dx.op.", $name, ".f16"),
            concat!("dx.op.", $name, ".f32"),
        ]
    };
}

type Family = [&'static str; 4];
const LOAD: Family = by_type!("loadInput");
const AT_VERTEX: Family = by_type!("attributeAtVertex");
const STORE: Family = by_type!("storeOutput");
const STORE_VERTEX: Family = by_type!("storeVertexOutput");
const STORE_PRIMITIVE: Family = by_type!("storePrimitiveOutput");
const QUAD_LANE: Family = by_type!("quadReadLaneAt");
const QUAD_PARTNER: Family = by_type!("quadOp");
const SLOPE: Family = by_type!("unary");

/// The function for a component of `of`; a condition goes as a word.
fn typed(family: Family, of: Scalar) -> &'static str {
    family[match of {
        Scalar::U16 | Scalar::I16 => 0,
        Scalar::U32 | Scalar::I32 | Scalar::Bool => 1,
        Scalar::F16 => 2,
        Scalar::F32 => 3,
    }]
}

impl Emit<'_> {
    fn is_geometry(&self) -> bool {
        matches!(self.p.stage, Stage::Geometry { .. })
    }

    /// An input of the interface.
    pub fn parameter(&mut self, input: Input, to: Scalar) -> V {
        if input == Input::PrimitiveId && self.is_geometry() {
            // It has no element in the signature there.
            return self.o.op("dx.op.primitiveID.i32", self.o.t.i32, Attr::ReadNone, 108, &[]);
        }
        let (number, part) = self.p.interface.input(input).expect("checked: declared");
        let n = usize::from(number);
        let at = self.p.interface.inputs[n].interpolation;
        self.per_sample |= matches!(at, crate::clean::Interpolation::Smooth { at: crate::clean::At::Sample, .. });
        let semantic = &self.p.interface.inputs[n].semantic;
        let geometry = self.is_geometry();
        if to == Scalar::F16 && comes_wide(&self.p.interface.inputs[n], self.p.stage) {
            let word = self.parameter(input, Scalar::F32);
            let half = super::value::component(self.o.m, to);
            return self.o.m.cast(Cast::FpTrunc, word, half);
        }
        let of = super::value::component(self.o.m, if to == Scalar::Bool { Scalar::U32 } else { to });
        let o = &mut self.o;
        if *semantic == Semantic::Coverage {
            return o.op("dx.op.coverage.i32", of, Attr::ReadNone, 91, &[]);
        }
        let number = super::signature::number(self.p, number);
        self.signatures.inputs[usize::from(number)].used |= 1 << part;
        match semantic {
            Semantic::SampleIndex => {
                self.per_sample = true;
                return o.op("dx.op.sampleIndex.i32", of, Attr::ReadNone, 90, &[]);
            }
            Semantic::Barycentrics => self.barycentrics = true,
            _ => {}
        }
        let (id, row, column) = (o.m.i32(number.into()), o.m.i32(0), o.m.i8(part));
        if let Input::AtVertex { vertex, .. } = input {
            if geometry {
                let vertex = o.m.i32(vertex.into());
                return o.op(typed(LOAD, to), of, Attr::ReadNone, 4, &[id, row, column, vertex]);
            }
            self.barycentrics = true;
            let vertex = o.m.i8(vertex);
            return o.op(typed(AT_VERTEX, to), of, Attr::ReadNone, 137, &[id, row, column, vertex]);
        }
        let nobody = o.m.undef(o.t.i32);
        let word = o.op(typed(LOAD, to), of, Attr::ReadNone, 4, &[id, row, column, nobody]);
        if to != Scalar::Bool {
            return word;
        }
        let zero = o.m.i32(0);
        o.m.cmp(Pred::Ne, word, zero)
    }

    /// The lines of the interface; `None` for an operation of another kind.
    pub fn interface(&mut self, d: &Def) -> Option<Parts> {
        let one = |v: V| Some([v, NOTHING, NOTHING, NOTHING]);
        let void = self.o.t.void;
        match d.op {
            Op::IsHelper => {
                let yes = self.o.m.int(1);
                return one(self.o.op("dx.op.isHelperLane.i1", yes, Attr::ReadOnly, 221, &[]));
            }
            Op::MeshCounts => {
                let args = [0, 1].map(|n| self.part(d.args[n], 0));
                self.o.op("dx.op.setMeshOutputCounts", void, Attr::NoUnwind, 168, &args);
            }
            Op::Triangle => {
                let args = [0, 1, 2, 3].map(|n| self.part(d.args[n], 0));
                self.o.op("dx.op.emitIndices", void, Attr::NoUnwind, 169, &args);
            }
            Op::Emit | Op::Cut => {
                let (name, code) = if d.op == Op::Emit { ("dx.op.emitStream", 97) } else { ("dx.op.cutStream", 98) };
                let stream = self.o.m.i8(0);
                self.o.op(name, void, Attr::NoUnwind, code, &[stream]);
            }
            Op::Output(n) => self.store(d.op, n, d.args[0], None),
            Op::VertexOutput(n) | Op::PrimitiveOutput(n) => {
                let which = self.part(d.args[0], 0);
                self.store(d.op, n, d.args[1], Some(which));
            }
            _ => return None,
        }
        one(NOTHING)
    }

    fn store(&mut self, op: Op, n: u8, value: Value, which: Option<V>) {
        let primitive = matches!(op, Op::PrimitiveOutput(_));
        let i = &self.p.interface;
        let to = &if primitive { &i.primitives } else { &i.outputs }[usize::from(n)];
        let ty = to.ty;
        let wide = self.p.ty(value).width > 1;
        for k in 0..ty.width {
            let part = self.part(value, if wide { k.into() } else { 0 });
            self.store_part(op, n, k, ty.scalar, part, which);
        }
    }

    fn store_part(&mut self, op: Op, n: u8, k: u8, of: Scalar, mut part: V, which: Option<V>) {
        let (family, code) = match op {
            Op::VertexOutput(_) => (STORE_VERTEX, 171),
            Op::PrimitiveOutput(_) => (STORE_PRIMITIVE, 172),
            _ => (STORE, 5),
        };
        let list = if code == 172 { &mut self.signatures.primitives } else { &mut self.signatures.outputs };
        list[usize::from(n)].used |= 1 << k;
        let o = &mut self.o;
        if of == Scalar::Bool {
            part = o.m.cast(Cast::ZExt, part, o.t.i32);
        }
        let args = [o.m.i32(n.into()), o.m.i32(0), o.m.i8(k), part, which.unwrap_or(NOTHING)];
        o.op(typed(family, of), o.t.void, Attr::NoUnwind, code, &args[..4 + usize::from(which.is_some())]);
    }

    /// An output no line writes is 0: the runtime wants each one written, and
    /// nobody may depend on it.
    pub fn unwritten(&mut self) -> Result<(), Refused> {
        let p = self.p;
        let mut written = vec![[false; 256]; 2];
        each_line(p, p.main, &mut |s| {
            if let Stmt::Do(v) = s {
                match p.def(v).op {
                    Op::Output(n) | Op::VertexOutput(n) => written[0][usize::from(n)] = true,
                    Op::PrimitiveOutput(n) => written[1][usize::from(n)] = true,
                    _ => {}
                }
            }
        });
        let missing = |list: &[crate::clean::Parameter], k: usize| -> Vec<u8> {
            (0..list.len()).filter(|&n| !written[k][n]).map(|n| n as u8).collect()
        };
        let (outputs, primitives) = (missing(&p.interface.outputs, 0), missing(&p.interface.primitives, 1));
        if matches!(p.stage, Stage::Mesh { .. } | Stage::Geometry { .. }) {
            // A thread does not know which vertices of a mesh are whose, and
            // behind the last line no vertex is given any more.
            return if outputs.is_empty() && primitives.is_empty() {
                Ok(())
            } else {
                no_rule("a mesh or geometry program with a declared output that no line writes", u32::MAX)
            };
        }
        for n in outputs {
            let a = &p.interface.outputs[usize::from(n)];
            let scalar = a.ty.scalar;
            let of = super::value::component(self.o.m, scalar);
            let zero = if scalar.is_float() { self.o.m.float_const(of, 0) } else { self.o.m.int_const(of, 0) };
            for k in 0..a.ty.width {
                self.store_part(Op::Output(n), n, k, scalar, zero, None);
            }
        }
        Ok(())
    }

    /// From here on the pixel is a helper: the lines after it go on, for the
    /// quad.
    pub fn kill(&mut self) {
        let yes = self.o.m.bool(true);
        self.o.op("dx.op.discard", self.o.t.void, Attr::NoUnwind, 82, &[yes]);
    }

    /// What a pixel asks of its quad; `None` for another operation, or for a
    /// pattern DXIL has no word for.
    pub fn between_pixels(&mut self, op: Op, of: Scalar, to: Ty, x: V) -> Option<V> {
        let slope = |code| Some((typed(SLOPE, of), code));
        let slope = match op {
            Op::CoarseDx => slope(83),
            Op::CoarseDy => slope(84),
            Op::FineDx => slope(85),
            Op::FineDy => slope(86),
            _ => None,
        };
        if let Some((name, code)) = slope {
            return Some(self.o.op(name, to, Attr::ReadNone, code, &[x]));
        }
        let Op::QuadSwizzle(pairs) = op else { return None };
        if of == Scalar::Bool {
            return None;
        }
        // Two bits for each lane: along a row, along a column, across, or one
        // lane for all four.
        let o = &mut self.o;
        o.across = true;
        let partner = match pairs {
            0b10_11_00_01 => 0,
            0b01_00_11_10 => 1,
            0b00_01_10_11 => 2,
            0b11_10_01_00 => return Some(x),
            _ if pairs.is_multiple_of(0b01_01_01_01) => {
                let lane = o.m.i32(u32::from(pairs & 3));
                return Some(o.op(typed(QUAD_LANE, of), to, Attr::NoUnwind, 122, &[x, lane]));
            }
            _ => return None,
        };
        let partner = o.m.i8(partner);
        Some(o.op(typed(QUAD_PARTNER, of), to, Attr::NoUnwind, 123, &[x, partner]))
    }
}
