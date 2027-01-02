//! The pool of what is streamed ("Memory" in docs/PC_SYSTEM.md).
//!
//! The engine asks for the memory of a resource as a list: chunks for the processor, then chunks for the card, all of them or none. The console's
//! program puts every chunk together from pages of 64 KiB, at one address for each processor. Here the pool is one range of addresses, the same
//! for both, with memory where something lies in it.
//!
//! A chunk of up to 61,441 bytes takes slots of 4 KiB in a page it shares with others of its kind. A larger one takes whole pages, from an address
//! that is a multiple of the next power of two: that makes it easy to find room and to join what comes back, and wastes nothing but addresses.
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use super::memory::{self, PAGE};

const SLOT: usize = 4 << 10;
const SLOTS: u32 = (PAGE / SLOT) as u32;
/// From this size on a chunk has pages of its own.
const LARGE: u64 = 61_442;
/// The sizes of blocks: 1, 2, 4 … 2^20 pages.
const ORDERS: usize = 21;
/// How much of what came back keeps its memory for those who come next: Windows takes its time to give some and to take it.
const KEPT: usize = 256 << 20;
/// How often in a row a list may be refused before the thread that asks waits for something to come back, and how long it does. (It asks again at
/// once, and those who would give something back have to get their turn.)
const PATIENCE: u32 = 16;
const MOMENT: Duration = Duration::from_millis(1);

fn physical_memory() -> u64 {
    use windows_sys::Win32::System::SystemInformation::{GetPhysicallyInstalledSystemMemory, GlobalMemoryStatusEx, MEMORYSTATUSEX};

    // Windows can report slightly less than 24 GiB usable on a machine with 24 GiB installed.
    let mut kib = 0;
    // SAFETY: both queries write to local storage of the required size.
    unsafe {
        if GetPhysicallyInstalledSystemMemory(&mut kib) != 0 {
            return kib.saturating_mul(1024);
        }
        let mut all = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if GlobalMemoryStatusEx(&mut all) != 0 { all.ullTotalPhys } else { 0 }
    }
}

fn kept_bytes(ram: u64, asked: Option<&str>) -> usize {
    let usual = if ram >= 24 << 30 { 2 * KEPT } else { KEPT };
    asked.and_then(|v| v.trim().parse::<usize>().ok()).and_then(|mb| mb.checked_mul(1 << 20)).unwrap_or(usual)
}

// ---- The engine's list ---------------------------------------------------------------------------------------------------------------------

/// How many chunks there are for the processor and for the card (a byte each), how many slots of the processor's last one stay when the list is
/// given back (two bytes), from byte 8 on the address of the first, and from byte 16 on for each chunk three words: what it came from, where it is
/// and how many bytes it has.
#[derive(Clone, Copy)]
struct List(*mut u8);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Side {
    Processor,
    Card,
}

impl List {
    /// # Safety
    /// `at` is a whole list of the engine's, and nobody else has it while this lives.
    unsafe fn new(at: *mut u8) -> List {
        List(at)
    }

    fn read<T: Copy>(self, at: usize) -> T {
        // SAFETY: inside the list ([`Self::new`]).
        unsafe { self.0.add(at).cast::<T>().read_unaligned() }
    }

    fn write(self, at: usize, value: u64) {
        // SAFETY: inside the list ([`Self::new`]).
        unsafe { self.0.add(at).cast::<u64>().write_unaligned(value) }
    }

    fn of_processor(self) -> usize {
        usize::from(self.read::<u8>(0))
    }

    fn count(self) -> usize {
        self.of_processor() + usize::from(self.read::<u8>(1))
    }

    fn side(self, chunk: usize) -> Side {
        if chunk < self.of_processor() { Side::Processor } else { Side::Card }
    }

    /// How many slots of a chunk stay when the list goes back.
    fn stays(self, chunk: usize) -> u32 {
        if chunk + 1 == self.of_processor() { u32::from(self.read::<u16>(2)) } else { 0 }
    }

    fn address(self, chunk: usize) -> usize {
        self.read::<u64>(24 + 24 * chunk) as usize
    }

    fn bytes(self, chunk: usize) -> u64 {
        self.read(32 + 24 * chunk)
    }

    fn put(self, chunk: usize, address: usize) {
        self.write(24 + 24 * chunk, address as u64);
    }

    /// (With no chunk at all the engine takes what stands where the first would have its address.)
    fn put_first(self) {
        self.write(8, self.read(24));
    }
}

/// How many slots a chunk takes. (One of no bytes takes one, so that its address is its own.)
fn slots_of(bytes: u64) -> u32 {
    bytes.div_ceil(SLOT as u64).clamp(1, u64::from(u32::MAX)) as u32
}

/// How many pages one takes that has them for itself.
fn pages_of(bytes: u64) -> u32 {
    slots_of(bytes).div_ceil(SLOTS)
}

// ---- Room ----------------------------------------------------------------------------------------------------------------------------------

/// The pages nobody has, in blocks of powers of two that begin at multiples of their size.
struct Free([BTreeSet<u32>; ORDERS]);

impl Free {
    fn new(pages: u32) -> Free {
        let mut free = Free(std::array::from_fn(|_| BTreeSet::new()));
        let mut at = 0;
        while at < pages {
            let fits = |order: &usize| at.is_multiple_of(1 << order) && pages - at >= 1 << order;
            let order = (0..ORDERS).rev().find(fits).unwrap_or(0);
            free.0[order].insert(at);
            at += 1 << order;
        }
        free
    }

    fn order_for(pages: u32) -> usize {
        pages.checked_next_power_of_two().map_or(ORDERS, |n| n.trailing_zeros() as usize)
    }

    /// The lowest block of 2^`order` pages outside all outstanding decommits. A reservation can be
    /// in the middle of a larger buddy, or in padding that only comes back while Windows is busy.
    fn take(&mut self, order: usize, reserved: &BTreeMap<u32, u32>) -> Option<u32> {
        let first = |k: usize| {
            if reserved.is_empty() {
                return Some((*self.0[k].first()?, k));
            }
            let len = 1 << order;
            self.0[k].iter().find_map(|&block| {
                let mut at = block;
                while at < block + (1 << k) {
                    // Disjoint [start, end) runs. Only the last start below our end can hide the next fit.
                    match reserved.range(..at + len).next_back() {
                        Some((_, &end)) if at < end => at = end.next_multiple_of(len),
                        _ => return Some((at, k)),
                    }
                }
                None
            })
        };
        let (at, mut have) = (order..ORDERS).filter_map(first).min()?;
        self.0[have].remove(&(at >> have << have));
        while have > order {
            have -= 1;
            self.0[have].insert(((at >> have) ^ 1) << have);
        }
        Some(at)
    }

    fn give(&mut self, mut at: u32, mut order: usize) {
        while order + 1 < ORDERS && self.0[order].remove(&(at ^ 1 << order)) {
            at &= !(1 << order);
            order += 1;
        }
        self.0[order].insert(at);
    }
}

/// The pages that came back and still have their memory.
struct Kept {
    is: Box<[u64]>,
    pages: u32,
    /// As they came. (What is no longer kept stays in here until its turn comes.)
    order: VecDeque<(u32, u32)>,
    live: Option<Returns>,
    coalesce: bool,
    most: u32,
}

/// Repeatedly recycling the same pages used to append an unbounded history under the
/// pool lock. Link only the pages still kept. Each return remains one eviction group,
/// even if some pages in the middle have since been handed out again.
struct Returns {
    links: Box<[Link]>,
    first: u32,
    last: u32,
}

#[derive(Clone, Copy, Default)]
struct Link {
    prev: u32,
    next: u32,
    end: bool,
}

impl Returns {
    const NONE: u32 = u32::MAX;

    fn new(pages: u32) -> Self {
        Self { links: vec![Link::default(); pages as usize].into(), first: Self::NONE, last: Self::NONE }
    }

    fn push(&mut self, page: u32, end: bool) {
        if self.last == Self::NONE {
            self.first = page;
        } else {
            self.links[self.last as usize].next = page;
        }
        self.links[page as usize] = Link { prev: self.last, next: Self::NONE, end };
        self.last = page;
    }

    fn unlink(&mut self, page: u32) -> bool {
        let Link { prev, next, end } = self.links[page as usize];
        if prev == Self::NONE {
            self.first = next;
        } else {
            let before = &mut self.links[prev as usize];
            before.next = next;
            before.end |= end;
        }
        if next == Self::NONE {
            self.last = prev;
        } else {
            self.links[next as usize].prev = prev;
        }
        end
    }
}

impl Kept {
    fn new(pages: u32, most: u32) -> Kept {
        let live = super::reads::enabled("LARP_PC_STREAM_FIFO").then(|| Returns::new(pages));
        let coalesce = super::reads::enabled("LARP_PC_STREAM_COALESCE");
        Kept { is: vec![0; (pages as usize).div_ceil(64)].into(), pages: 0, order: VecDeque::new(), live, coalesce, most }
    }

    fn has(&self, page: u32) -> bool {
        self.is[(page / 64) as usize] & 1 << (page % 64) != 0
    }

    /// `pages` from `page` on are in use again. Whether all of them have memory.
    fn take(&mut self, page: u32, pages: u32) -> bool {
        let mut had = 0;
        for p in page..page + pages {
            if self.has(p) {
                if let Some(live) = &mut self.live {
                    live.unlink(p);
                }
                self.is[(p / 64) as usize] &= !(1 << (p % 64));
                had += 1;
            }
        }
        self.pages -= had;
        had == pages
    }

    /// They came back. `gone` gets those that have waited the longest, once there are too many: what is no longer kept has no memory.
    fn give(&mut self, page: u32, pages: u32, mut gone: impl FnMut(u32, u32)) {
        // Join abutting evictions before reserving their addresses for VirtualFree.
        let mut pending: Option<(u32, u32)> = None;
        let join = self.coalesce;
        self.evict(page, pages, |at, n| {
            if !join {
                return gone(at, n);
            }
            if let Some((start, len)) = pending {
                if start + len == at || at + n == start {
                    pending = Some((start.min(at), len + n));
                    return;
                }
                gone(start, len);
            }
            pending = Some((at, n));
        });
        if let Some((at, n)) = pending {
            gone(at, n);
        }
    }

    fn evict(&mut self, page: u32, pages: u32, mut gone: impl FnMut(u32, u32)) {
        for p in page..page + pages {
            self.is[(p / 64) as usize] |= 1 << (p % 64);
            if let Some(live) = &mut self.live {
                live.push(p, p + 1 == page + pages);
            }
        }
        self.pages += pages;
        if let Some(live) = &mut self.live {
            while self.pages > self.most {
                let mut first = live.first;
                loop {
                    let p = live.first;
                    let end = live.unlink(p);
                    self.is[(p / 64) as usize] &= !(1 << (p % 64));
                    self.pages -= 1;
                    if end || live.first != p + 1 {
                        gone(first, p + 1 - first);
                        first = live.first;
                    }
                    if end {
                        break;
                    }
                }
            }
            return;
        }
        self.order.push_back((page, pages));
        while self.pages > self.most {
            let Some((from, n)) = self.order.pop_front() else { return };
            let mut run = 0;
            for p in from..from + n {
                if self.has(p) {
                    self.is[(p / 64) as usize] &= !(1 << (p % 64));
                    self.pages -= 1;
                    run += 1;
                } else if run != 0 {
                    gone(p - run, run);
                    run = 0;
                }
            }
            if run != 0 {
                gone(from + n - run, run);
            }
        }
    }
}

/// The longest run of free slots in a page.
fn longest_run(used: u16) -> u32 {
    let (mut free, mut run) = (!used, 0);
    while free != 0 {
        free &= free << 1;
        run += 1;
    }
    run
}

fn mask(slot: u32, n: u32) -> u16 {
    (((1u32 << n) - 1) << slot) as u16
}

/// The first run of `n` free slots.
fn first_run(used: u16, n: u32) -> Option<u32> {
    (0..=SLOTS - n).find(|&slot| used & mask(slot, n) == 0)
}

// ---- The pool ------------------------------------------------------------------------------------------------------------------------------

/// What the engine keeps about the pool, and reads in many places: the bytes in use and the most there have been, how many there may be, and
/// whether something was refused because of that.
struct Figures {
    used: &'static AtomicU64,
    most: &'static AtomicU64,
    budget: &'static AtomicU64,
    starved: &'static AtomicU8,
}

/// Pages one chunk has for itself: a block, and how many slots of it, from the first on.
#[derive(Clone, Copy, Debug)]
struct Block {
    order: usize,
    slots: u32,
    side: Side,
}

impl Block {
    /// The pages with memory.
    fn pages(&self) -> u32 {
        self.slots.div_ceil(SLOTS)
    }
    /// The slots of the chunk in one of its pages.
    fn slots_in(&self, page: u32) -> u16 {
        mask(0, self.slots.saturating_sub(page.saturating_mul(SLOTS)).min(SLOTS))
    }
}

/// A page in slots.
#[derive(Clone, Copy, Debug)]
struct Shared {
    side: Side,
    used: u16,
}

struct Pool {
    at: usize,
    pages: u32,
    free: Free,
    kept: Kept,
    /// The lists build up work under the lock. Only the thread taking the batch runs it.
    off_lock: bool,
    smooth: bool,
    cold: Vec<(u32, u32)>,
    evicted: Vec<(u32, u32)>,
    /// All batches' outstanding decommits, by first page, with their exclusive ends.
    reserved: BTreeMap<u32, u32>,
    blocks: BTreeMap<u32, Block>,
    shared: BTreeMap<u32, Shared>,
    /// For each side and length of the longest free run: the shared pages that have it.
    room: [[BTreeSet<u32>; SLOTS as usize + 1]; 2],
    /// Blocks that came back while something is still being read into them.
    landing: Vec<(u32, usize, u32)>,
    batch_land: bool,
    figures: Figures,
    /// Whether something is being read into these bytes.
    awaited: fn(usize, usize) -> bool,
    refused_in_a_row: u32,
    counts: Counts,
}

#[derive(Default)]
struct Counts {
    out: u64,
    back: u64,
    over_budget: u64,
    no_room: u64,
    landed_late: u64,
    impossible_repeats: u64,
    lock_us: u64,
    commits: u64,
    decommits: u64,
}

impl Pool {
    fn new(at: usize, bytes: usize, figures: Figures, awaited: fn(usize, usize) -> bool) -> Pool {
        let pages = (bytes / PAGE) as u32;
        Pool {
            at,
            pages,
            free: Free::new(pages),
            kept: Kept::new(pages, (KEPT / PAGE) as u32),
            off_lock: false,
            smooth: false,
            cold: Vec::new(),
            evicted: Vec::new(),
            reserved: BTreeMap::new(),
            blocks: BTreeMap::new(),
            shared: BTreeMap::new(),
            room: std::array::from_fn(|_| std::array::from_fn(|_| BTreeSet::new())),
            landing: Vec::new(),
            batch_land: super::reads::enabled("LARP_PC_STREAM_LAND"),
            figures,
            awaited,
            refused_in_a_row: 0,
            counts: Counts::default(),
        }
    }

    fn optimize(&mut self, ram: u64, asked: Option<&str>) {
        self.off_lock = true;
        self.smooth = super::reads::enabled("LARP_PC_STREAM_SMOOTH");
        self.kept.most = (kept_bytes(ram, asked) / PAGE).min(self.pages as usize) as u32;
    }

    fn address(&self, page: u32) -> usize {
        self.at + page as usize * PAGE
    }

    fn page(&self, address: usize) -> Option<u32> {
        let page = address.checked_sub(self.at)? / PAGE;
        (page < self.pages as usize).then_some(page as u32)
    }

    /// Whether `bytes` more may be in use.
    fn allowed(&mut self, bytes: u64) -> bool {
        let yes = self.figures.used.load(Relaxed).saturating_add(bytes) <= self.figures.budget.load(Relaxed);
        if !yes {
            self.figures.starved.store(1, Relaxed);
            super::pool_size::refused();
            self.counts.over_budget += 1;
            TOTAL_OVER_BUDGET.fetch_add(1, Relaxed);
        }
        yes
    }

    /// Logs callers once per process when a refusal cannot fit even though at least a third of the pool is free.
    fn note_impossible(&mut self, promised: u64, chunks: usize, largest: u64) {
        let (used, budget) = (self.figures.used.load(Relaxed), self.figures.budget.load(Relaxed));
        let free = budget.saturating_sub(used);
        if promised > budget || (promised > free && free >= budget / 3) {
            static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                let mut frames = [std::ptr::null_mut(); 8];
                // SAFETY: local buffer of 8 pointers.
                let n = unsafe { windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace(2, 8, frames.as_mut_ptr(), std::ptr::null_mut()) } as usize;
                let base = super::base();
                let callers = frames[..n]
                    .iter()
                    .map(|&p| {
                        let addr = p as usize;
                        if base != 0 && addr >= base && addr - base < 0x1000_0000 { format!("+{:#x}", addr - base) } else { format!("{addr:#x}") }
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                tracing::warn!(
                    "streamed memory: refused request of {} MiB ({chunks} chunks, largest {} MiB) with {} of {} MiB free (further repeats counted); callers: {callers}",
                    promised >> 20,
                    largest >> 20,
                    free >> 20,
                    budget >> 20
                );
            }
            self.counts.impossible_repeats += 1;
        }
    }

    fn charge(&self, pages: u32) {
        let used = self.figures.used.fetch_add(u64::from(pages) * PAGE as u64, Relaxed);
        self.figures.most.fetch_max(used + u64::from(pages) * PAGE as u64, Relaxed);
    }

    fn discharge(&self, pages: u32) {
        self.figures.used.fetch_sub(u64::from(pages) * PAGE as u64, Relaxed);
    }

    /// 2^`order` pages, `pages` of them with memory.
    fn take(&mut self, order: usize, pages: u32) -> Option<u32> {
        if !self.batch_land {
            self.land();
        }
        let mut page = self.free.take(order, &self.reserved);
        // A read can finish during a long list. Retry before refusing the allocation.
        if self.batch_land && page.is_none() && !self.landing.is_empty() {
            self.land();
            page = self.free.take(order, &self.reserved);
        }
        let Some(page) = page else {
            self.counts.no_room += 1;
            return None;
        };
        if !self.kept.take(page, pages) {
            if self.off_lock {
                self.cold.push((page, pages));
            } else {
                self.counts.commits += 1;
                if !memory::commit(self.address(page), pages as usize * PAGE) {
                    self.free.give(page, order);
                    self.counts.no_room += 1;
                    return None;
                }
            }
        }
        self.charge(pages);
        Some(page)
    }

    /// Pages that nobody has any more.
    fn give(&mut self, page: u32, order: usize, pages: u32) {
        self.discharge(pages);
        if self.cold.contains(&(page, pages)) {
            // A failed list may have committed only part of its batch. None of these pages
            // reached the engine. Never put possibly uncommitted pages into Kept.
            self.reserved.insert(page, page + pages);
            self.evicted.push((page, pages));
            self.free.give(page, order);
        } else if (self.awaited)(self.address(page), pages as usize * PAGE) {
            self.counts.landed_late += 1;
            self.landing.push((page, order, pages));
        } else {
            self.rest(page, order, pages);
        }
    }

    fn rest(&mut self, page: u32, order: usize, pages: u32) {
        let at = self.at;
        self.kept.give(page, pages, |page, pages| {
            if self.off_lock {
                self.reserved.insert(page, page + pages);
                self.evicted.push((page, pages));
            } else {
                self.counts.decommits += 1;
                memory::empty(at + page as usize * PAGE, pages as usize * PAGE);
            }
        });
        // The buddy tree can merge immediately. Only Free::take grants ownership, and it
        // excludes every reserved span until that batch has finished decommitting.
        self.free.give(page, order);
    }

    /// Those into which nothing is read any more.
    fn land(&mut self) {
        let mut i = 0;
        while i < self.landing.len() {
            let (page, order, pages) = self.landing[i];
            if (self.awaited)(self.address(page), pages as usize * PAGE) {
                i += 1;
            } else {
                self.landing.swap_remove(i);
                self.rest(page, order, pages);
            }
        }
    }

    fn block(&mut self, bytes: u64, side: Side) -> Option<usize> {
        let pages = pages_of(bytes);
        let order = Free::order_for(pages);
        let page = self.take(order, pages)?;
        self.blocks.insert(page, Block { order, slots: slots_of(bytes), side });
        Some(self.address(page))
    }

    /// Writes down which slots of a shared page are in use; none: the page goes back.
    fn share(&mut self, page: u32, side: Side, used: u16) {
        let room = &mut self.room[side as usize];
        if let Some(before) = self.shared.get(&page) {
            room[longest_run(before.used) as usize].remove(&page);
        }
        if used == 0 {
            self.shared.remove(&page);
            self.give(page, 0, 1);
        } else {
            room[longest_run(used) as usize].insert(page);
            self.shared.insert(page, Shared { side, used });
        }
    }

    /// (`promised` bytes of the budget are for chunks still to come.)
    fn slots(&mut self, n: u32, side: Side, promised: u64) -> Option<usize> {
        // The lowest page with room for them.
        let page = (n..=SLOTS).filter_map(|run| self.room[side as usize][run as usize].first().copied()).min();
        let (page, used) = match page {
            Some(page) => (page, self.shared[&page].used),
            None if !self.allowed(PAGE as u64 + promised) => return None,
            None => (self.take(0, 1)?, 0),
        };
        let slot = first_run(used, n)?;
        self.share(page, side, used | mask(slot, n));
        Some(self.address(page) + slot as usize * SLOT)
    }

    /// Reserve all chunks and charge the full list before letting another thread in.
    fn hand_out(&mut self, list: List) -> bool {
        let chunks = 0..list.count();
        let large = chunks.clone().map(|i| list.bytes(i)).filter(|&bytes| bytes >= LARGE);
        let mut promised = large.fold(0u64, |sum, bytes| sum.saturating_add(u64::from(pages_of(bytes)) * PAGE as u64));
        if !self.allowed(promised) {
            let largest = chunks.clone().map(|i| list.bytes(i)).max().unwrap_or(0);
            self.note_impossible(promised, chunks.len(), largest);
            return false;
        }
        // Each pending range needs the readers' places lock. Scan once per list, not once
        // per chunk. Until a positive completion check the block stays out of Free.
        if self.batch_land {
            self.land();
        }
        for i in chunks {
            let (bytes, side) = (list.bytes(i), list.side(i));
            let at = if bytes < LARGE {
                self.slots(slots_of(bytes), side, promised)
            } else {
                promised -= u64::from(pages_of(bytes)) * PAGE as u64;
                self.block(bytes, side)
            };
            let Some(at) = at else {
                self.undo(list, i);
                return false;
            };
            list.put(i, at);
        }
        if self.cold.is_empty() {
            list.put_first();
            self.counts.out += 1;
        }
        true
    }

    fn undo(&mut self, list: List, count: usize) {
        for i in (0..count).rev() {
            self.back(list.address(i), slots_of(list.bytes(i)));
        }
        self.cold.clear();
    }

    /// New shared pages may serve several chunks of this list. Other lists may use their
    /// remaining slots only after the entire batch has memory.
    fn share_cold(&mut self, available: bool) {
        for &(page, _) in &self.cold {
            if let Some(shared) = self.shared.get(&page) {
                let room = &mut self.room[shared.side as usize][longest_run(shared.used) as usize];
                if available { room.insert(page); } else { room.remove(&page); }
            }
        }
    }

    /// Whether all of these slots of a page are in use.
    fn has(&self, page: u32, slots: u16) -> bool {
        let used = match self.shared.get(&page) {
            Some(shared) => shared.used,
            None => self.blocks.range(..=page).next_back().map_or(0, |(first, block)| block.slots_in(page - first)),
        };
        used & slots == slots
    }

    /// `slots` slots from `at` on go back. That is a whole chunk, or a piece of one: the engine splits some that have pages of their own, and is done
    /// with the pieces one by one.
    fn back(&mut self, at: usize, slots: u32) {
        let first = self.page(at).filter(|_| at.is_multiple_of(SLOT));
        let slot = (at % PAGE / SLOT) as u32;
        if let Some(page) = first.filter(|page| slot == 0 && self.blocks.get(page).is_some_and(|block| block.slots == slots))
            && let Some(block) = self.blocks.remove(&page)
        {
            return self.give(page, block.order, block.pages());
        }
        // Page by page.
        let pieces = |page: u32| {
            (0..(slot + slots).div_ceil(SLOTS)).map(move |i| {
                let from = if i == 0 { slot } else { 0 };
                (page + i, mask(from, (slot + slots - i * SLOTS).min(SLOTS) - from))
            })
        };
        let Some(first) = first.filter(|&page| pieces(page).all(|(page, slots)| self.has(page, slots))) else {
            return wrong(format_args!("{slots} slots at {at:#x} come back, and not all of them are somebody's"));
        };
        for (page, slots) in pieces(first) {
            if !self.shared.contains_key(&page) {
                self.split(page);
            }
            if let Some(&Shared { side, used }) = self.shared.get(&page) {
                self.share(page, side, used & !slots);
            }
        }
    }

    /// The pages of the block a page lies in are shared ones from now on.
    fn split(&mut self, page: u32) {
        let Some((&first, &block)) = self.blocks.range(..=page).next_back() else { return };
        self.blocks.remove(&first);
        for i in 0..1 << block.order {
            // (Those at the end have no memory, and count for nothing.)
            if i < block.pages() { self.share(first + i, block.side, block.slots_in(i)) } else { self.free.give(first + i, 0) }
        }
    }

    /// All chunks of a list; of the processor's last one, what is to stay stays.
    fn give_back(&mut self, list: List) {
        for i in 0..list.count() {
            let (slots, stays) = (slots_of(list.bytes(i)), list.stays(i));
            if stays < slots {
                self.back(list.address(i) + stays as usize * SLOT, slots - stays);
            }
        }
        self.counts.back += 1;
    }
}

/// The engine and the pool do not agree. What it is about stays in use.
fn wrong(what: std::fmt::Arguments) {
    const SAID: u64 = 32;
    static COUNT: AtomicU64 = AtomicU64::new(0);
    #[cfg(test)]
    tests::WRONG.set(tests::WRONG.get() + 1);
    if COUNT.fetch_add(1, Relaxed) < SAID {
        tracing::error!("streamed memory: {what}");
    }
}

// ---- In the place of the engine's ----------------------------------------------------------------------------------------------------------

/// Where the engine keeps what it knows of the pool.
mod place {
    /// The range, once for each processor, and its size.
    pub const RANGE: [usize; 2] = [0x9E1_DAC0, 0x9E1_DAD0];
    pub const BYTES: usize = 0x9E1_DAC8;
    /// The range that was set aside when the program began, and its size.
    pub const ASIDE: usize = 0x71B_F970;
    pub const ASIDE_BYTES: usize = 0x71B_F980;
    pub const USED: usize = 0x98D_26D8;
    pub const MOST: usize = 0x75D_DB98;
    pub const BUDGET: usize = 0x9C3_E060;
    pub const STARVED: usize = 0x98D_26D0;
    /// The budgets of ten kinds of things.
    pub const SHARES: usize = 0x98D_26E0;
}

mod less;
pub(super) use less::part;

static POOL: OnceLock<Mutex<Pool>> = OnceLock::new();
static CAME_BACK: Condvar = Condvar::new();
static ASKED: OnceLock<Asked> = OnceLock::new();
static FIGURES_USED_PTR: AtomicUsize = AtomicUsize::new(0);
static FIGURES_BUDGET_PTR: AtomicUsize = AtomicUsize::new(0);
static TOTAL_OVER_BUDGET: AtomicU64 = AtomicU64::new(0);

/// Lock-free `[used_bytes, budget_bytes, cumulative_over_budget_refusals]` for `render::pressure`.
pub(super) fn pressure_sample() -> Option<[u64; 3]> {
    let used_ptr = FIGURES_USED_PTR.load(Relaxed);
    let budget_ptr = FIGURES_BUDGET_PTR.load(Relaxed);
    if used_ptr == 0 || budget_ptr == 0 {
        return None;
    }
    // SAFETY: mapped title global atomics stored once in `begin` for the lifetime of the process.
    unsafe {
        let used = (*(used_ptr as *const AtomicU64)).load(Relaxed);
        let budget = (*(budget_ptr as *const AtomicU64)).load(Relaxed);
        Some([used, budget, TOTAL_OVER_BUDGET.load(Relaxed)])
    }
}

/// What the pool has to know from others.
pub struct Asked {
    /// How large the pool is to be by the player's will, and how much memory the card has. ([`super::pool_size`].)
    pub asked: Option<u64>,
    pub card: u64,
    /// How much the engine should aim to have streamed in; nothing: as much as it wants to. (See [`lowered`].)
    pub target: Option<u64>,
    /// Whether something is being read into these bytes.
    pub awaited: fn(usize, usize) -> bool,
}

fn lock(pool: &Mutex<Pool>) -> MutexGuard<'_, Pool> {
    let since = Instant::now();
    let mut guard = pool.lock().unwrap_or_else(PoisonError::into_inner);
    guard.counts.lock_us = guard.counts.lock_us.max(since.elapsed().as_micros() as u64);
    guard
}

/// One Windows call per contiguous stretch of this batch, even across chunks.
/// Sort only the caller's private buffer, outside the pool lock. Keep the individual
/// records for rollback and reservation removal. Never include buddy padding or gaps.
fn page_runs(batch: &mut [(u32, u32)], join: bool) -> impl Iterator<Item = (u32, u32)> + '_ {
    // Single runs and ordered, separated spans can go straight through.
    let join = join && batch.windows(2).any(|pair| pair[0].0 + pair[0].1 >= pair[1].0);
    if join {
        batch.sort_unstable_by_key(|&(page, _)| page);
    }
    let mut runs = batch.iter().copied().peekable();
    std::iter::from_fn(move || {
        let (page, mut pages) = runs.next()?;
        if join {
            while let Some((_, n)) = runs.next_if(|&(next, _)| next == page + pages) {
                pages += n;
            }
        }
        Some((page, pages))
    })
}

/// Drop the lock with this batch's runs still reserved, then return them to the allocator
/// together. This also drains evictions from completed reads and failed allocations.
fn decommit<'a>(mutex: &'a Mutex<Pool>, mut pool: MutexGuard<'a, Pool>, mut empty: impl FnMut(usize, usize)) -> MutexGuard<'a, Pool> {
    if pool.evicted.is_empty() {
        return pool;
    }
    debug_assert!(pool.cold.is_empty(), "a pending list must take its commits before unlocking");
    let base = pool.at;
    let join = pool.smooth && pool.kept.coalesce;
    let mut runs = std::mem::take(&mut pool.evicted);
    drop(pool);
    let mut calls = 0;
    for (page, pages) in page_runs(&mut runs, join) {
        calls += 1;
        empty(base + page as usize * PAGE, pages as usize * PAGE);
    }
    pool = lock(mutex);
    pool.counts.decommits += calls;
    for (page, pages) in runs.drain(..) {
        let end = pool.reserved.remove(&page);
        debug_assert_eq!(end, Some(page + pages));
    }
    pool.evicted = runs;
    pool
}

/// The engine owns the list only on success. Its blocks are out of Free and any new
/// shared pages are out of the slot index while Windows commits their memory.
fn allocate(mutex: &Mutex<Pool>, list: List, commit: impl Fn(usize, usize) -> bool) -> (MutexGuard<'_, Pool>, bool) {
    let mut pool = lock(mutex);
    let (landing, refused) = (pool.landing.len(), pool.counts.no_room);
    let mut ok = pool.hand_out(list);
    // A completed read may have returned the only fitting block, now reserved by our own
    // batch. Finish that batch and try the list again before reporting a shortage.
    if !ok && pool.landing.len() < landing && !pool.evicted.is_empty() && pool.counts.no_room != refused {
        pool.counts.no_room = refused;
        pool = decommit(mutex, pool, memory::empty);
        ok = pool.hand_out(list);
    }
    if !ok || pool.cold.is_empty() {
        return (decommit(mutex, pool, memory::empty), ok);
    }
    pool.share_cold(false);
    let base = pool.at;
    let join = pool.smooth;
    let mut cold = std::mem::take(&mut pool.cold);
    drop(decommit(mutex, pool, memory::empty));
    let mut calls = 0;
    let committed = page_runs(&mut cold, join).all(|(page, pages)| {
        calls += 1;
        commit(base + page as usize * PAGE, pages as usize * PAGE)
    });
    let mut pool = lock(mutex);
    pool.counts.commits += calls;
    pool.cold = cold;
    if committed {
        pool.share_cold(true);
        pool.cold.clear();
        list.put_first();
        pool.counts.out += 1;
    } else {
        pool.counts.no_room += 1;
        pool.undo(list, list.count());
        pool = decommit(mutex, pool, memory::empty);
    }
    (pool, committed)
}

/// A budget of the engine's for one kind of thing, when it is to aim for `target` instead of the `pool` it has.
fn part_of(share: u64, target: u64, pool: u64) -> u64 {
    ((u128::from(share) * u128::from(target) / u128::from(pool)) as u64) & !(PAGE as u64 - 1)
}

/// Sets the pool up, after the engine has set its budgets.
extern "system" fn begin(bytes: usize, _memory: usize) -> bool {
    let word = |rva: usize| (super::base() + rva) as *mut u64;
    // SAFETY: variables of the engine's, which this function sets; nobody reads them before it is done.
    let (there, aside) = unsafe { (word(place::RANGE[0]).read(), [word(place::ASIDE).read(), word(place::ASIDE_BYTES).read()]) };
    if there != 0 {
        return false;
    }
    let (at, bytes) = match aside {
        [at, aside] if at != 0 && aside != 0 => (at as usize, aside as usize),
        _ => match memory::range(bytes, 0, false) {
            Some(at) => (at, bytes),
            None => return false,
        },
    };
    // SAFETY: as above; the engine reads and writes its figures word by word.
    unsafe {
        place::RANGE.iter().for_each(|&rva| word(rva).write(at as u64));
        word(place::BYTES).write(bytes as u64);
        let figure = |rva: usize| AtomicU64::from_ptr(word(rva));
        let starved = AtomicU8::from_ptr(word(place::STARVED).cast());
        let figures = Figures { used: figure(place::USED), most: figure(place::MOST), budget: figure(place::BUDGET), starved };
        FIGURES_USED_PTR.store(std::ptr::from_ref(figures.used) as usize, Relaxed);
        FIGURES_BUDGET_PTR.store(std::ptr::from_ref(figures.budget) as usize, Relaxed);
        let asked = ASKED.get();
        let own = figures.budget.load(Relaxed);
        let budget = asked.map_or(own, |asked| super::pool_size::begins(own, asked.asked, bytes as u64, asked.card));
        let shares = |target: u64, pool: u64| {
            for i in 0..10 {
                let share = figure(place::SHARES + 8 * i);
                share.store(part_of(share.load(Relaxed), target, pool), Relaxed);
            }
        };
        if budget > own {
            shares(budget, own);
            figures.budget.store(budget, Relaxed);
            tracing::info!("streamed memory: a pool of {} MiB in the place of the engine's {} MiB, for the card has room", budget >> 20, own >> 20);
        }
        // The engine shows less detail of what matters least of a kind that is over its budget. The pool itself stays as large as it is: what has to
        // be there, such as a map or a phone, comes out of it too, and has nobody to make room for it.
        if let Some(target) = asked.and_then(|asked| asked.target).filter(|&target| target < budget) {
            shares(target, budget);
            tracing::info!("streamed memory: the engine aims for {} MiB, in a pool of {} MiB", target >> 20, budget >> 20);
        }
        let awaited = asked.map_or((|_, _| false) as fn(usize, usize) -> bool, |asked| asked.awaited);
        let mut pool = Pool::new(at, bytes, figures, awaited);
        if super::reads::pool_opt() {
            pool.optimize(physical_memory(), std::env::var("LARP_PC_STREAM_KEPT_MB").ok().as_deref());
        }
        tracing::info!(off_lock = pool.off_lock, kept_mib = pool.kept.most as usize * PAGE >> 20, smooth = pool.smooth, "streamed memory: pool configuration");
        POOL.set(Mutex::new(pool)).is_ok()
    }
}

/// Whether the pool is larger than so many bytes now.
pub(super) fn larger_than(bytes: u64) -> bool {
    // SAFETY: a figure of the engine's, which it reads and writes word by word too.
    super::base() != 0 && unsafe { AtomicU64::from_ptr((super::base() + place::BUDGET) as *mut u64) }.load(Relaxed) > bytes
}

/// How much of the pool is in use, and how large it is, once there is one.
pub(crate) fn stands() -> Option<[u64; 2]> {
    // SAFETY: as above.
    POOL.get().map(|_| [place::USED, place::BUDGET].map(|rva| unsafe { AtomicU64::from_ptr((super::base() + rva) as *mut u64) }.load(Relaxed)))
}

/// A frame is over. (If somebody is at the pool just now, the next one is early enough.)
pub(super) fn frame() {
    let Some(pool) = POOL.get().and_then(|pool| pool.try_lock().ok()) else { return };
    let now = pool.figures.budget.load(Relaxed);
    let used = pool.figures.used.load(Relaxed);
    let next = less::frame(now, used).unwrap_or_else(|| super::pool_size::frame(now, used));
    if next != now {
        pool.figures.budget.store(next, Relaxed);
    }
}

/// The engine wants the memory of a list. (What it passes first are the console's orders for its page tables.)
extern "system" fn hand_out(_orders: usize, list: *mut u8) -> bool {
    let Some(mutex) = POOL.get() else { return false };
    // SAFETY: the engine's list, which is this call's.
    let (mut pool, ok) = allocate(mutex, unsafe { List::new(list) }, memory::commit);
    if ok {
        pool.refused_in_a_row = 0;
        return true;
    }
    pool.refused_in_a_row += 1;
    if pool.refused_in_a_row > PATIENCE {
        drop(CAME_BACK.wait_timeout(pool, MOMENT));
    }
    false
}

/// It is done with a list.
extern "system" fn give_back(_orders: usize, list: *mut u8) {
    // SAFETY: the engine's list, which is this call's.
    let list = unsafe { List::new(list) };
    // (The renderer hears first: as soon as the pool has the memory, somebody else can get it.)
    for i in 0..list.count() {
        let (stays, bytes) = (list.stays(i) as usize * SLOT, (list.bytes(i) as usize).max(1).next_multiple_of(SLOT));
        if stays < bytes {
            crate::render::memory_goes(list.address(i) + stays, bytes - stays);
        }
    }
    if let Some(mutex) = POOL.get() {
        let mut pool = lock(mutex);
        pool.give_back(list);
        drop(decommit(mutex, pool, memory::empty));
    }
    CAME_BACK.notify_all();
}

/// Which of the console's pages lie behind an address: none do.
extern "system" fn no_pages(_address: usize, _bytes: usize) -> u32 {
    0
}

/// The engine writes the lines of the processor's cache that hold a list back to memory, if both processors have the same address for it. The
/// card gets what is streamed as a copy.
extern "system" fn nothing_to_write_back(_list: usize) {}

/// How it stands, for the log.
pub(super) fn line() -> String {
    let Some(mut pool) = POOL.get().map(lock) else { return "streamed memory: none yet".into() };
    let counts = std::mem::take(&mut pool.counts);
    let mb = |bytes: &AtomicU64| bytes.load(Relaxed) >> 20;
    let (used, budget, most) = (mb(pool.figures.used), mb(pool.figures.budget), mb(pool.figures.most));
    let kept = pool.kept.pages as usize * PAGE >> 20;
    drop(pool);
    format!(
        "streamed memory: {used} of {budget} MiB in use, {most} at the most, {kept} MiB more kept; since the last line {} lists out, {} back, {} refused for the budget and {} for want \
         of room, {} blocks came back before their data had arrived; pool_lock_max_us={} commits={} decommits={}",
        counts.out,
        counts.back,
        counts.over_budget,
        counts.no_room,
        counts.landed_late,
        counts.lock_us, counts.commits, counts.decommits,
    ) + &if counts.impossible_repeats > 0 { format!("; {} impossible requests", counts.impossible_repeats) } else { String::new() }
}

/// # Safety
/// `base` is where the game's program is mapped, of the build this is for, and nothing of it runs yet.
pub(super) unsafe fn install(base: usize, asked: Asked) -> Result<(), String> {
    let _ = ASKED.set(asked);
    let replace = |what: &str, rva: usize, entry: &[u8], ours: usize| {
        // SAFETY: a function of the build's, compared with how it begins, and ours takes what it takes.
        unsafe { larp_loader::replace(base + rva, entry, ours) }.map_err(|e| format!("the pool of what is streamed, {what} at +{rva:x}: {e}"))
    };
    replace("its beginning", 0x1E6_C110, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54], begin as *const () as usize)?;
    replace("a list out", 0x14_C640, &[0x41, 0x56, 0x56, 0x57, 0x53], hand_out as *const () as usize)?;
    replace("a list back", 0x4F8_ED40, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], give_back as *const () as usize)?;
    replace("the console's pages", 0x4FF_D920, &[0x41, 0x56, 0x56, 0x57, 0x53], no_pages as *const () as usize)?;
    replace("the cache's lines", 0x50F_75C0, &[0x48, 0x8B, 0x05, 0xF9, 0x64, 0xD2, 0x04], nothing_to_write_back as *const () as usize)
}

#[cfg(test)]
#[path = "streamed_tests.rs"]
mod tests;

#[cfg(test)]
mod return_tests {
    use super::*;

    #[test]
    fn kept_limit_uses_installed_ram_and_accepts_an_explicit_mib_count() {
        for ram in [0, 16 << 30, (24 << 30) - 1] {
            assert_eq!(kept_bytes(ram, None), 256 << 20);
        }
        assert_eq!(kept_bytes(24 << 30, None), 512 << 20);
        assert_eq!(kept_bytes(32 << 30, Some("invalid")), 512 << 20);
        assert_eq!(kept_bytes(32 << 30, Some("0")), 0);
        assert_eq!(kept_bytes(16 << 30, Some(" 384 ")), 384 << 20);
        assert_eq!(kept_bytes(0, Some(&usize::MAX.to_string())), KEPT);
    }

    fn small_pool(pages: u32, keep: u32) -> Mutex<Pool> {
        let bytes = pages as usize * PAGE;
        let figure = |n| &*Box::leak(Box::new(AtomicU64::new(n)));
        let figures = Figures { used: figure(0), most: figure(0), budget: figure(bytes as u64), starved: Box::leak(Box::new(AtomicU8::new(0))) };
        let mut pool = Pool::new(memory::range(bytes, 0, false).unwrap(), bytes, figures, |_, _| false);
        assert!(!pool.off_lock && pool.kept.most as usize * PAGE == KEPT);
        pool.optimize(24 << 30, None);
        pool.kept.most = keep;
        Mutex::new(pool)
    }

    struct Chunks(Vec<u64>);

    impl Chunks {
        fn new(sizes: &[usize]) -> Self {
            let mut words = vec![sizes.len() as u64, 0];
            for &bytes in sizes {
                words.extend([0, 0, bytes as u64]);
            }
            Self(words)
        }

        fn list(&mut self) -> List {
            // SAFETY: a complete engine list, borrowed only for the call.
            unsafe { List::new(self.0.as_mut_ptr().cast()) }
        }

        fn take(&mut self, mutex: &Mutex<Pool>) -> bool {
            allocate(mutex, self.list(), memory::commit).1
        }

        fn give(&mut self, mutex: &Mutex<Pool>, empty: impl FnMut(usize, usize)) {
            let mut pool = lock(mutex);
            pool.give_back(self.list());
            drop(decommit(mutex, pool, empty));
        }
    }

    fn all_back(mutex: &Mutex<Pool>) {
        let pool = lock(mutex);
        assert_eq!(pool.figures.used.load(Relaxed), 0);
        assert!(pool.blocks.is_empty() && pool.shared.is_empty() && pool.landing.is_empty());
        assert!(pool.reserved.is_empty() && pool.evicted.is_empty() && pool.cold.is_empty());
        assert_eq!(pool.free.0, Free::new(pool.pages).0);
        assert!(pool.room.iter().flatten().all(BTreeSet::is_empty));
    }

    #[test]
    fn a_batch_joins_only_neighbors_and_reserves_every_constituent_until_done() {
        for (smooth, coalesce) in [(false, true), (true, false), (true, true)] {
            let mutex = small_pool(9, 0);
            let base = {
                let mut pool = lock(&mutex);
                pool.smooth = smooth;
                pool.kept.coalesce = coalesce;
                pool.at
            };
            // Allocation order is not address order. Page 7 is buddy padding.
            let mut chunks = Chunks::new(&[PAGE, 2 * PAGE, PAGE, 3 * PAGE, PAGE]);
            let original = [(0, 1), (2, 2), (1, 1), (4, 3), (8, 1)];
            let joined = [(0, 7), (8, 1)];
            let mut gap = Chunks::new(&[PAGE]);
            let mut calls = Vec::new();
            assert!(chunks.take(&mutex));
            assert_eq!(lock(&mutex).counts.commits, if smooth { 2 } else { 5 });
            chunks.give(&mutex, |at, bytes| {
                assert_eq!(mutex.try_lock().unwrap().reserved.len(), original.len());
                if calls.is_empty() {
                    assert!(gap.take(&mutex));
                    assert_eq!(gap.list().address(0), base + 7 * PAGE);
                    assert!(!Chunks::new(&[PAGE]).take(&mutex));
                }
                calls.push(((at - base) / PAGE, bytes / PAGE));
                memory::empty(at, bytes);
            });
            assert_eq!(calls, if smooth && coalesce { &joined[..] } else { &original[..] });
            assert_eq!(lock(&mutex).counts.decommits, calls.len() as u64);
            gap.give(&mutex, memory::empty);
            all_back(&mutex);
        }
    }

    #[test]
    fn a_failed_merged_commit_rolls_back_shared_and_whole_chunks() {
        let mutex = small_pool(9, 9);
        lock(&mutex).smooth = true;
        let mut chunks = Chunks::new(&[SLOT, 2 * PAGE, SLOT, PAGE, 3 * PAGE, PAGE]);
        let (pool, ok) = allocate(&mutex, chunks.list(), |at, bytes| {
            let pool = mutex.try_lock().unwrap();
            assert!(pool.room.iter().flatten().all(BTreeSet::is_empty));
            if at == pool.at {
                assert_eq!(bytes, 7 * PAGE);
                drop(pool);
                memory::commit(at, bytes)
            } else {
                assert_eq!((at, bytes), (pool.at + 8 * PAGE, PAGE));
                false
            }
        });
        assert!(!ok);
        assert_eq!((pool.counts.commits, pool.kept.pages, pool.counts.out), (2, 0, 0));
        drop(pool);
        all_back(&mutex);
        assert!(chunks.take(&mutex));
        chunks.give(&mutex, memory::empty);
        all_back(&mutex);
    }

    /// Time the real off-lock Windows calls and pool work. Fault in every 4 KiB
    /// before returning the lists, outside the timed sections. Alternate order
    /// on the same addresses with a 1 MiB FIFO, after one warm-up pair.
    #[test]
    #[ignore = "streaming pool commit/decommit microbenchmark"]
    fn stream_pool_churn() {
        for sizes in [[PAGE; 4], [3 * PAGE, PAGE, 2 * PAGE, PAGE], [3 * PAGE; 4]] {
            let mutex = &small_pool(256, 16);
            let mut lists: Vec<_> = (0..16).map(|_| Chunks::new(&sizes)).collect();
            let mut samples = [const { (Vec::new(), Vec::new(), Vec::new()) }; 2];
            let mut calls = [(0, 0); 2];
            for round in 0..=100 {
                for i in [round % 2, 1 - round % 2] {
                    {
                        let mut pool = lock(mutex);
                        pool.smooth = i == 1;
                        pool.counts = Counts::default();
                    }
                    let start = Instant::now();
                    for list in &mut lists {
                        assert!(list.take(mutex));
                    }
                    let taking = start.elapsed();
                    for list in &mut lists {
                        for (chunk, &bytes) in sizes.iter().enumerate() {
                            let at = list.list().address(chunk);
                            for offset in (0..bytes).step_by(SLOT) {
                                // SAFETY: this list owns the committed chunk until give.
                                unsafe { ((at + offset) as *mut u8).write_volatile(1) };
                            }
                        }
                    }
                    let start = Instant::now();
                    for list in &mut lists {
                        list.give(mutex, memory::empty);
                    }
                    let giving = start.elapsed();
                    all_back(mutex);
                    if round != 0 {
                        let pool = lock(mutex);
                        calls[i] = (pool.counts.commits, pool.counts.decommits);
                        samples[i].0.push(taking);
                        samples[i].1.push(giving);
                        samples[i].2.push(taking + giving);
                    }
                }
            }
            for (i, (take, give, total)) in samples.iter_mut().enumerate() {
                take.sort_unstable();
                give.sort_unstable();
                total.sort_unstable();
                let (commits, decommits) = calls[i];
                println!("pages={:?} smooth={i} commits={commits} decommits={decommits} take50={:?} give50={:?} median={:?} p95={:?}",
                    sizes.map(|n| n / PAGE), take[49], give[49], total[49], total[94]);
            }
        }
    }

    #[test]
    fn a_cold_shared_page_stays_private_and_a_failed_list_keeps_nothing_uncommitted() {
        let mutex = small_pool(8, 8);
        let mut chunks = Chunks::new(&[SLOT, SLOT, 2 * PAGE]);
        let (pool, ok) = allocate(&mutex, chunks.list(), |at, bytes| {
            let pool = mutex.try_lock().expect("commit must run outside the pool lock");
            assert!(pool.room.iter().flatten().all(BTreeSet::is_empty));
            drop(pool);
            bytes == PAGE && memory::commit(at, bytes)
        });
        assert!(!ok);
        assert_eq!((pool.counts.out, pool.counts.commits, pool.kept.pages), (0, 2, 0));
        drop(pool);
        all_back(&mutex);
        assert!(chunks.take(&mutex));
        let mut next = Chunks::new(&[SLOT]);
        assert!(next.take(&mutex));
        assert_eq!(next.list().address(0), chunks.list().address(0) + 2 * SLOT);
        chunks.give(&mutex, memory::empty);
        next.give(&mutex, memory::empty);
        all_back(&mutex);
    }

    #[test]
    fn a_completed_read_can_supply_the_only_block_even_with_no_cache() {
        let mutex = small_pool(4, 0);
        let mut chunks = Chunks::new(&[4 * PAGE]);
        assert!(chunks.take(&mutex));
        lock(&mutex).awaited = |_, _| true;
        chunks.give(&mutex, |_, _| panic!("read still pending"));
        assert!(!chunks.take(&mutex));
        lock(&mutex).awaited = |_, _| false;
        assert!(chunks.take(&mutex));
        let pool = lock(&mutex);
        assert_eq!((pool.counts.no_room, pool.counts.decommits, pool.counts.commits), (1, 1, 2));
        drop(pool);
        chunks.give(&mutex, memory::empty);
        all_back(&mutex);
    }

    #[test]
    fn an_eviction_still_reserves_padding_returned_during_virtual_free() {
        let mutex = small_pool(8, 4);
        let base = lock(&mutex).at;
        let mut four = Chunks::new(&[4 * PAGE]);
        assert!(four.take(&mutex));
        four.give(&mutex, memory::empty);
        let mut three = Chunks::new(&[3 * PAGE]);
        assert!(three.take(&mutex) && four.take(&mutex));
        // The fourth page is still kept, but lies in the three-page allocation's padding.
        let mut other = Chunks::new(&[4 * PAGE, 2 * PAGE, PAGE]);
        four.give(&mutex, |at, bytes| {
            assert_eq!((at, bytes), (base + 3 * PAGE, PAGE));
            assert!(mutex.try_lock().is_ok(), "decommit must run outside the pool lock");
            three.give(&mutex, memory::empty);
            assert!(other.take(&mutex));
            assert_eq!(other.list().address(0), base + 4 * PAGE);
            assert!(!Chunks::new(&[PAGE]).take(&mutex), "the only page left is being decommitted");
            memory::empty(at, bytes);
        });
        let mut last = Chunks::new(&[PAGE]);
        assert!(last.take(&mutex));
        assert_eq!(last.list().address(0), base + 3 * PAGE);
        other.give(&mutex, memory::empty);
        last.give(&mutex, memory::empty);
        all_back(&mutex);
    }

    #[test]
    fn concurrent_returns_never_decommit_a_live_or_reissued_page() {
        use std::sync::Barrier;
        use std::thread;

        const PAGES: usize = 64;
        const THREADS: usize = 6;
        let mutex = small_pool(PAGES as u32, 5);
        let base = lock(&mutex).at;
        let owners = [const { AtomicU8::new(0) }; PAGES];
        let start = Barrier::new(THREADS);
        let mark = |at: usize, bytes: usize, from, to| {
            let first = (at - base) / PAGE;
            for owner in &owners[first..first + bytes / PAGE] {
                assert_eq!(owner.swap(to, std::sync::atomic::Ordering::SeqCst), from, "overlap at {at:#x}");
            }
        };
        thread::scope(|scope| {
            for id in 1..=THREADS as u8 {
                let (mutex, start) = (&mutex, &start);
                scope.spawn(move || {
                    start.wait();
                    for i in 0..500 {
                        let bytes = (1 + (i + id as usize) % 4) * PAGE;
                        let mut chunks = Chunks::new(&[bytes]);
                        assert!(chunks.take(mutex));
                        let at = chunks.list().address(0);
                        mark(at, bytes, 0, id);
                        // SAFETY: the list owns these committed pages until it gives them back.
                        unsafe {
                            (at as *mut u8).write(id);
                            thread::yield_now();
                            assert_eq!((at as *const u8).read(), id);
                        }
                        mark(at, bytes, id, 0);
                        chunks.give(mutex, |at, bytes| {
                            mark(at, bytes, 0, u8::MAX);
                            thread::yield_now();
                            memory::empty(at, bytes);
                            mark(at, bytes, u8::MAX, 0);
                        });
                    }
                    assert_eq!(tests::WRONG.get(), 0);
                });
            }
        });
        all_back(&mutex);
        assert!(owners.iter().all(|owner| owner.load(Relaxed) == 0));
        let pool = lock(&mutex);
        assert!(pool.counts.decommits > 0 && pool.kept.pages <= pool.kept.most);
        assert_eq!(pool.counts.out, pool.counts.back);
    }

    #[test]
    fn adjacent_evictions_share_a_decommit_without_crossing_a_live_page() {
        let mut kept = Kept::new(16, 4);
        kept.coalesce = true;
        for p in [0, 1, 3, 4] {
            kept.give(p, 1, |_, _| panic!("unexpected eviction"));
        }
        let mut gone = Vec::new();
        kept.give(8, 4, |p, n| gone.push((p, n)));
        assert_eq!(gone, [(0, 2), (3, 2)]);
    }

    #[test]
    fn repeated_reuse_leaves_no_stale_returns() {
        let mut kept = Kept::new(16, 4);
        kept.live = Some(Returns::new(16));
        let give = |kept: &mut Kept, page, pages| kept.give(page, pages, |_, _| panic!("unexpected eviction"));
        give(&mut kept, 0, 2);
        give(&mut kept, 4, 2);
        for _ in 0..10_000 {
            assert!(kept.take(0, 2));
            give(&mut kept, 0, 2);
        }
        assert!(kept.order.is_empty());
        let mut gone = Vec::new();
        kept.give(8, 1, |p, n| gone.push((p, n)));
        assert_eq!(gone, [(4, 2)], "the most recently returned pages stay");
        assert!(kept.take(0, 2) && kept.take(8, 1) && kept.pages == 0);
        let live = kept.live.unwrap();
        assert_eq!((live.first, live.last), (Returns::NONE, Returns::NONE));
    }

    #[test]
    fn fifo_matches_live_groups_through_partial_take_and_reuse() {
        const PAGES: u32 = 128;
        let mut kept = Kept::new(PAGES, 32);
        kept.live = Some(Returns::new(PAGES));
        kept.coalesce = false;
        let mut groups: VecDeque<Vec<u32>> = VecDeque::new();
        let mut seed = 17u32;
        for _ in 0..10_000 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let start = (seed >> 8) % PAGES;
            let end = (start + 1 + (seed >> 16) % 16).min(PAGES);
            let range = start..end;
            let had = range.clone().all(|p| groups.iter().any(|g| g.contains(&p)));
            assert_eq!(kept.take(start, end - start), had);
            groups.iter_mut().for_each(|g| g.retain(|p| !range.contains(p)));
            groups.retain(|g| !g.is_empty());
            if seed % 4 != 0 {
                groups.push_back(range.collect());
                let mut expected = Vec::new();
                while groups.iter().map(Vec::len).sum::<usize>() > 32 {
                    expected.extend(groups.pop_front().unwrap());
                }
                let mut gone = Vec::new();
                kept.give(start, end - start, |p, n| gone.extend(p..p + n));
                assert_eq!(gone, expected);
            }
            let mut expected = [false; PAGES as usize];
            groups.iter().flatten().for_each(|&p| expected[p as usize] = true);
            assert_eq!(kept.pages as usize, expected.iter().filter(|p| **p).count());
            assert!((0..PAGES).all(|p| kept.has(p) == expected[p as usize]));
        }
    }
}
