//! Pass 3b: a store that ends two arms, each with a resource of its own, is
//! written once by the console compiler: the arms load their descriptor into
//! the same registers and jump to the one line. A source has no resource that
//! two ways bring, so the lines up to the last one that uses it go back to the
//! end of each way.

use super::blocks::{Block, Exit, Inst};
use super::gfx10::{Fields, Operand};
use super::registers::Reg;
use super::values::{Graph, Line, NEVER, Num, Origin};

/// The registers of a line that hold descriptors.
fn descriptors(inst: &Inst) -> Vec<Reg> {
    let ops = match &inst.fields {
        Fields::Buffer { rsrc, .. } => vec![rsrc],
        Fields::Image { rsrc, sampler, .. } => [rsrc].into_iter().chain(sampler).collect(),
        Fields::Smem { base, .. } if inst.name().starts_with("s_buffer_load") => vec![base],
        _ => vec![],
    };
    let first = |o: &Operand| if let Operand::Scalar { code, .. } = *o { Some(Reg::scalar(code)) } else { None };
    ops.into_iter().filter_map(first).collect()
}

/// The number a word was moved from, however many scalar registers it went
/// through: an arm that needs more of them moves a descriptor aside and back.
fn moved_from(g: &Graph, blocks: &[Block], mut n: Num) -> Num {
    while let Some(&Origin::Line { block, line }) = g.origin.get(n.0 as usize)
        && blocks[block].insts[line].is_scalar_copy()
        && let l = &g.lines[block][line]
        && let Some(word) = l.writes.iter().position(|w| w.1 == n)
    {
        n = l.reads[word].1;
    }
    n
}

/// Whether `a` and `b` are the same word, or one loaded in two arms.
fn alike(g: &Graph, blocks: &[Block], a: Num, b: Num) -> bool {
    let [a, b] = [a, b].map(|n| moved_from(g, blocks, n));
    if a == b {
        return true;
    }
    let load = |n: Num| -> Option<(&Inst, &Line, usize)> {
        let Origin::Line { block, line } = *g.origin.get(n.0 as usize)? else { return None };
        let (inst, l) = (&blocks[block].insts[line], &g.lines[block][line]);
        let word = l.writes.iter().position(|w| w.1 == n)?;
        matches!(inst.fields, Fields::Smem { .. }).then_some((inst, l, word))
    };
    let (Some((x, lx, kx)), Some((y, ly, ky))) = (load(a), load(b)) else { return false };
    let from = |i: &Inst| if let Fields::Smem { base, offset, soffset, .. } = i.fields { Some((base, offset, soffset)) } else { None };
    x.name() == y.name() && kx == ky && from(x) == from(y) && lx.reads == ly.reads
}

/// The last line of `b` that uses a descriptor joined at its start.
fn last_use(g: &Graph, blocks: &[Block], b: usize) -> Option<usize> {
    if g.before[b].iter().any(|&p| g.goes_back(p, b)) {
        return None;
    }
    let joined = |n: Num| {
        let Some(&Origin::Phi { block, phi }) = g.origin.get(n.0 as usize) else { return false };
        let args = &g.phis[block][phi].args;
        block == b && args.iter().all(|&a| a != NEVER) && args.iter().any(|&a| !alike(g, blocks, a, args[0]))
    };
    let uses = |(k, i): (usize, &Inst)| {
        let own = |r: Reg| g.lines[b][k].read(r).is_some_and(joined);
        descriptors(i).into_iter().any(own).then_some(k)
    };
    blocks[b].insts.iter().enumerate().filter_map(uses).next_back()
}

/// Gives the ways into such blocks their own lines; whether there was one.
/// Those that touch each other wait: the program is numbered again first.
pub fn apart(blocks: &mut Vec<Block>, g: &Graph) -> bool {
    let mut touched = vec![false; blocks.len()];
    let mut found = false;
    for &b in &g.order {
        let near = || g.before[b].iter().chain([&b]);
        if near().any(|&n| touched[n]) {
            continue;
        }
        let Some(last) = last_use(g, blocks, b) else { continue };
        near().for_each(|&n| touched[n] = true);
        found = true;
        split(blocks, g, b, last);
    }
    found
}

fn split(blocks: &mut Vec<Block>, g: &Graph, b: usize, last: usize) {
    let after = blocks[b].insts.split_off(last + 1);
    let rest = blocks.len();
    let offset = after.first().map_or(blocks[b].offset, Inst::offset);
    let exit = std::mem::replace(&mut blocks[b].exit, Exit::Jump(rest));
    blocks.push(Block { offset, insts: after, exit });
    for &p in &g.before[b][1..] {
        let own = blocks.len();
        blocks.push(blocks[b].clone());
        match &mut blocks[p].exit {
            Exit::Jump(t) => *t = own,
            Exit::Branch { taken, next } => {
                for t in [taken, next].into_iter().filter(|t| **t == b) {
                    *t = own;
                }
            }
            Exit::End => {}
        }
    }
}
