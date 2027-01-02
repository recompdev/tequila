//! A store of converted textures on the disk: GDeflate payloads the card unpacks by itself, kept from one run to the next under a cap.
//!
//! `LARP_PC_GDEFLATE_GB` chooses how much: unset, `0` or `off` is no store (no file, no thread); a number of GiB (8, 16, 32) is a store that
//! drops what was not used for the longest; `all`, `full` or 190 and more is everything there is, without a cap.
//!
//! * [`journal`]: the file that says what is where, in records that each carry their own checksum.
//! * [`manifest`]: the same in memory, sorted by key. [`Reader::find`] is for the render thread: no file, no lock that is waited for.
//! * [`disk`]: payloads in segments that are only ever appended to, eviction, and moving what is left in a segment so that its file can go.
//!
//! One thread writes; everything else hands it payloads ([`Store::put`]) and never waits. What is put, evicted and moved keeps the folder under
//! the cap at every moment, dead bytes and the journal included. Evicted payloads leave the disk while the game runs: a whole segment goes at
//! once when nothing in it is named any more, otherwise its rest is moved first. (Windows gives a file's room back when the last read of it
//! that is under way ends.) [`compact`] and [`verify`] are for before play.
//!
//! A crash costs at most what was not flushed. See [`disk`] for the order that makes this so.
//!
//! After EngineHook's `enginehook-cache` (a sorted manifest beside the payloads, compaction by moving them, a commit after the flush) and
//! EngineHook-Revamped's on-demand store (a cap in GiB, free room that is left alone); see `ATTRIBUTION.md`. Nothing fills it yet.
// The converter and the texture files that will use it come in changes of their own.
#![allow(dead_code)]

mod disk;
mod journal;
mod manifest;
#[cfg(test)]
mod tests;

use std::io;
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use disk::Disk;
use manifest::{Shared, Slot};
#[allow(unused_imports)]
pub(crate) use manifest::{Fault, Found, Key, Reader};

const ASKS: &str = "LARP_PC_GDEFLATE_GB";
const GIB: u64 = 1 << 30;
/// What converting every texture of the title takes, about: who allows that much wants all of it.
const EVERYTHING: u64 = 190;
/// Payloads waiting for the writer, at most.
const QUEUE: u64 = 256 << 20;
/// What is written and flushed together, at most.
const BATCH: u64 = 64 << 20;
/// How long the writer waits to coalesce incoming puts into one sealed immutable segment.
const COALESCE: Duration = Duration::from_secs(2);
/// How often the order of use is written down while the game runs.
const USE_EVERY: Duration = Duration::from_secs(300);

/// How much is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    /// At most so many bytes, everything in the folder counted.
    Bounded(u64),
    Full,
}

impl Mode {
    pub(crate) fn asked() -> Self {
        let Some(said) = std::env::var_os(ASKS) else { return Self::Off };
        let said = said.to_string_lossy();
        Self::from_text(&said).unwrap_or_else(|| {
            tracing::warn!("{ASKS}={said}: neither a whole number of GiB nor `all`; there is no GDeflate store");
            Self::Off
        })
    }

    fn from_text(said: &str) -> Option<Self> {
        let said = said.trim();
        if said.is_empty() || said.eq_ignore_ascii_case("off") {
            return Some(Self::Off);
        }
        if said.eq_ignore_ascii_case("all") || said.eq_ignore_ascii_case("full") {
            return Some(Self::Full);
        }
        Some(match said.parse::<u64>().ok()? {
            0 => Self::Off,
            EVERYTHING.. => Self::Full,
            gib => Self::Bounded(gib * GIB),
        })
    }
}

/// The sizes a store works with.
#[derive(Clone, Copy)]
struct Limits {
    /// `u64::MAX`: none.
    cap: u64,
    /// A segment's length, and the largest payload.
    segment: u64,
    /// Room on the drive that puts leave to others.
    keep_free: u64,
    free: fn(&Path) -> Option<u64>,
    /// Give back a retired segment held open by the loader's file cache.
    release_file: fn(&Path) -> bool,
    /// Seal each segment on flush so published segments are never reopened for write.
    seal_on_commit: bool,
}

impl Limits {
    fn of(mode: Mode) -> Option<Self> {
        let cap = match mode {
            Mode::Off => return None,
            Mode::Bounded(cap) => cap,
            Mode::Full => u64::MAX,
        };
        // Small enough that one beside the others takes little of the cap, large enough that the whole title is some hundred files.
        let segment = (cap / 32).clamp(256 << 10, 256 << 20) & !(journal::PAGE - 1);
        Some(Self { cap, segment, keep_free: 4 * GIB, free: free_space, release_file: super::gdeflate_loader::release_file, seal_on_commit: false })
    }
}

pub(super) fn free_space(dir: &Path) -> Option<u64> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let mut free = 0;
    // SAFETY: the name ends in a zero and the number outlives the call.
    unsafe { GetDiskFreeSpaceExW(&windows::core::HSTRING::from(dir), Some(&mut free), None, None) }.ok().map(|()| free)
}

/// What the store holds and did since it was opened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Stats {
    pub entries: u64,
    /// Bytes of payloads, in whole pages.
    pub live: u64,
    /// Bytes of all files, and the most there were at any moment.
    pub on_disk: u64,
    pub peak: u64,
    pub written: u64,
    pub refused: u64,
    pub evicted: u64,
    /// Bytes moved to give dead ones back.
    pub moved: u64,
    /// Records and payloads whose checksum did not fit, and records whose payload was not there.
    pub damaged: u64,
    pub lost: u64,
}

struct Put {
    key: Key,
    raw: u32,
    stored: Vec<u8>,
}

/// What the writer is told.
enum Msg {
    Put(Put),
    Damaged(Arc<Slot>),
    Flush(Sender<io::Result<()>>),
    Stop,
}

/// Why a payload was not taken. The caller goes on without it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// Nothing in it, or more than a segment holds.
    Size,
    /// The writer is behind: later, or after [`Store::flush`].
    Busy,
    Stopped,
}

/// The store while it is open. Dropping it writes what was put and ends its thread.
pub(crate) struct Store {
    shared: Arc<Shared>,
    largest: u64,
    cap: u64,
    writer: Option<JoinHandle<()>>,
}

impl Store {
    /// The store the player asked for, in `dir`. `None`: none was asked for.
    pub(crate) fn asked(dir: &Path) -> io::Result<Option<Self>> {
        Self::open(dir, Mode::asked())
    }

    /// Reads the journal: not for the render thread.
    pub(crate) fn open(dir: &Path, mode: Mode) -> io::Result<Option<Self>> {
        Limits::of(mode).map(|limits| Self::with(dir, limits)).transpose()
    }

    fn with(dir: &Path, mut limits: Limits) -> io::Result<Self> {
        limits.seal_on_commit = true;
        let (disk, hear) = Disk::open(dir, limits)?;
        let shared = disk.shared.clone();
        let batch = BATCH.min(limits.segment / 4);
        let writer = std::thread::Builder::new().name("gdeflate store".into()).spawn(move || write(disk, &hear, batch))?;
        Ok(Self { shared, largest: limits.segment, cap: limits.cap, writer: Some(writer) })
    }

    /// One for each thread that looks things up.
    pub(crate) fn reader(&self) -> Reader {
        Reader::new(self.shared.clone())
    }

    /// Hands a payload to the writer and returns at once. `raw` is its length unpacked. A reader finds it once it is on the disk. What is
    /// refused comes back.
    pub(crate) fn put(&self, key: Key, raw: u32, stored: Vec<u8>) -> Result<(), (Refused, Vec<u8>)> {
        let len = stored.len() as u64;
        if len == 0 || len > self.largest {
            return Err((Refused::Size, stored));
        }
        let before = self.shared.queued.fetch_add(len, Relaxed);
        if before > 0 && before + len > QUEUE {
            self.shared.queued.fetch_sub(len, Relaxed);
            return Err((Refused::Busy, stored));
        }
        self.shared.tell.send(Msg::Put(Put { key, raw, stored })).map_err(|e| {
            self.shared.queued.fetch_sub(len, Relaxed);
            let Msg::Put(put) = e.0 else { return (Refused::Stopped, Vec::new()) };
            (Refused::Stopped, put.stored)
        })
    }

    /// Back once everything put before is on the disk or was given up, and the order of use with it. An error is the last thing that failed
    /// since the last flush. Waits: not for the render thread.
    pub(crate) fn flush(&self) -> io::Result<()> {
        let (tell, hear) = channel();
        let gone = || io::Error::from(io::ErrorKind::BrokenPipe);
        self.shared.tell.send(Msg::Flush(tell)).map_err(|_| gone())?;
        hear.recv().map_err(|_| gone())?
    }

    /// How many more bytes fit before the store drops something for them, each payload counted by [`Store::takes`]. `None`: there is no cap. Right
    /// behind a [`Store::flush`] only. (As [`Disk::room`] counts, with an eighth of a segment over for what a commit needs for a moment.)
    pub(crate) fn room(&self) -> Option<u64> {
        let (stats, segment) = (self.stats(), self.largest);
        let taken = stats.on_disk + journal::room_of(stats.entries as usize) + segment + segment / 4;
        (self.cap != u64::MAX).then(|| self.cap.saturating_sub(taken))
    }

    /// What a payload of so many bytes takes of [`Store::room`]: whole pages, and its record twice.
    pub(crate) fn takes(bytes: usize) -> u64 {
        journal::pages(bytes as u64) + 2 * journal::RECORD as u64
    }

    pub(crate) fn stats(&self) -> Stats {
        *self.shared.stats.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        let _ = self.shared.tell.send(Msg::Stop);
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}

fn write(mut disk: Disk, hear: &Receiver<Msg>, batch: u64) {
    disk.settle();
    let mut saved = Instant::now();
    let mut next = None;
    let mut full = false;
    loop {
        let msg = match next.take() {
            Some(msg) => msg,
            None => match hear.recv_timeout(USE_EVERY) {
                Ok(msg) => msg,
                Err(RecvTimeoutError::Timeout) => {
                    save_use(&mut disk, &mut saved);
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => break,
            },
        };
        match msg {
            Msg::Put(put) => {
                let mut bytes = put.stored.len() as u64;
                let mut puts = vec![put];
                let deadline = Instant::now() + COALESCE;
                // Coalesce puts up to `batch` or `COALESCE` so immutable segments stay large,
                // while committing immediately on Flush, Stop, or Damaged.
                while next.is_none() && bytes < batch {
                    let Some(wait) = deadline.checked_duration_since(Instant::now()) else { break };
                    match hear.recv_timeout(wait) {
                        Ok(Msg::Put(put)) if bytes + put.stored.len() as u64 <= batch => {
                            bytes += put.stored.len() as u64;
                            puts.push(put);
                        }
                        Ok(other) => next = Some(other),
                        Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
                    }
                }
                disk.commit(puts);
                disk.shared.queued.fetch_sub(bytes, Relaxed);
                if let Some(e) = &disk.failed {
                    if matches!(e.kind(), io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded) && !std::mem::replace(&mut full, true) {
                        tracing::warn!(refused = disk.stats.refused, keeps_free_mib = disk.keeps_free() >> 20, "GDeflate store: nothing more is written for now: {e}");
                    } else {
                        tracing::debug!("GDeflate store: {e}");
                    }
                }
                if saved.elapsed() > USE_EVERY {
                    save_use(&mut disk, &mut saved);
                }
            }
            Msg::Damaged(slot) => disk.drop_damaged(&slot),
            Msg::Flush(tell) => {
                save_use(&mut disk, &mut saved);
                let _ = tell.send(disk.failed.take().map_or(Ok(()), Err));
            }
            Msg::Stop => break,
        }
    }
    save_use(&mut disk, &mut saved);
}

fn save_use(disk: &mut Disk, saved: &mut Instant) {
    *saved = Instant::now();
    if let Err(e) = disk.save_use() {
        tracing::warn!("GDeflate store: the order of use was not written: {e}");
    }
    disk.publish();
}

/// Gives the dead bytes of the store in `dir` back. Answers the bytes that left the disk and the bytes moved for it. Before play: nobody else
/// may have the store open.
pub(crate) fn compact(dir: &Path, mode: Mode) -> io::Result<(u64, u64)> {
    let Some(limits) = Limits::of(mode) else { return Ok((0, 0)) };
    let (mut disk, _hear) = Disk::open(dir, limits)?;
    disk.settle();
    let (_, moved) = disk.compact()?;
    // With what the open cut off and removed.
    Ok((disk.found.saturating_sub(disk.stats.on_disk), moved))
}

/// Reads the whole store in `dir` and drops what is damaged. Answers how many payloads that were. Before play, as [`compact`].
pub(crate) fn verify(dir: &Path, mode: Mode) -> io::Result<u64> {
    let Some(limits) = Limits::of(mode) else { return Ok(0) };
    let (mut disk, _hear) = Disk::open(dir, limits)?;
    Ok(disk.verify())
}
