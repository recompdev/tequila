//! `LARP_HEAP_DIRECT` (automatic; LarpCity #5707, after Nipeno's
//! `RicerBoy/DropItLikeItsHot#289` design): the fed heap's card buffer in
//! card memory the CPU maps (GPU_UPLOAD, `Shadow::fed_copy`), and an
//! announcement written into it in place where that is as safe as the
//! queued copy it replaces.
//!
//! The queued copy (`Feed::queue`) puts the bytes up on the copy queue just
//! ahead of the next submission, and every submission waits for the copy
//! queue (`Host::behind_copies`): much of the graphics queue's idle a frame
//! is that wait. Written in place, the bytes need no copy and no wait.
//!
//! The cut. A queued copy goes with the first host submission that takes
//! the feed's copies after it was queued (`heapfeed::send`, inside
//! `Host::submit`, under the submission lock). Since submit-ahead the
//! title's `ExecuteCommandLists` usually returns before that: its calls wait
//! in submit-ahead's line or on a queue held at a wait for a memory value,
//! and `Host::submit` runs later on the submit thread. So the moment that
//! decides which submission sees a queued copy is the host submission's cut,
//! not the title's call. Writes in place are numbered by the same moment:
//! [`cut_locked`] is called in every `Host::submit` right after its last
//! take of the feed's copies, under the feed's lock, and it waits for the
//! bytes of every write in place decided before it. A write in place decided
//! before submission `n`'s cut is seen by `n` whole, exactly as a copy queued
//! then would be.
//!
//! Two marks, each a host submission number, over stripes of two sizes:
//! - `COPY`, per page with a bit per [`COPY_SPAN`]-byte stripe: the submission
//!   whose cut took the newest copy into the page, or [`PENDING`] while that copy waits
//!   for a cut. Its copy has run
//!   once that submission has finished (`crate::host::finished`). Until then
//!   a write in place could be overwritten by that older copy, so the stripe
//!   is queued.
//! - `DIRECT`, per [`SPAN`]-byte stripe: the first submission that can see
//!   the stripe's newest write in place: the one after the newest cut when the
//!   write was decided. While
//!   that submission is cut and not finished, a write in place could change
//!   bytes it reads, so the stripe is queued instead, as today: its copy goes
//!   with the next cut.
//!
//! Why two sizes (D-O12). A queued copy writes exactly the bytes it was
//! queued with (`Feed::push_queued` marks every byte of it, bridged gaps and
//! staging tails included), so `COPY` is about which bytes a copy not yet run
//! could overwrite. A page alone still makes a ~210-byte copy hold up to
//! 128 descriptors. Keep a mask of the touched cache lines with the page's
//! newest submission. Older unfinished copies contribute their bits too:
//! they may wait longer, but cannot be released early. Only a completed
//! page can start a fresh mask.
//! At 64 KiB, one ~210-byte queued copy held 2,048 neighbouring descriptors
//! queued until its submission finished, and every announcement into that
//! stripe meanwhile queued a copy of its own and re-armed it: a stripe the
//! title writes every frame never came back to writes in place (live Wave C
//! steady: 1,657 ranges of 0.34 MB a frame queued for a pending copy, sent as
//! 1,365 copies). `DIRECT` guesses which bytes a submission in flight reads,
//! and stays as coarse as before ([`SPAN`]): no finer page is ever used for
//! that guess.
//!
//! Title submissions waiting in submit-ahead's line (or held at a memory
//! wait) are not counted as in flight, on purpose: none of them is cut yet,
//! so a write in place before their cut reaches each of them whole, and the
//! queued copy that would replace it would be taken by the very same cut and
//! reach the same submission.
//!
//! Needs GPU upload heaps: Windows 11 24H2 or later with a large BAR (on
//! older releases the runtime has none, and the heap is fed through the copy
//! queue whatever the switch says).
//!
//! Local adaptation: announcements travel the single-lock feed path while in
//! use (never the shard path), so every queue, mark and cut meets under the
//! feed's lock exactly as above. The write-combining drain after bytes land
//! uses an `SFENCE` on x86-64 (cheaper than a full `SeqCst` fence); other
//! architectures keep the `SeqCst` fence.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};

/// Bytes of a `DIRECT` stripe: the heap's title range is cut into stripes of
/// this size from address 0. Its size is the margin of the in-flight guess
/// (a submission in flight may read anywhere in a stripe it is the first to
/// see a write in place in), so it is never made finer.
const SPAN: usize = 64 << 10;

/// Bytes of a `COPY` stripe (and of the scratch's [`Held`] stripes): a queued
/// copy's own bytes, rounded out to a cache line.
const COPY_SPAN: usize = 64;
const PAGE: usize = 64 * COPY_SPAN;
const _: () = assert!(SPAN.is_multiple_of(PAGE));

/// Lines touched on one intersecting page, including partial lines at both ends.
fn lines(page: usize, from: usize, to: usize) -> u64 {
    let base = page * PAGE;
    let first = from.saturating_sub(base) / COPY_SPAN;
    let last = ((to - 1 - base) / COPY_SPAN).min(63);
    (u64::MAX << first) & (u64::MAX >> (63 - last))
}

/// CPU-mapped card memory for the fed heap (`LARP_HEAP_DIRECT`; adapted from
/// VGLALALA/vodka-rdna#79, @ddxsuperman). On by default: across 25+
/// open-world runs 96-100% of announcements were written in place with no
/// issue, and the copy-queue wait it removes is most of the graphics queue's
/// idle a frame. `LARP_HEAP_DIRECT=0|off|false|no` keeps the parallel
/// `written_sharded` copy path (which measured better on some 6C/12T
/// CPU-bound city runs). Without GPU upload heaps the heap is fed through the
/// copy queue whatever this says ([`mapped_heap_allowed`]). Read once.
pub(crate) fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| requested(std::env::var("LARP_HEAP_DIRECT").ok().as_deref()))
}

/// On unless `value` turns it off (`0`, `off`, `false`, `no`; any case).
/// `1`, `on`, `true` and `auto` (the old opt-in spellings) stay on.
fn requested(value: Option<&str>) -> bool {
    !value.is_some_and(|v| {
        let v = v.trim();
        v == "0" || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("false") || v.eq_ignore_ascii_case("no")
    })
}

/// Whether the fed heap may be made in CPU-mapped card memory: requires
/// D3D12 GPU upload heap support (`D3D12_FEATURE_D3D12_OPTIONS16::GPUUploadHeapSupported`).
pub(crate) fn mapped_heap_allowed(upload_heaps: bool) -> bool {
    upload_heaps
}

/// A stripe's `COPY` mark while its newest queued copy waits for a cut.
const PENDING: u64 = u64::MAX;

/// Whether a write in place is safe for a stripe whose marks are `copy` and
/// `direct`, with submissions up to `cut` cut and up to `finished` done.
pub(crate) fn may_write(copy: u64, direct: u64, finished: u64, cut: u64) -> bool {
    let copy_landed = copy <= finished;
    let seen_in_flight = direct > finished && direct <= cut;
    copy_landed && !seen_in_flight
}

/// Why a range may not be written in place ([`Marks::check`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    InPlace,
    /// A queued copy into a stripe has not run (or not been cut).
    CopyPending,
    /// A submission in flight is the first to see a stripe's newest write in place.
    InFlight,
}

/// Both fields are accessed together under FEED. Atomics allow sharing
/// through MARKS, not independent publication of the mask and submission.
struct CopyPage {
    submission: AtomicU64,
    lines: AtomicU64,
}

struct Marks {
    copy: Box<[CopyPage]>,
    direct: Box<[AtomicU64]>,
}

/// The `span`-byte stripes heap offsets `[from, to)` (`from < to`) touch.
fn stripes_of(from: usize, to: usize, span: usize) -> std::ops::RangeInclusive<usize> {
    from / span..=(to - 1) / span
}

impl Marks {
    /// For a heap of `heap_len` bytes whose first fill is queued: every
    /// stripe waits for its cut.
    fn new(heap_len: usize) -> Marks {
        Marks {
            copy: (0..heap_len.div_ceil(PAGE))
                .map(|_| CopyPage { submission: AtomicU64::new(PENDING), lines: AtomicU64::new(u64::MAX) })
                .collect(),
            direct: (0..heap_len.div_ceil(SPAN)).map(|_| AtomicU64::new(0)).collect(),
        }
    }

    /// Heap offsets `[from, to)` (`from < to`) against submissions cut up to
    /// `cut` and finished up to `finished`: [`may_write`] over every stripe
    /// of either size they touch, a pending copy first.
    fn check(&self, from: usize, to: usize, finished: u64, cut: u64) -> Verdict {
        for s in stripes_of(from, to, PAGE) {
            let Some(c) = self.copy.get(s) else { return Verdict::CopyPending };
            if c.submission.load(Relaxed) > finished && c.lines.load(Relaxed) & lines(s, from, to) != 0 {
                return Verdict::CopyPending;
            }
        }
        for s in stripes_of(from, to, SPAN) {
            let Some(d) = self.direct.get(s) else { return Verdict::CopyPending };
            if !may_write(0, d.load(Relaxed), finished, cut) {
                return Verdict::InFlight;
            }
        }
        Verdict::InPlace
    }

    /// `[from, to)` written in place with submissions up to `cut` cut: the
    /// next one is the first to see it.
    fn wrote(&self, from: usize, to: usize, cut: u64) {
        for s in stripes_of(from, to, SPAN) {
            if let Some(d) = self.direct.get(s) {
                d.fetch_max(cut + 1, Relaxed);
            }
        }
    }

    /// `[from, to)` queued for a copy: pending until a cut takes it.
    fn queued(&self, from: usize, to: usize, finished: u64) {
        for s in stripes_of(from, to, PAGE) {
            if let Some(c) = self.copy.get(s) {
                let prior = if c.submission.load(Relaxed) > finished { c.lines.load(Relaxed) } else { 0 };
                c.lines.store(prior | lines(s, from, to), Relaxed);
                c.submission.store(PENDING, Relaxed);
            }
        }
    }

    /// Submission `number`'s cut took the queued copies into `[at, at + len)`
    /// of `ranges`. Keep the union of all masks, even across multiple
    /// drains for this submission. Any scratch left after a partial flush
    /// is still protected by Held or re-marked by send under the same lock.
    fn sent(&self, ranges: impl Iterator<Item = (u64, u64)>, number: u64) {
        for (at, len) in ranges.filter(|&(_, len)| len > 0) {
            for s in stripes_of(at as usize, (at + len) as usize, PAGE) {
                if let Some(c) = self.copy.get(s) {
                    c.submission.store(number, Relaxed);
                }
            }
        }
    }
}

/// The stripes of the announcements captured in the feed's scratch and not
/// yet flushed into queued copies (`Feed::pending_small`), one bit each.
/// Under the feed's lock.
///
/// A pending scratch write has no `COPY` mark until its flush queues it
/// ([`queued`]). Before this, every in-place candidate flushed the whole
/// scratch first just to mark it, so the scratch was cut into one copy per
/// candidate and nothing in it merged (C-O12: 1,633 copies a frame, 4.8
/// sends). With the stripes held here, a candidate in a held stripe is
/// queued behind the scratch, exactly as the flush's `PENDING` mark would
/// have decided, and a candidate in no held stripe is written in place
/// with the scratch left whole, since it touches none of its bytes. The
/// scratch is flushed once, at the drain (or at its cap), and its touching
/// and overlapping writes go up as one copy. Same [`COPY_SPAN`] stripes as
/// the `COPY` marks; nothing here is finer than them.
pub(super) struct Held {
    words: Vec<u64>,
    /// Clear only touched pages even when scratch writes are far apart.
    dirty: Vec<usize>,
}

impl Held {
    pub(super) const fn new() -> Held {
        Held { words: Vec::new(), dirty: Vec::new() }
    }

    /// Heap offsets `[from, to)` (`from < to`) are in the scratch.
    pub(super) fn hold(&mut self, from: usize, to: usize) {
        let stripes = stripes_of(from, to, PAGE);
        let last = *stripes.end();
        if self.words.len() <= last {
            self.words.resize(last + 1, 0);
        }
        for s in stripes {
            if self.words[s] == 0 {
                self.dirty.push(s);
            }
            self.words[s] |= lines(s, from, to);
        }
    }

    /// Whether heap offsets `[from, to)` (`from < to`) share a stripe with
    /// the scratch.
    pub(super) fn holds(&self, from: usize, to: usize) -> bool {
        if self.dirty.is_empty() {
            return false;
        }
        stripes_of(from, to, PAGE).take_while(|&s| s < self.words.len()).any(|s| {
            let word = self.words[s];
            word != 0 && word & lines(s, from, to) != 0
        })
    }

    /// The scratch is empty.
    pub(super) fn clear(&mut self) {
        for s in self.dirty.drain(..) {
            self.words[s] = 0;
        }
    }
}

/// An in-place candidate `[from, to)` queued behind the feed's scratch
/// ([`Held`]): counted as a pending copy into its stripe, as the flush's
/// mark would have counted it.
pub(super) fn held_back(from: usize, to: usize) {
    COUNTS[2].fetch_add(1, Relaxed);
    COUNTS[3].fetch_add((to - from) as u64, Relaxed);
}

static MARKS: OnceLock<Marks> = OnceLock::new();

/// The newest host submission past its cut ([`cut_locked`]). Set under the
/// feed's lock.
static CUT: AtomicU64 = AtomicU64::new(0);

/// The newest host submission whose lists were handed to the card
/// ([`executed`], fired from `Host::submit` right after `send_groups` /
/// `send_lists`, on every path past the cut via a guard). P0 (#5707): a
/// write in place decided while `CUT > EXECUTED` would be stamped
/// `CUT + 1` ("first seen by N+1") yet land in card memory ahead of
/// submission N's GPU reads, tearing across them; while the window is open
/// every write falls back to its queued copy instead.
static EXECUTED: AtomicU64 = AtomicU64::new(0);

/// Serializes the card-buffer memcpys of writes decided in place, in
/// announcement order. P1 (#5707): concurrent `written` calls otherwise race
/// each other's write-combining stores over overlapping ranges. Taken while
/// the feed's lock is still held (so memcpy order matches decision order)
/// and released after the bytes land and drain; never the reverse order
/// (the feed's lock is never acquired while this is held).
static WRITE_ORDER: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Raised at each cut, under the feed's lock; writes in place decided under
/// it are counted in [`WRITING`] by its parity until their bytes are written.
static EPOCH: AtomicU64 = AtomicU64::new(0);
static WRITING: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Writes in place and bytes; announcements queued instead because of a
/// mark (copy pending, submission in flight) and bytes; since the last line.
static COUNTS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

/// Whether writes in place are in use (the heap is in card memory the CPU
/// maps and was filled): one load.
pub(super) fn in_use() -> bool {
    MARKS.get().is_some()
}

/// The heap's `heap_len` bytes went up whole by a queued copy (the first
/// fill): every stripe waits for its cut.
pub(super) fn start(heap_len: usize) {
    let _ = MARKS.set(Marks::new(heap_len));
}

/// Whether a cut submission has not been handed to the card yet (P0,
/// #5707): writes in place must fall back to their queued copies meanwhile.
pub(super) fn post_cut() -> bool {
    CUT.load(Acquire) != EXECUTED.load(Acquire)
}

/// Heap offsets `[from, to)` (`from < to`): whether they may be written in
/// place now. Under the feed's lock. Counted.
pub(super) fn may(from: usize, to: usize) -> bool {
    let Some(m) = MARKS.get() else { return false };
    // P0: decided after a cut but before its execute, a write stamped
    // `CUT + 1` would land ahead of that submission's GPU reads.
    if post_cut() {
        COUNTS[4].fetch_add(1, Relaxed);
        COUNTS[5].fetch_add((to - from) as u64, Relaxed);
        return false;
    }
    let verdict = m.check(from, to, crate::host::finished(), CUT.load(Relaxed));
    let bytes = (to - from) as u64;
    match verdict {
        Verdict::InPlace => {}
        Verdict::CopyPending => {
            COUNTS[2].fetch_add(1, Relaxed);
            COUNTS[3].fetch_add(bytes, Relaxed);
        }
        Verdict::InFlight => {
            COUNTS[4].fetch_add(1, Relaxed);
            COUNTS[5].fetch_add(bytes, Relaxed);
        }
    }
    verdict == Verdict::InPlace
}

/// Heap offsets `[from, to)` are to be written in place: marked, under the
/// feed's lock.
pub(super) fn wrote(from: usize, to: usize) {
    COUNTS[0].fetch_add(1, Relaxed);
    COUNTS[1].fetch_add((to - from) as u64, Relaxed);
    if let Some(m) = MARKS.get() {
        m.wrote(from, to, CUT.load(Relaxed));
    }
}

/// Heap offsets `[from, to)` were queued for a copy. Under the feed's lock.
pub(super) fn queued(from: usize, to: usize) {
    if let Some(m) = MARKS.get() {
        m.queued(from, to, crate::host::finished());
    }
}

/// Submission `number`'s take of the queued copies (heap-relative offsets).
/// Under the feed's lock.
pub(super) fn sent(ranges: impl Iterator<Item = (u64, u64)>, number: u64) {
    if let Some(m) = MARKS.get() {
        m.sent(ranges, number);
    }
}

/// `n` writes in place decided under the feed's lock (held): counted until
/// their bytes are written ([`written`]); the epoch to give it.
pub(super) fn writing(n: usize) -> u64 {
    let epoch = EPOCH.load(Relaxed);
    WRITING[(epoch & 1) as usize].fetch_add(n as u64, Release);
    epoch
}

/// The `n` writes of `epoch` ([`writing`]) have their bytes in the card
/// buffer. The fence drains the processor's write-combining buffers first:
/// an `SFENCE` on x86-64 (cheaper than a full `SeqCst` fence, and enough:
/// only the CPU's WC stores must land before the GPU is told), a `SeqCst`
/// fence elsewhere.
pub(super) fn written(epoch: u64, n: usize) {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: `SFENCE` only orders the CPU's own stores; no memory is
    // touched.
    unsafe {
        std::arch::x86_64::_mm_sfence()
    };
    #[cfg(not(target_arch = "x86_64"))]
    std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
    finish_writes(&WRITING[(epoch & 1) as usize], n as u64);
}

// Reserve the high bit for a waiter. Even one outstanding write per byte
// of the entire title address space fits in the remaining 63 bits.
const PARKED: u64 = 1 << 63;

#[inline]
fn finish_writes(writing: &AtomicU64, n: u64) {
    let before = writing.fetch_sub(n, Release);
    if before == (PARKED | n) {
        crate::fence::wake_address(writing.as_ptr().cast());
    }
}

/// Submission `number` is past its last take of the feed's copies, under the
/// feed's lock (held when the heap is written in place; with buffer objects'
/// writes in place alone, not needed: theirs are decided under their own
/// lock and written inside the close's call): from here on a write in place
/// is first seen by the next one. The epoch whose writes the cut waits for
/// ([`wait_written`]).
pub(super) fn cut_locked(number: u64) -> u64 {
    CUT.fetch_max(number, Relaxed);
    EPOCH.fetch_add(1, Relaxed)
}

/// The newest host submission past its cut ([`cut_locked`]).
pub(super) fn cut_now() -> u64 {
    CUT.load(Relaxed)
}

/// Submission `number`'s lists were handed to the card: from here on a write
/// decided in place is first seen by a later submission, so the post-cut
/// window closes. Fired on every path past the cut (a guard in
/// `Host::submit`); `fetch_max` so a stale fire can never move it back.
pub(super) fn executed(number: u64) {
    EXECUTED.fetch_max(number, Relaxed);
}

/// The cut's second epoch bump, for object-direct closes: call while holding
/// `OWNED_SENDS` (`crate::shadow`), after [`cut_locked`]. Closes enter their
/// write epoch under that same lock, so one is either counted in an epoch
/// the cut waits for or enters the next one (decided after the cut, hence
/// covered by the [`post_cut`] gate). Returns the waited epoch.
pub(super) fn bump_epoch_locked() -> u64 {
    EPOCH.fetch_add(1, Relaxed)
}

/// The card-buffer memcpy order of writes decided in place (P1, #5707):
/// take while the feed's lock is still held, hold across the bytes landing
/// and draining. Never acquire the feed's lock while this is held.
pub(super) fn write_order() -> std::sync::MutexGuard<'static, ()> {
    WRITE_ORDER.lock().unwrap_or_else(|e| e.into_inner())
}

/// `wait_written`'s busy budget before parking on the writer count.
const WAIT_SPINS: u32 = 256;
const WAIT_YIELDS: u32 = 16;

/// Waits until the writes in place of `epoch` (decided before its cut) have
/// their bytes in the card buffer. Spin briefly, then yield and finally wait
/// for the last writer to wake us. The feed's lock is
/// not held. The spin and yield budgets stay short (a write in place is a
/// small memcpy) so a submit cut does not burn a P-core while a preempted
/// writer waits to get back on a core.
pub(super) fn wait_written(epoch: u64) {
    let writing = &WRITING[(epoch & 1) as usize];
    for _ in 0..WAIT_SPINS {
        if writing.load(Acquire) == 0 {
            return;
        }
        std::hint::spin_loop();
    }
    let mut yields = 0u32;
    while writing.load(Acquire) != 0 {
        if yields < WAIT_YIELDS {
            yields += 1;
            std::thread::yield_now();
        } else {
            park_until_written(writing);
            return;
        }
    }
}

#[cold]
fn park_until_written(writing: &AtomicU64) {
    loop {
        let count = writing.load(Acquire);
        if count == 0 {
            return;
        }
        if count == PARKED {
            // The last writer has published its bytes. Only clear the flag
            // while the count is still zero, including on epoch reuse.
            if writing.compare_exchange(PARKED, 0, Acquire, Relaxed).is_ok() {
                return;
            }
            continue;
        }
        if count & PARKED == 0 {
            // Arm the wake on the same atomic as the writer's decrement.
            // If the writer won the race, observe its new count instead.
            let _ = writing.compare_exchange(count, count | PARKED, Relaxed, Relaxed);
            continue;
        }
        // SAFETY: both values are aligned, live u64s. A completion before
        // parking changes the comparison value. Recheck on every return,
        // including timeout (also bounds the fallback on older systems).
        unsafe {
            crate::fence::wait_on_address(writing.as_ptr().cast(), (&raw const count).cast(), 8, 1);
        }
    }
}

/// The meter's line (`heapfeed::line`), when in use.
pub(super) fn line(frames: f64) {
    let c: [u64; 6] = std::array::from_fn(|i| COUNTS[i].swap(0, Relaxed));
    if MARKS.get().is_none() {
        return;
    }
    let all = c[0] + c[2] + c[4];
    tracing::info!(
        "the fed graphics heap written in place (LARP_HEAP_DIRECT) per frame: {:.0} ranges ({:.2} MB); \
         queued instead, a copy into the stripe still pending {:.1} ({:.3} MB), \
         the stripe seen by a submission in flight {:.1} ({:.3} MB); {:.2} % in place",
        c[0] as f64 / frames,
        c[1] as f64 / 1e6 / frames,
        c[2] as f64 / frames,
        c[3] as f64 / 1e6 / frames,
        c[4] as f64 / frames,
        c[5] as f64 / 1e6 / frames,
        if all == 0 { 0.0 } else { 100.0 * c[0] as f64 / all as f64 },
    );
}

#[cfg(test)]
mod tests {
    use super::{COPY_SPAN, Held, Marks, PAGE, PENDING, SPAN, Verdict, mapped_heap_allowed, may_write};

    #[test]
    fn parked_submit_waits_for_every_writer_and_reuses_the_counter() {
        use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
        use std::time::{Duration, Instant};

        let writing = AtomicU64::new(3);
        let payload = AtomicU64::new(0);
        std::thread::scope(|scope| {
            let waiter = scope.spawn(|| {
                super::park_until_written(&writing);
                assert_eq!(payload.load(Relaxed), 42);
            });
            let limit = Instant::now() + Duration::from_secs(5);
            while writing.load(Relaxed) & super::PARKED == 0 && Instant::now() < limit {
                std::thread::yield_now();
            }
            let armed = writing.load(Relaxed);
            super::finish_writes(&writing, 2);
            let partial = writing.load(Relaxed);
            payload.store(42, Relaxed);
            super::finish_writes(&writing, 1);
            waiter.join().unwrap();
            assert_eq!(armed, super::PARKED | 3);
            assert_eq!(partial, super::PARKED | 1);
        });
        assert_eq!(writing.load(Relaxed), 0);
        writing.fetch_add(1, Relaxed);
        super::finish_writes(&writing, 1);
        super::park_until_written(&writing);
        assert_eq!(writing.load(Relaxed), 0);
    }

    #[test]
    fn held_stripes_cover_every_stripe_a_scratch_write_touches() {
        let mut held = Held::new();
        assert!(!held.holds(0, 1), "empty holds nothing");
        held.hold(COPY_SPAN - 8, COPY_SPAN + 8);
        assert!(held.holds(0, 1) && held.holds(COPY_SPAN, COPY_SPAN + 1) && held.holds(2 * COPY_SPAN - 1, 2 * COPY_SPAN));
        assert!(!held.holds(2 * COPY_SPAN, 2 * COPY_SPAN + 4), "the next stripe is free");
        // Past 64 stripes (a second word), and a range over the word's edge.
        held.hold(64 * COPY_SPAN - 1, 64 * COPY_SPAN + 1);
        assert!(held.holds(63 * COPY_SPAN, 63 * COPY_SPAN + 1) && held.holds(64 * COPY_SPAN + 9, 64 * COPY_SPAN + 10));
        assert!(!held.holds(65 * COPY_SPAN, 65 * COPY_SPAN + 1));
        // Far past anything held: no word there, not held.
        assert!(!held.holds(1000 * COPY_SPAN, 1000 * COPY_SPAN + 1));
        // A candidate over several stripes is held by any of them.
        assert!(held.holds(10 * COPY_SPAN, 64 * COPY_SPAN));
        held.clear();
        for s in [0, 1, 63, 64, 65, 1000] {
            assert!(!held.holds(s * COPY_SPAN, s * COPY_SPAN + 1), "cleared stripe {s}");
        }
        // Reusable after a clear.
        held.hold(3 * COPY_SPAN, 3 * COPY_SPAN + 1);
        assert!(held.holds(3 * COPY_SPAN, 3 * COPY_SPAN + 1) && !held.holds(0, 1));
    }

    /// Two feeds over the same announcements, sends and finishes: the one
    /// before C-O12 flushed its scratch (marking every write in it queued)
    /// before testing an in-place candidate; the other holds the scratch's
    /// stripes ([`Held`]) and flushes it at the send alone. Every decision,
    /// in place or queued, is the same, and so are the marks at each send;
    /// the second cuts its scratch into far fewer flushes.
    #[test]
    fn holding_the_scratch_decides_as_flushing_it_before_every_candidate_did() {
        let heap = 6 * SPAN;
        let (old, new) = (Marks::new(heap), Marks::new(heap));
        old.sent([(0, heap as u64)].into_iter(), 0);
        new.sent([(0, heap as u64)].into_iter(), 0);
        let mut held = Held::new();
        let (mut old_pending, mut old_queued, mut new_pending) = (Vec::new(), Vec::new(), Vec::new());
        let (mut old_flushes, mut new_flushes, mut in_place, mut queued) = (0u32, 0u32, 0u32, 0u32);
        let (mut cut, mut finished) = (0u64, 0u64);
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        for _ in 0..50_000 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            match x % 32 {
                // A send: the scratch flushed, every queued copy taken by the cut.
                0 => {
                    cut += 1;
                    for &(a, b) in &old_pending {
                        old.queued(a, b, finished);
                    }
                    old_flushes += u32::from(!old_pending.is_empty());
                    old_queued.append(&mut old_pending);
                    old.sent(old_queued.iter().map(|&(a, b)| (a as u64, (b - a) as u64)), cut);
                    for &(a, b) in &new_pending {
                        new.queued(a, b, finished);
                    }
                    new_flushes += u32::from(!new_pending.is_empty());
                    new.sent(new_pending.iter().map(|&(a, b)| (a as u64, (b - a) as u64)), cut);
                    old_queued.clear();
                    new_pending.clear();
                    held.clear();
                    use std::sync::atomic::Ordering::Relaxed;
                    for (o, n) in old.copy.iter().zip(&new.copy) {
                        assert_eq!(o.submission.load(Relaxed), n.submission.load(Relaxed));
                        assert_eq!(o.lines.load(Relaxed), n.lines.load(Relaxed));
                    }
                    for (o, n) in old.direct.iter().zip(&new.direct) {
                        assert_eq!(o.load(Relaxed), n.load(Relaxed));
                    }
                    // Compare flush policies with the same completion snapshot.
                    // A later flush can otherwise retire extra completed bits.
                    finished = finished.max(cut.saturating_sub((x >> 8) % 4));
                }
                _ => {
                    let len = 1 + (x >> 8) as usize % 4096;
                    let a = (x >> 24) as usize % (heap - len);
                    let b = a + len;
                    // Before: a candidate failing the test with a scratch is
                    // queued; otherwise the scratch is flushed, then tested.
                    let old_in_place = if !old_pending.is_empty() && old.check(a, b, finished, cut) != Verdict::InPlace {
                        false
                    } else {
                        if !old_pending.is_empty() {
                            for &(p, q) in &old_pending {
                                old.queued(p, q, finished);
                            }
                            old_flushes += 1;
                            old_queued.append(&mut old_pending);
                        }
                        old.check(a, b, finished, cut) == Verdict::InPlace
                    };
                    if old_in_place {
                        old.wrote(a, b, cut);
                    } else {
                        old_pending.push((a, b));
                    }
                    // Now: a held stripe queues it; else the same test.
                    let new_in_place = !held.holds(a, b) && new.check(a, b, finished, cut) == Verdict::InPlace;
                    if new_in_place {
                        new.wrote(a, b, cut);
                    } else {
                        new_pending.push((a, b));
                        held.hold(a, b);
                    }
                    assert_eq!(old_in_place, new_in_place, "announcement [{a:#x}, {b:#x}) at cut {cut}, finished {finished}");
                    if new_in_place {
                        in_place += 1;
                    } else {
                        queued += 1;
                    }
                }
            }
        }
        assert!(in_place > 1000 && queued > 1000, "both outcomes exercised: {in_place} in place, {queued} queued");
        assert!(new_flushes * 2 < old_flushes, "flushes: {new_flushes} now, {old_flushes} before");
    }

    #[test]
    fn overlapping_submissions_keep_all_unfinished_lines_until_the_page_retires() {
        let m = Marks::new(3 * PAGE);
        m.sent([(0, (3 * PAGE) as u64)].into_iter(), 1);
        m.queued(PAGE - 1, 2 * PAGE + 1, 1);
        m.sent([((PAGE - 1) as u64, (PAGE + 2) as u64)].into_iter(), 2);
        m.queued(0, 32, 1);
        assert_eq!(m.check(32, 64, 1, 2), Verdict::CopyPending);
        assert_eq!(m.check(64, PAGE - 64, 1, 2), Verdict::InPlace);
        assert_eq!(m.check(PAGE - 64, PAGE, 1, 2), Verdict::CopyPending);
        assert_eq!(m.check(PAGE, 2 * PAGE, 1, 2), Verdict::CopyPending);
        assert_eq!(m.check(2 * PAGE, 2 * PAGE + 1, 1, 2), Verdict::CopyPending);
        m.sent([(0, 32)].into_iter(), 3);
        assert_eq!(m.check(PAGE - 1, PAGE, 1, 3), Verdict::CopyPending);
        assert_eq!(m.check(0, 1, 2, 3), Verdict::CopyPending);
        assert_eq!(m.check(PAGE, 3 * PAGE, 2, 3), Verdict::InPlace);
        m.queued(128, 192, 3);
        assert_eq!(m.check(0, 128, 3, 3), Verdict::InPlace);
        assert_eq!(m.check(128, 192, 3, 3), Verdict::CopyPending);
        assert_eq!(m.check(192, PAGE, 3, 3), Verdict::InPlace);
    }

    #[test]
    fn scratch_reservation_survives_a_partial_drain_and_reuses_sparse_pages() {
        let mut held = Held::new();
        let m = Marks::new(2 * PAGE);
        m.sent([(0, (2 * PAGE) as u64)].into_iter(), 0);
        held.hold(0, 32);
        held.hold(128, 160);
        assert_eq!(held.dirty.len(), 1);
        assert!(!held.holds(64, 128));
        m.queued(0, 32, 0);
        m.queued(128, 160, 0);
        m.sent([(0, 32)].into_iter(), 1);
        held.clear();
        held.hold(128, 160);
        // Recovery re-reserves the unsent suffix before releasing FEED.
        m.queued(128, 160, 0);
        assert!(held.holds(128, 160));
        assert!(!held.holds(0, 32));
        assert_eq!(m.check(128, 160, 1, 1), Verdict::CopyPending);
        assert_eq!(m.check(64, 128, 1, 1), Verdict::InPlace);
        m.sent([(128, 32)].into_iter(), 2);
        assert_eq!(m.check(128, 160, 1, 2), Verdict::CopyPending);
        assert_eq!(m.check(128, 160, 2, 2), Verdict::InPlace);
    }

    #[test]
    fn extending_a_staged_copy_marks_the_next_stripe_until_completion() {
        let marks = Marks::new(2 * SPAN);
        marks.sent([(0, (2 * SPAN) as u64)].into_iter(), 0);
        let at = SPAN - 6;
        let mut len = 5u64;
        marks.queued(at, at + len as usize, 4);
        assert_eq!(marks.check(SPAN, SPAN + 1, 4, 4), Verdict::InPlace);
        let offset = super::super::extend_staged(at as u64, &mut len, 16, (SPAN - 2) as u64, 3, |a, b| marks.queued(a, b, 4));
        assert_eq!((offset, len), (Some(4), 7));
        assert_eq!(marks.check(SPAN, SPAN + 1, 4, 4), Verdict::CopyPending);
        marks.sent([(at as u64, len)].into_iter(), 5);
        assert_eq!(marks.check(SPAN, SPAN + 1, 4, 5), Verdict::CopyPending);
        assert_eq!(marks.check(SPAN, SPAN + 1, 5, 5), Verdict::InPlace);
    }

    #[test]
    fn a_small_copy_holds_only_its_lines_and_the_in_flight_guess_keeps_its_span() {
        let m = Marks::new(2 * SPAN);
        m.sent([(0, 2 * SPAN as u64)].into_iter(), 0);
        m.queued(100, 310, 4);
        assert_eq!(m.check(300, 320, 4, 4), Verdict::CopyPending, "a byte of the copy");
        assert_eq!(m.check(0, COPY_SPAN, 4, 4), Verdict::InPlace, "previous line");
        assert_eq!(m.check(310, 320, 4, 4), Verdict::CopyPending, "partial last line");
        assert_eq!(m.check(320, PAGE, 4, 4), Verdict::InPlace, "same page");
        assert_eq!(m.check(SPAN - 32, SPAN, 4, 4), Verdict::InPlace, "the rest of the old stripe");
        assert_eq!(m.check(COPY_SPAN - 8, COPY_SPAN + 8, 4, 4), Verdict::CopyPending, "over the line's edge");
        // Cut by 5: pending until 5 has finished.
        m.sent([(100, 210)].into_iter(), 5);
        assert_eq!(m.check(100, 310, 4, 5), Verdict::CopyPending);
        assert_eq!(m.check(100, 310, 5, 5), Verdict::InPlace);
        // A write in place first seen by 6, cut and running: its whole SPAN
        // stripe is guessed read, pages away included; the next stripe is not.
        m.wrote(100, 132, 5);
        assert_eq!(m.check(SPAN - 32, SPAN, 5, 6), Verdict::InFlight);
        assert_eq!(m.check(SPAN, SPAN + 32, 5, 6), Verdict::InPlace);
        assert_eq!(m.check(SPAN - 32, SPAN, 6, 6), Verdict::InPlace);
        // A pending copy still wins over the in-flight reason, page by page.
        m.queued(COPY_SPAN * 3, COPY_SPAN * 3 + 64, 5);
        assert_eq!(m.check(COPY_SPAN * 3, COPY_SPAN * 3 + 8, 5, 6), Verdict::CopyPending);
        assert_eq!(m.check(COPY_SPAN * 4, COPY_SPAN * 4 + 8, 5, 6), Verdict::InFlight);
    }

    /// D-O12: a title-like stream through the feed's decision exactly as
    /// `Feed::put_direct` makes it (a held stripe queues; else the marks
    /// decide), with the drain's flush (touching and overlapping writes
    /// merged, no gap bridged), sends, and a card a frame behind. Shaped
    /// after the live Wave C steady lines: large frame writes marching
    /// through three frame regions in turn (mostly written in place), and
    /// small (~210-byte) writes clustered in a table of long-lived slots
    /// (mostly queued). Compare the old 64 KiB and 4 KiB policies with
    /// cache lines. Every write in place is checked byte by byte against a model of
    /// the copies (no copy not yet run, or not yet cut, covers any of its
    /// bytes, so nothing can overwrite it with older bytes) and of the first
    /// viewers (no submission in flight is the first to see a write in place
    /// in its `SPAN` stripe: the in-flight guess is unchanged).
    #[test]
    fn line_copy_marks_queue_less_and_never_let_a_copy_overwrite_a_write_in_place() {
        const FRAME: usize = 16 * SPAN;
        const TABLE: usize = 3 * FRAME;
        const HEAP: usize = TABLE + 32 * SPAN;
        /// In place, queued for a pending copy, queued for a submission in
        /// flight, copies sent.
        fn run(unit: usize) -> [u32; 4] {
            let round = |a: usize, b: usize| (a / unit * unit, b.next_multiple_of(unit).min(HEAP));
            let marks = Marks::new(HEAP);
            marks.sent([(0, HEAP as u64)].into_iter(), 0);
            let mut held = Held::new();
            // The model: per byte, the submission whose cut took the newest
            // copy over it (`u32::MAX` before its cut); per SPAN stripe, the
            // first submission to see its newest write in place.
            let mut copy_of = vec![0u32; HEAP];
            let mut viewer = vec![0u64; HEAP / SPAN];
            let mut pending: Vec<(usize, usize)> = Vec::new();
            let (mut cut, mut finished) = (0u64, 0u64);
            let (mut cursor, mut near, mut burst) = (0usize, TABLE, 0u32);
            let mut counts = [0u32; 4];
            let mut x = 0x9E37_79B9_7F4A_7C15u64;
            for step in 1..=120_000u32 {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                if step.is_multiple_of(100) {
                    cut += 1;
                    pending.sort_unstable();
                    let mut copies: Vec<(usize, usize)> = Vec::new();
                    for &(a, b) in &pending {
                        match copies.last_mut() {
                            Some(last) if a <= last.1 => last.1 = last.1.max(b),
                            _ => copies.push((a, b)),
                        }
                    }
                    counts[3] += copies.len() as u32;
                    for &(a, b) in &copies {
                        let (ra, rb) = round(a, b);
                        marks.queued(ra, rb, finished);
                        copy_of[a..b].fill(cut as u32);
                    }
                    marks.sent(copies.iter().map(|&(a, b)| round(a, b)).map(|(a, b)| (a as u64, (b - a) as u64)), cut);
                    pending.clear();
                    held.clear();
                    // Four sends a frame; the card about a frame behind.
                    finished = finished.max(cut.saturating_sub(4 + (x >> 40) % 2));
                    continue;
                }
                let (a, b) = if (x >> 20) % 10 < 7 {
                    // The frame's next allocation: 0.5 to 8 KiB.
                    let len = 512 * (1 + (x >> 8) as usize % 16);
                    let base = (cut / 4) as usize % 3 * FRAME;
                    if cursor < base || cursor + len > base + FRAME {
                        cursor = base;
                    }
                    let a = cursor;
                    cursor += len;
                    (a, a + len)
                } else {
                    // A long-lived slot: 32 to 416 bytes, in bursts near one
                    // another.
                    let len = 32 * (1 + (x >> 8) as usize % 13);
                    if burst == 0 {
                        near = TABLE + ((x >> 24) as usize % ((HEAP - TABLE - 2 * PAGE) / 32)) * 32;
                        burst = 1 + (x >> 50) as u32 % 6;
                    }
                    burst -= 1;
                    let a = near + ((x >> 32) as usize % 32) * 32;
                    (a, a + len)
                };
                let verdict = if held.holds(a, b) { Verdict::CopyPending } else { marks.check(a, b, finished, cut) };
                match verdict {
                    Verdict::InPlace => {
                        assert!(
                            copy_of[a..b].iter().all(|&c| u64::from(c) <= finished),
                            "[{a:#x}, {b:#x}) written in place under a copy not yet run (cut {cut}, finished {finished})"
                        );
                        for v in &mut viewer[a / SPAN..=(b - 1) / SPAN] {
                            assert!(!(*v > finished && *v <= cut), "[{a:#x}, {b:#x}) seen by submission {v} in flight");
                            *v = (*v).max(cut + 1);
                        }
                        marks.wrote(a, b, cut);
                        counts[0] += 1;
                    }
                    queued => {
                        pending.push((a, b));
                        let (ra, rb) = round(a, b);
                        held.hold(ra, rb);
                        copy_of[a..b].fill(u32::MAX);
                        counts[if queued == Verdict::CopyPending { 1 } else { 2 }] += 1;
                    }
                }
            }
            counts
        }
        let coarse = run(SPAN);
        let before = run(PAGE);
        let now = run(COPY_SPAN);
        eprintln!("64 KiB {coarse:?}, page {before:?}, line {now:?}");
        let queued = |c: [u32; 4]| c[1] + c[2];
        assert!(queued(before) * 3 < queued(coarse) * 2);
        assert!(before[3] * 10 < coarse[3] * 9);
        assert!(before[0] > 10_000 && queued(before) > 10_000, "both outcomes exercised before: {before:?}");
        assert!(queued(now) * 10 < queued(before) * 9, "queued: {now:?} now, {before:?} before");
        assert!(now[3] < before[3], "copies: {} now, {} before", now[3], before[3]);
    }

    #[test]
    fn a_pending_copy_keeps_the_stripe_queued() {
        // Copy cut by submission 10; 9 finished: not yet run.
        assert!(!may_write(10, 0, 9, 9));
        assert!(!may_write(10, 0, 9, 12));
        // 10 finished: the copy has run.
        assert!(may_write(10, 0, 10, 12));
        // Not cut yet: never landed, whatever has finished.
        assert!(!may_write(PENDING, 0, u64::MAX - 1, u64::MAX - 1));
    }

    #[test]
    fn a_submission_in_flight_that_sees_the_stripe_keeps_it_queued() {
        // Written in place for submission 7, which is cut (7) and not finished (6).
        assert!(!may_write(0, 7, 6, 7));
        // Not yet cut (waiting in submit-ahead's line, say): more writes for it are fine.
        assert!(may_write(0, 7, 6, 6));
        // Finished: fine.
        assert!(may_write(0, 7, 7, 9));
    }

    #[test]
    fn untouched_stripes_are_written_in_place() {
        assert!(may_write(0, 0, 0, 0));
        assert!(may_write(3, 2, 5, 8));
    }

    #[test]
    fn a_copy_not_cut_yet_holds_past_finished_submissions() {
        let m = Marks::new(4 * SPAN);
        m.sent([(0, 4 * SPAN as u64)].into_iter(), 10);
        m.queued(SPAN + 5, SPAN + 9, 10);
        assert_eq!(m.check(SPAN, SPAN + 16, 11, 11), Verdict::CopyPending);
        assert_eq!(m.check(0, 16, 11, 11), Verdict::InPlace);
        m.sent([((SPAN + 5) as u64, 4)].into_iter(), 12);
        assert_eq!(m.check(SPAN, SPAN + 16, 11, 12), Verdict::CopyPending);
        assert_eq!(m.check(SPAN, SPAN + 16, 12, 12), Verdict::InPlace);
        // A range over two stripes is held by either.
        assert_eq!(m.check(SPAN - 4, SPAN + 4, 11, 12), Verdict::CopyPending);
    }

    #[test]
    fn the_first_fill_holds_every_stripe_until_it_has_run() {
        let m = Marks::new(3 * SPAN + 1);
        assert_eq!(m.check(0, 1, 50, 50), Verdict::CopyPending);
        assert_eq!(m.check(3 * SPAN, 3 * SPAN + 1, 50, 50), Verdict::CopyPending);
        m.sent([(0, (3 * SPAN + 1) as u64)].into_iter(), 51);
        assert_eq!(m.check(0, 3 * SPAN + 1, 50, 51), Verdict::CopyPending);
        assert_eq!(m.check(0, 3 * SPAN + 1, 51, 51), Verdict::InPlace);
        // Past the heap: not in place.
        assert_eq!(m.check(4 * SPAN, 4 * SPAN + 1, 51, 51), Verdict::CopyPending);
    }

    #[test]
    fn a_write_in_place_holds_its_stripe_while_its_first_viewer_runs() {
        let m = Marks::new(2 * SPAN);
        m.sent([(0, 2 * SPAN as u64)].into_iter(), 1);
        // Written with submissions cut up to 7: 8 sees it first.
        m.wrote(10, 20, 7);
        // 8 not cut (its call waits in submit-ahead's line): still in place.
        assert_eq!(m.check(0, 30, 7, 7), Verdict::InPlace);
        // 8 cut and running: queued.
        assert_eq!(m.check(0, 30, 7, 8), Verdict::InFlight);
        // The other stripe is free.
        assert_eq!(m.check(SPAN, SPAN + 30, 7, 8), Verdict::InPlace);
        // 8 finished.
        assert_eq!(m.check(0, 30, 8, 9), Verdict::InPlace);
        // A copy queued meanwhile wins over the in-flight reason.
        m.wrote(10, 20, 9);
        m.queued(0, 4, 9);
        assert_eq!(m.check(0, 30, 9, 10), Verdict::CopyPending);
    }

    #[test]
    fn the_first_viewer_is_the_queued_copys_submission_under_submit_ahead() {
        let m = Marks::new(SPAN);
        let mut x = 0x2545_F491_4F6C_DD1Du64;
        let (mut cut, mut calls) = (0u64, 0u64);
        let mut line: std::collections::VecDeque<u64> = std::collections::VecDeque::new();
        let mut waiting: Vec<(u64, Option<u64>)> = Vec::new();
        let mut seen_by_waiting_call = 0;
        for _ in 0..20_000 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            match x % 7 {
                0 | 1 => {
                    calls += 1;
                    line.push_back(calls);
                }
                2..=4 if !line.is_empty() || x.is_multiple_of(5) => {
                    let call = line.pop_front();
                    cut += 1;
                    for (marked, oldest) in waiting.drain(..) {
                        assert_eq!(marked, cut, "the queued copy would go with cut {cut}");
                        if oldest.is_some() {
                            assert_eq!(call, oldest, "a call made before the write gets its bytes");
                            seen_by_waiting_call += 1;
                        }
                    }
                }
                _ => {
                    m.wrote(0, 8, cut);
                    waiting.push((m.direct[0].load(std::sync::atomic::Ordering::Relaxed), line.front().copied()));
                }
            }
        }
        assert!(seen_by_waiting_call > 0);
    }

    #[test]
    fn direct_is_on_by_default_and_keeps_its_opt_out() {
        assert!(super::requested(None), "unset: on");
        for value in ["auto", "1", "on", " TRUE ", "yes"] {
            assert!(super::requested(Some(value)), "{value}");
        }
        for value in ["0", "off", " false ", "OFF", "no", " No "] {
            assert!(!super::requested(Some(value)), "{value}");
        }
    }

    #[test]
    fn direct_switch_follows_its_variable() {
        let asked = std::env::var("LARP_HEAP_DIRECT").ok();
        assert_eq!(super::wanted(), super::requested(asked.as_deref()));
    }

    #[test]
    fn no_upload_heaps_falls_back_to_the_copy_queue() {
        assert!(!mapped_heap_allowed(false));
        assert!(mapped_heap_allowed(true));
    }

    #[test]
    fn post_cut_window_and_epoch_wait() {
        use std::sync::atomic::Ordering::Relaxed;
        // P0: CUT past EXECUTED reads as post-cut until the execute fires.
        // (Kept in one test so no other test can interleave on the globals.)
        let cut = super::CUT.load(Relaxed).max(super::EXECUTED.load(Relaxed)) + 1;
        super::cut_locked(cut);
        assert!(super::post_cut(), "a cut without an execute must read as post-cut");
        super::executed(cut);
        assert!(!super::post_cut(), "the execute must close the window");
        // P2: the shared epoch carries an in-flight write past a cut: the
        // cut's waited epoch is the entered one, and its wait blocks until
        // the bytes land. (This is the exact pattern `objdirect::written`
        // and `heapfeed::cut` use.)
        let epoch = super::writing(1);
        let waited = super::cut_locked(super::CUT.load(Relaxed) + 1);
        assert_eq!(waited, epoch);
        std::thread::scope(|s| {
            let waiter = s.spawn(|| super::wait_written(waited));
            std::thread::sleep(std::time::Duration::from_millis(20));
            assert!(!waiter.is_finished(), "the cut must wait for the entered write's bytes");
            super::written(epoch, 1);
            waiter.join().unwrap();
        });
        // Leave no trace: close the second cut's window again.
        super::executed(super::CUT.load(Relaxed));
        assert!(!super::post_cut());
    }
}
