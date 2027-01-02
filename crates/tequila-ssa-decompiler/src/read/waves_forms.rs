//! An operation over the wave whose end two ways share: the compiler folds the
//! smallest number on one side and the largest on the other, and reads the
//! first lane and switches the lanes back once behind them. Each way gets its
//! own end again, so that the operation is in one block.

use super::super::blocks::{Block, Exit, Inst};
use super::super::gfx10::{Fields, Operand};
use super::super::registers;
use super::{is_exec, saves};

/// The lanes a line switches back to.
fn back(inst: &Inst, words: u8) -> Option<Operand> {
    match &inst.fields {
        Fields::Sop { dst: Some(d), src, .. } if inst.name().starts_with("s_mov_b") && is_exec(d, words) => src.first().copied(),
        _ => None,
    }
}

/// Whether every lane still runs where the block ends, and `saved` has those
/// that ran before.
fn open(b: &Block, saved: Operand, words: u8) -> bool {
    let Some(from) = b.insts.iter().rposition(|x| saves(x) == Some(saved)) else { return false };
    let kept = [registers::of(&saved, words), registers::of(&Operand::Scalar { code: registers::EXEC, dwords: words }, words)].concat();
    b.insts[from + 1..].iter().all(|x| !x.touched.writes.iter().any(|w| kept.contains(w)))
}

pub fn end_each_way(blocks: &mut [Block], words: u8) {
    for t in 1..blocks.len() {
        let list = &blocks[t].insts;
        let Some(end) = list.iter().position(|x| x.name() != "v_readlane_b32").filter(|&n| n > 0) else { continue };
        let Some(saved) = back(&list[end], words) else { continue };
        let ways: Vec<usize> = (0..blocks.len()).filter(|&p| blocks[p].exit.targets().contains(&t)).collect();
        if ways.len() < 2 || !ways.iter().all(|&p| blocks[p].exit == Exit::Jump(t) && open(&blocks[p], saved, words)) {
            continue;
        }
        let tail: Vec<Inst> = blocks[t].insts.drain(..=end).collect();
        for p in ways {
            blocks[p].insts.extend(tail.iter().cloned());
        }
    }
}
