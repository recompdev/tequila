//! Pass 2b: the question a loop begins with, asked once. The console compiler
//! moves it to the end of the lines before the loop and to the end of each
//! turn, and both lead to the same two places. Where the loop has other lines
//! before the answer matters, that leaves two places that are entered from
//! outside, and no start: the question goes back to be the start.

use super::blocks::{Block, Exit, Inst};
use super::values::{dominates, dominators, order};

/// Mends the loops that are entered at two places, where it was this.
pub fn asked_once(blocks: &mut Vec<Block>) {
    while let Some(all) = twice(blocks) {
        let head = blocks.len();
        let last = blocks[all[0]].insts.last().cloned();
        let (offset, exit) = (last.as_ref().map_or(0, Inst::offset), blocks[all[0]].exit);
        for b in all {
            blocks[b].insts.pop();
            blocks[b].exit = Exit::Jump(head);
        }
        blocks.push(Block { offset, insts: last.into_iter().collect(), exit });
    }
}

/// What a block asks and where the answers lead: the register, the place for
/// one that is not zero and the place for zero.
fn question(b: &Block) -> Option<(&str, usize, usize)> {
    let Exit::Branch { taken, next } = b.exit else { return None };
    let name = b.insts.last()?.name();
    let set = name.strip_suffix("nz").or(name.strip_suffix('1'));
    let clear = name.strip_suffix('z').or(name.strip_suffix('0'));
    set.map(|s| (s, taken, next)).or(clear.map(|s| (s, next, taken)))
}

/// Blocks that ask the same and lead to one of the two ways into a loop.
fn twice(blocks: &[Block]) -> Option<Vec<usize>> {
    let after: Vec<Vec<usize>> = blocks.iter().map(|b| b.exit.targets()).collect();
    let order = order(&after);
    let mut rank = vec![usize::MAX; blocks.len()];
    order.iter().enumerate().for_each(|(i, &b)| rank[b] = i);
    let mut before = vec![vec![]; blocks.len()];
    for &b in &order {
        after[b].iter().for_each(|&t| before[t].push(b));
    }
    let above = dominators(&order, &rank, &before);
    // The places a turn comes back to that are not the only way in.
    let mut ways_in = Vec::new();
    for &p in &order {
        ways_in.extend(after[p].iter().copied().filter(|&t| rank[t] <= rank[p] && !dominates(&above, t, p)));
    }
    let asks: Vec<(usize, _)> = order.iter().filter_map(|&b| Some((b, question(&blocks[b])?))).collect();
    let shared = |own: &(&str, usize, usize)| -> Vec<usize> { asks.iter().filter(|a| a.1 == *own).map(|a| a.0).collect() };
    let into = |&&(_, (_, a, b)): &&(usize, (&str, usize, usize))| ways_in.contains(&a) || ways_in.contains(&b);
    asks.iter().filter(into).map(|a| shared(&a.1)).find(|all| all.len() > 1)
}

#[cfg(test)]
mod tests {
    use super::super::blocks::blocks;
    use super::super::numbered;
    use super::*;

    /// The answers the other way round at the end of the turn.
    #[test]
    fn a_question_before_a_loop_and_at_its_end_is_its_start() {
        let words = [
            0x7D8A_0080u32, // v_cmp_ne_u32 vcc, 0, v0
            0xBF86_0001,    // s_cbranch_vccz +1
            0x7E02_0302,    // v_mov_b32 v1, v2
            0x7E06_0304,    // v_mov_b32 v3, v4
            0xBF06_8304,    // s_cmp_eq_u32 s4, 3
            0xBF85_0003,    // s_cbranch_scc1 +3
            0x7D88_0300,    // v_cmp_gt_u32 vcc, v0, v1
            0xBF87_FFFA,    // s_cbranch_vccnz -6
            0xBF82_FFFA,    // s_branch -6
            0xBF81_0000,
        ];
        let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let mut b = blocks(&code, false).unwrap();
        assert!(numbered(&b).is_err());
        asked_once(&mut b);
        let g = numbered(&b).unwrap();
        assert_eq!(g.loops.len(), 1);
        let asks = |b: &Block| b.insts.iter().any(|i| i.name().starts_with("s_cbranch_vcc"));
        assert_eq!(b.iter().filter(|b| asks(b)).count(), 1);
    }
}
