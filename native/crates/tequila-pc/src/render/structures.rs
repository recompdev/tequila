//! The recorder's part of [`super::super::rays`]: structures are built, brought up to date, made smaller, and bound.
use super::super::dlss_inputs::vram_trim;
use super::super::fast::Map;
use super::super::rays::{self, ALLOW_COMPACTION, ALLOW_UPDATE, Built, Edge, Geometry, Inputs, NOWHERE, PACKED_HEAD, Program as Step, SMALL_HEAD, TOP};
use super::super::rays::{MAX_GEOMETRIES, Prebuild};
pub(super) use super::super::rays::structures_opt;
use super::super::records;
use super::super::space::{BenchQueue, IdleBuildBuffer};
use super::*;
use crate::system::pieces;

/// Room for builds to work in, at first. A build that needs more gets it.
const BENCH: u64 = 32 << 20;
const IDLE_BENCHES: usize = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ScratchMode {
    Off,
    Trace,
    Trim,
}

fn wanted_scratch_mode(value: Option<&str>) -> ScratchMode {
    let value = value.unwrap_or_default().trim();
    if value.eq_ignore_ascii_case("trace") {
        ScratchMode::Trace
    } else if value.eq_ignore_ascii_case("trim") || rays::enabled(value) {
        ScratchMode::Trim
    } else {
        ScratchMode::Off
    }
}

/// `LARP_PC_RT_SCRATCH_TRIM=trim`: spare room for builds of ray tracing structures goes back when memory stays short; `trace` only says what would. Off by
/// default.
fn scratch_mode() -> ScratchMode {
    static MODE: std::sync::OnceLock<ScratchMode> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| wanted_scratch_mode(std::env::var("LARP_PC_RT_SCRATCH_TRIM").ok().as_deref()))
}

const SCRATCH_IDLE: std::time::Duration = std::time::Duration::from_secs(30);
const SCRATCH_TIGHT: std::time::Duration = std::time::Duration::from_secs(2);

/// The pipeline worker alone samples this policy, not the recorders that take benches.
#[derive(Default)]
pub(in crate::render) struct ScratchSweep {
    tight_since: Option<Instant>,
    // A persistent spare may be observed in many ticks; count observations, not allocations.
    eligible_samples: u64,
    max_eligible_bytes: u64,
}

impl ScratchSweep {
    fn observe_eligible(&mut self, bytes: u64) {
        if bytes != 0 {
            self.eligible_samples = self.eligible_samples.saturating_add(1);
            self.max_eligible_bytes = self.max_eligible_bytes.max(bytes);
        }
    }

    fn cutoff(&mut self, now: Instant, tight: bool) -> Option<Instant> {
        if !tight {
            self.tight_since = None;
            return None;
        }
        let since = *self.tight_since.get_or_insert(now);
        if now.saturating_duration_since(since) >= SCRATCH_TIGHT {
            now.checked_sub(SCRATCH_IDLE)
        } else {
            None
        }
    }
}

/// A return can precede the submission of the list which used a bench. Only retire after ALL
/// lists begun by the cutoff are through, and not after device removal.
fn completed_cutoff(cutoff: Option<Instant>, through: impl FnOnce(Instant) -> bool, healthy: impl FnOnce() -> bool) -> Option<Instant> {
    cutoff.filter(|&when| through(when) && healthy())
}

/// Preserve the newest bench for recurring work. A recorder can take and return a bench
/// while completion is being checked; its actual return time must be rechecked under the pool lock.
fn cold_bench<T>(pool: &[T], cutoff: Instant, returned: impl Fn(&T) -> Instant) -> Option<usize> {
    if pool.len() <= 1 {
        return None;
    }
    pool.iter().enumerate().filter(|(_, b)| returned(b) <= cutoff).min_by_key(|(_, b)| returned(b)).map(|(i, _)| i)
}

#[test]
fn rt_scratch_transient_eligibility_survives_report_intervals() {
    let mut sweep = ScratchSweep::default();
    assert_eq!((sweep.eligible_samples, sweep.max_eligible_bytes), (0, 0));
    // An eligible spare appears between log ticks, then disappears again.
    // The same spare observed twice is two samples, not twice its bytes saved.
    for bytes in [0, BENCH, BENCH, 0, 0] {
        sweep.observe_eligible(bytes);
    }
    assert_eq!((sweep.eligible_samples, sweep.max_eligible_bytes), (2, BENCH));
    for bytes in [BENCH * 2, 0, BENCH, 0, 0] {
        sweep.observe_eligible(bytes);
    }
    assert_eq!((sweep.eligible_samples, sweep.max_eligible_bytes), (4, BENCH * 2));
}

#[test]
fn rt_scratch_trim_is_explicitly_opt_in() {
    for value in [None, Some(""), Some("0"), Some("false"), Some("off"), Some("unknown")] {
        assert_eq!(wanted_scratch_mode(value), ScratchMode::Off);
    }
    assert_eq!(wanted_scratch_mode(Some(" TRACE ")), ScratchMode::Trace);
    for value in ["trim", "1", "yes", "on", "true"] {
        assert_eq!(wanted_scratch_mode(Some(value)), ScratchMode::Trim);
    }
}

#[test]
fn rt_scratch_pressure_must_be_sustained_and_restarts_after_relief() {
    use std::time::Duration;
    let now = Instant::now() + SCRATCH_IDLE;
    let mut sweep = ScratchSweep::default();
    assert_eq!(sweep.cutoff(now, false), None);
    assert_eq!(sweep.cutoff(now, true), None);
    assert_eq!(sweep.cutoff(now + Duration::from_secs(1), true), None);
    assert_eq!(sweep.cutoff(now + SCRATCH_TIGHT, true), Some(now + SCRATCH_TIGHT - SCRATCH_IDLE));
    assert_eq!(sweep.cutoff(now + Duration::from_secs(3), false), None);
    assert_eq!(sweep.cutoff(now + Duration::from_secs(4), true), None);
    assert_eq!(sweep.cutoff(now + Duration::from_secs(5), true), None);
    assert_eq!(sweep.cutoff(now + Duration::from_secs(6), true), Some(now + Duration::from_secs(6) - SCRATCH_IDLE));
}

#[test]
fn rt_scratch_retirement_requires_completed_lists_and_a_healthy_device() {
    let now = Instant::now();
    assert_eq!(completed_cutoff(None, |_| panic!("nothing to check"), || panic!("nothing to check")), None);
    assert_eq!(completed_cutoff(Some(now), |at| { assert_eq!(at, now); false }, || panic!("old work is still pending")), None);
    assert_eq!(completed_cutoff(Some(now), |_| true, || false), None);
    assert_eq!(completed_cutoff(Some(now), |at| at == now, || true), Some(now));
}

#[test]
fn rt_scratch_trim_preserves_a_warm_bench_and_rechecks_its_return_time() {
    use std::time::Duration;
    let now = Instant::now() + SCRATCH_IDLE;
    let cutoff = now - SCRATCH_IDLE;
    let old = cutoff - Duration::from_millis(1);
    let warm = cutoff + Duration::from_millis(1);
    let returned = |when: &Instant| *when;
    assert_eq!(cold_bench(&[], cutoff, returned), None);
    assert_eq!(cold_bench(&[old], cutoff, returned), None);
    assert_eq!(cold_bench(&[warm, now], cutoff, returned), None);
    assert_eq!(cold_bench(&[warm, cutoff], cutoff, returned), Some(1));
    assert_eq!(cold_bench(&[old, cutoff], cutoff, returned), Some(0));
    // A return racing the completion check has a newer timestamp and is ineligible.
    assert_eq!(cold_bench(&[now, warm], cutoff, returned), None);
}

/// Threads of a group of our programs, and what one thread of the unpacking of triangles does.
const THREADS: u32 = 64;
const TRIANGLES_A_THREAD: u32 = 2;

/// Keep the previous decode table, scratch reservations and position/build ordering with LARP_PC_RT_BATCH_OPT=0.
fn batch_opt() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::super::dlss_inputs::says("LARP_PC_RT_BATCH_OPT"))
}

// Prebuild sizes and the corner pipeline stay with their recorder when scratch is returned.
// Inputs::sum is already available for update eligibility, but omits instance count, stride
// and box count. Use it only to choose a slot. Compare the complete ordered shape on hits.
const SIZE_SLOTS: usize = 256;
/// Shapes a slot remembers, the last one asked for first. With one each, two of a few hundred structures that are brought up to date every
/// frame often come to the same slot, and the driver is asked for both every time.
const SIZE_WAYS: usize = 4;

/// `LARP_PC_STRUCTURES_OPT2=0`: a shape for each slot, and lists of descriptions and builds are kept only if they are short.
#[derive(Clone, Copy)]
pub(super) struct Opt2(pub(super) bool);

impl Default for Opt2 {
    fn default() -> Opt2 {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        Opt2(*ON.get_or_init(|| super::super::dlss_inputs::says("LARP_PC_STRUCTURES_OPT2")))
    }
}

#[derive(Default)]
struct SizeCache {
    slots: Vec<Prebuild>,
    #[cfg(test)]
    asked: usize,
}

impl SizeCache {
    fn get(&mut self, opt2: Opt2, of: &Inputs, geometry: &[Geometry], sum: u64, ask: impl FnOnce() -> [u64; 3]) -> [u64; 3] {
        if geometry.len() > MAX_GEOMETRIES {
            return ask();
        }
        let ways = if opt2.0 { SIZE_WAYS } else { 1 };
        if self.slots.len() != SIZE_SLOTS * ways {
            self.slots.resize_with(SIZE_SLOTS * ways, Prebuild::default);
        }
        let first = (sum as usize ^ of.count as usize) % SIZE_SLOTS * ways;
        let slot = &mut self.slots[first..first + ways];
        let key = (of.kind, of.wanted(), of.count);
        if let Some(i) = slot.iter().position(|s| s.matches(key, geometry)) {
            slot[..=i].rotate_right(1);
            return slot[0].sizes;
        }
        #[cfg(test)]
        {
            self.asked += 1;
        }
        let sizes = ask();
        // The one that was not asked for the longest makes room, and lends its list.
        slot.rotate_right(1);
        slot[0].remember(key, geometry, sizes);
        sizes
    }
}

// Four tightly packed corners per lane. A partial record, other strides, or an explicit
// choice of the existing corner shader keeps the one-corner path.
fn four_corners(words: &[u32]) -> bool {
    let [count, at, end, 8, _] = *words else { return false };
    count >= THREADS * 4 && at == 0 && SMALL_HEAD + 8 * u64::from(count) <= u64::from(end)
}

fn corner_pipeline(device: &ID3D12Device, signature: &ID3D12RootSignature, code: &[u8]) -> windows::core::Result<ID3D12PipelineState> {
    let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        pRootSignature: std::mem::ManuallyDrop::new(Some(signature.clone())),
        CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
        ..Default::default()
    };
    // SAFETY: both references live through creation. Release the extra COM reference on either path.
    unsafe {
        let result = device.CreateComputePipelineState(&desc);
        std::mem::ManuallyDrop::drop(&mut desc.pRootSignature);
        result
    }
}

const CORNERS: &[u8] = include_bytes!("../../shaders/programs/rays_corners4.dxil");

/// Memory of the card's for what lies between the engine's data and a structure: unpacked triangles and corners, the builder's own notes, and
/// the sizes structures can be made smaller to. What one build wrote there is of no use to the next.
pub(super) struct Bench {
    buffer: ID3D12Resource,
    va: u64,
    bytes: u64,
    used: u64,
}

/// Validate before publishing a build, so a missing allocation never becomes a GPU address.
pub(super) fn build_scratch(bench: &mut Option<Bench>) -> Result<&mut Bench, &'static str> {
    bench.as_mut().ok_or_else(|| {
        tracing::warn!("PC renderer: missing scratch for a ray structure build");
        "no scratch for a structure"
    })
}

pub(super) fn reset_build_scratch(bench: &mut Option<Bench>) {
    if let Some(bench) = bench {
        bench.used = 0;
    } else {
        tracing::warn!("PC renderer: missing scratch after inline ray structure builds");
    }
}

impl Bench {
    /// Room on the bench, which was seen to have it.
    fn reserve(&mut self, bytes: u64) -> u64 {
        let at = self.used;
        self.used = (at + bytes).next_multiple_of(256);
        debug_assert!(self.used <= self.bytes);
        self.va + at
    }

    /// Bytes at a title address, taken to the bench. Where they are then.
    fn take(&mut self, batch: &mut Batch, from: u64, len: u64) -> u64 {
        // Both copies resolve the same title range in finish(), before any consumer can run.
        if rays::rt_opt() && let Some(t) = batch.taken.iter().rev().take(2).find(|t| t.from == from && t.len == len) {
            if !batch_opt() {
                self.reserve(len);
            }
            return t.to;
        }
        let to = self.reserve(len);
        batch.taken.push(Taken { from, to, len });
        to
    }
}

// Only inline work on the same queue can rely on build barriers. Deferred
// builds read scratch prepared on graphics, so even another deferred build
// must wait for the previous Beside list before overwriting its inputs.
fn take_bench(pool: &mut Vec<IdleBuildBuffer>, bytes: u64, queue: BenchQueue, through: impl Fn(Instant) -> bool) -> Option<Bench> {
    let i = pool.iter().enumerate()
        .filter(|(_, b)| b.bytes >= bytes && b.queue == queue && b.queue != BenchQueue::Beside)
        .min_by_key(|(_, b)| b.bytes)
        .or_else(|| pool.iter().enumerate().find(|(_, b)| b.bytes >= bytes && through(b.returned)))?.0;
    let b = pool.swap_remove(i);
    Some(Bench { buffer: b.buffer, va: b.va, bytes: b.bytes, used: 0 })
}

fn put_bench(pool: &mut Vec<IdleBuildBuffer>, bench: Bench, queue: BenchQueue) -> Option<ID3D12Resource> {
    let Bench { buffer, va, bytes, .. } = bench;
    let mut spare = IdleBuildBuffer { buffer, va, bytes, queue, returned: Instant::now() };
    if pool.len() < IDLE_BENCHES {
        pool.push(spare);
        return None;
    }
    // Avoid pinning both slots to one busy queue while a different queue
    // repeatedly allocates. Within an order keep room for recurring large jobs.
    let same_order = pool.iter().all(|b| b.queue == pool[0].queue);
    if let Some(smallest) = pool.iter_mut().min_by_key(|b| (b.queue != queue, b.bytes))
        && (smallest.bytes < bytes || (same_order && smallest.queue != queue))
    {
        std::mem::swap(smallest, &mut spare);
    }
    Some(spare.buffer)
}

/// A structure the engine wants built.
struct Job {
    of: Inputs,
    to: u64,
    /// It is there already and its corners moved.
    again: bool,
    /// The engine's buffer that takes the size it can be made smaller to (0: none).
    size_to: usize,
    of_file: bool,
}

// Positions takes the whole transform plus twelve geometry words. The other
// kernels take five or six. Pass the exact length, never the padded tail.
enum RunWords {
    Inline([u32; 24], u8),
    Heap(Vec<u32>),
}

impl RunWords {
    fn new<const N: usize>(words: [u32; N], inline: bool) -> Self {
        const { assert!(N <= 24) };
        if !inline {
            return Self::Heap(words.to_vec());
        }
        let mut data = [0; 24];
        data[..N].copy_from_slice(&words);
        Self::Inline(data, N as u8)
    }
}

impl std::ops::Deref for RunWords {
    type Target = [u32];
    fn deref(&self) -> &[u32] {
        match self {
            Self::Inline(data, len) => &data[..*len as usize],
            Self::Heap(data) => data,
        }
    }
}

#[test]
fn inline_constants_match_each_kernel_without_padding() {
    fn check<const N: usize>() {
        let words: [u32; N] = std::array::from_fn(|i| 0x8000_0000 | i as u32);
        assert_eq!(&*RunWords::new(words, true), &*RunWords::new(words, false));
    }
    check::<5>();
    check::<6>();
    check::<24>();
}

/// One of our programs, with what it reads and writes.
struct Run {
    step: Step,
    words: RunWords,
    from: [u64; 2],
    to: u64,
    /// The second thing it writes, if it does.
    beside: u64,
    groups: u32,
}

/// After VK v0.9.2 (#20, GPL-3.0-or-later). All refreshes precede dispatch, and
/// decoded ranges stay read-only through both the position pass and the builds.
/// Keep only indices into the current unpacking list, never GPU addresses across
/// flushes. Even on a refit the same address can contain different bytes next time.
struct Decodes {
    slots: [[[u32; 2]; 256]; 2],
    batch: bool,
    v2: bool,
}

impl Default for Decodes {
    fn default() -> Self {
        Self { slots: [[[0; 2]; 256]; 2], batch: batch_opt(), v2: rays::rt_v2() }
    }
}

impl Decodes {
    /// Return the output and whether it was shared. make_room still budgets the
    /// full job before a possible flush, after which no producer can be assumed.
    fn output(&mut self, runs: &mut Vec<Run>, step: Step, from: u64, words: [u32; 5], reserve: impl FnOnce() -> u64, opt: bool) -> (u64, bool) {
        debug_assert!(matches!(step, Step::Triangles | Step::Corners));
        if opt {
            // A collision or an old slot is harmless. Only an exact match against
            // a live producer in this batch can supply the output.
            let index = (from.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> if self.batch { 56 } else { 59 }) as usize;
            let slot = &mut self.slots[usize::from(step == Step::Corners)][index];
            let find = |i: u32| runs.get(i as usize).filter(|run| run.step == step && run.from[0] == from && *run.words == words);
            if let Some(run) = find(slot[0]) {
                if !self.batch {
                    reserve();
                }
                return (run.to, true);
            }
            // Alternating meshes (including two offsets in one aligned SRV)
            // used to displace one another on every visit.
            if self.v2 && self.batch {
                if slot[1] != slot[0] && let Some(run) = find(slot[1]) {
                    slot.swap(0, 1);
                    return (run.to, true);
                }
                slot[1] = slot[0];
            }
            slot[0] = runs.len() as u32;
        }
        let to = reserve();
        let per_group = if step == Step::Triangles { THREADS * TRIANGLES_A_THREAD } else { THREADS };
        let groups = words[0].div_ceil(per_group);
        let words = RunWords::new(words, rays::cpu_opt());
        runs.push(Run { step, words, from: [from; 2], to, beside: 0, groups });
        (to, false)
    }
}

/// Runs of a phase write to places of their own, with no barrier between them. So they can go program by program, each program's in their order, and
/// not change it for every geometry. `kind`: the program's number, below 8.
fn by_program(runs: &[Run], grouped: bool, kind: impl Fn(&Run) -> u32 + Copy) -> impl Iterator<Item = (u32, &Run)> {
    let kinds = runs.iter().fold(0u8, |all, run| all | 1 << kind(run));
    let whole = !grouped || kinds.count_ones() < 2;
    (0..8).filter(move |&k| if whole { k == 0 } else { kinds >> k & 1 != 0 })
        .flat_map(move |k| runs.iter().map(move |run| (kind(run), run)).filter(move |&(of, _)| whole || of == k))
}

/// Records them, with our root signature set. `wide`: the program for four corners at a time. `opt`: grouped, and an output that stays is not set again.
///
/// # Safety
/// An open list; buffers that live as long as it runs, and whose outputs do not overlap.
unsafe fn dispatch(list: &ID3D12GraphicsCommandList7, rays: &rays::Rays, runs: &[Run], wide: Option<&ID3D12PipelineState>, opt: bool, v2: bool) {
    let bind_changes = rays::rt_opt();
    let used_only = bind_changes && v2;
    let mut inputs = [None; 2];
    let kind = |run: &Run| (run.step as u32) << 1 | u32::from(wide.is_some() && run.step == Step::Corners && four_corners(&run.words));
    let (mut last, mut outputs) = (None, [0; 2]);
    for (kind, run) in by_program(runs, opt, kind) {
        let wide = wide.filter(|_| kind & 1 != 0);
        // SAFETY: the caller's; programs of ours, whose root signature has these parameters.
        unsafe {
            if last != Some(kind) {
                last = Some(kind);
                list.SetPipelineState(wide.unwrap_or_else(|| rays.program(run.step)));
            }
            list.SetComputeRoot32BitConstants(0, run.words.len() as u32, run.words.as_ptr().cast(), 0);
            // All PSOs here share the bound root signature. Start afresh for each phase.
            // Both decode kernels (also vector and four-corner) use only t0 and u0.
            // Positions needs t1 for indices. Only Instances writes u1. Keep the
            // last *bound* values so a later change of program sees the right VA.
            for (i, from) in run.from.into_iter().enumerate() {
                if used_only && i == 1 && matches!(run.step, Step::Triangles | Step::Corners) {
                    continue;
                }
                if !bind_changes || inputs[i] != Some(from) {
                    inputs[i] = Some(from);
                    list.SetComputeRootShaderResourceView(1 + i as u32, from);
                }
            }
            for (i, to) in [run.to, if run.beside != 0 { run.beside } else { run.to }].into_iter().enumerate() {
                if used_only && i == 1 && run.step != Step::Instances {
                    continue;
                }
                if !opt || outputs[i] != to {
                    outputs[i] = to;
                    list.SetComputeRootUnorderedAccessView(3 + i as u32, to);
                }
            }
            list.Dispatch(if wide.is_some() { run.groups.div_ceil(4) } else { run.groups }, 1, 1);
        }
    }
}

/// Bytes of the engine's that a build reads as they are: from which title address, to where on the bench, how many.
struct Taken {
    from: u64,
    to: u64,
    len: u64,
}

/// Publish build/refit and triangle totals once per batch instead of two atomic adds per BLAS.
#[derive(Default)]
struct Bottoms {
    built: u64,
    updated: u64,
    triangles: u64,
}

impl Bottoms {
    fn publish(self, counts: &rays::Counts) {
        for (counter, n) in [(&counts.built, self.built), (&counts.updated, self.updated), (&counts.triangles, self.triangles)] {
            if n != 0 {
                counter.fetch_add(n, Relaxed);
            }
        }
    }
}

/// Builds that can run beside each other, and what has to run before them.
#[derive(Default)]
pub(super) struct Batch {
    /// Its builds may run apart ([`Recorder::goes_apart`]): all they read is on the bench.
    apart: bool,
    geometry: Vec<Geometry>,
    places: Vec<[u64; 2]>,
    taken: Vec<Taken>,
    unpacking: Vec<Run>,
    indices_reused: [u64; 2],
    bottoms: Bottoms,
    has_top: bool,
    /// What reads the same as the builds.
    beside: Vec<Run>,
    builds: Vec<Build>,
}

pub(super) struct Build {
    to: u64,
    of: Inputs,
    again: bool,
    /// Instances, where they are on the card.
    instances: u64,
    geometries: Vec<D3D12_RAYTRACING_GEOMETRY_DESC>,
    notes: u64,
    /// Where on the bench its smaller size goes, and the engine's buffer for that.
    size: Option<(Size, usize)>,
}

/// The size the engine is told for a smaller copy.
#[derive(Clone, Copy)]
enum Size {
    /// The card's answer, at this address on the bench.
    Asked(u64),
    /// Its full one, at this place in the tables' buffer ([`rays::Rays::kept_whole`]).
    Whole(u64),
}

#[cfg(test)]
impl Build {
    pub(super) fn updates(&self) -> bool {
        self.again
    }
}

/// CPU descriptors are copied into the command list by BuildRaytracingAccelerationStructure.
/// Only recycle them after that call, including on the deferred queue. Bound the retained
/// storage per recorder so an unusually large streaming job does not set a permanent peak.
#[derive(Default)]
pub(super) struct Spare {
    pub(super) opt2: Opt2,
    decodes: Decodes,
    sizes: SizeCache,
    corners: std::sync::OnceLock<Option<ID3D12PipelineState>>,
    descriptions: Vec<Vec<D3D12_RAYTRACING_GEOMETRY_DESC>>,
    /// The same by the power of two they have room for, so that a long list neither grows out of a short one nor goes to a short one's build.
    shelves: [Vec<Vec<D3D12_RAYTRACING_GEOMETRY_DESC>>; SHELVES],
    /// Descriptions all lists on the shelves have room for.
    shelved: usize,
    groups: Vec<Vec<Build>>,
    jobs: Vec<Job>,
    /// Where the builds go that are prepared or wait, and are not recorded yet.
    targets: Map<u64, ()>,
}

/// Lists for up to 1024 descriptions are kept...
const SHELVES: usize = 11;
/// ...and for so many in all, which is what 1024 lists of [`MAX_GEOMETRIES`] took before. The same for builds: 64 lists of 256.
const SHELVED: usize = 1024 * MAX_GEOMETRIES;
const GROUPED: usize = 64 * 256;

impl Spare {
    fn jobs(&mut self) -> Vec<Job> {
        if rays::cpu_opt2() { std::mem::take(&mut self.jobs) } else { Vec::new() }
    }

    fn keep_jobs(&mut self, mut jobs: Vec<Job>) {
        if rays::cpu_opt2() && jobs.capacity() <= 1024 {
            jobs.clear();
            self.jobs = jobs;
        }
    }

    fn descriptions(&mut self, count: usize) -> Vec<D3D12_RAYTRACING_GEOMETRY_DESC> {
        if self.opt2.0 && (1..=1 << (SHELVES - 1)).contains(&count) {
            let size = count.next_power_of_two();
            let shelf = size.ilog2() as usize;
            // (One twice as long serves, too.)
            let Some(v) = self.shelves[shelf..(shelf + 2).min(SHELVES)].iter_mut().find_map(Vec::pop) else { return Vec::with_capacity(size) };
            self.shelved -= v.capacity();
            return v;
        }
        if count == 0 || count > MAX_GEOMETRIES {
            return Vec::with_capacity(count);
        }
        let mut v = self.descriptions.pop().unwrap_or_default();
        v.reserve(count);
        v
    }

    fn clear(&mut self, group: &mut Vec<Build>) {
        for mut build in group.drain(..) {
            if self.opt2.0 {
                let room = build.geometries.capacity();
                if (1..1 << SHELVES).contains(&room) && self.shelved + room <= SHELVED {
                    build.geometries.clear();
                    self.shelved += room;
                    self.shelves[room.ilog2() as usize].push(build.geometries);
                }
                continue;
            }
            if self.descriptions.len() < 1024 && (1..=MAX_GEOMETRIES).contains(&build.geometries.capacity()) {
                build.geometries.clear();
                self.descriptions.push(build.geometries);
            }
        }
    }

    fn reclaim(&mut self, groups: &mut Vec<Vec<Build>>) {
        for mut group in groups.drain(..) {
            self.clear(&mut group);
            let keep = if self.opt2.0 {
                group.capacity() != 0 && self.groups.iter().map(Vec::capacity).sum::<usize>() + group.capacity() <= GROUPED
            } else {
                group.capacity() <= 256
            };
            if self.groups.len() < 64 && keep {
                self.groups.push(group);
            }
        }
    }

    /// Times the driver was asked for sizes, and where the lists of descriptions lie that wait for the next builds.
    #[cfg(test)]
    pub(super) fn kept(&self) -> (usize, Vec<usize>) {
        let mut lists: Vec<_> = self.shelves.iter().flatten().chain(&self.descriptions).map(|v| v.as_ptr() as usize).collect();
        lists.sort_unstable();
        (self.sizes.asked, lists)
    }
}

#[test]
fn completed_builds_lend_empty_storage_without_changing_deferred_descriptors() {
    let mut spare = Spare::default();
    let mut descriptors = spare.descriptions(2);
    descriptors.resize_with(2, Default::default);
    let first = descriptors.as_ptr();
    let mut queued = vec![vec![Build {
        to: 0, of: Inputs::of_nothing(), again: false, instances: 0, geometries: descriptors, notes: 0, size: None,
    }]];
    let other = spare.descriptions(1);
    assert_ne!(first, other.as_ptr());
    assert_eq!(queued[0][0].geometries.len(), 2);
    spare.reclaim(&mut queued);
    assert!(queued.is_empty() && spare.groups.pop().unwrap().is_empty());
    let reused = spare.descriptions(1);
    assert!(reused.is_empty());
    assert_eq!(first, reused.as_ptr());
}

#[test]
fn descriptions_are_kept_by_size_and_never_beyond_the_bound() {
    let build = |geometries| Build { to: 0, of: Inputs::of_nothing(), again: false, instances: 0, geometries, notes: 0, size: None };
    for opt2 in [true, false] {
        let mut spare = Spare { opt2: Opt2(opt2), ..Default::default() };
        // As many as they need, in an order that made short lists grow: the second time nothing is allocated.
        let counts = [1, 20, 25, 3, 32, 33, 200, 1000, 0];
        let mut lists = Vec::new();
        for turn in 0..3 {
            let mut group: Vec<_> = counts.iter().map(|&n| build(spare.descriptions(n))).collect();
            assert!(group.iter().zip(counts).all(|(b, n)| b.geometries.is_empty() && b.geometries.capacity() >= n));
            group.iter_mut().zip(counts).for_each(|(b, n)| b.geometries.resize_with(n, Default::default));
            spare.clear(&mut group);
            let now = spare.kept().1;
            assert_eq!(now.len() == counts.len() - 1, opt2, "{}", now.len());
            if opt2 && turn != 0 {
                assert_eq!(now, lists);
            }
            lists = now;
        }
        // Too long a one is nobody's.
        let mut group = vec![build(spare.descriptions(5000))];
        spare.clear(&mut group);
        assert_eq!(spare.kept().1, lists);
        let mut group: Vec<_> = (0..100).map(|_| build(Vec::with_capacity(1024))).collect();
        spare.clear(&mut group);
        assert!(spare.shelved <= SHELVED);
        assert_eq!(spare.shelved, spare.shelves.iter().flatten().map(Vec::capacity).sum::<usize>());
        // Lists of builds: a long one is kept, too, but not any number of them.
        let mut groups: Vec<Vec<Build>> = (0..40).map(|_| Vec::with_capacity(1000)).collect();
        spare.reclaim(&mut groups);
        assert_eq!(spare.groups.len(), if opt2 { GROUPED / 1000 } else { 0 });
    }
}

/// An address on the card as our programs take one: on 16 bytes, and what is left of it.
fn split(va: u64) -> (u64, u32) {
    (va & !15, (va & 15) as u32)
}

impl Renderer {
    fn build_bench(&self, bytes: u64, queue: BenchQueue) -> Result<Bench, String> {
        let trace = scratch_mode() != ScratchMode::Off;
        let counts = &self.rays.counts;
        if trace {
            counts.bench_requested_max.fetch_max(bytes, Relaxed);
        }
        if vram_trim() {
            let mut pool = self.space.benches.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(bench) = take_bench(&mut pool, bytes, queue, |when| self.lists.through(when)) {
                if trace {
                    counts.bench_hits.fetch_add(1, Relaxed);
                }
                return Ok(bench);
            }
        }
        if trace {
            counts.bench_misses.fetch_add(1, Relaxed);
        }
        let bytes = bytes.next_power_of_two().max(BENCH);
        let buffer = rays::own_buffer(&self.device, bytes)?;
        if trace {
            counts.bench_allocated.fetch_add(1, Relaxed);
            counts.bench_allocated_bytes.fetch_add(bytes, Relaxed);
        }
        // SAFETY: a plain query.
        let va = unsafe { buffer.GetGPUVirtualAddress() };
        Ok(Bench { buffer, va, bytes, used: 0 })
    }

    /// Examine the shared pool once a second, on the existing pipeline worker. The default path
    /// does no work here. Trace mode observes the same candidates without retiring resources.
    pub(in crate::render) fn sweep_scratch(&self, sweep: &mut ScratchSweep, turn: u64) {
        let mode = scratch_mode();
        if mode == ScratchMode::Off {
            return;
        }
        let now = Instant::now();
        let tight = super::super::limit::pressure() == super::super::limit::Pressure::Tight;
        let cutoff = sweep.cutoff(now, vram_trim() && tight);
        let cutoff = completed_cutoff(cutoff, |when| self.lists.through(when), || {
            // SAFETY: a plain query of the renderer's device. A removed device may signal fences without finishing work.
            unsafe { self.device.GetDeviceRemovedReason() }.is_ok()
        });
        let (mut eligible_bytes, mut retired) = (0, None);
        if let Some(cutoff) = cutoff {
            let mut pool = self.space.benches.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(i) = cold_bench(&pool, cutoff, |b| b.returned) {
                eligible_bytes = pool[i].bytes;
                if mode == ScratchMode::Trim {
                    retired = Some(pool.swap_remove(i));
                }
            }
        }
        // Observe every enabled sweep, even when no report is due.
        sweep.observe_eligible(eligible_bytes);
        let counts = &self.rays.counts;
        if let Some(retired) = retired {
            counts.bench_trimmed.fetch_add(1, Relaxed);
            counts.bench_trimmed_bytes.fetch_add(retired.bytes, Relaxed);
            // Never release the COM resource while holding the pool lock.
            drop(retired);
        }
        // Cumulative allocation metrics, not a measurement of physical residency. No per-build logging.
        if turn.is_multiple_of(5) {
            let (count, capacity, oldest) = {
                let pool = self.space.benches.lock().unwrap_or_else(|e| e.into_inner());
                (pool.len(), pool.iter().map(|b| b.bytes).sum::<u64>(), pool.iter().map(|b| now.saturating_duration_since(b.returned).as_millis()).max().unwrap_or(0))
            };
            let n = |v: &AtomicU64| v.load(Relaxed);
            let (eligible_samples, max_eligible_bytes) = (sweep.eligible_samples, sweep.max_eligible_bytes);
            tracing::info!(
                "PC renderer: RT scratch {mode:?}: tight={tight} pool_buffers={count} pool_bytes={capacity} oldest_return_ms={oldest} eligible_bytes={eligible_bytes} eligible_samples={eligible_samples} max_eligible_bytes={max_eligible_bytes}; \
                 max_pool_request_bytes={} pool_hits={} pool_misses={} allocations={} allocated_bytes={} returns={} returned_bytes={} trims={} trimmed_bytes={}",
                n(&counts.bench_requested_max),
                n(&counts.bench_hits),
                n(&counts.bench_misses),
                n(&counts.bench_allocated),
                n(&counts.bench_allocated_bytes),
                n(&counts.bench_returns),
                n(&counts.bench_returned_bytes),
                n(&counts.bench_trimmed),
                n(&counts.bench_trimmed_bytes),
            );
        }
    }

    /// Native structure records normally contain the GPU address directly. A
    /// title address must translate to a known, built structure before use.
    pub(in crate::render) fn pt_structure(&self, root: u64) -> Option<(u64, u64)> {
        let at = if self.rays.holds(root) { root } else {
            let title = self.space.title_address(root);
            if title >= crate::render::space::SPAN { return None }
            self.space.va(title)
        };
        let (_, built) = self.rays.at(at)?;
        Some((at, built?.sum))
    }
}

impl Recorder {
    fn bench_queue(&self) -> BenchQueue {
        if self.compute_queue { BenchQueue::Compute(self.block) } else { BenchQueue::Graphics }
    }

    fn return_bench(&mut self, queue: BenchQueue) {
        if vram_trim() && self.apart.is_empty() && let Some(bench) = self.bench.take() {
            let r = self.shared();
            if scratch_mode() != ScratchMode::Off {
                r.rays.counts.bench_returns.fetch_add(1, Relaxed);
                r.rays.counts.bench_returned_bytes.fetch_add(bench.bytes, Relaxed);
            }
            let excess = put_bench(&mut r.space.benches.lock().unwrap_or_else(|e| e.into_inner()), bench, queue);
            if let Some(buffer) = excess {
                // The list can still be open. Use the same delayed retirement as a grown bench.
                r.rays.no_longer(buffer);
            }
        }
    }

    /// The engine builds structures: for each its record (its sizes, the buffer for its smaller size, what it is made of), where it goes, and
    /// whether it is there already (empty: none of them).
    ///
    /// # Safety
    /// As [`Recorder::begin`]; records of the engine's.
    pub(crate) unsafe fn build(&mut self, records: &[usize], to: &[u64], again: &[u8]) {
        // structures() can begin a new list. Only an already open one has bindings.
        if self.open.is_some() {
            self.release_for_write(None);
        }
        let job = |(i, (&record, &to)): (usize, (&usize, &u64))| {
            let again = again.get(i).is_some_and(|&a| a != 0);
            // SAFETY: the caller's.
            let (of, size_to) = unsafe { (get::<Inputs>(record + 0x28), get::<usize>(record + 0x20)) };
            let small = !again && of.kind != TOP && of.flags & ALLOW_COMPACTION != 0;
            Job { of, to, again, size_to: if small { size_to } else { 0 }, of_file: false }
        };
        let mut jobs = self.spare.jobs();
        jobs.extend(records.iter().zip(to).enumerate().map(job));
        // SAFETY: the caller's.
        unsafe { self.structures(&jobs) };
        self.spare.keep_jobs(jobs);
    }

    /// The engine unpacks structures of the game's files: they are built out of the geometry that came with them.
    ///
    /// # Safety
    /// As [`Self::build`].
    pub(crate) unsafe fn unpack(&mut self, to: &[u64], records: &[usize]) {
        if self.open.is_some() {
            self.release_for_write(None);
        }
        let known = records.iter().zip(to).filter(|(record, to)| **record != 0 && **to != 0);
        let mut jobs = self.spare.jobs();
        // SAFETY: the caller's.
        jobs.extend(known.map(|(&record, &to)| Job { of: unsafe { get(record + 0x28) }, to, again: false, size_to: 0, of_file: true }));
        // SAFETY: the caller's.
        unsafe { self.structures(&jobs) };
        self.spare.keep_jobs(jobs);
    }

    /// The engine makes structures smaller: from where, to where.
    ///
    /// # Safety
    /// As [`Recorder::begin`].
    pub(crate) unsafe fn make_small(&mut self, from: &[u64], to: &[u64]) {
        // SAFETY: the caller's, all the way down.
        unsafe {
            if from.is_empty() || !self.shared().rays.on() || !self.begin() {
                return;
            }
            self.release_for_write(None);
            self.barriers();
            self.traces();
            let r = self.shared();
            let Some(list) = self.list() else { return };
            self.mark(clock::STRUCTURES, || "structures for rays".into());
            self.tracker.memory();
            self.tracker.emit(&list);
            for (&from, &to) in from.iter().zip(to) {
                let Some((source, room)) = r.rays.compaction(from, to) else {
                    r.why("a structure to be made smaller that was never built, or has no memory of ours");
                    continue;
                };
                if source.flags & ALLOW_COMPACTION == 0 || source.small {
                    r.why("a structure to be made smaller that was not built for it");
                    self.structures(&[Job { of: Inputs::of_nothing(), to, again: false, size_to: 0, of_file: false }]);
                    continue;
                }
                debug_assert!(room != 0);
                // (Told the full size, the engine makes that much room. Should it ever be less, a whole copy would write past it.)
                let asked = r.rays.kept_whole(source.flags);
                let whole = asked && r.rays.at(from).is_some_and(|(full, _)| full <= room);
                let mode = if whole { D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_CLONE } else { D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT };
                list.CopyRaytracingAccelerationStructure(to, from, mode);
                r.rays.counts.kept_whole.fetch_add(whole.into(), Relaxed);
                r.rays.counts.no_room.fetch_add((asked && !whole).into(), Relaxed);
                r.rays.made_small(from, to);
                r.rays.counts.made_small.fetch_add(1, Relaxed);
            }
            rays::build_barrier(&list, Edge::Compacted, self.compute_queue);
            self.tracker.memory();
            self.worked = true;
        }
    }

    /// The structure an entry of a table names. One that was never built is one with nothing in it.
    ///
    /// # Safety
    /// As [`Recorder::begin`].
    pub(super) unsafe fn structure_of(&mut self, n: usize, i: usize, entry: u32) -> u64 {
        // SAFETY: the caller's.
        unsafe { self.traces() };
        let r = self.shared();
        // SAFETY: the caller's.
        let Some(at) = (unsafe { self.structure_named(n, i, entry) }) else { return r.rays.nothing };
        // Nerr / beef-71 0950df6 (GPL-3.0-or-later). Classify a single snapshot, preserving Tequila's diagnostics.
        match r.rays.at(at) {
            Some((_, Some(_))) => return at,
            Some(_) if r.rays.on() => {
                r.rays.counts.early.fetch_add(1, Relaxed);
            }
            None if r.rays.on() => r.why_of("a structure for rays where none has memory", || format!("{at:#x}")),
            _ => {}
        }
        r.rays.nothing
    }

    /// The address in the record there, whether something is built at it or not.
    ///
    /// # Safety
    /// As [`Recorder::begin`].
    pub(in crate::render) unsafe fn structure_named(&mut self, n: usize, i: usize, entry: u32) -> Option<u64> {
        // SAFETY: the caller's; a record of ours has eight words.
        let at = unsafe {
            let record = self.cell(n, i, entry).record;
            if record == 0 { None } else { records::structure_of(&get::<records::Words>(record as usize)) }
        };
        at.filter(|&at| at != 0)
    }

    unsafe fn structures(&mut self, jobs: &[Job]) {
        // SAFETY: the caller's, all the way down.
        unsafe {
            if jobs.is_empty() || !self.shared().rays.on() || !self.begin() {
                return;
            }
            self.barriers();
            if self.apart.is_empty() {
                // (A list that could not be sent takes the builds that waited for it along.)
                self.spare.targets.clear();
                // (From the start of the bench: builds of an earlier list that work there have to be through.)
                self.traces();
                if let Some(b) = &mut self.bench {
                    b.used = 0;
                }
            }
            let r = self.shared();
            let mut batch = std::mem::take(&mut self.batch);
            batch.apart = self.goes_apart();
            for job in jobs {
                if let Err(why) = self.prepare(&mut batch, job) {
                    if r.rays.at(job.to).is_none() {
                        r.why_of(&why, || format!("{}: {} of {}{}", r.rays.whereabouts(job.to), if job.of.kind == TOP { "instances" } else { "geometries" }, job.of.count, if job.again { ", again" } else { "" }));
                    } else {
                        r.why(&why);
                    }
                    // Rays may come to it nevertheless: then there is nothing in it.
                    if let Some((room, None)) = r.rays.at(job.to)
                        && room >= r.rays.least
                        && job.of.count != 0
                    {
                        let _ = self.prepare(&mut batch, &Job { of: Inputs::of_nothing(), to: job.to, again: false, size_to: 0, of_file: false });
                    }
                }
            }
            self.finish(&mut batch);
            self.return_bench(self.bench_queue());
            if rays::cpu_opt() {
                self.batch = batch;
            }
            if listing::rays() {
                for job in jobs.iter().filter(|j| j.of.kind == TOP) {
                    let mut instances = vec![0u8; 64 * job.of.count as usize];
                    if r.space.read(r.space.title_address(job.of.at), instances.as_mut_ptr(), instances.len() as u64) {
                        listing::lay(format!("-top-{:x}.bin", job.to), instances);
                    }
                }
            }
            if listing::on() {
                let pipe = if self.compute_queue { Pipe::Async } else { Pipe::Compute };
                let what: Vec<String> = jobs.iter().map(|j| format!("{:#x}{} of {}", j.to, if j.again { " again" } else { "" }, j.of.count)).collect();
                self.write_down(pipe, &format!("structures {}", what.join(", ")), None, None, None);
            }
        }
    }

    /// Keeps all that rays can hit for files beside the frame's list, if it is wanted ([`listing::rays`]).
    ///
    /// # Safety
    /// As [`Recorder::begin`].
    pub(crate) unsafe fn keep_rays(&mut self) {
        // SAFETY: the caller's; buffers that live as long as the renderer.
        unsafe {
            if !listing::rays() || !self.begin() {
                return;
            }
            self.barriers();
            self.traces();
            let Some(list) = self.list() else { return };
            let r = self.shared();
            self.tracker.memory();
            self.tracker.emit(&list);
            for (end, buffer, bytes) in r.rays.all() {
                listing::keep(&list, &r.device, end.into(), buffer, 0, bytes);
            }
            listing::lay("-structures.txt".into(), r.rays.text().into_bytes());
            listing::lay("-past.txt".into(), r.rays.past().into_bytes());
            self.tracker.memory();
            self.worked = true;
        }
    }

    /// The card's address of bytes of the engine's (0: they are nowhere).
    fn on_card(&mut self, address: u64, len: u64) -> u64 {
        let space = &self.shared().space;
        let address = space.title_address(address);
        crate::render::lives::gives(crate::render::lives::For::Rays, address, len);
        let backed = address != 0 && space.backed(address, len);
        if address != 0 && (!backed || space.any_copied(address, len)) && !space.any_shown(address, len) && pieces::around(address as usize).is_none() {
            // Streamed memory whose buffer is gone: copy it instead of opening the page in place for good.
            match space.copy_for_now(address, len) {
                Ok(true) => {}
                Ok(false) => self.reach("a ray structure's input", address, len),
                Err(why) => {
                    self.shared().why_of("a ray structure's input is gone", || why.clone());
                    return 0;
                }
            }
        } else if !backed || !rays::rt_opt() {
            self.reach("a ray structure's input", address, len);
        }
        if rays::rt_opt() {
            // Record exactly the same VA that the command will use.
            let va = space.va(address);
            if let Some(touch) = self.touch().filter(|_| address != 0) {
                touch.bytes(va, len, false);
            }
            return va;
        }
        self.reads_at(address, len);
        space.va(address)
    }

    /// Adds a job to those that can run beside each other. What is in the way of it runs first.
    unsafe fn prepare(&mut self, batch: &mut Batch, job: &Job) -> Result<(), String> {
        let mut geometries = std::mem::take(&mut batch.geometry);
        // SAFETY: the caller's.
        let done = unsafe { self.prepare_of(batch, job, &mut geometries) };
        // (A job that cannot be done lends its list to the next one, too.)
        if rays::cpu_opt() && (done.is_ok() || self.spare.opt2.0) {
            batch.geometry = geometries;
        }
        done
    }

    unsafe fn prepare_of(&mut self, batch: &mut Batch, job: &Job, geometries: &mut Vec<Geometry>) -> Result<(), String> {
        let r = self.shared();
        let all = &r.rays;
        let (room, before) = all.at(job.to).ok_or("a structure without memory of ours")?;
        let top = job.of.kind == TOP;
        let reuse = rays::cpu_opt();
        let opt = rays::rt_opt();
        // SAFETY: the caller's: geometry the engine has described.
        unsafe { job.of.geometries_into(geometries) };
        let geometries = &geometries[..];
        let sum = job.of.sum(geometries);
        let again = job.again && before.is_some_and(|b| b.sum == sum && b.flags & ALLOW_UPDATE != 0 && all.may_be_updated(top, b.flags, job.of.wanted()));
        // Skip `GetRaytracingAccelerationStructurePrebuildInfo` on identical bottom-level `PERFORM_UPDATE` refits:
        // for `!top`, `before.sum == sum` guarantees geometry count, flags, formats, and vertex/index counts match.
        // (`top` ignores `job.of.count` in `Inputs::sum`, so it always re-queries.)
        let cached_scratch = if !top && again { all.update_scratch(job.to) } else { 0 };
        let (update_scratch, notes) = if cached_scratch != 0 {
            (cached_scratch, cached_scratch.max(256).next_multiple_of(256))
        } else {
            // (Asked now: what the engine was told once may have been for fewer instances.)
            let ask = || all.sizes(&job.of, geometries);
            let sizes = if structures_opt() { self.spare.sizes.get(self.spare.opt2, &job.of, geometries, sum, ask) } else { ask() };
            if !again && sizes[0] > room {
                return Err("a structure that takes more than its memory".into());
            }
            (if top { 0 } else { sizes[2] }, sizes[if again { 2 } else { 1 }].max(256).next_multiple_of(256))
        };

        // Where everything is, before anything is written down of it.
        let instances = if top { self.on_card(job.of.at, 64 * u64::from(job.of.count)) } else { 0 };
        if top && job.of.count != 0 && instances == 0 {
            return Err("a structure whose instances are nowhere".into());
        }
        batch.places.clear();
        batch.places.reserve(geometries.len());
        let mut triangles = 0u32;
        let mut scratch = 0u64;
        for g in geometries {
            let [numbers, corners] = g.bytes();
            if opt {
                // Size decoded outputs and deferred snapshots while their source
                // lengths are in hand, without three more walks of the geometry.
                triangles += g.triangles();
                let [indices, vertices] = g.unpacked();
                scratch += if batch.apart && indices == 0 { numbers.next_multiple_of(256) } else { indices };
                scratch += if batch.apart && vertices == 0 { corners.next_multiple_of(256) } else { vertices };
            }
            let numbers_at = if g.counts().0 != 0 { self.on_card(g.numbers_at(), numbers) } else { 0 };
            // (What says how to read small corners lies in front of them.)
            let head = if g.small() { SMALL_HEAD } else { 0 };
            let corners_at = match if corners != 0 { self.on_card(g.corners_at() - head, head + corners) } else { 0 } {
                0 => 0,
                at => at + head,
            };
            if numbers != 0 && g.counts().0 != 0 && numbers_at == 0 || corners != 0 && corners_at == 0 {
                return Err("a structure whose triangles are nowhere".into());
            }
            batch.places.push([numbers_at, corners_at]);
        }

        if top && crash::on() {
            // SAFETY: the caller's.
            unsafe { self.look_at(job) };
        }
        let descriptions = if top { 64 * u64::from(job.of.count) } else { 0 };
        // (What the builder would read where the engine has it is taken from there first: a build that runs apart may still read when the card
        // writes the next corners there.)
        let apart = batch.apart;
        let taken = |g: &Geometry, i: usize| if apart && g.unpacked()[i] == 0 { g.bytes()[i].next_multiple_of(256) } else { 0 };
        if !opt {
            let taken_bytes: u64 = geometries.iter().map(|g| taken(g, 0) + taken(g, 1)).sum();
            scratch = taken_bytes + geometries.iter().map(|g| g.unpacked().iter().sum::<u64>()).sum::<u64>();
            triangles = geometries.iter().map(Geometry::triangles).sum();
        }
        let needs = notes + 512 + descriptions + scratch;
        // SAFETY: the caller's.
        unsafe { self.make_room(batch, needs, job.to) }?;
        let bench = build_scratch(&mut self.bench)?;
        if reuse && batch.builds.capacity() == 0 {
            batch.builds = self.spare.groups.pop().unwrap_or_default();
        }
        let descriptors = if reuse { self.spare.descriptions(geometries.len()) } else { Vec::with_capacity(geometries.len()) };
        let mut build = Build { to: job.to, of: job.of, again, instances, geometries: descriptors, notes: 0, size: None };
        let form = crate::render::renewed::normals::form();
        let kept = if top { 4 * u64::from(job.of.count) } else { 4 * (geometries.len() as u64 + 2) + form.bytes() * u64::from(triangles) };
        let is = Built { flags: job.of.wanted(), sum, small: again && before.is_some_and(|b| b.small) };
        if is.small {
            all.counts.small_updated.fetch_add(1, Relaxed);
        }
        let same = before == Some(is);
        let place = if (reuse && again && !top) || (opt && same) { all.updated(job.to, is, kept, top) } else { all.built(job.to, is, kept, top) };
        // (One that came from there is there already.)
        if cached_scratch == 0 {
            all.set_update_scratch(job.to, update_scratch);
        }
        // A structure that may be brought up to date keeps its unpacked indices: they do not change between refits.
        let use_ib_cache = !top && (is.flags & ALLOW_UPDATE) != 0;
        if !top && (!again || !use_ib_cache) {
            all.clear_cached_ibs(job.to);
        }

        let mut first = 0;
        for (i, g) in geometries.iter().enumerate() {
            let [mut numbers_at, mut corners_at] = batch.places[i];
            let [numbers, corners] = g.unpacked();
            if numbers != 0 {
                let key = (g.numbers_at(), g.triangles(), g.counts().1, g.turned());
                let hit = (use_ib_cache && again).then(|| all.cached_ib_hit(job.to, i, key, numbers, self.number)).flatten();
                if let Some(va) = hit {
                    numbers_at = va;
                } else {
                    let (from, at) = split(numbers_at);
                    let end = Self::end_of(&r.space, g.numbers_at(), at);
                    let words = [g.triangles(), at, end, g.counts().1, u32::from(g.turned())];
                    // Its own place is taken only when the batch has no output of the same numbers to share.
                    let reserve = || {
                        let own = use_ib_cache.then(|| all.cached_ib(job.to, i, key, numbers, false, self.number)).flatten();
                        own.map_or_else(|| bench.reserve(numbers), |(va, _)| va)
                    };
                    let (output, shared) = self.spare.decodes.output(&mut batch.unpacking, Step::Triangles, from, words, reserve, opt);
                    if shared && use_ib_cache {
                        all.forget_cached_ib(job.to, i);
                    }
                    numbers_at = output;
                    batch.indices_reused[usize::from(again)] += u64::from(shared);
                }
            } else {
                if g.turned() {
                    r.why("a geometry whose triangles are turned and not packed");
                }
                if numbers_at != 0 && taken(g, 0) != 0 {
                    numbers_at = bench.take(batch, g.numbers_at(), g.bytes()[0]);
                }
            }
            if corners != 0 {
                let (from, at) = split(corners_at - SMALL_HEAD);
                let end = Self::end_of(&r.space, g.corners_at() - SMALL_HEAD, at);
                let words = [g.counts().1, at, end, g.stride() as u32, 0];
                corners_at = self.spare.decodes.output(&mut batch.unpacking, Step::Corners, from, words, || bench.reserve(corners), opt).0;
            } else if corners_at != 0 && taken(g, 1) != 0 {
                corners_at = bench.take(batch, g.corners_at(), g.bytes()[1]);
            }
            // (Rows of four floats, in the record itself.)
            let rows = match g.transform() {
                0 => [1.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                // SAFETY: the caller's.
                at => unsafe { get(at as usize) },
            };
            let moved = if g.transform() == 0 {
                0
            } else {
                let (at, to) = Self::room_in(r, &mut self.piece, 48, 16);
                // SAFETY: room for them.
                unsafe { to.cast::<[f32; 12]>().write_unaligned(rows) };
                r.views.tables.va + at
            };
            build.geometries.push(g.for_card([moved, numbers_at, corners_at]));
            if place != NOWHERE {
                let ((from, at), (others, numbers_from)) = (split(corners_at), split(numbers_at));
                let here = if g.counts().1 == 0 { 0 } else { g.triangles() };
                let mut words = [0; 24];
                words[..12].copy_from_slice(&rows.map(f32::to_bits));
                words[12..16].copy_from_slice(&[here, first, i as u32, form.of(geometries.len())]);
                words[16..20].copy_from_slice(&[g.corners_format(), if g.small() { 12 } else { g.stride() as u32 }, at, g.counts().1]);
                words[20..].copy_from_slice(&[g.number_bytes(), numbers_from, place, triangles]);
                let words = RunWords::new(words, reuse);
                let of_nothing = r.nothing.va;
                let from = [if from == 0 { of_nothing } else { from }, if others == 0 { of_nothing } else { others }];
                batch.beside.push(Run { step: Step::Positions, words, from, to: all.pool(), beside: 0, groups: here.div_ceil(THREADS).max(1) });
            }
            first += g.triangles();
        }
        if top && job.of.count != 0 {
            let (table, [low, high, entries]) = all.places();
            let (from, at) = split(instances);
            let words = RunWords::new([job.of.count, at, place, low, high, entries], reuse);
            let beside = bench.reserve(descriptions);
            build.instances = beside;
            batch.unpacking.push(Run { step: Step::Instances, words, from: [from, table], to: all.pool(), beside, groups: job.of.count.div_ceil(THREADS) });
        }
        build.notes = bench.reserve(notes);
        if job.size_to != 0 {
            let size = if all.kept_whole(is.flags) {
                let (at, to) = Self::room_in(r, &mut self.piece, 8, 8);
                // SAFETY: room for it. The list copies it, so it still comes after what was in the engine's buffer before.
                unsafe { to.cast::<u64>().write_unaligned(room) };
                Size::Whole(at)
            } else {
                Size::Asked(bench.reserve(8))
            };
            build.size = Some((size, job.size_to));
        }
        batch.builds.push(build);
        if rays::cpu_opt2() && !opt {
            self.spare.targets.insert(job.to, ());
        }
        if !reuse {
            batch.places = Vec::new();
        }

        let c = &all.counts;
        if top {
            batch.has_top = true;
            c.of_instances.fetch_add(1, Relaxed);
            c.instances.fetch_add(job.of.count.into(), Relaxed);
        } else {
            if batch_opt() {
                if again {
                    batch.bottoms.updated += 1;
                } else {
                    batch.bottoms.built += 1;
                }
                batch.bottoms.triangles += u64::from(triangles);
            } else {
                if again { &c.updated } else { &c.built }.fetch_add(1, Relaxed);
                c.triangles.fetch_add(triangles.into(), Relaxed);
            }
            if !opt || job.again && !again {
                c.anew.fetch_add(u64::from(job.again && !again), Relaxed);
            }
            if !opt || job.of_file {
                c.of_files.fetch_add(u64::from(job.of_file), Relaxed);
                if job.of_file && same {
                    c.repeated_files.fetch_add(1, Relaxed);
                }
            }
        }
        Ok(())
    }

    /// What the instances of a structure name that the builder must not see ([`crash`]): read from the card's memory, slowly.
    unsafe fn look_at(&self, job: &Job) {
        let r = self.shared();
        for i in 0..job.of.count {
            let mut d = [0u32; 16];
            // SAFETY: our own words; memory that was seen to be there.
            if !unsafe { r.space.read(r.space.title_address(job.of.at + 64 * u64::from(i)), d.as_mut_ptr().cast(), 64) } {
                r.why("instances that cannot be read");
                return;
            }
            let at = u64::from(d[14]) | u64::from(d[15]) << 32;
            let bad = match r.rays.at(at) {
                Some((_, Some(built))) if built.flags & !0x3f == 0 => None,
                Some((_, Some(_))) => Some("an instance of a structure with odd flags"),
                Some((_, None)) => Some("an instance of a structure nobody built"),
                None if at == 0 => Some("an instance of no structure"),
                None if r.rays.holds(at) => Some("an instance of a structure that was given back or never taken"),
                None => Some("an instance of a structure that is not ours"),
            };
            if let Some(why) = bad {
                r.why_of(why, || format!("{i} of {} for {:#x}: {d:x?}", job.of.count, job.to));
            }
            if d[..12].iter().any(|f| f & 0x7f80_0000 == 0x7f80_0000) {
                r.why_of("an instance that lies nowhere", || format!("{i} of {} for {:#x}: {d:x?}", job.of.count, job.to));
            }
        }
    }

    /// How far a program of ours may read from an address of the engine's on, counted from the 16 bytes it lies in (`at` behind them).
    fn end_of(space: &Space, address: u64, at: u32) -> u32 {
        (space.room(space.title_address(address)) + u64::from(at)).min(0xffff_fff0) as u32 & !3
    }

    /// Sees to it that the bench has room for a build. (`to`: what is built there twice is built one after the other.)
    unsafe fn make_room(&mut self, batch: &mut Batch, bytes: u64, to: u64) -> Result<(), String> {
        let full = self.bench.as_ref().is_none_or(|b| b.used + bytes > b.bytes);
        let scan = || batch.builds.iter().chain(self.apart.iter().flatten()).any(|b| b.to == to);
        // With room already on the bench there is no fallible preparation left.
        // Register the target in the same probe that tests for a duplicate.
        let register = rays::cpu_opt2() && rays::rt_opt();
        let twice = if rays::cpu_opt2() {
            let known = if register && !full { self.spare.targets.insert(to, ()).is_some() } else { self.spare.targets.contains_key(&to) };
            debug_assert_eq!(known, scan());
            known
        } else {
            scan()
        };
        if full || twice {
            // SAFETY: the caller's.
            unsafe {
                self.finish(batch);
                self.build_here();
            }
        }
        if self.bench.as_ref().is_none_or(|b| bytes > b.bytes) {
            let r = self.shared();
            let bench = r.build_bench(bytes, self.bench_queue())?;
            if let Some(old) = self.bench.replace(bench) {
                r.rays.no_longer(old.buffer);
            }
        }
        if register && (full || twice) {
            // build_here cleared the previous group. Publish only after allocation succeeded.
            self.spare.targets.insert(to, ());
        }
        Ok(())
    }

    /// Whether what is built now can run on another queue, beside the lists that follow this one.
    fn goes_apart(&self) -> bool {
        // Submission joins the build fence on graphics lists marked by traces() and before
        // graphics signals to other queues. Never defer from a compute context. Count those
        // calls even with the switch off so an inline build isn't mistaken for graphics work.
        let requested = beside_on();
        let r = self.shared();
        let c = &r.rays.counts;
        let blocked = if self.compute_queue {
            &c.on_compute
        } else if !requested {
            &c.disabled
        } else if listing::on() {
            // A captured frame must contain all its own builds.
            &c.listed
        } else if !r.lists.beside() {
            &c.no_queue
        } else {
            c.eligible.fetch_add(1, Relaxed);
            return true;
        };
        blocked.fetch_add(1, Relaxed);
        false
    }

    /// What comes next in the list reads or changes structures: those that are being built are waited for ([`Open::traces`]), and those that
    /// wait for the list's end are built now.
    ///
    /// # Safety
    /// As [`Recorder::begin`].
    pub(super) unsafe fn traces(&mut self) {
        if let Some(open) = &mut self.open {
            open.traces = true;
        }
        if !self.apart.is_empty() {
            // SAFETY: the caller's.
            unsafe { self.build_here() };
            self.return_bench(self.bench_queue());
        }
    }

    /// Records deferred builds on the original list, which may have bound CBVs in the meantime.
    unsafe fn build_here(&mut self) {
        let mut groups = std::mem::take(&mut self.apart);
        if !groups.is_empty() && self.open.is_some() {
            self.release_for_write(None);
            // SAFETY: the caller's.
            unsafe { self.builds(&groups, self.compute_queue) };
            if rays::cpu_opt() {
                self.spare.reclaim(&mut groups);
                self.apart = groups;
            }
            self.tracker.memory();
            self.shared().rays.counts.in_line.fetch_add(1, Relaxed);
        }
        // (Whoever comes here has no batch half prepared.)
        self.spare.targets.clear();
        if let Some(b) = &mut self.bench {
            b.used = 0;
        }
    }

    /// The builds that wait, in a list by itself for the queue beside the graphics queue. It runs behind the list that was just sent, which
    /// put everything they read on the bench; whoever reads or changes structures waits for it.
    ///
    /// # Safety
    /// As [`Recorder::begin`]; no list is open.
    pub(super) unsafe fn build_apart(&mut self, mut open: Open) {
        let mut groups = std::mem::take(&mut self.apart);
        let r = self.shared();
        open.name = listing::number();
        work::begins(&open);
        self.open = Some(open);
        // SAFETY: the caller's.
        unsafe { self.builds(&groups, true) };
        self.spare.targets.clear();
        if rays::cpu_opt() {
            self.spare.reclaim(&mut groups);
            self.apart = groups;
        }
        let Some(mut open) = self.open.take() else { return };
        if let Some(clock) = clock::running() {
            clock.close(&mut open);
        }
        work::ends(&open);
        trail::ends(&open);
        // SAFETY: a list of ours, recorded on this thread.
        if let Err(e) = unsafe { open.list.Close() } {
            r.why(&format!("a list of builds that does not close: {e}"));
            r.lists.waste(open);
            return;
        }
        crash::sent(&mut open);
        r.rays.counts.apart.fetch_add(1, Relaxed);
        r.lists.send_beside(open, self.token);
        // Publish the scratch only after the last list that uses it has been sent.
        self.return_bench(BenchQueue::Beside);
    }

    /// Records everything of a batch but its builds. Those wait for the list's end, or come right behind it.
    unsafe fn finish(&mut self, batch: &mut Batch) {
        if batch.builds.is_empty() {
            return;
        }
        let r = self.shared();
        let Some(list) = self.list() else { return };
        let inline = !batch.apart && rays::cpu_opt() && self.apart.is_empty();
        let reuse_list = inline && rays::rt_opt();
        let batched = batch_opt();
        let has_top = std::mem::take(&mut batch.has_top);
        if batched {
            std::mem::take(&mut batch.bottoms).publish(&r.rays.counts);
        }
        // Positions and BLAS both read the decoded inputs. Positions writes only
        // the separate triangle pool. BeforeBuild covers Unpacked for both readers,
        // and Built waits for both writers. Keep RDNA2's explicit serialization.
        // With plain geometry there is no producer at all. Move the same explicit
        // AS wait ahead of Positions so the builder needn't wait for pool writes.
        let together = batched && reuse_list && !has_top && !batch.beside.is_empty() && r.rays.at_once().is_none()
            && (!batch.unpacking.is_empty() || rays::rt_v2() && batch.taken.is_empty());
        if !batch.unpacking.is_empty() || !batch.beside.is_empty() || !batch.taken.is_empty() {
            self.mark(clock::UNPACKING, || "structures for rays: unpacking".into());
        }
        self.tracker.memory();
        self.tracker.emit(&list);
        let corners = if structures_opt() && batch.unpacking.iter().any(|s| s.step == Step::Corners && four_corners(&s.words)) {
            self.spare.corners.get_or_init(|| {
                if std::env::var_os("LARP_PC_RT_CORNERS").is_some() {
                    return None;
                }
                match corner_pipeline(&r.device, &r.rays.signature, CORNERS) {
                    Ok(pso) => Some(pso),
                    Err(e) => {
                        tracing::warn!("PC renderer: four-corner pipeline unavailable, using ordinary unpacking: {e}");
                        None
                    }
                }
            }).as_ref()
        } else {
            None
        };
        // SAFETY: the caller's list; buffers that live as long as it runs; programs of ours, whose root signature has these parameters.
        unsafe {
            let run = |runs: &[Run]| dispatch(&list, &r.rays, runs, corners, rays::cpu_opt2(), rays::rt_v2());
            if !batch.unpacking.is_empty() || !batch.beside.is_empty() {
                list.SetComputeRootSignature(&r.rays.signature);
                self.state = 0;
                self.sets[1] = Set::default();
            }
            if let Some(bench) = &self.bench {
                for t in &batch.taken {
                    r.rays.counts.copied.fetch_add(t.len, Relaxed);
                    let (mut from, mut to, mut len) = (r.space.title_address(t.from), t.to - bench.va, t.len);
                    while len != 0 {
                        let Some((buffer, at)) = r.space.place(from) else {
                            r.why("corners that are nowhere by now");
                            break;
                        };
                        let run = r.space.run(from, len);
                        list.CopyBufferRegion(&bench.buffer, to, buffer, at, run);
                        (from, to, len) = (from + run, to + run, len - run);
                    }
                }
            }
            let (dispatch, copy) = (!batch.unpacking.is_empty(), !batch.taken.is_empty());
            if dispatch {
                run(&batch.unpacking);
            }
            if together {
                rays::build_barrier(&list, Edge::BeforeBuild, self.compute_queue);
            }
            if dispatch || copy {
                // With no position pass (notably TLAS), BeforeBuild on this very
                // list covers all of Unpacked. Deferred builds still need both.
                if !together && (!reuse_list || !batch.beside.is_empty()) {
                    if dispatch && !copy {
                        rays::barrier_after_unpack(&list);
                    } else {
                        rays::build_barrier(&list, Edge::Unpacked { dispatch, copy }, self.compute_queue);
                    }
                }
                let unpacked = if batched && !has_top {
                    batch.unpacking.len()
                } else {
                    batch.unpacking.iter().filter(|r| r.step != Step::Instances).count()
                } as u64;
                if unpacked != 0 || !reuse_list {
                    r.rays.counts.unpacked.fetch_add(unpacked, Relaxed);
                }
                for (counter, hits) in r.rays.counts.indices_reused.iter().zip(std::mem::take(&mut batch.indices_reused)) {
                    if hits != 0 {
                        counter.fetch_add(hits, Relaxed);
                    }
                }
            }
            if !batch.beside.is_empty() {
                run(&batch.beside);
            }
            // Darner 667a533 (GPL-3.0-or-later). Finish the side dispatches even when
            // the following builds are deferred to another list.
            if r.rays.at_once().is_some() && !batch.beside.is_empty() {
                rays::barrier(&list);
            }
        }
        self.tracker.memory();
        self.worked = true;
        batch.taken.clear();
        batch.unpacking.clear();
        batch.beside.clear();
        if inline {
            // Synchronous builds can lend their storage directly. Queued builds must
            // retain ownership of every geometry until builds() records the group.
            // SAFETY: the same open list and live inputs as above. Reuse its COM reference.
            unsafe {
                if reuse_list {
                    if !together {
                        rays::build_barrier(&list, Edge::BeforeBuild, self.compute_queue);
                    }
                    self.group(&list, &batch.builds, self.compute_queue);
                } else {
                    self.builds(std::slice::from_ref(&batch.builds), self.compute_queue);
                }
            }
            self.tracker.memory();
            r.rays.counts.in_line.fetch_add(1, Relaxed);
            reset_build_scratch(&mut self.bench);
            self.spare.clear(&mut batch.builds);
            self.spare.targets.clear();
        } else {
            self.apart.push(std::mem::take(&mut batch.builds));
            if !batch.apart {
                // SAFETY: the caller's.
                unsafe { self.build_here() };
            }
        }
        if !rays::cpu_opt() {
            // make_room can finish a batch while prepare still needs its places.
            *batch = Batch { apart: batch.apart, places: std::mem::take(&mut batch.places), ..Default::default() };
        }
    }

    /// Records builds, each group behind the one before it.
    unsafe fn builds(&mut self, groups: &[Vec<Build>], compute: bool) {
        let Some(list) = self.list() else { return };
        rays::build_barrier(&list, Edge::BeforeBuild, compute);
        for group in groups {
            // SAFETY: the caller's.
            unsafe { self.group(&list, group, compute) };
        }
    }

    unsafe fn group(&mut self, list: &ID3D12GraphicsCommandList7, builds: &[Build], compute: bool) {
        let r = self.shared();
        // SAFETY: the caller's list; buffers that live as long as it runs.
        unsafe {
            let at_once = r.rays.at_once();
            // The clock already coalesces adjacent marks of one kind. Keep every
            // individual marker when either diagnostic stream is active.
            let detailed = !rays::rt_opt() || crash::on() || trail::on();
            let mut previous = None;
            for (i, b) in builds.iter().enumerate() {
                if at_once.is_some_and(|most| i != 0 && i % most == 0) {
                    rays::build_barrier(list, Edge::Built, compute);
                }
                let top = b.of.kind == TOP;
                if detailed || previous != Some(top) {
                    if top {
                        self.mark(clock::TOPS, || "structures for rays: of instances".into());
                    } else {
                        self.mark(clock::STRUCTURES, || "structures for rays".into());
                    }
                    previous = Some(top);
                }
                if detailed {
                    self.crumb(|| format!("build {:#x} kind {} of {} flags {:#x}{}", b.to, b.of.kind, b.of.count, b.of.wanted(), if b.again { " again" } else { "" }));
                }
                let flags = if b.again { r.rays.again(b.of.wanted()) } else { b.of.wanted() };
                let count = if b.of.kind == TOP { b.of.count } else { b.geometries.len() as u32 };
                let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                    DestAccelerationStructureData: b.to,
                    Inputs: rays::inputs(b.of.kind, flags, count, b.instances, &b.geometries),
                    SourceAccelerationStructureData: if b.again { b.to } else { 0 },
                    ScratchAccelerationStructureData: b.notes,
                };
                let size = b.size.and_then(|(size, _)| match size {
                    Size::Asked(at) => Some(D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC {
                        DestBuffer: at,
                        InfoType: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE,
                    }),
                    Size::Whole(_) => None,
                });
                list.BuildRaytracingAccelerationStructure(&desc, size.as_ref().map(std::slice::from_ref));
            }
            rays::build_barrier(list, Edge::Built, compute);
            for b in builds.iter().filter(|b| b.of.kind == TOP) {
                if self.take_instances(list, b.to, b.instances, b.of.count) {
                    self.state = 0;
                    self.sets[1] = Set::default();
                }
            }
            // The engine's processor reads the sizes some frames from now. Until then they say nothing.
            let mut copied = false;
            for (size, object) in builds.iter().filter_map(|b| b.size) {
                let address = r.space.title_address(self.arguments_in(object, 0));
                self.reach("a ray structure's size", address, 8);
                self.answers_at(address, 8);
                if let Some(p) = r.space.pointer(address) {
                    p.cast::<u64>().write_unaligned(0);
                }
                let (Some((buffer, to)), Some(bench)) = (r.space.place(address), &self.bench) else {
                    r.why("a structure's smaller size has nowhere to go");
                    continue;
                };
                match size {
                    Size::Asked(at) => list.CopyBufferRegion(buffer, to, &bench.buffer, at - bench.va, 8),
                    Size::Whole(at) => list.CopyBufferRegion(buffer, to, &r.views.tables.resource, at, 8),
                }
                copied = true;
            }
            if copied {
                rays::build_barrier(list, Edge::SizesCopied, compute);
            }
        }
    }
}

/// Keep the classic switch as a fallback. An explicit PC setting, including 0, wins for A/B runs.
fn async_build(pc: Option<&str>, classic: Option<&str>) -> bool {
    pc.or(classic).is_some_and(rays::enabled)
}

/// Opt in because snapshotting the inputs and joining the queue can cost more than the overlap saves.
pub(super) fn beside_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let pc = std::env::var("LARP_PC_RT_ASYNC_BUILD").ok();
        let classic = std::env::var("LARP_T4_P78_BUILDS").ok();
        // Recorder tests exercise the separate queue by default.
        let on = async_build(pc.as_deref(), classic.as_deref()) || (cfg!(test) && pc.is_none() && classic.is_none());
        tracing::info!("PC renderer: async ray builds {} (LARP_PC_RT_ASYNC_BUILD, fallback LARP_T4_P78_BUILDS)", if on { "requested" } else { "off" });
        on
    })
}

#[test]
fn pc_build_switch_overrides_the_classic_switch() {
    assert!(!async_build(None, None));
    assert!(async_build(None, Some("yes")));
    assert!(!async_build(Some("0"), Some("1")));
    assert!(async_build(Some(" ON "), Some("0")));
    assert!(!async_build(Some("unknown"), None));
}

/// (The least a packed buffer is, for a source that says nothing.)
const _: () = assert!(PACKED_HEAD == 12 && NOWHERE == u32::MAX);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::{Gpu, committed};

    fn gpu() -> Option<Gpu> {
        let gpu = Gpu::get();
        if std::env::var("TEQUILA_REQUIRE_TEST_GPU").as_deref() == Ok("1") {
            assert!(gpu.is_some(), "D3D12 GPU required");
        }
        let gpu = gpu?;
        if std::env::var("TEQUILA_D3D_DEBUG").as_deref() == Ok("1") {
            gpu.device.cast::<ID3D12InfoQueue>().expect("D3D12 debug layer required");
        }
        Some(gpu)
    }

    fn scratch(gpu: &Gpu, bytes: u64) -> Bench {
        let buffer = rays::own_buffer(&gpu.device, bytes).unwrap();
        // SAFETY: a plain query of the test buffer.
        let va = unsafe { buffer.GetGPUVirtualAddress() };
        Bench { buffer, va, bytes, used: 256 }
    }

    /// ABBA on the recording thread. Use an optimized tequila-pc test build
    /// without the debug layer. No command list is submitted.
    #[test]
    #[ignore = "manual D3D12 CPU microbenchmark"]
    fn rt_v2_recording_cycles() {
        use crate::render::mapper::Mapper;
        use windows_sys::Win32::System::Threading::GetCurrentThread;
        use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;
        fn cycles() -> u64 {
            let mut value = 0;
            // SAFETY: the current thread, with space for its answer.
            assert_ne!(unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut value) }, 0);
            value
        }
        const N: u64 = 2048;
        let measure = |name: &str, run: &mut dyn FnMut(bool) -> u64| {
            let mut samples = [Vec::new(), Vec::new()];
            for round in 0..13 {
                for v2 in [false, true, true, false] {
                    let elapsed = run(v2);
                    if round > 0 {
                        samples[usize::from(v2)].push(elapsed);
                    }
                }
            }
            let [old, new] = samples.map(|mut s| {
                s.sort_unstable();
                s[s.len() / 2] as f64 / N as f64
            });
            println!("{name}, median cycles/op, RC2 {old:.1}, v2 {new:.1}");
        };
        let gpu = gpu().expect("requires D3D12");
        let rays = rays::Rays::new(&gpu.device, &Mapper::new(&gpu.device).unwrap()).unwrap();
        assert!(rays::rt_opt() && rays::rt_v2() && structures_opt());
        // Recurring shapes and a streaming control. Count actual driver
        // requests and compare all three sizes, including update scratch.
        for distinct in [64, N] {
            let queries: Vec<_> = (0..distinct).map(|i| {
                let n = 1 + i;
                let g = Geometry([0, 0, 53 | 16 << 32, 3 * n | (n + 2) << 32, 256, 512, 8]);
                let count = [1, 8, 40, 0][i as usize % 4];
                let of = if count == 0 { Inputs::new(TOP, 4, n as u32, 0) } else { Inputs::new(1, 5, count, 0) };
                (of, vec![g; count as usize])
            }).collect();
            for (of, gs) in &queries {
                assert_eq!(rays.raw_sizes(of, gs), rays.sizes(of, gs));
            }
            let mut asked = [0; 2];
            measure(&format!("prebuild ({distinct} shapes)"), &mut |v2| {
                let before = rays.counts.asked.load(Relaxed);
                let start = cycles();
                for (of, gs) in queries.iter().cycle().take(N as usize) {
                    std::hint::black_box(if v2 { rays.sizes(of, gs) } else { rays.raw_sizes(of, gs) });
                }
                let elapsed = cycles() - start;
                asked[usize::from(v2)] = rays.counts.asked.load(Relaxed) - before;
                elapsed
            });
            println!("driver queries per {N} (RC2, v2) {asked:?}");
        }
        let buffer = rays::own_buffer(&gpu.device, N * 8192).unwrap();
        // SAFETY: a plain query. Disjoint input and output halves.
        let va = unsafe { buffer.GetGPUVirtualAddress() };
        let runs: Vec<_> = (0..N).map(|i| Run {
            step: if i % 2 == 0 { Step::Triangles } else { Step::Corners },
            words: RunWords::new([64, 0, 4096, 8, 0], true),
            from: [va + 4096 * i; 2], to: va + 4096 * (N + i), beside: 0, groups: 1,
        }).collect();
        let kind = D3D12_COMMAND_LIST_TYPE_COMPUTE;
        // SAFETY: the allocator and buffers live through recording each list.
        measure("record decode dispatch", &mut |v2| unsafe {
            let a: ID3D12CommandAllocator = gpu.device.CreateCommandAllocator(kind).unwrap();
            let list: ID3D12GraphicsCommandList7 = gpu.device.CreateCommandList(0, kind, &a, None).unwrap();
            list.SetComputeRootSignature(&rays.signature);
            let start = cycles();
            dispatch(&list, &rays, &runs, None, true, v2);
            let elapsed = cycles() - start;
            list.Close().unwrap();
            elapsed
        });
        assert!(gpu.complaints().is_empty());
    }

    #[test]
    fn decode_reuse_needs_a_live_producer_and_every_shader_input() {
        let mut cache = Decodes::default();
        let mut runs = Vec::new();
        let words = [129, 4, 4096, 8, 0];
        for step in [Step::Triangles, Step::Corners] {
            runs.clear();
            assert_eq!(cache.output(&mut runs, step, 16, words, || 256, true), (256, false));
            assert_eq!(cache.output(&mut runs, step, 16, words, || 512, true), (256, true));
            assert_eq!(cache.output(&mut runs, step, 16, words, || 768, false), (768, false));
            assert_eq!(cache.output(&mut runs, step, 32, words, || 1024, true), (1024, false));
            for i in 0..5 {
                let mut changed = words;
                changed[i] ^= 1;
                runs.clear();
                cache.output(&mut runs, step, 16, words, || 256, true);
                assert_eq!(cache.output(&mut runs, step, 16, changed, || 512, true), (512, false));
                assert_eq!(runs.len(), 2);
            }
        }
        runs.clear();
        cache.output(&mut runs, Step::Triangles, 16, words, || 256, true);
        assert_eq!(cache.output(&mut runs, Step::Corners, 16, words, || 512, true), (512, false));
        runs.clear();
        assert_eq!(cache.output(&mut runs, Step::Triangles, 16, words, || 1024, true), (1024, false));
        assert_eq!(runs.len(), 1);
    }

    #[test]
    fn interleaved_decodes_share_only_live_outputs_and_their_scratch() {
        // Three passes over 64 meshes. Count actual dispatches and bytes reserved,
        // including the unique-input case where there is nothing to share.
        let measure = |batch: bool, v2: bool, distinct: u64| {
            let mut cache = Decodes { batch, v2, ..Default::default() };
            let mut runs = Vec::new();
            let mut used = 0;
            for i in 0..192 {
                let from = 0x1_0000_0000 + (i % distinct) * 16384;
                let reserve = || {
                    used += 6144;
                    used
                };
                let before = runs.len();
                let (to, shared) = cache.output(&mut runs, Step::Triangles, from, [1024, 0, 16384, 2048, 0], reserve, true);
                let producer = runs.iter().find(|r| r.to == to).unwrap();
                assert_eq!(producer.from[0], from);
                assert_eq!(shared, runs.len() == before);
            }
            (runs.len(), used)
        };
        let [old, new, v2] = [(false, false), (true, false), (true, true)].map(|(batch, v2)| measure(batch, v2, 64));
        println!("192 packed inputs (dispatches, scratch bytes): {old:?} -> RC2 {new:?} -> v2 {v2:?}");
        assert!(new.0 < old.0 && new.1 < old.1);
        assert_eq!(old.1, 192 * 6144);
        assert_eq!(new.1, new.0 as u64 * 6144);
        assert!(v2.0 < new.0);
        assert_eq!(v2, (64, 64 * 6144));
        for (batch, v2) in [(false, false), (true, false), (true, true)] {
            assert_eq!(measure(batch, v2, 192), (192, 192 * 6144));
        }
    }

    #[test]
    fn a_second_decode_requires_every_word_and_a_live_producer_after_flush() {
        let mut cache = Decodes { batch: true, v2: true, ..Default::default() };
        let mut runs = Vec::new();
        for step in [Step::Triangles, Step::Corners] {
            for i in 0..5 {
                let a = [129, 4, 4096, 8, 0];
                let mut b = a;
                b[i] ^= 1;
                runs.clear();
                assert_eq!(cache.output(&mut runs, step, 16, a, || 256, true), (256, false));
                assert_eq!(cache.output(&mut runs, step, 16, b, || 512, true), (512, false));
                for (words, address) in [(a, 256), (b, 512)] {
                    assert_eq!(cache.output(&mut runs, step, 16, words, || panic!("extra scratch"), true), (address, true));
                }
                runs.clear();
                assert_eq!(cache.output(&mut runs, step, 16, b, || 768, true), (768, false));
                assert_eq!(cache.output(&mut runs, step, 16, a, || 1024, true), (1024, false));
            }
        }
    }

    #[test]
    fn duplicate_snapshots_leave_the_next_range_aligned_and_disjoint() {
        let Some(gpu) = gpu() else { return };
        let mut bench = scratch(&gpu, 4096);
        let mut batch = Batch::default();
        let a = bench.take(&mut batch, 128, 300);
        let b = bench.take(&mut batch, 128, 300);
        assert_eq!(a == b, rays::rt_opt());
        let c = bench.take(&mut batch, 128, 301);
        assert_eq!(c - a, if rays::rt_opt() && batch_opt() { 512 } else { 1024 });
        assert_eq!(bench.reserve(8), c + 512);
    }

    #[test]
    fn beside_scratch_cannot_be_reused_until_the_submitted_list_lands() {
        use crate::render::mapper::Mapper;
        use crate::render::submit::{Order, Submission};
        use std::time::Duration;

        let Some(gpu) = gpu() else { return };
        let lists = Submission::new(&gpu.device, gpu.queue.clone(), Mapper::new(&gpu.device).unwrap()).unwrap();
        let bench = scratch(&gpu, 4096);
        let va = bench.va;
        let source = rays::own_buffer(&gpu.device, 256).unwrap();
        let bytes = [0x5a; 256];
        gpu.write_buffer(&source, 0, &bytes);
        let open = lists.open(true).unwrap();
        // SAFETY: both buffers cover the copy and stay alive until the list lands.
        unsafe {
            open.list.CopyBufferRegion(&bench.buffer, 0, &source, 0, 256);
            open.list.Close().unwrap();
        }
        lists.go(0, vec![Order::Beside(open)]);
        let mut pool = Vec::new();
        assert!(put_bench(&mut pool, bench, BenchQueue::Beside).is_none());
        let returned = pool[0].returned;
        let through = |when| {
            assert_eq!(when, returned);
            lists.through(when)
        };
        // The test controls land(), so even a fast GPU cannot race this check.
        assert!(!through(returned));
        for queue in [BenchQueue::Graphics, BenchQueue::Compute(1), BenchQueue::Beside] {
            assert!(take_bench(&mut pool, 256, queue, through).is_none(), "premature reuse on {queue:?}");
        }
        while !through(returned) {
            assert!(returned.elapsed() < Duration::from_secs(5), "Beside list did not complete");
            lists.land();
            std::thread::yield_now();
        }
        let reused = take_bench(&mut pool, 256, BenchQueue::Graphics, through).unwrap();
        assert_eq!((reused.va, reused.used), (va, 0));
        assert_eq!(gpu.read_buffer(&reused.buffer, 0, 256), bytes);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }


    #[test]
    fn idle_scratch_retirement_checks_recorded_and_submitted_work_on_every_queue() {
        use crate::render::mapper::Mapper;
        use crate::render::submit::{Order, Submission, Word};
        use std::time::Duration;

        let Some(gpu) = gpu() else { return };
        let lists = Submission::new(&gpu.device, gpu.queue.clone(), Mapper::new(&gpu.device).unwrap()).unwrap();
        for queue in [BenchQueue::Graphics, BenchQueue::Compute(1), BenchQueue::Beside] {
            let bench = scratch(&gpu, 4096);
            let va = bench.va;
            let source = rays::own_buffer(&gpu.device, 256).unwrap();
            let bytes = [0x5a; 256];
            gpu.write_buffer(&source, 0, &bytes);
            let open = lists.open(queue != BenchQueue::Graphics).unwrap();
            // SAFETY: both buffers cover the copy, and the test keeps them through list completion.
            unsafe { open.list.CopyBufferRegion(&bench.buffer, 0, &source, 0, 256) };
            let mut pool = Vec::new();
            assert!(put_bench(&mut pool, bench, queue).is_none());
            let returned = pool[0].returned;
            assert!(put_bench(&mut pool, scratch(&gpu, 4096), BenchQueue::Graphics).is_none());
            // Give the warm bench a distinguishable timestamp without waiting.
            pool[1].returned = returned + Duration::from_secs(1);
            let completed = || completed_cutoff(Some(returned), |at| lists.through(at), || unsafe { gpu.device.GetDeviceRemovedReason() }.is_ok());
            assert_eq!(completed(), None, "recording work on {queue:?}");
            // SAFETY: the test's own, now fully recorded.
            unsafe { open.list.Close().unwrap() };
            let (which, order) = match queue {
                BenchQueue::Graphics => (0, Order::Run(open)),
                BenchQueue::Compute(which) => (which, Order::Run(open)),
                BenchQueue::Beside => (0, Order::Beside(open)),
            };
            lists.go(which, vec![order]);
            assert_eq!(completed(), None, "unretired work on {queue:?}");
            // Signal the batch: Run can be queued without a fence until the engine ends it.
            let done: Arc<Word> = Arc::default();
            lists.signal(which, &done, 1);
            assert_eq!(completed(), None, "submitted work on {queue:?}");
            let began = Instant::now();
            while completed().is_none() || done.now() != 1 {
                assert!(began.elapsed() < Duration::from_secs(5), "scratch on {queue:?} did not retire");
                lists.land();
                std::thread::yield_now();
            }
            let i = cold_bench(&pool, completed().unwrap(), |b| b.returned).unwrap();
            let idle = pool.swap_remove(i);
            assert_eq!(idle.va, va);
            assert_eq!(gpu.read_buffer(&idle.buffer, 0, 256), bytes);
            drop(idle);
            assert_eq!(pool.len(), 1);
            assert!(cold_bench(&pool, Instant::now() + SCRATCH_IDLE, |b| b.returned).is_none());
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn build_scratch_is_exclusive_and_crosses_queues_only_after_completion() {
        use BenchQueue::{Compute, Graphics};
        let Some(gpu) = gpu() else { return };
        let make = |bytes| scratch(&gpu, bytes);
        let mut pool = Vec::new();
        let b = make(4096);
        let va = b.va;
        assert!(put_bench(&mut pool, b, Graphics).is_none());
        assert!(take_bench(&mut pool, 4097, Graphics, |_| true).is_none());
        assert!(take_bench(&mut pool, 256, Compute(1), |_| false).is_none());
        let b = take_bench(&mut pool, 256, Graphics, |_| panic!("ordered graphics builds")).unwrap();
        assert_eq!((b.va, b.used), (va, 0));
        assert!(take_bench(&mut pool, 256, Graphics, |_| true).is_none());
        assert!(put_bench(&mut pool, b, Graphics).is_none());
        let b = take_bench(&mut pool, 256, Compute(1), |_| true).unwrap();
        assert!(put_bench(&mut pool, b, Compute(1)).is_none());
        assert!(take_bench(&mut pool, 256, Compute(2), |_| false).is_none());
        let b = take_bench(&mut pool, 256, Graphics, |_| true).unwrap();
        assert!(put_bench(&mut pool, b, Graphics).is_none());
        assert!(put_bench(&mut pool, make(8192), Graphics).is_none());
        let excess = put_bench(&mut pool, make(16384), Graphics).expect("retire the smallest");
        // SAFETY: the caller owns the excess until delayed retirement.
        assert_eq!(unsafe { excess.GetGPUVirtualAddress() }, va);
        assert_eq!(pool.len(), 2);
        assert_eq!(take_bench(&mut pool, 4096, Graphics, |_| false).unwrap().bytes, 8192);
        assert!(put_bench(&mut pool, make(8192), Graphics).is_none());
        assert!(put_bench(&mut pool, make(4096), Compute(2)).is_some());
        assert_eq!(take_bench(&mut pool, 4096, Compute(2), |_| false).unwrap().bytes, 4096);
        assert_eq!(take_bench(&mut pool, 16384, Graphics, |_| false).unwrap().bytes, 16384);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn grouped_unpacking_keeps_every_run_and_writes_the_same_bytes() {
        use crate::render::mapper::Mapper;
        let make = |step, words: [u32; 5], from: u64, to: u64, groups| Run { step, words: RunWords::new(words, true), from: [from; 2], to, beside: 0, groups };
        let Some(gpu) = gpu() else { return };
        let rays = rays::Rays::new(&gpu.device, &Mapper::new(&gpu.device).unwrap()).unwrap();
        let wide = corner_pipeline(&gpu.device, &rays.signature, CORNERS).unwrap();
        // Small corners behind their head; and one packed block of eight numbers, with triangles that take them in turn.
        let mut small = [0.5f32, -2.0, 7.0, 0.0, 0.25, 0.5, 0.125, 0.0].map(f32::to_bits).to_vec();
        small.extend((0..600u32).map(|i| i.wrapping_mul(0x9e37_79b9)));
        let mut packed = vec![1, 256, 0, 0, 0, 0, 0];
        packed.extend((0..256u32).map(|i| i % 6 | (i + 1) % 6 << 7 | (i + 2) % 6 << 14));
        packed.extend((0..4u32).map(|i| 2 * i | (2 * i + 1) << 16));
        let input = |words: &[u32]| {
            let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes.len() as u64, D3D12_RESOURCE_FLAG_NONE);
            gpu.write_buffer(&buffer, 0, &bytes);
            // SAFETY: a plain query.
            let va = unsafe { buffer.GetGPUVirtualAddress() };
            (buffer, va, bytes.len() as u32)
        };
        let ((_small, corners_at, corners_end), (_packed, triangles_at, triangles_end)) = (input(&small), input(&packed));
        const ROOM: u64 = 4096;
        let mut found = Vec::new();
        for opt in [false, true] {
            let output = rays::own_buffer(&gpu.device, 24 * ROOM).unwrap();
            gpu.write_buffer(&output, 0, &vec![0xcd; 24 * ROOM as usize]);
            // SAFETY: a plain query.
            let va = unsafe { output.GetGPUVirtualAddress() };
            // As geometries come: triangles, corners of the narrow kind or the wide one, triangles, and so on.
            let runs: Vec<Run> = (0..24u32).map(|i| {
                let to = va + u64::from(i) * ROOM;
                match i % 4 {
                    0 | 2 => make(Step::Triangles, [200 + i, 0, triangles_end, 8, i / 2 % 2], triangles_at, to, (200 + i).div_ceil(THREADS * TRIANGLES_A_THREAD)),
                    1 => make(Step::Corners, [100 + i, 0, corners_end, 8, 0], corners_at, to, (100 + i).div_ceil(THREADS)),
                    _ => make(Step::Corners, [260 + i, 0, corners_end, 8, 0], corners_at, to, (260 + i).div_ceil(THREADS)),
                }
            }).collect();
            let kind = |run: &Run| (run.step as u32) << 1 | u32::from(run.step == Step::Corners && four_corners(&run.words));
            let order: Vec<(u32, u64)> = by_program(&runs, opt, kind).map(|(kind, run)| (kind, run.to)).collect();
            let mut want: Vec<(u32, u64)> = runs.iter().map(|run| (kind(run), run.to)).collect();
            if opt {
                // (A stable sort: the order within a program is the one they came in.)
                want.sort_by_key(|&(kind, _)| kind);
            }
            assert_eq!(order, want);
            assert_eq!(order.chunk_by(|a, b| a.0 == b.0).count(), if opt { 3 } else { 24 });
            // SAFETY: outputs beside each other, alive through the readback.
            gpu.run(|list| unsafe {
                list.SetComputeRootSignature(&rays.signature);
                dispatch(list, &rays, &runs, Some(&wide), opt, opt && rays::rt_v2());
            });
            found.push(gpu.read_buffer(&output, 0, 24 * ROOM));
        }
        assert!(found[0].chunks(ROOM as usize).all(|c| c[..64].iter().any(|&b| b != 0xcd && b != 0)), "each run wrote something");
        assert!(found[0] == found[1]);
        assert_eq!(by_program(&[], true, |_| 0).count(), 0);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn prebuild_checks_all_shapes_even_when_the_hash_collides() {
        struct Rolled(SizeCache);
        impl Rolled {
            fn get(&mut self, of: &Inputs, geometry: &[Geometry], sum: u64, ask: impl FnOnce() -> [u64; 3]) -> [u64; 3] {
                self.0.get(Opt2(false), of, geometry, sum, ask)
            }
        }
        let mut cache = Rolled(SizeCache::default());
        let mut of = Inputs::new(1, ALLOW_UPDATE, 2, 0);
        let a = Geometry([0, 0, 57 | 6 << 32, 12 | 8 << 32, 16, 32, 12]);
        let b = Geometry([1, 12, 256, 24, 0, 0, 0]);
        cache.get(&of, &[a, b], 7, || [1; 3]);
        let mut moved = a;
        moved.0[4] = 1024;
        moved.0[5] = 2048;
        assert_eq!(cache.get(&of, &[moved, b], 7, || panic!("addresses do not affect sizes")), [1; 3]);
        for (i, field) in [0, 1, 2, 3, 6].into_iter().enumerate() {
            let mut different = a;
            different.0[field] += 1;
            let answer = [i as u64 + 3; 3];
            assert_eq!(cache.get(&of, &[different, b], 7, || answer), answer);
            assert_eq!(cache.get(&of, &[a, b], 7, || [1; 3]), [1; 3]);
        }
        let mut boxes = b;
        boxes.0[1] += 1;
        assert_eq!(cache.get(&of, &[a, boxes], 7, || [2; 3]), [2; 3]);
        assert_eq!(cache.get(&of, &[boxes, a], 7, || [3; 3]), [3; 3]);
        of.flags = ALLOW_COMPACTION;
        assert_eq!(cache.get(&of, &[boxes, a], 7, || [4; 3]), [4; 3]);
        of.count = MAX_GEOMETRIES as u32 + 1;
        for i in 5..7 {
            assert_eq!(cache.get(&of, &[a; MAX_GEOMETRIES + 1], 7, || [i; 3]), [i; 3]);
        }
        assert_eq!(cache.0.slots.len(), SIZE_SLOTS);
    }

    #[test]
    fn a_slot_remembers_the_shapes_asked_for_last() {
        let shape_of = |n: u64| Geometry([0, 0, 6 << 32, (3 * n) << 32, 0, 256, 12]);
        let of = Inputs::new(1, ALLOW_UPDATE, 1, 0);
        for (opt2, ways) in [(Opt2(true), SIZE_WAYS as u64), (Opt2(false), 1)] {
            let mut cache = SizeCache::default();
            let mut get = |n: u64| {
                let mut asked = false;
                let sizes = cache.get(opt2, &of, &[shape_of(n)], 7, || {
                    asked = true;
                    [n; 3]
                });
                assert_eq!(sizes, [n; 3], "never another shape's");
                asked
            };
            // All of these come to one slot. As many as it has room for are asked about once.
            assert!((1..=ways).all(&mut get));
            assert!(!(1..=ways).chain((1..=ways).rev()).any(&mut get));
            // One more takes the place of the one that was not wanted the longest.
            assert!(!get(ways) && get(ways + 1) && !get(ways + 1));
            assert_eq!(get(ways), ways == 1);
            assert_eq!(cache.slots.len(), SIZE_SLOTS * ways as usize);
        }
        // Some hundred shapes a frame, in the engine's order, as [`Inputs::sum`] spreads them: how often the driver is asked from the second on.
        let asked = [Opt2(false), Opt2(true)].map(|opt2| {
            let mut cache = SizeCache::default();
            for frame in 0..4 {
                if frame == 1 {
                    cache.asked = 0;
                }
                for n in 1..=300 {
                    let g = [shape_of(n)];
                    assert_eq!(cache.get(opt2, &of, &g, of.sum(&g), || [n; 3]), [n; 3]);
                }
            }
            cache.asked
        });
        println!("300 shapes for 3 frames: the driver is asked {} times, and {} with {SIZE_WAYS} ways", asked[0], asked[1]);
        assert!(asked[1] * 4 < asked[0], "{asked:?}");
    }

    #[test]
    fn cached_prebuild_matches_raw_device_answers() {
        let Some(gpu) = gpu() else { return };
        let device: ID3D12Device5 = gpu.device.cast().unwrap();
        let mut cache = SizeCache::default();
        let mut check = |of: Inputs, gs: &[Geometry]| {
            let desc: Vec<_> = gs.iter().map(|g| g.for_card([256 * u64::from(g.transform() != 0), 256 * u64::from(g.counts().0 != 0), 256])).collect();
            let inputs = rays::inputs(of.kind, of.wanted(), of.count, 256, &desc);
            let query = || {
                let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
                // SAFETY: the descriptions outlive the call. As in Rays::sizes these are placeholder addresses.
                unsafe { device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut info) };
                [info.ResultDataMaxSizeInBytes, info.ScratchDataSizeInBytes, info.UpdateScratchDataSizeInBytes]
            };
            let sum = of.sum(gs);
            cache.get(Opt2::default(), &of, gs, sum, query);
            let cached = cache.get(Opt2::default(), &of, gs, sum, || panic!("expected a cache hit"));
            assert_eq!(cached, query(), "{of:?} {gs:?}");
            assert_ne!(cached[0], 0);
        };
        for count in [1, 2, 31, 32, 63, 64, 256, 257, 1219, 8192] {
            for flags in [0, ALLOW_UPDATE, ALLOW_COMPACTION, 4, 8, 5] {
                check(Inputs::new(TOP, flags, count, 0), &[]);
                let n = u64::from(count);
                let a = Geometry([0, 0, 57 | 6 << 32, (3 * n) | ((n + 2) << 32), 256, 512, 12]);
                let b = Geometry([1 << 32, 256, 53 | 16 << 32, (3 * n) | ((n + 2) << 32), 256, 512, 8]);
                let boxes = Geometry([1, n, 256, 24, 0, 0, 0]);
                check(Inputs::new(1, flags, 1, 0), &[a]);
                check(Inputs::new(1, flags, 2, 0), &[b, a]);
                check(Inputs::new(1, flags, 1, 0), &[boxes]);
            }
        }
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }

    #[test]
    fn four_corner_dispatch_matches_original_bytes_and_padding() {
        assert!(!four_corners(&[256, 0, 2076, 8, 0]));
        assert!(!four_corners(&[256, 4, 2084, 8, 0]));
        assert!(!four_corners(&[256, 0, 4096, 12, 0]));
        assert!(!four_corners(&[u32::MAX, 0, u32::MAX, 8, 0]));
        let Some(gpu) = gpu() else { return };
        let original = include_bytes!("../../shaders/rays_corners.dxil");
        // SAFETY: use the production root signature for both programs.
        let signature = unsafe { gpu.device.CreateRootSignature(0, original) }.unwrap();
        let programs = [original.as_slice(), CORNERS].map(|code| corner_pipeline(&gpu.device, &signature, code).unwrap());
        for count in [256u32, 257, 510, 515, 4097] {
            for order in 0..4 {
                let mut words = vec![0.125f32.to_bits(), (-3.75f32).to_bits(), 0, order];
                let scale = if order == 3 { f32::NAN } else { 0.00031 };
                words.extend([scale, -0.009, 1.1, 0.0].map(f32::to_bits));
                words.extend((0..2 * count).map(|i| i.wrapping_mul(0x9e37_79b9)));
                let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
                let constants = [count, 0, bytes.len() as u32, 8, 0];
                assert!(four_corners(&constants));
                let input = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes.len() as u64, D3D12_RESOURCE_FLAG_NONE);
                gpu.write_buffer(&input, 0, &bytes);
                let size = (12 * count as usize).next_multiple_of(16) + 16;
                let output = rays::own_buffer(&gpu.device, 2 * size as u64).unwrap();
                gpu.write_buffer(&output, 0, &vec![0xcd; 2 * size]);
                // SAFETY: aligned root views and disjoint output regions, alive through readback.
                gpu.run(|list| unsafe {
                    list.SetComputeRootSignature(&signature);
                    list.SetComputeRoot32BitConstants(0, 5, constants.as_ptr().cast(), 0);
                    list.SetComputeRootShaderResourceView(1, input.GetGPUVirtualAddress());
                    list.SetComputeRootShaderResourceView(2, input.GetGPUVirtualAddress());
                    for (i, pso) in programs.iter().enumerate() {
                        let va = output.GetGPUVirtualAddress() + (i * size) as u64;
                        list.SetComputeRootUnorderedAccessView(3, va);
                        list.SetComputeRootUnorderedAccessView(4, va);
                        list.SetPipelineState(pso);
                        list.Dispatch(count.div_ceil(if i == 0 { THREADS } else { 4 * THREADS }), 1, 1);
                    }
                });
                let bytes = gpu.read_buffer(&output, 0, 2 * size as u64);
                let (old, new) = bytes.split_at(size);
                assert_eq!(old.iter().zip(new).position(|(a, b)| a != b), None, "count {count}, order {order}");
                assert!(new[12 * count as usize..].iter().all(|&b| b == 0xcd));
            }
        }
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }
}
