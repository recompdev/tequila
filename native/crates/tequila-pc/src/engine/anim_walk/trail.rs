//! The order in which each tree was last walked, kept so that the nodes to come can be asked for. What is kept is only ever prefetched and never
//! read through: if the tree has changed since, a prefetch is wasted and nothing else.
use std::sync::atomic::{AtomicU32, Ordering};

use super::ask_for;

/// The order of a tree's last walk.
#[repr(C, align(64))]
pub(super) struct Trail {
    /// The tree's first node, as the others: 32 bits of the address without its last four.
    root: AtomicU32,
    len: AtomicU32,
    nodes: [AtomicU32; TRAIL],
}

/// Nodes kept of a tree: with the two numbers in front, four cache lines.
const TRAIL: usize = 62;
/// How many steps ahead a node is asked for.
const LEAD: usize = 8;
/// Trees that share a place take turns in it, on any threads: what comes of it are prefetches that miss their aim.
const TRAILS: usize = 2048;
static KEPT: [Trail; TRAILS] =
    [const { Trail { root: AtomicU32::new(0), len: AtomicU32::new(0), nodes: [const { AtomicU32::new(0) }; TRAIL] } }; TRAILS];

fn short(node: usize) -> u32 {
    (node >> 4) as u32
}

/// One walk's use of a [`Trail`].
pub(super) struct Following {
    trail: &'static Trail,
    /// How many of its nodes are of the last walk.
    len: usize,
    /// The part of the address that [`short`] leaves out.
    high: usize,
    steps: usize,
}

impl Following {
    #[inline(always)]
    pub(super) fn new(root: usize) -> Self {
        let key = short(root);
        let trail = &KEPT[(key.wrapping_mul(0x9E37_79B1) >> (32 - TRAILS.ilog2())) as usize];
        let len = if trail.root.load(Ordering::Relaxed) == key {
            (trail.len.load(Ordering::Relaxed) as usize).min(TRAIL)
        } else {
            trail.root.store(key, Ordering::Relaxed);
            trail.len.store(0, Ordering::Relaxed);
            0
        };
        let following = Self { trail, len, high: root & !0xF_FFFF_FFFF, steps: 0 };
        (1..LEAD.min(len)).for_each(|step| following.ask(step));
        following
    }

    #[inline(always)]
    fn ask(&self, step: usize) {
        if let Some(node) = self.trail.nodes.get(step) {
            ask_for(self.high | (node.load(Ordering::Relaxed) as usize) << 4);
        }
    }

    /// The walk is at `node`.
    #[inline(always)]
    pub(super) fn at(&mut self, node: usize) {
        let step = self.steps;
        self.steps += 1;
        if let Some(kept) = self.trail.nodes.get(step) {
            // (Mostly it is the same, and the cache line stays every thread's.)
            if kept.load(Ordering::Relaxed) != short(node) {
                kept.store(short(node), Ordering::Relaxed);
            }
            if step + LEAD < self.len {
                self.ask(step + LEAD);
            }
        }
    }

    pub(super) fn end(&self) {
        let len = self.steps.min(TRAIL) as u32;
        if self.trail.len.load(Ordering::Relaxed) != len {
            self.trail.len.store(len, Ordering::Relaxed);
        }
    }
}

/// The nodes kept of the tree that begins with `root`.
#[cfg(test)]
pub(super) fn trail(root: usize) -> Vec<usize> {
    let kept = Following::new(root);
    kept.trail.nodes[..kept.len].iter().map(|node| kept.high | (node.load(Ordering::Relaxed) as usize) << 4).collect()
}

/// Gives `forget` where that is kept, and its length.
#[cfg(test)]
pub(super) fn forget_trail(root: usize, forget: impl Fn(usize, usize)) {
    forget(&raw const *Following::new(root).trail as usize, size_of::<Trail>());
}

/// As if the tree had never been walked.
#[cfg(test)]
pub(super) fn drop_trail(root: usize) {
    Following::new(root).trail.len.store(0, Ordering::Relaxed);
}
