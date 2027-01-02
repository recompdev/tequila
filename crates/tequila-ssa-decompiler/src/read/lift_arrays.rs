//! One element of an array in registers, by its number: a pick among the
//! registers the number can lead to.

use super::super::arrays;
use super::super::gfx10::Valu;
use super::super::registers::M0;
use crate::range::{low_zeros, top};
use super::*;

impl Lift<'_, '_> {
    pub(super) fn element(&mut self, inst: &Inst, v: &Valu, line: &Line) -> Result<(), Refused> {
        let Some((base, writes)) = arrays::array(inst) else { return self.refuse(inst.name()) };
        let plain = v.sdwa.is_none() && v.dpp.is_none() && (v.neg, v.abs, v.omod, v.clamp) == (0, 0, 0, false);
        if !plain {
            return self.refuse("an element of an array that is changed on the way");
        }
        let at = self.operand(&Operand::Scalar { code: M0, dwords: 1 }, 0, line)?;
        let number = |r: Reg| u32::from(r.0).wrapping_sub(u32::from(Reg::vector(base).0));
        // A row of a matrix is asked for by a multiple of 4: the registers
        // between two such numbers are other values.
        let d = self.d.p.def(at);
        let row = if d.op == Op::FirstLane { d.args[0] } else { at };
        let (most, apart) = (top(&self.d.p, row), low_zeros(&self.d.p, row));
        let never = |r: Reg| number(r) > most || number(r).trailing_zeros() < apart;
        if writes {
            let new = self.operand(&v.src[0], 0, line)?;
            for (r, to) in line.writes.iter().filter(|w| self.is_live(w.1)).copied().collect::<Vec<_>>() {
                let old = line.read(r).map_or(Ok(None), |n| self.filled(n, r))?;
                let made = match (self.known(at), old) {
                    (Some(k), Some(old)) if k != number(r) => old,
                    (None, Some(old)) if never(r) => old,
                    (Some(_), _) | (_, None) => new,
                    (None, Some(old)) => self.pick(at, number(r), new, old),
                };
                self.of[to.0 as usize] = Some(made);
            }
            return Ok(());
        }
        let mut found = None;
        for &(r, n) in line.reads.iter().filter(|r| r.0.is_vector()) {
            if self.known(at).map_or(never(r), |k| k != number(r)) {
                continue;
            }
            let Some(one) = self.filled(n, r)? else { continue };
            found = Some(found.map_or(one, |rest| self.pick(at, number(r), one, rest)));
        }
        let found = found.unwrap_or_else(|| self.define(Op::Undefined, Ty::U32, &[], None));
        if let Some(to) = &v.dst {
            self.result(to, &[found], line);
        }
        Ok(())
    }

    /// Whether nothing reads `n` but the elements of arrays, as what a register
    /// of theirs was: what it was before the array is no element of it.
    pub(super) fn kept_by_arrays(&self, n: Num) -> bool {
        let g = &self.flow.graph;
        let (mut open, mut seen) = (vec![n], HashSet::from_iter([n]));
        while let Some(n) = open.pop() {
            for &b in &g.order {
                for (item, line) in self.flow.nodes[b].items.iter().zip(&g.lines[b]) {
                    let Some(&(r, _)) = line.reads.iter().find(|r| r.1 == n) else { continue };
                    let Item::Line { block, line, .. } = *item else { return false };
                    let inst = &self.blocks[block].insts[line];
                    let Fields::Valu(v) = &inst.fields else { return false };
                    let asked = |op: &Operand| matches!(*op, Operand::Vector { reg, .. } if Reg::vector(reg) == r);
                    if !arrays::array(inst).is_some_and(|(_, writes)| !writes || !v.src.iter().any(asked)) {
                        return false;
                    }
                }
                open.extend(g.phis[b].iter().filter(|p| p.args.contains(&n)).map(|p| p.num).filter(|&p| seen.insert(p)));
            }
        }
        true
    }

    /// What a register holds, if somebody gave it something.
    fn filled(&mut self, n: Num, r: Reg) -> Result<Option<Value>, Refused> {
        let v = self.number(n, r)?;
        Ok((self.d.p.def(v).op != Op::Undefined).then_some(v))
    }

    fn pick(&mut self, at: Value, k: u32, yes: Value, no: Value) -> Value {
        if yes == no {
            return yes;
        }
        let k = self.word(k);
        let here = self.compare(Compare::IntEq, Scalar::U32, at, k);
        self.select(here, yes, no)
    }
}
