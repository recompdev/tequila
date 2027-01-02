//! The engine's buffers: which bytes of the title's memory have a copy on the card (`docs/PC_RENDER.md`, "Memory").
//!
//! A buffer object of the engine's names bytes of the title's memory. Most are filled by the processor alone: once, when the object is
//! made, or between a lock and its unlock. The card gets a copy then, at the same address of its own space ([`Space`]). Memory in which both
//! are to see each other's writes at any time is shown to the card where it is, and nothing is ever copied. But only what was opened for that when it
//! was new ([`pieces`]). The dents of a car are such buffers in streamed memory: they get a copy when the engine has filled them ([`Buffers::filled`]).
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap, hash_map};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::Instant;

use windows::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};

use super::dlss_inputs::says;
use super::files;
use super::rings;
use super::slow::{self, On};
use super::space::{GRANULE, ShadowBacking, Space, Wants, Written};
use crate::system::{memory, pieces};
use crate::title::get;

#[path = "../journal/taps/buffers.rs"]
pub(crate) mod tap;

/// A buffer object of the engine's as it is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen {
    address: u64,
    len: u64,
    bind: u16,
    flags: u16,
}

/// Its bind bit for constants: the object then has a view record of its own.
const CONSTANTS: u16 = 4;
/// The memory flags that say it lies inside another object's bytes.
const INSIDE: u16 = 0x2040;

impl Seen {
    /// # Safety
    /// `object` is a buffer or a texture object of the engine's, alive for the call.
    unsafe fn at(object: usize) -> Seen {
        // SAFETY: the caller's.
        unsafe {
            let bind = get::<u16>(object + 0xe);
            let len = u64::from(get::<u32>(object + 8)) * u64::from(get::<u16>(object + 0xc) & 0xfff);
            let memory = get::<u64>(object + 0x18);
            Seen {
                address: if memory == 0 && bind & CONSTANTS == 0 { get::<u64>(object + 0x38) } else { memory },
                // (What programs read as constants, vertices or indices the engine makes a multiple of 16.)
                len: if bind & 7 != 0 { len.next_multiple_of(16) } else { len },
                bind,
                flags: get::<u16>(object + 0x10),
            }
        }
    }

    fn texture(&self) -> bool {
        self.flags & 0x1f80 == 0x980
    }

    /// The processor and the card see each other's writes in this memory.
    fn coherent(&self) -> bool {
        self.flags & 3 >= 2
    }
}

/// The two ways a buffer can keep memory alive. Both indexes live under the same lock and leave it together.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Record {
    address: u64,
    len: u64,
    shown: bool,
    /// What the engine says of it ([`Seen::what`]), for the journal. (In room that lay empty: the record is no larger for it.)
    what: u32,
}

impl Record {
    // A mod edits only a prefix. The length in the registry may include
    // alignment padding, so check the original element count and stride too.
    fn handset_range(self, layout: u64, len: u64) -> bool {
        let capacity = (layout & 0xffff_ffff) * ((layout >> 32) & 0xfff);
        let bind = (layout >> 48) as u16;
        // Vertex, index and shader-readable meshlet data, never constants or UAVs.
        bind & (1 | 2 | 8) != 0 && bind & (CONSTANTS | 0x80) == 0
            && (1..=256 * 1024).contains(&len) && len <= capacity && capacity <= self.len
    }
}

/// LARP_PC_BUF_SIMD_OPT=0 restores the locked registry walks and the original diff dispatch.
fn buffer_simd_opt() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| says("LARP_PC_BUF_SIMD_OPT"))
}

/// LARP_PC_BUFFERS_V3=0 compares an unlock with a copy of the bytes sent before, instead of with a sum of each block of them.
fn buffers_v3() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| says("LARP_PC_BUFFERS_V3") && std::is_x86_feature_detected!("aes") && std::is_x86_feature_detected!("avx"))
}

/// Both hints are maintained under the owning shard lock. Neither holds a pointer to a buffer.
struct Hints {
    id: u64,
    starts: Box<[AtomicU64]>,
    retired: Box<[AtomicU64]>,
}

// Engine objects are aligned and often a fixed stride apart. Take high product bits.
fn object_hash(object: usize) -> usize {
    object.wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

impl Hints {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, Relaxed),
            starts: (0..16384).map(|_| AtomicU64::new(0)).collect(),
            retired: (0..1024).map(|_| AtomicU64::new(0)).collect(),
        }
    }

    // Streaming removes objects by start, including shown objects. Fold the title's address
    // space into 1 MiB buckets. Collisions only send us through the ordinary locked search.
    fn bucket(&self, region: u64) -> &AtomicU64 {
        &self.starts[region as usize % self.starts.len()]
    }

    fn empty(&self, address: u64, len: u64) -> bool {
        let first = address >> 20;
        let last = address.saturating_add(len.saturating_sub(1)) >> 20;
        last - first < 64 && (first..=last).all(|i| self.bucket(i).load(Acquire) == 0)
    }

    fn generation(&self, object: usize) -> &AtomicU64 {
        &self.retired[object_hash(object) >> 54]
    }

    fn remove(&self, object: usize, address: u64) {
        self.generation(object).fetch_add(1, Release);
        self.bucket(address >> 20).fetch_sub(1, Release);
    }
}

#[derive(Clone, Copy)]
struct Held {
    registry: u64,
    object: usize,
    generation: u64,
    range: (u64, u64),
}

// A small ring per set keeps successive frames' objects without shared cursor traffic.
// Removal (including streaming) revokes every thread's hit before unlocking the book.
#[derive(Default)]
struct Recent {
    slots: [Cell<Option<Held>>; 4],
    next: Cell<usize>,
}

thread_local! {
    static RECENT: [Recent; 16] = Default::default();
}

#[derive(Default)]
struct Books {
    hints: Option<Arc<Hints>>,
    by_object: HashMap<usize, Record>,
    by_address: BTreeSet<(u64, usize)>,
    held: usize,
}

impl Books {
    fn insert(&mut self, object: usize, record: Record) {
        if let Some(hints) = &self.hints {
            hints.bucket(record.address >> 20).fetch_add(1, Release);
        }
        let old = self.by_object.insert(object, record);
        debug_assert!(old.is_none(), "the old buffer must be released first");
        self.by_address.insert((record.address, object));
        self.held += usize::from(!record.shown);
    }

    fn remove(&mut self, object: usize) -> Option<Record> {
        let record = self.by_object.remove(&object)?;
        if let Some(hints) = &self.hints {
            hints.remove(object, record.address);
        }
        self.by_address.remove(&(record.address, object));
        self.held -= usize::from(!record.shown);
        Some(record)
    }

    fn drain(&mut self, address: u64, len: u64, gone: &mut Vec<(usize, Record)>) {
        let end = address.saturating_add(len.max(1));
        while let Some(&(at, object)) = self.by_address.range((address, 0)..(end, 0)).next() {
            // (The entry goes in any case, or the search would find it for ever.)
            self.by_address.remove(&(at, object));
            match self.by_object.entry(object) {
                hash_map::Entry::Occupied(e) if e.get().address == at => {
                    let record = e.remove();
                    if let Some(hints) = &self.hints {
                        hints.remove(object, record.address);
                    }
                    self.held -= usize::from(!record.shown);
                    gone.push((object, record));
                }
                // One that lies elsewhere by now stays: this memory is not its own.
                _ => tracing::warn!("PC renderer: no buffer {object:#x} at {at:#x} any more, its address is forgotten"),
            }
        }
    }
}

/// Split by object, since a remake can move to an entirely different address. The pager visits one shard at a time.
struct Registry {
    shards: Box<[Mutex<Books>]>,
    hints: Option<Arc<Hints>>,
}

impl Registry {
    fn new(sharded: bool) -> Self {
        Self::with_hints(sharded, buffer_simd_opt())
    }

    fn with_hints(sharded: bool, enabled: bool) -> Self {
        let hints = enabled.then(|| Arc::new(Hints::new()));
        let shards = (0..if sharded { 32 } else { 1 }).map(|_| Mutex::new(Books { hints: hints.clone(), ..Books::default() })).collect();
        Self { shards, hints }
    }

    fn held(&self, object: usize, wait: Option<&AtomicU64>) -> Option<(u64, u64)> {
        let lock = || timed(wait, || self.book(object).lock().unwrap_or_else(|e| e.into_inner()));
        let lookup = |b: &Books| {
            let r = b.by_object.get(&object)?;
            (!r.shown).then_some((r.address, r.len))
        };
        let Some(hints) = &self.hints else { return lookup(&lock()) };
        RECENT.with(|sets| {
            let set = &sets[object_hash(object) >> 60];
            let generation = hints.generation(object);
            for slot in &set.slots {
                if let Some(hit) = slot.get() && hit.object == object && hit.registry == hints.id && hit.generation == generation.load(Acquire) {
                    return Some(hit.range);
                }
            }
            // Sample the generation while the record cannot be removed or remade.
            let book = lock();
            let range = lookup(&book)?;
            let next = set.next.get();
            set.slots[next].set(Some(Held { registry: hints.id, object, generation: generation.load(Relaxed), range }));
            set.next.set((next + 1) % set.slots.len());
            Some(range)
        })
    }

    fn book(&self, object: usize) -> &Mutex<Books> {
        let hash = object_hash(object) >> 59;
        &self.shards[hash & (self.shards.len() - 1)]
    }

    fn drain_with(&self, address: u64, len: u64, scratch: impl FnOnce() -> Vec<(usize, Record)>) -> Vec<(usize, Record)> {
        // Test before borrowing scratch so an empty range takes no registry or scratch locks.
        if self.hints.as_ref().is_some_and(|h| h.empty(address, len)) {
            return Vec::new();
        }
        let mut gone = scratch();
        for shard in &self.shards {
            shard.lock().unwrap_or_else(|e| e.into_inner()).drain(address, len, &mut gone);
        }
        gone
    }

    #[cfg(test)]
    fn drain(&self, address: u64, len: u64) -> Vec<(usize, Record)> {
        self.drain_with(address, len, Vec::new)
    }
}

// User-space shadow comparison from Nerr 7.1 / beef-71 (Pass 12, d0e52bc, GPL-3.0-or-later).
// Compare ordinary memory only. GPU destinations invalidate overlaps before the
// write. Space stamps overlapping CPU uploads and invalidates on remaps.
// Unrelated allocations often share the same 64 KiB tile.
const SHADOW_MIN: u64 = 4 << 10;
const SHADOW_MAX: u64 = 16 << 20;
const PAGE: usize = 4096;
const CHUNK: usize = 256;
const LINE: usize = 64;
const FLUSH_SPAN: usize = 64 << 10;
const MAX_SHADOWS: usize = 1024;
const MAX_SHADOW_BYTES: u64 = 256 << 20;

// Ordinary CPU memory. LARP_PC_BUFFER_DIFF_WIDE=0 restores the smaller table and size range.
#[derive(Clone, Copy)]
struct Limits {
    min: u64,
    max: u64,
    count: usize,
    bytes: u64,
}

impl Limits {
    const WIDE: Self = Self { min: SHADOW_MIN, max: SHADOW_MAX, count: MAX_SHADOWS, bytes: MAX_SHADOW_BYTES };
    const SMALL: Self = Self { min: 16 << 10, max: 4 << 20, count: 256, bytes: 64 << 20 };
}

#[derive(Default)]
struct Shadow {
    stamp: Option<u64>,
    // Profile only: how often the former tile-wide check would have re-seeded.
    tile_stamp: Option<u64>,
    /// What the card has: the bytes, or a sum of each CHUNK of them ([`Buffers::sums`]). Only one of the two is ever filled.
    data: Vec<u8>,
    sums: Vec<u128>,
    comparisons: u32,
    dirty: u64,
    bypass: bool,
}

impl Shadow {
    fn observe(&mut self, written: u64, len: u64, direct: impl FnOnce() -> bool) {
        self.comparisons += 1;
        self.dirty += written;
        if self.comparisons == 16 {
            let threshold = if direct() { 60 } else { 85 };
            self.bypass = self.dirty * 100 > threshold * 16 * len;
            self.comparisons = 0;
            self.dirty = 0;
        }
    }
}

#[derive(Default)]
struct Entry {
    // Writers must be able to notify aliases while holding their own shadow lock.
    stamp: AtomicU64,
    shadow: Mutex<Shadow>,
}

#[derive(Default)]
struct ShadowIndex {
    by_address: BTreeMap<u64, (u64, Arc<Entry>)>,
    writable: Writable,
    // Includes reservations waiting for a second unlock. No full-table sum on a miss.
    bytes: u64,
    /// Live shadows by power of two of their length, and the most bytes one of them can have by that. The last class has no bound.
    classes: [u32; 32],
    longest: u64,
    /// Scratch for [`Shadows::remove_overlaps`]: at most an address for each shadow there may be.
    gone: Vec<u64>,
}

/// Number of live UAVs covering the bytes from each boundary to the next.
/// Adjacent equal counts are merged. If the last boundary before the end
/// starts a gap, there were writable bytes immediately before it.
#[derive(Default)]
struct Writable(BTreeMap<u64, usize>);

impl Writable {
    fn overlaps(&self, address: u64, len: u64) -> bool {
        self.0.range(..address + len).next_back().is_some_and(|(&at, &n)| n != 0 || at > address)
    }

    fn change(&mut self, address: u64, len: u64, add: bool) {
        let end = address + len;
        for at in [address, end] {
            let count = self.0.range(..=at).next_back().map_or(0, |(_, &n)| n);
            self.0.insert(at, count);
        }
        for (_, n) in self.0.range_mut(address..end) {
            if add { *n += 1 } else { *n -= 1 }
        }
        for at in [address, end] {
            if self.0[&at] == self.0.range(..at).next_back().map_or(0, |(_, &n)| n) {
                self.0.remove(&at);
            }
        }
    }
}

/// Unlike the streaming registry, count *every* region touched, including the
/// last byte of an unaligned shadow. A folded address can only add a false hit.
/// Writers are serialized by the index write lock, so no atomic RMW is needed.
struct ShadowRegions(Box<[AtomicU16]>);

impl ShadowRegions {
    const SIZE: u64 = 1 << 20;
    const SLOTS: usize = 16384;

    fn new() -> Self {
        const { assert!(MAX_SHADOWS < u16::MAX as usize && SHADOW_MAX < Self::SIZE * Self::SLOTS as u64) };
        Self((0..Self::SLOTS).map(|_| AtomicU16::new(0)).collect())
    }

    fn count(&self, region: u64) -> &AtomicU16 {
        &self.0[region as usize % Self::SLOTS]
    }

    fn change(&self, address: u64, len: u64, add: bool) {
        for region in address / Self::SIZE..=address.saturating_add(len - 1) / Self::SIZE {
            let slot = self.count(region);
            let n = slot.load(Relaxed);
            slot.store(if add { n + 1 } else { n - 1 }, Release);
        }
    }

    #[inline]
    fn empty(&self, address: u64, len: u64) -> bool {
        // A single acquire observes one point in time. Crossing a boundary,
        // including a large root UAV, always uses the original locked walk.
        len <= Self::SIZE - address % Self::SIZE && self.count(address / Self::SIZE).load(Acquire) == 0
    }
}

impl ShadowIndex {
    fn insert(&mut self, address: u64, len: u64, entry: Arc<Entry>, regions: Option<&ShadowRegions>) {
        self.remove(address, regions);
        if let Some(regions) = regions {
            regions.change(address, len, true);
        }
        self.by_address.insert(address, (len, entry));
        self.bytes += len;
        self.classes[Self::class(len)] += 1;
        self.longest = self.longest.max(Self::most(Self::class(len)));
    }

    fn remove(&mut self, address: u64, regions: Option<&ShadowRegions>) {
        if let Some((len, _)) = self.by_address.remove(&address) {
            if let Some(regions) = regions {
                regions.change(address, len, false);
            }
            self.bytes -= len;
            let class = Self::class(len);
            self.classes[class] -= 1;
            if self.classes[class] == 0 {
                self.longest = self.classes.iter().rposition(|&n| n != 0).map_or(0, Self::most);
            }
        }
    }

    fn class(len: u64) -> usize {
        (len.max(1).ilog2() as usize).min(31)
    }

    fn most(class: usize) -> u64 {
        if class == 31 { u64::MAX } else { (2 << class) - 1 }
    }
}

/// `LARP_PC_BUFFERS_OPT2=0` looks for overlaps as far back as the longest shadow allowed, and makes new lists for what goes.
fn buffers_opt2() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| says("LARP_PC_BUFFERS_OPT2"))
}

/// LARP_PC_BUFFERS_V2=0 restores Wave 8's shadow index lookups.
fn buffers_v2() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| says("LARP_PC_BUFFERS_V2"))
}

pub(super) struct Shadows {
    limits: Limits,
    opt2: bool,
    regions: Option<ShadowRegions>,
    // The initial empty registry is common during loading. No write lock for unrelated ranges.
    populated: AtomicBool,
    has_writable: AtomicBool,
    // Immutable extents let invalidation check for overlaps without locking individual entries.
    index: RwLock<ShadowIndex>,
    invalidated: AtomicU64,
}

impl Shadows {
    pub(super) fn configured() -> Option<Self> {
        says("LARP_PC_BUFFER_DIFF").then(|| Self::new(if super::screen::on("LARP_PC_BUFFER_DIFF_WIDE") { Limits::WIDE } else { Limits::SMALL }))
    }

    fn new(limits: Limits) -> Self {
        Self::with_regions(limits, buffers_v2())
    }

    fn with_regions(limits: Limits, enabled: bool) -> Self {
        Self {
            limits, opt2: buffers_opt2(), regions: enabled.then(ShadowRegions::new),
            populated: AtomicBool::new(false), has_writable: AtomicBool::new(false),
            index: RwLock::default(), invalidated: AtomicU64::new(0),
        }
    }

    #[inline]
    fn may_overlap(&self, address: u64, len: u64) -> bool {
        self.populated.load(Acquire) && !self.regions.as_ref().is_some_and(|r| r.empty(address, len))
    }

    fn entry(&self, address: u64, len: u64) -> Option<Arc<Entry>> {
        debug_assert!((self.limits.min..=self.limits.max).contains(&len));
        {
            let index = self.index.read().unwrap_or_else(|e| e.into_inner());
            match index.by_address.get(&address) {
                Some((n, entry)) if *n == len => return Some(entry.clone()),
                None if index.by_address.len() >= self.limits.count || index.bytes + len > self.limits.bytes => return None,
                _ => {}
            }
        }
        let mut index = self.index.write().unwrap_or_else(|e| e.into_inner());
        // A descriptor may have been published since shadow_backing. No new
        // reservation can slip between its invalidation and its guard.
        if index.writable.overlaps(address, len) {
            return None;
        }
        if let Some((n, entry)) = index.by_address.get(&address) && *n == len {
            return Some(entry.clone());
        }
        index.remove(address, self.regions.as_ref());
        if index.by_address.len() >= self.limits.count || index.bytes + len > self.limits.bytes {
            return None;
        }
        let entry = Arc::default();
        index.insert(address, len, Arc::clone(&entry), self.regions.as_ref());
        self.populated.store(true, Release);
        Some(entry)
    }

    /// Where a shadow that overlaps these bytes can begin. Every partial unlock, release and recorded GPU write asks, so go back no
    /// further than the longest shadow there is now, instead of passing by all that begin in the 16 MiB before.
    fn candidates(&self, index: &ShadowIndex, address: u64, len: u64) -> std::ops::Range<u64> {
        let longest = if self.opt2 { index.longest.clamp(1, self.limits.max) } else { self.limits.max };
        address.saturating_sub(longest - 1)..address.saturating_add(len.max(1))
    }

    pub(super) fn guarded(&self, address: u64, len: u64) -> bool {
        self.has_writable.load(Acquire) && self.index.read().unwrap_or_else(|e| e.into_inner()).writable.overlaps(address, len)
    }

    pub(super) fn guard(&self, address: u64, len: u64, add: bool) {
        let mut index = self.index.write().unwrap_or_else(|e| e.into_inner());
        let empty = index.writable.0.is_empty();
        index.writable.change(address, len, add);
        if empty != index.writable.0.is_empty() {
            self.has_writable.store(add, Release);
        }
        // Always publish the guard above. Only the search for old shadows can be skipped.
        if add && !index.by_address.is_empty() && !self.regions.as_ref().is_some_and(|r| r.empty(address, len)) {
            self.remove_overlaps(&mut index, address, len);
        }
    }

    /// The caller owns the destination exclusively. Include its own entry: it
    /// adopts the new stamp only after the upload and its fence have succeeded.
    pub(super) fn changed(&self, address: u64, len: u64) {
        if len == 0 || !self.may_overlap(address, len) {
            return;
        }
        let index = self.index.read().unwrap_or_else(|e| e.into_inner());
        for (&at, (n, entry)) in index.by_address.range(self.candidates(&index, address, len)) {
            if at.saturating_add(*n) > address {
                entry.stamp.fetch_add(1, Release);
            }
        }
    }

    pub(super) fn invalidate(&self, address: u64, len: u64) -> usize {
        if !self.may_overlap(address, len) {
            return 0;
        }
        let overlaps = |base: u64, n: u64| base.saturating_add(n) > address;
        let any = {
            let index = self.index.read().unwrap_or_else(|e| e.into_inner());
            index.by_address.range(self.candidates(&index, address, len)).any(|(&at, (n, _))| overlaps(at, *n))
        };
        if !any {
            return 0;
        }
        let mut index = self.index.write().unwrap_or_else(|e| e.into_inner());
        self.remove_overlaps(&mut index, address, len)
    }

    fn remove_overlaps(&self, index: &mut ShadowIndex, address: u64, len: u64) -> usize {
        let mut gone = std::mem::take(&mut index.gone);
        gone.extend(index.by_address.range(self.candidates(index, address, len))
            .filter_map(|(&at, (n, _))| (at.saturating_add(*n) > address).then_some(at)));
        let count = gone.len();
        for base in gone.drain(..) {
            index.remove(base, self.regions.as_ref());
        }
        if self.opt2 {
            index.gone = gone;
        }
        self.populated.store(!index.by_address.is_empty(), Release);
        if count != 0 {
            self.invalidated.fetch_add(count as u64, Relaxed);
        }
        count
    }
}

fn diff_candidate(s: &Seen, diff_uav: bool, limits: Limits) -> bool {
    (limits.min..=limits.max).contains(&s.len)
        && (s.flags & 0xff == 0x8d || s.bind & 7 != 0)
        && (s.bind & 0x80 == 0 || diff_uav)
        && s.flags & INSIDE == 0 && !s.coherent() && !s.texture()
}

/// Bit i names a dirty 256-byte block, including a possible short final block.
fn update_scalar(source: &[u8], shadow: &mut [u8]) -> u32 {
    let mut mask = 0;
    for (i, (src, dst)) in source.chunks(CHUNK).zip(shadow.chunks_mut(CHUNK)).enumerate() {
        if src != dst {
            dst.copy_from_slice(src);
            mask |= 1 << i;
        }
    }
    mask
}

#[cfg(target_arch = "x86_64")]
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn update_avx2_legacy(source: &[u8], shadow: &mut [u8], ahead: Option<(&[u8], &[u8])>) -> u32 {
    use std::arch::x86_64::{_MM_HINT_T0, __m256i, _mm_prefetch, _mm256_or_si256 as or, _mm256_testz_si256, _mm256_xor_si256 as xor};
    const { assert!(CHUNK == size_of::<[__m256i; 8]>()) };
    let (blocks, tail) = source.as_chunks::<CHUNK>();
    let (old, rest) = shadow.as_chunks_mut::<CHUNK>();
    let mut mask = 0;
    for (i, (src, dst)) in blocks.iter().zip(old).enumerate() {
        // Bring in both CPU streams one page ahead. Never hint past either
        // allocation, or prefetch from the card's write-combined mapping.
        if let Some((next, previous)) = ahead {
            for line in (0..CHUNK).step_by(64) {
                let at = i * CHUNK + line;
                _mm_prefetch::<_MM_HINT_T0>(next.as_ptr().wrapping_add(at).cast());
                _mm_prefetch::<_MM_HINT_T0>(previous.as_ptr().wrapping_add(at).cast());
            }
        }
        // SAFETY: both arrays contain exactly eight vectors. Either may be unaligned.
        // Keep the source vectors live through the test and store those very bytes on a miss.
        let a = unsafe { src.as_ptr().cast::<[__m256i; 8]>().read_unaligned() };
        let b = unsafe { dst.as_ptr().cast::<[__m256i; 8]>().read_unaligned() };
        let lo = or(or(xor(a[0], b[0]), xor(a[1], b[1])), or(xor(a[2], b[2]), xor(a[3], b[3])));
        let hi = or(or(xor(a[4], b[4]), xor(a[5], b[5])), or(xor(a[6], b[6]), xor(a[7], b[7])));
        let any = or(lo, hi);
        if _mm256_testz_si256(any, any) == 0 {
            // SAFETY: the same exclusive, complete block as above.
            unsafe { dst.as_mut_ptr().cast::<[__m256i; 8]>().write_unaligned(a) };
            mask |= 1 << i;
        }
    }
    mask | (update_scalar(tail, rest) << blocks.len())
}

#[cfg(target_arch = "x86_64")]
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn update_avx2(source: &[u8], shadow: &mut [u8], ahead: Option<(&[u8], &[u8])>) -> u32 {
    // SAFETY: forwarded from the caller.
    unsafe { scan_avx2::<false>(source, shadow, ahead) }.0
}

// Return the 256-byte block mask and, when requested, the 64-byte line mask.
// Reduce the XORs once per block. Only a dirty block needs individual line tests.
#[cfg(target_arch = "x86_64")]
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn scan_avx2<const LINES: bool>(source: &[u8], shadow: &mut [u8], ahead: Option<(&[u8], &[u8])>) -> (u32, u64) {
    use std::arch::x86_64::{_MM_HINT_T1, __m256i, _mm_prefetch, _mm256_or_si256 as or, _mm256_testz_si256, _mm256_xor_si256 as xor};
    type Line = [__m256i; 2];
    const { assert!(CHUNK == 4 * size_of::<Line>()) };
    let (blocks, tail) = source.as_chunks::<CHUNK>();
    let (old, rest) = shadow.as_chunks_mut::<CHUNK>();
    // Hardware stream prefetch can stop at a page boundary. Prime just the first KiB
    // of the next full CPU pages in L2, leaving the sequential scan to hardware.
    if let Some((next, previous)) = ahead {
        for at in (0..PAGE / 4).step_by(64) {
            _mm_prefetch::<_MM_HINT_T1>(next.as_ptr().wrapping_add(at).cast());
            _mm_prefetch::<_MM_HINT_T1>(previous.as_ptr().wrapping_add(at).cast());
        }
    }
    let (mut blocks_changed, mut lines) = (0, 0);
    for (i, (src, dst)) in blocks.iter().zip(old).enumerate() {
        let diff = |line| {
            // SAFETY: lines 0..4 lie entirely within each unaligned block.
            let a = unsafe { src.as_ptr().cast::<Line>().add(line).read_unaligned() };
            let b = unsafe { dst.as_ptr().cast::<Line>().add(line).read_unaligned() };
            or(xor(a[0], b[0]), xor(a[1], b[1]))
        };
        let (a, b, c, d) = (diff(0), diff(1), diff(2), diff(3));
        let any = or(or(a, b), or(c, d));
        if _mm256_testz_si256(any, any) == 0 {
            if LINES {
                let dirty = |v| u64::from(_mm256_testz_si256(v, v) == 0);
                let mask = dirty(a) | dirty(b) << 1 | dirty(c) << 2 | dirty(d) << 3;
                copy_changed(src, dst, mask);
                lines |= mask << (4 * i);
            } else {
                dst.copy_from_slice(src);
            }
            blocks_changed |= 1 << i;
        }
    }
    if LINES {
        finish_page(blocks_changed, lines, blocks.len(), tail, rest)
    } else {
        (blocks_changed | (update_scalar(tail, rest) << blocks.len()), 0)
    }
}

#[cfg(target_arch = "x86_64")]
#[inline]
#[target_feature(enable = "sse2")]
unsafe fn scan_sse2(source: &[u8], shadow: &mut [u8]) -> (u32, u64) {
    use std::arch::x86_64::{__m128i, _mm_cmpeq_epi8, _mm_movemask_epi8, _mm_or_si128 as or, _mm_setzero_si128, _mm_xor_si128 as xor};
    type Line = [__m128i; 4];
    const { assert!(CHUNK == 4 * size_of::<Line>()) };
    let (blocks, tail) = source.as_chunks::<CHUNK>();
    let (old, rest) = shadow.as_chunks_mut::<CHUNK>();
    let (mut blocks_changed, mut lines) = (0, 0);
    for (i, (src, dst)) in blocks.iter().zip(old).enumerate() {
        let diff = |line| {
            // SAFETY: lines 0..4 are wholly inside each complete block, with arbitrary alignment.
            let a = unsafe { src.as_ptr().cast::<Line>().add(line).read_unaligned() };
            let b = unsafe { dst.as_ptr().cast::<Line>().add(line).read_unaligned() };
            or(or(xor(a[0], b[0]), xor(a[1], b[1])), or(xor(a[2], b[2]), xor(a[3], b[3])))
        };
        let (a, b, c, d) = (diff(0), diff(1), diff(2), diff(3));
        let dirty = |v| u64::from(_mm_movemask_epi8(_mm_cmpeq_epi8(v, _mm_setzero_si128())) != 0xffff);
        if dirty(or(or(a, b), or(c, d))) != 0 {
            let mask = dirty(a) | dirty(b) << 1 | dirty(c) << 2 | dirty(d) << 3;
            copy_changed(src, dst, mask);
            lines |= mask << (4 * i);
            blocks_changed |= 1 << i;
        }
    }
    finish_page(blocks_changed, lines, blocks.len(), tail, rest)
}

#[inline(always)]
fn copy_changed(src: &[u8; CHUNK], dst: &mut [u8; CHUNK], mask: u64) {
    // The common sparse case copies only one line. Multiple changes use one fixed-size copy.
    if mask.is_power_of_two() {
        let i = mask.trailing_zeros() as usize;
        dst.as_chunks_mut::<LINE>().0[i] = src.as_chunks::<LINE>().0[i];
    } else {
        dst.copy_from_slice(src);
    }
}

#[inline]
fn finish_page(mut blocks: u32, mut lines: u64, full: usize, tail: &[u8], rest: &mut [u8]) -> (u32, u64) {
    for (i, (a, b)) in tail.chunks(LINE).zip(rest.chunks_mut(LINE)).enumerate() {
        if a != b {
            b.copy_from_slice(a);
            blocks |= 1 << full;
            lines |= 1 << (4 * full + i);
        }
    }
    (blocks, lines)
}

#[cfg(target_arch = "x86_64")]
fn avx512_opt() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::is_x86_feature_detected!("avx512f") && says("LARP_PC_AVX512"))
}

// Return the 256-byte block mask and, when requested, the 64-byte line mask.
// Each 64-byte cache line fits in one AVX-512F register, halving loads/XORs vs AVX2.
// Uses pure AVX-512F intrinsics (no AVX-512BW/VL).
#[cfg(target_arch = "x86_64")]
#[inline]
#[target_feature(enable = "avx512f")]
unsafe fn scan_avx512<const LINES: bool>(source: &[u8], shadow: &mut [u8], ahead: Option<(&[u8], &[u8])>) -> (u32, u64) {
    use std::arch::x86_64::{
        _MM_HINT_T1, __m512i, _mm_prefetch, _mm512_loadu_si512, _mm512_or_si512, _mm512_storeu_si512,
        _mm512_test_epi64_mask, _mm512_xor_si512,
    };
    const { assert!(CHUNK == 4 * size_of::<__m512i>() && LINE == size_of::<__m512i>()) };
    let (blocks, tail) = source.as_chunks::<CHUNK>();
    let (old, rest) = shadow.as_chunks_mut::<CHUNK>();
    if let Some((next, previous)) = ahead {
        for at in (0..PAGE / 4).step_by(64) {
            _mm_prefetch::<_MM_HINT_T1>(next.as_ptr().wrapping_add(at).cast());
            _mm_prefetch::<_MM_HINT_T1>(previous.as_ptr().wrapping_add(at).cast());
        }
    }
    let (mut blocks_changed, mut lines) = (0, 0);
    for (i, (src, dst)) in blocks.iter().zip(old).enumerate() {
        // SAFETY: each chunk is exactly 4 * 64 = 256 bytes, loaded/stored unaligned.
        unsafe {
            let sp = src.as_ptr().cast::<__m512i>();
            let dp = dst.as_mut_ptr().cast::<__m512i>();
            let s0 = _mm512_loadu_si512(sp);
            let s1 = _mm512_loadu_si512(sp.add(1));
            let s2 = _mm512_loadu_si512(sp.add(2));
            let s3 = _mm512_loadu_si512(sp.add(3));
            let d0 = _mm512_loadu_si512(dp);
            let d1 = _mm512_loadu_si512(dp.add(1));
            let d2 = _mm512_loadu_si512(dp.add(2));
            let d3 = _mm512_loadu_si512(dp.add(3));
            let x0 = _mm512_xor_si512(s0, d0);
            let x1 = _mm512_xor_si512(s1, d1);
            let x2 = _mm512_xor_si512(s2, d2);
            let x3 = _mm512_xor_si512(s3, d3);
            let any = _mm512_or_si512(_mm512_or_si512(x0, x1), _mm512_or_si512(x2, x3));
            if _mm512_test_epi64_mask(any, any) != 0 {
                if LINES {
                    let mut mask = 0u64;
                    if _mm512_test_epi64_mask(x0, x0) != 0 {
                        _mm512_storeu_si512(dp, s0);
                        mask |= 1;
                    }
                    if _mm512_test_epi64_mask(x1, x1) != 0 {
                        _mm512_storeu_si512(dp.add(1), s1);
                        mask |= 2;
                    }
                    if _mm512_test_epi64_mask(x2, x2) != 0 {
                        _mm512_storeu_si512(dp.add(2), s2);
                        mask |= 4;
                    }
                    if _mm512_test_epi64_mask(x3, x3) != 0 {
                        _mm512_storeu_si512(dp.add(3), s3);
                        mask |= 8;
                    }
                    lines |= mask << (4 * i);
                } else {
                    _mm512_storeu_si512(dp, s0);
                    _mm512_storeu_si512(dp.add(1), s1);
                    _mm512_storeu_si512(dp.add(2), s2);
                    _mm512_storeu_si512(dp.add(3), s3);
                }
                blocks_changed |= 1 << i;
            }
        }
    }
    if LINES {
        finish_page(blocks_changed, lines, blocks.len(), tail, rest)
    } else {
        (blocks_changed | (update_scalar(tail, rest) << blocks.len()), 0)
    }
}

/// Send contiguous dirty runs from the just-updated CPU shadow, even across page
/// boundaries. The destination is never a comparison source.
fn upload_dirty(source: &[u8], shadow: &mut [u8], send: impl FnMut(usize, &[u8]) -> Result<(), String>) -> Result<(), String> {
    debug_assert_eq!(source.len(), shadow.len());
    #[cfg(target_arch = "x86_64")]
    if std::is_x86_feature_detected!("avx2") {
        static OPT2: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        // Dispatch before entering AVX2 so the new loop doesn't save the legacy loop's
        // nonvolatile XMM registers. SAFETY: AVX2 checked once per unlock.
        if !*OPT2.get_or_init(|| says("LARP_PC_BUFFER_DIFF_OPT2")) {
            return unsafe { upload_avx2::<false>(source, shadow, send) };
        }
        if !buffer_simd_opt() {
            return unsafe { upload_avx2::<true>(source, shadow, send) };
        }
        if avx512_opt() {
            // SAFETY: AVX-512F checked above.
            return unsafe { upload_runs_avx512(source, shadow, send) };
        }
        // SAFETY: AVX2 checked above.
        return unsafe { upload_runs_avx2(source, shadow, send) };
    }
    #[cfg(target_arch = "x86_64")]
    if buffer_simd_opt() && std::is_x86_feature_detected!("sse2") {
        // SAFETY: SSE2 checked once per unlock.
        return upload_pages::<true>(source, shadow, |src, dst, _| unsafe { scan_sse2(src, dst) }, send);
    }
    upload_pages::<false>(source, shadow, |src, dst, _| (update_scalar(src, dst), 0), send)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f")]
unsafe fn upload_runs_avx512(source: &[u8], shadow: &mut [u8], send: impl FnMut(usize, &[u8]) -> Result<(), String>) -> Result<(), String> {
    // SAFETY: the caller checked AVX-512F support.
    upload_pages::<true>(source, shadow, |src, dst, ahead| unsafe { scan_avx512::<true>(src, dst, ahead) }, send)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn upload_runs_avx2(source: &[u8], shadow: &mut [u8], send: impl FnMut(usize, &[u8]) -> Result<(), String>) -> Result<(), String> {
    // SAFETY: the caller checked AVX2 support.
    upload_pages::<true>(source, shadow, |src, dst, ahead| unsafe { scan_avx2::<true>(src, dst, ahead) }, send)
}

// Keep the entire page loop in an AVX2 function so Windows' nonvolatile vectors are saved only once.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn upload_avx2<const OPT2: bool>(source: &[u8], shadow: &mut [u8], send: impl FnMut(usize, &[u8]) -> Result<(), String>) -> Result<(), String> {
    // SAFETY: the caller checked AVX2 support.
    if OPT2 {
        upload_pages::<false>(source, shadow, |src, dst, ahead| (unsafe { update_avx2(src, dst, ahead) }, 0), send)
    } else {
        upload_pages::<false>(source, shadow, |src, dst, ahead| (unsafe { update_avx2_legacy(src, dst, ahead) }, 0), send)
    }
}

#[inline(always)]
fn upload_pages<const TRIM: bool>(
    source: &[u8],
    shadow: &mut [u8],
    update: impl Fn(&[u8], &mut [u8], Option<(&[u8], &[u8])>) -> (u32, u64),
    mut send: impl FnMut(usize, &[u8]) -> Result<(), String>,
) -> Result<(), String> {
    const { assert!(PAGE % CHUNK == 0 && PAGE / CHUNK < u32::BITS as usize && PAGE <= FLUSH_SPAN) };
    // Bound runs by the first and last difference (after VK v0.9.2). Keep
    // 256-byte grouping across pages and the same 64 KiB split points.
    const { assert!(CHUNK == 4 * LINE && PAGE == u64::BITS as usize * LINE) };
    let (mut head, mut end_dirty) = (0, 0);
    let (mut first, mut past) = (0, 0);
    for (page, src) in source.chunks(PAGE).enumerate() {
        let base = page * PAGE;
        let end = base + src.len();
        let (current, rest) = shadow[base..].split_at_mut(src.len());
        let ahead = source.get(end..end + PAGE).zip(rest.get(..PAGE));
        let (mut dirty, lines) = update(src, current, ahead);
        while dirty != 0 {
            let start = dirty.trailing_zeros();
            let stop = start + (dirty >> start).trailing_ones();
            dirty &= u32::MAX << stop;
            let at = base + start as usize * CHUNK;
            if past != at || TRIM && first == past {
                if first < past {
                    send(first + head, &shadow[first + head..end_dirty])?;
                }
                first = at;
                if TRIM {
                    head = (lines >> (4 * start)).trailing_zeros() as usize * LINE;
                }
            }
            past = (base + stop as usize * CHUNK).min(end);
            if TRIM {
                let clean = (lines << (u64::BITS - 4 * stop)).leading_zeros() as usize * LINE;
                end_dirty = (base + stop as usize * CHUNK - clean).min(end);
            } else {
                end_dirty = past;
            }
            if past - first >= FLUSH_SPAN {
                let end = if TRIM { (first + FLUSH_SPAN).min(end_dirty) } else { first + FLUSH_SPAN };
                send(first + head, &shadow[first + head..end])?;
                first += FLUSH_SPAN;
                head = 0;
            }
        }
    }
    if first < past {
        send(first + head, &shadow[first + head..end_dirty])?;
    }
    Ok(())
}

/// A sum of one block of the title's bytes, only ever held against another of the same block. Two rounds lie between any two words of
/// a lane, so what one word changes is all over the lane before the next word comes. (`files.rs` sees textures change by a like sum of 64 bits.)
#[inline]
#[target_feature(enable = "aes,avx")]
fn block_sum(block: &[u8; CHUNK]) -> u128 {
    use std::arch::x86_64::{__m128i, _mm_aesenc_si128 as round, _mm_loadu_si128, _mm_set_epi64x, _mm_xor_si128};
    const WORD: usize = size_of::<__m128i>();
    const { assert!(CHUNK == 16 * WORD) };
    let words = block.as_chunks::<WORD>().0;
    // SAFETY: sixteen whole words, which may lie anywhere.
    let word = |i: usize| unsafe { _mm_loadu_si128(words[i].as_ptr().cast()) };
    let k = _mm_set_epi64x(0x243f_6a88_85a3_08d3, 0x1319_8a2e_0370_7344);
    let l = _mm_set_epi64x(0x4528_21e6_38d0_1377, 0x082e_fa98_ec4e_6c89);
    let mut lanes = [word(0), word(1), word(2), word(3)];
    for lane in &mut lanes {
        *lane = _mm_xor_si128(*lane, k);
    }
    for row in 1..4 {
        for (i, lane) in lanes.iter_mut().enumerate() {
            *lane = round(round(*lane, k), word(4 * row + i));
        }
    }
    let [a, b, c, d] = lanes;
    let (ab, cd) = (round(round(round(a, l), k), b), round(round(round(c, l), k), d));
    let all = round(round(round(ab, l), k), cd);
    let mut sum = 0u128;
    // SAFETY: the same sixteen bytes.
    unsafe { std::arch::x86_64::_mm_storeu_si128((&raw mut sum).cast(), round(round(all, l), k)) };
    sum
}

/// As [`block_sum`], for the end of a buffer. Its length is the entry's, so what fills the block up says nothing wrong.
#[target_feature(enable = "aes,avx")]
fn tail_sum(tail: &[u8]) -> u128 {
    let mut block = [0; CHUNK];
    block[..tail.len()].copy_from_slice(tail);
    block_sum(&block)
}

#[target_feature(enable = "aes,avx")]
fn sum_blocks(source: &[u8], sums: &mut Vec<u128>) {
    let (blocks, tail) = source.as_chunks::<CHUNK>();
    for block in blocks {
        sums.push(block_sum(block));
    }
    if !tail.is_empty() {
        sums.push(tail_sum(tail));
    }
}

/// [`upload_dirty`] with sums in place of the bytes sent before: a buffer nobody changed is read once, and nothing is read beside it but a
/// sixteenth of its length. The other copy came from memory each frame, as nobody touches it between two unlocks. Runs are of whole blocks and
/// come from the title's bytes, which are its alone until the unlock returns.
#[target_feature(enable = "aes,avx")]
fn upload_sums(source: &[u8], sums: &mut [u128], mut send: impl FnMut(usize, &[u8]) -> Result<(), String>) -> Result<(), String> {
    use std::arch::x86_64::{_MM_HINT_T0, _mm_prefetch};
    const { assert!(FLUSH_SPAN.is_multiple_of(CHUNK)) };
    debug_assert_eq!(sums.len(), source.len().div_ceil(CHUNK));
    let (blocks, tail) = source.as_chunks::<CHUNK>();
    let (mut first, mut past) = (0, 0);
    for (i, old) in sums.iter_mut().enumerate() {
        // A page ahead, where the processor's own look-ahead stops, and never past the end.
        if let Some(next) = blocks.get(i + PAGE / CHUNK) {
            for line in next.as_chunks::<LINE>().0 {
                _mm_prefetch::<_MM_HINT_T0>(line.as_ptr().cast());
            }
        }
        let new = match blocks.get(i) {
            Some(block) => block_sum(block),
            None => tail_sum(tail),
        };
        if new == *old {
            continue;
        }
        *old = new;
        let at = i * CHUNK;
        if past != at {
            if first < past {
                send(first, &source[first..past])?;
            }
            first = at;
        }
        past = (at + CHUNK).min(source.len());
        if past - first == FLUSH_SPAN {
            send(first, &source[first..past])?;
            first = past;
        }
    }
    if first < past {
        send(first, &source[first..past])?;
    }
    Ok(())
}

/// See the module.
pub(crate) struct Buffers {
    space: Arc<Space>,
    books: Registry,
    diff_uav: bool,
    /// [`buffers_v3`]: only where the processor has what [`block_sum`] needs.
    sums: bool,
    batch: bool,
    handed: bool,
    pieces: bool,
    in_place: bool,
    arena_parts: bool,
    lean_counts: bool,
    opt2: bool,
    /// Lent to one [`Self::streamed_out`] at a time. Another meanwhile makes its own.
    streamed: Mutex<Vec<(usize, Record)>>,
    profile: Option<Box<Profile>>,
    /// Looks for writes without a lock.
    unsaid: Option<super::unsaid::Unsaid>,
    /// Is told of the view record a buffer of constants was made with (the device wrote it, not the function that says so for the others).
    constants: Box<dyn Fn(usize) + Send + Sync>,
    /// Is told of bytes that the card finds somewhere else from now on ([`Space::hold`]): views of them may be there already.
    moved: Box<dyn Fn(u64, u64) + Send + Sync>,
    counts: Counts,
    whys: Mutex<HashMap<String, u64>>,
}

#[derive(Default)]
struct Counts {
    made: AtomicU64,
    gone: AtomicU64,
    remade: AtomicU64,
    stream_ranges: AtomicU64,
    /// Held objects still present at pool return. Most have already gone through `released`.
    streamed_out: AtomicU64,
    shown: AtomicU64,
    /// Coherent ones that lie beside memory of the card's: they get a copy at each unlock.
    beside: AtomicU64,
    /// Coherent ones in memory that was not opened when it was new. They get copies, too.
    streamed: AtomicU64,
    /// Those in the block of the frames' data, which is the card's memory itself.
    framed: AtomicU64,
    nowhere: AtomicU64,
    /// Those in the pool of the render targets, which only the card writes: it has memory for them, and there are no bytes to copy.
    pooled: AtomicU64,
    unlocks: AtomicU64,
    parts: AtomicU64,
    bytes: AtomicU64,
    filled: AtomicU64,
    microseconds: AtomicU64,
    already_there: AtomicU64,
    skipped: AtomicU64,
    bypasses: AtomicU64,
}

/// LARP_PC_BUFFER_PROFILE=1 breaks down the cumulative, all-thread totals. No additional clock reads in a normal run.
#[derive(Default)]
struct Profile {
    books_ns: AtomicU64,
    hold_ns: AtomicU64,
    probe_ns: AtomicU64,
    write_ns: AtomicU64,
    shadow_lock_ns: AtomicU64,
    seed_ns: AtomicU64,
    diff_ns: AtomicU64,
    span_ns: AtomicU64,
    finish_ns: AtomicU64,
    initial: AtomicU64,
    unlock: AtomicU64,
    size: [AtomicU64; 4],
    uav: AtomicU64,
    uav_guarded: AtomicU64,
    uav_skipped: AtomicU64,
    // Full uploads overlapping at least one live descriptor, by UAV bind bit.
    live_guarded: [AtomicU64; 2],
    coherent: AtomicU64,
    inside: AtomicU64,
    partial: AtomicU64,
    shadow_full: AtomicU64,
    bypassed: AtomicU64,
    seeded: AtomicU64,
    first_unlock: AtomicU64,
    stale_stamp: AtomicU64,
    seed_copy: AtomicU64,
    seed_failed: AtomicU64,
    scanned: AtomicU64,
    tile_only: AtomicU64,
    diffed: AtomicU64,
    rows: AtomicU64,
    known: AtomicU64,
    /// What came of the unlocks of each kind of buffer: its bytes, bind and memory flags.
    kinds: Mutex<HashMap<(u64, u16, u16), Kind>>,
    /// Sums of what went to pages the card may write, by address and length: whether the title said anything new.
    guarded: Mutex<HashMap<(u64, u64), Vec<u128>>>,
}

/// Names the buffers behind the totals, for whoever looks for the function of the title's that fills them.
#[derive(Default)]
struct Kind {
    unlocks: u64,
    written: u64,
    unchanged: u64,
    /// Written whole because a view for writing lies over the pages, whatever the bytes were; and how many of these said nothing new. So many
    /// could stay away at most, if the recorder told of each program that is given such a view.
    guarded: u64,
    same: u64,
}

fn timed<T>(total: Option<&AtomicU64>, f: impl FnOnce() -> T) -> T {
    let Some(total) = total else { return f() };
    let began = Instant::now();
    let result = f();
    total.fetch_add(began.elapsed().as_nanos() as u64, Relaxed);
    result
}

impl Profile {
    fn unlocked(&self, s: &Seen, partial: bool, written: u64) {
        if written == 0 {
            return;
        }
        self.unlock.fetch_add(written, Relaxed);
        let bucket = match s.len {
            ..4_096 => 0,
            ..16_384 => 1,
            ..=4_194_304 => 2,
            _ => 3,
        };
        self.size[bucket].fetch_add(written, Relaxed);
        for (yes, count) in [(s.bind & 0x80 != 0, &self.uav), (s.coherent(), &self.coherent), (s.flags & INSIDE != 0, &self.inside), (partial, &self.partial)] {
            if yes {
                count.fetch_add(written, Relaxed);
            }
        }
    }

    fn of_kind(&self, s: &Seen, tell: impl FnOnce(&mut Kind)) {
        /// Kinds there is room for.
        const KINDS: usize = 4096;
        let mut kinds = self.kinds.lock().unwrap_or_else(|e| e.into_inner());
        let key = (s.len, s.bind, s.flags);
        if kinds.len() < KINDS || kinds.contains_key(&key) {
            tell(kinds.entry(key).or_default());
        }
    }

    /// How many of the bytes an unlock sent are the same ones as at the unlock before.
    fn said_before(&self, address: u64, source: &[u8]) -> u64 {
        /// Buffers there is room for.
        const BUFFERS: usize = 256;
        let key = (address, source.len() as u64);
        let mut all = self.guarded.lock().unwrap_or_else(|e| e.into_inner());
        if all.len() >= BUFFERS && !all.contains_key(&key) {
            return 0;
        }
        let sums = all.entry(key).or_default();
        // SAFETY: the caller has seen to it that the processor has these instructions.
        unsafe {
            if sums.is_empty() {
                sum_blocks(source, sums);
                return 0;
            }
            let mut new = 0;
            let _ = upload_sums(source, sums, |_, run| {
                new += run.len() as u64;
                Ok(())
            });
            key.1 - new
        }
    }

    /// The kinds that cost most.
    fn kinds(&self) -> String {
        /// How many are told of.
        const TOLD: usize = 12;
        let kinds = self.kinds.lock().unwrap_or_else(|e| e.into_inner());
        let mut all: Vec<_> = kinds.iter().collect();
        all.sort_unstable_by_key(|(key, k)| (std::cmp::Reverse(k.written + k.unchanged), **key));
        let mib = |n: u64| n >> 20;
        let told = all.iter().take(TOLD).map(|((len, bind, flags), k)| {
            format!(
                "{len} bytes bind {bind:#x} flags {flags:#x}: {} unlocks, {} MiB written, {} unchanged, {} guarded ({} of them said before)",
                k.unlocks, mib(k.written), mib(k.unchanged), mib(k.guarded), mib(k.same)
            )
        });
        format!("; {} kinds of buffers, the most first: [{}]", all.len(), told.collect::<Vec<_>>().join("; "))
    }

    fn line(&self) -> String {
        let ms = |n: &AtomicU64| n.load(Relaxed) as f64 / 1e6;
        let mib = |n: &AtomicU64| n.load(Relaxed) >> 20;
        let spans = ms(&self.span_ns);
        let [small, medium, large, huge] = self.size.each_ref().map(mib);
        format!(
            "; buffer profile: locks {:.1} ms, hold {:.1} ms, probes {:.1} ms ({} known ranges), writes {:.1} ms; initial {} MiB, unlock {} MiB ({} inside), rows {} MiB\
             ; shadow locks {:.1} ms, seed {:.1} ms, diff {:.1} ms, finish {:.1} ms\
             ; unlock MiB by buffer size: <4K {small}, 4K-16K {medium}, 16K-4M {large}, >4M {huge}\
             ; overlapping tags: uav {}, coherent {}, inside {}, partial {}, shadow_full {}, bypassed {}, seeded {}, diffed {}\
             ; seeded MiB: first_unlock {}, stale_stamp {}, seed_copy {}, seed_failed {}\
             ; scanned {} MiB, tile_only {} MiB, uav_guarded {} MiB, uav_skipped {} MiB\
             ; live UAV overlap: non-UAV {} MiB, UAV {} MiB",
            ms(&self.books_ns), ms(&self.hold_ns), ms(&self.probe_ns), self.known.load(Relaxed), ms(&self.write_ns) + spans,
            mib(&self.initial), mib(&self.unlock), mib(&self.inside), mib(&self.rows),
            ms(&self.shadow_lock_ns), ms(&self.seed_ns), (ms(&self.diff_ns) - spans).max(0.0), ms(&self.finish_ns),
            mib(&self.uav), mib(&self.coherent), mib(&self.inside), mib(&self.partial), mib(&self.shadow_full), mib(&self.bypassed),
            mib(&self.seeded), mib(&self.diffed), mib(&self.first_unlock), mib(&self.stale_stamp), mib(&self.seed_copy),
            mib(&self.seed_failed), mib(&self.scanned), mib(&self.tile_only), mib(&self.uav_guarded), mib(&self.uav_skipped),
            mib(&self.live_guarded[0]), mib(&self.live_guarded[1])
        ) + &self.kinds()
    }
}

/// Whether the processor may read all of the bytes, of which there are some.
///
/// The game's memory comes and goes in whole pages of ours, so a byte of each is enough. (Windows has a function that says it, but it goes over all
/// the memory round the address that is of the same kind, a page at a time: up to a millisecond, and a hundred models can arrive in one frame.)
fn readable(address: u64, len: u64, permanent: bool) -> bool {
    let Some(end) = address.checked_add(len) else { return false };
    if len == 0 || permanent && pieces::committed(address as usize, len as usize) {
        return true;
    }
    let next = (address + 1).checked_next_multiple_of(GRANULE).unwrap_or(end);
    std::iter::once(address).chain((next..end).step_by(GRANULE as usize)).all(|at| files::copied(at, &mut [0]))
}

fn piece_end(address: u64) -> Option<u64> {
    pieces::end(address as usize).map(|end| end as u64)
}

/// A lock can name just the changed bytes. For a suballocation the pointer, not these offsets, says where the bytes begin.
fn part(s: &Seen, [begin, end]: [u64; 2]) -> Option<(u64, u64)> {
    (s.flags & INSIDE == 0 && begin < end && end <= s.len).then(|| (begin, end - begin))
}

/// Destination offset, source offset and length. Some locks hand out a pointer
/// *inside* the buffer. That offset is already included in the source pointer.
/// Keep explicit ranges relative to the whole for base and staging pointers.
fn unlock_range(s: &Seen, from: u64, bounds: [u64; 2], handed: u64) -> (u64, u64, u64) {
    let inside = s.flags & INSIDE != 0;
    let base = if inside { from } else { s.address };
    let offset = from.checked_sub(base).filter(|&off| off < s.len);
    if let Some((begin, len)) = part(s, bounds)
        && let Some(src) = begin.checked_sub(offset.unwrap_or(0))
    {
        return (begin, src, len);
    }
    let Some(off) = offset else { return (0, 0, s.len) };
    let remaining = s.len - off;
    if bounds[0] == bounds[1] && handed != 0 && handed <= remaining {
        let aligned = if s.bind & 7 != 0 { handed.next_multiple_of(16) } else { handed };
        return (off, 0, aligned.min(remaining));
    }
    // A malformed size or absent range must never read past an interior pointer.
    (off, 0, remaining)
}

impl Buffers {
    pub(crate) fn new(space: Arc<Space>, constants: Box<dyn Fn(usize) + Send + Sync>, moved: Box<dyn Fn(u64, u64) + Send + Sync>) -> Buffers {
        Buffers {
            space,
            books: Registry::new(says("LARP_PC_BUFFER_SHARDS")),
            diff_uav: says("LARP_PC_DIFF_UAV"),
            sums: buffers_v3(),
            batch: says("LARP_PC_BUFFER_DIFF_BATCH"),
            handed: says("LARP_PC_BUFFER_HANDED"),
            pieces: says("LARP_PC_BUFFER_PIECES"),
            in_place: says("LARP_PC_BUFFER_IN_PLACE"),
            arena_parts: says("LARP_PC_BUFFER_ARENA_PARTS"),
            lean_counts: says("LARP_PC_BUFFER_COUNTERS"),
            opt2: buffers_opt2(),
            streamed: Mutex::default(),
            profile: super::screen::on("LARP_PC_BUFFER_PROFILE").then(Box::default),
            unsaid: super::unsaid::Unsaid::configured(),
            constants,
            moved,
            counts: Counts::default(),
            whys: Mutex::default(),
        }
    }

    fn book(&self, object: usize) -> MutexGuard<'_, Books> {
        let shard = self.books.book(object);
        timed(self.profile.as_ref().map(|p| &p.books_ns), || shard.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn held(&self, object: usize) -> Option<(u64, u64)> {
        self.books.held(object, self.profile.as_ref().map(|p| &p.books_ns))
    }

    fn why(&self, whole: &str) {
        let why = whole;
        // (Without its numbers, so that it is one reason.)
        let why = why.split(" at 0x").next().unwrap_or(why);
        let mut n = self.whys.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = n.get_mut(why) {
            *c += 1;
        } else if n.len() < 50 {
            tracing::warn!(whole, "PC renderer: a buffer the card does not get (counted from here on)");
            n.insert(why.to_owned(), 1);
        }
    }

    /// What an object says, with the title's address of its memory (the processor finds the frames' data elsewhere).
    ///
    /// # Safety
    /// As [`Seen::at`].
    unsafe fn seen(&self, object: usize) -> Seen {
        // SAFETY: the caller's.
        let mut s = unsafe { Seen::at(object) };
        s.address = self.space.title_address(s.address);
        s
    }

    /// A recorded GPU write has no CPU tile stamp. Forget every shadow it can
    /// change, including neighbouring objects and aliases that start earlier.
    #[inline]
    pub(crate) fn invalidate(&self, address: u64, len: u64) {
        if let Some(shadows) = &self.space.shadows {
            shadows.invalidate(address, len);
        }
    }

    #[inline]
    pub(super) fn has_shadows(&self) -> bool {
        self.space.shadows.as_ref().is_some_and(|s| s.populated.load(Acquire))
    }

    /// A root UAV has no descriptor bounds. It can reach the remainder of
    /// the window, including bytes after an arena allocation.
    #[inline]
    pub(super) fn root_uav(&self, address: u64) {
        if address != 0 && self.has_shadows() {
            self.invalidate(address, self.space.room(address));
        }
    }

    /// # Safety
    /// As for put. The entire buffer is held, exclusively locked for writing, and backed separately.
    unsafe fn put_diffed(&self, s: &Seen, from: usize, entry: &Entry) -> u64 {
        let (address, len) = (s.address, s.len);
        // SAFETY: the caller owns this live range until unlock returns.
        let full = || unsafe { self.put(address, from, len) };
        let profile = self.profile.as_ref();
        let mut shadow = timed(profile.map(|p| &p.shadow_lock_ns), || entry.shadow.lock().unwrap_or_else(|e| e.into_inner()));
        if shadow.bypass {
            let written = full();
            if let Some(p) = profile {
                p.bypassed.fetch_add(written, Relaxed);
            }
            return written;
        }
        let n = len as usize;
        // SAFETY: the caller's CPU source. Never read the WC destination.
        let source = unsafe { std::slice::from_raw_parts(from as *const u8, n) };
        let stamp = entry.stamp.load(Acquire);
        let known = if self.sums { shadow.sums.len() == n.div_ceil(CHUNK) } else { shadow.data.len() == n };
        if shadow.stamp != Some(stamp) || !known {
            // Observe one successful unlock before reserving memory. A stale stamp always forces
            // a full upload. Seed first so Space can read the cached snapshot instead of the title again.
            let repeated = shadow.stamp.take().is_some();
            let stale = known;
            shadow.data.clear();
            shadow.sums.clear();
            let seeded = repeated && timed(profile.map(|p| &p.seed_ns), || {
                if self.sums {
                    if shadow.sums.try_reserve_exact(n.div_ceil(CHUNK)).is_err() {
                        return false;
                    }
                    // SAFETY: sums is only set where the processor has these instructions.
                    unsafe { sum_blocks(source, &mut shadow.sums) };
                    return true;
                }
                if shadow.data.try_reserve_exact(n).is_err() {
                    return false;
                }
                shadow.data.extend_from_slice(source);
                true
            });
            let written = if seeded && !self.sums {
                // SAFETY: a private copy of the entire live range.
                unsafe { self.put(address, shadow.data.as_ptr() as usize, len) }
            } else {
                full()
            };
            if written == len {
                shadow.stamp = Some(entry.stamp.load(Acquire));
            }
            if let Some(p) = profile {
                shadow.tile_stamp = self.space.stamp(address, len);
                p.seeded.fetch_add(written, Relaxed);
                // Disjoint reasons for the full upload. Only seed_copy and
                // stale_stamp actually took a snapshot (or its sums).
                let reason = match (repeated, seeded, stale) {
                    (false, _, _) => &p.first_unlock,
                    (_, false, _) => &p.seed_failed,
                    (_, _, true) => &p.stale_stamp,
                    _ => &p.seed_copy,
                };
                reason.fetch_add(written, Relaxed);
            }
            return written;
        }

        // No early exit or failed sub-write can leave a valid seed. On failure
        // drop the guard (fence + stamps) before retrying the whole upload.
        shadow.stamp = None;
        if let Some(p) = profile {
            let tile = self.space.stamp(address, len);
            if tile != shadow.tile_stamp {
                p.tile_only.fetch_add(len, Relaxed);
                shadow.tile_stamp = tile;
            }
        }
        let mut batch = Written::batch(address, len);
        let mut written = 0;
        let Shadow { data, sums, .. } = &mut *shadow;
        let result = timed(profile.map(|p| &p.diff_ns), || {
            let send = |first: usize, span: &[u8]| {
                let at = address + first as u64;
                let size = span.len() as u64;
                timed(profile.map(|p| &p.span_ns), || {
                    // SAFETY: this run is within the held range. The batch lives
                    // through the final span and publishes stamps before re-seeding.
                    unsafe {
                        if self.batch {
                            self.space.write_no_fence(&mut batch, at, span.as_ptr(), size)
                        } else {
                            self.space.write(at, span.as_ptr(), size)
                        }
                    }
                })?;
                written += size;
                Ok(())
            };
            if self.sums {
                // SAFETY: as above: the processor has these instructions.
                unsafe { upload_sums(source, sums, send) }
            } else {
                upload_dirty(source, data, send)
            }
        });
        if let Err(why) = result {
            drop(batch);
            self.why(&why);
            self.counts.bytes.fetch_add(written, Relaxed);
            return written + full();
        }
        if written != 0 {
            if self.batch {
                timed(profile.map(|p| &p.finish_ns), || self.space.finish_write_batch(batch, address, len, written));
            }
            self.counts.bytes.fetch_add(written, Relaxed);
            if let Some(p) = profile {
                shadow.tile_stamp = self.space.stamp(address, len);
                p.diffed.fetch_add(written, Relaxed);
            }
        }
        self.counts.skipped.fetch_add(len - written, Relaxed);
        if let Some(p) = profile {
            p.scanned.fetch_add(len, Relaxed);
            if s.bind & 0x80 != 0 && written < len {
                p.uav_skipped.fetch_add(len - written, Relaxed);
            }
        }
        shadow.observe(written, len, || self.space.direct_upload(address, len));
        if shadow.bypass {
            (shadow.data, shadow.sums) = (Vec::new(), Vec::new());
            self.counts.bypasses.fetch_add(1, Relaxed);
        } else {
            shadow.stamp = Some(if written == 0 { stamp } else { entry.stamp.load(Acquire) });
        }
        written
    }

    /// Copies the processor's bytes at `from` to where the card reads the title's `address`.
    ///
    /// # Safety
    /// `from` is readable for `len` bytes.
    unsafe fn put(&self, address: u64, from: usize, len: u64) -> u64 {
        // SAFETY: the caller's.
        let result = timed(self.profile.as_ref().map(|p| &p.write_ns), || unsafe { self.space.write(address, from as *const u8, len) });
        match result {
            Ok(()) => {
                self.counts.bytes.fetch_add(len, Relaxed);
                len
            }
            Err(why) => {
                self.why(&why);
                0
            }
        }
    }

    /// Re-uploads `length` modified CPU bytes at `cpu` into an already-backed GPU buffer range
    /// (the `larp_refresh` compatibility API used by character-mesh editors such as Modmee).
    pub(super) fn refresh_range(&self, cpu: u64, length: usize) -> bool {
        const MAX_REFRESH_BYTES: usize = 16 * 1024 * 1024;
        if !(1..=MAX_REFRESH_BYTES).contains(&length) {
            return false;
        }
        let len = length as u64;
        let address = self.space.title_address(cpu);
        if self.space.in_arena(address) {
            let mut probe = [0u8; 1];
            if !files::copied(cpu, &mut probe) || !files::copied(cpu + len - 1, &mut probe) {
                return false;
            }
            self.space.in_place(address, len);
            return true;
        }
        if !self.space.backed(address, len) {
            return false;
        }
        if self.shown(address, len) {
            let mut probe = [0u8; 1];
            if !files::copied(cpu, &mut probe) || !files::copied(cpu + len - 1, &mut probe) {
                return false;
            }
            self.invalidate(address, len);
            return true;
        }
        if let Some(unsaid) = &self.unsaid {
            unsaid.refreshed(address, len);
        }
        let mut data = vec![0u8; length];
        if !files::copied(cpu, &mut data) {
            return false;
        }
        self.invalidate(address, len);
        // SAFETY: `data` is an owned disjoint buffer of `length` initialized bytes.
        unsafe { self.put(address, data.as_ptr() as usize, len) == len }
    }

    /// Whether a buffer both use lies in memory that was opened for the card when it was new. Opened later, by its address, a page of streamed memory
    /// would never go back to Windows, and what others write into it at that moment could be lost.
    fn may_be_shown(&self, s: &Seen, piece: Option<u64>) -> bool {
        /// How many are told of.
        const TOLD: u64 = 8;
        let yes = if self.pieces { piece.is_some() } else { pieces::around(s.address as usize).is_some() };
        if !yes && self.counts.streamed.fetch_add(1, Relaxed) < TOLD {
            tracing::info!("PC renderer: a buffer the processor and the card both use lies in streamed memory, and gets copies: {s:x?}");
        }
        yes
    }

    /// Where the bytes of a buffer lie that both use and that has memory of the card's: its processor does not see what the card writes.
    pub(crate) fn on_card(&self, object: usize) -> Option<(u64, u64)> {
        let (record, readback) = {
            let b = self.book(object);
            let record = *b.by_object.get(&object)?;
            // SAFETY: the engine releases the object before freeing it. Keep its entry locked through the flag read.
            (record, !record.shown && unsafe { self.seen(object) }.coherent())
        };
        self.invalidate(record.address, record.len);
        readback.then_some((record.address, record.len))
    }

    fn took(&self, began: Instant) {
        let elapsed = began.elapsed();
        self.counts.microseconds.fetch_add(elapsed.as_micros() as u64, Relaxed);
        slow::spent(On::Buffers, if self.lean_counts { elapsed } else { began.elapsed() });
    }

    /// Mirror Space::write's identity check without taking a book lock. A single matching pointer proves
    /// only one granule. A longer range must also be backed in one window and match at every boundary.
    fn shown(&self, address: u64, len: u64) -> bool {
        let same = |at: u64| self.space.pointer(at) == Some(at as *mut u8);
        if !same(address) {
            return false;
        }
        let next = (address + 1).next_multiple_of(GRANULE);
        next >= address + len || (self.space.backed(address, len) && (next..address + len).step_by(GRANULE as usize).all(same))
    }

    /// The engine made a buffer, or made it again; its first bytes are in its memory.
    ///
    /// # Safety
    /// `object` is a buffer object of the engine's, alive for the call.
    pub(crate) unsafe fn created(&self, object: usize) {
        let began = Instant::now();
        // SAFETY: the caller's.
        let s = unsafe { self.seen(object) };
        if self.let_go(object) {
            self.counts.remade.fetch_add(1, Relaxed);
        }
        self.counts.made.fetch_add(1, Relaxed);
        self.invalidate(s.address, s.len);
        if self.space.in_arena(s.address) {
            self.space.in_place(s.address, s.len);
            self.counts.framed.fetch_add(1, Relaxed);
            return;
        }
        if s.texture() || s.len == 0 || !Space::holds(s.address, s.len) {
            self.counts.nowhere.fetch_add(1, Relaxed);
            if s.address != 0 && s.len != 0 && !s.texture() {
                self.why(&format!("a buffer past the space's end at {:#x}: {s:?}", s.address));
            }
            return;
        }
        tap::made(object, &s);
        // SAFETY: the caller's.
        let alone = unsafe { rings::alone(get(object + 8), get(object + 0xc), s.bind) };
        let piece = if self.pieces { piece_end(s.address) } else { None };
        let shown = if s.coherent() && !alone && self.may_be_shown(&s, piece) {
            match self.space.show(s.address, s.len, Wants::Buffer) {
                Ok(true) => {
                    self.counts.shown.fetch_add(1, Relaxed);
                    self.book(object).insert(object, Record { address: s.address, len: s.len, shown: true, what: s.what() });
                    true
                }
                Ok(false) => {
                    self.counts.beside.fetch_add(1, Relaxed);
                    false
                }
                Err(why) => {
                    self.why(&why);
                    false
                }
            }
        } else {
            false
        };
        if !shown {
            match timed(self.profile.as_ref().map(|p| &p.hold_ns), || self.space.hold(s.address, s.len)) {
                Ok(moved) => {
                    self.book(object).insert(object, Record { address: s.address, len: s.len, shown: false, what: s.what() });
                    let known = piece.is_some_and(|end| s.address + s.len <= end);
                    if memory::in_pool(s.address) {
                        self.counts.pooled.fetch_add(1, Relaxed);
                    } else if known || timed(self.profile.as_ref().map(|p| &p.probe_ns), || readable(s.address, s.len, piece.is_some())) {
                        // SAFETY: entirely in a permanent piece, or just probed. The caller keeps the bytes alive.
                        let written = unsafe { self.put(s.address, s.address as usize, s.len) };
                        if let Some(p) = &self.profile {
                            p.initial.fetch_add(written, Relaxed);
                            p.known.fetch_add(u64::from(known), Relaxed);
                        }
                    } else {
                        self.why("memory the processor cannot read");
                    }
                    if moved {
                        (self.moved)(s.address, s.len);
                    }
                }
                Err(why) => self.why(&why),
            }
        }
        self.noted(object, None);
        if s.bind & CONSTANTS != 0 {
            // SAFETY: the caller's: such an object has its record's address there.
            let record = unsafe { get::<usize>(object + 0x38) };
            if record != 0 {
                (self.constants)(record);
            }
        }
        self.took(began);
    }

    /// The processor is through with writing, by the engine's record of its lock (before the engine's own function ends that).
    ///
    /// # Safety
    /// `lock` is a lock of the engine's (64 bytes), its object and the memory it hands out alive for the call.
    pub(crate) unsafe fn unlocked(&self, lock: usize) {
        // SAFETY: the caller's.
        let object = unsafe { get::<usize>(lock + 0x30) };
        let makers = self.unsaid.as_ref().and_then(|u| u.forget(object));
        // SAFETY: the caller's.
        unsafe { self.take_unlock(lock) };
        if makers.is_some() {
            self.noted(object, makers);
        }
    }

    /// For [`super::unsaid`]: the card has this buffer as the processor does. Not where the card may write, nor what it reads in place.
    fn noted(&self, object: usize, makers: Option<Vec<usize>>) {
        let Some(unsaid) = &self.unsaid else { return };
        let Some((address, len)) = self.held(object).filter(|&(address, _)| !memory::in_pool(address)) else { return };
        // SAFETY: the engine's object, which is held, in a call of the engine's about it.
        let s = unsafe { self.seen(object) };
        if s.bind & 0x80 == 0 {
            unsaid.sent(object, address, len, [s.bind, s.flags], makers.unwrap_or_else(|| super::engine::callers(super::hooks::base().unwrap_or(0))));
        }
    }

    /// At the end of a frame: sends what the engine changed without a lock, if that is looked for.
    pub(crate) fn frame(&self) {
        if let Some(unsaid) = &self.unsaid {
            unsaid.frame(|address, bytes| {
                self.invalidate(address, bytes.len() as u64);
                // SAFETY: the bytes lent for this call.
                unsafe { self.put(address, bytes.as_ptr() as usize, bytes.len() as u64) };
            });
        }
    }

    /// # Safety
    /// As [`Self::unlocked`].
    unsafe fn take_unlock(&self, lock: usize) {
        const TO_READ: u8 = 1;
        // SAFETY: the caller's.
        let (from, object, mode) = unsafe { (get::<usize>(lock), get::<usize>(lock + 0x30), get::<u8>(lock + 0x3c)) };
        if object == 0 {
            return;
        }
        if from == 0 || mode == TO_READ {
            if self.space.shadows.is_some() && let Some((address, len)) = self.held(object) {
                self.invalidate(address, len);
            }
            return;
        }
        let began = Instant::now();
        // SAFETY: the caller's.
        let s = unsafe { self.seen(object) };
        if !s.texture() {
            // SAFETY: the caller's: the lock is open still, and to write.
            unsafe { super::long_noise::hand_over(from, object, s.len, get(lock + 0x20)) };
        }
        if self.space.in_arena(s.address) {
            // Only a lock on this very buffer can narrow the cached frame heap's write-back. In particular, keep texture rows whole.
            let range = if self.arena_parts && !s.texture() && self.space.title_address(from as u64) == s.address {
                // SAFETY: the caller's lock.
                part(&s, unsafe { get(lock + 0x20) })
            } else {
                None
            };
            let (at, len) = range.unwrap_or((0, s.len));
            self.space.in_place(s.address + at, len);
            return;
        }
        if s.texture() {
            // Rows of texels, which the card copies from where it has memory for them.
            // SAFETY: the caller's: the lock says how many bytes it handed out.
            let len = u64::from(unsafe { get::<u32>(lock + 0x18) });
            if len != 0 && self.space.backed(from as u64, len) {
                self.invalidate(from as u64, len);
                // SAFETY: the memory of the lock.
                let written = unsafe { self.put(from as u64, from, len) };
                if let Some(p) = &self.profile {
                    p.rows.fetch_add(written, Relaxed);
                }
            }
            return;
        }
        if s.len == 0 || !Space::holds(s.address, s.len) {
            return;
        }
        // SAFETY: the caller's: what was written, if the engine says it (from the first byte of the whole).
        let bounds = unsafe { get(lock + 0x20) };
        // SAFETY: the lock's byte count is a 32-bit field.
        let handed = if self.handed { u64::from(unsafe { get::<u32>(lock + 0x18) }) } else { 0 };
        let (at, src, len) = unlock_range(&s, from as u64, bounds, handed);
        let partial = len != s.len;
        let inside = s.flags & INSIDE != 0;
        self.counts.unlocks.fetch_add(1, Relaxed);
        if partial || !self.lean_counts {
            self.counts.parts.fetch_add(u64::from(partial), Relaxed);
        }
        // Coherence alone is insufficient: streamed buffers, neighbours of card memory and particle bounds
        // still need writes. A separate source does too. Never infer unchanged bytes from the CPU copy alone.
        if self.in_place && !inside && s.coherent() && from as u64 == s.address && self.shown(s.address + at, len) {
            self.invalidate(s.address + at, len);
            self.counts.already_there.fetch_add(len, Relaxed);
            self.took(began);
            return;
        }
        // (Inside another object's bytes the pointer says where.)
        let address = if inside { from as u64 } else { s.address };
        let candidate = self.space.shadows.as_ref().filter(|shadows| {
            !partial && diff_candidate(&s, self.diff_uav, shadows.limits) && !memory::in_pool(address)
                && self.held(object) == Some((address, len))
        });
        let backing = candidate.map(|_| self.space.shadow_backing(address, len));
        let shadows = candidate.filter(|_| backing == Some(ShadowBacking::Separate));
        let locks = self.profile.as_ref().map(|p| &p.shadow_lock_ns);
        let entry = shadows.and_then(|shadows| timed(locks, || shadows.entry(address, len)));
        let compared = entry.is_some();
        let written = if let Some(entry) = entry {
            // SAFETY: a complete unlock of a held CPU input. The engine owns this write window.
            unsafe { self.put_diffed(&s, from, &entry) }
        } else {
            self.invalidate(address + at, len);
            // SAFETY: the memory of the lock, or the part of it that was written.
            let written = unsafe { self.put(address + at, from + src as usize, len) };
            if let Some(p) = &self.profile {
                if shadows.is_some() {
                    p.shadow_full.fetch_add(written, Relaxed);
                } else if candidate.is_some() {
                    let uav = s.bind & 0x80 != 0;
                    if uav {
                        p.uav_guarded.fetch_add(written, Relaxed);
                    }
                    if backing == Some(ShadowBacking::Writable) {
                        p.live_guarded[usize::from(uav)].fetch_add(written, Relaxed);
                    }
                }
            }
            written
        };
        if let Some(p) = &self.profile {
            p.unlocked(&s, partial, written);
        }
        self.took(began);
        if let Some(p) = &self.profile {
            let guarded = if candidate.is_some() && shadows.is_none() { written } else { 0 };
            // (Not among the times: a run without the profile has none of it.)
            let same = if guarded != 0 && self.sums {
                // SAFETY: the whole buffer, which was just read. It is the caller's until this returns.
                p.said_before(address, unsafe { std::slice::from_raw_parts(from as *const u8, len as usize) })
            } else {
                0
            };
            p.of_kind(&s, |k| {
                k.unlocks += 1;
                k.written += written;
                k.unchanged += if compared { len.saturating_sub(written) } else { 0 };
                k.guarded += guarded;
                k.same += same;
            });
        }
    }

    /// The processor wrote a buffer's bytes without a lock (the engine's copies of vertices for its editor).
    ///
    /// # Safety
    /// As [`Self::created`].
    pub(crate) unsafe fn filled(&self, object: usize) {
        let makers = self.unsaid.as_ref().and_then(|u| u.forget(object));
        if let Some((address, len)) = self.held(object) {
            self.invalidate(address, len);
            self.counts.filled.fetch_add(1, Relaxed);
            // SAFETY: the memory of a live buffer of the engine's.
            unsafe { self.put(address, address as usize, len) };
        }
        if makers.is_some() {
            self.noted(object, makers);
        }
    }

    /// The caller holds the handset through this call. Resolve the renderer's
    /// own object record before inspecting the header. Only accept the start
    /// of its current allocation and never copy alignment padding.
    pub(super) fn handset(&self, object: usize, cpu: usize, length: usize, upload: bool) -> bool {
        let address = cpu as u64;
        let len = length as u64;
        if object < 65536 || object.checked_add(0x20).is_none() || cpu < 65536
            || cpu.checked_add(length).is_none() || !(1..=256 * 1024).contains(&length)
        {
            return false;
        }
        let mut data = Vec::new();
        if upload && data.try_reserve_exact(length).is_err() {
            return false;
        }
        let record = {
            let book = self.book(object);
            let Some(&record) = book.by_object.get(&object) else { return false };
            if record.address != address || len > record.len || files::word(object as u64 + 0x18) != Some(address) {
                return false;
            }
            let Some(layout) = files::word(object as u64 + 8) else { return false };
            if !record.handset_range(layout, len) {
                return false;
            }
            if !upload {
                return true;
            }
            // Copy while the record is live. Use the checked copy helper so
            // an unreadable streamed page returns failure to the plugin.
            if !record.shown {
                data.resize(length, 0);
                if !files::copied(address, &mut data) {
                    return false;
                }
            }
            record
        };
        if let Some(unsaid) = &self.unsaid {
            unsaid.forget(object);
        }
        // Space may block on backing changes. No book lock crosses this call.
        self.invalidate(address, len);
        if self.book(object).by_object.get(&object) != Some(&record) {
            return false;
        }
        if record.shown {
            return self.shown(address, len);
        }
        // SAFETY: data is a private snapshot of precisely len bytes.
        unsafe { self.put(address, data.as_ptr() as usize, len) == len }
    }

    /// The engine gives a buffer's memory up.
    pub(crate) fn released(&self, object: usize) {
        if self.let_go(object) {
            self.counts.gone.fetch_add(1, Relaxed);
        }
    }

    fn let_go(&self, object: usize) -> bool {
        let old = self.book(object).remove(object);
        self.retire(object, old)
    }

    /// Never wait for a readback or take Space's backing lock under a book lock.
    fn retire(&self, object: usize, old: Option<Record>) -> bool {
        rings::gone(object);
        if let Some(unsaid) = &self.unsaid {
            unsaid.forget(object);
        }
        old.iter().for_each(|record| tap::gone(object, record));
        let Some(Record { address, len, shown, .. }) = old else { return false };
        self.invalidate(address, len);
        if shown {
            self.space.no_longer(address, len);
        } else {
            self.space.let_go(address, len);
        }
        !shown
    }

    /// Streamed memory goes back: the buffers that lie in it are gone, whatever becomes of their objects.
    pub(crate) fn streamed_out(&self, address: u64, len: u64) {
        /// Objects the list keeps room for.
        const KEPT: usize = 4096;
        self.invalidate(address, len);
        self.counts.stream_ranges.fetch_add(1, Relaxed);
        let mut held = 0;
        let lent = || self.streamed.lock().unwrap_or_else(|e| e.into_inner());
        let mut gone = self.books.drain_with(address, len, || if self.opt2 { std::mem::take(&mut *lent()) } else { Vec::new() });
        // (Without a lock: see retire.)
        for (object, record) in gone.drain(..) {
            held += u64::from(self.retire(object, Some(record)));
        }
        if self.opt2 && (1..=KEPT).contains(&gone.capacity()) {
            // A list somebody else gave back meanwhile goes after the lock does.
            let _other = std::mem::replace(&mut *lent(), gone);
        }
        self.counts.streamed_out.fetch_add(held, Relaxed);
    }

    /// Every buffer there is, by address: its bytes, bind and memory flags, whether the card reads the title's own memory there, and for those
    /// that are meant to be read there what the system says of that memory.
    ///
    /// # Safety
    /// The engine makes and releases no buffer meanwhile (else a line is wrong).
    pub(crate) unsafe fn all(&self) -> String {
        let mut all = Vec::new();
        for shard in &self.books.shards {
            let b = shard.lock().unwrap_or_else(|e| e.into_inner());
            all.extend(b.by_object.iter().map(|(&o, r)| (r.address, r.len, o, r.shown)));
        }
        all.sort_unstable();
        let mut text = String::new();
        for (address, len, object, meant) in all {
            // SAFETY: the caller's: an object that is alive.
            let s = unsafe { Seen::at(object) };
            let there = self.space.pointer(address) == Some(address as *mut u8);
            text += &format!("{address:#x} +{len:#x} object {object:#x} bind {:#x} flags {:#x} {}", s.bind, s.flags, if there { "title" } else { "card" });
            if meant {
                let mut m = MEMORY_BASIC_INFORMATION::default();
                // SAFETY: a plain query into our own structure.
                unsafe { VirtualQuery(Some(address as *const _), &mut m, size_of_val(&m)) };
                text += &format!(
                    " MEANT allocation {:#x} region {:#x} +{:#x} protect {:#x} type {:#x}",
                    m.AllocationBase as usize, m.BaseAddress as usize, m.RegionSize, m.Protect.0, m.Type.0
                );
            }
            text.push('\n');
        }
        text
    }

    pub(crate) fn line(&self) -> String {
        let c = &self.counts;
        let n = |v: &AtomicU64| v.load(Relaxed);
        let (held, shown) = self.books.shards.iter().fold((0, 0), |(held, shown), shard| {
            let b = shard.lock().unwrap_or_else(|e| e.into_inner());
            (held + b.held, shown + b.by_object.len() - b.held)
        });
        format!(
            "buffers: {} made ({} shown in place, {} beside memory of the card's, {} in the frames' data, {} the card's alone, {} without memory), {} gone, {} streamed out, {held} held; {} unlocks ({} of a part), \
             {} filled; {} MiB copied, {:.1} ms; {:?}",
            n(&c.made),
            n(&c.shown),
            n(&c.beside),
            n(&c.framed),
            n(&c.pooled),
            n(&c.nowhere),
            n(&c.gone),
            n(&c.streamed_out),
            n(&c.unlocks),
            n(&c.parts),
            n(&c.filled),
            n(&c.bytes) >> 20,
            n(&c.microseconds) as f64 / 1000.0,
            self.whys.lock().unwrap_or_else(|e| e.into_inner()),
        ) + &rings::line() + &format!(
            "; {} MiB already in place; {shown} shown now, {} coherent in streamed memory, {} held replaced on remake, {} stream ranges returned",
            n(&c.already_there) >> 20, n(&c.streamed), n(&c.remade), n(&c.stream_ranges)
        )
            + &format!("; diff: {} MiB unchanged, {} shadow invalidations, {} bypasses", n(&c.skipped) >> 20, self.space.shadows.as_ref().map_or(0, |s| n(&s.invalidated)), n(&c.bypasses))
            + &self.profile.as_deref().map_or_else(String::new, Profile::line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::Gpu;
    use windows::Win32::System::Memory::{MEM_COMMIT, MEM_DECOMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};

    fn sparse_unit() -> usize {
        if buffer_simd_opt() && (!std::is_x86_feature_detected!("avx2") || says("LARP_PC_BUFFER_DIFF_OPT2")) { 64 } else { CHUNK }
    }

    /// What one changed byte sends in an unlock.
    fn unlock_unit() -> usize {
        if buffers_v3() { CHUNK } else { sparse_unit() }
    }

    fn can_sum() -> bool {
        std::is_x86_feature_detected!("aes") && std::is_x86_feature_detected!("avx")
    }

    /// Memory at an address of the title's, for good.
    fn memory(at: usize, bytes: usize) -> usize {
        // SAFETY: a plain reservation of our own.
        let p = unsafe { VirtualAlloc(Some(at as *const _), bytes, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        assert_eq!(p, at, "the place is free");
        p
    }

    fn put<T>(at: usize, value: T) {
        // SAFETY: memory of the test's.
        unsafe { (at as *mut T).write_unaligned(value) }
    }

    /// An engine's buffer: its bytes' address, count, stride, bind and memory flags.
    fn object(address: usize, count: u32, stride: u16, bind: u16, flags: u16) -> Box<[u64; 9]> {
        let o = Box::new([0u64; 9]);
        let at = o.as_ptr() as usize;
        put(at + 8, count);
        put(at + 0xc, stride);
        put(at + 0xe, bind);
        put(at + 0x10, flags);
        put(at + 0x18, address);
        o
    }

    fn lock(pointer: usize, object: usize, part: [u64; 2], mode: u8) -> Box<[u64; 8]> {
        let l = Box::new([0u64; 8]);
        let at = l.as_ptr() as usize;
        put(at, pointer);
        put(at + 0x20, part);
        put(at + 0x30, object);
        put(at + 0x3c, mode);
        l
    }

    #[test]
    fn only_valid_ranges_on_whole_objects_narrow_a_write() {
        let mut s = Seen { address: 0x1000, len: 48, bind: 1, flags: 0 };
        assert_eq!(part(&s, [0, 48]), Some((0, 48)));
        assert_eq!(part(&s, [47, 48]), Some((47, 1)));
        assert_eq!(part(&s, [3, 36]), Some((3, 33)));
        for bounds in [[0, 0], [4, 4], [47, 2], [0, 49], [4, u64::MAX]] {
            assert_eq!(part(&s, bounds), None);
        }
        for flag in [0x40, 0x2000, INSIDE] {
            s.flags = flag;
            assert_eq!(part(&s, [3, 36]), None);
        }
    }

    #[test]
    fn streaming_removes_both_kinds_and_only_starts_in_the_range() {
        for sharded in [false, true] {
            let books = Registry::new(sharded);
            for (object, address, shown) in [(1, 99, true), (2, 100, false), (3, 100, true), (4, 199, false), (5, 200, false)] {
                books.book(object).lock().unwrap().insert(object, Record { address, len: 64, shown, what: 0 });
            }
            let mut gone = books.drain(100, 100);
            gone.sort_by_key(|&(o, _)| o);
            assert_eq!(gone.iter().map(|(o, r)| (*o, r.shown)).collect::<Vec<_>>(), [(2, false), (3, true), (4, false)]);
            assert_eq!(books.shards.iter().map(|b| b.lock().unwrap().held).sum::<usize>(), 1);
            assert!(books.drain(100, 100).is_empty());
            assert_eq!(books.drain(99, 0)[0].0, 1);
            assert_eq!(books.drain(200, 1)[0].0, 5);
            assert!(books.shards.iter().all(|b| b.lock().unwrap().by_address.is_empty()));
        }
    }

    #[test]
    fn an_address_without_its_buffer_is_forgotten() {
        let mut books = Books::default();
        books.insert(1, Record { address: 100, len: 64, shown: false, what: 0 });
        books.insert(3, Record { address: 500, len: 64, shown: false, what: 0 });
        // Object 2 is gone, and object 3 lies elsewhere.
        books.by_address.extend([(90, 2), (110, 3)]);
        let mut gone = Vec::new();
        books.drain(80, 100, &mut gone);
        assert_eq!(gone, [(1, Record { address: 100, len: 64, shown: false, what: 0 })]);
        assert_eq!((books.held, &books.by_address), (1, &BTreeSet::from([(500, 3)])));
        books.drain(500, 1, &mut gone);
        assert_eq!((gone.len(), gone[1].0, books.held), (2, 3, 0));
        assert!(books.by_object.is_empty() && books.by_address.is_empty());
    }

    #[test]
    fn aligned_objects_do_not_all_wait_for_one_shard() {
        let books = Registry::new(true);
        let first = books.book(0x1000).lock().unwrap();
        let independent = (1..=256).filter(|n| books.book(n * 0x1000).try_lock().is_ok()).count();
        assert!(independent > 220);
        drop(first);
    }

    #[test]
    fn registry_hints_survive_remakes_streaming_collisions_and_other_threads() {
        let books = Registry::with_hints(true, true);
        let other = Registry::with_hints(true, true);
        let object = 0x10100;
        let a = (1 << 20) - 1;
        let b = a + (16384 << 20);
        let insert = |id, address, shown| books.book(id).lock().unwrap().insert(id, Record { address, len: PAGE as u64, shown, what: 0 });
        insert(object, a, false);
        insert(object + 1, b, true);
        assert_eq!(books.held(object, None), Some((a, PAGE as u64)));
        assert_eq!(other.held(object, None), None);
        // A cached hit leaves the time waiting for a book untouched.
        let wait = AtomicU64::new(0);
        assert_eq!(books.held(object, Some(&wait)), Some((a, PAGE as u64)));
        assert_eq!(wait.load(Relaxed), 0);
        assert!(books.drain_with(a + 1, 0, || panic!("empty range borrowed scratch")).is_empty());
        std::thread::scope(|scope| {
            scope.spawn(|| {
                assert_eq!(books.drain(a, 2)[0].0, object);
                insert(object, a + 1, true);
            });
        });
        assert_eq!(books.held(object, None), None);
        assert_eq!(books.drain(b, 0)[0].0, object + 1);
        assert!(books.hints.as_ref().unwrap().empty(a, 1));
        assert_eq!(books.drain(a, 2)[0].0, object);
        insert(object, b, false);
        assert_eq!(books.held(object, None), Some((b, PAGE as u64)));
        books.book(object).lock().unwrap().remove(object);
        assert_eq!(books.held(object, None), None);
        assert!(books.hints.as_ref().unwrap().empty(b, 1));
    }

    #[test]
    fn eight_threads_releasing_and_streaming_retire_each_object_once() {
        const N: usize = 4096;
        for sharded in [false, true] {
            let books = Registry::new(sharded);
            let ready = std::sync::Barrier::new(8);
            let removed: Vec<_> = (0..N).map(|_| AtomicU64::new(0)).collect();
            std::thread::scope(|scope| {
                for thread in 0..8 {
                    let (books, ready, removed) = (&books, &ready, &removed);
                    scope.spawn(move || {
                        let mine = (thread..N).step_by(8);
                        for i in mine.clone() {
                            let object = (i + 1) * 256;
                            let record = Record { address: 0x10000 + i as u64 * 16, len: 16, shown: i % 3 == 0, what: 0 };
                            books.book(object).lock().unwrap().insert(object, record);
                        }
                        ready.wait();
                        // Each thread returns a different contiguous chunk and races individual releases in all the chunks.
                        let address = 0x10000 + (thread * N / 8 * 16) as u64;
                        for (object, _) in books.drain(address, (N / 8 * 16) as u64) {
                            removed[object / 256 - 1].fetch_add(1, Relaxed);
                        }
                        for i in mine {
                            let object = (i + 1) * 256;
                            if books.book(object).lock().unwrap().remove(object).is_some() {
                                removed[i].fetch_add(1, Relaxed);
                            }
                        }
                    });
                }
            });
            assert!(removed.iter().all(|n| n.load(Relaxed) == 1));
            for shard in &books.shards {
                let b = shard.lock().unwrap();
                assert!(b.by_address.is_empty() && b.by_object.is_empty() && b.held == 0);
            }
        }
    }

    #[test]
    fn avx2_matches_scalar_across_unaligned_chunks_and_tails() {
        let a = vec![0x5a; PAGE + 1];
        for n in [0, 1, 31, 32, 33, 127, 128, 129, CHUNK - 1, CHUNK, CHUNK + 1, PAGE - 1, PAGE] {
            let src = &a[1..1 + n];
            for i in (0..n).step_by(31).chain(n.checked_sub(1)).chain([n]) {
                let mut b = vec![0x5a; n + 4];
                if i < n {
                    b[3 + i] ^= 1;
                }
                let mut c = b.clone();
                let mask = update_scalar(src, &mut b[3..3 + n]);
                assert_eq!(mask, if i < n { 1 << (i / CHUNK) } else { 0 });
                assert!(b.iter().all(|&x| x == 0x5a));
                if std::is_x86_feature_detected!("avx2") {
                    // SAFETY: supported instructions and equal-length slices, including short tails.
                    assert_eq!(unsafe { update_avx2(src, &mut c[3..3 + n], None) }, mask);
                    assert_eq!(b, c);
                }
            }
        }
    }

    #[test]
    #[cfg(target_arch = "x86_64")]
    fn avx512_matches_avx2_at_every_alignment_and_tail() {
        if !(std::is_x86_feature_detected!("avx512f") && std::is_x86_feature_detected!("avx2")) {
            return;
        }
        let source: Vec<_> = (0..PAGE + 64).map(|i| (i ^ (i >> 8)) as u8).collect();
        let mut expected = vec![0xcc; PAGE + 128];
        let mut actual = expected.clone();
        for from in 0..64 {
            for tail in (0..CHUNK).step_by(17).chain([CHUNK - 1]) {
                let to = 1 + (from + tail) % 64;
                let n = PAGE - CHUNK + tail;
                let src = &source[from..from + n];
                expected[to..to + n].copy_from_slice(src);
                // Exercise 0, 1, 2, 3, and 4 dirty lines per 256-byte block.
                for pattern in [0u8, 0b0001, 0b0101, 0b1011, 0b1111] {
                    if pattern & 1 != 0 { expected[to + 3] ^= 1; }
                    if pattern & 2 != 0 { expected[to + 64 + 5] ^= 2; }
                    if pattern & 4 != 0 { expected[to + 128 + 7] ^= 4; }
                    if pattern & 8 != 0 { expected[to + 192 + 9] ^= 8; }
                    if tail > 0 { expected[to + n - 1] ^= 0x80; }
                    actual.copy_from_slice(&expected);
                    // SAFETY: AVX2 and AVX-512F checked above; equal-length slices.
                    let (e_b, e_l) = unsafe { scan_avx2::<true>(src, &mut expected[to..to + n], None) };
                    let (a_b, a_l) = unsafe { scan_avx512::<true>(src, &mut actual[to..to + n], None) };
                    assert_eq!((a_b, a_l), (e_b, e_l), "from={from} tail={tail} pat={pattern:#b}");
                    assert_eq!(actual, expected, "bytes mismatch from={from} tail={tail} pat={pattern:#b}");
                    // Second pass must be clean.
                    let (z_b, z_l) = unsafe { scan_avx512::<true>(src, &mut actual[to..to + n], None) };
                    assert_eq!((z_b, z_l), (0, 0));
                }
            }
        }
    }

    #[test]
    #[ignore = "AVX-512F vs AVX2 diff benchmark, run with --release --ignored --nocapture"]
    #[cfg(target_arch = "x86_64")]
    fn bench_diff_avx512_vs_avx2() {
        if !(std::is_x86_feature_detected!("avx512f") && std::is_x86_feature_detected!("avx2")) {
            println!("AVX-512F or AVX2 unavailable");
            return;
        }
        #[target_feature(enable = "avx2")]
        unsafe fn run_avx2(source: &[u8], shadow: &mut [u8]) -> u64 {
            let mut acc = 0u64;
            for (page, src) in source.chunks(PAGE).enumerate() {
                let base = page * PAGE;
                let (dst, rest) = shadow[base..].split_at_mut(src.len());
                let ahead = source.get(base + src.len()..base + src.len() + PAGE).zip(rest.get(..PAGE));
                let (b, l) = unsafe { scan_avx2::<true>(src, dst, ahead) };
                acc ^= u64::from(b) ^ l;
            }
            acc
        }
        #[target_feature(enable = "avx512f")]
        unsafe fn run_avx512(source: &[u8], shadow: &mut [u8]) -> u64 {
            let mut acc = 0u64;
            for (page, src) in source.chunks(PAGE).enumerate() {
                let base = page * PAGE;
                let (dst, rest) = shadow[base..].split_at_mut(src.len());
                let ahead = source.get(base + src.len()..base + src.len() + PAGE).zip(rest.get(..PAGE));
                let (b, l) = unsafe { scan_avx512::<true>(src, dst, ahead) };
                acc ^= u64::from(b) ^ l;
            }
            acc
        }
        use std::hint::black_box;
        const RUNS: usize = 11;
        for bytes in [64usize << 10, 256 << 10, 1 << 20, 4 << 20, 64 << 20] {
            let iters = (64usize << 20) / bytes;
            let mut src = vec![0x5au8; bytes];
            let mut base_shadow = vec![0x5au8; bytes];
            let mut shadow = vec![0u8; bytes];
            for percent in [0u32, 1, 13, 100] {
                for (i, block) in src.chunks_exact_mut(CHUNK).enumerate() {
                    let dirty = (i as u32).wrapping_mul(0x9e37_79b9) % 100 < percent;
                    block.fill(if dirty { 0xa5 } else { 0x5a });
                    base_shadow[i * CHUNK..(i + 1) * CHUNK].fill(0x5a);
                }
                let mut times = [[0.0f64; RUNS]; 2];
                for r in 0..RUNS {
                    for which in [r % 2, 1 - r % 2] {
                        if percent != 0 {
                            shadow.copy_from_slice(&base_shadow);
                        }
                        let start = Instant::now();
                        let mut acc = 0u64;
                        for _ in 0..iters {
                            if percent != 0 && iters > 1 {
                                shadow.copy_from_slice(&base_shadow);
                            }
                            let res = unsafe {
                                if which == 0 {
                                    run_avx2(black_box(&src), black_box(&mut shadow))
                                } else {
                                    run_avx512(black_box(&src), black_box(&mut shadow))
                                }
                            };
                            acc ^= res;
                        }
                        black_box(acc);
                        times[which][r] = start.elapsed().as_secs_f64();
                    }
                }
                for t in &mut times {
                    t.sort_unstable_by(f64::total_cmp);
                }
                let total_gib = (bytes * iters) as f64 / (1u64 << 30) as f64;
                let avx2 = total_gib / times[0][RUNS / 2];
                let avx512 = total_gib / times[1][RUNS / 2];
                println!(
                    "diff {:>4} KiB | {:>3}% dirty | avx2={avx2:>6.2} GiB/s | avx512={avx512:>6.2} GiB/s ({:.2}x)",
                    bytes >> 10,
                    percent,
                    avx512 / avx2,
                );
            }
        }
    }

    #[test]
    #[cfg(target_arch = "x86_64")]
    fn avx2_matches_both_paths_at_every_alignment_and_tail() {
        if !std::is_x86_feature_detected!("avx2") {
            return;
        }
        let source: Vec<_> = (0..PAGE + 64).map(|i| (i ^ (i >> 8)) as u8).collect();
        let mut original = vec![0xcc; PAGE + 128];
        let mut expected = original.clone();
        let mut actual = original.clone();
        for from in 0..64 {
            for tail in 0..CHUNK {
                let to = 1 + (from + tail) % 64;
                let n = PAGE - CHUNK + tail;
                let src = &source[from..from + n];
                let dst = &mut original[to..to + n];
                dst.copy_from_slice(src);
                // One changed byte at each position of a block, plus a separate run at the end.
                dst[tail] ^= 1;
                dst[n - 1] ^= 0x80;
                expected.copy_from_slice(&original);
                actual.copy_from_slice(&original);
                let mask = update_scalar(src, &mut expected[to..to + n]);
                // SAFETY: AVX2 checked above. All three implementations see the same page.
                unsafe {
                    assert_eq!(update_avx2_legacy(src, &mut original[to..to + n], None), mask);
                    assert_eq!(update_avx2(src, &mut actual[to..to + n], None), mask);
                    assert_eq!(update_avx2(src, &mut actual[to..to + n], None), 0);
                }
                assert_eq!(original, expected);
                assert_eq!(actual, expected);
            }
        }
    }

    /// Time just the page updates, including each path's real one-page lookahead.
    /// Run optimized with --nocapture for throughput. Timing is never a pass condition.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn avx2_diff_64_mib() {
        if !std::is_x86_feature_detected!("avx2") {
            return;
        }
        #[target_feature(enable = "avx2")]
        unsafe fn scan<const OPT: bool>(source: &[u8], shadow: &mut [u8], masks: &mut [u32]) {
            for (page, mask) in masks.iter_mut().enumerate() {
                let start = page * PAGE;
                let (dst, rest) = shadow[start..].split_at_mut(PAGE);
                let src = &source[start..start + PAGE];
                let ahead = source.get(start + PAGE..start + 2 * PAGE).zip(rest.get(..PAGE));
                // SAFETY: the caller checked AVX2, and each pair spans a whole page.
                *mask = if OPT {
                    unsafe { update_avx2(src, dst, ahead) }
                } else {
                    unsafe { update_avx2_legacy(src, dst, ahead) }
                };
            }
        }
        const BYTES: usize = 64 << 20;
        const RUNS: usize = if cfg!(debug_assertions) { 1 } else { 13 };
        let mut src = vec![0x5a; BYTES];
        let mut shadow = vec![0; BYTES];
        let mut masks = vec![0; BYTES / PAGE];
        for percent in [0, 13, 100] {
            let mut expected = vec![0; masks.len()];
            for (i, block) in src.chunks_exact_mut(CHUNK).enumerate() {
                let dirty = (i as u32).wrapping_mul(0x9e37_79b9) % 100 < percent;
                block.fill(if dirty { 0xa5 } else { 0x5a });
                if dirty {
                    expected[i / (PAGE / CHUNK)] |= 1 << (i % (PAGE / CHUNK));
                }
            }
            let mut times = [[0.0; RUNS]; 2];
            for run in 0..RUNS {
                for which in [run % 2, 1 - run % 2] {
                    shadow.fill(0x5a);
                    let began = Instant::now();
                    // SAFETY: AVX2 is present and both buffers span masks.len() pages.
                    unsafe {
                        if which == 0 {
                            scan::<false>(&src, &mut shadow, &mut masks);
                        } else {
                            scan::<true>(&src, &mut shadow, &mut masks);
                        }
                    }
                    times[which][run] = began.elapsed().as_secs_f64();
                    assert_eq!(masks, expected);
                    assert!(shadow == src);
                }
            }
            let [old, new] = times.map(|mut t| {
                t.sort_unstable_by(f64::total_cmp);
                BYTES as f64 / (1u64 << 30) as f64 / t[RUNS / 2]
            });
            println!("AVX2 64 MiB, {percent}% dirty, median of {RUNS}: old {old:.2} GiB/s, new {new:.2} GiB/s");
        }
    }

    #[test]
    #[ignore = "CPU throughput benchmark, run optimized with --ignored --nocapture"]
    #[cfg(target_arch = "x86_64")]
    fn buffer_simd_throughput() {
        use std::hint::black_box;
        const ROUNDS: usize = 11;
        const BYTES: usize = 4 << 20;
        const CALLS: usize = 16_384;
        fn measure(mut work: impl FnMut(bool) -> f64) -> [f64; 2] {
            let mut times = [[0.0; ROUNDS]; 2];
            for i in 0..ROUNDS {
                for j in [i % 2, 1 - i % 2] {
                    times[j][i] = work(j == 1);
                }
            }
            times.map(|mut t| {
                t.sort_unstable_by(f64::total_cmp);
                t[ROUNDS / 2]
            })
        }
        let books = [false, true].map(|enabled| Registry::with_hints(true, enabled));
        for b in &books {
            for i in 1..=4096 {
                let id = i * 256;
                b.book(id).lock().unwrap().insert(id, Record { address: id as u64, len: 256, shown: false, what: 0 });
            }
        }
        for stream in [false, true] {
            let ns = measure(|enabled| {
                let registry = &books[usize::from(enabled)];
                let start = Instant::now();
                for i in 0..CALLS {
                    if stream {
                        assert!(registry.drain(black_box(0x1000_0000 + (i as u64 * GRANULE)), GRANULE).is_empty());
                    } else {
                        black_box(registry.held(black_box((i % 12 + 1) * 256), None));
                    }
                }
                let time = start.elapsed();
                time.as_secs_f64() * 1e9 / CALLS as f64
            });
            println!("{} ns/call, baseline {:.2}, hints {:.2}", if stream { "empty stream" } else { "held ring" }, ns[0], ns[1]);
        }
        if !std::is_x86_feature_detected!("avx2") {
            return;
        }
        let mut src = vec![0; BYTES];
        let mut shadow = src.clone();
        let mut staging = src.clone();
        for pattern in ["clean", "sparse", "dense"] {
            if pattern == "sparse" {
                for (i, block) in src.chunks_mut(PAGE).enumerate() {
                    block[(i * 37) % PAGE] = 1;
                }
            } else if pattern == "dense" {
                src.fill(1);
            }
            let mut copied = [0; 2];
            let rates = measure(|enabled| {
                shadow.fill(0);
                staging.fill(0);
                let mut bytes = 0;
                let send = |at: usize, data: &[u8]| {
                    staging[at..at + data.len()].copy_from_slice(data);
                    bytes += data.len();
                    Ok(())
                };
                let start = Instant::now();
                // SAFETY: AVX2 checked above. Both paths write to ordinary CPU memory.
                unsafe {
                    if enabled {
                        upload_runs_avx2(black_box(&src), &mut shadow, send).unwrap();
                    } else {
                        upload_avx2::<true>(black_box(&src), &mut shadow, send).unwrap();
                    }
                }
                let time = start.elapsed();
                assert_eq!(src, shadow);
                assert_eq!(src, staging);
                copied[usize::from(enabled)] = bytes;
                BYTES as f64 / (1u64 << 30) as f64 / time.as_secs_f64()
            });
            println!("{pattern} AVX2 scan + CPU staging, median of {ROUNDS}, baseline {:.2}, runs {:.2} GiB/s, bytes {copied:?}", rates[0], rates[1]);
        }
    }

    #[test]
    #[cfg(target_arch = "x86_64")]
    fn simd_snapshots_replay_exact_bytes_with_unaligned_tails_and_gaps() {
        for avx in [false, true] {
            if avx && !std::is_x86_feature_detected!("avx2") {
                continue;
            }
            for tail in 0..CHUNK {
                let n = PAGE * 2 + tail;
                let from = tail % 64;
                let to = 1 + (tail * 17) % 64;
                let mut storage = vec![0xa5; n + from];
                let src = &mut storage[from..];
                let mut dst = vec![0xa5; n + to + 1];
                let mut replay = dst.clone();
                // Every byte position in a block, a page seam, a clean gap and a short tail.
                for at in [tail, PAGE - 1, PAGE + 65, PAGE + 3 * CHUNK + tail, n - 1] {
                    src[at] ^= 0x80;
                }
                let mut runs = Vec::new();
                let mut send = |at: usize, bytes: &[u8]| {
                    assert_eq!(bytes, &src[at..at + bytes.len()]);
                    replay[to + at..to + at + bytes.len()].copy_from_slice(bytes);
                    runs.push((at, bytes.len()));
                    Ok(())
                };
                let shadow = &mut dst[to..to + n];
                // SAFETY: AVX2 checked above, SSE2 is baseline on x86-64.
                unsafe {
                    if avx {
                        upload_runs_avx2(src, shadow, &mut send).unwrap();
                    } else {
                        upload_pages::<true>(src, shadow, |a, b, _| scan_sse2(a, b), &mut send).unwrap();
                    }
                }
                assert_eq!(runs[0], (tail / 64 * 64, 64));
                assert_eq!(runs[1], (PAGE - 64, 192));
                assert_eq!(shadow, src);
                assert_eq!(dst, replay);
                assert!(dst[..to].iter().all(|&b| b == 0xa5) && dst[to + n] == 0xa5);
            }
        }
    }

    #[test]
    fn sparse_uploads_match_a_byte_reference_through_flush_boundaries() {
        let mut seed = 0x53de_70a1u32;
        let mut next = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed
        };
        for n in [FLUSH_SPAN - 1, FLUSH_SPAN, FLUSH_SPAN + 1, 2 * FLUSH_SPAN + PAGE + 193] {
            let mut src = vec![0; n];
            let mut shadow = src.clone();
            let mut replay = src.clone();
            for density in [100, 90, 25, 1, 0] {
                for chunk in src.chunks_mut(CHUNK) {
                    if next() % 100 < density {
                        for _ in 0..=next() % 4 {
                            chunk[next() as usize % chunk.len()] ^= 1 << (next() % 8);
                        }
                    }
                }
                let mut past = 0;
                upload_dirty(&src, &mut shadow, |at, bytes| {
                    assert!(at >= past && (1..=FLUSH_SPAN).contains(&bytes.len()));
                    past = at + bytes.len();
                    assert_ne!(bytes, &replay[at..past]);
                    replay[at..past].copy_from_slice(bytes);
                    Ok(())
                }).unwrap();
                assert_eq!(src, shadow);
                assert_eq!(src, replay);
            }
        }
    }

    #[test]
    fn dirty_runs_cross_pages_stop_at_clean_blocks_and_split_at_the_flush_limit() {
        let mut src = vec![0; 2 * FLUSH_SPAN + PAGE + 19];
        let mut shadow = src.clone();
        let start = PAGE - CHUNK;
        src[start..start + FLUSH_SPAN + 2 * CHUNK].fill(1);
        src[2 * FLUSH_SPAN + 1..2 * FLUSH_SPAN + 65].fill(2);
        *src.last_mut().unwrap() = 3;
        let mut runs = Vec::new();
        upload_dirty(&src, &mut shadow, |off, data| {
            assert_eq!(data, &src[off..off + data.len()]);
            runs.push((off, data.len()));
            Ok(())
        }).unwrap();
        assert_eq!(runs, [(start, FLUSH_SPAN), (start + FLUSH_SPAN, 2 * CHUNK), (2 * FLUSH_SPAN, sparse_unit().max(128)), (src.len() - 19, 19)]);
        assert_eq!(src, shadow);
        upload_dirty(&src, &mut shadow, |_, _| panic!("unchanged")).unwrap();
        src.fill(4);
        let mut calls = 0;
        let failed = upload_dirty(&src, &mut shadow, |_, _| {
            calls += 1;
            if calls == 2 { Err("failed span".into()) } else { Ok(()) }
        });
        assert_eq!(failed, Err("failed span".into()));
        assert_eq!(calls, 2);
    }

    /// Bytes from nowhere in particular, the same ones each time.
    fn dice(mut seed: u64) -> impl FnMut(u64) -> u64 {
        move |below| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) % below
        }
    }

    #[test]
    fn blocks_that_differ_have_sums_that_differ_in_either_half() {
        if !can_sum() {
            return;
        }
        let mut next = dice(0x9e37_79b9_7f4a_7c15);
        let mut blocks = std::collections::HashSet::new();
        let ramp: [u8; CHUNK] = std::array::from_fn(|i| i as u8);
        let floats: [u8; CHUNK] = std::array::from_fn(|i| (i as f32 / 4.0).floor().mul_add(0.25, 1.0).to_le_bytes()[i % 4]);
        let any: [u8; CHUNK] = std::array::from_fn(|_| next(256) as u8);
        for base in [[0; CHUNK], [0xff; CHUNK], ramp, floats, any] {
            blocks.insert(base);
            // Each bit, and each word of 4 and of 16 bytes in the place of another.
            for bit in 0..8 * CHUNK {
                let mut b = base;
                b[bit / 8] ^= 1 << (bit % 8);
                blocks.insert(b);
            }
            for size in [4, 16] {
                for (i, j) in (0..CHUNK / size).flat_map(|i| (0..i).map(move |j| (i * size, j * size))) {
                    let mut b = base;
                    (0..size).for_each(|n| b.swap(i + n, j + n));
                    blocks.insert(b);
                }
            }
            // The same change at two places, as when an index or a number that is there twice goes up.
            for change in [1u32, 0x8000_0000, 0x3f80_0000, 0xffff_ffff, 0x0301_0102] {
                for (i, j) in (0..CHUNK / 4).flat_map(|i| (0..i).map(move |j| (4 * i, 4 * j))) {
                    for add in [false, true] {
                        let mut b = base;
                        for at in [i, j] {
                            let word: &mut [u8; 4] = (&mut b[at..at + 4]).try_into().unwrap();
                            let old = u32::from_le_bytes(*word);
                            *word = if add { old.wrapping_add(change) } else { old ^ change }.to_le_bytes();
                        }
                        blocks.insert(b);
                    }
                }
            }
        }
        assert!(blocks.len() > 80_000);
        // SAFETY: the instructions are there.
        let sums: Vec<_> = blocks.iter().map(|b| unsafe { block_sum(b) }).collect();
        for half in [0, 64] {
            let seen: std::collections::HashSet<_> = sums.iter().map(|s| (s >> half) as u64).collect();
            assert_eq!(seen.len(), blocks.len(), "bits {half} and on");
        }
        // The end of a buffer: each byte of each length counts.
        for n in 1..CHUNK {
            let mut tail = ramp[..n].to_vec();
            // SAFETY: as above.
            let before = unsafe { tail_sum(&tail) };
            tail[n - 1] ^= 0x40;
            assert_ne!(unsafe { tail_sum(&tail) }, before, "{n} bytes");
        }
    }

    #[test]
    fn sums_send_the_runs_that_a_look_at_every_byte_finds() {
        if !can_sum() {
            return;
        }
        let mut next = dice(0x1234_5678_9abc_def1);
        for n in [1, CHUNK - 1, CHUNK, PAGE, PAGE + 1, FLUSH_SPAN - 1, FLUSH_SPAN, FLUSH_SPAN + 1, 3 * FLUSH_SPAN + PAGE + 193] {
            for from in [0, 1, 16, 61] {
                let mut memory = vec![0u8; from + n];
                let source = &mut memory[from..];
                source.fill_with(|| next(256) as u8);
                let (mut shadow, mut card, mut sums) = (source.to_vec(), source.to_vec(), Vec::new());
                // SAFETY: the instructions are there, here and below.
                unsafe { sum_blocks(source, &mut sums) };
                for density in [0, 1, 30, 97, 100, 100, 0] {
                    for block in source.chunks_mut(CHUNK) {
                        if next(100) < density {
                            let at = next(block.len() as u64) as usize;
                            block[at] ^= 1 << next(8);
                        }
                    }
                    let (mut want, mut runs) = (Vec::new(), Vec::new());
                    upload_pages::<false>(source, &mut shadow, |a, b, _| (update_scalar(a, b), 0), |at, bytes| {
                        want.push((at, bytes.len()));
                        Ok(())
                    }).unwrap();
                    unsafe {
                        upload_sums(source, &mut sums, |at, bytes| {
                            card[at..at + bytes.len()].copy_from_slice(bytes);
                            runs.push((at, bytes.len()));
                            Ok(())
                        })
                    }.unwrap();
                    assert_eq!(runs, want, "{n} bytes, {density}% changed");
                    assert!(card == *source);
                }
                unsafe { upload_sums(source, &mut sums, |_, _| panic!("unchanged")) }.unwrap();
                source.iter_mut().for_each(|b| *b ^= 1);
                let mut calls = 0;
                let failed = unsafe {
                    upload_sums(source, &mut sums, |_, _| {
                        calls += 1;
                        Err("failed span".into())
                    })
                };
                assert_eq!((failed, calls), (Err("failed span".into()), 1));
            }
        }
    }

    /// Whatever can change the card's bytes behind an unlock, in no order: the title's writes under three objects that overlap, the card's
    /// own with and without word of them, parts, reads, aliases and remakes. After each step the card has to have what the title expects.
    #[test]
    fn unlocks_with_sums_and_with_copies_never_leave_old_bytes_on_the_card() {
        let Some(gpu) = checked_gpu() else { return };
        const LEN: usize = 2 * GRANULE as usize + 5 * CHUNK + 16;
        for sums in [true, false].into_iter().filter(|&sums| !sums || can_sum()) {
            let mut space = Space::new(&gpu.device).unwrap();
            space.shadows = Some(Shadows::new(Limits::WIDE));
            let space = Arc::new(space);
            let mut buffers = Buffers::new(space.clone(), Box::new(|_| {}), Box::new(|_, _| {}));
            (buffers.sums, buffers.diff_uav) = (sums, true);
            // Across two seams of the card's tiles.
            let from = memory(0x9_5400_0000 + usize::from(sums) * 0x100_0000, 4 * GRANULE as usize) + GRANULE as usize - 16;
            // All of it, the first half as something the card may write, and the end. No two begin at the same place.
            let ranges = [(0, LEN), (16, LEN / 2 & !15), (LEN - 3 * PAGE - 16, 3 * PAGE + 16)];
            let objects = [1, 0x81, 2].iter().zip(ranges).map(|(&bind, (at, len))| object(from + at, len as u32, 1, bind, 0)).collect::<Vec<_>>();
            let ids: Vec<_> = objects.iter().map(|o| o.as_ptr() as usize).collect();
            let mut next = dice(0xdead_beef_cafe_f00d);
            let mut title = vec![0x5au8; LEN];
            // SAFETY: the test owns this memory, the objects over it and every lock, here and below.
            unsafe { std::ptr::copy_nonoverlapping(title.as_ptr(), from as *mut u8, LEN) };
            ids.iter().for_each(|&id| unsafe { buffers.created(id) });
            let mut card = title.clone();
            let (window, place) = space.place(from as u64).unwrap();
            let mut guarded = false;
            for step in 0..500 {
                let which = next(3) as usize;
                let (at, len) = ranges[which];
                let unlock = |range: [u64; 2], mode| unsafe { buffers.unlocked(lock(from + at, ids[which], range, mode).as_ptr() as usize) };
                // Where the card or an alias writes.
                let spot = next(LEN as u64 - 64) as usize;
                match next(40) {
                    0 => {
                        // The card, with word of it before.
                        buffers.invalidate((from + spot) as u64, 64);
                        gpu.write_buffer(window, place + spot as u64, &[step as u8; 64]);
                        card[spot..spot + 64].fill(step as u8);
                    }
                    1 => {
                        // Through a root view, which has no end.
                        buffers.root_uav((from + spot) as u64);
                        gpu.write_buffer(window, place + LEN as u64 - 8, &[step as u8; 8]);
                        card[LEN - 8..].fill(step as u8);
                    }
                    2 if step > 300 => {
                        // Through a view in a table. Only its making is told, never its use.
                        let end = LEN - PAGE;
                        if !std::mem::replace(&mut guarded, true) {
                            space.unordered_view((from + end) as u64, 32);
                        }
                        gpu.write_buffer(window, place + end as u64, &[step as u8; 32]);
                        card[end..end + 32].fill(step as u8);
                    }
                    3 => {
                        // Somebody else's bytes of the title's.
                        unsafe { space.write((from + spot) as u64, [step as u8; 64].as_ptr(), 64) }.unwrap();
                        card[spot..spot + 64].fill(step as u8);
                    }
                    4 => unlock([0, 0], 1),
                    5 => {
                        let begin = next(len as u64 - 1);
                        let end = begin + 1 + next(len as u64 - begin);
                        let end = end.min(len as u64);
                        unlock([begin, end], 2);
                        let part = at + begin as usize..at + end as usize;
                        card[part.clone()].copy_from_slice(&title[part]);
                    }
                    6 => {
                        unsafe { buffers.created(ids[which]) };
                        card[at..at + len].copy_from_slice(&title[at..at + len]);
                    }
                    turn => {
                        // An unlock, mostly of what is there already.
                        for _ in 0..[0, 0, 0, 1, 7, 90][turn as usize % 6] {
                            let to = at + next(len as u64) as usize;
                            title[to] = next(256) as u8;
                            put(from + to, title[to]);
                        }
                        unlock([0, 0], 2);
                        card[at..at + len].copy_from_slice(&title[at..at + len]);
                    }
                }
                assert!(gpu.read_buffer(window, place, LEN as u64) == card, "step {step}, sums {sums}");
            }
            assert!(guarded && buffers.counts.skipped.load(Relaxed) > 16 * LEN as u64, "{}", buffers.line());
            ids.iter().for_each(|&id| buffers.released(id));
            assert!(buffers.whys.lock().unwrap().is_empty());
            assert_eq!(gpu.complaints(), Vec::<String>::new());
        }
    }

    /// As many unlocked bytes as a frame in the city has that say nothing new (13.9 MiB), while the rest of the frame goes through the processor's
    /// caches in between.
    #[test]
    #[ignore = "CPU time of unlocks into the card's mapped memory, run optimized with --ignored --nocapture"]
    fn unlock_cost_with_sums_and_with_copies() {
        const LEN: usize = 392 << 10;
        const MANY: usize = 36;
        const RUNS: usize = if cfg!(debug_assertions) { 3 } else { 61 };
        let gpu = checked_gpu().expect("a device");
        assert!(can_sum());
        let mut space = Space::new(&gpu.device).unwrap();
        space.shadows = Some(Shadows::new(Limits::WIDE));
        let space = Arc::new(space);
        let sets = [false, true].map(|sums| {
            let mut buffers = Buffers::new(space.clone(), Box::new(|_| {}), Box::new(|_, _| {}));
            buffers.sums = sums;
            let from = memory(0x9_6000_0000 + usize::from(sums) * 0x400_0000, LEN * MANY);
            let objects: Vec<_> = (0..MANY).map(|i| object(from + i * LEN, LEN as u32, 1, 1, 0)).collect();
            // SAFETY: the test's own objects and memory, here and below.
            objects.iter().for_each(|o| unsafe { buffers.created(o.as_ptr() as usize) });
            (buffers, from, objects)
        });
        let mut others = vec![1u8; 96 << 20];
        // Bytes changed, one in each so many blocks; whether the title wrote all of it just before, the same bytes for the most part.
        for (every, written) in [(0, false), (0, true), (1024, false), (16, false), (16, true), (3, true)] {
            let mut times = [[0.0; RUNS]; 2];
            let sent = |b: &Buffers| b.counts.bytes.load(Relaxed);
            let mut before = [0; 2];
            for run in 0..RUNS + 3 {
                for way in [run % 2, 1 - run % 2] {
                    let (buffers, from, objects) = &sets[way];
                    others.iter_mut().step_by(LINE).for_each(|b| *b = b.wrapping_add(1));
                    if run == 3 {
                        before[way] = sent(buffers);
                    }
                    let mut time = std::time::Duration::ZERO;
                    for (i, o) in objects.iter().enumerate() {
                        let at = from + i * LEN;
                        // SAFETY: as above.
                        let bytes = unsafe { std::slice::from_raw_parts_mut(at as *mut u8, LEN) };
                        if written {
                            for word in bytes.as_chunks_mut::<32>().0 {
                                *word = std::hint::black_box(*word);
                            }
                        }
                        if every != 0 {
                            (i % every..LEN / CHUNK).step_by(every).for_each(|b| bytes[b * CHUNK + 5] ^= 1);
                        }
                        let locked = lock(at, o.as_ptr() as usize, [0, 0], 2);
                        let began = Instant::now();
                        unsafe { buffers.unlocked(locked.as_ptr() as usize) };
                        time += began.elapsed();
                    }
                    if run >= 3 {
                        times[way][run - 3] = time.as_secs_f64() * 1e3;
                    }
                }
            }
            let [old, new] = times.map(|mut t| {
                t.sort_unstable_by(f64::total_cmp);
                [t[RUNS / 2], t[RUNS / 10]]
            });
            let kib = [0, 1].map(|w| (sent(&sets[w].0) - before[w]) / RUNS as u64 >> 10);
            println!(
                "one block in {every} changed, just written {written}: copies {:.3} ms a frame ({:.3} for the best tenth, {} KiB sent), sums {:.3} ({:.3}, {} KiB)",
                old[0], old[1], kib[0], new[0], new[1], kib[1]
            );
            for (_, from, _) in &sets {
                let (window, place) = space.place(*from as u64).unwrap();
                // SAFETY: as above.
                let title = unsafe { std::slice::from_raw_parts(*from as *const u8, LEN * MANY) };
                assert!(gpu.read_buffer(window, place, (LEN * MANY) as u64) == title);
            }
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn dirty_ranges_merge_when_they_touch_and_stay_apart_when_they_do_not() {
        const B: usize = CHUNK;
        type Ranges<'a> = &'a [(usize, usize)];
        // Bytes written, and the uploads they come to.
        let cases: [(&str, Ranges, Ranges); 9] = [
            ("nothing", &[], &[]),
            ("empty ranges", &[(0, 0), (B, 0), (3 * PAGE, 0)], &[]),
            ("one byte", &[(B + 7, 1)], &[(B, B)]),
            ("adjacent", &[(0, B), (B, B)], &[(0, 2 * B)]),
            ("adjacent across a page", &[(PAGE - B, B), (PAGE, B)], &[(PAGE - B, 2 * B)]),
            ("overlapping", &[(B, 2 * B), (2 * B, 2 * B)], &[(B, 3 * B)]),
            ("the same twice", &[(B, B), (B, B)], &[(B, B)]),
            ("disjoint", &[(0, B), (2 * B, B)], &[(0, B), (2 * B, B)]),
            ("all", &[(0, 3 * PAGE + 19)], &[(0, 3 * PAGE + 19)]),
        ];
        type Upload = fn(&[u8], &mut [u8], &mut Vec<(usize, usize)>);
        fn sent(runs: &mut Vec<(usize, usize)>) -> impl FnMut(usize, &[u8]) -> Result<(), String> {
            |at, bytes| {
                runs.push((at, bytes.len()));
                Ok(())
            }
        }
        let mut ways: Vec<Upload> = vec![
            |src, dst, runs| upload_dirty(src, dst, sent(runs)).unwrap(),
            |src, dst, runs| upload_pages::<false>(src, dst, |a, b, _| (update_scalar(a, b), 0), sent(runs)).unwrap(),
        ];
        #[cfg(target_arch = "x86_64")]
        if std::is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 checked just above.
            ways.push(|src, dst, runs| unsafe { upload_avx2::<true>(src, dst, sent(runs)) }.unwrap());
            ways.push(|src, dst, runs| unsafe { upload_avx2::<false>(src, dst, sent(runs)) }.unwrap());
        }
        for (name, written, want) in cases {
            for (way, upload) in ways.iter().enumerate() {
                let mut source = vec![0u8; 3 * PAGE + 19];
                let mut shadow = source.clone();
                written.iter().for_each(|&(at, len)| source[at..at + len].fill(1));
                let mut runs = Vec::new();
                upload(&source, &mut shadow, &mut runs);
                if way == 0 && name == "one byte" {
                    assert_eq!(runs, [(B, sparse_unit())]);
                } else {
                    assert_eq!(runs, want, "{name}, way {way}");
                }
                assert_eq!(source, shadow);
                upload(&source, &mut shadow, &mut runs);
                assert_eq!(runs.len(), want.len(), "{name}, way {way}: nothing is sent twice");
            }
        }
        for upload in ways {
            upload(&[], &mut [], &mut Vec::new());
        }
    }

    #[test]
    fn shadow_regions_cover_aliases_replacements_guards_and_folded_addresses() {
        const M: u64 = ShadowRegions::SIZE;
        const FOLD: u64 = M * ShadowRegions::SLOTS as u64;
        let shadows = Shadows::with_regions(Limits::WIDE, true);
        let regions = shadows.regions.as_ref().unwrap();
        let at = 2 * M - 1;
        let wide = shadows.entry(at, SHADOW_MAX).unwrap();
        let alias = shadows.entry(at + 1, SHADOW_MIN).unwrap();
        let folded = shadows.entry(at + 1 + FOLD, SHADOW_MIN).unwrap();
        let last = at + SHADOW_MAX - 1;
        assert!(!shadows.may_overlap(0, M));
        assert!(shadows.may_overlap(M - 1, 2)); // straddles a region edge
        assert!(shadows.may_overlap(0, u64::MAX));
        for address in [at, at + 1, at + 8 * M, last] {
            shadows.changed(address, 1);
        }
        assert_eq!(wide.stamp.load(Acquire), 4);
        assert_eq!(alias.stamp.load(Acquire), 1);
        assert_eq!(folded.stamp.load(Acquire), 0);
        let short = shadows.entry(at, SHADOW_MIN).unwrap();
        assert!(!shadows.may_overlap(last, 1));
        assert_eq!(shadows.invalidate(at, 0), 1);
        shadows.changed(at + 1, 1);
        assert_eq!(short.stamp.load(Acquire), 0);
        assert_eq!(alias.stamp.load(Acquire), 2);
        shadows.guard(at + 1, 1, true);
        assert!(shadows.entry(at + 1, SHADOW_MIN).is_none());
        shadows.guard(at + 1, 1, false);
        assert_eq!(shadows.invalidate(at + 1, 1), 0); // folded neighbour survives
        std::thread::scope(|s| {
            s.spawn(|| shadows.changed(at + 1 + FOLD, 1));
        });
        assert_eq!(folded.stamp.load(Acquire), 1);
        assert_eq!(shadows.invalidate(at + FOLD, 2), 1);
        assert!(regions.0.iter().all(|n| n.load(Acquire) == 0));
    }

    #[test]
    fn shadow_regions_preserve_concurrent_alias_stamps() {
        let shadows = Shadows::with_regions(Limits::WIDE, true);
        let base = 0x1_0000_0000;
        let shared = shadows.entry(base, SHADOW_MIN).unwrap();
        std::thread::scope(|scope| {
            for worker in 1..=4 {
                let shadows = &shadows;
                scope.spawn(move || {
                    let at = base + worker * ShadowRegions::SIZE * ShadowRegions::SLOTS as u64;
                    for _ in 0..512 {
                        let entry = shadows.entry(at, SHADOW_MIN).unwrap();
                        shadows.changed(at, 1);
                        shadows.changed(base, 1);
                        assert_eq!(entry.stamp.load(Acquire), 1);
                        assert_eq!(shadows.invalidate(at, 1), 1);
                    }
                });
            }
        });
        assert_eq!(shared.stamp.load(Acquire), 4 * 512);
        assert_eq!(shadows.invalidate(base, 1), 1);
        assert!(shadows.regions.as_ref().unwrap().empty(base, 1));
    }

    /// Both ways of looking for overlaps find those that a look at every shadow finds.
    #[test]
    fn overlapping_shadows_are_the_same_ones_with_and_without_the_short_search() {
        let both = [true, false].map(|opt2| Shadows { opt2, ..Shadows::with_regions(Limits::WIDE, opt2) });
        let mut random = 0x1234_5678_9abc_def1u64;
        let mut next = |below: u64| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            random % below
        };
        let mut all: BTreeMap<u64, (u64, [u64; 2])> = BTreeMap::new();
        let stamps = |s: &Shadows| s.index.read().unwrap().by_address.iter().map(|(&at, (n, e))| (at, *n, e.stamp.load(Relaxed))).collect::<Vec<_>>();
        for step in 0..6000 {
            // Seldom a long one: it has to be found from its last byte, and forgotten when it goes.
            let len = if next(40) == 0 { SHADOW_MAX - next(3) * 4096 } else { SHADOW_MIN << next(5) | next(2) * 16 };
            let at = 0x1_0000_0000 + next(1 << 14) * 4096;
            match next(4) {
                0 | 1 => {
                    let made = both.each_ref().map(|s| s.entry(at, len).is_some());
                    assert_eq!(made[0], made[1]);
                    if made[0] && all.get(&at).is_none_or(|&(n, _)| n != len) {
                        all.insert(at, (len, [0; 2]));
                    } else if !made[0] && all.get(&at).is_some_and(|&(n, _)| n != len) {
                        all.remove(&at); // (Its place was given up before there turned out to be no room.)
                    }
                }
                what => {
                    // At, just before and just behind the edges of one there is, or anywhere. Also no bytes at all, which count as one.
                    let (from, bytes) = match all.iter().nth(next(all.len().max(1) as u64) as usize) {
                        Some((&a, &(n, _))) if next(4) != 0 => [(a, 0), (a - 1, 1), (a + n - 1, 1), (a + n, 1), (a - 1, 2), (a, n)][next(6) as usize],
                        _ => (at, next(1 << 16)),
                    };
                    let meets = |a: u64, n: u64| a < from + bytes.max(1) && a + n > from;
                    if what == 2 {
                        both.iter().for_each(|s| s.changed(from, bytes));
                        if bytes != 0 {
                            all.iter_mut().filter(|(a, (n, _))| meets(**a, *n)).for_each(|(_, (_, stamp))| stamp[0] += 1);
                        }
                    } else {
                        let before = all.len();
                        all.retain(|&a, &mut (n, _)| !meets(a, n));
                        assert_eq!(both.each_ref().map(|s| s.invalidate(from, bytes)), [before - all.len(); 2]);
                    }
                }
            }
            if step % 16 == 0 {
                let want: Vec<_> = all.iter().map(|(&at, &(n, stamp))| (at, n, stamp[0])).collect();
                assert_eq!(stamps(&both[0]), want, "step {step}");
                assert_eq!(stamps(&both[1]), want, "step {step}");
                let index = both[0].index.read().unwrap();
                let longest = all.values().map(|&(n, _)| n).max().unwrap_or(0);
                assert!(index.longest >= longest && index.longest <= 2 * longest, "{} for {longest}", index.longest);
                assert_eq!(index.bytes, all.values().map(|v| v.0).sum::<u64>());
            }
        }
        both.iter().for_each(|s| assert_eq!(s.invalidate(0, u64::MAX), all.len()));
        let [kept, dropped] = both.each_ref().map(|s| s.index.read().unwrap().gone.capacity());
        assert!((1..=2 * MAX_SHADOWS).contains(&kept) && dropped == 0);
        let index = both[0].index.read().unwrap();
        assert!(index.longest == 0 && index.classes == [0; 32]);
    }

    /// Compare the same notifications and verify the resulting stamps outside the timer.
    #[test]
    #[ignore = "CPU microbenchmark, run optimized with --ignored --nocapture"]
    fn buffer_regions_throughput() {
        use std::hint::black_box;
        const CALLS: usize = 65536;
        const RUNS: usize = 15;
        const BASE: u64 = 0x1_0000_0000;
        const M: u64 = ShadowRegions::SIZE;
        for limits in [Limits::SMALL, Limits::WIDE] {
            let tables = [false, true].map(|enabled| Shadows::with_regions(limits, enabled));
            for s in &tables {
                for i in 0..limits.count as u64 {
                    s.entry(BASE + i * 4 * M, 2 * GRANULE).unwrap();
                }
            }
            for case in ["disjoint", "mixed", "occupied"] {
                measure(&tables, limits.count, case);
            }
        }
        fn measure(tables: &[Shadows; 2], count: usize, case: &str) {
            let calls: Vec<_> = (0..CALLS).map(|i| {
                let key = (i as u32).wrapping_mul(0x9e37_79b9);
                let at = BASE + (u64::from(key) * count as u64 >> 32) * 4 * M;
                // Mixed: 3/4 unrelated regions, 1/8 neighbouring bytes, 1/8 live writes.
                let offset = match case {
                    "disjoint" => M,
                    "mixed" if i % 8 >= 2 => M,
                    _ if i % 2 == 0 => 0,
                    _ => 4 * GRANULE,
                };
                (at + offset, i % 2 == 0)
            }).collect();
            let mut times = [[0f64; RUNS]; 2];
            for run in 0..RUNS {
                for which in [run % 2, 1 - run % 2] {
                    let table = black_box(&tables[which]);
                    let start = Instant::now();
                    for &(at, write) in black_box(&calls) {
                        if write {
                            table.changed(at, GRANULE);
                        } else {
                            black_box(table.invalidate(at, 256));
                        }
                    }
                    times[which][run] = start.elapsed().as_secs_f64() * 1e9 / CALLS as f64;
                }
            }
            let [old, new] = times.map(|mut t| {
                t.sort_unstable_by(f64::total_cmp);
                t[RUNS / 2]
            });
            let stamps = tables.each_ref().map(|s| {
                let index = s.index.read().unwrap();
                assert_eq!(index.by_address.len(), count);
                index.by_address.values().map(|(_, e)| e.stamp.load(Acquire)).collect::<Vec<_>>()
            });
            assert_eq!(stamps[0], stamps[1]);
            println!("{count} shadows, {case}, median of {RUNS}, Wave 8 {old:.2} ns/call, V2 {new:.2} ns/call");
        }
    }

    /// A full table of small shadows, as a frame's inputs make one. Time is never a pass condition.
    #[test]
    fn overlap_search_in_a_full_table() {
        for opt2 in [false, true] {
            let shadows = Shadows { opt2, ..Shadows::with_regions(Limits::WIDE, false) };
            for i in 0..MAX_SHADOWS as u64 {
                shadows.entry(0x1_0000_0000 + i * 2 * SHADOW_MIN, SHADOW_MIN).unwrap();
            }
            let index = shadows.index.read().unwrap();
            let end = 0x1_0000_0000 + 2 * SHADOW_MIN * MAX_SHADOWS as u64;
            let looked = index.by_address.range(shadows.candidates(&index, end, 16)).count();
            drop(index);
            assert_eq!(looked, if opt2 { 0 } else { MAX_SHADOWS });
            const TIMES: u32 = 2000;
            let began = Instant::now();
            for _ in 0..TIMES {
                assert_eq!(shadows.invalidate(std::hint::black_box(end), 16), 0);
            }
            println!("overlap search, {MAX_SHADOWS} shadows, opt2 {opt2}: {:?} each", began.elapsed() / TIMES);
        }
    }

    #[test]
    fn streaming_reuses_its_list_and_the_card_keeps_the_last_bytes() {
        let Some(gpu) = checked_gpu() else { return };
        for (round, opt2) in [true, false].into_iter().enumerate() {
            let mut space = Space::new(&gpu.device).unwrap();
            space.shadows = Some(Shadows { opt2, ..Shadows::new(Limits::WIDE) });
            let space = Arc::new(space);
            let mut buffers = Buffers::new(space.clone(), Box::new(|_| {}), Box::new(|_, _| {}));
            buffers.opt2 = opt2;
            const EACH: usize = 2 * PAGE;
            const MANY: usize = 24;
            let from = memory(0x9_5200_0000 + round * 0x100_0000, 4 * GRANULE as usize);
            let objects: Vec<_> = (0..MANY).map(|i| object(from + i * EACH, EACH as u32, 1, 1, 0)).collect();
            let ids: Vec<_> = objects.iter().map(|o| o.as_ptr() as usize).collect();
            let mut lists = Vec::new();
            for frame in 0..3u8 {
                // SAFETY: live objects and locks on this test's memory, here and below.
                ids.iter().for_each(|&id| unsafe { buffers.created(id) });
                let mut expected = vec![0u8; MANY * EACH];
                for turn in 0..4u8 {
                    for (i, &id) in ids.iter().enumerate() {
                        // Adjacent blocks of neighbours; one run in each.
                        let at = i * EACH + usize::from(turn) * CHUNK;
                        expected[at..at + 2 * CHUNK].fill(frame * 16 + turn + 1);
                        // SAFETY: as above.
                        unsafe {
                            std::ptr::copy_nonoverlapping(expected[i * EACH..].as_ptr(), (from + i * EACH) as *mut u8, EACH);
                            buffers.unlocked(lock(from + i * EACH, id, [0, 0], 2).as_ptr() as usize);
                        }
                    }
                }
                let (window, place) = space.place(from as u64).unwrap();
                assert_eq!(gpu.read_buffer(window, place, (MANY * EACH) as u64), expected);
                buffers.streamed_out(from as u64, (MANY * EACH) as u64);
                buffers.streamed_out(from as u64, (MANY * EACH) as u64);
                assert_eq!(buffers.counts.streamed_out.load(Relaxed), (usize::from(frame) + 1) as u64 * MANY as u64);
                assert!(!buffers.has_shadows());
                let list = buffers.streamed.lock().unwrap();
                assert!(list.is_empty());
                lists.push((list.capacity(), list.as_ptr()));
            }
            // Two clean blocks turn into one run of two: 512 bytes, for turns 2 and 3 of each frame.
            assert_eq!(buffers.counts.skipped.load(Relaxed), 3 * 2 * (MANY * (EACH - 2 * CHUNK)) as u64);
            assert!(lists.iter().all(|&l| l == lists[0]) && (lists[0].0 >= MANY) == opt2, "{lists:?}");
            assert!(buffers.whys.lock().unwrap().is_empty());
            assert_eq!(gpu.complaints(), Vec::<String>::new());
        }
    }

    #[test]
    fn writable_ranges_preserve_aliases_and_merge_after_the_last_overwrite() {
        let mut coverage = Writable::default();
        let mut bytes = [0u32; 33];
        let ranges = [(0, 8), (8, 8), (0, 8), (3, 23), (25, 7), (16, 4), (0, 32)];
        for (step, i) in [0, 1, 2, 3, 4, 5, 6, 1, 3, 6, 2, 4, 0, 5].into_iter().enumerate() {
            let (at, len) = ranges[i];
            let add = step < ranges.len();
            coverage.change(at, len, add);
            for count in &mut bytes[at as usize..(at + len) as usize] {
                if add { *count += 1 } else { *count -= 1 }
            }
            for from in 0..bytes.len() {
                for end in from + 1..=bytes.len() {
                    assert_eq!(coverage.overlaps(from as u64, (end - from) as u64), bytes[from..end].iter().any(|&n| n > 0));
                }
            }
        }
        assert!(coverage.0.is_empty());
    }

    #[test]
    fn shadow_reservations_honour_both_limits_and_return_space_on_invalidation() {
        for limits in [Limits::WIDE, Limits::SMALL] {
            let shadows = Shadows::new(limits);
            let input = Seen { address: 0, len: limits.min, bind: 1, flags: 0 };
            for n in [limits.min - 1, limits.min, limits.max, limits.max + 1] {
                assert_eq!(diff_candidate(&Seen { len: n, ..input }, false, limits), (limits.min..=limits.max).contains(&n));
            }
            for i in 0..limits.count {
                assert!(shadows.entry(i as u64 * limits.min, limits.min).is_some());
            }
            assert!(shadows.entry(limits.count as u64 * limits.min, limits.min).is_none());
            assert!(shadows.entry(0, limits.max).is_some());
            assert_eq!(shadows.index.read().unwrap().bytes, (limits.count as u64 - 1) * limits.min + limits.max);
            assert_eq!(shadows.invalidate(0, limits.bytes), limits.count);
            assert_eq!(shadows.index.read().unwrap().bytes, 0);
            for i in 0..limits.bytes / limits.max {
                assert!(shadows.entry(i * limits.max, limits.max).is_some());
            }
            assert!(shadows.entry(limits.bytes, limits.min).is_none());
            assert_eq!(shadows.invalidate(limits.max - 1, 1), 1);
            assert!(shadows.entry(limits.bytes, limits.max).is_some());
            assert_eq!(shadows.index.read().unwrap().bytes, limits.bytes);
        }
    }

    #[test]
    fn unlock_profile_counts_copied_bytes_by_object_size_and_overlapping_tags() {
        let p = Profile::default();
        for len in [4095, 4096, 16383, 16384, 4 << 20, (4 << 20) + 1] {
            p.unlocked(&Seen { address: 0, len, bind: 0x80, flags: INSIDE | 2 }, true, 17);
        }
        assert_eq!(p.size.each_ref().map(|n| n.load(Relaxed)), [17, 34, 34, 17]);
        for bytes in [&p.unlock, &p.uav, &p.coherent, &p.inside, &p.partial] {
            assert_eq!(bytes.load(Relaxed), 102);
        }
        let line = p.line();
        for name in ["<4K", "4K-16K", "16K-4M", ">4M", "uav", "coherent", "inside", "shadow_full", "bypassed", "first_unlock", "stale_stamp", "seed_copy", "scanned"] {
            assert!(line.contains(name), "{line}");
        }
    }

    #[test]
    fn the_profile_names_the_buffers_and_what_they_said_before() {
        let p = Profile::default();
        for (n, len) in [(1, 64), (3, 4096), (2, 64)] {
            p.of_kind(&Seen { address: n, len, bind: 0x188, flags: 0x168d }, |k| {
                k.unlocks += 1;
                k.written += n << 20;
                k.guarded += n << 20;
                k.same += 1 << 20;
            });
        }
        let line = p.kinds();
        let [first, second] = ["64 bytes bind 0x188 flags 0x168d: 2 unlocks, 3 MiB written, 0 unchanged, 3 guarded (2 of them said before)",
            "4096 bytes bind 0x188 flags 0x168d: 1 unlocks, 3 MiB written, 0 unchanged, 3 guarded (1 of them said before)"].map(|k| line.find(k));
        assert!(first.is_some() && first < second, "{line}");
        assert!(line.contains("2 kinds of buffers") && p.line().ends_with(&line));
        if can_sum() {
            let mut bytes = vec![7u8; 3 * CHUNK + 5];
            let len = bytes.len() as u64;
            assert_eq!([p.said_before(16, &bytes), p.said_before(16, &bytes), p.said_before(32, &bytes)], [0, len, 0]);
            bytes[CHUNK] = 8;
            bytes[3 * CHUNK] = 9;
            assert_eq!([p.said_before(16, &bytes), p.said_before(16, &bytes)], [2 * CHUNK as u64, len]);
        }
    }

    #[test]
    fn full_tables_and_dense_bypasses_still_upload_and_are_profiled_separately() {
        let Some(gpu) = checked_gpu() else { return };
        let mut space = Space::new(&gpu.device).unwrap();
        space.shadows = Some(Shadows::new(Limits { count: 1, ..Limits::WIDE }));
        let space = Arc::new(space);
        let mut buffers = Buffers::new(space.clone(), Box::new(|_| {}), Box::new(|_, _| {}));
        buffers.profile = Some(Box::default());
        let p = buffers.profile.as_ref().unwrap();
        let at = memory(0x9_4d00_0000, 2 * GRANULE as usize);
        let addresses = [at, at + GRANULE as usize];
        let objects = addresses.map(|from| object(from, PAGE as u32, 1, 1, 0));
        let ids = objects.each_ref().map(|o| o.as_ptr() as usize);
        // SAFETY: these are live objects on separate, fully committed tiles owned by this test.
        for id in ids {
            unsafe { buffers.created(id) };
        }
        let write = |i: usize, byte| {
            put(addresses[i], [byte; PAGE]);
            let locked = lock(addresses[i], ids[i], [0, 0], 2);
            // SAFETY: the lock names the complete live object just filled.
            unsafe { buffers.unlocked(locked.as_ptr() as usize) };
        };
        for byte in 0..18u8 {
            write(0, byte);
        }
        assert_eq!(buffers.counts.bypasses.load(Relaxed), 1);
        assert_eq!(p.bypassed.load(Relaxed), 0);
        write(0, 18);
        write(1, 19);
        assert_eq!(p.bypassed.load(Relaxed), PAGE as u64);
        assert_eq!(p.shadow_full.load(Relaxed), PAGE as u64);
        assert_eq!(p.diffed.load(Relaxed), 16 * PAGE as u64);
        assert_eq!(p.unlock.load(Relaxed), 20 * PAGE as u64);
        for (i, from) in addresses.into_iter().enumerate() {
            let (window, place) = space.place(from as u64).unwrap();
            assert_eq!(gpu.read_buffer(window, place, PAGE as u64), vec![18 + i as u8; PAGE]);
            buffers.released(ids[i]);
        }
        assert!(buffers.whys.lock().unwrap().is_empty());
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn shadow_ranges_include_dynamic_inputs_and_invalidate_on_any_overlap() {
        let input = Seen { address: 0x1_0000, len: SHADOW_MIN, bind: 1, flags: 0 };
        for (bind, flags) in [(1, 0), (2, 0), (4, 0), (0x11, 0), (0x10, 0x8d), (0x20, 0x8d), (0x40, 0x8d)] {
            assert!(diff_candidate(&Seen { bind, flags, ..input }, false, Limits::WIDE));
        }
        for (bind, flags) in [(0x81, 0), (0x88, 0x8d)] {
            let uav = Seen { bind, flags, ..input };
            assert!(!diff_candidate(&uav, false, Limits::WIDE));
            assert!(diff_candidate(&uav, true, Limits::WIDE));
        }
        for (bind, flags) in [(0x10, 0), (1, 2), (1, INSIDE), (1, 0x980), (1, 0x98d)] {
            assert!(!diff_candidate(&Seen { bind, flags, ..input }, true, Limits::WIDE));
        }
        for len in [0, SHADOW_MIN - 1, SHADOW_MAX + 1] {
            assert!(!diff_candidate(&Seen { len, ..input }, true, Limits::WIDE));
        }
        let shadows = Shadows::new(Limits::WIDE);
        let at = input.address;
        let first = shadows.entry(at, SHADOW_MIN).unwrap();
        let next = shadows.entry(at + SHADOW_MIN, SHADOW_MIN).unwrap();
        shadows.invalidate(at - 1, 1);
        assert!(Arc::ptr_eq(&first, &shadows.entry(at, SHADOW_MIN).unwrap()));
        shadows.invalidate(at + SHADOW_MIN - 1, 2);
        assert!(!Arc::ptr_eq(&first, &shadows.entry(at, SHADOW_MIN).unwrap()));
        assert!(!Arc::ptr_eq(&next, &shadows.entry(at + SHADOW_MIN, SHADOW_MIN).unwrap()));
        let old = shadows.entry(at, SHADOW_MIN).unwrap();
        assert!(!Arc::ptr_eq(&old, &shadows.entry(at, SHADOW_MAX).unwrap()));
        shadows.invalidate(at + SHADOW_MAX - 1, 1);
        // Only the longer alias reaches this last byte. The short neighbour remains valid.
        assert_eq!(shadows.index.read().unwrap().by_address.keys().copied().collect::<Vec<_>>(), [at + SHADOW_MIN]);
        shadows.invalidate(at, SHADOW_MAX);
        assert!(shadows.index.read().unwrap().by_address.is_empty());
    }

    #[test]
    fn handed_locks_do_not_double_offset_or_read_beyond_the_object() {
        let s = Seen { address: 0x1000, len: 64, bind: 1, flags: 0 };
        let range = |at, bounds, handed| unlock_range(&s, s.address + at, bounds, handed);
        assert_eq!(range(0, [0, 0], 17), (0, 0, 32));
        assert_eq!(range(7, [5, 5], 9), (7, 0, 16));
        assert_eq!(range(61, [0, 0], 2), (61, 0, 3));
        assert_eq!(range(48, [0, 0], 0), (48, 0, 16));
        assert_eq!(range(48, [0, 0], 100), (48, 0, 16));
        assert_eq!(range(0, [7, 19], 32), (7, 7, 12));
        assert_eq!(range(7, [7, 19], 32), (7, 0, 12));
        assert_eq!(range(5, [7, 19], 32), (7, 2, 12));
        assert_eq!(range(0, [30, 4], 16), (0, 0, 64));
        assert_eq!(range(128, [4, 12], 5), (4, 4, 8));
        assert_eq!(range(128, [0, 0], 5), (0, 0, 64));
        assert_eq!(unlock_range(&Seen { bind: 0x10, ..s }, 0x1009, [0, 0], 5), (9, 0, 5));
        assert_eq!(unlock_range(&Seen { flags: INSIDE, ..s }, 0x2000, [4, 8], 16), (0, 0, 64));
    }

    #[test]
    fn bypass_needs_sixteen_comparisons_above_the_actual_heap_threshold() {
        for (direct, threshold) in [(true, 60), (false, 85)] {
            let mut shadow = Shadow::default();
            for dirty in [threshold, threshold + 1] {
                for _ in 0..15 {
                    shadow.observe(dirty, 100, || panic!("only sample at the window boundary"));
                    assert!(!shadow.bypass);
                }
                shadow.observe(dirty, 100, || direct);
                assert_eq!(shadow.bypass, dirty > threshold);
                assert_eq!((shadow.comparisons, shadow.dirty), (0, 0));
            }
        }
    }

    fn checked_gpu() -> Option<Gpu> {
        use windows::Win32::Graphics::Direct3D12::ID3D12InfoQueue;
        use windows::core::Interface;

        let debug = std::env::var("TEQUILA_D3D_DEBUG").as_deref() == Ok("1");
        let Some(gpu) = Gpu::get() else {
            assert!(!debug, "debug verification requested but no D3D12 device");
            return None;
        };
        if debug {
            gpu.device.cast::<ID3D12InfoQueue>().expect("D3D12 debug layer must be active");
        }
        Some(gpu)
    }

    #[test]
    fn adjacent_uploads_share_a_tile_but_only_overlapping_bytes_stale_a_seed() {
        let Some(gpu) = checked_gpu() else { return };
        let mut space = Space::new(&gpu.device).unwrap();
        space.shadows = Some(Shadows::new(Limits::WIDE));
        let space = Arc::new(space);
        let mut buffers = Buffers::new(space.clone(), Box::new(|_| {}), Box::new(|_, _| {}));
        buffers.profile = Some(Box::default());
        buffers.diff_uav = true;
        let p = buffers.profile.as_ref().unwrap();
        let n = 32 << 10;
        // Two buffers even share a 4 KiB page. The first also straddles a tile.
        let a = memory(0x9_4f00_0000, 3 * GRANULE as usize) + GRANULE as usize - 16;
        let b = a + n;
        let data = vec![0x5a; n];
        let objects = [a, b].map(|from| object(from, n as u32, 1, 0x81, 0));
        let ids = objects.each_ref().map(|o| o.as_ptr() as usize);
        let locks = [lock(a, ids[0], [0, 0], 2), lock(b, ids[1], [0, 0], 2)];
        // SAFETY: both locks, objects and their disjoint bytes live through the test.
        let unlock = |i: usize| unsafe { buffers.unlocked(locks[i].as_ptr() as usize) };
        for (i, from) in [a, b].into_iter().enumerate() {
            unsafe {
                std::ptr::copy_nonoverlapping(data.as_ptr(), from as *mut u8, n);
                buffers.created(ids[i]);
            }
        }
        for _ in 0..2 {
            unlock(0);
            unlock(1);
        }
        let len = n as u64;
        let tile = || space.stamp(a as u64, len).unwrap();
        let before = tile();
        for byte in 0..8u8 {
            put(b, byte);
            unlock(1);
            unlock(0);
        }
        assert!(tile() > before, "a tile stamp alone would have forced re-seeds");
        assert_eq!(p.first_unlock.load(Relaxed), 2 * len);
        assert_eq!(p.seed_copy.load(Relaxed), 2 * len);
        assert_eq!(p.stale_stamp.load(Relaxed), 0);
        assert_eq!(p.scanned.load(Relaxed), 16 * len);
        assert_eq!(p.tile_only.load(Relaxed), 8 * len);
        assert_eq!(p.uav_skipped.load(Relaxed), 16 * len - 8 * unlock_unit() as u64);
        assert_eq!(p.diffed.load(Relaxed), 8 * unlock_unit() as u64);
        let (window, place) = space.place(a as u64).unwrap();
        // A CPU alias which is not a Buffers unlock writes the last byte of a.
        // The next unchanged unlock must repair it, but leave b's seed valid.
        unsafe { space.write(b as u64 - 1, [0].as_ptr(), 1) }.unwrap();
        assert_ne!(gpu.read_buffer(window, place, len), data);
        unlock(0);
        unlock(1);
        assert_eq!(p.stale_stamp.load(Relaxed), len);
        assert_eq!(p.seeded.load(Relaxed), 5 * len);
        assert_eq!(p.unlock.load(Relaxed), 5 * len + 8 * unlock_unit() as u64);
        assert_eq!(gpu.read_buffer(window, place, len), data);
        // A lengthless root binding can write inside a and all the way into b.
        // Reusing the same root address after re-seeding must notify again.
        for _ in 0..2 {
            buffers.root_uav(a as u64 + 16);
            assert!(!buffers.has_shadows());
            gpu.write_buffer(window, place + len - 4, &[0xff; 8]);
            let before = p.unlock.load(Relaxed);
            for i in [0, 1, 0, 1, 0, 1] {
                unlock(i);
            }
            assert_eq!(p.unlock.load(Relaxed) - before, 4 * len);
            assert_eq!(gpu.read_buffer(window, place + len - 4, 8), [0x5a, 0x5a, 0x5a, 0x5a, 7, 0x5a, 0x5a, 0x5a]);
        }
        for id in ids {
            buffers.released(id);
        }
        assert!(buffers.whys.lock().unwrap().is_empty());
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn a_copied_buffer_uav_excludes_an_existing_shadow_on_every_clear() {
        use crate::render::decode::{BufferView, Form};
        use crate::render::textures::Textures;
        use crate::render::views::{Mapped, Views, WORDS};

        let Some(gpu) = checked_gpu() else { return };
        let space = Arc::new(Space::new(&gpu.device).unwrap());
        let mut buffers = Buffers::new(space.clone(), Box::new(|_| {}), Box::new(|_, _| {}));
        buffers.profile = Some(Box::default());
        let enabled = says("LARP_PC_BUFFER_DIFF") && says("LARP_PC_DIFF_UAV");
        let textures = Arc::new(Textures::new(&gpu.device).unwrap());
        let tables = Arc::new(Mapped::new(&gpu.device, WORDS + GRANULE).unwrap());
        let views = Views::new(&gpu.device, space.clone(), textures, tables, files::Files::new(&gpu.device).unwrap()).unwrap();
        let from = memory(0x9_5000_0000, 2 * GRANULE as usize);
        let at = from as u64;
        let len = 2 * GRANULE;
        let obj = object(from, len as u32, 1, 0x88, 0x8d);
        let id = obj.as_ptr() as usize;
        let locked = lock(from, id, [0, 0], 2);
        // SAFETY: the test owns the live buffer, the lock and both tiles.
        unsafe { buffers.created(id) };
        let unlock = || unsafe { buffers.unlocked(locked.as_ptr() as usize) };
        for _ in 0..3 {
            unlock();
        }
        assert_eq!(buffers.counts.skipped.load(Relaxed), if enabled { len } else { 0 });
        let (window, place) = space.place(at).unwrap();
        let offset = GRANULE - 16;
        let view = BufferView { unordered: true, form: Form::Raw, address: at + offset, count: 8, shift: 0, stride: 1 };
        assert!(views.buffer(3, &view));
        views.copy(4, 3, 1);
        if let Some(shadows) = &space.shadows {
            assert_eq!(shadows.invalidated.load(Relaxed), u64::from(enabled));
            assert!(!buffers.has_shadows());
            assert!(space.shadow_backed(at, PAGE as u64));
            assert!(!space.shadow_backed(at + GRANULE, PAGE as u64));
        }
        // No further view creation, binding notification or CPU stamp on reuse.
        for value in [1, 2, 3] {
            let stamp = space.stamp(at, len);
            gpu.run(|list| unsafe {
                list.SetDescriptorHeaps(&views.heaps());
                list.ClearUnorderedAccessViewUint(views.card(4), views.pt_plain(3), window, &[value; 4], &[]);
            });
            assert_eq!(space.stamp(at, len), stamp);
            assert_eq!(gpu.read_buffer(window, place + offset, 32), value.to_le_bytes().repeat(8));
            unlock();
            assert_eq!(gpu.read_buffer(window, place + offset, 32), [0; 32]);
        }
        assert_eq!(buffers.profile.as_ref().unwrap().uav_guarded.load(Relaxed), if enabled { 3 * len } else { 0 });
        buffers.released(id);
        assert!(buffers.whys.lock().unwrap().is_empty());
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn bindless_and_cached_uavs_survive_slot_and_buffer_reuse_until_the_last_overwrite() {
        use crate::render::decode::{BufferView, Form};
        use crate::render::pipelines::tests::compiled;
        use crate::render::textures::Textures;
        use crate::render::views::{Mapped, NULL, Views, WORDS};
        use std::mem::ManuallyDrop;
        use windows::Win32::Graphics::Direct3D12::*;

        let Some(gpu) = checked_gpu() else { return };
        let Some(code) = compiled("cs_6_6", r#"
            RWByteAddressBuffer cached : register(u0);
            [RootSignature("RootFlags(CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED), DescriptorTable(UAV(u0))")]
            [numthreads(1,1,1)] void main() {
                RWByteAddressBuffer direct = ResourceDescriptorHeap[3];
                direct.Store(0, 0x12345678);
                cached.Store(12, 0x89abcdef);
            }"#) else { return };
        // SAFETY: the program embeds its own root signature. Both live through all dispatches.
        let (root, pso) = unsafe {
            let root: ID3D12RootSignature = gpu.device.CreateRootSignature(0, &code).unwrap();
            let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: ManuallyDrop::new(Some(root.clone())),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            let pso: ID3D12PipelineState = gpu.device.CreateComputePipelineState(&desc).unwrap();
            ManuallyDrop::drop(&mut desc.pRootSignature);
            (root, pso)
        };
        let mut space = Space::new(&gpu.device).unwrap();
        space.shadows = Some(Shadows::new(Limits::WIDE));
        let space = Arc::new(space);
        let mut buffers = Buffers::new(space.clone(), Box::new(|_| {}), Box::new(|_, _| {}));
        buffers.diff_uav = true;
        buffers.profile = Some(Box::default());
        let textures = Arc::new(Textures::new(&gpu.device).unwrap());
        let tables = Arc::new(Mapped::new(&gpu.device, WORDS + GRANULE).unwrap());
        let views = Views::new(&gpu.device, space.clone(), textures, tables, files::Files::new(&gpu.device).unwrap()).unwrap();
        let len = GRANULE;
        let at = memory(0x9_5100_0000, 3 * len as usize) as u64 + 16;
        let objects = [0x81, 1].map(|bind| object(at as usize, len as u32, 1, bind, 0));
        let ids = objects.each_ref().map(|o| o.as_ptr() as usize);
        let unlock = |id| {
            let locked = lock(at as usize, id, [0, 0], 2);
            // SAFETY: both engine objects name this test's committed bytes, one at a time.
            unsafe { buffers.unlocked(locked.as_ptr() as usize) };
        };
        unsafe { buffers.created(ids[0]) };
        for _ in 0..3 { unlock(ids[0]) }
        let skipped = || buffers.counts.skipped.load(Relaxed);
        assert_eq!(skipped(), len);
        let view = |address| BufferView { unordered: true, form: Form::Raw, address, count: 4, shift: 0, stride: 1 };
        assert!(views.buffer(3, &view(at)));
        assert!(views.buffer(5, &view(at + len - 16)));
        let table = Views::ring_slot(0, 0);
        // A visible overwrite leaves the CPU-only descriptor copyable.
        views.copy(5, NULL, 1);
        assert!(!space.shadow_backed(at + len - 16, 16));
        views.copy_many(table, &[NULL, 5, NULL]);
        views.null(5, 1);
        assert!(!space.shadow_backed(at + len - 16, 16), "the copied table owns the last 16 bytes");
        let (window, place) = space.place(at).unwrap();
        for (i, id) in ids.into_iter().enumerate() {
            if i != 0 {
                // The window is reused by a non-UAV object. Neither physical slot changed.
                unsafe { buffers.created(id) };
            }
            for _ in 0..3 { unlock(id) }
            for _ in 0..2 {
                // No binding callback or CPU stamp. Reuse exactly the same heap and table.
                gpu.run(|list| unsafe {
                    list.SetDescriptorHeaps(&views.heaps());
                    list.SetComputeRootSignature(&root);
                    list.SetComputeRootDescriptorTable(0, views.card(table + 1));
                    list.SetPipelineState(&pso);
                    list.Dispatch(1, 1, 1);
                });
                assert_eq!(gpu.read_buffer(window, place, 4), 0x12345678u32.to_le_bytes());
                assert_eq!(gpu.read_buffer(window, place + len - 4, 4), 0x89abcdefu32.to_le_bytes());
                unlock(id);
                assert_eq!(gpu.read_buffer(window, place, len), vec![0; len as usize]);
            }
            if i == 0 { buffers.released(id) }
        }
        assert_eq!(skipped(), len);
        views.null(3, 1);
        assert!(!space.shadow_backed(at, len));
        views.copy(table + 1, NULL, 1);
        // Another writable view abuts the allocation on the same 4 KiB page.
        assert!(views.buffer(6, &view(at + len)));
        let live = crate::render::screen::on("LARP_PC_GUARD_OPT");
        let profile = buffers.profile.as_ref().unwrap();
        assert_eq!(profile.live_guarded.each_ref().map(|n| n.load(Relaxed)), [if live { 5 * len } else { 0 }; 2]);
        assert_eq!(space.shadow_backed(at, len), live);
        for _ in 0..6 { unlock(ids[1]) }
        assert_eq!(skipped(), if live { 5 * len } else { len });
        buffers.released(ids[1]);
        assert!(buffers.whys.lock().unwrap().is_empty());
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn sparse_small_and_large_unlocks_reach_the_card_with_and_without_batching() {
        let Some(gpu) = checked_gpu() else { return };
        let mut space = Space::new(&gpu.device).unwrap();
        space.shadows = Some(Shadows::new(Limits::WIDE));
        let space = Arc::new(space);
        let large = (4 << 20) + 13;
        let from = memory(0x9_4c00_0000, large);
        for (len, bucket) in [(PAGE, 1), (large, 3)] {
            for batch in [true, false] {
                let mut buffers = Buffers::new(space.clone(), Box::new(|_| {}), Box::new(|_, _| {}));
                buffers.batch = batch;
                buffers.profile = Some(Box::default());
                let p = buffers.profile.as_ref().unwrap();
                let obj = object(from, len as u32, 1, 0x10, 0x8d);
                let object = obj.as_ptr() as usize;
                let locked = lock(from, object, [0, 0], 2);
                // SAFETY: the reservation, object, and lock live through the final readback.
                let unlock = || unsafe { buffers.unlocked(locked.as_ptr() as usize) };
                let mut expected = vec![0x37; len];
                unsafe {
                    std::ptr::copy_nonoverlapping(expected.as_ptr(), from as *mut u8, len);
                    buffers.created(object);
                }
                unlock();
                unlock();
                let (window, place) = space.place(from as u64).unwrap();
                let read = || gpu.read_buffer(window, place, len as u64);
                let initial = p.unlock.load(Relaxed);
                expected[64..128].fill(0x65);
                put(from + 64, [0x65u8; 64]);
                unlock();
                let unit = unlock_unit() as u64;
                assert_eq!(p.unlock.load(Relaxed) - initial, unit);
                assert_eq!(read(), expected);
                expected[len - 1] = 0xab;
                put(from + len - 1, 0xabu8);
                unlock();
                unlock();
                let changed = if len == PAGE { 2 * unit } else { unit + 13 };
                assert_eq!(p.diffed.load(Relaxed), changed);
                assert_eq!(p.size[bucket].load(Relaxed), initial + changed);
                assert_eq!(read(), expected);
                buffers.invalidate(from as u64 + len as u64 - 1, 1);
                gpu.write_buffer(window, place + len as u64 - 1, &[0]);
                unlock();
                assert_eq!(p.unlock.load(Relaxed), initial + changed + len as u64);
                assert_eq!(read(), expected);
                buffers.released(object);
                assert!(buffers.whys.lock().unwrap().is_empty());
                assert_eq!(gpu.complaints(), Vec::<String>::new());
            }
        }
    }

    #[test]
    fn a_gpu_copy_without_a_cpu_stamp_invalidates_the_diff_and_restores_the_bytes() {
        let Some(gpu) = checked_gpu() else { return };
        let mut space = Space::new(&gpu.device).unwrap();
        assert_eq!(space.shadows.is_some(), says("LARP_PC_BUFFER_DIFF"));
        if let Some(shadows) = &space.shadows {
            assert_eq!(shadows.limits.max, if crate::render::screen::on("LARP_PC_BUFFER_DIFF_WIDE") { SHADOW_MAX } else { 4 << 20 });
        }
        space.shadows = Some(Shadows::new(Limits::WIDE));
        let space = Arc::new(space);
        let mut buffers = Buffers::new(space.clone(), Box::new(|_| {}), Box::new(|_, _| {}));
        assert_eq!(buffers.diff_uav, says("LARP_PC_DIFF_UAV"));
        buffers.diff_uav = false;
        buffers.handed = true;
        assert_eq!(buffers.batch, says("LARP_PC_BUFFER_DIFF_BATCH"));
        let shadows = space.shadows.as_ref().unwrap();
        // Unaligned first tile, more than a flush span, short final chunk.
        let from = memory(0x9_4b00_0000, 4 * GRANULE as usize) + GRANULE as usize - 16;
        let address = from as u64;
        let len = FLUSH_SPAN + 5 * CHUNK + 16;
        let mut expected = vec![0x57; len];
        let obj = object(from, len as u32, 1, 0x10, 0x8d);
        let object = obj.as_ptr() as usize;
        // SAFETY: the test owns the object, its memory and all the locks below.
        unsafe {
            std::ptr::copy_nonoverlapping(expected.as_ptr(), from as *mut u8, len);
            buffers.created(object);
        }
        let unlock = |range, mode| unsafe { buffers.unlocked(lock(from, object, range, mode).as_ptr() as usize) };
        let all = || unlock([0, 0], 2);
        all();
        all();
        let (window, place) = space.place(address).unwrap();
        let read = || gpu.read_buffer(window, place, len as u64);
        let bytes = || buffers.counts.bytes.load(Relaxed);
        let writes = || space.counts.writes.load(Relaxed);
        let stamp = || space.stamp(address, len as u64).unwrap();
        let before = (bytes(), writes(), stamp());
        all();
        assert_eq!((bytes(), writes(), stamp()), before);
        assert_eq!(buffers.counts.skipped.load(Relaxed), len as u64);
        for i in (0..FLUSH_SPAN + CHUNK).step_by(CHUNK).chain([FLUSH_SPAN + 3 * CHUNK, len - 1]) {
            expected[i] ^= 1;
            put(from + i, expected[i]);
        }
        all();
        assert_eq!(bytes() - before.0, (FLUSH_SPAN - CHUNK + 3 * unlock_unit() + 16) as u64);
        if buffers.batch {
            assert_eq!(writes() - before.1, 1);
            assert_eq!(stamp() - before.2, 3, "one publication per dirty tile");
        } else {
            assert_eq!(writes() - before.1, 4);
            assert_eq!(stamp() - before.2, 6, "the first two runs each cross a tile boundary");
        }
        assert_eq!(read(), expected);
        let before = (bytes(), stamp());
        // Deliberately withhold notification for one probe. A BAR read/compare
        // would discover the sentinel and write here. The CPU-only diff cannot.
        gpu.write_buffer(window, place + 12, &[0; 32]);
        all();
        assert_eq!((bytes(), stamp()), before);
        assert_ne!(read(), expected);
        buffers.invalidate(address + 12, 32);
        assert!(shadows.index.read().unwrap().by_address.is_empty());
        all();
        assert_eq!(bytes() - before.0, len as u64);
        assert_eq!(read(), expected);
        all();
        // The production order: invalidate before recording a GPU copy.
        buffers.invalidate(address + 2 * CHUNK as u64, 32);
        gpu.write_buffer(window, place + 2 * CHUNK as u64, &[0; 32]);
        expected[CHUNK] ^= 1;
        put(from + CHUNK, expected[CHUNK]);
        let before = bytes();
        all();
        assert_eq!(bytes() - before, len as u64);
        assert_eq!(read(), expected);
        unlock([0, 0], 1);
        assert!(shadows.index.read().unwrap().by_address.is_empty());
        all();
        unlock([4, 12], 2);
        assert!(shadows.index.read().unwrap().by_address.is_empty());
        all();
        all();
        // 0x8d SRV locks name an exact subrange, with no 16-byte extension.
        let partial = lock(from + 7, object, [0, 0], 2);
        put(partial.as_ptr() as usize + 0x18, 3u32);
        put(from + 6, [0xffu8; 5]);
        expected[7..10].fill(0xff);
        let before = bytes();
        unsafe { buffers.unlocked(partial.as_ptr() as usize) };
        assert_eq!(bytes() - before, 3);
        assert_eq!(read(), expected);
        assert!(shadows.index.read().unwrap().by_address.is_empty());
        let bounded = lock(from + 6, object, [6, 7], 2);
        let before = bytes();
        unsafe { buffers.unlocked(bounded.as_ptr() as usize) };
        expected[6] = 0xff;
        assert_eq!(bytes() - before, 1);
        assert_eq!(read(), expected);
        put(from + 10, expected[10]);
        all();
        all();
        unsafe { space.write(address + CHUNK as u64, [7u8; 4].as_ptr(), 4) }.unwrap();
        let before = bytes();
        all();
        assert_eq!(bytes() - before, len as u64);
        assert_eq!(read(), expected);
        put(object + 0xe, 0x81u16);
        gpu.write_buffer(window, place + 24, &[0; 4]);
        all();
        assert_eq!(read(), expected);
        assert!(shadows.index.read().unwrap().by_address.is_empty());
        put(object + 0xe, 1u16);
        all();
        assert!(buffers.on_card(object).is_none());
        assert!(shadows.index.read().unwrap().by_address.is_empty());
        all();
        buffers.released(object);
        assert!(shadows.index.read().unwrap().by_address.is_empty());
        // A different object's unordered descriptor can alias the same pages,
        // even after the descriptor table has been cached.
        if says("LARP_PC_BUFFER_DIFF") {
            unsafe { buffers.created(object) };
            all();
            all();
            space.unordered_view(address + 12, 32);
            assert!(!space.shadow_backed(address, len as u64));
            // UAV aliases are tracked in 4 KiB pages, independently of the diff block size.
            assert!(space.shadow_backed(address + 2 * PAGE as u64, PAGE as u64));
            gpu.write_buffer(window, place + 12, &[0; 32]);
            all();
            assert_eq!(read(), expected);
            assert!(shadows.index.read().unwrap().by_address.is_empty());
            buffers.released(object);
        }
        let mut disabled = Space::new(&gpu.device).unwrap();
        disabled.shadows = None;
        let buffers = Buffers::new(Arc::new(disabled), Box::new(|_| {}), Box::new(|_, _| {}));
        unsafe { buffers.created(object) };
        let (window, place) = buffers.space.place(address).unwrap();
        let bytes = || buffers.counts.bytes.load(Relaxed);
        let before = bytes();
        for _ in 0..3 {
            unsafe { buffers.unlocked(lock(from, object, [0, 0], 2).as_ptr() as usize) };
        }
        assert_eq!(bytes() - before, 3 * len as u64);
        assert_eq!(gpu.read_buffer(window, place, len as u64), expected);
        buffers.released(object);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn bytes_with_a_page_missing_are_not_read() {
        const AT: usize = 0x9_4e00_0000;
        const BYTES: usize = 4 * GRANULE as usize;
        // Memory behind the first, the second and the fourth page.
        // SAFETY: plain reservations of our own.
        unsafe {
            assert_eq!(VirtualAlloc(Some(AT as *const _), BYTES, MEM_RESERVE, PAGE_READWRITE) as usize, AT, "the place is free");
            for page in [0, 1, 3] {
                assert!(!VirtualAlloc(Some((AT + page * GRANULE as usize) as *const _), GRANULE as usize, MEM_COMMIT, PAGE_READWRITE).is_null());
            }
        }
        let (at, page) = (AT as u64, GRANULE);
        for (from, len, there) in [
            (0, 1, true),
            (0, 2 * page, true),
            (page - 1, 2, true),
            (8, 2 * page - 8, true),
            (8, 2 * page - 7, false),
            (2 * page - 1, 1, true),
            (2 * page - 1, 2, false),
            (2 * page, 16, false),
            (page, 3 * page, false),
            (3 * page, page, true),
            (3 * page + 5, page, false),
        ] {
            assert_eq!(readable(at + from, len, true), there, "{from:#x} +{len:#x}");
        }
        assert!(!readable(0x10, 16, true));
        // Never promote a successful probe to a permanent piece. Recheck the same address after decommit.
        assert_eq!(piece_end(at), None);
        assert!(readable(at, page, true));
        // SAFETY: the test owns the reserved pages and has no outstanding readers.
        unsafe { VirtualFree(AT as *mut _, GRANULE as usize, MEM_DECOMMIT) }.unwrap();
        assert_eq!(piece_end(at), None);
        assert!(!readable(at, page, true));
    }

    #[test]
    fn handset_rejects_padding_and_non_geometry_bindings() {
        assert_eq!(size_of::<Record>(), 24);
        let record = Record { address: 0x10000, len: 32, shown: false, what: 0 };
        let layout = |bind: u64| (bind << 48) | (4 << 32) | 5;
        for bind in [1, 2, 8, 9] {
            assert!(record.handset_range(layout(bind), 20));
            assert!(!record.handset_range(layout(bind), 21));
            assert!(!record.handset_range(layout(bind), 0));
        }
        for bind in [0, 4, 5, 0x80, 0x88] {
            assert!(!record.handset_range(layout(bind), 4));
        }
        assert!(!record.handset_range(layout(1) + 4, 4)); // exceeds the registered size
    }

    #[test]
    #[ignore = "requires a D3D12 GPU with CPU-visible memory, run in its own process"]
    fn handset_updates_the_checked_prefix_and_restores_it() {
        // As in the game, Windows 10 needs this before the first device.
        crate::render::cvv::probe::ask_windows();
        let gpu = checked_gpu().expect("D3D12 device required");
        let m = memory(0x9_5a00_0000, 1 << 20);
        let space = Arc::new(Space::new(&gpu.device).expect("the space"));
        let buffers = Buffers::new(space.clone(), Box::new(|_| {}), Box::new(|_, _| {}));
        for bind in [1, 2, 8] {
            let at = m + bind as usize * 0x10000;
            let mut buffer = object(at, 5, 4, bind, 0);
            buffer[7] = at as u64; // Identical addresses still need an upload.
            let id = buffer.as_ptr() as usize;
            put(at, [1u32, 2, 3, 4, 5]);
            assert!(!buffers.handset(id, at, 20, false));
            // SAFETY: the test owns and retains the object and its backing.
            unsafe { buffers.created(id) };
            let first = || {
                // SAFETY: the samples are in the live card allocation.
                unsafe { space.pointer(at as u64).unwrap().cast::<[u32; 2]>().read_unaligned() }
            };
            assert_eq!(first(), [1, 2]);
            put(at, [11u32, 22]);
            assert!(buffers.handset(id, at, 20, false));
            assert!(!buffers.handset(id, at, 21, true)); // padded size is 32
            assert!(!buffers.handset(id, at + 4, 4, true));
            assert!(!buffers.handset(id, at, 0, true));
            assert!(!buffers.handset(usize::MAX, at, 4, true));
            assert_eq!(first(), [1, 2]);
            assert!(buffers.handset(id, at, 4, true));
            assert_eq!(first(), [11, 2]);
            put(at, [1u32, 2]);
            assert!(buffers.handset(id, at, 20, true));
            assert_eq!(first(), [1, 2]);
            buffers.released(id);
            assert!(!buffers.handset(id, at, 20, true));
        }
    }

    #[test]
    fn the_card_has_what_the_processor_wrote_as_long_as_the_buffer_lives() {
        let Some(gpu) = checked_gpu() else { return };
        const AT: usize = 0x9_4000_0000;
        let m = memory(AT, 1 << 20);
        let space = Arc::new(Space::new(&gpu.device).expect("the space"));
        let (told, went) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(Vec::new())));
        let buffers = Buffers::new(space.clone(), {
            let told = told.clone();
            Box::new(move |record| told.lock().unwrap().push(record))
        }, {
            let went = went.clone();
            Box::new(move |address, len| went.lock().unwrap().push((address, len)))
        });
        // SAFETY: the card's memory behind an address the test has backed.
        let on_card = |at: usize| unsafe { space.pointer(at as u64).expect("memory of the card's").cast::<u32>().read_unaligned() };
        let at = |o: &Box<[u64; 9]>| o.as_ptr() as usize;

        // Made with bytes in it, 20 of them rounded up to 32 (vertices).
        put(m + 0x100, [1u32, 2, 3, 4, 5]);
        let a = object(m + 0x100, 5, 4, 1, 0);
        // SAFETY: objects and locks of the test's, here and below.
        unsafe { buffers.created(at(&a)) };
        assert_eq!([0, 4, 16].map(|i| on_card(m + 0x100 + i)), [1, 2, 5]);
        assert_eq!(buffers.held(at(&a)), Some(((m + 0x100) as u64, 32)));
        // Written again, but the lock says only which part; then all of it; a lock to read changes nothing.
        put(m + 0x100, [10u32, 20, 30, 40, 50]);
        unsafe { buffers.unlocked(lock(m + 0x100, at(&a), [4, 12], 2).as_ptr() as usize) };
        assert_eq!([0, 4, 8, 12].map(|i| on_card(m + 0x100 + i)), [1, 20, 30, 4]);
        put(m + 0x100, [11u32, 21]);
        unsafe { buffers.unlocked(lock(m + 0x100, at(&a), [0, 0], 1).as_ptr() as usize) };
        assert_eq!(on_card(m + 0x100), 1);
        unsafe { buffers.unlocked(lock(m + 0x100, at(&a), [0, 0], 2).as_ptr() as usize) };
        assert_eq!([0, 4, 8].map(|i| on_card(m + 0x100 + i)), [11, 21, 30]);
        // Without a lock.
        put(m + 0x100, 12u32);
        unsafe { buffers.filled(at(&a)) };
        assert_eq!(on_card(m + 0x100), 12);

        // Memory both write is shown in place, if it was opened when it was new: nothing is copied, nothing is held.
        pieces::open_with(&gpu.device).expect("a device that opens memory");
        let new = pieces::new(1 << 20, 0).expect("a piece") + 0x2_0000;
        let b = object(new, 64, 4, 0, 2);
        unsafe { buffers.created(at(&b)) };
        put(new, 77u32);
        assert_eq!((on_card(new), space.pointer(new as u64).unwrap() as usize), (77, new));
        assert_eq!(buffers.on_card(at(&b)), None);
        let before = buffers.counts.bytes.load(Relaxed);
        unsafe { buffers.unlocked(lock(new, at(&b), [4, 16], 2).as_ptr() as usize) };
        let skipped = if buffers.in_place { 12 } else { 0 };
        assert_eq!(buffers.counts.already_there.load(Relaxed), skipped);
        assert_eq!(buffers.counts.bytes.load(Relaxed) - before, 12 - skipped);
        // A staging pointer on the very same shown object must still copy exactly the bytes named.
        let staged = [99u32; 64];
        unsafe { buffers.unlocked(lock(staged.as_ptr() as usize, at(&b), [4, 8], 2).as_ptr() as usize) };
        assert_eq!([on_card(new), on_card(new + 4), on_card(new + 8)], [77, 99, 0]);
        // In a permanent piece but on distinct granules, this one belongs to the card.
        let start = new + 0x1_fff0;
        let known = object(start, 32, 4, 0, 0);
        let end = (new + 0xe_0000) as u64;
        assert_eq!(piece_end(start as u64), Some(end));
        assert_eq!(piece_end(end - 1), Some(end));
        assert_ne!(piece_end(end), Some(end));
        put(start, [42u32; 32]);
        let hits = || buffers.profile.as_ref().map(|p| p.known.load(Relaxed));
        let before = hits();
        unsafe { buffers.created(at(&known)) };
        assert_eq!(hits(), before.map(|n| n + u64::from(buffers.pieces)));
        assert_eq!([on_card(start), on_card(start + 124)], [42, 42]);
        assert!(buffers.shown(new as u64, GRANULE));
        assert!(!buffers.shown(new as u64, GRANULE + 1), "the second granule has separate backing");
        assert_eq!(buffers.counts.parts.load(Relaxed), 3);
        // The lock pointer of a suballocation is its destination, even with plausible-looking part offsets.
        let inside = object(new, 16, 1, 0, INSIDE | 2);
        put(start, [66u32; 4]);
        unsafe { buffers.unlocked(lock(start, at(&inside), [4, 8], 2).as_ptr() as usize) };
        assert_eq!([on_card(start), on_card(start + 12), on_card(new)], [66, 66, 77]);
        assert_eq!(buffers.counts.parts.load(Relaxed), 3);
        put(start, [42u32; 4]);
        // A GPU-side change is invisible in the CPU source. An unchanged source must restore it on unlock.
        unsafe { buffers.unlocked(lock(start, at(&known), [0, 0], 2).as_ptr() as usize) };
        let stamp = space.stamp(start as u64, 128).unwrap();
        unsafe { space.pointer(start as u64).unwrap().cast::<u32>().write(0) };
        unsafe { buffers.unlocked(lock(start, at(&known), [0, 0], 2).as_ptr() as usize) };
        assert_eq!(on_card(start), 42);
        assert_eq!(space.stamp(start as u64, 128), Some(stamp + 2));
        buffers.released(at(&known));
        // Streamed memory was not: a copy when it is made and whenever the engine has filled it, and Windows gets the page back.
        let dents = object(m + 0x8_0000, 16, 4, 1, 2);
        put(m + 0x8_0000, 70u32);
        unsafe { buffers.created(at(&dents)) };
        assert_eq!(buffers.on_card(at(&dents)), Some(((m + 0x8_0000) as u64, 64)));
        put(m + 0x8_0000, 71u32);
        assert_eq!((space.is_shown((m + 0x8_0000) as u64), on_card(m + 0x8_0000)), (false, 70));
        unsafe { buffers.filled(at(&dents)) };
        assert_eq!((on_card(m + 0x8_0000), space.opened_by_address()), (71, 0));
        buffers.released(at(&dents));
        // SAFETY: memory of the test's that nobody has any more.
        unsafe { VirtualFree((m + 0x8_0000) as *mut _, 0x1_0000, MEM_DECOMMIT) }.expect("the page goes back");
        // Shown because a view of it came first: the buffer has the card's memory all the same, and who has views of it is told.
        let early = (m + 0x5_0000) as u64;
        assert_eq!(space.show(early, 64, Wants::Perhaps), Ok(true));
        let f = object(m + 0x5_0000, 16, 4, 0, 0);
        put(m + 0x5_0000, 8u32);
        unsafe { buffers.created(at(&f)) };
        assert_eq!((space.is_shown(early), on_card(m + 0x5_0000), std::mem::take(&mut *went.lock().unwrap())), (false, 8, vec![(early, 64)]));
        put(m + 0x5_0000, 9u32);
        assert_eq!(on_card(m + 0x5_0000), 8);
        buffers.released(at(&f));
        // The one both use goes, and nobody needs the title's memory there any more; made again it does.
        assert!(!space.may_go(new as u64));
        buffers.released(at(&b));
        assert!(space.may_go(new as u64));
        unsafe { buffers.created(at(&b)) };
        unsafe { buffers.created(at(&b)) };
        buffers.released(at(&b));
        assert!(space.may_go(new as u64) && went.lock().unwrap().is_empty());
        // Beside memory of the card's it gets a copy like the others.
        put(m + 0x200, 5u32);
        let c = object(m + 0x200, 4, 4, 0, 3);
        unsafe { buffers.created(at(&c)) };
        put(m + 0x200, 6u32);
        assert_eq!(on_card(m + 0x200), 5);
        unsafe { buffers.unlocked(lock(m + 0x200, at(&c), [0, 0], 2).as_ptr() as usize) };
        assert_eq!(on_card(m + 0x200), 6);

        // Constants: the record is passed on.
        let d = object(m + 0x3000, 4, 16, CONSTANTS, 0);
        put(at(&d) + 0x38, 0x1234usize);
        unsafe { buffers.created(at(&d)) };
        assert_eq!(*told.lock().unwrap(), [0x1234]);

        // Gone: by the engine's word, by streaming, and because the object was made again.
        let far = memory(AT + (32 << 20), 1 << 20);
        buffers.released(at(&a));
        buffers.released(at(&a));
        put(at(&d) + 0x18, far);
        unsafe { buffers.created(at(&d)) };
        let addresses = || buffers.books.shards.iter().flat_map(|s| s.lock().unwrap().by_address.clone()).collect::<BTreeSet<_>>();
        assert_eq!(addresses(), BTreeSet::from([((m + 0x200) as u64, at(&c)), (far as u64, at(&d))]));
        assert!(space.backed(far as u64, 64));
        buffers.streamed_out(far as u64, 0x1000);
        buffers.streamed_out(far as u64, 0x1000);
        assert_eq!(buffers.counts.stream_ranges.load(Relaxed), 2);
        assert_eq!(buffers.counts.streamed_out.load(Relaxed), 1);
        assert_eq!(buffers.counts.remade.load(Relaxed), 1);
        assert_eq!(addresses(), BTreeSet::from([((m + 0x200) as u64, at(&c))]));
        buffers.released(at(&d));
        // (The memory goes some frames later, and only what nobody holds.)
        (0..10).for_each(|_| space.frame());
        assert!(space.backed((m + 0x200) as u64, 16) && !space.backed(far as u64, 16));
        // An object whose memory cannot be read has some on the card all the same.
        let e = object(AT + (64 << 20), 4, 4, 0, 0);
        unsafe { buffers.created(at(&e)) };
        assert_eq!(buffers.whys.lock().unwrap().keys().cloned().collect::<Vec<_>>(), ["memory the processor cannot read"]);
        // One in the pool of the render targets has too, and there it is as it should be.
        let pool = memory::pool_range(1 << 20);
        let f = object(pool + 0x100, 4, 4, 0, 1);
        // SAFETY: an object of the test's.
        unsafe { buffers.created(at(&f)) };
        assert!(space.backed(pool as u64 + 0x100, 16) && memory::in_pool(pool as u64) && !memory::in_pool(pool as u64 + (1 << 20)));
        assert_eq!((buffers.whys.lock().unwrap().values().sum::<u64>(), buffers.counts.pooled.load(Relaxed)), (1, 1));
        assert_eq!(buffers.line().contains("buffer profile:"), buffers.profile.is_some());
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn cached_frame_heap_honours_a_valid_partial_unlock_and_falls_back_to_whole() {
        let Some(gpu) = checked_gpu() else { return };
        let space = Arc::new(Space::new(&gpu.device).unwrap());
        let address = 0x2fa0_0000;
        let cpu = space.arena(address, 4 * GRANULE, GRANULE, GRANULE).unwrap() + GRANULE as usize;
        let buffers = Buffers::new(space.clone(), Box::new(|_| {}), Box::new(|_, _| {}));
        let o = object(cpu, 32, 1, 0, 0);
        let obj = o.as_ptr() as usize;
        let (window, at) = space.place(address + GRANULE).unwrap();
        let read = || gpu.read_buffer(window, at, 32);
        put(cpu, [1u8; 32]);
        // SAFETY: the object and all locks refer to the same live 32 bytes of the test arena.
        unsafe { buffers.created(obj) };
        assert_eq!(read(), [1; 32]);
        put(cpu, [2u8; 32]);
        unsafe { buffers.unlocked(lock(cpu, obj, [3, 19], 2).as_ptr() as usize) };
        // (Where the card reads the processor's bytes in place, it sees what was written beside that part as well.)
        let in_place = space.line().contains("read by the card in place");
        let mut expected = [if buffers.arena_parts && !in_place { 1 } else { 2 }; 32];
        expected[3..19].fill(2);
        assert_eq!(read(), expected);
        unsafe { buffers.unlocked(lock(cpu, obj, [3, 33], 2).as_ptr() as usize) };
        assert_eq!(read(), [2; 32]);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }
}
