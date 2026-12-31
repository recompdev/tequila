//! Small programs of our own that make textures out of textures, for what follows the engine's upscaler: one table of what they read and write,
//! and a few constants. They are recorded into lists of ours ([`super::recorder::Recorder::aside`]), which leave nothing behind for the next.
use std::cell::Cell;
use std::mem::ManuallyDrop;
use std::sync::{Arc, Mutex, OnceLock, Weak};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use crate::d3d::err;

/// What a texture is at in a list of ours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Is {
    /// `COMMON`: where lists find and leave the textures of our passes, and those of the game that a list of our own was given ([`super::layouts::Tracker::open`]).
    Home,
    /// A private sanitize output at home. Upscalers can sample or copy it, including on a compute list.
    Input,
    /// Compute programs read it (the layout the older kind of barriers has for that too).
    Read,
    /// They write it.
    Written,
    /// The destination of a texture copy.
    CopiedInto,
}

impl Is {
    fn uses(self) -> (D3D12_BARRIER_SYNC, D3D12_BARRIER_ACCESS, D3D12_BARRIER_LAYOUT) {
        match self {
            Is::Home => (D3D12_BARRIER_SYNC_ALL, D3D12_BARRIER_ACCESS_COMMON, D3D12_BARRIER_LAYOUT_COMMON),
            Is::Input => (
                D3D12_BARRIER_SYNC_ALL_SHADING | D3D12_BARRIER_SYNC_COPY,
                D3D12_BARRIER_ACCESS_SHADER_RESOURCE | D3D12_BARRIER_ACCESS_COPY_SOURCE,
                D3D12_BARRIER_LAYOUT_COMMON,
            ),
            Is::Read => (D3D12_BARRIER_SYNC_COMPUTE_SHADING, D3D12_BARRIER_ACCESS_SHADER_RESOURCE, D3D12_BARRIER_LAYOUT_SHADER_RESOURCE),
            Is::Written => (D3D12_BARRIER_SYNC_COMPUTE_SHADING, D3D12_BARRIER_ACCESS_UNORDERED_ACCESS, D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS),
            Is::CopiedInto => (D3D12_BARRIER_SYNC_COPY, D3D12_BARRIER_ACCESS_COPY_DEST, D3D12_BARRIER_LAYOUT_COPY_DEST),
        }
    }
}

/// All of a texture goes from one to the other.
pub(super) fn turn(list: &ID3D12GraphicsCommandList7, texture: &ID3D12Resource, from: Is, to: Is) {
    emit(list, &[transition(texture, from, to)]);
}

/// Independent transitions at one point in a list. The largest batch here is XeSS's six inputs,
/// two sanitized copies and output. Keep those on the stack and issue just one barrier group.
pub(super) fn turn_batch(list: &ID3D12GraphicsCommandList7, changes: &[(&ID3D12Resource, Is, Is)]) {
    const INLINE: usize = 9;
    let make = |&(texture, from, to): &(&ID3D12Resource, Is, Is)| transition(texture, from, to);
    match changes {
        [] => {}
        [one] => emit(list, &[make(one)]),
        many if many.len() <= INLINE => {
            let mut barriers: [_; INLINE] = std::array::from_fn(|_| D3D12_TEXTURE_BARRIER::default());
            for (slot, change) in barriers.iter_mut().zip(many) {
                *slot = make(change);
            }
            emit(list, &barriers[..many.len()]);
        }
        many => emit(list, &many.iter().map(make).collect::<Vec<_>>()),
    }
}

/// Up to two independent textures with the same transition.
pub(super) fn turn_pair(list: &ID3D12GraphicsCommandList7, textures: [Option<&ID3D12Resource>; 2], from: Is, to: Is) {
    match textures {
        [Some(a), Some(b)] => turn_batch(list, &[(a, from, to), (b, from, to)]),
        [Some(t), None] | [None, Some(t)] => turn(list, t, from, to),
        [None, None] => {}
    }
}

fn transition(texture: &ID3D12Resource, from: Is, to: Is) -> D3D12_TEXTURE_BARRIER {
    let ((sync, access, layout), after) = (from.uses(), to.uses());
    D3D12_TEXTURE_BARRIER {
        SyncBefore: sync,
        SyncAfter: after.0,
        AccessBefore: access,
        AccessAfter: after.1,
        LayoutBefore: layout,
        LayoutAfter: after.2,
        // SAFETY: the texture is there for the call; nobody counts it.
        pResource: unsafe { std::mem::transmute_copy(texture) },
        Subresources: D3D12_BARRIER_SUBRESOURCE_RANGE { IndexOrFirstMipLevel: u32::MAX, ..Default::default() },
        Flags: D3D12_TEXTURE_BARRIER_FLAG_NONE,
    }
}

fn emit(list: &ID3D12GraphicsCommandList7, barriers: &[D3D12_TEXTURE_BARRIER]) {
    let group = D3D12_BARRIER_GROUP {
        Type: D3D12_BARRIER_TYPE_TEXTURE,
        NumBarriers: barriers.len() as u32,
        Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: barriers.as_ptr() },
    };
    // SAFETY: an open list of ours; everything named is there for the call.
    unsafe { list.Barrier(&[group]) };
}

/// The format a program reads or writes a texture in that was made in `format`: numbers as they are for one without a kind, depth as a number.
pub(super) fn plain(format: DXGI_FORMAT) -> DXGI_FORMAT {
    match format {
        DXGI_FORMAT_R32G32B32A32_TYPELESS => DXGI_FORMAT_R32G32B32A32_FLOAT,
        DXGI_FORMAT_R16G16B16A16_TYPELESS => DXGI_FORMAT_R16G16B16A16_FLOAT,
        DXGI_FORMAT_R32G32_TYPELESS => DXGI_FORMAT_R32G32_FLOAT,
        DXGI_FORMAT_R32G8X24_TYPELESS | DXGI_FORMAT_D32_FLOAT_S8X24_UINT => DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS,
        DXGI_FORMAT_R10G10B10A2_TYPELESS => DXGI_FORMAT_R10G10B10A2_UNORM,
        DXGI_FORMAT_R8G8B8A8_TYPELESS | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => DXGI_FORMAT_R8G8B8A8_UNORM,
        DXGI_FORMAT_B8G8R8A8_TYPELESS | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => DXGI_FORMAT_B8G8R8A8_UNORM,
        DXGI_FORMAT_R16G16_TYPELESS => DXGI_FORMAT_R16G16_FLOAT,
        DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_D32_FLOAT => DXGI_FORMAT_R32_FLOAT,
        DXGI_FORMAT_R24G8_TYPELESS | DXGI_FORMAT_D24_UNORM_S8_UINT => DXGI_FORMAT_R24_UNORM_X8_TYPELESS,
        DXGI_FORMAT_R8G8_TYPELESS => DXGI_FORMAT_R8G8_UNORM,
        DXGI_FORMAT_R16_TYPELESS | DXGI_FORMAT_D16_UNORM => DXGI_FORMAT_R16_UNORM,
        DXGI_FORMAT_R8_TYPELESS => DXGI_FORMAT_R8_UNORM,
        other => other,
    }
}

/// A texture on the card that programs read and write, at home.
pub(super) fn texture(device: &ID3D12Device, [width, height]: [u32; 2], format: DXGI_FORMAT) -> Result<ID3D12Resource, String> {
    let desc = D3D12_RESOURCE_DESC1 {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: width.into(),
        Height: height,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let properties = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let device: ID3D12Device10 = device.cast().map_err(err("the device is no ID3D12Device10"))?;
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: a plain creation.
    unsafe { device.CreateCommittedResource3(&properties, D3D12_HEAP_FLAG_NONE, &desc, D3D12_BARRIER_LAYOUT_COMMON, None, None, None, &mut made) }
        .map_err(err("a texture of ours"))?;
    made.ok_or_else(|| "no texture of ours".into())
}

/// A texture as a program sees it: which, and in what format (one it was made for).
pub(super) type Seen<'a> = (&'a ID3D12Resource, DXGI_FORMAT);

/// How many runs of each program may be on their way to the card at once.
const RUNS: u32 = 64;
const DESCRIPTORS: u32 = 4096;

/// Each pass leases a distinct 64-run ring in the device's heap. A busy pass cannot wrap
/// onto a different recorder's tables. Allocation and release never lock the dispatch path.
struct Ring {
    device: usize,
    heap: ID3D12DescriptorHeap,
    slots: u64,
    cpu: usize,
    gpu: u64,
    step: u32,
}

/// One bit per RUNS descriptors. A table and all its successors must fit contiguously.
fn reserve(used: u64, width: u32) -> Option<u64> {
    const SLOTS: u32 = DESCRIPTORS / RUNS;
    const _: () = assert!(SLOTS == u64::BITS);
    if !(1..=SLOTS).contains(&width) {
        return None;
    }
    let mask = u64::MAX >> (SLOTS - width);
    (0..=SLOTS - width).map(|start| mask << start).find(|bits| used & bits == 0)
}

impl Ring {
    fn shared(device: &ID3D12Device, width: u32) -> Result<Arc<Self>, String> {
        static SHARED: OnceLock<bool> = OnceLock::new();
        static RINGS: Mutex<Vec<Weak<Ring>>> = Mutex::new(Vec::new());
        if !*SHARED.get_or_init(|| super::dlss_inputs::says("LARP_PC_PASSES_SHARED_HEAP")) {
            return Self::private(device, width);
        }
        let key = device.as_raw() as usize;
        let mut rings = RINGS.lock().unwrap_or_else(|e| e.into_inner());
        let mut heap = None;
        let mut used = 0;
        rings.retain(|weak| {
            let Some(ring) = weak.upgrade() else { return false };
            if ring.device == key {
                used |= ring.slots;
                heap.get_or_insert_with(|| ring.heap.clone());
            }
            true
        });
        // All upscaler variants fit together. Never overwrite live ranges if more
        // programs are added or multiple renderers are being tested.
        let Some(slots) = reserve(used, width) else { return Self::private(device, width) };
        let heap = match heap {
            Some(heap) => heap,
            None => Self::heap(device, DESCRIPTORS)?,
        };
        let ring = Self::at(device, heap, slots);
        rings.push(Arc::downgrade(&ring));
        Ok(ring)
    }

    fn private(device: &ID3D12Device, width: u32) -> Result<Arc<Self>, String> {
        Ok(Self::at(device, Self::heap(device, RUNS * width)?, 0))
    }

    fn heap(device: &ID3D12Device, count: u32) -> Result<ID3D12DescriptorHeap, String> {
        let desc = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            NumDescriptors: count,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            NodeMask: 0,
        };
        // SAFETY: a plain creation.
        unsafe { device.CreateDescriptorHeap(&desc) }.map_err(err("the views for a program of ours"))
    }

    fn at(device: &ID3D12Device, heap: ID3D12DescriptorHeap, slots: u64) -> Arc<Self> {
        // SAFETY: the heap keeps its device alive and the range fits entirely inside it.
        unsafe {
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
            let offset = if slots == 0 { 0 } else { slots.trailing_zeros() * RUNS * step };
            Arc::new(Self {
                device: device.as_raw() as usize,
                cpu: heap.GetCPUDescriptorHandleForHeapStart().ptr + offset as usize,
                gpu: heap.GetGPUDescriptorHandleForHeapStart().ptr + u64::from(offset),
                heap,
                slots,
                step,
            })
        }
    }
}

/// Only span consecutive passes of ours on this recording. A reset, an SDK call or an
/// unrelated pass may bind another heap, so each such boundary starts a fresh batch.
pub(super) struct Batch<'a> {
    pub(super) list: &'a ID3D12GraphicsCommandList7,
    bound: Cell<usize>,
}

impl<'a> Batch<'a> {
    pub(super) fn new(list: &'a ID3D12GraphicsCommandList7) -> Self {
        Self { list, bound: Cell::new(0) }
    }

    fn bind(&self, ring: &Ring) {
        let key = ring.heap.as_raw() as usize;
        if self.bound.replace(key) != key || ring.slots == 0 {
            // SAFETY: an open list and a shader-visible heap kept by the pass.
            unsafe { self.list.SetDescriptorHeaps(&[Some(ring.heap.clone())]) };
        }
    }
}

pub(super) struct Pass {
    signature: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    ring: Arc<Ring>,
    reads: u32,
    writes: u32,
    buffers: u32,
    next: u32,
}

// SAFETY: D3D12's objects are free-threaded.
unsafe impl Send for Pass {}

impl Pass {
    /// A program with `constants` words at `b0`, so many textures it reads from `t0` on and writes from `u0` on; at `s0` it finds one that
    /// goes from texel to texel evenly and stops at the edges.
    pub(super) fn new(device: &ID3D12Device, code: &[u8], constants: u32, reads: u32, writes: u32) -> Result<Pass, String> {
        // Frame Warp records on the present list and has its own lifetime and descriptor budget.
        Self::build(device, code, constants, reads, writes, 0, Ring::private(device, reads + writes)?)
    }

    /// Programs on the upscaler's lists share one device heap, including all sharpening variants.
    pub(super) fn shared(device: &ID3D12Device, code: &[u8], constants: u32, reads: u32, writes: u32) -> Result<Pass, String> {
        Self::with_buffers(device, code, constants, reads, writes, 0)
    }

    /// [`Self::shared`], for one that reads so many buffers besides, by their addresses, behind the textures ([`Self::run_with`]).
    pub(super) fn with_buffers(device: &ID3D12Device, code: &[u8], constants: u32, reads: u32, writes: u32, buffers: u32) -> Result<Pass, String> {
        Self::build(device, code, constants, reads, writes, buffers, Ring::shared(device, reads + writes)?)
    }

    fn build(device: &ID3D12Device, code: &[u8], constants: u32, reads: u32, writes: u32, buffers: u32, ring: Arc<Ring>) -> Result<Pass, String> {
        let range = |kind, count, at| D3D12_DESCRIPTOR_RANGE1 {
            RangeType: kind,
            NumDescriptors: count,
            Flags: D3D12_DESCRIPTOR_RANGE_FLAG_DATA_VOLATILE,
            OffsetInDescriptorsFromTableStart: at,
            ..Default::default()
        };
        let ranges = [range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, reads, 0), range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, writes, reads)];
        let mut parameters = vec![
            D3D12_ROOT_PARAMETER1 {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER1_0 { Constants: D3D12_ROOT_CONSTANTS { Num32BitValues: constants, ..Default::default() } },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            D3D12_ROOT_PARAMETER1 {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER1_0 { DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE1 { NumDescriptorRanges: 2, pDescriptorRanges: ranges.as_ptr() } },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        parameters.extend((0..buffers).map(|i| D3D12_ROOT_PARAMETER1 {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_SRV,
            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                Descriptor: D3D12_ROOT_DESCRIPTOR1 { ShaderRegister: reads + i, Flags: D3D12_ROOT_DESCRIPTOR_FLAG_DATA_VOLATILE, ..Default::default() },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        }));
        let sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
            MaxLOD: f32::MAX,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            ..Default::default()
        };
        let desc = D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
            Version: D3D_ROOT_SIGNATURE_VERSION_1_1,
            Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 {
                Desc_1_1: D3D12_ROOT_SIGNATURE_DESC1 { NumParameters: parameters.len() as u32, pParameters: parameters.as_ptr(), NumStaticSamplers: 1, pStaticSamplers: &sampler, ..Default::default() },
            },
        };
        // SAFETY: descriptions that live for the calls, a program of ours.
        unsafe {
            let mut blob = None;
            D3D12SerializeVersionedRootSignature(&desc, &mut blob, None).map_err(err("a root signature of ours"))?;
            let blob = blob.ok_or("no root signature")?;
            let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
            let signature: ID3D12RootSignature = device.CreateRootSignature(0, bytes).map_err(err("a root signature of ours"))?;
            let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: ManuallyDrop::new(Some(signature.clone())),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            let pipeline = device.CreateComputePipelineState(&desc);
            ManuallyDrop::drop(&mut desc.pRootSignature);
            Ok(Pass {
                signature,
                pipeline: pipeline.map_err(err("a program of ours"))?,
                ring,
                reads,
                writes,
                buffers,
                next: 0,
            })
        }
    }

    /// Runs it. One that is not there reads as nought. The textures are at [`Is::Read`] (or home) and [`Is::Written`], and stay until the card is
    /// through with the list.
    pub(super) fn run(&mut self, device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, constants: &[u32], reads: &[Option<Seen>], writes: &[Seen], groups: [u32; 2]) {
        self.run_with(device, &Batch::new(list), constants, reads, writes, &[], groups);
    }

    /// [`Self::run`] with the card's addresses of the buffers it reads, which lists can read now.
    #[expect(clippy::too_many_arguments, reason = "all of it is the program's")]
    pub(super) fn run_with(
        &mut self,
        device: &ID3D12Device,
        batch: &Batch,
        constants: &[u32],
        reads: &[Option<Seen>],
        writes: &[Seen],
        buffers: &[u64],
        groups: [u32; 2],
    ) {
        assert!(reads.len() == self.reads as usize && writes.len() == self.writes as usize && buffers.len() == self.buffers as usize);
        let list = batch.list;
        let ring = &self.ring;
        let first = self.next * (self.reads + self.writes);
        self.next = (self.next + 1) % RUNS;
        // SAFETY: views inside our heap of textures that are there; an open list of ours.
        unsafe {
            let at = |n: usize| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: ring.cpu + (first as usize + n) * ring.step as usize };
            for (n, read) in reads.iter().enumerate() {
                let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: read.map_or(DXGI_FORMAT_R32_FLOAT, |r| r.1),
                    ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } },
                };
                device.CreateShaderResourceView(read.map(|r| r.0), Some(&desc), at(n));
            }
            for (n, write) in writes.iter().enumerate() {
                let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC { Format: write.1, ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D, ..Default::default() };
                device.CreateUnorderedAccessView(write.0, None::<&ID3D12Resource>, Some(&desc), at(reads.len() + n));
            }
            batch.bind(ring);
            list.SetComputeRootSignature(&self.signature);
            list.SetPipelineState(&self.pipeline);
            list.SetComputeRoot32BitConstants(0, constants.len() as u32, constants.as_ptr().cast(), 0);
            let table = ring.gpu + u64::from(first) * u64::from(ring.step);
            list.SetComputeRootDescriptorTable(1, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: table });
            buffers.iter().enumerate().for_each(|(i, &at)| list.SetComputeRootShaderResourceView(2 + i as u32, at));
            list.Dispatch(groups[0], groups[1], 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::Gpu;

    #[test]
    fn all_upscaler_programs_fit_without_reusing_live_tables() {
        let mut used = 0;
        // Sanitize, mask, plain, guides, three raw programs, seven sharpen variants.
        for width in [2, 3, 2, 14, 6, 4, 5, 2, 2, 2, 2, 2, 2, 2] {
            let slots = reserve(used, width).unwrap();
            assert_eq!(slots.count_ones(), width);
            assert_eq!(used & slots, 0);
            used |= slots;
        }
        assert_eq!(reserve(used, 14), Some(!used));
        assert_eq!(reserve(used, 15), None);
        assert_eq!(reserve(u64::MAX, 1), None);
        assert_eq!(reserve(0, 64), Some(u64::MAX));
        assert_eq!(reserve(0, 65), None);
        assert_eq!(reserve(!0x3c, 4), Some(0x3c));
        assert_eq!(reserve(!0x3c, 5), None);
    }

    #[test]
    fn two_programs_fill_and_wrap_their_tables_on_separate_lists() {
        let debug = std::env::var("TEQUILA_D3D_DEBUG").as_deref() == Ok("1");
        let Some(gpu) = Gpu::get() else {
            assert!(!debug, "the requested D3D12 debug run requires a device");
            return;
        };
        let device = &gpu.device;
        if debug {
            assert!(device.cast::<ID3D12InfoQueue>().is_ok(), "the requested D3D12 debug layer must be active");
        }
        let format = DXGI_FORMAT_R16G16B16A16_FLOAT;
        let program = include_bytes!("../../shaders/clean.dxil");
        let [mut a, mut b] = [(); 2].map(|_| Pass::shared(device, program, 3, 1, 1).unwrap());
        let shared = super::super::dlss_inputs::says("LARP_PC_PASSES_SHARED_HEAP");
        assert_eq!(a.ring.heap == b.ring.heap, shared);
        if shared {
            // SAFETY: a query of the heap owned by both passes.
            assert_eq!(unsafe { a.ring.heap.GetDesc() }.NumDescriptors, DESCRIPTORS);
            let bytes = (RUNS * 2 * a.ring.step) as usize;
            assert!(a.ring.cpu.abs_diff(b.ring.cpu) >= bytes);
            assert!(a.ring.gpu.abs_diff(b.ring.gpu) >= bytes as u64);
        }
        let [x, y] = [(); 2].map(|_| texture(device, [8, 8], format).unwrap());
        for runs in [RUNS, 1] {
            gpu.run(|list| {
                let batch = Batch::new(list);
                turn_batch(list, &[]);
                for _ in 0..runs {
                    turn_pair(list, [Some(&x), Some(&y)], Is::Home, Is::Written);
                    a.run_with(device, &batch, &[8, 8, 0], &[None], &[(&x, format)], &[], [1, 1]);
                    turn_batch(list, &[(&x, Is::Written, Is::Read)]);
                    b.run_with(device, &batch, &[8, 8, 0], &[Some((&x, format))], &[(&y, format)], &[], [1, 1]);
                    turn_batch(list, &[(&x, Is::Read, Is::Home), (&y, Is::Written, Is::Home)]);
                }
            });
            assert_eq!((a.next, b.next), (runs % RUNS, runs % RUNS));
        }
        let complaints = gpu.complaints();
        assert!(complaints.is_empty(), "{complaints:?}");
    }
}
