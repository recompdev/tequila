//! The layer's allocator of streamed memory, in place of the title's pager.
//!
//! **What it replaces.** The title's pager hands streamed resources
//! address ranges in two windows (A for the CPU, B for the GPU) and
//! maps pool pages under them with page-mapping calls on its own copy
//! queue. Here the windows are one
//! arena of ordinary title memory, write-watched like any plain reservation
//! (`crate::watch`), and nothing is mapped or unmapped in it: the
//! front end replaces the pager's entry points whole (`apps/larp`
//! `hooks::stream_pager`) and they call this module. `xmem_pager_init`
//! publishes the arena as both windows, so every address the title derives
//! from them (window B to A and back) is the arena address itself; the
//! title's own windows stay reserved and idle.
//!
//! **The arena.** A reservation of the window's size in the title's own
//! window's address range, made by the runtime as the title's plain
//! reservations are (`larp_hle` xmem `XMemVirtualAlloc`, registered in
//! `crate::regions`). Its pages are committed where the title's pager
//! mapped pool pages. A block commits just the prefix covering its chunk,
//! rounded to 64 KiB. Empty small pages and returned blocks can stay
//! committed in a bounded per-order warm pool until reused or evicted.
//! An evicted block rejoins the buddy allocator only after its off-lock
//! decommit completes. A stale access can see old or reused bytes. The
//! layer's own reads of title memory at an address it holds from before a
//! release go through the kernel and can fail there (`crate::safecopy`). Two
//! of its accesses come after the recording. The rectangle expansion
//! (`crate::draw`) reads its vertices at the submission: a streamed
//! buffer's only where a pipeline got no rectangle stage and its vertex
//! buffer is a piece (the pieces' line counts those reads). It reads a
//! piece's system copy with a copy that fails instead of faulting
//! (`crate::safecopy` `copy_known`): a page decommitted by then leaves the
//! rectangles zeroed and not drawn (counted in the pieces' line), and one
//! handed out again holds the next owner's bytes, as on the console. A
//! read-back's rows (`crate::host` `read_backs`) are written to the
//! address of the title's buffer object, which for a streamed buffer is
//! its piece's and no memory at all (`crate::pieces`).
//!
//! **The shapes.** As the title's pager hands them out:
//! - A chunk of over 61441 bytes gets a block of its own: 64 KiB pages, a
//!   power of two of them, aligned to the block's size, from a buddy
//!   allocator over the arena's pages ([`Buddy`]). Prefer the newest warm
//!   block of that order, then the lowest free address that fits.
//! - A smaller chunk gets 4 KiB slots in a small page (one 64 KiB page of 16
//!   slots); a chunk of the CPU (a resource map's virtual chunk) and one of
//!   the GPU (a physical chunk) never share a page. The first run of free
//!   slots that fits is taken, in the lowest page that has one.
//! - A map with a page count (`small_pages`, the trim of its last virtual
//!   chunk) gives back all of that chunk but its first slots: its page
//!   becomes a small page whose first `small_pages` slots stay handed out.
//!
//! **The budget.** The title's counter `g_mem_stream_pool_used` is kept as
//! the title's pager keeps it, under the title's own lock
//! (`g_xmem_pager_lock`, through the title's lock functions): a block costs
//! its chunk's size rounded to 64 KiB, a new small page adds 64 KiB, and an
//! emptied small page takes it back. A map reserves its
//! blocks' budget first; small chunks reuse existing pages before charging
//! for a new one. Any budget refusal sets `g_mem_stream_starved`, and a
//! failed map returns its reservation and all its hand-outs. The peak is
//! kept. This module keeps its own count from what it holds, for the frame
//! line beside the title's.
//!
//! **The GPU side.** Nothing of the arena is on the card: a buffer whose
//! memory lies in it has a piece of the layer's buffers (`crate::pieces`),
//! made from its bytes there and released when the memory comes back here
//! (a block, a small page's slots), and the ray-tracing structures named
//! in that memory end with it (`crate::rt::released`). Mip levels hold no
//! range of the arena: they are held under handles (`crate::mips`). A
//! loaded texture's bytes come with its chunk and go to the card under a
//! handle at the place; the pages that hold nothing else stay handed out
//! and committed, their content given up (`crate::streamed::placed`). Where
//! the title's pager would have unmapped pages of window B, the texture
//! events hear it (`crate::texevents::unmapped`).
//!
//! **Reads in flight.** The title's pager counts a block's users: a storage
//! read into a block holds it from its enqueue to its batch's poll, so a
//! block released meanwhile is not handed out again until the read is done.
//! Here a block or an emptied small page that a read the layer serves still
//! writes ([`install`]'s question, answered by the storage queue) rests
//! until it does not, and is looked at again before the next block is taken.
//! On a shared page, only released slots still being written stay reserved.
//! Recheck those when the same class needs space, before charging a new page.
//! The title's count leaves at the release, as the title's does.
//!
//! **Checks.** A wrong hand-out corrupts memory silently. Every hand-out is
//! taken from free space only, so two live ones cannot overlap; every
//! release is checked against what is live there (a block of that shape, or
//! slots all handed out), and one that does not match is refused and said
//! loudly ([`breach`]).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::{self, Relaxed}};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

/// The pager's page and a small page's slot.
pub const PAGE: usize = 64 << 10;
const SLOT: usize = 4 << 10;
/// The smallest chunk that gets a block of its own (the title's
/// `xmem_pager_alloc_resource_map`: a chunk of 0 to 61441 bytes gets slots).
const BIG: u64 = 61442;
/// Orders of the buddy allocator: blocks of 1 to 2^MAX_ORDER pages.
const MAX_ORDER: usize = 20;

// Adapted from ExzoTikStyle's larpcity/larp#6758. This replaces the
// kept-page bitmap, so warm and buddy ownership never overlap.
/// Maximum committed bytes retained in the per-order warm LIFO pool under healthy commit headroom.
const WARM_CAP_NORMAL: u64 = 512 << 20;
/// Reduced warm pool cap when system commit headroom drops below [`HEADROOM_LOW`].
const WARM_CAP_LOW: u64 = 128 << 20;
/// Warm pool cap when system commit headroom drops below [`HEADROOM_CRITICAL`].
const WARM_CAP_CRITICAL: u64 = 0;
const HEADROOM_LOW: u64 = 6 << 30;
const HEADROOM_CRITICAL: u64 = 3 << 30;
const HEADROOM_REFRESH: Duration = Duration::from_millis(250);
/// With [`keep_commit`], the pool may also take this share (1/4) of the
/// commit and physical headroom past [`KEEP_SPARE`], up to [`WARM_CAP_KEEP`],
/// on a host with more than [`KEEP_INSTALLED`] of memory. Every other host
/// keeps [`warm_cap_for_headroom`]'s caps, however much is free.
const KEEP_INSTALLED: u64 = 16 << 30;
const KEEP_SPARE: u64 = 8 << 30;
const KEEP_SHARE: u64 = 4;
const WARM_CAP_KEEP: u64 = 2 << 30;
/// Live blocks' kept tails take at most this share (1/4) of the cap, so they
/// cannot push the reusable blocks out of the pool.
const TAIL_SHARE: u64 = 4;
/// How many of an order's newest warm blocks are looked at for the best fit.
const FIT_SCAN: usize = 16;

static ARENA_GEN: AtomicU64 = AtomicU64::new(0);
static ARENA_LIFECYCLE: Mutex<()> = Mutex::new(());
// Absolute committed pages that outlived their arena (storage writes or
// failed decommits). Only an overlapping reservation can adopt them.
static RETIRED_PAGES: Mutex<BTreeSet<usize>> = Mutex::new(BTreeSet::new());
static ACTIVE_DECOMMITS: AtomicUsize = AtomicUsize::new(0);
static DECOMMIT_WAIT: Mutex<()> = Mutex::new(());
static DECOMMIT_CV: Condvar = Condvar::new();
static WARM_CAP_CACHE: Mutex<Option<std::time::Instant>> = Mutex::new(None);
static LAST_WARM_CAP: AtomicU64 = AtomicU64::new(WARM_CAP_NORMAL);
const MAX_RECLAIM_RETRIES: usize = 2;

#[cfg(test)]
static TEST_HEADROOM: AtomicU64 = AtomicU64::new(u64::MAX);
#[cfg(test)]
static TEST_KEEP: AtomicBool = AtomicBool::new(true);

/// Streamed pages stay committed across reuse while the host has room
/// (`LARP_STREAM_KEEP_COMMIT`, default on): the warm pool grows with spare
/// headroom, reused blocks keep their tails, a full arena gives back only
/// the blocks in the way, and adjacent decommits are one call. Off: at most
/// [`WARM_CAP_NORMAL`], every tail trimmed, the whole pool drained for room.
fn keep_commit() -> bool {
    #[cfg(test)]
    {
        TEST_KEEP.load(Relaxed)
    }
    #[cfg(not(test))]
    {
        static ON: OnceLock<bool> = OnceLock::new();
        crate::perf_flags::env_bool(&ON, "LARP_STREAM_KEEP_COMMIT", "streamed memory stays committed across reuse")
    }
}

fn warm_cap_for_headroom(headroom: Option<u64>) -> u64 {
    match headroom {
        None => WARM_CAP_NORMAL,
        Some(h) if h < HEADROOM_CRITICAL => WARM_CAP_CRITICAL,
        Some(h) if h < HEADROOM_LOW => WARM_CAP_LOW,
        Some(_) => WARM_CAP_NORMAL,
    }
}

/// The host's physical memory in bytes, None if it cannot be told. Windows
/// leaves out what the firmware reserves, so 16 GiB installed reads as less.
fn installed_memory() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    static BYTES: OnceLock<Option<u64>> = OnceLock::new();
    *BYTES.get_or_init(|| {
        // SAFETY: plain data the call fills in.
        let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        // SAFETY: a sized structure.
        let ok = unsafe { GlobalMemoryStatusEx(&mut m) } != 0;
        (ok && m.ullTotalPhys != 0).then_some(m.ullTotalPhys)
    })
}

/// The warm pool's cap for the host's installed memory and its commit and
/// physical headroom.
fn warm_cap_for(keep: bool, installed: Option<u64>, headroom: Option<(u64, u64)>) -> u64 {
    let cap = warm_cap_for_headroom(headroom.map(|(commit, _)| commit));
    if !keep || cap < WARM_CAP_NORMAL || installed.is_none_or(|bytes| bytes <= KEEP_INSTALLED) {
        return cap;
    }
    // Both, as kept pages are resident: a large page file is no spare RAM.
    let spare = headroom.map_or(0, |(commit, physical)| commit.min(physical).saturating_sub(KEEP_SPARE));
    (cap + spare / KEEP_SHARE).min(WARM_CAP_KEEP) & !(PAGE as u64 - 1)
}

/// The most `LARP_ARENA_KEEP` (MiB) allows, where it is set.
fn configured_warm_cap() -> Option<u64> {
    static LIMIT: OnceLock<Option<u64>> = OnceLock::new();
    *LIMIT.get_or_init(|| {
        std::env::var("LARP_ARENA_KEEP").ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(|mb| mb.saturating_mul(1 << 20))
    })
}

/// Sample before acquiring either pager lock. Contenders reuse the last
/// sample instead of waiting on a system query.
fn cached_warm_cap() -> u64 {
    #[cfg(test)]
    {
        let headroom = TEST_HEADROOM.load(Relaxed);
        if headroom != u64::MAX {
            return warm_cap_for(keep_commit(), installed_memory(), Some((headroom, headroom)));
        }
    }
    if crate::heaps::low_ram() {
        return 0;
    }
    let limit = configured_warm_cap().unwrap_or(u64::MAX);
    if let Ok(mut checked) = WARM_CAP_CACHE.try_lock() {
        let now = std::time::Instant::now();
        if checked.is_none_or(|last| now.saturating_duration_since(last) >= HEADROOM_REFRESH) {
            let cap = warm_cap_for(keep_commit(), installed_memory(), crate::pipeline::avail_memory_headroom());
            LAST_WARM_CAP.store(cap, Relaxed);
            *checked = Some(now);
        }
    }
    LAST_WARM_CAP.load(Relaxed).min(limit)
}

#[derive(Clone, Copy, Debug)]
struct PendingDecommit {
    page: u32,
    order: Option<usize>,
    committed: u32,
}

impl PendingDecommit {
    /// The pages nothing else can hold: a whole block's, or just a tail's.
    fn span(&self) -> u32 {
        self.order.map_or(self.committed, |order| 1 << order)
    }
}

/// Decommits `items`, leaving 0 committed pages in those that were. Adjacent
/// ones share a call, as each call flushes every processor's TLB.
fn decommit_items(base: usize, items: &mut [PendingDecommit]) {
    if keep_commit() {
        items.sort_unstable_by_key(|item| item.page);
        for run in items.chunk_by_mut(|a, b| a.page + a.span() == b.page) {
            let [first, .., last] = &*run else { continue };
            let (page, span) = (first.page, last.page + last.committed - first.page);
            let committed = run.iter().map(|item| item.committed).sum();
            if State::decommit_at(base, page, span, committed) {
                run.iter_mut().for_each(|item| item.committed = 0);
            }
        }
    }
    // The rest, and each block of a run the host refused.
    for item in items.iter_mut().filter(|item| item.committed != 0) {
        if State::decommit_at(base, item.page, item.committed, item.committed) {
            item.committed = 0;
        }
    }
}

fn retire_pages(base: usize, page: u32, committed: u32) {
    let start = base + page as usize * PAGE;
    let mut retired = RETIRED_PAGES.lock().unwrap_or_else(|e| e.into_inner());
    retired.extend((0..committed).map(|i| start + i as usize * PAGE));
}

struct DecommitGuard;

impl DecommitGuard {
    fn acquire() -> Self {
        ACTIVE_DECOMMITS.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for DecommitGuard {
    fn drop(&mut self) {
        if ACTIVE_DECOMMITS.fetch_sub(1, Ordering::AcqRel) == 1 {
            let _guard = DECOMMIT_WAIT.lock().unwrap_or_else(|e| e.into_inner());
            DECOMMIT_CV.notify_all();
        }
    }
}

fn wait_pending_decommits() {
    if ACTIVE_DECOMMITS.load(Ordering::Acquire) == 0 {
        return;
    }
    let mut guard = DECOMMIT_WAIT.lock().unwrap_or_else(|e| e.into_inner());
    while ACTIVE_DECOMMITS.load(Ordering::Acquire) != 0 {
        guard = DECOMMIT_CV.wait(guard).unwrap_or_else(|e| e.into_inner());
    }
}

struct PendingBatch {
    base: usize,
    arena_gen: u64,
    items: Vec<PendingDecommit>,
    _guard: DecommitGuard,
}

#[derive(Default)]
struct WarmPool {
    by_order: [VecDeque<WarmBlock>; MAX_ORDER + 1],
    next_age: u64,
    bytes: u64,
}

struct WarmBlock {
    page: u32,
    committed: u32,
    age: u64,
}

impl WarmPool {
    fn push(&mut self, page: u32, order: usize, committed: u32) {
        debug_assert!((1..=1 << order).contains(&committed));
        self.by_order[order].push_back(WarmBlock { page, committed, age: self.next_age });
        self.next_age += 1;
        self.bytes += u64::from(committed) * PAGE as u64;
    }

    fn pop_for(&mut self, order: usize, needed: u32) -> Option<WarmBlock> {
        // Buddy order rounds up. A 5-page and an 8-page request share
        // an order, but alternating their blocks adds a VirtualAlloc
        // under both pager locks and a tail decommit on every cycle.
        // Prefer a recent exact prefix. Keep the search and the shift
        // bounded, and preserve age order for global eviction.
        const RECENT: usize = 8;
        let q = &mut self.by_order[order];
        let block = if q.back()?.committed == needed || order == 0 {
            q.pop_back()?
        } else if let Some(back) = q.iter().rev().take(RECENT).position(|b| b.committed == needed) {
            q.remove(q.len() - 1 - back)?
        } else {
            q.pop_back()?
        };
        self.bytes -= u64::from(block.committed) * PAGE as u64;
        Some(block)
    }

    /// Of an order's newest blocks, the one whose committed pages fit
    /// `needed` best: the shortest that covers it, else the longest. The
    /// newest of equals.
    fn pop_fitting(&mut self, order: usize, needed: u32) -> Option<WarmBlock> {
        let blocks = &mut self.by_order[order];
        let (i, _) = blocks.iter().enumerate().rev().take(FIT_SCAN).min_by_key(|(_, b)| {
            let short = needed.saturating_sub(b.committed);
            (short, b.committed)
        })?;
        let block = blocks.remove(i)?;
        self.bytes -= u64::from(block.committed) * PAGE as u64;
        Some(block)
    }

    fn evict_oldest(&mut self, pending: &mut Vec<PendingDecommit>) -> bool {
        // Only the 21 queue heads can be oldest, independent of pool size.
        let Some((_, order)) = self.by_order.iter().enumerate()
            .filter_map(|(order, q)| Some((q.front()?.age, order))).min()
        else {
            return false;
        };
        let block = self.by_order[order].pop_front().unwrap();
        self.bytes -= u64::from(block.committed) * PAGE as u64;
        pending.push(PendingDecommit { page: block.page, order: Some(order), committed: block.committed });
        add(WARM_EVICTED, 1);
        true
    }

    fn evict_over(&mut self, cap: u64, pending: &mut Vec<PendingDecommit>) {
        while self.bytes > cap {
            if !self.evict_oldest(pending) {
                break;
            }
        }
    }
}

/// Decommits pending blocks outside both `STATE` and `Locked`, then briefly locks `STATE` to
/// return buddy-owned blocks if the same arena generation is still open. Keeping `_guard` alive
/// until all `VirtualFree` calls finish blocks `clear_arena`/`open` from reusing the range.
fn finish_decommits(batch: Option<PendingBatch>) {
    let Some(mut batch) = batch else {
        return;
    };
    // Record the remaining committed prefix in place. Only a successful
    // whole-block decommit can transfer ownership back to the buddy.
    decommit_items(batch.base, &mut batch.items);
    let mut g = state();
    let Some(st) = g.as_mut().filter(|s| s.arena_gen == batch.arena_gen && s.base == batch.base) else {
        drop(g);
        for item in batch.items {
            if item.committed != 0 {
                retire_pages(batch.base, item.page, item.committed);
            }
        }
        return;
    };
    for item in batch.items {
        if let Some(order) = item.order {
            if item.committed == 0 {
                st.buddy.give(item.page, order);
                continue;
            }
        } else if let Some((page, order, prefix)) = st.trimming.remove(&item.page).flatten() {
            // The prefix was freed during an off-lock retry. Reunite it
            // with any tail still committed before making it reusable.
            st.give(page, order, prefix + item.committed);
            // The freeing thread already enforced its cap without this
            // block. Use the current cap and leave eviction I/O off-lock.
            st.enforce_cap(st.warm_cap);
            continue;
        }
        if item.committed != 0 {
            st.pending_decommits.push(item);
        }
    }
}

/// `LARP_PAGER_BG_DECOMMIT` (default on; `0`/`off` decommits on the
/// calling thread, as before): [`finish_decommits`] of a map's hand-out or
/// release runs on a thread of its own ([`decommit_off_thread`]), so a
/// title or streaming thread never waits in `VirtualFree` (the process's
/// address-space lock and the TLB shootdowns across every core it costs)
/// for pages it has given back.
fn bg_decommit_on() -> bool {
    #[cfg(test)]
    {
        tests::TEST_BG_DECOMMIT.load(Relaxed)
    }
    #[cfg(not(test))]
    {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| {
            let on = std::env::var("LARP_PAGER_BG_DECOMMIT")
                .ok()
                .is_none_or(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"));
            tracing::info!(on, "streamed memory: arena pages are decommitted on a thread of their own (LARP_PAGER_BG_DECOMMIT)");
            on
        })
    }
}

/// Batches and bytes the background decommitter may hold, queued and in
/// hand ([`bg_admits`]): past either the calling thread decommits its own,
/// so what is given back never waits long to leave the commit charge.
const BG_MOST_BATCHES: usize = 64;
const BG_MOST_BYTES: u64 = 256 << 20;

/// Whether a batch of `bytes` joins `batches` batches of `held` bytes.
fn bg_admits(batches: usize, held: u64, bytes: u64) -> bool {
    batches < BG_MOST_BATCHES && held.saturating_add(bytes) <= BG_MOST_BYTES
}

/// The committed bytes a batch decommits.
fn batch_bytes(batch: &PendingBatch) -> u64 {
    batch.items.iter().map(|item| u64::from(item.committed) * PAGE as u64).sum()
}

struct BgQueue {
    batches: VecDeque<PendingBatch>,
    /// Batches being decommitted now (0 or 1).
    busy: usize,
    /// Bytes queued and in hand.
    bytes: u64,
}

static BG: Mutex<BgQueue> = Mutex::new(BgQueue { batches: VecDeque::new(), busy: 0, bytes: 0 });
/// Work for the decommitter; the decommitter is idle.
static BG_WORK: Condvar = Condvar::new();
static BG_IDLE: Condvar = Condvar::new();
/// Items queued or in hand: blocks and tails not given back yet, which a
/// map that finds no room waits for ([`State::take_pages`], [`flush_bg_decommits`]).
static BG_ITEMS: AtomicUsize = AtomicUsize::new(0);
/// Batches decommitted by the background thread, and by their callers
/// for want of room in its queue or under memory pressure.
static BG_DONE: AtomicU64 = AtomicU64::new(0);
static BG_INLINE: AtomicU64 = AtomicU64::new(0);

fn bg() -> std::sync::MutexGuard<'static, BgQueue> {
    BG.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts the decommitter once; whether it runs.
fn bg_worker() -> bool {
    static STARTED: OnceLock<bool> = OnceLock::new();
    *STARTED.get_or_init(|| {
        let spawned = std::thread::Builder::new().name("larp-pager-decommit".into()).spawn(|| loop {
            let (batch, items, bytes) = {
                let mut q = bg();
                loop {
                    if let Some(batch) = q.batches.pop_front() {
                        q.busy += 1;
                        let items = batch.items.len();
                        let bytes = batch_bytes(&batch);
                        break (batch, items, bytes);
                    }
                    q = BG_WORK.wait(q).unwrap_or_else(|e| e.into_inner());
                }
            };
            finish_decommits(Some(batch));
            BG_DONE.fetch_add(1, Relaxed);
            let mut q = bg();
            q.busy -= 1;
            q.bytes = q.bytes.saturating_sub(bytes);
            BG_ITEMS.fetch_sub(items, Ordering::AcqRel);
            if q.batches.is_empty() && q.busy == 0 {
                BG_IDLE.notify_all();
            }
        });
        if let Err(error) = &spawned {
            tracing::warn!(%error, "streamed memory: no background decommitter; pages are decommitted where given back");
        }
        spawned.is_ok()
    })
}

/// Hands `batch` to the background decommitter, unless it is off, under
/// memory pressure (`urgent`: [`decommit_urgent`]) or its queue is full:
/// then decommits it here. Called with neither pager lock held.
fn decommit_off_thread(batch: Option<PendingBatch>, urgent: bool) {
    let Some(batch) = batch else { return };
    if urgent || !bg_decommit_on() || !bg_worker() {
        BG_INLINE.fetch_add(1, Relaxed);
        finish_decommits(Some(batch));
        return;
    }
    let bytes = batch_bytes(&batch);
    let mut q = bg();
    if !bg_admits(q.batches.len() + q.busy, q.bytes, bytes) {
        drop(q);
        BG_INLINE.fetch_add(1, Relaxed);
        finish_decommits(Some(batch));
        return;
    }
    BG_ITEMS.fetch_add(batch.items.len(), Ordering::AcqRel);
    q.bytes += bytes;
    q.batches.push_back(batch);
    drop(q);
    BG_WORK.notify_one();
}

/// Waits until the background decommitter has given back all it holds.
/// Called with neither pager lock held (it takes `STATE`).
fn flush_bg_decommits() {
    if BG_ITEMS.load(Ordering::Acquire) == 0 {
        return;
    }
    let mut q = bg();
    while !q.batches.is_empty() || q.busy != 0 {
        q = BG_IDLE.wait(q).unwrap_or_else(|e| e.into_inner());
    }
}

/// Decommits run where pages are given back while commit headroom is low
/// (the warm pool cut below its normal cap) or the PC is short of RAM.
fn decommit_urgent() -> bool {
    #[cfg(test)]
    {
        let headroom = TEST_HEADROOM.load(Relaxed);
        if headroom != u64::MAX {
            return warm_cap_for_headroom(Some(headroom)) < WARM_CAP_NORMAL;
        }
    }
    crate::heaps::low_ram() || LAST_WARM_CAP.load(Relaxed) < WARM_CAP_NORMAL
}

/// Where the title keeps what the allocator works with: offsets resolved to
/// addresses in its image.
#[derive(Clone, Copy, Debug)]
pub struct Title {
    /// `g_xmem_pager_lock` and the title's functions that take and give
    /// it (`fn(&lock)`).
    pub lock: usize,
    pub lock_fn: usize,
    pub unlock_fn: usize,
    /// `g_mem_stream_pool_used`, `g_mem_stream_pool_budget` (eight bytes
    /// each), `g_mem_stream_starved` (a byte) and the peak of the used
    /// count (eight bytes).
    pub used: usize,
    pub budget: usize,
    pub starved: usize,
    pub peak: usize,
    /// `g_mem_stream_category_budgets`: [`CATEGORIES`] budgets of eight
    /// bytes each.
    pub categories: usize,
}

/// The title's streaming categories, each with a budget of its own.
const CATEGORIES: usize = 10;

/// Where the title keeps the allocator's lock and counters ([`install`]).
static TITLE: OnceLock<Title> = OnceLock::new();
/// The category-scaling target in bytes. Zero uses the automatic target.
static ASKED: AtomicU64 = AtomicU64::new(0);
/// Whether a storage read the layer serves, not finished, writes `[at, at +
/// len)` (`larp_hle` dstorage `destination_in_flight`).
static IN_FLIGHT: OnceLock<fn(usize, usize) -> bool> = OnceLock::new();
/// Writers hold ARENA_LIFECYCLE. Keep the odd interval to two stores so
/// readers never spin on a lock, storage request or host memory operation.
struct ArenaPublication {
    sequence: AtomicU64,
    base: AtomicUsize,
    reserved: AtomicUsize,
}

impl ArenaPublication {
    const fn new() -> Self {
        Self { sequence: AtomicU64::new(0), base: AtomicUsize::new(0), reserved: AtomicUsize::new(0) }
    }

    fn publish(&self, base: usize, reserved: usize) {
        self.sequence.fetch_add(1, Ordering::SeqCst);
        self.base.store(base, Ordering::SeqCst);
        self.reserved.store(reserved, Ordering::SeqCst);
        self.sequence.fetch_add(1, Ordering::SeqCst);
    }

    fn window(&self) -> (usize, usize) {
        loop {
            let before = self.sequence.load(Ordering::SeqCst);
            if before & 1 == 0 {
                let base = self.base.load(Ordering::SeqCst);
                let reserved = self.reserved.load(Ordering::SeqCst);
                if before == self.sequence.load(Ordering::SeqCst) {
                    return (base, reserved);
                }
            }
            std::hint::spin_loop();
        }
    }

    fn arena(&self) -> (usize, usize) {
        let (base, reserved) = self.window();
        (base, reserved / PAGE * PAGE)
    }
}

static ARENA: ArenaPublication = ArenaPublication::new();

/// Whether any of `[at, at + len)` lies in the address range of streamed memory: the
/// reservation published as the pager's windows, `[base, base + its size)` as the title tests
/// an address against them (false before [`open`]). No buffer of `crate::rt` that holds
/// ray-tracing structures has a card range that meets it, so a structure's card address is
/// never a prebuilt structure's title address, nor an address the title would rebase as one
/// of its windows'.
pub(crate) fn meets_window(at: u64, len: u64) -> bool {
    let (base, size) = ARENA.window();
    let (base, size) = (base as u64, size as u64);
    size != 0 && at < base + size && base < at.saturating_add(len.max(1))
}

/// Whether `[at, at + len)` lies in the arena (none before [`open`]).
pub(crate) fn in_arena(at: usize, len: usize) -> bool {
    let (base, size) = ARENA.arena();
    size != 0 && at >= base && at.checked_add(len).is_some_and(|end| end <= base + size)
}

/// The front end replaced the pager's entry points; `title` is where the
/// title keeps its lock and counters, `in_flight` whether a storage read
/// still writes a range, and `budget` the launch's category-scaling target.
/// Call before the title runs.
pub fn install(title: Title, in_flight: fn(usize, usize) -> bool, budget: Option<u64>) {
    let _ = TITLE.set(title);
    let _ = IN_FLIGHT.set(in_flight);
    ASKED.store(budget.unwrap_or(0), Relaxed);
}

/// The target for scaling streaming categories. Use the explicit target when
/// present. For an adapter under 10 GiB, otherwise use a third of the lesser
/// of its dedicated memory and the current process budget, rounded to 64 KiB.
///
/// A card under [`TINY_CARD`] gets half of that lesser amount instead of a third, as on VODKA
/// 0.9.2 (GPL-3.0-or-later): on a GTX 1660 Super (6 GB, a budget of 5139 MB) a third is
/// 1713 MB, and objects and textures of the city came late or not at all.
///
/// An 8-10 GB adapter (at least [`TINY_CARD`], under 10 GiB) gets more than a
/// third: 3/5 of that lesser amount, at most [`EIGHT_GB_AUTO_CEIL`], at least
/// [`AUTO_FLOOR`] (or half the process budget when that is less), and never
/// more than two thirds of the process budget. A third starved 8 GB cards of
/// streaming headroom in dense districts. Adapted from larp-more-better
/// v0.6.3 (`pager.rs`, `auto_stream_budget`/`cap_eight_gb_budget`),
/// GPL-3.0-or-later.
///
/// `nvidia_wine` (a discrete NVIDIA card under Wine/Proton): the same third
/// on a card of any size, but at most [`NVIDIA_WINE_MOST`]. There the title's
/// own budgets stream so much that the NVIDIA kernel driver fails a GPU
/// mapping (`intermapRegisterDmaMapping: Failed to insert new mapping node`,
/// then the run dies, sometimes with the PC): on an RTX 3080 12 GB, driver
/// 620.73, a budget of 5000 MB had three of five runs end so, 3000 MB none.
fn auto_category_target(asked: u64, process_budget: u64, physical: u64, nvidia_wine: bool) -> u64 {
    if asked != 0 {
        return asked;
    }
    if physical == 0 {
        return 0;
    }
    let avail = process_budget.min(physical);
    let third = (avail / 3) & !0xFFFF;
    if nvidia_wine {
        return third.min(NVIDIA_WINE_MOST);
    }
    if physical >= (10 << 30) {
        return 0;
    }
    if physical < TINY_CARD || process_budget == 0 {
        return (avail / 2) & !0xFFFF;
    }
    let floor = AUTO_FLOOR.min(process_budget / 2);
    let target = (avail * 3 / 5).min(EIGHT_GB_AUTO_CEIL).max(floor);
    let cap = process_budget - process_budget.div_ceil(3);
    target.min(cap) & !0xFFFF
}

/// [`auto_category_target`]'s most on a discrete NVIDIA card under Wine.
const NVIDIA_WINE_MOST: u64 = 3000 << 20;

/// Below this much dedicated memory a card gets the plain half.
const TINY_CARD: u64 = 7 << 30;

/// [`auto_category_target`]'s least on an 8-10 GB card (capped at half the
/// process budget).
const AUTO_FLOOR: u64 = 2880 << 20;

/// [`auto_category_target`]'s most on an 8-10 GB card.
const EIGHT_GB_AUTO_CEIL: u64 = 4000 << 20;

/// The target the launch asked for (`larp run --stream-budget`) lowers
/// the category budgets in its ratio to the console pool. Where the
/// launch asked for none and the adapter's dedicated
/// memory is under 10 GiB, a part of the smaller of that and the
/// process's card budget is used instead ([`auto_category_target`]).
///
/// The title's budgets are constants its graphics init sets by the console
/// it sees (`xmem_set_stream_budgets`). When a category is over budget,
/// the title lowers the level caps of the lowest-priority owners in it.
///
/// Keep the native total pool: it also admits loads that category fitting
/// cannot discard, including the resources needed to finish opening a map
/// or phone. Lowering that pool to the card's streaming target can leave
/// those loads retrying forever even after category caps have been lowered.
/// The total pool is host memory, not a hard limit on host VRAM; the card's
/// allocations still obey the separate card-memory budget.
///
/// Called from [`open`]: the title's init calls the pager's init right
/// after it has set the budgets and has read the pool's for nothing but
/// that call's arguments, and no hand-out comes before it. A budget is a
/// multiple of 64 KiB. A target at or above the native pool changes nothing.
fn lower_categories() {
    let asked = ASKED.load(Relaxed) & !0xFFFF;
    let source = if asked != 0 { "--stream-budget" } else { "auto for this card's memory" };
    let physical = crate::host::host().map_or(0, |h| h.adapter_memory());
    let process = crate::cardmem::figures().map_or(0, |f| f.budget);
    // Apply PR #746 only to a discrete NVIDIA adapter under Wine.
    let nvidia_wine = physical != 0 && crate::host::on_wine() && larp_shader::emit::host_nvidia();
    let asked = auto_category_target(asked, process, physical, nvidia_wine);
    if asked == 0 {
        return;
    }
    let t = title();
    // SAFETY: init is paused and the title's native pool counter is live.
    let own = unsafe { (t.budget as *const u64).read_volatile() };
    if own == 0 || asked >= own {
        tracing::warn!(
            asked_mb = asked >> 20,
            title_mb = own >> 20,
            "streamed memory: the category target ({}) is not below the native pool; category budgets stay unchanged",
            source
        );
        return;
    }
    // SAFETY: init is paused in the pager's open, before any hand-out;
    // the resolved counters and ten categories are live title memory.
    let Some(categories) = (unsafe { scale_categories(t, asked) }) else { return };
    let mb = |i: usize| categories.iter().map(|c| format!("{:.1}", c[i] as f64 / 1048576.0)).collect::<Vec<_>>().join(", ");
    tracing::info!(
        "streamed memory: the native total pool stays {} MB; category target {} MB ({}), category budgets from {} MB to {} MB",
        own >> 20,
        asked >> 20,
        source,
        mb(0),
        mb(1)
    );
}

/// Category protection of larp-more-better v0.6.3, by way of VODKA 0.9.2 (GPL-3.0-or-later):
/// categories this small keep all they have, and larger ones at least this much.
const CATEGORY_FLOOR: u64 = 16 << 20;

/// Lowers category targets without restricting the admission of required loads.
/// Returns each category's old and new budget, or None for no reduction.
///
/// # Safety
/// The title's counters and category array are live and init is paused
/// before any streaming worker can use them.
unsafe fn scale_categories(t: &Title, asked: u64) -> Option<[[u64; 2]; CATEGORIES]> {
    // SAFETY: the caller provides the native total pool counter.
    let own = unsafe { (t.budget as *const u64).read_volatile() };
    if asked == 0 || own == 0 || asked >= own {
        return None;
    }
    let mut categories = [[0u64; 2]; CATEGORIES];
    let mut protected = 0;
    for (i, c) in categories.iter_mut().enumerate() {
        // SAFETY: the title's ten budgets, eight bytes each, in its mapped image.
        let native = unsafe { ((t.categories + i * 8) as *const u64).read_volatile() };
        *c = [native, native];
        if native <= CATEGORY_FLOOR {
            protected += native;
        }
    }
    // The categories are only a part of the pool. The small ones are taken off both sides of the
    // ratio, so that the rest still leaves room for other loads.
    let remaining = u128::from(asked.saturating_sub(protected));
    let base = u128::from(own.saturating_sub(protected).max(1));
    for (i, [native, scaled]) in categories.iter_mut().enumerate() {
        if *native <= CATEGORY_FLOOR {
            continue;
        }
        let share = (u128::from(*native) * remaining / base) as u64;
        *scaled = (share & !0xFFFF).max(CATEGORY_FLOOR);
        // SAFETY: as above; the title's init thread is in the pager's init, and nothing reads
        // them before a hand-out.
        unsafe { ((t.categories + i * 8) as *mut u64).write_volatile(*scaled) };
    }
    Some(categories)
}

// ---------------------------------------------------------------------------
// The 12 GiB stream-pool unlock (`LARP_STREAM_POOL_12G`, after
// larp-more-better v0.6.3, GPL-3.0-or-later).
//
// The title sizes its pool for Series X (6.09 GiB) and on a card with room
// for more re-streams the same mips on every return drive of a long night
// session. On an adapter with at least [`STREAM_POOL_MIN_VRAM`] of dedicated
// memory the pool's budget rises to `min(12 GiB, 60% of the card, 75% of
// the arena)` and its categories by the same ratio.
//
// The title's mip job (`0x20CF700(free_bytes)`) stores
// `(free_bytes >> 16) as i32` free 64 KiB pages into a signed 16-bit field
// downstream; past 0x7FFF pages (2 GiB free) that wraps negative and the
// job stops streaming. So the unlock is interlocked: it only applies when
// the front end has installed the detour that clamps that argument
// ([`set_mip_clamp_installed`], [`clamp_mip_job_free_bytes`]). Without it
// the title's budget stays exactly as the title set it.

/// Largest free page count `0x20CF700` may store (`i16::MAX`).
pub const MIP_JOB_FREE_PAGES_MAX: i32 = 0x7FFF;
/// Default unlocked pool budget.
const STREAM_POOL_12G_DEFAULT: u64 = 12 << 30;
/// An explicit `--stream-budget` above the title's pool may ask up to this.
const STREAM_POOL_UNLOCK_MAX: u64 = 16 << 30;
/// Least dedicated memory for the unlock (nominal 16 GB cards report ~15.6 GiB).
const STREAM_POOL_MIN_VRAM: u64 = 14 << 30;
/// Mid-tier stream-pool ceiling when `LARP_STREAM_POOL_16G_CAP` is enabled.
const STREAM_POOL_16G_CAP: u64 = 8 << 30;
/// Large-card VRAM threshold (19.5 GiB, matching LMB `heaps::LARGE_CARD_VRAM`).
const LARGE_CARD_VRAM: u64 = 19_968 << 20;

static MIP_CLAMP_INSTALLED: AtomicBool = AtomicBool::new(false);
static STREAM_POOL_UNLOCK_APPLIED: AtomicBool = AtomicBool::new(false);

fn parse_stream_pool_12g(raw: Option<&str>) -> bool {
    raw.map(str::trim).is_none_or(|v| !matches!(v.to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// `LARP_STREAM_POOL_12G` (default on; `0`/`off` turns it off): whether the
/// pool may rise past the title's on a card with room. Read once.
pub fn stream_pool_12g_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| parse_stream_pool_12g(std::env::var("LARP_STREAM_POOL_12G").ok().as_deref()))
}

/// The front end says whether its `0x20CF700` free-page clamp detour is
/// installed (and its entry bytes matched). Call before the title runs; the
/// unlock reads it once, in the pager's init.
pub fn set_mip_clamp_installed(installed: bool) {
    MIP_CLAMP_INSTALLED.store(installed, Ordering::Release);
}

/// Whether the `0x20CF700` clamp detour is installed.
pub fn mip_clamp_installed() -> bool {
    MIP_CLAMP_INSTALLED.load(Ordering::Acquire)
}

/// Whether the pool's budget was actually raised past the title's: the
/// detour clamps only then, and passes the title's argument through as given
/// otherwise.
#[inline]
pub fn stream_pool_unlock_applied() -> bool {
    STREAM_POOL_UNLOCK_APPLIED.load(Ordering::Acquire)
}

/// `free_bytes` for `0x20CF700` such that its `free_bytes >> 16` is at most
/// [`MIP_JOB_FREE_PAGES_MAX`]; zero and negative values pass through.
#[inline]
pub fn clamp_mip_job_free_bytes(free_bytes: i64) -> u64 {
    if free_bytes <= 0 {
        free_bytes as u64
    } else {
        ((free_bytes as u64 >> 16).min(MIP_JOB_FREE_PAGES_MAX as u64)) << 16
    }
}

fn stream_pool_16g_cap_enabled() -> bool {
    static CAP: OnceLock<bool> = OnceLock::new();
    crate::perf_flags::env_bool_default_on(&CAP, "LARP_STREAM_POOL_16G_CAP", "cap the mid-tier stream pool at 8 GiB")
}

/// The unlocked pool budget for the title's `own`, an explicit `asked`
/// (0: none), the arena's `reserved` bytes and the card's `physical`
/// dedicated memory; `None` when nothing rises. `clamp` is whether the
/// `0x20CF700` detour is installed: without it nothing ever rises.
fn resolve_unlocked_stream_budget(
    asked: u64, own: u64, reserved: u64, physical: u64, clamp: bool, cap_16g: bool,
) -> Option<u64> {
    if !clamp || own == 0 || physical < STREAM_POOL_MIN_VRAM {
        return None;
    }
    let mut target = if asked > own {
        asked.min(STREAM_POOL_UNLOCK_MAX).min(physical * 3 / 4)
    } else if asked != 0 {
        return None;
    } else {
        STREAM_POOL_12G_DEFAULT.min(physical * 3 / 5)
    };
    if cap_16g && physical < LARGE_CARD_VRAM {
        target = target.min(STREAM_POOL_16G_CAP);
    }
    if reserved > 0 {
        target = target.min(reserved * 3 / 4);
    }
    target &= !0xFFFF;
    (target > own).then_some(target)
}

/// The title's pool budget before an unlock (the elastic budget's floor under
/// card pressure); 0 when none applied.
static UNLOCK_FROM: AtomicU64 = AtomicU64::new(0);

/// Raises the pool's budget and its categories by [`resolve_unlocked_stream_budget`]
/// (in the pager's init, before any hand-out). True if it did.
fn unlock_stream_pool(reserved: u64) -> bool {
    if !stream_pool_12g_enabled() {
        return false;
    }
    let asked = ASKED.load(Relaxed) & !0xFFFF;
    let physical = crate::host::host().map_or(0, |h| h.adapter_memory());
    if physical < STREAM_POOL_MIN_VRAM {
        return false;
    }
    // The kernel driver fails GPU mappings past ~3 GB of streaming there (`auto_category_target`).
    if crate::host::on_wine() && larp_shader::emit::host_nvidia() {
        return false;
    }
    let t = title();
    // SAFETY: init is paused in the pager's open; the title's pool budget is live.
    let own = unsafe { (t.budget as *const u64).read_volatile() };
    let clamp = mip_clamp_installed();
    if !clamp && (asked == 0 || asked > own) {
        tracing::info!(
            title_mb = own >> 20,
            "streamed memory: LARP_STREAM_POOL_12G keeps the title's pool budget: the 0x20CF700 0x7FFF free-page \
             clamp is not installed"
        );
        return false;
    }
    let Some(target) = resolve_unlocked_stream_budget(asked, own, reserved, physical, clamp, stream_pool_16g_cap_enabled()) else {
        return false;
    };
    let mut categories = [[0u64; 2]; CATEGORIES];
    if t.categories != 0 {
        for (i, c) in categories.iter_mut().enumerate() {
            let at = (t.categories + i * 8) as *mut u64;
            // SAFETY: the title's ten category budgets in its mapped image, during the pager's init.
            unsafe {
                c[0] = at.read_volatile();
                c[1] = ((u128::from(c[0]) * u128::from(target) / u128::from(own)) as u64) & !0xFFFF;
                at.write_volatile(c[1]);
            }
        }
    }
    // SAFETY: the title's pool budget in its mapped image, during the pager's init.
    unsafe { (t.budget as *mut u64).write_volatile(target) };
    UNLOCK_FROM.store(own, Relaxed);
    STREAM_POOL_UNLOCK_APPLIED.store(true, Ordering::Release);
    let mb = |i: usize| categories.iter().map(|c| format!("{:.1}", c[i] as f64 / 1048576.0)).collect::<Vec<_>>().join(", ");
    tracing::info!(
        "streamed memory: pool budget unlocked from {} MB to {} MB (LARP_STREAM_POOL_12G, card {} MB, arena {} MB, \
         0x20CF700 0x7FFF clamp active), category budgets from [{}] MB to [{}] MB",
        own >> 20,
        target >> 20,
        physical >> 20,
        reserved >> 20,
        mb(0),
        mb(1)
    );
    true
}

/// Whole 64 KiB pages for a non-empty arena reservation that fits `u32` page indices.
fn arena_pages(len: usize) -> Option<u32> {
    let pages = u32::try_from(len / PAGE).ok()?;
    (pages > 0).then_some(pages)
}

fn close_current_arena_locked(_lifecycle: &std::sync::MutexGuard<'_, ()>) {
    let prev = {
        let mut g = state();
        ARENA.publish(0, 0);
        g.take()
    };
    // A batch still off-lock owns its pages until it ends: the old state may
    // hold the prefix of a block whose tail is being given back there. With
    // the state detached no other batch can start.
    wait_pending_decommits();
    drop(prev);
}

fn clear_arena() {
    let lifecycle = ARENA_LIFECYCLE.lock().unwrap_or_else(|e| e.into_inner());
    close_current_arena_locked(&lifecycle);
}

/// The arena `[base, base + len)` was reserved (in place of
/// `xmem_pager_init`): hand-outs come from it from now on.
pub fn open(base: usize, len: usize) {
    let Some(pages) = base.checked_add(len).and_then(|_| arena_pages(len)) else {
        tracing::error!(
            base = format_args!("{base:#x}"),
            len = format_args!("{len:#x}"),
            "streamed memory: the pager arena is empty, exceeds the address space, or exceeds the page limit; it stays closed"
        );
        clear_arena();
        return;
    };
    let lifecycle = ARENA_LIFECYCLE.lock().unwrap_or_else(|e| e.into_inner());
    close_current_arena_locked(&lifecycle);
    {
        let mut g = state();
        *g = Some(State::new(base, pages));
        ARENA.publish(base, len);
    }
    drop(lifecycle);
    if !unlock_stream_pool(pages as u64 * PAGE as u64) {
        lower_categories();
    }
    elastic_arm(pages as u64 * PAGE as u64);
    tracing::debug!(
        base = format_args!("{base:#x}"),
        len = format_args!("{:#x}", pages as usize * PAGE),
        "streamed memory: the layer's allocator serves the pager's hand-outs from this arena (both of the pager's \
         windows)"
    );
    // A structure buffer made before the range was known may meet it (counted).
    crate::rt::window_opened(base as u64, len as u64);
}

/// The arena of `len` bytes could not be reserved: the pager's windows
/// stay unset (said).
pub fn not_reserved(len: usize) {
    clear_arena();
    tracing::error!(
        len = format_args!("{len:#x}"),
        "streamed memory: the arena could not be reserved; the pager's windows stay unset"
    );
}

fn title() -> &'static Title {
    TITLE.get().expect("the allocator is installed before the title runs")
}

/// The title's lock, held while this lives.
struct Locked<'a>(&'a Title);

impl Locked<'static> {
    fn take() -> Self {
        let t = title();
        // SAFETY: the title's lock function on its lock, as its pager calls it.
        let lock: extern "system" fn(usize) = unsafe { std::mem::transmute(t.lock_fn) };
        lock(t.lock);
        Locked(t)
    }
}

impl Drop for Locked<'_> {
    fn drop(&mut self) {
        // SAFETY: as above.
        let unlock: extern "system" fn(usize) = unsafe { std::mem::transmute(self.0.unlock_fn) };
        unlock(self.0.lock);
    }
}

impl Locked<'_> {
    fn used(&self) -> u64 {
        // SAFETY: the title's counter, eight bytes in its image; written
        // under the lock this holds.
        unsafe { (self.0.used as *const u64).read_volatile() }
    }
    fn set_used(&self, v: u64) {
        // SAFETY: as above.
        unsafe { (self.0.used as *mut u64).write_volatile(v) }
    }
    // Adapted from borxR's #1689. A bad counter must never turn a
    // release into a near-u64::MAX charge.
    fn release_used(&self, bytes: u64) {
        let used = self.used();
        if bytes > used {
            breach(format_args!("release of {bytes} bytes exceeds the {used} bytes charged"));
        }
        self.set_used(used.saturating_sub(bytes));
    }
    fn budget(&self) -> u64 {
        // SAFETY: as above.
        unsafe { (self.0.budget as *const u64).read_volatile() }
    }
    /// Checks additional committed bytes, not space reused in a small page.
    fn allows(&self, bytes: u64) -> bool {
        if self.used().checked_add(bytes).is_some_and(|used| used <= self.budget()) {
            return true;
        }
        self.starve();
        add(REFUSED_BUDGET, 1);
        refused_for_budget();
        false
    }
    fn starve(&self) {
        // SAFETY: the title's flag, a byte in its image.
        unsafe { (self.0.starved as *mut u8).write_volatile(1) }
    }
    fn peak(&self) {
        let used = self.used();
        // SAFETY: the title's peak, eight bytes in its image.
        unsafe {
            let peak = self.0.peak as *mut u64;
            if peak.read_volatile() < used {
                peak.write_volatile(used);
            }
        }
    }
}

/// What a block was handed out for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// A resource map's virtual chunk: the CPU's.
    Cpu,
    /// A physical chunk: the GPU's.
    Gpu,
}

#[derive(Clone, Copy, Debug)]
struct Block {
    order: u8,
    kind: Kind,
    /// Its first pages that are committed and charged: its chunk's.
    committed: u32,
    /// Committed pages after those, kept from a longer chunk before it
    /// ([`keep_commit`]). Not charged to the title.
    tail: u32,
}

// Adapted from VODKA v0.8.0 / larp-more-better v0.7.0, GPL-3.0-or-later
/// A small page: whether it holds GPU chunks, and which of its 16 slots are
/// handed out.
#[derive(Clone, Copy, Debug)]
struct Small {
    gpu: bool,
    used: u16,
    /// Storage can still write these released slots. Only `used` is live.
    resting: u16,
}

impl Small {
    fn occupied(self) -> u16 {
        self.used | self.resting
    }
}

/// The longest run of free slots in a small page's bitmap: its start and
/// length.
fn longest_free(used: u16) -> (u32, u32) {
    let (mut best, mut at, mut run) = ((0, 0), 0, 0);
    for slot in 0..16 {
        if used >> slot & 1 == 0 {
            if run == 0 {
                at = slot;
            }
            run += 1;
            if run > best.1 {
                best = (at, run);
            }
        } else {
            run = 0;
        }
    }
    best
}

/// The first run of `n` free slots in a small page's bitmap.
fn first_fit(used: u16, n: u32) -> Option<u32> {
    let mask = ((1u32 << n) - 1) as u16;
    (0..=16 - n).find(|&slot| used & (mask << slot) == 0)
}

/// The buddy allocator over the arena's pages: free blocks by order, each
/// at a page aligned to its size.
struct Buddy {
    free: Vec<BTreeSet<u32>>,
}

impl Buddy {
    fn new(pages: u32, reserved: impl Iterator<Item = u32>) -> Buddy {
        let mut free = vec![BTreeSet::new(); MAX_ORDER + 1];
        let mut at = 0u32;
        // Cover each free interval between the sorted, already committed pages.
        for end in reserved.chain(std::iter::once(pages)) {
            while at < end {
                let order = at.trailing_zeros().min((end - at).ilog2()).min(MAX_ORDER as u32);
                free[order as usize].insert(at);
                at += 1 << order;
            }
            at = end.saturating_add(1);
        }
        Buddy { free }
    }

    /// A block of 2^`order` pages: the lowest free one that fits.
    fn take(&mut self, order: usize) -> Option<u32> {
        let (mut k, at) =
            (order..=MAX_ORDER).filter_map(|k| Some((k, *self.free[k].first()?))).min_by_key(|&(_, at)| at)?;
        self.free[k].remove(&at);
        while k > order {
            k -= 1;
            self.free[k].insert(at + (1 << k));
        }
        Some(at)
    }

    fn give(&mut self, mut at: u32, mut order: usize) {
        while order < MAX_ORDER {
            let buddy = at ^ (1 << order);
            if !self.free[order].remove(&buddy) {
                break;
            }
            at = at.min(buddy);
            order += 1;
        }
        self.free[order].insert(at);
    }
}

/// The order of the block for `bytes`: the power of two of pages that holds
/// them.
fn order_for(bytes: u64) -> usize {
    let pages = bytes.div_ceil(PAGE as u64).max(1);
    pages.next_power_of_two().trailing_zeros() as usize
}

struct State {
    base: usize,
    pages: u32,
    buddy: Buddy,
    /// Live blocks by first page.
    blocks: BTreeMap<u32, Block>,
    /// Small pages by page, and per class (CPU 0, GPU 1) and longest free
    /// run (1 to 16) the pages that have it.
    small: BTreeMap<u32, Small>,
    runs: [[BTreeSet<u32>; 17]; 2],
    /// Shared pages with at least one resting slot, once per page.
    resting_small: Vec<u32>,
    /// Blocks given back while a storage read still wrote them (first
    /// page, order and committed pages): free again once it does not
    /// ([`State::settle_for_take`]).
    resting: Vec<(u32, usize, u32)>,
    /// Pages inherited from earlier reservations. Drain through decommit
    /// before reuse, since a fresh reservation can have the same address.
    inherited: Vec<u32>,
    /// What is handed out, by the allocator's own count: blocks of chunks
    /// (their chunks' bytes rounded to 64 KiB), small pages (64 KiB each).
    counted: u64,
    arena_gen: u64,
    warm: WarmPool,
    /// Bytes of live blocks' kept tails, within the pool's cap.
    tail_bytes: u64,
    /// Sampled outside both locks at the start of each map operation.
    warm_cap: u64,
    pending_decommits: Vec<PendingDecommit>,
    /// Tail start -> prefix returned while its trim was outside STATE.
    trimming: BTreeMap<u32, Option<(u32, usize, u32)>>,
}

#[derive(Default)]
struct Attempt {
    allow_reclaim: bool,
    used_warm: bool,
    checked_slots: [bool; 2],
}

#[derive(Debug)]
enum TakeError {
    Budget,
    NoRoom,
    /// Warm blocks are in the way of a block of this order.
    ReclaimAndRetry(usize),
}

/// Settles resting blocks in place, keeping the vector's allocation for later waits.
fn settle_resting(
    resting: &mut Vec<(u32, usize, u32)>,
    mut written: impl FnMut(u32, usize) -> bool,
    mut release: impl FnMut(u32, usize, u32),
) {
    let mut i = 0;
    while i < resting.len() {
        let (page, order, committed) = resting[i];
        if written(page, order) {
            i += 1;
        } else {
            resting.swap_remove(i);
            release(page, order, committed);
        }
    }
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Skip a busy pager on the host's low-RAM sweep and stage at most 16 calls.
pub(crate) fn reclaim_kept() {
    let pending = {
        let Ok(mut guard) = STATE.try_lock() else { return };
        let Some(st) = guard.as_mut() else { return };
        st.settle_inherited(16);
        for _ in st.pending_decommits.len()..16 {
            if !st.warm.evict_oldest(&mut st.pending_decommits) {
                break;
            }
        }
        st.trim_tails(0, 16usize.saturating_sub(st.pending_decommits.len()));
        st.take_pending_up_to(16)
    };
    finish_decommits(pending);
}

impl Drop for State {
    fn drop(&mut self) {
        // The lifecycle lock excludes a reopen. The old state has already
        // been detached from STATE and needs no buddy returns.
        debug_assert_eq!(ACTIVE_DECOMMITS.load(Ordering::Acquire), 0, "a batch still owns pages of this arena");
        self.resting.extend(self.trimming.values().flatten().copied());
        self.resting.extend(self.inherited.drain(..).map(|page| (page, 0, 1)));
        for (page, order, committed) in self.resting.drain(..) {
            if Self::written_at(self.base, page, order) {
                retire_pages(self.base, page, committed);
            } else {
                // Just these pages, not the whole block: a tail whose trim
                // failed is retired on its own.
                self.pending_decommits.push(PendingDecommit { page, order: None, committed });
            }
        }
        // These pages still have owners, whose memory stays as it is. Only
        // keep a destination out of an arena opened over it.
        for page in self.resting_small.drain(..) {
            if Self::written_at(self.base, page, 0) {
                retire_pages(self.base, page, 1);
            }
        }
        self.warm.evict_over(0, &mut self.pending_decommits);
        self.trim_tails(0, usize::MAX);
        decommit_items(self.base, &mut self.pending_decommits);
        for item in self.pending_decommits.drain(..).filter(|item| item.committed != 0) {
            retire_pages(self.base, item.page, item.committed);
        }
    }
}

impl State {
    fn new(base: usize, pages: u32) -> State {
        // Reservations are PAGE-aligned. Split at page granularity so even
        // a shifted or smaller window inherits exactly its overlapping pages.
        let mut retired = RETIRED_PAGES.lock().unwrap_or_else(|e| e.into_inner());
        let inherited: Vec<_> = retired.range(base..base + pages as usize * PAGE)
            .map(|&at| ((at - base) / PAGE) as u32)
            .collect();
        for &page in &inherited {
            retired.remove(&(base + page as usize * PAGE));
        }
        drop(retired);
        State {
            base,
            pages,
            buddy: Buddy::new(pages, inherited.iter().copied()),
            blocks: BTreeMap::new(),
            small: BTreeMap::new(),
            runs: std::array::from_fn(|_| std::array::from_fn(|_| BTreeSet::new())),
            resting_small: Vec::new(),
            resting: Vec::new(),
            inherited,
            counted: 0,
            arena_gen: ARENA_GEN.fetch_add(1, Ordering::AcqRel),
            warm: WarmPool::default(),
            tail_bytes: 0,
            warm_cap: WARM_CAP_NORMAL,
            pending_decommits: Vec::new(),
            trimming: BTreeMap::new(),
        }
    }

    fn take_pending(&mut self) -> Option<PendingBatch> {
        self.take_pending_up_to(usize::MAX)
    }

    fn take_pending_up_to(&mut self, limit: usize) -> Option<PendingBatch> {
        if self.pending_decommits.is_empty() {
            return None;
        }
        let items = if self.pending_decommits.len() <= limit {
            std::mem::take(&mut self.pending_decommits)
        } else {
            self.pending_decommits.drain(..limit).collect()
        };
        for item in &items {
            if item.order.is_none() {
                self.trimming.insert(item.page, None);
            }
        }
        Some(PendingBatch {
            base: self.base,
            arena_gen: self.arena_gen,
            items,
            _guard: DecommitGuard::acquire(),
        })
    }

    /// Absorb an unstarted trim on rollback or a failed trim on release.
    fn absorb_pending_tail(&mut self, page: u32, order: usize, committed: u32) -> u32 {
        if committed == 1 << order {
            return committed;
        }
        let Some(tail_start) = page.checked_add(committed) else {
            return committed;
        };
        let block_end = page.saturating_add(1u32 << order);
        let Some(idx) = self.pending_decommits.iter().position(|item| {
            item.order.is_none()
                && item.page == tail_start
                && item.page.checked_add(item.committed).is_some_and(|end| end <= block_end)
        }) else {
            return committed;
        };
        let tail = self.pending_decommits.swap_remove(idx);
        committed.saturating_add(tail.committed)
    }

    fn address(&self, page: u32) -> usize {
        self.base + page as usize * PAGE
    }

    /// The arena page of `address`, if it lies in the arena.
    fn page_of(&self, address: usize) -> Option<u32> {
        let off = address.checked_sub(self.base)?;
        let page = u32::try_from(off / PAGE).ok()?;
        (page < self.pages).then_some(page)
    }

    /// Whether a storage read still writes the block of 2^`order` pages at
    /// `page`. Each ask walks the storage requests under the scheduler's
    /// lock, with this allocator's held: counted, with its time.
    fn written(&self, page: u32, order: usize) -> bool {
        Self::written_at(self.base, page, order)
    }

    fn written_at(base: usize, page: u32, order: usize) -> bool {
        Self::written_range(base + page as usize * PAGE, PAGE << order)
    }

    fn written_range(at: usize, len: usize) -> bool {
        let Some(f) = IN_FLIGHT.get() else { return false };
        let started = std::time::Instant::now();
        let written = f(at, len);
        add(IN_FLIGHT_ASKS, 1);
        add(IN_FLIGHT_NS, started.elapsed().as_nanos() as u64);
        written
    }

    /// Never cache, decommit or recycle a destination while storage writes it.
    fn give(&mut self, page: u32, order: usize, committed: u32) {
        // A failed trim can be retried while the map's owner is freeing it.
        // Never let a growing reuse race VirtualFree on that same tail.
        if committed < 1 << order && let Some(prefix) = self.trimming.get_mut(&(page + committed)) {
            *prefix = Some((page, order, committed));
            return;
        }
        let committed = self.absorb_pending_tail(page, order, committed);
        if self.written(page, order) {
            self.resting.push((page, order, committed));
            add(RESTED, 1);
        } else if u64::from(committed) * PAGE as u64 > self.warm_cap {
            self.pending_decommits.push(PendingDecommit { page, order: Some(order), committed });
        } else {
            self.warm.push(page, order, committed);
        }
    }

    fn settle_inherited(&mut self, limit: usize) {
        self.inherited.retain(|&page| {
            if self.pending_decommits.len() >= limit || Self::written_at(self.base, page, 0) {
                return true;
            }
            self.pending_decommits.push(PendingDecommit { page, order: Some(0), committed: 1 });
            false
        });
    }

    fn settle_for_take(&mut self) {
        self.settle_inherited(usize::MAX);
        let base = self.base;
        settle_resting(
            &mut self.resting,
            |page, order| Self::written_at(base, page, order),
            |page, order, committed| self.warm.push(page, order, committed),
        );
    }

    /// Brings what is kept for reuse under `cap`: live blocks' tails past
    /// their share go, then the oldest warm blocks.
    fn enforce_cap(&mut self, cap: u64) {
        self.trim_tails(cap / TAIL_SHARE, usize::MAX);
        self.warm.evict_over(cap.saturating_sub(self.tail_bytes), &mut self.pending_decommits);
    }

    /// Stages decommits of live blocks' tails, at most `calls` of them, until
    /// no more than `cap` bytes are kept. Nothing writes a tail: a block is
    /// only reused once no storage read writes any of it.
    fn trim_tails(&mut self, cap: u64, calls: usize) {
        if self.tail_bytes <= cap {
            return;
        }
        for (&page, b) in self.blocks.iter_mut().filter(|(_, b)| b.tail != 0).take(calls) {
            if self.tail_bytes <= cap {
                break;
            }
            let committed = std::mem::take(&mut b.tail);
            self.tail_bytes -= u64::from(committed) * PAGE as u64;
            self.pending_decommits.push(PendingDecommit { page: page + b.committed, order: None, committed });
        }
    }

    /// Makes room for a block of 2^`order` pages: evicts the warm blocks of
    /// the one aligned window that holds only warm and free pages, and of
    /// several the one with the least committed. False if there is none.
    fn reclaim_window(&mut self, order: usize) -> bool {
        let size = 1u32 << order;
        let window = |page: u32| page & !(size - 1);
        // Warm and committed pages by window.
        let mut windows = BTreeMap::<u32, (u32, u32)>::new();
        for (k, blocks) in self.warm.by_order.iter().enumerate() {
            for b in blocks {
                let w = windows.entry(window(b.page)).or_default();
                w.0 += (1u32 << k).min(size);
                w.1 += b.committed;
            }
        }
        let Some((&at, _)) = windows.iter()
            .filter(|&(&at, &(warm, _))| {
                let free: usize = self.buddy.free[..order].iter().enumerate()
                    .map(|(k, free)| free.range(at..at + size).count() << k)
                    .sum();
                warm as usize + free == size as usize
            })
            .min_by_key(|&(_, &(_, committed))| committed)
        else {
            return false;
        };
        for (k, blocks) in self.warm.by_order.iter_mut().enumerate() {
            blocks.retain(|b| {
                if window(b.page) != at {
                    return true;
                }
                self.warm.bytes -= u64::from(b.committed) * PAGE as u64;
                self.pending_decommits.push(PendingDecommit { page: b.page, order: Some(k), committed: b.committed });
                add(WARM_EVICTED, 1);
                false
            });
        }
        true
    }

    /// The first page of a block of 2^`order` with `needed` pages committed,
    /// and the committed pages it keeps after those.
    fn take_pages(&mut self, order: usize, needed: u32, attempt: &mut Attempt) -> Result<(u32, u32), TakeError> {
        // A matching block can be reused immediately even on a cap step-down.
        self.settle_for_take();
        let hit = if keep_commit() {
            self.warm.pop_fitting(order, needed)
        } else {
            self.warm.pop_for(order, needed)
        };
        self.enforce_cap(self.warm_cap);
        if let Some(WarmBlock { page, committed, .. }) = hit {
            add(WARM_HITS, 1);
            attempt.used_warm = true;
            if committed < needed {
                if !self.commit(page + committed, needed - committed) {
                    self.pending_decommits.push(PendingDecommit { page, order: Some(order), committed });
                    return Err(TakeError::NoRoom);
                }
            } else if committed > needed {
                let tail = committed - needed;
                let bytes = self.tail_bytes + u64::from(tail) * PAGE as u64;
                if keep_commit() && bytes <= self.warm_cap / TAIL_SHARE && self.warm.bytes + bytes <= self.warm_cap {
                    return Ok((page, tail));
                }
                // Only the tail is decommitted. The buddy still belongs to
                // the live prefix, unless rollback absorbs the trim first.
                self.pending_decommits.push(PendingDecommit {
                    page: page + needed,
                    order: None,
                    committed: tail,
                });
            }
            return Ok((page, 0));
        }
        add(WARM_MISSES, 1);
        let Some(page) = self.buddy.take(order) else {
            // An earlier warm hit can itself prevent buddy coalescing.
            if attempt.allow_reclaim && (1u32 << order) <= self.pages
                && (attempt.used_warm || self.warm.bytes != 0
                    || self.pending_decommits.iter().any(|p| p.order.is_some())
                    || BG_ITEMS.load(Ordering::Acquire) != 0)
            {
                return Err(TakeError::ReclaimAndRetry(order));
            }
            return Err(TakeError::NoRoom);
        };
        if !self.commit(page, needed) {
            self.buddy.give(page, order);
            return Err(TakeError::NoRoom);
        }
        Ok((page, 0))
    }

    /// Only called for uncommitted pages, including the tail of a growing block.
    fn commit(&self, page: u32, pages: u32) -> bool {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, PAGE_READWRITE, VirtualAlloc};
        let _zone = larp_tracy::zone_fine!("streamed: arena pages committed");
        let started = std::time::Instant::now();
        let (at, len) = (self.address(page), pages as usize * PAGE);
        // SAFETY: inside the arena's reservation, which is ours.
        let done = unsafe { VirtualAlloc(at as *const _, len, MEM_COMMIT, PAGE_READWRITE) };
        add(SYSTEM_NS, started.elapsed().as_nanos() as u64);
        if done.is_null() {
            tracing::error!(
                at = format_args!("{at:#x}"),
                len = format_args!("{len:#x}"),
                error = std::io::Error::last_os_error().to_string(),
                "streamed memory: the host refused to commit pages of the arena; the hand-out is refused"
            );
            return false;
        }
        add(COMMITS, 1);
        COMMITTED.fetch_add(len as u64, Relaxed);
        true
    }

    /// Decommits `pages` pages from `page`, of which `committed` were.
    fn decommit_at(base: usize, page: u32, pages: u32, committed: u32) -> bool {
        use windows_sys::Win32::System::Memory::{MEM_DECOMMIT, VirtualFree};
        #[cfg(test)]
        if tests::FAIL_DECOMMIT.swap(false, Relaxed) {
            return false;
        }
        let _zone = larp_tracy::zone_fine!("streamed: arena pages decommitted");
        let started = std::time::Instant::now();
        let (at, len) = (base + page as usize * PAGE, pages as usize * PAGE);
        // SAFETY: pages of the arena's reservation that nothing is handed
        // out in and no storage read writes (`give`, `settle_for_take`).
        let done = unsafe { VirtualFree(at as *mut _, len, MEM_DECOMMIT) } != 0;
        add(SYSTEM_NS, started.elapsed().as_nanos() as u64);
        if !done {
            tracing::error!(
                at = format_args!("{at:#x}"),
                len = format_args!("{len:#x}"),
                error = std::io::Error::last_os_error().to_string(),
                "streamed memory: the host refused to decommit pages of the arena; they stay committed"
            );
            return false;
        }
        add(DECOMMITS, 1);
        COMMITTED.fetch_sub(u64::from(committed) * PAGE as u64, Relaxed);
        true
    }

    /// The buddy reserves a power of two, but only whole pages covering
    /// the chunk are committed and charged.
    fn block(&mut self, bytes: u64, kind: Kind, attempt: &mut Attempt) -> Result<usize, TakeError> {
        let order = order_for(bytes);
        if order > MAX_ORDER {
            return Err(TakeError::NoRoom);
        }
        let committed = bytes.div_ceil(PAGE as u64) as u32;
        let (page, tail) = self.take_pages(order, committed, attempt)?;
        self.blocks.insert(page, Block { order: order as u8, kind, committed, tail });
        self.tail_bytes += u64::from(tail) * PAGE as u64;
        self.counted += u64::from(committed) * PAGE as u64;
        Ok(self.address(page))
    }

    /// Gives back the block at `address` that was handed out as `kind` for
    /// `bytes`: its bytes counted, or None (said) if no such block is live.
    fn unblock(&mut self, address: usize, bytes: u64, kind: Kind, what: &str) -> Option<Block> {
        let page = self.page_of(address).filter(|&p| self.address(p) == address);
        let Some((page, b)) = page.and_then(|p| Some((p, *self.blocks.get(&p)?))) else {
            breach(format_args!("{what}: {address:#x}+{bytes:#x} is no block handed out; nothing is given back"));
            return None;
        };
        // Compare page counts before removal. Rounding a malformed byte
        // count up to a byte boundary could wrap.
        let charged = u64::from(b.committed) * PAGE as u64;
        if b.kind != kind || bytes.div_ceil(PAGE as u64) != u64::from(b.committed) {
            breach(format_args!(
                "{what}: {address:#x}+{bytes:#x} does not match the block handed out there ({:?}, {:#x} bytes); \
                 nothing is given back",
                b.kind,
                charged
            ));
            return None;
        }
        self.blocks.remove(&page);
        self.tail_bytes -= u64::from(b.tail) * PAGE as u64;
        self.give(page, b.order as usize, b.committed + b.tail);
        self.counted = self.counted.saturating_sub(charged);
        // The buffers whose memory lies in it have their pieces released, and the
        // ray-tracing structures named in it end.
        crate::pieces::released(address, PAGE << b.order);
        crate::rt::released(address, PAGE << b.order);
        Some(b)
    }

    fn index(&mut self, page: u32, s: Small, on: bool) {
        let occupied = s.occupied();
        let run = if occupied == u16::MAX { 0 } else { longest_free(occupied).1 } as usize;
        if run == 0 {
            return;
        }
        let set = &mut self.runs[usize::from(s.gpu)][run];
        if on {
            set.insert(page);
        } else {
            set.remove(&page);
        }
    }

    fn set_small(&mut self, page: u32, s: Small) {
        if let Some(old) = self.small.insert(page, s) {
            self.index(page, old, false);
        }
        self.index(page, s, true);
    }

    /// The slots of `mask` a storage read still writes. The answer comes from
    /// the reads themselves, so overlapping, failed and cancelled ones need no
    /// count here. Only split an overlapping range, so unrelated slots stay
    /// reusable.
    fn written_slots(&self, page: u32, mask: u16) -> u16 {
        debug_assert_ne!(mask, 0);
        let base = self.address(page);
        let first = mask.trailing_zeros() as usize;
        let end = 16 - mask.leading_zeros() as usize;
        if !Self::written_range(base + first * SLOT, (end - first) * SLOT) {
            return 0;
        }
        if end == first + 1 {
            return mask;
        }
        let mut written = 0;
        for i in first..end {
            let bit = 1 << i;
            if mask & bit != 0 && Self::written_range(base + i * SLOT, SLOT) {
                written |= bit;
            }
        }
        written
    }

    /// Frees the class's resting slots that no read writes any more.
    fn settle_slots(&mut self, gpu: bool) {
        let mut pages = std::mem::take(&mut self.resting_small);
        pages.retain(|&page| {
            let mut s = self.small[&page];
            if s.gpu == gpu {
                let still = self.written_slots(page, s.resting);
                if still != s.resting {
                    s.resting = still;
                    self.set_small(page, s);
                }
            }
            s.resting != 0
        });
        self.resting_small = pages;
    }

    /// The lowest small page of the class with `n` free slots in a row.
    fn page_with_run(&self, n: u32, gpu: bool) -> Option<u32> {
        (n as usize..=16).filter_map(|run| self.runs[usize::from(gpu)][run].first().copied()).min()
    }

    /// `n` slots (1 to 16) in a small page of the class, from an existing
    /// page if one has them; a new page adds 64 KiB to the title's count,
    /// if that fits within the budget.
    fn slots(&mut self, t: &Locked, n: u32, gpu: bool, attempt: &mut Attempt) -> Result<usize, TakeError> {
        if n <= 15 {
            let class = usize::from(gpu);
            let mut found = self.page_with_run(n, gpu);
            // Each ask takes the storage scheduler's lock under both of ours.
            // Ask only when the class would need another page, once per map.
            // A page with resting slots has an owner, so whole-page takes
            // never need this.
            if found.is_none() && !self.resting_small.is_empty() && !attempt.checked_slots[class] {
                attempt.checked_slots[class] = true;
                self.settle_slots(gpu);
                found = self.page_with_run(n, gpu);
            }
            if let Some(page) = found {
                let mut s = self.small[&page];
                let slot = first_fit(s.occupied(), n).expect("a page indexed by its longest free run has it");
                s.used |= (((1u32 << n) - 1) as u16) << slot;
                self.set_small(page, s);
                return Ok(self.address(page) + slot as usize * SLOT);
            }
        }
        if !t.allows(PAGE as u64) {
            return Err(TakeError::Budget);
        }
        let (page, _) = self.take_pages(0, 1, attempt)?;
        t.set_used(t.used() + PAGE as u64);
        self.counted += PAGE as u64;
        self.set_small(page, Small { gpu, used: ((1u32 << n) - 1) as u16, resting: 0 });
        add(SMALL_PAGES, 1);
        Ok(self.address(page))
    }

    /// Gives back `n` slots from `address` (the title's
    /// `xmem_pager_free_small`): a page handed out as a one-page block
    /// becomes a small page first, all of its slots handed out; a small page
    /// emptied goes back, and takes 64 KiB from the title's count. Returns the
    /// resulting contiguous free slot run on the touched small-page class.
    /// A refused map's slots were never `published` to the title: they came
    /// from space no read writes, and none can have been aimed at them since.
    fn unslot(&mut self, t: &Locked, address: usize, n: u32, what: &str, published: bool) -> FreedSlots {
        let Some(page) = self.page_of(address) else {
            breach(format_args!("{what}: {address:#x} is outside the arena; nothing is given back"));
            return FreedSlots::default();
        };
        let slot = ((address - self.address(page)) / SLOT) as u32;
        if n == 0 || slot + n > 16 || address % SLOT != 0 {
            breach(format_args!(
                "{what}: {n} slots from {address:#x} do not lie in one small page; nothing is given back"
            ));
            return FreedSlots::default();
        }
        if !self.small.contains_key(&page) {
            match self.blocks.get(&page) {
                Some(b) if b.order == 0 => {
                    let gpu = b.kind == Kind::Gpu;
                    self.blocks.remove(&page);
                    // Its 64 KiB stay counted, as the small page's.
                    self.set_small(page, Small { gpu, used: u16::MAX, resting: 0 });
                    add(MADE_SMALL, 1);
                }
                _ => {
                    breach(format_args!(
                        "{what}: {n} slots from {address:#x}, a page that is no small page; nothing is given back"
                    ));
                    return FreedSlots::default();
                }
            }
        }
        let mut s = self.small[&page];
        let mask = (((1u32 << n) - 1) as u16) << slot;
        if s.used & mask != mask {
            breach(format_args!(
                "{what}: {n} slots from {address:#x}, of which some were not handed out (page {:#06x}); nothing is \
                 given back",
                s.used
            ));
            return FreedSlots::default();
        }
        s.used &= !mask;
        // The buffers whose memory lies in the slots have their pieces
        // released, and the ray-tracing structures named in them end.
        crate::pieces::released(address, (n as usize) << 12);
        crate::rt::released(address, (n as usize) << 12);
        if s.used != 0 {
            let written = if published { self.written_slots(page, mask) } else { 0 };
            if written != 0 {
                if s.resting == 0 {
                    self.resting_small.push(page);
                }
                s.resting |= written;
                add(RESTED_SLOTS, u64::from(written.count_ones()));
            }
            self.set_small(page, s);
            return FreedSlots::single(s.gpu, longest_free(s.occupied()).1);
        }
        // The entire page now goes through give's whole-block check.
        if s.resting != 0 {
            self.resting_small.retain(|&p| p != page);
        }
        self.index(page, self.small[&page], false);
        self.small.remove(&page);
        self.give(page, 0, 1);
        t.release_used(PAGE as u64);
        self.counted = self.counted.saturating_sub(PAGE as u64);
        add(SMALL_EMPTIED, 1);
        // The title's pager unmaps it for both processors.
        let at = self.address(page);
        crate::texevents::unmapped(at, PAGE);
        FreedSlots::single(s.gpu, MAX_REUSABLE_SLOTS as u32)
    }
}

/// A chunk of a resource map, 24 bytes from +16: `{source, destination,
/// size}`; the virtual chunks first.
///
/// # Safety
/// `map` is a live resource map with at least `i + 1` chunks.
unsafe fn chunk(map: *mut u8, i: usize) -> *mut u64 {
    // SAFETY: by the contract.
    unsafe { map.add(16 + 24 * i).cast::<u64>() }
}

/// Maximum contiguous slot run that can fit inside an already-charged small
/// page. A 16-slot request (`61441` bytes) always needs a fresh 64 KiB page
/// and therefore waits on [`BUDGET_FREE`] rather than slot releases.
const MAX_REUSABLE_SLOTS: usize = 15;
const REFUSAL_KINDS: usize = 1 + 2 * MAX_REUSABLE_SLOTS;

/// Largest contiguous free slot run left in a small page touched by
/// [`free_map`], split by CPU (`gpu = false`) and GPU (`gpu = true`) class.
#[derive(Clone, Copy, Default)]
struct FreedSlots {
    cpu_run: u32,
    gpu_run: u32,
}

impl FreedSlots {
    fn single(gpu: bool, run: u32) -> Self {
        if gpu {
            Self { cpu_run: 0, gpu_run: run }
        } else {
            Self { cpu_run: run, gpu_run: 0 }
        }
    }

    fn merge(&mut self, other: Self) {
        self.cpu_run = self.cpu_run.max(other.cpu_run);
        self.gpu_run = self.gpu_run.max(other.gpu_run);
    }
}

/// Generation and condvar family woken by [`free_map`] after releasing the
/// title's pager lock (`larpcity/larp#3746`).
struct FreeSignal<const N: usize> {
    generations: [AtomicU64; N],
    #[cfg(test)]
    waiters: [AtomicUsize; N],
    #[cfg(test)]
    wait: (Mutex<u64>, Condvar),
}

impl<const N: usize> FreeSignal<N> {
    const fn new() -> Self {
        Self {
            generations: [const { AtomicU64::new(0) }; N],
            #[cfg(test)]
            waiters: [const { AtomicUsize::new(0) }; N],
            #[cfg(test)]
            wait: (Mutex::new(0), Condvar::new()),
        }
    }

    fn epoch(&self, idx: usize) -> u64 {
        self.generations[idx].load(Ordering::Acquire)
    }

    fn notify_up_to(&self, count: usize) {
        let limit = count.min(N);
        if limit == 0 {
            return;
        }
        for g in &self.generations[..limit] {
            g.fetch_add(1, Ordering::SeqCst);
        }
        #[cfg(test)]
        if self.waiters[..limit].iter().any(|w| w.load(Ordering::SeqCst) != 0) {
            let mut guard = self.wait.0.lock().unwrap_or_else(|e| e.into_inner());
            *guard = self.epoch(limit - 1);
            self.wait.1.notify_all();
        }
    }

    #[cfg(test)]
    fn wait_timeout_with_hook(
        &self,
        idx: usize,
        epoch: u64,
        backoff: Duration,
        on_enter_wait: impl FnOnce(),
    ) {
        let guard = self.wait.0.lock().unwrap_or_else(|e| e.into_inner());
        let waiter = WaiterGuard::enter(&self.waiters[idx]);
        if self.generations[idx].load(Ordering::SeqCst) == epoch {
            on_enter_wait();
            let (guard, _) = self
                .wait
                .1
                .wait_timeout_while(guard, backoff, |_| self.generations[idx].load(Ordering::Acquire) == epoch)
                .unwrap_or_else(|e| e.into_inner());
            drop(waiter);
            drop(guard);
        } else {
            drop(waiter);
            drop(guard);
        }
    }
}

static BUDGET_FREE: FreeSignal<1> = FreeSignal::new();
static CPU_SLOT_FREE: FreeSignal<MAX_REUSABLE_SLOTS> = FreeSignal::new();
static GPU_SLOT_FREE: FreeSignal<MAX_REUSABLE_SLOTS> = FreeSignal::new();

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RefusalKind {
    Budget,
    CpuSlots(u32),
    GpuSlots(u32),
}

impl RefusalKind {
    fn for_failed_chunk(size: u64, gpu: bool) -> Self {
        if size >= BIG {
            return Self::Budget;
        }
        let slots = slots_for(size);
        if slots > MAX_REUSABLE_SLOTS as u32 {
            return Self::Budget;
        }
        if gpu { Self::GpuSlots(slots) } else { Self::CpuSlots(slots) }
    }

    fn slot_index(n: u32) -> usize {
        (n as usize).saturating_sub(1).min(MAX_REUSABLE_SLOTS - 1)
    }

    fn spin_index(self) -> usize {
        match self {
            Self::Budget => 0,
            Self::CpuSlots(n) => 1 + Self::slot_index(n),
            Self::GpuSlots(n) => 1 + MAX_REUSABLE_SLOTS + Self::slot_index(n),
        }
    }

    fn epoch(self) -> u64 {
        match self {
            Self::Budget => BUDGET_FREE.epoch(0),
            Self::CpuSlots(n) => CPU_SLOT_FREE.epoch(Self::slot_index(n)),
            Self::GpuSlots(n) => GPU_SLOT_FREE.epoch(Self::slot_index(n)),
        }
    }

    #[cfg(test)]
    fn wait_timeout_with_hook(self, epoch: u64, backoff: Duration, on_enter_wait: impl FnOnce()) {
        match self {
            Self::Budget => BUDGET_FREE.wait_timeout_with_hook(0, epoch, backoff, on_enter_wait),
            Self::CpuSlots(n) => {
                CPU_SLOT_FREE.wait_timeout_with_hook(Self::slot_index(n), epoch, backoff, on_enter_wait)
            }
            Self::GpuSlots(n) => {
                GPU_SLOT_FREE.wait_timeout_with_hook(Self::slot_index(n), epoch, backoff, on_enter_wait)
            }
        }
    }
}

const REFUSAL_SPIN_THRESHOLD: u32 = 16;
const REFUSAL_YIELD_THRESHOLD: u32 = 64;

#[derive(Debug, PartialEq, Eq)]
enum RefusalBackoff {
    Spin,
    Yield,
    Sleep(Duration),
}

/// Past [`REFUSAL_YIELD_THRESHOLD`] a sustained refusal parks the worker for
/// 1 ms by default, so a pool that stays full does not burn a core per
/// streaming worker for the whole stall (restored from VODKA `41441a0` A3,
/// GPL-3.0-or-later). `LARP_REFUSAL_PARK=0` opts out and keeps yielding: the
/// park rounds up to the OS timer tick on Windows (1-15.6 ms), which can cost
/// a streaming worker whole frames on long night drives.
fn refusal_backoff(streak: u32) -> RefusalBackoff {
    refusal_backoff_with(streak, refusal_park())
}

fn refusal_backoff_with(streak: u32, park: bool) -> RefusalBackoff {
    match streak {
        ..=REFUSAL_SPIN_THRESHOLD => RefusalBackoff::Spin,
        ..=REFUSAL_YIELD_THRESHOLD => RefusalBackoff::Yield,
        _ if park => RefusalBackoff::Sleep(Duration::from_millis(1)),
        _ => RefusalBackoff::Yield,
    }
}

/// `LARP_REFUSAL_PARK`: on unless explicitly `0`/`off`/`false`/`no`.
fn parse_refusal_park(raw: Option<&str>) -> bool {
    !raw.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// Whether to park 1 ms past the refusal streak instead of yielding
/// (`LARP_REFUSAL_PARK`, default on). Read once.
fn refusal_park() -> bool {
    static PARK: OnceLock<bool> = OnceLock::new();
    *PARK.get_or_init(|| {
        let park = parse_refusal_park(std::env::var("LARP_REFUSAL_PARK").ok().as_deref());
        if !park {
            tracing::info!("streamed memory: sustained refusals keep yielding (LARP_REFUSAL_PARK=0)");
        }
        park
    })
}

fn notify_freed(freed_budget: bool, freed_slots: FreedSlots) {
    if freed_budget {
        BUDGET_FREE.notify_up_to(1);
        CPU_SLOT_FREE.notify_up_to(MAX_REUSABLE_SLOTS);
        GPU_SLOT_FREE.notify_up_to(MAX_REUSABLE_SLOTS);
    } else {
        CPU_SLOT_FREE.notify_up_to(freed_slots.cpu_run as usize);
        GPU_SLOT_FREE.notify_up_to(freed_slots.gpu_run as usize);
    }
}

#[derive(Clone, Copy, Default)]
struct RefusalSpin {
    epoch: u64,
    streak: u32,
}

thread_local! {
    static REFUSAL_SPIN: std::cell::RefCell<[RefusalSpin; REFUSAL_KINDS]> = const {
        std::cell::RefCell::new([RefusalSpin { epoch: 0, streak: 0 }; REFUSAL_KINDS])
    };
    static REFUSAL_SPIN_ACTIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn reset_refusal_spin() {
    if REFUSAL_SPIN_ACTIVE.replace(false) {
        REFUSAL_SPIN.with(|cell| {
            for spin in cell.borrow_mut().iter_mut() {
                spin.streak = 0;
            }
        });
    }
}

#[cfg(test)]
struct WaiterGuard<'a>(&'a AtomicUsize);

#[cfg(test)]
impl<'a> WaiterGuard<'a> {
    fn enter(waiters: &'a AtomicUsize) -> Self {
        waiters.fetch_add(1, Ordering::SeqCst);
        Self(waiters)
    }
}

#[cfg(test)]
impl Drop for WaiterGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}

/// Count consecutive refusals of this kind since the last success or free.
fn note_refusal(kind: RefusalKind, epoch: u64) -> u32 {
    let idx = kind.spin_index();
    let streak = REFUSAL_SPIN.with(|cell| {
        let mut spins = cell.borrow_mut();
        let spin = &mut spins[idx];
        if spin.streak == 0 || spin.epoch != epoch {
            spin.epoch = epoch;
            spin.streak = 1;
        } else {
            spin.streak = spin.streak.saturating_add(1);
        }
        spin.streak
    });
    REFUSAL_SPIN_ACTIVE.set(true);
    streak
}

// Keep the timed-wait boundary available for the signal and wakeup tests.
#[cfg(test)]
fn backoff_refusal_with_hook(kind: RefusalKind, backoff: Duration, on_enter_wait: impl FnOnce()) {
    if backoff.is_zero() {
        return;
    }
    let epoch = kind.epoch();
    if note_refusal(kind, epoch) > REFUSAL_SPIN_THRESHOLD {
        kind.wait_timeout_with_hook(epoch, backoff, on_enter_wait);
    }
}

#[cfg(test)]
fn backoff_refusal_with(kind: RefusalKind, backoff: Duration) {
    backoff_refusal_with_hook(kind, backoff, || {});
}

/// Keep the short burst and yield from RussianSanta12's larpcity/larp#6659.
/// Sleep only on sustained pressure, after releasing both locks.
fn backoff_refusal(kind: RefusalKind) {
    match refusal_backoff(note_refusal(kind, kind.epoch())) {
        RefusalBackoff::Spin => {}
        RefusalBackoff::Yield => std::thread::yield_now(),
        RefusalBackoff::Sleep(delay) => std::thread::sleep(delay),
    }
}

enum Handed {
    Done,
    ReclaimAndRetry(usize),
    Refused(RefusalKind),
}

/// In place of `xmem_pager_alloc_resource_map(cmds, map)`: every chunk of
/// the map gets its memory (the destination of each written in the map,
/// the map's base the first chunk's), or none does. True if they did.
///
/// # Safety
/// `map` is the title's resource map (`virtual_count` at +0,
/// `physical_count` at +1, the base at +8, the chunks from +16), alive and
/// the caller's for the call.
pub unsafe fn alloc_map(map: *mut u8) -> bool {
    for attempt in 0..=MAX_RECLAIM_RETRIES {
        let cap = cached_warm_cap();
        let t = Locked::take();
        let mut g = state();
        let Some(st) = g.as_mut() else {
            breach(format_args!("a resource map's hand-out before the arena was opened; it is refused"));
            return false;
        };
        st.warm_cap = cap;
        // SAFETY: the caller's map, with the title's lock held.
        let result = unsafe { alloc_map_locked_inner(&t, st, map, attempt < MAX_RECLAIM_RETRIES) };
        let reclaim = matches!(result, Handed::ReclaimAndRetry(_));
        st.enforce_cap(cap);
        if let Handed::ReclaimAndRetry(order) = result {
            // The blocks in the way first. If the map still does not fit, or
            // no window can be cleared, all of them.
            let cleared = attempt == 0 && keep_commit() && st.reclaim_window(order);
            if !cleared {
                st.warm.evict_over(0, &mut st.pending_decommits);
            }
        }
        let pending = st.take_pending();
        drop(g);
        drop(t);
        // A map that found no room retries once what was given back is
        // in the buddy again: here, and what the decommitter holds.
        decommit_off_thread(pending, reclaim || decommit_urgent());
        if reclaim {
            flush_bg_decommits();
        }
        match result {
            Handed::Done => {
                reset_refusal_spin();
                return true;
            }
            Handed::ReclaimAndRetry(_) => continue,
            Handed::Refused(kind) => {
                backoff_refusal(kind);
                return false;
            }
        }
    }
    unreachable!("the final attempt cannot request reclaim")
}

/// Allocates a resource map while the title's lock and allocator state are held.
///
/// # Safety
/// As [`alloc_map`].
#[cfg(test)]
unsafe fn alloc_map_locked(t: &Locked, st: &mut State, map: *mut u8) -> bool {
    // SAFETY: as [`alloc_map`].
    matches!(unsafe { alloc_map_locked_inner(t, st, map, false) }, Handed::Done)
}

/// Allocates a resource map while the title's lock and allocator state are held,
/// returning the refusal kind on failure so [`alloc_map`] can back off after
/// releasing all locks.
///
/// # Safety
/// As [`alloc_map`].
unsafe fn alloc_map_locked_inner(t: &Locked, st: &mut State, map: *mut u8, allow_reclaim: bool) -> Handed {
    // SAFETY: the map's header and chunks, by the contract.
    let (virtuals, physicals) = unsafe { (usize::from(map.read()), usize::from(map.add(1).read())) };
    let count = virtuals + physicals;
    // SAFETY: as above.
    let size = |i: usize| unsafe { chunk(map, i).add(2).read_unaligned() };
    let mut blocks = 0u64;
    for i in 0..count {
        let s = size(i);
        if s >= BIG {
            let Some(total) = s
                .checked_add(0xFFFF)
                .and_then(|rounded| blocks.checked_add(rounded & !0xFFFF))
            else {
                t.starve();
                add(REFUSED_BUDGET, 1);
                refused_for_budget();
                return Handed::Refused(RefusalKind::Budget);
            };
            blocks = total;
        }
    }
    if !t.allows(blocks) {
        return Handed::Refused(RefusalKind::Budget);
    }
    t.set_used(t.used() + blocks);
    let mut attempt = Attempt { allow_reclaim, ..Attempt::default() };
    let mut done = 0;
    let mut failure = None;
    for i in 0..count {
        let s = size(i);
        let gpu = i >= virtuals;
        let at = if s < BIG {
            st.slots(t, slots_for(s), gpu, &mut attempt)
        } else {
            st.block(s, if gpu { Kind::Gpu } else { Kind::Cpu }, &mut attempt)
        };
        let at = match at {
            Ok(at) => at,
            Err(err) => {
                failure = Some(err);
                break;
            }
        };
        // SAFETY: the current chunk belongs to the caller's live map.
        unsafe { chunk(map, i).add(1).write_unaligned(at as u64) };
        done += 1;
    }
    if let Some(error) = failure {
        let refusal_kind = RefusalKind::for_failed_chunk(size(done), done >= virtuals);
        for i in (0..done).rev() {
            let s = size(i);
            // SAFETY: as above.
            let at = unsafe { chunk(map, i).add(1).read_unaligned() } as usize;
            if s < BIG {
                let _ = st.unslot(t, at, slots_for(s), "a refused map's hand-out back", false);
            } else {
                let kind = if i >= virtuals { Kind::Gpu } else { Kind::Cpu };
                let _ = st.unblock(at, s, kind, "a refused map's hand-out back");
            }
        }
        // The reservation includes blocks after the failed chunk too.
        t.release_used(blocks);
        match error {
            TakeError::ReclaimAndRetry(order) => return Handed::ReclaimAndRetry(order),
            TakeError::NoRoom => {
                add(REFUSED_ROOM, 1);
                refused_any();
            }
            TakeError::Budget => {}
        }
        add(REFUSED_MAPS, 1);
        return Handed::Refused(refusal_kind);
    }
    for i in 0..count {
        let s = size(i);
        let gpu = i >= virtuals;
        if s >= BIG {
            add(if gpu { BLOCKS_GPU } else { BLOCKS_CPU }, 1);
        } else {
            add(if gpu { SLOTS_GPU } else { SLOTS_CPU }, 1);
        }
    }
    t.peak();
    // SAFETY: as above; the title's map takes its first chunk's address as
    // its base (whatever +24 holds when the map is empty).
    unsafe { map.add(8).cast::<u64>().write_unaligned(map.add(24).cast::<u64>().read_unaligned()) };
    Handed::Done
}

/// The slots of a small chunk of `size` bytes; a chunk of no bytes takes
/// one, so that its address is its own.
fn slots_for(size: u64) -> u32 {
    size.div_ceil(SLOT as u64).clamp(1, 16) as u32
}

/// In place of `xmem_pager_free_resource_map(cmds, map)`: the map's chunks
/// go back, but with a page count at +2 (`small_pages`) the last virtual
/// chunk keeps its first `small_pages` slots (as a small page), and the
/// title's loop then walks one chunk fewer from the first.
///
/// # Safety
/// As [`alloc_map`].
pub unsafe fn free_map(map: *mut u8) {
    let cap = cached_warm_cap();
    let t = Locked::take();
    // SAFETY: the map's header, by the contract.
    let (mut virtuals, physicals, kept) =
        unsafe { (usize::from(map.read()), usize::from(map.add(1).read()), map.add(2).cast::<u16>().read_unaligned()) };
    // SAFETY: the map's chunks.
    let field = |i: usize, f: usize| unsafe { chunk(map, i).add(f).read_unaligned() };
    let mut g = state();
    let Some(st) = g.as_mut() else {
        breach(format_args!("a resource map's release before the arena was opened; nothing is given back"));
        return;
    };
    st.warm_cap = cap;
    let used_before = t.used();
    let mut freed_slots = FreedSlots::default();
    // The first physical chunk, as the header says.
    let first_physical = virtuals;
    if kept != 0 && virtuals != 0 {
        let i = virtuals - 1;
        let (at, size) = (field(i, 1) as usize, field(i, 2));
        freed_slots.merge(trim(st, &t, at, size, kept));
        virtuals -= 1;
    } else if kept != 0 {
        breach(format_args!("a map with a page count and no virtual chunk; the count is not read"));
    }
    if kept != 0 && physicals != 0 {
        breach(format_args!(
            "a map with a page count and {physicals} physical chunks: the title's release walks its chunks from the \
             first to one before the last, as here"
        ));
    }
    let mut unmapped = Unmapped::default();
    for i in 0..virtuals + physicals {
        let (at, size) = (field(i, 1) as usize, field(i, 2));
        let gpu = i >= first_physical;
        if size < BIG {
            freed_slots.merge(st.unslot(&t, at, slots_for(size), "a map's small chunk", true));
            add(if gpu { FREED_SLOTS_GPU } else { FREED_SLOTS_CPU }, 1);
            continue;
        }
        let kind = if gpu { Kind::Gpu } else { Kind::Cpu };
        let Some(block) = st.unblock(at, size, kind, "a map's chunk") else {
            continue;
        };
        let bytes = u64::from(block.committed) * PAGE as u64;
        t.release_used(bytes);
        add(if gpu { FREED_GPU } else { FREED_CPU }, 1);
        if gpu {
            unmap_block(at, bytes as usize, &mut unmapped);
        }
    }
    let freed_budget = t.used() < used_before;
    st.enforce_cap(cap);
    let pending = st.take_pending();
    drop(g);
    drop(t);
    unmapped.finish();
    decommit_off_thread(pending, decommit_urgent());
    notify_freed(freed_budget, freed_slots);
}

/// What the GPU blocks a release unmapped still owe the layer once the
/// allocator's lock and the title's are let go: the placed textures taken
/// out of the table under them (`crate::resource::placed_unmapped_take`),
/// told and retired when dropped, and the ranges whose loose windows go
/// (`crate::shadow::unmapped`). Neither may run under those locks: the
/// retirement may release resources at once, and the windows' table is
/// locked by threads that read title memory.
#[derive(Default)]
struct Unmapped {
    placed: Vec<crate::resource::PlacedEvicted>,
    ranges: Vec<(u64, u64)>,
}

impl Unmapped {
    /// With no lock of the allocator's or the title's held.
    fn finish(self) {
        #[cfg(test)]
        tests::LAST_UNMAP_FINISH.set(Some((self.ranges.clone(), STATE.try_lock().is_ok())));
        drop(self.placed);
        for (at, len) in self.ranges {
            crate::shadow::unmapped(at, len);
        }
    }
}

/// The GPU block `[at, at + len)` went back (with the allocator's lock and the
/// title's held). The placed textures over it leave the table now: the
/// block goes to the warm pool, which hands the block freed last out
/// first, and a texture still in the table once its address is handed out
/// again is never let go (`crate::resource::placed_unmapped_take`).
fn unmap_block(at: usize, len: usize, after: &mut Unmapped) {
    #[cfg(test)]
    tests::LAST_BLOCK_UNMAP.set(Some((at, len)));
    crate::texevents::unmapped(at, len);
    let evicted = crate::resource::placed_unmapped_take(at as u64, len as u64);
    if !evicted.is_empty() {
        after.placed.push(evicted);
    }
    after.ranges.push((at as u64, len as u64));
}

/// The trim of the chunk at `at`, `size` bytes, to its first `kept` slots
/// (the title's release of a map with a page count): the 64 KiB pages past
/// the kept slots' go back (and leave the title's count), and the kept
/// slots' last page becomes a small page whose slots past them go back.
/// Returns any resulting free slot run on the touched small-page class.
fn trim(st: &mut State, t: &Locked, at: usize, size: u64, kept: u16) -> FreedSlots {
    add(TRIMS, 1);

    if size >= BIG {
        let Some(page) = st.page_of(at).filter(|&p| st.address(p) == at) else {
            breach(format_args!("a trim of {at:#x}+{size:#x}, which is no block; nothing is given back"));
            return FreedSlots::default();
        };
        let Some(b) = st.blocks.get(&page).copied() else {
            breach(format_args!("a trim of {at:#x}+{size:#x}, which is no block; nothing is given back"));
            return FreedSlots::default();
        };
        if b.kind != Kind::Cpu || b.order != 0 || size > PAGE as u64 || kept > 16 {
            // The title's trim writer trims chunks of at most 64 KiB, which
            // are one page.
            breach(format_args!(
                "a trim of {at:#x}+{size:#x} to {kept} slots, a block of {} pages: not a shape the title makes; the \
                 chunk is kept whole",
                1u32 << b.order
            ));
            return FreedSlots::default();
        }
        if kept & 0xF != 0 {
            return st.unslot(t, at + (usize::from(kept) << 12), 16 - u32::from(kept & 0xF), "a trim", true);
        }
        return FreedSlots::default();
    }
    // A chunk of slots: the slots past the kept ones go back. Under 61441
    // bytes the title's own arithmetic would also give back a range of
    // pages that is not there (its 64 KiB rounding of the size is 0 and of
    // the kept slots is not).
    if size <= 15 * SLOT as u64 || kept > 16 {
        breach(format_args!(
            "a trim of the small chunk {at:#x}+{size:#x} to {kept} slots, which the title's release would mishandle; \
             its slots past those go back"
        ));
    }
    let n = slots_for(size);
    if u32::from(kept) < n {
        return st.unslot(t, at + (usize::from(kept) << 12), n - u32::from(kept), "a trim of a small chunk", true);
    }
    FreedSlots::default()
}

/// Something the allocator was asked that does not match what it holds:
/// said loudly (the first [`SAID`] of them), counted for the report.
fn breach(what: std::fmt::Arguments) {
    const SAID: u64 = 64;
    let n = BREACHES.fetch_add(1, Relaxed);
    if n < SAID {
        tracing::error!("streamed memory: {what} (an invariant of the allocator broken; {} so far)", n + 1);
    } else if n == SAID {
        tracing::error!("streamed memory: further broken invariants are counted in the report only");
    }
}

// Per-frame counts.
const BLOCKS_CPU: usize = 0;
const BLOCKS_GPU: usize = 1;
const SLOTS_CPU: usize = 2;
const SLOTS_GPU: usize = 3;
const FREED_CPU: usize = 5;
const FREED_GPU: usize = 6;
const FREED_SLOTS_CPU: usize = 7;
const FREED_SLOTS_GPU: usize = 8;
const SMALL_PAGES: usize = 10;
const SMALL_EMPTIED: usize = 11;
const MADE_SMALL: usize = 12;
const TRIMS: usize = 13;
const REFUSED_BUDGET: usize = 14;
const REFUSED_MAPS: usize = 15;
const REFUSED_ROOM: usize = 16;
const RESTED_SLOTS: usize = 20;
const RESTED: usize = 21;
const COMMITS: usize = 22;
const DECOMMITS: usize = 23;
/// Nanoseconds in the system's commits and decommits.
const SYSTEM_NS: usize = 24;
/// Asks whether a storage read writes a block ([`State::written`]), and
/// the nanoseconds in them.
const IN_FLIGHT_ASKS: usize = 25;
const IN_FLIGHT_NS: usize = 26;
const WARM_HITS: usize = 27;
const WARM_MISSES: usize = 28;
const WARM_EVICTED: usize = 29;
const COUNTS: usize = 30;

static FRAME: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];
static BREACHES: AtomicU64 = AtomicU64::new(0);
/// Bytes of the arena committed now.
static COMMITTED: AtomicU64 = AtomicU64::new(0);

fn add(i: usize, n: u64) {
    FRAME[i].fetch_add(n, Relaxed);
}
// ---------------------------------------------------------------------------
// The streaming pressure's figures and the elastic budget.
// (LarpCity PR #5691.)
//
// Refusals are counted twice: per reason above, and here as totals since
// the start that never reset, so a reader takes differences (`crate::cardmem`
// `pressure_tick`).

/// Count disjoint causes. A failure racing a sample belongs to this
/// frame or the next, never both, even if only one frame grows the pool.
static REFUSED_FOR_BUDGET: AtomicU64 = AtomicU64::new(0);
static REFUSED_FOR_SPACE: AtomicU64 = AtomicU64::new(0);

fn refused_any() {
    REFUSED_FOR_SPACE.fetch_add(1, Relaxed);
}

fn refused_for_budget() {
    REFUSED_FOR_BUDGET.fetch_add(1, Relaxed);
}

/// The title's pool use and budget, in bytes; read without its lock, for
/// the pressure.
fn title_use() -> (u64, u64) {
    let t = title();
    // SAFETY: the title's counters, eight bytes each in its image.
    unsafe { ((t.used as *const u64).read_volatile(), (t.budget as *const u64).read_volatile()) }
}

/// Cumulative budget and space refusals, pool use and budget in bytes. `None`
/// before the arena is open (the title's counters are not known yet).
pub(crate) fn pressure_sample() -> Option<(u64, u64, u64, u64)> {
    if ARENA.arena().1 == 0 {
        return None;
    }
    let (used, budget) = title_use();
    Some((REFUSED_FOR_BUDGET.load(Relaxed), REFUSED_FOR_SPACE.load(Relaxed), used, budget))
}

// ---------------------------------------------------------------------------
// The elastic budget.
//
// The pool budget the title runs with is its own; a new scene asks for more
// at once, while the old one's memory is still held. At the budget the
// title's pager refuses, and the title retries until its own fit has let the
// old scene go. So while the title is refused for the budget and the card
// has room under its target, the budget rises by [`ELASTIC_STEP`] a frame,
// up to the arena. After ELASTIC_SETTLE refusal-free frames it sheds one
// step per frame, keeping a cushion until ELASTIC_CALM. Over target it
// shrinks immediately without a cushion, never under what
// the pool holds then: a budget lowered under the pool's use had the title
// retry tens of thousands of times a frame and shed slowly
// (`crate::cardmem` module comment), one at its use refuses only what is
// new, as at any budget.
//
// The card's use counts the free space in the texture heaps
// (`crate::texheap`), which the pool's next textures are placed in before
// any heap is made. That room, less the allocator's one spare heap, counts
// as room under the target.

/// The title's own pool budget, and the most the elastic one rises to (the
/// arena's size where it is larger); 0: the arena is not open, nothing moves.
static ELASTIC_BASE: AtomicU64 = AtomicU64::new(0);
static ELASTIC_MOST: AtomicU64 = AtomicU64::new(0);
/// Frames since a budget refusal.
static ELASTIC_CALM_FRAMES: AtomicU64 = AtomicU64::new(0);
const ELASTIC_STEP: u64 = 32 << 20;
const ELASTIC_CALM: u64 = 300;
// Reclaim large bursts early, but leave four growth steps for the next
// road segment until the full quiet window has elapsed.
const ELASTIC_SETTLE: u64 = 90;

/// Arms the elastic budget when the arena of `arena` bytes opens: the
/// title's own pool budget is the floor, the arena's size the ceiling
/// where it is larger (else nothing moves).
fn elastic_arm(arena: u64) {
    // SAFETY: the title's pool budget, eight bytes in its image; read
    // without its lock, for the elastic budget's bounds.
    let own = unsafe { (title().budget as *const u64).read_volatile() };
    ELASTIC_BASE.store(own, Relaxed);
    ELASTIC_MOST.store(own.max(arena), Relaxed);
    // With the pool unlocked (`LARP_STREAM_POOL_12G`) calm frames decay to
    // the unlocked budget, while a card over its target (and after a spill,
    // over the Wave 5L recovery floor) steps back toward the title's own.
    let from = UNLOCK_FROM.load(Relaxed);
    ELASTIC_PRESSURE_BASE.store(if from != 0 { from.min(own) } else { own }, Relaxed);
}

/// The floor the elastic budget steps toward under card pressure: the title's
/// own pool budget, below [`ELASTIC_BASE`] only when the pool was unlocked.
static ELASTIC_PRESSURE_BASE: AtomicU64 = AtomicU64::new(0);

/// The elastic budget's floor this frame: `base` while the card is within
/// `target`, `pressure_base` past it.
fn elastic_floor(base: u64, pressure_base: u64, card: u64, target: u64) -> u64 {
    if card > target && pressure_base != 0 { pressure_base.min(base) } else { base }
}

/// The elastic budget's next value: `budget` now, `base` and `most` its
/// bounds, the pool's use `used`, refusals for the budget this frame,
/// `calm` frames without any, and the card's use against its target, of it
/// `room` free in the texture heaps for the pool's next textures.
/// If growth cannot use that room, being over target takes precedence
/// over continued refusals (VODKA v0.8.1 `7132b81`, #3521, GPL-3.0-or-later).
#[allow(clippy::too_many_arguments)]
fn elastic_next(
    budget: u64,
    base: u64,
    most: u64,
    used: u64,
    refused: u64,
    calm: u64,
    card: u64,
    room: u64,
    target: u64,
) -> u64 {
    // Hold at the ceiling while a step still fits. Falling through there
    // would shrink and then regrow on identical samples above target.
    if refused > 0 && card.saturating_sub(room) + ELASTIC_STEP <= target && budget <= most {
        return budget.saturating_add(ELASTIC_STEP).min(most);
    }
    if budget > base && ((refused == 0 && calm >= ELASTIC_SETTLE) || card > target) {
        // Never under the pool's use, rounded up to a step.
        let cushion = if card <= target && calm < ELASTIC_CALM { 4 * ELASTIC_STEP } else { 0 };
        let floor = base.max(used.next_multiple_of(ELASTIC_STEP).saturating_add(cushion));
        return budget.saturating_sub(ELASTIC_STEP).max(floor).min(budget);
    }
    budget
}

/// One frame's step of the elastic budget (comment above), with the card's
/// use, the free space in the texture heaps and the target: the new budget
/// if it moved.
pub(crate) fn elastic_tick(card: u64, room: u64, target: u64, refused: u64) -> Option<u64> {
    let base = ELASTIC_BASE.load(Relaxed);
    if base == 0 || ARENA.arena().1 == 0 {
        return None;
    }
    let calm = if refused > 0 {
        ELASTIC_CALM_FRAMES.store(0, Relaxed);
        0
    } else {
        ELASTIC_CALM_FRAMES.fetch_add(1, Relaxed) + 1
    };
    // No growth while the PC itself is short of memory; shrinking goes on
    // (VODKA v0.9.1 cd44b4d4, GPL-3.0-or-later).
    let most = if crate::heaps::low_ram() { 0 } else { ELASTIC_MOST.load(Relaxed) };
    let base = elastic_floor(base, ELASTIC_PRESSURE_BASE.load(Relaxed), card, target);
    let next = |used, budget| elastic_next(budget, base, most, used, refused, calm, card, room, target);
    let (used, budget) = title_use();
    if next(used, budget) == budget {
        return None;
    }
    apply_elastic_step(&Locked::take(), next)
}

// The unlocked sample only avoids taking the lock on steady frames.
// An allocation can have used the last step while this thread waited.
fn apply_elastic_step(l: &Locked<'_>, step: impl FnOnce(u64, u64) -> u64) -> Option<u64> {
    let budget = l.budget();
    let next = step(l.used(), budget);
    if next == budget {
        return None;
    }
    // SAFETY: the title's pool budget, eight bytes in its image, written
    // under its lock as its pager reads it.
    unsafe { (l.0.budget as *mut u64).write_volatile(next) };
    Some(next)
}

/// The allocator's frame line, in every build, beside the line of changes
/// of title memory's mapping (`crate::host`).
pub(crate) fn line(frames: f64) {
    let (base, size) = ARENA.arena();
    if size == 0 {
        return;
    }
    let c: [f64; COUNTS] = std::array::from_fn(|i| FRAME[i].swap(0, Relaxed) as f64 / frames);
    let (counted, resting, resting_small, warm, tails, cap) = state().as_ref().map_or((0, 0, 0, 0, 0, 0), |s| {
        let resting = s.resting.len() + s.inherited.len();
        (s.counted, resting, s.resting_small.len(), s.warm.bytes, s.tail_bytes, s.warm_cap)
    });
    let t = title();
    // SAFETY: the title's counters, eight bytes each in its image; read
    // without its lock, for the log.
    let (used, budget) =
        unsafe { ((t.used as *const u64).read_volatile(), (t.budget as *const u64).read_volatile()) };
    let mb = |b: u64| b as f64 / (1 << 20) as f64;
    let (textures, texture_bytes, texture_pages) = crate::texevents::placed_in(base as u64, size as u64);
    tracing::debug!(
        "streamed memory per frame (the layer's allocator): handed out {:.1} CPU blocks, {:.1} GPU blocks, {:.1} CPU \
         slot runs, {:.1} GPU slot runs ({:.1} new small pages); given back {:.1} CPU blocks, {:.1} GPU blocks, \
         {:.1} CPU slot runs, {:.1} GPU slot runs ({:.1} small pages emptied, {:.2} trims, {:.2} blocks made small \
         pages); refused {:.2} for the budget, {:.2} maps undone, {:.2} for room in the arena; blocks given back \
         under a read {:.2} (resting now {}), slots of shared pages {:.2} (pages with some now {}); \
         now in use {:.1} MB by its count, {:.1} MB by the title's \
         (g_mem_stream_pool_used, budget {:.1} MB), arena committed {:.1} MB ({:.1} commits and {:.1} decommits a \
         frame, {:.3} ms in them); warm pool {:.1} MB and kept tails {:.1} MB of at most {:.1} MB ({:.1} hits, {:.1} misses, \
         {:.1} evicted); \
         decommit batches since the start {} on the background thread, {} where given back; \
         {:.1} asks whether a storage read writes a range, {:.3} ms in them; \
         textures placed in it now {} of \
         {:.1} MB, {:.1} MB of that on pages that hold nothing else; loaded textures' pages given up to the system \
         since the start {:.1} MB; broken invariants since the start {}",
        c[BLOCKS_CPU],
        c[BLOCKS_GPU],
        c[SLOTS_CPU],
        c[SLOTS_GPU],
        c[SMALL_PAGES],
        c[FREED_CPU],
        c[FREED_GPU],
        c[FREED_SLOTS_CPU],
        c[FREED_SLOTS_GPU],
        c[SMALL_EMPTIED],
        c[TRIMS],
        c[MADE_SMALL],
        c[REFUSED_BUDGET],
        c[REFUSED_MAPS],
        c[REFUSED_ROOM],
        c[RESTED],
        resting,
        c[RESTED_SLOTS],
        resting_small,
        mb(counted),
        mb(used),
        mb(budget),
        mb(COMMITTED.load(Relaxed)),
        c[COMMITS],
        c[DECOMMITS],
        c[SYSTEM_NS] / 1e6,
        mb(warm),
        mb(tails),
        mb(cap),
        c[WARM_HITS],
        c[WARM_MISSES],
        c[WARM_EVICTED],
        BG_DONE.load(Relaxed),
        BG_INLINE.load(Relaxed),
        c[IN_FLIGHT_ASKS],
        c[IN_FLIGHT_NS] / 1e6,
        textures,
        mb(texture_bytes),
        mb(texture_pages),
        mb(crate::mips::given_up_bytes()),
        BREACHES.load(Relaxed),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_map_pool(mut budget: u64, pages: u32, test: impl FnOnce(&Locked, &mut State)) {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        use windows_sys::Win32::System::Memory::{
            MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
        };

        struct Arena(*mut std::ffi::c_void);
        impl Drop for Arena {
            fn drop(&mut self) {
                // SAFETY: the reservation made below, no longer in use.
                assert_ne!(unsafe { VirtualFree(self.0, 0, MEM_RELEASE) }, 0);
            }
        }
        // SAFETY: reserves a private arena; State commits only its pages.
        let arena = Arena(unsafe {
            VirtualAlloc(std::ptr::null(), pages as usize * PAGE, MEM_RESERVE, PAGE_READWRITE)
        });
        assert!(!arena.0.is_null());
        let (mut used, mut peak, mut starved) = (0u64, 0u64, 0u8);
        extern "system" fn unlock(_: usize) {}
        let title = Title {
            lock: 0,
            lock_fn: 0,
            unlock_fn: unlock as *const () as usize,
            used: (&raw mut used) as usize,
            budget: (&raw mut budget) as usize,
            starved: (&raw mut starved) as usize,
            peak: (&raw mut peak) as usize,
            categories: 0,
        };
        // This isolated pool has no concurrent users and needs no title lock.
        let t = Locked(&title);
        let mut st = State::new(arena.0 as usize, pages);
        test(&t, &mut st);
        assert!(t.used() <= t.budget());
        assert_eq!(t.used(), st.counted);
    }

    fn resource_map(virtuals: u8, sizes: &[u64]) -> Vec<u64> {
        let mut map = vec![0; 2 + 3 * sizes.len()];
        map[0] = u64::from(virtuals) | ((sizes.len() as u64 - u64::from(virtuals)) << 8);
        for (i, &size) in sizes.iter().enumerate() {
            map[4 + 3 * i] = size;
        }
        map
    }

    const GIB: u64 = 1 << 30;

    #[test]
    fn stream_pool_unlock_requires_the_mip_clamp() {
        let own = 6237 << 20; // Series X: 6.09 GiB
        let card = 16376 << 20; // RTX 4080: ~16 GB
        let arena = 16 * GIB;
        // Never without the 0x20CF700 clamp, whatever else is true.
        assert_eq!(resolve_unlocked_stream_budget(0, own, arena, card, false, false), None);
        assert_eq!(resolve_unlocked_stream_budget(12 * GIB, own, arena, card, false, false), None);
        // With LARP_STREAM_POOL_16G_CAP off: min(12 GiB, 60% of the card, 75% of the arena), 64 KiB aligned.
        let got = resolve_unlocked_stream_budget(0, own, arena, card, true, false).unwrap();
        assert_eq!(got, (card * 3 / 5) & !0xFFFF);
        assert!(got > 9 * GIB && got < 10 * GIB, "{}", got >> 20);
        assert_eq!(got % 0x10000, 0);
        // With LARP_STREAM_POOL_16G_CAP on: mid-tier (< 19.5 GiB) cards cap at 8 GiB; 24/32 GB cards are uncapped.
        assert_eq!(resolve_unlocked_stream_budget(0, own, arena, card, true, true), Some(STREAM_POOL_16G_CAP));
        assert_eq!(resolve_unlocked_stream_budget(12 * GIB, own, arena, card, true, true), Some(STREAM_POOL_16G_CAP));
        assert_eq!(resolve_unlocked_stream_budget(0, own, 32 * GIB, 24 * GIB, true, true), Some(12 * GIB));
        // The arena bounds it.
        assert_eq!(resolve_unlocked_stream_budget(0, own, 10 * GIB, 24 * GIB, true, true), Some(10 * GIB * 3 / 4));
        // 24/32 GB cards top out at 12 GiB.
        assert_eq!(resolve_unlocked_stream_budget(0, own, 32 * GIB, 32 * GIB, true, true), Some(12 * GIB));
        // Under 14 GiB of card nothing rises.
        assert_eq!(resolve_unlocked_stream_budget(0, own, arena, 12 * GIB, true, true), None);
        // An explicit target above the title's is honoured up to 16 GiB and 75% of the card.
        assert_eq!(resolve_unlocked_stream_budget(8 * GIB, own, 32 * GIB, 24 * GIB, true, true), Some(8 * GIB));
        assert_eq!(resolve_unlocked_stream_budget(30 * GIB, own, 32 * GIB, 24 * GIB, true, true), Some(16 * GIB));
        // An explicit target under the title's lowers categories instead.
        assert_eq!(resolve_unlocked_stream_budget(4 * GIB, own, arena, card, true, true), None);
        // A cap at or under the title's changes nothing.
        assert_eq!(resolve_unlocked_stream_budget(0, own, 8 * GIB, card, true, false), None);
        assert_eq!(resolve_unlocked_stream_budget(0, 0, arena, card, true, true), None);
    }

    #[test]
    fn mip_clamp_keeps_free_pages_in_i16() {
        assert_eq!(clamp_mip_job_free_bytes(0), 0);
        assert_eq!(clamp_mip_job_free_bytes(-65536), (-65536i64) as u64);
        assert_eq!(clamp_mip_job_free_bytes(0x1234_0000), 0x1234_0000);
        assert_eq!(clamp_mip_job_free_bytes(0x7FFF_FFFF), 0x7FFF_0000);
        assert_eq!(clamp_mip_job_free_bytes(9 << 30) >> 16, MIP_JOB_FREE_PAGES_MAX as u64);
        assert!(parse_stream_pool_12g(None));
        assert!(parse_stream_pool_12g(Some("1")));
        assert!(!parse_stream_pool_12g(Some("0")));
        assert!(!parse_stream_pool_12g(Some(" OFF ")));
    }

    #[test]
    fn unlocked_pool_decays_to_the_unlock_when_calm_and_to_the_title_under_pressure() {
        let (own, unlocked) = (6 * GIB, 9 * GIB);
        let target = 12 * GIB;
        assert_eq!(elastic_floor(unlocked, own, target, target), unlocked);
        assert_eq!(elastic_floor(unlocked, own, target + 1, target), own);
        // Not unlocked: the pressure floor is the base itself.
        assert_eq!(elastic_floor(own, own, target + 1, target), own);
        assert_eq!(elastic_floor(own, 0, target + 1, target), own);
        // Calm frames never take an unlocked budget under the unlock...
        let calm = elastic_next(unlocked, unlocked, 16 * GIB, GIB, 0, ELASTIC_CALM, target, 0, target);
        assert_eq!(calm, unlocked);
        // ...while a card past its target (post-spill recovery floor) steps it down.
        let base = elastic_floor(unlocked, own, target + GIB, target);
        let pressed = elastic_next(unlocked, base, 16 * GIB, GIB, 0, 0, target + GIB, 0, target);
        assert_eq!(pressed, unlocked - ELASTIC_STEP);
    }

    #[test]
    fn elastic_returns_large_surpluses_before_releasing_driving_headroom() {
        let step = ELASTIC_STEP;
        let next = |budget, calm, refused| {
            elastic_next(budget * step, step, 16 * step, step + 1, refused, calm, 0, 0, 16 * step)
        };
        assert_eq!(next(10, ELASTIC_SETTLE - 1, 0), 10 * step);
        assert_eq!(next(10, ELASTIC_SETTLE, 0), 9 * step);
        assert_eq!(next(6, ELASTIC_CALM - 1, 0), 6 * step);
        assert_eq!(next(6, ELASTIC_SETTLE, 1), 7 * step);
        assert_eq!(next(6, ELASTIC_CALM, 0), 5 * step);
    }

    #[test]
    fn elastic_shrink_rechecks_allocations_under_the_title_lock() {
        let base = ELASTIC_STEP;
        let raised = base * 2;
        let step = |used, budget| elastic_next(budget, base, raised, used, 0, ELASTIC_CALM, 0, 0, raised);
        with_map_pool(raised, 1, |t, _| {
            assert_eq!(step(t.used(), t.budget()), base);
            // A hand-out crosses the proposed budget before the updater gets the lock.
            t.set_used(base + PAGE as u64);
            assert_eq!(apply_elastic_step(t, step), None);
            assert_eq!(t.budget(), raised);
            assert!(t.allows(0));
            t.set_used(0);
            assert_eq!(apply_elastic_step(t, step), Some(base));
            assert_eq!(t.budget(), base);
        });
    }

    /// Wave 5L: after a spill `crate::cardmem` steps the elastic budget against
    /// its recovery floor (the target less the reserve) instead of the target.
    /// Back out of the garage the card sits under the target, where the
    /// budget a dense interior raised would otherwise hold for
    /// [`ELASTIC_CALM`] frames and regrow on the next refusal: against the
    /// floor it steps back to the pool's use at once and does not regrow.
    #[test]
    fn elastic_shrinks_promptly_to_the_use_against_the_recovery_floor() {
        let step = ELASTIC_STEP;
        let (base, most) = (2 * step, 8 * step);
        let (target, floor) = (20 * step, 18 * step);
        let card = 19 * step;
        let used = 3 * step + 1;
        let next = |budget, refused, calm, target| elastic_next(budget, base, most, used, refused, calm, card, 0, target);
        // Against the target: held while calm is short, and regrown on a refusal.
        assert_eq!(next(6 * step, 0, 0, target), 6 * step);
        assert_eq!(next(6 * step, 0, ELASTIC_CALM - 1, target), 6 * step);
        assert_eq!(next(6 * step, 1, 0, target), 7 * step);
        // Against the floor: a step back every frame, refusals or not, down
        // to the pool's use rounded up to a step, and never under the base.
        assert_eq!(next(6 * step, 0, 0, floor), 5 * step);
        assert_eq!(next(5 * step, 1, 0, floor), 4 * step);
        assert_eq!(next(4 * step, 1, 0, floor), 4 * step);
        assert_eq!(elastic_next(3 * step, base, most, 0, 0, 0, card, 0, floor), base);
        assert_eq!(elastic_next(base, base, most, 0, 1, 0, card, 0, floor), base);
        // Once the card is under the floor, a refusal may grow it again.
        assert_eq!(elastic_next(4 * step, base, most, used, 1, 0, floor - step, 0, floor), 5 * step);
    }

    #[test]
    fn elastic_shrinks_past_target_despite_refusals_and_stops_at_the_floor() {
        let step = ELASTIC_STEP;
        let base = 2 * step;
        let target = 10 * step;
        let next = |budget, used, card, room| elastic_next(budget, base, 6 * step, used, 1, 0, card, room, target);
        let used = base + 1;
        let raised = 5 * step;
        let over = target + 1;
        assert_eq!(next(raised, used, over, 0), 4 * step);
        assert_eq!(next(4 * step, used, over, 0), 3 * step);
        assert_eq!(next(3 * step, used, over, 0), 3 * step);
        assert_eq!(next(base, 0, over, 0), base);
        assert_eq!(next(raised, used, target, 0), raised);
        // Growth still takes precedence when a full step fits in reusable space.
        assert_eq!(next(raised, used, over, step), raised - step);
        let ceiling = next(raised, used, over, step + 1);
        assert_eq!(ceiling, raised + step);
        assert_eq!(next(ceiling, used, over, step + 1), ceiling);
        assert_eq!(next(ceiling, used, over, 0), raised);
    }

    #[test]
    fn the_elastic_budget_rises_for_a_scene_while_the_card_has_room_and_never_drops_under_the_use() {
        // (LarpCity PR #5691: the elastic budget.)
        const MB: u64 = 1 << 20;
        let (base, most) = (2400 * MB, 3968 * MB);
        let target = 4899 * MB;
        // Refused at the budget, the card with room: one step up a frame.
        assert_eq!(elastic_next(base, base, most, base, 500, 0, 2700 * MB, 0, target), base + ELASTIC_STEP);
        // The PC short of memory: none.
        assert_eq!(elastic_next(base, base, 0, base, 500, 0, 2700 * MB, 0, target), base);
        // Not past the title's own.
        assert_eq!(elastic_next(most, base, most, most, 500, 0, 2700 * MB, 0, target), most);
        // The card at its target: refused as before, no rise.
        assert_eq!(elastic_next(base, base, most, base, 500, 0, target, 0, target), base);
        // At its target with room in the texture heaps: that room counts.
        assert_eq!(elastic_next(base, base, most, base, 500, 0, target, 200 * MB, target), base + ELASTIC_STEP);
        // Less room than a step: no rise.
        assert_eq!(elastic_next(base, base, most, base, 500, 0, target, ELASTIC_STEP / 2, target), base);
        // Room never lowers it: calm or past the target it goes down as before.
        assert_eq!(elastic_next(3000 * MB, base, most, 1500 * MB, 0, 1, target + MB, 500 * MB, target), 3000 * MB - ELASTIC_STEP);
        // Calm: a step down a frame, toward the lowered budget.
        let raised = 3000 * MB;
        assert_eq!(elastic_next(raised, base, most, 1500 * MB, 0, ELASTIC_CALM, 4000 * MB, 0, target), raised - ELASTIC_STEP);
        // Never under the pool's use (rounded up to a step).
        assert_eq!(elastic_next(raised, base, most, 2990 * MB, 0, ELASTIC_CALM, 4000 * MB, 0, target), raised);
        // The card past its target lowers it without the calm, still not under the use.
        assert_eq!(elastic_next(raised, base, most, 2500 * MB, 0, 1, 5000 * MB, 0, target), raised - ELASTIC_STEP);
        // Not calm yet and the card with room: it stays.
        assert_eq!(elastic_next(raised, base, most, 1500 * MB, 0, 10, 4000 * MB, 0, target), raised);
        // At the lowered budget nothing goes lower.
        assert_eq!(elastic_next(base, base, most, 100 * MB, 0, ELASTIC_CALM, 6000 * MB, 0, target), base);
    }

    #[test]
    fn category_scaling_preserves_the_native_pool_for_required_loads() {
        const MIB: u64 = 1 << 20;
        with_map_pool(3977 * MIB, 2, |t, _| {
            // Captured from the Series S session that stalled at a 2500 MiB
            // total pool and recovered with only that total restored.
            let mut categories = [1029, 96, 100, 80, 100, 16, 8, 16, 1, 0].map(|mb| mb * MIB);
            let title = Title { categories: (&raw mut categories) as usize, ..*t.0 };
            // SAFETY: isolated live counters and category array, no workers.
            let changed = unsafe { scale_categories(&title, 2500 * MIB) }.unwrap();
            // The 41 MiB of the small categories are set aside first. The ratio of the rest is
            // 2459/3936, down to whole pages.
            assert_eq!(categories[..5], [10285, 959, 999, 799, 999].map(|pages| pages * PAGE as u64));
            assert_eq!(categories[5..], [16, 8, 16, 1, 0].map(|mb| mb * MIB));
            assert_eq!(changed[0], [1029 * MIB, categories[0]]);
            assert_eq!(t.budget(), 3977 * MIB);
            // The recovered session needed about 3799 MiB despite those
            // reduced category targets. Its required loads must still fit.
            assert!(t.allows(3799 * MIB));
        });
    }

    /// A GTX 1660 Super's, asked for and on its own.
    #[test]
    fn a_six_gb_card_keeps_its_small_categories_and_more_of_the_large_one() {
        const MIB: u64 = 1 << 20;
        let auto = auto_category_target(0, 5139 * MIB, 6 << 30, false);
        assert_eq!(auto, (5139 * MIB / 2) & !0xFFFF);
        for (target, large) in [(auto, 661), (2600 * MIB, 669)] {
            with_map_pool(3977 * MIB, 1, |t, _| {
                let mut categories = [1029, 96, 100, 80, 100, 16, 8, 16, 1, 0].map(|mb| mb * MIB);
                let title = Title { categories: (&raw mut categories) as usize, ..*t.0 };
                // SAFETY: isolated live counters and category array, no workers.
                unsafe { scale_categories(&title, target) }.unwrap();
                assert_eq!(categories[0] / MIB, large, "{target}");
                assert_eq!(categories[5..], [16, 8, 16, 1, 0].map(|mb| mb * MIB));
                assert_eq!(t.budget(), 3977 * MIB);
            });
        }
    }

    #[test]
    fn a_target_below_the_protected_sum_cannot_erase_categories() {
        const MIB: u64 = 1 << 20;
        with_map_pool(3977 * MIB, 1, |t, _| {
            let mut categories = [1029, 17, 16, 8, 1, 0, 0, 0, 0, 0].map(|mb| mb * MIB);
            let title = Title { categories: (&raw mut categories) as usize, ..*t.0 };
            // SAFETY: isolated live counters and category array, no workers.
            unsafe { scale_categories(&title, 20 * MIB) }.unwrap();
            assert_eq!(categories, [16, 16, 16, 8, 1, 0, 0, 0, 0, 0].map(|mb| mb * MIB));
        });
    }

    #[test]
    fn category_scaling_leaves_default_and_nonreducing_targets_alone() {
        const MIB: u64 = 1 << 20;
        for (native, target) in [
            (3977 * MIB, 0),
            (3977 * MIB, 3977 * MIB),
            (3977 * MIB, 6000 * MIB),
            (0, 2500 * MIB),
        ] {
            with_map_pool(native, 1, |t, _| {
                let original = [1029, 96, 100, 80, 100, 16, 8, 16, 1, 0].map(|mb| mb * MIB);
                let mut categories = original;
                let title = Title { categories: (&raw mut categories) as usize, ..*t.0 };
                // SAFETY: isolated live counters and category array.
                assert_eq!(unsafe { scale_categories(&title, target) }, None);
                assert_eq!(categories, original);
                assert_eq!(t.budget(), native);
            });
        }
    }

    #[test]
    fn map_reuses_both_small_page_classes_at_the_budget() {
        with_map_pool(2 * PAGE as u64, 4, |t, st| {
            let cpu = st.slots(t, 1, false, &mut Attempt::default()).unwrap();
            let gpu = st.slots(t, 1, true, &mut Attempt::default()).unwrap();
            assert_eq!(t.used(), t.budget());
            let mut map = resource_map(1, &[SLOT as u64, SLOT as u64]);
            // SAFETY: a live map with two chunks and an isolated pool.
            assert!(unsafe { alloc_map_locked(t, st, map.as_mut_ptr().cast()) });
            assert_eq!(map[3] as usize, cpu + SLOT);
            assert_eq!(map[6] as usize, gpu + SLOT);
            assert_eq!(t.used(), 2 * PAGE as u64);
        });
    }

    #[test]
    fn map_reserves_blocks_before_charging_small_pages() {
        with_map_pool(2 * PAGE as u64, 4, |t, st| {
            // One block and separate CPU/GPU small pages need three pages.
            let mut map = resource_map(2, &[PAGE as u64, SLOT as u64, SLOT as u64]);
            // SAFETY: a live map with three chunks and an isolated pool.
            assert!(!unsafe { alloc_map_locked(t, st, map.as_mut_ptr().cast()) });
            assert_eq!(t.used(), 0);
            assert!(st.blocks.is_empty());
            assert!(st.small.is_empty());
        });
        with_map_pool(3 * PAGE as u64, 4, |t, st| {
            let mut map = resource_map(2, &[PAGE as u64, SLOT as u64, SLOT as u64]);
            // SAFETY: the same map fits when all three pages can be charged.
            assert!(unsafe { alloc_map_locked(t, st, map.as_mut_ptr().cast()) });
            assert_eq!(t.used(), 3 * PAGE as u64);
            assert_eq!(st.blocks.len(), 1);
            assert_eq!(st.small.len(), 2);
        });
    }

    #[test]
    fn map_signals_pressure_when_separate_small_pages_exhaust_the_budget() {
        with_map_pool(PAGE as u64, 4, |t, st| {
            let mut map = resource_map(1, &[SLOT as u64, SLOT as u64]);
            // SAFETY: a live map with two chunks and an isolated pool.
            assert!(!unsafe { alloc_map_locked(t, st, map.as_mut_ptr().cast()) });
            assert_eq!(t.used(), 0);
            assert!(st.small.is_empty());
            // SAFETY: the fixture's live pressure byte.
            assert_eq!(unsafe { (t.0.starved as *const u8).read() }, 1);
        });
    }

    #[test]
    fn map_does_not_treat_fragmented_slots_as_a_free_page() {
        with_map_pool(PAGE as u64, 4, |t, st| {
            let live = st.slots(t, 15, false, &mut Attempt::default()).unwrap();
            let mut map = resource_map(1, &[2 * SLOT as u64]);
            // SAFETY: a live map with one chunk and an isolated pool.
            assert!(!unsafe { alloc_map_locked(t, st, map.as_mut_ptr().cast()) });
            assert_eq!(t.used(), PAGE as u64);
            assert_eq!(st.small[&st.page_of(live).unwrap()].used, 0x7fff);
        });
    }

    #[test]
    fn map_rollback_preserves_slots_owned_by_an_earlier_map() {
        with_map_pool(PAGE as u64, 4, |t, st| {
            let live = st.slots(t, 1, false, &mut Attempt::default()).unwrap();
            let mut map = resource_map(1, &[SLOT as u64, SLOT as u64]);
            // SAFETY: CPU slots fit, but the GPU chunk needs another page.
            assert!(!unsafe { alloc_map_locked(t, st, map.as_mut_ptr().cast()) });
            assert_eq!(t.used(), PAGE as u64);
            assert_eq!(st.small.len(), 1);
            assert_eq!(st.small[&st.page_of(live).unwrap()].used, 1);
        });
    }

    #[test]
    fn map_returns_reserved_block_budget_after_arena_exhaustion() {
        with_map_pool(4 * PAGE as u64, 2, |t, st| {
            let mut map = resource_map(1, &[PAGE as u64; 3]);
            // SAFETY: a live map with three chunks and an isolated pool.
            assert!(!unsafe { alloc_map_locked(t, st, map.as_mut_ptr().cast()) });
            assert_eq!(t.used(), 0);
            assert!(st.blocks.is_empty());
        });
    }

    fn assert_overflowing_map_refused_before_allocation(sizes: &[u64]) {
        with_map_pool(u64::MAX, 4, |t, st| {
            let mut map = resource_map(1, sizes);
            let before = map.clone();
            // SAFETY: a live map and isolated pool; rejected sizes must not
            // reach the arena allocator, even with an unrestricted budget.
            assert!(!unsafe { alloc_map_locked(t, st, map.as_mut_ptr().cast()) });
            assert_eq!(t.used(), 0);
            assert!(st.blocks.is_empty());
            assert!(st.small.is_empty());
            // SAFETY: the fixture's live pressure byte.
            assert_eq!(unsafe { (t.0.starved as *const u8).read() }, 1);
            assert_eq!(map, before, "even an earlier valid chunk must stay untouched");
        });
    }

    #[test]
    fn map_refuses_chunk_rounding_overflow_before_allocating() {
        for size in [u64::MAX, u64::MAX - 4095, u64::MAX - 0xFFFE] {
            assert_overflowing_map_refused_before_allocation(&[PAGE as u64, size]);
        }
    }

    #[test]
    fn map_refuses_block_reservation_sum_overflow_before_allocating() {
        // Each chunk can be rounded individually, but their sum cannot.
        assert_overflowing_map_refused_before_allocation(&[1 << 63, 1 << 63]);
        assert_overflowing_map_refused_before_allocation(&[
            PAGE as u64,
            u64::MAX - 0xFFFF,
        ]);
    }

    #[test]
    fn map_accepts_largest_roundable_size_before_checking_arena_capacity() {
        with_map_pool(u64::MAX, 2, |t, st| {
            let mut map = resource_map(1, &[u64::MAX - 0xFFFF]);
            let before = map.clone();
            // SAFETY: the size can be rounded and reserved without overflow;
            // the isolated two-page arena must refuse it for lack of room.
            assert!(!unsafe { alloc_map_locked(t, st, map.as_mut_ptr().cast()) });
            assert_eq!(t.used(), 0);
            assert!(st.blocks.is_empty());
            // SAFETY: the fixture's live pressure byte. This is an arena
            // capacity refusal, not an invalid budget estimate.
            assert_eq!(unsafe { (t.0.starved as *const u8).read() }, 0);
            assert_eq!(map, before);
        });
    }

    #[test]
    fn auto_category_target_only_lowers_small_cards_without_an_asked_budget() {
        const MIB: u64 = 1 << 20;
        assert_eq!(auto_category_target(2000 * MIB, 8 << 30, 8 << 30, false), 2000 * MIB);
        assert_eq!(auto_category_target(2000 * MIB, 16 << 30, 16 << 30, false), 2000 * MIB);
        // Under 7 GiB: a third.
        assert_eq!(auto_category_target(0, 6 << 30, 6 << 30, false), 3 << 30);
        assert_eq!(auto_category_target(0, 4 << 30, 6 << 30, false), 2 << 30);
        assert_eq!(auto_category_target(0, 8 << 30, 16 << 30, false), 0);
        assert_eq!(auto_category_target(0, 4 << 30, 16 << 30, false), 0);
        assert_eq!(auto_category_target(0, 10 << 30, 10 << 30, false), 0);
        assert_eq!(auto_category_target(0, 16 << 30, 16 << 30, false), 0);
        assert_eq!(auto_category_target(0, 0, 0, false), 0);
        assert_eq!(auto_category_target(0, 8 << 30, 0, false), 0);
    }

    #[test]
    fn auto_category_target_lifts_eight_to_ten_gb_cards_above_a_third() {
        const MIB: u64 = 1 << 20;
        const GIB: u64 = 1 << 30;
        // A whole 8 GB budget: 3/5 is past the 4000 MiB most.
        assert_eq!(auto_category_target(0, 8 * GIB, 8 * GIB, false), 4000 * MIB);
        assert_eq!(auto_category_target(0, 9 * GIB, 9 * GIB, false), 4000 * MIB);
        assert!(auto_category_target(0, 8 * GIB, 8 * GIB, false) > ((8 * GIB) / 3) & !0xFFFF);
        // A smaller process budget: 3/5 of it, rounded to 64 KiB.
        assert_eq!(auto_category_target(0, 6 * GIB, 8 * GIB, false), ((6 * GIB) * 3 / 5) & !0xFFFF);
        assert_eq!(auto_category_target(0, 4 * GIB, 8 * GIB, false), ((4 * GIB) * 3 / 5) & !0xFFFF);
        // Never under the floor (or half the budget), never over two thirds.
        for budget in [512 * MIB, GIB, 2 * GIB, 3 * GIB, 5 * GIB, 7 * GIB, 8 * GIB] {
            let got = auto_category_target(0, budget, 8 * GIB, false);
            assert!(got <= budget - budget.div_ceil(3), "{budget}: {got} over two thirds");
            assert!(got <= EIGHT_GB_AUTO_CEIL);
            assert!(got >= AUTO_FLOOR.min(budget / 2) & !0xFFFF, "{budget}: {got} under the floor");
            assert_eq!(got & 0xFFFF, 0);
        }
        // No process budget yet: nothing to scale to.
        assert_eq!(auto_category_target(0, 0, 8 * GIB, false), 0);
    }

    #[test]
    fn auto_category_target_on_nvidia_under_wine_is_a_third_at_most_3000_mb() {
        const MIB: u64 = 1 << 20;
        // An asked-for target still stands.
        assert_eq!(auto_category_target(5000 * MIB, 10 << 30, 12 << 30, true), 5000 * MIB);
        // Any card size: a third, at most 3000 MB.
        assert_eq!(auto_category_target(0, 10302 * MIB, 12 << 30, true), 3000 * MIB);
        assert_eq!(auto_category_target(0, 22 << 30, 24 << 30, true), 3000 * MIB);
        assert_eq!(auto_category_target(0, 7 << 30, 8 << 30, true), ((7 << 30) / 3) & !0xFFFF);
        assert_eq!(auto_category_target(0, 0, 0, true), 0);
    }

    static TEST_SERIAL: Mutex<()> = Mutex::new(());
    thread_local! {
        pub(super) static LAST_BLOCK_UNMAP: std::cell::Cell<Option<(usize, usize)>> = const { std::cell::Cell::new(None) };
        /// The ranges of the last [`super::Unmapped::finish`] on this thread,
        /// and whether the allocator's lock was free then.
        pub(super) static LAST_UNMAP_FINISH: std::cell::RefCell<Option<(Vec<(u64, u64)>, bool)>> = const { std::cell::RefCell::new(None) };
    }
    static TEST_TITLE_LOCK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    static TEST_READS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
    static TEST_WRITING: AtomicUsize = AtomicUsize::new(0);
    pub(super) static FAIL_DECOMMIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    static TEST_USED: AtomicU64 = AtomicU64::new(0);
    static TEST_BUDGET: AtomicU64 = AtomicU64::new(0);
    static TEST_STARVED: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
    static TEST_PEAK: AtomicU64 = AtomicU64::new(0);
    static TEST_CATEGORIES: [AtomicU64; CATEGORIES] = [const { AtomicU64::new(0) }; CATEGORIES];

    extern "system" fn test_lock(addr: usize) {
        let flag = unsafe { &*(addr as *const std::sync::atomic::AtomicBool) };
        while flag.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            std::hint::spin_loop();
        }
    }

    extern "system" fn test_unlock(addr: usize) {
        let flag = unsafe { &*(addr as *const std::sync::atomic::AtomicBool) };
        flag.store(false, Ordering::Release);
    }

    fn test_reads() -> std::sync::MutexGuard<'static, Vec<(usize, usize)>> {
        TEST_READS.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Ends one read, as the storage queue does whether it succeeded, failed
    /// or was dropped by a closed queue.
    fn end_read(read: (usize, usize)) {
        let mut reads = test_reads();
        let i = reads.iter().position(|&r| r == read).expect("a pending read");
        reads.remove(i);
    }

    struct TestArena {
        base: usize,
    }

    impl TestArena {
        fn open(pages: usize, budget: u64) -> Self {
            Self::open_keeping(true, pages, budget)
        }

        /// With `LARP_STREAM_KEEP_COMMIT` on or off.
        fn open_keeping(keep: bool, pages: usize, budget: u64) -> Self {
            use windows_sys::Win32::System::Memory::{MEM_RESERVE, PAGE_NOACCESS, VirtualAlloc};
            TEST_KEEP.store(keep, Relaxed);
            TEST_HEADROOM.store(8 << 30, Relaxed);
            TEST_TITLE_LOCK.store(false, Ordering::Release);
            TEST_USED.store(0, Relaxed);
            TEST_BUDGET.store(budget, Relaxed);
            TEST_STARVED.store(0, Relaxed);
            TEST_PEAK.store(0, Relaxed);
            install(
                Title {
                    lock: std::ptr::addr_of!(TEST_TITLE_LOCK) as usize,
                    lock_fn: (test_lock as extern "system" fn(usize)) as usize,
                    unlock_fn: (test_unlock as extern "system" fn(usize)) as usize,
                    used: TEST_USED.as_ptr() as usize,
                    budget: TEST_BUDGET.as_ptr() as usize,
                    starved: TEST_STARVED.as_ptr() as usize,
                    peak: TEST_PEAK.as_ptr() as usize,
                    categories: TEST_CATEGORIES[0].as_ptr() as usize,
                },
                |at, len| {
                    (at..at + len).contains(&TEST_WRITING.load(Relaxed))
                        || test_reads().iter().any(|&(a, n)| a < at + len && at < a + n)
                },
                None,
            );
            let len = pages * PAGE;
            let ptr = unsafe { VirtualAlloc(std::ptr::null(), len, MEM_RESERVE, PAGE_NOACCESS) };
            assert!(!ptr.is_null(), "VirtualAlloc reserve failed");
            let base = ptr as usize;
            open(base, len);
            Self { base }
        }
    }

    impl Drop for TestArena {
        fn drop(&mut self) {
            use windows_sys::Win32::System::Memory::{MEM_RELEASE, VirtualFree};
            FAIL_DECOMMIT.store(false, Relaxed);
            TEST_WRITING.store(0, Relaxed);
            test_reads().clear();
            clear_arena();
            TEST_HEADROOM.store(u64::MAX, Relaxed);
            TEST_KEEP.store(true, Relaxed);
            // SAFETY: clear_arena drained all batches before release.
            let ok = unsafe { VirtualFree(self.base as *mut _, 0, MEM_RELEASE) };
            assert_ne!(ok, 0, "VirtualFree release failed");
        }
    }

    const WAIT_READY_TIMEOUT: Duration = Duration::from_secs(5);

    impl RefusalKind {
        fn waiters(self) -> &'static AtomicUsize {
            match self {
                Self::Budget => &BUDGET_FREE.waiters[0],
                Self::CpuSlots(n) => &CPU_SLOT_FREE.waiters[Self::slot_index(n)],
                Self::GpuSlots(n) => &GPU_SLOT_FREE.waiters[Self::slot_index(n)],
            }
        }

        fn wait_lock(self) -> &'static Mutex<u64> {
            match self {
                Self::Budget => &BUDGET_FREE.wait.0,
                Self::CpuSlots(_) => &CPU_SLOT_FREE.wait.0,
                Self::GpuSlots(_) => &GPU_SLOT_FREE.wait.0,
            }
        }
    }

    struct ParkedWaiter {
        kind: RefusalKind,
        handle: Option<std::thread::JoinHandle<Duration>>,
    }

    impl ParkedWaiter {
        fn join(mut self) -> Duration {
            self.handle.take().expect("waiter already joined").join().expect("waiter thread should join")
        }
    }

    impl Drop for ParkedWaiter {
        fn drop(&mut self) {
            if let Some(handle) = self.handle.take() {
                match self.kind {
                    RefusalKind::Budget => BUDGET_FREE.notify_up_to(1),
                    RefusalKind::CpuSlots(_) => CPU_SLOT_FREE.notify_up_to(MAX_REUSABLE_SLOTS),
                    RefusalKind::GpuSlots(_) => GPU_SLOT_FREE.notify_up_to(MAX_REUSABLE_SLOTS),
                }
                let _ = handle.join();
            }
        }
    }

    fn spawn_parked_waiter(kind: RefusalKind, backoff: Duration) -> ParkedWaiter {
        let waiters_before = kind.waiters().load(Ordering::SeqCst);
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
        let handle = std::thread::spawn(move || {
            reset_refusal_spin();
            for _ in 0..REFUSAL_SPIN_THRESHOLD {
                backoff_refusal_with(kind, backoff);
            }
            let wait_start = std::time::Instant::now();
            backoff_refusal_with_hook(kind, backoff, move || {
                let _ = ready_tx.send(());
            });
            wait_start.elapsed()
        });
        let waiter = ParkedWaiter { kind, handle: Some(handle) };
        ready_rx
            .recv_timeout(WAIT_READY_TIMEOUT)
            .expect("waiter should reach condvar wait boundary before timeout");
        let _guard = kind.wait_lock().lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(
            kind.waiters().load(Ordering::SeqCst),
            waiters_before + 1,
            "waiter exited condvar wait before the test thread acquired the wait-boundary lock"
        );
        waiter
    }

    fn assert_all_waiters_zero() {
        assert_eq!(BUDGET_FREE.waiters[0].load(Ordering::SeqCst), 0);
        assert!(CPU_SLOT_FREE.waiters.iter().all(|w| w.load(Ordering::SeqCst) == 0));
        assert!(GPU_SLOT_FREE.waiters.iter().all(|w| w.load(Ordering::SeqCst) == 0));
    }

    fn single_virtual_map(size: u64) -> [u8; 40] {
        let mut map = [0u8; 40];
        map[0] = 1;
        map[1] = 0;
        map[32..40].copy_from_slice(&size.to_le_bytes());
        map
    }

    fn single_physical_map(size: u64) -> [u8; 40] {
        let mut map = [0u8; 40];
        map[0] = 0;
        map[1] = 1;
        map[32..40].copy_from_slice(&size.to_le_bytes());
        map
    }

    fn mixed_small_map(virtual_size: u64, physical_size: u64) -> [u8; 64] {
        let mut map = [0u8; 64];
        map[0] = 1;
        map[1] = 1;
        map[32..40].copy_from_slice(&virtual_size.to_le_bytes());
        map[56..64].copy_from_slice(&physical_size.to_le_bytes());
        map
    }

    fn map_dest(map: &[u8; 40]) -> usize {
        u64::from_le_bytes(map[24..32].try_into().expect("destination slice is 8 bytes")) as usize
    }

    #[test]
    fn warm_cap_scales_with_system_commit_headroom() {
        assert_eq!(warm_cap_for_headroom(None), WARM_CAP_NORMAL);
        assert_eq!(warm_cap_for_headroom(Some(16 << 30)), WARM_CAP_NORMAL);
        assert_eq!(warm_cap_for_headroom(Some(HEADROOM_LOW)), WARM_CAP_NORMAL);
        assert_eq!(warm_cap_for_headroom(Some(HEADROOM_LOW - 1)), WARM_CAP_LOW);
        assert_eq!(warm_cap_for_headroom(Some(HEADROOM_CRITICAL)), WARM_CAP_LOW);
        assert_eq!(warm_cap_for_headroom(Some(HEADROOM_CRITICAL - 1)), WARM_CAP_CRITICAL);
        assert_eq!(warm_cap_for_headroom(Some(0)), WARM_CAP_CRITICAL);
    }

    #[test]
    fn warm_pool_reuses_lifo_within_order_and_evicts_oldest_globally() {
        let mut pool = WarmPool::default();
        assert_eq!(pool.bytes, 0);
        pool.push(1, 0, 1);
        pool.push(2, 1, 2);
        pool.push(5, 0, 1);
        assert_eq!(pool.bytes, 4 * PAGE as u64);

        // LIFO within order 0 pops page 5 before page 1.
        assert_eq!(pool.pop_for(0, 1).map(|b| (b.page, b.committed)), Some((5, 1)));
        assert_eq!(pool.bytes, 3 * PAGE as u64);

        // New push at order 2 gets seq 3; global oldest is order 0 (page 1), then order 1 (page 2).
        pool.push(8, 2, 4);
        assert_eq!(pool.bytes, 7 * PAGE as u64);
        let mut pending = Vec::new();
        assert!(pool.evict_oldest(&mut pending));
        assert!(pool.evict_oldest(&mut pending));
        assert_eq!(
            pending.iter().map(|p| (p.page, p.order, p.committed)).collect::<Vec<_>>(),
            vec![(1, Some(0), 1), (2, Some(1), 2)]
        );
        assert_eq!(pool.bytes, 4 * PAGE as u64);

        pool.evict_over(0, &mut pending);
        assert_eq!(pool.bytes, 0);
        assert_eq!(pending.len(), 3);
    }

    #[test]
    fn warm_pool_reuses_real_arena_blocks_and_small_pages_without_commit_churn() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _arena = TestArena::open(8, 16 * PAGE as u64);

        let commits0 = FRAME[COMMITS].load(Relaxed);
        let decommits0 = FRAME[DECOMMITS].load(Relaxed);
        let hits0 = FRAME[WARM_HITS].load(Relaxed);
        let misses0 = FRAME[WARM_MISSES].load(Relaxed);
        let committed0 = COMMITTED.load(Relaxed);

        let mut map = resource_map(2, &[2 * PAGE as u64, SLOT as u64]);
        // SAFETY: valid test map header and chunk array.
        assert!(unsafe { alloc_map(map.as_mut_ptr().cast()) });
        let first_block = map[3];
        let first_small = map[6];
        assert_eq!(FRAME[WARM_MISSES].load(Relaxed), misses0 + 2);
        assert_eq!(FRAME[COMMITS].load(Relaxed), commits0 + 2);
        assert_eq!(COMMITTED.load(Relaxed), committed0 + 3 * PAGE as u64);

        // SAFETY: map holds the live allocations from above.
        unsafe { free_map(map.as_mut_ptr().cast()) };
        assert_eq!(FRAME[DECOMMITS].load(Relaxed), decommits0);
        assert_eq!(COMMITTED.load(Relaxed), committed0 + 3 * PAGE as u64);

        // Re-allocating must hit LIFO warm entries with zero commit/decommit syscalls.
        let mut map2 = resource_map(2, &[2 * PAGE as u64, SLOT as u64]);
        // SAFETY: valid test map.
        assert!(unsafe { alloc_map(map2.as_mut_ptr().cast()) });
        assert_eq!(map2[3], first_block);
        assert_eq!(map2[6], first_small);
        assert_eq!(FRAME[WARM_HITS].load(Relaxed), hits0 + 2);
        assert_eq!(FRAME[COMMITS].load(Relaxed), commits0 + 2);
        assert_eq!(FRAME[DECOMMITS].load(Relaxed), decommits0);

        // SAFETY: map2 is live.
        unsafe { free_map(map2.as_mut_ptr().cast()) };
    }

    #[test]
    fn warm_pool_handles_partial_tail_commit_and_shrinking_reuse() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _arena = TestArena::open_keeping(false, 8, 16 * PAGE as u64);

        let commits0 = FRAME[COMMITS].load(Relaxed);
        let decommits0 = FRAME[DECOMMITS].load(Relaxed);
        let hits0 = FRAME[WARM_HITS].load(Relaxed);
        let committed0 = COMMITTED.load(Relaxed);

        let mut grow_map = resource_map(1, &[3 * PAGE as u64]);
        // SAFETY: valid test map.
        assert!(unsafe { alloc_map(grow_map.as_mut_ptr().cast()) });
        let base_addr = grow_map[3];
        // SAFETY: live map.
        unsafe { free_map(grow_map.as_mut_ptr().cast()) };
        assert_eq!(COMMITTED.load(Relaxed), committed0 + 3 * PAGE as u64);

        // Growing from 3 pages to 4 pages in order 2 hits warm and commits only the 4th page.
        let mut full_map = resource_map(1, &[4 * PAGE as u64]);
        // SAFETY: valid test map.
        assert!(unsafe { alloc_map(full_map.as_mut_ptr().cast()) });
        assert_eq!(full_map[3], base_addr);
        assert_eq!(FRAME[WARM_HITS].load(Relaxed), hits0 + 1);
        assert_eq!(FRAME[COMMITS].load(Relaxed), commits0 + 2);
        assert_eq!(COMMITTED.load(Relaxed), committed0 + 4 * PAGE as u64);
        // SAFETY: live map.
        unsafe { free_map(full_map.as_mut_ptr().cast()) };

        // Shrinking from 4 pages back to 3 pages in order 2 hits warm and trims the 4th page.
        let mut shrink_map = resource_map(1, &[3 * PAGE as u64]);
        // SAFETY: valid test map.
        assert!(unsafe { alloc_map(shrink_map.as_mut_ptr().cast()) });
        assert_eq!(shrink_map[3], base_addr);
        assert_eq!(FRAME[WARM_HITS].load(Relaxed), hits0 + 2);
        assert_eq!(FRAME[DECOMMITS].load(Relaxed), decommits0 + 1);
        assert_eq!(COMMITTED.load(Relaxed), committed0 + 3 * PAGE as u64);

        // SAFETY: live map.
        unsafe { free_map(shrink_map.as_mut_ptr().cast()) };
        assert_eq!(state().as_ref().expect("open").counted, 0);
    }

    #[test]
    fn warm_pool_evicts_on_critical_headroom_and_drains_on_buddy_miss_and_drop() {
        // The four adjacent pages go back in one call, or in four.
        for (keep, calls) in [(true, 1), (false, 4)] {
            evict_and_drain(keep, calls);
        }
    }

    fn evict_and_drain(keep: bool, calls: u64) {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let arena = TestArena::open_keeping(keep, 4, 16 * PAGE as u64);
        let committed0 = COMMITTED.load(Relaxed);

        // Fragment all 4 pages with four 1-page warm entries.
        let mut four_ones = resource_map(4, &[PAGE as u64, PAGE as u64, PAGE as u64, PAGE as u64]);
        // SAFETY: valid test map.
        assert!(unsafe { alloc_map(four_ones.as_mut_ptr().cast()) });
        // SAFETY: live map.
        unsafe { free_map(four_ones.as_mut_ptr().cast()) };
        assert_eq!(state().as_ref().expect("open").warm.bytes, 4 * PAGE as u64);

        // Allocating one 4-page block (order 2) stages warm reclaim and retries without refusal.
        let decommits_before_drain = FRAME[DECOMMITS].load(Relaxed);
        let refused_room0 = FRAME[REFUSED_ROOM].load(Relaxed);
        let refused_total0 = REFUSED_FOR_SPACE.load(Relaxed);
        let mut whole = resource_map(1, &[4 * PAGE as u64]);
        // SAFETY: valid test map.
        assert!(unsafe { alloc_map(whole.as_mut_ptr().cast()) });
        assert_eq!(FRAME[DECOMMITS].load(Relaxed), decommits_before_drain + calls);
        assert_eq!(FRAME[REFUSED_ROOM].load(Relaxed), refused_room0);
        assert_eq!(REFUSED_FOR_SPACE.load(Relaxed), refused_total0);
        assert_eq!(state().as_ref().expect("open").warm.bytes, 0);

        // Under critical headroom (< 3 GiB), free_map stages deferred decommit outside locks.
        TEST_HEADROOM.store(HEADROOM_CRITICAL - 1, Relaxed);
        let decommits_before_crit = FRAME[DECOMMITS].load(Relaxed);
        // SAFETY: live map.
        unsafe { free_map(whole.as_mut_ptr().cast()) };
        assert_eq!(FRAME[DECOMMITS].load(Relaxed), decommits_before_crit + 1);
        assert_eq!(COMMITTED.load(Relaxed), committed0);

        // Re-warm under healthy headroom, then verify Drop decommits cleanly before MEM_RELEASE.
        TEST_HEADROOM.store(8 << 30, Relaxed);
        let mut rewarm = resource_map(1, &[2 * PAGE as u64]);
        // SAFETY: valid test map.
        assert!(unsafe { alloc_map(rewarm.as_mut_ptr().cast()) });
        // SAFETY: live map.
        unsafe { free_map(rewarm.as_mut_ptr().cast()) };
        assert_eq!(COMMITTED.load(Relaxed), committed0 + 2 * PAGE as u64);

        drop(arena);
        assert_eq!(COMMITTED.load(Relaxed), committed0);
    }

    /// `LARP_PAGER_BG_DECOMMIT` for the tests (off unless a test turns it
    /// on: the others count decommits right after the call).
    pub(super) static TEST_BG_DECOMMIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    /// Turns the background decommitter on while it lives; drains it and
    /// turns it off at the end, before the arena is dropped.
    struct BgOn;
    impl BgOn {
        fn new() -> Self {
            TEST_BG_DECOMMIT.store(true, Relaxed);
            Self
        }
    }
    impl Drop for BgOn {
        fn drop(&mut self) {
            flush_bg_decommits();
            TEST_BG_DECOMMIT.store(false, Relaxed);
        }
    }

    #[test]
    fn background_decommit_queue_is_bounded() {
        assert!(bg_admits(0, 0, BG_MOST_BYTES));
        assert!(!bg_admits(0, 0, BG_MOST_BYTES + 1));
        assert!(bg_admits(BG_MOST_BATCHES - 1, BG_MOST_BYTES - PAGE as u64, PAGE as u64));
        assert!(!bg_admits(BG_MOST_BATCHES, 0, PAGE as u64));
        assert!(!bg_admits(1, BG_MOST_BYTES, 1));
        assert!(!bg_admits(1, u64::MAX, 1));
    }

    #[test]
    fn background_decommit_gives_a_shrunk_tail_back_off_the_calling_thread() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _arena = TestArena::open_keeping(false, 8, 16 * PAGE as u64);
        let bg_on = BgOn::new();
        let committed0 = COMMITTED.load(Relaxed);
        let done0 = BG_DONE.load(Relaxed);
        let decommits0 = FRAME[DECOMMITS].load(Relaxed);

        let mut four = resource_map(1, &[4 * PAGE as u64]);
        // SAFETY: valid test map.
        assert!(unsafe { alloc_map(four.as_mut_ptr().cast()) });
        let at = four[3];
        // SAFETY: live map.
        unsafe { free_map(four.as_mut_ptr().cast()) };
        // A 3-page map reuses the warm block; its 4th page is decommitted
        // by the background thread.
        let mut three = resource_map(1, &[3 * PAGE as u64]);
        // SAFETY: valid test map.
        assert!(unsafe { alloc_map(three.as_mut_ptr().cast()) });
        assert_eq!(three[3], at);
        flush_bg_decommits();
        assert_eq!(BG_DONE.load(Relaxed), done0 + 1);
        assert_eq!(FRAME[DECOMMITS].load(Relaxed), decommits0 + 1);
        assert_eq!(COMMITTED.load(Relaxed), committed0 + 3 * PAGE as u64);
        assert_eq!(query_page_state(at as usize + 3 * PAGE), windows_sys::Win32::System::Memory::MEM_RESERVE);
        assert_eq!(BG_ITEMS.load(Relaxed), 0);
        {
            let g = state();
            let st = g.as_ref().expect("open");
            assert!(st.trimming.is_empty());
            assert!(st.pending_decommits.is_empty());
        }
        // SAFETY: live map.
        unsafe { free_map(three.as_mut_ptr().cast()) };
        drop(bg_on);
        assert_eq!(state().as_ref().expect("open").counted, 0);
    }

    #[test]
    fn background_decommit_stays_on_the_calling_thread_under_pressure() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _arena = TestArena::open(4, 16 * PAGE as u64);
        let bg_on = BgOn::new();
        let committed0 = COMMITTED.load(Relaxed);
        let inline0 = BG_INLINE.load(Relaxed);
        let done0 = BG_DONE.load(Relaxed);
        let mut two = resource_map(1, &[2 * PAGE as u64]);
        // SAFETY: valid test map.
        assert!(unsafe { alloc_map(two.as_mut_ptr().cast()) });
        // Low commit headroom: the release decommits before it returns.
        TEST_HEADROOM.store(HEADROOM_CRITICAL - 1, Relaxed);
        assert!(decommit_urgent());
        let decommits0 = FRAME[DECOMMITS].load(Relaxed);
        // SAFETY: live map.
        unsafe { free_map(two.as_mut_ptr().cast()) };
        assert_eq!(FRAME[DECOMMITS].load(Relaxed), decommits0 + 1);
        assert_eq!(COMMITTED.load(Relaxed), committed0);
        assert_eq!(BG_INLINE.load(Relaxed), inline0 + 1);
        assert_eq!(BG_DONE.load(Relaxed), done0);
        TEST_HEADROOM.store(8 << 30, Relaxed);
        assert!(!decommit_urgent());
        drop(bg_on);
    }

    #[test]
    fn background_decommit_never_refuses_a_map_that_reclaim_would_serve() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let arena = TestArena::open(4, 16 * PAGE as u64);
        let bg_on = BgOn::new();
        let committed0 = COMMITTED.load(Relaxed);
        // Fragment all 4 pages with four 1-page warm entries.
        let mut four_ones = resource_map(4, &[PAGE as u64, PAGE as u64, PAGE as u64, PAGE as u64]);
        // SAFETY: valid test map.
        assert!(unsafe { alloc_map(four_ones.as_mut_ptr().cast()) });
        // SAFETY: live map.
        unsafe { free_map(four_ones.as_mut_ptr().cast()) };
        // Every page leaves the warm pool for the decommitter: with the warm
        // pool and the pending list empty, only what the decommitter holds
        // (`BG_ITEMS`) tells the map below to wait for it and retry, if
        // the decommitter has not given the pages back yet.
        assert!(bg_worker());
        {
            let mut g = state();
            let st = g.as_mut().expect("open");
            st.warm.evict_over(0, &mut st.pending_decommits);
            assert_eq!(st.pending_decommits.len(), 4);
            let batch = st.take_pending();
            assert_eq!(st.warm.bytes, 0);
            drop(g);
            decommit_off_thread(batch, false);
        }
        let refused0 = REFUSED_FOR_SPACE.load(Relaxed);
        let mut whole = resource_map(1, &[4 * PAGE as u64]);
        // SAFETY: valid test map.
        assert!(unsafe { alloc_map(whole.as_mut_ptr().cast()) });
        assert_eq!(REFUSED_FOR_SPACE.load(Relaxed), refused0);
        assert_eq!(BG_ITEMS.load(Relaxed), 0);
        assert_eq!(COMMITTED.load(Relaxed), committed0 + 4 * PAGE as u64);
        // SAFETY: live map.
        unsafe { free_map(whole.as_mut_ptr().cast()) };
        drop(bg_on);
        drop(arena);
        assert_eq!(COMMITTED.load(Relaxed), committed0);
    }

    #[test]
    fn closing_the_arena_waits_for_queued_background_decommits() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let arena = TestArena::open(4, 16 * PAGE as u64);
        let bg_on = BgOn::new();
        let committed0 = COMMITTED.load(Relaxed);
        let mut two = resource_map(1, &[2 * PAGE as u64]);
        // SAFETY: valid test map.
        assert!(unsafe { alloc_map(two.as_mut_ptr().cast()) });
        // SAFETY: live map.
        unsafe { free_map(two.as_mut_ptr().cast()) };
        {
            let mut g = state();
            let st = g.as_mut().expect("open");
            st.warm.evict_over(0, &mut st.pending_decommits);
            let batch = st.take_pending();
            drop(g);
            decommit_off_thread(batch, false);
        }
        // The arena's close (MEM_RELEASE after it) waits for the batch.
        drop(arena);
        assert_eq!(ACTIVE_DECOMMITS.load(Ordering::Acquire), 0);
        assert_eq!(BG_ITEMS.load(Ordering::Acquire), 0);
        assert_eq!(COMMITTED.load(Relaxed), committed0);
        drop(bg_on);
    }

    fn query_page_state(addr: usize) -> u32 {
        use windows_sys::Win32::System::Memory::{
            MEMORY_BASIC_INFORMATION, VirtualQuery,
        };
        let mut mbi = std::mem::MaybeUninit::<MEMORY_BASIC_INFORMATION>::uninit();
        // SAFETY: `mbi` is writable for `size_of::<MEMORY_BASIC_INFORMATION>()`.
        let queried = unsafe {
            VirtualQuery(
                addr as *const _,
                mbi.as_mut_ptr(),
                std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };
        assert_ne!(queried, 0, "VirtualQuery failed");
        // SAFETY: initialized by `VirtualQuery`.
        unsafe { mbi.assume_init() }.State
    }

    #[test]
    fn shrinking_reuse_rollback_absorbs_pending_tail_and_success_trims_outside_locks() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE};

        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _arena = TestArena::open_keeping(false, 8, 16 * PAGE as u64);
        let committed0 = COMMITTED.load(Relaxed);

        let mut four = resource_map(1, &[4 * PAGE as u64]);
        // SAFETY: valid test map.
        assert!(unsafe { alloc_map(four.as_mut_ptr().cast()) });
        let base_addr = four[3] as usize;
        // SAFETY: live map.
        unsafe { free_map(four.as_mut_ptr().cast()) };

        // Map fails on second chunk after chunk 0 shrinks 4->3; rollback must absorb the tail.
        let decommits0 = FRAME[DECOMMITS].load(Relaxed);
        let mut fail_after_shrink = resource_map(2, &[3 * PAGE as u64, 10 * PAGE as u64]);
        // SAFETY: valid test map.
        assert!(!unsafe { alloc_map(fail_after_shrink.as_mut_ptr().cast()) });
        assert_eq!(FRAME[DECOMMITS].load(Relaxed), decommits0);
        assert_eq!(COMMITTED.load(Relaxed), committed0 + 4 * PAGE as u64);
        assert_eq!(state().as_ref().expect("open").warm.bytes, 4 * PAGE as u64);

        // Successful shrinking reuse trims the 4th page outside locks before returning.
        let mut three = resource_map(1, &[3 * PAGE as u64]);
        // SAFETY: valid test map.
        assert!(unsafe { alloc_map(three.as_mut_ptr().cast()) });
        assert_eq!(three[3] as usize, base_addr);
        assert_eq!(FRAME[DECOMMITS].load(Relaxed), decommits0 + 1);
        assert_eq!(COMMITTED.load(Relaxed), committed0 + 3 * PAGE as u64);
        for p in 0..3 {
            assert_eq!(query_page_state(base_addr + p * PAGE), MEM_COMMIT);
        }
        assert_eq!(query_page_state(base_addr + 3 * PAGE), MEM_RESERVE);

        // SAFETY: live map.
        unsafe { free_map(three.as_mut_ptr().cast()) };
    }

    #[test]
    fn storage_destination_stays_committed_and_unavailable_until_write_finishes() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE};
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let arena = TestArena::open(1, PAGE as u64);
        TEST_HEADROOM.store(0, Relaxed);
        let mut map = single_virtual_map(SLOT as u64);
        assert!(unsafe { alloc_map(map.as_mut_ptr()) });
        TEST_WRITING.store(arena.base + SLOT - 1, Relaxed);
        unsafe { free_map(map.as_mut_ptr()) };
        reclaim_kept();
        assert!(!unsafe { alloc_map(map.as_mut_ptr()) });
        assert_eq!(query_page_state(arena.base), MEM_COMMIT);
        assert_eq!(TEST_USED.load(Relaxed), 0);
        TEST_WRITING.store(0, Relaxed);
        assert!(unsafe { alloc_map(map.as_mut_ptr()) });
        assert_eq!(map_dest(&map), arena.base);
        unsafe { free_map(map.as_mut_ptr()) };
        assert_eq!(query_page_state(arena.base), MEM_RESERVE);
    }

    #[test]
    fn publication_keeps_window_and_whole_page_lengths_with_their_base() {
        let publication = ArenaPublication::new();
        let start = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                start.wait();
                for _ in 0..10_000 {
                    publication.publish(PAGE, PAGE + 1);
                    publication.publish(0, 0);
                    publication.publish(4 * PAGE, 2 * PAGE + 3);
                }
            });
            start.wait();
            for _ in 0..10_000 {
                assert!([(0, 0), (PAGE, PAGE + 1), (4 * PAGE, 2 * PAGE + 3)].contains(&publication.window()));
                assert!([(0, 0), (PAGE, PAGE), (4 * PAGE, 2 * PAGE)].contains(&publication.arena()));
            }
        });
        assert_eq!(publication.window(), (4 * PAGE, 2 * PAGE + 3));
        assert_eq!(publication.arena(), (4 * PAGE, 2 * PAGE));
    }

    #[test]
    fn reopening_same_base_preserves_a_storage_destination() {
        use windows_sys::Win32::System::Memory::MEM_COMMIT;
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let arena = TestArena::open(2, 2 * PAGE as u64);
        let committed0 = COMMITTED.load(Relaxed);
        let mut first = single_virtual_map(PAGE as u64);
        assert!(unsafe { alloc_map(first.as_mut_ptr()) });
        TEST_WRITING.store(arena.base + SLOT, Relaxed);
        unsafe { free_map(first.as_mut_ptr()) };

        open(arena.base, 2 * PAGE);
        let mut second = single_virtual_map(PAGE as u64);
        assert!(unsafe { alloc_map(second.as_mut_ptr()) });
        assert_eq!(map_dest(&second), arena.base + PAGE);
        assert!(!unsafe { alloc_map(first.as_mut_ptr()) });
        assert_eq!(query_page_state(arena.base), MEM_COMMIT);
        TEST_WRITING.store(0, Relaxed);
        assert!(unsafe { alloc_map(first.as_mut_ptr()) });
        assert_eq!(map_dest(&first), arena.base);
        assert_eq!(COMMITTED.load(Relaxed), committed0 + 2 * PAGE as u64);
        unsafe {
            free_map(first.as_mut_ptr());
            free_map(second.as_mut_ptr());
        }
        drop(arena);
        assert_eq!(COMMITTED.load(Relaxed), committed0);
    }

    #[test]
    fn shifted_reopen_after_clear_keeps_only_overlapping_storage_pages() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let arena = TestArena::open(4, 4 * PAGE as u64);
        let committed0 = COMMITTED.load(Relaxed);
        let mut block = single_virtual_map(4 * PAGE as u64);
        assert!(unsafe { alloc_map(block.as_mut_ptr()) });
        TEST_WRITING.store(arena.base + 2 * PAGE + SLOT, Relaxed);
        unsafe { free_map(block.as_mut_ptr()) };
        clear_arena();
        open(arena.base + PAGE, 2 * PAGE);
        reclaim_kept();
        assert_eq!(COMMITTED.load(Relaxed), committed0 + 3 * PAGE as u64);
        let mut one = single_virtual_map(PAGE as u64);
        assert!(unsafe { alloc_map(one.as_mut_ptr()) });
        assert_eq!(map_dest(&one), arena.base + PAGE);
        let mut other = single_virtual_map(PAGE as u64);
        assert!(!unsafe { alloc_map(other.as_mut_ptr()) });
        unsafe { free_map(one.as_mut_ptr()) };

        open(arena.base, 4 * PAGE);
        assert!(!unsafe { alloc_map(block.as_mut_ptr()) });
        TEST_WRITING.store(0, Relaxed);
        assert!(unsafe { alloc_map(block.as_mut_ptr()) });
        assert_eq!(COMMITTED.load(Relaxed), committed0 + 4 * PAGE as u64);
        unsafe { free_map(block.as_mut_ptr()) };
        drop(arena);
        assert_eq!(COMMITTED.load(Relaxed), committed0);
    }

    #[test]
    fn kept_pool_grows_only_with_spare_commit_and_physical_memory() {
        const GB: u64 = 1 << 30;
        let warm_cap_for = |keep, headroom| warm_cap_for(keep, Some(32 * GB), headroom);
        // Switched off, physical memory and a large page file change nothing.
        for (commit, physical, cap) in [
            (40, 30, WARM_CAP_NORMAL), (6, 1, WARM_CAP_NORMAL), (5, 30, WARM_CAP_LOW), (2, 30, WARM_CAP_CRITICAL),
        ] {
            assert_eq!(warm_cap_for(false, Some((commit * GB, physical * GB))), cap);
        }
        // Without 8 GB to spare the caps stay the same, page file or not.
        for (commit, physical, cap) in [
            (40, 8, WARM_CAP_NORMAL), (40, 2, WARM_CAP_NORMAL), (8, 30, WARM_CAP_NORMAL), (5, 5, WARM_CAP_LOW),
            (5, 30, WARM_CAP_LOW), (2, 30, WARM_CAP_CRITICAL),
        ] {
            assert_eq!(warm_cap_for(true, Some((commit * GB, physical * GB))), cap, "{commit} {physical}");
        }
        assert_eq!(warm_cap_for(true, None), WARM_CAP_NORMAL);
        // A quarter of what both have to spare, whole pages, up to the most.
        assert_eq!(warm_cap_for(true, Some((40 * GB, 10 * GB))), GB);
        assert_eq!(warm_cap_for(true, Some((10 * GB, 40 * GB))), GB);
        assert_eq!(warm_cap_for(true, Some((10 * GB + 5, 40 * GB))) % PAGE as u64, 0);
        assert_eq!(warm_cap_for(true, Some((90 * GB, 80 * GB))), WARM_CAP_KEEP);
    }

    #[test]
    fn hosts_up_to_16_gib_never_keep_more_than_before_however_much_is_free() {
        const GB: u64 = 1 << 30;
        let expanded = warm_cap_for(true, Some(16 * GB + 1), Some((40 * GB, 10 * GB)));
        assert_eq!(expanded, GB);
        for installed in [None, Some(0), Some(8 * GB), Some(16 * GB - 1), Some(16 * GB)] {
            for (commit, physical) in [(40, 16), (40, 10), (16, 12), (6, 6), (5, 5), (3, 10), (2, 16), (0, 0)] {
                let headroom = Some((commit * GB, physical * GB));
                let before = warm_cap_for(false, installed, headroom);
                assert!([WARM_CAP_NORMAL, WARM_CAP_LOW, WARM_CAP_CRITICAL].contains(&before));
                assert_eq!(warm_cap_for(true, installed, headroom), before, "{installed:?} {commit} {physical}");
            }
            assert_eq!(warm_cap_for(true, installed, None), WARM_CAP_NORMAL);
        }
        // Just over it the pool still needs the headroom.
        assert_eq!(warm_cap_for(true, Some(16 * GB + 1), Some((40 * GB, 8 * GB))), WARM_CAP_NORMAL);
        assert_eq!(warm_cap_for(false, Some(64 * GB), Some((90 * GB, 50 * GB))), WARM_CAP_NORMAL);
        assert!(installed_memory().is_some_and(|bytes| bytes > 0));
    }

    #[test]
    fn best_fit_prefers_the_shortest_cover_then_the_longest_prefix() {
        let mut pool = WarmPool::default();
        for (page, committed) in [(0, 8), (8, 6), (16, 5), (24, 6)] {
            pool.push(page, 3, committed);
        }
        let mut take = |needed| pool.pop_fitting(3, needed).map(|b| (b.page, b.committed));
        assert_eq!(take(6), Some((24, 6)), "the newest exact fit");
        assert_eq!(take(6), Some((8, 6)));
        assert_eq!(take(7), Some((0, 8)));
        assert_eq!(take(7), Some((16, 5)), "the least to commit");
        assert_eq!(take(5), None);
        assert_eq!(pool.bytes, 0);
        // An older exact fit past the scan is not looked for.
        pool.push(0, 3, 5);
        for i in 1..=FIT_SCAN as u32 {
            pool.push(8 * i, 3, 8);
        }
        assert_eq!(pool.pop_fitting(3, 5).map(|b| b.page), Some(8 * FIT_SCAN as u32));
    }

    #[test]
    fn recycled_blocks_of_changing_length_make_no_system_calls_only_while_kept() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        const ROUNDS: u64 = 32;
        for (keep, calls) in [(true, 0), (false, ROUNDS)] {
            let arena = TestArena::open_keeping(keep, 4, 4 * PAGE as u64);
            let committed0 = COMMITTED.load(Relaxed);
            let mut four = single_virtual_map(4 * PAGE as u64);
            let mut three = single_virtual_map(3 * PAGE as u64);
            // SAFETY: single-chunk maps in the test arena, written while live.
            unsafe {
                assert!(alloc_map(four.as_mut_ptr()));
                free_map(four.as_mut_ptr());
                let before = [COMMITS, DECOMMITS].map(|i| FRAME[i].load(Relaxed));
                for _ in 0..ROUNDS {
                    assert!(alloc_map(three.as_mut_ptr()));
                    assert_eq!(map_dest(&three), arena.base);
                    // The title pays for its chunk, kept tail or not.
                    assert_eq!(TEST_USED.load(Relaxed), 3 * PAGE as u64);
                    let pages = if keep { 4 } else { 3 };
                    assert_eq!(COMMITTED.load(Relaxed), committed0 + pages * PAGE as u64);
                    free_map(three.as_mut_ptr());
                    assert!(alloc_map(four.as_mut_ptr()));
                    assert_eq!(map_dest(&four), arena.base);
                    std::ptr::write_bytes(arena.base as *mut u8, 0x5a, 4 * PAGE);
                    free_map(four.as_mut_ptr());
                }
                let after = [COMMITS, DECOMMITS].map(|i| FRAME[i].load(Relaxed));
                assert_eq!([after[0] - before[0], after[1] - before[1]], [calls; 2], "keep {keep}");
            }
            assert_eq!(state().as_ref().unwrap().tail_bytes, 0);
            assert_eq!(TEST_USED.load(Relaxed), 0);
            drop(arena);
            assert_eq!(COMMITTED.load(Relaxed), committed0);
        }
    }

    #[test]
    fn pressure_gives_back_kept_tails_and_blocks_but_never_the_live_prefix() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE};
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for sweep in [false, true] {
            let arena = TestArena::open(16, 16 * PAGE as u64);
            let committed0 = COMMITTED.load(Relaxed);
            let mut four = single_virtual_map(4 * PAGE as u64);
            let mut three = single_virtual_map(3 * PAGE as u64);
            let mut idle = single_virtual_map(2 * PAGE as u64);
            let mut slot = single_virtual_map(1);
            // SAFETY: single-chunk maps in the test arena.
            unsafe {
                assert!(alloc_map(four.as_mut_ptr()));
                free_map(four.as_mut_ptr());
                assert!(alloc_map(three.as_mut_ptr()));
                assert!(alloc_map(idle.as_mut_ptr()));
                free_map(idle.as_mut_ptr());
            }
            let tail = map_dest(&three) + 3 * PAGE;
            assert_eq!(query_page_state(tail), MEM_COMMIT);
            assert_eq!(COMMITTED.load(Relaxed), committed0 + 6 * PAGE as u64);
            TEST_HEADROOM.store(HEADROOM_CRITICAL - 1, Relaxed);
            let live = if sweep {
                // The once-a-second sweep under low memory.
                reclaim_kept();
                3
            } else {
                // The next hand-out, before anything is freed.
                assert!(unsafe { alloc_map(slot.as_mut_ptr()) });
                4
            };
            {
                let g = state();
                let st = g.as_ref().unwrap();
                assert_eq!((st.warm.bytes, st.tail_bytes, st.pending_decommits.len()), (0, 0, 0));
            }
            assert_eq!(query_page_state(tail), MEM_RESERVE);
            assert_eq!(query_page_state(map_dest(&idle)), MEM_RESERVE);
            for page in 0..3 {
                assert_eq!(query_page_state(map_dest(&three) + page * PAGE), MEM_COMMIT);
            }
            assert_eq!(COMMITTED.load(Relaxed), committed0 + live * PAGE as u64);
            // SAFETY: live maps of the test arena.
            unsafe {
                free_map(three.as_mut_ptr());
                if !sweep {
                    free_map(slot.as_mut_ptr());
                }
                assert!(alloc_map(four.as_mut_ptr()));
                free_map(four.as_mut_ptr());
            }
            assert_eq!(COMMITTED.load(Relaxed), committed0);
            drop(arena);
        }
    }

    #[test]
    fn a_tail_freed_during_its_pressure_trim_waits_for_it() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let arena = TestArena::open(4, 4 * PAGE as u64);
        let committed0 = COMMITTED.load(Relaxed);
        let mut four = single_virtual_map(4 * PAGE as u64);
        let mut three = single_virtual_map(3 * PAGE as u64);
        for fail in [false, true] {
            // SAFETY: single-chunk maps in the test arena.
            unsafe {
                assert!(alloc_map(four.as_mut_ptr()));
                free_map(four.as_mut_ptr());
                assert!(alloc_map(three.as_mut_ptr()));
                let batch = {
                    let mut g = state();
                    let st = g.as_mut().unwrap();
                    assert_eq!(st.tail_bytes, PAGE as u64);
                    st.trim_tails(0, usize::MAX);
                    st.take_pending()
                };
                free_map(three.as_mut_ptr());
                assert!(!alloc_map(four.as_mut_ptr()), "the tail is still being given back");
                FAIL_DECOMMIT.store(fail, Relaxed);
                finish_decommits(batch);
                assert_eq!(COMMITTED.load(Relaxed), committed0 + if fail { 4 } else { 3 } * PAGE as u64);
                assert!(alloc_map(four.as_mut_ptr()));
                assert_eq!(map_dest(&four), arena.base);
                free_map(four.as_mut_ptr());
            }
        }
        drop(arena);
        assert_eq!(COMMITTED.load(Relaxed), committed0);
    }

    #[test]
    fn teardown_waits_for_a_trim_in_flight_and_leaves_its_tail_to_it() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE};
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for fail in [false, true] {
            let arena = TestArena::open(8, 8 * PAGE as u64);
            let base = arena.base;
            let committed0 = COMMITTED.load(Relaxed);
            let mut four = single_virtual_map(4 * PAGE as u64);
            let mut three = single_virtual_map(3 * PAGE as u64);
            let mut beside = four;
            // SAFETY: single-chunk maps in the test arena.
            let batch = unsafe {
                assert!(alloc_map(four.as_mut_ptr()));
                assert!(alloc_map(beside.as_mut_ptr()));
                free_map(four.as_mut_ptr());
                assert!(alloc_map(three.as_mut_ptr()));
                assert_eq!((map_dest(&three), map_dest(&beside)), (base, base + 4 * PAGE));
                let batch = {
                    let mut g = state();
                    let st = g.as_mut().unwrap();
                    st.trim_tails(0, usize::MAX);
                    st.take_pending().unwrap()
                };
                // The prefix waits for its tail, beside a warm block that
                // would make one run with the whole of the first.
                free_map(three.as_mut_ptr());
                free_map(beside.as_mut_ptr());
                batch
            };
            assert_eq!(state().as_ref().unwrap().trimming.len(), 1);
            let decommits = FRAME[DECOMMITS].load(Relaxed);
            let worker = std::thread::spawn(clear_arena);
            let deadline = std::time::Instant::now() + WAIT_READY_TIMEOUT;
            while state().is_some() {
                assert!(std::time::Instant::now() < deadline);
                std::thread::yield_now();
            }
            // Nothing goes back while the other thread owns the tail.
            assert!(!worker.is_finished());
            assert_eq!(FRAME[DECOMMITS].load(Relaxed), decommits);
            for page in 0..8 {
                assert_eq!(query_page_state(base + page * PAGE), MEM_COMMIT);
            }
            FAIL_DECOMMIT.store(fail, Relaxed);
            finish_decommits(Some(batch));
            worker.join().unwrap();

            let tail = base + 3 * PAGE;
            let left = if fail { MEM_COMMIT } else { MEM_RESERVE };
            for page in 0..8 {
                let expected = if page == 3 { left } else { MEM_RESERVE };
                assert_eq!(query_page_state(base + page * PAGE), expected, "page {page}, fail {fail}");
            }
            assert_eq!(RETIRED_PAGES.lock().unwrap().contains(&tail), fail);
            assert_eq!(COMMITTED.load(Relaxed), committed0 + u64::from(fail) * PAGE as u64);
            // An arena opened there takes a tail left committed over.
            open(base, 8 * PAGE);
            // SAFETY: as above.
            unsafe {
                assert!(alloc_map(four.as_mut_ptr()));
                assert!(alloc_map(beside.as_mut_ptr()));
                assert_eq!(COMMITTED.load(Relaxed), committed0 + 8 * PAGE as u64);
                free_map(four.as_mut_ptr());
                free_map(beside.as_mut_ptr());
            }
            drop(arena);
            assert_eq!(COMMITTED.load(Relaxed), committed0);
            assert!(!RETIRED_PAGES.lock().unwrap().contains(&tail));
        }
    }

    #[test]
    fn kept_tails_stay_within_their_share_of_the_cap() {
        with_map_pool(64 * PAGE as u64, 64, |t, st| {
            st.warm_cap = 32 * PAGE as u64;
            let mut full: Vec<_> = (0..8).map(|_| resource_map(1, &[4 * PAGE as u64])).collect();
            // SAFETY: live single-chunk maps in an isolated pool.
            unsafe {
                for map in &mut full {
                    assert!(alloc_map_locked(t, st, map.as_mut_ptr().cast()));
                }
                for map in &full {
                    st.unblock(map[3] as usize, 4 * PAGE as u64, Kind::Cpu, "a test").unwrap();
                    t.release_used(4 * PAGE as u64);
                }
                for _ in 0..8 {
                    assert!(alloc_map_locked(t, st, resource_map(1, &[3 * PAGE as u64]).as_mut_ptr().cast()));
                }
            }
            // The share holds all eight tails, and none of them once it halves.
            assert_eq!(st.tail_bytes, 8 * PAGE as u64);
            assert!(st.pending_decommits.is_empty());
            st.enforce_cap(16 * PAGE as u64);
            assert_eq!(st.tail_bytes, 4 * PAGE as u64);
            assert_eq!(st.pending_decommits.len(), 4);
            assert!(st.pending_decommits.iter().all(|p| p.order.is_none() && p.committed == 1));
        });
    }

    #[test]
    fn a_full_arena_gives_back_only_the_blocks_in_the_way() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for (keep, warm) in [(true, 5), (false, 0)] {
            let _arena = TestArena::open_keeping(keep, 8, 8 * PAGE as u64);
            let mut ones: Vec<_> = (0..8).map(|_| single_virtual_map(PAGE as u64)).collect();
            let mut two = single_virtual_map(2 * PAGE as u64);
            // SAFETY: single-chunk maps in the test arena.
            unsafe {
                for map in &mut ones {
                    assert!(alloc_map(map.as_mut_ptr()));
                }
                // Page 0 stays live, so its neighbour cannot make room.
                for map in &mut ones[1..] {
                    free_map(map.as_mut_ptr());
                }
                let refused = REFUSED_FOR_SPACE.load(Relaxed);
                let decommits = FRAME[DECOMMITS].load(Relaxed);
                assert!(alloc_map(two.as_mut_ptr()));
                assert_eq!(REFUSED_FOR_SPACE.load(Relaxed), refused);
                assert_eq!(FRAME[DECOMMITS].load(Relaxed) - decommits, if keep { 1 } else { 7 });
                assert_eq!(state().as_ref().unwrap().warm.bytes, warm * PAGE as u64);
                free_map(two.as_mut_ptr());
                free_map(ones[0].as_mut_ptr());
            }
        }
    }

    #[test]
    fn room_is_made_around_live_blocks_and_beside_free_pages() {
        with_map_pool(64 * PAGE as u64, 16, |_, st| {
            // Window 0..4 holds a live page, 4..8 is warm with more committed,
            // 8..12 is warm and free, and 12..16 is free.
            let live = st.buddy.take(0).unwrap();
            assert_eq!(live, 0);
            st.buddy = Buddy::new(16, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9].into_iter());
            st.warm.push(2, 1, 2);
            st.warm.push(4, 2, 3);
            st.warm.push(8, 1, 1);
            assert!(st.reclaim_window(2));
            let pending: Vec<_> = st.pending_decommits.drain(..).map(|p| (p.page, p.order, p.committed)).collect();
            assert_eq!(pending, [(8, Some(1), 1)]);
            assert_eq!(st.warm.bytes, 5 * PAGE as u64);
            // Only a larger warm block covers this one.
            assert!(st.reclaim_window(1));
            assert_eq!(st.pending_decommits.len(), 1);
            // No window of eight pages is free of owners.
            st.warm = WarmPool::default();
            st.pending_decommits.clear();
            st.warm.push(2, 1, 2);
            assert!(!st.reclaim_window(3));
            assert!(st.pending_decommits.is_empty());
            st.warm = WarmPool::default();
        });
    }

    #[test]
    fn adjacent_decommits_share_a_call_and_a_refused_run_is_retried_by_block() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for (fail, calls) in [(false, 2), (true, 4)] {
            let arena = TestArena::open(16, 16 * PAGE as u64);
            let committed0 = COMMITTED.load(Relaxed);
            let item = |page, order, committed| PendingDecommit { page, order, committed };
            // Two whole blocks with uncommitted ends, a tail beside them, and
            // one block apart.
            let mut items = [item(12, Some(1), 2), item(4, Some(2), 3), item(0, Some(2), 3), item(8, None, 1)];
            {
                let g = state();
                let st = g.as_ref().unwrap();
                for i in &items {
                    assert!(st.commit(i.page, i.committed));
                }
            }
            let decommits = FRAME[DECOMMITS].load(Relaxed);
            FAIL_DECOMMIT.store(fail, Relaxed);
            decommit_items(arena.base, &mut items);
            assert!(items.iter().all(|i| i.committed == 0));
            assert_eq!(FRAME[DECOMMITS].load(Relaxed) - decommits, calls);
            assert_eq!(COMMITTED.load(Relaxed), committed0);
            for page in 0..16 {
                assert_eq!(query_page_state(arena.base + page * PAGE), windows_sys::Win32::System::Memory::MEM_RESERVE);
            }
        }
    }

    #[test]
    fn churn_under_changing_headroom_never_overlaps_or_miscounts() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for keep in [true, false] {
            let arena = TestArena::open_keeping(keep, 64, 48 * PAGE as u64);
            let committed0 = COMMITTED.load(Relaxed);
            let mut live: Vec<([u8; 40], usize, u8)> = Vec::new();
            let mut seed = 0x9e37_79b9_7f4a_7c15u64;
            let mut random = |n: u64| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed % n
            };
            for round in 0..4000u64 {
                match random(64) {
                    0 => TEST_HEADROOM.store(HEADROOM_CRITICAL - 1, Relaxed),
                    1 => reclaim_kept(),
                    2 => FAIL_DECOMMIT.store(true, Relaxed),
                    _ => TEST_HEADROOM.store(8 << 30, Relaxed),
                }
                if random(2) == 0 {
                    let pages = 1 + random(9) as usize;
                    let mut map = single_virtual_map((pages * PAGE) as u64);
                    // SAFETY: a valid map; what it gets is this test's to write.
                    unsafe {
                        if alloc_map(map.as_mut_ptr()) {
                            for page in 0..pages {
                                ((map_dest(&map) + page * PAGE) as *mut u8).write(round as u8);
                            }
                            live.push((map, pages, round as u8));
                        }
                    }
                } else if !live.is_empty() {
                    let (mut map, pages, tag) = live.swap_remove(random(live.len() as u64) as usize);
                    // SAFETY: the map is live, so each page is committed and its own.
                    unsafe {
                        for page in 0..pages {
                            assert_eq!(((map_dest(&map) + page * PAGE) as *const u8).read(), tag);
                        }
                        free_map(map.as_mut_ptr());
                    }
                }
                let g = state();
                let st = g.as_ref().unwrap();
                let owned: u32 = st.blocks.values().map(|b| b.committed + b.tail).sum();
                let pending: u32 = st.pending_decommits.iter().map(|p| p.committed).sum();
                let tails: u32 = st.blocks.values().map(|b| b.tail).sum();
                assert_eq!(st.tail_bytes, u64::from(tails) * PAGE as u64);
                assert!(keep || tails == 0);
                assert_eq!(
                    COMMITTED.load(Relaxed) - committed0,
                    u64::from(owned + pending) * PAGE as u64 + st.warm.bytes
                );
                assert_eq!(st.counted, TEST_USED.load(Relaxed));
            }
            for (mut map, ..) in live {
                // SAFETY: the remaining live maps.
                unsafe { free_map(map.as_mut_ptr()) };
            }
            FAIL_DECOMMIT.store(false, Relaxed);
            drop(arena);
            assert_eq!(COMMITTED.load(Relaxed), committed0);
        }
    }

    #[test]
    fn failed_decommits_keep_whole_blocks_and_shrinking_tails_until_retry() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE};
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let arena = TestArena::open_keeping(false, 4, 4 * PAGE as u64);
        let committed0 = COMMITTED.load(Relaxed);
        let mut four = single_virtual_map(4 * PAGE as u64);
        assert!(unsafe { alloc_map(four.as_mut_ptr()) });
        unsafe { free_map(four.as_mut_ptr()) };
        let mut three = single_virtual_map(3 * PAGE as u64);
        FAIL_DECOMMIT.store(true, Relaxed);
        assert!(unsafe { alloc_map(three.as_mut_ptr()) });
        let tail = arena.base + 3 * PAGE;
        assert_eq!(query_page_state(tail), MEM_COMMIT);
        assert_eq!(COMMITTED.load(Relaxed), committed0 + 4 * PAGE as u64);
        reclaim_kept();
        assert_eq!(query_page_state(tail), MEM_RESERVE);
        assert_eq!(query_page_state(arena.base), MEM_COMMIT);
        assert_eq!(COMMITTED.load(Relaxed), committed0 + 3 * PAGE as u64);

        TEST_HEADROOM.store(0, Relaxed);
        FAIL_DECOMMIT.store(true, Relaxed);
        unsafe { free_map(three.as_mut_ptr()) };
        assert_eq!(query_page_state(arena.base), MEM_COMMIT);
        assert_eq!(COMMITTED.load(Relaxed), committed0 + 3 * PAGE as u64);
        assert!(state().as_ref().unwrap().buddy.free.iter().all(BTreeSet::is_empty));
        assert!(unsafe { alloc_map(four.as_mut_ptr()) });
        assert_eq!(COMMITTED.load(Relaxed), committed0 + 4 * PAGE as u64);
        unsafe { free_map(four.as_mut_ptr()) };
        assert_eq!(COMMITTED.load(Relaxed), committed0);
    }

    #[test]
    fn a_free_during_a_tail_retry_cannot_race_growing_reuse() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let arena = TestArena::open_keeping(false, 4, 4 * PAGE as u64);
        let committed0 = COMMITTED.load(Relaxed);
        let mut four = single_virtual_map(4 * PAGE as u64);
        let mut three = single_virtual_map(3 * PAGE as u64);
        for fail_retry in [false, true] {
            assert!(unsafe { alloc_map(four.as_mut_ptr()) });
            unsafe { free_map(four.as_mut_ptr()) };
            FAIL_DECOMMIT.store(true, Relaxed);
            assert!(unsafe { alloc_map(three.as_mut_ptr()) });
            // Pause the retry after releasing STATE, before VirtualFree.
            let retry = state().as_mut().unwrap().take_pending().unwrap();
            unsafe { free_map(three.as_mut_ptr()) };
            assert!(!unsafe { alloc_map(four.as_mut_ptr()) });
            FAIL_DECOMMIT.store(fail_retry, Relaxed);
            finish_decommits(Some(retry));
            let pages = if fail_retry { 4 } else { 3 };
            assert_eq!(COMMITTED.load(Relaxed), committed0 + pages * PAGE as u64);
            assert!(unsafe { alloc_map(four.as_mut_ptr()) });
            assert_eq!(map_dest(&four), arena.base);
            assert_eq!(COMMITTED.load(Relaxed), committed0 + 4 * PAGE as u64);
            unsafe { free_map(four.as_mut_ptr()) };
            reclaim_kept();
            assert_eq!(COMMITTED.load(Relaxed), committed0);
        }
    }

    #[test]
    fn tail_retry_return_evicts_from_an_already_full_warm_pool() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _arena = TestArena::open_keeping(false, 8, 8 * PAGE as u64);
        let committed0 = COMMITTED.load(Relaxed);
        let cap = 4 * PAGE as u64;
        for fail_retry in [false, true] {
            let mut other = single_virtual_map(cap);
            let mut four = single_virtual_map(cap);
            let mut three = single_virtual_map(3 * PAGE as u64);
            assert!(unsafe { alloc_map(other.as_mut_ptr()) });
            assert!(unsafe { alloc_map(four.as_mut_ptr()) });
            unsafe { free_map(four.as_mut_ptr()) };
            FAIL_DECOMMIT.store(true, Relaxed);
            assert!(unsafe { alloc_map(three.as_mut_ptr()) });
            let retry = state().as_mut().unwrap().take_pending().unwrap();
            unsafe {
                free_map(three.as_mut_ptr());
                free_map(other.as_mut_ptr());
            }
            // Model a cap of one block without committing a production-size pool.
            state().as_mut().unwrap().warm_cap = cap;
            FAIL_DECOMMIT.store(fail_retry, Relaxed);
            finish_decommits(Some(retry));
            {
                let g = state();
                let st = g.as_ref().unwrap();
                assert_eq!(st.warm.bytes, if fail_retry { cap } else { 3 * PAGE as u64 });
                assert_eq!(st.pending_decommits.len(), 1);
                let evicted = &st.pending_decommits[0];
                assert_eq!(st.address(evicted.page), map_dest(&other));
                assert_eq!((evicted.order, evicted.committed), (Some(2), 4));
            }
            reclaim_kept();
            assert_eq!(COMMITTED.load(Relaxed), committed0);
        }
    }

    #[test]
    fn warm_exact_prefix_avoids_resize_and_preserves_eviction_order() {
        let mut pool = WarmPool::default();
        for (page, committed) in [(0, 5), (8, 8), (16, 6), (24, 8), (32, 7)] {
            pool.push(page, 3, committed);
        }
        assert_eq!(pool.pop_for(3, 8).unwrap().page, 24);
        assert_eq!(pool.pop_for(3, 5).unwrap().page, 0);
        assert_eq!(pool.pop_for(3, 5).unwrap().page, 32); // no exact match
        assert_eq!(pool.bytes, 14 * PAGE as u64);
        let mut pending = Vec::new();
        pool.evict_over(0, &mut pending);
        assert_eq!(pending.iter().map(|p| p.page).collect::<Vec<_>>(), [8, 16]);
        assert_eq!(pool.bytes, 0);
    }

    #[test]
    fn critical_headroom_with_completed_resting_block_preserves_matching_warm_block() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _arena = TestArena::open(8, 16 * PAGE as u64);
        let committed0 = COMMITTED.load(Relaxed);

        // Warm one matching 2-page block and commit a separate 1-page block to rest in `resting`.
        let mut setup = resource_map(2, &[2 * PAGE as u64, PAGE as u64]);
        // SAFETY: valid test map.
        assert!(unsafe { alloc_map(setup.as_mut_ptr().cast()) });
        let warm_addr = setup[3] as usize;
        // Hold an interior destination of the second block across free.
        TEST_WRITING.store(setup[6] as usize + SLOT, Relaxed);
        unsafe { free_map(setup.as_mut_ptr().cast()) };
        {
            let g = state();
            let st = g.as_ref().unwrap();
            assert_eq!(st.resting.len(), 1);
            assert_eq!(st.warm.bytes, 2 * PAGE as u64);
        }
        TEST_WRITING.store(0, Relaxed);
        TEST_HEADROOM.store(HEADROOM_CRITICAL - 1, Relaxed);
        let hits0 = FRAME[WARM_HITS].load(Relaxed);
        let commits0 = FRAME[COMMITS].load(Relaxed);
        let decommits0 = FRAME[DECOMMITS].load(Relaxed);
        let mut req = resource_map(1, &[2 * PAGE as u64]);
        // SAFETY: valid test map.
        assert!(unsafe { alloc_map(req.as_mut_ptr().cast()) });
        assert_eq!(req[3] as usize, warm_addr);
        assert_eq!(FRAME[WARM_HITS].load(Relaxed), hits0 + 1);
        assert_eq!(FRAME[COMMITS].load(Relaxed), commits0);
        assert_eq!(FRAME[DECOMMITS].load(Relaxed), decommits0 + 1);
        assert_eq!(state().as_ref().expect("open").warm.bytes, 0);
        assert_eq!(COMMITTED.load(Relaxed), committed0 + 2 * PAGE as u64);

        // SAFETY: live map.
        unsafe { free_map(req.as_mut_ptr().cast()) };
    }

    #[test]
    fn warm_reuse_by_earlier_chunk_reclaims_for_buddy_coalescing_without_refusal() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let arena = TestArena::open(4, 16 * PAGE as u64);

        // Allocate four 1-page blocks cleanly at pages 0, 1, 2, 3.
        let mut p0 = resource_map(1, &[PAGE as u64]);
        let mut p1 = resource_map(1, &[PAGE as u64]);
        let mut p2 = resource_map(1, &[PAGE as u64]);
        let mut p3 = resource_map(1, &[PAGE as u64]);
        // SAFETY: valid test maps.
        assert!(unsafe { alloc_map(p0.as_mut_ptr().cast()) });
        assert!(unsafe { alloc_map(p1.as_mut_ptr().cast()) });
        assert!(unsafe { alloc_map(p2.as_mut_ptr().cast()) });
        assert!(unsafe { alloc_map(p3.as_mut_ptr().cast()) });

        // Free pages 0 and 3 under critical headroom so buddy owns them; keep page 1 live.
        TEST_HEADROOM.store(HEADROOM_CRITICAL - 1, Relaxed);
        // SAFETY: live maps.
        unsafe {
            free_map(p0.as_mut_ptr().cast());
            free_map(p3.as_mut_ptr().cast());
        }
        // Free page 2 under healthy headroom so only page 2 sits warm.
        TEST_HEADROOM.store(8 << 30, Relaxed);
        // SAFETY: live map.
        unsafe { free_map(p2.as_mut_ptr().cast()) };
        assert_eq!(state().as_ref().expect("open").warm.bytes, PAGE as u64);

        // Request [1, 2]: chunk 0 consumes warm page 2, blocking [2, 3] coalescing unless rolled
        // back, drained, and retried with zero refusal counter bumps.
        let decommits0 = FRAME[DECOMMITS].load(Relaxed);
        let refused_room0 = FRAME[REFUSED_ROOM].load(Relaxed);
        let refused_maps0 = FRAME[REFUSED_MAPS].load(Relaxed);
        let refused_total0 = REFUSED_FOR_SPACE.load(Relaxed);

        let mut req = resource_map(2, &[PAGE as u64, 2 * PAGE as u64]);
        // SAFETY: valid test map.
        assert!(unsafe { alloc_map(req.as_mut_ptr().cast()) });
        assert_eq!(req[3] as usize, arena.base);
        let pair_addr = req[6] as usize;
        assert_eq!(pair_addr, arena.base + 2 * PAGE);
        assert_eq!(FRAME[DECOMMITS].load(Relaxed), decommits0 + 1);
        assert_eq!(FRAME[REFUSED_ROOM].load(Relaxed), refused_room0);
        assert_eq!(FRAME[REFUSED_MAPS].load(Relaxed), refused_maps0);
        assert_eq!(REFUSED_FOR_SPACE.load(Relaxed), refused_total0);

        // SAFETY: live maps.
        unsafe {
            free_map(req.as_mut_ptr().cast());
            free_map(p1.as_mut_ptr().cast());
        }
    }

    #[test]
    fn reclaim_is_bounded_and_only_decommits_returned_pages() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE};
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _arena = TestArena::open(32, 32 * PAGE as u64);
        let mut pinned = single_virtual_map(PAGE as u64);
        let mut returned = resource_map(20, &[PAGE as u64; 20]);
        assert!(unsafe { alloc_map(pinned.as_mut_ptr()) });
        assert!(unsafe { alloc_map(returned.as_mut_ptr().cast()) });
        unsafe { free_map(returned.as_mut_ptr().cast()) };
        reclaim_kept();
        assert_eq!(state().as_ref().unwrap().warm.bytes, 4 * PAGE as u64);
        reclaim_kept();
        assert_eq!(state().as_ref().unwrap().warm.bytes, 0);
        for i in 0..20 {
            assert_eq!(query_page_state(returned[3 + 3 * i] as usize), MEM_RESERVE);
        }
        assert_eq!(query_page_state(map_dest(&pinned)), MEM_COMMIT);
        unsafe { free_map(pinned.as_mut_ptr()) };
    }

    #[test]
    fn reopening_same_base_waits_for_in_flight_decommit_batch() {
        for fail in [false, true] {
            reopen_during_decommit(fail);
        }
    }

    fn reopen_during_decommit(fail: bool) {
        use windows_sys::Win32::System::Memory::MEM_COMMIT;
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let arena = TestArena::open(1, PAGE as u64);
        let committed0 = COMMITTED.load(Relaxed);
        let base = arena.base;
        let mut first = single_virtual_map(PAGE as u64);
        assert!(unsafe { alloc_map(first.as_mut_ptr()) });
        unsafe { free_map(first.as_mut_ptr()) };
        let batch = {
            let mut g = state();
            let st = g.as_mut().unwrap();
            st.warm.evict_over(0, &mut st.pending_decommits);
            st.take_pending().unwrap()
        };
        assert_eq!(ACTIVE_DECOMMITS.load(Ordering::Acquire), 1);
        let old_gen = batch.arena_gen;
        let worker = std::thread::spawn(move || open(base, PAGE));
        // Wait until the previous state is detached, rather than assuming
        // that the worker has started after a fixed sleep.
        let deadline = std::time::Instant::now() + WAIT_READY_TIMEOUT;
        while state().is_some() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(!worker.is_finished());
        assert_eq!(query_page_state(base), MEM_COMMIT);
        FAIL_DECOMMIT.store(fail, Relaxed);
        finish_decommits(Some(batch));
        worker.join().unwrap();
        assert_eq!(ACTIVE_DECOMMITS.load(Ordering::Acquire), 0);
        assert_ne!(state().as_ref().unwrap().arena_gen, old_gen);
        assert!(unsafe { alloc_map(first.as_mut_ptr()) });
        assert_eq!(map_dest(&first), base);
        assert_eq!(query_page_state(base), MEM_COMMIT);
        assert_eq!(COMMITTED.load(Relaxed), committed0 + PAGE as u64);
        unsafe { free_map(first.as_mut_ptr()) };
        drop(arena);
        assert_eq!(COMMITTED.load(Relaxed), committed0);
    }

    #[test]
    fn release_cannot_wrap_the_streaming_budget_counter() {
        with_map_pool(PAGE as u64, 1, |t, _| {
            let before = BREACHES.load(Relaxed);
            t.set_used(1);
            t.release_used(PAGE as u64);
            assert_eq!(t.used(), 0);
            assert_eq!(BREACHES.load(Relaxed), before + 1);
        });
    }

    /// A released GPU block leaves the placed textures' table under the
    /// allocator's lock, before the warm pool can hand its address out
    /// again (it hands the block freed last out first); what is owed for
    /// it runs once the locks are let go.
    #[test]
    fn released_gpu_blocks_leave_the_placed_table_before_their_address_is_reused() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let page = PAGE as u64;
        let _arena = TestArena::open(4, 4 * page);
        let mut map = single_physical_map(2 * page);
        assert!(unsafe { alloc_map(map.as_mut_ptr()) });
        let at = map_dest(&map) as u64;
        let desc = [3, 0, 0, 0, 4, 0, 4, 0x10001, 28, 1, 0, 0, 0, 0];
        crate::resource::place_unmade(at + 0x100, desc);
        LAST_BLOCK_UNMAP.set(None);
        LAST_UNMAP_FINISH.set(None);
        unsafe { free_map(map.as_mut_ptr()) };
        let (unmapped_at, len) = LAST_BLOCK_UNMAP.take().expect("a GPU block unmapped");
        assert_eq!(unmapped_at as u64, at);
        assert_eq!(crate::resource::placed_keys_at(at + 0x100), Some(Vec::new()));
        assert_eq!(LAST_UNMAP_FINISH.take(), Some((vec![(at, len as u64)], true)));
        // The next map of that shape is given the same block.
        let mut again = single_physical_map(2 * page);
        assert!(unsafe { alloc_map(again.as_mut_ptr()) });
        assert_eq!(map_dest(&again) as u64, at);
        unsafe { free_map(again.as_mut_ptr()) };
        crate::resource::forget_placed(at + 0x100);
    }

    #[test]
    fn three_page_map_rejects_bad_frees_then_returns_its_whole_buddy() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let page = PAGE as u64;
        let arena = TestArena::open(4, 4 * page);
        let before = BREACHES.load(Relaxed);
        let epochs = || [BUDGET_FREE.epoch(0), CPU_SLOT_FREE.epoch(14), GPU_SLOT_FREE.epoch(14)];
        let initial = epochs();
        let mut map = single_physical_map(2 * page + 1);
        assert!(unsafe { alloc_map(map.as_mut_ptr()) });
        assert_eq!(TEST_PEAK.load(Relaxed), 3 * page);
        LAST_BLOCK_UNMAP.set(None);
        for bad in [4 * page, 2 * page, u64::MAX, 0] {
            map[32..].copy_from_slice(&bad.to_le_bytes());
            unsafe { free_map(map.as_mut_ptr()) };
            assert_eq!(TEST_USED.load(Relaxed), 3 * page);
            assert_eq!(state().as_ref().unwrap().counted, 3 * page);
            assert_eq!(epochs(), initial);
            assert_eq!(LAST_BLOCK_UNMAP.get(), None);
        }
        map[32..].copy_from_slice(&(2 * page + 1).to_le_bytes());
        map[..2].copy_from_slice(&[1, 0]); // Wrong class.
        unsafe { free_map(map.as_mut_ptr()) };
        assert_eq!(epochs(), initial);
        map[..2].copy_from_slice(&[0, 1]);
        let waiter = spawn_parked_waiter(RefusalKind::Budget, WAIT_READY_TIMEOUT);
        unsafe { free_map(map.as_mut_ptr()) };
        assert!(waiter.join() < Duration::from_secs(1));
        assert_eq!(LAST_BLOCK_UNMAP.take(), Some((arena.base, 3 * PAGE)));
        assert_eq!(epochs(), initial.map(|n| n + 1));
        unsafe { free_map(map.as_mut_ptr()) };
        assert_eq!(LAST_BLOCK_UNMAP.get(), None);
        assert_eq!(epochs(), initial.map(|n| n + 1));
        assert_eq!(BREACHES.load(Relaxed), before + 6);
        assert_eq!(TEST_USED.load(Relaxed), 0);
        assert_eq!(state().as_ref().unwrap().counted, 0);
        let mut full = single_virtual_map(4 * page);
        assert!(unsafe { alloc_map(full.as_mut_ptr()) });
        assert_eq!(map_dest(&full), arena.base);
        unsafe { free_map(full.as_mut_ptr()) };
        assert_eq!(TEST_USED.load(Relaxed), 0);
    }

    #[test]
    fn mixed_rollback_returns_even_unattempted_blocks_and_preserves_prior_slots() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let page = PAGE as u64;
        let _arena = TestArena::open(8, 5 * page);
        let mut pinned = single_virtual_map(1);
        assert!(unsafe { alloc_map(pinned.as_mut_ptr()) });
        // CPU slot reuses pinned. The GPU slot needs a sixth charged
        // page once both blocks have been reserved.
        let mut map = resource_map(2, &[1, page, 1, 3 * page]);
        let epoch = BUDGET_FREE.epoch(0);
        assert!(!unsafe { alloc_map(map.as_mut_ptr().cast()) });
        assert_eq!(TEST_USED.load(Relaxed), page);
        assert_eq!(BUDGET_FREE.epoch(0), epoch);
        {
            let guard = state();
            let st = guard.as_ref().unwrap();
            assert_eq!(st.counted, page);
            assert!(st.blocks.is_empty());
            assert_eq!(st.small[&0].used, 1);
        }
        unsafe { free_map(pinned.as_mut_ptr()) };
        TEST_BUDGET.store(6 * page, Relaxed);
        assert!(unsafe { alloc_map(map.as_mut_ptr().cast()) });
        assert_eq!(TEST_USED.load(Relaxed), 6 * page);
        unsafe { free_map(map.as_mut_ptr().cast()) };
        assert_eq!(TEST_USED.load(Relaxed), 0);
        assert_eq!(state().as_ref().unwrap().counted, 0);
    }

    #[test]
    fn shared_slots_skip_storage_writes_then_return_to_first_fit() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for map in [single_virtual_map, single_physical_map] {
            let _arena = TestArena::open(1, PAGE as u64);
            let mut first = map(SLOT as u64);
            let mut neighbor = first;
            let mut next = map(14 * SLOT as u64);
            let mut reused = first;
            // SAFETY: all maps describe a single valid chunk in the test arena.
            unsafe {
                assert!(alloc_map(first.as_mut_ptr()));
                assert!(alloc_map(neighbor.as_mut_ptr()));
                let at = map_dest(&first);
                assert_eq!(map_dest(&neighbor), at + SLOT);
                TEST_WRITING.store(at + SLOT - 1, Relaxed);
                free_map(first.as_mut_ptr());
                // A failed two-chunk map must roll back only its own slot.
                let mut refused = resource_map(2 * first[0], &[SLOT as u64, 14 * SLOT as u64]);
                assert!(!alloc_map(refused.as_mut_ptr().cast()));
                assert!(alloc_map(next.as_mut_ptr()));
                assert_eq!(map_dest(&next), at + 2 * SLOT);
                assert_eq!(TEST_USED.load(Relaxed), PAGE as u64);
                assert!(!alloc_map(reused.as_mut_ptr()));
                TEST_WRITING.store(0, Relaxed);
                assert!(alloc_map(reused.as_mut_ptr()));
                assert_eq!(map_dest(&reused), at);
                free_map(reused.as_mut_ptr());
                free_map(next.as_mut_ptr());
                free_map(neighbor.as_mut_ptr());
            }
            assert_eq!(TEST_USED.load(Relaxed), 0);
        }
    }

    #[test]
    fn trimmed_slots_do_not_reuse_an_active_destination() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _arena = TestArena::open(1, PAGE as u64);
        let mut map = single_virtual_map(PAGE as u64);
        let mut other = single_virtual_map(14 * SLOT as u64);
        let mut tail = single_virtual_map(SLOT as u64);
        // SAFETY: trim the one-page allocation and then free the retained prefix.
        unsafe {
            assert!(alloc_map(map.as_mut_ptr()));
            let at = map_dest(&map);
            TEST_WRITING.store(at + SLOT, Relaxed);
            map[2] = 1;
            free_map(map.as_mut_ptr());
            assert!(alloc_map(other.as_mut_ptr()));
            assert_eq!(map_dest(&other), at + 2 * SLOT);
            assert!(!alloc_map(tail.as_mut_ptr()));
            TEST_WRITING.store(0, Relaxed);
            assert!(alloc_map(tail.as_mut_ptr()));
            assert_eq!(map_dest(&tail), at + SLOT);
            map[2] = 0;
            map[32..].copy_from_slice(&(SLOT as u64).to_le_bytes());
            free_map(map.as_mut_ptr());
            free_map(other.as_mut_ptr());
            free_map(tail.as_mut_ptr());
        }
        assert_eq!(TEST_USED.load(Relaxed), 0);
    }

    #[test]
    fn shared_slot_write_survives_last_owner_or_arena_reopen() {
        use windows_sys::Win32::System::Memory::MEM_COMMIT;
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for reopen in [false, true] {
            let committed = COMMITTED.load(Relaxed);
            let arena = TestArena::open(1, PAGE as u64);
            let mut first = single_virtual_map(SLOT as u64);
            let mut neighbor = first;
            let mut whole = single_virtual_map(PAGE as u64);
            // SAFETY: single-chunk maps in a reservation kept alive across open.
            unsafe {
                assert!(alloc_map(first.as_mut_ptr()));
                assert!(alloc_map(neighbor.as_mut_ptr()));
                TEST_WRITING.store(map_dest(&first) + 1, Relaxed);
                free_map(first.as_mut_ptr());
                if reopen {
                    // The title starts a new pool with no live allocations.
                    TEST_USED.store(0, Relaxed);
                    open(arena.base, PAGE);
                } else {
                    free_map(neighbor.as_mut_ptr());
                }
                assert_eq!(TEST_USED.load(Relaxed), 0);
                assert!(!alloc_map(whole.as_mut_ptr()));
                // The page no longer holds slots, so a slot's recheck must not look for it.
                assert!(!alloc_map(first.as_mut_ptr()));
                assert_eq!(query_page_state(arena.base), MEM_COMMIT);
                TEST_WRITING.store(0, Relaxed);
                assert!(alloc_map(whole.as_mut_ptr()));
                assert_eq!(map_dest(&whole), arena.base);
                free_map(whole.as_mut_ptr());
            }
            drop(arena);
            assert_eq!(COMMITTED.load(Relaxed), committed);
        }
    }

    #[test]
    fn overlapping_storage_writes_hold_each_slot_until_its_last_one_ends() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let arena = TestArena::open(1, PAGE as u64);
        let at = arena.base;
        let held = || state().as_ref().unwrap().small[&0].resting;
        let mut one = single_virtual_map(SLOT as u64);
        let mut two = single_virtual_map(2 * SLOT as u64);
        let mut rest = single_virtual_map(13 * SLOT as u64);
        // Two reads of the same slot, and one across the next two.
        let (same, across) = ((at, SLOT), (at + SLOT + 100, SLOT));
        // SAFETY: single-chunk maps in the test arena.
        unsafe {
            assert!(alloc_map(one.as_mut_ptr()));
            assert!(alloc_map(two.as_mut_ptr()));
            assert!(alloc_map(rest.as_mut_ptr()));
            assert_eq!(map_dest(&two), at + SLOT);
            test_reads().extend([same, across, same]);
            free_map(two.as_mut_ptr());
            free_map(one.as_mut_ptr());
            assert_eq!(held(), 0b111);
            assert_eq!(state().as_ref().unwrap().resting_small, [0], "a page is listed once");

            end_read(same);
            assert!(!alloc_map(one.as_mut_ptr()));
            assert_eq!(held(), 0b111);
            // The later read ends first. The slot under the earlier one stays held.
            end_read(across);
            assert!(alloc_map(two.as_mut_ptr()));
            assert_eq!(map_dest(&two), at + SLOT);
            assert!(!alloc_map(one.as_mut_ptr()));
            assert_eq!(held(), 0b001);
            end_read(same);
            assert!(alloc_map(one.as_mut_ptr()));
            assert_eq!(map_dest(&one), at);
            assert_eq!(held(), 0);
            assert!(state().as_ref().unwrap().resting_small.is_empty());
            for map in [&mut one, &mut two, &mut rest] {
                free_map(map.as_mut_ptr());
            }
        }
        assert_eq!(TEST_USED.load(Relaxed), 0);
    }

    #[test]
    fn dropped_storage_writes_never_leak_shared_slots() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let breaches = BREACHES.load(Relaxed);
        let arena = TestArena::open(1, PAGE as u64);
        let mut keep = single_physical_map(SLOT as u64);
        let mut map = single_physical_map(15 * SLOT as u64);
        // SAFETY: single-chunk maps in the test arena.
        unsafe {
            assert!(alloc_map(keep.as_mut_ptr()));
            for i in 0..64 {
                assert!(alloc_map(map.as_mut_ptr()), "round {i}");
                assert_eq!(map_dest(&map), arena.base + SLOT);
                let read = (map_dest(&map) + i % 15 * SLOT, SLOT);
                test_reads().push(read);
                free_map(map.as_mut_ptr());
                assert!(!alloc_map(map.as_mut_ptr()));
                // The refused map must not disturb what rests.
                assert_eq!(state().as_ref().unwrap().small[&0].resting, 2 << (i % 15));
                end_read(read);
            }
            assert!(alloc_map(map.as_mut_ptr()));
            assert!(state().as_ref().unwrap().resting_small.is_empty());
            free_map(map.as_mut_ptr());
            free_map(keep.as_mut_ptr());
        }
        assert_eq!(TEST_USED.load(Relaxed), 0);
        assert_eq!(BREACHES.load(Relaxed), breaches);
    }

    #[test]
    fn resting_slots_are_asked_about_only_when_their_class_needs_a_page() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _arena = TestArena::open(2, 2 * PAGE as u64);
        let asks = || FRAME[IN_FLIGHT_ASKS].load(Relaxed);
        let mut first = single_virtual_map(SLOT as u64);
        let mut neighbor = first;
        let mut other = first;
        let mut gpu = single_physical_map(15 * SLOT as u64);
        // SAFETY: valid maps in the test arena.
        unsafe {
            assert!(alloc_map(first.as_mut_ptr()));
            assert!(alloc_map(neighbor.as_mut_ptr()));
            TEST_WRITING.store(map_dest(&first), Relaxed);
            free_map(first.as_mut_ptr());
            assert!(alloc_map(gpu.as_mut_ptr()));

            // A page of the class has room: nothing to ask.
            let before = asks();
            assert!(alloc_map(other.as_mut_ptr()));
            assert_eq!(asks(), before);
            // One recheck for the whole map, and none for the slots its
            // refusal gives back.
            let mut refused =
                resource_map(4, &[SLOT as u64, SLOT as u64, SLOT as u64, 15 * SLOT as u64]);
            assert!(!alloc_map(refused.as_mut_ptr().cast()));
            assert_eq!(asks(), before + 1);
            TEST_WRITING.store(0, Relaxed);
            for map in [&mut neighbor, &mut other, &mut gpu] {
                free_map(map.as_mut_ptr());
            }
        }
        assert_eq!(TEST_USED.load(Relaxed), 0);
    }

    #[test]
    fn closing_the_arena_leaves_a_finished_resting_slots_neighbor_committed() {
        use windows_sys::Win32::System::Memory::MEM_COMMIT;
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let arena = TestArena::open(1, PAGE as u64);
        let mut first = single_virtual_map(SLOT as u64);
        let mut neighbor = first;
        // SAFETY: single-chunk maps in the test arena.
        unsafe {
            assert!(alloc_map(first.as_mut_ptr()));
            assert!(alloc_map(neighbor.as_mut_ptr()));
            TEST_WRITING.store(map_dest(&first), Relaxed);
            free_map(first.as_mut_ptr());
        }
        TEST_WRITING.store(0, Relaxed);
        clear_arena();
        assert_eq!(query_page_state(map_dest(&neighbor)), MEM_COMMIT);
        assert!(!RETIRED_PAGES.lock().unwrap().contains(&arena.base));
    }

    #[test]
    fn public_trim_wakes_only_fitting_cpu_slots_until_the_page_empties() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _arena = TestArena::open(1, PAGE as u64);
        let mut map = single_virtual_map(PAGE as u64);
        assert!(unsafe { alloc_map(map.as_mut_ptr()) });
        let epochs = || [BUDGET_FREE.epoch(0), CPU_SLOT_FREE.epoch(11), CPU_SLOT_FREE.epoch(12), GPU_SLOT_FREE.epoch(0)];
        let [budget, cpu12, cpu13, gpu] = epochs();
        map[2] = 4;
        unsafe { free_map(map.as_mut_ptr()) };
        assert_eq!(epochs(), [budget, cpu12 + 1, cpu13, gpu]);
        assert_eq!(TEST_USED.load(Relaxed), PAGE as u64);
        assert_eq!(state().as_ref().unwrap().small[&0].used, 15);
        map[2] = 0;
        map[32..].copy_from_slice(&((4 * SLOT) as u64).to_le_bytes());
        unsafe { free_map(map.as_mut_ptr()) };
        assert_eq!(epochs(), [budget + 1, cpu12 + 2, cpu13 + 1, gpu + 1]);
        assert_eq!(TEST_USED.load(Relaxed), 0);
    }

    #[test]
    fn refusal_streak_yields_only_after_threshold_and_resets_on_epoch_change() {
        reset_refusal_spin();
        let kind = RefusalKind::CpuSlots(2);
        for _ in 0..REFUSAL_SPIN_THRESHOLD {
            assert_eq!(refusal_backoff(note_refusal(kind, 4)), RefusalBackoff::Spin);
        }
        assert_eq!(refusal_backoff(note_refusal(kind, 4)), RefusalBackoff::Yield);
        assert_eq!(note_refusal(kind, 5), 1);
        reset_refusal_spin();
    }

    #[test]
    fn sustained_refusal_parks_by_default_and_yields_only_when_opted_out() {
        for park in [false, true] {
            assert_eq!(refusal_backoff_with(16, park), RefusalBackoff::Spin);
            for count in [17, 64] {
                assert_eq!(refusal_backoff_with(count, park), RefusalBackoff::Yield);
            }
        }
        for count in [65, 100_000, u32::MAX] {
            assert_eq!(refusal_backoff_with(count, false), RefusalBackoff::Yield, "opted out: keep yielding");
            assert_eq!(refusal_backoff_with(count, true), RefusalBackoff::Sleep(Duration::from_millis(1)));
        }
        assert!(parse_refusal_park(None), "parks by default");
        assert!(parse_refusal_park(Some("")));
        assert!(parse_refusal_park(Some("1")));
        assert!(parse_refusal_park(Some(" ON ")));
        for off in ["0", "off", " OFF ", "false", "no"] {
            assert!(!parse_refusal_park(Some(off)), "{off:?} opts out");
        }
    }

    #[test]
    fn sustained_refusals_reset_on_free_or_success_and_stay_local_to_the_kind() {
        reset_refusal_spin();
        let kind = RefusalKind::CpuSlots(2);
        for epoch in [4, 5] {
            for expected in 1..=REFUSAL_YIELD_THRESHOLD {
                assert_eq!(note_refusal(kind, epoch), expected);
            }
            assert_eq!(note_refusal(RefusalKind::Budget, epoch), 1);
            assert_eq!(
                refusal_backoff_with(note_refusal(kind, epoch), true),
                RefusalBackoff::Sleep(Duration::from_millis(1))
            );
        }
        reset_refusal_spin();
        assert_eq!(note_refusal(kind, 5), 1);
        assert_eq!(note_refusal(RefusalKind::Budget, 5), 1);
        reset_refusal_spin();
    }

    #[test]
    fn refusal_backoff_skips_short_bursts_and_times_out() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        reset_refusal_spin();

        let t0 = std::time::Instant::now();
        for _ in 0..REFUSAL_SPIN_THRESHOLD {
            backoff_refusal_with(RefusalKind::Budget, Duration::from_millis(200));
        }
        assert!(t0.elapsed() < Duration::from_millis(50), "short bursts must not sleep");

        reset_refusal_spin();
        let t1 = std::time::Instant::now();
        for _ in 0..REFUSAL_SPIN_THRESHOLD {
            backoff_refusal_with(RefusalKind::Budget, Duration::from_millis(200));
        }
        assert!(t1.elapsed() < Duration::from_millis(50), "reset_refusal_spin must restore burst budget");

        notify_freed(true, FreedSlots::default());
        let t2 = std::time::Instant::now();
        for _ in 0..REFUSAL_SPIN_THRESHOLD {
            backoff_refusal_with(RefusalKind::Budget, Duration::from_millis(200));
        }
        assert!(t2.elapsed() < Duration::from_millis(50), "notify_freed(true, _) must restore budget burst");

        let wait_start = std::time::Instant::now();
        backoff_refusal_with(RefusalKind::Budget, Duration::from_millis(60));
        let waited = wait_start.elapsed();
        assert!(waited >= Duration::from_millis(35), "timeout path must park until backoff expires (waited {waited:?})");
        assert_all_waiters_zero();
    }

    #[test]
    fn refusal_backoff_wakes_promptly_at_wait_boundary() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        assert_all_waiters_zero();

        let waiter = spawn_parked_waiter(RefusalKind::Budget, Duration::from_secs(5));
        notify_freed(true, FreedSlots::default());

        let waited = waiter.join();
        assert!(waited < Duration::from_secs(1), "notify_freed should wake parked waiter promptly (waited {waited:?})");
        assert_all_waiters_zero();
    }

    #[test]
    fn slot_only_free_keeps_budget_backoff_throttled_until_last_slot_empties_page() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let breaches_before = BREACHES.load(Relaxed);
        let _arena = TestArena::open(4, (2 * PAGE) as u64);

        let mut map_a = single_virtual_map(SLOT as u64);
        let mut map_b = single_virtual_map(SLOT as u64);
        assert!(unsafe { alloc_map(map_a.as_mut_ptr()) });
        assert!(unsafe { alloc_map(map_b.as_mut_ptr()) });
        assert_eq!(map_dest(&map_a) / PAGE, map_dest(&map_b) / PAGE, "both small chunks must share one 64 KiB page");
        assert_eq!(TEST_USED.load(Relaxed), PAGE as u64);

        let mut map_big = single_virtual_map((2 * PAGE) as u64);
        reset_refusal_spin();
        for _ in 0..REFUSAL_SPIN_THRESHOLD {
            assert!(!unsafe { alloc_map(map_big.as_mut_ptr()) });
        }
        assert_eq!(TEST_STARVED.load(Relaxed), 1);

        let budget_epoch_before = BUDGET_FREE.epoch(0);
        let cpu_epoch_before = CPU_SLOT_FREE.epoch(0);
        let gpu_epoch_before = GPU_SLOT_FREE.epoch(0);

        let cpu_slot_waiter = spawn_parked_waiter(RefusalKind::CpuSlots(1), Duration::from_secs(5));
        let budget_waiter = spawn_parked_waiter(RefusalKind::Budget, Duration::from_millis(250));

        unsafe { free_map(map_a.as_mut_ptr()) };

        assert_eq!(TEST_USED.load(Relaxed), PAGE as u64, "partially occupied small page stays charged");
        assert_eq!(BUDGET_FREE.epoch(0), budget_epoch_before, "slot-only free must not advance BUDGET_FREE");
        assert_eq!(GPU_SLOT_FREE.epoch(0), gpu_epoch_before, "CPU slot-only free must not advance GPU_SLOT_FREE");
        assert_eq!(CPU_SLOT_FREE.epoch(0), cpu_epoch_before + 1, "CPU slot-only free must advance CPU_SLOT_FREE");

        let cpu_waited = cpu_slot_waiter.join();
        assert!(cpu_waited < Duration::from_secs(1));
        let budget_waited = budget_waiter.join();
        assert!(budget_waited >= Duration::from_millis(120));

        let empty_waiter = spawn_parked_waiter(RefusalKind::Budget, Duration::from_secs(5));
        unsafe { free_map(map_b.as_mut_ptr()) };
        assert_eq!(TEST_USED.load(Relaxed), 0);
        assert_eq!(BUDGET_FREE.epoch(0), budget_epoch_before + 1);
        let empty_waited = empty_waiter.join();
        assert!(empty_waited < Duration::from_secs(1));

        assert!(unsafe { alloc_map(map_big.as_mut_ptr()) });
        unsafe { free_map(map_big.as_mut_ptr()) };
        assert_eq!(TEST_USED.load(Relaxed), 0);
        assert_all_waiters_zero();
        assert_eq!(BREACHES.load(Relaxed), breaches_before);
    }

    #[test]
    fn partial_handout_budget_refusal_stays_throttled_across_unrelated_slot_churn() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let breaches_before = BREACHES.load(Relaxed);
        let _arena = TestArena::open(6, (3 * PAGE) as u64);

        let mut cpu_pinned = single_virtual_map((15 * SLOT) as u64);
        let mut gpu_pinned_a = single_physical_map((15 * SLOT) as u64);
        let mut gpu_pinned_b = single_physical_map(SLOT as u64);
        assert!(unsafe { alloc_map(cpu_pinned.as_mut_ptr()) });
        assert!(unsafe { alloc_map(gpu_pinned_a.as_mut_ptr()) });
        assert!(unsafe { alloc_map(gpu_pinned_b.as_mut_ptr()) });
        assert_eq!(TEST_USED.load(Relaxed), (2 * PAGE) as u64);

        let mut mixed = mixed_small_map((2 * SLOT) as u64, SLOT as u64);
        reset_refusal_spin();
        for _ in 0..REFUSAL_SPIN_THRESHOLD {
            assert!(!unsafe { alloc_map(mixed.as_mut_ptr()) });
        }
        assert_eq!(TEST_USED.load(Relaxed), (2 * PAGE) as u64);

        let budget_epoch_before = BUDGET_FREE.epoch(0);
        let gpu1_epoch_before = GPU_SLOT_FREE.epoch(0);

        let gpu_slot_wake = spawn_parked_waiter(RefusalKind::GpuSlots(1), Duration::from_secs(5));
        unsafe { free_map(gpu_pinned_b.as_mut_ptr()) };
        assert_eq!(BUDGET_FREE.epoch(0), budget_epoch_before);
        assert_eq!(GPU_SLOT_FREE.epoch(0), gpu1_epoch_before + 1);
        assert!(gpu_slot_wake.join() < Duration::from_secs(1));
        assert!(unsafe { alloc_map(mixed.as_mut_ptr()) });
        unsafe {
            free_map(mixed.as_mut_ptr());
            free_map(gpu_pinned_a.as_mut_ptr());
            free_map(cpu_pinned.as_mut_ptr());
        }
        assert_eq!(TEST_USED.load(Relaxed), 0);
        assert_all_waiters_zero();
        assert_eq!(BREACHES.load(Relaxed), breaches_before);
    }
}
