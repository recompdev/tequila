//! Runs a written program on the software adapter, on the same memory as
//! `run`: the DXIL against the clean program it was made of.

#[path = "warp_textures.rs"]
mod textures;

use crate::host::Engine;
use crate::run::Memory;
use tequila_ssa_decompiler::clean::{Bound, Class, Clean, Shape};
use tequila_ssa_decompiler::write::dxil::{BindingClass, Host, Place, Register, RootBinding, Shader, Table};
use std::mem::ManuallyDrop;
use textures::{format, halves_format};
use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R32_TYPELESS, DXGI_FORMAT_R32_UINT, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory4};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::Interface;

/// A host with few views.
pub const HOST: Engine = Engine { last_view: 127, starts_on_16: true, whole_tables: true, samplers: Vec::new(), points: VIEWS };
const VIEWS: u32 = 256;
/// A constant view may be read this far.
const CONSTANT_WORDS: usize = 0x4000;
/// A dispatch that takes longer hangs.
const MILLISECONDS: u32 = 20_000;

/// Memory the processor and the program both use where it lies.
pub struct Buffer {
    pub resource: ID3D12Resource,
    pub data: *mut u32,
    pub words: usize,
}

impl Buffer {
    pub fn new(device: &ID3D12Device, words: &[u32], room: usize) -> Self {
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_CUSTOM,
            CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
            MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
            ..Default::default()
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: 4 * room.max(words.len()).max(1) as u64,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let (state, mut resource, mut data) = (D3D12_RESOURCE_STATE_COMMON, None::<ID3D12Resource>, std::ptr::null_mut());
        // SAFETY: a plain buffer, mapped as long as it lives.
        unsafe {
            device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut resource).unwrap();
            let resource = resource.unwrap();
            resource.Map(0, None, Some(&mut data)).unwrap();
            std::ptr::copy_nonoverlapping(words.as_ptr(), data.cast(), words.len());
            Buffer { resource, data: data.cast(), words: words.len() }
        }
    }

    pub fn place(&self) -> u64 {
        // SAFETY: a live buffer.
        unsafe { self.resource.GetGPUVirtualAddress() }
    }
}

/// Windows' software adapter, and never a card.
fn software_device() -> ID3D12Device {
    // SAFETY: plain calls that create objects, with valid places for the answers.
    unsafe {
        let dxgi: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).expect("a DXGI factory");
        let adapter: IDXGIAdapter1 = dxgi.EnumWarpAdapter().expect("the WARP adapter");
        let flags = adapter.GetDesc1().expect("the adapter's description").Flags;
        assert!(flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0, "DXGI gave a card for WARP");
        let mut device = None;
        D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut device).expect("a test device");
        device.expect("a test device")
    }
}

pub struct Warp {
    pub device: ID3D12Device,
    queue: ID3D12CommandQueue,
    /// Where the structure is that every scene of a program stands for.
    pub scene: Option<u64>,
    /// Buffers of the heap that no resource of the program is, by slot: as
    /// bytes, or as single whole numbers.
    pub others: Vec<(u32, bool, Vec<u32>)>,
    /// The slots of the points that the host alone knows.
    pub points: [u32; 2],
}

impl Warp {
    pub fn new() -> Self {
        Self::on(software_device())
    }

    pub fn on(device: ID3D12Device) -> Self {
        let desc = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() };
        // SAFETY: a live device.
        let queue = unsafe { device.CreateCommandQueue(&desc) }.unwrap();
        Warp { device, queue, scene: None, others: Vec::new(), points: [0; 2] }
    }

    /// Runs `shader`, which [`HOST`] made of `p`, and leaves its buffers in
    /// `memory`.
    pub fn run(&self, p: &Clean, shader: &Shader, groups: [u32; 3], memory: &mut Memory) {
        let new = |words: &[u32], room| Buffer::new(&self.device, words, room);
        let heap = self.heap();
        let host = HOST.with_samplers(p);
        let samplers = self.sampler_heap(p, &host.samplers);
        let mut at: Vec<(RootBinding, Buffer)> = Vec::new();
        let constants = |register| RootBinding { class: BindingClass::Constants, register };
        for (slot, words) in memory.root.iter().enumerate() {
            at.push((constants(host.root_constants(slot as u8)), new(words, CONSTANT_WORDS)));
        }
        let mut buffers = Vec::new();
        let mut pictures = Vec::new();
        let mut others = Vec::new();
        // The word of each slot, and behind them the host's own.
        let mut slots = vec![0; VIEWS as usize];
        slots.extend(self.points);
        for (n, (r, words)) in p.resources.iter().zip(&memory.buffers).enumerate() {
            let class = match r.class {
                _ if matches!(r.bound, Bound::Held(_)) => continue,
                Class::Constants => BindingClass::Constants,
                Class::Read => BindingClass::Read,
                Class::Write => BindingClass::Write,
                Class::Sampler => continue,
            };
            let place = host.place(r, false).unwrap();
            // A view of the heap itself has the number of its resource.
            let entry = |entry| if r.bound == Bound::Heap { n as u32 } else { entry };
            let mut word = |table: Option<Table>| {
                if let Some(table) = table {
                    at.push((constants(table.word), new(&[0], CONSTANT_WORDS)));
                }
            };
            if let Some((_, t)) = memory.textures.iter().find(|t| t.0 == n) {
                let Place::Slot(slot) = place else { panic!("a texture of a register") };
                word(slot.table);
                let picture = self.picture(r, t);
                self.picture_view(&heap, entry(slot.entry), r.class, &picture, t);
                pictures.push(picture);
                continue;
            }
            if r.shape == Shape::Scene {
                let Place::Slot(slot) = place else { panic!("a scene of a register") };
                word(slot.table);
                self.scene_view(&heap, entry(slot.entry), self.scene.expect("a scene"));
                if let Some(scene) = slot.scene {
                    slots[entry(slot.entry) as usize] = scene.word;
                }
                continue;
            }
            let buffer = new(words, if class == BindingClass::Constants { CONSTANT_WORDS } else { 0 });
            buffers.push((n, Buffer { resource: buffer.resource.clone(), ..buffer }));
            match place {
                Place::Register(register) => at.push((RootBinding { class, register }, buffer)),
                // The host of the tool has the heap alone for its tables.
                Place::Entry { .. } => panic!("a table of registers"),
                Place::Slot(slot) => {
                    word(slot.table);
                    if r.shape == Shape::Texels {
                        let halves = memory.halves.contains(&n);
                        let format = if halves { halves_format(r.channels) } else { format(memory.whole.contains(&n), r.channels.into()) };
                        let count = words.len() * if halves { 2 } else { 1 } / usize::from(r.channels);
                        self.typed_view(&heap, entry(slot.entry), r.class, format, count as u32, &buffer);
                        continue;
                    }
                    if memory.whole.contains(&n) {
                        // One the title made as a buffer of texels. That it starts
                        // further on is said to a raw access alone.
                        let slot = entry(slot.entry);
                        self.typed_view(&heap, slot, r.class, DXGI_FORMAT_R32_UINT, words.len() as u32, &buffer);
                        slots[slot as usize] = 1 << 31 | 8 << 26 | 4;
                        continue;
                    }
                    self.view(&heap, entry(slot.entry), class, &buffer);
                }
            }
        }
        for (slot, numbers, words) in &self.others {
            let buffer = new(words, 0);
            if *numbers {
                self.numbers_view(&heap, *slot, &buffer);
            } else {
                self.view(&heap, *slot, BindingClass::Read, &buffer);
            }
            others.push(buffer);
        }
        let register = HOST.hit_points().expect("the slots' words").words;
        at.push((RootBinding { class: BindingClass::Read, register }, new(&slots, 0)));
        let bound = |b: &RootBinding| at.iter().find(|(a, _)| a == b).unwrap_or_else(|| panic!("{b:?} is not bound"));
        let places: Vec<(BindingClass, u64)> = shader.bindings.iter().map(|b| (b.class, bound(b).1.place())).collect();
        self.dispatch(shader, [&heap, &samplers], &places, groups);
        for (n, buffer) in &buffers {
            // SAFETY: mapped memory of that many words, and the work is done.
            memory.buffers[*n].copy_from_slice(unsafe { std::slice::from_raw_parts(buffer.data, buffer.words) });
        }
        for (picture, (_, t)) in pictures.iter().zip(&mut memory.textures) {
            self.read(picture, t);
        }
    }

    fn scene_view(&self, heap: &ID3D12DescriptorHeap, slot: u32, scene: u64) {
        let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
            ViewDimension: D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                RaytracingAccelerationStructure: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_SRV { Location: scene },
            },
            ..Default::default()
        };
        // SAFETY: a live structure.
        unsafe { self.device.CreateShaderResourceView(None, Some(&desc), self.slot(heap, slot)) };
    }

    fn numbers_view(&self, heap: &ID3D12DescriptorHeap, slot: u32, buffer: &Buffer) {
        let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R32_UINT,
            ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_SRV { NumElements: buffer.words as u32, ..Default::default() },
            },
        };
        let at = self.slot(heap, slot);
        // SAFETY: the view is inside the buffer.
        unsafe { self.device.CreateShaderResourceView(&buffer.resource, Some(&desc), at) };
    }

    /// Views that are all null.
    fn heap(&self) -> ID3D12DescriptorHeap {
        let desc = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            NumDescriptors: VIEWS,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            ..Default::default()
        };
        // SAFETY: a live device.
        let heap = unsafe { self.device.CreateDescriptorHeap(&desc) }.unwrap();
        for slot in 0..VIEWS {
            self.read_view(&heap, slot, None);
        }
        heap
    }

    fn slot(&self, heap: &ID3D12DescriptorHeap, slot: u32) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        // SAFETY: a live device and heap.
        let (start, step) = unsafe {
            let step = self.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
            (heap.GetCPUDescriptorHandleForHeapStart(), step)
        };
        assert!(slot < VIEWS);
        D3D12_CPU_DESCRIPTOR_HANDLE { ptr: start.ptr + (slot * step) as usize }
    }

    fn read_view(&self, heap: &ID3D12DescriptorHeap, slot: u32, buffer: Option<&Buffer>) {
        let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_SRV {
                    NumElements: buffer.map_or(1, |b| b.words as u32),
                    Flags: D3D12_BUFFER_SRV_FLAG_RAW,
                    ..Default::default()
                },
            },
        };
        let at = self.slot(heap, slot);
        // SAFETY: the view is inside the buffer, or null.
        unsafe { self.device.CreateShaderResourceView(buffer.map(|b| &b.resource), Some(&desc), at) };
    }

    fn view(&self, heap: &ID3D12DescriptorHeap, slot: u32, class: BindingClass, buffer: &Buffer) {
        match class {
            BindingClass::Read => self.read_view(heap, slot, Some(buffer)),
            BindingClass::Write => {
                let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_TYPELESS,
                    ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                    Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_UAV {
                            NumElements: buffer.words as u32,
                            Flags: D3D12_BUFFER_UAV_FLAG_RAW,
                            ..Default::default()
                        },
                    },
                };
                let at = self.slot(heap, slot);
                // SAFETY: the view is inside the buffer.
                unsafe { self.device.CreateUnorderedAccessView(&buffer.resource, None, Some(&desc), at) };
            }
            BindingClass::Constants => panic!("a constant view of the heap"),
        }
    }

    pub fn root(&self, bindings: &[RootBinding]) -> ID3D12RootSignature {
        let parameters: Vec<D3D12_ROOT_PARAMETER> = bindings
            .iter()
            .map(|b| {
                let Register { space, index } = b.register;
                D3D12_ROOT_PARAMETER {
                    ParameterType: match b.class {
                        BindingClass::Constants => D3D12_ROOT_PARAMETER_TYPE_CBV,
                        BindingClass::Read => D3D12_ROOT_PARAMETER_TYPE_SRV,
                        BindingClass::Write => D3D12_ROOT_PARAMETER_TYPE_UAV,
                    },
                    Anonymous: D3D12_ROOT_PARAMETER_0 {
                        Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: index, RegisterSpace: space },
                    },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
                }
            })
            .collect();
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: parameters.len() as u32,
            pParameters: parameters.as_ptr(),
            Flags: D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED
                | D3D12_ROOT_SIGNATURE_FLAG_SAMPLER_HEAP_DIRECTLY_INDEXED,
            ..Default::default()
        };
        let mut blob = None;
        // SAFETY: the parameters live through the call, the blob through the next.
        unsafe {
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
            let blob = blob.unwrap();
            let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize());
            self.device.CreateRootSignature(0, bytes).unwrap()
        }
    }

    fn dispatch(&self, shader: &Shader, heaps: [&ID3D12DescriptorHeap; 2], places: &[(BindingClass, u64)], groups: [u32; 3]) {
        let root = self.root(&shader.bindings);
        let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: ManuallyDrop::new(Some(root.clone())),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: shader.dxil.as_ptr().cast(), BytecodeLength: shader.dxil.len() },
            ..Default::default()
        };
        // SAFETY: every object named here lives until the work is done.
        unsafe {
            let pipeline: ID3D12PipelineState =
                self.device.CreateComputePipelineState(&desc).expect("the runtime takes the program");
            ManuallyDrop::drop(&mut desc.pRootSignature);
            self.work(|list| {
            list.SetPipelineState(&pipeline);
            list.SetDescriptorHeaps(&heaps.map(|heap| Some(heap.clone())));
            list.SetComputeRootSignature(&root);
            for (n, &(class, place)) in (0..).zip(places) {
                match class {
                    BindingClass::Constants => list.SetComputeRootConstantBufferView(n, place),
                    BindingClass::Read => list.SetComputeRootShaderResourceView(n, place),
                    BindingClass::Write => list.SetComputeRootUnorderedAccessView(n, place),
                }
            }
            list.Dispatch(groups[0], groups[1], groups[2]);
            });
        }
    }

    /// Runs what `record` puts in a list, and waits for it.
    pub fn work(&self, record: impl FnOnce(&ID3D12GraphicsCommandList)) {
        let kind = D3D12_COMMAND_LIST_TYPE_DIRECT;
        // SAFETY: every object named here lives until the wait at the end.
        unsafe {
            let allocator: ID3D12CommandAllocator = self.device.CreateCommandAllocator(kind).unwrap();
            let list: ID3D12GraphicsCommandList = self.device.CreateCommandList(0, kind, &allocator, None).unwrap();
            record(&list);
            list.Close().unwrap();
            self.submit(&list.cast().unwrap());
        }
    }

    /// Runs a closed list and waits for its end.
    pub fn submit(&self, list: &ID3D12CommandList) {
        // SAFETY: live objects, and the event is waited for.
        unsafe {
            self.queue.ExecuteCommandLists(&[Some(list.clone())]);
            let fence: ID3D12Fence = self.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            self.queue.Signal(&fence, 1).unwrap();
            let event = CreateEventW(None, false, false, None).unwrap();
            fence.SetEventOnCompletion(1, event).unwrap();
            assert_eq!(WaitForSingleObject(event, MILLISECONDS).0, 0, "the work does not end");
            self.device.GetDeviceRemovedReason().expect("the device after the dispatch");
        }
    }
}
