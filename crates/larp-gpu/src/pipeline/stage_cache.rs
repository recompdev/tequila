//! Opt-in Phase 1 prototype for stage-hash DXIL deduplication & telemetry.
//!
//! Disabled by default: when `LARP_STAGE_CACHE` is unset, empty, or not a
//! truthy word (`1`, `on`, `true`, `yes`), [`enabled`] returns `false` and
//! callers take their exact existing paths with no allocations or disk I/O.
//!
//! Lock ordering is strictly unidirectional:
//! - [`Telemetry::seen`] is acquired alone and dropped before any I/O.
//! - [`StageDiskCache::known`] is acquired alone and dropped before any I/O.
//!
//! Neither lock ever nests with another lock (`QUEUE`, `QUEUED`, `DISK`, or
//! `SHADERS`).

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// Magic header identifying a stage DXIL cache entry on disk.
const MAGIC: &[u8; 8] = b"STGDXIL1";
/// Current on-disk entry format version. Bump when header or payload semantics change.
pub(super) const STAGE_CACHE_VERSION: u32 = 1;
/// Header layout: magic (8) + version (4) + full key (32) + payload len (8) + blake3 prefix (24).
const HEADER_LEN: usize = 8 + 4 + 32 + 8 + 24;

/// Default bounds for the prototype stage cache.
pub(super) const DEFAULT_MAX_ENTRY_BYTES: u64 = 16 << 20; // 16 MiB
pub(super) const DEFAULT_MAX_TOTAL_BYTES: u64 = 512 << 20; // 512 MiB
pub(super) const DEFAULT_MAX_ENTRIES: usize = 16_384;
/// Minimum interval between periodic telemetry logs during long bulk builds.
const PERIODIC_LOG_INTERVAL_MS: u64 = 30_000;

/// Global sequence number for unique temporary file names.
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Parses `LARP_STAGE_CACHE`. Only explicit truthy words enable the prototype;
/// unset, empty, or any other value keeps default behavior unchanged.
pub(super) fn parse_enabled(raw: Option<&str>) -> bool {
    raw.is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "on" | "true" | "yes"
        )
    })
}

/// Whether the opt-in stage DXIL cache & telemetry prototype is enabled.
pub(super) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| parse_enabled(std::env::var("LARP_STAGE_CACHE").ok().as_deref()))
}

/// Bounded capacity policy for [`StageDiskCache`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StageCacheConfig {
    pub(super) max_entry_bytes: u64,
    pub(super) max_total_bytes: u64,
    pub(super) max_entries: usize,
}

impl Default for StageCacheConfig {
    fn default() -> Self {
        Self {
            max_entry_bytes: DEFAULT_MAX_ENTRY_BYTES,
            max_total_bytes: DEFAULT_MAX_TOTAL_BYTES,
            max_entries: DEFAULT_MAX_ENTRIES,
        }
    }
}

/// Content + translator/version key for a single shader stage DXIL blob.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct StageKey([u8; 32]);

impl StageKey {
    /// Derives a collision-resistant key from the stage hash and translator metadata.
    pub(super) fn compute(
        stage: &str,
        stage_hash: &str,
        translator_id: &str,
        version: u32,
    ) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(b"larp-stage-dxil-v1\0");
        h.update(&version.to_le_bytes());
        for part in [translator_id.as_bytes(), stage.as_bytes(), stage_hash.as_bytes()] {
            h.update(&(part.len() as u64).to_le_bytes());
            h.update(part);
        }
        Self(*h.finalize().as_bytes())
    }

    pub(super) fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub(super) fn to_hex(self) -> String {
        blake3::Hash::from_bytes(self.0).to_hex().to_string()
    }
}

/// Current translator identifier mixed into stage cache keys to prevent cross-build collisions.
pub(super) fn translator_id() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| {
        let settings = larp_shader::emit::effective_settings();
        let digest = larp_shader::emit::settings_hash(&settings);
        let digest_hex = blake3::Hash::from_bytes(digest).to_hex();
        format!("pkg:{}:cfg:{}", env!("CARGO_PKG_VERSION"), &digest_hex[..16])
    })
    .as_str()
}

/// Result of reading an entry from [`StageDiskCache`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ReadOutcome {
    Hit(Vec<u8>),
    Miss,
    Corrupt,
    VersionMismatch,
}

/// Result of attempting to store an entry in [`StageDiskCache`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StoreOutcome {
    Stored,
    AlreadyPresent,
    Bounded,
}

fn encode_header(key: &StageKey, version: u32, payload: &[u8]) -> [u8; HEADER_LEN] {
    let mut header = [0u8; HEADER_LEN];
    header[..8].copy_from_slice(MAGIC);
    header[8..12].copy_from_slice(&version.to_le_bytes());
    header[12..44].copy_from_slice(key.as_bytes());
    header[44..52].copy_from_slice(&(payload.len() as u64).to_le_bytes());
    let digest = blake3::hash(payload);
    header[52..76].copy_from_slice(&digest.as_bytes()[..24]);
    header
}

fn validate_entry<'a>(
    bytes: &'a [u8],
    expected_key: &StageKey,
    expected_version: u32,
    max_entry_bytes: u64,
) -> Result<&'a [u8], ReadOutcome> {
    if bytes.len() <= HEADER_LEN || &bytes[..8] != MAGIC {
        return Err(ReadOutcome::Corrupt);
    }
    let version = u32::from_le_bytes(bytes[8..12].try_into().map_err(|_| ReadOutcome::Corrupt)?);
    if version != expected_version {
        return Err(ReadOutcome::VersionMismatch);
    }
    if &bytes[12..44] != expected_key.as_bytes() {
        return Err(ReadOutcome::Corrupt);
    }
    let payload_len =
        u64::from_le_bytes(bytes[44..52].try_into().map_err(|_| ReadOutcome::Corrupt)?);
    if payload_len == 0 || payload_len > max_entry_bytes {
        return Err(ReadOutcome::Corrupt);
    }
    let payload = &bytes[HEADER_LEN..];
    if payload.len() as u64 != payload_len {
        return Err(ReadOutcome::Corrupt);
    }
    let digest = blake3::hash(payload);
    if bytes[52..76] != digest.as_bytes()[..24] {
        return Err(ReadOutcome::Corrupt);
    }
    Ok(payload)
}

/// Writes `header` + `payload` atomically to `path` using temp file + `flush()` +
/// `sync_all()` + `rename`, removing the temp file if any step fails.
fn write_atomic_with(
    path: &Path,
    header: &[u8; HEADER_LEN],
    payload: &[u8],
    before_rename: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "stage cache path has no parent"))?;
    fs::create_dir_all(parent)?;
    let seq = TMP_SEQ.fetch_add(1, Relaxed);
    let tmp = path.with_extension(format!("{}.{seq}.tmp", std::process::id()));
    let result = (|| -> io::Result<()> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        file.write_all(header)?;
        file.write_all(payload)?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        before_rename(&tmp)?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Bounded, content-validated on-disk cache for translated stage DXIL blobs.
pub(super) struct StageDiskCache {
    dir: PathBuf,
    version: u32,
    config: StageCacheConfig,
    known: Mutex<HashSet<[u8; 32]>>,
    total_bytes: AtomicU64,
    entry_count: AtomicUsize,
}

impl StageDiskCache {
    pub(super) fn open(dir: PathBuf, config: StageCacheConfig) -> io::Result<Self> {
        Self::open_with_version(dir, STAGE_CACHE_VERSION, config)
    }

    pub(super) fn open_with_version(
        dir: PathBuf,
        version: u32,
        config: StageCacheConfig,
    ) -> io::Result<Self> {
        fs::create_dir_all(&dir)?;
        Ok(Self {
            dir,
            version,
            config,
            known: Mutex::new(HashSet::new()),
            total_bytes: AtomicU64::new(0),
            entry_count: AtomicUsize::new(0),
        })
    }

    fn path_for(&self, key: &StageKey) -> PathBuf {
        let hex = key.to_hex();
        self.dir.join(&hex[..2]).join(&hex[2..])
    }

    pub(super) fn total_bytes(&self) -> u64 {
        self.total_bytes.load(Relaxed)
    }

    #[cfg(test)]
    pub(super) fn entry_count(&self) -> usize {
        self.entry_count.load(Relaxed)
    }

    pub(super) fn get(&self, key: &StageKey) -> ReadOutcome {
        let path = self.path_for(key);
        let mut file = match File::open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return ReadOutcome::Miss,
            Err(_) => return ReadOutcome::Corrupt,
        };
        let mut bytes = Vec::new();
        let max_file_len = self.config.max_entry_bytes.saturating_add(HEADER_LEN as u64);
        if file
            .metadata()
            .ok()
            .is_some_and(|m| m.len() > max_file_len)
        {
            return ReadOutcome::Corrupt;
        }
        if file.read_to_end(&mut bytes).is_err() {
            return ReadOutcome::Corrupt;
        }
        match validate_entry(&bytes, key, self.version, self.config.max_entry_bytes) {
            Ok(payload) => ReadOutcome::Hit(payload.to_vec()),
            Err(err) => err,
        }
    }

    pub(super) fn put(&self, key: &StageKey, payload: &[u8]) -> io::Result<StoreOutcome> {
        if payload.is_empty() || payload.len() as u64 > self.config.max_entry_bytes {
            return Ok(StoreOutcome::Bounded);
        }
        let encoded_len = (HEADER_LEN as u64).saturating_add(payload.len() as u64);
        {
            let known = self.known.lock().unwrap_or_else(|e| e.into_inner());
            if known.contains(key.as_bytes()) {
                return Ok(StoreOutcome::AlreadyPresent);
            }
            if self.entry_count.load(Relaxed) >= self.config.max_entries
                || self
                    .total_bytes
                    .load(Relaxed)
                    .saturating_add(encoded_len)
                    > self.config.max_total_bytes
            {
                return Ok(StoreOutcome::Bounded);
            }
        }
        let header = encode_header(key, self.version, payload);
        let path = self.path_for(key);
        write_atomic_with(&path, &header, payload, |_| Ok(()))?;
        let inserted = self
            .known
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(*key.as_bytes());
        if inserted {
            self.entry_count.fetch_add(1, Relaxed);
            self.total_bytes.fetch_add(encoded_len, Relaxed);
        }
        Ok(StoreOutcome::Stored)
    }
}

/// Snapshot of stage deduplication, cache, memory, and throughput telemetry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Summary {
    pub(super) encounters: u64,
    pub(super) unique_stages: u64,
    pub(super) duplicate_stages: u64,
    pub(super) dedup_hit_rate_pct: f64,
    pub(super) cache_hits: u64,
    pub(super) cache_misses: u64,
    pub(super) cache_corrupt: u64,
    pub(super) cache_version_mismatch: u64,
    pub(super) cache_stored: u64,
    pub(super) cache_bounded: u64,
    pub(super) cache_write_failed: u64,
    pub(super) cache_bytes: u64,
    pub(super) peak_ws_mb: f64,
    pub(super) peak_private_mb: f64,
    pub(super) elapsed_s: f64,
    pub(super) pipelines_made: u64,
    pub(super) pipelines_per_s: f64,
    pub(super) eta_s: Option<f64>,
}

impl Summary {
    /// Formats a concise, PII-free summary string with no user paths.
    pub(super) fn format_concise(&self) -> String {
        let eta = match self.eta_s {
            Some(s) => format!("{s:.1}s"),
            None => "n/a".to_owned(),
        };
        format!(
            "stages: {} total ({} unique, {} dup, {:.1}% dedup) | \
             cache: {} hit, {} miss, {} stored, {} corrupt, {} ver-mismatch, {} bounded, {} err ({:.2} MiB) | \
             mem peak: WS {:.1} MiB, Private {:.1} MiB | \
             rate: {:.1} pipelines/s, ETA {} ({} made in {:.2}s)",
            self.encounters,
            self.unique_stages,
            self.duplicate_stages,
            self.dedup_hit_rate_pct,
            self.cache_hits,
            self.cache_misses,
            self.cache_stored,
            self.cache_corrupt,
            self.cache_version_mismatch,
            self.cache_bounded,
            self.cache_write_failed,
            self.cache_bytes as f64 / (1024.0 * 1024.0),
            self.peak_ws_mb,
            self.peak_private_mb,
            self.pipelines_per_s,
            eta,
            self.pipelines_made,
            self.elapsed_s,
        )
    }
}

/// Thread-safe telemetry collector for stage deduplication during `bulk_building()`.
pub(super) struct Telemetry {
    started: OnceLock<Instant>,
    seen: Mutex<Option<HashSet<[u8; 32]>>>,
    encounters: AtomicU64,
    unique_stages: AtomicU64,
    duplicate_stages: AtomicU64,
    cache_hits: AtomicU64,
    cache_misses: AtomicU64,
    cache_corrupt: AtomicU64,
    cache_version_mismatch: AtomicU64,
    cache_stored: AtomicU64,
    cache_bounded: AtomicU64,
    cache_write_failed: AtomicU64,
    peak_ws_bytes: AtomicU64,
    peak_private_bytes: AtomicU64,
    observed_pipelines: AtomicU64,
    last_log_ms: AtomicU64,
}

impl Telemetry {
    pub(super) const fn new() -> Self {
        Self {
            started: OnceLock::new(),
            seen: Mutex::new(None),
            encounters: AtomicU64::new(0),
            unique_stages: AtomicU64::new(0),
            duplicate_stages: AtomicU64::new(0),
            cache_hits: AtomicU64::new(0),
            cache_misses: AtomicU64::new(0),
            cache_corrupt: AtomicU64::new(0),
            cache_version_mismatch: AtomicU64::new(0),
            cache_stored: AtomicU64::new(0),
            cache_bounded: AtomicU64::new(0),
            cache_write_failed: AtomicU64::new(0),
            peak_ws_bytes: AtomicU64::new(0),
            peak_private_bytes: AtomicU64::new(0),
            observed_pipelines: AtomicU64::new(0),
            last_log_ms: AtomicU64::new(0),
        }
    }

    /// Records a stage encounter. Returns `true` if this key was seen for the first time.
    pub(super) fn record_stage(&self, key: StageKey) -> bool {
        let _ = self.started.get_or_init(Instant::now);
        self.encounters.fetch_add(1, Relaxed);
        let is_new = self
            .seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_with(HashSet::new)
            .insert(*key.as_bytes());
        if is_new {
            self.unique_stages.fetch_add(1, Relaxed);
        } else {
            self.duplicate_stages.fetch_add(1, Relaxed);
        }
        is_new
    }

    pub(super) fn record_read(&self, outcome: &ReadOutcome) {
        match outcome {
            ReadOutcome::Hit(_) => self.cache_hits.fetch_add(1, Relaxed),
            ReadOutcome::Miss => self.cache_misses.fetch_add(1, Relaxed),
            ReadOutcome::Corrupt => self.cache_corrupt.fetch_add(1, Relaxed),
            ReadOutcome::VersionMismatch => self.cache_version_mismatch.fetch_add(1, Relaxed),
        };
    }

    pub(super) fn record_store(&self, outcome: io::Result<StoreOutcome>) {
        match outcome {
            Ok(StoreOutcome::Stored) => self.cache_stored.fetch_add(1, Relaxed),
            Ok(StoreOutcome::AlreadyPresent) => return,
            Ok(StoreOutcome::Bounded) => self.cache_bounded.fetch_add(1, Relaxed),
            Err(_) => self.cache_write_failed.fetch_add(1, Relaxed),
        };
    }

    pub(super) fn sample_memory(&self, ws_bytes: u64, private_bytes: u64) {
        self.peak_ws_bytes.fetch_max(ws_bytes, Relaxed);
        self.peak_private_bytes.fetch_max(private_bytes, Relaxed);
    }

    pub(super) fn summary(
        &self,
        pipelines_made: u64,
        pipelines_remaining: u64,
        cache_bytes: u64,
        elapsed_s: f64,
    ) -> Summary {
        let encounters = self.encounters.load(Relaxed);
        let unique_stages = self.unique_stages.load(Relaxed);
        let duplicate_stages = self.duplicate_stages.load(Relaxed);
        let dedup_hit_rate_pct = if encounters == 0 {
            0.0
        } else {
            duplicate_stages as f64 * 100.0 / encounters as f64
        };
        let pipelines_per_s = if elapsed_s > 0.0 {
            pipelines_made as f64 / elapsed_s
        } else {
            0.0
        };
        let eta_s = if pipelines_remaining == 0 {
            Some(0.0)
        } else if pipelines_per_s > 0.0 {
            Some(pipelines_remaining as f64 / pipelines_per_s)
        } else {
            None
        };
        Summary {
            encounters,
            unique_stages,
            duplicate_stages,
            dedup_hit_rate_pct,
            cache_hits: self.cache_hits.load(Relaxed),
            cache_misses: self.cache_misses.load(Relaxed),
            cache_corrupt: self.cache_corrupt.load(Relaxed),
            cache_version_mismatch: self.cache_version_mismatch.load(Relaxed),
            cache_stored: self.cache_stored.load(Relaxed),
            cache_bounded: self.cache_bounded.load(Relaxed),
            cache_write_failed: self.cache_write_failed.load(Relaxed),
            cache_bytes,
            peak_ws_mb: self.peak_ws_bytes.load(Relaxed) as f64 / (1024.0 * 1024.0),
            peak_private_mb: self.peak_private_bytes.load(Relaxed) as f64 / (1024.0 * 1024.0),
            elapsed_s,
            pipelines_made,
            pipelines_per_s,
            eta_s,
        }
    }

    fn elapsed_s(&self) -> f64 {
        self.started
            .get()
            .map_or(0.0, |start| start.elapsed().as_secs_f64())
    }

    fn should_log_periodic(&self, interval_ms: u64) -> bool {
        let elapsed_ms = self
            .started
            .get()
            .map_or(0, |start| start.elapsed().as_millis() as u64);
        let last = self.last_log_ms.load(Relaxed);
        elapsed_ms.saturating_sub(last) >= interval_ms
            && self
                .last_log_ms
                .compare_exchange(last, elapsed_ms, Relaxed, Relaxed)
                .is_ok()
    }
}

/// Reads current process Working Set and Private bytes.
#[cfg(windows)]
fn process_memory_bytes() -> (u64, u64) {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    // SAFETY: querying our own process into a properly sized structure.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) } != 0;
    if ok {
        (c.WorkingSetSize as u64, c.PagefileUsage as u64)
    } else {
        (0, 0)
    }
}

#[cfg(not(windows))]
fn process_memory_bytes() -> (u64, u64) {
    (0, 0)
}

static TELEMETRY: Telemetry = Telemetry::new();
static DISK_CACHE: OnceLock<Option<StageDiskCache>> = OnceLock::new();

fn disk_cache() -> Option<&'static StageDiskCache> {
    DISK_CACHE
        .get_or_init(|| {
            let base = super::blobs::dir()?;
            let dir = base.join("stage-dxil-v1");
            match StageDiskCache::open(dir, StageCacheConfig::default()) {
                Ok(cache) => Some(cache),
                Err(err) => {
                    tracing::warn!(%err, "stage cache: failed to open cache directory; telemetry only");
                    None
                }
            }
        })
        .as_ref()
}

/// Opt-in hook called ahead of PSO creation in `Pending::make`.
/// Immediately returns when `LARP_STAGE_CACHE` is unset/empty/off.
pub(super) fn observe_stages(shaders: &[std::sync::Arc<super::Shader>]) {
    if !enabled() {
        return;
    }
    let tid = translator_id();
    let cache = disk_cache();
    let pipelines_seen = TELEMETRY.observed_pipelines.fetch_add(1, Relaxed) + 1;
    for shader in shaders {
        let key = StageKey::compute(shader.stage, &shader.hash, tid, STAGE_CACHE_VERSION);
        let is_new = TELEMETRY.record_stage(key);
        if is_new && let Some(cache) = cache {
            let outcome = cache.get(&key);
            TELEMETRY.record_read(&outcome);
            if matches!(outcome, ReadOutcome::Miss | ReadOutcome::Corrupt | ReadOutcome::VersionMismatch)
                && let Some(dxil) = shader.dxil_bytes(false, false)
            {
                let stored = cache.put(&key, &dxil);
                TELEMETRY.record_store(stored);
            }
        }
    }
    let (ws, private) = process_memory_bytes();
    TELEMETRY.sample_memory(ws, private);
    if TELEMETRY.should_log_periodic(PERIODIC_LOG_INTERVAL_MS) {
        let cache_bytes = cache.map_or(0, StageDiskCache::total_bytes);
        let summary = TELEMETRY.summary(pipelines_seen, 0, cache_bytes, TELEMETRY.elapsed_s());
        tracing::info!(
            summary = %summary.format_concise(),
            "stage cache: periodic summary"
        );
    }
}

/// Logs the concise stage cache & deduplication summary when `bulk_building()` drains.
/// No-op when `LARP_STAGE_CACHE` is unset/empty/off.
pub(super) fn log_bulk_summary(pipelines_made: u64, pipelines_remaining: u64) {
    if !enabled() {
        return;
    }
    let (ws, private) = process_memory_bytes();
    TELEMETRY.sample_memory(ws, private);
    let cache_bytes = disk_cache().map_or(0, StageDiskCache::total_bytes);
    let summary = TELEMETRY.summary(
        pipelines_made,
        pipelines_remaining,
        cache_bytes,
        TELEMETRY.elapsed_s(),
    );
    tracing::info!(
        summary = %summary.format_concise(),
        "stage cache: bulk build summary"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "larp-stage-cache-{label}-{}-{}",
                std::process::id(),
                SEQ.fetch_add(1, Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn env_flag_is_off_by_default() {
        for off in [None, Some(""), Some("0"), Some("off"), Some("false"), Some("no"), Some("maybe")] {
            assert!(!parse_enabled(off), "{off:?} should disable stage cache");
        }
        for on in [Some("1"), Some("on"), Some("true"), Some("yes"), Some("TRUE"), Some(" on ")] {
            assert!(parse_enabled(on), "{on:?} should enable stage cache");
        }
    }

    #[test]
    fn cache_hits_misses_and_already_present() {
        let dir = TempDir::new("hit-miss");
        let cache = StageDiskCache::open(dir.0.clone(), StageCacheConfig::default()).unwrap();
        let key = StageKey::compute("pixel", "deadbeef01234567", "pkg:0.1.0:cfg:abc", STAGE_CACHE_VERSION);
        assert_eq!(cache.get(&key), ReadOutcome::Miss);

        let payload = b"DXBC-fake-translated-stage-payload";
        assert_eq!(cache.put(&key, payload).unwrap(), StoreOutcome::Stored);
        assert_eq!(cache.entry_count(), 1);
        assert_eq!(cache.total_bytes(), (HEADER_LEN + payload.len()) as u64);

        assert_eq!(cache.get(&key), ReadOutcome::Hit(payload.to_vec()));
        assert_eq!(cache.put(&key, payload).unwrap(), StoreOutcome::AlreadyPresent);
        assert_eq!(cache.entry_count(), 1);
    }

    #[test]
    fn corrupt_and_truncated_entries_are_rejected() {
        let dir = TempDir::new("corrupt");
        let cache = StageDiskCache::open(dir.0.clone(), StageCacheConfig::default()).unwrap();
        let key = StageKey::compute("vertex", "0123456789abcdef", "pkg:0.1.0", STAGE_CACHE_VERSION);
        let payload = b"valid-dxil-bytes";
        assert_eq!(cache.put(&key, payload).unwrap(), StoreOutcome::Stored);

        let path = cache.path_for(&key);
        let original = fs::read(&path).unwrap();

        // Corrupt magic
        let mut bad = original.clone();
        bad[0] ^= 0xff;
        fs::write(&path, &bad).unwrap();
        assert_eq!(cache.get(&key), ReadOutcome::Corrupt);

        // Corrupt payload byte (hash mismatch)
        let mut bad = original.clone();
        bad[HEADER_LEN] ^= 1;
        fs::write(&path, &bad).unwrap();
        assert_eq!(cache.get(&key), ReadOutcome::Corrupt);

        // Truncated header & payload
        for len in [0usize, HEADER_LEN - 1, HEADER_LEN, original.len() - 1] {
            fs::write(&path, &original[..len]).unwrap();
            assert_eq!(cache.get(&key), ReadOutcome::Corrupt, "len={len}");
        }

        // Trailing garbage byte
        let mut extra = original.clone();
        extra.push(0x42);
        fs::write(&path, &extra).unwrap();
        assert_eq!(cache.get(&key), ReadOutcome::Corrupt);

        // Wrong key inside header
        let mut wrong_key = original;
        wrong_key[12] ^= 1;
        fs::write(&path, &wrong_key).unwrap();
        assert_eq!(cache.get(&key), ReadOutcome::Corrupt);
    }

    #[test]
    fn version_mismatch_is_rejected_and_keys_do_not_collide() {
        let dir = TempDir::new("version");
        let v1 = StageDiskCache::open_with_version(dir.0.clone(), 1, StageCacheConfig::default()).unwrap();
        let v2 = StageDiskCache::open_with_version(dir.0.clone(), 2, StageCacheConfig::default()).unwrap();
        let key = StageKey::compute("compute", "cafebabe00001111", "pkg:0.1.0", 1);

        assert_eq!(v1.put(&key, b"v1-blob").unwrap(), StoreOutcome::Stored);
        assert_eq!(v2.get(&key), ReadOutcome::VersionMismatch);

        // Different translator metadata or version yields a different key.
        let key_other_translator = StageKey::compute("compute", "cafebabe00001111", "pkg:0.2.0", 1);
        let key_other_version = StageKey::compute("compute", "cafebabe00001111", "pkg:0.1.0", 2);
        assert_ne!(key, key_other_translator);
        assert_ne!(key, key_other_version);
        assert_ne!(key_other_translator, key_other_version);
    }

    #[test]
    fn bounds_enforcement_blocks_oversized_and_excess_entries() {
        let dir = TempDir::new("bounds");
        let cfg = StageCacheConfig {
            max_entry_bytes: 16,
            max_total_bytes: (HEADER_LEN as u64 + 10) * 2,
            max_entries: 2,
        };
        let cache = StageDiskCache::open(dir.0.clone(), cfg).unwrap();

        let k1 = StageKey::compute("vertex", "0000000000000001", "t", STAGE_CACHE_VERSION);
        let k2 = StageKey::compute("pixel", "0000000000000002", "t", STAGE_CACHE_VERSION);
        let k3 = StageKey::compute("compute", "0000000000000003", "t", STAGE_CACHE_VERSION);

        // Empty and oversized entries rejected
        assert_eq!(cache.put(&k1, b"").unwrap(), StoreOutcome::Bounded);
        assert_eq!(cache.put(&k1, &[1u8; 17]).unwrap(), StoreOutcome::Bounded);
        assert_eq!(cache.entry_count(), 0);

        // First two fit
        assert_eq!(cache.put(&k1, &[1u8; 10]).unwrap(), StoreOutcome::Stored);
        assert_eq!(cache.put(&k2, &[2u8; 10]).unwrap(), StoreOutcome::Stored);
        // Third exceeds both entry count and total bytes
        assert_eq!(cache.put(&k3, &[3u8; 10]).unwrap(), StoreOutcome::Bounded);
        assert_eq!(cache.entry_count(), 2);
    }

    #[test]
    fn atomic_write_rolls_back_and_cleans_temp_file_on_error() {
        let dir = TempDir::new("rollback");
        let target = dir.0.join("ab").join("cdef");
        let key = StageKey::compute("pixel", "abcdef0123456789", "t", STAGE_CACHE_VERSION);
        let payload = b"rollback-test";
        let header = encode_header(&key, STAGE_CACHE_VERSION, payload);

        let err = write_atomic_with(&target, &header, payload, |tmp| {
            assert!(tmp.exists());
            Err(io::Error::new(io::ErrorKind::Other, "injected failure"))
        });
        assert!(err.is_err());
        assert!(!target.exists());
        // No leftover .tmp files in bucket directory
        let remaining: Vec<_> = fs::read_dir(target.parent().unwrap())
            .unwrap()
            .flatten()
            .collect();
        assert!(remaining.is_empty(), "leftover temp files: {remaining:?}");
    }

    #[test]
    fn duplicate_stage_deduplication_and_summary_have_no_paths() {
        let telemetry = Telemetry::new();
        let k_vs = StageKey::compute("vertex", "1111111111111111", "t", STAGE_CACHE_VERSION);
        let k_ps = StageKey::compute("pixel", "2222222222222222", "t", STAGE_CACHE_VERSION);

        assert!(telemetry.record_stage(k_vs));
        assert!(telemetry.record_stage(k_ps));
        assert!(!telemetry.record_stage(k_vs));
        assert!(!telemetry.record_stage(k_ps));
        telemetry.record_read(&ReadOutcome::Miss);
        telemetry.record_read(&ReadOutcome::Hit(vec![1]));
        telemetry.record_store(Ok(StoreOutcome::Stored));
        telemetry.sample_memory(200 << 20, 150 << 20);

        let summary = telemetry.summary(100, 50, 2 << 20, 2.0);
        assert_eq!(summary.encounters, 4);
        assert_eq!(summary.unique_stages, 2);
        assert_eq!(summary.duplicate_stages, 2);
        assert!((summary.dedup_hit_rate_pct - 50.0).abs() < f64::EPSILON);
        assert!((summary.pipelines_per_s - 50.0).abs() < f64::EPSILON);
        assert_eq!(summary.eta_s, Some(1.0));

        let line = summary.format_concise();
        assert!(line.contains("50.0% dedup"));
        assert!(line.contains("50.0 pipelines/s"));
        assert!(line.contains("ETA 1.0s"));
        assert!(!line.contains('\\') && !line.contains(":/"), "summary leaked path: {line}");
    }
}
