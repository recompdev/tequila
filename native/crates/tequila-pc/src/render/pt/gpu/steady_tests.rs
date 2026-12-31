//! What is left of the indirect rays' noise once frames are added up, as Ray Reconstruction does it.
use super::*;
use crate::render::pt::config::Params;
use crate::render::testgpu::{Gpu, committed};
use windows::core::Interface;

const SIZE: [u32; 2] = [32, 32];
const PIXELS: usize = 32 * 32;

fn build(gpu: &Gpu, inputs: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS) -> ID3D12Resource {
    let device: ID3D12Device5 = gpu.device.cast().unwrap();
    let mut sizes = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
    unsafe { device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut sizes) };
    let desc = reservoir::buffer_desc(sizes.ResultDataMaxSizeInBytes, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
    let state = D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE;
    let out = reservoir::allocate_buffer(&device, &desc, D3D12_HEAP_TYPE_DEFAULT, state).unwrap();
    let scratch = uav(&device, sizes.ScratchDataSizeInBytes.max(256)).unwrap();
    gpu.run(|list| unsafe {
        let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
            DestAccelerationStructureData: out.GetGPUVirtualAddress(),
            Inputs: inputs,
            ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress(),
            ..Default::default()
        };
        list.BuildRaytracingAccelerationStructure(&desc, None);
    });
    out
}

/// An occluder over one half of a flat receiver: some rays reach it and some do not.
fn half_covered(gpu: &Gpu) -> [ID3D12Resource; 2] {
    let data = Mapped::new(&gpu.device, 256).unwrap();
    unsafe { (data.cpu as *mut [[f32; 3]; 3]).write([[0., -40., 1.4], [0., 40., 1.4], [40., 0., 1.4]]) };
    let geometry = D3D12_RAYTRACING_GEOMETRY_DESC {
        Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
        Flags: D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE,
        Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
            Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                VertexCount: 3,
                VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: data.va, StrideInBytes: 12 },
                ..Default::default()
            },
        },
    };
    let blas = build(
        gpu,
        D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
            Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL,
            NumDescs: 1,
            Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { pGeometryDescs: &geometry },
            ..Default::default()
        },
    );
    // (The card is through with the vertices.)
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

/// The title's irradiance cache with one probe that is as bright everywhere, and an exposure of one.
fn bright_probe(device: &ID3D12Device, cpu: impl Fn(u32) -> D3D12_CPU_DESCRIPTOR_HANDLE) -> Mapped {
    let data = Mapped::new(device, 2304).unwrap();
    let words = unsafe { std::slice::from_raw_parts_mut(data.cpu as *mut u32, 2304 / 4) };
    words.fill(0);
    words[1420 / 4..1428 / 4].fill(1);
    words[1436 / 4] = 5f32.to_bits();
    words[1840 / 4] = 1;
    words[2048 / 4] = 0x4000_4000; // half(2) in RGB
    words[2048 / 4 + 1] = 0x4000;
    words[2176 / 4 + 1] = 1f32.to_bits();
    words[2176 / 4 + 2] = 1f32.to_bits();
    for (i, offset, bytes) in [(0, 0, 1844), (1, 1920, 4), (2, 2048, 56), (5, 2176, 12)] {
        let typed = i == 1;
        let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: if typed { DXGI_FORMAT_R32_UINT } else { DXGI_FORMAT_R32_TYPELESS },
            ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_SRV {
                    FirstElement: offset / 4,
                    NumElements: bytes / 4,
                    Flags: if typed { D3D12_BUFFER_SRV_FLAG_NONE } else { D3D12_BUFFER_SRV_FLAG_RAW },
                    ..Default::default()
                },
            },
        };
        unsafe { device.CreateShaderResourceView(&data.resource, Some(&desc), cpu(8 + i)) };
    }
    data
}

/// Mean of all frames, and how far a running average over about eight of them still moves about it.
fn settled(frames: &[Vec<f32>]) -> (f32, f32) {
    const WARM: usize = 24;
    let (mut mean, mut noise) = (0.0, 0.0);
    for pixel in 0..PIXELS {
        let own = frames.iter().map(|f| f[pixel]).sum::<f32>() / frames.len() as f32;
        let mut kept = own;
        let mut off = 0.0;
        for (n, frame) in frames.iter().enumerate() {
            kept += (frame[pixel] - kept) / 8.0;
            if n >= WARM {
                off += (kept - own) * (kept - own);
            }
        }
        mean += own;
        noise += (off / (frames.len() - WARM) as f32).sqrt();
    }
    (mean / PIXELS as f32, noise / PIXELS as f32)
}

#[test]
fn indirect_rays_of_successive_frames_add_up() {
    let Some(gpu) = Gpu::get() else { return };
    let device = &gpu.device;
    if supported(device).is_err() {
        return;
    }
    let make = |format, pixel: &[u8]| {
        let tex = passes::texture(device, SIZE, format).unwrap();
        let upload = Mapped::new(device, 32 * 256).unwrap();
        for at in 0..PIXELS {
            let to = upload.cpu as usize + at / 32 * 256 + at % 32 * pixel.len();
            unsafe { std::ptr::copy_nonoverlapping(pixel.as_ptr(), to as *mut u8, pixel.len()) };
        }
        gpu.copy_rows(&tex, &upload.resource, format, SIZE, 256, true);
        tex
    };
    let format = Lane::Indirect.format();
    let depth = make(DXGI_FORMAT_R32_FLOAT, &0.5f32.to_le_bytes());
    let facing = make(DXGI_FORMAT_R8G8B8A8_UNORM, &[128, 255, 255, 255]);
    let atlas = make(DXGI_FORMAT_R32_FLOAT, &100f32.to_le_bytes());
    let stock = make(format, &[0, 52, 0, 52, 0, 52, 0, 60]); // RGB = 1/4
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
    let bounce = std::array::from_fn(|i| {
        null_srv(device, i, cpu(i as u32 + 8));
        card(i as u32 + 8)
    });
    let _probe = bright_probe(device, cpu);
    write_srv(device, &atlas, DXGI_FORMAT_R32_FLOAT, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, cpu(11));
    let [tlas, _blas] = half_covered(&gpu);
    let pool = uav(device, 4096).unwrap();
    let scene = Scene {
        roots: [unsafe { tlas.GetGPUVirtualAddress() }; 2],
        positions: [unsafe { pool.GetGPUVirtualAddress() }; 3],
        flags: 0,
    };
    let reads = [(&depth, DXGI_FORMAT_R32_FLOAT), (&facing, DXGI_FORMAT_R8G8B8A8_UNORM), (&stock, format)];
    let out = passes::texture(device, SIZE, format).unwrap();
    let read = committed(device, D3D12_HEAP_TYPE_READBACK, 8192, D3D12_RESOURCE_FLAG_NONE);
    let mut slot = Slot::new(device, Lane::Indirect, SIZE).unwrap();
    let target = slot.target(device, &reads, &out).unwrap();
    write_views(device, reads, (&target, format), cpu);
    let mut frames = |shader: usize, extra: u32| -> Vec<Vec<f32>> {
        slot.programs = vec![Arc::new(make_pass(device, LIVE_SHADERS[shader].1).unwrap())];
        let mut params = Params::default();
        params.gi_bounce_strength = if shader == 3 { 0.75 } else { 0.0 };
        (0..152u32)
            .map(|index| {
                let frame = Frame {
                    lane: Lane::Indirect,
                    lens: camera::Lens {
                        rays: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
                        depth: [1., 1., 0.01],
                        inv_size: [1. / 32.; 2],
                        jitter: [0.; 2],
                        depth_inverted: true,
                    },
                    size: SIZE,
                    to_sun: [0., 0., 1.],
                    sun_color: [0.; 3],
                    bound: extra | if shader == 3 { camera::IC_BOUND } else { 0 },
                    // (Not from the start of a sequence, and past the end of one.)
                    index: 1007 + index,
                    seconds: 0.,
                    params: &params,
                    shifts: Default::default(),
                    near_radius: 250.,
                    eye: None,
                    standalone: None,
                };
                let prepared = Prepared {
                    words: frame.words(),
                    sun: [slot.upload.va; 8],
                    bindless: [0; 4],
                    bounce,
                    reuse: None,
                    shader,
                };
                gpu.run(|list| {
                    unsafe { list.SetDescriptorHeaps(&[Some(heap.clone())]) };
                    let read = reads.map(|r| r.0).into_iter().chain([&atlas]);
                    read.clone().for_each(|t| turn(list, t, Is::Home, Is::Read));
                    turn(list, &target, Is::Home, Is::Written);
                    prepared.encode(list, &slot, scene, [0, 1, 2, 3].map(card));
                    read.for_each(|t| turn(list, t, Is::Read, Is::Home));
                    turn(list, &target, Is::Written, Is::Home);
                    slot.finish(list, &target, &out);
                });
                gpu.copy_rows(&out, &read, format, SIZE, 256, false);
                let mut p = std::ptr::null_mut();
                unsafe {
                    read.Map(0, None, Some(&mut p)).unwrap();
                    let red = std::slice::from_raw_parts(p.cast::<u16>(), 4096).chunks_exact(4);
                    let red = red.map(|v| f32::from_bits((u32::from(v[0]) << 13) + (112 << 23))).collect();
                    read.Unmap(0, Some(&D3D12_RANGE::default()));
                    red
                }
            })
            .collect()
    };
    let measured = [1, 3].map(|shader| {
        let of = [0, camera::STEADY_SAMPLES].map(|extra| settled(&frames(shader, extra)));
        println!("{}: each frame anew {:?}, one sequence {:?}", LIVE_SHADERS[shader].0, of[0], of[1]);
        (shader, of)
    });
    for (shader, [each, steady]) in measured {
        assert!(each.1 > 0.0, "{shader}: the scene has no noise");
        // The same light, and calmer. (Measured on an RTX 4080: 0.76 and 0.70 of the noise.)
        assert!((steady.0 / each.0 - 1.0).abs() < 0.01, "{shader}: {each:?} {steady:?}");
        assert!(steady.1 < 0.85 * each.1, "{shader}: {each:?} {steady:?}");
    }
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}
