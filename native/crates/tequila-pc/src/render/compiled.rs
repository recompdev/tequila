//! What the card's compiler made of pipelines, on disk (`docs/PC_RENDER.md`, "Pipelines before play").
//!
//! The compiler takes a fifth of a second for programs it has not seen, for some several seconds; given what came of them the last time it
//! takes some thousandths. The driver keeps such things of its own accord, but no more of them than it likes and no longer. The game has
//! more than 80,000 pipelines, so they are kept here: [`CODE`] has what was made ("blobs"), one behind the other; [`LIST`] has an entry for
//! each, with its name, its place and sums over both. Both files begin with the same [`HEAD`] bytes, which name the card, its driver and
//! the build of Direct3D: nothing of another one's is of use, and with another they begin anew.
//!
//! Both are written at their ends only, a blob before its entry. So what a run leaves that is killed is whole up to some entry, and what
//! stands behind that one is cut off when the files are opened next. Of two entries with a name the later counts.
//! Concurrent pipeline index lookups adapted from Ememas07/tequila (GPL-3.0-or-later).
use std::fs::{File, OpenOptions};
use std::hash::Hasher;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::{Acquire, Relaxed, Release}};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Direct3D12::ID3D12Device;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIDevice, IDXGIFactory4};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READONLY, UnmapViewOfFile};
use windows::core::{Interface, w};

use super::fast::{Map, Sum};
use super::prepare::Access;
use crate::system::{Patience, roomy};

pub(super) const CODE: &str = "pipelines.bin";
pub(super) const LIST: &str = "pipelines.list";
const TAG: &[u8; 8] = b"HPCPIPE1";
/// The bytes in front, in both files.
pub(super) const HEAD: usize = 64;
/// An entry: the blob's name (16), its place in the file and its length (8 each), its sum, and the sum of all that (8 each).
const ENTRY: usize = 48;
/// Blobs that wait to be written, at the most. Whoever has one more waits.
const WAITING: usize = 256;
const FAST_WAITING: usize = 2048;
const QUEUED_BYTES: usize = 64 << 20;
const READ_ENTRIES: usize = 65_536;
const BATCH_BYTES: usize = 4 << 20;
const BATCH_ENTRIES: usize = 256;
/// Others may read the files, not write them.
const SHARE_READ: u32 = 1;
/// Others may do with the files what they like: read, write, delete.
const SHARE_ALL: u32 = 7;

pub(super) type Name = u128;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    at: u64,
    len: u64,
    sum: u64,
}

/// The validated prefix at startup. Both writer modes append beyond this view, even for replacements.
struct Prefix {
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    len: usize,
}

// SAFETY: the view is read-only, the file denies other writers and only its owner unmaps it.
unsafe impl Send for Prefix {}
// SAFETY: all readers borrow the view and the writer never modifies the mapped bytes.
unsafe impl Sync for Prefix {}

impl Prefix {
    fn map(code: &File, end: u64) -> windows::core::Result<Self> {
        // SAFETY: after recovery the file is exactly `end` bytes long. Use the writer's handle
        // so SHARE_READ can still exclude any other writer. The view retains the mapping.
        unsafe {
            let mapping = CreateFileMappingW(HANDLE(code.as_raw_handle()), None, PAGE_READONLY, 0, 0, None)?;
            let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, end as usize);
            let error = view.Value.is_null().then(windows::core::Error::from_thread);
            let _ = CloseHandle(mapping);
            if let Some(why) = error {
                return Err(why);
            }
            Ok(Self { view, len: end as usize })
        }
    }

    fn get(&self, place: Place) -> Option<&[u8]> {
        let end = place.at.checked_add(place.len)?;
        if end > self.len as u64 {
            return None;
        }
        // SAFETY: this range is wholly within the immutable view, which outlives the borrow.
        Some(unsafe { std::slice::from_raw_parts(self.view.Value.cast::<u8>().add(place.at as usize), place.len as usize) })
    }
}

impl Drop for Prefix {
    fn drop(&mut self) {
        // SAFETY: the writer has joined and the view has no remaining readers.
        if let Err(why) = unsafe { UnmapViewOfFile(self.view) } {
            tracing::warn!(%why, "PC renderer: could not unmap the pipeline cache");
        }
    }
}

/// See the module.
pub(crate) struct Compiled {
    prefix: Option<Prefix>,
    code: Arc<File>,
    known: Arc<RwLock<Map<Name, Place>>>,
    shared_reads: bool,
    /// Names of blobs that wait to be written.
    coming: Arc<Coming>,
    /// (Gone first when this goes: then the writer writes what waits and ends.)
    to_write: Option<Sink>,
    writer: Option<JoinHandle<()>>,
    counts: Arc<Counts>,
}

enum Sink {
    Direct(SyncSender<(Name, Vec<u8>)>),
    Batched(SyncSender<Pending>, Arc<Budget>),
}

#[derive(Default)]
struct Budget {
    bytes: Mutex<usize>,
    room: Condvar,
}

struct Permit(Arc<Budget>, usize);

impl Budget {
    fn reserve(self: &Arc<Self>, capacity: usize) -> Permit {
        // An exceptionally large blob must be able to go through by itself.
        let charge = capacity.min(QUEUED_BYTES);
        let mut used = self.room.wait_while(lock(&self.bytes), |used| *used + charge > QUEUED_BYTES).unwrap_or_else(PoisonError::into_inner);
        *used += charge;
        Permit(self.clone(), charge)
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        *lock(&self.0.bytes) -= self.1;
        self.0.room.notify_all();
    }
}

struct Pending {
    name: Name,
    blob: Vec<u8>,
    sum: u64,
    _permit: Permit,
}

/// A replacement can arrive before the previous blob of the same name has been written.
struct Coming {
    names: Access<Map<Name, usize>>,
    coming_len: AtomicUsize,
}

impl Coming {
    fn new(fast: bool) -> Self {
        Self { names: Access::new(Map::default(), fast), coming_len: AtomicUsize::new(0) }
    }

    fn begin(&self, name: Name) {
        self.names.write(|names| {
            *names.entry(name).or_default() += 1;
            self.coming_len.fetch_add(1, Release);
        });
    }

    fn end(&self, name: Name) {
        self.finish(std::iter::once(name));
    }

    fn finish(&self, done: impl Iterator<Item = Name>) {
        self.names.write(|names| {
            let mut drained = 0;
            for name in done {
                let Some(count) = names.get_mut(&name) else {
                    // It was never counted in, so the number of those that wait must not go down for it either.
                    tracing::warn!("PC renderer: a pipeline was written that nobody waited for: {name:032x}");
                    continue;
                };
                drained += 1;
                *count -= 1;
                if *count == 0 {
                    names.remove(&name);
                }
            }
            // Publish a drained queue only after the writer has updated the on-disk index.
            self.coming_len.fetch_sub(drained, Release);
        });
    }

    fn contains(&self, name: Name, shared_reads: bool) -> bool {
        (!shared_reads || self.coming_len.load(Acquire) != 0) && self.names.read(|names| names.contains_key(&name))
    }
}

#[derive(Default)]
struct Counts {
    found: AtomicU64,
    /// What the driver made anew, written by now or not.
    new: AtomicU64,
    refused: AtomicU64,
    damaged: AtomicU64,
    written: AtomicU64,
    bytes: AtomicU64,
    not_written: AtomicU64,
}

/// Which build of Direct3D this process runs with: when it was built and how large it is. (Windows has one, a program may bring a newer one
/// along, and neither takes what the other wrote.) Zero before there is a device.
fn runtime() -> [u8; 8] {
    // SAFETY: a loaded module begins with its headers, and this one stays loaded for as long as there is a device.
    unsafe {
        let Ok(core) = GetModuleHandleW(w!("D3D12Core.dll")) else { return [0; 8] };
        let at = |offset: usize| core.0.cast::<u8>().add(offset).cast::<u32>().read_unaligned();
        let head = at(0x3c) as usize;
        let mut of = [0; 8];
        of[..4].copy_from_slice(&at(head + 8).to_le_bytes());
        of[4..].copy_from_slice(&at(head + 0x50).to_le_bytes());
        of
    }
}

/// The bytes both files begin with, for the card a device is of, the driver it has now and the Direct3D that made it.
pub(super) fn card(device: &ID3D12Device) -> Result<[u8; HEAD], String> {
    // SAFETY: plain queries.
    let (of, driver) = unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory1().map_err(|e| format!("the list of cards: {e}"))?;
        let adapter: IDXGIAdapter1 = factory.EnumAdapterByLuid(device.GetAdapterLuid()).map_err(|e| format!("the device's card: {e}"))?;
        (adapter.GetDesc1().map_err(|e| format!("the card's description: {e}"))?, adapter.CheckInterfaceSupport(&IDXGIDevice::IID).unwrap_or(0))
    };
    let mut head = [0; HEAD];
    head[..8].copy_from_slice(TAG);
    for (i, word) in [of.VendorId, of.DeviceId, of.SubSysId, of.Revision].into_iter().enumerate() {
        head[8 + 4 * i..][..4].copy_from_slice(&word.to_le_bytes());
    }
    head[24..32].copy_from_slice(&driver.to_le_bytes());
    head[32..40].copy_from_slice(&runtime());
    Ok(head)
}

fn sum(bytes: &[u8]) -> u64 {
    let mut s = Sum::default();
    s.write(bytes);
    s.write_usize(bytes.len());
    s.finish()
}

/// A name for some bytes: FNV-1a in 128 bits. More can be added to one that is there.
pub(super) fn name(from: Name, bytes: &[u8]) -> Name {
    bytes.iter().fold(from, |n, &b| (n ^ Name::from(b)).wrapping_mul(0x0100_0000_0000_0000_0000_013b))
}

/// Where names begin.
pub(super) const NAMELESS: Name = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;

fn entry(name: Name, p: Place) -> [u8; ENTRY] {
    let mut e = [0; ENTRY];
    e[..16].copy_from_slice(&name.to_le_bytes());
    for (i, n) in [p.at, p.len, p.sum].into_iter().enumerate() {
        e[16 + 8 * i..][..8].copy_from_slice(&n.to_le_bytes());
    }
    let all = sum(&e[..40]);
    e[40..].copy_from_slice(&all.to_le_bytes());
    e
}

fn read_entry(e: &[u8; ENTRY]) -> Option<(Name, Place)> {
    let (name, rest) = e.split_first_chunk()?;
    let [at, len, of_blob, all] = *rest.as_chunks().0 else { return None };
    let place = Place { at: u64::from_le_bytes(at), len: u64::from_le_bytes(len), sum: u64::from_le_bytes(of_blob) };
    (u64::from_le_bytes(all) == sum(&e[..40])).then(|| (Name::from_le_bytes(*name), place))
}

fn write_all(file: &File, mut bytes: &[u8], mut at: u64) -> std::io::Result<()> {
    while !bytes.is_empty() {
        let n = file.seek_write(bytes, at)?;
        if n == 0 {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        (bytes, at) = (&bytes[n..], at + n as u64);
    }
    Ok(())
}

fn read_all(file: &File, bytes: &mut [u8], mut at: u64) -> std::io::Result<()> {
    let mut done = 0;
    while done < bytes.len() {
        let n = file.seek_read(&mut bytes[done..], at)?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        (done, at) = (done + n, at + n as u64);
    }
    Ok(())
}

/// Both files begin with `head`.
fn heads(code: &File, list: &File, head: &[u8; HEAD]) -> bool {
    [code, list].iter().all(|f| {
        let mut have = [0; HEAD];
        read_all(f, &mut have, 0).is_ok() && have == *head
    })
}

/// Reads all contiguous, verified entries from `list` that lie within `code`.
fn scan_entries(code: &File, list: &File) -> std::io::Result<(Map<Name, Place>, u64, u64, bool)> {
    let code_len = code.metadata()?.len();
    let list_len = list.metadata()?.len();
    let (mut list_end, mut end) = (HEAD as u64, HEAD as u64);
    let count = list_len.saturating_sub(list_end) / ENTRY as u64;
    // Pre-size for the whole index, but bound speculative allocation for a damaged or sparse list.
    let capacity = count.min(code_len.saturating_sub(end)).min(1 << 20) as usize;
    let mut known = Map::with_capacity_and_hasher(capacity, Default::default());
    let mut entries = vec![0; count.min(READ_ENTRIES as u64) as usize * ENTRY];
    'scan: while list_len.saturating_sub(list_end) >= ENTRY as u64 {
        let bytes = (list_len - list_end).min(entries.len() as u64) as usize;
        let batch = &mut entries[..bytes - bytes % ENTRY];
        read_all(list, batch, list_end)?;
        for e in batch.as_chunks::<ENTRY>().0 {
            let Some((name, p)) = read_entry(e) else { break 'scan };
            if p.at != end || p.len == 0 || p.len > code_len.saturating_sub(end) {
                break 'scan;
            }
            known.insert(name, p);
            end += p.len;
            list_end += ENTRY as u64;
        }
    }
    Ok((known, list_end, end, (list_end, end) != (list_len, code_len)))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Files<'a> {
    code: &'a File,
    list: &'a File,
    end: u64,
    list_end: u64,
}

impl Files<'_> {
    fn write_batches(&mut self, waiting: Receiver<Pending>, folder: &Path, known: &RwLock<Map<Name, Place>>, coming: &Coming, counts: &Counts) {
        let mut code = Vec::with_capacity(BATCH_BYTES);
        let mut list = Vec::with_capacity(ENTRY * BATCH_ENTRIES);
        let mut places = Vec::with_capacity(BATCH_ENTRIES);
        let mut next = None;
        let (mut room, mut since_check, mut intact) = (true, 16, true);
        while let Some(first) = next.take().or_else(|| waiting.recv().ok()) {
            code.clear();
            list.clear();
            places.clear();
            let mut add = |item: &Pending, at: u64| {
                let place = Place { at, len: item.blob.len() as u64, sum: item.sum };
                list.extend_from_slice(&entry(item.name, place));
                places.push((item.name, place));
            };
            add(&first, self.end);
            let bytes = if first.blob.len() >= BATCH_BYTES {
                // Oversize blobs go straight to disk, never grow the scratch buffer.
                &first.blob[..]
            } else {
                code.extend_from_slice(&first.blob);
                // Coalesce even on a fast disk. Bound the delay from the
                // first item, never wait for a full batch, and drain on close.
                let until = Instant::now() + Duration::from_millis(8);
                for _ in 1..BATCH_ENTRIES {
                    let item = waiting.try_recv().ok().or_else(|| waiting.recv_timeout(until.saturating_duration_since(Instant::now())).ok());
                    let Some(item) = item else { break };
                    if item.blob.len() > BATCH_BYTES - code.len() {
                        next = Some(item);
                        break;
                    }
                    add(&item, self.end + code.len() as u64);
                    code.extend_from_slice(&item.blob);
                }
                &code[..]
            };
            if since_check >= 16 {
                room = roomy(folder);
                since_check = 0;
            }
            since_check += places.len();
            // A killed writer leaves at most an unindexed suffix of code and
            // a partial final entry. Never publish an offset before both writes.
            let written = intact && room && match write_all(self.code, bytes, self.end).and_then(|()| write_all(self.list, &list, self.list_end)) {
                Ok(()) => true,
                Err(why) => {
                    tracing::warn!(%why, "PC renderer: could not write a pipeline batch");
                    // Before reusing offsets, discard any prefix of the failed
                    // list append. Otherwise a later short write could expose it.
                    intact = self.list.set_len(self.list_end).is_ok();
                    false
                }
            };
            if written {
                self.end += bytes.len() as u64;
                self.list_end += list.len() as u64;
                known.write().unwrap_or_else(PoisonError::into_inner).extend(places.iter().copied());
                counts.written.fetch_add(places.len() as u64, Relaxed);
                counts.bytes.fetch_add(bytes.len() as u64, Relaxed);
            } else {
                counts.not_written.fetch_add(places.len() as u64, Relaxed);
            }
            coming.finish(places.iter().map(|&(name, _)| name));
        }
    }
}

/// How many stores of other heads are kept beside the one in use: `LARP_PC_RENDER_SHELVES=<n>`, or one under Wine and none on Windows, where the head
/// changes with the driver, which seldom goes back. (A store may have 10 GB.)
fn shelves() -> usize {
    let asked = std::env::var("LARP_PC_RENDER_SHELVES").ok().and_then(|v| v.trim().parse().ok());
    asked.unwrap_or_else(|| crate::panels::f1::base::rig::on_wine().into())
}

/// The store of another head is put aside, not emptied, and one put aside earlier for this head comes back: under Wine the head changes with
/// every build of vkd3d-proton (Proton's updates, a vkd3d of one's own), and going back to one would otherwise compile all of it again. Before the
/// files are opened, because an open file cannot be renamed. What goes wrong here only costs what is kept: `open` begins anew as before.
fn shelve(folder: &Path, head: &[u8; HEAD], most: usize) {
    if most == 0 {
        return;
    }
    let shelf = |of: &[u8], ending: &str| folder.join(format!("pipelines-{:016x}.{ending}", sum(of)));
    let (code, list) = (folder.join(CODE), folder.join(LIST));
    let head_of = |path: &Path| -> Option<[u8; HEAD]> {
        let mut have = [0; HEAD];
        let f = File::open(path).ok()?;
        (f.metadata().ok()?.len() > HEAD as u64 && read_all(&f, &mut have, 0).is_ok()).then_some(have)
    };
    let (Some(had), Some(listed)) = (head_of(&code), head_of(&list)) else {
        return restore(folder, head, &shelf);
    };
    if had == *head && listed == *head {
        return;
    }
    if had == listed {
        let moved = std::fs::rename(&code, shelf(&had, "bin")).and_then(|()| std::fs::rename(&list, shelf(&had, "list")));
        match moved {
            Ok(()) => tracing::info!("PC renderer: the kept pipelines of another driver or Direct3D are put aside ({})", shelf(&had, "bin").display()),
            Err(e) => tracing::warn!("PC renderer: the kept pipelines of another driver or Direct3D could not be put aside, they begin anew: {e}"),
        }
    }
    restore(folder, head, &shelf);
    let mut shelved: Vec<_> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with("pipelines-") && n.ends_with(".bin")))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    shelved.sort();
    while shelved.len() > most {
        let (_, bin) = shelved.remove(0);
        let _ = std::fs::remove_file(bin.with_extension("list"));
        match std::fs::remove_file(&bin) {
            Ok(()) => tracing::info!("PC renderer: the oldest kept pipelines put aside are deleted ({})", bin.display()),
            Err(e) => tracing::warn!("PC renderer: {}: {e}", bin.display()),
        }
    }
}

/// One put aside for this head is taken back, if there is one and nothing is in the way.
fn restore(folder: &Path, head: &[u8; HEAD], shelf: &dyn Fn(&[u8], &str) -> std::path::PathBuf) {
    let (bin, list) = (shelf(head, "bin"), shelf(head, "list"));
    let full = |name: &str| std::fs::metadata(folder.join(name)).is_ok_and(|m| m.len() > HEAD as u64);
    if !bin.exists() || !list.exists() || full(CODE) || full(LIST) {
        return;
    }
    for name in [CODE, LIST] {
        let _ = std::fs::remove_file(folder.join(name));
    }
    match std::fs::rename(&bin, folder.join(CODE)).and_then(|()| std::fs::rename(&list, folder.join(LIST))) {
        Ok(()) => tracing::info!("PC renderer: the kept pipelines of this driver and Direct3D are taken back from {}", bin.display()),
        Err(e) => tracing::warn!("PC renderer: the kept pipelines put aside for this driver could not be taken back: {e}"),
    }
}

impl Compiled {
    /// The files of a folder, for the card and driver `head` names ([`card`]). An error: somebody else writes them, or they cannot be.
    pub(crate) fn open(folder: &Path, head: [u8; HEAD]) -> Result<Compiled, String> {
        Self::open_with(folder, head, super::prepare::fast())
    }

    fn open_with(folder: &Path, head: [u8; HEAD], fast: bool) -> Result<Compiled, String> {
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        shelve(folder, &head, shelves());
        let patience = Patience::of(Duration::from_secs(2));
        let file = |name: &str| {
            let path = folder.join(name);
            let open = || OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(SHARE_READ).open(&path);
            patience.with(open).map_err(|e| format!("{}: {e}", path.display()))
        };
        let (code, list) = (file(CODE)?, file(LIST)?);
        let of = |e: std::io::Error| format!("the kept pipelines in {}: {e}", folder.display());
        let matches = |f: &File| {
            let mut have = [0; HEAD];
            match read_all(f, &mut have, 0) {
                Ok(()) => Ok(have == head),
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(false),
                Err(e) => Err(of(e)),
            }
        };
        // An I/O error is not evidence of a different driver. Leave both files alone in that case.
        if [matches(&code)?, matches(&list)?] != [true; 2] {
            for f in [&code, &list] {
                f.set_len(0).and_then(|()| write_all(f, &head, 0)).map_err(of)?;
            }
        }
        let (known, mut list_end, mut end, incomplete) = scan_entries(&code, &list).map_err(of)?;
        if incomplete {
            tracing::warn!("PC renderer: incomplete pipeline cache in {}, keeping {} whole entries", folder.display(), (list_end - HEAD as u64) / ENTRY as u64);
        }
        code.set_len(end).and_then(|()| list.set_len(list_end)).map_err(of)?;
        let prefix = if end >= 4096 && end <= isize::MAX as u64 && super::dlss_inputs::says("LARP_PC_COMPILED_MMAP") {
            Prefix::map(&code, end).inspect_err(|why| {
                tracing::warn!(%why, "PC renderer: could not map the pipeline cache, using file reads");
            }).ok()
        } else {
            None
        };

        let (code, known, counts) = (Arc::new(code), Arc::new(RwLock::new(known)), Arc::<Counts>::default());
        let coming = Arc::new(Coming::new(fast));
        let thread = std::thread::Builder::new().name("pipelines kept".into());
        let (to_write, writer) = if fast {
            let (send, waiting) = sync_channel(FAST_WAITING);
            let (code, known, coming, counts) = (code.clone(), known.clone(), coming.clone(), counts.clone());
            let folder = folder.to_owned();
            let write = move || {
                let mut files = Files { code: &code, list: &list, end, list_end };
                files.write_batches(waiting, &folder, &known, &coming, &counts);
            };
            (Sink::Batched(send, Arc::default()), thread.spawn(write))
        } else {
            let (send, waiting) = sync_channel::<(Name, Vec<u8>)>(WAITING);
            let (code, known, coming, counts) = (code.clone(), known.clone(), coming.clone(), counts.clone());
            let folder = folder.to_owned();
            let write = move || {
                let mut room = true;
                for (n, (name, blob)) in waiting.into_iter().enumerate() {
                    if n % 16 == 0 {
                        room = roomy(&folder);
                    }
                    let place = Place { at: end, len: blob.len() as u64, sum: sum(&blob) };
                    if room && write_all(&code, &blob, end).and_then(|()| write_all(&list, &entry(name, place), list_end)).is_ok() {
                        (end, list_end) = (end + place.len, list_end + ENTRY as u64);
                        known.write().unwrap_or_else(|e| e.into_inner()).insert(name, place);
                        counts.written.fetch_add(1, Relaxed);
                        counts.bytes.fetch_add(place.len, Relaxed);
                    } else {
                        // (No room, most likely. The next one goes to the same place.)
                        counts.not_written.fetch_add(1, Relaxed);
                    }
                    coming.end(name);
                }
            };
            (Sink::Direct(send), thread.spawn(write))
        };
        let writer = writer.map_err(|e| format!("a thread for pipelines: {e}"))?;
        let shared_reads = super::dlss_inputs::says("LARP_PC_PSO_SHARED_READS");
        Ok(Compiled { prefix, code, known, shared_reads, coming, to_write: Some(to_write), writer: Some(writer), counts })
    }

    /// Opens an existing cache read-only when another program holds it (antivirus, backup, or an earlier start).
    /// Leaves `prefix` unmapped so an external truncation cannot fault on read; every blob is checksum-verified.
    pub(crate) fn open_to_read(folder: &Path, head: [u8; HEAD]) -> Result<Compiled, String> {
        let file = |name: &str| {
            let path = folder.join(name);
            OpenOptions::new().read(true).share_mode(SHARE_ALL).open(&path).map_err(|e| format!("{}: {e}", path.display()))
        };
        let (code, list) = (file(CODE)?, file(LIST)?);
        if !heads(&code, &list, &head) {
            return Err(format!("the kept pipelines in {}: of another card, driver or Direct3D", folder.display()));
        }
        let (known, ..) = scan_entries(&code, &list).map_err(|e| format!("the kept pipelines in {}: {e}", folder.display()))?;
        let shared_reads = super::dlss_inputs::says("LARP_PC_PSO_SHARED_READS");
        Ok(Compiled {
            prefix: None,
            code: Arc::new(code),
            known: Arc::new(RwLock::new(known)),
            shared_reads,
            coming: Arc::new(Coming::new(false)),
            to_write: None,
            writer: None,
            counts: Arc::default(),
        })
    }

    /// Whether newly compiled pipelines are persisted (`Compiled::open`); false for `Compiled::open_to_read`.
    pub(crate) fn keeps(&self) -> bool {
        self.to_write.is_some()
    }

    // Keep the index locked only for the lookup. File reads and checksums can run concurrently in both modes.
    fn lookup<T>(&self, read: impl FnOnce(&Map<Name, Place>) -> T) -> T {
        if self.shared_reads {
            read(&self.known.read().unwrap_or_else(|e| e.into_inner()))
        } else {
            read(&self.known.write().unwrap_or_else(|e| e.into_inner()))
        }
    }

    /// Something is kept under a name, or will be soon.
    pub(crate) fn has(&self, name: Name) -> bool {
        self.coming.contains(name, self.shared_reads) || self.lookup(|known| known.contains_key(&name))
    }

    /// What was made under a name.
    pub(super) fn get(&self, name: Name) -> Option<Vec<u8>> {
        let place = self.lookup(|known| known.get(&name).copied())?;
        let mut blob = Vec::new();
        if let Err(why) = blob.try_reserve_exact(place.len as usize) {
            tracing::warn!("PC renderer: cannot read {} bytes of a kept pipeline: {why}", place.len);
            return None;
        }
        let read = if let Some(bytes) = self.prefix.as_ref().and_then(|p| p.get(place)) {
            blob.extend_from_slice(bytes);
            true
        } else {
            blob.resize(place.len as usize, 0);
            read_all(&self.code, &mut blob, place.at).is_ok()
        };
        if !read || sum(&blob) != place.sum {
            self.counts.damaged.fetch_add(1, Relaxed);
            return None;
        }
        self.counts.found.fetch_add(1, Relaxed);
        Some(blob)
    }

    /// The driver did not take what was kept: it is made anew, and that is kept in its place.
    pub(super) fn refused(&self) {
        self.counts.refused.fetch_add(1, Relaxed);
    }

    /// Keeps what was made. It is written soon.
    pub(super) fn put(&self, name: Name, blob: Vec<u8>) {
        self.counts.new.fetch_add(1, Relaxed);
        if blob.is_empty() {
            self.counts.not_written.fetch_add(1, Relaxed);
            return;
        }
        self.coming.begin(name);
        let sent = match &self.to_write {
            Some(Sink::Direct(send)) => send.send((name, blob)).is_ok(),
            Some(Sink::Batched(send, budget)) => {
                let checksum = sum(&blob);
                let permit = budget.reserve(blob.capacity());
                send.send(Pending { name, blob, sum: checksum, _permit: permit }).is_ok()
            }
            None => false,
        };
        if !sent {
            self.coming.end(name);
            self.counts.not_written.fetch_add(1, Relaxed);
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.lookup(Map::len)
    }

    /// How many the driver made anew since this was opened.
    pub(super) fn new_ones(&self) -> u64 {
        self.counts.new.load(Relaxed)
    }

    pub(super) fn not_written(&self) -> u64 {
        self.counts.not_written.load(Relaxed)
    }

    pub(crate) fn line(&self) -> String {
        let c = &self.counts;
        let n = |v: &AtomicU64| v.load(Relaxed);
        format!(
            "{} kept on disk; {} found there ({} refused by the driver, {} damaged), {} written ({} MiB), {} not",
            self.len(),
            n(&c.found),
            n(&c.refused),
            n(&c.damaged),
            n(&c.written),
            n(&c.bytes) >> 20,
            n(&c.not_written)
        )
    }

    /// No producers remain. Include failures from the last buffered batch.
    pub(super) fn close(&mut self) -> bool {
        drop(self.to_write.take());
        if let Some(w) = self.writer.take() && w.join().is_err() {
            tracing::warn!("PC renderer: pipeline writer panicked");
            return false;
        }
        self.not_written() == 0
    }
}

impl Drop for Compiled {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// An empty folder of its own for a test.
    pub(in crate::render) fn folder(name: &str) -> std::path::PathBuf {
        let at = std::env::temp_dir().join("tequila_pc_render_test").join(format!("{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        at
    }

    fn blob(n: u8, len: usize) -> Vec<u8> {
        (0..len).map(|i| (i as u8).wrapping_mul(13) ^ n).collect()
    }

    /// The store of another head is put aside and comes back with that head, and no more are kept than asked for. With none, it begins anew as ever.
    #[test]
    fn the_store_of_another_head_is_put_aside_and_comes_back() {
        let at = folder("compiled-shelf");
        let heads = [[1; HEAD], [2; HEAD], [3; HEAD]];
        let fill = |head: [u8; HEAD]| {
            for name in [CODE, LIST] {
                std::fs::write(at.join(name), [&head[..], &[head[0]; 100]].concat()).unwrap();
            }
        };
        let in_use = || std::fs::read(at.join(CODE)).ok().map(|b| b[0]);
        let aside = || std::fs::read_dir(&at).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("pipelines-")).count();
        std::fs::create_dir_all(&at).unwrap();
        fill(heads[0]);
        shelve(&at, &heads[1], 0);
        assert_eq!((in_use(), aside()), (Some(1), 0), "none are kept: nothing moves");
        shelve(&at, &heads[0], 1);
        assert_eq!((in_use(), aside()), (Some(1), 0), "it is this head's already");
        shelve(&at, &heads[1], 1);
        assert_eq!((in_use(), aside()), (None, 2), "the blobs and the list are put aside");
        fill(heads[1]);
        shelve(&at, &heads[0], 1);
        assert_eq!((in_use(), aside()), (Some(1), 2), "the first is back, the second aside");
        shelve(&at, &heads[2], 1);
        assert_eq!((in_use(), aside()), (None, 2), "one is kept");
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn startup_prefix_survives_appends_and_releases_the_file_on_drop() {
        use std::io::Seek;
        let at = folder("compiled-mapped");
        let head = [3; HEAD];
        let old = blob(1, 65_537);
        let end = (HEAD + old.len()) as u64;
        let mapped = super::super::dlss_inputs::says("LARP_PC_COMPILED_MMAP");
        for fast in [false, true] {
            let open = || Compiled::open_with(&at, head, fast).unwrap();
            {
                let cache = open();
                assert!(cache.prefix.is_none());
                cache.put(1, old.clone());
            }
            let mut cache = open();
            assert_eq!(cache.prefix.as_ref().map(|p| p.len as u64), mapped.then_some(end));
            // On Windows seek_read advances this handle's file pointer. A mapped hit must not.
            let mut handle = &*cache.code;
            handle.rewind().unwrap();
            assert_eq!(cache.get(1).as_ref(), Some(&old));
            assert_eq!(handle.stream_position().unwrap(), if mapped { 0 } else { end });
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    for n in 2..=64 {
                        cache.put(n, blob(n as u8, 4097));
                    }
                });
                for _ in 0..32 {
                    assert_eq!(cache.get(1).as_ref(), Some(&old));
                }
            });
            cache.put(1, blob(99, 39));
            assert!(cache.close());
            assert_eq!(cache.prefix.as_ref().map(|p| p.len as u64), mapped.then_some(end));
            assert_eq!(cache.get(1), Some(blob(99, 39)));
            assert!((2..=64).all(|n| cache.get(n) == Some(blob(n as u8, 4097))));
            drop(cache);
            {
                let cache = open();
                assert_eq!(cache.get(1), Some(blob(99, 39)));
                assert_eq!(cache.get(64), Some(blob(64, 4097)));
            }
            // Windows refuses truncation while a view is still mapped.
            File::create(at.join(CODE)).unwrap();
            std::fs::remove_dir_all(&at).unwrap();
        }
    }

    #[test]
    fn batched_appends_match_direct_bytes_and_recover_only_complete_entries() {
        let direct = folder("compiled-direct");
        let fast = folder("compiled-fast");
        let head = [9; HEAD];
        let last = 2 * BATCH_ENTRIES as Name + 3;
        for (at, mode) in [(&direct, false), (&fast, true)] {
            let cache = Compiled::open_with(at, head, mode).unwrap();
            for n in 0..last {
                cache.put(n, blob(n as u8, 97 + n as usize));
            }
            cache.put(7, vec![77; BATCH_BYTES + 1]);
            cache.put(8, vec![88; 37]);
        }
        for file in [CODE, LIST] {
            assert!(std::fs::read(direct.join(file)).unwrap() == std::fs::read(fast.join(file)).unwrap());
        }
        let cut = |file: &str, bytes: usize| {
            let f = OpenOptions::new().write(true).open(fast.join(file)).unwrap();
            f.set_len(f.metadata().unwrap().len() - bytes as u64).unwrap();
        };
        let open = || Compiled::open_with(&fast, head, true).unwrap();
        cut(LIST, 1);
        {
            let cache = open();
            assert_eq!(cache.len(), last as usize);
            assert_eq!(cache.get(7).unwrap().len(), BATCH_BYTES + 1);
            assert_eq!(cache.get(8), Some(blob(8, 105)));
        }
        cut(CODE, 1);
        {
            let cache = open();
            assert_eq!(cache.get(7), Some(blob(7, 104)));
            cache.put(8, vec![9; 33]);
        }
        assert_eq!(open().get(8), Some(vec![9; 33]));
        std::fs::remove_dir_all(direct).unwrap();
        std::fs::remove_dir_all(fast).unwrap();
    }

    #[test]
    fn concurrent_coming_never_loses_a_name_during_batch_publication() {
        let at = folder("compiled-coming");
        let mut cache = Compiled::open_with(&at, [9; HEAD], true).unwrap();
        std::thread::scope(|s| {
            let cache = &cache;
            for worker in 0..8 {
                s.spawn(move || {
                    for i in 0..512 {
                        let name = worker * 512 + i;
                        cache.put(name, name.to_le_bytes().to_vec());
                        cache.put(5000, vec![worker as u8]);
                        assert!(cache.has(name) && cache.has(5000));
                    }
                });
            }
        });
        assert!(cache.close());
        assert_eq!(cache.coming.coming_len.load(Acquire), 0);
        assert!(cache.coming.names.read(Map::is_empty));
        assert_eq!((cache.len(), cache.not_written()), (4097, 0));
        assert_eq!(cache.counts.written.load(Relaxed), 8192);
        assert!((0..4096).all(|name: Name| cache.get(name).as_deref() == Some(&name.to_le_bytes()[..])));
        drop(cache);
        std::fs::remove_dir_all(at).unwrap();
    }

    #[test]
    fn the_byte_limit_allows_one_oversize_blob_and_releases_on_disconnect() {
        let budget = Arc::<Budget>::default();
        let permit = budget.reserve(QUEUED_BYTES + 1);
        assert_eq!(*lock(&budget.bytes), QUEUED_BYTES);
        drop(permit);
        let (send, receive) = sync_channel(1);
        send.send(budget.reserve(1024)).unwrap();
        drop(receive);
        assert_eq!(*lock(&budget.bytes), 0);
    }

    #[test]
    fn replacements_stay_pending_until_the_last_completion_even_on_send_failure() {
        let at = folder("compiled-pending");
        let mut cache = Compiled::open(&at, [7; HEAD]).unwrap();
        drop(cache.to_write.take());
        cache.writer.take().unwrap().join().unwrap();
        for shared in [true, false] {
            cache.shared_reads = shared;
            cache.coming.begin(1);
            cache.coming.begin(1);
            cache.coming.end(1);
            cache.put(1, vec![3]);
            assert_eq!(cache.coming.coming_len.load(Acquire), 1);
            assert!(cache.has(1) && !cache.has(2));
            cache.coming.end(1);
            assert_eq!(cache.coming.coming_len.load(Acquire), 0);
            assert!(!cache.has(1));
        }
        assert_eq!(cache.not_written(), 2);
        assert!(!cache.close());
        drop(cache);
        std::fs::remove_dir_all(at).unwrap();
    }

    #[test]
    fn both_index_modes_publish_the_same_blobs() {
        let at = folder("compiled-index");
        {
            let cache = Compiled::open(&at, [7; HEAD]).unwrap();
            cache.put(1, vec![3; 256]);
        }
        let mut cache = Compiled::open(&at, [7; HEAD]).unwrap();
        for shared in [false, true] {
            cache.shared_reads = shared;
            assert_eq!(cache.len(), 1);
            assert!(cache.has(1) && !cache.has(2));
            assert_eq!(cache.get(1), Some(vec![3; 256]));
            if shared {
                cache.lookup(|_| assert!(cache.known.try_read().is_ok()));
            }
        }
        drop(cache);
        std::fs::remove_dir_all(at).unwrap();
    }

    #[test]
    fn a_bad_append_after_a_full_batch_cannot_replace_a_valid_pipeline() {
        let at = folder("compiled-batches");
        let head = [7; HEAD];
        let open = || Compiled::open(&at, head).unwrap();
        drop(open());
        let mut code = head.to_vec();
        let mut list = head.to_vec();
        let last = READ_ENTRIES as Name;
        for n in 0..=last {
            let blob = (n as u32).to_le_bytes();
            list.extend(entry(n, Place { at: code.len() as u64, len: 4, sum: sum(&blob) }));
            code.extend(blob);
        }
        let end = code.len() as u64;
        for bad in [
            Place { at: end, len: 0, sum: sum(&[]) },
            Place { at: HEAD as u64, len: 4, sum: sum(&[0; 4]) },
            Place { at: end, len: u64::MAX, sum: 0 },
        ] {
            std::fs::write(at.join(CODE), &code).unwrap();
            std::fs::write(at.join(LIST), [&list[..], &entry(last, bad), &[1; 9]].concat()).unwrap();
            let kept = open();
            assert_eq!(kept.len(), READ_ENTRIES + 1);
            assert_eq!(kept.get(last), Some((last as u32).to_le_bytes().to_vec()));
            assert_eq!(std::fs::metadata(at.join(LIST)).unwrap().len(), list.len() as u64);
            assert_eq!(std::fs::metadata(at.join(CODE)).unwrap().len(), end);
        }
        std::fs::remove_dir_all(at).unwrap();
    }

    #[test]
    fn what_was_made_is_there_the_next_time() {
        let at = folder("compiled");
        let head = |driver: u8| {
            let mut h = [7; HEAD];
            h[30] = driver;
            h
        };
        let open = |driver| Compiled::open(&at, head(driver)).expect("the files");
        let kept = open(1);
        assert!(kept.len() == 0 && kept.get(5).is_none());
        (1..=20u8).for_each(|n| kept.put(n.into(), blob(n, 1000 * usize::from(n))));
        kept.put(3, blob(99, 77));
        kept.put(21, Vec::new());
        // Two at once would write over each other.
        assert!(Compiled::open(&at, head(1)).is_err());
        println!("{}", kept.line());
        drop(kept);

        // Another program holds the files read-only (e.g. a scanner or copy tool): read what is there without modifying them.
        let theirs = [CODE, LIST].map(|name| OpenOptions::new().read(true).share_mode(SHARE_READ).open(at.join(name)).unwrap());
        let sizes = || [CODE, LIST].map(|name| std::fs::metadata(at.join(name)).unwrap().len());
        let before = sizes();
        assert!(Compiled::open(&at, head(1)).is_err());
        let read = Compiled::open_to_read(&at, head(1)).expect("the files, to read");
        assert!(!read.keeps() && read.prefix.is_none() && read.len() == 20 && read.get(19) == Some(blob(19, 19_000)) && read.get(3) == Some(blob(99, 77)));
        read.put(22, blob(22, 100));
        assert!(!read.has(22) && read.not_written() == 1);
        assert!(Compiled::open_to_read(&at, head(2)).is_err(), "another driver's");
        drop((read, theirs));
        assert_eq!(sizes(), before);
        assert!(Compiled::open_to_read(&at.join("none"), head(1)).is_err());
        assert!(open(1).keeps());

        let all = |kept: &Compiled, count: usize| {
            assert_eq!(kept.len(), count);
            for n in 1..=count as u8 {
                let want = if n == 3 { blob(99, 77) } else { blob(n, 1000 * usize::from(n)) };
                assert!(kept.has(n.into()) && kept.get(n.into()) == Some(want), "blob {n}");
            }
        };
        all(&open(1), 20);
        // A run was killed while it wrote an entry; another while it wrote a blob. What was whole before stays, what comes goes behind it.
        let size = |name: &str| std::fs::metadata(at.join(name)).unwrap().len();
        let cut = |name: &str, to: u64| OpenOptions::new().write(true).open(at.join(name)).unwrap().set_len(to).unwrap();
        cut(LIST, size(LIST) - ENTRY as u64 - 9);
        let kept = open(1);
        // (The last two entries were the third blob's second one, and half of the twentieth's.)
        assert_eq!((kept.len(), kept.get(3), kept.get(19).is_some()), (19, Some(blob(3, 3000)), true));
        kept.put(3, blob(99, 77));
        kept.put(20, blob(20, 20_000));
        drop(kept);
        cut(CODE, size(CODE) - 1);
        let kept = open(1);
        assert_eq!((kept.len(), kept.get(3)), (19, Some(blob(99, 77))));
        kept.put(20, blob(20, 20_000));
        drop(kept);
        all(&open(1), 20);

        // A blob that is not what was written is none.
        let place = open(1).lookup(|all| all[&7]);
        let code = OpenOptions::new().write(true).open(at.join(CODE)).unwrap();
        write_all(&code, &[1, 2, 3], place.at + 500).unwrap();
        drop(code);
        let kept = open(1);
        assert!(kept.get(7).is_none() && kept.get(8).is_some() && kept.counts.damaged.load(Relaxed) == 1);
        drop(kept);
        // Another driver: nothing of it is of use.
        assert_eq!(open(2).len(), 0);
        assert_eq!((size(CODE), size(LIST)), (HEAD as u64, HEAD as u64));
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn a_head_names_the_card_its_driver_and_the_build_of_direct3d() {
        let Some(gpu) = crate::render::testgpu::Gpu::get() else { return };
        let head = card(&gpu.device).unwrap();
        println!("{head:02x?}");
        assert!(head[8..32].iter().any(|&b| b != 0));
        assert!(runtime()[..4] != [0; 4] && runtime()[4..] != [0; 4]);
        assert_eq!((&head[..8], &head[32..40], &head[40..]), (&TAG[..], &runtime()[..], &[0; HEAD - 40][..]));
    }

    #[test]
    fn names_differ_with_every_byte() {
        let of = |bytes: &[u8]| name(NAMELESS, bytes);
        let base = blob(1, 1200);
        let mut names: Vec<Name> = (0..base.len()).map(|i| { let mut b = base.clone(); b[i] ^= 1; of(&b) }).collect();
        names.extend([of(&base), of(&base[1..]), of(&base[..1199]), of(&[])]);
        let all = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), all);
        assert_eq!(name(of(&base[..100]), &base[100..]), of(&base));
        // The published numbers of FNV-1a.
        assert_eq!((of(b""), of(b"a")), (0x6c62272e07bb014262b821756295c58d, 0xd228cb696f1a8caf78912b704e4a8964));
    }
}
