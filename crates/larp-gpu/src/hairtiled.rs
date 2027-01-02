//! Lossless D3D12 tiled demand-commit for the title's Strand Hair buffer (`hair90`, `0x147c177f0`).
//!
//! In the retail 1.0.2.1 title image, the CPU partitions `hair90` (90 MiB on default tier) into
//! 7 `(offset, len)` regions at `title_base + 0x7c17800..+0x7c17838` every frame:
//! - Lower half (`[0, total / 2)`): active strand payload (median ~2.4 MiB, peak ~32 MiB).
//! - Upper half (`[total / 2, total)`): secondary scratch and previous-frame history tail.
//!
//! Instead of committing all 90 MiB eagerly, `LARP_HAIR_TILED=1` (opt-in, default off) creates a
//! `CreateReservedResource2` buffer and backs only active 2 MiB (`32 x 64 KiB` tile) chunks with
//! `DEFAULT` `ALLOW_ONLY_BUFFERS` `ID3D12Heap`s accounted under `Pool::Copies`, expanding on demand
//! ahead of `ExecuteCommandLists` and unmapping idle chunks to `NULL` after a grace period.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_FEATURE_D3D12_OPTIONS, D3D12_FEATURE_DATA_D3D12_OPTIONS, D3D12_HEAP_DESC,
    D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT,
    D3D12_TILE_MAPPING_FLAG_NONE, D3D12_TILE_RANGE_FLAG_NONE, D3D12_TILE_RANGE_FLAG_NULL,
    D3D12_TILE_RANGE_FLAGS, D3D12_TILE_REGION_SIZE, D3D12_TILED_RESOURCE_COORDINATE,
    D3D12_TILED_RESOURCES_TIER_2, ID3D12Device, ID3D12Heap, ID3D12Resource,
};
use windows::core::Interface;

/// 2 MiB chunk size = 32 standard 64 KiB D3D12 tiles.
const CHUNK_TILES: u32 = 32;
const CHUNK_BYTES: u64 = (CHUNK_TILES as u64) << 16;
/// Supports buffers up to 128 MiB (covers all engine tiers: 45/60/90/120 MiB).
const MAX_CHUNKS: usize = 64;
/// Minimum plausible `hair90` buffer size (smallest tier is 45 MiB).
const MIN_HAIR_BYTES: u64 = 16 << 20;

/// Verified title RVAs for the retail 1.0.2.1 title image (checked in `apps/larp/src/pieces.rs`).
const HAIR_BUF_PTR_RVA: usize = 0x7c1_77f0;
const HAIR_RANGES_RVA: usize = 0x7c1_7800;

/// Grace periods before unmapping idle non-pinned chunks.
const IDLE_TRIM_FRAMES_NORMAL: u64 = 300;
const IDLE_TRIM_FRAMES_PRESSURE: u64 = 90;
const TRIM_CHECK_INTERVAL_FRAMES: u64 = 30;
/// Backoff after a failed chunk heap creation to avoid per-submit OOM churn and log spam.
const OOM_BACKOFF_FRAMES: u64 = 30;

static TITLE_BASE: AtomicUsize = AtomicUsize::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static LAST_OOM_WARN_FRAME: AtomicU64 = AtomicU64::new(0);

static MAPPED_BYTES: AtomicU64 = AtomicU64::new(0);
static RESERVED_BYTES: AtomicU64 = AtomicU64::new(0);
static MAPPED_CHUNKS: AtomicU64 = AtomicU64::new(0);
static TOTAL_CHUNKS: AtomicU64 = AtomicU64::new(0);
static MAPS: AtomicU64 = AtomicU64::new(0);
static UNMAPS: AtomicU64 = AtomicU64::new(0);

fn parse_enabled(value: Option<&str>) -> bool {
    matches!(
        value.map(str::trim),
        Some(v) if v == "1"
            || v.eq_ignore_ascii_case("on")
            || v.eq_ignore_ascii_case("true")
            || v.eq_ignore_ascii_case("yes")
    )
}

/// `LARP_HAIR_TILED` runtime toggle (opt-in, default off).
pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| parse_enabled(std::env::var("LARP_HAIR_TILED").ok().as_deref()))
}

/// Registers the verified mapped title base (called from `apps/larp/src/pieces.rs` only after
/// verifying the exact `hair90` pointer store and range zeroing instruction bytes).
pub fn set_title_base(base: usize) {
    TITLE_BASE.store(base, Ordering::Release);
}

/// Returns the 3 pinned baseline chunks: chunk `0`, the chunk containing `total_bytes / 2`,
/// and the final chunk `(total_bytes - 1) / CHUNK_BYTES`.
fn baseline_mask(total_bytes: u64) -> u64 {
    if total_bytes == 0 {
        return 0;
    }
    let chunk_count = (total_bytes.div_ceil(CHUNK_BYTES) as usize).min(MAX_CHUNKS);
    if chunk_count == 0 {
        return 0;
    }
    let mid = ((total_bytes / 2) / CHUNK_BYTES) as usize;
    let last = chunk_count - 1;
    let mut mask = 1u64;
    if mid < chunk_count {
        mask |= 1u64 << mid;
    }
    mask |= 1u64 << last;
    mask
}

/// Computes the bitmask of 2 MiB chunks required for the current 7 `(offset, len)` regions,
/// always including `baseline_mask(total_bytes)` and adding one headroom chunk above the
/// highest active lower-half chunk (below `half_chunk`) and one above the highest active
/// upper-half chunk (clamped to `chunk_count - 1`).
fn needed_chunk_mask(pairs: &[(u32, u32); 7], total_bytes: u64) -> u64 {
    if total_bytes == 0 {
        return 0;
    }
    let chunk_count = (total_bytes.div_ceil(CHUNK_BYTES) as usize).min(MAX_CHUNKS);
    let half_chunk = (((total_bytes / 2) / CHUNK_BYTES) as usize).min(chunk_count);
    let mut mask = baseline_mask(total_bytes);
    let mut max_low_chunk: Option<usize> = None;
    let mut max_upper_chunk: Option<usize> = None;

    for &(off, len) in pairs {
        let s = u64::from(off);
        let l = u64::from(len);
        if l == 0 || s >= total_bytes {
            continue;
        }
        let end = s.saturating_add(l).min(total_bytes);
        if end <= s {
            continue;
        }
        let first = (s / CHUNK_BYTES) as usize;
        let last = (((end - 1) / CHUNK_BYTES) as usize).min(chunk_count - 1);
        for c in first..=last {
            mask |= 1u64 << c;
            if c < half_chunk {
                max_low_chunk = Some(max_low_chunk.map_or(c, |cur| cur.max(c)));
            } else if c + 1 < chunk_count {
                max_upper_chunk = Some(max_upper_chunk.map_or(c, |cur| cur.max(c)));
            }
        }
    }

    if let Some(hi_low) = max_low_chunk {
        let headroom = hi_low + 1;
        if headroom < half_chunk {
            mask |= 1u64 << headroom;
        }
    }
    if let Some(hi_upper) = max_upper_chunk {
        let headroom = hi_upper + 1;
        if headroom < chunk_count {
            mask |= 1u64 << headroom;
        }
    }
    mask
}

/// Returns `(tile_start, tile_count)` for `chunk` inside a reserved buffer of `total_tiles` tiles.
fn chunk_tile_range(chunk: usize, total_tiles: u32) -> (u32, u32) {
    let tile_start = (chunk as u32).saturating_mul(CHUNK_TILES);
    let tile_count = total_tiles.saturating_sub(tile_start).min(CHUNK_TILES);
    (tile_start, tile_count)
}

/// Returns bitmask of mapped non-pinned chunks idle for at least `idle_frames`.
fn pick_idle_chunks(
    mapped_mask: u64,
    pinned_mask: u64,
    last_used: &[u64; MAX_CHUNKS],
    frame: u64,
    idle_frames: u64,
) -> u64 {
    let mut candidates = mapped_mask & !pinned_mask;
    let mut evict = 0u64;
    while candidates != 0 {
        let c = candidates.trailing_zeros() as usize;
        candidates &= candidates - 1;
        if c < MAX_CHUNKS && frame.saturating_sub(last_used[c]) >= idle_frames {
            evict |= 1u64 << c;
        }
    }
    evict
}

/// Coalesces adjacent `(tile_start, tile_count)` runs, skipping zero-count entries.
fn coalesce_tile_runs(runs: &[(u32, u32)]) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::with_capacity(runs.len());
    for &(start, count) in runs {
        if count == 0 {
            continue;
        }
        if let Some(last) = out.last_mut()
            && start == last.0.saturating_add(last.1)
        {
            last.1 = last.1.saturating_add(count);
        } else {
            out.push((start, count));
        }
    }
    out
}

fn oom_backoff_until(frame: u64) -> u64 {
    frame.saturating_add(OOM_BACKOFF_FRAMES)
}

#[allow(clippy::too_many_arguments)]
fn plan_entry_step(
    frame: u64,
    needed_sample: Option<u64>,
    pinned_mask: u64,
    mapped_mask: u64,
    last_used: &[u64; MAX_CHUNKS],
    oom_until_frame: u64,
    next_trim_check: &mut u64,
    allow_unmaps: bool,
    idle_frames: impl FnOnce() -> u64,
) -> (u64, u64) {
    let needed = needed_sample.unwrap_or(pinned_mask);
    let missing = if frame >= oom_until_frame {
        needed & !mapped_mask
    } else {
        0
    };
    let evict = if allow_unmaps && needed_sample.is_some() && frame >= *next_trim_check {
        *next_trim_check = frame.saturating_add(TRIM_CHECK_INTERVAL_FRAMES);
        pick_idle_chunks(mapped_mask, pinned_mask | needed, last_used, frame, idle_frames())
    } else {
        0
    };
    (missing, evict)
}

fn trim_idle_frames() -> u64 {
    if crate::cardmem::pressure_level() >= 1 {
        IDLE_TRIM_FRAMES_PRESSURE
    } else {
        IDLE_TRIM_FRAMES_NORMAL
    }
}

struct Entry {
    resource: ID3D12Resource,
    total_bytes: u64,
    total_tiles: u32,
    chunk_count: usize,
    pinned_mask: u64,
    mapped_mask: u64,
    pending_map_mask: u64,
    chunks: [Option<ID3D12Heap>; MAX_CHUNKS],
    last_used: [u64; MAX_CHUNKS],
    next_trim_check: u64,
    oom_until_frame: u64,
    dead: bool,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Entry {}

struct State {
    next_id: u64,
    entries: BTreeMap<u64, Entry>,
}

static STATE: Mutex<State> = Mutex::new(State { next_id: 1, entries: BTreeMap::new() });

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Lifetime handle held by `Shadow`; dropping marks the reserved buffer dead so the next
/// `send(host)` unmaps its tiles to `NULL` before retiring the backing heaps and resource.
pub(crate) struct HairTiledHandle {
    id: u64,
}

impl Drop for HairTiledHandle {
    fn drop(&mut self) {
        let mut s = state();
        if let Some(entry) = s.entries.get_mut(&self.id) {
            entry.dead = true;
            ACTIVE.store(true, Ordering::Release);
        }
    }
}

fn tiled_tier_ok(device: &ID3D12Device) -> bool {
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| {
        let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
        // SAFETY: plain feature query into a stack struct of its own size.
        let asked = unsafe {
            device.CheckFeatureSupport(
                D3D12_FEATURE_D3D12_OPTIONS,
                (&raw mut options).cast(),
                size_of_val(&options) as u32,
            )
        };
        let ok = asked.is_ok() && options.TiledResourcesTier.0 >= D3D12_TILED_RESOURCES_TIER_2.0;
        if !ok {
            tracing::warn!(
                tier = options.TiledResourcesTier.0,
                "LARP_HAIR_TILED: tiled resources tier 2+ unavailable, keeping committed hair buffer"
            );
        }
        ok
    })
}

fn create_chunk_heap(device: &ID3D12Device, chunk: usize, tile_count: u32, frame: u64) -> Option<ID3D12Heap> {
    let bytes = u64::from(tile_count) << 16;
    if bytes == 0 {
        return None;
    }
    let desc = D3D12_HEAP_DESC {
        SizeInBytes: bytes,
        Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
        Alignment: 0,
        Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
    };
    let mut heap: Option<ID3D12Heap> = None;
    // SAFETY: plain heap creation with valid descriptor.
    let made = unsafe { device.CreateHeap(&desc, &mut heap) };
    let Some(heap) = made.as_ref().ok().and(heap) else {
        let last = LAST_OOM_WARN_FRAME.load(Ordering::Relaxed);
        if (last == 0 || frame.saturating_sub(last) >= OOM_BACKOFF_FRAMES)
            && LAST_OOM_WARN_FRAME
                .compare_exchange(last, frame.max(1), Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
        {
            tracing::warn!(error = ?made.err(), chunk, bytes, "LARP_HAIR_TILED: failed to create chunk heap");
        }
        return None;
    };
    crate::hostmem::heap(crate::hostmem::Pool::Copies, &heap);
    crate::host::name(&heap, || format!("hair90 tiled chunk #{chunk} ({} KiB)", bytes >> 10));
    Some(heap)
}

fn read_u64_title(addr: usize) -> Option<u64> {
    let mut buf = [0u8; 8];
    crate::host::read_title(addr as *const u8, &mut buf).then(|| u64::from_le_bytes(buf))
}

fn read_hair_ranges(base: usize) -> Option<[(u32, u32); 7]> {
    let mut raw = [0u8; 56];
    if !crate::host::read_title((base + HAIR_RANGES_RVA) as *const u8, &mut raw) {
        return None;
    }
    let mut pairs = [(0u32, 0u32); 7];
    for (i, slot) in pairs.iter_mut().enumerate() {
        let o = i * 8;
        let off = u32::from_le_bytes([raw[o], raw[o + 1], raw[o + 2], raw[o + 3]]);
        let len = u32::from_le_bytes([raw[o + 4], raw[o + 5], raw[o + 6], raw[o + 7]]);
        *slot = (off, len);
    }
    Some(pairs)
}

fn update_live_counters(s: &State) {
    let mut mapped_bytes = 0u64;
    let mut reserved_bytes = 0u64;
    let mut mapped_chunks = 0u64;
    let mut total_chunks = 0u64;
    for e in s.entries.values().filter(|e| !e.dead) {
        reserved_bytes += e.total_bytes;
        total_chunks += e.chunk_count as u64;
        let mut live = e.mapped_mask | e.pending_map_mask;
        while live != 0 {
            let c = live.trailing_zeros() as usize;
            live &= live - 1;
            let (_, tc) = chunk_tile_range(c, e.total_tiles);
            mapped_bytes += u64::from(tc) << 16;
            mapped_chunks += 1;
        }
    }
    MAPPED_BYTES.store(mapped_bytes, Ordering::Relaxed);
    RESERVED_BYTES.store(reserved_bytes, Ordering::Relaxed);
    MAPPED_CHUNKS.store(mapped_chunks, Ordering::Relaxed);
    TOTAL_CHUNKS.store(total_chunks, Ordering::Relaxed);
}

/// Attempts to create a reserved tiled buffer for `hair90` if `[start, start + len)` matches
/// the verified `0x147c177f0` buffer object. Returns `None` on mismatch, disabled flag,
/// missing tier 2 support, or baseline heap OOM so `Shadow::owned_copy` falls back cleanly.
pub(crate) fn try_alloc(start: u64, len: u64) -> Option<(ID3D12Resource, HairTiledHandle)> {
    if !enabled() {
        return None;
    }
    let base = TITLE_BASE.load(Ordering::Acquire);
    if base == 0 || len < MIN_HAIR_BYTES || len > (MAX_CHUNKS as u64) * CHUNK_BYTES {
        return None;
    }
    let buf90_ptr = read_u64_title(base + HAIR_BUF_PTR_RVA)?;
    if buf90_ptr == 0 {
        return None;
    }
    let mem = read_u64_title((buf90_ptr as usize).wrapping_add(0x18))?;
    if mem != start {
        return None;
    }
    let host = crate::host::host()?;
    if !tiled_tier_ok(&host.device) {
        return None;
    }
    let size = len.next_multiple_of(1 << 16);
    if size > (MAX_CHUNKS as u64) * CHUNK_BYTES {
        return None;
    }
    let resource = host.owned_title_buffer_reserved(size)?;
    let mut total_tiles = 0u32;
    // SAFETY: plain tiling query on a live reserved buffer.
    unsafe {
        host.device.GetResourceTiling(
            &resource,
            Some(&mut total_tiles),
            None,
            None,
            None,
            0,
            std::ptr::null_mut(),
        );
    }
    if total_tiles == 0 || total_tiles > (MAX_CHUNKS as u32) * CHUNK_TILES {
        return None;
    }
    let chunk_count = (total_tiles.div_ceil(CHUNK_TILES) as usize).min(MAX_CHUNKS);
    let pinned_mask = baseline_mask(u64::from(total_tiles) << 16);
    let mut chunks: [Option<ID3D12Heap>; MAX_CHUNKS] = [const { None }; MAX_CHUNKS];
    let mut last_used = [0u64; MAX_CHUNKS];
    let frame = crate::frame::current();
    let mut baseline_bytes = 0u64;
    let mut mask = pinned_mask;
    while mask != 0 {
        let c = mask.trailing_zeros() as usize;
        mask &= mask - 1;
        let (_, tc) = chunk_tile_range(c, total_tiles);
        let Some(heap) = create_chunk_heap(&host.device, c, tc, frame) else {
            return None;
        };
        chunks[c] = Some(heap);
        last_used[c] = frame;
        baseline_bytes += u64::from(tc) << 16;
    }

    let id = {
        let mut s = state();
        let id = s.next_id;
        s.next_id += 1;
        s.entries.insert(
            id,
            Entry {
                resource: resource.clone(),
                total_bytes: u64::from(total_tiles) << 16,
                total_tiles,
                chunk_count,
                pinned_mask,
                mapped_mask: 0,
                pending_map_mask: pinned_mask,
                chunks,
                last_used,
                next_trim_check: frame.saturating_add(TRIM_CHECK_INTERVAL_FRAMES),
                oom_until_frame: 0,
                dead: false,
            },
        );
        update_live_counters(&s);
        id
    };
    ACTIVE.store(true, Ordering::Release);
    tracing::info!(
        start = format_args!("{start:#x}"),
        reserved_mb = (u64::from(total_tiles) << 16) >> 20,
        baseline_mb = baseline_bytes >> 20,
        baseline_chunks = pinned_mask.count_ones(),
        total_chunks = chunk_count,
        "hair tiled buffer enabled (LARP_HAIR_TILED)"
    );
    Some((resource, HairTiledHandle { id }))
}

struct MapOp {
    resource: ID3D12Resource,
    tile_start: u32,
    tile_count: u32,
    heap: ID3D12Heap,
}

struct UnmapOp {
    resource: ID3D12Resource,
    tile_start: u32,
    tile_count: u32,
}

/// Applies pending and on-demand chunk mappings ONLY (no `NULL` unmaps and no
/// dead-entry teardown). Safe to call ahead of `copy_batch.flush()` so newly
/// mapped chunks exist before uploads run without unmapping chunks still
/// targeted by queued copies.
pub(crate) fn send_maps(host: &crate::host::Host) {
    send_inner(host, false);
}

/// Applies pending/on-demand chunk mappings and idle/dead `NULL` unmaps ahead
/// of `ExecuteCommandLists`. Call strictly after `copy_batch.flush()` +
/// `signal_copies()` (matching `sparse::send`).
pub(crate) fn send(host: &crate::host::Host) {
    send_inner(host, true);
}

fn send_inner(host: &crate::host::Host, allow_unmaps: bool) {
    if !ACTIVE.load(Ordering::Acquire) {
        return;
    }
    let base = TITLE_BASE.load(Ordering::Acquire);
    let pairs = if base != 0 { read_hair_ranges(base) } else { None };
    let frame = crate::frame::current();

    let mut to_map: Vec<MapOp> = Vec::new();
    let mut to_unmap: Vec<UnmapOp> = Vec::new();
    let mut retire_heaps: Vec<ID3D12Heap> = Vec::new();
    let mut retire_resources: Vec<ID3D12Resource> = Vec::new();
    let mut to_alloc: Vec<(u64, usize, u32)> = Vec::new();
    let mut cached_idle_frames: Option<u64> = None;

    {
        let mut s = state();
        let mut dead_ids = Vec::new();
        for (&id, entry) in &mut s.entries {
            if entry.dead {
                if !allow_unmaps {
                    continue;
                }
                dead_ids.push(id);
                let mut m = entry.mapped_mask;
                while m != 0 {
                    let c = m.trailing_zeros() as usize;
                    m &= m - 1;
                    let (ts, tc) = chunk_tile_range(c, entry.total_tiles);
                    to_unmap.push(UnmapOp { resource: entry.resource.clone(), tile_start: ts, tile_count: tc });
                    if let Some(h) = entry.chunks[c].take() {
                        retire_heaps.push(h);
                    }
                }
                entry.mapped_mask = 0;
                entry.pending_map_mask = 0;
                for slot in &mut entry.chunks {
                    if let Some(h) = slot.take() {
                        retire_heaps.push(h);
                    }
                }
                retire_resources.push(entry.resource.clone());
                continue;
            }

            let needed_sample = pairs.as_ref().map(|p| needed_chunk_mask(p, entry.total_bytes));
            let needed = needed_sample.unwrap_or(entry.pinned_mask);
            let mut nm = needed;
            while nm != 0 {
                let c = nm.trailing_zeros() as usize;
                nm &= nm - 1;
                if c < MAX_CHUNKS {
                    entry.last_used[c] = frame;
                }
            }

            // Drain any pre-allocated pending maps (e.g. baseline chunks from `try_alloc`).
            let mut pm = entry.pending_map_mask;
            while pm != 0 {
                let c = pm.trailing_zeros() as usize;
                pm &= pm - 1;
                if let Some(heap) = &entry.chunks[c] {
                    let (ts, tc) = chunk_tile_range(c, entry.total_tiles);
                    to_map.push(MapOp {
                        resource: entry.resource.clone(),
                        tile_start: ts,
                        tile_count: tc,
                        heap: heap.clone(),
                    });
                    entry.mapped_mask |= 1u64 << c;
                }
            }
            entry.pending_map_mask = 0;

            let (mut missing, mut evict) = plan_entry_step(
                frame,
                needed_sample,
                entry.pinned_mask,
                entry.mapped_mask,
                &entry.last_used,
                entry.oom_until_frame,
                &mut entry.next_trim_check,
                allow_unmaps,
                || *cached_idle_frames.get_or_insert_with(trim_idle_frames),
            );
            while missing != 0 {
                let c = missing.trailing_zeros() as usize;
                missing &= missing - 1;
                let (_, tc) = chunk_tile_range(c, entry.total_tiles);
                to_alloc.push((id, c, tc));
            }
            while evict != 0 {
                let c = evict.trailing_zeros() as usize;
                evict &= evict - 1;
                entry.mapped_mask &= !(1u64 << c);
                let (ts, tc) = chunk_tile_range(c, entry.total_tiles);
                to_unmap.push(UnmapOp { resource: entry.resource.clone(), tile_start: ts, tile_count: tc });
                if let Some(h) = entry.chunks[c].take() {
                    retire_heaps.push(h);
                }
            }
        }
        for id in dead_ids {
            s.entries.remove(&id);
        }
        if s.entries.is_empty() {
            ACTIVE.store(false, Ordering::Release);
        }
        update_live_counters(&s);
    }

    // Create missing chunk heaps off-lock, applying OOM backoff per entry on failure.
    if !to_alloc.is_empty() {
        let mut created: Vec<(u64, usize, u32, ID3D12Heap)> = Vec::with_capacity(to_alloc.len());
        let mut failed_ids: Vec<u64> = Vec::new();
        for (id, c, tc) in to_alloc {
            if let Some(heap) = create_chunk_heap(&host.device, c, tc, frame) {
                created.push((id, c, tc, heap));
            } else if !failed_ids.contains(&id) {
                failed_ids.push(id);
            }
        }
        if !created.is_empty() || !failed_ids.is_empty() {
            let mut s = state();
            for id in failed_ids {
                if let Some(entry) = s.entries.get_mut(&id) {
                    entry.oom_until_frame = oom_backoff_until(frame);
                }
            }
            for (id, c, tc, heap) in created {
                if let Some(entry) = s.entries.get_mut(&id)
                    && !entry.dead
                    && entry.chunks[c].is_none()
                {
                    let (ts, _) = chunk_tile_range(c, entry.total_tiles);
                    to_map.push(MapOp {
                        resource: entry.resource.clone(),
                        tile_start: ts,
                        tile_count: tc,
                        heap: heap.clone(),
                    });
                    entry.chunks[c] = Some(heap);
                    entry.mapped_mask |= 1u64 << c;
                    entry.last_used[c] = frame;
                }
            }
            update_live_counters(&s);
        }
    }

    if !to_unmap.is_empty() || !to_map.is_empty() {
        let has_unmaps = !to_unmap.is_empty();
        if has_unmaps {
            to_unmap.sort_by_key(|u| (u.resource.as_raw() as usize, u.tile_start));
        }
        let unmap_count = to_unmap.len() as u64;
        let map_count = to_map.len() as u64;
        host.tiles_send(has_unmaps, |queue| {
            // Issue coalesced NULL unmaps first, then new heap mappings in one barrier batch.
            if has_unmaps {
                for group in to_unmap.chunk_by(|a, b| a.resource.as_raw() == b.resource.as_raw()) {
                    let raw_runs: Vec<(u32, u32)> =
                        group.iter().map(|u| (u.tile_start, u.tile_count)).collect();
                    let runs = coalesce_tile_runs(&raw_runs);
                    let n = runs.len();
                    let coords: Vec<D3D12_TILED_RESOURCE_COORDINATE> = runs
                        .iter()
                        .map(|&(start, _)| D3D12_TILED_RESOURCE_COORDINATE {
                            X: start,
                            Y: 0,
                            Z: 0,
                            Subresource: 0,
                        })
                        .collect();
                    let sizes: Vec<D3D12_TILE_REGION_SIZE> = runs
                        .iter()
                        .map(|&(_, count)| D3D12_TILE_REGION_SIZE {
                            NumTiles: count,
                            UseBox: false.into(),
                            ..Default::default()
                        })
                        .collect();
                    let counts: Vec<u32> = runs.iter().map(|&(_, count)| count).collect();
                    let flags: Vec<D3D12_TILE_RANGE_FLAGS> = vec![D3D12_TILE_RANGE_FLAG_NULL; n];
                    let offsets: Vec<u32> = vec![0u32; n];
                    // SAFETY: NULL unmap on our graphics queue after waiting on earlier GPU flights.
                    unsafe {
                        queue.UpdateTileMappings(
                            &group[0].resource,
                            n as u32,
                            Some(coords.as_ptr()),
                            Some(sizes.as_ptr()),
                            None::<&ID3D12Heap>,
                            n as u32,
                            Some(flags.as_ptr()),
                            Some(offsets.as_ptr()),
                            Some(counts.as_ptr()),
                            D3D12_TILE_MAPPING_FLAG_NONE,
                        );
                    }
                }
            }
            for m in &to_map {
                let coord = [D3D12_TILED_RESOURCE_COORDINATE {
                    X: m.tile_start,
                    Y: 0,
                    Z: 0,
                    Subresource: 0,
                }];
                let size = [D3D12_TILE_REGION_SIZE {
                    NumTiles: m.tile_count,
                    UseBox: false.into(),
                    ..Default::default()
                }];
                let flags = [D3D12_TILE_RANGE_FLAG_NONE];
                let offsets = [0u32];
                let counts = [m.tile_count];
                // SAFETY: live reserved resource and backing chunk heap on our graphics queue.
                unsafe {
                    queue.UpdateTileMappings(
                        &m.resource,
                        1,
                        Some(coord.as_ptr()),
                        Some(size.as_ptr()),
                        &m.heap,
                        1,
                        Some(flags.as_ptr()),
                        Some(offsets.as_ptr()),
                        Some(counts.as_ptr()),
                        D3D12_TILE_MAPPING_FLAG_NONE,
                    );
                }
            }
        });
        // Signal `tiles_fence` on the graphics queue after all hair tile
        // mappings/unmaps so the copy queue (`Host::copies_behind_tiles`)
        // waits before uploading or zero-filling into newly mapped tiles.
        host.geometry_tiles_sent();
        if unmap_count > 0 {
            UNMAPS.fetch_add(unmap_count, Ordering::Relaxed);
        }
        if map_count > 0 {
            MAPS.fetch_add(map_count, Ordering::Relaxed);
        }
    }

    // Retire resources before backing heaps (matching `sparse.rs`).
    for r in retire_resources {
        crate::host::retire(r);
    }
    for h in retire_heaps {
        crate::host::retire(h);
    }
}

/// `(mapped_bytes, reserved_bytes, mapped_chunks, total_chunks, total_maps, total_unmaps)`.
pub(crate) fn stats() -> (u64, u64, u32, u32, u64, u64) {
    (
        MAPPED_BYTES.load(Ordering::Relaxed),
        RESERVED_BYTES.load(Ordering::Relaxed),
        MAPPED_CHUNKS.load(Ordering::Relaxed) as u32,
        TOTAL_CHUNKS.load(Ordering::Relaxed) as u32,
        MAPS.load(Ordering::Relaxed),
        UNMAPS.load(Ordering::Relaxed),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enabled_switch_defaults_off_and_honors_opt_in_values() {
        assert!(!parse_enabled(None));
        assert!(!parse_enabled(Some("")));
        assert!(!parse_enabled(Some("0")));
        assert!(!parse_enabled(Some("off")));
        assert!(!parse_enabled(Some("false")));
        assert!(parse_enabled(Some("1")));
        assert!(parse_enabled(Some(" 1 ")));
        assert!(parse_enabled(Some("on")));
        assert!(parse_enabled(Some("TRUE")));
        assert!(parse_enabled(Some("yes")));
    }

    #[test]
    fn baseline_pins_low_mid_and_top_chunks() {
        let total = 90u64 << 20; // 45 chunks: 0..=44, mid = 22 (44 MiB), last = 44 (88 MiB)
        let mask = baseline_mask(total);
        assert_eq!(mask, (1u64 << 0) | (1u64 << 22) | (1u64 << 44));
        assert_eq!(mask.count_ones(), 3);
    }

    #[test]
    fn needed_mask_adds_active_ranges_and_low_headroom() {
        let total = 90u64 << 20;
        let half = (total / 2) as u32;
        let mib = 1u32 << 20;
        let pairs = [
            (0, 3 * mib),              // chunks 0, 1 -> low headroom chunk 2
            (half, 3 * mib),           // 45..48 MiB -> chunks 22, 23 -> upper headroom chunk 24
            (total as u32 - mib, mib), // chunk 44
            (0, 0),
            (0, 0),
            (0, 0),
            (0, 0),
        ];
        let mask = needed_chunk_mask(&pairs, total);
        let expected = (1u64 << 0)
            | (1u64 << 1)
            | (1u64 << 2)
            | (1u64 << 22)
            | (1u64 << 23)
            | (1u64 << 24)
            | (1u64 << 44);
        assert_eq!(mask, expected);
    }

    #[test]
    fn needed_mask_adds_upper_headroom_and_clamps_at_last_chunk() {
        let total = 90u64 << 20; // chunks 0..=44
        let pairs = [
            (84u32 << 20, 4096), // chunk 42 -> upper headroom chunk 43
            (0, 0),
            (0, 0),
            (0, 0),
            (0, 0),
            (0, 0),
            (0, 0),
        ];
        let mask = needed_chunk_mask(&pairs, total);
        assert_eq!(mask, (1u64 << 0) | (1u64 << 22) | (1u64 << 42) | (1u64 << 43) | (1u64 << 44));

        // Upper range already on the last chunk must not overflow chunk_count.
        let at_end = [
            (88u32 << 20, 1u32 << 20), // chunk 44 (last)
            (0, 0),
            (0, 0),
            (0, 0),
            (0, 0),
            (0, 0),
            (0, 0),
        ];
        assert_eq!(needed_chunk_mask(&at_end, total), baseline_mask(total));
    }

    #[test]
    fn needed_mask_clamps_headroom_below_half_and_handles_oob() {
        let total = 90u64 << 20;
        let low_end = 44u32 << 20; // end of chunk 21 (42..44 MiB); chunk 22 is mid (44..46 MiB)
        let pairs = [
            (low_end - 4096, 4096),      // chunk 21 -> headroom would be 22 (already half_chunk)
            (total as u32 + 4096, 8192), // out of bounds -> ignored
            (0, 0),
            (0, 0),
            (0, 0),
            (0, 0),
            (0, 0),
        ];
        let mask = needed_chunk_mask(&pairs, total);
        let expected = (1u64 << 0) | (1u64 << 21) | (1u64 << 22) | (1u64 << 44);
        assert_eq!(mask, expected);
    }

    #[test]
    fn chunk_tile_range_handles_full_and_partial_last_chunk() {
        let total_tiles = 45 * 32 - 12;
        assert_eq!(chunk_tile_range(0, total_tiles), (0, 32));
        assert_eq!(chunk_tile_range(44, total_tiles), (44 * 32, 20));
        assert_eq!(chunk_tile_range(45, total_tiles), (45 * 32, 0));
    }

    #[test]
    fn pick_idle_chunks_respects_pin_and_grace_period() {
        let pinned = (1u64 << 0) | (1u64 << 22) | (1u64 << 44);
        let mapped = pinned | (1u64 << 1) | (1u64 << 2) | (1u64 << 5);
        let mut last_used = [0u64; MAX_CHUNKS];
        last_used[0] = 0;   // pinned, never evicted
        last_used[1] = 100; // idle 299 < 300 -> keep
        last_used[2] = 99;  // idle 300 >= 300 -> evict
        last_used[5] = 0;   // idle 399 >= 300 -> evict
        assert_eq!(pick_idle_chunks(mapped, pinned, &last_used, 399, 300), (1u64 << 2) | (1u64 << 5));
        assert_eq!(
            pick_idle_chunks(mapped, pinned, &last_used, 399, 90),
            (1u64 << 1) | (1u64 << 2) | (1u64 << 5)
        );
    }

    #[test]
    fn coalesce_tile_runs_merges_adjacent_and_skips_empty() {
        assert_eq!(coalesce_tile_runs(&[]), Vec::<(u32, u32)>::new());
        assert_eq!(coalesce_tile_runs(&[(0, 0), (32, 0)]), Vec::<(u32, u32)>::new());
        assert_eq!(coalesce_tile_runs(&[(64, 32)]), vec![(64, 32)]);
        assert_eq!(
            coalesce_tile_runs(&[(0, 32), (32, 32), (64, 0), (64, 32), (160, 32), (224, 16)]),
            vec![(0, 96), (160, 32), (224, 16)]
        );
    }

    #[test]
    fn baseline_and_needed_handle_zero_and_45mb_tier() {
        assert_eq!(baseline_mask(0), 0);
        assert_eq!(needed_chunk_mask(&[(0, 4096); 7], 0), 0);

        let total = 45u64 << 20; // tier 0: 23 chunks (0..=22), mid = 11 (22..24 MiB), last = 22 (44..45 MiB)
        assert_eq!(baseline_mask(total), (1u64 << 0) | (1u64 << 11) | (1u64 << 22));
        let total_tiles = (total >> 16) as u32; // 720 tiles; chunk 22 holds 16 tiles (1 MiB)
        assert_eq!(chunk_tile_range(22, total_tiles), (22 * 32, 16));
    }

    #[test]
    fn plan_entry_step_respects_oom_backoff_and_resumes_after_window() {
        let pinned = (1u64 << 0) | (1u64 << 22) | (1u64 << 44);
        let needed = pinned | (1u64 << 3) | (1u64 << 4);
        let last_used = [0u64; MAX_CHUNKS];
        let until = oom_backoff_until(100);
        assert_eq!(until, 100 + OOM_BACKOFF_FRAMES);

        let mut next_trim = u64::MAX;
        assert_eq!(
            plan_entry_step(100, Some(needed), pinned, pinned, &last_used, until, &mut next_trim, true, || 300),
            (0, 0)
        );
        assert_eq!(
            plan_entry_step(until - 1, Some(needed), pinned, pinned, &last_used, until, &mut next_trim, true, || 300),
            (0, 0)
        );
        assert_eq!(
            plan_entry_step(until, Some(needed), pinned, pinned, &last_used, until, &mut next_trim, true, || 300),
            ((1u64 << 3) | (1u64 << 4), 0)
        );
    }

    #[test]
    fn plan_entry_step_throttles_trim_and_evicts_only_idle_unpinned_chunks() {
        let pinned = (1u64 << 0) | (1u64 << 22) | (1u64 << 44);
        let needed = pinned | (1u64 << 1);
        let mapped = needed | (1u64 << 2) | (1u64 << 5);
        let mut last_used = [0u64; MAX_CHUNKS];
        last_used[1] = 0;   // currently needed -> keep
        last_used[2] = 100; // idle 299 at frame 399 -> keep
        last_used[5] = 99;  // idle 300 at frame 399 -> evict

        let mut next_trim = 400;
        let mut called = false;
        assert_eq!(
            plan_entry_step(399, Some(needed), pinned, mapped, &last_used, 0, &mut next_trim, true, || {
                called = true;
                300
            }),
            (0, 0)
        );
        assert!(!called);
        assert_eq!(next_trim, 400);

        // With `allow_unmaps = false` (maps-only before copy_batch.flush), even a
        // due trim produces zero evictions and leaves `next_trim` untouched.
        assert_eq!(
            plan_entry_step(400, Some(needed | (1u64 << 6)), pinned, mapped, &last_used, 0, &mut next_trim, false, || {
                called = true;
                300
            }),
            (1u64 << 6, 0)
        );
        assert!(!called);
        assert_eq!(next_trim, 400);

        assert_eq!(
            plan_entry_step(400, Some(needed), pinned, mapped, &last_used, 0, &mut next_trim, true, || 300),
            (0, (1u64 << 2) | (1u64 << 5))
        );
        assert_eq!(next_trim, 400 + TRIM_CHECK_INTERVAL_FRAMES);

        // Next frame before `next_trim` must not evict again.
        assert_eq!(
            plan_entry_step(401, Some(needed), pinned, mapped, &last_used, 0, &mut next_trim, true, || 1),
            (0, 0)
        );
    }

    #[test]
    fn plan_entry_step_suppresses_eviction_on_failed_read_until_valid_sample() {
        let pinned = (1u64 << 0) | (1u64 << 22) | (1u64 << 44);
        let mapped = pinned | (1u64 << 2) | (1u64 << 5);
        let last_used = [0u64; MAX_CHUNKS];
        let mut next_trim = 400;
        let mut called = false;

        // Failed `read_hair_ranges` (`None`) at trim deadline suppresses live-entry
        // eviction, leaves `next_trim` at the deadline, and does not query idle threshold.
        assert_eq!(
            plan_entry_step(400, None, pinned, mapped, &last_used, 0, &mut next_trim, true, || {
                called = true;
                300
            }),
            (0, 0)
        );
        assert!(!called);
        assert_eq!(next_trim, 400);

        // Even on a failed read, an unmapped pinned chunk is still requested while
        // eviction remains suppressed and `next_trim` is unchanged.
        assert_eq!(
            plan_entry_step(
                400,
                None,
                pinned,
                mapped & !(1u64 << 44),
                &last_used,
                0,
                &mut next_trim,
                true,
                || {
                    called = true;
                    300
                },
            ),
            (1u64 << 44, 0)
        );
        assert!(!called);
        assert_eq!(next_trim, 400);

        // Subsequent valid sample immediately runs the due trim, keeping chunk 2
        // (now reported active) and evicting only chunk 5.
        assert_eq!(
            plan_entry_step(401, Some(pinned | (1u64 << 2)), pinned, mapped, &last_used, 0, &mut next_trim, true, || 300),
            (0, 1u64 << 5)
        );
        assert_eq!(next_trim, 401 + TRIM_CHECK_INTERVAL_FRAMES);
    }
}
