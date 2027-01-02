//! Takes the blocks out of loops that hold nothing but phis and a jump.
//!
//! An arm that only says what the joins hold, or only leaves the loop, is such
//! a block. The AMD driver keeps what the phis behind it get in registers of
//! their own on each such way, and round again they all count.
//!
//! Only in loops and on the ways out of them. Elsewhere there is little to
//! gain, and without the empty arm in front of a long rest the driver may write
//! that rest out twice, reads and all.

use super::module::{Block, Module, Op, Term, V, successors};
use std::ops::Range;

impl Module {
    /// Every way through such a block goes on to where the block jumps. Its
    /// phis go with it where only phis there read them.
    pub fn shorten(&mut self) {
        let mut ways = vec![Vec::new(); self.blocks.len()];
        for &b in &self.order {
            for to in successors(self.term(b)) {
                ways[to.0 as usize].push(b);
            }
        }
        let (inside, head) = self.loops(&ways);
        let mut reads = self.reads();
        let mut gone = vec![false; self.blocks.len()];
        for b in self.order.clone() {
            let Term::Br(to) = self.term(b) else { continue };
            let from = &ways[b.0 as usize];
            let of_a_loop = inside[b.0 as usize] || from.iter().any(|p| inside[p.0 as usize]);
            // A phi has one answer for a block, whichever way comes from it.
            let apart = from.iter().all(|p| !ways[to.0 as usize].contains(p));
            let only_jumps = self.phis(b) == self.lines(b);
            // The one way in and the one jump back of a loop stay.
            let round_a_head = head[b.0 as usize] || head[to.0 as usize];
            if !of_a_loop || !apart || !only_jumps || round_a_head || !self.read_there_alone(b, to, &reads) {
                continue;
            }
            let from = std::mem::take(&mut ways[b.0 as usize]);
            for i in self.phis(to) {
                self.lead(i, b, &from, &mut reads);
            }
            let turn = |t: Block| if t == b { to } else { t };
            for &p in &from {
                self.blocks[p.0 as usize].term = Some(match self.term(p) {
                    Term::Br(t) => Term::Br(turn(t)),
                    Term::CondBr(c, x, y) => Term::CondBr(c, turn(x), turn(y)),
                    Term::Ret => unreachable!("it leads to a block"),
                });
            }
            let there = &mut ways[to.0 as usize];
            there.retain(|&p| p != b);
            there.extend(from);
            gone[b.0 as usize] = true;
        }
        self.order.retain(|b| !gone[b.0 as usize]);
    }

    fn term(&self, b: Block) -> Term {
        self.blocks[b.0 as usize].term.expect("every block has its end")
    }

    pub(super) fn lines(&self, b: Block) -> Range<usize> {
        let b = &self.blocks[b.0 as usize];
        b.start.unwrap_or(b.end) as usize..b.end as usize
    }

    /// Which blocks are in a loop, and which are the head of one.
    fn loops(&self, ways: &[Vec<Block>]) -> (Vec<bool>, Vec<bool>) {
        let mut place = vec![0; ways.len()];
        self.order.iter().enumerate().for_each(|(n, b)| place[b.0 as usize] = n);
        let (mut inside, mut head) = (vec![false; ways.len()], vec![false; ways.len()]);
        // The head of a loop comes before those of the loops in it.
        for &h in &self.order {
            let back = ways[h.0 as usize].iter().filter(|b| place[b.0 as usize] >= place[h.0 as usize]);
            let mut open: Vec<Block> = back.copied().collect();
            if open.is_empty() {
                continue;
            }
            (head[h.0 as usize], inside[h.0 as usize]) = (true, true);
            while let Some(b) = open.pop() {
                if !std::mem::replace(&mut inside[b.0 as usize], true) {
                    open.extend(&ways[b.0 as usize]);
                }
            }
        }
        (inside, head)
    }

    /// The phis a block begins with.
    fn phis(&self, b: Block) -> Range<usize> {
        let all = self.lines(b);
        let count = self.insts[all.clone()].iter().take_while(|i| matches!(i.op, Op::Phi(_))).count();
        all.start..all.start + count
    }

    /// How often each line is read.
    fn reads(&self) -> Vec<u32> {
        let mut reads = vec![0; self.insts.len()];
        let mut read = |v: V| {
            if let V::Inst(i) = v {
                reads[i as usize] += 1;
            }
        };
        for &b in &self.order {
            self.insts[self.lines(b)].iter().for_each(|i| self.operands(&i.op, &mut read));
            if let Term::CondBr(c, ..) = self.term(b) {
                read(c);
            }
        }
        reads
    }

    /// Whether the phis of `b` are read by those of `to` alone, on the way from
    /// `b`.
    fn read_there_alone(&self, b: Block, to: Block, reads: &[u32]) -> bool {
        let own = self.lines(b);
        let mut there = vec![0; own.len()];
        for i in self.phis(to) {
            for &(v, from) in &self.edges[self.ways(i)] {
                if let V::Inst(v) = v
                    && from == b
                    && own.contains(&(v as usize))
                {
                    there[v as usize - own.start] += 1;
                }
            }
        }
        there == reads[own]
    }

    /// Phi `i` gets on the ways `from` what it had from `b`, which they led to.
    fn lead(&mut self, i: usize, b: Block, from: &[Block], reads: &mut [u32]) {
        let own = self.lines(b);
        let mut ways = Vec::with_capacity(self.ways(i).len() + from.len());
        for &(v, at) in &self.edges[self.ways(i)] {
            if at != b {
                ways.push((v, at));
                continue;
            }
            for &p in from {
                let v = match v {
                    V::Inst(phi) if own.contains(&(phi as usize)) => {
                        let all = &self.edges[self.ways(phi as usize)];
                        all.iter().find(|w| w.1 == p).expect("a phi has a value for each way in").0
                    }
                    _ => v,
                };
                if let V::Inst(v) = v {
                    reads[v as usize] += 1;
                }
                ways.push((v, p));
            }
        }
        self.set_phi(V::Inst(i as u32), &ways);
    }

    /// The ways of phi `i` in [`Self::edges`].
    fn ways(&self, i: usize) -> Range<usize> {
        let Op::Phi(ways) = self.insts[i].op else { unreachable!("{i} is no phi") };
        ways.range()
    }
}

#[cfg(test)]
#[path = "jumps_tests.rs"]
mod tests;
