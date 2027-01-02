// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! Calls of DXIL's own operations.

use super::value::component;
use crate::clean::{self, Atomic, Scalar};
use crate::write::dxil::format::{Attr, Bin, Cast, Module, Rmw, Ty, V};
use crate::write::dxil::host::Register;

/// The types nearly every program uses, made once.
pub(super) struct Types {
    pub void: Ty,
    pub i32: Ty,
    pub f32: Ty,
    handle: Ty,
    /// `ResourceProperties` of an annotated handle.
    props: Ty,
    /// `ResBind`: the register a handle is made from.
    bind: Ty,
}

/// What a handle is made for: the two words of `ResourceProperties`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Props(u32, u32);

impl Props {
    /// The kind of the resource, as DXIL numbers it.
    pub fn kind(self) -> u32 {
        self.0 & 0xFF
    }

    /// The type of a component, where it has texels.
    pub fn component(self) -> Option<u32> {
        (self.kind() != Self::RAW.kind()).then_some(self.1 & 0xFF)
    }

    pub fn is_coherent(self) -> bool {
        self.0 & Written::COHERENT != 0
    }

    /// A constant buffer of so many bytes.
    pub fn constants(bytes: u32) -> Self {
        Props(13, bytes)
    }

    pub const RAW: Self = Props(11, 0);
    /// A structure rays are traced through.
    pub const SCENE: Self = Props(16, 0);

    /// A texture or a typed buffer: its kind, the type and the number of its
    /// components as DXIL numbers them. `written`: how, where it is.
    pub fn texels(kind: u32, written: Option<Written>, component: u32, channels: u8) -> Self {
        Props(kind | written.map_or(0, Written::bits), component | u32::from(channels) << 8)
    }

    pub fn sampler(compares: bool) -> Self {
        Props(Self::SAMPLER | if compares { 0x8000 } else { 0 }, 0)
    }

    const SAMPLER: u32 = 14;

    fn is_sampler(self) -> bool {
        self.kind() == Self::SAMPLER
    }

    /// A raw buffer that is written.
    pub fn raw_written(how: Written) -> Self {
        Props(11 | how.bits(), 0)
    }
}

/// What the view of a written resource says for all accesses on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Written {
    /// Some access of it is.
    pub coherent: bool,
    /// Pixels over each other take their turns.
    pub ordered: bool,
}

impl Written {
    const COHERENT: u32 = 0x4000;

    fn bits(self) -> u32 {
        0x1000 | if self.ordered { 0x2000 } else { 0 } | if self.coherent { Self::COHERENT } else { 0 }
    }
}

/// A module with DXIL's operations on it.
pub(super) struct Ops<'a> {
    pub m: &'a mut Module,
    pub t: Types,
    /// Some lane asked the others.
    pub across: bool,
    /// The rows of constant buffers read so far that this line can see: view,
    /// row, whether they are floats.
    pub rows: Vec<((V, V, bool), V)>,
    /// A 0 the driver does not know, added to each row it would.
    pub unknown_zero: Option<V>,
}

impl<'a> Ops<'a> {
    pub fn new(m: &'a mut Module) -> Self {
        let (i8, i32) = (m.int(8), m.int(32));
        let i8_ptr = m.ptr(i8, 0);
        let t = Types {
            void: m.void(),
            i32,
            f32: m.float(),
            handle: m.named_struct("dx.types.Handle", vec![i8_ptr]),
            props: m.named_struct("dx.types.ResourceProperties", vec![i32, i32]),
            bind: m.named_struct("dx.types.ResBind", vec![i32, i32, i32, i8]),
        };
        Ops { m, t, across: false, rows: Vec::new(), unknown_zero: None }
    }

    /// Calls operation `code` through `name`, which says its overload.
    pub fn op(&mut self, name: &'static str, ret: Ty, attr: Attr, code: u32, args: &[V]) -> V {
        let code = self.m.i32(code);
        let mut all = [code; 17];
        all[1..=args.len()].copy_from_slice(args);
        let all = &all[..=args.len()];
        let f = match self.m.known_function(name) {
            Some(f) => f,
            None => {
                let params: Vec<Ty> = all.iter().map(|&a| self.m.type_of(a)).collect();
                self.m.function(name, ret, &params, Some(attr))
            }
        };
        self.m.call(f, all)
    }

    /// An integer operation of two operands.
    pub fn binary(&mut self, code: u32, a: V, b: V) -> V {
        self.op("dx.op.binary.i32", self.t.i32, Attr::ReadNone, code, &[a, b])
    }

    pub fn as_float(&mut self, v: V) -> V {
        self.m.cast(Cast::Bitcast, v, self.t.f32)
    }

    /// The handle of a register; `class` as DXIL numbers them.
    pub fn bound_handle(&mut self, class: u8, at: Register, props: Props) -> V {
        let index = self.m.i32(at.index);
        let place = [index, index, self.m.i32(at.space), self.m.i8(class)];
        let place = self.m.aggregate(self.t.bind, &place);
        let same = self.m.bool(false);
        let h = self.op("dx.op.createHandleFromBinding", self.t.handle, Attr::ReadNone, 217, &[place, index, same]);
        self.annotate(h, props)
    }

    /// The handle of view `slot` of the resource heap, or of a sampler of its
    /// own.
    pub fn heap_handle(&mut self, slot: V, per_lane: bool, props: Props) -> V {
        let (sampler, per_lane) = (self.m.bool(props.is_sampler()), self.m.bool(per_lane));
        let h = self.op("dx.op.createHandleFromHeap", self.t.handle, Attr::ReadNone, 218, &[slot, sampler, per_lane]);
        self.annotate(h, props)
    }

    fn annotate(&mut self, h: V, props: Props) -> V {
        let words = [self.m.i32(props.0), self.m.i32(props.1)];
        let props = self.m.aggregate(self.t.props, &words);
        self.op("dx.op.annotateHandle", self.t.handle, Attr::ReadNone, 216, &[h, props])
    }

    /// Row `row` of a constant buffer: four integers, or four floats. One that
    /// this line can see already is not read again: nothing writes them.
    pub fn constant_row(&mut self, h: V, row: V, float: bool) -> V {
        let known = self.rows.iter().rev().find(|r| r.0 == (h, row, float));
        if let Some(&(_, answer)) = known {
            return answer;
        }
        let (name, answer, of) = if float {
            ("dx.op.cbufferLoadLegacy.f32", "dx.types.CBufRet.f32", self.t.f32)
        } else {
            ("dx.op.cbufferLoadLegacy.i32", "dx.types.CBufRet.i32", self.t.i32)
        };
        let answer = self.m.named_struct(answer, vec![of; 4]);
        let at = match self.unknown_zero {
            Some(zero) if matches!(row, V::Const(_)) => self.m.bin(Bin::Add, row, zero),
            _ => row,
        };
        let answer = self.op(name, answer, Attr::ReadOnly, 59, &[h, at]);
        self.rows.push(((h, row, float), answer));
        answer
    }

    /// An atomic on the word of a raw buffer at byte `at`; the old value.
    pub fn buffer_atomic(&mut self, h: V, at: V, op: Atomic, data: V, against: Option<V>) -> V {
        let none = self.m.undef(self.t.i32);
        self.view_atomic(h, [at, none, none], op, data, against)
    }

    /// The same on the texel at `at`.
    pub fn view_atomic(&mut self, h: V, at: [V; 3], op: Atomic, data: V, against: Option<V>) -> V {
        let names = ["dx.op.atomicBinOp.i32", "dx.op.atomicCompareExchange.i32"];
        self.atomic_of(names, self.t.i32, h, at, op, data, against)
    }

    /// The same on a texel that is one number of 64 bits, each number as its
    /// two words, the low one first.
    pub fn view_atomic_long(&mut self, h: V, at: [V; 3], op: Atomic, data: [V; 2], against: Option<[V; 2]>) -> [V; 2] {
        let names = ["dx.op.atomicBinOp.i64", "dx.op.atomicCompareExchange.i64"];
        let (ty, word) = (self.m.int(64), self.t.i32);
        let half = self.m.int_const(ty, 32);
        let mut long = |[low, high]: [V; 2]| {
            let [low, high] = [low, high].map(|v| self.m.cast(Cast::ZExt, v, ty));
            let high = self.m.bin(Bin::Shl, high, half);
            self.m.bin(Bin::Or, high, low)
        };
        let (data, against) = (long(data), against.map(long));
        let old = self.atomic_of(names, ty, h, at, op, data, against);
        let high = self.m.bin(Bin::LShr, old, half);
        [old, high].map(|v| self.m.cast(Cast::Trunc, v, word))
    }

    #[expect(clippy::too_many_arguments, reason = "the parts of one operation")]
    fn atomic_of(
        &mut self,
        [common, compares]: [&'static str; 2],
        ty: Ty,
        h: V,
        [x, y, z]: [V; 3],
        op: Atomic,
        data: V,
        against: Option<V>,
    ) -> V {
        if let Some(against) = against {
            return self.op(compares, ty, Attr::NoUnwind, 79, &[h, x, y, z, against, data]);
        }
        let (code, data) = match op {
            Atomic::Add => (0, data),
            Atomic::Sub => (0, self.less(data)),
            Atomic::And => (1, data),
            Atomic::Or => (2, data),
            Atomic::Xor => (3, data),
            Atomic::SignedMin => (4, data),
            Atomic::SignedMax => (5, data),
            Atomic::UnsignedMin => (6, data),
            Atomic::UnsignedMax => (7, data),
            Atomic::Swap | Atomic::CompareSwap => (8, data),
        };
        let code = self.m.i32(code);
        self.op(common, ty, Attr::NoUnwind, 78, &[h, code, x, y, z, data])
    }

    /// The same on a word of group memory.
    pub fn group_atomic(&mut self, place: V, op: Atomic, data: V, against: Option<V>) -> V {
        if let Some(against) = against {
            return self.m.cmpxchg(place, against, data);
        }
        let (rmw, data) = match op {
            Atomic::Add => (Rmw::Add, data),
            Atomic::Sub => (Rmw::Add, self.less(data)),
            Atomic::And => (Rmw::And, data),
            Atomic::Or => (Rmw::Or, data),
            Atomic::Xor => (Rmw::Xor, data),
            Atomic::SignedMin => (Rmw::Min, data),
            Atomic::SignedMax => (Rmw::Max, data),
            Atomic::UnsignedMin => (Rmw::UMin, data),
            Atomic::UnsignedMax => (Rmw::UMax, data),
            Atomic::Swap | Atomic::CompareSwap => (Rmw::Xchg, data),
        };
        self.m.atomic(rmw, place, data)
    }

    /// HLSL has no atomic subtraction, so nor has the validator.
    fn less(&mut self, v: V) -> V {
        let ty = self.m.type_of(v);
        let zero = self.m.int_const(ty, 0);
        self.m.bin(Bin::Sub, zero, v)
    }

    /// Waits for the group, and makes its writes to group memory seen.
    pub const GROUP_MEETS: u32 = 1 | Self::GROUP_SEEN;
    /// Makes the writes to group memory seen; waits for nobody.
    pub const GROUP_SEEN: u32 = 8;
    /// Makes the writes to buffers and textures seen; waits for nobody.
    pub const STORES_SEEN: u32 = 2;

    pub fn barrier(&mut self, how: u32) -> V {
        let how = self.m.i32(how);
        self.op("dx.op.barrier", self.t.void, Attr::NoDuplicate, 80, &[how])
    }

    /// The bytes of a raw buffer.
    pub fn bytes_of(&mut self, h: V) -> V {
        let no_level = self.m.undef(self.t.i32);
        let all = self.dimensions(h, no_level);
        self.m.extract(all, 0)
    }

    /// The size of a view: its axes, its slices, its levels.
    pub fn dimensions(&mut self, h: V, level: V) -> V {
        let answer = self.m.named_struct("dx.types.Dimensions", vec![self.t.i32; 4]);
        self.op("dx.op.getDimensions", answer, Attr::ReadOnly, 72, &[h, level])
    }

    /// The components of a raw buffer from byte `at` on, whose address `on`
    /// divides.
    pub fn raw_load(&mut self, h: V, at: V, ty: clean::Ty, on: u32) -> V {
        let (name, answer) = match ty.scalar {
            Scalar::F32 => ("dx.op.rawBufferLoad.f32", "dx.types.ResRet.f32"),
            Scalar::F16 => ("dx.op.rawBufferLoad.f16", "dx.types.ResRet.f16"),
            Scalar::U16 | Scalar::I16 => ("dx.op.rawBufferLoad.i16", "dx.types.ResRet.i16"),
            _ => ("dx.op.rawBufferLoad.i32", "dx.types.ResRet.i32"),
        };
        let of = component(self.m, ty.scalar);
        let answer = self.m.named_struct(answer, vec![of, of, of, of, self.t.i32]);
        let (none, mask) = (self.m.undef(self.t.i32), self.m.i8((1 << ty.width) - 1));
        let align = self.m.i32(on);
        self.op(name, answer, Attr::ReadOnly, 139, &[h, at, none, mask, align])
    }

    /// The same for what is written.
    pub fn raw_store(&mut self, h: V, at: V, data: &[V], of: Scalar, on: u32) {
        let name = match of {
            Scalar::F32 => "dx.op.rawBufferStore.f32",
            Scalar::F16 => "dx.op.rawBufferStore.f16",
            Scalar::U16 | Scalar::I16 => "dx.op.rawBufferStore.i16",
            _ => "dx.op.rawBufferStore.i32",
        };
        let align = self.m.i32(on);
        let of = component(self.m, of);
        let (none, rest) = (self.m.undef(self.t.i32), self.m.undef(of));
        let mut args = [h, at, none, rest, rest, rest, rest, self.m.i8((1 << data.len()) - 1), align];
        args[3..3 + data.len()].copy_from_slice(data);
        self.op(name, self.t.void, Attr::NoUnwind, 140, &args);
    }
}
