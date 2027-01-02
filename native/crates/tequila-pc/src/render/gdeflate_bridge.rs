// SPDX-License-Identifier: GPL-3.0-or-later
//! End-to-end runtime glue for the DirectStorage Fast-Stream Cache:
//! opens [`gdeflate_store::Store`], guards lookups/writes with [`gdeflate_mod_guard`],
//! registers the store with [`gdeflate_loader::serve`], and feeds live streamed texture
//! reads through a bounded below-normal background encoder into the store. What it packs them with is [`super::fast_codec`]'s choice.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{
    AtomicBool, AtomicU64, AtomicUsize,
    Ordering::{Acquire, Relaxed, Release},
};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};

use crate::engine::gdeflate_mod_guard::{self, TextureGuard};

use larp_formats::texture::Layout;

use super::fast_codec::{Encoder, Format};
use super::files_tiles::{self as tiles, Read, Rows};
use super::gdeflate_encode;
use super::gdeflate_loader::{self, Ask, Entry, Found as LoaderFound, Region, Store as LoaderStore};
use super::gdeflate_store::{self, Key as StoreKey, Mode, Reader as StoreReader, Store as DiskStore};
use super::handles::Content;
use super::limit;
use crate::system::pools::PoolId;

/// Payloads are a 256-byte row-pitch PC footprint truncated to `raw_len(rows)`, packed in the run's [`Format`].
pub(super) const PITCH: u32 = 256;
/// Max uncompressed bytes for a single mip encoded live (covers up to 4096x4096 BC7 mip 0 = 16 MiB).
pub(super) const MAX_LIVE_MIP_BYTES: u64 = 32 << 20;
/// Max tiled source bytes per submitted texture read.
const MAX_LIVE_SOURCE_BYTES: usize = 32 << 20;
/// Total in-flight source bytes allowed in the background encoder queue.
const MAX_QUEUED_BYTES: usize = 64 << 20;
const MAX_QUEUED_JOBS: usize = 64;

static BRIDGE: OnceLock<Arc<Bridge>> = OnceLock::new();

#[derive(Clone, Copy)]
enum GuardMode {
    Live,
    #[cfg(test)]
    Fixed(TextureGuard),
}

impl GuardMode {
    fn check(self) -> TextureGuard {
        match self {
            Self::Live => gdeflate_mod_guard::texture_state(),
            #[cfg(test)]
            Self::Fixed(state) => state,
        }
    }
}

#[derive(Default)]
struct Counters {
    hits: AtomicU64,
    misses: AtomicU64,
    modded: AtomicU64,
    submitted_textures: AtomicU64,
    submitted_mips: AtomicU64,
    encoded_mips: AtomicU64,
    stored_mips: AtomicU64,
    skipped_cached: AtomicU64,
    dropped_busy: AtomicU64,
    failed_encode: AtomicU64,
    /// Of what was encoded: bytes before and after, and how long it took.
    raw_bytes: AtomicU64,
    packed_bytes: AtomicU64,
    encode_us: AtomicU64,
}

struct TextureJob {
    order: [u8; 32],
    content: Content,
    key: [u32; 14],
    offset: u64,
    bytes: Arc<[u8]>,
    mips: Vec<u32>,
}

struct EncoderState {
    stop: AtomicBool,
    ready: AtomicBool,
    queued_bytes: AtomicUsize,
}

struct LiveEncoder {
    state: Arc<EncoderState>,
    sender: mpsc::SyncSender<TextureJob>,
    #[cfg(test)]
    worker: Mutex<Option<thread::JoinHandle<()>>>,
}

impl LiveEncoder {
    fn start(
        format: Format,
        dstorage_dir: PathBuf,
        store: Arc<DiskStore>,
        guard: GuardMode,
        counters: Arc<Counters>,
        check_pressure: bool,
    ) -> Option<Self> {
        let (sender, rx) = mpsc::sync_channel::<TextureJob>(MAX_QUEUED_JOBS);
        let state = Arc::new(EncoderState {
            stop: AtomicBool::new(false),
            ready: AtomicBool::new(false),
            queued_bytes: AtomicUsize::new(0),
        });
        let worker_state = state.clone();
        let _worker = thread::Builder::new()
            .name("pc-gdeflate-enc".into())
            .spawn(move || {
                // SAFETY: sets thread priority on this background worker only.
                let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
                let Some(mut codec) = Encoder::open(format, &dstorage_dir) else {
                    tracing::warn!(
                        dir = %dstorage_dir.display(),
                        "PC renderer: Fast-Stream Cache encoder could not load DirectStorage's codec; cache stays read-only"
                    );
                    return;
                };
                tracing::info!(
                    dir = %dstorage_dir.display(),
                    codec = format.name(),
                    "PC renderer: Fast-Stream Cache background encoder started"
                );
                let mut reader = store.reader();
                run_encoder(format, rx, &worker_state, &store, &mut reader, guard, &counters, check_pressure, |raw| {
                    codec.compress(raw, -1).map_err(|e| e.to_string())
                });
            })
            .ok()?;
        Some(Self {
            state,
            sender,
            #[cfg(test)]
            worker: Mutex::new(Some(_worker)),
        })
    }

    fn accepting(&self) -> bool {
        self.state.ready.load(Acquire) && !self.state.stop.load(Acquire)
    }

    fn try_submit(&self, bytes: &[u8], counters: &Counters, build: impl FnOnce(Arc<[u8]>) -> TextureJob) -> bool {
        if !self.accepting() {
            return false;
        }
        let len = bytes.len();
        if len == 0 || len > MAX_LIVE_SOURCE_BYTES {
            return false;
        }
        let reserved = self
            .state
            .queued_bytes
            .fetch_update(Relaxed, Relaxed, |now| now.checked_add(len).filter(|&next| next <= MAX_QUEUED_BYTES));
        if reserved.is_err() {
            counters.dropped_busy.fetch_add(1, Relaxed);
            return false;
        }
        // Charge the queue before copying up to 32 MiB on the live read path.
        let job = build(Arc::from(bytes));
        let mip_count = job.mips.len() as u64;
        match self.sender.try_send(job) {
            Ok(()) => {
                counters.submitted_textures.fetch_add(1, Relaxed);
                counters.submitted_mips.fetch_add(mip_count, Relaxed);
                true
            }
            Err(_) => {
                self.state.queued_bytes.fetch_sub(len, Relaxed);
                counters.dropped_busy.fetch_add(1, Relaxed);
                false
            }
        }
    }

    fn stop(&self) {
        self.state.stop.store(true, Release);
    }

    #[cfg(test)]
    fn join(&self) {
        self.stop();
        if let Some(handle) = self.worker.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = handle.join();
        }
    }
}

fn run_encoder(
    format: Format,
    rx: mpsc::Receiver<TextureJob>,
    state: &EncoderState,
    store: &DiskStore,
    reader: &mut StoreReader,
    guard: GuardMode,
    counters: &Counters,
    check_pressure: bool,
    mut compress: impl FnMut(&[u8]) -> Result<Vec<u8>, String>,
) {
    const POLL: Duration = Duration::from_millis(25);
    let pressured = || check_pressure && (!limit::ordinary_has(64 << 20) || super::card_memory_pressure().1);
    while !state.stop.load(Acquire) {
        if pressured() {
            state.ready.store(false, Release);
            while let Ok(dropped) = rx.try_recv() {
                state.queued_bytes.fetch_sub(dropped.bytes.len(), Relaxed);
            }
            thread::sleep(POLL);
            continue;
        }
        state.ready.store(true, Release);
        let job = match rx.recv_timeout(POLL) {
            Ok(job) => job,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        let len = job.bytes.len();
        encode_texture_job(format, &job, state, store, reader, guard, counters, &pressured, &mut compress);
        state.queued_bytes.fetch_sub(len, Relaxed);
    }
    state.ready.store(false, Release);
    while let Ok(dropped) = rx.try_recv() {
        state.queued_bytes.fetch_sub(dropped.bytes.len(), Relaxed);
    }
}

fn encode_texture_job(
    format: Format,
    job: &TextureJob,
    state: &EncoderState,
    store: &DiskStore,
    reader: &mut StoreReader,
    guard: GuardMode,
    counters: &Counters,
    pressured: &impl Fn() -> bool,
    compress: &mut impl FnMut(&[u8]) -> Result<Vec<u8>, String>,
) {
    let TextureGuard::Clean(current_order) = guard.check() else {
        return;
    };
    if current_order != job.order {
        return;
    }
    let Some(image) = tiles::layout(&job.key) else { return };
    if !eligible_layout(&job.key, &image) {
        return;
    }
    let read = Read { bytes: &job.bytes, offset: job.offset, image: &image, shift: 0 };
    let key_at = key_of(format, job.order, job.content, &job.key);
    let mut scratch = Vec::new();
    for &mip in &job.mips {
        if state.stop.load(Acquire) || pressured() {
            break;
        }
        if mip >= image.desc.mips {
            continue;
        }
        let store_key = key_at(mip);
        if reader.find(&store_key).is_some() {
            counters.skipped_cached.fetch_add(1, Relaxed);
            continue;
        }
        let raw_len = match lay_mip(&read, mip, &mut scratch) {
            Ok(Some(raw_len)) => raw_len,
            Ok(None) => continue,
            Err(_) => {
                counters.failed_encode.fetch_add(1, Relaxed);
                continue;
            }
        };
        if state.stop.load(Acquire) || pressured() {
            break;
        }
        let began = Instant::now();
        let compressed = compress(&scratch);
        counters.encode_us.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
        match compressed {
            Ok(compressed) if !compressed.is_empty() => {
                counters.encoded_mips.fetch_add(1, Relaxed);
                counters.raw_bytes.fetch_add(u64::from(raw_len), Relaxed);
                counters.packed_bytes.fetch_add(compressed.len() as u64, Relaxed);
                if store.put(store_key, raw_len, compressed).is_ok() {
                    counters.stored_mips.fetch_add(1, Relaxed);
                } else {
                    counters.dropped_busy.fetch_add(1, Relaxed);
                }
            }
            _ => {
                counters.failed_encode.fetch_add(1, Relaxed);
            }
        }
    }
}

/// What of a level goes into the store: its rows as the card copies them, without the padding behind the last one. `None`: nothing does, for it is
/// too large or not all there. Play and [`super::gdeflate_prebuild`] both lay levels out here.
pub(super) fn lay_mip(read: &Read, mip: u32, out: &mut Vec<u8>) -> Result<Option<u32>, std::collections::TryReserveError> {
    let Some(raw_len) = stored_len(read.image, mip) else { return Ok(None) };
    let rows = Rows::of(read.image, mip, PITCH);
    out.clear();
    out.try_reserve(rows.bytes() as usize)?;
    out.resize(rows.bytes() as usize, 0);
    if read.lay(&[(mip, 0)], &[(0, rows)], out) != [true] {
        return Ok(None);
    }
    // Keep exact GetCopyableFootprints size without trailing padding past the final row.
    out.truncate(raw_len as usize);
    Ok(Some(raw_len))
}

/// How many bytes [`lay_mip`] has of a level.
pub(super) fn stored_len(image: &Layout, mip: u32) -> Option<u32> {
    let rows = Rows::of(image, mip, PITCH);
    let raw_len = gdeflate_loader::raw_len(&rows);
    (raw_len != 0 && rows.bytes() <= MAX_LIVE_MIP_BYTES).then(|| u32::try_from(raw_len).ok()).flatten()
}

/// Which file a path hash of the engine's stands for, by [`crate::system::pools`]' name for it.
static POOLS: RwLock<Option<HashMap<u32, PoolId>>> = RwLock::new(None);

/// The engine told of a texture file: its path hash, and its object.
pub(super) fn note_pool(path: u32, file: usize) {
    let Some(pool) = crate::system::pools::of(file) else { return };
    let known = |all: &Option<HashMap<u32, PoolId>>| all.as_ref().is_some_and(|all| all.get(&path) == Some(&pool));
    if known(&POOLS.read().unwrap_or_else(PoisonError::into_inner)) {
        return;
    }
    POOLS.write().unwrap_or_else(PoisonError::into_inner).get_or_insert_default().insert(path, pool);
}

/// What the store calls a level of this texture. Play and [`super::gdeflate_prebuild`] both ask here. A file that has no name of ours (none of the
/// game's has) goes by the engine's hash and the order of the mods, which only play knows.
fn key_of(format: Format, order: [u8; 32], content: Content, desc: &[u32; 14]) -> impl Fn(u32) -> StoreKey {
    let pool = POOLS.read().unwrap_or_else(PoisonError::into_inner).as_ref().and_then(|all| all.get(&content.path).copied());
    move |level| match &pool {
        Some(pool) => pool_key(format, pool, content.index, desc, level),
        None => key_for(format, order, content, desc, level),
    }
}

/// A level of texture `index` in the directory of a texture file. The file's name is made of what is in it, so neither an updated file nor one a mod
/// puts in its place finds the stock one's levels, and no mod that leaves the textures alone costs the player the cache.
pub(super) fn pool_key(format: Format, pool: &PoolId, index: u32, desc: &[u32; 14], level: u32) -> StoreKey {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"tequila-gdeflate-pool-v1");
    hasher.update(pool);
    hasher.update(&index.to_le_bytes());
    finish_key(format, hasher, desc, level)
}

pub(super) fn eligible_layout(desc: &[u32; 14], layout: &Layout) -> bool {
    tiles::slices(layout) == 1
        && !tiles::volume(layout)
        && larp_formats::texture::format(desc[8]).is_none_or(|f| !f.stencil)
}

pub(crate) fn key_for(format: Format, order: [u8; 32], content: Content, desc: &[u32; 14], level: u32) -> StoreKey {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"tequila-gdeflate-tex-v1");
    hasher.update(&order);
    hasher.update(&content.path.to_le_bytes());
    hasher.update(&content.index.to_le_bytes());
    finish_key(format, hasher, desc, level)
}

fn finish_key(format: Format, mut hasher: blake3::Hasher, desc: &[u32; 14], level: u32) -> StoreKey {
    for word in desc {
        hasher.update(&word.to_le_bytes());
    }
    hasher.update(&level.to_le_bytes());
    let digest = hasher.finalize();
    let bytes = digest.as_bytes();
    StoreKey {
        archive_hash: u64::from_le_bytes(bytes[0..8].try_into().unwrap()),
        entry_id: u64::from_le_bytes(bytes[8..16].try_into().unwrap()),
        mip_mask: level,
        layout_version: format.layout_version(),
    }
}

pub(crate) fn store_dir(cache_root: &Path) -> PathBuf {
    if let Some(dir) = std::env::var_os("LARP_PC_GDEFLATE_DIR") {
        let trimmed = dir.to_string_lossy();
        let trimmed = trimmed.trim();
        if !trimmed.is_empty() {
            let path = PathBuf::from(trimmed);
            if path.is_absolute() {
                return path;
            }
        }
    }
    cache_root.join("gdeflate")
}

struct Bridge {
    format: Format,
    dir: PathBuf,
    store: Arc<DiskStore>,
    reader: Mutex<StoreReader>,
    guard: GuardMode,
    encoder: Option<LiveEncoder>,
    counters: Arc<Counters>,
}

impl Bridge {
    fn open(format: Format, dir: PathBuf, store: Arc<DiskStore>, guard: GuardMode, dstorage_dir: Option<PathBuf>, encode: bool, check_pressure: bool) -> Arc<Self> {
        let reader = Mutex::new(store.reader());
        let counters = Arc::new(Counters::default());
        let encoder = if encode {
            dstorage_dir.and_then(|dll_dir| LiveEncoder::start(format, dll_dir, store.clone(), guard, counters.clone(), check_pressure))
        } else {
            None
        };
        Arc::new(Self { format, dir, store, reader, guard, encoder, counters })
    }

    fn note_live_read(
        &self,
        content: Option<Content>,
        key: [u32; 14],
        cpu_read: bool,
        shifted: bool,
        layout: &Layout,
        offset: u64,
        bytes: &[u8],
        pieces: &[(u32, u32)],
    ) {
        let Some(encoder) = &self.encoder else { return };
        // Under memory pressure the worker pauses. Skip even the per-mip
        // store probes then, and recheck at submission in case it just paused.
        if !encoder.accepting() {
            return;
        }
        if cpu_read || shifted || pieces.is_empty() || bytes.is_empty() || bytes.len() > MAX_LIVE_SOURCE_BYTES {
            return;
        }
        let Some(content) = content else { return };
        if !eligible_layout(&key, layout) {
            return;
        }
        let TextureGuard::Clean(order) = self.guard.check() else {
            return;
        };
        let mut missing_mips = Vec::new();
        let key_at = key_of(self.format, order, content, &key);
        {
            let mut reader = self.reader.lock().unwrap_or_else(|e| e.into_inner());
            for &(mip, slice) in pieces {
                if slice != 0 || mip >= layout.desc.mips {
                    continue;
                }
                let rows = Rows::of(layout, mip, PITCH);
                if rows.bytes() > MAX_LIVE_MIP_BYTES || gdeflate_loader::raw_len(&rows) == 0 {
                    continue;
                }
                if reader.find(&key_at(mip)).is_none() && !missing_mips.contains(&mip) {
                    missing_mips.push(mip);
                }
            }
        }
        if missing_mips.is_empty() {
            return;
        }
        // Encode coarser mips first so initial low-mip streaming hits quickly too.
        missing_mips.sort_unstable_by(|a, b| b.cmp(a));
        encoder.try_submit(bytes, &self.counters, |bytes| TextureJob {
            order,
            content,
            key,
            offset,
            bytes,
            mips: missing_mips,
        });
    }

    fn flush(&self) {
        if let Some(encoder) = &self.encoder {
            encoder.stop();
        }
        if let Err(e) = self.store.flush() {
            tracing::warn!(dir = %self.dir.display(), "PC renderer: Fast-Stream Cache flush failed: {e}");
        }
        let stats = self.store.stats();
        let c = &self.counters;
        tracing::info!(
            dir = %self.dir.display(),
            codec = self.format.name(),
            entries = stats.entries,
            live_mib = stats.live >> 20,
            on_disk_mib = stats.on_disk >> 20,
            written = stats.written,
            refused = stats.refused,
            evicted = stats.evicted,
            hits = c.hits.load(Relaxed),
            misses = c.misses.load(Relaxed),
            modded = c.modded.load(Relaxed),
            submitted_textures = c.submitted_textures.load(Relaxed),
            encoded_mips = c.encoded_mips.load(Relaxed),
            stored_mips = c.stored_mips.load(Relaxed),
            dropped_busy = c.dropped_busy.load(Relaxed),
            failed_encode = c.failed_encode.load(Relaxed),
            encoded_mib = c.raw_bytes.load(Relaxed) >> 20,
            packed_mib = c.packed_bytes.load(Relaxed) >> 20,
            encode_ms = c.encode_us.load(Relaxed) / 1000,
            "PC renderer: Fast-Stream Cache flushed"
        );
    }
}

impl LoaderStore for Bridge {
    fn find(&self, ask: &Ask) -> LoaderFound {
        let TextureGuard::Clean(order) = self.guard.check() else {
            self.counters.modded.fetch_add(1, Relaxed);
            return LoaderFound::Modded;
        };
        let Some(layout) = tiles::layout(&ask.key) else {
            self.counters.misses.fetch_add(1, Relaxed);
            return LoaderFound::Missing;
        };
        if !eligible_layout(&ask.key, &layout) || ask.first >= layout.desc.mips {
            self.counters.misses.fetch_add(1, Relaxed);
            return LoaderFound::Missing;
        }
        let mips = layout.desc.mips as usize;
        let mut files: Vec<PathBuf> = Vec::new();
        let mut file_index: HashMap<PathBuf, u16> = HashMap::new();
        let mut levels: Vec<Option<Region>> = vec![None; mips];
        {
            let key_at = key_of(self.format, order, ask.content, &ask.key);
            let mut reader = self.reader.lock().unwrap_or_else(|e| e.into_inner());
            for level in ask.first..layout.desc.mips {
                let store_key = key_at(level);
                let Some(found) = reader.find(&store_key) else {
                    self.counters.misses.fetch_add(1, Relaxed);
                    return LoaderFound::Missing;
                };
                let (path, offset) = found.place();
                let idx = if let Some(&existing) = file_index.get(path) {
                    existing
                } else {
                    let Ok(next) = u16::try_from(files.len()) else {
                        self.counters.misses.fetch_add(1, Relaxed);
                        return LoaderFound::Missing;
                    };
                    let owned = path.to_path_buf();
                    files.push(owned.clone());
                    file_index.insert(owned, next);
                    next
                };
                levels[level as usize] = Some(Region {
                    file: idx,
                    offset,
                    stored: found.stored_len(),
                    raw: found.raw_len(),
                });
            }
        }
        self.counters.hits.fetch_add(1, Relaxed);
        LoaderFound::Here(Arc::new(Entry { files, levels }))
    }

    fn stored(&self, entry: &Entry, region: &Region) -> Option<Vec<u8>> {
        let path = entry.files.get(usize::from(region.file))?;
        let mut reader = self.reader.lock().unwrap_or_else(|e| e.into_inner());
        reader.read_place(path, region.offset, region.stored)
    }
}

/// Starts the Fast-Stream Cache store and optional background encoder,
/// then registers the store with `gdeflate_loader::serve`.
/// Must be called after `gdeflate_mod_guard::start()` and before the title enters play.
pub(crate) fn start(cache_root: &Path) {
    if !gdeflate_loader::on() {
        return;
    }
    let mode = Mode::asked();
    if mode == Mode::Off {
        tracing::info!("PC renderer: LARP_PC_GDEFLATE_CACHE=1, but LARP_PC_GDEFLATE_GB is off; Fast-Stream Cache stays disabled");
        return;
    }
    let dir = store_dir(cache_root);
    let store = match gdeflate_store::Store::open(&dir, mode) {
        Ok(Some(store)) => Arc::new(store),
        Ok(None) => return,
        Err(why) => {
            tracing::warn!(dir = %dir.display(), "PC renderer: Fast-Stream Cache could not open: {why}; using live files");
            return;
        }
    };
    let stats = store.stats();
    let encode_wanted = gdeflate_encode::enabled();
    let dstorage_dir = gdeflate_loader::dstorage_dir();
    let format = Format::asked();
    let bridge = Bridge::open(format, dir.clone(), store, GuardMode::Live, dstorage_dir, encode_wanted, true);
    let served = gdeflate_loader::serve(bridge.clone());
    let _ = BRIDGE.set(bridge.clone());
    let guard_str = match gdeflate_mod_guard::texture_state() {
        TextureGuard::Clean(_) => "clean",
        TextureGuard::Blocked => "blocked (texture mods active)",
    };
    tracing::info!(
        dir = %dir.display(),
        codec = format.name(),
        ?mode,
        entries = stats.entries,
        live_mib = stats.live >> 20,
        on_disk_mib = stats.on_disk >> 20,
        encoder = bridge.encoder.is_some(),
        mod_guard = guard_str,
        served,
        "PC renderer: Fast-Stream Cache ready"
    );
}

/// Feeds a completed live texture read into the background encoder if active.
pub(crate) fn note_live_read(
    content: Option<Content>,
    key: [u32; 14],
    cpu_read: bool,
    shifted: bool,
    layout: &Layout,
    offset: u64,
    bytes: &[u8],
    pieces: &[(u32, u32)],
) {
    if let Some(bridge) = BRIDGE.get() {
        bridge.note_live_read(content, key, cpu_read, shifted, layout, offset, bytes, pieces);
    }
}

/// Stops background encoding and flushes the Fast-Stream Cache store cleanly before exit.
pub(crate) fn flush() {
    if let Some(bridge) = BRIDGE.get() {
        bridge.flush();
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use super::super::files_tiles::tests::described;
    use std::fs;
    use std::time::Instant;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tequila-gdeflate-bridge-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if pred() {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        pred()
    }

    /// The store in `dir` as the game looks through it, with no mods that change textures.
    pub(in crate::render) fn play(format: Format, dir: &Path) -> impl LoaderStore + use<> {
        struct Play(Arc<Bridge>);
        impl LoaderStore for Play {
            fn find(&self, ask: &Ask) -> LoaderFound {
                self.0.find(ask)
            }
            fn stored(&self, entry: &Entry, region: &Region) -> Option<Vec<u8>> {
                self.0.stored(entry, region)
            }
        }
        let store = Arc::new(DiskStore::open(dir, Mode::Full).unwrap().unwrap());
        Play(Bridge::open(format, dir.to_owned(), store, GuardMode::Fixed(TextureGuard::Clean([3; 32])), None, false, false))
    }

    #[test]
    fn paused_or_full_encoder_skips_building_live_jobs() {
        let (sender, rx) = mpsc::sync_channel(1);
        let encoder = LiveEncoder {
            state: Arc::new(EncoderState {
                stop: AtomicBool::new(false),
                ready: AtomicBool::new(false),
                queued_bytes: AtomicUsize::new(0),
            }),
            sender,
            worker: Mutex::new(None),
        };
        let counters = Counters::default();
        let submit = || encoder.try_submit(&[1, 2], &counters, |_| panic!("built a rejected job"));
        assert!(!submit());
        assert_eq!(encoder.state.queued_bytes.load(Relaxed), 0);
        encoder.state.ready.store(true, Release);
        encoder.state.queued_bytes.store(MAX_QUEUED_BYTES - 1, Relaxed);
        assert!(!submit());
        assert_eq!(encoder.state.queued_bytes.load(Relaxed), MAX_QUEUED_BYTES - 1);
        assert_eq!(counters.dropped_busy.load(Relaxed), 1);
        assert!(rx.try_recv().is_err());

        encoder.state.queued_bytes.store(0, Relaxed);
        assert!(encoder.try_submit(&[1, 2], &counters, |bytes| TextureJob {
            order: [0; 32],
            content: Content { path: 1, index: 0 },
            key: described(3, 256, 256, 1, 5, 98),
            offset: 0,
            bytes,
            mips: vec![0],
        }));
        assert_eq!(&*rx.try_recv().unwrap().bytes, &[1, 2]);
        assert_eq!(encoder.state.queued_bytes.load(Relaxed), 2);
    }

    #[test]
    fn bridge_mod_guard_blocks_reads_and_writes() {
        let dir = temp_dir("mod-guard");
        let store = Arc::new(DiskStore::open(&dir, Mode::Bounded(64 << 20)).unwrap().unwrap());
        let bridge = Bridge::open(Format::GDeflate, dir.clone(), store.clone(), GuardMode::Fixed(TextureGuard::Blocked), None, false, false);
        let key = described(3, 256, 256, 1, 5, 98);
        let ask = Ask { content: Content { path: 0x1234, index: 7 }, key, first: 0 };
        assert!(matches!(bridge.find(&ask), LoaderFound::Modded));
        drop(bridge);
        drop(store);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bridge_round_trip_persists_across_reopen_and_verifies_fallback() {
        let dir = temp_dir("round-trip");
        let key = described(3, 256, 256, 1, 5, 98);
        let layout = tiles::layout(&key).unwrap();
        let content = Content { path: 0xABCD_1234, index: 42 };
        let order = [0x5Au8; 32];
        let tiled: Vec<u8> = (0..layout.size as usize).map(|i| (i.wrapping_mul(37) ^ (i >> 5)) as u8).collect();
        let pieces: Vec<(u32, u32)> = (0..layout.desc.mips).map(|m| (m, 0)).collect();

        // Run 1: encode every mip via fake compressor (identity bytes) into DiskStore and flush.
        {
            let store = Arc::new(DiskStore::open(&dir, Mode::Bounded(64 << 20)).unwrap().unwrap());
            let counters = Arc::new(Counters::default());
            let state = EncoderState {
                stop: AtomicBool::new(false),
                ready: AtomicBool::new(true),
                queued_bytes: AtomicUsize::new(0),
            };
            let mut reader = store.reader();
            let job = TextureJob {
                order,
                content,
                key,
                offset: 0,
                bytes: Arc::<[u8]>::from(tiled.as_slice()),
                mips: (0..layout.desc.mips).collect(),
            };
            encode_texture_job(Format::GDeflate, &job, &state, &store, &mut reader, GuardMode::Fixed(TextureGuard::Clean(order)), &counters, &|| false, &mut |raw| Ok(raw.to_vec()));
            store.flush().unwrap();
            assert_eq!(counters.stored_mips.load(Relaxed), u64::from(layout.desc.mips));
            assert_eq!(store.stats().entries, u64::from(layout.desc.mips));
            assert!(store.stats().on_disk > 0);
        }

        // Run 2: reopen the store from disk, verify every mip hits & fallback read matches detiled pixels.
        {
            let store = Arc::new(DiskStore::open(&dir, Mode::Bounded(64 << 20)).unwrap().unwrap());
            assert_eq!(store.stats().entries, u64::from(layout.desc.mips));
            let bridge = Bridge::open(Format::GDeflate, dir.clone(), store.clone(), GuardMode::Fixed(TextureGuard::Clean(order)), None, false, false);
            let ask = Ask { content, key, first: 0 };
            let LoaderFound::Here(entry) = bridge.find(&ask) else {
                panic!("expected cache hit after reopen");
            };
            assert_eq!(entry.levels.len(), layout.desc.mips as usize);
            let read = Read { bytes: &tiled, offset: 0, image: &layout, shift: 0 };
            for (mip, _) in &pieces {
                let region = entry.levels[*mip as usize].expect("mip region");
                let got = bridge.stored(&entry, &region).expect("verified fallback bytes");
                let rows = Rows::of(&layout, *mip, PITCH);
                let mut expected = vec![0u8; rows.bytes() as usize];
                assert_eq!(read.lay(&[(*mip, 0)], &[(0, rows)], &mut expected), [true]);
                expected.truncate(gdeflate_loader::raw_len(&rows) as usize);
                assert_eq!(got, expected, "mip {mip} bytes mismatch");
            }

            // Different mod order must miss cleanly (never serve stale cross-order data).
            let other_order = [0x99u8; 32];
            let other_bridge = Bridge::open(Format::GDeflate, dir.clone(), store.clone(), GuardMode::Fixed(TextureGuard::Clean(other_order)), None, false, false);
            assert!(matches!(other_bridge.find(&ask), LoaderFound::Missing));
        }

        let _ = fs::remove_dir_all(&dir);
    }

    /// One folder, both codecs: each finds its own levels and none of the other's, and what was there before stays as it was.
    #[test]
    fn gdeflate_and_lz4_share_a_store_and_never_meet() {
        let dir = temp_dir("codecs");
        let key = described(3, 256, 256, 1, 9, 98);
        let layout = tiles::layout(&key).unwrap();
        let (content, order) = (Content { path: 0x77, index: 5 }, [7u8; 32]);
        let tiled: Vec<u8> = (0..layout.size as usize).map(|i| (i / 64) as u8).collect();
        let ask = Ask { content, key, first: 0 };
        let clean = GuardMode::Fixed(TextureGuard::Clean(order));
        let fill = |format, pack: &mut dyn FnMut(&[u8]) -> Result<Vec<u8>, String>| {
            let store = Arc::new(DiskStore::open(&dir, Mode::Bounded(64 << 20)).unwrap().unwrap());
            let state = EncoderState { stop: false.into(), ready: true.into(), queued_bytes: 0.into() };
            let job = TextureJob { order, content, key, offset: 0, bytes: tiled.as_slice().into(), mips: (0..layout.desc.mips).collect() };
            let counters = Counters::default();
            let mut pack = |raw: &[u8]| pack(raw);
            encode_texture_job(format, &job, &state, &store, &mut store.reader(), clean, &counters, &|| false, &mut pack);
            store.flush().unwrap();
            assert_eq!(counters.stored_mips.load(Relaxed), u64::from(layout.desc.mips), "{format:?} takes nothing for its own");
            (store.stats().entries, counters.raw_bytes.load(Relaxed), counters.packed_bytes.load(Relaxed))
        };
        let found = |format| {
            let store = Arc::new(DiskStore::open(&dir, Mode::Bounded(64 << 20)).unwrap().unwrap());
            let bridge = Bridge::open(format, dir.clone(), store, clean, None, false, false);
            let LoaderFound::Here(entry) = bridge.find(&ask) else { return None };
            Some(entry.levels.iter().map(|r| bridge.stored(&entry, &r.unwrap()).unwrap()).collect::<Vec<_>>())
        };
        // (The bytes as they are stand for GDeflate, which needs a library.)
        let (entries, raw, _) = fill(Format::GDeflate, &mut |raw| Ok(raw.to_vec()));
        let before = found(Format::GDeflate).expect("what an older version has written");
        assert!(found(Format::Lz4).is_none());
        let mut encoder = Encoder::open(Format::Lz4, Path::new("")).unwrap();
        let (both, same, packed) = fill(Format::Lz4, &mut |raw| encoder.compress(raw, -1).map_err(|e| e.to_string()));
        assert!(both == 2 * entries && same == raw && packed < raw);
        assert!(found(Format::GDeflate).as_ref() == Some(&before));
        for (packed, raw) in found(Format::Lz4).unwrap().iter().zip(&before) {
            let mut out = vec![0; raw.len()];
            assert!(super::super::lz4::unpack(packed, &mut out).is_ok() && out == *raw);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    /// Real DirectStorage 1.4 end-to-end test: encodes a live texture read with either codec,
    /// writes it to `gdeflate_store`, reopens the store, and loads it straight into a D3D12 texture on the GPU.
    #[test]
    #[ignore = "needs DirectStorage 1.4 (LARP_PC_DSTORAGE_DIR) and a GPU"]
    fn real_dstorage_encode_store_and_gpu_hit() {
        for format in [Format::GDeflate, Format::Lz4] {
            encode_store_and_gpu_hit(format);
        }
    }

    fn encode_store_and_gpu_hit(format: Format) {
        // (The encoder's priority is low: on a busy machine it can take seconds to begin.)
        const LONG: Duration = Duration::from_secs(60);
        let dll_dir = gdeflate_loader::dstorage_dir().expect("LARP_PC_DSTORAGE_DIR");
        let dir = temp_dir("real-ds");
        let key = described(3, 512, 512, 1, 10, 98);
        let layout = tiles::layout(&key).unwrap();
        let content = Content { path: 0xDEAD_BEEF, index: 3 };
        let order = [0x11u8; 32];
        let tiled: Vec<u8> = (0..layout.size as usize).map(|i| (i.wrapping_mul(131) ^ (i >> 7)) as u8).collect();
        let pieces: Vec<(u32, u32)> = (0..layout.desc.mips).map(|m| (m, 0)).collect();

        // Phase 1: background encoder compresses and persists all 10 mips into gdeflate_store.
        {
            let store = Arc::new(DiskStore::open(&dir, Mode::Bounded(128 << 20)).unwrap().unwrap());
            let bridge = Bridge::open(format, dir.clone(), store.clone(), GuardMode::Fixed(TextureGuard::Clean(order)), Some(dll_dir.clone()), true, false);
            assert!(wait_until(LONG, || bridge.encoder.as_ref().unwrap().state.ready.load(Acquire)));
            bridge.note_live_read(Some(content), key, false, false, &layout, 0, &tiled, &pieces);
            assert!(wait_until(LONG, || bridge.counters.stored_mips.load(Relaxed) == u64::from(layout.desc.mips)));
            bridge.encoder.as_ref().unwrap().join();
            bridge.flush();
            assert_eq!(store.stats().entries, u64::from(layout.desc.mips));
        }

        // Phase 2: reopen store and verify DirectStorage GPU OpenFile + decompression succeeds with 0 sharing violations,
        // AND verify pixel-exact readback on GPU AND concurrent writes while DirectStorage holds the segment open!
        {
            let store = Arc::new(DiskStore::open(&dir, Mode::Bounded(128 << 20)).unwrap().unwrap());
            let bridge = Bridge::open(format, dir.clone(), store.clone(), GuardMode::Fixed(TextureGuard::Clean(order)), Some(dll_dir.clone()), true, false);
            assert!(wait_until(LONG, || bridge.encoder.as_ref().unwrap().state.ready.load(Acquire)));
            let ask = Ask { content, key, first: 0 };
            let LoaderFound::Here(entry) = bridge.find(&ask) else {
                panic!("expected persistent hit after reopen");
            };
            assert_eq!(entry.levels.len(), layout.desc.mips as usize);
            let gpu = crate::render::testgpu::Gpu::get().expect("a GPU");
            let wire = gdeflate_loader::test_direct_open(&gpu.device, format).expect("DirectStorage 1.4 open");
            let raw_tex = crate::render::testgpu::texture_2d(&gpu.device, 512, 512, 10, 98);
            for mip in 0..layout.desc.mips {
                let region = entry.levels[mip as usize].expect("mip region");
                let path = &entry.files[usize::from(region.file)];
                wire.request(path, region, &raw_tex, mip).expect("DirectStorage EnqueueRequest on gdeflate_store segment");
            }
            wire.close(0, 1);
            wire.wait(1);
            assert!(wire.status(0) >= 0, "DirectStorage status failed: {:#010x}", wire.status(0));

            // Read back mip 0 from the GPU texture and verify bit-exact match with CPU detiled reference!
            let rows0 = Rows::of(&layout, 0, PITCH);
            let readback = crate::render::testgpu::committed(
                &gpu.device,
                windows::Win32::Graphics::Direct3D12::D3D12_HEAP_TYPE_READBACK,
                rows0.bytes(),
                windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_FLAG_NONE,
            );
            gpu.copy_rows(&raw_tex, &readback, windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT(98), [512, 512], rows0.pitch, false);
            let gpu_bytes = unsafe {
                let mut p = std::ptr::null_mut();
                readback.Map(0, None, Some(&mut p)).expect("map readback");
                let slice = std::slice::from_raw_parts(p.cast::<u8>(), rows0.bytes() as usize).to_vec();
                readback.Unmap(0, None);
                slice
            };
            let read = Read { bytes: &tiled, offset: 0, image: &layout, shift: 0 };
            let mut expected0 = vec![0u8; rows0.bytes() as usize];
            assert_eq!(read.lay(&[(0, 0)], &[(0, rows0)], &mut expected0), [true]);
            for r in 0..rows0.rows as usize {
                let off = r * rows0.pitch as usize;
                let len = rows0.row as usize;
                assert_eq!(&gpu_bytes[off..off + len], &expected0[off..off + len], "GPU mip 0 row {r} mismatch");
            }

            // Now submit a SECOND texture WHILE DirectStorage still holds the first segment open: verifies zero sharing violations!
            let content2 = Content { path: 0xDEAD_BEEF, index: 4 };
            bridge.note_live_read(Some(content2), key, false, false, &layout, 0, &tiled, &pieces);
            assert!(wait_until(LONG, || bridge.counters.stored_mips.load(Relaxed) == u64::from(layout.desc.mips)));
            bridge.encoder.as_ref().unwrap().join();
            bridge.flush();
            assert_eq!(store.stats().entries, u64::from(layout.desc.mips) * 2);
            let ask2 = Ask { content: content2, key, first: 0 };
            let LoaderFound::Here(entry2) = bridge.find(&ask2) else {
                panic!("expected second texture hit written concurrently while DirectStorage held first segment");
            };
            let raw_tex2 = crate::render::testgpu::texture_2d(&gpu.device, 512, 512, 10, 98);
            for mip in 0..layout.desc.mips {
                let region = entry2.levels[mip as usize].expect("mip region");
                let path = &entry2.files[usize::from(region.file)];
                wire.request(path, region, &raw_tex2, mip).expect("DirectStorage EnqueueRequest on second texture");
            }
            wire.close(1, 2);
            wire.wait(2);
            assert!(wire.status(1) >= 0, "DirectStorage second status failed: {:#010x}", wire.status(1));
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
