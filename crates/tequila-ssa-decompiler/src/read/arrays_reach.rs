//! Between which two numbers a register lies, read as a signed one.

use crate::hash::Map as HashMap;

use super::super::blocks::{Block, Exit};
use super::super::gfx10::{Fields, Operand};
use super::super::registers::{EXEC, Reg};
use super::super::values::{Graph, Line, NEVER, Num, Origin};

/// The lowest and the highest.
pub type Span = (i64, i64);

pub const ANY: Span = (i32::MIN as i64, i32::MAX as i64);

pub struct Reach<'a> {
    blocks: &'a [Block],
    g: &'a Graph,
    known: HashMap<Num, Span>,
}

/// How a loop goes on: while the number in it is so to another.
#[derive(Clone, Copy, PartialEq)]
enum While {
    Not,
    Below,
    Above,
}

fn both(a: Span, b: Span) -> Span {
    (a.0.min(b.0), a.1.max(b.1))
}

/// A sum that leaves the 32 bits may be anything.
fn fits(s: Span) -> Span {
    if s.0 >= ANY.0 && s.1 <= ANY.1 { s } else { ANY }
}

/// The operands of a line per lane that takes them as they are.
fn plain(fields: &Fields) -> Option<&[Operand]> {
    let Fields::Valu(v) = fields else { return None };
    let as_it_is = v.sdwa.is_none() && v.dpp.is_none() && (v.neg, v.abs, v.omod, v.clamp) == (0, 0, 0, false);
    as_it_is.then_some(&v.src)
}

/// The number a line reads as `op`, one register.
fn read(l: &Line, op: &Operand) -> Option<Num> {
    match *op {
        Operand::Scalar { code, dwords: 1 } => l.read(Reg::scalar(code)),
        Operand::Vector { reg, dwords: 1 } => l.read(Reg::vector(reg)),
        _ => None,
    }
}

fn exact(s: Span) -> Option<i64> {
    (s.0 == s.1).then_some(s.0)
}

impl<'a> Reach<'a> {
    pub fn new(blocks: &'a [Block], g: &'a Graph) -> Self {
        Reach { blocks, g, known: HashMap::default() }
    }

    pub fn of(&mut self, n: Num) -> Span {
        if n == NEVER {
            return ANY;
        }
        if let Some(&s) = self.known.get(&n) {
            return s;
        }
        // Whoever comes back here on the way learns nothing.
        self.known.insert(n, ANY);
        let s = match self.g.origin[n.0 as usize] {
            Origin::Entry(_) => ANY,
            Origin::Line { block, line } => self.line(block, line).map_or(ANY, fits),
            Origin::Phi { block, phi } => self.joined(block, phi).map_or(ANY, fits),
        };
        self.known.insert(n, s);
        s
    }

    fn operand(&mut self, op: &Operand, line: &Line) -> Span {
        let one = |x: i64| (x, x);
        match *op {
            Operand::Const(c @ 128..=192) => one(i64::from(c) - 128),
            Operand::Const(c @ 193..=208) => one(192 - i64::from(c)),
            Operand::Literal(x) => one(i64::from(x as i32)),
            Operand::Scalar { code, dwords: 1 } => line.read(Reg::scalar(code)).map_or(ANY, |n| self.of(n)),
            Operand::Vector { reg, dwords: 1 } => line.read(Reg::vector(reg)).map_or(ANY, |n| self.of(n)),
            _ => ANY,
        }
    }

    /// What a line of whole numbers makes.
    fn line(&mut self, b: usize, i: usize) -> Option<Span> {
        let (inst, g) = (&self.blocks[b].insts[i], self.g);
        let line = &g.lines[b][i];
        let (src, imm) = match &inst.fields {
            Fields::Sop { src, imm, .. } => (&src[..], *imm),
            fields => (plain(fields)?, None),
        };
        let name = inst.name();
        if name == "s_movk_i32" {
            let x = i64::from(imm? as i16);
            return Some((x, x));
        }
        let a: Vec<Span> = src.iter().take(3).map(|s| self.operand(s, line)).collect();
        let at = |k: usize| a.get(k).copied().unwrap_or(ANY);
        let (x, y, z) = (at(0), at(1), at(2));
        let positive = |s: Span| s.0 >= 0;
        let shift = |s: Span| exact(s).filter(|k| (0..32).contains(k));
        let right = |s: Span, k: i64| if positive(s) || k == 0 { (s.0 >> k, s.1 >> k) } else { (0, i64::from(u32::MAX) >> k) };
        let left = |s: Span, k: i64| (s.0 << k, s.1 << k);
        Some(match name {
            "s_mov_b32" | "v_mov_b32" | "v_readfirstlane_b32" => x,
            "s_add_i32" | "s_add_u32" | "v_add_nc_u32" => (x.0 + y.0, x.1 + y.1),
            "v_add3_u32" => (x.0 + y.0 + z.0, x.1 + y.1 + z.1),
            "s_sub_i32" | "s_sub_u32" | "v_sub_nc_u32" => (x.0 - y.1, x.1 - y.0),
            "s_and_b32" | "v_and_b32" => match (positive(x), positive(y)) {
                (true, true) => (0, x.1.min(y.1)),
                (true, false) => (0, x.1),
                (false, true) => (0, y.1),
                _ => return None,
            },
            "s_lshr_b32" => right(x, shift(y)?),
            "v_lshrrev_b32" => right(y, shift(x)?),
            "s_lshl_b32" => left(x, shift(y)?),
            "v_lshlrev_b32" => left(y, shift(x)?),
            "s_bfe_u32" => (0, (1 << (exact(y)? >> 16 & 31)) - 1),
            "v_bfe_u32" => (0, (1 << (exact(z)? & 31)) - 1),
            "s_min_u32" | "v_min_u32" if positive(x) || positive(y) => {
                let of = |s: Span| if positive(s) { s } else { (0, i64::from(u32::MAX)) };
                (of(x).0.min(of(y).0), of(x).1.min(of(y).1))
            }
            "s_min_i32" | "v_min_i32" => (x.0.min(y.0), x.1.min(y.1)),
            "s_max_i32" | "v_max_i32" => (x.0.max(y.0), x.1.max(y.1)),
            "v_med3_u32" | "v_med3_i32" => {
                let (low, high) = (exact(y)?.min(exact(z)?), exact(y)?.max(exact(z)?));
                if name == "v_med3_u32" && low < 0 {
                    return None;
                }
                (low, high)
            }
            "s_cselect_b32" | "v_cndmask_b32" => both(x, y),
            _ => return None,
        })
    }

    fn joined(&mut self, b: usize, phi: usize) -> Option<Span> {
        let g = self.g;
        let p = &g.phis[b][phi];
        let ways = || g.before[b].iter().zip(&p.args);
        let first = ways().filter(|(p, _)| !g.goes_back(**p, b));
        let start = first.map(|(_, &a)| self.of(a)).reduce(both)?;
        let steps: Vec<Option<i64>> = ways().filter(|(p, _)| g.goes_back(**p, b)).map(|(_, &a)| self.from(a, p.num)).collect();
        let Some(&step) = steps.first() else { return Some(start) };
        let step = step.filter(|_| steps.iter().all(|&s| s == step))?;
        if step == 0 {
            return Some(start);
        }
        self.counted(b, p.num, start, step)
    }

    /// What was added to `to` to make `n`.
    fn from(&self, mut n: Num, to: Num) -> Option<i64> {
        let mut sum = 0;
        for _ in 0..64 {
            if n == to {
                return Some(sum);
            }
            let Origin::Line { block, line } = *self.g.origin.get(n.0 as usize)? else { return None };
            let (inst, l) = (&self.blocks[block].insts[line], &self.g.lines[block][line]);
            let src = if let Fields::Sop { src, .. } = &inst.fields { src } else { plain(&inst.fields)? };
            let known = |o: &Operand| match *o {
                Operand::Const(c @ 128..=192) => Some(i64::from(c) - 128),
                Operand::Const(c @ 193..=208) => Some(192 - i64::from(c)),
                Operand::Literal(x) => Some(i64::from(x as i32)),
                _ => None,
            };
            n = match inst.name() {
                "s_mov_b32" | "v_mov_b32" => read(l, &src[0])?,
                "s_add_i32" | "s_add_u32" | "v_add_nc_u32" => {
                    let (of, more) = if known(&src[1]).is_some() { (&src[0], &src[1]) } else { (&src[1], &src[0]) };
                    sum += known(more)?;
                    read(l, of)?
                }
                _ => return None,
            };
        }
        None
    }

    /// The numbers of a counter that goes `step` further each turn, by the
    /// compare that ends its loop.
    fn counted(&mut self, header: usize, n: Num, start: Span, step: i64) -> Option<Span> {
        let g = self.g;
        let l = g.loops.iter().position(|l| l.header == header)?;
        let has = &g.loops[l].has;
        let backs: Vec<usize> = g.before[header].iter().copied().filter(|&p| g.goes_back(p, header)).collect();
        let mut best = None;
        for b in (0..has.len()).filter(|&b| has[b] && backs.iter().all(|&p| g.dominates(b, p))) {
            for k in 0..self.blocks[b].insts.len() {
                if let Some(s) = self.left(b, k, &backs, n, start, step) {
                    best = Some(best.map_or(s, |o: Span| (o.0.max(s.0), o.1.min(s.1))));
                }
            }
            let Exit::Branch { taken, next } = self.blocks[b].exit else { continue };
            if has[taken] == has[next] {
                continue;
            }
            if let Some(s) = self.ended(b, has[taken], n, start, step) {
                best = Some(best.map_or(s, |o: Span| (o.0.max(s.0), o.1.min(s.1))));
            }
        }
        best
    }

    /// The same by the compare in front of the branch of `b`; `stays`: the way
    /// taken stays in the loop.
    fn ended(&mut self, b: usize, stays: bool, n: Num, start: Span, step: i64) -> Option<Span> {
        let g = self.g;
        let branch = self.blocks[b].insts.last()?;
        let on = match branch.name() {
            "s_cbranch_scc1" => stays,
            "s_cbranch_scc0" => !stays,
            _ => return None,
        };
        let asked = g.lines[b].last()?.read(Reg::SCC).filter(|&n| n != NEVER)?;
        let Origin::Line { block, line } = g.origin[asked.0 as usize] else { return None };
        let inst = &self.blocks[block].insts[line];
        let how = inst.name().strip_prefix("s_cmp_")?;
        let Fields::Sop { src, .. } = &inst.fields else { return None };
        self.kept(how, on, src, &g.lines[block][line], (n, start, step))
    }

    /// The same where each lane leaves the loop alone, by line `i` of `b`:
    ///   S = exec; exec &= the compare; M &= !exec
    /// and every way back starts with exec = S & M. Who goes round has asked,
    /// and the answer was no.
    fn left(&mut self, b: usize, i: usize, backs: &[usize], n: Num, start: Span, step: i64) -> Option<Span> {
        let (g, blocks) = (self.g, self.blocks);
        let how = blocks[b].insts[i].name().strip_prefix("v_cmpx_")?;
        let mask = |b: usize, i: usize, name: &str| -> Option<(&'a Operand, &'a [Operand])> {
            let inst = blocks[b].insts.get(i)?;
            let Fields::Sop { dst, src, .. } = &inst.fields else { return None };
            inst.name().strip_prefix(name).filter(|size| ["32", "64"].contains(size))?;
            Some((dst.as_ref()?, src))
        };
        let code = |o: &Operand| if let Operand::Scalar { code, .. } = *o { Some(code) } else { None };
        let (all, from) = mask(b, i.checked_sub(1)?, "s_mov_b")?;
        let (stay, of) = mask(b, i + 1, "s_andn2_b")?;
        if code(&from[0]) != Some(EXEC) || code(&of[1]) != Some(EXEC) {
            return None;
        }
        let made = |i: usize, o: &Operand| {
            let reg = Reg::scalar(code(o)?);
            g.lines[b][i].writes.iter().find(|w| w.0 == reg).map(|w| w.1)
        };
        let masks = [made(i - 1, all)?, made(i + 1, stay)?];
        for &p in backs {
            let (to, of) = mask(p, 0, "s_and_b")?;
            let read = |o: &Operand| g.lines[p][0].read(Reg::scalar(code(o)?));
            let both = [read(&of[0])?, read(&of[1])?];
            if code(to) != Some(EXEC) || both != masks && [both[1], both[0]] != masks {
                return None;
            }
        }
        let src = plain(&blocks[b].insts[i].fields)?;
        self.kept(how, false, src, &g.lines[b][i], (n, start, step))
    }

    /// The numbers of the counter `n` while the compare `how` of `src` says
    /// `on`.
    fn kept(&mut self, how: &str, on: bool, src: &[Operand], l: &Line, (n, start, step): (Num, Span, i64)) -> Option<Span> {
        let (how, kind) = how.split_once('_')?;
        let own = |s: &Self, o: &Operand| s.from(read(l, o)?, n);
        let (more, end, turned) = match own(self, &src[0]) {
            Some(more) => (more, self.operand(&src[1], l), false),
            None => (own(self, &src[1])?, self.operand(&src[0], l), true),
        };
        // `n + more` against `end`, as the question that keeps a lane in.
        let how = match (how, turned) {
            ("gt", true) => "lt",
            ("ge", true) => "le",
            ("lt", true) => "gt",
            ("le", true) => "ge",
            _ => how,
        };
        let (goes, end) = match (how, on) {
            ("eq", false) | ("lg" | "ne", true) => (While::Not, (exact(end)?, exact(end)?)),
            ("lt", true) | ("ge", false) => (While::Below, end),
            ("le", true) | ("gt", false) => (While::Below, (end.0 + 1, end.1 + 1)),
            ("gt", true) | ("le", false) => (While::Above, end),
            ("ge", true) | ("lt", false) => (While::Above, (end.0 - 1, end.1 - 1)),
            _ => return None,
        };
        let span = match goes {
            While::Not => {
                let stop = end.0 - more;
                let (from, far) = (exact(start)?, stop - exact(start)?);
                if far % step != 0 || far / step < 0 {
                    return None;
                }
                (from.min(stop), from.max(stop))
            }
            While::Below if step > 0 => (start.0, start.1.max(end.1 - 1 - more + step)),
            While::Above if step < 0 => (start.0.min(end.0 + 1 - more + step), start.1),
            _ => return None,
        };
        // Of words without a sign the compare is the same as long as none of
        // the numbers has the highest bit.
        let positive = span.0 >= 0 && span.0 + more >= 0 && end.0 >= 0;
        match kind {
            "i32" => Some(span),
            "u32" if goes == While::Not || positive => Some(span),
            _ => None,
        }
    }
}
