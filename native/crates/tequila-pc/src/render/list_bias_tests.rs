//! The depth of shadows is the same to the bit whether their bias is made into the pipeline or set in the list, on the card and on Windows' software
//! device; and what that is for.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D::{D3D_FEATURE_LEVEL_12_0, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST};
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory4};

use super::super::ahead::name_of;
use super::super::bindings::tests::{Data, VERTEX};
use super::super::created::{self, plain};
use super::super::desc::Pipeline;
use super::super::pack::{Pack, tests::pack};
use super::super::pipelines::{Made, Pipelines, tests::compiled};
use super::super::testgpu::Gpu;
use super::*;

/// The clamps and slopes of the engine's shadows by their bits, as its list has them (the number in front is nought in all; 1,250 shapes with each).
const ENGINES: [(u32, u32); 20] = [
    (0x3a13_74bc, 0x3f05_6666), (0x3a44_9ba6, 0x3ee8_0000), (0x3a44_9ba6, 0x3f11_0000), (0x3a75_c290, 0x3f11_0000), (0x3a93_74bc, 0x3f85_6666),
    (0x3ac4_9ba6, 0x3f68_0000), (0x3ac4_9ba6, 0x3f91_0000), (0x3ac4_9ba6, 0x3fb1_ddde), (0x3aeb_edfa, 0x3fd5_70a3), (0x3af5_c290, 0x3f91_0000),
    (0x3b03_126f, 0x3f9a_aaab), (0x3b03_126f, 0x3fc1_5556), (0x3b13_74bc, 0x4005_6666), (0x3b1d_4952, 0x3fb9_999a), (0x3b1d_4952, 0x3fe8_0000),
    (0x3b23_d70b, 0x3fc1_5556), (0x3b44_9ba6, 0x3fe8_0000), (0x3b44_9ba6, 0x4011_0000), (0x3b44_9ba7, 0x3fe8_0000), (0x3b75_c290, 0x4011_0000),
];

fn engines() -> Vec<(i32, f32, f32)> {
    ENGINES.iter().map(|&(clamp, slope)| (0, f32::from_bits(clamp), f32::from_bits(slope))).collect()
}

fn biased((bias, clamp, slope): (i32, f32, f32), depth: DXGI_FORMAT) -> Graphics {
    let mut g = plain();
    (g.rasterizer.DepthBias, g.rasterizer.DepthBiasClamp, g.rasterizer.SlopeScaledDepthBias) = (bias, clamp, slope);
    g.rasterizer.CullMode = D3D12_CULL_MODE_NONE;
    g.topology = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE.0;
    g.depth_format = depth;
    g
}

fn shape(g: Graphics) -> Pipeline {
    Pipeline { compute: None, mesh: None, vertex: Some(SLANTED), pixel: None, graphics: Some(g), form: 0 }
}

#[test]
fn only_a_bias_with_a_clamp_that_a_float_holds_is_the_lists() {
    let of = |bias, depth| of(&biased(bias, depth)).map(|b| [b.bias, b.clamp, b.slope]);
    let d16 = DXGI_FORMAT_D16_UNORM;
    assert_eq!(of((0, 0.003, 2.265_625), d16), Some([0.0, 0.003, 2.265_625]));
    // (In steps of our depth, as it is made into the pipeline: [`depth_bias`].)
    assert_eq!(of((-4, -0.5, 0.0), DXGI_FORMAT(118)), Some([depth_bias(DXGI_FORMAT(118), -4) as f32, -0.5, 0.0]));
    assert_eq!(of((1 << 24, 1.0, 0.0), d16), Some([16_777_216.0, 1.0, 0.0]));
    for stays in [(0, 0.0, 0.0), (1, 0.0, 1.0), (1, -0.0, 1.0), ((1 << 24) + 1, 1.0, 0.0), (i32::MAX, 1.0, 0.0), (0, f32::NAN, 1.0), (0, 1.0, f32::INFINITY)] {
        assert_eq!(of(stays, d16), None, "{stays:?}");
    }
    let bare = without(biased((3, 0.5, 2.0), d16).rasterizer);
    assert_eq!((bare.DepthBias, bare.DepthBiasClamp.to_bits(), bare.SlopeScaledDepthBias.to_bits(), bare.CullMode), (0, 0, 0, D3D12_CULL_MODE_NONE));
    let one = |clamp| Bias { bias: 0.0, clamp, slope: 1.0 };
    assert!(one(0.0) != one(-0.0) && one(f32::NAN) == one(f32::NAN), "the list was told bits");
}

const SLANTED: u64 = 0x51;
const SIDE: u32 = 128;

/// Sixty-four triangles beside each other, each with another slope: from ones the clamp cuts to ones that hardly rise, up and down, along and across.
const TRIANGLES: &str = "
    float4 main(uint id : SV_VertexID) : SV_Position {
        uint t = id / 3, c = id % 3;
        float2 corner = float2(c == 1, c == 2);
        float2 at = (float2(t % 8, t / 8) + corner) / 4 - 1;
        float rise = (t & 1 ? 0.37 : -0.37) * exp2(-float(t / 4));
        float across = (t & 2 ? 0.29 : 0.0) * exp2(-float(t / 6));
        return float4(at, 0.5 + 0.007 * (t % 13) + rise * corner.x + across * corner.y, 1);
    }";

fn shapes(name: &str) -> Option<Arc<Pack>> {
    Some(Arc::new(pack(name, &[(SLANTED, 1, 0, Data::of(VERTEX).written(), compiled("vs_6_0", TRIANGLES)?)])))
}

/// This PC's card and Windows' software device, those that take a bias from the list.
fn devices() -> Vec<Gpu> {
    // SAFETY: plain creations.
    let software = || unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
        let mut device: Option<ID3D12Device> = None;
        D3D12CreateDevice(&factory.EnumWarpAdapter::<IDXGIAdapter1>().ok()?, D3D_FEATURE_LEVEL_12_0, &mut device).ok()?;
        let device = device?;
        let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).ok()?;
        Some(Gpu { device, queue })
    };
    let all: Vec<Gpu> = Gpu::get().into_iter().chain(software()).filter(|gpu| can(&gpu.device)).collect();
    eprintln!("{} devices take a depth bias from the list", all.len());
    all
}

/// A depth target of a grid of squares, `SIDE` texels each.
struct Paper {
    depth: ID3D12Resource,
    view: ID3D12DescriptorHeap,
    heaps: [Option<ID3D12DescriptorHeap>; 2],
    grid: [u32; 2],
}

impl Paper {
    fn new(gpu: &Gpu, format: DXGI_FORMAT, grid: [u32; 2]) -> Paper {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(SIDE * grid[0]),
            Height: SIDE * grid[1],
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
            ..Default::default()
        };
        let clear = D3D12_CLEAR_VALUE { Format: format, Anonymous: D3D12_CLEAR_VALUE_0 { DepthStencil: D3D12_DEPTH_STENCIL_VALUE { Depth: 1.0, Stencil: 0 } } };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        // SAFETY: plain creations on a live device.
        unsafe {
            let mut depth: Option<ID3D12Resource> = None;
            gpu.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_DEPTH_WRITE, Some(&clear), &mut depth).unwrap();
            let heap = |kind, flags| gpu.device.CreateDescriptorHeap::<ID3D12DescriptorHeap>(&D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: 1, Flags: flags, NodeMask: 0 }).unwrap();
            let view = heap(D3D12_DESCRIPTOR_HEAP_TYPE_DSV, D3D12_DESCRIPTOR_HEAP_FLAG_NONE);
            let heaps = [D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER].map(|kind| Some(heap(kind, D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE)));
            let depth = depth.unwrap();
            gpu.device.CreateDepthStencilView(&depth, None, view.GetCPUDescriptorHandleForHeapStart());
            Paper { depth, view, heaps, grid }
        }
    }

    /// Draws the triangles over all of it so many times with the one and so many with the other, in pairs that lie in one list and begin with each in turn: what
    /// the card took for both of each pair, in its ticks.
    fn pairs(&self, gpu: &Gpu, ways: [&(Arc<Made>, Graphics); 2], times: [u32; 2]) -> Vec<[u64; 2]> {
        use crate::d3d::tests::{buffer, mapped};
        const PAIRS: usize = 16;
        const STAMPS: u32 = 4 * PAIRS as u32;
        let side = [self.grid[0] * SIDE, self.grid[1] * SIDE];
        // SAFETY: plain creations; a list of our own that has run when the stamps are read, and what it names outlives it.
        unsafe {
            let mut stamps: Option<ID3D12QueryHeap> = None;
            gpu.device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: STAMPS, NodeMask: 0 }, &mut stamps).unwrap();
            let stamps = stamps.unwrap();
            let back = buffer(&gpu.device, D3D12_HEAP_TYPE_READBACK, 8 * u64::from(STAMPS), D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST).unwrap();
            let order = |n: usize| [(n / 2 + n % 2) % 2, (n / 2 + n % 2 + 1) % 2];
            gpu.run(|l| {
                l.SetDescriptorHeaps(&self.heaps);
                let view = self.view.GetCPUDescriptorHandleForHeapStart();
                l.ClearDepthStencilView(view, D3D12_CLEAR_FLAG_DEPTH, 1.0, 0, None);
                l.OMSetRenderTargets(0, None, false, Some(&view));
                l.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                l.RSSetViewports(&[D3D12_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: side[0] as f32, Height: side[1] as f32, MinDepth: 0.0, MaxDepth: 1.0 }]);
                l.RSSetScissorRects(&[windows::Win32::Foundation::RECT { left: 0, top: 0, right: side[0] as i32, bottom: side[1] as i32 }]);
                for n in 0..PAIRS {
                    for (place, way) in order(n).into_iter().enumerate() {
                        let (made, g) = ways[way];
                        assert!(made.set(l));
                        l.SetGraphicsRootSignature(made.signature.as_ref());
                        if made.listed {
                            assert!(Told::default().tell(l, of(g).unwrap()));
                        }
                        let stamp = 4 * n as u32 + 2 * place as u32;
                        l.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, stamp);
                        (0..times[way]).for_each(|_| l.DrawInstanced(3 * 64, 1, 0, 0));
                        l.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, stamp + 1);
                    }
                }
                l.ResolveQueryData(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0, STAMPS, &back, 0);
            });
            let at = std::slice::from_raw_parts(mapped(&back).unwrap() as *const u64, STAMPS as usize);
            let pair = |n: usize| {
                let mut took = [0; 2];
                order(n).into_iter().enumerate().for_each(|(place, way)| took[way] = at[4 * n + 2 * place + 1].saturating_sub(at[4 * n + 2 * place]));
                took
            };
            (0..PAIRS).map(pair).filter(|took| took.iter().all(|&t| t != 0)).collect()
        }
    }

    /// Clears it and draws the triangles into a square each, one list for all, and reads what is there: the depth's bytes by squares.
    fn draw(&self, gpu: &Gpu, all: &[(Arc<Made>, Graphics)]) -> Vec<Vec<u8>> {
        use crate::d3d::tests::{buffer, mapped, transition};
        // SAFETY: a list of our own that has run when it is read; everything it names outlives it.
        unsafe {
            let (mut place, mut total) = (D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(), 0);
            gpu.device.GetCopyableFootprints(&self.depth.GetDesc(), 0, 1, 0, Some(&mut place), None, None, Some(&mut total));
            let back = buffer(&gpu.device, D3D12_HEAP_TYPE_READBACK, total, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST).unwrap();
            gpu.run(|l| {
                l.SetDescriptorHeaps(&self.heaps);
                let view = self.view.GetCPUDescriptorHandleForHeapStart();
                l.ClearDepthStencilView(view, D3D12_CLEAR_FLAG_DEPTH, 1.0, 0, None);
                l.OMSetRenderTargets(0, None, false, Some(&view));
                l.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                let (mut told, mut last) = (Told::default(), None);
                for (i, (made, g)) in all.iter().enumerate() {
                    let [x, y] = [i as u32 % self.grid[0] * SIDE, i as u32 / self.grid[0] * SIDE];
                    l.RSSetViewports(&[D3D12_VIEWPORT { TopLeftX: x as f32, TopLeftY: y as f32, Width: SIDE as f32, Height: SIDE as f32, MinDepth: 0.0, MaxDepth: 1.0 }]);
                    l.RSSetScissorRects(&[windows::Win32::Foundation::RECT { left: x as i32, top: y as i32, right: (x + SIDE) as i32, bottom: (y + SIDE) as i32 }]);
                    // As a recorder does it.
                    if last != Some(Arc::as_ptr(made)) {
                        assert!(made.set(l));
                        l.SetGraphicsRootSignature(made.signature.as_ref());
                        told.forget();
                        last = Some(Arc::as_ptr(made));
                    }
                    if made.listed {
                        let bias = of(g).unwrap();
                        assert!(told.has(bias) || told.tell(l, bias));
                    }
                    l.DrawInstanced(3 * 64, 1, 0, 0);
                }
                l.ResourceBarrier(&[transition(&self.depth, D3D12_RESOURCE_STATE_DEPTH_WRITE, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                let to = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&back),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: place },
                };
                let from = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&self.depth),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                };
                l.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                l.ResourceBarrier(&[transition(&self.depth, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_DEPTH_WRITE)]);
            });
            let bytes = std::slice::from_raw_parts(mapped(&back).unwrap() as *const u8, total as usize);
            let texel = if self.depth.GetDesc().Format == DXGI_FORMAT_D16_UNORM { 2 } else { 4 };
            let (pitch, row) = (place.Footprint.RowPitch as usize, SIDE as usize * texel);
            let square = |i: usize| {
                let (x, y) = (i % self.grid[0] as usize * row, i / self.grid[0] as usize * SIDE as usize);
                (0..SIDE as usize).flat_map(|n| bytes[(y + n) * pitch + x..][..row].iter().copied()).collect()
            };
            (0..all.len()).map(square).collect()
        }
    }
}

fn made(pipelines: &Pipelines, all: &[Graphics]) -> Vec<(Arc<Made>, Graphics)> {
    all.iter()
        .map(|g| {
            let made = pipelines.get(&shape(g.clone()), false);
            assert!(made.wait(Duration::from_secs(60)).is_some(), "{:?}", made.failed());
            (made, g.clone())
        })
        .collect()
}

/// Every bias of the engine's, and ones with steps in front that it does not have today, over slopes to both sides of each clamp.
#[test]
fn a_shadow_is_the_same_to_the_bit_with_its_bias_in_the_list() {
    let Some(pack) = shapes("list-bias") else { return };
    for gpu in devices() {
        gpu.complaints();
        let ways = [false, true].map(|on| Pipelines::biased(&gpu.device, pack.clone(), 2, None, on).unwrap());
        for depth in [DXGI_FORMAT_D16_UNORM, DXGI_FORMAT_D32_FLOAT_S8X24_UINT] {
            let steps = [(3, 0.003, 1.0), (-7, -0.002, -1.5), (4096, 0.01, 0.0), (40_000, 0.5, 2.0), (0, 1.0, 0.25)];
            let mut all: Vec<_> = engines().into_iter().chain(steps).map(|bias| biased(bias, depth)).collect();
            // (One the list has no part in, between others.)
            all.insert(7, biased((0, 0.0, 0.0), depth));
            let paper = Paper::new(&gpu, depth, [6, 5]);
            let [own, lists] = [0, 1].map(|way| made(&ways[way], &all));
            let alone: HashSet<_> = lists.iter().filter(|(m, _)| m.listed).map(|(m, _)| Arc::as_ptr(m)).collect();
            assert_eq!((alone.len(), lists.iter().filter(|(m, _)| m.listed).count()), (1, all.len() - 1), "one pipeline for all of them");
            assert!(own.iter().all(|(m, _)| !m.listed));
            let [own, lists] = [own, lists].map(|made| paper.draw(&gpu, &made));
            for (i, (a, b)) in own.iter().zip(&lists).enumerate() {
                let g = &all[i].rasterizer;
                assert!(a == b, "{depth:?}: bias {} clamp {} slope {}: {} bytes differ", g.DepthBias, g.DepthBiasClamp, g.SlopeScaledDepthBias, a.iter().zip(b).filter(|(a, b)| a != b).count());
            }
            // (The test would see it if nobody had set anything.)
            let distinct: HashSet<_> = own.iter().collect();
            assert!(own.iter().enumerate().all(|(i, a)| (i == 7) == (*a == own[7])) && distinct.len() > 20, "{} pictures", distinct.len());
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }
}

#[test]
fn what_differs_in_the_bias_alone_is_one_pipeline_and_the_way_back_has_the_old_names() {
    let (Some(gpu), Some(pack)) = (Gpu::get(), shapes("list-bias-names")) else { return };
    let [before, now] = [false, true].map(|on| Pipelines::biased(&gpu.device, pack.clone(), 0, None, on).unwrap());
    let d16 = DXGI_FORMAT_D16_UNORM;
    let all: Vec<_> = engines().into_iter().map(|bias| shape(biased(bias, d16))).collect();
    let one = now.get(&all[0], false);
    assert!(one.listed);
    assert!(all.iter().all(|of| Arc::ptr_eq(&one, &now.get(of, false)) && now.listed(of) && !before.listed(of)));
    // Another state, the quad mask, and no bias at all are other ones, though all else is the same.
    let mut other = biased(engines()[0], d16);
    other.depth.DepthFunc = D3D12_COMPARISON_FUNC_GREATER;
    let none = shape(biased((0, 0.0, 0.0), d16));
    let others = [now.get(&shape(other), false), now.get(&all[0], true), now.get(&none, false), now.get(&shape(biased((1, 0.0, 1.0), d16)), false)];
    assert!(others.iter().all(|m| !Arc::ptr_eq(&one, m)));
    assert_eq!(others.each_ref().map(|m| m.listed), [true, true, false, false]);
    // Without it each has its own, under the name it always had; and what the list has no part in has that in any case.
    let old: Vec<_> = all.iter().map(|of| before.get(of, false)).collect();
    assert!(old.iter().enumerate().all(|(i, a)| !a.listed && old[..i].iter().all(|b| !Arc::ptr_eq(a, b))));
    assert_eq!(before.missing_name(&none), now.missing_name(&none));
    let names: HashSet<_> = all.iter().map(|of| before.missing_name(of)).chain([now.missing_name(&all[0]), now.missing_name(&none)]).collect();
    assert_eq!(names.len(), all.len() + 2);
    // For the next start it goes by the first that asked, which a list of the engine's descriptions knows.
    assert_eq!((one.said_as(), others[2].said_as()), (name_of(&all[0], false), name_of(&none, false)));
}

/// What recording costs of it: pipelines with their own bias set in turn, and one pipeline with a bias told behind it in turn, the way a recorder
/// goes from one shadow's pipeline to another shape's and back.
#[test]
#[ignore = "a measurement: `--release` and nothing else at work"]
fn what_a_bias_in_the_list_costs() {
    const N: usize = 200_000;
    let (Some(gpu), Some(pack)) = (Gpu::get(), shapes("list-bias-cost")) else { return };
    assert!(can(&gpu.device));
    let ways = [false, true].map(|on| Pipelines::biased(&gpu.device, pack.clone(), 2, None, on).unwrap());
    // Two shapes with the same bias: a new pipeline each time in both ways.
    let mut other = biased(engines()[0], DXGI_FORMAT_D16_UNORM);
    other.rasterizer.CullMode = D3D12_CULL_MODE_BACK;
    let shapes = [biased(engines()[0], DXGI_FORMAT_D16_UNORM), other];
    // One shape with two biases.
    let biases = [0, 6].map(|i| biased(engines()[i], DXGI_FORMAT_D16_UNORM));
    for (what, all) in [("another shape each time", &shapes), ("another bias each time", &biases)] {
        let made = [0, 1].map(|way| made(&ways[way], all));
        let mut best = [f64::MAX; 2];
        for _ in 0..12 {
            for way in [0, 1, 1, 0] {
                // SAFETY: a list of our own that is never run.
                gpu.run(|l| {
                    let (mut told, mut last) = (Told::default(), std::ptr::null());
                    let began = Instant::now();
                    for i in 0..N {
                        let (made, g) = &made[way][i & 1];
                        if last != Arc::as_ptr(made) {
                            made.set(l);
                            told.forget();
                            last = Arc::as_ptr(made);
                        }
                        if made.listed && let Some(bias) = of(g) && !told.has(bias) {
                            told.tell(l, bias);
                        }
                    }
                    best[way] = best[way].min(began.elapsed().as_secs_f64() * 1e9 / N as f64);
                });
            }
        }
        println!("{what}: {:.1} ns made into the pipeline, {:.1} ns in the list", best[0], best[1]);
    }
}

/// The same for the card: a shadow map drawn over and over, where every texel is written and where those in front keep the rest out.
#[test]
#[ignore = "a measurement: nothing else at work on the card"]
fn what_a_bias_in_the_list_costs_the_card() {
    let (Some(gpu), Some(pack)) = (Gpu::get(), shapes("list-bias-card")) else { return };
    assert!(can(&gpu.device));
    let ways = [false, true].map(|on| Pipelines::biased(&gpu.device, pack.clone(), 2, None, on).unwrap());
    let paper = Paper::new(&gpu, DXGI_FORMAT_D16_UNORM, [32, 32]);
    for (what, test) in [("all written", D3D12_COMPARISON_FUNC_ALWAYS), ("nearly all kept out", D3D12_COMPARISON_FUNC_LESS)] {
        let mut g = biased(engines()[17], DXGI_FORMAT_D16_UNORM);
        g.depth.DepthFunc = test;
        let made = [0, 1].map(|way| made(&ways[way], std::slice::from_ref(&g)));
        // (The same against itself says how much of a difference is none; one draw in sixty more, that one would be seen.)
        // SAFETY: a plain question.
        let ticks = unsafe { gpu.queue.GetTimestampFrequency() }.unwrap() as f64 / 1e6;
        let own = "made into the pipeline";
        for (which, with, times) in [
            (format!("{own} against itself"), [0, 0], [60, 60]),
            (format!("{own} against itself with a draw more"), [0, 0], [60, 61]),
            (format!("{own} against in the list"), [0, 1], [60, 60]),
            ("in the list against itself".to_owned(), [1, 1], [60, 60]),
        ] {
            let took: Vec<_> = (0..60).flat_map(|_| paper.pairs(&gpu, with.map(|way| &made[way][0]), times)).collect();
            let sorted = |mut all: Vec<f64>| {
                all.sort_by(f64::total_cmp);
                all
            };
            let more = sorted(took.iter().map(|&[a, b]| (b as f64 / a as f64 - 1.0) * 100.0).collect());
            let of = |way: usize| sorted(took.iter().map(|t| t[way] as f64 / ticks).collect());
            let at = |all: &[f64], part: usize| all[all.len() * part / 100];
            let [a, b] = [of(0), of(1)];
            println!(
                "{what}: {which}: {:+.3} % by the median of {} pairs ({:+.3} to {:+.3} for the middle half); {:.2}, {:.2} and {:.2} us against {:.2}, {:.2} and {:.2} (5th, 25th, 50th)",
                at(&more, 50), more.len(), at(&more, 25), at(&more, 75), at(&a, 5), at(&a, 25), at(&a, 50), at(&b, 5), at(&b, 25), at(&b, 50)
            );
        }
    }
}

/// What a first start does for shadows' shapes (`TEQUILA_TEST_MOST`: so many of them, 40) on one thread, with nothing on disk: the first bias of each, which
/// brings the programs, and the nineteen behind it, which the list takes the place of. (`TEQUILA_TEST_PACK`. Windows keeps what the driver makes by the
/// path of a program: a copy of this one in another place begins with nothing.)
#[test]
#[ignore = "a measurement: needs the pack and the list of the game's pipelines"]
fn what_a_first_start_is_spared() {
    use super::super::compiled::{self, Compiled, tests::folder};
    let most = std::env::var("TEQUILA_TEST_MOST").map_or(40, |n| n.parse().expect("a number"));
    let gpu = Gpu::get().expect("a card");
    let real = super::super::pack::tests::real();
    let pack = Arc::new(Pack::open(&real).unwrap());
    let mut shapes = std::collections::BTreeMap::<_, Vec<Pipeline>>::new();
    for of in created::pipelines(&real.with_extension("pipelines")).unwrap() {
        let Some(g) = of.graphics.as_ref().filter(|g| super::of(g).is_some()) else { continue };
        let bare = Pipeline { graphics: Some(Graphics { rasterizer: without(g.rasterizer), ..g.clone() }), ..of.clone() };
        shapes.entry(name_of(&bare, false)).or_default().push(of);
    }
    let every = (shapes.len() / most).max(1);
    let some: Vec<_> = shapes.values().step_by(every).take(most).collect();
    let head = compiled::card(&gpu.device).unwrap();
    for on in [false, true] {
        let dir = folder(if on { "spared-list" } else { "spared-own" });
        let kept = Compiled::open(&dir, head).unwrap();
        let mut pipelines = Pipelines::biased(&gpu.device, pack.clone(), 0, Some(kept), on).unwrap();
        let (mut first, mut rest, mut made) = (Duration::ZERO, Duration::ZERO, [0u32; 2]);
        for shape in &some {
            let began = Instant::now();
            made[0] += u32::from(pipelines.keep(&shape[0], false).unwrap());
            first += began.elapsed();
            let began = Instant::now();
            made[1] += shape[1..].iter().map(|of| u32::from(pipelines.keep(of, false).unwrap())).sum::<u32>();
            rest += began.elapsed();
        }
        assert!(pipelines.finish_writes());
        let bytes = std::fs::metadata(dir.join(compiled::CODE)).unwrap().len();
        let each = |all: Duration, n: u32| all.as_secs_f64() * 1000.0 / f64::from(n.max(1));
        println!(
            "{}: {} shapes; the first bias of each {:.1} ms ({} made); {} more made, {:.2} ms each, {:.0} ms in all; {} KiB on disk",
            if on { "in the list" } else { "made into the pipeline" }, some.len(), each(first, made[0]), made[0], made[1], each(rest, made[1]),
            rest.as_secs_f64() * 1000.0, bytes >> 10
        );
    }
}

/// How many of the engine's pipelines are left, by its list (`TEQUILA_TEST_PACK`: the pack beside it) and by what a run drew with
/// (`TEQUILA_TEST_KEPT`: its folder).
#[test]
#[ignore = "needs the list of the game's pipelines"]
fn how_many_pipelines_there_are_without_the_biases() {
    let list = super::super::pack::tests::real().with_extension("pipelines");
    let all: Vec<_> = created::pipelines(&list).unwrap().into_iter().map(|of| (of, false)).collect();
    let drawn = std::env::var_os("TEQUILA_TEST_KEPT").map(|of| super::super::ahead::met_in(&std::fs::read(std::path::Path::new(&of).join("drawn.bin")).unwrap()));
    for (what, all) in [("created", all), ("drawn with", drawn.unwrap_or_default())] {
        let (mut whole, mut shapes) = (HashSet::new(), HashMap::<_, HashSet<_>>::new());
        for (of, quad) in &all {
            let Some(g) = &of.graphics else { continue };
            whole.insert(name_of(of, *quad));
            if let Some(bias) = super::of(g) {
                let mut g = g.clone();
                g.rasterizer = without(g.rasterizer);
                let bits = [bias.bias, bias.clamp, bias.slope].map(f32::to_bits);
                shapes.entry(name_of(&Pipeline { graphics: Some(g), ..of.clone() }, *quad)).or_default().insert(bits);
            }
        }
        let listed: usize = shapes.values().map(HashSet::len).sum();
        println!(
            "{what}: {} that draw; {listed} have a bias of the list's and are {} shapes; {} are left ({:.1} % fewer)",
            whole.len(),
            shapes.len(),
            whole.len() - listed + shapes.len(),
            (listed - shapes.len()) as f64 / whole.len().max(1) as f64 * 100.0
        );
        assert!(shapes.len() <= listed);
    }
}
