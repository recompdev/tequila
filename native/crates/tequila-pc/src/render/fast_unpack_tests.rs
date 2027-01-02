// SPDX-License-Identifier: GPL-3.0-or-later
//! LZ4 and GDeflate through DirectStorage itself, side by side: the same texels, which of the card's queues work for them, and the files they are in.
//! `LARP_PC_DSTORAGE_DIR` names the folder of dstorage.dll and dstoragecore.dll 1.4.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{
    AtomicBool, AtomicU64, AtomicUsize,
    Ordering::{Acquire, Relaxed, Release},
};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::Win32::System::Memory::{PAGE_PROTECTION_FLAGS, PAGE_READWRITE, VirtualProtect};
use windows::core::{Interface, s};

use super::fast_codec::{Encoder, Format};
use super::fast_codec_bench::{Level, sample};
use super::gdeflate_loader::{Region, dstorage_dir, test_direct_open};
use super::testgpu::{Gpu, committed, texture_2d};

const BOTH: [Format; 2] = [Format::GDeflate, Format::Lz4];

/// Counts what every queue of the process is given, DirectStorage's own too, by the queue's kind.
mod queues {
    use super::*;

    type Execute = unsafe extern "system" fn(*mut c_void, u32, *const *mut c_void);
    static WAS: AtomicUsize = AtomicUsize::new(0);
    static SENT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

    unsafe extern "system" fn execute(this: *mut c_void, n: u32, lists: *const *mut c_void) {
        // SAFETY: called as the function it stands for, on a live queue; `WAS` is that function.
        unsafe {
            if let Some(queue) = ID3D12CommandQueue::from_raw_borrowed(&this) {
                SENT[queue.GetDesc().Type.0 as usize & 3].fetch_add(1, Relaxed);
            }
            std::mem::transmute::<usize, Execute>(WAS.load(Acquire))(this, n, lists);
        }
    }

    pub(super) fn count(device: &ID3D12Device) {
        for kind in [D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_LIST_TYPE_COMPUTE, D3D12_COMMAND_LIST_TYPE_COPY] {
            // SAFETY: the table of functions of a queue, all of which have the same one; one entry is exchanged for a function of its type.
            unsafe {
                let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() }).unwrap();
                // (`ExecuteCommandLists` is the eleventh.)
                let slot = (*queue.as_raw().cast::<*mut usize>()).add(10);
                if *slot == execute as *const () as usize {
                    continue;
                }
                let was = WAS.swap(*slot, Release);
                assert!(was == 0 || was == *slot, "the queues' functions differ by kind");
                let mut access = PAGE_PROTECTION_FLAGS::default();
                VirtualProtect(slot.cast(), 8, PAGE_READWRITE, &mut access).unwrap();
                *slot = execute as *const () as usize;
                VirtualProtect(slot.cast(), 8, access, &mut access).unwrap();
            }
        }
    }

    /// Direct, compute, copy.
    pub(super) fn sent() -> [u64; 3] {
        [0, 2, 3].map(|n| SENT[n].load(Relaxed))
    }
}

fn since(then: [u64; 3]) -> [u64; 3] {
    let now = queues::sent();
    [0, 1, 2].map(|n| now[n] - then[n])
}

/// A file that goes when this does.
struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Temp {
        Temp(std::env::temp_dir().join(format!("tequila-fast-{}-{name}", std::process::id())))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// All levels in one file, each on a page of its own as in the store.
fn packed(format: Format, levels: &[Level], path: &Path) -> Vec<Region> {
    let mut encoder = Encoder::open(format, &dstorage_dir().unwrap()).expect("DirectStorage's codec");
    let (mut file, mut regions) = (Vec::new(), Vec::new());
    for level in levels {
        let stored = encoder.compress(&level.raw, -1).unwrap();
        regions.push(Region { file: 0, offset: file.len() as u64, stored: stored.len() as u32, raw: level.raw.len() as u32 });
        file.extend(stored);
        file.resize(file.len().next_multiple_of(4096), 0);
    }
    std::fs::write(path, file).unwrap();
    regions
}

fn holds(gpu: &Gpu, texture: &ID3D12Resource, level: &Level) -> bool {
    let back = committed(&gpu.device, D3D12_HEAP_TYPE_READBACK, level.rows.bytes(), D3D12_RESOURCE_FLAG_NONE);
    gpu.copy_rows(texture, &back, DXGI_FORMAT(level.format as i32), level.size, level.rows.pitch, false);
    let mut at = std::ptr::null_mut();
    // SAFETY: the whole of a mapped buffer that the card is done with.
    let there = unsafe {
        back.Map(0, None, Some(&mut at)).unwrap();
        std::slice::from_raw_parts(at.cast::<u8>(), level.rows.bytes() as usize)
    };
    let (pitch, row) = (level.rows.pitch as usize, level.rows.row as usize);
    (0..level.rows.rows as usize).all(|n| there[n * pitch..][..row] == level.raw[n * pitch..][..row])
}

fn texture(gpu: &Gpu, level: &Level) -> ID3D12Resource {
    texture_2d(&gpu.device, level.size[0].into(), level.size[1], 1, level.format)
}

/// The game's own textures where it is there: with either codec every texel is what it was. For GDeflate the card's compute queue works; for LZ4
/// neither that nor the direct one gets anything, and a queue that copies can do nothing but copy.
#[test]
#[ignore = "needs DirectStorage 1.4 (LARP_PC_DSTORAGE_DIR) and a card"]
fn lz4_brings_the_texels_gdeflate_brings_and_the_card_only_copies() {
    let gpu = Gpu::get().expect("a card");
    queues::count(&gpu.device);
    let (levels, _, real) = sample(48 << 20);
    println!("{} levels, {}", levels.len(), if real { "the game's" } else { "made up" });
    for format in BOTH {
        let file = Temp::new(format.name());
        let regions = packed(format, &levels, &file.0);
        let before = queues::sent();
        let wire = test_direct_open(&gpu.device, format).unwrap();
        let textures: Vec<_> = levels.iter().map(|l| texture(&gpu, l)).collect();
        for (batch, n) in (0..levels.len()).step_by(200).enumerate() {
            for i in n..(n + 200).min(levels.len()) {
                wire.request(&file.0, regions[i], &textures[i], 0).unwrap();
            }
            wire.close(batch as u32, batch as u64 + 1);
            wire.wait(batch as u64 + 1);
            assert!(wire.status(batch as u32) >= 0, "{format:?}: {:#010x}", wire.status(batch as u32));
        }
        let [direct, compute, copy] = since(before);
        println!("{}: lists for the direct queue {direct}, for compute {compute}, for copies {copy}{}", format.name(), wire.said());
        match format {
            Format::GDeflate => assert!(compute + direct > 0, "what is counted is what the card does"),
            Format::Lz4 => assert_eq!((direct, compute, copy > 0), (0, 0, true)),
        }
        assert_eq!(wire.held(), 0);
        drop(wire);
        for (n, (level, texture)) in levels.iter().zip(&textures).enumerate() {
            assert!(holds(&gpu, texture, level), "{format:?}: level {n}, {:?} of format {}", level.size, level.format);
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }
}

/// One batch over far more files than are kept open, while somebody else tries to remove them all: every byte comes, and the files can go once the
/// batch is over. Files that are gone are refused where they are asked for.
#[test]
#[ignore = "needs DirectStorage 1.4 (LARP_PC_DSTORAGE_DIR) and a card"]
fn files_under_gdeflate_and_lz4_batches_outlive_their_eviction() {
    const FILES: usize = 200;
    let gpu = Gpu::get().expect("a card");
    let (levels, ..) = sample(48 << 20);
    let some: Vec<&Level> = levels.iter().filter(|l| l.raw.len() >= 16 << 10).collect();
    for format in BOTH {
        let wire = test_direct_open(&gpu.device, format).unwrap();
        let (files, regions): (Vec<Temp>, Vec<Region>) = (0..FILES)
            .map(|n| {
                let file = Temp::new(&format!("{}-{n}", format.name()));
                let region = packed(format, std::slice::from_ref(some[n % some.len()]), &file.0)[0];
                (file, region)
            })
            .unzip();
        let textures: Vec<_> = (0..FILES).map(|n| texture(&gpu, some[n % some.len()])).collect();
        for n in 0..FILES {
            wire.request(&files[n].0, regions[n], &textures[n], 0).unwrap();
        }
        assert!(wire.held() >= FILES);
        let over = AtomicBool::new(false);
        let gone = std::thread::scope(|s| {
            let evict = s.spawn(|| {
                let mut gone = 0;
                loop {
                    let last = over.load(Acquire);
                    gone += files.iter().filter(|f| std::fs::remove_file(&f.0).is_ok()).count();
                    if last {
                        return gone;
                    }
                }
            });
            std::thread::sleep(Duration::from_millis(5));
            wire.close(0, 1);
            wire.wait(1);
            over.store(true, Release);
            evict.join().unwrap()
        });
        assert!(wire.status(0) >= 0, "{format:?}: {:#010x}", wire.status(0));
        assert_eq!(wire.held(), 0);
        assert!(gone >= FILES - 64, "{gone} files could go");
        for n in 0..FILES {
            assert!(holds(&gpu, &textures[n], some[n % some.len()]), "{format:?}: file {n}");
        }
        // What is left comes, what is gone is refused and fails nothing else.
        let asked = (0..FILES).filter(|&n| wire.request(&files[n].0, regions[n], &textures[n], 0).is_ok()).count();
        assert!(asked <= 64, "{asked}");
        wire.close(1, 2);
        wire.wait(2);
        assert!(wire.status(1) >= 0);
        println!("{}: {gone} of {FILES} files went, {asked} were still open", format.name());
    }
}

/// A frame's worth of work for the shader cores and their memory, and how long the card takes for it.
struct Frame {
    gpu: Gpu,
    list: ID3D12GraphicsCommandList7,
    allocator: ID3D12CommandAllocator,
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    buffer: ID3D12Resource,
    times: ID3D12QueryHeap,
    back: ID3D12Resource,
    each: f64,
    groups: u32,
}

impl Frame {
    fn new() -> Frame {
        const TEXT: &[u8] = b"RWByteAddressBuffer b : register(u0);
            [RootSignature(\"UAV(u0)\")] [numthreads(64, 1, 1)] void main(uint3 i : SV_DispatchThreadID) {
                uint at = (i.y * 65536 + i.x) * 16 & 0xFFFFFFF; float4 v = asfloat(b.Load4(at));
                for (uint n = 0; n < 48; n++) { at = (at + 0x10410) & 0xFFFFFF0; v = mad(v, 1.0001f, asfloat(b.Load4(at))); v = sin(v) * 0.5f; }
                b.Store4((i.y * 65536 + i.x) * 16 & 0xFFFFFFF, asuint(v)); }";
        let gpu = Gpu::get().expect("a card");
        // SAFETY: plain creations, with descriptions that live for the calls.
        unsafe {
            let (mut code, mut said) = (None, None);
            D3DCompile(TEXT.as_ptr().cast(), TEXT.len(), s!("frame"), None, None, s!("main"), s!("cs_5_1"), 0, 0, &mut code, Some(&mut said)).unwrap();
            let code = code.unwrap();
            let code = std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize());
            let root: ID3D12RootSignature = gpu.device.CreateRootSignature(0, code).unwrap();
            let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                pRootSignature: std::mem::ManuallyDrop::new(Some(root.clone())),
                ..Default::default()
            };
            let pipeline = gpu.device.CreateComputePipelineState(&desc).unwrap();
            drop(std::mem::ManuallyDrop::into_inner(desc.pRootSignature));
            let allocator: ID3D12CommandAllocator = gpu.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let list: ID3D12GraphicsCommandList = gpu.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
            list.Close().unwrap();
            let mut times = None;
            gpu.device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut times).unwrap();
            let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 256 << 20, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
            let back = committed(&gpu.device, D3D12_HEAP_TYPE_READBACK, 16, D3D12_RESOURCE_FLAG_NONE);
            let each = 1e3 / gpu.queue.GetTimestampFrequency().unwrap() as f64;
            let list = list.cast().unwrap();
            let mut frame = Frame { gpu, list, allocator, root, pipeline, buffer, times: times.unwrap(), back, each, groups: 64 };
            (0..20).for_each(|_| _ = frame.run());
            let now = frame.run();
            // (About eight milliseconds of it.)
            frame.groups = (64. * 8. / now).clamp(8., 20_000.) as u32;
            frame
        }
    }

    /// Milliseconds on the card.
    fn run(&self) -> f64 {
        // SAFETY: a list of our own that is over when `execute` returns, and the two numbers it leaves.
        unsafe {
            self.allocator.Reset().unwrap();
            self.list.Reset(&self.allocator, &self.pipeline).unwrap();
            self.list.SetComputeRootSignature(&self.root);
            self.list.SetComputeRootUnorderedAccessView(0, self.buffer.GetGPUVirtualAddress());
            self.list.EndQuery(&self.times, D3D12_QUERY_TYPE_TIMESTAMP, 0);
            self.list.Dispatch(1024, self.groups, 1);
            self.list.EndQuery(&self.times, D3D12_QUERY_TYPE_TIMESTAMP, 1);
            self.list.ResolveQueryData(&self.times, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &self.back, 0);
            self.list.Close().unwrap();
            self.gpu.execute(&self.list);
            let mut at = std::ptr::null_mut();
            self.back.Map(0, None, Some(&mut at)).unwrap();
            let [from, to] = *at.cast::<[u64; 2]>();
            self.back.Unmap(0, None);
            to.wrapping_sub(from) as f64 * self.each
        }
    }
}

/// What a frame's work takes on the card while textures come at a steady rate (`LARP_BENCH_RATE` MB of texels a second), and how fast they come when
/// nothing else is asked of it.
#[test]
#[ignore = "a measurement: needs DirectStorage 1.4 (LARP_PC_DSTORAGE_DIR) and a card nobody else uses"]
fn what_gdeflate_and_lz4_cost_a_frame() {
    let number = |name: &str, unset: u64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(unset);
    let (rate, most) = (number("LARP_BENCH_RATE", 1000), number("LARP_BENCH_MIB", 384));
    let (levels, ..) = sample(most << 20);
    let raw: u64 = levels.iter().map(|l| l.raw.len() as u64).sum();
    let frame = Frame::new();
    let gpu = Gpu { device: frame.gpu.device.clone(), queue: frame.gpu.queue.clone() };
    let mut by_shape = std::collections::HashMap::new();
    let textures: Vec<ID3D12Resource> =
        levels.iter().map(|l| by_shape.entry((l.size, l.format)).or_insert_with(|| texture(&gpu, l)).clone()).collect();
    let files = BOTH.map(|f| (Temp::new(&format!("rate-{}", f.name())), f)).map(|(t, f)| { let r = packed(f, &levels, &t.0); (t, f, r) });
    // Everything once, in batches of about 4 MiB: how long it took, and what the processor did. (One loader at a time: they share DirectStorage's memory.)
    let stream = |which: usize, paced: bool| -> (Duration, String) {
        let wire = test_direct_open(&gpu.device, BOTH[which]).unwrap();
        let (began, mut sent, mut batch, mut now) = (Instant::now(), 0u64, 0u64, 0u64);
        for (n, level) in levels.iter().enumerate() {
            wire.request(&files[which].0.0, files[which].2[n], &textures[n], 0).unwrap();
            batch += level.raw.len() as u64;
            if batch >= 4 << 20 || n + 1 == levels.len() {
                now += 1;
                wire.close((now % 1000) as u32, now);
                sent += std::mem::take(&mut batch);
                if paced {
                    let due = Duration::from_secs_f64(sent as f64 / rate as f64 / 1e6);
                    std::thread::sleep(due.saturating_sub(began.elapsed()));
                }
                // (No more than eight of them at once.)
                wire.wait(now.saturating_sub(8));
                assert!(now < 9 || wire.status(((now - 8) % 1000) as u32) >= 0);
            }
        }
        wire.wait(now);
        (began.elapsed(), wire.said())
    };
    println!("{} levels, {} MiB", levels.len(), raw >> 20);
    for which in [0, 1, 1, 0] {
        let (took, said) = stream(which, false);
        println!("{:>9}: {:.0} MB/s with nothing beside it{said}", BOTH[which].name(), raw as f64 / took.as_secs_f64() / 1e6);
    }
    let mut all = [Vec::new(), Vec::new(), Vec::new()];
    for round in 0..8 {
        for turn in 0..3 {
            let which = (round + turn) % 3;
            let over = AtomicBool::new(false);
            let times = std::thread::scope(|s| {
                let frames = s.spawn(|| {
                    let mut times = Vec::new();
                    while !over.load(Acquire) {
                        times.push(frame.run());
                    }
                    times
                });
                if which < 2 { _ = stream(which, true) } else { std::thread::sleep(Duration::from_secs_f64(raw as f64 / rate as f64 / 1e6)) }
                over.store(true, Release);
                frames.join().unwrap()
            });
            all[which].extend(times);
        }
    }
    // (Not the mean: anything else the card does in one of them would be in it.)
    all.iter_mut().for_each(|times| times.sort_by(f64::total_cmp));
    let at = |times: &[f64], part: f64| times[((times.len() - 1) as f64 * part) as usize];
    let alone = at(&all[2], 0.5);
    for (which, name) in [(2, "nothing"), (0, "GDeflate"), (1, "LZ4")] {
        let t = &all[which];
        let slow = t.iter().filter(|&&t| t > alone * 1.1).count();
        println!(
            "with {rate} MB/s of {name:>8}: {:.3} ms ({:+.3}), 99 of 100 under {:.3}, {slow} of {} frames a tenth longer than usual",
            at(t, 0.5), at(t, 0.5) - alone, at(t, 0.99), t.len()
        );
    }
}
