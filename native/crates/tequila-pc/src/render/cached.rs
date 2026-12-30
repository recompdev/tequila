//! Memory the engine writes for the card and reads itself: the processor's own, with a copy on the card.
//!
//! On the console three of the frame heaps and a few pools (what is placed in the world, draws, transforms) are memory the processor keeps
//! in its caches, and the card does not look into those. So the engine says of every stretch when it is done with it, and has the caches
//! written back: of the frame heaps once a frame, in a job whose end the card waits for, and piece by piece of what is added later. (One
//! function does it, called from 33 places.)
//!
//! On a PC such memory is ordinary memory, which the card reads over the bus, and it reads much of it in small pieces: 1.5 ms of a frame at
//! 2560x1440. In the card's memory it cannot be: the processor reads that 65 times slower, and the game went at 12 frames a second. So there
//! are both, and a stretch goes to the card when the engine says that it is done. For Native Next the LASTING job may skip equal pages
//! after an exact comparison with its own last publication. Every small publication still goes to the card at once.
//!
//! The engine forgets one thing, which nobody sees on the console because the caches are small there and what is in them reaches the memory
//! soon enough: the record of a draw that no batch takes ([`super::hooks`], `draw_described`). We say that for it.
//! `LARP_PC_RENDER_CACHED_CHECK=1` looks for more of that kind, in the frame heaps at each of their turns and in all of it now and then.
//!
//! Exactly the bytes that were named are copied, though the console writes back whole lines of a cache: two threads that are done with
//! neighbours in one line would else put the other's old bytes over its new ones.
//!
//! What the job copies is large, and threads go on with the lasting data in it. A cache has the newest bytes whoever writes them back; of two
//! copies the last one stays, and that may have begun first. So the job looks after each [`BLOCK`] whether somebody was done with a piece of
//! it meanwhile, and copies that block again.
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hasher};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Acquire, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Mutex, MutexGuard, OnceLock, RwLock};
use std::time::Instant;

/// A line of a cache, and what the card's memory is best written in.
const LINE: usize = 64;
/// What the check looks at in one piece.
const PAGE: usize = 4096;
/// A large stretch is copied in blocks of this many bytes, each until nobody was at work in it.
const BLOCK: usize = 64 << 10;
/// From this many bytes on the time of a copy is taken.
const LARGE: usize = 64 << 10;
/// One stretch in [`Cached::sent`]; the bytes lie below.
const ONE: u64 = 1 << 40;

// Pass 12, Nerr / beef-71 (d0e52bc, GPL-3.0-or-later). Separate hot counters from read-only mappings.
const SHARDS: usize = 16;
static NEXT: AtomicUsize = AtomicUsize::new(0);
thread_local! {
    static SLOT: usize = NEXT.fetch_add(1, Relaxed) % SHARDS;
    // Trace only. Adjacency on one thread says nothing about when the
    // card may read the previous range, so never use this to defer a copy.
    static LAST_SMALL: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

#[repr(align(64))]
#[derive(Default)]
struct Sent {
    bytes_and_count: AtomicU64,
    /// Small publications (high 32) and those following their neighbour (low 32).
    neighbours: AtomicU64,
}

#[repr(align(64))]
#[derive(Default)]
struct Counters {
    large: AtomicU64,
    ns: AtomicU64,
    again: AtomicU64,
}

pub(crate) struct Cached {
    /// Where the processor has it, and where it finds the card's copy.
    own: usize,
    card: usize,
    len: usize,
    small_copy: bool,
    batch_whole: bool,
    early_count: bool,
    metrics: bool,
    /// One stretch (ONE) and the byte count per update, distributed over cache lines.
    sent: Box<[Sent]>,
    counters: Counters,
    /// Of each block how often somebody was done with a piece of it; and how many blocks were copied again since the last line.
    pieces: Box<[AtomicU64]>,
    lasting: Option<Box<Lasting>>,
    /// With `LARP_PC_RENDER_CACHED_CHECK=1`.
    watch: Option<Watch>,
}

/// One byte of conservative GPU-write protection per 64 KiB of the arena.
/// The byte-for-byte mirror, if any, covers only LASTING, never the frame heaps.
struct Lasting {
    writable: Box<[AtomicBool]>,
    /// Root UAVs may cover the remainder of an entire window. Once guarded,
    /// rebinding the same suffix must not revisit every block on every draw.
    guarded_tail: AtomicUsize,
    /// Only a relocation needs an exclusive lock here. Unrelated heaps run
    /// beside ordinary LASTING jobs and never acquire the mirror mutex.
    range: RwLock<(usize, usize)>,
    mirror: Mutex<Mirror>,
}

impl Lasting {
    fn new(blocks: usize) -> Box<Self> {
        Box::new(Self {
            writable: (0..blocks).map(|_| AtomicBool::new(false)).collect(),
            guarded_tail: AtomicUsize::new(blocks),
            range: RwLock::default(),
            mirror: Mutex::default(),
        })
    }
}

#[derive(Default)]
struct Mirror {
    from: usize,
    bytes: Vec<u8>,
    /// Valid precisely for the generation observed before publication.
    versions: Vec<Option<u64>>,
    cooldown: u32,
    totals: LastingTotals,
}

#[derive(Default)]
struct LastingTotals {
    calls: u64,
    logical: u64,
    sent: u64,
    compared: u64,
    dirty: u64,
    guarded: u64,
    fallback: u64,
    ns: u64,
}

// Use raw pointers for the engine's memory. Its threads may still be filling a
// neighbouring draw while this job scans a block. As with ordinary whole copies,
// the store fence and generation check cover concurrent small publications.
unsafe extern "C" {
    fn memcmp(a: *const std::ffi::c_void, b: *const std::ffi::c_void, bytes: usize) -> i32;
}

/// What the engine said, to find what it did not.
struct Watch {
    /// What the card must have.
    shadow: Mutex<Vec<u8>>,
    /// Who said something: the place in the engine's code, how often, and of how many bytes.
    who: Mutex<HashMap<usize, (u64, u64)>>,
    /// Pages with bytes it had not said when last looked at, each with a mark of what was in it.
    open: Mutex<Vec<(usize, u64)>>,
}

impl Watch {
    fn new(len: usize) -> Watch {
        Watch { shadow: Mutex::new(vec![0; len]), who: Mutex::default(), open: Mutex::default() }
    }

    fn shadow(&self) -> MutexGuard<'_, Vec<u8>> {
        self.shadow.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Bytes that are others now than the engine last said: where a stretch of them begins, its length, and how many of it they are.
pub(crate) type Unsaid = (usize, usize, usize);

/// Whether what the engine never said is looked for.
fn checked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_PC_RENDER_CACHED_CHECK").is_ok_and(|v| v.trim() == "1"))
}

impl Cached {
    /// # Safety
    /// Both are `len` bytes of nought, mapped for as long as this lives, and lie alike within a [`LINE`].
    pub(crate) unsafe fn new(own: usize, card: usize, len: usize) -> Cached {
        debug_assert_eq!(own % LINE, card % LINE);
        let pieces = (0..len.div_ceil(BLOCK)).map(|_| AtomicU64::new(0)).collect();
        let lasting = (crate::native_next() && super::dlss_inputs::says("LARP_PC_NEXT_LASTING") && !checked())
            .then(|| Lasting::new(len.div_ceil(BLOCK)));
        let shards = if super::dlss_inputs::says("LARP_PC_CACHED_SHARDS") { SHARDS } else { 1 };
        Cached {
            own, card, len, pieces, lasting,
            small_copy: super::dlss_inputs::says("LARP_PC_CACHED_SMALL_COPY"),
            batch_whole: std::env::var("LARP_PC_BATCH_WHOLE").as_deref() == Ok("1"),
            early_count: super::screen::on("LARP_PC_NATIVE_FEED") && super::dlss_inputs::says("LARP_PC_CACHED_EARLY_COUNT"),
            metrics: super::screen::on("LARP_PC_QUEUE_METRICS"),
            sent: (0..shards).map(|_| Sent::default()).collect(),
            counters: Counters::default(),
            watch: checked().then(|| Watch::new(len)),
        }
    }

    /// The engine is done with a stretch of memory: the card is to see it. `false`: nothing of it is in here.
    ///
    /// # Safety
    /// As the engine promises: the stretch is memory of its own, and nobody writes to it now.
    pub(crate) unsafe fn written_back(&self, at: usize, bytes: usize) -> bool {
        let Some((off, n)) = self.inside(at, bytes) else {
            if self.metrics {
                LAST_SMALL.set((0, 0));
            }
            return false;
        };
        let began = (n >= LARGE).then(Instant::now);
        if self.metrics {
            let previous = LAST_SMALL.replace(if n < LARGE { (self.own, off + n) } else { (0, 0) });
            if n < LARGE {
                let adjacent = u64::from(previous == (self.own, off));
                self.shard().neighbours.fetch_add((1 << 32) + adjacent, Relaxed);
            }
        }
        // A locked statistics update immediately after sfence serializes the
        // producer's next independent work with the write-combining drain.
        // Charge the small stretch on entry instead. This counter is read only
        // by line(), never as a completion signal. The generation increment,
        // exact copy and its per-publication store fence are unchanged.
        let early = self.early_count && n < LARGE && self.watch.is_none();
        if early {
            self.said(n, None);
        }
        // (First: who is copying the block sees it, or is over before this begins.)
        self.pieces[off / BLOCK..=(off + n - 1) / BLOCK].iter().for_each(|p| _ = p.fetch_add(1, SeqCst));
        // SAFETY: inside; the rest is the caller's.
        unsafe { self.copy(off, n) };
        if !early {
            self.said(n, began);
        }
        true
    }

    /// The same for a large stretch in which threads may be at work: whatever they are done with, here too, the card has their newest bytes in
    /// the end.
    ///
    /// # Safety
    /// The stretch is memory of the engine's. What is written to it meanwhile is said to be done, or comes with the next call.
    pub(crate) unsafe fn written_back_whole(&self, at: usize, bytes: usize) {
        // Distinct frame heaps may still publish in parallel. If a heap ever
        // aliases LASTING, its writes must retire before the next comparison.
        let reader = self.lasting.as_ref().map(|l| l.range.read().unwrap_or_else(|e| e.into_inner()));
        let mut alias = None;
        if let (Some(l), Some(r)) = (&self.lasting, &reader) && let Some((off, n)) = self.inside(at, bytes) {
            let first = off.max(r.0);
            let end = (off + n).min(r.0 + r.1);
            if first < end {
                alias = Some(l.mirror.lock().unwrap_or_else(|e| e.into_inner()));
                for v in &self.pieces[first / BLOCK..=(end - 1) / BLOCK] {
                    v.fetch_add(1, SeqCst);
                }
            }
        }
        // SAFETY: the caller's.
        unsafe { self.full(at, bytes) };
        drop(alias);
        drop(reader);
    }

    /// # Safety
    /// As written_back_whole(). Called under the reader or writer lock when tracking.
    unsafe fn full(&self, at: usize, bytes: usize) {
        if self.metrics {
            LAST_SMALL.set((0, 0));
        }
        // SAFETY: inside; the rest is the caller's.
        if self.batch_whole && bytes >= 2 * BLOCK && self.watch.is_none() {
            self.grouped(at, bytes, |off, n| unsafe { self.copy(off, n) });
        } else {
            self.whole(at, bytes, |off, n| unsafe { self.copy(off, n) });
        }
    }

    pub(crate) fn tracks_lasting(&self) -> bool {
        self.lasting.is_some()
    }

    /// Called *before* a GPU write can be recorded or a writable descriptor is
    /// exposed. Its lifetime can outlast the frame, so never re-enable a block.
    pub(crate) fn external_writer(&self, at: usize, bytes: usize) {
        if let Some(l) = &self.lasting && let Some((off, n)) = self.inside(at, bytes) {
            let first = off / BLOCK;
            let end = (off + n).div_ceil(BLOCK);
            let tail = l.guarded_tail.load(Acquire);
            for i in first..end.min(tail) {
                if !l.writable[i].load(Acquire) {
                    l.writable[i].store(true, SeqCst);
                    // A comparison already in progress may have sampled false.
                    // Make that block retry through the normal guarded path.
                    self.pieces[i].fetch_add(1, SeqCst);
                }
            }
            if first < tail && end >= tail {
                l.guarded_tail.fetch_min(first, SeqCst);
            }
        }
    }

    /// # Safety
    /// As written_back_whole(). Only for the persistent range in Turns, before
    /// COUNTED. Small publishers never wait for the mirror lock.
    pub(crate) unsafe fn written_back_lasting(&self, at: usize, bytes: usize) {
        let Some(l) = &self.lasting else {
            // SAFETY: the caller's.
            return unsafe { self.full(at, bytes) };
        };
        let Some((off, n)) = self.inside(at, bytes) else { return };
        let began = Instant::now();
        // All large copies acquire the range first, then (only on overlap)
        // the mirror. Hold the range until the publication is complete so a
        // concurrent relocation cannot make yesterday's extent stale.
        let range = l.range.read().unwrap_or_else(|e| e.into_inner());
        let (_stable, _moved) = if *range == (off, n) {
            (Some(range), None)
        } else {
            drop(range);
            let mut range = l.range.write().unwrap_or_else(|e| e.into_inner());
            *range = (off, n);
            (None, Some(range))
        };
        let mut mirror = l.mirror.lock().unwrap_or_else(|e| e.into_inner());
        let m = &mut *mirror;
        if self.metrics {
            LAST_SMALL.set((0, 0));
        }
        let mut sent = n as u64;
        // Re-seed after a move, a resize or any period of unconditional copies.
        // Bound both the allocation and the cost of sampling dense updates.
        let same = (m.from, m.bytes.len()) == (off, n);
        if !same {
            m.cooldown = 0;
            m.versions.clear();
            m.bytes.clear();
        }
        let extent = (off + n).div_ceil(BLOCK) - off / BLOCK;
        if m.cooldown != 0 || !(2 * BLOCK..=32 << 20).contains(&n) || self.watch.is_some()
            || (!same && (m.bytes.try_reserve_exact(n).is_err() || m.versions.try_reserve_exact(extent).is_err()))
        {
            m.cooldown = m.cooldown.saturating_sub(1);
            m.versions.clear();
            m.totals.fallback += 1;
            // SAFETY: the caller's. No comparison until a fresh snapshot is captured.
            unsafe { self.full(at, bytes) };
        } else {
            let seed = m.versions.is_empty();
            if seed {
                m.from = off;
                m.bytes.resize(n, 0);
                m.versions.resize(extent, None);
            }
            sent = 0;
            self.whole_blocks(off, n, |start, len, generation| {
                let i = start / BLOCK;
                let version = &mut m.versions[i - off / BLOCK];
                if l.writable[i].load(Acquire) {
                    *version = None;
                    m.totals.guarded += len as u64;
                    sent += len as u64;
                    // SAFETY: a clipped block. GPU writes preclude a comparison.
                    unsafe { self.copy(start, len) };
                    return;
                }
                // A small write could have changed the card and the CPU could
                // since have returned to its earlier value. Never compare across it.
                let valid = *version == Some(generation);
                *version = Some(generation);
                let first = start - off;
                let snapshot = &mut m.bytes[first..first + len];
                if valid {
                    m.totals.compared += len as u64;
                }
                for (j, page) in snapshot.chunks_mut(PAGE).enumerate() {
                    let pos = start + j * PAGE;
                    let source = (self.own + pos) as *const u8;
                    // SAFETY: exact extent of this block. Only the writer touches
                    // the mirror. Both GPU bytes and mirror must reflect a single
                    // sample, even if the engine immediately starts the next update.
                    unsafe {
                        if valid && memcmp(source.cast(), page.as_ptr().cast(), page.len()) == 0 {
                            continue;
                        }
                        std::ptr::copy_nonoverlapping(source, page.as_mut_ptr(), page.len());
                        std::ptr::copy_nonoverlapping(page.as_ptr(), (self.card + pos) as *mut u8, page.len());
                    }
                    sent += page.len() as u64;
                    if valid {
                        m.totals.dirty += page.len() as u64;
                    }
                }
            });
            // Includes guards, stale generations and replays. Dense traffic goes
            // straight to the old copy path, with an occasional two-frame probe.
            if !seed && sent * 3 > n as u64 {
                m.cooldown = 30;
            }
            self.said(sent.min(n as u64) as usize, Some(began));
        }
        if self.metrics {
            m.totals.calls += 1;
            m.totals.sent += sent;
            m.totals.logical += n as u64;
            m.totals.ns += began.elapsed().as_nanos() as u64;
        }
    }

    // Sample all generations before a contiguous copy and check each after
    // its stores are visible. Only a racing block needs another copy. Never
    // widen either endpoint or combine writes from independent publishers.
    fn grouped(&self, at: usize, bytes: usize, mut copy: impl FnMut(usize, usize)) {
        const GROUP: usize = 8;
        let Some((off, n)) = self.inside(at, bytes) else { return };
        let began = Instant::now();
        let mut from = off;
        while from < off + n {
            let first = from / BLOCK;
            let last = (first + GROUP).min((off + n).div_ceil(BLOCK));
            let to = (last * BLOCK).min(off + n);
            let cells = &self.pieces[first..last];
            let mut versions = [0; GROUP];
            for (dst, cell) in versions.iter_mut().zip(cells) {
                *dst = cell.load(Acquire);
            }
            copy(from, to - from);
            // SAFETY: all x86-64 CPUs support mfence. As in whole(), the
            // generation recheck must not pass the write-combined stores.
            unsafe { std::arch::x86_64::_mm_mfence() };
            for (i, cell) in cells.iter().enumerate() {
                let mut before = versions[i];
                for _ in 1..1000 {
                    let now = cell.load(Acquire);
                    if now == before {
                        break;
                    }
                    self.counters.again.fetch_add(1, Relaxed);
                    before = now;
                    let lo = (BLOCK * (first + i)).max(from);
                    copy(lo, ((first + i + 1) * BLOCK).min(to) - lo);
                    // SAFETY: as above.
                    unsafe { std::arch::x86_64::_mm_mfence() };
                }
            }
            from = to;
        }
        self.said(n, Some(began));
    }

    /// `copy` copies some bytes at a place in here.
    fn whole(&self, at: usize, bytes: usize, copy: impl Fn(usize, usize)) {
        let Some((off, n)) = self.inside(at, bytes) else { return };
        let began = Instant::now();
        self.whole_blocks(off, n, |start, len, _| copy(start, len));
        self.said(n, Some(began));
    }

    fn whole_blocks(&self, off: usize, n: usize, mut copy: impl FnMut(usize, usize, u64)) {
        let mut from = off;
        while from < off + n {
            let (block, to) = (&self.pieces[from / BLOCK], ((from / BLOCK + 1) * BLOCK).min(off + n));
            // (An end, should somebody never stop: then he is the last one to copy.)
            for _ in 0..1000 {
                let before = block.load(Acquire);
                copy(from, to - from, before);
                // What was copied is there before it is looked: a load does not wait for the stores in front of it.
                // SAFETY: every x86-64 processor has it.
                unsafe { std::arch::x86_64::_mm_mfence() };
                if block.load(Acquire) == before {
                    break;
                }
                self.counters.again.fetch_add(1, Relaxed);
            }
            from = to;
        }
    }

    /// The part of a stretch that is in here: where it begins, and its bytes.
    fn inside(&self, at: usize, bytes: usize) -> Option<(usize, usize)> {
        let (from, to) = (at.max(self.own), at.saturating_add(bytes).min(self.own + self.len));
        (from < to).then(|| (from - self.own, to - from))
    }

    /// # Safety
    /// `n` bytes at `off` are in here.
    unsafe fn copy(&self, off: usize, n: usize) {
        let from = (self.own + off) as *const u8;
        // SAFETY: the caller's.
        unsafe { send(from, (self.card + off) as *mut u8, n, self.small_copy) };
        if let Some(w) = &self.watch {
            // SAFETY: as above.
            unsafe { std::ptr::copy_nonoverlapping(from, w.shadow().as_mut_ptr().add(off), n) };
        }
    }

    #[inline]
    fn shard(&self) -> &Sent {
        let slot = SLOT.with(|&i| i) & (self.sent.len() - 1);
        &self.sent[slot]
    }

    fn said(&self, n: usize, began: Option<Instant>) {
        self.shard().bytes_and_count.fetch_add(ONE + n as u64, Relaxed);
        if let Some(began) = began {
            self.counters.large.fetch_add(n as u64, Relaxed);
            self.counters.ns.fetch_add(began.elapsed().as_nanos() as u64, Relaxed);
        }
    }

    /// The pages of 4 KiB with bytes that are others now than the engine last said, with a mark of what is in them.
    fn open(&self, w: &Watch) -> Vec<(usize, u64)> {
        let shadow = w.shadow();
        // SAFETY: mapped for as long as this lives; that others write to it meanwhile is what is looked for.
        let own = unsafe { std::slice::from_raw_parts(self.own as *const u8, self.len) };
        let pages = own.chunks(PAGE).zip(shadow.chunks(PAGE)).enumerate().filter(|(_, (a, b))| a != b);
        pages
            .map(|(i, (a, _))| {
                let mut mark = DefaultHasher::new();
                mark.write(a);
                (i * PAGE, mark.finish())
            })
            .collect()
    }

    /// Looks at all of it, for [`Self::forgotten`] some frames later. (There are such pages at any time: what the engine is writing for the
    /// next frame.)
    pub(crate) fn look(&self) {
        if let Some(w) = &self.watch {
            let now = self.open(w);
            *w.open.lock().unwrap_or_else(|e| e.into_inner()) = now;
        }
    }

    /// Stretches (address, length) of pages that hold what they held when last looked at, and the engine still did not say so.
    pub(crate) fn forgotten(&self) -> Vec<(usize, usize)> {
        let Some(w) = &self.watch else { return Vec::new() };
        let before: HashMap<_, _> = std::mem::take(&mut *w.open.lock().unwrap_or_else(|e| e.into_inner())).into_iter().collect();
        let mut all: Vec<(usize, usize)> = Vec::new();
        for (at, _) in self.open(w).into_iter().filter(|(at, mark)| before.get(at) == Some(mark)) {
            match all.last_mut() {
                Some((from, len)) if *from + *len == self.own + at => *len += PAGE,
                _ => all.push((self.own + at, PAGE)),
            }
        }
        all
    }

    /// Whether what the engine never said is looked for.
    pub(crate) fn watched(&self) -> bool {
        self.watch.is_some()
    }

    /// The bytes of a stretch of memory that are others now than the engine last said; what lies less than two lines apart is one.
    pub(crate) fn unsaid_of(&self, at: usize, bytes: usize) -> Vec<Unsaid> {
        let (from, to) = (at.max(self.own), at.saturating_add(bytes).min(self.own + self.len));
        let Some(w) = self.watch.as_ref().filter(|_| from < to) else { return Vec::new() };
        let shadow = w.shadow();
        // SAFETY: as in [`Self::open`].
        let own = unsafe { std::slice::from_raw_parts(from as *const u8, to - from) };
        let mut all: Vec<Unsaid> = Vec::new();
        for (i, _) in own.iter().zip(&shadow[from - self.own..to - self.own]).enumerate().filter(|(_, (a, b))| a != b) {
            match all.last_mut() {
                Some((first, len, n)) if from + i < *first + *len + 2 * LINE => (*len, *n) = (from + i + 1 - *first, *n + 1),
                _ => all.push((from + i, 1, 1)),
            }
        }
        all
    }

    /// The place in the engine's code said it is done with some bytes, if that is looked for.
    pub(crate) fn said_by(&self, by: impl FnOnce() -> usize, bytes: usize) {
        if let Some(w) = &self.watch {
            let by = by();
            let mut who = w.who.lock().unwrap_or_else(|e| e.into_inner());
            let (n, sum) = who.entry(by).or_default();
            (*n, *sum) = (*n + 1, *sum + bytes as u64);
        }
    }

    /// Who said so since the last time, the most bytes first: place in the code, how often, and of how many bytes.
    pub(crate) fn who(&self) -> Vec<(usize, u64, u64)> {
        let Some(w) = &self.watch else { return Vec::new() };
        let who = std::mem::take(&mut *w.who.lock().unwrap_or_else(|e| e.into_inner()));
        let mut all: Vec<_> = who.into_iter().map(|(by, (n, bytes))| (by, n, bytes)).collect();
        all.sort_by_key(|(_, _, bytes)| std::cmp::Reverse(*bytes));
        all
    }

    /// Its bytes.
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// For the log.
    pub(crate) fn line(&self) -> String {
        let (mut stretches, mut bytes, mut small, mut adjacent) = (0, 0, 0, 0);
        for shard in &self.sent {
            let sent = shard.bytes_and_count.swap(0, Relaxed);
            stretches += sent / ONE;
            bytes += sent % ONE;
            if self.metrics {
                let counts = shard.neighbours.swap(0, Relaxed);
                small += counts >> 32;
                adjacent += counts & 0xffff_ffff;
            }
        }
        let [large, ns, again] = [&self.counters.large, &self.counters.ns, &self.counters.again].map(|c| c.swap(0, Relaxed));
        let mut line = format!(
            "{} stretches the engine was done with since the last line ({} MiB) copied there, the large ones ({} MiB) in {:.1} ms, {again} blocks of them \
             again because somebody was at work there",
            stretches,
            bytes >> 20,
            large >> 20,
            ns as f64 / 1e6
        );
        if self.metrics {
            if let Some(l) = &self.lasting && let Ok(mut m) = l.mirror.try_lock() {
                let t = std::mem::take(&mut m.totals);
                line.push_str(&format!(
                    "; lasting calls={} logical_kib={} sent_kib={} compared_kib={} dirty_kib={} guarded_kib={} fallback={} us={} cooldown={}",
                    t.calls, t.logical >> 10, t.sent >> 10, t.compared >> 10, t.dirty >> 10, t.guarded >> 10, t.fallback, t.ns / 1000, m.cooldown
                ));
            }
            line.push_str(&format!("; gpu_upload_feed early_count={} small={small} adjacent={adjacent}", self.early_count && self.watch.is_none()));
        }
        line
    }
}

/// Copies into memory of the card's that the processor writes: whole lines past the caches, as that memory takes them best.
///
/// # Safety
/// Both are `bytes` long, do not overlap, and lie alike within a [`LINE`].
unsafe fn send(from: *const u8, to: *mut u8, bytes: usize, small_copy: bool) {
    if small_copy && bytes < 256 {
        // SAFETY: same disjoint spans. The mapping can still be write-combined.
        unsafe {
            std::ptr::copy_nonoverlapping(from, to, bytes);
            std::arch::x86_64::_mm_sfence();
        }
        return;
    }
    let head = (from as usize).wrapping_neg() % LINE;
    let head = head.min(bytes);
    let lines = (bytes - head) / LINE * LINE;
    // SAFETY: the caller's; the parts lie one behind the other. (The game itself needs a processor with AVX2.)
    unsafe {
        std::ptr::copy_nonoverlapping(from, to, head);
        lines_of(from.add(head), to.add(head), lines);
        std::ptr::copy_nonoverlapping(from.add(head + lines), to.add(head + lines), bytes - head - lines);
        std::arch::x86_64::_mm_sfence();
    }
}

/// # Safety
/// As [`send`], with both on a line and whole lines of bytes.
#[target_feature(enable = "avx")]
unsafe fn lines_of(from: *const u8, to: *mut u8, bytes: usize) {
    use std::arch::x86_64::{_mm256_load_si256, _mm256_stream_si256};
    for at in (0..bytes).step_by(LINE) {
        // SAFETY: the caller's.
        unsafe {
            let (a, b) = (_mm256_load_si256(from.add(at).cast()), _mm256_load_si256(from.add(at + 32).cast()));
            _mm256_stream_si256(to.add(at).cast(), a);
            _mm256_stream_si256(to.add(at + 32).cast(), b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[repr(align(64))]
    struct Memory([u8; 1 << 14]);

    fn lasting_fixture(n: usize, run: impl FnOnce(&Cached, usize, &mut [u8], &mut [u8])) {
        let mut from = vec![0u8; n + LINE];
        let mut to = vec![0u8; n + LINE];
        let a = from.as_mut_ptr() as usize;
        let b = to.as_mut_ptr() as usize;
        let (src, dst) = (a.next_multiple_of(LINE), b.next_multiple_of(LINE));
        // SAFETY: disjoint, aligned, zeroed and valid throughout the closure.
        let mut cache = unsafe { Cached::new(src, dst, n) };
        cache.watch = None;
        cache.lasting = Some(Lasting::new(n.div_ceil(BLOCK)));
        cache.metrics = true;
        run(&cache, src, &mut from[src - a..src - a + n], &mut to[dst - b..dst - b + n]);
    }

    #[test]
    fn lasting_exact_edges_and_aliases_do_not_resurrect_stale_data() {
        lasting_fixture(14 * BLOCK, |c, at, src, dst| {
            let (lo, hi) = (17, src.len() - 3);
            let publish = || unsafe { c.written_back_lasting(at + lo, hi - lo) };
            src.fill(7);
            publish();
            assert_eq!(dst[lo - 1], 0);
            assert_eq!(dst[hi], 0);
            assert_eq!(&dst[lo..hi], &src[lo..hi]);
            c.line();
            publish();
            assert!(c.line().contains("sent_kib=0 "));
            src[2 * BLOCK + 19] = 9;
            publish();
            assert!(c.line().contains("sent_kib=4 "));
            // A small write publishes a new byte before the next job, then
            // the CPU returns to the previous value. The mirror now lies.
            let pos = 3 * BLOCK - 3;
            src[pos..pos + 6].fill(15);
            unsafe { assert!(c.written_back(at + pos, 6)) };
            src[pos..pos + 6].fill(7);
            publish();
            assert_eq!(&dst[lo..hi], &src[lo..hi]);
            assert!(c.line().contains("sent_kib=128 "));
            // Frame heap overlaps the persistent range. A CPU alias can
            // similarly return to its old contents between the two jobs.
            src[lo] = 10;
            unsafe { c.written_back_whole(at + lo, 1) };
            src[lo] = 7;
            publish();
            assert_eq!(dst[lo], 7);
            // Writable descriptor covering two blocks survives across frames.
            c.external_writer(at + pos, 6);
            for value in [41, 5] {
                dst[pos..pos + 6].fill(value);
                publish();
                assert_eq!(&dst[lo..hi], &src[lo..hi]);
                assert!(c.line().contains("guarded_kib=128 "));
            }
            // Same size, new address. Even the newly exposed three bytes
            // must be published before the next count.
            unsafe { c.written_back_lasting(at + lo + 3, hi - lo) };
            assert_eq!(&dst[lo + 3..], &src[lo + 3..]);
        });
    }

    #[test]
    fn lasting_dense_fallback_reseeds_after_cooldown() {
        lasting_fixture(4 * BLOCK, |c, at, src, dst| {
            let publish = || unsafe { c.written_back_lasting(at, 4 * BLOCK) };
            publish();
            src.fill(3);
            publish();
            assert!(c.line().contains("cooldown=30"));
            for next in 0..30 {
                src.fill(next);
                publish();
                assert_eq!(&*src, &*dst);
            }
            assert!(c.line().contains("fallback=30 "));
            src.fill(3);
            publish();
            assert_eq!(&*src, &*dst);
            c.line();
            publish();
            assert!(c.line().contains("sent_kib=0 "));
        });
    }

    #[test]
    fn lasting_new_uav_retries_the_active_block_once_and_keeps_a_sticky_suffix() {
        lasting_fixture(8 * BLOCK, |c, at, _, _| {
            let mut observed = Vec::new();
            c.whole_blocks(BLOCK, BLOCK, |_, _, generation| {
                observed.push(generation);
                c.external_writer(at + BLOCK + 5, usize::MAX);
            });
            assert_eq!(observed, [0, 1]);
            c.external_writer(at + 4 * BLOCK, BLOCK);
            assert_eq!(c.lasting.as_ref().unwrap().guarded_tail.load(Acquire), 1);
            assert_eq!(c.pieces.iter().map(|p| p.load(Relaxed)).collect::<Vec<_>>(), [0, 1, 1, 1, 1, 1, 1, 1]);
        });
    }

    #[test]
    fn lasting_busy_mirror_does_not_stop_a_disjoint_heap_or_small_publisher() {
        lasting_fixture(8 * BLOCK, |c, at, src, dst| {
            src.fill(31);
            unsafe { c.written_back_lasting(at, 4 * BLOCK) };
            src[7] = 67;
            let l = c.lasting.as_ref().unwrap();
            let (send, receive) = std::sync::mpsc::channel();
            std::thread::scope(|s| {
                // Stand in for a regular LASTING job holding its private mirror.
                let mirror = l.mirror.lock().unwrap();
                s.spawn(move || {
                    // SAFETY: disjoint ranges and no changes until join.
                    unsafe {
                        c.written_back_whole(at + 4 * BLOCK, 4 * BLOCK);
                        c.written_back(at + 7, 1);
                    }
                    let _ = send.send(());
                });
                let ready = receive.recv_timeout(std::time::Duration::from_secs(2));
                drop(mirror);
                assert!(ready.is_ok());
            });
            assert_eq!(&*src, &*dst);
        });
    }

    #[test]
    fn lasting_shares_the_whole_copy_retry_when_a_piece_arrives_mid_block() {
        lasting_fixture(4 * BLOCK, |c, at, src, dst| {
            let publish = || unsafe { c.written_back_lasting(at, 4 * BLOCK) };
            publish();
            let mut observed = Vec::new();
            c.whole_blocks(0, BLOCK, |from, len, generation| {
                observed.push(generation);
                let old = src[from..from + len].to_vec();
                if observed.len() == 1 {
                    src[4] = 1;
                    unsafe { c.written_back(at + 4, 1) };
                }
                dst[from..from + len].copy_from_slice(&old);
            });
            assert_eq!(observed, [0, 1]);
            assert_eq!(dst[4], 1);
            src[4] = 0;
            publish();
            assert_eq!(dst[4], 0);
        });
    }

    #[test]
    fn early_stats_keep_separate_publications_and_all_touched_generations() {
        const LEN: usize = 3 * BLOCK;
        let mut own = vec![0u8; LEN + LINE];
        let mut card = vec![0u8; LEN + LINE];
        let a = own.as_mut_ptr() as usize;
        let b = card.as_mut_ptr() as usize;
        let (src, dst) = (a.next_multiple_of(LINE), b.next_multiple_of(LINE));
        for early in [false, true] {
            own.fill(0);
            card.fill(0);
            // SAFETY: disjoint, aligned and alive through this test.
            let mut c = unsafe { Cached::new(src, dst, LEN) };
            c.early_count = early;
            c.metrics = true;
            c.watch = None;
            let start = BLOCK - 32;
            own[src - a + start..src - a + start + 252].fill(0xa6);
            // SAFETY: only this thread owns the source and card ranges.
            unsafe {
                assert!(c.written_back(src + start, 92));
                assert_eq!(&card[dst - b + start..dst - b + start + 92], &[0xa6; 92]);
                assert_eq!(card[dst - b + start + 92], 0);
                assert!(c.written_back(src + start + 92, 160));
                assert!(!c.written_back(src + LEN, 1));
                assert!(c.written_back(src + start + 252, 1));
                assert!(c.written_back(src + 2 * BLOCK, BLOCK));
            }
            assert_eq!(c.pieces.iter().map(|p| p.load(Relaxed)).collect::<Vec<_>>(), [1, 3, 1]);
            assert_eq!(&card[dst - b..dst - b + LEN], &own[src - a..src - a + LEN]);
            let line = c.line();
            assert!(line.starts_with("4 stretches"));
            assert!(line.ends_with(&format!("early_count={early} small=3 adjacent=1")));
            assert!(c.line().ends_with("small=0 adjacent=0"));
        }
    }

    #[test]
    fn grouped_rechecks_only_racing_blocks_and_keeps_both_edges() {
        const LEN: usize = 10 * BLOCK;
        let mut own = vec![1u8; LEN + LINE];
        let mut card = vec![0u8; LEN + LINE];
        let a = own.as_mut_ptr() as usize;
        let b = card.as_mut_ptr() as usize;
        let from = a.next_multiple_of(LINE);
        let to = b.next_multiple_of(LINE);
        // SAFETY: disjoint, aligned and alive through this test.
        let c = unsafe { Cached::new(from, to, LEN) };
        let mut calls = Vec::new();
        let start = 7;
        let end = 9 * BLOCK + 31;
        let mut once = |off: usize, n: usize| {
            calls.push((off, n));
            let snapshot = own[from - a + off..from - a + off + n].to_vec();
            let mut change = |at, value| {
                own[from - a + at] = value;
                // SAFETY: simulate a newer publication before the stale stores land.
                assert!(unsafe { c.written_back(from + at, 1) });
            };
            match calls.len() {
                1 => { change(start, 11); change(6 * BLOCK, 12); }
                2 => change(start, 13),
                5 => change(end - 1, 14),
                _ => {}
            }
            card[to - b + off..to - b + off + n].copy_from_slice(&snapshot);
        };
        c.grouped(from + start, end - start, |off, n| once(off, n));
        assert_eq!(calls, [(7, 8 * BLOCK - 7), (7, BLOCK - 7), (7, BLOCK - 7), (6 * BLOCK, BLOCK), (8 * BLOCK, BLOCK + 31), (9 * BLOCK, 31)]);
        assert_eq!(card[to - b + start..to - b + end], own[from - a + start..from - a + end]);
        assert_eq!((card[to - b + start - 1], card[to - b + end]), (0, 0));
    }

    #[test]
    #[ignore = "isolated run on a GPU_UPLOAD device"]
    fn bench_grouped_gpu_upload() {
        use super::super::testgpu::{Gpu, committed};
        use windows::Win32::Graphics::Direct3D12::*;
        let gpu = Gpu::get().expect("D3D12 GPU");
        const LEN: usize = 18 << 20;
        let mut host = vec![0x5bu8; LEN + LINE];
        let src = (host.as_mut_ptr() as usize).next_multiple_of(LINE);
        let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_GPU_UPLOAD, LEN as u64, D3D12_RESOURCE_FLAG_NONE);
        let mut dst = std::ptr::null_mut();
        // SAFETY: committed resource stays mapped through all timed runs.
        unsafe { buffer.Map(0, None, Some(&mut dst)).unwrap() };
        assert!(!dst.is_null());
        let mut c = unsafe { Cached::new(src, dst as usize, LEN) };
        let mut samples = [Vec::new(), Vec::new()];
        for pair in 0..110 {
            for mode in [pair & 1, 1 - (pair & 1)] {
                c.batch_whole = mode == 1;
                let begin = Instant::now();
                // SAFETY: mapped for LEN bytes, no concurrent writers.
                unsafe { c.written_back_whole(src, LEN) };
                if pair >= 10 {
                    samples[mode].push(begin.elapsed().as_nanos() / 1000);
                }
            }
        }
        for (i, v) in samples.iter_mut().enumerate() {
            v.sort_unstable();
            println!("18 MiB GPU_UPLOAD grouped={i} median_us={} p95_us={}", v[49], v[94]);
        }
        unsafe { buffer.Unmap(0, None) };
    }

    #[test]
    fn shards_count_each_stretch_once_and_small_copies_are_exact() {
        let mut from = Memory([0; 1 << 14]);
        let mut to = Memory([0; 1 << 14]);
        let (a, b) = (from.0.as_mut_ptr(), to.0.as_mut_ptr());
        // SAFETY: disjoint aligned arrays that outlive the test.
        let cached = unsafe { Cached::new(a as usize, b as usize, from.0.len()) };
        std::thread::scope(|scope| {
            for _ in 0..32 {
                scope.spawn(|| cached.said(1 << 15, None));
            }
        });
        assert!(cached.line().starts_with("32 stretches the engine was done with since the last line (1 MiB)"));
        assert!(cached.line().starts_with("0 stretches"));
        drop(cached);
        from.0.fill(7);
        for fast in [false, true] {
            for n in [1, 63, 64, 65, 255, 256, 257] {
                to.0.fill(0);
                // SAFETY: both ranges start three bytes into the arrays and fit.
                unsafe { send(from.0.as_ptr().add(3), to.0.as_mut_ptr().add(3), n, fast) };
                assert_eq!((to.0[2], to.0[3 + n]), (0, 0));
                assert_eq!(&to.0[3..3 + n], &from.0[3..3 + n]);
            }
        }
    }

    #[test]
    fn exactly_what_the_engine_names_is_copied() {
        let (mut own, mut card) = (Box::new(Memory([0; 1 << 14])), Box::new(Memory([0; 1 << 14])));
        own.0.iter_mut().enumerate().for_each(|(i, b)| *b = (i * 7 % 251 + 1) as u8);
        let at = own.0.as_ptr() as usize;
        // The memory in here begins a line into the test's and ends a line before its end.
        let (from, len) = (at + LINE, own.0.len() - 2 * LINE);
        // SAFETY: the test's memory, which outlives it.
        let mut c = unsafe { Cached::new(from, card.0.as_mut_ptr() as usize + LINE, len) };
        c.watch = Some(Watch::new(len));
        let mut must = vec![0u8; own.0.len()];
        // Within a line, over the edge of one, whole ones, many with a piece at both ends, and nothing.
        for (off, n) in [(70, 5), (190, 10), (256, 128), (1001, 3333), (5000, 0)] {
            // SAFETY: as above.
            assert_eq!(unsafe { c.written_back(at + off, n) }, n != 0);
            must[off..off + n].copy_from_slice(&own.0[off..off + n]);
            assert!(card.0[..] == must[..], "{off}+{n}");
        }
        // What begins before the memory or ends behind it: the part inside. What lies outside: nothing.
        let end = own.0.len();
        for (off, n, inside) in [(0, 80, LINE..80), (end - 100, 100, end - 100..end - LINE), (0, LINE, 0..0), (end - LINE, 64, 0..0)] {
            // SAFETY: as above.
            assert_eq!(unsafe { c.written_back(at + off, n) }, !inside.is_empty());
            must[inside.clone()].copy_from_slice(&own.0[inside]);
            assert!(card.0[..] == must[..], "{off}+{n}");
        }
        let line = c.line();
        assert!(line.starts_with("6 stretches the engine was done with since the last line (0 MiB)"), "{line}");
        assert!(c.line().starts_with("0 stretches"));
        // Everything said: nothing is missing. A byte written and not said: its page is.
        // SAFETY: as above.
        unsafe { c.written_back(from, len) };
        c.look();
        assert_eq!((c.forgotten(), c.unsaid_of(from, len)), (vec![], vec![]));
        for i in [5000, 5007, 5200] {
            own.0[LINE + i] ^= 1;
        }
        assert_eq!(c.unsaid_of(from, len), vec![(from + 5000, 8, 2), (from + 5200, 1, 1)]);
        assert_eq!((c.unsaid_of(from + 4990, 10), c.unsaid_of(from + 5001, 100)), (vec![], vec![(from + 5007, 1, 1)]));
        // Two pages with something new, one of which goes on changing: the other was forgotten.
        own.0[LINE + 9000] ^= 1;
        c.look();
        own.0[LINE + 9001] ^= 1;
        assert_eq!((c.forgotten(), c.forgotten()), (vec![(from + 4096, 4096)], vec![]));
        // Who said what, once.
        [(7, 100), (9, 5000), (7, 200)].into_iter().for_each(|(by, n)| c.said_by(|| by, n));
        assert_eq!((c.who(), c.who()), (vec![(9, 1, 5000), (7, 2, 300)], vec![]));
    }

    /// Somebody changes a word and is done with it between the moment a block is read and the one it is written to the card.
    #[test]
    fn the_newest_bytes_stay_whoever_copies_last() {
        const LEN: usize = 3 * BLOCK + 4096;
        let room = || vec![0u64; LEN / 8 + 8];
        let (own, card) = (room(), room());
        let line = |v: &[u64]| (v.as_ptr() as usize).next_multiple_of(LINE);
        let (from, to) = (line(&own), line(&card));
        // SAFETY: the test's memory, which outlives it.
        let c = unsafe { Cached::new(from, to, LEN) };
        let words = |at: usize| (0..LEN / 4).map(move |i| unsafe { ((at + 4 * i) as *const u32).read_volatile() });
        let word = |off: usize, value: u32| unsafe { ((from + off) as *mut u32).write_volatile(value) };
        let blocks = Mutex::new(Vec::new());
        // SAFETY: as above, for all of these; nobody but this thread is there.
        c.whole(from, LEN, |off, n| unsafe {
            let read = std::slice::from_raw_parts((from + off) as *const u8, n).to_vec();
            let mut blocks = blocks.lock().unwrap();
            blocks.push(off / BLOCK);
            match blocks[..] {
                // In the block at work: twice, so that it is copied three times. In one that comes later, and in one that is over.
                [0] | [0, 0] => (word(8, 5 + blocks.len() as u32), c.written_back(from + 8, 4)),
                [0, 0, 0] => (word(BLOCK + 8, 8), c.written_back(from + BLOCK + 8, 4)),
                [0, 0, 0, 1] => (word(12, 9), c.written_back(from + 12, 4)),
                _ => ((), true),
            };
            std::ptr::copy_nonoverlapping(read.as_ptr(), (to + off) as *mut u8, n);
        });
        assert_eq!(*blocks.lock().unwrap(), [0, 0, 0, 1, 2, 3]);
        assert_eq!(words(to).take(4).collect::<Vec<_>>(), [0, 0, 7, 9]);
        assert!(words(from).eq(words(to)), "old bytes over new ones");
        let line = c.line();
        assert!(line.starts_with("5 stretches") && line.contains(", 2 blocks of them again"), "{line}");
        // A stretch within: just that.
        // SAFETY: as above.
        unsafe {
            (0..LEN / 4).for_each(|i| ((from + 4 * i) as *mut u32).write(77));
            c.written_back_whole(from + BLOCK - 100, BLOCK + 200);
        }
        let there: Vec<_> = words(to).enumerate().filter(|(_, w)| *w == 77).map(|(i, _)| i).collect();
        assert_eq!((there[0], there.len(), there[there.len() - 1]), ((BLOCK - 100) / 4, (BLOCK + 200) / 4, (2 * BLOCK + 100) / 4 - 1));
    }
}
