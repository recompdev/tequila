//! Level 5, the lab: what every single draw and dispatch costs the card when nothing else runs beside it. Unlike the levels below it, this DISTURBS: for some
//! frames behind a mark's burst the card has to be through with all it has before each draw, and again after it. So those frames take many times as long
//! as usual, and their sum is more than a frame's: on the card much overlaps. What it tells is which draw is dear by itself, and that no other level can.
//!
//! Each draw has two timestamps of its own, one before and one after it. They are read some frames later, when the card is through.
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use tequila_journal::kinds::{DrawAlone, Kind};
use tequila_journal::{note, wants};
use windows::Win32::Graphics::Direct3D12::*;

use crate::d3d::err;

/// So many frames.
const FRAMES: u32 = 3;
/// So many frames behind a burst it begins, and so many behind its own last one the timestamps are read.
const AFTER: u32 = 6;
const READ: u32 = 30;
/// Draws there is room for, of all its frames together.
const DRAWS: u32 = 1 << 16;

struct Lab {
    heap: ID3D12QueryHeap,
    answers: ID3D12Resource,
    /// The answers, for the processor.
    seen: usize,
    /// Ticks of a second.
    rate: f64,
}

// SAFETY: D3D12 objects are free-threaded; each draw has places of its own among the answers.
unsafe impl Send for Lab {}
// SAFETY: as above.
unsafe impl Sync for Lab {}

static LAB: OnceLock<Lab> = OnceLock::new();
static ON: AtomicBool = AtomicBool::new(false);
/// Frames until it begins, those it still lasts, and those until it is read. (One after the other, at a frame's end.)
static UNTIL: AtomicU32 = AtomicU32::new(0);
static LASTS: AtomicU32 = AtomicU32::new(0);
static WAITS: AtomicU32 = AtomicU32::new(0);
static MARK: AtomicU64 = AtomicU64::new(0);
/// Since when it is on.
static BEGAN: Mutex<Option<Instant>> = Mutex::new(None);
static NEXT: AtomicU32 = AtomicU32::new(0);
/// Those that were drawn: the place, and what it was.
static DRAWN: Mutex<Vec<Drawn>> = Mutex::new(Vec::new());

/// What was drawn alone, as [`super::burst`] has it.
#[derive(Clone, Copy)]
pub(super) struct Drawn {
    place: u32,
    pub(super) work: u64,
    pub(super) program: u64,
    pub(super) into: u64,
    pub(super) list: u64,
}

thread_local! {
    /// The place of the draw this thread is at, once its first timestamp is taken.
    static AT: Cell<Option<u32>> = const { Cell::new(None) };
}

/// The card is there. Makes room for the timestamps, if this level is asked for.
pub(crate) fn prepare(device: &ID3D12Device) {
    if !super::asked().is_ok_and(|options| options.level >= DrawAlone::LEVEL && options.areas.contains(&DrawAlone::AREA)) {
        return;
    }
    match make(device) {
        Ok(lab) => _ = LAB.set(lab),
        Err(why) => super::not_available(&format!("what each draw costs alone: {why}")),
    }
}

fn make(device: &ID3D12Device) -> Result<Lab, String> {
    let desc = crate::render::clock::tap::room(u64::from(DRAWS) * 16);
    let room = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
    let (mut heap, mut answers, mut seen) = (None::<ID3D12QueryHeap>, None::<ID3D12Resource>, std::ptr::null_mut());
    // SAFETY: plain creations; the descriptions live for the calls. The buffer stays mapped as long as it lives.
    unsafe {
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).map_err(err("a queue to ask"))?;
        let rate = queue.GetTimestampFrequency().map_err(err("the card's clock"))? as f64;
        device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: DRAWS * 2, NodeMask: 0 }, &mut heap).map_err(err("timestamps"))?;
        device.CreateCommittedResource(&room, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut answers).map_err(err("room for timestamps"))?;
        let answers = answers.ok_or("no room for timestamps")?;
        answers.Map(0, None, Some(&mut seen)).map_err(err("timestamps for the processor"))?;
        Ok(Lab { heap: heap.ok_or("no timestamps")?, answers, seen: seen as usize, rate })
    }
}

#[inline]
pub(super) fn on() -> bool {
    ON.load(Relaxed)
}

/// A burst is over: the lab comes next, if it is asked for.
pub(super) fn follows(mark: u64) -> bool {
    let comes = LAB.get().is_some() && wants::<DrawAlone>() && !busy();
    if comes {
        MARK.store(mark, Relaxed);
        UNTIL.store(AFTER, Relaxed);
    }
    comes
}

/// It is at work, or will be.
pub(super) fn busy() -> bool {
    [&UNTIL, &LASTS, &WAITS].iter().any(|n| n.load(Relaxed) != 0)
}

/// The card waits here until it is through with everything before it.
pub(super) fn alone(list: &ID3D12GraphicsCommandList7) {
    let all = D3D12_GLOBAL_BARRIER {
        SyncBefore: D3D12_BARRIER_SYNC_ALL,
        SyncAfter: D3D12_BARRIER_SYNC_ALL,
        AccessBefore: D3D12_BARRIER_ACCESS_COMMON,
        AccessAfter: D3D12_BARRIER_ACCESS_COMMON,
    };
    let group = D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &all } };
    // SAFETY: a list that is open; the barrier lives for the call.
    unsafe { list.Barrier(&[group]) };
}

/// The next thing this thread records into `list` is a draw or a dispatch.
#[cold]
pub(crate) fn before(list: &ID3D12GraphicsCommandList7) {
    let Some(lab) = LAB.get() else { return };
    let place = NEXT.fetch_add(1, Relaxed);
    AT.set((place < DRAWS).then_some(place));
    if place < DRAWS {
        alone(list);
        // SAFETY: as in `alone`; a place of its own.
        unsafe { list.EndQuery(&lab.heap, D3D12_QUERY_TYPE_TIMESTAMP, place * 2) };
    }
}

/// It is recorded. `what`: what it was, asked for only if it has its place.
#[cold]
pub(super) fn after(list: &ID3D12GraphicsCommandList7, what: impl FnOnce() -> Drawn) {
    let (Some(lab), Some(place)) = (LAB.get(), AT.take()) else { return };
    alone(list);
    // SAFETY: as in `before`; the answers have a place for both.
    unsafe {
        list.EndQuery(&lab.heap, D3D12_QUERY_TYPE_TIMESTAMP, place * 2 + 1);
        list.ResolveQueryData(&lab.heap, D3D12_QUERY_TYPE_TIMESTAMP, place * 2, 2, &lab.answers, u64::from(place) * 16);
    }
    DRAWN.lock().unwrap_or_else(PoisonError::into_inner).push(Drawn { place, ..what() });
}

impl Drawn {
    pub(super) fn new(list: u64, work: u64, program: u64, into: u64) -> Drawn {
        Drawn { place: 0, work, program, into, list }
    }
}

/// Counts one down; whether that was the last.
fn over(n: &AtomicU32) -> bool {
    n.load(Relaxed) != 0 && n.fetch_sub(1, Relaxed) == 1
}

/// A frame of the engine's is over.
pub(super) fn frame() {
    let Some(lab) = LAB.get() else { return };
    if over(&UNTIL) {
        // SAFETY: our own buffer, mapped as long as it lives; the card is through with what it wrote there before ([`READ`]).
        unsafe { std::ptr::write_bytes(lab.seen as *mut u8, 0, DRAWS as usize * 16) };
        NEXT.store(0, Relaxed);
        *BEGAN.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
        LASTS.store(FRAMES, Relaxed);
        ON.store(true, Relaxed);
    } else if over(&LASTS) {
        ON.store(false, Relaxed);
        WAITS.store(READ, Relaxed);
        let lasted = BEGAN.lock().unwrap_or_else(PoisonError::into_inner).map_or(0, |began| began.elapsed().as_nanos() as u64);
        let draws = NEXT.load(Relaxed);
        note!(Lab { mark: MARK.load(Relaxed), frames: FRAMES.into(), lasted, draws: draws.into(), without: draws.saturating_sub(DRAWS).into() });
    } else if over(&WAITS) {
        read(lab);
    }
}

/// The journal has ended.
pub(super) fn nobody_asks() {
    if on() {
        ON.store(false, Relaxed);
    }
}

fn read(lab: &Lab) {
    let drawn = std::mem::take(&mut *DRAWN.lock().unwrap_or_else(PoisonError::into_inner));
    // (Its own copy: the next mark's lab may begin while the thread below still writes this one down.)
    // SAFETY: as in `frame`; the card has written them, and nothing does now.
    let answers = unsafe { std::slice::from_raw_parts(lab.seen as *const [u64; 2], DRAWS as usize) }.to_vec();
    let rate = lab.rate;
    let ns = move |ticks: u64| (ticks as f64 / rate * 1e9) as u64;
    let first = drawn.iter().map(|d| answers[d.place as usize][0]).filter(|&at| at != 0).min().unwrap_or(0);
    let mark = MARK.load(Relaxed);
    // (A few thousand at a time would fill the journal's room: its own thread writes meanwhile, but this one is faster.)
    std::thread::Builder::new()
        .name("journal lab".into())
        .spawn(move || {
            for chunk in drawn.chunks(500) {
                for d in chunk {
                    let [from, to] = answers[d.place as usize];
                    if from != 0 && to >= from {
                        note!(DrawAlone { mark, list: d.list, work: d.work, program: d.program, into: d.into, began: ns(from - first), lasted: ns(to - from) });
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        })
        .map_or_else(|why| super::not_available(&format!("what each draw costs alone: {why}")), drop);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::Gpu;
    use windows::core::Interface;

    #[test]
    fn a_large_copy_takes_longer_than_a_small_one() {
        let Some(gpu) = Gpu::get() else { return };
        let lab = LAB.get_or_init(|| make(&gpu.device).expect("a lab"));
        let bytes = 32 << 20;
        let made = || crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_NONE);
        let (from, to) = (made(), made());
        gpu.run(|list| {
            let list: ID3D12GraphicsCommandList7 = list.cast().unwrap();
            for (n, bytes) in [bytes, 256].into_iter().enumerate() {
                before(&list);
                // SAFETY: buffers of this size; nobody else uses them.
                unsafe { list.CopyBufferRegion(&to, 0, &from, 0, bytes) };
                after(&list, || Drawn::new(n as u64, 0, 0, 0));
            }
        });
        let drawn = std::mem::take(&mut *DRAWN.lock().unwrap());
        // SAFETY: the card is through.
        let took = |d: &Drawn| unsafe { *(lab.seen as *const [u64; 2]).add(d.place as usize) };
        let [large, small] = [took(&drawn[0]), took(&drawn[1])];
        assert!(large[0] != 0 && large[1] - large[0] > small[1] - small[0] && small[0] >= large[1], "{large:?} {small:?}");
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }

    #[test]
    fn a_count_ends_once() {
        let n = AtomicU32::new(2);
        assert_eq!([over(&n), over(&n), over(&n)], [false, true, false]);
    }
}
