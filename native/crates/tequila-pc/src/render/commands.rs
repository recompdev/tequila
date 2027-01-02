//! Per-queue scratch and the parts of submission that can be shared by adjacent lists.
use std::collections::VecDeque;

use windows::Win32::Graphics::Direct3D12::{ID3D12CommandList, ID3D12GraphicsCommandList7};
use windows::core::Interface;

use crate::render::decode;

use super::{Acquire, Card, Going, Instant, Landing, Open, Order, Relaxed, Release, Submission, lock, overlap};

pub(super) struct Options {
    pub(super) reuse: bool,
    pub(super) fences: bool,
    pub(super) idle_fences: bool,
    pub(super) retire: bool,
    prepare: bool,
    direct: bool,
    coalesce: bool,
    compare_once: bool,
}

impl Options {
    pub(super) fn new() -> Self {
        let on = super::super::dlss_inputs::says;
        Self {
            reuse: on("LARP_PC_SUBMIT_REUSE"),
            fences: on("LARP_PC_SUBMIT_FENCES"),
            idle_fences: on("LARP_PC_SUBMIT_IDLE_FENCES"),
            retire: on("LARP_PC_SUBMIT_RETIRE"),
            prepare: on("LARP_PC_SUBMIT_PREPARE"),
            direct: on("LARP_PC_SUBMIT_UPCAST"),
            coalesce: on("LARP_PC_SUBMIT_COALESCE"),
            compare_once: decode::optimized(),
        }
    }

    pub(super) fn command(&self, open: &Open) -> windows::core::Result<Command> {
        if self.direct { Ok(Command(None)) } else { open.list.cast().map(|list| Command(Some(list))) }
    }
}

/// Check the optional QueryInterface path before changing queue state. On the direct path, move the recorder's
/// owning reference into the group once we finish processing Open. The bindings supply the inherited interface.
pub(super) struct Command(Option<ID3D12CommandList>);

impl Command {
    pub(super) fn take(self, list: ID3D12GraphicsCommandList7) -> ID3D12CommandList {
        self.0.unwrap_or_else(|| list.into())
    }
}

/// Only the outer vectors circulate. Marks and resource holds still live until the associated signal lands.
#[derive(Default)]
pub(super) struct Batch {
    pub(super) ran: Vec<(usize, Vec<u64>)>,
    pub(super) notes: Vec<(u64, u32)>,
}

impl Batch {
    pub(super) fn empty(mut self) -> Self {
        self.ran.clear();
        self.notes.clear();
        self
    }
}

#[derive(Default)]
pub(super) struct Landings {
    pub(super) pending: VecDeque<Landing>,
    spare: Vec<Batch>,
}

impl Landings {
    pub(super) fn recycle(&mut self, batch: Batch) {
        // Keep normal batches hot without retaining a loading screen's high-water mark on every queue.
        let size = batch.ran.capacity() * size_of::<(usize, Vec<u64>)>() + batch.notes.capacity() * size_of::<(u64, u32)>();
        if self.spare.len() < 32 && (1..=8192).contains(&size) {
            self.spare.push(batch);
        }
    }
}

impl Card {
    pub(super) fn enqueue(&self, batch: &mut Batch, mut landing: Landing, reuse: bool) {
        let mut queue = lock(&self.landing);
        let next = if reuse { queue.spare.pop().unwrap_or_default() } else { Batch::default() };
        landing.batch = std::mem::replace(batch, next);
        queue.pending.push_back(landing);
    }

    /// Each card's signals are serialized under going (LAST under end). Publish before Signal, never after:
    /// a follower that saw the old value still arms its event for that value + 1.
    pub(super) fn signal(&self, n: u64) {
        self.issued.store(n, Release);
        // SAFETY: this queue owns the fence. On removal the next fresh poll reports all ones.
        let _ = unsafe { self.queue.Signal(&self.done, n) };
    }

    pub(super) fn snapshot(&self, idle: bool, cache: bool) -> u64 {
        if idle {
            let issued = self.issued.load(Acquire);
            if self.completed.load(Acquire) == issued {
                return issued;
            }
        }
        self.poll(cache || idle)
    }

    fn poll(&self, cache: bool) -> u64 {
        // SAFETY: the card owns this fence. Never turn the device-removed sentinel into a cached success.
        let done = unsafe { self.done.GetCompletedValue() };
        if cache && done != u64::MAX && done > self.completed.load(Relaxed) {
            self.completed.fetch_max(done, Release);
        }
        done
    }

    /// The last signal this queue was given and the last the card has reached. Takes no lock: whoever has one may be who stands still.
    pub(super) fn standing(&self) -> [u64; 2] {
        [self.issued.load(Acquire), self.poll(false)]
    }

    pub(super) fn reached(&self, n: u64, cache: bool) -> bool {
        (cache && self.completed.load(Acquire) >= n) || self.poll(cache) >= n
    }
}

impl Submission {
    /// Mark a bounded prefix of same-kind runs together. This only transfers ownership. All ordering, overlap and split
    /// decisions remain per list, after dropping pairs. In particular end_split can itself open a list.
    pub(super) fn prepare_runs(&self, kind: usize, first: &mut Open, rest: &mut [Order]) -> usize {
        let mut pairs = lock(&self.pairs);
        let mut prepare = |open: &mut Open| {
            let pair = &mut pairs[open.number];
            if pair.kind != kind {
                return false;
            }
            pair.sent = true;
            pair.holds.append(&mut open.holds);
            true
        };
        if !prepare(first) {
            return 0;
        }
        let mut count = 1;
        if self.options.prepare {
            for order in rest.iter_mut().take(31) {
                let Order::Run(open) = order else { break };
                if !prepare(open) {
                    break;
                }
                count += 1;
            }
        }
        count
    }

    /// This is the only path that normally calls ExecuteCommandLists once per adjacent copy. Ordinary lists already
    /// share a group. Never cross an engine call, a wait, a write, a split, a clock read or a queue change.
    pub(super) fn adjacent_copy<'a>(
        &self,
        g: &mut Going,
        mut previous: impl Iterator<Item = &'a Open>,
        orders: &mut std::vec::IntoIter<Order>,
        prepared: &mut usize,
    ) -> Option<(Open, Command)> {
        if !self.options.coalesce {
            return None;
        }
        let Order::Run(next) = orders.as_mut_slice().first_mut()? else { return None };
        let touch = next.touch.as_deref()?;
        let apart = if self.options.compare_once { independent } else { independent_each };
        if !next.marks.is_empty()
            || previous.any(|p| !p.marks.is_empty() || p.touch.as_deref().is_none_or(|other| !apart(other, touch)))
            || !self.goes_ahead(g, next)
        {
            return None;
        }
        let list = self.options.command(next).ok()?;
        if *prepared == 0 {
            if self.prepare_runs(self.cards[0].kind, next, &mut []) == 0 {
                return None;
            }
        } else {
            *prepared -= 1;
        }
        // (The run seen above: nothing took from the orders since.)
        let Some(Order::Run(next)) = orders.next() else { return None };
        self.counts.coalesced.fetch_add(1, Relaxed);
        Some((next, list))
    }

    /// No nesting of pairs, free and more. Publish every free number before waking the reset thread once.
    pub(super) fn retire(&self, kind: usize, ran: &[(usize, Vec<u64>)]) {
        for chunk in ran.chunks(32) {
            let mut oldest = None::<Instant>;
            let mut pairs = lock(&self.pairs);
            for &(number, _) in chunk {
                let p = &mut pairs[number];
                debug_assert_eq!(p.kind, kind);
                let since = Self::release(p);
                oldest = Some(oldest.map_or(since, |o| o.min(since)));
            }
            drop(pairs);
            // One look at the clock for all of them, when others can begin lists again.
            if let Some(since) = oldest {
                self.lasted(since);
            }
        }
        lock(&self.free[kind]).extend(ran.iter().map(|p| p.0));
        *lock(&self.more.0) = true;
        self.more.1.notify_one();
    }
}

/// Two ExecuteCommandLists calls imply a boundary even without a queue wait. Remove it only for buffer copies
/// with known, non-conflicting ranges. Frame addresses and some destinations of texture readbacks are omitted from Touch.
fn independent(a: &overlap::Touch, b: &overlap::Touch) -> bool {
    // Ranges meet only where all of the one side's together meet all of the other's: most lists of copies are told apart by that alone.
    let meet = |x: &[overlap::Bytes], y: &[overlap::Bytes]| {
        let around = |all: &[overlap::Bytes]| all.iter().fold((u64::MAX, 0), |(from, to), r| (from.min(r[0]), to.max(r[1])));
        let ((x_from, x_to), (y_from, y_to)) = (around(x), around(y));
        x_from < y_to && y_from < x_to && x.iter().any(|v| y.iter().any(|w| v[0] < w[1] && w[0] < v[1]))
    };
    known(a) && known(b) && !meet(&a.bytes_written, &b.bytes_written) && !meet(&a.bytes_written, &b.bytes_read) && !meet(&b.bytes_written, &a.bytes_read)
}

/// The list says all it touches, and that is ranges of buffers alone.
fn known(t: &overlap::Touch) -> bool {
    t.is_all(false) && t.reads.is_empty() && !t.heaps && !t.wrote_own && !t.copied_own && !t.bytes_written.is_empty()
}

/// [`independent`] with every range held against every other (`LARP_PC_COMMANDS_OPT=0`).
fn independent_each(a: &overlap::Touch, b: &overlap::Touch) -> bool {
    let conflicts = |x: &overlap::Touch, y: &overlap::Touch| {
        x.bytes_written.iter().any(|w| y.bytes_read.iter().chain(&y.bytes_written).any(|r| w[0] < r[1] && r[0] < w[1]))
    };
    known(a) && known(b) && !conflicts(a, b) && !conflicts(b, a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{Lists, Mapper, Word, testgpu::Gpu};
    use crate::render::rays::own_buffer;
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn copies_need_known_independent_ranges() {
        let copy = |src, dst| overlap::Touch { bytes_read: vec![[src, src + 4, 0]], bytes_written: vec![[dst, dst + 4, 0]], ..Default::default() };
        let a = copy(4, 12);
        assert!(independent(&a, &copy(4, 16)));
        for b in [
            copy(13, 20), copy(20, 14), copy(20, 6),
            overlap::Touch { asks: true, ..copy(4, 16) },
            overlap::Touch { copied_own: true, ..copy(4, 16) },
            overlap::Touch { reads: vec![(7, overlap::By::Copy)], ..copy(4, 16) },
            overlap::Touch::default(),
        ] {
            assert!(!independent(&a, &b) && !independent(&b, &a));
        }
    }

    /// Compared once or each with each, two lists get the same answer: every pair of small ranges, empty and inverted ones among them, and lists of several.
    #[test]
    fn ranges_compared_once_give_the_same_answer() {
        let touch = |read: &[[u64; 3]], written: &[[u64; 3]]| overlap::Touch { bytes_read: read.to_vec(), bytes_written: written.to_vec(), ..Default::default() };
        let mut state = 0x9e37_79b9u32;
        let mut next = |below: u32| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            u64::from(state % below)
        };
        let mut lists = vec![touch(&[], &[]), touch(&[[0, u64::MAX, 0]], &[[u64::MAX - 1, u64::MAX, 0]])];
        for from in 0..6 {
            for to in 0..6 {
                lists.push(touch(&[[from, to, 0]], &[[7, 8, 0]]));
                lists.push(touch(&[[9, 10, 0]], &[[from, to, 0]]));
            }
        }
        for _ in 0..400 {
            let mut some = |most| (0..next(most)).map(|_| { let from = next(120); [from, from + next(6), 0] }).collect::<Vec<_>>();
            let (read, written) = (some(5), some(4));
            lists.push(touch(&read, &written));
        }
        let mut found = [0; 2];
        for a in &lists {
            for b in &lists {
                let answer = independent_each(a, b);
                assert_eq!(independent(a, b), answer, "{:?} {:?} and {:?} {:?}", a.bytes_read, a.bytes_written, b.bytes_read, b.bytes_written);
                found[usize::from(answer)] += 1;
            }
        }
        assert!(found.iter().all(|&n| n > 1000), "{found:?}");
    }

    #[test]
    fn adjacent_copies_share_only_their_own_signal() {
        let Some(gpu) = Gpu::get() else { return };
        let mut s = Submission::new(&gpu.device, gpu.queue.clone(), Mapper::new(&gpu.device).unwrap()).unwrap();
        let buffers = [(); 6].map(|_| own_buffer(&gpu.device, 256).unwrap());
        // Model an end that touches none of these buffers, without changing the renderer's global overlap setting.
        lock(&s.cards[0].going).end = true;
        let done = Arc::new(Word::default());
        for (round, (combine, optimize, calls)) in [(false, true, 5), (true, false, 3), (true, true, 2)].into_iter().enumerate() {
            s.options.coalesce = combine;
            s.signals.optimize = optimize;
            let source = (37 + round as u32).to_le_bytes();
            gpu.write_buffer(&buffers[0], 0, &source);
            let copy = |from: usize, to: usize| {
                let mut open = s.open(false).unwrap();
                let mut touch = Box::<overlap::Touch>::default();
                // SAFETY: separate buffers kept until all the lists have landed, and a fresh list.
                unsafe {
                    touch.bytes(buffers[from].GetGPUVirtualAddress(), 4, false);
                    touch.bytes(buffers[to].GetGPUVirtualAddress(), 4, true);
                    open.list.CopyBufferRegion(&buffers[to], 0, &buffers[from], 0, 4);
                    open.list.Close().unwrap();
                }
                open.touch = Some(touch);
                Order::Run(open)
            };
            let before = s.counts.calls[0].load(Relaxed);
            // The last copy depends only on the first, not its immediate predecessor.
            s.go(0, vec![copy(0, 1), copy(0, 2), copy(0, 3), copy(0, 4), copy(1, 5)]);
            assert_eq!(s.counts.calls[0].load(Relaxed) - before, calls);
            s.signal(0, &done, round as u64 + 1);
            let start = Instant::now();
            while done.now() <= round as u64 {
                s.land();
                assert!(start.elapsed() < Duration::from_secs(5));
                std::thread::yield_now();
            }
            assert_eq!(lock(&s.free[0]).len(), 5);
            for buffer in &buffers[1..] {
                assert_eq!(gpu.read_buffer(buffer, 0, 4), source);
            }
        }
        let complaints = gpu.complaints();
        assert!(complaints.is_empty(), "{}", complaints.join(" | "));
    }
}
