//! Optional FSR 3.1 interpolation-only motion guard, Native.
//! One private texture per FG context. No engine textures are modified.
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

const CODE: &[u8] = include_bytes!("fg_motion.dxil");
const SLOTS: u32 = 64;
const READ: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;

pub(super) struct Guard {
    device: ID3D12Device,
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
    heap: ID3D12DescriptorHeap,
    output: ID3D12Resource,
    size: [u32; 2],
    rest: D3D12_RESOURCE_STATES,
    slot: AtomicU32,
}

fn supports(version: &str, flags: u32) -> bool {
    version.starts_with("3.1.") && flags & (2 | 4 | 8) == 8
}

impl Guard {
    pub(super) fn requested(version: &str, flags: u32) -> bool {
        supports(version, flags) && std::env::var("LARP_FSR_FG_MOTION").as_deref() == Ok("1")
    }

    pub(super) fn new(device: &ID3D12Device, size: [u32; 2], common: bool) -> windows::core::Result<Self> {
        let rest = if common { D3D12_RESOURCE_STATE_COMMON } else { READ };
        // SAFETY: the embedded DXIL contains its own root signature. All descriptions
        // live for the corresponding calls and the context owns the results.
        unsafe {
            let root: ID3D12RootSignature = device.CreateRootSignature(0, CODE)?;
            let mut pipeline = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: ManuallyDrop::new(Some(root.clone())),
                CS: D3D12_SHADER_BYTECODE {
                    pShaderBytecode: CODE.as_ptr().cast(),
                    BytecodeLength: CODE.len(),
                },
                ..Default::default()
            };
            let pso = device.CreateComputePipelineState(&pipeline);
            ManuallyDrop::drop(&mut pipeline.pRootSignature);
            let pso = pso?;
            let heap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NumDescriptors: 3 * SLOTS,
                NodeMask: 0,
            })?;
            let mut tex = None;
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: size[0].into(),
                Height: size[1],
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_R16G16_FLOAT,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                ..Default::default()
            };
            device.CreateCommittedResource(
                &D3D12_HEAP_PROPERTIES {
                    Type: D3D12_HEAP_TYPE_DEFAULT,
                    CreationNodeMask: 1,
                    VisibleNodeMask: 1,
                    ..Default::default()
                },
                D3D12_HEAP_FLAG_NONE,
                &desc,
                rest,
                None,
                &mut tex,
            )?;
            Ok(Self {
                device: device.clone(),
                root,
                pso,
                heap,
                output: tex.unwrap(),
                size,
                rest,
                slot: AtomicU32::new(0),
            })
        }
    }

    /// The caller retains the FG context and input textures until this list
    /// has completed on the same queue. All resources return to their rest state.
    pub(super) unsafe fn filter(
        &self,
        list: &ID3D12GraphicsCommandList,
        depth: &ID3D12Resource,
        mv: &ID3D12Resource,
        size: [u32; 2],
        scale: [f32; 2],
    ) -> Option<&ID3D12Resource> {
        if size != self.size || !scale.iter().all(|v| v.is_finite() && *v != 0.0) {
            return None;
        }
        // SAFETY: live resources and open direct list per caller. Reject unknown
        // guide formats, size changes, MSAA, arrays and non-readable inputs.
        unsafe {
            let z = depth.GetDesc();
            let m = mv.GetDesc();
            if [z, m].iter().any(|d| {
                d.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
                    || d.Width != u64::from(size[0])
                    || d.Height != size[1]
                    || d.DepthOrArraySize != 1
                    || d.SampleDesc.Count != 1
                    || d.Flags.contains(D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE)
            }) || m.Format != DXGI_FORMAT_R16G16_FLOAT
            {
                return None;
            }
            let zfmt = match z.Format {
                DXGI_FORMAT_R32G8X24_TYPELESS => DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS,
                DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_R32_FLOAT => DXGI_FORMAT_R32_FLOAT,
                _ => return None,
            };
            let slot = self.slot.fetch_add(1, Ordering::Relaxed) % SLOTS;
            let stride = self.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
            let cpu = |i: u32| D3D12_CPU_DESCRIPTOR_HANDLE {
                ptr: self.heap.GetCPUDescriptorHandleForHeapStart().ptr + ((3 * slot + i) * stride) as usize,
            };
            for (i, t, format) in [(0, depth, zfmt), (1, mv, m.Format)] {
                let srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: format,
                    ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Texture2D: D3D12_TEX2D_SRV {
                            MipLevels: 1,
                            ..Default::default()
                        },
                    },
                };
                self.device.CreateShaderResourceView(t, Some(&srv), cpu(i));
            }
            self.device.CreateUnorderedAccessView(&self.output, None, None, cpu(2));
            let common = self.rest == D3D12_RESOURCE_STATE_COMMON;
            let change = |back: bool| {
                let barrier = |res: &ID3D12Resource, state| D3D12_RESOURCE_BARRIER {
                    Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
                    Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                    Anonymous: D3D12_RESOURCE_BARRIER_0 {
                        Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                            // Borrowed COM reference, held by the context or the caller.
                            pResource: std::mem::transmute_copy(res),
                            Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                            StateBefore: if back { state } else { self.rest },
                            StateAfter: if back { self.rest } else { state },
                        }),
                    },
                };
                let out = barrier(&self.output, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                if common {
                    list.ResourceBarrier(&[out, barrier(depth, READ), barrier(mv, READ)]);
                } else {
                    list.ResourceBarrier(&[out]);
                }
            };
            change(false);
            list.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            list.SetComputeRootSignature(&self.root);
            list.SetPipelineState(&self.pso);
            let constants = [size[0], size[1], scale[0].to_bits(), scale[1].to_bits()];
            list.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
            let mut gpu = self.heap.GetGPUDescriptorHandleForHeapStart();
            gpu.ptr += u64::from(3 * slot * stride);
            list.SetComputeRootDescriptorTable(1, gpu);
            list.Dispatch(size[0].div_ceil(8), size[1].div_ceil(8), 1);
            change(true);
        }
        Some(&self.output)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_render_resolution_unjittered_reversed_depth_fsr31() {
        for flags in 0..64 {
            assert_eq!(super::supports("3.1.6", flags), flags & 8 != 0 && flags & 6 == 0);
        }
        assert!(!super::supports("4.0.2", 8));
        assert!(!super::supports("?", 8));
    }
}
