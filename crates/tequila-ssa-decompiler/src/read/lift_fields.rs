//! `s_bfe_u32` whose place and width move: one word holds both, the place in
//! its low five bits and the width in bits 16 to 22. The compiler writes
//! `word >> n & 255` as this line with `n | 8 << 16` and trusts `n` to stay
//! below 16 bits; where that is not known the line's own sum is written.

use super::super::gfx10::Fields;
use super::*;

impl Lift<'_, '_> {
    /// `word >> how & ((1 << width) - 1)`, for every `how`.
    pub(super) fn moving_field(&mut self, stem: &str, word: Value, how: Value) -> Result<Value, Refused> {
        if stem != "bfe_u32" {
            return self.refuse("a signed bit field of unknown place");
        }
        let d = *self.d.p.def(how);
        let width = Some(d.args[1]).filter(|_| d.op == Op::Or).and_then(|k| self.known(k)).filter(|k| k & 0xFFFF == 0);
        let place = if width.is_some() { d.args[0] } else { how };
        if let Some(width) = width.map(|k| k >> 16 & 127).filter(|&n| n < 32)
            && let Some(place) = self.rest_of_a_count(place)
        {
            let width = self.word(width);
            return Ok(self.int(Op::UnsignedField, &[word, place, width]));
        }
        let all = self.int(Op::ShiftRight, &[word, place]);
        let (up, seven, none) = (self.word(16), self.word(127), self.word(0));
        let width = self.int(Op::ShiftRight, &[how, up]);
        let width = self.int(Op::And, &[width, seven]);
        let mask = self.int(Op::BitMask, &[width, none]);
        let some = self.int(Op::And, &[all, mask]);
        let whole = self.word(32);
        let less = self.compare(Compare::UnsignedLt, Scalar::U32, width, whole);
        Ok(self.select(less, some, all))
    }

    /// `i % n * step` where `i` is signed and only counts up: the compiler takes
    /// the whole multiples of `n` from it, rounded to 0, and leaves out the top
    /// bits that the step moves away.
    fn rest_of_a_count(&mut self, v: Value) -> Option<Value> {
        let both = |s: &Self, v: Value, op: Op| Some(*s.d.p.def(v)).filter(|d| d.op == op).map(|d| (d.args[0], d.args[1]));
        let (rest, step) = both(self, v, Op::ShiftLeft)?;
        let up = self.known(step).filter(|&k| k < 32)?;
        let (i, whole) = both(self, rest, Op::IntSub)?;
        let (sum, mask) = both(self, whole, Op::And)?;
        let mask = self.known(mask)?;
        let bits = mask.trailing_zeros();
        if !(1..32).contains(&bits) || mask << up != (u32::MAX << bits) << up {
            return None;
        }
        let (from, more) = both(self, sum, Op::IntAdd)?;
        let (sign, down) = both(self, more, Op::ShiftRight)?;
        let (of, top) = both(self, sign, Op::ShiftRightSigned)?;
        let same = from == i && of == i && self.known(down) == Some(32 - bits) && self.known(top) == Some(31);
        if !same || !self.counts_up(i) {
            return None;
        }
        let low = self.word((1 << bits) - 1);
        let rest = self.int(Op::And, &[i, low]);
        Some(self.int(Op::ShiftLeft, &[rest, step]))
    }

    /// Whether `v` starts at 0 or above in a loop and only gets a number up to
    /// 64 added: it would be below 0 after millions of turns.
    fn counts_up(&self, v: Value) -> bool {
        const SMALL: u32 = 1 << 16;
        let flow = self.flow;
        let g = &flow.graph;
        let small = |n: Num| self.of[n.0 as usize].and_then(|x| self.known(x)).is_some_and(|k| k < SMALL);
        let start = g.phis.iter().flatten().map(|phi| phi.num).find(|n| self.of[n.0 as usize] == Some(v));
        let Some(start) = start else { return false };
        let (mut open, mut seen) = (vec![start], Vec::new());
        while let Some(n) = open.pop() {
            if n == NEVER || seen.contains(&n) || small(n) {
                continue;
            }
            seen.push(n);
            match g.origin[n.0 as usize] {
                Origin::Phi { block, phi } => open.extend(&g.phis[block][phi].args),
                Origin::Line { block, line } => {
                    let Item::Line { block: b, line: i, .. } = &flow.nodes[block].items[line] else { return false };
                    let inst = &self.blocks[*b].insts[*i];
                    let src = match &inst.fields {
                        Fields::Sop { src, imm: None, .. } if matches!(inst.name(), "s_add_i32" | "s_add_u32") => &src[..],
                        _ => return false,
                    };
                    // 0 to 64.
                    let bare = |o: &Operand| matches!(o, Operand::Const(128..=192));
                    let from = src.iter().find(|o| !bare(o)).filter(|_| src.iter().any(bare));
                    let Some(&Operand::Scalar { code, .. }) = from else { return false };
                    let Some(from) = g.lines[block][line].read(Reg::scalar(code)) else { return false };
                    open.push(from);
                }
                Origin::Entry(_) => return false,
            }
        }
        true
    }
}
