//! What the card was at when it stopped, for every player's log and not only where somebody asked for it before (`LARP_D3D12_DRED`, [`super::crash`]).
//!
//! Cards that hang do it once in hours, and the end of the log said no more than that nothing came back. So in front of each piece of work the list has
//! the card write how many there were into memory that stays when the device goes, and what the pieces were is kept here. A piece is one program of
//! dispatches or of draws, however many of them follow each other. The card does not wait for anything because of it: it writes when it has *begun* all
//! that was before. So it stopped at the last piece that is told of or at one of those shortly before it.
//!
//! What others record is not in it (generated pictures, the window's own lists): if none of ours is under way, that is said.
use std::fmt::Write;
use std::panic::Location;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
use windows::core::Interface;

use super::clock;
use super::recorder::Open;
use crate::d3d::err;

/// Lists that have one, by their number (a game has some 350), and how many of a list's last pieces are known. The card may stop at any of them, and a
/// list that draws has had 720: with 64 kept it was told that the card came to the 64th, and not what that was.
const LISTS: usize = 2048;
const KEPT: usize = 2048;
const BYTES: usize = 1 << 16;
/// What the card writes for a list: it began, so many pieces, it is over.
const BEGUN: u32 = 1 << 30;
const OVER: u32 = 1 << 31;
/// Lists that are told of, and pieces of each: up to the one the card came to, and behind it.
const TOLD: usize = 12;
const BEFORE: usize = 14;
const BEHIND: usize = 2;

/// What a piece is, with a number.
#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u8)]
enum What {
    /// Of ours, by the kinds of the clock.
    Kind,
    /// A program's hash.
    Dispatch,
    Draw,
    /// Work of ours in a list by itself: who recorded it (a `&'static Location`).
    Aside,
}

/// (By lines of the processor's cache: lists beside each other are recorded by different threads.)
#[repr(align(128))]
struct One {
    count: AtomicU32,
    computes: AtomicBool,
    /// It is closed, and nobody has said that the card is through with it.
    out: AtomicBool,
    /// Made with the first piece: most numbers are no list's.
    pieces: OnceLock<Box<[Piece]>>,
}

/// What it is ([`What`]), and its number.
#[derive(Default)]
struct Piece {
    what: AtomicU8,
    number: AtomicU64,
}

impl One {
    fn piece(&self, n: usize) -> &Piece {
        &self.pieces.get_or_init(|| (0..KEPT).map(|_| Piece::default()).collect())[n % KEPT]
    }
}

struct Trail {
    /// (Never freed: the card may write there as long as there is one.)
    seen: &'static [AtomicU32],
    buffer: ID3D12Resource,
    va: u64,
    computes: bool,
    lists: Vec<One>,
    /// What there was to tell when the card stopped.
    end: OnceLock<String>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Trail {}
// SAFETY: as above.
unsafe impl Sync for Trail {}

impl Trail {
    fn new(device: &ID3D12Device) -> Result<Trail, String> {
        const { assert!(LISTS * 4 <= BYTES) };
        let mut opts3 = D3D12_FEATURE_DATA_D3D12_OPTIONS3::default();
        // SAFETY: CheckFeatureSupport fills the standard options3 struct for this device.
        unsafe {
            device
                .CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS3, std::ptr::from_mut(&mut opts3).cast(), size_of_val(&opts3) as u32)
                .map_err(err("write-buffer-immediate support"))?;
        }
        let flags = opts3.WriteBufferImmediateSupportFlags;
        if (flags & D3D12_COMMAND_LIST_SUPPORT_FLAG_DIRECT) == D3D12_COMMAND_LIST_SUPPORT_FLAG_NONE {
            return Err("the card does not support WriteBufferImmediate on direct lists".into());
        }
        let computes = (flags & D3D12_COMMAND_LIST_SUPPORT_FLAG_COMPUTE) != D3D12_COMMAND_LIST_SUPPORT_FLAG_NONE;
        let device: ID3D12Device3 = device.cast().map_err(err("a device that opens memory in place"))?;
        // (Memory of the process: what the card wrote is there whatever becomes of the device.)
        // SAFETY: memory of our own, noughts, that is never given back; a buffer over the heap that is made of it.
        unsafe {
            let seen = VirtualAlloc(None, BYTES, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
            if seen.is_null() {
                return Err("no memory for it".into());
            }
            let heap: ID3D12Heap = device.OpenExistingHeapFromAddress(seen).map_err(err("memory in place"))?;
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: BYTES as u64,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                Flags: D3D12_RESOURCE_FLAG_ALLOW_CROSS_ADAPTER,
                ..Default::default()
            };
            let mut buffer: Option<ID3D12Resource> = None;
            device.CreatePlacedResource(&heap, 0, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut buffer).map_err(err("a buffer in it"))?;
            let buffer = buffer.ok_or("no buffer in it")?;
            let va = buffer.GetGPUVirtualAddress();
            let one = |_| One {
                count: AtomicU32::new(0),
                computes: AtomicBool::new(false),
                out: AtomicBool::new(false),
                pieces: OnceLock::new(),
            };
            Ok(Trail { seen: std::slice::from_raw_parts(seen as *const AtomicU32, LISTS), buffer, va, computes, lists: (0..LISTS).map(one).collect(), end: OnceLock::new() })
        }
    }

    fn write(&self, list: &ID3D12GraphicsCommandList7, number: usize, value: u32, mode: D3D12_WRITEBUFFERIMMEDIATE_MODE) {
        debug_assert!(!self.buffer.as_raw().is_null());
        // SAFETY: a list that is being recorded; a word of ours that stays.
        unsafe { list.WriteBufferImmediate(1, &D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: self.va + number as u64 * 4, Value: value }, Some(&mode)) };
    }

    fn begins(&self, list: &ID3D12GraphicsCommandList7, number: usize, computes: bool) {
        let Some(one) = self.lists.get(number).filter(|_| self.end.get().is_none()) else { return };
        one.count.store(0, Relaxed);
        one.computes.store(computes, Relaxed);
        if computes && !self.computes {
            return;
        }
        self.seen[number].store(0, Relaxed);
        self.write(list, number, BEGUN, D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_IN);
    }

    fn piece(&self, list: &ID3D12GraphicsCommandList7, number: usize, what: What, which: u64) {
        let Some(one) = self.lists.get(number) else { return };
        if !self.computes && one.computes.load(Relaxed) {
            return;
        }
        // (Whoever records the list is alone with it.)
        let n = one.count.load(Relaxed);
        if n != 0 {
            let last = one.piece(n as usize - 1);
            if last.number.load(Relaxed) == which && last.what.load(Relaxed) == what as u8 {
                return;
            }
        }
        let piece = one.piece(n as usize);
        piece.what.store(what as u8, Relaxed);
        piece.number.store(which, Relaxed);
        one.count.store(n + 1, Release);
        #[cfg(test)]
        tests::told(what as u8, which);
        self.write(list, number, BEGUN | (n + 1), D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_IN);
    }

    fn ends(&self, list: &ID3D12GraphicsCommandList7, number: usize) {
        let Some(one) = self.lists.get(number) else { return };
        if !self.computes && one.computes.load(Relaxed) {
            return;
        }
        self.write(list, number, OVER, D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_OUT);
        one.out.store(true, Release);
    }

    fn landed(&self, number: usize) {
        if let Some(one) = self.lists.get(number) {
            one.out.store(false, Release);
        }
    }

    /// The card stopped: what it was at. (Asked once, before anybody hears of it: lists are used anew then.)
    fn stopped(&self) -> &str {
        self.end.get_or_init(|| {
            let (mut under_way, mut waiting) = (Vec::new(), 0);
            for (number, one) in self.lists.iter().enumerate().filter(|(_, one)| one.out.load(Acquire)) {
                match self.seen[number].load(Acquire) {
                    0 => waiting += 1,
                    seen if seen & OVER == 0 => under_way.push((one, (seen & !BEGUN) as usize)),
                    _ => {}
                }
            }
            if under_way.is_empty() {
                return format!("; none of our lists was under way, {waiting} were not begun: it stopped at work of others (generated pictures, the window's, textures that DirectStorage unpacks) or between lists");
            }
            let mut text = format!("; under way were {} of our lists, {waiting} were not begun", under_way.len());
            for (one, at) in under_way.iter().take(TOLD) {
                let count = one.count.load(Acquire) as usize;
                let _ = write!(text, "; a list that {} came to piece {at} of {count}:", if one.computes.load(Relaxed) { "computes" } else { "draws" });
                let known = count.saturating_sub(KEPT);
                let told = at.saturating_sub(BEFORE).max(known)..(at + BEHIND).min(count);
                if told.is_empty() && count > 0 {
                    let _ = write!(text, " only what came after piece {known} is known");
                }
                for n in told {
                    let piece = one.piece(n);
                    let _ = write!(text, " [{} {}]", n + 1, Self::says(piece.what.load(Relaxed), piece.number.load(Relaxed)));
                }
            }
            text
        })
    }

    fn says(what: u8, number: u64) -> String {
        if what == What::Dispatch as u8 {
            format!("dispatch {number:016x}")
        } else if what == What::Draw as u8 {
            format!("draw {number:016x}")
        } else if what == What::Aside as u8 {
            // SAFETY: it was one, and they are there as long as the program.
            let at: &'static Location<'static> = unsafe { &*(number as usize as *const Location<'static>) };
            format!("ours of {}:{}", at.file().rsplit(['/', '\\']).next().unwrap_or_default(), at.line())
        } else {
            clock::called(number).into()
        }
    }
}

static TRAIL: OnceLock<Trail> = OnceLock::new();

/// Before the first list. `LARP_PC_RENDER_TRAIL=0`: there is none.
pub(super) fn start(device: &ID3D12Device) {
    if std::env::var("LARP_PC_RENDER_TRAIL").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")) {
        return;
    }
    match Trail::new(device) {
        Ok(trail) => drop(TRAIL.set(trail)),
        Err(why) => tracing::warn!(why, "PC renderer: if the card stops, nobody will know what it was at"),
    }
}

#[inline]
pub(super) fn on() -> bool {
    TRAIL.get().is_some()
}

#[inline]
pub(super) fn begins(open: &Open, computes: bool) {
    if let Some(t) = TRAIL.get() {
        t.begins(&open.list, open.number, computes);
    }
}

/// Work of our own comes next, of this kind of the clock's.
#[inline]
pub(super) fn kind(open: &Open, kind: u64) {
    if let Some(t) = TRAIL.get() {
        t.piece(&open.list, open.number, What::Kind, kind);
    }
}

/// Dispatches (or draws) with this program come next.
#[inline]
pub(super) fn program(open: &Open, draws: bool, hash: u64) {
    if let Some(t) = TRAIL.get() {
        t.piece(&open.list, open.number, if draws { What::Draw } else { What::Dispatch }, hash);
    }
}

/// Work of this one's comes next, in a list by itself.
#[inline]
pub(super) fn aside(open: &Open, who: &'static Location<'static>) {
    if let Some(t) = TRAIL.get() {
        t.piece(&open.list, open.number, What::Aside, std::ptr::from_ref(who) as usize as u64);
    }
}

/// It is closed next.
#[inline]
pub(super) fn ends(open: &Open) {
    if let Some(t) = TRAIL.get() {
        t.ends(&open.list, open.number);
    }
}

/// The card is through with list `number`, or it never ran.
#[inline]
pub(super) fn landed(number: usize) {
    if let Some(t) = TRAIL.get() {
        t.landed(number);
    }
}

/// The device is gone: what the card was at, for the end of a message.
pub(super) fn stopped() -> &'static str {
    TRAIL.get().map_or("", |t| t.stopped())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::render::testgpu::Gpu;

    thread_local! {
        static TOLD: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
    }

    pub(super) fn told(what: u8, which: u64) {
        TOLD.with_borrow_mut(|told| told.iter_mut().for_each(|told| told.push(Trail::says(what, which))));
    }

    /// The pieces this thread records in `f`.
    pub(in crate::render) fn pieces(f: impl FnOnce()) -> Vec<String> {
        TOLD.set(Some(Vec::new()));
        f();
        TOLD.take().unwrap()
    }

    /// A list the card is through with is none it stopped at; one it did not finish is told of up to where it came, with what was before.
    #[test]
    fn what_the_card_was_at_is_told_and_what_it_finished_is_not() {
        let Some(gpu) = Gpu::get() else { return };
        let t = Trail::new(&gpu.device).expect("a trail");
        let here = Location::caller();
        let record = |number: usize, pieces: u64| {
            gpu.run(|l| {
                t.begins(l, number, number == 3);
                t.piece(l, number, What::Kind, clock::CLEARS);
                t.piece(l, number, What::Aside, std::ptr::from_ref(here) as usize as u64);
                for n in 0..pieces {
                    // (The same again is no piece of its own.)
                    (0..2).for_each(|_| t.piece(l, number, What::Dispatch, 0xabc0 + n));
                }
                t.piece(l, number, What::Draw, 0xd);
                t.ends(l, number);
            });
        };
        record(3, 100);
        record(4, 1);
        record(5, 1);
        assert_eq!([3, 4].map(|n| (t.seen[n].load(Relaxed), t.lists[n].count.load(Relaxed))), [(OVER, 103), (OVER, 4)], "the card's word at the end");
        // As if it had stopped in one of them and had not come to another; a third is through and used by nobody.
        t.seen[3].store(BEGUN | 101, Relaxed);
        t.seen[4].store(0, Relaxed);
        t.seen[5].store(BEGUN | 1, Relaxed);
        t.landed(5);
        let says = t.stopped();
        println!("{says}");
        assert!(says.starts_with("; under way were 1 of our lists, 1 were not begun; a list that computes came to piece 101 of 103: [88 dispatch 000000000000ac15]"), "{says}");
        assert!(says.ends_with("[101 dispatch 000000000000ac22] [102 dispatch 000000000000ac23] [103 draw 000000000000000d]"), "{says}");
        assert_eq!(gpu.complaints(), Vec::<String>::new());

        // The card writes the pieces as it comes to them, and who recorded something of ours is named.
        let t = Trail::new(&gpu.device).expect("a trail");
        gpu.run(|l| {
            t.begins(l, 0, false);
            t.piece(l, 0, What::Kind, clock::CLEARS);
            t.piece(l, 0, What::Aside, std::ptr::from_ref(here) as usize as u64);
        });
        assert_eq!(t.seen[0].load(Relaxed), BEGUN | 2);
        t.lists[0].out.store(true, Relaxed);
        assert!(t.stopped().ends_with(&format!("a list that draws came to piece 2 of 2: [1 clears] [2 ours of trail.rs:{}]", here.line())), "{}", t.stopped());

        // A long list of draws that the card stopped at near its beginning: what it was at is told (a player's had come to piece 64 of 720).
        let long = |pieces: u64| {
            let t = Trail::new(&gpu.device).expect("a trail");
            gpu.run(|l| {
                t.begins(l, 9, false);
                (1..=pieces).for_each(|n| t.piece(l, 9, What::Draw, n));
                t.ends(l, 9);
            });
            t.seen[9].store(BEGUN | 64, Relaxed);
            t.stopped().to_owned()
        };
        let says = long(720);
        assert!(says.contains("a list that draws came to piece 64 of 720: [51 draw 0000000000000033]"), "{says}");
        assert!(says.ends_with("[64 draw 0000000000000040] [65 draw 0000000000000041] [66 draw 0000000000000042]"), "{says}");
        let says = long(KEPT as u64 + 700);
        assert!(says.ends_with(&format!("came to piece 64 of {}: only what came after piece 700 is known", KEPT + 700)), "{says}");

        let t = Trail::new(&gpu.device).expect("a trail");
        assert!(t.stopped().starts_with("; none of our lists was under way, 0 were not begun"));
    }

    /// For people: what it costs, for the processor and the card. Each dispatch with a piece of its own, which is far more than a game has.
    #[test]
    #[ignore = "a measurement"]
    fn what_a_trail_costs() {
        const COUNT: u64 = 4000;
        let Some(gpu) = Gpu::get() else { return };
        let t = Trail::new(&gpu.device).expect("a trail");
        let source = "RWByteAddressBuffer o : register(u0); [numthreads(8, 8, 1)] void main(uint3 i : SV_DispatchThreadID) { uint x = i.x; for (uint n = 0; n < 40; n++) x = x * 31 + n; o.Store((i.y * 512 + i.x) * 4, x); }";
        let Some(code) = crate::render::pipelines::tests::compiled("cs_6_0", source) else { return };
        // SAFETY: plain creations; a list that ends before what it uses goes.
        unsafe {
            let parameter = D3D12_ROOT_PARAMETER { ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV, ..Default::default() };
            let desc = D3D12_ROOT_SIGNATURE_DESC { NumParameters: 1, pParameters: &parameter, ..Default::default() };
            let mut blob = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1_0, &mut blob, None).expect("a signature");
            let blob = blob.expect("a signature");
            let root: ID3D12RootSignature =
                gpu.device.CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize())).expect("a signature");
            let pipe: ID3D12PipelineState = gpu
                .device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                })
                .expect("a pipeline");
            let out = crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 4 << 20, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
            let mut all = [[f64::MAX; 2]; 2];
            for round in 0..20 {
                let with = round % 2;
                let mut recording = 0.0;
                let began = std::time::Instant::now();
                gpu.run(|l| {
                    l.SetComputeRootSignature(&root);
                    l.SetPipelineState(&pipe);
                    l.SetComputeRootUnorderedAccessView(0, out.GetGPUVirtualAddress());
                    let began = std::time::Instant::now();
                    for n in 0..COUNT {
                        if with == 1 {
                            t.piece(l, 0, What::Dispatch, n);
                        }
                        l.Dispatch(16, 16, 1);
                    }
                    recording = began.elapsed().as_secs_f64() * 1e3;
                });
                let whole = began.elapsed().as_secs_f64() * 1e3 - recording;
                all[with] = [all[with][0].min(recording), all[with][1].min(whole)];
            }
            println!("{COUNT} dispatches: recorded in {:.2} ms and run in {:.2}; with a piece for each {:.2} and {:.2}", all[0][0], all[0][1], all[1][0], all[1][1]);
        }
    }
}
