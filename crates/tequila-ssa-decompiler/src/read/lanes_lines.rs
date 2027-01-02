//! What a line does with masks and condition bits.

use super::*;

impl Lanes<'_> {
    /// The mask an operand of a line holds, with whether it may be a number.
    pub fn mask(&mut self, b: usize, i: usize, op: &Operand) -> Option<(Cond, bool)> {
        match *op {
            Operand::Const(128) => Some((Cond::NEVER, true)),
            Operand::Const(193) => Some((Cond::ALWAYS, true)),
            Operand::Scalar { code, dwords } if dwords == self.words => {
                let low = self.g.lines[b][i].read(Reg::scalar(code))?;
                let m = self.cond_of(low, b)?;
                if self.words == 2 {
                    let high = self.g.lines[b][i].read(Reg::scalar(code + 1))?;
                    let is_high = self.masks.get(high.0 as usize)?.is_none_or(|m| m.high);
                    if self.cond_of(high, b)?.0 != m.0 || !is_high {
                        return None;
                    }
                }
                Some(m)
            }
            _ => None,
        }
    }

    /// The condition bit a line reads.
    pub fn bit(&mut self, b: usize, i: usize) -> Option<Cond> {
        let n = self.g.lines[b][i].read(Reg::SCC).filter(|&n| n != NEVER)?;
        if let Some(Scc::Any(m)) = self.scc[n.0 as usize] {
            let Origin::Line { block, line } = self.g.origin[n.0 as usize] else { return None };
            let c = self.any(m, block, line)?;
            self.scc[n.0 as usize] = Some(Scc::Is(c));
        }
        self.cond_of(n, b).map(|c| c.0)
    }

    /// Whether some lane has the mask, as one answer for the wave.
    pub(super) fn any(&mut self, m: Cond, block: usize, line: usize) -> Option<Cond> {
        let known = self.conds.and(self.reach[block], self.facts[block]);
        let short = self.conds.given(m, known);
        if self.whole(short) {
            return Some(short);
        }
        self.runs_here(block, m).then(|| self.atom(Atom::Any { block, line, mask: short }))
    }

    /// The same in every lane of the wave by the way it is made.
    pub(super) fn whole(&self, c: Cond) -> bool {
        self.conds.atoms(c).iter().all(|&a| match self.atoms[a as usize] {
            Atom::Line { block, line } => !self.blocks[block].insts[line].is_vector(),
            Atom::Any { .. } | Atom::Left { .. } | Atom::Turn { .. } | Atom::Here { .. } => true,
            Atom::Stays { .. } | Atom::Kept { .. } | Atom::Counted { .. } => false,
        })
    }

    fn set(&mut self, b: usize, i: usize, first: u8, cond: Cond, weak: bool) {
        for k in 0..self.words {
            if let Some(n) = self.g.lines[b][i].write(Reg::scalar(first + k)) {
                self.masks[n.0 as usize] = Some(Mask { cond, weak, high: k == 1 });
            }
        }
    }

    fn set_bit(&mut self, b: usize, i: usize, to: Scc) {
        if let Some(n) = self.g.lines[b][i].write(Reg::SCC) {
            self.scc[n.0 as usize] = Some(to);
        }
    }

    fn exec(&mut self, b: usize, i: usize) -> Option<Cond> {
        self.mask(b, i, &Operand::Scalar { code: EXEC, dwords: self.words }).map(|m| m.0)
    }

    pub(super) fn line(&mut self, b: usize, i: usize) -> Result<(), Refused> {
        let blocks = self.blocks;
        let inst = &blocks[b].insts[i];
        let name = inst.name();
        let mut run = Cond::ALWAYS;
        if inst.is_vector() {
            let unknown = || Refused::not_yet(inst.offset(), "an EXEC that is no known mask");
            run = match &inst.fields {
                Fields::Wave { saved, .. } => self.mask(b, i, saved).map(|m| m.0),
                Fields::Kill { mask } => self.mask(b, i, mask).map(|m| m.0),
                _ => self.exec(b, i),
            }
            .ok_or_else(unknown)?;
        }
        if let Some(lanes) = self.lanes_of_own(b, i) {
            run = lanes;
        }
        self.runs[b].push(run);
        match &inst.fields {
            Fields::Valu(v) => {
                let compares = name.starts_with("v_cmp");
                let to = if compares { &v.dst } else { &v.carry };
                let Some(&Operand::Scalar { code, .. }) = to.as_ref() else { return Ok(()) };
                let answer = match name {
                    _ if !compares || name.contains("_class_") => self.atom(Atom::Line { block: b, line: i }),
                    _ if name.contains("_f_") => Cond::NEVER,
                    _ if name.contains("_t_") || name.contains("_tru_") => Cond::ALWAYS,
                    _ => self.atom(Atom::Line { block: b, line: i }),
                };
                let c = self.conds.and(run, answer);
                self.set(b, i, code, c, false);
            }
            Fields::Sop { dst, src, .. } => {
                if !self.mask_line(b, i, name, dst.as_ref(), src) && inst.touched.writes.contains(&Reg::SCC) {
                    let c = self.atom(Atom::Line { block: b, line: i });
                    self.set_bit(b, i, Scc::Is(c));
                }
            }
            Fields::Helper { of, dst: Operand::Scalar { code, .. } } => {
                let Some((of, _)) = self.mask(b, i, of) else { return Ok(()) };
                // Lanes that do not run do not answer.
                if self.conds.implies(of, run) {
                    let answer = self.atom(Atom::Line { block: b, line: i });
                    let c = self.conds.and(of, answer);
                    self.set(b, i, *code, c, false);
                    self.set_bit(b, i, Scc::Any(c));
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The lanes a scalar line runs for that takes or gives a word each lane
    /// has for itself. For the others the register still holds what it held.
    fn lanes_of_own(&mut self, b: usize, i: usize) -> Option<Cond> {
        let (inst, line) = (&self.blocks[b].insts[i], &self.g.lines[b][i]);
        let numbers = match &inst.fields {
            Fields::Valu(_) => super::super::waterfall::per_lane(inst),
            Fields::Smem { .. } | Fields::Sop { dst: Some(_), .. } => line.reads.iter().any(|r| self.own.contains(&r.1)),
            _ => false,
        };
        if !numbers {
            return None;
        }
        let from = line.reads.iter().find(|r| self.own.contains(&r.1)).and_then(|r| self.g.origin.get(r.1.0 as usize));
        let run = match from {
            Some(&Origin::Line { block, line }) => self.runs[block].get(line).copied(),
            _ => None,
        };
        self.own.extend(line.writes.iter().map(|w| w.1));
        run
    }

    /// A scalar line on masks; `false` where it works on numbers.
    fn mask_line(&mut self, b: usize, i: usize, name: &str, dst: Option<&Operand>, src: &[Operand]) -> bool {
        let Some((stem, bits)) = name.rsplit_once('_') else { return false };
        if !bits.ends_with(if self.words == 2 { "64" } else { "32" }) {
            return false;
        }
        let args: Vec<_> = src.iter().map(|s| self.mask(b, i, s)).collect();
        let Some(args) = args.into_iter().collect::<Option<Vec<_>>>() else { return false };
        let weak = args.iter().all(|a| a.1);
        let at = |k: usize| args.get(k).map_or(Cond::NEVER, |a: &(Cond, bool)| a.0);
        let (x, y) = (at(0), at(1));
        let Some(&Operand::Scalar { code: to, .. }) = dst else {
            return dst.is_none() && !weak && self.compare_masks(b, i, stem, x, y);
        };
        match stem {
            "s_mov" => {
                self.set(b, i, to, x, weak);
                return true;
            }
            "s_cselect" => {
                if let Some(bit) = self.bit(b, i) {
                    let r = self.conds.choose(bit, x, y);
                    self.set(b, i, to, r, weak);
                }
                return true;
            }
            // Numbers, unless the line sets the lanes.
            _ if weak && self.words == 1 && stem != "s_wqm" && !stem.ends_with("exec") => return false,
            _ => {}
        }
        let Some(exec) = self.exec(b, i) else { return self.plain(b, i, stem, to, x, y, weak) };
        let (op, first) = match stem.strip_suffix("_saveexec") {
            Some(op) => (op, exec),
            None => match stem.strip_suffix("_wrexec") {
                Some(op) => (op, Cond::NEVER),
                None => return self.plain(b, i, stem, to, x, y, weak),
            },
        };
        let r = match op {
            "s_andn1" => self.combine("s_andn2", exec, x),
            "s_orn1" => self.combine("s_orn2", exec, x),
            _ => self.combine(op, x, exec),
        };
        let Some(r) = r else { return false };
        self.set(b, i, to, if stem.ends_with("_wrexec") { r } else { first }, false);
        self.set(b, i, EXEC, r, false);
        self.set_bit(b, i, Scc::Any(r));
        true
    }

    #[expect(clippy::too_many_arguments, reason = "one line's parts")]
    fn plain(&mut self, b: usize, i: usize, stem: &str, to: u8, x: Cond, y: Cond, weak: bool) -> bool {
        let Some(r) = self.combine(stem, x, y) else { return false };
        self.set(b, i, to, r, weak);
        self.set_bit(b, i, Scc::Any(r));
        true
    }

    /// Two masks compared: a mask against zero, or against the lanes that run.
    fn compare_masks(&mut self, b: usize, i: usize, stem: &str, x: Cond, y: Cond) -> bool {
        let differ = self.conds.xor(x, y);
        let scc = match stem {
            "s_cmp_lg" => Scc::Any(differ),
            "s_cmp_eq" => {
                let Some(any) = self.any(differ, b, i) else { return false };
                Scc::Is(self.conds.not(any))
            }
            _ => return false,
        };
        self.set_bit(b, i, scc);
        true
    }

    fn combine(&mut self, op: &str, a: Cond, b: Cond) -> Option<Cond> {
        let c = &mut self.conds;
        let not_b = c.not(b);
        Some(match op {
            "s_and" => c.and(a, b),
            "s_or" => c.or(a, b),
            "s_xor" => c.xor(a, b),
            "s_andn2" => c.and(a, not_b),
            "s_orn2" => c.or(a, not_b),
            "s_not" => c.not(a),
            "s_nand" => {
                let r = c.and(a, b);
                c.not(r)
            }
            "s_nor" => {
                let r = c.or(a, b);
                c.not(r)
            }
            "s_xnor" => c.xor(a, not_b),
            // Whole quads: the threads of a compute group always fill them.
            "s_wqm" if a == Cond::ALWAYS => a,
            _ => return None,
        })
    }
}

/// What a line reads and answers once masks are conditions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Uses {
    /// Registers that hold numbers.
    pub regs: Vec<Reg>,
    /// The masks and condition bits it takes, `None` for one of unknown make.
    pub conds: Vec<Option<Cond>>,
    /// Of a line that counts the lanes of its mask.
    pub over: Over,
    /// Registers read as numbers that hold a lane mask, and the mask.
    pub masks: Vec<Word>,
}

/// A lane mask that a line reads as a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Word {
    pub reg: Reg,
    pub cond: Cond,
    /// Which word of the mask it is, where all its lanes run the line.
    pub word: Option<u8>,
}

/// What a line counts of the lanes that have a mask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Counts {
    All,
    /// Those with a lower number than the lane that asks.
    Below,
    First,
}

/// Where the lanes of a counted mask are.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Over {
    /// All of them run the line.
    #[default]
    Here,
    /// The mask has every lane, those that never ran as well.
    Every,
    /// Some are elsewhere: this atom holds the answer.
    There(u32),
    Unknown,
}

impl Lanes<'_> {
    /// Whether a line only moves lane masks about: nothing of it is left.
    pub fn only_masks(&self, b: usize, i: usize) -> bool {
        let inst = &self.blocks[b].insts[i];
        let numbers = |n: Num| match (self.masks[n.0 as usize], self.scc[n.0 as usize]) {
            (Some(m), _) => m.weak,
            (_, Some(Scc::Any(_))) => false,
            _ => true,
        };
        match inst.fields {
            Fields::Sopp { .. } => inst.name().starts_with("s_cbranch"),
            _ if inst.has_effect() => false,
            Fields::Sop { .. } | Fields::Copy => !self.g.lines[b][i].writes.iter().any(|w| numbers(w.1)),
            _ => false,
        }
    }

    pub fn uses(&mut self, b: usize, i: usize) -> Uses {
        let blocks = self.blocks;
        let inst = &blocks[b].insts[i];
        let name = inst.name();
        let masked = |src: &[Operand], k: usize| src.get(k).copied();
        let mask = match &inst.fields {
            Fields::Wave { mask, .. } => Some(*mask),
            Fields::Valu(v) if name == "v_cndmask_b32" || name.ends_with("_co_ci_u32") => masked(&v.src, 2),
            Fields::Valu(v) if name.starts_with("v_mbcnt_") => masked(&v.src, 0),
            Fields::Sop { src, .. } if name.starts_with("s_bcnt") || name.starts_with("s_ff") => {
                masked(src, 0).filter(|s| self.mask(b, i, s).is_some())
            }
            _ => None,
        };
        let mut uses = Uses { regs: inst.operands().filter(|&r| r != Reg::SCC).collect(), ..Uses::default() };
        if inst.touched.reads.contains(&Reg::SCC) {
            let bit = self.bit(b, i).map(|c| self.short(b, c));
            uses.conds.push(bit);
        }
        if let Fields::Wave { src, .. } = &inst.fields {
            uses.regs = super::super::registers::of(src, self.words);
        }
        if let Fields::Helper { .. } | Fields::Kill { .. } = inst.fields {
            uses.regs.clear();
        }
        if let Some(op) = mask {
            let of = super::super::registers::of(&op, self.words);
            uses.regs.retain(|r| !of.contains(r));
            let run = self.conds.and(self.runs[b][i], self.reach[b]);
            let known = self.conds.and(run, self.facts[b]);
            // One half of a mask: the two lines that count it take one each.
            let whole = match op {
                Operand::Scalar { code, dwords } if dwords < self.words => {
                    Operand::Scalar { code: code & !1, dwords: self.words }
                }
                op => op,
            };
            let cond = match whole {
                Operand::Scalar { code, .. } if op != whole => self.half(b, i, code),
                _ => self.mask(b, i, &whole).map(|m| m.0),
            };
            let how = match &inst.fields {
                Fields::Valu(_) if name.starts_with("v_mbcnt_") => Some(Counts::Below),
                Fields::Sop { .. } if name.starts_with("s_bcnt") => Some(Counts::All),
                Fields::Sop { .. } => Some(Counts::First),
                _ => None,
            };
            let wave = matches!(inst.fields, Fields::Wave { .. });
            if let (Some(c), true) = (cond, how.is_some() || wave) {
                uses.over = self.over(b, i, &whole, c, run, how);
            }
            uses.conds.push(cond.map(|c| self.conds.given(c, known)));
        }
        // What the register held as a number before is not what is read.
        for r in uses.regs.clone() {
            let Some(n) = self.g.lines[b][i].read(r) else { continue };
            let Some(m) = self.masks.get(n.0 as usize).copied().flatten().filter(|m| !m.weak) else { continue };
            uses.regs.retain(|&x| x != r);
            let Some((c, _)) = self.cond_of(n, b) else { continue };
            let run = self.conds.and(self.runs[b][i], self.reach[b]);
            let holds = self.conds.and(c, self.facts[b]);
            let word = self.conds.implies(holds, run).then_some(m.high.into());
            uses.masks.push(Word { reg: r, cond: self.short(b, c), word });
        }
        uses
    }

    /// Looks for the lanes of the masks that are counted, before any line gets
    /// its place.
    pub fn find_counted(&mut self) {
        for &b in &self.g.order {
            for i in 0..self.blocks[b].insts.len() {
                if ["s_bcnt1_", "s_ff1_", "v_mbcnt_"].iter().any(|n| self.blocks[b].insts[i].name().starts_with(n)) {
                    self.uses(b, i);
                }
            }
        }
    }

    /// A mask says itself which lanes it has: a count of them is right only
    /// where they all run. `op` has the mask `c`, `run` the lanes at the line.
    fn over(&mut self, b: usize, i: usize, op: &Operand, c: Cond, run: Cond, how: Option<Counts>) -> Over {
        let whole = self.mask(b, i, op).is_none_or(|m| m.1);
        if whole && c == Cond::ALWAYS && how == Some(Counts::Below) {
            return Over::Every;
        }
        let counted = self.conds.and(c, self.facts[b]);
        if self.conds.implies(counted, run) {
            return Over::Here;
        }
        let (Some(how), &Operand::Scalar { code, .. }) = (how, op) else { return Over::Unknown };
        let line = &self.g.lines[b][i];
        let made = line.read(Reg::scalar(code)).or(line.read(Reg::scalar(code + 1))).filter(|&n| n != NEVER);
        let Some((n, Origin::Line { block, line })) = made.map(|n| (n, self.g.origin[n.0 as usize])) else {
            return Over::Unknown;
        };
        // Of a loop that lanes leave one by one each has another turn's count.
        let Some(m) = self.masks[n.0 as usize].filter(|_| self.g.left(block, b).next().is_none()) else {
            return Over::Unknown;
        };
        if !self.runs_here(block, m.cond) {
            return Over::Unknown;
        }
        let mask = self.short(block, m.cond);
        let own = self.atom(Atom::Counted { block, line, mask, how });
        self.conds.split(own).map_or(Over::Unknown, |s| Over::There(s.0))
    }

    /// The mask one of whose halves a line reads.
    fn half(&mut self, b: usize, i: usize, first: u8) -> Option<Cond> {
        let reads = |k: u8| self.g.lines[b][i].read(Reg::scalar(first + k));
        let n = reads(0).or(reads(1))?;
        self.cond_of(n, b).map(|c| c.0)
    }
}
