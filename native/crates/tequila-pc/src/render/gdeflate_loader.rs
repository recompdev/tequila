//! Streamed textures straight from a cache on the disk: DirectStorage reads GDeflate streams and the card unpacks them into the texture itself. Or,
//! with `LARP_PC_FAST_CACHE_CODEC=lz4`, DirectStorage reads, [`super::fast_unpack`] unpacks with the processor, and the card only copies.
//!
//! Off unless `LARP_PC_GDEFLATE_CACHE=1`. Then the engine's question whether it has to read a set of levels ([`wants_reads`]) is answered here
//! as well. There are two ways:
//!
//! * The cache has all of the levels ([`Route::Cache`]): the engine reads nothing. The change goes through the books of [`super::files`] as if its
//!   bytes had come, and [`super::files_card`]'s worker hands the requests to DirectStorage where it would have recorded copies of rows.
//! * Anything else ([`Route::Live`]): the engine reads the game's files as it always does. What the cache merely lacks is noted for whoever fills it
//!   ([`next_wanted`]); what a mod replaced is not.
//!
//! The decision is made from what is in memory, before the engine has asked for a byte, so a miss costs no wait.
//!
//! When a texture is ready: every list that the files' queue runs waits on the card for the fence of the DirectStorage requests made before it
//! ([`Loader::close`]), and only then is the files' own fence signalled. So nothing that goes by that fence (showing a texture, copying its levels
//! into the next one, giving its memory back) can come before DirectStorage is through, and no thread of the processor waits for it. The fence
//! passes for failed requests too, so the status of the batch is read before anything is shown ([`Loader::settled`]). What failed is unpacked by
//! the processor from the same file, and not taken from the cache again in this run.
//!
//! What a [`Store`] has to keep for a texture: each level as one stream of its own in this run's [`Format`], of rows that begin on multiples of 256 bytes, the last
//! one with its padding or without. (What `GetCopyableFootprints` says of that one level is without.)
//!
//! DirectStorage does not hold on to the files its requests name: one that is closed too early gives `0x80070006`, or the bytes of whichever file was
//! opened next. So each stays open until the fence of the last batch that reads it has passed ([`OpenFiles`]), however many others were opened since.
//!
//! The queue of requests with batches, a status and a fence each is after EngineHook (SavageCore, `crates/enginehook-d3d12/src/storage/`), and that
//! a miss reads the original files after EngineHook-Revamped (Volteone, `crates/enginehook-adapter/src/dstorage/tern.rs`), both GPL-3.0-or-later.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D12::{D3D12_FENCE_FLAG_NONE, ID3D12Device, ID3D12Fence, ID3D12Resource};
use windows::core::Interface;

use super::fast_codec::Format;
use super::files::{Files, Landing};
use super::files_tiles::{self as tiles, Rows};
use super::handle_api::{self, Content, Range};
use super::limit::{self, Pressure};

/// Requests on their way at most. With a status and a signal each they are fewer entries than the queue has, so handing one over never blocks.
const UNDERWAY: u32 = 2048;
const CAPACITY: u16 = 8192;
/// Places for a batch's status. Every batch that is not settled has a request on its way, so no two such batches share one.
const STATUSES: u32 = UNDERWAY + 2;
/// Memory on the card that DirectStorage unpacks from, on cards of up to 10 GiB and on others. No level may be larger.
const STAGING: [u32; 2] = [16 << 20, 32 << 20];
const SMALL_CARD: u64 = 10 << 30;
/// Textures the cache lacks that are noted at most.
const WANTED: usize = 4096;
/// Files of the cache that stay open. (More do while DirectStorage reads them: [`OpenFiles`].)
const OPEN: usize = 64;
/// Textures nobody has any more that stay whole for the next ones like them ([`Ring`]): bytes of one, of all, how many, and for how long.
pub(super) const RING_ONE: u64 = 8 << 20;
const RING_BYTES: u64 = 64 << 20;
const RING_MOST: usize = 64;
const RING_RESTS: Duration = Duration::from_secs(5);

const PITCH: u32 = windows::Win32::Graphics::Direct3D12::D3D12_TEXTURE_DATA_PITCH_ALIGNMENT;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn asked_for(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

/// `LARP_PC_GDEFLATE_CACHE=1`. Unset or anything else: nothing here is made, loaded or kept.
pub(crate) fn on() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| asked_for(std::env::var("LARP_PC_GDEFLATE_CACHE").ok().as_deref()));
    *ON
}

/// Trusted directory holding `dstorage.dll` and `dstoragecore.dll`: `LARP_PC_DSTORAGE_DIR` if set,
/// else beside the executable (or its parent if launched from a `native/` subfolder).
pub(crate) fn dstorage_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("LARP_PC_DSTORAGE_DIR").filter(|v| !v.is_empty()).map(PathBuf::from) {
        return dir.is_absolute().then_some(dir);
    }
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_owned();
    if !exe_dir.is_absolute() {
        return None;
    }
    if exe_dir.join("dstorage.dll").is_file() && exe_dir.join("dstoragecore.dll").is_file() {
        return Some(exe_dir);
    }
    if let Some(parent) = exe_dir.parent().filter(|p| p.is_absolute())
        && parent.join("dstorage.dll").is_file()
        && parent.join("dstoragecore.dll").is_file()
    {
        return Some(parent.to_owned());
    }
    Some(exe_dir)
}

// ---- The cache on the disk.

/// A set of levels the engine wants: those of a file's texture from `first` on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Ask {
    pub(crate) content: Content,
    /// The whole texture as the engine describes it, without its padding ([`tiles::key`]).
    pub(crate) key: [u32; 14],
    pub(crate) first: u32,
}

/// One level in a file of the cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Region {
    /// Which of [`Entry::files`].
    pub(crate) file: u16,
    pub(crate) offset: u64,
    /// Bytes of the stream, and of what comes out of it.
    pub(crate) stored: u32,
    pub(crate) raw: u32,
}

/// What the cache has of a texture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) files: Vec<PathBuf>,
    /// By the file's level.
    pub(crate) levels: Vec<Option<Region>>,
}

pub(crate) enum Found {
    Here(Arc<Entry>),
    Missing,
    /// A mod brings this texture: the cache has the game's own.
    Modded,
}

/// A cache on the disk.
pub(crate) trait Store: Send + Sync {
    /// Asked on the title's streaming thread: it goes by what is in memory. A file named here stays as it is for as long as somebody has the entry.
    fn find(&self, ask: &Ask) -> Found;
    /// The stream of a region, if it is what was written there. Only the worker asks, after DirectStorage failed. (The processor's decoder trusts
    /// what it gets, so whoever answers checks the bytes.)
    fn stored(&self, entry: &Entry, region: &Region) -> Option<Vec<u8>>;
}

static STORE: OnceLock<Arc<dyn Store>> = OnceLock::new();

/// From here on this one is asked. `false`: another one is already.
pub(crate) fn serve(store: Arc<dyn Store>) -> bool {
    STORE.set(store).is_ok()
}

/// Textures the engine wanted and the cache lacks, each once.
#[derive(Default)]
struct Wanted {
    all: Mutex<(VecDeque<Ask>, HashSet<Ask>)>,
    some: Condvar,
    dropped: AtomicU64,
}

impl Wanted {
    /// (On the title's streaming thread: when somebody else is at it, or there are too many, this one is for another time.)
    fn note(&self, ask: Ask) {
        let Ok(mut all) = self.all.try_lock() else {
            self.dropped.fetch_add(1, Relaxed);
            return;
        };
        let (queue, known) = &mut *all;
        if queue.len() >= WANTED {
            self.dropped.fetch_add(1, Relaxed);
        } else if known.insert(ask) {
            queue.push_back(ask);
            self.some.notify_one();
        }
    }

    fn next(&self, limit: Duration) -> Option<Ask> {
        let all = lock(&self.all);
        let (mut all, _) = self.some.wait_timeout_while(all, limit, |(queue, _)| queue.is_empty()).unwrap_or_else(|e| e.into_inner());
        let ask = all.0.pop_front()?;
        // (It may be asked for again once it is written, or given up.)
        all.1.remove(&ask);
        Some(ask)
    }
}

/// The next texture for the cache to take in. Waits for one until `limit` is over. (For a thread in the background.)
#[allow(dead_code, reason = "whoever fills the cache calls it")]
pub(crate) fn next_wanted(limit: Duration) -> Option<Ask> {
    with(|l| l.wanted.next(limit)).flatten()
}

// ---- Which way a texture comes.

/// Why the engine reads the game's files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Live {
    /// Nothing that could be in the cache: the processor looks at it, it has slices, or nobody knows which file it is of.
    Other,
    NoStore,
    Missing,
    Modded,
    /// The card has no memory to spare.
    Pressure,
    /// Enough is on its way.
    Busy,
    /// It failed in this run, or is not what the texture's description says.
    Broken,
}

const LIVES: usize = Live::Broken as usize + 1;

#[allow(dead_code, reason = "only tests look at why a texture is read live")]
pub(super) enum Route {
    Cache(Supply),
    Live(Live),
}

/// A level on its way: which part of the texture it is, where it lies in the file, and its rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Part {
    pub(super) level: u32,
    pub(super) part: u32,
    pub(super) region: Region,
    pub(super) rows: Rows,
}

/// Counts requests on their way for as long as it lives.
struct Ticket(Arc<AtomicU32>, u32);

impl Ticket {
    fn take(all: &Arc<AtomicU32>, n: u32) -> Option<Ticket> {
        all.try_update(Relaxed, Relaxed, |now| now.checked_add(n).filter(|&n| n <= UNDERWAY)).ok()?;
        Some(Ticket(all.clone(), n))
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.0.fetch_sub(self.1, Relaxed);
    }
}

/// What DirectStorage brings of a texture.
pub(super) struct Supply {
    ask: Ask,
    entry: Arc<Entry>,
    /// Those of the texture's levels that are wanted ([`Supply::takes`]).
    parts: Vec<Part>,
    /// The batch they are in (0: they were not handed over).
    batch: u64,
    /// Some could not be.
    refused: bool,
    _ticket: Ticket,
}

impl Supply {
    /// Takes the levels that are `wanted`: (level, part of the texture, rows). Bytes of their rows. `None`: one of them is not there.
    pub(super) fn takes(&mut self, wanted: impl Iterator<Item = (u32, u32, Rows)>) -> Option<u64> {
        let mut bytes = 0;
        for (level, part, rows) in wanted {
            let region = (*self.entry.levels.get(level as usize)?).filter(|r| fits(r, &rows))?;
            self.parts.push(Part { level, part, region, rows });
            bytes += rows.bytes();
        }
        Some(bytes)
    }
}

/// Bytes of a level as the card's own description of its rows counts them.
pub(super) fn raw_len(rows: &Rows) -> u64 {
    rows.bytes() - u64::from(rows.pitch - rows.row)
}

fn fits(region: &Region, rows: &Rows) -> bool {
    region.stored > 0 && [raw_len(rows), rows.bytes()].contains(&u64::from(region.raw))
}

/// What came of a batch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Came {
    /// The fence passed, and every request of it is there.
    Ready,
    /// The fence has not passed.
    Early,
    Failed(i32),
    /// The card is gone.
    Lost,
}

/// What the loader needs of DirectStorage.
pub(super) trait Wire: Send + Sync {
    /// Drop an idle handle only after the last batch that uses it has completed.
    fn release_file(&self, _path: &Path) -> bool {
        false
    }
    /// Asks for a level to be read and unpacked into a part of a texture.
    fn request(&self, path: &Path, region: Region, into: &ID3D12Resource, part: u32) -> Result<(), String>;
    /// Ends a batch: where its status goes, and the fence's value after it. All that was asked for goes now.
    fn close(&self, status: u32, value: u64);
    fn reached(&self) -> u64;
    fn status(&self, status: u32) -> i32;
    fn fence(&self) -> Option<&ID3D12Fence>;
    /// Waits on this thread.
    fn wait(&self, value: u64);
    /// The same with the processor.
    fn unpack(&self, stored: &[u8], raw: usize) -> Option<Vec<u8>>;
    /// The largest level it takes.
    fn most(&self) -> u32;
    /// Files that are open, and the most there were.
    fn files(&self) -> [usize; 2] {
        [0; 2]
    }
    fn format(&self) -> Format {
        Format::GDeflate
    }
    /// What the processor did of it.
    fn said(&self) -> String {
        String::new()
    }
    /// Files open for batches, those of the one that is not ended too.
    #[cfg(test)]
    fn held(&self) -> usize {
        0
    }
}

#[derive(Default)]
struct Batches {
    /// The last one that was ended, and whether there is another.
    ended: u64,
    open: bool,
}

/// Of what the engine was given a handle for.
#[derive(Clone, Copy)]
struct Handed {
    ask: Ask,
}

#[derive(Default)]
struct Counts {
    cache: AtomicU64,
    bytes: AtomicU64,
    lives: [AtomicU64; LIVES],
    batches: AtomicU64,
    failed: AtomicU64,
}

pub(super) struct Loader {
    wire: Box<dyn Wire>,
    /// Another store than [`STORE`].
    store: OnceLock<Arc<dyn Store>>,
    handed: Mutex<HashMap<u64, Handed>>,
    wanted: Wanted,
    broken: Mutex<HashSet<(Content, [u32; 14])>>,
    underway: Arc<AtomicU32>,
    batches: Mutex<Batches>,
    /// How far the fence was when somebody last looked. (Once the card is gone it says nothing any more.)
    seen: AtomicU64,
    counts: Counts,
}

static SHARED: OnceLock<Arc<Loader>> = OnceLock::new();

/// A retired segment must not stay pinned until enough other files displace it.
pub(super) fn release_file(path: &Path) -> bool {
    SHARED.get().is_some_and(|loader| loader.wire.release_file(path))
}

#[cfg(test)]
thread_local! {
    /// The loader of a test, for its thread alone.
    static HERE: RefCell<Option<Arc<Loader>>> = const { RefCell::new(None) };
}

/// Asks the loader, if there is one.
fn with<R>(what: impl FnOnce(&Loader) -> R) -> Option<R> {
    #[cfg(test)]
    if let Some(here) = HERE.with_borrow(Option::clone) {
        return Some(what(&here));
    }
    if !on() {
        return None;
    }
    SHARED.get().map(|l| what(l))
}

/// The loader for this card, if the player wants one and DirectStorage is there. Once: the first card has it.
pub(super) fn open(device: &ID3D12Device) -> Option<Arc<Loader>> {
    if !on() || SHARED.get().is_some() {
        return None;
    }
    let [_, room] = super::card::seen();
    let room = if room == 0 { super::card_memory() } else { room };
    let staging = STAGING[usize::from(room > SMALL_CARD)];
    let format = Format::asked();
    match direct::Direct::open(device, staging, format) {
        Ok(wire) => {
            tracing::info!("PC renderer: textures may come from the {} cache (LARP_PC_GDEFLATE_CACHE=1): {}", format.name(), wire.said);
            let loader = Arc::new(Loader::over(Box::new(wire)));
            SHARED.set(loader.clone()).is_ok().then_some(loader)
        }
        Err(why) => {
            tracing::warn!("PC renderer: LARP_PC_GDEFLATE_CACHE=1, but {why}: every texture is read from the game's files");
            None
        }
    }
}

impl Loader {
    fn over(wire: Box<dyn Wire>) -> Loader {
        Loader {
            wire,
            store: OnceLock::new(),
            handed: Mutex::default(),
            wanted: Wanted::default(),
            broken: Mutex::default(),
            underway: Arc::default(),
            batches: Mutex::default(),
            seen: AtomicU64::new(0),
            counts: Counts::default(),
        }
    }

    fn store(&self) -> Option<&Arc<dyn Store>> {
        self.store.get().or_else(|| STORE.get())
    }

    /// Which way the levels come that `handle` wants now.
    fn route(&self, handle: u64, pressure: Pressure) -> Route {
        let route = self.routed(handle, pressure);
        if let Err(why) = route {
            self.counts.lives[why as usize].fetch_add(1, Relaxed);
        }
        route.map_or_else(Route::Live, Route::Cache)
    }

    fn routed(&self, handle: u64, pressure: Pressure) -> Result<Supply, Live> {
        let Handed { ask } = lock(&self.handed).get(&handle).copied().ok_or(Live::Other)?;
        let store = self.store().ok_or(Live::NoStore)?;
        // (DirectStorage unpacks from memory on the card. Rows for copies lie in the processor's.)
        if pressure == Pressure::Tight {
            return Err(Live::Pressure);
        }
        if lock(&self.broken).contains(&(ask.content, ask.key)) {
            return Err(Live::Broken);
        }
        let layout = tiles::layout(&ask.key).ok_or(Live::Other)?;
        let entry = match store.find(&ask) {
            Found::Here(entry) => entry,
            Found::Modded => return Err(Live::Modded),
            Found::Missing => {
                self.wanted.note(ask);
                return Err(Live::Missing);
            }
        };
        let levels = ask.first..layout.desc.mips;
        for level in levels.clone() {
            let Some(region) = entry.levels.get(level as usize).copied().flatten() else {
                self.wanted.note(ask);
                return Err(Live::Missing);
            };
            if !fits(&region, &Rows::of(&layout, level, PITCH)) {
                self.breaks(&ask, "a level of another size");
                return Err(Live::Broken);
            }
            if region.raw > self.wire.most() {
                return Err(Live::Other);
            }
        }
        let ticket = Ticket::take(&self.underway, levels.len() as u32).ok_or(Live::Busy)?;
        Ok(Supply { ask, entry, parts: Vec::with_capacity(levels.len()), batch: 0, refused: false, _ticket: ticket })
    }

    /// This texture is not taken from the cache again.
    fn breaks(&self, ask: &Ask, why: &str) {
        self.counts.failed.fetch_add(1, Relaxed);
        if lock(&self.broken).insert((ask.content, ask.key)) {
            tracing::warn!("PC renderer: {:x}/{} from the {} cache: {why}. It comes from the game's files from now on", ask.content.path, ask.content.index, self.wire.format().name());
        }
    }

    // ---- On the worker.

    /// Hands over what a texture waits for. Whether that was something.
    pub(super) fn send(&self, into: &ID3D12Resource, supply: &Mutex<Option<Supply>>) -> bool {
        let mut supply = lock(supply);
        let Some(s) = supply.as_mut().filter(|s| s.batch == 0 && !s.parts.is_empty()) else { return false };
        let mut batches = lock(&self.batches);
        for p in &s.parts {
            let file = s.entry.files.get(usize::from(p.region.file)).ok_or_else(|| "a level in no file".to_owned());
            if let Err(why) = file.and_then(|file| self.wire.request(file, p.region, into, p.part)) {
                self.breaks(&s.ask, &why);
                s.refused = true;
                break;
            }
            self.counts.bytes.fetch_add(u64::from(p.region.raw), Relaxed);
        }
        batches.open = true;
        s.batch = batches.ended + 1;
        true
    }

    /// Ends the batch, if there is one: a queue that is to come after it waits for this fence and value.
    pub(super) fn close(&self) -> Option<(Option<&ID3D12Fence>, u64)> {
        let mut batches = lock(&self.batches);
        if !std::mem::take(&mut batches.open) {
            return None;
        }
        batches.ended += 1;
        self.counts.batches.fetch_add(1, Relaxed);
        self.wire.close(status_of(batches.ended), batches.ended);
        Some((self.wire.fence(), batches.ended))
    }

    /// Everything that was handed over is over when this returns. (A list that was to wait for it will not run.)
    pub(super) fn drain(&self) {
        self.close();
        let ended = lock(&self.batches).ended;
        self.wire.wait(ended);
    }

    pub(super) fn wait(&self, value: u64) {
        self.wire.wait(value);
    }

    /// What came of it, as far as the fence says. (The fence first: a status is the batch's own only after that.)
    fn look(&self, s: &Supply) -> Came {
        let reached = self.wire.reached();
        if reached != u64::MAX {
            self.seen.fetch_max(reached, Relaxed);
        }
        match reached {
            u64::MAX => Came::Lost,
            at if s.batch == 0 || at < s.batch => Came::Early,
            _ => match self.wire.status(status_of(s.batch)) {
                failed if failed < 0 => Came::Failed(failed),
                _ if s.refused => Came::Failed(0),
                _ => Came::Ready,
            },
        }
    }

    /// The same once it is over. The files' fence comes after this one's, so there is nothing to wait for unless the card's queue refused to.
    pub(super) fn settled(&self, s: &Supply) -> Came {
        let came = match self.look(s) {
            Came::Early if s.batch > 0 => {
                self.wire.wait(s.batch);
                self.look(s)
            }
            came => came,
        };
        if let Came::Failed(why) = came {
            self.breaks(&s.ask, &format!("DirectStorage failed ({why:#010x})"));
        }
        came
    }

    /// The rows of every part with the processor.
    pub(super) fn unpacked(&self, s: &Supply) -> Result<Vec<(Part, Vec<u8>)>, String> {
        let store = self.store().ok_or("there is no cache")?;
        let one = |p: &Part| {
            let stored = store.stored(&s.entry, &p.region).ok_or("the cache does not have what it had")?;
            let raw = self.wire.unpack(&stored, p.region.raw as usize).ok_or("the processor cannot unpack it either")?;
            Ok((*p, raw))
        };
        s.parts.iter().map(one).collect()
    }

    /// Whether DirectStorage was at work when the card stopped: no list of ours tells of what it has the card unpack.
    fn stopped(&self) -> String {
        // (Whoever holds the lock may wait for the card that is gone.)
        let Ok(batches) = self.batches.try_lock() else { return "; DirectStorage was being asked for textures".into() };
        let (ended, seen) = (batches.ended, self.seen.load(Relaxed));
        match ended.saturating_sub(seen) {
            0 => format!("; DirectStorage had nothing to unpack (all {ended} batches were through)"),
            n => format!("; DirectStorage may have been unpacking textures: {n} of {ended} batches were not known to be through"),
        }
    }

    pub(super) fn line(&self) -> String {
        let c = &self.counts;
        let n = |why: Live| c.lives[why as usize].load(Relaxed);
        let [open, most] = self.wire.files();
        format!(
            "{} textures from the {} cache with {} MiB in {} batches, {} failed; from the game's files: {} not in it, {} of mods, {} short of memory, {} too many at once, {} broken, \
             {} of another kind, {} without a cache; {} not noted for it; {open} files of it open, {most} at the most{}",
            c.cache.load(Relaxed),
            self.wire.format().name(),
            c.bytes.load(Relaxed) >> 20,
            c.batches.load(Relaxed),
            c.failed.load(Relaxed),
            n(Live::Missing),
            n(Live::Modded),
            n(Live::Pressure),
            n(Live::Busy),
            n(Live::Broken),
            n(Live::Other),
            n(Live::NoStore),
            self.wanted.dropped.load(Relaxed),
            self.wire.said(),
        )
    }
}

/// For the end of a message about a card that stopped. Nothing without the cache.
pub(super) fn stopped() -> String {
    with(Loader::stopped).unwrap_or_default()
}

fn status_of(batch: u64) -> u32 {
    (batch % u64::from(STATUSES)) as u32
}

// ---- What the engine asks (`handles`, in place of the books' own).

/// A handle as the books give it, remembered with what it is of.
pub(crate) fn hand_out(range: &Range) -> u64 {
    let handle = super::views::fade::hand_out(range);
    with(|l| {
        if let Some(ask) = ask_of(range) {
            lock(&l.handed).insert(handle, Handed { ask });
        }
    });
    handle
}

pub(crate) fn release(handle: u64) {
    with(|l| lock(&l.handed).remove(&handle));
    super::views::fade::release(handle);
}

pub(crate) fn set_levels(handle: u64, first: u32) {
    with(|l| {
        if let Some(h) = lock(&l.handed).get_mut(&handle) {
            h.ask.first = first;
        }
    });
    handle_api::set_levels(handle, first);
}

/// Whether what was asked for last has to be read: not if the card has it still, and not if the cache has it.
pub(crate) fn wants_reads(handle: u64) -> bool {
    handle_api::wants_reads(handle)
        && !with(|l| match l.route(handle, limit::pressure()) {
            Route::Cache(supply) => supplied(l, handle, supply),
            Route::Live(_) => false,
        })
        .unwrap_or(false)
}

/// What of a range can be in the cache: plain textures of one slice whose levels are where they are in the whole, and that only the card reads.
fn ask_of(range: &Range) -> Option<Ask> {
    let content = range.content.filter(|_| !range.cpu_read && !range.shifted)?;
    let key = tiles::key(&range.desc);
    let layout = tiles::layout(&key)?;
    let plain = !tiles::volume(&layout) && !layout.thick && tiles::slices(&layout) == 1 && range.first < layout.desc.mips;
    plain.then_some(Ask { content, key, first: range.first })
}

enum Offer {
    None,
    Made(Supply),
    Taken,
}

thread_local! {
    /// What [`super::files_card::Card::lay`] is to take in place of the bytes it is called with.
    static OFFER: RefCell<Offer> = const { RefCell::new(Offer::None) };
}

/// For the card's side: what this thread has for the texture whose bytes it says are there.
pub(super) fn offered() -> Option<Supply> {
    OFFER.with_borrow_mut(|o| match std::mem::replace(o, Offer::None) {
        Offer::Made(supply) => Some(supply),
        other => {
            *o = other;
            None
        }
    })
}

/// It was taken.
pub(super) fn taken() {
    OFFER.set(Offer::Taken);
}

fn books<R>(what: impl FnOnce(&Files) -> R) -> Option<R> {
    #[cfg(test)]
    if let Some(here) = handle_api::HERE.with_borrow(Option::clone) {
        return Some(what(&here));
    }
    handle_api::files().map(|f| what(f))
}

/// Tells the books that the bytes of a change are there, with the supply in their place. `false`: they did not take it, and the engine reads.
fn supplied(l: &Loader, handle: u64, supply: Supply) -> bool {
    let Some(bytes) = tiles::layout(&supply.ask.key).map(|l| l.bytes_from(supply.ask.first)) else { return false };
    // (Nobody reads this memory. The books go by it, so it has to have its full length.)
    let at = handle_api::read_into(handle, 0, bytes) as usize;
    let took = books(|files| {
        let Landing::Texture(buffer, from) = files.landing(at, bytes as usize) else { return false };
        OFFER.set(Offer::Made(supply));
        files.bytes_landed(&buffer, from, bytes as usize, true);
        matches!(OFFER.replace(Offer::None), Offer::Taken)
    })
    .unwrap_or(false);
    if took {
        l.counts.cache.fetch_add(1, Relaxed);
    }
    took
}

// ---- Memory on the card that is used again.

/// How many bytes of textures nobody has may stay. None on cards of up to 10 GiB, and none anywhere once memory is short: [`limit`] and the governor
/// say so with anything but [`Pressure::Normal`].
pub(super) fn ring_most(pressure: Pressure, short: bool, headroom: u64) -> u64 {
    if short || pressure != Pressure::Normal { 0 } else { RING_BYTES.min(headroom / 16) }
}

/// Textures nobody has any more, the one that came first first. The next of the same shape is the latest of them. What is over the limits goes,
/// beginning with the first.
pub(super) struct Ring<K, T> {
    all: VecDeque<(K, u64, Instant, T)>,
    bytes: u64,
}

impl<K, T> Default for Ring<K, T> {
    fn default() -> Self {
        Ring { all: VecDeque::new(), bytes: 0 }
    }
}

impl<K: PartialEq, T> Ring<K, T> {
    pub(super) fn bytes(&self) -> u64 {
        self.bytes
    }

    pub(super) fn take(&mut self, shape: &K) -> Option<T> {
        let at = self.all.iter().rposition(|(k, ..)| k == shape)?;
        let (_, bytes, _, what) = self.all.remove(at)?;
        self.bytes -= bytes;
        Some(what)
    }

    pub(super) fn put(&mut self, shape: K, bytes: u64, now: Instant, what: T) {
        self.bytes += bytes;
        self.all.push_back((shape, bytes, now, what));
    }

    /// Down to `most` bytes, without those that waited too long.
    pub(super) fn trim(&mut self, most: u64, now: Instant, gone: &mut Vec<T>) {
        while let Some((_, bytes, since, _)) = self.all.front() {
            if self.bytes <= most && self.all.len() <= RING_MOST && now.saturating_duration_since(*since) < RING_RESTS {
                break;
            }
            self.bytes -= *bytes;
            gone.extend(self.all.pop_front().map(|(.., what)| what));
        }
    }

    pub(super) fn remove(&mut self, which: impl Fn(&T) -> bool, gone: &mut Vec<T>) {
        for (k, bytes, since, what) in std::mem::take(&mut self.all) {
            if which(&what) {
                self.bytes -= bytes;
                gone.push(what);
            } else {
                self.all.push_back((k, bytes, since, what));
            }
        }
    }
}

/// Files that are open, the one that was asked for last behind the others, each with the last batch that reads it.
///
/// DirectStorage takes no hold on a file it is asked to read: with our hold gone the file is closed under the requests on their way. They fail
/// (0x80070006, 0x8924000b), or, if another file came to the same place by then, read that one and have the card unpack what is no stream. So a file closes
/// only once the fence has passed the batch, and until then there are more than [`OPEN`].
struct OpenFiles<T> {
    all: VecDeque<(PathBuf, T, u64)>,
    /// The last batch that was ended: what is asked for now is in the next.
    ended: u64,
    most: usize,
}

/// The writer can retire a segment between enqueue and submission. A removed
/// device reports MAX even if its requests never finished. In either case the
/// store keeps the file charged and retries deletion later.
pub(super) fn remove_cached<T>(files: &mut VecDeque<(PathBuf, T, u64)>, path: &Path, reached: u64) -> Option<T> {
    if reached == u64::MAX {
        return None;
    }
    let at = files.iter().position(|(p, _, batch)| p == path && *batch <= reached)?;
    files.remove(at).map(|(_, file, _)| file)
}

impl<T> Default for OpenFiles<T> {
    fn default() -> Self {
        OpenFiles { all: VecDeque::new(), ended: 0, most: 0 }
    }
}

impl<T: Clone> OpenFiles<T> {
    fn take(&mut self, path: &Path) -> Option<T> {
        let at = self.all.iter().position(|(p, ..)| p == path)?;
        let (path, file, _) = self.all.remove(at)?;
        self.all.push_back((path, file.clone(), self.ended + 1));
        Some(file)
    }

    /// `reached`: how far the fence is. (That of a card that is gone says nothing about what still reads.)
    fn put(&mut self, path: &Path, file: T, reached: u64) {
        while self.all.len() >= OPEN
            && reached != u64::MAX
            && let Some(at) = self.all.iter().position(|(.., batch)| *batch <= reached)
        {
            self.all.remove(at);
        }
        self.all.push_back((path.to_owned(), file, self.ended + 1));
        self.most = self.most.max(self.all.len());
    }

    /// The fence has come to `reached`: those beyond [`OPEN`] that nobody reads any more, for the caller to close.
    fn over(&mut self, reached: u64) -> Vec<T> {
        let mut gone = Vec::new();
        while self.all.len() > OPEN
            && reached != u64::MAX
            && let Some(at) = self.all.iter().position(|(.., batch)| *batch <= reached)
        {
            gone.extend(self.all.remove(at).map(|(_, file, _)| file));
        }
        gone
    }
}

/// DirectStorage 1.4 (`dstorage.h`, SDK version 400), by its vtables.
mod direct {
    use std::mem::offset_of;
    use std::os::windows::ffi::OsStrExt;

    use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LoadLibraryExW};
    use windows::core::{GUID, HRESULT, IUnknown, PCSTR, PCWSTR};

    use super::super::{fast_unpack, lz4};
    use super::*;
    use crate::d3d::err;

    const FACTORY1: GUID = GUID::from_u128(0x1e0da17e_b6d9_4c17_91b0_e57ae9bda12e);
    const FILE: GUID = GUID::from_u128(0x5de95e7b_955a_4868_a73c_243b29f4b8da);
    const STATUS_ARRAY: GUID = GUID::from_u128(0x82397587_7cd5_453b_a02e_31379bd64656);
    const QUEUE2: GUID = GUID::from_u128(0xb1c9d643_3a49_44a2_b46f_653649470d18);
    const CODEC: GUID = GUID::from_u128(0x84ef5121_9b43_4d03_b5c1_cc34606b262d);
    /// `DSTORAGE_COMPRESSION_FORMAT_GDEFLATE`.
    const GDEFLATE: u8 = 1;
    /// `DSTORAGE_REQUEST_DESTINATION_MULTIPLE_SUBRESOURCES_RANGE`.
    const SUBRESOURCES_RANGE: u64 = 5;
    /// `DSTORAGE_COMPRESSION_SUPPORT`: by the driver, by a shader of DirectStorage's.
    const BY_THE_DRIVER: u32 = 1;
    const BY_A_SHADER: u32 = 2;

    /// `DSTORAGE_CONFIGURATION`. Noughts are its defaults.
    #[repr(C)]
    #[derive(Default)]
    struct Configuration {
        submit_threads: u32,
        unpacking_threads: i32,
        mapping_layer: i32,
        no_bypass_io: i32,
        no_telemetry: i32,
        no_metacommand: i32,
        no_gpu: i32,
    }

    /// `DSTORAGE_QUEUE_DESC1`.
    #[repr(C)]
    struct QueueDesc {
        source: u64,
        capacity: u16,
        priority: i8,
        name: *const u8,
        device: *mut c_void,
        format: u8,
        shuffle: i32,
    }

    /// `DSTORAGE_REQUEST`: options, source (file, offset, size) and destination (texture, first and number of parts) as words.
    #[repr(C)]
    pub(super) struct Request {
        pub(super) options: [u64; 2],
        pub(super) source: [u64; 3],
        pub(super) destination: [u64; 5],
        pub(super) raw: u32,
        pub(super) tag: u64,
        pub(super) name: *const u8,
    }

    const _: () = {
        assert!(size_of::<Configuration>() == 28 && offset_of!(Configuration, no_telemetry) == 16);
        assert!(size_of::<QueueDesc>() == 40 && offset_of!(QueueDesc, name) == 16 && offset_of!(QueueDesc, format) == 32);
        assert!(size_of::<Request>() == 104 && offset_of!(Request, destination) == 40);
        assert!(offset_of!(Request, raw) == 80 && offset_of!(Request, tag) == 88);
    };

    /// `DSTORAGE_COMPRESSION_FORMAT`.
    fn number(format: Format) -> u8 {
        match format {
            Format::GDeflate => GDEFLATE,
            Format::Lz4 => fast_unpack::CUSTOM,
        }
    }

    pub(super) fn request(format: Format, file: u64, region: Region, into: u64, part: u32) -> Request {
        Request {
            options: [u64::from(number(format)), SUBRESOURCES_RANGE << 1],
            source: [file, region.offset, u64::from(region.stored)],
            destination: [into, u64::from(part) | 1 << 32, 0, 0, 0],
            raw: region.raw,
            tag: 0,
            name: std::ptr::null(),
        }
    }

    /// Function `n` of an object of DirectStorage's.
    ///
    /// # Safety
    /// `F` is that function's type.
    unsafe fn call<F: Copy>(of: &IUnknown, n: usize) -> F {
        const { assert!(size_of::<F>() == size_of::<usize>()) };
        // SAFETY: an object begins with the address of its functions' addresses.
        unsafe { (*of.as_raw().cast::<*const usize>()).add(n).cast::<F>().read() }
    }

    /// An object made by `make` (the interface, where it goes).
    fn made(what: &'static str, id: &GUID, make: impl FnOnce(*const GUID, *mut *mut c_void) -> HRESULT) -> Result<IUnknown, String> {
        let mut raw = std::ptr::null_mut();
        make(id, &mut raw).ok().map_err(err(what))?;
        // SAFETY: the one reference that the maker gave.
        if raw.is_null() { Err(format!("{what}: nothing was made")) } else { Ok(unsafe { IUnknown::from_raw(raw) }) }
    }

    pub(super) struct Direct {
        factory: IUnknown,
        queue: IUnknown,
        statuses: IUnknown,
        format: Format,
        /// For GDeflate that the card failed to unpack.
        codec: Option<Mutex<Codec>>,
        /// For LZ4.
        unpackers: Option<fast_unpack::Unpackers>,
        files: Mutex<OpenFiles<IUnknown>>,
        fence: ID3D12Fence,
        staging: u32,
        pub(super) said: String,
    }

    // SAFETY: DirectStorage's factory, queue, files and status arrays may be used from any thread. (Its libraries stay for good.)
    unsafe impl Send for Direct {}
    // SAFETY: as above.
    unsafe impl Sync for Direct {}

    pub(super) struct Codec(IUnknown);
    // SAFETY: a codec belongs to no thread. Two may not use it at the same time: it is behind a lock.
    unsafe impl Send for Codec {}

    /// A library of DirectStorage's: from beside the program, or where `LARP_PC_DSTORAGE_DIR` says, and from nowhere else.
    fn library(name: &str) -> Result<windows::Win32::Foundation::HMODULE, String> {
        let folder = dstorage_dir().ok_or("there is no folder to look for DirectStorage in")?;
        let path: PathBuf = folder.components().chain(Path::new(name).components()).collect();
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: a path that ends with a nought.
        unsafe { LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS) }
            .map_err(|why| format!("{} cannot be loaded ({why})", path.display()))
    }

    fn function(library: windows::Win32::Foundation::HMODULE, name: &std::ffi::CStr) -> Result<unsafe extern "system" fn() -> isize, String> {
        // SAFETY: a library that is loaded, and a name that ends with a nought.
        unsafe { GetProcAddress(library, PCSTR(name.as_ptr().cast())) }.ok_or_else(|| format!("dstorage.dll has no {}", name.to_string_lossy()))
    }

    pub(super) fn codec() -> Result<Codec, String> {
        // (The small library finds the large one only when that is loaded.)
        library("dstoragecore.dll")?;
        let make = function(library("dstorage.dll")?, c"DStorageCreateCompressionCodec")?;
        // SAFETY: `HRESULT DStorageCreateCompressionCodec(DSTORAGE_COMPRESSION_FORMAT, UINT32 threads, REFIID, void**)`.
        unsafe {
            let make: unsafe extern "system" fn(u8, u32, *const GUID, *mut *mut c_void) -> HRESULT = std::mem::transmute(make);
            made("DirectStorage's codec", &CODEC, |id, to| make(GDEFLATE, 1, id, to)).map(Codec)
        }
    }

    impl Codec {
        fn unpack(&self, stored: &[u8], raw: usize) -> Option<Vec<u8>> {
            let (mut to, mut came) = (vec![0u8; raw], 0usize);
            // SAFETY: `DecompressBuffer(data, size, out, its size, bytes written)`.
            let ok = unsafe {
                let f: unsafe extern "system" fn(*mut c_void, *const u8, usize, *mut u8, usize, *mut usize) -> HRESULT = call(&self.0, 4);
                f(self.0.as_raw(), stored.as_ptr(), stored.len(), to.as_mut_ptr(), raw, &mut came)
            };
            (ok.is_ok() && came == raw).then_some(to)
        }

        #[cfg(test)]
        pub(super) fn pack(&self, raw: &[u8]) -> Vec<u8> {
            // SAFETY: `CompressBufferBound(size)` and `CompressBuffer(data, size, level, out, its size, bytes written)`.
            unsafe {
                let bound: unsafe extern "system" fn(*mut c_void, usize) -> usize = call(&self.0, 5);
                let (mut to, mut came) = (vec![0u8; bound(self.0.as_raw(), raw.len())], 0usize);
                let f: unsafe extern "system" fn(*mut c_void, *const u8, usize, i32, *mut u8, usize, *mut usize) -> HRESULT = call(&self.0, 3);
                f(self.0.as_raw(), raw.as_ptr(), raw.len(), 0, to.as_mut_ptr(), to.len(), &mut came).unwrap();
                to.truncate(came);
                to
            }
        }
    }

    impl Direct {
        pub(super) fn open(device: &ID3D12Device, staging: u32, format: Format) -> Result<Direct, String> {
            // (The small library finds the large one only when that is loaded.)
            library("dstoragecore.dll")?;
            let codec = (format == Format::GDeflate).then(codec).transpose()?;
            let dll = library("dstorage.dll")?;
            // SAFETY: the library's functions and its objects', each with the type it has in `dstorage.h`; what is passed lives for the call.
            unsafe {
                let configure: unsafe extern "system" fn(*const Configuration) -> HRESULT = std::mem::transmute(function(dll, c"DStorageSetConfiguration")?);
                // (Somebody else in the process may have a factory already. Then it is as they wanted it.)
                if let Err(why) = configure(&Configuration { no_telemetry: 1, ..Default::default() }).ok() {
                    tracing::info!("PC renderer: DirectStorage is set up already ({why})");
                }
                let get: unsafe extern "system" fn(*const GUID, *mut *mut c_void) -> HRESULT = std::mem::transmute(function(dll, c"DStorageGetFactory")?);
                let factory = made("DirectStorage 1.4's factory", &FACTORY1, |id, to| get(id, to))?;
                let set: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT = call(&factory, 7);
                set(factory.as_raw(), staging).ok().map_err(err("DirectStorage's memory"))?;

                let desc = QueueDesc {
                    source: 0,
                    capacity: CAPACITY,
                    priority: 0,
                    name: c"tequila-textures".as_ptr().cast(),
                    device: device.as_raw(),
                    format: number(format),
                    shuffle: 0,
                };
                let make: unsafe extern "system" fn(*mut c_void, *const QueueDesc, *const GUID, *mut *mut c_void) -> HRESULT = call(&factory, 8);
                let queue = made("DirectStorage's queue", &QUEUE2, |id, to| make(factory.as_raw(), &desc, id, to))?;
                let make: unsafe extern "system" fn(*mut c_void, u32, *const u8, *const GUID, *mut *mut c_void) -> HRESULT = call(&factory, 5);
                let statuses = made("DirectStorage's statuses", &STATUS_ARRAY, |id, to| make(factory.as_raw(), STATUSES, desc.name, id, to))?;
                let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(err("DirectStorage's fence"))?;
                let (by, unpackers) = match format {
                    Format::GDeflate => {
                        let support: unsafe extern "system" fn(*mut c_void, u8) -> u32 = call(&queue, 13);
                        let by = match support(queue.as_raw(), GDEFLATE) {
                            n if n & BY_THE_DRIVER != 0 => "the driver",
                            n if n & BY_A_SHADER != 0 => "a shader",
                            // (GDeflate takes the processor longer than what the game's own files have.)
                            _ => return Err("this card unpacks no GDeflate".into()),
                        };
                        (by.to_owned(), None)
                    }
                    Format::Lz4 => {
                        let logical = std::thread::available_parallelism().map_or(0, usize::from);
                        let threads = fast_unpack::threads(logical, std::env::var("LARP_PC_FAST_CACHE_THREADS").ok().as_deref());
                        let requests = made("DirectStorage's requests to unpack", &fast_unpack::QUEUE, |id, to| factory.query(id, to))?;
                        (format!("{threads} threads of the processor"), Some(fast_unpack::Unpackers::start(requests, threads)?))
                    }
                };
                Ok(Direct {
                    factory,
                    queue,
                    statuses,
                    format,
                    codec: codec.map(Mutex::new),
                    unpackers,
                    files: Mutex::default(),
                    fence,
                    staging,
                    said: format!("unpacked by {by}, {} MiB for that", staging >> 20),
                })
            }
        }

        fn file(&self, path: &Path) -> Result<IUnknown, String> {
            let mut files = lock(&self.files);
            if let Some(file) = files.take(path) {
                return Ok(file);
            }
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
            // SAFETY: `OpenFile(path, interface, where it goes)`.
            let file = unsafe {
                let open: unsafe extern "system" fn(*mut c_void, *const u16, *const GUID, *mut *mut c_void) -> HRESULT = call(&self.factory, 4);
                made("a file of the cache", &FILE, |id, to| open(self.factory.as_raw(), wide.as_ptr(), id, to))?
            };
            files.put(path, file.clone(), self.at());
            Ok(file)
        }

        /// How far the fence is. (For those who have the lock on the files.)
        fn at(&self) -> u64 {
            // SAFETY: a plain query.
            unsafe { self.fence.GetCompletedValue() }
        }

    }

    impl Wire for Direct {
        fn release_file(&self, path: &Path) -> bool {
            let removed = remove_cached(&mut lock(&self.files).all, path, self.at());
            removed.is_some()
        }

        fn request(&self, path: &Path, region: Region, into: &ID3D12Resource, part: u32) -> Result<(), String> {
            let file = self.file(path)?;
            let request = request(self.format, file.as_raw() as u64, region, into.as_raw() as u64, part);
            // SAFETY: `EnqueueRequest(request)`. The file stays open ([`OpenFiles`]) and the texture with the worker until the batch is over.
            unsafe {
                let f: unsafe extern "system" fn(*mut c_void, *const Request) = call(&self.queue, 3);
                f(self.queue.as_raw(), &request);
            }
            Ok(())
        }

        fn close(&self, status: u32, value: u64) {
            let q = self.queue.as_raw();
            // SAFETY: `EnqueueStatus(array, index)`, `EnqueueSignal(fence, value)`, `Submit()`.
            unsafe {
                let f: unsafe extern "system" fn(*mut c_void, *mut c_void, u32) = call(&self.queue, 4);
                f(q, self.statuses.as_raw(), status);
                let f: unsafe extern "system" fn(*mut c_void, *mut c_void, u64) = call(&self.queue, 5);
                f(q, self.fence.as_raw(), value);
                let f: unsafe extern "system" fn(*mut c_void) = call(&self.queue, 6);
                f(q);
            }
            lock(&self.files).ended = value;
            self.reached();
        }

        fn reached(&self) -> u64 {
            let at = self.at();
            let over = lock(&self.files).over(at);
            drop(over);
            at
        }

        fn status(&self, status: u32) -> i32 {
            // SAFETY: `GetHResult(index)`, of one there is. (One that nobody wrote is an error as well.)
            unsafe {
                let f: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT = call(&self.statuses, 4);
                f(self.statuses.as_raw(), status).0
            }
        }

        fn fence(&self) -> Option<&ID3D12Fence> {
            Some(&self.fence)
        }

        fn wait(&self, value: u64) {
            // SAFETY: our fence; without an event the call returns when it has come so far.
            let _ = unsafe { self.fence.SetEventOnCompletion(value, HANDLE::default()) };
            self.reached();
        }

        fn unpack(&self, stored: &[u8], raw: usize) -> Option<Vec<u8>> {
            match &self.codec {
                Some(codec) => lock(codec).unpack(stored, raw),
                None => {
                    let mut out = vec![0; raw];
                    lz4::unpack(stored, &mut out).ok().map(|()| out)
                }
            }
        }

        fn most(&self) -> u32 {
            self.staging
        }

        fn files(&self) -> [usize; 2] {
            let files = lock(&self.files);
            [files.all.len(), files.most]
        }

        fn format(&self) -> Format {
            self.format
        }

        #[cfg(test)]
        fn held(&self) -> usize {
            let at = self.at();
            lock(&self.files).all.iter().filter(|(.., batch)| *batch > at).count()
        }

        fn said(&self) -> String {
            self.unpackers.as_ref().map_or_else(String::new, |u| u.line())
        }
    }

    impl Drop for Direct {
        fn drop(&mut self) {
            // (Files and threads that unpack are needed for as long as anything is read.)
            let ended = lock(&self.files).ended;
            self.wait(ended);
            // SAFETY: `Close()`, once.
            unsafe {
                let f: unsafe extern "system" fn(*mut c_void) = call(&self.queue, 8);
                f(self.queue.as_raw());
            }
        }
    }
}

#[cfg(test)]
pub(super) fn test_direct_open(device: &ID3D12Device, format: Format) -> Result<Box<dyn Wire>, String> {
    direct::Direct::open(device, STAGING[0], format).map(|w| Box::new(w) as Box<dyn Wire>)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use super::super::files::Seen;
    use super::super::files_card::{Card, Done, Tex, Worker};
    use super::super::files_tiles::tests::{described, painted};
    use super::super::handle_api::Kind;
    use super::super::testgpu::Gpu;
    use super::*;

    const DATA: Content = Content { path: 7, index: 3 };

    /// A fence and statuses that the test moves. Nothing is read: what "comes" is what was in the texture.
    #[derive(Default)]
    struct Said {
        requests: Mutex<Vec<(u32, Region)>>,
        ended: Mutex<Vec<(u32, u64)>>,
        at: AtomicU64,
        status: Mutex<HashMap<u32, i32>>,
        /// A fence of the card's in the place of `at`.
        fence: Option<ID3D12Fence>,
        /// Batches are over as soon as they are ended, with this status.
        at_once: Mutex<Option<i32>>,
        /// No file opens.
        shut: AtomicBool,
    }

    impl Said {
        fn come(&self, value: u64, status: i32) {
            lock(&self.status).insert(status_of(value), status);
            self.at.store(value, Relaxed);
            if let Some(fence) = &self.fence {
                // SAFETY: a fence of the test's own.
                unsafe { fence.Signal(value) }.unwrap();
            }
        }
    }

    struct Fake(Arc<Said>);

    impl Wire for Fake {
        fn request(&self, _: &Path, region: Region, _: &ID3D12Resource, part: u32) -> Result<(), String> {
            if self.0.shut.load(Relaxed) {
                return Err("no such file".into());
            }
            lock(&self.0.requests).push((part, region));
            Ok(())
        }
        fn close(&self, status: u32, value: u64) {
            lock(&self.0.ended).push((status, value));
            let at_once = *lock(&self.0.at_once);
            if let Some(status) = at_once {
                self.0.come(value, status);
            }
        }
        fn reached(&self) -> u64 {
            // SAFETY: a plain query.
            self.0.fence.as_ref().map_or(self.0.at.load(Relaxed), |f| unsafe { f.GetCompletedValue() })
        }
        fn status(&self, status: u32) -> i32 {
            const PENDING: i32 = 0x8000_000A_u32 as i32;
            lock(&self.0.status).get(&status).copied().unwrap_or(PENDING)
        }
        fn fence(&self) -> Option<&ID3D12Fence> {
            self.0.fence.as_ref()
        }
        fn wait(&self, value: u64) {
            assert!(self.reached() >= value, "waits for what never comes");
        }
        fn unpack(&self, stored: &[u8], raw: usize) -> Option<Vec<u8>> {
            (stored.len() == raw).then(|| stored.to_vec())
        }
        fn most(&self) -> u32 {
            STAGING[1]
        }
    }

    /// One texture's levels one behind the other, as they are or packed.
    struct Cache {
        entry: Arc<Entry>,
        bytes: Vec<u8>,
        modded: AtomicBool,
        lacks: AtomicBool,
        asked: AtomicU32,
    }

    impl Cache {
        fn of(key: &[u32; 14], pieces: &std::collections::BTreeMap<(u32, u32), Vec<u8>>, path: &Path, pack: impl FnMut(&[u8]) -> Vec<u8>) -> Arc<Cache> {
            Self::padded(key, pieces, path, false, pack)
        }
        fn padded(key: &[u32; 14], pieces: &std::collections::BTreeMap<(u32, u32), Vec<u8>>, path: &Path, padded: bool, mut pack: impl FnMut(&[u8]) -> Vec<u8>) -> Arc<Cache> {
            let layout = tiles::layout(key).unwrap();
            let (mut bytes, mut levels) = (Vec::new(), Vec::new());
            for level in 0..layout.desc.mips {
                let rows = Rows::of(&layout, level, PITCH);
                let mut raw = vec![0u8; rows.bytes() as usize];
                for (n, row) in pieces[&(level, 0)].chunks_exact(rows.row as usize).enumerate() {
                    raw[n * rows.pitch as usize..][..row.len()].copy_from_slice(row);
                }
                if !padded {
                    raw.truncate(raw_len(&rows) as usize);
                }
                let stored = pack(&raw);
                levels.push(Some(Region { file: 0, offset: bytes.len() as u64, stored: stored.len() as u32, raw: raw.len() as u32 }));
                bytes.extend(stored);
            }
            let entry = Arc::new(Entry { files: vec![path.to_owned()], levels });
            Arc::new(Cache { entry, bytes, modded: AtomicBool::new(false), lacks: AtomicBool::new(false), asked: AtomicU32::new(0) })
        }
    }

    impl Store for Cache {
        fn find(&self, ask: &Ask) -> Found {
            self.asked.fetch_add(1, Relaxed);
            if self.modded.load(Relaxed) {
                Found::Modded
            } else if self.lacks.load(Relaxed) || ask.content != DATA {
                Found::Missing
            } else {
                Found::Here(self.entry.clone())
            }
        }
        fn stored(&self, _: &Entry, r: &Region) -> Option<Vec<u8>> {
            self.bytes.get(r.offset as usize..)?.get(..r.stored as usize).map(<[u8]>::to_vec)
        }
    }

    fn range(key: [u32; 14], kind: Kind, first: u32) -> Range {
        Range { kind, desc: key, first, cpu_read: false, shifted: false, content: Some(DATA) }
    }

    /// A loader that knows handle 1, of a texture that its store has.
    fn known(first: u32) -> (Loader, Arc<Said>, Arc<Cache>) {
        let key = described(3, 256, 256, 1, 9, 98);
        let (_, pieces) = painted(&tiles::layout(&key).unwrap(), 1);
        let (said, cache) = (Arc::new(Said::default()), Cache::of(&key, &pieces, Path::new("cache"), <[u8]>::to_vec));
        let loader = Loader::over(Box::new(Fake(said.clone())));
        loader.store.set(cache.clone()).ok().unwrap();
        lock(&loader.handed).insert(1, Handed { ask: ask_of(&range(key, Kind::Whole, first)).unwrap() });
        (loader, said, cache)
    }

    fn live(l: &Loader, handle: u64, pressure: Pressure) -> Option<Live> {
        match l.route(handle, pressure) {
            Route::Cache(_) => None,
            Route::Live(why) => Some(why),
        }
    }

    #[test]
    fn nothing_is_made_unless_it_is_asked_for() {
        for (value, is) in [(None, false), (Some(""), false), (Some("0"), false), (Some("off"), false), (Some("2"), false), (Some("1"), true), (Some(" ON "), true)] {
            assert_eq!(asked_for(value), is, "{value:?}");
        }
        if on() {
            return;
        }
        // No loader, no books of handles, nobody to note anything for, and no library.
        assert!(with(|_| ()).is_none() && SHARED.get().is_none() && next_wanted(Duration::from_secs(60)).is_none());
        let Some(gpu) = Gpu::get() else { return };
        assert!(open(&gpu.device).is_none());
        let card = Card::new(&gpu.device).unwrap();
        assert!(card.gdeflate().is_none() && !card.line().contains("GDeflate"));
        let files = Files::over(card);
        handle_api::HERE.set(Some(files.clone()));
        let h = hand_out(&range(described(3, 256, 256, 1, 9, 98), Kind::Whole, 0));
        assert!(wants_reads(h) && files.wants_reads(h));
        release(h);
        handle_api::HERE.set(None);
    }

    #[test]
    fn what_the_cache_has_comes_from_it_and_all_else_from_the_games_files() {
        let (l, _, cache) = known(2);
        let Route::Cache(s) = l.route(1, Pressure::Normal) else { panic!("it is there") };
        assert_eq!((l.underway.load(Relaxed), s.ask.first), (7, 2));
        drop(s);
        assert_eq!((l.underway.load(Relaxed), live(&l, 1, Pressure::Small)), (0, None), "a card of 8 GB with room");

        // What is missing is noted, once. What a mod brings is not.
        cache.lacks.store(true, Relaxed);
        assert_eq!([live(&l, 1, Pressure::Normal), live(&l, 1, Pressure::Normal)], [Some(Live::Missing); 2]);
        assert_eq!(l.wanted.next(Duration::ZERO).map(|a| (a.content, a.first)), Some((DATA, 2)));
        cache.modded.store(true, Relaxed);
        assert_eq!(live(&l, 1, Pressure::Normal), Some(Live::Modded));
        assert!(l.wanted.next(Duration::ZERO).is_none());
        (cache.modded.store(false, Relaxed), cache.lacks.store(false, Relaxed));

        // Short of memory, too many at once, or a handle nobody knows: the store is not even asked.
        let asked = cache.asked.load(Relaxed);
        assert_eq!((live(&l, 1, Pressure::Tight), live(&l, 2, Pressure::Normal)), (Some(Live::Pressure), Some(Live::Other)));
        assert_eq!(cache.asked.load(Relaxed), asked);
        let most = Ticket::take(&l.underway, UNDERWAY - 6).unwrap();
        assert_eq!(live(&l, 1, Pressure::Normal), Some(Live::Busy));
        drop(most);
        assert_eq!(live(&l, 1, Pressure::Normal), None);

        // One that failed stays away.
        l.breaks(&lock(&l.handed)[&1].ask, "a test");
        assert_eq!(live(&l, 1, Pressure::Normal), Some(Live::Broken));
    }

    #[test]
    fn a_cache_that_does_not_fit_the_texture_is_not_used() {
        for (spoil, why) in [
            ((|e: &mut Entry| e.levels[3] = None) as fn(&mut Entry), Live::Missing),
            (|e| e.levels.truncate(4), Live::Missing),
            (|e| e.levels[0].as_mut().unwrap().raw += 1, Live::Broken),
            (|e| e.levels[8].as_mut().unwrap().stored = 0, Live::Broken),
        ] {
            let (l, _, cache) = known(0);
            let mut entry = (*cache.entry).clone();
            spoil(&mut entry);
            let bad = Cache { entry: Arc::new(entry), bytes: Vec::new(), modded: false.into(), lacks: false.into(), asked: 0.into() };
            let other = Loader::over(Box::new(Fake(Arc::default())));
            other.store.set(Arc::new(bad)).ok().unwrap();
            *lock(&other.handed) = lock(&l.handed).clone();
            assert_eq!(live(&other, 1, Pressure::Normal), Some(why));
            assert_eq!(other.underway.load(Relaxed), 0);
        }
        // Without a store, and for what it never has.
        let l = Loader::over(Box::new(Fake(Arc::default())));
        let key = described(3, 256, 256, 1, 9, 98);
        lock(&l.handed).insert(1, Handed { ask: ask_of(&range(key, Kind::Whole, 0)).unwrap() });
        assert_eq!(live(&l, 1, Pressure::Normal), Some(Live::NoStore));
        let plain = range(key, Kind::InPlace, 0);
        for none in [
            Range { cpu_read: true, ..plain },
            Range { shifted: true, ..plain },
            Range { content: None, ..plain },
            Range { first: 9, ..plain },
            range(described(3, 256, 256, 6, 9, 98), Kind::Whole, 0),
            range(described(4, 64, 64, 32, 7, 28), Kind::Whole, 0),
        ] {
            assert!(ask_of(&none).is_none(), "{none:?}");
        }
    }

    #[test]
    fn what_is_noted_has_an_end_and_nobody_waits_to_note_it() {
        let w = Wanted::default();
        let ask = |n| Ask { content: Content { path: n, index: 0 }, key: [0; 14], first: 0 };
        for n in 0..WANTED as u32 + 3 {
            w.note(ask(n));
            w.note(ask(0));
        }
        assert_eq!(lock(&w.all).0.len(), WANTED);
        assert!(w.dropped.load(Relaxed) >= 3);
        let dropped = w.dropped.load(Relaxed);
        {
            let _busy = lock(&w.all);
            w.note(ask(u32::MAX));
        }
        assert_eq!(w.dropped.load(Relaxed), dropped + 1);
        assert_eq!(w.next(Duration::ZERO), Some(ask(0)));
        w.note(ask(0));
        assert_eq!(lock(&w.all).0.back(), Some(&ask(0)), "it can be noted again");
    }

    /// The largest number of requests there can be, each in a batch of its own, never fills the queue, and no two batches share a status.
    #[test]
    fn the_queue_never_blocks() {
        const { assert!(3 * UNDERWAY < CAPACITY as u32 - 1) };
        let all: HashSet<u32> = (5..5 + u64::from(UNDERWAY) + 1).map(status_of).collect();
        assert_eq!(all.len() as u32, UNDERWAY + 1);
    }

    /// A file that requests on their way read stays open, however many others are asked for; one that is through goes, the longest unused first.
    #[test]
    fn a_file_closes_only_when_its_requests_are_over() {
        let name = |n: usize| PathBuf::from(format!("{n}"));
        let has = |f: &OpenFiles<Arc<usize>>| f.all.iter().map(|(_, n, _)| **n).collect::<Vec<_>>();
        let mut f = OpenFiles::default();
        let files: Vec<Arc<usize>> = (0..2 * OPEN + 2).map(Arc::new).collect();
        for n in 0..2 * OPEN {
            assert!(f.take(&name(n)).is_none());
            f.put(&name(n), files[n].clone(), 0);
            f.ended += 1;
        }
        assert_eq!(f.all.len(), 2 * OPEN, "nothing is over");
        assert!(files[..2 * OPEN].iter().all(|n| Arc::strong_count(n) == 2));
        // The first file is read again in the batch that is open.
        assert_eq!(f.take(&name(0)).as_deref(), Some(&0));
        // A card that is gone: what it reads stays.
        f.put(&name(2 * OPEN), files[2 * OPEN].clone(), u64::MAX);
        assert_eq!(f.all.len(), 2 * OPEN + 1);
        // All batches that were ended are over: those go until there is room, and not the first file.
        f.put(&name(2 * OPEN + 1), files[2 * OPEN + 1].clone(), f.ended);
        let stays: Vec<usize> = (OPEN + 3..2 * OPEN).chain([0, 2 * OPEN, 2 * OPEN + 1]).collect();
        assert_eq!(has(&f), stays);
        assert_eq!((f.all.len(), Arc::strong_count(&files[1]), Arc::strong_count(&files[0])), (OPEN, 1, 2));
        assert_eq!(f.most, 2 * OPEN + 1, "the log tells of the most");
    }

    #[test]
    fn store_retirement_waits_for_the_last_read_even_below_the_file_limit() {
        let mut files = OpenFiles::default();
        let (a, b) = (Path::new("a"), Path::new("b"));
        files.put(a, 1, 0);
        files.put(b, 2, 0);
        assert_eq!(remove_cached(&mut files.all, a, 0), None);
        files.ended = 1;
        assert_eq!(files.take(a), Some(1)); // reused by the next, still open batch
        assert_eq!(remove_cached(&mut files.all, a, 1), None);
        assert_eq!(remove_cached(&mut files.all, b, 1), Some(2));
        files.ended = 2;
        assert_eq!(remove_cached(&mut files.all, a, 1), None);
        assert_eq!(remove_cached(&mut files.all, a, u64::MAX), None);
        assert_eq!(remove_cached(&mut files.all, a, 2), Some(1));
        assert_eq!(remove_cached(&mut files.all, a, 2), None);
    }

    #[test]
    fn the_memory_kept_is_bounded_and_goes_when_the_card_is_short() {
        const MIB: u64 = 1 << 20;
        assert_eq!(ring_most(Pressure::Normal, false, u64::MAX), RING_BYTES);
        assert_eq!(ring_most(Pressure::Normal, false, 512 * MIB), 32 * MIB);
        for (pressure, short) in [(Pressure::Small, false), (Pressure::Tight, false), (Pressure::Normal, true)] {
            assert_eq!(ring_most(pressure, short, u64::MAX), 0);
        }
        // (A card of 8 GB is never more at ease than that.)
        assert!(Pressure::at_ease(7 << 30) == Pressure::Small);

        let (now, mut gone, mut r) = (Instant::now(), Vec::new(), Ring::default());
        for n in 0..5 {
            r.put(n % 2, 4 * MIB, now, n);
        }
        assert_eq!((r.take(&0), r.take(&7), r.bytes()), (Some(4), None, 16 * MIB), "the latest of its shape");
        r.trim(9 * MIB, now, &mut gone);
        assert_eq!((std::mem::take(&mut gone), r.bytes()), (vec![0, 1], 8 * MIB), "the oldest go first");
        r.trim(u64::MAX, now + RING_RESTS - Duration::from_nanos(1), &mut gone);
        assert!(gone.is_empty());
        r.put(9, MIB, now + RING_RESTS, 9);
        r.trim(u64::MAX, now + RING_RESTS, &mut gone);
        assert_eq!((std::mem::take(&mut gone), r.bytes()), (vec![2, 3], MIB));
        r.trim(0, now, &mut gone);
        assert_eq!((std::mem::take(&mut gone), r.bytes(), r.take(&9)), (vec![9], 0, None));
        for n in 0..RING_MOST as i32 + 2 {
            r.put(0, 1, now, n);
        }
        r.trim(u64::MAX, now, &mut gone);
        assert_eq!((std::mem::take(&mut gone), r.bytes()), (vec![0, 1], RING_MOST as u64));
        r.remove(|n| n % 2 == 0, &mut gone);
        assert_eq!((gone.len() as u64 + r.bytes(), r.take(&0)), (RING_MOST as u64, Some(RING_MOST as i32 + 1)));
    }

    #[test]
    fn a_request_is_what_directstorage_reads() {
        for (format, options) in [(Format::GDeflate, [1, 10]), (Format::Lz4, [0x80, 10])] {
            let r = direct::request(format, 0x10, Region { file: 0, offset: 5 << 32, stored: 77, raw: 4096 }, 0x20, 3);
            assert_eq!((r.options, r.source), (options, [0x10, 5 << 32, 77]));
            assert_eq!((r.destination, r.raw, r.tag), ([0x20, 3 | 1 << 32, 0, 0, 0], 4096, 0));
        }
    }

    /// The same without another file being asked for: what is over goes down to the limit, the longest unused first.
    #[test]
    fn files_close_when_their_batch_is_over() {
        let mut f = OpenFiles::default();
        for n in 0..OPEN * 3 {
            f.put(Path::new(&format!("{n}")), n, 0);
        }
        f.ended = 1;
        assert!(f.over(0).is_empty() && f.over(u64::MAX).is_empty(), "nothing is known to be over");
        assert_eq!(f.take(Path::new("0")), Some(0));
        f.ended = 2;
        assert_eq!(f.over(1), (1..=OPEN * 2).collect::<Vec<_>>());
        assert_eq!((f.all.len(), f.all.back().map(|(_, n, batch)| (*n, *batch))), (OPEN, Some((0, 2))));
        assert!(f.over(2).is_empty(), "the last stay for the next time");
    }

    /// The engine, the books, the card's side and a loader.
    struct Bench {
        gpu: Gpu,
        card: Arc<Card>,
        files: Arc<Files>,
        loader: Arc<Loader>,
        worker: Worker,
        filled: Vec<Arc<Tex>>,
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            handle_api::HERE.set(None);
            HERE.set(None);
        }
    }

    impl Bench {
        fn new(gpu: Gpu, wire: Box<dyn Wire>, store: Arc<Cache>) -> Bench {
            limit::Pressure::Normal.publish();
            let card = Card::new(&gpu.device).unwrap();
            let loader = Arc::new(Loader::over(wire));
            loader.store.set(store).ok().unwrap();
            card.set_gdeflate(loader.clone());
            let files = Files::over(card.clone());
            handle_api::HERE.set(Some(files.clone()));
            HERE.set(Some(loader.clone()));
            Bench { gpu, card, files, loader, worker: Worker::default(), filled: Vec::new() }
        }
        fn with_said(key: [u32; 14], seed: u32) -> Option<(Bench, Arc<Said>, Arc<Cache>, std::collections::BTreeMap<(u32, u32), Vec<u8>>)> {
            let gpu = Gpu::get()?;
            // SAFETY: a plain creation.
            let fence = unsafe { gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap();
            let said = Arc::new(Said { fence: Some(fence), ..Default::default() });
            let (_, pieces) = painted(&tiles::layout(&key).unwrap(), seed);
            let cache = Cache::of(&key, &pieces, Path::new("cache"), <[u8]>::to_vec);
            Some((Bench::new(gpu, Box::new(Fake(said.clone())), cache.clone()), said, cache, pieces))
        }
        fn turn(&mut self) {
            let (files, filled) = (&self.files, &mut self.filled);
            self.worker.turn(&self.card, &mut |d| {
                if let Done::Filled(job) = &d {
                    filled.push(job.into.clone());
                }
                files.done(d);
            });
        }
        fn settle(&mut self) {
            let since = Instant::now();
            while !self.worker.idle(&self.card) {
                assert!(since.elapsed() < Duration::from_secs(20), "it never ends");
                self.turn();
                self.worker.wait(&self.card);
            }
        }
        fn shown(&self, handle: u64) -> bool {
            matches!(self.files.view(handle, 5, 1, None), Seen::Here { what: Some(_), .. })
        }
        fn holds(&self, key: &[u32; 14], pieces: &std::collections::BTreeMap<(u32, u32), Vec<u8>>, first: u32) {
            let (layout, tex) = (tiles::layout(key).unwrap(), self.filled.last().expect("a texture"));
            for level in first..layout.desc.mips {
                assert!(self.card.read(tex, &layout, level).expect("read back") == pieces[&(level, 0)], "level {level}");
            }
            assert_eq!(self.gpu.complaints(), Vec::<String>::new());
        }
        /// The engine asks for levels and reads nothing.
        fn asks(&self, key: [u32; 14], first: u32) -> u64 {
            let h = hand_out(&range(key, Kind::InPlace, first));
            assert!(!wants_reads(h), "it is in the cache");
            handle_api::issued(h);
            h
        }
    }

    /// However far the files' own queue is, nothing is shown before DirectStorage's fence has passed: not the texture, nor another handle of it.
    #[test]
    fn a_texture_is_shown_only_after_directstorages_fence() {
        let key = described(3, 512, 512, 1, 10, 98);
        let Some((mut b, said, ..)) = Bench::with_said(key, 1) else { return };
        let h = b.asks(key, 2);
        b.turn();
        let twin = hand_out(&range(key, Kind::InPlace, 2));
        assert!(!wants_reads(twin));
        handle_api::issued(twin);
        for _ in 0..5 {
            b.turn();
            std::thread::sleep(Duration::from_millis(4));
        }
        assert_eq!((lock(&said.requests).len(), lock(&said.ended).clone()), (8, vec![(1, 1)]), "eight levels in one batch");
        assert!(!b.shown(h) && !b.shown(twin) && b.filled.is_empty());
        assert_eq!(stopped(), "; DirectStorage may have been unpacking textures: 1 of 1 batches were not known to be through");
        said.come(1, 0);
        b.settle();
        assert!(b.shown(h) && b.shown(twin));
        assert_eq!((b.loader.underway.load(Relaxed), b.loader.counts.failed.load(Relaxed)), (0, 0));
        assert_eq!(stopped(), "; DirectStorage had nothing to unpack (all 1 batches were through)");
        assert!(b.card.line().contains("1 textures from the GDeflate cache"), "{}", b.card.line());
        assert_eq!(b.gpu.complaints(), Vec::<String>::new());
    }

    /// A failed batch, and a file that does not open: the processor brings the same bytes, nobody sees others, and the cache is not asked again.
    #[test]
    fn what_directstorage_fails_to_bring_comes_all_the_same() {
        let key = described(3, 512, 256, 1, 10, 98);
        for shut in [false, true] {
            let Some((mut b, said, _, pieces)) = Bench::with_said(key, 2) else { return };
            said.shut.store(shut, Relaxed);
            *lock(&said.at_once) = Some(if shut { 0 } else { -1 });
            let h = b.asks(key, 1);
            b.settle();
            assert!(b.shown(h));
            b.holds(&key, &pieces, 1);
            let again = hand_out(&range(key, Kind::Whole, 0));
            assert!(wants_reads(again));
            assert_eq!(b.loader.counts.lives[Live::Broken as usize].load(Relaxed), 1);
        }
    }

    /// Finer levels asked for while the coarser ones are on their way take those from a texture that then turns out to be wrong.
    #[test]
    fn levels_copied_from_a_texture_that_failed_are_copied_again() {
        let key = described(3, 512, 512, 1, 10, 98);
        let Some((mut b, said, _, pieces)) = Bench::with_said(key, 3) else { return };
        let h = b.asks(key, 4);
        b.turn();
        set_levels(h, 1);
        assert!(!wants_reads(h));
        handle_api::issued(h);
        b.turn();
        assert_eq!(lock(&said.ended).len(), 2);
        assert_eq!(lock(&said.requests).iter().map(|r| r.0).collect::<Vec<_>>(), [0, 1, 2, 3, 4, 5, 0, 1, 2], "the new levels alone");
        // (The second batch "came" without a byte: only what it was to bring may be wrong.)
        lock(&said.status).insert(status_of(1), -1);
        said.come(2, 0);
        b.settle();
        assert!(b.shown(h));
        b.holds(&key, &pieces, 4);
    }

    /// Without the cache's bytes either, the handle is done and shows nothing. It does not wait for good.
    #[test]
    fn when_nothing_helps_the_handle_is_through() {
        let key = described(3, 256, 256, 1, 9, 98);
        let Some((mut b, said, cache, _)) = Bench::with_said(key, 4) else { return };
        let short = Arc::new(Cache { entry: cache.entry.clone(), bytes: Vec::new(), modded: false.into(), lacks: false.into(), asked: 0.into() });
        let loader = Arc::new(Loader::over(Box::new(Fake(said.clone()))));
        loader.store.set(short).ok().unwrap();
        let card = Card::new(&b.gpu.device).unwrap();
        card.set_gdeflate(loader.clone());
        b.files = Files::over(card.clone());
        b.card = card;
        handle_api::HERE.set(Some(b.files.clone()));
        HERE.set(Some(loader));
        *lock(&said.at_once) = Some(-1);
        let h = b.asks(key, 0);
        b.settle();
        assert!(!b.shown(h) && b.filled.is_empty());
        assert!(matches!(b.files.view(h, 6, 1, None), Seen::Nothing));
    }

    /// The bytes go the way they always went when the cache lacks them, and the loader has no part in it.
    #[test]
    fn a_miss_is_read_as_before() {
        let key = described(3, 512, 256, 1, 10, 98);
        let Some((mut b, said, cache, pieces)) = Bench::with_said(key, 5) else { return };
        cache.lacks.store(true, Relaxed);
        let layout = tiles::layout(&key).unwrap();
        let (tiled, _) = painted(&layout, 5);
        let h = hand_out(&range(key, Kind::InPlace, 1));
        assert!(wants_reads(h));
        let bytes = layout.bytes_from(1) as usize;
        let at = handle_api::read_into(h, 0, bytes as u64);
        handle_api::issued(h);
        let Landing::Texture(buffer, 0) = b.files.landing(at as usize, bytes) else { panic!("no read") };
        // SAFETY: the whole buffer that the read was given.
        unsafe { std::ptr::copy_nonoverlapping(tiled.as_ptr(), at, bytes) };
        b.files.bytes_landed(&buffer, 0, bytes, true);
        b.settle();
        assert!(b.shown(h) && lock(&said.requests).is_empty() && lock(&said.ended).is_empty());
        b.holds(&key, &pieces, 1);
        assert_eq!(next_wanted(Duration::ZERO).map(|a| a.content), Some(DATA));
    }

    /// A large texture nobody has is the next one of its shape, and goes as soon as memory is short.
    #[test]
    fn larger_textures_are_taken_over_and_given_up_under_pressure() {
        let key = described(3, 512, 512, 1, 10, 98);
        let Some((b, ..)) = Bench::with_said(key, 6) else { return };
        let layout = tiles::layout(&key).unwrap();
        let make = || {
            let t = Tex::new(&b.card, &key, &layout, 0);
            t.there().unwrap().resource.as_raw() as usize
        };
        let was = make();
        b.card.collect();
        let kept = b.card.ringed_bytes();
        assert!(kept > 0 && kept <= RING_ONE);
        let (all, free) = b.card.memory();
        assert_eq!(all, free, "it counts as free");
        assert_eq!((make(), b.card.ringed_bytes()), (was, 0));
        b.card.collect();
        assert_eq!(b.card.ringed_bytes(), kept);
        limit::Pressure::Tight.publish();
        b.card.collect();
        limit::Pressure::Normal.publish();
        assert_eq!(b.card.ringed_bytes(), 0);
        let (all, free) = b.card.memory();
        assert_eq!(all, free);
    }

    /// The whole way with DirectStorage itself: `LARP_PC_DSTORAGE_DIR` names the folder of dstorage.dll and dstoragecore.dll 1.4.
    #[test]
    #[ignore = "needs DirectStorage 1.4 (LARP_PC_DSTORAGE_DIR) and a card"]
    fn directstorage_brings_every_byte() {
        let gpu = Gpu::get().expect("a card");
        let codec = direct::codec().expect("DirectStorage");
        let path = std::env::temp_dir().join(format!("tequila-gdeflate-{}.bin", std::process::id()));
        let mut packer = super::super::lz4::Packer::default();
        let all = [(1024, 512, 11, 98), (1024, 512, 11, 98), (300, 200, 1, 28), (300, 200, 1, 28), (512, 512, 10, 71), (512, 512, 10, 71), (2048, 2048, 12, 98)];
        for (n, (codec_of, (width, height, mips, format))) in [Format::GDeflate, Format::Lz4].into_iter().flat_map(|f| all.map(|a| (f, a))).enumerate() {
            let key = described(3, width, height, 1, mips, format);
            let (_, pieces) = painted(&tiles::layout(&key).unwrap(), n as u32);
            let cache = Cache::padded(&key, &pieces, &path, n % 2 == 1, |raw| match codec_of {
                Format::GDeflate => codec.pack(raw),
                Format::Lz4 => packer.pack(raw, super::super::lz4::Effort::Quick),
            });
            std::fs::write(&path, &cache.bytes).unwrap();
            let wire = direct::Direct::open(&gpu.device, STAGING[0], codec_of).unwrap();
            println!("{width}x{height} of format {format}: {}", wire.said);
            let mut b = Bench::new(Gpu { device: gpu.device.clone(), queue: gpu.queue.clone() }, Box::new(wire), cache);
            let h = b.asks(key, (mips - 1).min(3));
            b.settle();
            b.holds(&key, &pieces, (mips - 1).min(3));
            if mips > 1 {
                set_levels(h, 0);
                assert!(!wants_reads(h));
                handle_api::issued(h);
                b.settle();
            }
            assert!(b.shown(h));
            b.holds(&key, &pieces, 0);
            assert_eq!(b.loader.counts.failed.load(Relaxed), 0, "{}", b.loader.line());
            println!("{}", b.loader.line());
        }
        let _ = std::fs::remove_file(&path);
    }

    /// More files than stay open, with every one of them asked for before the first is read: each texture has the bytes of its own file. A file that
    /// closes under a request fails it, or has it read another file that came to its place.
    #[test]
    #[ignore = "needs DirectStorage 1.4 (LARP_PC_DSTORAGE_DIR) and a card"]
    fn files_stay_open_until_their_requests_are_over() {
        const FILES: usize = 3 * OPEN;
        let gpu = Gpu::get().expect("a card");
        let codec = direct::codec().expect("DirectStorage");
        let dir = std::env::temp_dir().join(format!("tequila-gdeflate-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // (Noise: every stream is as long as the others and whole, so the card never gets half of one, whichever file is read.)
        let (size, mut noise) = (512usize, 0x9E37_79B9_7F4A_7C15u64);
        let all: Vec<(PathBuf, Vec<u8>, Region, ID3D12Resource)> = (0..FILES)
            .map(|n| {
                let raw: Vec<u8> = std::iter::repeat_with(|| {
                    noise ^= noise << 13;
                    noise ^= noise >> 7;
                    noise ^= noise << 17;
                    noise.to_le_bytes()
                })
                .take(size * size / 8)
                .flatten()
                .collect();
                let (path, stored) = (dir.join(format!("{n}.data")), codec.pack(&raw));
                std::fs::write(&path, &stored).unwrap();
                let region = Region { file: 0, offset: 0, stored: stored.len() as u32, raw: raw.len() as u32 };
                (path, raw, region, crate::render::testgpu::texture_2d(&gpu.device, size as u64, size as u32, 1, 98))
            })
            .collect();
        assert!(all.iter().all(|a| a.2 == all[0].2));
        let wire = direct::Direct::open(&gpu.device, STAGING[1], Format::GDeflate).unwrap();
        let (mut batch, mut failed) = (0, Vec::new());
        // (In one batch nothing is read before every file was asked for.)
        for many in [4, FILES, FILES] {
            let first = batch;
            for some in all.chunks(many) {
                for (path, _, region, texture) in some {
                    wire.request(path, *region, texture, 0).unwrap();
                }
                batch += 1;
                wire.close(status_of(batch), batch);
            }
            wire.wait(batch);
            failed.extend((first + 1..=batch).map(|b| wire.status(status_of(b))).filter(|s| *s < 0).map(|s| format!("{s:#010x}")));
        }
        let rows = (size / 4 * 16) as u32;
        let mut wrong = 0;
        for (_, raw, _, texture) in &all {
            let to = crate::render::testgpu::committed(
                &gpu.device,
                windows::Win32::Graphics::Direct3D12::D3D12_HEAP_TYPE_READBACK,
                raw.len() as u64,
                windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_FLAG_NONE,
            );
            gpu.copy_rows(texture, &to, windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT(98), [size as u32; 2], rows, false);
            let mut p = std::ptr::null_mut();
            // SAFETY: a buffer of this length that the card is through with.
            let same = unsafe {
                to.Map(0, None, Some(&mut p)).unwrap();
                std::slice::from_raw_parts(p.cast::<u8>(), raw.len()) == raw.as_slice()
            };
            wrong += usize::from(!same);
        }
        drop(wire);
        let _ = std::fs::remove_dir_all(&dir);
        println!("{} of {batch} batches failed {:?}, {wrong} of {FILES} textures have other bytes", failed.len(), failed.first());
        assert!(failed.is_empty() && wrong == 0);
    }

    /// A level of LZ4 whose bytes on the drive are not those that were written: its batch fails, the processor brings the texture from the store's
    /// checked copy, nobody sees anything else, and the next texture comes as if nothing had been. Without that copy the handle is through.
    #[test]
    #[ignore = "needs DirectStorage 1.4 (LARP_PC_DSTORAGE_DIR) and a card"]
    fn lz4_that_is_damaged_on_the_drive_is_never_shown() {
        let key = described(3, 1024, 1024, 1, 11, 98);
        for helped in [true, false] {
            let gpu = Gpu::get().expect("a card");
            let path = std::env::temp_dir().join(format!("tequila-lz4-damaged-{}.bin", std::process::id()));
            let (_, pieces) = painted(&tiles::layout(&key).unwrap(), 9);
            let mut packer = super::super::lz4::Packer::default();
            let mut cache = Cache::of(&key, &pieces, &path, |raw| packer.pack(raw, super::super::lz4::Effort::Quick));
            let mut bad = cache.bytes.clone();
            let second = cache.entry.levels[1].unwrap();
            bad[second.offset as usize + second.stored as usize / 2] ^= 0x10;
            std::fs::write(&path, &bad).unwrap();
            if !helped {
                Arc::get_mut(&mut cache).unwrap().bytes.clear();
            }
            let mut b = {
                let wire = test_direct_open(&gpu.device, Format::Lz4).unwrap();
                Bench::new(gpu, wire, cache)
            };
            let h = b.asks(key, 1);
            b.settle();
            assert_eq!(b.shown(h), helped);
            if helped {
                b.holds(&key, &pieces, 1);
            }
            assert_eq!(b.loader.counts.failed.load(Relaxed), 1, "{}", b.loader.line());
            assert!(b.loader.line().contains("from the LZ4 cache") && b.loader.line().contains("1 failed"), "{}", b.loader.line());
            // Not from the cache again in this run.
            assert!(wants_reads(hand_out(&range(key, Kind::Whole, 2))));
            lock(&b.loader.broken).clear();
            // (The levels behind the damaged one are whole.)
            let h = b.asks(key, 2);
            b.settle();
            assert!(b.shown(h));
            b.holds(&key, &pieces, 2);
            assert_eq!(b.loader.counts.failed.load(Relaxed), 1);
            drop(b);
            let _ = std::fs::remove_file(&path);
        }
    }
}
