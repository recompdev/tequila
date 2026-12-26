//! Reads from the game's files, done by threads of ours (docs/PC_SYSTEM.md, "Files").
//!
//! The console had a piece of hardware that read, unpacked and put in place what the engine asked for. Here a few threads do: each takes the next
//! read, has it from Windows, unpacks it into its place and says that it has landed. What is urgent goes first, but not at the cost of everything
//! else ([`Lanes`]).

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::Instant;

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
        loop {
            let left = self.reads.load(SeqCst);
            if left == 0 {
                return;
            }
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
    number: u64,
    lane: usize,
}

impl Underway {
    /// (The renderer is asked at once where it goes: what a texture is read into is known by its address only until all of it is there.)
    pub(super) fn new(read: Read, left: Arc<Left>) -> Underway {
        Underway { landing: landing(read.to, read.bytes as usize), read, left, since: Instant::now(), number: 0, lane: URGENT }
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

/// The reads nobody has begun yet, by how urgent they are. Each kind pays for what it takes, the more urgent ones less, and the one that has paid
/// least is next.
///
/// What is urgent is done in the order it came in: the engine reads its textures into a ring of sixteen places and gives them back in that order. It
/// asks only for the oldest of those. So when it asks for something else, it waits for that, and what it asked for first goes before the oldest,
/// [`Lanes::BEFORE`] times in a row at the most. (From Tequila's `crates/larp-hle/src/modules/dstorage.rs`, GPL-3.0-or-later, which has it from VODKA
/// v0.9.1. `LARP_DSTORAGE_BARRIER_PRIO=0`: only in the order.)
struct Lanes {
    waiting: [VecDeque<Underway>; 3],
    paid: [u64; 3],
    /// How often in a row something went before the oldest; nothing: it never does.
    before: Option<u32>,
}

impl Default for Lanes {
    fn default() -> Lanes {
        Lanes { waiting: Default::default(), paid: [0; 3], before: Some(0) }
    }
}

impl Lanes {
    const PRICE: [u64; 3] = [1, 4, 16];
    const BEFORE: u32 = 3;

    fn add(&mut self, lane: usize, reads: impl Iterator<Item = Underway>) {
        // (One that had nothing to do cannot save up for later.)
        if self.waiting[lane].is_empty()
            && let Some(least) = (0..3).filter(|&other| !self.waiting[other].is_empty()).map(|other| self.paid[other]).min()
        {
            self.paid[lane] = self.paid[lane].max(least);
        }
        self.waiting[lane].extend(reads.map(|read| Underway { lane, ..read }));
    }

    /// Which of the urgent ones goes before the oldest.
    fn awaited(&self) -> Option<usize> {
        if ASKED.load(Relaxed) == 0 || self.before.is_none_or(|n| n >= Self::BEFORE) {
            return None;
        }
        let waiting = &self.waiting[URGENT];
        let oldest = &waiting.front()?.left;
        let others = waiting.iter().enumerate().filter(|(_, one)| !Arc::ptr_eq(&one.left, oldest));
        let asked = others.filter_map(|(i, one)| Some((one.left.asked.load(Relaxed), i)).filter(|&(asked, _)| asked != 0));
        asked.min().map(|(_, i)| i)
    }

    fn next(&mut self) -> Option<Underway> {
        let lane = (0..3).filter(|&lane| !self.waiting[lane].is_empty()).min_by_key(|&lane| self.paid[lane])?;
        let first = if lane == URGENT { self.awaited() } else { None };
        if lane == URGENT {
            self.before = self.before.map(|n| if first.is_some() { n + 1 } else { 0 });
        }
        let next = self.waiting[lane].remove(first.unwrap_or(0))?;
        self.paid[lane] += next.cost() * Self::PRICE[lane];
        Some(next)
    }

    /// What comes behind this one, as far as anyone knows by now.
    fn behind(&self, lane: usize) -> Option<Read> {
        self.waiting[lane].front().map(|next| next.read)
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
    /// What only one read in many has needed goes again.
    fn tidy(&mut self) {
        const KEPT: usize = 16 << 20;
        for buffer in [&mut self.packed, &mut self.other] {
            if buffer.capacity() > KEPT {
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
        if buffer.try_reserve(bytes - buffer.len()).is_err() {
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

impl Reads {
    fn new(store: Option<Store>) -> Reads {
        let tables = Tables::builtin().inspect_err(|why| tracing::error!("files: no packed texture can be read: {why:?}")).ok();
        Reads {
            lanes: Mutex::new(Lanes { before: ordered(std::env::var("LARP_DSTORAGE_BARRIER_PRIO").ok().as_deref()), ..Default::default() }),
            more: Condvar::new(),
            places: Mutex::default(),
            numbers: AtomicU64::new(1),
            store,
            warm: Warm::asked(),
            tables,
            counts: Counts::default(),
        }
    }

    /// Begins with these, when their turn comes.
    fn start(&self, lane: usize, mut reads: Vec<Underway>) {
        let first = self.numbers.fetch_add(reads.len() as u64, Relaxed);
        {
            let mut places = lock(&self.places);
            for (underway, number) in reads.iter_mut().zip(first..) {
                underway.number = number;
                if matches!(underway.landing, Landing::There) {
                    places.add(underway.read.to, number, underway.read.bytes as usize);
                }
            }
        }
        let n = reads.len();
        lock(&self.lanes).add(lane, reads.into_iter());
        if n == 1 { self.more.notify_one() } else { self.more.notify_all() }
    }

    /// What each thread does; the first ones are lifted ([`shield`]).
    fn work(&self, reader: usize) {
        let large = crate::engine::placement::frame_threads() > 16;
        let shielded = shield::on(std::env::var("LARP_DSTORAGE_SHIELD").ok().as_deref(), large);
        if reader == 0 {
            tracing::info!("files: the threads that read for a waiting frame are {}", if shielded { "lifted" } else { "lifted only for what is late" });
        }
        let mut room = Room::default();
        loop {
            let (next, behind) = {
                let mut lanes = lock(&self.lanes);
                loop {
                    if let Some(next) = lanes.next() {
                        let behind = lanes.behind(next.lane);
                        break (next, behind);
                    }
                    lanes = self.more.wait(lanes).unwrap_or_else(|e| e.into_inner());
                }
            };
            crate::engine::placement::behind(true);
            let waited = next.since.elapsed();
            self.counts.waited.fetch_max(waited.as_micros() as u64, Relaxed);
            let texture = matches!(next.landing, Landing::Texture(..));
            let raised = shield::raise(shield::lift(shielded, large, reader, next.lane != SOMETIME, texture, waited));
            super::quiet::next(next.lane != SOMETIME, texture);
            self.finish(next, &mut room, behind);
            drop(raised);
        }
    }

    /// Does a read, and says so. Meanwhile the disk can look for what comes behind it.
    fn finish(&self, underway: Underway, room: &mut Room, behind: Option<Read>) {
        let Underway { read, landing, left, number, .. } = underway;
        if let Some(read) = behind {
            self.soon(&read);
        }
        let there = matches!(landing, Landing::There);
        let ok = !matches!(landing, Landing::Across) && self.do_it(&read, room);
        self.counts.reads.fetch_add(1, Relaxed);
        if !ok {
            self.counts.failed.fetch_add(1, Relaxed);
        }
        landed(landing, read.bytes as usize, ok);
        if there {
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

    /// Whether the bytes are in their place. If not, there are noughts.
    fn do_it(&self, read: &Read, room: &mut Room) -> bool {
        if read.bytes == 0 {
            return true;
        }
        if read.to == 0 {
            said(read, "there is no place for it");
            return false;
        }
        // SAFETY: the place is the engine's for this read, or the renderer's, which has as many bytes; nobody else touches it until it has landed.
        let out = unsafe { std::slice::from_raw_parts_mut(read.to as *mut u8, read.bytes as usize) };
        let mut why = String::new();
        // (Damaged bytes are read once more.)
        for _ in 0..2 {
            let done = self.unpacked(read, out, room);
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
                    why = wrong;
                    break;
                }
            }
        }
        said(read, &why);
        out.fill(0);
        false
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
    fn unpacked(&self, read: &Read, out: &mut [u8], room: &mut Room) -> Result<usize, Wrong> {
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
        let n = match read.packing {
            Packing::Blocks(format) => {
                let tables = self.tables.as_ref().ok_or("there are no tables for it")?;
                bcpack::decode(format, packed, out, tables).map(|()| out.len()).map_err(|e| format!("a packed texture: {e:?}"))
            }
            _ => {
                if unpacker.is_none() {
                    *unpacker = larp_deflate::Decompressor::new();
                }
                let unpacker = unpacker.as_mut().ok_or("no memory to unpack it")?;
                // (What is kept is unpacked beside its place: the card's memory is slow to read.)
                match stream.and_then(|key| Some((key, Warm::room_uninit(out.len())?))) {
                    Some((key, mut there)) => {
                        let res = unpacker.zlib_uninit(packed, &mut there.spare_capacity_mut()[..out.len()]);
                        res.map_err(|e| format!("a packed stream: {e:?}")).map(|n| {
                            // SAFETY: libdeflate verified the stream and initialized the first `n` bytes.
                            unsafe { there.set_len(n) };
                            out[..n].copy_from_slice(&there);
                            self.warm.put(key, there);
                            n
                        })
                    }
                    None => unpacker.zlib(packed, out).map_err(|e| format!("a packed stream: {e:?}")),
                }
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
    let mine = if all.len() <= ALONE { all.split_off(0) } else { Vec::new() };
    if !all.is_empty() {
        left.ask();
        start(URGENT, all);
    }
    for read in mine {
        ROOM.with_borrow_mut(|room| reads().finish(read, room, None));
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
    let waiting: usize = lock(&reads.lanes).waiting.iter().map(VecDeque::len).sum();
    format!(
        "files: {} reads, {:.1} MiB to {:.1} MiB, {} textures as they were kept, {}; {} ms reading, {} ms unpacking, {} ms the longest wait, {waiting} waiting, {} tried again, {} failed; {}",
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
    )
}

/// Starts the threads.
pub(super) fn install(threads: usize, store: Option<Store>) -> Result<(), String> {
    if READS.set(Reads::new(store)).is_err() {
        return Err("the threads that read are there already".into());
    }
    for i in 0..threads.max(1) {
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
