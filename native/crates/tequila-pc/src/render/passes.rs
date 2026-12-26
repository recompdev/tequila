//! Small programs of our own that make textures out of textures, for what follows the engine's upscaler: one table of what they read and write,
//! and a few constants. They are recorded into lists of ours ([`super::recorder::Recorder::aside`]), which leave nothing behind for the next.
use std::mem::ManuallyDrop;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use crate::d3d::err;

/// What a texture is at in a list of ours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Is {
    /// Where every list finds and leaves it.
    Home,
    /// Compute programs read it (the layout the older kind of barriers has for that too).
    Read,
    /// They write it.
    Written,
}

impl Is {
    fn uses(self) -> (D3D12_BARRIER_SYNC, D3D12_BARRIER_ACCESS, D3D12_BARRIER_LAYOUT) {
        match self {
            Is::Home => (D3D12_BARRIER_SYNC_ALL, D3D12_BARRIER_ACCESS_COMMON, D3D12_BARRIER_LAYOUT_COMMON),
            Is::Read => (D3D12_BARRIER_SYNC_COMPUTE_SHADING, D3D12_BARRIER_ACCESS_SHADER_RESOURCE, D3D12_BARRIER_LAYOUT_SHADER_RESOURCE),
            Is::Written => (D3D12_BARRIER_SYNC_COMPUTE_SHADING, D3D12_BARRIER_ACCESS_UNORDERED_ACCESS, D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS),
        }
    }
}

/// All of a texture goes from one to the other.
pub(super) fn turn(list: &ID3D12GraphicsCommandList7, texture: &ID3D12Resource, from: Is, to: Is) {
    turn_all(list, &[(texture, from, to)]);
}

/// Transitions multiple textures in a single Barrier() call.
pub(super) fn turn_all(list: &ID3D12GraphicsCommandList7, items: &[(&ID3D12Resource, Is, Is)]) {
    if items.is_empty() {
        return;
    }
    let barriers: Vec<D3D12_TEXTURE_BARRIER> = items
        .iter()
        .map(|&(texture, from, to)| {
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
        })
        .collect();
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
    unsafe { device.CreateCommittedResource3(&properties, D3D12_HEAP_FLAG_CREATE_NOT_ZEROED, &desc, D3D12_BARRIER_LAYOUT_COMMON, None, None, None, &mut made) }
        .map_err(err("a texture of ours"))?;
    made.ok_or_else(|| "no texture of ours".into())
}

/// A texture as a program sees it: which, and in what format (one it was made for).
pub(super) type Seen<'a> = (&'a ID3D12Resource, DXGI_FORMAT);

/// How many runs of a program may be on their way to the card at once; there is one in a frame.
const RUNS: u32 = 64;

pub(super) struct Pass {
    signature: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    heap: ID3D12DescriptorHeap,
    step: u32,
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
        Self::with_buffers(device, code, constants, reads, writes, 0)
    }

    /// [`Self::new`], for one that reads so many buffers besides, by their addresses, behind the textures ([`Self::run_with`]).
    pub(super) fn with_buffers(device: &ID3D12Device, code: &[u8], constants: u32, reads: u32, writes: u32, buffers: u32) -> Result<Pass, String> {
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
            let heap = D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: RUNS * (reads + writes),
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            };
            Ok(Pass {
                signature,
                pipeline: pipeline.map_err(err("a program of ours"))?,
                heap: device.CreateDescriptorHeap(&heap).map_err(err("the views for a program of ours"))?,
                step: device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV),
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
        self.run_with(device, list, constants, reads, writes, &[], groups);
    }

    /// [`Self::run`] with the card's addresses of the buffers it reads, which lists can read now.
    #[expect(clippy::too_many_arguments, reason = "all of it is the program's")]
    pub(super) fn run_with(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList7,
        constants: &[u32],
        reads: &[Option<Seen>],
        writes: &[Seen],
        buffers: &[u64],
        groups: [u32; 2],
    ) {
        assert!(reads.len() == self.reads as usize && writes.len() == self.writes as usize && buffers.len() == self.buffers as usize);
        let first = self.next * (self.reads + self.writes);
        self.next = (self.next + 1) % RUNS;
        // SAFETY: views inside our heap of textures that are there; an open list of ours.
        unsafe {
            let at = |n: usize| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: self.heap.GetCPUDescriptorHandleForHeapStart().ptr + (first as usize + n) * self.step as usize };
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
            list.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            list.SetComputeRootSignature(&self.signature);
            list.SetPipelineState(&self.pipeline);
            list.SetComputeRoot32BitConstants(0, constants.len() as u32, constants.as_ptr().cast(), 0);
            let table = self.heap.GetGPUDescriptorHandleForHeapStart().ptr + u64::from(first) * u64::from(self.step);
            list.SetComputeRootDescriptorTable(1, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: table });
            buffers.iter().enumerate().for_each(|(i, &at)| list.SetComputeRootShaderResourceView(2 + i as u32, at));
            list.Dispatch(groups[0], groups[1], 1);
        }
    }
}
