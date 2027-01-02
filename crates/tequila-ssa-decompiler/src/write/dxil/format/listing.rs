//! A module as text, for tests that ask what was written. One line for each
//! instruction; `%n` counts all instructions, `bn` the blocks as written.

use super::module::{Const, Module, Op, Term, V};
use std::fmt::Write;

impl Module {
    pub fn listing(&self) -> String {
        let block = |b: super::Block| self.order.iter().position(|&o| o == b).expect("a block that was begun");
        let mut out = String::new();
        for (n, b) in self.order.iter().enumerate() {
            let def = &self.blocks[b.0 as usize];
            writeln!(out, "b{n}:").unwrap();
            for i in def.start.unwrap_or(def.end)..def.end {
                let op = &self.insts[i as usize].op;
                let what = match op {
                    Op::Bin(op, ..) => format!("{op:?}"),
                    Op::Cast(op, _) => format!("{op:?}"),
                    Op::Cmp(how, ..) => format!("Cmp {how:?}"),
                    Op::Select(..) => "Select".into(),
                    Op::Extract(_, field) => format!("Field {field}"),
                    Op::Call(f, _) => self.funcs[*f as usize].name.trim_start_matches("dx.op.").into(),
                    Op::Element(..) => "Element".into(),
                    Op::Load(_) => "Load".into(),
                    Op::Store(..) => "Store".into(),
                    Op::Alloca(..) => "Alloca".into(),
                    Op::AtomicRmw(op, ..) => format!("Atomic {op:?}"),
                    Op::CmpXchg(..) => "CmpXchg".into(),
                    Op::Phi(ways) => {
                        let ways = self.edges[ways.range()].iter();
                        let ways: Vec<String> = ways.map(|&(v, b)| format!("{} b{}", self.show(v), block(b))).collect();
                        writeln!(out, "  %{i} = Phi {}", ways.join(", ")).unwrap();
                        continue;
                    }
                };
                let mut operands = Vec::new();
                self.operands(op, |v| operands.push(self.show(v)));
                writeln!(out, "  %{i} = {what} {}", operands.join(", ")).unwrap();
            }
            match def.term.expect("a block with an end") {
                Term::Br(to) => writeln!(out, "  go b{}", block(to)),
                Term::CondBr(c, a, b) => writeln!(out, "  if {} b{} else b{}", self.show(c), block(a), block(b)),
                Term::Ret => writeln!(out, "  end"),
            }
            .unwrap();
        }
        out
    }

    fn show(&self, v: V) -> String {
        match v {
            V::Global(i) => self.globals[i as usize].name.clone(),
            V::Inst(i) => format!("%{i}"),
            V::Func(i) => self.funcs[i as usize].name.clone(),
            V::Const(i) => match &self.consts[i as usize].1 {
                Const::Int(n) => n.to_string(),
                Const::Float(bits) => format!("f{bits:x}"),
                Const::Undef => "?".into(),
                Const::Aggregate(ids) => {
                    let parts: Vec<String> = ids.iter().map(|&i| self.show(V::Const(i))).collect();
                    format!("({})", parts.join(" "))
                }
            },
        }
    }
}
