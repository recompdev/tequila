//! The files of the store and the one that writes them: only the writer's thread, or a pass before play, has a [`Disk`].
//!
//! Order on the disk: payloads first, flushed; then the records that name them, flushed; then readers hear of them. A segment is removed only
//! after the records of what was moved out of it are on the disk. So at any moment the journal names whole payloads only, or ones whose file is
//! gone, which the next open leaves out.
//!
//! The cap counts everything in the folder: segments in whole pages and the journal. Puts stop one segment and an eighth short of it, and short
//! of the room for a second journal; that is what moving a segment's rest and writing the journal anew need for a moment.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, PoisonError};

use super::journal::{Op, PAGE, Record, Scan, image, pages, room_of, scan};
use super::manifest::{Key, Manifest, Segment, Shared, Slot, Table};
use super::{Limits, Msg, Put, Stats};

// The names carry the version: a store of another one is not read and not touched.
pub(super) const JOURNAL: &str = "gdeflate-v1.journal";
const FRESH: &str = "gdeflate-v1.journal.new";
const LOCK: &str = "gdeflate-v1.lock";

fn segment_name(id: u64) -> String {
    format!("gdeflate-v1-{id:06}.data")
}

pub(super) fn segment_id(name: &str) -> Option<u64> {
    name.strip_prefix("gdeflate-v1-")?.strip_suffix(".data")?.parse().ok()
}

/// Share mode allowing concurrent DirectStorage reads and background deletion/rename.
const SHARE_ALL: u32 = 1 | 2 | 4;

fn is_sharing_violation(e: &io::Error) -> bool {
    e.raw_os_error() == Some(32) || e.kind() == ErrorKind::PermissionDenied
}

struct Room {
    segment: Arc<Segment>,
    /// The file's length in whole pages, and what of it is named.
    len: u64,
    live: u64,
}

/// Where a test stops the writer as a crash would.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Crash {
    /// The payloads are written, the records are not.
    BeforeRecords,
    /// What was moved is recorded, the old segment is still there.
    BeforeRemoval,
}

pub(super) struct Disk {
    dir: PathBuf,
    limits: Limits,
    pub shared: Arc<Shared>,
    /// What all files took before the open cut and removed any.
    pub found: u64,
    /// None for a moment while another file takes its name, or after that failed.
    journal: Option<File>,
    journal_len: u64,
    rooms: BTreeMap<u64, Room>,
    /// When true (all live `Store` instances), published segments are sealed immediately on flush
    /// and never reopened for write so DirectStorage `OpenFile` (`FILE_SHARE_READ`) never hits a sharing violation.
    seal_on_commit: bool,
    /// The segment that is appended to. Nothing else is ever written to.
    active: Option<u64>,
    /// Open write handle for `active` during a commit; closed on `flush_data()` before `publish()`
    /// so DirectStorage `OpenFile` never hits a sharing violation on published segments.
    active_writer: Option<(u64, File)>,
    next: u64,
    live: BTreeMap<Key, Arc<Slot>>,
    live_bytes: u64,
    /// The bytes of all segments.
    held: u64,
    /// Files that would not go yet (another program has them open).
    stuck: Vec<(PathBuf, u64)>,
    base: Arc<Table>,
    changed: BTreeMap<Key, Option<Arc<Slot>>>,
    unpublished: bool,
    handed_out: Vec<Arc<Manifest>>,
    pub stats: Stats,
    /// The last failure nobody was told of yet.
    pub failed: Option<io::Error>,
    #[cfg(test)]
    pub crash: Option<Crash>,
    _lock: File,
}

fn write_at(file: &File, mut bytes: &[u8], mut at: u64) -> io::Result<()> {
    while !bytes.is_empty() {
        match file.seek_write(bytes, at) {
            Ok(0) => return Err(ErrorKind::WriteZero.into()),
            Ok(n) => {
                bytes = &bytes[n..];
                at += n as u64;
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn record(slot: &Slot, op: Op) -> Record {
    Record {
        op,
        key: slot.key,
        segment: slot.segment.id,
        offset: slot.offset,
        stored: slot.stored,
        raw: slot.raw,
        used: slot.used.load(Relaxed),
        sum: slot.sum,
    }
}

fn size(slot: &Slot) -> u64 {
    pages(slot.stored.into())
}

impl Disk {
    /// Opens the store in `dir`, made when there is none. One at a time: a second one is refused.
    pub fn open(dir: &Path, limits: Limits) -> io::Result<(Self, Receiver<Msg>)> {
        fs::create_dir_all(dir)?;
        let lock = OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(0).open(dir.join(LOCK))?;
        // What a rewrite left that did not come to its end.
        let _ = fs::remove_file(dir.join(FRESH));
        let path = dir.join(JOURNAL);
        let (found, mut held) = match fs::read(&path) {
            Ok(bytes) => (scan(&bytes), pages(bytes.len() as u64)),
            Err(e) if e.kind() == ErrorKind::NotFound => (Scan::default(), 0),
            // No reason to begin anew: what cannot be read now may be whole.
            Err(e) => return Err(e),
        };
        let mut files = BTreeMap::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            if let Some(id) = entry.file_name().to_str().and_then(segment_id) {
                files.insert(id, fs::metadata(entry.path())?.len());
            }
        }
        held += files.values().map(|len| pages(*len)).sum::<u64>();
        let journal = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path)?;
        journal.set_len(found.end)?;

        let next = found.records.iter().map(|r| r.segment).chain(files.keys().copied()).max().map_or(0, |id| id.saturating_add(1));
        let clock = found.records.iter().map(|r| r.used).max().unwrap_or(0);
        let mut named: BTreeMap<Key, Record> = BTreeMap::new();
        for record in &found.records {
            match record.op {
                Op::Put => named.insert(record.key, *record),
                Op::Remove => named.remove(&record.key),
            };
        }
        let before = named.len();
        named.retain(|_, r| {
            let end = r.offset.checked_add(r.stored.into());
            r.stored > 0 && r.offset.is_multiple_of(PAGE) && end.is_some_and(|end| files.get(&r.segment).is_some_and(|len| end <= *len))
        });
        let lost = before - named.len();
        if found.damaged + lost > 0 {
            tracing::warn!(damaged = found.damaged, lost, kept = named.len(), "GDeflate store: records not whole or without their payload were left out");
        }

        let (tell, hear) = channel();
        let mut disk = Self {
            dir: dir.to_owned(),
            limits,
            shared: Arc::new(Shared::new(tell, clock)),
            found: held,
            journal: Some(journal),
            journal_len: found.end,
            rooms: BTreeMap::new(),
            seal_on_commit: limits.seal_on_commit,
            active: None,
            active_writer: None,
            next,
            live: BTreeMap::new(),
            live_bytes: 0,
            held: 0,
            stuck: Vec::new(),
            base: Arc::default(),
            changed: BTreeMap::new(),
            unpublished: true,
            handed_out: Vec::new(),
            stats: Stats { damaged: found.damaged as u64, lost: lost as u64, ..Stats::default() },
            failed: None,
            #[cfg(test)]
            crash: None,
            _lock: lock,
        };
        disk.take_segments(&files, named.values())?;
        for record in named.values() {
            let Some(room) = disk.rooms.get(&record.segment) else { continue };
            let slot = Slot {
                key: record.key,
                segment: room.segment.clone(),
                offset: record.offset,
                stored: record.stored,
                raw: record.raw,
                sum: record.sum,
                used: AtomicU64::new(record.used),
            };
            disk.install(Arc::new(slot));
        }
        disk.publish();
        Ok((disk, hear))
    }

    /// Opens the files that something is named in, without what stands behind the last of it, and removes the others.
    fn take_segments<'a>(&mut self, files: &BTreeMap<u64, u64>, named: impl Iterator<Item = &'a Record>) -> io::Result<()> {
        let mut ends: BTreeMap<u64, u64> = BTreeMap::new();
        for r in named {
            let end = ends.entry(r.segment).or_default();
            *end = (*end).max(r.offset + u64::from(r.stored));
        }
        for (&id, &len) in files {
            let path = self.dir.join(segment_name(id));
            let Some(&end) = ends.get(&id) else {
                self.held += pages(len);
                self.remove_file(path, pages(len));
                continue;
            };
            if len > end {
                let file = OpenOptions::new().read(true).write(true).share_mode(SHARE_ALL).open(&path)?;
                file.set_len(end)?;
            }
            let file = OpenOptions::new().read(true).share_mode(SHARE_ALL).open(&path)?;
            let len = pages(end);
            self.held += len;
            self.rooms.insert(id, Room { segment: Arc::new(Segment::new(id, path, file)), len, live: 0 });
        }
        self.active = if self.seal_on_commit {
            None
        } else {
            self.rooms.iter().next_back().filter(|(_, room)| room.len < self.limits.segment).map(|(id, _)| *id)
        };
        Ok(())
    }

    fn install(&mut self, slot: Arc<Slot>) {
        self.forget(&slot.key);
        if let Some(room) = self.rooms.get_mut(&slot.segment.id) {
            room.live += size(&slot);
        }
        self.live_bytes += size(&slot);
        self.changed.insert(slot.key, Some(slot.clone()));
        self.live.insert(slot.key, slot);
        self.unpublished = true;
    }

    fn forget(&mut self, key: &Key) {
        let Some(slot) = self.live.remove(key) else { return };
        if let Some(room) = self.rooms.get_mut(&slot.segment.id) {
            room.live = room.live.saturating_sub(size(&slot));
        }
        self.live_bytes = self.live_bytes.saturating_sub(size(&slot));
        self.changed.insert(*key, None);
        self.unpublished = true;
    }

    /// Lets readers see what there is now.
    pub fn publish(&mut self) {
        // A reader that let go of one is done with it; the last to have it is always this thread.
        self.handed_out.retain(|manifest| Arc::strong_count(manifest) > 1);
        self.stats.entries = self.live.len() as u64;
        self.stats.live = self.live_bytes;
        self.stats.on_disk = self.held + self.journal_len;
        *self.shared.stats.lock().unwrap_or_else(PoisonError::into_inner) = self.stats;
        if !std::mem::take(&mut self.unpublished) {
            return;
        }
        if self.changed.len() > 1024 + self.base.len() / 32 {
            self.base = Arc::new(self.live.iter().map(|(key, slot)| (*key, slot.clone())).collect());
            self.changed.clear();
        }
        let recent = self.changed.iter().map(|(key, slot)| (*key, slot.clone())).collect();
        let before = self.shared.publish(Arc::new(Manifest { base: self.base.clone(), recent }));
        self.handed_out.push(before);
    }

    fn grown(&mut self, beside: u64) {
        self.stats.peak = self.stats.peak.max(self.held + self.journal_len + beside);
    }

    /// Writes one payload behind the others. Nothing names it yet.
    fn append(&mut self, bytes: &[u8]) -> io::Result<(Arc<Segment>, u64)> {
        let size = pages(bytes.len() as u64);
        let need_new = match self.active.and_then(|id| self.rooms.get(&id)) {
            Some(room) if room.len + size <= self.limits.segment => {
                if self.active_writer.as_ref().is_none_or(|(w, _)| *w != room.segment.id) {
                    match OpenOptions::new().read(true).write(true).share_mode(SHARE_ALL).open(&room.segment.path) {
                        Ok(writer) => {
                            self.active_writer = Some((room.segment.id, writer));
                            false
                        }
                        Err(e) if is_sharing_violation(&e) => {
                            // Another reader (e.g. DirectStorage) holds a read-only share on this segment.
                            self.active = None;
                            true
                        }
                        Err(e) => return Err(e),
                    }
                } else {
                    false
                }
            }
            _ => true,
        };
        if need_new {
            self.flush_data()?;
            let id = self.next;
            let path = self.dir.join(segment_name(id));
            let writer = OpenOptions::new().read(true).write(true).create_new(true).share_mode(SHARE_ALL).open(&path)?;
            let reader = OpenOptions::new().read(true).share_mode(SHARE_ALL).open(&path)?;
            self.next += 1;
            self.rooms.insert(id, Room { segment: Arc::new(Segment::new(id, path, reader)), len: 0, live: 0 });
            self.active = Some(id);
            self.active_writer = Some((id, writer));
        }
        let Some(room) = self.active.and_then(|id| self.rooms.get_mut(&id)) else { return Err(ErrorKind::NotFound.into()) };
        let Some((_, writer)) = &self.active_writer else { return Err(ErrorKind::NotFound.into()) };
        let at = room.len;
        let written = write_at(writer, bytes, at);
        if written.is_err() {
            // What stays of it counts, and nothing more is written to this file.
            let _ = writer.set_len(at);
            room.len = at.max(pages(writer.metadata().map_or(at + size, |m| m.len())));
            self.active = None;
            self.active_writer = None;
        } else {
            room.len += size;
        }
        self.held += room.len - at;
        let segment = room.segment.clone();
        self.grown(0);
        written.map(|()| (segment, at))
    }

    fn flush_data(&mut self) -> io::Result<()> {
        if self.seal_on_commit {
            self.active = None;
        }
        self.active_writer.take().map_or(Ok(()), |(_, file)| file.sync_data())
    }

    /// A failed replacement can leave the old journal temporarily locked by
    /// another process. Retry on the next write without creating a blank one.
    fn ensure_journal(&mut self) -> io::Result<()> {
        if self.journal.is_none() {
            let file = OpenOptions::new().read(true).write(true).open(self.dir.join(JOURNAL))?;
            if file.metadata()?.len() != self.journal_len {
                return Err(ErrorKind::InvalidData.into());
            }
            self.journal = Some(file);
        }
        Ok(())
    }

    fn append_records(&mut self, records: &[Record], flush: bool) -> io::Result<()> {
        if records.is_empty() {
            return Ok(());
        }
        self.ensure_journal()?;
        let bytes = image(records);
        let Some(journal) = &self.journal else { return Err(ErrorKind::NotFound.into()) };
        let written = write_at(journal, &bytes, self.journal_len).and_then(|()| if flush { journal.sync_data() } else { Ok(()) });
        if let Err(e) = written {
            // The next append goes over whatever stays; whole records in it name whole payloads.
            let _ = journal.set_len(self.journal_len);
            return Err(e);
        }
        self.journal_len += bytes.len() as u64;
        self.grown(0);
        Ok(())
    }

    /// Writes the journal anew, one record for each payload, the longest unused first. Whoever looks finds the old one or the new one, whole.
    fn rewrite_journal(&mut self) -> io::Result<()> {
        let (path, fresh) = (self.dir.join(JOURNAL), self.dir.join(FRESH));
        let len = room_of(self.live.len());
        self.grown(len);
        let file = match self.write_fresh(&fresh, len) {
            Ok(file) => file,
            Err(e) => {
                let _ = fs::remove_file(&fresh);
                return Err(e);
            }
        };
        self.journal = None;
        if let Err(e) = fs::rename(&fresh, &path) {
            drop(file);
            let _ = fs::remove_file(&fresh);
            return Err(e);
        }
        self.journal = Some(file);
        self.journal_len = len;
        Ok(())
    }

    fn write_fresh(&self, fresh: &Path, len: u64) -> io::Result<File> {
        let mut slots: Vec<(u64, &Arc<Slot>)> = self.live.values().map(|slot| (slot.used.load(Relaxed), slot)).collect();
        slots.sort_unstable_by_key(|(used, slot)| (*used, slot.key));
        let file = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(fresh)?;
        let mut out = io::BufWriter::with_capacity(1 << 20, file);
        for (used, slot) in slots {
            out.write_all(&Record { used, ..record(slot, Op::Put) }.bytes())?;
        }
        let file = out.into_inner().map_err(io::IntoInnerError::into_error)?;
        file.set_len(len)?;
        file.sync_all()?;
        Ok(file)
    }

    /// Writes the order of use down when somebody used something: eviction goes by it in the next run.
    pub fn save_use(&mut self) -> io::Result<()> {
        if self.limits.cap != u64::MAX && self.shared.touched.swap(false, Relaxed) {
            self.rewrite_journal()?;
        }
        Ok(())
    }

    fn tidy_journal(&mut self) {
        if self.journal_len > 2 * room_of(self.live.len()) + self.limits.segment / 8 && let Err(e) = self.rewrite_journal() {
            // It only stays long.
            self.failed = Some(e);
        }
    }

    fn remove_file(&mut self, path: PathBuf, len: u64) {
        // DirectStorage opens with FILE_SHARE_READ only. Its idle handles can
        // otherwise keep evicted bytes charged indefinitely at the cap.
        let mut result = fs::remove_file(&path);
        if result.as_ref().is_err_and(is_sharing_violation) && (self.limits.release_file)(&path) {
            result = fs::remove_file(&path);
        }
        match result {
            Err(e) if e.kind() != ErrorKind::NotFound => self.stuck.push((path, len)),
            _ => self.held = self.held.saturating_sub(len),
        }
    }

    fn remove_segment(&mut self, id: u64) {
        if let Some(room) = self.rooms.remove(&id) {
            if self.active == Some(id) {
                self.active = None;
            }
            if self.active_writer.as_ref().is_some_and(|(w, _)| *w == id) {
                self.active_writer = None;
            }
            room.segment.close();
            self.remove_file(room.segment.path.clone(), room.len);
        }
    }

    /// Removes the segments nothing is named in.
    fn remove_empty(&mut self) {
        for (path, len) in std::mem::take(&mut self.stuck) {
            self.remove_file(path, len);
        }
        let empty: Vec<u64> = self.rooms.iter().filter(|(_, room)| room.live == 0).map(|(id, _)| *id).collect();
        empty.into_iter().for_each(|id| self.remove_segment(id));
    }

    /// Drops what was not used for the longest until no more than `target` bytes are named.
    fn evict(&mut self, target: u64) {
        let mut slots: Vec<(u64, Arc<Slot>)> = self.live.values().map(|slot| (slot.used.load(Relaxed), slot.clone())).collect();
        slots.sort_unstable_by_key(|(used, slot)| (*used, slot.key));
        let mut records = Vec::new();
        for (_, slot) in slots {
            if self.live_bytes <= target {
                break;
            }
            records.push(record(&slot, Op::Remove));
            self.forget(&slot.key);
        }
        self.stats.evicted += records.len() as u64;
        // Without these records the next open finds them again, or finds their file gone.
        if let Err(e) = self.append_records(&records, false) {
            self.failed = Some(e);
        }
        self.publish();
    }

    /// Moves what is named in segment `id` behind everything else and removes its file. Answers the bytes moved. A payload whose bytes are not
    /// those that were put is dropped here, not carried on.
    fn collect(&mut self, id: u64) -> io::Result<u64> {
        let mut slots: Vec<Arc<Slot>> = self.live.values().filter(|slot| slot.segment.id == id).cloned().collect();
        slots.sort_unstable_by_key(|slot| slot.offset);
        let bytes: u64 = slots.iter().map(|slot| size(slot)).sum();
        let again = room_of(self.live.len());
        if self.journal_len > again && self.held + self.journal_len + bytes + room_of(slots.len()) + again > self.limits.cap {
            self.rewrite_journal()?;
        }
        // No room to move them: the drive is full, or moves that failed left something behind. Then the payloads go, not the cap. (A store of a
        // larger cap is over it already, and comes under it this way.)
        let now = self.held + self.journal_len;
        let carried = self.disk_has(bytes, 0) && (now > self.limits.cap || now + bytes + room_of(slots.len()) <= self.limits.cap);
        if self.active == Some(id) {
            self.flush_data()?;
            self.active = None;
        }
        let (mut moved, mut records, mut gone) = (Vec::new(), Vec::new(), Vec::new());
        let (mut payload, mut damaged) = (Vec::new(), 0);
        for slot in &slots {
            let whole = carried && slot.read(&mut payload).is_ok();
            if !whole {
                damaged += u64::from(carried);
                records.push(record(slot, Op::Remove));
                gone.push(slot.key);
                continue;
            }
            let (segment, offset) = self.append(&payload)?;
            let used = AtomicU64::new(slot.used.load(Relaxed));
            let now = Slot { key: slot.key, segment, offset, stored: slot.stored, raw: slot.raw, sum: slot.sum, used };
            records.push(record(&now, Op::Put));
            moved.push(now);
        }
        self.flush_data()?;
        #[cfg(test)]
        if self.crash == Some(Crash::BeforeRecords) {
            return Err(ErrorKind::Other.into());
        }
        self.append_records(&records, true)?;
        #[cfg(test)]
        if self.crash == Some(Crash::BeforeRemoval) {
            return Err(ErrorKind::Other.into());
        }
        self.stats.damaged += damaged;
        self.stats.evicted += gone.len() as u64 - damaged;
        gone.iter().for_each(|key| self.forget(key));
        let bytes = moved.iter().map(size).sum();
        self.stats.moved += bytes;
        moved.into_iter().for_each(|slot| self.install(Arc::new(slot)));
        self.publish();
        self.remove_segment(id);
        self.tidy_journal();
        Ok(bytes)
    }

    /// What puts leave free on the drive.
    pub fn keeps_free(&self) -> u64 {
        self.limits.keep_free
    }

    fn disk_has(&self, need: u64, beside: u64) -> bool {
        need == 0 || (self.limits.free)(&self.dir).is_none_or(|free| free >= need.saturating_add(beside))
    }

    /// Makes room for `need` more bytes of payloads in `count` records: evicts when what is named is too much, and gives dead bytes back.
    fn room(&mut self, need: u64, count: usize) -> io::Result<()> {
        if !self.disk_has(need, self.limits.keep_free) {
            return Err(ErrorKind::StorageFull.into());
        }
        if self.limits.cap == u64::MAX {
            return Ok(());
        }
        let need = need + 2 * room_of(count);
        let most = self.limits.cap.saturating_sub(self.limits.segment + self.limits.segment / 8);
        loop {
            let again = room_of(self.live.len());
            if self.held + self.journal_len + again + need <= most {
                return Ok(());
            }
            let usable = most.saturating_sub(2 * again);
            // A sixteenth is left dead on purpose, so that not every put moves something.
            let target = (usable - usable / 16).saturating_sub(need);
            if self.live_bytes > target {
                self.evict(target);
                continue;
            }
            self.remove_empty();
            let dead = self.rooms.iter().map(|(id, room)| (room.len.saturating_sub(room.live), *id)).max();
            if self.held + self.journal_len + again + need <= most {
                return Ok(());
            }
            match dead {
                Some((dead, id)) if dead > 0 => drop(self.collect(id)?),
                _ if self.journal_len > again => self.rewrite_journal()?,
                _ => return Err(ErrorKind::QuotaExceeded.into()),
            }
        }
    }

    /// Brings a store of a larger cap under this one's. From here on the cap holds at every moment.
    pub fn settle(&mut self) {
        self.remove_empty();
        if let Err(e) = self.room(0, 0) {
            self.failed = Some(e);
        }
        self.stats.peak = 0;
        self.grown(0);
        self.publish();
    }

    /// Writes `puts` and lets readers see them. Where the disk fails, what could not be written is refused; the store stays as it was.
    pub fn commit(&mut self, puts: Vec<Put>) {
        let puts: Vec<(Put, [u8; 32])> = puts
            .into_iter()
            .map(|put| (*blake3::hash(&put.stored).as_bytes(), put))
            .filter(|(sum, put)| self.live.get(&put.key).is_none_or(|slot| slot.sum != *sum || slot.raw != put.raw))
            .map(|(sum, put)| (put, sum))
            .collect();
        if puts.is_empty() {
            return;
        }
        let asked = puts.len() as u64;
        let written = self.write(puts);
        self.stats.written += written;
        self.stats.refused += asked - written;
        self.publish();
        self.tidy_journal();
    }

    /// Answers how many were written.
    fn write(&mut self, puts: Vec<(Put, [u8; 32])>) -> u64 {
        // Don't leave an unrecorded segment per batch while the journal is locked.
        if let Err(e) = self.ensure_journal() {
            self.failed = Some(e);
            return 0;
        }
        if let Err(e) = self.room(puts.iter().map(|(put, _)| pages(put.stored.len() as u64)).sum(), puts.len()) {
            self.failed = Some(e);
            return 0;
        }
        let mut slots = Vec::with_capacity(puts.len());
        for (put, sum) in puts {
            match self.append(&put.stored) {
                Ok((segment, offset)) => slots.push(Slot {
                    key: put.key,
                    segment,
                    offset,
                    stored: put.stored.len() as u32,
                    raw: put.raw,
                    sum,
                    used: AtomicU64::new(self.shared.tick()),
                }),
                Err(e) => {
                    self.failed = Some(e);
                    break;
                }
            }
        }
        let records: Vec<Record> = slots.iter().map(|slot| record(slot, Op::Put)).collect();
        let recorded = self.flush_data().and_then(|()| {
            #[cfg(test)]
            if self.crash == Some(Crash::BeforeRecords) {
                return Err(ErrorKind::Other.into());
            }
            self.append_records(&records, true)
        });
        if let Err(e) = recorded {
            self.failed = Some(e);
            return 0;
        }
        let written = slots.len() as u64;
        slots.into_iter().for_each(|slot| self.install(Arc::new(slot)));
        written
    }

    /// Drops `slot`, unless something else has taken its key since.
    pub fn drop_damaged(&mut self, slot: &Arc<Slot>) {
        if self.live.get(&slot.key).is_some_and(|now| Arc::ptr_eq(now, slot)) {
            self.forget(&slot.key);
            self.stats.damaged += 1;
            if let Err(e) = self.append_records(&[record(slot, Op::Remove)], false) {
                self.failed = Some(e);
            }
            self.publish();
            self.tidy_journal();
        }
    }

    /// Gives every dead byte back. Answers the bytes that left the disk and the bytes moved for it.
    pub fn compact(&mut self) -> io::Result<(u64, u64)> {
        let before = self.held + self.journal_len;
        self.remove_empty();
        let dead: Vec<u64> = self.rooms.iter().filter(|(_, room)| room.live < room.len).map(|(id, _)| *id).collect();
        let mut moved = 0;
        for id in dead {
            // Here nobody asked for room at the price of a payload.
            if !self.disk_has(self.limits.segment, 0) {
                return Err(ErrorKind::StorageFull.into());
            }
            moved += self.collect(id)?;
        }
        self.rewrite_journal()?;
        self.publish();
        Ok((before.saturating_sub(self.held + self.journal_len), moved))
    }

    /// Reads every payload and drops the damaged ones. Answers how many those were.
    pub fn verify(&mut self) -> u64 {
        let mut slots: Vec<Arc<Slot>> = self.live.values().cloned().collect();
        slots.sort_unstable_by_key(|slot| (slot.segment.id, slot.offset));
        let (mut payload, mut bad) = (Vec::new(), 0);
        for slot in &slots {
            if slot.read(&mut payload).is_err() {
                self.drop_damaged(slot);
                bad += 1;
            }
        }
        bad
    }
}
