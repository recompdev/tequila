//! Pass 2a, pixels only: the mask of live pixels goes. Where a program reads
//! across the quad the compiler keeps the lanes it started with in a register,
//! switches whole quads on, folds over the lanes kept alone and switches the
//! others off again behind the last such read. The author wrote none of it:
//! a helper lane writes nothing and is counted by no operation over the wave.
//!
//! A pixel thrown away leaves that mask: [`Fields::Kill`]. The compiler ends the
//! wave where none is left, which nobody can see.
//!
//! What is left is the author's own question, [`Fields::Helper`].

use super::super::Refused;
use super::super::blocks::{Block, Exit, Inst};
use super::super::gfx10::{Fields, Operand};
use super::super::registers::{self, EXEC, Reg};

/// The registers that hold the mask, each with the word of it that it holds.
pub(super) type Held = Vec<(Reg, u8)>;

const ALL: Operand = Operand::Const(193);

/// Whether a line switches whole quads on.
pub fn widens(inst: &Inst) -> bool {
    inst.name().starts_with("s_wqm_b") && matches!(&inst.fields, Fields::Sop { dst: Some(Operand::Scalar { code: EXEC, .. }), .. })
}

/// `kills`: the record says that the program throws pixels away.
pub fn drop_live_mask(blocks: &mut [Block], wave64: bool, kills: bool) -> Result<(), Refused> {
    let words = 1 + u8::from(wave64);
    if !kills && !blocks.iter().flat_map(|b| &b.insts).any(widens) {
        return Ok(());
    }
    let held = held(blocks, words);
    let mut killed = false;
    for b in 0..blocks.len() {
        let Some(mut held) = held[b].clone() else { continue };
        let mut out = Vec::with_capacity(blocks[b].insts.len());
        // The condition bit says whether a live pixel is left.
        let mut asked = false;
        for mut inst in std::mem::take(&mut blocks[b].insts) {
            let after = step(&inst, held.clone(), words);
            if let Some(mask) = kill(&inst, &held, words) {
                if !kills {
                    return Err(Refused::not_yet(inst.offset(), "pixels thrown away that the record does not tell of"));
                }
                inst.touched.reads = registers::of(&mask, words);
                inst.touched.reads.extend((EXEC..EXEC + words).map(Reg::scalar));
                inst.touched.writes.clear();
                inst.fields = Fields::Kill { mask };
                (killed, asked) = (true, true);
                out.push(inst);
            } else if let Some(goes_on) = asked.then(|| goes_on(&inst, &blocks[b].exit)).flatten() {
                let others = blocks[b].exit.targets().into_iter().filter(|&t| t != goes_on);
                if !others.into_iter().all(|t| ends(&blocks[t])) {
                    return Err(Refused::not_yet(inst.offset(), "a way for dead pixels that does something"));
                }
                blocks[b].exit = Exit::Jump(goes_on);
            } else if !gone(&inst, &held, words) {
                asked &= !inst.touched.writes.contains(&Reg::SCC);
                without(&mut inst, &held, words)?;
                out.push(inst);
            }
            held = after;
        }
        blocks[b].insts = out;
    }
    if kills && !killed {
        return Err(Refused::not_yet(0, "a pixel thrown away in a way the reader does not know"));
    }
    Ok(())
}

/// `live & ~mask`: the pixels of the mask are thrown away. They run on as
/// helper lanes where the quad needs them. `exec = kept & ~exec` throws none
/// away: it goes on with the other side of a branch.
fn kill(inst: &Inst, held: &Held, words: u8) -> Option<Operand> {
    match &inst.fields {
        Fields::Sop { dst: Some(dst), src, .. } if inst.name().starts_with("s_andn2_b") && !other_side(dst, src, words) => {
            (holds(&src[0], held, words) && !is(&src[0], EXEC, words)).then(|| src[1])
        }
        _ => None,
    }
}

fn other_side(dst: &Operand, src: &[Operand], words: u8) -> bool {
    is(dst, EXEC, words) && is(&src[1], EXEC, words)
}

/// Behind a kill: the way for a wave that still has a live pixel. The other
/// one ends the program at once.
fn goes_on(inst: &Inst, exit: &Exit) -> Option<usize> {
    match (inst.name(), exit) {
        ("s_cbranch_scc0", &Exit::Branch { next, .. }) => Some(next),
        ("s_cbranch_scc1", &Exit::Branch { taken, .. }) => Some(taken),
        _ => None,
    }
}

/// Whether a way for dead pixels does nothing but tell the hardware so.
fn ends(b: &Block) -> bool {
    let idle = |i: &Inst| match &i.fields {
        Fields::Exp { src, .. } => src.iter().all(Option::is_none),
        Fields::Sop { dst: Some(Operand::Scalar { code: EXEC, .. }), .. } => matches!(i.name(), "s_mov_b32" | "s_mov_b64" | "s_and_b32" | "s_and_b64"),
        _ => matches!(i.name(), "s_endpgm" | "s_nop"),
    };
    matches!(b.exit, Exit::End) && b.insts.iter().all(idle)
}

fn is(op: &Operand, code: u8, words: u8) -> bool {
    *op == Operand::Scalar { code, dwords: words }
}

pub(super) fn holds(op: &Operand, held: &Held, words: u8) -> bool {
    matches!(*op, Operand::Scalar { code, dwords } if dwords == words && own(code, words).all(|w| held.contains(&w)))
}

/// The registers of a mask from `code` on.
fn own(code: u8, words: u8) -> impl Iterator<Item = (Reg, u8)> {
    (0..words).map(move |k| (Reg::scalar(code + k), k))
}

/// What holds the mask where each block starts, on every way there.
pub(super) fn held(blocks: &[Block], words: u8) -> Vec<Option<Held>> {
    let mut start: Vec<Option<Held>> = vec![None; blocks.len()];
    start[0] = Some(own(EXEC, words).collect());
    let mut open = vec![0];
    while let Some(b) = open.pop() {
        let Some(mut now) = start[b].clone() else { continue };
        let mut last = None;
        for i in &blocks[b].insts {
            if kill(i, &now, words).is_some() {
                last = Some(());
            }
            now = step(i, now, words);
        }
        let on = last.and(blocks[b].insts.last()).and_then(|i| goes_on(i, &blocks[b].exit));
        for t in blocks[b].exit.targets().into_iter().filter(|&t| on.is_none_or(|on| t == on)) {
            let new = match &start[t] {
                None => now.clone(),
                Some(old) => old.iter().copied().filter(|h| now.contains(h)).collect(),
            };
            if start[t].as_ref() != Some(&new) {
                start[t] = Some(new);
                open.push(t);
            }
        }
    }
    start
}

/// What holds the mask after an instruction.
pub(super) fn step(inst: &Inst, mut held: Held, words: u8) -> Held {
    // The others hold what was alive before.
    if kill(inst, &held, words).is_some()
        && let Fields::Sop { dst: Some(Operand::Scalar { code, .. }), .. } = inst.fields
    {
        return own(code, words).collect();
    }
    let runs = Operand::Scalar { code: EXEC, dwords: words };
    let copied: Held = match &inst.fields {
        Fields::Sop { dst: Some(Operand::Scalar { code, .. }), src, .. } => match inst.name() {
            "s_mov_b32" | "s_mov_b64" if holds(&src[0], &held, words) => own(*code, words).collect(),
            // It keeps the lanes that ran.
            n if n.contains("_saveexec_b") && holds(&runs, &held, words) => own(*code, words).collect(),
            _ => vec![],
        },
        Fields::Copy => {
            let (from, to) = (&inst.touched.reads, &inst.touched.writes);
            held.iter().filter(|h| from.contains(&h.0)).flat_map(|h| to.iter().map(|&t| (t, h.1))).collect()
        }
        _ => vec![],
    };
    held.retain(|h| !inst.touched.writes.contains(&h.0));
    held.extend(copied);
    held
}

/// `exec & live`: from here on nobody asks for the neighbours.
fn gone(inst: &Inst, held: &Held, words: u8) -> bool {
    match &inst.fields {
        Fields::Sop { dst: Some(d), src, .. } if inst.name().starts_with("s_and_b") && is(d, EXEC, words) => {
            let own = |k: usize| is(&src[k], EXEC, words);
            own(0) && holds(&src[1], held, words) || own(1) && holds(&src[0], held, words)
        }
        _ => false,
    }
}

/// The instruction with every lane in place of the live ones.
fn without(inst: &mut Inst, held: &Held, words: u8) -> Result<(), Refused> {
    // `exec` itself is no copy: what reads it asks who runs.
    let runs: Vec<Reg> = (EXEC..EXEC + words).map(Reg::scalar).collect();
    let live_register = |r: &Reg| !runs.contains(r) && held.iter().any(|h| h.0 == *r);
    // One half of it is counted by a line of its own.
    let live = |op: &Operand| match *op {
        Operand::Scalar { code, dwords } if dwords < words => live_register(&Reg::scalar(code)),
        _ => !is(op, EXEC, words) && holds(op, held, words),
    };
    let (name, offset) = (inst.name(), inst.offset());
    let refuse = |what: &str| Err(Refused::not_yet(offset, what));
    match &mut inst.fields {
        Fields::Sop { dst, src, .. } => {
            if !src.iter().any(live) {
                return Ok(());
            }
            match (*dst, name.rsplit_once("_b").map_or("", |n| n.0)) {
                (Some(dst), "s_andn2") if !live(&src[0]) && !is(&dst, EXEC, words) => {
                    let of = src[0];
                    inst.fields = Fields::Helper { of, dst };
                    inst.touched.reads.retain(|r| !live_register(r));
                    inst.touched.reads.extend(runs.iter().copied());
                    return Ok(());
                }
                (Some(dst), "s_andn2") if other_side(&dst, src, words) => src[0] = ALL,
                (Some(_), "s_mov" | "s_and" | "s_and_saveexec" | "s_wqm" | "s_cselect" | "s_bcnt1_i32" | "s_ff1_i32") => {
                    src.iter_mut().filter(|s| live(s)).for_each(|s| *s = ALL);
                }
                _ => return refuse("the mask of live pixels in a line of another kind"),
            }
        }
        // The register it comes from still holds the lanes the program started
        // with: nobody has written the live ones there.
        Fields::Copy => return Ok(()),
        _ if !inst.touched.reads.iter().any(live_register) => return Ok(()),
        _ => return refuse("the mask of live pixels in a vector line"),
    }
    // It reads what is left of its operands, and what it always reads beside.
    inst.touched.reads.retain(|r| !live_register(r));
    Ok(())
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
