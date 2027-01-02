//! The proof that a module is valid SSA and that each operand has the type its
//! line takes, before a byte of it is written.
//!
//! The driver's reader answers a bad module with a crash or with nothing. A
//! fault here is an error of this crate, and it has a name.

use super::module::{Bin, Block, BlockDef, Cast, Const, Inst, Module, Op, Pred, Rmw, Term, Ty, TypeDef, V, successors};

/// What is wrong, and where.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Fault {
    pub what: &'static str,
    pub block: u32,
    pub inst: Option<u32>,
}

const NONE: u32 = u32::MAX;
const NOBODY: &str = "a value nobody made";

// What is wrong with a type. The rules are LLVM's own for the instructions of
// the module, those its reader and its verifier hold a line to.
const TWO_TYPES: &str = "two operands of different types";
const NOT_ITS_TYPE: &str = "an operation on a type it does not take";
const NOT_ITS_RESULT: &str = "a result of another type than the operands make";
const NO_CONVERSION: &str = "a conversion between types it is not for";
const NO_CONDITION: &str = "a condition that is no single bit";
const NO_FIELD: &str = "a field of what has none, or not this one";
const OTHER_CALL: &str = "a call with other operands than the function takes";
const OTHER_JOIN: &str = "a join of a value of another type";
const OTHER_MEMORY: &str = "an access that does not fit the memory behind its pointer";
const OTHER_CONSTANT: &str = "a constant of another type than its own";

/// The block graph as places in the stream.
struct Graph {
    /// The place of each block, [`NONE`] where it was never begun.
    at: Vec<u32>,
    preds: Vec<Vec<u32>>,
    /// The immediate dominator, by place; [`NONE`] where nothing leads.
    idom: Vec<u32>,
}

impl Module {
    /// Every branch goes to a block that was written, every operand exists and
    /// sees its definition and has the type its line takes, every join has one
    /// value for each way in, and joins stand first in their block.
    pub(super) fn verify(&self) -> Result<(), Fault> {
        let graph = self.graph()?;
        // The place of the block of each instruction.
        let mut home = vec![NONE; self.insts.len()];
        for (place, &b) in self.order.iter().enumerate() {
            home[range(&self.blocks[b.0 as usize])].fill(place as u32);
        }
        for (place, &b) in self.order.iter().enumerate() {
            let def = &self.blocks[b.0 as usize];
            let fault = |what, inst| Fault { what, block: b.0, inst };
            // A use at instruction `at` (the number of instructions at a
            // block's end) of a value that is not a join's.
            let seen = |v: V, at: usize, inst| match v {
                _ if self.known(v).is_none() => Err(fault(NOBODY, inst)),
                V::Inst(d) if self.is_void(self.insts[d as usize].ty) => Err(fault("a void value used", inst)),
                V::Inst(d) if d as usize >= at => Err(fault("a value used before its definition", inst)),
                V::Inst(d) if !graph.dominates(home[d as usize], place as u32) => {
                    Err(fault("a value used where its definition does not reach", inst))
                }
                _ => Ok(()),
            };
            let mut joins = true;
            for i in range(def) {
                let inst = Some(i as u32);
                let op = &self.insts[i].op;
                if let Op::Phi(ways) = op {
                    if !joins {
                        return Err(fault("a join behind another instruction", inst));
                    }
                    let ways = &self.edges[ways.range()];
                    if ways.len() != graph.preds[place].len() {
                        return Err(fault("a join without one value for each way in", inst));
                    }
                    for &(v, from) in ways {
                        if self.known(v).is_none() {
                            return Err(fault(NOBODY, inst));
                        }
                        let from = graph.at[from.0 as usize];
                        if !graph.preds[place].contains(&from) {
                            return Err(fault("a join of a way that does not lead here", inst));
                        }
                        if let V::Inst(d) = v
                            && !graph.dominates(home[d as usize], from)
                        {
                            return Err(fault("a join of a value that does not reach its way in", inst));
                        }
                        if self.known(v) != Some(self.insts[i].ty) {
                            return Err(fault(OTHER_JOIN, inst));
                        }
                    }
                    continue;
                }
                joins = false;
                let mut result = Ok(());
                self.operands(op, |v| result = result.and_then(|()| seen(v, i, inst)));
                result?;
                self.typed(&self.insts[i]).map_err(|what| fault(what, inst))?;
            }
            if let Some(Term::CondBr(c, ..)) = def.term {
                seen(c, def.end as usize, None)?;
                if self.of(c) != Some(&TypeDef::Int(1)) {
                    return Err(fault(NO_CONDITION, None));
                }
            }
        }
        Ok(())
    }

    /// The type of `v`, which some line made.
    fn of(&self, v: V) -> Option<&TypeDef> {
        self.known(v).and_then(|t| self.def(t))
    }

    /// Whether the operands of a line that is no join have the types it takes,
    /// and its result the one they make. A type is in the module once, so two
    /// are the same if their numbers are.
    fn typed(&self, inst: &Inst) -> Result<(), &'static str> {
        let ty = |v: V| self.known(v);
        let whole = |v: V| matches!(self.of(v), Some(TypeDef::Int(_)));
        let real = |v: V| self.of(v).and_then(digits).is_some();
        let held = |right: bool, what| if right { Ok(()) } else { Err(what) };
        // A constant is a value of the type it is written under.
        let constant = |v: V| match v {
            V::Const(n) => match self.consts[n as usize].1 {
                Const::Int(_) => whole(v),
                Const::Float(_) => real(v),
                Const::Undef | Const::Aggregate(_) => true,
            },
            _ => true,
        };
        let mut result = Ok(());
        self.operands(&inst.op, |v| result = result.and_then(|()| held(constant(v), OTHER_CONSTANT)));
        result?;
        let behind = |ptr: V| match self.of(ptr) {
            Some(&TypeDef::Ptr(to, _)) => Some(to),
            _ => None,
        };
        let gives = |t: Option<Ty>| held(t == Some(inst.ty), NOT_ITS_RESULT);
        match inst.op {
            Op::Bin(op, a, b) => {
                held(ty(a) == ty(b), TWO_TYPES)?;
                let floats = matches!(op, Bin::Add | Bin::Sub | Bin::Mul | Bin::SDiv | Bin::SRem);
                held(whole(a) || floats && real(a), NOT_ITS_TYPE)?;
                gives(ty(a))
            }
            Op::Cast(op, v) => held(self.of(v).zip(self.def(inst.ty)).is_some_and(|(from, to)| casts(op, from, to)), NO_CONVERSION),
            Op::Cmp(how, a, b) => {
                held(ty(a) == ty(b), TWO_TYPES)?;
                held(if (how as u32) < Pred::Eq as u32 { real(a) } else { whole(a) }, NOT_ITS_TYPE)?;
                held(self.def(inst.ty) == Some(&TypeDef::Int(1)), NOT_ITS_RESULT)
            }
            Op::Select(c, t, f) => {
                held(self.of(c) == Some(&TypeDef::Int(1)), NO_CONDITION)?;
                held(ty(t) == ty(f), TWO_TYPES)?;
                gives(ty(t))
            }
            Op::Extract(record, field) => match self.of(record) {
                Some(TypeDef::Struct(_, fields)) if (field as usize) < fields.len() => gives(Some(fields[field as usize])),
                _ => Err(NO_FIELD),
            },
            Op::Call(f, args) => {
                let Some(TypeDef::Func(ret, params)) = self.def(self.funcs[f as usize].ty) else { return Err(OTHER_CALL) };
                let args = &self.args[args.range()];
                let fit = args.len() == params.len() && args.iter().zip(params).all(|(&a, &p)| ty(a) == Some(p));
                held(fit, OTHER_CALL)?;
                gives(Some(*ret))
            }
            Op::Element(array, ptr, index) => {
                held(behind(ptr) == Some(array) && whole(index), OTHER_MEMORY)?;
                let same = match (self.of(ptr), self.def(array), self.def(inst.ty)) {
                    (Some(TypeDef::Ptr(_, space)), Some(TypeDef::Array(_, each)), Some(TypeDef::Ptr(to, at))) => (each, space) == (to, at),
                    _ => false,
                };
                held(same, NOT_ITS_RESULT)
            }
            Op::Load(ptr) => held(behind(ptr) == Some(inst.ty), OTHER_MEMORY),
            Op::Store(ptr, v) => held(behind(ptr) == ty(v), OTHER_MEMORY),
            Op::Alloca(of, size) => {
                held(whole(size), NOT_ITS_TYPE)?;
                held(self.def(inst.ty) == Some(&TypeDef::Ptr(of, 0)), NOT_ITS_RESULT)
            }
            Op::AtomicRmw(how, ptr, v) => {
                held(behind(ptr) == ty(v), OTHER_MEMORY)?;
                held(whole(v) || how == Rmw::Xchg && real(v), NOT_ITS_TYPE)?;
                gives(ty(v))
            }
            Op::CmpXchg(ptr, old, new) => {
                held(ty(old) == ty(new), TWO_TYPES)?;
                held(behind(ptr) == ty(new), OTHER_MEMORY)?;
                held(whole(new), NOT_ITS_TYPE)?;
                let pair = match self.def(inst.ty) {
                    Some(TypeDef::Struct(None, fields)) => match fields[..] {
                        [first, second] => ty(new) == Some(first) && self.def(second) == Some(&TypeDef::Int(1)),
                        _ => false,
                    },
                    _ => false,
                };
                held(pair, NOT_ITS_RESULT)
            }
            Op::Phi(_) => Ok(()),
        }
    }

    fn graph(&self) -> Result<Graph, Fault> {
        let mut at = vec![NONE; self.blocks.len()];
        for (place, &b) in self.order.iter().enumerate() {
            at[b.0 as usize] = place as u32;
        }
        let mut preds = vec![Vec::new(); self.order.len()];
        for (place, &b) in self.order.iter().enumerate() {
            let Some(term) = self.blocks[b.0 as usize].term else {
                return Err(Fault { what: "a block without an end", block: b.0, inst: None });
            };
            for Block(to) in successors(term) {
                if at[to as usize] == NONE {
                    return Err(Fault { what: "a branch to a block that was never written", block: b.0, inst: None });
                }
                preds[at[to as usize] as usize].push(place as u32);
            }
        }
        let mut graph = Graph { at, preds, idom: vec![NONE; self.order.len()] };
        graph.dominators();
        for (place, &b) in self.order.iter().enumerate() {
            if graph.idom[place] == NONE {
                return Err(Fault { what: "a block nothing leads to", block: b.0, inst: None });
            }
        }
        Ok(graph)
    }
}

/// The bits of a float.
fn digits(t: &TypeDef) -> Option<u32> {
    match t {
        TypeDef::Half => Some(16),
        TypeDef::Float => Some(32),
        TypeDef::Double => Some(64),
        _ => None,
    }
}

/// Whether `op` makes a `to` of a `from`.
fn casts(op: Cast, from: &TypeDef, to: &TypeDef) -> bool {
    let bits = |t: &TypeDef| if let TypeDef::Int(n) = t { Some(*n) } else { None };
    let (whole, real) = ((bits(from), bits(to)), (digits(from), digits(to)));
    match op {
        Cast::Trunc => matches!(whole, (Some(a), Some(b)) if a > b),
        Cast::ZExt | Cast::SExt => matches!(whole, (Some(a), Some(b)) if a < b),
        Cast::FpToUi | Cast::FpToSi => real.0.is_some() && whole.1.is_some(),
        Cast::UiToFp | Cast::SiToFp => whole.0.is_some() && real.1.is_some(),
        Cast::FpTrunc => matches!(real, (Some(a), Some(b)) if a > b),
        Cast::FpExt => matches!(real, (Some(a), Some(b)) if a < b),
        Cast::Bitcast => whole.0.or(real.0).is_some_and(|n| whole.1.or(real.1) == Some(n)),
    }
}

fn range(def: &BlockDef) -> std::ops::Range<usize> {
    def.start.unwrap_or(def.end) as usize..def.end as usize
}

impl Graph {
    /// Cooper, Harvey, Kennedy. The blocks are begun before the blocks they
    /// lead to, jumps back apart, so the stream order serves as the order of
    /// the walk.
    fn dominators(&mut self) {
        let Some(entry) = self.idom.first_mut() else { return };
        *entry = 0;
        let mut changed = true;
        while changed {
            changed = false;
            for b in 1..self.idom.len() {
                let mut new = NONE;
                for &p in &self.preds[b] {
                    if self.idom[p as usize] == NONE {
                        continue;
                    }
                    new = if new == NONE { p } else { self.common(p, new) };
                }
                if new != self.idom[b] {
                    self.idom[b] = new;
                    changed = true;
                }
            }
        }
    }

    fn common(&self, mut a: u32, mut b: u32) -> u32 {
        while a != b {
            if a > b {
                a = self.idom[a as usize];
            } else {
                b = self.idom[b as usize];
            }
        }
        a
    }

    fn dominates(&self, a: u32, mut b: u32) -> bool {
        while b > a {
            b = self.idom[b as usize];
        }
        a == b
    }
}

#[cfg(test)]
#[path = "verify_tests.rs"]
mod tests;
