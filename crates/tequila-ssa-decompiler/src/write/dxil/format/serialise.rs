//! A finished module as LLVM 3.7 bitcode.

use super::bitstream::{Bitstream, signed};
use super::module::{Block, Const, MdDef, Module, Op, Term, TypeDef, V};
use super::verify::Fault;

const MODULE: u64 = 8;
const PARAMATTR: u64 = 9;
const PARAMATTR_GROUP: u64 = 10;
const CONSTANTS: u64 = 11;
const FUNCTION: u64 = 12;
const VALUE_SYMTAB: u64 = 14;
const METADATA: u64 = 15;
const TYPES: u64 = 17;

/// The attribute group of the entry point, behind those of [`super::module::Attr`].
const ENTRY: u64 = 5;

/// What the entry point says of itself. The console's MODE word flushes 32-bit
/// denormals in every program; unsaid, D3D12 leaves the choice to the driver.
const ENTRY_SAYS: [(&str, &str); 1] = [("fp32-denorm-mode", "ftz")];
/// The same for a program whose wave operations count helper lanes.
const COUNTS_HELPERS: &str = "waveops-include-helper-lanes";

/// How wide each type is in memory. Values of 16 bits that are no hint take 16
/// bits there, and the module says so: a reader that sizes group memory by this
/// line takes an array of halves for twice its bytes under the other one.
const LAYOUT: &str = "e-m:e-p:32:32-i1:32-i8:32-i16:32-i32:32-i64:64-f16:32-f32:32-f64:64-n8:16:32:64";
const LAYOUT_SHORT: &str = "e-m:e-p:32:32-i1:32-i8:8-i16:16-i32:32-i64:64-f16:16-f32:32-f64:64-n8:16:32:64";

fn chars(s: &str) -> Vec<u64> {
    s.bytes().map(u64::from).collect()
}

impl Module {
    /// The bitcode, or the fault that would make it unreadable.
    /// `count_helpers`: the wave operations count helper lanes (shader model
    /// 6.7).
    pub fn serialise(&self, count_helpers: bool) -> Result<Vec<u8>, Fault> {
        self.verify()?;
        let mut w = Bitstream::default();
        w.magic();
        w.enter(MODULE, 3);
        w.record(1, &[1]);
        attributes(&mut w, count_helpers);
        self.types_block(&mut w);
        w.record(2, &chars("dxil-ms-dx"));
        w.record(3, &chars(if self.has_short_types() { LAYOUT_SHORT } else { LAYOUT }));
        for g in &self.globals {
            // The type is said; what it holds, one up; external or internal
            // linkage; align 4.
            let (constant, holds, linkage) = match g.holds {
                Some(v) => (1, u64::from(self.absolute(&[], v)) + 1, 3),
                None => (0, 0, 0),
            };
            w.record(7, &[u64::from(g.ty.0), u64::from(g.space) << 2 | 2 | constant, holds, linkage, 3, 0]);
        }
        for f in &self.funcs {
            let mut r = [0; 14];
            r[0] = u64::from(f.ty.0);
            r[2] = u64::from(f.attr.is_some());
            r[4] = f.attr.map_or(ENTRY, |a| a as u64);
            w.record(8, &r);
        }
        self.constants_block(&mut w);
        let ids = self.ids();
        self.metadata_blocks(&mut w, &ids);
        w.enter(VALUE_SYMTAB, 4);
        let names = self.globals.iter().map(|g| &g.name).chain(self.funcs.iter().map(|f| &f.name));
        for (i, name) in names.enumerate() {
            let mut r = vec![i as u64];
            r.extend(chars(name));
            w.record(1, &r);
        }
        w.exit();
        self.function_block(&mut w, &ids);
        w.exit();
        Ok(w.finish())
    }

    fn types_block(&self, w: &mut Bitstream) {
        w.enter(TYPES, 4);
        w.record(1, &[self.types.len() as u64]);
        for t in &self.types {
            match t {
                TypeDef::Void => w.record(2, &[]),
                TypeDef::Float => w.record(3, &[]),
                TypeDef::Double => w.record(4, &[]),
                TypeDef::Half => w.record(10, &[]),
                TypeDef::Int(bits) => w.record(7, &[u64::from(*bits)]),
                TypeDef::Ptr(to, space) => w.record(8, &[u64::from(to.0), u64::from(*space)]),
                TypeDef::Array(n, of) => w.record(11, &[u64::from(*n), u64::from(of.0)]),
                TypeDef::Struct(name, fields) => {
                    let r: Vec<u64> = std::iter::once(0).chain(fields.iter().map(|f| u64::from(f.0))).collect();
                    if let Some(name) = name {
                        w.record(19, &chars(name));
                    }
                    w.record(if name.is_some() { 20 } else { 18 }, &r);
                }
                TypeDef::Func(ret, params) => {
                    let r: Vec<u64> = [0, u64::from(ret.0)].into_iter().chain(params.iter().map(|p| u64::from(p.0))).collect();
                    w.record(21, &r);
                }
            }
        }
        w.exit();
    }

    fn first_const(&self) -> u32 {
        (self.globals.len() + self.funcs.len()) as u32
    }

    fn constants_block(&self, w: &mut Bitstream) {
        w.enter(CONSTANTS, 4);
        let first = self.first_const();
        let mut current = None;
        for (ty, c) in &self.consts {
            if current != Some(*ty) {
                w.record(1, &[u64::from(ty.0)]);
                current = Some(*ty);
            }
            match c {
                Const::Undef => w.record(3, &[]),
                Const::Int(v) => w.record(4, &[signed(*v)]),
                Const::Float(bits) => w.record(6, &[*bits]),
                Const::Aggregate(ids) => {
                    let r: Vec<u64> = ids.iter().map(|&i| u64::from(first + i)).collect();
                    w.record(7, &r);
                }
            }
        }
        w.exit();
    }

    /// The number of each instruction's value; `u32::MAX` for one without, and
    /// for one in a block that was taken out.
    fn ids(&self) -> Vec<u32> {
        let mut next = self.first_const() + self.consts.len() as u32;
        let mut ids = vec![u32::MAX; self.insts.len()];
        for i in self.order.iter().flat_map(|&b| self.lines(b)) {
            if !self.is_void(self.insts[i].ty) {
                ids[i] = next;
                next += 1;
            }
        }
        ids
    }

    fn absolute(&self, ids: &[u32], v: V) -> u32 {
        match v {
            V::Global(i) => i,
            V::Func(i) => self.globals.len() as u32 + i,
            V::Const(i) => self.first_const() + i,
            V::Inst(i) => ids[i as usize],
        }
    }

    fn metadata_blocks(&self, w: &mut Bitstream, ids: &[u32]) {
        w.enter(METADATA, 3);
        for m in &self.mds {
            match m {
                MdDef::Str(s) => w.record(1, &chars(s)),
                MdDef::Value(ty, v) => w.record(2, &[u64::from(ty.0), u64::from(self.absolute(ids, *v))]),
                MdDef::Node(fields) => {
                    let r: Vec<u64> = fields.iter().map(|f| f.map_or(0, |m| u64::from(m.0) + 1)).collect();
                    w.record(3, &r);
                }
            }
        }
        for (name, nodes) in &self.named {
            w.record(4, &chars(name));
            let r: Vec<u64> = nodes.iter().map(|m| u64::from(m.0)).collect();
            w.record(10, &r);
        }
        w.exit();
        // The kinds LLVM 3.7 numbers itself.
        w.enter(METADATA, 3);
        let kinds = [
            "dbg",
            "tbaa",
            "prof",
            "fpmath",
            "range",
            "tbaa.struct",
            "invariant.load",
            "alias.scope",
            "noalias",
            "nontemporal",
            "llvm.mem.parallel_loop_access",
            "nonnull",
            "dereferenceable",
            "dereferenceable_or_null",
        ];
        for (id, kind) in kinds.into_iter().enumerate() {
            let mut r = vec![id as u64];
            r.extend(chars(kind));
            w.record(6, &r);
        }
        w.exit();
    }

    fn function_block(&self, w: &mut Bitstream, ids: &[u32]) {
        let mut place = vec![0u64; self.blocks.len()];
        for (n, b) in self.order.iter().enumerate() {
            place[b.0 as usize] = n as u64;
        }
        let to = |b: Block| place[b.0 as usize];
        w.enter(FUNCTION, 4);
        w.record(1, &[self.order.len() as u64]);
        let mut next = self.first_const() + self.consts.len() as u32;
        let mut r: Vec<u64> = Vec::new();
        for b in &self.order {
            let block = &self.blocks[b.0 as usize];
            for i in block.start.unwrap_or(block.end)..block.end {
                let inst = &self.insts[i as usize];
                // Operands count back from the instruction's own number.
                let rel = |v: V| u64::from(next - self.absolute(ids, v));
                let ty = u64::from(inst.ty.0);
                match inst.op {
                    Op::Bin(op, a, b) => w.record(2, &[rel(a), rel(b), op as u64]),
                    Op::Cast(op, v) => w.record(3, &[rel(v), ty, op as u64]),
                    Op::Cmp(p, a, b) => w.record(28, &[rel(a), rel(b), p as u64]),
                    Op::Select(c, t, f) => w.record(29, &[rel(t), rel(f), rel(c)]),
                    Op::Extract(a, field) => w.record(26, &[rel(a), u64::from(field)]),
                    Op::Call(f, args) => {
                        r.clear();
                        // The explicit-type flag, then the type.
                        r.extend([0, 1 << 15, u64::from(self.funcs[f as usize].ty.0), rel(V::Func(f))]);
                        r.extend(self.args[args.range()].iter().map(|&a| rel(a)));
                        w.record(34, &r);
                    }
                    Op::Phi(ways) => {
                        r.clear();
                        r.push(ty);
                        for &(v, from) in &self.edges[ways.range()] {
                            r.push(signed(i64::from(next) - i64::from(self.absolute(ids, v))));
                            r.push(to(from));
                        }
                        w.record(16, &r);
                    }
                    Op::Element(of, p, index) => {
                        let zero = self.zero.expect("made with the first element address");
                        w.record(43, &[0, u64::from(of.0), rel(p), rel(zero), rel(index)]);
                    }
                    // Alignment 4, as `log2 + 1`, here and below.
                    Op::Load(p) => w.record(20, &[rel(p), ty, 3, 0]),
                    Op::Store(p, v) => w.record(44, &[rel(p), rel(v), 3, 0]),
                    // The size is an absolute number in 3.7; 64 says that the
                    // type is the array's.
                    Op::Alloca(of, size) => {
                        let count = u64::from(self.absolute(ids, size));
                        w.record(19, &[u64::from(of.0), u64::from(self.type_of(size).0), count, 67]);
                    }
                    // Not volatile, sequentially consistent, cross thread.
                    Op::AtomicRmw(op, p, v) => w.record(38, &[rel(p), rel(v), op as u64, 0, 6, 1]),
                    Op::CmpXchg(p, c, n) => w.record(46, &[rel(p), rel(c), rel(n), 0, 6, 1, 6, 0]),
                }
                if !self.is_void(inst.ty) {
                    next += 1;
                }
            }
            match block.term {
                Some(Term::Br(t)) => w.record(11, &[to(t)]),
                Some(Term::CondBr(c, t, f)) => {
                    w.record(11, &[to(t), to(f), u64::from(next - self.absolute(ids, c))]);
                }
                Some(Term::Ret) | None => w.record(10, &[]),
            }
        }
        w.exit();
    }
}

fn attributes(w: &mut Bitstream, count_helpers: bool) {
    // readnone, nounwind, readonly and noduplicate as LLVM 3.7 numbers them.
    let groups: [&[u64]; 4] = [&[18, 20], &[18], &[18, 21], &[12, 18]];
    w.enter(PARAMATTR_GROUP, 3);
    for (id, kinds) in (1..).zip(groups) {
        let mut r = vec![id, 0xFFFF_FFFF];
        for &k in kinds {
            r.extend([0, k]);
        }
        w.record(3, &r);
    }
    let mut r = vec![ENTRY, 0xFFFF_FFFF];
    for (name, value) in ENTRY_SAYS {
        r.push(4);
        r.extend(chars(name));
        r.push(0);
        r.extend(chars(value));
        r.push(0);
    }
    if count_helpers {
        r.push(3);
        r.extend(chars(COUNTS_HELPERS));
        r.push(0);
    }
    w.record(3, &r);
    w.exit();
    w.enter(PARAMATTR, 3);
    for id in 1..=ENTRY {
        w.record(2, &[id]);
    }
    w.exit();
}
