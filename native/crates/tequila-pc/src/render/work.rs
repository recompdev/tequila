//! How much of a frame the card works, for whoever shows what limits the frames (F2, F9, the menu).
//!
//! NVIDIA's driver would say how busy the card was in the last moments. But a pause in those moments (a picture is taken, something is loaded) makes that
//! far too little: 33 % was said between frames of 25 ms with 24 ms of work in each. And the question goes into the driver's kernel part, whose lock the
//! window's present needs as well. So, as in the classic version, the clock is our own: while somebody asks, each of our lists takes the card's time where
//! it begins and where it ends, on every queue that draws or computes, those of generated pictures too; the time in which any of them ran, for each
//! frame, is held against how long frames usually take ([`super::frames::usual`]): one long pause changes neither. While nobody asks, no list has a
//! clock. ([`super::clock`] tells the kinds of work apart, and is for looking into it.)
//!
//! The lists run on queues that do not wait for each other, and two of those may never write one buffer at a time, wherever in it ("simultaneous access"
//! in D3D12's words). So each list has a buffer of its own for its two answers ([`Room`]), made by whoever asks and never by a thread that records.
//!
//! What other programs draw is not in it, and neither are the pictures DLSS and XeSS generate: their libraries hand lists of their own to the card. So
//! with one of those the driver is asked as well while somebody looks ([`Beside`]), on a thread of its own, and the larger of the two figures counts.
//! `LARP_CARD_BUSY=driver`: the driver is asked too, once a second, whether anybody sees the figure or not.
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;

use super::recorder::Open;
use crate::d3d::err;

/// Lists that have a clock, by their number: the engine's, then the window's.
const LISTS: usize = 2048;
const WINDOWS: usize = 64;
const ALL: usize = LISTS + WINDOWS;
/// So many lists have their answers in memory made at once, and as much of it is one buffer's (the least there is).
const ROOM: usize = 32;
const EACH: u64 = D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT as u64;
/// So long after the last question there still is one (it comes about twice a second).
const ASKED: Duration = Duration::from_secs(3);
/// An answer is about so many frames at least: the lists of the last ones are not through yet when they are counted.
const FRAMES: u32 = 30;
/// So long after the last work known all before it is known, in milliseconds. (Lists of several queues run beside each other, and the window's are heard
/// of when they are used again.)
const KNOWN: f64 = 250.0;

/// Where a list is with its clock.
const NONE: u8 = 0;
const BEGUN: u8 = 1;
const ENDED: u8 = 2;

/// A buffer for the answers of each of [`ROOM`] lists, and where the processor sees them.
struct Room {
    answers: [(ID3D12Resource, usize); ROOM],
    /// (The last to go.)
    _heap: ID3D12Heap,
}

impl Room {
    fn new(device: &ID3D12Device) -> Result<Room, String> {
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: ROOM as u64 * EACH,
            Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() },
            Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
            ..Default::default()
        };
        let mut heap: Option<ID3D12Heap> = None;
        // SAFETY: a plain creation.
        unsafe { device.CreateHeap(&desc, &mut heap) }.map_err(err("room for timestamps"))?;
        let heap = heap.ok_or("no room for timestamps")?;
        let mut all = Vec::with_capacity(ROOM);
        for i in 0..ROOM as u64 {
            let (mut buffer, mut seen): (Option<ID3D12Resource>, _) = (None, std::ptr::null_mut());
            // SAFETY: a place of its own in the heap, which is kept with it. It stays mapped as long as it lives.
            unsafe {
                device
                    .CreatePlacedResource(&heap, i * EACH, &super::space::buffer_desc(EACH, D3D12_RESOURCE_FLAG_NONE), D3D12_RESOURCE_STATE_COPY_DEST, None, &mut buffer)
                    .map_err(err("room for timestamps"))?;
                let buffer = buffer.ok_or("no room for timestamps")?;
                buffer.Map(0, None, Some(&mut seen)).map_err(err("timestamps for the processor"))?;
                all.push((buffer, seen as usize));
            }
        }
        Ok(Room { answers: all.try_into().map_err(|_| "no room for timestamps")?, _heap: heap })
    }
}

struct Work {
    heap: ID3D12QueryHeap,
    /// The answers of [`ROOM`] lists each, once there were so many lists. (None: there is no memory for them, and such a list has no clock.)
    rooms: [OnceLock<Option<Room>>; ALL / ROOM],
    lists: [AtomicU8; ALL],
    sums: Mutex<Sums>,
    /// Queues that only compute have the same clock.
    one_clock: bool,
}

// SAFETY: D3D12 objects are free-threaded; a list's places are its own.
unsafe impl Send for Work {}
// SAFETY: as above.
unsafe impl Sync for Work {}

/// Of the frames since the last answer.
#[derive(Default)]
struct Sums {
    /// Ticks of a millisecond.
    rate: f64,
    frames: u32,
    busy: u64,
    /// From when to when lists ran that are not counted yet, the first to begin first; and when the last of all was through.
    ran: BinaryHeap<Reverse<(u64, u64)>>,
    newest: u64,
    /// Up to where the card's work is counted (nought: none is yet).
    last: u64,
    answer: Option<f32>,
}

impl Sums {
    /// The card worked from one tick to the other. (Told in any order; what overlaps counts once.)
    fn worked(&mut self, from: u64, to: u64) {
        if from < to {
            self.ran.push(Reverse((from, to)));
            self.newest = self.newest.max(to);
        }
    }

    /// A frame is over.
    fn frame(&mut self) {
        let known = self.newest.saturating_sub((KNOWN * self.rate) as u64);
        while let Some(&Reverse((from, to))) = self.ran.peek().filter(|ran| ran.0.1 <= known) {
            self.ran.pop();
            self.busy += to.saturating_sub(from.max(self.last));
            self.last = self.last.max(to);
        }
        self.frames += u32::from(self.last > 0);
    }

    /// How much of a frame the card works, in percent, if one usually takes `usual`.
    fn share(&mut self, usual: Duration) -> Option<f32> {
        if self.frames >= FRAMES && self.rate > 0.0 && !usual.is_zero() {
            let each = self.busy as f64 / self.rate / f64::from(self.frames);
            self.answer = Some((each / (usual.as_secs_f64() * 1000.0) * 100.0).min(100.0) as f32);
            (self.frames, self.busy) = (0, 0);
        }
        self.answer
    }

    fn forget(&mut self) {
        *self = Sums { rate: self.rate, ..Sums::default() };
    }
}

impl Work {
    fn new(device: &ID3D12Device) -> Result<Work, String> {
        let count = (2 * ALL) as u32;
        let of = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: count, NodeMask: 0 };
        // SAFETY: plain creations; the descriptions live for the calls.
        unsafe {
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).map_err(err("a queue to ask"))?;
            let rate = queue.GetTimestampFrequency().map_err(err("the card's clock"))? as f64 / 1000.0;
            let one_clock = one_clock(device, &queue, rate).unwrap_or(false);
            let mut heap: Option<ID3D12QueryHeap> = None;
            device.CreateQueryHeap(&of, &mut heap).map_err(err("timestamps"))?;
            let heap = heap.ok_or("no timestamps")?;
            let rooms = [const { OnceLock::new() }; ALL / ROOM];
            // (The window's lists are few.)
            _ = rooms[LISTS / ROOM].set(Some(Room::new(device)?));
            Ok(Work { heap, rooms, lists: [const { AtomicU8::new(NONE) }; ALL], sums: Mutex::new(Sums { rate, ..Sums::default() }), one_clock })
        }
    }

    /// There are so many of the engine's lists: all of them get room for their answers. (Never while one is recorded: the driver may take its time.)
    fn makes_room(&self, device: &ID3D12Device, lists: usize) {
        let mut more = false;
        for room in &self.rooms[..lists.min(LISTS).div_ceil(ROOM)] {
            room.get_or_init(|| {
                more = true;
                Room::new(device).inspect_err(|why| tracing::warn!("PC renderer: some of the card's work is not timed: {why}")).ok()
            });
        }
        if more {
            // (Until now some of the work was not in it.)
            self.sums().forget();
        }
    }

    /// Where the answers of list `number` go, and are seen.
    fn answers(&self, number: usize) -> Option<&(ID3D12Resource, usize)> {
        self.rooms.get(number / ROOM)?.get()?.as_ref().map(|room| &room.answers[number % ROOM])
    }

    fn sums(&self) -> MutexGuard<'_, Sums> {
        self.sums.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begins(&self, list: &ID3D12GraphicsCommandList7, number: usize, asked: bool) {
        let Some(is) = self.lists.get(number) else { return };
        let asked = asked && self.answers(number).is_some();
        is.store(if asked { BEGUN } else { NONE }, Relaxed);
        if asked {
            // SAFETY: a list that is open; a place of its own in the heap.
            unsafe { list.EndQuery(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, 2 * number as u32) };
        }
    }

    fn ends(&self, list: &ID3D12GraphicsCommandList7, number: usize) {
        let Some(is) = self.lists.get(number).filter(|is| is.load(Relaxed) == BEGUN) else { return };
        let Some((answers, _)) = self.answers(number) else { return };
        let first = 2 * number as u32;
        // SAFETY: as above; the answers are this list's alone, whatever queue it goes to.
        unsafe {
            list.EndQuery(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, first + 1);
            list.ResolveQueryData(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, first, 2, answers, 0);
        }
        is.store(ENDED, Release);
    }

    fn discarded(&self, number: usize) {
        if let Some(is) = self.lists.get(number) {
            is.store(NONE, Release);
        }
    }

    fn landed(&self, number: usize) {
        if self.lists.get(number).is_some_and(|list| list.swap(NONE, AcqRel) == ENDED)
            && let Some(&(_, seen)) = self.answers(number)
        {
            // SAFETY: the answers of this list, which the card has written: the list is through, and is not used again before this call is.
            let [from, to] = unsafe { (seen as *const [u64; 2]).read_volatile() };
            self.sums().worked(from, to);
        }
    }
}

/// Whether a queue that only computes tells the same time as `queue`, whose clock has `rate` ticks a millisecond.
///
/// # Safety
/// A live device and a queue of it.
unsafe fn one_clock(device: &ID3D12Device, queue: &ID3D12CommandQueue, rate: f64) -> windows::core::Result<bool> {
    let mut a_second = 0;
    // SAFETY: the caller's; plain questions with places for the answers.
    unsafe {
        let other: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_COMPUTE, ..Default::default() })?;
        if windows_sys::Win32::System::Performance::QueryPerformanceFrequency(&mut a_second) == 0 {
            return Ok(false);
        }
        let (mut card, mut here) = ([0u64; 2], [0u64; 2]);
        for (i, queue) in [queue, &other].into_iter().enumerate() {
            queue.GetClockCalibration(&mut card[i], &mut here[i])?;
        }
        let passed = here[1].wrapping_sub(here[0]) as i64 as f64 / a_second as f64 * 1000.0;
        let told = card[1].wrapping_sub(card[0]) as i64 as f64 / rate;
        Ok(other.GetTimestampFrequency()? == queue.GetTimestampFrequency()? && (told - passed).abs() < 1.0)
    }
}

static WORK: OnceLock<Option<Work>> = OnceLock::new();
/// Milliseconds of [`time`] until which there is a question.
static UNTIL: AtomicU64 = AtomicU64::new(0);
/// So many lists of the engine's there are, as far as any was opened.
static MADE: AtomicUsize = AtomicUsize::new(0);

fn time() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn asked() -> bool {
    let until = UNTIL.load(Relaxed);
    until > 0 && time() < until
}

fn there() -> Option<&'static Work> {
    WORK.get()?.as_ref()
}

/// A list was opened.
#[inline]
pub(super) fn begins(open: &Open) {
    if open.number >= MADE.load(Relaxed) {
        MADE.fetch_max(open.number + 1, Relaxed);
    }
    // (The places behind those are the window's.)
    if let Some(work) = there().filter(|_| open.number < LISTS) {
        work.begins(&open.list, open.number, asked());
    }
}

/// It is closed next.
#[inline]
pub(super) fn ends(open: &Open) {
    if let Some(work) = there().filter(|_| open.number < LISTS) {
        work.ends(&open.list, open.number);
    }
}

/// The card is through with list `number`, which draws (0) or only computes.
#[inline]
pub(super) fn landed(kind: usize, number: usize) {
    if let Some(work) = there().filter(|work| number < LISTS && (kind == 0 || work.one_clock)) {
        work.landed(number);
    }
}

/// The window's list `number`, which was just begun: the card is through with it as it was before. `computes`: it does nothing else.
pub(super) fn window_begins(list: &ID3D12GraphicsCommandList7, number: usize, computes: bool) {
    if let Some(work) = there().filter(|work| number < WINDOWS && (!computes || work.one_clock)) {
        work.landed(LISTS + number);
        work.begins(list, LISTS + number, asked());
    }
}

/// It is closed next.
pub(super) fn window_ends(list: &ID3D12GraphicsCommandList7, number: usize) {
    if let Some(work) = there().filter(|_| number < WINDOWS) {
        work.ends(list, LISTS + number);
    }
}

/// This window recording will never execute. In particular, a failed Close may have marked its query as ended.
pub(super) fn window_discarded(number: usize) {
    if let Some(work) = there().filter(|_| number < WINDOWS) {
        work.discarded(LISTS + number);
    }
}

pub(super) fn frame() {
    if let Some(work) = there() {
        let mut sums = work.sums();
        if asked() { sums.frame() } else { sums.forget() }
    }
}

/// The clock is made as the renderer starts, before there is a picture: making a queue and asking it for its clock holds up the card's driver, and
/// the first question comes from whoever draws a panel in the middle of a present. Lists are timed only from that question on.
pub(super) fn start(device: &ID3D12Device) {
    start_in(&WORK, device);
}

fn start_in(once: &OnceLock<Option<Work>>, device: &ID3D12Device) {
    once.get_or_init(|| Work::new(device).inspect_err(|why| tracing::warn!("PC renderer: the card's work is not timed: {why}")).ok());
}

/// How much of a frame the card works, in percent. Nothing in the first second somebody asks.
pub(super) fn share() -> Option<f32> {
    share_on(&super::card::get()?.device, super::frames::usual())
}

pub(super) fn share_on(device: &ID3D12Device, usual: Duration) -> Option<f32> {
    share_in(&WORK, device, usual)
}

/// (Makes no clock, see [`start`]: only room for the answers of lists that had none so far, on the thread that asks.)
fn share_in(once: &OnceLock<Option<Work>>, device: &ID3D12Device, usual: Duration) -> Option<f32> {
    let work = once.get()?.as_ref()?;
    work.makes_room(device, MADE.load(Relaxed));
    UNTIL.store(time() + ASKED.as_millis() as u64, Relaxed);
    work.sums().share(usual)
}

/// Whether NVIDIA's driver is asked as well, all the time.
pub(super) fn by_driver() -> bool {
    static DRIVER: OnceLock<bool> = OnceLock::new();
    *DRIVER.get_or_init(|| std::env::var("LARP_CARD_BUSY").is_ok_and(|v| v.trim() == "driver"))
}

/// Whether there can be no clock of our own on this card. (Nobody knows before the first question.)
pub(super) fn has_none() -> bool {
    WORK.get().is_some_and(Option::is_none)
}

/// How busy the card is, by the driver's word and by our own: a pause makes the driver's too little, and what other programs draw ours.
pub(super) fn busier(driver: Option<f32>, own: Option<f32>) -> Option<f32> {
    driver.into_iter().chain(own).reduce(f32::max)
}

/// The driver's figure, for a present that never waits for the driver: a thread of its own asks it once a second while somebody wants to know.
struct Beside {
    /// The last answer, in bits; [`Self::UNKNOWN`] while there is none.
    said: AtomicU32,
    /// Milliseconds of [`time`] until which somebody wants to know.
    until: AtomicU64,
}

static BESIDE: Beside = Beside::new();

impl Beside {
    /// (No number, so no percentage either.)
    const UNKNOWN: u32 = u32::MAX;
    const EVERY: Duration = Duration::from_secs(1);

    const fn new() -> Beside {
        Beside { said: AtomicU32::new(Self::UNKNOWN), until: AtomicU64::new(0) }
    }

    /// Somebody wants to know at `now`: what was said last.
    fn wanted(&self, now: u64) -> Option<f32> {
        self.until.store(now + ASKED.as_millis() as u64, Relaxed);
        Some(self.said.load(Relaxed)).filter(|&said| said != Self::UNKNOWN).map(f32::from_bits)
    }

    /// A second is over: the driver is asked if somebody still wants to know, and an old answer is none.
    fn second(&self, now: u64, ask: impl FnOnce() -> Option<f32>) {
        let said = if now < self.until.load(Relaxed) { ask() } else { None };
        self.said.store(said.map_or(Self::UNKNOWN, f32::to_bits), Relaxed);
    }
}

/// How busy the card was by the driver's last word. Nothing in the first second somebody asks, and where there is no thread for it.
pub(super) fn driver_beside() -> Option<f32> {
    static STARTED: std::sync::Once = std::sync::Once::new();
    let said = BESIDE.wanted(time());
    STARTED.call_once(|| {
        let asks = || loop {
            BESIDE.second(time(), super::driver_profile::busy);
            std::thread::sleep(Beside::EVERY);
        };
        if let Err(why) = std::thread::Builder::new().name("pc-card-busy".into()).spawn(asks) {
            tracing::warn!("PC renderer: the driver is not asked how busy the card is: {why}");
        }
    });
    said
}

#[cfg(test)]
mod tests {
    use super::super::testgpu::{Gpu, committed};
    use super::*;
    use windows::core::Interface;

    /// Frames of 25 ms with 24 ms of work in each, and a pause of 700 ms: the driver's count said 33 % there.
    #[test]
    fn a_pause_does_not_make_the_card_idle() {
        let mut sums = Sums { rate: 1000.0, ..Sums::default() };
        let usual = Duration::from_micros(25_200);
        let mut now = 1_000_000;
        for frame in 0..FRAMES {
            assert_eq!(sums.share(usual), None);
            // (Two lists, the second begun before the first is over.)
            sums.worked(now, now + 14_000);
            sums.worked(now + 12_000, now + 24_000);
            sums.frame();
            now += if frame == 12 { 700_000 } else { 25_200 };
        }
        // (The first of them were over before any work was known to be all there was.)
        assert_eq!(sums.share(usual), None);
        for _ in 0..FRAMES {
            sums.worked(now, now + 24_000);
            sums.frame();
            now += 25_200;
        }
        let own = sums.share(usual);
        assert!(own.is_some_and(|own| (95.0..96.0).contains(&own)), "{own:?}");
        assert_eq!(busier(Some(33.0), own), own);
        // Until there are enough frames again it stays; a card with little to do says so.
        assert_eq!(sums.share(usual), own);
        for _ in 0..2 {
            sums.share(usual);
            for _ in 0..FRAMES {
                sums.worked(now, now + 6_300);
                sums.frame();
                now += 25_200;
            }
        }
        assert_eq!(sums.share(usual).map(f32::round), Some(25.0));
        assert_eq!((busier(Some(98.0), Some(25.0)), busier(None, Some(25.0)), busier(Some(40.0), None), busier(None, None)), (Some(98.0), Some(25.0), Some(40.0), None));
        sums.forget();
        assert_eq!((sums.share(usual), sums.rate), (None, 1000.0));
    }

    #[test]
    fn the_driver_is_asked_only_while_somebody_wants_to_know() {
        let beside = Beside::new();
        beside.second(5_000, || unreachable!("nobody asked"));
        assert_eq!(beside.wanted(5_100), None, "nothing is known in the first second");
        beside.second(6_000, || Some(98.0));
        // (What DLSS generates is in the driver's figure only.)
        assert_eq!(busier(beside.wanted(6_100), Some(86.0)), Some(98.0));
        // A driver that does not answer leaves our own figure.
        beside.second(7_000, || None);
        assert_eq!(busier(beside.wanted(7_100), Some(86.0)), Some(86.0));
        // Nobody looks any more: no question, and what was said then is not shown to who looks next.
        beside.second(8_000, || Some(97.0));
        beside.second(7_100 + ASKED.as_millis() as u64, || unreachable!("nobody asked for long"));
        assert_eq!(beside.wanted(60_000), None);
    }

    /// Queues beside each other: what runs at the same time counts once, in whatever order it is heard of.
    #[test]
    fn queues_beside_each_other_count_once() {
        let usual = Duration::from_millis(25);
        let share = |late: bool| {
            let mut sums = Sums { rate: 1000.0, ..Sums::default() };
            let mut now = 1_000_000;
            let mut kept = Vec::new();
            for _ in 0..3 * FRAMES {
                sums.worked(now, now + 10_000);
                // (A generated picture: half of it beside the engine's work. Told two frames later, if at all late.)
                kept.push((now + 5_000, now + 15_000));
                if !late || kept.len() > 2 {
                    let (from, to) = kept.remove(0);
                    sums.worked(from, to);
                }
                sums.frame();
                now += 25_000;
            }
            sums.share(usual).unwrap()
        };
        assert!([share(false), share(true)].iter().all(|s| (s - 60.0).abs() < 1.5), "{} {}", share(false), share(true));
    }

    #[test]
    fn a_discarded_window_query_never_reads_the_previous_list() {
        let Some(gpu) = super::super::screen::tests::presentation_test_gpu() else {
            eprintln!("skipped: no D3D12 WARP device for the discarded query test");
            return;
        };
        // Work is local to this test; it never initializes the process-wide clock.
        let work = Work::new(&gpu.device).expect("timestamps");
        let number = LISTS + 1;
        let bytes = 4 << 20;
        let [from, to] = [(); 2].map(|()| committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_NONE));
        gpu.run(|list| {
            work.begins(list, number, true);
            // SAFETY: buffers of this size, used only by this list.
            unsafe { list.CopyBufferRegion(&to, 0, &from, 0, bytes) };
            work.ends(list, number);
        });
        work.landed(number);
        assert_eq!(work.sums().ran.len(), 1, "the earlier, executed list left a real timestamp interval");

        // Record new queries at the same place, without executing them.
        // SAFETY: a newly created list and allocator, never sent to a queue.
        let (allocator, list): (ID3D12CommandAllocator, ID3D12GraphicsCommandList) = unsafe {
            let allocator = gpu.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let list = gpu.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
            (allocator, list)
        };
        let list: ID3D12GraphicsCommandList7 = list.cast().unwrap();
        work.begins(&list, number, true);
        work.ends(&list, number);
        assert_eq!(work.lists[number].load(Relaxed), ENDED);
        work.discarded(number);
        work.landed(number);
        assert_eq!(work.sums().ran.len(), 1, "the discarded recording did not count the old interval again");
        assert_eq!(work.lists[number].load(Relaxed), NONE);
        drop(list);
        drop(allocator);
    }

    /// In play the clock begins when a panel opens, on every queue at once. With `TEQUILA_D3D_DEBUG=1` the debug layer hears of two that write one buffer.
    #[test]
    fn queues_beside_each_other_write_no_buffer_together() {
        let Some(gpu) = Gpu::get() else { return };
        let work = Work::new(&gpu.device).expect("timestamps");
        let lists = 3 * ROOM;
        work.makes_room(&gpu.device, lists);
        let all: Vec<_> = (0..lists).chain(LISTS..LISTS + 16).map(|n| work.answers(n).expect("room").clone()).collect();
        for (i, (buffer, seen)) in all.iter().enumerate() {
            assert!(all[..i].iter().all(|(b, s)| b != buffer && s.abs_diff(*seen) >= 16), "two lists have one buffer");
        }
        assert!(work.answers(lists).is_none() && work.answers(ALL).is_none());
        gpu.complaints();
        // SAFETY: plain creations; lists that each run once, at the same time as far as the card is told, and are through before anything goes.
        unsafe {
            let fence: ID3D12Fence = gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let mut kept = Vec::new();
            for (i, kind) in [D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_LIST_TYPE_COMPUTE, D3D12_COMMAND_LIST_TYPE_COMPUTE].into_iter().enumerate() {
                let queue: ID3D12CommandQueue = gpu.device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() }).unwrap();
                let allocator: ID3D12CommandAllocator = gpu.device.CreateCommandAllocator(kind).unwrap();
                let list: ID3D12GraphicsCommandList = gpu.device.CreateCommandList(0, kind, &allocator, None).unwrap();
                let list: ID3D12GraphicsCommandList7 = list.cast().unwrap();
                work.begins(&list, i, true);
                work.ends(&list, i);
                list.Close().unwrap();
                // (All wait for the processor: none is over before the last is sent.)
                queue.Wait(&fence, 1).unwrap();
                queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
                let done: ID3D12Fence = gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
                queue.Signal(&done, 1).unwrap();
                kept.push((queue, allocator, list, done));
            }
            fence.Signal(1).unwrap();
            for (i, (.., done)) in kept.iter().enumerate() {
                done.SetEventOnCompletion(1, Default::default()).unwrap();
                work.landed(i);
            }
        }
        assert!((0..4).all(|i| work.lists[i].load(Relaxed) == NONE));
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }

    #[test]
    fn the_clock_is_made_at_the_start_and_never_by_a_question() {
        let Some(gpu) = Gpu::get() else { return };
        let (once, usual) = (OnceLock::new(), Duration::from_millis(16));
        assert_eq!(share_in(&once, &gpu.device, usual), None);
        assert!(once.get().is_none(), "a question makes no clock");
        start_in(&once, &gpu.device);
        let made: *const Work = once.get().and_then(Option::as_ref).expect("a clock");
        assert_eq!(share_in(&once, &gpu.device, usual), None, "nothing is known yet");
        start_in(&once, &gpu.device);
        assert!(std::ptr::eq(made, once.get().and_then(Option::as_ref).expect("a clock")));
    }

    #[test]
    fn a_list_is_timed_from_its_beginning_to_its_end() {
        let Some(gpu) = Gpu::get() else { return };
        let work = Work::new(&gpu.device).expect("timestamps");
        let bytes = 32 << 20;
        let [from, to] = [(); 2].map(|()| committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_NONE));
        let run = |number, asked| {
            gpu.run(|list| {
                let list: ID3D12GraphicsCommandList7 = list.cast().unwrap();
                work.begins(&list, number, asked);
                // SAFETY: buffers of this size; nobody else uses them.
                unsafe { list.CopyBufferRegion(&to, 0, &from, 0, bytes) };
                work.ends(&list, number);
            });
            work.landed(number);
            work.sums().ran.iter().map(|ran| ran.0.1 - ran.0.0).sum::<u64>()
        };
        // (Nobody makes room while a list is recorded: until somebody asked again there is no clock.)
        assert_eq!((run(5, true), run(LISTS - 1, true)), (0, 0));
        work.makes_room(&gpu.device, 10);
        assert_eq!((run(5, false), run(ALL, true)), (0, 0));
        let one = run(5, true);
        assert!(one > 0 && run(9, true) > one && run(LISTS, true) > one);
        // (It lands once.)
        let before = work.sums().ran.len();
        work.landed(9);
        assert_eq!((work.sums().ran.len(), before), (3, 3));
        // (Queues that compute tell the same time on every card seen so far; where they do not, their lists are left out.)
        eprintln!("one clock: {}", work.one_clock);
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }
}
