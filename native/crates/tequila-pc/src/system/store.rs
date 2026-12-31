//! Textures as they are once unpacked, kept from one run of the game to the next (docs/PC_SYSTEM.md, "Files"): reading them again is quicker than
//! unpacking them.
//!
//! Two files. `data.bin` has them one behind the other, each with a head: a mark, the length of the file's name, what was asked for ([`Key`]),
//! the name. `index.bin` has an entry of a fixed size for each: the key, where it begins, three lengths and sums, and a sum over the entry. It is
//! written behind the data, so whatever the program was doing when it ended, an entry is whole or it is none. Both begin with sixteen letters and
//! a sum over the unpacking code and its tables: with another one, they start anew.
//!
//! When there is no more room for data, by its own bound or on the disk ([`has_room`]), it goes on over what was not used for the longest time. It
//! does so by stretches of 256 MiB: what lies in one was written together, and is mostly used together. A run begins with the order in which they
//! were written.
//!
//! A store that is small, or a PC with little memory, would then write all day long: from three fifths of the room on, what is large is kept only
//! when it is unpacked a second time in a run. (That rule and the stretches are from Tequila's `crates/larp-hle/src/modules/dstorage/store.rs`,
//! GPL-3.0-or-later. `LARP_DSTORAGE_TWO_HIT`: 0 never, 1 always.)

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs::OpenOptions;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, MutexGuard, RwLock};
use std::time::Duration;

use larp_formats::bcpack;
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use zlib_rs::crc32::crc32;

use super::files::File;
use super::Patience;
use super::saves::{has_room, stays};

const LETTERS: &[u8; 16] = b"larp dstorage\0\0\0";
/// How the two files are laid out.
const LAYOUT: u32 = 1;
const START: usize = 48;
const KEY: usize = 48;
/// A key, where it begins, the lengths of name and texture, the texture's sum, the entry's own.
const ENTRY: usize = KEY + 8 + 4 * 4;
const MARK: u32 = u32::from_le_bytes(*b"LDSR");
/// The mark, the name's length, the key.
const HEAD: usize = 4 + 4 + KEY;
/// So many bytes may wait to be written. What is more is not kept.
const WAITING: usize = 64 << 20;

/// With less than this it does not go on over what it has when the disk is full: it would be gone before it is of use.
const WORTH: u64 = 1 << 30;
/// So much of the disk stays free, if the player says nothing else (`LARP_KEEP_MIN_FREE_MB`). The classic version leaves 4 GiB, but the disk may be the one
/// Windows is on, and a full one is worse than a texture that is unpacked again. (Tests write little, and to any disk.)
const LEAVES: u64 = if cfg!(test) { 4 << 30 } else { 40 << 30 };
/// How many bytes are given up together. (Of a small store a quarter.)
const STRETCH: u64 = 256 << 20;

/// What was asked for: which file as it was then, where, and what became of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Key([u8; KEY]);

impl Key {
    pub(super) fn new(file: &File, at: u64, stored: u32, bytes: u32, format: u8) -> Key {
        let name = file.name.bytes().fold(0xCBF2_9CE4_8422_2325, |sum: u64, byte| (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3));
        // (What a mod lays over the file is not what was unpacked without it, and the other way round.)
        let name = name ^ file.overlay.as_ref().map_or(0, |ranges| crate::mods::overlays::mark(ranges, at, u64::from(stored)));
        let mut key = [0; KEY];
        for (place, word) in key[..32].chunks_exact_mut(8).zip([name, file.bytes, file.time, at]) {
            place.copy_from_slice(&word.to_le_bytes());
        }
        for (place, word) in key[32..].chunks_exact_mut(4).zip([stored, 0, bytes, u32::from(format) << 1]) {
            place.copy_from_slice(&word.to_le_bytes());
        }
        Key(key)
    }
}

/// Where a texture lies in the data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    at: u64,
    name: u32,
    bytes: u32,
    sum: u32,
}

impl Place {
    /// With its head.
    fn all(&self) -> usize {
        HEAD + self.name as usize + self.bytes as usize
    }

    fn entry(&self, key: &Key) -> [u8; ENTRY] {
        let mut entry = [0; ENTRY];
        entry[..KEY].copy_from_slice(&key.0);
        entry[KEY..KEY + 8].copy_from_slice(&self.at.to_le_bytes());
        for (place, word) in entry[KEY + 8..].chunks_exact_mut(4).zip([self.name, self.bytes, self.sum]) {
            place.copy_from_slice(&word.to_le_bytes());
        }
        let sum = crc32(0, &entry[..ENTRY - 4]);
        entry[ENTRY - 4..].copy_from_slice(&sum.to_le_bytes());
        entry
    }

    /// Nothing: this is no whole entry.
    fn of(entry: &[u8]) -> Option<(Key, Place)> {
        let word = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap_or_default());
        let place = Place { at: u64::from(word(KEY)) | u64::from(word(KEY + 4)) << 32, name: word(KEY + 8), bytes: word(KEY + 12), sum: word(KEY + 16) };
        (crc32(0, &entry[..ENTRY - 4]) == word(ENTRY - 4)).then_some((Key(entry[..KEY].try_into().ok()?), place))
    }

    fn head(&self, key: &Key, name: &str) -> Vec<u8> {
        [&MARK.to_le_bytes(), &self.name.to_le_bytes(), &key.0[..], name.as_bytes()].concat()
    }
}

/// One to be written.
struct New {
    key: Key,
    name: Box<str>,
    bytes: Vec<u8>,
}

/// The two files, and where in each the next one goes.
struct Files {
    data: std::fs::File,
    index: std::fs::File,
    ends: [u64; 2],
    /// So far the data may go on from there.
    until: u64,
    laid: Laid,
}

/// When something of each stretch of the data was used last. (Not in hours: in uses.)
struct Used {
    stretch: u64,
    last: Box<[AtomicU64]>,
    now: AtomicU64,
}

impl Used {
    fn new(most: u64) -> Used {
        let stretch = STRETCH.min(most / 4).max(1);
        Used { stretch, last: (0..most.div_ceil(stretch)).map(|_| AtomicU64::new(0)).collect(), now: AtomicU64::new(1) }
    }

    fn at(&self, at: u64) {
        if let Some(last) = self.last.get((at / self.stretch) as usize) {
            last.store(self.now.fetch_add(1, Relaxed), Relaxed);
        }
    }

    /// It may reach into the next stretch.
    fn all_of(&self, place: Place) {
        self.at(place.at);
        self.at(place.at + place.all() as u64 - 1);
    }

    /// Of those that lie before `end`, from where to where so many bytes go over what was not used for the longest time. Not where `now` is, if there is
    /// another place.
    fn oldest(&self, bytes: u64, now: u64, end: u64) -> Option<(u64, u64)> {
        let (n, all) = (bytes.div_ceil(self.stretch).max(1) as usize, end.div_ceil(self.stretch).min(self.last.len() as u64) as usize);
        let here = (now / self.stretch) as usize;
        let last = |from: usize| self.last[from..from + n].iter().map(|last| last.load(Relaxed)).max();
        let place = |from: usize| ((from as u64 * self.stretch).max(START as u64), ((from + n) as u64 * self.stretch).min(end));
        let fits = |&from: &usize| place(from).0 + bytes <= place(from).1;
        (0..(all + 1).checked_sub(n)?).filter(fits).min_by_key(|&from| ((from..from + n).contains(&here), last(from))).map(place)
    }
}

/// What lies where in the data: from its place to its end, and whose it is.
#[derive(Default)]
struct Laid(BTreeMap<u64, (u64, Key)>);

impl Laid {
    /// Something is written there: what had a part of it is gone.
    fn over(&mut self, from: u64, to: u64) -> Vec<(u64, Key)> {
        // (None lies over another, so those that reach into it are the last ones that begin before its end.)
        let gone: Vec<_> = self.0.range(..to).rev().take_while(|(_, of)| of.0 > from).map(|(&at, of)| (at, of.1)).collect();
        for (at, _) in &gone {
            self.0.remove(at);
        }
        gone
    }

    fn end(&self) -> u64 {
        self.0.last_key_value().map_or(START as u64, |(_, of)| of.0)
    }
}

/// What has been unpacked once in this run, as far as it is remembered. And whether that counts in any store, or only when the disk is full.
struct Once(Box<[AtomicU64]>, bool);

impl Once {
    const PLACES: usize = 1 << 16;
    /// Less than this is always kept.
    const SMALL: usize = 64 << 10;

    fn new(on: bool) -> Once {
        Once((0..Self::PLACES).map(|_| AtomicU64::new(0)).collect(), on)
    }

    fn never() -> Once {
        Once(Box::default(), false)
    }

    fn asked(most: u64) -> Once {
        let little = || {
            let mut all = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
            // SAFETY: a place of the right size.
            let known = unsafe { GlobalMemoryStatusEx(&mut all) } != 0;
            known && all.ullTotalPhys.div_ceil(1 << 30) <= 24
        };
        match std::env::var("LARP_DSTORAGE_TWO_HIT").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
            "1" | "on" | "true" | "yes" => Once::new(true),
            "0" | "off" | "false" | "no" => Once::never(),
            _ => Once::new(most <= 32 << 30 || little()),
        }
    }

    /// Whether it was before. From now on it was.
    fn again(&self, key: &Key) -> bool {
        let sum = key.0.iter().fold(0xCBF2_9CE4_8422_2325, |sum: u64, &byte| (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)) | 1;
        self.0[(sum >> 32) as usize % self.0.len()].swap(sum, Relaxed) == sum
    }
}

/// Those that wait, and how many bytes they have.
#[derive(Default)]
struct Queue {
    new: VecDeque<New>,
    bytes: usize,
}

pub(super) struct Store {
    /// The data once more, for reading.
    data: File,
    known: RwLock<HashMap<Key, Place>>,
    queue: Mutex<Queue>,
    more: Condvar,
    files: Mutex<Files>,
    /// So many bytes of data, and no more.
    most: u64,
    /// So many bytes of the disk stay free of it.
    stays: u64,
    /// So many it has.
    has: AtomicU64,
    /// The disk has no room for more.
    full: AtomicBool,
    used: Used,
    once: Once,
    folder: PathBuf,
    new: AtomicU64,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|e| e.into_inner())
}

/// How both files begin.
fn start() -> [u8; START] {
    let mut sum = blake3::Hasher::new();
    sum.update(&LAYOUT.to_le_bytes());
    for part in bcpack::IDENTITY {
        sum.update(&(part.len() as u64).to_le_bytes());
        sum.update(part);
    }
    sum.update(&[u8::from(bcpack::old_bc7_reading())]);
    let mut start = [0; START];
    start[..16].copy_from_slice(LETTERS);
    start[16..].copy_from_slice(sum.finalize().as_bytes());
    start
}

fn write_at(file: &std::fs::File, mut bytes: &[u8], mut at: u64) -> io::Result<()> {
    while !bytes.is_empty() {
        match file.seek_write(bytes, at)? {
            0 => return Err(io::ErrorKind::WriteZero.into()),
            n => {
                bytes = &bytes[n..];
                at += n as u64;
            }
        }
    }
    Ok(())
}

/// These are written over. (Unless one has another place by now.)
fn forget(known: &mut HashMap<Key, Place>, gone: Vec<(u64, Key)>) {
    for (at, key) in gone {
        if known.get(&key).is_some_and(|place| place.at == at) {
            known.remove(&key);
        }
    }
}

/// Whoever found nothing good at `seen` takes only that away: in a full store the texture may have been written over there, and be somewhere else by
/// now, where it is good. (From EngineHook's `Index::remove_if`, `crates/enginehook-cache/src/index.rs`, GPL-3.0-or-later.)
fn remove_if(known: &mut HashMap<Key, Place>, key: &Key, seen: &Place) -> bool {
    known.get(key) == Some(seen) && known.remove(key).is_some()
}

impl Store {
    /// The one in this folder, with at most so many bytes of data.
    pub(super) fn open(folder: &Path, most: u64) -> io::Result<Store> {
        std::fs::create_dir_all(folder)?;
        const SHARE_READ: u32 = 1;
        // (No second program writes to it. Who only looks at it is soon through.)
        let patience = Patience::of(Duration::from_secs(2));
        let file = |name: &str| OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(SHARE_READ).open(folder.join(name));
        let open = |name: &str| patience.with(|| file(name));
        let (data, index) = (open("data.bin")?, open("index.bin")?);
        let path: Vec<u16> = folder.join("data.bin").as_os_str().encode_wide().chain([0]).collect();
        let begin = |file: &std::fs::File| {
            let mut found = [0; START];
            matches!(file.seek_read(&mut found, 0), Ok(START)) && found == start()
        };
        let (mut known, mut laid, used) = (HashMap::new(), Laid::default(), Used::new(most));
        let mut ends = [START as u64; 2];
        if begin(&data) && begin(&index) {
            let (there, entries) = (data.metadata()?.len(), std::fs::read(folder.join("index.bin"))?);
            let whole = (entries.len() - START) / ENTRY;
            for (key, place) in entries[START..].chunks_exact(ENTRY).filter_map(Place::of) {
                let end = place.at.saturating_add(place.all() as u64);
                if place.at < START as u64 || end > there {
                    continue;
                }
                // (A later one lies over what was there before. One of the same key was written because there was something wrong with the first.)
                forget(&mut known, laid.over(place.at, end));
                if end <= most.max(START as u64) {
                    known.insert(key, place);
                    laid.0.insert(place.at, (end, key));
                    used.all_of(place);
                    ends[0] = end;
                }
            }
            ends[1] = (START + whole * ENTRY) as u64;
            if whole > 2 * laid.0.len() + 1000 {
                // Most entries are of what is gone. Those that count, in the same order: the last one is where it goes on.
                let mut left = known.clone();
                let whole = entries[START..].chunks_exact(ENTRY).rev().filter(|entry| Place::of(entry).is_some_and(|(key, place)| left.get(&key) == Some(&place) && left.remove(&key).is_some()));
                let mut whole: Vec<&[u8]> = whole.collect();
                whole.reverse();
                let entries = whole.concat();
                write_at(&index, &entries, START as u64)?;
                ends[1] = (START + entries.len()) as u64;
            }
        } else {
            for file in [&data, &index] {
                file.set_len(0)?;
                write_at(file, &start(), 0)?;
            }
        }
        // (What the last run did not finish goes, and what is more than it may have now.)
        let has = laid.end();
        for (file, end) in [(&data, has), (&index, ends[1])] {
            if file.metadata()?.len() > end {
                file.set_len(end)?;
            }
        }
        // (Behind the last one if that is the end of all, else as far as its stretch goes.)
        let until = if ends[0] >= has { most } else { ends[0].next_multiple_of(used.stretch).min(most) };
        tracing::info!("files: {} textures of earlier runs, {} MiB of {} at the most, in {}", known.len(), has >> 20, most >> 20, folder.display());
        Ok(Store {
            data: File::open(&path, "")?,
            known: RwLock::new(known),
            queue: Mutex::default(),
            more: Condvar::new(),
            files: Mutex::new(Files { data, index, ends, until, laid }),
            most,
            stays: stays(LEAVES),
            has: AtomicU64::new(has),
            full: AtomicBool::new(false),
            used,
            once: Once::asked(most),
            folder: folder.to_owned(),
            new: AtomicU64::new(0),
        })
    }

    /// Puts what was kept for `key` into `out`, and says how many bytes it has.
    pub(super) fn get(&self, key: &Key, name: &str, out: &mut [u8], room: &mut Vec<u8>) -> Option<usize> {
        let place = *self.known.read().unwrap_or_else(|e| e.into_inner()).get(key)?;
        self.at(place, key, name, out, room)
    }

    /// The same, of what lay at `place` when it was looked up. (It may have been written over since.)
    fn at(&self, place: Place, key: &Key, name: &str, out: &mut [u8], room: &mut Vec<u8>) -> Option<usize> {
        self.used.all_of(place);
        let (all, bytes) = (place.all(), place.bytes as usize);
        if room.len() < all {
            // (No memory for it: then it is read as the file has it.)
            room.try_reserve(all - room.len()).ok()?;
            room.resize(all, 0);
        }
        let there = &mut room[..all];
        let right = bytes <= out.len()
            && place.name as usize == name.len()
            && self.data.read(place.at, there).is_ok()
            && there[..all - bytes] == place.head(key, name)
            && crc32(0, &there[all - bytes..]) == place.sum;
        if !right {
            remove_if(&mut self.known.write().unwrap_or_else(|e| e.into_inner()), key, &place);
            return None;
        }
        out[..bytes].copy_from_slice(&there[all - bytes..]);
        Some(bytes)
    }

    /// Whether there is something for it.
    pub(super) fn has(&self, key: &Key) -> bool {
        self.known.read().unwrap_or_else(|e| e.into_inner()).contains_key(key)
    }

    /// Whether what is large has to come twice by now.
    fn choosy(&self) -> bool {
        let Once(places, always) = &self.once;
        !places.is_empty() && (self.full.load(Relaxed) || *always && self.has.load(Relaxed) / 3 >= self.most / 5)
    }

    /// Keeps these for the next time, if there is time to write them.
    pub(super) fn keep(&self, key: Key, name: &str, bytes: &[u8]) {
        if bytes.len() > Once::SMALL && self.choosy() && !self.once.again(&key) {
            return;
        }
        {
            let mut queue = lock(&self.queue);
            if queue.bytes + bytes.len() > WAITING {
                return;
            }
            queue.bytes += bytes.len();
        }
        // (With no memory to be had it is not kept.)
        let mut copy = Vec::new();
        if copy.try_reserve_exact(bytes.len()).is_err() {
            let mut queue = lock(&self.queue);
            queue.bytes = queue.bytes.saturating_sub(bytes.len());
            return;
        }
        copy.extend_from_slice(bytes);
        lock(&self.queue).new.push_back(New { key, name: name.into(), bytes: copy });
        self.more.notify_one();
    }

    /// The PC is short of memory: what waits to be written is not kept. (What is being written just now is.)
    pub(super) fn let_go(&self) {
        let gone = {
            let mut queue = lock(&self.queue);
            let gone = std::mem::take(&mut queue.new);
            queue.bytes = queue.bytes.saturating_sub(gone.iter().map(|new| new.bytes.len()).sum());
            gone
        };
        drop(gone);
    }

    /// Writes what is to be kept: what one thread does.
    pub(super) fn work(&self) {
        loop {
            let new: Vec<New> = {
                let mut queue = lock(&self.queue);
                while queue.new.is_empty() {
                    queue = self.more.wait(queue).unwrap_or_else(|e| e.into_inner());
                }
                queue.new.drain(..).collect()
            };
            let bytes: usize = new.iter().map(|new| new.bytes.len()).sum();
            let written = self.write(&new);
            drop(new);
            if let Err(why) = written {
                // (Nothing is taken any more: the bytes that wait stay counted.)
                tracing::warn!("files: nothing more is kept for the next run: {why}");
                lock(&self.queue).bytes = WAITING;
                return;
            }
            lock(&self.queue).bytes -= bytes;
        }
    }

    /// Where the next so many bytes go: behind the last ones, else behind all of them, else over what was not used for the longest time. Nothing: there
    /// is no place for so many.
    fn place(&self, files: &mut Files, all: u64) -> io::Result<Option<u64>> {
        let (at, last) = (files.ends[0], files.laid.end());
        // (What the file has already the disk has room for. Behind it, it has to have it now.)
        let fits = |at: u64, until: u64| at + all <= until && (at + all <= last || has_room(&self.folder, at + all - last, self.stays));
        if fits(at, files.until) {
            return Ok(Some(at));
        }
        if last != at && fits(last, self.most) {
            files.until = self.most;
            return Ok(Some(last));
        }
        if last + all <= self.most && !self.full.swap(true, Relaxed) {
            tracing::info!("files: the disk has no more room for unpacked textures; from now on new ones take the place of old ones, of {} MiB", last >> 20);
        }
        if self.full.load(Relaxed) && last < WORTH {
            return Err(io::Error::other("there is little room left on the disk"));
        }
        // (With its own bound reached it may go to that bound; with a full disk to where it ends now.)
        let end = if self.full.load(Relaxed) { last } else { self.most };
        let Some((from, until)) = self.used.oldest(all, at, end) else { return Ok(None) };
        files.until = until;
        // (What reaches into that from before may be of use yet.)
        let before = files.laid.0.range(..from).next_back().map_or(from, |(_, of)| of.0).max(from);
        Ok(Some(if before + all <= until { before } else { from }))
    }

    fn write(&self, new: &[New]) -> io::Result<()> {
        let mut files = lock(&self.files);
        let files = &mut *files;
        let (mut entries, mut places, mut keys) = (Vec::new(), Vec::new(), HashSet::new());
        for New { key, name, bytes } in new {
            let place = Place { at: 0, name: name.len() as u32, bytes: bytes.len() as u32, sum: crc32(0, bytes) };
            let there = self.has(key) || !keys.insert(*key);
            let all = place.all() as u64;
            if there || START as u64 + all > self.most {
                continue;
            }
            let Some(at) = self.place(files, all)? else { continue };
            let place = Place { at, ..place };
            // (Whoever reads one of these right now sees by its sum that it is not whole.)
            forget(&mut self.known.write().unwrap_or_else(|e| e.into_inner()), files.laid.over(at, at + all));
            write_at(&files.data, &[&place.head(key, name)[..], bytes].concat(), at)?;
            files.laid.0.insert(at, (at + all, *key));
            files.ends[0] = at + all;
            self.used.all_of(place);
            entries.extend_from_slice(&place.entry(key));
            places.push((*key, place));
        }
        write_at(&files.index, &entries, files.ends[1])?;
        files.ends[1] += entries.len() as u64;
        self.has.store(files.laid.end(), Relaxed);
        self.new.fetch_add(places.len() as u64, Relaxed);
        self.known.write().unwrap_or_else(|e| e.into_inner()).extend(places);
        Ok(())
    }

    pub(super) fn line(&self) -> String {
        let known = self.known.read().unwrap_or_else(|e| e.into_inner()).len();
        format!("{known} textures kept, {} new ones, {} MiB", self.new.load(Relaxed), self.has.load(Relaxed) >> 20)
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;

#[cfg(test)]
mod eviction_tests {
    use super::super::files::tests::Folder;
    use super::*;

    const NAME: &str = "g:\\a.x";

    fn key(i: u32) -> Key {
        let mut key = [3; KEY];
        key[..4].copy_from_slice(&i.to_le_bytes());
        Key(key)
    }

    /// Others each time, so that no two that were ever written have the same [`Place`].
    fn new(i: u32, n: usize) -> New {
        static WRITTEN: AtomicU64 = AtomicU64::new(1);
        let number = WRITTEN.fetch_add(1, Relaxed).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        New { key: key(i), name: NAME.into(), bytes: number.to_le_bytes().repeat(n / 8) }
    }

    fn whole(bytes: &[u8]) -> bool {
        bytes.chunks_exact(8).all(|word| word == &bytes[..8])
    }

    fn place(store: &Store, i: u32) -> Option<Place> {
        store.known.read().unwrap().get(&key(i)).copied()
    }

    #[test]
    fn only_what_was_seen_is_taken_away() {
        let (old, good) = (Place { at: 48, name: 6, bytes: 100, sum: 1 }, Place { at: 4800, name: 6, bytes: 100, sum: 1 });
        let mut known = HashMap::from([(key(1), good), (key(2), old)]);
        // One that is elsewhere by now, and one of other bytes in the same place.
        assert!(!remove_if(&mut known, &key(1), &old) && !remove_if(&mut known, &key(1), &Place { sum: 2, ..good }));
        assert_eq!(known.get(&key(1)), Some(&good));
        assert!(remove_if(&mut known, &key(2), &old));
        assert!(!remove_if(&mut known, &key(2), &old), "it is gone already");
        assert_eq!(known.len(), 1);
    }

    /// A reader looks a texture up; before it reads, a full store writes others over it, and the texture itself again somewhere else.
    #[test]
    fn a_late_reader_leaves_the_new_one_alone() {
        let folder = Folder::new("late");
        let (most, n) = (1 << 20, 100_000);
        let store = Store::open(&folder.0, most).unwrap();
        let (mut out, mut room) = (vec![0; n], Vec::new());
        store.write(&[new(1, n)]).unwrap();
        let seen = place(&store, 1).unwrap();
        for i in 2.. {
            assert!(i < 100, "it never came round");
            store.write(&[new(i, n)]).unwrap();
            if place(&store, 1).is_none() {
                break;
            }
        }
        store.write(&[new(1, n)]).unwrap();
        let good = place(&store, 1).unwrap();
        assert_ne!(good, seen);
        assert_eq!(store.at(seen, &key(1), NAME, &mut out, &mut room), None, "those are another's bytes");
        assert_eq!(place(&store, 1), Some(good));
        assert_eq!(store.get(&key(1), NAME, &mut out, &mut room), Some(n));
        // It is still there to be read the next time, and what is wrong where it lies does go.
        write_at(&lock(&store.files).data, &[!out[500]], good.at + (good.all() - n + 500) as u64).unwrap();
        assert_eq!(store.get(&key(1), NAME, &mut out, &mut room), None);
        assert_eq!(place(&store, 1), None);
    }

    /// How many textures lie in the data whole, though nobody finds them any more.
    fn lost(store: &Store) -> usize {
        let files = lock(&store.files);
        let known = store.known.read().unwrap();
        files.laid.0.iter().filter(|&(at, (_, key))| known.get(key).is_none_or(|place| place.at != *at)).count()
    }

    /// Readers and writers at once, in a store that always writes over something: nobody gets bytes that are not a texture's, and what is good stays known.
    #[test]
    fn nothing_good_is_lost_while_it_goes_round() {
        const KEYS: u32 = 64;
        let folder = Folder::new("round");
        let store = Store::open(&folder.0, 1 << 20).unwrap();
        let hits = AtomicU64::new(0);
        std::thread::scope(|scope| {
            for reader in 0..8u32 {
                let (store, hits) = (&store, &hits);
                scope.spawn(move || {
                    let (mut out, mut room, mut x) = (vec![0; 80_000], Vec::new(), reader + 1);
                    for turn in 0..1000 {
                        x = x.wrapping_mul(0x9E37_79B1).rotate_left(13) ^ 0x5bd1_e995;
                        let i = (x >> 8) % KEYS;
                        let n = 8000 * (1 + i as usize % 10);
                        let seen = place(store, i);
                        // (For some the disk is slow: meanwhile the others write over what they have looked up.)
                        if turn % 8 == 0 {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        match seen.and_then(|seen| store.at(seen, &key(i), NAME, &mut out, &mut room)) {
                            Some(got) => {
                                assert!(got == n && whole(&out[..n]));
                                hits.fetch_add(1, Relaxed);
                            }
                            None => store.write(&[new(i, n)]).unwrap(),
                        }
                        assert_eq!(lost(store), 0);
                    }
                });
            }
        });
        assert!(hits.load(Relaxed) > 0 && store.new.load(Relaxed) > u64::from(2 * KEYS), "it never went round");
    }

    /// What the store takes of a reader's time, and of the writer's: with `CARGO_PROFILE_TEST_OPT_LEVEL=3`.
    #[test]
    #[ignore = "store microbenchmark"]
    fn what_it_costs() {
        const N: u32 = 200;
        let folder = Folder::new("costs");
        let store = Store::open(&folder.0, 1 << 30).unwrap();
        let (mut out, mut room) = (vec![0; 1 << 20], Vec::new());
        let time = |what: &str, each: &mut dyn FnMut(u32)| {
            let mut times: Vec<_> = (0..11).map(|round| {
                let began = std::time::Instant::now();
                (round * N..(round + 1) * N).for_each(&mut *each);
                began.elapsed() / N
            }).collect();
            times.sort_unstable();
            println!("{what}: {:?}, at least {:?}", times[5], times[0]);
        };
        // (As large as the game's are on average.)
        let all: Vec<_> = (0..11 * N).map(|i| new(i, 120_000)).collect();
        time("one written", &mut |i| store.write(std::slice::from_ref(&all[i as usize])).unwrap());
        time("one that is there", &mut |i| assert!(store.get(&key(i), NAME, &mut out, &mut room).is_some()));
        time("one that is not", &mut |i| assert!(store.get(&key(i + 11 * N), NAME, &mut out, &mut room).is_none()));
        time("a late reader's", &mut |i| {
            let seen = Place { sum: 0, ..place(&store, i).unwrap() };
            assert!(store.at(seen, &key(i), NAME, &mut out, &mut room).is_none() && store.has(&key(i)));
        });
    }
}
