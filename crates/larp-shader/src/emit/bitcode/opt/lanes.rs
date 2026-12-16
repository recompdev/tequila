//! `LARP_DEDUP_QUAD_LANES` (default on; `0`, `off` or `false` turns it off):
//! one read of another lane's value for one value and lane, across blocks.
//!
//! The lowering of a compute program's sample with derivatives reads each
//! coordinate from lanes 0, 1 and 2 of its quad (`lower.rs`,
//! `Lower::quad_lanes`), once per sample, in the sample's block. Samples of
//! the same coordinates in several blocks read them again in each, and the
//! module's value reuse ([`super::Module::merge`]) keeps operations that
//! depend on the running lanes to their block. A read of a fixed lane
//! (`quadReadLaneAt`, `quadOp`, `waveReadLaneAt`) of one value is the same
//! read wherever the lanes that run it ran the dominating one with it:
//!
//! - The later read `U` is dominated by the earlier `D` with the same
//!   function and operands (the value read and the lane, both SSA values).
//! - Every natural loop that holds `D` holds `U`: in one pass of the loops,
//!   each lane at `U` came through `D` in the same pass with every other lane
//!   at `U`, so the lanes running `U` are among those that ran `D` and the
//!   value read is the one `D` read. (`U` after a loop that holds `D` would
//!   take, in each lane, `D` of the pass the lane left in, while the source
//!   lane may have left in another: kept.)
//!
//! A source lane that runs `U` then ran `D`, and `D` gave its value; one that
//! does not run `U` gives no defined value to `U` (D3D: undefined), and `D`'s
//! is one value it may give. Operations whose result depends on which lanes
//! run (`waveReadLaneFirst`, the wave sums, votes and ballots) are not
//! reads of a fixed lane and are left alone.

use super::{FxHashMap, Module, Op, V};

/// `LARP_DEDUP_QUAD_LANES`.
pub(crate) fn dedup_quad_lanes() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::emit::lower::env_switch_on("LARP_DEDUP_QUAD_LANES"))
}

thread_local! {
    /// The reads [`Module::dedup_lane_reads`] removed in this thread's last
    /// translation (`crate::emit::lane_reads_deduped`).
    pub(crate) static DEDUPED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Whether a function reads a fixed lane of its value operand: the lane is
/// an operand (a constant quad lane, a quad exchange, or a wave lane index).
fn fixed_lane_read(name: &str) -> bool {
    let Some(short) = name.strip_prefix("dx.op.") else { return false };
    let base = short.split('.').next().unwrap_or("");
    matches!(base, "quadReadLaneAt" | "quadOp" | "waveReadLaneAt")
}

impl Module {
    /// Each natural loop's header, for each block it holds.
    fn loops_of(&self, tree: &super::Tree) -> Vec<Vec<usize>> {
        let n = self.blocks.len();
        let mut loops = vec![Vec::new(); n];
        let mut seen = vec![usize::MAX; n];
        for &header in &tree.order {
            let tails: Vec<usize> =
                tree.preds[header].iter().copied().filter(|&p| Self::dominates(&tree.idom, header, p)).collect();
            if tails.is_empty() {
                continue;
            }
            let mut work = vec![header];
            seen[header] = header;
            for t in tails {
                if seen[t] != header {
                    seen[t] = header;
                    work.push(t);
                }
            }
            while let Some(b) = work.pop() {
                loops[b].push(header);
                if b == header {
                    continue;
                }
                for &p in &tree.preds[b] {
                    if seen[p] != header {
                        seen[p] = header;
                        work.push(p);
                    }
                }
            }
        }
        loops
    }

    /// See the module documentation. Returns how many reads were replaced.
    pub(super) fn dedup_lane_reads(&mut self) -> u32 {
        if self.blocks.is_empty() {
            return 0;
        }
        let reads: Vec<bool> = self.funcs.iter().map(|f| fixed_lane_read(&f.name)).collect();
        if !reads.iter().any(|&r| r) {
            return 0;
        }
        let tree = self.dominator_tree();
        let loops = self.loops_of(&tree);
        // Every loop holding `d` holds `u`.
        let within = |d: usize, u: usize| loops[d].iter().all(|h| loops[u].contains(h));
        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        // Scoped by the dominator tree: what each block's dominators read.
        let mut table: FxHashMap<(u32, Vec<V>), (u32, usize)> = FxHashMap::default();
        let mut undo: Vec<((u32, Vec<V>), Option<(u32, usize)>)> = Vec::new();
        // (block, undo mark, children walked)
        let mut stack: Vec<(usize, usize, bool)> = vec![(0, 0, false)];
        let resolve = |repl: &[Option<V>], v: V| match v {
            V::Inst(i) => repl[i as usize].unwrap_or(v),
            _ => v,
        };
        let mut removed = 0;
        while let Some(top) = stack.last_mut() {
            let (b, _, walked) = *top;
            if walked {
                let (_, mark, _) = stack.pop().expect("top");
                while undo.len() > mark {
                    let (key, old) = undo.pop().expect("above the mark");
                    match old {
                        Some(o) => table.insert(key, o),
                        None => table.remove(&key),
                    };
                }
                continue;
            }
            top.2 = true;
            top.1 = undo.len();
            for k in 0..self.blocks[b].body.len() {
                let i = self.blocks[b].body[k];
                let Op::Call(f, args) = &self.insts[i as usize].op else { continue };
                if !reads[*f as usize] {
                    continue;
                }
                let key = (*f, args.iter().map(|&a| resolve(&repl, a)).collect::<Vec<_>>());
                match table.get(&key) {
                    Some(&(d, db)) if within(db, b) => {
                        repl[i as usize] = Some(V::Inst(d));
                        removed += 1;
                    }
                    old => {
                        let old = old.copied();
                        table.insert(key.clone(), (i, b));
                        undo.push((key, old));
                    }
                }
            }
            for &c in tree.children[b].iter().rev() {
                stack.push((c, 0, false));
            }
        }
        if removed > 0 {
            self.rewrite_values(&repl);
            for blk in &mut self.blocks {
                blk.body.retain(|&i| repl[i as usize].is_none());
            }
        }
        DEDUPED.with(|n| n.set(n.get() + removed));
        removed
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{Attr, Op, Term, V};
    use crate::emit::shader::Shader;

    fn read(s: &mut Shader, block: usize, x: V, lane: u32) -> V {
        let k = s.m.i32(lane);
        let i32t = s.t.i32;
        s.op(block, "quadReadLaneAt.i32", Attr::NoUnwind, i32t, 122, &[x, k])
    }

    fn store(s: &mut Shader, block: usize, v: V) {
        let ptr = s.m.global("out", s.t.i32, 0);
        s.m.store(block, ptr, v);
    }

    fn calls(s: &Shader, name: &str) -> usize {
        s.m.blocks
            .iter()
            .flat_map(|b| &b.body)
            .filter(|&&i| matches!(&s.m.insts[i as usize].op, Op::Call(f, _) if s.m.funcs[*f as usize].name == name))
            .count()
    }

    /// A coordinate read across the quad in the entry block, then under a branch of a lane's
    /// own (`entry -> then -> join`, `entry -> join`).
    fn diamond(lane_again: u32) -> (Shader, V) {
        let mut s = Shader::new(false);
        s.threads = Some([8, 8, 1]);
        let e = s.entry;
        let k0 = s.m.i32(0);
        let i32t = s.t.i32;
        let x = s.op(e, "threadIdInGroup.i32", Attr::ReadNone, i32t, 95, &[k0]);
        let first = read(&mut s, e, x, 1);
        store(&mut s, e, first);
        let then = s.m.new_block();
        let join = s.m.new_block();
        let c = s.m.cmp(e, super::super::pred::EQ, x, k0);
        s.m.terminate(e, Term::CondBr(c, then, join));
        let again = read(&mut s, then, x, lane_again);
        store(&mut s, then, again);
        s.m.terminate(then, Term::Br(join));
        s.m.terminate(join, Term::Ret);
        (s, again)
    }

    #[test]
    fn a_dominated_read_of_the_same_lane_is_the_first() {
        let (mut s, again) = diamond(1);
        assert_eq!(s.m.dedup_lane_reads(), 1);
        assert_eq!(calls(&s, "dx.op.quadReadLaneAt.i32"), 1);
        let V::Inst(again) = again else { unreachable!() };
        assert!(!s.m.blocks.iter().any(|b| b.body.contains(&again)));
        // The store under the branch takes the entry block's read.
        let stored = s.m.blocks[1].body.iter().find_map(|&i| match s.m.insts[i as usize].op {
            Op::Store(_, v) => Some(v),
            _ => None,
        });
        assert!(matches!(stored, Some(V::Inst(i)) if s.m.blocks[0].body.contains(&i)));
    }

    #[test]
    fn another_lane_or_a_sibling_block_reads_again() {
        let (mut s, _) = diamond(2);
        assert_eq!(s.m.dedup_lane_reads(), 0);
        // Two arms: neither dominates the other.
        let mut s = Shader::new(false);
        s.threads = Some([8, 8, 1]);
        let e = s.entry;
        let k0 = s.m.i32(0);
        let i32t = s.t.i32;
        let x = s.op(e, "threadIdInGroup.i32", Attr::ReadNone, i32t, 95, &[k0]);
        let (a, b, join) = (s.m.new_block(), s.m.new_block(), s.m.new_block());
        let c = s.m.cmp(e, super::super::pred::EQ, x, k0);
        s.m.terminate(e, Term::CondBr(c, a, b));
        for arm in [a, b] {
            let r = read(&mut s, arm, x, 1);
            store(&mut s, arm, r);
            s.m.terminate(arm, Term::Br(join));
        }
        s.m.terminate(join, Term::Ret);
        assert_eq!(s.m.dedup_lane_reads(), 0);
    }

    #[test]
    fn lane_dependent_wave_operations_are_left_alone() {
        let mut s = Shader::new(false);
        s.threads = Some([8, 8, 1]);
        let e = s.entry;
        let k0 = s.m.i32(0);
        let i32t = s.t.i32;
        let x = s.op(e, "threadIdInGroup.i32", Attr::ReadNone, i32t, 95, &[k0]);
        let first = s.op(e, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[x]);
        store(&mut s, e, first);
        let then = s.m.new_block();
        let c = s.m.cmp(e, super::super::pred::EQ, x, k0);
        s.m.terminate(e, Term::CondBr(c, then, then));
        let again = s.op(then, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[x]);
        store(&mut s, then, again);
        s.m.terminate(then, Term::Ret);
        assert_eq!(s.m.dedup_lane_reads(), 0);
    }

    /// `entry -> header <-> body`, `header -> after`: reads in `entry`, the loop's `body`
    /// and `after`, as `at` says.
    fn looped(at: [usize; 2]) -> u32 {
        let mut s = Shader::new(false);
        s.threads = Some([8, 8, 1]);
        let e = s.entry;
        let i32t = s.t.i32;
        let (k0, k1) = (s.m.i32(0), s.m.i32(1));
        let x = s.op(e, "threadIdInGroup.i32", Attr::ReadNone, i32t, 95, &[k0]);
        let (header, body, after) = (s.m.new_block(), s.m.new_block(), s.m.new_block());
        s.m.terminate(e, Term::Br(header));
        let n = s.m.phi(header, i32t);
        let next = s.m.bin(body, super::super::Bin::Add, n, k1);
        s.m.set_phi(n, vec![(k0, e), (next, body)]);
        let more = s.m.cmp(header, super::super::pred::IULT, n, x);
        s.m.terminate(header, Term::CondBr(more, body, after));
        s.m.terminate(body, Term::Br(header));
        s.m.terminate(after, Term::Ret);
        let blocks = [e, body, after];
        for b in at {
            let r = read(&mut s, blocks[b], x, 1);
            store(&mut s, blocks[b], r);
        }
        s.m.dedup_lane_reads()
    }

    #[test]
    fn reads_across_loops() {
        // Before the loop, then in it: each lane in the loop read it before.
        assert_eq!(looped([0, 1]), 1);
        // Before the loop, then after it.
        assert_eq!(looped([0, 2]), 1);
        // In the loop, then after it (lanes leave the loop in different passes): kept.
        // (The loop body does not dominate the exit here; a header read does.)
        let mut s = Shader::new(false);
        s.threads = Some([8, 8, 1]);
        let e = s.entry;
        let i32t = s.t.i32;
        let (k0, k1) = (s.m.i32(0), s.m.i32(1));
        let x = s.op(e, "threadIdInGroup.i32", Attr::ReadNone, i32t, 95, &[k0]);
        let (header, body, after) = (s.m.new_block(), s.m.new_block(), s.m.new_block());
        s.m.terminate(e, Term::Br(header));
        let n = s.m.phi(header, i32t);
        let r = read(&mut s, header, x, 1);
        store(&mut s, header, r);
        let next = s.m.bin(body, super::super::Bin::Add, n, k1);
        s.m.set_phi(n, vec![(k0, e), (next, body)]);
        let more = s.m.cmp(header, super::super::pred::IULT, n, x);
        s.m.terminate(header, Term::CondBr(more, body, after));
        s.m.terminate(body, Term::Br(header));
        let r = read(&mut s, after, x, 1);
        store(&mut s, after, r);
        s.m.terminate(after, Term::Ret);
        assert_eq!(s.m.dedup_lane_reads(), 0);
    }
}
