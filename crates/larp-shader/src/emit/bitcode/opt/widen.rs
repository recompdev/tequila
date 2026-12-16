//! `LARP_WIDEN_32_GROUPS` (default on; `0`, `off` or `false` turns it off):
//! a compute program of one-wave (32-thread) groups runs as host groups of
//! two console groups.
//!
//! Ada (SM 8.9) keeps at most 24 thread groups on an SM, and 48 warps: a
//! program of 32-thread groups never has more than half of its warps there,
//! whatever its registers. The host dispatches the console's group counts
//! (`larp-gpu` `draw.rs`: a host group runs one console group, whatever its
//! own size), so a widened program declares a group twice as large along one
//! axis `d` and each host group runs console groups `2g` and `2g + 1` along
//! it: its console group is `2 * groupId(d) + threadIdInGroup(d) / t(d)` and
//! its place in it `threadIdInGroup(d) % t(d)`. Each host wave is then one
//! whole console group (`d` is the highest axis of more than one thread, so
//! the flat index's top bit is the one that picks the console group).
//!
//! The host groups of the second half of the dispatch run console groups the
//! console never ran (`c(d) >= G(d)`): they must leave without any effect.
//! The program is widened only where that is proved of the module:
//!
//! - no group-shared memory, barrier, wave or quad operation, derivative or
//!   implicit-level sample (nothing a lane shares with its group or wave);
//! - `d` is not x (a program of groups in a row is the kind dispatched by a
//!   count the GPU wrote, whose capacity a bound may name), and the program
//!   does not read the host's group base (`USER_GROUP_BASE`, of x anyway);
//! - every store, atomic or other write is dominated by the taken side of a
//!   branch whose condition says `X(d) < B`, where `X(d)` is exactly the
//!   console's dispatch-thread coordinate `groupId(d) * t(d) + threadIdInGroup(d)`
//!   (no offset added) and `B` is uniform for the dispatch: built of
//!   constants, constant-buffer reads (user data, root and promoted CBVs) and
//!   resource sizes alone, never of a buffer or texture read (a tile list or
//!   count);
//! - every read whose address depends on a thread or group id is dominated
//!   by such a branch too (a raw view has no bounds check), and reads before
//!   it are of the same address for every thread.
//!
//! A console group past the dispatch has `X(d) >= G(d) * t(d)`, and the
//! premise is the one the console code itself rests on: a bound on the
//! dispatch-thread coordinate is one the dispatch covers (`B <= G(d) * t(d)`:
//! the title dispatches `ceil(B / t(d))` groups or more), so it fails there.
//! The console groups that ran on the console compute exactly what they did:
//! every id they read is the console's.

use super::{Attr, Bin, Effect, FxHashMap, Module, Op, Term, V, pred};

/// `LARP_WIDEN_32_GROUPS`.
pub(crate) fn widen_32_groups() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::emit::lower::env_switch_on("LARP_WIDEN_32_GROUPS"))
}

thread_local! {
    /// The host group of this thread's last translation, where it widened
    /// one (`crate::emit::widened_group`).
    pub(crate) static WIDENED: std::cell::Cell<Option<[u32; 3]>> = const { std::cell::Cell::new(None) };
}

/// DXIL opcodes of the compute ids.
const THREAD_ID: u32 = 93;
const GROUP_ID: u32 = 94;
const THREAD_ID_IN_GROUP: u32 = 95;
const FLAT_THREAD_ID: u32 = 96;
/// `tertiary.i32` opcodes of a multiply-add.
const IMAD: u64 = 48;
const UMAD: u64 = 49;

/// What a function is for the widening.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// No bearing (arithmetic, handles, constant buffers, ...).
    Other,
    /// A compute id (by its DXIL opcode).
    Id(u32),
    /// Shares values or work with the group, the wave or the quad.
    Shared,
}

fn kind(name: &str) -> Kind {
    let Some(short) = name.strip_prefix("dx.op.") else { return Kind::Shared };
    let base = short.split('.').next().unwrap_or("");
    match base {
        "threadId" => Kind::Id(THREAD_ID),
        "groupId" => Kind::Id(GROUP_ID),
        "threadIdInGroup" => Kind::Id(THREAD_ID_IN_GROUP),
        "flattenedThreadIdInGroup" => Kind::Id(FLAT_THREAD_ID),
        _ if base.starts_with("wave") || base.starts_with("quad") || base.starts_with("deriv") => Kind::Shared,
        "barrier" | "calculateLOD" | "sample" | "sampleBias" | "sampleCmp" | "sampleCmpBias" => Kind::Shared,
        _ => Kind::Other,
    }
}

impl Module {
    /// The id call `v` is, by opcode and axis.
    fn id_call(&self, kinds: &[Kind], v: V) -> Option<(u32, u64)> {
        let Some(Op::Call(f, args)) = self.op_of(v) else { return None };
        let Kind::Id(code) = kinds[*f as usize] else { return None };
        let axis = match code {
            FLAT_THREAD_ID => 0,
            _ => self.int_k(*args.get(1)?)?.1,
        };
        Some((code, axis))
    }

    /// Whether `v` is exactly `groupId(d) * t + threadIdInGroup(d)`, or
    /// `threadId(d)`, as the module writes it.
    fn is_dispatch_coord(&self, kinds: &[Kind], v: V, d: u64, t: u32) -> bool {
        let group = |v: V| {
            let shift = t.trailing_zeros();
            match self.op_of(v) {
                Some(&Op::Bin(Bin::Shl, g, k)) => {
                    self.int_k(k).is_some_and(|(_, k)| k == u64::from(shift))
                        && self.id_call(kinds, g) == Some((GROUP_ID, d))
                }
                Some(&Op::Bin(Bin::Mul, a, b)) => {
                    let (g, k) = if self.int_k(a).is_some() { (b, a) } else { (a, b) };
                    self.int_k(k).is_some_and(|(_, k)| k == u64::from(t))
                        && self.id_call(kinds, g) == Some((GROUP_ID, d))
                }
                _ => false,
            }
        };
        let local = |v: V| self.id_call(kinds, v) == Some((THREAD_ID_IN_GROUP, d));
        match self.op_of(v) {
            Some(&Op::Bin(Bin::Add | Bin::Or, a, b)) => (group(a) && local(b)) || (group(b) && local(a)),
            Some(Op::Call(f, args)) if matches!(kinds[*f as usize], Kind::Other) => {
                // tertiary.i32 (U/I)Mad(groupId, t, threadIdInGroup)
                let name = &self.funcs[*f as usize].name;
                if name != "dx.op.tertiary.i32" {
                    return false;
                }
                let &[code, a, b, c] = args.as_slice() else { return false };
                let code = self.int_k(code).map(|(_, k)| k);
                if !matches!(code, Some(IMAD | UMAD)) || !local(c) {
                    return false;
                }
                let (g, k) = if self.int_k(a).is_some() { (b, a) } else { (a, b) };
                self.int_k(k).is_some_and(|(_, k)| k == u64::from(t)) && self.id_call(kinds, g) == Some((GROUP_ID, d))
            }
            _ => self.id_call(kinds, v) == Some((THREAD_ID, d)),
        }
    }

    /// Whether `v` is one value for the whole dispatch: constants, constant
    /// buffer reads and resource sizes, and arithmetic of them.
    fn dispatch_uniform(&self, kinds: &[Kind], v: V, depth: u32) -> bool {
        if depth > 24 {
            return false;
        }
        match v {
            V::Const(_) => true,
            V::Inst(i) => match &self.insts[i as usize].op {
                Op::Bin(_, a, b) | Op::Cmp(_, a, b) => {
                    self.dispatch_uniform(kinds, *a, depth + 1) && self.dispatch_uniform(kinds, *b, depth + 1)
                }
                Op::Cast(_, a) => self.dispatch_uniform(kinds, *a, depth + 1),
                Op::Select(c, a, b) => [*c, *a, *b].iter().all(|&x| self.dispatch_uniform(kinds, x, depth + 1)),
                Op::Extract(agg, _) => match self.op_of(*agg) {
                    Some(Op::Call(f, _)) => {
                        let name = self.funcs[*f as usize].name.as_str();
                        name.starts_with("dx.op.cbufferLoadLegacy.") || name.starts_with("dx.op.getDimensions")
                    }
                    _ => false,
                },
                Op::Call(f, args) => {
                    let name = self.funcs[*f as usize].name.as_str();
                    // Pure arithmetic of uniform values (unary, binary, tertiary, ...).
                    self.funcs[*f as usize].attr == Some(Attr::ReadNone)
                        && kinds[*f as usize] == Kind::Other
                        && !name.starts_with("dx.op.createHandle")
                        && !name.starts_with("dx.op.annotateHandle")
                        && args.iter().all(|&a| self.dispatch_uniform(kinds, a, depth + 1))
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// Whether `cond` being `taken` says `X(d) < B` ([`Self::is_dispatch_coord`],
    /// [`Self::dispatch_uniform`]).
    fn says_inside(&self, kinds: &[Kind], cond: V, taken: bool, d: u64, t: u32, depth: u32) -> bool {
        if depth > 8 {
            return false;
        }
        let coord = |v: V| self.is_dispatch_coord(kinds, v, d, t);
        let bound = |v: V| self.dispatch_uniform(kinds, v, 0);
        match self.op_of(cond) {
            // `X` is below 2^31 (65535 groups of at most 1024 threads), so a
            // signed compare of it is the unsigned one where the bound is
            // not negative, and never true where it is.
            Some(&Op::Cmp(p, a, b)) => match (p, taken) {
                (pred::IULT | pred::SLT, true) | (pred::IUGE | pred::SGE, false) => coord(a) && bound(b),
                (pred::IUGT | pred::SGT, true) | (pred::IULE | pred::SLE, false) => coord(b) && bound(a),
                _ => false,
            },
            Some(&Op::Bin(Bin::And, a, b)) if taken => {
                self.says_inside(kinds, a, true, d, t, depth + 1) || self.says_inside(kinds, b, true, d, t, depth + 1)
            }
            Some(&Op::Bin(Bin::Or, a, b)) if !taken => {
                self.says_inside(kinds, a, false, d, t, depth + 1) || self.says_inside(kinds, b, false, d, t, depth + 1)
            }
            Some(&Op::Bin(Bin::Xor, a, b)) => {
                let one = |v: V| self.int_k(v) == Some((1, 1));
                if one(b) {
                    self.says_inside(kinds, a, !taken, d, t, depth + 1)
                } else if one(a) {
                    self.says_inside(kinds, b, !taken, d, t, depth + 1)
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    /// Whether `v` depends on a thread or group id (through any operand, joins included).
    fn reads_ids(&self, kinds: &[Kind], v: V, memo: &mut FxHashMap<u32, bool>) -> bool {
        let V::Inst(root) = v else { return false };
        if let Some(&r) = memo.get(&root) {
            return r;
        }
        // Iterative walk; a value in a cycle of joins counts once.
        let mut stack = vec![root];
        let mut seen = vec![root];
        let mut found = false;
        while let Some(i) = stack.pop() {
            if let Some(&r) = memo.get(&i) {
                if r {
                    found = true;
                    break;
                }
                continue;
            }
            let op = &self.insts[i as usize].op;
            if let Op::Call(f, _) = op
                && matches!(kinds[*f as usize], Kind::Id(_))
            {
                found = true;
                break;
            }
            let mut push = |x: V| {
                if let V::Inst(j) = x
                    && !seen.contains(&j)
                {
                    seen.push(j);
                    stack.push(j);
                }
            };
            match op {
                Op::Phi(incoming) => incoming.iter().for_each(|&(x, _)| push(x)),
                _ => super::for_each_operand(op, &mut push),
            }
        }
        if !found {
            for i in seen {
                memo.insert(i, false);
            }
        }
        memo.insert(root, found);
        found
    }

    /// The host thread group, and the module rewritten for it, where a
    /// compute program of `threads` (32 threads, no group-shared memory)
    /// widens ([`self`]); `None` (the module as it was) otherwise.
    /// `group_base`: the program reads the host's group base.
    pub(crate) fn widen_thread_groups(&mut self, threads: [u32; 3], group_base: bool) -> Option<[u32; 3]> {
        WIDENED.with(|w| w.set(None));
        if threads.iter().product::<u32>() != 32 || group_base || self.blocks.is_empty() {
            return None;
        }
        if self.globals.iter().any(|g| g.space == 3) {
            return None;
        }
        let kinds: Vec<Kind> = self.funcs.iter().map(|f| if f.body { Kind::Other } else { kind(&f.name) }).collect();
        let reached = self.reached();
        let mut ids = Vec::new();
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &i in &blk.body {
                if let Op::Call(f, _) = &self.insts[i as usize].op {
                    match kinds[*f as usize] {
                        Kind::Shared => return None,
                        Kind::Id(_) => ids.push(i),
                        Kind::Other => {}
                    }
                }
                if let Op::Load(p) | Op::Store(p, _) | Op::AtomicRmw(_, p, _) | Op::CmpXchg(p, _, _) =
                    &self.insts[i as usize].op
                    && self.pointer_space(*p) == Some(3)
                {
                    return None;
                }
            }
        }
        // The axis: the highest of more than one thread (its top bit is the
        // flat index's), not x.
        let d = (0..3).rev().find(|&a| threads[a] > 1)?;
        if d == 0 {
            return None;
        }
        let t = threads[d];
        let tree = self.dominator_tree();
        // The blocks inside a guard on axis `d`: dominated by the taken side
        // of a branch that says `X(d) < B`, which only its branch enters.
        let mut inside = vec![false; self.blocks.len()];
        for &b in &tree.order {
            let Some(Term::CondBr(c, yes, no)) = self.blocks[b].term else { continue };
            if yes == no {
                continue;
            }
            for (side, taken) in [(yes, true), (no, false)] {
                if tree.preds[side].len() == 1
                    && tree.preds[side][0] == b
                    && self.says_inside(&kinds, c, taken, d as u64, t, 0)
                {
                    inside[side] = true;
                }
            }
        }
        // Inherit down the dominator tree (order: dominators first).
        for &b in &tree.order[1..] {
            if inside[tree.idom[b]] {
                inside[b] = true;
            }
        }
        if !inside.iter().any(|&x| x) {
            return None;
        }
        let effects = self.effects();
        let mut memo = FxHashMap::default();
        for &b in &tree.order {
            if inside[b] {
                continue;
            }
            for &i in &self.blocks[b].body {
                if self.has_effect(&effects, i) {
                    return None;
                }
                let reads = match &self.insts[i as usize].op {
                    Op::Load(_) => true,
                    Op::Call(f, _) => effects[*f as usize] != Effect::Pure,
                    _ => false,
                };
                if reads && self.reads_ids(&kinds, V::Inst(i), &mut memo) {
                    return None;
                }
            }
        }
        let mut host = threads;
        host[d] = 2 * t;
        self.remap_ids(&kinds, &ids, threads, d);
        WIDENED.with(|w| w.set(Some(host)));
        Some(host)
    }

    /// The address space of pointer `p` (a global, or an element of one).
    fn pointer_space(&self, p: V) -> Option<u32> {
        match p {
            V::Global(g) => Some(self.globals[g as usize].space),
            V::Inst(i) => match &self.insts[i as usize].op {
                Op::Gep(_, base, _) => self.pointer_space(*base),
                _ => None,
            },
            _ => None,
        }
    }

    /// Rewrites the ids `ids` (calls) of a program of `threads` run in host
    /// groups twice as large along `d`: a prologue at the top of the entry
    /// block computes the console's ids from the host's, for the ids the
    /// program reads.
    fn remap_ids(&mut self, kinds: &[Kind], ids: &[u32], threads: [u32; 3], d: usize) {
        let e = 0usize;
        let first_new = self.insts.len();
        let i32t = self.int(32);
        let t = threads[d];
        let reads = |code: u32, axis: Option<usize>| {
            ids.iter().any(|&i| {
                self.id_call(kinds, V::Inst(i))
                    .is_some_and(|(c, a)| c == code && axis.is_none_or(|axis| a as usize == axis))
            })
        };
        let (wants_group, wants_local, wants_flat) =
            (reads(GROUP_ID, Some(d)), reads(THREAD_ID_IN_GROUP, Some(d)), reads(FLAT_THREAD_ID, None));
        let axis_k = |m: &mut Self, a: usize| m.i32(a as u32);
        // The console's place in its group along `d`: the host's, less the top bit.
        let console_local = |m: &mut Self, a: usize| {
            let k = axis_k(m, a);
            let host = m.emit_dx_op(e, "threadIdInGroup.i32", Attr::ReadNone, i32t, THREAD_ID_IN_GROUP, &[k]);
            if a == d {
                let mask = m.i32(t - 1);
                m.bin(e, Bin::And, host, mask)
            } else {
                host
            }
        };
        let local = (wants_local || wants_flat).then(|| console_local(self, d));
        // The console's group along `d`: two per host group, by that top bit.
        let group = wants_group.then(|| {
            let k = axis_k(self, d);
            let host_group = self.emit_dx_op(e, "groupId.i32", Attr::ReadNone, i32t, GROUP_ID, &[k]);
            let host_local = self.emit_dx_op(e, "threadIdInGroup.i32", Attr::ReadNone, i32t, THREAD_ID_IN_GROUP, &[k]);
            let shift = self.i32(t.trailing_zeros());
            let half = self.bin(e, Bin::LShr, host_local, shift);
            let one = self.i32(1);
            let twice = self.bin(e, Bin::Shl, host_group, one);
            self.bin(e, Bin::Or, twice, half)
        });
        // x + tx * (y + ty * z), of the console's local ids.
        let flat = wants_flat.then(|| {
            let ids: Vec<V> = (0..3).map(|a| if a == d { local.expect("made") } else { console_local(self, a) }).collect();
            let (tx, ty) = (self.i32(threads[0]), self.i32(threads[1]));
            let zy = self.bin(e, Bin::Mul, ids[2], ty);
            let row = self.bin(e, Bin::Add, zy, ids[1]);
            let rows = self.bin(e, Bin::Mul, row, tx);
            self.bin(e, Bin::Add, rows, ids[0])
        });
        // The prologue goes to the top of the entry block.
        let body = &mut self.blocks[e].body;
        let new: Vec<u32> = body.iter().copied().filter(|&i| i as usize >= first_new).collect();
        body.retain(|&i| (i as usize) < first_new);
        body.splice(0..0, new);
        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        for &i in ids {
            let Some((code, axis)) = self.id_call(kinds, V::Inst(i)) else { continue };
            repl[i as usize] = match code {
                GROUP_ID if axis as usize == d => group,
                THREAD_ID_IN_GROUP if axis as usize == d => local,
                FLAT_THREAD_ID => flat,
                // threadId(d) = (2g + l / t) * t + l % t: the console's as it is.
                _ => None,
            };
        }
        self.rewrite_values(&repl);
        for blk in &mut self.blocks {
            blk.body.retain(|&i| repl[i as usize].is_none());
        }
        self.drop_dead();
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{Attr, Bin, Op, Term, V, pred};
    use crate::emit::shader::Shader;

    /// How the test program bounds its dispatch-thread row.
    #[derive(Clone, Copy, PartialEq)]
    enum Bound {
        /// A constant-buffer dword (the image's height).
        Constant,
        /// A dword read from a buffer (a tile list's or a count's).
        Buffer,
        /// None: every thread stores.
        None,
    }

    struct Made {
        s: Shader,
        /// The store's block, and the id calls of the console's row.
        body: usize,
        group_y: V,
        local_y: V,
    }

    /// A compute program of 8x4 threads: `y = groupId(1) * 4 + threadIdInGroup(1)` (plus
    /// `offset` when given), `if (y >= H) return;` (by `bound`), then a store of `y`.
    fn program(bound: Bound, offset: bool) -> Made {
        let mut s = Shader::new(false);
        s.threads = Some([8, 4, 1]);
        let i32t = s.t.i32;
        let e = s.entry;
        let (k0, k1, k2) = (s.m.i32(0), s.m.i32(1), s.m.i32(2));
        let group_y = s.op(e, "groupId.i32", Attr::ReadNone, i32t, 94, &[k1]);
        let local_y = s.op(e, "threadIdInGroup.i32", Attr::ReadNone, i32t, 95, &[k1]);
        let row = s.m.bin(e, Bin::Shl, group_y, k2);
        let mut y = s.m.bin(e, Bin::Add, row, local_y);
        if offset {
            let seven = s.m.i32(7);
            y = s.m.bin(e, Bin::Add, y, seven);
        }
        let handle = s.m.undef(s.t.handle);
        let height = match bound {
            Bound::Constant | Bound::None => {
                let read = s.op(e, "cbufferLoadLegacy.i32", Attr::ReadOnly, s.t.cbuf_ret, 59, &[handle, k0]);
                s.m.extract(e, read, 1)
            }
            Bound::Buffer => {
                let undef = s.m.undef(i32t);
                let mask = s.m.i8(1);
                let four = s.m.i32(4);
                let read =
                    s.op(e, "rawBufferLoad.i32", Attr::ReadOnly, s.t.res_ret, 139, &[handle, k0, undef, mask, four]);
                s.m.extract(e, read, 0)
            }
        };
        let body = s.m.new_block();
        let exit = s.m.new_block();
        if bound == Bound::None {
            s.m.terminate(e, Term::Br(body));
        } else {
            let out = s.m.cmp(e, pred::IUGE, y, height);
            s.m.terminate(e, Term::CondBr(out, exit, body));
        }
        let ptr = s.m.global("out", i32t, 0);
        s.m.store(body, ptr, y);
        s.m.terminate(body, Term::Br(exit));
        s.m.terminate(exit, Term::Ret);
        Made { s, body, group_y, local_y }
    }

    fn calls(s: &Shader, name: &str) -> usize {
        s.m.blocks
            .iter()
            .flat_map(|b| &b.body)
            .filter(|&&i| matches!(&s.m.insts[i as usize].op, Op::Call(f, _) if s.m.funcs[*f as usize].name == name))
            .count()
    }

    #[test]
    fn a_guarded_row_widens_to_two_console_groups() {
        let Made { mut s, group_y, local_y, .. } = program(Bound::Constant, false);
        assert_eq!(s.m.widen_thread_groups([8, 4, 1], false), Some([8, 8, 1]));
        assert_eq!(super::WIDENED.with(std::cell::Cell::get), Some([8, 8, 1]));
        // The old ids are gone; the row reads (2 * host group | host row >> 2) * 4 + (host row & 3).
        let alive = |v: V| s.m.blocks.iter().any(|b| b.body.contains(&match v { V::Inst(i) => i, _ => u32::MAX }));
        assert!(!alive(group_y) && !alive(local_y));
        let entry = &s.m.blocks[0].body;
        let ops: Vec<&Op> = entry.iter().map(|&i| &s.m.insts[i as usize].op).collect();
        assert!(ops.iter().any(|op| matches!(op, Op::Bin(Bin::Or, ..))));
        assert!(ops.iter().any(|op| matches!(op, Op::Bin(Bin::LShr, _, k) if s.m.int_k(*k) == Some((32, 2)))));
        assert!(ops.iter().any(|op| matches!(op, Op::Bin(Bin::And, _, k) if s.m.int_k(*k) == Some((32, 3)))));
        let Some(Op::Bin(Bin::Add, row, local)) = ops.iter().copied().find(|op| {
            matches!(op, Op::Bin(Bin::Add, a, _) if matches!(s.m.op_of(*a), Some(Op::Bin(Bin::Shl, ..))))
        }) else {
            panic!("the row")
        };
        let Some(&Op::Bin(Bin::Shl, group, _)) = s.m.op_of(*row) else { panic!("group * 4") };
        assert!(matches!(s.m.op_of(group), Some(Op::Bin(Bin::Or, ..))), "the console's group");
        assert!(matches!(s.m.op_of(*local), Some(Op::Bin(Bin::And, ..))), "the console's row in it");
        assert_eq!(calls(&s, "dx.op.groupId.i32"), 1);
    }

    #[test]
    fn composite_and_signed_guards_widen() {
        // `if (x >= W || y >= H) return;`
        let Made { mut s, .. } = program(Bound::Constant, false);
        let Some(Term::CondBr(out, exit, body)) = s.m.blocks[0].term else { unreachable!() };
        let i32t = s.t.i32;
        let k0 = s.m.i32(0);
        let x = s.op(0, "threadIdInGroup.i32", Attr::ReadNone, i32t, 95, &[k0]);
        let width = s.m.i32(1920);
        let right = s.m.cmp(0, pred::IUGE, x, width);
        let either = s.m.bin(0, Bin::Or, right, out);
        s.m.terminate(0, Term::CondBr(either, exit, body));
        assert_eq!(s.m.widen_thread_groups([8, 4, 1], false), Some([8, 8, 1]));
        // `if (y < H) { ... }`, signed
        let Made { mut s, .. } = program(Bound::Constant, false);
        let Some(Term::CondBr(out, exit, body)) = s.m.blocks[0].term else { unreachable!() };
        let Some(&Op::Cmp(_, y, h)) = s.m.op_of(out) else { unreachable!() };
        let inside = s.m.cmp(0, pred::SLT, y, h);
        s.m.terminate(0, Term::CondBr(inside, body, exit));
        assert_eq!(s.m.widen_thread_groups([8, 4, 1], false), Some([8, 8, 1]));
    }

    #[test]
    fn unproven_programs_keep_their_groups() {
        // No bound: the second half of the dispatch would store.
        let mut s = program(Bound::None, false).s;
        assert_eq!(s.m.widen_thread_groups([8, 4, 1], false), None);
        // A bound read from a buffer (a tile list's count may name stale entries).
        let mut s = program(Bound::Buffer, false).s;
        assert_eq!(s.m.widen_thread_groups([8, 4, 1], false), None);
        // A row with an offset: the bound may be of the next dispatch's rows.
        let mut s = program(Bound::Constant, true).s;
        assert_eq!(s.m.widen_thread_groups([8, 4, 1], false), None);
        // The group base of a dispatch in parts.
        let mut s = program(Bound::Constant, false).s;
        assert_eq!(s.m.widen_thread_groups([8, 4, 1], true), None);
        // Groups in a row (x): dispatched by counts the GPU writes.
        let mut s = program(Bound::Constant, false).s;
        assert_eq!(s.m.widen_thread_groups([32, 1, 1], false), None);
        // Not one wave.
        let mut s = program(Bound::Constant, false).s;
        assert_eq!(s.m.widen_thread_groups([8, 8, 1], false), None);
        assert_eq!(super::WIDENED.with(std::cell::Cell::get), None);
    }

    #[test]
    fn shared_work_or_unguarded_effects_keep_their_groups() {
        // A store before the guard.
        let mut s = program(Bound::Constant, false).s;
        let ptr = s.m.global("early", s.t.i32, 0);
        let k = s.m.i32(1);
        s.m.store(0, ptr, k);
        assert_eq!(s.m.widen_thread_groups([8, 4, 1], false), None);
        // A wave operation.
        let Made { mut s, body, .. } = program(Bound::Constant, false);
        let k = s.m.i32(1);
        let i32t = s.t.i32;
        s.op(body, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[k]);
        assert_eq!(s.m.widen_thread_groups([8, 4, 1], false), None);
        // Group-shared memory.
        let Made { mut s, body, .. } = program(Bound::Constant, false);
        let lds = s.m.global("lds", s.t.i32, 3);
        let k = s.m.i32(1);
        s.m.store(body, lds, k);
        assert_eq!(s.m.widen_thread_groups([8, 4, 1], false), None);
        // A barrier.
        let Made { mut s, body, .. } = program(Bound::Constant, false);
        let mode = s.m.i32(1);
        let void = s.t.void;
        s.op(body, "barrier", Attr::NoDuplicate, void, 80, &[mode]);
        assert_eq!(s.m.widen_thread_groups([8, 4, 1], false), None);
    }

    #[test]
    fn reads_before_the_guard_must_not_follow_the_ids() {
        let read = |s: &mut Shader, at: V| {
            let handle = s.m.undef(s.t.handle);
            let undef = s.m.undef(s.t.i32);
            let mask = s.m.i8(1);
            let four = s.m.i32(4);
            s.op(0, "rawBufferLoad.i32", Attr::ReadOnly, s.t.res_ret, 139, &[handle, at, undef, mask, four]);
        };
        // At a uniform address: every thread reads the same.
        let mut s = program(Bound::Constant, false).s;
        let at = s.m.i32(64);
        read(&mut s, at);
        assert_eq!(s.m.widen_thread_groups([8, 4, 1], false), Some([8, 8, 1]));
        // At the thread's row: past the dispatch, a raw view is not bounded.
        let Made { mut s, group_y, .. } = program(Bound::Constant, false);
        let at = s.m.bin(0, Bin::Mul, group_y, group_y);
        read(&mut s, at);
        assert_eq!(s.m.widen_thread_groups([8, 4, 1], false), None);
    }
}
