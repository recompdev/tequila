//! Reads from the game's files, done by threads of ours (docs/PC_SYSTEM.md, "Files").
//!
//! The console had a piece of hardware that read, unpacked and put in place what the engine asked for. Here a few threads do: each takes the next
//! read, has it from Windows, unpacks it into its place and says that it has landed. What is urgent goes first, but not at the cost of everything
//! else ([`Lanes`]).
//!
//! What is damaged in memory is taken from the drive ([`Reads::from_drive`]): from Darner 6c3248b9 (GPL-3.0-or-later).

use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use larp_formats::bcpack::{self, Tables};
use windows_sys::Win32::System::Threading::{INFINITE, WaitOnAddress, WakeByAddressAll};

use super::files::File;
use super::shield;
use super::store::{Key, Store};
use super::warm::{self, Warm};
use crate::render::{Landing, landed, landing};

/// What was done to a file's bytes, and has to be undone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Packing {
    None,
    /// zlib.
    Stream,
    /// A texture of the format BC1…BC7, by that number, packed the console's own way.
    Blocks(u8),
}

/// Where a read has its bytes from.
#[derive(Clone, Copy)]
pub(super) enum Source {
    /// This file, from this byte on.
    File(&'static File, u64),
    /// Memory of the engine's.
    Memory(usize),
}

/// One read: so many bytes, unpacked to so many, to an address.
#[derive(Clone, Copy)]
pub(super) struct Read {
    pub(super) from: Source,
    pub(super) stored: u32,
    pub(super) packing: Packing,
    pub(super) to: usize,
    pub(super) bytes: u32,
}

/// File metadata only. The actual request may have finished and the engine
/// may already be reusing its destination by the time the hint is consumed.
struct Hint {
    file: &'static File,
    at: u64,
    stored: u32,
    bytes: u32,
    packing: Packing,
    since: Instant,
}

impl Hint {
    const LIMIT: usize = 8;
    const FRESH: Duration = Duration::from_millis(2);

    fn for_read(read: Read, since: Instant) -> Option<Self> {
        let Source::File(file, at) = read.from else { return None };
        (read.bytes != 0 && read.stored != 0 && read.to != 0)
            .then_some(Self { file, at, stored: read.stored, bytes: read.bytes, packing: read.packing, since })
    }

    fn fresh(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.since) < Self::FRESH
    }
}

/// How many reads somebody waits for are still on their way.
#[derive(Default)]
pub(super) struct Left {
    reads: AtomicU32,
    /// How many of them did not work.
    failed: AtomicU32,
    /// Somebody has asked whether they are all there while they were not: who asked first has the lowest number.
    asked: AtomicU64,
}

/// How many of those there are now.
static ASKED: AtomicU32 = AtomicU32::new(0);

impl Left {
    pub(super) fn none(&self) -> bool {
        self.reads.load(SeqCst) == 0
    }

    pub(super) fn add(&self, reads: usize) {
        self.reads.fetch_add(reads as u32, SeqCst);
    }

    /// Somebody would go on if they were all there.
    pub(super) fn ask(&self) {
        static NUMBERS: AtomicU64 = AtomicU64::new(1);
        if self.asked.load(Relaxed) != 0 || self.none() {
            return;
        }
        if self.asked.compare_exchange(0, NUMBERS.fetch_add(1, Relaxed), SeqCst, SeqCst).is_ok() {
            ASKED.fetch_add(1, SeqCst);
            if self.none() {
                self.answered();
            }
        }
    }

    fn answered(&self) {
        if self.asked.swap(0, SeqCst) != 0 {
            ASKED.fetch_sub(1, SeqCst);
        }
    }

    fn one_less(&self, ok: bool) {
        if !ok {
            self.failed.fetch_add(1, SeqCst);
        }
        if self.reads.fetch_sub(1, SeqCst) == 1 {
            self.answered();
            // SAFETY: an address nobody writes through here.
            unsafe { WakeByAddressAll(self.reads.as_ptr().cast()) };
        }
    }

    /// Until there are none.
    pub(super) fn wait(&self) {
        let mut began = None;
        loop {
            let left = self.reads.load(SeqCst);
            if left == 0 {
                if let Some(since) = began && let Some(reads) = READS.get() {
                    reads.counts.blocked.fetch_max(Instant::now().duration_since(since).as_micros() as u64, Relaxed);
                }
                return;
            }
            began.get_or_insert_with(Instant::now);
            // SAFETY: both hold four bytes; it returns when they differ, or somebody says that they do.
            unsafe { WaitOnAddress(self.reads.as_ptr().cast(), (&raw const left).cast(), 4, INFINITE) };
        }
    }
}

/// A read on its way.
pub(super) struct Underway {
    read: Read,
    landing: Landing,
    left: Arc<Left>,
    since: Instant,
    queued: Instant,
    /// Number of consecutive pieces of this submission remaining, including this one.
    run: usize,
    number: u64,
    lane: usize,
}

impl Underway {
    /// (The renderer is asked at once where it goes: what a texture is read into is known by its address only until all of it is there.)
    pub(super) fn new(read: Read, left: Arc<Left>) -> Underway {
        let landing = landing(read.to, read.bytes as usize);
        let since = Instant::now();
        Underway { landing, read, left, since, queued: since, run: 1, number: 0, lane: URGENT }
    }

    /// What it takes of the threads' time, more or less.
    fn cost(&self) -> u64 {
        (16 << 10) + u64::from(self.read.stored.max(self.read.bytes))
    }
}

/// How urgent a read is: what plays next, what the player is about to see, the rest.
pub(super) const URGENT: usize = 0;
pub(super) const SOON: usize = 1;
pub(super) const SOMETIME: usize = 2;

/// Keep the caller's allocation. A barrier can overtake thousands of pieces without
/// moving any of them under the lanes lock. The time belongs to the whole submission.
struct Batch {
    queued: Instant,
    pieces: std::vec::IntoIter<Underway>,
}

enum Queue {
    Flat(VecDeque<Underway>),
    Batches(VecDeque<Batch>),
}

impl Queue {
    fn is_empty(&self) -> bool {
        match self {
            Self::Flat(q) => q.is_empty(),
            Self::Batches(q) => q.is_empty(),
        }
    }

    fn len(&self) -> usize {
        match self {
            Self::Flat(q) => q.len(),
            Self::Batches(q) => q.iter().map(|b| b.pieces.len()).sum(),
        }
    }

    /// The head and the distance to the next candidate in this representation.
    fn head(&self, i: usize) -> Option<(&Underway, usize)> {
        match self {
            Self::Flat(q) => q.get(i).map(|one| (one, one.run)),
            Self::Batches(q) => Some((q.get(i)?.pieces.as_slice().first()?, 1)),
        }
    }

    fn take(&mut self, lane: usize, i: usize) -> Option<Underway> {
        match self {
            Self::Flat(q) => q.remove(i),
            Self::Batches(q) => {
                let batch = q.get_mut(i)?;
                let mut next = batch.pieces.next()?;
                next.queued = batch.queued;
                next.lane = lane;
                if batch.pieces.len() == 0 {
                    q.remove(i);
                }
                Some(next)
            }
        }
    }
}

/// The reads nobody has begun yet, by how urgent they are. Each kind pays for what it takes, the more urgent ones less, and the one that has paid
/// least is next.
///
/// What is urgent is done in the order it came in: the engine reads its textures into a ring of sixteen places and gives them back in that order. It
/// asks only for the oldest of those. So when it asks for something else, it waits for that, and what it asked for first goes before the oldest,
/// [`Lanes::BEFORE`] times in a row at the most. (From Tequila's `crates/larp-hle/src/modules/dstorage.rs`, GPL-3.0-or-later, which has it from VODKA
/// v0.9.1. `LARP_DSTORAGE_BARRIER_PRIO=0`: only in the order.)
struct Lanes {
    waiting: [Queue; 3],
    paid: [u64; 3],
    /// How often in a row something went before the oldest; nothing: it never does.
    before: Option<u32>,
    rebase: bool,
    /// Limit for lower lanes together, or just SOMETIME during pressure on rollback.
    most: Option<usize>,
    active: [usize; 3],
    /// Keep the last slot available even before the first urgent submission.
    reserve: bool,
    /// When something more urgent came last.
    pressed: Option<Instant>,
}

impl Default for Lanes {
    fn default() -> Lanes {
        Lanes {
            waiting: std::array::from_fn(|_| Queue::Flat(VecDeque::new())),
            paid: [0; 3], before: Some(0), rebase: true, most: None, active: [0; 3], reserve: false, pressed: None,
        }
    }
}

impl Lanes {
    const PRICE: [u64; 3] = [1, 4, 16];
    const BEFORE: u32 = 3;
    /// So long after the last of the more urgent reads one thread stays free for the next.
    const PRESSED: Duration = Duration::from_millis(250);

    fn new(opt: bool, group: bool) -> Self {
        let mut lanes = Self { reserve: opt, ..Self::default() };
        if opt && group {
            lanes.waiting = std::array::from_fn(|_| Queue::Batches(VecDeque::new()));
        }
        lanes
    }

    #[cfg(test)]
    fn add(&mut self, lane: usize, reads: impl Iterator<Item = Underway>) {
        self.submit(lane, reads.collect());
    }

    fn submit(&mut self, lane: usize, reads: Vec<Underway>) {
        // (One that had nothing to do cannot save up for later.)
        if self.waiting[lane].is_empty() {
            if let Some(least) = (0..3).filter(|&other| !self.waiting[other].is_empty()).map(|other| self.paid[other]).min() {
                self.paid[lane] = self.paid[lane].max(least);
            } else if self.rebase {
                // A lane that ran alone in the previous burst must not owe the next one
                // its entire cost. Otherwise background work can outrank a new urgent burst.
                self.paid = [0; 3];
                self.before = self.before.map(|_| 0);
            }
        }
        let queued = Instant::now();
        if lane != SOMETIME {
            self.pressed = Some(queued);
        }
        match &mut self.waiting[lane] {
            Queue::Flat(q) => q.extend(reads.into_iter().map(|read| Underway { lane, queued, ..read })),
            Queue::Batches(q) => {
                // Both stream hand-in and synchronous reads submit one Left. Also
                // accept mixed submissions, with one barrier candidate per run.
                let mut pieces = reads.into_iter();
                if lane == URGENT {
                    while let Some(head) = pieces.as_slice().first()
                        && head.run < pieces.len()
                    {
                        let run = head.run;
                        let part = pieces.by_ref().take(run).collect::<Vec<_>>();
                        q.push_back(Batch { queued, pieces: part.into_iter() });
                    }
                }
                if pieces.len() != 0 {
                    q.push_back(Batch { queued, pieces });
                }
            }
        }
    }

    /// Which of the urgent ones goes before the oldest.
    fn awaited(&self) -> Option<usize> {
        if ASKED.load(Relaxed) == 0 || self.before.is_none_or(|n| n >= Self::BEFORE) {
            return None;
        }
        let waiting = &self.waiting[URGENT];
        let oldest = &waiting.head(0)?.0.left;
        // Only a run's head can win (same Left, earliest index). Removing it leaves
        // every other piece's suffix length valid, even for a barrier overtaking FIFO.
        let mut best = (u64::MAX, usize::MAX);
        let mut i = 0;
        while let Some((one, step)) = waiting.head(i) {
            if !Arc::ptr_eq(&one.left, oldest) {
                let asked = one.left.asked.load(Relaxed);
                if asked != 0 {
                    best = best.min((asked, i));
                }
            }
            i += step;
        }
        (best.1 != usize::MAX).then_some(best.1)
    }

    /// The reserved slot follows the work, not a particular thread. Any sleeper
    /// can accept a single urgent read woken by notify_one.
    fn may(&self, lane: usize) -> bool {
        let Some(most) = self.most else { return true };
        if self.reserve {
            return lane == URGENT || self.active[SOON] + self.active[SOMETIME] < most;
        }
        lane != SOMETIME || self.active[SOMETIME] < most || self.pressed.is_none_or(|at| at.elapsed() >= Self::PRESSED)
    }

    /// A thread is through with what it took from this lane.
    fn over(&mut self, lane: usize) {
        self.active[lane] -= 1;
    }

    /// Somebody who sleeps could do something: he may have found only what he was not to begin.
    fn spare(&self) -> bool {
        self.most.is_some()
            && (!self.waiting[SOMETIME].is_empty() && self.may(SOMETIME)
                || self.reserve && !self.waiting[SOON].is_empty() && self.may(SOON))
    }

    fn next(&mut self) -> Option<Underway> {
        // Never make the first urgent reader repay old debt. The other readers
        // still use the weighted prices so a steady urgent stream cannot starve I/O.
        let lane = if self.reserve && self.most.is_some() && self.active[URGENT] == 0 && !self.waiting[URGENT].is_empty() {
            URGENT
        } else {
            (0..3).filter(|&lane| !self.waiting[lane].is_empty() && self.may(lane)).min_by_key(|&lane| self.paid[lane])?
        };
        let first = if lane == URGENT { self.awaited() } else { None };
        if lane == URGENT {
            self.before = self.before.map(|n| if first.is_some() { n + 1 } else { 0 });
        }
        let next = self.waiting[lane].take(lane, first.unwrap_or(0))?;
        self.paid[lane] += next.cost() * Self::PRICE[lane];
        self.active[lane] += 1;
        Some(next)
    }

    /// What comes behind this one, as far as anyone knows by now.
    fn behind(&self, lane: usize, guard: bool) -> Option<Read> {
        if guard && self.waiting[..lane].iter().any(|q| !q.is_empty()) {
            return None;
        }
        self.waiting[lane].head(0).map(|(next, _)| next.read)
    }
}

fn group(reads: &mut [Underway]) {
    for run in reads.chunk_by_mut(|a, b| Arc::ptr_eq(&a.left, &b.left)) {
        for (i, piece) in run.iter_mut().rev().enumerate() {
            piece.run = i + 1;
        }
    }
}

/// The bytes something is being read into, for whoever wants to give that memory to somebody else.
#[derive(Default)]
struct Places {
    /// By where they begin (and by the read's number: there may be two), up to [`Places::SHORT`] bytes of them.
    short: BTreeMap<(usize, u64), usize>,
    long: Vec<(usize, u64, usize)>,
}

impl Places {
    const SHORT: usize = 1 << 20;

    fn add(&mut self, at: usize, number: u64, bytes: usize) {
        if bytes <= Self::SHORT {
            self.short.insert((at, number), bytes);
        } else {
            self.long.push((at, number, bytes));
        }
    }

    fn remove(&mut self, at: usize, number: u64) {
        if self.short.remove(&(at, number)).is_none() {
            self.long.retain(|&(_, other, _)| other != number);
        }
    }

    fn any_in(&self, at: usize, bytes: usize) -> bool {
        let end = at.saturating_add(bytes);
        let meets = |from: usize, bytes: usize| from < end && from.saturating_add(bytes) > at;
        let first = at.saturating_sub(Self::SHORT);
        self.short.range((first, 0)..(end, 0)).any(|(&(from, _), &bytes)| meets(from, bytes)) || self.long.iter().any(|&(from, _, bytes)| meets(from, bytes))
    }
}

/// What has been done since the last time somebody asked.
#[derive(Default)]
struct Counts {
    reads: AtomicU64,
    stored: AtomicU64,
    bytes: AtomicU64,
    kept: AtomicU64,
    reading: AtomicU64,
    unpacking: AtomicU64,
    /// The longest a read has waited for its turn, in microseconds.
    waited: AtomicU64,
    started: [AtomicU64; 3],
    queue_us: [AtomicU64; 3],
    blocked: AtomicU64,
    prefetch_us: AtomicU64,
    hints_sent: AtomicU64,
    hints_full: AtomicU64,
    hints_stale: AtomicU64,
    hints_kept: AtomicU64,
    hints_cached: AtomicU64,
    hints_cold: AtomicU64,
    hints_skipped: AtomicU64,
    hint_worker_us: AtomicU64,
    inline: AtomicU64,
    inline_us: AtomicU64,
    to_decode_us: AtomicU64,
    zlib_us: AtomicU64,
    bcpack_us: AtomicU64,
    failed: AtomicU64,
}

/// The threads and what they have to do.
struct Reads {
    lanes: Mutex<Lanes>,
    more: Condvar,
    places: Mutex<Places>,
    numbers: AtomicU64,
    store: Option<Store>,
    warm: Warm,
    tables: Option<Tables>,
    counts: Counts,
    opt: bool,
    group: bool,
    lazy_places: bool,
    guard: bool,
    async_hints: bool,
    hints: OnceLock<SyncSender<Hint>>,
    unpin: bool,
    shield: ReaderShield,
}

static READS: OnceLock<Reads> = OnceLock::new();

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|e| e.into_inner())
}

/// What a thread keeps for its reads.
#[derive(Default)]
struct Room {
    packed: Vec<u8>,
    other: Vec<u8>,
    unpacker: Option<larp_deflate::Decompressor>,
}

impl Room {
    const KEPT: usize = 16 << 20;

    /// What only one read in many has needed goes again.
    fn tidy(&mut self) {
        for buffer in [&mut self.packed, &mut self.other] {
            if buffer.capacity() > Self::KEPT {
                *buffer = Vec::new();
            }
        }
    }
}

/// What is wrong with a read.
enum Wrong {
    /// Its bytes are not to be had.
    Gone(String),
    /// They make no sense.
    Damaged(String),
}

impl<T: Into<String>> From<T> for Wrong {
    fn from(why: T) -> Wrong {
        Wrong::Damaged(why.into())
    }
}

/// The first so many bytes of a buffer, which grows for them. Where the PC has no memory left for that, `free` gives back what can be done without, and
/// it is tried once more; none: there is none then either. (From Tequila's `crates/larp-hle/src/modules/dstorage.rs`, GPL-3.0-or-later.)
fn part(buffer: &mut Vec<u8>, bytes: usize, free: impl FnOnce()) -> Option<&mut [u8]> {
    if buffer.len() < bytes {
        // Doubling a 9 MiB buffer for a 10 MiB read would make tidy discard it immediately.
        // Keep geometric growth up to the limit and ask only for the bytes needed above it.
        let room = if bytes > buffer.capacity() && buffer.capacity() > Room::KEPT / 2 && pool_opt() {
            buffer.try_reserve_exact(bytes.max(Room::KEPT) - buffer.len())
        } else {
            buffer.try_reserve(bytes - buffer.len())
        };
        if room.is_err() {
            *buffer = Vec::new();
            free();
            buffer.try_reserve_exact(bytes).ok()?;
        }
        buffer.resize(bytes, 0);
    }
    Some(&mut buffer[..bytes])
}

/// What [`Lanes::before`] begins with, as the player says.
fn ordered(asked: Option<&str>) -> Option<u32> {
    let off = asked.is_some_and(|v| ["0", "off", "false", "no"].iter().any(|w| v.trim().eq_ignore_ascii_case(w)));
    (!off).then_some(0)
}

pub(super) fn enabled(name: &str) -> bool {
    shield::on(std::env::var(name).ok().as_deref(), true)
}

pub(super) fn dstorage_opt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| enabled("LARP_PC_DSTORAGE_OPT"))
}

pub(super) fn queue_metrics() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_PC_QUEUE_METRICS").is_ok_and(|v| v.trim() == "1"))
}

pub(super) fn pool_opt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| enabled("LARP_PC_STREAM_POOL_OPT"))
}

/// Size the automatic pool using the whole process, including CPUs outside the frame mask.
/// On hybrids where the game's workers share the slower E-cores (`shared_behind`), cap the
/// automatic pool to 2 so streaming bursts do not saturate the E-cores and starve frame prep.
/// LARP_PC_READ_WORKERS=0 keeps Native's base pool. An explicit size still wins.
fn workers(base: usize, logical: usize, scale: bool, shared_behind: bool, asked: Option<&str>) -> usize {
    match asked.and_then(|v| v.trim().parse::<usize>().ok()) {
        Some(0) => return base.max(1),
        Some(n) => return n.min(16),
        None => {}
    }
    let floor = match logical {
        20.. => 8,
        16.. if scale => 6,
        12.. if scale => 5,
        _ => 1,
    };
    let count = base.max(floor);
    let count = if scale && logical != 0 { count.min((logical / 2).max(1)) } else { count };
    if shared_behind { count.min(2) } else { count }
}

/// How many of the threads may do what is wanted sometime while the rest keeps coming. (With fewer than three, one is too many to go without.)
/// `LARP_PC_FILES_OPT2=0`: all of them.
fn background(workers: usize, on: bool) -> Option<usize> {
    (on && workers >= 3).then(|| workers - 1)
}

#[derive(Clone, Copy)]
enum ReaderShield {
    Late { large: bool },
    UrgentMips,
    Full,
}

impl ReaderShield {
    fn new(logical: usize, frame_threads: usize, scale: bool, shared_behind: bool, asked: Option<&str>) -> Self {
        let large = frame_threads > 16 && !shared_behind;
        if shield::on(asked, large) {
            Self::Full
        } else if scale && logical >= 12 && shield::on(asked, true) {
            // On a smaller frame mask, lift just reader zero for urgent textures.
            Self::UrgentMips
        } else {
            Self::Late { large }
        }
    }

    fn lift(self, reader: usize, urgent: bool, texture: bool, waited: Duration) -> shield::Lift {
        let (on, large) = match self {
            Self::Late { large } => (false, large),
            Self::UrgentMips => (reader == 0 && urgent && texture, false),
            Self::Full => (true, true),
        };
        // Lift::Most requests HIGHEST. Keep every reader at or below ABOVE_NORMAL.
        match shield::lift(on, large, reader, urgent, texture, waited) {
            shield::Lift::No => shield::Lift::No,
            shield::Lift::Step | shield::Lift::Most => shield::Lift::Step,
        }
    }
}

impl Reads {
    fn new(store: Option<Store>, shield: ReaderShield) -> Reads {
        let tables = Tables::builtin().inspect_err(|why| tracing::error!("files: no packed texture can be read: {why:?}")).ok();
        let opt = dstorage_opt();
        let group = enabled("LARP_PC_READ_BATCH");
        Reads {
            lanes: Mutex::new(Lanes {
                before: ordered(std::env::var("LARP_DSTORAGE_BARRIER_PRIO").ok().as_deref()),
                rebase: enabled("LARP_PC_READ_REBASE"),
                ..Lanes::new(opt, group)
            }),
            more: Condvar::new(),
            places: Mutex::default(),
            numbers: AtomicU64::new(1),
            store,
            warm: Warm::asked(),
            tables,
            counts: Counts::default(),
            opt,
            group,
            lazy_places: enabled("LARP_PC_READ_PLACES"),
            guard: enabled("LARP_PC_PREFETCH_GUARD"),
            async_hints: std::env::var("LARP_PC_NATIVE_FAST").is_ok_and(|v| v.trim() == "1"),
            hints: OnceLock::new(),
            unpin: shield::on(std::env::var("LARP_PC_READ_UNPIN").ok().as_deref(), false),
            shield,
        }
    }

    /// Begins with these, when their turn comes.
    fn start(&self, lane: usize, mut reads: Vec<Underway>) {
        if self.group && lane == URGENT {
            group(&mut reads);
        }
        let first = self.numbers.fetch_add(reads.len() as u64, Relaxed);
        {
            // Texture-only batches never use the pool's destination index. Publish all
            // other destinations under one guard before making any reads runnable.
            let mut places = (!self.lazy_places).then(|| lock(&self.places));
            for (underway, number) in reads.iter_mut().zip(first..) {
                if matches!(underway.landing, Landing::There) {
                    underway.number = number;
                    places.get_or_insert_with(|| lock(&self.places)).add(underway.read.to, number, underway.read.bytes as usize);
                }
            }
        }
        let n = reads.len();
        lock(&self.lanes).submit(lane, reads);
        if n == 1 { self.more.notify_one() } else { self.more.notify_all() }
    }

    /// What each thread does; the first ones are lifted ([`shield`]).
    fn work(&self, reader: usize) {
        let mut room = Room::default();
        let mut done = None;
        let mut raised = None;
        loop {
            let (next, behind, spare) = {
                // Carry a step only across an uncontended handoff. Never sleep
                // or wait for a producer at elevated priority.
                let mut lanes = if raised.is_some() {
                    self.lanes.try_lock().unwrap_or_else(|_| {
                        drop(raised.take());
                        lock(&self.lanes)
                    })
                } else {
                    lock(&self.lanes)
                };
                if let Some(lane) = done.take() {
                    lanes.over(lane);
                }
                loop {
                    if let Some(next) = lanes.next() {
                        let behind = lanes.behind(next.lane, self.guard);
                        break (next, behind, lanes.spare());
                    }
                    if raised.is_some() {
                        // Demotion may deschedule us immediately. Release the lock
                        // first, then recheck the predicate to avoid a lost wake.
                        drop(lanes);
                        drop(raised.take());
                        lanes = lock(&self.lanes);
                        continue;
                    }
                    lanes = self.more.wait(lanes).unwrap_or_else(|e| e.into_inner());
                }
            };
            done = Some(next.lane);
            if spare {
                self.more.notify_one();
            }
            let now = Instant::now();
            let waited = now.duration_since(next.since);
            self.counts.started[next.lane].fetch_add(1, Relaxed);
            let queued = now.duration_since(next.queued);
            self.counts.queue_us[next.lane].fetch_max(queued.as_micros() as u64, Relaxed);
            self.counts.waited.fetch_max(waited.as_micros() as u64, Relaxed);
            let texture = matches!(next.landing, Landing::Texture(..));
            let urgent = next.lane != SOMETIME;
            let critical = next.left.asked.load(Relaxed) != 0 || shield::late(urgent, waited) || urgent && texture;
            let carry = self.opt && next.lane == URGENT;
            if !carry {
                drop(raised.take());
            }
            crate::engine::placement::behind(!(self.unpin && critical && reader < shield::READERS));
            shield::adjust(&mut raised, self.shield.lift(reader, urgent, texture, waited));
            super::quiet::next(urgent, texture);
            // Do not spend another millisecond hinting the next file while an
            // urgent burst is already backing up. Use queue age, not assembly time.
            let delayed = carry && queued >= Duration::from_millis(1);
            self.finish(next, &mut room, behind.filter(|_| !self.guard || !(critical || delayed)));
            if !carry {
                drop(raised.take());
            }
        }
    }

    /// Does a read, and says so. Meanwhile the disk can look for what comes behind it.
    fn finish(&self, underway: Underway, room: &mut Room, behind: Option<Read>) {
        let Underway { read, landing, left, number, queued, .. } = underway;
        if let Some(read) = behind {
            let began = Instant::now();
            if self.async_hints {
                if let Some(tx) = self.hints.get() && let Some(hint) = Hint::for_read(read, began) {
                    // This is a hint for another request. A full queue must
                    // never block the current read or lead to a sync fallback.
                    let sent = tx.try_send(hint).is_ok();
                    if queue_metrics() {
                        let count = if sent { &self.counts.hints_sent } else { &self.counts.hints_full };
                        count.fetch_add(1, Relaxed);
                    }
                }
            } else {
                self.soon(&read);
            }
            self.counts.prefetch_us.fetch_max(began.elapsed().as_micros() as u64, Relaxed);
        }
        let there = matches!(landing, Landing::There);
        let ok = !matches!(landing, Landing::Across) && self.do_it(&read, room, queued);
        self.counts.reads.fetch_add(1, Relaxed);
        if !ok {
            self.counts.failed.fetch_add(1, Relaxed);
        }
        landed(landing, read.bytes as usize, ok);
        // Inline reads (number zero) were never registered.
        if there && (number != 0 || !self.lazy_places) {
            lock(&self.places).remove(read.to, number);
        }
        left.one_less(ok);
    }

    fn soon(&self, read: &Read) {
        let Source::File(file, at) = read.from else { return };
        // (Of what was kept the file's own bytes are not read.)
        let kept = match (read.packing, &self.store) {
            (Packing::Blocks(format), Some(store)) => store.has(&Key::new(file, at, read.stored, read.bytes, format)),
            (Packing::Stream, _) => self.streamed(read).is_some_and(|key| self.warm.has(&key)),
            _ => false,
        };
        if !kept && read.bytes != 0 && read.to != 0 {
            file.soon(at, read.stored.into());
        }
    }

    /// Only the hint worker checks the store, takes views or calls Windows in
    /// this mode. It is not a producer of real reads and owns no landing slot.
    fn hint(&self, hint: Hint) {
        let metrics = queue_metrics();
        let count = |counter: &AtomicU64| {
            if metrics {
                counter.fetch_add(1, Relaxed);
            }
        };
        let began = Instant::now();
        if !hint.fresh(began) {
            count(&self.counts.hints_stale);
            return;
        }
        let key = |format| Key::new(hint.file, hint.at, hint.stored, hint.bytes, format);
        let kept = match (hint.packing, &self.store) {
            (Packing::Blocks(format), Some(store)) => store.has(&key(format)),
            (Packing::Stream, _) if self.warm.takes(hint.bytes as usize) => self.warm.has(&warm::Key::File(key(0))),
            _ => false,
        };
        if kept {
            count(&self.counts.hints_kept);
        } else if !hint.fresh(Instant::now()) {
            count(&self.counts.hints_stale);
        } else {
            count(match hint.file.soon_if_open(hint.at, u64::from(hint.stored)) {
                Some(true) => &self.counts.hints_cached,
                Some(false) => &self.counts.hints_cold,
                None => &self.counts.hints_skipped,
            });
        }
        if metrics {
            self.counts.hint_worker_us.fetch_max(began.elapsed().as_micros() as u64, Relaxed);
        }
    }

    /// Whether the bytes are in their place. If not, there are noughts.
    fn do_it(&self, read: &Read, room: &mut Room, queued: Instant) -> bool {
        if read.bytes == 0 {
            return true;
        }
        if read.to == 0 {
            said(read, "there is no place for it");
            return false;
        }
        // SAFETY: the place is the engine's for this read, or the renderer's, which has as many bytes; nobody else touches it until it has landed.
        let out = unsafe { std::slice::from_raw_parts_mut(read.to as *mut u8, read.bytes as usize) };
        // A live plugin's replacement must win over cached data and must
        // never be persisted as the contents of the compressed source.
        if read.packing == Packing::Stream && super::storage::supply(read, out) {
            self.counts.bytes.fetch_add(u64::from(read.bytes), Relaxed);
            return true;
        }
        let (mut why, mut damaged) = (String::new(), true);
        // (Damaged bytes are read once more.)
        for _ in 0..2 {
            let done = self.unpacked(read, out, room, queued);
            room.tidy();
            match done {
                Ok(n) => {
                    out[n..].fill(0);
                    self.counts.stored.fetch_add(u64::from(read.stored), Relaxed);
                    self.counts.bytes.fetch_add(n as u64, Relaxed);
                    return true;
                }
                Err(Wrong::Damaged(wrong)) => why = wrong,
                Err(Wrong::Gone(wrong)) => {
                    (why, damaged) = (wrong, false);
                    break;
                }
            }
        }
        // (What is not packed cannot be told to be damaged: it only does not fit.)
        if let (true, Source::File(file, at)) = (damaged && read.packing != Packing::None, read.from) {
            let done = self.from_drive(read, file, at, out, room, queued);
            room.tidy();
            match done {
                Ok(n) => {
                    out[n..].fill(0);
                    self.counts.stored.fetch_add(u64::from(read.stored), Relaxed);
                    self.counts.bytes.fetch_add(n as u64, Relaxed);
                    static SAID: AtomicU64 = AtomicU64::new(0);
                    if SAID.fetch_add(1, Relaxed) < 32 {
                        tracing::warn!(
                            "files: {} bytes of {} at {at:#x} are damaged in the PC's memory ({why}); on the drive they are as they should be, and were taken from there",
                            read.stored,
                            file.name
                        );
                    }
                    return true;
                }
                Err(Wrong::Damaged(wrong)) => why = format!("{why}; from the drive itself, too: {wrong}"),
                Err(Wrong::Gone(wrong)) => why = format!("{why}; from the drive itself: {wrong}"),
            }
        }
        said(read, &why);
        out.fill(0);
        false
    }

    /// The same with the bytes the drive has, past Windows' copy in memory, which may be what is damaged.
    fn from_drive(&self, read: &Read, file: &File, at: u64, out: &mut [u8], room: &mut Room, queued: Instant) -> Result<usize, Wrong> {
        let began = Instant::now();
        let bytes = shield::disk(|| file.from_drive(at, read.stored as usize)).map_err(|e| Wrong::Gone(e.to_string()))?;
        self.counts.reading.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
        self.unpacked(&Read { from: Source::Memory(bytes.as_ptr() as usize), ..*read }, out, room, queued)
    }

    /// How a stream's bytes are kept for a while ([`warm`]), if they are.
    fn streamed(&self, read: &Read) -> Option<warm::Key> {
        if read.packing != Packing::Stream || read.stored == 0 || !self.warm.takes(read.bytes as usize) {
            return None;
        }
        Some(match read.from {
            Source::File(file, at) => warm::Key::File(Key::new(file, at, read.stored, read.bytes, 0)),
            // SAFETY: the engine's memory, which has as many bytes until the read has landed.
            Source::Memory(at) => warm::Key::of_memory(unsafe { std::slice::from_raw_parts(at as *const u8, read.stored as usize) }, read.bytes),
        })
    }

    /// Fills `out` from its beginning on, and says how far.
    fn unpacked(&self, read: &Read, out: &mut [u8], room: &mut Room, queued: Instant) -> Result<usize, Wrong> {
        let stored = read.stored as usize;
        if read.packing == Packing::None {
            let out = out.get_mut(..stored).ok_or("it is longer than its place")?;
            self.have(read, out)?;
            return Ok(stored);
        }
        let stream = self.streamed(read);
        if let Some(n) = stream.as_ref().and_then(|key| self.warm.get(key, out)) {
            return Ok(n);
        }
        let Room { packed, other, unpacker } = room;
        let key = match (read.packing, read.from, &self.store) {
            (Packing::Blocks(format), Source::File(file, at), Some(store)) => {
                let key = Key::new(file, at, read.stored, read.bytes, format);
                let began = Instant::now();
                let n = store.get(&key, &file.name, out, other);
                self.counts.reading.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
                if let Some(n) = n {
                    self.counts.kept.fetch_add(1, Relaxed);
                    return Ok(n);
                }
                Some((store, key, file))
            }
            _ => None,
        };
        let packed = match read.from {
            // SAFETY: the engine's memory, which has as many bytes until the read has landed.
            Source::Memory(at) => unsafe { std::slice::from_raw_parts(at as *const u8, stored) },
            Source::File(..) => {
                let free = || {
                    *other = Vec::new();
                    self.warm.let_go();
                    if let Some(store) = &self.store {
                        store.let_go();
                    }
                };
                let packed = part(packed, stored, free).ok_or_else(|| Wrong::Gone("the PC has no memory left for it".into()))?;
                self.have(read, packed)?;
                &*packed
            }
        };
        let began = Instant::now();
        // The worker decodes in place, with no separate decompression queue. Distinguish
        // time to the decoder (submission, queue, prefetch and I/O) from the decoder itself.
        let decoding = || {
            let now = Instant::now();
            self.counts.to_decode_us.fetch_max(now.duration_since(queued).as_micros() as u64, Relaxed);
            now
        };
        let n = match read.packing {
            Packing::Blocks(format) => {
                let tables = self.tables.as_ref().ok_or("there are no tables for it")?;
                let since = decoding();
                let decoded = bcpack::decode(format, packed, out, tables);
                self.counts.bcpack_us.fetch_max(since.elapsed().as_micros() as u64, Relaxed);
                decoded.map(|()| out.len()).map_err(|e| format!("a packed texture: {e:?}"))
            }
            _ => {
                if unpacker.is_none() {
                    *unpacker = larp_deflate::Decompressor::new();
                }
                let unpacker = unpacker.as_mut().ok_or("no memory to unpack it")?;
                // (What is kept is unpacked beside its place: the card's memory is slow to read.)
                let mut room = stream.and_then(|key| Some((key, self.warm.room(&key, out.len())?)));
                let since = decoding();
                let decoded = match &mut room {
                    Some((_, there)) if self.warm.uninit => unpacker.zlib_uninit(packed, &mut there.spare_capacity_mut()[..out.len()]),
                    Some((_, there)) => unpacker.zlib(packed, there),
                    None => unpacker.zlib(packed, out),
                };
                self.counts.zlib_us.fetch_max(since.elapsed().as_micros() as u64, Relaxed);
                let n = decoded.map_err(|e| format!("a packed stream: {e:?}"))?;
                if let Some((key, mut there)) = room {
                    // SAFETY: only a successful libdeflate result guarantees that exactly
                    // this prefix is initialized. The rest is never copied or cached.
                    unsafe { there.set_len(n) };
                    out[..n].copy_from_slice(&there);
                    self.warm.put(key, there);
                }
                Ok(n)
            }
        }?;
        self.counts.unpacking.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
        if let Some((store, key, file)) = key {
            store.keep(key, &file.name, &out[..n]);
        }
        Ok(n)
    }

    /// The bytes as they are stored.
    fn have(&self, read: &Read, out: &mut [u8]) -> Result<(), Wrong> {
        match read.from {
            Source::File(file, at) => {
                let began = Instant::now();
                file.read(at, out).map_err(|e| Wrong::Gone(e.to_string()))?;
                self.counts.reading.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
            }
            // SAFETY: the engine's memory, which has as many bytes until the read has landed.
            Source::Memory(at) => out.copy_from_slice(unsafe { std::slice::from_raw_parts(at as *const u8, out.len()) }),
        }
        Ok(())
    }
}

/// A read went wrong.
fn said(read: &Read, why: &str) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if SAID.fetch_add(1, Relaxed) < 32 {
        let from = match read.from {
            Source::File(file, at) => format!("{} at {at:#x}", file.name),
            Source::Memory(at) => format!("memory at {at:#x}"),
        };
        tracing::error!("files: {} bytes of {from} ({:?}, {} unpacked) cannot be read: {why}", read.stored, read.packing, read.bytes);
    }
}

fn reads() -> &'static Reads {
    READS.get().expect("the threads are there before the game")
}

/// Begins with these, when their turn comes.
pub(super) fn start(lane: usize, all: Vec<Underway>) {
    reads().start(lane, all);
}

/// Does these, comes back when all of them are done, and says whether all of them worked.
pub(super) fn now(all: Vec<Read>) -> bool {
    thread_local! {
        static ROOM: std::cell::RefCell<Room> = std::cell::RefCell::default();
    }
    /// So many whoever asks does alone: the threads would not have woken up sooner.
    const ALONE: usize = 2;
    let left = Arc::new(Left::default());
    left.add(all.len());
    let mut all: Vec<Underway> = all.into_iter().map(|read| Underway::new(read, left.clone())).collect();
    let mine = if all.len() <= ALONE { std::mem::take(&mut all) } else { Vec::new() };
    if !all.is_empty() {
        left.ask();
        start(URGENT, all);
    }
    let inline = (!mine.is_empty() && queue_metrics()).then(Instant::now);
    for read in mine {
        ROOM.with_borrow_mut(|room| reads().finish(read, room, None));
    }
    if let Some(start) = inline {
        reads().counts.inline.fetch_add(1, Relaxed);
        reads().counts.inline_us.fetch_max(start.elapsed().as_micros() as u64, Relaxed);
    }
    left.wait();
    left.failed.load(SeqCst) == 0
}

/// Whether something is being read into these bytes.
pub(super) fn into(at: usize, bytes: usize) -> bool {
    READS.get().is_some_and(|reads| lock(&reads.places).any_in(at, bytes))
}

/// How it goes, for the log.
pub(super) fn line() -> String {
    let Some(reads) = READS.get() else { return "files: none yet".into() };
    let take = |count: &AtomicU64| count.swap(0, Relaxed);
    let (counts, mb) = (&reads.counts, |bytes: u64| bytes as f64 / (1 << 20) as f64);
    let waiting: usize = lock(&reads.lanes).waiting.iter().map(Queue::len).sum();
    let extra = if queue_metrics() {
        let [early, total, peak] = super::streams::take_waits();
        format!(
            " handoff_early={early} handoff_total_us={total} handoff_max_us={peak} inline_batches={} inline_max_us={} \
             hints_sent={} hints_full={} hints_stale={} hints_kept={} hints_cached={} hints_cold={} hints_skipped={} hint_worker_max_us={}",
            take(&counts.inline), take(&counts.inline_us), take(&counts.hints_sent), take(&counts.hints_full), take(&counts.hints_stale),
            take(&counts.hints_kept), take(&counts.hints_cached), take(&counts.hints_cold), take(&counts.hints_skipped), take(&counts.hint_worker_us)
        )
    } else {
        String::new()
    };
    format!(
        "files: {} reads, {:.1} MiB to {:.1} MiB, {} textures as they were kept, {}; {} ms reading, {} ms unpacking, {} ms the longest wait, {waiting} waiting, {} tried again, {} failed; {}; \
         urgent={} soon={} background={} urgent_queue_max_us={} soon_queue_max_us={} background_queue_max_us={} caller_wait_max_us={} \
         prefetch_max_us={} to_decode_max_us={} zlib_max_us={} bcpack_max_us={} {}{extra}",
        take(&counts.reads),
        mb(take(&counts.stored)),
        mb(take(&counts.bytes)),
        take(&counts.kept),
        reads.warm.line(),
        take(&counts.reading) / 1000,
        take(&counts.unpacking) / 1000,
        take(&counts.waited) / 1000,
        super::files::AGAIN.load(Relaxed),
        take(&counts.failed),
        reads.store.as_ref().map_or_else(|| "nothing is kept".into(), Store::line),
        take(&counts.started[URGENT]), take(&counts.started[SOON]), take(&counts.started[SOMETIME]),
        take(&counts.queue_us[URGENT]), take(&counts.queue_us[SOON]), take(&counts.queue_us[SOMETIME]),
        take(&counts.blocked), take(&counts.prefetch_us), take(&counts.to_decode_us), take(&counts.zlib_us), take(&counts.bcpack_us), shield::line(),
    )
}

/// Starts the threads.
pub(super) fn install(threads: usize, store: Option<Store>) -> Result<(), String> {
    let logical = std::thread::available_parallelism().map_or(0, usize::from);
    let frame_threads = crate::engine::placement::frame_threads();
    let shared_behind = crate::engine::placement::shared_behind();
    let scale = enabled("LARP_PC_READS_SCALE");
    let shield = ReaderShield::new(logical, frame_threads, scale, shared_behind, std::env::var("LARP_DSTORAGE_SHIELD").ok().as_deref());
    if READS.set(Reads::new(store, shield)).is_err() {
        return Err("the threads that read are there already".into());
    }
    let workers = workers(threads, logical, scale, shared_behind, std::env::var("LARP_PC_READ_WORKERS").ok().as_deref());
    let config = reads();
    if config.async_hints && super::ahead::on() {
        let (tx, rx) = sync_channel(Hint::LIMIT);
        let worker = std::thread::Builder::new().name("pc-read-hints".into()).spawn(move || {
            crate::engine::placement::behind(true);
            for hint in rx {
                config.hint(hint);
            }
        });
        match worker {
            Ok(_) => { let _ = config.hints.set(tx); }
            Err(error) => tracing::warn!(%error, "files: skipping prefetch hints because their worker could not start"),
        }
    }
    let background = background(workers, enabled("LARP_PC_FILES_OPT2"));
    lock(&config.lanes).most = background;
    tracing::info!(
        workers, logical, base = threads, frame_threads, shared_behind, scale, background, dstorage_opt = config.opt,
        async_hints = config.hints.get().is_some(),
        batch = config.group, rebase = lock(&config.lanes).rebase, lazy_places = config.lazy_places, prefetch_guard = config.guard, unpin = config.unpin,
        shield = !matches!(shield, ReaderShield::Late { .. }), "files: the threads that read for a waiting frame are {}",
        match shield {
            ReaderShield::Full => "lifted",
            ReaderShield::UrgentMips => "lifted for urgent textures on reader 0 or for late reads",
            ReaderShield::Late { .. } => "lifted only for what is late",
        }
    );
    for i in 0..workers {
        std::thread::Builder::new()
            .name(format!("pc-reads-{i}"))
            .spawn(move || reads().work(i))
            .map_err(|e| format!("a thread that reads files: {e}"))?;
    }
    if reads().store.is_some() {
        std::thread::Builder::new()
            .name("pc-kept".into())
            .spawn(|| reads().store.as_ref().map(Store::work))
            .map_err(|e| format!("the thread that keeps textures: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "reads_tests.rs"]
mod tests;

#[cfg(test)]
mod burst_tests {
    use super::*;

    #[test]
    fn growth_within_the_scratch_limit_survives_tidy() {
        let mut room = Room::default();
        let mib = 1 << 20;
        for bytes in [9 * mib, 10 * mib] {
            part(&mut room.packed, bytes, || panic!("unexpected allocation failure")).unwrap();
            room.tidy();
        }
        if pool_opt() {
            assert_eq!(room.packed.len(), 10 * mib);
            let at = room.packed.as_ptr();
            part(&mut room.packed, Room::KEPT, || panic!("already reserved")).unwrap();
            assert_eq!(room.packed.as_ptr(), at);
        }
        part(&mut room.packed, Room::KEPT + 1, || panic!("unexpected allocation failure")).unwrap();
        room.tidy();
        assert_eq!(room.packed.capacity(), 0);
    }

    fn piece(left: &Arc<Left>, number: u64) -> Underway {
        let read = Read { from: Source::Memory(0), stored: 0, packing: Packing::None, to: 0, bytes: 0 };
        Underway { number, ..Underway::new(read, left.clone()) }
    }

    #[test]
    fn both_inflate_paths_cache_only_verified_bytes_and_leave_the_tail_alone() {
        use super::super::files::tests::stream;
        let plain = vec![0x5a; 5000];
        let packed = stream(&plain);
        let mut reads = Reads::new(None, ReaderShield::Late { large: false });
        let mut room = Room::default();
        for uninit in [false, true] {
            reads.warm = Warm::new(1 << 20);
            reads.warm.uninit = uninit;
            let read = Read { from: Source::Memory(packed.as_ptr() as usize), stored: packed.len() as u32, packing: Packing::Stream, to: 0, bytes: 8192 };
            let mut out = [0xaa; 8192];
            let bad = Read { stored: read.stored - 1, ..read };
            assert!(reads.unpacked(&bad, &mut out, &mut room, Instant::now()).is_err());
            assert!(!reads.warm.has(&reads.streamed(&bad).unwrap()));
            assert_eq!(out, [0xaa; 8192]);
            for _ in 0..2 {
                out.fill(0xaa);
                assert_eq!(reads.unpacked(&read, &mut out, &mut room, Instant::now()).ok(), Some(plain.len()));
                assert_eq!(&out[..plain.len()], plain);
                assert!(out[plain.len()..].iter().all(|b| *b == 0xaa));
                assert!(reads.warm.has(&reads.streamed(&read).unwrap()));
            }
        }
    }

    #[test]
    fn automatic_reader_counts_and_rollback() {
        for (logical, base, scaled, previous) in [
            (8, 2, 2, 2), (12, 3, 5, 3), (15, 3, 5, 3), (16, 4, 6, 4), (19, 4, 6, 4), (20, 5, 8, 8), (24, 6, 8, 8),
        ] {
            assert_eq!(workers(base, logical, true, false, None), scaled);
            assert_eq!(workers(base, logical, false, false, None), previous);
        }
        assert_eq!(workers(4, 0, true, false, None), 4); // Unknown topology.
        assert_eq!(workers(2, 1, true, false, None), 1);
        for logical in 2..=64 {
            assert!(workers(16, logical, true, false, None) <= logical / 2);
        }
        // Hybrids whose game workers share E-cores cap automatic readers to 2.
        assert_eq!(workers(4, 16, true, true, None), 2);
        assert_eq!(workers(5, 20, true, true, None), 2);
        assert_eq!(workers(5, 20, false, true, None), 2);
        // Explicit overrides still win on shared-E-core hybrids.
        assert_eq!(workers(5, 20, true, true, Some("6")), 6);
        assert_eq!(workers(5, 20, true, true, Some("0")), 5);
    }

    #[test]
    fn explicit_reader_counts_win_with_or_without_scaling() {
        for scale in [true, false] {
            assert_eq!(workers(6, 64, scale, false, Some("0")), 6);
            assert_eq!(workers(4, 16, scale, false, Some(" 2 ")), 2);
            assert_eq!(workers(6, 32, scale, false, Some("500")), 16);
        }
        assert_eq!(workers(3, 12, true, false, Some("?")), 5);
    }

    #[test]
    fn urgent_textures_on_reader_zero_use_the_logical_cpu_count() {
        use shield::Lift::{No, Step};
        for (logical, frames) in [(8, 8), (11, 11), (12, 8), (12, 12), (16, 16), (20, 12), (24, 16)] {
            let shield = ReaderShield::new(logical, frames, true, false, None);
            let previous = ReaderShield::new(logical, frames, false, false, None);
            assert_eq!(shield.lift(0, true, true, Duration::ZERO), if logical >= 12 { Step } else { No });
            assert_eq!(ReaderShield::new(logical, frames, true, false, Some("off")).lift(0, true, true, Duration::ZERO), No);
            assert_eq!(previous.lift(0, true, true, Duration::ZERO), No);
            for policy in [shield, previous] {
                assert_eq!(policy.lift(1, true, true, Duration::ZERO), No);
                assert_eq!(policy.lift(0, true, false, Duration::ZERO), No);
                assert_eq!(policy.lift(0, false, true, Duration::ZERO), No);
                assert_eq!(policy.lift(0, true, false, Duration::from_millis(10)), Step);
                assert_eq!(policy.lift(0, false, false, Duration::from_millis(30)), Step);
            }
        }
        // A 20-thread 6P+8E hybrid with shared E-cores does not trigger Full shield automatically.
        let hybrid = ReaderShield::new(20, 20, true, true, None);
        assert_eq!(hybrid.lift(1, true, true, Duration::ZERO), No);
        assert_eq!(hybrid.lift(0, true, false, Duration::ZERO), No);
        assert_eq!(ReaderShield::new(20, 20, true, true, Some("1")).lift(1, false, true, Duration::ZERO), Step);
    }

    #[test]
    fn shield_overrides_and_large_frame_masks_never_request_highest() {
        use shield::Lift::{No, Step};
        for scale in [true, false] {
            let off = ReaderShield::new(24, 16, scale, false, Some("0"));
            assert_eq!(off.lift(0, true, true, Duration::ZERO), No);
            assert_eq!(off.lift(0, true, true, Duration::from_millis(10)), Step);
            let large_off = ReaderShield::new(24, 24, scale, false, Some("off"));
            assert_eq!(large_off.lift(1, true, true, Duration::ZERO), No);
            assert_eq!(large_off.lift(1, true, true, Duration::from_millis(10)), Step);
            for policy in [ReaderShield::new(8, 8, scale, false, Some("1")), ReaderShield::new(24, 24, scale, false, None)] {
                assert_eq!(policy.lift(0, true, true, Duration::ZERO), Step);
                assert_eq!(policy.lift(1, false, true, Duration::ZERO), Step);
                assert_eq!(policy.lift(2, true, true, Duration::from_secs(1)), No);
            }
        }
    }

    #[test]
    fn an_urgent_texture_lifts_the_reader_one_step_only_while_reading() {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_NORMAL};

        std::thread::spawn(|| {
            // SAFETY: query the calling thread's own priority.
            let priority = || unsafe { GetThreadPriority(GetCurrentThread()) };
            for policy in [ReaderShield::UrgentMips, ReaderShield::Full] {
                let raised = shield::raise(policy.lift(0, true, true, Duration::ZERO));
                assert_eq!(priority(), THREAD_PRIORITY_ABOVE_NORMAL);
                drop(raised);
                assert_eq!(priority(), THREAD_PRIORITY_NORMAL);
            }
        }).join().unwrap();
    }

    #[test]
    fn idle_debt_cannot_delay_the_next_turn() {
        let left = Arc::new(Left::default());
        for rebase in [false, true] {
            let mut lanes = Lanes { rebase, ..Default::default() };
            lanes.add(URGENT, (0..100).map(|i| piece(&left, i)));
            while lanes.next().is_some() {}
            lanes.add(SOMETIME, (0..10).map(|i| piece(&left, i)));
            lanes.add(URGENT, std::iter::once(piece(&left, 100)));
            assert!(lanes.behind(SOMETIME, true).is_none());
            assert!(lanes.behind(SOMETIME, false).is_some());
            assert_eq!(lanes.next().unwrap().lane, if rebase { URGENT } else { SOMETIME });
        }
    }

    /// While urgent reads keep coming one thread stays free for the next of them; else all of them do what is wanted sometime.
    #[test]
    fn background_reads_leave_a_thread_free_while_urgent_ones_come() {
        assert_eq!([1, 2, 3, 6].map(|n| background(n, true)), [None, None, Some(2), Some(5)]);
        assert_eq!(background(6, false), None);
        let left = Arc::new(Left::default());
        let lane = |lanes: &mut Lanes| lanes.next().map(|n| n.lane);
        let mut lanes = Lanes { most: Some(2), ..Default::default() };
        // Nothing urgent came yet, as while the game loads.
        lanes.add(SOMETIME, (0..12).map(|i| piece(&left, i)));
        for _ in 0..4 {
            assert_eq!(lane(&mut lanes), Some(SOMETIME));
            assert!(lanes.spare());
        }
        for urgent in [URGENT, SOON] {
            lanes.add(urgent, std::iter::once(piece(&left, 20)));
            assert!(!lanes.spare());
            assert_eq!(lane(&mut lanes), Some(urgent));
            assert_eq!(lane(&mut lanes), None);
            // The next one finds a thread.
            lanes.add(urgent, std::iter::once(piece(&left, 21)));
            assert_eq!(lane(&mut lanes), Some(urgent));
        }
        lanes.over(URGENT);
        assert_eq!((lane(&mut lanes), lanes.active[SOMETIME]), (None, 4));
        for _ in 0..3 {
            lanes.over(SOMETIME);
        }
        assert!(lanes.spare());
        assert_eq!((lane(&mut lanes), lanes.spare(), lane(&mut lanes)), (Some(SOMETIME), false, None));
        // None of the urgent ones for a while: whoever comes back wakes the one that sleeps.
        lanes.pressed = Instant::now().checked_sub(Lanes::PRESSED);
        assert!(lanes.spare());
        assert_eq!(lane(&mut lanes), Some(SOMETIME));
        // Without a limit nothing is held back or counted against anybody.
        let mut lanes = Lanes::default();
        lanes.add(SOMETIME, (0..4).map(|i| piece(&left, i)));
        lanes.add(URGENT, std::iter::once(piece(&left, 9)));
        assert_eq!(std::iter::from_fn(|| lane(&mut lanes)).count(), 5);
        assert!(!lanes.spare());
    }

    /// Threads that found nothing they may begin are not forgotten: all that is asked for lands, whatever comes in between.
    #[test]
    fn everything_lands_with_a_thread_kept_free() {
        let mut reads = Reads::new(None, ReaderShield::Late { large: false });
        reads.lanes.get_mut().unwrap().most = Some(2);
        let reads: &'static Reads = Box::leak(Box::new(reads));
        for i in 0..3 {
            std::thread::spawn(move || reads.work(i));
        }
        let from = vec![7u8; 64 << 10];
        for round in 0..200 {
            let mut out = vec![0u8; 24 * from.len()];
            let left = Arc::new(Left::default());
            left.add(24);
            for (n, to) in out.chunks_mut(from.len()).enumerate() {
                let bytes = from.len() as u32;
                let read = Read { from: Source::Memory(from.as_ptr() as usize), stored: bytes, packing: Packing::None, to: to.as_mut_ptr() as usize, bytes };
                let lane = if n % 8 == round % 8 { URGENT } else { SOMETIME };
                reads.start(lane, vec![Underway::new(read, left.clone())]);
            }
            left.wait();
            assert!(out.iter().all(|&b| b == 7), "round {round}");
        }
    }

    #[test]
    fn lower_lanes_cannot_occupy_the_last_reader_or_delay_a_new_burst() {
        let left = Arc::new(Left::default());
        for group in [true, false] {
            let mut lanes = Lanes { most: Some(2), ..Lanes::new(true, group) };
            lanes.add(SOMETIME, (0..4).map(|i| piece(&left, i)));
            lanes.add(SOON, (4..8).map(|i| piece(&left, i)));
            lanes.pressed = Instant::now().checked_sub(Lanes::PRESSED);
            assert_eq!(lanes.next().unwrap().lane, SOON);
            assert_eq!(lanes.next().unwrap().lane, SOMETIME);
            assert!(lanes.next().is_none() && !lanes.spare());
            lanes.add(URGENT, std::iter::once(piece(&left, 8)));
            assert_eq!(lanes.next().unwrap().number, 8);
            lanes.over(URGENT);
            lanes.over(SOON);
            assert!(lanes.spare());
            lanes.paid[URGENT] = 1 << 28;
            lanes.add(URGENT, (9..11).map(|i| piece(&left, i)));
            assert_eq!(lanes.next().unwrap().number, 9);
            // The second free worker still pays down the other lanes' debt.
            assert_eq!(lanes.next().unwrap().lane, SOON);
            assert_eq!(lanes.next().unwrap().number, 10);
            assert!(lanes.next().is_none());
        }
    }

    #[test]
    fn urgent_dispatch_keeps_the_original_buffer_and_counts_pieces() {
        let mut lanes = Lanes::new(true, true);
        let left = Arc::new(Left::default());
        let mut batch: Vec<_> = (0..128).map(|i| piece(&left, i)).collect();
        group(&mut batch);
        let original = batch.as_ptr();
        lanes.submit(URGENT, batch);
        let queue = &lanes.waiting[URGENT];
        assert_eq!(queue.len(), 128);
        assert!(std::ptr::eq(queue.head(0).unwrap().0, original));
        assert!(queue.head(1).is_none());
        let first = lanes.next().unwrap();
        assert_eq!(lanes.waiting[URGENT].len(), 127);
        for i in 1..128 {
            let next = lanes.next().unwrap();
            assert_eq!((next.queued, next.lane, next.number), (first.queued, URGENT, i));
        }
        assert!(lanes.next().is_none());
    }

    #[test]
    fn batch_heads_preserve_barrier_order_and_fifo_relief() {
        let lefts: Vec<_> = (0..5).map(|_| Arc::new(Left::default())).collect();
        let mut reference = Lanes::default();
        let mut grouped = Lanes::new(true, true);
        let mut batch = Vec::new();
        for (i, which) in [0, 1, 2, 0, 3, 4, 2].into_iter().enumerate() {
            for n in 0..64 {
                batch.push(piece(&lefts[which], (i * 64 + n) as u64));
                lefts[which].add(1);
            }
        }
        reference.add(URGENT, batch.iter().map(|u| piece(&u.left, u.number)));
        group(&mut batch);
        grouped.submit(URGENT, batch);
        for i in [3, 1, 0, 4] {
            lefts[i].ask();
        }
        while let Some(next) = reference.next() {
            assert_eq!(grouped.next().unwrap().number, next.number);
            next.left.one_less(true);
        }
        assert!(grouped.next().is_none());
        assert!(lefts.iter().all(|left| left.none()));
    }

    /// Isolate queue work from file I/O and decode. Ask for the middle submission
    /// in a full ring, the expensive case for removing pieces from a flat deque.
    #[test]
    #[ignore = "dispatch microbenchmark"]
    fn urgent_barrier_dispatch() {
        for opt in [false, true] {
            let mut times = Vec::new();
            for _ in 0..21 {
                let mut lanes = Lanes::new(opt, true);
                let mut batches = Vec::new();
                for i in 0..16 {
                    let left = Arc::new(Left::default());
                    left.add(128);
                    if i == 8 {
                        left.ask();
                    }
                    let mut batch: Vec<_> = (0..128).map(|n| piece(&left, i * 128 + n)).collect();
                    group(&mut batch);
                    batches.push(batch);
                }
                let start = Instant::now();
                for batch in batches {
                    lanes.submit(URGENT, batch);
                }
                let mut count = 0;
                while let Some(next) = lanes.next() {
                    std::hint::black_box(next.number);
                    next.left.one_less(true);
                    lanes.over(next.lane);
                    count += 1;
                }
                times.push(start.elapsed());
                assert_eq!(count, 2048);
            }
            times.sort_unstable();
            println!("batched={opt} 2048 pieces median={:?} p95={:?}", times[10], times[19]);
        }
    }

    /// Sixteen waves through a 12 MiB ring. With LARP_INFLATE_CACHE_MB=0 all 192 MiB
    /// go through file reads and zlib. With the cache on, later waves can hit it.
    #[test]
    fn camera_burst_lands_every_piece() {
        use super::super::files::tests::{Folder, stream, threads};

        threads();
        const PIECES: usize = 192;
        const BYTES: usize = 64 << 10;
        let folder = Folder::new("camera-burst");
        let mut file_bytes = Vec::new();
        for i in 0..PIECES {
            file_bytes.extend(stream(&vec![i as u8; BYTES]));
        }
        let stored = file_bytes.len() / PIECES;
        let file = folder.file("burst.bin", &file_bytes).file();
        drop(file_bytes);
        let mut out = vec![0u8; PIECES * BYTES];
        for wave in 0..16 {
            let mut lefts = Vec::new();
            out.fill(255);
            for (lane, chunk) in [SOMETIME, SOON, URGENT].into_iter().zip(out.chunks_mut(PIECES / 3 * BYTES)) {
                let left = Arc::new(Left::default());
                let batch: Vec<_> = chunk.chunks_mut(BYTES).enumerate().map(|(i, dst)| {
                    let index = ((SOMETIME - lane) * (PIECES / 3) + i + wave) % PIECES;
                    let read = Read {
                        from: Source::File(file, (index * stored) as u64), stored: stored as u32,
                        packing: Packing::Stream, to: dst.as_mut_ptr() as usize, bytes: BYTES as u32,
                    };
                    Underway::new(read, left.clone())
                }).collect();
                left.add(batch.len());
                start(lane, batch);
                lefts.push(left);
            }
            for left in lefts.iter().rev() {
                left.ask();
                left.wait();
            }
            assert!(lefts.iter().all(|left| left.failed.load(SeqCst) == 0));
            for (i, piece) in out.chunks(BYTES).enumerate() {
                assert!(piece == [((i + wave) % PIECES) as u8; BYTES], "wave {wave}, piece {i}");
            }
        }
        println!("{}", line());
    }
}
