//! The table of the title's slots on a real card, with and without those the title never wrote.
use super::*;
use crate::render::{
    pt::config::Params,
    testgpu::{Gpu, committed},
    views::TITLE,
};
use scene::{PT_SLOT_KIND_RAW_BUFFER as RAW, PT_SLOT_KIND_TEX2D as TEX, PtSlotMeta};
use std::{
    cell::Cell,
    sync::atomic::{AtomicU8, AtomicU32, Ordering::*},
};
use windows::core::Interface;

const SIZE: [u32; 2] = [32, 32];
const LINES: usize = TITLE as usize;
/// The highest slot of a run through the city with Full on, and how many the title wrote a frame.
const USED: usize = 341_412;
const WRITTEN: usize = 1_461;

struct Title {
    turns: Vec<u32>,
    table: Vec<PtSlotMeta>,
}

impl Title {
    fn new() -> Self {
        let mut title = Self {
            turns: vec![0; LINES],
            table: vec![PtSlotMeta::invalid(); LINES],
        };
        for slot in 64..=USED {
            title.write(slot);
        }
        title
    }
    fn write(&mut self, slot: usize) {
        self.turns[slot] += 1;
        let turn = self.turns[slot] as u16;
        self.table[slot] = match (slot * 7 + usize::from(turn)) % 5 {
            0 => PtSlotMeta::invalid(),
            1 | 2 => PtSlotMeta::new(TEX, true, turn, 0, 0),
            _ => PtSlotMeta::new(RAW, true, turn, slot as u32 & 12, slot as u32),
        };
    }
    /// What a frame writes: runs of neighbours, somewhere else each time.
    fn frame(&mut self, frame: usize) {
        for n in 0..WRITTEN {
            self.write(64 + (frame * 7919 + n / 24 * 5381 + n % 24) % (USED - 64));
        }
    }
}

#[test]
fn the_card_reads_the_same_table_either_way() {
    let Some(gpu) = Gpu::get() else { return };
    let device = &gpu.device;
    if supported(device).is_err() {
        return;
    }
    let mut title = Title::new();
    let mut reach = slot_table::Reach::default();
    let mut flights: [Slot; 3] = std::array::from_fn(|n| {
        let mut slot = Slot::new(device, Lane::Sun, SIZE).unwrap();
        slot.cpu_opt = n < 2;
        slot
    });
    let bytes = |lines: &[PtSlotMeta]| -> Vec<u8> {
        unsafe { std::slice::from_raw_parts(lines.as_ptr().cast::<u8>(), size_of_val(lines)) }.to_vec()
    };
    for round in 0..6 {
        title.frame(round);
        let extra = match round {
            2 => Some((TITLE + 300, PtSlotMeta::new(RAW, true, 0, 4, 256))),
            3 => Some((TITLE + 700, PtSlotMeta::new(RAW, true, 0, 8, 512))),
            _ => None,
        };
        // The first two take turns, as flights do. The third is told everything, as before.
        for n in [round % 2, 2] {
            let slot = &mut flights[n];
            let written = |n: usize| title.turns[n] != 0;
            let va = slot
                .tell_slots(device, &mut reach, &title.table, written, extra)
                .unwrap();
            let memory = slot.slots.as_ref().unwrap();
            assert_eq!(va, memory.va);
            let mut whole = title.table.clone();
            if let Some((n, line)) = extra {
                whole.resize(n as usize, PtSlotMeta::invalid());
                whole.push(line);
            }
            let read = gpu.read_buffer(&memory.resource, 0, size_of_val(&whole[..]) as u64);
            assert!(read == bytes(&whole), "round {round}");
        }
    }
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// A cutout in front of the whole picture. Whether light comes through hangs on the lines of two slots.
#[test]
fn a_leaf_casts_the_same_shadow_either_way() {
    let Some(gpu) = Gpu::get() else { return };
    let device = &gpu.device;
    if supported(device).is_err() {
        return;
    }
    let wall: [[f32; 3]; 3] = [[-10., -10., 1.4], [10., -10., 1.4], [0., 10., 1.4]];
    let [tlas, _blas] = cutout(&gpu, wall);
    let scene = Scene {
        roots: [unsafe { tlas.GetGPUVirtualAddress() }; 2],
        positions: [0; 3],
        flags: 0,
    };
    let make = |format, pixel: &dyn Fn(usize, usize) -> [u8; 4], width: usize| {
        let texture = passes::texture(device, SIZE, format).unwrap();
        let data = Mapped::new(device, 32 * 256).unwrap();
        for y in 0..32 {
            for x in 0..32 {
                let at = data.cpu + y * 256 + x * width;
                unsafe { std::ptr::copy_nonoverlapping(pixel(x, y).as_ptr(), at as *mut u8, width) };
            }
        }
        gpu.copy_rows(&texture, &data.resource, format, SIZE, 256, true);
        texture
    };
    let rgba = DXGI_FORMAT_R8G8B8A8_UNORM;
    let depth = make(DXGI_FORMAT_R32_FLOAT, &|_, _| 0.5f32.to_le_bytes(), 4);
    let normal = make(rgba, &|_, _| [128, 255, 255, 255], 4);
    let stock = make(DXGI_FORMAT_R8_UNORM, &|x, _| [100 + x as u8, 0, 0, 0], 1);
    let leaves = make(
        rgba,
        &|x, y| [0, 0, 0, if (x / 4 + y / 4) % 2 == 0 { 255 } else { 0 }],
        4,
    );
    let ty = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    let heap: ID3D12DescriptorHeap = unsafe {
        device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
            Type: ty,
            NumDescriptors: 8,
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
    // One 116-byte record of a masked material, and at 256 the header and the three texture coordinates of its corners.
    let data = Mapped::new(device, 1024).unwrap();
    let words = unsafe { std::slice::from_raw_parts_mut(data.cpu as *mut u32, 256) };
    words.fill(0);
    (words[0], words[4], words[13]) = (3, 4, 5);
    words[17..19].fill(100f32.to_bits());
    words[21] = 0.5f32.to_bits();
    words[64 + 3] = 2 | (8 << 3) | (16 << 7);
    for (pair, [x, y, _]) in words[68..74].chunks_exact_mut(2).zip(wall) {
        pair.copy_from_slice(&[x.to_bits(), y.to_bits()]);
    }
    let raw = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R32_TYPELESS,
        ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Buffer: D3D12_BUFFER_SRV {
                FirstElement: 64,
                NumElements: 10,
                Flags: D3D12_BUFFER_SRV_FLAG_RAW,
                ..Default::default()
            },
        },
    };
    unsafe { device.CreateShaderResourceView(&data.resource, Some(&raw), cpu(4)) };
    write_srv(device, &leaves, rgba, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, cpu(5));
    let reads = [
        (&depth, DXGI_FORMAT_R32_FLOAT),
        (&normal, rgba),
        (&stock, DXGI_FORMAT_R8_UNORM),
    ];
    let out = passes::texture(device, SIZE, Lane::Sun.format()).unwrap();
    write_views(device, reads, (&out, Lane::Sun.format()), cpu);
    let read = committed(device, D3D12_HEAP_TYPE_READBACK, 8192, D3D12_RESOURCE_FLAG_NONE);
    let pass = Arc::new(make_pass(device, LIVE_SHADERS[0].1).unwrap());
    let params = Params::default();
    let mut pictures = |cpu_opt: bool| -> Vec<Vec<u8>> {
        let mut title = Title::new();
        let mut reach = slot_table::Reach::default();
        let mut flights: [Slot; 2] = std::array::from_fn(|_| {
            let mut slot = Slot::new(device, Lane::Sun, SIZE).unwrap();
            slot.cpu_opt = cpu_opt;
            slot.programs = vec![pass.clone()];
            slot
        });
        (0..8usize)
            .map(|round| {
                title.frame(round);
                // The texture is there from the third frame to the sixth. Both flights learn of either.
                for (n, kind, len, on) in [(4, RAW, 40, round == 0), (5, TEX, 0, round == 2 || round == 5)] {
                    if on {
                        title.turns[n] += 1;
                        let there = n == 4 || round == 2;
                        let line = PtSlotMeta::new(kind, there, title.turns[n] as u16, 0, len);
                        title.table[n] = if there { line } else { PtSlotMeta::invalid() };
                    }
                }
                let slot = &mut flights[round % 2];
                let table = slot
                    .tell_slots(device, &mut reach, &title.table, |n| title.turns[n] != 0, None)
                    .unwrap();
                let frame = Frame {
                    lane: Lane::Sun,
                    lens: camera::Lens {
                        rays: [[0.5, 0., 0.], [0., 0.5, 0.], [0., 0., 1.]],
                        depth: [1., 1., 0.01],
                        inv_size: [1. / 32.; 2],
                        jitter: [0.; 2],
                        depth_inverted: true,
                    },
                    size: SIZE,
                    to_sun: [0., 0., -1.],
                    sun_color: [0.; 3],
                    bound: 0,
                    index: 9,
                    seconds: 0.,
                    params: &params,
                    shifts: Default::default(),
                    near_radius: 250.,
                    eye: None,
                    standalone: None,
                };
                let mut words = frame.words();
                (words[43], words[46]) = (1, TITLE);
                let mut sun = [data.va; 8];
                sun[1] = table;
                let prepared = Prepared {
                    words,
                    sun,
                    bindless: [0; 4],
                    bounce: Default::default(),
                    reuse: None,
                    shader: 0,
                };
                gpu.run(|list| {
                    unsafe { list.SetDescriptorHeaps(&[Some(heap.clone())]) };
                    for (t, _) in reads.into_iter().chain([(&leaves, rgba)]) {
                        turn(list, t, Is::Home, Is::Read);
                    }
                    turn(list, &out, Is::Home, Is::Written);
                    prepared.encode(list, slot, scene, [0, 1, 2, 3].map(card));
                    turn(list, &out, Is::Written, Is::Home);
                    for (t, _) in reads.into_iter().chain([(&leaves, rgba)]) {
                        turn(list, t, Is::Read, Is::Home);
                    }
                });
                gpu.copy_rows(&out, &read, Lane::Sun.format(), SIZE, 256, false);
                let mut p = std::ptr::null_mut();
                unsafe {
                    read.Map(0, None, Some(&mut p)).unwrap();
                    let rows = std::slice::from_raw_parts(p.cast::<u8>(), 8192);
                    let picture = rows.chunks_exact(256).flat_map(|row| row[..32].to_vec()).collect();
                    read.Unmap(0, Some(&D3D12_RANGE::default()));
                    picture
                }
            })
            .collect()
    };
    let [before, after] = [false, true].map(&mut pictures);
    assert!(before == after, "the same shadows");
    // Without its texture nobody knows the leaf's shape: the title's own shadow stays. With it there is light and shade.
    let unknown = &after[0];
    for (round, picture) in after.iter().enumerate() {
        let shaped = picture.contains(&0) && picture.contains(&255);
        assert_eq!(shaped, (2..5).contains(&round), "round {round}: {:?}", &picture[..32]);
        assert_eq!(picture == unknown, !shaped, "round {round}");
    }
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// A triangle whose hits the program has to look at, and the scene with it alone.
fn cutout(gpu: &Gpu, corners: [[f32; 3]; 3]) -> [ID3D12Resource; 2] {
    let device: ID3D12Device5 = gpu.device.cast().unwrap();
    let build = |inputs: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS| {
        let mut sizes = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
        unsafe { device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut sizes) };
        let desc = reservoir::buffer_desc(
            sizes.ResultDataMaxSizeInBytes,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        );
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
    };
    let data = Mapped::new(&gpu.device, 256).unwrap();
    unsafe { (data.cpu as *mut [[f32; 3]; 3]).write(corners) };
    let geometry = D3D12_RAYTRACING_GEOMETRY_DESC {
        Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
        Flags: D3D12_RAYTRACING_GEOMETRY_FLAG_NONE,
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
    let blas = build(D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL,
        NumDescs: 1,
        Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 {
            pGeometryDescs: &geometry,
        },
        ..Default::default()
    });
    // (The card is through with the corners.)
    unsafe {
        (data.cpu as *mut D3D12_RAYTRACING_INSTANCE_DESC).write(D3D12_RAYTRACING_INSTANCE_DESC {
            Transform: [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.],
            _bitfield1: 0xff00_0000,
            _bitfield2: (D3D12_RAYTRACING_INSTANCE_FLAG_TRIANGLE_CULL_DISABLE.0 as u32) << 24,
            AccelerationStructure: blas.GetGPUVirtualAddress(),
        });
    }
    let tlas = build(D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
        NumDescs: 1,
        Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { InstanceDescs: data.va },
        ..Default::default()
    });
    [tlas, blas]
}

/// What a Full frame spends on the table, by the parts it is made of. `PtSlots::snapshot` needs the title, so its loop over unchanged slots is here.
#[test]
#[ignore = "microbenchmark"]
fn slot_table_cost() {
    let Some(gpu) = Gpu::get() else { return };
    let device = &gpu.device;
    let mut title = Title::new();
    let mut reach = slot_table::Reach::default();
    let [mut old, mut new]: [Vec<Slot>; 2] = [false, true].map(|cpu_opt| {
        (0..3)
            .map(|_| {
                let mut slot = Slot::new(device, Lane::Sun, SIZE).unwrap();
                slot.cpu_opt = cpu_opt;
                slot
            })
            .collect()
    });
    let turns: Vec<AtomicU32> = (0..LINES as u32).map(AtomicU32::new).collect();
    let waits: Vec<AtomicU8> = (0..LINES).map(|_| AtomicU8::new(0)).collect();
    let seen: Vec<u64> = (0..LINES as u64).collect();
    // Other work of the frame takes the caches meanwhile.
    let others = vec![1u64; 6 << 20];
    let sink = Cell::new(0u64);
    let time = |f: &mut dyn FnMut()| {
        sink.set(others.iter().step_by(8).fold(sink.get(), |a, b| a.wrapping_add(*b)));
        let began = Instant::now();
        f();
        began.elapsed().as_secs_f64() * 1e6
    };
    let mut us: [Vec<f64>; 4] = Default::default();
    for round in 0..240 {
        title.frame(round);
        let written = |n: usize| title.turns[n] != 0;
        us[0].push(time(&mut || {
            let mut page = [0u64; 1024];
            for (n, (turns, waits)) in turns.chunks(1024).zip(waits.chunks(1024)).enumerate() {
                let mut changed = false;
                for (i, now) in page[..turns.len()].iter_mut().enumerate() {
                    *now = u64::from(turns[i].load(Acquire)) | u64::from(waits[i].load(Acquire)) << 32;
                    changed |= seen[n * 1024 + i] != *now;
                }
                std::hint::black_box((&page, changed));
            }
        }));
        us[1].push(time(&mut || {
            old[round % 3]
                .tell_slots(device, &mut reach, &title.table, written, None)
                .unwrap();
        }));
        us[2].push(time(&mut || {
            new[round % 3]
                .tell_slots(device, &mut reach, &title.table, written, None)
                .unwrap();
        }));
        us[3].push(time(&mut || {
            for _ in 0..1000 {
                std::hint::black_box(super::super::config::current(
                    round as u64,
                    super::super::config::Owner::PathTracing(2),
                ));
            }
        }));
    }
    let names = [
        "a look at all slots",
        "telling the card all of them (LARP_PC_PT_CPU_OPT=0)",
        "telling it of those ever written",
        "1000 readings of the settings",
    ];
    for (name, us) in names.into_iter().zip(&mut us) {
        us.drain(..6); // (New flights are told everything.)
        us.sort_by(f64::total_cmp);
        println!(
            "{name:52} lowest {:7.1}  quarter {:7.1}  median {:7.1} us",
            us[0],
            us[us.len() / 4],
            us[us.len() / 2]
        );
    }
    println!("{}", sink.get());
}
