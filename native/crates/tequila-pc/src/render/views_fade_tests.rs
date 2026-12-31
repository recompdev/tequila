//! D3D12 readbacks adapted from LarpSandwich Native by MochaMishu
//! (render/views_fade_tests.rs, GPL-3.0-or-later). Each BC4 mip has its own shade.

use super::super::files::Landing;
use super::super::files_tiles::{self as tiles, Key, Rows, tests::described};
use super::super::handles::{self, Content, Kind, Range};
use super::super::pipelines::tests::compiled;
use super::super::testgpu::Gpu;
use super::*;

const LEVELS: u32 = 9;

/// The shade of a level, from 0 to 1.
fn shade(level: u32) -> f32 {
    (250 - 25 * level) as f32 / 255.0
}

/// What a program finds in a slot: at the finest level it is given, one and a half coarser, a texel of the view's first level, four of them gathered; that level's width, and how many there are.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Found {
    finest: f32,
    coarser: f32,
    loaded: f32,
    gathered: f32,
    width: u32,
    levels: u32,
}

/// What is to be found with nothing finer than `level`, a level of the file's or one between two.
fn right(level: f32) -> Found {
    let whole = level.floor();
    let mix = |at: f32| shade(at as u32) + (shade(at as u32 + 1) - shade(at as u32)) * at.fract();
    let first = whole as u32;
    Found {
        finest: mix(level),
        coarser: mix(level.max(whole + 1.5)),
        loaded: shade(first),
        gathered: shade(first),
        width: 256 >> first,
        levels: LEVELS - first,
    }
}

fn near(a: Found, b: Found) -> bool {
    let close = |a: f32, b: f32| (a - b).abs() < 1.5 / 255.0;

    close(a.finest, b.finest)
        && close(a.coarser, b.coarser)
        && close(a.loaded, b.loaded)
        && close(a.gathered, b.gathered)
        && (a.width, a.levels) == (b.width, b.levels)
}

struct Bench {
    views: Arc<Views>,
    files: Arc<Files>,
    space: Arc<Space>,
    signature: ID3D12RootSignature,
    state: ID3D12PipelineState,
    key: Key,
    bytes: Vec<u8>,
    gpu: Gpu,
    live: std::cell::RefCell<HashSet<u64>>,
    start: Instant,
}

const OUT: u64 = 20 << 30;

impl Bench {
    fn new() -> Option<Bench> {
        Self::with(Options::new())
    }

    fn with(options: Options) -> Option<Bench> {
        const READS: &str = "Texture2D<float4> of : register(t0); SamplerState s : register(s0); RWByteAddressBuffer o : register(u0);
            [RootSignature(\"DescriptorTable(SRV(t0)), UAV(u0), StaticSampler(s0, filter = FILTER_MIN_MAG_MIP_LINEAR)\")] [numthreads(1, 1, 1)] void main() {
                uint w, h, n; of.GetDimensions(0, w, h, n);
                o.Store4(0, asuint(float4(of.SampleLevel(s, 0.5, 0).x, of.SampleLevel(s, 0.5, 1.5).x, of.Load(int3(3, 3, 0)).x, of.Gather(s, 0.5).x))); o.Store2(16, uint2(w, n)); }";
        let Some(gpu) = Gpu::get() else {
            eprintln!("skipped mip readback. No D3D12 device");
            return None;
        };
        let code = compiled("cs_6_6", READS)?;
        let space = Arc::new(Space::new(&gpu.device).expect("space"));
        let textures = Arc::new(Textures::new(&gpu.device).expect("textures"));
        let tables = Arc::new(Mapped::new(&gpu.device, WORDS + 65536).expect("tables"));
        let files = Files::new(&gpu.device).expect("the books");
        let views = Views::with(&gpu.device, space.clone(), textures, tables, files.clone(), options).expect("views");
        assert_eq!(views.fades.is_some(), super::super::dlss_inputs::says("LARP_PC_TEXTURE_FADE"));
        space.hold(OUT, 4096).expect("held");
        // SAFETY: a program of ours with its own signature.
        let signature: ID3D12RootSignature = unsafe { gpu.device.CreateRootSignature(0, &code) }.expect("a signature");
        let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::ManuallyDrop::new(Some(signature.clone())),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
            ..Default::default()
        };
        // SAFETY: as above.
        let state: ID3D12PipelineState = unsafe { gpu.device.CreateComputePipelineState(&desc) }.expect("a pipeline");
        drop(std::mem::ManuallyDrop::into_inner(desc.pRootSignature));
        // One channel in blocks of eight bytes, whose first two are the ends of its shades: all of a block is the first.
        let key = described(3, 256, 256, 1, LEVELS, 80);
        let layout = tiles::layout(&key).expect("a layout");
        let mut bytes = vec![0u8; layout.size as usize];
        for level in 0..LEVELS {
            let r = Rows::of(&layout, level, 1);
            let v = (shade(level) * 255.0).round() as u8;
            let rows: Vec<u8> = [v, v, 0, 0, 0, 0, 0, 0].into_iter().cycle().take(r.bytes() as usize).collect();
            layout.tile(&mut bytes, level, 0, &rows, r.pitch as usize, r.pitch as usize * r.rows as usize).expect("tiled");
        }
        let start = Instant::now();
        if let Some(f) = &views.fades {
            *f.clock.lock().unwrap() = Some(start);
        }
        handles::HERE.set(Some(files.clone()));
        Some(Bench { views, files, space, signature, state, key, bytes, gpu, live: Default::default(), start })
    }

    /// The engine asks for the levels of picture `index` from `first` on, and has their bytes read.
    fn asked(&self, index: u32, first: u32) -> u64 {
        self.range(Kind::Whole, Some(Content { path: 7, index }), first)
    }

    fn range(&self, kind: Kind, content: Option<Content>, first: u32) -> u64 {
        let of = Range { kind, desc: self.key, first, cpu_read: false, shifted: false, content };
        let handle = handles::hand_out(&of);
        self.live.borrow_mut().insert(handle);
        if self.files.wants_reads(handle) {
            let size = tiles::layout(&self.key).expect("a layout").bytes_from(first) as usize;
            let at = self.files.read_into(handle, 0, size as u64) as usize;
            // SAFETY: memory of the read.
            unsafe { std::ptr::copy_nonoverlapping(self.bytes.as_ptr(), at as *mut u8, size) };
            let Landing::Texture(memory, 0) = self.files.landing(at, size) else { panic!("no place") };
            self.files.bytes_landed(&memory, 0, size, true);
        }
        self.files.issued(handle);
        handle
    }

    /// And shows them in a slot.
    fn shows(&self, slot: u32, handle: u64, first: u32) {
        let mut desc = [0; 16];
        (desc[0], desc[1], desc[2], desc[4], desc[5]) = (80, 4, 0x1688, first, u32::MAX);
        (desc[10], desc[11]) = (handle as u32, (handle >> 32) as u32);
        self.views.describe(slot, &Says::Placed { unordered: false, resource: self.key, desc });
    }

    fn gets(&self, slot: u32, index: u32, first: u32) -> u64 {
        let handle = self.asked(index, first);
        self.shows(slot, handle, first);
        self.files.settle();
        handle
    }

    fn frame(&self, ms: u64) {
        if let Some(f) = &self.views.fades {
            *f.clock.lock().unwrap() = Some(self.start + Duration::from_millis(ms));
        }
        self.views.frame();
    }

    fn release(&self, handle: u64) {
        assert!(self.live.borrow_mut().remove(&handle));
        handles::release(handle);
    }

    fn finds(&self, slot: u32) -> Found {
        self.read(self.views.heaps(), self.views.card(slot))
    }

    fn read(&self, heaps: [Option<ID3D12DescriptorHeap>; 2], handle: D3D12_GPU_DESCRIPTOR_HANDLE) -> Found {
        // SAFETY: heaps, views and memory that live until the list has run.
        self.gpu.run(|l| unsafe {
            l.SetDescriptorHeaps(&heaps);
            l.SetComputeRootSignature(&self.signature);
            l.SetPipelineState(&self.state);
            l.SetComputeRootDescriptorTable(0, handle);
            l.SetComputeRootUnorderedAccessView(1, self.space.va(OUT));
            l.Dispatch(1, 1, 1);
        });
        let (buffer, at) = self.space.place(OUT).expect("memory");
        let words: Vec<u32> = self.gpu.read_buffer(buffer, at, 24).chunks(4).map(|w| u32::from_le_bytes(w.try_into().expect("four"))).collect();
        let float = |n: usize| f32::from_bits(words[n]);
        Found { finest: float(0), coarser: float(1), loaded: float(2), gathered: float(3), width: words[4], levels: words[5] }
    }

    #[track_caller]
    fn is_at(&self, slot: u32, level: f32) {
        let level = fade::quantize_level(level);
        let (found, right) = (self.finds(slot), right(level));
        assert!(near(found, right), "level {level} expected {right:?}, read {found:?}");
    }

    fn totals(&self) -> (usize, u64) {
        self.views.fades.as_ref().map_or((0, 0), fade::Fades::totals)
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        for handle in self.live.get_mut().drain() {
            handles::release(handle);
        }
        handles::HERE.set(None);
    }
}

#[test]
fn upgrades_downgrades_and_plain_copies() {
    let Some(b) = Bench::new() else { return };
    let coarse = b.gets(50, 1, 2);
    b.is_at(50, 2.0);
    assert_eq!(b.totals(), (0, 0));
    let fine = b.asked(1, 0);
    b.shows(50, fine, 0);
    b.release(coarse);
    assert_ne!(b.views.waits[50].load(Acquire) & COMING, 0);
    b.is_at(50, 2.0);
    b.files.settle();
    if b.views.fades.is_none() {
        b.is_at(50, 0.0);
        b.gets(50, 1, 3);
        b.is_at(50, 3.0);
        assert_eq!(b.totals(), (0, 0));
        assert_eq!(b.gpu.complaints(), Vec::<String>::new());
        return;
    }
    assert_eq!(b.totals(), (1, 0));
    b.is_at(50, 2.0);
    for ms in [25, 50, 100, 125, 175, 225] {
        b.frame(ms);
        b.is_at(50, 2.0 - ms as f32 / 125.0);
    }
    let copy = Views::ring_slot(0, 0);
    b.views.copy(copy, 50, 1);
    b.is_at(copy, 0.0);
    b.frame(250);
    assert_eq!(b.totals(), (0, 0));
    b.is_at(50, 0.0);
    b.gets(50, 1, 3);
    b.release(fine);
    assert!(b.totals().1 > 0);
    b.is_at(50, 0.0);
    b.views.copy(copy, 50, 1);
    b.is_at(copy, 3.0);
    for ms in [275, 325, 375, 450] {
        b.frame(ms);
        b.is_at(50, (ms - 250) as f32 * 3.0 / 250.0);
    }
    b.frame(500);
    b.is_at(50, 3.0);
    assert_eq!(b.totals(), (0, 0));
    assert_eq!(b.gpu.complaints(), Vec::<String>::new());
}

#[test]
fn the_whole_mip_is_required_for_load_and_gather() {
    let Some(b) = Bench::new() else { return };
    let handle = b.gets(60, 1, 0);
    let t = b.files.now(handle, None, Duration::ZERO).unwrap();
    let with = |first| {
        let mut words = t.words;
        (words[4], words[7]) = (first, 2.25f32.to_bits());
        b.views.write_pair(60, |seen| b.views.read_in(seen, 60, &t, &words));
        b.finds(60)
    };
    let raw = with(0);
    let expected = right(2.25);
    assert!((raw.finest - expected.finest).abs() < 0.006);
    assert_eq!((raw.loaded, raw.gathered), (0.0, 0.0));
    assert!(near(with(2), expected));
    assert_eq!(b.gpu.complaints(), Vec::<String>::new());
}

#[test]
fn retargets_continue_from_the_visible_level_and_stale_callbacks_cannot_restore_them() {
    let Some(b) = Bench::new() else { return };
    if b.views.fades.is_none() {
        return;
    }
    b.gets(50, 1, 4);
    let middle = b.gets(50, 1, 2);
    b.frame(50);
    b.is_at(50, 3.6);
    // A new handle is still loading. The existing transition must keep moving.
    let fine = b.asked(1, 0);
    b.shows(50, fine, 0);
    b.release(middle);
    b.frame(125);
    b.is_at(50, 3.0);
    b.files.settle();
    b.is_at(50, 3.0);
    b.frame(250);
    b.is_at(50, 1.5);
    // Re-publishing the same target must preserve the original deadline.
    b.shows(50, fine, 0);
    b.frame(300);
    b.is_at(50, 0.9);
    b.gets(50, 1, 3);
    b.is_at(50, 0.9);
    let held = b.totals().1;
    assert!(held > 0);
    b.frame(425);
    b.is_at(50, 1.95);
    b.gets(50, 1, 4);
    assert_eq!(b.totals(), (1, held));
    b.frame(550);
    b.is_at(50, 2.975);
    b.gets(50, 1, 1);
    b.is_at(50, 2.975);
    assert_eq!(b.totals(), (1, 0));
    let turn = b.views.turns[50].load(Relaxed);
    b.shows(50, 0, 0);
    b.views.arrived(50, turn, &|| panic!("stale arrival"));
    b.frame(800);
    assert_eq!((b.totals(), b.views.shown(50), b.finds(50).finest), ((0, 0), None, 0.0));
    assert_eq!(b.gpu.complaints(), Vec::<String>::new());
}

#[test]
fn in_place_drop_keeps_the_outgoing_texture_until_the_last_list_retires() {
    let Some(b) = Bench::new() else { return };
    if b.views.fades.is_none() {
        return;
    }
    let h = b.range(Kind::InPlace, Some(Content { path: 7, index: 1 }), 0);
    b.shows(50, h, 0);
    b.files.settle();
    let fine = b.files.now(h, None, Duration::ZERO).unwrap().resource().as_raw();
    handles::set_levels(h, 3);
    handles::issued(h);
    b.files.settle();
    assert!(b.totals().1 > 0);
    let retired = || b.views.old.lock().unwrap().iter().any(|(_, k)| matches!(k, Keep::File(t, _) if t.resource().as_raw() == fine));
    for i in 1..=FRAMES {
        b.frame(25 * i);
    }
    assert!(!retired());
    b.is_at(50, 1.8);
    b.frame(250);
    b.is_at(50, 3.0);
    assert_eq!(b.totals(), (0, 0));
    for i in 0..FRAMES {
        assert!(retired());
        b.frame(275 + 25 * i);
    }
    assert!(!retired());
    // The fine levels are still in the cache. This change arrives without a read.
    handles::set_levels(h, 0);
    assert!(!handles::wants_reads(h));
    handles::issued(h);
    b.files.settle();
    b.frame(525);
    b.is_at(50, 1.5);
    b.frame(650);
    b.is_at(50, 0.0);
    b.gets(51, 2, 0);
    let few = b.gets(51, 2, 3);
    b.release(few);
    for _ in 0..FRAMES {
        b.frame(675);
    }
    assert_eq!((b.totals(), b.views.shown(51), b.finds(51).finest), ((0, 0), None, 0.0));
    assert_eq!(b.gpu.complaints(), Vec::<String>::new());
}

#[test]
fn named_reads_wait_and_finish_while_unknown_or_reused_slots_switch_immediately() {
    let Some(b) = Bench::new() else { return };
    b.gets(50, 1, 3);
    b.shows(50, b.asked(1, 0), 0);
    assert!(b.views.is_coming(50));
    let files = b.files.clone();
    std::thread::scope(|s| {
        s.spawn(|| files.settle());
        b.views.bring(50);
    });
    assert_eq!(b.totals(), (0, 0));
    b.is_at(50, 0.0);
    b.gets(50, 1, 2);
    b.is_at(50, 2.0);
    b.gets(53, 3, 3);
    assert!(!b.views.is_coming(53));
    b.gets(53, 3, 0);
    b.is_at(53, 0.0);
    assert_eq!(b.totals(), (0, 0));
    b.gets(51, 2, 0);
    b.gets(51, 2, 3);
    b.frame(125);
    b.views.ready_view(51, false);
    b.is_at(51, 3.0);
    assert_eq!(b.totals(), (0, 0));
    assert_eq!(b.views.counts.without.load(Relaxed), 0);
    // Same format and dimensions alone are insufficient.
    b.gets(52, 3, 3);
    b.gets(52, 4, 0);
    b.is_at(52, 0.0);
    let other = b.range(Kind::Whole, Some(Content { path: 99, index: 4 }), 2);
    b.shows(52, other, 2);
    b.files.settle();
    b.is_at(52, 2.0);
    for level in [0, 3] {
        let h = b.range(Kind::Whole, None, level);
        b.shows(52, h, level);
        b.files.settle();
        b.is_at(52, level as f32);
    }
    assert_eq!(b.totals(), (0, 0));
    assert_eq!(b.gpu.complaints(), Vec::<String>::new());
}

#[test]
fn deferred_heaps_keep_earlier_views_until_rotation() {
    let Some(b) = Bench::with(Options { defer: true, ..Options::new() }) else { return };
    if b.views.fades.is_none() {
        return;
    }
    b.gets(50, 1, 0);
    b.gets(50, 1, 3);
    b.frame(125);
    let (heaps, handle) = (b.views.heaps(), b.views.card(50));
    for i in 1..FRAMES {
        b.frame(250 + i);
        b.is_at(50, 3.0);
        assert!(near(b.read(heaps.clone(), handle), right(1.5)));
    }
    b.frame(300);
    b.is_at(50, 3.0);
    assert!(near(b.read(heaps, handle), right(3.0)));
    assert_eq!(b.gpu.complaints(), Vec::<String>::new());
}

#[test]
fn at_most_512_slots_and_the_rest_immediate() {
    let Some(b) = Bench::new() else { return };
    let (coarse, fine) = (b.asked(1, 3), b.asked(1, 0));
    b.files.settle();
    let slots = 1000..1000 + fade::MOST as u32 + 40;
    for slot in slots.clone() {
        b.shows(slot, coarse, 3);
    }
    for slot in slots.clone() {
        b.shows(slot, fine, 0);
    }
    b.is_at(slots.end - 1, 0.0);
    if b.views.fades.is_none() {
        assert_eq!(b.totals(), (0, 0));
        b.is_at(1000, 0.0);
        return;
    }
    assert_eq!(b.totals(), (fade::MOST, 0));
    b.frame(200);
    b.is_at(1000, 0.6);
    b.is_at(1511, 0.6);
    b.frame(250);
    assert_eq!(b.totals(), (0, 0));
    b.is_at(1000, 0.0);
    b.is_at(1511, 0.0);
    assert_eq!(b.gpu.complaints(), Vec::<String>::new());
}

#[test]
#[ignore = "CPU microbenchmark, run with optimized tequila-pc and --nocapture"]
fn streamed_view_cost() {
    let b = Bench::new().expect("D3D12 and dxc");
    let (coarse, fine) = (b.asked(1, 3), b.asked(1, 0));
    b.files.settle();
    let mut previous = 0;
    let fades = b.views.fades.as_ref().expect("enable LARP_PC_TEXTURE_FADE to measure active slots");
    for count in [60, 300, fade::MOST] {
        for slot in 1000 + previous as u32..1000 + count as u32 {
            b.shows(slot, coarse, 3);
            b.shows(slot, fine, 0);
        }
        previous = count;
        assert_eq!(b.totals(), (count, 0));
        let mut samples = [Duration::ZERO; 101];
        for (i, sample) in samples.iter_mut().enumerate() {
            *fades.clock.lock().unwrap() = Some(b.start + Duration::from_millis(i as u64 * 2));
            let began = Instant::now();
            fades.advance(&b.views);
            *sample = began.elapsed();
        }
        samples.sort_unstable();
        println!("{count} active slots, 101 updates, median {:?}, p90 {:?}", samples[50], samples[90]);
        *fades.clock.lock().unwrap() = Some(b.start);
    }
    b.frame(250);
    assert_eq!(b.totals(), (0, 0));
    assert_eq!(b.gpu.complaints(), Vec::<String>::new());
}
