//! Clean programs by hand, line after line, for tests.

use tequila_ssa_decompiler::clean::*;

pub struct Build {
    pub p: Clean,
    /// The bodies being written, the innermost last.
    open: Vec<Vec<Stmt>>,
    loops: u32,
}

impl Build {
    pub fn new(threads: [u32; 3]) -> Self {
        let p = Clean {
            stage: Stage::Compute { threads },
            interface: Interface::default(),
            wave: 64,
            float: FloatMode::default(),
            helpers: false,
            helpers_count: false,
            root: vec![],
            resources: vec![],
            group_bytes: 0,
            joins: vec![],
            values: vec![],
            accesses: vec![],
            bodies: vec![vec![]],
            main: Body(0),
            routed: 0,
            turned: Default::default(),
        };
        Build { p, open: vec![vec![]], loops: 0 }
    }

    pub fn finish(mut self) -> Clean {
        self.p.bodies[0] = self.open.pop().unwrap();
        assert!(self.open.is_empty());
        self.p
    }

    fn add(&mut self, op: Op, ty: Ty, args: &[Value]) -> Value {
        let mut all = [Value::NONE; 4];
        all[..args.len()].copy_from_slice(args);
        self.p.add(Def { op, ty, args: all, uniform: false, precise: false, place: u32::MAX })
    }

    pub fn line(&mut self, s: Stmt) {
        self.open.last_mut().unwrap().push(s);
    }

    pub fn constant(&mut self, of: Scalar, bits: u32) -> Value {
        self.add(Op::Constant(bits), Ty::one(of), &[])
    }

    pub fn u32(&mut self, k: u32) -> Value {
        self.constant(Scalar::U32, k)
    }

    pub fn f32(&mut self, x: f32) -> Value {
        self.constant(Scalar::F32, x.to_bits())
    }

    pub fn input(&mut self, input: Input, ty: Ty) -> Value {
        self.add(Op::Input(input), ty, &[])
    }

    pub fn make(&mut self, op: Op, ty: Ty, args: &[Value]) -> Value {
        let v = self.add(op, ty, args);
        self.line(Stmt::Let(v));
        v
    }

    /// A line for an operation's effect.
    pub fn effect(&mut self, op: Op) {
        let v = self.add(op, Ty::U32, &[]);
        self.line(Stmt::Do(v));
    }

    /// A line that writes a part of the interface.
    pub fn write(&mut self, op: Op, args: &[Value]) {
        let ty = match op {
            Op::Output(n) | Op::VertexOutput(n) => self.p.interface.outputs[usize::from(n)].ty,
            Op::PrimitiveOutput(n) => self.p.interface.primitives[usize::from(n)].ty,
            _ => Ty::U32,
        };
        let v = self.add(op, ty, args);
        self.line(Stmt::Do(v));
    }

    pub fn less(&mut self, a: Value, b: Value) -> Value {
        self.make(Op::Compare(Compare::UnsignedLt), Ty::BOOL, &[a, b])
    }

    pub fn resource(&mut self, class: Class, shape: Shape, bound: Bound) -> ResourceId {
        let r = Resource { class, shape, element: Element::None, channels: 0, bound, layout: vec![], register: None, ordered: false };
        self.p.resources.push(r);
        ResourceId(self.p.resources.len() as u32 - 1)
    }

    pub fn access(&mut self, on: Option<Binding>, at: Address, what: What, ty: Ty) -> Value {
        self.p.accesses.push(Access { on, at, what, field: None, coherent: false });
        let id = AccessId(self.p.accesses.len() as u32 - 1);
        self.add(Op::Access(id), ty, &[])
    }

    pub fn load(&mut self, on: impl Into<Option<Binding>>, at: Address, ty: Ty) -> Value {
        let v = self.access(on.into(), at, What::Load { mask: (1 << ty.width) - 1, level: None }, ty);
        self.line(Stmt::Let(v));
        v
    }

    pub fn store(&mut self, on: impl Into<Option<Binding>>, at: Address, data: Value) {
        let ty = self.p.ty(data);
        let v = self.access(on.into(), at, What::Store { mask: (1 << ty.width) - 1, data }, ty);
        self.line(Stmt::Do(v));
    }

    /// An atomic on group memory, or on what `on` is; the old value.
    pub fn atomic(&mut self, on: impl Into<Option<Binding>>, at: Address, op: Atomic, data: Value, against: Option<Value>) -> Value {
        let v = self.access(on.into(), at, What::Atomic { op, data, against }, self.p.ty(data));
        self.line(Stmt::Let(v));
        v
    }

    /// A join that holds `v` from here on.
    pub fn join(&mut self, v: Value) -> Join {
        self.p.joins.push(self.p.ty(v));
        let j = Join(self.p.joins.len() as u32 - 1);
        self.line(Stmt::Set(j, v));
        j
    }

    pub fn read(&mut self, j: Join) -> Value {
        self.make(Op::Join(j), self.p.joins[j.0 as usize], &[])
    }

    fn body(&mut self, f: impl FnOnce(&mut Self)) -> Body {
        self.open.push(vec![]);
        f(self);
        let lines = self.open.pop().unwrap();
        self.p.bodies.push(lines);
        Body(self.p.bodies.len() as u32 - 1)
    }

    pub fn choose(&mut self, when: Value, then: impl FnOnce(&mut Self), other: impl FnOnce(&mut Self)) {
        let then = self.body(then);
        let other = self.body(other);
        self.line(Stmt::If { when, then, other });
    }

    pub fn turns(&mut self, f: impl FnOnce(&mut Self, Loop)) {
        let name = Loop(self.loops);
        self.loops += 1;
        let body = self.body(|b| f(b, name));
        self.line(Stmt::Loop { name, body });
    }
}

/// The one descriptor of a resource.
pub fn whole(resource: ResourceId) -> Binding {
    Binding { resource, index: None, per_lane: false }
}

pub fn bytes(value: impl Into<Option<Value>>, fixed: u32) -> Address {
    Address::Bytes(Offset { value: value.into(), fixed })
}

/// Bytes from the start of the table of root slot 1, by its entry.
pub fn entry(n: u32) -> Bound {
    Bound::Table { slot: 1, dword: 8 * n, count: None }
}

/// For each of the first threads a sum over its elements, scaled and written:
/// root constants, a constant view read at fixed and at computed places,
/// structured elements that may start off 16 bytes, a raw buffer behind a root
/// address, an `if` with both arms, a loop with its exit at the top, a product
/// where zero wins.
pub fn sums() -> Clean {
    let mut b = Build::new([8, 8, 1]);
    let constants = b.resource(Class::Constants, Shape::Bytes, entry(0));
    let elements = b.resource(Class::Read, Shape::Structured { stride: 20 }, entry(1));
    let out = b.resource(Class::Write, Shape::Bytes, entry(2));
    let weights = b.resource(Class::Read, Shape::Bytes, Bound::Root { slot: 2 });
    let thread = b.input(Input::DispatchThread(0), Ty::U32);
    let threads = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32);
    let each = b.input(Input::RootConstant { slot: 0, word: 1 }, Ty::U32);
    let scale = b.input(Input::RootConstant { slot: 0, word: 5 }, Ty::F32);
    let (zero, one, four, sixteen, low) = (b.u32(0), b.u32(1), b.u32(4), b.u32(16), b.u32(3));
    let nothing = b.f32(0.0);
    let to = b.make(Op::IntMul, Ty::U32, &[thread, sixteen]);
    let inside = b.less(thread, threads);
    b.choose(
        inside,
        |b| {
            let sum = b.join(nothing);
            let n = b.join(zero);
            b.turns(|b, name| {
                let k = b.read(n);
                let more = b.less(k, each);
                let done = b.make(Op::BoolNot, Ty::BOOL, &[more]);
                b.choose(done, |b| b.line(Stmt::Break(name)), |_| {});
                let first = b.make(Op::IntMul, Ty::U32, &[thread, each]);
                let index = b.make(Op::IntAdd, Ty::U32, &[first, k]);
                let byte = Offset { value: None, fixed: 4 };
                let pair = b.load(whole(elements), Address::Element { index, byte }, Ty::of(Scalar::F32, 2));
                let (x, y) = (b.make(Op::Part(0), Ty::F32, &[pair]), b.make(Op::Part(1), Ty::F32, &[pair]));
                let at = b.make(Op::IntMul, Ty::U32, &[k, four]);
                let weight = b.load(whole(weights), bytes(at, 8), Ty::F32);
                let y = b.make(Op::FloatMulZero, Ty::F32, &[y, weight]);
                let held = b.read(sum);
                let held = b.make(Op::MulAdd, Ty::F32, &[x, y, held]);
                b.line(Stmt::Set(sum, held));
                let next = b.make(Op::IntAdd, Ty::U32, &[k, one]);
                b.line(Stmt::Set(n, next));
            });
            let sum = b.read(sum);
            let row = b.make(Op::And, Ty::U32, &[thread, low]);
            let row = b.make(Op::ShiftLeft, Ty::U32, &[row, four]);
            let color = b.load(whole(constants), bytes(row, 16), Ty::of(Scalar::F32, 4));
            let word = b.make(Op::ShiftLeft, Ty::U32, &[thread, low]);
            let two = b.load(whole(constants), bytes(word, 4), Ty::of(Scalar::F32, 2));
            let two = b.make(Op::Part(1), Ty::F32, &[two]);
            let bias = b.load(whole(constants), bytes(None, 8), Ty::F32);
            let bias = b.make(Op::FloatNeg, Ty::F32, &[bias]);
            let sum = b.make(Op::MulAdd, Ty::F32, &[sum, two, bias]);
            let sum = b.make(Op::FloatMul, Ty::F32, &[sum, scale]);
            let sum = b.make(Op::Vector, Ty::of(Scalar::F32, 4), &[sum; 4]);
            let color = b.make(Op::FloatMul, Ty::of(Scalar::F32, 4), &[color, sum]);
            b.store(whole(out), bytes(to, 0), color);
        },
        |b| {
            let none = b.make(Op::Vector, Ty::of(Scalar::U32, 4), &[zero; 4]);
            b.store(whole(out), bytes(to, 0), none);
        },
    );
    b.finish()
}

/// A program of one thread with an output and a buffer to read.
pub fn begin() -> (Build, ResourceId, ResourceId) {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
    let list = b.resource(Class::Read, Shape::Bytes, Bound::Heap);
    (b, out, list)
}

/// A walk from entry 0 to an entry whose link is all ones; The list has a
/// link in every second word. The turn's link is tested before the next is read, or
/// after.
pub fn walk(test_first: bool, bound: Bound) -> Clean {
    let (mut b, out, list) = begin();
    b.p.resources[list.0 as usize].bound = bound;
    let (zero, one, end, eight) = (b.u32(0), b.u32(1), b.u32(u32::MAX), b.u32(8));
    let at = b.join(zero);
    let sum = b.join(zero);
    b.turns(|b, name| {
        let test = |b: &mut Build| {
            let k = b.read(at);
            let last = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[k, end]);
            b.choose(last, |b| b.line(Stmt::Break(name)), |_| {});
        };
        if test_first {
            test(b);
        }
        let k = b.read(at);
        let byte = b.make(Op::IntMul, Ty::U32, &[k, eight]);
        let next = b.load(whole(list), bytes(byte, 0), Ty::U32);
        b.line(Stmt::Set(at, next));
        let s = b.read(sum);
        let s = b.make(Op::IntAdd, Ty::U32, &[s, one]);
        b.line(Stmt::Set(sum, s));
        if !test_first {
            test(b);
        }
    });
    let s = b.read(sum);
    b.store(whole(out), bytes(None, 0), s);
    b.finish()
}
