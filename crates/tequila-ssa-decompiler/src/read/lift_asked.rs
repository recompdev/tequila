//! What the lines with an effect need, bit by bit: a register can hold half a
//! number beside something that is none, which only matters if it is read.

use super::*;

impl Draft {
    /// Why lines that have an effect, or decide the way, have no value: they
    /// depend on a join or a half without one, or on a value that owes a reason.
    /// What a lane reads of another one asks for nothing by itself: a ray query
    /// leaves such lines of the walk it stands for, whose answer goes nowhere.
    pub(super) fn unread(&self, owed: impl Fn(Value) -> Option<Refused>) -> Vec<Refused> {
        let p = &self.p;
        let mut found = vec![];
        let mut open: Vec<(Value, u32)> = Vec::new();
        for n in &self.nodes {
            open.extend(n.lines.iter().filter_map(|s| match *s {
                Stmt::Do(v) => Some((v, u32::MAX)),
                Stmt::Let(v) if left::writes(p, v) => Some((v, u32::MAX)),
                _ => None,
            }));
            if let DraftExit::Split { when, .. } = n.exit {
                open.push((when, u32::MAX));
            }
        }
        let mut seen = vec![0u32; p.values.len()];
        while let Some((v, bits)) = open.pop() {
            let new = bits & !seen[v.0 as usize];
            if new == 0 {
                continue;
            }
            if seen[v.0 as usize] == 0 {
                found.extend(owed(v).or_else(|| self.nobodys.get(&v).cloned()));
                if let Op::Join(j) = p.def(v).op {
                    found.extend(self.broken.iter().find(|b| b.0 == j).map(|b| b.1.clone()));
                }
            }
            seen[v.0 as usize] |= new;
            if let Op::Join(j) = p.def(v).op {
                let sets = self.nodes.iter().flat_map(|n| &n.sets);
                open.extend(sets.filter(|s| s.1 == j).map(|s| (s.2, new)));
            }
            needs(p, v, new, &mut open);
        }
        found
    }

    pub(in crate::read) fn refuse_read(&self) -> Result<(), Refused> {
        self.unread(|_| None).into_iter().next().map_or(Ok(()), Err)
    }
}

/// The bits of its operands that these bits of `v` are made of.
fn needs(p: &Clean, v: Value, bits: u32, out: &mut Vec<(Value, u32)>) {
    let d = p.def(v);
    let [a, b, c, _] = d.args;
    let constant = |v: Value| if v == Value::NONE { None } else { p.constant(v) };
    let shift = |v: Value| constant(v).filter(|&k| k < 32);
    match d.op {
        Op::PackHalves => out.extend([(a, bits & 0xFFFF), (b, bits >> 16)]),
        Op::Half(k) => out.push((a, (bits & 0xFFFF) << (16 * u32::from(k)))),
        Op::And => {
            let kept = |by: Value| bits & constant(by).unwrap_or(u32::MAX);
            out.extend([(a, kept(b)), (b, kept(a))]);
        }
        Op::Or => {
            let open = |by: Value| bits & !constant(by).unwrap_or(0);
            out.extend([(a, open(b)), (b, open(a))]);
        }
        Op::Xor => out.extend([(a, bits), (b, bits)]),
        Op::Not => out.push((a, bits)),
        Op::Bits if p.ty(a).scalar.bits() == d.ty.scalar.bits() => out.push((a, bits)),
        Op::ByteToFloat(k) => out.push((a, 0xFF << (8 * u32::from(k)))),
        Op::SelectBits if let Some(m) = constant(a) => out.extend([(b, bits & m), (c, bits & !m)]),
        Op::Select => out.extend([(a, u32::MAX), (b, bits), (c, bits)]),
        Op::ShiftLeft if let Some(k) = shift(b) => out.push((a, bits >> k)),
        Op::ShiftRight if let Some(k) = shift(b) => out.push((a, bits << k)),
        Op::UnsignedField if let (Some(at), Some(n @ 1..32)) = (shift(b), constant(c)) => {
            out.push((a, (bits & ((1 << n) - 1)) << at));
        }
        _ => p.each_arg(v, |a| out.push((a, u32::MAX))),
    }
}
