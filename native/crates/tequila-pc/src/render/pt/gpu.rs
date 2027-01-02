// Adapted from larp-more-better v0.9.0, GPL-3.0-or-later
//! Compute programs share Native's shader-visible heap and submission lifetime.
use super::{
    Lane,
    camera::{self, Frame},
    live_shaders, probe_timing, reservoir, reuse, scene, slot_table,
};
use crate::render::{
    passes::{self, Is, Seen, turn, turn_batch},
    recorder::Renderer,
    views::{Mapped, Views},
};
use std::{
    mem::ManuallyDrop,
    sync::{Arc, Mutex},
    time::Instant,
};
use windows::Win32::Graphics::{Direct3D12::*, Dxgi::Common::*};
#[cfg(test)]
mod steady_tests;
const PASSES: usize = 4;
pub(super) const SHADERS: [(&str, &[u8]); PASSES] = [
    ("sun shadow", include_bytes!("../../../shaders/pt/pt_sun_shadow.dxil")),
    (
        "indirect contact",
        include_bytes!("../../../shaders/pt/pt_contact_ao.dxil"),
    ),
    ("guide fill", include_bytes!("../../../shaders/pt/pt_guide_fill.dxil")),
    (
        "indirect bounce",
        include_bytes!("../../../shaders/pt/pt_gi_bounce.dxil"),
    ),
];

pub(super) const STANDALONE_SHADER: &[u8] = include_bytes!("../../../shaders/pt/pt_standalone_ao.dxil");
pub(super) const AO_TRACE_SHADER: (&str, &[u8]) = (
    "half-res ao trace",
    include_bytes!("../../../shaders/pt/pt_ao_trace.dxil"),
);
pub(super) const AO_APPLY_SHADER: (&str, &[u8]) = (
    "half-res ao apply",
    include_bytes!("../../../shaders/pt/pt_ao_apply.dxil"),
);
const AO_EXT_BYTE_OFFSET: u64 = 48 * 4;
pub(super) const HIT_PROBE_SHADER: (&str, &[u8]) =
    ("hit probe", include_bytes!("../../../shaders/pt/pt_hit_probe.dxil"));

pub(super) const REAL_BOUNCE_SHADER: (&str, &[u8]) = (
    "indirect real bounce",
    include_bytes!("../../../shaders/pt/pt_gi_real_bounce.dxil"),
);

pub(super) const PROBE_STEP1_SHADER: (&str, &[u8]) = (
    "screen probe step1",
    include_bytes!("../../../shaders/pt/pt_probe_step1.dxil"),
);

pub(super) const LIVE_SHADERS: [(&str, &[u8]); 10] = [
    ("pt_sun_shadow", SHADERS[0].1),
    ("pt_contact_ao", SHADERS[1].1),
    ("pt_guide_fill", SHADERS[2].1),
    ("pt_gi_bounce", SHADERS[3].1),
    ("pt_standalone_ao", STANDALONE_SHADER),
    ("pt_ao_trace", AO_TRACE_SHADER.1),
    ("pt_ao_apply", AO_APPLY_SHADER.1),
    ("pt_hit_probe", HIT_PROBE_SHADER.1),
    ("pt_gi_real_bounce", REAL_BOUNCE_SHADER.1),
    ("pt_probe_step1", PROBE_STEP1_SHADER.1),
];

impl Lane {
    pub(super) fn format(self) -> DXGI_FORMAT {
        match self {
            Self::Sun => DXGI_FORMAT_R8_UNORM,
            Self::Indirect => DXGI_FORMAT_R16G16B16A16_FLOAT,
            Self::Guide => DXGI_FORMAT_R16_FLOAT,
        }
    }
}

static SUPPORTED_DEV: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static SUPPORTED_RES: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub(super) fn supported(device: &ID3D12Device) -> Result<(), &'static str> {
    let dev_key = windows::core::Interface::as_raw(device) as usize;
    if dev_key != 0 && SUPPORTED_DEV.load(std::sync::atomic::Ordering::Acquire) == dev_key {
        return match SUPPORTED_RES.load(std::sync::atomic::Ordering::Acquire) {
            1 => Ok(()),
            2 => Err("the device has no ray tracing tier 1.1"),
            3 => Err("the device has no shader model 6.6"),
            _ => Ok(()),
        };
    }
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
    let mut model = D3D12_FEATURE_DATA_SHADER_MODEL {
        HighestShaderModel: D3D_SHADER_MODEL_6_6,
    };
    let (options_known, model_known) = unsafe {
        (
            device.CheckFeatureSupport(
                D3D12_FEATURE_D3D12_OPTIONS5,
                (&raw mut options).cast(),
                size_of_val(&options) as u32,
            ),
            device.CheckFeatureSupport(
                D3D12_FEATURE_SHADER_MODEL,
                (&raw mut model).cast(),
                size_of_val(&model) as u32,
            ),
        )
    };
    let (code, res) = if options_known.is_err() || options.RaytracingTier.0 < D3D12_RAYTRACING_TIER_1_1.0 {
        (2u8, Err("the device has no ray tracing tier 1.1"))
    } else if model_known.is_err() || model.HighestShaderModel.0 < D3D_SHADER_MODEL_6_6.0 {
        (3u8, Err("the device has no shader model 6.6"))
    } else {
        (1u8, Ok(()))
    };
    if dev_key != 0 {
        SUPPORTED_RES.store(code, std::sync::atomic::Ordering::Release);
        SUPPORTED_DEV.store(dev_key, std::sync::atomic::Ordering::Release);
    }
    res
}

pub(super) struct Pass {
    pub(super) root: ID3D12RootSignature,
    pub(super) pso: ID3D12PipelineState,
}

pub(super) fn make_pass(device: &ID3D12Device, code: &[u8]) -> windows::core::Result<Pass> {
    let root: ID3D12RootSignature = unsafe { device.CreateRootSignature(0, code)? };
    make_pass_on(device, &root, code)
}

pub(super) fn make_pass_on(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    code: &[u8],
) -> windows::core::Result<Pass> {
    let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        pRootSignature: ManuallyDrop::new(Some(root.clone())),
        CS: D3D12_SHADER_BYTECODE {
            pShaderBytecode: code.as_ptr().cast(),
            BytecodeLength: code.len(),
        },
        ..Default::default()
    };
    let pso = unsafe { device.CreateComputePipelineState(&desc) };
    unsafe { ManuallyDrop::drop(&mut desc.pRootSignature) };
    Ok(Pass {
        root: root.clone(),
        pso: pso?,
    })
}

pub(super) fn depth_view(format: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    match format {
        DXGI_FORMAT_R32G8X24_TYPELESS | DXGI_FORMAT_D32_FLOAT_S8X24_UINT => Some(DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS),
        DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_D32_FLOAT | DXGI_FORMAT_R32_FLOAT => Some(DXGI_FORMAT_R32_FLOAT),
        DXGI_FORMAT_R24G8_TYPELESS | DXGI_FORMAT_D24_UNORM_S8_UINT => Some(DXGI_FORMAT_R24_UNORM_X8_TYPELESS),
        DXGI_FORMAT_R16_TYPELESS | DXGI_FORMAT_D16_UNORM | DXGI_FORMAT_R16_UNORM => Some(DXGI_FORMAT_R16_UNORM),
        _ => None,
    }
}

pub(super) fn guide_view(format: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    match format {
        DXGI_FORMAT_R8G8B8A8_UNORM
        | DXGI_FORMAT_R10G10B10A2_UNORM
        | DXGI_FORMAT_R11G11B10_FLOAT
        | DXGI_FORMAT_R16G16B16A16_FLOAT
        | DXGI_FORMAT_R32G32B32A32_FLOAT
        | DXGI_FORMAT_R16_FLOAT
        | DXGI_FORMAT_R32_FLOAT => Some(format),
        _ => None,
    }
}

pub(super) fn write_srv_plane(
    device: &ID3D12Device,
    resource: &ID3D12Resource,
    format: DXGI_FORMAT,
    plane_slice: u32,
    mapping: u32,
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) {
    let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: format,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: mapping,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV {
                MipLevels: 1,
                PlaneSlice: plane_slice,
                ..Default::default()
            },
        },
    };
    unsafe { device.CreateShaderResourceView(resource, Some(&desc), at) };
}

pub(super) fn write_srv(
    device: &ID3D12Device,
    resource: &ID3D12Resource,
    format: DXGI_FORMAT,
    mapping: u32,
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) {
    write_srv_plane(device, resource, format, 0, mapping, at);
}

pub(super) fn write_uav(
    device: &ID3D12Device,
    resource: &ID3D12Resource,
    format: DXGI_FORMAT,
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) {
    let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: format,
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        ..Default::default()
    };
    unsafe { device.CreateUnorderedAccessView(resource, None, Some(&desc), at) };
}

use super::{Refusal, SceneHandle, sun};
use crate::render::{files::Shows, space::Space};
type List = ID3D12GraphicsCommandList7;
pub(super) fn fits(texture: &ID3D12Resource, size: [u32; 2]) -> bool {
    let desc = unsafe { texture.GetDesc() };
    desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && desc.Width == u64::from(size[0])
        && desc.Height == size[1]
        && desc.DepthOrArraySize == 1
        && desc.SampleDesc.Count == 1
        && desc.MipLevels == 1
}

pub(super) fn uav(device: &ID3D12Device, bytes: u64) -> Result<ID3D12Resource, String> {
    reservoir::allocate_buffer(
        device,
        &reservoir::buffer_desc(bytes, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS),
        D3D12_HEAP_TYPE_DEFAULT,
        D3D12_RESOURCE_STATE_COMMON,
    )
    .map_err(|e| format!("PT UAV: {e:?}"))
}

const STATS_BYTES: u64 = 1024;
const ZERO: u64 = 1024;
const MAX_FLIGHTS: usize = 24;
pub(super) struct Slot {
    lane: Lane,
    size: [u32; 2],
    /// Made on first use. A pass that writes its output in place never needs it.
    scratch: Option<ID3D12Resource>,
    stats: ID3D12Resource,
    pub upload: Mapped,
    slots: Option<Mapped>,
    rest: slot_table::Rest,
    /// `LARP_PC_PT_CPU_OPT` as it was when this flight was made.
    cpu_opt: bool,
    lights: Option<Mapped>,
    pub keep: Vec<ID3D12Resource>,
    programs: Vec<Arc<Pass>>,
    probe: Option<Arc<Pass>>,
    timestamp: Option<probe_timing::Timestamp>,
    submitted: Option<Instant>,
    epoch: u64,
    /// `LARP_PC_PT_GPU_OPT` as it was when this flight was made.
    opt: bool,
}
impl Slot {
    fn new(device: &ID3D12Device, lane: Lane, size: [u32; 2]) -> Result<Self, String> {
        let upload = Mapped::new(device, ZERO + STATS_BYTES)?;
        unsafe {
            std::ptr::write_bytes(upload.cpu as *mut u8, 0, upload.bytes as usize);
        }
        Ok(Self {
            lane,
            size,
            scratch: None,
            stats: uav(device, STATS_BYTES)?,
            upload,
            slots: None,
            rest: Default::default(),
            cpu_opt: super::cpu_opt_enabled(),
            lights: None,
            keep: Vec::new(),
            programs: Vec::new(),
            probe: None,
            timestamp: probe_timing::Timestamp::new(device, lane as usize)?,
            submitted: None,
            epoch: super::current_epoch(),
            opt: super::gpu_opt_enabled(),
        })
    }
    fn scratch(&mut self, device: &ID3D12Device) -> Result<ID3D12Resource, String> {
        if let Some(texture) = &self.scratch {
            return Ok(texture.clone());
        }
        let texture = passes::texture(device, self.size, self.lane.format())?;
        Ok(self.scratch.insert(texture).clone())
    }
    /// Where the last program of the pass writes: the output itself where it can be a UAV of
    /// the lane's format and nothing reads it, else the scratch texture `finish` copies from.
    fn target(
        &mut self,
        device: &ID3D12Device,
        reads: &[Seen<'_>; 3],
        out: &ID3D12Resource,
    ) -> Result<ID3D12Resource, String> {
        if self.opt && reads.iter().all(|(t, _)| *t != out) && writes_in_place(out, self.lane.format()) {
            return Ok(out.clone());
        }
        self.scratch(device)
    }
    pub fn stats_va(&self) -> u64 {
        unsafe { self.stats.GetGPUVirtualAddress() }
    }
    pub fn lights(&mut self, device: &ID3D12Device, bytes: usize) -> Result<&Mapped, String> {
        if self.lights.as_ref().is_none_or(|m| m.bytes < bytes as u64) {
            self.lights = Some(Mapped::new(device, bytes.next_power_of_two() as u64)?);
        }
        self.lights.as_ref().ok_or_else(|| "PT lights".into())
    }
    /// Memory of this flight's own with room for the table and the line behind it, and how many lines the program may read.
    fn room_for_slots(
        &mut self,
        device: &ID3D12Device,
        meta: &[scene::PtSlotMeta],
        extra: Option<(u32, scene::PtSlotMeta)>,
    ) -> Result<usize, String> {
        let count = extra.map_or(meta.len(), |(i, _)| i as usize + 1);
        if count < meta.len() || count > crate::render::views::SLOTS as usize {
            return Err("PT material slot outside heap".into());
        }
        if self
            .slots
            .as_ref()
            .is_none_or(|m| m.bytes < (count * size_of::<scene::PtSlotMeta>()) as u64)
        {
            let capacity = if extra.is_some() {
                crate::render::views::SLOTS as usize
            } else {
                count
            };
            self.slots = Some(Mapped::new(device, (capacity * size_of::<scene::PtSlotMeta>()) as u64)?);
            self.rest = Default::default();
        }
        Ok(count)
    }
    /// The table for the card, without what the title never wrote.
    fn tell_slots(
        &mut self,
        device: &ID3D12Device,
        reach: &mut slot_table::Reach,
        meta: &[scene::PtSlotMeta],
        written: impl Fn(usize) -> bool,
        extra: Option<(u32, scene::PtSlotMeta)>,
    ) -> Result<u64, String> {
        if !self.cpu_opt {
            return self.upload_slots(device, meta, extra);
        }
        self.room_for_slots(device, meta, extra)?;
        let target = self.slots.as_ref().ok_or("PT slots")?;
        let room = target.bytes as usize / size_of::<scene::PtSlotMeta>();
        let lines = &meta[..reach.of(meta.len(), written)];
        // SAFETY: `room_for_slots` made room for both and has `rest` begin anew with new memory. It is private to this
        // flight until its last submission retires, and `reach`, which belongs to the pool of all flights, only grows.
        unsafe { self.rest.write(lines, target.cpu as *mut _, room, extra) };
        Ok(target.va)
    }
    fn upload_slots(
        &mut self,
        device: &ID3D12Device,
        meta: &[scene::PtSlotMeta],
        extra: Option<(u32, scene::PtSlotMeta)>,
    ) -> Result<u64, String> {
        let count = self.room_for_slots(device, meta, extra)?;
        self.rest = Default::default();
        let target = self.slots.as_ref().ok_or("PT slots")?;
        // SAFETY: private to this flight until its last submission retires.
        // No other draw's transient descriptors may pass the shader's bounds check.
        unsafe {
            let dst = target.cpu as *mut scene::PtSlotMeta;
            std::ptr::copy_nonoverlapping(meta.as_ptr(), dst, meta.len());
            if let Some((index, entry)) = extra {
                std::ptr::write_bytes(dst.add(meta.len()), 0, count - meta.len());
                dst.add(index as usize).write(entry);
            }
        }
        Ok(target.va)
    }
    fn begin(&self, list: &List, words: &[u32; camera::WORDS], clear_stats: bool) {
        unsafe {
            std::ptr::copy_nonoverlapping(words.as_ptr(), self.upload.cpu as *mut u32, words.len());
            if let Some(ts) = &self.timestamp {
                ts.mark(list, false);
            }
            // Only the reuse programs ever read this buffer (the split marker). For all
            // others it holds counters nobody reads back, so there is nothing to clear.
            if clear_stats || !self.opt {
                list.CopyBufferRegion(&self.stats, 0, &self.upload.resource, ZERO, STATS_BYTES);
            }
            memory(list);
        }
    }
    /// After `target` went home: brings the picture to `out` unless it was written there.
    fn finish(&self, list: &List, target: &ID3D12Resource, out: &ID3D12Resource) {
        if target != out {
            unsafe {
                list.CopyResource(out, target);
            }
        }
        if let Some(ts) = &self.timestamp {
            ts.mark(list, true);
        }
    }
}

fn writes_in_place(out: &ID3D12Resource, format: DXGI_FORMAT) -> bool {
    let desc = unsafe { out.GetDesc() };
    let typeless = match format {
        DXGI_FORMAT_R8_UNORM => DXGI_FORMAT_R8_TYPELESS,
        DXGI_FORMAT_R16G16B16A16_FLOAT => DXGI_FORMAT_R16G16B16A16_TYPELESS,
        DXGI_FORMAT_R16_FLOAT => DXGI_FORMAT_R16_TYPELESS,
        _ => return false,
    };
    desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)
        && (desc.Format == format || desc.Format == typeless)
}

/// Independent transitions at one point of the list, in one barrier call where that is on.
pub(super) fn turn_all(list: &List, opt: bool, changes: &[(&ID3D12Resource, Is, Is)]) {
    if opt {
        turn_batch(list, changes);
    } else {
        for &(texture, from, to) in changes {
            turn(list, texture, from, to);
        }
    }
}

fn memory(list: &List) {
    let barrier = D3D12_GLOBAL_BARRIER {
        SyncBefore: D3D12_BARRIER_SYNC_ALL,
        SyncAfter: D3D12_BARRIER_SYNC_ALL,
        AccessBefore: D3D12_BARRIER_ACCESS_COMMON,
        AccessAfter: D3D12_BARRIER_ACCESS_COMMON,
    };
    unsafe {
        list.Barrier(&[D3D12_BARRIER_GROUP {
            Type: D3D12_BARRIER_TYPE_GLOBAL,
            NumBarriers: 1,
            Anonymous: D3D12_BARRIER_GROUP_0 {
                pGlobalBarriers: &barrier,
            },
        }]);
    }
}

struct Half {
    textures: [ID3D12Resource; 2],
    epoch: u64,
    last: u32,
    prior: u32,
    size: [u32; 2],
    parity: usize,
}
#[derive(Default)]
struct Pool {
    flights: Vec<Slot>,
    programs: std::collections::HashMap<&'static str, Arc<Pass>>,
    slots: slot_table::Looks,
    reach: slot_table::Reach,
    /// The slot that showed the material table last.
    material: u32,
    halves: [Option<Half>; 2],
    history: [reuse::History; 2],
    split: [Option<Split>; 2],
}
static POOL: Mutex<Option<Pool>> = Mutex::new(None);

impl Pool {
    fn program(&mut self, device: &ID3D12Device, (name, code): (&'static str, &[u8])) -> Result<Arc<Pass>, String> {
        if let Some(pass) = live_shaders::select(name) {
            return Ok(pass);
        }
        if let Some(pass) = self.programs.get(name) {
            return Ok(pass.clone());
        }
        let pass = Arc::new(make_pass(device, code).map_err(|e| format!("{name}: {e}"))?);
        self.programs.insert(name, pass.clone());
        Ok(pass)
    }
    fn take(&mut self, device: &ID3D12Device, lane: Lane, size: [u32; 2]) -> Result<Slot, String> {
        if let Some(i) = self
            .flights
            .iter()
            .position(|s| s.submitted.is_none() && s.size == size && s.lane == lane)
        {
            return Ok(self.flights.swap_remove(i));
        }
        self.flights.retain(|s| s.submitted.is_some() || s.lane != lane);
        if self.flights.len() >= MAX_FLIGHTS {
            return Err("PT submission ring is full".into());
        }
        Slot::new(device, lane, size)
    }
}
pub(super) fn forget_history() {
    if let Some(pool) = POOL.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        pool.cancel(None);
        pool.history = Default::default();
        pool.halves = Default::default();
        pool.slots = Default::default();
    }
}
pub(super) fn retire(r: &Renderer) -> bool {
    let mut locked = POOL.lock().unwrap_or_else(|e| e.into_inner());
    let Some(pool) = locked.as_mut() else { return true };
    for view in 0..2 {
        if pool.split[view]
            .as_ref()
            .is_some_and(|s| s.frame != crate::render::frames::now())
        {
            pool.cancel(Some(view as u32));
        }
    }
    let running = super::owns_indirect();
    let epoch = super::current_epoch();
    pool.flights.retain_mut(|s| {
        if let Some(when) = s.submitted {
            if !r.lists.through(when) {
                return true;
            }
            if let Some(ts) = &s.timestamp {
                ts.retire();
            }
            s.submitted = None;
            s.programs.clear();
            s.probe = None;
            s.keep.clear();
        }
        running && s.epoch == epoch
    });
    if !running && pool.flights.is_empty() {
        *locked = None;
        live_shaders::clear();
        return true;
    }
    pool.flights.iter().all(|s| s.epoch == epoch)
}

fn address(r: &Renderer, raw: u64, len: u64) -> Option<u64> {
    let at = r.space.title_address(raw);
    if len == 0 || !Space::holds(at, len) || !r.space.backed(at, len) || r.space.run(at, len) != len {
        return None;
    }
    let va = r.space.va(at);
    (va != 0 && va % 4 == 0).then_some(va)
}

#[derive(Clone, Copy)]
struct Scene {
    roots: [u64; 2],
    positions: [u64; 3],
    flags: u32,
}
fn resolve(r: &Renderer, s: SceneHandle) -> Option<Scene> {
    if s.epoch != super::current_epoch() {
        return None;
    }
    let pool = r.rays.pool();
    let mut scene = Scene {
        roots: s.roots,
        positions: [pool; 3],
        flags: 0,
    };
    for (i, root) in s.roots.into_iter().enumerate() {
        let (gpu, built) = r.pt_structure(root)?;
        if built != s.builds[i] {
            return None;
        }
        scene.roots[i] = gpu;
        // (Its programs read corners: see `renewed/normals.rs`.)
        if let Some(offset) = r.rays.beside(gpu).filter(|_| !crate::render::renewed::normals::kept()) {
            scene.positions[i + 1] = pool + offset;
            scene.flags |= [camera::NEAR_POSITIONS, camera::FAR_POSITIONS][i];
        }
    }
    Some(scene)
}

fn null_srv(device: &ID3D12Device, i: usize, at: D3D12_CPU_DESCRIPTOR_HANDLE) {
    let (dimension, format) = match i {
        1 => (D3D12_SRV_DIMENSION_BUFFER, DXGI_FORMAT_R32_UINT),
        3 | 4 => (D3D12_SRV_DIMENSION_TEXTURE2D, DXGI_FORMAT_R16G16B16A16_FLOAT),
        6 => (D3D12_SRV_DIMENSION_TEXTURE1D, DXGI_FORMAT_R16G16B16A16_FLOAT),
        _ => (D3D12_SRV_DIMENSION_BUFFER, DXGI_FORMAT_R32_TYPELESS),
    };
    let raw = format == DXGI_FORMAT_R32_TYPELESS;
    let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: format,
        ViewDimension: dimension,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: if dimension == D3D12_SRV_DIMENSION_BUFFER {
            D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_SRV {
                    NumElements: 1,
                    Flags: if raw {
                        D3D12_BUFFER_SRV_FLAG_RAW
                    } else {
                        D3D12_BUFFER_SRV_FLAG_NONE
                    },
                    ..Default::default()
                },
            }
        } else {
            D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV {
                    MipLevels: 1,
                    ..Default::default()
                },
            }
        },
    };
    unsafe {
        device.CreateShaderResourceView(None, Some(&desc), at);
    }
}

type Handle = D3D12_GPU_DESCRIPTOR_HANDLE;
fn start(list: &List, pass: &Pass, constants: u64, roots: [u64; 2], stats: u64, views: [Handle; 4]) {
    unsafe {
        list.SetComputeRootSignature(&pass.root);
        list.SetPipelineState(&pass.pso);
        list.SetComputeRootConstantBufferView(0, constants);
        list.SetComputeRootShaderResourceView(1, roots[0]);
        list.SetComputeRootShaderResourceView(2, roots[1]);
        list.SetComputeRootUnorderedAccessView(3, stats);
        for (param, view) in (4..).zip(views) {
            list.SetComputeRootDescriptorTable(param, view);
        }
    }
}

fn run(list: &List, size: [u32; 2]) {
    unsafe {
        list.Dispatch(size[0].div_ceil(8), size[1].div_ceil(8), 1);
    }
}
fn write_views(
    device: &ID3D12Device,
    reads: [Seen<'_>; 3],
    out: Seen<'_>,
    at: impl Fn(u32) -> D3D12_CPU_DESCRIPTOR_HANDLE,
) {
    for (i, (texture, format)) in (0..).zip(reads) {
        write_srv(device, texture, format, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, at(i));
    }
    write_uav(device, out.0, out.1, at(3));
}

fn record_half(
    pool: &mut Pool,
    device: &ID3D12Device,
    list: &List,
    frame: &Frame<'_>,
    slot: &mut Slot,
    viewport: usize,
    scene: Scene,
    cpu: impl Fn(u32) -> D3D12_CPU_DESCRIPTOR_HANDLE,
    card: impl Fn(u32) -> Handle + Copy,
) -> Result<(), String> {
    let size = camera::trace_size(frame.size);
    let epoch = super::rtao_half_epoch();
    let trace = pool.program(device, LIVE_SHADERS[5])?;
    let apply = pool.program(device, LIVE_SHADERS[6])?;
    let history = &mut pool.halves[viewport];
    let format = DXGI_FORMAT_R16G16_FLOAT;
    if history.as_ref().is_none_or(|h| h.size != size || h.epoch != epoch) {
        *history = Some(Half {
            textures: [
                passes::texture(device, size, format)?,
                passes::texture(device, size, format)?,
            ],
            size,
            epoch,
            last: frame.index,
            prior: 0,
            parity: 0,
        });
    }
    let h = history.as_mut().ok_or("AO history")?;
    let (prev, curr) = (&h.textures[h.parity], &h.textures[1 - h.parity]);
    let mut words = frame.words();
    if h.last.wrapping_add(1) == frame.index && h.prior != 0 {
        words[23] |= camera::AO_SR_HISTORY | ((h.prior.min(15)) << camera::AO_HISTORY_SHIFT);
    } else {
        h.prior = 0;
    }
    let map = D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING;
    write_srv(device, prev, format, map, cpu(4));
    write_uav(device, curr, format, cpu(5));
    write_srv(device, curr, format, map, cpu(6));
    let ext = slot.upload.va + AO_EXT_BYTE_OFFSET;
    slot.begin(list, &words, false);
    turn_all(
        list,
        slot.opt,
        &[(prev, Is::Home, Is::Read), (curr, Is::Home, Is::Written)],
    );
    start(
        list,
        &trace,
        slot.upload.va,
        [scene.roots[0], ext],
        slot.stats_va(),
        [0, 1, 4, 5].map(card),
    );
    run(list, size);
    turn_all(
        list,
        slot.opt,
        &[(curr, Is::Written, Is::Read), (prev, Is::Read, Is::Home)],
    );
    unsafe {
        list.SetComputeRootSignature(&apply.root);
        list.SetPipelineState(&apply.pso);
        list.SetComputeRootConstantBufferView(0, slot.upload.va);
        list.SetComputeRootShaderResourceView(1, ext);
        for (param, handle) in (2..).zip([0, 1, 2, 6, 3].map(card)) {
            list.SetComputeRootDescriptorTable(param, handle);
        }
    }
    run(list, frame.size);
    turn(list, curr, Is::Read, Is::Home);
    slot.keep.extend(h.textures.iter().cloned());
    slot.programs.extend([trace, apply]);
    h.last = frame.index;
    h.prior = h.prior.saturating_add(1);
    h.parity ^= 1;
    Ok(())
}

fn exposure(r: &Renderer, exp: Option<scene::LiveExposure>) -> Option<(u32, u64)> {
    let e = exp?;
    let slot = r.views.of(crate::render::hooks::pt_slot(e.view_handle)?);
    let (va, bytes, unordered) = r.views.bytes_in(slot);
    (e.bytes >= 12 && bytes >= e.bytes && va != 0 && va % 4 == 0 && !unordered).then_some((slot, va))
}
// Prefer the title's validated raw view. If the table has no persistent
// descriptor, expose only the backed remainder of its own memory granule.
// Larger unknown offsets then take the shader's stock-material fallback.
fn material_view(
    r: &Renderer,
    meta: &[scene::PtSlotMeta],
    raw: u64,
    spare: u32,
    hint: Option<&mut u32>,
) -> Option<(u32, Option<scene::PtSlotMeta>)> {
    use crate::render::{
        decode::{BufferView, Form},
        space::GRANULE,
    };
    use scene::PT_SLOT_KIND_RAW_BUFFER as RAW;
    let va = address(r, raw, 256)?;
    let shows = |(i, m): (usize, &scene::PtSlotMeta)| {
        m.kind() == RAW && m.is_resident() && m.byte_length >= 256 && r.views.va(i as u32) == va
    };
    // The table hardly ever moves. Ask the slot that showed it last before all of them.
    if let Some(&mut last) = hint
        && let Some(m) = meta.get(last as usize)
        && shows((last as usize, m))
    {
        return Some((last, None));
    }
    if let Some(index) = meta.iter().enumerate().position(shows) {
        if let Some(last) = hint {
            *last = index as u32;
        }
        return Some((index as u32, None));
    }
    let at = r.space.title_address(raw);
    let bias = (at % 16) as u32;
    let base = at - u64::from(bias);
    let len = GRANULE - at % GRANULE;
    if len < 256 || address(r, base, len + u64::from(bias))? + u64::from(bias) != va {
        return None;
    }
    let view = BufferView {
        unordered: false,
        form: Form::Raw,
        address: base,
        count: (len as u32 + bias) / 4,
        shift: bias,
        stride: 1,
    };
    if !r.views.buffer(spare, &view) {
        return None;
    }
    Some((spare, Some(scene::PtSlotMeta::new(RAW, true, 0, bias, len as u32))))
}

fn is(line: &scene::PtSlotMeta, kind: u8, len: u32) -> bool {
    line.is_resident() && line.kind() == kind && line.byte_length >= len
}

fn valid(meta: &[scene::PtSlotMeta], slot: u32, kind: u8, len: u32) -> bool {
    slot != 0 && meta.get(slot as usize).is_some_and(|m| is(m, kind, len))
}

struct Prepared {
    words: [u32; camera::WORDS],
    sun: [u64; 8],
    bindless: [u64; 4],
    bounce: [Handle; 10],
    reuse: Option<reuse::Work>,
    shader: usize,
}

fn prepare(
    pool: &mut Pool,
    r: &Renderer,
    frame: &Frame<'_>,
    slot: &mut Slot,
    first: u32,
    scene: Scene,
    s: SceneHandle,
    viewport: usize,
    hit: Option<scene::PinnedHitScene>,
    exp: Option<scene::LiveExposure>,
    mut live: sun::Inputs,
    split: bool,
) -> Result<Prepared, String> {
    use scene::{PT_SLOT_KIND_RAW_BUFFER as RAW, PT_SLOT_KIND_TEX2D as TEX, PT_SLOT_KIND_TYPED_UINT as UINT};
    let device = &r.device;
    let v = &r.views;
    let constants = slot.upload.va;
    let mut words = frame.words();
    let mut sun = [constants; 8];
    let mut bindless = [constants; 4];
    let mut bounce = [Handle::default(); 10];
    let mut work = None;
    let indirect = frame.lane == Lane::Indirect && frame.standalone.is_none() && frame.eye.is_some();
    let probe = indirect && super::hit_probe_enabled();
    let real = indirect && frame.params.bounces() && super::real_bounce_enabled();
    let shader = match frame.lane {
        Lane::Sun => 0,
        Lane::Guide => 2,
        Lane::Indirect if frame.standalone.is_some() => 4,
        Lane::Indirect if probe => 7,
        Lane::Indirect if real => 8,
        Lane::Indirect if frame.params.bounces() => 3,
        Lane::Indirect => 1,
    };
    if matches!(shader, 0 | 3 | 7 | 8) {
        let hit = scene::select_hit_scene(hit).filter(|h| h.tlas_roots == s.roots && h.is_valid_for_probe());
        let records = hit.and_then(|h| address(r, h.hit_records_title_va, h.hit_records_bytes));
        let exp = exposure(r, exp);
        live.bounce[5] = exp.map_or(0, |e| e.0);
        let expected = [
            (RAW, 1844),
            (UINT, 4),
            (RAW, 56),
            (TEX, 0),
            (TEX, 0),
            (RAW, 12),
            (0, 0),
            (RAW, 16),
            (RAW, 4),
            (RAW, 584),
        ];
        // The diffuse bounce asks for these ten alone, the others for any slot a ray may meet.
        let (meta, mut known) = if shader == 3 && slot.cpu_opt {
            let asked: slot_table::Asked = std::array::from_fn(|i| (live.bounce[i], expected[i].0));
            (Default::default(), pool.slots.few(v, &asked))
        } else {
            let meta = pool.slots.all(v, slot.cpu_opt);
            let line = |slot: u32| meta.get(slot as usize).copied().unwrap_or_default();
            (meta, live.bounce.map(line))
        };
        for ((slot, known), (kind, min)) in live.bounce.iter_mut().zip(&mut known).zip(expected) {
            if *slot == 0 || kind == 0 || !is(known, kind, min) {
                (*slot, *known) = Default::default();
            }
        }
        let exp = exp.filter(|_| live.bounce[5] != 0);
        if !frame.params.sun_clouds {
            (live.bounce[9], known[9]) = Default::default();
        }
        let ic = !live.bounce[..4].contains(&0);
        if split && !ic {
            return Err("PT probe cache unavailable".into());
        }
        if shader == 0 {
            if let (Some(hit), Some(records)) = (hit, records)
                && !meta.is_empty()
            {
                sun[0] = records;
                sun[1] = slot.tell_slots(device, &mut pool.reach, meta, |n| !v.there(n as u32, 0), None)?;
                words[43] = u32::from(hit.hit_record_count);
                words[46] = meta.len() as u32;
            }
            for (i, min) in [212, 312, 68, 32].into_iter().enumerate() {
                let (at, bytes) = live.buffers[i];
                if bytes >= min
                    && let Some(gpu) = address(r, at, bytes)
                {
                    sun[2 + i] = gpu;
                    if i < 2 {
                        words[47] |= 1 << i;
                    } else {
                        words[49 + i] = bytes.min(u32::MAX as u64) as u32;
                    }
                }
            }
            if super::sun_stats_enabled() {
                words[47] |= 4;
            }
            for (i, slot) in live.textures.into_iter().enumerate() {
                if valid(meta, slot, TEX, 0) {
                    words[48 + i] = slot;
                }
            }
            if frame.params.sun_clouds {
                words[47] |= 16;
                let tex_ok = valid(meta, live.cloud_texture, TEX, 0);
                let buf_bytes = live.cloud_buffers[0].1;
                let proj_bytes = live.cloud_buffers[1].1;
                let buf_addr = (buf_bytes >= sun::CLOUD_BUF_MIN_BYTES)
                    .then(|| address(r, live.cloud_buffers[0].0, sun::CLOUD_BUF_MIN_BYTES))
                    .flatten();
                let proj_addr = (proj_bytes >= sun::CLOUD_PROJ_MIN_BYTES)
                    .then(|| address(r, live.cloud_buffers[1].0, sun::CLOUD_PROJ_MIN_BYTES))
                    .flatten();
                if tex_ok
                    && let (Some(cloud_buf), Some(cloud_proj)) = (buf_addr, proj_addr)
                {
                    sun[6] = cloud_buf;
                    sun[7] = cloud_proj;
                    words[47] |= 8;
                    words[53] = live.cloud_texture;
                    static CLOUD_OK: std::sync::Once = std::sync::Once::new();
                    CLOUD_OK.call_once(|| {
                        tracing::info!(
                            tex = live.cloud_texture,
                            tiled = live.cloud_from_tiled,
                            buf_bytes,
                            proj_bytes,
                            "Native PT: sun cloud shadows bound"
                        );
                    });
                } else {
                    static CLOUD_MISSES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                    if CLOUD_MISSES.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 4 {
                        tracing::warn!(
                            tex = live.cloud_texture,
                            tex_ok,
                            tiled = live.cloud_from_tiled,
                            buf_bytes,
                            proj_bytes,
                            buf_addr = buf_addr.is_some(),
                            proj_addr = proj_addr.is_some(),
                            "Native PT: sun cloud shadows unavailable, retaining stock sun shadow mask"
                        );
                    }
                }
            }
        } else {
            words[23] |= scene.flags;
            if frame.params.bounce_sun && frame.sun_color.iter().any(|&v| v > 0.) {
                words[23] |= camera::BOUNCE_SUN;
            }
            if shader == 3 {
                for (i, binding) in bounce.iter_mut().enumerate() {
                    let persistent = live.bounce[i];
                    *binding = if persistent == 0 {
                        let n = first + 8 + i as u32;
                        null_srv(device, i, v.place(n));
                        v.card(n)
                    } else {
                        v.card(persistent)
                    };
                }
                if ic && exp.is_some() {
                    words[23] |= camera::IC_BOUND;
                } else {
                    static WARNED: std::sync::Once = std::sync::Once::new();
                    WARNED.call_once(|| {
                        tracing::warn!(
                            ic,
                            exposure = exp.is_some(),
                            "Native PT diffuse bounce lacks live inputs, using contact shadows"
                        )
                    });
                }
                for (i, flag) in [
                    (4, camera::ALBEDO_BOUND),
                    (7, camera::SUN_LIGHT_BOUND),
                    (8, camera::SUN_SCALE_BOUND),
                    (9, camera::SUN_CLOUDS_BOUND),
                ] {
                    if live.bounce[i] != 0 {
                        words[23] |= flag;
                    }
                }
                for (word, i) in [(32, 0), (33, 2), (34, 5), (40, 7), (41, 8), (42, 9)] {
                    words[word] = known[i].raw_bias;
                }
            } else {
                let h = hit.ok_or("PT hit scene missing or stale")?;
                if scene.flags & camera::NEAR_POSITIONS == 0 {
                    return Err("PT near positions unavailable".into());
                }
                if meta.is_empty() {
                    return Err("PT slot metadata unavailable".into());
                }
                let hint = slot.opt.then_some(&mut pool.material);
                let (material, extra) = material_view(r, meta, h.material_table_title_va, first + 18, hint)
                    .ok_or("PT material SRV missing")?;
                let slot_count = extra.map_or(meta.len() as u32, |_| material + 1);
                let mut flags = (scene.flags >> 5) & 3;
                if super::pt_bounce_full_estimator_enabled() {
                    flags |= scene::PT_SCENE_FLAG_FULL_ESTIMATOR;
                }
                if ic {
                    flags |= scene::PT_SCENE_FLAG_IC_BOUND;
                }
                if exp.is_some() {
                    flags |= scene::PT_SCENE_FLAG_EXPOSURE_BOUND;
                }
                if !probe && exp.is_none() {
                    return Err("PT exposure missing".into());
                }
                let sun_clouds_slot = if frame.params.sun_clouds && live.bounce[9] != 0 {
                    words[23] |= camera::SUN_CLOUDS_BOUND;
                    live.bounce[9]
                } else {
                    0
                };
                let cb = scene::PtSceneMetaCbv {
                    hit_record_count: u32::from(h.hit_record_count),
                    slot_meta_count: slot_count,
                    material_buf_slot: material,
                    near_radius: s.near_radius,
                    far_overlap_scale: 0.92195445,
                    probe_mode: if probe { super::hit_probe_mode() } else { 0 },
                    scene_flags: flags,
                    ic_consts_slot: live.bounce[0],
                    ic_table_slot: live.bounce[1],
                    ic_sh_slot: live.bounce[2],
                    ic_depth_slot: live.bounce[3],
                    sun_clouds_slot,
                    supported_bins: scene::supported_bins_standard(),
                    ..Default::default()
                };
                let mode = if probe { reuse::Mode::OFF } else { reuse::Mode::asked() };
                bindless[0] = records.ok_or("PT hit records not resident")?;
                let extra = extra.map(|m| (material, m));
                bindless[1] = slot.tell_slots(device, &mut pool.reach, meta, |n| !v.there(n as u32, 0), extra)?;
                bindless[3] = exp.map_or(constants, |e| e.1);
                work = pool.history[viewport].prepare(device, frame, cb, slot, mode, split)?;
                bindless[2] = slot.lights.as_ref().map_or(constants, |m| m.va);
            }
        }
    }
    if let Some(work) = &work {
        for &(kernel, _) in &work.programs {
            let code = reuse::live_shaders().nth(kernel).ok_or("PT kernel")?;
            slot.programs.push(pool.program(device, code)?);
        }
    } else {
        slot.programs.push(pool.program(device, LIVE_SHADERS[shader])?);
    }
    Ok(Prepared {
        words,
        sun,
        bindless,
        bounce,
        reuse: work,
        shader,
    })
}

impl Prepared {
    fn encode(&self, list: &List, slot: &Slot, scene: Scene, views: [Handle; 4]) {
        self.stages(list, slot, scene, views, 0..slot.programs.len());
    }
    fn stages(&self, list: &List, slot: &Slot, scene: Scene, views: [Handle; 4], stages: std::ops::Range<usize>) {
        if stages.start == 0 {
            slot.begin(list, &self.words, self.reuse.is_some());
        } else {
            memory(list);
        }
        for i in stages {
            let pass = &slot.programs[i];
            start(list, pass, slot.upload.va, scene.roots, slot.stats_va(), views);
            // SAFETY: the program's embedded root ABI was verified before recording.
            unsafe {
                if self.shader == 0 {
                    for (root, va) in (8..).zip(self.sun) {
                        list.SetComputeRootShaderResourceView(root, va);
                    }
                } else if matches!(self.shader, 3 | 7 | 8) {
                    for (root, va) in (8..).zip(scene.positions) {
                        list.SetComputeRootUnorderedAccessView(root, va);
                    }
                    if self.shader == 3 {
                        for (root, handle) in (11..).zip(self.bounce) {
                            list.SetComputeRootDescriptorTable(root, handle);
                        }
                    } else {
                        list.SetComputeRootConstantBufferView(11, slot.upload.va + 256);
                        for (root, va) in (12..).zip(self.bindless) {
                            list.SetComputeRootShaderResourceView(root, va);
                        }
                        list.SetComputeRootUnorderedAccessView(16, slot.stats_va() + 256);
                    }
                }
                if let Some(work) = &self.reuse {
                    work.bind(list);
                    let [x, y, z] = work.programs[i].1;
                    list.Dispatch(x, y, z);
                    // The last program only writes the picture, which has a transition of its own.
                    if !slot.opt || i + 1 != slot.programs.len() {
                        reservoir::uav_barrier(list);
                    }
                } else {
                    run(list, slot.size);
                }
            }
        }
        if self.shader == 7 {
            scene::record_hit_probe_dispatch();
        }
    }
}

pub(super) fn record(
    r: &Renderer,
    list: &List,
    frame: Frame<'_>,
    reads: [Seen<'_>; 3],
    out: &ID3D12Resource,
    s: SceneHandle,
    viewport: u32,
    hit: Option<scene::PinnedHitScene>,
    exp: Option<scene::LiveExposure>,
    live: sun::Inputs,
) -> Result<(), Refusal> {
    if viewport >= 2 || !fits(out, frame.size) || reads.iter().any(|(t, _)| !fits(t, frame.size)) {
        return Err(Refusal::Layout);
    }
    if frame.lane == Lane::Guide && (guide_view(reads[1].1).is_none() || reads[2].1 != frame.lane.format()) {
        return Err(Refusal::Format);
    }
    let scene = resolve(r, s).ok_or(Refusal::TlasUnready)?;
    let mut locked = POOL.lock().unwrap_or_else(|e| e.into_inner());
    if s.epoch != super::current_epoch() || !super::owns_indirect() {
        return Err(Refusal::NoScene);
    }
    let pool = locked.get_or_insert_with(Pool::default);
    let device = &r.device;
    let view = viewport as usize;
    let result = (|| -> Result<(), String> {
        let pending = if frame.lane == Lane::Indirect {
            pool.split[view].take()
        } else {
            None
        };
        let finish = if let Some(prior) = pending {
            if prior.scene == s
                && prior.index == frame.index
                && prior.frame == crate::render::frames::now()
                && prior.slot.size == frame.size
                && prior.exposure == exp
                && frame.eye.is_some()
            {
                Some(prior)
            } else {
                pool.flights.push(prior.slot);
                pool.history[view] = Default::default();
                None
            }
        } else {
            None
        };
        let (mut slot, previous) = if let Some(split) = finish {
            (split.slot, Some(split.prepared))
        } else {
            (pool.take(device, frame.lane, frame.size)?, None)
        };
        let first = Views::ring_slot(r.views.blocks.take(), 0);
        let half = frame.standalone.is_some() && super::rtao_half_res_enabled();
        let prepared = if half || previous.is_some() {
            None
        } else {
            Some(prepare(
                pool, r, &frame, &mut slot, first, scene, s, view, hit, exp, live, false,
            )?)
        };
        let target = slot.target(device, &reads, out)?;
        write_views(device, reads, (&target, frame.lane.format()), |n| {
            r.views.place(first + n)
        });
        // RR's own passes may have switched descriptor heaps. Use Native's heap for
        // both the tables and ResourceDescriptorHeap, never a second PT heap.
        unsafe {
            list.SetDescriptorHeaps(&r.views.heaps());
        }
        let visits = |from, to| reads.map(|(t, _)| (t, from, to));
        let [a, b, c] = visits(Is::Home, Is::Read);
        turn_all(list, slot.opt, &[a, b, c, (&target, Is::Home, Is::Written)]);
        let result = if let Some(previous) = previous {
            let n = slot.programs.len();
            previous.stages(
                list,
                &slot,
                scene,
                [0, 1, 2, 3].map(|n| r.views.card(first + n)),
                n - 1..n,
            );
            Ok(())
        } else if let Some(prepared) = prepared {
            prepared.encode(list, &slot, scene, [0, 1, 2, 3].map(|n| r.views.card(first + n)));
            Ok(())
        } else {
            record_half(
                pool,
                device,
                list,
                &frame,
                &mut slot,
                view,
                scene,
                |n| r.views.place(first + n),
                |n| r.views.card(first + n),
            )
        };
        let [a, b, c] = visits(Is::Read, Is::Home);
        turn_all(list, slot.opt, &[a, b, c, (&target, Is::Written, Is::Home)]);
        if result.is_ok() {
            slot.finish(list, &target, out);
        }
        slot.submitted = Some(Instant::now());
        pool.flights.push(slot);
        result
    })();
    result.map_err(|why| {
        pool.history[view] = Default::default();
        tracing::warn!(why,lane=?frame.lane,"Native PT could not record pass");
        Refusal::Dispatch
    })
}

struct Split {
    scene: SceneHandle,
    frame: u64,
    index: u32,
    exposure: Option<scene::LiveExposure>,
    prepared: Prepared,
    slot: Slot,
}
impl Pool {
    fn cancel(&mut self, viewport: Option<u32>) {
        for (i, entry) in self.split.iter_mut().enumerate() {
            if viewport.is_none_or(|v| i == v as usize)
                && let Some(split) = entry.take()
            {
                self.flights.push(split.slot);
                self.history[i] = Default::default();
            }
        }
    }
}
pub(super) fn cancel(viewport: Option<u32>) {
    if let Some(pool) = POOL.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        pool.cancel(viewport);
    }
}

pub(super) fn probe(
    r: &Renderer,
    list: &List,
    frame: &Frame<'_>,
    input: &super::probe_step1::ProbeStep1Input,
    live: sun::Inputs,
    targets: &super::probe_step1::Targets,
) -> Result<(), super::probe_step1::Step1Error> {
    use super::probe_step1::Step1Error;
    let view = input.viewport as usize;
    let mut locked = POOL.lock().unwrap_or_else(|e| e.into_inner());
    let scene = resolve(r, input.scene).ok_or(Step1Error::Scene)?;
    let pool = locked.get_or_insert_with(Pool::default);
    pool.cancel(Some(input.viewport));
    let device = &r.device;
    let first = targets.first;
    let mut slot = pool
        .take(device, Lane::Indirect, input.size)
        .map_err(|_| Step1Error::Dispatch)?;
    let program = pool.program(device, LIVE_SHADERS[9]).map_err(|why| {
        tracing::warn!(why, "PT probe program");
        Step1Error::Pipeline
    })?;
    let prepared = prepare(
        pool,
        r,
        frame,
        &mut slot,
        first + 16,
        scene,
        input.scene,
        view,
        input.hit_scene,
        Some(input.exposure),
        live,
        true,
    )
    .map_err(|why| {
        pool.history[view] = Default::default();
        tracing::warn!(why, "PT probes kept stock gather");
        Step1Error::Scene
    })?;
    let work = prepared.reuse.as_ref().ok_or(Step1Error::NoReservoirs)?;
    let n = slot.programs.len();
    let scratch = slot.scratch(device).map_err(|_| Step1Error::Dispatch)?;
    // No command that can fail after this point. The early kernels never use
    // stock lighting. WriteGi is held for the matching late lighting list.
    let v = &r.views;
    null_srv(device, 4, v.place(first + 13));
    write_uav(device, &scratch, frame.lane.format(), v.place(first + 14));
    let card = |i| v.card(first + i);
    unsafe {
        (slot.upload.cpu as *mut u8)
            .add(768)
            .cast::<super::probe_step1::Step1Params>()
            .write_unaligned(targets.params);
        list.SetDescriptorHeaps(&v.heaps());
    }
    let visits = |[before, after]: [Is; 2], [from, to]: [Is; 2]| -> Vec<_> {
        let reads = targets.reads.iter().map(|t| (&t.resource, before, after));
        reads
            .chain(targets.writes.iter().map(|t| (&t.resource, from, to)))
            .collect()
    };
    turn_all(list, slot.opt, &visits([Is::Home, Is::Read], [Is::Home, Is::Written]));
    turn(list, &scratch, Is::Home, Is::Written);
    prepared.stages(list, &slot, scene, [0, 1, 13, 14].map(card), 0..n - 1);
    turn(list, &scratch, Is::Written, Is::Home);
    unsafe {
        list.SetComputeRootSignature(&program.root);
        list.SetPipelineState(&program.pso);
        list.SetComputeRootConstantBufferView(0, slot.upload.va);
        list.SetComputeRootUnorderedAccessView(3, slot.stats_va());
        for i in 0..13 {
            list.SetComputeRootDescriptorTable(4 + i, card(i));
        }
        list.SetComputeRootConstantBufferView(20, slot.upload.va + 256);
        list.SetComputeRootShaderResourceView(22, prepared.bindless[1]);
        list.SetComputeRootShaderResourceView(24, prepared.bindless[3]);
        list.SetComputeRootConstantBufferView(26, slot.upload.va + 768);
        list.SetComputeRootUnorderedAccessView(27, work.addresses[1]);
        list.SetComputeRootUnorderedAccessView(28, work.addresses[7]);
        run(list, frame.size);
    }
    turn_all(list, slot.opt, &visits([Is::Read, Is::Home], [Is::Written, Is::Home]));
    slot.keep
        .extend(targets.reads.iter().chain(&targets.writes).map(|t| t.resource.clone()));
    // Keep the probe root and pipeline without changing the late kernel index.
    slot.probe = Some(program);
    slot.submitted = Some(Instant::now());
    pool.split[view] = Some(Split {
        scene: input.scene,
        frame: crate::render::frames::now(),
        index: frame.index,
        exposure: Some(input.exposure),
        slot,
        prepared,
    });
    Ok(())
}

#[cfg(test)]
mod slots_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::{Gpu, committed};
    use windows::core::Interface;

    fn build(gpu: &Gpu, inputs: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS) -> ID3D12Resource {
        let device: ID3D12Device5 = gpu.device.cast().unwrap();
        let mut sizes = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
        unsafe {
            device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut sizes);
        }
        let out = reservoir::allocate_buffer(
            &device,
            &reservoir::buffer_desc(
                sizes.ResultDataMaxSizeInBytes,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ),
            D3D12_HEAP_TYPE_DEFAULT,
            D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE,
        )
        .unwrap();
        let scratch = uav(&device, sizes.ScratchDataSizeInBytes.max(256)).unwrap();
        gpu.run(|list| unsafe {
            list.BuildRaytracingAccelerationStructure(
                &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                    DestAccelerationStructureData: out.GetGPUVirtualAddress(),
                    Inputs: inputs,
                    ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress(),
                    ..Default::default()
                },
                None,
            );
        });
        out
    }

    // A flat receiver at z=1.96 sees this occluder on some of its two
    // contact rays. The same surface reflects a bright probe in Full.
    const WALL: [[f32; 3]; 3] = [[-10., -10., 1.4], [10., -10., 1.4], [0., 10., 1.4]];
    // Its edge crosses the receiver: every pixel sees both the open side and
    // the lit side, and those under the edge see part of the sun.
    const EDGE: [[f32; 3]; 3] = [[0., -20., 1.4], [40., 0., 1.4], [0., 20., 1.4]];

    fn occluder(gpu: &Gpu, vertices: [[f32; 3]; 3]) -> [ID3D12Resource; 2] {
        let data = Mapped::new(&gpu.device, 256).unwrap();
        unsafe { (data.cpu as *mut [[f32; 3]; 3]).write(vertices) };
        let geometry = D3D12_RAYTRACING_GEOMETRY_DESC {
            Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
            Flags: D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE,
            Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                    VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                    VertexCount: 3,
                    VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE {
                        StartAddress: data.va,
                        StrideInBytes: 12,
                    },
                    ..Default::default()
                },
            },
        };
        let blas = build(
            gpu,
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
                Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL,
                NumDescs: 1,
                Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 {
                    pGeometryDescs: &geometry,
                },
                ..Default::default()
            },
        );
        // build() waits for completion, so the upload can now hold the instance.
        unsafe {
            (data.cpu as *mut D3D12_RAYTRACING_INSTANCE_DESC).write(D3D12_RAYTRACING_INSTANCE_DESC {
                Transform: [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.],
                _bitfield1: 0xff00_0000,
                _bitfield2: (D3D12_RAYTRACING_INSTANCE_FLAG_TRIANGLE_CULL_DISABLE.0 as u32) << 24,
                AccelerationStructure: blas.GetGPUVirtualAddress(),
            });
        }
        let tlas = build(
            gpu,
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
                Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
                NumDescs: 1,
                Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { InstanceDescs: data.va },
                ..Default::default()
            },
        );
        [tlas, blas]
    }

    fn bright_probe(device: &ID3D12Device, cpu: impl Fn(u32) -> D3D12_CPU_DESCRIPTOR_HANDLE) -> Mapped {
        // One cascade, one probe, constant SH, cache-to-stock exposure of 128.
        let data = Mapped::new(device, 2304).unwrap();
        let words = unsafe { std::slice::from_raw_parts_mut(data.cpu as *mut u32, 2304 / 4) };
        words.fill(0);
        words[1420 / 4..1428 / 4].fill(1);
        words[1436 / 4] = 5f32.to_bits();
        words[1840 / 4] = 1;
        words[2048 / 4] = 0x4c00_4c00; // half(16) in RGB
        words[2048 / 4 + 1] = 0x4c00;
        words[2176 / 4 + 1] = 128f32.to_bits();
        words[2176 / 4 + 2] = 1f32.to_bits();
        for (i, offset, bytes) in [(0, 0, 1844), (1, 1920, 4), (2, 2048, 56), (5, 2176, 12)] {
            let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: if i == 1 {
                    DXGI_FORMAT_R32_UINT
                } else {
                    DXGI_FORMAT_R32_TYPELESS
                },
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_SRV {
                        FirstElement: offset / 4,
                        NumElements: bytes / 4,
                        Flags: if i == 1 {
                            D3D12_BUFFER_SRV_FLAG_NONE
                        } else {
                            D3D12_BUFFER_SRV_FLAG_RAW
                        },
                        ..Default::default()
                    },
                },
            };
            unsafe { device.CreateShaderResourceView(&data.resource, Some(&desc), cpu(8 + i)) };
        }
        data
    }

    /// How much the picture boils: the deviation over time of the mean of each
    /// 4x4 block, which is the noise Ray Reconstruction cannot tell from light.
    fn boil(frames: &[Vec<f32>]) -> f32 {
        let blocks = |frame: &Vec<f32>| -> Vec<f32> {
            (0..64)
                .map(|b| {
                    let (x, y) = (4 * (b % 8), 4 * (b / 8));
                    (0..16).map(|i| frame[(y + i / 4) * 32 + x + i % 4]).sum::<f32>() / 16.
                })
                .collect()
        };
        let all: Vec<_> = frames.iter().map(blocks).collect();
        let n = all.len() as f32;
        let variance = |b: usize| {
            let mean = all.iter().map(|f| f[b]).sum::<f32>() / n;
            all.iter().map(|f| (f[b] - mean).powi(2)).sum::<f32>() / (n - 1.)
        };
        ((0..64).map(variance).sum::<f32>() / 64.).sqrt()
    }

    /// How far pixels stay from the others along the edge, which see the same,
    /// when all frames are taken together.
    fn pattern(frames: &[Vec<f32>]) -> f32 {
        let at = |i: usize| frames.iter().map(|f| f[i]).sum::<f32>() / frames.len() as f32;
        let column = |x: usize| {
            let all: Vec<_> = (0..32).map(|y| at(y * 32 + x)).collect();
            let mean = all.iter().sum::<f32>() / 32.;
            all.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / 32.
        };
        ((0..32).map(column).sum::<f32>() / 32.).sqrt()
    }

    /// A positive, normal half.
    fn half(bits: u16) -> f32 {
        f32::from_bits((u32::from(bits) << 13) + (112 << 23))
    }

    fn mean(frames: &[Vec<f32>]) -> f32 {
        frames.iter().flatten().sum::<f32>() / (frames.len() * 32 * 32) as f32
    }

    #[test]
    fn dxr_programs_and_live_dispatch() {
        let debug = std::env::var("TEQUILA_D3D_DEBUG").as_deref() == Ok("1");
        let Some(gpu) = Gpu::get() else {
            assert!(!debug, "debug test requires D3D12");
            return;
        };
        let device = &gpu.device;
        if debug {
            device.cast::<ID3D12InfoQueue>().expect("D3D12 debug layer required");
        }
        if let Err(reason) = supported(device) {
            assert!(!debug, "{reason}");
            return;
        }
        for (name, code) in LIVE_SHADERS.into_iter().chain(reuse::live_shaders()) {
            make_pass(device, code).unwrap_or_else(|why| panic!("{name}: {why}"));
        }
        use reservoir::OfflineKernel::*;
        for kernel in [LightCells, GiReuse, Cache] {
            kernel.pipeline(device).unwrap();
        }
        let tlas = build(
            &gpu,
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
                Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
                DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
                Flags: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE,
                ..Default::default()
            },
        );
        let va = unsafe { tlas.GetGPUVirtualAddress() };
        let scene = Scene {
            roots: [va; 2],
            positions: [va; 3],
            flags: 0,
        };
        let size = [32, 32];
        let make = |f, pixel: &[u8]| {
            let tex = passes::texture(device, size, f).unwrap();
            let upload = Mapped::new(device, 32 * 256).unwrap();
            for y in 0..32 {
                for x in 0..32 {
                    unsafe {
                        std::ptr::copy_nonoverlapping(
                            pixel.as_ptr(),
                            (upload.cpu as *mut u8).add(y * 256 + x * pixel.len()),
                            pixel.len(),
                        );
                    }
                }
            }
            gpu.copy_rows(&tex, &upload.resource, f, size, 256, true);
            tex
        };
        let depth = make(DXGI_FORMAT_R32_FLOAT, &0.5f32.to_le_bytes());
        let normal = make(DXGI_FORMAT_R8G8B8A8_UNORM, &[128, 128, 128, 255]);
        let white = [0u8, 60, 0, 60, 0, 60, 0, 60];
        let ty = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let heap: ID3D12DescriptorHeap = unsafe {
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: ty,
                NumDescriptors: 32,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })
        }
        .unwrap();
        let step = unsafe { device.GetDescriptorHandleIncrementSize(ty) };
        let cpu = |n: u32| D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: unsafe { heap.GetCPUDescriptorHandleForHeapStart() }.ptr + (n * step) as usize,
        };
        let card = |n: u32| Handle {
            ptr: unsafe { heap.GetGPUDescriptorHandleForHeapStart() }.ptr + u64::from(n * step),
        };
        let pool = uav(device, 4096).unwrap();
        let pool_va = unsafe { pool.GetGPUVirtualAddress() };
        let scene = Scene {
            positions: [pool_va; 3],
            ..scene
        };
        let bounce = std::array::from_fn(|i| {
            null_srv(device, i, cpu(i as u32 + 8));
            card(i as u32 + 8)
        });
        let wall = occluder(&gpu, WALL);
        let edge = occluder(&gpu, EDGE);
        let facing = make(DXGI_FORMAT_R8G8B8A8_UNORM, &[128, 255, 255, 255]);
        let atlas = make(DXGI_FORMAT_R32_FLOAT, &100f32.to_le_bytes());
        let dark = [0u8, 36, 0, 36, 0, 36, 0, 60]; // RGB = 1/64
        const BOIL: std::ops::Range<u32> = 100..116;
        let mut seen: [Vec<Vec<f32>>; 4] = Default::default();
        let empty = [(0, 77), (1, 77), (2, 77), (3, 77), (4, 77), (5, 77), (5, 78)];
        let occluded = [(1, 79), (1, 80), (3, 81)];
        let steady: Vec<_> = BOIL.flat_map(|i| [(0, i), (3, i)]).collect();
        let mut pictures = [Vec::<u8>::new(), Vec::new()];
        for opt in [false, true] {
            let mut ao = Pool::default();
            let mut last_contact: Option<Vec<u16>> = None;
            let cases = empty
                .into_iter()
                .map(|s| (false, s))
                .chain(occluded.into_iter().map(|s| (true, s)))
                .chain(opt.then_some(steady.iter().copied().map(|s| (true, s))).into_iter().flatten());
            for (lit, (shader, index)) in cases {
                let boiling = BOIL.contains(&index);
                let scene = if lit {
                    Scene {
                        roots: [unsafe { (if boiling { &edge } else { &wall })[0].GetGPUVirtualAddress() }, va],
                        ..scene
                    }
                } else {
                    scene
                };
                let probe = (lit && shader == 3).then(|| {
                    write_srv(
                        device,
                        &atlas,
                        DXGI_FORMAT_R32_FLOAT,
                        D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                        cpu(11),
                    );
                    bright_probe(device, cpu)
                });
                let lane = match shader {
                    0 => Lane::Sun,
                    2 => Lane::Guide,
                    _ => Lane::Indirect,
                };
                let format = lane.format();
                let pixel: &[u8] = match lane {
                    Lane::Sun => &[255],
                    Lane::Guide => &[0, 60],
                    Lane::Indirect if probe.is_some() => &dark,
                    Lane::Indirect => &white,
                };
                let stock = make(format, pixel);
                let reads = [
                    (&depth, DXGI_FORMAT_R32_FLOAT),
                    (if lit { &facing } else { &normal }, DXGI_FORMAT_R8G8B8A8_UNORM),
                    (&stock, format),
                ];
                let out = passes::texture(device, size, format).unwrap();
                let mut slot = Slot::new(device, lane, size).unwrap();
                slot.opt = opt;
                let target = slot.target(device, &reads, &out).unwrap();
                assert_eq!(opt, target == out, "written in place");
                write_views(device, reads, (&target, format), cpu);
                let mut params = super::super::config::Params::default();
                if probe.is_some() {
                    params.gi_bounce_strength = 0.75;
                }
                let sun = boiling && lane == Lane::Sun;
                // A narrow view of a wide sun: the edge's penumbra fills most of it.
                let zoom = if sun { 0.02 } else { 1. };
                if sun {
                    params.sun_radius_deg = 3.;
                }
                let frame = Frame {
                    lane,
                    lens: camera::Lens {
                        rays: [[zoom, 0., 0.], [0., zoom, 0.], [0., 0., 1.]],
                        depth: [1., 1., 0.01],
                        inv_size: [1. / 32.; 2],
                        jitter: [0.; 2],
                        depth_inverted: true,
                    },
                    size,
                    to_sun: [0., 0., if sun { -1. } else { 1. }],
                    sun_color: [0.; 3],
                    bound: camera::FAR_BOUND
                        | camera::STOCK_HITS
                        | if probe.is_some() { camera::IC_BOUND } else { 0 }
                        | if lane == Lane::Indirect && shader < 4 { camera::STEADY_SAMPLES } else { 0 },
                    index,
                    seconds: 0.,
                    params: &params,
                    shifts: Default::default(),
                    near_radius: 250.,
                    eye: None,
                    standalone: (shader >= 4).then(|| camera::NearSphere::of_live(Some(250.))),
                };
                let prepared = Prepared {
                    words: frame.words(),
                    sun: [slot.upload.va; 8],
                    bindless: [0; 4],
                    bounce,
                    reuse: None,
                    shader,
                };
                if shader != 5 {
                    slot.programs = vec![Arc::new(make_pass(device, LIVE_SHADERS[shader].1).unwrap())];
                }
                gpu.run(|list| {
                    unsafe {
                        list.SetDescriptorHeaps(&[Some(heap.clone())]);
                    }
                    for (t, _) in reads {
                        turn(list, t, Is::Home, Is::Read);
                    }
                    if probe.is_some() {
                        turn(list, &atlas, Is::Home, Is::Read);
                    }
                    turn(list, &target, Is::Home, Is::Written);
                    if shader == 5 {
                        record_half(&mut ao, device, list, &frame, &mut slot, 0, scene, cpu, card).unwrap();
                    } else {
                        prepared.encode(list, &slot, scene, [0, 1, 2, 3].map(card));
                    }
                    for (t, _) in reads {
                        turn(list, t, Is::Read, Is::Home);
                    }
                    if probe.is_some() {
                        turn(list, &atlas, Is::Read, Is::Home);
                    }
                    turn(list, &target, Is::Written, Is::Home);
                    slot.finish(list, &target, &out);
                });
                let read = committed(device, D3D12_HEAP_TYPE_READBACK, 8192, D3D12_RESOURCE_FLAG_NONE);
                gpu.copy_rows(&out, &read, format, size, 256, false);
                let mut p = std::ptr::null_mut();
                unsafe {
                    read.Map(0, None, Some(&mut p)).unwrap();
                    let rows = std::slice::from_raw_parts(p.cast::<u8>(), 8192).chunks_exact(256);
                    if !boiling {
                        pictures[usize::from(opt)].extend(rows.clone().flat_map(|row| row[..32 * pixel.len()].to_vec()));
                    }
                    if sun {
                        let mask = rows.flat_map(|row| &row[..32]).map(|&v| f32::from(v) / 255.);
                        // The mask is a square root of the light that arrives.
                        seen[shader].push(mask.map(|v| v * v).collect());
                    } else if boiling {
                        let red = rows.flat_map(|row| row.chunks_exact(8));
                        seen[shader].push(red.map(|v| half(u16::from_le_bytes([v[0], v[1]]))).collect());
                    } else if lit {
                        let red: Vec<_> = rows
                            .flat_map(|row| row.chunks_exact(8))
                            .map(|v| u16::from_le_bytes([v[0], v[1]]))
                            .collect();
                        if probe.is_some() {
                            assert!(red.iter().any(|&v| v > 0x2400), "probe must contribute");
                            assert!(red.iter().all(|&v| v <= 0x3100), "bounce exceeded 5/32");
                        } else {
                            // In [0.5, 1] consecutive half values differ by 1/2048.
                            assert!(red.iter().all(|&v| (0x3800..=0x3c00).contains(&v)));
                            assert!(red.iter().any(|&v| v < 0x3b00), "occluder must cast a shadow");
                            if let Some(previous) = last_contact.as_ref() {
                                let delta = red
                                    .iter()
                                    .zip(previous)
                                    .map(|(a, &b)| f32::from(a.abs_diff(b)) / 2048.)
                                    .sum::<f32>();
                                let mean = delta / red.len() as f32;
                                // Independent two-ray frames averaged ~0.099 on this plane.
                                assert!(mean < 0.085, "contact flicker: {mean}");
                            }
                            last_contact = Some(red);
                        }
                    } else {
                        for row in rows {
                            assert!(
                                row[..32 * pixel.len()].chunks_exact(pixel.len()).all(|v| v == pixel),
                                "empty scene must preserve the stock pixels ({shader})"
                            );
                        }
                    }
                    read.Unmap(0, Some(&D3D12_RANGE::default()));
                }
                if lane == Lane::Indirect {
                    let counts = gpu.read_buffer(&slot.stats, 0, 64);
                    assert_eq!(
                        u32::from_le_bytes(counts[60..64].try_into().unwrap()),
                        index,
                        "shader {shader} completed"
                    );
                }
                assert_eq!(gpu.complaints(), Vec::<String>::new());
            }
            assert_eq!(ao.halves[0].as_ref().unwrap().prior, 2);
        }
        assert!(
            !pictures[0].is_empty() && pictures[0] == pictures[1],
            "the same pictures either way"
        );
        // Pixels and frames that each drew two rays on their own gave 0.058 and
        // 0.0048, and left a pattern of 0.058 and 0.0026. The light is the same.
        for (name, frames, light, boils, stays) in [
            ("sun", &seen[0], 0.5, 0.036, 0.035),
            ("bounce", &seen[3], 0.065, 0.003, 0.0032),
        ] {
            let (is, boil, pattern) = (mean(frames), boil(frames), pattern(frames));
            assert!((is - light).abs() < 0.02 * light, "{name}: light {is}");
            assert!(boil < boils, "{name} boils: {boil}");
            assert!(pattern < stays, "{name} keeps a pattern: {pattern}");
        }

        // Verify cloud shadow attenuation in pt_sun_shadow:
        // 1. Camera-relative projection with non-zero eye (must ignore sun_eye).
        // 2. Out-of-bounds fallback to k.x.
        // 3. Safety-net: SUN_CLOUDS_REQUIRED without SUN_CLOUDS_VALID preserves stock mask.
        let cloud_tex = make(
            DXGI_FORMAT_R16G16B16A16_FLOAT,
            &[0x00, 0x00, 0x00, 0x3c, 0x00, 0x49, 0x00, 0x00], // (0.0, 1.0, 10.0, 0.0)
        );
        let cloud_slot = 20u32;
        write_srv(
            device,
            &cloud_tex,
            DXGI_FORMAT_R16G16B16A16_FLOAT,
            D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            cpu(cloud_slot),
        );
        let cloud_buf = Mapped::new(device, 1024).unwrap();
        let cloud_proj = Mapped::new(device, 1024).unwrap();
        let stock_sun = make(DXGI_FORMAT_R8_UNORM, &[255]);
        let stock_dark = make(DXGI_FORMAT_R8_UNORM, &[51]);
        for (label, clouds_valid, in_bounds, kx, ky, expected_mask) in [
            ("cam_rel_nonzero_eye", true, true, 0.9f32, 0.0f32, (-2.0f32).exp().sqrt()),
            ("oob_fallback_kx", true, false, 0.25f32, 0.0f32, 0.5f32),
            ("required_without_valid_keeps_stock", false, true, 0.9f32, 0.0f32, 51.0f32 / 255.0f32),
        ] {
            let sun_in = if clouds_valid { &stock_sun } else { &stock_dark };
            let reads_sun = [
                (&depth, DXGI_FORMAT_R32_FLOAT),
                (&facing, DXGI_FORMAT_R8G8B8A8_UNORM),
                (sun_in, DXGI_FORMAT_R8_UNORM),
            ];
            unsafe {
                let cb = std::slice::from_raw_parts_mut(cloud_buf.cpu as *mut u32, 1024 / 4);
                cb.fill(0);
                cb[580 / 4] = kx.to_bits();
                cb[584 / 4] = ky.to_bits();
                let cp = std::slice::from_raw_parts_mut(cloud_proj.cpu as *mut u32, 1024 / 4);
                cp.fill(0);
                let (u, v, cz) = if in_bounds { (0.5f32, 0.5f32, 2.0f32) } else { (2.0f32, 2.0f32, 0.0f32) };
                cp[528 / 4 + 3] = u.to_bits();
                cp[544 / 4 + 3] = v.to_bits();
                cp[560 / 4 + 3] = cz.to_bits();
            }
            let out = passes::texture(device, size, DXGI_FORMAT_R8_UNORM).unwrap();
            let mut slot = Slot::new(device, Lane::Sun, size).unwrap();
            let target = slot.target(device, &reads_sun, &out).unwrap();
            write_views(device, reads_sun, (&target, DXGI_FORMAT_R8_UNORM), cpu);
            let params = super::super::config::Params::default();
            let frame = Frame {
                lane: Lane::Sun,
                lens: camera::Lens {
                    rays: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
                    depth: [1., 1., 0.01],
                    inv_size: [1. / 32.; 2],
                    jitter: [0.; 2],
                    depth_inverted: true,
                },
                size,
                to_sun: [0., 0., -1.],
                sun_color: [0.; 3],
                bound: camera::FAR_BOUND | camera::STOCK_HITS,
                index: 120,
                seconds: 0.,
                params: &params,
                shifts: Default::default(),
                near_radius: 250.,
                eye: Some([100.0, 0.0, 100.0]),
                standalone: None,
            };
            let mut words = frame.words();
            words[47] |= if clouds_valid { 8 | 16 } else { 16 };
            words[53] = cloud_slot;
            for (w, v) in words[56..59].iter_mut().zip([100.0f32, 0.0, 100.0]) {
                *w = v.to_bits();
            }
            let mut sun_vas = [slot.upload.va; 8];
            sun_vas[6] = cloud_buf.va;
            sun_vas[7] = cloud_proj.va;
            let prepared = Prepared {
                words,
                sun: sun_vas,
                bindless: [0; 4],
                bounce,
                reuse: None,
                shader: 0,
            };
            slot.programs = vec![Arc::new(make_pass(device, LIVE_SHADERS[0].1).unwrap())];
            gpu.run(|list| {
                unsafe {
                    list.SetDescriptorHeaps(&[Some(heap.clone())]);
                }
                for (t, _) in reads_sun {
                    turn(list, t, Is::Home, Is::Read);
                }
                turn(list, &cloud_tex, Is::Home, Is::Read);
                turn(list, &target, Is::Home, Is::Written);
                prepared.encode(list, &slot, scene, [0, 1, 2, 3].map(card));
                for (t, _) in reads_sun {
                    turn(list, t, Is::Read, Is::Home);
                }
                turn(list, &cloud_tex, Is::Read, Is::Home);
                turn(list, &target, Is::Written, Is::Home);
                slot.finish(list, &target, &out);
            });
            let read = committed(device, D3D12_HEAP_TYPE_READBACK, 8192, D3D12_RESOURCE_FLAG_NONE);
            gpu.copy_rows(&out, &read, DXGI_FORMAT_R8_UNORM, size, 256, false);
            let mut p = std::ptr::null_mut();
            unsafe {
                read.Map(0, None, Some(&mut p)).unwrap();
                let rows = std::slice::from_raw_parts(p.cast::<u8>(), 8192).chunks_exact(256);
                let avg: f32 = rows.flat_map(|row| &row[..32]).map(|&v| f32::from(v) / 255.0).sum::<f32>() / 1024.0;
                assert!(
                    (avg - expected_mask).abs() < 0.02,
                    "cloud shadow {label}: got {avg}, expected {expected_mask}"
                );
                read.Unmap(0, Some(&D3D12_RANGE::default()));
            }
            assert_eq!(gpu.complaints(), Vec::<String>::new());
        }
    }
}
