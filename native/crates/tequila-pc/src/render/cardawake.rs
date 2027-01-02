//! Keeps the card awake while the game draws next to nothing (`docs/PC_RENDER.md`, "Pace"). From Tequila's `crates/larp-gpu/src/cardawake.rs`
//! (GPL-3.0-or-later). Once the game rests because nobody touches it ([`super::idle`]) the card may sleep too.
//!
//! Behind its pause menu, on the black screen between two scenes and while a
//! save loads, the title gives the card a few draws a frame. The driver takes
//! the clocks down within half a second and brings them back 200 to 300 ms
//! after the load does (RTX 4080 SUPER, 2026-12-23: the core from 2,745 to
//! 800 MHz and then to 210, the memory from 11,501 to 5,001 and then to 405).
//! The first four or five frames behind every menu took 40 to 57 ms for it and
//! not 22, the first ones behind a black screen up to 96.
//!
//! NVIDIA's low latency mode has a switch that keeps the card at its highest
//! performance state whatever the load, the "boost" of Reflex, and it does not
//! depend on the mode itself. It is given while the frames are that light
//! ([`super::reflex::lift`]) and taken back once the world is drawn again,
//! whose own load keeps the clocks up. It costs about 20 W there and nothing
//! in play.
//!
//! The boost holds the memory's clock, and the core's only as far as there is
//! something to do: the menu's 77 draws a frame keep it at 2,000 MHz, a black
//! screen's three let it fall to 780. There the card is given something to do
//! ([`Load`]): one group of threads that counts, on a compute queue of its own.
//!
//! That queue is not beside the title's: what the graphics queue is given waits
//! until the count that runs is over. In Tequila one count takes 42 ms on a 4080
//! and goes out with every black frame, so the frame after it stood for 39.5 ms
//! wherever a scene was cut with an empty frame (38 of the 39 late frames of 13
//! drives and play tests that had waited 36 to 43 ms for the card, 12-24). Here
//! one takes little more than a millisecond, a thread of ours sends the next when
//! it is over ([`Counts`]), and it stops as soon as the title draws again; and an
//! empty frame between two shots is no black screen yet.
//!
//! Not for ever: whoever leaves the game in its menu has an idle card again
//! after [`MOST`], and nothing counts for longer than [`MOST_DARK`].
//!
//! The counting is off unless it is asked for: on an RTX 4070 Ti (driver 621.47)
//! its first count now and then never came back, the graphics queue stood still
//! with it, and the game could not be ended (2027-01-01). `LARP_CARD_AWAKE=1`
//! turns both on, `load` only the counting, `0` neither; without it there is
//! the boost alone.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::Interface;

/// A frame of fewer draws is a light one: the title's menus have 3 to 80, its
/// world thousands.
const LIGHT: u64 = 500;
/// So many light frames in a row begin a light stretch. A single one is the
/// frame without a picture between two shots of a cutscene, and the clocks
/// only fall some tenths of a second into it.
const BEGINS: u32 = 4;
/// The frames have to be heavy for this long before the card is let go.
const ENDS: Duration = Duration::from_millis(1500);
/// How long one stretch keeps the card awake at most.
const MOST: Duration = Duration::from_secs(180);
/// A frame of fewer draws leaves the card nothing to do: a black screen has 3
/// to 11, a loading screen not many more.
const DARK: u64 = 30;
/// How long one stretch is given something to do at most.
const MOST_DARK: Duration = Duration::from_secs(60);
/// ... and how long for one frame: whatever the title does then, it shows no pictures.
const FRAME: Duration = Duration::from_millis(250);

struct Watch {
    /// The light frames in a row, and those with nothing in them.
    light: u32,
    dark: u32,
    /// When the light stretch began, and the heavy one after it.
    since: Option<Instant>,
    heavy: Option<Instant>,
    awake: bool,
}

impl Watch {
    const fn new() -> Self {
        Self { light: 0, dark: 0, since: None, heavy: None, awake: false }
    }

    /// A frame of `draws` was presented at `now`: whether the card is to be
    /// kept awake from here on.
    fn frame(&mut self, draws: u64, now: Instant) -> bool {
        self.dark = if draws < DARK { self.dark.saturating_add(1) } else { 0 };
        if draws < LIGHT {
            self.heavy = None;
            self.light = self.light.saturating_add(1);
            let since = *self.since.get_or_insert(now);
            self.awake = (self.awake || self.light >= BEGINS) && now.duration_since(since) < MOST;
        } else {
            self.light = 0;
            if now.duration_since(*self.heavy.get_or_insert(now)) >= ENDS {
                (self.awake, self.since) = (false, None);
            }
        }
        self.awake
    }

    /// Whether the frames up to the one presented at `now` leave an awake card
    /// with nothing to do.
    fn dark(&self, now: Instant) -> bool {
        self.awake && self.dark >= BEGINS && self.since.is_some_and(|since| now.duration_since(since) < MOST_DARK)
    }
}

/// How often [`COUNTS`] goes round: 1.3 ms on a 4080. The title's next frame waits for so much at the most.
const ROUNDS: u32 = 125_000;
/// Before the world is drawn a frame gets so many counts and no more: the title loads, and the card has some of that to do.
const STARTING: u32 = 2;

/// One group that only counts. Its sum goes to a buffer nobody reads, so that no compiler leaves it out.
const COUNTS: &[u8] = include_bytes!("../../shaders/awake.dxil");

/// Something to do for a card that would fall asleep: [`COUNTS`], recorded
/// once and sent again whenever the last one has run.
struct Load {
    queue: ID3D12CommandQueue,
    list: ID3D12CommandList,
    fence: ID3D12Fence,
    sent: u64,
    /// When the card began and ended the last one, in ticks of its clock, and how many make a millisecond.
    times: usize,
    rate: f64,
    /// What the list needs as long as it is sent.
    _kept: (ID3D12CommandAllocator, ID3D12RootSignature, ID3D12PipelineState, [ID3D12Resource; 2], ID3D12QueryHeap),
}

// SAFETY: D3D12's queues, lists, fences and device children may be used from any
// thread; what sends the list holds the lock it is kept under.
unsafe impl Send for Load {}

impl Load {
    fn new(device: &ID3D12Device) -> windows::core::Result<Self> {
        Self::of(device, ROUNDS)
    }

    fn of(device: &ID3D12Device, rounds: u32) -> windows::core::Result<Self> {
        // SAFETY: plain creation; the descriptions borrow what is alive here, and
        // the list's program, signature and buffer are kept beside it.
        unsafe {
            // (The program has its signature in it.)
            let root: ID3D12RootSignature = device.CreateRootSignature(0, COUNTS)?;
            let pso: ID3D12PipelineState = device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: COUNTS.as_ptr().cast(), BytecodeLength: COUNTS.len() },
                ..Default::default()
            })?;
            let mut sums: Option<ID3D12Resource> = None;
            device.CreateCommittedResource(
                &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                D3D12_HEAP_FLAG_NONE,
                &D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Width: 256,
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                    Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                    ..Default::default()
                },
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut sums,
            )?;
            let sums = sums.ok_or_else(windows::core::Error::empty)?;
            let kind = D3D12_COMMAND_LIST_TYPE_COMPUTE;
            let queue: ID3D12CommandQueue =
                device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() })?;
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind)?;
            let mut marks: Option<ID3D12QueryHeap> = None;
            device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut marks)?;
            let marks = marks.ok_or_else(windows::core::Error::empty)?;
            let mut said: Option<ID3D12Resource> = None;
            device.CreateCommittedResource(
                &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() },
                D3D12_HEAP_FLAG_NONE,
                &super::space::buffer_desc(256, D3D12_RESOURCE_FLAG_NONE),
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut said,
            )?;
            let said = said.ok_or_else(windows::core::Error::empty)?;
            // (It stays mapped as long as it lives.)
            let mut times = std::ptr::null_mut();
            said.Map(0, None, Some(&mut times))?;
            let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, kind, &allocator, &pso)?;
            list.SetComputeRootSignature(&root);
            list.SetComputeRoot32BitConstant(0, rounds, 0);
            list.SetComputeRootUnorderedAccessView(1, sums.GetGPUVirtualAddress());
            list.EndQuery(&marks, D3D12_QUERY_TYPE_TIMESTAMP, 0);
            list.Dispatch(1, 1, 1);
            // (The second time is taken when the count is over, not when it was begun.)
            list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() }]);
            list.EndQuery(&marks, D3D12_QUERY_TYPE_TIMESTAMP, 1);
            list.ResolveQueryData(&marks, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &said, 0);
            list.Close()?;
            Ok(Self {
                times: times as usize,
                rate: queue.GetTimestampFrequency()? as f64 / 1000.0,
                queue,
                list: list.cast()?,
                fence: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
                sent: 0,
                _kept: (allocator, root, pso, [sums, said], marks),
            })
        }
    }

    /// Sends it, and waits until the card is through with it. `false`: the device is gone.
    fn run(&mut self) -> windows::core::Result<bool> {
        self.sent += 1;
        // SAFETY: a closed list whose last run is over, and objects that live as long as `self`. (Without an event the call itself waits.)
        unsafe {
            self.queue.ExecuteCommandLists(&[Some(self.list.clone())]);
            self.queue.Signal(&self.fence, self.sent)?;
            self.fence.SetEventOnCompletion(self.sent, Default::default())?;
            Ok(self.fence.GetCompletedValue() != u64::MAX)
        }
    }

    /// From when until when the last one ran.
    fn ran(&self) -> [u64; 2] {
        // SAFETY: two times in memory that stays mapped, which the card has written: the list is through.
        unsafe { (self.times as *const [u64; 2]).read_volatile() }
    }
}

/// What a frame wants of the card: it counts until then, as long as the title has not drawn more than `drawn`, and `counts` times at the most.
#[derive(Clone, Copy)]
struct Wish {
    until: Instant,
    drawn: u64,
    counts: u32,
}

impl Wish {
    fn holds(&self, now: Instant, drawn: u64) -> bool {
        self.counts > 0 && now < self.until && drawn < self.drawn + DARK
    }
}

/// The thread that lets the card count, and what for.
#[derive(Default)]
struct Counts {
    wish: Mutex<Option<Wish>>,
    more: Condvar,
}

impl Counts {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Wish>> {
        self.wish.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The title's next frame is to find the card at work (`None`: it has enough to do again).
    fn wants(&self, wish: Option<Wish>) {
        let was = std::mem::replace(&mut *self.lock(), wish);
        if wish.is_some() {
            if was.is_some_and(|w| w.counts > 0) {
                BUSY.fetch_add(1, Relaxed);
            }
            self.more.notify_one();
        }
    }

    /// Waits until there is something to count for and takes one count of it.
    fn next(&self, drawn: impl Fn() -> u64) {
        let mut wish = self.lock();
        loop {
            match &mut *wish {
                Some(w) if w.holds(Instant::now(), drawn()) => {
                    w.counts -= 1;
                    return;
                }
                _ => *wish = None,
            }
            wish = self.more.wait(wish).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

static SENT: AtomicU64 = AtomicU64::new(0);
static BUSY: AtomicU64 = AtomicU64::new(0);
/// How long they took on the card since the last black screen, in microseconds: all of them, and the longest.
static TOOK: AtomicU64 = AtomicU64::new(0);
static LONGEST: AtomicU64 = AtomicU64::new(0);

/// Since when the count that is at work is out. One takes milliseconds.
static RUNS: Mutex<Option<Instant>> = Mutex::new(None);

/// For a game that stands still: whether its card came to an end with the last count.
pub(super) fn standing() -> String {
    let since = *RUNS.lock().unwrap_or_else(PoisonError::into_inner);
    told(SENT.load(Relaxed), since.map(|since| since.elapsed()))
}

fn told(done: u64, out: Option<Duration>) -> String {
    match out {
        Some(out) => format!("a count that keeps it awake is out for {:.1} s, {done} came back before", out.as_secs_f64()),
        None => format!("no count that keeps it awake is out, {done} came back"),
    }
}

/// How many counts went to the card, and how many frames came before those of the last one were through.
pub(super) fn counted() -> (u64, u64) {
    (SENT.load(Relaxed), BUSY.load(Relaxed))
}

/// Draws since the start, those of the frame at work too.
fn drawn() -> u64 {
    super::hooks::drawn().map_or(0, |[draws, ..]| draws)
}

/// The thread, begun when it is first wanted. (None: there is no card, or no thread.)
fn counts() -> Option<&'static Counts> {
    static COUNTS: OnceLock<Option<&'static Counts>> = OnceLock::new();
    *COUNTS.get_or_init(|| {
        let device = super::card::get()?.device.clone();
        let of: &'static Counts = Box::leak(Box::default());
        let work = move || {
            let mut load = Load::new(&device)?;
            loop {
                of.next(drawn);
                *RUNS.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
                let ran = load.run();
                *RUNS.lock().unwrap_or_else(PoisonError::into_inner) = None;
                if !ran? {
                    return Ok(());
                }
                SENT.fetch_add(1, Relaxed);
                let ran = load.ran();
                if let Some(clock) = super::clock::running() {
                    clock.counted(ran);
                }
                let took = (ran[1].saturating_sub(ran[0]) as f64 * 1000.0 / load.rate) as u64;
                TOOK.fetch_add(took, Relaxed);
                LONGEST.fetch_max(took, Relaxed);
            }
        };
        let work = move || {
            if let Err(e) = work() as windows::core::Result<()> {
                tracing::warn!(error = %e, "the card is given nothing more to do on black screens");
            }
        };
        std::thread::Builder::new().name("pc-awake".into()).spawn(work).ok()?;
        Some(of)
    })
}

/// `LARP_CARD_AWAKE`: whether the driver's boost is asked for, and whether the
/// card is given something to do. Only the boost by default (see above).
fn parts() -> (bool, bool) {
    static PARTS: OnceLock<(bool, bool)> = OnceLock::new();
    *PARTS.get_or_init(|| {
        let (boost, load) = parse(&std::env::var("LARP_CARD_AWAKE").unwrap_or_default());
        tracing::info!(boost, load, rounds = ROUNDS, "the card stays awake behind menus and black screens (LARP_CARD_AWAKE)");
        (boost, load)
    })
}

fn parse(value: &str) -> (bool, bool) {
    match value.trim() {
        "0" | "off" | "false" | "no" => (false, false),
        "load" => (false, true),
        "1" | "on" | "true" | "yes" => (true, true),
        _ => (true, false),
    }
}

/// At every present: how many draws its frame had.
pub(super) fn frame(draws: u64) {
    static WATCH: Mutex<Watch> = Mutex::new(Watch::new());
    let (boost, load) = parts();
    if !boost && !load {
        return;
    }
    let now = Instant::now();
    let (awake, dark) = {
        let mut watch = WATCH.lock().unwrap_or_else(PoisonError::into_inner);
        (watch.frame(draws, now), watch.dark(now))
    };
    let rests = super::idle::resting();
    let (awake, dark) = (awake && !rests, dark && !rests);
    if boost {
        super::reflex::lift(awake);
    }
    static COUNTING: AtomicBool = AtomicBool::new(false);
    if load && (dark || COUNTING.load(Relaxed)) {
        if COUNTING.swap(dark, Relaxed) && !dark {
            tracing::info!("behind a black screen: the card has counted {} times so far, since the last one for {:.1} ms, {:.2} ms the longest", SENT.load(Relaxed),
                TOOK.swap(0, Relaxed) as f64 / 1000.0, LONGEST.swap(0, Relaxed) as f64 / 1000.0);
        }
        let counts_at_most = if super::frames::world_drawn() { u32::MAX } else { STARTING };
        let wish = dark.then(|| Wish { until: now + FRAME, drawn: drawn(), counts: counts_at_most });
        if let Some(of) = counts() {
            of.wants(wish);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_that_never_came_back_is_told_of() {
        assert_eq!(told(0, Some(Duration::from_millis(5_250))), "a count that keeps it awake is out for 5.2 s, 0 came back before");
        assert_eq!(told(41, None), "no count that keeps it awake is out, 41 came back");
    }

    /// Frames of `draws` for `ms` at 60 a second: what the last one says.
    fn play(w: &mut Watch, at: &mut Instant, draws: u64, ms: u64) -> bool {
        let end = *at + Duration::from_millis(ms);
        let mut awake = w.awake;
        while *at < end {
            awake = w.frame(draws, *at);
            *at += Duration::from_micros(16_667);
        }
        awake
    }

    #[test]
    fn a_menu_keeps_the_card_awake_and_the_world_lets_it_go() {
        let (mut w, mut at) = (Watch::new(), Instant::now());
        assert!(!play(&mut w, &mut at, 6000, 5000));
        assert!(play(&mut w, &mut at, 77, 100), "before the clocks have fallen");
        assert!(play(&mut w, &mut at, 77, 20_000));
        assert!(play(&mut w, &mut at, 6000, 1000), "still while the clocks come back");
        assert!(!play(&mut w, &mut at, 6000, 1000));
        // The next one begins anew.
        assert!(play(&mut w, &mut at, 3, 2100));
    }

    #[test]
    fn one_empty_frame_between_two_shots_changes_nothing() {
        let (mut w, mut at) = (Watch::new(), Instant::now());
        for _ in 0..20 {
            assert!(!play(&mut w, &mut at, 9000, 700));
            assert!(!play(&mut w, &mut at, 0, 17));
        }
    }

    /// A scene of many cuts behind a black screen: the card is still kept awake, and an empty frame between two shots gives it nothing to do.
    #[test]
    fn an_empty_frame_while_the_card_is_awake_is_no_black_screen() {
        let (mut w, mut at) = (Watch::new(), Instant::now());
        assert!(play(&mut w, &mut at, 3, 1000) && w.dark(at));
        for _ in 0..5 {
            assert!(play(&mut w, &mut at, 9000, 700) && !w.dark(at));
            assert!(play(&mut w, &mut at, 0, 30) && !w.dark(at));
        }
    }

    /// A frame's wish ends with its time, with its counts, and as soon as the title draws.
    #[test]
    fn counts_end_when_the_title_draws() {
        let now = Instant::now();
        let w = Wish { until: now + FRAME, drawn: 500, counts: 2 };
        assert!(w.holds(now, 500) && w.holds(now, 503));
        assert!(!w.holds(now, 500 + DARK) && !w.holds(now + FRAME, 500) && !Wish { counts: 0, ..w }.holds(now, 500));
        let c = Counts::default();
        c.wants(Some(w));
        c.next(|| 500);
        assert_eq!(c.lock().map(|w| w.counts), Some(1));
        // (One that waits is woken by the next frame, and looks at that one's wish.)
        let drawn = AtomicU64::new(9000);
        std::thread::scope(|s| {
            let waits = s.spawn(|| c.next(|| drawn.load(Relaxed)));
            std::thread::sleep(Duration::from_millis(20));
            assert!(!waits.is_finished());
            c.wants(Some(Wish { drawn: 9000, until: Instant::now() + Duration::from_secs(60), counts: 1 }));
            waits.join().unwrap();
        });
        assert_eq!(c.lock().map(|w| w.counts), Some(0));
    }

    #[test]
    fn a_game_left_in_its_menu_gets_an_idle_card_and_the_next_menu_an_awake_one() {
        let (mut w, mut at) = (Watch::new(), Instant::now());
        assert!(play(&mut w, &mut at, 77, 179_000));
        assert!(!play(&mut w, &mut at, 77, 2000));
        assert!(!play(&mut w, &mut at, 77, 600_000));
        assert!(!play(&mut w, &mut at, 6000, 3000));
        assert!(play(&mut w, &mut at, 77, 1000));
    }

    #[test]
    fn only_a_black_screen_is_given_something_to_do_and_not_for_ever() {
        let (mut w, mut at) = (Watch::new(), Instant::now());
        play(&mut w, &mut at, 6000, 1000);
        assert!(!w.dark(at));
        play(&mut w, &mut at, 77, 1000);
        assert!(!w.dark(at), "the menu has its own work");
        play(&mut w, &mut at, 3, 2000);
        assert!(w.dark(at));
        play(&mut w, &mut at, 3, 60_000);
        assert!(!w.dark(at) && w.awake);
    }

    #[test]
    fn each_part_can_be_had_alone() {
        for (value, parts) in [("", (true, false)), ("1", (true, true)), (" on ", (true, true)), ("0", (false, false)), (" boost ", (true, false)), ("load", (false, true))] {
            assert_eq!(parse(value), parts, "{value}");
        }
    }

    /// How long a copy on the graphics queue waits for a count that has just begun, and how long that takes. (Four million rounds are Tequila's.)
    #[test]
    #[ignore = "measures how the queues share the PC's card"]
    fn graphics_beside_a_count() {
        let Some(gpu) = super::super::testgpu::Gpu::get() else { return };
        let buffer = super::super::testgpu::committed;
        let from = buffer(&gpu.device, D3D12_HEAP_TYPE_UPLOAD, 256, D3D12_RESOURCE_FLAG_NONE);
        let to = buffer(&gpu.device, D3D12_HEAP_TYPE_READBACK, 256, D3D12_RESOURCE_FLAG_NONE);
        for rounds in [0, 4_000_000, ROUNDS, 4_000_000, ROUNDS, 0, ROUNDS] {
            let mut load = Load::of(&gpu.device, rounds.max(1)).unwrap();
            for _ in 0..3 {
                load.run().unwrap();
            }
            let [began, ended] = load.ran();
            println!("{rounds} rounds take the card {:.3} ms", (ended - began) as f64 / load.rate);
            std::thread::scope(|s| {
                let began = Instant::now();
                let load = &mut load;
                let count = s.spawn(move || (rounds != 0).then(|| load.run().unwrap()).map(|_| began.elapsed()));
                std::thread::sleep(Duration::from_micros(300));
                let asked = began.elapsed();
                // SAFETY: separate buffers, alive until the copy is over.
                unsafe { gpu.run(|list| list.CopyBufferRegion(&to, 0, &from, 0, 256)) };
                let copy = began.elapsed();
                let count = count.join().unwrap();
                println!("{rounds} rounds: a copy asked for at {asked:?} was over at {copy:?}, the count at {count:?}");
            });
        }
    }

    /// What the card's clocks do while it counts as Tequila has it, as we do, and not at all: the core's and the memory's in MHz, as nvidia-smi says.
    #[test]
    #[ignore = "measures the clocks of the PC's card for 12 seconds"]
    fn clocks_beside_counts() {
        let Some(device) = crate::d3d::tests::device() else { return };
        let clocks = || {
            let said = std::process::Command::new("nvidia-smi").args(["--query-gpu=clocks.gr,clocks.mem", "--format=csv,noheader,nounits"]).output();
            said.map_or_else(|e| e.to_string(), |o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        };
        let mut old = Load::of(&device, 4_000_000).unwrap();
        let mut new = Load::new(&device).unwrap();
        for how in ["Tequila's", "ours", "Tequila's", "ours", "none"] {
            let (began, mut said) = (Instant::now(), Vec::new());
            let done = AtomicBool::new(false);
            std::thread::scope(|s| {
                s.spawn(|| {
                    while !done.load(Relaxed) {
                        let frame = Instant::now();
                        match how {
                            "ours" => drop(new.run().unwrap()),
                            "none" => std::thread::sleep(Duration::from_millis(5)),
                            // (One goes out with a frame of the title's, if the last one is through.)
                            _ => {
                                old.run().unwrap();
                                let into = frame.elapsed().as_micros() as u64 % 16_667;
                                std::thread::sleep(Duration::from_micros(16_667 - into));
                            }
                        }
                    }
                });
                while began.elapsed() < Duration::from_millis(2400) {
                    std::thread::sleep(Duration::from_millis(400));
                    said.push(clocks());
                }
                done.store(true, Relaxed);
            });
            println!("{how}, the core's and the memory's MHz: {}", said.join(" | "));
        }
    }

    #[test]
    fn a_count_ends_and_is_sent_again() {
        let Some(device) = crate::d3d::tests::device() else { return };
        let mut load = Load::new(&device).unwrap();
        let (began, mut last) = (Instant::now(), 0);
        while began.elapsed() < Duration::from_millis(200) {
            assert!(load.run().unwrap());
            // (Each has its own times, one behind the other.)
            let [began, ended] = load.ran();
            assert!(last <= began && began < ended, "{last} {began} {ended}");
            last = ended;
        }
        println!("{} counts in {:?}", load.sent, began.elapsed());
        assert!(load.sent > 3);
    }
}
