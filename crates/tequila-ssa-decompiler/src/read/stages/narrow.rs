//! Pixels only: the lines that ask the live lanes alone. Behind the last read
//! across the quad the compiler switches the helper lanes off; a wave that is
//! asked something there has live lanes only. In front of that it puts the mask
//! of the live lanes on what the author asks, and leaves it off its own turns.

use super::super::Refused;
use super::super::blocks::{self, Block, Inst};
use super::super::gfx10::{Fields, Operand};
use super::super::registers::{self, EXEC, Reg};
use super::super::spills;
use super::live::{Held, held, holds, step};

/// Which lanes the line of an instruction asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asks {
    /// Helper lanes too: the compiler's own turns.
    All,
    /// The live ones of those that run, helpers too.
    Live,
    /// Only live ones run.
    Narrow,
}

/// What the lines ask, by their places, which count up.
pub fn asks(code: &[u8], wave64: bool) -> Result<Vec<(u32, Asks)>, Refused> {
    let mut blocks = blocks::blocks_of(code, wave64, false)?;
    spills::unspill(&mut blocks)?;
    let words = 1 + u8::from(wave64);
    let live = held(&blocks, words);
    let mut start: Vec<Option<Vec<Reg>>> = vec![None; blocks.len()];
    start[0] = Some(runs(words));
    let mut open = vec![0];
    while let Some(b) = open.pop() {
        let Some(mut now) = start[b].clone() else { continue };
        walk(&blocks[b], live[b].as_ref(), &mut now, words, |_, _| {});
        for t in blocks[b].exit.targets() {
            let new = match &start[t] {
                None => now.clone(),
                Some(old) => old.iter().copied().filter(|r| now.contains(r)).collect(),
            };
            if start[t].as_ref() != Some(&new) {
                start[t] = Some(new);
                open.push(t);
            }
        }
    }
    let mut out = Vec::new();
    for (b, block) in blocks.iter().enumerate() {
        let Some(mut now) = start[b].take() else { continue };
        walk(block, live[b].as_ref(), &mut now, words, |i, narrow| {
            // A mask is counted, or its first lane looked for and read, where
            // the author asked. `v_readfirstlane` and a branch are the
            // compiler's.
            let name = i.name();
            let asked = name.starts_with("s_bcnt1_") || name.starts_with("s_ff1_") || name == "v_readlane_b32";
            let what = if narrow { Asks::Narrow } else if asked { Asks::Live } else { Asks::All };
            out.push((i.offset() as u32, what));
        });
    }
    out.sort_unstable_by_key(|a| a.0);
    Ok(out)
}

fn runs(words: u8) -> Vec<Reg> {
    (EXEC..EXEC + words).map(Reg::scalar).collect()
}

/// Calls `f` with each line of a block and whether only live lanes run it;
/// `now` are the registers with masks of live lanes alone.
fn walk(block: &Block, live: Option<&Held>, now: &mut Vec<Reg>, words: u8, mut f: impl FnMut(&Inst, bool)) {
    let mut live = live.cloned().unwrap_or_default();
    for i in &block.insts {
        let narrow = runs(words).iter().all(|r| now.contains(r));
        f(i, narrow);
        let made = made(i, now, &live, words, narrow);
        now.retain(|r| !i.touched.writes.contains(r));
        now.extend(made);
        live = step(i, live, words);
    }
}

/// The registers a line gives a mask of live lanes alone.
fn made(i: &Inst, now: &[Reg], live: &Held, words: u8, narrow: bool) -> Vec<Reg> {
    let exec = |yes: bool| if yes { runs(words) } else { vec![] };
    let (dst, src) = match &i.fields {
        Fields::Sop { dst: Some(dst), src, .. } => (registers::of(dst, words), src),
        // A lane that does not run has no bit.
        Fields::Valu(_) if i.name().starts_with("v_cmp") && narrow => return i.touched.writes.clone(),
        Fields::Copy => {
            let ways = i.touched.reads.iter().zip(&i.touched.writes);
            return ways.filter(|(from, _)| now.contains(from)).map(|w| *w.1).collect();
        }
        _ => return vec![],
    };
    let alone = |k: usize| {
        src.get(k).is_some_and(|op| {
            let regs = registers::of(op, words);
            *op == Operand::Const(128) || holds(op, live, words) || !regs.is_empty() && regs.iter().all(|r| now.contains(r))
        })
    };
    let kept = |yes: bool| if yes { dst.clone() } else { vec![] };
    match i.name().rsplit_once("_b").map_or("", |n| n.0) {
        "s_and" => kept(alone(0) || alone(1)),
        "s_mov" | "s_andn2" => kept(alone(0)),
        "s_or" | "s_xor" | "s_cselect" => kept(alone(0) && alone(1)),
        "s_and_saveexec" => [kept(narrow), exec(narrow || alone(0))].concat(),
        "s_andn2_saveexec" => [kept(narrow), exec(alone(0))].concat(),
        // All lanes for a sum over those that ran: it asks these.
        "s_or_saveexec" => [kept(narrow), exec(narrow && (alone(0) || src.first() == Some(&Operand::Const(193))))].concat(),
        "s_andn2_wrexec" => [kept(alone(0)), exec(alone(0))].concat(),
        _ => vec![],
    }
}

#[cfg(test)]
#[path = "narrow_tests.rs"]
mod tests;
