//! Our lists on the card's queues, in the engine's order (`docs/PC_RENDER.md`, "Submission").
//!
//! The engine takes lists, closes them, publishes them in batches, and a thread of its own gives those to its queues. It still does, but the
//! lists and queues it has are ours ([`super::objects`]). A list of the engine's is no more than an order: which lists of ours run, which
//! word it waits for, which it writes behind that ([`Order`]). Its five queues are five of the card's, and each gets that order as it is.
//! (With one of the card's for the four that only have dispatches a frame took as long; and what waits there for a word that is written later
//! has to be held back here, for a queue that waits does nothing else.)
//!
//! **Words.** The engine's queues wait for each other with words in memory whose values only rise. On the card each is a fence
//! ([`Signals`]): the write is a signal, the wait a wait, and either may come first. The memory follows when the card has come that far,
//! which a thread sees to ([`Submission::work`]): the engine's processor looks at some, and at the words of the batches.
//! `LARP_PC_SUBMIT_REUSE_WAIT=0` registers a new queue wait on every CPU wake and polling timeout.
//! `LARP_PC_SUBMIT_DEFER_FENCES=0` polls the end fence on the submitting thread even for dependencies only the follower needs.
//! `LARP_PC_QUEUE_COALESCE=0` restores per-list copy lookahead, waits even for dependencies already ordered on
//! this queue, and sharing a pending compute signal only when there were no intervening orders.
//! `LARP_PC_SUBMIT_OPT=0`: among others, words whose places in the table of known ones collide are looked up under the lock, and memory
//! follows the fences under the lock whoever writes a word needs. What lists kept for the card is dropped under the lock whoever begins one needs, what
//! they touched under their queue's, and who begins a frame is woken under the one of what is to land.
//!
//! A list and its memory are used again when the card is through with their batch. What was used last is used next, so that few are in use. To begin
//! them anew takes the driver up to half a millisecond after a long list, so a thread of its own does it ahead ([`Submission::make_ready`]).
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentThread, GetCurrentThreadId, INFINITE, SetEvent, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_HIGHEST, WaitForSingleObject, WaitOnAddress,
    WakeByAddressAll,
};
use windows::core::Interface;

use super::clock;
use super::files::word;
use super::labels;
use super::layouts::Split;
use super::mapper::Mapper;
use super::objects;
use super::overlap::{self, Side, Why};
use super::recorder::{Lists, Open};
use super::slow::{self, On};
use crate::d3d::err;

#[path = "commands.rs"]
mod commands;
use commands::{Batch, Landings, Options};
#[path = "submit_warm_eh.rs"]
mod warm;

/// The engine's queues: the one for graphics, four for dispatches alone.
pub(crate) const QUEUES: usize = 5;
/// The card's queues: one for each of those, one for builds of structures for rays that run beside the graphics queue, and two for the end of a frame that
/// runs beside the next ([`overlap`]): for Ray Reconstruction, and for all behind it up to the present.
pub(crate) const CARDS: usize = QUEUES + 3;
const BESIDE: usize = QUEUES;
const ALONE: usize = QUEUES + 1;
const LAST: usize = QUEUES + 2;
/// How often words are looked at that no signal of a batch tells of (milliseconds).
const LOOK: u32 = 1;

/// The event is also woken by CPU writes. Neither that wake nor a polling timeout cancels a
/// successful D3D12 registration. Each target is the sampled value + 1 on a queue-owned
/// monotone fence, so the same snapshot is still covered by the outstanding ANY wait.
#[derive(Default)]
struct FenceWait {
    armed: Option<[u64; CARDS]>,
}

impl FenceWait {
    fn arm<E>(&mut self, done: [u64; CARDS], reuse: bool, register: impl FnOnce(&[u64; CARDS]) -> Result<(), E>) -> Result<(), E> {
        if reuse && self.armed == Some(done) {
            return Ok(());
        }
        self.armed = None;
        register(&done.map(|d| d + 1))?;
        self.armed = Some(done);
        Ok(())
    }
}

/// How long whoever met it has to say that the device is gone, before the thread that follows the queues does.
const ANOTHER: Duration = Duration::from_secs(2);

/// How long [`Submission::still`] waits for the card, and for lists that are not sent yet: another thread may be about to.
const THROUGH: Duration = Duration::from_millis(500);
const UNSENT: Duration = Duration::from_millis(20);

pub(super) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// One thing the engine's list has its queue do.
pub(crate) enum Order {
    /// Run a list of ours.
    Run(Open),
    /// Run one with builds on the queue beside the graphics queue, behind all before it here. The first list that needs them waits for it.
    Beside(Open),
    /// Run one that only computes on a queue for itself, behind all before it here. With it begins the end of the frame ([`overlap`]).
    Alone(Open),
    /// Run a list of ours that nobody on the card waits for: behind the word that is written next, or in front of the next list here. (The engine's
    /// processor hears of this batch only when it is through too.)
    Late(Open),
    /// Go on when the word there is at least so much.
    Wait { address: u64, value: u64 },
    /// Write it when all before is done. Others may wait for it.
    Write { address: u64, value: u64 },
    /// The same for a word nobody waits for: it may be late.
    Note { address: u64, value: u32 },
}

/// The most a thread sleeps on a word before it looks again by itself (milliseconds): should nobody wake it, that costs a moment and not the game.
const ASLEEP: u32 = 25;

/// How the engine's threads waited for words of ours: over at once, soon, by our call, by the time ([`ASLEEP`]); how long they slept in all.
static WAITS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static SLEPT: AtomicU64 = AtomicU64::new(0);
static SUBMIT_OPT2: LazyLock<bool> = LazyLock::new(|| super::dlss_inputs::says("LARP_PC_SUBMIT_OPT2"));

#[derive(Default)]
struct Listeners {
    events: Vec<(u64, usize)>,
    sleepers: [usize; 2],
}

/// A word of ours that the engine's processor looks at: how far a queue is.
#[repr(C, align(64))]
#[derive(Default)]
pub(crate) struct Word {
    value: AtomicU64,
    /// Events that somebody wants to be set, and from what value on.
    listeners: Mutex<Listeners>,
    /// What it will be when the end of a frame that runs beside the next one is over too ([`Self::wait_soon`]).
    soon: AtomicU64,
}

impl Word {
    pub(crate) fn address(&self) -> u64 {
        self.value.as_ptr() as u64
    }

    pub(crate) fn now(&self) -> u64 {
        self.value.load(Acquire)
    }

    pub(crate) fn reached(&self, value: u64) {
        self.value.store(value, Release);
        let advanced = self.advance_soon(value);
        let mut listeners = lock(&self.listeners);
        if advanced && (!*SUBMIT_OPT2 || listeners.sleepers[1] != 0) {
            // SAFETY: only the address is used.
            unsafe { WakeByAddressAll(self.soon.as_ptr().cast()) };
        }
        if !*SUBMIT_OPT2 || listeners.sleepers[0] != 0 {
            // SAFETY: as above.
            unsafe { WakeByAddressAll(self.value.as_ptr().cast()) };
        }
        listeners.events.retain(|&(from, event)| from > value || !set(event));
    }

    /// All of the queue's that `value` stands behind is through but the end of a frame.
    fn soon(&self, value: u64) {
        if self.advance_soon(value) && (!*SUBMIT_OPT2 || lock(&self.listeners).sleepers[1] != 0) {
            // SAFETY: as in [`Self::reached`].
            unsafe { WakeByAddressAll(self.soon.as_ptr().cast()) };
        }
    }

    fn advance_soon(&self, value: u64) -> bool {
        // (Only the thread that follows the queues says so, and who sets a fence nobody waits for that way.)
        // (In one step: should two follow them, the value never falls.)
        self.soon.try_update(Release, Relaxed, |now| (!Self::there(now, value)).then_some(value)).is_ok()
    }

    /// Whether `now` is at least `value`, as the engine compares it: 56 bits, which may begin anew.
    fn there(now: u64, value: u64) -> bool {
        now.wrapping_sub(value) & 1 << 55 == 0
    }

    /// The calling thread sleeps until the word is at least `value` ([`Self::there`]).
    pub(crate) fn wait(&self, value: u64) {
        self.waits(&self.value, value);
    }

    /// The same for the thread that begins a frame and lets the card fall so far behind: what is left of the end of a frame is not waited for, if it
    /// is nothing that the frame about to begin could get in the way of ([`overlap::End::is_apart`]).
    pub(crate) fn wait_soon(&self, value: u64) {
        self.waits(&self.soon, value);
    }

    fn waits(&self, word: &AtomicU64, value: u64) {
        let there = |now: u64| Self::there(now, value);
        let over = |how: usize| {
            WAITS[how].fetch_add(1, Relaxed);
        };
        if there(word.load(Acquire)) {
            return over(0);
        }
        // (Going to sleep and being woken takes longer than what is left of many of these waits.)
        for _ in 0..64 {
            std::hint::spin_loop();
            if there(word.load(Acquire)) {
                return over(1);
            }
        }
        let since = Instant::now();
        let mut late = false;
        labels::sleeps(self.address(), value);
        let _held = slow::Held::now();
        // Register before the final load. A publisher takes this same lock
        // after its store, so either it sees us or we see the new value.
        // WaitOnAddress also compares the value before actually sleeping.
        let which = usize::from(std::ptr::eq(word, &self.soon));
        if *SUBMIT_OPT2 {
            lock(&self.listeners).sleepers[which] += 1;
        }
        loop {
            let now = word.load(Acquire);
            if there(now) {
                break;
            }
            // SAFETY: the word, and what it was, for as long as the call takes. (It comes back at once if that is not what is there any more.)
            late = unsafe { WaitOnAddress(word.as_ptr().cast(), (&raw const now).cast(), 8, Some(ASLEEP)) }.is_err();
        }
        if *SUBMIT_OPT2 {
            lock(&self.listeners).sleepers[which] -= 1;
        }
        SLEPT.fetch_add(since.elapsed().as_micros() as u64, Relaxed);
        labels::wakes(self.address(), value);
        slow::spent(On::Card, since.elapsed());
        over(if late { 3 } else { 2 });
    }

    /// `event` is set as soon as the word is at least `value`.
    pub(crate) fn tell(&self, value: u64, event: usize) {
        let mut listeners = lock(&self.listeners);
        // (Under the lock: what is reached meanwhile finds it there.)
        if self.now() >= value {
            set(event);
        } else {
            listeners.events.push((value, event));
        }
    }
}

/// Sets an event of the engine's. `true`: it is done with.
fn set(event: usize) -> bool {
    // SAFETY: an event the engine gave us for this.
    let _ = unsafe { SetEvent(HANDLE(event as *mut _)) };
    true
}

/// A list and the memory its commands are in.
struct Pair {
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList7,
    kind: usize,
    /// How often its memory was begun anew ([`uses`]).
    used: u32,
    /// It is begun, and the card is not through with it; and whether it was sent to a queue.
    begun: bool,
    sent: bool,
    since: Instant,
    /// Resources of a replacement end, until the card is through with it.
    ending: Option<Box<Split>>,
    /// Whatever else it needs until then ([`Open::holds`]).
    holds: Vec<super::shelf::Room>,
    /// Overlap copies and views are borrowed by D3D12 until this list's landing.
    twins: Vec<Arc<overlap::Twin>>,
    textures: Vec<Arc<super::textures::Tex>>,
}

/// How often a list's memory is begun anew before new memory takes its place, 0: it is kept for good. vkd3d-proton gives none of it back when it
/// is begun anew, so each stays as large as the longest list it ever held, and every one of them holds a long list some day: in an hour-long
/// test drive that took 249 MiB of an RTX 3070's room, 22 with this. Not measured on Windows, so only under Wine by itself. `LARP_PC_LIST_USES=0`: never.
fn uses() -> u32 {
    static USES: OnceLock<u32> = OnceLock::new();
    *USES.get_or_init(|| uses_of(std::env::var("LARP_PC_LIST_USES").ok().as_deref(), crate::panels::f1::base::rig::on_wine()))
}

fn uses_of(asked: Option<&str>, wine: bool) -> u32 {
    asked.and_then(|v| v.trim().parse().ok()).unwrap_or(if wine { 100 } else { 0 })
}

fn is_old(used: u32, limit: u32) -> bool {
    limit != 0 && used >= limit
}

/// What pairs kept for the card, on its way out. To drop the last of a texture or a room calls the driver or takes another lock: none of that
/// under the lock of the pairs, which every thread that begins a list needs. The vectors here and in the pairs keep their room.
#[derive(Default)]
struct Left {
    endings: Vec<Box<Split>>,
    holds: Vec<super::shelf::Room>,
    twins: Vec<Arc<overlap::Twin>>,
    textures: Vec<Arc<super::textures::Tex>>,
}

impl Left {
    /// Takes all the pair has, if it has anything. (Only once the card is through with it, or it will not run.)
    fn take(&mut self, pair: &mut Pair) -> bool {
        if pair.ending.is_none() && pair.holds.is_empty() && pair.twins.is_empty() && pair.textures.is_empty() {
            return false;
        }
        self.endings.extend(pair.ending.take());
        self.holds.append(&mut pair.holds);
        self.twins.append(&mut pair.twins);
        self.textures.append(&mut pair.textures);
        true
    }

    fn clear(&mut self) {
        self.endings.clear();
        self.holds.clear();
        self.twins.clear();
        self.textures.clear();
    }
}

/// What the lists of a call said they touch: it is dropped when the queue's lock is free again.
#[allow(clippy::vec_box, reason = "they come in boxes")]
type Touched = Vec<Box<overlap::Touch>>;

thread_local! {
    /// The thread's own vectors for these, empty between two uses.
    static LEFT: Cell<Left> = const { Cell::new(Left { endings: Vec::new(), holds: Vec::new(), twins: Vec::new(), textures: Vec::new() }) };
    static TOUCHED: Cell<Touched> = const { Cell::new(Vec::new()) };
}

/// A published copy can outlive the snapshot that introduced it. Keep its
/// retirement tied to the submission that owns the lists, even across a resize.
#[derive(Clone, Default)]
pub(super) struct TwinLists(Weak<Mutex<Vec<Pair>>>);

impl TwinLists {
    /// Recorder::aside passes only the D3D12 list into the DLSS callback.
    /// Pin both sides on that list, even if setup fails before send_alone.
    pub(super) fn copied(&self, list: &ID3D12GraphicsCommandList7, tex: &Arc<super::textures::Tex>, twin: &Arc<overlap::Twin>) {
        let Some(pairs) = self.0.upgrade() else {
            tracing::warn!("PC renderer: overlap copy outlived its recording submission");
            return;
        };
        let mut pairs = lock(&pairs);
        // Open holds a clone of this exact interface. COM equality would
        // QueryInterface twice for every other list under the pairs lock.
        let Some(pair) = pairs.iter_mut().find(|p| p.begun && p.list.as_raw() == list.as_raw()) else {
            drop(pairs);
            tracing::warn!("PC renderer: no recording pair for overlap copy");
            return;
        };
        pair.textures.push(tex.clone());
        pair.twins.push(twin.clone());
    }

    /// The last snapshot has gone. Any list that borrowed from it has already
    /// begun, including closed lists still waiting for a batch or a queue signal.
    /// Each pair's own landing releases its share of the retired copy.
    pub(super) fn retire(&self, twin: &Arc<overlap::Twin>) {
        let Some(pairs) = self.0.upgrade() else { return };
        for pair in lock(&pairs).iter_mut().filter(|p| p.begun) {
            pair.twins.push(twin.clone());
        }
    }
}

/// What goes out with the next call, and what is told of with the next signal.
#[derive(Default)]
struct Going {
    group: Vec<Option<ID3D12CommandList>>,
    batch: Batch,
    /// Graphics copies that run ahead have their own signal, separate from the engine's batch.
    ahead: Batch,
    /// Independent copies at the tail of an engine list, at most until sent().
    copies: Vec<(Open, commands::Command)>,
    signalled: u64,
    /// Last successful GPU wait or word signal on this physical queue. Never a CPU completion.
    ordered: Option<(u64, u64)>,
    /// No GPU work since the previous compute batch. Also check for a wait
    /// inserted by alone(), which holds end instead of this queue's going.
    idle_since: Option<u64>,
    /// The signal of the queue beside this one behind builds that no list here has waited for yet (0: there are none).
    beside: u64,
    /// Latest paths signal for retirement, independent of BLAS joins.
    beside_paths: u64,
    /// The last list left textures where its next one takes them up ([`Open::leads`]).
    led: Option<(u64, Box<Split>)>,
    /// What the engine's graphics queue is given is the end of a frame, and goes to the queue for that.
    end: bool,
    /// Lists that go behind the next word ([`Order::Late`]).
    late: Vec<Open>,
}

/// The end of a frame that ran, or runs, beside the next one.
#[derive(Default)]
struct End {
    /// What it reads and writes.
    of: overlap::End,
    /// Its queue's last signal, and the one behind the last end that is over (0: there was none).
    signalled: u64,
    n: u64,
    /// That was the end of the frame that was shown last. (Not every frame has one. Of what the frames write in turn there are three: who begins one
    /// wants the end of the third before it to be over, and only an end is behind the end before it.)
    of_last: bool,
    /// The queues that wait for that one already, or need not.
    waited: [bool; CARDS],
    /// Last external wait placed on each engine compute queue by alone().
    compute_wait: [u64; QUEUES],
    /// Words it writes: the card's fences for them must not fall.
    words: HashSet<u64>,
    /// Lists of the engine's queue since then ([`overlap::says`]).
    nth: u64,
    /// One began since the last present.
    began: bool,
    light: overlap::Light,
}

/// What happens when a queue has come to signal `n`.
#[derive(Default)]
struct Landing {
    n: u64,
    batch: Batch,
    /// The engine's word for it, and what it says then.
    word: Option<(Arc<Word>, u64)>,
    /// The queue for builds has to have come so far too: they read memory of this batch.
    beside: u64,
    /// And that for the end of a frame: what of it was in this batch, or is told of before.
    last: u64,
    /// Whether who begins a frame can go on without that ([`Word::wait_soon`]).
    soon: bool,
}

/// One of the card's queues.
struct Card {
    queue: ID3D12CommandQueue,
    kind: usize,
    done: ID3D12Fence,
    issued: AtomicU64,
    /// A lower bound on this queue's own monotone fence, never on a word supplied by the engine.
    completed: AtomicU64,
    going: Mutex<Going>,
    landing: Mutex<Landings>,
}

/// Since the start.
#[derive(Default)]
pub(crate) struct Counts {
    ran: [AtomicU64; CARDS],
    calls: [AtomicU64; CARDS],
    coalesced: AtomicU64,
    /// Lists that waited for builds beside the graphics queue, and times those were through before anybody needed them.
    joined: AtomicU64,
    over: AtomicU64,
    /// Lists that ran behind a word ([`Order::Late`]).
    late: AtomicU64,
    signals: AtomicU64,
    shared_signals: AtomicU64,
    /// Compute groups sent by a word wait, word write, end of an engine call or batch fence.
    compute_flushes: [AtomicU64; 4],
    /// Lists that never ran: the engine's began anew or was none of ours, or they are of the wrong kind for the queue.
    stale: AtomicU64,
    nowhere: AtomicU64,
    wrong: AtomicU64,
    /// Lists that did not run right behind the one they go on from, or had another behind them that does not go on from them.
    torn: AtomicU64,
    /// Time in the queues' `ExecuteCommandLists`.
    microseconds: AtomicU64,
    /// The longest time from a list's beginning until the card was through with it, in microseconds, since the last line. (What lists use is given
    /// back some frames after its last use: they have to be through by then.)
    longest: AtomicU64,
    /// Words that were as good as said while the end of a frame still ran ([`Word::wait_soon`]).
    soon: AtomicU64,
    /// Lists that were begun anew when somebody wanted one, not ahead of that, and the microseconds that took.
    unready: AtomicU64,
    /// Those that got new memory ([`uses`]).
    renewed: AtomicU64,
    waited: AtomicU64,
}

/// `queues`: the last signal each was given, and the last the card has reached.
fn behind(queues: [[u64; 2]; CARDS]) -> String {
    const NAMES: [&str; CARDS] = ["graphics", "compute 1", "compute 2", "compute 3", "compute 4", "builds", "Ray Reconstruction", "end of a frame"];
    let waits = |[given, reached]: [u64; 2]| given != 0 && reached < given;
    let told: Vec<_> = NAMES.iter().zip(queues).filter(|(_, queue)| waits(*queue)).map(|(name, [given, reached])| format!("{name} {reached} of {given}")).collect();
    if queues.iter().any(|[_, reached]| *reached == u64::MAX) {
        return "the card's queues are gone with its device".into();
    }
    if told.is_empty() {
        return "the card is through with all its queues were given".into();
    }
    format!("the card is not through with its queues: {}", told.join(", "))
}

/// See the module.
pub(crate) struct Submission {
    device: ID3D12Device1,
    /// Who puts memory behind addresses our lists use: the queues wait for it.
    mapper: Arc<Mapper>,
    pairs: Arc<Mutex<Vec<Pair>>>,
    /// Pairs nobody uses, by kind: as the card left them, and begun anew.
    free: [Mutex<Vec<usize>>; 2],
    ready: [Mutex<Vec<usize>>; 2],
    /// Whether there are more of the first kind since [`Self::make_ready`] looked.
    more: (Mutex<bool>, Condvar),
    cards: [Card; CARDS],
    /// Published after the BESIDE signal is queued. Each consumer queue waits independently.
    beside_paths: AtomicU64,
    /// How far the graphics queue is with what builds beside it read.
    laid: ID3D12Fence,
    /// (Taken behind [`Card::going`].)
    end: Mutex<End>,
    overlaps: overlap::Counts,
    dispatch_type: D3D12_COMMAND_LIST_TYPE,
    signals: Signals,
    coalesce: bool,
    across_lists: bool,
    options: Options,
    defer_fences: bool,
    /// Every call that hands lists over goes through this.
    watch: warm::Watch,
    pub(crate) counts: Counts,
}

// Tequila's larp-gpu/src/queues.rs::compute_type. Keep the engine's independent
// fence timelines even when the dispatch queues and lists are direct.
fn dispatch_type(value: Option<&str>) -> D3D12_COMMAND_LIST_TYPE {
    match value.map(str::trim) {
        Some("0" | "off" | "false" | "no" | "OFF" | "FALSE" | "NO") => D3D12_COMMAND_LIST_TYPE_DIRECT,
        _ => D3D12_COMMAND_LIST_TYPE_COMPUTE,
    }
}

/// Whether the engine's compute queues are queues of that kind.
pub(crate) fn computes_beside() -> bool {
    dispatch_type(std::env::var("LARP_ASYNC_COMPUTE").ok().as_deref()) == D3D12_COMMAND_LIST_TYPE_COMPUTE
}

impl Submission {
    /// `graphics`: the card's queue that runs the engine's graphics queue. Those for its compute queues are made here.
    pub(crate) fn new(device: &ID3D12Device, graphics: ID3D12CommandQueue, mapper: Arc<Mapper>) -> Result<Submission, String> {
        let card = |queue: ID3D12CommandQueue, kind| -> Result<Card, String> {
            // SAFETY: a plain creation.
            let done = unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.map_err(err("a fence for our lists"))?;
            Ok(Card { queue, kind, done, issued: AtomicU64::new(0), completed: AtomicU64::new(0), going: Mutex::default(), landing: Mutex::default() })
        };
        let dispatch_type = dispatch_type(std::env::var("LARP_ASYNC_COMPUTE").ok().as_deref());
        tracing::info!("dispatch queues: async compute {}", if dispatch_type == D3D12_COMMAND_LIST_TYPE_COMPUTE { "on" } else { "off" });
        // (None goes first: the end of a frame beside the next one is over no sooner for it.)
        let compute = || {
            let desc = D3D12_COMMAND_QUEUE_DESC { Type: dispatch_type, ..Default::default() };
            // SAFETY: a plain creation.
            card(unsafe { device.CreateCommandQueue(&desc) }.map_err(err("a queue for dispatches"))?, 1)
        };
        // (The window's too, and as urgent as that is: [`super::screen`].)
        let desc = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, Priority: D3D12_COMMAND_QUEUE_PRIORITY_HIGH.0, ..Default::default() };
        // SAFETY: a plain creation.
        let last = card(unsafe { device.CreateCommandQueue(&desc) }.map_err(err("a queue for the end of a frame"))?, 0)?;
        let pairs = Arc::default();
        overlap::has_queue(device, &last.queue, TwinLists(Arc::downgrade(&pairs)));
        let signals = Signals::new(device, last.done.clone())?;
        let coalesce = super::dlss_inputs::says("LARP_PC_QUEUE_COALESCE");
        Ok(Submission {
            beside_paths: AtomicU64::new(0),
            cards: [card(graphics, 0)?, compute()?, compute()?, compute()?, compute()?, compute()?, compute()?, last],
            end: Mutex::default(),
            overlaps: overlap::Counts::default(),
            // SAFETY: a plain creation.
            laid: unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.map_err(err("a fence for builds"))?,
            dispatch_type,
            device: device.cast().map_err(err("a device that waits for several fences"))?,
            mapper,
            pairs,
            free: Default::default(),
            ready: Default::default(),
            more: Default::default(),
            signals,
            coalesce,
            across_lists: coalesce && super::dlss_inputs::says("LARP_PC_SUBMIT_COALESCE"),
            options: Options::new(),
            defer_fences: super::dlss_inputs::says("LARP_PC_SUBMIT_DEFER_FENCES"),
            watch: warm::Watch::new(),
            counts: Counts::default(),
        })
    }

    /// The card's queue for one of the engine's.
    pub(crate) fn queue(&self, which: usize) -> &ID3D12CommandQueue {
        &self.cards[which].queue
    }

    /// The engine's queue `which` is given a list with this in it. (It may stay here until [`Self::sent`].)
    pub(crate) fn go(&self, which: usize, orders: Vec<Order>) {
        let card = &self.cards[which];
        // (In front of the lock: these go when that is free again. What the queue is given stays under it, for the lock's order is the queue's.)
        let mut touched = TOUCHED.take();
        let mut orders = orders.into_iter();
        let mut g = lock(&card.going);
        // Only examine an idle compute queue. Notes land on the CPU and a wait
        // decides below whether it needs a new completion point.
        if g.idle_since.is_some() && orders.as_slice().iter().any(|o| !self.coalesce || !matches!(o, Order::Wait { .. } | Order::Note { .. })) {
            g.idle_since = None;
        }
        // (The list that was given up last: builds that read what it was to write are given up with it.)
        let mut without = 0;
        let mut prepared = 0;
        let count = orders.len();
        if !g.copies.is_empty() {
            self.extend_copies(&mut g, &mut orders, &mut prepared, &mut touched, true);
        }
        while let Some(order) = orders.next() {
            match order {
                Order::Run(mut open) => {
                    if which == 0 && open.traces {
                        self.join(&mut g);
                    }
                    self.late(which, &mut g);
                    if open.reads_vipt_paths {
                        self.join_paths(which, &mut g);
                    }
                    if prepared == 0 {
                        prepared = self.prepare_runs(card.kind, &mut open, orders.as_mut_slice());
                    }
                    if prepared == 0 {
                        without = open.name;
                        self.lost(open, &self.counts.wrong);
                        continue;
                    }
                    prepared -= 1;
                    match self.options.command(&open) {
                        Ok(list) => {
                            let led = g.led.as_ref().map_or(0, |(name, _)| *name);
                            if led != open.behind {
                                if self.counts.torn.fetch_add(1, Relaxed) < 8 {
                                    tracing::warn!("PC renderer: list {} expects list {} before it, found {}", open.name, open.behind, led);
                                }
                                // A discarded predecessor never established the layouts this list starts in.
                                if open.behind != 0 {
                                    without = open.name;
                                    self.give_back(open.number);
                                    continue;
                                }
                                // The predecessor ran but its end was discarded. End it before an independent list.
                                if let Err(why) = self.end_split(&mut g) {
                                    tracing::error!("PC renderer: could not end a split: {why}");
                                    without = open.name;
                                    self.give_back(open.number);
                                    continue;
                                }
                            }
                            if which == 0 && g.end && self.goes_ahead(&mut g, &open) {
                                self.flush(0, &mut g);
                                g.copies.push((open, list));
                                let first = orders.len() + 1 == count;
                                self.extend_copies(&mut g, &mut orders, &mut prepared, &mut touched, first);
                                continue;
                            }
                            self.keeps_apart(which, &mut g, &mut open);
                            if self.signals.optimize {
                                touched.extend(open.touch.take());
                            }
                            g.led = open.leads.map(|s| (open.name, s));
                            super::listing::ran(open.name, which);
                            super::lives::ran(open.name, which);
                            super::rays::ran(open.name);
                            super::neural::ran(open.name);
                            super::generate::ran(open.name);
                            labels::went("run", which, open.name, 0);
                            g.group.push(Some(list.take(open.list)));
                            g.batch.ran.push((open.number, open.marks));
                            self.counts.ran[which].fetch_add(1, Relaxed);
                        }
                        _ => {
                            without = open.name;
                            self.lost(open, &self.counts.wrong);
                        }
                    }
                }
                Order::Beside(open) | Order::Late(open) if open.behind != 0 && open.behind == without => self.lost(open, &self.counts.torn),
                Order::Late(open) => g.late.push(open),
                Order::Beside(open) => self.beside(which, &mut g, open),
                Order::Alone(open) if which != 0 => self.lost(open, &self.counts.wrong),
                Order::Alone(open) => self.alone(&mut g, open),
                Order::Wait { address, value } => {
                    // Flush even a satisfied wait. The next graphics list must still
                    // match g.led, and no command may move ahead of the queue wait.
                    self.flush_engine(which, &mut g, 0);
                    labels::went("waits", which, address, value);
                    let also = (which == 0 && g.end).then_some(&self.cards[LAST].queue);
                    let one = (self.coalesce && also.is_none()).then_some(&mut *g);
                    if self.signals.wait(&card.queue, also, address, value, one) {
                        g.idle_since = None;
                    }
                }
                Order::Write { address, value } => {
                    if which == 0 {
                        // A signal releases work to other queues. Even if the
                        // recorder's normal tail was discarded, publish only after
                        // the returning barriers and any outstanding BLAS builds.
                        if g.led.is_some() && let Err(why) = self.end_split(&mut g) {
                            tracing::error!("PC renderer: could not end a split before a word write: {why}");
                            return;
                        }
                        self.join(&mut g);
                    }
                    self.flush_engine(which, &mut g, 1);
                    labels::went("writes", which, address, value);
                    let mut end = lock(&self.end);
                    if which == 0 && g.end {
                        end.words.insert(address);
                        self.signals.write(&self.cards[LAST].queue, address, value, 0);
                    } else {
                        if end.words.contains(&address) && self.is_ahead(&mut end, which) {
                            // (The card's fence for the word must not fall: the end's queue says this too, behind both.)
                            g.signalled += 1;
                            let last = &self.cards[LAST].queue;
                            card.signal(g.signalled);
                            // SAFETY: a fence that lives as long as `self`.
                            let _ = unsafe { last.Wait(&card.done, g.signalled) };
                            self.signals.write(last, address, value, 0);
                        } else {
                            let sent = self.signals.write(&card.queue, address, value, self.dependency(&end));
                            if self.coalesce {
                                g.ordered = sent.then_some((address, value));
                            }
                        }
                    }
                    drop(end);
                    self.late(which, &mut g);
                }
                Order::Note { address, value } => g.batch.notes.push((address, value)),
            }
        }
        drop(g);
        touched.clear();
        TOUCHED.set(touched);
    }

    /// Lists that waited for a word to go in front of them go out with the next call.
    fn late(&self, which: usize, g: &mut Going) {
        if g.late.is_empty() {
            return;
        }
        let mut late = std::mem::take(&mut g.late);
        for mut open in late.drain(..) {
            let Ok(list) = self.options.command(&open) else {
                self.lost(open, &self.counts.wrong);
                continue;
            };
            if self.prepare_runs(self.cards[which].kind, &mut open, &mut []) == 0 {
                self.lost(open, &self.counts.wrong);
                continue;
            }
            self.keeps_apart(which, g, &mut open);
            labels::went("late", which, open.name, 0);
            super::lives::ran(open.name, which);
            g.group.push(Some(list.take(open.list)));
            g.batch.ran.push((open.number, open.marks));
            self.counts.ran[which].fetch_add(1, Relaxed);
            self.counts.late.fetch_add(1, Relaxed);
        }
        if self.options.reuse {
            g.late = late;
        }
    }

    /// Builds run beside the graphics queue, behind all it was given so far.
    fn beside(&self, which: usize, g: &mut Going, open: Open) {
        let card = &self.cards[BESIDE];
        let list = self.options.command(&open).ok().filter(|_| {
            let pair = &mut lock(&self.pairs)[open.number];
            pair.sent = which == 0 && pair.kind == card.kind;
            pair.sent
        });
        let Some(list) = list else { return self.lost(open, &self.counts.wrong) };
        self.flush(which, g);
        let mut b = lock(&card.going);
        b.signalled += 1;
        let n = b.signalled;
        let mut end = lock(&self.end);
        // SAFETY: fences that live as long as `self`. (If one of these fails the device is gone, and the next call says it.)
        unsafe {
            if g.end {
                let _ = card.queue.Wait(&self.cards[LAST].done, self.signals_last(&mut end));
            } else {
                // (What the builds read was looked at with the list that says what they build. The end only reads structures.)
                if end.of.traces && self.is_ahead(&mut end, BESIDE) {
                    end.waited[BESIDE] = true;
                    let _ = card.queue.Wait(&self.cards[LAST].done, end.n);
                }
                let _ = self.cards[which].queue.Signal(&self.laid, n);
                let _ = card.queue.Wait(&self.laid, n);
            }
        }
        drop(end);
        labels::went("beside", BESIDE, open.name, n);
        super::lives::ran(open.name, BESIDE);
        b.group.push(Some(list.take(open.list)));
        self.flush(BESIDE, &mut b);
        self.counts.ran[BESIDE].fetch_add(1, Relaxed);
        b.batch.ran.push((open.number, open.marks));
        card.enqueue(&mut b.batch, Landing { n, ..Default::default() }, self.options.reuse);
        card.signal(n);
        if open.vipt_paths {
            g.beside_paths = n;
            self.beside_paths.store(n, Release);
        } else {
            g.beside = n;
        }
    }

    /// The end of a frame begins: Ray Reconstruction runs on a queue of its own, behind all the engine's queue was given so far, and what comes behind it
    /// up to the present on the window's. If that is not to be, the engine's queue waits for it and goes on.
    fn alone(&self, g: &mut Going, mut open: Open) {
        if g.end {
            // (Two pictures in one frame.)
            self.rejoin(g);
        }
        self.late(0, g);
        let card = &self.cards[ALONE];
        let kind = lock(&self.pairs)[open.number].kind;
        let (true, Ok(list)) = (kind == card.kind, self.options.command(&open)) else { return self.lost(open, &self.counts.wrong) };
        if let Err(why) = self.end_split(g) {
            tracing::error!("PC renderer: could not end a split: {why}");
            return self.lost(open, &self.counts.torn);
        }
        let at = Instant::now();
        self.flush(0, g);
        let mut end = lock(&self.end);
        let ours = &self.cards[0];
        // From here on nobody can meet the end before this one. (They come here long after it, as a rule.)
        for (which, card) in self.cards.iter().enumerate().filter(|(which, _)| *which != LAST) {
            if self.is_ahead(&mut end, which) {
                end.waited[which] = true;
                if (1..QUEUES).contains(&which) {
                    end.compute_wait[which] = end.n;
                }
                // SAFETY: a fence that lives as long as `self`; its signal is on its queue already.
                let _ = unsafe { card.queue.Wait(&self.cards[LAST].done, end.n) };
            }
        }
        end.began = true;
        if overlap::ready() && open.touch.is_some() {
            end.light.before(&self.device, &ours.queue);
        }
        g.signalled += 1;
        let mut a = lock(&card.going);
        a.signalled += 1;
        let n = a.signalled;
        ours.signal(g.signalled);
        // SAFETY: as above.
        let _ = unsafe { card.queue.Wait(&ours.done, g.signalled) };
        super::tickhold::sent(&ours.queue, at);
        g.end = overlap::ready() && open.touch.is_some();
        if g.end {
            end.of.begin();
            end.words.clear();
            if let Some(touch) = &open.touch {
                end.of.copied(&touch.copied);
            }
            overlap::notes(self.overlaps.ends.load(Relaxed) + 1, open.name, true, open.touch.as_deref());
            end.of.add(open.touch.as_deref());
        }
        // The compute list uses the copies even if overlap was turned off
        // between recording and submission. Transfer before publishing the list.
        {
            let pair = &mut lock(&self.pairs)[open.number];
            pair.sent = true;
            if let Some(touch) = &mut open.touch {
                pair.twins.append(&mut touch.copied);
            }
        }
        labels::went("alone", ALONE, open.name, n);
        super::lives::ran(open.name, ALONE);
        a.group.push(Some(list.take(open.list)));
        self.flush(ALONE, &mut a);
        self.counts.ran[ALONE].fetch_add(1, Relaxed);
        a.batch.ran.push((open.number, open.marks));
        card.enqueue(&mut a.batch, Landing { n, ..Default::default() }, self.options.reuse);
        card.signal(n);
        // SAFETY: as above.
        let _ = unsafe { self.cards[if g.end { LAST } else { 0 }].queue.Wait(&card.done, n) };
    }

    /// The list only copies what the end of the frame has nothing to do with.
    fn goes_ahead(&self, g: &mut Going, open: &Open) -> bool {
        // (One of several that go on from each other has their textures as the one before left them.)
        let alone = g.led.is_none() && open.behind == 0 && open.leads.is_none();
        if !alone && overlap::says() && open.touch.as_deref().is_some_and(|t| t.is_all(false)) {
            static SAID: AtomicU64 = AtomicU64::new(0);
            if SAID.fetch_add(1, Relaxed) < 20 {
                tracing::info!("PC renderer: at the end of a frame: a list of copies goes on from list {}, or another from it ({}, {:?})", open.behind, open.leads.is_some(), g.led.as_ref().map(|l| l.0));
            }
        }
        alone && !open.traces && !open.reads_vipt_paths && open.touch.as_deref().is_some_and(|t| t.may_go_ahead() && lock(&self.end).of.leaves_alone(t))
    }

    /// The engine can pass several lists to one runs() call. Only carry a group into
    /// the next list if it spans the whole current list, from first order to last.
    /// A failed check leaves the next order untouched and submits the prefix first.
    fn extend_copies(&self, g: &mut Going, orders: &mut std::vec::IntoIter<Order>, prepared: &mut usize, touched: &mut Touched, first: bool) {
        let mut copies = std::mem::take(&mut g.copies);
        let limit = if self.signals.optimize { 8 } else { 2 };
        while copies.len() < limit {
            let previous = copies.iter().map(|(open, _)| open);
            let Some(next) = self.adjacent_copy(g, previous, orders, prepared) else { break };
            copies.push(next);
        }
        g.copies = copies;
        if self.across_lists && first && orders.len() == 0 && g.copies.len() < limit
            && g.copies.first().is_some_and(|(o, _)| o.marks.is_empty() && o.touch.as_deref().is_some_and(|t| t.is_all(false) && !t.bytes_written.is_empty()))
        {
            return;
        }
        self.send_copies(g, Some(touched));
    }

    /// Run on graphics before the end's queue, with one signal and wait for the group.
    fn send_copies(&self, g: &mut Going, mut touched: Option<&mut Touched>) {
        debug_assert!(g.end && g.group.is_empty() && !g.copies.is_empty());
        let card = &self.cards[0];
        g.signalled += 1;
        let n = g.signalled;
        for (mut open, list) in g.copies.drain(..) {
            if self.signals.optimize && let Some(touched) = &mut touched {
                touched.extend(open.touch.take());
            }
            super::listing::ran(open.name, 0);
            super::lives::ran(open.name, 0);
            super::rays::ran(open.name);
            labels::went("ahead", 0, open.name, n);
            g.group.push(Some(list.take(open.list)));
            g.ahead.ran.push((open.number, open.marks));
        }
        let held = self.watch.on().then(slow::Held::now);
        clock::record_submit(&card.queue, g.ahead.ran.iter().map(|r| r.0));
        // SAFETY: closed graphics lists kept until this signal lands.
        let took = self.watch.call(0, g.group.len(), || drop(self.mapper.before(&card.queue)), || unsafe { card.queue.ExecuteCommandLists(&g.group) });
        if held.is_some() {
            // (Else they are in no sum, as before there was a watch.)
            self.took(took);
        }
        drop(held);
        card.enqueue(&mut g.ahead, Landing { n, ..Default::default() }, self.options.reuse);
        card.signal(n);
        // SAFETY: a fence that lives as long as `self`.
        let _ = unsafe { self.cards[LAST].queue.Wait(&card.done, n) };
        self.counts.ran[0].fetch_add(g.group.len() as u64, Relaxed);
        g.group.clear();
        self.counts.calls[0].fetch_add(1, Relaxed);
    }

    /// The list writes the light's measure: at the end of a frame into our own memory, if it can be ([`overlap::Light`]).
    fn measures(&self, which: usize, g: &mut Going, end: &mut End, touch: &mut overlap::Touch, later: &overlap::Later) {
        if which == 0 && g.end && end.light.leaves(&self.device, later) {
            touch.bytes_written.retain(|w| w[0] != later.va);
            return;
        }
        if which == 0 {
            self.settles(g, end);
        }
        end.light.wrote(later);
    }

    /// What an end left in our own memory goes to its place now, on the queue the engine's lists go to.
    fn settles(&self, g: &mut Going, end: &mut End) {
        if end.light.is_pending() {
            self.flush(0, g);
            if !g.end && self.is_ahead(end, 0) {
                self.waits_for_end(end, 0, g, &[]);
            }
            end.light.settles(&self.device, &self.cards[if g.end { LAST } else { 0 }].queue);
        }
    }

    /// The next signal of the queue for the end of a frame, on its way.
    fn signals_last(&self, end: &mut End) -> u64 {
        end.signalled += 1;
        self.cards[LAST].signal(end.signalled);
        end.signalled
    }

    /// The signal behind the last end, if the card is not there yet.
    fn ahead(&self, end: &End) -> u64 {
        if end.n == 0 || self.cards[LAST].reached(end.n, self.options.fences) { 0 } else { end.n }
    }

    /// Only the follower needs this answer. It samples LAST after the engine queues on every pass.
    /// Carry the actual dependency instead of polling the same fence under the end lock for every write.
    fn dependency(&self, end: &End) -> u64 {
        if self.defer_fences && self.options.fences { end.n } else { self.ahead(end) }
    }

    /// Whether the last end may still run while the queue `which` goes on.
    fn is_ahead(&self, end: &mut End, which: usize) -> bool {
        if end.n == 0 || end.waited[which] {
            return false;
        }
        if self.ahead(end) == 0 {
            end.waited = [true; CARDS];
            self.overlaps.free.fetch_add(u64::from(which == 0), Relaxed);
            return false;
        }
        true
    }

    fn waits_for_end(&self, end: &mut End, which: usize, g: &mut Going, whys: &[Why]) {
        self.flush(which, g);
        end.waited[which] = true;
        labels::went("behind the end", which, end.n, 0);
        // SAFETY: a fence that lives as long as `self`; its signal is on its queue already.
        let _ = unsafe { self.cards[which].queue.Wait(&self.cards[LAST].done, end.n) };
        self.overlaps.waits(whys);
        overlap::learn(whys);
    }

    /// A list of the end says what it reads and writes. One behind the end waits for it if the two could meet.
    fn keeps_apart(&self, which: usize, g: &mut Going, open: &mut Open) {
        let end = &mut *lock(&self.end);
        let of_end = which == 0 && g.end;
        if let Some(touch) = open.touch.as_deref_mut().filter(|t| !t.instead.is_empty()) {
            let side = match which {
                0 if g.end => Side::End,
                0 if end.n != 0 => Side::After,
                _ => Side::Neither,
            };
            let (anew, mut views) = end.of.sorts_out(&self.device, touch, side);
            self.overlaps.shown_anew.fetch_add(anew, Relaxed);
            if !views.is_empty() {
                let pair = &mut lock(&self.pairs)[open.number];
                for view in views.drain(..) {
                    pair.twins.push(view.twin);
                    pair.textures.push(view.tex);
                }
            }
        }
        if let Some(touch) = open.touch.as_deref_mut()
            && let Some(later) = touch.later.take()
        {
            self.measures(which, g, end, touch, &later);
        }
        let ends = self.overlaps.ends.load(Relaxed);
        if of_end {
            // (An end is of the frame before the one it ends.)
            overlap::notes(ends + 1, open.name, true, open.touch.as_deref());
            end.of.add(open.touch.as_deref());
            end.of.traces |= open.traces;
            return;
        }
        if end.n == 0 {
            return;
        }
        end.of.wrote_since(open.touch.as_deref());
        if which == 0 && overlap::says() {
            overlap::notes(ends, end.nth + 1, false, open.touch.as_deref());
            end.nth += 1;
            self.overlaps.meets(&end.of.meets(open.touch.as_deref()), end.nth);
        }
        if !self.is_ahead(end, which) {
            return;
        }
        let mut whys = end.of.meets(open.touch.as_deref());
        if open.traces && end.of.traces {
            whys.push(Why::Structures);
        }
        if !whys.is_empty() {
            self.waits_for_end(end, which, g, &whys);
        }
    }

    /// Whether what the engine's queue was given last is the end of a frame beside the next. (All of it is on its way then.)
    pub(super) fn at_the_end(&self) -> bool {
        let mut g = lock(&self.cards[0].going);
        self.late(0, &mut g);
        self.flush(0, &mut g);
        g.end
    }

    /// The window's list, which reads these textures, is on the queue for the end of the frame too. What comes next is the next frame.
    pub(super) fn is_over(&self, reads: &[u32]) {
        let mut g = lock(&self.cards[0].going);
        if !g.end {
            return;
        }
        if !g.copies.is_empty() {
            self.send_copies(&mut g, None);
        }
        if g.led.is_some() {
            return self.rejoin(&mut g);
        }
        let end = &mut *lock(&self.end);
        end.of.tells();
        reads.iter().for_each(|&t| end.of.read(t));
        end.n = self.signals_last(end);
        end.of_last = true;
        end.waited = std::array::from_fn(|which| which == LAST);
        end.nth = 0;
        g.end = false;
        self.overlaps.ends.fetch_add(1, Relaxed);
        self.overlaps.unsaid.fetch_add(u64::from(end.of.is_unsaid()), Relaxed);
    }

    /// The engine's queue goes on behind the end that was begun, as if there had been one queue. Without one: this frame had no such end.
    pub(super) fn goes_on(&self) {
        let mut g = lock(&self.cards[0].going);
        if g.end {
            return self.rejoin(&mut g);
        }
        let end = &mut *lock(&self.end);
        if !std::mem::take(&mut end.began) {
            end.of_last = false;
            self.settles(&mut g, end);
        }
        if end.n != 0 && self.ahead(end) == 0 {
            end.n = 0;
            end.of.begin();
            end.words.clear();
        }
    }

    fn rejoin(&self, g: &mut Going) {
        self.flush(0, g);
        let end = &mut *lock(&self.end);
        end.n = self.signals_last(end);
        end.of_last = false;
        // (The others may still meet it.)
        end.waited = std::array::from_fn(|which| which == LAST || which == 0);
        // SAFETY: a fence that lives as long as `self`; its signal is on its queue already.
        let _ = unsafe { self.cards[0].queue.Wait(&self.cards[LAST].done, end.n) };
        g.end = false;
    }

    /// What the graphics queue is given next needs the structures that are built beside it.
    fn join(&self, g: &mut Going) {
        let n = std::mem::take(&mut g.beside);
        if n == 0 {
            return;
        }
        let done = &self.cards[BESIDE].done;
        if self.cards[BESIDE].reached(n, self.options.fences) {
            self.counts.over.fetch_add(1, Relaxed);
            return;
        }
        self.flush(0, g);
        self.counts.joined.fetch_add(1, Relaxed);
        labels::went("joins", 0, 0, n);
        // SAFETY: a fence that lives as long as `self`; its signal is on its queue already.
        unsafe {
            let _ = self.cards[0].queue.Wait(done, n);
            if g.end {
                let _ = self.cards[LAST].queue.Wait(done, n);
            }
        }
    }

    fn join_paths(&self, which: usize, g: &mut Going) {
        let p = self.beside_paths.load(Acquire);
        let producer = &self.cards[BESIDE];
        if p == 0 || producer.reached(p, self.options.fences) {
            return;
        }
        // Flush the independent prefix before the wait, including coalesced lists.
        self.flush(which, g);
        labels::went("joins paths", which, 0, p);
        // SAFETY: the published signal is already queued and the fence lives with self.
        unsafe {
            let _ = self.cards[which].queue.Wait(&producer.done, p);
            if which == 0 && g.end {
                let _ = self.cards[LAST].queue.Wait(&producer.done, p);
            }
        }
    }

    fn end_split(&self, g: &mut Going) -> Result<(), String> {
        let Some((_, split)) = &g.led else { return Ok(()) };
        let end = self.open(false)?;
        super::work::begins(&end);
        split.finish(&end.list);
        super::work::ends(&end);
        super::trail::ends(&end);
        // SAFETY: a fresh graphics list. Its pair keeps the textures until the batch lands.
        let closed = unsafe { end.list.Close() }.and_then(|()| self.options.command(&end));
        let list = match closed {
            Ok(list) => list,
            Err(e) => {
                self.waste(end);
                return Err(e.to_string());
            }
        };
        {
            let pair = &mut lock(&self.pairs)[end.number];
            pair.sent = true;
            pair.ending = g.led.take().map(|(_, split)| split);
        }
        g.group.push(Some(list.take(end.list)));
        g.batch.ran.push((end.number, end.marks));
        self.counts.ran[0].fetch_add(1, Relaxed);
        Ok(())
    }

    /// That was all of a call of the engine's: it goes out.
    pub(crate) fn sent(&self, which: usize) {
        self.flush_engine(which, &mut lock(&self.cards[which].going), 2);
    }

    #[inline]
    fn flush_engine(&self, which: usize, g: &mut Going, reason: usize) {
        if self.signals.optimize && (1..QUEUES).contains(&which) && !g.group.is_empty() {
            self.counts.compute_flushes[reason].fetch_add(1, Relaxed);
        }
        self.flush(which, g);
    }

    fn flush(&self, which: usize, g: &mut Going) {
        if !g.copies.is_empty() {
            self.send_copies(g, None);
        }
        if g.group.is_empty() {
            return;
        }
        let queue = &self.cards[if which == 0 && g.end { LAST } else { which }].queue;
        let _held = slow::Held::now();
        clock::record_submit(queue, g.batch.ran.iter().map(|r| r.0));
        // (If the wait for the mapper fails the device is gone, and the next call says it.)
        // SAFETY: closed lists of the queue's kind, which nobody records into before the card is through with them.
        let took = self.watch.call(which, g.group.len(), || drop(self.mapper.before(queue)), || unsafe { queue.ExecuteCommandLists(&g.group) });
        if labels::on() {
            labels::went("called", which, took.as_micros() as u64, g.group.len() as u64);
        }
        g.group.clear();
        self.counts.calls[which].fetch_add(1, Relaxed);
        self.took(took);
    }

    /// Lists were handed over, and that took so long.
    fn took(&self, time: Duration) {
        self.counts.microseconds.fetch_add(time.as_micros() as u64, Relaxed);
        slow::spent(On::Lists, time);
    }

    /// The engine wants `word` to say `value` when its queue has come so far: the end of a batch.
    pub(crate) fn signal(&self, which: usize, word: &Arc<Word>, value: u64) {
        let card = &self.cards[which];
        let at = Instant::now();
        let mut g = lock(&card.going);
        self.late(which, &mut g);
        self.flush_engine(which, &mut g, 3);
        // (What the engine's queue was given of a batch that ends behind the frame's end was told of there: [`Self::alone`].)
        let of_end = which == 0 && g.end;
        let n = g.signalled + u64::from(!of_end);
        labels::went("ends", which, word.address(), value);
        let mut landing = Landing { n, word: Some((word.clone(), value)), beside: g.beside.max(g.beside_paths), ..Default::default() };
        // Always publish the landing before its signal. Otherwise work() can pass it and sleep until an unrelated submission.
        if of_end {
            let mut end = lock(&self.end);
            landing.last = end.signalled + 1;
            card.enqueue(&mut g.batch, landing, self.options.reuse);
            self.signals_last(&mut end);
        } else {
            {
                let end = lock(&self.end);
                // Graphics also decides whether to wake the next frame early. Keep its live check.
                landing.last = if which == 0 { self.ahead(&end) } else { self.dependency(&end) };
                landing.soon = which == 0 && landing.last != 0 && overlap::runs_on() && end.of_last && end.of.is_apart();
                if self.signals.optimize && (1..QUEUES).contains(&which) {
                    let wait = end.compute_wait[which];
                    if g.idle_since.replace(wait) == Some(wait) && g.batch.ran.is_empty() && (self.coalesce || g.batch.notes.is_empty()) {
                        // Join only a still-pending landing under the same lock as
                        // land(). If it was already consumed, a fresh signal must
                        // wake the follower. Each CPU word keeps its own landing.
                        let mut queue = lock(&card.landing);
                        if queue.pending.back().is_some_and(|l| l.n == g.signalled) {
                            landing.n = g.signalled;
                            if !g.batch.notes.is_empty() {
                                landing.batch.notes = std::mem::take(&mut g.batch.notes);
                            }
                            queue.pending.push_back(landing);
                            self.counts.shared_signals.fetch_add(1, Relaxed);
                            return;
                        }
                    }
                }
            }
            g.signalled = n;
            if which == 0 {
                super::tickhold::sent(&card.queue, at);
            }
            card.enqueue(&mut g.batch, landing, self.options.reuse);
            card.signal(n);
        }
        self.counts.signals.fetch_add(1, Relaxed);
    }

    /// The engine's processor wrote a word that a queue may wait for.
    pub(crate) fn told(&self, address: u64, value: u64) {
        labels::went("told", 0, address, value);
        self.signals.told(address, value);
    }

    /// Does what waited for the card, as far as it has come. How far that is.
    pub(crate) fn land(&self) -> [u64; CARDS] {
        // Always poll graphics for device removal, even if every timeline is idle. Other fences on the same device can
        // only move past a completed signal after a new one has been issued. Never skip arming their events in work().
        let done = std::array::from_fn(|which| {
            self.cards[which].snapshot(self.options.idle_fences && which != 0, self.options.fences && matches!(which, BESIDE | LAST))
        });
        // Device removal is not completion. Leave the pairs intact for work()'s
        // device-loss path instead of recycling lists and their resources.
        if done.contains(&u64::MAX) {
            // (Before the lists are anybody's again.)
            super::trail::stopped();
            return done;
        }
        // (Behind that: a batch that is through finds the words it wrote in memory before its own is.)
        self.signals.look(self.options.fences.then_some(done[LAST]));
        let (beside, last) = (done[BESIDE], done[LAST]);
        for (which, (card, &done)) in self.cards.iter().zip(&done).enumerate() {
            let mut landing = lock(&card.landing);
            let tell = |word: &Word, value: u64| {
                labels::went("soon", 0, word.address(), value);
                self.counts.soon.fetch_add(1, Relaxed);
                word.soon(value);
            };
            if which == 0 && self.signals.optimize {
                // (To wake a thread is a call of Windows': whoever signals a batch must not wait for that.)
                let next = |landing: &mut Landings| {
                    let mut through = landing.pending.iter_mut().take_while(|l| l.n <= done && l.beside <= beside);
                    through.find(|l| l.soon && l.word.is_some()).and_then(|l| {
                        l.soon = false;
                        l.word.clone()
                    })
                };
                while let Some((word, value)) = next(&mut landing) {
                    drop(landing);
                    tell(&word, value);
                    landing = lock(&card.landing);
                }
            } else if which == 0 {
                for l in landing.pending.iter_mut().take_while(|l| l.n <= done && l.beside <= beside).filter(|l| l.soon) {
                    l.soon = false;
                    if let Some((word, value)) = &l.word {
                        tell(word, *value);
                    }
                }
            }
            while let Some(l) = landing.pending.pop_front_if(|l| l.n <= done && l.beside <= beside && l.last <= last) {
                // Never hold landing across a callback, a pair/free lock or a notification.
                drop(landing);
                for (pair, marks) in &l.batch.ran {
                    if let Some(clock) = clock::running() {
                        clock.landed(which, *pair, marks);
                    }
                    super::work::landed(card.kind, *pair);
                    super::rings::landed(*pair);
                    super::trail::landed(*pair);
                    if !self.options.retire {
                        self.give_back(*pair);
                    }
                }
                if self.options.retire && !l.batch.ran.is_empty() {
                    if self.signals.optimize {
                        for some in l.batch.ran.chunks(32) {
                            self.let_go(some.iter().map(|r| r.0));
                        }
                        self.unused(card.kind, l.batch.ran.iter().map(|r| r.0));
                    } else {
                        self.retire(card.kind, &l.batch.ran);
                    }
                }
                for &(address, value) in &l.batch.notes {
                    if word(address & !7).is_some() {
                        // SAFETY: memory of the title's, which its card's queue was told to write.
                        unsafe { AtomicU32::from_ptr(address as *mut u32) }.store(value, Release);
                    }
                }
                if let Some((word, value)) = l.word {
                    labels::went("through", card.kind, word.address(), value);
                    word.reached(value);
                }
                // (What is not used again goes here, not under the lock.)
                let spare = Some(l.batch.empty()).filter(|_| self.options.reuse);
                landing = lock(&card.landing);
                if let Some(batch) = spare {
                    landing.recycle(batch);
                }
            }
        }
        done
    }

    fn register_wait(&self, fences: &[Option<ID3D12Fence>; CARDS], next: &[u64; CARDS]) -> windows::core::Result<()> {
        // SAFETY: fences and an event that live as long as `self`; as many values as fences.
        // If a queue advanced since land(), the event is set at once.
        unsafe {
            self.device.SetEventOnMultipleFenceCompletion(
                fences.as_ptr(),
                next.as_ptr(),
                CARDS as u32,
                D3D12_MULTIPLE_FENCE_WAIT_FLAG_ANY,
                self.signals.wake.0,
            )
        }
    }

    /// Follows the queues until the process ends.
    pub(crate) fn work(&self) {
        // SAFETY: this thread's own. (The engine's threads wait for what it writes.)
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
        crate::engine::placement::in_front();
        let fences: [Option<ID3D12Fence>; CARDS] = std::array::from_fn(|which| Some(self.cards[which].done.clone()));
        let reuse = super::dlss_inputs::says("LARP_PC_SUBMIT_REUSE_WAIT");
        let mut wait = FenceWait::default();
        let mut gone = false;
        loop {
            let done = self.land();
            if done.contains(&u64::MAX) {
                if gone {
                    // (No present may come any more to say it: the engine waits for what does not come back.)
                    super::crash::ended(&self.device, "nothing that was sent to the card comes back");
                }
                gone = true;
                tracing::error!("PC renderer: the card's device is gone: nothing that was sent to it comes back{}{}", super::trail::stopped(), super::gdeflate_loader::stopped());
                std::thread::sleep(ANOTHER);
                continue;
            }
            let asked = wait.arm(done, reuse, |next| self.register_wait(&fences, next));
            if let Err(e) = &asked {
                static FIRST: std::sync::Once = std::sync::Once::new();
                FIRST.call_once(|| tracing::warn!("PC renderer: could not register a fence wait ({e}), polling until the next successful registration"));
            }
            let limit = if asked.is_err() || self.signals.any_late() { LOOK } else { INFINITE };
            // SAFETY: the wake event lives as long as this thread.
            unsafe { WaitForSingleObject(self.signals.wake.0, limit) };
        }
    }

    /// Whether the card is through with every list that was begun before `when`, and none of those is still being written.
    pub(crate) fn through(&self, when: Instant) -> bool {
        lock(&self.pairs).iter().all(|p| !p.begun || p.since > when)
    }

    /// Since when it was begun, for [`Self::lasted`].
    fn release(pair: &mut Pair) -> Instant {
        (pair.begun, pair.sent) = (false, false);
        pair.ending = None;
        pair.holds.clear();
        pair.twins.clear();
        pair.textures.clear();
        pair.since
    }

    /// (Not under the lock of the pairs: whoever begins a list needs that.)
    fn lasted(&self, since: Instant) {
        self.counts.longest.fetch_max(since.elapsed().as_micros() as u64, Relaxed);
    }

    /// The card is through with these pairs, or they will not run: what they kept goes, and nobody waits for that. They count as begun until it is
    /// gone, so that who asks whether all lists are through ([`Self::through`], [`Lists::still`]) hears nothing sooner than before.
    /// The kind of the last one.
    fn let_go(&self, numbers: impl Iterator<Item = usize> + Clone) -> usize {
        let mut left = LEFT.take();
        let (oldest, kind) = loop {
            let (mut oldest, mut kind, mut any) = (None::<Instant>, 0, false);
            let mut pairs = lock(&self.pairs);
            for number in numbers.clone() {
                let pair = &mut pairs[number];
                // ([`TwinLists::retire`] may give one that still counts as begun another copy meanwhile: they are looked at until nothing is left.)
                if left.take(pair) {
                    any = true;
                } else {
                    Self::release(pair);
                }
                oldest = Some(oldest.map_or(pair.since, |o| o.min(pair.since)));
                kind = pair.kind;
            }
            drop(pairs);
            if !any {
                break (oldest, kind);
            }
            left.clear();
        };
        LEFT.set(left);
        if let Some(since) = oldest {
            self.lasted(since);
        }
        kind
    }

    /// Whoever wants a list may have these now.
    fn unused(&self, kind: usize, numbers: impl Iterator<Item = usize>) {
        lock(&self.free[kind]).extend(numbers);
        // One reset worker consumes the flag. Until it takes it, another wake has no work to do.
        if !std::mem::replace(&mut *lock(&self.more.0), true) || !self.signals.optimize {
            self.more.1.notify_one();
        }
    }

    fn give_back(&self, pair: usize) {
        super::trail::landed(pair);
        if self.signals.optimize {
            let kind = self.let_go(std::iter::once(pair));
            return self.unused(kind, std::iter::once(pair));
        }
        let (since, kind) = {
            let pair = &mut lock(&self.pairs)[pair];
            (Self::release(pair), pair.kind)
        };
        self.lasted(since);
        self.unused(kind, std::iter::once(pair));
    }

    /// Begins a pair anew that nobody uses.
    fn anew(&self, number: usize) -> Result<(), String> {
        let (allocator, list, kind, old) = {
            let p = &mut lock(&self.pairs)[number];
            p.used = p.used.saturating_add(1);
            (p.allocator.clone(), p.list.clone(), p.kind, is_old(p.used, uses()))
        };
        if old {
            let of = [D3D12_COMMAND_LIST_TYPE_DIRECT, self.dispatch_type][kind];
            // SAFETY: a plain creation; the list is closed, the card is through with it, and nobody else has it.
            let new: ID3D12CommandAllocator = unsafe {
                let new = self.device.CreateCommandAllocator(of).map_err(err("new memory for a list"))?;
                list.Reset(&new, None).map_err(err("a list again, with new memory"))?;
                new
            };
            let before = {
                let p = &mut lock(&self.pairs)[number];
                p.used = 0;
                std::mem::replace(&mut p.allocator, new)
            };
            // (The driver frees it here, not under the lock.)
            drop((before, allocator));
            self.counts.renewed.fetch_add(1, Relaxed);
            return Ok(());
        }
        // SAFETY: the card is through with them, and nobody else has them.
        unsafe {
            allocator.Reset().map_err(err("a list's memory again"))?;
            list.Reset(&allocator, None).map_err(err("a list again"))
        }
    }

    /// Begins those anew that are not, so far. `false`: the device is gone.
    pub(crate) fn all_ready(&self) -> bool {
        for (free, ready) in self.free.iter().zip(&self.ready) {
            loop {
                let Some(number) = lock(free).pop() else { break };
                if self.anew(number).is_err() {
                    // (Whoever wants one says what is wrong.)
                    lock(free).push(number);
                    return false;
                }
                lock(ready).push(number);
            }
        }
        true
    }

    /// Begins lists anew as soon as the card is through with them, until the process ends.
    pub(crate) fn make_ready(&self) {
        // SAFETY: this thread's own.
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
        crate::engine::placement::in_front();
        while self.all_ready() {
            let mut more = lock(&self.more.0);
            while !std::mem::take(&mut *more) {
                more = self.more.1.wait(more).unwrap_or_else(|e| e.into_inner());
            }
        }
    }

    /// A list of ours that will not run.
    fn lost(&self, open: Open, how: &AtomicU64) {
        how.fetch_add(1, Relaxed);
        self.give_back(open.number);
    }

    /// What the engine's list had in it when it began anew.
    pub(crate) fn forgotten(&self, orders: Vec<Order>) {
        for order in orders {
            if let Order::Run(open) | Order::Beside(open) | Order::Alone(open) | Order::Late(open) = order {
                self.lost(open, &self.counts.stale);
            }
        }
    }

    /// Which of the card's queues have work the card is not through with, while the game stands still. Takes no lock.
    pub(crate) fn standing(&self) -> String {
        behind(self.cards.each_ref().map(Card::standing))
    }

    pub(crate) fn line(&self) -> String {
        let c = &self.counts;
        let n = |v: &AtomicU64| v.load(Relaxed);
        let all = |v: &[AtomicU64]| v.iter().map(|v| n(v).to_string()).collect::<Vec<_>>().join("+");
        // (Not in the line itself: the lock would be held until all of that is written.)
        let (made, open, oldest) = {
            let pairs = lock(&self.pairs);
            let begun = || pairs.iter().filter(|p| p.begun).map(|p| p.since);
            (pairs.len(), begun().count(), begun().min())
        };
        let oldest = oldest.map_or(Duration::ZERO, |since| since.elapsed());
        self.overlaps.all().iter().for_each(|l| tracing::info!("PC renderer: beside the end of a frame: {l}"));
        format!(
            "lists: {} run in {} calls, on the graphics queue, the four compute queues, the one for builds beside them ({} times a list waited for \
             those, {} times they were through by then) and the two for the end of a frame{}, {} of them behind a word that others wait for; {:.1} ms in those calls; {} signals; {} lists made, {} given new memory, {} begun anew only \
             when wanted, {:.1} ms; the card was \
             through with one {} ms after its beginning at the latest since the last line, {open} are begun now, the oldest {} ms ago; {} \
             never ran because the engine's list began anew, {} had none to run in, {} of the wrong kind, {} torn from the one they go on from; {}; the engine's threads waited for a queue {} times \
             (over at once + soon + woken + not woken), {:.0} ms asleep in all; {} times all but the end of a frame was through first; {} adjacent copies combined; \
             {} empty compute batches shared a signal; compute calls at wait+write+send+signal: {}{}",
            all(&c.ran),
            all(&c.calls),
            n(&c.joined),
            n(&c.over),
            self.overlaps.line().unwrap_or_default(),
            n(&c.late),
            n(&c.microseconds) as f64 / 1000.0,
            n(&c.signals),
            made,
            n(&c.renewed),
            n(&c.unready),
            n(&c.waited) as f64 / 1000.0,
            c.longest.swap(0, Relaxed) / 1000,
            oldest.as_millis(),
            n(&c.stale),
            n(&c.nowhere),
            n(&c.wrong),
            n(&c.torn),
            self.signals.line(),
            all(&WAITS),
            n(&SLEPT) as f64 / 1000.0,
            n(&c.soon),
            n(&c.coalesced),
            n(&c.shared_signals),
            all(&c.compute_flushes),
            self.watch.line(),
        )
    }
}

impl Lists for Submission {
    fn through(&self, when: Instant) -> bool {
        Submission::through(self, when)
    }

    fn open(&self, compute: bool) -> Result<Open, String> {
        let kind = usize::from(compute);
        let ready = lock(&self.ready[kind]).pop();
        let number = match ready {
            Some(number) => Some(number),
            None => {
                let number = lock(&self.free[kind]).pop();
                if let Some(number) = number {
                    let began = Instant::now();
                    self.anew(number)?;
                    self.counts.unready.fetch_add(1, Relaxed);
                    self.counts.waited.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
                }
                number
            }
        };
        if let Some(number) = number {
            let list = {
                let p = &mut lock(&self.pairs)[number];
                (p.begun, p.since) = (true, Instant::now());
                p.list.clone()
            };
            let open = Open::new(list, number);
            super::trail::begins(&open, compute);
            return Ok(open);
        }
        let kind_of = [D3D12_COMMAND_LIST_TYPE_DIRECT, self.dispatch_type][kind];
        // SAFETY: plain creations.
        let (allocator, list) = unsafe {
            let allocator: ID3D12CommandAllocator = self.device.CreateCommandAllocator(kind_of).map_err(err("memory for a list"))?;
            let list: ID3D12GraphicsCommandList = self.device.CreateCommandList(0, kind_of, &allocator, None).map_err(err("a list"))?;
            (allocator, list.cast::<ID3D12GraphicsCommandList7>().map_err(err("a list that knows barriers"))?)
        };
        let pair = Pair {
            allocator, list: list.clone(), kind, used: 0, begun: true, sent: false, since: Instant::now(), ending: None,
            holds: Vec::new(), twins: Vec::new(), textures: Vec::new(),
        };
        let number = {
            let mut pairs = lock(&self.pairs);
            pairs.push(pair);
            pairs.len() - 1
        };
        let open = Open::new(list, number);
        super::trail::begins(&open, compute);
        Ok(open)
    }

    fn send(&self, open: Open, token: usize) {
        // SAFETY: the list a context of the engine's has open.
        match unsafe { objects::List::at(token) } {
            Some(list) => list.put(Order::Run(open)),
            None => self.lost(open, &self.counts.nowhere),
        }
    }

    fn beside(&self) -> bool {
        self.dispatch_type == D3D12_COMMAND_LIST_TYPE_COMPUTE
    }

    fn send_late(&self, open: Open, token: usize) {
        // SAFETY: as for `send`.
        match unsafe { objects::List::at(token) } {
            Some(list) => list.put(Order::Late(open)),
            None => self.lost(open, &self.counts.nowhere),
        }
    }

    fn send_beside(&self, open: Open, token: usize) {
        // SAFETY: as for `send`.
        match unsafe { objects::List::at(token) } {
            Some(list) => list.put(Order::Beside(open)),
            None => self.lost(open, &self.counts.nowhere),
        }
    }

    fn send_alone(&self, open: Open, token: usize) {
        // SAFETY: as for `send`.
        match unsafe { objects::List::at(token) } {
            Some(list) => list.put(Order::Alone(open)),
            None => self.lost(open, &self.counts.nowhere),
        }
    }

    fn waste(&self, open: Open) {
        super::rings::wasted(open.number);
        self.give_back(open.number);
    }

    fn still(&self, f: &mut dyn FnMut()) -> Result<(), [usize; 2]> {
        let began = Instant::now();
        loop {
            {
                // (Whoever begins a list needs these.)
                let pairs = lock(&self.pairs);
                let sent = pairs.iter().filter(|p| p.begun && p.sent).count();
                let unsent = pairs.iter().filter(|p| p.begun).count() - sent;
                if unsent + sent == 0 {
                    f();
                    return Ok(());
                }
                if began.elapsed() >= if unsent != 0 { UNSENT } else { THROUGH } {
                    return Err([unsent, sent]);
                }
            }
            // (The thread that follows the queues gives them back.)
            std::thread::sleep(Duration::from_micros(200));
        }
    }
}

/// An event, given back in the end.
struct Event(HANDLE);

// SAFETY: a handle of the process, for any of its threads.
unsafe impl Send for Event {}
// SAFETY: as above.
unsafe impl Sync for Event {}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: ours.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// A word of the engine's, as the card has it.
struct Signal {
    timeline: Arc<Timeline>,
    /// Whether somebody signals the fence as the word is written: a queue, or [`Signals::told`].
    followed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Writer {
    Queue(usize),
    Cpu(u32),
}

struct Timeline {
    fence: ID3D12Fence,
    first: Option<Writer>,
    last: AtomicU64,
    // A lower value may still be queued, even with increasing submissions
    // from different writers. Memory-following fences also keep their waits.
    may_rewind: AtomicBool,
}

impl Timeline {
    fn writing(&self, writer: Writer, value: u64, fell: &AtomicU64) {
        if value < self.last.swap(value, Relaxed) {
            self.may_rewind.store(true, Release);
            fell.fetch_add(1, Relaxed);
        } else if self.first != Some(writer) {
            self.may_rewind.store(true, Release);
        }
    }
}

/// A word and its fence that do not say the same yet.
struct Late {
    address: u64,
    value: u64,
    timeline: Arc<Timeline>,
    /// The card writes it: the memory follows the fence. Else a queue waits for one that nobody was seen to write: the fence follows the memory.
    by_card: bool,
    /// The end of the frame before has to be over too, up to this signal: who reads the word takes it that all before it is done.
    last: u64,
}

/// The engine has some forty words: with one place for each hash about a quarter of them would find theirs taken.
const KNOWN: usize = 64;
const PROBES: usize = 16;

/// The words the engine's queues wait for each other with, by address.
struct Signals {
    device: ID3D12Device,
    all: Mutex<HashMap<u64, Signal>>,
    // Only the identity of a followed fence is immutable. Never cache a word
    // value: both CPU and queue writes can rewind it.
    // Entries stay for good and are added under `all`, each at the first free
    // place from its own on: a lookup may stop at one that is empty.
    known: [OnceLock<(u64, Arc<Timeline>)>; KNOWN],
    late: Mutex<Vec<Late>>,
    /// Those of `late` that the card is through with, on their way to memory. (Taken before `late`.)
    through: Mutex<Vec<Late>>,
    any: AtomicBool,
    wake: Event,
    /// How far the queue for the end of a frame is.
    last: ID3D12Fence,
    /// Reuse the fence of a known writer for both queues.
    optimize: bool,
    opt2: bool,
    waits: AtomicU64,
    completed_waits: AtomicU64,
    ordered_waits: AtomicU64,
    writes: AtomicU64,
    told: AtomicU64,
    /// Waits for words nobody was seen to write; writes of less than was there; words whose memory was gone.
    strange: AtomicU64,
    fell: AtomicU64,
    gone: AtomicU64,
}

impl Signals {
    fn new(device: &ID3D12Device, last: ID3D12Fence) -> Result<Signals, String> {
        // SAFETY: a plain creation.
        let wake = Event(unsafe { CreateEventW(None, false, false, None) }.map_err(err("an event for our lists"))?);
        Ok(Signals {
            device: device.clone(),
            all: Mutex::default(),
            known: std::array::from_fn(|_| OnceLock::new()),
            late: Mutex::default(),
            through: Mutex::default(),
            any: AtomicBool::new(false),
            wake,
            last,
            optimize: super::dlss_inputs::says("LARP_PC_SUBMIT_OPT"),
            opt2: *SUBMIT_OPT2,
            waits: AtomicU64::new(0),
            completed_waits: AtomicU64::new(0),
            ordered_waits: AtomicU64::new(0),
            writes: AtomicU64::new(0),
            told: AtomicU64::new(0),
            strange: AtomicU64::new(0),
            fell: AtomicU64::new(0),
            gone: AtomicU64::new(0),
        })
    }

    /// Where the word may be among the known ones, in the order to look.
    #[inline]
    fn places(&self, address: u64) -> impl Iterator<Item = &OnceLock<(u64, Arc<Timeline>)>> {
        let first = (address.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 58) as usize;
        let probes = if self.optimize { PROBES } else { 1 };
        (first..first + probes).map(|i| &self.known[i % KNOWN])
    }

    #[inline]
    fn known(&self, address: u64) -> Option<&Arc<Timeline>> {
        self.places(address).map_while(OnceLock::get).find(|(at, _)| *at == address).map(|(_, timeline)| timeline)
    }

    /// The word's fence for a write or a wait (`None`), and whether a writer is known.
    fn fence(&self, address: u64, write: Option<(Writer, u64)>) -> Option<(Arc<Timeline>, bool)> {
        if self.opt2 && let Some(timeline) = self.known(address) {
            if let Some((writer, value)) = write {
                timeline.writing(writer, value, &self.fell);
            }
            return Some((timeline.clone(), true));
        }
        let mut all = lock(&self.all);
        let s = match all.entry(address) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                // SAFETY: a plain creation. (If it fails the device is gone, and the next call says it.)
                let fence = unsafe { self.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.ok()?;
                let timeline = Arc::new(Timeline {
                    fence, first: write.map(|(writer, _)| writer), last: AtomicU64::new(0), may_rewind: AtomicBool::new(write.is_none()),
                });
                e.insert(Signal { timeline, followed: false })
            }
        };
        if let Some((writer, value)) = write {
            s.timeline.writing(writer, value, &self.fell);
            if !std::mem::replace(&mut s.followed, true) {
                // From now on it is signalled as it is written: nothing may set it to what the memory said some time ago.
                lock(&self.late).retain(|l| l.by_card || l.address != address);
                if self.opt2 && let Some(place) = self.places(address).find(|p| p.get().is_none()) {
                    // (`all` is locked: nobody else takes the place, and no word comes here twice.)
                    let _ = place.set((address, s.timeline.clone()));
                }
            }
        }
        Some((s.timeline.clone(), s.followed))
    }

    fn write(&self, queue: &ID3D12CommandQueue, address: u64, value: u64, last: u64) -> bool {
        self.writes.fetch_add(1, Relaxed);
        let writer = Writer::Queue(queue.as_raw() as usize);
        let Some((timeline, _)) = self.fence(address, Some((writer, value))) else { return false };
        // SAFETY: a fence that lives as long as `self`.
        let sent = unsafe { queue.Signal(&timeline.fence, value) }.is_ok();
        self.is_late(Late { address, value, timeline, by_card: true, last });
        sent
    }

    /// Whether a new completion point is needed. The caller always keeps the execution
    /// boundary. Only a single physical queue can use its own prior ordering, and
    /// only for a known, single GPU writer that has never rewound the word.
    fn wait(&self, queue: &ID3D12CommandQueue, also: Option<&ID3D12CommandQueue>, address: u64, value: u64, mut one: Option<&mut Going>) -> bool {
        self.waits.fetch_add(1 + u64::from(also.is_some()), Relaxed);
        let mut known = None;
        let mut needed = false;
        for q in [Some(queue), also].into_iter().flatten() {
            let Some((timeline, followed)) = known.take().or_else(|| self.fence(address, None)) else {
                needed = true;
                continue;
            };
            let fence = &timeline.fence;
            let stable = followed && !timeline.may_rewind.load(Acquire);
            let gpu = matches!(timeline.first, Some(Writer::Queue(_)));
            let prior = one.take().filter(|_| stable && gpu);
            if prior.as_ref().and_then(|g| g.ordered).is_some_and(|(at, n)| at == address && n >= value) {
                self.ordered_waits.fetch_add(1, Relaxed);
                continue;
            }
            // SAFETY: a plain query. Never count device removal as completion.
            let complete = self.opt2 && stable && {
                let done = unsafe { fence.GetCompletedValue() };
                done != u64::MAX && done >= value
            };
            if complete {
                self.completed_waits.fetch_add(1, Relaxed);
                // A new GPU dependency can be complete before look() has copied
                // its word to memory. Don't attach it to an older landing that
                // the follower may already be draining. CPU words are in place.
                needed |= gpu;
            } else {
                needed = true;
                // SAFETY: a fence that lives as long as `self`, on the queues' device.
                let sent = unsafe { q.Wait(fence, value) }.is_ok();
                if let Some(g) = prior {
                    g.ordered = sent.then_some((address, value));
                }
            }
            if (self.optimize || self.opt2) && followed {
                known = Some((timeline, true));
                continue;
            }
            // SAFETY: a plain query.
            let there = unsafe { fence.GetCompletedValue() >= value };
            // (One that was set once and for all is waited for again and again.)
            if !followed && !there {
                // A writer could have appeared between fence() and Wait(). Keep the same all -> late order as fence()
                // so an old memory value can never be registered to signal a fence that now has a writer.
                let all = lock(&self.all);
                if all.get(&address).is_some_and(|s| s.followed) {
                    continue;
                }
                self.strange.fetch_add(1, Relaxed);
                self.is_late(Late { address, value, timeline, by_card: false, last: 0 });
            }
        }
        needed
    }

    fn told(&self, address: u64, value: u64) {
        self.told.fetch_add(1, Relaxed);
        // SAFETY: the calling thread's own ID.
        let writer = Writer::Cpu(unsafe { GetCurrentThreadId() });
        let Some((timeline, _)) = self.fence(address, Some((writer, value))) else { return };
        // SAFETY: as above.
        let _ = unsafe { timeline.fence.Signal(value) };
    }

    fn is_late(&self, l: Late) {
        lock(&self.late).push(l);
        if !self.any.swap(true, Release) {
            // SAFETY: ours.
            let _ = unsafe { SetEvent(self.wake.0) };
        }
    }

    fn any_late(&self) -> bool {
        self.any.load(Acquire)
    }

    /// Lets memory and fences say the same.
    fn look(&self, mut last: Option<u64>) {
        if !self.any_late() {
            return;
        }
        // One at a time: the values of a word get to memory in their order, and who comes second finds there what the first took.
        let mut through = lock(&self.through);
        let mut late = lock(&self.late);
        through.extend(late.extract_if(.., |l| self.is_through(l, &mut last)).filter(|l| l.by_card));
        if self.optimize && !through.is_empty() {
            // Asking Windows for each word takes long. Whoever writes one meanwhile must not wait for that.
            drop(late);
            through.drain(..).for_each(|l| self.publish(&l));
            late = lock(&self.late);
        } else {
            through.drain(..).for_each(|l| self.publish(&l));
        }
        // Only now: until then nobody may take it that memory has it all.
        self.any.store(!late.is_empty(), Release);
    }

    /// Whether the fence has come so far, for a word the card writes. For any other the fence follows the memory here.
    fn is_through(&self, l: &Late, last: &mut Option<u64>) -> bool {
        if l.by_card {
            // Word fences may fall. Only LAST has a monotone timeline we can reuse across writes.
            // SAFETY: plain queries.
            if unsafe { l.timeline.fence.GetCompletedValue() } < l.value {
                return false;
            }
            if last.is_none_or(|done| done < l.last) {
                // SAFETY: LAST lives with the submission.
                let done = unsafe { self.last.GetCompletedValue() };
                if let Some(cached) = last {
                    *cached = done;
                }
                return done >= l.last;
            }
            return true;
        }
        let Some(now) = word(l.address) else {
            self.gone.fetch_add(1, Relaxed);
            return true;
        };
        if now >= l.value {
            // SAFETY: nobody else signals it (see [`Self::fence`], which takes the lock of `late`).
            let _ = unsafe { l.timeline.fence.Signal(now) };
        }
        now >= l.value
    }

    /// The memory follows the fence.
    fn publish(&self, l: &Late) {
        if word(l.address).is_none() {
            self.gone.fetch_add(1, Relaxed);
            return;
        }
        // SAFETY: memory of the title's with a word its queues use, which is there.
        unsafe { AtomicU64::from_ptr(l.address as *mut u64) }.store(l.value, Release);
        labels::went("in memory", 0, l.address, l.value);
    }

    fn line(&self) -> String {
        let n = |v: &AtomicU64| v.load(Relaxed);
        let known = lock(&self.all).len();
        format!(
            "{known} words between the queues: {} waits, {} writes of the card's, {} of the processor's; {} waits for one nobody was seen to write, {} \
             writes of less than was there, {} words whose memory was gone; {} waits already complete; {} waits already ordered",
            n(&self.waits),
            n(&self.writes),
            n(&self.told),
            n(&self.strange),
            n(&self.fell),
            n(&self.gone),
            n(&self.completed_waits),
            n(&self.ordered_waits),
        )
    }
}

// Each bench uses eight queues on the same D3D12 device, deliberately stalls some of them and changes the
// process-wide overlap setting. Give the *fixture* exclusive use until it drops. The submission, follower,
// reset and recording threads inside the bench still run concurrently, without any test locks in Submission.
#[cfg(test)]
mod testgpu {
    use crate::render::testgpu::Gpu as Device;
    use std::sync::{Mutex, MutexGuard, OnceLock};
    use windows::Win32::Graphics::Direct3D12::{D3D12_COMMAND_QUEUE_DESC, ID3D12Device};

    pub(super) struct Gpu {
        gpu: Device,
        _exclusive: MutexGuard<'static, ()>,
    }

    impl Gpu {
        pub(super) fn get() -> Option<Self> {
            static EXCLUSIVE: Mutex<()> = Mutex::new(());
            static DEVICE: OnceLock<Option<ID3D12Device>> = OnceLock::new();
            let guard = super::lock(&EXCLUSIVE);
            // Probe the adapter and enable the debug layer once. Each test still has entirely fresh queues and fences.
            let device = DEVICE.get_or_init(|| Device::get().map(|gpu| gpu.device)).clone()?;
            // SAFETY: a direct queue on the test device, as in render::testgpu::Gpu::get.
            let queue = unsafe { device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()) }.expect("graphics queue");
            Some(Self { gpu: Device { device, queue }, _exclusive: guard })
        }
    }

    impl std::ops::Deref for Gpu {
        type Target = Device;
        fn deref(&self) -> &Device {
            &self.gpu
        }
    }
}

#[cfg(test)]
use super::rays;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_queues_a_card_stands_still_with_are_told_by_name() {
        let mut queues = [[0; 2]; CARDS];
        assert_eq!(behind(queues), "the card is through with all its queues were given");
        queues[0] = [212, 208];
        queues[1] = [9, 9];
        queues[LAST] = [6, 5];
        assert_eq!(behind(queues), "the card is not through with its queues: graphics 208 of 212, end of a frame 5 of 6");
        queues[2] = [3, u64::MAX];
        assert_eq!(behind(queues), "the card's queues are gone with its device");
    }

    // Resolve the suite's super::super::testgpu through the exclusive fixture above.
    mod queues {
        include!("submit_tests.rs");

        #[test]
        fn copies_in_separate_lists_share_only_one_engine_call() {
            let Some(b) = twins::bench() else { return };
            let s = &b.s;
            b.put(&[73, 0, 0, 0, 0, 0]);
            lock(&s.cards[0].going).end = true;
            let copy = |from: usize, to: usize| {
                let Order::Run(mut o) = b.copy(false, from as u64, to as u64) else { unreachable!() };
                let mut t = Box::<overlap::Touch>::default();
                // SAFETY: separate buffers kept by the bench until the batch lands.
                unsafe {
                    t.bytes(b.places[from].GetGPUVirtualAddress(), 4, false);
                    t.bytes(b.places[to].GetGPUVirtualAddress(), 4, true);
                }
                o.touch = Some(t);
                s.go(0, vec![Order::Run(o)]);
            };
            copy(0, 1);
            copy(0, 2);
            copy(1, 3); // Depends on the first copy, even though the second is independent.
            s.sent(0);
            copy(0, 4);
            s.sent(0);
            copy(0, 5);
            let done = Arc::<Word>::default();
            s.signal(0, &done, 1);
            b.until("the end and its copies", || done.now() == 1);
            let combined = u64::from(s.across_lists);
            assert_eq!(s.counts.coalesced.load(Relaxed), combined);
            assert_eq!(s.counts.calls[0].load(Relaxed), 5 - combined);
            assert_eq!(lock(&s.cards[0].going).signalled, 5 - combined);
            assert_eq!(b.has(6), [73; 6]);
            b.quiet();
        }

        mod twins {
            use super::*;
            use crate::render::textures::{Shape, TARGET, Tex, Textures, as_desc};
            use std::sync::{RwLock, mpsc};
            use windows::Win32::Graphics::Direct3D::ID3DDestructionNotifier;

            pub(super) fn bench() -> Option<Bench> {
                let b = Bench::new();
                if std::env::var("TEQUILA_D3D_DEBUG").as_deref() == Ok("1") {
                    b.as_ref().expect("D3D12 test device").gpu.device.cast::<ID3D12InfoQueue>().expect("D3D12 debug layer");
                }
                b
            }

            pub(super) fn movie(b: &Bench) -> (Arc<Tex>, overlap::Known, Tex) {
                let textures = Textures::new(&b.gpu.device).unwrap();
                let shape = Shape { dimension: 3, width: 1088, height: 1088, depth: 1, mips: 1, format: 28, samples: 1, flags: TARGET };
                let tex = Arc::new(textures.make(shape).unwrap());
                let known = overlap::Known::for_test(&b.gpu.device, &tex, TwinLists(Arc::downgrade(&b.s.pairs)));
                (tex, known, textures.make(shape).unwrap())
            }

            // Observe the real COM lifetime as well as the Rust owner. The
            // callback owns the sender and holds no reference to the resource.
            fn destruction(resource: &ID3D12Resource) -> mpsc::Receiver<()> {
                let (tx, rx) = mpsc::channel();
                when_destroyed(resource, move || _ = tx.send(()));
                rx
            }

            fn when_destroyed(resource: &ID3D12Resource, f: impl FnOnce() + Send + 'static) {
                type Then = Box<dyn FnOnce() + Send>;
                unsafe extern "system" fn destroyed(data: *mut std::ffi::c_void) {
                    // SAFETY: D3D invokes this once with the registered box.
                    let then = unsafe { Box::from_raw(data.cast::<Then>()) };
                    then();
                }
                let notifier = resource.cast::<ID3DDestructionNotifier>().unwrap();
                let data = Box::into_raw(Box::new(Box::new(f) as Then));
                // SAFETY: on success ownership passes to destroyed.
                if let Err(e) = unsafe { notifier.RegisterDestructionCallback(Some(destroyed), data.cast()) } {
                    drop(unsafe { Box::from_raw(data) });
                    panic!("watching the texture: {e}");
                }
            }

            struct Gate(ID3D12Fence);

            impl Gate {
                fn new(b: &Bench, waits: &[(usize, u64)]) -> Self {
                    // SAFETY: these queues and the fence belong to the same device.
                    let gate = Self(unsafe { b.gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap());
                    for &(queue, n) in waits {
                        unsafe { b.s.cards[queue].queue.Wait(&gate.0, n) }.unwrap();
                    }
                    gate
                }

                fn pass(&self, n: u64) {
                    // SAFETY: the test is the only writer.
                    unsafe { self.0.Signal(n) }.unwrap();
                }
            }

            impl Drop for Gate {
                fn drop(&mut self) {
                    // Release queued waits even on an assertion failure.
                    let _ = unsafe { self.0.Signal(3) };
                    overlap::is_ready(false);
                }
            }

            #[test]
            fn ordered_waits_and_notes_share_a_pending_compute_signal() {
                let Some(b) = bench() else { return };
                let s = &b.s;
                let gate = Gate::new(&b, &[(0, 1)]);
                let source = AtomicU64::new(0);
                let address = source.as_ptr() as u64;
                let note = AtomicU64::new(0);
                let done: [Arc<Word>; 3] = Default::default();
                s.go(0, vec![Order::Write { address, value: 7 }, Order::Wait { address, value: 7 }]);
                s.go(1, vec![Order::Wait { address, value: 7 }]);
                s.signal(1, &done[0], 1);
                s.go(1, vec![Order::Wait { address, value: 6 }, Order::Note { address: note.as_ptr() as u64, value: 23 }]);
                s.signal(1, &done[1], 2);
                s.go(1, vec![Order::Wait { address, value: 8 }]);
                s.signal(1, &done[2], 3);
                s.land();
                let held = (done.each_ref().map(|w| w.now()), note.load(Acquire));
                gate.pass(1);
                b.until("the first two batches", || done[1].now() == 2);
                let first = (done.each_ref().map(|w| w.now()), note.load(Acquire));
                s.go(0, vec![Order::Write { address, value: 8 }]);
                b.until("the stronger wait", || done[2].now() == 3);
                assert_eq!(held, ([0; 3], 0));
                assert_eq!(first, ([1, 2, 0], 23));
                assert_eq!(source.load(Acquire), 8);
                assert_eq!(s.signals.ordered_waits.load(Relaxed), 2 * u64::from(s.coalesce));
                let shared = u64::from(s.coalesce && s.signals.optimize);
                assert_eq!(s.counts.shared_signals.load(Relaxed), shared);
                assert_eq!(s.counts.signals.load(Relaxed), 3 - shared);
                b.quiet();
            }

            #[test]
            fn a_completed_cpu_wait_can_share_but_an_external_queue_wait_cannot() {
                let Some(b) = bench() else { return };
                let s = &b.s;
                let cpu = AtomicU64::new(1);
                let address = cpu.as_ptr() as u64;
                s.told(address, 1);
                let done: [Arc<Word>; 3] = Default::default();
                let first = Gate::new(&b, &[(1, 1)]);
                s.signal(1, &done[0], 1);
                s.go(1, vec![Order::Wait { address, value: 1 }]);
                s.signal(1, &done[1], 2);
                // As in alone(), a wait can be added without taking this queue's going.
                let next = Gate::new(&b, &[(1, 1)]);
                lock(&s.end).compute_wait[1] += 1;
                s.signal(1, &done[2], 3);
                first.pass(1);
                b.until("the idle batch", || done[1].now() == 2);
                let before = done[2].now();
                next.pass(1);
                b.until("the external wait", || done[2].now() == 3);
                assert_eq!(before, 0);
                assert_eq!(s.counts.shared_signals.load(Relaxed), u64::from(s.coalesce && s.signals.optimize && s.signals.opt2));
                b.quiet();
            }

            fn read(b: &Bench, compute: bool, from: &ID3D12Resource, to: &Tex) -> Open {
                let open = b.s.open(compute).unwrap();
                // SAFETY: matching textures in COMMON, held through the landing.
                unsafe {
                    open.list.CopyResource(&to.resource, from);
                    open.list.Close().unwrap();
                }
                open
            }

            #[test]
            fn pruning_an_orphan_waits_for_both_graphics_and_last() {
                let Some(b) = bench() else { return };
                let (tex, known, out) = movie(&b);
                let snapshot = Arc::new(known);
                let state = RwLock::new(Some(snapshot.clone()));
                let twin = snapshot.twin(tex.id, overlap::RAYS).unwrap();
                let weak = Arc::downgrade(twin);
                let gone = destruction(&twin.twin);
                let gate = Gate::new(&b, &[(0, 1), (LAST, 2)]);
                overlap::is_ready(true);
                let done = Arc::<Word>::default();
                // Deliberately give neither list an explicit owner. A cache
                // lookup followed by a raw D3D12 borrow must suffice.
                b.s.go(0, vec![Order::Run(read(&b, false, &twin.twin, &out))]);
                b.s.signal(0, &done, 1);
                let mut first = b.s.open(true).unwrap();
                first.touch = Some(Box::default());
                unsafe { first.list.Close() }.unwrap();
                b.s.go(0, vec![Order::Alone(first), Order::Run(read(&b, false, &twin.twin, &out))]);
                b.s.signal(0, &done, 2);
                assert!(b.s.at_the_end());
                b.s.is_over(&[]);
                drop(tex);
                overlap::prune_known(&state, &AtomicU64::new(1));
                assert!(state.read().unwrap().as_ref().unwrap().is_empty());
                drop(snapshot);
                b.s.land();
                assert!(weak.upgrade().is_some() && gone.try_recv().is_err());
                gate.pass(1);
                b.until("graphics", || done.now() == 1 && !lock(&b.s.pairs).iter().any(|p| p.kind == 1 && p.begun));
                assert!(weak.upgrade().is_some() && gone.try_recv().is_err());
                gate.pass(2);
                b.until("LAST", || done.now() == 2);
                assert!(weak.upgrade().is_none());
                gone.recv_timeout(Duration::from_secs(2)).unwrap();
                assert_eq!(b.gpu.complaints(), Vec::<String>::new());
            }

            #[test]
            fn aside_keeps_both_copy_locations_without_a_following_alone() {
                let Some(b) = bench() else { return };
                let (tex, known, _out) = movie(&b);
                let source = Arc::downgrade(&tex);
                let twin = known.twin(tex.id, overlap::RAYS).unwrap();
                let weak = Arc::downgrade(twin);
                let gone = [destruction(&tex.resource), destruction(&twin.twin)];
                let gate = Gate::new(&b, &[(0, 1)]);
                let mut open = b.s.open(false).unwrap();
                open.touch = Some(Box::new(overlap::Touch { ours: true, ..Default::default() }));
                overlap::copy(&open.list, &known, &tex, &twin.twin);
                unsafe { open.list.Close() }.unwrap();
                drop((tex, known));
                assert!(source.upgrade().is_some() && weak.upgrade().is_some());
                let done = Arc::<Word>::default();
                b.s.go(0, vec![Order::Run(open)]);
                b.s.signal(0, &done, 1);
                b.s.land();
                assert!(gone.iter().all(|rx| rx.try_recv().is_err()));
                gate.pass(1);
                b.until("the isolated graphics copy", || done.now() == 1);
                assert!(source.upgrade().is_none() && weak.upgrade().is_none());
                for rx in gone {
                    rx.recv_timeout(Duration::from_secs(2)).unwrap();
                }
                assert_eq!(b.gpu.complaints(), Vec::<String>::new());
            }

            /// The last of a texture goes when the card is through with the list, and whoever begins another meanwhile does not wait for that.
            /// (Switched off, it goes under the lock.)
            #[test]
            fn what_a_list_kept_goes_behind_its_fence_and_outside_the_lock() {
                for (optimize, retire) in [(false, false), (false, true), (true, false), (true, true)] {
                    let Some(mut b) = bench() else { return };
                    let s = Arc::get_mut(&mut b.s).unwrap();
                    (s.signals.optimize, s.options.retire) = (optimize, retire);
                    let (tex, known, _out) = movie(&b);
                    let twin = known.twin(tex.id, overlap::RAYS).unwrap();
                    let (tx, rx) = mpsc::channel();
                    for resource in [&tex.resource, &twin.twin] {
                        let (tx, pairs) = (tx.clone(), Arc::downgrade(&b.s.pairs));
                        when_destroyed(resource, move || {
                            // (A lock this very thread holds is not to be had either.)
                            let begun = pairs.upgrade().and_then(|pairs| pairs.try_lock().ok().map(|p| p[0].begun));
                            let _ = tx.send(begun);
                        });
                    }
                    let gate = Gate::new(&b, &[(0, 1)]);
                    let open = b.s.open(false).unwrap();
                    assert_eq!(open.number, 0);
                    overlap::copy(&open.list, &known, &tex, &twin.twin);
                    unsafe { open.list.Close() }.unwrap();
                    drop((tex, known));
                    let done = Arc::<Word>::default();
                    b.s.go(0, vec![Order::Run(open)]);
                    b.s.signal(0, &done, 1);
                    for _ in 0..20 {
                        b.s.land();
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    assert!(rx.try_recv().is_err() && !b.s.through(Instant::now()));
                    gate.pass(1);
                    b.until("the copy", || done.now() == 1);
                    let kept = [(); 2].map(|_| rx.recv_timeout(Duration::from_secs(2)).unwrap());
                    assert_eq!(kept, [optimize.then_some(true); 2], "optimize {optimize}, retire {retire}");
                    assert!(b.s.through(Instant::now()));
                    assert_eq!(*lock(&b.s.free[0]), [0]);
                    assert_eq!(b.gpu.complaints(), Vec::<String>::new());
                }
            }

            /// A copy may be retired while what a list kept is on its way out. That list still counts as begun, gets a share, and lets go of that too.
            #[test]
            fn a_copy_retired_while_a_list_lets_go_goes_with_it() {
                let Some(mut b) = bench() else { return };
                Arc::get_mut(&mut b.s).unwrap().signals.optimize = true;
                let (tex, known, _out) = movie(&b);
                let (other, others, _) = movie(&b);
                let late = others.twin(other.id, overlap::RAYS).unwrap().clone();
                drop((other, others));
                let (weak, gone) = (Arc::downgrade(&late), destruction(&late.twin));
                let twin = known.twin(tex.id, overlap::RAYS).unwrap();
                let (tx, rx) = mpsc::channel();
                let lists = TwinLists(Arc::downgrade(&b.s.pairs));
                when_destroyed(&twin.twin, move || {
                    lists.retire(&late);
                    let _ = tx.send(Arc::strong_count(&late));
                });
                let open = b.s.open(false).unwrap();
                overlap::copy(&open.list, &known, &tex, &twin.twin);
                unsafe { open.list.Close() }.unwrap();
                drop((tex, known));
                let done = Arc::<Word>::default();
                b.s.go(0, vec![Order::Run(open)]);
                b.s.signal(0, &done, 1);
                b.until("the copy", || done.now() == 1);
                assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), 2, "the list took its share");
                assert!(weak.upgrade().is_none());
                gone.recv_timeout(Duration::from_secs(2)).unwrap();
                assert!(lock(&b.s.pairs).iter().all(|p| !p.begun && p.twins.is_empty() && p.textures.is_empty()));
                assert_eq!(b.gpu.complaints(), Vec::<String>::new());
            }

            #[test]
            fn an_abandoned_copy_releases_its_owners_before_pair_reuse() {
                let Some(b) = bench() else { return };
                let (tex, known, _out) = movie(&b);
                let twin = known.twin(tex.id, overlap::RAYS).unwrap();
                let gone = [destruction(&tex.resource), destruction(&twin.twin)];
                let open = b.s.open(false).unwrap();
                let number = open.number;
                overlap::copy(&open.list, &known, &tex, &twin.twin);
                unsafe { open.list.Close() }.unwrap();
                drop((tex, known));
                assert!(gone.iter().all(|rx| rx.try_recv().is_err()));
                b.s.forgotten(vec![Order::Run(open)]);
                for rx in gone {
                    rx.recv_timeout(Duration::from_secs(2)).unwrap();
                }
                let next = b.s.open(false).unwrap();
                assert_eq!(next.number, number);
                {
                    let pair = &lock(&b.s.pairs)[number];
                    assert!(pair.twins.is_empty() && pair.textures.is_empty());
                    assert!(pair.twins.capacity() > 0 && pair.textures.capacity() > 0);
                }
                unsafe { next.list.Close() }.unwrap();
                b.s.waste(next);
                assert_eq!(b.gpu.complaints(), Vec::<String>::new());
            }

            #[test]
            fn alone_owns_copies_until_its_compute_fence_even_without_overlap() {
                let Some(b) = bench() else { return };
                for ready in [false, true] {
                    let (tex, known, out) = movie(&b);
                    let twin = known.twin(tex.id, overlap::RAYS).unwrap().clone();
                    // No cache or retired snapshot can mask a missing transfer.
                    drop((tex, known));
                    let gate = Gate::new(&b, &[(ALONE, 1)]);
                    overlap::is_ready(ready);
                    let weak = Arc::downgrade(&twin);
                    let gone = destruction(&twin.twin);
                    let mut open = read(&b, true, &twin.twin, &out);
                    open.touch = Some(Box::new(overlap::Touch { copied: vec![twin], ..Default::default() }));
                    let done = Arc::<Word>::default();
                    b.s.go(0, vec![Order::Alone(open)]);
                    b.s.signal(0, &done, 1);
                    assert_eq!(b.s.at_the_end(), ready);
                    b.s.is_over(&[]);
                    b.s.land();
                    assert!(weak.upgrade().is_some() && gone.try_recv().is_err());
                    gate.pass(1);
                    b.until("the compute landing", || done.now() == 1 && weak.upgrade().is_none());
                    gone.recv_timeout(Duration::from_secs(2)).unwrap();
                    assert_eq!(b.gpu.complaints(), Vec::<String>::new());
                }
            }

            #[test]
            fn sorted_views_keep_the_original_and_copy_past_the_compute_landing() {
                let Some(b) = bench() else { return };
                for restore in [false, true] {
                    let (tex, known, out) = movie(&b);
                    let twin = known.twin(tex.id, overlap::RAYS).unwrap().clone();
                    drop(known);
                    let gate = Gate::new(&b, &[(LAST, 1)]);
                    overlap::is_ready(true);
                    let owners = (Arc::downgrade(&tex), Arc::downgrade(&twin));
                    let gone = [destruction(&tex.resource), destruction(&twin.twin)];
                    let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 1, ..Default::default() };
                    let words = [28, D3D12_SRV_DIMENSION_TEXTURE2D.0 as u32, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, 0, 0, 1, 0, 0, 0, 0];
                    // SAFETY: a private slot and a matching RGBA8 texture.
                    let heap: ID3D12DescriptorHeap = unsafe { b.gpu.device.CreateDescriptorHeap(&desc) }.unwrap();
                    let at = unsafe { heap.GetCPUDescriptorHandleForHeapStart() };
                    unsafe { b.gpu.device.CreateShaderResourceView(&twin.twin, Some(&as_desc(&words)), at) };
                    let mut first = b.s.open(true).unwrap();
                    let compute = first.number;
                    first.touch = Some(Box::new(overlap::Touch { copied: vec![twin.clone()], ..Default::default() }));
                    unsafe { first.list.Close() }.unwrap();
                    let mut open = read(&b, false, if restore { &tex.resource } else { &twin.twin }, &out);
                    let writes = if restore { vec![tex.id] } else { Vec::new() };
                    let instead = vec![overlap::Instead { tex, twin, program: 7, at, words }];
                    open.touch = Some(Box::new(overlap::Touch { instead, writes, ..Default::default() }));
                    let before = b.s.overlaps.shown_anew.load(Relaxed);
                    b.s.go(0, vec![Order::Alone(first), Order::Run(open)]);
                    let done = Arc::<Word>::default();
                    b.s.signal(0, &done, 1);
                    b.s.is_over(&[]);
                    b.until("ALONE before LAST", || !lock(&b.s.pairs)[compute].begun);
                    assert_eq!(done.now(), 0);
                    assert_eq!(b.s.overlaps.shown_anew.load(Relaxed) - before, u64::from(restore));
                    assert!(owners.0.upgrade().is_some() && owners.1.upgrade().is_some());
                    assert!(gone.iter().all(|rx| rx.try_recv().is_err()));
                    gate.pass(1);
                    b.until("the view's list", || done.now() == 1);
                    assert!(owners.0.upgrade().is_none() && owners.1.upgrade().is_none());
                    for rx in gone {
                        rx.recv_timeout(Duration::from_secs(2)).unwrap();
                    }
                    assert_eq!(b.gpu.complaints(), Vec::<String>::new());
                }
            }
        }

        #[test]
        fn graphics_wait_keeps_the_chain_but_a_write_repairs_a_missing_tail() {
            use crate::render::layouts::{Range, Tracker};
            use crate::render::textures::{Shape, Textures, UNORDERED};

            let Some(b) = Bench::new() else { return };
            let textures = Textures::new(&b.gpu.device).unwrap();
            let shape = Shape { dimension: 3, width: 64, height: 64, depth: 1, mips: 1, format: 28, samples: 1, flags: UNORDERED };
            let tex = Arc::new(textures.make(shape).unwrap());
            let gate = AtomicU64::new(0);
            let published = AtomicU64::new(0);
            let address = gate.as_ptr() as u64;
            b.s.told(address, 0);
            let mut tracker = Tracker::recording(false);
            let make = |name, behind, t: &mut Tracker| {
                let mut o = b.s.open(false).unwrap();
                o.name = name;
                o.behind = behind;
                t.enter(true);
                t.state(&tex, Range::whole(&tex), true, true);
                t.emit_said(&o.list);
                assert!(t.can_wait());
                // SAFETY: separate live default buffers. Use real work
                // on each side of the queue wait, in two different executions.
                unsafe {
                    let at = b.places[name as usize].GetGPUVirtualAddress();
                    o.list.WriteBufferImmediate(1, &D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: at, Value: name as u32 }, None);
                    o.list.Close().unwrap();
                }
                t.carry();
                o.leads = Some(t.split());
                Order::Run(o)
            };
            b.s.go(0, vec![make(1, 0, &mut tracker), Order::Wait { address, value: 1 }]);
            assert_eq!(lock(&b.s.cards[0].going).led.as_ref().unwrap().0, 1);
            b.s.go(0, vec![make(2, 1, &mut tracker), Order::Write { address: published.as_ptr() as u64, value: 1 }]);
            assert!(lock(&b.s.cards[0].going).led.is_none());
            assert_eq!(b.s.counts.ran[0].load(Relaxed), 3);
            assert_eq!(b.s.counts.torn.load(Relaxed), 0);
            let done = Arc::<Word>::default();
            b.s.signal(0, &done, 1);
            b.s.land();
            let before = done.now();
            b.s.told(address, 1);
            b.until("the graphics wait", || done.now() == 1);
            assert_eq!(before, 0);
            assert_eq!(&b.has(3)[1..], &[1, 2]);
            // The signal must publish COMMON to a different queue.
            let mut next = Tracker::recording(true);
            let async_list = b.s.open(true).unwrap();
            next.enter(false);
            next.state(&tex, Range::whole(&tex), true, true);
            next.emit_said(&async_list.list);
            // SAFETY: matching live buffer and command list, ordered after the signal.
            unsafe {
                async_list.list.WriteBufferImmediate(1, &D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: b.places[0].GetGPUVirtualAddress(), Value: 3 }, None);
                next.leave();
                next.emit_said(&async_list.list);
                async_list.list.Close().unwrap();
            }
            b.s.go(1, vec![Order::Wait { address: published.as_ptr() as u64, value: 1 }, Order::Run(async_list)]);
            b.s.signal(1, &done, 2);
            b.until("the compute wait", || done.now() == 2);
            assert_eq!(b.has(3), [3, 1, 2]);
            assert_eq!(b.gpu.complaints(), Vec::<String>::new());
        }
    }
}

#[test]
fn empty_compute_batches_share_only_an_outstanding_uninterrupted_signal() {
    let Some(gpu) = testgpu::Gpu::get() else { return };
    for optimize in [false, true] {
        let mut s = Submission::new(&gpu.device, gpu.queue.clone(), Mapper::new(&gpu.device).unwrap()).unwrap();
        s.signals.optimize = optimize;
        let gate = AtomicU64::new(0);
        let address = gate.as_ptr() as u64;
        let words: [Arc<Word>; 4] = Default::default();
        s.told(address, 0);
        s.go(1, vec![Order::Wait { address, value: 1 }]);
        s.signal(1, &words[0], 1);
        s.signal(1, &words[1], 2);
        s.go(1, vec![Order::Wait { address, value: 2 }]);
        s.signal(1, &words[2], 3);
        assert_eq!(s.counts.signals.load(Relaxed), if optimize { 2 } else { 3 });
        assert_eq!(s.counts.shared_signals.load(Relaxed), u64::from(optimize));
        s.land();
        assert_eq!(words.each_ref().map(|w| w.now()), [0; 4]);
        let until = |i: usize| {
            let start = Instant::now();
            while words[i].now() == 0 {
                s.land();
                assert!(start.elapsed() < Duration::from_secs(5));
                std::thread::yield_now();
            }
        };
        s.told(address, 1);
        until(1);
        assert_eq!(words.each_ref().map(|w| w.now()), [1, 2, 0, 0]);
        s.told(address, 2);
        until(2);
        // Once the previous landing has been consumed there must be a new wake.
        s.signal(1, &words[3], 4);
        until(3);
        assert_eq!(words.each_ref().map(|w| w.now()), [1, 2, 3, 4]);
        assert_eq!(s.counts.signals.load(Relaxed), if optimize { 3 } else { 4 });
    }
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

#[test]
fn early_and_final_word_waiters_and_events_are_independent() {
    use windows::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};

    let word = Arc::<Word>::default();
    // SAFETY: the test owns this event and joins every waiter before it goes.
    let event = Event(unsafe { CreateEventW(None, true, false, None) }.unwrap());
    word.tell(7, event.0.0 as usize);
    let (tx, rx) = std::sync::mpsc::channel();
    let waiters = [false, true, false, true].map(|early| {
        let (word, tx) = (word.clone(), tx.clone());
        std::thread::spawn(move || {
            if early { word.wait_soon(7) } else { word.wait(7) }
            tx.send(early).unwrap();
        })
    });
    let timeout = Duration::from_secs(5);
    let start = Instant::now();
    while *SUBMIT_OPT2 && lock(&word.listeners).sleepers != [2, 2] && start.elapsed() < timeout {
        std::thread::yield_now();
    }
    let registered = lock(&word.listeners).sleepers;
    word.soon(7);
    let early = [(); 2].map(|_| rx.recv_timeout(timeout));
    // SAFETY: a nonblocking query of our own event.
    let before = unsafe { WaitForSingleObject(event.0, 0) };
    word.reached(7);
    for waiter in waiters {
        waiter.join().unwrap();
    }
    assert_eq!(registered, if *SUBMIT_OPT2 { [2, 2] } else { [0, 0] });
    assert_eq!(early, [Ok(true); 2]);
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), [false, false]);
    assert_eq!(before, WAIT_TIMEOUT);
    assert_eq!(unsafe { WaitForSingleObject(event.0, 0) }, WAIT_OBJECT_0);
    assert_eq!(lock(&word.listeners).sleepers, [0, 0]);
}

#[test]
fn completed_waits_keep_list_boundaries_and_a_rewound_fence_blocks_again() {
    let Some(gpu) = testgpu::Gpu::get() else { return };
    for opt2 in [false, true] {
        let mut s = Submission::new(&gpu.device, gpu.queue.clone(), Mapper::new(&gpu.device).unwrap()).unwrap();
        s.signals.opt2 = opt2;
        let gate = AtomicU64::new(0);
        let address = gate.as_ptr() as u64;
        let run = || {
            let open = s.open(false).unwrap();
            // SAFETY: a fresh list of this queue, with no commands.
            unsafe { open.list.Close() }.unwrap();
            Order::Run(open)
        };
        let done = Arc::<Word>::default();
        s.told(address, 5);
        s.go(0, vec![run(), Order::Wait { address, value: 5 }, run()]);
        s.signal(0, &done, 1);
        let until = |value| {
            let start = Instant::now();
            while done.now() < value {
                s.land();
                assert!(start.elapsed() < Duration::from_secs(5));
                std::thread::yield_now();
            }
        };
        until(1);
        assert_eq!(s.counts.calls[0].load(Relaxed), 2);
        assert_eq!(s.signals.completed_waits.load(Relaxed), u64::from(opt2));
        s.told(address, 1);
        s.go(0, vec![Order::Wait { address, value: 3 }]);
        s.signal(0, &done, 2);
        std::thread::sleep(Duration::from_millis(10));
        s.land();
        let before = done.now();
        s.told(address, 3);
        until(2);
        assert_eq!(before, 1);
        assert_eq!(s.signals.fell.load(Relaxed), 1);
        assert_eq!(s.signals.completed_waits.load(Relaxed), u64::from(opt2));
    }
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

#[test]
fn a_pending_rewind_keeps_waits_even_while_the_completed_value_is_high() {
    let Some(gpu) = testgpu::Gpu::get() else { return };
    // SAFETY: a separate fence to hold the queue before the rewind.
    let gate: ID3D12Fence = unsafe { gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap();
    let mut signals = Signals::new(&gpu.device, gate.clone()).unwrap();
    signals.opt2 = true;
    let word = AtomicU64::new(5);
    let address = word.as_ptr() as u64;
    signals.write(&gpu.queue, address, 5, 0);
    gpu.run(|_| {});
    signals.look(None);
    signals.wait(&gpu.queue, None, address, 5, None);
    assert_eq!(signals.completed_waits.load(Relaxed), 1);
    // SAFETY: both fences live until the queue has drained.
    unsafe { gpu.queue.Wait(&gate, 1) }.unwrap();
    signals.write(&gpu.queue, address, 1, 0);
    // The queue had previously ordered 5. A pending rewind invalidates that
    // proof just as it invalidates the completed value.
    let mut g = Going { ordered: Some((address, 5)), ..Default::default() };
    let needed = signals.wait(&gpu.queue, None, address, 1, Some(&mut g));
    unsafe { gate.Signal(1) }.unwrap();
    gpu.run(|_| {});
    signals.look(None);
    assert!(needed);
    assert_eq!(signals.ordered_waits.load(Relaxed), 0);
    assert_eq!(word.load(Acquire), 1);
    assert_eq!(signals.completed_waits.load(Relaxed), 1);
    assert_eq!(signals.fell.load(Relaxed), 1);
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

#[test]
fn both_queues_wait_for_the_same_known_writer() {
    let Some(gpu) = testgpu::Gpu::get() else { return };
    // SAFETY: plain creations on the test device.
    let other: ID3D12CommandQueue = unsafe { gpu.device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()) }.unwrap();
    let fence = || -> ID3D12Fence {
        // SAFETY: as above.
        unsafe { gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap()
    };
    for optimize in [false, true] {
        let mut signals = Signals::new(&gpu.device, fence()).unwrap();
        signals.optimize = optimize;
        let word = AtomicU64::new(1);
        let address = word.as_ptr() as u64;
        signals.told(address, 1);
        let done = [fence(), fence()];
        signals.wait(&gpu.queue, Some(&other), address, 2, None);
        for (queue, end) in [&gpu.queue, &other].into_iter().zip(&done) {
            // SAFETY: both fences stay live until the queues pass their waits.
            unsafe { queue.Signal(end, 1) }.unwrap();
        }
        // SAFETY: plain queries.
        let reached = || done.each_ref().map(|f| unsafe { f.GetCompletedValue() });
        std::thread::sleep(Duration::from_millis(10));
        let before = reached();
        signals.told(address, 2);
        let start = Instant::now();
        while reached() != [1, 1] {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
        assert_eq!(before, [0, 0]);
        assert_eq!(signals.waits.load(Relaxed), 2);
        assert!(!signals.any_late());
    }
}

#[test]
fn words_that_share_a_place_are_all_found_without_the_lock() {
    let Some(gpu) = testgpu::Gpu::get() else { return };
    for optimize in [false, true] {
        // SAFETY: a plain creation on the test device.
        let last = unsafe { gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap();
        let mut signals = Signals::new(&gpu.device, last).unwrap();
        (signals.optimize, signals.opt2) = (optimize, true);
        // Every one of these begins at the same place, the last of the table: more of them than are looked at.
        let inverse = (0..6).fold(1u64, |x, _| x.wrapping_mul(2u64.wrapping_sub(0x9e37_79b9_7f4a_7c15u64.wrapping_mul(x))));
        let words: Vec<u64> = (1..=PROBES as u64 + 2).map(|i| (63 << 58 | i).wrapping_mul(inverse)).collect();
        for (i, &address) in words.iter().enumerate() {
            assert!(signals.known(address).is_none());
            signals.told(address, i as u64 + 1);
            signals.told(address, i as u64 + 2);
        }
        let found = words.iter().filter(|&&a| signals.known(a).is_some()).count();
        assert_eq!(found, if optimize { PROBES } else { 1 });
        for (i, &address) in words.iter().enumerate() {
            let (timeline, followed) = signals.fence(address, None).unwrap();
            assert!(followed && Arc::ptr_eq(&timeline, &lock(&signals.all)[&address].timeline), "word {i} has another's fence");
            // SAFETY: a plain query.
            assert_eq!(unsafe { timeline.fence.GetCompletedValue() }, i as u64 + 2);
        }
        assert_eq!(lock(&signals.all).len(), words.len());
        assert_eq!(signals.fell.load(Relaxed), 0);
    }
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

#[test]
fn memory_follows_in_order_and_what_is_not_through_stays() {
    let Some(gpu) = testgpu::Gpu::get() else { return };
    for optimize in [false, true] {
        // SAFETY: plain creations on the test device.
        let last: ID3D12Fence = unsafe { gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap();
        let mut signals = Signals::new(&gpu.device, last.clone()).unwrap();
        signals.optimize = optimize;
        let words: [AtomicU64; 4] = Default::default();
        let at = words.each_ref().map(|w| w.as_ptr() as u64);
        let has = || words.each_ref().map(|w| w.load(Acquire));
        // Twice the same; one whose end is not over; and one the processor writes without a word.
        signals.write(&gpu.queue, at[0], 3, 0);
        signals.write(&gpu.queue, at[1], 5, 1);
        signals.write(&gpu.queue, at[0], 7, 0);
        signals.write(&gpu.queue, 8, 1, 0);
        // SAFETY: a queue of the same device, which this holds up until its word is told of.
        let other: ID3D12CommandQueue = unsafe { gpu.device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()) }.unwrap();
        signals.wait(&other, None, at[2], 2, None);
        gpu.run(|_| {});
        signals.look(None);
        assert_eq!(has(), [7, 0, 0, 0]);
        assert_eq!(signals.gone.load(Relaxed), 1, "there is no memory at 8");
        assert!(signals.any_late() && lock(&signals.through).is_empty());
        assert_eq!(lock(&signals.late).iter().map(|l| l.address).collect::<Vec<_>>(), [at[1], at[2]]);
        words[2].store(2, Release);
        // SAFETY: ours.
        unsafe { last.Signal(1) }.unwrap();
        signals.look(None);
        assert_eq!(has(), [7, 5, 2, 0]);
        assert!(!signals.any_late() && lock(&signals.late).is_empty());
        // SAFETY: the other queue goes on, and is through before it goes.
        let done: ID3D12Fence = unsafe { gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap();
        unsafe {
            other.Signal(&done, 1).unwrap();
            done.SetEventOnCompletion(1, HANDLE::default()).unwrap();
        }
        // The next ones need no new memory.
        let room = lock(&signals.through).capacity();
        signals.write(&gpu.queue, at[3], 9, 0);
        gpu.run(|_| {});
        signals.look(None);
        assert_eq!((has(), lock(&signals.through).capacity()), ([7, 5, 2, 9], room));
    }
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// Whoever hears of a batch finds the words it wrote in memory, also while others write and two threads look.
#[test]
fn a_batch_is_never_told_of_before_its_words() {
    const ROUNDS: u64 = 300;
    let Some(gpu) = testgpu::Gpu::get() else { return };
    for optimize in [false, true] {
        let mut s = Submission::new(&gpu.device, gpu.queue.clone(), Mapper::new(&gpu.device).unwrap()).unwrap();
        s.signals.optimize = optimize;
        let words: [[AtomicU64; 4]; 3] = Default::default();
        let done: [Arc<Word>; 3] = Default::default();
        let over = AtomicU32::new(0);
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| while over.load(Acquire) < 3 {
                    s.land();
                });
            }
            for which in 0..3 {
                let (s, words, done, over) = (&s, &words[which], &done[which], &over);
                scope.spawn(move || {
                    let began = Instant::now();
                    let mut wrong = 0;
                    for n in 1..=ROUNDS {
                        let open = s.open(which != 0).unwrap();
                        // SAFETY: a fresh list of ours, with no commands.
                        unsafe { open.list.Close() }.unwrap();
                        let writes = words.iter().map(|w| Order::Write { address: w.as_ptr() as u64, value: n });
                        s.go(which, std::iter::once(Order::Run(open)).chain(writes).collect());
                        s.signal(which, done, n);
                        while done.now() < n && began.elapsed() < Duration::from_secs(60) {
                            std::hint::spin_loop();
                        }
                        wrong += words.iter().filter(|w| w.load(Acquire) != n).count();
                    }
                    over.fetch_add(1, Release);
                    assert_eq!((wrong, done.now()), (0, ROUNDS));
                });
            }
        });
        assert!(!s.signals.any_late());
        assert!(lock(&s.pairs).iter().all(|p| !p.begun), "a list was forgotten");
        assert_eq!([0, 1, 2].map(|q| (s.counts.ran[q].load(Relaxed), s.counts.calls[q].load(Relaxed))), [(ROUNDS, ROUNDS); 3]);
        assert_ne!(s.counts.longest.load(Relaxed), 0);
    }
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

#[test]
fn a_lists_memory_is_kept_or_goes_after_so_many_uses() {
    assert!([1, 1000, u32::MAX].iter().all(|&used| !is_old(used, 0)), "0 keeps it");
    assert_eq!((1..=5).map(|used| is_old(used, 4)).collect::<Vec<_>>(), [false, false, false, true, true]);
    assert_eq!([(None, true), (None, false), (Some("0"), true), (Some(" 1000 "), false), (Some("x"), true)].map(|(asked, wine)| uses_of(asked, wine)), [100, 0, 0, 1000, 100]);
}
