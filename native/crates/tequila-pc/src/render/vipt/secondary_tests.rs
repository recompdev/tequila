//! VIPT's passes around its paths against the forms they had before they were made quicker (`before`, as version 0.4.2 has them, but for the words that `FIX_OWN` and `FIX_PLANTS` of `shared.hlsli` read): on the same made-up
//! frame both have to leave the same, and with `TEQUILA_VIPT_TIMES=1` each says how long it took. Nothing of this needs the game, but a card and a `dxc`
//! (`--ignored`).
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::super::super::testgpu::{Gpu, committed};
use super::super::world;

const SIZE: [u32; 2] = [1707, 960];
const EVERY: [u32; 3] = [SIZE[0].div_ceil(8), SIZE[1].div_ceil(8), 1];
const SHADERS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/shaders/vipt");
const HERE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/render/vipt/before");

/// All registers any of these programs reads, each where a test puts it.
const ROOT: &str = "RootFlags(CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED), CBV(b0), \
    CBV(b128, space=1), CBV(b129, space=1), CBV(b130, space=1), CBV(b131, space=1), CBV(b134, space=1), \
    SRV(t128, space=1), SRV(t129, space=1), SRV(t130, space=1), SRV(t131, space=1), SRV(t252, space=1), \
    UAV(u247, space=1), SRV(t7), \
    DescriptorTable(SRV(t0, numDescriptors=7, flags=DESCRIPTORS_VOLATILE|DATA_VOLATILE)), \
    DescriptorTable(UAV(u0, numDescriptors=8, flags=DESCRIPTORS_VOLATILE|DATA_VOLATILE)), \
    DescriptorTable(SRV(t0, space=2, numDescriptors=64, flags=DESCRIPTORS_VOLATILE|DATA_VOLATILE)), \
    DescriptorTable(UAV(u0, space=2, numDescriptors=16, flags=DESCRIPTORS_VOLATILE|DATA_VOLATILE)), \
    StaticSampler(s0, filter=FILTER_MIN_MAG_MIP_LINEAR, addressU=TEXTURE_ADDRESS_CLAMP, addressV=TEXTURE_ADDRESS_CLAMP, addressW=TEXTURE_ADDRESS_CLAMP), \
    StaticSampler(s1, filter=FILTER_MIN_MAG_MIP_LINEAR), \
    StaticSampler(s2, filter=FILTER_MIN_MAG_MIP_LINEAR, addressU=TEXTURE_ADDRESS_CLAMP, addressV=TEXTURE_ADDRESS_CLAMP, addressW=TEXTURE_ADDRESS_CLAMP)";
/// What stands in the constants' buffer, 4 KB each: by space and register, in the order of `ROOT`.
const CONSTANTS: [u32; 11] = [0, 128, 129, 130, 131, 134, 1128, 1129, 1130, 1131, 1252];
const TABLES: [u32; 4] = [0, 8, 16, 80];
/// From here on the same views again, all to be written, for what makes the frame up (`scene.hlsl`).
const FILLS: u32 = 160;

fn dxc() -> Option<PathBuf> {
    if let Some(named) = std::env::var_os("DXC").map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(named);
    }
    let kits = PathBuf::from(std::env::var_os("ProgramFiles(x86)")?).join(r"Windows Kits\10\bin");
    std::fs::read_dir(kits).ok()?.flatten().map(|kit| kit.path().join(r"x64\dxc.exe")).filter(|p| p.is_file()).max()
}

fn compiled(dxc: &Path, file: &Path, entry: &str, defined: &[&str]) -> Vec<u8> {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let to = std::env::temp_dir().join(format!("vipt-{}-{}.dxil", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    // (The options of `build_vipt.rs`.)
    let mut call = Command::new(dxc);
    call.args(["-T", "cs_6_6", "-O3", "-Ges", "-HV", "2021", "-I", SHADERS, "-E", entry]).args(defined).arg("-Fo").arg(&to).arg(file);
    let said = call.output().unwrap();
    assert!(said.status.success(), "{} {entry}: {}", file.display(), String::from_utf8_lossy(&said.stderr));
    let code = std::fs::read(&to).unwrap();
    _ = std::fs::remove_file(to);
    code
}

/// A picture or a buffer, by where it is bound: read (`false`) or written, which space, which register.
struct View {
    written: bool,
    space: u32,
    register: u32,
    format: DXGI_FORMAT,
    /// Width, height, depth (0: no depth; no height: a buffer of so many words, raw where the format is unknown).
    size: [u32; 3],
}
const fn read(space: u32, register: u32, format: DXGI_FORMAT, size: [u32; 3]) -> View {
    View { written: false, space, register, format, size }
}
const fn write(space: u32, register: u32, format: DXGI_FORMAT, size: [u32; 3]) -> View {
    View { written: true, space, register, format, size }
}
const WHOLE: [u32; 3] = [SIZE[0], SIZE[1], 0];
const HALF4: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;
const BYTE4: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;
const KIND4: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UINT;
const ONE: DXGI_FORMAT = DXGI_FORMAT_R32_FLOAT;
const RAW: DXGI_FORMAT = DXGI_FORMAT_UNKNOWN;

struct Case<'a> {
    file: &'a str,
    entry: &'a str,
    defined: &'a [&'a str],
    groups: [u32; 3],
    views: &'a [View],
    /// Constants and small raw buffers: which of `CONSTANTS`, which word, what.
    words: &'a [(u32, usize, u32)],
    /// What `scene.hlsl` makes: the entry, and what is defined for it.
    scene: &'a [&'a str],
    /// The places of the memory where lanes add to a row in whatever order: first byte, bytes, bytes of each entry. Compared sorted.
    rows: &'a [(&'a str, usize, usize)],
}

struct Bench {
    gpu: Gpu,
    dxc: PathBuf,
    world: ID3D12Resource,
    root: ID3D12RootSignature,
    bytes: u64,
}

struct Made {
    heap: ID3D12DescriptorHeap,
    constants: ID3D12Resource,
    views: Vec<ID3D12Resource>,
    fill: ID3D12PipelineState,
}

fn transition(list: &ID3D12GraphicsCommandList7) {
    let barrier = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
    // SAFETY: a barrier for all that is written, in an open list.
    unsafe { list.ResourceBarrier(&[barrier]) };
}

impl Bench {
    fn new() -> Option<Bench> {
        let (gpu, dxc) = (Gpu::get()?, dxc()?);
        let bytes = world::size_for(world::SIZES[0]);
        let world = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        let text = std::env::temp_dir().join(format!("vipt-root-{}.hlsl", std::process::id()));
        std::fs::write(&text, format!("[RootSignature(\"{ROOT}\")] [numthreads(1, 1, 1)] void main() {{}}\n")).unwrap();
        let code = compiled(&dxc, &text, "main", &[]);
        _ = std::fs::remove_file(text);
        // SAFETY: a signature out of a whole program.
        let root = unsafe { gpu.device.CreateRootSignature(0, &code) }.unwrap();
        Some(Bench { gpu, dxc, world, root, bytes })
    }

    fn pipeline(&self, code: &[u8]) -> ID3D12PipelineState {
        let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::ManuallyDrop::new(Some(self.root.clone())),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
            ..Default::default()
        };
        // SAFETY: a whole program, which outlives the call.
        unsafe { self.gpu.device.CreateComputePipelineState(&desc) }.unwrap()
    }

    fn make(&self, case: &Case) -> Made {
        let device = &self.gpu.device;
        // SAFETY: plain creations, and writes inside what was made.
        unsafe {
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: 256,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .unwrap();
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
            let at = |i: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: heap.GetCPUDescriptorHandleForHeapStart().ptr + i as usize * step };
            let constants = committed(device, D3D12_HEAP_TYPE_UPLOAD, 4096 * CONSTANTS.len() as u64, D3D12_RESOURCE_FLAG_NONE);
            let mut p = std::ptr::null_mut();
            constants.Map(0, None, Some(&mut p)).unwrap();
            let words = std::slice::from_raw_parts_mut(p.cast::<u32>(), 1024 * CONSTANTS.len());
            words.fill(0);
            for &(of, word, value) in case.words {
                words[CONSTANTS.iter().position(|c| *c == of).unwrap() * 1024 + word] = value;
            }
            let mut views = Vec::new();
            for (i, v) in case.views.iter().enumerate() {
                let [w, h, d] = v.size;
                let slot = v.register + if v.space == 0 { TABLES[usize::from(v.written)] } else { TABLES[2 + usize::from(v.written)] };
                let made = if h == 0 {
                        let made = committed(device, D3D12_HEAP_TYPE_DEFAULT, u64::from(w) * 4, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
                    let (format, raw) = if v.format == RAW { (DXGI_FORMAT_R32_TYPELESS, 1) } else { (v.format, 0) };
                    let mut read = D3D12_SHADER_RESOURCE_VIEW_DESC {
                        Format: format,
                        ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                        ..Default::default()
                    };
                    read.Anonymous.Buffer = D3D12_BUFFER_SRV { NumElements: w, Flags: D3D12_BUFFER_SRV_FLAGS(raw), ..Default::default() };
                    let mut write = D3D12_UNORDERED_ACCESS_VIEW_DESC { Format: format, ViewDimension: D3D12_UAV_DIMENSION_BUFFER, ..Default::default() };
                    write.Anonymous.Buffer = D3D12_BUFFER_UAV { NumElements: w, Flags: D3D12_BUFFER_UAV_FLAGS(raw), ..Default::default() };
                    if v.written { device.CreateUnorderedAccessView(&made, None, Some(&write), at(slot)) } else { device.CreateShaderResourceView(&made, Some(&read), at(slot)) }
                    device.CreateUnorderedAccessView(&made, None, Some(&write), at(FILLS + i as u32));
                    made
                } else {
                    let desc = D3D12_RESOURCE_DESC {
                        Dimension: if d > 0 { D3D12_RESOURCE_DIMENSION_TEXTURE3D } else { D3D12_RESOURCE_DIMENSION_TEXTURE2D },
                        Width: w.into(),
                        Height: h,
                        DepthOrArraySize: d.max(1) as u16,
                        MipLevels: 1,
                        Format: v.format,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS | D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
                        ..Default::default()
                    };
                    let mut made: Option<ID3D12Resource> = None;
                    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
                    device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut made).unwrap();
                    let made = made.unwrap();
                    if v.written { device.CreateUnorderedAccessView(&made, None, None, at(slot)) } else { device.CreateShaderResourceView(&made, None, at(slot)) }
                    device.CreateUnorderedAccessView(&made, None, None, at(FILLS + i as u32));
                    made
                };
                views.push(made);
            }
            let fill = self.pipeline(&compiled(&self.dxc, &Path::new(HERE).join("scene.hlsl"), case.scene[0], &case.scene[1..]));
            Made { heap, constants, views, fill }
        }
    }

    /// Everything bound, for a program with our signature.
    fn bind(&self, list: &ID3D12GraphicsCommandList7, made: &Made) {
        // SAFETY: what is bound outlives the list, which is run before anything goes.
        unsafe {
            list.SetDescriptorHeaps(&[Some(made.heap.clone())]);
            list.SetComputeRootSignature(&self.root);
            let constants = made.constants.GetGPUVirtualAddress();
            for i in 0..CONSTANTS.len() as u32 {
                let at = constants + 4096 * u64::from(i);
                if CONSTANTS[i as usize] < 1000 { list.SetComputeRootConstantBufferView(i, at) } else { list.SetComputeRootShaderResourceView(i, at) }
            }
            let next = CONSTANTS.len() as u32;
            list.SetComputeRootUnorderedAccessView(next, self.world.GetGPUVirtualAddress());
            list.SetComputeRootShaderResourceView(next + 1, self.world.GetGPUVirtualAddress());
            let (start, step) = (made.heap.GetGPUDescriptorHandleForHeapStart().ptr, self.gpu.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV));
            for (i, at) in TABLES.iter().enumerate() {
                list.SetComputeRootDescriptorTable(next + 2 + i as u32, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: start + u64::from(at * step) });
            }
        }
    }

    fn fill(&self, list: &ID3D12GraphicsCommandList7, made: &Made) {
        // SAFETY: bound by `bind`.
        unsafe {
            list.SetPipelineState(&made.fill);
            list.Dispatch(EVERY[0], EVERY[1], 1);
        }
        transition(list);
    }

    fn dispatch(&self, list: &ID3D12GraphicsCommandList7, state: &ID3D12PipelineState, groups: [u32; 3]) {
        // SAFETY: bound by `bind`.
        unsafe {
            list.SetPipelineState(state);
            list.Dispatch(groups[0], groups[1], groups[2]);
        }
        transition(list);
    }

    /// What a program leaves of the frame that was made up: the memory, then each view that is written.
    fn leaves(&self, case: &Case, made: &Made, state: Option<&ID3D12PipelineState>) -> Vec<Vec<u8>> {
        self.gpu.run(|list| {
            self.bind(list, made);
            self.fill(list, made);
            if let Some(state) = state {
                self.dispatch(list, state, case.groups);
            }
        });
        let mut all = vec![self.gpu.read_buffer(&self.world, 0, self.bytes)];
        for (v, made) in case.views.iter().zip(&made.views).filter(|(v, _)| v.written) {
            let [w, h, d] = v.size;
            if h == 0 {
                all.push(self.gpu.read_buffer(made, 0, u64::from(w) * 4));
                continue;
            }
            let (d, pitch) = (d.max(1), (w * 8).next_multiple_of(256));
            let to = committed(&self.gpu.device, D3D12_HEAP_TYPE_DEFAULT, u64::from(pitch * h * d), D3D12_RESOURCE_FLAG_NONE);
            let rows = D3D12_PLACED_SUBRESOURCE_FOOTPRINT { Offset: 0, Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: v.format, Width: w, Height: h, Depth: d, RowPitch: pitch } };
            let at = |of: &ID3D12Resource, kind, what| D3D12_TEXTURE_COPY_LOCATION {
                // SAFETY: a borrowed pointer nobody releases.
                pResource: unsafe { std::mem::transmute_copy(of) },
                Type: kind,
                Anonymous: what,
            };
            let from = at(made, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 });
            let into = at(&to, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: rows });
            // SAFETY: as many rows as the buffer was made for.
            self.gpu.run(|l| unsafe { l.CopyTextureRegion(&into, 0, 0, 0, &from, None) });
            all.push(self.gpu.read_buffer(&to, 0, u64::from(pitch * h * d)));
        }
        all
    }

    /// Microseconds of each of two programs on the same frame, in turn: the middle of many.
    fn times(&self, made: &Made, run: impl Fn(&ID3D12GraphicsCommandList7, usize)) -> [f64; 2] {
        const ROUNDS: u32 = 120;
        let mut heap: Option<ID3D12QueryHeap> = None;
        let count = ROUNDS * 4;
        let read = committed(&self.gpu.device, D3D12_HEAP_TYPE_READBACK, u64::from(count) * 8, D3D12_RESOURCE_FLAG_NONE);
        // SAFETY: as many queries as the heap and the buffer have room for, read when they are done.
        unsafe {
            self.gpu.device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: count, NodeMask: 0 }, &mut heap).unwrap();
            let heap = heap.unwrap();
            self.gpu.run(|list| {
                for round in 0..ROUNDS {
                    for which in [0, 1].map(|i| i ^ (round & 1)) {
                        self.bind(list, made);
                        self.fill(list, made);
                        let at = (round * 2 + which) * 2;
                        list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, at);
                        run(list, which as usize);
                        list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, at + 1);
                    }
                }
                list.ResolveQueryData(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, count, &read, 0);
            });
            let mut p = std::ptr::null_mut();
            read.Map(0, None, Some(&mut p)).unwrap();
            let ticks = std::slice::from_raw_parts(p.cast::<u64>(), count as usize);
            let each = 1e6 / self.gpu.queue.GetTimestampFrequency().unwrap() as f64;
            [0, 1].map(|which| {
                let mut all: Vec<u64> = (0..ROUNDS as usize).map(|r| ticks[(r * 2 + which) * 2 + 1] - ticks[(r * 2 + which) * 2]).collect();
                all.sort_unstable();
                all[all.len() / 2] as f64 * each
            })
        }
    }

    /// Both forms of a program leave the same, and something.
    fn same(&self, what: &str, case: &Case) {
        let made = self.make(case);
        let of = |folder: &str| self.pipeline(&compiled(&self.dxc, &Path::new(folder).join(format!("{}.hlsl", case.file)), case.entry, case.defined));
        let (before, now) = (of(HERE), of(SHADERS));
        let untouched = self.leaves(case, &made, None);
        let [mut was, mut is] = [&before, &now].map(|state| self.leaves(case, &made, Some(state)));
        assert!(untouched != was, "{what}: {} does nothing with this frame, so it shows nothing", case.entry);
        let offsets = self.offsets(case);
        for (i, &(_, bytes, each)) in case.rows.iter().enumerate() {
            let at = offsets[i];
            for of in [&mut was, &mut is] {
                let row = &mut of[0][at..at + bytes];
                let mut entries: Vec<Vec<u8>> = row.chunks(each).map(<[u8]>::to_vec).collect();
                entries.sort_unstable();
                row.copy_from_slice(&entries.concat());
            }
        }
        // (To find out where the time goes, `TEQUILA_VIPT_TIMES=2` lets programs be tried that leave something else.)
        let looks = std::env::var("TEQUILA_VIPT_TIMES").is_ok_and(|v| v == "2");
        for (i, (was, is)) in was.iter().zip(&is).enumerate().filter(|_| !looks) {
            if was != is {
                let wrong: Vec<usize> = was.chunks(4).zip(is.chunks(4)).enumerate().filter(|(_, (a, b))| a != b).map(|(at, _)| at * 4).collect();
                let show: Vec<String> = wrong.iter().take(8).map(|&at| format!("{at}: {:02x?} {:02x?}", &was[at..at + 4], &is[at..at + 4])).collect();
                panic!("{what}: {} words of output {i} are not as they were: {show:#?}", wrong.len());
            }
        }
        let changed = untouched.iter().zip(&is).map(|(a, b)| a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| a != b).count()).sum::<usize>();
        print!("{what}: the same, {changed} words written");
        self.end(&made, |list, which| self.dispatch(list, [&before, &now][which], case.groups));
    }

    /// How long both took, if that is asked for, and that Direct3D has nothing against it.
    fn end(&self, made: &Made, run: impl Fn(&ID3D12GraphicsCommandList7, usize)) {
        if std::env::var("TEQUILA_VIPT_TIMES").is_ok_and(|v| v == "1" || v == "2") {
            let [before, now] = self.times(made, run);
            print!("; {before:.1} us before, {now:.1} us now ({:+.1} %)", (now / before - 1.0) * 100.0);
        }
        println!();
        let said = self.gpu.complaints();
        assert!(said.is_empty(), "{said:#?}");
    }

    /// Where the sources put what `rows` names.
    fn offsets(&self, case: &Case) -> Vec<usize> {
        if case.rows.is_empty() {
            return Vec::new();
        }
        let text = std::env::temp_dir().join(format!("vipt-at-{}.hlsl", std::process::id()));
        let stores: String = case.rows.iter().enumerate().map(|(i, (at, ..))| format!("world.Store({}u, {at});", i * 4)).collect();
        std::fs::write(&text, format!("#include \"shared.hlsli\"\nRWByteAddressBuffer world : register(u247, space1);\n[numthreads(1, 1, 1)] void main() {{ {stores} }}\n")).unwrap();
        let state = self.pipeline(&compiled(&self.dxc, &text, "main", &[]));
        _ = std::fs::remove_file(text);
        let made = self.make(&Case { rows: &[], views: &[], words: &[], ..*case });
        self.gpu.run(|list| {
            self.bind(list, &made);
            self.dispatch(list, &state, [1, 1, 1]);
        });
        self.gpu.read_buffer(&self.world, 0, case.rows.len() as u64 * 4).chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize).collect()
    }
}

const INSTEAD: [View; 7] = [
    read(2, 12, KIND4, WHOLE),
    read(2, 5, KIND4, WHOLE),
    read(2, 6, HALF4, WHOLE),
    write(2, 6, HALF4, WHOLE),
    write(2, 7, ONE, WHOLE),
    write(2, 4, ONE, WHOLE),
    write(2, 5, HALF4, WHOLE),
];
/// The size of the picture as the constants of most of the engine's passes have it: which buffer, in which row.
fn sized(of: u32, row: usize) -> [(u32, usize, u32); 4] {
    let [w, h] = SIZE.map(|n| n as f32);
    [w, h, 1.0 / w, 1.0 / h].map(f32::to_bits).iter().enumerate().map(|(i, v)| (of, row * 4 + i, *v)).collect::<Vec<_>>().try_into().unwrap()
}

#[test]
#[ignore = "for a card: compiles and compares every program of these twice, minutes in all"]
fn light_and_cones_are_left_the_same() {
    let Some(bench) = Bench::new() else { return };
    let scale = [(1128, 19, 1f32.to_bits()), (1128, 20, 1f32.to_bits())];
    for (packed, tight) in [(1, 1), (0, 0)] {
        for scene in [&["insteadScene"][..], &["insteadScene", "-DHALF_SHOWN", "-DCUT_TOO"]] {
            let words: Vec<_> = sized(128, 1).into_iter().chain(scale).chain([(128, 11, packed), (131, 168, tight)]).collect();
            bench.same(&format!("light {packed} {}", scene.len()), &Case { file: "instead", entry: "putLight", defined: &["-DLIGHT"], groups: EVERY, views: &INSTEAD, words: &words, scene, rows: &[] });
        }
    }
    bench.same("cones", &Case { file: "instead", entry: "wideCone", defined: &["-DCONE"], groups: EVERY, views: &[write(2, 0, BYTE4, WHOLE)], words: &[], scene: &["coneScene"], rows: &[] });
}

#[test]
#[ignore = "for a card: compiles and compares every program of these twice, minutes in all"]
fn surfaces_are_taken_over_the_same() {
    let Some(bench) = Bench::new() else { return };
    let f = f32::to_bits;
    let (b, map) = (&["-DGATHER_B"][..], [256, 256, 0]);
    for (form, [depth, other, normal, bent, low, high, kinds, layer]) in [(&[][..], [3, 5, 6, 11, 9, 10, 14, 16]), (b, [4, 6, 12, 16, 13, 14, 20, 22])] {
        let views = [
            read(2, depth, ONE, WHOLE),
            read(2, other, ONE, WHOLE),
            read(2, normal, BYTE4, WHOLE),
            read(2, bent, BYTE4, WHOLE),
            read(2, low, BYTE4, map),
            read(2, high, BYTE4, map),
            read(2, 7, KIND4, WHOLE),
            read(2, kinds, KIND4, WHOLE),
            read(2, layer, BYTE4, WHOLE),
        ];
        for other in [0, 1] {
            let [w, h] = SIZE.map(|n| n as f32);
            // The view: how depth is meant, its axes, its size. The woods: slope, start, how high, how soon; how high the ground is, where on the map.
            let view = [(2, 0.1), (3, 0.0), (4, 1.0), (7, 0.1), (8, 0.6), (9, 0.2), (10, 1.0), (17, w), (18, h), (19, 1.0 / w), (20, 1.0 / h)].map(|(at, v)| (1128, at, f(v)));
            let woods = [(1129, 486, 0.004), (1129, 487, -0.1), (1129, 488, 20.0), (1129, 489, 1.5), (1129, 493, 0.3), (1129, 494, 0.4), (1129, 495, 0.5), (1129, 497, 1.0)];
            let map = [(1130, 436, -3.0), (1130, 439, 9.0), (1130, 440, 0.002), (1130, 441, 0.002), (1130, 443, 0.5), (1130, 444, 0.5)];
            let rest = woods.into_iter().chain(map).map(|(of, at, v)| (of, at, f(v)));
            let words: Vec<_> = sized(128, 1).into_iter().chain(view).chain(rest).chain([(128, 81, other)]).collect();
            for scene in [&["gatherScene"][..], &["gatherScene", "-DNO_MIRRORS"]] {
                bench.same(&format!("surfaces {} {other} {}", form.len(), scene.len()), &Case { file: "gather", entry: "gbufferFull", defined: form, groups: EVERY, views: &views, words: &words, scene, rows: &[] });
            }
        }
    }
}

#[test]
#[ignore = "for a card: compiles and compares every program of these twice, minutes in all"]
fn the_same_lamps_are_lit() {
    let Some(bench) = Bench::new() else { return };
    let views = [
        read(2, 2, RAW, [1024, 0, 0]),
        read(2, 10, ONE, [1_572_864, 0, 0]),
    ];
    bench.same("which lamps", &Case { file: "lamps", entry: "lampsMask", defined: &[], groups: [64, 1, 1], views: &views, words: &[], scene: &["lampsScene"], rows: &[] });
}

#[test]
#[ignore = "for a card: compiles and compares every program of these twice, minutes in all"]
fn the_title_leaves_the_same_lamps_to_us() {
    let Some(bench) = Bench::new() else { return };
    let lights = || read(2, 0, RAW, [1024 * 128, 0, 0]);
    let defined = &["-DLAMPS", "-DTABLES"][..];
    bench.same("known lamps", &Case { file: "instead", entry: "lampsKnown", defined, groups: [16, 1, 1], views: &[lights()], words: &[], scene: &["knownScene"], rows: &[("OFF_GONE", 4096, 16)] });
    bench.same("the same lamps", &Case { file: "instead", entry: "lampsSame", defined: &["-DSAME"], groups: [4, 1, 1], views: &[], words: &[], scene: &["sameScene"], rows: &[] });
}
