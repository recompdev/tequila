//! Draws with written programs on the software adapter, into the picture that
//! `raster` makes on the processor.

use crate::raster::{Picture, SIZE};
use crate::run::Memory;
use crate::warp::{Buffer, HOST, Warp};
use tequila_ssa_decompiler::clean::{Class, Clean, Scalar, Semantic, Stage};
use tequila_ssa_decompiler::write::dxil::{BindingClass, Host, Place, RootBinding, Shader};
use std::mem::{ManuallyDrop, align_of, size_of};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

const PIXELS: u32 = SIZE as u32;
/// Bytes of a row of a target of four words.
const ROW: u32 = 16 * PIXELS;

/// A pipeline description as a stream of parts, each behind its number.
struct Stream(Vec<u64>);

impl Stream {
    fn put<T>(&mut self, kind: D3D12_PIPELINE_STATE_SUBOBJECT_TYPE, part: T) {
        let at = 4usize.next_multiple_of(align_of::<T>());
        let mut bytes = vec![0u8; (at + size_of::<T>()).next_multiple_of(8)];
        bytes[..4].copy_from_slice(&kind.0.to_le_bytes());
        // SAFETY: the bytes have room for a `T` at `at`; the pointers in it are
        // the caller's to keep.
        unsafe { std::ptr::copy_nonoverlapping((&raw const part).cast(), bytes.as_mut_ptr().add(at), size_of::<T>()) };
        std::mem::forget(part);
        self.0.extend(bytes.as_chunks::<8>().0.iter().map(|b| u64::from_le_bytes(*b)));
    }
}

fn code(shader: &Shader) -> D3D12_SHADER_BYTECODE {
    D3D12_SHADER_BYTECODE { pShaderBytecode: shader.dxil.as_ptr().cast(), BytecodeLength: shader.dxil.len() }
}

/// A program and what it was written as.
pub type Written<'a> = (&'a Clean, &'a Shader);

impl Warp {
    pub fn has_mesh(&self) -> bool {
        let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS7::default();
        let size = size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS7>() as u32;
        // SAFETY: the structure this question fills.
        unsafe { self.device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS7, (&raw mut options).cast(), size) }.unwrap();
        options.MeshShaderTier != D3D12_MESH_SHADER_TIER_NOT_SUPPORTED
    }

    pub fn has_barycentrics(&self) -> bool {
        let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS3::default();
        let size = size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS3>() as u32;
        // SAFETY: the structure this question fills.
        unsafe { self.device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS3, (&raw mut options).cast(), size) }.unwrap();
        options.BarycentricsSupported.as_bool()
    }

    /// The pipeline of the programs, or what the runtime says against it.
    pub fn link(
        &self,
        front: Written,
        geometry: Option<Written>,
        pixel: Written,
    ) -> windows::core::Result<(ID3D12RootSignature, ID3D12PipelineState)> {
        let mut bindings = front.1.bindings.clone();
        bindings.extend(&pixel.1.bindings);
        bindings.sort_unstable();
        bindings.dedup();
        let root = self.root(&bindings);
        let mut formats = D3D12_RT_FORMAT_ARRAY::default();
        for a in pixel.0.interface.outputs.iter().filter(|a| a.semantic == Semantic::Target) {
            formats.RTFormats[a.index as usize] = format(a.ty.scalar);
            formats.NumRenderTargets = formats.NumRenderTargets.max(a.index + 1);
        }
        let mesh = matches!(front.0.stage, Stage::Mesh { .. });
        let front_kind = if mesh { D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_MS } else { D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_VS };
        let mut stream = Stream(vec![]);
        // SAFETY: a borrowed pointer; `root` outlives the stream.
        stream.put(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE, root.as_raw());
        stream.put(front_kind, code(front.1));
        if let Some(g) = geometry {
            stream.put(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_GS, code(g.1));
        }
        stream.put(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PS, code(pixel.1));
        let raster = D3D12_RASTERIZER_DESC {
            FillMode: D3D12_FILL_MODE_SOLID,
            CullMode: D3D12_CULL_MODE_NONE,
            DepthClipEnable: true.into(),
            ..Default::default()
        };
        stream.put(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RASTERIZER, raster);
        let depth = D3D12_DEPTH_STENCIL_DESC {
            DepthEnable: true.into(),
            DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ALL,
            DepthFunc: D3D12_COMPARISON_FUNC_LESS,
            ..Default::default()
        };
        stream.put(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL, depth);
        stream.put(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS, formats);
        stream.put(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL_FORMAT, DXGI_FORMAT_D32_FLOAT);
        stream.put(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_DESC, DXGI_SAMPLE_DESC { Count: 1, Quality: 0 });
        stream.put(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PRIMITIVE_TOPOLOGY, D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE);
        let desc = D3D12_PIPELINE_STATE_STREAM_DESC {
            SizeInBytes: 8 * stream.0.len(),
            pPipelineStateSubobjectStream: stream.0.as_mut_ptr().cast(),
        };
        let device: ID3D12Device2 = self.device.cast()?;
        // SAFETY: the stream and what it points to live through the call.
        let pipeline = unsafe { device.CreatePipelineState(&desc) }?;
        Ok((root, pipeline))
    }

    /// Draws `vertices` vertices, or one group of a mesh. The memory of both
    /// programs is behind root views alone; a geometry program between them has
    /// none.
    pub fn draw(
        &self,
        [front, pixel]: [Written; 2],
        geometry: Option<Written>,
        vertices: usize,
        clear: [f32; 4],
        memory: &mut [Memory; 2],
    ) -> Picture {
        let (root, pipeline) = self.link(front, geometry, pixel).expect("the runtime takes the pipeline");
        let mut at: Vec<(RootBinding, Buffer)> = Vec::new();
        let mut buffers = Vec::new();
        for (n, (of, _)) in [front, pixel].into_iter().enumerate() {
            for (slot, words) in memory[n].root.iter().enumerate().filter(|(_, words)| !words.is_empty()) {
                let register = HOST.root_constants(slot as u8);
                at.push((RootBinding { class: BindingClass::Constants, register }, Buffer::new(&self.device, words, 0x4000)));
            }
            for (k, (r, words)) in of.resources.iter().zip(&memory[n].buffers).enumerate() {
                let Ok(Place::Register(register)) = HOST.place(r, false) else { panic!("no root view") };
                let class = if r.class == Class::Write { BindingClass::Write } else { BindingClass::Read };
                buffers.push((n, k, at.len()));
                at.push((RootBinding { class, register }, Buffer::new(&self.device, words, 0)));
            }
        }
        let mut bindings = [front, pixel].iter().flat_map(|w| w.1.bindings.clone()).collect::<Vec<_>>();
        bindings.sort_unstable();
        bindings.dedup();
        let targets: Vec<Scalar> =
            pixel.0.interface.outputs.iter().filter(|a| a.semantic == Semantic::Target).map(|a| a.ty.scalar).collect();
        let textures: Vec<ID3D12Resource> = targets.iter().map(|&of| self.target(format(of), clear)).collect();
        let depth = self.target(DXGI_FORMAT_D32_FLOAT, clear);
        let back = Buffer::new(&self.device, &vec![0; (targets.len() + 1) * (ROW * PIXELS) as usize / 4], 0);

        // SAFETY: every object named here lives until the wait of `submit`.
        unsafe {
            let views = |kind, count| {
                let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: count, ..Default::default() };
                self.device.CreateDescriptorHeap::<ID3D12DescriptorHeap>(&desc).unwrap()
            };
            let colours = views(D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 8);
            let step = self.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV) as usize;
            let colour = |n: usize| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: colours.GetCPUDescriptorHandleForHeapStart().ptr + n * step };
            for (n, texture) in textures.iter().enumerate() {
                self.device.CreateRenderTargetView(texture, None, colour(n));
            }
            let depths = views(D3D12_DESCRIPTOR_HEAP_TYPE_DSV, 1);
            let to_depth = depths.GetCPUDescriptorHandleForHeapStart();
            self.device.CreateDepthStencilView(&depth, None, to_depth);

            let kind = D3D12_COMMAND_LIST_TYPE_DIRECT;
            let allocator: ID3D12CommandAllocator = self.device.CreateCommandAllocator(kind).unwrap();
            let list: ID3D12GraphicsCommandList6 = self.device.CreateCommandList(0, kind, &allocator, &pipeline).unwrap();
            list.SetGraphicsRootSignature(&root);
            for (n, b) in (0..).zip(&bindings) {
                let place = at.iter().find(|a| a.0 == *b).unwrap_or_else(|| panic!("{b:?} is not bound")).1.place();
                match b.class {
                    BindingClass::Constants => list.SetGraphicsRootConstantBufferView(n, place),
                    BindingClass::Read => list.SetGraphicsRootShaderResourceView(n, place),
                    BindingClass::Write => list.SetGraphicsRootUnorderedAccessView(n, place),
                }
            }
            let side = PIXELS as f32;
            list.RSSetViewports(&[D3D12_VIEWPORT { Width: side, Height: side, MaxDepth: 1.0, ..Default::default() }]);
            list.RSSetScissorRects(&[windows::Win32::Foundation::RECT { left: 0, top: 0, right: PIXELS as i32, bottom: PIXELS as i32 }]);
            let handles: Vec<_> = (0..textures.len()).map(colour).collect();
            list.OMSetRenderTargets(handles.len() as u32, Some(handles.as_ptr()), false, Some(&to_depth));
            for &handle in &handles {
                list.ClearRenderTargetView(handle, &clear, None);
            }
            list.ClearDepthStencilView(to_depth, D3D12_CLEAR_FLAG_DEPTH, 1.0, 0, None);
            if matches!(front.0.stage, Stage::Mesh { .. }) {
                list.DispatchMesh(1, 1, 1);
            } else {
                list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                list.DrawInstanced(vertices as u32, 1, 0, 0);
            }
            let sources = textures.iter().map(|t| (t, D3D12_RESOURCE_STATE_RENDER_TARGET, 16));
            for (n, (from, state, texel)) in sources.chain([(&depth, D3D12_RESOURCE_STATE_DEPTH_WRITE, 4)]).enumerate() {
                self.copy_target(&list, from, state, &back, (n as u32 * ROW * PIXELS).into(), texel);
            }
            list.Close().unwrap();
            self.submit(&list.cast().unwrap());
        }
        for (n, k, b) in buffers {
            let from = &at[b].1;
            // SAFETY: mapped memory of that many words, and the work is done.
            memory[n].buffers[k].copy_from_slice(unsafe { std::slice::from_raw_parts(from.data, from.words) });
        }
        // SAFETY: as above.
        let words = unsafe { std::slice::from_raw_parts(back.data, back.words) };
        let (colours, depths) = words.split_at(textures.len() * (ROW * PIXELS) as usize / 4);
        Picture {
            targets: colours.chunks_exact((ROW * PIXELS) as usize / 4).map(|t| t.as_chunks::<4>().0.to_vec()).collect(),
            depth: (0..SIZE * SIZE).map(|n| f32::from_bits(depths[n / SIZE * ROW as usize / 4 + n % SIZE])).collect(),
        }
    }

    fn target(&self, format: DXGI_FORMAT, clear: [f32; 4]) -> ID3D12Resource {
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let is_depth = format == DXGI_FORMAT_D32_FLOAT;
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: PIXELS.into(),
            Height: PIXELS,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: if is_depth { D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL } else { D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET },
            ..Default::default()
        };
        let state = if is_depth { D3D12_RESOURCE_STATE_DEPTH_WRITE } else { D3D12_RESOURCE_STATE_RENDER_TARGET };
        let value = if is_depth {
            D3D12_CLEAR_VALUE_0 { DepthStencil: D3D12_DEPTH_STENCIL_VALUE { Depth: 1.0, Stencil: 0 } }
        } else {
            D3D12_CLEAR_VALUE_0 { Color: clear }
        };
        let value = D3D12_CLEAR_VALUE { Format: format, Anonymous: value };
        let mut resource = None::<ID3D12Resource>;
        // SAFETY: a live device.
        unsafe {
            self.device
                .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, Some(&value), &mut resource)
                .unwrap();
        }
        resource.unwrap()
    }

    /// Copies a target to byte `offset` of `back`.
    ///
    /// # Safety
    /// All of them live until the list has run.
    unsafe fn copy_target(
        &self,
        list: &ID3D12GraphicsCommandList6,
        from: &ID3D12Resource,
        state: D3D12_RESOURCE_STATES,
        back: &Buffer,
        offset: u64,
        texel: u32,
    ) {
        let borrow = |r: &ID3D12Resource| ManuallyDrop::new(Some(r.clone()));
        let mut barrier = D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                    pResource: borrow(from),
                    Subresource: 0,
                    StateBefore: state,
                    StateAfter: D3D12_RESOURCE_STATE_COPY_SOURCE,
                }),
            },
            ..Default::default()
        };
        let footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
            Offset: offset,
            Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                // SAFETY: a live resource.
                Format: unsafe { from.GetDesc() }.Format,
                Width: PIXELS,
                Height: PIXELS,
                Depth: 1,
                RowPitch: ROW.max(texel * PIXELS),
            },
        };
        let mut to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: borrow(&back.resource),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
        };
        let mut source = D3D12_TEXTURE_COPY_LOCATION {
            pResource: borrow(from),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        // SAFETY: the caller's promise; each clone is dropped once.
        unsafe {
            list.ResourceBarrier(std::slice::from_ref(&barrier));
            list.CopyTextureRegion(&to, 0, 0, 0, &source, None);
            ManuallyDrop::drop(&mut (*barrier.Anonymous.Transition).pResource);
            ManuallyDrop::drop(&mut to.pResource);
            ManuallyDrop::drop(&mut source.pResource);
        }
    }
}

/// Targets are four words: nothing of what a program writes is rounded.
fn format(of: Scalar) -> DXGI_FORMAT {
    match of {
        Scalar::U32 | Scalar::U16 => DXGI_FORMAT_R32G32B32A32_UINT,
        Scalar::I32 | Scalar::I16 => DXGI_FORMAT_R32G32B32A32_SINT,
        _ => DXGI_FORMAT_R32G32B32A32_FLOAT,
    }
}
