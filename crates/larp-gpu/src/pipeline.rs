//! Pipeline states. Both descriptions start as on PC: the root signature,
//! then the shader stages (five for graphics, one for compute); streams
//! carry the rest of the graphics state as subobjects of the standard
//! types.
//!
//! Host pipelines are made on a pipeline's first draw, not at creation:
//! The title creates some 60,000 pipelines in its first 20
//! seconds and draws with a few dozen (decision 0007, step 3). Shader
//! containers are shared by content hash and translated once, on first
//! use (decision 0003).
//!
//! shortcut: only vertex plus pixel pipelines from streams and compute
//! pipelines get host pipelines; mesh, tessellation and geometry stages,
//! and the plain graphics description, keep their containers only. The 32-byte
//! packet after the header stays zero: titles only copy it inline, which
//! our null command-list limits keep from running.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

#[cfg(test)]
mod cache_hardware;

use std::borrow::Cow;
#[cfg(feature = "diagnostics")]
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::mem::offset_of;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::object::{self, E_INVALIDARG, HRESULT, Iid, Object, PIPELINE, Table, This, guid};
use crate::resource::PAGEABLE_IIDS;

const PIPELINE_IIDS: [Iid; 4] = [
    guid(
        0x765a30f3,
        0xf624,
        0x4c6f,
        [0xa8, 0x28, 0xac, 0xe9, 0x48, 0x62, 0x24, 0x45],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
pub(crate) struct Bytecode {
    code: *const u8,
    size: usize,
}

#[repr(C)]
pub(crate) struct GraphicsHead {
    root: This,
    /// Vertex, pixel, domain, hull, geometry.
    stages: [Bytecode; 5],
}

#[repr(C)]
pub(crate) struct ComputeHead {
    root: This,
    stage: Bytecode,
}

/// A shader container a title passed, shared by every pipeline with the
/// same bytes.
pub(crate) struct Shader {
    pub(crate) stage: &'static str,
    /// The first 8 bytes of its BLAKE3, as logged.
    pub(crate) hash: String,
    /// Builds or consumes data in the title's culling chain.
    cull: bool,
    /// What of ours follows a dispatch of it ([`Shader::followed`]).
    followed: OnceLock<Option<crate::estimate::Role>>,
    container: Vec<u8>,
    /// Cached [`Shader::is_builder_spilled`] result (#1700).
    builder_spilled: OnceLock<bool>,
    /// First use by the pipeline workers, one bit each for the regular
    /// program and the pixel program with a quad mask. Updated under QUEUE.
    compile_started: std::sync::atomic::AtomicU8,
    translated: OnceLock<Option<Arc<Translated>>>,
    /// Pure translation without `shader_replace`, made only if D3D12 refuses a
    /// pipeline that used a shader replacement.
    unreplaced: OnceLock<Option<Arc<Translated>>>,
    /// A pixel program's quad mask variant ([`Shader::quad_translated`]).
    quad: OnceLock<Option<Arc<Translated>>>,
    /// The unpromoted (`lean`) translation ([`Shader::unpromoted_translated`]),
    /// made only for a pipeline over the 64-DWORD root budget. Its DXIL is
    /// shed with the others' ([`shed_dxil`]) and reloaded from the shader
    /// cache on demand ([`Shader::dxil_bytes_for`]).
    unpromoted: OnceLock<Option<Arc<Translated>>>,
    /// The unpromoted quad mask variant, as `unpromoted`.
    quad_unpromoted: OnceLock<Option<Arc<Translated>>>,
    /// The raw reflection sibling of one of the five Beer RR programs
    /// ([`Shader::rr_raw_translated`]), made only on a boot that prepares
    /// them (`LARP_RR_RAW_TITLE=beer` with DLSS RR). Its DXIL is never shed.
    /// Adapted from larp-more-better v0.8.1 (Beer, GPL-3.0-or-later).
    rr_raw: OnceLock<Option<Arc<Translated>>>,
}

impl std::fmt::Debug for Shader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.stage, self.hash)
    }
}

/// Shard by the first byte of the BLAKE3 digest. Keep the full digest for
/// equality, including when two containers share the short display hash.
type ShaderMap = crate::host::FastMap<[u8; 32], Arc<Shader>>;
static SHADERS: [Mutex<Option<ShaderMap>>; 32] = [const { Mutex::new(None) }; 32];

/// For the memory lines: containers kept and their bytes, translations
/// kept and the bytes of their host code. None of them is ever let go.
static KEPT: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];
// Under memory pressure, translated DXIL can be shed after warmup and
// during play ([`shed_dxil`], [`maybe_shed_dxil`]).

/// What the shader table keeps in memory: containers and their bytes,
/// translations and their bytes.
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
pub(crate) fn kept() -> [u64; 4] {
    use std::sync::atomic::Ordering::Relaxed;
    [
        KEPT[0].load(Relaxed),
        KEPT[1].load(Relaxed),
        KEPT[2].load(Relaxed),
        KEPT[3].load(Relaxed),
    ]
}

/// Whether translated DXIL blobs may be shed under memory pressure (default on;
/// `LARP_SHED_DXIL=0` disables). Ported from DarlingLucia `03ad2d8`.
fn shed_dxil_enabled_from(val: Option<&str>) -> bool {
    !val.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}
fn shed_dxil_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| shed_dxil_enabled_from(std::env::var("LARP_SHED_DXIL").ok().as_deref()))
}
/// Late pipelines can translate again if the entry disappeared after shedding.
fn reload_dxil(container: &[u8], quad: bool) -> Option<Arc<[u8]>> {
    reload_dxil_variant(container, quad, false)
}
/// [`reload_dxil`] for the promoted (`unpromoted == false`) or the unpromoted
/// (`lean`, [`Shader::unpromoted_translated`]) translation.
fn reload_dxil_variant(container: &[u8], quad: bool, unpromoted: bool) -> Option<Arc<[u8]>> {
    let reloaded = match (quad, unpromoted) {
        (false, false) => crate::shader_cache::host_shader(container),
        (true, false) => crate::shader_cache::host_shader_quad_masked(container),
        (false, true) => crate::shader_cache::host_shader_unpromoted(container),
        (true, true) => crate::shader_cache::host_shader_quad_unpromoted(container),
    };
    match reloaded {
        Ok(host) => Some(Arc::from(host.dxil)),
        Err(e) => {
            tracing::warn!(error = %e, quad, unpromoted, "shader: shed DXIL could not be reloaded from shader cache");
            None
        }
    }
}

/// Translations stored since the last pressure check, plus one if that
/// check deferred shedding. This keeps the timed recheck armed.
static HELD_SINCE_SHED: AtomicU64 = AtomicU64::new(0);
/// When shedding last ran or was deferred, in ms since [`epoch_ms`]'s start.
static LAST_SHED_MS: AtomicU64 = AtomicU64::new(0);
/// A periodic or batch shed is running: the others pass.
static SHEDDING: AtomicBool = AtomicBool::new(false);

/// A periodic shed runs once this many translations hold DXIL since the last one...
const PERIODIC_SHED_TRANSLATIONS: u64 = 128;
/// ...or once any does and this long has passed since the last.
const PERIODIC_SHED_INTERVAL: Duration = Duration::from_secs(30);

fn epoch_ms() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    u64::try_from(EPOCH.get_or_init(Instant::now).elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Whether a periodic shed is due: `held` translations kept their DXIL since
/// the last shed, `since_last` ago.
fn periodic_shed_due(held: u64, since_last: Duration) -> bool {
    held >= PERIODIC_SHED_TRANSLATIONS || (held != 0 && since_last >= PERIODIC_SHED_INTERVAL)
}

/// Whether a periodic shed may run now at all: shedding on (`LARP_SHED_DXIL`)
/// and no bulk build (startup or the render phases' batch, which shed once
/// at their end and whose many pipelines per shader would only reload what
/// was just shed).
fn periodic_shed_allowed(enabled: bool, bulk: bool) -> bool {
    enabled && !bulk
}

/// The periodic gameplay shed: called by the pipeline workers after each
/// pipeline they make (never by a draw thread). Every shader translated while
/// the world streams in (a new area, a new effect) used to keep its DXIL
/// until the next drained batch of 10 or more, which trickling in-world
/// compiles rarely make, so it stayed in RAM for the rest of the run. Sheds
/// only what the disk cache holds byte for byte ([`shed_slot`]); draws never
/// read DXIL (their pipelines are made), and a later pipeline reloads it.
pub(crate) fn maybe_shed_dxil() -> bool {
    let held = HELD_SINCE_SHED.load(Ordering::Relaxed);
    if held == 0 || !periodic_shed_allowed(shed_dxil_enabled(), make::bulk_building()) {
        return false;
    }
    let since = Duration::from_millis(epoch_ms().saturating_sub(LAST_SHED_MS.load(Ordering::Relaxed)));
    if !periodic_shed_due(held, since) {
        return false;
    }
    shed_dxil_as(true)
}
static POST_WARMUP: OnceLock<fn()> = OnceLock::new();

/// Registers a callback invoked once after pipeline warmup completes.
pub fn set_post_warmup(f: fn()) {
    let _ = POST_WARMUP.set(f);
}

/// Drops translated DXIL bytecodes from non-replaced shaders once warmup has
/// finished, keeping `Shader::container` and binding metadata resident. Late
/// pipelines reload DXIL on demand via `Shader::dxil_bytes` without re-pinning.
/// Only sheds a slot when the disk entry contains the held bytes.
pub(crate) fn shed_dxil() {
    shed_dxil_as(false);
    if let Some(f) = POST_WARMUP.get() {
        f();
    }
}
/// [`shed_dxil`]; `periodic` ([`maybe_shed_dxil`]) logs at debug, not info.
fn shed_dxil_as(periodic: bool) -> bool {
    // The render-phase fence and the last worker can drain the same batch.
    if !shed_dxil_enabled() || SHEDDING.swap(true, Ordering::Acquire) {
        return false;
    }
    struct Shedding;
    impl Drop for Shedding {
        fn drop(&mut self) {
            SHEDDING.store(false, Ordering::Release);
        }
    }
    let _guard = Shedding;
    if crate::drivercache::ample_memory(make::avail_memory_headroom()) {
        // Keep one outstanding translation for the time-based recheck.
        // Avoid polling Windows on every PSO after crossing the count limit.
        HELD_SINCE_SHED.fetch_min(1, Ordering::Relaxed);
        LAST_SHED_MS.store(epoch_ms(), Ordering::Relaxed);
        return false;
    }
    // Before the snapshot: a translation stored meanwhile counts toward the next.
    HELD_SINCE_SHED.store(0, Ordering::Relaxed);
    let mut count = 0u64;
    let mut freed = 0u64;
    // Reuse one shard's scratch space. Never hold a table lock over disk I/O.
    let mut snapshot = Vec::new();
    for shard in &SHADERS {
        {
            let guard = shard.lock().unwrap_or_else(|e| e.into_inner());
            let Some(map) = guard.as_ref() else { continue };
            snapshot.extend(map.values().cloned());
        }
        let (n, bytes) = shed_snapshot(&snapshot);
        count += n;
        freed += bytes;
        snapshot.clear();
    }
    LAST_SHED_MS.store(epoch_ms(), Ordering::Relaxed);
    let freed_mb = format_args!("{:.1}", freed as f64 / (1024.0 * 1024.0));
    if count > 0 && periodic {
        tracing::debug!(count, freed_mb, "shader translations: shed DXIL blobs made during play (reloaded from shader cache on demand)");
    } else if count > 0 {
        tracing::info!(count, freed_mb, "shader translations: shed DXIL blobs after warmup (reloaded from shader cache on demand)");
    }
    true
}

fn shed_snapshot(snapshot: &[Arc<Shader>]) -> (u64, u64) {
    let mut count = 0;
    let mut freed = 0;
    for s in snapshot {
        for quad in [false, true] {
            if let Some(bytes) = s.shed_dxil_if_safe(quad) {
                count += 1;
                freed += bytes;
            }
        }
        if let Some(bytes) = s.shed_unreplaced_if_safe() {
            count += 1;
            freed += bytes;
        }
        for quad in [false, true] {
            if let Some(bytes) = s.shed_unpromoted_if_safe(quad) {
                count += 1;
                freed += bytes;
            }
        }
    }
    (count, freed)
}
/// The shared container for `bytes`.
fn shader(stage: &'static str, bytes: &[u8]) -> Arc<Shader> {
    shared_shader(stage, blake3::hash(bytes), Cow::Borrowed(bytes))
}

/// Replay has already hashed the full container when indexing the file.
fn shared_shader(stage: &'static str, full: blake3::Hash, bytes: Cow<'_, [u8]>) -> Arc<Shader> {
    let shard = &SHADERS[usize::from(full.as_bytes()[0]) % SHADERS.len()];
    let mut shaders = shard.lock().unwrap_or_else(|e| e.into_inner());
    match shaders.get_or_insert_with(ShaderMap::default).entry(*full.as_bytes()) {
        // On a hit the guard drops before the unused replay bytes are freed.
        Entry::Occupied(entry) => Arc::clone(entry.get()),
        Entry::Vacant(entry) => {
            KEPT[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            KEPT[1].fetch_add(bytes.len() as u64, std::sync::atomic::Ordering::Relaxed);
            let shader = Arc::new(Shader {
                stage,
                hash: full.to_hex()[..16].to_owned(),
                cull: crate::cullfirst::on() && crate::cullfirst::of_container(stage, &bytes),
                followed: OnceLock::new(),
                container: bytes.into_owned(),
                builder_spilled: OnceLock::new(),
                translated: OnceLock::new(),
                compile_started: Default::default(),
                unreplaced: OnceLock::new(),
                quad: OnceLock::new(),
                unpromoted: OnceLock::new(),
                quad_unpromoted: OnceLock::new(),
                rr_raw: OnceLock::new(),
            });
            entry.insert(Arc::clone(&shader));
            shader
        }
    }
}

/// A translated shader and the console resources its code reads.
pub(crate) struct Translated {
    pub(crate) host: larp_shader::emit::HostShader,
    pub(crate) used: Vec<larp_shader::UsedResource>,
    /// Whether the shader's code can store to buffer memory ([`stores`]);
    /// true when its code is not known.
    pub(crate) stores: bool,
    /// Whether it can store through raw addresses ([`stores_by_address`]);
    /// true when its code is not known.
    pub(crate) stores_by_address: bool,
    /// Whether it can store to textures through unordered access
    /// ([`stores_images`]); true when its code is not known.
    pub(crate) stores_images: bool,
    /// A compute program's thread-group size on the console (`numthreads`;
    /// a host group runs one console group, whatever its own size).
    pub(crate) threads: Option<[u32; 3]>,
    /// Its code is a replacement's (`crate::shader_replace`), not the translation's.
    pub(crate) replaced: bool,
    /// Host DXIL bytecode; shed after warmup ([`shed_dxil`]) and reloaded from the on-disk shader cache on demand.
    dxil: Mutex<Option<Arc<[u8]>>>,
    plan: OnceLock<Arc<host::Plan>>,
}

impl Translated {
    /// Moves `host.dxil` into the sheddable slot and records its bytes in `KEPT`.
    fn store_dxil(&mut self) {
        let bytes: Arc<[u8]> = Arc::from(std::mem::take(&mut self.host.dxil));
        let len = bytes.len() as u64;
        *self.dxil.lock().unwrap_or_else(|e| e.into_inner()) = Some(bytes);
        KEPT[2].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        KEPT[3].fetch_add(len, std::sync::atomic::Ordering::Relaxed);
        HELD_SINCE_SHED.fetch_add(1, Ordering::Relaxed);
    }
    /// Build a stage from an owned translation in canonical layout fixtures.
    #[cfg(test)]
    fn plan(self) -> host::StagePlan {
        host::StagePlan::new(Arc::new(self))
    }
}

impl Shader {
    /// What of ours follows a dispatch of this program (`crate::estimate`), by its hash: looked
    /// up at the first.
    #[inline]
    pub(crate) fn followed(&self) -> Option<crate::estimate::Role> {
        *self.followed.get_or_init(|| (self.stage == "compute").then(|| crate::estimate::role_of(&self.hash)).flatten())
    }

    /// Returns whether this compute shader has a spilled user-data table
    /// (console ray-tracing structure builder), caching the result (#1700).
    pub(crate) fn is_builder_spilled(&self) -> bool {
        *self.builder_spilled.get_or_init(|| {
            use larp_shader::{Container, FourCC};
            if self.stage != "compute" {
                return false;
            }
            let Ok(c) = Container::parse(&self.container) else {
                return false;
            };
            c.part(FourCC::DXIL)
                .and_then(|part| larp_shader::native_programs(part.data).ok())
                .is_some_and(|programs| programs.iter().any(larp_shader::spill::is_spilled))
        })
    }

    /// Host DXIL for pipeline creation: held buffer, or reloaded from the shader cache once shed (without re-pinning). `fallback` mirrors `host::translation`'s unreplaced fallback selection.
    pub(crate) fn dxil_bytes(&self, quad: bool, fallback: bool) -> Option<Arc<[u8]>> {
        self.dxil_bytes_with(quad, fallback, &reload_dxil)
    }
    /// Like [`Self::dxil_bytes`], also selecting the unpromoted (`lean`) translation when
    /// requested by the 64-DWORD root-signature budget guard.
    pub(crate) fn dxil_bytes_for(&self, quad: bool, fallback: bool, lean: bool) -> Option<Arc<[u8]>> {
        if lean {
            return self.unpromoted_dxil_bytes_with(quad, &reload_dxil_variant);
        }
        self.dxil_bytes(quad, fallback)
    }
    /// The unpromoted translation's DXIL: held, or reloaded (without re-pinning)
    /// from the shader cache's unpromoted entry once shed.
    fn unpromoted_dxil_bytes_with(
        &self,
        quad: bool,
        reload: &dyn Fn(&[u8], bool, bool) -> Option<Arc<[u8]>>,
    ) -> Option<Arc<[u8]>> {
        let t = self.unpromoted_translated(quad)?;
        if let Some(bytes) = t.dxil.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            return Some(Arc::clone(bytes));
        }
        if t.replaced || self.container.is_empty() {
            return None;
        }
        reload(&self.container, quad, true)
    }
    fn dxil_bytes_with(&self, quad: bool, fallback: bool, reload: &dyn Fn(&[u8], bool) -> Option<Arc<[u8]>>) -> Option<Arc<[u8]>> {
        let t = if quad { self.quad_translated()? } else if fallback && self.translated().is_some_and(|t| t.replaced) { self.unreplaced_translated()? } else { self.translated()? };
        if let Some(bytes) = t.dxil.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            return Some(Arc::clone(bytes));
        }
        if t.replaced || self.container.is_empty() {
            return None;
        }
        reload(&self.container, quad)
    }
    /// Sheds held DXIL when safely reloadable; returns bytes freed. Never sheds `container`.
    pub(crate) fn shed_dxil_if_safe(&self, quad: bool) -> Option<u64> {
        self.shed_dxil_if_safe_with(quad, shed_dxil_enabled(), &crate::shader_cache::cached_dxil)
    }
    fn shed_dxil_if_safe_with(
        &self,
        quad: bool,
        enabled: bool,
        probe: &dyn Fn(&[u8], bool) -> Option<Vec<u8>>,
    ) -> Option<u64> {
        if !enabled || self.container.is_empty() {
            return None;
        }
        let slot = if quad { &self.quad } else { &self.translated };
        shed_slot(slot, &self.container, quad, probe)
    }
    pub(crate) fn shed_unreplaced_if_safe(&self) -> Option<u64> {
        self.shed_unreplaced_if_safe_with(shed_dxil_enabled(), &crate::shader_cache::cached_dxil)
    }
    fn shed_unreplaced_if_safe_with(
        &self,
        enabled: bool,
        probe: &dyn Fn(&[u8], bool) -> Option<Vec<u8>>,
    ) -> Option<u64> {
        if !enabled || self.container.is_empty() {
            return None;
        }
        shed_slot(&self.unreplaced, &self.container, false, probe)
    }
    /// Sheds the unpromoted translation's (or its quad variant's) held DXIL
    /// when the shader cache's unpromoted entry holds the same bytes.
    pub(crate) fn shed_unpromoted_if_safe(&self, quad: bool) -> Option<u64> {
        self.shed_unpromoted_if_safe_with(quad, shed_dxil_enabled(), &|c, q| {
            crate::shader_cache::cached_dxil_variant(c, q, true)
        })
    }
    fn shed_unpromoted_if_safe_with(
        &self,
        quad: bool,
        enabled: bool,
        probe: &dyn Fn(&[u8], bool) -> Option<Vec<u8>>,
    ) -> Option<u64> {
        if !enabled || self.container.is_empty() {
            return None;
        }
        let slot = if quad { &self.quad_unpromoted } else { &self.unpromoted };
        shed_slot(slot, &self.container, quad, probe)
    }
    /// The translation, made on first use; a shader that does not
    /// translate is logged once.
    #[inline(always)]
    pub(crate) fn translated(&self) -> Option<&Translated> {
        self.translated_shared().map(Arc::as_ref)
    }

    #[inline]
    fn translated_shared(&self) -> Option<&Arc<Translated>> {
        if let Some(t) = self.translated.get() {
            return t.as_ref();
        }
        self.translated_slow()
    }

    #[cold]
    #[inline(never)]
    fn translated_slow(&self) -> Option<&Arc<Translated>> {
        timed(
            &self.translated,
            || {
                let spill_cell = (self.stage == "compute").then_some(&self.builder_spilled);
                let zone = larp_tracy::zone!("shader translation", "{} {}", self.stage, self.hash);
                let unpromoted = crate::shader_cache::replacement_abi(&self.container, &self.hash, Some(self.stage));
                let first = || translate(&self.container, false, unpromoted, spill_cell);
                let mut done = if !crate::hdr::keep_join(&self.hash) && crate::shader_replace::has_interface(&self.hash, self.stage) {
                    crate::shader_links::refusal(&self.container, unpromoted, first)
                } else {
                    first()
                };
                // No replacement takes this translation's bindings (`replacement_abi`):
                // an unbounded root CBV gives way to the unpromoted translation.
                if !unpromoted
                    && done.as_ref().is_ok_and(|t| {
                        unbounded_cbv(promoted_cbv_bounds(), self.stage, &self.hash, "translation", &t.host)
                    })
                    && let Ok(lean) = translate(&self.container, false, true, spill_cell)
                {
                    done = Ok(lean);
                }
                drop(zone);
                // A program that does not translate, with a replacement whose interface is made
                // from the console layout (`shader_replace::without_translation`).
                let mut without = false;
                if let Err(e) = &done
                    && let Some(t) = untranslated(&self.container, &self.hash, Some(self.stage), spill_cell)
                {
                    tracing::debug!(
                        stage = self.stage,
                        hash = %self.hash,
                        error = %e,
                        "shader: does not translate, its replacement is used without a translation"
                    );
                    done = Ok(t);
                    without = true;
                }
                // `LARP_SHADER_SAVE=<dir>`: each shader as the title gave it (`.cdxil`) and as
                // translated (`.dxil`), by the hash crash reports name it with
                if let Some(dir) = std::env::var_os("LARP_SHADER_SAVE") {
                    let dir = std::path::PathBuf::from(dir);
                    let _ = std::fs::create_dir_all(&dir);
                    let stem = format!("{}.{}", self.hash, self.stage);
                    let _ = std::fs::write(dir.join(format!("{stem}.cdxil")), &self.container);
                    if let Ok(t) = &done {
                        let _ = std::fs::write(dir.join(format!("{stem}.dxil")), &t.host.dxil);
                    }
                }
                // Our own code for the program in place of the translation's, its bindings the
                // translation's (`shader_replace`); after the save, which keeps the translator's
                // output.
                match &mut done {
                    Ok(t) => {
                        match replace(&self.container, &self.hash, self.stage, &mut t.host, without) {
                            Ok(replaced) => t.replaced = replaced,
                            Err(e) => done = Err(e),
                        }
                    }
                    Err(_) => crate::shader_replace::untranslated(&self.hash, self.stage),
                }
                if let Ok(t) = &mut done {
                    crate::halves::translated(&self.hash, self.stage, &t.host);
                    #[cfg(feature = "diagnostics")]
                    if let [made, left] = t.host.lds_meetings
                        && made + left > 0
                    {
                        use std::sync::atomic::Ordering::Relaxed;
                        LDS_MEETINGS[0].fetch_add(1, Relaxed);
                        LDS_MEETINGS[1].fetch_add(u64::from(made), Relaxed);
                        LDS_MEETINGS[2].fetch_add(u64::from(left), Relaxed);
                        tracing::debug!(
                            hash = %self.hash,
                            made,
                            left,
                            "console waves in two host waves: LDS meetings made, and left out where no LDS write lies \
                             since they met"
                        );
                    }
                    t.store_dxil();
                }
                match &done {
                    Ok(t) => tracing::trace!(
                        stage = self.stage,
                        hash = %self.hash,
                        user_data = t.host.user_data.len(),
                        samplers = t.host.samplers.len(),
                        "shader: translated"
                    ),
                    Err(e) => tracing::warn!(
                        stage = self.stage,
                        hash = %self.hash,
                        error = %e,
                        "shader: does not translate, its pipelines' draws are dropped"
                    ),
                }
                if let Some(e) = larp_shader::emit::live_quads_fell_back() {
                    tracing::debug!(
                        hash = %self.hash,
                        error = %e,
                        "killed lanes: leave at the kill in this program, which does not translate with them going on \
                         with their quad"
                    );
                }
                #[cfg(feature = "diagnostics")]
                if done.is_ok() && self.stage == "pixel" {
                    let kills = larp_shader::emit::live_quad_kills(&self.container);
                    if kills > 0 {
                        use std::sync::atomic::Ordering::Relaxed;
                        LIVE_QUADS[0].fetch_add(1, Relaxed);
                        LIVE_QUADS[1].fetch_add(kills as u64, Relaxed);
                        tracing::trace!(hash = %self.hash, kills, "killed lanes go on with their quad");
                    }
                }
                #[cfg(feature = "diagnostics")]
                if done.is_ok() {
                    use std::sync::atomic::Ordering::Relaxed;
                    for (k, n) in larp_shader::emit::lane_reads(&self.container).into_iter().enumerate() {
                        if n > 0 {
                            LANE_READS[2 * k].fetch_add(1, Relaxed);
                            LANE_READS[2 * k + 1].fetch_add(n as u64, Relaxed);
                        }
                    }
                }
                done.ok()
            },
        )
    }

    /// Pure translation of the console container without `shader_replace`,
    /// used only as a fallback if D3D12 refuses a pipeline built with a
    /// replaced shader (e.g. an incompatible third-party shader pack).
    #[inline(always)]
    pub(crate) fn unreplaced_translated(&self) -> Option<&Translated> {
        self.unreplaced_translated_shared().map(Arc::as_ref)
    }

    #[inline]
    fn unreplaced_translated_shared(&self) -> Option<&Arc<Translated>> {
        if let Some(t) = self.unreplaced.get() {
            return t.as_ref();
        }
        self.unreplaced_translated_slow()
    }

    #[cold]
    #[inline(never)]
    fn unreplaced_translated_slow(&self) -> Option<&Arc<Translated>> {
        timed(&self.unreplaced, || {
            if self.container.is_empty() {
                return None;
            }
            let spill_cell = (self.stage == "compute").then_some(&self.builder_spilled);
            let zone = larp_tracy::zone!("shader translation (unreplaced fallback)", "{} {}", self.stage, self.hash);
            let mut done = translate(&self.container, false, false, spill_cell);
            if done.as_ref().is_ok_and(|t| {
                unbounded_cbv(promoted_cbv_bounds(), self.stage, &self.hash, "unreplaced fallback", &t.host)
            }) && let Ok(lean) = translate(&self.container, false, true, spill_cell)
            {
                done = Ok(lean);
            }
            drop(zone);
            match done {
                Ok(mut t) => { t.store_dxil(); Some(t) },
                Err(e) => {
                    tracing::warn!(
                        stage = self.stage,
                        hash = %self.hash,
                        error = %e,
                        "shader: unreplaced fallback does not translate"
                    );
                    None
                }
            }
        })
    }

    /// The translation with no binding promoted out of its tables
    /// (`larp_shader::emit::with_promote_cbvs_disabled`) and no replacement:
    /// the stage's smallest set of root parameters. Kept with the shader (no
    /// leaked side table keyed by a copied hash); its DXIL is sheddable like
    /// the other translations' ([`Shader::shed_unpromoted_if_safe`]).
    #[inline(always)]
    pub(crate) fn unpromoted_translated(&self, quad: bool) -> Option<&Translated> {
        self.unpromoted_translated_shared(quad).map(Arc::as_ref)
    }

    #[inline]
    fn unpromoted_translated_shared(&self, quad: bool) -> Option<&Arc<Translated>> {
        if self.container.is_empty() {
            return self.translated_shared();
        }
        let slot = if quad { &self.quad_unpromoted } else { &self.unpromoted };
        if let Some(t) = slot.get() {
            return t.as_ref();
        }
        self.unpromoted_translated_slow(quad)
    }

    #[cold]
    #[inline(never)]
    fn unpromoted_translated_slow(&self, quad: bool) -> Option<&Arc<Translated>> {
        let slot = if quad { &self.quad_unpromoted } else { &self.unpromoted };
        timed(slot, || {
            let spill_cell = (self.stage == "compute").then_some(&self.builder_spilled);
            let zone = larp_tracy::zone!(
                "shader translation (unpromoted fallback)",
                "{} {}",
                self.stage,
                self.hash
            );
            let done = translate(&self.container, quad, true, spill_cell);
            drop(zone);
            match done {
                Ok(mut t) => {
                    t.store_dxil();
                    Some(t)
                }
                Err(e) => {
                    tracing::warn!(
                        stage = self.stage,
                        hash = %self.hash,
                        error = %e,
                        "shader: unpromoted fallback does not translate"
                    );
                    None
                }
            }
        })
    }

    /// The program's hash when it is one of the five Beer RR programs that
    /// have a raw reflection sibling (`larp_shader::emit::rr_raw`).
    pub(crate) fn rr_raw_program(&self) -> Option<u64> {
        let hash = u64::from_str_radix(&self.hash, 16).ok()?;
        larp_shader::emit::rr_raw(hash).then_some(hash)
    }

    /// [`Self::rr_raw_program`] on a boot that prepares raw siblings; `None`
    /// otherwise, before the hash is even parsed.
    pub(crate) fn rr_raw_wanted(&self) -> Option<u64> {
        raw_program_when(crate::rrraw::state::preparing(), || self.rr_raw_program())
    }

    /// The raw reflection sibling, made on first use with the boot's keep mask.
    pub(crate) fn rr_raw_translated(&self) -> Option<&Translated> {
        timed(&self.rr_raw, || self.rr_raw_translated_for(crate::rrraw::state::boot_keep())).map(Arc::as_ref)
    }

    /// The sibling's held DXIL (never shed).
    #[allow(dead_code)] // Beer RR: read by the raw hot swap, not ported to Tequila
    pub(crate) fn rr_raw_dxil(&self) -> Option<Arc<[u8]>> {
        let t = self.rr_raw_translated()?;
        t.dxil.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(Arc::clone)
    }

    pub(crate) fn rr_raw_translated_for(&self, keep: u16) -> Option<Translated> {
        if self.container.is_empty() {
            return None;
        }
        self.rr_raw_program()?;
        let zone = larp_tracy::zone!("shader translation (rr raw variant)", "{}", self.hash);
        let done = translate_rr_raw(&self.container, larp_shader::emit::RrRaw { keep });
        drop(zone);
        match done {
            Ok(mut t) => {
                t.store_dxil();
                Some(t)
            }
            Err(e) => {
                tracing::warn!(hash = %self.hash, keep, error = %e, "rr raw variant: does not translate, the stock program stays bound");
                None
            }
        }
    }

    /// A pixel program's quad mask variant, made on first use: its translation
    /// that begins by killing the pixels the draw's quad sample mask leaves out
    /// and is depth-tested after it runs
    /// (`larp_shader::emit::translate_quad_masked`). None for other stages, for
    /// a program that does not translate, and for one whose code is a
    /// replacement's (a replacement has no variant): its draws with a quad
    /// sample mask are drawn whole. Each is said once.
    #[inline(always)]
    pub(crate) fn quad_translated(&self) -> Option<&Translated> {
        self.quad_translated_shared().map(Arc::as_ref)
    }

    #[inline]
    fn quad_translated_shared(&self) -> Option<&Arc<Translated>> {
        if let Some(t) = self.quad.get() {
            return t.as_ref();
        }
        self.quad_translated_slow()
    }

    #[cold]
    #[inline(never)]
    fn quad_translated_slow(&self) -> Option<&Arc<Translated>> {
        timed(
            &self.quad,
            || {
                if self.stage != "pixel" || self.translated()?.replaced {
                    if self.stage == "pixel" {
                        tracing::warn!(
                            hash = %self.hash,
                            "quad mask variant: none for a replaced pixel program, its draws with a quad sample \
                             mask are drawn whole"
                        );
                    }
                    return None;
                }
                let zone = larp_tracy::zone!("shader translation (quad mask variant)", "{}", self.hash);
                let mut done = translate(&self.container, true, false, None);
                if done.as_ref().is_ok_and(|t| {
                    unbounded_cbv(promoted_cbv_bounds(), self.stage, &self.hash, "quad mask variant", &t.host)
                }) && let Ok(lean) = translate(&self.container, true, true, None)
                {
                    done = Ok(lean);
                }
                drop(zone);
                match done {
                    Ok(mut t) => { t.store_dxil();
                        let first = depth_first(&self.container);
                        let stores = t.stores || t.stores_images;
                        tracing::trace!(
                            hash = %self.hash,
                            depth_tested_first_on_the_console = first,
                            stores,
                            "quad mask variant: translated"
                        );
                        #[cfg(feature = "diagnostics")]
                        crate::draw::quad_variant_translated(first, stores);
                        Some(t)
                    }
                    Err(e) => {
                        tracing::warn!(
                            hash = %self.hash,
                            error = %e,
                            "quad mask variant: does not translate, draws with a quad sample mask are drawn whole"
                        );
                        None
                    }
                }
            },
        )
    }
}

/// Only a read of the persisted variant can justify dropping the held bytes.
fn shed_slot(
    slot: &OnceLock<Option<Arc<Translated>>>,
    container: &[u8],
    quad: bool,
    probe: &dyn Fn(&[u8], bool) -> Option<Vec<u8>>,
) -> Option<u64> {
    let t = slot.get()?.as_ref()?;
    if t.replaced {
        return None;
    }
    let held = t.dxil.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
    if probe(container, quad).as_deref() != Some(&held[..]) {
        return None;
    }
    let taken = t.dxil.lock().unwrap_or_else(|e| e.into_inner()).take()?;
    let len = taken.len() as u64;
    KEPT[2].fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    KEPT[3].fetch_sub(len, std::sync::atomic::Ordering::Relaxed);
    Some(len)
}
/// The time taken to have a shader's translation (or its quad mask
/// variant's), in ns since the start: by the thread that made it (with the
/// cache's read and the console program's parse; a variant's includes its
/// program's translation where that was made for it), and by threads that
/// waited for another's to be made. Read by the "host pipelines: all made" line.
pub(crate) static TRANSLATION_NS: [std::sync::atomic::AtomicU64; 2] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// `cell`'s translation, made by `init` on first use, its time counted in
/// [`TRANSLATION_NS`] unless it was there already.
fn timed(cell: &OnceLock<Option<Arc<Translated>>>, init: impl FnOnce() -> Option<Translated>) -> Option<&Arc<Translated>> {
    if let Some(t) = cell.get() {
        return t.as_ref();
    }
    let began = std::time::Instant::now();
    let mut made_here = false;
    let t = cell.get_or_init(|| {
        made_here = true;
        init().map(Arc::new)
    });
    let ns = u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX);
    TRANSLATION_NS[usize::from(!made_here)].fetch_add(ns, std::sync::atomic::Ordering::Relaxed);
    t.as_ref()
}

/// Whether the console depth-tests the pixel program of `container` before it
/// runs (its depth control's test-before-the-program bit, 12, with no depth,
/// stencil or coverage export, bits 0 to 2 and 8). For the diagnostics'
/// counts: the translation declares such a program early depth and stencil
/// to the host unless its outputs' kinds forbid it (`larp_shader`
/// `lower::early_depth`), and its quad mask variant does not.
fn depth_first(container: &[u8]) -> bool {
    use larp_shader::{Container, FourCC, HwStage, native::StageIo};
    let Some(programs) = Container::parse(container)
        .ok()
        .and_then(|c| larp_shader::native_programs(c.part(FourCC::DXIL)?.data).ok())
    else {
        return false;
    };
    programs.iter().any(|p| {
        matches!((p.stage, &p.io), (HwStage::Ps, StageIo::Ps { db_shader_control, .. })
            if db_shader_control & 1 << 12 != 0 && db_shader_control & (0b111 | 1 << 8) == 0)
    })
}

/// The pixel stage of the quad mask variant of a pipeline that has none, for
/// its first stage `first` (`larp_shader::emit::quad_mask_ps`): it reads
/// nothing of the title's and stores nothing.
pub(crate) fn quad_mask_stage(first: &Shader) -> Option<Arc<Shader>> {
    let first_dxil = first.dxil_bytes(false, false)?;
    let mut host = match larp_shader::emit::quad_mask_ps(&first_dxil) {
        Ok(host) => host,
        Err(e) => {
            tracing::warn!(first = %first.hash, error = %e, "quad mask variant: no pixel stage made");
            return None;
        }
    };
    let dxil = Arc::from(std::mem::take(&mut host.dxil));
    let translated = OnceLock::new();
    let _ = translated.set(Some(Arc::new(Translated {
        host,
        used: Vec::new(),
        stores: false,
        stores_by_address: false,
        stores_images: false,
        threads: None,
        replaced: false,
        dxil: Mutex::new(Some(dxil)),
        plan: OnceLock::new(),
    })));
    Some(Arc::new(Shader {
        stage: "pixel",
        // (not a program's hash: nothing is found by it)
        hash: format!("{}-quad-mask", first.hash),
        cull: false,
        followed: OnceLock::from(None),
        container: Vec::new(),
        builder_spilled: OnceLock::new(),
        translated,
        compile_started: Default::default(),
        unreplaced: OnceLock::new(),
        quad: OnceLock::new(),
        unpromoted: OnceLock::new(),
        quad_unpromoted: OnceLock::new(),
        rr_raw: OnceLock::new(),
    }))
}

/// Select the same DXIL for offline pipeline checks and gameplay. A translation
/// that omits a screen effect must stay in use. For example, restoring the
/// gradient in the composite alone produces blocks the size of the exposure
/// grid. An interface-only replacement has no translation to strip or fall
/// back to, so it must actually supply code.
fn replace(
    container: &[u8],
    hash: &str,
    stage: &str,
    host: &mut larp_shader::emit::HostShader,
    without: bool,
) -> Result<bool, String> {
    if !without && crate::hdr::keep_join(hash) { return Ok(false); }
    let stripped = !without && crate::shader_cache::postfx_strips(container).any();
    if stripped && crate::shader_replace::has(hash, stage) {
        tracing::info!(
            stage,
            hash,
            "shader replacement not used: screen effects are left out of this program, \
             its replacement has them; the translation without them is used"
        );
    }
    select_replacement(without, stripped, || crate::shader_replace::apply(hash, stage, host).is_some())
}

fn select_replacement(
    without: bool,
    stripped: bool,
    apply: impl FnOnce() -> bool,
) -> Result<bool, String> {
    if !without && stripped {
        return Ok(false);
    }
    let replaced = apply();
    if without && !replaced {
        return Err("it does not translate, and its replacement was refused".to_owned());
    }
    Ok(replaced)
}

#[test]
fn offline_and_gameplay_share_replacement_and_fallback_rules() {
    assert!(!select_replacement(false, true, || panic!("stripped")).unwrap());
    assert!(select_replacement(false, false, || true).unwrap());
    assert!(!select_replacement(false, false, || false).unwrap());
    assert!(select_replacement(true, true, || true).unwrap());
    assert!(select_replacement(true, false, || false).is_err());
    let err = shader_for_preparation(b"not a container", "0000000000000000", Err("raw".into()));
    assert!(matches!(err, Err(e) if e == "raw"));
}

/// Use the discovered container hash and the owned result from
/// [`crate::shader_cache::warm_container`]. The raw disk entry stays reusable
/// when a replacement is updated, removed or rejected.
pub fn shader_for_preparation(
    container: &[u8],
    hash: &str,
    translated: Result<larp_shader::emit::HostShader, String>,
) -> Result<larp_shader::emit::HostShader, String> {
    let (mut host, without) = match translated {
        // As gameplay's [`Shader::translated`]: an unbounded root CBV runs unpromoted.
        Ok(host) => {
            let stage = crate::shader_replace::stage_name(host.stage).unwrap_or("");
            let lean = unbounded_cbv(promoted_cbv_bounds(), stage, hash, "preparation", &host)
                .then(|| crate::shader_cache::host_shader_unpromoted(container).ok())
                .flatten();
            (lean.unwrap_or(host), false)
        }
        Err(e) => (untranslated(container, hash, None, None).ok_or(e)?.host, true),
    };
    if let Some(stage) = crate::shader_replace::stage_name(host.stage) {
        replace(container, hash, stage, &mut host, without)?;
    }
    Ok(host)
}

/// For a program that does not translate, what its replacement binds when
/// the folder has one with an interface (`shader_replace::without_translation`),
/// and the console resources its code reads, as [`translate`] gives them.
fn untranslated(
    container: &[u8],
    hash: &str,
    stage: Option<&str>,
    builder_spilled: Option<&OnceLock<bool>>,
) -> Option<Translated> {
    use larp_shader::{Container, FourCC};
    let c = Container::parse(container).ok()?;
    let programs = larp_shader::native_programs(c.part(FourCC::DXIL)?.data).ok()?;
    if let Some(cell) = builder_spilled {
        let _ = cell.set(programs.iter().any(larp_shader::spill::is_spilled));
    }
    use larp_shader::HwStage;
    let native = programs.iter().find(|p| matches!(p.stage, HwStage::Vs | HwStage::Ps | HwStage::Ms | HwStage::Cs))?;
    let stage = stage.or_else(|| crate::shader_replace::stage_name(native.stage))?;
    if crate::hdr::keep_join(hash) { return None; }
    let host = crate::shader_replace::without_translation(hash, stage, native)?;
    Some(native_half(host, programs))
}

/// The translation of `container`, or with `quad_masked` its quad mask variant
/// (`larp_shader::emit::translate_quad_masked`).
fn translate(
    container: &[u8],
    quad_masked: bool,
    unpromoted: bool,
    builder_spilled: Option<&OnceLock<bool>>,
) -> Result<Translated, String> {
    use larp_shader::{Container, FourCC};
    // The translation depends on it (a view index past a capped heap).
    crate::descriptor::host::probe_view_limit();
    let c = Container::parse(container).map_err(|e| e.to_string())?;
    let programs = match c.part(FourCC::DXIL) {
        Some(part) => larp_shader::native_programs(part.data).map_err(|e| e.to_string())?,
        None => Vec::new(),
    };
    if let Some(cell) = builder_spilled {
        let _ = cell.set(programs.iter().any(larp_shader::spill::is_spilled));
    }
    let host = if quad_masked && unpromoted {
        crate::shader_cache::host_shader_quad_unpromoted(container)?
    } else if quad_masked {
        crate::shader_cache::host_shader_quad_masked(container)?
    } else if unpromoted {
        crate::shader_cache::host_shader_unpromoted(container)?
    } else {
        crate::shader_cache::host_shader(container)?
    };
    Ok(native_half(host, programs))
}

/// The raw reflection sibling of `container` (`larp_shader::emit::translate_rr_raw`).
fn translate_rr_raw(container: &[u8], raw: larp_shader::emit::RrRaw) -> Result<Translated, String> {
    use larp_shader::{Container, FourCC};
    crate::descriptor::host::probe_view_limit();
    let c = Container::parse(container).map_err(|e| e.to_string())?;
    let programs = match c.part(FourCC::DXIL) {
        Some(part) => larp_shader::native_programs(part.data).map_err(|e| e.to_string())?,
        None => Vec::new(),
    };
    let host = crate::shader_cache::host_shader_rr_raw(container, raw)?;
    Ok(native_half(host, programs))
}

/// `program()` only on a boot that prepares raw siblings.
fn raw_program_when(preparing: bool, program: impl FnOnce() -> Option<u64>) -> Option<u64> {
    if preparing { program() } else { None }
}

/// `LARP_PROMOTED_CBV_BOUNDS` (default on; `0`/`off`/`false`/`no` turns it
/// off): a program whose promoted root CBV (`LARP_PROMOTE_CBVS`) it reads where
/// a root view has no bound runs its unpromoted translation instead
/// ([`unbounded_cbv`]). Every other program keeps its root CBVs.
pub(crate) const PROMOTED_CBV_BOUNDS_ENV: &str = "LARP_PROMOTED_CBV_BOUNDS";

fn promoted_cbv_bounds() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::perf_flags::flag_on_default_on(std::env::var(PROMOTED_CBV_BOUNDS_ENV).ok().as_deref()))
}

/// Programs that run their unpromoted translation for [`unbounded_cbv`].
static UNBOUNDED_CBV_PROGRAMS: AtomicU64 = AtomicU64::new(0);

/// Whether the promoted translation `host` reads one of its root CBVs where
/// no binding bounds it (`HostShader::unbounded_promoted_cbv`: at an offset
/// its code computes, or past the 64 KiB a CBV spans), with the bounds check
/// on (`enabled`, [`PROMOTED_CBV_BOUNDS_ENV`]). Such a program runs its
/// unpromoted translation, whose table path bounds the read by the view's
/// room as the console bounds it by the view's size: through the root view
/// the read returned the bytes after the host's copy of the view (the frame's
/// other constants), and the textures of the objects it drew flickered.
fn unbounded_cbv(enabled: bool, stage: &str, hash: &str, variant: &str, host: &larp_shader::emit::HostShader) -> bool {
    if !enabled {
        return false;
    }
    let Some(u) = host.unbounded_promoted_cbv() else {
        return false;
    };
    if UNBOUNDED_CBV_PROGRAMS.fetch_add(1, Ordering::Relaxed) == 0 {
        tracing::info!(
            "promoted root CBVs: a program that reads one at offsets its code computes runs unpromoted \
             ({PROMOTED_CBV_BOUNDS_ENV}=0 keeps it promoted)"
        );
    }
    tracing::debug!(
        stage,
        hash,
        variant,
        b_reg = u.b_reg,
        table = u.slot,
        entry = u.entry,
        end = u.end,
        computed = u.computed,
        "shader: a promoted root CBV is read where no root view bounds it; its unpromoted translation is used"
    );
    true
}

/// [`Translated`] of `host` and the console programs of its container.
fn native_half(host: larp_shader::emit::HostShader, programs: Vec<larp_shader::NativeProgram>) -> Translated {
    use larp_shader::HwStage;
    let (mut stores, mut stores_by_address, mut stores_images) = if programs.is_empty() {
        (true, true, true)
    } else {
        (false, false, false)
    };
    for program in &programs {
        if stores && stores_by_address && stores_images {
            break;
        }
        let (s, a, i) = store_flags(program);
        stores |= s;
        stores_by_address |= a;
        stores_images |= i;
    }
    let threads = programs.iter().find_map(|p| match p.io {
        larp_shader::native::StageIo::Cs(cs) => Some(cs.threads),
        _ => None,
    });
    let used = programs
        .into_iter()
        .find(|p| {
            matches!(
                p.stage,
                HwStage::Vs | HwStage::Ps | HwStage::Ms | HwStage::Cs
            )
        })
        .map(|p| p.used)
        .unwrap_or_default();
    Translated { host, used, stores, stores_by_address, stores_images, threads, replaced: false, dxil: Mutex::new(None), plan: OnceLock::new() }
}

/// The console's ray-tracing structure builder (`XboxBvhBuilder.dll`; its programs are the
/// ones with a spilled user-data table) never runs: its calls are answered by host structures
/// (`crate::bvh`), so its stages are dispatched only when those calls are not hooked. Its
/// pipelines are created by the DLL as any other; none gets a host pipeline, and a dispatch of
/// one is dropped (`draw.rs`).
/// Whether `shaders` are a pipeline of the structure builder.
fn of_builder(shaders: &[Arc<Shader>]) -> bool {
    let [shader] = shaders else { return false };
    shader.is_builder_spilled()
}

/// Whether the title's pipeline `this` is one of the structure builder's.
#[inline]
pub(crate) fn is_builder(this: This) -> bool {
    !this.is_null() && pipeline(this).builder
}

/// Classifies a console program's store capabilities in a single GFX10 decode pass (#1700):
/// `(stores, stores_by_address, stores_images)`. Unknown/undecodable programs or indirect
/// jumps fail closed (`true`). Scratch stores never count as buffer or address stores.
fn store_flags(program: &larp_shader::NativeProgram) -> (bool, bool, bool) {
    use larp_shader::gfx10::{Encoding, decode};
    let Ok(code) = decode(&program.code) else {
        return (true, true, true);
    };
    let (mut stores, mut by_address, mut images) = (false, false, false);
    for i in &code {
        let name = i.name();
        match i.encoding {
            Encoding::Mubuf | Encoding::Mtbuf => {
                if name.is_none_or(|n| (n.contains("store") || n.contains("atomic")) && !n.contains("scratch")) {
                    stores = true;
                }
            }
            Encoding::Smem | Encoding::Flat | Encoding::Global => {
                if name.is_none_or(|n| (n.contains("store") || n.contains("atomic")) && !n.contains("scratch")) {
                    stores = true;
                    by_address = true;
                }
            }
            Encoding::Mimg => {
                if name.is_none_or(|n| n.contains("store") || n.contains("atomic")) {
                    images = true;
                }
            }
            Encoding::Sop1 => {
                if name.is_none_or(|n| matches!(n, "s_setpc_b64" | "s_swappc_b64")) {
                    stores = true;
                    by_address = true;
                }
            }
            _ => {}
        }
        if stores && by_address && images {
            break;
        }
    }
    (stores, by_address, images)
}

#[repr(C)]
struct Pipeline {
    object: Object,
    packet: [u32; 8],
    /// Immutable draw decisions, next to the packet and bind state.
    builder: bool,
    skipped: bool,
    /// Whether a list has bound it yet (its shaders are logged then).
    bound: std::sync::atomic::AtomicBool,
    /// What its host pipeline is made from, and the host pipeline once made
    /// (by a worker: the title may release the pipeline meanwhile).
    host: make::Binding,
    /// Its quad mask variant's ([`quad_pipeline`]): the one queued at the
    /// start if the list had it (`make::listed`), else queued when a draw
    /// first asks for it.
    quad: OnceLock<make::Binding>,
    /// Each used stage's container.
    shaders: Vec<Arc<Shader>>,
}
const _: () = assert!(offset_of!(Pipeline, packet) == 0x10);

/// Stage names, in description order.
const GRAPHICS_STAGES: [&str; 5] = ["vertex", "pixel", "domain", "hull", "geometry"];

#[inline]
fn pipeline<'a>(this: This) -> &'a Pipeline {
    // SAFETY: the title passes one of our pipelines.
    unsafe { &*this.cast::<Pipeline>() }
}

/// List method: logs each pipeline's shaders the first time a list binds
/// it, so a run lists the shaders its frames need first.
#[inline]
pub(crate) fn bound(this: This) {
    use std::sync::atomic::Ordering::Relaxed;

    if this.is_null() {
        return;
    }
    let p = pipeline(this);
    // Shared by recording workers. Only first use needs an exclusive cache
    // line. A racing first bind must still elect exactly one logger.
    if !p.bound.load(Relaxed) {
        first_bind(p, this);
    }
}

#[cold]
fn first_bind(p: &Pipeline, this: This) {
    if p.bound.swap(true, Ordering::Relaxed) {
        return;
    }
    let frame = crate::frame::current();
    for shader in &p.shaders {
        tracing::trace!(pipeline = ?this, frame, stage = shader.stage, size = shader.container.len(), hash = %shader.hash, "pipeline: first bind");
    }
}

/// The host pipeline of a title pipeline; `None` if one of its shaders does
/// not translate, the host refuses it, or it is still being made (its first
/// use starts that, see [`make`]).
#[inline]
pub(crate) fn host_pipeline<'a>(this: This) -> Option<&'a host::HostPipeline> {
    if this.is_null() {
        return None;
    }
    pipeline(this).host.ready()
}

/// Non-blocking peek of a title pipeline's host pipeline for read-only draw
/// probes so they never queue or trigger a pipeline wait before `prepare`.
#[inline]
pub(crate) fn peek_host_pipeline<'a>(this: This) -> Option<&'a host::HostPipeline> {
    if this.is_null() {
        return None;
    }
    pipeline(this).host.peek()
}

/// The quad mask variant of a title pipeline's host pipeline: its pixel
/// program's variant in place of the program (`Shader::quad_translated`), or a
/// pixel stage that kills by the mask where it has none, and the sample mask
/// all enabled (the quad mask takes the pipeline's place). Queued on first use;
/// `None` while it is being made, or if it cannot be made.
#[inline]
pub(crate) fn quad_pipeline<'a>(this: This) -> Option<&'a host::HostPipeline> {
    if this.is_null() {
        return None;
    }
    let p = pipeline(this);
    p.quad.get_or_init(|| p.host.quad()).ready()
}

/// `LARP_QUAD_PREWARM` (Tequila default `masked`; `0`/`off` restores
/// VODKA's opt-in behaviour): which draws queue their pipeline's quad mask
/// variant ahead of the title's first fade with it ([`prewarm_quad`]).
///
/// Prewarming shortens the time spent using the base pipeline while the
/// mask variant is built. Queued ahead at the draw that first sets a
/// whole-quad mask (the fade's start), the variant is made by the workers
/// in the background and is ready, or nearly, by the fade's first partial
/// mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QuadPrewarm {
    /// The variant is queued when a draw first needs it, and the draws drawn
    /// whole until it is made (VODKA's behaviour, #1640).
    Off,
    /// `1`/`on`/`masked`: also when a draw has a quad sample mask set that
    /// enables the whole quad (the title's fades set masks; a full one is the
    /// fade's start or end).
    Masked,
    /// `mesh`: also at every draw with a mesh-shader pipeline (the startup
    /// list's heuristic for variants, `make::created`).
    Mesh,
}

/// Unset or unrecognised: the default, [`QuadPrewarm::Masked`]. Explicit
/// `0`/`off`/`false`/`no`/`none` turn it off.
fn parse_quad_prewarm(value: Option<&str>) -> QuadPrewarm {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "false" | "no" | "none") => QuadPrewarm::Off,
        Some("mesh" | "all") => QuadPrewarm::Mesh,
        _ => QuadPrewarm::Masked,
    }
}

/// `LARP_QUAD_PREWARM`, read once.
pub(crate) fn quad_prewarm() -> QuadPrewarm {
    static MODE: OnceLock<QuadPrewarm> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = parse_quad_prewarm(std::env::var("LARP_QUAD_PREWARM").ok().as_deref());
        if mode == QuadPrewarm::Off {
            tracing::info!("pipelines: quad mask variants are made at the first fade only (LARP_QUAD_PREWARM=0)");
        } else {
            tracing::info!(?mode, "pipelines: quad mask variants are made ahead of the title's first fade (LARP_QUAD_PREWARM)");
        }
        mode
    })
}

/// Whether a draw whose quad mask leaves the quad whole (`masked`: a mask
/// is set) with a host pipeline that is `mesh` queues its variant ahead.
pub(crate) fn wants_quad_prewarm(masked: bool, mesh: bool) -> bool {
    match quad_prewarm() {
        QuadPrewarm::Off => false,
        QuadPrewarm::Masked => masked,
        QuadPrewarm::Mesh => masked || mesh,
    }
}

/// Queues the quad mask variant of a title pipeline ahead of its first use
/// (`make::prewarm`), once: a pipeline whose variant a draw has asked for
/// or that was queued already costs one load.
pub(crate) fn prewarm_quad(this: This) {
    if this.is_null() {
        return;
    }
    let p = pipeline(this);
    if p.quad.get().is_some() || p.builder {
        return;
    }
    let q = p.quad.get_or_init(|| p.host.quad());
    if make::prewarm(q.pending()) {
        crate::culltrace::note(crate::culltrace::Why::QuadPrewarmed);
    }
}

/// Host pipelines queued and not made yet.
pub(crate) fn making() -> u64 {
    make::waiting()
}

/// Pipelines currently retained for use, excluding discarded warmups and cold releases.
pub(crate) use make::live_count as live_host_count;
pub(crate) use make::cut_counts;

/// Host pipelines, for the performance panel: made (compiled by the
/// driver) and loaded from the library since the start; being made now (our
/// translation and the driver's compile), and queued and not made yet.
pub(crate) fn host_counts() -> [u64; 4] {
    use std::sync::atomic::Ordering::Relaxed;
    [blobs::MADE.load(Relaxed), blobs::LOADED.load(Relaxed), make::making_now(), make::waiting()]
}

/// Draws and dispatches dropped since the last [`take_drops`], by reason
/// (diagnostics).
#[cfg(feature = "diagnostics")]
static DROPS: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);

/// Shader hashes as printed in the pipeline diagnostics.
fn parse_skip_hashes(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|hash| !hash.is_empty())
        .filter_map(|hash| {
            if hash.len() == 16 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                Some(hash.to_ascii_lowercase())
            } else {
                tracing::warn!(
                    hash,
                    "LARP_SKIP_PIPELINES: expects 16-digit shader hashes, this one is ignored"
                );
                None
            }
        })
        .collect()
}

fn skipped_shader(shaders: &[Arc<Shader>]) -> Option<&str> {
    static HASHES: OnceLock<Vec<String>> = OnceLock::new();
    let hashes = HASHES.get_or_init(|| {
        let value = std::env::var("LARP_SKIP_PIPELINES").unwrap_or_default();
        parse_skip_hashes(&value)
    });
    skipped_by(shaders, hashes)
}

fn skipped_by<'a>(shaders: &'a [Arc<Shader>], hashes: &[String]) -> Option<&'a str> {
    if hashes.is_empty() || shaders.iter().any(|shader| shader.cull) {
        return None;
    }
    shaders
        .iter()
        .find(|shader| hashes.contains(&shader.hash))
        .map(|shader| shader.hash.as_str())
}

#[inline]
pub(crate) fn is_skipped(this: This) -> bool {
    !this.is_null() && pipeline(this).skipped
}

/// Counts a draw or dispatch of `this` intentionally skipped or dropped
/// for want of a host pipeline (diagnostics).
#[cfg(feature = "diagnostics")]
pub(crate) fn note_drop(this: This) {
    let why = if this.is_null() {
        Some("no pipeline set".to_owned())
    } else {
        let p = pipeline(this);
        skipped_shader(&p.shaders)
            .map(|hash| format!("skipped shader {hash}"))
            .or_else(|| {
                let why = make::missing(p.host.pending());
                if why.as_deref() == Some("being made") {
                    make::note_dropped(p.host.pending());
                }
                why
            })
    };
    if let Some(why) = why {
        note_why_of(this, why);
    }
}

/// Counts a draw or dispatch dropped for `why` (diagnostics).
#[cfg(feature = "diagnostics")]
pub(crate) fn note_why(why: String) {
    note_why_of(std::ptr::null_mut(), why);
}

/// [`note_why`] for a draw or dispatch of `this`: its listing line names
/// the pipeline's programs (and whether they are the structure builder's).
#[cfg(feature = "diagnostics")]
pub(crate) fn note_why_of(this: This, why: String) {
    crate::capture::op(0, || {
        let mut line = format!("DROPPED {why}");
        if !this.is_null() {
            let p = pipeline(this);
            for shader in &p.shaders {
                line.push_str(" | ");
                line.push_str(&shader.hash);
                if p.builder {
                    line.push_str(" (the structure builder's)");
                }
            }
        }
        line
    });
    let mut drops = DROPS.lock().unwrap_or_else(|e| e.into_inner());
    *drops.get_or_insert_with(HashMap::new).entry(why).or_default() += 1;
}

/// The drops counted since the last call, most first (diagnostics).
#[cfg(feature = "diagnostics")]
pub(crate) fn take_drops() -> Vec<(String, u64)> {
    let drops = DROPS.lock().unwrap_or_else(|e| e.into_inner()).take();
    let mut drops: Vec<(String, u64)> = drops.into_iter().flatten().collect();
    // Frame reports only show the first 40 reasons. Keep ties ordered so
    // a HashMap iteration order change cannot change which reasons appear.
    drops.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    drops
}

/// The stage's container, if it has one.
fn copy(stage: &'static str, code: &Bytecode) -> Option<Arc<Shader>> {
    if code.code.is_null() || code.size == 0 {
        return None;
    }
    // SAFETY: the title passes `size` bytes of shader code.
    let bytes = unsafe { std::slice::from_raw_parts(code.code, code.size) };
    Some(repeats::container(bytes, || shader(stage, bytes)))
}

fn hand_out(
    shaders: Vec<Arc<Shader>>,
    graphics: Option<Arc<host::GraphicsState>>,
    mut record: created::Record,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    tracing::trace!(?shaders, "pipeline: created");
    let host = make::Pending::of_stream(shaders.clone(), graphics, record.state());
    let builder = of_builder(&shaders);
    // The structure builder's are never made; every other is queued for
    // the workers now, and listed for the next start.
    let host = if builder || shaders.is_empty() {
        Arc::new(host)
    } else {
        for s in &shaders {
            record.shader(s);
        }
        created::note(host.key(), &record, &shaders);
        make::created(host)
    };
    let quad = OnceLock::new();
    let pipeline = Box::new(Pipeline {
        object: Object::new(&FUNCTIONS),
        packet: [0; 8],
        host: make::Binding::new(host),
        quad,
        builder,
        skipped: skipped_shader(&shaders).is_some(),
        shaders,
        bound: std::sync::atomic::AtomicBool::new(false),
    });
    object::hand_out(PIPELINE, pipeline, iid, &PIPELINE_IIDS, out)
}

/// Device method.
pub(crate) extern "system" fn create_graphics(
    _: This,
    desc: *const GraphicsHead,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    let stages = GRAPHICS_STAGES.iter().zip(&desc.stages);
    let shaders = stages.filter_map(|(s, c)| copy(s, c)).collect();
    hand_out(shaders, None, created::Record::new(false), iid, out)
}

/// Device method.
pub(crate) extern "system" fn create_compute(
    _: This,
    desc: *const ComputeHead,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    hand_out(
        copy("compute", &desc.stage).into_iter().collect(),
        None,
        created::Record::new(false),
        iid,
        out,
    )
}

/// Device method 0x1f0: the plain compute description plus console
/// extensions `(desc, extension count, extensions, iid, out)`.
/// shortcut: the extensions (console shader settings) are ignored, as is
/// the rest of the description.
pub(crate) extern "system" fn create_compute_x(
    this: This,
    desc: *const ComputeHead,
    _extensions: u32,
    _extended: *const u8,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    create_compute(this, desc, iid, out)
}

/// A pipeline described as a stream: its size and the subobjects, each a
/// type then its data, padded to 8 bytes.
#[repr(C)]
pub(crate) struct StreamDesc {
    size: usize,
    stream: *const u8,
}

/// A subobject type's size (type included), and the stage it is if it is a
/// shader. The console numbers amplification and mesh shaders 23 and 24
/// (PC: 24 and 25); its own types from 25 on are not sized yet.
fn subobject(kind: u32) -> Option<(usize, Option<&'static str>)> {
    let stage = |name| Some((24, Some(name)));
    match kind {
        1 => stage("vertex"),
        2 => stage("pixel"),
        3 => stage("domain"),
        4 => stage("hull"),
        5 => stage("geometry"),
        6 => stage("compute"),
        23 => stage("amplification"),
        24 => stage("mesh"),
        0 => Some((16, None)),
        12 | 19 => Some((24, None)),
        7 | 15 => Some((40, None)),
        8 => Some((336, None)),
        10 => Some((48, None)),
        11 => Some((56, None)),
        17 => Some((16, None)),
        21 => Some((64, None)),
        22 => Some((32, None)),
        9 | 13 | 14 | 16 | 18 | 20 => Some((8, None)),
        _ => None,
    }
}

/// Device method: a pipeline from a stream; the shaders are kept, and the
/// graphics state for the host pipeline.
pub(crate) extern "system" fn create_stream(
    _: This,
    desc: *const StreamDesc,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    if desc.stream.is_null() {
        return E_INVALIDARG;
    }
    let mut shaders = Vec::new();
    let mut graphics = host::GraphicsState::default();
    let mut record = created::Record::new(true);
    let mut at = 0;
    while at + 8 <= desc.size {
        // SAFETY: inside the stream the title passes.
        let kind = unsafe { desc.stream.add(at).cast::<u32>().read_unaligned() };
        let Some((size, stage)) = subobject(kind) else {
            tracing::warn!(
                kind,
                at,
                "pipeline subobject: of unknown size, the rest of the description is ignored"
            );
            break;
        };
        if let Some(stage) = stage {
            // SAFETY: a shader subobject has its bytecode at +8 (may be unaligned; larp #5473).
            let code = unsafe { desc.stream.add(at + 8).cast::<Bytecode>().read_unaligned() };
            shaders.extend(copy(stage, &code));
        }
        // SAFETY: a whole subobject of this kind, `size` bytes, lies at `at`.
        unsafe {
            if graphics.read(kind, desc.stream.add(at)) {
                record.subobject(kind, desc.stream.add(at), size);
            }
        }
        at += size;
    }
    hand_out(shaders, Some(Arc::new(graphics)), record, iid, out)
}

extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    let found = object::is(iid, &PIPELINE_IIDS).then_some(this);
    object::answer(PIPELINE, iid, found, out)
}
extern "system" fn release(this: This) -> u32 {
    object::release_boxed::<Pipeline>(this)
}

/// IUnknown 3, object 4, device child 1, pipeline 3.
static FUNCTIONS: Table<24> = {
    let mut f = object::d3d12_object(object::missing_table::<PIPELINE, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = object::parent_device as *const (); // 0x38
    Table(f)
};

mod blobs;
pub(crate) mod blobs_pack;
pub(crate) mod catalog;
mod created;
#[allow(dead_code)]
pub(crate) mod cs_canon;
#[allow(dead_code)]
pub(crate) mod dual;
#[allow(dead_code)]
pub(crate) mod gfx_canon;
pub(crate) mod host;
mod meshtrim;
pub(crate) mod samplers;
mod kin;
mod make;
mod manifest;
mod repeats;
#[allow(dead_code)]
pub(crate) mod replaced;
#[allow(dead_code)]
pub(crate) mod roots;

pub use host::compiler_guard::with_offline_shader;

/// Has the blobs' writer append to the lists of the title's creations
/// (`blobs::save_soon`); called by the host's sweep.
pub(crate) fn save_lists_soon() {
    blobs::save_soon();
}

/// The pipelines' part of the report when the host device is removed
/// (`blobs::removal_note`).
pub(crate) fn removal_note() -> String {
    blobs::removal_note()
}

/// `dump` prints every thread's stack (`larp_loader::dump_stacks`); the
/// stall observer calls it once a run, at its second report of a stall
/// (`crate::stall`).
pub fn stacks_at_stall(dump: fn()) {
    crate::stall::stacks_with(dump);
}

/// Keeps compiled host pipelines, and the list of the pipelines the title
/// creates, in `dir` (a folder of the cache) across runs.
pub fn use_pipeline_cache(dir: std::path::PathBuf) {
    blobs::use_pipeline_cache(dir);
}

/// The title's watchdog heartbeat is at `at` (`larp_loader::watchdog_heartbeat`):
/// while the title's threads wait for pipelines it is fed ([`make`]).
pub fn feed_watchdog_at(at: usize) {
    make::feed_watchdog_at(at);
}

// Set once, before title code starts, only for builds with a verified loading
// barrier. An unknown build or a failed hook retains the original menu hold.
static PHASE_WAIT_INSTALLED: AtomicBool = AtomicBool::new(false);

pub fn render_phase_wait_installed() {
    PHASE_WAIT_INSTALLED.store(true, Ordering::Release);
}

fn gate_menu_input(startup: bool, phase_wait_installed: bool) -> bool {
    startup && !phase_wait_installed
}

/// All keyboard, controller and mouse paths consult the same gate. Background
/// compilation still uses its full startup worker pool until the queue drains.
pub fn holding_input() -> bool {
    gate_menu_input(make::startup_active(), PHASE_WAIT_INSTALLED.load(Ordering::Acquire))
}

pub(crate) fn startup_active() -> bool {
    make::startup_active()
}

pub(crate) use make::{
    avail_memory_headroom, drawn_preload_floor, recovering_preloads, resample_drawn_preloads,
};

/// Lets host pipelines no draw has used for minutes go under memory
/// pressure (`created::cold`, `make::sweep_cold`): their slots emptied,
/// the host pipelines retired behind every recording and submission that
/// may name them, made again from their blobs at their next draw. Sweeps at
/// most once a second whoever calls (the pipelines' own sweeper thread, a
/// 1 Hz memory tick), a load and a clock read otherwise; never from a draw
/// thread. How many were let go.
pub(crate) fn sweep_cold_now() -> usize {
    make::sweep_cold()
}
pub use make::with_render_phase_preloads;

#[test]
fn only_a_working_render_phase_barrier_allows_input_during_startup() {
    assert!(gate_menu_input(true, false));
    assert!(!gate_menu_input(true, true));
    for installed in [false, true] {
        assert!(!gate_menu_input(false, installed));
    }
}

/// Holds the calling title thread until every queued pipeline is made
/// (`make::wait_until_all_made`).
pub fn wait_until_all_made() {
    make::wait_until_all_made();
}

/// How many of `max` threads compiling host pipelines may compile at once
/// with the available commit and physical memory (`make::effective_compile_slots`):
/// for an offline warm of the cache, by the same line a run's bulk
/// compile is throttled at.
pub fn compile_slots(max: usize) -> usize {
    compile_budget(max).0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryLimit {
    Commit,
    Ram,
}

impl MemoryLimit {
    fn tighter((commit, ram): (u64, u64)) -> Self {
        if commit < ram { Self::Commit } else { Self::Ram }
    }
}

/// Report the constraint from the same Windows sample used for admission.
pub fn compile_budget(max: usize) -> (usize, Option<MemoryLimit>) {
    budget_for(max, make::avail_memory_headroom())
}

fn budget_for(max: usize, sample: Option<(u64, u64)>) -> (usize, Option<MemoryLimit>) {
    let slots = make::effective_compile_slots(max, sample.map(|(c, p)| c.min(p)));
    (slots, sample.filter(|_| slots < max).map(MemoryLimit::tighter))
}

#[test]
fn offline_limit_only_reports_reduced_parallelism() {
    let low = Some((1917 << 20, 6527 << 20));
    assert_eq!(budget_for(8, low), (2, Some(MemoryLimit::Commit)));
    assert_eq!(budget_for(8, Some((8192 << 20, 800 << 20))), (1, Some(MemoryLimit::Ram)));
    assert_eq!(budget_for(2, low), (2, None));
    assert_eq!(budget_for(8, None), (8, None));
}

/// Graphics shader hashes worth a host pipeline check in balanced offline
/// preparation. No history is normal on the first run. Shader translation
/// and the actual in-game pipeline cache are independent of this hint.
pub fn drawn_shaders_to_prepare() -> std::collections::HashSet<String> {
    let drawn = created::drawn();
    if drawn.is_empty() {
        return Default::default();
    }
    // Hardware driver blobs cannot cover WARP validation. Retain the
    // draw list without probing a hardware adapter for a manifest.
    let hardware = !crate::shader_cache::offline_warp();
    if hardware {
        manifest::load();
    }
    // Take the union of shaders from *uncovered* draws. A shared shader is
    // still useful if even one of its previously used pipelines is missing.
    let mut needed = std::collections::HashSet::new();
    for item in created::list() {
        let key = item.key();
        if !drawn.contains(&key) {
            continue;
        }
        if hardware && manifest::mode() == manifest::Mode::On
            && let Some(name) = manifest::expected(&key)
            && blobs::valid_payload(&name)
        {
            continue;
        }
        needed.extend(item.shaders.into_iter().map(|(_, hash)| hash));
    }
    needed
}

pub(crate) use make::set_glass_safe_device;

/// Whether to omit the glass prepass for this program hash (16 hex digits)
/// under the same AMD driver policy used during live pipeline creation.
pub fn left_out_on_amd(hash: &str) -> bool {
    make::left_out_on_amd(hash)
}

/// Shader translation and pipeline creation can share a deferred list
/// worker's stack (#481). Reserve 8 MiB by default, or 64 MiB on Wine
/// for vkd3d's DXIL-to-SPIR-V compiler (PR #204). An explicit zero in
/// LARP_WORKER_STACK_MB leaves the stack size to Rust.
pub fn worker_builder() -> std::thread::Builder {
    let builder = std::thread::Builder::new();
    let mb = worker_stack_mb(crate::host::on_wine(), std::env::var("LARP_WORKER_STACK_MB").ok().as_deref());
    if mb == 0 { builder } else { builder.stack_size(mb << 20) }
}

fn worker_stack_mb(wine: bool, asked: Option<&str>) -> usize {
    asked.and_then(|s| s.trim().parse().ok()).unwrap_or(if wine { 64 } else { 8 }).min(1024)
}

#[test]
fn worker_stack_defaults_for_native_and_wine() {
    for asked in [None, Some(""), Some("invalid"), Some("-1")] {
        assert_eq!(worker_stack_mb(false, asked), 8);
        assert_eq!(worker_stack_mb(true, asked), 64);
    }
}

#[test]
fn worker_stack_override_preserves_zero_and_caps_large_requests() {
    for wine in [false, true] {
        assert_eq!(worker_stack_mb(wine, Some("0")), 0);
        assert_eq!(worker_stack_mb(wine, Some("1")), 1);
        assert_eq!(worker_stack_mb(wine, Some(" 32 ")), 32);
        assert_eq!(worker_stack_mb(wine, Some("4096")), 1024);
    }
}

/// Before the host device is made (`blobs::prepare_host`).
pub(crate) fn prepare_host() {
    blobs::prepare_host();
}

/// At the end of a run: the pipelines' blobs still queued are written
/// (`blobs::end`), and the title's creations the lists on disk lack
/// (`created::save`).
pub fn save_pipeline_cache() {
    blobs::end();
    blobs::save_created();
}

/// The diagnostics report's line of the pipeline blobs (`blobs::report`).
#[cfg(feature = "diagnostics")]
pub(crate) fn blobs_report() {
    blobs::report();
}

/// Pixel programs translated (or taken from the cache) whose killed lanes go on with their
/// quad, and their kills (`larp_shader::emit::live_quad_kills`).
#[cfg(feature = "diagnostics")]
static LIVE_QUADS: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// Compute programs translated (or taken from the cache), not replaced, whose console waves run
/// as two host waves that meet around their LDS accesses, with their meetings made and left out
/// (`larp_shader::emit::HostShader::lds_meetings`).
#[cfg(feature = "diagnostics")]
static LDS_MEETINGS: [std::sync::atomic::AtomicU64; 3] = [const { std::sync::atomic::AtomicU64::new(0) }; 3];

/// The diagnostics report's line of [`LDS_MEETINGS`].
#[cfg(feature = "diagnostics")]
pub(crate) fn lds_meetings_report() {
    use std::sync::atomic::Ordering::Relaxed;
    tracing::debug!(
        "compute programs whose console waves are two host waves meeting around their LDS accesses: {} \
         translated since the start, {} meetings made in them and {} left out where no LDS write lies since \
         they met (each named in a line \"console waves in two host waves\")",
        LDS_MEETINGS[0].load(Relaxed),
        LDS_MEETINGS[1].load(Relaxed),
        LDS_MEETINGS[2].load(Relaxed)
    );
}

/// Programs translated (or taken from the cache) that read other lanes as the console's lanes, and
/// those instructions, by kind (`larp_shader::emit::lane_reads`): pixel reads within a quad,
/// compute samples with implicit derivatives, `ds_bpermute_b32` in a compute wave of 64.
#[cfg(feature = "diagnostics")]
static LANE_READS: [std::sync::atomic::AtomicU64; 6] = [const { std::sync::atomic::AtomicU64::new(0) }; 6];

/// The diagnostics report's line of [`LANE_READS`].
#[cfg(feature = "diagnostics")]
pub(crate) fn lane_reads_report() {
    use std::sync::atomic::Ordering::Relaxed;
    let n = |k: usize| LANE_READS[k].load(Relaxed);
    tracing::debug!(
        "cross-lane reads as the console's, translated since the start: pixel programs reading within their \
         quads through quad operations (helper lanes included) {} ({} reads); compute programs sampling by \
         gradients from their quads {} ({} samples); compute programs permuting within each half of a wave of \
         64 {} ({} permutes)",
        n(0),
        n(1),
        n(2),
        n(3),
        n(4),
        n(5)
    );
}

/// The diagnostics report's line of [`LIVE_QUADS`].
#[cfg(feature = "diagnostics")]
pub(crate) fn live_quads_report() {
    use std::sync::atomic::Ordering::Relaxed;
    tracing::debug!(
        "pixel programs whose killed lanes go on with their quad (structure::live_quad_sources): {} \
         translated since the start, {} kills in them (each named in a line \"killed lanes go on \
         with their quad\")",
        LIVE_QUADS[0].load(Relaxed),
        LIVE_QUADS[1].load(Relaxed)
    );
}
#[cfg(test)]
mod shed_tests {
    use super::*;
    // Each fixture changes the same process-wide retained blob and byte counts.
    // Keep the store/shed/cleanup sequences from overlapping the counter assertions.
    static DXIL_FIXTURES: Mutex<()> = Mutex::new(());

    // Ported from DarlingLucia 03ad2d8 (LARP_SHED_DXIL).
    fn host_shader(dxil: Vec<u8>) -> larp_shader::emit::HostShader {
        larp_shader::emit::HostShader {
            stage: larp_shader::HwStage::Ps,
            dxil,
            user_data: Vec::new(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: Vec::new(),
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0; 2],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
            promoted_cbvs: Vec::new(),
            promoted_srvs: Vec::new(),
            promoted_table_srvs: Vec::new(),
            promoted_bundle: 0,
            promoted_samplers: Vec::new(),
            promoted_table_uavs: Vec::new(),
            raw_uav_shift_base: 0,
            packed_shifts: false,
        }
    }
    fn translated(dxil: Vec<u8>, replaced: bool) -> Translated {
        let mut t = Translated { host: host_shader(dxil), used: Vec::new(), stores: false, stores_by_address: false, stores_images: false, threads: None, replaced, dxil: Mutex::new(None), plan: OnceLock::new() };
        t.store_dxil();
        t
    }
    pub(super) fn shader(stage: &'static str, container: &[u8], normal: Option<Translated>, quad: Option<Translated>) -> Shader {
        let translated = OnceLock::new();
        let _ = translated.set(normal.map(Arc::new));
        let quad_lock = OnceLock::new();
        let _ = quad_lock.set(quad.map(Arc::new));
        Shader { stage, hash: "0123456789abcdef".to_owned(), cull: false, followed: OnceLock::new(), container: container.to_vec(), builder_spilled: OnceLock::new(), translated, compile_started: Default::default(), unreplaced: OnceLock::new(), quad: quad_lock, unpromoted: OnceLock::new(), quad_unpromoted: OnceLock::new(), rr_raw: OnceLock::new() }
    }
    fn rebalance(t: &Translated) {
        if let Some(bytes) = t.dxil.lock().unwrap().take() {
            KEPT[2].fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
            KEPT[3].fetch_sub(bytes.len() as u64, std::sync::atomic::Ordering::Relaxed);
        }
    }
    #[test]
    fn stage_handles_share_the_selected_translation_across_dxil_shedding() {
        let _fixture = DXIL_FIXTURES.lock().unwrap_or_else(|e| e.into_inner());
        let s = shader("pixel", b"stage", Some(translated(vec![1], false)), Some(translated(vec![2], false)));
        let base = s.translated_shared().unwrap().clone();
        let quad = s.quad_translated_shared().unwrap().clone();
        let plan = host::StagePlan::new(quad.clone());
        assert!(!Arc::ptr_eq(&base, &quad));
        assert!(plan.tables.is_empty());
        assert!(std::ptr::eq(&*quad, s.quad_translated().unwrap()));
        assert_eq!(s.shed_dxil_if_safe_with(true, true, &|_, _| Some(vec![2])), Some(1));
        assert!(quad.dxil.lock().unwrap().is_none());
        assert_eq!(base.dxil.lock().unwrap().as_deref(), Some(&[1][..]));
        rebalance(&base);
    }

    #[test]
    fn shed_dxil_flag_parser_defaults_on_and_accepts_off_values() {
        assert!(shed_dxil_enabled_from(None));
        assert!(shed_dxil_enabled_from(Some("1")));
        assert!(shed_dxil_enabled_from(Some("true")));
        assert!(!shed_dxil_enabled_from(Some("0")));
        assert!(!shed_dxil_enabled_from(Some("off")));
        assert!(!shed_dxil_enabled_from(Some(" FALSE ")));
    }
    #[test]
    fn store_dxil_moves_host_dxil_into_sheddable_slot() {
        let _fixture = DXIL_FIXTURES.lock().unwrap_or_else(|e| e.into_inner());
        let mut t = Translated { host: host_shader(vec![1, 2, 3, 4]), used: Vec::new(), stores: false, stores_by_address: false, stores_images: false, threads: None, replaced: false, dxil: Mutex::new(None), plan: OnceLock::new() };
        let before = kept();
        t.store_dxil();
        assert!(t.host.dxil.is_empty());
        assert_eq!(t.dxil.lock().unwrap().as_deref(), Some(&[1u8, 2, 3, 4][..]));
        let after = kept();
        assert!(after[2] > before[2]);
        assert!(after[3] >= before[3] + 4);
        rebalance(&t);
    }
    #[test]
    fn shed_and_reload_round_trip_normal_and_quad_masked() {
        let _fixture = DXIL_FIXTURES.lock().unwrap_or_else(|e| e.into_inner());
        let s = shader("pixel", b"fake-container-normal", Some(translated(vec![1, 2, 3, 4], false)), None);
        let reload = |_: &[u8], quad: bool| {
            assert!(!quad);
            Some(Arc::from(&[1u8, 2, 3, 4][..]))
        };
        let probe = |_: &[u8], quad: bool| {
            assert!(!quad);
            Some(vec![1, 2, 3, 4])
        };
        assert_eq!(s.shed_dxil_if_safe_with(false, true, &probe), Some(4));
        assert_eq!(s.container, b"fake-container-normal".to_vec(), "container must never be shed");
        assert!(s.translated().unwrap().dxil.lock().unwrap().is_none());
        assert_eq!(s.dxil_bytes_with(false, false, &reload).as_deref(), Some(&[1u8, 2, 3, 4][..]));
        assert!(s.translated().unwrap().dxil.lock().unwrap().is_none(), "reload must not re-pin");
        let q = shader("pixel", b"fake-container-quad", None, Some(translated(vec![5, 6, 7], false)));
        let reload_q = |_: &[u8], quad: bool| {
            assert!(quad);
            Some(Arc::from(&[5u8, 6, 7][..]))
        };
        let probe_q = |_: &[u8], quad: bool| {
            assert!(quad);
            Some(vec![5, 6, 7])
        };
        assert_eq!(q.shed_dxil_if_safe_with(true, true, &probe_q), Some(3));
        assert_eq!(q.container, b"fake-container-quad".to_vec(), "container must never be shed");
        assert_eq!(q.dxil_bytes_with(true, false, &reload_q).as_deref(), Some(&[5u8, 6, 7][..]));
        assert!(q.quad_translated().unwrap().dxil.lock().unwrap().is_none(), "reload must not re-pin");
    }
    #[test]
    fn shed_dxil_opt_out_replaced_and_unpersisted_are_not_shed() {
        let _fixture = DXIL_FIXTURES.lock().unwrap_or_else(|e| e.into_inner());
        let probe = |_: &[u8], _: bool| Some(vec![1u8, 2]);
        let s = shader("pixel", b"fake-container-optout", Some(translated(vec![1, 2], false)), None);
        assert_eq!(s.shed_dxil_if_safe_with(false, false, &probe), None);
        assert!(s.translated().unwrap().dxil.lock().unwrap().is_some());
        rebalance(s.translated().unwrap());
        let r = shader("pixel", b"fake-container-replaced", Some(translated(vec![1, 2], true)), None);
        assert_eq!(r.shed_dxil_if_safe_with(false, true, &probe), None);
        assert!(r.translated().unwrap().dxil.lock().unwrap().is_some());
        rebalance(r.translated().unwrap());
        let u = shader("pixel", b"fake-container-unpersisted", Some(translated(vec![9, 9], false)), None);
        assert_eq!(u.shed_dxil_if_safe_with(false, true, &probe), None);
        assert!(u.translated().unwrap().dxil.lock().unwrap().is_some());
        rebalance(u.translated().unwrap());
    }

    #[test]
    fn missing_disk_entries_keep_normal_quad_and_unreplaced_dxil() {
        let _fixture = DXIL_FIXTURES.lock().unwrap_or_else(|e| e.into_inner());
        let s = shader(
            "pixel",
            b"missing",
            Some(translated(vec![1], false)),
            Some(translated(vec![2], false)),
        );
        let missing = |_: &[u8], _: bool| None;
        let unexpected = |_: &[u8], _: bool| -> Option<Arc<[u8]>> {
            panic!("resident bytes should avoid gameplay reload")
        };
        for (quad, expected) in [(false, 1u8), (true, 2)] {
            assert_eq!(s.shed_dxil_if_safe_with(quad, true, &missing), None);
            assert_eq!(s.dxil_bytes_with(quad, false, &unexpected).unwrap().as_ref(), &[expected]);
        }
        rebalance(s.translated().unwrap());
        rebalance(s.quad_translated().unwrap());

        let r = shader("pixel", b"fallback", Some(translated(vec![3], true)), None);
        assert!(r.unreplaced.set(Some(Arc::new(translated(vec![4], false)))).is_ok());
        assert_eq!(r.shed_unreplaced_if_safe_with(true, &missing), None);
        assert_eq!(r.dxil_bytes_with(false, true, &unexpected).unwrap().as_ref(), &[4]);
        let persisted = |container: &[u8], quad: bool| {
            assert_eq!(container, b"fallback");
            assert!(!quad);
            Some(vec![4])
        };
        assert_eq!(r.shed_unreplaced_if_safe_with(true, &persisted), Some(1));
        rebalance(r.translated().unwrap());
    }

    #[test]
    fn unpromoted_dxil_is_shed_and_reloaded_from_its_own_cache_entry() {
        let _fixture = DXIL_FIXTURES.lock().unwrap_or_else(|e| e.into_inner());
        let s = shader("pixel", b"lean-container", None, None);
        assert!(s.unpromoted.set(Some(Arc::new(translated(vec![7, 7, 7], false)))).is_ok());
        assert!(s.quad_unpromoted.set(Some(Arc::new(translated(vec![8, 8], false)))).is_ok());
        // A stale or missing unpromoted entry keeps the held bytes.
        let stale = |_: &[u8], _: bool| Some(vec![0u8]);
        assert_eq!(s.shed_unpromoted_if_safe_with(false, true, &stale), None);
        assert_eq!(s.shed_unpromoted_if_safe_with(false, false, &|_, _| Some(vec![7, 7, 7])), None, "LARP_SHED_DXIL=0");
        let unexpected = |_: &[u8], _: bool, _: bool| -> Option<Arc<[u8]>> { panic!("held bytes need no reload") };
        assert_eq!(s.unpromoted_dxil_bytes_with(false, &unexpected).as_deref(), Some(&[7u8, 7, 7][..]));
        // The persisted entry matches: shed, and reloaded from the unpromoted entry only.
        let persisted = |c: &[u8], quad: bool| {
            assert_eq!(c, b"lean-container");
            Some(if quad { vec![8, 8] } else { vec![7, 7, 7] })
        };
        assert_eq!(s.shed_unpromoted_if_safe_with(false, true, &persisted), Some(3));
        assert_eq!(s.shed_unpromoted_if_safe_with(true, true, &persisted), Some(2));
        assert_eq!(s.shed_unpromoted_if_safe_with(true, true, &persisted), None, "already shed");
        let reload = |c: &[u8], quad: bool, unpromoted: bool| -> Option<Arc<[u8]>> {
            assert_eq!(c, b"lean-container");
            assert!(unpromoted, "a lean pipeline must reload the unpromoted variant");
            Some(Arc::from(if quad { &[8u8, 8][..] } else { &[7u8, 7, 7][..] }))
        };
        assert_eq!(s.unpromoted_dxil_bytes_with(false, &reload).as_deref(), Some(&[7u8, 7, 7][..]));
        assert_eq!(s.unpromoted_dxil_bytes_with(true, &reload).as_deref(), Some(&[8u8, 8][..]));
        assert!(s.unpromoted.get().unwrap().as_ref().unwrap().dxil.lock().unwrap().is_none(), "reload must not re-pin");
        assert!(s.quad_unpromoted.get().unwrap().as_ref().unwrap().dxil.lock().unwrap().is_none(), "reload must not re-pin");
    }

    #[test]
    fn unpromoted_translations_live_with_their_shader_not_a_leaked_table() {
        let _fixture = DXIL_FIXTURES.lock().unwrap_or_else(|e| e.into_inner());
        // Two shaders with the same short hash and stage keep distinct translations.
        let a = shader("pixel", b"lean-a", None, None);
        let b = shader("pixel", b"lean-b", None, None);
        assert!(a.unpromoted.set(Some(Arc::new(translated(vec![1], false)))).is_ok());
        assert!(b.unpromoted.set(Some(Arc::new(translated(vec![2], false)))).is_ok());
        assert_eq!(a.unpromoted_translated(false).unwrap().dxil.lock().unwrap().as_deref(), Some(&[1u8][..]));
        assert_eq!(b.unpromoted_translated(false).unwrap().dxil.lock().unwrap().as_deref(), Some(&[2u8][..]));
        rebalance(a.unpromoted_translated(false).unwrap());
        rebalance(b.unpromoted_translated(false).unwrap());
        // Dropping the shader drops its translations: nothing outlives it.
        let weak = {
            let s = Arc::new(shader("pixel", b"lean-c", None, None));
            assert!(s.unpromoted.set(Some(Arc::new(translated(vec![3], false)))).is_ok());
            rebalance(s.unpromoted_translated(false).unwrap());
            Arc::downgrade(&s)
        };
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn periodic_shed_is_due_after_128_translations_or_30_seconds() {
        assert!(!periodic_shed_due(0, Duration::from_secs(3600)), "nothing held: nothing to shed");
        assert!(!periodic_shed_due(1, Duration::from_secs(29)));
        assert!(!periodic_shed_due(PERIODIC_SHED_TRANSLATIONS - 1, Duration::ZERO));
        assert!(periodic_shed_due(PERIODIC_SHED_TRANSLATIONS, Duration::ZERO));
        assert!(periodic_shed_due(1, PERIODIC_SHED_INTERVAL));
        assert!(periodic_shed_due(5, Duration::from_secs(120)));
    }

    #[test]
    fn periodic_shed_waits_for_bulk_builds_and_honours_the_opt_out() {
        assert!(periodic_shed_allowed(true, false), "steady gameplay sheds");
        assert!(!periodic_shed_allowed(true, true), "startup and render phases shed at their end");
        assert!(!periodic_shed_allowed(false, false), "LARP_SHED_DXIL=0");
        assert!(!periodic_shed_allowed(false, true));
    }

    #[test]
    fn storing_dxil_counts_toward_the_next_periodic_shed() {
        let _fixture = DXIL_FIXTURES.lock().unwrap_or_else(|e| e.into_inner());
        let before = HELD_SINCE_SHED.load(Ordering::Relaxed);
        let t = translated(vec![1, 2], false);
        assert!(HELD_SINCE_SHED.load(Ordering::Relaxed) > before);
        rebalance(&t);
    }
}


#[cfg(test)]
mod bind_tests {
    use super::*;

    #[test]
    fn skipped_pipeline_matches_any_stage_but_never_the_culling_chain() {
        use super::shed_tests::shader;
        let mut pixel = shader("pixel", &[], None, None);
        pixel.hash = "fedcba9876543210".to_owned();
        let hashes = vec![pixel.hash.clone()];
        let mut stages = [Arc::new(shader("vertex", &[], None, None)), Arc::new(pixel)];
        assert_eq!(skipped_by(&stages, &[]), None);
        assert_eq!(skipped_by(&stages[..1], &hashes), None);
        assert_eq!(skipped_by(&stages, &hashes), Some(hashes[0].as_str()));
        Arc::get_mut(&mut stages[0]).unwrap().cull = true;
        assert_eq!(skipped_by(&stages, &hashes), None);
    }

    #[test]
    fn null_pipeline_bind_and_draw_queries_are_inert() {
        let this = std::ptr::null();
        bound(this);
        assert!(!is_builder(this));
        assert!(!is_skipped(this));
        assert!(host_pipeline(this).is_none());
        assert!(quad_pipeline(this).is_none());
    }
}

#[cfg(test)]
mod quad_prewarm_tests {
    use super::{QuadPrewarm, parse_quad_prewarm};

    #[test]
    fn quad_prewarm_defaults_to_masked_and_honours_explicit_overrides() {
        // Tequila default: masked, so the first in-world fade finds its
        // variant queued ahead instead of compiling it on the spot.
        assert_eq!(parse_quad_prewarm(None), QuadPrewarm::Masked);
        assert_eq!(parse_quad_prewarm(Some("")), QuadPrewarm::Masked);
        assert_eq!(parse_quad_prewarm(Some("bogus")), QuadPrewarm::Masked);
        assert_eq!(parse_quad_prewarm(Some("1")), QuadPrewarm::Masked);
        assert_eq!(parse_quad_prewarm(Some(" Masked ")), QuadPrewarm::Masked);
        // Kill switch: explicit off words restore VODKA's opt-in behaviour.
        for off in ["0", " 0 ", "off", "OFF", "false", "no", "none"] {
            assert_eq!(parse_quad_prewarm(Some(off)), QuadPrewarm::Off, "{off:?}");
        }
        assert_eq!(parse_quad_prewarm(Some("mesh")), QuadPrewarm::Mesh);
        assert_eq!(parse_quad_prewarm(Some("all")), QuadPrewarm::Mesh);
    }
}

#[cfg(test)]
mod unbounded_cbv_tests {
    use super::*;

    fn promoted(constant_reads: Vec<(u8, u32, u32, u32)>) -> larp_shader::emit::HostShader {
        larp_shader::emit::HostShader {
            stage: larp_shader::HwStage::Ps,
            dxil: Vec::new(),
            user_data: Vec::new(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: vec![128, 129],
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0; 2],
            constant_reads,
            slot_views: Vec::new(),
            // Entries 0 and 2 of the table in root parameter 1: dwords 0 and 16.
            promoted_cbvs: vec![(128, 1, 0), (129, 1, 2)],
            promoted_srvs: Vec::new(),
            promoted_table_srvs: Vec::new(),
            promoted_bundle: 0,
            promoted_samplers: Vec::new(),
            promoted_table_uavs: Vec::new(),
            raw_uav_shift_base: 0,
            packed_shifts: false,
        }
    }

    /// A promoted root CBV read at a computed offset (a material's constant
    /// array indexed per layer) reads past the host's copy of the view with
    /// nothing to stop it: the program runs unpromoted, unless the check is off.
    #[test]
    fn a_root_cbv_read_at_a_computed_offset_runs_unpromoted() {
        let computed = promoted(vec![(1, 0, 64, 0), (1, 16, 32, 3)]);
        assert!(unbounded_cbv(true, "pixel", "0123456789abcdef", "translation", &computed));
        assert!(!unbounded_cbv(false, "pixel", "0123456789abcdef", "translation", &computed));
        // Past the 64 KiB a CBV spans, at a fixed offset.
        let far = promoted(vec![(1, 0, 0x1_0010, 0)]);
        assert!(unbounded_cbv(true, "pixel", "0123456789abcdef", "translation", &far));
    }

    /// Fixed offsets inside the root view, and computed reads of views left in
    /// their table, keep the promotion (and its constant-cache fast path).
    #[test]
    fn fixed_reads_keep_their_root_cbvs() {
        let fixed = promoted(vec![(1, 0, 256, 0), (1, 16, 0x1_0000, 0), (1, 8, 16, 4), (2, 16, 16, 4)]);
        assert!(!unbounded_cbv(true, "pixel", "0123456789abcdef", "translation", &fixed));
        assert!(!unbounded_cbv(true, "pixel", "0123456789abcdef", "translation", &promoted(Vec::new())));
    }

    #[test]
    fn the_bounds_switch_is_on_by_default() {
        for on in [None, Some("1"), Some("on"), Some("")] {
            assert!(crate::perf_flags::flag_on_default_on(on), "{on:?}");
        }
        for off in ["0", "off", "FALSE", "no"] {
            assert!(!crate::perf_flags::flag_on_default_on(Some(off)), "{off}");
        }
    }
}

#[cfg(test)]
mod rr_raw_gate_tests {
    use super::*;

    fn named(hash: &str) -> Shader {
        Shader {
            stage: "compute",
            hash: hash.to_owned(),
            cull: false,
            followed: OnceLock::new(),
            container: Vec::new(),
            builder_spilled: OnceLock::new(),
            compile_started: Default::default(),
            translated: OnceLock::new(),
            unreplaced: OnceLock::new(),
            quad: OnceLock::new(),
            unpromoted: OnceLock::new(),
            quad_unpromoted: OnceLock::new(),
            rr_raw: OnceLock::new(),
        }
    }

    #[test]
    fn rr_raw_unset_flag_prepares_no_sibling_for_the_five_programs() {
        assert!(!crate::rrraw::state::preparing(), "the test process runs with LARP_RR_RAW_TITLE unset");
        for program in crate::rrraw::state::PROGRAMS {
            let shader = named(&format!("{program:016x}"));
            assert_eq!(shader.rr_raw_program(), Some(program), "the flag would change this program");
            assert_eq!(shader.rr_raw_wanted(), None, "{program:016x}");
            assert!(shader.rr_raw.get().is_none(), "{program:016x}: nothing is translated for it");
        }
        assert_eq!(named("4031c6c05fa7ec48").rr_raw_program(), None, "the plain resolve has no raw program");
        assert_eq!(crate::rrraw::frame_token(), crate::rrraw::state::Token::STOCK);
    }

    #[test]
    fn rr_raw_unset_flag_is_read_before_any_stage_hash_is_parsed() {
        assert_eq!(raw_program_when(false, || panic!("a boot that prepares nothing parses no stage hash")), None);
        let parsed = std::cell::Cell::new(0);
        let program = || {
            parsed.set(parsed.get() + 1);
            Some(crate::rrraw::state::OPAQUE)
        };
        assert_eq!(raw_program_when(true, program), Some(crate::rrraw::state::OPAQUE), "the control: a preparing boot parses it");
        assert_eq!(parsed.get(), 1);
    }

    #[test]
    fn rr_raw_sibling_of_an_empty_container_is_never_made() {
        let shader = named(&format!("{:016x}", crate::rrraw::state::OPAQUE));
        assert!(shader.rr_raw_translated_for(0x444).is_none());
    }
}
