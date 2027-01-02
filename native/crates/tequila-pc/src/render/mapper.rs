//! The queue that puts memory behind the card's addresses ([`Mapper`]).
//!
//! `UpdateTileMappings` is work of a queue, done some 0.1 ms after it was asked for. Nobody waits for it here: the processor writes through a
//! heap's own address, and what the card does at the new place stands in lists that are submitted later. So whoever submits lists lets their
//! queue wait on the card for what was mapped until then ([`Mapper::before`]), which as a rule is done long before.
//!
//! To ask the queue takes 20 to 40 microseconds, for one tile or for a hundred, and to be told when it is done as long again. When a street comes into sight
//! a thousand buffers do, all at once. So what is asked for is only written down ([`Mapper::map`]), and goes to the queue in one go: a moment later, by a
//! thread that does nothing else ([`Mapper::work`]). Whoever submits lists does not stand still for that thread: a queue may wait for a value of the fence
//! that nobody has asked for yet. So it only wakes the thread. (It did it itself before that, or stood behind the thread's calls. 7 of 100 long
//! frames on players' PCs had more than 5 ms in handing lists over, which was that and the driver's own call.)
//!
//! Most calls find nothing new since the last one the card is through with. They take no lock at all to see that: whoever asks for something says how far
//! that goes ([`Mapper::requested`]) before the lock is free again, so that nobody who sees the batch can miss it. `LARP_PC_MAP_FAST=0`: every call looks
//! under the lock.
//!
//! On a shared-only adapter, copy CPU writes to local buffers after the mappings and before the same signal.
//! A batch with copies alone must wake the worker and order subsequent lists just like a mapping.
use std::cmp::Reverse;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_TIME_CRITICAL};
use windows::core::Interface;

use crate::d3d::err;
use crate::engine::placement;

/// Tiles in a row: where they lie in the buffer, which of the heap's they are, and how many.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Row {
    pub(super) to: u32,
    pub(super) from: u32,
    pub(super) tiles: u32,
}

/// So long others may come with the first, before the thread goes to the queue with them, unless lists are submitted ([`Pending::wanted`]).
const GATHER: Duration = Duration::from_micros(200);

/// The same range in a CPU mapping and its placed VRAM buffer.
pub(super) struct Bytes {
    pub(super) from: ID3D12Resource,
    pub(super) to: ID3D12Resource,
    pub(super) at: u64,
    pub(super) len: u64,
}

/// Both ranges use the same offset in the same staging and destination buffers.
/// Never bridge a gap, even one byte of it may belong to the GPU.
fn joined(a: u64, len: u64, b: u64, bytes: u64) -> Option<(u64, u64)> {
    let end = a.checked_add(len)?;
    let other = b.checked_add(bytes)?;
    (a <= other && b <= end).then(|| (a.min(b), end.max(other) - a.min(b)))
}

struct CopyList {
    value: u64,
    memory: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    // ExecuteCommandLists does not keep the source or destination alive.
    _copies: Vec<Bytes>,
}

#[derive(Default)]
struct Copier {
    under_way: VecDeque<CopyList>,
    /// The empty storage of a finished batch's copies, for the next pending one.
    spare: Vec<Bytes>,
}

impl Copier {
    fn retire(&mut self, done: u64) -> Option<CopyList> {
        let mut reuse = None;
        while self.under_way.front().is_some_and(|c| c.value <= done) {
            reuse = self.under_way.pop_front();
        }
        reuse
    }

    /// The same, but for the caller to drop, outside of the submitter's lock.
    fn finished(&mut self, done: u64) -> Vec<CopyList> {
        let count = self.under_way.iter().take_while(|c| c.value <= done).count();
        self.under_way.drain(..count).collect()
    }

    fn run(&mut self, mapper: &Mapper, value: u64, copies: Vec<Bytes>) -> Result<(), String> {
        // SAFETY: only this submitter records lists. The fence covers every use of a recycled allocator.
        // Both buffers remain alive through execution and the ranges are within their respective heaps.
        unsafe {
            let (memory, list) = if let Some(used) = self.retire(mapper.done()) {
                used.memory.Reset().map_err(err("the copies' memory"))?;
                used.list.Reset(&used.memory, None).map_err(err("the copies' list"))?;
                if mapper.recycle {
                    self.spare = used._copies;
                    self.spare.clear();
                }
                (used.memory, used.list)
            } else {
                let mut device: Option<ID3D12Device> = None;
                mapper.queue.GetDevice(&mut device).map_err(err("the mapping queue's device"))?;
                let device = device.ok_or("no device for buffer copies")?;
                let memory = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COPY).map_err(err("memory for copies"))?;
                let list = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COPY, &memory, None).map_err(err("a list of copies"))?;
                (memory, list)
            };
            for b in &copies {
                list.CopyBufferRegion(&b.to, b.at, &b.from, b.at, b.len);
            }
            list.Close().map_err(err("the copies"))?;
            mapper.queue.ExecuteCommandLists(&[Some(list.cast().map_err(err("the copies' list"))?)]);
            mapper.copied.fetch_add(copies.len() as u64, Relaxed);
            mapper.copied_bytes.fetch_add(copies.iter().map(|b| b.len).sum(), Relaxed);
            self.under_way.push_back(CopyList { value, memory, list, _copies: copies });
        }
        Ok(())
    }
}

/// All rows of one map request share a pair of COM references through Signal.
#[derive(Default)]
struct Batch {
    sources: Vec<(ID3D12Resource, Option<ID3D12Heap>)>,
    rows: Vec<(usize, Row)>,
    copies: Vec<Bytes>,
}

impl Batch {
    fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.copies.is_empty()
    }
}

/// What the queue has not been told yet.
struct Pending {
    batch: Batch,
    /// The fence is given this behind them.
    value: u64,
    /// The thread that goes to the queue sleeps until somebody wakes it.
    asleep: bool,
    /// The card waits for them: the thread goes at once.
    wanted: bool,
}

/// Only the thread issuing the next signal uses these. The copier owns in-flight lists even when scratch reuse is disabled.
#[derive(Default)]
struct Scratch {
    copier: Copier,
    /// Swap an empty allocation into Pending while the previous batch is being submitted.
    pending_rows: Vec<(usize, Row)>,
    rows: Vec<(usize, usize, Row)>,
    groups: Groups,
    args: Arguments,
}

type Tile = (usize, u32, Reverse<usize>, u32);

#[derive(Default)]
struct Groups {
    order: Vec<usize>,
    tiles: Vec<Tile>,
    spans: Vec<Row>,
}

#[derive(Default)]
struct Arguments {
    starts: Vec<D3D12_TILED_RESOURCE_COORDINATE>,
    sizes: Vec<D3D12_TILE_REGION_SIZE>,
    offsets: Vec<u32>,
    lengths: Vec<u32>,
}

/// See the module.
pub(crate) struct Mapper {
    queue: ID3D12CommandQueue,
    fence: ID3D12Fence,
    pending: Mutex<Pending>,
    /// There is something for the thread.
    some: Condvar,
    /// (One batch after the other, and the fence's values go up.)
    telling: Mutex<Scratch>,
    space_opt: bool,
    ranges: bool,
    reuse: bool,
    shared_refs: bool,
    release_after_unlock: bool,
    /// The storage of a batch's references and copies serves the next ones, and finished copies go outside of `telling` (`LARP_PC_RINGS_OPT`).
    recycle: bool,
    /// Always empty: only its allocation is of use. Never held together with a wait for another lock.
    sources: Mutex<Vec<(ID3D12Resource, Option<ID3D12Heap>)>>,
    stream: bool,
    /// A successful queue Wait orders all later submissions to that same queue. Keep the COM reference
    /// with its high-water mark so a new queue at a recycled address cannot inherit it.
    /// (One for each queue lists are sent to: with fewer, the last ones would wait again for what they waited for already.)
    ordered: [OnceLock<(ID3D12CommandQueue, AtomicU64)>; super::submit::CARDS],
    fast: bool,
    /// The value behind the last batch anybody put something into, on its way or not. The card has come that far only if [`Self::completed`] says so.
    requested: AtomicU64,
    completed: AtomicU64,
    /// Calls that found all of it done without the lock.
    hot: AtomicU64,
    repeated: AtomicU64,
    /// Somebody is in [`Mapper::work`].
    works: AtomicBool,
    /// The last value the queue was asked for.
    told: AtomicU64,
    copied: AtomicU64,
    copied_bytes: AtomicU64,
    calls: AtomicU64,
    asked: AtomicU64,
    waits: AtomicU64,
    row_batches: AtomicU64,
    tiles_saved: AtomicU64,
    retries: AtomicU64,
    lock_us: AtomicU64,
    submit_us: AtomicU64,
}

// SAFETY: D3D12 queues and fences are free-threaded.
unsafe impl Send for Mapper {}
// SAFETY: as above.
unsafe impl Sync for Mapper {}

/// The calls that come to the same as `rows` one after the other, each a buffer (by some number), a heap (0: none) and the row: of each place in a buffer
/// only what it shows in the end, and all of one buffer and one heap in one call. With each call the number of one of its rows.
fn calls(rows: &[(usize, usize, Row)], groups: &mut Groups, mut issue: impl FnMut(usize, &[Row])) {
    let Groups { tiles, spans, .. } = groups;
    // Tile by tile: the buffer, the place in it, which row it is of (the later first), and which of the heap's it is.
    let tiles_of = |(n, &(buffer, _, r)): (usize, &(usize, usize, Row))| (0..r.tiles).map(move |i| (buffer, r.to + i, Reverse(n), r.from + i));
    tiles.clear();
    tiles.extend(rows.iter().enumerate().flat_map(tiles_of));
    tiles.sort_unstable();
    tiles.dedup_by_key(|t| (t.0, t.1));
    let heap = |t: &Tile| rows[t.2.0].1;
    // Each destination is now unique. Sorting explicitly by place avoids stable sort's scratch allocation.
    tiles.sort_unstable_by_key(|t| (t.0, heap(t), t.1));
    let of_a_call = tiles.chunk_by(|a, b| a.0 == b.0 && heap(a) == heap(b));
    for some in of_a_call {
        let nothing = heap(&some[0]) == 0;
        let in_a_row = some.chunk_by(|a, b| a.1 + 1 == b.1 && (nothing || a.3 + 1 == b.3));
        spans.clear();
        spans.extend(in_a_row.map(|r| Row { to: r[0].1, from: if nothing { 0 } else { r[0].3 }, tiles: r.len() as u32 }));
        issue(some[0].2.0, spans);
    }
}

fn enabled(name: &str) -> bool {
    !std::env::var(name).is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

fn priority(threads: usize, lower: bool) -> THREAD_PRIORITY {
    if !lower && threads > 12 { THREAD_PRIORITY_TIME_CRITICAL } else { THREAD_PRIORITY_HIGHEST }
}

/// If two requests touch the same destination tile we need the usual last-writer rule.
/// Otherwise sort the original rows, one index per row rather than a tuple per tile.
/// Preserve the exact call order, representative indices and grouping used by calls().
fn disjoint(rows: &[(usize, usize, Row)], groups: &mut Groups, mut issue: impl FnMut(usize, &[Row])) -> Option<()> {
    let Groups { order, spans, .. } = groups;
    order.clear();
    order.extend(0..rows.len());
    for &(_, _, r) in rows {
        if r.tiles == 0 {
            return None;
        }
        r.to.checked_add(r.tiles)?;
        r.from.checked_add(r.tiles)?;
    }
    order.sort_unstable_by_key(|&i| (rows[i].0, rows[i].2.to));
    let mut mixed = false;
    for pair in order.windows(2) {
        let (buffer, heap, prev) = rows[pair[0]];
        let (other, another, next) = rows[pair[1]];
        if buffer == other && prev.to + prev.tiles > next.to {
            return None;
        }
        mixed |= buffer == other && heap != another;
    }
    // With one heap for each buffer they are in this order already.
    if mixed {
        order.sort_unstable_by_key(|&i| (rows[i].0, rows[i].1, rows[i].2.to));
    }
    let batches = order.chunk_by(|&a, &b| rows[a].0 == rows[b].0 && rows[a].1 == rows[b].1);
    // No call until every row has passed the overlap check.
    for batch in batches {
        let nothing = rows[batch[0]].1 == 0;
        spans.clear();
        for &index in batch {
            let mut row = rows[index].2;
            if let Some(prev) = spans.last_mut()
                && prev.to + prev.tiles == row.to
                && (nothing || prev.from + prev.tiles == row.from)
            {
                prev.tiles += row.tiles;
            } else {
                if nothing {
                    row.from = 0;
                }
                spans.push(row);
            }
        }
        issue(batch[0], spans);
    }
    Some(())
}

impl Mapper {
    pub(crate) fn new(device: &ID3D12Device) -> Result<Arc<Mapper>, String> {
        // SAFETY: plain creations.
        let (queue, fence) = unsafe {
            let desc = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_COPY, ..Default::default() };
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&desc).map_err(err("the mapping queue"))?;
            (queue, device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(err("the mapping fence"))?)
        };
        let made = Arc::new(Mapper {
            queue,
            fence,
            pending: Mutex::new(Pending { batch: Batch::default(), value: 1, asleep: false, wanted: false }),
            some: Condvar::new(),
            telling: Mutex::default(),
            space_opt: enabled("LARP_PC_SPACE_OPT"),
            works: AtomicBool::new(false),
            ranges: enabled("LARP_PC_MAP_RANGES"),
            reuse: enabled("LARP_PC_MAP_SCRATCH"),
            shared_refs: enabled("LARP_PC_MAP_REFS"),
            release_after_unlock: enabled("LARP_PC_MAP_RELEASE"),
            recycle: super::rings::opt() && enabled("LARP_PC_MAP_SCRATCH"),
            sources: Mutex::default(),
            stream: super::files::stream_opt(),
            ordered: Default::default(),
            fast: enabled("LARP_PC_MAP_FAST") && super::files::stream_opt(),
            requested: AtomicU64::new(0),
            completed: AtomicU64::new(0),
            hot: AtomicU64::new(0),
            repeated: AtomicU64::new(0),
            told: AtomicU64::new(0),
            copied: AtomicU64::new(0),
            copied_bytes: AtomicU64::new(0),
            calls: AtomicU64::new(0),
            asked: AtomicU64::new(0),
            waits: AtomicU64::new(0),
            row_batches: AtomicU64::new(0),
            tiles_saved: AtomicU64::new(0),
            retries: AtomicU64::new(0),
            lock_us: AtomicU64::new(0),
            submit_us: AtomicU64::new(0),
        });
        #[cfg(test)]
        tests::ALL.lock().unwrap_or_else(|e| e.into_inner()).push((Interface::as_raw(device) as usize, Arc::downgrade(&made)));
        Ok(made)
    }

    fn pending(&self) -> MutexGuard<'_, Pending> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Something was put into the batch, whatever it was: single mappings, groups of them and copies can each be all there is of it. How far it goes is
    /// said under the lock. Said behind it, a queue could be given lists in between that use the memory and be told that nothing is under way.
    fn publish(&self, mut p: MutexGuard<'_, Pending>, rows: usize) {
        debug_assert!(!p.batch.is_empty());
        self.requested.store(p.value, Release);
        let asleep = std::mem::take(&mut p.asleep);
        drop(p);
        if rows != 0 {
            self.asked.fetch_add(rows as u64, Relaxed);
        }
        if asleep {
            self.some.notify_one();
        }
    }

    /// Shows tiles of a heap in a reserved buffer, for lists that are submitted from now on. Without a heap nothing is there: it reads as noughts, and what
    /// is written there is lost.
    pub(super) fn map(&self, buffer: &ID3D12Resource, heap: Option<&ID3D12Heap>, rows: &[Row]) {
        if rows.is_empty() {
            return;
        }
        let source = (buffer.clone(), heap.cloned());
        // Even the per-row rollback does all AddRefs before entering the producer lock.
        let mut extra = if self.shared_refs { Vec::new() } else { (1..rows.len()).map(|_| source.clone()).collect() };
        let mut p = self.pending();
        let batch = &mut p.batch;
        let first = batch.sources.len();
        batch.sources.push(source);
        if extra.is_empty() {
            batch.rows.extend(rows.iter().map(|&row| (first, row)));
        } else {
            batch.sources.append(&mut extra);
            batch.rows.extend((first..).zip(rows.iter().copied()));
        }
        self.publish(p, rows.len());
    }

    /// Resolve and retain the entire request before taking pending. No queue can
    /// observe a prefix if a later window or heap fails to resolve.
    pub(super) fn map_groups<'a, R: Iterator<Item = Row>>(
        &self,
        count: usize,
        groups: impl Iterator<Item = Result<(&'a ID3D12Resource, &'a ID3D12Heap, R), String>>,
    ) -> Result<(), String> {
        let mut sources = Vec::with_capacity(count);
        let mut rows = Vec::with_capacity(count);
        for group in groups {
            let (buffer, heap, group) = group?;
            let first = sources.len();
            for row in group {
                if !self.shared_refs || sources.len() == first {
                    sources.push((buffer.clone(), Some(heap.clone())));
                }
                rows.push((sources.len() - 1, row));
            }
        }
        if rows.is_empty() {
            return Ok(());
        }
        let mut p = self.pending();
        let base = p.batch.sources.len();
        p.batch.sources.append(&mut sources);
        p.batch.rows.extend(rows.iter().map(|&(index, row)| (base + index, row)));
        self.publish(p, rows.len());
        Ok(())
    }

    /// Coalesce only consecutive requests for the same pair in this pending batch.
    pub(super) fn copy(&self, copies: impl IntoIterator<Item = Bytes>) {
        let mut copies = copies.into_iter().filter(|c| c.len != 0).peekable();
        if copies.peek().is_none() {
            return;
        }
        let mut p = self.pending();
        for c in copies {
            if let Some(last) = p.batch.copies.last_mut()
                && last.to == c.to && last.from == c.from
            {
                if last.at + last.len == c.at {
                    last.len += c.len;
                    continue;
                }
                if self.space_opt && let Some(range) = joined(last.at, last.len, c.at, c.len) {
                    (last.at, last.len) = range;
                    continue;
                }
            }
            p.batch.copies.push(c);
        }
        self.publish(p, 0);
    }

    /// Fence value behind all mappings and copies requested so far.
    pub(super) fn sent(&self) -> u64 {
        let p = self.pending();
        p.value - u64::from(p.batch.is_empty())
    }

    /// Tells the queue of what it does not know yet.
    pub(super) fn tell(&self) -> Result<(), String> {
        // An empty pending list can mean another thread is still issuing mappings. Always
        // serialize through its Signal before settle() or a synchronous fallback samples told.
        let mut scratch = match self.telling.try_lock() {
            Ok(held) => held,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                let since = Instant::now();
                let held = self.telling.lock().unwrap_or_else(|e| e.into_inner());
                self.lock_us.fetch_max(since.elapsed().as_micros() as u64, Relaxed);
                held
            }
        };
        let (asked, value) = {
            let mut p = self.pending();
            if p.batch.is_empty() {
                return Ok(());
            }
            p.value += 1;
            p.wanted = false;
            let batch = std::mem::take(&mut p.batch);
            p.batch.rows = std::mem::take(&mut scratch.pending_rows);
            p.batch.copies = std::mem::take(&mut scratch.copier.spare);
            if self.recycle && let Ok(mut spare) = self.sources.try_lock() {
                p.batch.sources = std::mem::take(&mut spare);
            }
            (batch, p.value - 1)
        };
        let acquired = Instant::now();
        if self.stream && let [(source, row)] = &asked.rows[..] && row.tiles > 0 {
            // A single row cannot overlap another writer. No expansion, sorts or temporary span vectors.
            let (buffer, heap) = &asked.sources[*source];
            self.call(buffer, heap.as_ref(), std::slice::from_ref(row), &mut scratch.args);
        } else {
            self.batch(&asked, &mut scratch);
        }
        if self.reuse {
            scratch.pending_rows = asked.rows;
            scratch.pending_rows.clear();
        } else {
            *scratch = Scratch { copier: std::mem::take(&mut scratch.copier), ..Scratch::default() };
        }
        let copied = if asked.copies.is_empty() {
            Ok(())
        } else {
            scratch.copier.run(self, value, asked.copies)
        };
        // Signal even on a recording error. Other queues may already be waiting on this value.
        // SAFETY: our queue and fence.
        let done = unsafe { self.queue.Signal(&self.fence, value) }.map_err(err("the mapping's signal"));
        self.told.store(value, Release);
        // The next submitter need not wait for the potentially long list of COM releases.
        let mut sources = asked.sources;
        if !self.release_after_unlock {
            sources.clear();
        }
        drop(scratch);
        self.submit_us.fetch_max(acquired.elapsed().as_micros() as u64, Relaxed);
        sources.clear();
        if self.recycle && let Ok(mut spare) = self.sources.try_lock() {
            std::mem::swap(&mut *spare, &mut sources);
        }
        match (copied, done) {
            (Err(copy), Err(signal)) => Err(format!("{copy}; {signal}")),
            (copied, done) => copied.and(done),
        }
    }

    fn batch(&self, asked: &Batch, scratch: &mut Scratch) {
        let Scratch { rows, groups, args, .. } = scratch;
        rows.clear();
        rows.extend(asked.rows.iter().map(|&(source, row)| {
            let (buffer, heap) = &asked.sources[source];
            (buffer.as_raw() as usize, heap.as_ref().map_or(0, |h| h.as_raw() as usize), row)
        }));
        let mut issue = |n: usize, spans: &[Row]| {
            let (buffer, heap) = &asked.sources[asked.rows[n].0];
            self.call(buffer, heap.as_ref(), spans, args);
        };
        if self.ranges && rows.iter().any(|r| r.2.tiles >= 8) {
            if disjoint(rows, groups, &mut issue).is_some() {
                self.row_batches.fetch_add(1, Relaxed);
                self.tiles_saved.fetch_add(rows.iter().map(|r| u64::from(r.2.tiles - 1)).sum(), Relaxed);
                return;
            }
            self.retries.fetch_add(1, Relaxed);
        }
        calls(rows, groups, issue);
    }

    fn call(&self, buffer: &ID3D12Resource, heap: Option<&ID3D12Heap>, rows: &[Row], args: &mut Arguments) {
        let Arguments { starts, sizes, offsets: from, lengths: tiles } = args;
        starts.clear();
        sizes.clear();
        from.clear();
        tiles.clear();
        starts.extend(rows.iter().map(|r| D3D12_TILED_RESOURCE_COORDINATE { X: r.to, ..Default::default() }));
        sizes.extend(rows.iter().map(|r| D3D12_TILE_REGION_SIZE { NumTiles: r.tiles, ..Default::default() }));
        from.extend(rows.iter().map(|r| r.from));
        tiles.extend(rows.iter().map(|r| r.tiles));
        let (nothing, all) = (D3D12_TILE_RANGE_FLAG_NULL, tiles.iter().sum::<u32>());
        let (ranges, flags, from, tiles) = match heap {
            Some(_) => (rows.len() as u32, None, Some(from.as_ptr()), tiles.as_ptr()),
            None => (1, Some(&raw const nothing), None, &raw const all),
        };
        // SAFETY: tiles inside the caller's buffer and heap; the arrays live for the call and are as long as it is told.
        unsafe {
            self.queue.UpdateTileMappings(
                buffer,
                rows.len() as u32,
                Some(starts.as_ptr()),
                Some(sizes.as_ptr()),
                heap,
                ranges,
                flags,
                from,
                Some(tiles),
                D3D12_TILE_MAPPING_FLAG_NONE,
            );
        }
        self.calls.fetch_add(1, Relaxed);
    }

    /// Goes to the queue with what is asked for, a moment after the first, until the process ends. (Where nobody is in here that happens when lists are
    /// submitted.)
    pub(crate) fn work(&self) {
        /// (Whoever submits lists does it again if the thread ends after all.)
        struct Works<'a>(&'a AtomicBool);
        impl Drop for Works<'_> {
            fn drop(&mut self) {
                self.0.store(false, Release);
            }
        }
        let rank = priority(placement::frame_threads(), enabled("LARP_PC_MAPPER_PRIO"));
        // SAFETY: this thread. Leave time-critical render workers runnable during bursts.
        if let Err(why) = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY(placement::at_most(rank.0))) } {
            tracing::warn!(%why, "PC renderer: could not raise the mapping thread's priority");
        }
        self.works.store(true, Release);
        let _works = Works(&self.works);
        loop {
            let mut p = self.pending();
            while p.batch.is_empty() {
                // Tests share a D3D device while any queue remains alive. Let the test join its worker.
                #[cfg(test)]
                if !self.works.load(Acquire) {
                    return;
                }
                p.asleep = true;
                p = self.some.wait(p).unwrap_or_else(|e| e.into_inner());
            }
            p.asleep = false;
            drop(self.some.wait_timeout_while(p, GATHER, |p| !p.wanted).unwrap_or_else(|e| e.into_inner()));
            if let Err(why) = self.tell() {
                // (The device is gone. Whoever submits lists says so.)
                tracing::warn!(why, "PC renderer: no memory is put behind the card's addresses");
                std::thread::sleep(Duration::from_secs(5));
            }
        }
    }

    /// How far the card is. (One that is gone says it is through with everything.)
    pub(super) fn done(&self) -> u64 {
        // SAFETY: a plain query.
        unsafe { self.fence.GetCompletedValue() }
    }

    /// Waits until everything asked for so far is done: before a buffer or a heap of it goes.
    pub(super) fn settle(&self) {
        if let Err(why) = self.tell() {
            tracing::warn!(why, "PC renderer: failed to settle mappings and copies");
        }
        let n = self.told.load(Acquire);
        if self.done() < n {
            // SAFETY: our fence; without an event the call returns when it has come so far.
            if let Err(why) = unsafe { self.fence.SetEventOnCompletion(n, Default::default()) } {
                tracing::warn!(%why, "PC renderer: failed to wait for mappings and copies");
            }
        }
        if self.copied.load(Relaxed) != 0 {
            self.retire_copies();
        }
    }

    /// Unmapping can be the last use of a heap. Do not keep its buffers until another upload arrives.
    pub(super) fn retire_copies(&self) {
        let mut scratch = self.telling.lock().unwrap_or_else(|e| e.into_inner());
        if self.recycle {
            let finished = scratch.copier.finished(self.done());
            drop(scratch);
            drop(finished);
        } else {
            scratch.copier.retire(self.done());
        }
    }

    // Darner 6decdd9 (GPL-3.0-or-later).
    /// The fence's value behind all that was asked for before, which is on its way to the queue.
    fn hurried(&self) -> Result<u64, String> {
        if !self.works.load(Acquire) {
            self.tell()?;
            return Ok(self.told.load(Acquire));
        }
        let mut p = self.pending();
        if p.batch.is_empty() {
            return Ok(p.value - 1);
        }
        // (Awake it may be in its moment, or on its way with those before.)
        let first = !std::mem::replace(&mut p.wanted, true);
        p.asleep = false;
        let n = p.value;
        drop(p);
        if first {
            self.some.notify_one();
        }
        Ok(n)
    }

    /// Lists sent to `queue` from now on find all memory that was asked for before. Whether the queue has to wait for some of it.
    pub(crate) fn before(&self, queue: &ID3D12CommandQueue) -> Result<bool, String> {
        // (What somebody asks for at this moment may be missed, as it was where they came to the lock just behind us.)
        if self.fast && self.completed.load(Acquire) >= self.requested.load(Acquire) {
            self.hot.fetch_add(1, Relaxed);
            return Ok(false);
        }
        let n = self.hurried()?;
        if self.stream && self.completed.load(Relaxed) >= n {
            return Ok(false);
        }
        let done = self.done();
        if done >= n {
            if self.stream {
                self.completed.fetch_max(done, Release);
            }
            return Ok(false);
        }
        // Bounded to the regular queues. Any others still wait normally. Racing callers may both wait,
        // but none can observe an order until the driver's Wait has succeeded on this exact queue.
        let ordered = if self.stream {
            self.ordered.iter().find_map(|entry| {
                let (known, value) = entry.get_or_init(|| (queue.clone(), AtomicU64::new(0)));
                (known.as_raw() == queue.as_raw()).then_some(value)
            })
        } else {
            None
        };
        if ordered.is_some_and(|v| v.load(Acquire) >= n) {
            self.repeated.fetch_add(1, Relaxed);
            return Ok(false);
        }
        self.waits.fetch_add(1, Relaxed);
        // SAFETY: a queue of the same device; the signal for the value is on ours already, or the thread that puts it there is on its way. (A device that
        // is gone lets nobody wait.)
        unsafe { queue.Wait(&self.fence, n) }.map_err(err("a wait for mappings"))?;
        if let Some(value) = ordered {
            value.fetch_max(n, Release);
        }
        Ok(true)
    }

    pub(crate) fn line(&self) -> String {
        let n = |v: &AtomicU64| v.load(Relaxed);
        let mut line = format!("mappings: {} rows in {} calls behind {} signals; a queue waited for them {} times", n(&self.asked), n(&self.calls), n(&self.told), n(&self.waits));
        if n(&self.copied) != 0 {
            line.push_str(&format!("; {} copies to the card with {} MiB", n(&self.copied), n(&self.copied_bytes) >> 20));
        }
        format!(
            "{line}; ranges={} scratch={} release_after_unlock={} range_batches={} avoided_entries={} range_fallbacks={} lock_max_us={} submit_max_us={} repeated_waits_avoided={} space_opt={} without_lock={}",
            self.ranges, self.reuse, self.release_after_unlock, n(&self.row_batches), n(&self.tiles_saved), n(&self.retries),
            self.lock_us.swap(0, Relaxed), self.submit_us.swap(0, Relaxed), n(&self.repeated), self.space_opt, n(&self.hot)
        )
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::Weak;

    use super::super::space::buffer_desc;
    use super::super::testgpu::Gpu;
    use super::*;

    /// Every mapper there is, with its device.
    pub(super) static ALL: Mutex<Vec<(usize, Weak<Mapper>)>> = Mutex::new(Vec::new());

    /// The tests' lists run on queues of their own. Those wait for the mappers of their device, as the renderer's do for theirs.
    pub(in super::super) fn before(device: &ID3D12Device, queue: &ID3D12CommandQueue) {
        let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|(_, m)| m.strong_count() > 0);
        for m in all.iter().filter(|(d, _)| *d == device.as_raw() as usize).filter_map(|(_, m)| m.upgrade()) {
            m.before(queue).expect("a wait");
        }
    }

    #[test]
    fn mapper_stays_below_time_critical_unless_the_old_priority_is_requested() {
        for n in [4, 12, 13, 24] {
            assert_eq!(priority(n, true), THREAD_PRIORITY_HIGHEST);
            assert_eq!(priority(n, false), if n > 12 { THREAD_PRIORITY_TIME_CRITICAL } else { THREAD_PRIORITY_HIGHEST });
        }
    }

    fn calls(rows: &[(usize, usize, Row)]) -> Vec<(usize, Vec<Row>)> {
        let mut commands = Vec::new();
        super::calls(rows, &mut Groups::default(), |n, spans| commands.push((n, spans.to_vec())));
        commands
    }

    fn disjoint(rows: &[(usize, usize, Row)]) -> Option<Vec<(usize, Vec<Row>)>> {
        let mut commands = Vec::new();
        super::disjoint(rows, &mut Groups::default(), |n, spans| commands.push((n, spans.to_vec())))?;
        Some(commands)
    }

    #[test]
    fn overlap_fallback_reuses_storage_and_never_submits_a_partial_batch() {
        let rows = [(1, 7, Row { to: 0, from: 4, tiles: 32 }), (1, 0, Row { to: 12, from: 0, tiles: 2 })];
        let mut groups = Groups::default();
        let mut previous = None;
        for _ in 0..3 {
            assert!(super::disjoint(&rows, &mut groups, |_, _| panic!("overlap")).is_none());
            let mut commands = Vec::new();
            super::calls(&rows, &mut groups, |n, spans| commands.push((n, spans.to_vec())));
            assert_eq!(commands, [
                (1, vec![Row { to: 12, from: 0, tiles: 2 }]),
                (0, vec![Row { to: 0, from: 4, tiles: 12 }, Row { to: 14, from: 18, tiles: 18 }]),
            ]);
            let buffers = (groups.order.as_ptr(), groups.tiles.as_ptr(), groups.spans.as_ptr());
            if let Some(before) = previous.replace(buffers) {
                assert_eq!(buffers, before);
            }
            super::calls(&[], &mut groups, |_, _| panic!("stale tiles"));
        }
    }

    #[test]
    fn range_batches_match_expanded_tile_order_and_merged_spans() {
        let row = |to, from, tiles| Row { to, from, tiles };
        let mut asked = [
            (1, 7, row(8, 32, 8)),
            (1, 7, row(0, 24, 8)),
            (1, 8, row(16, 4, 6)),
            (2, 7, row(5, 1, 1)),
            (1, 0, row(24, 12, 9)),
            (1, 0, row(22, 0, 2)),
            (1, 7, row(33, 0, 6)),
            (1, 7, row(39, 14, 12)),
            (3, 0, row(0, 3, 32)),
        ];
        for _ in 0..asked.len() {
            assert_eq!(disjoint(&asked).unwrap(), calls(&asked));
            asked.rotate_left(1);
        }
        assert_eq!(disjoint(&[]).unwrap(), calls(&[]));
        assert_eq!(disjoint(&asked[8..]).unwrap(), calls(&asked[8..]));
    }

    #[test]
    fn overlapping_tile_updates_require_the_reference_last_writer() {
        let row = |to, from, tiles| Row { to, from, tiles };
        let base = (1, 7, row(10, 0, 16));
        for overlay in [(1, 0, row(12, 0, 3)), (1, 7, row(10, 0, 16)), (1, 9, row(25, 0, 9)), (1, 9, row(9, 2, 9))] {
            assert!(disjoint(&[base, overlay]).is_none());
            assert!(disjoint(&[overlay, base]).is_none());
        }
        assert!(disjoint(&[(1, 7, row(0, 0, 0))]).is_none());
        assert!(disjoint(&[(1, 7, row(u32::MAX, 0, 1))]).is_none());
        assert!(disjoint(&[(1, 7, row(0, u32::MAX, 1))]).is_none());
    }

    #[test]
    fn disjoint_mapping_is_exact_for_disordered_and_sparse_batches() {
        let mut state = 1u32;
        let mut next = || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            state >> 8
        };
        for len in 1..=128 {
            let mut rows = Vec::new();
            for n in 0..len {
                let row = Row { to: n * 32, from: next() % 128, tiles: 1 + next() % 32 };
                rows.push(((next() % 5) as usize, (next() % 4) as usize, row));
                let i = next() as usize % rows.len();
                rows.swap(n as usize, i);
            }
            assert_eq!(disjoint(&rows).unwrap(), calls(&rows));
        }
    }

    #[test]
    fn large_disjoint_walk_matches_expansion() {
        let rows: Vec<_> = (0..128u32).rev().map(|i| {
            (1, 2, Row { to: i * 128, from: i * 128, tiles: 128 })
        }).collect();
        let batch = disjoint(&rows).unwrap();
        assert_eq!(batch, calls(&rows));
        assert_eq!(batch, [(127, vec![Row { to: 0, from: 0, tiles: 16_384 }])]);
    }

    #[test]
    fn many_rows_become_few_calls() {
        let row = |to, from, tiles| Row { to, from, tiles };
        // Two buffers, three heaps. Neighbours become one row, however they were asked for.
        let asked = [(1, 7, row(5, 30, 1)), (1, 8, row(9, 0, 1)), (2, 7, row(5, 1, 1)), (1, 7, row(4, 29, 1)), (1, 7, row(6, 31, 2)), (1, 7, row(20, 3, 1))];
        assert_eq!(calls(&asked), [(3, vec![row(4, 29, 4), row(20, 3, 1)]), (1, vec![row(9, 0, 1)]), (2, vec![row(5, 1, 1)])]);
        // The last word on a place counts, also where it is in the middle of a row, and that nothing is there.
        let asked = [(1, 7, row(10, 0, 8)), (1, 0, row(12, 0, 3)), (1, 9, row(13, 5, 1)), (1, 0, row(17, 0, 1)), (1, 0, row(18, 0, 1))];
        let told = [(1, vec![row(12, 0, 1), row(14, 0, 1), row(17, 0, 2)]), (0, vec![row(10, 0, 2), row(15, 5, 2)]), (2, vec![row(13, 5, 1)])];
        assert_eq!(calls(&asked), told);
        assert!(calls(&[]).is_empty());
    }

    #[test]
    fn staged_copies_join_only_exact_unions_in_the_same_batch() {
        assert_eq!(joined(20, 8, 12, 8), Some((12, 16)));
        assert_eq!(joined(20, 8, 21, 1), Some((20, 8)));
        assert_eq!(joined(20, 8, 25, 7), Some((20, 12)));
        assert_eq!(joined(20, 8, 11, 8), None);
        assert_eq!(joined(20, 8, 29, 8), None);
        let Some(gpu) = Gpu::get() else { return };
        let m = Mapper::new(&gpu.device).unwrap();
        let buffer = || super::super::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 64, D3D12_RESOURCE_FLAG_NONE);
        let (from, to, other) = (buffer(), buffer(), buffer());
        gpu.write_buffer(&from, 0, &[9; 64]);
        gpu.write_buffer(&to, 0, &[1; 64]);
        let copy = |at, len| Bytes { from: from.clone(), to: to.clone(), at, len };
        m.copy([copy(8, 4), copy(4, 6), copy(5, 1), copy(13, 2), Bytes { to: other.clone(), ..copy(13, 2) }]);
        assert_eq!(m.pending().batch.copies.len(), if m.space_opt { 3 } else { 5 });
        assert_eq!(gpu.read_buffer(&to, 3, 13), [1, 9, 9, 9, 9, 9, 9, 9, 9, 1, 9, 9, 1]);
        assert_eq!(gpu.read_buffer(&other, 13, 2), [9; 2]);
        assert_eq!(m.copied_bytes.load(Relaxed), if m.space_opt { 12 } else { 15 });
    }

    #[test]
    fn copies_alone_wake_the_worker_and_order_the_waiting_queue() {
        use super::super::testgpu::committed;

        let Some(gpu) = Gpu::get() else { return };
        let m = Mapper::new(&gpu.device).unwrap();
        let buffer = || committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 64, D3D12_RESOURCE_FLAG_NONE);
        let (from, to) = (buffer(), buffer());
        gpu.write_buffer(&from, 0, &[7; 64]);
        gpu.write_buffer(&to, 0, &[42; 64]);
        let bytes = |at, len| Bytes { from: from.clone(), to: to.clone(), at, len };
        m.copy([bytes(0, 0)]);
        assert_eq!((m.sent(), m.requested.load(Acquire)), (0, 0));
        assert!(!m.before(&gpu.queue).unwrap());
        m.copy([bytes(1, 3), bytes(4, 4), bytes(9, 1)]);
        assert_eq!(m.pending().batch.copies.len(), 2);
        assert_eq!(m.sent(), 1);
        assert_eq!(gpu.read_buffer(&to, 0, 11), [42, 7, 7, 7, 7, 7, 7, 7, 42, 7, 42]);
        assert_eq!((m.copied.load(Relaxed), m.copied_bytes.load(Relaxed)), (2, 8));
        let worker = m.clone();
        let worker = std::thread::spawn(move || worker.work());
        let since = Instant::now();
        while !m.pending().asleep {
            assert!(since.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
        let telling = m.telling.lock().unwrap();
        m.copy([bytes(8, 1)]);
        let signal = m.sent();
        assert_eq!((signal, m.requested.load(Acquire)), (2, 2));
        assert!(m.before(&gpu.queue).unwrap());
        assert!(m.pending().wanted);
        assert!(m.done() < signal);
        drop(telling);
        assert_eq!(gpu.read_buffer(&to, 8, 1), [7]);
        assert!(!m.before(&gpu.queue).unwrap());
        if m.fast {
            // What is known to be done takes no lock. Whatever is asked for next ends that.
            let _held = m.pending();
            assert_eq!(m.completed.load(Acquire), signal);
            assert!(!m.before(&gpu.queue).unwrap());
        }
        {
            let _pending = m.pending();
            m.works.store(false, Release);
            m.some.notify_one();
        }
        worker.join().unwrap();
        m.settle();
        assert!(m.telling.lock().unwrap().copier.under_way.is_empty());
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn a_batchs_storage_serves_again_without_keeping_references() {
        use super::super::testgpu::committed;

        let Some(gpu) = Gpu::get() else { return };
        for recycle in [false, true] {
            let mut m = Arc::into_inner(Mapper::new(&gpu.device).unwrap()).unwrap();
            m.recycle = recycle;
            let mut reserved: Option<ID3D12Resource> = None;
            // SAFETY: a plain creation.
            unsafe { gpu.device.CreateReservedResource(&buffer_desc(64 << 16, D3D12_RESOURCE_FLAG_NONE), D3D12_RESOURCE_STATE_COMMON, None, &mut reserved) }.unwrap();
            let reserved = reserved.unwrap();
            let buffer = || committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 64, D3D12_RESOURCE_FLAG_NONE);
            let (from, to) = (buffer(), buffer());
            // SAFETY: a reference taken and given back; the caller's keeps the object alive.
            let references = |r: &ID3D12Resource| unsafe {
                let vtable = Interface::vtable(r);
                (vtable.base__.base__.base__.base__.AddRef)(r.as_raw());
                (vtable.base__.base__.base__.base__.Release)(r.as_raw())
            };
            let before = [&reserved, &from, &to].map(references);
            gpu.write_buffer(&from, 0, &[1; 64]);
            gpu.write_buffer(&to, 0, &[0; 64]);
            let mut storage = Vec::new();
            for turn in 0..6u8 {
                gpu.write_buffer(&from, 0, &[turn + 1; 64]);
                for tile in 0..4 {
                    m.map(&reserved, None, &[Row { to: 2 * tile, from: 0, tiles: 1 }]);
                }
                // (With a gap, so they stay two.)
                m.copy([0, 32].map(|at| Bytes { from: from.clone(), to: to.clone(), at, len: 16 }));
                let n = m.sent();
                m.tell().unwrap();
                while m.done() < n {
                    std::thread::yield_now();
                }
                let read = gpu.read_buffer(&to, 0, 64);
                assert_eq!([read[0], read[16], read[47], read[48]], [turn + 1, 0, turn + 1, 0]);
                let kept = m.sources.lock().unwrap();
                assert!(kept.is_empty());
                assert_eq!(kept.capacity() != 0, recycle);
                storage.push(kept.as_ptr() as usize);
                assert_eq!(references(&reserved), before[0], "nothing of a batch that was told is kept");
                let copies = m.pending().batch.copies.capacity();
                assert!(m.pending().batch.is_empty() && m.pending().batch.copies.is_empty());
                // The first list gives its storage back when the second runs, and that one is for the third batch.
                assert_eq!(copies != 0, recycle && turn >= 2);
            }
            // Two allocations change places: one is told while the other gathers.
            if recycle {
                assert_eq!(storage[2..4], storage[4..6]);
            }
            m.settle();
            assert!(m.telling.lock().unwrap().copier.under_way.is_empty());
            assert_eq!([&reserved, &from, &to].map(references), before);
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn many_rows_at_once_lie_where_they_should_and_go_again() {
        const TILE: u64 = 65536;
        let Some(gpu) = Gpu::get() else { return };
        let m = Mapper::new(&gpu.device).expect("a mapper");
        // SAFETY: plain creations.
        let (buffer, heap) = unsafe {
            let mut buffer: Option<ID3D12Resource> = None;
            gpu.device.CreateReservedResource(&buffer_desc(64 * TILE, D3D12_RESOURCE_FLAG_NONE), D3D12_RESOURCE_STATE_COMMON, None, &mut buffer).unwrap();
            let desc = D3D12_HEAP_DESC {
                SizeInBytes: 16 * TILE,
                Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
                ..Default::default()
            };
            let mut heap: Option<ID3D12Heap> = None;
            gpu.device.CreateHeap(&desc, &mut heap).unwrap();
            (buffer.unwrap(), heap.unwrap())
        };
        assert_eq!((m.sent(), m.done()), (0, 0), "nothing was mapped so far");
        // Tiles 0..3 at 40, 8 and 9 at 2, and tile 1 a second time at 63.
        let row = |to, from, tiles| Row { to, from, tiles };
        m.map(&buffer, Some(&heap), &[row(40, 0, 3), row(2, 8, 2), row(63, 1, 1)]);
        {
            let p = m.pending();
            assert_eq!(p.batch.sources.len(), if m.shared_refs { 1 } else { 3 });
            assert_eq!(p.batch.rows.len(), 3);
        }
        let n = m.sent();
        assert_eq!((n, m.done(), m.told.load(Relaxed)), (1, 0, 0), "it is only written down");
        for (tile, byte) in [(40u64, 1u8), (41, 2), (42, 3), (2, 4), (3, 5)] {
            gpu.write_buffer(&buffer, tile * TILE + 100, &[byte; 4]);
        }
        assert!(m.done() >= n && m.sent() == n, "lists have run since");
        {
            let scratch = m.telling.lock().unwrap();
            assert!(scratch.pending_rows.is_empty());
            assert_eq!(scratch.pending_rows.capacity() >= 3, m.reuse);
        }
        let seen = |tile: u64| gpu.read_buffer(&buffer, tile * TILE + 100, 4)[0];
        assert_eq!([40, 41, 42, 2, 3, 63, 0].map(seen), [1, 2, 3, 4, 5, 2, 0]);
        m.map(&buffer, None, &[row(41, 0, 2), row(2, 0, 1)]);
        assert!(m.sent() > n);
        assert_eq!([40, 41, 42, 2, 3, 63].map(seen), [1, 0, 0, 0, 5, 2]);
        // In one go what counts is what was asked for last: 41 shows the fourth tile and 40 nothing. And `settle` goes to the queue itself.
        m.map(&buffer, Some(&heap), &[row(41, 1, 1), row(40, 1, 1)]);
        m.map(&buffer, None, &[row(40, 0, 2)]);
        m.map(&buffer, Some(&heap), &[row(41, 9, 1)]);
        let (n, before) = (m.sent(), m.calls.load(Relaxed));
        m.settle();
        assert_eq!((m.done(), m.sent(), m.calls.load(Relaxed) - before), (n, n, 2));
        assert_eq!([40, 41, 3].map(seen), [0, 5, 5]);
        // Exercise both routing decisions on the actual mapping queue.
        m.map(&buffer, Some(&heap), &[row(24, 8, 8), row(16, 0, 8)]);
        m.settle();
        assert_eq!([16, 17, 18, 24, 25].map(seen), [1, 2, 3, 4, 5]);
        assert_eq!(m.row_batches.load(Relaxed), u64::from(m.ranges));
        m.map(&buffer, None, &[row(16, 0, 16)]);
        m.map(&buffer, Some(&heap), &[row(17, 9, 1)]);
        m.settle();
        assert_eq!([16, 17, 18, 24, 25].map(seen), [0, 5, 0, 0, 0]);
        assert_eq!(m.retries.load(Relaxed), u64::from(m.ranges));
        // A nonempty pending batch shifts the groups' source indices. Later
        // groups still win over earlier rows and the preceding null mapping.
        m.map(&buffer, None, &[row(24, 0, 2)]);
        let groups = [[row(24, 0, 1), row(25, 1, 1)], [row(24, 9, 1), row(26, 8, 1)]];
        m.map_groups(4, groups.into_iter().map(|rows| Ok((&buffer, &heap, rows.into_iter())))).unwrap();
        {
            let p = m.pending();
            let indices: Vec<_> = p.batch.rows.iter().map(|r| r.0).collect();
            assert_eq!(indices, if m.shared_refs { [0, 1, 1, 2, 2] } else { [0, 1, 2, 3, 4] });
        }
        m.settle();
        assert_eq!([24, 25, 26].map(seen), [5, 2, 4]);
        // Groups can be all there is of a batch, and so can one mapping. Neither has a settle() or another request beside it here that would say how far
        // to wait: without it the lists that look would find what was there before.
        let before = m.sent();
        let groups = [[row(24, 0, 1)], [row(25, 9, 1)]];
        m.map_groups(2, groups.into_iter().map(|rows| Ok((&buffer, &heap, rows.into_iter())))).unwrap();
        assert_eq!(m.requested.load(Acquire), before + 1);
        assert_eq!([24, 25].map(seen), [1, 5]);
        m.map(&buffer, Some(&heap), &[row(24, 9, 1)]);
        assert_eq!(m.requested.load(Acquire), before + 2);
        assert_eq!([24, 25].map(seen), [5, 5]);
        // A thread that does nothing else takes it there soon.
        let worker = m.clone();
        let worker = std::thread::spawn(move || worker.work());
        for tile in 0..20 {
            m.map(&buffer, Some(&heap), &[row(10, tile % 4, 1)]);
            let (n, since) = (m.sent(), std::time::Instant::now());
            while m.done() < n {
                assert!(since.elapsed() < Duration::from_secs(5), "nobody went");
                std::thread::yield_now();
            }
        }
        // While it goes, lists are submitted without standing behind it, and find what they should. (All of it, whether it was told already or not.)
        assert!(m.works.load(Relaxed));
        // SAFETY: another independent queue on the same device.
        let other: ID3D12CommandQueue = unsafe { gpu.device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()) }.unwrap();
        for turn in 0..50u32 {
            let telling = m.telling.lock().unwrap();
            m.map(&buffer, Some(&heap), &[row(10, turn % 4, 1)]);
            let n = m.sent();
            let before = m.waits.load(Relaxed);
            m.before(&gpu.queue).expect("a wait");
            m.before(&gpu.queue).expect("same queue, same pending signal");
            m.before(&other).expect("a different queue needs its own wait");
            assert_eq!(m.waits.load(Relaxed) - before, if m.stream { 2 } else { 3 });
            assert!(m.sent() == n && m.done() < n, "nobody could go to the queue");
            drop(telling);
            gpu.write_buffer(&buffer, 10 * TILE + 200, &[turn as u8 + 1; 4]);
            assert!(m.done() >= n);
            m.map(&buffer, Some(&heap), &[row(11, turn % 4, 1)]);
            assert_eq!(gpu.read_buffer(&buffer, 11 * TILE + 200, 4)[0], turn as u8 + 1);
        }
        // Every queue lists are sent to remembers what it has waited for, as many as the renderer has: a second look costs none of them a wait. (With
        // room for four, the queues for dispatches behind them waited again at every call.) One more than there is room for still waits, as it must.
        use super::super::submit::CARDS;
        assert_eq!(m.ordered.len(), CARDS);
        // SAFETY: more independent queues on the same device.
        let more: Vec<ID3D12CommandQueue> =
            (0..CARDS).map(|_| unsafe { gpu.device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()) }.unwrap()).collect();
        let queues: Vec<&ID3D12CommandQueue> = [&gpu.queue, &other].into_iter().chain(&more).collect();
        let remembered = |queue: &ID3D12CommandQueue| m.ordered.iter().any(|entry| entry.get().is_some_and(|(known, _)| known.as_raw() == queue.as_raw()));
        {
            let telling = m.telling.lock().unwrap();
            m.map(&buffer, Some(&heap), &[row(10, 0, 1)]);
            let n = m.sent();
            // The first look: every one of them waits. The second: only those there was no room for.
            let first: Vec<bool> = queues.iter().map(|queue| m.before(queue).expect("a wait")).collect();
            let second: Vec<bool> = queues.iter().map(|queue| m.before(queue).expect("a wait")).collect();
            assert!(m.sent() == n && m.done() < n, "nobody could go to the queue");
            if m.stream {
                let has: Vec<bool> = queues.iter().map(|queue| remembered(queue)).collect();
                assert_eq!((first, second.clone()), (vec![true; queues.len()], has.iter().map(|has| !has).collect::<Vec<_>>()));
                // All the room is used, by these or by queues of the tests' own, and it is room for more than the four there were.
                assert!(m.ordered.iter().all(|entry| entry.get().is_some()));
                let ours = has.iter().filter(|&&has| has).count();
                assert!(ours > 4 && ours < queues.len() && has[..2] == [true; 2], "{has:?}");
            } else {
                assert_eq!((first, second), (vec![true; queues.len()], vec![true; queues.len()]));
            }
            drop(telling);
            let since = Instant::now();
            while m.done() < n {
                assert!(since.elapsed() < Duration::from_secs(5), "nobody went");
                std::thread::yield_now();
            }
        }
        {
            let _pending = m.pending();
            m.works.store(false, Release);
            m.some.notify_one();
        }
        worker.join().unwrap();
        println!("{}", m.line());
        let said = gpu.complaints();
        assert!(said.is_empty(), "{said:?}");
    }
}
