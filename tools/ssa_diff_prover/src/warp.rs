use super::*;
use std::{
    mem::ManuallyDrop,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::RECT,
    Graphics::Dxgi::{Common::*, *},
};

const SIDE: u32 = 64; // even an R32 row meets the 256-byte pitch requirement
const COLOR: DXGI_FORMAT = DXGI_FORMAT_R32G32B32A32_FLOAT;
const BUFFER: u32 = 65536;

unsafe fn device() -> Result<ID3D12Device> {
    let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
    let warp: IDXGIAdapter1 = factory.EnumWarpAdapter()?;
    if warp.GetDesc1()?.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0 {
        return Err("DXGI returned a non-software adapter".into());
    }
    let mut device = None;
    D3D12CreateDevice(&warp, D3D_FEATURE_LEVEL_11_0, &mut device)?;
    device.ok_or_else(|| "WARP unavailable".into())
}

// One table for bounded views. Build every range at the reflected register and
// space. Static point samplers let us use a single shader-visible heap.
unsafe fn root(
    device: &ID3D12Device,
    shader: &Shader,
) -> Result<(ID3D12RootSignature, Vec<D3D12_SHADER_INPUT_BIND_DESC>)> {
    let mut views = vec![];
    let mut ranges = vec![];
    let mut samplers = vec![];
    for b in &shader.bindings {
        if b.BindCount == 0
            || b.BindCount > 64
            || views.len() + samplers.len() + b.BindCount as usize > 128
        {
            return Err("unbounded or oversized descriptor table".into());
        }
        let kind = match class(b.Type) {
            "CBV" => D3D12_DESCRIPTOR_RANGE_TYPE_CBV,
            "SRV" => D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            "UAV" => D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
            _ => {
                for i in 0..b.BindCount {
                    let comparison = b.uFlags & D3D_SIF_COMPARISON_SAMPLER.0 as u32 != 0;
                    samplers.push(D3D12_STATIC_SAMPLER_DESC {
                        Filter: if comparison {
                            D3D12_FILTER_COMPARISON_MIN_MAG_MIP_POINT
                        } else {
                            D3D12_FILTER_MIN_MAG_MIP_POINT
                        },
                        AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                        AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                        AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                        MaxAnisotropy: 1,
                        ComparisonFunc: D3D12_COMPARISON_FUNC_LESS_EQUAL,
                        MaxLOD: f32::MAX,
                        ShaderRegister: b.BindPoint + i,
                        RegisterSpace: b.Space,
                        ..Default::default()
                    });
                }
                continue;
            }
        };
        ranges.push(D3D12_DESCRIPTOR_RANGE {
            RangeType: kind,
            NumDescriptors: b.BindCount,
            BaseShaderRegister: b.BindPoint,
            RegisterSpace: b.Space,
            OffsetInDescriptorsFromTableStart: views.len() as u32,
        });
        views.extend(std::iter::repeat_n(*b, b.BindCount as usize));
    }
    let table = D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                NumDescriptorRanges: ranges.len() as u32,
                pDescriptorRanges: ranges.as_ptr(),
            },
        },
        ..Default::default()
    };
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: u32::from(!ranges.is_empty()),
        pParameters: &table,
        NumStaticSamplers: samplers.len() as u32,
        pStaticSamplers: samplers.as_ptr(),
        ..Default::default()
    };
    let mut blob = None;
    D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
    let blob = blob.ok_or("no serialized root signature")?;
    let bytes = slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize());
    Ok((device.CreateRootSignature(0, bytes)?, views))
}

fn bytecode(b: &[u8]) -> D3D12_SHADER_BYTECODE {
    D3D12_SHADER_BYTECODE {
        pShaderBytecode: b.as_ptr().cast(),
        BytecodeLength: b.len(),
    }
}

unsafe fn pipeline(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    shader: &Shader,
    vs: Option<&[u8]>,
) -> Result<ID3D12PipelineState> {
    if let Some(vs) = vs {
        let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            VS: bytecode(vs),
            PS: bytecode(&shader.bytes),
            SampleMask: u32::MAX,
            PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            NumRenderTargets: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            RasterizerState: D3D12_RASTERIZER_DESC {
                FillMode: D3D12_FILL_MODE_SOLID,
                CullMode: D3D12_CULL_MODE_NONE,
                DepthClipEnable: true.into(),
                ..Default::default()
            },
            ..Default::default()
        };
        desc.RTVFormats[0] = COLOR;
        desc.BlendState.RenderTarget[0].RenderTargetWriteMask =
            shader.info["interface"]["outputs"][0]["mask"]
                .as_u64()
                .ok_or("output mask")? as u8;
        desc.pRootSignature = ManuallyDrop::new(Some(root.clone()));
        let result = device.CreateGraphicsPipelineState(&desc);
        ManuallyDrop::drop(&mut desc.pRootSignature);
        Ok(result?)
    } else {
        let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: ManuallyDrop::new(Some(root.clone())),
            CS: bytecode(&shader.bytes),
            ..Default::default()
        };
        let result = device.CreateComputePipelineState(&desc);
        ManuallyDrop::drop(&mut desc.pRootSignature);
        Ok(result?)
    }
}

struct Shape {
    format: DXGI_FORMAT,
    stride: u32,
    texture: bool,
}

impl Shape {
    fn of(b: &D3D12_SHADER_INPUT_BIND_DESC) -> Result<Self> {
        if matches!(
            b.Type,
            D3D_SIT_CBUFFER | D3D_SIT_BYTEADDRESS | D3D_SIT_UAV_RWBYTEADDRESS
        ) {
            return Ok(Self {
                format: DXGI_FORMAT_R32_TYPELESS,
                stride: 4,
                texture: false,
            });
        }
        if !matches!(b.Type, D3D_SIT_TEXTURE | D3D_SIT_UAV_RWTYPED)
            || !matches!(
                b.Dimension,
                D3D_SRV_DIMENSION_BUFFER | D3D_SRV_DIMENSION_TEXTURE2D
            )
        {
            return Err("unsupported resource (expected raw/typed buffer or Texture2D)".into());
        }
        let channels = 1 + ((b.uFlags >> 2) & 3);
        let format = match (b.ReturnType, channels) {
            (D3D_RETURN_TYPE_FLOAT, 1) => DXGI_FORMAT_R32_FLOAT,
            (D3D_RETURN_TYPE_FLOAT, 2) => DXGI_FORMAT_R32G32_FLOAT,
            (D3D_RETURN_TYPE_FLOAT, 4) => COLOR,
            (D3D_RETURN_TYPE_UINT, 1) => DXGI_FORMAT_R32_UINT,
            (D3D_RETURN_TYPE_UINT, 2) => DXGI_FORMAT_R32G32_UINT,
            (D3D_RETURN_TYPE_UINT, 4) => DXGI_FORMAT_R32G32B32A32_UINT,
            (D3D_RETURN_TYPE_SINT, 1) => DXGI_FORMAT_R32_SINT,
            (D3D_RETURN_TYPE_SINT, 2) => DXGI_FORMAT_R32G32_SINT,
            (D3D_RETURN_TYPE_SINT, 4) => DXGI_FORMAT_R32G32B32A32_SINT,
            _ => return Err("unsupported view format".into()),
        };
        Ok(Self {
            format,
            stride: channels * 4,
            texture: b.Dimension == D3D_SRV_DIMENSION_TEXTURE2D,
        })
    }

    fn size(&self) -> u32 {
        if self.texture {
            SIDE * SIDE * self.stride
        } else {
            BUFFER
        }
    }

    unsafe fn allocate(
        &self,
        device: &ID3D12Device,
        heap: D3D12_HEAP_TYPE,
        flags: D3D12_RESOURCE_FLAGS,
    ) -> Result<ID3D12Resource> {
        let tex = self.texture && heap == D3D12_HEAP_TYPE_DEFAULT;
        let desc = D3D12_RESOURCE_DESC {
            Dimension: if tex {
                D3D12_RESOURCE_DIMENSION_TEXTURE2D
            } else {
                D3D12_RESOURCE_DIMENSION_BUFFER
            },
            Width: if tex { SIDE } else { self.size() } as u64,
            Height: if tex { SIDE } else { 1 },
            Format: if tex {
                self.format
            } else {
                DXGI_FORMAT_UNKNOWN
            },
            Layout: if tex {
                D3D12_TEXTURE_LAYOUT_UNKNOWN
            } else {
                D3D12_TEXTURE_LAYOUT_ROW_MAJOR
            },
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Flags: flags,
            ..Default::default()
        };
        let state = if heap == D3D12_HEAP_TYPE_UPLOAD {
            D3D12_RESOURCE_STATE_GENERIC_READ
        } else {
            D3D12_RESOURCE_STATE_COPY_DEST
        };
        let mut res = None;
        device.CreateCommittedResource(
            &D3D12_HEAP_PROPERTIES {
                Type: heap,
                ..Default::default()
            },
            D3D12_HEAP_FLAG_NONE,
            &desc,
            state,
            None,
            &mut res,
        )?;
        res.ok_or_else(|| "WARP resource unavailable".into())
    }

    unsafe fn copy(
        &self,
        list: &ID3D12GraphicsCommandList,
        gpu: &ID3D12Resource,
        cpu: &ID3D12Resource,
        upload: bool,
    ) {
        if !self.texture {
            if upload {
                list.CopyResource(gpu, cpu)
            } else {
                list.CopyResource(cpu, gpu)
            }
            return;
        }
        let mut texture = D3D12_TEXTURE_COPY_LOCATION {
            pResource: ManuallyDrop::new(Some(gpu.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            ..Default::default()
        };
        let mut buffer = D3D12_TEXTURE_COPY_LOCATION {
            pResource: ManuallyDrop::new(Some(cpu.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: 0,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                        Format: self.format,
                        Width: SIDE,
                        Height: SIDE,
                        Depth: 1,
                        RowPitch: SIDE * self.stride,
                    },
                },
            },
        };
        let (dst, src) = if upload {
            (&texture, &buffer)
        } else {
            (&buffer, &texture)
        };
        list.CopyTextureRegion(dst, 0, 0, 0, src, None);
        ManuallyDrop::drop(&mut texture.pResource);
        ManuallyDrop::drop(&mut buffer.pResource);
    }

    unsafe fn bind(
        &self,
        d: &ID3D12Device,
        gpu: &ID3D12Resource,
        at: D3D12_CPU_DESCRIPTOR_HANDLE,
        kind: &str,
    ) {
        let raw = self.format == DXGI_FORMAT_R32_TYPELESS;
        let count = BUFFER / self.stride;
        match kind {
            "CBV" => d.CreateConstantBufferView(
                Some(&D3D12_CONSTANT_BUFFER_VIEW_DESC {
                    BufferLocation: gpu.GetGPUVirtualAddress(),
                    SizeInBytes: BUFFER,
                }),
                at,
            ),
            "UAV" => {
                let view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: self.format,
                    ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                    Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_UAV {
                            NumElements: count,
                            Flags: if raw {
                                D3D12_BUFFER_UAV_FLAG_RAW
                            } else {
                                D3D12_BUFFER_UAV_FLAG_NONE
                            },
                            ..Default::default()
                        },
                    },
                };
                d.CreateUnorderedAccessView(
                    gpu,
                    None,
                    if self.texture { None } else { Some(&view) },
                    at,
                );
            }
            _ => {
                let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: self.format,
                    ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_SRV {
                            NumElements: count,
                            Flags: if raw {
                                D3D12_BUFFER_SRV_FLAG_RAW
                            } else {
                                D3D12_BUFFER_SRV_FLAG_NONE
                            },
                            ..Default::default()
                        },
                    },
                };
                d.CreateShaderResourceView(gpu, if self.texture { None } else { Some(&view) }, at);
            }
        }
    }
}

unsafe fn transition(
    list: &ID3D12GraphicsCommandList,
    res: &ID3D12Resource,
    before: D3D12_RESOURCE_STATES,
    after: D3D12_RESOURCE_STATES,
) {
    let mut barrier = D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                pResource: ManuallyDrop::new(Some(res.clone())),
                Subresource: 0,
                StateBefore: before,
                StateAfter: after,
            }),
        },
        ..Default::default()
    };
    list.ResourceBarrier(slice::from_ref(&barrier));
    ManuallyDrop::drop(&mut (*barrier.Anonymous.Transition).pResource);
}
struct Output {
    shape: Shape,
    resource: ID3D12Resource,
    initial: Vec<u32>,
    state: D3D12_RESOURCE_STATES,
}

struct Fixture {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    root: ID3D12RootSignature,
    views: Vec<D3D12_SHADER_INPUT_BIND_DESC>,
    pixel: bool,
}

// Two reproducible patterns. Small integral constants keep most indices bounded.
// Distinct UAV sentinels expose partial stores and wholly untouched outputs.
fn pattern(kind: &str, slot: u32, trial: u32, size: u32) -> Vec<u32> {
    (0..size / 4)
        .map(|i| {
            let n = (i * 13 + slot * 17 + trial * 31) % 127;
            match kind {
                "CBV" => {
                    if trial == 0 {
                        0
                    } else {
                        1 + n % 8
                    }
                }
                "UAV" | "RTV" => (-4.0 - trial as f32 - slot as f32).to_bits(),
                _ if trial == 1 && i % 7 == 0 => 1_000_001f32.to_bits(),
                _ if trial == 1 && i % 3 == 0 => (-(n as f32) / 32.0).to_bits(),
                _ => ((n + 1) as f32 / 128.0).to_bits(),
            }
        })
        .collect()
}

impl Fixture {
    unsafe fn execute(&self, pso: &ID3D12PipelineState, trial: u32) -> Result<(Vec<u32>, usize)> {
        let d = &self.device;
        let alloc: ID3D12CommandAllocator =
            d.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
        let list: ID3D12GraphicsCommandList =
            d.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, pso)?;
        let heap_kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let heap: ID3D12DescriptorHeap = d.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
            Type: heap_kind,
            NumDescriptors: self.views.len().max(1) as u32,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            ..Default::default()
        })?;
        let mut live = vec![];
        let mut outputs = vec![];
        let mut at = heap.GetCPUDescriptorHandleForHeapStart();
        for (i, b) in self.views.iter().enumerate() {
            let kind = class(b.Type);
            let shape = Shape::of(b)?;
            let initial = pattern(kind, i as u32, trial, shape.size());
            let upload = shape.allocate(d, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_FLAG_NONE)?;
            let mut ptr = ptr::null_mut();
            upload.Map(0, None, Some(&mut ptr))?;
            ptr::copy_nonoverlapping(initial.as_ptr(), ptr.cast(), initial.len());
            upload.Unmap(0, None);
            let flags = if kind == "UAV" {
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
            } else {
                D3D12_RESOURCE_FLAG_NONE
            };
            let gpu = shape.allocate(d, D3D12_HEAP_TYPE_DEFAULT, flags)?;
            shape.copy(&list, &gpu, &upload, true);
            let state = match kind {
                "UAV" => D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                "CBV" => D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER,
                _ => {
                    D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE
                        | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE
                }
            };
            transition(&list, &gpu, D3D12_RESOURCE_STATE_COPY_DEST, state);
            shape.bind(d, &gpu, at, kind);
            at.ptr += d.GetDescriptorHandleIncrementSize(heap_kind) as usize;
            live.push(upload);
            if kind == "UAV" {
                outputs.push(Output {
                    shape,
                    resource: gpu,
                    initial,
                    state,
                });
            } else {
                live.push(gpu);
            }
        }
        list.SetDescriptorHeaps(&[Some(heap.clone())]);
        let base = heap.GetGPUDescriptorHandleForHeapStart();
        let rtv: ID3D12DescriptorHeap;
        if self.pixel {
            list.SetGraphicsRootSignature(&self.root);
            if !self.views.is_empty() {
                list.SetGraphicsRootDescriptorTable(0, base);
            }
            let shape = Shape {
                texture: true,
                format: COLOR,
                stride: 16,
            };
            let resource = shape.allocate(
                d,
                D3D12_HEAP_TYPE_DEFAULT,
                D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            )?;
            let state = D3D12_RESOURCE_STATE_RENDER_TARGET;
            transition(&list, &resource, D3D12_RESOURCE_STATE_COPY_DEST, state);
            rtv = d.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                NumDescriptors: 1,
                ..Default::default()
            })?;
            let handle = rtv.GetCPUDescriptorHandleForHeapStart();
            d.CreateRenderTargetView(&resource, None, handle);
            let initial = pattern("RTV", 0, trial, shape.size());
            list.ClearRenderTargetView(handle, &[f32::from_bits(initial[0]); 4], None);
            list.OMSetRenderTargets(1, Some(&handle), false, None);
            list.RSSetViewports(&[D3D12_VIEWPORT {
                Width: SIDE as f32,
                Height: SIDE as f32,
                MaxDepth: 1.,
                ..Default::default()
            }]);
            list.RSSetScissorRects(&[RECT {
                left: 0,
                top: 0,
                right: SIDE as i32,
                bottom: SIDE as i32,
            }]);
            list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            list.DrawInstanced(3, 1, 0, 0);
            outputs.push(Output {
                shape,
                resource,
                initial,
                state,
            });
        } else {
            if outputs.is_empty() {
                return Err("compute shader has no observable UAV".into());
            }
            list.SetComputeRootSignature(&self.root);
            if !self.views.is_empty() {
                list.SetComputeRootDescriptorTable(0, base);
            }
            list.Dispatch(2, 2, 1);
        }
        let mut reads = vec![];
        for o in &outputs {
            transition(
                &list,
                &o.resource,
                o.state,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            );
            let read = o
                .shape
                .allocate(d, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_FLAG_NONE)?;
            o.shape.copy(&list, &o.resource, &read, false);
            reads.push(read);
        }
        list.Close()?;
        let fence: ID3D12Fence = d.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        self.queue.ExecuteCommandLists(&[Some(list.cast()?)]);
        self.queue.Signal(&fence, 1)?;
        let start = Instant::now();
        while fence.GetCompletedValue() < 1 {
            if start.elapsed() > Duration::from_secs(10) {
                return Err("WARP fence timeout".into());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        d.GetDeviceRemovedReason()?;
        let mut data = vec![];
        let mut changed = 0;
        for (read, o) in reads.iter().zip(&outputs) {
            let mut ptr = ptr::null_mut();
            read.Map(0, None, Some(&mut ptr))?;
            let words = slice::from_raw_parts(ptr.cast::<u32>(), o.initial.len());
            changed += words.iter().zip(&o.initial).filter(|(a, b)| a != b).count();
            data.extend_from_slice(words);
            read.Unmap(0, None);
        }
        Ok((data, changed))
    }
}

pub(super) unsafe fn compare(a: &Shader, b: &Shader, vs: &Path) -> Result<Value> {
    let iface = &a.info["interface"];
    if iface["direct_heap_flags"] != 0 {
        return Err("direct heap indexing requires an application descriptor fixture".into());
    }
    let vertex = match iface["stage"].as_u64() {
        Some(5) => None,
        Some(0) => {
            let out = iface["outputs"]
                .as_array()
                .ok_or("missing output signature")?;
            if out.len() != 1
                || out[0]["semantic"] != "SV_TARGET"
                || out[0]["index"] != 0
                || out[0]["component"] != 3
            {
                return Err("pixel fixture requires one float SV_Target0".into());
            }
            for p in iface["inputs"]
                .as_array()
                .ok_or("missing input signature")?
            {
                let valid = match p["semantic"].as_str() {
                    Some("SV_POSITION") => p["register"] == 0,
                    Some("TEXCOORD") => p["register"] == 1,
                    _ => false,
                };
                if !valid || p["index"] != 0 || p["component"] != 3 {
                    return Err("pixel input outside fixture".into());
                }
            }
            Some(fs::read(vs)?)
        }
        _ => return Err("WARP requires a compute or pixel pair".into()),
    };
    let device = device()?;
    let (root, views) = root(&device, a)?;
    let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default())?;
    let left = pipeline(&device, &root, a, vertex.as_deref())?;
    let right = pipeline(&device, &root, b, vertex.as_deref())?;
    let fixture = Fixture {
        device,
        queue,
        root,
        views,
        pixel: vertex.is_some(),
    };
    let mut trials = vec![];
    for trial in 0..2 {
        let (x, written) = fixture.execute(&left, trial)?;
        let (y, other) = fixture.execute(&right, trial)?;
        let mut mismatches = 0;
        let mut first = None;
        for (i, (u, v)) in x.iter().zip(&y).enumerate() {
            if u != v {
                mismatches += 1;
                first.get_or_insert_with(||json!({"word":i,"baseline":format!("{u:08x}"),"candidate":format!("{v:08x}")}));
            }
        }
        trials.push(
            json!({"words":x.len(),"baseline_changed":written,"candidate_changed":other,
            "mismatches":mismatches,"first":first}),
        );
    }
    Ok(json!(trials))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_are_distinct_and_repeatable() {
        let a = pattern("SRV", 0, 0, BUFFER);
        assert_eq!(a.len() * 4, BUFFER as usize);
        assert_eq!(a, pattern("SRV", 0, 0, BUFFER));
        assert_ne!(a, pattern("SRV", 1, 0, BUFFER));
        assert_ne!(a, pattern("SRV", 0, 1, BUFFER));
        assert_ne!(a, pattern("UAV", 0, 0, BUFFER));
    }

    #[test]
    fn typed_textures_have_aligned_rows_and_bounded_sizes() -> Result<()> {
        for channels in [1, 2, 4] {
            let desc = D3D12_SHADER_INPUT_BIND_DESC {
                Type: D3D_SIT_TEXTURE,
                Dimension: D3D_SRV_DIMENSION_TEXTURE2D,
                ReturnType: D3D_RETURN_TYPE_FLOAT,
                uFlags: (channels - 1) << 2,
                ..Default::default()
            };
            let shape = Shape::of(&desc)?;
            assert_eq!(shape.size(), SIDE * SIDE * channels * 4);
            assert_eq!(SIDE * shape.stride % D3D12_TEXTURE_DATA_PITCH_ALIGNMENT, 0);
        }
        Ok(())
    }

    #[test]
    fn unsupported_views_are_rejected() {
        for ty in [
            D3D_SIT_RTACCELERATIONSTRUCTURE,
            D3D_SIT_UAV_RWSTRUCTURED_WITH_COUNTER,
            D3D_SIT_TEXTURE,
        ] {
            let desc = D3D12_SHADER_INPUT_BIND_DESC {
                Type: ty,
                Dimension: D3D_SRV_DIMENSION_TEXTURE3D,
                ..Default::default()
            };
            assert!(Shape::of(&desc).is_err());
        }
    }
}
