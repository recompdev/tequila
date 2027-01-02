use windows::Win32::Graphics::Direct3D12::*;

use super::super::super::pack::tests::real;
use super::super::super::pipelines::tests::compiled;
use super::super::super::rays;
use super::super::super::testgpu::{Gpu, committed};
use super::*;

#[test]
fn ours_stand_in_only_for_what_binds_the_same() {
    assert!(READ.is_sorted_by(|a, b| a.0 < b.0));
    for (hash, code) in READ {
        assert!(code.starts_with(b"DXBC") && word(code, 24).unwrap() as usize == code.len(), "{hash:016x}");
        assert!(traces(code) && !declared(code).unwrap().is_empty(), "{hash:016x}");
        assert_eq!(of_with(hash, Stage::Compute, code, true).unwrap().as_ptr(), code.as_ptr());
        assert!(of_with(hash, Stage::Compute, code, false).is_none(), "off");
        assert!(of_with(hash, Stage::Pixel, code, true).is_none());
        assert!(of_with(hash ^ 1, Stage::Compute, code, true).is_none());
        assert!(of_with(hash, Stage::Compute, b"no container", true).is_none());
        let mut other = code.to_vec();
        let psv = other.windows(4).position(|w| w == b"PSV0").unwrap() + 8;
        let list = psv + 4 + word(&other, psv).unwrap() as usize;
        other[list + 8 + 8] ^= 1;
        assert!(of_with(hash, Stage::Compute, &other, true).is_none(), "another binding");
    }
}

#[path = "../../../build_normals.rs"]
#[allow(dead_code)]
mod build;

#[test]
fn a_changed_shader_is_noticed_and_line_ends_are_not() {
    let list = "334a25192fe3767d a\n334a25192fe3767d b\n";
    let with = |b: &'static [u8]| build::current(list, |p| Some(if p == "a" { b"hey".to_vec() } else { b.to_vec() }));
    assert!(with(b"hey") && with(b"hey\r") && !with(b"hex"));
    assert!(!build::current(list, |_| None) && !build::current("", |_| Some(Vec::new())));
    // And the one change there is a second program for.
    let which = |b: &'static [u8]| build::which(list, "334a24192fe374ca b\n", |p| Some(if p == "a" { b"hey".to_vec() } else { b.to_vec() }));
    assert_eq!([which(b"hey"), which(b"hex"), which(b"he")], [1, 2, 0]);
}

#[test]
fn the_program_for_147_stands_in_for_the_same() {
    let usual: &[u8] = include_bytes!("../../../shaders/programs/6d7fe7745ab9c6d8_normals.dxil");
    assert!(*LEAVES_147 != *usual && traces(LEAVES_147) && declared(LEAVES_147) == declared(usual));
}

#[test]
fn off_changes_no_name() {
    let base = named_without(None);
    assert_eq!(named_with(base, false), base);
    assert_ne!(named_with(base, true), base);
}

/// Its key turns it on long after the structures are built.
#[test]
fn vipt_can_be_turned_on_where_an_nvidia_card_traces_rays() {
    assert!(may_trace_paths(0x10de, true));
    assert!(!may_trace_paths(0x10de, false) && !may_trace_paths(0x1002, true) && !may_trace_paths(0x8086, true) && !may_trace_paths(0, true));
}

/// Nobody has settled it here: corners, as before.
#[test]
fn corners_are_kept_until_it_is_settled() {
    assert!(!kept() && !vipt_waits() && form() == Form::Corners);
    assert_eq!((Form::Corners.bytes(), Form::Corners.of(3)), (36, 3));
    assert_eq!((Form::Directions.bytes(), Form::Directions.of(3)), (8, 0x8000_0003));
}

#[test]
fn vipt_has_corners_while_it_is_on() {
    const ALL: [bool; 2] = [false, true];
    for (reads, on) in ALL.into_iter().flat_map(|a| ALL.map(|b| (a, b))) {
        assert!(ALL.iter().all(|&paths| way(false, paths, reads, on) == Way::Corners), "somebody else's programs read corners");
        assert_eq!(way(true, false, reads, on), Way::Directions { vipt_waits: false }, "a card it never runs on");
    }
    assert_eq!(ALL.map(|on| way(true, true, true, on)), [Way::AsViptIs; 2]);
    assert_eq!(ALL.map(|on| way(true, true, false, on)), [Way::Directions { vipt_waits: true }, Way::Corners]);
    assert_eq!(ALL.map(|on| form_of(Way::AsViptIs, on)), [Form::Directions, Form::Corners]);
    assert_eq!(ALL.map(|on| form_of(Way::Directions { vipt_waits: true }, on)), [Form::Directions; 2]);
    assert_eq!(ALL.map(|on| form_of(Way::Corners, on)), [Form::Corners; 2]);
}

#[test]
#[ignore = "needs the pack of the game's programs"]
fn every_one_has_its_place_in_the_real_pack() {
    let pack = Pack::open(&real()).unwrap();
    for (hash, new) in READ {
        let old = pack.second(hash, Stage::Compute, super::super::super::pack::TITLES).unwrap().unwrap();
        assert!(*old.code != *new, "{hash:016x}: the title's is another");
    }
    assert!(all_ours(&pack));
}

/// What a program sees of every triangle: its place (or none) and the direction its corners give, worked out as the six do. Behind that what VIPT sees of it.
const LOOKS: &str = concat!(
    "#define RT_NONE 4294967295u
    RWByteAddressBuffer rt_pool : register(u254, space1);
    RWByteAddressBuffer o : register(u0);
    cbuffer C : register(b0) { uint copy; };
    ",
    include_str!("../../../shaders/programs/kept_normals.hlsli"),
    "
    #define triangles rt_pool
    ",
    include_str!("../../../shaders/vipt/kept_triangle.hlsli"),
    "
    float3 unit(float3 v) { return v * rsqrt(dot(v, v)); }
    [RootSignature(\"RootConstants(num32BitConstants = 1, b0), UAV(u254, space = 1), UAV(u0)\")]
    [numthreads(64, 1, 1)] void main(uint n : SV_DispatchThreadID) {
        uint at = kept_triangle(copy, n / 512, n % 512);
        float3 d = 0;
        if (at != RT_NONE) {
            float3 a = kept_corner(at, 0);
            d = unit(cross(unit(kept_corner(at, 1) - a), unit(kept_corner(at, 2) - a)));
        }
        o.Store4(32 * n, uint4(at != RT_NONE, asuint(d)));
        float3 b, c;
        bool exact;
        bool there = keptEdges(copy, n / 512, n % 512, b, c, exact);
        float3 both = there ? cross(b, c) : 0;
        o.Store4(32 * n + 16, uint4(asuint(length(both)), asuint(both / max(length(both), 1e-30))));
    }"
);

/// Two geometries, turned and moved, are kept in both forms, and the corners as the usual program writes them, too. A program must see the same
/// triangles facing the same way, and VIPT also as large.
#[test]
fn a_program_sees_the_same_directions_in_both_forms() {
    let (Some(gpu), Some(looks)) = (Gpu::get(), compiled("cs_6_6", LOOKS)) else { return };
    let mut seed = 0x1234_5678u32;
    let mut random = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1 << 24) as f32 * 2.0 - 1.0
    };
    // Triangles from a few millimetres to metres, some flat along an axis, metres away from the middle; numbers of 16 bits.
    const ALL: [u32; 2] = [301, 512];
    let count: u32 = ALL.iter().sum();
    let mut corners = Vec::new();
    for t in 0..count {
        let size = [0.004, 0.1, 3.0][t as usize % 3];
        let middle = [random() * 20.0, random() * 20.0, random() * 20.0];
        for _ in 0..3 {
            let mut p = middle.map(|m| m + size * random());
            if t % 7 < 3 {
                p[t as usize % 7] = middle[t as usize % 7];
            }
            corners.push(p);
        }
    }
    let numbers: Vec<u16> = (0..3 * count as u16).collect();
    let source: Vec<u8> = corners.iter().flatten().flat_map(|f| f.to_le_bytes()).collect();
    let (split, numbers) = (source.len() as u64, numbers.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>());
    let from = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, split + numbers.len().next_multiple_of(4) as u64, D3D12_RESOURCE_FLAG_NONE);
    gpu.write_buffer(&from, 0, &[&source[..], &numbers, &[0; 2][..numbers.len() % 4]].concat());
    let (sin, cos) = 0.7f32.sin_cos();
    let rows = [[cos, -sin, 0.0, 5.0, sin, cos, 0.0, -3.0, 0.0, 0.0, 1.0, 2.0], [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, 9.0, 0.0, 1.0, 0.0, 0.0]];

    const PLACE: u32 = 256;
    let seen = [(include_bytes!("../../../shaders/rays_positions.dxil").as_slice(), Form::Corners), (WRITES, Form::Corners), (WRITES, Form::Directions)].map(|(writes, form)| {
        let pool = rays::own_buffer(&gpu.device, 1 << 16).unwrap();
        let out = rays::own_buffer(&gpu.device, 1 << 16).unwrap();
        gpu.write_buffer(&pool, 0, &[0xcd; 1 << 16]);
        // SAFETY: each program has its root signature; what it reads and writes lives until it has run.
        unsafe {
            let [(a, writes), (b, looks)] = [writes, &looks].map(|code| {
                let signature: ID3D12RootSignature = gpu.device.CreateRootSignature(0, code).unwrap();
                let program = rays::pipeline(&gpu.device, &signature, code).unwrap();
                (signature, program)
            });
            gpu.run(|list| {
                list.SetComputeRootSignature(&a);
                list.SetPipelineState(&writes);
                let mut first = 0;
                for (g, here) in ALL.into_iter().enumerate() {
                    let mut words = [0u32; 24];
                    words[..12].copy_from_slice(&rows[g].map(f32::to_bits));
                    words[12..].copy_from_slice(&[here, first, g as u32, form.of(2), 6, 12, 0, 3 * count, 2, 6 * first, PLACE, count]);
                    list.SetComputeRoot32BitConstants(0, 24, words.as_ptr().cast(), 0);
                    list.SetComputeRootShaderResourceView(1, from.GetGPUVirtualAddress());
                    list.SetComputeRootShaderResourceView(2, from.GetGPUVirtualAddress() + split);
                    list.SetComputeRootUnorderedAccessView(3, pool.GetGPUVirtualAddress());
                    list.SetComputeRootUnorderedAccessView(4, out.GetGPUVirtualAddress());
                    list.Dispatch(here.div_ceil(64), 1, 1);
                    first += here;
                }
            });
            gpu.run(|list| {
                list.SetComputeRootSignature(&b);
                list.SetPipelineState(&looks);
                list.SetComputeRoot32BitConstants(0, 1, (&PLACE as *const u32).cast(), 0);
                list.SetComputeRootUnorderedAccessView(1, pool.GetGPUVirtualAddress());
                list.SetComputeRootUnorderedAccessView(2, out.GetGPUVirtualAddress());
                // (A third geometry, which there is not.)
                list.Dispatch(3 * 512 / 64, 1, 1);
            });
        }
        let kept = gpu.read_buffer(&pool, 0, 1 << 16);
        // Nothing behind the last triangle is touched.
        assert_eq!(kept[PLACE as usize + 3] & 0x80 != 0, form == Form::Directions);
        let each = form.bytes() as usize;
        let end = PLACE as usize + 4 * 4 + each * count as usize;
        assert!(kept[end..].iter().all(|&b| b == 0xcd) && kept[..PLACE as usize].iter().all(|&b| b == 0xcd), "{each} bytes a triangle");
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
        gpu.read_buffer(&out, 0, 32 * 3 * 512).chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect::<Vec<_>>()
    });
    let float = |w: &[u32], i: usize| f32::from_bits(w[i]);
    let apart = |a: &[u32], b: &[u32], from: usize| (from..from + 3).map(|i| (float(a, i) - float(b, i)).powi(2)).sum::<f32>().sqrt();
    let usual = &seen[0];
    for (form, limits) in [(1, [2e-6, 2e-6, 2e-6]), (2, [8e-6, 8e-6, 0.007])] {
        // How far apart the six programs see directions at the most, and VIPT directions and sizes.
        let mut most = [0f32; 3];
        for n in 0..3 * 512usize {
            let [a, b] = [usual, &seen[form]].map(|all| &all[8 * n..8 * n + 8]);
            let there = ALL.get(n / 512).is_some_and(|&here| n % 512 < here as usize);
            assert_eq!([a[0], b[0]], [u32::from(there); 2], "triangle {n}");
            if !there {
                assert_eq!([a[4], b[4]], [0; 2], "triangle {n}");
                continue;
            }
            let now = [apart(a, b, 1), apart(a, b, 5), (float(b, 4) / float(a, 4) - 1.0).abs()];
            assert!(now.iter().all(|f| f.is_finite()), "triangle {n}: {now:?}");
            most = std::array::from_fn(|i| most[i].max(now[i]));
        }
        println!("form {form}: at most {most:?} apart");
        assert!(most.iter().zip(limits).all(|(is, limit)| *is < limit), "form {form}: {most:?}");
    }
}
