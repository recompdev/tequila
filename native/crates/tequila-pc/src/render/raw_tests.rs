//! Which switches turn it on, what is kept of the rays, and its three programs on the card.
use super::super::rr::View;
use super::super::testgpu::{Gpu, committed};
use super::*;

const PITCH: u32 = 256;

#[test]
fn the_variable_goes_before_the_setting_and_the_other_only_takes_it_back() {
    let on = |title, raw, setting| wants(title, raw, setting).0;
    assert!(!on(None, None, false) && on(None, None, true));
    assert!(on(Some("beer"), None, false) && on(Some(" BEER "), Some("1"), false) && on(Some("beer"), Some("arm"), false));
    assert!(!on(Some("0"), None, true) && !on(Some("off"), None, true) && on(Some(""), Some(""), true));
    // (By itself it does nothing.)
    assert!(!on(None, Some("1"), false));
    assert!(!on(None, Some("0"), true) && !on(Some("beer"), Some("off"), true));
    // What is not known is said, and stays off.
    let (is, why) = wants(Some("wine"), None, true);
    assert!(!is && why.unwrap().contains("wine"));
    assert_eq!(wants(Some("off"), Some("0"), true), (false, None));
}

#[test]
fn every_program_has_its_form_and_one_two() {
    let all = forms();
    assert_eq!(all.len(), 6);
    assert_eq!(all.iter().filter(|(hash, _)| *hash == MATERIAL).map(|(_, form)| *form).collect::<Vec<_>>(), [REFLECTIONS, TITLES]);
}

#[test]
fn raw_ray_tracing_requires_enough_card_memory_unless_forced() {
    const GIB: u64 = 1 << 30;
    const MIB: u64 = 1 << 20;
    assert!(!rr::enough_card_for_raw(6767 * MIB, false));
    assert!(!rr::enough_card_for_raw(8 * GIB, false));
    assert!(rr::enough_card_for_raw(6767 * MIB, true));
    assert!(rr::enough_card_for_raw(10 * GIB, false));
    assert!(rr::enough_card_for_raw(0, false));
}

/// (`TEQUILA_TEST_PACK`.)
#[test]
fn the_pack_has_every_form() {
    let file = super::super::pack::tests::real();
    if !file.exists() {
        return;
    }
    let pack = Pack::open(&file).unwrap();
    for (hash, form) in forms() {
        assert!(matches!(pack.second(hash, Stage::Compute, form), Some(Ok(_))), "{hash:016x} form {form}");
    }
}

/// The card's driver takes every program of these forms, as the renderer makes them. (`TEQUILA_TEST_PACK`.)
#[test]
fn the_card_takes_every_form() {
    let file = super::super::pack::tests::real();
    let Some(gpu) = Gpu::get().filter(|_| file.exists()) else { return };
    let pack = Arc::new(Pack::open(&file).unwrap());
    let pipelines = super::super::pipelines::Pipelines::new(&gpu.device, pack, 4).unwrap();
    let all = [forms(), super::super::raw_shadows::all()].concat();
    let made = |hash, form| {
        let made = pipelines.get(&super::super::desc::Pipeline::compute(hash, form), false);
        assert!(made.wait(std::time::Duration::from_secs(120)).is_some(), "{hash:016x} form {form}: {:?}", made.failed());
        made
    };
    for &(hash, form) in &all {
        // (What goes through more groups than the card runs in a row does so in this form too.)
        let told = |form| super::super::parts::told(&made(hash, form).plan);
        assert_eq!(told(form), told(0), "{hash:016x} form {form}");
    }
    // As the recorder asks for them.
    let programs = Programs::new(pipelines, Box::new(super::super::device::described), std::time::Duration::ZERO).with_seconds(&all);
    let there = || all.iter().all(|&(hash, form)| programs.second(hash, form).is_some());
    let began = Instant::now();
    while !there() && began.elapsed().as_secs() < 120 {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(there() && programs.second(OPAQUE, TITLES).is_none());
}

#[test]
fn rays_are_kept_for_a_few_pictures() {
    let Some(gpu) = Gpu::get() else { return };
    let mut frames = Frames { pending: None, words: None, traces: Vec::new(), left: Vec::new() };
    let first = frames.place_trace(&gpu.device, [8, 8], 1, 10).unwrap();
    assert_eq!(frames.place_trace(&gpu.device, [8, 8], 1, 11).unwrap(), first);
    // Another size of the same picture takes its place.
    assert_ne!(frames.place_trace(&gpu.device, [4, 4], 1, 12).unwrap(), first);
    assert_eq!((frames.traces.len(), frames.left.len()), (1, 2));
    for depth in 2..=5 {
        frames.place_trace(&gpu.device, [8, 8], depth, 12 + u64::from(depth)).unwrap();
    }
    // The oldest is gone.
    assert_eq!(frames.traces.len(), PICTURES);
    assert!(frames.traces.iter().all(|t| t.depth != 1));
    let words = frames.place_words(&gpu.device, [8, 8], 1).unwrap();
    assert_eq!(frames.place_words(&gpu.device, [8, 8], 2).unwrap(), words);
    assert_ne!(frames.place_words(&gpu.device, [8, 4], 3).unwrap(), words);
}

/// A texture at home with these texels, row by row.
fn tex(gpu: &Gpu, size: [u32; 2], format: DXGI_FORMAT, texels: &[&[u8]]) -> ID3D12Resource {
    let made = texture(&gpu.device, size, format).unwrap();
    let mut rows = vec![0u8; (PITCH * size[1]) as usize];
    for (i, texel) in texels.iter().enumerate() {
        let (x, y) = (i % size[0] as usize, i / size[0] as usize);
        rows[y * PITCH as usize + x * texel.len()..][..texel.len()].copy_from_slice(texel);
    }
    let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, rows.len() as u64, D3D12_RESOURCE_FLAG_NONE);
    gpu.write_buffer(&buffer, 0, &rows);
    gpu.copy_rows(&made, &buffer, format, size, PITCH, true);
    made
}

fn all_of(gpu: &Gpu, size: [u32; 2], format: DXGI_FORMAT, texel: &[u8]) -> ID3D12Resource {
    tex(gpu, size, format, &vec![texel; (size[0] * size[1]) as usize])
}

/// Its texels, of `N` bytes each.
fn texels<const N: usize>(gpu: &Gpu, t: &ID3D12Resource, format: DXGI_FORMAT, size: [u32; 2]) -> Vec<[u8; N]> {
    let len = u64::from(PITCH * size[1]);
    let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, len, D3D12_RESOURCE_FLAG_NONE);
    gpu.copy_rows(t, &buffer, format, size, PITCH, false);
    let rows = gpu.read_buffer(&buffer, 0, len);
    let row = |y: u32| rows[(y * PITCH) as usize..].chunks_exact(N).take(size[0] as usize);
    (0..size[1]).flat_map(|y| row(y).map(|t| t.try_into().unwrap())).collect()
}

fn words(gpu: &Gpu, t: &ID3D12Resource, size: [u32; 2]) -> Vec<u32> {
    texels::<4>(gpu, t, WORDS, size).into_iter().map(u32::from_le_bytes).collect()
}

fn buffer(gpu: &Gpu, bytes: &[u8]) -> ID3D12Resource {
    let made = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes.len() as u64, D3D12_RESOURCE_FLAG_NONE);
    gpu.write_buffer(&made, 0, bytes);
    made
}

fn va(buffer: &ID3D12Resource) -> u64 {
    // SAFETY: a plain query.
    unsafe { buffer.GetGPUVirtualAddress() }
}

/// 1.0 and 4.0 in all colours, as the engine packs light.
const ONE: u32 = 0x8402_0100;
const FOUR: u32 = 0x9402_0100;
const UNTOUCHED: u32 = 0x1234_5678;
/// 1.0 in all colours of `R11G11B10_FLOAT`.
const LIT: u32 = 0x3c0 | 0x3c0 << 11 | 0x1e0 << 22;
const HDR: DXGI_FORMAT = DXGI_FORMAT_R11G11B10_FLOAT;
/// A ray that was traced, one that was found in the picture before, and none.
const RAY: u32 = 0x8000_0000;
const FILLED: u32 = 0xa000_0000;
const NONE: u32 = u32::MAX;

fn counts(gpu: &Gpu, groups: [u32; 3]) -> ID3D12Resource {
    buffer(gpu, &groups.map(u32::to_le_bytes).concat())
}

#[test]
fn even_light_stays_as_bright_as_the_scales_say() {
    let Some(gpu) = Gpu::get() else { return };
    make_passes(&gpu.device).unwrap();
    let size = [40, 24];
    let samples = all_of(&gpu, size, HDR, &LIT.to_le_bytes());
    let surfaces = all_of(&gpu, size, DXGI_FORMAT_R8G8B8A8_UNORM, &[0xff, 0x08, 0x80, 0x40]);
    let exposure = all_of(&gpu, [1, 1], DXGI_FORMAT_R32_FLOAT, &1f32.to_le_bytes());
    let scales = buffer(&gpu, &[2f32, 2.0].map(f32::to_le_bytes).concat());
    let mut frame = vec![0u8; 0x1a0];
    for (at, v) in [(0x190, 1f32), (0x90, 1.0), (0x74, 8.0)] {
        frame[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    let frame = buffer(&gpu, &frame);
    // One ray for a pixel, and one for four; the last column was found in the picture, the first has none.
    for grid in [size, half(size)] {
        let last = grid[0] - 1;
        let rays: Vec<[u8; 4]> = (0..grid[0] * grid[1]).map(|i| if i % grid[0] == last { FILLED } else if i % grid[0] == 0 { NONE } else { RAY }.to_le_bytes()).collect();
        let rays = tex(&gpu, grid, WORDS, &rays.iter().map(|w| &w[..]).collect::<Vec<_>>());
        for (groups, two) in [(None, true), (Some([3, 2, 1]), false), (Some([0, 2, 1]), true)] {
            let outputs = [0, 1].map(|_| all_of(&gpu, size, WORDS, &UNTOUCHED.to_le_bytes()));
            let counted = groups.map(|g| counts(&gpu, g));
            let what = Energy {
                reads: [(&samples, HDR), (&rays, WORDS), (&surfaces, DXGI_FORMAT_R8G8B8A8_UNORM), (&exposure, DXGI_FORMAT_R32_FLOAT)],
                writes: [(&outputs[0], WORDS), (&outputs[usize::from(two)], WORDS)],
                scales: va(&scales),
                frame: va(&frame),
                counted: counted.as_ref().map(va),
                size,
                half: grid != size,
            };
            gpu.run(|list| energy(&gpu.device, list, &what).unwrap());
            let got = outputs.each_ref().map(|t| words(&gpu, t, size));
            if groups.is_some_and(|g| g.contains(&0)) {
                assert!(got.iter().flatten().all(|&w| w == UNTOUCHED));
                continue;
            }
            let step = size[0] / grid[0];
            for (i, &word) in got[0].iter().enumerate() {
                let x = i as u32 % size[0] / step;
                // (Where no ray went the engine's sample stays as it was.)
                let expected = if x == last { 0 } else if x == 0 { ONE } else { FOUR };
                let close = |a: u32, b: u32| a >> 27 == b >> 27 && (0..3).all(|c| (a >> (9 * c) & 511).abs_diff(b >> (9 * c) & 511) <= 1);
                assert!(if expected == 0 { word & 0x7ff_ffff == 0 } else { close(word, expected) }, "{grid:?} {i}: {word:08x}, not {expected:08x}");
            }
            assert!(if two { got[1] == got[0] } else { got[1].iter().all(|&w| w == UNTOUCHED) });
        }
    }
    assert!(gpu.complaints().is_empty(), "{:?}", gpu.complaints());
}

#[test]
fn a_layer_is_written_where_it_has_samples() {
    let Some(gpu) = Gpu::get() else { return };
    make_passes(&gpu.device).unwrap();
    let size = [4, 1];
    let texel = |v: [u16; 3]| [v[0], v[1], v[2], 0].map(u16::to_le_bytes).concat();
    // One, one that is nobody's, one that is no number, and one again.
    let colours = [[0x3c00; 3], [0x3c00; 3], [0x7e00, 0x3c00, 0x3c00], [0x3c00; 3]].map(texel);
    let samples = tex(&gpu, size, DXGI_FORMAT_R16G16B16A16_FLOAT, &colours.each_ref().map(|c| &c[..]));
    let owners = [RAY, NONE, RAY, 0].map(u32::to_le_bytes);
    let owners = tex(&gpu, size, WORDS, &owners.each_ref().map(|c| &c[..]));
    let nothing = buffer(&gpu, &[0; 16]);
    for (groups, writes) in [(None, true), (Some([1, 1, 1]), true), (Some([1, 0, 1]), false)] {
        let outputs = [0, 1].map(|_| all_of(&gpu, size, WORDS, &UNTOUCHED.to_le_bytes()));
        let counted = groups.map(|g| counts(&gpu, g));
        let [a, b] = [0, 1].map(|i: usize| (&outputs[i], WORDS));
        let reads = [(&samples, DXGI_FORMAT_R16G16B16A16_FLOAT), (&owners, WORDS)];
        gpu.run(|list| layer(&gpu.device, list, reads, [a, b], size, counted.as_ref().map(va), va(&nothing)).unwrap());
        for t in &outputs {
            let got = words(&gpu, t, size);
            if writes {
                assert_eq!((got[0], got[1], got[2] & 0x7ff_ffff, got[3]), (ONE, UNTOUCHED, 0, ONE));
            } else {
                assert_eq!(got, [UNTOUCHED; 4]);
            }
        }
    }
    assert!(gpu.complaints().is_empty(), "{:?}", gpu.complaints());
}

/// A camera at nought that looks along the axes.
fn view() -> View {
    let mut words = [0f32; 512];
    for i in 0..4 {
        (words[5 * i], words[32 + 5 * i]) = (1.0, 1.0);
    }
    (words[16], words[21], words[27], words[30]) = (1.0, 1.0, -1.0, 0.1);
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    View::of(bytes[..super::rr::VIEW].try_into().unwrap()).unwrap()
}

/// The numbers are those of Tequila's own test of this program (`rrraw_distance_fill_rejects_bad_normals_and_maps_sky`).
#[test]
fn how_far_light_went_is_what_the_rays_say() {
    const FAR: DXGI_FORMAT = DXGI_FORMAT_R16_FLOAT;
    const FACING: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;
    let Some(gpu) = Gpu::get() else { return };
    make_passes(&gpu.device).unwrap();
    let size = [7, 1];
    let hits = [0u16, 0x4000, 0, 0x4a00, 0, 0xbc00, 0].map(|h| [h, 0].map(u16::to_le_bytes).concat());
    let owners = [NONE, RAY, FILLED, RAY, NONE, RAY, RAY].map(u32::to_le_bytes);
    let up = [0u16, 0, 0x3c00, 0];
    let normals = [[0; 4], [0x3c00, 0, 0, 0], up, up, up, up, up].map(|n: [u16; 4]| n.map(u16::to_le_bytes).concat());
    let normals = tex(&gpu, size, FACING, &normals.each_ref().map(|n| &n[..]));
    let depth = all_of(&gpu, size, DXGI_FORMAT_R32_FLOAT, &0.01f32.to_le_bytes());
    let trace = [tex(&gpu, size, TRACED[0], &hits.each_ref().map(|n| &n[..])), tex(&gpu, size, TRACED[1], &owners.each_ref().map(|n| &n[..]))];
    held(&FRAMES).traces = vec![Kept { textures: trace, size, depth: 77, frame: 100 }];
    let camera = view();
    let does = |of: u32, camera: Option<&View>, jitter: [f32; 2], now: u64| {
        let out = all_of(&gpu, size, FAR, &0x1234u16.to_le_bytes());
        gpu.run(|l| distance(&gpu.device, l, (&normals, FACING), ((&depth, DXGI_FORMAT_R32_FLOAT), of), (&out, FAR), (camera, jitter), size, now).unwrap());
        texels::<2>(&gpu, &out, FAR, size).into_iter().map(u16::from_le_bytes).collect::<Vec<_>>()
    };
    let left = [0x1234; 7];
    // As the engine's own reflections go, nothing is done.
    GOES.store(false, Relaxed);
    assert_eq!(does(77, Some(&camera), [0.0; 2], 100), left);
    GOES.store(true, Relaxed);
    let known = does(77, Some(&camera), [0.0; 2], 101);
    let moved = does(77, Some(&camera), [0.4, 0.0], 101);
    let others = [does(78, Some(&camera), [0.0; 2], 101), does(77, None, [0.0; 2], 101), does(77, Some(&camera), [0.0; 2], 101 + FRESH)];
    GOES.store(false, Relaxed);
    held(&FRAMES).traces.clear();
    assert_eq!(known, [0x7bff, 0x4000, 0x4a00, 0x4a00, 0, 0x7bff, 0x7bff]);
    // Another camera than the picture's: only the sky is known.
    assert_eq!(moved, [0x7bff, 0, 0, 0, 0, 0, 0]);
    // Another picture's rays, no camera, too long ago: what the engine's filter left stays.
    assert!(others.iter().all(|o| *o == left), "{others:x?}");
    assert!(gpu.complaints().is_empty(), "{:?}", gpu.complaints());
}
