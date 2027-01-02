//! Native reflection instance history, adapted from Darner's rr/objects.rs
//! (PengVIn, GPL-3.0-or-later). The trace identifies the TLAS. The reflection
//! filter's second input identifies the trace that belongs to this depth.
use super::super::rays;
use super::*;

pub(super) const TRACE: u64 = 0x6d7f_e774_5ab9_c6d8;
const MOST: u32 = 32767; // 15-bit hit index, all ones means no hit
const SLOTS: u64 = MOST as u64 + 1;
const BUCKETS: u32 = 65536;
const LIST_BYTES: u64 = 16 + SLOTS * 64;
// One 3x4 displacement, then claims, requests, links and hash heads.
const PAIR_BYTES: u64 = 16 + SLOTS * (48 + 3 * 4) + BUCKETS as u64 * 4;

/// LARP_PC_RR_MOTION_OPT=0 retains camera-only SpecularMvec and skips
/// trace tracking, instance capture, allocation and all pairing dispatches.
fn motion_opt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| dlss_inputs::says("LARP_PC_RR_MOTION_OPT"))
}

fn enabled() -> bool {
    motion_opt() && reflections::motion() && !super::super::raw::goes() && super::super::dlss::may_reconstruct()
}

struct Trace {
    frame: u64,
    scene: u64,
    whose: Option<u32>,
    hits: Option<(u64, u64)>,
}

#[derive(Default)]
struct Traces {
    scenes: VecDeque<u64>,
    traces: VecDeque<Trace>,
    filters: VecDeque<(u64, u32, u32)>,
}

impl Traces {
    // Parallel recorders may report the same binding more than once. If
    // they disagree, there is no safe address for this picture.
    fn hits(&self, frame: u64, depth: u32, scene: u64) -> Option<(u64, u64)> {
        let mut filters = self.filters.iter().filter(|&&(at, d, _)| at == frame && d == depth);
        let whose = filters.next()?.2;
        if filters.any(|f| f.2 != whose) {
            return None;
        }
        let mut traces = self.traces.iter().filter(|t| t.frame == frame && t.whose == Some(whose));
        let trace = traces.next()?;
        if trace.scene != scene || traces.any(|t| t.scene != scene || t.hits != trace.hits) {
            return None;
        }
        trace.hits
    }
}

static TRACES: LazyLock<Mutex<Traces>> = LazyLock::new(Default::default);
static STORE: Mutex<Cache<(), Store>> = Mutex::new(Cache::new());

pub(super) fn poll(retire: bool, pressure: bool, through: impl Fn(Instant) -> bool) {
    let done = held(&STORE).poll(retire, pressure, through);
    drop(done);
}

impl Recorder {
    /// # Safety
    /// As for tell_of_rays, immediately after the reflection trace.
    pub(super) unsafe fn reflection_trace(&mut self, pipe: Pipe) {
        if !enabled() {
            return;
        }
        let r = self.shared();
        // SAFETY: the last dispatch still owns table 1 and its records.
        unsafe {
            let Some(table) = pipe.roots(self.ctx()).and_then(|roots| roots.table_at(1)) else {
                return;
            };
            let Some(scene) = self.structure_named(1, table, 4) else { return };
            let whose = match self.says(pipe, 1, 20) {
                Some(Says::Unordered { resource, .. }) => r.textures.get(resource.object).map(|t| t.id),
                _ => None,
            };
            let hits = self.bytes_at(pipe, 1, 16);
            let mut all = held(&TRACES);
            all.scenes.retain(|s| *s != scene);
            if all.scenes.len() == 4 {
                all.scenes.pop_front();
            }
            all.scenes.push_back(scene);
            keep(
                &mut all.traces,
                Trace {
                    frame: r.space.frames(),
                    scene,
                    whose,
                    hits,
                },
            );
        }
    }

    /// # Safety
    /// As for tell_of_rays, immediately after the reflection filter.
    pub(super) unsafe fn reflection_filter(&mut self, pipe: Pipe, depth: u32, frame: u64) {
        if !enabled() {
            return;
        }
        // SAFETY: the caller's filter reads this texture.
        if let Some(Says::Shader { resource, .. }) = unsafe { self.says(pipe, 1, 4) }
            && let Some(whose) = self.shared().textures.get(resource.object)
        {
            keep(&mut held(&TRACES).filters, (frame, depth, whose.id));
        }
    }

    // The validated instance list is still on the build bench. Record the
    // copy before the next group can reuse it, on the very same queue.
    pub(in crate::render) fn take_instances(&self, list: &ID3D12GraphicsCommandList7, scene: u64, from: u64, count: u32) -> bool {
        if count == 0 || from == 0 || !on() || !enabled() || !held(&TRACES).scenes.contains(&scene) {
            return false;
        }
        let r = self.shared();
        watch(r);
        let mut cache = held(&STORE);
        let store = match cache.acquire(|_| true) {
            Some(store) => store,
            None => match Store::new(&r.device) {
                Ok(store) => cache.install((), store),
                Err(why) => {
                    without(&why);
                    return false;
                }
            },
        };
        drop(cache);
        store.take(list, r.space.frames(), scene, from, count);
        true
    }
}

pub(super) struct Input {
    store: Arc<Store>,
    build: Build,
    hits: Option<u64>,
}

pub(super) fn find(r: &Renderer, w: &Wanted, frame: u64) -> Option<Input> {
    if !enabled() {
        return None;
    }
    let store = held(&STORE).acquire(|_| true)?;
    let build = store.history.lock().unwrap_or_else(|e| e.into_inner()).build;
    if build.frame != frame || build.count == 0 {
        return None;
    }
    // No hit buffer still leaves the build for next frame's history.
    let hits = held(&TRACES).hits(frame, w.depth.id, build.scene);
    let hits = hits.and_then(|(address, bytes)| {
        // Root SRVs have no bounds checks. Require exactly three words per
        // pixel and a single contiguous GPU address range.
        let wanted = 12u32.checked_mul(w.render[0])?.checked_mul(w.render[1])?;
        if bytes != u64::from(wanted) || address & 3 != 0 || !r.space.backed(address, bytes) || r.space.run(address, bytes) != bytes {
            return None;
        }
        let va = r.space.va(address);
        (va != 0).then_some(va)
    });
    Some(Input { store, build, hits })
}

#[derive(Clone, Copy, Default)]
struct Build {
    frame: u64,
    scene: u64,
    serial: u32,
    count: u32,
}

#[derive(Default)]
struct History {
    build: Build,
    kept: Option<u64>,
}

struct Store {
    signature: ID3D12RootSignature,
    programs: [ID3D12PipelineState; 5],
    buffers: [ID3D12Resource; 3],
    history: Mutex<History>,
}

impl Store {
    fn new(device: &ID3D12Device) -> Result<Self, String> {
        const CODE: [&[u8]; 5] = [
            include_bytes!("../../shaders/rr_objects_take.dxil"),
            include_bytes!("../../shaders/rr_objects_ask.dxil"),
            include_bytes!("../../shaders/rr_objects_pair.dxil"),
            include_bytes!("../../shaders/rr_objects_reset.dxil"),
            include_bytes!("../../shaders/rr_objects_keep.dxil"),
        ];
        // SAFETY: each entry embeds the same signature.
        let signature = unsafe { device.CreateRootSignature(0, CODE[0]) }.map_err(|e| e.to_string())?;
        let [take, ask, pair, reset, keep] = CODE.map(|code| rays::pipeline(device, &signature, code));
        let [now, before, pairs] = [LIST_BYTES, LIST_BYTES, PAIR_BYTES].map(|size| rays::own_buffer(device, size));
        Ok(Self {
            signature,
            programs: [take?, ask?, pair?, reset?, keep?],
            buffers: [now?, before?, pairs?],
            history: Mutex::default(),
        })
    }

    fn bind(&self, list: &ID3D12GraphicsCommandList7, build: Build, step: [f32; 3], from: u64) {
        let [x, y, z] = step.map(f32::to_bits);
        let words = [x, y, z, build.count, build.serial, build.frame as u32];
        // SAFETY: the build bench lives through take. The store lease and
        // deferred retirement cover all three root UAVs on both queues.
        unsafe {
            list.SetComputeRootSignature(&self.signature);
            list.SetComputeRoot32BitConstants(0, 6, words.as_ptr().cast(), 0);
            list.SetComputeRootShaderResourceView(1, from);
            for (i, buffer) in self.buffers.iter().enumerate() {
                list.SetComputeRootUnorderedAccessView(2 + i as u32, buffer.GetGPUVirtualAddress());
            }
        }
    }

    fn dispatch(&self, list: &ID3D12GraphicsCommandList7, program: usize, threads: u32) {
        // SAFETY: an open list with our common signature already bound.
        unsafe {
            list.SetPipelineState(&self.programs[program]);
            list.Dispatch(threads.div_ceil(64), 1, 1);
        }
        // Only compute lanes exchange the search lists. At the ends we
        // also release the build bench and publish the guide SRV.
        if matches!(program, 0 | 4) {
            rays::barrier(list);
        } else {
            let barrier = D3D12_GLOBAL_BARRIER {
                SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
                SyncAfter: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
                AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
                AccessAfter: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
            };
            rays::emit(list, &[barrier]);
        }
    }

    fn take(&self, list: &ID3D12GraphicsCommandList7, frame: u64, scene: u64, from: u64, count: u32) -> Build {
        let mut state = self.history.lock().unwrap_or_else(|e| e.into_inner());
        let build = Build {
            frame,
            scene,
            serial: state.build.serial.wrapping_add(1),
            count: count.min(MOST),
        };
        self.bind(list, build, [0.; 3], from);
        self.dispatch(list, 0, build.count);
        state.build = build;
        build
    }

    fn advance(&self, list: &ID3D12GraphicsCommandList7, build: Build, step: Option<[f32; 3]>) -> Option<u64> {
        let mut state = self.history.lock().unwrap_or_else(|e| e.into_inner());
        if state.build.serial != build.serial || state.kept == Some(build.frame) {
            return None;
        }
        let pair = step.is_some() && state.kept.and_then(|f| f.checked_add(1)) == Some(build.frame);
        // SAFETY: a plain address query. Only take reads t0.
        let pairs = unsafe { self.buffers[2].GetGPUVirtualAddress() };
        self.bind(list, build, step.unwrap_or_default(), pairs);
        if pair {
            self.dispatch(list, 1, build.count); // ask
            self.dispatch(list, 2, build.count); // pair
        }
        self.dispatch(list, 3, BUCKETS / 4); // reset
        self.dispatch(list, 4, build.count); // keep
        state.kept = Some(build.frame);
        pair.then_some(pairs)
    }
}

impl Input {
    pub(super) fn advance(&self, list: &ID3D12GraphicsCommandList7, cameras: Option<(&View, &View)>) -> Option<[u64; 2]> {
        let step = cameras.zip(self.hits).map(|((now, old), _)| std::array::from_fn(|i| old.eye[i] - now.eye[i]));
        let pairs = self.store.advance(list, self.build, step)?;
        Some([self.hits?, pairs])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::{Gpu, committed};

    #[test]
    fn object_motion_switch_is_independent_of_camera_motion() {
        assert_eq!(motion_opt(), dlss_inputs::says("LARP_PC_RR_MOTION_OPT"));
        if !motion_opt() {
            assert!(!enabled());
        }
    }

    #[test]
    fn hit_words_need_an_unambiguous_filter_trace_and_build_in_the_same_frame() {
        let mut seen = Traces::default();
        let trace = |address| Trace {
            frame: 7,
            scene: 42,
            whose: Some(99),
            hits: Some((address, 1200)),
        };
        seen.traces.push_back(trace(256));
        assert_eq!(seen.hits(7, 6, 42), None);
        seen.filters.push_back((7, 6, 99));
        seen.traces.push_back(trace(256));
        assert_eq!(seen.hits(7, 6, 42), Some((256, 1200)));
        assert_eq!(seen.hits(8, 6, 42), None);
        assert_eq!(seen.hits(7, 5, 42), None);
        assert_eq!(seen.hits(7, 6, 41), None);
        seen.filters.push_back((7, 6, 100));
        assert_eq!(seen.hits(7, 6, 42), None);
        seen.filters.pop_back();
        seen.traces.push_back(trace(512));
        assert_eq!(seen.hits(7, 6, 42), None);
    }

    type Rows = [[f32; 4]; 3];
    const ZERO: Rows = [[0.; 4]; 3];

    fn translated(x: f32) -> Rows {
        [[1., 0., 0., x], [0., 1., 0., 0.], [0., 0., 1., 0.]]
    }

    fn instance(rows: Rows, blas: u64, id_and_mask: u32) -> [u32; 16] {
        let mut words = [0; 16];
        for (row, dst) in rows.iter().zip(words.chunks_exact_mut(4)) {
            dst.copy_from_slice(&row.map(f32::to_bits));
        }
        words[12..].copy_from_slice(&[id_and_mask, 0xff00_0000, blas as u32, (blas >> 32) as u32]);
        words
    }

    fn frame(gpu: &Gpu, store: &Store, number: u64, instances: &[[u32; 16]], step: Option<[f32; 3]>) -> Option<Vec<Rows>> {
        let bytes: Vec<_> = instances.iter().flatten().flat_map(|w| w.to_le_bytes()).collect();
        let input = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes.len() as u64, D3D12_RESOURCE_FLAG_NONE);
        gpu.write_buffer(&input, 0, &bytes);
        let mut result = None;
        gpu.run(|list| {
            // SAFETY: input holds all 64-byte descriptors through execution.
            let va = unsafe { input.GetGPUVirtualAddress() };
            let build = store.take(list, number, 42, va, instances.len() as u32);
            result = store.advance(list, build, step);
        });
        result?;
        let bytes = gpu.read_buffer(&store.buffers[2], 0, 16 + instances.len() as u64 * 48);
        assert_eq!(u32::from_le_bytes(bytes[..4].try_into().unwrap()), instances.len() as u32);
        Some(
            bytes[16..]
                .chunks_exact(48)
                .map(|row| {
                    std::array::from_fn(|i| {
                        std::array::from_fn(|j| {
                            let at = 16 * i + 4 * j;
                            f32::from_le_bytes(row[at..at + 4].try_into().unwrap())
                        })
                    })
                })
                .collect(),
        )
    }

    fn apply(rows: &Rows, p: [f32; 3]) -> [f32; 3] {
        rows.map(|[a, b, c, d]| a * p[0] + b * p[1] + c * p[2] + d)
    }

    #[test]
    fn compact_displacements_recover_the_same_local_hits_on_the_card() {
        let Some(gpu) = Gpu::get() else { return };
        let store = Store::new(&gpu.device).unwrap();
        // An independent oracle: construct each world hit from a known
        // object-space point, then compare against the old transform of it.
        let step = [0.25, -0.5, 0.125];
        let mut old = vec![];
        let mut now = vec![];
        let mut transforms = vec![];
        for i in 0..133 {
            let (s, c) = (0.07 * i as f32).sin_cos();
            let a = [[c, -s, 0.2, 10.], [2. * s, 2. * c, 0., -2.], [0., 0., -0.75, 1.]];
            let b = [[1., 0.2, 0., 10.5], [0., c, s, -2.], [0., -s, c, 1.25]];
            let blas = 0x1234_0000_0100 + i * 256;
            now.push(instance(a, blas, 1));
            old.push(instance(b, blas, 1));
            transforms.push((a, b));
        }
        old.reverse(); // Most partners must come from the hash chains.
        assert!(frame(&gpu, &store, 10, &old, None).is_none());
        let rows = frame(&gpu, &store, 11, &now, Some(step)).unwrap();
        for (matrix, (a, b)) in rows.iter().zip(transforms) {
            for local in [[0.; 3], [1., 2., 3.], [-0.5, 1.5, -0.25], [4., 0., 1.]] {
                let hit = apply(&a, local);
                let before = apply(&b, local);
                let shift = apply(matrix, hit);
                for i in 0..3 {
                    assert!((shift[i] - (before[i] - hit[i] + step[i])).abs() < 1e-5, "{matrix:?} {local:?}");
                }
            }
        }
        assert!(gpu.complaints().is_empty());
    }

    #[test]
    fn missing_hits_keep_history_and_static_or_invalid_pairs_have_no_displacement() {
        let Some(gpu) = Gpu::get() else { return };
        let store = Store::new(&gpu.device).unwrap();
        let at = |x| instance(translated(x), 256, 1);
        let step = Some([0.; 3]);
        assert!(frame(&gpu, &store, 4, &[at(3.)], step).is_none());
        assert!(frame(&gpu, &store, 5, &[at(1.)], None).is_none());
        let d = frame(&gpu, &store, 6, &[at(0.), at(3.)], step).unwrap();
        let mut expected = ZERO;
        expected[0][3] = 1.;
        assert_eq!(d, [expected, ZERO]); // closest claimant, from frame 5
        let invalid = [at(0.), at(3.), at(7.), instance(ZERO, 256, 1), instance(translated(0.), 0x1_0000_0100, 1)];
        assert_eq!(frame(&gpu, &store, 7, &invalid, step).unwrap(), [ZERO; 5]);
        // Even a winning claim cannot invert a singular current transform.
        assert_eq!(frame(&gpu, &store, 8, &[instance(ZERO, 256, 1)], step).unwrap(), [ZERO]);
        assert!(frame(&gpu, &store, 10, &[at(2.)], step).is_none());
        assert_eq!(frame(&gpu, &store, 11, &[at(1.)], Some([-1., 0., 0.])).unwrap(), [ZERO]);
        assert!(gpu.complaints().is_empty());
    }

    #[test]
    fn only_a_stable_unique_low_24_bit_id_breaks_a_spatial_tie() {
        let Some(gpu) = Gpu::get() else { return };
        let store = Store::new(&gpu.device).unwrap();
        let a = 0x0012_3456;
        let b = 0x0034_3456;
        let cars = |x, y| [instance(translated(-1.), 256, x), instance(translated(1.), 256, y)];
        let step = Some([0.; 3]);
        for (i, (left, right, warm, expected)) in [(a, b, 1, -1.), (a, b, 3, 1.), (b, b, 3, -1.), (a, a, 3, -1.)].into_iter().enumerate() {
            let first = i as u64 * 10 + 1;
            for j in 0..warm {
                frame(&gpu, &store, first + j, &cars(left, right | (j as u32 + 1) << 24), step);
            }
            let tie = [instance(translated(0.), 256, b | 0xff00_0000)];
            assert_eq!(frame(&gpu, &store, first + warm, &tie, step).unwrap()[0][0][3], expected);
        }
        for j in 0..3 {
            frame(&gpu, &store, 50 + j, &cars(a, b), step);
        }
        // A matching ID cannot overrule a closer instance of the same BLAS.
        let closer = [instance(translated(-0.25), 256, b)];
        assert_eq!(frame(&gpu, &store, 53, &closer, step).unwrap()[0][0][3], -0.75);
        assert!(gpu.complaints().is_empty());
    }
}
