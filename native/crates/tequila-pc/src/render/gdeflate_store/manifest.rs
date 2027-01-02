//! The manifest in memory: every payload's place, sorted by key, and how readers see it while the writer changes it.
//!
//! A [`Manifest`] never changes once it is handed out. The writer makes a new one of a large sorted table, which is shared, and a short sorted
//! list of what changed since. A [`Reader`] keeps the one it saw last and looks at one counter to know of a newer one; it never waits for the
//! writer, never reads or writes a file and never frees a table (the writer keeps old ones until no reader has them).

use std::fs::File;
use std::io;
use std::os::windows::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{
    AtomicBool, AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use super::{Msg, Stats};

/// What a payload is the content of. Another converter or layout of the payload takes another `layout_version`: nothing old is ever served.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Key {
    pub archive_hash: u64,
    pub entry_id: u64,
    pub mip_mask: u32,
    pub layout_version: u32,
}

/// One data file. It can be gone while somebody still has a place in it.
pub(super) struct Segment {
    pub id: u64,
    pub path: PathBuf,
    file: RwLock<Option<Arc<File>>>,
}

impl Segment {
    pub fn new(id: u64, path: PathBuf, file: File) -> Self {
        Self { id, path, file: RwLock::new(Some(Arc::new(file))) }
    }

    pub fn file(&self) -> Option<Arc<File>> {
        self.file.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Lets go of the file, so that removing it gives its room back. Reads under way keep it until they are done.
    pub fn close(&self) {
        self.file.write().unwrap_or_else(PoisonError::into_inner).take();
    }
}

/// One payload's place.
pub(super) struct Slot {
    pub key: Key,
    pub segment: Arc<Segment>,
    pub offset: u64,
    pub stored: u32,
    pub raw: u32,
    pub sum: [u8; 32],
    /// The store's clock when it was asked for last.
    pub used: AtomicU64,
}

impl Slot {
    /// Reads the payload into `out` and compares it with its BLAKE3. After an error `out` is empty.
    pub fn read(&self, out: &mut Vec<u8>) -> Result<(), Fault> {
        out.clear();
        let file = self.segment.file().ok_or(Fault::Gone)?;
        out.resize(self.stored as usize, 0);
        let result = match read_at(&file, out, self.offset) {
            Ok(()) if *blake3::hash(out).as_bytes() == self.sum => Ok(()),
            Ok(()) => Err(Fault::Damaged),
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Err(Fault::Damaged),
            Err(e) => Err(Fault::Io(e)),
        };
        if result.is_err() {
            out.clear();
        }
        result
    }
}

fn read_at(file: &File, mut out: &mut [u8], mut at: u64) -> io::Result<()> {
    while !out.is_empty() {
        match file.seek_read(out, at) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                out = &mut out[n..];
                at += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

pub(super) type Table = Vec<(Key, Arc<Slot>)>;

#[derive(Default)]
pub(super) struct Manifest {
    pub base: Arc<Table>,
    /// What changed since `base`, sorted; `None`: gone.
    pub recent: Vec<(Key, Option<Arc<Slot>>)>,
}

impl Manifest {
    fn find(&self, key: &Key) -> Option<&Arc<Slot>> {
        if let Ok(at) = self.recent.binary_search_by(|(k, _)| k.cmp(key)) {
            return self.recent[at].1.as_ref();
        }
        self.base.binary_search_by(|(k, _)| k.cmp(key)).ok().map(|at| &self.base[at].1)
    }
}

/// What the writer and the readers have in common.
pub(super) struct Shared {
    /// Counts the manifests handed out.
    version: AtomicU64,
    current: Mutex<Arc<Manifest>>,
    /// Ticks with every find and put: the order of use.
    pub clock: AtomicU64,
    /// Something was found since the order of use was last written down.
    pub touched: AtomicBool,
    /// Bytes handed to [`super::Store::put`] and not written yet.
    pub queued: AtomicU64,
    pub tell: Sender<Msg>,
    pub stats: Mutex<Stats>,
}

impl Shared {
    pub fn new(tell: Sender<Msg>, clock: u64) -> Self {
        Self {
            version: AtomicU64::new(0),
            current: Mutex::default(),
            clock: AtomicU64::new(clock),
            touched: AtomicBool::new(false),
            queued: AtomicU64::new(0),
            tell,
            stats: Mutex::default(),
        }
    }

    pub fn tick(&self) -> u64 {
        self.clock.fetch_add(1, Relaxed) + 1
    }

    /// Hands out `manifest` and answers the one before it.
    pub fn publish(&self, manifest: Arc<Manifest>) -> Arc<Manifest> {
        let before = std::mem::replace(&mut *self.current.lock().unwrap_or_else(PoisonError::into_inner), manifest);
        self.version.fetch_add(1, Release);
        before
    }

    /// As if the writer was handing a manifest out.
    #[cfg(test)]
    pub fn hold(&self) -> std::sync::MutexGuard<'_, Arc<Manifest>> {
        self.current.lock().unwrap()
    }
}

/// Looks payloads up: one for each thread that does.
pub(crate) struct Reader {
    shared: Arc<Shared>,
    manifest: Arc<Manifest>,
    seen: u64,
}

impl Reader {
    pub(super) fn new(shared: Arc<Shared>) -> Self {
        let seen = shared.version.load(Acquire);
        let manifest = shared.current.lock().unwrap_or_else(PoisonError::into_inner).clone();
        Self { shared, manifest, seen }
    }

    /// Where the payload of `key` is. No file is touched and nobody is waited for: for the render thread.
    pub(crate) fn find(&mut self, key: &Key) -> Option<Found> {
        let version = self.shared.version.load(Acquire);
        // Not to be had: the writer is handing out another one this instant, and the one from before does once more.
        if version != self.seen && let Ok(current) = self.shared.current.try_lock() {
            self.manifest = current.clone();
            self.seen = version;
        }
        let slot = self.manifest.find(key)?.clone();
        slot.used.store(self.shared.tick(), Relaxed);
        if !self.shared.touched.load(Relaxed) {
            self.shared.touched.store(true, Relaxed);
        }
        Some(Found { slot, shared: self.shared.clone() })
    }

    /// Reads and BLAKE3-verifies the payload at `(path, offset, stored)`, reporting damage to the writer on mismatch.
    /// Used only on the worker fallback path after a DirectStorage read fails.
    pub(crate) fn read_place(&mut self, path: &Path, offset: u64, stored: u32) -> Option<Vec<u8>> {
        let version = self.shared.version.load(Acquire);
        if version != self.seen && let Ok(current) = self.shared.current.try_lock() {
            self.manifest = current.clone();
            self.seen = version;
        }
        let matches = |slot: &Arc<Slot>| slot.segment.path == path && slot.offset == offset && slot.stored == stored;
        let slot = self
            .manifest
            .recent
            .iter()
            .filter_map(|(_, slot)| slot.as_ref())
            .find(|slot| matches(slot))
            .or_else(|| self.manifest.base.iter().map(|(_, slot)| slot).find(|slot| matches(slot)))?
            .clone();
        let found = Found { slot, shared: self.shared.clone() };
        let mut out = Vec::with_capacity(stored as usize);
        found.read(&mut out).ok()?;
        Some(out)
    }
}

/// Why a payload that was found cannot be had. The caller reads the title's own file instead.
#[derive(Debug)]
pub(crate) enum Fault {
    /// It was evicted or moved since it was found.
    Gone,
    /// Its bytes are not those that were put. The store drops it.
    Damaged,
    Io(io::Error),
}

/// A payload's place.
pub(crate) struct Found {
    slot: Arc<Slot>,
    shared: Arc<Shared>,
}

impl Found {
    pub(crate) fn stored_len(&self) -> u32 {
        self.slot.stored
    }

    pub(crate) fn raw_len(&self) -> u32 {
        self.slot.raw
    }

    /// The file and the offset in it, for a reader of its own such as DirectStorage. It can be gone by the time it is opened, and nothing read
    /// that way is compared with its checksum ([`super::verify`] does that before play).
    pub(crate) fn place(&self) -> (&Path, u64) {
        (&self.slot.segment.path, self.slot.offset)
    }

    /// Reads the payload into `out` and checks it: bytes that are not those that were put are never given out. Not for the render thread.
    pub(crate) fn read(&self, out: &mut Vec<u8>) -> Result<(), Fault> {
        let result = self.slot.read(out);
        if matches!(result, Err(Fault::Damaged)) {
            // Nobody listens once the store is closed; whoever reads it in the next run finds the same.
            let _ = self.shared.tell.send(Msg::Damaged(self.slot.clone()));
        }
        result
    }
}
