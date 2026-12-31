//! CPU-culled mesh batches, adapted from EngineHook's list/indirect-mesh
//! (`indirect_mesh/batch.rs`, GPL-3.0-or-later). Native already executes GPU
//! records in place. Only this caller has both the batch and its record.
use std::sync::atomic::{AtomicUsize, Ordering};

use super::{image, thread_block};
use crate::title::get;

const CALL: usize = 0x6_B7D6;
const INDIRECT_CALL: [u8; 5] = [0xe8, 0x25, 0x30, 0x4f, 0x05];
// Replaced at startup by render/hooks.rs's draw_mesh_at and draw_mesh.
const INDIRECT: usize = 0x555_E800;
const DIRECT: usize = 0x555_E640;
static BASE: AtomicUsize = AtomicUsize::new(0);

const RECORDS: usize = 0x50;
const OWNER: usize = 0x80;
const FIRST: usize = 0x88;
const FLAGS: usize = 0xa4;
const PER_INSTANCE: u8 = 4;
const STRIDE: usize = 16;
const TLS_PHASE: usize = 0x10e8;
const BATCHER_WAIT: usize = 0x20;
const BATCHER_OWNER: usize = 0x150;

/// Only the per-instance branch allocates its own array in CPU-readable
/// frame heap 1 (+0x35a3cde, +0x35a3db8). The other branch points into
/// the shared pool, where the GPU can still change x.
///
/// # Safety
/// The live batch and address at CALL. The thread is recording its phase.
#[inline]
unsafe fn groups(batch: usize, address: usize, tls: impl FnOnce() -> usize) -> Option<u32> {
    // SAFETY: the caller just tested this flag and selected the record.
    unsafe {
        if batch == 0 || get::<u8>(batch + FLAGS) & PER_INSTANCE == 0 {
            return None;
        }
        let tls = tls();
        if tls == 0 {
            return None;
        }
        let phase = get::<usize>(tls + TLS_PHASE);
        if phase == 0 {
            return None;
        }
        // The worker waits at +0x43c42e6 before publishing this phase to
        // TLS at +0x43c4398. Of the six callers of +0x4ff03c0, four pass
        // null. The other two (+0x32b4d3 and +0x4ff031d) can pass the
        // result of +0x4ff0330: null or the wait embedded in a live
        // batcher. Native's synthetic split phases pass null too.
        let wait = get::<usize>(phase);
        let owner = get::<usize>(batch + OWNER);
        if wait == 0 || owner == 0 || get::<usize>(wait + (BATCHER_OWNER - BATCHER_WAIT)) != owner {
            return None;
        }
        let first = get::<usize>(batch + FIRST);
        let offset = address.checked_sub(first)?;
        if first == 0
            || !address.is_multiple_of(4)
            || !offset.is_multiple_of(STRIDE)
            || offset / STRIDE >= get::<u32>(batch + RECORDS) as usize
        {
            return None;
        }
        // Only now is this a complete record whose sole writer has finished.
        // The direct hook clamps x. Zero must still go through the recorder
        // for state and barriers, and a direct zero triggers a D3D12 warning.
        match get::<[u32; 3]>(address) {
            [x @ 1..=65_535, 1, 1] => Some(x),
            _ => None,
        }
    }
}

// The call takes two arguments. Pass its nonvolatile batch register in
// the unused third argument without changing the caller's stack or r13.
#[unsafe(naked)]
unsafe extern "system" fn entry() {
    core::arch::naked_asm!("mov r8, r13", "jmp {}", sym draw);
}

unsafe extern "system" fn draw(ctx: usize, address: usize, batch: usize) {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: only entered through the verified call. Both entries are
    // Native's ordinary renderer hooks by the time any title thread runs.
    unsafe {
        if let Some(x) = groups(batch, address, thread_block) {
            let direct =
                std::mem::transmute::<usize, extern "system" fn(usize, u32)>(base + DIRECT);
            direct(ctx, x);
        } else {
            let indirect =
                std::mem::transmute::<usize, extern "system" fn(usize, u64)>(base + INDIRECT);
            indirect(ctx, address as u64);
        }
    }
}

// Check the batch load, owner, flag, per-instance address and the two
// mesh calls before render::install replaces their destinations.
const CHECKS: &[(usize, &[u8])] = &[
    (
        0x6_B2E4,
        &[0x4c, 0x8b, 0x2e, 0x4c, 0x8d, 0xb8, 0xa8, 0x12, 0, 0],
    ),
    (0x6_B31C, &[0x4d, 0x8b, 0xa5, 0x80, 0, 0, 0]),
    (0x6_B3EA, &[0xe8, 0x51, 0x32, 0x4f, 0x05]),
    (0x6_B779, &[0xf6, 0x80, 0xa4, 0, 0, 0, 4]),
    (0x6_B790, &[0x48, 0x8b, 0xb8, 0x88, 0, 0, 0]),
    (
        0x6_B7C0,
        &[
            0x89, 0xd8, 0x48, 0xc1, 0xe0, 4, 0x48, 1, 0xc7, 0x48, 0x89, 0xfa, 0x48, 0x89, 0xf1,
        ],
    ),
    // Phase dependency, TLS publication, batcher owner and record allocation.
    (0x4FF_036C, &[0x48, 0x83, 0xc0, 0x20, 0xeb, 0x10]),
    (0x4FF_03F8, &[0x4c, 0x89, 0x38, 0x48, 0x89, 0x58, 8]),
    (
        0x43C_42E6,
        &[
            0x49, 0x8b, 6, 0x48, 0x8b, 0x30, 0x48, 0x85, 0xf6, 0x74, 5, 0xf0, 0xff, 6, 0x7f, 0x38,
        ],
    ),
    (0x43C_4398, &[0x4c, 0x89, 0xb1, 0xe8, 0x10, 0, 0]),
    (0x25D_82C5, &[0x48, 0x89, 0x86, 0x50, 1, 0, 0]),
    (0x35A_3CDE, &[0x41, 0xb8, 1, 0, 0, 0]),
    (
        0x35A_3DB8,
        &[0x4c, 0x89, 0xb7, 0x88, 0, 0, 0, 0x8b, 0x47, 0x50],
    ),
    (CALL, &INDIRECT_CALL),
];

/// # Safety
/// The verified retail image is mapped for good. No title code runs yet.
pub(super) unsafe fn install(base: usize) {
    if crate::title::BUILD != image::BUILD || !super::enabled("LARP_INDIRECT_MESH") {
        return;
    }
    if let Some(&(rva, _)) = CHECKS
        .iter()
        .find(|(rva, bytes)| !image::matches(base, *rva, bytes))
    {
        tracing::warn!("mesh batches: unexpected bytes at title+{rva:#x}, keeping indirect draws");
        return;
    }
    // SAFETY: the retail instruction and its inputs were checked above.
    match unsafe {
        larp_loader::call_site(base + CALL, &INDIRECT_CALL, entry as *const () as usize)
    } {
        Ok(()) => BASE.store(base, Ordering::Release),
        Err(why) => tracing::warn!("mesh batches: {why}, keeping indirect draws"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Stand-ins for the title's phase, batcher, batch and frame heap.
    struct Batch {
        tls: [usize; TLS_PHASE / 8 + 1],
        phase: [usize; 6],
        batcher: [usize; 0x1a0 / 8],
        batch: [usize; 0xa8 / 8],
        records: [[u32; 4]; 3],
    }

    impl Batch {
        fn new() -> Box<Self> {
            let mut b = Box::new(Self {
                tls: [0; TLS_PHASE / 8 + 1],
                phase: [0; 6],
                batcher: [0; 0x1a0 / 8],
                batch: [0; 0xa8 / 8],
                records: [[0, 1, 1, 7], [37, 1, 1, 0], [65_535, 1, 1, 9]],
            });
            b.tls[0x10e8 / 8] = b.phase.as_ptr() as usize;
            b.phase[0] = b.batcher.as_ptr() as usize + 0x20;
            b.batcher[0x150 / 8] = 0x2110;
            b.batch[0x80 / 8] = 0x2110;
            b.batch[0x88 / 8] = b.records.as_ptr() as usize;
            b.batch[0x50 / 8] = b.records.len();
            b.batch[0xa0 / 8] = 4 << 32;
            b
        }

        fn read(&self, at: usize) -> Option<u32> {
            // SAFETY: the fixture owns all reachable pointers. Invalid
            // addresses in the refusal tests must be rejected before use.
            unsafe {
                groups(self.batch.as_ptr() as usize, at, || {
                    self.tls.as_ptr() as usize
                })
            }
        }
    }

    #[test]
    fn only_final_one_dimensional_counts_fit_the_direct_hook() {
        let mut b = Batch::new();
        let at = b.records.as_ptr() as usize;
        assert_eq!(b.read(at), None);
        b.records[0][0] = 1;
        assert_eq!(b.read(at), Some(1));
        assert_eq!(b.read(at + 16), Some(37));
        assert_eq!(b.read(at + 32), Some(65_535));
        for record in [
            [65_536, 1, 1, 0],
            [u32::MAX, 1, 1, 0],
            [1, 0, 1, 0],
            [0, 1, 0, 0],
            [9, 2, 1, 0],
            [1, 1, 2, 0],
        ] {
            b.records[0] = record;
            assert_eq!(b.read(at), None);
        }
    }

    #[test]
    fn never_sample_the_shared_pool_or_an_unfinished_batch() {
        let mut b = Batch::new();
        // No mapped record. Even a speculative read here would fault.
        b.batch[FIRST / 8] = 4;
        b.batch[0xa0 / 8] = !(4usize << 32);
        let batch = b.batch.as_ptr() as usize;
        // SAFETY: the GPU path needs only the batch flag.
        assert_eq!(
            unsafe { groups(batch, 4, || panic!("queried TLS for a GPU batch")) },
            None
        );
        b.batch[0xa0 / 8] = 4 << 32;
        // SAFETY: the batch is live and no TLS is available.
        assert_eq!(unsafe { groups(batch, 4, || 0) }, None);
        b.batcher[BATCHER_OWNER / 8] += 8;
        assert_eq!(b.read(4), None);
        b.batcher[BATCHER_OWNER / 8] = 0;
        b.batch[OWNER / 8] = 0;
        assert_eq!(b.read(4), None);
        b.batch[OWNER / 8] = 0x2110;
        b.phase[0] = 0;
        assert_eq!(b.read(4), None);
        b.tls[TLS_PHASE / 8] = 0;
        assert_eq!(b.read(4), None);
    }

    #[test]
    fn reject_addresses_outside_whole_batch_records() {
        let mut b = Batch::new();
        let at = b.records.as_ptr() as usize;
        for a in [0, at - 16, at + 1, at + 4, at + 12, at + 48, usize::MAX] {
            assert_eq!(b.read(a), None);
        }
        b.batch[RECORDS / 8] = 0;
        assert_eq!(b.read(at), None);
        b.batch[RECORDS / 8] = 3;
        b.batch[FIRST / 8] = at + 1;
        assert_eq!(b.read(at + 1), None);
        b.batch[FIRST / 8] = 0;
        assert_eq!(b.read(0), None);
    }

    #[test]
    fn call_targets_match_the_two_native_mesh_hooks() {
        for (at, bytes) in CHECKS {
            if bytes[0] == 0xe8 {
                let delta = i32::from_le_bytes(bytes[1..].try_into().unwrap());
                assert_eq!(
                    at.wrapping_add_signed(delta as isize + 5),
                    if *at == CALL { INDIRECT } else { DIRECT }
                );
            }
        }
    }

    #[test]
    #[ignore = "needs TEQUILA_TEST_PROGRAM, maps the image without running it"]
    fn retail_only_the_batch_call_changes_and_mismatches_leave_it_intact() {
        let base = crate::engine::program_tests::lay_out().base;
        let original = || image::matches(base, CALL, &INDIRECT_CALL);
        assert!(original());
        // SAFETY: only the test touches the idle, private image.
        unsafe {
            let flag = (base + 0x6_B779 + 6) as *mut u8;
            flag.write(8);
            install(base);
            assert!(original());
            flag.write(4);
            install(base);
        }
        assert_eq!(original(), !crate::engine::enabled("LARP_INDIRECT_MESH"));
        assert!(image::matches(
            base,
            0x13_F0EC,
            &[0xe8, 0x0f, 0xf7, 0x41, 5]
        ));
        assert!(image::matches(
            base,
            DIRECT,
            &[0x41, 0x56, 0x56, 0x57, 0x53]
        ));
        assert!(image::matches(
            base,
            INDIRECT,
            &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54]
        ));
    }

    #[test]
    #[ignore = "mesh-capable D3D12 device and DXC, checks group IDs and measures the commands"]
    fn direct_and_indirect_mesh_groups() {
        use crate::render::{
            pipelines::tests::compiled,
            space::Space,
            testgpu::{Gpu, committed},
        };
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::core::Interface;

        let Some(gpu) = Gpu::get() else { return };
        let Some(code) = compiled(
            "ms_6_5",
            r#"
            RWByteAddressBuffer hits : register(u0);
            struct V { float4 pos : SV_Position; };
            [RootSignature("UAV(u0)")]
            [outputtopology("triangle")] [numthreads(1, 1, 1)]
            void main(uint3 g : SV_GroupID, out vertices V v[3], out indices uint3 t[1]) {
                SetMeshOutputCounts(1, 0);
                v[0].pos = float4(0, 0, 0, 1);
                uint old;
                hits.InterlockedAdd(4 * g.x, 1, old);
            }"#,
        ) else {
            return;
        };
        #[repr(C, align(8))]
        struct Part<T>(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE, T);
        #[repr(C)]
        struct Stream(
            Part<*mut std::ffi::c_void>,
            Part<D3D12_SHADER_BYTECODE>,
            Part<D3D12_PRIMITIVE_TOPOLOGY_TYPE>,
        );

        let d = &gpu.device;
        const N: usize = 1536;
        let records: Vec<_> = (0..N).map(|i| [[0u32, 1, 8][i % 3], 1, 1, 0]).collect();
        // Put the CPU records in the readable tail of a real Native arena.
        // As in render/engine.rs, the CPU and title addresses can differ.
        const ARENA: u64 = 0x2ff3_0000;
        const FRONT: u64 = 1 << 20;
        let space = Space::new(d).unwrap();
        let first = space
            .arena(ARENA, FRONT + (64 << 10), FRONT, FRONT)
            .unwrap()
            + FRONT as usize;
        // SAFETY: the last 64 KiB are ours. Publish once, before either path runs.
        unsafe { std::ptr::copy_nonoverlapping(records.as_ptr(), first as *mut [u32; 4], N) };
        space.in_place(ARENA + FRONT, (N * STRIDE) as u64);
        let mut b = Batch::new();
        b.batch[FIRST / 8] = first;
        b.batch[RECORDS / 8] = N;
        // SAFETY: a private queue, live pipeline and buffers. Each run
        // completes before readback or resetting the counters.
        unsafe {
            let root: ID3D12RootSignature = d.CreateRootSignature(0, &code).unwrap();
            let mut stream = Stream(
                Part(
                    D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE,
                    root.as_raw(),
                ),
                Part(
                    D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_MS,
                    D3D12_SHADER_BYTECODE {
                        pShaderBytecode: code.as_ptr().cast(),
                        BytecodeLength: code.len(),
                    },
                ),
                Part(
                    D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PRIMITIVE_TOPOLOGY,
                    D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                ),
            );
            let state: ID3D12PipelineState = d
                .cast::<ID3D12Device2>()
                .unwrap()
                .CreatePipelineState(&D3D12_PIPELINE_STATE_STREAM_DESC {
                    SizeInBytes: size_of::<Stream>(),
                    pPipelineStateSubobjectStream: (&raw mut stream).cast(),
                })
                .unwrap();
            let arg = D3D12_INDIRECT_ARGUMENT_DESC {
                Type: D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH_MESH,
                ..Default::default()
            };
            let desc = D3D12_COMMAND_SIGNATURE_DESC {
                ByteStride: 12,
                NumArgumentDescs: 1,
                pArgumentDescs: &arg,
                NodeMask: 0,
            };
            let mut sig: Option<ID3D12CommandSignature> = None;
            d.CreateCommandSignature(&desc, None, &mut sig).unwrap();
            let sig = sig.unwrap();
            let hits = committed(
                d,
                D3D12_HEAP_TYPE_DEFAULT,
                32 * N as u64,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            );
            let output = hits.GetGPUVirtualAddress();
            let times = committed(d, D3D12_HEAP_TYPE_DEFAULT, 16, D3D12_RESOURCE_FLAG_NONE);
            let mut q: Option<ID3D12QueryHeap> = None;
            d.CreateQueryHeap(
                &D3D12_QUERY_HEAP_DESC {
                    Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
                    Count: 2,
                    NodeMask: 0,
                },
                &mut q,
            )
            .unwrap();
            let q = q.unwrap();
            let rate = gpu.queue.GetTimestampFrequency().unwrap() as f64;
            let mut samples = [Vec::new(), Vec::new()];
            let mut cpu = [Vec::new(), Vec::new()];
            for direct in [false, true, true, false].into_iter().cycle().take(32) {
                gpu.write_buffer(&hits, 0, &[0; 32 * N]);
                gpu.run(|list| {
                    list.SetGraphicsRootSignature(&root);
                    list.SetPipelineState(&state);
                    list.EndQuery(&q, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                    let began = std::time::Instant::now();
                    for i in 0..N {
                        let address = std::hint::black_box(first + i * STRIDE);
                        list.SetGraphicsRootUnorderedAccessView(0, output + (32 * i) as u64);
                        if direct && let Some(x) = std::hint::black_box(&b).read(address) {
                            list.DispatchMesh(x, 1, 1);
                        } else {
                            // Recorder::indirect without optional overlap tracking.
                            let title = space.title_address(address as u64);
                            assert!(space.backed(title, 20));
                            let (args, at) = space.place(title).unwrap();
                            list.ExecuteIndirect(&sig, 1, args, at, None, 0);
                        }
                    }
                    cpu[direct as usize].push(began.elapsed().as_nanos());
                    list.EndQuery(&q, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                    list.ResolveQueryData(&q, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &times, 0);
                });
                let read = gpu.read_buffer(&hits, 0, 32 * N as u64);
                for (draw, data) in read.chunks_exact(32).enumerate() {
                    for (id, word) in data.chunks_exact(4).enumerate() {
                        let expected = u32::from(id < records[draw][0] as usize);
                        assert_eq!(
                            u32::from_le_bytes(word.try_into().unwrap()),
                            expected,
                            "draw {draw} group {id}, direct={direct}"
                        );
                    }
                }
                let stamps = gpu.read_buffer(&times, 0, 16);
                let tick = |i| u64::from_le_bytes(stamps[i..i + 8].try_into().unwrap());
                samples[direct as usize].push(tick(8) - tick(0));
            }
            for ((name, mut values), mut recording) in ["indirect", "eligible direct"]
                .into_iter()
                .zip(samples)
                .zip(cpu)
            {
                values.sort_unstable();
                recording.sort_unstable();
                let gpu_ns = (values[7] + values[8]) as f64 * 0.5e9 / rate / N as f64;
                let cpu_ns = (recording[7] + recording[8]) as f64 * 0.5 / N as f64;
                println!("{name}: GPU {gpu_ns:.1}, CPU {cpu_ns:.1} ns/mesh command (median)");
            }
        }
        let errors = gpu.complaints();
        assert!(errors.is_empty(), "{:?}", errors.first());
    }
}
