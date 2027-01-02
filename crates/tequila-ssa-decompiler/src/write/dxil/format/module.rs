//! The LLVM 3.7 module under construction.
//!
//! Blocks are begun in the order they are written, and an instruction goes to
//! the block begun last. So the instructions of the whole program are one flat
//! list in stream order, a block is a range of it, and operands live in one
//! pool: no allocation per instruction, and [`Module::clear`] keeps the memory
//! for the next program.

use crate::hash::Map;

/// A type of the module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Ty(pub(super) u32);

/// The type of what does not exist. No module is written with it.
const NO_TYPE: Ty = Ty(u32::MAX);

/// A basic block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Block(pub(super) u32);

/// A metadata node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Md(pub(super) u32);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum TypeDef {
    Void,
    Int(u32),
    Half,
    Float,
    Double,
    Ptr(Ty, u32),
    Struct(Option<String>, Vec<Ty>),
    Array(u32, Ty),
    Func(Ty, Vec<Ty>),
}

/// A value of the module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum V {
    Global(u32),
    Func(u32),
    Const(u32),
    Inst(u32),
}

pub(super) struct Global {
    pub name: String,
    pub ty: Ty,
    pub ptr: Ty,
    pub space: u32,
    /// What a constant array holds.
    pub holds: Option<V>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Const {
    Int(i64),
    /// The bits of a half, a float or a double.
    Float(u64),
    Undef,
    Aggregate(Vec<u32>),
}

/// The numbers are LLVM's own codes, here and in the enumerations below.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Bin {
    Add = 0,
    Sub = 1,
    Mul = 2,
    UDiv = 3,
    /// Signed for integers, the one division of floats.
    SDiv = 4,
    URem = 5,
    SRem = 6,
    Shl = 7,
    LShr = 8,
    AShr = 9,
    And = 10,
    Or = 11,
    Xor = 12,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cast {
    Trunc = 0,
    ZExt = 1,
    SExt = 2,
    FpToUi = 3,
    FpToSi = 4,
    UiToFp = 5,
    SiToFp = 6,
    FpTrunc = 7,
    FpExt = 8,
    Bitcast = 11,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rmw {
    Xchg = 0,
    Add = 1,
    Sub = 2,
    And = 3,
    Or = 5,
    Xor = 6,
    Max = 7,
    Min = 8,
    UMax = 9,
    UMin = 10,
}

/// Compare predicates. An `O` compare of floats is false for a NaN, a `U` one
/// is true.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pred {
    Oeq = 1,
    Ogt = 2,
    Oge = 3,
    Olt = 4,
    Ole = 5,
    One = 6,
    Ord = 7,
    Uno = 8,
    Ueq = 9,
    Ugt = 10,
    Uge = 11,
    Ult = 12,
    Ule = 13,
    Une = 14,
    Eq = 32,
    Ne = 33,
    IUgt = 34,
    IUge = 35,
    IUlt = 36,
    IUle = 37,
    Sgt = 38,
    Sge = 39,
    Slt = 40,
    Sle = 41,
}

/// Operands in the pool of the module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Range {
    pub start: u32,
    pub len: u32,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Op {
    Bin(Bin, V, V),
    Cast(Cast, V),
    Cmp(Pred, V, V),
    Select(V, V, V),
    Extract(V, u32),
    Call(u32, Range),
    /// Pairs in [`Module::edges`].
    Phi(Range),
    /// The array type, the pointer to it, the index of the element.
    Element(Ty, V, V),
    Load(V),
    Store(V, V),
    Alloca(Ty, V),
    AtomicRmw(Rmw, V, V),
    CmpXchg(V, V, V),
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Inst {
    pub ty: Ty,
    pub op: Op,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Term {
    Br(Block),
    CondBr(V, Block, Block),
    Ret,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct BlockDef {
    /// Its instructions; `None` before it is begun.
    pub start: Option<u32>,
    pub end: u32,
    pub term: Option<Term>,
}

/// What a call may do, as an attribute group of the module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Attr {
    ReadNone = 1,
    NoUnwind = 2,
    ReadOnly = 3,
    NoDuplicate = 4,
}

pub(super) struct Func {
    pub name: String,
    pub ty: Ty,
    /// `None` for the entry point, the one function with a body.
    pub attr: Option<Attr>,
}

pub(super) enum MdDef {
    Str(String),
    Value(Ty, V),
    Node(Vec<Option<Md>>),
}

#[derive(Default)]
pub(crate) struct Module {
    pub(super) types: Vec<TypeDef>,
    type_ids: Map<TypeDef, u32>,
    pub(super) consts: Vec<(Ty, Const)>,
    const_ids: Map<(Ty, Const), u32>,
    pub(super) globals: Vec<Global>,
    pub(super) funcs: Vec<Func>,
    func_ids: Map<String, u32>,
    pub(super) insts: Vec<Inst>,
    pub(super) args: Vec<V>,
    pub(super) edges: Vec<(V, Block)>,
    pub(super) blocks: Vec<BlockDef>,
    /// The blocks in the order they were begun.
    pub(super) order: Vec<Block>,
    pub(super) mds: Vec<MdDef>,
    pub(super) named: Vec<(&'static str, Vec<Md>)>,
    /// The first index of every element address.
    pub(super) zero: Option<V>,
}

impl Module {
    /// Empty, with the memory of the last program.
    pub fn clear(&mut self) {
        self.types.clear();
        self.type_ids.clear();
        self.consts.clear();
        self.const_ids.clear();
        self.globals.clear();
        self.funcs.clear();
        self.func_ids.clear();
        self.insts.clear();
        self.args.clear();
        self.edges.clear();
        self.blocks.clear();
        self.order.clear();
        self.mds.clear();
        self.named.clear();
        self.zero = None;
    }

    fn ty(&mut self, def: TypeDef) -> Ty {
        if let Some(&t) = self.type_ids.get(&def) {
            return Ty(t);
        }
        let t = self.types.len() as u32;
        self.types.push(def.clone());
        self.type_ids.insert(def, t);
        Ty(t)
    }

    pub fn void(&mut self) -> Ty {
        self.ty(TypeDef::Void)
    }

    pub fn int(&mut self, bits: u32) -> Ty {
        self.ty(TypeDef::Int(bits))
    }

    pub fn half(&mut self) -> Ty {
        self.ty(TypeDef::Half)
    }

    pub fn float(&mut self) -> Ty {
        self.ty(TypeDef::Float)
    }

    pub fn double(&mut self) -> Ty {
        self.ty(TypeDef::Double)
    }

    /// Some value has 16 bits.
    pub fn has_short_types(&self) -> bool {
        self.type_ids.contains_key(&TypeDef::Half) || self.type_ids.contains_key(&TypeDef::Int(16))
    }

    pub fn ptr(&mut self, to: Ty, space: u32) -> Ty {
        self.ty(TypeDef::Ptr(to, space))
    }

    pub fn array(&mut self, n: u32, of: Ty) -> Ty {
        self.ty(TypeDef::Array(n, of))
    }

    pub fn named_struct(&mut self, name: &str, fields: Vec<Ty>) -> Ty {
        self.ty(TypeDef::Struct(Some(name.into()), fields))
    }

    pub(super) fn is_void(&self, t: Ty) -> bool {
        self.def(t) == Some(&TypeDef::Void)
    }

    fn constant(&mut self, ty: Ty, c: Const) -> V {
        let key = (ty, c);
        if let Some(&i) = self.const_ids.get(&key) {
            return V::Const(i);
        }
        let i = self.consts.len() as u32;
        self.consts.push(key.clone());
        self.const_ids.insert(key, i);
        V::Const(i)
    }

    pub fn int_const(&mut self, ty: Ty, v: i64) -> V {
        self.constant(ty, Const::Int(v))
    }

    pub fn i32(&mut self, v: u32) -> V {
        let t = self.int(32);
        self.int_const(t, i64::from(v as i32))
    }

    pub fn i8(&mut self, v: u8) -> V {
        let t = self.int(8);
        self.int_const(t, i64::from(v as i8))
    }

    pub fn bool(&mut self, v: bool) -> V {
        let t = self.int(1);
        self.int_const(t, -i64::from(v))
    }

    /// A float constant by its bits; `ty` is a half, a float or a double.
    pub fn float_const(&mut self, ty: Ty, bits: u64) -> V {
        self.constant(ty, Const::Float(bits))
    }

    pub fn undef(&mut self, ty: Ty) -> V {
        self.constant(ty, Const::Undef)
    }

    /// A constant record. The fields are constants by construction: only the
    /// writer's own tables make one.
    pub fn aggregate(&mut self, ty: Ty, fields: &[V]) -> V {
        let ids = fields
            .iter()
            .map(|f| match f {
                V::Const(i) => *i,
                other => unreachable!("{other:?} in a constant record"),
            })
            .collect();
        self.constant(ty, Const::Aggregate(ids))
    }

    /// The function `name`, declared on first use. The type of a pointer to it
    /// is made too: a call names it.
    pub fn function(&mut self, name: &str, ret: Ty, params: &[Ty], attr: Option<Attr>) -> V {
        if let Some(&i) = self.func_ids.get(name) {
            return V::Func(i);
        }
        let ty = self.ty(TypeDef::Func(ret, params.to_vec()));
        self.ptr(ty, 0);
        let i = self.funcs.len() as u32;
        self.funcs.push(Func { name: name.into(), ty, attr });
        self.func_ids.insert(name.into(), i);
        V::Func(i)
    }

    /// The function `name` where it is declared already.
    pub fn known_function(&self, name: &str) -> Option<V> {
        self.func_ids.get(name).map(|&i| V::Func(i))
    }

    pub fn global(&mut self, name: &str, ty: Ty, space: u32) -> V {
        let ptr = self.ptr(ty, space);
        self.globals.push(Global { name: name.into(), ty, ptr, space, holds: None });
        V::Global(self.globals.len() as u32 - 1)
    }

    /// An array that is only read, with the constants `of` in it.
    pub fn constant_array(&mut self, name: &str, each: Ty, of: &[V]) -> V {
        let ty = self.array(of.len() as u32, each);
        let holds = Some(self.aggregate(ty, of));
        let ptr = self.ptr(ty, 0);
        self.globals.push(Global { name: name.into(), ty, ptr, space: 0, holds });
        V::Global(self.globals.len() as u32 - 1)
    }

    /// The type of `v`; [`NO_TYPE`] for an id this module never gave, which
    /// [`Self::verify`] refuses where it is used.
    pub fn type_of(&self, v: V) -> Ty {
        self.known(v).unwrap_or(NO_TYPE)
    }

    pub(super) fn known(&self, v: V) -> Option<Ty> {
        match v {
            V::Global(i) => self.globals.get(i as usize).map(|g| g.ptr),
            V::Const(i) => self.consts.get(i as usize).map(|c| c.0),
            V::Inst(i) => self.insts.get(i as usize).map(|i| i.ty),
            V::Func(i) => {
                let of = TypeDef::Ptr(self.funcs.get(i as usize)?.ty, 0);
                self.type_ids.get(&of).map(|&t| Ty(t))
            }
        }
    }

    /// What `t` is; nothing for [`NO_TYPE`].
    pub(super) fn def(&self, t: Ty) -> Option<&TypeDef> {
        self.types.get(t.0 as usize)
    }

    /// Of one type, as far as both have one.
    fn alike(&self, a: V, b: V) -> bool {
        let (a, b) = (self.type_of(a), self.type_of(b));
        a == b || a == NO_TYPE || b == NO_TYPE
    }

    /// A block nobody has written to; [`Self::begin`] opens it.
    pub fn new_block(&mut self) -> Block {
        self.blocks.push(BlockDef::default());
        Block(self.blocks.len() as u32 - 1)
    }

    /// Opens `block`: what follows is written to it. The block before must
    /// have its end.
    pub fn begin(&mut self, block: Block) {
        debug_assert!(self.order.last().is_none_or(|b| self.blocks[b.0 as usize].term.is_some()));
        debug_assert!(self.blocks[block.0 as usize].start.is_none());
        self.blocks[block.0 as usize].start = Some(self.insts.len() as u32);
        self.order.push(block);
    }

    /// Where the next line comes: lines before it have smaller places.
    pub fn place(&self) -> u32 {
        self.insts.len() as u32
    }

    /// The block that is written to.
    pub fn current(&self) -> Block {
        *self.order.last().expect("a block was begun")
    }

    /// Ends the open block.
    pub fn end(&mut self, term: Term) {
        let end = self.insts.len() as u32;
        let block = self.current();
        let block = &mut self.blocks[block.0 as usize];
        debug_assert!(block.term.is_none());
        (block.end, block.term) = (end, Some(term));
    }

    fn push(&mut self, ty: Ty, op: Op) -> V {
        self.insts.push(Inst { ty, op });
        V::Inst(self.insts.len() as u32 - 1)
    }

    pub fn bin(&mut self, op: Bin, a: V, b: V) -> V {
        debug_assert!(self.alike(a, b));
        let ty = self.type_of(a);
        self.push(ty, Op::Bin(op, a, b))
    }

    pub fn cast(&mut self, op: Cast, v: V, to: Ty) -> V {
        self.push(to, Op::Cast(op, v))
    }

    pub fn cmp(&mut self, pred: Pred, a: V, b: V) -> V {
        debug_assert!(self.alike(a, b));
        let t = self.int(1);
        self.push(t, Op::Cmp(pred, a, b))
    }

    pub fn select(&mut self, c: V, t: V, f: V) -> V {
        debug_assert!(self.alike(t, f));
        let ty = self.type_of(t);
        self.push(ty, Op::Select(c, t, f))
    }

    /// Field `index` of a record a call answered.
    pub fn extract(&mut self, record: V, index: u32) -> V {
        let ty = match self.def(self.type_of(record)) {
            Some(TypeDef::Struct(_, f)) => f[index as usize],
            None => NO_TYPE,
            Some(other) => unreachable!("a field of {other:?}"),
        };
        self.push(ty, Op::Extract(record, index))
    }

    pub fn call(&mut self, f: V, args: &[V]) -> V {
        let V::Func(i) = f else { unreachable!("a call of {f:?}") };
        let TypeDef::Func(ret, _) = self.types[self.funcs[i as usize].ty.0 as usize] else {
            unreachable!("a function without a function type")
        };
        let range = Range { start: self.args.len() as u32, len: args.len() as u32 };
        self.args.extend_from_slice(args);
        self.push(ret, Op::Call(i, range))
    }

    /// A join of the open block, before any other instruction of it. Its ways
    /// in come with [`Self::set_phi`].
    pub fn phi(&mut self, ty: Ty) -> V {
        self.push(ty, Op::Phi(Range { start: 0, len: 0 }))
    }

    pub fn set_phi(&mut self, phi: V, ways: &[(V, Block)]) {
        let V::Inst(i) = phi else { unreachable!("{phi:?} is no join") };
        let start = self.edges.len() as u32;
        self.edges.extend_from_slice(ways);
        let op = &mut self.insts[i as usize].op;
        debug_assert!(matches!(op, Op::Phi(_)));
        *op = Op::Phi(Range { start, len: ways.len() as u32 });
    }

    /// The address of an element of an array in memory.
    pub fn element(&mut self, array: V, index: V) -> V {
        let arr = self.pointee(array);
        let ty = match (self.def(self.type_of(array)), self.def(arr)) {
            (Some(&TypeDef::Ptr(_, space)), Some(&TypeDef::Array(_, elem))) => self.ptr(elem, space),
            (None, _) => NO_TYPE,
            (_, of) => unreachable!("an element of {of:?}"),
        };
        self.zero = Some(self.i32(0));
        self.push(ty, Op::Element(arr, array, index))
    }

    fn pointee(&self, ptr: V) -> Ty {
        match self.def(self.type_of(ptr)) {
            Some(&TypeDef::Ptr(ty, _)) => ty,
            None => NO_TYPE,
            Some(other) => unreachable!("memory behind {other:?}"),
        }
    }

    pub fn load(&mut self, ptr: V) -> V {
        let ty = self.pointee(ptr);
        self.push(ty, Op::Load(ptr))
    }

    pub fn store(&mut self, ptr: V, value: V) {
        let void = self.void();
        self.push(void, Op::Store(ptr, value));
    }

    /// An array in the frame of the function; only in the entry block.
    pub fn alloca(&mut self, ty: Ty) -> V {
        let ptr = self.ptr(ty, 0);
        let one = self.i32(1);
        self.push(ptr, Op::Alloca(ty, one))
    }

    pub fn atomic(&mut self, op: Rmw, ptr: V, value: V) -> V {
        let ty = self.type_of(value);
        self.push(ty, Op::AtomicRmw(op, ptr, value))
    }

    /// The old value of a compare-exchange.
    pub fn cmpxchg(&mut self, ptr: V, expected: V, new: V) -> V {
        let (ty, i1) = (self.type_of(new), self.int(1));
        let pair = self.ty(TypeDef::Struct(None, vec![ty, i1]));
        let r = self.push(pair, Op::CmpXchg(ptr, expected, new));
        self.extract(r, 0)
    }

    pub fn md_str(&mut self, s: &str) -> Md {
        self.mds.push(MdDef::Str(s.into()));
        Md(self.mds.len() as u32 - 1)
    }

    pub fn md_value(&mut self, v: V) -> Md {
        let ty = self.type_of(v);
        self.mds.push(MdDef::Value(ty, v));
        Md(self.mds.len() as u32 - 1)
    }

    pub fn md_i32(&mut self, v: u32) -> Md {
        let v = self.i32(v);
        self.md_value(v)
    }

    pub fn md_node(&mut self, fields: Vec<Option<Md>>) -> Md {
        self.mds.push(MdDef::Node(fields));
        Md(self.mds.len() as u32 - 1)
    }

    pub fn named_md(&mut self, name: &'static str, nodes: Vec<Md>) {
        self.named.push((name, nodes));
    }

    /// The operands of `op`, a join's values included.
    pub(super) fn operands(&self, op: &Op, mut f: impl FnMut(V)) {
        match *op {
            Op::Cast(_, a) | Op::Extract(a, _) | Op::Load(a) | Op::Alloca(_, a) => f(a),
            Op::Bin(_, a, b) | Op::Cmp(_, a, b) | Op::Element(_, a, b) | Op::Store(a, b) | Op::AtomicRmw(_, a, b) => {
                f(a);
                f(b);
            }
            Op::Select(a, b, c) | Op::CmpXchg(a, b, c) => {
                f(a);
                f(b);
                f(c);
            }
            Op::Call(_, r) => self.args[r.range()].iter().copied().for_each(f),
            Op::Phi(r) => self.edges[r.range()].iter().for_each(|e| f(e.0)),
        }
    }
}

impl Range {
    pub fn range(self) -> std::ops::Range<usize> {
        self.start as usize..(self.start + self.len) as usize
    }
}

/// The blocks a block can go on to.
pub(super) fn successors(term: Term) -> impl Iterator<Item = Block> {
    let (a, b) = match term {
        Term::Br(t) => (Some(t), None),
        Term::CondBr(_, t, f) => (Some(t), Some(f)),
        Term::Ret => (None, None),
    };
    a.into_iter().chain(b)
}
