// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! New lines behind each other, and the corners of a triangle a ray met.
//!
//! The title keeps a record of 116 bytes for each geometry in its ray tracing
//! structures. The record names the buffers the structure was built from, so a
//! program that has the number of a triangle can find its vertices.

use crate::clean::{
    Access, AccessId, Address, Binding, Body, Bound, Class, Clean, Compare, Def, Element, Hit, Join, Offset, Op, Query,
    Resource, ResourceId, Scalar, Shape, Stmt, Ty, Value, What, Which,
};

/// The bytes of the record of a geometry.
pub const RECORD: u32 = 116;
/// Where its flags are.
pub const FLAGS: u32 = 4;
/// The slot of the indices.
pub const INDICES: u32 = 12;
/// The slot of the vertices.
pub const VERTICES: u32 = 16;
/// The first index; the highest bit says that they are packed.
pub const FIRST: u32 = 24;

/// A record without buffers.
pub const NO_BUFFERS: u32 = 0x130;
/// The second record of a geometry with two sides: the structure was built
/// with the first and the third index of a packed triangle in each other's
/// place.
const TURNED: u32 = 0x40;

/// Lines being made.
pub struct Lines<'a> {
    pub p: &'a mut Clean,
    pub lines: Vec<Stmt>,
    /// The console instruction they stand for.
    pub place: u32,
}

/// Any buffer of the heap, as bytes and as single numbers.
#[derive(Debug, Clone, Copy)]
pub struct Buffers {
    pub raw: ResourceId,
    pub indices: ResourceId,
}

/// A resource of the heap the program did not have.
pub fn of_the_heap(p: &mut Clean, shape: Shape, element: Element, channels: u8) -> ResourceId {
    let (bound, layout) = (Bound::Heap, vec![]);
    p.resources.push(Resource { class: Class::Read, shape, element, channels, bound, layout, register: None, ordered: false });
    ResourceId(p.resources.len() as u32 - 1)
}

impl Buffers {
    pub fn add(p: &mut Clean) -> Self {
        let raw = of_the_heap(p, Shape::Bytes, Element::None, 0);
        Buffers { raw, indices: of_the_heap(p, Shape::Texels, Element::Unsigned, 1) }
    }
}

impl Lines<'_> {
    fn value(&mut self, op: Op, ty: Ty, args: &[Value]) -> Value {
        let mut all = [Value::NONE; 4];
        all[..args.len()].copy_from_slice(args);
        self.p.add(Def { op, ty, args: all, uniform: false, precise: true, place: self.place })
    }

    pub fn constant(&mut self, scalar: Scalar, bits: u32) -> Value {
        let v = self.value(Op::Constant(bits), Ty::one(scalar), &[]);
        self.p.values[v.0 as usize].uniform = true;
        v
    }

    pub fn k(&mut self, k: u32) -> Value {
        self.constant(Scalar::U32, k)
    }

    pub fn make(&mut self, op: Op, ty: Ty, args: &[Value]) -> Value {
        let v = self.value(op, ty, args);
        self.lines.push(Stmt::Let(v));
        v
    }

    pub fn word(&mut self, op: Op, a: Value, b: Value) -> Value {
        self.make(op, Ty::U32, &[a, b])
    }

    pub fn by(&mut self, op: Op, a: Value, k: u32) -> Value {
        let k = self.k(k);
        self.word(op, a, k)
    }

    pub fn is(&mut self, how: Compare, a: Value, k: u32) -> Value {
        let k = self.k(k);
        self.make(Op::Compare(how), Ty::BOOL, &[a, k])
    }

    pub fn has(&mut self, a: Value, bits: u32) -> Value {
        let kept = self.by(Op::And, a, bits);
        self.is(Compare::IntNe, kept, 0)
    }

    pub fn pick(&mut self, when: Value, yes: Value, no: Value) -> Value {
        let ty = self.p.ty(yes);
        self.make(Op::Select, ty, &[when, yes, no])
    }

    pub fn ask(&mut self, query: Query, which: Which, hit: Hit) -> Value {
        self.make(Op::Hit { query, which, hit }, Ty::one(hit.scalar()), &[])
    }

    pub fn access(&mut self, on: Binding, at: Address, what: What, ty: Ty) -> Value {
        self.p.accesses.push(Access { on: Some(on), at, what, field: None, coherent: false });
        let id = AccessId(self.p.accesses.len() as u32 - 1);
        self.make(Op::Access(id), ty, &[])
    }

    /// `N` words from where `at` says.
    pub fn read<const N: usize>(&mut self, resource: ResourceId, slot: Option<Value>, at: Address) -> [Value; N] {
        let on = Binding { resource, index: slot, per_lane: slot.is_some() };
        let what = What::Load { mask: (1 << N) - 1, level: None };
        let all = self.access(on, at, what, Ty::of(Scalar::U32, N as u8));
        if N == 1 {
            return [all; N];
        }
        std::array::from_fn(|n| self.make(Op::Part(n as u8), Ty::U32, &[all]))
    }

    /// `N` words of the buffer behind `slot`.
    pub fn words<const N: usize>(&mut self, of: Buffers, slot: Value, at: Value, fixed: u32) -> [Value; N] {
        self.read(of.raw, Some(slot), Address::Bytes(Offset { value: Some(at), fixed }))
    }

    /// The lines of `f` as a body of their own.
    pub fn body(&mut self, f: impl FnOnce(&mut Self)) -> Body {
        let around = std::mem::take(&mut self.lines);
        f(self);
        let lines = std::mem::replace(&mut self.lines, around);
        self.p.bodies.push(lines);
        Body(self.p.bodies.len() as u32 - 1)
    }

    pub fn either<const N: usize>(
        &mut self,
        when: Value,
        ty: Ty,
        yes: impl FnOnce(&mut Self) -> [Value; N],
        no: impl FnOnce(&mut Self) -> [Value; N],
    ) -> [Value; N] {
        let first = self.p.joins.len() as u32;
        self.p.joins.resize(first as usize + N, ty);
        let joins: [Join; N] = std::array::from_fn(|n| Join(first + n as u32));
        let set = |m: &mut Self, values: [Value; N]| m.lines.extend(joins.iter().zip(values).map(|(&j, v)| Stmt::Set(j, v)));
        let then = self.body(|m| {
            let values = yes(m);
            set(m, values);
        });
        let other = self.body(|m| {
            let values = no(m);
            set(m, values);
        });
        self.lines.push(Stmt::If { when, then, other });
        joins.map(|j| self.make(Op::Join(j), ty, &[]))
    }

    /// The numbers of the three vertices of triangle `t`, in the order the
    /// structure was built in: the first barycentric is that of the second one.
    /// `flags`, `slot` and `first` are the record's.
    pub fn corners(&mut self, of: Buffers, flags: Value, slot: Value, first: Value, t: Value) -> [Value; 3] {
        let packed = self.has(first, 1 << 31);
        self.either(
            packed,
            Ty::U32,
            |m| {
                let [a, b, c] = m.packed(of, slot, t);
                let turned = m.has(flags, TURNED);
                [m.pick(turned, c, a), b, m.pick(turned, a, c)]
            },
            |m| {
                let three = m.by(Op::IntMul, t, 3);
                let at = m.word(Op::IntAdd, three, first);
                std::array::from_fn(|n| {
                    let at = m.by(Op::IntAdd, at, n as u32);
                    let [index] = m.read(of.indices, Some(slot), Address::Texel([Some(at), None, None, None]));
                    index
                })
            },
        )
    }

    /// Triangle `t` of a list in parts: its word has three numbers of 7 bits,
    /// and which part's list of 16-bit indices they count in.
    fn packed(&mut self, of: Buffers, slot: Value, t: Value) -> [Value; 3] {
        let zero = self.k(0);
        let [parts, triangles] = self.words(of, slot, zero, 0);
        let head = self.by(Op::ShiftLeft, parts, 4);
        let head = self.by(Op::And, head, 0x1F_FFF0);
        let list = self.by(Op::ShiftLeft, triangles, 2);
        let list = self.word(Op::IntAdd, head, list);
        let at = self.by(Op::ShiftLeft, t, 2);
        let at = self.word(Op::IntAdd, head, at);
        let [word] = self.words(of, slot, at, 12);
        let part = self.by(Op::ShiftRight, word, 21);
        let part = self.by(Op::ShiftLeft, part, 4);
        let [high, low] = self.words(of, slot, part, 12);
        let low = self.by(Op::And, low, 0xFFFF);
        let high = self.by(Op::ShiftLeft, high, 2);
        let high = self.by(Op::And, high, 0x1_0000);
        let start = self.word(Op::Or, low, high);
        let start = self.by(Op::ShiftLeft, start, 1);
        let start = self.word(Op::IntAdd, list, start);
        [0, 7, 14].map(|bit| {
            let own = self.by(Op::ShiftRight, word, bit);
            let own = self.by(Op::And, own, 0x7F);
            let own = self.by(Op::ShiftLeft, own, 1);
            let at = self.word(Op::IntAdd, start, own);
            // The list starts 12 bytes behind `start`, whole words all of them.
            let whole = self.by(Op::And, at, !3);
            let [pair] = self.words(of, slot, whole, 12);
            let half = self.by(Op::And, at, 2);
            let half = self.by(Op::ShiftLeft, half, 3);
            let index = self.word(Op::ShiftRight, pair, half);
            self.by(Op::And, index, 0xFFFF)
        })
    }
}
