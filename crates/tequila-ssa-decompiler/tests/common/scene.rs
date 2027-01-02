//! A small scene for the software adapter, and what a ray hits in it, computed
//! here.

use crate::warp::{Buffer, Warp};
use std::mem::ManuallyDrop;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R32G32B32_FLOAT, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC};
use windows::core::Interface;

type Point = [f64; 3];

/// The triangles of each geometry; the first one is opaque.
const GEOMETRIES: [&[[Point; 3]]; 2] = [
    &[[[0.0, 0.0, 10.0], [4.0, 0.0, 10.0], [0.0, 4.0, 10.0]], [[8.0, 0.0, 10.0], [12.0, 0.0, 10.0], [8.0, 4.0, 10.0]]],
    &[[[0.0, 0.0, 5.0], [4.0, 0.0, 5.0], [0.0, 4.0, 5.0]]],
];

pub struct Instance {
    pub scale: f64,
    pub moved: Point,
    pub id: u32,
    pub mask: u32,
    pub contribution: u32,
}

pub const INSTANCES: [Instance; 2] = [
    Instance { scale: 1.0, moved: [0.0; 3], id: 7, mask: 1, contribution: 3 },
    Instance { scale: 2.0, moved: [100.0, 0.5, 0.0], id: 9, mask: 2, contribution: 20 },
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub time: f64,
    pub u: f64,
    pub v: f64,
    pub front: bool,
    pub instance: usize,
    pub geometry: u32,
    pub primitive: u32,
}

fn less(a: Point, b: Point) -> Point {
    std::array::from_fn(|n| a[n] - b[n])
}

fn cross(a: Point, b: Point) -> Point {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: Point, b: Point) -> f64 {
    (0..3).map(|n| a[n] * b[n]).sum()
}

/// The nearest hit of a good ray; one that is not opaque counts where `takes`
/// says so.
pub fn nearest(from: Point, along: Point, [least, most]: [f64; 2], mask: u32, takes: impl Fn(&Hit) -> bool) -> Option<Hit> {
    let mut best: Option<Hit> = None;
    for (instance, i) in INSTANCES.iter().enumerate().filter(|(_, i)| i.mask & mask != 0) {
        let from = less(from, i.moved).map(|x| x / i.scale);
        let along = along.map(|x| x / i.scale);
        for (geometry, triangles) in GEOMETRIES.iter().enumerate() {
            for (primitive, &[a, b, c]) in triangles.iter().enumerate() {
                let (ab, ac) = (less(b, a), less(c, a));
                let p = cross(along, ac);
                let size = dot(ab, p);
                let to = less(from, a);
                let q = cross(to, ab);
                let (u, v, time) = (dot(to, p) / size, dot(along, q) / size, dot(ac, q) / size);
                let front = dot(along, cross(ab, ac)) < 0.0;
                let hit = Hit { time, u, v, front, instance, geometry: geometry as u32, primitive: primitive as u32 };
                let inside = u > 0.0 && v > 0.0 && u + v < 1.0 && time > least && time < most;
                if inside && best.is_none_or(|b| time < b.time) && (geometry == 0 || takes(&hit)) {
                    best = Some(hit);
                }
            }
        }
    }
    best
}

/// The structure in the adapter's memory.
pub struct Scene {
    pub place: u64,
    _keep: Vec<ID3D12Resource>,
}

fn room(device: &ID3D12Device, bytes: u64, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let mut resource = None;
    // SAFETY: a plain buffer.
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut resource) }.unwrap();
    resource.unwrap()
}

/// The software adapter builds the scene; `None` where it has no ray queries.
pub fn build(warp: &Warp) -> Option<Scene> {
    let mut can = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
    // SAFETY: a structure of that feature and its size.
    unsafe {
        let size = size_of_val(&can) as u32;
        warp.device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS5, (&raw mut can).cast(), size).unwrap();
    }
    if can.RaytracingTier.0 < D3D12_RAYTRACING_TIER_1_1.0 {
        return None;
    }
    let mut keep = Vec::new();
    let mut place = |b: Buffer| {
        keep.push(b.resource.clone());
        b.place()
    };
    let geometries = GEOMETRIES.map(|triangles| {
        let words: Vec<u32> = triangles.iter().flatten().flatten().map(|&x| (x as f32).to_bits()).collect();
        let points = place(Buffer::new(&warp.device, &words, 0));
        D3D12_RAYTRACING_GEOMETRY_DESC {
            Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
            Flags: if triangles.len() == GEOMETRIES[0].len() { D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE } else { D3D12_RAYTRACING_GEOMETRY_FLAG_NONE },
            Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                    IndexFormat: DXGI_FORMAT_UNKNOWN,
                    VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                    VertexCount: 3 * triangles.len() as u32,
                    VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: points, StrideInBytes: 12 },
                    ..Default::default()
                },
            },
        }
    });
    let of = |kind, count, list| D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: kind,
        NumDescs: count,
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        Anonymous: list,
        ..Default::default()
    };
    let bottom = of(
        D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL,
        2,
        D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { pGeometryDescs: geometries.as_ptr() },
    );
    let (parts, mut more) = structure(warp, bottom);
    let mut words = Vec::new();
    for i in &INSTANCES {
        for row in 0..3 {
            let scales = (0..3).map(|column| if row == column { i.scale } else { 0.0 });
            words.extend(scales.chain([i.moved[row]]).map(|x| (x as f32).to_bits()));
        }
        words.extend([i.id | i.mask << 24, i.contribution, parts as u32, (parts >> 32) as u32]);
    }
    let instances = Buffer::new(&warp.device, &words, 0);
    let top = of(
        D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
        INSTANCES.len() as u32,
        D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { InstanceDescs: instances.place() },
    );
    let (scene, last) = structure(warp, top);
    keep.push(instances.resource.clone());
    keep.append(&mut more);
    keep.extend(last);
    Some(Scene { place: scene, _keep: keep })
}

/// Builds one structure and waits for it.
fn structure(warp: &Warp, inputs: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS) -> (u64, Vec<ID3D12Resource>) {
    let device: ID3D12Device5 = warp.device.cast().unwrap();
    let mut size = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
    // SAFETY: the inputs name memory that lives until the work is done.
    unsafe { device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut size) };
    let result = room(&warp.device, size.ResultDataMaxSizeInBytes, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE);
    let scratch = room(&warp.device, size.ScratchDataSizeInBytes, D3D12_RESOURCE_STATE_COMMON);
    // SAFETY: live buffers.
    let (place, room) = unsafe { (result.GetGPUVirtualAddress(), scratch.GetGPUVirtualAddress()) };
    let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
        DestAccelerationStructureData: place,
        Inputs: inputs,
        ScratchAccelerationStructureData: room,
        ..Default::default()
    };
    warp.work(|list| {
        let list: ID3D12GraphicsCommandList4 = list.cast().unwrap();
        let barrier = D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                UAV: ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER { pResource: ManuallyDrop::new(None) }),
            },
            ..Default::default()
        };
        // SAFETY: as above.
        unsafe {
            list.BuildRaytracingAccelerationStructure(&desc, None);
            list.ResourceBarrier(&[barrier]);
        }
    });
    (place, vec![result, scratch])
}
