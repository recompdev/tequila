//! The title's write-combined heap, committed as it is used.
//!
//! The title commits the whole heap at start (`xmem_init_memtype_heaps`,
//! the console's size for it) and its allocator hands out ranges of it;
//! an allocation that finds no room stops the title at a break. The
//! allocator keeps its books beside the heap, not in it, and takes and
//! frees through two entries of its class (`xmem_extheap_alloc_vfn`,
//! `xmem_extheap_free_vfn`).
//! Nothing of the title's needs a byte of the heap
//! outside a live allocation, and none relies on an allocation's memory
//! being cleared.
//!
//! So the heap is only reserved here ([`on_demand`], asked by
//! `XMemVirtualAlloc`), at a size no quality option reaches, and the two
//! entries are detoured: an allocation's pages are committed when the
//! allocator hands it out ([`allocated`]), and when it is freed the pages
//! no neighbour shares are kept up to a 64 MiB LRU budget (`LARP_WC_KEEP`,
//! `0` to decommit immediately). By default the live list protects pages
//! while the commit runs outside its lock (`LARP_WCDEMAND_FAST=0` keeps
//! the lock). Adapted from larp-more-better v0.6.1 (1ba3715, GPL-3.0-or-later).
//!
//! On the console a freed range stays readable. A read or write of the
//! heap outside a live allocation (the title's after a free, or one of
//! ours of a buffer just released) can fault here. The handler commits the
//! page and has the instruction run again, and the count is in the memory
//! line ([`figures`]).

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::{Acquire, Relaxed, Release}};

use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_DECOMMIT, VirtualAlloc, VirtualFree};

/// The host's page.
const PAGE: usize = 4096;

/// The title's allocator object for the heap, 0 until [`arm`].
static ALLOCATOR: AtomicUsize = AtomicUsize::new(0);
/// The heap's reservation and the protection its pages are committed with,
/// zeros until [`reserved`].
static RANGE: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
static PROTECT: AtomicUsize = AtomicUsize::new(0);
static FAST: OnceLock<bool> = OnceLock::new();

struct LiveRange {
    len: usize,
    generation: u64,
    credited: u64,
}

struct Live {
    ranges: BTreeMap<usize, LiveRange>,
    next: u64,
    kept: Kept,
}

impl Live {
    fn add(&mut self, at: usize, len: usize, counters: &[AtomicU64; 8]) -> u64 {
        let generation = self.next;
        self.next = self.next.wrapping_add(1);
        if let Some(old) = self.ranges.insert(at, LiveRange { len, generation, credited: 0 }) {
            counters[0].fetch_sub(old.credited, Relaxed);
        }
        generation
    }

    fn credit(&mut self, at: usize, generation: u64, bytes: u64, counters: &[AtomicU64; 8]) -> bool {
        let Some(range) = self.ranges.get_mut(&at).filter(|r| r.generation == generation) else {
            return false;
        };
        range.credited = bytes;
        let now = counters[0].fetch_add(bytes, Relaxed) + bytes;
        counters[1].fetch_max(now, Relaxed);
        true
    }
}

/// A live allocation protects its pages from eviction even while an eager
/// commit is underway. The fast path also owns the LRU under this same guard.
static LIVE: Mutex<Live> = Mutex::new(Live { ranges: BTreeMap::new(), next: 0, kept: Kept::new() });
/// Bytes committed now and at most, pages committed by the handler, and
/// commits the host refused; then, since [`figures`] last took them, the
/// commits of [`allocated`], nanoseconds in them, the decommits of
/// [`freeing`] and nanoseconds in them. Cache hits issue no host calls.
static COUNTS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
const COMMITS: usize = 4;
const COMMIT_NS: usize = 5;
const DECOMMITS: usize = 6;
const DECOMMIT_NS: usize = 7;
/// Frames presented when [`figures`] last took the per-frame counts.
static FIGURES_FRAME: AtomicU64 = AtomicU64::new(0);

/// The detours on the allocator's entries are in place for the allocator
/// object at `allocator`: from now on the heap's reservation is not
/// committed. Call before the title runs.
pub fn arm(allocator: usize) {
    ALLOCATOR.store(allocator, Relaxed);
}

/// Whether a reservation with these arguments of `XMemVirtualAlloc` is the
/// heap's and is to be made without its commit.
pub fn on_demand(kind: u32, flags: u64, protect: u32) -> bool {
    ALLOCATOR.load(Relaxed) != 0 && crate::regions::is_wc_heap(kind, flags, protect)
}

/// The heap was reserved at `[base, base + len)`, its pages to be
/// committed with the host protection `protect`.
pub fn reserved(base: usize, len: usize, protect: u32) {
    FAST.get_or_init(|| {
        let on = crate::optimization("LARP_WCDEMAND_FAST");
        tracing::info!(on, "perf: off-lock WC eager commit (LARP_WCDEMAND_FAST)");
        on
    });
    if keep_budget_bytes() != 0 {
        live().kept.reserve(base, base + len);
    }
    PROTECT.store(protect as usize, Relaxed);
    RANGE[1].store(base + len, Relaxed);
    RANGE[0].store(base, Release);
    install();
}

fn in_range(at: usize) -> bool {
    let base = RANGE[0].load(Acquire);
    base != 0 && base <= at && at < RANGE[1].load(Relaxed)
}

fn live() -> std::sync::MutexGuard<'static, Live> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The allocator object `allocator` handed out `[at, at + len)`: its pages
/// are committed before the caller has the address.
pub fn allocated(allocator: usize, at: usize, len: usize) {
    if at == 0 || allocator != ALLOCATOR.load(Relaxed) || !in_range(at) {
        return;
    }
    allocate(&LIVE, at, len.max(1), FAST.get().copied().unwrap_or(false), &COUNTS, |from, bytes| {
        let started = std::time::Instant::now();
        // SAFETY: pages of the heap's reservation. Committing an already
        // committed page leaves it as it is.
        let done = unsafe { VirtualAlloc(from as *const _, bytes, MEM_COMMIT, PROTECT.load(Relaxed) as u32) };
        let error = done.is_null().then(std::io::Error::last_os_error);
        COUNTS[COMMIT_NS].fetch_add(started.elapsed().as_nanos() as u64, Relaxed);
        COUNTS[COMMITS].fetch_add(1, Relaxed);
        if let Some(error) = error {
            COUNTS[3].fetch_add(1, Relaxed);
            tracing::error!(at = format_args!("{at:#x}"), len, %error, "write-combined heap: an allocation's pages could not be committed");
            return false;
        }
        true
    });
}

fn allocate(
    live: &Mutex<Live>,
    at: usize,
    len: usize,
    fast: bool,
    counters: &[AtomicU64; 8],
    commit: impl FnOnce(usize, usize) -> bool,
) {
    let (from, to) = (at & !(PAGE - 1), (at + len).next_multiple_of(PAGE));
    let bytes = to - from;
    let lock = || live.lock().unwrap_or_else(|e| e.into_inner());
    let mut state = lock();
    let generation = state.add(at, len, counters);
    let keep = !state.kept.bits.is_empty();
    if keep {
        state.kept.take(from, to);
        if state.kept.all(from, to) {
            state.credit(at, generation, bytes as u64, counters);
            return;
        }
    }
    // Publish before unlocking so a neighbouring free or LRU eviction
    // cannot decommit these pages while the kernel is committing them.
    let held = if fast {
        drop(state);
        None
    } else {
        Some(state)
    };
    if !commit(from, bytes) {
        return;
    }
    let mut state = held.unwrap_or_else(lock);
    if state.credit(at, generation, bytes as u64, counters) && keep {
        state.kept.mark(from, to, true);
    }
}

/// The allocator object `allocator` is about to free the allocation at
/// `at`: the pages no live neighbour shares are kept up to the LRU budget
/// (or given back when `LARP_WC_KEEP=0`).
pub fn freeing(allocator: usize, at: usize) {
    if at == 0 || allocator != ALLOCATOR.load(Relaxed) || !in_range(at) {
        return;
    }
    release(&mut live(), at, keep_budget_bytes(), &COUNTS, decommit);
}

fn release(
    state: &mut Live,
    at: usize,
    budget: usize,
    counters: &[AtomicU64; 8],
    mut decommit: impl FnMut(usize, usize),
) {
    let Live { ranges, kept, .. } = state;
    let Some(LiveRange { len, credited, .. }) = ranges.remove(&at) else {
        return;
    };
    let below = ranges.range(..at).next_back().map_or(0, |(&a, r)| a + r.len);
    let above = ranges.range(at..).next().map_or(usize::MAX, |(&a, _)| a);
    let from = (at & !(PAGE - 1)).max(below.next_multiple_of(PAGE));
    let to = (at + len).next_multiple_of(PAGE).min(above & !(PAGE - 1));
    // Failed eager commits and VEH first-touch commits record no live credit.
    counters[0].fetch_sub(credited, Relaxed);
    if from >= to {
        return;
    }
    if budget == 0 {
        decommit(from, to);
        return;
    }
    kept.keep(from, to);
    let under_live = kept.trim(budget, ranges, decommit);
    if under_live != 0 {
        tracing::warn!(under_live, "write-combined heap: a kept range under a live allocation; left committed");
    }
}

/// Called under the live lock for whole pages no live allocation reaches.
fn decommit(from: usize, to: usize) {
    let started = std::time::Instant::now();
    // SAFETY: the lock excludes a simultaneous allocation of these pages.
    unsafe { VirtualFree(from as *mut _, to - from, MEM_DECOMMIT) };
    COUNTS[DECOMMIT_NS].fetch_add(started.elapsed().as_nanos() as u64, Relaxed);
    COUNTS[DECOMMITS].fetch_add(1, Relaxed);
}

/// Bytes of the heap committed for live allocations now and at most (a
/// page two allocations share counted for each), successful commits by
/// the handler, and eager commits the host
/// refused; then per frame since the last call, commits, milliseconds in
/// them, decommits and milliseconds in them. `None` while the heap is the
/// title's own commit.
pub(crate) fn figures() -> Option<([u64; 4], [f64; 4])> {
    if RANGE[0].load(Relaxed) == 0 {
        return None;
    }
    let now = crate::queue::presented();
    let frames = now.saturating_sub(FIGURES_FRAME.swap(now, Relaxed)).max(1) as f64;
    let per_frame = [COMMITS, COMMIT_NS, DECOMMITS, DECOMMIT_NS].map(|i| {
        let n = COUNTS[i].swap(0, Relaxed) as f64 / frames;
        if i == COMMIT_NS || i == DECOMMIT_NS { n / 1e6 } else { n }
    });
    Some((std::array::from_fn(|i| COUNTS[i].load(Relaxed)), per_frame))
}

fn parse_keep_budget(raw: Option<&str>) -> usize {
    let mib = match raw.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "false" | "no") => 0,
        Some(value) => value.parse::<u64>().ok()
            .filter(|&mib| mib >= 2)
            .map_or(64, |mib| mib.min(256)),
        None => 64,
    };
    (mib as usize) << 20
}

/// `LARP_WC_KEEP` defaults to 64 MiB. Accept on/off or a MiB limit
/// from 2 to 256, preserving `1` as the default-on switch.
fn keep_budget_bytes() -> usize {
    static BUDGET: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *BUDGET.get_or_init(|| {
        let raw = std::env::var("LARP_WC_KEEP").ok();
        let budget = parse_keep_budget(raw.as_deref());
        tracing::info!(
            on = budget != 0,
            budget_mb = budget >> 20,
            "write-combined heap: freed pages kept committed up to LRU budget to avoid VirtualAlloc/VirtualFree churn (LARP_WC_KEEP)"
        );
        budget
    })
}

/// The kept ranges share the live allocations' lock.
struct Kept {
    /// The reservation's start, 0 until [`Kept::reserve`].
    base: usize,
    /// Pages of the reservation known committed, a bit each from its start.
    bits: Vec<u64>,
    /// Kept ranges by start: end and age.
    ranges: BTreeMap<usize, (usize, u64)>,
    /// The same by age: (age, start).
    ages: std::collections::BTreeSet<(u64, usize)>,
    bytes: usize,
    next: u64,
}

impl Kept {
    const fn new() -> Kept {
        Kept {
            base: 0,
            bits: Vec::new(),
            ranges: BTreeMap::new(),
            ages: std::collections::BTreeSet::new(),
            bytes: 0,
            next: 0,
        }
    }

    /// Room for a bit per page of `[base, end)`, once.
    fn reserve(&mut self, base: usize, end: usize) {
        if !self.bits.is_empty() || end <= base {
            return;
        }
        self.base = base;
        self.bits = vec![0; ((end - base) / PAGE).div_ceil(64)];
    }

    /// Bit numbers of the pages of `[from, to)`.
    fn pages(&self, from: usize, to: usize) -> std::ops::Range<usize> {
        let most = self.bits.len() * 64;
        let page = |at: usize| (at.saturating_sub(self.base) / PAGE).min(most);
        page(from)..page(to)
    }

    fn mark(&mut self, from: usize, to: usize, on: bool) {
        for i in self.pages(from, to) {
            if on {
                self.bits[i / 64] |= 1 << (i % 64);
            } else {
                self.bits[i / 64] &= !(1 << (i % 64));
            }
        }
    }

    /// Whether every page of `[from, to)` is known committed.
    fn all(&self, from: usize, to: usize) -> bool {
        let mut pages = self.pages(from, to);
        from >= self.base && pages.len() == (to - from) / PAGE && pages.all(|i| self.bits[i / 64] >> (i % 64) & 1 != 0)
    }

    fn insert(&mut self, start: usize, end: usize, age: u64) {
        self.ranges.insert(start, (end, age));
        self.ages.insert((age, start));
        self.bytes += end - start;
    }

    /// Takes `[from, to)` out of the kept ranges (what is kept either side
    /// stays, with its age).
    fn take(&mut self, from: usize, to: usize) {
        // Walk backwards so neither split remainder needs a temporary list.
        while let Some((&s, &(e, age))) = self.ranges.range(..to).next_back() {
            if e <= from {
                break;
            }
            self.ranges.remove(&s);
            self.ages.remove(&(age, s));
            self.bytes -= e - s;
            if s < from {
                self.insert(s, from, age);
            }
            if e > to {
                self.insert(to, e, age);
            }
        }
    }

    /// `[from, to)` kept, the youngest.
    fn keep(&mut self, from: usize, to: usize) {
        self.take(from, to);
        let age = self.next;
        self.next += 1;
        self.insert(from, to, age);
    }

    fn oldest(&mut self) -> Option<(usize, usize)> {
        let (_, start) = self.ages.pop_first()?;
        let (end, _) = self.ranges.remove(&start)?;
        self.bytes -= end - start;
        Some((start, end))
    }

    /// Evict oldest ranges under the live lock. Count any unexpected
    /// overlap with live pages and leave those pages committed.
    fn trim(
        &mut self,
        budget: usize,
        live: &BTreeMap<usize, LiveRange>,
        mut decommit: impl FnMut(usize, usize),
    ) -> usize {
        let mut under_live = 0;
        while self.bytes > budget {
            let Some((s, e)) = self.oldest() else { break };
            if live.range(..e).next_back().is_some_and(|(&a, r)| (a + r.len).next_multiple_of(PAGE) > s) {
                under_live += 1;
                continue;
            }
            self.mark(s, e, false);
            decommit(s, e);
        }
        under_live
    }
}

/// The fault path only commits an already reserved page. It does not update
/// the allocator's eager-commit credits or the LRU's known-committed bits.
fn commit_fault_page(page: usize, protect: u32) -> bool {
    // SAFETY: callers supply a page of an owned reservation. An overlapping
    // decommit can make this instruction fault again, as in the legacy path.
    !unsafe { VirtualAlloc(page as *const _, PAGE, MEM_COMMIT, protect) }.is_null()
}

/// Installs the handler for an access of the heap outside a live
/// allocation, once.
fn install() {
    use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, NTSTATUS};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
    };
    unsafe extern "system" fn outside(info: *mut EXCEPTION_POINTERS) -> i32 {
        // SAFETY: the system passes the exception being dispatched.
        let r = unsafe { &*(*info).ExceptionRecord };
        if r.ExceptionCode != EXCEPTION_ACCESS_VIOLATION as NTSTATUS || r.NumberParameters < 2 {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let (what, at) = (r.ExceptionInformation[0], r.ExceptionInformation[1]);
        if what > 1 || !in_range(at) {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let page = at & !(PAGE - 1);
        if !commit_fault_page(page, PROTECT.load(Relaxed) as u32) {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        if COUNTS[2].fetch_add(1, Relaxed) < 8 && !FAST.get().copied().unwrap_or(false) {
            tracing::warn!(
                at = format_args!("{at:#x}"),
                code = format_args!("{:#x}", r.ExceptionAddress as usize),
                write = what == 1,
                "write-combined heap: an access outside a live allocation, its page committed"
            );
        }
        EXCEPTION_CONTINUE_EXECUTION
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: a handler that reads the record it is given and commits
    // memory of ours.
    ONCE.call_once(|| unsafe {
        AddVectoredExceptionHandler(1, Some(outside));
    });
}

#[cfg(test)]
mod keep_tests {
    use super::*;

    #[test]
    fn keep_budget_accepts_mib_and_legacy_switches() {
        for (raw, mib) in [
            (None, 64),
            (Some(""), 64),
            (Some(" "), 64),
            (Some("1"), 64),
            (Some(" On "), 64),
            (Some("true"), 64),
            (Some("yes"), 64),
            (Some("0"), 0),
            (Some("OFF"), 0),
            (Some("false"), 0),
            (Some("no"), 0),
            (Some("2"), 2),
            (Some(" 16 "), 16),
            (Some("32"), 32),
            (Some("512"), 256),
            (Some("18446744073709551615"), 256),
            (Some("invalid"), 64),
            (Some("-16"), 64),
        ] {
            assert_eq!(parse_keep_budget(raw), mib << 20, "{raw:?}");
        }
    }

    fn reserved() -> Kept {
        let mut k = Kept::new();
        k.reserve(0x10000, 0x10000 + 64 * PAGE);
        k
    }

    #[test]
    fn commit_locking_and_reuse_are_independent() {
        for fast in [true, false] {
            for keep in [true, false] {
                let counters = [const { AtomicU64::new(0) }; 8];
                let kept = if keep { reserved() } else { Kept::new() };
                let state = Mutex::new(Live { ranges: BTreeMap::new(), next: 0, kept });
                let at = 0x12001;
                let mut calls = 0;
                let mut commit = |from, bytes| {
                    calls += 1;
                    assert_eq!((from, bytes), (0x12000, PAGE));
                    if fast {
                        assert!(state.try_lock().unwrap().ranges.contains_key(&at));
                    } else {
                        assert!(state.try_lock().is_err());
                    }
                    true
                };
                allocate(&state, at, 32, fast, &counters, &mut commit);
                let mut freed = Vec::new();
                release(&mut state.lock().unwrap(), at, if keep { PAGE } else { 0 }, &counters, |s, e| freed.push((s, e)));
                assert_eq!(freed.len(), usize::from(!keep));
                assert_eq!(counters[0].load(Relaxed), 0);
                allocate(&state, at, 32, fast, &counters, &mut commit);
                assert_eq!(calls, if keep { 1 } else { 2 });
                assert_eq!(state.lock().unwrap().kept.bytes, 0);
                assert_eq!(counters[0].load(Relaxed), PAGE as u64);
            }
        }
    }

    #[test]
    fn free_and_trim_protect_neighbours_during_off_lock_commit() {
        let counters = [const { AtomicU64::new(0) }; 8];
        let state = Mutex::new(Live { ranges: BTreeMap::new(), next: 0, kept: reserved() });
        let base = 0x10000;
        allocate(&state, base, 3 * PAGE + 1, true, &counters, |_, _| true);
        // The new allocation shares the fourth page and needs a fifth.
        allocate(&state, base + 3 * PAGE + 1, PAGE, true, &counters, |_, _| {
            let mut live = state.try_lock().unwrap();
            let mut freed = Vec::new();
            release(&mut live, base, PAGE, &counters, |s, e| freed.push((s, e)));
            assert_eq!(freed, [(base, base + 3 * PAGE)]);
            assert!(live.kept.all(base + 3 * PAGE, base + 4 * PAGE));
            true
        });
        assert_eq!(counters[0].load(Relaxed), (2 * PAGE) as u64);
        assert!(state.lock().unwrap().kept.all(base + 3 * PAGE, base + 5 * PAGE));
    }

    #[test]
    fn failed_commits_cannot_create_cache_hits_or_underflow_live_bytes() {
        let counters = [const { AtomicU64::new(0) }; 8];
        let state = Mutex::new(Live { ranges: BTreeMap::new(), next: 0, kept: reserved() });
        allocate(&state, 0x10000, PAGE, true, &counters, |_, _| false);
        release(&mut state.lock().unwrap(), 0x10000, PAGE, &counters, |_, _| unreachable!());
        assert_eq!(counters[0].load(Relaxed), 0);
        assert!(!state.lock().unwrap().kept.all(0x10000, 0x11000));
        allocate(&state, 0x10000, PAGE, true, &counters, |_, _| true);
        assert_eq!(counters[0].load(Relaxed), PAGE as u64);
    }

    #[test]
    fn kept_ranges_split_and_age() {
        let mut k = Kept::new();
        k.keep(0x1000, 0x5000);
        k.keep(0x8000, 0x9000);
        assert_eq!(k.bytes, 0x5000);
        k.take(0x2000, 0x3000);
        assert_eq!(k.bytes, 0x4000);
        assert_eq!(k.oldest(), Some((0x1000, 0x2000)));
        assert_eq!(k.oldest(), Some((0x3000, 0x5000)));
        assert_eq!(k.oldest(), Some((0x8000, 0x9000)));
        assert_eq!((k.oldest(), k.bytes), (None, 0));
        k.keep(0x1000, 0x3000);
        k.keep(0x2000, 0x4000);
        assert_eq!(k.bytes, 0x3000);
        assert_eq!(k.oldest(), Some((0x1000, 0x2000)));
    }

    #[test]
    fn committed_pages_serve_an_allocation_again() {
        let mut k = reserved();
        let (a, b) = (0x10000 + 4 * PAGE, 0x10000 + 8 * PAGE);
        assert!(!k.all(a, b));
        k.mark(a, b, true);
        k.keep(a, b);
        k.take(a, b);
        assert_eq!(k.bytes, 0);
        assert!(k.all(a, b));
        assert!(!k.all(a, b + PAGE));
        assert!(!k.all(0x1000, 0x3000));
    }

    #[test]
    fn past_the_budget_the_oldest_are_let_go() {
        let mut k = reserved();
        let page = |n: usize| 0x10000 + n * PAGE;
        for n in [0, 2, 4] {
            k.mark(page(n), page(n + 2), true);
            k.keep(page(n), page(n + 2));
        }
        let none = BTreeMap::new();
        assert_eq!(k.trim(6 * PAGE, &none, |_, _| unreachable!()), 0);
        let mut freed = Vec::new();
        assert_eq!(k.trim(4 * PAGE, &none, |s, e| freed.push((s, e))), 0);
        assert_eq!(freed, [(page(0), page(2))]);
        assert_eq!(k.bytes, 4 * PAGE);
        assert!(!k.all(page(0), page(2)));
        assert!(k.all(page(2), page(6)));
        let live = BTreeMap::from([(page(3), LiveRange { len: 16, generation: 0, credited: 0 })]);
        freed.clear();
        assert_eq!(k.trim(0, &live, |s, e| freed.push((s, e))), 1);
        assert_eq!(freed, [(page(4), page(6))]);
        assert_eq!(k.bytes, 0);
        assert!(k.all(page(2), page(4)));
    }

    #[test]
    fn stale_commit_cannot_credit_an_address_reused_after_a_failed_commit() {
        let counters = [const { AtomicU64::new(0) }; 8];
        let state = Mutex::new(Live { ranges: BTreeMap::new(), next: 0, kept: reserved() });
        let at = 0x12000;
        let old = state.lock().unwrap().add(at, 64, &counters);
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                barrier.wait();
                let mut state = state.lock().unwrap();
                assert!(!state.credit(at, old, PAGE as u64, &counters));
            });
            let mut state = state.lock().unwrap();
            let reused = state.add(at, 64, &counters);
            assert!(state.credit(at, reused, PAGE as u64, &counters));
            drop(state);
            barrier.wait();
        });
        assert_eq!(counters[0].load(Relaxed), PAGE as u64);
        assert_eq!(counters[1].load(Relaxed), PAGE as u64);
    }

    #[test]
    fn concurrent_first_touches_commit_reserved_pages_without_live_metadata() {
        use windows_sys::Win32::System::Memory::{MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE};
        const PAGES: usize = 64;
        // SAFETY: the test owns this reservation until all threads join.
        let base = unsafe { VirtualAlloc(std::ptr::null(), PAGES * PAGE, MEM_RESERVE, PAGE_READWRITE) } as usize;
        assert_ne!(base, 0);
        struct Reservation(usize);
        impl Drop for Reservation {
            fn drop(&mut self) {
                // SAFETY: the reservation belongs to this test.
                unsafe { VirtualFree(self.0 as *mut _, 0, MEM_RELEASE) };
            }
        }
        let _reservation = Reservation(base);
        std::thread::scope(|scope| {
            for worker in 0..8 {
                scope.spawn(move || {
                    for page in (0..PAGES).cycle().take(PAGES * 4) {
                        let address = base + page * PAGE;
                        assert!(commit_fault_page(address, PAGE_READWRITE));
                        // SAFETY: the page was committed and each worker owns
                        // a distinct byte, even when the commits overlap.
                        unsafe { ((address + worker) as *mut u8).write((worker + 1) as u8) };
                    }
                });
            }
        });
        for page in 0..PAGES {
            // SAFETY: each byte was initialized before the threads joined.
            let bytes = unsafe { std::slice::from_raw_parts((base + page * PAGE) as *const u8, 8) };
            assert_eq!(bytes, &[1, 2, 3, 4, 5, 6, 7, 8]);
        }
    }
}
