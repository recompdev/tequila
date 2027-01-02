//! Host ray-tracing structures, the only ones the title's structures are made as.
//!
//! The title builds its structures through `XboxBvhBuilder.dll` ([`crate::bvh`] hooks the
//! calls). The DLL's prebuild, build, rehydrate and copy are not called: the prebuild is
//! answered with the host device's, and each other call is recorded on the host list of the
//! title's list as host D3D12 work in its place:
//!
//! - **prebuild** ([`prebuild`]): the host's sizes of the same inputs, translated as the build
//!   translates them ([`header`], [`describe`]: levels, counts, formats, flags, which buffers
//!   are present; no buffer is read, as D3D12's prebuild reads none). Every size the title has
//!   for a structure and its scratch comes from this call, so its arena, budget and caps count
//!   the host's bytes. Inputs the layer does not build by their description (procedural, a
//!   format or layout it does not take) are answered 0, the title's own word for no
//!   structure: it allocates and builds nothing for them;
//! - **build**: a bottom level from the call's geometry descriptions (vertex and index
//!   buffers from their host copies, each geometry's 3x4 transform as the title's bytes at the
//!   call ([`Job::transforms`]); the console's packed index format 53, as 16-bit indices, and
//!   its quantised vertex format 16 decoded by passes of ours first), a top level from its
//!   instance descriptions with every prebuilt bottom level's title address replaced by its
//!   host structure's (a pass of ours; an instance naming no host structure gets mask 0 and no
//!   structure, and is counted). An update needs the structure it updates; without one it is
//!   a full build, counted. Its scratch is the range of the title's scratch buffer the call
//!   names ([`title_scratch`]);
//! - **rehydrate**: a full build from the call's geometry descriptions (the build does not
//!   read the dehydrated bytes; diagnostics builds count their leaves' opaque bits), with
//!   scratch of the layer's own (the title gives a rehydrate none);
//! - **copy**: a clone of the source's host structure, or a compaction of it (below).
//!
//! **The title's structure memory is the layer's buffers.** Every block of it the title asks
//! for (`xmem_alloc_wc_256_or_break`: its arena's block, each top level's, the cube's and the
//! quad's) is a host buffer in the structures' state (reserved, below), and the title is
//! given its card address ([`block`]); the title's own allocator hands out ranges of the
//! arena's block as offsets from that address. So a structure the title allocates is named
//! by its card address: a build's or a copy's destination is used as it is, inside the block
//! it lies in, and an update is in place. A build or copy is refused, and counted, when the host's size is
//! larger than the range the title gave it (the arena's size entry for a range it handed out,
//! the block's size for a block) or when the address is in no such range ([`range_at`]). The
//! title's free (`xmem_free_bvh`, [`freed`]) of an arena range ends the layer's record of the
//! structure there and lets the arena have it back; of a block, releases the buffer once the
//! submissions in flight have run, and every record in it ends. The title's order (the fills
//! it waits before a free, its barriers) keeps a range from being written while a list that
//! reads what was there may run, as on the console.
//!
//! **Prebuilt structures** (a rehydrate's: the console builder's output inside a drawable's
//! streamed resource) are the one kind named by a title address, an address of streamed
//! memory. Each lies in a range on 256 bytes of a buffer of the layer's that several share
//! ([`Slab`], [`Lease`]); a rehydrate at a mapped address builds into the same range when it
//! is large enough, else into a new one. One ends when the streamed memory its address lies
//! in is taken back ([`released`]), as on the console, where it is bytes of that memory; its
//! range is free again once no top level built while it was alive can name it ([`Lease`]).
//! No buffer of the layer's that holds structures has a card range that meets streamed
//! memory's address range ([`structure_buffer`]), so a name is one kind or the other.
//!
//! The layer's record of a structure ([`Structure`], [`MAP`], by its name) says what it built
//! there: its level and flags (an update and a compaction need them), where the card writes
//! its compacted size, its copy of positions, and the buffer it lies in (held by the lists that
//! use it). Lifetime: a buffer is released only when the title frees it (a block) or its last
//! range goes (a slab), and no top level built from it and no list that used it (until that
//! list is reset) holds it. A top level holds the buffers its bottom levels lie in ([`Holds`]):
//! the arena's block and the slabs.
//!
//! Translated programs that query a structure view (`larp_shader::emit::sites`) are bound
//! the host top level of the view's address ([`structure`]), or an empty top level of ours
//! when none was built there.
//!
//! The title's compacted-size asks are answered from the host structure's own post-build
//! information (emitted into a layer buffer at the build, copied into the title's destination
//! on the same list, which the layer puts back into title memory after the submission), and a
//! compaction copy compacts the host structure to the size in that layer buffer. On NVIDIA
//! under Wine, updatable structures report their full size and are cloned instead. Without host
//! ray tracing ([`ready`]: no hooks, or a device below tier 1.1) the calls make nothing, the
//! prebuild is the console library's own and the title's memory functions run as they were
//! ([`crate::bvh`]).
//!
//! Each host bottom level also has a copy of its triangles' positions in one pool buffer
//! ([`Range`]), written by a pass of ours ([`TRIANGLES`]) from the inputs its build reads, and
//! each host top level an array of one dword an instance: the pool offset of the copy of the
//! bottom level the instance names, or [`NONE`]. A replacement shader that declares them
//! (`shader_replace`, `positions` in its `.views`) reads both through root UAVs
//! ([`SLOT_POOL`], [`SLOT_INSTANCES`]).
//!
//! **Memory where it is used.** The blocks of the title's structure memory and the positions'
//! pool are named by addresses that must not change, and are used in a small part of their
//! size: each is a reserved buffer whose memory is mapped chunk by chunk where it is used
//! (`crate::sparse`), made whole where that cannot be. What names bytes of one holds the span
//! of those bytes for as long as it does, so a chunk is not unmapped under it: a structure's
//! record ([`Structure`]), the top levels built over it ([`Holds`]), every list that builds into
//! it, copies from or into it, or binds a top level (the list's holds, until its reset), and a
//! view-heap slot that shows a top level ([`Shown`]); a range of the pool, which its holders
//! hold ([`Range`]). A list recorded before a fill's builds and run behind them traces
//! structures it holds no span of ([`structure`] binds the record of the build before): such a
//! list is of the frame of that fill, and the title gives a structure's memory back two fills
//! after its last request at the earliest,
//! so by then it has been submitted, and an unmapping goes behind everything
//! submitted. A chunk mapped again holds anything: every taker writes its bytes before anything
//! reads them (a build, a structure copy, the passes that write a copy of positions or an
//! instance array).

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Interface, PCSTR, s};

use crate::askwhy::{Ask, Who};
use crate::host::{HostList, host, transition};
use crate::sparse::{Class, Span, Sparse};

// The NR runtime also includes this policy module privately.
#[path = "vendor.rs"]
mod vendor;

/// The pool's size, `LARP_RT_POSITIONS_MB` (MiB, 1 to 4095: a pool offset is a dword),
/// default [`POOL_MB`]. The triangles alive are not known before a run counts them; the report
/// says the pool's most used.
fn pool_bytes() -> u64 {
    if off() {
        return 1 << 20;
    }
    let mb = std::env::var("LARP_RT_POSITIONS_MB")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&mb| (1..4096).contains(&mb))
        .unwrap_or(POOL_MB);
    mb << 20
}

/// [`pool_bytes`] by default. Not measured: the triangles alive (a copy is 36 bytes a
/// triangle). Host structures were 144.1 MB in one run and 229.4 MB in another.
const POOL_MB: u64 = 512;

/// The pool's chunk where it is a reserved buffer ([`Sparse`]): its ranges are taken first fit
/// ([`Runs`]), so what is in use lies low, and a chunk of several tiles is mapped in one go.
const POOL_CHUNK: u64 = 1 << 20;

/// A chunk of a block of the title's structure memory where it is a reserved buffer: one tile
/// (where the title's allocators put a structure in a block was not read).
const BLOCK_CHUNK: u64 = 64 << 10;

/// The root UAV `u<SLOT_POOL> space1` of a replacement that declares positions: the pool
/// ([`Range`]), read only.
pub(crate) const SLOT_POOL: u8 = 254;
/// The root UAV `u<SLOT_INSTANCES + k> space1`: the instance array of the top level bound at
/// `t<SLOT_RTAS + k>` (in the pool, read only), beside the structure view `k`.
pub(crate) const SLOT_INSTANCES: u8 = larp_shader::emit::sites::SLOT_RTAS;

/// The structure view whose instance array root UAV `slot` is.
pub(crate) fn instances_view(slot: u8) -> Option<usize> {
    let k = slot.checked_sub(SLOT_INSTANCES)?;
    (k < larp_shader::emit::sites::RTAS_VIEWS).then_some(usize::from(k))
}

/// Whether root UAV `slot` is one of the positions' ([`SLOT_POOL`], [`SLOT_INSTANCES`]).
pub(crate) fn is_positions_slot(slot: u8) -> bool {
    slot == SLOT_POOL || instances_view(slot).is_some()
}

/// An instance array's dword for an instance whose bottom level has no copy.
const NONE: u32 = u32::MAX;

/// What the host side needs, made once: the device's ray-tracing interface, our passes,
/// the empty top level and the counters' buffer.
struct Ready {
    device: ID3D12Device5,
    rt_host: RtHost,
    oversized_spare_cap: usize,
    decode: Pass,
    positions: Pass,
    /// The empty top level (built and run before anything could bind it),
    /// and its cached GPU virtual address.
    empty: ID3D12Resource,
    empty_gpu: u64,
    /// The sites' counters (`larp_shader::emit::sites::RT_COUNTS` dwords), then the
    /// instance misses: written by shaders, read here, plus its cached GPU address.
    counts: ID3D12Resource,
    counts_gpu: u64,
    counts_data: usize,
    copies: Copies,
}

/// The positions' pool and passes.
struct Copies {
    /// The pool, held for the process's life (the passes and binds use `gpu`): a reserved
    /// buffer mapped where its ranges lie ([`Range`]), or one made whole.
    _pool: ID3D12Resource,
    gpu: u64,
    /// Our pass that writes a bottom level's copy ([`TRIANGLES`]).
    triangles: Pass,
    batch_copies: bool,
    /// Our pass that copies a range of the pool to another ([`COPY`]).
    copy: Pass,
    /// [`INSTANCES`], which also writes the instance array.
    instances: Pass,
}

// SAFETY: D3D12 objects are free-threaded; `counts_data` is a persistent mapping only read.
unsafe impl Send for Ready {}
// SAFETY: as above.
unsafe impl Sync for Ready {}

static READY: OnceLock<Option<Ready>> = OnceLock::new();

/// `LARP_RT=off` keeps the DXR bindings valid with an empty TLAS.
fn off() -> bool {
    static OFF: OnceLock<bool> = OnceLock::new();
    *OFF.get_or_init(|| {
        let value = std::env::var("LARP_RT").unwrap_or_default();
        match value.trim().to_ascii_lowercase().as_str() {
            "off" => {
                tracing::info!("host ray tracing: LARP_RT=off, rays trace against an empty TLAS");
                true
            }
            "" | "hardware" => false,
            value => {
                tracing::warn!(value, "host ray tracing: invalid LARP_RT, using hardware");
                false
            }
        }
    })
}

/// Whether every ray the title traces finds nothing: its programs are made without inline ray
/// queries ([`tell_translator`]), or the structures they trace are empty.
pub(crate) fn finds_nothing() -> bool {
    larp_shader::emit::ray_query_stub() || off()
}

/// Minimum aligned size for the title's bookkeeping while BVH builds are off.
const OFF_SIZE: u64 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BYTE_ALIGNMENT as u64;

/// [`Ready`], made at the first ask (from a builder hook, the prebuild's or the structure
/// memory's detour: no lock of the layer is held there, and making it runs a list of ours);
/// `None` without the builder's hooks or below ray-tracing tier 1.1.
fn ready() -> Option<&'static Ready> {
    if !crate::bvh::hooked() {
        return None;
    }
    READY
        .get_or_init(|| {
            let r = make_ready();
            if r.is_none() {
                if larp_shader::emit::ray_query_stub() {
                    tracing::info!(
                        "host ray tracing: off, the title's build, rehydrate and copy calls make no structures; the \
                         programs that trace rays run, and every ray misses"
                    );
                } else {
                    tracing::warn!(
                        "host ray tracing: off, the title's build, rehydrate and copy calls make no structures, and the \
                         dispatches of the programs translated with host queries are dropped"
                    );
                }
            }
            r
        })
        .as_ref()
}

/// [`Ready`] if it is made, without making it.
fn made() -> Option<&'static Ready> {
    READY.get().and_then(Option::as_ref)
}

fn make_ready() -> Option<Ready> {
    let _zone = larp_tracy::zone!("ray tracing: set-up");
    let host = host()?;
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
    // SAFETY: a plain query into a struct of its size.
    let asked = unsafe {
        host.device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS5,
            (&raw mut options).cast(),
            size_of_val(&options) as u32,
        )
    };
    let tier = if asked.is_ok() { options.RaytracingTier.0 } else { 0 };
    TIER.store(tier as u64, Ordering::Relaxed);
    tracing::info!(tier = format_args!("{}.{}", tier / 10, tier % 10), "host ray tracing: the device's ray-tracing tier");
    if tier < D3D12_RAYTRACING_TIER_1_1.0 {
        tracing::warn!("host ray tracing: needs tier 1.1 (inline ray queries, the tier-1.1 vertex formats)");
        return None;
    }
    let device = host.device.cast::<ID3D12Device5>().ok()?;
    let decode = pass(&host.device, "packed indices", DECODE, &DECODE_ROOT)?;
    let positions = pass(&host.device, "quantised positions", POSITIONS, &POSITIONS_ROOT)?;
    let size = pool_bytes();
    let Some(copies) = make_copies(&host.device, size) else {
        tracing::warn!(
            mb = size >> 20,
            "host ray tracing: the positions' pool or passes could not be made (its size: LARP_RT_POSITIONS_MB)"
        );
        return None;
    };
    if !off() {
        tracing::info!(mb = size >> 20, "host ray tracing: on, the triangles' positions are copied into a pool");
    }
    let dwords = COUNTS_DWORDS;
    let (counts, data) = host.shared_buffer(crate::hostmem::Pool::RayTracing, u64::from(dwords) * 4)?;
    crate::host::name(&counts, || "host ray tracing counts".into());
    // SAFETY: the mapping of a buffer of that many bytes.
    unsafe { std::ptr::write_bytes(data, 0, dwords as usize * 4) };
    let empty = make_empty(host, &device)?;
    // SAFETY: live buffers owned by `Ready` for the process lifetime.
    let empty_gpu = unsafe { empty.GetGPUVirtualAddress() };
    let counts_gpu = unsafe { counts.GetGPUVirtualAddress() };
    Some(Ready {
        device,
        rt_host: RtHost::detect(host),
        oversized_spare_cap: oversized_spare_cap_for(host.adapter_memory()),
        decode,
        positions,
        empty,
        empty_gpu,
        counts,
        counts_gpu,
        counts_data: data as usize,
        copies,
    })
}

/// The pool (in unordered access for good: it is written on some lists and read on others,
/// on both queues, and no list knows at its recording what state another left it in; a buffer
/// is promoted to it from the common state at its first use in a list) and its passes. The
/// pool is a reserved buffer ([`Sparse`], chunks of [`POOL_CHUNK`]): a run uses what its
/// triangles need of it, and its offsets stay where they are. Where one cannot be made it is
/// made whole.
fn make_copies(device: &ID3D12Device, size: u64) -> Option<Copies> {
    let batched = crate::renderopt::enabled_by_default("LARP_RT_BATCH_COPIES")
        .then(|| pass(device, "paired triangle positions", &paired_triangles(), &TRIANGLES_ROOT))
        .flatten();
    let batch_copies = batched.is_some();
    let triangles = batched.or_else(|| pass(device, "triangle positions", TRIANGLES, &TRIANGLES_ROOT))?;
    let copy = pass(device, "copies of positions", COPY, &COPY_ROOT)?;
    let instances = pass(device, "instances with their copies", &instances_source(), &INSTANCES_ROOT)?;
    const WHAT: &str = "ray tracing positions' pool";
    let sparse = if off() {
        None
    } else {
        Sparse::new(size, POOL_CHUNK, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, Class::Positions)
    };
    let pool = match &sparse {
        Some(s) => {
            crate::host::note_buffer(WHAT, s.resource(), size);
            s.resource().clone()
        }
        None => {
            crate::sparse::whole(Class::Positions);
            buffer(size, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, WHAT)?
        }
    };
    crate::host::name(&pool, || "host ray tracing: the positions' pool".into());
    // SAFETY: a live buffer.
    let gpu = unsafe { pool.GetGPUVirtualAddress() };
    WHOLE_POSITIONS.store(if sparse.is_none() { size } else { 0 }, Ordering::Relaxed);
    *ranges() = Some(Pool::new(size, sparse));
    Some(Copies { _pool: pool, gpu, triangles, batch_copies, copy, instances })
}

/// The first dwords of the counts buffer: the sites' counters, the instance misses, then the
/// samples of the committed hits (`larp_shader::emit::sites::SAMPLES_AT`).
const COUNT_DWORDS: u32 = larp_shader::emit::sites::SAMPLES_AT + larp_shader::emit::sites::SAMPLES;

// The instance pass increments exactly one of two reserved dwords per
// non-null miss. Keep zero-mask instances distinct from potential losses.
const MISS_AT: usize = larp_shader::emit::sites::RT_COUNTS as usize;
const _: () = assert!(MISS_AT + 2 <= larp_shader::emit::sites::SAMPLES_AT as usize);

/// The counts buffer has [`POSITION_COUNTS`] dwords from here: what a
/// replacement that reads positions counts (`shaders/replace/README.md`, "Ray tracing"): per
/// block b (0 to 3) at 3b lanes at the block's position test, lanes with positions, normals of
/// length 0; at 12 lanes at the facing test, lanes passing it. The replacement writes them at
/// byte 4 x this (34000), which its sources state (`RT_COUNTS_AT`); the dwords between
/// [`COUNT_DWORDS`] and it are unused.
pub(crate) const POSITION_COUNTS_AT: u32 = 34000 / 4;
const POSITION_COUNTS: u32 = 16;
const _: () = assert!(COUNT_DWORDS <= POSITION_COUNTS_AT);

/// Diagnostics (`crate::rtmiss`): the addresses last missed, two dwords each.
const MISSED_AT: u32 = POSITION_COUNTS_AT + POSITION_COUNTS;

/// Dwords of the counts buffer.
const COUNTS_DWORDS: u32 = MISSED_AT + 2 * crate::rtmiss::RING;

// ---- the pool ----

/// A range of the pool: a bottom level's copy of its triangles' positions, or a top level's
/// instance array. Its bytes go back to the pool when the last holder lets it go: the host
/// structure it belongs to, the top levels built while it was alive, and each list that wrote
/// or bound it (until that list is reset), as for a structure's buffer. Those are every list
/// that names its bytes (a pass that writes it, a copy from or into it, a bind of the top level
/// whose array it is or whose instances' copies it holds), so the range holds the span of its
/// bytes in a reserved pool ([`Span`]): they are mapped while it lives. A pass writes a copy or
/// an array before anything reads it, so a chunk mapped anew holds nothing that is read.
///
/// A copy: dword 0 the geometries G, dwords 1 to G the first triangle of each geometry, dword
/// G + 1 the triangles; from byte 4 (G + 2) 36 bytes a triangle, its three vertices' float3 in
/// the order of its indices, after the geometry's Transform3x4 (the bottom level's space). An
/// array: one dword an instance, in the top level's instance order: the pool offset of the
/// copy of the bottom level the instance names, or [`NONE`].
pub(crate) struct Range {
    at: u64,
    len: u64,
    /// A copy's triangles; 0 for an array.
    triangles: u64,
    array: bool,
    /// Its bytes' memory in a reserved pool ([`allocate`]); `None` in a whole one.
    span: Option<Span>,
}

impl Drop for Range {
    fn drop(&mut self) {
        if let Some(p) = ranges().as_mut() {
            p.give(self);
        }
    }
}

// Adapted from larp-more-better v0.7.0, GPL-3.0-or-later (862f596).
/// Free runs of a range of bytes, taken first fit: offset to length, none touching another. The
/// positions' pool ([`Pool`]) and each buffer of the prebuilt structures ([`Slab`]) are one.
struct Runs {
    free: BTreeMap<u64, u64>,
    /// All runs strictly before `resume` are at most `prefix_max` bytes.
    resume: u64,
    prefix_max: u64,
}

impl Runs {
    /// `len` bytes, all free.
    fn new(len: u64) -> Runs {
        Runs { free: BTreeMap::from([(0, len)]), resume: 0, prefix_max: 0 }
    }

    /// The first free run of `len` bytes.
    fn take(&mut self, len: u64) -> Option<u64> {
        if self.free.len() <= 1 {
            self.resume = 0;
            self.prefix_max = 0;
            let entry = self.free.first_entry()?;
            let (&at, &free) = (entry.key(), entry.get());
            if free < len {
                return None;
            }
            if len != 0 || free == 0 {
                entry.remove();
                if free > len {
                    self.free.insert(at + len, free - len);
                }
            }
            return Some(at);
        }

        if len <= self.prefix_max {
            self.resume = 0;
            self.prefix_max = 0;
        }
        let (&at, &free) = self.free.range(self.resume..).find(|&(&at, &free)| {
            if free >= len {
                return true;
            }
            self.resume = at.saturating_add(1);
            self.prefix_max = self.prefix_max.max(free);
            false
        })?;
        self.resume = at;
        self.free.remove(&at);
        if free > len {
            self.free.insert(at + len, free - len);
        }
        Some(at)
    }

    /// `len` bytes at `at` free again, joined with the free runs beside them.
    fn give(&mut self, at: u64, len: u64) {
        let (mut from, mut n) = (at, len);
        if let Some((&before, &l)) = self.free.range(..at).next_back()
            && before + l == at
        {
            self.free.remove(&before);
            from = before;
            n += l;
        }
        if let Some(l) = self.free.remove(&(at + len)) {
            n += l;
        }
        // A coalesce can grow a skipped run from its old start, which can be
        // earlier than the returned allocation. Keep the bound on the prefix
        // that we can still skip.
        if from < self.resume && n > self.prefix_max {
            self.resume = from;
        }
        self.free.insert(from, n);
    }
}

/// The pool's ranges: free ones by offset, and what is in use (for the report).
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
struct Pool {
    size: u64,
    /// The pool's buffer where it is reserved.
    sparse: Option<Arc<Sparse>>,
    free: Runs,
    used: u64,
    most: u64,
    copies: u64,
    copy_bytes: u64,
    triangles: u64,
    arrays: u64,
    array_bytes: u64,
}

impl Pool {
    fn new(size: u64, sparse: Option<Arc<Sparse>>) -> Pool {
        Pool {
            size,
            sparse,
            free: Runs::new(size),
            used: 0,
            most: 0,
            copies: 0,
            copy_bytes: 0,
            triangles: 0,
            arrays: 0,
            array_bytes: 0,
        }
    }

    /// The first free range of `len` bytes (a multiple of 16).
    fn take(&mut self, len: u64, triangles: u64, array: bool) -> Option<Range> {
        if len > self.size - self.used {
            return None;
        }
        let at = self.free.take(len)?;
        self.used += len;
        POSITIONS_USED.store(self.used, Ordering::Relaxed);
        self.most = self.most.max(self.used);
        if array {
            self.arrays += 1;
            self.array_bytes += len;
        } else {
            self.copies += 1;
            self.copy_bytes += len;
            self.triangles += triangles;
        }
        Some(Range { at, len, triangles, array, span: None })
    }

    /// `r`'s bytes free again, joined with the free ranges beside them.
    fn give(&mut self, r: &Range) {
        self.free.give(r.at, r.len);
        self.used -= r.len;
        POSITIONS_USED.store(self.used, Ordering::Relaxed);
        if r.array {
            self.arrays -= 1;
            self.array_bytes -= r.len;
        } else {
            self.copies -= 1;
            self.copy_bytes -= r.len;
            self.triangles -= r.triangles;
        }
    }
}

static POOL: Mutex<Option<Pool>> = Mutex::new(None);

/// The pool's ranges (taken inside [`map`]'s lock where both are held, never the reverse; the
/// reserved pool's lock, `crate::sparse`, is taken after this one, never before).
fn ranges() -> std::sync::MutexGuard<'static, Option<Pool>> {
    POOL.lock().unwrap_or_else(|e| e.into_inner())
}

/// A range of `len` bytes (on 16), or `None` when the pool has no room. In a reserved pool the
/// range takes the span of its bytes now (memory for its chunks that have none): where no heap
/// memory can be had it is refused as with no room.
fn allocate(len: u64, triangles: u64, array: bool) -> Option<Arc<Range>> {
    let len = len.max(16).next_multiple_of(16);
    let (taken, sparse) = {
        let mut p = ranges();
        let p = p.as_mut()?;
        (p.take(len, triangles, array), p.sparse.clone())
    };
    // (a range refused here drops, outside the pool's lock, and gives its bytes back)
    let r = taken.and_then(|mut r| {
        if let Some(s) = &sparse {
            r.span = Some(s.span(r.at, r.len)?);
        }
        Some(Arc::new(r))
    });
    if r.is_none() {
        POS[if array { X_ARRAYS_REFUSED } else { X_REFUSED }].fetch_add(1, Ordering::Relaxed);
    }
    r
}

/// The triangles of a geometry as the host builds it (D3D12's primitive indices run below it).
fn triangles_of(d: &D3D12_RAYTRACING_GEOMETRY_DESC) -> u32 {
    // SAFETY: triangle descriptions (`geometry` makes only those).
    let t = unsafe { d.Anonymous.Triangles };
    if t.VertexCount == 0 || t.VertexBuffer.StartAddress == 0 {
        0
    } else if t.IndexFormat == DXGI_FORMAT_UNKNOWN {
        t.VertexCount / 3
    } else {
        t.IndexCount / 3
    }
}

/// The bytes of a copy of `geometries`, with their triangles.
fn copy_len(geometries: &[D3D12_RAYTRACING_GEOMETRY_DESC]) -> (u64, u64) {
    let triangles: u64 = geometries.iter().map(|g| u64::from(triangles_of(g))).sum();
    (4 * (geometries.len() as u64 + 2) + 36 * triangles, triangles)
}

/// Positions' counts ([`POS`]): copies written (and of them in their own range again), their
/// triangles, copies refused (no room), copies of a copy, instance arrays written, arrays
/// refused (no room: the top level gets no host structure), and (diagnostics builds, counted
/// on the CPU from the instance descriptions the call read) instances whose bottom level has a
/// copy and instances whose bottom level has a host structure without one.
const X_WRITTEN: usize = 0;
const X_IN_PLACE: usize = 1;
const X_TRIANGLES: usize = 2;
const X_REFUSED: usize = 3;
const X_COPIED: usize = 4;
const X_ARRAYS: usize = 5;
const X_ARRAYS_REFUSED: usize = 6;
#[cfg(feature = "diagnostics")]
const X_WITH: usize = 7;
#[cfg(feature = "diagnostics")]
const X_WITHOUT: usize = 8;
/// Instance arrays made anew at another place for a top level that had one ([`instance_array`]).
const X_ARRAYS_MOVED: usize = 9;
static POS: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];

/// The empty top level, built on a list of ours and run now.
fn make_empty(host: &'static crate::host::Host, device: &ID3D12Device5) -> Option<ID3D12Resource> {
    let inputs = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        ..Default::default()
    };
    let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
    // SAFETY: plain inputs, no descriptions.
    unsafe { device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut info) };
    let structure = buffer(
        info.ResultDataMaxSizeInBytes,
        D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE,
        "ray tracing structure",
    )?;
    let scratch =
        buffer(info.ScratchDataSizeInBytes.max(256), D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "ray tracing scratch")?;
    crate::host::name(&structure, || "host ray tracing: the empty top level".into());
    let list = host.new_list().ok()?;
    let l4 = list.list.cast::<ID3D12GraphicsCommandList4>().ok()?;
    // SAFETY: an open list of ours and live buffers.
    unsafe {
        let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
            DestAccelerationStructureData: structure.GetGPUVirtualAddress(),
            Inputs: inputs,
            SourceAccelerationStructureData: 0,
            ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress(),
        };
        l4.BuildRaytracingAccelerationStructure(&desc, None);
    }
    list.note_gpu_work();
    list.keep(&scratch);
    list.close();
    host.execute(&[&list]);
    Some(structure)
}

/// A device-local buffer that shaders may write, starting in `state`; `what` it is for, as
/// `crate::host::note_buffer` logs it. Counted as ray tracing's (`crate::hostmem`): every
/// caller is.
#[track_caller]
fn buffer(size: u64, state: D3D12_RESOURCE_STATES, what: &'static str) -> Option<ID3D12Resource> {
    buffer_in(size, state, what, crate::heaps::Kind::Card)
}

#[track_caller]
fn buffer_in(
    size: u64, state: D3D12_RESOURCE_STATES, what: &'static str, kind: crate::heaps::Kind,
) -> Option<ID3D12Resource> {
    let host = host()?;
    // A piece of a heap of ours (`crate::heaps`): a build writes its
    // structure and uses its scratch as it likes, and the decoded inputs and
    // instance arrays are written before the build reads them.
    if let Some(made) = crate::heaps::buffer(
        &host.device,
        kind,
        crate::hostmem::Pool::RayTracing,
        size.max(256).next_multiple_of(256),
        state,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    ) {
        crate::host::note_buffer(what, &made, size);
        return Some(made);
    }
    committed(size, state, what)
}

#[track_caller]
fn committed(size: u64, state: D3D12_RESOURCE_STATES, what: &'static str) -> Option<ID3D12Resource> {
    let host = host()?;
    crate::made::at(what, size);
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(256).next_multiple_of(256),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    let _driver = larp_tracy::zone!("driver: a structure's buffer made");
    // SAFETY: plain creation of a buffer.
    let r = unsafe {
        host.device
            .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made)
    };
    match r {
        Ok(()) => made.inspect(|b| {
            crate::hostmem::committed(crate::hostmem::Pool::RayTracing, &heap, b);
            crate::host::note_buffer(what, b, size);
        }),
        Err(e) => {
            C[C_NO_MEMORY].fetch_add(1, Ordering::Relaxed);
            tracing::warn!(error = %e, size, "host ray tracing: no buffer");
            None
        }
    }
}

// ---- pooled transient buffers (`LARP_RT_TRANSIENT_POOL`) ----
//
// Adapted from larp-more-better v0.6.3 (GPL-3.0-or-later): the decoded inputs,
// instance arrays and private scratch of a build call were a fresh buffer each
// call. They now come from two small bounded pools and go back to them when the
// list that used them releases its holds (after its last submission ran), so a
// steady frame makes no buffers here at all.

/// A transient UAV buffer from [`take_transient_uav`]. Held by the list that
/// writes it (`HostList::hold`); dropping it returns the buffer to its pool,
/// or releases it when the pool is full or the buffer is not poolable.
struct PooledUav {
    resource: Option<ID3D12Resource>,
    cap: u64,
    /// Inputs a build reads as shader resources (decoded inputs, instance
    /// arrays) and scratch are pooled apart. Either decays to common after
    /// every execution and is promoted again by its next use.
    srv: bool,
    poolable: bool,
}

// SAFETY: D3D12 resources are free-threaded; a buffer is only handed out
// again after the list holding it is released.
unsafe impl Send for PooledUav {}

impl PooledUav {
    #[inline]
    fn resource(&self) -> &ID3D12Resource {
        self.resource.as_ref().expect("a pooled buffer is live until dropped")
    }
}

impl std::ops::Deref for PooledUav {
    type Target = ID3D12Resource;

    fn deref(&self) -> &ID3D12Resource {
        self.resource()
    }
}

/// An idle buffer in a transient pool, with its rounded capacity and the
/// frame it went idle in ([`take_stale`]).
struct SpareUav<T> {
    resource: T,
    cap: u64,
    since: u64,
}

/// Bound on idle buffers per pool, and on their bytes.
const TRANSIENT_SPARES_MAX: usize = 32;
const TRANSIENT_SPARES_MAX_BYTES: u64 = 64 << 20;
/// Buffers over this many bytes are never pooled: a rare giant batch should
/// not pin its memory.
const TRANSIENT_POOLED_MOST: u64 = 32 << 20;
/// Idle buffers no build took again in this many frames (five seconds at 60)
/// are let go: a streaming burst's buffers do not stay pinned in ray tracing's
/// card memory through the steady frames after it, which reuse theirs every
/// frame and so never age.
const TRANSIENT_IDLE_FRAMES: u64 = 300;

/// Idle buffers and their total bytes.
type TransientSpares<T> = Mutex<(Vec<SpareUav<T>>, u64)>;
static TRANSIENT_SRV_SPARES: TransientSpares<ID3D12Resource> = Mutex::new((Vec::new(), 0));
static TRANSIENT_UAV_SPARES: TransientSpares<ID3D12Resource> = Mutex::new((Vec::new(), 0));

fn transient_spares(srv: bool) -> &'static TransientSpares<ID3D12Resource> {
    if srv { &TRANSIENT_SRV_SPARES } else { &TRANSIENT_UAV_SPARES }
}

/// The smallest idle buffer of at least `need` bytes, and not over four times
/// that (a small ask does not take a big buffer from a big one), out of `pool`.
fn take_spare<T>(pool: &TransientSpares<T>, need: u64) -> Option<SpareUav<T>> {
    let most = need.saturating_mul(4).max(256 << 10);
    let mut g = pool.lock().unwrap_or_else(|e| e.into_inner());
    let i = g
        .0
        .iter()
        .enumerate()
        .filter(|(_, s)| (need..=most).contains(&s.cap))
        .min_by_key(|(_, s)| s.cap)
        .map(|(i, _)| i)?;
    let s = g.0.swap_remove(i);
    g.1 = g.1.saturating_sub(s.cap);
    Some(s)
}

/// Puts `spare` back into `pool`, or gives it back to be released (with no
/// lock held) when the pool is at its bound: [`TRANSIENT_SPARES_MAX`] buffers
/// and `limit` bytes ([`transient_limit`]).
fn give_spare<T>(pool: &TransientSpares<T>, spare: SpareUav<T>, limit: u64) -> Option<T> {
    let mut g = pool.lock().unwrap_or_else(|e| e.into_inner());
    if g.0.len() < TRANSIENT_SPARES_MAX && spare.cap <= limit.saturating_sub(g.1) {
        g.1 += spare.cap;
        g.0.push(spare);
        None
    } else {
        Some(spare.resource)
    }
}

/// The buffers of `pool` idle for over `idle` frames at frame `now`, taken
/// out of it (to be released with no lock held).
fn take_stale<T>(pool: &TransientSpares<T>, now: u64, idle: u64) -> Vec<T> {
    let mut g = pool.lock().unwrap_or_else(|e| e.into_inner());
    let stale: Vec<SpareUav<T>> = g.0.extract_if(.., |s| now.saturating_sub(s.since) > idle).collect();
    g.1 = g.1.saturating_sub(stale.iter().map(|s| s.cap).sum());
    stale.into_iter().map(|s| s.resource).collect()
}

/// The frame the transient pools were last aged in ([`trim_transients`]).
static TRANSIENT_AGED: AtomicU64 = AtomicU64::new(0);

/// The capacity a new pooled buffer is made with for `need` bytes: a power
/// of two of at least 64 KiB, so near sizes share buffers; `None` over what
/// the pools may hold now (`limit`, [`transient_limit`]).
fn transient_cap(need: u64, limit: u64) -> Option<u64> {
    (need <= TRANSIENT_POOLED_MOST.min(limit)).then(|| need.next_power_of_two().max(64 << 10))
}

/// The idle bytes each transient pool may keep: none under streaming
/// pressure or once the card's use reaches its target less the streaming
/// reserve, a quarter of the bound on cards under 10 GiB ([`tight_vram`]),
/// else [`TRANSIENT_SPARES_MAX_BYTES`]. A zero budget gives no signal.
/// Adapted from VODKA v0.8.0, GPL-3.0-or-later.
fn transient_limit(tight: bool, pressure: u32, figures: Option<crate::cardmem::Figures>) -> u64 {
    let near_target = figures
        .filter(|f| f.budget != 0)
        .is_some_and(|f| f.used.saturating_add(f.reserve()) >= f.target());
    if pressure != 0 || near_target {
        0
    } else if tight {
        TRANSIENT_SPARES_MAX_BYTES / 4
    } else {
        TRANSIENT_SPARES_MAX_BYTES
    }
}

/// [`transient_limit`] as last sampled by [`trim_transients`]: read by a
/// returning buffer ([`PooledUav`]'s drop) with no lock taken.
static TRANSIENT_LIMIT: AtomicU64 = AtomicU64::new(TRANSIENT_SPARES_MAX_BYTES);

/// Samples [`transient_limit`] (before any pool lock is taken) and, where it
/// is zero, lets every idle transient buffer go once the GPU is past it;
/// else, once a frame, those idle over [`TRANSIENT_IDLE_FRAMES`].
fn trim_transients() -> u64 {
    let limit = transient_limit(tight_vram(), crate::cardmem::pressure_level(), crate::cardmem::figures());
    TRANSIENT_LIMIT.store(limit, Ordering::Relaxed);
    if limit == 0 {
        let (idle, _) = drain_transient_spares();
        retire_release_many(idle);
    } else {
        let now = crate::frame::current();
        if TRANSIENT_AGED.swap(now, Ordering::Relaxed) != now {
            let mut stale = take_stale(&TRANSIENT_SRV_SPARES, now, TRANSIENT_IDLE_FRAMES);
            stale.extend(take_stale(&TRANSIENT_UAV_SPARES, now, TRANSIENT_IDLE_FRAMES));
            if !stale.is_empty() {
                retire_release_many(stale);
            }
        }
    }
    limit
}

impl Drop for PooledUav {
    fn drop(&mut self) {
        let Some(resource) = self.resource.take() else { return };
        let excess = if self.poolable {
            let limit = TRANSIENT_LIMIT.load(Ordering::Relaxed);
            let spare = SpareUav { resource, cap: self.cap, since: crate::frame::current() };
            give_spare(transient_spares(self.srv), spare, limit)
        } else {
            Some(resource)
        };
        if let Some(resource) = excess {
            // The recording has released the buffer. Offer one-shot and
            // excess buffers after unlocking, at D3D12 allocation granularity.
            crate::heaps::release_later(resource, self.cap.next_multiple_of(64 << 10));
        }
    }
}

/// A transient buffer of at least `size` bytes for decoded inputs or instance
/// arrays (`srv`, made in common) or build scratch (made in unordered access). With `LARP_RT_TRANSIENT_POOL` off (or a
/// buffer too large to pool) a fresh buffer, as before.
fn take_transient_uav(size: u64, srv: bool, what: &'static str) -> Option<PooledUav> {
    let need = size.max(256).next_multiple_of(256);
    let fresh = |bytes| {
        let resource = buffer(bytes, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, what)?;
        Some(PooledUav { resource: Some(resource), cap: bytes, srv, poolable: false })
    };
    if !crate::perf_flags::rt_transient_pool() {
        return fresh(need);
    }
    // Under pressure the pools are emptied and a buffer is one-shot.
    let limit = trim_transients();
    if let Some(s) = take_spare(transient_spares(srv), need) {
        TRANSIENT_REUSED.fetch_add(1, Ordering::Relaxed);
        return Some(PooledUav { resource: Some(s.resource), cap: s.cap, srv, poolable: true });
    }
    let Some(cap) = transient_cap(need, limit) else { return fresh(need) };
    // Inputs are made in common: buffers decay there after every execution,
    // so every use of a pooled input buffer, the first too, starts from the
    // same state and is promoted by its first write. Scratch stays in
    // unordered access as the build requires (and is promoted after decay).
    let initial = if srv { D3D12_RESOURCE_STATE_COMMON } else { D3D12_RESOURCE_STATE_UNORDERED_ACCESS };
    match buffer(cap, initial, what) {
        Some(resource) => Some(PooledUav { resource: Some(resource), cap, srv, poolable: true }),
        // A rounded allocation may fail where the exact one fits.
        None => fresh(need),
    }
}

/// Transient buffers handed out again from a pool, for the report.
static TRANSIENT_REUSED: AtomicU64 = AtomicU64::new(0);

/// Empties both transient pools: (buffers, bytes) let go.
fn drain_transient_spares() -> (Vec<ID3D12Resource>, u64) {
    let mut released = Vec::new();
    let mut bytes = 0u64;
    for pool in [&TRANSIENT_SRV_SPARES, &TRANSIENT_UAV_SPARES] {
        let drained = {
            let mut g = pool.lock().unwrap_or_else(|e| e.into_inner());
            bytes = bytes.saturating_add(g.1);
            g.1 = 0;
            std::mem::take(&mut g.0)
        };
        released.extend(drained.into_iter().map(|s| s.resource));
    }
    (released, bytes)
}

/// A build call's private scratch: from the shared scratch ring, or a pooled
/// transient buffer. Held by the list through its last submission.
enum ScratchLease {
    Shared(Arc<ID3D12Resource>),
    Pooled(PooledUav),
}

impl std::ops::Deref for ScratchLease {
    type Target = ID3D12Resource;

    fn deref(&self) -> &ID3D12Resource {
        match self {
            Self::Shared(r) => r,
            Self::Pooled(p) => p,
        }
    }
}

// ---- counts ----

static TIER: AtomicU64 = AtomicU64::new(0);

const C_BUILDS: usize = 0;
const C_UPDATES: usize = 1;
const C_REHYDRATES: usize = 2;
const C_COPIES: usize = 3;
const C_UPDATE_WITHOUT: usize = 4;
const C_TOPS: usize = 5;
const C_FREED: usize = 6;
const C_FREED_OTHER: usize = 7;
const C_COPY_WITHOUT: usize = 8;
const C_NO_MEMORY: usize = 9;
const C_NO_LIST: usize = 10;
const C_IN_PLACE: usize = 11;
const C_DECODED: usize = 12;
/// Geometries of vertex format 16 decoded, and their vertices.
const C_POSITIONS: usize = 13;
const C_POSITION_VERTICES: usize = 14;
/// Decoder dispatches saved by sharing the preceding result in the same call.
#[cfg(feature = "diagnostics")]
static DECODES_REUSED: AtomicU64 = AtomicU64::new(0);
/// The title's build, rehydrate and copy calls.
const C_CALL_BUILDS: usize = 15;
const C_CALL_REHYDRATES: usize = 16;
const C_CALL_COPIES: usize = 17;
/// Copies in the compacting mode made as host compactions, and their bytes before
/// and after; such copies made as clones because the source was built without
/// ALLOW_COMPACTION, or because its compacted size was not read back yet; copies of a mode
/// other than clone and compact (made as clones).
const C_COMPACTED: usize = 18;
const C_COMPACTED_FROM: usize = 19;
const C_COMPACTED_TO: usize = 20;
const C_COMPACT_UNFLAGGED: usize = 21;
const C_COMPACT_UNREAD: usize = 22;
const C_COPY_OTHER_MODE: usize = 23;
/// The title's post-build asks for a compacted size, the ones given (copied into
/// its destination), the ones of a structure built without ALLOW_COMPACTION, the ones whose
/// destination has no copy the title reads back (none, the GPU's own memory, a buffer
/// object's upload); asks of another info type.
const C_POST_ASKED: usize = 24;
const C_POST_GIVEN: usize = 25;
const C_POST_UNFLAGGED: usize = 26;
const C_POST_NO_COPY: usize = 27;
const C_POST_OTHER_TYPE: usize = 28;
/// Compacted-size asks of a structure built with ALLOW_COMPACTION whose call's
/// post-build buffer could not be made.
const C_POST_NO_BUFFER: usize = 29;
/// Geometry transforms put in lists' upload memory at the title's call ([`place_transforms`]).
const C_TRANSFORMS: usize = 30;
/// The title's prebuilds answered with the host's sizes, of a bottom level and of a top level;
/// answered by the console library (no host ray tracing); given a stream description.
const C_PREBUILD_BOTTOM: usize = 31;
const C_PREBUILD_TOP: usize = 32;
const C_PREBUILD_CONSOLE: usize = 33;
const C_PREBUILD_STREAM: usize = 34;
/// Structures ended with the streamed memory their title address lies in ([`released`]), and
/// of them those that lay in no [`Slab`] (made by no rehydrate: none is expected there);
/// rehydrates at an address where a structure stands ([`rehydrated`]); instances of a top-level
/// build naming a structure ended with its memory (diagnostics builds, [`count_instances`]);
/// [`Slab`]s made and released.
const C_ENDED_WITH_MEMORY: usize = 35;
const C_ENDED_UNLEASED: usize = 36;
const C_REHYDRATE_OVER: usize = 37;
#[cfg(feature = "diagnostics")]
const C_NAMED_ENDED: usize = 38;
#[cfg(feature = "diagnostics")]
static FOREIGN_MISSES: AtomicU64 = AtomicU64::new(0);
const C_SLABS_MADE: usize = 39;
const C_SLABS_RELEASED: usize = 40;
/// The title's structure memory ([`block`], [`freed`]): blocks made as host buffers,
/// released at the title's free, made by the title's own function (no buffer could be made);
/// builds and copies refused because the host's size is larger than the range the title gave
/// them, and because their address is in no range the title handed out of a block of ours;
/// frees of an address that is neither a range the arena handed out nor a block; buffers kept
/// aside for meeting streamed memory's range.
const C_BLOCKS_MADE: usize = 41;
const C_BLOCKS_RELEASED: usize = 42;
const C_BLOCKS_TITLE: usize = 43;
const C_LARGER: usize = 44;
const C_UNPLACED: usize = 45;
const C_FREED_NEITHER: usize = 46;
const C_ASIDE: usize = 47;
/// Builds refused for their scratch ([`title_scratch`]): the description names none, the
/// address is in no memory the card owns, the range is smaller than the host's need, the host
/// address is not on 256 bytes.
const C_SCRATCH_NONE: usize = 48;
const C_SCRATCH_NOT_OWNED: usize = 49;
const C_SCRATCH_SHORT: usize = 50;
const C_SCRATCH_UNALIGNED: usize = 51;
/// Updates of a structure whose update before left another compacted size than its full
/// build's ([`Structure::resized`]).
#[cfg(feature = "diagnostics")]
const C_UPDATE_RESIZED: usize = 52;
/// Compaction requests made as full-size clones for NVIDIA under Wine.
const C_COMPACT_WHOLE: usize = 53;
/// Refusals of a build by [`Refusal`], from here; then prebuilds answered 0, by [`Refusal`],
/// from [`C_PREBUILD_ZERO`].
const C_REFUSED: usize = 54;
/// Structure buffers made before streamed memory's range was reserved that meet it
/// ([`window_opened`]; a total, not a count since the last report).
static MET_AT_OPEN: AtomicU64 = AtomicU64::new(0);
const C_PREBUILD_ZERO: usize = C_REFUSED + Refusal::ALL.len();
/// Recordings of builds ([`record_jobs`]) holding a top level: the title's
/// top-level builds a frame are spread over these, each behind its own wait
/// for the title's prior shading ([`prepare_builds`]).
const C_TOP_BATCHES: usize = C_PREBUILD_ZERO + Refusal::ALL.len();
/// Ordering barriers between the builds of one recording ([`BuildBatch`]).
const C_BUILD_BARRIERS: usize = C_TOP_BATCHES + 1;
/// Prebuilt compaction copies recorded ahead of top-level builds ([`compact_prebuilt`]).
const C_PREBUILT_COPIES: usize = C_BUILD_BARRIERS + 1;
const C_LATE_ROWS: usize = C_PREBUILT_COPIES + 1;
const C_UNRESOLVED_ROWS: usize = C_LATE_ROWS + 1;
const C_COMPACT_UNSTABLE: usize = C_UNRESOLVED_ROWS + 1;
/// Builds refused because a title copy from their destination is still pinned
/// ([`CopyAccess::write`]).
const C_BUILD_PINNED: usize = C_COMPACT_UNSTABLE + 1;
static C: [AtomicU64; C_BUILD_PINNED + 1] = [const { AtomicU64::new(0) }; C_BUILD_PINNED + 1];

/// Per program of the site table (`larp_shader::emit::sites::program`): its structure
/// views bound to a host top level, to the empty one, its dispatches dropped before the host
/// side was ready, and its dispatches bound with its walks.
const P_BOUND_HOST: usize = 0;
const P_BOUND_EMPTY: usize = 1;
const P_DROPPED: usize = 2;
const P_WALKS_BOUND: usize = 3;
static P: [[AtomicU64; 4]; larp_shader::emit::sites::PROGRAMS] =
    [const { [const { AtomicU64::new(0) }; 4] }; larp_shader::emit::sites::PROGRAMS];

/// The same counts (the first three) for each program outside the table whose structure
/// views its replacement declares (`shader_replace`, `<hash>.<stage>.views`), by hash, since
/// the last report.
#[cfg(feature = "diagnostics")]
static DECLARED: Mutex<Vec<(String, [u64; 3])>> = Mutex::new(Vec::new());

/// Counts `what` for the program with this hash (as logs name it): in [`P`] if it is in the
/// table, else (diagnostics builds) in [`DECLARED`]: a structure slot outside the table is
/// one a replacement declares.
fn count(hash: &str, what: usize) {
    if let Some(k) = u64::from_str_radix(hash, 16).ok().and_then(larp_shader::emit::sites::program) {
        P[k][what].fetch_add(1, Ordering::Relaxed);
        return;
    }
    #[cfg(feature = "diagnostics")]
    if what < 3 {
        let mut d = DECLARED.lock().unwrap_or_else(|e| e.into_inner());
        match d.iter_mut().find(|e| e.0 == hash) {
            Some(e) => e.1[what] += 1,
            None => {
                let mut n = [0; 3];
                n[what] = 1;
                d.push((hash.to_owned(), n));
            }
        }
    }
}
/// Most private scratch bytes used in one call, including full TLAS builds.
static SCRATCH_MOST: AtomicU64 = AtomicU64::new(0);
static REDIRECTED_BUILDS: AtomicU64 = AtomicU64::new(0);
static PAIRED_COPIES: AtomicU64 = AtomicU64::new(0);

pub(crate) fn build_activity() -> (u64, u64) {
    (REDIRECTED_BUILDS.load(Ordering::Relaxed), PAIRED_COPIES.load(Ordering::Relaxed))
}

/// For `crate::cutlog`: bottom levels built whole and updated, since the
/// log's last line of them.
pub(crate) fn cut_counts() -> [u64; 2] {
    [C_BUILDS, C_UPDATES].map(|c| C[c].load(Ordering::Relaxed))
}

/// `LARP_RT_BATCH_OPT` (default on; `=0` disables): the host device's prebuild sizes are
/// kept by the exact inputs D3D12 lets a driver look at ([`prebuild_key`]), so the title's
/// prebuild of a structure ([`prebuild`]) and the build of it ([`size_job`]), and every
/// rebuild of the same shape after, ask the driver once. The answer is the driver's own for
/// those inputs: no size, flag or geometry changes.
fn batch_opt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::optimization("LARP_RT_BATCH_OPT"))
}

mod instance_index;
mod opt;
mod scratch;
mod prebuild;
use prebuild::prebuild_info;
#[cfg(feature = "diagnostics")]
use prebuild::prebuild_counts;

/// Why a structure gets no host structure. Those [`header`] and [`describe`] find (a format, a
/// stride, procedural, the layout, a description that cannot be read) are of the description
/// alone, and the prebuild answers 0 for them; the others only a build's buffers show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refusal {
    VertexFormat,
    IndexFormat,
    /// A stride that is not a multiple of the vertex format's component (the description), or
    /// a buffer's host address that is not on its element's size (the build).
    Alignment,
    /// A vertex, index or instance buffer with no host copy.
    NoCopy,
    Procedural,
    /// Descriptions through an array of pointers.
    Layout,
    /// A description that cannot be read.
    Unreadable,
    /// Vertex format 16 whose header (the 32 bytes before the vertex buffer) is not readable
    /// title memory.
    Header,
}

impl Refusal {
    const ALL: [Refusal; 8] = [
        Refusal::VertexFormat,
        Refusal::IndexFormat,
        Refusal::Alignment,
        Refusal::NoCopy,
        Refusal::Procedural,
        Refusal::Layout,
        Refusal::Unreadable,
        Refusal::Header,
    ];

    fn name(self) -> &'static str {
        match self {
            Refusal::VertexFormat => "vertex format",
            Refusal::IndexFormat => "index format",
            Refusal::Alignment => "alignment",
            Refusal::NoCopy => "no host copy",
            Refusal::Procedural => "procedural",
            Refusal::Layout => "array of pointers",
            Refusal::Unreadable => "unreadable",
            Refusal::Header => "format 16 header",
        }
    }

    fn index(self) -> usize {
        Refusal::ALL.iter().position(|r| *r == self).unwrap_or(0)
    }

    /// A build refused.
    fn count(self) {
        C[C_REFUSED + self.index()].fetch_add(1, Ordering::Relaxed);
    }

    /// A prebuild answered 0.
    fn zero(self) {
        C[C_PREBUILD_ZERO + self.index()].fetch_add(1, Ordering::Relaxed);
    }
}

// ---- the map ----

/// The layer's record of a host structure, by its name in [`MAP`].
struct Structure {
    /// The buffer it lies in: the [`Block`] of the title's structure memory its name lies in, or
    /// its [`Slab`]'s ([`lease`](Structure::lease)).
    resource: ID3D12Resource,
    /// Its card address: its name for one the title allocates, its range's for a prebuilt one.
    gpu: u64,
    /// The host's size of it.
    size: u64,
    /// Its range of a [`Slab`] for a rehydrate or an oversized bottom level.
    lease: Option<Arc<Lease>>,
    /// One the title allocates in a reserved [`Block`]: the span of its bytes ([`placed`]), held
    /// by the record, the top levels built over it ([`Holds`]) and every list and heap slot that
    /// names it. `None` in a slab or a block made whole.
    span: Option<Arc<Span>>,
    top: bool,
    /// Built with `ALLOW_UPDATE`.
    updatable: bool,
    /// Host build flags (without `PERFORM_UPDATE`) used when this structure was built,
    /// checked before permitting an in-place `PERFORM_UPDATE` (larp #5464).
    build_flags: u32,
    /// Stable signature of the geometry/instance layout used when this structure was built,
    /// checked before permitting an in-place `PERFORM_UPDATE` (larp #5464).
    geom_sig: u64,
    /// A top level: the bottom levels alive when it was built (what its instances may name).
    holds: Option<Arc<Holds>>,
    /// A bottom level's copy of its positions, a top level's instance
    /// array (none for a bottom level whose copy was refused, or with no triangles).
    range: Option<Arc<Range>>,
    /// A top level: the copies of the bottom levels alive when it was built.
    ranges: Option<Arc<Vec<Arc<Range>>>>,
    /// Built with `ALLOW_COMPACTION` (a clone keeps the flag; a compacted structure is not
    /// compacted again).
    compactable: bool,
    /// Where the compacted size of the full build is written (a [`PostBuild`]
    /// and its qword). Retained for the title's readback and comparison with
    /// later updates. Only a non-refitted structure can compact from this size.
    compacted: Option<(Arc<PostBuild>, u32)>,
    /// An update without a fresh query (including the NVIDIA workaround)
    /// cannot use the full build's size. Clones inherit this distinction.
    refitted: bool,
    /// An updated structure: where its newest update's compacted size is written.
    updated: Option<(Arc<PostBuild>, u32)>,
}

impl Structure {
    /// Whether `next`, built in the memory this structure lies in, is the same kind of
    /// structure (the title's refit of it, or its full build again): of the same size, flags
    /// and geometry layout, with the same copy of positions. A copy sized and described from
    /// either fits what the other leaves. Never a top level: its holds are its own.
    fn alike(&self, next: &Self) -> bool {
        // (a refit can lose ALLOW_COMPACTION, [`resolved_build_flags`])
        let key = |s: &Self| {
            (s.size, s.updatable, s.build_flags & !ALLOW_COMPACTION, s.geom_sig, s.range.as_ref().map(Arc::as_ptr))
        };
        !self.top && !next.top && key(self) == key(next)
    }

    /// Why a title COMPACT of this structure became a clone (a counter of
    /// [`C`]): it was never flagged, is kept whole, or its size was unread.
    fn clone_reason(&self, keep_whole: bool) -> usize {
        if !self.compactable {
            C_COMPACT_UNFLAGGED
        } else if keep_whole {
            C_COMPACT_WHOLE
        } else {
            C_COMPACT_UNREAD
        }
    }

    /// #3295: a title COMPACT whose size was unread (a producer still pending or replayable,
    /// or a stable producer with a missing or invalid result) spills to a full-size clone. An immutable bottom-level
    /// clone then gets a private compacted-size query of its own (one qword, `allocate`), so
    /// the prebuilt compaction ([`compact_prebuilt`]) can shrink it later instead of keeping
    /// the spill's whole size. Only where prebuilt copies are on and the clone has a lease.
    /// Adapted from VODKA v0.8.0, GPL-3.0-or-later.
    fn spill_query(
        &self, reason: Option<usize>, enabled: bool,
        allocate: impl FnOnce(u64) -> Option<Arc<PostBuild>>,
    ) -> Option<Arc<PostBuild>> {
        if enabled && reason == Some(C_COMPACT_UNREAD) && !self.top && !self.updatable {
            allocate(1)
        } else {
            None
        }
    }

    fn update_source(&self) -> (bool, bool, u32, u64) {
        (self.top, self.updatable, self.build_flags, self.geom_sig)
    }

    /// The size in `slot`, zero until the GPU or the recording CPU writes it.
    fn qword(slot: &(Arc<PostBuild>, u32)) -> u64 {
        // SAFETY: the mapping of a buffer of at least `slot + 1` qwords, alive while `post` is;
        // the GPU writes it whole or the CPU fills it before publishing the structure.
        unsafe { std::ptr::read_volatile(slot.0.data.cast::<u64>().add(slot.1 as usize)) }
    }

    /// Never fall back to an older, possibly smaller result while the latest
    /// update is pending. Without its own query the safe fallback is a clone.
    fn compacted_size(&self) -> Option<u64> {
        checked_compacted_size(self.size, self.refitted, self.compacted.as_ref(), self.updated.as_ref(), Self::qword)
    }

    /// Its newest update's compacted size, written, is not its full build's.
    #[cfg(feature = "diagnostics")]
    fn resized(&self) -> bool {
        let written = |slot: &Option<(Arc<PostBuild>, u32)>| slot.as_ref().map(Self::qword).filter(|&n| n != 0);
        matches!((written(&self.updated), written(&self.compacted)), (Some(update), Some(build)) if update != build)
    }
}

fn checked_compacted_size<T>(
    size: u64,
    refitted: bool,
    build: Option<&T>,
    update: Option<&T>,
    read: impl FnOnce(&T) -> u64,
) -> Option<u64> {
    let current = if refitted { update } else { build };
    current.map(read).filter(|&n| n != 0 && n <= size)
}

/// Half-open GPU ranges, after slab/arena translation. Refuse overflow
/// and invalid sizes rather than wrapping either end into a disjoint range.
fn disjoint_copy(source: u64, source_size: u64, dest: u64, dest_size: u64) -> bool {
    source_size != 0 && dest_size != 0
        && source.checked_add(source_size).zip(dest.checked_add(dest_size))
            .is_some_and(|(src_end, dst_end)| src_end <= dest || dst_end <= source)
}

/// A layer buffer the host builds of one call write their compacted sizes into
/// (D3D12 post-build information), a qword a structure built with `ALLOW_COMPACTION`: mapped,
/// zero until the GPU writes it or the CPU supplies the full size. Held by the structures
/// whose sizes it has (read at a compaction copy) and by the list that writes it.
struct PostBuild {
    resource: ID3D12Resource,
    data: *mut u8,
}

// SAFETY: D3D12 objects are free-threaded. Each mapped qword has a single writer:
// the GPU query or the recording CPU before publication under the map lock.
unsafe impl Send for PostBuild {}
// SAFETY: as above.
unsafe impl Sync for PostBuild {}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Structure {}

/// One immutable recording, including all transitive ownership in Structure.
/// An address can be freed and reused even with the very same resource and GPU VA.
/// The first build of each allocation therefore also gives it a unique epoch.
struct Generation<T = Structure> {
    allocation: u64,
    build: u64,
    /// The first build of the run of recordings this one is of, each of which leaves the same
    /// kind of structure in the same memory ([`Structure::alike`]). Never 0.
    kind: u64,
    list: u64,
    // Nonzero only after the producer is no longer replayable. A fresh
    // recording (including an in-place refit) always starts with zero.
    final_size: AtomicU64,
    data: T,
}

impl<T> std::ops::Deref for Generation<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.data
    }
}

static NEXT_BUILD: AtomicU64 = AtomicU64::new(1);

/// Native DXR copies are already encoded when defer_host runs. Reject an
/// unordered source *before* encoding and protect it until the list can no
/// longer replay. Include writes to the companion position/instance array,
/// which can start before the structure itself is recorded.
#[derive(Default)]
struct CopyAccess {
    writers: smallvec::SmallVec<[Writer; 1]>,
    /// The list of each title copy pinned to it.
    readers: smallvec::SmallVec<[u64; 1]>,
    // Unlike a title copy reader this only rules out reusing a slab in place.
    compacting: usize,
}

/// A list's claim to write a structure, and the [`Generation::kind`] it writes: 0 until its
/// build or copy is recorded ([`ListAccess::recorded`]).
struct Writer {
    list: u64,
    kind: u64,
}

#[derive(Debug, PartialEq, Eq)]
enum CopySource {
    SameList,
    Pinned,
}

impl CopyAccess {
    fn write(&mut self, list: u64) -> bool {
        if !self.readers.is_empty() {
            return false;
        }
        self.writers.push(Writer { list, kind: 0 });
        true
    }

    fn can_land(&self) -> bool {
        self.writers.is_empty() && self.readers.is_empty()
    }

    fn can_compact(&self) -> bool {
        self.can_land() && self.compacting == 0
    }

    fn compact(&mut self) -> bool {
        if !self.can_compact() {
            return false;
        }
        self.compacting += 1;
        true
    }

    fn reuse_slab(&self) -> bool {
        self.compacting == 0
    }

    fn read<T>(&mut self, versions: &Versions<T>, list: u64) -> Option<CopySource> {
        let source = versions.latest()?;
        if source.list == list {
            // The same native list always executes this writer before the copy.
            return Some(CopySource::SameList);
        }
        if self.unordered(versions).is_some() {
            return None;
        }
        self.readers.push(list);
        Some(CopySource::Pinned)
    }

    /// Why a copy on another list cannot rely on what its source holds when it runs (as
    /// [`crate::rtmiss`] says it), or `None`.
    fn unordered<T>(&self, versions: &Versions<T>) -> Option<&'static str> {
        let Some((source, submitted)) = versions.latest().zip(versions.submitted.as_ref()) else {
            return Some("copy refused, its source is not submitted yet; source");
        };
        // A replay can be between two writes from the very same list, with
        // neither writer pending anymore. The list ID alone cannot distinguish
        // the intermediate submission from the final contents of the buffer.
        let settled = submitted.build == source.build
            && versions.pending.is_empty()
            && self.writers.len() <= 1
            && self.writers.first().is_none_or(|w| w.list == source.list);
        // The title builds a structure, refits it in the next frame and compacts it in the one
        // after, while both lists still hold their claims. Whichever of them ran last then, it
        // left the structure the copy is sized for (at full size: no compacted size is read
        // while a writer is outstanding, [`stable_copy`]). Refusing the copy would leave the
        // address the title names from then on without a structure.
        let alike = submitted.kind == source.kind
            && versions.pending.iter().all(|g| g.kind == source.kind)
            && self.writers.iter().all(|w| w.kind == source.kind);
        if settled || alike {
            None
        } else if versions.pending.is_empty() {
            Some("copy refused, its source has other writers outstanding; source")
        } else {
            Some("copy refused, its source has a writer not submitted yet; source")
        }
    }
}

/// A submitted recording can still replay with different geometry. Its write
/// claim goes away only at HostList reset/release, after its last GPU use.
/// A clone must not inherit a query its producer could subsequently overwrite.
struct CopyPlan {
    compact: Option<u64>,
    size: u64,
    keep_query: bool,
}

/// Adapted from @lysergia25's larpcity/larp #6204 and @dekrom's #4021.
/// On NVIDIA under vkd3d-proton, refitting a compacted structure can fault
/// the GPU (Xid 13/109). The size answer and the copy must agree.
#[derive(Clone, Copy)]
struct RtHost {
    wine: bool,
    nvidia: bool,
    /// Immutable prebuilt BLAS copies default to native NVIDIA before Blackwell.
    compact_prebuilt_rt: bool,
}

impl RtHost {
    fn detect(host: &crate::host::Host) -> Self {
        let wine = crate::host::on_wine();
        let nvidia = larp_shader::emit::host_nvidia();
        let adapter = host.nr_adapter();
        let name = adapter.as_ref().map(|d| String::from_utf16_lossy(&d.Description)).unwrap_or_default();
        let setting = std::env::var("LARP_RT_COMPACT_PREBUILT").ok();
        let compact_prebuilt_rt = vendor::compact_prebuilt_for(
            nvidia, wine, name.trim_end_matches('\0'), setting.as_deref(),
        );
        if compact_prebuilt_rt && adapter.is_some_and(|d| d.VendorId == 0x1002 && matches!(d.DeviceId, 0x7550 | 0x7590)) {
            tracing::warn!("LARP_RT_COMPACT_PREBUILT=1 can cause device loss on RDNA 4");
        }
        tracing::info!(compact_prebuilt_rt, full_tlas = vendor::full_tlas_builds(), "host ray tracing: build policy");
        Self { wine, nvidia, compact_prebuilt_rt }
    }

    fn keep_whole(self, updatable: bool) -> bool {
        self.wine && self.nvidia && updatable
    }

    fn order_position_copies(self, copied: bool) -> bool {
        self.wine && self.nvidia && copied
    }
}

/// Both kinds are copied to the title, but only a GPU slot gets a post-build query.
#[derive(Clone, Copy)]
struct SizeSlot {
    index: u32,
    query: bool,
}

impl SizeSlot {
    fn new(index: u32, keep_whole: bool, write_full_size: impl FnOnce()) -> Self {
        if keep_whole {
            write_full_size();
        }
        Self { index, query: !keep_whole }
    }
}

fn stable_copy<T>(versions: &Versions<T>, access: Option<&CopyAccess>) -> bool {
    versions.standing().is_some() && access.is_none_or(|a| a.writers.is_empty())
}

fn copy_plan<T>(
    stable: Option<&T>,
    size: u64,
    compact_requested: bool,
    keep_whole: bool,
    query: impl FnOnce(&T) -> Option<u64>,
) -> CopyPlan {
    let compact = stable.filter(|_| compact_requested && !keep_whole).and_then(query);
    CopyPlan { compact, size: compact.unwrap_or(size), keep_query: stable.is_some() }
}

static COPY_ACCESS: Mutex<BTreeMap<u64, CopyAccess>> = Mutex::new(BTreeMap::new());

/// The title takes back the memory at `at`: what its lists claimed of the structure there ends
/// with it. The title frees a structure frames after its last use (it goes through its deferred
/// free list), so none of those lists runs again, but each keeps its claims until it is
/// recycled. A copy made from the old structure would then refuse the first build or copy of
/// the next one the title places at the address. A compaction of ours keeps its claim: it ends
/// by itself, and lands only on the build it was made from.
fn end_claims(at: u64) {
    let mut access = COPY_ACCESS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(a) = access.get_mut(&at) else { return };
    a.writers.clear();
    a.readers.clear();
    if a.compacting == 0 {
        access.remove(&at);
    }
}

/// Scoped to a native recording, including cancellation and repeated submission.
/// Acquire after MAP when nested. Never hold this lock over a list or MAP call.
struct ListAccess {
    list: u64,
    writes: Vec<u64>,
    read: Option<u64>,
    compactions: Vec<u64>,
}

impl ListAccess {
    fn new(list: u64) -> Self {
        Self { list, writes: Vec::new(), read: None, compactions: Vec::new() }
    }

    fn write(&mut self, access: &mut BTreeMap<u64, CopyAccess>, at: u64) -> bool {
        self.claim_build(access, at).is_some()
    }

    /// None refuses a pinned write. Some(false) accepts it on a fresh lease.
    fn claim_build(&mut self, access: &mut BTreeMap<u64, CopyAccess>, at: u64) -> Option<bool> {
        let a = access.entry(at).or_default();
        if !a.write(self.list) {
            return None;
        }
        self.writes.push(at);
        Some(a.reuse_slab())
    }

    fn compact(&mut self, access: &mut BTreeMap<u64, CopyAccess>, name: u64) -> bool {
        if !access.entry(name).or_default().compact() {
            return false;
        }
        self.compactions.push(name);
        true
    }

    /// A rejected job in a mixed batch will never write, even on replay.
    /// Release just its claim, keeping any other writes to this address.
    fn recheck_scratch(&mut self, dest: u64, gpu: u64, range: u64, need: u64) -> Option<u64> {
        if checked_title_scratch(gpu, range, need).is_some() {
            return Some(gpu);
        }
        self.release(dest);
        None
    }

    /// Gives back one of this list's claims of `dest`: a job that will never
    /// write it, even on replay (its scratch failed, or [`publish_builds`] found
    /// another writer had overtaken it). Another claim of the same list on
    /// `dest` (another job of the batch) stays. Takes COPY_ACCESS: never under
    /// MAP or a list call.
    fn release(&mut self, dest: u64) {
        let i = self.writes.iter().position(|&at| at == dest).expect("claimed job");
        let mut cancelled = Self::new(self.list);
        cancelled.writes.push(self.writes.swap_remove(i));
    }

    fn copy<T>(&mut self, source: u64, versions: &Versions<T>, dest: u64) -> bool {
        let mut access = COPY_ACCESS.lock().unwrap_or_else(|e| e.into_inner());
        if !self.write(&mut access, dest) {
            crate::rtmiss::note(dest, "copy refused, its place is still copied from; source", source);
            return false;
        }
        let from = access.entry(source).or_default();
        match from.read(versions, self.list) {
            Some(order) => {
                self.read = (order == CopySource::Pinned).then_some(source);
                true
            }
            None => {
                if let Some(why) = from.unordered(versions) {
                    crate::rtmiss::note(dest, why, source);
                }
                false
            }
        }
    }

    /// The build or copy this list claimed `dest` for is recorded, as one of `kind`. Called
    /// under the MAP lock it is recorded under. No claim is left if the title freed `dest`.
    fn recorded(&self, dest: u64, kind: u64) {
        let mut access = COPY_ACCESS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(a) = access.get_mut(&dest)
            && let Some(w) = a.writers.iter_mut().find(|w| w.list == self.list && w.kind == 0)
        {
            w.kind = kind;
        }
    }
}

impl Drop for ListAccess {
    fn drop(&mut self) {
        if self.writes.is_empty() && self.read.is_none() && self.compactions.is_empty() {
            return;
        }
        let mut access = COPY_ACCESS.lock().unwrap_or_else(|e| e.into_inner());
        for &at in &self.compactions {
            let a = access.get_mut(&at).expect("outstanding compaction claim");
            a.compacting -= 1;
            if a.readers.is_empty() && a.writers.is_empty() && a.compacting == 0 {
                access.remove(&at);
            }
        }
        // Only claims of this list's: the title may have freed the address since, and what is
        // claimed there now be another structure ([`end_claims`]).
        for at in self.writes.iter().copied().chain(self.read) {
            let Some(a) = access.get_mut(&at) else { continue };
            if self.read == Some(at) {
                if let Some(i) = a.readers.iter().position(|&id| id == self.list) {
                    a.readers.swap_remove(i);
                }
            } else if let Some(i) = (0..a.writers.len())
                .filter(|&i| a.writers[i].list == self.list)
                // (of several, the last: one not recorded ([`ListAccess::release`]), else the newest)
                .max_by_key(|&i| (a.writers[i].kind == 0, a.writers[i].kind))
            {
                a.writers.swap_remove(i);
            }
            if a.readers.is_empty() && a.writers.is_empty() && a.compacting == 0 {
                access.remove(&at);
            }
        }
    }
}

/// A list can be reset without running, submitted out of recording order,
/// or submitted more than once. Keep all outstanding recordings and the
/// actual last submitted writer. A replacement is speculative until submitted:
/// cancelling it must leave both the standing allocation and its slots intact.
struct Versions<T = Structure> {
    pending: smallvec::SmallVec<[Arc<Generation<T>>; 1]>,
    submitted: Option<Arc<Generation<T>>>,
    submission: u64,
    published: u64,
}

impl<T> Versions<T> {
    fn new() -> Self {
        Self { pending: smallvec::SmallVec::new(), submitted: None, submission: 0, published: 0 }
    }

    #[cfg(test)]
    fn record(&mut self, data: T) -> Arc<Generation<T>> {
        self.record_writer(data, false)
    }

    #[cfg(test)]
    fn record_writer(&mut self, data: T, replacement: bool) -> Arc<Generation<T>> {
        self.record_on(data, replacement, 0)
    }

    #[cfg(test)]
    fn record_on(&mut self, data: T, replacement: bool, list: u64) -> Arc<Generation<T>> {
        self.record_alike(data, replacement, false, list)
    }

    /// `alike`: `data` is of the kind of the newest recording, in the same memory.
    fn record_alike(&mut self, data: T, replacement: bool, alike: bool, list: u64) -> Arc<Generation<T>> {
        let build = NEXT_BUILD.fetch_add(1, Ordering::Relaxed);
        let before = self.latest().filter(|_| !replacement);
        let allocation = before.map_or(build, |g| g.allocation);
        let kind = before.filter(|_| alike).map_or(build, |g| g.kind);
        let g = Arc::new(Generation { allocation, build, kind, list, final_size: AtomicU64::new(0), data });
        self.pending.push(g.clone());
        g
    }

    fn latest(&self) -> Option<&Arc<Generation<T>>> {
        self.pending.last().into_iter().chain(self.submitted.as_ref()).max_by_key(|g| g.build)
    }

    /// Only earlier commands in this recording are ordered before its TLAS.
    /// A foreign recording can be cancelled even after we upload the table.
    fn for_list(&self, list: u64) -> Option<&Arc<Generation<T>>> {
        self.pending.iter().rev().find(|g| g.list == list).or(self.submitted.as_ref())
    }

    fn readers(&self) -> impl Iterator<Item = &Arc<Generation<T>>> {
        self.pending.iter().chain(self.submitted.iter())
    }

    fn take_pending(&mut self, g: &Generation<T>) -> Option<Arc<Generation<T>>> {
        let i = self.pending.iter().position(|p| p.build == g.build)?;
        Some(self.pending.remove(i))
    }

    fn submit(&mut self, g: &Arc<Generation<T>>, replay: bool) -> Option<(u64, Option<Arc<Generation<T>>>)> {
        // Every pending writer is owned by its recording. A committed replacement
        // supersedes older leases, even if one of their lists is submitted late.
        if replay {
            if self.submitted.as_ref()?.allocation != g.allocation {
                return None;
            }
        } else if self.take_pending(g).is_none() {
            return None;
        }
        self.pending.retain(|p| p.allocation >= g.allocation);
        self.submission += 1;
        Some((self.submission, self.submitted.replace(g.clone())))
    }

    fn standing(&self) -> Option<&Arc<Generation<T>>> {
        self.submitted.as_ref().filter(|_| self.pending.is_empty())
    }

    /// The copy has finished. A fresh allocation also prevents a replay of
    /// an earlier recording from making the source current again.
    fn land(&mut self, from_build: u64, data: T) -> Option<Arc<Generation<T>>> {
        if self.standing()?.build != from_build {
            return None;
        }
        let build = NEXT_BUILD.fetch_add(1, Ordering::Relaxed);
        self.submitted.replace(Arc::new(Generation {
            allocation: build, build, kind: build, list: 0, final_size: AtomicU64::new(0), data,
        }))
    }

    /// Claim the newest completion under MAP, atomically with the slot swap.
    /// Later submissions can still be in flight on every frame.
    fn publish(&mut self, g: &Generation<T>, submission: u64) -> bool {
        if submission <= self.published || submission > self.submission
            || self.submitted.as_ref().is_none_or(|s| s.allocation != g.allocation)
        {
            return false;
        }
        self.published = submission;
        true
    }
}

impl<T> std::ops::Deref for Versions<T> {
    type Target = Generation<T>;
    fn deref(&self) -> &Self::Target {
        self.latest().expect("empty allocation removed under MAP")
    }
}

#[derive(Default)]
struct Structures {
    by_name: BTreeMap<u64, Versions>,
    /// Exactly the submitted immutable slab builds with a size slot. Pending
    /// writes and replay claims temporarily block reads without removing names.
    uncompacted: BTreeSet<u64>,
    /// Newly submitted names only. Never keep a resource alive for the journal.
    arrivals: Arrivals,
}

impl std::ops::Deref for Structures {
    type Target = BTreeMap<u64, Versions>;
    fn deref(&self) -> &Self::Target {
        &self.by_name
    }
}

impl std::ops::DerefMut for Structures {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.by_name
    }
}

#[cfg(test)]
mod generation_tests {
    use super::{COPY_ACCESS, CopyAccess, CopySource, Generation, ListAccess, Versions, copy_plan};
    use std::sync::Arc;

    #[test]
    fn readers_keep_complete_a_b_c_owners_across_two_rebuilds() {
        // Stand-ins for a buffer, lease, span, BLAS set, positions and instance array.
        let owner = || std::array::from_fn::<_, 6, _>(|_| Arc::new(()));
        let mut v = Versions::<[Arc<()>; 6]>::new();
        let a = v.record(owner());
        let a_refs = a.data.each_ref().map(Arc::downgrade);
        let (first, _) = v.submit(&a, false).unwrap();
        let b = v.record(owner());
        let b_refs = b.data.each_ref().map(Arc::downgrade);
        let c = v.record(owner());
        assert_eq!(a.allocation, c.allocation);
        assert_ne!(b.build, c.build);
        assert!(v.publish(&a, first));
        let reader: Vec<_> = v.readers().cloned().collect();
        assert_eq!(reader.len(), 3);
        let (second, previous) = v.submit(&b, false).unwrap();
        assert!(Arc::ptr_eq(previous.as_ref().unwrap(), &a));
        assert!(v.publish(&b, second));
        assert!(!v.publish(&a, first));
        assert!(Arc::ptr_eq(v.latest().unwrap(), &c));
        let (third, prior) = v.submit(&c, false).unwrap();
        assert!(v.publish(&c, third));
        assert!(!v.publish(&b, second));
        drop((a, b, previous, prior));
        assert!(a_refs.iter().chain(&b_refs).all(|r| r.upgrade().is_some()));
        drop(reader);
        assert!(a_refs.iter().chain(&b_refs).all(|r| r.upgrade().is_none()));
        assert_eq!(v.readers().count(), 1);
    }

    #[test]
    fn delayed_submission_and_replay_publish_in_gpu_order() {
        let mut v = Versions::<&str>::new();
        let b = v.record("delayed");
        let c = v.record("first submitted");
        let (c1, _) = v.submit(&c, false).unwrap();
        assert_eq!(v.data, "first submitted");
        let (b1, old) = v.submit(&b, false).unwrap();
        assert!(Arc::ptr_eq(&old.unwrap(), &c));
        assert_eq!(v.data, "delayed");
        assert!(v.publish(&b, b1));
        assert!(!v.publish(&c, c1));
        let (c2, _) = v.submit(&c, true).unwrap();
        assert!(!v.publish(&c, c1));
        assert!(!v.publish(&b, b1));
        assert!(v.publish(&c, c2));
    }

    #[test]
    fn continuous_rebuilds_publish_with_two_submissions_in_flight() {
        let mut v = Versions::<usize>::new();
        let mut frames = Vec::new();
        for i in 0..12 {
            let g = v.record(i);
            let (submission, _) = v.submit(&g, false).unwrap();
            frames.push((g, submission));
            if i >= 2 {
                let (completed, fence) = &frames[i - 2];
                assert!(v.publish(completed, *fence));
                assert_eq!(v.published, submission - 2);
                assert!(!v.publish(completed, *fence));
            }
        }
    }

    #[test]
    fn foreign_tlas_uses_submitted_blas_while_replacement_can_be_cancelled() {
        let mut v = Versions::<u64>::new();
        let standing = v.record_on(0x1000, false, 1);
        assert!(v.for_list(2).is_none());
        v.submit(&standing, false).unwrap();
        let replacement = v.record_on(0x2000, true, 2);
        let other = v.record_on(0x3000, true, 3);
        assert!(Arc::ptr_eq(v.for_list(2).unwrap(), &replacement));
        let foreign = v.for_list(4).unwrap().clone();
        assert!(Arc::ptr_eq(&foreign, &standing));
        v.take_pending(&replacement).unwrap();
        assert!(Arc::ptr_eq(v.for_list(2).unwrap(), &standing));
        v.submit(&other, false).unwrap();
        assert!(Arc::ptr_eq(v.for_list(4).unwrap(), &other));
        assert_eq!(foreign.data, 0x1000);
    }

    #[test]
    fn rejected_title_scratch_preserves_submitted_and_unrelated_pending_builds() {
        let mut v = Versions::<u64>::new();
        let standing = v.record_on(4096, false, 1);
        let (submission, _) = v.submit(&standing, false).unwrap();
        let pending = v.record_on(2048, true, 2);
        let mut access = ListAccess::new(3);
        let (dest, other) = (0x7100, 0x7200);
        assert!(access.write(&mut COPY_ACCESS.lock().unwrap(), other));
        let mut prepare = |scratch: Option<(u64, u64)>| {
            let (gpu, range) = scratch?;
            assert!(access.write(&mut COPY_ACCESS.lock().unwrap(), dest));
            // The initial refit fits, but recording now requires a full build.
            access.recheck_scratch(dest, gpu, range, 1024)?;
            Some(v.record_on(1024, true, 3))
        };
        assert!(super::title_scratch(0, None, 256, true).is_none());
        assert!(prepare(super::checked_title_scratch(0x1001, 1024, 256)).is_none());
        assert!(prepare(super::checked_title_scratch(0x1000, 512, 256)).is_none());
        assert!(!COPY_ACCESS.lock().unwrap().contains_key(&dest));
        assert!(COPY_ACCESS.lock().unwrap().contains_key(&other));
        assert!(Arc::ptr_eq(v.for_list(3).unwrap(), &standing));
        assert!(Arc::ptr_eq(v.latest().unwrap(), &pending));
        assert_eq!(v.pending.len(), 1);
        assert!(v.publish(&standing, submission));
        assert_eq!(super::checked_title_scratch(0x1000, 1024, 1024), Some((0x1000, 1024)));
    }

    #[test]
    fn cancelled_larger_rehydrate_keeps_the_standing_lease() {
        let mut v = Versions::<(usize, Arc<()>)>::new();
        let a = v.record((256, Arc::new(())));
        let lease = Arc::downgrade(&a.data.1);
        v.submit(&a, false).unwrap();
        drop(a);
        // A scratch failure drops the unattached recording just like list reset.
        let b = v.record_writer((512, Arc::new(())), true);
        assert_ne!(v.submitted.as_ref().unwrap().allocation, b.allocation);
        let larger = Arc::downgrade(&b.data.1);
        v.take_pending(&b).unwrap();
        drop(b);
        assert_eq!(v.data.0, 256);
        assert!(Arc::ptr_eq(&v.data.1, &lease.upgrade().unwrap()));
        assert!(larger.upgrade().is_none());

        let delayed = v.record_writer((512, Arc::new(())), true);
        let committed = v.record_writer((1024, Arc::new(())), true);
        v.submit(&committed, false).unwrap();
        assert!(v.take_pending(&delayed).is_none());
        assert!(v.submit(&delayed, false).is_none());
        assert!(lease.upgrade().is_none());
        assert_eq!(v.data.0, 1024);
    }

    #[test]
    fn cancelling_a_smaller_source_cannot_leave_an_undersized_tlas_copy() {
        let mut v = Versions::<(usize, Arc<()>)>::new();
        let mut access = CopyAccess::default();
        let a = v.record_on((4096, Arc::new(())), false, 1);
        v.submit(&a, false).unwrap();
        let b = v.record_on((256, Arc::new(())), false, 2);
        assert_eq!(v.data.0, 256);
        assert!(!Arc::ptr_eq(&a.data.1, &b.data.1));
        // No native command or destination can be recorded from B on list 3.
        assert_eq!(access.read(&v, 3), None);
        v.take_pending(&b).unwrap();
        let withdrawn = Arc::downgrade(&b.data.1);
        drop(b);
        assert!(withdrawn.upgrade().is_none());
        assert_eq!(access.read(&v, 3), Some(CopySource::Pinned));
        assert_eq!(v.data.0, 4096);
        assert!(Arc::ptr_eq(&v.data.1, &a.data.1));
        // A later rebuild cannot change the encoded source, even on replay.
        assert!(!access.write(4));
    }

    #[test]
    fn reordered_copy_requires_a_guaranteed_writer_and_its_blas_owners() {
        let mut v = Versions::<(usize, Arc<()>)>::new();
        let mut access = CopyAccess::default();
        assert!(access.write(1));
        let a = v.record_on((4096, Arc::new(())), false, 1);
        v.submit(&a, false).unwrap();
        assert!(access.write(2));
        let b = v.record_on((256, Arc::new(())), false, 2);
        assert_eq!(access.read(&v, 3), None);
        // Only B's own list can guarantee the smaller build precedes its copy.
        assert_eq!(access.read(&v, 2), Some(CopySource::SameList));
        let copy = v.data.clone();
        assert_eq!(copy.0, 256);
        assert!(Arc::ptr_eq(&copy.1, &b.data.1));
        assert!(!Arc::ptr_eq(&copy.1, &a.data.1));
        v.submit(&b, false).unwrap();
        // The older list can still replay A between recording and submission.
        assert_eq!(access.read(&v, 3), None);
        v.submit(&a, true).unwrap();
        assert_eq!(v.data.0, 4096);
        assert!(Arc::ptr_eq(&v.data.1, &a.data.1));
        v.submit(&b, true).unwrap();
        assert!(Arc::ptr_eq(&v.data.1, &copy.1));
    }

    #[test]
    fn replayable_single_writer_compaction_uses_a_full_size_clone() {
        let mut v = Versions::<std::cell::Cell<u64>>::new();
        let mut access = CopyAccess::default();
        assert!(access.write(1));
        let source = v.record_on(std::cell::Cell::new(256), false, 1);
        v.submit(&source, false).unwrap();
        assert_eq!(access.read(&v, 2), Some(CopySource::Pinned));
        let stable = super::stable_copy(&v, Some(&access)).then_some(&source.data);
        let plan = copy_plan(stable, 4096, true, false, |_| panic!("query can still change"));
        assert_eq!(plan.compact, None);
        assert_eq!(plan.size, 4096);
        assert!(!plan.keep_query);
        v.submit(&source, true).unwrap();
        source.data.set(2048);
        assert!(plan.size >= source.data.get());

        // Once the producer is reset the final query is safe to consume.
        access.writers.clear();
        let stable = super::stable_copy(&v, Some(&access)).then_some(&source.data);
        let plan = copy_plan(stable, 4096, true, false, |n| Some(n.get()));
        assert_eq!(plan.compact, Some(2048));
        assert_eq!(plan.size, 2048);
        let clone = copy_plan(stable, 4096, false, false, |_| panic!("clone"));
        assert!(clone.keep_query);
        assert_eq!(clone.size, 4096);
    }

    #[test]
    fn cross_list_copy_cannot_sample_an_intermediate_replay_writer() {
        let mut v = Versions::<usize>::new();
        let mut access = CopyAccess::default();
        assert!(access.write(1));
        assert!(access.write(1));
        let a = v.record_on(256, false, 1);
        let b = v.record_on(4096, false, 1);
        v.submit(&a, false).unwrap();
        v.submit(&b, false).unwrap();
        v.submit(&a, true).unwrap();
        assert!(v.pending.is_empty());
        assert_eq!(access.read(&v, 2), None);
        v.submit(&b, true).unwrap();
        assert_eq!(v.data, 4096);
    }

    #[test]
    fn cross_list_copy_pins_release_independently_on_reset() {
        let (src, dst) = (0x1000, 0x2000);
        let mut v = Versions::<usize>::new();
        let a = v.record_on(4096, false, 1);
        v.submit(&a, false).unwrap();
        let mut first = ListAccess::new(2);
        let mut second = ListAccess::new(3);
        assert!(first.copy(src, &v, dst));
        assert!(second.copy(src, &v, dst + 4096));
        drop(first);
        let mut next = ListAccess::new(4);
        assert!(!next.write(&mut COPY_ACCESS.lock().unwrap(), src));
        drop(second);
        assert!(next.write(&mut COPY_ACCESS.lock().unwrap(), src));
        drop(next);
        let active = COPY_ACCESS.lock().unwrap();
        for at in [src, dst, dst + 4096] {
            assert!(!active.contains_key(&at));
        }
    }

    /// The title's compaction of a structure it refits: built in one frame, refit in the next,
    /// copied in the one after, on three lists, the first two neither recycled yet nor (the
    /// refit) sure to be submitted. The copy is made whichever of them wrote last, and never
    /// from a source that is not submitted, is being written or may be of another kind.
    #[test]
    fn a_copy_is_made_behind_a_build_and_its_refit_on_two_lists() {
        let (src, dst) = (0x7A60_0000_1000u64, 0x7A60_0000_2000u64);
        let claim = |access: &mut ListAccess| assert!(access.write(&mut COPY_ACCESS.lock().unwrap(), src));
        let copy = |v: &Versions<u64>| {
            let mut access = ListAccess::new(53);
            let made = access.copy(src, v, dst);
            made.then_some(access)
        };
        let mut v = Versions::<u64>::new();
        let (mut build, mut refit, mut other) = (ListAccess::new(51), ListAccess::new(52), ListAccess::new(54));

        claim(&mut build);
        let a = v.record_alike(4096, false, false, 51);
        build.recorded(src, a.kind);
        assert!(copy(&v).is_none(), "its list can still be cancelled");
        v.submit(&a, false).unwrap();
        claim(&mut refit);
        assert!(copy(&v).is_none(), "a build being prepared can be of any kind");
        let b = v.record_alike(4096, false, true, 52);
        refit.recorded(src, b.kind);
        assert_eq!((b.kind, b.allocation), (a.kind, a.allocation));

        let pinned = copy(&v).expect("the refit runs before it, after it or never");
        assert_eq!(pinned.read, Some(src));
        assert_eq!(COPY_ACCESS.lock().unwrap()[&src].readers.as_slice(), [53]);
        drop(pinned);
        v.submit(&b, false).unwrap();
        assert!(copy(&v).is_some(), "both submitted, neither recycled");
        // Such a copy is a clone at full size: neither build's compacted size is final.
        assert!(!super::stable_copy(&v, COPY_ACCESS.lock().unwrap().get(&src)));

        // Another kind of structure there: only once no list before it can run again.
        claim(&mut other);
        let c = v.record_alike(256, false, false, 54);
        other.recorded(src, c.kind);
        assert_ne!(c.kind, a.kind);
        assert!(copy(&v).is_none());
        v.submit(&c, false).unwrap();
        assert!(copy(&v).is_none(), "a replay of the refit leaves another size");
        drop((build, refit));
        assert!(copy(&v).is_some());
        drop(other);
        let active = COPY_ACCESS.lock().unwrap();
        assert!(!active.contains_key(&src) && !active.contains_key(&dst));
    }

    /// The title frees a source and builds another structure at its address while the list of
    /// the copy from it is not recycled yet.
    #[test]
    fn a_free_ends_the_claims_on_what_was_there() {
        let (at, to, again) = (0x7A60_0000_3000u64, 0x7A60_0000_4000u64, 0x7A60_0000_5000u64);
        let claim = |access: &mut ListAccess| access.claim_build(&mut COPY_ACCESS.lock().unwrap(), at);
        let submitted = |list: u64| {
            let mut v = Versions::<u64>::new();
            let g = v.record_on(4096, false, list);
            v.submit(&g, false).unwrap();
            v
        };
        let mut copy = ListAccess::new(62);
        assert!(copy.copy(at, &submitted(61), to));
        let mut build = ListAccess::new(63);
        assert_eq!(claim(&mut build), None, "the source of a copy that can still run");
        super::end_claims(at);
        assert_eq!(claim(&mut build), Some(true));
        drop(build);
        // The old copy's list goes only now: it leaves the pin of a copy from the new structure.
        let mut next = ListAccess::new(64);
        assert!(next.copy(at, &submitted(63), again));
        drop(copy);
        let mut late = ListAccess::new(65);
        assert_eq!(claim(&mut late), None);
        drop(next);
        // A compaction of ours goes on, so its slab range is still not built in again.
        let mut compact = ListAccess::new(66);
        assert!(compact.compact(&mut COPY_ACCESS.lock().unwrap(), at));
        super::end_claims(at);
        assert_eq!(claim(&mut late), Some(false));
        drop((compact, late));
        let active = COPY_ACCESS.lock().unwrap();
        assert!([at, to, again].iter().all(|a| !active.contains_key(a)));
    }

    #[test]
    fn pending_replacement_keeps_publication_until_commit() {
        let mut v = Versions::<usize>::new();
        let first = v.record(1);
        let (fence, _) = v.submit(&first, false).unwrap();
        let next = v.record(2);
        let (later, _) = v.submit(&next, false).unwrap();
        let replacement = v.record_writer(3, true);
        assert!(v.publish(&first, fence));
        let (new_fence, _) = v.submit(&replacement, false).unwrap();
        assert!(!v.publish(&next, later));
        assert!(v.publish(&replacement, new_fence));
    }

    #[test]
    fn resetting_unsubmitted_lists_does_not_resurrect_cancelled_writers() {
        let mut v = Versions::<char>::new();
        let a = v.record('A');
        let (fence, _) = v.submit(&a, false).unwrap();
        let b = v.record('B');
        let c = v.record('C');
        v.take_pending(&b).unwrap();
        assert_eq!(v.data, 'C');
        v.take_pending(&c).unwrap();
        assert_eq!(v.data, 'A');
        assert!(v.submit(&b, false).is_none());
        assert!(v.submit(&c, false).is_none());
        assert!(v.publish(&a, fence));
        assert!(v.take_pending(&a).is_none());
        let mut unbuilt = Versions::<char>::new();
        let first = unbuilt.record('X');
        unbuilt.take_pending(&first).unwrap();
        assert!(unbuilt.latest().is_none());
        assert!(unbuilt.submit(&first, false).is_none());
    }

    #[test]
    fn free_before_remake_and_same_address_reuse_invalidate_every_old_callback() {
        let mut map = std::collections::BTreeMap::<u64, Versions<u64>>::new();
        let dest = 0x1000_u64;
        let slot = map.entry(dest).or_insert_with(Versions::new);
        let first = slot.record(dest);
        let delayed = slot.record(dest);
        let (fence, _) = slot.submit(&first, false).unwrap();
        let can_publish = |m: &mut std::collections::BTreeMap<u64, Versions<u64>>, g: &Generation<u64>| {
            m.get_mut(&dest).is_some_and(|s| s.publish(g, fence))
        };
        assert!(can_publish(&mut map, &first));
        map.remove(&dest);
        assert!(!can_publish(&mut map, &first));
        let replacement = map.entry(dest).or_insert_with(Versions::new);
        let copy = replacement.record(dest);
        assert_ne!(first.allocation, copy.allocation);
        assert_eq!(replacement.submit(&copy, false).unwrap().0, fence);
        assert!(replacement.submit(&delayed, false).is_none());
        assert!(replacement.submit(&first, true).is_none());
        assert!(!can_publish(&mut map, &first));
        assert!(can_publish(&mut map, &copy));
    }
}

/// The host structures by name, in address order: a card address in a [`Block`] for one the
/// title allocates, a title address of streamed memory for a prebuilt one (the two never meet:
/// [`structure_buffer`]). A range of streamed memory taken back finds the prebuilt structures
/// named in it ([`released`]); a block released, the structures in it ([`freed`]).
static MAP: std::sync::RwLock<Option<Structures>> = std::sync::RwLock::new(None);

fn uncompacted(g: &Generation) -> bool {
    !g.top && !g.updatable && g.compactable && g.lease.is_some()
        && if g.refitted { g.updated.is_some() } else { g.compacted.is_some() }
}

fn change_uncompacted(names: &mut BTreeSet<u64>, at: u64, old: Option<&Generation>, new: Option<&Generation>) {
    match (old.is_some_and(uncompacted), new.is_some_and(uncompacted)) {
        (false, true) => { names.insert(at); }
        (true, false) => { names.remove(&at); }
        _ => {}
    }
}

/// A staging address owns its last answer until the readback copy takes
/// it, another build replaces it, or the title gives back the address.
enum PostAnswer {
    Off,
    Mapped(Arc<PostBuild>, usize),
}

struct PostSlots<T>(Mutex<BTreeMap<u64, T>>);

impl<T> PostSlots<T> {
    const fn new() -> Self {
        Self(Mutex::new(BTreeMap::new()))
    }

    fn insert(&self, at: u64, answer: T) {
        let old = self.0.lock().unwrap_or_else(|e| e.into_inner()).insert(at, answer);
        drop(old);
    }

    fn take(&self, at: u64, len: u64) -> Option<T> {
        if len != 8 {
            return None;
        }
        self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(&at)
    }

    fn release(&self, at: u64, len: u64) {
        if len == 0 {
            return;
        }
        // Detach only addresses in this allocation. Never drop the last
        // mapped resource reference under the slots lock.
        let mut slots = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let keys: Vec<_> = slots.range(at..=at.saturating_add(len - 1)).map(|(&k, _)| k).collect();
        let removed: Vec<_> = keys.into_iter().filter_map(|k| slots.remove(&k)).collect();
        drop(slots);
        drop(removed);
    }
}

static SLOTS: PostSlots<PostAnswer> = PostSlots::new();

#[cfg(test)]
mod post_slot_tests {
    use super::{Arc, PostSlots};

    #[test]
    fn readback_transfers_the_mapping_once_and_reuse_replaces_it() {
        let slots = PostSlots::new();
        let post = Arc::new(1);
        slots.insert(8, post.clone());
        assert!(slots.take(8, 4).is_none());
        let copy = slots.take(8, 8).unwrap();
        assert!(slots.take(8, 8).is_none());
        assert_eq!(Arc::strong_count(&post), 2);
        slots.insert(8, post.clone());
        slots.insert(8, Arc::new(2));
        assert_eq!(Arc::strong_count(&post), 2);
        drop(copy);
        assert_eq!(Arc::strong_count(&post), 1);
        assert_eq!(*slots.take(8, 8).unwrap(), 2);
    }

    #[test]
    fn freeing_staging_memory_detaches_only_covered_unread_slots() {
        let slots = PostSlots::new();
        let post = Arc::new(1);
        for at in [8, 16, 24, 32, u64::MAX] {
            slots.insert(at, post.clone());
        }
        slots.release(8, 0);
        slots.release(16, 16);
        assert_eq!(Arc::strong_count(&post), 4);
        assert!(slots.take(16, 8).is_none());
        assert!(slots.take(24, 8).is_none());
        assert!(slots.take(8, 8).is_some());
        assert!(slots.take(32, 8).is_some());
        slots.release(u64::MAX - 7, 16);
        assert_eq!(Arc::strong_count(&post), 1);
    }
}

/// The title copies `len` bytes from `from` to `to` on `l` (its `CopyBufferRegion`). True if
/// `from` is a post-build slot the host answered ([`give_sizes`]): the title's copy of a
/// compacted size into the entry's readback buffer, which its CPU reads through `Map`
/// (`tex_readback_first_qword_q`). The host's size is stored at `to` when this list has run, in
/// place of the copy (the slot's bytes in title memory are not the answer when the copy is
/// recorded).
pub(crate) fn size_copied(l: &HostList, to: usize, from: usize, len: u64) -> bool {
    match SLOTS.take(from as u64, len) {
        None => return false,
        Some(PostAnswer::Off) => l.defer_write(to as *mut u8, crate::queue::Written::Value(OFF_SIZE), 8),
        Some(PostAnswer::Mapped(post, at)) => {
            l.defer_write(to as *mut u8, crate::queue::Written::Mapped(at), 8);
            l.hold(Box::new(post));
        }
    }
    C[C_POST_GIVEN].fetch_add(1, Ordering::Relaxed);
    true
}

fn map() -> std::sync::RwLockWriteGuard<'static, Option<Structures>> {
    let _wait = larp_tracy::zone!("ray tracing: the structures' lock");
    MAP.write().unwrap_or_else(|e| e.into_inner())
}

#[inline]
fn map_read() -> std::sync::RwLockReadGuard<'static, Option<Structures>> {
    MAP.read().unwrap_or_else(|e| e.into_inner())
}

/// Changes of what a top level's instance pass reads of the bottom levels in [`MAP`] (their
/// name, card address, buffer and copy), counted under the map's lock: [`live`] makes its
/// table again only after one.
static BOTTOMS: AtomicU64 = AtomicU64::new(1);
/// Removals that can leave a stale live table holding the last slab lease.
static ENDED_BOTTOMS: AtomicU64 = AtomicU64::new(0);

/// A change at `at` of what the instance pass reads of the bottom levels
/// (under [`MAP`]'s write lock): counts [`BOTTOMS`] and marks the chunk of
/// [`LIVE_CHUNKS`] it lies in.
fn bottoms_changed(at: u64) {
    mark_live_dirty(at);
    BOTTOMS.fetch_add(1, Ordering::Release);
}

// ---- chunked live tables (`LARP_RT_LIVE_CHUNKED`) ----
//
// Adapted from larp-more-better v0.6.3 (GPL-3.0-or-later). A [`Live`] was
// made again from every bottom level in the map at each change of one of them:
// thousands of entries, and a clone of each one's range, lease and span. The
// map's names are now cut in 4 MiB buckets whose parts are kept, and only the
// buckets a change marked are made again; the table is their concatenation in
// bucket order, sorted by name as the instance pass's search wants.

/// 4 MiB buckets of names.
const LIVE_CHUNK_SHIFT: u32 = 22;

/// One bucket's part of a [`Live`], the same for every list.
struct LiveChunk {
    table: Vec<u64>,
    offsets: Vec<u32>,
    holds: Arc<Holds>,
}

/// The kept parts. Lock order: [`MAP`] before this (marks are made under the
/// map's write lock, parts read under its read lock).
#[derive(Default)]
struct LiveChunks {
    /// Whether `chunks` follow the map: when not, every bucket is made again.
    primed: bool,
    chunks: BTreeMap<u64, Arc<LiveChunk>>,
    /// Buckets changed since their part was made.
    dirty: std::collections::BTreeSet<u64>,
    /// Buckets whose entries differ by list (a pending writer of a bottom
    /// level that differs from the submitted one): never kept, made for
    /// every call until they no longer differ.
    volatile: std::collections::BTreeSet<u64>,
    /// Parts of buckets marked since, out of `chunks` at once (they may hold
    /// the leases and spans of structures that changed): dropped at the next
    /// point no lock is held ([`drop_evicted_parts`]).
    evicted: Vec<Arc<LiveChunk>>,
}

impl LiveChunks {
    const fn new() -> Self {
        Self {
            primed: false,
            chunks: BTreeMap::new(),
            dirty: std::collections::BTreeSet::new(),
            volatile: std::collections::BTreeSet::new(),
            evicted: Vec::new(),
        }
    }

    /// Marks the bucket of `at` changed.
    fn mark(&mut self, at: u64) {
        if self.primed {
            let bucket = at >> LIVE_CHUNK_SHIFT;
            if self.dirty.insert(bucket) && let Some(old) = self.chunks.remove(&bucket) {
                self.evicted.push(old);
            }
        }
    }

    /// Forgets every part (made again from the map at the next use): the
    /// parts, to be dropped with no lock held.
    fn reset(&mut self) -> Vec<Arc<LiveChunk>> {
        self.primed = false;
        self.dirty.clear();
        self.volatile.clear();
        let mut old = std::mem::take(&mut self.evicted);
        old.extend(std::mem::take(&mut self.chunks).into_values());
        old
    }

    /// The buckets to make again now: every one of `names` when not primed,
    /// else the dirty and the volatile ones, in order.
    fn due(&mut self, names: impl Iterator<Item = u64>) -> Vec<u64> {
        if !self.primed {
            self.primed = true;
            self.dirty.clear();
            self.volatile.clear();
            let mut due: Vec<u64> = names.map(|n| n >> LIVE_CHUNK_SHIFT).collect();
            due.dedup();
            // Buckets whose parts are kept but hold no name now go too.
            due.extend(self.chunks.keys().copied());
            due.sort_unstable();
            due.dedup();
            return due;
        }
        // Both sets are already ordered. A pending writer may also have
        // dirtied its bucket since the last list-specific snapshot.
        let dirty = std::mem::take(&mut self.dirty);
        dirty.union(&self.volatile).copied().collect()
    }

    /// Keeps `part`, just made for `bucket`, if it is the same for every
    /// list. The part let go, if any, is pushed to `let_go`; a volatile part
    /// is returned for this call alone.
    fn settle(&mut self, bucket: u64, part: LivePart, let_go: &mut Vec<Arc<LiveChunk>>) -> Option<LivePart> {
        if part.scoped {
            self.volatile.insert(bucket);
            let_go.extend(self.chunks.remove(&bucket));
            return Some(part);
        }
        self.volatile.remove(&bucket);
        let old = if part.offsets.is_empty() {
            self.chunks.remove(&bucket)
        } else {
            let LivePart { table, offsets, holds, .. } = part;
            self.chunks.insert(bucket, Arc::new(LiveChunk { table, offsets, holds: Arc::new(holds) }))
        };
        let_go.extend(old);
        None
    }
}

static LIVE_CHUNKS: Mutex<LiveChunks> = Mutex::new(LiveChunks::new());

fn live_chunks() -> std::sync::MutexGuard<'static, LiveChunks> {
    LIVE_CHUNKS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Marks the bucket of `at` changed (under [`MAP`]'s write lock).
fn mark_live_dirty(at: u64) {
    if !crate::perf_flags::rt_live_chunked() {
        return;
    }
    live_chunks().mark(at);
}

/// Drops the parts evicted by marks. Never under [`MAP`]'s lock (a part can
/// hold the last reference to a lease or a span): called by the functions
/// that marked, once they let the map go.
fn drop_evicted_parts() {
    if !crate::perf_flags::rt_live_chunked() {
        return;
    }
    let old = remove_obsolete_live_chunks(&mut live_chunks());
    drop(old);
}

// Adapted from larp-more-better v0.7.0, GPL-3.0-or-later (862f596).
/// `mark` already unlinks each dirty bucket under MAP. Drain those chunks in
/// O(1) without rescanning dirty keys or consuming the next assembly's work.
/// A full invalidation drains every part in [`LiveChunks::reset`].
fn remove_obsolete_live_chunks(c: &mut LiveChunks) -> Vec<Arc<LiveChunk>> {
    std::mem::take(&mut c.evicted)
}

/// What [`live_with`] reads of some of the map's entries for `list`.
#[derive(Default)]
struct LivePart {
    /// Some entry differs by list ([`Live::list`]).
    scoped: bool,
    table: Vec<u64>,
    offsets: Vec<u32>,
    holds: Holds,
    /// Rows reserved for a foreign first build. Only in list-scoped parts.
    pending: Vec<PendingRow>,
    #[cfg(feature = "diagnostics")]
    foreign_pending: Vec<u64>,
}

/// A row of a [`Live`] reserved for another recording's pending bottom level: the row, and
/// that generation's build and allocation ([`row_stands`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingRow {
    row: usize,
    build: u64,
    allocation: u64,
}

impl LivePart {
    /// The bottom levels of `entries` as `list` sees them.
    fn collect<'a>(entries: impl Iterator<Item = (&'a u64, &'a Versions)>, list: u64, cap: usize) -> LivePart {
        let mut part = LivePart {
            table: Vec::with_capacity(cap * 2),
            offsets: Vec::with_capacity(cap),
            holds: Holds { buffers: Vec::with_capacity(32), ranges: Vec::with_capacity(cap), ..Holds::default() },
            ..LivePart::default()
        };
        let mut seen_bufs = opt::LiveBuffers::default();
        // Single pass directly into output vectors, deduplicating slab
        // ID3D12Resources by raw COM pointer BEFORE cloning (avoids thousands
        // of redundant COM AddRef/Release + Arc refcount bounces per BLAS update).
        for (&a, versions) in entries {
            if !part.scoped && !versions.pending.is_empty() {
                let submitted = versions.submitted.as_ref().and_then(|g| bottom(g));
                part.scoped = versions.pending.iter().any(|g| bottom(g) != submitted);
            }
            let s = match versions.for_list(list) {
                Some(g) if !g.top => g,
                Some(_) => continue,
                None => {
                    let Some(g) = versions.pending.last().filter(|g| !g.top) else { continue };
                    #[cfg(feature = "diagnostics")]
                    part.foreign_pending.push(a);
                    // Reserve the sorted row and pin its exact resources like
                    // every other row. Never predict the active set of a refit.
                    if tl_refit_every().is_some() {
                        continue;
                    }
                    debug_assert!(part.scoped && g.list != list);
                    part.pending.push(PendingRow { row: part.offsets.len(), build: g.build, allocation: g.allocation });
                    g
                }
            };
            part.table.push(a);
            part.table.push(s.gpu);
            part.offsets.push(s.range.as_ref().map_or(NONE, |r| r.at as u32));
            let h = &mut part.holds;
            if seen_bufs.first(s.resource.as_raw() as usize) {
                h.buffers.push(s.resource.clone());
            }
            if let Some(r) = &s.range {
                h.ranges.push(r.clone());
            }
            // Leases (prebuilt levels) and spans (reserved blocks) are each a
            // part of the levels: grown as found, not sized for every entry.
            if let Some(l) = &s.lease {
                h.leases.push(l.clone());
            }
            if let Some(sp) = &s.span {
                h.spans.push(sp.clone());
            }
        }
        part
    }
}

/// [`live_with`]'s read of the map in kept 4 MiB parts: only the buckets
/// changed since (and those that differ by list) are read. Parts replaced go
/// to `let_go`, to be dropped with no lock held.
fn live_chunked(m: &Structures, list: u64, let_go: &mut Vec<Arc<LiveChunk>>) -> LivePart {
    live_chunked_in(&mut live_chunks(), m, let_go, |entries| LivePart::collect(entries, list, 0))
}

/// [`live_chunked`] over the memo `c` and any map, each bucket's entries read
/// by `collect`.
fn live_chunked_in<T>(
    c: &mut LiveChunks,
    m: &BTreeMap<u64, T>,
    let_go: &mut Vec<Arc<LiveChunk>>,
    mut collect: impl FnMut(std::collections::btree_map::Range<'_, u64, T>) -> LivePart,
) -> LivePart {
    let_go.append(&mut c.evicted);
    let due = c.due(m.keys().copied());
    let mut fresh: Vec<(u64, LivePart)> = Vec::new();
    for bucket in due {
        let lo = bucket << LIVE_CHUNK_SHIFT;
        let entries = match bucket.checked_add(1).and_then(|b| b.checked_mul(1 << LIVE_CHUNK_SHIFT)) {
            Some(hi) => m.range(lo..hi),
            None => m.range(lo..),
        };
        if let Some(part) = c.settle(bucket, collect(entries), let_go) {
            fresh.push((bucket, part));
        }
    }
    assemble_parts(&c.chunks, fresh)
}

/// The kept parts and this call's volatile ones (`fresh`, in bucket order, in
/// no bucket of `kept`), concatenated in bucket order: the table sorted by
/// name as each part is.
fn assemble_parts(kept: &BTreeMap<u64, Arc<LiveChunk>>, fresh: Vec<(u64, LivePart)>) -> LivePart {
    let words: usize = kept.values().map(|k| k.offsets.len()).sum::<usize>()
        + fresh.iter().map(|(_, p)| p.offsets.len()).sum::<usize>();
    let mut out = LivePart {
        scoped: !fresh.is_empty(),
        table: Vec::with_capacity(words * 2),
        offsets: Vec::with_capacity(words),
        holds: Holds { chunks: Vec::with_capacity(kept.len() + fresh.len()), ..Holds::default() },
        ..LivePart::default()
    };
    let mut fresh = fresh.into_iter().peekable();
    for (&bucket, chunk) in kept {
        while let Some((_, part)) = fresh.next_if(|(b, _)| *b < bucket) {
            out.append_part(part);
        }
        out.table.extend_from_slice(&chunk.table);
        out.offsets.extend_from_slice(&chunk.offsets);
        out.holds.chunks.push(chunk.holds.clone());
    }
    for (_, part) in fresh {
        out.append_part(part);
    }
    out
}

impl LivePart {
    fn append_part(&mut self, part: LivePart) {
        let base = self.offsets.len();
        self.pending.extend(part.pending.into_iter().map(|p| PendingRow { row: base + p.row, ..p }));
        self.table.extend_from_slice(&part.table);
        self.offsets.extend_from_slice(&part.offsets);
        #[cfg(feature = "diagnostics")]
        self.foreign_pending.extend_from_slice(&part.foreign_pending);
        self.holds.chunks.push(Arc::new(part.holds));
    }
}

/// What the instance pass reads of a bottom level, with the chunks of its span (what a top
/// level built over it holds of its memory); `None` for a top level.
#[allow(clippy::type_complexity)]
fn bottom(s: &Structure) -> Option<(u64, usize, usize, Option<(u64, u32, u32)>)> {
    use windows::core::Interface;
    (!s.top).then(|| {
        (
            s.gpu,
            s.resource.as_raw() as usize,
            s.range.as_ref().map_or(0, |r| Arc::as_ptr(r) as usize),
            s.span.as_ref().map(|p| p.chunks()),
        )
    })
}

/// MAP precedes HEAP_SLOTS and COPY_ACCESS. Never call a command list,
/// retire, release a lease or remake a descriptor under these locks.
struct Displaced {
    versions: Versions,
    _shown: Vec<Shown>,
}

fn gone(m: &mut Structures, at: u64) -> Option<Displaced> {
    let versions = m.remove(&at)?;
    Some(displace(&mut m.uncompacted, at, versions))
}

/// Detach the whole interval in one ordered walk. Keep the index and the
/// visibility changes atomic with removal. Drop the owners after MAP.
fn gone_range(from: u64, last: u64) -> Vec<(u64, Displaced)> {
    let mut guard = map();
    let Some(Structures { by_name, uncompacted, .. }) = guard.as_mut() else { return Vec::new() };
    by_name.extract_if(from..=last, |_, _| true)
        .map(|(at, versions)| (at, displace(uncompacted, at, versions)))
        .collect()
}

fn displace(names: &mut BTreeSet<u64>, at: u64, versions: Versions) -> Displaced {
    change_uncompacted(names, at, versions.submitted.as_deref(), None);
    if versions.readers().any(|g| !g.top) {
        bottoms_changed(at);
        ENDED_BOTTOMS.fetch_add(1, Ordering::Release);
    }
    let mut shown = Vec::new();
    if versions.submitted.as_ref().is_some_and(|g| g.top) {
        unshow(at, &mut shown);
    }
    Displaced { versions, _shown: shown }
}

fn unshow(at: u64, shown: &mut Vec<Shown>) {
    if let Some(s) = heap_slots_mut().as_mut() {
        if let Some(old) = s.built.remove(&at) {
            shown.push(old);
        }
        for (title, now) in s.by_handle.values_mut() {
            if *title == at
                && let Some(old) = now.take()
            {
                shown.push(old);
            }
        }
    }
}

fn current(at: u64) -> Option<Arc<Generation>> {
    map_read().as_ref()?.get(&at)?.latest().cloned()
}

/// The generation `list` may build on at `at` ([`Versions::for_list`]: its own newest pending
/// writer, else the submitted one) and the map's newest build id there ([`Versions::latest`],
/// what [`still_previous`] checks a build against), under one read lock.
///
/// A refit takes its source from the first only: another list's pending writer may never run,
/// or run after this one, so updating from it reads a structure not built yet. With no
/// list-visible source the refit becomes a full build ([`resolved_build_flags`]).
/// Adapted from NEAT v0.2.0 (clemthohere/NEAT-Xbox-compatibility-layer), GPL-3.0-or-later.
fn current_for_list(at: u64, list: u64) -> (Option<Arc<Generation>>, Option<u64>) {
    let guard = map_read();
    let Some(v) = guard.as_ref().and_then(|m| m.get(&at)) else {
        return (None, None);
    };
    (v.for_list(list).cloned(), v.latest().map(|g| g.build))
}

/// A placement or copy can fail after consulting the title or driver.
/// Only invalidate the allocation we sized against, never a concurrent replacement.
#[track_caller]
fn discard_previous(at: u64, previous: Option<&Arc<Generation>>) {
    let line = std::panic::Location::caller().line();
    crate::rtmiss::note(at, "a build given up; line", line.into());
    let Some(previous) = previous else { return };
    let old = {
        let mut guard = map();
        let Some(m) = guard.as_mut() else { return };
        if m.get(&at).is_none_or(|s| s.build != previous.build) {
            return;
        }
        gone(m, at)
    };
    drop_evicted_parts();
    ended(at, old);
}

#[track_caller]
fn discard(at: u64) {
    crate::rtmiss::note(at, "let go; line", std::panic::Location::caller().line().into());
    let old = map().as_mut().and_then(|m| gone(m, at));
    drop_evicted_parts();
    ended(at, old);
}

/// A batch is captured by a list's submission step, not by MAP. Clearing
/// an unsubmitted list drops the step and rolls back only its own builds.
/// The same batch keeps every writer and its input alive up to list reset.
#[derive(Default)]
struct Recordings {
    writes: Vec<(u64, Arc<Generation>)>,
    prior: Vec<Arc<Generation>>,
    transient: Option<CountedBytes>,
    submitted: std::sync::atomic::AtomicBool,
}

impl Recordings {
    /// The recording's [`Generation::kind`], for the list's claim ([`ListAccess::recorded`]).
    fn put(&mut self, m: &mut Structures, at: u64, list: u64, data: Structure) -> u64 {
        let old = m.get(&at);
        // A pending first build's identity can change without moving its
        // backing. Refresh even list-scoped cached rows in that case (#3699).
        let changed = (!data.top && old.is_none_or(|s| s.submitted.is_none()))
            || old.and_then(|s| s.for_list(list)).and_then(|g| bottom(g)) != bottom(&data);
        let replacement = old.is_some_and(|s| {
            s.top != data.top
                || s.gpu != data.gpu
                || s.resource != data.resource
                || s.lease.as_ref().map(Arc::as_ptr) != data.lease.as_ref().map(Arc::as_ptr)
        });
        let alike = !replacement && old.is_some_and(|s| s.alike(&data));
        if let Some(s) = old {
            self.prior.extend(s.readers().cloned());
        }
        let g = m.entry(at).or_insert_with(Versions::new).record_alike(data, replacement, alike, list);
        let kind = g.kind;
        crate::rtmiss::note(at, if replacement { "recorded anew on list" } else { "recorded on list" }, list);
        self.writes.push((at, g));
        if changed {
            bottoms_changed(at);
        }
        #[cfg(feature = "diagnostics")]
        with(&ENDED, |e| e.remove(&at));
        kind
    }

    fn attach(self, list: &HostList) {
        list.defer_host(move || self.submit());
    }

    fn submit(&self) {
        let replay = self.submitted.swap(true, Ordering::Relaxed);
        let mut old = Vec::with_capacity(self.writes.len());
        let mut shown = Vec::new();
        let mut remakes = Vec::new();
        {
            let mut guard = map();
            let Some(m) = guard.as_mut() else { return };
            for (dest, g) in &self.writes {
                let Some(s) = m.get_mut(dest) else {
                    crate::rtmiss::note(*dest, "submitted, but let go before; list", g.list);
                    continue;
                };
                // Submission changes the default for foreign lists and may also
                // remove pending writers from superseded allocations.
                let changed = s.submitted.as_ref().and_then(|p| bottom(p)) != bottom(g)
                    || s.pending.iter().any(|p| p.allocation < g.allocation && bottom(p) != bottom(g));
                let Some((submission, previous)) = s.submit(g, replay) else {
                    crate::rtmiss::note(*dest, "submitted, but not pending; list", g.list);
                    continue;
                };
                crate::rtmiss::note(*dest, "submitted from list", g.list);
                change_uncompacted(&mut m.uncompacted, *dest, previous.as_deref(), Some(g));
                if previous.as_ref().is_some_and(|p| p.top && p.allocation != g.allocation) {
                    unshow(*dest, &mut shown);
                }
                if !g.top && previous.as_ref().is_none_or(|p| p.top) {
                    m.arrivals.note(BOTTOMS.load(Ordering::Relaxed) + 1, *dest, g.allocation);
                }
                old.extend(previous);
                if changed {
                    bottoms_changed(*dest);
                }
                if g.top {
                    remakes.push(Remake { dest: *dest, generation: g.clone(), submission });
                }
            }
        }
        drop_evicted_parts();
        // STARTED includes this submission. Retiring here covers readers
        // submitted after recording and before this writer actually ran.
        if !old.is_empty() || !shown.is_empty() {
            crate::host::retire((old, shown));
        }
        if !remakes.is_empty() {
            H[H_RETIRED].fetch_add(remakes.len() as u64, Ordering::Relaxed);
            crate::host::retire(remakes);
        }
    }
}

impl Drop for Recordings {
    fn drop(&mut self) {
        if !self.submitted.load(Ordering::Relaxed) && !self.writes.is_empty() {
            {
                let mut guard = map();
                let Some(m) = guard.as_mut() else { return };
                for (at, g) in self.writes.iter().rev() {
                    let Some(s) = m.get_mut(at) else { continue };
                    let before = s.for_list(g.list).and_then(|p| bottom(p));
                    // self.writes still owns the removed generation.
                    if s.take_pending(g).is_none() {
                        continue;
                    }
                    crate::rtmiss::note(*at, "recording dropped unsubmitted; list", g.list);
                    if s.latest().is_none() {
                        m.remove(at);
                        if before.is_some() {
                            ENDED_BOTTOMS.fetch_add(1, Ordering::Release);
                        }
                    }
                    if (!g.top && m.get(at).is_none_or(|v| v.submitted.is_none()))
                        || before != m.get(at).and_then(|v| v.for_list(g.list)).and_then(|p| bottom(p))
                    {
                        bottoms_changed(*at);
                    }
                }
            }
            drop_evicted_parts();
        }
    }
}

/// Byte layout of the packed GPU buffer holding a [`Live`] snapshot's `(table, offsets)`
/// arrays: `(offsets_byte_offset, total_buffer_bytes)` (#1444).
fn live_table_layout(table_words: usize, offset_words: usize) -> (u64, u64) {
    let table_bytes = (table_words as u64 * 8).max(16);
    let offsets_at = table_bytes.next_multiple_of(256);
    let offsets_bytes = (offset_words as u64 * 4).max(16);
    let total = (offsets_at + offsets_bytes).next_multiple_of(256);
    (offsets_at, total)
}

/// Minimum size of a bump-suballocated GPU slab holding [`LiveGpu`] snapshots (2 MiB).
const LIVE_SLAB_MIN: u64 = 2 << 20;

/// Append-only CPU-visible GPU slab for [`Live`] table/offset snapshots (#1444).
/// Placed in CPU-visible VRAM (`card_mapped_buffer`) when available so `INSTANCES`
/// binary-searches `table` in VRAM instead of across PCIe, with upload-buffer fallback.
struct LiveSlab {
    resource: Option<ID3D12Resource>,
    data: *mut u8,
    gpu: u64,
    cap: u64,
    bytes: Option<CountedBytes>,
}
// SAFETY: D3D12 resources are free-threaded; each caller writes only its own disjoint slice.
unsafe impl Send for LiveSlab {}
// SAFETY: as above.
unsafe impl Sync for LiveSlab {}

impl Drop for LiveSlab {
    fn drop(&mut self) {
        if let Some(resource) = self.resource.take() {
            let spare = SpareLive { resource, data: self.data as usize, gpu: self.gpu };
            crate::host::retire(RestingLive { slab: Some(spare), cap: self.cap, bytes: self.bytes.take() });
        }
    }
}

/// A slab of [`LIVE_SLAB_MIN`] bytes no snapshot uses and no submission reads.
struct SpareLive {
    resource: ID3D12Resource,
    data: usize,
    gpu: u64,
}

/// Spare slabs kept, for the next snapshots: the tables of a drive fill one
/// every few frames, and a buffer made for each stops the threads that ask
/// the driver for memory at the same time.
static SPARE_LIVE: Mutex<Vec<SpareLive>> = Mutex::new(Vec::new());
const SPARE_LIVE_MOST: usize = 8;

/// A slab the submissions sent so far may still read (`crate::host::retire`
/// drops it once they ran): spare from then on.
struct RestingLive {
    slab: Option<SpareLive>,
    cap: u64,
    bytes: Option<CountedBytes>,
}

impl Drop for RestingLive {
    fn drop(&mut self) {
        drop(self.bytes.take());
        let Some(slab) = self.slab.take().filter(|_| self.cap == LIVE_SLAB_MIN) else { return };
        let mut spare = SPARE_LIVE.lock().unwrap_or_else(|e| e.into_inner());
        if spare.len() < SPARE_LIVE_MOST {
            spare.push(slab);
        }
    }
}

struct LiveSlabCursor {
    slab: Arc<LiveSlab>,
    used: u64,
}

static LIVE_SLAB: Mutex<Option<LiveSlabCursor>> = Mutex::new(None);

/// GPU-side slice of a [`Live`] snapshot's `table` and `offsets` arrays inside a [`LiveSlab`].
struct LiveGpu {
    slab: Arc<LiveSlab>,
    table_gpu: u64,
    offsets_gpu: u64,
    group_mask: u32,
}

fn upload_live_tables(table: &[u64], offsets: &[u32]) -> Option<LiveGpu> {
    if !crate::perf_flags::rt_live_cache() {
        // Keep the scoped CPU snapshots and use per-list scratch for the GPU.
        return None;
    }
    // Put the optional lookup directly after the offsets. The per-list
    // fallback has no index and always uses the sorted table.
    let index = instance_index::build(table);
    let (offsets_at, total) = live_table_layout(table.len(), offsets.len() + index.len());
    let existing = {
        let mut cur = LIVE_SLAB.lock().unwrap_or_else(|e| e.into_inner());
        cur.as_mut().and_then(|c| {
            let end = c.used.checked_add(total)?;
            if end <= c.slab.cap {
                let at = c.used;
                c.used = end;
                Some((c.slab.clone(), at))
            } else {
                None
            }
        })
    };
    let (slab, slice_at) = match existing {
        Some(pair) => pair,
        None => {
            let host = host()?;
            let cap = total.max(LIVE_SLAB_MIN);
            let spare = (cap == LIVE_SLAB_MIN)
                .then(|| SPARE_LIVE.lock().unwrap_or_else(|e| e.into_inner()).pop())
                .flatten();
            let (resource, data, gpu) = match spare {
                Some(s) => (s.resource, s.data as *mut u8, s.gpu),
                None => {
                    let (resource, data) = host
                        .card_mapped_buffer(crate::hostmem::Pool::RayTracing, cap)
                        .or_else(|| host.upload_buffer(crate::hostmem::Pool::RayTracing, cap))?;
                    crate::host::name(&resource, || "host ray tracing: live bottom-level table slab".into());
                    // SAFETY: a live buffer.
                    let gpu = unsafe { resource.GetGPUVirtualAddress() };
                    (resource, data, gpu)
                }
            };
            let bytes = Some(CountedBytes::new(&LIVE_TABLES, cap));
            let slab = Arc::new(LiveSlab { resource: Some(resource), data, gpu, cap, bytes });
            let old = {
                let mut cur = LIVE_SLAB.lock().unwrap_or_else(|e| e.into_inner());
                cur.replace(LiveSlabCursor { slab: slab.clone(), used: total })
            };
            drop(old);
            (slab, 0)
        }
    };
    // SAFETY: `[slice_at, slice_at + total)` is exclusively carved inside `slab.data`.
    unsafe {
        let base_ptr = slab.data.add(slice_at as usize);
        if table.is_empty() {
            std::ptr::write_bytes(base_ptr, 0, 16);
        } else {
            std::ptr::copy_nonoverlapping(table.as_ptr().cast::<u8>(), base_ptr, table.len() * 8);
        }
        let offsets_ptr = base_ptr.add(offsets_at as usize);
        if offsets.is_empty() {
            std::ptr::write_bytes(offsets_ptr, 0, 16);
        } else {
            std::ptr::copy_nonoverlapping(offsets.as_ptr().cast::<u8>(), offsets_ptr, offsets.len() * 4);
            std::ptr::copy_nonoverlapping(index.as_ptr().cast::<u8>(), offsets_ptr.add(offsets.len() * 4), index.len() * 4);
        }
    }
    // A different recording thread can immediately consume this WC upload.
    #[cfg(target_arch = "x86_64")]
    unsafe { std::arch::x86_64::_mm_sfence() };
    let base_gpu = slab.gpu + slice_at;
    Some(LiveGpu {
        slab, table_gpu: base_gpu, offsets_gpu: base_gpu + offsets_at,
        group_mask: instance_index::group_mask(&index),
    })
}

/// The bottom levels alive, as a top level's instance pass reads them: the table of (name,
/// card address) in the order of the names (the two equal for a structure the title
/// allocates; the pass puts a prebuilt one's card address in place of its title address),
/// beside each entry the pool offset of its copy, a cached GPU buffer holding both arrays,
/// what a top level built from the table holds ([`Holds`]), and the copies' ranges.
struct Live {
    epoch: u64,
    /// Shared across recordings only if pending writers cannot change any entry.
    list: Option<u64>,
    table: Vec<u64>,
    offsets: Vec<u32>,
    // An unsubmitted BLAS in another recording may still be cancelled.
    // Diagnose these omissions against the snapshot, never a later MAP.
    #[cfg(feature = "diagnostics")]
    foreign_pending: Vec<u64>,
    entries: u32,
    pending: Vec<PendingRow>,
    resolved: std::sync::Once,
    gpu: Option<LiveGpu>,
    holds: Arc<Holds>,
    ranges: Arc<Vec<Arc<Range>>>,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Live {}
// SAFETY: as above.
unsafe impl Sync for Live {}

/// [`Live`]s made, for the report.
static TABLES: AtomicU64 = AtomicU64::new(0);

/// Scoped [`Live`]s kept at once: one per list recording top levels while
/// bottom-level builds are pending, so concurrent lists do not evict each other.
const LIVE_SCOPED: usize = 4;

/// The [`Live`]s made at one count of [`BOTTOMS`]: the one every list may
/// use, and those scoped to one list ([`Live::list`]). Entries of an older
/// count leave the cache on replacement or in [`trim_live_tables`].
struct LiveCache<T> {
    at: u64,
    shared: Option<Arc<T>>,
    scoped: [Option<(u64, Arc<T>)>; LIVE_SCOPED],
    /// The scoped entry to replace next when all are taken.
    next: usize,
}

impl<T> LiveCache<T> {
    const fn new() -> Self {
        Self { at: 0, shared: None, scoped: [const { None }; LIVE_SCOPED], next: 0 }
    }

    /// Detach obsolete shared and list-scoped tables together. Keep the
    /// generation floor so a late upload cannot repopulate the stale cache.
    fn take_before(&mut self, cutoff: u64, current: u64) -> Option<Self> {
        if self.at >= cutoff || (self.shared.is_none() && self.scoped.iter().all(Option::is_none)) {
            return None;
        }
        Some(std::mem::replace(self, Self { at: current, ..Self::new() }))
    }

    /// The entry made at `at` that `list` may use.
    fn get(&self, at: u64, list: u64) -> Option<Arc<T>> {
        if self.at != at {
            return None;
        }
        if let Some(shared) = &self.shared {
            return Some(shared.clone());
        }
        self.scoped.iter().flatten().find(|(id, _)| *id == list).map(|(_, live)| live.clone())
    }

    /// Keeps `live`, made at `at` (scoped to `scope`, if any). What it lets go
    /// of is returned, to be dropped with no lock held.
    fn put(&mut self, at: u64, scope: Option<u64>, live: Arc<T>) -> Vec<Arc<T>> {
        let mut old = Vec::new();
        if self.at != at {
            if at < self.at {
                // Made from an older map than one kept: not kept.
                return old;
            }
            self.at = at;
            old.extend(self.shared.take());
            old.extend(self.scoped.iter_mut().filter_map(|e| e.take().map(|(_, l)| l)));
            self.next = 0;
        }
        match scope {
            None => old.extend(self.shared.replace(live)),
            Some(list) => {
                let i = self.scoped.iter().position(|e| e.as_ref().is_some_and(|(id, _)| *id == list))
                    .or_else(|| self.scoped.iter().position(Option::is_none))
                    .unwrap_or_else(|| {
                        let i = self.next;
                        self.next = (i + 1) % LIVE_SCOPED;
                        i
                    });
                old.extend(self.scoped[i].replace((list, live)).map(|(_, l)| l));
            }
        }
        old
    }
}

/// The [`Live`]s made last and the count of [`BOTTOMS`] they were made at.
static LIVE: std::sync::RwLock<LiveCache<Live>> = std::sync::RwLock::new(LiveCache::new());

// VODKA v0.7.7 #2892 (658fe2e), GPL-3.0-or-later.
/// A change of bottom levels can be followed by a long gap with no top-level
/// builds. No list can reuse the old tables then, but the cache still holds
/// their position ranges, slab leases and sparse spans. Retire them only if
/// already obsolete at the previous sweep, letting normal rebuilds evict them.
fn take_stale_tables<T>(
    cache: &std::sync::RwLock<LiveCache<T>>,
    current: u64,
    previous: &AtomicU64,
) -> Option<LiveCache<T>> {
    let cutoff = previous.swap(current, Ordering::Relaxed).min(current);
    // Skip a busy cache. In particular a rebuild can be uploading a table.
    cache.try_write().ok()?.take_before(cutoff, current)
}

// Adapted from larp-more-better v0.7.0, GPL-3.0-or-later (862f596).
/// A BLAS removal need not be followed by a TLAS build. Retire the old
/// snapshots on the first sweep, preserving clean chunks and reader holds.
/// Follow live_with's lock order and retry a busy cache on the next sweep.
fn prune_obsolete_live() {
    static PRUNED: AtomicU64 = AtomicU64::new(0);
    if ENDED_BOTTOMS.load(Ordering::Acquire) == PRUNED.load(Ordering::Relaxed) {
        return;
    }
    let (old, parts) = {
        let Ok(mut live) = LIVE.try_write() else { return };
        let Ok(_map) = MAP.try_read() else { return };
        let Ok(mut chunks) = LIVE_CHUNKS.try_lock() else { return };
        let ended = ENDED_BOTTOMS.load(Ordering::Acquire);
        let current = BOTTOMS.load(Ordering::Acquire);
        let old = live.take_before(current, current);
        let parts = remove_obsolete_live_chunks(&mut chunks);
        PRUNED.store(ended, Ordering::Relaxed);
        (old, parts)
    };
    if old.is_some() || !parts.is_empty() {
        crate::host::retire((old, parts));
    }
}

/// Diagnostics (`crate::rtmiss`): what the map and the table made last hold at `name`.
fn missed_state(name: u64) -> String {
    let guard = map_read();
    let Some(m) = guard.as_ref() else { return "no map".into() };
    let held = match m.get(&name) {
        None => {
            let near = m.range(..name).next_back().map(|(at, v)| (name - at, v.size));
            format!("not in the map (the one before it is (bytes before, size) {near:?})")
        }
        Some(v) => format!(
            "in the map, top {}, submitted {:?}, pending {:?} (list, build)",
            v.top,
            v.submitted.as_ref().map(|g| (g.list, g.build)),
            v.pending.iter().map(|g| (g.list, g.build)).collect::<Vec<_>>(),
        ),
    };
    drop(guard);
    let live = live(0);
    let shown = live.table.as_chunks::<2>().0.binary_search_by_key(&name, |row| row[0]).is_ok();
    format!("{held}, {} the table made now", if shown { "in" } else { "NOT in" })
}

/// Once per host sweep. Retire outside the cache lock. Recordings and
/// standing top levels keep their own references to the resources they use.
pub(crate) fn trim_live_tables() {
    static PREVIOUS: AtomicU64 = AtomicU64::new(0);
    prune_obsolete_live();
    if let Some(old) = take_stale_tables(&LIVE, BOTTOMS.load(Ordering::Acquire), &PREVIOUS) {
        // The kept parts of the tables hold the same ranges, leases and
        // spans: they go with them (made again at the next use). Skip a
        // busy memo, as a busy cache.
        let parts = LIVE_CHUNKS.try_lock().ok().map(|mut c| c.reset());
        crate::host::retire((old, parts));
    }
    drop_evicted_parts();
    // Age the transient pools here too: they otherwise age only when a build
    // asks for a buffer, so a burst's buffers stayed pinned through a quiet
    // stretch after it (a dusk or night change of the streamed set).
    trim_transients();
    // Spare slabs and idle transient buffers are kept for the next burst
    // only while the card has room for them.
    if card_memory_tight() {
        trim_spare_slabs();
    } else {
        let stale = slabs().take_stale(crate::frame::current());
        retire_spares(stale, Vec::new());
    }
}

/// The bottom levels alive now ([`Live`]): one made while no bottom level changed since that
/// `list` may use, else made here (the map is locked for the reading of its entries only).
fn live(list: u64) -> Arc<Live> {
    live_with(list, &LIVE, upload_live_tables)
}

fn live_with(
    list: u64,
    cache: &std::sync::RwLock<LiveCache<Live>>,
    upload: impl FnOnce(&[u64], &[u32]) -> Option<LiveGpu>,
) -> Arc<Live> {
    let current = BOTTOMS.load(Ordering::Acquire);
    if let Some(live) = cache.read().unwrap_or_else(|e| e.into_inner()).get(current, list) {
        return live;
    }
    // Parts of LIVE_CHUNKS replaced, dropped with no lock held.
    let mut let_go: Vec<Arc<LiveChunk>> = Vec::new();
    let (at, mut part) = {
        let kept = cache.read().unwrap_or_else(|e| e.into_inner());
        let m = map_read();
        let at = BOTTOMS.load(Ordering::Acquire);
        if let Some(live) = kept.get(at, list) {
            return live;
        }
        let chunked = crate::perf_flags::rt_live_chunked();
        let part = match m.as_ref() {
            Some(m) if chunked => live_chunked(m, list, &mut let_go),
            Some(m) => LivePart::collect(m.iter(), list, m.len()),
            None => {
                if chunked {
                    let_go.extend(live_chunks().reset());
                }
                LivePart::default()
            }
        };
        (at, part)
    };
    let LivePart { scoped, ref table, ref offsets, .. } = part;
    let entries = (table.len() / 2) as u32;
    let gpu = upload(table, offsets);
    #[cfg(not(feature = "diagnostics"))]
    if gpu.is_some() && part.pending.is_empty() && tl_refit_every().is_none() && !crate::submitahead::on() {
        part.table = Vec::new();
        part.offsets = Vec::new();
    }
    // The flat read's copies of positions are the Live's own; a chunked
    // read holds them in its parts' holds.
    let ranges = std::mem::take(&mut part.holds.ranges);
    let live = Arc::new(Live {
        epoch: at,
        list: scoped.then_some(list),
        #[cfg(feature = "diagnostics")]
        foreign_pending: part.foreign_pending,
        table: part.table,
        offsets: part.offsets,
        entries,
        pending: part.pending,
        resolved: std::sync::Once::new(),
        gpu,
        ranges: Arc::new(ranges),
        holds: Arc::new(part.holds),
    });
    TABLES.fetch_add(1, Ordering::Relaxed);
    // Building the index, allocating a mapped slab and copying to it can
    // run concurrently with readers. If another worker won, use its
    // snapshot. put rejects an older epoch after a concurrent publication.
    let mut kept = cache.write().unwrap_or_else(|e| e.into_inner());
    if let Some(winner) = kept.get(at, list) {
        drop(kept);
        return winner;
    }
    let old = kept.put(at, live.list, live.clone());
    drop(kept);
    drop(old);
    drop(let_go);
    live
}

/// The instances in a build call can use one immutable upload until the
/// BLAS map changes. Keep the snapshot alive so its identity cannot be
/// reused for a different table.
fn instance_table<T, U: Clone>(
    cached: &mut Option<(Arc<T>, U)>,
    snapshot: &Arc<T>,
    upload: impl FnOnce(&Arc<T>) -> Option<U>,
) -> Option<U> {
    if let Some((old, addresses)) = cached
        && Arc::ptr_eq(old, snapshot)
    {
        return Some(addresses.clone());
    }
    let addresses = upload(snapshot)?;
    *cached = Some((snapshot.clone(), addresses.clone()));
    Some(addresses)
}

// A detached TLAS can finish translation before an earlier list even
// *records* its BLAS. No pending row exists then. Keep the main indexed
// table shared and immutable. Only a miss searches this small, private
// sorted supplement, finalized once in list order before native execution.
const LATE_CAP: usize = 512;

#[derive(Default)]
struct Arrivals(std::collections::VecDeque<(u64, u64, u64)>);

impl Arrivals {
    fn note(&mut self, epoch: u64, name: u64, allocation: u64) {
        if self.0.len() == LATE_CAP {
            self.0.pop_front();
        }
        self.0.push_back((epoch, name, allocation));
    }

    fn absent<'a, T>(
        &self, epoch: u64, table: &[u64], map: &'a BTreeMap<u64, Versions<T>>,
    ) -> Vec<(u64, &'a Arc<Generation<T>>)> {
        let mut rows = Vec::new();
        for &(at, name, allocation) in self.0.iter().rev() {
            if at <= epoch {
                break;
            }
            // A reserved row has its own identity and cancellation rules.
            // Never let a recycled address bypass those via the supplement.
            let i = table.as_chunks::<2>().0.partition_point(|row| row[0] < name);
            if table.get(i * 2) == Some(&name) {
                continue;
            }
            if let Some(g) = map.get(&name).and_then(|v| v.submitted.as_ref())
                && g.allocation == allocation
            {
                rows.push((name, g));
            }
        }
        rows.sort_unstable_by_key(|r| r.0);
        rows.dedup_by_key(|r| r.0);
        rows
    }
}

#[derive(Clone)]
struct InstanceUpload {
    addresses: [u64; 3],
    holds: Arc<Holds>,
}

fn instance_upload(list: &HostList, live: &Arc<Live>) -> Option<InstanceUpload> {
    let [table, offsets] = upload_instance_table(list, live)?;
    // Refits require the exact activity set certified at record time.
    let enabled = crate::submitahead::on() && tl_refit_every().is_none();
    let bytes = if enabled { 4 + 20 * LATE_CAP } else { 4 };
    let (late, data) = list.scratch(bytes as u64)?;
    // SAFETY: a private list scratch allocation. Zero rows until first submit.
    unsafe { data.cast::<u32>().write_unaligned(0) };
    let addresses = [table, offsets, late];
    if !enabled {
        return Some(InstanceUpload { addresses, holds: live.holds.clone() });
    }
    let data = data as usize;
    let live = live.clone();
    let holds = Arc::new(Holds { chunks: vec![live.holds.clone()], ..Holds::default() });
    let owners = holds.clone();
    list.defer_host(move || {
        owners.late.get_or_init(|| {
            if BOTTOMS.load(Ordering::Acquire) == live.epoch {
                return Vec::new();
            }
            let guard = map_read();
            let Some(m) = guard.as_ref() else { return Vec::new() };
            let rows = m.arrivals.absent(live.epoch, &live.table, m);
            let mut keep = Vec::with_capacity(rows.len());
            for (name, g) in rows {
                if g.top {
                    continue;
                }
                let offset = g.range.as_ref().map_or(NONE, |r| r.at as u32);
                // SAFETY: at most LATE_CAP rows, each name, GPU VA and pool
                // offset take 20 bytes after the count. No GPU reader yet.
                unsafe {
                    let p = (data as *mut u8).add(4 + 20 * keep.len());
                    p.cast::<[u64; 2]>().write_unaligned([name, g.gpu]);
                    p.add(16).cast::<u32>().write_unaligned(offset);
                }
                keep.push(g.clone());
            }
            drop(guard);
            if !keep.is_empty() {
                // SAFETY: first dword of this recording's private slice.
                unsafe { (data as *mut u32).write_unaligned(keep.len() as u32) };
                #[cfg(target_arch = "x86_64")]
                unsafe { std::arch::x86_64::_mm_sfence() };
                C[C_LATE_ROWS].fetch_add(keep.len() as u64, Ordering::Relaxed);
            }
            keep
        });
    });
    Some(InstanceUpload { addresses, holds })
}

/// An earlier list in the submission may have committed a first BLAS
/// since recording. Retain exactly those rows (`stands`: the row's name,
/// card address as recorded, pool offset as recorded, and its reservation).
/// Replace an unresolved row
/// with a duplicate of its predecessor (zero at the beginning): this
/// preserves the sort, row indices, offsets and the immutable hash index.
/// A stale index hit still has to pass the full name comparison in INSTANCES.
fn resolve_rows(
    table: &[u64], offsets: &[u32], pending: &[PendingRow],
    mut stands: impl FnMut(u64, u64, u32, &PendingRow) -> bool,
    mut replace: impl FnMut(usize, [u64; 2], u32),
) -> usize {
    let mut unresolved = 0;
    let mut previous = None;
    for p in pending {
        let row = p.row;
        if stands(table[2 * row], table[2 * row + 1], offsets[row], p) {
            continue;
        }
        let before = match previous {
            Some((next, before)) if next == row => before,
            _ => row.checked_sub(1),
        };
        let (pair, offset) = before.map_or(([0, 0], NONE), |i| {
            ([table[2 * i], table[2 * i + 1]], offsets[i])
        });
        replace(row, pair, offset);
        previous = Some((row + 1, before));
        unresolved += 1;
    }
    unresolved
}

/// Whether `submitted`, the generation submitted at a pending row's name when the row's
/// recording is submitted, stands for the row as recorded: the reserved build itself, or
/// one of the same allocation (same buffer, card address, lease) whose bytes are those
/// the row names (`same`: a bottom level at the row's card address with the copy of
/// positions at the row's pool offset, so the range the recording holds).
///
/// With `LARP_SUBMIT_AHEAD` a top level is recorded before the earlier submission that
/// builds a first bottom level has run, so the row reserves the newest pending writer,
/// which can be another recording's later refit in place (submitted after the top level,
/// or never). Requiring that exact build dropped the instance though the bottom level the
/// earlier submission built stands at the same bytes; with the title's calls run on its
/// thread the row saw that build as submitted at recording. A replacement (another
/// allocation, even at a recycled address) never revives a row.
fn row_stands<T>(submitted: &Generation<T>, row: &PendingRow, same: impl FnOnce(&T) -> bool) -> bool {
    submitted.build == row.build || (submitted.allocation == row.allocation && same(&submitted.data))
}

/// Only the recording that owns this scoped snapshot can consume it.
/// Its first submission finishes the upload before native execution. A
/// replay must never rewrite bytes a previous execution might still read.
fn defer_rows(list: &HostList, live: &Arc<Live>, table: usize, offsets: usize) {
    if live.pending.is_empty() {
        return;
    }
    debug_assert_eq!(live.list, Some(list.id()));
    let live = live.clone();
    let local = std::sync::Once::new();
    list.defer_host(move || {
        // Scratch fallback slices are private to each upload, whereas the
        // slab slice may be bound by several batches of this recording.
        let once = if live.gpu.is_some() { &live.resolved } else { &local };
        once.call_once(|| {
            let guard = map_read();
            let missed = resolve_rows(&live.table, &live.offsets, &live.pending, |name, gpu, offset, p| {
                guard.as_ref().and_then(|m| m.get(&name)).and_then(|v| v.submitted.as_ref())
                    .is_some_and(|g| row_stands(g, p, |s| {
                        !s.top && s.gpu == gpu && s.range.as_ref().map_or(NONE, |r| r.at as u32) == offset
                    }))
            }, |row, pair, offset| {
                // SAFETY: these disjoint upload slices are held by the
                // recording and every row is in bounds. No GPU reader yet.
                unsafe {
                    (table as *mut [u64; 2]).add(row).write_unaligned(pair);
                    (offsets as *mut u32).add(row).write_unaligned(offset);
                }
            });
            drop(guard);
            #[cfg(target_arch = "x86_64")]
            unsafe { std::arch::x86_64::_mm_sfence() };
            C[C_LATE_ROWS].fetch_add((live.pending.len() - missed) as u64, Ordering::Relaxed);
            C[C_UNRESOLVED_ROWS].fetch_add(missed as u64, Ordering::Relaxed);
        });
    });
}

fn upload_instance_table(list: &HostList, live: &Arc<Live>) -> Option<[u64; 2]> {
    if let Some(gpu) = &live.gpu
        && let Some(res) = &gpu.slab.resource
    {
        list.keep(res);
        let cpu = |at: u64| gpu.slab.data as usize + (at - gpu.slab.gpu) as usize;
        defer_rows(list, live, cpu(gpu.table_gpu), cpu(gpu.offsets_gpu));
        return Some([gpu.table_gpu, gpu.offsets_gpu]);
    }
    // Fallback when LiveSlab allocation failed: pack into per-list upload scratch.
    let offsets_at = (live.table.len() * size_of::<u64>()).max(16);
    let size = offsets_at + (live.offsets.len() * size_of::<u32>()).max(16);
    let (gpu, data) = list.scratch(size as u64)?;
    // SAFETY: the list holds `size` upload bytes and the two slices fit
    // in disjoint regions of that allocation.
    unsafe {
        std::ptr::copy_nonoverlapping(live.table.as_ptr(), data.cast(), live.table.len());
        std::ptr::copy_nonoverlapping(live.offsets.as_ptr(), data.add(offsets_at).cast(), live.offsets.len());
    }
    defer_rows(list, live, data as usize, data as usize + offsets_at);
    Some([gpu, gpu + offsets_at as u64])
}

/// What a top level holds of the bottom levels alive when it was built ([`Live`]): the buffers
/// they lie in, each once (the arena's [`Block`], the [`Slab`]s), the prebuilt ones'
/// ranges ([`Lease`]) and the spans of the others' bytes in a reserved block ([`Span`]), so
/// that no buffer a top level's instances may name is released, no slab range is another
/// structure's, and no chunk of a bottom level's memory is unmapped, while the top level stands
/// or a list that built or used it is not reset (a top-level build may read its bottom levels).
/// (A range of the arena is the title's to hand out again, by its own order.)
#[derive(Default)]
struct Holds {
    /// Private to a recording. Pins late BLAS resources through TLAS retirement.
    late: OnceLock<Vec<Arc<Generation>>>,
    #[allow(dead_code)]
    buffers: Vec<ID3D12Resource>,
    #[allow(dead_code)]
    leases: Vec<Arc<Lease>>,
    #[allow(dead_code)]
    spans: Vec<Arc<Span>>,
    /// The copies of the positions (a chunked read's; a flat read gives them
    /// to [`Live::ranges`]).
    #[allow(dead_code)]
    ranges: Vec<Arc<Range>>,
    /// A chunked read's parts ([`LiveChunk::holds`]).
    #[allow(dead_code)]
    chunks: Vec<Arc<Holds>>,
}

impl Holds {
    /// Every lease held, the parts' too.
    #[cfg(test)]
    fn all_leases(&self) -> Vec<Arc<Lease>> {
        let mut all = self.leases.clone();
        for c in &self.chunks {
            all.extend(c.all_leases());
        }
        all
    }
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Holds {}
// SAFETY: as above.
unsafe impl Sync for Holds {}

/// Hold one complete generation per recording, including the instance array,
/// position ranges, leases and spans. Never deduplicate by a reusable GPU VA.
fn keep_generation(list: &HostList, g: Arc<Generation>) {
    if list.first(Arc::as_ptr(&g) as usize) {
        list.hold(Box::new(g));
    }
}

/// The recorded binding may run before, between, or after queued rebuilds.
/// Snapshot both the submitted owner and all still-recordable generations.
/// A later writer retires the previous submitted owner behind the GPU fence.
fn readers(title: u64) -> smallvec::SmallVec<[Arc<Generation>; 4]> {
    let guard = map_read();
    let Some(s) = guard.as_ref().and_then(|m| m.get(&title)).filter(|s| s.top) else {
        return smallvec::SmallVec::new();
    };
    let slots = heap_slots();
    let built = slots.as_ref().and_then(|h| h.built.get(&title)).and_then(|shown| shown.generation.as_ref());
    let mut held = smallvec::SmallVec::new();
    readers_into(s, built, &mut held);
    held
}

/// [`readers`] of the top level `s` with `built` (its last published generation in
/// [`HEAP_SLOTS`]), appended to `held`: the newest, every other outstanding one, and `built`
/// if neither is it. The caller holds MAP (read) and then HEAP_SLOTS, in that order.
fn readers_into<T, A: smallvec::Array<Item = Arc<Generation<T>>>>(
    s: &Versions<T>,
    built: Option<&Arc<Generation<T>>>,
    held: &mut smallvec::SmallVec<A>,
) {
    let start = held.len();
    held.push(s.latest().unwrap().clone());
    held.extend(s.readers().filter(|g| g.build != s.build).cloned());
    if let Some(g) = built
        && !held[start..].iter().any(|owner| Arc::ptr_eq(owner, g))
    {
        held.push(g.clone());
    }
}

/// Distinct addresses in a dispatch or build batch. Keep the first 32
/// inline (a frame's views of top levels are few), the rest in a set.
#[derive(Default)]
struct Titles {
    inline: [u64; 32],
    len: usize,
    spill: crate::host::FastSet<u64>,
}

impl Titles {
    fn clear(&mut self) {
        self.len = 0;
        self.spill.clear();
    }

    /// True the first time `title` is inserted.
    fn insert(&mut self, title: u64) -> bool {
        if self.inline[..self.len].contains(&title) {
            return false;
        }
        if self.len < self.inline.len() {
            self.inline[self.len] = title;
            self.len += 1;
            return true;
        }
        self.spill.insert(title)
    }

    fn iter(&self) -> impl Iterator<Item = u64> + '_ {
        self.inline[..self.len].iter().copied().chain(self.spill.iter().copied())
    }
}

/// The record at `at` ends, as the title gives the memory there back (counted: a structure
/// was there, or none was).
fn end_at(at: u64) {
    crate::rtmiss::note(at, "the title freed it", 0);
    let gone = map().as_mut().and_then(|m| gone(m, at));
    end_claims(at);
    C[if gone.is_some() { C_FREED } else { C_FREED_OTHER }].fetch_add(1, Ordering::Relaxed);
    ended(at, gone);
}

/// The structure at `at`, taken out of the map, ends: the heap slots that show it stop, and the
/// diagnostics' records of it. Dropped here, with no lock of this module held: its buffer, and
/// its range of a [`Slab`], live on while a top level or a list holds them.
fn ended(_at: u64, gone: Option<Displaced>) {
    #[cfg(feature = "diagnostics")]
    {
        with(&MADE, |m| m.remove(&_at));
        with(&TOPS, |m| m.remove(&_at));
    }
    if let Some(old) = gone {
        crate::host::retire(old);
    }
}

/// The streaming allocator takes back `[at, at + len)` of its arena (`crate::pager`, a block or
/// a small page's slots, beside `crate::pieces::released`): the structures named in it end, as
/// [`freed`] ends one. On the console a prebuilt structure is bytes of its resource's memory
/// and goes with it; the title frees none. A structure the title
/// allocates is named by a card address, which never lies in streamed memory's range
/// ([`structure_buffer`]), so only prebuilt ones are found here (any other is counted).
///
/// Called under the title's pager lock and the allocator's, from a title thread: this module's
/// locks are taken in MAP -> HEAP_SLOTS order. Retirement and resource drops
/// happen outside both locks. Neither is held when acquiring the pager's locks.
pub(crate) fn released(at: usize, len: usize) {
    if len == 0 {
        return;
    }
    SLOTS.release(at as u64, len as u64);
    if made().is_none() {
        return;
    }
    let from = at as u64;
    let last = from.saturating_add(len as u64 - 1);
    for (name, s) in gone_range(from, last) {
        C[C_ENDED_WITH_MEMORY].fetch_add(1, Ordering::Relaxed);
        crate::rtmiss::note(name, "ended with its streamed memory; bytes", len as u64);
        if s.versions.lease.is_none() {
            C[C_ENDED_UNLEASED].fetch_add(1, Ordering::Relaxed);
        }
        #[cfg(feature = "diagnostics")]
        with(&ENDED, |e| e.insert(name, ()));
        ended(name, Some(s));
    }
}

/// The host GPU address of the top level a structure view names, for a translated query
/// (`draw.rs`): the mapped host structure, or our empty one unless an
/// unbuilt dispatch is skipped ([`drop_unbuilt`]). The structure is kept alive with
/// what it holds until `list` is reset. `None` before [`Ready`] is made: the dispatch is
/// dropped. Counted for the program `hash` (as logs name it), whose structure view `view`
/// (its slot: `sites::view_slot` for a program of the table, the `k` a replacement's
/// declaration gives otherwise) this is.
///
/// Beside it, from the same look-up, the address of that top level's instance array
/// ([`SLOT_INSTANCES`]): for the empty top level, or one with no instances, the pool's start
/// (a top level with no instances has no hit, so it is not read).
pub(crate) fn structure(list: &HostList, title: Option<u64>, hash: &str, view: u32) -> Option<(u64, u64)> {
    #[cfg(feature = "diagnostics")]
    if let (Some(t), Some(k)) = (title, u64::from_str_radix(hash, 16).ok().and_then(larp_shader::emit::sites::program)) {
        with(&BOUND_TOPS, |m| m.insert((k, view), t));
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = view;
    let ready = made();
    let Some(ready) = ready else {
        count(hash, P_DROPPED);
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(
                "host ray tracing: a program translated with ray queries is dispatched before the host side is ready \
                 (no builder call yet, the builder not hooked, or the tier refused): its dispatches are dropped until it is"
            );
        });
        return None;
    };
    list.note_rt_read();
    let pool = ready.copies.gpu;
    if let Some(title) = title {
        let held = readers(title);
        if let Some(s) = held.first() {
            let binding = (s.gpu, pool + s.range.as_ref().map_or(0, |r| r.at));
            for g in held {
                keep_generation(list, g);
            }
            count(hash, P_BOUND_HOST);
            return Some(binding);
        }
    }
    // A top level in the title's structure memory whose first build has not been recorded
    // yet: the dispatch is dropped until it has been, not bound to the empty one (SousaTrashBin
    // 747eec1). With a warm driver cache the title's first builds are recorded before the first
    // dispatches that trace them. With a cold cache (the driver making pipelines as they are
    // first used) the builds are recorded seconds later, and a program that traces the empty
    // top level there never ends: 3592426e3e9142d8 (Primary_GatherVBuffer_WithFar), the first
    // world frames after a driver cache rebuild, device removed 0x887A0006. A view of an
    // address outside that memory still gets the empty one. `LARP_DROP_UNBUILT_RT=0` binds the
    // empty one as before.
    if drop_unbuilt()
        && let Some(t) = title.filter(|&t| t != 0 && in_structure_memory(t))
    {
        count(hash, P_DROPPED);
        dropped_unbuilt(hash, t, "a top level in the title's structure memory not built yet");
        return None;
    }
    list.keep(&ready.empty);
    count(hash, P_BOUND_EMPTY);
    Some((ready.empty_gpu, pool))
}

/// Whether `at` lies in a block of the title's structure memory ([`Block`], named by its card
/// address): a top level the title allocated, built or not.
fn in_structure_memory(at: u64) -> bool {
    let b = blocks();
    b.by_gpu.range(..=at).next_back().is_some_and(|(&gpu, block)| at - gpu < block.width)
}

/// Radeon can hang while tracing a top level that is still waiting
/// for its first build (vodka-rdna 48c2cb4, SousaTrashBin 747eec1).
/// Other adapters retain the existing empty-TLAS fallback by default.
fn drop_unbuilt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| drop_unbuilt_for(
        larp_shader::emit::host_is_amd(),
        std::env::var("LARP_DROP_UNBUILT_RT").ok().as_deref(),
    ))
}

fn drop_unbuilt_for(amd: bool, asked: Option<&str>) -> bool {
    match asked.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("1" | "on" | "true") => true,
        Some("0" | "off" | "false") => false,
        _ => amd,
    }
}

#[test]
fn unbuilt_rt_guard_defaults_to_radeon_only() {
    assert!(drop_unbuilt_for(true, None));
    assert!(!drop_unbuilt_for(false, None));
    assert!(!drop_unbuilt_for(true, Some(" OFF ")));
    assert!(drop_unbuilt_for(false, Some("1")));
    assert!(!drop_unbuilt_for(false, Some("invalid")));
}

/// A dispatch of the program `hash` dropped by [`drop_unbuilt`]'s rule: said once per program.
fn dropped_unbuilt(hash: &str, title: u64, why: &str) {
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.iter().any(|h| h == hash) {
        said.push(hash.to_owned());
        tracing::warn!(
            hash,
            title = format_args!("{title:#x}"),
            why,
            "host ray tracing: a dispatch over structures nothing has built is dropped (LARP_DROP_UNBUILT_RT=0 runs it)"
        );
    }
}

// ---- the prebuilt structures' buffers ----

/// A card under 10 GiB of its own memory (the small-card cutoff of `crate::heaps`), by the
/// adapter's physical size so the slab geometry never changes in a run. Zero (unknown) is
/// not tight. Adapted from VODKA v0.8.0, GPL-3.0-or-later.
fn tight_vram() -> bool {
    static TIGHT: OnceLock<bool> = OnceLock::new();
    *TIGHT.get_or_init(|| host().is_some_and(|h| tight_vram_for(h.adapter_memory())))
}

fn tight_vram_for(dedicated: u64) -> bool {
    dedicated != 0 && dedicated < 10 << 30
}

/// The size of a [`Slab`]. Structures are ranges of it on 256 bytes, so a structure costs its
/// own bytes and not the 64 KiB a buffer of its own is placed on; one slab is one piece of a heap of
/// `crate::heaps` (made and released without the kernel's allocation). Under 10 GiB
/// ([`tight_vram`]) half a fixed tile heap, two to one heap ([`slab_heap_kind`]), so a slab
/// drains and goes back sooner; else a whole one. Adapted from VODKA v0.8.0, GPL-3.0-or-later.
fn slab_size(tight: bool) -> u64 {
    if tight { crate::heaps::FIXED_TILE_HEAP / 2 } else { crate::heaps::FIXED_TILE_HEAP }
}

/// A structure over this many bytes of a `regular` slab has a slab of its own, of its size:
/// one over half a slab would leave the rest of it to smaller ones only (as `crate::pieces`
/// gives a piece over half a large buffer a buffer of its own).
fn slab_own(regular: u64) -> u64 {
    regular / 2
}

/// The heap kind a slab buffer of `size` is placed in: a regular slab, tight ones too, in ray
/// tracing's fixed tile heaps (`LARP_RT_SLAB_HEAPS=0` keeps the ordinary card heaps).
fn slab_heap_kind(size: u64, own: bool) -> Option<crate::heaps::Kind> {
    let regular = !own && size == slab_size(tight_vram());
    crate::heaps::rt_slab_kind(if regular { crate::heaps::FIXED_TILE_HEAP } else { size }, own)
}

// Adapted from larp-more-better v0.7.0, GPL-3.0-or-later (862f596).
const OVERSIZED_SPARE_CAP: usize = 4;
const OVERSIZED_SPARE_BYTES: u64 = 32 << 20;

/// Match the small-card cutoff in heaps. Zero means unknown dedicated memory.
fn oversized_spare_cap_for(dedicated: u64) -> usize {
    if tight_vram_for(dedicated) { 0 } else { OVERSIZED_SPARE_CAP }
}

fn oversized_spare_fits(kept: impl ExactSizeIterator<Item = u64>, count_cap: usize, len: u64) -> bool {
    kept.len() < count_cap && len <= OVERSIZED_SPARE_BYTES.saturating_sub(kept.sum())
}

/// Best-fit index into an oversized spare list for `len` (within 2x capacity to avoid waste).
fn pick_oversized_spare<T>(spares: &[T], len: u64, cap_of: impl Fn(&T) -> u64) -> Option<usize> {
    let max_cap = len.saturating_mul(2);
    spares
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let cap = cap_of(s);
            (cap >= len && cap <= max_cap).then_some((i, cap))
        })
        .min_by_key(|&(_, cap)| cap)
        .map(|(i, _)| i)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SlabPool {
    Staging,
    Compact,
}

/// A buffer of the layer's in the structures' state that prebuilt structures lie in, several to
/// it, each in a range on 256 bytes (D3D12's alignment of a structure's address) ([`Lease`]).
struct Slab {
    resource: ID3D12Resource,
    gpu: u64,
    len: u64,
    free: Runs,
    /// Dedicated slabs never share their unused tail. Only staging slabs
    /// can return to the oversized pool.
    dedicated: Option<SlabPool>,
    /// Keep compact destinations out of the full-size source slabs they
    /// will outlive. An empty shared spare can serve either pool again.
    pool: SlabPool,
    idle_since: u64,
    /// Bytes leased.
    used: u64,
}

/// The slabs by the order they were made in, which is the order a range is looked for in: the
/// oldest fill first, and the newest are the first to empty and go.
struct Slabs {
    by_id: BTreeMap<u64, Slab>,
    next: u64,
    /// Leases alive and their bytes, for the report.
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    leases: u64,
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    leased: u64,
    title: u64,
    /// Emptied shared slabs kept to be leased from again (`LARP_RT_SPARE_SLABS`),
    /// newest last: a streaming burst that frees and then makes prebuilt
    /// structures reuses them instead of making a buffer each.
    spares: Vec<Slab>,
    oversized_spares: Vec<Slab>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Slabs {}

static SLABS: Mutex<Slabs> = Mutex::new(Slabs {
    by_id: BTreeMap::new(),
    next: 0,
    leases: 0,
    leased: 0,
    title: 0,
    spares: Vec::new(),
    oversized_spares: Vec::new(),
});

/// Emptied shared slabs kept at most (`LARP_RT_SPARE_SLABS`, default 4, at
/// most 32, `0` keeps none). Adapted from larp-more-better v0.6.3
/// (GPL-3.0-or-later).
fn spare_slabs() -> usize {
    static MOST: OnceLock<usize> = OnceLock::new();
    *MOST.get_or_init(|| parse_spare_slabs(std::env::var("LARP_RT_SPARE_SLABS").ok().as_deref()))
}

const SPARE_SLABS_DEFAULT: usize = 4;

fn parse_spare_slabs(raw: Option<&str>) -> usize {
    match raw.map(str::trim) {
        Some("off" | "false" | "no") => 0,
        raw => raw.and_then(|v| v.parse::<usize>().ok()).map_or(SPARE_SLABS_DEFAULT, |n| n.min(32)),
    }
}

impl Slabs {
    fn take_stale(&mut self, now: u64) -> Vec<Slab> {
        let stale = |b: &mut Slab| now.saturating_sub(b.idle_since) > TRANSIENT_IDLE_FRAMES;
        let mut out: Vec<_> = self.spares.extract_if(.., stale).collect();
        out.extend(self.oversized_spares.extract_if(.., stale));
        out
    }

    fn take_spare(&mut self, dedicated: Option<SlabPool>, len: u64) -> Option<Slab> {
        match dedicated {
            None => self.spares.pop(),
            Some(SlabPool::Compact) => None,
            Some(SlabPool::Staging) => {
                let i = pick_oversized_spare(&self.oversized_spares, len, |b| b.len)?;
                Some(self.oversized_spares.swap_remove(i))
            }
        }
    }

    /// Keep shared and oversized staging spares separate. An oversized
    /// compacted structure always gets an exact-size dedicated allocation.
    fn keep_spare(&mut self, mut slab: Slab, most: usize) -> Option<Slab> {
        if slab.used != 0 || crate::pager::meets_window(slab.gpu, slab.len) {
            return Some(slab);
        }
        slab.idle_since = crate::frame::current();
        if slab.dedicated.is_none() && self.spares.len() < most {
            self.spares.push(slab);
        } else if slab.dedicated == Some(SlabPool::Staging)
            && oversized_spare_fits(
                self.oversized_spares.iter().map(|b| b.len),
                made().map_or(OVERSIZED_SPARE_CAP, |r| r.oversized_spare_cap).min(most),
                slab.len,
            )
        {
            self.oversized_spares.push(slab);
        } else {
            return Some(slab);
        }
        None
    }

    fn drain_spares(&mut self) -> Vec<Slab> {
        let mut out = std::mem::take(&mut self.spares);
        out.append(&mut self.oversized_spares);
        out
    }

    /// First fit in age order within a lifetime class. Avoid searching
    /// fragmented run maps that lack even the aggregate space.
    fn find_room(&mut self, pool: SlabPool, len: u64) -> Option<(u64, u64)> {
        self.by_id.iter_mut()
            .filter(|(_, b)| b.pool == pool && b.dedicated.is_none() && b.len - b.used >= len)
            .find_map(|(&id, b)| b.free.take(len).map(|at| (id, at)))
    }

    /// Charge a successful reservation while the same guard owns its free list.
    fn charge(&mut self, (id, at): (u64, u64), len: u64, title: bool) -> Lease {
        let b = self.by_id.get_mut(&id).expect("reserved slab");
        b.used += len;
        self.leases += 1;
        self.leased += len;
        if title {
            self.title += len;
        }
        Lease { slab: id, title, at, len, resource: b.resource.clone(), gpu: b.gpu + at }
    }

    /// Drain a short run of warm compaction requests under one lock. Stop
    /// before growth, a dedicated allocation or a spare remap.
    fn compact_run(
        &mut self,
        requests: &[(u64, u64, u64, bool)],
        taken: &mut Vec<(u64, u64, u64, Arc<Lease>)>,
        shared_max: u64,
    ) {
        for &(name, build, size, title) in requests.iter().take(16) {
            let Some(len) = size.max(1).checked_next_multiple_of(256).filter(|&n| n <= shared_max) else { break };
            let Some(room) = self.find_room(SlabPool::Compact, len) else { break };
            taken.push((name, build, size, Arc::new(self.charge(room, len, title))));
        }
    }
}

// Adapted from larp-more-better v0.7.0, GPL-3.0-or-later (862f596).
/// One host retirement tag for the whole batch. These are RT buffers only,
/// never raw render/depth targets. Preserve the host's bounded reaper handoff
/// after the fence, including when a sweep captures this retirement.
fn retire_release_many(buffers: Vec<ID3D12Resource>) {
    struct RetiredBuffers(Vec<ID3D12Resource>);

    impl Drop for RetiredBuffers {
        fn drop(&mut self) {
            if crate::renderopt::release_held() || crate::renderopt::bounded_reap() {
                let items = self.0.drain(..).map(|resource| {
                    // SAFETY: the batch still owns the retiring resource.
                    let desc = unsafe { resource.GetDesc() };
                    crate::renderopt::Reaped::new(resource, &desc)
                }).collect();
                crate::renderopt::reap(items);
            }
        }
    }

    if !buffers.is_empty() {
        crate::host::retire(RetiredBuffers(buffers));
    }
}

fn retire_spares(slabs: Vec<Slab>, mut buffers: Vec<ID3D12Resource>) {
    if !slabs.is_empty() {
        C[C_SLABS_RELEASED].fetch_add(slabs.len() as u64, Ordering::Relaxed);
        buffers.extend(slabs.into_iter().map(|b| b.resource));
    }
    retire_release_many(buffers);
}

/// Retires every spare slab, every idle transient buffer
/// ([`take_transient_uav`]) and every build scratch no recording holds
/// ([`recording_scratch`]) now: the number of buffers let go. For memory
/// pressure (`crate::cardmem` spills); the periodic sweep calls it only while
/// the card's use is near its target ([`trim_live_tables`]).
pub(crate) fn trim_spare_slabs() -> usize {
    let slabs = slabs().drain_spares();
    let (mut transient, bytes) = drain_transient_spares();
    let (scratch, scratch_bytes) = drain_idle_scratch(&SCRATCH_POOL);
    let scratch_count = scratch.len();
    transient.extend(scratch);
    let n = slabs.len() + transient.len();
    if n != 0 {
        tracing::debug!(
            slabs = slabs.len(),
            transient = transient.len() - scratch_count,
            transient_mb = bytes >> 20,
            scratch = scratch_count,
            scratch_mb = scratch_bytes >> 20,
            "host ray tracing: spare slabs, idle transient buffers and idle build scratch let go"
        );
    }
    retire_spares(slabs, transient);
    n
}

/// The card's use is at or past its target less the streaming reserve.
fn card_memory_tight() -> bool {
    crate::cardmem::figures().is_some_and(|f| f.used.saturating_add(f.reserve()) >= f.target())
}

fn slabs() -> std::sync::MutexGuard<'static, Slabs> {
    SLABS.lock().unwrap_or_else(|e| e.into_inner())
}

/// A structure's range of a [`Slab`]: its bytes are free again when its last holder drops it.
/// The holders are the structure and every top level built while the structure was alive
/// ([`Holds`]), with the lists that built or bound such a top level until their reset. So a
/// range is another structure's only once no top level that could name the first stands or is
/// in a list not yet run: when the title takes a resource's memory back relative to the last
/// top level that named its structure was not read in the title, so the layer does not rest on
/// it (the positions' copies are held the same way, [`Range`]).
///
/// A slab whose last range is given back leaves [`SLABS`] and its buffer is let go once the
/// submissions in flight have run (`crate::host::retire`).
struct Lease {
    slab: u64,
    /// A fallback for a title allocation. Keep this classification across compaction.
    title: bool,
    at: u64,
    len: u64,
    resource: ID3D12Resource,
    /// The range's card address.
    gpu: u64,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Lease {}

impl Lease {
    /// A range for a structure of `size` bytes: in the first slab with room, else in a new one;
    /// over [`slab_own`] bytes, a slab of its own. `None` when no buffer could be made (counted).
    fn take(size: u64, title: bool) -> Option<Lease> {
        Self::take_in(SlabPool::Staging, size, title)
    }

    fn take_in(pool: SlabPool, size: u64, title: bool) -> Option<Lease> {
        Self::take_with(pool, size, title, |whole, own| {
            let (resource, _) = structure_buffer(whole, "ray tracing prebuilt structures", Backing::Slab { own })?;
            crate::host::name(&resource, || "host ray tracing: prebuilt structures".into());
            Some(resource)
        })
    }

    fn take_with(
        pool: SlabPool,
        size: u64,
        title: bool,
        make: impl FnOnce(u64, bool) -> Option<ID3D12Resource>,
    ) -> Option<Lease> {
        let len = size.max(1).checked_next_multiple_of(256)?;
        let regular = slab_size(tight_vram());
        let dedicated = (len > slab_own(regular)).then_some(pool);
        let mut s = slabs();
        let shared = |s: &mut Slabs| if dedicated.is_none() { s.find_room(pool, len) } else { None };
        let mut found = shared(&mut s);
        let mut unused = None;
        if found.is_none() {
            let mut spare = s.take_spare(dedicated, len);
            if spare.is_none() {
                // Heap growth and the driver can block or trigger a trim.
                // Recheck after acquiring SLABS again: another recorder may
                // have opened a slab, even if this allocation failed.
                drop(s);
                let whole = if dedicated.is_some() { len } else { regular };
                spare = make(whole, dedicated.is_some()).map(|resource| {
                    // SAFETY: a live buffer.
                    let gpu = unsafe { resource.GetGPUVirtualAddress() };
                    C[C_SLABS_MADE].fetch_add(1, Ordering::Relaxed);
                    Slab { resource, gpu, len: whole, free: Runs::new(whole), dedicated, pool, idle_since: 0, used: 0 }
                });
                s = slabs();
                found = shared(&mut s);
                if found.is_none() && spare.is_none() {
                    spare = s.take_spare(dedicated, len);
                    // Lifetime separation is a packing preference. Never
                    // refuse a build when the other pool still has room.
                    if spare.is_none() && dedicated.is_none() {
                        let other = match pool {
                            SlabPool::Compact => SlabPool::Staging,
                            SlabPool::Staging => SlabPool::Compact,
                        };
                        found = s.find_room(other, len);
                    }
                }
            }
            if found.is_some() {
                unused = spare.and_then(|b| s.keep_spare(b, spare_slabs()));
            } else {
                let mut slab = spare?;
                slab.pool = pool;
                // A reused dedicated buffer can be larger than the lease.
                // Reserve its entire range so small leases cannot use the tail.
                let room = if dedicated.is_some() { slab.len } else { len };
                let Some(at) = slab.free.take(room) else {
                    drop(s);
                    crate::host::retire(slab.resource);
                    return None;
                };
                let id = s.next;
                s.next += 1;
                s.by_id.insert(id, slab);
                found = Some((id, at));
            }
        }
        let lease = s.charge(found?, len, title);
        drop(s);
        if let Some(b) = unused {
            C[C_SLABS_RELEASED].fetch_add(1, Ordering::Relaxed);
            crate::host::retire(b.resource);
        }
        Some(lease)
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let emptied = {
            let mut s = slabs();
            s.leases -= 1;
            s.leased -= self.len;
            if self.title {
                s.title -= self.len;
            }
            match s.by_id.get_mut(&self.slab) {
                Some(b) => {
                    let room = if b.dedicated.is_some() { b.len } else { self.len };
                    b.free.give(self.at, room);
                    b.used -= self.len;
                    if b.used == 0 {
                        // A range is leased again at once within a slab
                        // (its holders are gone): so is a whole spare one.
                        let most = spare_slabs();
                        s.by_id.remove(&self.slab).and_then(|b| s.keep_spare(b, most))
                    } else {
                        None
                    }
                }
                None => None,
            }
        };
        if let Some(b) = emptied {
            C[C_SLABS_RELEASED].fetch_add(1, Ordering::Relaxed);
            crate::host::retire(b.resource);
        }
    }
}

/// The slabs now: (leases, their bytes, slabs, their bytes, slabs of one structure each).
#[cfg(feature = "diagnostics")]
fn slab_counts() -> (u64, u64, usize, u64, usize) {
    let s = slabs();
    let own = s.by_id.values().filter(|b| b.dedicated.is_some()).count();
    (s.leases, s.leased, s.by_id.len(), s.by_id.values().map(|b| b.len).sum(), own)
}

static POSITIONS_USED: AtomicU64 = AtomicU64::new(0);
static WHOLE_POSITIONS: AtomicU64 = AtomicU64::new(0);
static WHOLE_BLOCKS: AtomicU64 = AtomicU64::new(0);
static LIVE_TABLES: AtomicU64 = AtomicU64::new(0);
static TRANSIENT: AtomicU64 = AtomicU64::new(0);
static COMPACTED: AtomicU64 = AtomicU64::new(0);
static COMPACTED_FROM: AtomicU64 = AtomicU64::new(0);
static COMPACTED_TO: AtomicU64 = AtomicU64::new(0);
static ABANDONED: AtomicU64 = AtomicU64::new(0);

/// Count one allocation or one recording, including cancellation and replay.
struct CountedBytes(&'static AtomicU64, u64);

impl CountedBytes {
    fn new(counter: &'static AtomicU64, bytes: u64) -> Self {
        counter.fetch_add(bytes, Ordering::Relaxed);
        Self(counter, bytes)
    }
}

impl Drop for CountedBytes {
    fn drop(&mut self) {
        self.0.fetch_sub(self.1, Ordering::Relaxed);
    }
}

/// Current backing and leased bytes, plus cumulative prebuilt copy results.
pub(crate) struct RtMemory {
    pub slabs: u64,
    pub leased: u64,
    pub slab_count: usize,
    pub own_slabs: usize,
    pub title_in_slabs: u64,
    /// Whole (not reserved) positions pool bytes. Reserved spans are in
    /// the sparse summary (`crate::sparse::counts`, which resets its
    /// map counters, so it is not sampled here).
    pub positions_held: u64,
    pub positions_used: u64,
    /// Whole (not reserved) structure block bytes, as above.
    pub blocks_held: u64,
    pub transient: u64,
    pub live_tables: u64,
    /// Title COMPACT requests forced to clone since the last RT report.
    /// Includes pending/replayable writers, not a queue depth.
    pub compact_unread: u64,
    pub compacted: u64,
    pub compacted_from: u64,
    pub compacted_to: u64,
    pub compactions_abandoned: u64,
}

pub(crate) fn memory() -> RtMemory {
    let s = slabs();
    let get = |v: &AtomicU64| v.load(Ordering::Relaxed);
    RtMemory {
        slabs: s.by_id.values().map(|b| b.len).sum(),
        leased: s.leased,
        slab_count: s.by_id.len(),
        own_slabs: s.by_id.values().filter(|b| b.dedicated.is_some()).count(),
        title_in_slabs: s.title,
        positions_held: get(&WHOLE_POSITIONS),
        positions_used: get(&POSITIONS_USED),
        blocks_held: get(&WHOLE_BLOCKS),
        transient: get(&TRANSIENT),
        live_tables: get(&LIVE_TABLES),
        compact_unread: get(&C[C_COMPACT_UNREAD]),
        compacted: get(&COMPACTED),
        compacted_from: get(&COMPACTED_FROM),
        compacted_to: get(&COMPACTED_TO),
        compactions_abandoned: get(&ABANDONED),
    }
}

// ---- the title's structure memory ----
//
// Lock order: the title's arena lock (taken inside its size and owns entries, `crate::bvh`)
// is never taken while a lock of this module is held; [`BLOCKS`] is taken alone, or before
// [`MAP`]'s ([`range_at`] lets it go first; [`freed`] takes them one after the other); the
// slabs' lock ([`SLABS`]) is held while a structure buffer is made, which takes no other lock
// of this module. A structure dropped under [`MAP`]'s lock gives its range back ([`SLABS`], the
// positions' pool): those are taken after [`MAP`]'s there and never before it. The reserved
// buffers' lock (`crate::sparse`) comes after every lock of this module: a span is taken or
// dropped under any of them or none (a record, a range, what a top level holds or a heap slot
// shows dropped under its lock; [`placed`] takes one with [`BLOCKS`] let go), and that module
// takes none of this one's.

/// A block of structure memory the title asked for (`xmem_alloc_wc_256_or_break`): a host
/// buffer in the structures' state, named by its card address ([`BLOCKS`]). It is a reserved
/// buffer ([`Sparse`], chunks of [`BLOCK_CHUNK`]) mapped where structures lie ([`placed`]):
/// the title sizes the arena's block for all it may hold and a top level's for its capacity,
/// not its instance count, and a structure in it is named by its address there. Where a
/// reserved buffer cannot be made the block is made whole.
struct Block {
    resource: ID3D12Resource,
    /// The reserved buffer it is; `None` for a block made whole.
    sparse: Option<Arc<Sparse>>,
    /// The size the title asked for.
    len: u64,
    /// The buffer's bytes (the size on D3D12's or a heap piece's step, or on a reserved
    /// buffer's chunk).
    width: u64,
    /// The title's arena lies over it (seen when a build or copy was given a range of it).
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    arena: bool,
    whole: Option<CountedBytes>,
}

/// The blocks alive by card address, and addresses and sizes of blocks the title's own function made
/// where no buffer could be made (title memory: no structure is built there, and their free is
/// the title's).
struct Blocks {
    by_gpu: BTreeMap<u64, Block>,
    title: BTreeMap<u64, u64>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Blocks {}

static BLOCKS: Mutex<Blocks> = Mutex::new(Blocks { by_gpu: BTreeMap::new(), title: BTreeMap::new() });

fn blocks() -> std::sync::MutexGuard<'static, Blocks> {
    BLOCKS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Buffers made one after another that met streamed memory's range, at most, before the
/// making is given up (a block or slab then has no buffer).
const ASIDE_MOST: usize = 16;

enum Backing {
    Block,
    Slab { own: bool },
}

/// A device-local buffer of `size` bytes in the structures' state (`what` it is for, as
/// [`buffer`] logs it) whose card range does not meet the address range of streamed memory
/// (`crate::pager::meets_window`): one that does is kept aside until another is made, then
/// released (never named by anything, it goes at once), so that the next is not the same
/// range again. A structure in such a buffer is named by its card address, a prebuilt one by
/// its address in streamed memory: so no name is both, and the title's window test on a top
/// level's view address (`xmem_bvh_tlas_srv_init_q`, which rebases an address inside window
/// A) is never true. With `Backing::Block`, a reserved buffer ([`Sparse`], chunks of
/// [`BLOCK_CHUNK`]; its card range is its whole size, and one set aside costs no memory) where
/// one can be made, else a whole one. `None` when no buffer could be made, or every one tried
/// met the range.
fn structure_buffer(size: u64, what: &'static str, backing: Backing) -> Option<(ID3D12Resource, Option<Arc<Sparse>>)> {
    const STATE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE;
    let mut aside = Vec::new();
    loop {
        let sparse = match backing {
            Backing::Block => Sparse::new(size, BLOCK_CHUNK, STATE, Class::Structures),
            Backing::Slab { .. } => None,
        };
        let made = match sparse {
            Some(s) => {
                crate::host::note_buffer(what, s.resource(), size);
                (s.resource().clone(), Some(s))
            }
            None => {
                let kind = match backing {
                    Backing::Block => {
                        crate::sparse::whole(Class::Structures);
                        Some(crate::heaps::Kind::Card)
                    }
                    Backing::Slab { own } => slab_heap_kind(size, own),
                };
                let resource = match kind {
                    Some(kind) => buffer_in(size, STATE, what, kind)?,
                    None => committed(size, STATE, what)?,
                };
                (resource, None)
            }
        };
        // SAFETY: a live buffer.
        let (gpu, width) = unsafe { (made.0.GetGPUVirtualAddress(), made.0.GetDesc().Width) };
        if !crate::pager::meets_window(gpu, width) {
            return Some(made);
        }
        C[C_ASIDE].fetch_add(1, Ordering::Relaxed);
        if aside.len() >= ASIDE_MOST {
            tracing::warn!(
                tries = ASIDE_MOST + 1,
                size,
                "host ray tracing: every structure buffer made met streamed memory's address range; none is made"
            );
            return None;
        }
        aside.push(made);
    }
}

/// In place of `xmem_alloc_wc_256_or_break(size)`: a host buffer of `size` bytes in the
/// structures' state ([`structure_buffer`]), and its card address, the name the title uses for
/// the block from now on. The title's own function (`title`) makes it without host ray tracing
/// ([`ready`]), and where no buffer could be made: rather than a null the title breaks on,
/// title memory, in which every build is then refused as in no block of ours (counted, said
/// once), and whose free is the title's.
pub(crate) fn block(size: u64, title: impl FnOnce(u64) -> u64) -> u64 {
    if ready().is_none() {
        return title(size);
    }
    let Some((resource, sparse)) = structure_buffer(size, "ray tracing structure memory", Backing::Block) else {
        C[C_BLOCKS_TITLE].fetch_add(1, Ordering::Relaxed);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                size,
                "host ray tracing: no buffer for a block of the title's structure memory; the title's function makes it \
                 in title memory, and no structure is built in it"
            );
        });
        let at = title(size);
        if at != 0 {
            blocks().title.insert(at, size);
        }
        return at;
    };
    crate::host::name(&resource, || format!("host ray tracing: structure memory, {size} bytes"));
    // SAFETY: a live buffer.
    let (gpu, width) = unsafe { (resource.GetGPUVirtualAddress(), resource.GetDesc().Width) };
    let whole = sparse.is_none().then(|| CountedBytes::new(&WHOLE_BLOCKS, width));
    blocks().by_gpu.insert(gpu, Block { resource, sparse, len: size, width, arena: false, whole });
    C[C_BLOCKS_MADE].fetch_add(1, Ordering::Relaxed);
    tracing::trace!(at = format_args!("{gpu:#x}"), size, "host ray tracing: a block of the title's structure memory made");
    gpu
}

/// In place of `xmem_free_bvh(at)`: what the title gives back. True: the title's own function
/// runs after (it gives the address to the arena or the write-combined heap).
///
/// - A range the title's arena handed out (its owns entry, then its size entry not 0): the
///   record there ends, and the arena has the range back by the title's own free.
/// - A block of ours: the records in it end and its buffer is released once the submissions in
///   flight have run (`crate::host::retire`; a list or top level holding it keeps it until
///   then). The arena's block has the address of the first range the arena can hand out: the
///   arena's size entry tells them apart, 0 for its base when nothing is handed out there,
///   which is so whenever the title frees the block (at a re-creation after everything was
///   evicted, while the old arena is current; at the device's end, with the arena gone).
/// - A block the title's function made (no buffer): the title's.
/// - Anything else (no caller was found to pass one: a prebuilt entry's +0x20 is freed only
///   when the write-combined heap owns it, `xmem_bvh_deferred_free_list_flush_q`): counted,
///   its record (if any) ends, and the title's function does what it does with it.
///
/// Without host ray tracing nothing here was made, and the title's function runs.
pub(crate) fn freed(at: u64) -> bool {
    if at == 0 {
        return true;
    }
    if made().is_none() {
        SLOTS.release(at, 1);
        return true;
    }
    // The title's arena first: its entries take a lock of the title's.
    if let Some(len @ 1..) = crate::bvh::arena_range(at) {
        SLOTS.release(at, len);
        end_at(at);
        arrays_end(at, 1);
        return true;
    }
    let (block, title) = {
        let mut b = blocks();
        match b.by_gpu.remove(&at) {
            Some(block) => (Some(block), None),
            None => (None, b.title.remove(&at)),
        }
    };
    SLOTS.release(at, block.as_ref().map(|b| b.len).or(title).unwrap_or(1));
    if let Some(block) = block {
        for (name, s) in gone_range(at, at.saturating_add(block.len.saturating_sub(1))) {
            crate::rtmiss::note(name, "ended with its block; bytes", block.len);
            ended(name, Some(s));
        }
        arrays_end(at, block.len);
        C[C_BLOCKS_RELEASED].fetch_add(1, Ordering::Relaxed);
        // (a reserved block's memory goes once no span of it is left either)
        crate::host::retire((block.resource, block.sparse, block.whole));
        return false;
    }
    if title.is_none() {
        C[C_FREED_NEITHER].fetch_add(1, Ordering::Relaxed);
        static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
            tracing::warn!(
                at = format_args!("{at:#x}"),
                "host ray tracing: the title frees structure memory at an address that is neither a range its arena \
                 handed out nor a block; the title's function frees it (the first 8 are said)"
            );
        }
        end_at(at);
        arrays_end(at, 1);
    }
    true
}

/// The block a structure the title allocated at `dest` lies in, and the size of the range the
/// title gave it: the arena's size entry for an address in the arena's block (0 for one it did
/// not hand out), the block's size for a block's own address, else 0; with the block's
/// reserved buffer and `dest`'s offset in it. `None`: in no block of ours. Calls the arena's
/// entries, which take a lock of the title's: with no lock of the layer held.
#[allow(clippy::type_complexity)]
fn range_at(dest: u64) -> Option<(ID3D12Resource, u64, Option<(Arc<Sparse>, u64)>)> {
    let arena = crate::bvh::arena_range(dest);
    let mut b = blocks();
    let (&base, block) = b.by_gpu.range_mut(..=dest).next_back()?;
    if dest >= base + block.len {
        return None;
    }
    let range = if let Some(handed) = arena {
        block.arena = true;
        handed
    } else if dest == base {
        block.len
    } else {
        0
    };
    Some((block.resource.clone(), range, block.sparse.clone().map(|s| (s, dest - base))))
}

enum Placement {
    Block {
        resource: ID3D12Resource,
        span: Option<Arc<Span>>,
        // A committed arena block can contain many structures. Only the
        // title's allocation belongs to this one. A sparse span can be smaller.
        capacity: u64,
    },
    Slab,
}

fn needs_blas_slab(top: bool, range: u64, need: u64) -> bool {
    !top && range != 0 && need > range
}

/// Recheck the actual write after resolving an update against the current
/// structure map. A source can disappear or change between placement and
/// recording, even when the destination is in a committed block.
fn build_write_size(flags: u32, full: u64, standing: Option<u64>, capacity: u64) -> Option<u64> {
    let size = if flags & PERFORM_UPDATE != 0 { standing? } else { full };
    (size <= capacity).then_some(size)
}

#[cfg(test)]
#[test]
fn oversized_blas_uses_slab_only_for_a_valid_short_allocation() {
    // Copy and subsequent update in issue 158 use the same title address and size.
    assert!(needs_blas_slab(false, 39_168, 62_848));
    assert!(!needs_blas_slab(false, 62_848, 62_848));
    assert!(!needs_blas_slab(false, 0, 62_848));
    assert!(!needs_blas_slab(true, 39_168, 62_848));
}

/// Select backing for a valid title allocation. Reserved blocks need their tiles mapped
/// before recording. A BLAS can use a slab because TLAS instance translation resolves its
/// title address. A TLAS still needs to fit at its title address.
fn placed(dest: u64, need: u64, top: bool, what: &'static str) -> Option<Placement> {
    let refuse = |why: Option<usize>| {
        if let Some(why) = why {
            C[why].fetch_add(1, Ordering::Relaxed);
        }
        discard(dest);
        None
    };
    if let Some(placement) = opt::kept_place(dest, need, top) {
        return Some(placement);
    }
    match range_at(dest) {
        None | Some((_, 0, _)) => refuse(Some(C_UNPLACED)),
        // TLAS instance translation already maps every BLAS name to its host GPU address.
        // Keep the title's valid allocation as the name and store oversized BLAS bytes in a slab.
        Some((_, range, _)) if needs_blas_slab(top, range, need) => Some(Placement::Slab),
        Some((_, range, _)) if need > range => {
            static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
                tracing::warn!(
                    at = format_args!("{dest:#x}"),
                    host = need,
                    range,
                    what,
                    "host ray tracing: a structure's host size is larger than the range the title gave it; refused \
                     (the first 8 are said)"
                );
            }
            refuse(Some(C_LARGER))
        }
        Some((resource, capacity, None)) => Some(Placement::Block { resource, span: None, capacity }),
        Some((resource, _, Some((sparse, at)))) => match sparse.span(at, need) {
            Some(span) => Some(Placement::Block { resource, span: Some(Arc::new(span)), capacity: need }),
            None => refuse(None),
        },
    }
}

/// Streamed memory's range `[base, base + len)` was reserved (`crate::pager::open`): a
/// structure buffer made before it, whose card range meets it, is counted and said (none is
/// expected: the title makes its structure memory after its pager's).
pub(crate) fn window_opened(base: u64, len: u64) {
    let meets = |gpu: u64, width: u64| gpu < base + len && base < gpu + width;
    let blocks = blocks().by_gpu.iter().filter(|(g, b)| meets(**g, b.width)).count();
    let (active, gone) = {
        let mut s = slabs();
        let active = s.by_id.values().filter(|b| meets(b.gpu, b.len)).count();
        let mut gone: Vec<_> = s.spares.extract_if(.., |b| meets(b.gpu, b.len)).collect();
        gone.extend(s.oversized_spares.extract_if(.., |b| meets(b.gpu, b.len)));
        (active, gone)
    };
    let n = (blocks + active + gone.len()) as u64;
    retire_spares(gone, Vec::new());
    if n > 0 {
        MET_AT_OPEN.fetch_add(n, Ordering::Relaxed);
        tracing::warn!(
            n,
            "host ray tracing: structure buffers made before streamed memory's range was reserved meet it"
        );
    }
}

/// The blocks alive: (the arena's: blocks, bytes; the others': blocks, bytes).
#[cfg(feature = "diagnostics")]
fn block_counts() -> (u64, u64, u64, u64) {
    let b = blocks();
    let (arena, other): (Vec<&Block>, Vec<&Block>) = b.by_gpu.values().partition(|b| b.arena);
    let bytes = |v: &[&Block]| v.iter().map(|b| b.width).sum::<u64>();
    (arena.len() as u64, bytes(&arena), other.len() as u64, bytes(&other))
}

// ---- heap slots ----
//
// A descriptor can keep the same GPU VA through many builds. Publish its
// complete owner only at retirement, for first builds, rebuilds and copies.
// Adapted from VGLALALA/vodka-rdna 9cd83d07 and VODKA #1568.

#[derive(Clone)]
struct Shown {
    resource: ID3D12Resource,
    gpu: u64,
    // None for the process-lifetime empty TLAS.
    generation: Option<Arc<Generation>>,
}

/// The slots, by the title slot's handle: the title address of the top level its view names,
/// and what it shows (`None`: awaiting first initialization or a remake after eviction).
#[derive(Default)]
struct Slots {
    by_handle: HashMap<u64, (u64, Option<Shown>)>,
    /// By title address, the last generation published by a completed submission.
    built: HashMap<u64, Shown>,
}

impl Slots {
    /// Same VA is insufficient: a rebuild can switch the BLAS holds
    /// without moving the TLAS. An uninitialized view is not an empty TLAS.
    fn shows(&self, handle: u64, title: u64, next: &Shown) -> bool {
        self.by_handle.get(&handle).is_some_and(|(name, now)| {
            *name == title && now.as_ref().is_some_and(|s| {
                s.gpu == next.gpu && s.resource == next.resource
                    && match (&s.generation, &next.generation) {
                        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                        (None, None) => true,
                        _ => false,
                    }
            })
        })
    }
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Slots {}

static HEAP_SLOTS: Mutex<Option<Slots>> = Mutex::new(None);

fn heap_slots() -> std::sync::MutexGuard<'static, Option<Slots>> {
    HEAP_SLOTS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Changes of [`HEAP_SLOTS`]: bumped under its lock by every taker that may
/// change a slot ([`heap_slots_mut`]), so a snapshot taken under the lock
/// with the count read beside it stands while the count is unchanged.
static SLOTS_EPOCH: AtomicU64 = AtomicU64::new(0);

/// [`heap_slots`] for a change: the lock, with [`SLOTS_EPOCH`] bumped.
fn heap_slots_mut() -> std::sync::MutexGuard<'static, Option<Slots>> {
    let guard = heap_slots();
    SLOTS_EPOCH.fetch_add(1, Ordering::Relaxed);
    guard
}

/// Counts: remakes retired (at a build's submission), remakes run (when it finished), slots made
/// while the host side was not ready, dispatches of programs that read heap structures, those
/// dispatched while no slot showed a structure.
const H_RETIRED: usize = 0;
const H_RUN: usize = 1;
const H_UNREADY: usize = 2;
const H_DISPATCHES: usize = 3;
const H_NONE_SHOWN: usize = 4;
static H: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// Makes the host slot at `at` for the title slot `handle`, which holds a structure view of the
/// top level at `title`: a structure view of the newest top level built there, else of our empty
/// one. What the slot keeps; `None` before [`Ready`] is made (the slot is made null, and made
/// again at the first bind of a program that reads it).
pub(crate) fn show(handle: u64, title: u64, at: D3D12_CPU_DESCRIPTOR_HANDLE) -> Option<ID3D12Resource> {
    let mut guard = heap_slots();
    let s = guard.get_or_insert_with(Slots::default);
    let shown = s.built.get(&title).cloned().or_else(|| {
        made().map(|r| Shown {
            resource: r.empty.clone(),
            gpu: r.empty_gpu,
            generation: None,
        })
    });
    let Some(shown) = shown else {
        H[H_UNREADY].fetch_add(1, Ordering::Relaxed);
        SLOTS_EPOCH.fetch_add(1, Ordering::Relaxed);
        let old = s.by_handle.insert(handle, (title, None));
        drop(guard);
        if let Some((_, Some(old))) = old {
            crate::host::retire(old);
        }
        return None;
    };
    let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_UNKNOWN,
        ViewDimension: D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            RaytracingAccelerationStructure: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_SRV { Location: shown.gpu },
        },
    };
    let host = host()?;
    let write = || {
        // SAFETY: descriptor::host holds the destination slot's writer
        // lock. Even a repeated view must initialize the supplied CPU slot.
        unsafe { host.device.CreateShaderResourceView(None::<&ID3D12Resource>, Some(&desc), at) };
    };
    let (resource, old) = if s.shows(handle, title, &shown) {
        // No registry mutation, epoch churn or retirement on a remirror.
        drop(guard);
        write();
        (shown.resource, None)
    } else {
        // A retarget and the corresponding ownership change must remain
        // indivisible to slot_owners and to fenced Remake callbacks.
        write();
        SLOTS_EPOCH.fetch_add(1, Ordering::Relaxed);
        let resource = shown.resource.clone();
        let old = s.by_handle.insert(handle, (title, Some(shown)));
        drop(guard);
        (resource, old)
    };
    crate::shows::wrote(at, None, "as a structure's view");
    // What it showed before goes once the submissions running now have finished.
    if let Some((_, Some(old))) = old {
        crate::host::retire(old);
    }
    Some(resource)
}

/// A single fenced publication path for a new descriptor and an in-place
/// ownership swap. Check both identities *before* touching any slot, with
/// MAP held until the entire swap has finished. Descriptor calls re-enter
/// show(), so they must happen after releasing both locks.
struct Remake {
    dest: u64,
    generation: Arc<Generation>,
    submission: u64,
}

impl Drop for Remake {
    fn drop(&mut self) {
        let mut old = Vec::new();
        let mut handles = Vec::new();
        {
            let mut map = map();
            let Some(v) = map.as_mut().and_then(|m| m.get_mut(&self.dest)) else { return };
            let g = &self.generation;
            if !v.publish(g, self.submission) {
                return;
            }
            let mut guard = heap_slots_mut();
            let slots = guard.get_or_insert_with(Slots::default);
            let shown = Shown { resource: g.resource.clone(), gpu: g.gpu, generation: Some(g.clone()) };
            for (&h, (title, now)) in &mut slots.by_handle {
                if *title != self.dest {
                    continue;
                }
                if now.as_ref().is_some_and(|s| s.gpu == g.gpu) {
                    old.extend(now.replace(shown.clone()));
                } else {
                    handles.push((h, *title));
                }
            }
            old.extend(slots.built.insert(self.dest, shown));
        }
        H[H_RUN].fetch_add(1, Ordering::Relaxed);
        if !old.is_empty() {
            crate::host::retire(old);
        }
        refresh_handles(handles);
    }
}

/// Only touch handles that still name this title. A title rewrite can race
/// the descriptor lookup, so revalidate the registry before removing a slot.
fn refresh_handles(handles: Vec<(u64, u64)>) {
    let mut stale = Vec::new();
    for (h, title) in handles {
        if crate::descriptor::structure_view_at(h) == Some(title) {
            crate::descriptor::remake(h, crate::descriptor::host::By::Write);
        } else {
            stale.push((h, title));
        }
    }
    remove_stale(&stale);
}

fn remove_stale(stale: &[(u64, u64)]) {
    if stale.is_empty() {
        return;
    }
    let mut old = Vec::new();
    if let Some(s) = heap_slots_mut().as_mut() {
        for &(h, title) in stale {
            if s.by_handle.get(&h).is_some_and(|(t, _)| *t == title)
                && let Some((_, Some(shown))) = s.by_handle.remove(&h)
            {
                old.push(shown);
            }
        }
    }
    if !old.is_empty() {
        crate::host::retire(old);
    }
}

/// What a heap slot shows, as a dispatch keeps it: its generation (which owns the resource),
/// or the resource alone (the process-lifetime empty top level).
enum SlotNow {
    Generation(Arc<Generation>),
    Resource(ID3D12Resource),
}

/// A heap slot as [`heap_structures`] reads it once under [`HEAP_SLOTS`].
struct SlotSeen {
    handle: u64,
    title: u64,
    now: Option<SlotNow>,
}

/// A dispatch's read of [`HEAP_SLOTS`].
type SlotsSeen = smallvec::SmallVec<[SlotSeen; 16]>;

/// What every slot of `slots` shows now (the caller holds [`HEAP_SLOTS`]).
fn read_slots(slots: Option<&Slots>) -> SlotsSeen {
    slots
        .map(|s| {
            s.by_handle
                .iter()
                .map(|(&handle, (title, now))| SlotSeen {
                    handle,
                    title: *title,
                    now: now.as_ref().map(|n| match &n.generation {
                        Some(g) => SlotNow::Generation(g.clone()),
                        None => SlotNow::Resource(n.resource.clone()),
                    }),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The slots, read under one lock of [`HEAP_SLOTS`], with [`SLOTS_EPOCH`] then.
fn slots_snapshot() -> (SlotsSeen, u64) {
    let guard = heap_slots();
    let epoch = SLOTS_EPOCH.load(Ordering::Relaxed);
    (read_slots(guard.as_ref()), epoch)
}

/// The final pass of [`heap_structures`]: under MAP (read) and then [`HEAP_SLOTS`], each once,
/// `slots` (read at `epoch`) is read again if a slot changed since ([`SLOTS_EPOCH`] moved: a
/// concurrent [`show`] installed or retargeted one, a remake published), so what the dispatch
/// keeps and the titles whose readers it keeps are the registry's as this pass sees it; then
/// every distinct title's readers ([`readers_into`]) are appended to `held`. What the slots
/// showed before a read again is returned, to be dropped by the caller with no lock held.
fn slot_owners(
    slots: &mut SlotsSeen,
    epoch: u64,
    held: &mut smallvec::SmallVec<[Arc<Generation>; 16]>,
) -> SlotsSeen {
    let guard = map_read();
    let heap = heap_slots();
    let retired = if SLOTS_EPOCH.load(Ordering::Relaxed) == epoch {
        SlotsSeen::new()
    } else {
        std::mem::replace(slots, read_slots(heap.as_ref()))
    };
    if let Some(m) = guard.as_ref() {
        let mut titles = Titles::default();
        for slot in slots.iter() {
            titles.insert(slot.title);
        }
        let built = heap.as_ref().map(|h| &h.built);
        for title in titles.iter() {
            if let Some(s) = m.get(&title).filter(|s| s.top) {
                let g = built.and_then(|b| b.get(&title)).and_then(|shown| shown.generation.as_ref());
                readers_into(s, g, held);
            }
        }
    }
    retired
}

/// At a bind of a program that picks structures from the view heap (`shader_replace`, a
/// `.views` file's `heap` line) on `list`: the slots made before the host side was ready are
/// made, and the list keeps what every slot shows and the structure at its title address now
/// (an in-place rebuild changes what a top level holds). False before [`Ready`] is made: the
/// dispatch is dropped (counted for `hash`).
pub(crate) fn heap_structures(list: &HostList, hash: &str) -> bool {
    if made().is_none() {
        count(hash, P_DROPPED);
        return false;
    }
    list.note_rt_read();
    H[H_DISPATCHES].fetch_add(1, Ordering::Relaxed);
    // One lock for the slots: what each shows, and the epoch it was read at.
    let (mut slots, mut epoch) = slots_snapshot();
    // A slot the title wrote with another view since is let go of here. The title writes
    // its descriptor records in its own memory (and copies them whole), so this is asked of
    // the records on every dispatch: no write of theirs reaches this module.
    let mut stale: smallvec::SmallVec<[(u64, u64); 4]> = smallvec::SmallVec::new();
    let mut unmade: Vec<(u64, u64)> = Vec::new();
    for slot in &slots {
        if crate::descriptor::structure_view_at(slot.handle) != Some(slot.title) {
            stale.push((slot.handle, slot.title));
        } else if slot.now.is_none() {
            unmade.push((slot.handle, slot.title));
        }
    }
    if !stale.is_empty() || !unmade.is_empty() {
        // The cold path: slots let go of or made again, then read again if
        // anything changed them since the snapshot.
        remove_stale(&stale);
        if !unmade.is_empty() {
            refresh_handles(unmade);
        }
        if SLOTS_EPOCH.load(Ordering::Relaxed) != epoch {
            (slots, epoch) = slots_snapshot();
        }
    }
    // MAP once, then HEAP_SLOTS once: the slots checked against the epoch
    // again (on every path), and every distinct title's readers. What they
    // give is kept, and what a read again replaced dropped, after both are
    // let go of.
    let mut held: smallvec::SmallVec<[Arc<Generation>; 16]> = smallvec::SmallVec::new();
    let retired = slot_owners(&mut slots, epoch, &mut held);
    drop(retired);
    let shown = slots.iter().filter(|slot| slot.now.is_some()).count();
    for slot in slots {
        match slot.now {
            Some(SlotNow::Generation(g)) => keep_generation(list, g),
            Some(SlotNow::Resource(r)) => list.keep(&r),
            None => {}
        }
    }
    for g in held {
        keep_generation(list, g);
    }
    if shown == 0 {
        H[H_NONE_SHOWN].fetch_add(1, Ordering::Relaxed);
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(
                hash,
                "host ray tracing: a program that picks structures from the view heap is dispatched while no heap slot \
                 shows a structure: a slot its records name holds no structure view of the layer's"
            );
        });
    }
    true
}

/// The slots showing a host top level and the empty one, and the [`H`] counts.
#[cfg(feature = "diagnostics")]
fn heap_counts() -> [u64; 7] {
    let (mut host, mut empty) = (0u64, 0u64);
    let empty_gpu = made().map(|r| r.empty_gpu);
    if let Some(s) = heap_slots().as_ref() {
        for (_, now) in s.by_handle.values() {
            match now {
                Some(n) if Some(n.gpu) == empty_gpu => empty += 1,
                Some(_) => host += 1,
                None => {}
            }
        }
    }
    let h = |i: usize| H[i].load(Ordering::Relaxed);
    [host, empty, h(H_RETIRED), h(H_RUN), h(H_UNREADY), h(H_DISPATCHES), h(H_NONE_SHOWN)]
}

/// The pool's address ([`SLOT_POOL`]); `None` before [`Ready`] is made.
pub(crate) fn pool() -> Option<u64> {
    opt::pool_asked();
    Some(made()?.copies.gpu)
}

/// The host address of the sites' counters (`larp_shader::emit::sites::SLOT_RT_COUNTS`).
pub(crate) fn counters() -> Option<u64> {
    made().map(|r| r.counts_gpu)
}

/// A listed program bound with its walks (its translation without queries).
pub(crate) fn walks_bound(hash: &str) {
    count(hash, P_WALKS_BOUND);
    if opt::said_here(opt::SAID_BOUND, hash) {
        return;
    }
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.iter().any(|h| h == hash) {
        said.push(hash.to_owned());
        tracing::warn!(hash, "host ray tracing: a program with query sites runs with its walks (its translation says why)");
    }
}

/// Whether the card needs the translations without ray queries: `LARP_RT_STUB` (`1`/`on`,
/// `0`/`off`) if it says so, or the card's ray-tracing tier (10 times its number) is below 1.1.
/// There the driver refuses every pipeline whose program has an inline ray query, and each of
/// the title's 64 programs that trace rays would be dropped, with whatever else it does: the
/// light of the near lamps, the lists of rays that missed. From VODKA's pull request 1407.
fn stub_for(tier: i32, asked: Option<&str>) -> bool {
    match asked.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("1" | "on" | "true") => true,
        Some("0" | "off" | "false") => false,
        _ => tier < D3D12_RAYTRACING_TIER_1_1.0,
    }
}

/// Tells the translator whether `device` runs inline ray queries. Before the first
/// translation, and before any key of one is made.
pub(crate) fn tell_translator(device: &ID3D12Device) {
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
    // SAFETY: a plain query into a struct of its size.
    let asked = unsafe {
        device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS5,
            (&raw mut options).cast(),
            size_of_val(&options) as u32,
        )
    };
    let tier = if asked.is_ok() { options.RaytracingTier.0 } else { 0 };
    let on = stub_for(tier, std::env::var("LARP_RT_STUB").ok().as_deref());
    larp_shader::emit::set_ray_query_stub(on);
    if on {
        tracing::info!(
            tier = format_args!("{}.{}", tier / 10, tier % 10),
            programs = larp_shader::emit::sites::PROGRAMS,
            "host ray tracing: this card runs no inline ray queries: the programs that trace rays are made \
             without them, so they run and every ray misses (LARP_RT_STUB=0: as before, they are dropped)"
        );
    }
}

/// Programs whose rays all miss ([`tell_translator`]) that a dispatch has bound, and the
/// dispatches. The first of each program is said once.
static MISSED: Mutex<Vec<String>> = Mutex::new(Vec::new());
static MISSED_RUNS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn rays_missed(hash: &str) {
    MISSED_RUNS.fetch_add(1, Ordering::Relaxed);
    if opt::said_here(opt::SAID_MISSED, hash) {
        return;
    }
    let mut said = MISSED.lock().unwrap_or_else(|e| e.into_inner());
    if !said.iter().any(|h| h == hash) {
        said.push(hash.to_owned());
        tracing::info!(hash, programs = said.len(), "host ray tracing: a program runs with every ray missing");
    }
}

/// Of [`rays_missed`]: the programs, and the dispatches so far.
pub(crate) fn rays_missed_counts() -> (usize, u64) {
    (MISSED.lock().unwrap_or_else(|e| e.into_inner()).len(), MISSED_RUNS.load(Ordering::Relaxed))
}

#[test]
fn queries_are_left_out_below_tier_1_1() {
    assert!(stub_for(0, None) && stub_for(10, None));
    assert!(!stub_for(11, None) && !stub_for(12, None));
    assert!(stub_for(11, Some(" ON ")) && !stub_for(10, Some("0")) && stub_for(10, Some("maybe")));
}

/// A program that reads title memory by address and traces no host structure is bound for a
/// dispatch: one of the title's programs with a node test that is neither in the site table
/// nor replaced, whose walks read title memory where nothing
/// builds a structure. The first of each program is said once; diagnostics builds count the
/// dispatches by program for the report.
///
/// False: the dispatch is dropped ([`drop_unbuilt`]). Its walks read node memory that no
/// build ever writes in the console's layout (the host builds its own structures, and under
/// `LARP_RT=off` nothing builds at all), and on AMD such a walk can run without end: the
/// device removed 0x887A0006 in 6d7fe7745ab9c6d8 (RaytraceVBuffer_..._WithFar) right after
/// this program was said (2026-12-12). Its effect is lost either way: what it would have
/// traced is not there.
pub(crate) fn walks_unbuilt(hash: &str) -> bool {
    let run = !drop_unbuilt();
    if !cfg!(feature = "diagnostics") && opt::said_here(opt::SAID_UNBUILT, hash) {
        return run;
    }
    if !run {
        dropped_unbuilt(hash, 0, "its walks of the console's structures, which nothing builds");
    } else {
        static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if !said.iter().any(|h| h == hash) {
            said.push(hash.to_owned());
            tracing::warn!(
                hash,
                "host ray tracing: a program runs with its walks of the console's structures, which nothing builds"
            );
        }
    }
    #[cfg(feature = "diagnostics")]
    {
        let mut u = UNBUILT.lock().unwrap_or_else(|e| e.into_inner());
        match u.iter_mut().find(|e| e.0 == hash) {
            Some(e) => e.1 += 1,
            None => u.push((hash.to_owned(), 1)),
        }
    }
    run
}

/// [`walks_unbuilt`]'s dispatches since the last report: program, count.
#[cfg(feature = "diagnostics")]
static UNBUILT: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());

// ---- the hooks ----

/// Reads a `T` of title memory (VEH-guarded in-place copy first to avoid
/// `ReadProcessMemory` kernel transitions in hot RT build jobs).
#[inline]
fn read<T: Copy + Default>(at: u64) -> Option<T> {
    if at == 0 {
        return None;
    }
    let mut v = T::default();
    // SAFETY: `v` is plain data of that many bytes; `copy_known` is VEH-guarded.
    if crate::perf_flags::rt_fast_read()
        && crate::safecopy::copy_known(at as *const u8, (&raw mut v).cast::<u8>(), size_of::<T>())
    {
        return Some(v);
    }
    let bytes = unsafe { std::slice::from_raw_parts_mut((&raw mut v).cast::<u8>(), size_of::<T>()) };
    crate::host::read_into(at as *const u8, bytes).then_some(v)
}

/// One structure of a call, as the host builds it.
struct Job {
    dest: u64,
    top: bool,
    flags: u32,
    count: u32,
    /// Bottom level: the geometry descriptions (host addresses).
    geometries: Vec<D3D12_RAYTRACING_GEOMETRY_DESC>,
    /// Bottom level: packed index buffers to decode (geometry, source, triangles, corner swap, ib bytes).
    decodes: Vec<(usize, (u64, u64), u32, bool, u32)>,
    /// Bottom level: quantised positions (vertex format 16) to decode (geometry, source of the
    /// header and vertices, vertices, stride).
    positions: Vec<(usize, (u64, u64), u32, u32)>,
    /// Bottom level: each geometry's 3x4 transform (geometry, title address, its 48 bytes as
    /// read at the call), put in the list's upload memory where the build reads it
    /// ([`place_transforms`]). The title writes a transform only where it makes the record
    /// that holds it (`rt_MakeBvhRecord_Prebuild`, `rt_make_blob_bvh_record`,
    /// `rt_bvh_record_copy`), before it hands the record to the call, in memory of the
    /// coherent heap no object holds; nothing on the GPU but the builder reads it.
    transforms: Vec<(usize, u64, [u32; 12])>,
    /// Top level: the title's instance array (host address, its bias from 16 bytes).
    instances: Option<(u64, u32)>,
    /// Top level: the title address of its instance array (0: none), read for
    /// the instances' active set of a refit ([`instance_activity`]).
    instance_at: u64,
    /// Top level: its instance array's range ([`instance_array`]).
    array: Option<Arc<Range>>,
    /// The host's sizes of the structure, built in full ([`size_job`]).
    info: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO,
    /// The same layout signature is used at placement and when recording.
    geom_sig: u64,
    /// Rehydrates and oversized bottom levels use a slab. Other builds
    /// retain the exact range checked by [`placed`] until recording.
    placement: Placement,
    /// Decided atomically with the write claim, before taking a snapshot.
    reuse_slab: bool,
    /// A build's: its range of the title's scratch buffer, the host address and the bytes
    /// ([`title_scratch`]). `None` for rehydrates and short full-TLAS ranges,
    /// which use the layer's own packed scratch.
    scratch: Option<(u64, u64)>,
    /// Resource validated alongside the title GPU address, before any redirection.
    scratch_buffer: Option<ID3D12Resource>,
    /// Where the title asks for the structure's compacted size (its post-build
    /// descriptions' destinations).
    posts: Vec<u64>,
    /// Top level: the title's instance descriptions as read at the call, for the report.
    #[cfg(feature = "diagnostics")]
    described: Vec<[u32; 16]>,
    /// Bottom level: where each geometry's triangles are in title memory, for the report.
    #[cfg(feature = "diagnostics")]
    sources: Vec<Source>,
}

/// In place of the DLL's `BuildRaytracingAccelerationStructureBatched2X(list, count, descs)`:
/// the title's asks for compacted sizes (the descriptions' post-build information) are
/// answered from the host structures.
///
/// Each structure is built at its destination, in the block of the title's structure memory
/// it lies in, when its host size fits the range the title gave it ([`placed`], decided here,
/// where no lock of the layer is held: the arena's entries take a lock of the title's), with
/// the scratch the title gave it ([`title_scratch`]).
pub(crate) fn built(list: usize, count: u32, descs: *const u8) {
    let count = u64::from(count.min(4096));
    if off() {
        ready();
        answer_off(list, count, descs as u64);
        return;
    }
    let Some(ready) = ready() else { return };
    C[C_CALL_BUILDS].fetch_add(1, Ordering::Relaxed);
    // Every description's scratch address (+0x28): each build's range ends where the next of
    // the call begins.
    let records = Records::read(descs as u64, count);
    let scratches: smallvec::SmallVec<[u64; 32]> = (0..count).map(|i| records.u64(i, 0x28).unwrap_or(0)).collect();
    let ordered_scratches = ordered_scratch_addresses(&scratches);
    let mut after = 0;
    let amd = larp_shader::emit::host_is_amd();
    let mut jobs = Vec::with_capacity(count as usize);
    for i in 0..count {
        let Some(dest) = records.u64(i, 0).filter(|&a| a != 0) else { continue };
        let posts = post_asks(records.u32(i, 0x30), records.u64(i, 0x38));
        if let Some(mut job) = job(dest, records.header(i)) {
            job.posts = posts;
            // Decide before placement and keep this decision through publication.
            let full_tlas = job.top && vendor::full_tlas_builds();
            job.flags = full_build_flags(job.flags, full_tlas);
            size_job(ready, &mut job);
            // An update writes where its source stands and needs the source's bytes (D3D12: "the
            // memory requirement for the output acceleration structure is the same as in the
            // input"), not a full build's: the title updates a compacted structure in the range
            // it allocated at the compacted size. An update with no structure to update is made
            // a full build ([`record_jobs`]) and needs a full build's.
            // In particular a Radeon compaction-flag mismatch promotes the
            // refit to a full build. Place an oversized BLAS in a slab now,
            // while it is safe to consult the title's allocation table.
            let standing = if job.flags & PERFORM_UPDATE != 0 {
                let m = map_read();
                m.as_ref().and_then(|m| m.get(&dest)).and_then(|s| {
                    let flags = resolved_build_flags(job.flags, Some(s.update_source()), job.top, job.geom_sig, amd);
                    (flags & PERFORM_UPDATE != 0).then_some(s.size)
                })
            } else {
                None
            };
            let (need, what) = match standing {
                Some(size) => (size, "an update"),
                None if job.flags & PERFORM_UPDATE != 0 => (job.info.ResultDataMaxSizeInBytes, "a rebuilt structure"),
                None => (job.info.ResultDataMaxSizeInBytes, "a build"),
            };
            let scratch_need = job.scratch_size(standing.is_some());
            let at = scratches[i as usize];
            let next = next_scratch(&ordered_scratches, at, &mut after);
            let Some((scratch, buffer)) = title_scratch(at, next, scratch_need, full_tlas) else {
                let why = if standing.is_none() && job.flags & PERFORM_UPDATE != 0 {
                    "an update without its structure refused for its scratch; need"
                } else {
                    "build refused for its scratch; need"
                };
                crate::rtmiss::note_once(dest, why, scratch_need);
                continue;
            };
            let Some(placement) = placed(dest, need, job.top, what) else { continue };
            job.placement = placement;
            job.scratch = scratch;
            job.scratch_buffer = buffer;
            jobs.push(job);
        }
    }
    record(list, jobs, false);
}

impl Job {
    /// The scratch contents of a full build are private (the parallel
    /// builder may already substitute its own allocation). Different
    /// offsets do not change its output. Keep the old exact-match rule
    /// for updates, which can be promoted and re-sized during recording.
    fn equivalent_scratch(&self, prior: &Job) -> bool {
        if self.scratch == prior.scratch {
            return true;
        }
        if self.flags & PERFORM_UPDATE != 0 || self.info.ScratchDataSizeInBytes != prior.info.ScratchDataSizeInBytes
            || self.info.ResultDataMaxSizeInBytes != prior.info.ResultDataMaxSizeInBytes
        {
            return false;
        }
        [self, prior].iter().all(|job| {
            job.scratch.is_some_and(|(at, len)| {
                let need = job.scratch_size(false);
                at != 0 && at.is_multiple_of(256) && need != 0 && len >= need
                    && disjoint_copy(at, need, job.dest, job.info.ResultDataMaxSizeInBytes)
            })
        })
    }

    /// Requests in one native batch see the same input buffers. Never
    /// carry this proof across a command, a post-build query or an allocation
    /// change. A layout signature alone says nothing about input addresses.
    fn repeats_build(&self, prior: &Job) -> bool {
        if self.dest != prior.dest
            || self.flags != prior.flags || self.top != prior.top || self.count != prior.count
            || !self.posts.is_empty() || !prior.posts.is_empty() || !self.equivalent_scratch(prior)
            || self.flags & ALLOW_COMPACTION != 0 || self.geom_sig != prior.geom_sig
        {
            return false;
        }
        if self.top {
            // A synthetic refit has a per-build refresh cadence and CPU
            // activity snapshot. Leave that sequence intact.
            return self.instances == prior.instances && self.instance_at == prior.instance_at
                && (self.flags & PERFORM_UPDATE != 0 || tl_refit_every().is_none());
        }
        self.transforms == prior.transforms && self.decodes == prior.decodes && self.positions == prior.positions
            && self.geometries.len() == prior.geometries.len()
            && self.geometries.iter().zip(&prior.geometries).all(|(a, b)| {
                if a.Type != D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES || b.Type != a.Type || a.Flags != b.Flags {
                    return false;
                }
                // SAFETY: both geometry unions contain triangle descriptions.
                let (x, y) = unsafe { (a.Anonymous.Triangles, b.Anonymous.Triangles) };
                x.Transform3x4 == y.Transform3x4 && x.IndexFormat == y.IndexFormat && x.VertexFormat == y.VertexFormat
                    && x.IndexCount == y.IndexCount && x.VertexCount == y.VertexCount && x.IndexBuffer == y.IndexBuffer
                    && x.VertexBuffer.StartAddress == y.VertexBuffer.StartAddress
                    && x.VertexBuffer.StrideInBytes == y.VertexBuffer.StrideInBytes
            })
    }

    fn scratch_size(&self, updating: bool) -> u64 {
        if updating { self.info.UpdateScratchDataSizeInBytes } else { self.info.ScratchDataSizeInBytes }
    }

    fn same_block_build(&self, prior: &Job) -> bool {
        self.repeats_build(prior) && matches!((&self.placement, &prior.placement),
            (Placement::Block { resource: a, capacity: x, .. }, Placement::Block { resource: b, capacity: y, .. })
            if a == b && x == y)
    }
}

#[test]
fn identical_full_blas_can_use_distinct_valid_scratch_only() {
    let full = |at| {
        let mut j = job(0x2000, Ok(Header { top: false, flags: 0, count: 0, descs: 0 })).unwrap();
        j.scratch = Some((at, 1024));
        j.info.ResultDataMaxSizeInBytes = 512;
        j.info.ScratchDataSizeInBytes = 512;
        j
    };
    let mut a = full(0x4000);
    let mut b = full(0x5000);
    assert!(a.repeats_build(&b));
    for invalid in [None, Some((0x2000, 512)), Some((0x5001, 1024)), Some((0x5000, 511))] {
        b.scratch = invalid;
        assert!(!a.repeats_build(&b));
    }
    b.scratch = Some((0x5000, 1024));
    b.posts.push(8);
    assert!(!a.repeats_build(&b));
    b.posts.clear();
    a.flags = PERFORM_UPDATE;
    b.flags = PERFORM_UPDATE;
    assert!(!a.repeats_build(&b));
}

#[test]
fn repeat_update_checks_full_inputs_and_excludes_compaction_and_queries() {
    let update = |top| job(256, Ok(Header { top, flags: PERFORM_UPDATE, count: 0, descs: 0 })).unwrap();
    let mut a = update(true);
    let mut b = update(true);
    a.instances = Some((4096, 0));
    assert!(!a.repeats_build(&b));
    b.instances = a.instances;
    assert!(a.repeats_build(&b));
    b.posts.push(8);
    assert!(!a.repeats_build(&b));
    b.posts.clear();
    a.flags |= ALLOW_COMPACTION;
    b.flags = a.flags;
    assert!(!a.repeats_build(&b));
    let mut a = update(false);
    let mut b = update(false);
    let triangle = D3D12_RAYTRACING_GEOMETRY_DESC {
        Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
        ..Default::default()
    };
    a.geometries.push(triangle);
    b.geometries.push(triangle);
    assert!(a.repeats_build(&b));
    a.flags = 0;
    assert!(!a.repeats_build(&b));
    b.flags = 0;
    assert!(a.repeats_build(&b));
    b.transforms.push((0, 32, [1; 12]));
    assert!(!a.repeats_build(&b));
    b.transforms.clear();
    b.scratch = Some((256, 4096));
    assert!(!a.repeats_build(&b));
    b.scratch = None;
    b.geometries[0].Anonymous.Triangles.IndexBuffer = 4096;
    assert!(!a.repeats_build(&b));
}

/// Reject only this build, before changing any standing structure or instance array.
/// A refit promoted to a full build must pass this check again with the full size.
fn checked_title_scratch(gpu: u64, range: u64, need: u64) -> Option<(u64, u64)> {
    let why = if gpu == 0 {
        C_SCRATCH_NONE
    } else if !gpu.is_multiple_of(256) {
        C_SCRATCH_UNALIGNED
    } else if range < need {
        C_SCRATCH_SHORT
    } else {
        return Some((gpu, range));
    };
    C[why].fetch_add(1, Ordering::Relaxed);
    None
}

/// The scratch the title gave the build: its address `at` in the
/// title's scratch buffer (`rt_BuildBvhBatch_dup` hands each build of a batch the next range
/// of it, on 256 bytes, of the size its prebuild returned, the host's), as the host address
/// of the buffer's copy, and the bytes to the next distinct start in the same call
/// (`next`) or to the buffer's end. The title's buffer is memory the card
/// owns (`gbuf_new_rw_transient`: the alias pool or the write-combined heap), whose copy is a
/// buffer in the card's memory with unordered access that nothing copies in or out
/// (`crate::shadow`, `owned_copy`), kept by the list it is used on; between batches that
/// reuse the buffer the title puts an unordered access barrier, as on the console. Refused,
/// counted, when missing, unowned or misaligned. A short range is refused
/// except on a forced full TLAS build, which can use private scratch.
fn title_scratch(
    at: u64, next: Option<u64>, need: u64, full_tlas: bool,
) -> Option<(Option<(u64, u64)>, Option<ID3D12Resource>)> {
    if at == 0 {
        C[C_SCRATCH_NONE].fetch_add(1, Ordering::Relaxed);
        return None;
    }
    let Some(copy) = crate::shadow::find(at, 1).filter(|c| c.owned()) else {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                at = format_args!("{at:#x}"),
                "host ray tracing: a build's scratch is not in memory the card owns; refused"
            );
        });
        C[C_SCRATCH_NOT_OWNED].fetch_add(1, Ordering::Relaxed);
        return None;
    };
    let left = copy.left(at);
    let range = next.map_or(left, |end| (end - at).min(left));
    let gpu = copy.gpu(at);
    if private_tlas_scratch(full_tlas, gpu, range, need) {
        return Some((None, None));
    }
    let scratch = checked_title_scratch(gpu, range, need)?;
    let buffer = narrow_rt_barriers_on().then(|| copy.buffer.clone());
    COPIES.with(|c| c.borrow_mut().push((copy, at, range)));
    Some((Some(scratch), buffer))
}

// A Radeon refit can hang even with a matching source (#3699). Preserve
// ALLOW_UPDATE and every other flag used to size the full build.
fn full_build_flags(flags: u32, full_tlas: bool) -> u32 {
    if full_tlas { flags & !PERFORM_UPDATE } else { flags }
}

fn private_tlas_scratch(full_tlas: bool, gpu: u64, range: u64, need: u64) -> bool {
    full_tlas && gpu != 0 && gpu.is_multiple_of(256) && range < need
}

fn update_scratch(full_tlas: bool, full: u64, update: u64) -> u64 {
    if full_tlas { update.max(full) } else { update }
}

fn ordered_scratch_addresses(addresses: &[u64]) -> std::borrow::Cow<'_, [u64]> {
    if addresses.is_sorted() {
        return std::borrow::Cow::Borrowed(addresses);
    }
    let mut sorted = addresses.to_vec();
    sorted.sort_unstable();
    std::borrow::Cow::Owned(sorted)
}

/// The borrowed slice is in call order. Walk it once, including records
/// whose jobs were refused. Only out-of-order calls need binary searches.
fn next_scratch(sorted: &std::borrow::Cow<'_, [u64]>, at: u64, after: &mut usize) -> Option<u64> {
    if matches!(sorted, std::borrow::Cow::Borrowed(_)) {
        while sorted.get(*after).is_some_and(|&start| start <= at) {
            *after += 1;
        }
    } else {
        *after = sorted.partition_point(|&start| start <= at);
    }
    sorted.get(*after).copied()
}

// Adapted from larp-more-better v0.6.3 (GPL-3.0-or-later). Snapshot the
// 80-byte records once. A failed bulk read falls back to individual fields.
struct Records {
    at: u64,
    words: Option<smallvec::SmallVec<[u64; 20]>>,
}

impl Records {
    fn read(at: u64, count: u64) -> Self {
        let mut words = smallvec::SmallVec::<[u64; 20]>::from_elem(0, (count * 10) as usize);
        // SAFETY: plain data of that many bytes.
        let bytes = unsafe { std::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), words.len() * 8) };
        let read = at >= 0x1_0000
            && at.checked_add(bytes.len() as u64).is_some()
            && !bytes.is_empty()
            && ((crate::perf_flags::rt_fast_read()
                && crate::safecopy::copy_known(at as *const u8, bytes.as_mut_ptr(), bytes.len()))
                || crate::host::read_into(at as *const u8, bytes));
        Records { at, words: read.then_some(words) }
    }

    fn header(&self, i: u64) -> Result<Header, Refusal> {
        if self.words.is_none() {
            return header(self.at.checked_add(i * 80 + 8).ok_or(Refusal::Unreadable)?);
        }
        let word = |off| self.u32(i, off).ok_or(Refusal::Unreadable);
        checked_header(word(8)?, word(12)?, word(16)?, word(20)?, self.u64(i, 24).ok_or(Refusal::Unreadable)?)
    }

    /// The `u64` at `off` (on 8 bytes) of description `i`.
    fn u64(&self, i: u64, off: u64) -> Option<u64> {
        match &self.words {
            Some(w) => w.get((i * 10 + off / 8) as usize).copied(),
            None => read::<u64>(self.at.checked_add(i * 80 + off)?),
        }
    }

    /// The `u32` at `off` (on 4 bytes) of description `i`.
    fn u32(&self, i: u64, off: u64) -> Option<u32> {
        match &self.words {
            Some(_) => self.u64(i, off & !7).map(|v| (v >> (8 * (off & 4))) as u32),
            None => read::<u32>(self.at.checked_add(i * 80 + off)?),
        }
    }
}

/// The compacted-size asks of an 80-byte build description, by its post-build descriptions'
/// count (+0x30) and pointer (+0x38) (each D3D12's 16 bytes, the destination then the info
/// type); none where either could not be read. Asks of another type are counted and not
/// answered (the first of each type said once).
fn post_asks(n: Option<u32>, at: Option<u64>) -> Vec<u64> {
    let (Some(n), Some(at)) = (n, at) else { return Vec::new() };
    let mut asks = Vec::new();
    for p in 0..u64::from(n.min(16)) {
        let (Some(dest), Some(kind)) = (read::<u64>(at + p * 16), read::<u32>(at + p * 16 + 8)) else { continue };
        if dest == 0 {
            continue;
        }
        if kind == D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE.0 as u32 {
            C[C_POST_ASKED].fetch_add(1, Ordering::Relaxed);
            asks.push(dest);
            continue;
        }
        C[C_POST_OTHER_TYPE].fetch_add(1, Ordering::Relaxed);
        static SAID: Mutex<Vec<u32>> = Mutex::new(Vec::new());
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if !said.contains(&kind) {
            said.push(kind);
            tracing::warn!(
                kind,
                dest = format_args!("{dest:#x}"),
                "host ray tracing: the title asks for post-build information of a type other \
                 than the compacted size; not answered"
            );
        }
    }
    asks
}

/// Answers compacted-size requests on the same submission without recording a BVH build.
fn answer_off(list: usize, count: u64, descs: u64) {
    let asks: Vec<_> = (0..count)
        .map(|i| descs + i * 80)
        .filter(|&d| read::<u64>(d).is_some_and(|dest| dest != 0))
        .flat_map(|d| post_asks(read(d + 0x30), read(d + 0x38)))
        .collect();
    if asks.is_empty() {
        return;
    }
    let done = crate::list::with_recording(list as crate::object::This, |l, _| {
        for dest in asks {
            if crate::pieces::holds(dest, 8) {
                crate::pieces::refused(crate::pieces::Refused::PostBuild, dest, 8);
                continue;
            }
            if !crate::regions::owned(dest as usize, 8) {
                C[C_POST_NO_COPY].fetch_add(1, Ordering::Relaxed);
                continue;
            }
            crate::bufobj::destination(dest as usize, 8);
            l.defer_write(dest as *mut u8, crate::queue::Written::Value(OFF_SIZE), 8);
            SLOTS.insert(dest, PostAnswer::Off);
            C[C_POST_GIVEN].fetch_add(1, Ordering::Relaxed);
        }
    });
    if done.is_none() {
        C[C_NO_LIST].fetch_add(1, Ordering::Relaxed);
    }
}

/// In place of the DLL's `RehydrateRaytracingAccelerationStructureBatched2X(list, count, descs,
/// cpu)`: full builds from the descriptions' inputs. Diagnostics builds also count the opaque
/// bits of the dehydrated leaves against the geometries' flags ([`leaf_flags`]).
pub(crate) fn rehydrated(list: usize, count: u32, descs: *const u8, cpu: *const u64) {
    if off() {
        ready();
        return;
    }
    let Some(ready) = ready() else { return };
    C[C_CALL_REHYDRATES].fetch_add(1, Ordering::Relaxed);
    #[cfg(not(feature = "diagnostics"))]
    let _ = cpu;
    let mut jobs = Vec::new();
    // (the description's index, its address, its destination)
    let dests: Vec<(u64, u64, u64)> = (0..u64::from(count.min(4096)))
        .filter_map(|i| {
            let d = descs as u64 + i * 48;
            read::<u64>(d).filter(|&a| a != 0).map(|dest| (i, d, dest))
        })
        .collect();
    // A rehydrate where a structure stands: the title rehydrates a blob again while its
    // resource is loaded (or names one where its memory was not seen taken back).
    let over = map_read().as_ref().map_or(0, |m| dests.iter().filter(|e| m.contains_key(&e.2)).count());
    C[C_REHYDRATE_OVER].fetch_add(over as u64, Ordering::Relaxed);
    for (i, d, dest) in dests {
        #[cfg(not(feature = "diagnostics"))]
        let _ = i;
        if let Some(mut job) = job(dest, header(d + 8)) {
            job.flags = rehydrate_flags(job.flags, job.top, ready.rt_host.compact_prebuilt_rt);
            size_job(ready, &mut job);
            #[cfg(feature = "diagnostics")]
            leaf_flags(&job, d, cpu as u64, i);
            jobs.push(job);
        }
    }
    record(list, jobs, true);
}

// Prebuilt compaction adapted from ka1qux's Clancy (0d66ded8f507).
// A producer's write claim covers every replay. Only after it is gone may
// we read the final size and protect its range against in-place rebuilds.
fn rehydrate_flags(flags: u32, top: bool, enabled: bool) -> u32 {
    let flags = flags & !PERFORM_UPDATE;
    if enabled && !top && flags & ALLOW_UPDATE == 0 { flags | ALLOW_COMPACTION } else { flags }
}

fn can_reuse_slab(
    reuse_slab: bool, source_top: Option<bool>, top: bool, updating: bool,
    lease_title: bool, rehydrate: bool, len: u64, required: u64,
) -> bool {
    reuse_slab && source_top == Some(top) && (updating || (lease_title != rehydrate && len >= required))
}

fn worthwhile(size: u64, len: u64) -> bool {
    size != 0 && size.checked_next_multiple_of(256).is_some_and(|n| n <= len - len.div_ceil(10))
}

fn candidate<'a>(v: &'a Versions, active: Option<&CopyAccess>) -> Option<&'a Arc<Generation>> {
    let g = v.standing()?;
    if !uncompacted(g) || active.is_some_and(|a| !a.can_compact()) {
        return None;
    }
    Some(g)
}

/// Only for a retained stable producer (candidate or stable_copy). Its
/// query will never be written again. Read the mapped bytes outside both
/// registry locks and carry the answer through allocation and revalidation.
fn final_size(g: &Generation) -> Option<u64> {
    let cached = g.final_size.load(Ordering::Relaxed);
    if cached != 0 {
        return Some(cached);
    }
    let size = g.compacted_size()?;
    g.final_size.store(size, Ordering::Relaxed);
    Some(size)
}

struct Compaction {
    name: u64,
    from_build: u64,
    old: Arc<Lease>,
    new: Arc<Lease>,
    size: u64,
    landed: std::sync::atomic::AtomicBool,
}

impl Drop for Compaction {
    fn drop(&mut self) {
        // Last owner, including every retirement of a replayed list.
        if !*self.landed.get_mut() {
            ABANDONED.fetch_add(1, Ordering::Relaxed);
        }
    }
}

struct Landed(Vec<Arc<Compaction>>);

impl Drop for Landed {
    fn drop(&mut self) {
        let mut replaced = Vec::with_capacity(self.0.len());
        let (mut from, mut to) = (0, 0);
        {
            let mut guard = map();
            let Some(m) = guard.as_mut() else { return };
            let active = COPY_ACCESS.lock().unwrap_or_else(|e| e.into_inner());
            for c in &self.0 {
                let Some(v) = m.get_mut(&c.name) else { continue };
                let Some(g) = v.standing().filter(|g| g.build == c.from_build) else { continue };
                // A writer can have sized against g without publishing its
                // pending generation yet. A copy may also have pinned the
                // source after our claim. Preserve both snapshots.
                if active.get(&c.name).is_some_and(|a| !a.can_land()) {
                    continue;
                }
                let data = Structure {
                    resource: c.new.resource.clone(),
                    gpu: c.new.gpu,
                    size: c.size,
                    lease: Some(c.new.clone()),
                    span: None,
                    top: false,
                    updatable: false,
                    build_flags: g.build_flags,
                    geom_sig: g.geom_sig,
                    holds: None,
                    range: g.range.clone(),
                    ranges: None,
                    compactable: false,
                    compacted: None,
                    refitted: false,
                    updated: None,
                };
                let old = v.land(c.from_build, data).expect("same standing build under MAP");
                change_uncompacted(&mut m.uncompacted, c.name, Some(&old), None);
                from += old.size;
                to += c.size;
                replaced.push(old);
                c.landed.store(true, Ordering::Relaxed);
                crate::rtmiss::note(c.name, "compacted to", c.size);
                mark_live_dirty(c.name);
            }
            if !replaced.is_empty() {
                BOTTOMS.fetch_add(1, Ordering::Release);
            }
        }
        drop_evicted_parts();
        if !replaced.is_empty() {
            COMPACTED.fetch_add(replaced.len() as u64, Ordering::Relaxed);
            COMPACTED_FROM.fetch_add(from, Ordering::Relaxed);
            COMPACTED_TO.fetch_add(to, Ordering::Relaxed);
            // Later flights may have read the old table during the copy.
            crate::host::retire(replaced);
        }
    }
}

fn compact_most(figures: Option<crate::cardmem::Figures>) -> usize {
    static LIMIT: OnceLock<Option<usize>> = OnceLock::new();
    LIMIT.get_or_init(|| std::env::var("LARP_RT_COMPACT_MOST").ok()?.trim().parse().ok())
        .unwrap_or_else(|| default_compact_most(figures))
}

/// The card's use is over its target (a zero budget gives no signal).
fn compact_over_target(figures: Option<crate::cardmem::Figures>) -> bool {
    figures.is_some_and(|f| f.budget != 0 && f.used > f.target())
}

fn default_compact_most(figures: Option<crate::cardmem::Figures>) -> usize {
    if compact_over_target(figures) { 256 } else { 64 }
}

/// Compacted bytes the prebuilt compaction copies of one frame may write:
/// a streaming burst (a dusk or night change of the lit set) can make dozens
/// of large bottom levels compactable at once, and the copy count alone let
/// 64 of them into one frame's first top-level recording. Paced,
/// the same copies spread over the next frames; over the card's target the
/// memory they give back wins, so the pace is four times faster.
const COMPACT_BYTES: u64 = 16 << 20;
const COMPACT_BYTES_OVER_TARGET: u64 = 64 << 20;

fn compact_bytes_most(figures: Option<crate::cardmem::Figures>) -> u64 {
    if compact_over_target(figures) { COMPACT_BYTES_OVER_TARGET } else { COMPACT_BYTES }
}

/// The compacted bytes a walk may still take ([`compact_budget`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CompactBytes {
    left: u64,
    /// Nothing was reserved yet this frame: its first copy goes even over
    /// `left`, so a structure larger than the whole budget is not starved.
    fresh: bool,
}

impl CompactBytes {
    /// Whether a copy of `size` compacted bytes fits after `spent` of them.
    fn admits(self, spent: u64, size: u64) -> bool {
        spent.saturating_add(size) <= self.left || (self.fresh && spent == 0)
    }
}

/// Test membership under the same read guard used by the walk or claim.
fn compaction_map() -> Option<std::sync::RwLockReadGuard<'static, Option<Structures>>> {
    let guard = map_read();
    guard.as_ref().is_some_and(|m| !m.uncompacted.is_empty()).then_some(guard)
}

/// Once the whole index has been inspected, leave pending or replayable
/// producers alone until the next frame, even with many TLAS recordings.
static DRAINED_FRAME: AtomicU64 = AtomicU64::new(u64::MAX);

/// Bound the walk as well as the copy count. Continue after the last name
/// inspected so a large stable map or a failing allocation cannot starve
/// later entries. Retained immutable generations permit unlocked size reads.
/// A candidate over the byte allowance ends the walk there, and the next
/// walk starts at it, so a paced copy is the first one taken next frame.
fn candidates(most: usize, bytes: CompactBytes, frame: u64) -> Vec<(u64, u64, u64, bool)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut found = Vec::new();
    if most == 0 || (!bytes.fresh && bytes.left == 0) {
        return found;
    }
    let mut spent = 0u64;
    // Do not pin the entire backlog during a burst. Reserve before
    // taking either lock and resume at the next uninspected name.
    let batch = most.clamp(64, 1024);
    let mut sources = Vec::with_capacity(batch);
    let Some(guard) = compaction_map() else {
        DRAINED_FRAME.store(frame, Ordering::Relaxed);
        return found;
    };
    let Some(m) = guard.as_ref() else { return found };
    let active = COPY_ACCESS.lock().unwrap_or_else(|e| e.into_inner());
    let start = NEXT.load(Ordering::Relaxed);
    let mut next = start;
    let names = &m.uncompacted;
    let limit = most.max(1024);
    let mut drained = names.len() <= limit;
    for &name in names.range(start..).chain(names.range(..start)).take(limit) {
        next = name.wrapping_add(1);
        let v = &m[&name];
        if let Some(g) = candidate(v, active.get(&name)) {
            let size = g.final_size.load(Ordering::Relaxed);
            if size == 0 || g.lease.as_ref().is_some_and(|l| worthwhile(size, l.len)) {
                sources.push((name, g.clone()));
                if sources.len() == batch {
                    drained = false;
                    break;
                }
            }
        }
    }
    drop(active);
    drop(guard);
    for (name, g) in sources {
        let old = g.lease.as_ref().expect("candidate holds a lease");
        if let Some(size) = final_size(&g).filter(|&n| worthwhile(n, old.len)) {
            if !bytes.admits(spent, size) {
                next = name;
                drained = true;
                break;
            }
            spent += size;
            found.push((name, g.build, size, old.title));
            if found.len() == most {
                next = name.wrapping_add(1);
                drained = false;
                break;
            }
        }
    }
    NEXT.store(next, Ordering::Relaxed);
    // A byte-limited walk also stops here: its next candidate only fits
    // next frame. The cursor still gives that copy first chance then.
    if drained {
        DRAINED_FRAME.store(frame, Ordering::Relaxed);
    }
    found
}

fn claim_compactions(
    access: &mut ListAccess,
    taken: &[(u64, u64, u64, Arc<Lease>)],
) -> Vec<Arc<Compaction>> {
    let mut copies = Vec::with_capacity(taken.len());
    if taken.is_empty() {
        return copies;
    }
    let Some(guard) = compaction_map() else { return copies };
    let Some(m) = guard.as_ref() else { return copies };
    let mut active = COPY_ACCESS.lock().unwrap_or_else(|e| e.into_inner());
    for &(name, from_build, size, ref new) in taken {
        let Some(v) = m.get(&name).filter(|v| v.build == from_build) else { continue };
        let Some(g) = candidate(v, active.get(&name)) else { continue };
        let Some(old) = g.lease.as_ref() else { continue };
        if g.final_size.load(Ordering::Relaxed) != size || !worthwhile(size, old.len)
            || size > new.len || old.title != new.title {
            continue;
        }
        let disjoint = disjoint_copy(old.gpu, old.len, new.gpu, new.len);
        debug_assert!(disjoint, "overlapping live structure leases");
        if disjoint && access.compact(&mut active, name) {
            copies.push(Arc::new(Compaction {
                name, from_build, old: old.clone(), new: new.clone(), size, landed: false.into(),
            }));
        }
    }
    copies
}

/// A frame and the prebuilt compaction copies and compacted bytes it has
/// spent ([`compact_budget`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CompactFrame {
    frame: u64,
    copies: usize,
    bytes: u64,
}

static COMPACT_FRAME: Mutex<CompactFrame> = Mutex::new(CompactFrame { frame: u64::MAX, copies: 0, bytes: 0 });

/// Prebuilt compaction copies `most` a frame, not a top-level recording: a
/// busy route records 25 of them a frame, and each walked at least 1024 names
/// of the map under its read lock (blocking publishers on other recording
/// threads) and could add `most` copies of its own ahead of its builds. The
/// whole budget, copies and compacted bytes ([`COMPACT_BYTES`]), is reserved
/// here; [`compact_refund`] gives back what the walk did not take. A copy
/// abandoned for its allocation stays spent (it is retried the next frame).
fn compact_budget(state: &mut CompactFrame, frame: u64, most: usize, most_bytes: u64) -> (usize, CompactBytes) {
    if state.frame != frame {
        *state = CompactFrame { frame, copies: 0, bytes: 0 };
    }
    let fresh = state.copies == 0 && state.bytes == 0;
    let copies = most.saturating_sub(state.copies);
    if copies == 0 {
        return (0, CompactBytes { left: 0, fresh });
    }
    let left = most_bytes.saturating_sub(state.bytes);
    state.copies += copies;
    state.bytes += left;
    (copies, CompactBytes { left, fresh })
}

fn compact_refund(state: &mut CompactFrame, frame: u64, copies: usize, bytes: u64) {
    if state.frame == frame {
        state.copies = state.copies.saturating_sub(copies);
        state.bytes = state.bytes.saturating_sub(bytes);
    }
}

fn compact_prebuilt(l: &HostList, l4: &ID3D12GraphicsCommandList4) {
    let frame = crate::frame::current();
    if DRAINED_FRAME.load(Ordering::Relaxed) == frame {
        return;
    }
    let figures = crate::cardmem::figures();
    let (budget, bytes) = compact_budget(
        &mut COMPACT_FRAME.lock().unwrap_or_else(|e| e.into_inner()),
        frame,
        compact_most(figures),
        compact_bytes_most(figures),
    );
    // (no lock held across the walk: it takes MAP and COPY_ACCESS)
    if budget == 0 {
        return;
    }
    let mut found = candidates(budget, bytes, frame);
    let spent: u64 = found.iter().map(|c| c.2).sum();
    // Fit the large results first, then fill the holes with smaller ones.
    // Selection and pacing remain in cursor order.
    found.sort_unstable_by_key(|c| std::cmp::Reverse(c.2));
    let count = found.len();
    let mut taken = Vec::with_capacity(count);
    let shared_max = if count == 0 { 0 } else { slab_own(slab_size(tight_vram())) };
    while taken.len() < count {
        let start = taken.len();
        if found[start].2 <= shared_max {
            slabs().compact_run(&found[start..], &mut taken, shared_max);
            if taken.len() != start {
                continue;
            }
        }
        let (name, build, size, title) = found[start];
        // May allocate a new slab. Never hold MAP or COPY_ACCESS here.
        let Some(new) = Lease::take_in(SlabPool::Compact, size, title) else {
            ABANDONED.fetch_add(1, Ordering::Relaxed);
            break;
        };
        taken.push((name, build, size, Arc::new(new)));
    }
    let mut access = ListAccess::new(l.id());
    let copies = claim_compactions(&mut access, &taken);
    // Don't allow another recording to pick the same sources between
    // selection and claim. Failed claims remain charged to this frame.
    compact_refund(
        &mut COMPACT_FRAME.lock().unwrap_or_else(|e| e.into_inner()),
        frame,
        budget - count,
        bytes.left.saturating_sub(spent),
    );
    if taken.len() != copies.len() {
        ABANDONED.fetch_add((taken.len() - copies.len()) as u64, Ordering::Relaxed);
    }
    drop(taken);
    if copies.is_empty() {
        return;
    }
    C[C_PREBUILT_COPIES].fetch_add(copies.len() as u64, Ordering::Relaxed);
    let before = scoped_uav_barriers(copies.iter().flat_map(|c| [&c.old.resource, &c.new.resource]));
    let after = scoped_uav_barriers(copies.iter().map(|c| &c.new.resource));
    crate::host::trail(|| {
        let from: u64 = copies.iter().map(|c| c.old.len).sum();
        let to: u64 = copies.iter().map(|c| c.size).sum();
        format!("prebuilt BLAS compaction: {} copies, {from} to {to} bytes", copies.len())
    });
    l.flush_pending_barriers();
    l.note_rt_write();
    // SAFETY: open list, disjoint leases held through every execution.
    // The writer and compaction claims keep each source immutable.
    unsafe {
        l4.ResourceBarrier(&before);
        for c in &copies {
            l4.CopyRaytracingAccelerationStructure(
                c.new.gpu, c.old.gpu, D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT,
            );
        }
        l4.ResourceBarrier(&after);
    }
    l.note_gpu_work();
    l.hold(Box::new(access));
    l.hold(Box::new(copies.clone()));
    l.defer_host(move || crate::host::retire(Landed(copies.clone())));
}

/// In place of the DLL's `CopyRaytracingAccelerationStructure(list, dest, source, mode)`: a
/// copy in the compacting mode (D3D12's, 1) of a source built with `ALLOW_COMPACTION` whose
/// compacted size is final after the producer has retired compacts to that size unless
/// [`RtHost::keep_whole`] applies. Any other copy is a clone, counted by why.
/// The copy is made at its destination, in its block, when
/// its size fits the range the title gave it ([`placed`]).
pub(crate) fn copied(list: usize, dest: u64, source: u64, mode: u32) {
    if off() {
        ready();
        return;
    }
    let Some(ready) = ready() else { return };
    const COMPACT: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT.0 as u32;
    const CLONE: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_CLONE.0 as u32;
    C[C_CALL_COPIES].fetch_add(1, Ordering::Relaxed);
    // All DXR copies need disjoint ranges. Do not evict a self-copy source.
    if dest == source {
        return;
    }
    if mode != COMPACT && mode != CLONE {
        C[C_COPY_OTHER_MODE].fetch_add(1, Ordering::Relaxed);
        static SAID: Mutex<Vec<u32>> = Mutex::new(Vec::new());
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if !said.contains(&mode) {
            said.push(mode);
            tracing::warn!(
                mode,
                "host ray tracing: a structure copy of a mode other than clone and compact; made as a clone"
            );
        }
    }
    // Size against a retained generation, then guarantee its execution order
    // under MAP and COPY_ACCESS before encoding either native copy.
    // Never hold MAP over the title's arena entries ([`placed`]).
    let snapshot = map_read().as_ref().and_then(|m| m.get(&source)).map(|versions| {
        let from = versions.latest().unwrap().clone();
        let access = COPY_ACCESS.lock().unwrap_or_else(|e| e.into_inner());
        (from, stable_copy(versions, access.get(&source)))
    });
    let sized = snapshot.map(|(from, stable)| {
        let keep_whole = ready.rt_host.keep_whole(from.updatable);
        let plan = copy_plan(
            stable.then_some(from.as_ref()),
            from.size,
            mode == COMPACT && from.compactable,
            keep_whole,
            final_size,
        );
        let reason = (mode == COMPACT && plan.compact.is_none()).then(|| from.clone_reason(keep_whole));
        if let Some(why) = reason {
            C[why].fetch_add(1, Ordering::Relaxed);
            if why == C_COMPACT_UNREAD && !stable {
                C[C_COMPACT_UNSTABLE].fetch_add(1, Ordering::Relaxed);
            }
        }
        (plan, from, reason)
    });
    let Some((CopyPlan { compact, size, keep_query }, from, reason)) = sized else {
        C[C_COPY_WITHOUT].fetch_add(1, Ordering::Relaxed);
        discard(dest);
        return;
    };
    // At the destination, in its block, when it fits the range the title gave it.
    let Some(placement) = placed(dest, size, from.top, if compact.is_some() { "a compaction copy" } else { "a copy" }) else {
        return;
    };
    let (resource, gpu, span, lease) = match placement {
        Placement::Block { resource, span, .. } => (resource, dest, span, None),
        Placement::Slab => {
            let pool = if compact.is_some() { SlabPool::Compact } else { SlabPool::Staging };
            let Some(lease) = Lease::take_in(pool, size, true).map(Arc::new) else {
                discard(dest);
                return;
            };
            (lease.resource.clone(), lease.gpu, None, Some(lease))
        }
    };
    if !disjoint_copy(from.gpu, from.size, gpu, size) {
        crate::rtmiss::note(dest, "copy refused, its source overlaps it; source", source);
        return;
    }
    let previous = current(dest);
    // A copied TLAS and its later in-place builds must use the same pool
    // address, including when the first consumer was recorded before a refit.
    let range = from.range.as_ref().and_then(|f| {
        if from.top {
            instance_array(dest, f.len)
        } else {
            previous.as_ref().filter(|s| !s.top).and_then(|s| s.range.clone())
                .filter(|r| r.len >= f.len).or_else(|| allocate(f.len, f.triangles, false))
        }
    });
    if from.top && from.range.is_some() && range.is_none() {
        discard_previous(dest, previous.as_ref());
        return;
    }
    let done = crate::list::with_recording(list as crate::object::This, |l, state| {
        let Ok(l4) = l.list.cast::<ID3D12GraphicsCommandList4>() else {
            discard_previous(dest, previous.as_ref());
            return;
        };
        let (from_gpu, top, holds) = (from.gpu, from.top, from.holds.clone());
        let (build_flags, geom_sig) = (from.build_flags, from.geom_sig);
        // A compacted structure takes updates as its source did (D3D12 keeps in it what an
        // update needs while ALLOW_UPDATE is set, and an update's output needs its input's
        // bytes: the title updates it in place, in the range of the compacted size) and is not
        // compacted again. A clone keeps the flags, but only stable size queries; an
        // unread spill may query its own ([`Structure::spill_query`]).
        let clone_post = from.spill_query(reason, lease.is_some() && ready.rt_host.compact_prebuilt_rt, post_build);
        let (updatable, compactable, compacted, updated) = match compact {
            Some(_) => (from.updatable, false, None, None),
            None if keep_query && clone_post.is_none() => {
                (from.updatable, from.compactable, from.compacted.clone(), from.updated.clone())
            }
            None => (from.updatable, from.compactable, clone_post.clone().map(|p| (p, 0)), None),
        };
        let from_resource = from.resource.clone();
        let from_range = from.range.clone();
        let mut recording = Recordings::default();
        let mut access = ListAccess::new(l.id());
        {
            let mut guard = map();
            let Some(m) = guard.as_mut() else { return };
            // Same VA, flags and size are insufficient after free/reuse. Keep
            // the source generation used for sizing, including all BLAS holds.
            if m.get(&dest).map(|s| s.build) != previous.as_ref().map(|s| s.build) {
                crate::rtmiss::note(dest, "copy refused, another build came between; source", source);
                return;
            }
            let Some(src) = m.get(&source).filter(|s| s.build == from.build) else {
                C[C_COPY_WITHOUT].fetch_add(1, Ordering::Relaxed);
                drop(guard);
                discard_previous(dest, previous.as_ref());
                return;
            };
            if compact.is_some_and(|size| src.final_size.load(Ordering::Relaxed) != size) {
                drop(guard);
                discard_previous(dest, previous.as_ref());
                return;
            }
            if !access.copy(source, src, dest) {
                C[C_COPY_WITHOUT].fetch_add(1, Ordering::Relaxed);
                return;
            }
            recording.prior.push(from.clone());
            let kind = recording.put(m, dest, access.list, Structure {
                resource: resource.clone(),
                gpu,
                size,
                lease,
                span,
                top,
                updatable,
                build_flags,
                geom_sig,
                holds,
                range: range.clone(),
                ranges: from.ranges.clone(),
                compactable,
                compacted,
                refitted: from.refitted,
                updated,
            });
            access.recorded(dest, kind);
        }
        l.hold(Box::new(access));
        let how = if compact.is_some() {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT
        } else {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_CLONE
        };
        // Scoped UAV barriers for CopyRaytracingAccelerationStructure + optional pool copy
        // so unrelated graphics/compute UAVs are not serialized across the GPU: always
        // `from`, `dest` when distinct from `from` (ordering against prior reads/writes
        // to a reused destination buffer on the same list), and `pool` when the positions
        // copy dispatch runs (RAW/WAR on `ready.copies._pool`).
        let copy_positions = from_range.is_some() && range.is_some();
        let (pre_targets, pre_len) = pre_copy_uav_targets(
            &from_resource,
            &resource,
            copy_positions.then_some(&ready.copies._pool),
        );
        let pre_barriers = pre_targets.map(pool_uav_barrier);
        // SAFETY: an open list; both structures (and the process-lifetime positions pool)
        // live while the list holds them.
        l.flush_pending_barriers();
        l.note_rt_write();
        unsafe {
            let _driver = larp_tracy::zone!("driver: a structure's copy recorded");
            l4.ResourceBarrier(&pre_barriers[..pre_len]);
            l4.CopyRaytracingAccelerationStructure(gpu, from_gpu, how);
        }
        if let (Some(f), Some(r)) = (&from_range, &range) {
            let copies = &ready.copies;
            copies.copy.bind(l);
            let quads = (f.len / 16) as u32;
            let groups = quads.div_ceil(64).clamp(1, MOST_GROUPS);
            // SAFETY: an open list; the pool lives as long as the process, both ranges while
            // the list holds them.
            unsafe {
                let constants = [f.at as u32, r.at as u32, quads, groups * 64];
                l.list.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
                l.list.SetComputeRootUnorderedAccessView(1, copies.gpu);
                l.list.Dispatch(groups, 1, 1);
            }
            l.hold(Box::new([f.clone(), r.clone()]));
            state.host_compute_lost();
            POS[X_COPIED].fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: an open list; targeted UAV barriers on the written AS (and positions pool if copied).
        unsafe {
            if copy_positions {
                l4.ResourceBarrier(&[pool_uav_barrier(&resource), pool_uav_barrier(&ready.copies._pool)]);
            } else {
                l4.ResourceBarrier(&[pool_uav_barrier(&resource)]);
            }
        }
        if let Some(post) = clone_post {
            // The destination UAV barrier above orders the clone before the query. The
            // post-build buffer is CPU mapped, as the builds' is ([`post_build`]).
            // SAFETY: an open list; both resources are held through its reset, and the one
            // qword belongs to this clone alone, on a replay too.
            unsafe {
                l4.ResourceBarrier(&[transition(
                    &post.resource, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                )]);
                l4.EmitRaytracingAccelerationStructurePostbuildInfo(
                    &D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC {
                        DestBuffer: post.resource.GetGPUVirtualAddress(),
                        InfoType: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE,
                    },
                    &[gpu],
                );
                l4.ResourceBarrier(&[transition(
                    &post.resource, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE,
                )]);
            }
            l.hold(Box::new(post));
        }
        recording.attach(l);
        if let Some(n) = compact {
            C[C_COMPACTED].fetch_add(1, Ordering::Relaxed);
            C[C_COMPACTED_FROM].fetch_add(from.size, Ordering::Relaxed);
            C[C_COMPACTED_TO].fetch_add(n, Ordering::Relaxed);
        }
        C[C_COPIES].fetch_add(1, Ordering::Relaxed);
        #[cfg(feature = "diagnostics")]
        if top {
            with(&TOPS, |m| {
                if let Some(d) = m.get(&source).cloned() {
                    m.insert(dest, d);
                }
            });
        } else {
            with(&MADE, |m| {
                let geometries = m.get(&source).map(|f| f.geometries.clone()).unwrap_or_default();
                m.insert(dest, Made { how: format!("copied from {source:#x}"), geometries });
            });
        }
    });
    if done.is_none() {
        C[C_NO_LIST].fetch_add(1, Ordering::Relaxed);
    }
}

/// The host form of the D3D12 inputs at `inputs` (type, flags, count, layout, pointer) for a
/// structure at `dest`; `None` (the structure loses any host structure it had) when refused.
fn job(dest: u64, inputs: Result<Header, Refusal>) -> Option<Job> {
    let refuse = |r: Refusal| -> Option<Job> {
        r.count();
        discard(dest);
        None
    };
    let Header { top, flags, count, descs: at } = match inputs {
        Ok(h) => h,
        Err(r) => return refuse(r),
    };
    let mut job = Job {
        dest,
        top,
        flags,
        count,
        geometries: Vec::new(),
        decodes: Vec::new(),
        positions: Vec::new(),
        transforms: Vec::new(),
        instances: None,
        instance_at: 0,
        array: None,
        info: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default(),
        geom_sig: 0,
        placement: Placement::Slab,
        reuse_slab: false,
        scratch: None,
        scratch_buffer: None,
        posts: Vec::new(),
        #[cfg(feature = "diagnostics")]
        described: Vec::new(),
        #[cfg(feature = "diagnostics")]
        sources: Vec::new(),
    };
    if count == 0 {
        return Some(job);
    }
    if top {
        // 64-byte instance descriptions in title memory.
        let len = u64::from(count) * 64;
        let Some(copy) = crate::shadow::find(at, len).filter(|c| c.left(at) >= len) else {
            return refuse(Refusal::NoCopy);
        };
        let gpu = copy.gpu(at);
        if gpu % 4 != 0 {
            return refuse(Refusal::Alignment);
        }
        job.instances = Some((gpu, (gpu & 15) as u32));
        // The CPU cannot certify what INSTANCES will read from a GPU-only
        // source or a range with shader writes still pending. Keep the GPU
        // input, but don't seed or perform a synthetic refit from it.
        if tl_refit_every().is_some() && !copy.owned() && !copy.writes_stay() && !copy.writes_pending() {
            job.instance_at = at;
        }
        #[cfg(feature = "diagnostics")]
        {
            let mut d = vec![[0u32; 16]; count.min(1 << 16) as usize];
            // SAFETY: plain data of that many bytes.
            let bytes = unsafe { std::slice::from_raw_parts_mut(d.as_mut_ptr().cast::<u8>(), d.len() * 64) };
            // Title memory holds the descriptions as the CPU wrote them, which is
            // what the build reads, also when the ring member is a buffer the GPU
            // owns (its shader writes come after the build): not a stale read.
            if crate::host::read_title(at as *const u8, bytes) {
                job.described = d;
            }
        }
        COPIES.with(|c| c.borrow_mut().push((copy, at, len)));
        return Some(job);
    }
    let geometries = count.min(MOST_GEOMETRIES) as usize;
    job.geometries.reserve_exact(geometries);
    let mut copies = Vec::with_capacity(2 * geometries);
    for i in 0..geometries as u64 {
        match geometry(at + i * 56, &mut copies) {
            Ok((g, decode, positions, transform, seen)) => {
                if let Some((source, triangles, swap, ib_bytes)) = decode {
                    job.decodes.push((job.geometries.len(), source, triangles, swap, ib_bytes));
                }
                if let Some((source, stride)) = positions {
                    // SAFETY: triangle descriptions (`geometry` makes only those).
                    let vertices = unsafe { g.Anonymous.Triangles.VertexCount };
                    job.positions.push((job.geometries.len(), source, vertices, stride));
                }
                if let Some((at, bytes)) = transform {
                    job.transforms.push((job.geometries.len(), at, bytes));
                }
                job.geometries.push(g);
                #[cfg(feature = "diagnostics")]
                job.sources.push(seen);
                #[cfg(not(feature = "diagnostics"))]
                let () = seen;
            }
            Err(r) => return refuse(r),
        }
    }
    COPIES.with(|c| c.borrow_mut().extend(copies));
    Some(job)
}

/// The host's sizes of `job` built in full (an update's scratch beside them), into
/// [`Job::info`]: the prebuild of the inputs the build will take, with the addresses the
/// build sets later (transforms, decoded indices and positions, the instances) present.
fn size_job(ready: &Ready, job: &mut Job) {
    let stand_in = ready.empty_gpu;
    let size = |geometries: &[D3D12_RAYTRACING_GEOMETRY_DESC]| {
        let instances = if job.top && job.count > 0 { stand_in } else { 0 };
        let inputs = host_inputs(job.top, job.flags & !PERFORM_UPDATE, job.count, geometries, instances);
        // SAFETY: inputs whose descriptions live through the call; D3D12 reads no address.
        unsafe { prebuild_info(&ready.device, &inputs) }
    };
    // TLASes and native triangle views already have the correct address
    // presence. Only staged transforms and decoded views need a patched copy.
    if job.transforms.is_empty() && job.decodes.is_empty() && job.positions.is_empty() {
        job.geom_sig = geom_signature(job.top, job.count, &job.geometries);
        job.info = size(&job.geometries);
        return;
    }
    thread_local! {
        static SIZED: std::cell::RefCell<Vec<D3D12_RAYTRACING_GEOMETRY_DESC>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    SIZED.with_borrow_mut(|geometries| {
        geometries.clear();
        geometries.extend_from_slice(&job.geometries);
        for g in job.transforms.iter().map(|t| t.0) {
            geometries[g].Anonymous.Triangles.Transform3x4 = stand_in;
        }
        for g in job.decodes.iter().map(|d| d.0) {
            geometries[g].Anonymous.Triangles.IndexBuffer = stand_in;
        }
        for g in job.positions.iter().map(|p| p.0) {
            geometries[g].Anonymous.Triangles.VertexBuffer.StartAddress = stand_in;
        }
        // Recording fills in GPU addresses but preserves the presence of each
        // transform. Only presence, never the stand-in address, enters the hash.
        job.geom_sig = geom_signature(job.top, job.count, geometries);
        job.info = size(geometries);
    });
}

thread_local! {
    /// Host copies the jobs being made read, with the title range: brought up to date on the
    /// list the jobs are recorded on.
    static COPIES: std::cell::RefCell<Vec<(Arc<crate::shadow::Shadow>, u64, u64)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The component bytes of a vertex format the host builds from (tier 1.1), `None` for
/// others.
fn component(format: u32) -> Option<u64> {
    match format {
        6 | 16 | 24 => Some(4),
        10 | 34 | 13 | 37 | 11 | 35 => Some(2),
        28 | 31 | 49 | 51 => Some(1),
        _ => None,
    }
}

/// The bytes of one vertex of a format [`component`] takes.
fn vertex_bytes(format: u32) -> u64 {
    match format {
        6 => 12,
        16 | 10 | 13 | 11 => 8,
        34 | 37 | 35 | 24 | 28 | 31 => 4,
        _ => 2,
    }
}

/// What [`geometry`] says of the title's side of a geometry: its [`Source`] in diagnostics
/// builds, nothing in others.
#[cfg(feature = "diagnostics")]
type Seen = Source;
#[cfg(not(feature = "diagnostics"))]
type Seen = ();

/// Geometries of one bottom level the host builds and sizes at most (the rest of a longer
/// list are not built).
const MOST_GEOMETRIES: u32 = 1 << 16;

/// The 24-byte D3D12 inputs at `at` (type, flags, count, layout, pointer) as the host takes
/// them: the level, the D3D12 build flags (the title's bits above them dropped), the count, the
/// title address of the instance or geometry descriptions. A layout other than an array is
/// refused (with descriptions to read).
struct Header {
    top: bool,
    flags: u32,
    count: u32,
    descs: u64,
}

fn header(at: u64) -> Result<Header, Refusal> {
    let window = opt::Window::<24>::new(at);
    let (Some(kind), Some(flags), Some(count), Some(layout), Some(descs)) =
        (window.word(at), window.word(at + 4), window.word(at + 8), window.word(at + 12), window.long(at + 16))
    else {
        return Err(Refusal::Unreadable);
    };
    checked_header(kind, flags, count, layout, descs)
}

fn checked_header(kind: u32, flags: u32, count: u32, layout: u32, descs: u64) -> Result<Header, Refusal> {
    if count > 0 && layout != 0 {
        return Err(Refusal::Layout);
    }
    Ok(Header { top: kind == 0, flags: flags & 0x3F, count, descs })
}

/// A geometry description as the host builds it, from its 56 bytes alone ([`describe`]), and
/// the title's side of it that the build reads buffers by.
struct Described {
    desc: D3D12_RAYTRACING_GEOMETRY_DESC,
    /// The title's index and vertex formats, the description's transform field (an address, or
    /// at a prebuild a marker: 0 none, else one), index and vertex counts, index and vertex
    /// buffers (title addresses), stride (the low 15 bits), corner swap (stride bit 15).
    index_format: u32,
    vertex_format: u32,
    transform: u64,
    indices: u32,
    vertices: u32,
    ib: u64,
    vb: u64,
    stride: u64,
    swap: bool,
}

/// The geometry description (56 bytes: type, flags, transform, index format, vertex format,
/// index count, vertex count, index buffer, vertex buffer, stride) at `g` in host form, reading
/// no buffer: what the build takes ([`geometry`] sets its addresses) and the prebuild sizes
/// ([`prebuild`]), so that the title is told the sizes of what the host builds. The host's
/// formats: format 16 (quantised positions) decoded to R32G32B32_FLOAT with a stride of 12,
/// the packed index format 53 decoded to R16_UINT, three indices a triangle (what the title
/// tells its prebuilds: 57 and that count). D3D12's prebuild may look at whether an address is
/// null and at nothing behind it: each address the build will have (a transform where the
/// field is not 0, an index buffer where there is an index format, a vertex buffer where there
/// are vertices) is `stand_in` here, the others 0.
fn describe(g: u64, stand_in: u64) -> Result<Described, Refusal> {
    let window = opt::Window::<56>::new(g);
    let r = |at: u64| window.word(at).ok_or(Refusal::Unreadable);
    let r64 = |at: u64| window.long(at).ok_or(Refusal::Unreadable);
    if r(g)? != 0 {
        return Err(Refusal::Procedural);
    }
    let flags = r(g + 4)?;
    let transform = r64(g + 8)?;
    let (index_format, vertex_format) = (r(g + 16)?, r(g + 20)?);
    let (indices, vertices) = (r(g + 24)?, r(g + 28)?);
    let (ib, vb) = (r64(g + 32)?, r64(g + 40)?);
    let stride_word = r64(g + 48)?;
    // The console's stride is the low 15 bits; bit 15 swaps corners 0 and 2 of a packed
    // index buffer's triangles.
    let stride = stride_word & 0x7FFF;
    let swap = stride_word & 0x8000 != 0;
    let comp = component(vertex_format).ok_or(Refusal::VertexFormat)?;
    if vertices > 0 && stride % comp != 0 {
        return Err(Refusal::Alignment);
    }
    // What the build reads: the decoded positions of format 16, else the title's vertices.
    let (vertex_host, stride_host) =
        if vertex_format == 16 { (DXGI_FORMAT_R32G32B32_FLOAT, 12) } else { (DXGI_FORMAT(vertex_format as i32), stride) };
    let (index_host, count_host) = match index_format {
        0 => (DXGI_FORMAT_UNKNOWN, indices),
        57 | 42 => (DXGI_FORMAT(index_format as i32), indices),
        53 => (DXGI_FORMAT_R16_UINT, indices / 3 * 3),
        _ => return Err(Refusal::IndexFormat),
    };
    let present = |yes: bool| if yes { stand_in } else { 0 };
    let desc = D3D12_RAYTRACING_GEOMETRY_DESC {
        Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
        Flags: D3D12_RAYTRACING_GEOMETRY_FLAGS(flags as i32 & 3),
        Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
            Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                Transform3x4: present(transform != 0),
                IndexFormat: index_host,
                VertexFormat: vertex_host,
                IndexCount: count_host,
                VertexCount: vertices,
                IndexBuffer: present(index_format != 0),
                VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE {
                    StartAddress: present(vertices > 0),
                    StrideInBytes: stride_host,
                },
            },
        },
    };
    Ok(Described { desc, index_format, vertex_format, transform, indices, vertices, ib, vb, stride, swap })
}

/// The legacy traversal preference (`LARP_RT_FAST_TRACE`): `0`/`off` promotes
/// nothing, `all`/`blas` promotes every non-updatable level, else (default)
/// the TLAS only. Consulted for whichever level the Wave 6 policies below leave
/// alone (their switch off).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FastTrace {
    Off,
    TlasOnly,
    All,
}

fn parse_fast_trace(raw: Option<&str>) -> FastTrace {
    match raw.map(str::trim) {
        Some("0" | "off") => FastTrace::Off,
        Some("all" | "blas") => FastTrace::All,
        _ => FastTrace::TlasOnly,
    }
}

const FAST_BUILD: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_BUILD.0 as u32;
const FAST_TRACE: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE.0 as u32;

/// The traversal preference of a level, the pure policy of [`traversal_flags`]
/// (adapted from larp-more-better v0.6.3, GPL-3.0-or-later):
///
/// - a TLAS is rebuilt every frame and traced once: `fast_tlas` makes it
///   `PREFER_FAST_BUILD` (clearing `PREFER_FAST_TRACE`);
/// - a static (not updatable) BLAS is built once and traced every frame:
///   `prefer_static` makes it `PREFER_FAST_TRACE` (clearing
///   `PREFER_FAST_BUILD`). A larger result than the title's range goes to a
///   slab of ours ([`needs_blas_slab`]), so the larger structure is never
///   refused for its size (the holes of issue #66);
/// - an updatable BLAS keeps the title's flags.
fn traversal_flags_with(top: bool, flags: u32, fast_tlas: bool, prefer_static: bool, legacy: FastTrace) -> u32 {
    let promote = |flags: u32| (flags & !FAST_BUILD) | FAST_TRACE;
    if top {
        return if fast_tlas {
            (flags & !FAST_TRACE) | FAST_BUILD
        } else if legacy != FastTrace::Off {
            promote(flags)
        } else {
            flags
        };
    }
    let fixed = flags & (ALLOW_UPDATE | PERFORM_UPDATE) == 0;
    if fixed && (prefer_static || legacy == FastTrace::All) { promote(flags) } else { flags }
}

/// Keep the traversal preference consistent between sizing, builds and
/// updates: [`host_inputs`] makes the inputs of the prebuild and of the build
/// alike, so the title's sizes are the host's for the flags built with.
/// `LARP_RT_FAST_BUILD_TLAS` and `LARP_RT_PREFER_STATIC_TRACE` (both on by
/// default) choose [`traversal_flags_with`]'s policies.
fn traversal_flags(top: bool, flags: u32) -> u32 {
    static LEGACY: OnceLock<FastTrace> = OnceLock::new();
    let legacy = *LEGACY.get_or_init(|| parse_fast_trace(std::env::var("LARP_RT_FAST_TRACE").ok().as_deref()));
    let selected = traversal_flags_with(
        top,
        flags,
        crate::perf_flags::rt_fast_build_tlas(),
        crate::perf_flags::rt_prefer_static_trace(),
        legacy,
    );
    if selected != flags {
        static SAID: [std::sync::Once; 2] = [const { std::sync::Once::new() }; 2];
        SAID[usize::from(top)].call_once(|| {
            tracing::info!(
                top,
                original = format_args!("{flags:#x}"),
                selected = format_args!("{selected:#x}"),
                "host ray tracing: traversal preference (LARP_RT_FAST_BUILD_TLAS, LARP_RT_PREFER_STATIC_TRACE)"
            );
        });
    }
    selected
}

/// Adapted from iceboerg00/larp-amd 5414ec2 via VGLALALA/vodka-rdna 6b35050
/// and VGLALALA's VODKA #1160.
/// DXR forbids adding compaction to a source built without it. Dropping
/// it on Radeon can lose compacted copies, so rebuild on either mismatch
/// with the flags already sized in `size_job`.
fn resolved_build_flags(
    flags: u32,
    existing: Option<(bool, bool, u32, u64)>,
    top: bool,
    geom_sig: u64,
    amd: bool,
) -> u32 {
    if flags & PERFORM_UPDATE == 0 {
        return flags;
    }
    if !existing.is_some_and(|s| {
        update_compatible(s, top, flags, geom_sig) && (!amd || (s.2 ^ flags) & ALLOW_COMPACTION == 0)
    }) {
        return flags & !PERFORM_UPDATE;
    }
    // Preserve the old policy elsewhere. NVIDIA can hang (Xid 109 /
    // CardWait) on the flag or its compacted-size query during an update.
    if amd { flags } else { flags & !ALLOW_COMPACTION }
}

/// An update inherits eligibility for a later COMPACT copy (#66), even if
/// the driver workaround stripped the flag. A compacted copy also retains
/// its original build flags, but must never be compacted a second time.
fn compactable_after_build(flags: u32, updating: bool, prev_compactable: bool) -> bool {
    if updating { prev_compactable } else { flags & ALLOW_COMPACTION != 0 }
}

// Tequila v0.2.0 (vaststudios, VODKA #669). Only allocate for an actual size query.
// Remember allocation failure as well, so one batch attempts it at most once.
fn compaction_buffer<T>(
    post: &std::cell::OnceCell<Option<T>>,
    flags: u32,
    allocate: impl FnOnce() -> Option<T>,
) -> Option<&T> {
    if flags & ALLOW_COMPACTION == 0 {
        return None;
    }
    post.get_or_init(allocate).as_ref()
}

#[cfg(test)]
mod compaction_tests {
    use super::{
        ALLOW_COMPACTION, PERFORM_UPDATE, build_write_size, compactable_after_build, compaction_buffer, host_inputs,
        needs_blas_slab, resolved_build_flags,
    };

    #[test]
    fn only_updatable_structures_on_nvidia_wine_refuse_a_stable_compaction() {
        use super::{RtHost, SizeSlot, Versions, copy_plan};
        let mut versions = Versions::<u64>::new();
        let source = versions.record(256);
        versions.submit(&source, false).unwrap();
        for (wine, nvidia, updatable, whole) in [
            (true, true, true, true),
            (true, true, false, false),
            (false, true, true, false),
            (true, false, true, false),
            (false, false, true, false),
        ] {
            let host = RtHost { wine, nvidia, compact_prebuilt_rt: false };
            let keep_whole = host.keep_whole(updatable);
            let mut reported = 0;
            let slot = SizeSlot::new(3, keep_whole, || reported = 4096);
            assert_eq!(slot.index, 3);
            assert_eq!(slot.query, !whole);
            assert_eq!(reported, if whole { 4096 } else { 0 });
            let plan = copy_plan(Some(&source.data), 4096, true, keep_whole, |n| {
                assert!(!whole, "a full-size clone must not sample a compacted size");
                Some(*n)
            });
            assert_eq!(plan.compact, if whole { None } else { Some(256) });
            assert_eq!(plan.size, if whole { 4096 } else { 256 });
        }
    }

    #[test]
    fn full_tlas_keeps_build_flags_and_uses_private_scratch_only_for_short_aligned_ranges() {
        use super::{ALLOW_UPDATE, full_build_flags, private_tlas_scratch, update_scratch};
        let flags = ALLOW_UPDATE | ALLOW_COMPACTION | PERFORM_UPDATE;
        assert_eq!(full_build_flags(flags, true), ALLOW_UPDATE | ALLOW_COMPACTION);
        assert_eq!(full_build_flags(flags, false), flags);
        assert_eq!(update_scratch(true, 1024, 512), 1024);
        assert_eq!(update_scratch(true, 1024, 2048), 2048);
        assert_eq!(update_scratch(false, 1024, 512), 512);
        assert!(private_tlas_scratch(true, 0x1000, 512, 1024));
        assert!(!private_tlas_scratch(false, 0x1000, 512, 1024));
        assert!(!private_tlas_scratch(true, 0x1000, 1024, 1024));
        assert!(!private_tlas_scratch(true, 0, 512, 1024));
        assert!(!private_tlas_scratch(true, 0x1001, 512, 1024));
    }

    #[test]
    fn only_nvidia_wine_orders_position_copies_before_builds() {
        for (wine, nvidia) in [(true, true), (true, false), (false, true), (false, false)] {
            let host = super::RtHost { wine, nvidia, compact_prebuilt_rt: false };
            assert!(!host.order_position_copies(false));
            assert_eq!(host.order_position_copies(true), wine && nvidia);
        }
    }

    #[test]
    fn compaction_requires_the_current_query_even_when_an_older_size_fits() {
        let size = |refit, update: Option<u64>| {
            super::checked_compacted_size(1024, refit, Some(&256), update.as_ref(), |n| *n)
        };
        assert_eq!(size(false, None), Some(256));
        assert_eq!(size(true, None), None); // No query on a stripped refit.
        assert_eq!(size(true, Some(0)), None); // Not yet written.
        assert_eq!(size(true, Some(1025)), None);
        assert_eq!(size(true, Some(768)), Some(768));
        assert_eq!(size(true, Some(1024)), Some(1024));
    }

    #[test]
    fn copies_require_disjoint_resolved_gpu_ranges_in_both_directions() {
        use super::disjoint_copy;
        // Different title names may resolve to the same slab address.
        assert!(!disjoint_copy(0x1000, 0x400, 0x1000, 0x100));
        assert!(!disjoint_copy(0x1000, 0x400, 0x1300, 0x200));
        assert!(!disjoint_copy(0x1000, 0x400, 0x0f00, 0x200));
        assert!(disjoint_copy(0x1000, 0x400, 0x1400, 0x200));
        assert!(disjoint_copy(0x1000, 0x400, 0x0f00, 0x100));
        assert!(!disjoint_copy(u64::MAX - 1, 2, 1, 1));
        assert!(!disjoint_copy(1, 1, u64::MAX - 1, 2));
        assert!(!disjoint_copy(1, 0, 2, 1));
    }

    #[test]
    fn promoted_refit_needs_full_storage_even_without_a_sparse_span() {
        let (compact, full) = (39_168, 62_848);
        let flags = 0x05 | ALLOW_COMPACTION;
        for top in [false, true] {
            let resolve = |source, amd| resolved_build_flags(flags | PERFORM_UPDATE, source, top, 123, amd);
            let matching = Some((top, true, flags, 123));
            let mismatch = Some((top, true, flags & !ALLOW_COMPACTION, 123));
            // A matching update still fits the compacted range. NVIDIA's
            // existing compaction workaround also keeps the refit in place.
            for refit in [resolve(matching, true), resolve(mismatch, false)] {
                assert_eq!(build_write_size(refit, full, Some(compact), compact), Some(compact));
                assert_eq!(build_write_size(refit, full, Some(compact + 1), compact), None);
                assert_eq!(build_write_size(refit, full, None, compact), None);
            }
            // An incompatible or lost source forces a full build. Only a
            // BLAS can move to a slab, and only before placement is fixed.
            for rebuild in [resolve(mismatch, true), resolve(None, true)] {
                let size = build_write_size(rebuild, full, Some(compact), full).unwrap();
                assert_eq!(size, full);
                assert_eq!(needs_blas_slab(top, compact, size), !top);
                assert_eq!(build_write_size(rebuild, full, Some(compact), compact), None);
                assert_eq!(build_write_size(rebuild, full, None, full - 1), None);
            }
        }
    }

    #[test]
    fn amd_refits_keep_matching_compaction_flags_for_both_levels() {
        for top in [false, true] {
            let source = (top, true, 0x05 | ALLOW_COMPACTION, 123);
            let flags = source.2 | PERFORM_UPDATE;
            let resolve = |amd| resolved_build_flags(flags, Some(source), top, 123, amd);
            assert_eq!(resolve(true), flags);
            assert_eq!(resolve(false), flags & !ALLOW_COMPACTION);
            let sized = host_inputs(top, source.2, 0, &[], 0);
            let refit = host_inputs(top, resolve(true), 0, &[], 0);
            assert_eq!(refit.Flags.0 as u32, sized.Flags.0 as u32 | PERFORM_UPDATE);
            // Only the AMD update queries a fresh size. A promoted build
            // can share its allocation in the same batch.
            let post = std::cell::OnceCell::new();
            assert_eq!(compaction_buffer(&post, resolve(false), || panic!()), None);
            assert!(post.get().is_none());
            assert_eq!(compaction_buffer(&post, resolve(true), || Some(42)), Some(&42));
            assert_eq!(compaction_buffer(&post, source.2, || panic!()), Some(&42));
        }
    }

    #[test]
    fn amd_rebuilds_with_the_sized_flags_when_refits_are_incompatible() {
        for top in [false, true] {
            for flags in [0x05, 0x05 | ALLOW_COMPACTION] {
                let request = flags | PERFORM_UPDATE;
                let source = (top, true, flags, 123);
                assert_eq!(resolved_build_flags(request, Some(source), top, 123, true), request);
                for incompatible in [
                    None,
                    Some((top, true, flags ^ ALLOW_COMPACTION, 123)),
                    Some((top, false, flags, 123)),
                    Some((!top, true, flags, 123)),
                    Some((top, true, flags, 124)),
                ] {
                    assert_eq!(resolved_build_flags(request, incompatible, top, 123, true), flags);
                }
                assert_eq!(resolved_build_flags(flags, None, top, 123, true), flags);
            }
        }
    }

    #[test]
    fn unflagged_refits_skip_compaction_storage_and_full_builds_share_it() {
        let post = std::cell::OnceCell::new();
        let flags = ALLOW_COMPACTION | 0x20;
        assert_eq!(compaction_buffer(&post, flags & !ALLOW_COMPACTION, || panic!()), None);
        assert!(post.get().is_none());
        // Incompatible refit promoted to a full build.
        assert_eq!(compaction_buffer(&post, flags & !0x20, || Some(42)), Some(&42));
        assert_eq!(compaction_buffer(&post, 0, || panic!()), None);
        assert_eq!(compaction_buffer(&post, ALLOW_COMPACTION, || panic!()), Some(&42));
    }

    #[test]
    fn compaction_allocation_failure_is_not_retried_per_job() {
        let post = std::cell::OnceCell::<Option<u32>>::new();
        assert_eq!(compaction_buffer(&post, ALLOW_COMPACTION, || None), None);
        assert_eq!(compaction_buffer(&post, ALLOW_COMPACTION, || panic!()), None);
    }

    #[test]
    fn in_place_update_preserves_prior_compactability() {
        // A full build with ALLOW_COMPACTION is compactable.
        assert!(compactable_after_build(ALLOW_COMPACTION, false, false));
        // On NVIDIA an in-place update's D3D12 flags have ALLOW_COMPACTION stripped, but the structure
        // stays as compactable as the full build it stands on (#66: C_COMPACT_UNFLAGGED).
        assert!(compactable_after_build(0, true, true));
        // An update of a structure that was never compactable stays not compactable.
        assert!(!compactable_after_build(0, true, false));
        // On AMD even an already compacted copy retains the original flag.
        assert!(!compactable_after_build(ALLOW_COMPACTION, true, false));
        assert!(compactable_after_build(ALLOW_COMPACTION, true, true));
        // A fresh full build without the flag is not compactable, whatever stood there before.
        assert!(!compactable_after_build(0, false, true));
    }
}

/// D3D12 inputs of a structure: `count` instances at `instances` for a top level, `geometries`
/// for a bottom level. The prebuild and the build make theirs here.
fn host_inputs(
    top: bool,
    flags: u32,
    count: u32,
    geometries: &[D3D12_RAYTRACING_GEOMETRY_DESC],
    instances: u64,
) -> D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
    // Top levels built for refits (`LARP_RT_TL_REFIT`) take updates: their
    // sizes (the title's prebuild answers) and their builds alike.
    let flags = tl_refit_flags(top, flags, tl_refit_every().is_some());
    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: if top {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL
        } else {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL
        },
        Flags: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAGS(traversal_flags(top, flags) as i32),
        NumDescs: if top { count } else { geometries.len() as u32 },
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        Anonymous: if top {
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { InstanceDescs: instances }
        } else {
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { pGeometryDescs: geometries.as_ptr() }
        },
    }
}

/// In place of the DLL's `GetRaytracingAccelerationStructurePrebuildInfo(inputs, stream,
/// info)`: the sizes (result, scratch, update scratch) the title is told for a structure of the
/// 24-byte D3D12 inputs at `inputs` (descriptions as the build's, [`header`] and [`describe`]),
/// the host device's prebuild of them; 0 for inputs the layer does not build by their
/// description (counted by why), which the title takes as no structure. `None` without host
/// ray tracing ([`ready`]): the console library answers ([`crate::bvh`]). The stream
/// description (the console's, of a dehydrated structure) is null at every call the title
/// makes; one that is not is said once, counted and not read.
pub(crate) fn prebuild(inputs: u64, stream: u64) -> Option<[u64; 3]> {
    if off() {
        // Make the empty TLAS before the title creates views. The guest still
        // needs a nonzero size for its result and both scratch allocations.
        ready();
        return Some(if inputs == 0 { [0; 3] } else { [OFF_SIZE; 3] });
    }
    let Some(ready) = ready() else {
        C[C_PREBUILD_CONSOLE].fetch_add(1, Ordering::Relaxed);
        return None;
    };
    if stream != 0 {
        C[C_PREBUILD_STREAM].fetch_add(1, Ordering::Relaxed);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                stream = format_args!("{stream:#x}"),
                "host ray tracing: a prebuild with a stream description; answered with the host's sizes of its \
                 inputs, the description not read"
            );
        });
    }
    let stand_in = ready.empty_gpu;
    let sized = header(inputs).and_then(|h| {
        let mut geometries = smallvec::SmallVec::<[D3D12_RAYTRACING_GEOMETRY_DESC; 4]>::new();
        if !h.top {
            geometries.reserve_exact(h.count.min(MOST_GEOMETRIES) as usize);
            for i in 0..u64::from(h.count.min(MOST_GEOMETRIES)) {
                geometries.push(describe(h.descs + i * 56, stand_in)?.desc);
            }
        }
        let instances = if h.top && h.count > 0 { stand_in } else { 0 };
        let flags = full_build_flags(h.flags, h.top && vendor::full_tlas_builds());
        let inputs = host_inputs(h.top, flags, h.count, &geometries, instances);
        // SAFETY: inputs whose descriptions live through the call; D3D12 reads no address.
        let info = unsafe { prebuild_info(&ready.device, &inputs) };
        Ok((h.top, h.top.then_some(h.count), info))
    });
    match sized {
        Ok((top, top_count, info)) => {
            C[if top { C_PREBUILD_TOP } else { C_PREBUILD_BOTTOM }].fetch_add(1, Ordering::Relaxed);
            if let Some(count) = top_count.filter(|_| info.ResultDataMaxSizeInBytes > 0) {
                let mut asked = top_asks();
                let most = asked.entry(info.ResultDataMaxSizeInBytes).or_insert(0);
                *most = (*most).max(count);
            }
            // A scratch of 0 is the title's word for no structure as much as a result of 0;
            // D3D12 may need none for a structure it builds: the title is told 256 bytes (the
            // scratch's alignment) for it.
            let result = info.ResultDataMaxSizeInBytes;
            let scratch = if result > 0 { info.ScratchDataSizeInBytes.max(256) } else { info.ScratchDataSizeInBytes };
            let update = update_scratch(top && vendor::full_tlas_builds(), scratch, info.UpdateScratchDataSizeInBytes);
            Some([result, scratch, update])
        }
        Err(r) => {
            r.zero();
            Some([0; 3])
        }
    }
}

/// A geometry description (56 bytes) at `g` in host form ([`describe`], with the build's
/// addresses), the packed index buffer to decode for it: (host address and bias, triangles,
/// corner swap), the quantised positions to decode for it: (host address and bias of the
/// header, stride), its transform (title address, the 48 bytes there now; the description's
/// `Transform3x4` is set by [`place_transforms`]), and its title side.
#[allow(clippy::type_complexity)]
fn geometry(
    g: u64,
    copies: &mut Vec<(Arc<crate::shadow::Shadow>, u64, u64)>,
) -> Result<
    (
        D3D12_RAYTRACING_GEOMETRY_DESC,
        Option<((u64, u64), u32, bool, u32)>,
        Option<((u64, u64), u32)>,
        Option<(u64, [u32; 12])>,
        Seen,
    ),
    Refusal,
> {
    let Described { mut desc, index_format, vertex_format, transform, indices, vertices, ib, vb, stride, swap } =
        describe(g, 0)?;
    let comp = component(vertex_format).ok_or(Refusal::VertexFormat)?;
    let mut copy_of = |at: u64, len: u64| -> Result<u64, Refusal> {
        let c = crate::shadow::find(at, len).ok_or(Refusal::NoCopy)?;
        if c.left(at) < len {
            return Err(Refusal::NoCopy);
        }
        let gpu = c.gpu(at);
        copies.push((c, at, len));
        Ok(gpu)
    };
    // The title's bytes now: it wrote them before the call and does not again while the
    // record is in use ([`Job::transforms`]).
    let transform_bytes = if transform != 0 {
        Some((transform, read::<[u32; 12]>(transform).ok_or(Refusal::Unreadable)?))
    } else {
        None
    };
    // Vertex format 16, the console's quantised position ([`POSITIONS`]): its header, before
    // the vertex buffer, is read with the vertices from the same host copy.
    let quantised = vertex_format == 16;
    let mut positions = None;
    let vertex_gpu = if vertices > 0 {
        let len = u64::from(vertices - 1) * stride + vertex_bytes(vertex_format);
        let gpu = if quantised {
            let header = vb.checked_sub(HEADER).ok_or(Refusal::Header)?;
            // Readable title memory: a page that is not reads as zeros in a
            // copy. A piece's address is not memory: its system copy is
            // read (`crate::pieces`), and a header outside the vertex
            // buffer's piece is counted.
            crate::pieces::header(header, vb);
            read::<[u32; 8]>(crate::pieces::readable(header, HEADER, crate::pieces::Reader::Header)).ok_or(Refusal::Header)?;
            copy_of(header, HEADER + len)? + HEADER
        } else {
            copy_of(vb, len)?
        };
        if gpu % comp != 0 {
            return Err(Refusal::Alignment);
        }
        if quantised {
            let header = gpu - HEADER;
            // (the decoded buffer's address is set when it is made)
            positions = Some(((header & !15, header & 15), stride as u32));
            0
        } else {
            gpu
        }
    } else {
        0
    };
    let (index_gpu, decode) = match index_format {
        0 => (0, None),
        57 | 42 => {
            let size = if index_format == 57 { 2 } else { 4 };
            let gpu = copy_of(ib, u64::from(indices) * size)?;
            if gpu % size != 0 {
                return Err(Refusal::Alignment);
            }
            (gpu, None)
        }
        // 53 ([`describe`] takes no other)
        _ => {
            // The local BVH reader already uses VEH-guarded header and block
            // reads with a bounded TLS scratch and whole-chunk kernel fallback.
            let len = crate::bvh::packed_indices(ib);
            if len == 0 {
                return Err(Refusal::Unreadable);
            }
            let ib_bytes = u32::try_from(len)
                .ok()
                .filter(|&n| n <= u32::MAX - 16)
                .ok_or(Refusal::Unreadable)?;
            let gpu = copy_of(ib, len)?;
            if gpu % 4 != 0 {
                return Err(Refusal::Alignment);
            }
            // (the decoded buffer's address is set when it is made)
            (0, Some(((gpu & !15, gpu & 15), indices / 3, swap, ib_bytes)))
        }
    };
    // SAFETY: triangle descriptions (`describe` makes only those).
    unsafe {
        let t = &mut desc.Anonymous.Triangles;
        t.Transform3x4 = 0;
        t.IndexBuffer = index_gpu;
        t.VertexBuffer.StartAddress = vertex_gpu;
    }
    #[cfg(feature = "diagnostics")]
    let seen = Source {
        vertices_at: vb,
        indices_at: ib,
        transform_at: transform,
        stride,
        vertex_format,
        index_format,
        swap,
        vertices,
        indices,
    };
    #[cfg(not(feature = "diagnostics"))]
    let seen = ();
    Ok((desc, decode, positions, transform_bytes, seen))
}

/// Puts the jobs' transforms ([`Job::transforms`]) in `l`'s upload memory, 48 bytes each (on
/// 16 bytes, as D3D12 asks), and points their geometries' `Transform3x4` there. Without
/// upload memory the jobs that have transforms are taken out (counted: no buffer) and their
/// structures lose any host structure. In diagnostics builds the title's bytes are read again when the list is submitted, where the mirror read
/// them before, and compared ([`transforms_checked`]).
fn place_transforms(l: &HostList, jobs: &mut Vec<Job>) {
    let n: usize = jobs.iter().map(|j| j.transforms.len()).sum();
    if n == 0 {
        return;
    }
    let Some((gpu, data)) = l.scratch(48 * n as u64) else {
        C[C_NO_MEMORY].fetch_add(1, Ordering::Relaxed);
        jobs.retain(|j| {
            if j.transforms.is_empty() {
                return true;
            }
            discard(j.dest);
            false
        });
        return;
    };
    let mut at = 0u64;
    let mut last = None;
    for job in jobs.iter_mut() {
        for &(g, _, bytes) in &job.transforms {
            // Immutable for this recording. Compare all 48 bytes, including
            // signed zeros and NaN payloads, never just the title pointer.
            if let Some((previous, address)) = last && previous == bytes {
                job.geometries[g].Anonymous.Triangles.Transform3x4 = address;
                continue;
            }
            // SAFETY: `data` maps `48 * n` bytes of upload memory the list holds until it is
            // reset; `at` stays below that.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr().cast::<u8>(), data.add(at as usize), 48) };
            job.geometries[g].Anonymous.Triangles.Transform3x4 = gpu + at;
            last = Some((bytes, gpu + at));
            at += 48;
        }
    }
    C[C_TRANSFORMS].fetch_add(n as u64, Ordering::Relaxed);
    #[cfg(feature = "diagnostics")]
    {
        let kept: Vec<(u64, [u32; 12])> =
            jobs.iter().flat_map(|j| j.transforms.iter().map(|&(_, at, bytes)| (at, bytes))).collect();
        l.defer_host(move || transforms_checked(&kept));
    }
}

/// The transforms' check (diagnostics builds), at the
/// submission of the list a call's builds were recorded on: the title's 48 bytes at each
/// transform's address against those read at the call ([`TRANSFORM_CHECK`]).
#[cfg(feature = "diagnostics")]
fn transforms_checked(kept: &[(u64, [u32; 12])]) {
    for &(at, bytes) in kept {
        let mut now = [0u32; 12];
        // SAFETY: plain data of 48 bytes.
        let to = unsafe { std::slice::from_raw_parts_mut(now.as_mut_ptr().cast::<u8>(), 48) };
        let i = if !crate::host::read_title(at as *const u8, to) {
            T_UNREADABLE
        } else if now != bytes {
            static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
                tracing::warn!(
                    at = format_args!("{at:#x}"),
                    "host ray tracing: a geometry transform changed in title memory between the title's build call and \
                     the submission of its list, the build used the bytes at the call (the first 8 are said)"
                );
            }
            T_CHANGED
        } else {
            T_SAME
        };
        TRANSFORM_CHECK[i].fetch_add(1, Ordering::Relaxed);
    }
}

/// The transforms' check since the last report: the same at the submission, changed, not
/// readable.
#[cfg(feature = "diagnostics")]
static TRANSFORM_CHECK: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
#[cfg(feature = "diagnostics")]
const T_SAME: usize = 0;
#[cfg(feature = "diagnostics")]
const T_CHANGED: usize = 1;
#[cfg(feature = "diagnostics")]
const T_UNREADABLE: usize = 2;

/// Records `jobs` on the host list of the title's list `list`: the decodes and instance
/// passes, then the builds and the compacted sizes.
fn record(list: usize, jobs: Vec<Job>, rehydrate: bool) {
    let copies = COPIES.with(|c| std::mem::take(&mut *c.borrow_mut()));
    if jobs.is_empty() {
        return;
    }
    let Some(ready) = made() else { return };
    let done = crate::list::with_recording(list as crate::object::This, |l, state| {
        for (copy, at, len) in &copies {
            copy.refresh(l, *at, *len, Ask::sized(Who::RtRange, *len));
        }
        let passes = record_jobs(ready, l, jobs, rehydrate);
        if passes {
            // Our passes set the compute root signature and pipeline.
            state.host_compute_lost();
        }
    });
    if done.is_none() {
        C[C_NO_LIST].fetch_add(1, Ordering::Relaxed);
    }
}

/// Takes the next entry for a job index from an index-sorted table list.
#[inline]
fn next_indexed<'a, T>(items: &'a [(usize, T)], cursor: &mut usize, index: usize) -> Option<&'a T> {
    while items.get(*cursor).is_some_and(|(at, _)| *at < index) {
        *cursor += 1;
    }
    let (at, item) = items.get(*cursor)?;
    if *at != index {
        return None;
    }
    *cursor += 1;
    Some(item)
}

#[cfg(test)]
mod indexed_table_tests {
    use super::next_indexed;

    #[test]
    fn sorted_cursor_matches_linear_lookup_for_sparse_indices() {
        let tables = [(1usize, 10usize), (4, 40), (7, 70)];
        let mut cursor = 0;

        for index in 0..9 {
            let expected = tables
                .iter()
                .find(|(at, _)| *at == index)
                .map(|(_, value)| value);
            assert_eq!(next_indexed(&tables, &mut cursor, index), expected);
        }
        assert_eq!(cursor, tables.len());
    }

    #[test]
    #[ignore = "microbenchmark; run in release mode with --ignored --nocapture"]
    fn benchmark_sorted_table_cursor() {
        use std::{hint::black_box, time::Instant};

        for (jobs, rounds) in [(64usize, 1_000usize), (256, 250), (1_024, 50), (4_096, 5)] {
            // Half the jobs have a table, matching a sparse set of top-level builds.
            let tables: Vec<(usize, usize)> =
                (0..jobs).step_by(2).map(|index| (index, index)).collect();

            let begin = Instant::now();
            for _ in 0..rounds {
                for job in 0..jobs {
                    black_box(
                        tables
                            .iter()
                            .find(|(at, _)| *at == job)
                            .map(|(_, value)| value),
                    );
                }
            }
            let linear = begin.elapsed();

            let begin = Instant::now();
            for _ in 0..rounds {
                let mut cursor = 0;
                for job in 0..jobs {
                    black_box(next_indexed(&tables, &mut cursor, job));
                }
            }
            let sorted = begin.elapsed();

            println!(
                "rt_table_lookup jobs={jobs} tables={} rounds={rounds} linear_find={:.2} ms sorted_cursor={:.2} ms speedup={:.2}x",
                tables.len(),
                linear.as_secs_f64() * 1_000.0,
                sorted.as_secs_f64() * 1_000.0,
                linear.as_secs_f64() / sorted.as_secs_f64().max(1e-9),
            );
        }
    }
}

/// Recent outputs of one decoder in one recording call. All source refreshes
/// precede this pass and only its private output buffer is written. Equal SRV
/// addresses and *all* root constants therefore produce identical bytes. The
/// result is read-only after the UAV transition, through the list's own hold.
/// Never carry this across calls: even an in-place refit can change the bytes
/// behind the same address, and other lists may run in a different order.
#[derive(Default)]
struct DecodeCache<const N: usize> {
    slots: [Option<(u64, [u32; N], u64)>; 16],
}

impl<const N: usize> DecodeCache<N> {
    fn output(&mut self, source: u64, constants: [u32; N], next: u64, dispatch: impl FnOnce()) -> u64 {
        // Index by address only. A collision or a different decode of
        // the same view evicts the entry, never substitutes its output.
        let key = source.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let slot = &mut self.slots[(key >> 60) as usize];
        if let Some((old, params, output)) = *slot
            && old == source
            && params == constants
        {
            #[cfg(feature = "diagnostics")]
            DECODES_REUSED.fetch_add(1, Ordering::Relaxed);
            return output;
        }
        dispatch();
        *slot = Some((source, constants, next));
        next
    }
}

/// A build of [`record_jobs`] whose allocations are made, waiting to be published into
/// [`MAP`] with the others of its batch ([`publish_builds`]).
struct AcceptedBuild<'p> {
    k: usize,
    dest: u64,
    /// The build of the generation it was sized against (`None`: none stood).
    previous: Option<u64>,
    /// The title's scratch; `None`: a range of the layer's, placed at publication.
    title_scratch: Option<u64>,
    need: u64,
    post: Option<&'p Arc<PostBuild>>,
    keep_whole: bool,
    updating: bool,
    /// A top level built for refits (`LARP_RT_TL_REFIT`): its updates since
    /// its last full build and its instances' active set ([`instance_activity`],
    /// `None`: unknown), noted at publication ([`tl_refit_note`]).
    tl_refit: Option<(u32, Option<u64>)>,
    counter: usize,
    desc: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC,
    /// Its record; `compactable`, `compacted` and `updated` are set at publication from
    /// the standing record then.
    structure: Structure,
}

/// Where [`publish_builds`] puts what [`record_jobs`] goes on with.
struct PublishedInto<'a> {
    list: u64,
    writes: &'a mut Vec<(usize, Arc<Range>)>,
    scratch_len: &'a mut u64,
    build_memory: &'a mut Vec<BuildMemory>,
    build_resources: Option<&'a mut Vec<ID3D12Resource>>,
    slots: &'a mut u32,
    recording: &'a mut Recordings,
    descs: &'a mut Vec<(D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC, usize, Option<SizeSlot>)>,
    #[cfg(feature = "diagnostics")]
    published: &'a mut Vec<(usize, bool)>,
}

/// A full build can recur after independent builds in the same call.
/// Check the actual accepted writer, including its allocation and (for
/// TLAS) its BLAS snapshot. Never reuse a prior list's output or infer
/// unchanged geometry from a layout signature.
impl PublishedInto<'_> {
    fn repeats_published(
        &self,
        job: &Job,
        earlier: &[Job],
        standing: &Arc<Generation>,
        tables: &[(usize, InstanceTable)],
    ) -> bool {
        if job.flags & (ALLOW_COMPACTION | PERFORM_UPDATE) != 0 || !job.posts.is_empty() {
            return false;
        }
        // Each successful publish appends one write and one descriptor.
        let Some(index) = self.recording.writes.iter().rposition(|(_, g)| Arc::ptr_eq(g, standing)) else {
            return false;
        };
        let k = self.descs[index].1;
        if !job.same_block_build(&earlier[k]) || (!job.top && job.count != 0 && standing.range.is_none()) {
            return false;
        }
        if job.instances.is_some() {
            let Ok(i) = tables.binary_search_by_key(&k, |&(at, _)| at) else { return false };
            if tables[i].1.live.epoch != BOTTOMS.load(Ordering::Acquire) {
                return false;
            }
        }
        let Some((scratch, _)) = job.scratch else { return false };
        self.descs[index + 1..].iter().zip(&self.build_memory[index + 1..]).all(|((d, i, _), m)| {
            let other = &earlier[*i];
            other.top == job.top && other.posts.is_empty() && other.flags & ALLOW_COMPACTION == 0
                && independent_repeat(
                    standing.gpu, standing.size, scratch, job.scratch_size(false), d.DestAccelerationStructureData, m,
                )
        })
    }
}

fn independent_repeat(dest: u64, size: u64, scratch: u64, need: u64, other: u64, m: &BuildMemory) -> bool {
    let BuildScratch::TitleAddress(at) = m.scratch else { return false };
    disjoint_copy(dest, size, other, m.size)
        && disjoint_copy(dest, size, at, m.need.max(1))
        && disjoint_copy(scratch, need.max(1), other, m.size)
}

/// The destinations of one batch: a repeat must see the builds before it
/// published ([`record_jobs`] publishes the batch so far first).
#[derive(Default)]
struct DestBatch {
    seen: Titles,
}

impl DestBatch {
    /// True if `dest` was in the batch before.
    fn repeat(&mut self, dest: u64) -> bool {
        !self.seen.insert(dest)
    }
}

/// Whether the record at `dest` is still the generation of build `previous`
/// (`None`: none). Never erase a newer writer.
fn still_previous<T>(m: &BTreeMap<u64, Versions<T>>, dest: u64, previous: Option<u64>) -> bool {
    m.get(&dest).map(|s| s.build) == previous
}

/// Publishes `accepted` (emptied) into [`MAP`] under one write lock, in job order: each is
/// revalidated against the generation it was sized against, and a build another writer
/// overtook is dropped (after the lock is let go of: its lease and range go back) and its
/// claim of the destination given back to `access` ([`ListAccess::release`]), so a later
/// cross-list copy from the overtaking writer is not refused for a write that never happens.
fn publish_builds(accepted: &mut Vec<AcceptedBuild<'_>>, into: &mut PublishedInto<'_>, access: &mut ListAccess) {
    if accepted.is_empty() {
        return;
    }
    let mut rejected: smallvec::SmallVec<[AcceptedBuild<'_>; 2]> = smallvec::SmallVec::new();
    {
        let mut guard = map();
        let m = guard.get_or_insert_default();
        for mut b in accepted.drain(..) {
            if !still_previous(m, b.dest, b.previous) {
                crate::rtmiss::note(b.dest, "build refused, another came between; list", into.list);
                rejected.push(b);
                continue;
            }
            if !b.structure.top
                && let Some(r) = &b.structure.range
            {
                into.writes.push((b.k, r.clone()));
            }
            let scratch = match b.title_scratch {
                Some(at) => BuildScratch::TitleAddress(at),
                None => {
                    let at = *into.scratch_len;
                    *into.scratch_len += b.need.max(1).next_multiple_of(256);
                    BuildScratch::LayerOffset(at)
                }
            };
            into.build_memory.push(BuildMemory { scratch, need: b.need, size: b.structure.size });
            if let Some(resources) = into.build_resources.as_deref_mut() {
                collect_build_resource(resources, &b.structure.resource);
            }
            // Its compacted size's qword.
            let slot = b.post.map(|p| {
                *into.slots += 1;
                (p.clone(), *into.slots - 1)
            });
            let size = b.structure.size;
            let at = slot.as_ref().map(|(p, index)| {
                SizeSlot::new(*index, b.keep_whole, || {
                    // SAFETY: a unique qword in the mapped buffer, before publication
                    // under the map lock. SizeSlot excludes it from GPU queries.
                    unsafe { std::ptr::write_volatile(p.data.cast::<u64>().add(*index as usize), size) };
                })
            });
            // (an update keeps the full build's qword of the structure it updates, and its own
            // is its newest update's, [`Structure::compacted_size`])
            // (the source is the generation this list sees, [`current_for_list`])
            let (compacted, updated, prev_compactable) = if b.updating {
                let prev = m.get(&b.dest).and_then(|v| v.for_list(into.list));
                (prev.and_then(|s| s.compacted.clone()), slot, prev.is_some_and(|s| s.compactable))
            } else {
                (slot, None, false)
            };
            b.structure.compactable = compactable_after_build(b.structure.build_flags, b.updating, prev_compactable);
            b.structure.compacted = compacted;
            b.structure.updated = updated;
            let kind = into.recording.put(m, b.dest, into.list, b.structure);
            access.recorded(b.dest, kind);
            if let Some((updates, activity)) = b.tl_refit {
                let build = m.get(&b.dest).map(|s| s.build);
                tl_refit_note(b.dest, build.zip(activity), updates);
            }
            into.descs.push((b.desc, b.k, at));
            C[b.counter].fetch_add(1, Ordering::Relaxed);
            #[cfg(feature = "diagnostics")]
            into.published.push((b.k, b.updating));
        }
    }
    // MAP is let go of: the rejected builds' resources go back, then one
    // claim each (a repeat of the destination accepted keeps its own).
    for b in rejected {
        let dest = b.dest;
        drop(b);
        access.release(dest);
    }
}

struct InstanceTable {
    out: ID3D12Resource,
    gpu: u64,
    tail: InstanceTail,
    upload: InstanceUpload,
    live: Arc<Live>,
}

/// Unused space in the last instance UAV, local to this recording. Every
/// slice is written once and consumed after the same UAV -> SRV transition.
#[derive(Clone, Copy, Default)]
struct InstanceTail {
    next: u64,
    left: u64,
}

impl InstanceTail {
    fn take(self, count: u32) -> Option<(u64, Self)> {
        let len = instance_bytes(count);
        let left = self.left.checked_sub(len)?;
        Some((self.next, Self { next: self.next.checked_add(len)?, left }))
    }
}

fn instance_bytes(count: u32) -> u64 {
    (u64::from(count) * 64).next_multiple_of(256)
}

/// Allocate once for the whole descriptor pass when it fits a normal
/// transient buffer. Each slice keeps its own output and BLAS snapshot.
/// On failure retry the original per-job size, including under pressure.
fn instance_buffer<T>(need: u64, batch: u64, mut take: impl FnMut(u64) -> Option<T>) -> Option<T> {
    if batch > need && batch <= TRANSIENT_POOLED_MOST && let Some(buffer) = take(batch) {
        return Some(buffer);
    }
    take(need)
}

/// The instance table of top-level job `k` (`count` instances), pushed onto
/// `tables` (index-sorted: jobs are visited in order); its index there, or
/// `None` where no table or output range could be had. The bottom levels
/// alive ([`live`]) are read now, so the caller publishes this batch's
/// earlier bottom levels first.
/// Adapted from NEAT v0.2.0 (clemthohere/NEAT-Xbox-compatibility-layer), GPL-3.0-or-later.
fn instance_table_for(
    l: &HostList,
    tables: &mut Vec<(usize, InstanceTable)>,
    table_upload: &mut Option<(Arc<Live>, InstanceUpload)>,
    k: usize,
    count: u32,
    batch: u64,
) -> Option<usize> {
    // This cache belongs to just this recording. Revalidate against the
    // same epoch as live_with's fast path, including after a BLAS publish.
    let live = table_upload.as_ref()
        .filter(|(last, _)| last.epoch == BOTTOMS.load(Ordering::Acquire))
        .map_or_else(|| live(l.id()), |(last, _)| last.clone());
    let upload = instance_table(table_upload, &live, |live| instance_upload(l, live))?;
    let (out, gpu, tail) = if let Some((_, last)) = tables.last()
        && let Some((gpu, tail)) = last.tail.take(count)
    {
        (last.out.clone(), gpu, tail)
    } else {
        let pooled = instance_buffer(instance_bytes(count), batch, |bytes| {
            take_transient_uav(bytes, true, "ray tracing instances")
        })?;
        // SAFETY: a live buffer. The list owns it through the last submission.
        let next = unsafe { pooled.GetGPUVirtualAddress() };
        let space = InstanceTail { next, left: pooled.cap };
        let (gpu, tail) = space.take(count)?;
        let out = pooled.resource().clone();
        l.hold(Box::new(pooled));
        (out, gpu, tail)
    };
    tables.push((k, InstanceTable { out, gpu, tail, upload, live }));
    Some(tables.len() - 1)
}

/// [`record`] on the host list `l`; whether a pass of ours ran.
fn record_jobs(ready: &Ready, l: &HostList, mut jobs: Vec<Job>, rehydrate: bool) -> bool {
    let _zone = larp_tracy::zone!("ray tracing: host structure builds recorded");
    let Ok(l4) = l.list.cast::<ID3D12GraphicsCommandList4>() else { return false };
    if !rehydrate && jobs.len() > 1 && coalesce_build_barriers() {
        jobs.dedup_by(|next, prior| next.same_block_build(prior));
    }
    place_transforms(l, &mut jobs);
    if jobs.is_empty() {
        return false;
    }
    // Claim the writes before preparing instance arrays. An outstanding
    // cross-list copy must still see its exact source on every execution.
    let mut access = ListAccess::new(l.id());
    access.writes.reserve(jobs.len());
    {
        let mut active = COPY_ACCESS.lock().unwrap_or_else(|e| e.into_inner());
        jobs.retain_mut(|j| {
            // No compaction can start after this check until we release the
            // writer. A copy that won the race sends this build elsewhere.
            let Some(reuse) = access.claim_build(&mut active, j.dest) else {
                C[C_BUILD_PINNED].fetch_add(1, Ordering::Relaxed);
                crate::rtmiss::note(j.dest, "build refused, its place is still copied from; list", l.id());
                return false;
            };
            j.reuse_slab = reuse;
            true
        });
    }
    if jobs.is_empty() {
        return false;
    }
    // Claim this batch first. Otherwise a mixed batch can compact the very
    // BLAS it is about to overwrite, forcing a fresh build lease and a copy
    // that cannot land. The GPU copy still precedes all preparation passes.
    if ready.rt_host.compact_prebuilt_rt && !rehydrate && jobs.iter().any(|j| j.top) {
        compact_prebuilt(l, &l4);
    }
    // Decoded indices ([`decoded_indices`]) and positions (12 bytes a vertex): one buffer for
    // the call.
    let decoded: u64 = jobs
        .iter()
        .flat_map(|j| {
            let indices = j.decodes.iter().map(|d| decoded_indices(d.2));
            indices.chain(j.positions.iter().map(|p| (u64::from(p.2) * 12).next_multiple_of(256)))
        })
        .sum();
    let mut passes = false;
    let parallel_rt = crate::perf_flags::rt_parallel_blas();
    let mut storage = scratch::take();
    let scratch::Lists { written, tables, descs, build_resources, build_memory, writes, before } = &mut storage.0;
    if decoded > 0
        && let Some(pooled) = take_transient_uav(decoded, true, "ray tracing decoded inputs")
    {
        let out = pooled.resource().clone();
        // The list owns the buffer through its last submission: the decoders
        // below write it whatever becomes of the builds.
        l.hold(Box::new(pooled));
        // The decoders can read title shader writes, just like the builds.
        // SAFETY: an open list and a live buffer.
        let base = unsafe {
            // Prior title writes to vertex and index inputs are unknown.
            if parallel_rt {
                prepare_builds(l);
            } else {
                l.list.ResourceBarrier(&[uav_barrier()]);
            }
            out.GetGPUVirtualAddress()
        };
        // Preserve the original allocation and offsets even on a hit. No
        // lookup table or separate sizing pass for unrelated geometries.
        let mut at = 0u64;
        let mut indices = DecodeCache::default();
        if jobs.iter().any(|j| !j.decodes.is_empty()) {
            ready.decode.bind(l);
        }
        for job in &mut jobs {
            for &(g, (source, bias), triangles, swap, ib_bytes) in &job.decodes {
                // SAFETY: geometry() produces only triangle descriptions.
                let vertex_count = unsafe { job.geometries[g].Anonymous.Triangles.VertexCount };
                let constants = [triangles, u32::from(swap), bias as u32, vertex_count, ib_bytes];
                let gpu = indices.output(source, constants, base + at, || {
                    // SAFETY: an open list, live buffers (the copy is held by the list).
                    unsafe {
                        l.list.SetComputeRoot32BitConstants(0, 5, constants.as_ptr().cast(), 0);
                        l.list.SetComputeRootShaderResourceView(1, source);
                        l.list.SetComputeRootUnorderedAccessView(2, base + at);
                        l.list.Dispatch(triangles.div_ceil(2).div_ceil(64).max(1), 1, 1);
                    }
                    C[C_DECODED].fetch_add(1, Ordering::Relaxed);
                });
                job.geometries[g].Anonymous.Triangles.IndexBuffer = gpu;
                at += decoded_indices(triangles);
            }
        }
        if jobs.iter().any(|j| !j.positions.is_empty()) {
            ready.positions.bind(l);
        }
        let mut positions = DecodeCache::default();
        for job in &mut jobs {
            for &(g, (source, bias), vertices, stride) in &job.positions {
                let constants = [vertices, stride, bias as u32, 0];
                let gpu = positions.output(source, constants, base + at, || {
                    // SAFETY: an open list, live buffers (the copy is held by the list).
                    unsafe {
                        l.list.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
                        l.list.SetComputeRootShaderResourceView(1, source);
                        l.list.SetComputeRootUnorderedAccessView(2, base + at);
                        l.list.Dispatch(vertices.div_ceil(64).max(1), 1, 1);
                    }
                    C[C_POSITIONS].fetch_add(1, Ordering::Relaxed);
                    C[C_POSITION_VERTICES].fetch_add(u64::from(vertices), Ordering::Relaxed);
                });
                job.geometries[g].Anonymous.Triangles.VertexBuffer.StartAddress = gpu;
                at += (u64::from(vertices) * 12).next_multiple_of(256);
            }
        }
        passes = true;
        written.push(out);
    } else if decoded > 0 {
        // No buffer: the structures with packed indices or quantised positions get none.
        jobs.retain(|j| {
            if j.decodes.is_empty() && j.positions.is_empty() {
                return true;
            }
            discard(j.dest);
            false
        });
    }
    // Instance tables are snapshotted lazily, per top-level job inside the
    // build loop ([`instance_table_for`]), after the bottom levels accepted
    // before it in this batch are published into MAP: a mixed BLAS + TLAS
    // batch then binds the BLAS it just built, not none or the one before.
    // Writes to persistent instance arrays still wait until every accepted
    // build has scratch and a destination.
    let mut table_upload = None;
    let coalesce = coalesce_build_barriers();
    let narrow = narrow_rt_barriers_on();
    let mut instance_budget = if coalesce {
        jobs.iter().filter(|j| j.instances.is_some()).map(|j| instance_bytes(j.count)).sum()
    } else {
        0
    };
    // The builds.
    // With one global barrier per dependency boundary, skip COM clones and
    // destination deduplication under the structure map's write lock.
    // Grow the reusable descriptor storage before entering the shared
    // structure map. A burst should not reallocate it under the write lock.
    descs.reserve(jobs.len());
    build_memory.reserve(jobs.len());
    writes.reserve(jobs.len());
    let mut scratch_len = 0u64;
    // An incompatible refit can revert to a full build, so count the original
    // flags for capacity but allocate only after resolving the effective flags.
    let max_slots = jobs.iter().filter(|j| j.flags & ALLOW_COMPACTION != 0).count() as u64;
    let amd = larp_shader::emit::host_is_amd();
    let post = std::cell::OnceCell::new();
    let mut slots = 0u32;
    let mut recording = Recordings::default();
    recording.writes.reserve(jobs.len());
    // The diagnostics' notes of each published build: (job, updating).
    #[cfg(feature = "diagnostics")]
    let mut published: Vec<(usize, bool)> = Vec::with_capacity(jobs.len());
    {
        // Accepted builds wait here and are published under one MAP write
        // lock per batch ([`publish_builds`]), not one per job.
        let mut accepted: Vec<AcceptedBuild<'_>> = Vec::with_capacity(jobs.len());
        let mut dests = DestBatch::default();
        // Every job's list-visible standing generation ([`Versions::for_list`],
        // the refit source) and the map's newest build id there (what
        // [`still_previous`] revalidates against), under one MAP read lock.
        // Adapted from NEAT v0.2.0 (clemthohere/NEAT-Xbox-compatibility-layer), GPL-3.0-or-later.
        let mut snapshot = Vec::with_capacity(jobs.len());
        {
            let guard = map_read();
            snapshot.extend(jobs.iter().map(|j| {
                let v = guard.as_ref().and_then(|m| m.get(&j.dest));
                (v.and_then(|v| v.for_list(l.id()).cloned()), v.and_then(|v| v.latest()).map(|g| g.build))
            }));
        }
        let mut published_into = PublishedInto {
            list: l.id(),
            writes,
            scratch_len: &mut scratch_len,
            build_memory,
            build_resources: (!coalesce && !narrow).then_some(build_resources),
            slots: &mut slots,
            recording: &mut recording,
            descs,
            #[cfg(feature = "diagnostics")]
            published: &mut published,
        };
        let mut pending_bottom = false;
        let mut activity_bytes = Vec::new();
        for k in 0..jobs.len() {
            let (earlier, rest) = jobs.split_at_mut(k);
            let job = &mut rest[0];
            // Re-resolve after placement. Do not hold the map across host calls.
            // A destination already in this batch is read again once the
            // builds before it are published.
            let (previous, expected_latest) = if dests.repeat(job.dest) {
                publish_builds(&mut accepted, &mut published_into, &mut access);
                pending_bottom = false;
                let (previous, latest) = current_for_list(job.dest, l.id());
                if coalesce && !rehydrate && let Some(g) = &previous
                    && Some(g.build) == latest && published_into.repeats_published(job, earlier, g, tables)
                {
                    access.release(job.dest);
                    continue;
                }
                (previous, latest)
            } else {
                std::mem::take(&mut snapshot[k])
            };
            let (source, was_compactable, old_lease) = previous.as_ref()
                .map_or((None, false, None), |s| (Some(s.update_source()), s.compactable, s.lease.clone()));
            let geom_sig = job.geom_sig;
            // A top level built for refits (`LARP_RT_TL_REFIT`): an update in
            // place of its last build where that is safe ([`tl_refit_plan`]),
            // else a full build that later ones can update.
            // (Made here, before any refusal below, as all were made before.)
            let instances = if job.instances.is_some() {
                // Same-batch bottom levels first, so this table sees them.
                if pending_bottom {
                    publish_builds(&mut accepted, &mut published_into, &mut access);
                    pending_bottom = false;
                }
                // Attempt the combined lease only once, even if allocation
                // or a table upload fails. Never retry it per rejected row.
                instance_table_for(l, tables, &mut table_upload, k, job.count, std::mem::take(&mut instance_budget))
            } else {
                None
            };
            let instances = instances.map(|i| &tables[i].1);
            let refit_every = if job.top && !rehydrate { tl_refit_every() } else { None };
            let (job_flags, tl_refit) = match refit_every {
                Some(every) if job.flags & PERFORM_UPDATE == 0 => {
                    let flags = tl_refit_flags(true, job.flags, true);
                    let state = previous.as_ref()
                        .filter(|p| Some(p.build) == expected_latest && p.build_flags == flags && p.geom_sig == geom_sig)
                        .and_then(|p| tl_refit_get(job.dest).filter(|r| r.build == p.build));
                    // Which instances the translation pass leaves active (a
                    // bottom level it finds): an update must not change it.
                    let activity = match (job.count, instances) {
                        (0, _) => Some(instance_activity(&[], &[])),
                        (_, Some(t)) if job.instance_at != 0 => {
                            activity_bytes.resize(job.count as usize * 64, 0);
                            crate::host::read_title(job.instance_at as *const u8, &mut activity_bytes)
                                .then(|| instance_activity(&activity_bytes, &t.live.table))
                        }
                        _ => None,
                    };
                    let candidate = TlRefitCandidate {
                        state,
                        activity,
                        frame: crate::frame::current(),
                        every,
                        block: matches!(job.placement, Placement::Block { .. }),
                        standing: previous.as_ref().map(|p| {
                            let ordered = state.is_some() && (p.list == l.id() || standing_is(job.dest, p.build));
                            (p.gpu, p.top, p.updatable, ordered)
                        }),
                        dest: job.dest,
                        title_flags: job.flags,
                        posts: !job.posts.is_empty(),
                        scratch: (job.scratch_size(false), job.scratch_size(true)),
                    };
                    match tl_refit_plan(&candidate) {
                        Some(updates) => (flags | PERFORM_UPDATE, Some((updates, activity))),
                        None => (flags, Some((0, activity))),
                    }
                }
                _ => (job.flags, None),
            };
            let mut flags = resolved_build_flags(job_flags, source, job.top, geom_sig, amd);
            if !job.reuse_slab && matches!(job.placement, Placement::Slab) {
                // A later, updatable allocation can reuse this name before
                // the old copy list resets. A fresh lease requires a full
                // build, with its scratch rechecked below.
                flags &= !PERFORM_UPDATE;
            }
            let updating = flags & PERFORM_UPDATE != 0;
            // Diagnostics only. Never touch the mapped query under MAP.
            #[cfg(feature = "diagnostics")]
            if updating && previous.as_ref().is_some_and(|s| s.resized()) {
                C[C_UPDATE_RESIZED].fetch_add(1, Ordering::Relaxed);
            }
            if job.flags & PERFORM_UPDATE != 0 && !updating {
                C[C_UPDATE_WITHOUT].fetch_add(1, Ordering::Relaxed);
            }
            // A refit refused by the checks above is a full build: its count
            // of updates starts again.
            let tl_refit = tl_refit.map(|(updates, activity)| (if updating { updates } else { 0 }, activity));
            if tl_refit.is_some() {
                TL_REFIT_BUILDS[usize::from(updating)].fetch_add(1, Ordering::Relaxed);
            }
            let need = job.scratch_size(updating);
            // The title's scratch (a host address), or `None`: a range of
            // the layer's buffer, its offset given at publication.
            let title_scratch = match job.scratch {
                Some((gpu, range)) => {
                    let Some(at) = access.recheck_scratch(job.dest, gpu, range, need) else {
                        crate::rtmiss::note_once(job.dest, "build refused for its scratch; need", need);
                        continue;
                    };
                    Some(at)
                }
                None => None,
            };
            if job.top {
                if job.count > 0 && instances.is_none() {
                    Refusal::NoCopy.count();
                    discard_previous(job.dest, previous.as_ref());
                    access.release(job.dest);
                    continue;
                }
                // Even an empty TLAS may be bound before a later nonempty build.
                job.array = instance_array(job.dest, u64::from(job.count) * 4);
                if job.array.is_none() {
                    discard_previous(job.dest, previous.as_ref());
                    access.release(job.dest);
                    continue;
                }
            }
            let (holds, ranges) = instances.map_or((None, None), |t| {
                (Some(t.upload.holds.clone()), Some(t.live.ranges.clone()))
            });
            let instance_descs = instances.map_or(0, |t| t.gpu);
            let inputs = host_inputs(job.top, flags, job.count, &job.geometries, instance_descs);
            let info = job.info;
            // Keep the driver allocation outside the structure map's write lock.
            let updatable = flags & ALLOW_UPDATE != 0;
            let keep_whole = ready.rt_host.keep_whole(updatable);
            // A refit can lose ALLOW_COMPACTION in resolved_build_flags. If
            // the title asks for its size, answer on the CPU without restoring
            // the flag on the GPU or allocating a query for every refit.
            let post_flags = if keep_whole && !job.posts.is_empty() { job.flags } else { flags };
            let post_for_job = if updating && !was_compactable {
                None
            } else {
                compaction_buffer(&post, post_flags, || post_build(max_slots))
            };
            // Reuse a slab lease for a matching level if the build fits.
            // Refits stay in place and use the standing structure's size.
            let placed = match &job.placement {
                Placement::Block { resource, span, capacity } => {
                    Some((resource.clone(), job.dest, None, span.clone(), *capacity))
                }
                Placement::Slab => {
                    let reuse = old_lease.filter(|l| {
                        can_reuse_slab(
                            job.reuse_slab, source.map(|s| s.0), job.top, updating,
                            l.title, rehydrate, l.len, info.ResultDataMaxSizeInBytes,
                        )
                    });
                    if reuse.is_some() {
                        C[C_IN_PLACE].fetch_add(1, Ordering::Relaxed);
                    }
                    reuse.or_else(|| Lease::take(info.ResultDataMaxSizeInBytes, !rehydrate).map(Arc::new)).map(|l| {
                        let capacity = l.len;
                        (l.resource.clone(), l.gpu, Some(l), None, capacity)
                    })
                }
            };
            let Some((resource, gpu, lease, span, capacity)) = placed else {
                discard_previous(job.dest, previous.as_ref());
                access.release(job.dest);
                continue;
            };
            if updating && !previous.as_ref().is_some_and(|s| s.gpu == gpu) {
                discard_previous(job.dest, previous.as_ref());
                access.release(job.dest);
                continue;
            }
            let standing = previous.as_ref().map(|s| s.size);
            let Some(size) = build_write_size(flags, info.ResultDataMaxSizeInBytes, standing, capacity) else {
                C[C_LARGER].fetch_add(1, Ordering::Relaxed);
                discard_previous(job.dest, previous.as_ref());
                access.release(job.dest);
                continue;
            };
            // A bottom level's copy: in its own range again where its structure is built in
            // place (an update always is) and the range is large enough, else in a new one. A
            // top level built before keeps the range it was built with, so a structure built
            // in place whose copy moved is read through its old copy until the next top-level
            // build: positions of before, bounded by that copy's own counts.
            let range = if job.top {
                job.array.clone()
            } else {
                let (len, triangles) = copy_len(&job.geometries);
                let triangles = opt::copied_triangles(triangles);
                let own = previous.as_ref()
                    .filter(|s| !s.top && s.gpu == gpu)
                    .and_then(|s| s.range.clone())
                    .filter(|r| r.len >= len);
                if triangles == 0 {
                    None
                } else if let Some(own) = own {
                    POS[X_IN_PLACE].fetch_add(1, Ordering::Relaxed);
                    Some(own)
                } else {
                    allocate(len, triangles, false)
                }
            };
            let counter = match (rehydrate, job.top, updating) {
                (true, ..) => C_REHYDRATES,
                (_, true, _) => C_TOPS,
                (_, _, true) => C_UPDATES,
                _ => C_BUILDS,
            };
            pending_bottom |= !job.top;
            accepted.push(AcceptedBuild {
                k,
                dest: job.dest,
                previous: expected_latest,
                title_scratch,
                need,
                post: post_for_job,
                keep_whole,
                updating,
                tl_refit,
                counter,
                desc: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                    DestAccelerationStructureData: gpu,
                    Inputs: inputs,
                    SourceAccelerationStructureData: if updating { gpu } else { 0 },
                    ScratchAccelerationStructureData: 0,
                },
                structure: Structure {
                    resource,
                    gpu,
                    size,
                    lease,
                    span,
                    top: job.top,
                    updatable,
                    build_flags: flags & !PERFORM_UPDATE,
                    geom_sig,
                    holds,
                    range,
                    ranges,
                    compactable: compactable_after_build(flags, updating, false),
                    compacted: None,
                    refitted: updating,
                    updated: None,
                },
            });
        }
        publish_builds(&mut accepted, &mut published_into, &mut access);
    }
    #[cfg(feature = "diagnostics")]
    let mut published_cursor = 0;
    #[cfg(feature = "diagnostics")]
    for (k, updating) in published {
        let job = &mut jobs[k];
        if job.top {
            if let Some(t) = next_indexed(tables, &mut published_cursor, k) {
                count_instances(&job.described, &t.live);
            }
            let described = Arc::new(std::mem::take(&mut job.described));
            with(&TOPS, |m| {
                let builds = m.entry(job.dest).or_default();
                builds.push_front(described);
                builds.truncate(KEPT_BUILDS);
            });
        } else {
            let how = match (rehydrate, updating, job.flags & 0x20 != 0) {
                (true, ..) => "rehydrated",
                (_, true, _) => "updated",
                (_, false, true) => "built (an update without a structure)",
                _ => "built",
            };
            let geometries = job
                .geometries
                .iter()
                .enumerate()
                .map(|(g, d)| {
                    // SAFETY: triangle descriptions (`geometry` makes only those).
                    let t = unsafe { d.Anonymous.Triangles };
                    Geometry {
                        vertex_format: t.VertexFormat.0 as u32,
                        stride: t.VertexBuffer.StrideInBytes,
                        vertices: t.VertexCount,
                        index_format: t.IndexFormat.0 as u32,
                        indices: t.IndexCount,
                        transform: t.Transform3x4 != 0,
                        packed: job.decodes.iter().any(|x| x.0 == g),
                        quantised: job.positions.iter().any(|x| x.0 == g),
                        opaque: d.Flags.0 & 1 != 0,
                        source: job.sources[g],
                    }
                })
                .collect();
            with(&MADE, |m| m.insert(job.dest, Made { how: how.to_owned(), geometries }));
        }
    }
    let post = post.into_inner().flatten().filter(|_| slots != 0);
    // Failed batches can only have dispatched decoders into private buffers.
    let decoded_bytes = if written.is_empty() { 0 } else { decoded };
    let finish_preparation = || {
        if decoded_bytes != 0 {
            l.hold(Box::new(CountedBytes::new(&TRANSIENT, decoded_bytes)));
        }
        for w in written.iter() {
            l.keep(w);
        }
        if passes {
            // SAFETY: an open list with preparation dispatches to order.
            unsafe { l.list.ResourceBarrier(&[uav_barrier()]) };
        }
        passes
    };
    if descs.is_empty() {
        return finish_preparation();
    }
    let pure_level = descs.iter().all(|(_, k, _)| jobs[*k].top == jobs[descs[0].1].top);
    if descs.iter().any(|(_, k, _)| jobs[*k].top) {
        C[C_TOP_BATCHES].fetch_add(1, Ordering::Relaxed);
    }
    if scratch_len != 0 && !pure_level && coalesce {
        scratch_len = pack_level_scratch(descs.iter().zip(build_memory.iter_mut()).map(|((_, k, _), m)| (jobs[*k].top, m)));
    }
    SCRATCH_MOST.fetch_max(scratch_len, Ordering::Relaxed);
    let private_scratch = if scratch_len != 0 {
        // Reuse the same bounded pool as redirected title scratch. A rounded
        // allocation may fail where the original exact allocation fits.
        let make = |bytes| buffer(bytes, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "ray tracing scratch");
        let pooled = (parallel_rt && parallel_builds() && scratch_len <= PARALLEL_SCRATCH_LIMIT)
            .then(|| recording_scratch(&SCRATCH_POOL, l.id(), scratch_len, make)).flatten().map(ScratchLease::Shared);
        let Some(scratch) = pooled.or_else(|| {
            take_transient_uav(scratch_len, false, "ray tracing scratch").map(ScratchLease::Pooled)
        }) else {
            // Dropping the unattached recording cancels exactly these builds.
            return finish_preparation();
        };
        Some(scratch)
    } else {
        None
    };
    let parallel = if private_scratch.is_none() && descs.len() > 1 && parallel_builds() && !ordered_disjoint(build_memory) {
        let allocate = |bytes| {
            recording_scratch(&SCRATCH_POOL, l.id(), bytes, |size| {
                buffer(size, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "ray tracing parallel scratch")
            })
        };
        let common = (coalesce && pure_level && (parallel_rt || !jobs[descs[0].1].top))
            .then(|| shared_title_plan(descs.iter().map(|(d, _, _)| d.DestAccelerationStructureData), build_memory))
            .flatten();
        if let Some(plan) = common {
            plan.assign(build_memory, allocate)
        } else if coalesce && (parallel_rt || (pure_level && !jobs[descs[0].1].top))
            && let Some(plan) = mixed_title_plan(build_memory, |i| {
                let (desc, k, _) = &descs[i];
                (jobs[*k].top, desc.DestAccelerationStructureData)
            })
        {
            plan.assign(build_memory, allocate)
        } else {
            let builds = descs.iter().zip(build_memory.iter_mut()).map(|((desc, k, _), memory)| {
                (jobs[*k].top, desc.DestAccelerationStructureData, memory)
            });
            parallel_scratch(builds, coalesce, parallel_rt, allocate)
        }
    } else {
        None
    };
    l.hold(Box::new(access));
    l.note_rt_write();
    let mut transient = decoded_bytes + scratch_len;
    let mut instances_prepared = InstanceBatch::default();
    let mut bound_table = None;
    let mut table_cursor = 0;
    for (_, k, _) in descs.iter() {
        let Some(table) = next_indexed(tables, &mut table_cursor, *k) else { continue };
        let job = &jobs[*k];
        let (source, bias) = job.instances.unwrap();
        let array = job.array.as_ref().unwrap();
        let addresses = table.upload.addresses;
        let (first, synchronize) = instances_prepared.push(array.at, passes);
        if first {
            ready.copies.instances.bind(l);
            l.keep(&ready.counts);
        }
        let array_gpu = ready.copies.gpu + array.at;
        let out_gpu = table.gpu;
        // SAFETY: an open list, live buffers.
        unsafe {
            let mask = table.live.gpu.as_ref().map_or(0, |gpu| gpu.group_mask);
            let constants = [job.count, table.live.entries, bias, mask];
            l.list.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
            l.list.SetComputeRootShaderResourceView(1, source - u64::from(bias));
            if bound_table != Some(addresses) {
                l.list.SetComputeRootShaderResourceView(2, addresses[0]);
                l.list.SetComputeRootShaderResourceView(3, addresses[1]);
                l.list.SetComputeRootShaderResourceView(4, addresses[2]);
                bound_table = Some(addresses);
            }
            l.list.SetComputeRootUnorderedAccessView(5, out_gpu);
            if first {
                l.list.SetComputeRootUnorderedAccessView(
                    6,
                    ready.counts_gpu + u64::from(larp_shader::emit::sites::RT_COUNTS) * 4,
                );
            }
            l.list.SetComputeRootUnorderedAccessView(7, array_gpu);
            match synchronize {
                InstanceWait::None => {}
                // The title may have produced the input descriptors by compute.
                InstanceWait::PriorWork if parallel_rt => prepare_builds(l),
                InstanceWait::PriorWork => l.list.ResourceBarrier(&[uav_barrier()]),
                InstanceWait::SameArray => l.list.ResourceBarrier(&[pool_uav_barrier(&ready.copies._pool)]),
            }
            l.list.Dispatch(job.count.div_ceil(64), 1, 1);
        }
        POS[X_ARRAYS].fetch_add(1, Ordering::Relaxed);
        passes = true;
        transient += instance_bytes(job.count);
        // Slices from one resource are consecutive, even if some builds
        // were rejected. Transition each resource exactly once.
        if written.last() != Some(&table.out) {
            written.push(table.out.clone());
        }
    }
    // Keep the UAV -> SRV transitions. The post-build query buffer is
    // independent and can join the same ResourceBarrier call.
    for w in written.iter() {
        before.push(transition(w, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE));
        l.keep(w);
    }
    if !coalesce && !before.is_empty() {
        // SAFETY: an open list, live buffers in unordered access.
        unsafe { l.list.ResourceBarrier(before) };
        before.clear();
    }
    // SAFETY: a live buffer.
    let scratch = private_scratch.as_deref().or(parallel.as_deref());
    let base = scratch.map_or(0, |s| unsafe { s.GetGPUVirtualAddress() });
    // If a preparation pass started this batch, it already ordered prior
    // title work. The output transitions above order the decoded build inputs.
    if !passes {
        // Unknown title inputs, prior traversals, scratch and position-pool reads.
        if parallel_rt {
            prepare_builds(l);
        } else {
            before.push(uav_barrier());
        }
    }
    if let Some(p) = &post {
        before.push(transition(&p.resource, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_UNORDERED_ACCESS));
    }
    if !before.is_empty() {
        // SAFETY: an open list; the post-build buffer starts in common.
        unsafe { l4.ResourceBarrier(before) };
    }
    l.used_pipeline_static("[layer: host ray-tracing builds]");
    // The copies of the positions, from what the builds read.
    if !writes.is_empty() {
        write_copies(&ready.copies, l, &jobs, writes);
        passes = true;
    }
    l.flush_pending_barriers();
    if ready.rt_host.order_position_copies(!writes.is_empty()) {
        // NVIDIA/vkd3d-proton can hang if builds overlap position dispatches
        // (#6204). This is separate from the inter-build scratch barriers.
        // SAFETY: an open list, after the position copies and before any build.
        unsafe { l4.ResourceBarrier(&[uav_barrier()]) };
    }
    crate::cardzones::own(l, "layer: ray-tracing structure builds");
    // Whether `post` leaves the builds in copy source ([`give_sizes`]).
    let post_ready;
    // SAFETY: an open list; the structures, scratch and inputs live while the list holds
    // them; the geometry descriptions live through the calls.
    unsafe {
        // (the post-build buffer's GPU address: a live buffer)
        let post_gpu = post.as_ref().map_or(0, |p| p.resource.GetGPUVirtualAddress());
        // Whether any build's scratch is the title's (its resource is not
        // known here, so an inter-build barrier then stays global).
        let title_scratch = !narrow && !coalesce && build_memory.iter().any(|m| matches!(m.scratch, BuildScratch::TitleAddress(_)));
        // Most title batches advance through separate result and scratch
        // arenas. Prove that case in one pass without building two trees.
        let ranges = descs.iter().zip(build_memory.iter()).map(|((d, k, _), m)| {
            (jobs[*k].top, d.DestAccelerationStructureData, m)
        });
        let independent = coalesce && descs.len() > 1 && ordered_builds(ranges, base);
        // Put the longest TLAS on the GPU first so the smaller trees
        // can overlap it. Only move independent builds, after instance
        // translation and publication in title order. Never reorder
        // refits, post-build queries, or a BLAS/TLAS dependency.
        if independent && parallel_rt && jobs[descs[0].1].top && post.is_none()
            && let Some(first) = largest_full_top(descs.iter().map(|(_, k, _)| {
                let job = &jobs[*k];
                (job.count, job.flags, !job.posts.is_empty())
            }))
        {
            descs.swap(0, first);
            build_memory.swap(0, first);
        }
        let mut batch = (descs.len() > 1 && !independent).then(BuildBatch::default);
        // Publication appends a generation for each accepted descriptor. Only
        // TLAS descriptors can be reordered, and those always require a full
        // wait because their BLAS reads are not enumerated here.
        let segment_barriers = |range: std::ops::Range<usize>, include_pool: bool| {
            if !narrow {
                return None;
            }
            let resources = range.flat_map(|i| {
                let (desc, k, slot) = &descs[i];
                let job = &jobs[*k];
                let dest = recording.writes.get(i)
                    .filter(|(_, g)| !job.top && g.gpu == desc.DestAccelerationStructureData)
                    .map(|(_, g)| &g.resource);
                let scratch = match build_memory[i].scratch {
                    BuildScratch::TitleAddress(_) => job.scratch_buffer.as_ref(),
                    BuildScratch::LayerOffset(_) => scratch,
                };
                let query = slot.is_some_and(|s| s.query).then(|| post.as_ref().map(|p| &p.resource));
                [dest, scratch].into_iter().chain(query)
            });
            let pool = (include_pool && !writes.is_empty()).then_some(Some(&ready.copies._pool));
            narrow_rt_resources(resources.chain(pool), |r| r.as_raw() as usize)
        };
        let mut segment_start = 0;
        for (i, ((desc, k, slot), memory)) in descs.iter().zip(build_memory.iter()).enumerate() {
            let mut desc = *desc;
            desc.ScratchAccelerationStructureData = memory.scratch.address(base);
            if batch.as_mut().is_some_and(|batch| {
                batch.push(
                    jobs[*k].top,
                    desc.DestAccelerationStructureData,
                    memory.size,
                    desc.ScratchAccelerationStructureData,
                    memory.need,
                )
            }) {
                // A TLAS may read any BLAS. Order the entire preceding
                // segment once, including scratch reused by the next one.
                C[C_BUILD_BARRIERS].fetch_add(1, Ordering::Relaxed);
                if let Some(resources) = segment_barriers(segment_start..i, false) {
                    let barriers: smallvec::SmallVec<[_; 8]> = resources.into_iter().map(resource_uav_barrier).collect();
                    l4.ResourceBarrier(&barriers);
                } else if coalesce && parallel_rt {
                    order_build_segment(l);
                } else if coalesce || narrow {
                    l4.ResourceBarrier(&[uav_barrier()]);
                } else {
                    l4.ResourceBarrier(&build_barriers(build_resources, scratch, title_scratch));
                }
                segment_start = i;
            }
            let info = slot.filter(|s| s.query).map(|s| D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC {
                DestBuffer: post_gpu + 8 * u64::from(s.index),
                InfoType: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE,
            });
            l4.BuildRaytracingAccelerationStructure(&desc, info.as_ref().map(std::slice::from_ref));
        }
        // Also order the shared position/instance pool, counters, title scratch
        // and later title writes to inputs read here, including on rehydrate.
        let mut after = smallvec::SmallVec::<[D3D12_RESOURCE_BARRIER; 2]>::new();
        // Whether a compacted size may be copied out of `post` on the card
        // ([`give_sizes`]); answers into the GPU's own staging memory are
        // read by the CPU after the list ran and need no barrier.
        let copies_post = post.is_some() && descs.iter().any(|(_, k, slot)| {
            slot.is_some() && jobs[*k].posts.iter().any(|&dest| post_copied_on_card(dest))
        });
        // Every level change already emitted an inter-build wait. The
        // final wait has the same producer and consumer scopes for mixed
        // batches, including the last segment's scratch and position UAVs.
        let defer = parallel_rt && (pure_level || coalesce) && !copies_post;
        if !defer {
            if let Some(resources) = segment_barriers(segment_start..descs.len(), true) {
                after.extend(resources.into_iter().map(resource_uav_barrier));
            } else {
                after.push(uav_barrier());
            }
        }
        post_ready = !post_transition_skippable(rt_lean_barriers(), copies_post);
        if let Some(p) = post.as_ref().filter(|_| post_ready) {
            after.push(transition(&p.resource, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE));
        }
        if !after.is_empty() {
            l4.ResourceBarrier(&after);
        }
        if defer {
            // HostList merges compatible waits and flushes at the next GPU
            // command or Close. Keep the query transition immediate above.
            l.queue_barriers(&[post_build_wait()], &[]);
        }
    }
    if transient != 0 {
        recording.transient = Some(CountedBytes::new(&TRANSIENT, transient));
    }
    recording.attach(l);
    give_sizes(l, post.as_ref(), post_ready, &jobs, descs);
    if let Some(lease) = private_scratch.or(parallel.map(ScratchLease::Shared)) {
        // The recording, including any replays, owns the exclusive use
        // through the last submission. Never recycle by frame number.
        l.hold(Box::new(lease));
    }
    drop(jobs);
    passes
}

/// Scope the producer wait to the decoder, instance and AS build stages.
/// A direct list can also consume title UAVs written by graphics shaders.
/// Adapted from larp-more-better v0.6.3 (GPL-3.0-or-later).
fn prepare_builds(l: &HostList) {
    // SAFETY: the list is open and the barrier and group live through Barrier.
    unsafe {
        let shading = if l.list.GetType() == D3D12_COMMAND_LIST_TYPE_DIRECT {
            D3D12_BARRIER_SYNC_ALL_SHADING
        } else {
            D3D12_BARRIER_SYNC_COMPUTE_SHADING
        };
        let build = D3D12_BARRIER_SYNC_BUILD_RAYTRACING_ACCELERATION_STRUCTURE;
        let writes = D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_WRITE
            | D3D12_BARRIER_ACCESS_UNORDERED_ACCESS;
        let wait = D3D12_GLOBAL_BARRIER {
            SyncBefore: shading | build | D3D12_BARRIER_SYNC_COPY_RAYTRACING_ACCELERATION_STRUCTURE | D3D12_BARRIER_SYNC_COPY,
            SyncAfter: build | D3D12_BARRIER_SYNC_COMPUTE_SHADING,
            AccessBefore: writes | D3D12_BARRIER_ACCESS_COPY_DEST,
            AccessAfter: writes | D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_READ | D3D12_BARRIER_ACCESS_SHADER_RESOURCE,
        };
        l.list7.Barrier(&[D3D12_BARRIER_GROUP {
            Type: D3D12_BARRIER_TYPE_GLOBAL,
            NumBarriers: 1,
            Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &wait },
        }]);
    }
}

fn order_build_segment(l: &HostList) {
    let wait = inter_build_wait();
    // SAFETY: an open recording and a live global barrier for the call.
    unsafe {
        l.list7.Barrier(&[D3D12_BARRIER_GROUP {
            Type: D3D12_BARRIER_TYPE_GLOBAL,
            NumBarriers: 1,
            Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &wait },
        }]);
    }
}

/// One dependency boundary between build segments, adapted from
/// larp-more-better v0.6.3 (GPL-3.0-or-later). Order scratch, results
/// and TLAS reads without stalling unrelated graphics or copy work.
/// The final consumer wait still covers all stages.
fn inter_build_wait() -> D3D12_GLOBAL_BARRIER {
    let stages = D3D12_BARRIER_SYNC_BUILD_RAYTRACING_ACCELERATION_STRUCTURE | D3D12_BARRIER_SYNC_COMPUTE_SHADING;
    let writes = D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_WRITE | D3D12_BARRIER_ACCESS_UNORDERED_ACCESS;
    D3D12_GLOBAL_BARRIER {
        SyncBefore: stages,
        SyncAfter: stages,
        AccessBefore: writes,
        AccessAfter: writes | D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_READ,
    }
}

/// Order AS and scratch writes plus the shared positions and instance UAVs.
/// The consumer can be graphics, compute, a copy, or another AS operation.
fn post_build_wait() -> crate::barriers::Global {
    use crate::barriers::{ACCESS_COMMON, ACCESS_UNORDERED_ACCESS, Global, SYNC_ALL, SYNC_COMPUTE_SHADING};
    Global {
        sync: [D3D12_BARRIER_SYNC_BUILD_RAYTRACING_ACCELERATION_STRUCTURE.0 as u32 | SYNC_COMPUTE_SHADING, SYNC_ALL],
        access: [D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_WRITE.0 as u32 | ACCESS_UNORDERED_ACCESS, ACCESS_COMMON],
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires an isolated D3D12 adapter with hardware ray tracing"]
fn deferred_rt_wait_orders_scratch_reuse_and_flushes_at_close() {
    let host = host().expect("D3D12 host");
    let device = host.device.cast::<ID3D12Device5>().unwrap();
    let inputs = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        ..Default::default()
    };
    let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
    // SAFETY: valid empty TLAS inputs and writable result storage.
    unsafe { device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut info) };
    let output = buffer(info.ResultDataMaxSizeInBytes, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE, "test TLAS").unwrap();
    let scratch = buffer(info.ScratchDataSizeInBytes.max(256), D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "test scratch").unwrap();
    let list = host.new_list().unwrap();
    let l4 = list.list.cast::<ID3D12GraphicsCommandList4>().unwrap();
    for pass in 0..3 {
        list.note_gpu_work();
        if pass == 1 {
            order_build_segment(&list);
        } else {
            prepare_builds(&list);
        }
        // SAFETY: both allocations live through the synchronous submission.
        unsafe {
            l4.BuildRaytracingAccelerationStructure(&D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                DestAccelerationStructureData: output.GetGPUVirtualAddress(),
                ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress(),
                SourceAccelerationStructureData: 0,
                Inputs: inputs.clone(),
            }, None);
        }
        if pass != 0 {
            list.queue_barriers(&[post_build_wait()], &[]);
        }
    }
    list.close();
    host.execute(&[&list]);
    // SAFETY: the adapter and device remain live.
    unsafe { device.GetDeviceRemovedReason() }.unwrap();
}

/// Instance dispatches share a pipeline and can overlap when they write
/// different pool allocations. The diagnostic count uses an atomic add.
#[derive(Default)]
struct InstanceBatch {
    arrays: Titles,
}

#[derive(Debug, PartialEq, Eq)]
enum InstanceWait {
    None,
    PriorWork,
    SameArray,
}

impl InstanceBatch {
    /// Whether to bind the pass and whether to order preceding GPU work.
    fn push(&mut self, at: u64, already_ordered: bool) -> (bool, InstanceWait) {
        let first = self.arrays.len == 0;
        let repeated = !self.arrays.insert(at);
        let wait = if first && !already_ordered {
            InstanceWait::PriorWork
        } else if repeated {
            // This orders all preceding writes to the pool, so only
            // remember the array about to be written in the new interval.
            self.arrays.clear();
            self.arrays.insert(at);
            InstanceWait::SameArray
        } else {
            InstanceWait::None
        };
        (first, wait)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BuildScratch {
    TitleAddress(u64),
    LayerOffset(u64),
}

impl BuildScratch {
    fn address(self, base: u64) -> u64 {
        match self {
            Self::TitleAddress(address) => address,
            Self::LayerOffset(offset) => base + offset,
        }
    }
}

struct BuildMemory {
    scratch: BuildScratch,
    need: u64,
    size: u64,
}

/// Builds of one batch that share title scratch run side by side on scratch
/// of their own from the pooled ring (`LARP_RT_PARALLEL`, default on; `=0`,
/// `off` or `false` keeps them one after another on the title's scratch).
fn parallel_builds() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| crate::renderopt::enabled_by_default("LARP_RT_PARALLEL"))
}

fn coalesce_build_barriers() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::optimization("LARP_RT_BARRIER_COALESCE"))
}

fn ordered_disjoint(memory: &[BuildMemory]) -> bool {
    memory.windows(2).all(|pair| match (pair[0].scratch, pair[1].scratch) {
        (BuildScratch::TitleAddress(a), BuildScratch::TitleAddress(b)) => a.saturating_add(pair[0].need.max(1)) <= b,
        _ => false,
    })
}

fn largest_full_top(builds: impl Iterator<Item = (u32, u32, bool)>) -> Option<usize> {
    let (mut first, mut largest) = (0, 0);
    for (i, (count, flags, queried)) in builds.enumerate() {
        if queried || flags & (ALLOW_COMPACTION | PERFORM_UPDATE) != 0 {
            return None;
        }
        if count > largest {
            first = i;
            largest = count;
        }
    }
    (first != 0).then_some(first)
}

/// Sufficient proof only. Unordered or interleaved ranges, a level change and
/// address overflow go through the full dependency tracker. Use actual
/// post-redirection GPU addresses, including slab destinations.
fn ordered_builds<'a>(builds: impl Iterator<Item = (bool, u64, &'a BuildMemory)>, base: u64) -> bool {
    let (mut first_result, mut first_scratch) = (u64::MAX, u64::MAX);
    let (mut result_end, mut scratch_end) = (0, 0);
    let mut level = None;
    for (top, dest, memory) in builds {
        let scratch = memory.scratch.address(base);
        if level.replace(top).is_some_and(|prior| prior != top) || dest < result_end || scratch < scratch_end {
            return false;
        }
        first_result = first_result.min(dest);
        first_scratch = first_scratch.min(scratch);
        let Some(end) = dest.checked_add(memory.size.max(1)) else { return false };
        result_end = end;
        let Some(end) = scratch.checked_add(memory.need.max(1)) else { return false };
        scratch_end = end;
    }
    result_end <= first_scratch || scratch_end <= first_result
}

/// A change of level always orders the entire previous segment, even
/// when the first build of the new segment uses title scratch. Reuse
/// private offsets only there. BuildBatch checks the final addresses.
fn pack_level_scratch<'a>(builds: impl Iterator<Item = (bool, &'a mut BuildMemory)>) -> u64 {
    let (mut level, mut cursor, mut peak) = (None, 0, 0);
    for (top, memory) in builds {
        if level.replace(top) != Some(top) {
            cursor = 0;
        }
        if let BuildScratch::LayerOffset(offset) = &mut memory.scratch {
            *offset = cursor;
            cursor += memory.need.max(1).next_multiple_of(256);
            peak = peak.max(cursor);
        }
    }
    peak
}

const PARALLEL_SCRATCH_LIMIT: u64 = 16 << 20;

/// Each slot holds (capacity, resource, recording id). A later batch of
/// the same native list is ordered by the previous batch's final UAV
/// barrier or post_build_wait. Reset assigns a fresh id. Other recordings
/// must prove exclusive ownership, including across replay.
type ScratchPool<T> = Mutex<Vec<(u64, Arc<T>, u64)>>;
static SCRATCH_POOL: ScratchPool<ID3D12Resource> = Mutex::new(Vec::new());
const SCRATCH_SLOTS: usize = 8;
const SCRATCH_POOL_BYTES: u64 = 32 << 20;

#[cfg(test)]
fn pooled_scratch<T>(pool: &ScratchPool<T>, bytes: u64, make: impl FnOnce(u64) -> Option<T>) -> Option<Arc<T>> {
    recording_scratch(pool, 0, bytes, make)
}

fn recording_scratch<T>(pool: &ScratchPool<T>, list: u64, bytes: u64, make: impl FnOnce(u64) -> Option<T>) -> Option<Arc<T>> {
    if !(1..=PARALLEL_SCRATCH_LIMIT).contains(&bytes) {
        return None;
    }
    {
        let mut slots = pool.lock().unwrap_or_else(|e| e.into_inner());
        // Prefer a slot already pinned by this recording, leaving idle
        // ones free for another worker. Zero means no recording identity.
        if list != 0 && let Some((_, resource, _)) = slots.iter().find(|(n, _, id)| *id == list && *n >= bytes) {
            return Some(resource.clone());
        }
        for (size, resource, owner) in slots.iter_mut() {
            if *size >= bytes && Arc::get_mut(resource).is_some() {
                *owner = list;
                return Some(resource.clone());
            }
        }
    }
    let size = bytes.max(64 << 10).next_power_of_two();
    let resource = Arc::new(make(size)?);
    // Keep a pool warmed on small batches useful when larger spawns
    // arrive. Drop displaced resources only after unlocking the pool.
    let mut displaced = smallvec::SmallVec::<[Arc<T>; SCRATCH_SLOTS]>::new();
    let mut slots = pool.lock().unwrap_or_else(|e| e.into_inner());
    let mut total = slots.iter().map(|s| s.0).sum::<u64>() + size;
    while slots.len() >= SCRATCH_SLOTS || total > SCRATCH_POOL_BYTES {
        let Some(i) = slots.iter_mut().position(|(n, r, _)| *n < size && Arc::get_mut(r).is_some()) else { break };
        let (n, old, _) = slots.remove(i);
        total -= n;
        displaced.push(old);
    }
    if slots.len() < SCRATCH_SLOTS && total <= SCRATCH_POOL_BYTES {
        let at = slots.partition_point(|s| s.0 < size);
        slots.insert(at, (size, resource.clone(), list));
    }
    // A saturated pool never waits on a flight. Overflow is list-local.
    Some(resource)
}

/// Takes every slot of `pool` no recording holds (the same `get_mut` proof
/// [`recording_scratch`] reuses a slot on): the buffers, to be retired with no
/// lock held, and their bytes. Slots a recording holds stay in the pool.
fn drain_idle_scratch<T>(pool: &ScratchPool<T>) -> (Vec<T>, u64) {
    let idle: Vec<(u64, Arc<T>, u64)> = {
        let mut slots = pool.lock().unwrap_or_else(|e| e.into_inner());
        slots.extract_if(.., |(_, r, _)| Arc::get_mut(r).is_some()).collect()
    };
    let bytes = idle.iter().map(|s| s.0).sum();
    // (out of the pool, each Arc is the only one)
    (idle.into_iter().filter_map(|(_, r, _)| Arc::into_inner(r)).collect(), bytes)
}

/// When every build of one level aliases the same title scratch, leave the
/// largest one there. This can fit an entire segment in the bounded pool
/// even when redirecting the second build alone would exhaust it.
struct SharedTitlePlan {
    keep: usize,
    bytes: u64,
}

fn shared_title_plan(dests: impl ExactSizeIterator<Item = u64>, memory: &[BuildMemory]) -> Option<SharedTitlePlan> {
    if dests.len() != memory.len() || memory.len() < 2 {
        return None;
    }
    let BuildScratch::TitleAddress(title) = memory[0].scratch else { return None };
    let (mut keep, mut largest, mut total) = (0, 0, 0u64);
    let (mut first, mut end) = (u64::MAX, 0);
    for (i, (dest, m)) in dests.zip(memory).enumerate() {
        // Slab allocations can descend or extend either end of the
        // occupied interval. Interior holes still go through BuildBatch.
        let dest_end = dest.checked_add(m.size.max(1))?;
        if m.scratch != memory[0].scratch || (dest < end && dest_end > first) {
            return None;
        }
        first = first.min(dest);
        end = end.max(dest_end);
        let size = m.need.max(1).checked_next_multiple_of(256)?;
        total = total.checked_add(size)?;
        if size > largest {
            keep = i;
            largest = size;
        }
    }
    let bytes = total - largest;
    if bytes > PARALLEL_SCRATCH_LIMIT || (title < end && title.checked_add(largest)? > first) {
        return None;
    }
    Some(SharedTitlePlan { keep, bytes })
}

impl SharedTitlePlan {
    fn assign<T>(self, memory: &mut [BuildMemory], allocate: impl FnOnce(u64) -> Option<T>) -> Option<T> {
        // No staging vector. On failure every original address is intact.
        let buffer = allocate(self.bytes)?;
        self.apply(memory);
        Some(buffer)
    }

    fn apply(self, memory: &mut [BuildMemory]) {
        let mut cursor = 0;
        for (i, m) in memory.iter_mut().enumerate() {
            if i != self.keep {
                m.scratch = BuildScratch::LayerOffset(cursor);
                cursor += m.need.max(1).next_multiple_of(256);
            }
        }
        debug_assert_eq!(cursor, self.bytes);
        REDIRECTED_BUILDS.fetch_add((memory.len() - 1) as u64, Ordering::Relaxed);
    }
}

/// Within each level keep the largest user of *each* distinct title
/// scratch range. E.g. A, B, A, B must not spend the whole redirect
/// budget on the last two builds when the first two are much smaller.
/// Sort indices only. Recording still checks actual addresses in order.
struct MixedTitlePlan {
    redirects: smallvec::SmallVec<[(usize, u64); 16]>,
    peak: u64,
}

fn mixed_title_plan(memory: &[BuildMemory], at: impl Fn(usize) -> (bool, u64)) -> Option<MixedTitlePlan> {
    let mut plan = MixedTitlePlan { redirects: smallvec::SmallVec::new(), peak: 0 };
    let mut indices = smallvec::SmallVec::<[usize; 32]>::new();
    let mut first = 0;
    while first < memory.len() {
        let top = at(first).0;
        let mut end = first + 1;
        while end < memory.len() && at(end).0 == top {
            end += 1;
        }
        if end > first + 1 {
            indices.clear();
            indices.extend(first..end);
            indices.sort_unstable_by_key(|&i| at(i).1);
            let start = at(indices[0]).1;
            let mut limit = start;
            for &i in &indices {
                let dest = at(i).1;
                if dest < limit || !matches!(memory[i].scratch, BuildScratch::TitleAddress(_)) {
                    return None;
                }
                limit = dest.checked_add(memory[i].size.max(1))?;
            }
            indices.sort_unstable_by_key(|&i| (memory[i].scratch.address(0), std::cmp::Reverse(memory[i].need), i));
            // A mandatory level wait permits reusing the same offsets.
            let (mut last, mut scratch_end, mut cursor) = (None, 0, 0u64);
            for &i in &indices {
                let title = memory[i].scratch.address(0);
                let need = memory[i].need.max(1);
                if last.replace(title) != Some(title) {
                    // Partial overlaps and aliases with results require
                    // the general dependency tracker.
                    if title < scratch_end {
                        return None;
                    }
                    scratch_end = title.checked_add(need)?;
                    if title < limit && scratch_end > start {
                        return None;
                    }
                } else {
                    plan.redirects.push((i, cursor));
                    cursor = cursor.checked_add(need.checked_next_multiple_of(256)?)?;
                    if cursor > PARALLEL_SCRATCH_LIMIT {
                        return None;
                    }
                }
            }
            plan.peak = plan.peak.max(cursor);
        }
        first = end;
    }
    Some(plan)
}

impl MixedTitlePlan {
    fn assign<T>(self, memory: &mut [BuildMemory], allocate: impl FnOnce(u64) -> Option<T>) -> Option<T> {
        if self.peak == 0 {
            return None;
        }
        let buffer = allocate(self.peak)?;
        REDIRECTED_BUILDS.fetch_add(self.redirects.len() as u64, Ordering::Relaxed);
        for (i, offset) in self.redirects {
            memory[i].scratch = BuildScratch::LayerOffset(offset);
        }
        Some(buffer)
    }
}

fn parallel_scratch<'a, T>(
    builds: impl Iterator<Item = (bool, u64, &'a mut BuildMemory)>,
    reuse_after_barrier: bool,
    parallel_tlas: bool,
    allocate: impl FnOnce(u64) -> Option<T>,
) -> Option<T> {
    let mut batch = BuildBatch::default();
    let mut bytes = 0;
    let mut peak = 0;
    let mut redirects = smallvec::SmallVec::<[(&mut BuildScratch, u64); 16]>::new();
    for (top, dest, memory) in builds {
        let BuildScratch::TitleAddress(title) = memory.scratch else { return None };
        let barrier = batch.push_with(top, dest, memory.size, title, memory.need, || {
            if top && !parallel_tlas {
                return false;
            }
            if memory.need.max(1) > PARALLEL_SCRATCH_LIMIT - bytes {
                return false;
            }
            redirects.push((&mut memory.scratch, bytes));
            bytes += memory.need.max(1).next_multiple_of(256);
            true
        });
        // Redirected ranges belong to a separate layer resource. At a
        // dependency (including scratch exhaustion) this build stays on
        // title scratch. Recording rechecks the real addresses and orders
        // that boundary before any later BLAS reuses the layer offsets.
        peak = peak.max(bytes);
        if reuse_after_barrier && barrier {
            bytes = 0;
        }
    }
    if peak == 0 {
        return None;
    }
    // Commit offsets only after allocation. Recording checks the actual GPU
    // addresses again, so allocation failure keeps the original barriers.
    let buffer = allocate(peak)?;
    REDIRECTED_BUILDS.fetch_add(redirects.len() as u64, Ordering::Relaxed);
    for (scratch, offset) in redirects {
        *scratch = BuildScratch::LayerOffset(offset);
    }
    Some(buffer)
}

/// Builds at one level can overlap while both results and scratch are
/// disjoint. Updates in this path read their own destination. A TLAS can
/// read any mapped BLAS, so changing levels ends the batch.
/// The ranges are kept sorted and coalesced (`LARP_BARRIERS_SORTED_RT`,
/// [`crate::barriers::RtRanges`]).
#[derive(Default)]
struct BuildBatch {
    top: Option<bool>,
    results: crate::barriers::RtRanges,
    scratch: crate::barriers::RtRanges,
}

impl BuildBatch {
    /// Adds a build and says whether a UAV barrier must precede it.
    fn push(&mut self, top: bool, dest: u64, result_size: u64, scratch: u64, scratch_size: u64) -> bool {
        self.push_with(top, dest, result_size, scratch, scratch_size, || false)
    }

    fn push_with(
        &mut self,
        top: bool,
        dest: u64,
        result_size: u64,
        scratch: u64,
        scratch_size: u64,
        redirect: impl FnOnce() -> bool,
    ) -> bool {
        let dest_end = dest.saturating_add(result_size.max(1));
        let scratch_end = scratch.saturating_add(scratch_size.max(1));
        let overlaps = |ranges: &crate::barriers::RtRanges, at, end| ranges.overlaps(at, end);
        // Tequila: a build's scratch over an earlier build's results, or its
        // results over an earlier scratch, is a dependency too (parallel
        // builds, `LARP_RT_PARALLEL`); only scratch over scratch may redirect.
        let dependency = self.top.is_some_and(|old| old != top)
            || overlaps(&self.results, dest, dest_end)
            || overlaps(&self.results, scratch, scratch_end)
            || overlaps(&self.scratch, dest, dest_end);
        let conflict = !dependency && overlaps(&self.scratch, scratch, scratch_end);
        if conflict && redirect() {
            self.results.insert(dest, dest_end);
            return false;
        }
        let barrier = dependency || conflict;
        if barrier {
            self.results.clear();
            self.scratch.clear();
        }
        self.top = Some(top);
        self.results.insert(dest, dest_end);
        self.scratch.insert(scratch, scratch_end);
        barrier
    }
}

#[cfg(test)]
mod prebuild_key_tests {
    use super::host_inputs;
    use super::prebuild::prebuild_key;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    fn triangles(vb: u64, ib: u64, transform: u64, vertices: u32, indices: u32, stride: u64) -> D3D12_RAYTRACING_GEOMETRY_DESC {
        D3D12_RAYTRACING_GEOMETRY_DESC {
            Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
            Flags: D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE,
            Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                    Transform3x4: transform,
                    IndexFormat: DXGI_FORMAT_R16_UINT,
                    VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                    IndexCount: indices,
                    VertexCount: vertices,
                    IndexBuffer: ib,
                    VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: vb, StrideInBytes: stride },
                },
            },
        }
    }

    fn key_of(top: bool, flags: u32, count: u32, geometries: &[D3D12_RAYTRACING_GEOMETRY_DESC], instances: u64) -> Option<Vec<u32>> {
        let inputs = host_inputs(top, flags, count, geometries, instances);
        let mut key = vec![0xDEAD];
        // SAFETY: `geometries` lives through the call.
        unsafe { prebuild_key(&inputs, &mut key) }.then_some(key)
    }

    #[test]
    fn bulk_build_records_use_the_correct_stride_and_field_width() {
        let mut words = [0u64; 20];
        words[10] = 0x1000;
        words[11] = (0x83 << 32) | 1;
        words[12] = 7;
        words[13] = 0x1234_5678_9abc_def0;
        words[15] = 0x5000;
        words[16] = 3;
        words[17] = 0x6000;
        let records = super::Records::read(words.as_ptr() as u64, 2);
        assert_eq!(records.u64(1, 0), Some(0x1000));
        let Ok(h) = records.header(1) else { panic!("valid header") };
        assert_eq!((h.top, h.flags, h.count, h.descs), (false, 3, 7, words[13]));
        assert_eq!(records.u64(1, 40), Some(0x5000));
        assert_eq!(records.u32(1, 48), Some(3));
        assert_eq!(records.u64(1, 56), Some(0x6000));
        assert!(super::Records::read(0, 1).words.is_none());
    }

    #[test]
    fn parallel_builds_are_on_unless_switched_off() {
        if std::env::var_os("LARP_RT_PARALLEL").is_none() {
            assert!(super::parallel_builds());
        }
    }

    #[test]
    fn same_shape_at_other_addresses_shares_a_key() {
        let a = [triangles(0x1000, 0x2000, 0, 300, 900, 12), triangles(0x3000, 0x4000, 0x50, 30, 90, 16)];
        let b = [triangles(0x9000, 0xA000, 0, 300, 900, 12), triangles(0xB000, 0xC000, 0x70, 30, 90, 16)];
        let ka = key_of(false, 0, 2, &a, 0).unwrap();
        assert_eq!(ka, key_of(false, 0, 2, &b, 0).unwrap());
        // (the scratch key's earlier contents are not kept)
        assert_ne!(ka[0], 0xDEAD);
    }

    #[test]
    fn every_field_a_driver_may_read_changes_the_key() {
        let base = [triangles(0x1000, 0x2000, 0, 300, 900, 12)];
        let k = key_of(false, 0, 1, &base, 0).unwrap();
        let variants = [
            triangles(0x1000, 0x2000, 0, 301, 900, 12),
            triangles(0x1000, 0x2000, 0, 300, 903, 12),
            triangles(0x1000, 0x2000, 0, 300, 900, 16),
            triangles(0x1000, 0x2000, 0x40, 300, 900, 12),
            triangles(0x1000, 0, 0, 300, 900, 12),
            triangles(0, 0x2000, 0, 300, 900, 12),
        ];
        for v in variants {
            assert_ne!(k, key_of(false, 0, 1, &[v], 0).unwrap());
        }
        let mut other_format = base;
        other_format[0].Anonymous.Triangles.IndexFormat = DXGI_FORMAT_R32_UINT;
        assert_ne!(k, key_of(false, 0, 1, &other_format, 0).unwrap());
        let mut other_flags = base;
        other_flags[0].Flags = D3D12_RAYTRACING_GEOMETRY_FLAG_NONE;
        assert_ne!(k, key_of(false, 0, 1, &other_flags, 0).unwrap());
        // Build flags (update allowed) and the geometry count.
        assert_ne!(k, key_of(false, 0x1, 1, &base, 0).unwrap());
        let two = [base[0], base[0]];
        assert_ne!(k, key_of(false, 0, 2, &two, 0).unwrap());
    }

    #[test]
    fn top_levels_key_on_count_flags_and_instances_present() {
        let k = key_of(true, 0, 64, &[], 0x1000).unwrap();
        assert_eq!(k, key_of(true, 0, 64, &[], 0x8000).unwrap());
        assert_ne!(k, key_of(true, 0, 65, &[], 0x1000).unwrap());
        assert_ne!(k, key_of(true, 0, 64, &[], 0).unwrap());
        // Flags the build keeps key apart (compaction); `ALLOW_UPDATE` does
        // only while top levels are not all built for refits (`LARP_RT_TL_REFIT`).
        assert_ne!(k, key_of(true, super::ALLOW_COMPACTION, 64, &[], 0x1000).unwrap());
        assert_eq!(k == key_of(true, 0x1, 64, &[], 0x1000).unwrap(), super::tl_refit_every().is_some());
        // A bottom level of the same count is another key.
        assert_ne!(k, key_of(false, 0, 0, &[], 0).unwrap());
    }

    #[test]
    fn pointer_layouts_are_not_kept() {
        let mut inputs = host_inputs(true, 0, 4, &[], 0x1000);
        inputs.DescsLayout = D3D12_ELEMENTS_LAYOUT_ARRAY_OF_POINTERS;
        let mut key = vec![1, 2, 3];
        // SAFETY: a top level reads no description.
        assert!(!unsafe { prebuild_key(&inputs, &mut key) });
        assert!(key.is_empty());
    }
}

#[cfg(test)]
mod uav_barrier_tests {
    use super::{build_barriers, scoped_uav_barriers, uav_barrier, uav_barriers_or_global};
    use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_BARRIER, D3D12_RESOURCE_BARRIER_TYPE_UAV, ID3D12Resource};

    /// Whether `barrier` is the global UAV barrier (`pResource` null).
    fn is_global(barrier: &D3D12_RESOURCE_BARRIER) -> bool {
        // SAFETY: every barrier here was just built as a UAV barrier.
        unsafe { barrier.Anonymous.UAV.pResource.is_none() }
    }

    #[test]
    fn inter_build_barrier_falls_back_to_global_for_unknown_scratch() {
        // The fallback is exactly one global UAV barrier (`pResource` null).
        let fallback = uav_barriers_or_global(std::iter::empty::<&ID3D12Resource>());
        assert_eq!(fallback.len(), 1);
        assert_eq!(fallback[0].Type, D3D12_RESOURCE_BARRIER_TYPE_UAV);
        assert!(is_global(&fallback[0]));
        assert!(scoped_uav_barriers(std::iter::empty::<&ID3D12Resource>()).is_empty());
        let global = uav_barrier();
        assert_eq!(global.Type, D3D12_RESOURCE_BARRIER_TYPE_UAV);
        assert!(is_global(&global));
        // A build on the title's scratch (resource unknown) stays global too.
        let titled = build_barriers(&[], None, true);
        assert_eq!(titled.len(), 1);
        assert!(is_global(&titled[0]));
        let no_scratch = build_barriers(&[], None, false);
        assert_eq!(no_scratch.len(), 1);
        assert!(is_global(&no_scratch[0]));
    }
}

#[cfg(test)]
mod build_batch_tests {
    use super::BuildScratch::{LayerOffset, TitleAddress};
    use super::{
        BuildBatch, BuildMemory, DecodeCache, InstanceBatch, InstanceWait, PARALLEL_SCRATCH_LIMIT,
        changed_position_views, instance_table, ordered_builds, ordered_disjoint, ordered_scratch_addresses,
        next_scratch, parallel_scratch,
    };
    use std::sync::Arc;

    fn build(need: u64) -> BuildMemory {
        BuildMemory { scratch: TitleAddress(0x8000), need, size: 256 }
    }

    #[test]
    fn scratch_is_reused_across_batches_only_in_the_same_recording() {
        let pool = super::ScratchPool::default();
        let first = super::recording_scratch(&pool, 10, 120_000, Some).unwrap();
        let other = super::recording_scratch(&pool, 20, 4096, Some).unwrap();
        assert!(!Arc::ptr_eq(&first, &other));
        drop(other);
        let replay = super::recording_scratch(&pool, 10, 4096, |_| panic!("same recording")).unwrap();
        assert!(Arc::ptr_eq(&first, &replay));
        drop(first);
        assert_eq!(super::drain_idle_scratch(&pool).1, 65536);
        assert!(super::recording_scratch(&pool, 11, 4096, |_| None).is_none());
        assert!(super::recording_scratch(&pool, 10, 140_000, |_| None).is_none());
        drop(replay);
        let reset = super::recording_scratch(&pool, 11, 4096, |_| panic!("now idle")).unwrap();
        assert_eq!(*reset, 131072);
        assert!(super::recording_scratch(&pool, 10, 4096, |_| None).is_none());
    }

    #[test]
    fn scratch_reuses_the_smallest_idle_slot_only_after_the_recording_drops() {
        let pool = super::ScratchPool::default();
        let a = super::pooled_scratch(&pool, 1, |_| Some(1)).unwrap();
        let b = super::pooled_scratch(&pool, 128 << 10, |_| Some(2)).unwrap();
        assert!(super::pooled_scratch(&pool, 1, |_| None).is_none());
        let replay = a.clone();
        drop(a);
        drop(b);
        let c = super::pooled_scratch(&pool, 1, |_| panic!("idle slot")).unwrap();
        assert_eq!(*c, 2);
        drop(c);
        drop(replay);
        assert_eq!(*super::pooled_scratch(&pool, 1, |_| panic!("idle slot")).unwrap(), 1);
        assert!(super::pooled_scratch(&pool, 256 << 10, |_| None).is_none());
    }

    #[test]
    fn scratch_pool_caps_residency_and_does_not_wait_for_busy_slots() {
        for size in [1, PARALLEL_SCRATCH_LIMIT] {
            let pool = super::ScratchPool::default();
            let busy: Vec<_> = (0..16).map(|i| super::pooled_scratch(&pool, size, |_| Some(i)).unwrap()).collect();
            assert_eq!(*busy[15], 15);
            let slots = pool.lock().unwrap();
            assert_eq!(slots.len(), if size == 1 { super::SCRATCH_SLOTS } else { 2 });
            assert!(slots.iter().map(|s| s.0).sum::<u64>() <= super::SCRATCH_POOL_BYTES);
        }
    }

    #[test]
    fn pressure_drains_only_idle_scratch_and_the_pool_refills() {
        let pool = super::ScratchPool::default();
        let held = super::pooled_scratch(&pool, 1, |n| Some(n)).unwrap();
        drop(super::pooled_scratch(&pool, 256 << 10, |n| Some(n)).unwrap());
        drop(super::pooled_scratch(&pool, 1 << 20, |n| Some(n)).unwrap());
        // The idle slots go, with their bytes; the one a recording holds stays.
        let (idle, bytes) = super::drain_idle_scratch(&pool);
        assert_eq!((idle.len(), bytes), (2, (256 << 10) + (1 << 20)));
        assert_eq!(pool.lock().unwrap().len(), 1);
        assert!(super::drain_idle_scratch(&pool).0.is_empty());
        // Released by its recording, the held slot drains on the next trim.
        drop(held);
        assert_eq!(super::drain_idle_scratch(&pool), (vec![64 << 10], 64 << 10));
        // An emptied pool makes and keeps scratch again.
        assert_eq!(*super::pooled_scratch(&pool, 1, |n| Some(n)).unwrap(), 64 << 10);
        assert_eq!(pool.lock().unwrap().len(), 1);
    }

    #[test]
    fn larger_spawn_can_replace_an_idle_small_slot() {
        let pool = super::ScratchPool::default();
        let busy: Vec<_> = (0..super::SCRATCH_SLOTS).map(|_| super::pooled_scratch(&pool, 1, Some).unwrap()).collect();
        drop(busy);
        drop(super::pooled_scratch(&pool, 131072, Some).unwrap());
        let large = super::pooled_scratch(&pool, 131072, |_| panic!("should now fit")).unwrap();
        assert_eq!(*large, 131072);
    }

    #[test]
    fn ordered_disjoint_scratch_skips_planning_and_unordered_ranges_need_no_buffer() {
        let mut builds = [build(256), build(256)];
        assert!(!ordered_disjoint(&builds));
        builds[1].scratch = TitleAddress(0x8100);
        assert!(ordered_disjoint(&builds));
        builds.reverse();
        assert!(!ordered_disjoint(&builds));
        let plan = builds.iter_mut().enumerate().map(|(i, m)| (false, 256 * i as u64, m));
        assert_eq!(parallel_scratch(plan, false, false, |_| panic!("unexpected allocation")), None::<u64>);
    }

    #[test]
    fn largest_shared_scratch_stays_on_title_without_a_segment_break() {
        let dests = [0x1000, 0x1100, 0x1200];
        let mut memory = [build(257), build(PARALLEL_SCRATCH_LIMIT), build(0)];
        let mut old = [build(257), build(PARALLEL_SCRATCH_LIMIT), build(0)];
        let old_plan = dests.into_iter().zip(&mut old).map(|(d, m)| (false, d, m));
        assert_eq!(parallel_scratch(old_plan, true, true, Some), Some(PARALLEL_SCRATCH_LIMIT));
        let barriers = |memory: &[BuildMemory]| {
            let mut batch = BuildBatch::default();
            dests.into_iter().zip(memory).filter(|(dest, m)| {
                batch.push(false, *dest, m.size, m.scratch.address(0x4000000), m.need)
            }).count()
        };
        assert_eq!(barriers(&old), 1);
        let plan = super::shared_title_plan(dests.into_iter(), &memory).unwrap();
        assert_eq!(plan.assign(&mut memory, Some), Some(768));
        assert_eq!(barriers(&memory), 0);
        assert_eq!(memory.map(|m| m.scratch), [LayerOffset(0), TitleAddress(0x8000), LayerOffset(512)]);
    }

    #[test]
    fn instance_row_hits_and_misses_are_scoped_to_one_table() {
        let high = 0x1_0000_1000;
        let mut row = super::instance_rows(&[0x1000, 8, 0x3000, 16, 0x1_0000_1000, 32]);
        for (name, expected) in [(0, None), (high, Some(2)), (0x2000, None), (0x1000, Some(0)), (0x3000, Some(1))] {
            assert_eq!(row(name), expected);
            assert_eq!(row(name), expected);
        }
        assert_eq!(super::instance_rows(&[0x2000, 8])(0x3000), None);
        assert_eq!(super::instance_rows(&[])(high), None);
    }

    #[test]
    fn interleaved_scratch_keeps_each_largest_user_without_a_wait() {
        let mut memory = [build(1), build(257), build(PARALLEL_SCRATCH_LIMIT), build(4096)];
        for i in [1, 3] {
            memory[i].scratch = TitleAddress(0x2000000);
        }
        let at = |i: usize| (false, [0x1300, 0x1000, 0x1200, 0x1100][i]);
        let plan = super::mixed_title_plan(&memory, at).unwrap();
        assert_eq!(plan.assign(&mut memory, |_| None::<u64>), None);
        assert_eq!(memory.each_ref().map(|m| m.scratch), [
            TitleAddress(0x8000), TitleAddress(0x2000000), TitleAddress(0x8000), TitleAddress(0x2000000),
        ]);
        let plan = super::mixed_title_plan(&memory, at).unwrap();
        assert_eq!(plan.assign(&mut memory, Some), Some(768));
        let mut batch = BuildBatch::default();
        for (i, m) in memory.iter().enumerate() {
            assert!(!batch.push(false, at(i).1, m.size, m.scratch.address(0x4000000), m.need));
        }
        assert_eq!(memory.map(|m| m.scratch), [
            LayerOffset(0), LayerOffset(256), TitleAddress(0x8000), TitleAddress(0x2000000),
        ]);
    }

    #[test]
    fn grouped_plan_falls_back_on_aliases_overflow_and_excess_budget() {
        let mut memory = [build(512), build(512), build(256)];
        let at = |i: usize| (true, 0x1000 + 256 * i as u64);
        for addr in [0x8100, 0x1100, u64::MAX - 128] {
            memory[2].scratch = TitleAddress(addr);
            assert!(super::mixed_title_plan(&memory, at).is_none());
        }
        memory[2].scratch = TitleAddress(0x9000);
        assert!(super::mixed_title_plan(&memory, |_| (true, 0x1000)).is_none());
        let large = [build(PARALLEL_SCRATCH_LIMIT), build(PARALLEL_SCRATCH_LIMIT), build(1)];
        assert!(super::mixed_title_plan(&large, at).is_none());
        let independent = [build(256), BuildMemory { scratch: TitleAddress(0x7000), ..build(256) }];
        let plan = super::mixed_title_plan(&independent, at).unwrap();
        assert_eq!(plan.peak, 0);
    }

    #[test]
    fn mixed_levels_keep_their_largest_scratch_and_share_one_peak_lease() {
        let mut memory = [build(256), build(PARALLEL_SCRATCH_LIMIT), build(1), build(512), build(4096)];
        let at = |i: usize| (i >= 3, 0x1000 + 256 * i as u64);
        let plan = super::mixed_title_plan(&memory, at).unwrap();
        assert_eq!(plan.assign(&mut memory, |_| None::<u64>), None);
        assert!(memory.iter().all(|m| m.scratch == TitleAddress(0x8000)));
        let plan = super::mixed_title_plan(&memory, at).unwrap();
        assert_eq!(plan.assign(&mut memory, Some), Some(512));
        let mut batch = BuildBatch::default();
        let waits: Vec<_> = memory.iter().enumerate().filter_map(|(i, m)| {
            let (top, dest) = at(i);
            batch.push(top, dest, m.size, m.scratch.address(0x4000000), m.need).then_some(i)
        }).collect();
        assert_eq!(waits, [3]);
        assert_eq!(memory.map(|m| m.scratch), [
            LayerOffset(0), TitleAddress(0x8000), LayerOffset(256), LayerOffset(0), TitleAddress(0x8000),
        ]);
    }

    #[test]
    fn shared_scratch_rejects_dependencies_and_preserves_addresses_on_failure() {
        let mut memory = [build(256), build(512)];
        let plan = |dests: [u64; 2], m: &[BuildMemory]| super::shared_title_plan(dests.into_iter(), m);
        for dests in [[1, 2], [511, 256], [256, 0x8100], [256, u64::MAX]] {
            assert!(plan(dests, &memory).is_none());
        }
        let descending = plan([512, 256], &memory).unwrap();
        assert_eq!((descending.keep, descending.bytes), (1, 256));
        let dests = [0x1000, 0x1100];
        assert_eq!(plan(dests, &memory).unwrap().assign(&mut memory, |_| None::<u64>), None);
        assert!(memory.iter().all(|m| m.scratch == TitleAddress(0x8000)));
        memory[1].scratch = TitleAddress(0x8100);
        assert!(plan(dests, &memory).is_none());
        memory[1].scratch = LayerOffset(0);
        assert!(plan(dests, &memory).is_none());
        for need in [PARALLEL_SCRATCH_LIMIT + 1, u64::MAX] {
            assert!(plan(dests, &[build(need), build(need)]).is_none());
        }
    }

    #[test]
    fn parallel_blas_redirects_only_scratch_conflicts_and_retains_result_dependencies() {
        let mut builds = [
            (false, 0x1000, build(256)),
            (false, 0x1100, build(257)),
            (false, 0x1200, build(1)),
            (false, 0x1100, build(256)),
            (true, 0x1300, build(256)),
            (true, 0x1400, build(256)),
        ];
        let plan = builds.iter_mut().map(|(top, dest, memory)| (*top, *dest, memory));
        assert_eq!(parallel_scratch(plan, false, false, Some), Some(768));
        let mut batch = BuildBatch::default();
        let barriers = builds.map(|(top, dest, memory)| {
            let scratch = memory.scratch.address(0x10000);
            batch.push(top, dest, memory.size, scratch, memory.need)
        });
        assert_eq!(barriers, [false, false, false, true, true, true]);
    }

    #[test]
    fn private_scratch_restarts_only_at_a_level_barrier() {
        let private = |need| BuildMemory { scratch: LayerOffset(999), ..build(need) };
        let mut builds = [
            (false, private(257)), (false, private(1)), (true, build(256)),
            (true, private(512)), (false, private(0)),
        ];
        let bytes = super::pack_level_scratch(builds.iter_mut().map(|(top, m)| (*top, m)));
        assert_eq!(bytes, 768);
        assert_eq!(builds.map(|(_, m)| m.scratch),
            [LayerOffset(0), LayerOffset(512), TitleAddress(0x8000), LayerOffset(0), LayerOffset(0)]);
    }

    #[test]
    fn inter_build_wait_covers_scratch_and_tlas_reads() {
        use windows::Win32::Graphics::Direct3D12::*;
        let wait = super::inter_build_wait();
        assert!(wait.SyncBefore.contains(D3D12_BARRIER_SYNC_BUILD_RAYTRACING_ACCELERATION_STRUCTURE));
        assert_eq!(wait.SyncAfter, wait.SyncBefore);
        assert!(wait.AccessBefore.contains(D3D12_BARRIER_ACCESS_UNORDERED_ACCESS));
        assert!(wait.AccessBefore.contains(D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_WRITE));
        assert!(wait.AccessAfter.contains(D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_READ));
        assert!(wait.AccessAfter.contains(wait.AccessBefore));
    }

    #[test]
    fn parallel_tlas_only_redirects_scratch_within_a_level() {
        let mut builds = [(true, 0x1000, build(256)), (true, 0x1100, build(256)), (false, 0x1200, build(256))];
        let plan = builds.iter_mut().map(|(top, dest, memory)| (*top, *dest, memory));
        assert_eq!(parallel_scratch(plan, true, true, Some), Some(256));
        assert_eq!(builds.map(|(_, _, m)| m.scratch), [TitleAddress(0x8000), LayerOffset(0), TitleAddress(0x8000)]);
    }

    #[test]
    fn parallel_scratch_preserves_title_addresses_on_failure_or_exhaustion() {
        let mut builds = [build(256), build(PARALLEL_SCRATCH_LIMIT), build(0), build(u64::MAX)];
        let plan = builds.iter_mut().enumerate().map(|(i, m)| (false, 256 * i as u64, m));
        assert_eq!(parallel_scratch(plan, false, false, |_| None::<u64>), None);
        assert!(builds.iter().all(|m| m.scratch == TitleAddress(0x8000)));
        let plan = builds.iter_mut().enumerate().map(|(i, m)| (false, 256 * i as u64, m));
        assert_eq!(parallel_scratch(plan, false, false, Some), Some(PARALLEL_SCRATCH_LIMIT));
        assert_eq!(builds.map(|m| m.scratch), [TitleAddress(0x8000), LayerOffset(0), TitleAddress(0x8000), TitleAddress(0x8000)]);
    }

    #[test]
    fn ordered_blas_require_separate_arenas_and_disjoint_actual_ranges() {
        let first = build(256);
        let second = BuildMemory { scratch: LayerOffset(0), ..build(256) };
        let ordered = |top, dest, base| {
            ordered_builds([(false, 0x1000, &first), (top, dest, &second)].into_iter(), base)
        };
        assert!(ordered(false, 0x1100, 0x8100));
        assert!(ordered_builds([(true, 0x1000, &first), (true, 0x1100, &second)].into_iter(), 0x8100));
        assert!(!ordered(true, 0x1100, 0x8100));
        assert!(!ordered(false, 0x10ff, 0x8100));
        assert!(!ordered(false, 0x1100, 0x80ff));
        assert!(!ordered(false, 0x8000, 0x8100));
        assert!(!ordered(false, 0x1100, u64::MAX));
    }

    #[test]
    fn independent_blas_share_one_barrier_before_tlas_even_after_scratch_reuse() {
        // Two full segments sharing title scratch. Only a repeated result
        // separates them. The second segment can reuse the entire redirect.
        for reuse in [false, true] {
            let mut builds = [
                (false, 0x1000, build(256)),
                (false, 0x1100, build(PARALLEL_SCRATCH_LIMIT)),
                (false, 0x1000, build(256)),
                (false, 0x1200, build(PARALLEL_SCRATCH_LIMIT)),
                (true, 0x1300, build(256)),
            ];
            let plan = builds.iter_mut().map(|(top, dest, memory)| (*top, *dest, memory));
            assert_eq!(parallel_scratch(plan, reuse, false, Some), Some(PARALLEL_SCRATCH_LIMIT));
            assert_eq!(builds[3].2.scratch, if reuse { LayerOffset(0) } else { TitleAddress(0x8000) });
            let mut batch = BuildBatch::default();
            let barriers = builds.map(|(top, dest, m)| {
                batch.push(top, dest, m.size, m.scratch.address(0x2000000), m.need)
            });
            assert_eq!(barriers, [false, false, true, !reuse, true]);
        }
    }

    #[test]
    fn decode_sharing_checks_the_full_view_and_every_shader_constant() {
        fn check<const N: usize>(params: [u32; N]) {
            let mut pass = DecodeCache::default();
            let mut calls = 0usize;
            assert_eq!(pass.output(0x1000, params, 0x8000, || calls += 1), 0x8000);
            assert_eq!(pass.output(0x1000, params, 0x8100, || panic!("duplicate")), 0x8000);
            // Identical low address bits and constants, different GPU mapping.
            assert_eq!(pass.output(0x1_0000_1000, params, 0x8200, || calls += 1), 0x8200);
            assert_eq!(calls, 2);
            for i in 0..N {
                let mut changed = params;
                changed[i] ^= 1;
                assert_eq!(pass.output(0x1_0000_1000, changed, 0x8300, || calls += 1), 0x8300);
                assert_eq!(pass.output(0x1_0000_1000, params, 0x8400, || calls += 1), 0x8400);
            }
            assert_eq!(calls, 2 + 2 * N);
        }
        check([77, 1, 4, 512, 4096]); // triangles, swap, bias, vertex bound, stream bound
        check([512, 12, 8, 0]); // vertices, stride, bias, reserved
    }

    #[test]
    fn interleaved_decodes_reuse_only_matching_views_within_the_pass() {
        let mut pass = DecodeCache::default();
        let params = [512, 12, 8, 0];
        for (source, target) in [(0x1000, 0x8000), (0x2000, 0x9000)] {
            assert_eq!(pass.output(source, params, target, || {}), target);
        }
        assert_eq!(pass.output(0x1000, params, 0xa000, || panic!("duplicate")), 0x8000);
        assert_eq!(pass.output(0x2000, params, 0xb000, || panic!("duplicate")), 0x9000);
    }

    #[test]
    fn refits_and_independent_recordings_never_inherit_decode_addresses() {
        let params = [512, 12, 8, 0];
        let mut first = DecodeCache::default();
        let mut concurrent = DecodeCache::default();
        let mut calls = 0;
        assert_eq!(first.output(0x1000, params, 0x8000, || calls += 1), 0x8000);
        assert_eq!(concurrent.output(0x1000, params, 0x9000, || calls += 1), 0x9000);
        assert_eq!(first.output(0x1000, params, 0x8100, || panic!("lost first result")), 0x8000);
        // A refit refreshes the same source address in a new recording call.
        let mut refit = DecodeCache::default();
        assert_eq!(refit.output(0x1000, params, 0xa000, || calls += 1), 0xa000);
        assert_eq!(calls, 3);
    }

    #[test]
    fn scratch_ranges_follow_address_order_and_ignore_duplicate_starts() {
        let inputs = [0x5000, 0x1000, 0, 0x1100, 0x1000];
        let sorted = ordered_scratch_addresses(&inputs);
        let mut after = 0;
        assert_eq!(inputs.map(|at| next_scratch(&sorted, at, &mut after)),
            [None, Some(0x1100), Some(0x1000), Some(0x5000), Some(0x1100)]);
        assert_eq!(inputs[0], 0x5000);
        assert!(matches!(ordered_scratch_addresses(&sorted), std::borrow::Cow::Borrowed(_)));
    }

    #[test]
    fn sorted_scratch_cursor_includes_refused_jobs_and_duplicate_starts() {
        let starts = [0, 256, 256, 512, 768, 1024, 1024, u64::MAX];
        let sorted = ordered_scratch_addresses(&starts);
        for keep in 0..256 {
            let mut after = 0;
            for (i, &at) in starts.iter().enumerate() {
                if keep & (1 << i) != 0 {
                    assert_eq!(next_scratch(&sorted, at, &mut after), starts.iter().copied().find(|&a| a > at));
                }
            }
        }
    }

    #[test]
    fn position_views_rebind_only_when_their_gpu_address_changes() {
        let mut previous = None;
        assert_eq!(changed_position_views(&mut previous, [0, 2, 3, 4]), [true; 4]);
        assert_eq!(changed_position_views(&mut previous, [0, 2, 3, 4]), [false; 4]);
        assert_eq!(changed_position_views(&mut previous, [0, 5, 3, 6]), [false, true, false, true]);
        assert_eq!(changed_position_views(&mut previous, [0, 5, 3, 6]), [false; 4]);
    }

    #[test]
    fn only_move_a_larger_independent_top_without_updates_or_queries() {
        let first = |flags, query| {
            super::largest_full_top([(4, 0, false), (500, 0, false), (500, flags, query)].into_iter())
        };
        assert_eq!(first(0, false), Some(1));
        assert_eq!(first(super::PERFORM_UPDATE, false), None);
        assert_eq!(first(super::ALLOW_COMPACTION, false), None);
        assert_eq!(first(0, true), None);
        assert_eq!(super::largest_full_top([(500, 0, false), (5, 0, false)].into_iter()), None);
    }

    #[test]
    fn instance_batch_uses_one_lease_or_falls_back_to_individual_allocations() {
        let counts = [530, 5, 1713, 600, 1];
        let total = counts.map(super::instance_bytes).iter().sum::<u64>();
        let first = super::instance_bytes(counts[0]);
        let mut calls = Vec::new();
        let bytes = super::instance_buffer(first, total, |n| { calls.push(n); Some(n) }).unwrap();
        assert_eq!(calls, [total]);
        let mut tail = super::InstanceTail { next: 0x10000, left: bytes };
        for count in counts {
            let (at, rest) = tail.take(count).unwrap();
            assert!(at.is_multiple_of(256));
            assert!(rest.next >= at + u64::from(count) * 64);
            tail = rest;
        }
        assert_eq!(tail.left, 0);
        calls.clear();
        assert_eq!(super::instance_buffer(first, total, |n| {
            calls.push(n);
            (n == first).then_some(n)
        }), Some(first));
        assert_eq!(calls, [total, first]);
        assert_eq!(super::instance_buffer(first, u64::MAX, Some), Some(first));
    }

    #[test]
    fn instance_slices_fit_the_actual_lease_and_never_reuse_rejected_rows() {
        let mut tail = super::InstanceTail { next: 0x10000, left: 64 << 10 };
        let mut addresses = Vec::new();
        for count in [1, 3, 4, 5, 1004] {
            let (gpu, rest) = tail.take(count).unwrap();
            addresses.push(gpu);
            tail = rest;
        }
        assert_eq!(addresses, [0x10000, 0x10100, 0x10200, 0x10300, 0x10500]);
        assert_eq!(tail.left, 0);
        assert!(tail.take(1).is_none());
        let exact = super::InstanceTail { next: 0x20000, left: 512 };
        assert!(exact.take(9).is_none());
        assert!(exact.take(u32::MAX).is_none());
        assert_eq!(exact.take(8).unwrap().1.left, 0);
        assert!((super::InstanceTail { next: u64::MAX - 255, left: 256 }).take(1).is_none());
    }

    #[test]
    fn instance_dispatches_bind_once_and_wait_for_prior_work_or_a_reused_array() {
        let mut instances = InstanceBatch::default();
        assert_eq!(instances.push(0x1000, false), (true, InstanceWait::PriorWork));
        assert_eq!(instances.push(0x2000, true), (false, InstanceWait::None));
        assert_eq!(instances.push(0x1000, true), (false, InstanceWait::SameArray));
        assert_eq!(instances.push(0x2000, true), (false, InstanceWait::None));
        assert_eq!(instances.push(0x2000, true), (false, InstanceWait::SameArray));

        let mut with_decodes = InstanceBatch::default();
        assert_eq!(with_decodes.push(0x1000, true), (true, InstanceWait::None));
    }

    #[test]
    fn instance_upload_reuses_only_the_same_snapshot_and_retries_failure() {
        let first = Arc::new(1);
        let second = Arc::new(1);
        let mut cached = None;
        assert_eq!(instance_table(&mut cached, &first, |_| Some([16, 32])), Some([16, 32]));
        assert_eq!(instance_table(&mut cached, &first, |_| panic!("already uploaded")), Some([16, 32]));
        assert_eq!(instance_table(&mut cached, &second, |_| None), None);
        assert_eq!(instance_table(&mut cached, &first, |_| panic!("failed upload did not replace it")), Some([16, 32]));
        assert_eq!(instance_table(&mut cached, &second, |_| Some([48, 64])), Some([48, 64]));
    }

    #[test]
    fn interleaved_scratch_and_results_end_the_batch() {
        let mut batch = BuildBatch::default();
        assert!(!batch.push(false, 0x1000, 0x200, 0x8000, 0x200));
        assert!(batch.push(false, 0x8100, 0x200, 0x9000, 0x200));
        assert!(batch.push(false, 0x6000, 0x200, 0x8000, 0x200));
    }

    #[test]
    fn builds_share_an_end_barrier_until_result_scratch_or_level_changes() {
        let mut batch = BuildBatch::default();
        assert!(!batch.push(false, 0x1000, 0x100, 0x8000, 0x100));
        assert!(!batch.push(false, 0x1100, 0x100, 0x8100, 0x100));
        assert!(batch.push(false, 0x1200, 0x100, 0x8180, 0x100));
        assert!(!batch.push(false, 0x1000, 0x100, 0x8000, 0x100));
        assert!(batch.push(false, 0x1000, 0x100, 0x9000, 0x100));
        assert!(batch.push(true, 0x2000, 0x100, 0xA000, 0x100));
        assert!(!batch.push(true, 0x2100, 0x100, 0xA100, 0x100));
        assert!(batch.push(false, 0x3000, 0x100, 0xB000, 0x100));
    }

    /// A busy route's 25 top levels a frame on one shared title scratch: the
    /// plan moves all but the first to the layer's ring, and recording the
    /// final addresses then orders none of them against another.
    #[test]
    fn top_levels_on_one_title_scratch_record_without_ordering_barriers() {
        const BASE: u64 = 0x10_0000;
        let mut builds: Vec<(bool, u64, BuildMemory)> = (0..25).map(|i| (true, 0x1000 + 0x400 * i, build(0x300))).collect();
        let plan = builds.iter_mut().map(|(top, dest, memory)| (*top, *dest, memory));
        assert_eq!(parallel_scratch(plan, true, true, Some), Some(24 * 0x300));
        let mut batch = BuildBatch::default();
        let barriers = builds
            .iter()
            .filter(|(top, dest, m)| batch.push(*top, *dest, m.size, m.scratch.address(BASE), m.need))
            .count();
        assert_eq!(barriers, 0);
        // Without parallel top levels every one after the first waits.
        let mut builds: Vec<(bool, u64, BuildMemory)> = (0..25).map(|i| (true, 0x1000 + 0x400 * i, build(0x300))).collect();
        let plan = builds.iter_mut().map(|(top, dest, memory)| (*top, *dest, memory));
        assert_eq!(parallel_scratch(plan, true, false, Some), None);
        let mut batch = BuildBatch::default();
        let barriers = builds
            .iter()
            .filter(|(top, dest, m)| batch.push(*top, *dest, m.size, m.scratch.address(BASE), m.need))
            .count();
        assert_eq!(barriers, 24);
    }

    /// A mixed recording orders its top levels once behind its bottom levels,
    /// however many top levels follow.
    #[test]
    fn a_mixed_recording_orders_its_top_levels_once() {
        let mut batch = BuildBatch::default();
        let blas = (0..3u64).filter(|i| batch.push(false, 0x1000 + 0x100 * i, 0x100, 0x8000 + 0x100 * i, 0x100)).count();
        let tlas = (0..6u64).filter(|i| batch.push(true, 0x2000 + 0x100 * i, 0x100, 0x9000 + 0x100 * i, 0x100)).count();
        assert_eq!((blas, tlas), (0, 1));
    }
}

#[cfg(test)]
mod compact_budget_tests {
    use super::{
        COMPACT_BYTES, COMPACT_BYTES_OVER_TARGET, CompactBytes, CompactFrame, compact_budget, compact_bytes_most,
        compact_refund,
    };

    const MB: u64 = 1 << 20;

    fn start() -> CompactFrame {
        CompactFrame { frame: u64::MAX, copies: 0, bytes: 0 }
    }

    #[test]
    fn prebuilt_compaction_is_bounded_per_frame_not_per_recording() {
        let mut state = start();
        let copies = |state: &mut CompactFrame, frame, most| compact_budget(state, frame, most, u64::MAX).0;
        // The first top-level recording of frame 7 reserves the whole budget
        // and gives back what its walk did not find.
        assert_eq!(copies(&mut state, 7, 64), 64);
        compact_refund(&mut state, 7, 64 - 40, 0);
        // Later recordings of the frame share the rest, then walk nothing.
        assert_eq!(copies(&mut state, 7, 64), 24);
        compact_refund(&mut state, 7, 0, 0);
        assert_eq!(copies(&mut state, 7, 64), 0);
        compact_refund(&mut state, 7, 0, 0);
        // A refund for a frame gone by never feeds the next one.
        assert_eq!(copies(&mut state, 8, 64), 64);
        compact_refund(&mut state, 7, 64, 0);
        assert_eq!(copies(&mut state, 8, 64), 0);
        // A larger budget under memory pressure applies at once.
        assert_eq!(copies(&mut state, 8, 256), 192);
        assert_eq!(copies(&mut state, 9, 0), 0);
    }

    #[test]
    fn compaction_bytes_are_paced_per_frame_and_refunded() {
        let mut state = start();
        // Frame 3's first walk reserves all 16 MiB and copies 10 of them.
        let (_, bytes) = compact_budget(&mut state, 3, 64, 16 * MB);
        assert_eq!(bytes, CompactBytes { left: 16 * MB, fresh: true });
        compact_refund(&mut state, 3, 63, 6 * MB);
        // The next recording of the frame shares the 6 left and is not fresh.
        let (_, bytes) = compact_budget(&mut state, 3, 64, 16 * MB);
        assert_eq!(bytes, CompactBytes { left: 6 * MB, fresh: false });
        assert!(bytes.admits(0, 6 * MB));
        assert!(!bytes.admits(0, 6 * MB + 1));
        assert!(!bytes.admits(4 * MB, 3 * MB));
        compact_refund(&mut state, 3, 64, 6 * MB);
        // A walk that found nothing gives all back: the frame is fresh again.
        let mut idle = start();
        let (n, b) = compact_budget(&mut idle, 4, 64, 16 * MB);
        compact_refund(&mut idle, 4, n, b.left);
        assert!(compact_budget(&mut idle, 4, 64, 16 * MB).1.fresh);
        // A new frame starts over.
        let (_, bytes) = compact_budget(&mut state, 4, 64, 16 * MB);
        assert_eq!(bytes, CompactBytes { left: 16 * MB, fresh: true });
    }

    #[test]
    fn a_frames_first_copy_goes_over_the_whole_allowance_only_once() {
        let mut state = start();
        let (_, bytes) = compact_budget(&mut state, 5, 64, 16 * MB);
        // One 40 MiB structure is never starved: it is the frame's first copy.
        assert!(bytes.admits(0, 40 * MB));
        // Nothing joins it once it went over.
        assert!(!bytes.admits(40 * MB, 256));
        compact_refund(&mut state, 5, 63, bytes.left.saturating_sub(40 * MB));
        // The frame is spent for every later recording.
        let (_, later) = compact_budget(&mut state, 5, 64, 16 * MB);
        assert_eq!(later, CompactBytes { left: 0, fresh: false });
        assert!(!later.admits(0, 256));
    }

    #[test]
    fn over_target_cards_compact_faster() {
        let mut f = crate::cardmem::Figures { budget: 0, system: 0, used: 1 };
        assert_eq!(compact_bytes_most(None), COMPACT_BYTES);
        assert_eq!(compact_bytes_most(Some(f)), COMPACT_BYTES);
        f.budget = 8 << 30;
        f.used = f.target();
        assert_eq!(compact_bytes_most(Some(f)), COMPACT_BYTES);
        f.used += 1;
        assert_eq!(compact_bytes_most(Some(f)), COMPACT_BYTES_OVER_TARGET);
    }
}

/// D3D12's (and the title's build descriptions') `ALLOW_COMPACTION` build flag.
const ALLOW_COMPACTION: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_ALLOW_COMPACTION.0 as u32;
const ALLOW_UPDATE: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_ALLOW_UPDATE.0 as u32;
const PERFORM_UPDATE: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PERFORM_UPDATE.0 as u32;

/// A [`PostBuild`] of `qwords` qwords, zeroed; `None` (counted: no buffer) when it cannot be
/// made, and then the call's structures have no compacted size.
fn post_build(qwords: u64) -> Option<Arc<PostBuild>> {
    let (resource, data) = host()?.shared_scratch(crate::hostmem::Pool::RayTracing, qwords * 8).or_else(|| {
        C[C_NO_MEMORY].fetch_add(1, Ordering::Relaxed);
        None
    })?;
    crate::host::name(&resource, || "host ray tracing: compacted sizes".into());
    // SAFETY: the mapping of a buffer of that many bytes.
    unsafe { std::ptr::write_bytes(data, 0, qwords as usize * 8) };
    Some(Arc::new(PostBuild { resource, data }))
}

/// `LARP_RT_LEAN_BARRIERS` (on by default): see [`post_transition_skippable`].
#[inline]
fn rt_lean_barriers() -> bool {
    crate::perf_flags::rt_lean_barriers()
}

/// Whether [`give_sizes`] copies a compacted size for `dest` out of the
/// post-build buffer on the card: not at a piece's address (refused), and not
/// into the GPU's own staging memory (the CPU writes those after the run).
fn post_copied_on_card(dest: u64) -> bool {
    !crate::pieces::holds(dest, 8) && !crate::regions::owned(dest as usize, 8)
}

/// Adapted from larp-more-better v0.6.3 (GPL-3.0-or-later): with lean
/// barriers, a post-build buffer no card copy reads skips its move to copy
/// source in the builds' closing barrier. Its sizes are read by the CPU after
/// the list ran (buffers decay to common then); a copy not foreseen moves it
/// in [`give_sizes`] first.
fn post_transition_skippable(lean: bool, copies_post: bool) -> bool {
    lean && !copies_post
}

/// After the builds of [`record_jobs`] on `l` (their post-build information
/// written into `post`, in unordered access), each title ask for a compacted size of a
/// structure built here is answered: the qword copied from `post` into the host copy of the
/// title's destination, declared written, so that the layer puts it back into title memory
/// after the submission, where the title reads it (`gbuf_readback_size_qword_then_alloc_q`,
/// two BVH frames later). As a title copy into that memory is (`list.rs` `copy_owned`): a
/// buffer object there leaves its class first; a destination whose copy is the GPU's own
/// memory, or that has no copy, is not answered (counted).
///
/// `ready`: the builds' barrier already moved `post` to copy source. Else
/// (`LARP_RT_LEAN_BARRIERS`, when no card copy was foreseen) the first card
/// copy out of it, if any, moves it first.
fn give_sizes(
    l: &HostList,
    post: Option<&Arc<PostBuild>>,
    mut ready: bool,
    jobs: &[Job],
    descs: &[(D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC, usize, Option<SizeSlot>)],
) {
    if let Some(post) = post {
        l.keep(&post.resource);
    }
    let mut copied = PostCopyBarriers::default();
    for (_, k, slot) in descs {
        let job = &jobs[*k];
        if job.posts.is_empty() {
            continue;
        }
        let (Some(post), Some(slot)) = (post, slot) else {
            // Built without ALLOW_COMPACTION, or the call's post-build buffer could not be
            // made.
            let why = if job.flags & ALLOW_COMPACTION == 0 { C_POST_UNFLAGGED } else { C_POST_NO_BUFFER };
            C[why].fetch_add(job.posts.len() as u64, Ordering::Relaxed);
            continue;
        };
        for &dest in &job.posts {
            // At a piece's address (`crate::pieces`): not memory; refused.
            if crate::pieces::holds(dest, 8) {
                crate::pieces::refused(crate::pieces::Refused::PostBuild, dest, 8);
                continue;
            }
            crate::bufobj::destination(dest as usize, 8);
            // The destination is a slot of the title's staging buffer, memory the GPU owns
            // (the write-combined heap): the size is stored there when the list has run, and
            // the slot remembers its answer for the title's own copy of it into the entry's
            // readback buffer ([`size_copied`]), which is what its CPU reads.
            if crate::regions::owned(dest as usize, 8) {
                let from = post.data as usize + 8 * slot.index as usize;
                l.defer_write(dest as *mut u8, crate::queue::Written::Mapped(from), 8);
                SLOTS.insert(dest, PostAnswer::Mapped(post.clone(), from));
                continue;
            }
            let Some(copy) = crate::shadow::find(dest, 8).filter(|c| c.left(dest) >= 8 && !c.owned() && !c.uploaded())
            else {
                C[C_POST_NO_COPY].fetch_add(1, Ordering::Relaxed);
                continue;
            };
            copy.refresh(l, dest, 8, Ask::sized(Who::RtRange, 8));
            copy.gpu_writes(l, dest, 8);
            if !std::mem::replace(&mut ready, true) {
                // Not foreseen (a destination changed class since): order
                // the builds' size writes before the copy reads them, and
                // any wait the builds left queued before the copy.
                l.flush_pending_barriers();
                // SAFETY: an open list; the buffer is in unordered access.
                unsafe {
                    l.list.ResourceBarrier(&[transition(
                        &post.resource,
                        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                        D3D12_RESOURCE_STATE_COPY_SOURCE,
                    )]);
                }
            }
            // SAFETY: an open list; both buffers live while the list holds them (the copy is
            // kept by its refresh).
            let offset = 8 * u64::from(slot.index);
            unsafe { l.list.CopyBufferRegion(&copy.buffer, copy.offset(dest), &post.resource, offset, 8) };
            C[C_POST_GIVEN].fetch_add(1, Ordering::Relaxed);
            copied.push(&copy.buffer);
        }
    }
    // Order the copies into title memory before later work on those
    // buffers: one barrier per destination buffer, none without a copy. The
    // builds before were ordered by record_jobs' own global barrier
    // (larpcity/larp#6757).
    let barriers = copied.barriers();
    if !barriers.is_empty() {
        // SAFETY: an open list; the buffers live while the list holds them
        // (each copy is kept by its refresh) and `copied` holds a reference.
        unsafe { l.list.ResourceBarrier(&barriers) };
    }
}

/// The distinct destination buffers of [`give_sizes`]' copies, each held,
/// in first-copied order (a few: the inline eight cover a batch).
#[derive(Default)]
struct PostCopyBarriers {
    buffers: smallvec::SmallVec<[ID3D12Resource; 8]>,
}

impl PostCopyBarriers {
    fn push(&mut self, buffer: &ID3D12Resource) {
        if self.buffers.iter().all(|b| b.as_raw() != buffer.as_raw()) {
            self.buffers.push(buffer.clone());
        }
    }

    /// A scoped UAV barrier per buffer copied into; none if none was.
    fn barriers(&self) -> Vec<D3D12_RESOURCE_BARRIER> {
        scoped_uav_barriers(self.buffers.iter())
    }
}

/// Thread groups a pass of ours dispatches at most in x; its threads step by the threads
/// dispatched (D3D12's limit is 65535).
const MOST_GROUPS: u32 = 65535;

/// The instance counts the title asked top-level sizes for ([`prebuild`]): the host's size to
/// the largest count answered with it. The title sizes a top level's memory once, by a
/// prebuild of its capacity (`xmem_bvh_tlas_prebuild`), and builds any count up to that there.
static TOP_ASKS: Mutex<BTreeMap<u64, u32>> = Mutex::new(BTreeMap::new());

fn top_asks() -> std::sync::MutexGuard<'static, BTreeMap<u64, u32>> {
    TOP_ASKS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The top levels' instance arrays by the structure's name, from its first build until the
/// title gives the memory at that name back ([`arrays_end`]). Taken with no other lock of this
/// module held but the pool's inside it.
static ARRAYS: Mutex<BTreeMap<u64, Arc<Range>>> = Mutex::new(BTreeMap::new());

fn arrays() -> std::sync::MutexGuard<'static, BTreeMap<u64, Arc<Range>>> {
    ARRAYS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The title gives `len` bytes of structure memory at `at` back: the instance arrays of the
/// top levels named there go (a list or record that holds one keeps it until it is reset or
/// replaced).
fn arrays_end(at: u64, len: u64) {
    let ended: Vec<Arc<Range>> = {
        let mut a = arrays();
        a.extract_if(at..=at.saturating_add(len.saturating_sub(1)), |_, _| true).map(|(_, r)| r).collect()
    };
    drop(ended);
}

/// The range of top-level `dest`'s instance array: one for the structure's name, at one place
/// from its first build on. The structure is built in place at its name, so a list recorded
/// before a build and run after it traces the new structure: the array it bound when it was
/// recorded ([`structure`]) must be the one that build writes, in the same list order. So the
/// array is made for every count the title can build there: the largest count it asked a
/// top-level size for that fits the range it gave the structure ([`TOP_ASKS`]: its capacity),
/// and no less than this build's. A build of more instances than the array holds gets a new
/// one at another place (counted: must be 0; a list recorded before then reads the old one,
/// which is short of the new structure's instances). `None` when the pool has no room
/// (counted): the top level gets no host structure.
fn instance_array(dest: u64, len: u64) -> Option<Arc<Range>> {
    if let Some(r) = arrays().get(&dest).filter(|r| r.len >= len) {
        return Some(r.clone());
    }
    // The title's arena entries take a lock of its own: with none of ours held.
    let given = range_at(dest).map_or(0, |r| r.1);
    let most = top_asks().range(..=given).map(|(_, &count)| count).max().unwrap_or(0);
    let mut a = arrays();
    if let Some(r) = a.get(&dest).filter(|r| r.len >= len) {
        return Some(r.clone());
    }
    let made = allocate((u64::from(most) * 4).max(len), 0, true)?;
    let old = a.insert(dest, made.clone());
    drop(a);
    if old.is_some() {
        POS[X_ARRAYS_MOVED].fetch_add(1, Ordering::Relaxed);
    }
    Some(made)
}

/// The shader bounds each row by its own triangle count. Round up to
/// the larger row, allowing at most one idle group to save a dispatch.
/// The second index view uses the otherwise idle transform SRV.
fn paired_indices(
    t: &D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC,
    triangles: u32,
    next: Option<&D3D12_RAYTRACING_GEOMETRY_DESC>,
) -> Option<(u32, u64)> {
    let next = next?;
    let count = triangles_of(next);
    // SAFETY: `geometry` only produces triangle descriptions.
    let other = unsafe { next.Anonymous.Triangles };
    (triangles != 0
        && count != 0
        && triangles.div_ceil(64).abs_diff(count.div_ceil(64)) <= 1
        && t.Transform3x4 == 0
        && other.Transform3x4 == 0
        && t.IndexBuffer != 0
        && other.IndexBuffer != 0
        && t.IndexFormat == other.IndexFormat
        && t.VertexFormat == other.VertexFormat
        && t.VertexBuffer == other.VertexBuffer
        && t.VertexCount == other.VertexCount)
        .then_some((count, other.IndexBuffer))
}

struct TriangleDispatch {
    constants: [u32; 16],
    views: [u64; 3],
    groups: u32,
    rows: u32,
    written: u32,
}

fn triangle_dispatch(
    t: &D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC,
    pool: u64,
    geometry: u32,
    geometries: u32,
    first: u32,
    triangles: u32,
    pair: Option<(u32, u64)>,
) -> TriangleDispatch {
    let align = |a: u64| (a & !15, (a & 15) as u32);
    let index_size = match t.IndexFormat {
        DXGI_FORMAT_R16_UINT => 2,
        DXGI_FORMAT_R32_UINT => 4,
        _ => 0,
    };
    // (a view nothing reads, where a geometry has no such buffer: the vertices', or the
    // pool's)
    let any = if t.VertexBuffer.StartAddress != 0 { t.VertexBuffer.StartAddress } else { pool };
    let (vb, vbias) = align(any);
    let (ib, ibias) = align(if index_size != 0 && t.IndexBuffer != 0 { t.IndexBuffer } else { any });
    let rows = 1 + u32::from(pair.is_some());
    let (second, auxiliary) = pair.unwrap_or((0, t.Transform3x4));
    let (tf, tbias) = align(if auxiliary != 0 { auxiliary } else { any });
    let groups = triangles.max(second).div_ceil(64).clamp(1, MOST_GROUPS);
    let constants = [
        triangles,
        first,
        geometry,
        geometries,
        t.VertexFormat.0 as u32,
        t.VertexBuffer.StrideInBytes as u32,
        t.VertexCount,
        vbias,
        index_size,
        ibias,
        u32::from(t.Transform3x4 != 0),
        tbias,
        groups * 64,
        second,
        0,
        0,
    ];
    TriangleDispatch { constants, views: [vb, ib, tf], groups, rows, written: triangles + second }
}

/// Records [`TRIANGLES`] from the geometry descriptions as the build takes them, one
/// geometry per dispatch or a compatible pair within the same bottom level.
fn write_copies(copies: &Copies, l: &HostList, jobs: &[Job], writes: &[(usize, Arc<Range>)]) {
    l.used_pipeline_static("[layer: position copies]");
    crate::cardzones::own(l, "layer: position copies for the builds");
    copies.triangles.bind(l);
    let mut previous_views = None;
    let mut written = Titles::default();
    let mut pairs = 0u64;
    let mut total_triangles = 0;
    for (k, range) in writes {
        if !written.insert(range.at) {
            // Multiple builds can reuse a BLAS copy in one rehydrate batch.
            // BuildBatch orders AS writes, not these earlier pool dispatches.
            // SAFETY: an open list and the process-lifetime positions pool.
            unsafe { l.list.ResourceBarrier(&[pool_uav_barrier(&copies._pool)]) };
            written.clear();
            written.insert(range.at);
        }
        let job = &jobs[*k];
        let geometries = job.geometries.len() as u32;
        let mut first = 0u32;
        let mut g = 0;
        while let Some(d) = job.geometries.get(g) {
            let triangles = triangles_of(d);
            // SAFETY: triangle descriptions (`geometry` makes only those).
            let t = unsafe { d.Anonymous.Triangles };
            let pair = if copies.batch_copies {
                paired_indices(&t, triangles, job.geometries.get(g + 1))
            } else {
                None
            };
            let TriangleDispatch { constants, views: [vb, ib, tf], groups, rows, written } =
                triangle_dispatch(&t, copies.gpu, g as u32, geometries, first, triangles, pair);
            let output = copies.gpu + range.at;
            let [bind_vb, bind_ib, bind_tf, bind_out] = changed_position_views(&mut previous_views, [vb, ib, tf, output]);
            // SAFETY: an open list; the inputs live while the list holds them (their copies, the
            // call's decode buffer), the pool as long as the process.
            unsafe {
                l.list.SetComputeRoot32BitConstants(0, constants.len() as u32, constants.as_ptr().cast(), 0);
                if bind_vb {
                    l.list.SetComputeRootShaderResourceView(1, vb);
                }
                if bind_ib {
                    l.list.SetComputeRootShaderResourceView(2, ib);
                }
                if bind_tf {
                    l.list.SetComputeRootShaderResourceView(3, tf);
                }
                if bind_out {
                    l.list.SetComputeRootUnorderedAccessView(4, output);
                }
                l.list.Dispatch(groups, rows, 1);
            }
            first += written;
            pairs += u64::from(rows - 1);
            g += rows as usize;
        }
        total_triangles += u64::from(first);
    }
    // Keep every allocation through replay, with one deferred-list lock
    // per batch. Singletons retain the original single allocation.
    if let [(_, range)] = writes {
        l.hold(Box::new(range.clone()));
    } else {
        l.hold(Box::new(writes.iter().map(|(_, range)| range.clone()).collect::<Vec<_>>()));
    }
    POS[X_WRITTEN].fetch_add(writes.len() as u64, Ordering::Relaxed);
    POS[X_TRIANGLES].fetch_add(total_triangles, Ordering::Relaxed);
    if pairs > 0 {
        PAIRED_COPIES.fetch_add(pairs, Ordering::Relaxed);
    }
}

fn changed_position_views(previous: &mut Option<[u64; 4]>, current: [u64; 4]) -> [bool; 4] {
    previous.replace(current).map_or([true; 4], |old| std::array::from_fn(|i| old[i] != current[i]))
}

/// Counts (diagnostics) the instances of a top-level build (`described`, as the call read them)
/// whose bottom level has a copy, and those whose bottom level has a host structure without
/// one, by the instance pass's table of (title, host) pairs and the copies' offsets beside it;
/// and those that name no host structure at an address whose structure ended with its memory
/// ([`ENDED`]).
#[cfg(feature = "diagnostics")]
fn count_instances(described: &[[u32; 16]], live: &Live) {
    let mut row = instance_rows(&live.table);
    let (mut with, mut without) = (0u64, 0u64);
    let mut unnamed: Vec<u64> = Vec::new();
    for d in described {
        let bottom = u64::from(d[14]) | u64::from(d[15]) << 32;
        if bottom == 0 {
            continue;
        }
        if let Some(i) = row(bottom) && live.foreign_pending.binary_search(&bottom).is_err() {
            if live.offsets[i] != NONE {
                with += 1;
            } else {
                without += 1;
            }
        } else {
            unnamed.push(bottom);
        }
    }
    POS[X_WITH].fetch_add(with, Ordering::Relaxed);
    POS[X_WITHOUT].fetch_add(without, Ordering::Relaxed);
    if !unnamed.is_empty() {
        let pending = unnamed.iter().filter(|a| live.foreign_pending.binary_search(a).is_ok()).count();
        FOREIGN_MISSES.fetch_add(pending as u64, Ordering::Relaxed);
        let n = self::with(&ENDED, |e| unnamed.iter().filter(|a| e.contains_key(a)).count());
        C[C_NAMED_ENDED].fetch_add(n as u64, Ordering::Relaxed);
    }
}

fn uav_barrier() -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER { pResource: std::mem::ManuallyDrop::new(None) }),
        },
    }
}

const NARROW_RT_CAP: usize = 64;

fn narrow_rt_barriers_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    crate::perf_flags::env_bool_default_on(
        &ON,
        "LARP_V2_NARROW_RT_BARRIERS",
        "per-resource UAV barriers between and after ray-tracing builds",
    )
}

/// Borrow each distinct resource in first-use order. A missing resource,
/// an empty segment or more than 64 distinct writes requires a full wait.
/// Most segments share a scratch buffer and a single result allocation.
fn narrow_rt_resources<T: Copy>(
    resources: impl IntoIterator<Item = Option<T>>,
    key: impl Fn(T) -> usize,
) -> Option<smallvec::SmallVec<[T; 8]>> {
    let mut picked = smallvec::SmallVec::<[T; 8]>::new();
    for resource in resources {
        let resource = resource?;
        let id = key(resource);
        if !picked.iter().any(|&r| key(r) == id) {
            if picked.len() == NARROW_RT_CAP {
                return None;
            }
            picked.push(resource);
        }
    }
    (!picked.is_empty()).then_some(picked)
}

#[cfg(test)]
#[test]
fn narrow_rt_barriers_require_a_complete_bounded_set_of_writes() {
    let pick = |items: Vec<Option<usize>>| narrow_rt_resources(items, |k| k);
    assert!(pick(vec![]).is_none());
    assert!(pick(vec![Some(1), None, Some(2)]).is_none());
    assert_eq!(&pick(vec![Some(7), Some(3), Some(7)]).unwrap()[..], &[7, 3]);
    let twice = (0..NARROW_RT_CAP).flat_map(|i| [Some(i), Some(i)]);
    assert_eq!(pick(twice.collect()).unwrap().len(), NARROW_RT_CAP);
    assert!(pick((0..=NARROW_RT_CAP).map(Some).collect()).is_none());
}

/// A UAV barrier scoped to one resource (`pResource` set), so only that
/// resource's UAV accesses are ordered, unlike [`uav_barrier`]'s global one.
fn resource_uav_barrier(resource: &ID3D12Resource) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                // SAFETY: the barrier borrows the live resource for its call.
                pResource: std::mem::ManuallyDrop::new(unsafe { std::mem::transmute_copy(resource) }),
            }),
        },
        ..uav_barrier()
    }
}

/// One scoped UAV barrier per distinct resource in `resources` (several
/// builds may write ranges of one block resource), in first-seen order.
fn scoped_uav_barriers<'a>(resources: impl IntoIterator<Item = &'a ID3D12Resource>) -> Vec<D3D12_RESOURCE_BARRIER> {
    let mut seen: Vec<*mut core::ffi::c_void> = Vec::new();
    let mut barriers = Vec::new();
    for resource in resources {
        let ptr = resource.as_raw();
        if !seen.contains(&ptr) {
            seen.push(ptr);
            barriers.push(resource_uav_barrier(resource));
        }
    }
    barriers
}

/// [`scoped_uav_barriers`], or the single global UAV barrier when no
/// specific resource is known.
fn uav_barriers_or_global<'a>(resources: impl IntoIterator<Item = &'a ID3D12Resource>) -> Vec<D3D12_RESOURCE_BARRIER> {
    let barriers = scoped_uav_barriers(resources);
    if barriers.is_empty() { vec![uav_barrier()] } else { barriers }
}

/// The UAV barriers that must precede a build whose batch cannot overlap
/// the builds before it: scoped to every build destination (and the
/// layer's scratch) when those resources are all known; global when a
/// build uses the title's scratch, whose resource is not known here.
fn build_barriers(
    resources: &[ID3D12Resource],
    scratch: Option<&ID3D12Resource>,
    title_scratch: bool,
) -> Vec<D3D12_RESOURCE_BARRIER> {
    if title_scratch {
        return vec![uav_barrier()];
    }
    uav_barriers_or_global(resources.iter().chain(scratch))
}

/// Adds `resource` to the distinct build destinations `resources`.
fn collect_build_resource(resources: &mut Vec<ID3D12Resource>, resource: &ID3D12Resource) {
    if resources.iter().all(|r| r.as_raw() != resource.as_raw()) {
        resources.push(resource.clone());
    }
}

fn pool_uav_barrier(pool: &ID3D12Resource) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                // SAFETY: the barrier borrows the live pool for its call.
                pResource: std::mem::ManuallyDrop::new(unsafe { std::mem::transmute_copy(pool) }),
            }),
        },
        ..uav_barrier()
    }
}

/// Deduplicated resources that need a UAV barrier ahead of
/// `CopyRaytracingAccelerationStructure` and its accompanying positions-pool
/// copy dispatch in [`copied`]: always `from`, `dest` when distinct from `from`
/// (ordering against prior reads/writes to a reused destination buffer on the
/// same list), and `pool` when the positions copy dispatch runs (RAW/WAR on
/// `ready.copies._pool`).
fn pre_copy_uav_targets<T: Copy + Eq>(from: T, dest: T, pool: Option<T>) -> ([T; 3], usize) {
    let mut out = [from; 3];
    let mut len = 1;
    if dest != from {
        out[len] = dest;
        len += 1;
    }
    if let Some(p) = pool
        && !out[..len].contains(&p)
    {
        out[len] = p;
        len += 1;
    }
    (out, len)
}

#[cfg(test)]
mod pre_copy_uav_targets_tests {
    #[test]
    fn pre_copy_uav_targets_includes_dest_and_positions_pool_without_duplicates() {
        use super::pre_copy_uav_targets;

        // Distinct AS buffers + positions copy: barriers all three in one batch.
        let (targets, len) = pre_copy_uav_targets(1u32, 2, Some(3));
        assert_eq!(&targets[..len], &[1, 2, 3]);

        // Distinct AS buffers without positions copy: barriers source and destination.
        let (targets, len) = pre_copy_uav_targets(1u32, 2, None);
        assert_eq!(&targets[..len], &[1, 2]);

        // Suballocated source and destination in the same buffer + positions copy: deduplicates AS buffer.
        let (targets, len) = pre_copy_uav_targets(1u32, 1, Some(3));
        assert_eq!(&targets[..len], &[1, 3]);

        // Same AS buffer and no positions copy: single barrier.
        let (targets, len) = pre_copy_uav_targets(1u32, 1, None);
        assert_eq!(&targets[..len], &[1]);
    }
}

// ---- our passes ----

/// A compute pass of ours.
struct Pass {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

impl Pass {
    fn bind(&self, l: &HostList) {
        // SAFETY: an open list; the objects live as long as the process.
        unsafe {
            l.list.SetComputeRootSignature(&self.root);
            l.list.SetPipelineState(&self.pso);
        }
    }
}

/// Root parameters: `constants` constants at b0, then root SRVs and UAVs from register 0 each.
struct RootShape {
    constants: u32,
    srvs: u32,
    uavs: u32,
}

const DECODE_ROOT: RootShape = RootShape { constants: 5, srvs: 1, uavs: 1 };
const POSITIONS_ROOT: RootShape = RootShape { constants: 4, srvs: 1, uavs: 1 };
/// [`INSTANCES`]: the copies' offsets beside the table (t2), the instance array (u2).
const INSTANCES_ROOT: RootShape = RootShape { constants: 4, srvs: 4, uavs: 3 };
const TRIANGLES_ROOT: RootShape = RootShape { constants: 16, srvs: 3, uavs: 1 };
const COPY_ROOT: RootShape = RootShape { constants: 4, srvs: 0, uavs: 1 };

/// The sources of the passes [`make_ready`] makes, and what each is for.
fn sources() -> [(&'static str, Cow<'static, str>); 5] {
    let triangles = if crate::renderopt::enabled_by_default("LARP_RT_BATCH_COPIES") {
        ("paired triangle positions", paired_triangles().into())
    } else {
        ("triangle positions", TRIANGLES.into())
    };
    [
        ("packed indices", DECODE.into()),
        ("quantised positions", POSITIONS.into()),
        triangles,
        ("copies of positions", COPY.into()),
        ("instances with their copies", instances_source()),
    ]
}

/// Compiles our passes before the title asks for its first structure, on a thread of its
/// own (`LARP_RT_COMPILE_AHEAD`, on by default): the system's compiler takes 0.25 s for them,
/// and the title's start stood still for it. Only the compiling: their root signatures are
/// made where they always were, as the driver's shader cache goes by the order of those
/// (`crate::pipeline::roots`).
pub(crate) fn compile_ahead() {
    if !crate::renderopt::enabled_by_default("LARP_RT_COMPILE_AHEAD") {
        return;
    }
    let spawned = std::thread::Builder::new().name("larp-rt-compile".into()).spawn(|| {
        let _zone = larp_tracy::zone!("ray tracing: passes compiled ahead");
        for (what, source) in sources() {
            bytecode(what, &source);
        }
    });
    if let Err(e) = spawned {
        tracing::debug!(error = %e, "host ray tracing: the passes are compiled at the first ask");
    }
}

/// `source` compiled, once in a run: by [`compile_ahead`] or by the first [`pass`] that needs
/// it. A pass that comes while it is being compiled waits for the rest.
fn bytecode(what: &str, source: &str) -> Option<Arc<[u8]>> {
    type Code = Arc<OnceLock<Option<Arc<[u8]>>>>;
    static CODE: Mutex<BTreeMap<String, Code>> = Mutex::new(BTreeMap::new());
    let code = {
        let mut all = CODE.lock().unwrap_or_else(|e| e.into_inner());
        all.entry(source.to_owned()).or_default().clone()
    };
    code.get_or_init(|| compiled(what, source)).clone()
}

fn compiled(what: &str, source: &str) -> Option<Arc<[u8]>> {
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    // SAFETY: the source and names live through the call; out pointers ours.
    let compiled = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR::null(),
            None,
            None,
            s!("main"),
            s!("cs_5_1"),
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if compiled.is_err() {
        let text = errors.map(|e| {
            // SAFETY: the blob's own bytes.
            let b = unsafe { std::slice::from_raw_parts(e.GetBufferPointer().cast::<u8>(), e.GetBufferSize()) };
            String::from_utf8_lossy(b).into_owned()
        });
        tracing::warn!(what, errors = text.unwrap_or_default(), "host ray tracing: a pass of ours does not compile");
        return None;
    }
    let code = code?;
    // SAFETY: the blob's own bytes.
    Some(unsafe { std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize()) }.into())
}

/// One of our passes, `source` compiled for a root signature of `shape`.
fn pass(device: &ID3D12Device, what: &str, source: &str, shape: &RootShape) -> Option<Pass> {
    let bytes = bytecode(what, source)?;
    let mut params = vec![crate::host::root_param_constants(0, shape.constants)];
    params.extend((0..shape.srvs).map(|r| crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, r)));
    params.extend((0..shape.uavs).map(|r| crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, r)));
    let root = crate::host::root_signature_from_params(device, &params).ok()?;
    // SAFETY: the bytecode and the root signature outlive the call.
    let pso = unsafe {
        device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() },
            ..Default::default()
        })
    };
    match pso {
        Ok(pso) => Some(Pass { root, pso }),
        Err(e) => {
            tracing::warn!(what, error = %e, "host ray tracing: a pass of ours has no pipeline");
            None
        }
    }
}

/// The bytes [`DECODE`] writes for `triangles` triangles, on 256 bytes: 12 a pair.
fn decoded_indices(triangles: u32) -> u64 {
    (u64::from(triangles.div_ceil(2)) * 12).next_multiple_of(256)
}

/// The console's packed index buffer (DXGI format 53) as 16-bit
/// indices (R16_UINT, what the title's prebuilds are told; an index is one of the buffer's
/// 16-bit values), in triangle order, one pair of triangles a thread: the pair's six indices are
/// three whole dwords at 12 bytes a pair, so no two threads write one dword (a store to a
/// `RWByteAddressBuffer` is of dwords). The last pair of an odd count has a second triangle of
/// 0 0 0, past the build's index count. At `bias` bytes into t0: a 12-byte header (dword 0 bits
/// 16:0 the block records, dword 1 the triangle dwords), the 16-byte block records, a dword per
/// triangle (corners in bits 6:0, 13:7, 20:14, block in 31:21), then the 16-bit indices; a
/// block's base in indices is its record's dword 0 bit 14 << 16 | dword 1 bits 15:0. A triangle
/// past the triangle dwords is 0 0 0. `swap`: corners 0 and 2 change places (the geometry's
/// stride bit 15).
const DECODE: &str = r"
cbuffer C : register(b0) { uint triangles; uint swap; uint bias; uint vertex_count; uint ib_bytes; };
ByteAddressBuffer ib : register(t0);
RWByteAddressBuffer outb : register(u0);
uint u16at(uint o) {
    uint a = bias + o;
    uint w = ib.Load(a & ~3u);
    return (w >> ((a & 2u) * 8u)) & 0xFFFFu;
}
uint3 corners(uint t, uint first, uint words, uint blocks, uint at) {
    if (t >= triangles || t >= words) return uint3(0u, 0u, 0u);
    uint tri = ib.Load(bias + first + 4u * t);
    uint id = tri >> 21;
    if (id >= blocks) return uint3(0u, 0u, 0u);
    uint2 rec = ib.Load2(bias + 12u + 16u * id);
    uint base = (((rec.x >> 14) & 1u) << 16) | (rec.y & 0xFFFFu);
    uint c0 = tri & 0x7Fu;
    uint c1 = (tri >> 7) & 0x7Fu;
    uint c2 = (tri >> 14) & 0x7Fu;
    if (swap != 0u) { uint c = c0; c0 = c2; c2 = c; }
    uint max_c = max(c0, max(c1, c2));
    uint max_off = 2u * (base + max_c);
    uint stream_bytes = ib_bytes - at;
    if (stream_bytes < 4u || (max_off & ~3u) > stream_bytes - 4u) return uint3(0u, 0u, 0u);
    uint3 v = uint3(u16at(at + 2u * (base + c0)), u16at(at + 2u * (base + c1)), u16at(at + 2u * (base + c2)));
    if (v.x >= vertex_count || v.y >= vertex_count || v.z >= vertex_count) {
        return uint3(0u, 0u, 0u);
    }
    return v;
}
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint p = id.x;
    if (2u * p >= triangles) return;
    uint blocks = ib.Load(bias) & 0x1FFFFu;
    uint words = ib.Load(bias + 4u);
    uint first = 12u + 16u * blocks;
    if (vertex_count == 0u || first > ib_bytes || words > ((ib_bytes - first) >> 2)) {
        outb.Store3(12u * p, uint3(0u, 0u, 0u));
        return;
    }
    uint at = first + 4u * words;
    uint3 a = corners(2u * p, first, words, blocks, at);
    uint3 b = corners(2u * p + 1u, first, words, blocks, at);
    outb.Store3(12u * p, uint3(a.x | (a.y << 16), a.z | (b.x << 16), b.y | (b.z << 16)));
}
";

/// Bytes of vertex format 16's header before the vertex buffer ([`POSITIONS`]).
const HEADER: u64 = 32;

/// [`POSITIONS`] on the CPU, for the report: one vertex (dwords `d0`, `d1`) with its geometry's
/// header (8 dwords).
#[cfg(feature = "diagnostics")]
fn quantised(header: &[u32; 8], d0: u32, d1: u32) -> [f64; 3] {
    let q = [d0 >> 8, ((d1 & 0xFFFF) << 8) | (d0 & 0xFF), d1 >> 16];
    let p: [f32; 3] = std::array::from_fn(|i| q[i] as f32 * f32::from_bits(header[4 + i]) + f32::from_bits(header[i]));
    let p = p.map(f64::from);
    match header[3] {
        0 => [p[2], p[1], p[0]],
        1 => [p[1], p[2], p[0]],
        _ => p,
    }
}

/// The console's vertex format 16, a quantised position of 8 bytes, as the console's builder
/// decodes it (`LeafRehydration` block 404), written as R32G32B32_FLOAT
/// for every vertex of a geometry, one vertex a thread. [`HEADER`] bytes before the vertex
/// buffer (at `bias` bytes into t0): the offset (3 floats) and a mode dword, then the scale (3
/// floats) at -16. A vertex is two dwords d0, d1 at the stride's step: a = d0 bits 31:8, b = d1
/// bits 15:0 << 8 | d0 bits 7:0, c = d1 bits 31:16, as unsigned integers;
/// p = (a, b, c) * scale + offset per component. The mode orders p's components as x, y, z:
/// 0 (p2, p1, p0), 1 (p1, p2, p0), any other (p0, p1, p2).
const POSITIONS: &str = r"
cbuffer C : register(b0) { uint vertices; uint stride; uint bias; uint unused; };
ByteAddressBuffer vb : register(t0);
RWByteAddressBuffer outb : register(u0);
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint v = id.x;
    if (v >= vertices) return;
    uint4 head = vb.Load4(bias);
    float3 offset = asfloat(head.xyz);
    float3 scale = asfloat(vb.Load3(bias + 16u));
    uint2 d = vb.Load2(bias + 32u + stride * v);
    float3 q = float3(float(d.x >> 8), float(((d.y & 0xFFFFu) << 8) | (d.x & 0xFFu)), float(d.y >> 16));
    float3 p = q * scale + offset;
    float3 o = head.w == 0u ? p.zyx : (head.w == 1u ? p.yzx : p);
    uint3 u = asuint(o);
    uint3 m = u & 0x7FFFFFFFu;
    // Map NaN, +/-Inf, or |coord| > 1e10 (0x501502F9) to quiet NaN (DXR inactive triangle).
    if (m.x > 0x501502F9u || m.y > 0x501502F9u || m.z > 0x501502F9u) {
        u = uint3(0x7FC00000u, 0x7FC00000u, 0x7FC00000u);
    }
    outb.Store3(12u * v, u);
}
";

/// The title's instance descriptions (64 bytes, the bottom level's title address at +56) with
/// that address replaced by its host structure's, found in the table of (title, host) pairs
/// sorted by title address, and with the flags byte (+55) cut to the four D3D12 instance flags
/// (the title's `rt_instance_flags_to_d3d12` can set 0xC0 there, which is no D3D12 flag). An instance whose structure is not there gets mask 0 and no
/// structure (it stays in its place, so instance indices do not move), and is counted.
///
/// Beside the table, a dword an entry (t2), the pool
/// offset of the entry's copy or [`NONE`]; instance i's goes to dword i of the instance array
/// (u2), [`NONE`] for an instance that names no bottom level or one with no host structure.
const INSTANCES: &str = r"
cbuffer C : register(b0) { uint count; uint entries; uint bias; uint groupMask; };
ByteAddressBuffer src : register(t0);
ByteAddressBuffer table : register(t1);
RWByteAddressBuffer outb : register(u0);
RWByteAddressBuffer misses : register(u1);
ByteAddressBuffer copies : register(t2);
ByteAddressBuffer late : register(t3);
RWByteAddressBuffer arrayb : register(u2);
bool before(uint2 a, uint2 b) { return a.y < b.y || (a.y == b.y && a.x < b.x); }
// See instance_index.rs. Always compare the entire title address. An
// exhausted probe window can contain an overflow, so search as before.
uint lookup(uint2 name, out uint2 gpu) {
    gpu = uint2(0u, 0u);
    if (groupMask != 0u) {
        uint h = name.x ^ (name.y * 0x9e3779b9u);
        h ^= h >> 16u;
        h *= 0x7feb352du;
        h ^= h >> 15u;
        [loop] for (uint step = 0u; step < 4u; ++step) {
            uint4 slots = copies.Load4(4u * entries + 16u * ((h + step) & groupMask));
            // Select a candidate before loading it so lanes matching
            // different slots issue the same table load.
            uint4 diff = (slots ^ h) & 0xfff00000u;
            uint slot = diff.x == 0u ? slots.x : diff.y == 0u ? slots.y :
                        diff.z == 0u ? slots.z : diff.w == 0u ? slots.w : 0u;
            if (slot != 0u) {
                uint row = (slot & 0xfffffu) - 1u;
                uint4 candidate = table.Load4(16u * row);
                if (all(candidate.xy == name)) {
                    gpu = candidate.zw;
                    return row;
                }
                break; // tag collision, resolve with the sorted table
            }
            if (slots.w == 0u) return entries;
        }
    }
    uint lo = 0u;
    uint hi = entries;
    while (lo < hi) {
        uint mid = (lo + hi) / 2u;
        if (before(table.Load2(16u * mid), name)) lo = mid + 1u; else hi = mid;
    }
    if (lo < entries) {
        uint4 entry = table.Load4(16u * lo);
        if (all(entry.xy == name)) {
            gpu = entry.zw;
            return lo;
        }
    }
    return entries;
}
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint i = id.x;
    if (i >= count) return;
    uint at = bias + 64u * i;
    uint4 d0 = src.Load4(at);
    uint4 d1 = src.Load4(at + 16u);
    uint4 d2 = src.Load4(at + 32u);
    uint4 d3 = src.Load4(at + 48u);
    // Of the flags byte only the four D3D12 instance flags: the title's can hold 0xC0.
    d3.y &= 0x0FFFFFFFu;
    uint2 blas = d3.zw;
    uint copy = 4294967295u;
    if (blas.x != 0u || blas.y != 0u) {
        uint2 found_gpu;
        uint lo = lookup(blas, found_gpu);
        bool found = lo < entries;
        if (found) {
            d3.zw = found_gpu;
            copy = copies.Load(4u * lo);
        } else {
            uint n = late.Load(0);
            uint a = 0u, b = n;
            while (a < b) {
                uint mid = (a + b) / 2u;
                if (before(late.Load2(4u + 20u * mid), blas)) a = mid + 1u; else b = mid;
            }
            if (a < n) {
                uint4 row = late.Load4(4u + 20u * a);
                if (all(row.xy == blas)) {
                    d3.zw = row.zw;
                    copy = late.Load(20u + 20u * a);
                    found = true;
                }
            }
        }
        if (!found) {
            uint missOffset = (d3.x >> 24u) == 0u ? 4u : 0u;
            d3.x &= 0x00FFFFFFu;
            d3.zw = uint2(0u, 0u);
            uint was;
            misses.InterlockedAdd(missOffset, 1u, was);
#ifdef MISSED_AT
            misses.Store2(MISSED_AT + 8u * (was & 63u), blas);
#endif
        }
    }
    outb.Store4(64u * i, d0);
    outb.Store4(64u * i + 16u, d1);
    outb.Store4(64u * i + 32u, d2);
    outb.Store4(64u * i + 48u, d3);
    arrayb.Store(4u * i, copy);
}
";

fn paired_triangles() -> String {
    format!("#define BATCH_COPIES 1\n{TRIANGLES}")
}

/// [`INSTANCES`] as this run has it, with the record of the misses for `crate::rtmiss`.
fn instances_source() -> Cow<'static, str> {
    if crate::rtmiss::on() {
        format!("#define MISSED_AT {}u\n{INSTANCES}", (MISSED_AT - MISS_AT as u32) * 4).into()
    } else {
        INSTANCES.into()
    }
}

/// A bottom level's copy of its triangles' positions ([`Range`]), one geometry per row,
/// from the inputs its build reads: vertices at `vbias` bytes into t0 (stride, count, the DXGI
/// format the build takes: the decoded format 16 is R32G32B32_FLOAT), indices at `ibias` into
/// t1 (2 or 4 bytes; 0: none, the vertices in threes), the Transform3x4 at `tbias` into t2
/// (when `transform`), into u0 from the range's start. For a pair t2 instead holds the
/// second index buffer at `tbias`. A vertex is decoded as D3D12 reads it:
/// UNORM n / (2^b - 1), SNORM max(n / (2^(b-1) - 1), -1), a two-component format's z 0, a
/// fourth component not read. An index past the vertices reads the last vertex (a root view
/// has no bounds). Thread 0 writes the geometry's dword of the header (and the first
/// geometry's the count, the last's the total); the threads step by `threads`.
const TRIANGLES: &str = r"
cbuffer C : register(b0) {
    uint base_triangles; uint base_first; uint base_geometry; uint geometries;
    uint format; uint stride; uint vertices; uint vbias;
    uint index_size; uint ibias; uint transform; uint tbias;
    uint threads; uint next_triangles; uint unused1; uint unused2;
};
ByteAddressBuffer vb : register(t0);
ByteAddressBuffer ib : register(t1);
ByteAddressBuffer tf : register(t2);
RWByteAddressBuffer outb : register(u0);
uint byte_at(uint a) { return (vb.Load(a & ~3u) >> ((a & 3u) * 8u)) & 0xFFu; }
uint half_at(uint a) { return (vb.Load(a & ~3u) >> ((a & 2u) * 8u)) & 0xFFFFu; }
// Three consecutive halfwords always touch exactly two aligned dwords.
// Keep both addresses in 32-bit byte arithmetic, as in the scalar loads.
uint3 halves3(uint a, uint lo, uint hi) {
    return (a & 2u) == 0u
        ? uint3(lo & 0xFFFFu, lo >> 16u, hi & 0xFFFFu)
        : uint3(lo >> 16u, hi & 0xFFFFu, hi >> 16u);
}
float unorm16(uint h) { return float(h) / 65535.0; }
float snorm16(uint h) { return max(float(asint(h << 16u) >> 16) / 32767.0, -1.0); }
float unorm8(uint b) { return float(b) / 255.0; }
float snorm8(uint b) { return max(float(asint(b << 24u) >> 24) / 127.0, -1.0); }
float3 vertex(uint v) {
    uint a = vbias + stride * min(v, vertices - 1u);
    if (format == 6u) return asfloat(vb.Load3(a));
    if (format == 10u || format == 13u || format == 11u) {
        uint aligned = a & ~3u;
        uint3 h = halves3(a, vb.Load(aligned), vb.Load(aligned + 4u));
        if (format == 10u) return f16tof32(h);
        if (format == 13u) return float3(snorm16(h.x), snorm16(h.y), snorm16(h.z));
        return float3(unorm16(h.x), unorm16(h.y), unorm16(h.z));
    }
    if (format == 34u) return float3(f16tof32(uint2(half_at(a), half_at(a + 2u))), 0.0);
    if (format == 37u) return float3(snorm16(half_at(a)), snorm16(half_at(a + 2u)), 0.0);
    if (format == 35u) return float3(unorm16(half_at(a)), unorm16(half_at(a + 2u)), 0.0);
    if (format == 24u) {
        uint w = vb.Load(a);
        return float3(float(w & 0x3FFu), float((w >> 10) & 0x3FFu), float((w >> 20) & 0x3FFu)) / 1023.0;
    }
    if (format == 28u) return float3(unorm8(byte_at(a)), unorm8(byte_at(a + 1u)), unorm8(byte_at(a + 2u)));
    if (format == 31u) return float3(snorm8(byte_at(a)), snorm8(byte_at(a + 1u)), snorm8(byte_at(a + 2u)));
    if (format == 49u) return float3(unorm8(byte_at(a)), unorm8(byte_at(a + 1u)), 0.0);
    if (format == 51u) return float3(snorm8(byte_at(a)), snorm8(byte_at(a + 1u)), 0.0);
    return float3(0.0, 0.0, 0.0);
}
uint3 indices_of(uint k, bool second) {
#ifdef BATCH_COPIES
    // The paired geometry's indices (Tequila RT batch copies), one at a time as before.
    [branch] if (second) {
        uint3 r;
        [unroll] for (uint i = 0u; i < 3u; i++) {
            uint a = tbias + index_size * (k + i);
            uint value = tf.Load(a & ~3u);
            r[i] = index_size == 2u ? (value >> ((a & 2u) * 8u)) & 0xFFFFu : value;
        }
        return r;
    }
#endif
    if (index_size == 0u) return uint3(k, k + 1u, k + 2u);
    if (index_size == 2u) {
        uint a = ibias + 2u * k;
        uint aligned = a & ~3u;
        return halves3(a, ib.Load(aligned), ib.Load(aligned + 4u));
    }
    uint start = ibias + 4u * k;
    return uint3(ib.Load(start), ib.Load(start + 4u), ib.Load(start + 8u));
}
float3 placed(float3 p, float4 r0, float4 r1, float4 r2) {
    if (transform == 0u) return p;
    return float3(dot(r0.xyz, p) + r0.w, dot(r1.xyz, p) + r1.w, dot(r2.xyz, p) + r2.w);
}
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
#ifdef BATCH_COPIES
    bool second = id.y != 0u;
#else
    const bool second = false;
#endif
    uint triangles = second ? next_triangles : base_triangles;
    uint first = base_first + (second ? base_triangles : 0u);
    uint geometry = base_geometry + (second ? 1u : 0u);
    if (id.x == 0u) {
        if (geometry == 0u) outb.Store(0u, geometries);
        outb.Store(4u + 4u * geometry, first);
        if (geometry + 1u == geometries) outb.Store(8u + 4u * geometry, first + triangles);
    }
    float4 r0 = float4(0.0, 0.0, 0.0, 0.0);
    float4 r1 = float4(0.0, 0.0, 0.0, 0.0);
    float4 r2 = float4(0.0, 0.0, 0.0, 0.0);
    if (transform != 0u && id.x < triangles) {
        r0 = asfloat(tf.Load4(tbias));
        r1 = asfloat(tf.Load4(tbias + 16u));
        r2 = asfloat(tf.Load4(tbias + 32u));
    }
    uint area = 4u * (geometries + 2u);
    for (uint t = id.x; t < triangles; t += threads) {
        uint3 idx = indices_of(3u * t, second);
        float3 p0 = placed(vertex(idx.x), r0, r1, r2);
        float3 p1 = placed(vertex(idx.y), r0, r1, r2);
        float3 p2 = placed(vertex(idx.z), r0, r1, r2);
        uint at = area + 36u * (first + t);
        outb.Store3(at, asuint(p0));
        outb.Store3(at + 12u, asuint(p1));
        outb.Store3(at + 24u, asuint(p2));
    }
}
";

/// A range of the pool copied to another: `quads` 16-byte units from byte `source` to byte
/// `dest` of u0, the threads stepping by `threads`.
const COPY: &str = r"
cbuffer C : register(b0) { uint source; uint dest; uint quads; uint threads; };
RWByteAddressBuffer pool : register(u0);
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    for (uint q = id.x; q < quads; q += threads) {
        pool.Store4(dest + 16u * q, pool.Load4(source + 16u * q));
    }
}
";

// ---- what the report says of the structures the committed hits' samples name ----

/// A bottom level's geometry as the host built it.
#[cfg(feature = "diagnostics")]
#[derive(Clone)]
struct Geometry {
    vertex_format: u32,
    stride: u64,
    vertices: u32,
    /// The host's (a packed buffer: R16 after the decode).
    index_format: u32,
    indices: u32,
    transform: bool,
    /// From the title's packed format 53, decoded.
    packed: bool,
    /// From the title's quantised vertex format 16, decoded.
    quantised: bool,
    opaque: bool,
    source: Source,
}

/// Where a geometry's triangles are in title memory, as its build named them: what the report
/// needs to read one triangle again.
#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy)]
struct Source {
    vertices_at: u64,
    indices_at: u64,
    /// 0: none.
    transform_at: u64,
    /// The low 15 bits, as the build masks it (bit 15 is `swap`).
    stride: u64,
    vertex_format: u32,
    /// The title's: 0 none, 57 R16, 42 R32, 53 packed.
    index_format: u32,
    /// Packed indices: corners 0 and 2 change places.
    swap: bool,
    vertices: u32,
    indices: u32,
}

/// How a bottom level's host structure was last made, and its geometries.
#[cfg(feature = "diagnostics")]
struct Made {
    how: String,
    geometries: Vec<Geometry>,
}

#[cfg(feature = "diagnostics")]
static MADE: Mutex<Option<HashMap<u64, Made>>> = Mutex::new(None);
/// Title addresses whose structure ended with its memory ([`released`]) and where none was
/// made since ([`put`]): an instance that names one ([`count_instances`]) is the title naming a
/// prebuilt structure after its resource's memory was taken back.
#[cfg(feature = "diagnostics")]
static ENDED: Mutex<Option<HashMap<u64, ()>>> = Mutex::new(None);
/// Top levels by title address: the instance descriptions as each of their last
/// [`KEPT_BUILDS`] builds read them, the last first. A top level is built every frame from
/// another instance list, so a sample's instance is looked for by its ID among these. The
/// samples are the first lanes after the report before cleared them, so their build is a
/// whole report interval back: about 65 frames in one run (a report every 5 s at 13 frames a
/// second), one build of a top level a frame.
#[cfg(feature = "diagnostics")]
static TOPS: Mutex<Option<HashMap<u64, std::collections::VecDeque<Arc<Vec<[u32; 16]>>>>>> = Mutex::new(None);
#[cfg(feature = "diagnostics")]
const KEPT_BUILDS: usize = 192;
/// The top level last bound to each (program, structure view).
#[cfg(feature = "diagnostics")]
static BOUND_TOPS: Mutex<Option<HashMap<(usize, u32), u64>>> = Mutex::new(None);

/// Opaque bits of rehydrated leaves, by [`leaf_flags`]:
/// structures read, their leaves, leaves whose opaque bit is set, leaves opaque whose geometry
/// is not, leaves not opaque whose geometry is, leaves naming a geometry past the call's,
/// structures not readable, structures whose leaf arrays lie in a buffer the card owns.
#[cfg(feature = "diagnostics")]
const L_STRUCTURES: usize = 0;
#[cfg(feature = "diagnostics")]
const L_LEAVES: usize = 1;
#[cfg(feature = "diagnostics")]
const L_OPAQUE: usize = 2;
#[cfg(feature = "diagnostics")]
const L_LEAF_ONLY: usize = 3;
#[cfg(feature = "diagnostics")]
const L_GEOMETRY_ONLY: usize = 4;
#[cfg(feature = "diagnostics")]
const L_NO_GEOMETRY: usize = 5;
#[cfg(feature = "diagnostics")]
const L_UNREADABLE: usize = 6;
#[cfg(feature = "diagnostics")]
const L_TAKEN: usize = 7;
/// [`L_STRUCTURES`].. since the last report (the report takes them) and since the start.
#[cfg(feature = "diagnostics")]
static LEAVES: [[AtomicU64; 8]; 2] = [const { [const { AtomicU64::new(0) }; 8] }; 2];
/// One line for each of the first [`MISMATCHED_KEPT`] structures with a leaf whose opaque bit
/// differs from its geometry's flag, and how many of them the report has said.
#[cfg(feature = "diagnostics")]
static MISMATCHED: Mutex<(Vec<String>, usize)> = Mutex::new((Vec::new(), 0));
#[cfg(feature = "diagnostics")]
const MISMATCHED_KEPT: usize = 8;
/// A leaf count above this is taken as a header misread.
#[cfg(feature = "diagnostics")]
const MOST_LEAVES: u32 = 1 << 22;

/// Counts the opaque bits of the leaves of the dehydrated source of the rehydrate description
/// at `desc` (the `i`th of its call; `cpu` the call's array of header CPU addresses, or 0)
/// against `job`'s geometries' flags as the host build takes them (`D3D12_RAYTRACING_GEOMETRY_
/// FLAG_OPAQUE`, [`geometry`]). The console's `LeafRehydration` stores each leaf's flags byte
/// as its node's flags, and its bit 0 is the node's opaque bit.
/// Where the DLL's Rehydrate takes them: the header at
/// `cpu[i]`, else at the source (desc +0x20); its +0xC the leaf count, its +0x34 the offset of
/// the leaf arrays from the source. Leaves in groups of 2048: group g's arrays at source +
/// [+0x34] + g * 0x20000, for n leaves: the geometry index (24 bits) of leaf l at 3l, its
/// flags byte at 3n + l. Read with [`peek`]'s reader: the report's reads, not the layer's.
#[cfg(feature = "diagnostics")]
fn leaf_flags(job: &Job, desc: u64, cpu: u64, i: u64) {
    let add = |k: usize, v: u64| {
        for c in &LEAVES {
            c[k].fetch_add(v, Ordering::Relaxed);
        }
    };
    let taken = |at: u64, len: usize| crate::regions::touches_taken(at as usize, len);
    let geometry_opaque: Vec<bool> = job.geometries.iter().map(|g| g.Flags.0 & 1 != 0).collect();
    let source = peek::<u64>(desc + 0x20).unwrap_or(0);
    let header = if cpu != 0 { peek::<u64>(cpu + 8 * i).unwrap_or(0) } else { source };
    if header != 0 && taken(header, 0x38) {
        add(L_TAKEN, 1);
        return;
    }
    let Some(h) = peek::<[u32; 14]>(header) else {
        add(L_UNREADABLE, 1);
        return;
    };
    let (leaves, base) = (h[3], h[13]);
    if source == 0 || leaves > MOST_LEAVES {
        add(L_UNREADABLE, 1);
        return;
    }
    let mut bytes = Vec::new();
    let (mut opaque, mut leaf_only, mut geometry_only, mut none) = (0u64, 0u64, 0u64, 0u64);
    for g in 0..leaves.div_ceil(2048) {
        let n = (leaves - g * 2048).min(2048) as usize;
        let at = source + u64::from(base) + u64::from(g) * 0x20000;
        if taken(at, 4 * n) {
            add(L_TAKEN, 1);
            return;
        }
        bytes.resize(4 * n, 0);
        if !crate::host::read_title(at as *const u8, &mut bytes) {
            add(L_UNREADABLE, 1);
            return;
        }
        for l in 0..n {
            let geometry = u32::from_le_bytes([bytes[3 * l], bytes[3 * l + 1], bytes[3 * l + 2], 0]);
            let leaf = bytes[3 * n + l] & 1 != 0;
            opaque += u64::from(leaf);
            match geometry_opaque.get(geometry as usize) {
                None => none += 1,
                Some(&g) if g != leaf => {
                    if leaf {
                        leaf_only += 1;
                    } else {
                        geometry_only += 1;
                    }
                }
                Some(_) => {}
            }
        }
    }
    add(L_STRUCTURES, 1);
    add(L_LEAVES, u64::from(leaves));
    add(L_OPAQUE, opaque);
    add(L_LEAF_ONLY, leaf_only);
    add(L_GEOMETRY_ONLY, geometry_only);
    add(L_NO_GEOMETRY, none);
    if leaf_only + geometry_only > 0 {
        let mut m = MISMATCHED.lock().unwrap_or_else(|e| e.into_inner());
        if m.0.len() < MISMATCHED_KEPT {
            m.0.push(format!(
                "    structure {:#x}: {} geometries ({} opaque), {leaves} leaves ({opaque} opaque), {} differ from their \
                 geometry's flag: {leaf_only} leaf opaque and geometry not, {geometry_only} geometry opaque and leaf \
                 not; {none} name no geometry",
                job.dest,
                geometry_opaque.len(),
                geometry_opaque.iter().filter(|&&o| o).count(),
                leaf_only + geometry_only,
            ));
        }
    }
}

/// `f` on one of the maps above (taken after [`map`]'s lock where both are held).
#[cfg(feature = "diagnostics")]
fn with<K, V, R>(m: &Mutex<Option<HashMap<K, V>>>, f: impl FnOnce(&mut HashMap<K, V>) -> R) -> R {
    f(m.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

/// The samples of the committed hits of site `n` (ordinal, a site with a candidate body; `k`
/// its view's place in program `program`, `label` its name in the report) as report lines,
/// from the counts buffer's mapping `counts` (whose sample count it clears). Under each hit:
/// the instance it names, found by its ID among the kept top-level builds ([`find`]), and its
/// triangle checked against title memory ([`check`]); then what the layer knows of each
/// instance found.
#[cfg(feature = "diagnostics")]
fn samples(counts: *mut u32, program: usize, hash: u64, n: usize, k: usize, label: &str) -> Vec<String> {
    use larp_shader::emit::sites::{SAMPLE_DWORDS, SAMPLE_SITES, SAMPLES_AT, SAMPLES_KEPT, SITE_SAMPLES};
    if n as u32 >= SAMPLE_SITES {
        return Vec::new();
    }
    let area = (SAMPLES_AT + n as u32 * SITE_SAMPLES) as usize;
    // SAFETY: the mapping holds COUNT_DWORDS dwords, the site's area among them.
    let dword = |i: usize| unsafe { counts.add(i).read_volatile() };
    let f = |w: u32| f32::from_bits(w);
    let bound = with(&BOUND_TOPS, |m| m.get(&(program, k as u32)).copied());
    let mut lines = Vec::new();
    // The instances found, with the geometry the sample names.
    let mut named: Vec<(Found, u32)> = Vec::new();
    let first = area + 1;
    let seen = dword(area);
    let records = seen.min(SAMPLES_KEPT) as usize;
    if seen > 0 {
        lines.push(format!("    {hash:016x} {label}, committed hit: {seen} lanes, the first {records}:"));
    }
    for r in 0..records {
        let w: Vec<u32> = (0..SAMPLE_DWORDS as usize).map(|i| dword(first + r * SAMPLE_DWORDS as usize + i)).collect();
        lines.push(format!(
            "      origin ({}, {}, {}) direction ({}, {}, {}) t min {} t max {}; query: t {} instance index {} ID {} \
             geometry {} primitive {} {} face",
            f(w[0]),
            f(w[1]),
            f(w[2]),
            f(w[3]),
            f(w[4]),
            f(w[5]),
            f(w[6]),
            f(w[7]),
            f(w[8]),
            w[9],
            w[10],
            w[11],
            w[12],
            if w[13] != 0 { "front" } else { "back" }
        ));
        let (index, id, geometry) = (w[9], w[10], w[11]);
        let Some(found) = find(bound, index, id) else {
            lines.push(format!("        instance index {index} ID {id}: no kept build of a top level has that ID at that index"));
            continue;
        };
        lines.push(format!("        instance index {index} ID {id}: {}; {}", found.at(), check(&found, &w)));
        if !named.iter().any(|(n, g)| n.top == found.top && n.back == found.back && n.index == index && *g == geometry) {
            named.push((found, geometry));
        }
    }
    // (a count of 0 again: the next lanes are kept)
    // SAFETY: as above.
    unsafe { counts.add(area).write_volatile(0) };
    if named.is_empty() {
        return lines;
    }
    lines.push(match bound {
        Some(top) => format!("      top level last bound to this view: {top:#x}"),
        None => "      (no top level bound to this site's view is known)".to_owned(),
    });
    for (found, geometry) in named {
        let d = found.d;
        let bottom = u64::from(d[14]) | u64::from(d[15]) << 32;
        let rows: Vec<String> = (0..3)
            .map(|r| format!("({}, {}, {}, {})", f(d[4 * r]), f(d[4 * r + 1]), f(d[4 * r + 2]), f(d[4 * r + 3])))
            .collect();
        lines.push(format!(
            "      instance {} ({}): transform {}; ID {} mask {:#x} contribution {} flags {:#x}; bottom level {bottom:#x}",
            found.index,
            found.at(),
            rows.join(" "),
            d[12] & 0xFF_FFFF,
            d[12] >> 24,
            d[13] & 0xFF_FFFF,
            d[13] >> 24,
        ));
        let Some(m) = with(&MADE, |m| m.get(&bottom).map(|m| (m.how.clone(), m.geometries.clone()))) else {
            lines.push("        bottom level: no host structure is known at that address".to_owned());
            continue;
        };
        let m = Made { how: m.0, geometries: m.1 };
        let g = match m.geometries.get(geometry as usize) {
            Some(g) => format!(
                "geometry {geometry}: vertex format {}{} stride {} vertices {}, index format {}{} indices {}, {}, {}; in \
                 title memory: vertices at {:#x}, indices at {:#x} (format {}{}), transform {}",
                g.vertex_format,
                if g.quantised { " (decoded from the quantised format 16)" } else { "" },
                g.stride,
                g.vertices,
                g.index_format,
                if g.packed { " (decoded from the packed format)" } else { "" },
                g.indices,
                if g.transform { "a Transform3x4" } else { "no transform" },
                if g.opaque { "opaque" } else { "not opaque" },
                g.source.vertices_at,
                g.source.indices_at,
                g.source.index_format,
                if g.source.swap { ", corners 0 and 2 swapped" } else { "" },
                if g.source.transform_at != 0 { format!("at {:#x}", g.source.transform_at) } else { "none".to_owned() },
            ),
            None => format!("geometry {geometry}: not among them"),
        };
        lines.push(format!("        bottom level: {}, {} geometries; {g}", m.how, m.geometries.len()));
    }
    lines
}

/// A sample's instance as a kept top-level build describes it.
#[cfg(feature = "diagnostics")]
struct Found {
    top: u64,
    /// Builds before the top level's last (0: the last).
    back: usize,
    /// Of the top level's kept builds, those with the sample's ID at that index.
    with_id: usize,
    /// Those all describe the instance alike, so which of them the sample saw does not matter.
    alike: bool,
    kept: usize,
    index: u32,
    /// The top level is the one last bound to the sample's view.
    bound: bool,
    /// The instance's description as that build read it.
    d: [u32; 16],
}

#[cfg(feature = "diagnostics")]
impl Found {
    /// Which build it is, for the report.
    fn at(&self) -> String {
        format!(
            "{} of top level {:#x}{} ({} of its {} kept builds have that ID there{})",
            if self.back == 0 { "the last build".to_owned() } else { format!("{} builds before the last", self.back) },
            self.top,
            if self.bound { "" } else { ", not the one last bound to this view" },
            self.with_id,
            self.kept,
            if self.with_id < 2 {
                ""
            } else if self.alike {
                ", all with the same description"
            } else {
                ", not all with the same description"
            },
        )
    }
}

/// The latest kept build with instance ID `id` at instance index `index`: among the builds of
/// the top level last bound to the view (`bound`) first, then among the other top levels'.
#[cfg(feature = "diagnostics")]
fn find(bound: Option<u64>, index: u32, id: u32) -> Option<Found> {
    with(&TOPS, |m| {
        let mut others: Vec<u64> = m.keys().copied().filter(|&t| Some(t) != bound).collect();
        others.sort_unstable();
        bound.into_iter().chain(others).find_map(|top| {
            let builds = m.get(&top)?;
            let at = |b: &Arc<Vec<[u32; 16]>>| b.get(index as usize).filter(|d| d[12] & 0xFF_FFFF == id).copied();
            let (back, d) = builds.iter().enumerate().find_map(|(i, b)| at(b).map(|d| (i, d)))?;
            Some(Found {
                top,
                back,
                with_id: builds.iter().filter(|b| at(*b).is_some()).count(),
                alike: builds.iter().filter_map(at).all(|other| other == d),
                kept: builds.len(),
                index,
                bound: Some(top) == bound,
                d,
            })
        })
    })
}

/// A query hit's triangle (sample record `w`) read from title memory, placed by its geometry's
/// Transform3x4 and by the found instance's transform, and the sample's ray intersected with
/// it on the CPU in double precision, beside the query's t and face. Title memory now is not
/// necessarily what the build read (a structure may have been rebuilt since, or its buffers
/// reused); the bottom level's geometries are those of its last build.
#[cfg(feature = "diagnostics")]
fn check(found: &Found, w: &[u32]) -> String {
    let f = |i: usize| f64::from(f32::from_bits(w[i]));
    let (geometry, primitive) = (w[11], w[12]);
    let bottom = u64::from(found.d[14]) | u64::from(found.d[15]) << 32;
    let source = with(&MADE, |m| m.get(&bottom).map(|m| m.geometries.get(geometry as usize).map(|g| g.source)));
    let source = match source {
        None => return format!("triangle: no host structure is known at the bottom level's address {bottom:#x}"),
        Some(None) => return format!("triangle: geometry {geometry} is not among the bottom level's"),
        Some(Some(s)) => s,
    };
    let (indices, v) = match triangle(&source, primitive) {
        Ok(t) => t,
        Err(e) => return format!("triangle (geometry {geometry} primitive {primitive}): {e}"),
    };
    let instance: [f64; 12] = std::array::from_fn(|i| f64::from(f32::from_bits(found.d[i])));
    let world = v.map(|p| apply(&instance, p));
    let (o, d, t_min, t_max) = ([f(0), f(1), f(2)], [f(3), f(4), f(5)], f(6), f(7));
    let cpu = match intersect(o, d, world) {
        None => "no intersection".to_owned(),
        Some((t, b1, b2, clockwise)) => {
            // D3D12 decides the face in object space: an instance transform that mirrors does
            // not turn it round; the instance flag TRIANGLE_FRONT_COUNTERCLOCKWISE (0x2) does.
            let front = clockwise ^ (det3(&instance) < 0.0) ^ (found.d[13] >> 24 & 2 != 0);
            format!(
                "t {t:.6}{} (barycentrics {b1:.4}, {b2:.4}) {} face",
                if t < t_min || t > t_max { ", outside t min..t max" } else { "" },
                if front { "front" } else { "back" }
            )
        }
    };
    let p = |p: [f64; 3]| format!("({:.4}, {:.4}, {:.4})", p[0], p[1], p[2]);
    format!(
        "triangle (geometry {geometry} primitive {primitive}, indices {} {} {}; world-space vertices from title memory \
         as it holds them now) {} {} {}; CPU: {cpu}; query: t {} {} face",
        indices[0],
        indices[1],
        indices[2],
        p(world[0]),
        p(world[1]),
        p(world[2]),
        f32::from_bits(w[8]),
        if w[13] != 0 { "front" } else { "back" },
    )
}

/// Reads a `T` of title memory for the report, with no count of a read inside a buffer the
/// card owns: the count is of the layer's reads, and this one is the report's.
#[cfg(feature = "diagnostics")]
fn peek<T: Copy + Default>(at: u64) -> Option<T> {
    if at == 0 {
        return None;
    }
    let mut v = T::default();
    // SAFETY: `v` is plain data of that many bytes.
    let bytes = unsafe { std::slice::from_raw_parts_mut((&raw mut v).cast::<u8>(), size_of::<T>()) };
    crate::host::read_title(at as *const u8, bytes).then_some(v)
}

/// Triangle `p` of a geometry from title memory: its three indices and its vertices in the
/// bottom level's space (the geometry's Transform3x4 applied), or what failed.
#[cfg(feature = "diagnostics")]
fn triangle(s: &Source, p: u32) -> Result<([u32; 3], [[f64; 3]; 3]), String> {
    let triangles = if s.index_format == 0 { s.vertices / 3 } else { s.indices / 3 };
    if p >= triangles {
        return Err(format!("primitive {p} is past the geometry's {triangles} triangles"));
    }
    let unreadable = |at: u64| format!("indices at {at:#x} not readable");
    let i: [u32; 3] = match s.index_format {
        0 => [3 * p, 3 * p + 1, 3 * p + 2],
        57 => {
            let at = s.indices_at + 6 * u64::from(p);
            peek::<[u16; 3]>(at).ok_or_else(|| unreadable(at))?.map(u32::from)
        }
        42 => {
            let at = s.indices_at + 12 * u64::from(p);
            peek::<[u32; 3]>(at).ok_or_else(|| unreadable(at))?
        }
        53 => packed(s, p)?,
        other => return Err(format!("index format {other} not decoded")),
    };
    if component(s.vertex_format).is_none() {
        return Err(format!("vertex format {} not decoded", s.vertex_format));
    }
    // Format 16: its header, before the vertices ([`POSITIONS`]).
    let header = if s.vertex_format == 16 {
        let at = s.vertices_at.saturating_sub(HEADER);
        Some(peek::<[u32; 8]>(at).ok_or_else(|| format!("the format 16 header at {at:#x} not readable"))?)
    } else {
        None
    };
    let mut v = [[0.0; 3]; 3];
    for (c, &x) in i.iter().enumerate() {
        if x >= s.vertices {
            return Err(format!("indices {i:?}: {x} is past the geometry's {} vertices", s.vertices));
        }
        let at = s.vertices_at + s.stride * u64::from(x);
        let mut b = [0u8; 12];
        if at == 0 || !crate::host::read_title(at as *const u8, &mut b[..vertex_bytes(s.vertex_format) as usize]) {
            return Err(format!("indices {i:?}: vertex {x} at {at:#x} not readable"));
        }
        v[c] = match &header {
            Some(h) => {
                let d = |k: usize| u32::from_le_bytes([b[4 * k], b[4 * k + 1], b[4 * k + 2], b[4 * k + 3]]);
                quantised(h, d(0), d(1))
            }
            None => position(s.vertex_format, &b)
                .ok_or_else(|| format!("vertex format {} not decoded", s.vertex_format))?,
        };
    }
    if s.transform_at != 0 {
        let t = peek::<[f32; 12]>(s.transform_at)
            .ok_or_else(|| format!("the Transform3x4 at {:#x} not readable", s.transform_at))?;
        let m = t.map(f64::from);
        v = v.map(|x| apply(&m, x));
    }
    Ok((i, v))
}

/// Triangle `p` of a packed index buffer (format 53) from title memory, decoded as [`DECODE`]
/// decodes it, with the corner swap.
#[cfg(feature = "diagnostics")]
fn packed(s: &Source, p: u32) -> Result<[u32; 3], String> {
    let ib = s.indices_at;
    let unreadable = |at: u64| format!("packed indices: {at:#x} not readable");
    let [head, words] = peek::<[u32; 2]>(ib).ok_or_else(|| unreadable(ib))?;
    if p >= words {
        return Err(format!(
            "primitive {p} is past the packed buffer's {words} triangle dwords (decoded as 0 0 0, an inactive triangle)"
        ));
    }
    let first = ib + 12 + 16 * u64::from(head & 0x1_FFFF);
    let tri_at = first + 4 * u64::from(p);
    let tri = peek::<u32>(tri_at).ok_or_else(|| unreadable(tri_at))?;
    let record_at = ib + 12 + 16 * u64::from(tri >> 21);
    let record = peek::<[u32; 2]>(record_at).ok_or_else(|| unreadable(record_at))?;
    let base = u64::from((((record[0] >> 14) & 1) << 16) | (record[1] & 0xFFFF));
    let at = first + 4 * u64::from(words);
    let mut c = [tri & 0x7F, (tri >> 7) & 0x7F, (tri >> 14) & 0x7F];
    if s.swap {
        c.swap(0, 2);
    }
    let mut i = [0u32; 3];
    for (k, corner) in c.into_iter().enumerate() {
        let a = at + 2 * (base + u64::from(corner));
        i[k] = u32::from(peek::<u16>(a).ok_or_else(|| unreadable(a))?);
    }
    Ok(i)
}

/// A vertex position of a format [`component`] takes but 16 ([`quantised`]), from its bytes: x,
/// y, z, with D3D12's third component 0 for a two-component format (a fourth is not read).
#[cfg(feature = "diagnostics")]
fn position(format: u32, b: &[u8; 12]) -> Option<[f64; 3]> {
    let u16at = |i: usize| u16::from_le_bytes([b[2 * i], b[2 * i + 1]]);
    let float = |i: usize| f64::from(f32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]]));
    let float16 = |i: usize| half(u16at(i));
    let unorm16 = |i: usize| f64::from(u16at(i)) / 65535.0;
    let snorm16 = |i: usize| (f64::from(u16at(i) as i16) / 32767.0).max(-1.0);
    let unorm8 = |i: usize| f64::from(b[i]) / 255.0;
    let snorm8 = |i: usize| (f64::from(b[i] as i8) / 127.0).max(-1.0);
    let (n, c): (usize, &dyn Fn(usize) -> f64) = match format {
        6 => (3, &float),
        10 => (3, &float16),
        34 => (2, &float16),
        13 => (3, &snorm16),
        37 => (2, &snorm16),
        11 => (3, &unorm16),
        35 => (2, &unorm16),
        28 => (3, &unorm8),
        49 => (2, &unorm8),
        31 => (3, &snorm8),
        51 => (2, &snorm8),
        24 => {
            let w = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            return Some([0, 10, 20].map(|s| f64::from((w >> s) & 0x3FF) / 1023.0));
        }
        _ => return None,
    };
    Some(std::array::from_fn(|i| if i < n { c(i) } else { 0.0 }))
}

/// An IEEE half.
#[cfg(feature = "diagnostics")]
fn half(h: u16) -> f64 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((h >> 10) & 0x1F);
    let mantissa = f64::from(h & 0x3FF);
    sign * match exponent {
        0 => mantissa * 2f64.powi(-24),
        31 if mantissa == 0.0 => f64::INFINITY,
        31 => f64::NAN,
        e => (1.0 + mantissa / 1024.0) * 2f64.powi(e - 15),
    }
}

/// A 3x4 row-major affine transform applied to `p`.
#[cfg(feature = "diagnostics")]
fn apply(m: &[f64; 12], p: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|r| m[4 * r] * p[0] + m[4 * r + 1] * p[1] + m[4 * r + 2] * p[2] + m[4 * r + 3])
}

/// The determinant of a 3x4 transform's 3x3 part.
#[cfg(feature = "diagnostics")]
fn det3(m: &[f64; 12]) -> f64 {
    dot([m[0], m[1], m[2]], cross([m[4], m[5], m[6]], [m[8], m[9], m[10]]))
}

#[cfg(feature = "diagnostics")]
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[cfg(feature = "diagnostics")]
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[cfg(feature = "diagnostics")]
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// The ray `o + t d` against triangle `v` (Moller-Trumbore): t, the barycentrics of vertices
/// 1 and 2, and whether the corners run clockwise seen along the ray (D3D12's front face, in
/// its left-handed space, before the instance's flags); `None` where the ray's line passes
/// outside the triangle or along its plane.
#[cfg(feature = "diagnostics")]
fn intersect(o: [f64; 3], d: [f64; 3], v: [[f64; 3]; 3]) -> Option<(f64, f64, f64, bool)> {
    let (e1, e2) = (sub(v[1], v[0]), sub(v[2], v[0]));
    let p = cross(d, e2);
    let det = dot(e1, p);
    if det == 0.0 {
        return None;
    }
    let s = sub(o, v[0]);
    let b1 = dot(s, p) / det;
    let q = cross(s, e1);
    let b2 = dot(d, q) / det;
    if !(0.0..=1.0).contains(&b1) || b2 < 0.0 || b1 + b2 > 1.0 {
        return None;
    }
    // det = -d . (e1 x e2): positive when the corners run clockwise seen along d.
    Some((dot(e2, q) / det, b1, b2, det > 0.0))
}

// ---- the report ----

/// The positions' line of the report: the pool, the copies and arrays in
/// it, what was written, and what a replacement that reads positions counted
/// ([`POSITION_COUNTS_AT`], `delta` the counts buffer's dwords since the last report).
#[cfg(feature = "diagnostics")]
fn positions_report(frames: f64, delta: &[u32]) {
    let x: Vec<u64> = POS.iter().map(|v| v.swap(0, Ordering::Relaxed)).collect();
    let per = |i: usize| x[i] as f64 / frames;
    let mb = |b: u64| b as f64 / (1 << 20) as f64;
    let Some((size, used, most, copies, copy_bytes, triangles, arrays, array_bytes)) = ranges()
        .as_ref()
        .map(|p| (p.size, p.used, p.most, p.copies, p.copy_bytes, p.triangles, p.arrays, p.array_bytes))
    else {
        return;
    };
    let d = |i: u32| delta.get((POSITION_COUNTS_AT + i) as usize).copied().unwrap_or(0);
    let blocks: Vec<String> = ["site 1", "sites 2 and 5", "site 3", "sites 4 and 6"]
        .iter()
        .enumerate()
        .map(|(b, name)| {
            let b = 3 * b as u32;
            format!(
                "{name}: lanes {:.0}, with positions {:.0}, normals of length 0 {:.0}",
                f64::from(d(b)) / frames,
                f64::from(d(b + 1)) / frames,
                f64::from(d(b + 2)) / frames
            )
        })
        .collect();
    tracing::debug!(
        "  host ray tracing, vertex positions: pool {:.0} MB, {:.1} MB in use, at most {:.1} \
         MB; copies alive {copies} ({:.1} MB, {triangles} triangles), instance arrays alive {arrays} ({:.2} MB); per \
         frame: copies written {:.2} (in their own range again {:.2}) with {:.0} triangles, copies of a copy {:.2}, \
         copies refused (no room) {:.2}, instance arrays written {:.2}, arrays refused (no room: no host top level) \
         {:.2}, arrays made anew at another place for a top level that had one {:.2} (must be 0); instances whose bottom level has a copy {:.1}, whose bottom level has a host structure without one \
         {:.1}; read by replacements, lanes per frame: {}; at the facing test {:.0}, passing it {:.0}",
        mb(size),
        mb(used),
        mb(most),
        mb(copy_bytes),
        mb(array_bytes),
        per(X_WRITTEN),
        per(X_IN_PLACE),
        per(X_TRIANGLES),
        per(X_COPIED),
        per(X_REFUSED),
        per(X_ARRAYS),
        per(X_ARRAYS_REFUSED),
        per(X_ARRAYS_MOVED),
        per(X_WITH),
        per(X_WITHOUT),
        blocks.join("; "),
        f64::from(d(12)) / frames,
        f64::from(d(13)) / frames,
    );
}

/// Release builds: one line per report interval saying whether ray tracing saw the scene the
/// raster passes drew (BuildWatch audit, item B). Unresolved instances with a nonzero input
/// mask can lose geometry. Refused builds and builds without memory or a list leave
/// structures out. Diagnostics builds report the same counters in full ([`report`]).
#[cfg(not(feature = "diagnostics"))]
pub(crate) fn completeness(frames: f64) {
    use std::sync::atomic::AtomicU32;
    // The periodic report doubles as the stale-table sweep (VODKA v0.7.7
    // ran it from the host's once-per-second sweep).
    trim_live_tables();
    static LAST_MISSES: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
    let Some(ready) = made() else { return };
    let c: Vec<u64> = C.iter().map(|v| v.swap(0, Ordering::Relaxed)).collect();
    let refused: u64 = (0..Refusal::ALL.len()).map(|i| c[C_REFUSED + i]).sum();
    let reasons: Vec<String> = Refusal::ALL
        .iter()
        .enumerate()
        .filter(|(i, _)| c[C_REFUSED + i] > 0)
        .map(|(i, r)| format!("{} {}", r.name(), c[C_REFUSED + i]))
        .collect();
    // SAFETY: the counts buffer's persistent mapping (COUNTS_DWORDS dwords); shaders add to it
    // while it is read, so a count may be one behind.
    let [active, masked] = std::array::from_fn(|i| {
        let now = unsafe { (ready.counts_data as *const u32).add(MISS_AT + i).read_volatile() };
        now.wrapping_sub(LAST_MISSES[i].swap(now, Ordering::Relaxed))
    });
    let misses = active.wrapping_add(masked);
    if misses != 0 && crate::rtmiss::on() {
        // SAFETY: as above; the ring is the buffer's last dwords.
        let missed = (0..crate::rtmiss::RING as usize).map(|i| unsafe {
            let at = (ready.counts_data as *mut u64).byte_add(MISSED_AT as usize * 4).add(i);
            let name = at.read_volatile();
            at.write_volatile(0);
            name
        });
        crate::rtmiss::report(missed.collect(), missed_state);
    }
    let scratch: u64 = c[C_SCRATCH_NONE..=C_SCRATCH_UNALIGNED].iter().sum();
    let gaps = refused + c[C_NO_MEMORY] + c[C_NO_LIST] + c[C_COPY_WITHOUT] + c[C_BUILD_PINNED] + scratch
        + u64::from(misses);
    let per = |n: u64| n as f64 / frames.max(1.0);
    let line = format!(
        "ray tracing completeness per frame: builds {:.1}, top-level builds {:.1} (in {:.1} recordings, {:.1} \
         ordering barriers between builds, {:.1} prebuilt compaction copies); instances naming no host \
         structure {:.2} (nonzero mask {:.2}, already masked {:.2}); builds refused {:.2} ({}); \
         without memory {:.2}, without a list {:.2}; updates without a structure {:.2}",
        per(c[C_BUILDS]),
        per(c[C_TOPS]),
        per(c[C_TOP_BATCHES]),
        per(c[C_BUILD_BARRIERS]),
        per(c[C_PREBUILT_COPIES]),
        per(u64::from(misses)),
        per(u64::from(active)),
        per(u64::from(masked)),
        per(refused),
        if reasons.is_empty() { "none".to_owned() } else { reasons.join(", ") },
        per(c[C_NO_MEMORY]),
        per(c[C_NO_LIST]),
        per(c[C_UPDATE_WITHOUT]),
    );
    if gaps == 0 {
        tracing::info!(
            late_blas_rows = c[C_LATE_ROWS], unresolved_blas_rows = c[C_UNRESOLVED_ROWS],
            compact_unread_clones = c[C_COMPACT_UNREAD], compact_unstable = c[C_COMPACT_UNSTABLE], "{line}"
        );
    } else {
        // The per-frame rates can round a single gap to 0.00. Report raw
        // interval counts too so an active miss is distinguishable from a
        // masked instance, a refused build or an allocation failure.
        tracing::warn!(
            active_misses = active, masked_misses = masked, refused,
            late_blas_rows = c[C_LATE_ROWS], unresolved_blas_rows = c[C_UNRESOLVED_ROWS],
            no_memory = c[C_NO_MEMORY], no_list = c[C_NO_LIST],
            copies_without = c[C_COPY_WITHOUT], builds_pinned = c[C_BUILD_PINNED], scratch_refused = scratch,
            compact_unread_clones = c[C_COMPACT_UNREAD], compact_unstable = c[C_COMPACT_UNSTABLE], "{line}"
        );
    }
}

/// Counter values at the last report: the sites' cells, instance misses.
#[cfg(feature = "diagnostics")]
static LAST: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// The title's failed allocations of structure memory at the last report.
#[cfg(feature = "diagnostics")]
static FAILURES_SEEN: AtomicU64 = AtomicU64::new(0);

/// The report's lines (diagnostics): what the hooks built, refused and bound, and the counts
/// of the sites with a candidate body.
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    trim_live_tables();
    let c: Vec<u64> = C.iter().map(|v| v.swap(0, Ordering::Relaxed)).collect();
    let pc: Vec<Vec<u64>> = P.iter().map(|p| p.iter().map(|v| v.swap(0, Ordering::Relaxed)).collect()).collect();
    let declared = std::mem::take(&mut *DECLARED.lock().unwrap_or_else(|e| e.into_inner()));
    let per = |i: usize| c[i] as f64 / frames;
    let tier = TIER.load(Ordering::Relaxed);
    let Some(ready) = made() else {
        tracing::debug!(
            "  host ray tracing: not running (builder hooked {}, tier {}.{}); prebuilds answered by the console \
             library per frame {:.2}",
            crate::bvh::hooked(),
            tier / 10,
            tier % 10,
            per(C_PREBUILD_CONSOLE),
        );
        return;
    };
    let (alive, bytes, tops) = map_read().as_ref().map_or((0, 0, 0), |m| {
        (m.len(), m.values().map(|s| s.size).sum::<u64>(), m.values().filter(|s| s.top).count())
    });
    let refused: Vec<String> = Refusal::ALL
        .iter()
        .enumerate()
        .filter(|(i, _)| c[C_REFUSED + i] > 0)
        .map(|(i, r)| format!("{} {:.2}", r.name(), per(C_REFUSED + i)))
        .collect();
    // SAFETY: the counts buffer's mapping, COUNTS_DWORDS dwords; shaders add to it while it
    // is read (a count may be one behind).
    let now: Vec<u32> = unsafe {
        std::slice::from_raw_parts(ready.counts_data as *const u32, COUNTS_DWORDS as usize).to_vec()
    };
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.len() != now.len() {
        *last = vec![0; now.len()];
    }
    let delta: Vec<u32> = now.iter().zip(last.iter()).map(|(n, l)| n.wrapping_sub(*l)).collect();
    *last = now;
    let misses = delta[MISS_AT].wrapping_add(delta[MISS_AT + 1]);
    tracing::debug!(
        "  host ray tracing: instance misses per frame by input mask: nonzero {:.2}, already masked {:.2}; \
         CPU samples missing a BLAS pending on another list {:.2}",
        f64::from(delta[MISS_AT]) / frames.max(1.0),
        f64::from(delta[MISS_AT + 1]) / frames.max(1.0),
        FOREIGN_MISSES.swap(0, Ordering::Relaxed) as f64 / frames.max(1.0),
    );
    let leaves: Vec<u64> = LEAVES[0].iter().map(|v| v.swap(0, Ordering::Relaxed)).collect();
    let all: Vec<u64> = LEAVES[1].iter().map(|v| v.load(Ordering::Relaxed)).collect();
    let lp = |k: usize| format!("{:.1} ({})", leaves[k] as f64 / frames, all[k]);
    tracing::debug!(
        "  host ray tracing (tier {}.{}), per frame: builds {:.2}, updates {:.2}, top-level builds \
         {:.2} (the table of the bottom levels made again {:.2} times), rehydrates {:.2}, copies {:.2}, rehydrates in the range of the structure they replace {:.2}, packed index buffers decoded {:.2}, quantised \
         (format 16) geometries decoded {:.2} with {:.0} vertices; updates without a structure (full builds) {:.2}, \
         copies without a source {:.2}; refused: {}; instances naming no host structure {:.1}; structures alive \
         {alive} ({tops} top levels), {:.1} MB; the layer's scratch at most {:.1} MB a call; frees {:.2} of a structure, {:.2} \
         of other memory; no buffer {:.2}, not one of our lists {:.2}; rehydrated leaves' opaque bit against \
         their geometry's flag, per frame (since the start): structures read {}, leaves {}, opaque {}, differing \
         {} of which leaf opaque and geometry not {} and geometry opaque and leaf not {}, naming no geometry {}; \
         structures not read: unreadable {}, in a buffer the card owns {}, decoder dispatches saved per frame {:.2}",
        tier / 10,
        tier % 10,
        per(C_BUILDS),
        per(C_UPDATES),
        per(C_TOPS),
        TABLES.swap(0, Ordering::Relaxed) as f64 / frames,
        per(C_REHYDRATES),
        per(C_COPIES),
        per(C_IN_PLACE),
        per(C_DECODED),
        per(C_POSITIONS),
        per(C_POSITION_VERTICES),
        per(C_UPDATE_WITHOUT),
        per(C_COPY_WITHOUT),
        if refused.is_empty() { "none".to_owned() } else { refused.join(", ") },
        f64::from(misses) / frames,
        bytes as f64 / (1 << 20) as f64,
        SCRATCH_MOST.load(Ordering::Relaxed) as f64 / (1 << 20) as f64,
        per(C_FREED),
        per(C_FREED_OTHER),
        per(C_NO_MEMORY),
        per(C_NO_LIST),
        lp(L_STRUCTURES),
        lp(L_LEAVES),
        lp(L_OPAQUE),
        format!(
            "{:.1} ({})",
            (leaves[L_LEAF_ONLY] + leaves[L_GEOMETRY_ONLY]) as f64 / frames,
            all[L_LEAF_ONLY] + all[L_GEOMETRY_ONLY]
        ),
        lp(L_LEAF_ONLY),
        lp(L_GEOMETRY_ONLY),
        lp(L_NO_GEOMETRY),
        lp(L_UNREADABLE),
        lp(L_TAKEN),
        DECODES_REUSED.swap(0, Ordering::Relaxed) as f64 / frames,
    );
    {
        let (leases, leased, slabs, slab_bytes, own) = slab_counts();
        let mb = |b: u64| b as f64 / (1 << 20) as f64;
        tracing::debug!(
            "  host ray tracing, prebuilt structures (rehydrated, ended with their memory): ranges held {leases} ({:.1} MB) \
             in {slabs} buffers of the layer's ({:.1} MB; of them {own} of one structure); per frame: buffers made \
             {:.2}, released {:.2}; structures ended with their memory {:.2} (of them in no such buffer {:.2}); \
             rehydrates at an address where a structure stands {:.2}; instances of top-level builds naming a \
             structure ended with its memory {:.2} (must be 0)",
            mb(leased),
            mb(slab_bytes),
            per(C_SLABS_MADE),
            per(C_SLABS_RELEASED),
            per(C_ENDED_WITH_MEMORY),
            per(C_ENDED_UNLEASED),
            per(C_REHYDRATE_OVER),
            per(C_NAMED_ENDED),
        );
    }
    {
        let t: [u64; 3] = std::array::from_fn(|i| TRANSFORM_CHECK[i].swap(0, Ordering::Relaxed));
        let check = format!(
            "checked at the list's submission: the same as at the call {:.1}, changed since the call {:.1} (must be \
             0), not readable {:.1}",
            t[T_SAME] as f64 / frames,
            t[T_CHANGED] as f64 / frames,
            t[T_UNREADABLE] as f64 / frames
        );
        tracing::debug!(
            "  host ray tracing, geometry transforms per frame: {:.1} put in the lists' upload memory as the title's \
             bytes at its build and rehydrate calls ({:.1} KB); {check}",
            per(C_TRANSFORMS),
            per(C_TRANSFORMS) * 48.0 / 1024.0,
        );
    }
    let (prebuild_hits, prebuild_asked) = prebuild_counts();
    tracing::debug!(
        "  host ray tracing, prebuild sizes per frame (LARP_RT_BATCH_OPT {}): {:.2} answered from those kept, {:.2} \
         asked of the driver",
        if batch_opt() { "on" } else { "off" },
        prebuild_hits as f64 / frames,
        prebuild_asked as f64 / frames,
    );
    let [host_slots, empty_slots, retired, run, unready, dispatches, none_shown] = heap_counts();
    tracing::debug!(
        "  host ray tracing: structures in view-heap slots (since the start): slots showing a host top level \
         {host_slots}, the empty one {empty_slots}; made while the host side was not ready {unready}; remakes after \
         a build retired {retired}, run {run}; dispatches of programs that pick structures from the heap \
         {dispatches}, with no slot showing one {none_shown}"
    );
    {
        let mut unbuilt = std::mem::take(&mut *UNBUILT.lock().unwrap_or_else(|e| e.into_inner()));
        unbuilt.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let walks = {
            let text: Vec<String> = unbuilt.iter().map(|u| format!("{} {:.2}", u.0, u.1 as f64 / frames)).collect();
            if text.is_empty() { "none".to_owned() } else { text.join(", ") }
        };
        let mb = |i: usize| c[i] as f64 / (1 << 20) as f64;
        tracing::debug!(
            "  host ray tracing, the title's calls per frame: builds {:.2}, rehydrates {:.2}, copies {:.2}; \
             compaction copies {:.2} \
             ({:.2} MB compacted to {:.2} MB over these frames), compaction copies made as clones: source without \
             ALLOW_COMPACTION {:.2}, kept whole {:.2}, its compacted size not read back yet {:.2}; updates of a structure whose update \
             before left another compacted size than its build's {:.2} (taken to be 0); copies of another mode {:.2}; the \
             title's asks for a compacted size {:.2}, given (copied into its readback) {:.2}, not given: structure \
             without ALLOW_COMPACTION {:.2}, no post-build buffer {:.2}, destination with no copy the title reads \
             {:.2}, the rest (no host structure built) {:.2}; asks of another type {:.2}; dispatches of programs \
             that walk the console's structures, which nothing builds: {}",
            per(C_CALL_BUILDS),
            per(C_CALL_REHYDRATES),
            per(C_CALL_COPIES),
            per(C_COMPACTED),
            mb(C_COMPACTED_FROM),
            mb(C_COMPACTED_TO),
            per(C_COMPACT_UNFLAGGED),
            per(C_COMPACT_WHOLE),
            per(C_COMPACT_UNREAD),
            per(C_UPDATE_RESIZED),
            per(C_COPY_OTHER_MODE),
            per(C_POST_ASKED),
            per(C_POST_GIVEN),
            per(C_POST_UNFLAGGED),
            per(C_POST_NO_BUFFER),
            per(C_POST_NO_COPY),
            c[C_POST_ASKED]
                .saturating_sub(c[C_POST_GIVEN] + c[C_POST_UNFLAGGED] + c[C_POST_NO_BUFFER] + c[C_POST_NO_COPY])
                as f64
                / frames,
            per(C_POST_OTHER_TYPE),
            walks,
        );
    }
    {
        let zero: Vec<String> = Refusal::ALL
            .iter()
            .enumerate()
            .filter(|(i, _)| c[C_PREBUILD_ZERO + i] > 0)
            .map(|(i, r)| format!("{} {:.2}", r.name(), per(C_PREBUILD_ZERO + i)))
            .collect();
        tracing::debug!(
            "  host ray tracing, the title's prebuilds per frame: answered with the host's sizes, bottom levels \
             {:.2}, top levels {:.2}; answered 0 (the title allocates and builds nothing): {}; by the console \
             library {:.2}; with a stream description {:.2}",
            per(C_PREBUILD_BOTTOM),
            per(C_PREBUILD_TOP),
            if zero.is_empty() { "none".to_owned() } else { zero.join(", ") },
            per(C_PREBUILD_CONSOLE),
            per(C_PREBUILD_STREAM),
        );
    }
    {
        let (arena, arena_bytes, other, other_bytes) = block_counts();
        let mb = |b: u64| b as f64 / (1 << 20) as f64;
        let failed = crate::bvh::alloc_failures();
        let failed_delta = failed.map(|n| n.saturating_sub(FAILURES_SEEN.swap(n, Ordering::Relaxed)));
        tracing::debug!(
            "  host ray tracing, the title's structure memory (host buffers named by their card address): blocks \
             alive, the arena's {arena} ({:.1} MB), the others' (top levels, cube, quad) {other} ({:.1} MB); per \
             frame: blocks made {:.2}, released {:.2}, made by the title's function for want of a buffer {:.2}; \
             builds and copies refused: the host's size larger than the range the title gave {:.2} (must be 0), at an \
             address in no range the title handed out {:.2}; frees of an address neither a range of the arena nor \
             a block {:.2}; structure buffers kept aside for meeting streamed memory's range {:.2}, met it when it \
             was reserved {} (must be 0); the title's failed allocations {}; builds refused for their scratch in \
             the title's buffer: none named {:.2}, not memory the card owns {:.2}, smaller than the host's need \
             {:.2}, a host address not on 256 bytes {:.2} (all must be 0)",
            mb(arena_bytes),
            mb(other_bytes),
            per(C_BLOCKS_MADE),
            per(C_BLOCKS_RELEASED),
            per(C_BLOCKS_TITLE),
            per(C_LARGER),
            per(C_UNPLACED),
            per(C_FREED_NEITHER),
            per(C_ASIDE),
            MET_AT_OPEN.load(Ordering::Relaxed),
            match (failed, failed_delta) {
                (Some(n), Some(d)) => format!("{:.2} per frame ({n} since the start)", d as f64 / frames),
                _ => "not known for this build".to_owned(),
            },
            per(C_SCRATCH_NONE),
            per(C_SCRATCH_NOT_OWNED),
            per(C_SCRATCH_SHORT),
            per(C_SCRATCH_UNALIGNED),
        );
    }
    for (class, what) in [(Class::Positions, "the positions' pool"), (Class::Structures, "blocks of the title's structure memory")] {
        let n = crate::sparse::counts(class);
        let mb = |b: u64| b as f64 / (1 << 20) as f64;
        tracing::debug!(
            "  host ray tracing, {what} as reserved buffers mapped where they are used (tiled resources tier {}): \
             reserved buffers alive {} ({:.1} MB reserved, {:.1} MB with memory, {} chunks mapped); per frame: \
             chunks mapped {:.2}, unmapped {:.2}; since the start: spans refused for want of heap memory {} (must \
             be 0), buffers made whole in place of reserved ones {}",
            n.tier,
            n.buffers,
            mb(n.reserved),
            mb(n.held),
            n.mapped,
            n.maps as f64 / frames,
            n.unmaps as f64 / frames,
            n.refused,
            n.whole,
        );
    }
    positions_report(frames, &delta);
    {
        let mut m = MISMATCHED.lock().unwrap_or_else(|e| e.into_inner());
        let said = m.1;
        if m.0.len() > said {
            tracing::debug!(
                "  host ray tracing, rehydrated structures whose leaves' opaque bit differs from their geometry's \
                 flag (the first {MISMATCHED_KEPT}):\n{}",
                m.0[said..].join("\n")
            );
            m.1 = m.0.len();
        }
    }
    // Per program: its bindings, then each site's agreement.
    let mut programs = Vec::new();
    let mut examples: Vec<String> = Vec::new();
    for (k, n) in pc.iter().enumerate() {
        let Some(hash) = larp_shader::emit::sites::program_hash(k) else { break };
        let mut sites = Vec::new();
        for s in 0..larp_shader::emit::sites::sites_listed() {
            let Some((h, site, of, entry)) = larp_shader::emit::sites::counter_site(s) else { break };
            if h != hash {
                continue;
            }
            // Numbered from 1, as the design numbers them, with the entry offset.
            let label = format!("site {} of {of} (E {entry:#x})", site + 1);
            let cell = |i: usize| delta.get(4 * s + i).copied().unwrap_or(0);
            // (a site without a candidate body counts nothing)
            if !larp_shader::emit::sites::has_body(s) {
                continue;
            }
            // The structure slot the site's view is bound at (`structure` keys by it).
            let view = larp_shader::emit::sites::view_slot(s as u32).unwrap_or(0) as usize;
            // (lanes traced, candidates, commits, committed hits)
            let lanes = cell(0);
            if lanes == 0 {
                continue;
            }
            let per = |i: usize| f64::from(cell(i)) / f64::from(lanes);
            sites.push(format!(
                "{label} (candidate body): {lanes} lanes traced, {} candidates ({:.2} per lane), {} commits ({:.2} per lane), committed hits {:.2}%",
                cell(1),
                per(1),
                cell(2),
                per(2),
                100.0 * per(3)
            ));
            examples.extend(samples(ready.counts_data as *mut u32, k, hash, s, view, &label));
        }
        if n.iter().all(|&v| v == 0) && sites.is_empty() {
            continue;
        }
        let per = |i: usize| n[i] as f64 / frames;
        programs.push(format!(
            "{hash:016x}: structure views bound to a host top level {:.2}, to the empty one {:.2}, dispatches \
             dropped before the host side was ready {:.2}, bound with its walks {:.2}; sites with a candidate \
             body (lanes over these frames): {}",
            per(P_BOUND_HOST),
            per(P_BOUND_EMPTY),
            per(P_DROPPED),
            per(P_WALKS_BOUND),
            if sites.is_empty() { "none".to_owned() } else { sites.join("; ") }
        ));
    }
    for (hash, n) in &declared {
        let per = |i: usize| n[i] as f64 / frames;
        programs.push(format!(
            "{hash}: (a replacement with declared structure views) structure views bound to a host top level \
             {:.2}, to the empty one {:.2}, dispatches dropped before the host side was ready {:.2}",
            per(P_BOUND_HOST),
            per(P_BOUND_EMPTY),
            per(P_DROPPED),
        ));
    }
    tracing::debug!(
        "  host ray tracing, query programs per frame: {}",
        if programs.is_empty() { "none".to_owned() } else { programs.join(" | ") }
    );
    if !examples.is_empty() {
        tracing::debug!("  host ray tracing, committed hits' samples (lanes since the last report):\n{}", examples.join("\n"));
    }
}

// ---- `LARP_RT_TL_REFIT` ----
//
// Adapted from larp-more-better v0.6.3 (`crates/larp-gpu/src/rt.rs`: `Refit`,
// `refit_plan`, `tl_refit_every`, `refit_on_from`, `refit_every_from`;
// GPL-3.0-or-later), on Tequila's generation map: a top level the title
// builds again from scratch (some 24 a frame in combat) is built with
// `ALLOW_UPDATE` and, while nothing else touched it, updated in place
// (`PERFORM_UPDATE`) instead, with a full build every
// `LARP_RT_TL_REFIT_EVERY` builds (default 8) so traversal quality never
// drifts. The update still passes [`resolved_build_flags`]' legality checks
// ([`update_compatible`]: same level, built with `ALLOW_UPDATE`, same flags
// and same instance count), and any refusal is a plain full build.

/// A top level built for refits: the generation its last build published at
/// the destination, its updates since its last full build, and the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TlRefit {
    build: u64,
    updates: u32,
    frame: u64,
    /// Its instances' active set ([`instance_activity`]).
    activity: u64,
}

/// By destination: the top levels built for refits.
static TL_REFITS: Mutex<Option<HashMap<u64, TlRefit>>> = Mutex::new(None);

/// Top-level builds made for refits since the start: `[full, updates]`.
pub(crate) static TL_REFIT_BUILDS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Destinations kept at most: a title that moves its top levels around
/// leaves entries no build matches again.
const TL_REFITS_KEPT: usize = 4096;

fn tl_refit_get(dest: u64) -> Option<TlRefit> {
    TL_REFITS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&dest).copied())
}

/// After a top level built for refits is published at `dest` as generation
/// `build` with the active set `activity` (`None`: either unknown, and no
/// later build updates it), with `updates` updates since its last full build.
fn tl_refit_note(dest: u64, built: Option<(u64, u64)>, updates: u32) {
    let mut m = TL_REFITS.lock().unwrap_or_else(|e| e.into_inner());
    let m = m.get_or_insert_with(HashMap::new);
    match built {
        Some((build, activity)) => {
            if m.len() >= TL_REFITS_KEPT && !m.contains_key(&dest) {
                m.clear();
            }
            m.insert(dest, TlRefit { build, updates, frame: crate::frame::current(), activity });
        }
        None => {
            m.remove(&dest);
        }
    }
}

/// Whether generation `build` stands at `dest`: submitted, with no pending
/// writer recorded after it.
fn standing_is(dest: u64, build: u64) -> bool {
    map_read().as_ref().and_then(|m| m.get(&dest)).and_then(|v| v.standing()).is_some_and(|g| g.build == build)
}

/// What [`tl_refit_plan`] decides a top-level build by.
#[derive(Clone, Copy, Debug)]
struct TlRefitCandidate {
    /// The refit state of the destination, only where the generation standing
    /// there is the one its last build published (nothing else wrote it).
    state: Option<TlRefit>,
    /// The new build's instances' active set (`None`: could not be read).
    activity: Option<u64>,
    frame: u64,
    every: u32,
    /// Built at its destination in the title's structure memory (not a slab).
    block: bool,
    /// The structure there: its address, level, whether it takes updates, and
    /// whether the update is ordered after it (recorded earlier in this list,
    /// or submitted with nothing pending).
    standing: Option<(u64, bool, bool, bool)>,
    dest: u64,
    /// The title's flags for the build.
    title_flags: u32,
    /// The title asks for its compacted size.
    posts: bool,
    /// Scratch bytes `(full build, update)`.
    scratch: (u64, u64),
}

/// The updates since the last full build the update would make (`Some`), or
/// `None`: a full build.
fn tl_refit_plan(c: &TlRefitCandidate) -> Option<u32> {
    let state = c.state?;
    let (gpu, top, updatable, ordered) = c.standing?;
    let fits = c.block
        && gpu == c.dest
        && top
        && updatable
        && ordered
        // Built recently: a top level the title left alone for frames may
        // lie in memory it has reused since.
        && (state.frame..=state.frame.saturating_add(2)).contains(&c.frame)
        && state.updates.saturating_add(1) < c.every
        // No compaction or its size asked: an update answers neither alike.
        && c.title_flags & (ALLOW_COMPACTION | PERFORM_UPDATE) == 0
        && !c.posts
        // The title sized its scratch for a full build.
        && c.scratch.1 != 0 && c.scratch.1 <= c.scratch.0
        // D3D12 and Vulkan forbid an update to change which instances are
        // active (an instance the translation pass finds no bottom level
        // for is made inactive, its structure null).
        && c.activity == Some(state.activity);
    fits.then(|| state.updates + 1)
}

/// CPU readers of one immutable, sorted (name, GPU address) snapshot.
/// Adjacent instances of the same mesh need just one search, including
/// misses. Never carry a result into a different snapshot.
fn instance_rows(table: &[u64]) -> impl FnMut(u64) -> Option<usize> + '_ {
    let (rows, _) = table.as_chunks::<2>();
    let (mut last, mut found) = (0, None);
    move |name| {
        if name != last {
            found = rows.binary_search_by_key(&name, |pair| pair[0]).ok();
            last = name;
        }
        found
    }
}

/// The active set of a top level's instances: a hash of, per instance of
/// `descs` (the title's 64-byte descriptions), whether the translation pass
/// ([`INSTANCES`]) leaves it a bottom level: its title address (at +56) is
/// not null and is in `table` (title, host) pairs sorted by title address.
fn instance_activity(descs: &[u8], table: &[u64]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut row = instance_rows(table);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let mut word = 0u64;
    let mut count = 0usize;
    for d in descs.chunks_exact(64) {
        let bottom = u64::from_le_bytes(d[56..64].try_into().unwrap_or_default());
        let active = bottom != 0 && row(bottom).is_some();
        word |= u64::from(active) << (count % 64);
        count += 1;
        if count.is_multiple_of(64) {
            word.hash(&mut h);
            word = 0;
        }
    }
    word.hash(&mut h);
    count.hash(&mut h);
    h.finish()
}

/// `flags` of a top level built for refits: with `ALLOW_UPDATE`.
fn tl_refit_flags(top: bool, flags: u32, on: bool) -> u32 {
    if top && on { flags | ALLOW_UPDATE } else { flags }
}

/// `LARP_RT_TL_REFIT` (on by default under Wine, off on native Windows; `1`, `on`, `true` or
/// `yes` turns it on, `0`, `off`, `false` or `no` turns it off): the builds between full builds,
/// `LARP_RT_TL_REFIT_EVERY` (default 8). On native Windows drivers `ALLOW_UPDATE` costs a fast
/// build about half a millisecond per top level, and a refit from a stale instance snapshot is
/// not safe, so refits stay opt-in there. Default adapted from larp-more-better v0.6.3
/// (`rt.rs`, `tl_refit_every`/`refit_on_from`), GPL-3.0-or-later.
fn tl_refit_every() -> Option<u32> {
    static EVERY: OnceLock<Option<u32>> = OnceLock::new();
    *EVERY.get_or_init(|| {
        // Synthetic refits cannot override the full-build safety policy.
        let on = !vendor::full_tlas_builds()
            && tl_refit_on_from(std::env::var("LARP_RT_TL_REFIT").ok().as_deref(), crate::host::on_wine());
        let every = tl_refit_every_from(std::env::var("LARP_RT_TL_REFIT_EVERY").ok().as_deref());
        tracing::info!(
            on,
            every,
            "host ray tracing: top levels refit (LARP_RT_TL_REFIT): updated in place while their description holds,              a full build every {every}"
        );
        (on && every > 1).then_some(every)
    })
}

/// `LARP_RT_TL_REFIT`: an explicit on or off wins; anything else falls back to `wine`.
fn tl_refit_on_from(value: Option<&str>, wine: bool) -> bool {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true" | "yes") => true,
        Some("0" | "off" | "false" | "no") => false,
        _ => wine,
    }
}

fn tl_refit_every_from(value: Option<&str>) -> u32 {
    value.and_then(|v| v.trim().parse::<u32>().ok()).map_or(8, |n| n.clamp(1, 1000))
}

/// Checks whether an existing structure `(top, updatable, build_flags, geom_sig)` can legally be
/// updated in place with `PERFORM_UPDATE` (`flags` and `geom_sig`; larp #5464).
#[inline]
fn update_compatible(existing: (bool, bool, u32, u64), top: bool, flags: u32, geom_sig: u64) -> bool {
    // The host-specific compaction rule is applied in `resolved_build_flags`.
    let mask = !(PERFORM_UPDATE | ALLOW_COMPACTION);
    existing.0 == top && existing.1 && (existing.2 & mask) == (flags & mask) && existing.3 == geom_sig
}

/// Stable signature of an RT structure's geometry/instance layout for validating in-place
/// `PERFORM_UPDATE` compatibility (larp #5464).
fn geom_signature(top: bool, count: u32, geometries: &[D3D12_RAYTRACING_GEOMETRY_DESC]) -> u64 {
    use std::hash::{Hash, Hasher};
    // Level is checked separately. For a TLAS the only layout key is the
    // instance count, so compare it exactly and skip hashing on every build.
    if top {
        return u64::from(count);
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    top.hash(&mut h);
    count.hash(&mut h);
    if !top {
        geometries.len().hash(&mut h);
        for d in geometries {
            d.Type.0.hash(&mut h);
            d.Flags.0.hash(&mut h);
            if d.Type == D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES {
                // SAFETY: `d.Type` is `D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES`.
                let t = unsafe { d.Anonymous.Triangles };
                t.VertexFormat.0.hash(&mut h);
                t.VertexCount.hash(&mut h);
                t.IndexFormat.0.hash(&mut h);
                t.IndexCount.hash(&mut h);
                (t.Transform3x4 != 0).hash(&mut h);
            } else if d.Type == D3D12_RAYTRACING_GEOMETRY_TYPE_PROCEDURAL_PRIMITIVE_AABBS {
                // SAFETY: `d.Type` is `D3D12_RAYTRACING_GEOMETRY_TYPE_PROCEDURAL_PRIMITIVE_AABBS`.
                let a = unsafe { d.Anonymous.AABBs };
                a.AABBCount.hash(&mut h);
            }
        }
    }
    h.finish()
}

#[cfg(test)]
mod meshlet_bounds_tests {
    #[test]
    fn decode_and_positions_shaders_compile() {
        use super::{D3DCompile, DECODE, ID3DBlob, INSTANCES, PCSTR, POSITIONS, s};

        for (name, src) in [("DECODE", DECODE), ("POSITIONS", POSITIONS), ("INSTANCES", INSTANCES)] {
            let mut code: Option<ID3DBlob> = None;
            let mut errors: Option<ID3DBlob> = None;
            // SAFETY: static source string and entry/target literals live for the call.
            let res = unsafe {
                D3DCompile(
                    src.as_ptr().cast(),
                    src.len(),
                    PCSTR::null(),
                    None,
                    None,
                    s!("main"),
                    s!("cs_5_1"),
                    0,
                    0,
                    &mut code,
                    Some(&mut errors),
                )
            };
            assert!(res.is_ok(), "{name} shader failed to compile: {res:?}");
            let blob = code.expect("compiled DXBC blob");
            // SAFETY: valid COM blob returned by D3DCompile.
            assert!(unsafe { blob.GetBufferSize() } > 0);
        }
    }

    #[test]
    fn decode_and_positions_enforce_bounds_and_nan_sanitize_on_gpu() {
        run_gpu_passes(false);
    }

    #[test]
    #[ignore = "offline D3D12 timestamp comparison, run alone with --nocapture"]
    fn benchmark_instance_lookup() {
        run_gpu_passes(true);
    }

    fn run_gpu_passes(benchmark: bool) {
        use super::{DECODE, DECODE_ROOT, POSITIONS, POSITIONS_ROOT, Pass, TRIANGLES_ROOT, paired_triangles, pass};
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;

        let Some(host) = crate::host::host() else {
            assert!(!benchmark, "timestamp comparison needs a D3D12 host");
            eprintln!("skipped: no host GPU here");
            return;
        };
        let decode = pass(&host.device, "test decode", DECODE, &DECODE_ROOT)
            .expect("DECODE PSO");
        let positions = pass(&host.device, "test positions", POSITIONS, &POSITIONS_ROOT)
            .expect("POSITIONS PSO");

        let queue_desc = D3D12_COMMAND_QUEUE_DESC {
            Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
            ..Default::default()
        };
        // SAFETY: standalone D3D12 objects created on the live host device for this test.
        let (queue, alloc, list, fence): (
            ID3D12CommandQueue,
            ID3D12CommandAllocator,
            ID3D12GraphicsCommandList,
            ID3D12Fence,
        ) = unsafe {
            let q = host.device.CreateCommandQueue(&queue_desc).unwrap();
            let a = host
                .device
                .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)
                .unwrap();
            let l: ID3D12GraphicsCommandList = host
                .device
                .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &a, None)
                .unwrap();
            l.Close().unwrap();
            let f = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            (q, a, l, f)
        };

        let make_buf = |heap_type: D3D12_HEAP_TYPE,
                        size: u64,
                        flags: D3D12_RESOURCE_FLAGS,
                        state: D3D12_RESOURCE_STATES|
         -> ID3D12Resource {
            let heap = D3D12_HEAP_PROPERTIES { Type: heap_type, ..Default::default() };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: size,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                Flags: flags,
                ..Default::default()
            };
            let mut out: Option<ID3D12Resource> = None;
            // SAFETY: valid buffer creation parameters.
            unsafe {
                host.device
                    .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut out)
                    .unwrap();
            }
            out.unwrap()
        };

        // Only time the instance dispatch, with input and table in device
        // memory. The normal correctness tests require no timestamp support.
        let mut stamps: Option<ID3D12QueryHeap> = None;
        if benchmark {
            let desc = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 };
            // SAFETY: valid heap description and writable output.
            unsafe { host.device.CreateQueryHeap(&desc, &mut stamps) }.unwrap();
        }
        let ticks = std::cell::Cell::new(0u64);
        let mut fence_val = 0u64;
        let mut dispatch = |p: &Pass, input: &[u8], constants: &[u32], out_len: usize, srvs: &[u64], uavs: &[u64], rows: u32| {
            let in_size = input.len().max(256) as u64;
            let out_size = out_len.max(256) as u64;
            let upload = make_buf(
                D3D12_HEAP_TYPE_UPLOAD,
                in_size,
                D3D12_RESOURCE_FLAG_NONE,
                D3D12_RESOURCE_STATE_GENERIC_READ,
            );
            let poison = make_buf(
                D3D12_HEAP_TYPE_UPLOAD,
                out_size,
                D3D12_RESOURCE_FLAG_NONE,
                D3D12_RESOURCE_STATE_GENERIC_READ,
            );
            let output = make_buf(
                D3D12_HEAP_TYPE_DEFAULT,
                out_size,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                D3D12_RESOURCE_STATE_COPY_DEST,
            );
            let readback = make_buf(
                D3D12_HEAP_TYPE_READBACK,
                out_size + if benchmark { 16 } else { 0 },
                D3D12_RESOURCE_FLAG_NONE,
                D3D12_RESOURCE_STATE_COPY_DEST,
            );
            let local = benchmark.then(|| make_buf(
                D3D12_HEAP_TYPE_DEFAULT, in_size, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST,
            ));
            // SAFETY: mapped CPU pointers match buffer sizes; command list submitted and awaited before readback.
            unsafe {
                let mut ptr = std::ptr::null_mut();
                upload.Map(0, None, Some(&mut ptr)).unwrap();
                std::ptr::write_bytes(ptr.cast::<u8>(), 0, in_size as usize);
                std::ptr::copy_nonoverlapping(input.as_ptr(), ptr.cast::<u8>(), input.len());
                upload.Unmap(0, None);

                let mut pptr = std::ptr::null_mut();
                poison.Map(0, None, Some(&mut pptr)).unwrap();
                std::ptr::write_bytes(pptr.cast::<u8>(), 0xEE, out_size as usize);
                poison.Unmap(0, None);

                alloc.Reset().unwrap();
                list.Reset(&alloc, Some(&p.pso)).unwrap();
                if let Some(local) = &local {
                    list.CopyBufferRegion(local, 0, &upload, 0, in_size);
                    list.ResourceBarrier(&[crate::host::transition(
                        local, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                    )]);
                }
                list.CopyBufferRegion(&output, 0, &poison, 0, out_size);
                list.ResourceBarrier(&[crate::host::transition(
                    &output,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                )]);
                list.SetComputeRootSignature(&p.root);
                list.SetComputeRoot32BitConstants(
                    0,
                    constants.len() as u32,
                    constants.as_ptr().cast(),
                    0,
                );
                for (i, offset) in srvs.iter().enumerate() {
                    list.SetComputeRootShaderResourceView(1 + i as u32, local.as_ref().unwrap_or(&upload).GetGPUVirtualAddress() + offset);
                }
                for (i, offset) in uavs.iter().enumerate() {
                    list.SetComputeRootUnorderedAccessView(1 + (srvs.len() + i) as u32, output.GetGPUVirtualAddress() + offset);
                }
                if let Some(heap) = &stamps {
                    list.EndQuery(heap, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                    list.Dispatch(constants[0].div_ceil(64), rows, 1);
                    list.EndQuery(heap, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                    list.ResolveQueryData(heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &readback, out_size);
                } else {
                    let groups = if rows == 2 { constants[12] / 64 } else { 1 };
                    list.Dispatch(groups, rows, 1);
                }
                list.ResourceBarrier(&[crate::host::transition(
                    &output,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                )]);
                list.CopyBufferRegion(&readback, 0, &output, 0, out_size);
                list.Close().unwrap();

                let cmd: ID3D12CommandList = windows::core::Interface::cast(&list).unwrap();
                queue.ExecuteCommandLists(&[Some(cmd)]);
                fence_val += 1;
                queue.Signal(&fence, fence_val).unwrap();
                while fence.GetCompletedValue() < fence_val {
                    std::thread::yield_now();
                }

                let mut rptr = std::ptr::null_mut();
                readback.Map(0, None, Some(&mut rptr)).unwrap();
                if benchmark {
                    let ptr = rptr.cast::<u8>().add(out_size as usize).cast::<u64>();
                    ticks.set(ptr.add(1).read() - ptr.read());
                }
                let mut res = vec![0u8; out_len];
                std::ptr::copy_nonoverlapping(rptr.cast::<u8>(), res.as_mut_ptr(), out_len);
                readback.Unmap(0, None);
                res
            }
        };
        let instances = pass(&host.device, "test instances", super::INSTANCES, &super::INSTANCES_ROOT)
            .expect("INSTANCES PSO");
        let mut run_instances = |input: &[u8], constants: &[u32], len, srvs: &[u64], uavs: &[u64]| {
            let mut padded = input.to_vec();
            let mut roots = srvs.to_vec();
            roots.push(padded.len() as u64);
            padded.extend_from_slice(&0u32.to_le_bytes());
            dispatch(&instances, &padded, constants, len, &roots, uavs, 1)
        };
        if benchmark {
            // SAFETY: the queue lives for the test.
            let hz = unsafe { queue.GetTimestampFrequency() }.unwrap();
            super::instance_index::benchmark(hz, |input, constants, len, srvs, uavs| {
                let bytes = run_instances(input, constants, len, srvs, uavs);
                (bytes, ticks.get())
            });
            return;
        }
        super::instance_index::check_dispatch(|input, constants, len, srvs, uavs| {
            run_instances(input, constants, len, srvs, uavs)
        });
        // Empty original table, one active late instance. Exercise both
        // a title allocation (name == GPU VA) and a translated slab VA.
        for gpu in [0x1234_5600u64, 0x2_0000_0400] {
            let name = 0x1234_5600u64;
            let mut input = vec![0u8; 80];
            input[51] = 0xff;
            input[56..64].copy_from_slice(&name.to_le_bytes());
            input.extend(1u32.to_le_bytes());
            input.extend(name.to_le_bytes());
            input.extend(gpu.to_le_bytes());
            input.extend(128u32.to_le_bytes());
            let result = dispatch(&instances, &input, &[1, 0, 0, 0], 96, &[0, 64, 64, 80], &[0, 64, 80], 1);
            assert_eq!(result[51], 0xff);
            assert_eq!(&result[56..64], &gpu.to_le_bytes());
            assert_eq!(&result[64..72], &[0xee; 8], "neither miss counter incremented");
            assert_eq!(&result[80..84], &128u32.to_le_bytes());
        }
        let paired = pass(&host.device, "test paired copies", &paired_triangles(), &TRIANGLES_ROOT)
            .expect("paired TRIANGLES PSO");
        let mut input = [0u8; 96];
        for i in 0..9 {
            input[4 * i..4 * i + 4].copy_from_slice(&(i as f32).to_le_bytes());
        }
        input[64..70].copy_from_slice(&[0, 0, 1, 0, 2, 0]);
        input[82..94].copy_from_slice(&[2, 0, 1, 0, 0, 0, 1, 0, 2, 0, 0, 0]);
        let mut expected: Vec<_> = [2u32, 0, 1, 3].into_iter().flat_map(u32::to_le_bytes).collect();
        for v in [0, 1, 2, 2, 1, 0, 1, 2, 0] {
            expected.extend_from_slice(&input[12 * v..12 * v + 12]);
        }
        let t = D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
            VertexFormat: super::DXGI_FORMAT_R32G32B32_FLOAT,
            VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: 0, StrideInBytes: 12 },
            VertexCount: 3,
            IndexFormat: super::DXGI_FORMAT_R16_UINT,
            IndexBuffer: 64,
            IndexCount: 3,
            ..Default::default()
        };
        let pair = super::triangle_dispatch(&t, 0, 0, 2, 0, 1, Some((2, 82)));
        assert_eq!(pair.groups, 1);
        assert_eq!(dispatch(&paired, &input, &pair.constants, expected.len(), &pair.views, &[0], pair.rows), expected);

        // Two groups per row, with a partial final group on the first
        // row. Keep the second index stream halfword-aligned.
        let mut multi = input[..64].to_vec();
        let mut expected: Vec<_> = [2u32, 0, 65, 193].into_iter().flat_map(u32::to_le_bytes).collect();
        for (count, vertices) in [(65, [0usize, 1, 2]), (128, [2, 0, 1])] {
            for _ in 0..count {
                for v in vertices {
                    multi.extend_from_slice(&(v as u16).to_le_bytes());
                    expected.extend_from_slice(&input[12 * v..12 * v + 12]);
                }
            }
        }
        multi.extend_from_slice(&[0; 2]);
        let pair = super::triangle_dispatch(&t, 0, 0, 2, 0, 65, Some((128, 64 + 65 * 6)));
        assert_eq!((pair.groups, pair.rows), (2, 2));
        assert_eq!(dispatch(&paired, &multi, &pair.constants, expected.len(), &pair.views, &[0], pair.rows), expected);

        let mut run_pass = |p: &Pass, input: &[u8], constants: &[u32], out_len: usize| {
            dispatch(p, input, constants, out_len, &[0], &[0], 1)
        };
        let run_decode = |run: &mut dyn FnMut(&Pass, &[u8], &[u32], usize) -> Vec<u8>,
                          ib: &[u8],
                          ib_bytes: u32,
                          bias: u32,
                          triangles: u32,
                          swap: bool,
                          vertex_count: u32|
         -> Vec<u16> {
            let bytes = run(
                &decode,
                ib,
                &[triangles, u32::from(swap), bias, vertex_count, ib_bytes],
                12,
            );
            bytes
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect()
        };

        let pack_tri = |block: u32, c0: u32, c1: u32, c2: u32| -> u32 {
            (block << 21) | (c2 << 14) | (c1 << 7) | c0
        };
        let build_meshlet = |bias: usize,
                             blocks: u32,
                             words: u32,
                             base: u32,
                             tris: &[u32],
                             indices: &[u16]|
         -> (Vec<u8>, u32) {
            let mut buf = vec![0u8; bias];
            buf.extend_from_slice(&blocks.to_le_bytes());
            buf.extend_from_slice(&words.to_le_bytes());
            buf.extend_from_slice(&0u32.to_le_bytes());
            // 16-byte block record: dword0 bit14 = base>>16, dword1 low16 = base & 0xFFFF.
            let r0 = ((base >> 16) & 1) << 14;
            let r1 = base & 0xFFFF;
            buf.extend_from_slice(&r0.to_le_bytes());
            buf.extend_from_slice(&r1.to_le_bytes());
            buf.extend_from_slice(&0u64.to_le_bytes());
            for &t in tris {
                buf.extend_from_slice(&t.to_le_bytes());
            }
            for &idx in indices {
                buf.extend_from_slice(&idx.to_le_bytes());
            }
            while buf.len() % 4 != 0 {
                buf.push(0);
            }
            let ib_bytes = (buf.len() - bias) as u32;
            // Append non-zero sentinel indices past ib_bytes so an unchecked OOB read
            // would decode non-zero values rather than zeros.
            for sentinel in 1u16..=64 {
                buf.extend_from_slice(&sentinel.to_le_bytes());
            }
            (buf, ib_bytes)
        };

        // 1. Valid 2-triangle decode with bias=4, both unswapped and swapped.
        let tris = [pack_tri(0, 0, 1, 2), pack_tri(0, 1, 2, 3)];
        let (valid_buf, valid_len) = build_meshlet(4, 1, 2, 0, &tris, &[10, 20, 30, 40]);
        assert_eq!(
            run_decode(&mut run_pass, &valid_buf, valid_len, 4, 2, false, 50),
            vec![10, 20, 30, 20, 30, 40]
        );
        assert_eq!(
            run_decode(&mut run_pass, &valid_buf, valid_len, 4, 2, true, 50),
            vec![30, 20, 10, 40, 30, 20]
        );

        // 2. Hostile header: blocks exceeds ib_bytes.
        let (hostile_blocks, hb_len) = build_meshlet(0, 1000, 2, 0, &tris, &[10, 20, 30, 40]);
        assert_eq!(
            run_decode(&mut run_pass, &hostile_blocks, hb_len, 0, 2, false, 50),
            vec![0; 6]
        );

        // 3. Hostile header: words = u32::MAX (overflows 4 * words without subtraction check).
        let (hostile_overflow, ho_len) =
            build_meshlet(0, 1, u32::MAX, 0, &tris, &[10, 20, 30, 40]);
        assert_eq!(
            run_decode(&mut run_pass, &hostile_overflow, ho_len, 0, 2, false, 50),
            vec![0; 6]
        );

        // 4. Hostile header: words fits u32 multiply but exceeds ib_bytes.
        let (hostile_words, hw_len) = build_meshlet(0, 1, 64, 0, &tris, &[10, 20, 30, 40]);
        assert_eq!(
            run_decode(&mut run_pass, &hostile_words, hw_len, 0, 2, false, 50),
            vec![0; 6]
        );

        // 5. Hostile block base pointing past ib_bytes into trailing sentinel indices.
        let (hostile_base, base_len) = build_meshlet(0, 1, 2, 16, &tris, &[10, 20, 30, 40]);
        assert_eq!(
            run_decode(&mut run_pass, &hostile_base, base_len, 0, 2, false, 50),
            vec![0; 6]
        );

        // 6. Hostile triangle referencing block id >= blocks.
        let bad_id_tris = [pack_tri(1, 0, 1, 2), pack_tri(0, 1, 2, 3)];
        let (bad_id_buf, bad_id_len) = build_meshlet(0, 1, 2, 0, &bad_id_tris, &[10, 20, 30, 40]);
        assert_eq!(
            run_decode(&mut run_pass, &bad_id_buf, bad_id_len, 0, 2, false, 50),
            vec![0, 0, 0, 20, 30, 40]
        );

        // 7. VertexCount guard: index 40 >= 35 turns tri 1 degenerate; vertex_count == 0 turns all degenerate.
        assert_eq!(
            run_decode(&mut run_pass, &valid_buf, valid_len, 4, 2, false, 35),
            vec![10, 20, 30, 0, 0, 0]
        );
        assert_eq!(
            run_decode(&mut run_pass, &valid_buf, valid_len, 4, 2, false, 0),
            vec![0; 6]
        );

        // 8. Truncated header (ib_bytes < 12).
        assert_eq!(
            run_decode(&mut run_pass, &valid_buf, 8, 4, 2, false, 50),
            vec![0; 6]
        );
        // 9. POSITIONS sanitization: finite passes through; NaN, Inf, and |coord| > 1e10 map to quiet NaN.
        let build_pos = |offset: [f32; 3], scale: [f32; 3]| -> Vec<u8> {
            let mut b = Vec::with_capacity(40);
            for f in offset {
                b.extend_from_slice(&f.to_le_bytes());
            }
            b.extend_from_slice(&2u32.to_le_bytes()); // mode 2: identity xyz
            for f in scale {
                b.extend_from_slice(&f.to_le_bytes());
            }
            b.extend_from_slice(&0u32.to_le_bytes());
            // Vertex 0: q = (1, 1, 1) -> d0 = (1<<8) | 1, d1 = 1<<16.
            b.extend_from_slice(&((1u32 << 8) | 1u32).to_le_bytes());
            b.extend_from_slice(&(1u32 << 16).to_le_bytes());
            b
        };
        let to_u32s = |bytes: Vec<u8>| -> Vec<u32> {
            bytes
                .chunks_exact(4)
                .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect()
        };
        let ok_pos = to_u32s(run_pass(
            &positions,
            &build_pos([1.0, 2.0, 3.0], [0.5, 0.5, 0.5]),
            &[1, 8, 0, 0],
            12,
        ));
        assert_eq!(
            ok_pos,
            vec![1.5f32.to_bits(), 2.5f32.to_bits(), 3.5f32.to_bits()]
        );
        for bad_offset in [
            [f32::NAN, 0.0, 0.0],
            [0.0, f32::INFINITY, 0.0],
            [0.0, 0.0, -2.0e10],
        ] {
            let out = to_u32s(run_pass(
                &positions,
                &build_pos(bad_offset, [1.0, 1.0, 1.0]),
                &[1, 8, 0, 0],
                12,
            ));
            assert_eq!(out, vec![0x7FC0_0000; 3], "failed to sanitize {bad_offset:?}");
        }

        // TRIANGLES reads the index and vertex streams through aliased root SRVs.
        // The two triangles alternate halfword alignment. Poison the unused fourth
        // component and include an out-of-range index (clamped to the last vertex).
        use super::TRIANGLES;
        let triangles = pass(&host.device, "test triangle copies", TRIANGLES, &TRIANGLES_ROOT).expect("TRIANGLES PSO");
        for (format, one) in [(10, 0x3c00u16), (11, 0xffff), (13, 0x7fff)] {
            for (vbias, ibias, index_size) in [(0, 0, 2), (2, 2, 2), (2, 4, 4), (0, 0, 0)] {
                let mut input = [0xa5u8; 96];
                let mut expected = vec![1, 0, 2];
                let order = if index_size == 0 { [0, 1, 2, 3, 4, 5] } else { [6, 4, 5, 4, 65535, 6] };
                for (i, index) in order.into_iter().enumerate() {
                    let at = ibias + i * index_size;
                    input[at..at + index_size].copy_from_slice(&u32::to_le_bytes(index)[..index_size]);
                    for axis in 0..3 {
                        let v = index.min(7) as usize;
                        let on = v & (1 << axis) != 0;
                        let offset = vbias + 8 * v + 2 * axis;
                        let component = if on { one } else { 0 };
                        input[offset..offset + 2].copy_from_slice(&component.to_le_bytes());
                        expected.push(if on { 1.0f32.to_bits() } else { 0 });
                    }
                }
                let constants = [
                    2, 0, 0, 1, format, 8, 8, vbias as u32, index_size as u32, ibias as u32, 0, 0, 64, 0, 0, 0,
                ];
                let actual = dispatch(&triangles, &input, &constants, expected.len() * 4, &vec![0; TRIANGLES_ROOT.srvs as usize], &[0], 1);
                assert_eq!(to_u32s(actual), expected, "format {format}, biases {vbias}/{ibias}, indices {index_size}");
            }
        }
    }
}
#[cfg(test)]
mod triangles_shader_tests {
    use super::*;

    #[test]
    fn paired_indices_requires_shared_vertices_and_at_most_one_idle_group() {
        let t = D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
            VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: 0x1000, StrideInBytes: 12 },
            VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
            VertexCount: 6,
            IndexFormat: DXGI_FORMAT_R16_UINT,
            IndexBuffer: 0x2000,
            IndexCount: 3,
            ..Default::default()
        };
        let next = D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC { IndexBuffer: 0x3002, IndexCount: 192, ..t };
        let pair = |count, other| {
            let d = D3D12_RAYTRACING_GEOMETRY_DESC {
                Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
                Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 { Triangles: other },
                ..Default::default()
            };
            paired_indices(&t, count, Some(&d))
        };
        assert_eq!(pair(1, next), Some((64, 0x3002)));
        assert_eq!(paired_indices(&t, 1, None), None);
        assert_eq!(pair(0, next), None);
        assert_eq!(pair(65, next), Some((64, 0x3002)));
        assert_eq!(pair(129, next), None);
        let two_groups = D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC { IndexCount: 384, ..next };
        assert_eq!(pair(65, two_groups), Some((128, 0x3002)));
        assert_eq!(pair(129, two_groups), Some((128, 0x3002)));
        let larger_second = pair(1, two_groups);
        assert_eq!(larger_second, Some((128, 0x3002)));
        let dispatch = triangle_dispatch(&t, 0, 0, 2, 0, 1, larger_second);
        assert_eq!((dispatch.groups, dispatch.rows, dispatch.written), (2, 2, 129));
        assert_eq!(&dispatch.constants[12..14], &[128, 128]);
        for change in [
            D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC { IndexCount: 0, ..next },
            D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC { IndexCount: 387, ..next },
            D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC { Transform3x4: 0x4000, ..next },
            D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC { VertexCount: 3, ..next },
            D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC { IndexFormat: DXGI_FORMAT_R32_UINT, ..next },
        ] {
            assert_eq!(pair(1, change), None);
        }
    }

    #[test]
    fn every_pass_is_compiled_once_whoever_asks_first() {
        let asked: Vec<_> = std::thread::scope(|scope| {
            let ask = || super::sources().map(|(what, source)| super::bytecode(what, &source).expect(what));
            let other = scope.spawn(ask);
            vec![ask(), other.join().unwrap()]
        });
        for (first, second) in asked[0].iter().zip(&asked[1]) {
            assert!(first.starts_with(b"DXBC"));
            assert!(std::sync::Arc::ptr_eq(first, second));
        }
        assert_eq!(super::bytecode("not a program", "void main("), None);
    }

    #[test]
    fn triangles_shader_hoists_transform_loads_and_compiles() {
        let loop_pos = TRIANGLES.find("for (uint t = id.x;").expect("triangle loop present");
        let (before_loop, in_loop) = TRIANGLES.split_at(loop_pos);
        assert!(before_loop.contains("if (transform != 0u && id.x < triangles)"));
        assert_eq!(before_loop.matches("tf.Load4(").count(), 3);
        assert_eq!(in_loop.matches("tf.Load4(").count(), 0);

        for shader in [TRIANGLES, &paired_triangles()] {
            let mut code: Option<ID3DBlob> = None;
            let mut errors: Option<ID3DBlob> = None;
            // SAFETY: shader source and entry/target literals live for the call.
            let res = unsafe {
                D3DCompile(
                    shader.as_ptr().cast(),
                    shader.len(),
                    PCSTR::null(),
                    None,
                    None,
                    s!("main"),
                    s!("cs_5_1"),
                    0,
                    0,
                    &mut code,
                    Some(&mut errors),
                )
            };
            assert!(res.is_ok(), "TRIANGLES shader failed to compile: {res:?}");
            let blob = code.expect("compiled DXBC blob");
            // SAFETY: valid COM blob returned by D3DCompile.
            assert!(unsafe { blob.GetBufferSize() } > 0);
        }
    }

    #[test]
    fn update_compatible_rejects_flag_and_geometry_mismatches() {
        let make_tri = |vcount, icount, ifmt, transform, flags| D3D12_RAYTRACING_GEOMETRY_DESC {
            Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
            Flags: flags,
            Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                    Transform3x4: transform,
                    IndexFormat: ifmt,
                    VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                    IndexCount: icount,
                    VertexCount: vcount,
                    IndexBuffer: 0,
                    VertexBuffer: Default::default(),
                },
            },
        };

        let base_geom = [make_tri(100, 300, DXGI_FORMAT_R16_UINT, 0, D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE)];
        let sig_base = geom_signature(false, 1, &base_geom);
        let existing = (false, true, 0x05, sig_base);

        assert!(update_compatible(existing, false, 0x25, sig_base));
        assert!(update_compatible((false, true, 0x07, sig_base), false, 0x25, sig_base));
        assert!(!update_compatible(existing, false, 0x29, sig_base));
        assert!(!update_compatible(existing, true, 0x25, sig_base));
        assert!(!update_compatible((false, false, 0x05, sig_base), false, 0x25, sig_base));

        let diff_vcount = [make_tri(101, 300, DXGI_FORMAT_R16_UINT, 0, D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE)];
        let diff_icount = [make_tri(100, 303, DXGI_FORMAT_R16_UINT, 0, D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE)];
        let diff_ifmt = [make_tri(100, 300, DXGI_FORMAT_R32_UINT, 0, D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE)];
        let diff_xform = [make_tri(100, 300, DXGI_FORMAT_R16_UINT, 0x1000, D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE)];
        let uploaded = [make_tri(100, 300, DXGI_FORMAT_R16_UINT, 0x8000, D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE)];
        assert_eq!(geom_signature(false, 1, &diff_xform), geom_signature(false, 1, &uploaded));
        let diff_gflag = [make_tri(100, 300, DXGI_FORMAT_R16_UINT, 0, D3D12_RAYTRACING_GEOMETRY_FLAG_NONE)];
        for alt in [&diff_vcount, &diff_icount, &diff_ifmt, &diff_xform, &diff_gflag] {
            assert!(!update_compatible(existing, false, 0x25, geom_signature(false, 1, alt)));
        }

        let tlas_sig_10 = geom_signature(true, 10, &[]);
        let tlas_sig_11 = geom_signature(true, 11, &[]);
        assert!(update_compatible((true, true, 0x01, tlas_sig_10), true, 0x21, tlas_sig_10));
        assert!(!update_compatible((true, true, 0x01, tlas_sig_10), true, 0x21, tlas_sig_11));
    }
}

#[cfg(test)]
mod prebuilt_tests {
    use super::*;
    use super::cpu_overhaul_tests::{structure, warp_buffer_of, warp_device};
    use std::sync::{Barrier, RwLock};

    const NAME: u64 = 0x7A5E_CA00_0000;
    static SLAB_TEST: Mutex<()> = Mutex::new(());
    /// A walk with no byte pacing ([`CompactBytes`]).
    const UNPACED: CompactBytes = CompactBytes { left: u64::MAX, fresh: true };

    fn submitted() -> (Versions<u32>, u64) {
        let mut v = Versions::<u32>::new();
        let g = v.record_on(1, false, 9);
        v.submit(&g, false).unwrap();
        (v, g.build)
    }

    #[test]
    fn a_compaction_lands_once_when_its_submission_has_finished() {
        let (mut v, from) = submitted();
        let old = v.land(from, 2).unwrap();
        assert_ne!(v.allocation, old.allocation);
        assert_ne!(v.build, old.build);
        assert_eq!(v.list, 0);
        assert!(v.land(from, 3).is_none());
        assert_eq!(v.data, 2);
        assert!(v.submit(&old, true).is_none());
    }

    #[test]
    fn a_pending_writer_blocks_the_start_and_the_landing() {
        let (mut v, from) = submitted();
        let pending = v.record(3);
        assert!(v.standing().is_none());
        assert!(v.land(from, 2).is_none());
        v.take_pending(&pending);
        assert_eq!(v.standing().unwrap().build, from);
    }

    #[test]
    fn a_rebuild_before_landing_wins() {
        let (mut v, from) = submitted();
        let newer = v.record_writer(3, true);
        v.submit(&newer, false).unwrap();
        assert!(v.land(from, 2).is_none());
        assert_eq!(v.submitted.unwrap().build, newer.build);
    }

    #[test]
    fn a_failed_job_releases_only_its_own_claim_in_a_mixed_batch() {
        let name = NAME + 0x800;
        let mut jobs = ListAccess::new(41);
        let mut compact = ListAccess::new(42);
        {
            let mut active = COPY_ACCESS.lock().unwrap();
            assert!(jobs.write(&mut active, name));
            assert!(jobs.write(&mut active, name));
            assert!(jobs.write(&mut active, name + 1));
        }
        jobs.release(name);
        assert!(!compact.compact(&mut COPY_ACCESS.lock().unwrap(), name));
        jobs.release(name);
        assert!(compact.compact(&mut COPY_ACCESS.lock().unwrap(), name));
        assert!(!compact.compact(&mut COPY_ACCESS.lock().unwrap(), name + 1));
    }

    #[test]
    fn a_writer_claim_blocks_the_start() {
        let name = NAME + 1;
        let mut writer = ListAccess::new(3);
        let mut copy = ListAccess::new(4);
        assert!(writer.write(&mut COPY_ACCESS.lock().unwrap(), name));
        assert!(!copy.compact(&mut COPY_ACCESS.lock().unwrap(), name));
        drop(writer);
        assert!(copy.compact(&mut COPY_ACCESS.lock().unwrap(), name));
        assert!(!copy.compact(&mut COPY_ACCESS.lock().unwrap(), name));
    }

    #[test]
    fn a_compaction_claim_does_not_refuse_a_write_but_forbids_in_place_reuse() {
        let name = NAME + 2;
        let mut writer = ListAccess::new(5);
        let mut copy = ListAccess::new(6);
        assert!(copy.compact(&mut COPY_ACCESS.lock().unwrap(), name));
        let reuse = writer.claim_build(&mut COPY_ACCESS.lock().unwrap(), name).unwrap();
        assert!(!reuse);
        assert!(!can_reuse_slab(reuse, Some(false), false, true, false, true, 1024, 512));
        drop(writer);
        assert_eq!(COPY_ACCESS.lock().unwrap()[&name].compacting, 1);
        drop(copy);
        assert!(!COPY_ACCESS.lock().unwrap().contains_key(&name));
    }

    #[test]
    fn racing_claims_choose_exactly_one_of_compaction_and_in_place_reuse() {
        // Both claimants start together. Neither can release its claim until
        // both decisions have been made. Use a distinct name on each lap.
        let barrier = Barrier::new(2);
        const LAPS: u64 = 10_000;
        std::thread::scope(|scope| {
            let copies = scope.spawn(|| {
                let mut started = Vec::new();
                for i in 0..LAPS {
                    let mut copy = ListAccess::new(7);
                    barrier.wait();
                    started.push(copy.compact(&mut COPY_ACCESS.lock().unwrap(), NAME + 100 + i));
                    barrier.wait();
                }
                started
            });
            let mut reuse = Vec::new();
            for i in 0..LAPS {
                let mut writer = ListAccess::new(8);
                barrier.wait();
                reuse.push(writer.claim_build(&mut COPY_ACCESS.lock().unwrap(), NAME + 100 + i));
                barrier.wait();
            }
            for (started, reusable) in copies.join().unwrap().into_iter().zip(reuse) {
                assert_eq!(reusable, Some(!started));
            }
        });
    }

    #[test]
    fn only_immutable_prebuilt_bottoms_gain_the_flag_before_sizing() {
        assert_eq!(rehydrate_flags(PERFORM_UPDATE, false, true), ALLOW_COMPACTION);
        assert_eq!(rehydrate_flags(ALLOW_UPDATE | PERFORM_UPDATE, false, true), ALLOW_UPDATE);
        assert_eq!(rehydrate_flags(0, true, true), 0);
        assert_eq!(rehydrate_flags(0, false, false), 0);
        assert_eq!(rehydrate_flags(ALLOW_COMPACTION, false, false), ALLOW_COMPACTION);
    }

    #[test]
    fn only_over_target_use_increases_the_default_batch() {
        let mut f = crate::cardmem::Figures { budget: 0, system: 0, used: 1 };
        assert_eq!(default_compact_most(None), 64);
        assert_eq!(default_compact_most(Some(f)), 64);
        f.budget = 8 << 30;
        f.used = f.target();
        assert_eq!(default_compact_most(Some(f)), 64);
        f.used += 1;
        assert_eq!(default_compact_most(Some(f)), 256);
    }

    #[test]
    fn a_compacted_size_of_zero_or_above_the_lease_is_refused() {
        assert!(!worthwhile(0, 1024));
        assert!(!worthwhile(1025, 1024));
        assert!(!worthwhile(u64::MAX, 1024));
    }

    #[test]
    fn a_size_above_ninety_percent_is_not_worth_a_copy() {
        assert!(!worthwhile(900, 1000));
        assert!(worthwhile(768, 1024));
        assert!(!worthwhile(769, 1024));
        assert!(worthwhile(2304, 2560));
        assert!(!worthwhile(2305, 2560));
        assert!(!worthwhile(u64::MAX, u64::MAX));
    }

    #[test]
    fn slab_reuse_requires_a_writer_claim_and_a_matching_level_even_for_refits() {
        for bits in 0..64 {
            let [allowed, top, updating, title, rehydrate, fits] = [1, 2, 4, 8, 16, 32].map(|b| bits & b != 0);
            for source in [None, Some(false), Some(true)] {
                let expected = match source {
                    Some(level) if allowed && level == top => updating || (title != rehydrate && fits),
                    _ => false,
                };
                let len = if fits { 512 } else { 256 };
                assert_eq!(can_reuse_slab(allowed, source, top, updating, title, rehydrate, len, 512),
                    expected, "bits {bits}, source {source:?}");
            }
        }
    }

    fn with_slabs(test: impl FnOnce(&ID3D12Device)) {
        let _serial = SLAB_TEST.lock().unwrap();
        let Some(device) = warp_device() else {
            eprintln!("no WARP device: structure lease test skipped");
            return;
        };
        test(&device);
        // A test's bare `gone` evicts its bucket's kept live-table part
        // under MAP; the runtime drops it at the next read or sweep.
        drop_evicted_parts();
        assert_eq!(memory().leased, 0);
    }

    fn lease(device: &ID3D12Device, size: u64, title: bool) -> Arc<Lease> {
        Arc::new(Lease::take_with(SlabPool::Staging, size, title, |bytes, _| warp_buffer_of(device, bytes)).unwrap())
    }

    #[test]
    fn rt_memory_counts_leases_and_slabs() {
        with_slabs(|device| {
            let a = lease(device, 1, false);
            let b = lease(device, 511, true);
            let slab = slab_size(tight_vram());
            let own = lease(device, slab, false);
            let m = memory();
            assert_eq!((m.slabs, m.leased, m.slab_count, m.own_slabs), (2 * slab, slab + 768, 2, 1));
            assert_eq!(m.title_in_slabs, 512);
            drop((b, own));
            assert_eq!((memory().title_in_slabs, memory().leased), (0, 256));
            drop(a);
            let m = memory();
            assert_eq!((m.slabs, m.leased, m.slab_count, m.own_slabs), (0, 0, 0, 0));
        });
    }

    #[test]
    fn an_emptied_shared_slab_is_a_spare_leased_again_and_trimmed() {
        with_slabs(|device| {
            trim_spare_slabs();
            let a = lease(device, 1024, false);
            let base = a.gpu - a.at;
            drop(a);
            assert_eq!(memory().slab_count, 0, "a spare is not a live slab");
            assert_eq!(slabs().spares.len(), 1);
            // The next shared lease takes the spare's buffer and makes none.
            let b = Lease::take_with(SlabPool::Staging, 2048, false, |_, _| panic!("a spare was kept")).unwrap();
            assert_eq!(b.gpu - b.at, base);
            assert!(slabs().spares.is_empty());
            drop(b);
            // Dedicated slabs never enter the shared pool.
            drop(lease(device, slab_size(tight_vram()), false));
            assert_eq!(slabs().spares.len(), 1);
            assert!(trim_spare_slabs() >= 1);
            assert!(slabs().spares.is_empty());
            assert_eq!(trim_spare_slabs(), 0);
        });
    }

    #[test]
    fn compact_results_do_not_pin_a_streaming_bursts_source_slabs() {
        with_slabs(|device| {
            trim_spare_slabs();
            let regular = slab_size(tight_vram());
            let mut sources = Vec::new();
            let mut results = Vec::new();
            for _ in 0..8 {
                sources.push(lease(device, regular / 2, false));
                results.push(Lease::take_with(SlabPool::Compact, regular / 8, false, |bytes, own| {
                    assert!(!own);
                    warp_buffer_of(device, bytes)
                }).unwrap());
            }
            assert_eq!(memory().slab_count, 5);
            drop(sources);
            assert_eq!((memory().slabs, memory().leased), (regular, regular));
            let now = crate::frame::current();
            let stale = slabs().take_stale(now + TRANSIENT_IDLE_FRAMES + 1);
            assert_eq!(stale.len(), 4);
            retire_spares(stale, Vec::new());
            assert_eq!(memory().slab_count, 1);
            drop(results);
            trim_spare_slabs();
        });
    }

    #[test]
    fn slab_growth_rechecks_room_after_unlocked_creation_and_handles_failure() {
        with_slabs(|device| {
            trim_spare_slabs();
            let mut concurrent = None;
            let a = Lease::take_with(SlabPool::Staging, 1024, false, |bytes, _| {
                assert!(SLABS.try_lock().is_ok());
                concurrent = Some(lease(device, 512, false));
                warp_buffer_of(device, bytes)
            }).unwrap();
            let b = concurrent.unwrap();
            assert_eq!((a.slab, a.at), (b.slab, b.len));
            assert_eq!(memory().slab_count, 1);
            trim_spare_slabs();
            let c = Lease::take_with(SlabPool::Compact, 256, false, |_, _| None).unwrap();
            assert_eq!((c.slab, c.at), (a.slab, a.at + a.len));
            drop((a, b, c));
            trim_spare_slabs();
        });
    }

    #[test]
    fn live_upload_releases_the_cache_and_preserves_a_concurrent_winner() {
        with_slabs(|_| {
            let cache = RwLock::new(LiveCache::new());
            let mut winner = None;
            let result = live_with(123, &cache, |_, _| {
                assert!(cache.try_write().is_ok());
                winner = Some(live_with(123, &cache, |_, _| None));
                None
            });
            assert!(Arc::ptr_eq(&result, &winner.unwrap()));
        });
    }

    #[test]
    fn warm_compact_run_stops_at_growth_and_accounts_for_each_lease() {
        with_slabs(|device| {
            trim_spare_slabs();
            let seed = Lease::take_with(SlabPool::Compact, 256, false, |n, _| warp_buffer_of(device, n)).unwrap();
            let shared = slab_own(slab_size(tight_vram()));
            let mut taken = Vec::new();
            let requests = [(1, 5, 511, true), (2, 6, 256, false), (3, 7, shared + 1, false)];
            slabs().compact_run(&requests, &mut taken, shared);
            assert_eq!(taken.len(), 2);
            assert_eq!(taken[0].3.slab, seed.slab);
            assert_eq!((taken[0].3.at, taken[1].3.at), (256, 768));
            assert_eq!((memory().leased, memory().title_in_slabs), (1024, 512));
            drop(taken);
            assert_eq!((memory().leased, memory().title_in_slabs), (256, 0));
            let mut taken = Vec::new();
            slabs().compact_run(&[(1, 2, 1, false); 20], &mut taken, shared);
            assert_eq!(taken.len(), 16);
            assert_eq!(taken[0].3.at, 256);
        });
    }

    #[test]
    fn oversized_staging_reuses_whole_buffers_and_skips_compaction() {
        with_slabs(|device| {
            trim_spare_slabs();
            let slab = slab_size(tight_vram());
            let large = lease(device, 2 * slab, false);
            let small = lease(device, slab, false);
            let base = small.gpu;
            drop((large, small));
            assert_eq!(slabs().oversized_spares.len(), 2);
            let size = 3 << 20;
            let compact = Lease::take_with(SlabPool::Compact, size, false, |bytes, own| {
                assert!(own);
                assert_eq!(bytes, size);
                warp_buffer_of(device, bytes)
            }).unwrap();
            assert_eq!(slabs().oversized_spares.len(), 2);
            drop(compact);
            assert_eq!(slabs().oversized_spares.len(), 2);

            let reused = Lease::take_with(SlabPool::Staging, size, true, |_, _| panic!("expected reuse")).unwrap();
            assert_eq!((reused.gpu, reused.len), (base, size));
            assert_eq!(memory().title_in_slabs, size);
            let other = lease(device, 256, false);
            assert_ne!(reused.slab, other.slab, "the dedicated tail must stay reserved");
            drop((other, reused));
            assert_eq!(slabs().oversized_spares.len(), 2);
            assert!(trim_spare_slabs() >= 3);
            assert!(slabs().oversized_spares.is_empty());
            assert_eq!(trim_spare_slabs(), 0);
        });
    }

    #[test]
    fn a_dropped_pooled_buffer_goes_back_to_its_own_pool() {
        // Serialized with the spare trims above, which empty these pools.
        with_slabs(|device| {
            let cap = 3 << 20;
            let r = warp_buffer_of(device, 256).expect("a WARP buffer");
            drop(PooledUav { resource: Some(r.clone()), cap, srv: true, poolable: true });
            assert!(take_spare(&TRANSIENT_UAV_SPARES, cap).is_none(), "inputs and scratch pool apart");
            let back = take_spare(&TRANSIENT_SRV_SPARES, cap).expect("back in the inputs' pool");
            assert_eq!(back.resource, r);
            drop(PooledUav { resource: Some(r.clone()), cap, srv: false, poolable: false });
            assert!(take_spare(&TRANSIENT_UAV_SPARES, cap).is_none(), "an unpoolable buffer is released");
            drop(PooledUav { resource: Some(r.clone()), cap, srv: false, poolable: true });
            let lease = ScratchLease::Pooled(PooledUav {
                resource: take_spare(&TRANSIENT_UAV_SPARES, cap).map(|s| s.resource),
                cap,
                srv: false,
                poolable: false,
            });
            assert_eq!(&*lease, &r, "a scratch lease derefs to its pooled buffer");
            assert_eq!(&*ScratchLease::Shared(Arc::new(r.clone())), &r);
        });
    }

    #[test]
    fn disjoint_copy_accepts_two_live_leases_of_one_slab() {
        with_slabs(|device| {
            let a = lease(device, 1024, false);
            let b = lease(device, 512, false);
            assert_eq!(a.slab, b.slab);
            assert!(disjoint_copy(a.gpu, a.len, b.gpu, b.len));
            assert!(!disjoint_copy(a.gpu, a.len + 1, b.gpu, b.len));
        });
    }

    fn source(old: Arc<Lease>) -> Structure {
        static SIZE: u64 = 512;
        let mut s = structure(&old.resource, old.gpu, false);
        s.size = old.len;
        s.build_flags = ALLOW_COMPACTION;
        s.geom_sig = 17;
        s.compactable = true;
        s.compacted = Some((Arc::new(PostBuild {
            resource: old.resource.clone(),
            // Stand in for an immutable GPU result after the writer is gone.
            data: std::ptr::from_ref(&SIZE).cast_mut().cast(),
        }), 0));
        s.lease = Some(old);
        s
    }

    /// Adapted from VODKA v0.8.0, GPL-3.0-or-later.
    #[test]
    fn unread_slab_clone_queries_a_private_slot_only_when_eligible() {
        with_slabs(|device| {
            static RESULT: u64 = 256;
            let mut s = source(lease(device, 1024, true));
            let unread = Some(s.clone_reason(false));
            assert_eq!(unread, Some(C_COMPACT_UNREAD));
            let post = s.spill_query(unread, true, |slots| {
                assert_eq!(slots, 1);
                Some(Arc::new(PostBuild {
                    resource: warp_buffer_of(device, slots * 8)?,
                    data: std::ptr::from_ref(&RESULT).cast_mut().cast(),
                }))
            }).unwrap();
            assert_ne!(post.resource.as_raw(), s.compacted.as_ref().unwrap().0.resource.as_raw());
            assert_eq!(Structure::qword(&(post, 0)), 256);
            assert_eq!(s.compacted_size(), Some(512));
            assert!(s.spill_query(unread, false, |_| panic!()).is_none());
            assert!(s.spill_query(Some(s.clone_reason(true)), true, |_| panic!()).is_none());
            assert!(s.spill_query(None, true, |_| panic!()).is_none());
            assert!(s.spill_query(unread, true, |_| None).is_none());
            s.top = true;
            assert!(s.spill_query(unread, true, |_| panic!()).is_none());
            s.top = false;
            s.updatable = true;
            assert!(s.spill_query(unread, true, |_| panic!()).is_none());
            s.compactable = false;
            assert_eq!(s.clone_reason(false), C_COMPACT_UNFLAGGED);
        });
    }

    #[test]
    fn stable_queries_follow_generations_and_never_read_a_replayable_writer() {
        with_slabs(|device| {
            let old = lease(device, 1024, false);
            let mut v = Versions::<Structure>::new();
            let first = v.record_on(source(old.clone()), false, 4);
            assert!(candidate(&v, None).is_none());
            v.submit(&first, false).unwrap();
            let mut access = CopyAccess::default();
            assert!(access.write(4));
            assert!(candidate(&v, Some(&access)).is_none());
            assert!(!stable_copy(&v, Some(&access)));
            assert_eq!(first.final_size.load(Ordering::Relaxed), 0);
            access.writers.clear();
            assert_eq!(final_size(candidate(&v, Some(&access)).unwrap()), Some(512));
            assert_eq!(first.final_size.load(Ordering::Relaxed), 512);
            let second = v.record_on(source(old), false, 6);
            assert!(!stable_copy(&v, None));
            v.submit(&second, false).unwrap();
            assert_eq!(second.allocation, first.allocation);
            assert_eq!(second.final_size.load(Ordering::Relaxed), 0);
        });
    }

    #[test]
    fn updatable_top_and_noncompactable_structures_are_not_eligible() {
        with_slabs(|device| {
            for (title, updatable, top, compactable) in [
                (true, true, false, true), (false, true, false, true),
                (true, false, true, true), (true, false, false, false),
                (false, false, true, true), (false, false, false, false),
            ] {
                let mut s = source(lease(device, 1024, title));
                s.updatable = updatable;
                s.top = top;
                s.compactable = compactable;
                let mut v = Versions::<Structure>::new();
                let g = v.record(s);
                v.submit(&g, false).unwrap();
                assert!(candidate(&v, None).is_none());
            }
        });
    }

    fn check_scan() -> u64 {
        let guard = map_read();
        let Some(m) = guard.as_ref() else { return 0 };
        let scan: BTreeSet<_> = m.iter().filter(|(_, v)| v.submitted.as_deref().is_some_and(uncompacted))
            .map(|(&at, _)| at).collect();
        assert_eq!(m.uncompacted, scan);
        scan.len() as u64
    }

    fn check_count(expected: u64) {
        assert_eq!(check_scan(), expected);
    }

    #[test]
    fn count_follows_submissions_including_replay_but_not_pending_writes() {
        with_slabs(|device| {
            let old = lease(device, 1024, false);
            let record = |data| {
                let mut batch = Recordings::default();
                batch.put(map().get_or_insert_default(), NAME, 31, data);
                batch
            };
            let first = record(source(old.clone()));
            check_count(0);
            assert!(compaction_map().is_none(), "skip the walk before COPY_ACCESS");
            assert!(candidates(64, UNPACED, 0).is_empty());
            first.submit();
            check_count(1);
            assert!(compaction_map().is_some());
            assert!(candidates(64, UNPACED, 0).iter().any(|c| c.0 == NAME));
            let mut no_query = source(old.clone());
            no_query.compacted = None;
            let pending = record(no_query);
            check_count(1);
            assert!(!candidates(64, UNPACED, 0).iter().any(|c| c.0 == NAME));
            drop(pending);
            check_count(1);
            let mut replacement = source(old);
            replacement.compactable = false;
            let same_allocation = record(replacement);
            same_allocation.submit();
            check_count(0);
            first.submit();
            check_count(1);
            let newer = record(source(lease(device, 1024, true)));
            newer.submit();
            first.submit();
            check_count(1);
            assert!(current(NAME).unwrap().lease.as_ref().unwrap().title);
            let removed = gone(map().as_mut().unwrap(), NAME);
            drop(removed);
            check_count(0);
        });
    }

    #[test]
    fn a_byte_paced_walk_resumes_at_the_copy_it_stopped_at() {
        with_slabs(|device| {
            let mut batch = Recordings::default();
            {
                let mut guard = map();
                let m = guard.get_or_insert_default();
                batch.put(m, NAME, 31, source(lease(device, 1024, false)));
                batch.put(m, NAME + 1, 31, source(lease(device, 1024, false)));
            }
            batch.submit();
            check_count(2);
            // A spent frame's walk takes no copy over what is left.
            let spent = CompactBytes { left: 511, fresh: false };
            assert!(candidates(64, spent, 0).is_empty());
            // Room for one 512-byte copy: the next walk takes the other one.
            let one = CompactBytes { left: 600, fresh: false };
            let first = candidates(64, one, 0);
            let second = candidates(64, one, 0);
            assert_eq!((first.len(), second.len()), (1, 1));
            assert_eq!(first[0].2, 512);
            assert_ne!(first[0].0, second[0].0, "the paced copy is taken first next frame");
            // A frame's first copy goes over the whole allowance.
            assert_eq!(candidates(64, CompactBytes { left: 0, fresh: true }, 0).len(), 1);
            assert_eq!(candidates(64, UNPACED, 0).len(), 2);
            let removed = gone_range(NAME, NAME + 1);
            assert_eq!(removed.iter().map(|(at, _)| *at).collect::<Vec<_>>(), [NAME, NAME + 1]);
            drop(removed);
            check_count(0);
        });
    }

    fn with_copy(test: impl FnOnce(ListAccess, Vec<Arc<Compaction>>)) {
        with_slab_copy(false, test);
    }

    fn with_slab_copy(title: bool, test: impl FnOnce(ListAccess, Vec<Arc<Compaction>>)) {
        with_slabs(|device| {
            let mut s = source(lease(device, 1024, title));
            assert!(ranges().is_none(), "standalone test without a runtime positions pool");
            s.range = Some(Arc::new(Range { at: 64, len: 48, triangles: 1, array: false, span: None }));
            let mut v = Versions::<Structure>::new();
            let g = v.record_on(s, false, 1);
            v.submit(&g, false).unwrap();
            let build = g.build;
            drop(g);
            {
                let mut guard = map();
                let m = guard.get_or_insert_default();
                assert!(m.insert(NAME, v).is_none());
                change_uncompacted(&mut m.uncompacted, NAME, None, m.by_name[&NAME].submitted.as_deref());
                // Inserted around Recordings::put: say the change as it would.
                bottoms_changed(NAME);
            }
            check_count(1);
            let mut access = ListAccess::new(2);
            let found = candidates(64, UNPACED, 0);
            assert_eq!(found, [(NAME, build, 512, title)]);
            let new = lease(device, found[0].2, found[0].3);
            assert!(claim_compactions(&mut access, &[(NAME, build, 256, new.clone())]).is_empty());
            assert!(claim_compactions(&mut access, &[(NAME, build + 1, 512, new.clone())]).is_empty());
            let copies = claim_compactions(&mut access, &[(NAME, build, 512, new)]);
            assert_eq!(copies.len(), 1);
            assert_eq!(current(NAME).unwrap().gpu, copies[0].old.gpu);
            check_count(1);
            test(access, copies);
            check_scan();
            let removed = map().as_mut().and_then(|m| gone(m, NAME));
            drop(removed);
            check_count(0);
            assert!(!COPY_ACCESS.lock().unwrap().contains_key(&NAME));
        });
    }

    #[test]
    fn compacted_title_spill_keeps_its_lease_class_and_accounting() {
        with_slab_copy(true, |_access, copies| {
            assert!(uncompacted(&current(NAME).unwrap()));
            assert_eq!(memory().title_in_slabs, 1024 + 512);
            drop(Landed(copies));
            let landed = current(NAME).unwrap();
            assert!(landed.lease.as_ref().unwrap().title);
            assert_eq!(memory().title_in_slabs, 512);
            check_count(0);
        });
    }

    #[test]
    fn a_list_never_submitted_leaves_the_structure_as_it_was() {
        with_copy(|access, copies| {
            let new = Arc::downgrade(&copies[0].new);
            let from = copies[0].from_build;
            drop((access, copies));
            assert!(new.upgrade().is_none());
            assert_eq!(current(NAME).unwrap().build, from);
            assert!(!COPY_ACCESS.lock().unwrap().contains_key(&NAME));
        });
    }

    #[test]
    fn a_structure_freed_before_landing_is_not_resurrected() {
        with_copy(|_access, copies| {
            let removed = gone(map().as_mut().unwrap(), NAME);
            drop(removed);
            drop(Landed(copies));
            assert!(current(NAME).is_none());
        });
    }

    #[test]
    fn a_replayed_copy_list_lands_once() {
        with_copy(|_access, copies| {
            let count = memory().compacted;
            drop(Landed(copies.clone()));
            let first = current(NAME).unwrap();
            assert_eq!(first.gpu, copies[0].new.gpu);
            drop(Landed(copies));
            assert_eq!(first.build, current(NAME).unwrap().build);
            assert_eq!(memory().compacted, count + 1);
        });
    }

    #[test]
    fn pending_first_build_replacement_and_reset_refresh_the_reserved_row() {
        if tl_refit_every().is_some() {
            return;
        }
        with_slabs(|device| {
            let backing = lease(device, 1024, false);
            let record = || {
                let mut recording = Recordings::default();
                recording.put(map().get_or_insert_default(), NAME, 21, source(backing.clone()));
                recording
            };
            let cache = RwLock::new(LiveCache::new());
            let reserved = || {
                let live = live_with(22, &cache, |_, _| None);
                let row = live.pending.iter().find(|p| live.table[p.row * 2] == NAME).unwrap();
                row.build
            };
            let first = record();
            assert_eq!(reserved(), first.writes[0].1.build);
            let second = record();
            assert_eq!(reserved(), second.writes[0].1.build);
            drop(second);
            assert_eq!(reserved(), first.writes[0].1.build);
            drop(first);
            assert!(current(NAME).is_none());
        });
    }

    #[test]
    fn a_pinned_title_reader_blocks_compaction_until_reset() {
        let (v, _) = submitted();
        let mut access = CopyAccess::default();
        assert_eq!(access.read(&v, 7), Some(CopySource::Pinned));
        assert!(!access.compact());
        assert!(!access.can_land());
        access.readers.clear();
        assert!(access.compact());
        assert!(access.can_land());
    }

    #[test]
    fn a_title_reader_pinned_after_claim_blocks_landing() {
        with_copy(|_access, copies| {
            let mut reader = ListAccess::new(3);
            assert!(reader.copy(NAME, &map_read().as_ref().unwrap()[&NAME], NAME + 20));
            let from = copies[0].from_build;
            drop(Landed(copies.clone()));
            assert_eq!(current(NAME).unwrap().build, from);
            drop(reader);
            drop(Landed(copies));
            assert_ne!(current(NAME).unwrap().build, from);
        });
    }

    #[test]
    fn a_writer_between_snapshot_and_publication_keeps_its_source_generation() {
        with_copy(|_access, copies| {
            let mut writer = ListAccess::new(3);
            assert_eq!(writer.claim_build(&mut COPY_ACCESS.lock().unwrap(), NAME), Some(false));
            let from = copies[0].from_build;
            drop(Landed(copies));
            assert_eq!(current(NAME).unwrap().build, from);
        });
    }

    #[test]
    fn ended_bottom_retries_busy_cache_without_waiting_for_another_tlas() {
        with_copy(|access, copies| {
            let lease = Arc::downgrade(&copies[0].old);
            drop((access, copies));
            let live = live_with(3, &LIVE, |_, _| None);
            let recording = live.holds.clone();
            let cached = Arc::downgrade(&live);
            drop(live);
            let removed = gone(map().as_mut().unwrap(), NAME);
            drop(removed);

            let busy = LIVE.read().unwrap();
            prune_obsolete_live();
            assert!(cached.upgrade().is_some());
            drop(busy);
            // Other publication tests can briefly own MAP. A failed try-lock
            // must leave the removal pending for the next sweep.
            let start = std::time::Instant::now();
            while cached.upgrade().is_some() {
                prune_obsolete_live();
                assert!(start.elapsed().as_secs() < 5, "the stale cache still owns the table");
                std::thread::yield_now();
            }
            assert!(lease.upgrade().is_some(), "recording still owns the old lease");
            drop(recording);
            assert!(lease.upgrade().is_none());
        });
    }

    #[test]
    fn a_recording_holds_the_old_slab_through_stale_table_retirement() {
        with_copy(|_access, copies| {
            let cache = RwLock::new(LiveCache::new());
            let recording = live_with(3, &cache, |_, _| None).holds.clone();
            let old = Arc::downgrade(&copies[0].old);
            drop(Landed(copies));
            check_count(0);
            let current = BOTTOMS.load(Ordering::Acquire);
            let previous = AtomicU64::new(0);
            assert!(take_stale_tables(&cache, current, &previous).is_none());
            let retired = take_stale_tables(&cache, current, &previous).unwrap();
            crate::host::retire(retired);
            assert!(old.upgrade().is_some());
            let before = memory().leased;
            drop(recording);
            assert!(old.upgrade().is_none());
            assert_eq!(before - memory().leased, 1024);
        });
    }

    #[test]
    fn an_old_reader_keeps_the_old_lease_until_it_is_dropped() {
        with_copy(|_access, copies| {
            let old = Arc::downgrade(&copies[0].old);
            let holds = live_with(3, &RwLock::new(LiveCache::new()), |_, _| None).holds.clone();
            drop(Landed(copies));
            assert!(old.upgrade().is_some());
            drop(holds);
            assert!(old.upgrade().is_none());
        });
    }

    #[test]
    fn a_top_level_recorded_after_landing_names_the_new_range_and_holds_its_lease() {
        with_copy(|_access, copies| {
            let cache = RwLock::new(LiveCache::new());
            let before = live_with(3, &cache, |_, _| None);
            let new = copies[0].new.clone();
            drop(Landed(copies));
            let after = live_with(3, &cache, |_, _| None);
            assert!(!Arc::ptr_eq(&before, &after));
            assert!(after.table.chunks_exact(2).any(|pair| pair == [NAME, new.gpu]));
            assert!(after.holds.all_leases().iter().any(|l| Arc::ptr_eq(l, &new)));
        });
    }

    #[test]
    fn the_landed_generation_keeps_the_positions_range() {
        with_copy(|_access, copies| {
            let old = current(NAME).unwrap();
            drop(Landed(copies));
            let new = current(NAME).unwrap();
            assert!(Arc::ptr_eq(old.range.as_ref().unwrap(), new.range.as_ref().unwrap()));
            assert_eq!((new.build_flags, new.geom_sig), (old.build_flags, old.geom_sig));
            assert!(!new.compactable && new.compacted.is_none());
        });
    }
}

#[cfg(test)]
mod cpu_overhaul_tests {
    use super::{
        AcceptedBuild, COPY_ACCESS, DestBatch, HEAP_SLOTS, ListAccess, LiveCache, PostCopyBarriers, PublishedInto,
        Recordings, SLOTS_EPOCH, Shown, SlotNow, Structure, Titles, Versions, heap_slots_mut, map, map_read,
        publish_builds, readers_into, slot_owners, slots_snapshot, still_previous,
    };
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::core::Interface;

    /// Every change of the heap slots moves the epoch a snapshot is read at,
    /// so `heap_structures` reads the slots again after its cold path only
    /// when something changed them.
    #[test]
    fn slot_changes_invalidate_the_snapshot_epoch() {
        let (_, before) = slots_snapshot();
        drop(heap_slots_mut());
        let (_, after) = slots_snapshot();
        assert!(after > before, "a change bumps the epoch");
        let _held = HEAP_SLOTS.lock().unwrap_or_else(|e| e.into_inner());
        assert!(SLOTS_EPOCH.load(Ordering::Relaxed) >= after);
    }

    #[test]
    fn titles_deduplicate_inline_and_past_the_inline_window() {
        let mut t = Titles::default();
        for i in 0..40u64 {
            assert!(t.insert(i * 0x100));
        }
        for i in 0..40u64 {
            assert!(!t.insert(i * 0x100), "a repeat of {i}");
        }
        let mut all: Vec<_> = t.iter().collect();
        all.sort_unstable();
        assert_eq!(all, (0..40u64).map(|i| i * 0x100).collect::<Vec<_>>());
    }

    /// The batched readers keep the newest, every other outstanding
    /// generation and the published one, each once.
    #[test]
    fn readers_into_appends_outstanding_and_published_once() {
        let mut v: Versions<u32> = Versions::new();
        let a = v.record_on(1u32, false, 1);
        assert!(v.submit(&a, false).is_some());
        let b = v.record_on(2u32, false, 2);
        let mut held: smallvec::SmallVec<[Arc<super::Generation<u32>>; 8]> = smallvec::SmallVec::new();
        readers_into(&v, Some(&a), &mut held);
        assert_eq!(held.len(), 2);
        assert!(Arc::ptr_eq(&held[0], &b));
        assert!(Arc::ptr_eq(&held[1], &a));
        // A second title appends without deduplicating against the first.
        let mut w: Versions<u32> = Versions::new();
        let c = w.record_on(3u32, false, 1);
        let published =
            Arc::new(super::Generation { allocation: 0, build: 0, kind: 0, list: 0, final_size: 0.into(), data: 9u32 });
        readers_into(&w, Some(&published), &mut held);
        assert_eq!(held.len(), 4);
        assert!(Arc::ptr_eq(&held[2], &c));
        assert!(Arc::ptr_eq(&held[3], &published));
    }

    /// Two lists recording top levels at one map state keep their own
    /// scoped tables; a shared one serves every list; a newer state lets
    /// go of all older ones.
    #[test]
    fn live_cache_keeps_scoped_tables_per_list() {
        let mut c = LiveCache::<u32>::new();
        assert!(c.put(5, Some(1), Arc::new(10)).is_empty());
        assert!(c.put(5, Some(2), Arc::new(20)).is_empty());
        assert_eq!(c.get(5, 1).as_deref(), Some(&10));
        assert_eq!(c.get(5, 2).as_deref(), Some(&20));
        assert!(c.get(5, 3).is_none());
        assert!(c.get(6, 1).is_none(), "a newer map state misses");
        // The same list again replaces only its own entry.
        assert_eq!(c.put(5, Some(1), Arc::new(11)).len(), 1);
        assert_eq!(c.get(5, 2).as_deref(), Some(&20));
        // More lists than entries: the oldest go round-robin, others stay.
        for list in 3..=5 {
            c.put(5, Some(list), Arc::new(list as u32 * 10));
        }
        assert_eq!(c.scoped.iter().flatten().count(), super::LIVE_SCOPED);
        // A newer state: everything older is let go of.
        let old = c.put(6, None, Arc::new(60));
        assert_eq!(old.len(), super::LIVE_SCOPED);
        assert_eq!(c.get(6, 42).as_deref(), Some(&60));
        // A table made from an older map than one kept is not kept.
        let stale = Arc::new(1);
        assert!(c.put(5, Some(1), stale).is_empty());
        assert!(c.get(5, 1).is_none());
        assert_eq!(c.get(6, 1).as_deref(), Some(&60));
    }

    #[test]
    fn stale_tables_retire_together_without_releasing_recorded_owners() {
        let cache = std::sync::RwLock::new(LiveCache::new());
        let previous = std::sync::atomic::AtomicU64::new(0);
        let sweep = |current| super::take_stale_tables(&cache, current, &previous);
        let tables: Vec<_> = (0..super::LIVE_SCOPED as u64)
            .map(|id| {
                let table = Arc::new(id);
                let weak = Arc::downgrade(&table);
                cache.write().unwrap().put(5, Some(id), table);
                weak
            })
            .collect();
        let recording = cache.read().unwrap().get(5, 0).unwrap();
        let shared = Arc::new(99);
        let weak_shared = Arc::downgrade(&shared);
        cache.write().unwrap().put(5, None, shared);
        assert!(sweep(5).is_none());
        assert!(sweep(5).is_none());
        assert!(sweep(6).is_none());
        let reader = cache.read().unwrap();
        assert!(sweep(6).is_none());
        drop(reader);
        let writer = cache.write().unwrap();
        assert!(sweep(6).is_none());
        drop(writer);

        let old = sweep(7).unwrap();
        assert!(cache.read().unwrap().get(5, 0).is_none());
        assert!(sweep(8).is_none());
        assert!(sweep(8).is_none());
        assert!(tables.iter().all(|t| t.upgrade().is_some()));
        assert!(weak_shared.upgrade().is_some());
        drop(old);
        assert!(weak_shared.upgrade().is_none());
        assert!(tables[1..].iter().all(|t| t.upgrade().is_none()));
        assert_eq!(*recording, 0);
        drop(recording);
        assert!(tables[0].upgrade().is_none());
    }

    #[test]
    fn skipped_busy_sweep_retries_without_displacing_a_newer_table() {
        let cache = std::sync::RwLock::new(LiveCache::new());
        let previous = std::sync::atomic::AtomicU64::new(3);
        let mut writer = cache.write().unwrap();
        writer.put(2, None, Arc::new(20));
        assert!(super::take_stale_tables(&cache, 4, &previous).is_none());
        writer.put(5, None, Arc::new(50));
        drop(writer);
        assert!(super::take_stale_tables(&cache, 5, &previous).is_none());
        assert_eq!(cache.read().unwrap().get(5, 0).as_deref(), Some(&50));
        assert!(super::take_stale_tables(&cache, 6, &previous).is_none());
        assert!(super::take_stale_tables(&cache, 6, &previous).is_some());
    }

    #[test]
    fn rebuild_between_sweeps_keeps_the_new_table() {
        let cache = std::sync::RwLock::new(LiveCache::new());
        let previous = std::sync::atomic::AtomicU64::new(0);
        let sweep = |current| super::take_stale_tables(&cache, current, &previous);
        cache.write().unwrap().put(5, None, Arc::new(50));
        assert!(sweep(6).is_none());
        let old = cache.write().unwrap().put(6, None, Arc::new(60));
        assert_eq!(old.len(), 1);
        assert!(sweep(7).is_none());
        assert_eq!(cache.read().unwrap().get(6, 1).as_deref(), Some(&60));
        assert!(sweep(7).is_some());
        let mut kept = cache.write().unwrap();
        kept.put(6, None, Arc::new(61));
        assert!(kept.get(6, 1).is_none());
        kept.put(7, None, Arc::new(70));
        assert_eq!(kept.get(7, 1).as_deref(), Some(&70));
    }

    /// A record of a structure in `resource` at `gpu`, for [`MAP`](super::MAP).
    pub(super) fn structure(resource: &ID3D12Resource, gpu: u64, top: bool) -> Structure {
        Structure {
            resource: resource.clone(),
            gpu,
            size: 256,
            lease: None,
            span: None,
            top,
            updatable: false,
            build_flags: 0,
            geom_sig: 0,
            holds: None,
            range: None,
            ranges: None,
            compactable: false,
            compacted: None,
            refitted: false,
            updated: None,
        }
    }

    #[test]
    fn a_refit_is_alike_its_build_and_another_layout_is_not() {
        let Some(device) = warp_device() else { return };
        let r = warp_buffer(&device).unwrap();
        let (update, compact) = (super::ALLOW_UPDATE, super::ALLOW_COMPACTION);
        let build = || Structure { updatable: true, build_flags: update | compact, geom_sig: 7, ..structure(&r, 256, false) };
        assert!(build().alike(&build()));
        // (a refit keeps the size and loses ALLOW_COMPACTION where the driver cannot take it)
        assert!(build().alike(&Structure { build_flags: update, refitted: true, ..build() }));
        assert!(!build().alike(&Structure { size: 512, ..build() }));
        assert!(!build().alike(&Structure { geom_sig: 8, ..build() }));
        assert!(!build().alike(&Structure { updatable: false, build_flags: compact, ..build() }));
        assert!(super::ranges().is_none(), "standalone test without a runtime positions pool");
        let positions = || Some(Arc::new(super::Range { at: 64, len: 48, triangles: 1, array: false, span: None }));
        assert!(!build().alike(&Structure { range: positions(), ..build() }));
        assert!(!Structure { top: true, ..build() }.alike(&Structure { top: true, ..build() }));
    }

    /// A full bottom-level build of job `k` into `dest`, sized against build `previous`.
    fn accepted(k: usize, dest: u64, previous: Option<u64>, resource: &ID3D12Resource) -> AcceptedBuild<'static> {
        AcceptedBuild {
            k,
            dest,
            previous,
            title_scratch: None,
            need: 256,
            post: None,
            keep_whole: false,
            updating: false,
            tl_refit: None,
            counter: super::C_BUILDS,
            desc: Default::default(),
            structure: structure(resource, dest, false),
        }
    }

    #[test]
    fn interleaved_repeat_requires_the_published_writer_and_disjoint_intervening_work() {
        let Some(device) = warp_device() else { return };
        let resource = warp_buffer(&device).unwrap();
        let (a, b) = (0x7A5F_0000_1000, 0x7A5F_0000_2000);
        let full = |dest| {
            let mut j = super::job(dest, Ok(super::Header { top: false, flags: 0, count: 0, descs: 0 })).unwrap();
            j.placement = super::Placement::Block { resource: resource.clone(), span: None, capacity: 256 };
            j.scratch = Some((0x8000, 256));
            j.info.ScratchDataSizeInBytes = 256;
            j.info.ResultDataMaxSizeInBytes = 256;
            j
        };
        let mut earlier = [full(a), full(b)];
        let mut repeat = full(a);
        let mut batch = [a, b].into_iter().enumerate().map(|(k, dest)| {
            let mut accepted = accepted(k, dest, None, &resource);
            accepted.title_scratch = Some(0x8000);
            accepted.desc.DestAccelerationStructureData = dest;
            accepted
        }).collect();
        let mut recording = Recordings::default();
        let mut access = ListAccess::new(0x7A5F_0001);
        let mut into = PublishedInto {
            list: 0x7A5F_0001,
            writes: &mut Vec::new(),
            scratch_len: &mut 0,
            build_memory: &mut Vec::new(),
            build_resources: None,
            slots: &mut 0,
            recording: &mut recording,
            descs: &mut Vec::new(),
            #[cfg(feature = "diagnostics")]
            published: &mut Vec::new(),
        };
        publish_builds(&mut batch, &mut into, &mut access);
        let writer = into.recording.writes[0].1.clone();
        let other = Versions::<Structure>::new().record(structure(&resource, a, false));
        assert!(into.repeats_published(&repeat, &earlier, &writer, &[]));
        assert!(!into.repeats_published(&repeat, &earlier, &other, &[]));
        earlier[1].top = true;
        assert!(!into.repeats_published(&repeat, &earlier, &writer, &[]));
        earlier[1].top = false;
        earlier[1].posts.push(8);
        assert!(!into.repeats_published(&repeat, &earlier, &writer, &[]));
        earlier[1].posts.clear();
        repeat.scratch = Some((b, 256));
        assert!(!into.repeats_published(&repeat, &earlier, &writer, &[]));
        repeat.scratch = Some((0x9000, 256));
        assert!(into.repeats_published(&repeat, &earlier, &writer, &[]));
        into.build_memory[1].scratch = super::BuildScratch::TitleAddress(a);
        assert!(!into.repeats_published(&repeat, &earlier, &writer, &[]));
    }

    /// A mixed batch through the real `publish_builds`: a destination another
    /// list replaced (and submitted) after the batch was sized is rejected and
    /// gives back exactly its one claim, so a later cross-list copy from the
    /// replacement is pinned; a destination claimed twice, its first build
    /// overtaken and its repeat accepted, keeps the repeat's claim; and an
    /// untouched destination is published with its claim.
    #[test]
    fn rejected_build_gives_back_its_claim_for_a_later_cross_list_copy() {
        let Some(device) = warp_device() else {
            eprintln!("no WARP device: publication claim check skipped");
            return;
        };
        let resource = warp_buffer(&device).expect("a WARP buffer");
        // Unique addresses and lists: MAP and COPY_ACCESS are process-wide.
        let (overtaken, twice, fresh) = (0x7A5E_0000_1000u64, 0x7A5E_0000_2000, 0x7A5E_0000_3000);
        let (ours, other, copier) = (0x7A5E_0001u64, 0x7A5E_0002, 0x7A5E_0003);
        let submit_on = |at: u64, gpu: u64, replacement: bool| {
            let mut guard = map();
            let v = guard.get_or_insert_default().entry(at).or_insert_with(Versions::new);
            let g = v.record_on(structure(&resource, gpu, false), replacement, other);
            v.submit(&g, false).unwrap();
            g.build
        };
        // The builds standing when the batch is sized, by another list.
        let standing = [overtaken, twice].map(|at| submit_on(at, at, false));
        // The batch claims every destination before its preparation.
        let mut access = ListAccess::new(ours);
        {
            let mut active = COPY_ACCESS.lock().unwrap_or_else(|e| e.into_inner());
            for at in [overtaken, twice, twice, fresh] {
                assert!(access.write(&mut active, at));
            }
        }
        // The other list replaces both (submitted) before the batch publishes.
        let replaced = [overtaken, twice].map(|at| submit_on(at, at + 0x100, true));
        let mut batch = vec![
            accepted(0, overtaken, Some(standing[0]), &resource),
            accepted(1, twice, Some(standing[1]), &resource),
            // The repeat is read again (`DestBatch`): sized against the replacement.
            accepted(2, twice, Some(replaced[1]), &resource),
            accepted(3, fresh, None, &resource),
        ];
        let (mut writes, mut scratch_len, mut build_memory, mut build_resources) = (Vec::new(), 0u64, Vec::new(), Vec::new());
        let (mut slots, mut recording, mut descs) = (0u32, Recordings::default(), Vec::new());
        #[cfg(feature = "diagnostics")]
        let mut published = Vec::new();
        let mut into = PublishedInto {
            list: ours,
            writes: &mut writes,
            scratch_len: &mut scratch_len,
            build_memory: &mut build_memory,
            build_resources: Some(&mut build_resources),
            slots: &mut slots,
            recording: &mut recording,
            descs: &mut descs,
            #[cfg(feature = "diagnostics")]
            published: &mut published,
        };
        publish_builds(&mut batch, &mut into, &mut access);
        assert!(batch.is_empty());
        assert_eq!(descs.iter().map(|d| d.1).collect::<Vec<_>>(), [2, 3], "only the current builds publish");
        assert_eq!(build_memory.len(), 2);
        {
            let active = COPY_ACCESS.lock().unwrap_or_else(|e| e.into_inner());
            assert!(!active.contains_key(&overtaken), "the overtaken build's claim went back");
            // (each with the kind of what it published, which a copy behind it is checked by)
            let claims = |at: u64| active[&at].writers.iter().map(|w| (w.list, w.kind)).collect::<Vec<_>>();
            let kinds: Vec<_> = recording.writes.iter().map(|(_, g)| g.kind).collect();
            assert_eq!(claims(twice), [(ours, kinds[0])], "the accepted repeat keeps its one claim");
            assert_eq!(claims(fresh), [(ours, kinds[1])]);
        }
        let mut claimed = access.writes.clone();
        claimed.sort_unstable();
        assert_eq!(claimed, [twice, fresh]);
        {
            // MAP, then COPY_ACCESS (each copy's claims go back as it drops).
            let guard = map_read();
            let m = guard.as_ref().unwrap();
            assert_eq!(m[&overtaken].build, replaced[0], "the newer writer stands");
            // The replacement's copy is pinned: no claim of ours is left on it.
            let mut copy = ListAccess::new(copier);
            assert!(copy.copy(overtaken, &m[&overtaken], 0x7A5E_0000_9000));
            assert_eq!(copy.read, Some(overtaken));
            // Ours stays the newest writer of `twice`: a foreign copy is refused.
            let mut refused = ListAccess::new(copier);
            assert!(!refused.copy(twice, &m[&twice], 0x7A5E_0000_A000));
        }
        // The unsubmitted recording rolls back our builds; then the rest goes.
        drop(recording);
        drop(access);
        let gone: Vec<_> = {
            let mut guard = map();
            let m = guard.as_mut().unwrap();
            assert!(!m.contains_key(&fresh));
            [overtaken, twice].map(|at| m.remove(&at)).into_iter().collect()
        };
        drop(gone);
        let active = COPY_ACCESS.lock().unwrap_or_else(|e| e.into_inner());
        for at in [overtaken, twice, fresh, 0x7A5E_0000_9000, 0x7A5E_0000_A000] {
            assert!(!active.contains_key(&at), "claims of {at:#x} left");
        }
    }

    #[test]
    fn repeated_show_requires_the_same_owner_even_when_the_va_matches() {
        let Some(device) = warp_device() else { return };
        let resource = warp_buffer(&device).unwrap();
        let mut versions = Versions::<Structure>::new();
        let mut shown = super::Shown { resource: resource.clone(), gpu: 256, generation: None };
        let mut slots = super::Slots::default();
        slots.by_handle.insert(1, (2, None));
        assert!(!slots.shows(1, 2, &shown));
        slots.by_handle.insert(1, (2, Some(shown.clone())));
        assert!(slots.shows(1, 2, &shown));
        assert!(!slots.shows(1, 3, &shown));
        shown.generation = Some(versions.record(structure(&resource, 256, true)));
        assert!(!slots.shows(1, 2, &shown));
        slots.by_handle.insert(1, (2, Some(shown.clone())));
        assert!(slots.shows(1, 2, &shown));
        shown.generation = Some(versions.record(structure(&resource, 256, true)));
        assert!(!slots.shows(1, 2, &shown));
    }

    #[test]
    fn detached_tlas_sees_first_submissions_recorded_late_in_reverse_order() {
        // Snapshot first, before the detached BLAS translators have even
        // entered MAP. Only one name has a reserved row.
        let table = [512, 0x8000];
        let mut map = std::collections::BTreeMap::<u64, Versions<u64>>::new();
        let mut arrivals = super::Arrivals::default();
        let mut writes = Vec::new();
        for name in [1024, 768, 512, 256] {
            let v = map.entry(name).or_insert_with(Versions::new);
            writes.push((name, v.record_on(name * 16, false, name)));
        }
        assert!(arrivals.absent(10, &table, &map).is_empty());
        // A later refit has translated but must not get ahead of the
        // first submitted build. One list is cancelled altogether.
        let later = map.get_mut(&256).unwrap().record_on(99, false, 99);
        for (name, g) in writes {
            let v = map.get_mut(&name).unwrap();
            if name == 1024 {
                v.take_pending(&g);
                continue;
            }
            v.submit(&g, false).unwrap();
            arrivals.note(11, name, g.allocation);
        }
        let rows = arrivals.absent(10, &table, &map);
        assert_eq!(rows.iter().map(|(name, g)| (*name, g.data)).collect::<Vec<_>>(), [(256, 4096), (768, 12288)]);
        let active_misses = [256, 512, 768].into_iter().filter(|name| {
            table[0] != *name && rows.binary_search_by_key(name, |r| r.0).is_err()
        }).count();
        assert_eq!(active_misses, 0);
        let owner = rows[0].1.clone();
        assert!(arrivals.absent(11, &table, &map).is_empty());
        let v = map.get_mut(&256).unwrap();
        v.submit(&later, false).unwrap();
        let replacement = v.record_on(4096, true, 101);
        v.submit(&replacement, false).unwrap();
        assert_eq!(arrivals.absent(10, &table, &map).len(), 1, "a recycled name cannot revive the old row");
        assert_eq!(owner.data, 4096, "the first submission keeps its owner for replay");
    }

    #[test]
    fn late_rows_resolve_only_the_exact_submitted_build_and_preserve_sorted_lookup() {
        let mut v = Versions::<i32>::new();
        let stale = v.record_on(1, false, 8);
        v.take_pending(&stale);
        let live = v.record_on(2, true, 9);
        let mut names = Vec::new();
        let mut offsets = Vec::new();
        for i in 1..=7 {
            names.extend([i * 256, i * 512]);
            offsets.push(i as u32 * 4);
        }
        let row = |row, g: &Arc<super::Generation<i32>>| super::PendingRow { row, build: g.build, allocation: g.allocation };
        let pending = [row(0, &stale), row(1, &stale), row(3, &live), row(4, &stale), row(5, &stale), row(6, &live)];
        let resolve = |v: &Versions<i32>| {
            let mut result = names.clone();
            let mut copies = offsets.clone();
            let missed = super::resolve_rows(&names, &offsets, &pending,
                |_, _, _, p| v.submitted.as_ref().is_some_and(|g| super::row_stands(g, p, |_| false)),
                |row, pair, offset| {
                    result[2 * row..2 * row + 2].copy_from_slice(&pair);
                    copies[row] = offset;
                });
            (result, copies, missed)
        };
        assert_eq!(resolve(&v).2, 6, "nothing submitted");
        v.submit(&live, false).unwrap();
        let (result, copies, missed) = resolve(&v);
        assert_eq!(missed, 4);
        assert_eq!(copies, [super::NONE, super::NONE, 12, 16, 16, 16, 28]);
        for (row, index) in [0, 0, 3, 4, 4, 4, 7].into_iter().enumerate() {
            assert_eq!(&result[2 * row..2 * row + 2], &[index * 256, index * 512]);
        }
        let replacement = v.record_on(3, true, 10);
        v.submit(&replacement, false).unwrap();
        assert_eq!(resolve(&v).2, 6, "a recycled address cannot revive a row");
    }

    /// Submit ahead: a top level recorded before an earlier submission's first
    /// build ran reserves the newest pending writer, a later recording's refit in
    /// place. The earlier build, submitted first, stands for the row when its
    /// bytes are the row's; another allocation or other bytes never do.
    #[test]
    fn a_late_row_stands_on_the_earlier_build_of_its_allocation() {
        let mut v = Versions::<(u64, u32)>::new();
        let first = v.record_on((0x1000, 64), false, 1);
        let refit = v.record_on((0x1000, 64), false, 2);
        assert_eq!(first.allocation, refit.allocation, "a refit in place keeps the allocation");
        let row = super::PendingRow { row: 0, build: refit.build, allocation: refit.allocation };
        let same = |g: &super::Generation<(u64, u32)>| super::row_stands(g, &row, |d| *d == (0x1000, 64));
        v.submit(&first, false).unwrap();
        assert!(same(v.submitted.as_ref().unwrap()), "the earlier build at the same bytes");
        assert!(!super::row_stands(v.submitted.as_ref().unwrap(), &row, |_| false), "other bytes");
        v.submit(&refit, false).unwrap();
        assert!(same(v.submitted.as_ref().unwrap()), "the reserved build itself");
        let moved = v.record_on((0x1000, 64), true, 3);
        v.submit(&moved, false).unwrap();
        assert!(!same(v.submitted.as_ref().unwrap()), "a replacement at the same address");
    }

    #[test]
    fn volatile_buckets_rebase_pending_rows_and_pin_their_owners() {
        let Some(device) = warp_device() else { return };
        let r = warp_buffer(&device).unwrap();
        let mut map = BTreeMap::<u64, Versions<Structure>>::new();
        for (addr, list) in [(256, 1), (512, 2), (1 << 22, 3), (2 << 22, 4)] {
            let v = map.entry(addr).or_insert_with(Versions::new);
            let g = v.record_on(structure(&r, addr, false), false, list);
            if list == 1 || list == 3 {
                v.submit(&g, false).unwrap();
            }
        }
        let mut chunks = super::LiveChunks::new();
        for id in [10, 2, 4] {
            let part = super::live_chunked_in(&mut chunks, &map, &mut Vec::new(),
                |entries| super::LivePart::collect(entries, id, 0));
            assert!(part.scoped);
            if super::tl_refit_every().is_some() {
                assert!(part.pending.is_empty());
                continue;
            }
            assert_eq!(part.offsets.len(), 4);
            assert_eq!(part.holds.chunks.len(), 3);
            let expected = [(1, 512), (3, 2 << 22)].into_iter()
                .filter(|(_, a)| map[a].list != id)
                .map(|(row, a)| super::PendingRow { row, build: map[&a].build, allocation: map[&a].allocation })
                .collect::<Vec<_>>();
            assert_eq!(part.pending, expected);
        }
    }

    /// The final locked pass checks the epoch on every path: a concurrent
    /// `show()` that retargets a slot after the dispatch's snapshot (on the
    /// fast path, no slot stale or unmade) is read again under the lock, so
    /// the dispatch keeps the new title's structure and its readers, and the
    /// earlier read is handed back to be dropped with no lock held.
    #[test]
    fn final_pass_reads_slots_again_after_a_concurrent_show() {
        let Some(device) = warp_device() else {
            eprintln!("no WARP device: slot epoch check skipped");
            return;
        };
        let resource = warp_buffer(&device).expect("a WARP buffer");
        let handle = 0x7A5E_5107_0000u64;
        let (old_title, new_title) = (0x7A5E_0000_B000u64, 0x7A5E_0000_C000);
        let make = |title: u64| {
            let mut guard = map();
            let v = guard.get_or_insert_default().entry(title).or_insert_with(Versions::new);
            let g = v.record_on(structure(&resource, title, true), false, 0x7A5E_0004);
            v.submit(&g, false).unwrap();
            g
        };
        let (old, new) = (make(old_title), make(new_title));
        let shown = |g: &Arc<super::Generation>| Shown { resource: resource.clone(), gpu: g.gpu, generation: Some(g.clone()) };
        heap_slots_mut().get_or_insert_with(Default::default).by_handle.insert(handle, (old_title, Some(shown(&old))));
        // The dispatch's snapshot: the slot shows the old title.
        let (mut slots, epoch) = slots_snapshot();
        assert!(slots.iter().any(|s| s.handle == handle && s.title == old_title));
        // A concurrent show() retargets the slot before the final pass.
        heap_slots_mut().get_or_insert_with(Default::default).by_handle.insert(handle, (new_title, Some(shown(&new))));
        let mut held = smallvec::SmallVec::new();
        let retired = slot_owners(&mut slots, epoch, &mut held);
        assert!(retired.iter().any(|s| s.handle == handle && s.title == old_title), "the earlier read is handed back");
        let slot = slots.iter().find(|s| s.handle == handle).unwrap();
        assert_eq!(slot.title, new_title);
        assert!(matches!(&slot.now, Some(SlotNow::Generation(g)) if Arc::ptr_eq(g, &new)));
        assert!(held.iter().any(|g| Arc::ptr_eq(g, &new)), "the new title's readers are kept");
        assert!(!held.iter().any(|g| Arc::ptr_eq(g, &old)), "the old title's are not");
        drop(retired);
        // Read at the current epoch, the pass keeps what it was given (other
        // tests may move the epoch meanwhile: the outcome is checked, not the path).
        let (mut again, at) = slots_snapshot();
        held.clear();
        drop(slot_owners(&mut again, at, &mut held));
        assert!(again.iter().any(|s| s.handle == handle && s.title == new_title));
        assert!(held.iter().any(|g| Arc::ptr_eq(g, &new)));
        drop((slots, again, held));
        let slot = heap_slots_mut().as_mut().and_then(|s| s.by_handle.remove(&handle));
        drop(slot);
        let gone: Vec<_> = {
            let mut guard = map();
            let m = guard.as_mut().unwrap();
            [old_title, new_title].map(|t| m.remove(&t)).into_iter().collect()
        };
        drop(gone);
    }

    #[test]
    fn destination_repeats_are_flagged() {
        let mut m: BTreeMap<u64, Versions<u32>> = BTreeMap::new();
        let a = m.entry(0x100).or_insert_with(Versions::new).record_on(1, false, 1);
        assert!(still_previous(&m, 0x100, Some(a.build)));
        assert!(still_previous(&m, 0x200, None));
        m.entry(0x200).or_insert_with(Versions::new).record_on(2, false, 2);
        assert!(!still_previous(&m, 0x200, None), "a newer writer stands");
        let mut dests = DestBatch::default();
        assert!(!dests.repeat(0x100));
        assert!(!dests.repeat(0x200));
        assert!(dests.repeat(0x100));
    }

    /// Adapted from NEAT v0.2.0 (clemthohere/NEAT-Xbox-compatibility-layer), GPL-3.0-or-later.
    #[test]
    fn cross_list_refit_promotes_to_full_build_and_same_batch_blas_is_visible() {
        // List 10 records an unsubmitted BLAS; list 20 must not treat it as a refit source.
        let mut v: Versions<u32> = Versions::new();
        let blas_l10 = v.record_on(1, false, 10);
        assert!(v.for_list(20).is_none(), "foreign unsubmitted BLAS is invisible to list 20");
        let flags = super::resolved_build_flags(super::ALLOW_UPDATE | super::PERFORM_UPDATE, None, false, 0x1234, false);
        assert_eq!(flags & super::PERFORM_UPDATE, 0, "cross-list refit promotes safely to full build");
        // The map's newest build is still list 10's: what `still_previous` checks list 20 against.
        assert_eq!(v.latest().map(|g| g.build), Some(blas_l10.build));

        // Same-list BLAS published on list 10 IS visible to a same-batch TLAS on list 10.
        assert!(Arc::ptr_eq(v.for_list(10).unwrap(), &blas_l10));
        // Once submitted, list 20 sees the submitted BLAS for refits too.
        assert!(v.submit(&blas_l10, false).is_some());
        assert!(Arc::ptr_eq(v.for_list(20).unwrap(), &blas_l10));
        // A newer foreign pending writer leaves list 20 on the submitted source,
        // while the optimistic check sees the newer build.
        let blas_l30 = v.record_on(2, false, 30);
        assert!(Arc::ptr_eq(v.for_list(20).unwrap(), &blas_l10));
        assert_eq!(v.latest().map(|g| g.build), Some(blas_l30.build));
    }

    /// Asserts `barriers` are scoped UAV barriers on `expected`, in order.
    fn assert_scoped(barriers: &[D3D12_RESOURCE_BARRIER], expected: &[&ID3D12Resource]) {
        assert_eq!(barriers.len(), expected.len());
        for (b, r) in barriers.iter().zip(expected) {
            assert_eq!(b.Type, D3D12_RESOURCE_BARRIER_TYPE_UAV);
            // SAFETY: UAV barriers just built.
            let on = unsafe { b.Anonymous.UAV.pResource.as_ref().map(Interface::as_raw) };
            assert_eq!(on, Some(r.as_raw()), "a barrier on each buffer copied into, never a global one");
        }
    }

    /// No copy: no barrier (never a global one). Two buffers, one copied
    /// into twice: one scoped barrier each. Ten buffers (past the eight
    /// inline, so the set spills to the heap), each copied into twice: ten
    /// barriers, in first-copied order.
    #[test]
    fn post_copy_barriers_are_scoped_and_deduplicated() {
        assert!(PostCopyBarriers::default().barriers().is_empty());
        let Some(device) = warp_device() else {
            eprintln!("no WARP device: scoped barrier check skipped");
            return;
        };
        let buffers: Vec<ID3D12Resource> = (0..10).map(|_| warp_buffer(&device).expect("a WARP buffer")).collect();
        let mut two = PostCopyBarriers::default();
        two.push(&buffers[0]);
        two.push(&buffers[1]);
        two.push(&buffers[0]);
        assert!(!two.buffers.spilled());
        assert_scoped(&two.barriers(), &[&buffers[0], &buffers[1]]);
        let mut many = PostCopyBarriers::default();
        for b in buffers.iter().chain(buffers.iter().rev()) {
            many.push(b);
        }
        assert!(many.buffers.spilled(), "more than the inline eight");
        assert_eq!(many.buffers.len(), buffers.len());
        assert_scoped(&many.barriers(), &buffers.iter().collect::<Vec<_>>());
    }

    /// A standalone WARP device (none: no WARP here).
    pub(super) fn warp_device() -> Option<ID3D12Device> {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
        use windows::Win32::Graphics::Dxgi::*;
        // SAFETY: a standalone WARP device.
        unsafe {
            let factory = CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
            let adapter: IDXGIAdapter = factory.EnumWarpAdapter().ok()?;
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device).ok()?;
            device
        }
    }

    /// A small committed UAV buffer on `device`.
    fn warp_buffer(device: &ID3D12Device) -> Option<ID3D12Resource> {
        warp_buffer_of(device, 256)
    }

    pub(super) fn warp_buffer_of(device: &ID3D12Device, size: u64) -> Option<ID3D12Resource> {
        use windows::Win32::Graphics::Dxgi::Common::*;
        let mut r: Option<ID3D12Resource> = None;
        // SAFETY: a committed buffer on a live device.
        unsafe {
            device
                .CreateCommittedResource(
                    &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                    D3D12_HEAP_FLAG_NONE,
                    &D3D12_RESOURCE_DESC {
                        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                        Width: size,
                        Height: 1,
                        DepthOrArraySize: 1,
                        MipLevels: 1,
                        Format: DXGI_FORMAT_UNKNOWN,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                        ..Default::default()
                    },
                    D3D12_RESOURCE_STATE_COMMON,
                    None,
                    &mut r,
                )
                .ok()?;
        }
        r
    }
}

// Adapted from larp-more-better v0.7.0, GPL-3.0-or-later (862f596).
#[cfg(test)]
mod rt_allocator_tests {
    use super::*;

    #[test]
    fn runs_matches_linear_first_fit_for_one_million_operations() {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut random = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let capacity = 32_768;
        let mut fast = Runs::new(capacity);
        let mut slow = BTreeMap::from([(0, capacity)]);
        let mut live = Vec::new();
        let mut peak_gaps = 0;
        let mut refused = 0;
        for operation in 0..1_000_000 {
            if !live.is_empty() && random() % 100 < 48 {
                let index = random() as usize % live.len();
                let (at, len) = live.swap_remove(index);
                fast.give(at, len);
                // Independent reference coalesces by walking neighboring
                // entries of the map after inserting the returned allocation.
                assert_eq!(slow.insert(at, len), None);
                let mut from = at;
                if let Some((&left, &size)) = slow.range(..at).next_back()
                    && left + size == at
                {
                    slow.remove(&at);
                    slow.insert(left, size + len);
                    from = left;
                }
                if let Some(right) = slow.remove(&(at + len)) {
                    *slow.get_mut(&from).unwrap() += right;
                }
            } else {
                let len = 1 + random() % if operation % 11 == 0 { 2048 } else { 128 };
                let first = slow.iter().find(|&(_, &available)| available >= len).map(|(&at, &available)| (at, available));
                let expected = first.map(|(at, available)| {
                    slow.remove(&at);
                    if available > len {
                        slow.insert(at + len, available - len);
                    }
                    at
                });
                assert_eq!(fast.take(len), expected, "allocation at operation {operation} for {len} bytes");
                if let Some(at) = expected {
                    live.push((at, len));
                } else {
                    refused += 1;
                }
            }
            peak_gaps = peak_gaps.max(slow.len());
            if operation % 257 == 0 {
                assert_eq!(fast.free, slow, "free runs at operation {operation}");
            }
        }
        assert_eq!(fast.free, slow);
        assert!(peak_gaps > 100 && refused > 1000);
    }

    #[test]
    fn runs_skip_a_failed_search_until_the_prefix_can_fit() {
        let mut runs = Runs::new(64);
        assert_eq!(runs.take(64), Some(0));
        runs.give(0, 8);
        runs.give(32, 16);
        assert_eq!(runs.take(17), None);
        let cursor = (runs.resume, runs.prefix_max);
        assert_eq!(cursor, (33, 16));
        assert_eq!(runs.take(18), None);
        assert_eq!((runs.resume, runs.prefix_max), cursor);
        assert_eq!(runs.take(16), Some(32));
        assert_eq!(runs.take(8), Some(0));
        assert_eq!(runs.take(1), None);
    }

    #[test]
    fn runs_zero_length_preserves_the_first_nonempty_run() {
        let mut runs = Runs::new(64);
        assert_eq!(runs.take(0), Some(0));
        assert_eq!(runs.take(64), Some(0));
        runs.give(8, 8);
        runs.give(32, 16);
        assert_eq!(runs.take(12), Some(32));
        assert_eq!(runs.take(0), Some(8));
        assert_eq!(runs.take(8), Some(8));
        assert_eq!(runs.take(4), Some(44));
    }

    #[test]
    fn runs_rewinds_to_start_of_coalesced_gap() {
        let mut runs = Runs::new(1000);
        for (at, size) in [(0, 8), (8, 16), (24, 12), (36, 16)] {
            assert_eq!(runs.take(size), Some(at));
        }
        runs.give(0, 8);
        runs.give(24, 12);
        assert_eq!(runs.take(32), Some(52));
        assert_eq!((runs.resume, runs.prefix_max), (52, 12));
        runs.give(8, 16);
        assert_eq!(runs.resume, 0);
        assert_eq!(runs.take(32), Some(0));
    }

    #[test]
    fn oversized_spares_use_the_smallest_fit_within_twice_the_request() {
        let pick = |len| pick_oversized_spare(&[16, 12, 10], len, |&size| size);
        assert_eq!(pick(4), None);
        assert_eq!(pick(5), Some(2));
        assert_eq!(pick(11), Some(1));
        assert_eq!(pick(16), Some(0));
        assert_eq!(pick(17), None);
        assert_eq!(oversized_spare_cap_for(8 << 30), 0);
        assert_eq!(oversized_spare_cap_for(10 << 30), 4);
        assert_eq!(oversized_spare_cap_for(16 << 30), 4);
    }

    #[test]
    fn oversized_spares_enforce_both_bytes_and_count() {
        let mib = 1 << 20;
        let mut kept = Vec::new();
        for len in [20 * mib, 10 * mib, 3 * mib, 2 * mib, mib, 33 * mib] {
            if oversized_spare_fits(kept.iter().copied(), 4, len) {
                kept.push(len);
            }
        }
        assert_eq!(kept, [20 * mib, 10 * mib, 2 * mib]);
        assert_eq!(kept.iter().sum::<u64>(), OVERSIZED_SPARE_BYTES);
        assert!(!oversized_spare_fits([mib; 4].into_iter(), 4, mib));
        assert!(!oversized_spare_fits([].into_iter(), 4, OVERSIZED_SPARE_BYTES + 1));
        assert!(!oversized_spare_fits([].into_iter(), 0, mib));
    }
}

/// Wave 6 ports from larp-more-better v0.6.3 (GPL-3.0-or-later): pooled
/// transient buffers, chunked live tables, traversal flags, lean barriers and
/// spare slabs.
#[cfg(test)]
mod wave6_rt_tests {
    use super::*;

    #[test]
    fn transient_pool_takes_the_smallest_fit_within_four_times_and_is_bounded() {
        let pool: TransientSpares<u32> = Mutex::new((Vec::new(), 0));
        let give_spare = |pool: &TransientSpares<u32>, spare| give_spare(pool, spare, TRANSIENT_SPARES_MAX_BYTES);
        assert!(take_spare(&pool, 1024).is_none());
        assert!(give_spare(&pool, SpareUav { resource: 1, cap: 1 << 20, since: 0 }).is_none());
        assert!(give_spare(&pool, SpareUav { resource: 2, cap: 64 << 10, since: 0 }).is_none());
        assert!(give_spare(&pool, SpareUav { resource: 3, cap: 128 << 10, since: 0 }).is_none());
        assert_eq!(pool.lock().unwrap().1, (1 << 20) + (192 << 10));
        // The smallest that fits.
        assert_eq!(take_spare(&pool, 100 << 10).map(|s| s.resource), Some(3));
        // A 1 MiB buffer is over four times a 64 KiB ask (and the 256 KiB floor).
        assert!(take_spare(&pool, 65 << 10).is_none());
        assert_eq!(take_spare(&pool, 4096).map(|s| s.resource), Some(2));
        assert_eq!(take_spare(&pool, 512 << 10).map(|s| s.resource), Some(1));
        assert!(pool.lock().unwrap().0.is_empty());
        assert_eq!(pool.lock().unwrap().1, 0, "bytes follow the buffers taken");

        // At most TRANSIENT_SPARES_MAX idle buffers...
        for i in 0..TRANSIENT_SPARES_MAX as u32 {
            assert!(give_spare(&pool, SpareUav { resource: i, cap: 64 << 10, since: 0 }).is_none());
        }
        assert_eq!(give_spare(&pool, SpareUav { resource: 99, cap: 64 << 10, since: 0 }), Some(99));
        pool.lock().unwrap().0.clear();
        pool.lock().unwrap().1 = 0;
        // ...and at most TRANSIENT_SPARES_MAX_BYTES of them.
        assert!(give_spare(&pool, SpareUav { resource: 1, cap: TRANSIENT_SPARES_MAX_BYTES / 2, since: 0 }).is_none());
        assert!(give_spare(&pool, SpareUav { resource: 2, cap: TRANSIENT_SPARES_MAX_BYTES / 2, since: 0 }).is_none());
        assert_eq!(give_spare(&pool, SpareUav { resource: 3, cap: 64 << 10, since: 0 }), Some(3));
    }

    #[test]
    fn idle_transients_age_out_and_reused_ones_stay() {
        let pool: TransientSpares<u32> = Mutex::new((Vec::new(), 0));
        let limit = TRANSIENT_SPARES_MAX_BYTES;
        assert!(give_spare(&pool, SpareUav { resource: 1, cap: 64 << 10, since: 10 }, limit).is_none());
        assert!(give_spare(&pool, SpareUav { resource: 2, cap: 128 << 10, since: 200 }, limit).is_none());
        // Within the idle bound: nothing goes.
        assert!(take_stale(&pool, 10 + TRANSIENT_IDLE_FRAMES, TRANSIENT_IDLE_FRAMES).is_empty());
        // Past it: only the burst's buffer goes, and its bytes with it.
        assert_eq!(take_stale(&pool, 11 + TRANSIENT_IDLE_FRAMES, TRANSIENT_IDLE_FRAMES), vec![1]);
        assert_eq!(pool.lock().unwrap().1, 128 << 10);
        // A buffer taken and given back is young again (steady frames reuse theirs).
        let s = take_spare(&pool, 100 << 10).unwrap();
        assert_eq!(s.resource, 2);
        assert!(give_spare(&pool, SpareUav { since: 1000, ..s }, limit).is_none());
        assert!(take_stale(&pool, 1000 + TRANSIENT_IDLE_FRAMES, TRANSIENT_IDLE_FRAMES).is_empty());
        // A frame count that went back (a new device) never underflows into age.
        assert!(take_stale(&pool, 0, TRANSIENT_IDLE_FRAMES).is_empty());
        assert_eq!(pool.lock().unwrap().0.len(), 1);
    }

    #[test]
    fn transient_caps_round_to_powers_of_two_and_giants_are_not_pooled() {
        let transient_cap = |need| transient_cap(need, TRANSIENT_SPARES_MAX_BYTES);
        assert_eq!(transient_cap(256), Some(64 << 10));
        assert_eq!(transient_cap(64 << 10), Some(64 << 10));
        assert_eq!(transient_cap((64 << 10) + 256), Some(128 << 10));
        assert_eq!(transient_cap(TRANSIENT_POOLED_MOST), Some(TRANSIENT_POOLED_MOST));
        assert_eq!(transient_cap(TRANSIENT_POOLED_MOST + 256), None);
    }

    /// Adapted from VODKA v0.8.0, GPL-3.0-or-later.
    #[test]
    fn transient_pools_shrink_under_pressure_and_on_small_cards() {
        let gib = 1u64 << 30;
        let figures = |used| crate::cardmem::Figures { budget: 10 * gib, system: 10 * gib, used };
        assert_eq!(transient_limit(false, 0, None), TRANSIENT_SPARES_MAX_BYTES);
        assert_eq!(transient_limit(true, 0, None), 16 << 20);
        assert_eq!(transient_limit(false, 0, Some(figures(4 * gib))), TRANSIENT_SPARES_MAX_BYTES);
        // Streaming pressure, or the card's use at its target less the reserve: none kept.
        assert_eq!(transient_limit(false, 1, None), 0);
        assert_eq!(transient_limit(true, 0, Some(figures(10 * gib - (512 << 20)))), 0);
        // A zero budget gives no signal.
        let none = crate::cardmem::Figures { budget: 0, system: 0, used: 9 * gib };
        assert_eq!(transient_limit(true, 0, Some(none)), 16 << 20);
        // No limit: nothing pooled, every buffer one-shot.
        let pool: TransientSpares<u32> = Mutex::new((Vec::new(), 0));
        assert_eq!(give_spare(&pool, SpareUav { resource: 1, cap: 64 << 10, since: 0 }, 0), Some(1));
        assert!(give_spare(&pool, SpareUav { resource: 2, cap: 8 << 20, since: 0 }, 16 << 20).is_none());
        assert_eq!(give_spare(&pool, SpareUav { resource: 3, cap: 16 << 20, since: 0 }, 16 << 20), Some(3));
        assert_eq!(transient_cap(64 << 10, 0), None);
        assert_eq!(transient_cap(17 << 20, 16 << 20), None);
        assert_eq!(transient_cap(1 << 20, 16 << 20), Some(1 << 20));
    }

    /// Adapted from VODKA v0.8.0, GPL-3.0-or-later.
    #[test]
    fn slabs_are_half_a_tile_heap_under_ten_gib() {
        let gib = 1u64 << 30;
        assert!(tight_vram_for(8 * gib) && tight_vram_for(10 * gib - 1));
        assert!(!tight_vram_for(10 * gib) && !tight_vram_for(12 * gib) && !tight_vram_for(0));
        assert_eq!(slab_size(true), 2 << 20);
        assert_eq!(slab_size(false), crate::heaps::FIXED_TILE_HEAP);
        assert_eq!(slab_own(slab_size(true)), 1 << 20);
        assert_eq!(slab_own(slab_size(false)), 2 << 20);
        // Two tight slabs fill one fixed tile heap.
        assert_eq!(2 * slab_size(true), crate::heaps::FIXED_TILE_HEAP);
        assert_eq!(slab_heap_kind(slab_size(tight_vram()), true), crate::heaps::rt_slab_kind(slab_size(tight_vram()), true));
        assert_eq!(slab_heap_kind(slab_size(tight_vram()), false), crate::heaps::rt_slab_kind(crate::heaps::FIXED_TILE_HEAP, false));
    }

    const COMPACT: u32 = ALLOW_COMPACTION;

    #[test]
    fn traversal_flags_fast_build_tlas_and_fast_trace_static_blas() {
        let on = |top, flags| traversal_flags_with(top, flags, true, true, FastTrace::TlasOnly);
        // TLAS: PREFER_FAST_BUILD, whatever the title asked.
        assert_eq!(on(true, 0), FAST_BUILD);
        assert_eq!(on(true, FAST_TRACE | ALLOW_UPDATE), FAST_BUILD | ALLOW_UPDATE);
        assert_eq!(on(true, FAST_TRACE | ALLOW_UPDATE | PERFORM_UPDATE), FAST_BUILD | ALLOW_UPDATE | PERFORM_UPDATE);
        // Static BLAS: PREFER_FAST_TRACE, other flags kept.
        assert_eq!(on(false, 0), FAST_TRACE);
        assert_eq!(on(false, FAST_BUILD | COMPACT), FAST_TRACE | COMPACT);
        assert_eq!(on(false, FAST_TRACE), FAST_TRACE);
        // Updatable (or updating) BLAS: the title's own.
        assert_eq!(on(false, ALLOW_UPDATE | FAST_BUILD), ALLOW_UPDATE | FAST_BUILD);
        assert_eq!(on(false, ALLOW_UPDATE | PERFORM_UPDATE), ALLOW_UPDATE | PERFORM_UPDATE);
        // The same answer for the size query and the build: a pure function.
        for flags in 0..0x40u32 {
            for top in [false, true] {
                assert_eq!(on(top, flags), on(top, flags));
                if flags & (FAST_BUILD | FAST_TRACE) != FAST_BUILD | FAST_TRACE {
                    assert_ne!(on(top, flags) & (FAST_BUILD | FAST_TRACE), FAST_BUILD | FAST_TRACE, "never both");
                }
            }
        }
    }

    #[test]
    fn traversal_flags_with_both_switches_off_keep_the_legacy_mode() {
        let off = |top, flags, legacy| traversal_flags_with(top, flags, false, false, legacy);
        // Default legacy: TLAS fast trace, BLAS untouched (issue #66's default).
        assert_eq!(off(true, FAST_BUILD, FastTrace::TlasOnly), FAST_TRACE);
        assert_eq!(off(false, FAST_BUILD, FastTrace::TlasOnly), FAST_BUILD);
        assert_eq!(off(false, 0, FastTrace::All), FAST_TRACE);
        assert_eq!(off(false, ALLOW_UPDATE, FastTrace::All), ALLOW_UPDATE);
        assert_eq!(off(true, FAST_BUILD, FastTrace::Off), FAST_BUILD);
        assert_eq!(off(false, 0, FastTrace::Off), 0);
        // One switch alone.
        assert_eq!(traversal_flags_with(true, 0, false, true, FastTrace::Off), 0);
        assert_eq!(traversal_flags_with(false, 0, true, false, FastTrace::TlasOnly), 0);
    }

    #[test]
    fn legacy_fast_trace_modes_parse() {
        assert_eq!(parse_fast_trace(None), FastTrace::TlasOnly);
        assert_eq!(parse_fast_trace(Some(" off ")), FastTrace::Off);
        assert_eq!(parse_fast_trace(Some("0")), FastTrace::Off);
        assert_eq!(parse_fast_trace(Some("all")), FastTrace::All);
        assert_eq!(parse_fast_trace(Some("blas")), FastTrace::All);
        assert_eq!(parse_fast_trace(Some("tlas")), FastTrace::TlasOnly);
    }

    #[test]
    fn lean_barriers_skip_the_post_transition_only_without_card_copies() {
        assert!(post_transition_skippable(true, false));
        assert!(!post_transition_skippable(true, true));
        assert!(!post_transition_skippable(false, false));
        assert!(!post_transition_skippable(false, true));
    }

    #[test]
    fn spare_slabs_default_to_four_and_clamp() {
        assert_eq!(parse_spare_slabs(None), SPARE_SLABS_DEFAULT);
        assert_eq!(SPARE_SLABS_DEFAULT, 4);
        assert_eq!(parse_spare_slabs(Some("0")), 0);
        assert_eq!(parse_spare_slabs(Some("off")), 0);
        assert_eq!(parse_spare_slabs(Some(" 8 ")), 8);
        assert_eq!(parse_spare_slabs(Some("99")), 32);
        assert_eq!(parse_spare_slabs(Some("lots")), SPARE_SLABS_DEFAULT);
    }

    /// A fake map entry: (card address, differs by list).
    type Fake = (u64, bool);

    fn collect(entries: std::collections::btree_map::Range<'_, u64, Fake>) -> LivePart {
        let mut part = LivePart::default();
        for (&name, &(gpu, scoped)) in entries {
            part.table.extend([name, gpu]);
            part.offsets.push(gpu as u32);
            part.scoped |= scoped;
        }
        part
    }

    fn flat(m: &BTreeMap<u64, Fake>) -> (Vec<u64>, bool) {
        let p = collect(m.range(..));
        (p.table, p.scoped)
    }

    const MIB4: u64 = 1 << LIVE_CHUNK_SHIFT;

    // Adapted from larp-more-better v0.7.0, GPL-3.0-or-later (862f596).
    #[test]
    fn obsolete_live_bucket_drops_cache_ownership_but_keeps_reader_holds() {
        let mut c = LiveChunks::new();
        let mut m = BTreeMap::from([(MIB4, (1, false)), (MIB4 + 16, (2, false)), (2 * MIB4, (3, false))]);
        let mut let_go = Vec::new();
        let mut cache = LiveCache::new();
        let snapshot = Arc::new(live_chunked_in(&mut c, &m, &mut let_go, collect));
        cache.put(1, Some(7), snapshot);
        let reader = cache.get(1, 7).unwrap();
        let weak = Arc::downgrade(&c.chunks[&1].holds);
        let unchanged = c.chunks[&2].clone();

        m.remove(&MIB4);
        c.mark(MIB4);
        let old = cache.take_before(2, 2).unwrap();
        let retired = remove_obsolete_live_chunks(&mut c);
        assert_eq!(retired.len(), 1);
        assert!(c.dirty.contains(&1));
        assert!(remove_obsolete_live_chunks(&mut c).is_empty());
        drop((old, retired));
        assert_eq!(weak.strong_count(), 1);
        drop(reader);
        assert!(weak.upgrade().is_none());

        let fresh = Arc::new(live_chunked_in(&mut c, &m, &mut let_go, collect));
        assert_eq!(fresh.table, flat(&m).0);
        assert!(Arc::ptr_eq(&unchanged, &c.chunks[&2]));
        cache.put(2, None, fresh);
        assert!(cache.take_before(2, 2).is_none(), "a rebuilt table survives pruning");
    }

    #[test]
    fn live_chunks_remake_only_marked_and_volatile_buckets() {
        let mut c = LiveChunks::new();
        let mut m: BTreeMap<u64, Fake> = BTreeMap::new();
        m.insert(MIB4, (1, false));
        m.insert(MIB4 + 0x1000, (2, false));
        m.insert(3 * MIB4, (3, true));
        let mut let_go = Vec::new();
        let first = live_chunked_in(&mut c, &m, &mut let_go, collect);
        assert!(c.primed);
        assert_eq!((first.table.clone(), first.scoped), flat(&m));
        assert_eq!(c.chunks.keys().copied().collect::<Vec<_>>(), [1], "a volatile bucket is never kept");
        assert_eq!(c.volatile.iter().copied().collect::<Vec<_>>(), [3]);
        assert_eq!(first.holds.chunks.len(), 2);

        // An unmarked change of a kept bucket is not read: it is kept.
        m.insert(MIB4, (100, false));
        let kept = live_chunked_in(&mut c, &m, &mut let_go, collect);
        assert_eq!(kept.table[..2], [MIB4, 1]);
        // Marked: the bucket's part goes at once and is made again.
        c.mark(MIB4);
        assert!(c.chunks.is_empty() && c.evicted.len() == 1);
        let marked = live_chunked_in(&mut c, &m, &mut let_go, collect);
        assert!(c.evicted.is_empty(), "evicted parts go to the caller to drop unlocked");
        assert_eq!(let_go.len(), 1);
        assert_eq!((marked.table, marked.scoped), flat(&m));

        // A volatile bucket that no longer differs by list is kept again.
        m.insert(3 * MIB4, (3, false));
        let settled = live_chunked_in(&mut c, &m, &mut let_go, collect);
        assert!(!settled.scoped && c.volatile.is_empty());
        assert_eq!(c.chunks.keys().copied().collect::<Vec<_>>(), [1, 3]);
        // A bucket left without names is forgotten.
        m.remove(&(3 * MIB4));
        c.mark(3 * MIB4);
        let emptied = live_chunked_in(&mut c, &m, &mut let_go, collect);
        assert_eq!(c.chunks.keys().copied().collect::<Vec<_>>(), [1]);
        assert_eq!((emptied.table, emptied.scoped), flat(&m));
        // A reset forgets everything; the next read is whole.
        assert_eq!(c.reset().len(), 1);
        assert!(!c.primed);
        m.insert(MIB4 + 0x2000, (5, false));
        assert_eq!(live_chunked_in(&mut c, &m, &mut let_go, collect).table, flat(&m).0);
    }

    #[test]
    fn marked_chunked_reads_equal_the_flat_read_after_any_changes() {
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let mut c = LiveChunks::new();
        let mut m: BTreeMap<u64, Fake> = BTreeMap::new();
        let mut let_go = Vec::new();
        for step in 0..2000 {
            let at = next(6) * MIB4 + next(32) * 0x2_0000;
            match next(4) {
                0 => {
                    m.remove(&at);
                }
                1 => {
                    m.insert(at, (step, next(8) == 0));
                }
                _ => {
                    if let Some(e) = m.get_mut(&at) {
                        e.0 = step;
                    }
                }
            }
            // Every change is said ([`bottoms_changed`]).
            c.mark(at);
            if next(3) == 0 {
                let read = live_chunked_in(&mut c, &m, &mut let_go, collect);
                let (table, scoped) = flat(&m);
                assert_eq!(read.table, table, "step {step}");
                assert_eq!(read.offsets.len() * 2, table.len());
                assert_eq!(read.scoped, scoped, "step {step}");
                assert!(read.table.chunks_exact(2).map(|p| p[0]).is_sorted(), "names in order");
            }
            if next(500) == 0 {
                let_go.extend(c.reset());
            }
        }
    }

    #[test]
    fn assembled_parts_interleave_kept_and_volatile_buckets_in_order() {
        let chunk = |name: u64| {
            Arc::new(LiveChunk { table: vec![name, 1], offsets: vec![0], holds: Arc::new(Holds::default()) })
        };
        let kept: BTreeMap<u64, Arc<LiveChunk>> = [(0, chunk(0x10)), (2, chunk(2 * MIB4)), (5, chunk(5 * MIB4))].into();
        let fresh = |name: u64| LivePart { table: vec![name, 2], offsets: vec![0], scoped: true, ..LivePart::default() };
        let out = assemble_parts(&kept, vec![(1, fresh(MIB4)), (3, fresh(3 * MIB4)), (9, fresh(9 * MIB4))]);
        let names: Vec<u64> = out.table.chunks_exact(2).map(|p| p[0]).collect();
        assert_eq!(names, [0x10, MIB4, 2 * MIB4, 3 * MIB4, 5 * MIB4, 9 * MIB4]);
        assert!(out.scoped);
        assert_eq!(out.holds.chunks.len(), 6);
        assert!(!assemble_parts(&kept, Vec::new()).scoped);
    }
}

/// `LARP_RT_TL_REFIT` (adapted from larp-more-better v0.6.3's
/// `tl_refit_plan_and_defaults_behave_conservatively`, GPL-3.0-or-later).
#[cfg(test)]
mod tl_refit_tests {
    use super::{
        ALLOW_COMPACTION, ALLOW_UPDATE, PERFORM_UPDATE, TlRefit, TlRefitCandidate, host_inputs, instance_activity,
        resolved_build_flags, tl_refit_every, tl_refit_every_from, tl_refit_flags, tl_refit_get, tl_refit_note,
        tl_refit_on_from, tl_refit_plan, update_compatible,
    };

    const DEST: u64 = 0x7700_0000;

    fn eligible() -> TlRefitCandidate {
        TlRefitCandidate {
            state: Some(TlRefit { build: 41, updates: 0, frame: 100, activity: 0xAC7 }),
            activity: Some(0xAC7),
            frame: 101,
            every: 8,
            block: true,
            standing: Some((DEST, true, true, true)),
            dest: DEST,
            title_flags: 0x4,
            posts: false,
            scratch: (4096, 1024),
        }
    }

    #[test]
    fn settings_default_on_only_under_wine_and_explicit_values_win() {
        // Unset: on under Wine, off on native Windows.
        assert!(tl_refit_on_from(None, true));
        assert!(!tl_refit_on_from(None, false));
        // Unrecognised values fall back to the platform default.
        assert!(tl_refit_on_from(Some("maybe"), true));
        assert!(!tl_refit_on_from(Some(""), false));
        for on in ["1", "on", " ON", "true", "yes"] {
            assert!(tl_refit_on_from(Some(on), false), "{on}");
            assert!(tl_refit_on_from(Some(on), true), "{on}");
        }
        for off in ["0", "off", " OFF", "false", "no"] {
            assert!(!tl_refit_on_from(Some(off), true), "{off}");
            assert!(!tl_refit_on_from(Some(off), false), "{off}");
        }
        assert_eq!(tl_refit_every_from(None), 8);
        assert_eq!(tl_refit_every_from(Some("0")), 1);
        assert_eq!(tl_refit_every_from(Some("4")), 4);
        assert_eq!(tl_refit_every_from(Some("100000")), 1000);
        assert_eq!(tl_refit_every_from(Some("x")), 8);
    }

    #[test]
    fn an_eligible_top_level_is_updated_then_rebuilt_every_n() {
        assert_eq!(tl_refit_plan(&eligible()), Some(1));
        let at = |updates| {
            TlRefitCandidate { state: Some(TlRefit { build: 41, updates, frame: 100, activity: 0xAC7 }), ..eligible() }
        };
        assert_eq!(tl_refit_plan(&at(6)), Some(7));
        // The 8th build is a full one again.
        assert_eq!(tl_refit_plan(&at(7)), None);
        assert_eq!(tl_refit_plan(&TlRefitCandidate { every: 1, ..eligible() }), None);
    }

    #[test]
    fn every_unsafe_case_falls_back_to_a_full_build() {
        let refused = [
            ("no state: never built for refits, or another writer since", TlRefitCandidate { state: None, ..eligible() }),
            ("nothing standing", TlRefitCandidate { standing: None, ..eligible() }),
            ("in a slab", TlRefitCandidate { block: false, ..eligible() }),
            ("moved", TlRefitCandidate { standing: Some((DEST + 256, true, true, true)), ..eligible() }),
            ("a bottom level there", TlRefitCandidate { standing: Some((DEST, false, true, true)), ..eligible() }),
            ("built without ALLOW_UPDATE", TlRefitCandidate { standing: Some((DEST, true, false, true)), ..eligible() }),
            ("source not ordered before", TlRefitCandidate { standing: Some((DEST, true, true, false)), ..eligible() }),
            ("stale", TlRefitCandidate { frame: 103, ..eligible() }),
            ("frame went backwards", TlRefitCandidate { frame: 99, ..eligible() }),
            ("compaction", TlRefitCandidate { title_flags: 0x4 | ALLOW_COMPACTION, ..eligible() }),
            ("the title's own update", TlRefitCandidate { title_flags: 0x4 | PERFORM_UPDATE, ..eligible() }),
            ("compacted size asked", TlRefitCandidate { posts: true, ..eligible() }),
            ("update scratch larger", TlRefitCandidate { scratch: (1024, 4096), ..eligible() }),
            ("no update size", TlRefitCandidate { scratch: (1024, 0), ..eligible() }),
            ("instances made active or inactive", TlRefitCandidate { activity: Some(0xAC8), ..eligible() }),
            ("instances not read", TlRefitCandidate { activity: None, ..eligible() }),
        ];
        for (why, c) in refused {
            assert_eq!(tl_refit_plan(&c), None, "{why}");
        }
        // Two frames old is still recent.
        assert_eq!(tl_refit_plan(&TlRefitCandidate { frame: 102, ..eligible() }), Some(1));
    }

    #[test]
    fn a_changed_description_is_never_updated() {
        // The planned update still passes the legality checks: another
        // instance count (signature) or other flags make it a full build.
        let built = tl_refit_flags(true, 0x4, true);
        assert_eq!(built, 0x4 | ALLOW_UPDATE);
        let source = Some((true, true, built, 64));
        let update = built | PERFORM_UPDATE;
        for amd in [false, true] {
            assert_eq!(resolved_build_flags(update, source, true, 64, amd), update);
            assert_eq!(resolved_build_flags(update, source, true, 65, amd) & PERFORM_UPDATE, 0);
            assert_eq!(resolved_build_flags(update | 0x8, source, true, 64, amd) & PERFORM_UPDATE, 0);
            assert_eq!(resolved_build_flags(update, Some((true, false, 0x4, 64)), true, 64, amd) & PERFORM_UPDATE, 0);
            assert_eq!(resolved_build_flags(update, Some((false, true, built, 64)), true, 64, amd) & PERFORM_UPDATE, 0);
        }
        assert!(update_compatible((true, true, built, 64), true, update, 64));
    }

    #[test]
    fn top_levels_are_sized_and_built_with_allow_update_alike() {
        assert_eq!(tl_refit_flags(false, 0x4, true), 0x4);
        assert_eq!(tl_refit_flags(true, 0x4, false), 0x4);
        let on = tl_refit_every().is_some();
        let top = host_inputs(true, 0, 4, &[], 0x1000).Flags.0 as u32;
        assert_eq!(top & ALLOW_UPDATE != 0, on);
        // The prebuild and the build make the same inputs, so the title's
        // sizes are the build's.
        let updated = host_inputs(true, PERFORM_UPDATE, 4, &[], 0x2000).Flags.0 as u32;
        assert_eq!(updated & !PERFORM_UPDATE, top);
        assert_eq!(host_inputs(false, 0, 0, &[], 0).Flags.0 as u32 & ALLOW_UPDATE, 0);
    }

    #[test]
    fn refit_state_is_kept_per_destination() {
        let dest = 0xF00D_0000;
        assert_eq!(tl_refit_get(dest), None);
        tl_refit_note(dest, Some((9, 77)), 0);
        assert_eq!(tl_refit_get(dest).map(|r| (r.build, r.updates, r.activity)), Some((9, 0, 77)));
        tl_refit_note(dest, Some((10, 78)), 3);
        assert_eq!(tl_refit_get(dest).map(|r| (r.build, r.updates, r.activity)), Some((10, 3, 78)));
        // An unknown active set: no later build updates it.
        tl_refit_note(dest, None, 0);
        assert_eq!(tl_refit_get(dest), None);
    }

    fn descs(bottoms: &[u64]) -> Vec<u8> {
        let mut out = vec![0u8; bottoms.len() * 64];
        for (d, b) in out.chunks_exact_mut(64).zip(bottoms) {
            d[..56].fill(0x5A);
            d[56..].copy_from_slice(&b.to_le_bytes());
        }
        out
    }

    #[test]
    fn the_active_set_follows_what_the_translation_pass_finds() {
        // (title, host) pairs sorted by title address.
        let table = [0x1000, 0xA000, 0x2000, 0xB000, 0x3000, 0xC000];
        let base = instance_activity(&descs(&[0x1000, 0x2000, 0, 0x9000]), &table);
        // Other bottom levels of the table, the same set: an update may.
        assert_eq!(base, instance_activity(&descs(&[0x3000, 0x1000, 0, 0x8000]), &table));
        // A null made a known bottom level, a known one unknown, the table
        // losing one: each changes it.
        assert_ne!(base, instance_activity(&descs(&[0x1000, 0x2000, 0x3000, 0x9000]), &table));
        assert_ne!(base, instance_activity(&descs(&[0x1000, 0x7000, 0, 0x9000]), &table));
        assert_ne!(base, instance_activity(&descs(&[0x1000, 0x2000, 0, 0x9000]), &[0x1000, 0xA000, 0x3000, 0xC000]));
        assert_eq!(base, instance_activity(&descs(&[0x1000, 0x2000, 0, 0x9000]), &table[..4]));
        // The count is part of it, also for all-inactive sets past 64.
        assert_ne!(instance_activity(&descs(&[0; 64]), &table), instance_activity(&descs(&[0; 65]), &table));
        let mut many = vec![0x1000u64; 130];
        let full = instance_activity(&descs(&many), &table);
        many[129] = 0;
        assert_ne!(full, instance_activity(&descs(&many), &table));
        assert_eq!(instance_activity(&[], &[]), instance_activity(&[], &table));
    }
}

/// Whether host ray tracing compacts its own copies of the title's structures
/// (asked by the raw reflection path, `crate::rrraw`, which needs compacted
/// static levels). Tequila's host structures always go through the
/// compaction modes above, so this is always on.
pub(crate) fn own_compaction() -> bool {
    true
}
