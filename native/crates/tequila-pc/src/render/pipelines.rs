//! The engine's pipelines as pipelines of the card.
//!
//! [`Pipelines::get`] answers at once: what to set for a draw (the plan, the root signature) follows from the programs' binding data and
//! takes microseconds. The driver's own compile takes milliseconds to seconds, so the pipeline state comes later, from a thread of ours;
//! the recorder asks [`Made::state`] and leaves the draw out, or waits, while there is none. What a draw wants is made before what is only
//! made ahead ([`Pipelines::prepare`]), also when it was asked for ahead first.
//!
//! The driver has a third of a megabyte and more for each state, so not all that was ever drawn with can stay: when there are too many
//! ([`KEPT`]), those nobody wanted for longest go ([`Pipelines::turn`]). The [`Made`] stays, and its state is made again when a draw wants it.
//!
//! The same description gives the same [`Made`], and pipelines with equal root signatures or plans share one object of each: a recorder
//! that compares pointers knows what it need not set again.
//!
//! What differs from the engine's description, and why:
//!
//! * A **quad** pipeline draws a part of each four pixels, which the engine says with a sample mask where one sample is a pixel. Here every
//!   sample is a pixel's only one, so the mask is all ones and the pixel program leaves the pixels out itself: the pack's form for that,
//!   or [`QUAD_MASK_SHADER`] where the pipeline has no pixel program.
//! * A **rectangle** list is three corners a rectangle, which D3D12 has no topology for ([`Rectangles`]).
//! * **Joined pairs** of a mesh and a pixel program ([`super::joined`]), and formats the card does not have ([`super::formats`]).
//! * **Blending into whole numbers** ([`blend`]).
//! * The **depth bias** of shadows, which the list sets where the card can ([`super::list_bias`]): what differs in that alone is one [`Made`].
//!
//! What the driver's compiler made of a pipeline is kept on disk ([`super::compiled`]) and given back to it the next time.
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, OpenThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_BELOW_NORMAL, THREAD_QUERY_INFORMATION,
    THREAD_SET_INFORMATION,
};
use windows::core::{Interface, PCSTR};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;

use super::bindings::Bindings;
use super::broken::Broken;
use super::compiled::{self, Compiled, NAMELESS, Name};
use super::desc::{Graphics, Input, Pipeline, Stage, TOPOLOGY_QUADS, TOPOLOGY_RECTANGLES};
use super::finished::Finished;
use super::formats::{Formats, depth_bias, plain};
use super::pack::{Code, Pack};
use super::plan::{Plan, Source};
use super::prepare::Access;
use super::slow::{self, On};
use super::{joined, list_bias, meshtrim, rectangles, rootsig, sampler_places, values};

/// shaders/quad_mask.hlsl, as its header says how.
pub const QUAD_MASK_SHADER: &[u8] = include_bytes!("../../shaders/quad_mask.dxil");

/// What [`QUAD_MASK_SHADER`] reads: the mask and a nought.
static QUAD_MASK_BINDINGS: LazyLock<Bindings> = LazyLock::new(|| Bindings {
    stage: Stage::Pixel,
    words: vec![(0, Source::QuadMask), (1, Source::Zero)],
    static_samplers: Vec::new(),
    root_cbvs: Vec::new(),
    root_srvs: Vec::new(),
    root_uavs: Vec::new(),
    system: false,
    reno4: false,
    cbvs: Vec::new(),
    raw_srvs: Vec::new(),
    structures: Vec::new(),
    srvs: Vec::new(),
    bundle: 0,
    uavs: Vec::new(),
    samplers: Vec::new(),
    halves: Vec::new(),
    slot_entries: Vec::new(),
});

/// How a pipeline draws a list of rectangles (three corners each, the fourth follows from them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rectangles {
    /// It draws none.
    No,
    /// A geometry stage makes two triangles of each: draw the engine's vertices as a triangle list.
    GeometryStage,
    /// The vertex program works out six corners from the vertex number: draw twice the engine's vertices as a triangle list. No program of
    /// the pack does so today: it has the engine's own form of all of them, the five known as written over to expand included.
    Itself,
}

impl Rectangles {
    fn stage(self, first: &[u8], pair: Option<&Resolved>) -> Result<Option<&'static [u8]>, String> {
        if self != Self::GeometryStage {
            return Ok(None);
        }
        // Topology belongs to the description, but the geometry shader depends only on
        // the vertex bytecode. Never apply the cached stage to a different input.
        if let Some(pair) = pair && std::ptr::eq(first, &*pair.first) {
            return pair.rect_stage.get_or_init(|| {
                #[cfg(test)]
                pair.stage_calls.fetch_add(1, Ordering::Relaxed);
                rectangles::stage(first)
            }).clone().map(Some);
        }
        rectangles::stage(first).map(Some)
    }
}

/// A pipeline: what to set for it, and its state as soon as that is made.
pub struct Made {
    /// What to set. Equal ones of one root signature are one object.
    pub plan: Arc<Plan>,
    /// None only where [`Self::failed`] says why. Equal ones are one object. Every one opens both descriptor heaps to the programs, so a
    /// list has to have both set (`SetDescriptorHeaps`) before it sets a signature.
    pub signature: Option<ID3D12RootSignature>,
    pub rectangles: Rectangles,
    /// Its groups do two of the engine's each, if they are told to ([`super::parts::paired`]).
    pub(super) paired: bool,
    /// It has no depth bias of its own: the list has to be told one whenever it is set ([`list_bias`]).
    pub(super) listed: bool,
    /// It is to have a second state, with the program of ours in the place of the pack's that is marked for RenoDX ([`Self::plain_state`]).
    pub(super) plain: bool,
    /// The state, in a box of its own. Null: there is none (yet, or any more).
    state: AtomicPtr<State>,
    /// Why there is none and never will be.
    failed: OnceLock<String>,
    /// For [`Self::wait`]: whether there is the one or the other. Whoever takes the state away holds this meanwhile.
    done: Mutex<bool>,
    told: Condvar,
    /// How urgently it was asked for: [`NOT_ASKED`], [`AHEAD`] or [`NOW`]; [`BEGUN`] from the time on that a thread makes it.
    asked: AtomicU8,
    /// What its state is made of. None: there will be none.
    recipe: Option<Recipe>,
    /// By what its description says ([`super::ahead::name_of`]).
    name: Name,
    /// The same for whoever writes down what was drawn with. Another one only where several of the engine's share this: then that of the first.
    said: Name,
    /// The last turn ([`Pipelines::turn`]) in which a draw wanted it. 0: none did.
    last: AtomicU32,
    /// Since when a thread makes it, by [`clock`]. 0: none does.
    since: AtomicU64,
}

/// What the driver is at for longer than this no draw waits for any more: every frame would, for as long as draws wait.
const STUCK: Duration = Duration::from_secs(30);

/// Milliseconds, and never few.
fn clock() -> u64 {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    BEGAN.get_or_init(Instant::now).elapsed().as_millis() as u64 + 3_600_000
}

/// A pipeline state, and whether some list had it set before ([`Made::set`]).
struct State {
    state: ID3D12PipelineState,
    used: OnceLock<()>,
    /// The second state ([`Made::plain_state`]), and whether some list had it set before. It stays and goes with the first.
    plain: Option<(ID3D12PipelineState, OnceLock<()>)>,
    born: Instant,
    /// How often lists had it set, while somebody wants to know ([`slow::begins`]).
    sets: AtomicU32,
    #[cfg(test)]
    released: Option<tests::Released>,
}

/// So many threads make things ahead while somebody plays.
// Ememas07/tequila (GPL-3.0-or-later). LARP_IN_PLAY_WORKERS still overrides this cap.
const AHEAD_BESIDE: usize = 2;

fn worker_priority(ahead: bool) -> windows::Win32::System::Threading::THREAD_PRIORITY {
    if ahead { THREAD_PRIORITY_BELOW_NORMAL } else { THREAD_PRIORITY_ABOVE_NORMAL }
}

/// How many threads the player wants to make pipelines, on a processor of so many (`LARP_PIPELINE_WORKERS`, or by its older names: low, medium, high,
/// max or a number to 32). From Tequila's `crates/larp-gpu/src/pipeline/make.rs` (GPL-3.0-or-later).
pub(super) fn threads_asked(processors: usize) -> Option<usize> {
    let names = ["LARP_PIPELINE_WORKERS", "LARP_PRELOAD_THREADS", "LARP_PRELOAD_CPU"];
    threads_by(&names.iter().find_map(|name| std::env::var(name).ok())?, processors)
}

fn threads_by(value: &str, processors: usize) -> Option<usize> {
    match value.trim().to_ascii_lowercase().as_str() {
        "low" => Some((processors / 4).max(1)),
        "medium" | "med" => Some((processors / 2).max(2)),
        "high" => Some((processors * 3 / 4).clamp(2, 24)),
        "max" | "full" => Some(processors.clamp(2, 32)),
        n => n.parse().ok().map(|n: usize| n.clamp(1, 32)),
    }
}

/// How many of those threads make things ahead, while somebody plays and else. One is always left for what a draw waits for.
/// `LARP_IN_PLAY_WORKERS` or `LARP_IN_WORLD_PIPELINE_WORKERS`: so many while somebody plays.
fn most_ahead(threads: usize, asked: Option<usize>, pace: bool) -> [usize; 2] {
    if pace && threads != 0 {
        let available = threads.saturating_sub(1).max(1);
        return [asked.unwrap_or(1).min(available), available];
    }
    match threads {
        0..=2 => [asked.unwrap_or(usize::MAX), usize::MAX],
        _ => [asked.unwrap_or((threads - 2).min(AHEAD_BESIDE)).min(threads - 1), threads - 1],
    }
}

pub(super) fn ahead_asked() -> Option<usize> {
    let of = |name| std::env::var(name).ok()?.trim().parse::<usize>().ok().filter(|&n| n != 0);
    of("LARP_IN_PLAY_WORKERS").or_else(|| of("LARP_IN_WORLD_PIPELINE_WORKERS"))
}

/// During loading, leave a worker for draws and two logical processors for the rest of startup.
/// The pool can be larger than the processor count on small PCs. Taper off the last few batches.
fn loading_limit([play, hurry]: [usize; 2], processors: usize, pending: usize, loading: bool) -> usize {
    if !loading || hurry == usize::MAX {
        return play;
    }
    play.max(hurry.min(processors.saturating_sub(2)).min(pending.div_ceil(8)))
}

/// Match prepare's #56 reserves. Charge the whole pool in use, including a slot for an urgent draw.
/// Machines in the smallest retention tier (including 8 and 16 GiB) never gain extra workers.
fn load_slots(total: u64, commit: u64, ram: u64, play: usize) -> usize {
    const PER_WORKER: u64 = 512 << 20;
    if commit < 1 << 30 || ram < PER_WORKER {
        return 0;
    }
    let room = commit.saturating_sub(3 << 30).min(ram.saturating_sub(2 << 30));
    let slots = (room / PER_WORKER).saturating_sub(1).max(1) as usize;
    if kept_with(total) == KEPT { slots.min(play).min(AHEAD_BESIDE) } else { slots }
}

fn free_slots(play: usize) -> Option<usize> {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: a writable structure with its length set.
    (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then(|| load_slots(m.ullTotalPhys, m.ullAvailPageFile, m.ullAvailPhys, play))
}

#[derive(Default)]
struct LoadBudget {
    sampled: Option<Instant>,
    checking: bool,
    recovering: Option<Instant>,
    slots: usize,
}

impl LoadBudget {
    const INTERVAL: Duration = Duration::from_millis(100);

    fn update(&mut self, now: Instant, slots: Option<usize>) {
        // A failed query cannot release a pause. Cut back immediately and restore one slot per healthy half second.
        let slots = slots.unwrap_or_else(|| if self.sampled.is_none() { 1 } else { self.slots.min(1) });
        if self.sampled.is_none() || slots <= self.slots {
            self.slots = slots;
            self.recovering = None;
        } else if now.duration_since(*self.recovering.get_or_insert(now)) >= Duration::from_millis(500) {
            self.slots += 1;
            self.recovering = None;
        }
        self.sampled = Some(now);
        self.checking = false;
    }
}

const NOT_ASKED: u8 = 0;
const AHEAD: u8 = 1;
const NOW: u8 = 2;
const BEGUN: u8 = 3;

/// So many states stay at the most, but for those wanted lately. (In the game the driver has 0.3 MB for each. A long trip through all of the map's
/// kinds of places draws with some 4,500, one place with 1,500.)
pub(crate) const KEPT: usize = 4096;
/// No state is taken away, however many there are ([`all_stay`]).
static ALL_STAY: AtomicBool = AtomicBool::new(false);

/// `LARP_KEEP_GRAPHICS_PIPELINES=1`: keep all warmed graphics pipelines resident (never evict them mid-session),
/// trading RAM for fewer cutscene and travel re-compile stalls on high-RAM PCs (64 GB+ recommended; off by default).
pub(super) fn keep_graphics_asked() -> bool {
    std::env::var("LARP_KEEP_GRAPHICS_PIPELINES")
        .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

/// Whether states nobody wants any more stay. Counts at once; one that went is made again when it is wanted.
pub(crate) fn all_stay(on: bool) {
    ALL_STAY.store(on, Ordering::Relaxed);
}

/// Whoever waits for a pipeline this long sees it.
const LONG: Duration = Duration::from_millis(20);
/// How many of those are told of.
const TOLD: u64 = 64;

/// How many states stay on a PC with so many bytes of memory. What is there already nobody waits for: made during play one takes 2 ms, but now and then
/// 90, when Windows is putting its file of them in order ([`super::finished`]).
pub(crate) fn kept_with(memory: u64) -> usize {
    match memory >> 30 {
        0..20 => KEPT,
        20..44 => 2 * KEPT,
        _ => 4 * KEPT,
    }
}

/// This PC's memory in bytes; 0: Windows does not say.
pub(super) fn memory_here() -> u64 {
    // SAFETY: a plain question; the structure says how large it is.
    unsafe {
        let mut all: MEMORYSTATUSEX = std::mem::zeroed();
        all.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut all) == 0 { 0 } else { all.ullTotalPhys }
    }
}

/// As many as stay on this one.
pub(crate) fn kept_here() -> usize {
    kept_with(memory_here())
}
/// Minimum total physical RAM for expanding startup pipeline preload beyond `KEPT`.
pub(super) const PRELOAD_MIN_RAM: u64 = 12 << 30;

/// `most` may stay by [`kept_with`]; from [`PRELOAD_MIN_RAM`] to 20 GiB at most twice [`KEPT`] (8,192, so 6,144 preloaded),
/// and from 20 GiB on three times [`KEPT`] so that compute programs and frequent draws fit. One that nobody has drawn with
/// yet takes about 0.1 MB (`preload.rs`). How many come depends on what is free then ([`super::programs::Programs::ahead`]),
/// and with little left they go again ([`Pipelines::turn`]).
pub(super) fn roomier(most: usize, memory: u64) -> usize {
    if most < KEPT || memory < PRELOAD_MIN_RAM {
        most
    } else if memory >> 30 < 20 {
        most.max(2 * KEPT)
    } else {
        most.max(3 * KEPT)
    }
}

/// Bytes of the PC's memory that are free now. (0: Windows does not say.)
pub(super) fn memory_free() -> u64 {
    // SAFETY: a plain question; the structure says how large it is.
    unsafe {
        let mut all: MEMORYSTATUSEX = std::mem::zeroed();
        all.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut all) == 0 { 0 } else { all.ullAvailPhys }
    }
}

/// With less than this free no more are made ahead than [`KEPT`] has room for; and with less than half of it, those nobody ever wanted go down to that.
pub(super) const ROOMY: u64 = 2 << 30;

/// So many turns a state stays at least after a draw wanted it.
pub(crate) const STAYS: u32 = 60;

/// How memory was ([`Pipelines::turn`]). While it is short no state goes on a PC with more than 20 GB: the driver does not give the memory of one back to
/// Windows, and each that is wanted later comes from disk while a frame waits for it. (On a PC with 32 GB and other programs beside the game 6,924 of them
/// went in one evening, and draws waited 5.4 seconds for those that were wanted again.) What does give memory back is to let go of the files the driver has
/// mapped ([`crate::system::trim::pressed`]).
#[derive(Default)]
struct Shortage {
    /// Less than [`ROOMY`] is free, and the files went back for that.
    low: bool,
    /// For the log: how often it began, and the least that was free.
    times: u32,
    least: Option<u64>,
}

impl Shortage {
    /// With so much free (0: nobody knows): whether a shortage begins.
    fn look(&mut self, free: u64) -> bool {
        if free != 0 {
            self.least = Some(self.least.map_or(free, |least| least.min(free)));
        }
        let begins = !self.low && (1..ROOMY).contains(&free);
        self.low = begins || (self.low && free < ROOMY + (512 << 20));
        self.times += u32::from(begins);
        begins
    }
}

/// `LARP_PC_SHORTAGE=0`: as before, all but [`KEPT`] of what nobody drew with goes as soon as less than half of [`ROOMY`] is free.
fn all_stay_short() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_SHORTAGE") && kept_with(memory_here()) > KEPT)
}

/// `LARP_PC_KEEP_COMPUTE=0`: compute pipelines go like any other while memory is short, as before ([`Pipelines::compute_stays`]).
pub(super) fn compute_stays_asked() -> bool {
    super::dlss_inputs::says("LARP_PC_KEEP_COMPUTE")
}

/// `LARP_PC_SDR_NATIVE_BILATERAL=0`: no pipeline has a second state with the program of ours ([`Made::plain_state`]): the pack's own runs whatever the
/// picture is, as before.
fn plain_asked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_SDR_NATIVE_BILATERAL"))
}

/// The program of ours that a second state of a pipeline is made with ([`Pack::plain`]), and the name that state is kept under: `base` is the
/// pipeline's name before its programs are marked in it. None: it has one state, like nearly all. (Apart from a recipe, because the fast
/// preparation asks before it has one: [`Scan::check`].)
fn plain_for(programs: &Programs, pack: &Pack, base: Name, rectangles: Rectangles) -> Option<(Name, Code)> {
    let of = &programs.first;
    if !programs.usual || !matches!(programs.pixel, Pixel::None) || !plain_asked() {
        return None;
    }
    let code = pack.plain(of.hash, of.stage)?;
    Some((Recipe::variant_of(base, rectangles, &code, None, programs.trims(&code, None), None).0, code))
}

/// One switch for the recorder's program cache and re-requests of known PSOs.
pub(super) fn cache_opt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_PSO_CACHE_OPT"))
}

impl Made {
    /// The pipeline state, once it is made. It stays for [`STAYS`] turns after a draw wanted it ([`Pipelines::want`]).
    pub fn state(&self) -> Option<&ID3D12PipelineState> {
        Some(&self.there()?.state)
    }

    fn there(&self) -> Option<&State> {
        // SAFETY: a box of [`Self::finish`]'s, or null. Who takes it away lets nobody have it who may still use it ([`Pipelines::turn`]).
        unsafe { self.state.load(Ordering::SeqCst).as_ref() }
    }

    /// Sets the pipeline state in `list`. False: there is none (yet).
    ///
    /// Lists recorded side by side should set it this way, and begin without one (`Reset` with none): the first of them goes alone. Two
    /// threads that set the same new state at the same moment have brought NVIDIA's driver down; it seems to finish a state when it is
    /// first set, and not to guard that.
    pub fn set(&self, list: &ID3D12GraphicsCommandList) -> bool {
        self.set_of(list, false)
    }

    /// The state with the program of ours where the pack's own is marked for RenoDX ([`super::pack::Pack::plain`]): what the recorder sets while the
    /// picture is not RenoDX's. It has the same root signature and the same plan. None: this pipeline has none, or it could not be made.
    pub(super) fn plain_state(&self) -> Option<&ID3D12PipelineState> {
        self.there()?.plain.as_ref().map(|(state, _)| state)
    }

    /// [`Self::set`] with [`Self::plain_state`]; with the other where there is none.
    pub(super) fn set_plain(&self, list: &ID3D12GraphicsCommandList) -> bool {
        self.set_of(list, true)
    }

    fn set_of(&self, list: &ID3D12GraphicsCommandList, plain: bool) -> bool {
        let Some(there) = self.there() else { return false };
        let (state, used) = match &there.plain {
            Some((state, used)) if plain => (state, used),
            _ => (&there.state, &there.used),
        };
        let sets = &there.sets;
        let began = slow::begins();
        // SAFETY: a live list. (It does not hold on to the state: that stays until the card is through with every list that may have it.)
        let set = || unsafe { list.SetPipelineState(state) };
        let mut first = false;
        used.get_or_init(|| {
            first = true;
            set();
        });
        if !first {
            set();
        }
        if began.is_some() {
            slow::is_over(began, || format!("to set {}", self.past()));
            sets.fetch_add(1, Ordering::Relaxed);
        }
        true
    }

    /// The programs, and what became of the state so far.
    pub(super) fn past(&self) -> String {
        let programs = self.recipe.as_ref().map(|r| r.programs.to_string()).unwrap_or_default();
        match self.there() {
            Some(s) => format!("{programs}, made {:.1} s ago and set {} times since", s.born.elapsed().as_secs_f64(), s.sets.load(Ordering::Relaxed)),
            None => format!("{programs}, which is gone"),
        }
    }

    /// What a list of what was drawn with calls it.
    #[cfg(test)]
    pub(super) fn said_as(&self) -> Name {
        self.said
    }

    pub(super) fn is_compute(&self) -> bool {
        self.recipe.as_ref().is_some_and(|r| r.programs.first.stage == Stage::Compute)
    }

    /// Why there is no pipeline state and never will be.
    pub fn failed(&self) -> Option<&str> {
        self.failed.get().map(String::as_str)
    }

    /// [`Self::state`], after waiting for it up to `most`. None when it failed or takes longer.
    pub fn wait(&self, most: Duration) -> Option<&ID3D12PipelineState> {
        let done = lock(&self.done);
        drop(self.told.wait_timeout_while(done, most, |done| !*done));
        self.state()
    }

    /// Whether it is there after a wait of up to `most`, which ends early where the driver is [`Self::stuck`] at it.
    pub(super) fn comes(&self, most: Duration) -> bool {
        let began = Instant::now();
        let mut done = lock(&self.done);
        while !*done && !self.is_stuck() {
            let left = most.saturating_sub(began.elapsed());
            if left.is_zero() {
                break;
            }
            // (Nobody says when it is stuck.)
            done = self.told.wait_timeout(done, left.min(Duration::from_secs(1))).unwrap_or_else(PoisonError::into_inner).0;
        }
        drop(done);
        self.state().is_some()
    }

    /// [`Self::comes`] for a draw that may be made only once: while the driver is at it, it is not left out because `most` is over. That ends when the
    /// driver is done, refuses it or is [`Self::stuck`]. (One that nobody has begun by then is given up, as there.)
    pub(super) fn comes_once(&self, most: Duration) -> bool {
        self.comes(most) || {
            while self.is_begun() && !self.is_stuck() && self.failed().is_none() && !self.comes(Duration::from_secs(1)) {}
            self.state().is_some()
        }
    }

    /// The driver is at it now.
    fn is_begun(&self) -> bool {
        self.since.load(Ordering::Acquire) != 0
    }

    /// For whoever began to make it.
    fn finish(&self, result: Result<ID3D12PipelineState, String>) {
        self.finish_with(result, None);
    }

    /// The same, `plain`: its second state ([`Self::plain_state`]), if it has one.
    fn finish_with(&self, result: Result<ID3D12PipelineState, String>, plain: Option<ID3D12PipelineState>) {
        let mut done = lock(&self.done);
        self.since.store(0, Ordering::Release);
        match result {
            Ok(state) => {
                let state = State {
                    state, used: OnceLock::new(), plain: plain.map(|state| (state, OnceLock::new())), born: Instant::now(), sets: AtomicU32::new(0),
                    #[cfg(test)]
                    released: None,
                };
                self.state.store(Box::into_raw(Box::new(state)), Ordering::SeqCst);
            }
            Err(why) => drop(self.failed.set(why)),
        }
        *done = true;
        self.told.notify_all();
    }

    /// For one thread alone: whether it is to make it now. (It stands in two queues when it was asked for ahead of its time first.)
    fn begin(&self, ahead: bool) -> bool {
        // A draw can promote the job after next() hands it out. Only an urgent worker may
        // claim NOW. If AHEAD wins this race, its Maker is already visible to raise().
        let begins = self.asked.try_update(Ordering::AcqRel, Ordering::Acquire, |a| (a == AHEAD || (!ahead && a == NOW)).then_some(BEGUN)).is_ok();
        if begins {
            self.since.store(clock(), Ordering::Release);
        }
        begins
    }

    fn is_stuck(&self) -> bool {
        let since = self.since.load(Ordering::Acquire);
        since != 0 && clock().saturating_sub(since) > STUCK.as_millis() as u64
    }

    /// The driver has been at it for so long that it may never be done with it. Then what it is.
    pub(super) fn stuck(&self) -> Option<String> {
        self.is_stuck().then(|| self.recipe.as_ref().map(|r| r.programs.to_string()).unwrap_or_default())
    }

    /// A draw will use the state, if there is one: from here on it stays for [`STAYS`] turns. (A draw writes here first and looks for the state
    /// then; [`Self::take`] takes the state first and looks here then. So one of them sees the other.)
    fn want(&self, turn: u32) -> bool {
        if self.last.load(Ordering::Relaxed) != turn {
            self.last.swap(turn, Ordering::SeqCst);
        }
        self.there().is_some()
    }

    /// Takes the state away, unless a draw wanted it after turn `until`. It can be asked for again then.
    fn take(&self, until: u32) -> Option<Box<State>> {
        meanwhile(0);
        // (A draw that finds none meanwhile comes to this lock too, in [`Shared::ask`].)
        let mut done = lock(&self.done);
        let state = self.state.swap(std::ptr::null_mut(), Ordering::SeqCst);
        if state.is_null() {
            return None;
        }
        if self.last.load(Ordering::SeqCst) > until {
            self.state.store(state, Ordering::SeqCst);
            return None;
        }
        meanwhile(1);
        *done = false;
        self.asked.store(NOT_ASKED, Ordering::Release);
        // SAFETY: a box of [`Self::finish`]'s, and nobody else took it.
        Some(unsafe { Box::from_raw(state) })
    }

    /// A pipeline there will be no state of.
    fn refused(why: String, name: Name) -> Self {
        let made = Self::new(Arc::new(Plan { slot_entries: Vec::new(), slot_index: Default::default(), system: None, reno4: None, stages: Vec::new(), dwords: 0 }), None, Rectangles::No, None, name);
        made.finish(Err(why));
        made
    }

    fn new(plan: Arc<Plan>, signature: Option<ID3D12RootSignature>, rectangles: Rectangles, recipe: Option<Recipe>, name: Name) -> Self {
        Self {
            plan,
            signature,
            rectangles,
            paired: false,
            listed: false,
            plain: false,
            state: AtomicPtr::default(),
            failed: OnceLock::new(),
            done: Mutex::new(false),
            told: Condvar::new(),
            asked: AtomicU8::new(NOT_ASKED),
            recipe,
            name,
            said: name,
            last: AtomicU32::new(0),
            since: AtomicU64::new(0),
        }
    }
}

/// Where a test does what another thread may do just then.
#[inline]
fn meanwhile(_place: usize) {
    #[cfg(test)]
    tests::MEANWHILE.with_borrow_mut(|m| m[_place].take()).into_iter().for_each(|f| f());
}

/// How far the pipelines asked for are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    /// Of those made, the ones the driver had only to be given back, and the time those took.
    pub from_disk: u64,
    pub from_disk_milliseconds: f64,
    pub made: u64,
    pub failed: u64,
    /// Asked for and not made yet.
    pub waiting: u64,
    /// Of those waiting, the ones a thread has taken on.
    pub making: u64,
    /// What the threads spent on them, all together and for the slowest one.
    pub milliseconds: f64,
    pub longest_milliseconds: f64,
    /// States taken away again because nobody wanted them for long.
    pub gone: u64,
    /// So often a draw waited for what a thread of low rank had begun, and raised it.
    pub raised: u64,
    pub signatures: usize,
    pub plans: usize,
}

impl Stats {
    pub(super) fn for_panel(self) -> [u64; 3] {
        // A worker may have started or finished between the counter reads.
        [self.made.saturating_sub(self.gone), self.making.min(self.waiting), self.waiting]
    }
}

type Retired = (Instant, Vec<Box<State>>);

/// Retired batches have passed their fences. Standalone compiler states
/// never reach a command list, so a single COM handle is enough.
enum PsoDrop {
    Retired(Vec<Retired>),
    Temporary(ID3D12PipelineState),
}

struct PsoDrops {
    send: SyncSender<PsoDrop>,
    worker: JoinHandle<()>,
}

impl PsoDrops {
    fn new(capacity: usize) -> Option<Self> {
        let (send, receive) = sync_channel(capacity);
        let work = move || {
            for state in receive {
                match state {
                    PsoDrop::Retired(batch) => drop(batch),
                    PsoDrop::Temporary(pso) => drop(pso),
                }
            }
        };
        match std::thread::Builder::new().name("pc-pso-drop".into()).spawn(work) {
            Ok(worker) => Some(Self { send, worker }),
            Err(why) => {
                tracing::warn!("PC renderer: cannot release pipeline states in the background: {why}");
                None
            }
        }
    }

    fn release(&self, free: PsoDrop) {
        match self.send.try_send(free) {
            Ok(()) => {}
            Err(TrySendError::Full(free)) => drop(free),
            Err(TrySendError::Disconnected(free)) => {
                tracing::warn!("PC renderer: pipeline release worker stopped, freeing states here");
                drop(free);
            }
        }
    }
}

/// The pipelines of one device.
pub struct Pipelines {
    drops: Option<PsoDrops>,
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
    /// What was ever drawn with stays, however much that is; what goes was only made ahead ([`Self::drawn_stay`]).
    drawn: bool,
    /// Warmed graphics pipelines stay resident and are never evicted mid-session ([`Self::keep_graphics`]).
    keep_graphics: bool,
    /// Compute pipelines stay while memory is short ([`Self::compute_stays`]).
    compute_stays: bool,
    /// So many states stay ([`KEPT`]).
    most: usize,
    shortage: Mutex<Shortage>,
}

struct Shared {
    pack: Arc<Pack>,
    compiled: Option<Compiled>,
    /// Set where pipelines are only finished for later ([`Pipelines::finishing`]).
    finished: OnceLock<Finished>,
    /// What the driver's compiler crashes on: never given to it ([`Pipelines::without`]).
    broken: OnceLock<Broken>,
    /// The most threads that make things ahead at a time, beside the game and while it stands still for them ([`Pipelines::hurry`]): a draw that waits
    /// finds another.
    most_ahead: [usize; 2],
    options: Options,
    /// Lists set the depth bias of shadows ([`list_bias`]).
    list_bias: bool,
    restore: Restore,
    formats: Formats,
    /// By [`key`].
    all: RwLock<HashMap<Box<[u8]>, Arc<Made>>>,
    /// By their bytes, with the plans over each. A driver call only needs to exclude other builders of those same bytes.
    signatures: Mutex<HashMap<Arc<[u8]>, Arc<Mutex<Signature>>>>,
    roots: AtomicUsize,
    plans: AtomicUsize,
    layouts: Access<HashMap<LayoutKey, Arc<Layout>>>,
    queues: Mutex<Queues>,
    /// Something is in the queues, or it is over.
    work: Condvar,
    asked: AtomicU64,
    making: AtomicU64,
    made: AtomicU64,
    failed: AtomicU64,
    micros: AtomicU64,
    longest_micros: AtomicU64,
    from_disk: AtomicU64,
    from_disk_micros: AtomicU64,
    /// The log has the first pipeline that cannot be kept.
    said: AtomicBool,
    /// Those a draw waited [`LONG`] for.
    long: AtomicU64,
    /// Goes up with [`Pipelines::turn`]. Begins with 1.
    turn: AtomicU32,
    /// Those that have a state.
    there: Mutex<Vec<Arc<Made>>>,
    /// States taken away, and when: lists begun before that may still have them.
    going: Mutex<VecDeque<Retired>>,
    gone: AtomicU64,
    /// Who makes something ahead now, and [`Stats::raised`].
    makers: Mutex<Vec<Maker>>,
    raised: AtomicU64,
    /// Declared last so even states still in `there` or `going` are released first.
    device: ID3D12Device2,
}

struct Options {
    layouts: bool,
    signatures: bool,
    keys: bool,
    shared_lookup: bool,
    stream: bool,
    trim: bool,
    schedule: bool,
    pace: bool,
    burst: bool,
    load_processors: usize,
    timing: bool,
}

impl Options {
    fn ahead_limit(&self, pool: [usize; 2], pending: usize, hurry: bool, world: bool, screen: bool) -> (usize, bool) {
        // world_drawn latches at the first world frame. The title can still report a loading
        // screen (frontend active or no local player). Never reopen the startup pool on that,
        // while still honouring explicit hurry() calls in-world.
        if self.pace && world && !hurry {
            return (pool[0], false);
        }
        let burst = self.burst && pending > pool[1];
        let loading = self.load_processors > 0 && pending != 0 && (hurry || burst || !world || screen);
        let mut limit = loading_limit(pool, self.load_processors, pending, loading);
        if hurry || burst {
            limit = pool[1];
        } else if self.pace && loading {
            // Leave at least half the logical processors for startup, recording and driver threads.
            limit = limit.min((self.load_processors / 2).max(1));
        }
        (limit, loading)
    }

    fn new(threads: usize, asked: Option<usize>) -> Self {
        let on = super::dlss_inputs::says;
        Self {
            layouts: on("LARP_PC_PIPELINES_LAYOUTS"),
            signatures: on("LARP_PC_PIPELINES_SIGNATURES"),
            keys: on("LARP_PC_PIPELINES_KEYS"),
            shared_lookup: on("LARP_PC_PIPELINES_LOOKUP"),
            stream: on("LARP_PC_PIPELINES_STREAM"),
            trim: on("LARP_PC_PIPELINES_TRIM_CHECK"),
            schedule: on("LARP_PC_PIPELINES_SCHEDULE"),
            pace: super::preload::paced(),
            // Extra background work can compete with recording. Measure it separately and respect an explicit in-play cap.
            burst: super::screen::on("LARP_PC_PIPELINES_BURST") && asked.is_none(),
            load_processors: if threads != 0 && asked.is_none() && on("LARP_PC_AHEAD_LOAD_BOOST") {
                std::thread::available_parallelism().map_or(0, |n| n.get())
            } else {
                0
            },
            timing: on("LARP_PC_PIPELINES_TIMING"),
        }
    }
}

#[derive(Default)]
struct Signature {
    object: Option<ID3D12RootSignature>,
    plans: Vec<Arc<Plan>>,
}

/// Pack entries own their immutable Bindings in OnceLocks for the entire lifetime of Shared. The mask-only bindings
/// are static. Include the actual stages (especially Quad) and the input-layout flag, just as rootsig::build does.
#[derive(PartialEq, Eq, Hash)]
struct LayoutKey {
    first: (Stage, usize),
    pixel: Option<(Stage, usize)>,
    inputs: bool,
}

struct Layout {
    bytes: Arc<[u8]>,
    signature: ID3D12RootSignature,
    plan: Arc<Plan>,
    lasting: bool,
}

/// A thread that makes something nobody waits for yet, at a low rank. When a draw does wait for it, whoever records that draw raises it.
struct Maker {
    of: Arc<Made>,
    thread: u32,
    /// The processors it had before ([`crate::engine::placement::before`]).
    before: usize,
    raised: bool,
}

#[derive(Default)]
struct Queues {
    now: VecDeque<Arc<Made>>,
    ahead: VecDeque<Arc<Made>>,
    /// Threads that make something ahead now.
    at_ahead: usize,
    load: LoadBudget,
    hurries: bool,
    over: bool,
}

/// A lock whose holder panicked is as good as before: nothing here is left half changed.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Pipelines {
    /// `threads`: how many pipelines are made at a time. (With none they only wait.)
    pub fn new(device: &ID3D12Device, pack: Arc<Pack>, threads: usize) -> Result<Self, String> {
        Self::with(device, pack, threads, None)
    }

    /// The same, which keeps what the driver makes.
    pub(crate) fn with(device: &ID3D12Device, pack: Arc<Pack>, threads: usize, compiled: Option<Compiled>) -> Result<Self, String> {
        Self::biased(device, pack, threads, compiled, list_bias::on(device))
    }

    /// `list_bias`: lists set the depth bias of shadows.
    pub(super) fn biased(device: &ID3D12Device, pack: Arc<Pack>, threads: usize, compiled: Option<Compiled>, list_bias: bool) -> Result<Self, String> {
        let asked = ahead_asked();
        let options = Options::new(threads, asked);
        let shared = Arc::new(Shared {
            device: device.cast().map_err(|e| format!("a device without pipeline streams: {e}"))?,
            pack,
            compiled,
            finished: OnceLock::new(),
            broken: OnceLock::new(),
            most_ahead: most_ahead(threads, asked, options.pace),
            options,
            list_bias,
            restore: Restore::default(),
            formats: Formats::of(device),
            all: RwLock::default(),
            signatures: Mutex::default(),
            roots: AtomicUsize::new(0),
            plans: AtomicUsize::new(0),
            layouts: Access::new(HashMap::new(), super::prepare::fast()),
            queues: Mutex::default(),
            work: Condvar::new(),
            asked: AtomicU64::new(0),
            making: AtomicU64::new(0),
            made: AtomicU64::new(0),
            failed: AtomicU64::new(0),
            micros: AtomicU64::new(0),
            longest_micros: AtomicU64::new(0),
            from_disk: AtomicU64::new(0),
            from_disk_micros: AtomicU64::new(0),
            said: AtomicBool::new(false),
            long: AtomicU64::new(0),
            turn: AtomicU32::new(1),
            there: Mutex::default(),
            going: Mutex::default(),
            gone: AtomicU64::new(0),
            makers: Mutex::default(),
            raised: AtomicU64::new(0),
        });
        let start = |n| {
            let shared = shared.clone();
            std::thread::Builder::new().name(format!("pipelines {n}")).spawn(move || shared.make_all()).map_err(|e| format!("a thread for pipelines: {e}"))
        };
        let threads = (0..threads).map(start).collect::<Result<Vec<_>, _>>()?;
        // The standalone compiler never installs a state in the live set.
        let drops = if !threads.is_empty() && super::dlss_inputs::says("LARP_PC_PSO_ASYNC_DROP") { PsoDrops::new(4) } else { None };
        Ok(Self { drops, shared, threads, drawn: false, keep_graphics: false, compute_stays: false, most: KEPT, shortage: Mutex::default() })
    }

    /// From now on what counts as kept ([`Self::keep`]) has its other half with Windows, too; what `finished` does not know is made for that.
    pub(super) fn finishing(mut self, finished: Option<Finished>) -> Self {
        // One burst from the maximum guarded worker pool. Never block a
        // compiler on the queue, or share capacity with fenced game states.
        if self.threads.is_empty() && self.drops.is_none() && super::dlss_inputs::says("LARP_PC_PSO_ASYNC_DROP") {
            self.drops = PsoDrops::new(64);
        }
        if let Some(finished) = finished {
            let _ = self.shared.finished.set(finished);
        }
        self
    }

    fn release_temporary(&self, state: ID3D12PipelineState) {
        if self.threads.is_empty() && let Some(drops) = &self.drops {
            drops.release(PsoDrop::Temporary(state));
        }
    }

    /// Those on this list are not made: they fail, and what draws with them is left out.
    pub(super) fn without(self, broken: Option<Broken>) -> Self {
        if let Some(broken) = broken {
            let _ = self.shared.broken.set(broken);
        }
        self
    }

    /// The list of [`Self::without`].
    pub(super) fn broken(&self) -> Option<&Broken> {
        self.shared.broken.get()
    }

    /// The same, once they are in use. (Whoever draws does not look at it.)
    pub(super) fn finishes(&self, finished: Option<Finished>) {
        if let Some(finished) = finished {
            let _ = self.shared.finished.set(finished);
        }
    }

    /// Whether anything that was asked for is not made yet.
    pub(super) fn busy(&self) -> bool {
        self.pending() != 0
    }

    /// Whether a state a draw ever wanted is taken away. A PC with memory enough keeps those: one that comes back is made from disk, but a draw waits for
    /// it. (Tequila lets none go by itself either: `LARP_COLD_PSO_EVICT`.)
    pub(crate) fn drawn_stay(mut self, on: bool) -> Self {
        self.drawn = on;
        self
    }

    /// Keeps all warmed graphics pipelines resident regardless of [`Self::most`] (opt-in via `LARP_KEEP_GRAPHICS_PIPELINES=1`).
    pub(crate) fn keep_graphics(mut self, on: bool) -> Self {
        self.keep_graphics = on;
        self
    }

    /// While memory is short, compute pipelines stay and only the others go. A frame waits for a compute pipeline however long it takes, while a draw
    /// is left out after a few milliseconds ([`super::programs::should_budget_wait`]). (On PCs with 16 GB frames waited 20 to 40 ms for each that had gone.)
    pub(crate) fn compute_stays(mut self, on: bool) -> Self {
        self.compute_stays = on;
        self
    }

    /// Keeps so many states instead of [`KEPT`].
    pub(crate) fn at_most(mut self, most: usize) -> Self {
        self.most = most;
        self
    }

    pub(crate) fn most(&self) -> usize {
        self.most
    }

    pub(super) fn has_hair_pair(&self) -> bool {
        self.shared.pack.hair_pair()
    }

    /// The pipeline of description `of`, for a draw or dispatch that wants it now. `quad`: the form that leaves out pixels of each four by
    /// the quad mask (of no account for compute). Keep what it returns: each search writes the whole description down as its key.
    pub fn get(&self, of: &Pipeline, quad: bool) -> Arc<Made> {
        self.shared.ask(of, quad, NOW, false)
    }

    /// The program already holds the canonical entry from this index. Eviction
    /// takes only its state. Reuse the entry but still synchronize with take()
    /// and promote any queued or in-progress preparation as in get().
    pub(super) fn request_again(&self, made: &Arc<Made>, of: &Pipeline, quad: bool) {
        if cache_opt() {
            self.shared.request(made, NOW, false);
        } else {
            drop(self.get(of, quad));
        }
    }

    /// [`Self::get`] for a pipeline a later draw may want: made when nothing else is to do.
    pub fn prepare(&self, of: &Pipeline, quad: bool) -> Arc<Made> {
        if !self.keep_graphics && crate::engine::pipeline_eh::defer(of, quad) {
            // Leave NOT_ASKED alone. A concurrent or later get still owns the
            // same entry and queues NOW, with no phantom work for preload.wait.
            return self.shared.entry(of, quad);
        }
        if self.shared.options.pace && !self.threads.is_empty() {
            super::preload::pace_startup(|| self.pending());
        }
        self.shared.ask(of, quad, AHEAD, false)
    }

    fn pending(&self) -> u64 {
        let s = &self.shared;
        s.asked.load(Ordering::Acquire).saturating_sub(s.made.load(Ordering::Acquire) + s.failed.load(Ordering::Acquire))
    }

    /// The same for one a draw wants in a moment: before all others that are made ahead.
    pub(super) fn prepare_next(&self, of: &Pipeline, quad: bool) -> Arc<Made> {
        self.shared.ask(of, quad, AHEAD, true)
    }

    /// While the game stands still for missing compute pipelines, use the loading allowance even for small batches.
    pub(crate) fn hurry(&self, on: bool) {
        // Change the predicate under the same mutex as next(), so a waiter cannot sleep through a raised limit.
        lock(&self.shared.queues).hurries = on;
        self.shared.work.notify_all();
    }

    pub fn stats(&self) -> Stats {
        let s = &*self.shared;
        let [made, failed, asked, micros, longest] = [&s.made, &s.failed, &s.asked, &s.micros, &s.longest_micros].map(|n| n.load(Ordering::Acquire));
        Stats {
            from_disk: s.from_disk.load(Ordering::Acquire),
            from_disk_milliseconds: s.from_disk_micros.load(Ordering::Acquire) as f64 / 1000.0,
            made,
            failed,
            waiting: asked.saturating_sub(made + failed),
            making: s.making.load(Ordering::Acquire),
            milliseconds: micros as f64 / 1000.0,
            longest_milliseconds: longest as f64 / 1000.0,
            gone: s.gone.load(Ordering::Acquire),
            raised: s.raised.load(Ordering::Acquire),
            signatures: s.roots.load(Ordering::Relaxed),
            plans: s.plans.load(Ordering::Relaxed),
        }
    }
}

impl Pipelines {
    /// Sees to it that what the driver makes of a pipeline is kept on disk, and holds it nowhere else. `Ok(false)`: it was there.
    pub(crate) fn keep(&self, of: &Pipeline, quad: bool) -> Result<bool, String> {
        self.keep_told(of, quad, &mut |_, _| {})
    }

    /// [`Self::keep`]. `begins` hears the pipeline's name and programs right before the driver gets it, if it does.
    pub(super) fn keep_told(&self, of: &Pipeline, quad: bool, begins: &mut dyn FnMut(Name, &dyn std::fmt::Display)) -> Result<bool, String> {
        let s = &*self.shared;
        let compiled = s.compiled.as_ref().ok_or("there is no place to keep pipelines")?;
        s.recipe(of, quad)?.1.keep(self, compiled, begins)
    }

    /// What [`Self::keep`] has to do for a pipeline, and the name it is kept under.
    pub(super) fn missing(&self, of: &Pipeline, quad: bool) -> Result<(Missing, Name), String> {
        let s = &*self.shared;
        let compiled = s.compiled.as_ref().ok_or("there is no place to keep pipelines")?;
        let recipe = s.recipe(of, quad)?.1;
        let (missing, name) = recipe.with_code(&s.device, &s.pack, Some(compiled), |_, _, name, _| Ok((recipe.missing(name, compiled, s.finished.get(), s.broken.get()), name)))?;
        // (Its second state is a part of it: with the first there, that is what may be missing. [`Recipe::keep`] makes it then.)
        if matches!(missing, Missing::Nothing) && let Some((plain, _)) = recipe.plain_of(&s.pack) {
            let of = recipe.missing(plain, compiled, s.finished.get(), s.broken.get());
            if !matches!(of, Missing::Nothing | Missing::Never) {
                return Ok((of, plain));
            }
        }
        Ok((missing, name))
    }

    /// The name a pipeline is kept under.
    #[cfg(test)]
    pub(super) fn missing_name(&self, of: &Pipeline) -> Name {
        let recipe = self.shared.recipe(of, false).unwrap().1;
        recipe.with_code(&self.shared.device, &self.shared.pack, None, |_, _, name, _| Ok(name)).unwrap()
    }

    /// What the driver has to do for a pipeline whose programs are new to it, in milliseconds of a thread: by how long their code is. (From 1,500 of
    /// the engine's on a Ryzen 7800X3D, 12-23. What counts is how they compare.)
    pub(crate) fn work(&self, of: &Pipeline) -> u32 {
        let each = [(of.compute, Stage::Compute, 15), (of.mesh, Stage::Mesh, 11), (of.vertex, Stage::Vertex, 2), (of.pixel, Stage::Pixel, 8)];
        let pack = &self.shared.pack;
        let long = |hash: Option<u64>, stage| hash.and_then(|h| {
            if super::prepare::fast() { pack.code_len(h, stage) } else { pack.find(h, stage).map(|p| p.code.len()) }
        }).unwrap_or(0);
        (each.into_iter().map(|(hash, stage, ms)| long(hash, stage) * ms).sum::<usize>() / 1024) as u32
    }

    /// One pipeline as a run makes it, at once: from what is kept, or from what `from` has of it ([`super::trial`]).
    pub(super) fn trial(&self, of: &Pipeline, quad: bool, from: Option<&HashMap<Name, Vec<u8>>>, library: Option<&ID3D12PipelineLibrary1>) -> Result<Trial, String> {
        let s = &*self.shared;
        let recipe = s.recipe(of, quad)?.1;
        let (first, pixel) = recipe.programs.code(&s.pack)?;
        let name = recipe.name_with(&first, pixel.as_deref());
        let given = match from {
            Some(from) => from.get(&name).cloned(),
            None => s.compiled.as_ref().and_then(|kept| kept.get(name)),
        };
        let began = Instant::now();
        let state = match library {
            None => recipe.make_of(&s.device, &first, pixel.as_deref(), given.as_deref())?,
            Some(library) => {
                let called = windows::core::HSTRING::from(format!("{name:032x}"));
                let codes = Codes::Direct { first: &first, pixel: pixel.as_deref(), trim: None };
                // SAFETY: a description that is whole while this is asked.
                recipe.described(codes, None, |desc| unsafe { library.LoadPipeline(&called, desc) })?
            }
        };
        Ok(Trial { name, programs: recipe.programs.to_string(), took: began.elapsed(), given, state: Some(state) })
    }

    pub(super) fn device(&self) -> &ID3D12Device2 {
        &self.shared.device
    }

    /// Whether this one's depth bias is the list's: others that differ in that alone are kept under the same name.
    pub(super) fn listed(&self, of: &Pipeline) -> bool {
        self.shared.listed(of)
    }

    /// Standalone preparation owns the last handle after its scoped workers
    /// join. Drain both files before the parent can record a complete cache.
    pub(super) fn finish_writes(&mut self) -> bool {
        let Some(shared) = Arc::get_mut(&mut self.shared) else { return false };
        let kept = shared.compiled.as_mut().is_some_and(Compiled::close);
        shared.finished.get().is_none_or(Finished::flush) && kept
    }

    /// Whether the driver made a pipeline to keep, and did not only take back what was kept.
    pub(super) fn has_new(&self) -> bool {
        self.shared.compiled.as_ref().is_some_and(|compiled| compiled.new_ones() > 0)
    }

    /// How much of what was to be kept could not be written.
    pub(crate) fn not_kept(&self) -> u64 {
        self.shared.compiled.as_ref().map_or(0, Compiled::not_written)
    }

    /// How memory was, for the log.
    pub(super) fn shortage(&self) -> String {
        let s = lock(&self.shortage);
        format!("{} MiB of memory free, {} at the least, short {} times", memory_free() >> 20, s.least.unwrap_or(0) >> 20, s.times)
    }

    /// How many states may stay in this turn, `count` being there. Sees to it that memory goes back where it can when it gets short.
    fn stay_now(&self, count: usize, free: u64, all_stay: bool) -> usize {
        let mut s = lock(&self.shortage);
        if s.look(free) {
            crate::system::trim::pressed();
            if s.times <= 20 {
                tracing::info!("PC renderer: memory gets short, {} MiB are free: what is mapped of files goes back to Windows", free >> 20);
            }
        }
        drop(s);
        if !all_stay && count > KEPT.min(self.most) && (1..ROOMY / 2).contains(&free) { KEPT.min(self.most) } else { self.most }
    }

    /// A draw is about to use the state of `made`: true if there is one, and then it stays for [`STAYS`] turns. If not, [`Self::get`] asks for it.
    pub(crate) fn want(&self, made: &Made) -> bool {
        made.want(self.shared.turn.load(Ordering::Relaxed))
    }

    /// A turn is over (a second or so). When there are too many states, those nobody wanted for longest are taken away; and those taken away
    /// earlier are given back to the driver as soon as `through` says that the card is through with all lists begun before a time.
    ///
    /// # Safety
    /// Whoever wanted a state ([`Self::want`]) has it in a list, or is through with it, [`STAYS`] turns later.
    pub(crate) unsafe fn turn(&self, through: &dyn Fn(Instant) -> bool) -> u32 {
        // SAFETY: the caller's.
        unsafe { self.turn_with(through, memory_free(), all_stay_short()) }
    }

    /// [`Self::turn`] with so much memory free. `all_stay`: no state goes for that.
    ///
    /// # Safety
    /// As for [`Self::turn`].
    unsafe fn turn_with(&self, through: &dyn Fn(Instant) -> bool, free_now: u64, all_stay: bool) -> u32 {
        /// So many at a time: this goes on beside the game.
        const AT_A_TIME: usize = 256;
        let s = &*self.shared;
        let now = s.turn.fetch_add(1, Ordering::SeqCst) + 1;
        let free: Vec<_> = {
            let mut going = lock(&s.going);
            let count = going.iter().take_while(|(when, _)| through(*when)).count();
            going.drain(..count).collect()
        };
        if let Some(drops) = &self.drops && !free.is_empty() {
            drops.release(PsoDrop::Retired(free));
        } else {
            drop(free);
        }
        let count = lock(&s.there).len();
        let most = self.stay_now(count, free_now, all_stay);
        // (Only while memory is short: with enough of it the limit is for all of them, as ever.)
        let compute_stays = self.compute_stays && !all_stay && (1..ROOMY / 2).contains(&free_now);
        let count = if compute_stays { lock(&s.there).iter().filter(|m| !m.is_compute()).count() } else { count };
        if count <= most || now <= STAYS || ALL_STAY.load(Ordering::Relaxed) {
            return now;
        }
        // (Some more than need be, or every new one would bring the next look at all of them.)
        let over = (count - most + most / 16).min(AT_A_TIME);
        let until = now - STAYS;
        let mut there = std::mem::take(&mut *lock(&s.there));
        // Evict idle graphics states before compute states because compute waits block up to 60 s.
        let mut idle: Vec<(bool, u32, usize)> = there
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let last = m.last.load(Ordering::Relaxed);
                // Speculative preloads are appended after drawn.bin/often.bin; evict the
                // highest-index unused entries first so startup-named gameplay PSOs stay resident.
                let key = if last == 0 { usize::MAX - i } else { i };
                (m.is_compute(), last, key)
            })
            .filter(|&(_, last, key)| {
                let i = if last == 0 { usize::MAX - key } else { key };
                last <= until && (last == 0 || !self.drawn) && !(self.keep_graphics && !there[i].is_compute()) && !(compute_stays && there[i].is_compute())
            })
            .collect();
        let (mut went, states): (Vec<usize>, Vec<_>) = oldest(&mut idle, over)
            .iter()
            .filter_map(|&(_, last, key)| {
                let i = if last == 0 { usize::MAX - key } else { key };
                Some((i, there[i].take(until)?))
            })
            .unzip();
        went.sort_unstable();
        went.iter().rev().for_each(|&i| drop(there.swap_remove(i)));
        lock(&s.there).append(&mut there);
        if !states.is_empty() {
            s.gone.fetch_add(states.len() as u64, Ordering::AcqRel);
            lock(&s.going).push_back((Instant::now(), states));
        }
        now
    }

    /// The names of the pipelines draws wanted since a turn, the latest first.
    pub(crate) fn wanted_since(&self, turn: u32) -> Vec<Name> {
        let mut of: Vec<(u32, Name)> = lock(&self.shared.there).iter().map(|m| (m.last.load(Ordering::Relaxed), m.said)).filter(|(last, _)| *last >= turn.max(1)).collect();
        of.sort_by_key(|(last, _)| std::cmp::Reverse(*last));
        of.into_iter().map(|(_, name)| name).collect()
    }

    /// What is kept on disk, in words.
    pub(crate) fn kept(&self) -> String {
        let s = &self.shared;
        let Some(compiled) = &s.compiled else { return "nothing is kept on disk".into() };
        let mut text = compiled.line();
        let (skipped, deferred) = crate::engine::pipeline_eh::counts();
        if skipped != 0 || deferred != 0 {
            use std::fmt::Write;
            let _ = write!(text, "; interface: {skipped} builder requests skipped, {deferred} PC warmups deferred");
        }
        if s.options.timing {
            use std::fmt::Write;
            let n = |v: &AtomicU64| v.load(Ordering::Relaxed);
            let r = &s.restore;
            let ms = |v: &AtomicU64| n(v) as f64 / 1000.0;
            let _ = write!(text, "; cache hits: {:.1} ms setup, {:.1} ms read+verify ({} MiB), {:.1} ms driver, longest setup/read/driver {:.1}/{:.1}/{:.1} ms, \
                peak {} of {} workers, peak {} pending ahead, {} layouts reused, peak {} boosted ahead",
                ms(&r.setup), ms(&r.read), n(&r.bytes) >> 20, ms(&r.driver), ms(&r.max_setup), ms(&r.max_read), ms(&r.max_driver),
                n(&r.peak), self.threads.len(), n(&r.backlog), n(&r.layouts), n(&r.boosted));
        }
        text
    }
}

/// Keep the original index as the tie-breaker. Only the removal indices need sorting.
fn oldest<T: Ord>(idle: &mut [T], over: usize) -> &[T] {
    if over < idle.len() { idle.select_nth_unstable(over).0 } else { idle }
}

impl Drop for Pipelines {
    /// What is being made is waited for, what is not begun is given up.
    fn drop(&mut self) {
        let left: Vec<Arc<Made>> = {
            let mut q = lock(&self.shared.queues);
            q.over = true;
            let Queues { now, ahead, .. } = &mut *q;
            now.drain(..).chain(ahead.drain(..)).collect()
        };
        self.shared.work.notify_all();
        if let Some(drops) = self.drops.take() {
            // Close the sole sender and finish every queued COM release while shared.device is live.
            drop(drops.send);
            if drops.worker.join().is_err() {
                tracing::warn!("PC renderer: pipeline release worker panicked");
            }
        }
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        for made in left {
            if made.begin(false) {
                made.finish(Err("given up: the renderer ends".to_owned()));
            }
        }
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        let state = *self.state.get_mut();
        if !state.is_null() {
            // SAFETY: a box of [`Self::finish`]'s that nobody took.
            drop(unsafe { Box::from_raw(state) });
        }
    }
}

/// Release both the scratch borrow and the index before describing a miss, which can call the driver.
/// (`listed`: by its key without the depth bias.)
fn find_or_describe(
    all: &RwLock<HashMap<Box<[u8]>, Arc<Made>>>, of: &Pipeline, quad: bool, listed: bool, shared: bool, describe: impl FnOnce(Name) -> Made,
) -> Arc<Made> {
    let lookup = if shared {
        with_key_of(of, quad, listed, |bytes| {
            let known = all.read().unwrap_or_else(PoisonError::into_inner).get(bytes).cloned();
            known.ok_or_else(|| Box::from(bytes))
        })
    } else {
        let key = key_of(of, quad, listed);
        let known = all.write().unwrap_or_else(PoisonError::into_inner).get(key.as_slice()).cloned();
        known.ok_or_else(|| key.into_boxed_slice())
    };
    lookup.unwrap_or_else(|key| {
        let fresh = Arc::new(describe(compiled::name(NAMELESS, &key)));
        // Two threads may have described the same one. Only the first in stays.
        all.write().unwrap_or_else(PoisonError::into_inner).entry(key).or_insert(fresh).clone()
    })
}

impl Shared {
    fn listed(&self, of: &Pipeline) -> bool {
        self.list_bias && of.graphics.as_ref().is_some_and(|g| list_bias::of(g).is_some())
    }

    /// `next`: not behind what is made ahead already.
    fn ask(&self, of: &Pipeline, quad: bool, urgency: u8, next: bool) -> Arc<Made> {
        let made = self.entry(of, quad);
        self.request(&made, urgency, next);
        made
    }

    fn entry(&self, of: &Pipeline, quad: bool) -> Arc<Made> {
        let quad = quad && of.compute.is_none();
        find_or_describe(&self.all, of, quad, self.listed(of), self.options.shared_lookup, |name| {
            self.describe(of, quad, name).unwrap_or_else(|why| Made::refused(why, name))
        })
    }

    fn request(&self, made: &Arc<Made>, urgency: u8, next: bool) {
        let before = {
            // (Its state is being taken away now, perhaps: that is over, or not begun, with this.)
            let _whole = lock(&made.done);
            made.asked.fetch_max(urgency, Ordering::AcqRel)
        };
        if before < urgency {
            if before == NOT_ASKED {
                self.asked.fetch_add(1, Ordering::AcqRel);
                if made.failed().is_some() {
                    self.failed.fetch_add(1, Ordering::AcqRel);
                }
            }
            if made.failed().is_none() {
                // One made ahead so far stands in the other queue too: whoever comes to it second finds it begun.
                let mut q = lock(&self.queues);
                match urgency {
                    NOW => q.now.push_back(made.clone()),
                    _ if next => q.ahead.push_front(made.clone()),
                    _ => q.ahead.push_back(made.clone()),
                }
                if self.options.timing && urgency == AHEAD {
                    self.restore.backlog.fetch_max(q.ahead.len() as u64, Ordering::Relaxed);
                }
                // A full ahead pool will take the next job on completion. Always wake for an urgent request.
                let wake = !self.options.schedule || urgency == NOW || self.can_help(&q);
                drop(q);
                if wake {
                    self.work.notify_one();
                }
            }
        } else if urgency == NOW && before == BEGUN && made.there().is_none() {
            self.raise(made);
        }
    }

    /// A draw waits for what a thread of low rank has begun already: that thread gets the rank of those that make what a draw waits for.
    fn raise(&self, made: &Arc<Made>) {
        let mut makers = lock(&self.makers);
        let Some(maker) = makers.iter_mut().find(|m| !m.raised && Arc::ptr_eq(&m.of, made)) else { return };
        maker.raised = true;
        // Refresh the stuck clock once so a slow background compile gets a fresh window after being raised.
        let _ = made.since.try_update(Ordering::AcqRel, Ordering::Acquire, |s| (s != 0).then(clock));
        self.raised.fetch_add(1, Ordering::AcqRel);
        // SAFETY: a thread of this process, which cannot end while it is among the makers; the handle is closed here.
        unsafe {
            let Ok(thread) = OpenThread(THREAD_SET_INFORMATION | THREAD_QUERY_INFORMATION, false, maker.thread) else { return };
            let _ = SetThreadPriority(thread, worker_priority(false));
            crate::engine::placement::back(thread.0, maker.before);
            let _ = CloseHandle(thread);
        }
    }

    /// Makes `made` with the calling thread among the [`Maker`]s. Returned: whether somebody raised it meanwhile.
    fn make_ahead(&self, made: &Arc<Made>) -> bool {
        // SAFETY: a plain question.
        let thread = unsafe { GetCurrentThreadId() };
        lock(&self.makers).push(Maker { of: made.clone(), thread, before: crate::engine::placement::before(), raised: false });
        self.make_one(made, true);
        let mut makers = lock(&self.makers);
        let at = makers.iter().position(|m| m.thread == thread);
        at.is_some_and(|at| makers.swap_remove(at).raised)
    }

    /// Everything but the pipeline state.
    fn describe(&self, of: &Pipeline, quad: bool, name: Name) -> Result<Made, String> {
        let (plan, recipe) = self.recipe_with(of, quad, self.options.keys.then_some(name))?;
        let paired = super::parts::may_pair(of.compute) && super::parts::told(&plan)
            && recipe.programs.code(&self.pack).is_ok_and(|(code, _)| super::parts::paired(of.compute, &code));
        let plain = recipe.plain_of(&self.pack).is_some();
        let mut made = Made::new(plan, Some(recipe.signature.clone()), recipe.rectangles, Some(recipe), name);
        (made.paired, made.plain) = (paired, plain);
        if self.listed(of) {
            (made.listed, made.said) = (true, super::ahead::name_of(of, quad));
        }
        Ok(made)
    }

    /// What a pipeline reads, and what it is made of.
    fn recipe(&self, of: &Pipeline, quad: bool) -> Result<(Arc<Plan>, Recipe), String> {
        self.recipe_with(of, quad, None)
    }

    fn recipe_with(&self, of: &Pipeline, quad: bool, description: Option<Name>) -> Result<(Arc<Plan>, Recipe), String> {
        if let Some(why) = super::guard::leaves_out([of.compute, of.mesh, of.vertex, of.pixel].into_iter().flatten()) {
            return Err(why.into());
        }
        let programs = Programs::of(&self.pack, of, quad)?;
        let (layout, rectangles, name) = self.parts(of, quad, &programs, description)?;
        let signature = layout.signature.clone();
        let listed = self.listed(of);
        let graphics = of.graphics.as_ref().map(|g| self.state_of(g, quad, listed));
        Ok((layout.plan.clone(), Recipe { signature, programs, rectangles, graphics, listed, name, lasting: layout.lasting, reserve_stream: self.options.stream }))
    }

    fn parts(&self, of: &Pipeline, quad: bool, programs: &Programs, description: Option<Name>) -> Result<(Arc<Layout>, Rectangles, Name), String> {
        let inputs = programs.first.stage == Stage::Vertex && of.graphics.as_ref().is_some_and(|g| !g.inputs.is_empty());
        let layout = self.layout(programs, inputs)?;
        let name = compiled::name(description.unwrap_or_else(|| compiled::name(NAMELESS, &key_of(of, quad, self.listed(of)))), &layout.bytes);
        let rectangles = if of.graphics.as_ref().is_some_and(|g| g.topology == TOPOLOGY_RECTANGLES) { Rectangles::GeometryStage } else { Rectangles::No };
        let lasting = layout.lasting;
        if !lasting && !self.said.swap(true, Ordering::AcqRel) {
            tracing::warn!("PC renderer: {programs}: a sampler that is not in the list; such pipelines are compiled anew in every run");
        }
        Ok((layout, rectangles, name))
    }

    fn layout(&self, programs: &Programs, inputs: bool) -> Result<Arc<Layout>, String> {
        let first = (programs.first.stage, &*programs.first.bindings);
        let pixel = match &programs.pixel {
            Pixel::None => None,
            Pixel::Of(p) => Some((p.stage, &*p.bindings)),
            Pixel::MaskAlone => Some((Stage::Quad, &*QUAD_MASK_BINDINGS)),
        };
        let id = |(stage, b): (Stage, &Bindings)| (stage, std::ptr::from_ref(b) as usize);
        let key = LayoutKey { first: id(first), pixel: pixel.map(id), inputs };
        if self.options.layouts && let Some(layout) = self.layouts.read(|all| all.get(&key).cloned()) {
            if self.options.timing {
                self.restore.layouts.fetch_add(1, Ordering::Relaxed);
            }
            return Ok(layout);
        }
        let stages = [first, pixel.unwrap_or(first)];
        let stages = &stages[..1 + usize::from(pixel.is_some())];
        let rootsig::Signature { bytes, plan } = rootsig::build(stages, inputs).map_err(|e| format!("{programs}: {e}"))?;
        let lasting = stages.iter().all(|(_, b)| sampler_places::lasting(&b.static_samplers));
        let layout = Arc::new(self.signature(bytes, plan, lasting)?);
        if self.options.layouts {
            return Ok(self.layouts.write(|all| all.entry(key).or_insert(layout).clone()));
        }
        Ok(layout)
    }

    /// Intern by serialized bytes even when different program pairs share a root. No pipeline map or disk lock is held here.
    fn signature(&self, bytes: Vec<u8>, plan: Plan, lasting: bool) -> Result<Layout, String> {
        let mut all = lock(&self.signatures);
        let (bytes, entry) = match all.get_key_value(bytes.as_slice()) {
            Some((bytes, entry)) => (bytes.clone(), entry.clone()),
            None => {
                let bytes: Arc<[u8]> = bytes.into();
                let entry = Arc::<Mutex<Signature>>::default();
                all.insert(bytes.clone(), entry.clone());
                (bytes, entry)
            }
        };
        if self.options.signatures {
            drop(all);
        }
        let mut shared = lock(&entry);
        if shared.object.is_none() {
            // SAFETY: a root signature D3D12 wrote itself.
            let made = unsafe { self.device.CreateRootSignature(0, &bytes) }.map_err(|e| format!("the card refuses a root signature: {e}"))?;
            shared.object = Some(made);
            self.roots.fetch_add(1, Ordering::Relaxed);
        }
        let signature = shared.object.clone().ok_or("missing pipeline root signature")?;
        let plan = shared.plans.iter().find(|p| ***p == plan).cloned().unwrap_or_else(|| {
            let plan = Arc::new(plan);
            shared.plans.push(plan.clone());
            self.plans.fetch_add(1, Ordering::Relaxed);
            plan
        });
        Ok(Layout { bytes, signature, plan, lasting })
    }

    /// The engine's state as the card takes it. `listed`: without the depth bias.
    fn state_of(&self, g: &Graphics, quad: bool, listed: bool) -> Graphics {
        let mut targets = g.targets;
        for f in &mut targets.RTFormats {
            *f = self.formats.target(*f);
        }
        let mut state = g.clone();
        for input in &mut state.inputs {
            input.format = plain(input.format);
        }
        let biased = D3D12_RASTERIZER_DESC { DepthBias: depth_bias(g.depth_format, g.rasterizer.DepthBias), ..g.rasterizer };
        Graphics {
            blend: blend(&g.blend, &g.targets),
            sample_mask: if quad { u32::MAX } else { g.sample_mask },
            topology: if matches!(g.topology, TOPOLOGY_RECTANGLES | TOPOLOGY_QUADS) { D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE.0 } else { g.topology },
            targets,
            rasterizer: if listed { list_bias::without(biased) } else { biased },
            depth_format: plain(g.depth_format),
            ..state
        }
    }

    /// A thread's work, until it is over.
    fn make_all(&self) {
        let mut behind = None;
        while let Some((made, ahead)) = self.next(super::frames::world_drawn) {
            if behind != Some(ahead) {
                behind = Some(ahead);
                // The game's own threads go before work nobody waits for. What a frame stands still for goes before them. (As in LarpSandwich Native.)
                // SAFETY: this thread's own priority.
                let _ = unsafe { SetThreadPriority(GetCurrentThread(), worker_priority(ahead)) };
            }
            crate::engine::placement::behind(ahead);
            if !ahead {
                self.make_one(&made, false);
                continue;
            }
            if self.make_ahead(&made) {
                // (Its rank is another one now than this thread thinks.)
                behind = None;
                crate::engine::placement::behind(false);
            }
            let mut q = lock(&self.queues);
            q.at_ahead -= 1;
            // This worker loops back immediately. Another can help if there is urgent work as well as an open ahead slot.
            let wake = !self.options.schedule || (!q.ahead.is_empty() && !q.now.is_empty() && self.can_help(&q));
            drop(q);
            if wake {
                self.work.notify_one();
            }
        }
    }

    /// The requested concurrency and whether it needs a memory check. Keep the guard through the
    /// last few loading jobs, even when the taper has already brought the CPU limit back to two.
    fn ahead_limit(&self, q: &Queues, world: bool) -> (usize, bool) {
        let screen = !self.options.pace && world && !q.ahead.is_empty() && tequila_input::on_loading_screen();
        self.options.ahead_limit(self.most_ahead, q.ahead.len(), q.hurries, world, screen)
    }

    fn can_help(&self, q: &Queues) -> bool {
        if q.at_ahead == 0 && q.ahead.len() == 1 {
            return true;
        }
        let (limit, loading) = self.ahead_limit(q, super::frames::world_drawn());
        if loading {
            // One worker checks headroom. Do not wake the entire pool on every push to a memory-limited queue.
            return !q.load.checking && q.at_ahead < limit && (q.load.sampled.is_none() || q.at_ahead < q.load.slots);
        }
        q.at_ahead < limit
    }

    /// The first of what draws want, else the first of what is made ahead (then `true` beside it). Waits for one; none when it is over.
    fn next(&self, world: impl Fn() -> bool) -> Option<(Arc<Made>, bool)> {
        let mut q = lock(&self.queues);
        loop {
            if q.over {
                return None;
            }
            if let Some(made) = q.now.pop_front() {
                return Some((made, false));
            }
            let (mut limit, loading) = self.ahead_limit(&q, world());
            if loading {
                if q.load.checking {
                    q = self.work.wait(q).unwrap_or_else(PoisonError::into_inner);
                    continue;
                }
                if q.load.sampled.is_none_or(|at| at.elapsed() >= LoadBudget::INTERVAL) {
                    // Only a worker samples Windows. Neither the producer nor an urgent draw waits for that call.
                    q.load.checking = true;
                    let paused = q.load.sampled.is_some() && q.load.slots == 0;
                    drop(q);
                    let slots = free_slots(self.most_ahead[0].max(AHEAD_BESIDE));
                    if slots == Some(0) && !paused {
                        tracing::warn!("PC renderer: pausing pipeline warmup under critical memory pressure");
                    } else if slots.is_none() {
                        static WARNED: std::sync::Once = std::sync::Once::new();
                        WARNED.call_once(|| tracing::warn!("PC renderer: cannot query free memory, limiting pipeline warmup"));
                    }
                    q = lock(&self.queues);
                    q.load.update(Instant::now(), slots);
                    if !q.now.is_empty() {
                        self.work.notify_one();
                    }
                    continue;
                }
                limit = limit.min(q.load.slots);
                if limit == 0 {
                    // Even with no active worker, retry a critical-memory pause. NOW still wakes us immediately.
                    q = self.work.wait_timeout(q, LoadBudget::INTERVAL).unwrap_or_else(PoisonError::into_inner).0;
                    continue;
                }
            }
            if q.at_ahead < limit && let Some(made) = q.ahead.pop_front() {
                // A promoted request can still have an entry here. Don't change priority or register a maker for a completed claim.
                if self.options.schedule && made.asked.load(Ordering::Acquire) == BEGUN {
                    continue;
                }
                q.at_ahead += 1;
                if loading && q.at_ahead > self.most_ahead[0] && self.options.timing {
                    self.restore.boosted.fetch_max(q.at_ahead as u64, Ordering::Relaxed);
                }
                // The screen or memory budget can change with thousands already queued and no more pushes.
                if loading && q.at_ahead < limit && !q.ahead.is_empty() {
                    self.work.notify_one();
                }
                return Some((made, true));
            }
            q = self.work.wait(q).unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn make_one(&self, made: &Arc<Made>, ahead: bool) {
        let Some(recipe) = made.recipe.as_ref().filter(|_| made.begin(ahead)) else { return };
        let active = self.making.fetch_add(1, Ordering::AcqRel) + 1;
        if self.options.timing {
            self.restore.peak.fetch_max(active, Ordering::Relaxed);
        }
        let (began, at_work) = (Instant::now(), AtWork::now());
        let mut hit = Hit::default();
        // (A panic, whatever it were, must not leave a draw waiting for ever.)
        let make = || recipe.make(self, &mut hit);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(make)).unwrap_or_else(|_| Err("its making panicked".to_owned()));
        let micros = began.elapsed().as_micros() as u64;
        if crate::journal::is_on() && !ahead && began.elapsed() >= LONG {
            crate::journal::program_waited(&recipe.programs, result.as_ref().ok().map(|made| made.1), began.elapsed(), at_work.share());
        }
        if !ahead && began.elapsed() >= LONG && self.long.fetch_add(1, Ordering::AcqRel) < TOLD {
            let from = match &result {
                Ok((_, true)) => "from disk",
                Ok(_) => "compiled",
                Err(_) => "refused",
            };
            tracing::info!("PC renderer: {}: a draw waited {:.0} ms for it ({from}); its thread was at work for {:.0} % of that", recipe.programs, micros as f64 / 1000.0, at_work.share());
        }
        // Only what a draw waited for: many threads at the driver at once are slower for other reasons.
        let work = (!ahead && matches!(result, Ok((_, true)))).then(|| (hit.name, worked(micros, at_work.share())));
        match &result {
            Ok((_, false)) => slow::spent(On::Compiled, began.elapsed()),
            Ok(_) if began.elapsed() >= LONG && at_work.share() < 50.0 => slow::spent(On::Stood, began.elapsed()),
            _ => {}
        }
        let result = result.map(|(state, from_disk)| {
            if from_disk {
                if self.options.timing {
                    self.restore.record(hit, micros);
                }
                self.from_disk.fetch_add(1, Ordering::AcqRel);
                self.from_disk_micros.fetch_add(micros, Ordering::AcqRel);
            }
            state
        });
        self.micros.fetch_add(micros, Ordering::AcqRel);
        self.longest_micros.fetch_max(micros, Ordering::AcqRel);
        let there = result.is_ok();
        // (Its second state is made beside the first, before the pipeline is said to be there: a dispatch that waits for the first waits for
        // both, and none ever meets the first alone. Without it the first does for both.)
        let plain = if there && made.plain {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| recipe.plain(self))).ok().flatten()
        } else {
            None
        };
        if there { &self.made } else { &self.failed }.fetch_add(1, Ordering::AcqRel);
        self.making.fetch_sub(1, Ordering::AcqRel);
        made.finish_with(result, plain);
        if there {
            lock(&self.there).push(made.clone());
        }
        // (Behind the draw's back: this may write a file.)
        if let Some((name, work)) = work {
            super::finished::loaded(name, work);
        }
    }
}

/// How long a thread was at work that took so many microseconds, `share` of a hundred of them running ([`AtWork::share`]).
fn worked(micros: u64, share: f64) -> Duration {
    Duration::from_micros((micros as f64 * share.clamp(0.0, 100.0) / 100.0) as u64)
}

/// The existing "from disk" timer covers all of Recipe::make, including shader selection and the D3D12 call.
/// Count phases only for accepted blobs. A refused blob and the ensuing compile still count as a miss.
#[derive(Default)]
struct Hit {
    /// What the blob is kept as.
    name: super::compiled::Name,
    read: u64,
    driver: u64,
    bytes: u64,
}

#[derive(Default)]
struct Restore {
    setup: AtomicU64,
    read: AtomicU64,
    driver: AtomicU64,
    bytes: AtomicU64,
    max_setup: AtomicU64,
    max_read: AtomicU64,
    max_driver: AtomicU64,
    peak: AtomicU64,
    boosted: AtomicU64,
    backlog: AtomicU64,
    layouts: AtomicU64,
}

impl Restore {
    fn record(&self, hit: Hit, total: u64) {
        let setup = total.saturating_sub(hit.read + hit.driver);
        self.setup.fetch_add(setup, Ordering::Relaxed);
        self.max_setup.fetch_max(setup, Ordering::Relaxed);
        self.read.fetch_add(hit.read, Ordering::Relaxed);
        self.driver.fetch_add(hit.driver, Ordering::Relaxed);
        self.bytes.fetch_add(hit.bytes, Ordering::Relaxed);
        self.max_read.fetch_max(hit.read, Ordering::Relaxed);
        self.max_driver.fetch_max(hit.driver, Ordering::Relaxed);
    }
}

/// How much of a time a thread has been running, by the processor's own count.
struct AtWork {
    thread: u64,
    clock: u64,
}

impl AtWork {
    fn now() -> AtWork {
        let mut thread = 0;
        // SAFETY: this thread's own count, and a counter every x64 processor has.
        unsafe {
            QueryThreadCycleTime(GetCurrentThread().0, &mut thread);
            AtWork { thread, clock: std::arch::x86_64::_rdtsc() }
        }
    }

    /// Of a hundred.
    fn share(&self) -> f64 {
        let now = AtWork::now();
        100.0 * now.thread.wrapping_sub(self.thread) as f64 / now.clock.wrapping_sub(self.clock).max(1) as f64
    }
}

/// What has to be done of a pipeline before a draw can have it in no time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Missing {
    Nothing,
    /// The first half is kept ([`Compiled`]), the other is not there for this program ([`Finished`]).
    Rest,
    Whole,
    /// The driver's compiler crashes on it ([`Broken`]): nobody makes it.
    Never,
}

/// The pack and device are fixed for a scan. No graphics states or driver
/// objects are copied into the pair cache. A quad without a pixel shader has
/// its own key too (the embedded mask).
pub(super) type PairKey = ([Option<u64>; 4], u8, bool);

pub(super) fn pair_key(of: &Pipeline, quad: bool) -> PairKey {
    ([of.compute, of.mesh, of.vertex, of.pixel], of.form, quad)
}

#[path = "../journal/taps/pipelines.rs"]
mod tap;

struct Resolved {
    programs: Programs,
    first: Code,
    pixel: Option<Taken>,
    alternate: Option<Code>,
    trims: bool,
    trimmed: OnceLock<Option<meshtrim::Trimmed>>,
    rect_stage: OnceLock<Result<&'static [u8], String>>,
    #[cfg(test)]
    trim_calls: AtomicUsize,
    #[cfg(test)]
    stage_calls: AtomicUsize,
}

impl Resolved {
    /// The selected (possibly packed or joined) containers and process-wide trim
    /// settings are fixed. A cache hit during the scan never needs the rewrite.
    fn codes(&self) -> (&[u8], Option<&[u8]>) {
        let pixel = self.pixel.as_deref();
        let trim = || {
            #[cfg(test)]
            self.trim_calls.fetch_add(1, Ordering::Relaxed);
            meshtrim::trim(&self.first, pixel?)
        };
        if self.trims && let Some([mesh, pixel]) = self.trimmed.get_or_init(trim).as_deref() {
            return (mesh, Some(pixel));
        }
        (&self.first, pixel)
    }
}

#[derive(Clone, Copy)]
enum Codes<'a> {
    Direct { first: &'a [u8], pixel: Option<&'a [u8]>, trim: Option<bool> },
    Scanned(&'a Resolved),
}

type PairCell = Arc<OnceLock<Result<Arc<Resolved>, String>>>;

#[derive(Default)]
pub(super) struct Scan {
    pairs: RwLock<HashMap<PairKey, PairCell>>,
}

/// Only missing descriptions need this ticket. The original graphics state
/// stays in the wanted list until the driver actually needs it.
pub(super) struct Prepared {
    pair: Arc<Resolved>,
    signature: ID3D12RootSignature,
    rectangles: Rectangles,
    /// What the preparation goes by, as [`Pipelines::missing`] has it: the first state's name and what is missing of it, or the second
    /// state's where the first is there and that one is not.
    pub(super) name: Name,
    alternate: bool,
    pub(super) missing: Missing,
    /// The first state's own name, and what is missing of it.
    first: (Name, Missing),
    /// The second state ([`plain_for`]) where it is missing: its name, its program, what is missing of it.
    plain: Option<(Name, Code, Missing)>,
}

impl Scan {
    fn pair(&self, pack: &Pack, of: &Pipeline, quad: bool) -> Result<Arc<Resolved>, String> {
        // Validate each description even if a valid sibling populated the cell.
        if let Some(why) = super::guard::leaves_out([of.compute, of.mesh, of.vertex, of.pixel].into_iter().flatten()) {
            return Err(why.into());
        }
        if of.graphics.is_none() && of.compute.is_none() {
            return Err("a description that is neither a compute program nor one first program with its graphics state".into());
        }
        let key = pair_key(of, quad);
        let found = self.pairs.read().unwrap_or_else(PoisonError::into_inner).get(&key).cloned();
        let cell = found.unwrap_or_else(|| self.pairs.write().unwrap_or_else(PoisonError::into_inner).entry(key).or_default().clone());
        cell.get_or_init(|| {
            let programs = Programs::of(pack, of, quad)?;
            let (first, pixel) = programs.code(pack).map_err(|why| format!("{programs}: {why}"))?;
            let alternate = programs.alternate(pack, &first, pixel.as_deref());
            let trims = programs.trims(&first, pixel.as_deref());
            Ok(Arc::new(Resolved {
                programs, first, pixel, alternate, trims, trimmed: OnceLock::new(), rect_stage: OnceLock::new(),
                #[cfg(test)]
                trim_calls: AtomicUsize::new(0),
                #[cfg(test)]
                stage_calls: AtomicUsize::new(0),
            }))
        }).clone()
    }

    pub(super) fn check(&self, pipelines: &Pipelines, of: &Pipeline, quad: bool) -> Result<Option<Prepared>, String> {
        let s = &*pipelines.shared;
        let compiled = s.compiled.as_ref().ok_or("there is no place to keep pipelines")?;
        let pair = self.pair(&s.pack, of, quad)?;
        let description = with_key_of(of, quad, s.listed(of), |key| compiled::name(NAMELESS, key));
        let (layout, rectangles, base) = s.parts(of, quad, &pair.programs, Some(description))?;
        let (name, _) = Recipe::variant_of(base, rectangles, &pair.first, pair.pixel.as_deref(), pair.trims, Some(&pair));
        let alternate = pair.alternate.as_ref().map(|code| compiled::name(name, mark(code))).filter(|&key| layout.lasting && compiled.has(key));
        let name = alternate.unwrap_or(name);
        let missing = Recipe::missing_for(layout.lasting, name, compiled, s.finished.get(), s.broken.get());
        // Its second state, where it has one and that is not kept yet. (Without this the first start of the game compiled it: one pipeline
        // "written" in play instead of ahead of time.)
        let plain = plain_for(&pair.programs, &s.pack, base, rectangles)
            .map(|(name, code)| (name, code, Recipe::missing_for(layout.lasting, name, compiled, s.finished.get(), s.broken.get())))
            .filter(|(.., of)| !matches!(of, Missing::Nothing | Missing::Never));
        let first = (name, missing);
        let (name, missing) = match &plain {
            Some((name, _, of)) if missing == Missing::Nothing => (*name, *of),
            _ => (name, missing),
        };
        Ok((missing != Missing::Nothing).then(|| Prepared {
            pair, signature: layout.signature.clone(), rectangles, name, alternate: alternate.is_some(), missing, first, plain,
        }))
    }
}

impl Prepared {
    /// Use the selected pack entries, including joined, packed and alternate
    /// forms, without running the lazy mesh rewrite or looking up the pair again.
    pub(super) fn shader_bytes(&self) -> usize {
        if self.alternate && let Some(code) = &self.pair.alternate {
            return code.len();
        }
        self.pair.first.len() + self.pair.pixel.as_deref().map_or(0, <[u8]>::len)
    }

    pub(super) fn keep(&self, pipelines: &Pipelines, of: &Pipeline, quad: bool) -> Result<bool, String> {
        self.keep_told(pipelines, of, quad, &mut |_, _| {})
    }

    pub(super) fn keep_told(&self, pipelines: &Pipelines, of: &Pipeline, quad: bool, begins: &mut dyn FnMut(Name, &dyn std::fmt::Display)) -> Result<bool, String> {
        let s = &*pipelines.shared;
        let compiled = s.compiled.as_ref().ok_or("there is no place to keep pipelines")?;
        let pair = &self.pair;
        let listed = s.listed(of);
        let recipe = Recipe {
            programs: pair.programs.clone(), signature: self.signature.clone(), rectangles: self.rectangles,
            graphics: of.graphics.as_ref().map(|g| s.state_of(g, quad, listed)), listed,
            name: self.first.0, lasting: true, reserve_stream: s.options.stream,
        };
        let mut asked = None;
        let mut make = |codes: Codes<'_>, name, missing| {
            if matches!(missing, Missing::Nothing | Missing::Never) {
                return Ok(false);
            }
            begins(*asked.get_or_insert(name), &pair.programs);
            recipe.keep_selected(pipelines, compiled, codes, name, missing)
        };
        let (name, missing) = self.first;
        let first = if self.alternate {
            let code = pair.alternate.as_ref().ok_or_else(|| format!("{}: missing selected alternate", pair.programs))?;
            make(Codes::Direct { first: code, pixel: None, trim: Some(false) }, name, missing).map_err(|why| format!("{}: alternate: {why}", pair.programs))?
        } else {
            let made = make(Codes::Scanned(pair), name, missing);
            let other = pair.alternate.as_ref().map(|code| (compiled::name(name, mark(code)), code));
            recipe.retry(&s.device, name, other, made, |code, key| {
                let missing = recipe.missing(key, compiled, s.finished.get(), s.broken.get());
                make(Codes::Direct { first: code, pixel: None, trim: Some(false) }, key, missing)
            })?
        };
        // Its second state, where that is missing, as [`Recipe::keep`] makes it: told by its own name, so that a driver that crashes on it has
        // this one left out and not the first.
        let Some((name, code, missing)) = &self.plain else { return Ok(first) };
        begins(*name, &pair.programs);
        Ok(recipe.keep_selected(pipelines, compiled, Codes::Direct { first: code, pixel: None, trim: Some(false) }, *name, *missing)? || first)
    }
}

/// A pipeline made for [`super::trial`]: how long that took, and what the driver was given for it, if anything.
pub(super) struct Trial {
    pub name: Name,
    pub programs: String,
    pub took: Duration,
    pub given: Option<Vec<u8>>,
    pub state: Option<ID3D12PipelineState>,
}

/// What the driver has to keep of a pipeline, as it is now.
pub(super) fn blob(state: &ID3D12PipelineState) -> Option<Vec<u8>> {
    // SAFETY: a plain question; the bytes are copied while the blob lives.
    unsafe {
        let blob = state.GetCachedBlob().ok()?;
        Some(std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()).to_vec())
    }
}

/// One program of a pipeline.
#[derive(Clone)]
struct Shader {
    stage: Stage,
    hash: u64,
    code: Code,
    bindings: Arc<Bindings>,
}

#[derive(Clone)]
enum Pixel {
    None,
    Of(Shader),
    /// [`QUAD_MASK_SHADER`].
    MaskAlone,
}

#[derive(Clone)]
struct Programs {
    first: Shader,
    pixel: Pixel,
    /// Whether they are asked for as they run as a rule: only then may they be packed.
    usual: bool,
}

/// The scheduling estimate for a seed without a scan ticket. A changed swap
/// file can invalidate the estimate. The ordinary keep still reports errors.
pub(super) fn shader_bytes(pack: &Pack, of: &Pipeline, quad: bool) -> usize {
    let Ok(programs) = Programs::of(pack, of, quad) else { return 0 };
    programs.first.code.len() + match programs.pixel {
        Pixel::None => 0,
        Pixel::Of(p) => p.code.len(),
        Pixel::MaskAlone => QUAD_MASK_SHADER.len(),
    }
}

/// By name, for a message.
impl std::fmt::Display for Programs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {:016x}", super::pack::name(self.first.stage), self.first.hash)?;
        match &self.pixel {
            Pixel::None => Ok(()),
            Pixel::Of(p) => write!(f, " with {} {:016x}", super::pack::name(p.stage), p.hash),
            Pixel::MaskAlone => f.write_str(" with the quad mask alone"),
        }
    }
}

impl Programs {
    fn of(pack: &Pack, p: &Pipeline, quad: bool) -> Result<Self, String> {
        let (stage, hash) = match (p.compute, p.mesh, p.vertex) {
            (Some(h), None, None) if p.pixel.is_none() => (Stage::Compute, h),
            (None, Some(h), None) if p.graphics.is_some() => (Stage::Mesh, h),
            (None, None, Some(h)) if p.graphics.is_some() => (Stage::Vertex, h),
            _ => return Err("a description that is neither a compute program nor one first program with its graphics state".to_owned()),
        };
        let shader = |stage, hash| {
            let program = match p.form {
                0 => pack.program(hash, stage),
                super::pack::FINE_HAIR if p.graphics.is_some() => match (hash, stage) {
                    (super::pack::STRANDS, Stage::Vertex) | (super::pack::HAIR_BLUR, Stage::Pixel) =>
                        pack.second(hash, stage, p.form).ok_or_else(|| "missing fine hair program".to_string())?,
                    _ => pack.program(hash, stage),
                },
                // (Of a draw's programs only one is ours as a rule: the other is the title's in any case.)
                super::pack::TITLES if p.graphics.is_some() => pack.second(hash, stage, super::pack::TITLES).unwrap_or_else(|| pack.program(hash, stage)),
                form => pack.second(hash, stage, form).unwrap_or_else(|| Err(format!("no form {form} of {} program {hash:016x} in the pack", super::pack::name(stage)))),
            };
            program.map(|p| Shader { stage, hash, code: p.code, bindings: p.bindings })
        };
        let pixel = match p.pixel {
            Some(h) => Pixel::Of(shader(if quad { Stage::Quad } else { Stage::Pixel }, h)?),
            None if quad => Pixel::MaskAlone,
            None => Pixel::None,
        };
        Ok(Self { first: shader(stage, hash)?, pixel, usual: p.form == 0 })
    }

    fn trims(&self, first: &[u8], pixel: Option<&[u8]>) -> bool {
        self.first.stage == Stage::Mesh && pixel.is_some_and(|pixel| meshtrim::may(first, pixel))
    }

    fn alternate(&self, pack: &Pack, first: &Code, pixel: Option<&[u8]>) -> Option<Code> {
        let of = &self.first;
        if self.usual && of.stage == Stage::Compute && !of.bindings.reno4 && pixel.is_none() && !super::parts::may_pair(Some(of.hash)) {
            pack.alternate(of.hash, of.stage, first)
        } else {
            None
        }
    }

    /// The code of the first program and of the pixel program, in forms that fit each other: with their 16-bit values packed if the card then holds
    /// more groups of the mesh program at a time ([`meshtrim`]).
    fn code(&self, pack: &Pack) -> Result<(Code, Option<Taken>), String> {
        let (first, pixel) = self.unpacked(pack)?;
        let packed = || {
            let (Pixel::Of(of), Some(Taken::Of(pixel))) = (&self.pixel, &pixel) else { return None };
            if !self.usual || self.first.stage != Stage::Mesh || !meshtrim::packs(&first, pixel) {
                return None;
            }
            let room = meshtrim::room(&first, pixel);
            let ((mesh, mesh_ours), (taken, pixel_ours)) = (pack.packed_with_kind(self.first.hash, Stage::Mesh)?, pack.packed_with_kind(of.hash, of.stage)?);
            if meshtrim::keeps_ours() && keeps_native(room, first.is_builtin_native() && !mesh_ours, pixel.is_builtin_native() && !pixel_ours) {
                return None;
            }
            let fits = values::misfit(&values::handed_on(&mesh).ok()?, &values::taken(&taken).ok()?, true).is_none();
            (fits && meshtrim::room(&mesh, &taken) > room).then_some((mesh, Some(Taken::Of(taken))))
        };
        Ok(packed().unwrap_or((first, pixel)))
    }

    /// The code of the first program and of the pixel program, in the forms that fit each other. An error says what does not.
    fn unpacked(&self, pack: &Pack) -> Result<(Code, Option<Taken>), String> {
        let first = &self.first;
        let mesh = first.stage == Stage::Mesh;
        let pixel = match &self.pixel {
            Pixel::None => return Ok((first.code.clone(), None)),
            Pixel::Of(p) => Taken::Of(p.code.clone()),
            Pixel::MaskAlone => Taken::MaskAlone,
        };
        let Some(why) = values::misfit(&values::handed_on(&first.code)?, &values::taken(&pixel)?, mesh) else {
            return Ok((first.code.clone(), Some(pixel)));
        };
        // A mesh program that hands on too much for its usual form: the one joined with this pixel program.
        let forms = if mesh { joined::of(pack, first.hash) } else { Vec::new() };
        if forms.is_empty() {
            return Err(why);
        }
        let Pixel::Of(p) = &self.pixel else { return Err(why) };
        let pixel = pack.joined(p.hash, p.stage).unwrap_or_else(|| p.code.clone());
        let taken = values::taken(&pixel)?;
        // (One joined with another may fit it too, and hands on values nobody takes: its own has the fewest.)
        let mut own: Option<(usize, Code)> = None;
        for code in forms {
            let handed = values::handed_on(&code)?;
            if values::misfit(&handed, &taken, true).is_none() && own.as_ref().is_none_or(|o| handed.len() < o.0) {
                own = Some((handed.len(), code));
            }
        }
        own.map(|(_, code)| (code, Some(Taken::Of(pixel)))).ok_or_else(|| format!("no joined form of the mesh program fits; its usual form: {why}"))
    }
}

/// The packed form of a pair takes the place of both programs. Where one of them is a program of ours in the usual form and the pack has only the plain
/// translation packed (form 3), that gives our program up for a little more room; with room for three groups and more of the mesh program that was
/// slower (the terrain's pair `df4b2c77`/`d9fcb8a4` and five more). So such a pair stays as it is. `lost_*`: that stage's is ours, and its packed form
/// is not.
fn keeps_native(room: Option<u32>, lost_mesh: bool, lost_pixel: bool) -> bool {
    room.is_some_and(|room| room >= 3) && (lost_mesh || lost_pixel)
}

#[cfg(test)]
mod keeps_native_tests {
    use super::keeps_native;

    #[test]
    fn a_pair_keeps_our_program_only_where_it_has_room_and_would_lose_it() {
        // Room for three groups and more, and one stage's is ours with only the plain translation packed.
        assert!(keeps_native(Some(3), true, true) && keeps_native(Some(3), false, true) && keeps_native(Some(4), true, false));
        // Both packed forms are ours, or neither stage's usual form is: packed as before.
        assert!(!keeps_native(Some(3), false, false) && !keeps_native(Some(6), false, false));
        // Too little room (the vehicles' pairs), or none known: the packed form is worth more than our program.
        assert!(!keeps_native(Some(2), true, true) && !keeps_native(Some(1), true, false) && !keeps_native(None, true, true));
    }
}

/// The pixel program's code.
enum Taken {
    Of(Code),
    MaskAlone,
}

impl std::ops::Deref for Taken {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Self::Of(code) => code,
            Self::MaskAlone => QUAD_MASK_SHADER,
        }
    }
}

/// What a pipeline state is made of.
struct Recipe {
    signature: ID3D12RootSignature,
    programs: Programs,
    rectangles: Rectangles,
    /// As the card takes it ([`Shared::state_of`]). None for a compute program.
    graphics: Option<Graphics>,
    /// The list sets its depth bias.
    listed: bool,
    /// A name for the description and the root signature; with those of the codes it is what the pipeline is kept under.
    name: Name,
    /// What is compiled in one run is of use in the next ([`sampler_places`]).
    lasting: bool,
    reserve_stream: bool,
}

impl Recipe {
    /// Darner a16566f and cd1ef4b (GPL-3.0-or-later). Retry a refused program once, on a live device, with the same bindings.
    /// A successful alternate is remembered in the driver-specific cache under both shader digests. An old pack PSO alone must
    /// never take precedence over a newly fixed shader. Never substitute a different dispatch convention or a special form.
    fn with_code<T>(
        &self, device: &ID3D12Device2, pack: &Pack, compiled: Option<&Compiled>,
        mut make: impl FnMut(&[u8], Option<&[u8]>, Name, bool) -> Result<T, String>,
    ) -> Result<T, String> {
        let programs = &self.programs;
        let (first, pixel) = programs.code(pack).map_err(|why| format!("{programs}: {why}"))?;
        let pixel = pixel.as_deref();
        let (name, trims) = self.variant(&first, pixel);
        let other = programs.alternate(pack, &first, pixel).map(|code| (compiled::name(name, mark(&code)), code));
        if let Some((key, code)) = &other
            && self.lasting && compiled.is_some_and(|kept| kept.has(*key))
        {
            return make(code, None, *key, false).map_err(|why| format!("{programs}: alternate: {why}"));
        }
        self.retry(device, name, other.as_ref().map(|(key, code)| (*key, code)), make(&first, pixel, name, trims), |code, key| make(code, None, key, false))
    }

    fn retry<T>(&self, device: &ID3D12Device2, name: Name, other: Option<(Name, &Code)>, made: Result<T, String>,
        make: impl FnOnce(&Code, Name) -> Result<T, String>) -> Result<T, String> {
        let programs = &self.programs;
        made.or_else(|why| {
            // SAFETY: this only queries the device. A removed device refuses every program.
            let Some((key, code)) = other.filter(|_| unsafe { device.GetDeviceRemovedReason() }.is_ok()) else {
                return Err(format!("{programs}: {why}"));
            };
            tracing::warn!("PC renderer: {programs}: {why}; trying its alternate ({name:032x})");
            make(code, key).map_err(|second| format!("{programs}: {why}; alternate: {second}"))
        })
    }

    /// The pipeline, and whether the driver had made it before and only had to be given that back.
    fn make(&self, shared: &Shared, hit: &mut Hit) -> Result<(ID3D12PipelineState, bool), String> {
        let device = &shared.device;
        let broken = shared.broken.get();
        let mut left_out = None;
        let made = self.with_code(device, &shared.pack, shared.compiled.as_ref(), |first, pixel, name, trims| {
            // (That is no refusal: its alternate was not tried before play either, and what crashes here ends the game.)
            if self.lasting && broken.is_some_and(|b| b.has(name)) {
                left_out = Some(name);
                return Ok(None);
            }
            let Some(compiled) = shared.compiled.as_ref().filter(|_| self.lasting) else { return Ok(Some((self.make_of(device, first, pixel, None)?, false))) };
            // Compiled::get drops its index lock before reading and validating. Borrow its Vec directly for the synchronous driver call.
            let timed = || shared.options.timing.then(Instant::now);
            let read = timed();
            if let Some(blob) = compiled.get(name) {
                hit.name = name;
                if let Some(start) = read {
                    hit.read = start.elapsed().as_micros() as u64;
                    hit.bytes = blob.len() as u64;
                }
                let trim = shared.options.trim.then_some(trims);
                let state = self.described(Codes::Direct { first, pixel, trim }, Some(&blob), |desc| {
                    let start = timed();
                    // SAFETY: described keeps all subobjects, codes and the verified blob live until this returns.
                    let result = unsafe { super::guard::pipeline(device, desc, &self.programs) };
                    if let Some(start) = start {
                        hit.driver = start.elapsed().as_micros() as u64;
                    }
                    result
                });
                if let Ok(state) = state {
                    return Ok(Some((state, true)));
                }
                compiled.refused();
            }
            self.compile(device, first, pixel, compiled, name).map(|state| Some((state, false)))
        })?;
        made.ok_or_else(|| format!("{}: this driver's compiler crashes on it, so it is left out ({:032x})", self.programs, left_out.unwrap_or_default()))
    }

    /// `finished`: none where nobody knows what Windows has; then what is kept is all there is.
    fn missing(&self, name: Name, compiled: &Compiled, finished: Option<&Finished>, broken: Option<&Broken>) -> Missing {
        Self::missing_for(self.lasting, name, compiled, finished, broken)
    }

    fn missing_for(lasting: bool, name: Name, compiled: &Compiled, finished: Option<&Finished>, broken: Option<&Broken>) -> Missing {
        match (compiled.has(name), finished.is_none_or(|f| f.has(name))) {
            _ if !lasting => Missing::Nothing,
            _ if broken.is_some_and(|b| b.has(name)) => Missing::Never,
            (true, true) => Missing::Nothing,
            (true, false) => Missing::Rest,
            (false, _) => Missing::Whole,
        }
    }

    /// Has the driver do what is missing. `Ok(false)`: nothing was, or it never will be made.
    fn keep(&self, pipelines: &Pipelines, compiled: &Compiled, begins: &mut dyn FnMut(Name, &dyn std::fmt::Display)) -> Result<bool, String> {
        let s = &pipelines.shared;
        // (Its alternate goes by the same name here: whichever of the two is crashed on, both are left out.)
        let mut asked = None;
        let first = self.with_code(&s.device, &s.pack, Some(compiled), |first, pixel, name, _| {
            let missing = self.missing(name, compiled, s.finished.get(), s.broken.get());
            if matches!(missing, Missing::Nothing | Missing::Never) {
                return Ok(false);
            }
            begins(*asked.get_or_insert(name), &self.programs);
            self.keep_selected(pipelines, compiled, Codes::Direct { first, pixel, trim: None }, name, missing)
        })?;
        // Its second state, where it has one ([`Self::plain_of`]): kept like the first, so that the game compiles neither.
        let Some((name, code)) = self.plain_of(&s.pack) else { return Ok(first) };
        let missing = self.missing(name, compiled, s.finished.get(), s.broken.get());
        if matches!(missing, Missing::Nothing | Missing::Never) {
            return Ok(first);
        }
        // (Told by its own name: a driver that crashes on this one is to have this one left out, and the first state made.)
        begins(name, &self.programs);
        Ok(self.keep_selected(pipelines, compiled, Codes::Direct { first: &code, pixel: None, trim: None }, name, missing)? || first)
    }

    fn keep_selected(&self, pipelines: &Pipelines, compiled: &Compiled, codes: Codes<'_>, name: Name, missing: Missing) -> Result<bool, String> {
        if matches!(missing, Missing::Nothing | Missing::Never) {
            return Ok(false);
        }
        let make = |before: Option<&[u8]>| {
            #[cfg(test)]
            super::broken::tests::crash_on_purpose(&self.programs);
            // SAFETY: described keeps the selected programs and the blob live through the call.
            self.described(codes, before, |desc| unsafe { super::guard::pipeline(pipelines.device(), desc, &self.programs) })
        };
        // (One that waits to be written cannot be read yet: it has only just been compiled.)
        let half = if missing == Missing::Rest { compiled.get(name) } else { None };
        if let Some(state) = half.as_deref().and_then(|bytes| make(Some(bytes)).ok()) {
            pipelines.release_temporary(state);
        } else {
            drop(half);
            // Copy the blob before handing off the last COM reference, and do
            // both before a full bounded writer queue can block this worker.
            let state = make(None)?;
            if let Some(bytes) = blob(&state) {
                pipelines.release_temporary(state);
                compiled.put(name, bytes);
            }
        }
        pipelines.shared.finished.get().inspect(|f| f.add(name));
        Ok(true)
    }

    fn compile(&self, device: &ID3D12Device2, first: &[u8], pixel: Option<&[u8]>, compiled: &Compiled, name: Name) -> Result<ID3D12PipelineState, String> {
        let state = self.make_of(device, first, pixel, None)?;
        if let Some(blob) = blob(&state) {
            compiled.put(name, blob);
        }
        Ok(state)
    }

    /// The program of ours that a second state of this pipeline is made with ([`Pack::plain`]), and the name that state is kept under. None: it has
    /// one state, like nearly all.
    fn plain_of(&self, pack: &Pack) -> Option<(Name, Code)> {
        plain_for(&self.programs, pack, self.name, self.rectangles)
    }

    /// The second state ([`Made::plain_state`]): from what is kept of it, else compiled and kept. None also where it cannot be made: then the first
    /// state does for both, which is only slower.
    fn plain(&self, shared: &Shared) -> Option<ID3D12PipelineState> {
        let (name, code) = self.plain_of(&shared.pack)?;
        if self.lasting && shared.broken.get().is_some_and(|b| b.has(name)) {
            return None;
        }
        let device = &shared.device;
        let made = match shared.compiled.as_ref().filter(|_| self.lasting) {
            Some(compiled) => {
                let kept = compiled.get(name).and_then(|blob| {
                    let state = self.make_of(device, &code, None, Some(&blob)).ok();
                    if state.is_none() {
                        compiled.refused();
                    }
                    state
                });
                kept.map_or_else(|| self.compile(device, &code, None, compiled, name), Ok)
            }
            None => self.make_of(device, &code, None, None),
        };
        made.inspect_err(|why| tracing::warn!("PC renderer: {}: no second state with the program of ours: {why}", self.programs)).ok()
    }

    fn name_with(&self, first: &[u8], pixel: Option<&[u8]>) -> Name {
        self.variant(first, pixel).0
    }

    /// The name and the trim decision must refer to the exact same selected (possibly joined or packed) code.
    fn variant(&self, first: &[u8], pixel: Option<&[u8]>) -> (Name, bool) {
        Self::variant_of(self.name, self.rectangles, first, pixel, self.trims(first, pixel), None)
    }

    fn variant_of(base: Name, rectangles: Rectangles, first: &[u8], pixel: Option<&[u8]>, trims: bool, pair: Option<&Resolved>) -> (Name, bool) {
        let name = compiled::name(base, mark(first));
        let name = pixel.map_or(name, |p| compiled::name(name, mark(p)));
        // (What is left out of the two follows from them, and need not be worked out to know the name.)
        let name = if trims { compiled::name(name, meshtrim::version()) } else { name };
        // (The stage between them is ours, and may change from one version of this program to the next.)
        let between = rectangles.stage(first, pair).ok().flatten();
        (between.map_or(name, |stage| compiled::name(name, mark(stage))), trims)
    }

    /// Whether the mesh program hands on so much that is not read that the card would hold more of its groups without ([`meshtrim`]).
    fn trims(&self, first: &[u8], pixel: Option<&[u8]>) -> bool {
        self.programs.trims(first, pixel)
    }

    /// The pipeline state with these two codes for the programs, and what the driver made of it before, if that is known.
    fn make_of(&self, device: &ID3D12Device2, first: &[u8], pixel: Option<&[u8]>, before: Option<&[u8]>) -> Result<ID3D12PipelineState, String> {
        #[cfg(test)]
        super::broken::tests::crash_on_purpose(&self.programs);
        // SAFETY: a description that is whole while this is asked.
        self.described(Codes::Direct { first, pixel, trim: None }, before, |desc| unsafe { super::guard::pipeline(device, desc, &self.programs) })
    }

    /// Has `make` make it by its description.
    fn described<F>(&self, codes: Codes<'_>, before: Option<&[u8]>, make: F) -> Result<ID3D12PipelineState, String>
    where
        F: FnOnce(&D3D12_PIPELINE_STATE_STREAM_DESC) -> windows::core::Result<ID3D12PipelineState>,
    {
        let trimmed;
        let ((first, pixel), pair) = match codes {
            Codes::Scanned(pair) => (pair.codes(), Some(pair)),
            Codes::Direct { first, pixel, trim } => {
                trimmed = pixel.filter(|_| trim.unwrap_or_else(|| self.trims(first, pixel))).and_then(|pixel| meshtrim::trim(first, pixel));
                let codes = trimmed.as_deref().map_or((first, pixel), |[first, pixel]| (first, Some(pixel)));
                (codes, None)
            }
        };
        // Take the storage out for the synchronous call, including on reentry. Never retain pointers to
        // a previous recipe or blob as live elements. Stream::add zeroes each part again, including padding.
        thread_local! {
            static SCRATCH: std::cell::Cell<(Stream, Vec<D3D12_INPUT_ELEMENT_DESC>)> = const {
                std::cell::Cell::new((Stream(Vec::new()), Vec::new()))
            };
        }
        let (mut stream, mut inputs) = if self.reserve_stream { SCRATCH.take() } else { Default::default() };
        if self.reserve_stream {
            stream.0.reserve(if self.graphics.is_some() { 88 + usize::from(self.listed) } else { 8 });
        }
        stream.add(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE, self.signature.as_raw());
        if let Some(b) = before {
            let blob = D3D12_CACHED_PIPELINE_STATE { pCachedBlob: b.as_ptr().cast(), CachedBlobSizeInBytes: b.len() };
            stream.add(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_CACHED_PSO, blob);
        }
        let first_is = match self.programs.first.stage {
            Stage::Compute => D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_CS,
            Stage::Mesh => D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_MS,
            _ => D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_VS,
        };
        stream.add(first_is, bytecode(first));
        // (What the stream points at besides the codes lives until the pipeline is made.)
        if let Some(g) = &self.graphics {
            if let Some(pixel) = pixel {
                stream.add(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PS, bytecode(pixel));
            }
            if let Some(stage) = self.rectangles.stage(first, pair)? {
                stream.add(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_GS, bytecode(stage));
            }
            if self.programs.first.stage == Stage::Vertex {
                inputs.extend(g.inputs.iter().map(element));
                stream.add(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_INPUT_LAYOUT, D3D12_INPUT_LAYOUT_DESC { pInputElementDescs: inputs.as_ptr(), NumElements: inputs.len() as u32 });
                stream.add(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_IB_STRIP_CUT_VALUE, g.strip_cut);
            }
            stream.add(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_BLEND, g.blend);
            stream.add(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_MASK, g.sample_mask);
            stream.add(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RASTERIZER, g.rasterizer);
            // (The newer of the two forms: it alone has the test against depth bounds.)
            stream.add(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL1, g.depth);
            stream.add(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PRIMITIVE_TOPOLOGY, D3D12_PRIMITIVE_TOPOLOGY_TYPE(g.topology));
            stream.add(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS, g.targets);
            stream.add(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL_FORMAT, g.depth_format);
            stream.add(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_DESC, g.samples);
            if self.listed {
                stream.add(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_FLAGS, D3D12_PIPELINE_STATE_FLAG_DYNAMIC_DEPTH_BIAS);
            }
        }
        let desc = D3D12_PIPELINE_STATE_STREAM_DESC { SizeInBytes: size_of_val(&stream.0[..]), pPipelineStateSubobjectStream: stream.0.as_mut_ptr().cast() };
        // (Whole parts in the layout the call asks for; what they point at, code, names, elements and the root signature, lives on until after it.)
        let made = make(&desc);
        if self.reserve_stream {
            stream.0.clear();
            inputs.clear();
            SCRATCH.set((stream, inputs));
        }
        made.map_err(|e| format!("the card refuses it: {e}"))
    }
}

/// What tells one program's code from every other: the sum a container has in it of all the rest. (One without is taken whole.)
fn mark(code: &[u8]) -> &[u8] {
    match code.get(4..20) {
        Some(sum) if sum.iter().any(|&b| b != 0) => sum,
        _ => code,
    }
}

fn bytecode(code: &[u8]) -> D3D12_SHADER_BYTECODE {
    D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() }
}

fn element(i: &Input) -> D3D12_INPUT_ELEMENT_DESC {
    D3D12_INPUT_ELEMENT_DESC {
        SemanticName: PCSTR(i.name.as_ptr()),
        SemanticIndex: i.index,
        Format: i.format,
        InputSlot: i.slot,
        AlignedByteOffset: i.offset,
        InputSlotClass: if i.per_instance { D3D12_INPUT_CLASSIFICATION_PER_INSTANCE_DATA } else { D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA },
        InstanceDataStepRate: i.step,
    }
}

/// A pipeline state stream: one part after the other, each its type and then its value, each part at a multiple of eight bytes.
#[derive(Default)]
struct Stream(Vec<u64>);

impl Stream {
    fn add<T: Copy>(&mut self, kind: D3D12_PIPELINE_STATE_SUBOBJECT_TYPE, value: T) {
        #[repr(C, align(8))]
        struct Part<T>(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE, T);
        const { assert!(align_of::<Part<T>>() == 8) }
        let at = self.0.len();
        self.0.resize(at + size_of::<Part<T>>() / 8, 0);
        // SAFETY: the room just made, of the part's size (a multiple of its alignment) and aligned as it is. (Each on its own: what lies
        // between the two stays nought.)
        unsafe {
            let part = self.0.as_mut_ptr().add(at).cast::<Part<T>>();
            (&raw mut (*part).0).write(kind);
            (&raw mut (*part).1).write(value);
        }
    }
}

fn whole_numbers(f: DXGI_FORMAT) -> bool {
    matches!(
        f,
        DXGI_FORMAT_R32G32B32A32_UINT
            | DXGI_FORMAT_R32G32B32A32_SINT
            | DXGI_FORMAT_R32G32B32_UINT
            | DXGI_FORMAT_R32G32B32_SINT
            | DXGI_FORMAT_R16G16B16A16_UINT
            | DXGI_FORMAT_R16G16B16A16_SINT
            | DXGI_FORMAT_R32G32_UINT
            | DXGI_FORMAT_R32G32_SINT
            | DXGI_FORMAT_R10G10B10A2_UINT
            | DXGI_FORMAT_R8G8B8A8_UINT
            | DXGI_FORMAT_R8G8B8A8_SINT
            | DXGI_FORMAT_R16G16_UINT
            | DXGI_FORMAT_R16G16_SINT
            | DXGI_FORMAT_R32_UINT
            | DXGI_FORMAT_R32_SINT
            | DXGI_FORMAT_R8G8_UINT
            | DXGI_FORMAT_R8G8_SINT
            | DXGI_FORMAT_R16_UINT
            | DXGI_FORMAT_R16_SINT
            | DXGI_FORMAT_R8_UINT
            | DXGI_FORMAT_R8_SINT
    )
}

/// The engine's blend state as D3D12 takes it. It refuses two things the console passes over:
///
/// * blending enabled for a target of whole numbers. The console writes such a target as it is; so do we, and the others keep their state;
/// * the pixel program's second output as a blend factor (`SRC1`) while a target behind the only one has blending enabled.
fn blend(engine: &D3D12_BLEND_DESC, targets: &D3D12_RT_FORMAT_ARRAY) -> D3D12_BLEND_DESC {
    let mut out = *engine;
    if !out.IndependentBlendEnable.as_bool() {
        out.RenderTarget = [engine.RenderTarget[0]; 8];
    }
    let used = targets.NumRenderTargets.min(8) as usize;
    let whole = |i: &usize| whole_numbers(targets.RTFormats[*i]) && out.RenderTarget[*i].BlendEnable.as_bool();
    let unblended: Vec<usize> = (0..used).filter(whole).collect();
    let first = &out.RenderTarget[0];
    let second_output = |f| matches!(f, D3D12_BLEND_SRC1_COLOR | D3D12_BLEND_INV_SRC1_COLOR | D3D12_BLEND_SRC1_ALPHA | D3D12_BLEND_INV_SRC1_ALPHA);
    let two_outputs = first.BlendEnable.as_bool() && [first.SrcBlend, first.DestBlend, first.SrcBlendAlpha, first.DestBlendAlpha].into_iter().any(second_output);
    if !unblended.is_empty() {
        out.IndependentBlendEnable = true.into();
        for i in unblended {
            out.RenderTarget[i].BlendEnable = false.into();
        }
    } else if !engine.IndependentBlendEnable.as_bool() {
        return *engine;
    } else if used == 1 && two_outputs {
        for t in &mut out.RenderTarget[1..] {
            t.BlendEnable = false.into();
        }
    }
    out
}

/// Everything a pipeline is made of, in bytes: the same bytes are the same pipeline. The structures are taken apart without a rest, so
/// that a field added to one of them is missed here by the compiler and not by the game.
#[cfg(test)]
pub(super) fn key(p: &Pipeline, quad: bool) -> Vec<u8> {
    key_of(p, quad, false)
}

/// `listed`: the key of all that differ in their depth bias alone, which is no other pipeline's.
fn key_of(p: &Pipeline, quad: bool, listed: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(if p.graphics.is_some() { 1024 } else { 38 });
    write_key(p, quad, listed, &mut out);
    out
}

/// Lookups and the drawn list need the same bytes, and only for the duration of the lookup.
pub(super) fn with_key<T>(p: &Pipeline, quad: bool, read: impl FnOnce(&[u8]) -> T) -> T {
    with_key_of(p, quad, false, read)
}

fn with_key_of<T>(p: &Pipeline, quad: bool, listed: bool, read: impl FnOnce(&[u8]) -> T) -> T {
    thread_local! {
        static KEY_BUF: RefCell<Vec<u8>> = RefCell::new(Vec::with_capacity(1024));
    }
    KEY_BUF.with_borrow_mut(|buf| {
        write_key(p, quad, listed, buf);
        read(buf)
    })
}

pub(super) fn key_into(p: &Pipeline, quad: bool, out: &mut Vec<u8>) {
    write_key(p, quad, false, out);
}

fn write_key(p: &Pipeline, quad: bool, listed: bool, out: &mut Vec<u8>) {
    /// Beside the number of forced samples, which is 16 at the most.
    const LISTED: u32 = 1 << 31;
    out.clear();
    let Pipeline { compute, mesh, vertex, pixel, graphics, form } = p;
    out.push(u8::from(quad));
    for program in [compute, mesh, vertex, pixel] {
        out.push(u8::from(program.is_some()));
        out.extend(program.unwrap_or(0).to_le_bytes());
    }
    // (Only another form than the usual: what is kept on disk has its name from this.)
    out.extend((*form != 0).then_some(*form));
    let Some(g) = graphics else { return };
    let Graphics { blend, sample_mask, rasterizer, depth, inputs, strip_cut, topology, targets, depth_format, samples } = g;
    let mut w = |words: &[u32]| words.iter().for_each(|w| out.extend(w.to_le_bytes()));

    let D3D12_BLEND_DESC { AlphaToCoverageEnable, IndependentBlendEnable, RenderTarget } = blend;
    w(&[AlphaToCoverageEnable.0 as u32, IndependentBlendEnable.0 as u32]);
    for t in RenderTarget {
        let D3D12_RENDER_TARGET_BLEND_DESC { BlendEnable, LogicOpEnable, SrcBlend, DestBlend, BlendOp, SrcBlendAlpha, DestBlendAlpha, BlendOpAlpha, LogicOp, RenderTargetWriteMask } = *t;
        w(&[BlendEnable.0, LogicOpEnable.0, SrcBlend.0, DestBlend.0, BlendOp.0, SrcBlendAlpha.0, DestBlendAlpha.0, BlendOpAlpha.0, LogicOp.0, i32::from(RenderTargetWriteMask)].map(|v| v as u32));
    }
    // (All ones for a quad pipeline, whatever the engine's says: see the module's notes.)
    w(&[if quad { u32::MAX } else { *sample_mask }]);
    let D3D12_RASTERIZER_DESC {
        FillMode,
        CullMode,
        FrontCounterClockwise,
        DepthBias,
        DepthBiasClamp,
        SlopeScaledDepthBias,
        DepthClipEnable,
        MultisampleEnable,
        AntialiasedLineEnable,
        ForcedSampleCount,
        ConservativeRaster,
    } = if listed { list_bias::without(*rasterizer) } else { *rasterizer };
    // (In our steps: what is on disk of a pipeline with another bias is not this one's.)
    let bias = depth_bias(*depth_format, DepthBias);
    w(&[FillMode.0, CullMode.0, FrontCounterClockwise.0, bias, DepthClipEnable.0, MultisampleEnable.0, AntialiasedLineEnable.0, ConservativeRaster.0].map(|v| v as u32));
    w(&[DepthBiasClamp.to_bits(), SlopeScaledDepthBias.to_bits(), if listed { ForcedSampleCount | LISTED } else { ForcedSampleCount }]);
    let D3D12_DEPTH_STENCIL_DESC1 { DepthEnable, DepthWriteMask, DepthFunc, StencilEnable, StencilReadMask, StencilWriteMask, FrontFace, BackFace, DepthBoundsTestEnable } = *depth;
    w(&[DepthEnable.0, DepthWriteMask.0, DepthFunc.0, StencilEnable.0, i32::from(StencilReadMask), i32::from(StencilWriteMask), DepthBoundsTestEnable.0].map(|v| v as u32));
    for face in [FrontFace, BackFace] {
        let D3D12_DEPTH_STENCILOP_DESC { StencilFailOp, StencilDepthFailOp, StencilPassOp, StencilFunc } = face;
        w(&[StencilFailOp.0, StencilDepthFailOp.0, StencilPassOp.0, StencilFunc.0].map(|v| v as u32));
    }
    let D3D12_RT_FORMAT_ARRAY { RTFormats, NumRenderTargets } = *targets;
    w(&RTFormats.map(|f| f.0 as u32));
    let DXGI_SAMPLE_DESC { Count, Quality } = *samples;
    w(&[NumRenderTargets, depth_format.0 as u32, strip_cut.0 as u32, *topology as u32, Count, Quality]);
    for i in inputs {
        let Input { name, index, format, slot, offset, per_instance, step } = i;
        w(&[name.len() as u32, *index, format.0 as u32, *slot, *offset, u32::from(*per_instance), *step]);
        name.chunks(4).for_each(|c| w(&[c.iter().fold(0, |n, &b| n << 8 | u32::from(b))]));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;

    use super::super::bindings::tests::{Data, MESH, PIXEL, VERTEX};
    use super::super::created::{self, plain as state};
    use super::super::pack::tests::{pack, real};
    use super::super::plan::WordsAt;
    use super::*;
    use crate::d3d::tests::{complaints, device};
    use crate::d3d::tests::{buffer, mapped, transition};
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory4};

    // -------------------------------------------------------------------
    // Without a card.
    // -------------------------------------------------------------------

    /// Replay the startup lists without updating a user's history or driver cache.
    #[test]
    #[ignore = "TEQUILA_TEST_PACK, TEQUILA_TEST_LIST, TEQUILA_TEST_DRAWN and D3D12"]
    fn pipeline_eh_catalog_and_first_demand() {
        use super::super::{ahead, preload, prepare};
        use crate::engine::pipeline_eh::unreachable_ui;
        let path = std::path::PathBuf::from(std::env::var_os("TEQUILA_TEST_DRAWN").unwrap());
        let pack = Arc::new(Pack::open(&real()).unwrap());
        let mut all = created::pipelines(&created::real()).unwrap();
        assert_eq!(all.iter().filter(|p| unreachable_ui(p, false)).count(), 25 * 33 + 40);
        all.extend(created::pipelines(&path.with_file_name("created.bin")).unwrap_or_default());
        all.extend(prepare::met(&pack).cloned());
        let mut named = ahead::met_in(&std::fs::read(path).unwrap());
        let history = named.len();
        let frequent = ahead::often(ahead::OFTEN, &all, &named);
        named.extend(frequent);
        named.extend(ahead::rest_of_compute(prepare::alone(&pack), &named));
        assert!(!named.iter().any(|(p, quad)| unreachable_ui(p, *quad)));
        let fill = preload::likely(all, named.clone(), 14336 - named.len());
        let began = Instant::now();
        let deferred: Vec<_> = fill.iter().filter(|(p, quad)| unreachable_ui(p, *quad)).collect();
        println!("history {history}, named {}, fill {}, unreachable {}, filter {:?}", named.len(), fill.len(), deferred.len(), began.elapsed());
        assert!(!deferred.is_empty());

        // No driver workers until the test explicitly consumes the demand.
        let device = device().unwrap();
        let pipelines = Pipelines::new(&device, pack, 0).unwrap();
        let (of, quad) = deferred[0];
        let ahead = std::thread::scope(|scope| {
            std::thread::Builder::new().name("pc-ahead".into()).spawn_scoped(scope, || pipelines.prepare(of, *quad)).unwrap().join().unwrap()
        });
        let enabled = std::env::var_os("LARP_PIPELINE_EH").is_none() || larp_core::switch::on("LARP_PIPELINE_EH");
        assert_eq!(pipelines.stats().waiting, u64::from(!enabled));
        assert_eq!(ahead.asked.load(Ordering::Acquire), if enabled { NOT_ASKED } else { AHEAD });
        for _ in 0..2 {
            assert!(Arc::ptr_eq(&ahead, &pipelines.get(of, *quad)));
        }
        assert_eq!(pipelines.stats().waiting, 1);
        let (made, background) = pipelines.shared.next(|| true).unwrap();
        assert!(!background && Arc::ptr_eq(&ahead, &made));
        pipelines.shared.make_one(&made, background);
        assert!(made.state().is_some(), "{:?}", made.failed());
        assert_eq!((pipelines.stats().made, pipelines.stats().waiting), (1, 0));
    }

    /// What the pipelines the engine creates and no list has are like: how they differ from those of the list with the same programs.
    /// (`TEQUILA_TEST_KEPT`: folders of runs with `;` between.)
    #[test]
    #[ignore = "needs the pack's list and the folder a run of the game kept"]
    fn what_no_list_has_beside_what_it_has() {
        let programs = |p: &Pipeline| (p.compute, p.mesh, p.vertex, p.pixel);
        let mut listed: HashMap<_, Vec<Pipeline>> = HashMap::new();
        for p in created::pipelines(&real().with_extension("pipelines")).unwrap() {
            listed.entry(programs(&p)).or_default().push(p);
        }
        let fields = |g: &Graphics| {
            let n = g.targets.NumRenderTargets as usize;
            let formats: Vec<_> = g.targets.RTFormats[..n.min(8)].iter().map(|f| f.0).collect();
            [
                ("blend", format!("{:?}", g.blend)), ("mask", g.sample_mask.to_string()), ("rasterizer", format!("{:?}", g.rasterizer)),
                ("depth state", format!("{:?}", g.depth)), ("topology", g.topology.to_string()), ("targets", format!("{formats:?}")),
                ("depth", g.depth_format.0.to_string()), ("samples", format!("{:?}", g.samples)), ("inputs", g.inputs.len().to_string()),
            ]
        };
        for folder in std::env::var("TEQUILA_TEST_KEPT").expect("the folder of a run").split(';') {
            let own = created::pipelines(&std::path::Path::new(folder).join("created.bin")).unwrap_or_default();
            let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
            for p in &own {
                let Some(others) = listed.get(&programs(p)) else {
                    *kinds.entry(format!("programs nobody listed together (compute {}, mesh {}, pixel {})", p.compute.is_some(), p.mesh.is_some(), p.pixel.is_some())).or_default() += 1;
                    continue;
                };
                let Some(g) = &p.graphics else { continue };
                let mine = fields(g);
                let differ = |o: &Pipeline| -> Vec<String> {
                    let theirs = fields(o.graphics.as_ref().unwrap());
                    mine.iter().zip(theirs).filter(|(a, b)| a.1 != b.1).map(|(a, b)| if a.1.len() + b.1.len() < 90 { format!("{}: {} -> {}", a.0, b.1, a.1) } else { a.0.into() }).collect()
                };
                let least = others.iter().map(differ).min_by_key(Vec::len).unwrap();
                *kinds.entry(least.join("; ")).or_default() += 1;
            }
            println!("{folder}: {} of its own: {kinds:#?}", own.len());
        }
    }

    /// What every name on this PC's disk belongs to, and what a preparation does not have (`TEQUILA_TEST_KEPT`: the folder of a run, only read;
    /// `TEQUILA_TEST_PACK`).
    #[test]
    #[ignore = "needs the pack, its list and the folder a run of the game kept"]
    fn what_is_on_disk_and_what_a_preparation_has() {
        use super::super::ahead::{OFTEN, Wanted, in_order, may_fade, met_in, often};
        use super::super::programs::without_depth;
        use std::collections::HashSet;
        let folder = std::path::PathBuf::from(std::env::var("TEQUILA_TEST_KEPT").expect("the folder of a run"));
        let list = std::fs::read(folder.join(compiled::LIST)).expect("the list of what is kept");
        let disk: HashSet<Name> = list[compiled::HEAD..].chunks_exact(48).map(|e| Name::from_le_bytes(e[..16].try_into().unwrap())).collect();
        let gpu = crate::render::testgpu::Gpu::get().expect("a card");
        let mut pipelines = Pipelines::new(&gpu.device, Arc::new(Pack::open(&real()).unwrap()), 0).unwrap();
        let mut listed = created::pipelines(&real().with_extension("pipelines")).unwrap();
        let of_pack = listed.len();
        listed.extend(created::pipelines(&folder.join("created.bin")).unwrap_or_default());
        let drawn = met_in(&std::fs::read(folder.join("drawn.bin")).unwrap());
        println!("{} names on disk; {of_pack} descriptions in the pack's list, {} in this PC's own, {} drawn with, {} often", disk.len(), listed.len() - of_pack, drawn.len(), OFTEN.len() / 16);
        let names = |pipelines: &Pipelines, all: &[Wanted]| -> Vec<Option<Name>> {
            let threads = std::thread::available_parallelism().unwrap().get();
            std::thread::scope(|s| {
                let parts: Vec<_> = all.chunks(all.len().div_ceil(threads).max(1)).map(|some| s.spawn(|| {
                    some.iter().map(|(of, quad)| {
                        let shared = &pipelines.shared;
                        let recipe = shared.recipe(of, *quad).ok()?.1;
                        recipe.with_code(&shared.device, &shared.pack, None, |_, _, name, _| Ok(name)).ok()
                    }).collect::<Vec<_>>()
                })).collect();
                parts.into_iter().flat_map(|p| p.join().unwrap()).collect()
            })
        };
        let others = often(OFTEN, &listed, &drawn);
        let order = in_order(listed.clone(), [drawn.clone(), others].concat());
        let mut tiers = [0; 5];
        order.iter().for_each(|o| tiers[usize::from(o.0)] += 1);
        let wanted: Vec<Wanted> = order.into_iter().map(|o| o.1).collect();
        let prepared: HashSet<Name> = names(&pipelines, &wanted).into_iter().flatten().collect();
        println!("a preparation has {} forms {tiers:?} with {} names; {} of them are on disk", wanted.len(), prepared.len(), prepared.intersection(&disk).count());
        let mut rest: HashSet<Name> = disk.difference(&prepared).copied().collect();
        println!("{} on disk are not among them", rest.len());
        let graphics: Vec<_> = listed.iter().filter(|p| p.graphics.is_some()).cloned().collect();
        let quads: Vec<Wanted> = graphics.iter().filter(|p| !may_fade(p)).map(|p| (p.clone(), true)).collect();
        let no_depth: Vec<Wanted> = graphics.iter().filter_map(without_depth).flat_map(|p| [(p.clone(), false), (p, true)]).collect();
        for (what, all) in [("without depth", &no_depth), ("the mask on what is not of the world", &quads)] {
            let before = rest.len();
            let mut from: BTreeMap<String, usize> = BTreeMap::new();
            for (name, (of, quad)) in names(&pipelines, all).into_iter().zip(all) {
                if name.is_some_and(|n| rest.remove(&n)) {
                    let g = of.graphics.as_ref().unwrap();
                    let targets: Vec<_> = g.targets.RTFormats[..g.targets.NumRenderTargets as usize].iter().map(|f| f.0).collect();
                    *from.entry(format!("mesh {} pixel {} targets {targets:?} quad {quad}", of.mesh.is_some(), of.pixel.is_some())).or_default() += 1;
                }
            }
            println!("{what}: {} forms explain {}: {from:#?}", all.len(), before - rest.len());
        }
        // Without our own programs in the place of the pack's: what another version of this program compiled.
        // SAFETY: a test on its own, before the next pack reads it.
        unsafe { std::env::set_var("LARP_PC_NATIVE_SHADERS", "0") };
        pipelines = Pipelines::new(&gpu.device, Arc::new(Pack::open(&real()).unwrap()), 0).unwrap();
        let of_pack: HashSet<Name> = names(&pipelines, &wanted).into_iter().flatten().collect();
        let before = rest.len();
        rest.retain(|n| !of_pack.contains(n));
        println!("{} are the same pipelines with the pack's own programs, {} with those of other versions of ours", before - rest.len(), rest.len());
        // (Written one behind the other: where in the file they lie says when they came.)
        let mut at = [0; 10];
        let all = (list.len() - compiled::HEAD) / 48;
        list[compiled::HEAD..].chunks_exact(48).enumerate().filter(|(_, e)| rest.contains(&Name::from_le_bytes(e[..16].try_into().unwrap()))).for_each(|(i, _)| at[i * 10 / all] += 1);
        println!("by tenths of the file: {at:?}");
    }

    #[test]
    fn what_is_wanted_in_a_moment_goes_before_what_is_made_ahead() {
        let Some(device) = device() else { return };
        // (No threads: nothing is taken.)
        let pack = pack("next", &[7u64, 8, 9].map(|hash| (hash, 3, 0, Data::of(super::super::bindings::tests::COMPUTE).written(), b"a program".to_vec())));
        let pipelines = Pipelines::new(&device, Arc::new(pack), 0).unwrap();
        let [a, b, c] = [7, 8, 9].map(|hash| Pipeline::compute(hash, 0));
        let asked = [pipelines.prepare(&a, false), pipelines.prepare(&b, false), pipelines.prepare_next(&c, false)];
        assert!(asked.iter().all(|m| m.failed().is_none()), "{:?}", asked[0].failed());
        let order: Vec<_> = lock(&pipelines.shared.queues).ahead.iter().map(|m| m.name).collect();
        assert_eq!(order, [2, 0, 1].map(|i| asked[i].name));
        // A draw's own goes before all of them.
        pipelines.get(&b, false);
        assert!(pipelines.shared.next(|| true).is_some_and(|(made, ahead)| Arc::ptr_eq(&made, &asked[1]) && !ahead));
        // Recorders already holding the same entry promote it just once.
        for _ in 0..2 {
            pipelines.request_again(&asked[0], &a, false);
        }
        let queues = lock(&pipelines.shared.queues);
        assert_eq!(queues.now.len(), 1);
        assert!(Arc::ptr_eq(&queues.now[0], &asked[0]));
    }

    #[test]
    fn partition_selects_the_same_oldest_states_including_ties_and_short_lists() {
        for count in [0, 1, 17, 256, 10_327] {
            let idle: Vec<_> = (0..count).map(|i| (((i * 73) % 31) as u32, i)).collect();
            let mut sorted = idle.clone();
            sorted.sort_unstable();
            for over in [0, 1, 16, 255, 256, count, count + 1] {
                let mut input = idle.clone();
                let mut selected = oldest(&mut input, over).to_vec();
                selected.sort_unstable();
                assert_eq!(selected, &sorted[..over.min(count)]);
            }
        }
    }

    #[test]
    fn concurrent_misses_publish_one_pipeline_and_hits_reuse_the_key() {
        let all = RwLock::default();
        let of = described(1, Some(2), state());
        let expected = key(&of, false);
        let barrier = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            let workers: Vec<_> = (0..8).map(|_| scope.spawn(|| {
                let made = find_or_describe(&all, &of, false, false, true, |name| {
                    barrier.wait();
                    assert_eq!(name, with_key(&of, false, |bytes| compiled::name(NAMELESS, bytes)));
                    Made::refused("test".into(), name)
                });
                assert!(Arc::ptr_eq(&made, &all.read().unwrap()[expected.as_slice()]));
            })).collect();
            for worker in workers {
                worker.join().unwrap();
            }
        });
        let first = with_key(&of, false, |bytes| bytes.as_ptr());
        for shared in [true, false] {
            let hit = find_or_describe(&all, &of, false, false, shared, |_| panic!("already present"));
            assert!(Arc::ptr_eq(&hit, &all.read().unwrap()[expected.as_slice()]));
        }
        with_key(&of, true, |bytes| {
            assert_eq!(bytes.as_ptr(), first);
            assert_eq!(bytes, key(&of, true));
            assert!(!all.read().unwrap().contains_key(bytes));
        });
    }

    #[test]
    fn the_player_says_how_many_threads_make_them() {
        assert_eq!(["low", "Medium", "high", "max", "3", "99", "0", "x"].map(|v| super::threads_by(v, 24)), [Some(6), Some(12), Some(18), Some(24), Some(3), Some(32), Some(1), None]);
        assert_eq!(["low", "med", "high", "full"].map(|v| super::threads_by(v, 2)), [Some(1), Some(2), Some(2), Some(2)]);
        // One stays for what a draw waits for.
        assert_eq!([(18, None), (18, Some(3)), (4, Some(9)), (3, None)].map(|(all, asked)| super::most_ahead(all, asked, false)), [[2, 17], [3, 17], [3, 3], [1, 2]]);
        assert_eq!([(1, None), (2, Some(1))].map(|(all, asked)| super::most_ahead(all, asked, false)), [[usize::MAX; 2], [1, usize::MAX]]);
    }

    #[test]
    fn the_first_world_frame_ends_the_startup_boost_even_with_a_stale_loading_screen() {
        let mut options = Options::new(12, None);
        options.pace = true;
        options.load_processors = 16;
        options.burst = false;
        let pool = most_ahead(12, None, true);
        assert_eq!(options.ahead_limit(pool, 6004, false, false, true), (8, true));
        assert_eq!(options.ahead_limit(pool, 6004, false, true, true), (1, false));
        options.burst = true;
        assert_eq!(options.ahead_limit(pool, 6004, false, true, true), (1, false));
        assert_eq!(options.ahead_limit(pool, 6004, true, true, false), (11, true));
        assert_eq!(most_ahead(12, Some(3), true), [3, 11]);
        assert_eq!(most_ahead(2, None, true), [1, 1]);
        assert_eq!(most_ahead(1, None, true), [1, 1]);
        options.pace = false;
        options.burst = false;
        let pool = most_ahead(12, None, false);
        assert_eq!(options.ahead_limit(pool, 6004, false, true, true), (11, true));
        assert_eq!(options.ahead_limit(pool, 6004, false, true, false), (2, false));
    }

    #[test]
    fn a_worker_cannot_claim_a_promoted_job_at_background_priority() {
        assert_eq!(worker_priority(true), THREAD_PRIORITY_BELOW_NORMAL);
        assert_eq!(worker_priority(false), THREAD_PRIORITY_ABOVE_NORMAL);
        let made = Made::new(Arc::new(Plan { slot_entries: Vec::new(), slot_index: Default::default(), system: None, reno4: None, stages: Vec::new(), dwords: 0 }), None, Rectangles::No, None, NAMELESS);
        made.asked.store(AHEAD, Ordering::Release);
        // The background worker has popped the job, but the draw raises it before begin().
        assert_eq!(made.asked.fetch_max(NOW, Ordering::AcqRel), AHEAD);
        assert!(!made.begin(true));
        assert_eq!(made.since.load(Ordering::Acquire), 0);
        assert!(made.begin(false));
        assert!(!made.begin(true) && !made.begin(false));
    }

    #[test]
    fn a_loading_backlog_yields_to_play_and_reserves_a_draw_worker() {
        let pool = most_ahead(18, None, false);
        assert_eq!(loading_limit(pool, 24, 4374, true), 17);
        assert_eq!(loading_limit(pool, 24, 4374, false), AHEAD_BESIDE);
        assert_eq!(loading_limit(pool, 0, 4374, true), AHEAD_BESIDE);
        assert_eq!(loading_limit(pool, 8, 4374, true), 6);
        assert_eq!(loading_limit(pool, 4, 4374, true), 2);
        assert_eq!([128, 64, 32, 16, 1].map(|n| loading_limit(pool, 24, n, true)), [16, 8, 4, 2, 2]);
        assert_eq!(loading_limit(most_ahead(2, None, false), 24, 4374, true), usize::MAX);
    }

    #[test]
    fn loading_obeys_commit_and_ram_and_recovers_gradually() {
        const G: u64 = 1 << 30;
        for ram in [8, 16] {
            assert_eq!(load_slots(ram * G, 32 * G, ram * G, AHEAD_BESIDE), AHEAD_BESIDE);
            assert_eq!(load_slots(ram * G, 32 * G, ram * G, most_ahead(12, None, true)[0].max(AHEAD_BESIDE)), AHEAD_BESIDE);
            assert_eq!(load_slots(ram * G, 32 * G, ram * G, most_ahead(3, None, false)[0]), 1);
        }
        let slots = |commit, ram| load_slots(32 * G, commit, ram, AHEAD_BESIDE);
        assert_eq!(slots(5 * G, 20 * G), 3);
        assert_eq!(slots(20 * G, 4 * G), 3);
        assert_eq!(slots(3 * G, 2 * G), 1);
        assert_eq!(slots(G - 1, 20 * G), 0);
        assert_eq!(slots(20 * G, G / 2 - 1), 0);
        let mut load = LoadBudget::default();
        let now = Instant::now();
        load.update(now, Some(17));
        assert_eq!(load.slots, 17);
        load.update(now, Some(0));
        load.update(now, None);
        load.update(now, Some(17));
        assert_eq!(load.slots, 0);
        load.update(now + Duration::from_millis(500), Some(17));
        assert_eq!(load.slots, 1);
    }

    #[test]
    fn a_single_wake_fills_the_available_loading_slots_and_leaves_room_for_now() {
        let (Some(device), Some(pack)) = (device(), small_pack("load-slots")) else { return };
        let mut pipelines = Pipelines::new(&device, pack, 0).unwrap();
        let shared = Arc::get_mut(&mut pipelines.shared).unwrap();
        shared.most_ahead = most_ahead(6, None, true);
        shared.options.load_processors = 8;
        shared.options.burst = false;
        let with_mask = |sample_mask| described(V_TRIANGLE, None, Graphics { sample_mask, ..depth_alone() });
        for n in 0..80 {
            pipelines.prepare(&with_mask(n), false);
        }
        let s = &pipelines.shared;
        let (sent, received) = std::sync::mpsc::channel();
        let (ready, waiting) = std::sync::mpsc::channel();
        // Stop each claimant before any driver work. Give only the first one a wake after a memory pause.
        lock(&s.queues).hurries = true;
        for _ in 0..6 {
            let (s, sent, ready) = (s.clone(), sent.clone(), ready.clone());
            pipelines.threads.push(std::thread::spawn(move || {
                let q = lock(&s.queues);
                let _ = ready.send(());
                drop(s.work.wait_while(q, |q| !q.over && q.load.sampled.is_none()).unwrap());
                if let Some((_, ahead)) = s.next(|| false) {
                    let _ = sent.send(ahead);
                }
            }));
        }
        for _ in 0..6 {
            waiting.recv_timeout(Duration::from_secs(5)).expect("a parked worker");
        }
        lock(&s.queues).load.update(Instant::now() + Duration::from_secs(10), Some(5));
        s.work.notify_one();
        let next = || received.recv_timeout(Duration::from_secs(5)).expect("an available worker");
        for _ in 0..5 {
            assert!(next());
        }
        assert_eq!(lock(&s.queues).at_ahead, 5);
        pipelines.get(&with_mask(100), false);
        assert!(!next());
        assert_eq!(complaints(&device), Vec::<String>::new());
    }

    #[test]
    fn the_panel_counts_active_builds_once() {
        let s = Stats { made: 10, gone: 3, making: 2, waiting: 6, ..Stats::default() };
        assert_eq!(s.for_panel(), [7, 2, 6]);
        assert_eq!(Stats { waiting: 1, ..s }.for_panel(), [7, 1, 1]);
        assert_eq!(Stats { waiting: 0, ..s }.for_panel(), [7, 0, 0]);
    }

    fn described(vertex: u64, pixel: Option<u64>, graphics: Graphics) -> Pipeline {
        Pipeline { compute: None, mesh: None, vertex: Some(vertex), pixel, graphics: Some(graphics), form: 0 }
    }

    fn drawing_to(formats: &[DXGI_FORMAT]) -> D3D12_RT_FORMAT_ARRAY {
        let mut a = D3D12_RT_FORMAT_ARRAY { NumRenderTargets: formats.len() as u32, ..Default::default() };
        a.RTFormats[..formats.len()].copy_from_slice(formats);
        a
    }

    #[test]
    fn the_engines_blending_becomes_what_the_card_takes() {
        const COLOUR: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;
        let enabled = |b: &D3D12_BLEND_DESC| b.RenderTarget.map(|t| t.BlendEnable.as_bool());
        let mut b = state().blend;
        // Nothing to change: left as it is, to the last field.
        assert_eq!(blend(&b, &drawing_to(&[COLOUR, DXGI_FORMAT_R8_UINT])), b);
        b.RenderTarget[0].BlendEnable = true.into();
        b.RenderTarget[0].DestBlend = D3D12_BLEND_INV_SRC_ALPHA;
        assert_eq!(blend(&b, &drawing_to(&[COLOUR, COLOUR])), b);
        // One state for all targets, of which the second has whole numbers: each gets its own, blended as before but for that one.
        let out = blend(&b, &drawing_to(&[COLOUR, DXGI_FORMAT_R8_UINT, COLOUR]));
        assert!(out.IndependentBlendEnable.as_bool());
        assert_eq!(enabled(&out)[..3], [true, false, true]);
        assert_eq!(out.RenderTarget[2], b.RenderTarget[0]);
        // Only the targets there are count.
        assert_eq!(blend(&b, &D3D12_RT_FORMAT_ARRAY { NumRenderTargets: 1, ..drawing_to(&[COLOUR, DXGI_FORMAT_R8_UINT]) }), b);
        // A state each: only the one blended into whole numbers changes.
        let mut each = D3D12_BLEND_DESC { IndependentBlendEnable: true.into(), RenderTarget: [b.RenderTarget[0]; 8], ..b };
        assert_eq!(enabled(&blend(&each, &drawing_to(&[DXGI_FORMAT_R32_UINT, COLOUR])))[..3], [false, true, true]);
        // A second output of the pixel program: nothing behind the only target may blend.
        assert_eq!(blend(&each, &drawing_to(&[COLOUR])), each);
        each.RenderTarget[0].DestBlendAlpha = D3D12_BLEND_INV_SRC1_ALPHA;
        assert_eq!(enabled(&blend(&each, &drawing_to(&[COLOUR]))), [true, false, false, false, false, false, false, false]);
        assert_eq!(blend(&each, &drawing_to(&[COLOUR, COLOUR])), each);
    }

    /// Whatever is changed in a description, another pipeline comes of it.
    #[test]
    fn every_part_of_a_description_counts() {
        type Change = fn(&mut Pipeline);
        fn g(p: &mut Pipeline) -> &mut Graphics {
            p.graphics.as_mut().unwrap()
        }
        let changes: &[Change] = &[
            |_| {},
            |p| p.vertex = Some(2),
            |p| (p.mesh, p.vertex) = (p.vertex, None),
            |p| (p.compute, p.vertex) = (p.vertex, None),
            |p| p.pixel = Some(3),
            |p| p.pixel = None,
            |p| p.graphics = None,
            |p| g(p).blend.AlphaToCoverageEnable = true.into(),
            |p| g(p).blend.IndependentBlendEnable = true.into(),
            |p| g(p).blend.RenderTarget[0].BlendEnable = true.into(),
            |p| g(p).blend.RenderTarget[1].BlendEnable = true.into(),
            |p| g(p).blend.RenderTarget[0].LogicOpEnable = true.into(),
            |p| g(p).blend.RenderTarget[0].SrcBlend = D3D12_BLEND_ZERO,
            |p| g(p).blend.RenderTarget[0].DestBlend = D3D12_BLEND_ONE,
            |p| g(p).blend.RenderTarget[0].BlendOp = D3D12_BLEND_OP_MAX,
            |p| g(p).blend.RenderTarget[0].SrcBlendAlpha = D3D12_BLEND_ZERO,
            |p| g(p).blend.RenderTarget[0].DestBlendAlpha = D3D12_BLEND_ONE,
            |p| g(p).blend.RenderTarget[0].BlendOpAlpha = D3D12_BLEND_OP_MAX,
            |p| g(p).blend.RenderTarget[0].LogicOp = D3D12_LOGIC_OP_AND,
            |p| g(p).blend.RenderTarget[0].RenderTargetWriteMask = 7,
            |p| g(p).blend.RenderTarget[7].RenderTargetWriteMask = 7,
            |p| g(p).sample_mask = 1,
            |p| g(p).rasterizer.FillMode = D3D12_FILL_MODE_WIREFRAME,
            |p| g(p).rasterizer.CullMode = D3D12_CULL_MODE_FRONT,
            |p| g(p).rasterizer.FrontCounterClockwise = true.into(),
            |p| g(p).rasterizer.DepthBias = 1,
            |p| g(p).rasterizer.DepthBiasClamp = 1.0,
            |p| g(p).rasterizer.SlopeScaledDepthBias = 1.0,
            |p| g(p).rasterizer.DepthClipEnable = false.into(),
            |p| g(p).rasterizer.MultisampleEnable = true.into(),
            |p| g(p).rasterizer.AntialiasedLineEnable = true.into(),
            |p| g(p).rasterizer.ForcedSampleCount = 1,
            |p| g(p).rasterizer.ConservativeRaster = D3D12_CONSERVATIVE_RASTERIZATION_MODE_ON,
            |p| g(p).depth.DepthEnable = false.into(),
            |p| g(p).depth.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ZERO,
            |p| g(p).depth.DepthFunc = D3D12_COMPARISON_FUNC_GREATER,
            |p| g(p).depth.StencilEnable = true.into(),
            |p| g(p).depth.StencilReadMask = 1,
            |p| g(p).depth.StencilWriteMask = 1,
            |p| g(p).depth.FrontFace.StencilFailOp = D3D12_STENCIL_OP_ZERO,
            |p| g(p).depth.FrontFace.StencilDepthFailOp = D3D12_STENCIL_OP_ZERO,
            |p| g(p).depth.FrontFace.StencilPassOp = D3D12_STENCIL_OP_ZERO,
            |p| g(p).depth.FrontFace.StencilFunc = D3D12_COMPARISON_FUNC_LESS,
            |p| g(p).depth.BackFace.StencilFailOp = D3D12_STENCIL_OP_ZERO,
            |p| g(p).depth.DepthBoundsTestEnable = true.into(),
            |p| g(p).inputs.clear(),
            |p| g(p).inputs[0].name = b"COLOR\0".to_vec(),
            |p| g(p).inputs[0].index = 1,
            |p| g(p).inputs[0].format = DXGI_FORMAT_R32_FLOAT,
            |p| g(p).inputs[0].slot = 1,
            |p| g(p).inputs[0].offset = 4,
            |p| g(p).inputs[0].per_instance = true,
            |p| g(p).inputs[0].step = 1,
            |p| g(p).strip_cut = D3D12_INDEX_BUFFER_STRIP_CUT_VALUE_0xFFFF,
            |p| g(p).topology = TOPOLOGY_RECTANGLES,
            |p| g(p).targets.NumRenderTargets = 1,
            |p| g(p).targets.RTFormats[0] = DXGI_FORMAT_R8_UNORM,
            |p| g(p).depth_format = DXGI_FORMAT_D32_FLOAT,
            |p| g(p).samples.Count = 4,
            |p| g(p).samples.Quality = 1,
        ];
        let base = || {
            let input = Input { name: b"POSITION\0".to_vec(), index: 0, format: DXGI_FORMAT_R32G32_FLOAT, slot: 0, offset: 0, per_instance: false, step: 0 };
            described(1, Some(1), Graphics { inputs: vec![input], ..state() })
        };
        let mut keys: Vec<Vec<u8>> = changes.iter().map(|change| { let mut p = base(); change(&mut p); key(&p, false) }).collect();
        keys.push(key(&base(), true));
        let all = keys.len();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), all);
        assert_eq!(key(&base(), false), key(&base(), false));
        // With the quad mask the sample mask is not the engine's any more.
        let mut other = base();
        g(&mut other).sample_mask = 0b0110;
        assert_eq!(key(&other, true), key(&base(), true));
    }

    #[test]
    fn a_stream_is_laid_out_as_d3d12_reads_it() {
        let mut s = Stream::default();
        s.add(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_MASK, 0xabcd_u32);
        s.add(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_VS, D3D12_SHADER_BYTECODE { pShaderBytecode: 0x1234 as *const _, BytecodeLength: 5 });
        s.add(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS, drawing_to(&[DXGI_FORMAT_R8_UINT]));
        // A word right behind the type; a pointer at the next multiple of eight; nine words and the type are 40 bytes.
        assert_eq!(s.0[..4], [9 | 0xabcd << 32, 1, 0x1234, 5]);
        assert_eq!((s.0[4], s.0[8] >> 32, s.0.len()), (15 | 62 << 32, 1, 9));
    }

    // -------------------------------------------------------------------
    // On this machine's card (skipped where there is none, or no compiler for the small programs).
    // -------------------------------------------------------------------

    const DXC: &str = r"C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\dxc.exe";

    /// What `dxc -dumpbin` says of a program, without what tells one version of the compiler from another: the hash of the bytes, the
    /// compiler's own name and the version of the validator. (The SDK keeps its number, and so [`DXC`] its place, when it gets a newer one.)
    fn listing(code: &[u8]) -> Vec<String> {
        static N: AtomicU64 = AtomicU64::new(0);
        let file = std::env::temp_dir().join(format!("tequila-listing-{}-{}.dxil", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::write(&file, code).unwrap();
        let run = std::process::Command::new(DXC).arg("-dumpbin").arg(&file).output().unwrap();
        std::fs::remove_file(&file).unwrap();
        assert!(run.status.success(), "dxc: {}", String::from_utf8_lossy(&run.stderr));
        let said = String::from_utf8(run.stdout).unwrap();
        // (`!llvm.ident = !{!0}` names the line `!0 = ...`.)
        let named = |of: &str| said.lines().find_map(|l| l.strip_prefix(of)?.strip_prefix(" = !{")?.strip_suffix('}')).map(|n| format!("{n} = "));
        let versions = ["!llvm.ident", "!dx.valver"].map(|of| named(of).expect("the listing has it"));
        let told = |l: &&str| !l.starts_with("; shader hash: ") && !versions.iter().any(|v| l.starts_with(v.as_str()));
        said.lines().filter(told).map(str::to_owned).collect()
    }

    /// A program of the finished programs' registers, compiled here.
    pub(crate) fn compiled(profile: &str, source: &str) -> Option<Vec<u8>> {
        if !Path::new(DXC).exists() {
            eprintln!("skipped: no dxc at {DXC}");
            return None;
        }
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join("tequila_pc_render_test");
        std::fs::create_dir_all(&dir).unwrap();
        let name = format!("{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed));
        let hlsl = dir.join(format!("{name}.hlsl"));
        let dxil = if source == include_str!("../../shaders/quad_mask.hlsl") {
            // The standalone mask has no title program ID. Give its temporary compilation a source hash in its own folder.
            let folder = dir.join(&name);
            std::fs::create_dir_all(&folder).unwrap();
            let hash = &blake3::hash(source.as_bytes()).to_hex()[..16];
            folder.join(format!("{hash}.quad-mask-pixel.dxil"))
        } else {
            dir.join(format!("{name}.dxil"))
        };
        std::fs::write(&hlsl, source).unwrap();
        let run = std::process::Command::new(DXC).args(["-T", profile, "-E", "main", "-Fo"]).arg(&dxil).arg(&hlsl).output().unwrap();
        assert!(run.status.success(), "dxc: {}", String::from_utf8_lossy(&run.stderr));
        let code = std::fs::read(&dxil).unwrap();
        let _ = (std::fs::remove_file(hlsl), std::fs::remove_file(&dxil));
        if let Some(folder) = dxil.parent().filter(|p| *p != dir) {
            let _ = std::fs::remove_dir(folder);
        }
        Some(code)
    }

    /// Three corners of the whole picture (as a triangle: half of it), or one triangle over all of it, at a depth from word 1.
    const CORNERS: &str = "cbuffer W : register(b0) { uint4 w[1]; };
        float4 main(uint n : SV_VertexID) : SV_Position { return float4(n == 2 ? 1 : -1, n == 1 ? -1 : 1, asfloat(w[0].y), 1); }";
    const TRIANGLE: &str = "cbuffer W : register(b0) { uint4 w[1]; };
        float4 main(uint n : SV_VertexID) : SV_Position { return float4(n == 2 ? 3 : -1, n == 1 ? -3 : 1, asfloat(w[0].y), 1); }";
    const MESH_TRIANGLE: &str = "cbuffer W : register(b0) { uint4 w[1]; }; struct V { float4 at : SV_Position; };
        [outputtopology(\"triangle\")] [numthreads(1, 1, 1)] void main(out vertices V v[3], out indices uint3 t[1]) {
            SetMeshOutputCounts(3, 1); t[0] = uint3(0, 1, 2);
            for (uint n = 0; n < 3; ++n) v[n].at = float4(n == 2 ? 3 : -1, n == 1 ? -3 : 1, asfloat(w[0].y), 1); }";
    const TAKES_A_VALUE: &str = "float4 main(float4 at : SV_Position, float2 uv : TEXCOORD0) : SV_Target { return uv.xyxy; }";

    /// Hashes in [`small_pack`].
    const V_CORNERS: u64 = 1;
    const V_TRIANGLE: u64 = 2;
    const M_TRIANGLE: u64 = 3;
    const P_TAKING: u64 = 4;
    /// [`V_TRIANGLE`] with binding data that does not name the words it reads.
    const V_FORGOTTEN: u64 = 5;

    fn small_pack(name: &str) -> Option<Arc<Pack>> {
        // Word 1 from the fourth of the engine's constants at its root parameter 1.
        let depth_word = |stage| Data { words: vec![[1, 1, 0, 3]], ..Data::of(stage) }.written();
        Some(Arc::new(pack(
            name,
            &[
                (V_CORNERS, 1, 0, depth_word(VERTEX), compiled("vs_6_0", CORNERS)?),
                (V_TRIANGLE, 1, 0, depth_word(VERTEX), compiled("vs_6_0", TRIANGLE)?),
                (V_FORGOTTEN, 1, 0, Data::of(VERTEX).written(), compiled("vs_6_0", TRIANGLE)?),
                (M_TRIANGLE, 4, 0, depth_word(MESH), compiled("ms_6_5", MESH_TRIANGLE)?),
                (P_TAKING, 2, 0, Data::of(PIXEL).written(), compiled("ps_6_0", TAKES_A_VALUE)?),
            ],
        )))
    }

    /// Writes depth, whatever is there, with no pixel program and no target.
    fn depth_alone() -> Graphics {
        let mut g = state();
        g.depth.DepthFunc = D3D12_COMPARISON_FUNC_ALWAYS;
        g.rasterizer.CullMode = D3D12_CULL_MODE_NONE;
        g.topology = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE.0;
        g.depth_format = DXGI_FORMAT_D32_FLOAT;
        g
    }

    #[test]
    fn equal_descriptions_are_one_pipeline() {
        let (Some(device), Some(pack)) = (device(), small_pack("equal")) else { return };
        let pipelines = Pipelines::new(&device, pack, 0).unwrap();
        let mut g = depth_alone();
        let a = pipelines.get(&described(V_TRIANGLE, None, g.clone()), false);
        assert!(Arc::ptr_eq(&a, &pipelines.get(&described(V_TRIANGLE, None, g.clone()), false)));
        // Another state is another pipeline over the same signature and plan; the quad mask adds words of its own.
        g.depth.DepthFunc = D3D12_COMPARISON_FUNC_LESS;
        let b = pipelines.prepare(&described(V_TRIANGLE, None, g.clone()), false);
        assert!(!Arc::ptr_eq(&a, &b) && Arc::ptr_eq(&a.plan, &b.plan) && a.signature == b.signature);
        let quad = pipelines.get(&described(V_TRIANGLE, None, g.clone()), true);
        assert!(quad.signature != a.signature);
        assert_eq!(quad.plan.stages[1].words.as_ref().unwrap().from, [(0, Source::QuadMask), (1, Source::Zero)]);
        // The corners are read alike: the same signature, and the same plan.
        let c = pipelines.get(&described(V_CORNERS, None, Graphics { topology: TOPOLOGY_RECTANGLES, ..g }), false);
        assert!(Arc::ptr_eq(&a.plan, &c.plan) && !Arc::ptr_eq(&a, &c));
        assert_eq!((a.rectangles, c.rectangles), (Rectangles::No, Rectangles::GeometryStage));
        assert_eq!(pipelines.stats(), Stats { waiting: 4, signatures: 2, plans: 2, ..Stats::default() });
    }

    #[test]
    fn concurrent_layouts_preserve_root_identity_and_disk_names() {
        let (Some(device), Some(pack)) = (device(), small_pack("parallel-layouts")) else { return };
        let mut pipelines = Pipelines::new(&device, pack, 0).unwrap();
        let options = &mut Arc::get_mut(&mut pipelines.shared).unwrap().options;
        options.layouts = true;
        options.signatures = true;
        options.keys = true;
        let ask = |n| {
            let mut g = depth_alone();
            g.sample_mask = n;
            if n % 2 != 0 {
                g.inputs.push(Input { name: b"POSITION\0".to_vec(), index: 0, format: DXGI_FORMAT_R32G32_FLOAT, slot: 0, offset: 0, per_instance: false, step: 0 });
            }
            let p = described(V_TRIANGLE, None, g);
            let made = pipelines.get(&p, false);
            let (_, recipe) = pipelines.shared.recipe(&p, false).unwrap();
            assert_eq!(made.recipe.as_ref().unwrap().name, recipe.name);
            made
        };
        let made = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..8).map(|i| scope.spawn(move || ask(i))).collect();
            workers.into_iter().map(|worker| worker.join().unwrap()).collect::<Vec<_>>()
        });
        assert_ne!(made[0].signature, made[1].signature);
        for (i, m) in made.iter().enumerate() {
            assert!(Arc::ptr_eq(&m.plan, &made[i % 2].plan));
            assert_eq!(m.signature, made[i % 2].signature);
        }
        assert_eq!((pipelines.stats().signatures, pipelines.stats().plans, pipelines.shared.layouts.read(HashMap::len)), (2, 2, 2));
    }

    #[test]
    fn what_a_draw_wants_is_made_first() {
        let (Some(device), Some(pack)) = (device(), small_pack("order")) else { return };
        let pipelines = Pipelines::new(&device, pack, 0).unwrap();
        let with_mask = |sample_mask| described(V_TRIANGLE, None, Graphics { sample_mask, ..depth_alone() });
        let ahead = [1, 2, 3].map(|n| pipelines.prepare(&with_mask(n), false));
        let wanted = pipelines.get(&with_mask(9), false);
        // One of those asked for ahead is wanted now: it goes behind the other, before the rest, and stands in one queue more.
        assert!(Arc::ptr_eq(&pipelines.get(&with_mask(3), false), &ahead[2]));
        pipelines.get(&with_mask(3), false);
        pipelines.prepare(&with_mask(9), false);
        assert!(pipelines.busy(), "whoever comes behind all of these waits");
        let order: Vec<(Arc<Made>, bool)> = (0..5).map(|_| pipelines.shared.next(|| true).unwrap()).collect();
        for ((made, was_ahead), (want, ahead_too)) in order.iter().zip([(&wanted, false), (&ahead[2], false), (&ahead[0], true), (&ahead[1], true), (&ahead[2], true)]) {
            assert!(Arc::ptr_eq(made, want) && *was_ahead == ahead_too);
            pipelines.shared.make_one(made, *was_ahead);
        }
        // Made once though it came twice.
        let stats = pipelines.stats();
        assert_eq!((stats.made, stats.failed, stats.waiting, pipelines.busy()), (4, 0, 0, false));
        assert!(ahead.iter().all(|m| m.state().is_some()) && lock(&pipelines.shared.queues).now.is_empty());
    }

    /// Memory that gets short is told of once, and again only after there was enough for a while.
    #[test]
    fn a_shortage_begins_once_until_it_is_over() {
        let mut s = Shortage::default();
        assert!(!s.look(0) && !s.look(ROOMY));
        assert!(s.look(ROOMY - 1));
        // (Not again a little above the line, nor when it falls below it from there.)
        assert!(!s.look(ROOMY + (100 << 20)) && !s.look(ROOMY / 4));
        assert!(!s.look(ROOMY + (512 << 20)));
        assert!(s.look(ROOMY / 2));
        assert_eq!((s.times, s.least), (2, Some(ROOMY / 4)));
    }

    #[test]
    fn a_pc_with_more_memory_keeps_more_of_them() {
        // Windows says a little less than there is.
        assert_eq!([8, 16, 32, 64].map(|gb: u64| kept_with((gb << 30) - (900 << 20))), [KEPT, KEPT, 2 * KEPT, 4 * KEPT]);
        assert_eq!([8, 16, 32, 64].map(|gb: u64| roomier(KEPT, (gb << 30) - (900 << 20))), [KEPT, 2 * KEPT, 3 * KEPT, 3 * KEPT]);
        assert_eq!((roomier(KEPT, PRELOAD_MIN_RAM - 1), roomier(KEPT, PRELOAD_MIN_RAM)), (KEPT, 2 * KEPT));
        assert_eq!((roomier(KEPT, (20 << 30) - 1), roomier(KEPT, 20 << 30)), (2 * KEPT, 3 * KEPT));
        assert_eq!((roomier(500, 16 << 30), roomier(4 * KEPT, 64 << 30)), (500, 4 * KEPT));
        assert!(kept_here() >= KEPT);
        // A thread that sleeps is not at work.
        let at_work = AtWork::now();
        std::thread::sleep(Duration::from_millis(30));
        assert!(at_work.share() < 20.0, "{}", at_work.share());
        let at_work = AtWork::now();
        let began = Instant::now();
        while began.elapsed() < Duration::from_millis(30) {
            std::hint::spin_loop();
        }
        assert!((20.0..120.0).contains(&at_work.share()), "{}", at_work.share());
    }

    /// Whoever makes something at a low rank is raised as soon as a draw waits for it, and only for that.
    #[test]
    fn a_draw_raises_the_thread_that_makes_what_it_waits_for() {
        use windows::Win32::System::Threading::{GetThreadPriority, THREAD_PRIORITY_NORMAL};
        let (Some(device), Some(pack)) = (device(), small_pack("raise")) else { return };
        let pipelines = Pipelines::new(&device, pack, 0).unwrap();
        let with_mask = |sample_mask| described(V_TRIANGLE, None, Graphics { sample_mask, ..depth_alone() });
        let s = &pipelines.shared;
        let [one, other] = [1, 2].map(|n| pipelines.prepare(&with_mask(n), false));
        // SAFETY: this thread's own priority and number.
        let (rank, thread) = (|| unsafe { GetThreadPriority(GetCurrentThread()) }, unsafe { GetCurrentThreadId() });
        // SAFETY: as above.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) }.unwrap();
        assert!(one.begin(true) && other.begin(true));
        lock(&s.makers).push(Maker { of: one.clone(), thread, before: 0, raised: false });
        pipelines.prepare(&with_mask(1), false);
        pipelines.get(&with_mask(2), false);
        assert_eq!((rank(), pipelines.stats().raised), (THREAD_PRIORITY_BELOW_NORMAL.0, 0), "nobody waits for this one");
        pipelines.get(&with_mask(1), false);
        pipelines.get(&with_mask(1), false);
        assert_eq!((rank(), pipelines.stats().raised), (THREAD_PRIORITY_ABOVE_NORMAL.0, 1));
        // SAFETY: as above.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL) }.unwrap();
        assert!(std::mem::take(&mut *lock(&s.makers))[0].raised);
        [one, other].iter().for_each(|m| m.finish(Err("a test's".into())));
    }

    /// Somebody who draws finds a thread, however much is made ahead.
    #[test]
    fn no_draw_waits_for_what_the_driver_is_never_done_with() {
        let (Some(device), Some(pack)) = (device(), small_pack("stuck")) else { return };
        let pipelines = Pipelines::new(&device, pack, 0).unwrap();
        let made = pipelines.get(&described(V_TRIANGLE, None, depth_alone()), false);
        assert!(made.stuck().is_none(), "nobody is at it");
        assert!(made.begin(false) && made.stuck().is_none(), "it has only just begun");
        let long = STUCK.as_millis() as u64 + 1000;
        made.since.store(clock() - long, Ordering::Release);
        assert_eq!(made.stuck().as_deref(), Some("vertex 0000000000000002"));
        // Nor does one go on waiting that began before.
        made.since.store(clock() - long + 2000, Ordering::Release);
        let began = Instant::now();
        assert!(made.stuck().is_none() && !made.comes(Duration::from_secs(60)) && began.elapsed() < Duration::from_secs(20));
        made.finish(Err("at last".into()));
        assert!(made.stuck().is_none() && made.failed().is_some());
    }

    #[test]
    fn not_all_threads_make_things_ahead() {
        let (Some(device), Some(pack)) = (device(), small_pack("ahead")) else { return };
        let pipelines = Pipelines::new(&device, pack, 3).unwrap();
        let with_mask = |sample_mask| described(V_TRIANGLE, None, Graphics { sample_mask, ..depth_alone() });
        assert_eq!(pipelines.shared.most_ahead, [1, 2]);
        let all: Vec<_> = (0..200).map(|n| pipelines.prepare(&with_mask(n), false)).collect();
        assert!(pipelines.get(&with_mask(1000), false).wait(Duration::from_secs(20)).is_some());
        assert!(all.iter().all(|m| m.wait(Duration::from_secs(20)).is_some()));
        assert_eq!(pipelines.stats().made, 201);
        // Also while the game stands still for what is made ahead.
        pipelines.hurry(true);
        let all: Vec<_> = (2000..2200).map(|n| pipelines.prepare(&with_mask(n), false)).collect();
        assert!(pipelines.get(&with_mask(3000), false).wait(Duration::from_secs(20)).is_some());
        assert!(all.iter().all(|m| m.wait(Duration::from_secs(20)).is_some()));
        // Made::wait returns at finish(), before make_all releases the
        // worker's ahead slot. Check both conditions after that handoff.
        let began = Instant::now();
        while lock(&pipelines.shared.queues).at_ahead != 0 && began.elapsed() < Duration::from_secs(5) {
            std::thread::yield_now();
        }
        assert_eq!((pipelines.stats().made, lock(&pipelines.shared.queues).at_ahead), (402, 0));
    }

    /// Until as many are counted as there are: who waits for one may have it a moment before that.
    fn counted(pipelines: &Pipelines, all: usize) {
        let began = Instant::now();
        while lock(&pipelines.shared.there).len() < all {
            assert!(began.elapsed() < Duration::from_secs(20));
            std::thread::yield_now();
        }
    }

    /// The last field of a test state runs after its COM handle has been released.
    pub(super) struct Released(Box<dyn Fn() + Send + Sync>);

    impl Drop for Released {
        fn drop(&mut self) {
            (self.0)();
        }
    }

    #[test]
    fn turn_releases_only_completed_states_and_joins_the_bounded_worker() {
        const CHILD: &str = "TEQUILA_TEST_PSO_DROP";
        let Ok(mode) = std::env::var(CHILD) else {
            for mode in ["default", "0"] {
                let mut run = std::process::Command::new(std::env::current_exe().unwrap());
                run.args(["--exact", "render::pipelines::tests::turn_releases_only_completed_states_and_joins_the_bounded_worker", "--nocapture"])
                    .env(CHILD, mode).env_remove("LARP_PC_PSO_ASYNC_DROP");
                if mode == "0" {
                    run.env("LARP_PC_PSO_ASYNC_DROP", mode);
                }
                let child = run.output().unwrap();
                let output = String::from_utf8_lossy(&child.stdout);
                print!("{output}");
                eprint!("{}", String::from_utf8_lossy(&child.stderr));
                assert!(child.status.success() && output.contains("1 passed"), "{output}");
            }
            return;
        };
        let (Some(device), Some(pack)) = (device(), small_pack("drop-worker")) else {
            assert!(!watched(), "debug verification requires D3D12 and DXC");
            return;
        };
        if watched() {
            assert!(device.cast::<ID3D12InfoQueue>().is_ok());
        }
        let pipelines = Pipelines::new(&device, pack, 1).unwrap().at_most(0);
        let enabled = mode == "default";
        assert_eq!(pipelines.drops.is_some(), enabled);
        let frame = std::thread::current().id();
        let worker = pipelines.drops.as_ref().map(|drops| {
            assert_eq!(drops.worker.thread().name(), Some("pc-pso-drop"));
            drops.worker.thread().id()
        });
        let (sent, observed) = std::sync::mpsc::channel();
        let (resume, paused) = std::sync::mpsc::channel();
        let paused = Arc::new(Mutex::new(paused));
        let timeout = Duration::from_secs(20);
        // SAFETY: no list uses these states. Only the simulated GPU completion changes.
        let turn = |through| unsafe { pipelines.turn(&|_| through) };
        for _ in 0..STAYS {
            turn(false);
        }
        for i in 0..6 {
            let of = described(V_TRIANGLE, None, Graphics { sample_mask: i, ..depth_alone() });
            let made = pipelines.prepare(&of, false);
            assert!(made.wait(timeout).is_some(), "{:?}", made.failed());
            counted(&pipelines, 1);
            turn(false);
            assert!(made.state().is_none());
            let shared = Arc::downgrade(&pipelines.shared);
            let (sent, paused) = (sent.clone(), paused.clone());
            lock(&pipelines.shared.going)[0].1[0].released = Some(Released(Box::new(move || {
                sent.send((i, std::thread::current().id(), shared.strong_count() > 0)).unwrap();
                if enabled && i == 0 {
                    lock(&paused).recv_timeout(timeout).unwrap();
                }
            })));
            turn(false);
            assert!(observed.try_recv().is_err());
            turn(true);
            assert!(lock(&pipelines.shared.going).is_empty());
            // Stall the first release. Four batches fit behind it and the sixth must fall back inline.
            if i == 0 || i == 5 || !enabled {
                let expected = if i == 0 { worker.unwrap_or(frame) } else { frame };
                assert_eq!(observed.recv_timeout(timeout).unwrap(), (i, expected, true));
            }
        }
        if enabled {
            resume.send(()).unwrap();
        }
        drop(pipelines);
        let remaining: Vec<_> = observed.try_iter().collect();
        if let Some(worker) = worker {
            assert_eq!(remaining, [1, 2, 3, 4].map(|i| (i, worker, true)));
        } else {
            assert!(remaining.is_empty());
        }
        assert_eq!(complaints(&device), Vec::<String>::new());
    }

    #[test]
    fn what_nobody_wanted_for_long_goes_and_comes_again() {
        let (Some(device), Some(pack)) = (device(), small_pack("idle")) else { return };
        // (One thread makes them in their order. Of those wanted at the same time the first made goes first.)
        let pipelines = Pipelines::new(&device, pack, 1).unwrap().at_most(3);
        let with_mask = |sample_mask| described(V_TRIANGLE, None, Graphics { sample_mask, ..depth_alone() });
        let long = Duration::from_secs(20);
        let all: Vec<_> = (0..6).map(|n| pipelines.prepare(&with_mask(n), false)).collect();
        assert!(all.iter().all(|m| m.wait(long).is_some()));
        counted(&pipelines, 6);
        let there = || all.iter().map(|m| u32::from(m.state().is_some())).collect::<Vec<_>>();
        let going = || lock(&pipelines.shared.going).iter().map(|g| g.1.len()).sum::<usize>();
        // SAFETY: nothing here has a state in a list.
        let turns = |n: u32, through: bool| (0..n).for_each(|_| _ = unsafe { pipelines.turn(&|_| through) });
        // All but the last were drawn with, some again later. There are too many, but nobody's time is over yet.
        assert!(all[..5].iter().all(|m| pipelines.want(m)));
        turns(STAYS - 2, true);
        assert!(pipelines.want(&all[1]) && pipelines.want(&all[4]));
        turns(1, true);
        assert_eq!(there(), [1; 6]);
        // Now it is: the one nobody ever drew with goes first, then the others in turn, until there are no more than may stay.
        turns(1, false);
        assert_eq!((there(), going()), (vec![0, 1, 0, 1, 1, 0], 3));
        turns(5, false);
        assert_eq!((there(), going(), pipelines.stats().gone), (vec![0, 1, 0, 1, 1, 0], 3, 3));
        let (mut lately, mut want) = (pipelines.wanted_since(2), [all[1].name, all[4].name]);
        lately.sort_unstable();
        want.sort_unstable();
        assert_eq!(lately, want);
        assert_eq!((pipelines.wanted_since(1).len(), pipelines.wanted_since(1).last()), (3, Some(&all[3].name)));
        // They are the driver's again as soon as the card is through with the lists of that time.
        turns(1, true);
        assert_eq!(going(), 0);
        // A draw wants one of them: it is the same pipeline, made again.
        assert!(!pipelines.want(&all[2]) && all[2].failed().is_none());
        assert!(all[2].wait(Duration::from_millis(5)).is_none());
        assert!(Arc::ptr_eq(&pipelines.get(&with_mask(2), false), &all[2]));
        assert!(all[2].wait(long).is_some() && pipelines.want(&all[2]));
        counted(&pipelines, 4);
        let s = pipelines.stats();
        assert_eq!((s.made, s.waiting, s.gone, there()), (7, 0, 3, vec![0, 1, 1, 1, 1, 0]));
        // Four are too many, and three of them nobody's any more. The new one stays.
        turns(STAYS - 1, true);
        assert_eq!(there(), [0, 1, 1, 0, 1, 0]);
    }

    #[test]
    fn with_room_for_them_what_was_drawn_with_stays() {
        let (Some(device), Some(pack)) = (device(), small_pack("stays")) else { return };
        let pipelines = Pipelines::new(&device, pack, 1).unwrap().at_most(1).drawn_stay(true);
        let all = [0, 1, 2, 3].map(|sample_mask| pipelines.prepare(&described(V_TRIANGLE, None, Graphics { sample_mask, ..depth_alone() }), false));
        assert!(all.iter().all(|m| m.wait(Duration::from_secs(20)).is_some()));
        counted(&pipelines, 4);
        // SAFETY: nothing here has a state in a list.
        let turns = |n: u32| (0..n).for_each(|_| _ = unsafe { pipelines.turn(&|_| true) });
        turns(1);
        assert!(all[..3].iter().all(|m| pipelines.want(m)));
        turns(3 * STAYS);
        assert_eq!(all.each_ref().map(|m| m.state().is_some()), [true, true, true, false]);
    }

    #[test]
    fn keep_graphics_retains_warmed_graphics_and_still_evicts_compute() {
        let Some(device) = device() else { return };
        let depth_word = |stage| Data { words: vec![[1, 1, 0, 3]], ..Data::of(stage) }.written();
        let (Some(vs), Some(cs)) = (compiled("vs_6_0", TRIANGLE), compiled("cs_6_0", "[numthreads(1,1,1)] void main() {}")) else { return };
        let pack = Arc::new(pack(
            "keep-graphics",
            &[
                (V_TRIANGLE, 1, 0, depth_word(VERTEX), vs),
                (99, 3, 0, Data::of(super::super::bindings::tests::COMPUTE).written(), cs),
            ],
        ));
        let pipelines = Pipelines::new(&device, pack, 1).unwrap().at_most(0).keep_graphics(true);
        let gfx = [0, 1].map(|sample_mask| pipelines.prepare(&described(V_TRIANGLE, None, Graphics { sample_mask, ..depth_alone() }), false));
        let compute = pipelines.prepare(&Pipeline::compute(99, 0), false);
        assert!(gfx.iter().all(|m| m.wait(Duration::from_secs(20)).is_some()), "gfx failed: {:?}", gfx.iter().map(|m| m.failed()).collect::<Vec<_>>());
        assert!(compute.wait(Duration::from_secs(20)).is_some(), "compute failed: {:?}", compute.failed());
        counted(&pipelines, 3);
        // SAFETY: nothing here has a state in a list.
        let turns = |n: u32| (0..n).for_each(|_| _ = unsafe { pipelines.turn(&|_| true) });
        turns(2 * STAYS);
        assert!(gfx.iter().all(|m| m.state().is_some()), "warmed graphics pipelines stay resident even with last == 0");
        assert!(compute.state().is_none(), "compute pipelines still follow normal eviction when idle");
    }

    /// Three that draw and two that compute, none ever wanted, with room for one: which are there after a while with so much memory free.
    fn left_with(name: &str, compute_stays: bool, free: u64) -> Option<(usize, usize)> {
        let device = device()?;
        let depth_word = |stage| Data { words: vec![[1, 1, 0, 3]], ..Data::of(stage) }.written();
        let (vs, cs) = (compiled("vs_6_0", TRIANGLE)?, compiled("cs_6_0", "[numthreads(1,1,1)] void main() {}")?);
        let compute = || Data::of(super::super::bindings::tests::COMPUTE).written();
        let pack = Arc::new(pack(name, &[(V_TRIANGLE, 1, 0, depth_word(VERTEX), vs), (98, 3, 0, compute(), cs.clone()), (99, 3, 0, compute(), cs)]));
        let pipelines = Pipelines::new(&device, pack, 1).unwrap().at_most(1).compute_stays(compute_stays);
        let draws = [0, 1, 2].map(|sample_mask| pipelines.prepare(&described(V_TRIANGLE, None, Graphics { sample_mask, ..depth_alone() }), false));
        let computes = [98, 99].map(|hash| pipelines.prepare(&Pipeline::compute(hash, 0), false));
        assert!(draws.iter().chain(&computes).all(|m| m.wait(Duration::from_secs(20)).is_some()));
        counted(&pipelines, 5);
        // SAFETY: nothing here has a state in a list.
        (0..3 * STAYS).for_each(|_| _ = unsafe { pipelines.turn_with(&|_| true, free, false) });
        let there = |of: &[Arc<Made>]| of.iter().filter(|m| m.state().is_some()).count();
        Some((there(&draws), there(&computes)))
    }

    #[test]
    fn compute_stays_while_memory_is_short() {
        let Some(left) = left_with("compute-short", true, 512 << 20) else { return };
        assert_eq!(left, (1, 2), "a frame cannot do without a compute pipeline, so those stay beside the one there is room for");
    }

    #[test]
    fn compute_goes_as_before_with_the_switch_off_or_memory_enough() {
        let Some(off) = left_with("compute-off", false, 512 << 20) else { return };
        assert_eq!(off.0 + off.1, 1, "LARP_PC_KEEP_COMPUTE=0: {off:?}");
        let enough = left_with("compute-enough", true, 8 << 30).unwrap();
        assert_eq!(enough.0 + enough.1, 1, "the limit of a PC with memory free is what it was: {enough:?}");
    }

    thread_local! {
        /// What this thread does once at each place of [`meanwhile`].
        pub(super) static MEANWHILE: std::cell::RefCell<[Option<Box<dyn FnOnce()>>; 2]> = const { std::cell::RefCell::new([None, None]) };
    }

    #[test]
    fn a_draw_that_comes_while_a_state_goes_has_one() {
        let (Some(device), Some(pack)) = (device(), small_pack("meanwhile")) else { return };
        let pipelines = Arc::new(Pipelines::new(&device, pack, 2).unwrap().at_most(0));
        let of = described(V_TRIANGLE, None, depth_alone());
        let made = pipelines.get(&of, false);
        let long = Duration::from_secs(5);
        assert!(made.wait(long).is_some() && pipelines.want(&made));
        // SAFETY: nothing here has a state in a list.
        let turns = |n: u32| (0..n).for_each(|_| _ = unsafe { pipelines.turn(&|_| false) });
        let going = || lock(&pipelines.shared.going).iter().map(|g| g.1.len()).sum::<usize>();
        turns(STAYS - 1);
        // It was found idle, and a draw takes it before it is taken away: it stays, for as long as after any draw.
        let had = Arc::new(Mutex::new(0));
        let draw = {
            let (pipelines, made, had) = (pipelines.clone(), made.clone(), had.clone());
            move || {
                assert!(pipelines.want(&made));
                *lock(&had) = made.state().unwrap().as_raw() as usize;
            }
        };
        MEANWHILE.set([Some(Box::new(draw)), None]);
        turns(1);
        assert!(MEANWHILE.with_borrow(|m| m[0].is_none()), "nobody looked for idle ones");
        assert_eq!((made.state().map_or(0, |s| s.as_raw() as usize), going(), pipelines.stats().gone), (*lock(&had), 0, 0));
        turns(STAYS - 1);
        assert!(made.state().is_some() && going() == 0);
        // A draw comes when nobody can keep it any more: it asks for it, and does not miss that it has to be made again.
        let (drew, how) = std::sync::mpsc::channel();
        let draw = {
            let (pipelines, made) = (pipelines.clone(), made.clone());
            move || {
                std::thread::spawn(move || {
                    let there = pipelines.want(&made);
                    pipelines.get(&of, false);
                    drew.send((there, made.wait(long).is_some())).unwrap();
                });
                // (Until it stands at the lock, or has gone past where that should be.)
                std::thread::sleep(Duration::from_millis(100));
            }
        };
        MEANWHILE.set([None, Some(Box::new(draw))]);
        turns(1);
        assert_eq!(how.recv().unwrap(), (false, true));
        let s = pipelines.stats();
        assert_eq!((s.made, s.gone, s.waiting, going()), (2, 1, 0, 1));
    }

    /// Draws on several threads want pipelines while others go: none is left out, and none has a state that is gone.
    #[test]
    fn a_state_somebody_draws_with_does_not_go() {
        use std::collections::HashSet;
        use std::sync::atomic::Ordering::{Relaxed, SeqCst};

        use super::super::programs::Programs;
        /// So many pipelines, and threads that draw with eight of them for a while and then with others.
        const OF: usize = 64;
        const THREADS: usize = 4;
        let (Some(device), Some(pack)) = (device(), small_pack("race")) else { return };
        let words = |mask: u32| -> Arc<[u8]> {
            let part = |kind: D3D12_PIPELINE_STATE_SUBOBJECT_TYPE, value: u32| [kind.0 as u32, 4, value].map(u32::to_le_bytes).concat();
            let of = [
                part(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_MASK, mask),
                part(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL_FORMAT, DXGI_FORMAT_D32_FLOAT.0 as u32),
                part(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PRIMITIVE_TOPOLOGY, D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE.0 as u32),
            ];
            [&[1, 0][..], &V_TRIANGLE.to_le_bytes(), &[1], &of.concat()].concat().into()
        };
        let all: Vec<Arc<[u8]>> = (1..=OF as u32).map(words).collect();
        let describe = Box::new(move |object: usize| Some(all[object - 1].clone()));
        let programs = Programs::new(Pipelines::new(&device, pack, 3).unwrap().at_most(8), describe, Duration::from_secs(20));
        /// How often a thread came round, and the state it draws with now.
        #[derive(Default)]
        struct At(AtomicU64, AtomicPtr<std::ffi::c_void>);
        let (at, over): ([At; THREADS], _) = (Default::default(), AtomicBool::new(false));
        let mut caught = 0;
        std::thread::scope(|s| {
            for (t, me) in at.iter().enumerate() {
                let (programs, over) = (&programs, &over);
                s.spawn(move || {
                    let mut n = t as u64;
                    for round in 0.. {
                        me.0.store(round, SeqCst);
                        if over.load(Relaxed) {
                            return me.0.store(u64::MAX, SeqCst);
                        }
                        n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                        let which = (t * 16 + round as usize / 2000 * 8 + (n >> 33) as usize % 8) % OF;
                        let program = programs.of(which + 1).expect("described");
                        let made = programs.ready(&program, false).expect("nothing is left out");
                        let state = made.state().expect("a state").clone();
                        me.1.store(state.as_raw(), SeqCst);
                        (0..50).for_each(|_| std::hint::spin_loop());
                        me.1.store(std::ptr::null_mut(), SeqCst);
                    }
                });
            }
            let began = Instant::now();
            while began.elapsed() < Duration::from_secs(3) {
                // (A turn is long: every thread came round meanwhile. So sixty of them are longer than anybody needs a state.)
                let before: Vec<u64> = at.iter().map(|a| a.0.load(SeqCst)).collect();
                while at.iter().zip(&before).any(|(a, b)| a.0.load(SeqCst) <= *b) && began.elapsed() < Duration::from_secs(30) {
                    std::hint::spin_loop();
                }
                // SAFETY: as above.
                unsafe { programs.turn(&|_| false) };
                let mut going = lock(&programs.pipelines.shared.going);
                let gone: HashSet<usize> = going.iter().flat_map(|g| &g.1).map(|s| s.state.as_raw() as usize).collect();
                caught += at.iter().filter(|a| gone.contains(&(a.1.load(SeqCst) as usize))).count();
                going.clear();
            }
            over.store(true, SeqCst);
        });
        let s = programs.pipelines.stats();
        println!("{s:?}");
        assert_eq!((caught, programs.counts.late.load(Relaxed), s.failed, s.waiting), (0, 0, 0, 0));
        assert!(s.gone > 200, "too few went for this to say anything");
    }

    /// D3D12 shares one info queue per adapter per process. These negative
    /// tests deliberately submit invalid PSOs. Give them their own queue so
    /// another test cannot consume their diagnostics or mistake them for its own.
    fn separate_refusals(test: &str) -> bool {
        const CHILD: &str = "TEQUILA_TEST_REFUSALS";
        if std::env::var("TEQUILA_D3D_DEBUG").as_deref() != Ok("1") || std::env::var_os(CHILD).is_some() {
            return false;
        }
        let name = format!("render::pipelines::tests::{test}");
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &name, "--nocapture"]).env(CHILD, "1").output().unwrap();
        let stdout = String::from_utf8_lossy(&result.stdout);
        print!("{stdout}");
        eprint!("{}", String::from_utf8_lossy(&result.stderr));
        assert!(result.status.success() && stdout.contains("1 passed"), "{name}: {stdout}");
        true
    }

    #[test]
    fn mesh_siblings_share_one_lazy_rewrite_with_the_exact_selected_bytes() {
        // The pixel program reads only one of four interpolants. Leave enough
        // output vertices for removing the others to increase group occupancy.
        const MESH_SOURCE: &str = r#"
            struct V { float4 at : SV_Position; float4 a : TEXCOORD0; float4 b : TEXCOORD1;
                       float4 c : TEXCOORD2; float4 d : TEXCOORD3; };
            [outputtopology("triangle")] [numthreads(1,1,1)]
            void main(out vertices V v[128], out indices uint3 t[64]) {
                SetMeshOutputCounts(3, 1);
                t[0] = uint3(0,1,2);
                for (uint i = 0; i < 3; ++i) {
                    v[i].at = float4(i == 2, i == 1, 0, 1);
                    v[i].a = i; v[i].b = i+1; v[i].c = i+2; v[i].d = i+3;
                }
            }"#;
        let (Some(mesh), Some(pixel)) = (compiled("ms_6_5", MESH_SOURCE), compiled("ps_6_0", "float4 main(float4 a : TEXCOORD0) : SV_Target { return a; }")) else {
            assert!(!watched(), "debug verification requires DXC");
            return;
        };
        let pack = pack("trim-siblings", &[(1, 4, 0, Data::of(MESH).written(), mesh), (2, 2, 0, Data::of(PIXEL).written(), pixel)]);
        let scan = Scan::default();
        let sibling = |sample_mask| Pipeline {
            compute: None, mesh: Some(1), vertex: None, pixel: Some(2), form: 0,
            graphics: Some(Graphics { sample_mask, ..depth_alone() }),
        };
        let pair = scan.pair(&pack, &sibling(0), false).unwrap();
        assert!(pair.trimmed.get().is_none() && pair.rect_stage.get().is_none());
        let first = &*pair.first;
        let pixel = pair.pixel.as_deref().unwrap();
        let reference = meshtrim::trim(first, pixel);
        if std::env::var_os("LARP_MESH_TRIM").is_none() && super::super::card::get().is_none_or(|card| card.vendor == 0x10de) {
            assert!(pair.trims && reference.is_some(), "fixture must exercise a real mesh rewrite");
        }
        let expected = reference.as_deref().map_or((first, Some(pixel)), |[m, p]| (m, Some(p)));
        std::thread::scope(|scope| {
            for worker in 0..10 {
                let (scan, pack, pair) = (&scan, &pack, &pair);
                scope.spawn(move || {
                    for i in 0..15 {
                        let other = scan.pair(pack, &sibling(worker * 15 + i), false).unwrap();
                        assert!(Arc::ptr_eq(pair, &other));
                        assert_eq!(other.codes(), expected);
                    }
                });
            }
        });
        assert_eq!(pair.trim_calls.load(Ordering::Relaxed), usize::from(pair.trims));
        assert!(pair.rect_stage.get().is_none());
    }

    #[test]
    fn a_missing_rectangle_stage_is_cached_only_for_rectangles() {
        let pack = pack("no-rectangle", &[(1, 1, 0, Data::of(VERTEX).written(), QUAD_MASK_SHADER.to_vec())]);
        let pair = Scan::default().pair(&pack, &described(1, None, depth_alone()), false).unwrap();
        let error = rectangles::stage(&pair.first).unwrap_err();
        for _ in 0..3 {
            assert_eq!(Rectangles::GeometryStage.stage(&pair.first, Some(&pair)).unwrap_err(), error);
            assert_eq!(Rectangles::No.stage(&pair.first, Some(&pair)), Ok(None));
        }
        assert_eq!(pair.stage_calls.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn cold_keep_hands_off_only_temporary_states_after_copying_their_blobs() {
        use super::super::compiled::{card, tests::folder};
        let (Some(device), Some(pack)) = (device(), small_pack("cold-drops")) else { return };
        let dir = folder("cold-drops");
        let head = card(&device).unwrap();
        let mut pipelines = Pipelines::with(&device, pack, 0, Some(Compiled::open(&dir, head).unwrap())).unwrap();
        assert!(pipelines.drops.is_none());
        // Hold the states in a bounded channel so both paths can be checked
        // before release. A third compile must still finish with a full queue.
        let (send, receive) = sync_channel(2);
        let (resume, paused) = std::sync::mpsc::channel();
        let (released, observed) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            if paused.recv_timeout(Duration::from_secs(20)).is_err() {
                return;
            }
            for item in receive {
                let PsoDrop::Temporary(state) = item else { panic!("live batch") };
                let bytes = blob(&state).unwrap();
                drop(state);
                released.send(bytes).unwrap();
            }
        });
        pipelines.drops = Some(PsoDrops { send, worker });
        let scan = Scan::default();
        let of = |mask| described(V_TRIANGLE, None, Graphics { sample_mask: mask, ..depth_alone() });
        let mut job = scan.check(&pipelines, &of(1), false).unwrap().unwrap();
        assert_eq!(job.shader_bytes(), job.pair.first.len());
        job.alternate = true;
        assert!(job.keep(&pipelines, &of(1), false).unwrap_err().contains("missing selected alternate"));
        job.alternate = false;
        assert!(job.keep(&pipelines, &of(1), false).unwrap());
        assert!(pipelines.keep(&of(2), false).unwrap());
        assert!(pipelines.keep(&of(3), false).unwrap());
        assert!(!pipelines.keep(&of(3), false).unwrap());
        assert!(pipelines.finish_writes());
        // All three are on disk while none of the two in the channel is released, and the third one went at once.
        let kept = [1, 2, 3].map(|mask| {
            let recipe = pipelines.shared.recipe(&of(mask), false).unwrap().1;
            let name = recipe.name_with(&job.pair.first, None);
            pipelines.shared.compiled.as_ref().unwrap().get(name).unwrap()
        });
        resume.send(()).unwrap();
        let handed: Vec<_> = (0..2).map(|_| observed.recv_timeout(Duration::from_secs(20)).unwrap()).collect();
        assert_eq!(complaints(&device), Vec::<String>::new());
        // Whose a blob is says Direct3D, which takes it for its own description alone. Its bytes do not: NVIDIA's driver leaves four
        // of them as the memory was, with a checksum over them, so that two blobs of one state can differ.
        let takes = |blob: &[u8]| {
            [1, 2, 3].map(|mask| {
                let recipe = pipelines.shared.recipe(&of(mask), false).unwrap().1;
                recipe.make_of(pipelines.device(), &job.pair.first, None, Some(blob)).is_ok()
            })
        };
        for (i, blob) in kept.iter().enumerate() {
            assert_eq!(takes(blob), [0, 1, 2].map(|mask| mask == i), "kept, {i}");
        }
        for (i, blob) in handed.iter().enumerate() {
            assert_eq!(takes(blob), [0, 1, 2].map(|mask| mask == i), "handed off, {i}");
        }
        // (The refused ones are complaints of the debug layer's, where that is on. What was said before them is checked above.)
        let _ = complaints(&device);
        drop(pipelines);
        assert_eq!(observed.try_iter().count(), 0, "nothing else was handed off");
        assert_eq!(complaints(&device), Vec::<String>::new());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn scan_reuses_selected_code_but_keeps_every_state_and_disk_name() {
        use super::super::compiled::{card, tests::folder};
        use super::super::driver::Place;
        let (Some(device), Some(pack)) = (device(), small_pack("scan-pairs")) else { return };
        let dir = folder("scan-pairs");
        let head = card(&device).unwrap();
        let scan = Scan::default();
        let open = || Pipelines::with(&device, pack.clone(), 0, Some(Compiled::open(&dir, head).unwrap())).unwrap();
        let of = |sample_mask| {
            let mut graphics = Graphics { sample_mask, ..depth_alone() };
            if sample_mask % 2 == 0 {
                graphics.topology = TOPOLOGY_RECTANGLES;
            }
            described(V_TRIANGLE, None, graphics)
        };
        let pair = scan.pair(&pack, &of(1), false).unwrap();
        assert!(pair.rect_stage.get().is_none());
        let mut names = Vec::new();
        {
            let pipelines = open();
            let mut previous = None;
            for mask in 1..=12 {
                let p = of(mask);
                let job = scan.check(&pipelines, &p, false).unwrap().unwrap();
                let recipe = pipelines.shared.recipe(&p, false).unwrap().1;
                let (first, pixel) = recipe.programs.code(&pack).unwrap();
                assert_eq!(job.name, recipe.name_with(&first, pixel.as_deref()));
                assert_eq!(pair.stage_calls.load(Ordering::Relaxed), usize::from(mask >= 2));
                if mask % 2 == 0 {
                    assert_eq!(*pair.rect_stage.get().unwrap().as_ref().unwrap(), rectangles::stage(&first).unwrap());
                }
                assert_eq!(job.missing, Missing::Whole);
                assert!(previous.as_ref().is_none_or(|pair| Arc::ptr_eq(pair, &job.pair)));
                previous = Some(job.pair.clone());
                names.push(job.name);
                assert!(job.keep(&pipelines, &p, false).unwrap());
                assert_eq!(pipelines.missing(&p, false).unwrap().0, Missing::Nothing);
            }
            assert_eq!(scan.pairs.read().unwrap().len(), 1);
            let quad = scan.check(&pipelines, &of(1), true).unwrap().unwrap();
            assert_ne!(quad.name, names[0]);
            assert!(!Arc::ptr_eq(&quad.pair, previous.as_ref().unwrap()));
        }
        let place = Place { name: "scan".into(), made: 123, bytes: 0 };
        let mut pipelines = open().finishing(Some(Finished::open(&dir, &head, &place).unwrap()));
        for (i, name) in names.into_iter().enumerate() {
            let p = of(i as u32 + 1);
            let job = scan.check(&pipelines, &p, false).unwrap().unwrap();
            assert_eq!((job.name, job.missing), (name, Missing::Rest));
            assert!(job.keep(&pipelines, &p, false).unwrap());
            assert!(scan.check(&pipelines, &p, false).unwrap().is_none());
        }
        assert!(pipelines.finish_writes());
        assert_eq!(pair.stage_calls.load(Ordering::Relaxed), 1);
        assert!(pair.trimmed.get().is_none());
        assert_eq!(pipelines.shared.compiled.as_ref().unwrap().len(), 12);
        assert_eq!(complaints(&device), Vec::<String>::new());
        drop(pipelines);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A draw that may be made only once stays while the driver is at its pipeline, and goes where nobody is, or the driver does not come back.
    #[test]
    fn what_is_made_once_outwaits_a_slow_driver_and_no_dead_one() {
        let ms = Duration::from_millis;
        let plan = || Arc::new(Plan { slot_entries: Vec::new(), slot_index: Default::default(), system: None, reno4: None, stages: Vec::new(), dwords: 0 });
        let made = || Made::new(plan(), None, Rectangles::No, None, 0);
        let took = |of: &Made| {
            let began = Instant::now();
            assert!(!of.comes_once(ms(20)));
            began.elapsed()
        };
        assert!(took(&made()) < ms(900), "nobody has begun it");
        let begun = || {
            let of = made();
            of.asked.store(NOW, Ordering::Release);
            assert!(of.begin(false));
            of
        };
        let slow = begun();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(ms(400));
                slow.finish(Err("refused".into()));
            });
            assert!(!slow.comes(ms(20)) && slow.failed().is_none(), "any other draw is left out by now");
            assert!(took(&slow) >= ms(200), "it waits for the driver's answer");
        });
        assert_eq!(slow.failed(), Some("refused"));
        let long = STUCK.as_millis() as u64 + 1000;
        let stuck = begun();
        stuck.since.store(clock() - long, Ordering::Release);
        assert!(took(&stuck) < ms(900));
    }

    /// 193 ms at Windows' lock are no work of the driver's.
    #[test]
    fn only_a_threads_own_work_counts() {
        assert_eq!([(100_000, 99.0), (193_000, 5.0), (80_000, 104.0), (80_000, -1.0)].map(|(us, share)| worked(us, share).as_millis()), [99, 9, 80, 0]);
    }

    /// Names that are not trusted any more: the kept first halves serve, nothing is compiled whole, and it is over after one time.
    #[test]
    fn what_is_gone_through_again_keeps_its_first_half() {
        if separate_refusals("what_is_gone_through_again_keeps_its_first_half") {
            return;
        }
        use super::super::compiled::{Compiled, HEAD, card, tests::folder};
        use super::super::{driver::Place, finished::{self, Mark}};
        let (Some(device), Some(pack)) = (device(), small_pack("stale")) else { return };
        let at = folder("stale-kept");
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(&at).unwrap();
        let (place, head) = (Place { name: "a".into(), made: 5, bytes: 0 }, [1; HEAD]);
        let keeps = || {
            let compiled = Compiled::open(&at, card(&device).expect("the card")).expect("the files");
            let finished = Finished::open(&at, &head, &place).unwrap();
            let pipelines = Pipelines::with(&device, pack.clone(), 0, Some(compiled)).unwrap().finishing(Some(finished));
            [1, 2].map(|sample_mask| {
                let of = described(V_TRIANGLE, None, Graphics { sample_mask, ..depth_alone() });
                let missing = pipelines.missing(&of, false).unwrap().0;
                pipelines.keep(&of, false).unwrap();
                missing
            })
        };
        assert_eq!(keeps(), [Missing::Whole; 2]);
        assert_eq!(keeps(), [Missing::Nothing; 2], "a healthy cache has nothing to do");
        let mark = Mark::new(&at, &head, &place);
        std::fs::write(at.join("stale-a.bin"), [&finished::MARKS[..], &head, &5u64.to_le_bytes()].concat()).unwrap();
        assert!(mark.settle());
        assert_eq!(keeps(), [Missing::Rest; 2]);
        assert!(!mark.settle());
        assert_eq!(keeps(), [Missing::Nothing; 2]);
        std::fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn what_the_driver_made_once_it_is_given_back() {
        if separate_refusals("what_the_driver_made_once_it_is_given_back") {
            return;
        }
        use super::super::compiled::{Compiled, card, tests::folder};
        let (Some(device), Some(pack)) = (device(), small_pack("kept")) else { return };
        let at = folder("kept");
        let open = || Compiled::open(&at, card(&device).expect("the card")).expect("the files");
        let with_mask = |sample_mask| described(V_TRIANGLE, None, Graphics { sample_mask, ..depth_alone() });
        let run = |masks: &[u32]| {
            let pipelines = Pipelines::with(&device, pack.clone(), 2, Some(open())).unwrap();
            for &m in masks {
                assert!(pipelines.get(&with_mask(m), false).wait(Duration::from_secs(20)).is_some(), "with mask {m}");
            }
            println!("{:?}; {}", pipelines.stats(), pipelines.kept());
            let shared = &pipelines.shared;
            if shared.options.timing {
                let r = &shared.restore;
                let sum: u64 = [&r.setup, &r.read, &r.driver].into_iter().map(|v| v.load(Ordering::Relaxed)).sum();
                assert_eq!(sum, shared.from_disk_micros.load(Ordering::Relaxed));
                assert_eq!(r.bytes.load(Ordering::Relaxed) != 0, pipelines.stats().from_disk != 0);
            }
            (pipelines.stats().made, pipelines.stats().from_disk)
        };
        assert_eq!(run(&[1, 2, 3]), (3, 0));
        assert_eq!(run(&[1, 2, 3, 4]), (4, 3));
        // Compiled without being drawn with, and only once.
        let pipelines = Pipelines::with(&device, pack.clone(), 1, Some(open())).unwrap();
        assert_eq!([5, 5, 4].map(|m| pipelines.keep(&with_mask(m), false).expect("kept")), [true, false, false]);
        assert!(pipelines.keep(&described(77, None, depth_alone()), false).unwrap_err().contains("no finished vertex program"));
        assert_eq!((pipelines.stats().made, pipelines.shared.all.read().unwrap().len()), (0, 0));
        drop(pipelines);
        // Under a name stands what belongs to another: the driver, or the API in front of it, refuses it, and it is made anew.
        let files = open();
        let names: Vec<Name> = [1, 2].map(|m| {
            let idle = Pipelines::new(&device, pack.clone(), 0).unwrap();
            let recipe = idle.shared.recipe(&with_mask(m), false).unwrap().1;
            recipe.name_with(&pack.find(V_TRIANGLE, Stage::Vertex).unwrap().code, None)
        }).to_vec();
        let (first, second) = (files.get(names[0]).expect("the first"), files.get(names[1]).expect("the second"));
        files.put(names[0], second);
        files.put(names[1], vec![1; 100]);
        drop(files);
        let (made, from_disk) = run(&[1, 2, 5]);
        assert!(made == 3 && from_disk <= 2, "{from_disk} of {made} from what was not theirs");
        assert_eq!(run(&[2]), (1, 1));
        println!("{} bytes a pipeline", first.len());
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn where_the_driver_refuses_a_program_its_plain_form_runs() {
        if separate_refusals("where_the_driver_refuses_a_program_its_plain_form_runs") {
            return;
        }
        use super::super::bindings::tests::COMPUTE;
        use super::super::compiled::{Compiled, card, tests::folder};
        // The usual form declares a UAV that the pack does not bind. Refusal must retry in play and during preparation.
        const LAMP: u64 = 0x0679_6b9a_23b4_a7b1;
        const BAD: &str = "RWByteAddressBuffer outbuf : register(u4); [numthreads(1,1,1)] void main() { outbuf.Store(0, 42); }";
        const GOOD: &str = "[numthreads(1,1,1)] void main() {}";
        let (Some(usual), Some(plain)) = (compiled("cs_6_0", BAD), compiled("cs_6_0", GOOD)) else { return };
        let device = device().unwrap_or_else(software_device);
        let form = |form, bindings, code: &[u8]| (LAMP, 3, form, bindings, code.to_vec());
        let pack = Arc::new(pack("plain", &[form(0, Data::of(COMPUTE).written(), &usual), form(3, Vec::new(), &plain)]));
        assert!(pack.packed(LAMP, Stage::Compute).is_none());
        let at = folder("plain");
        let open = |threads| {
            let kept = Compiled::open(&at, card(&device).expect("the card")).unwrap();
            Pipelines::with(&device, pack.clone(), threads, Some(kept)).unwrap()
        };
        let of = Pipeline::compute(LAMP, 0);
        {
            let pipelines = open(1);
            let made = pipelines.get(&of, false);
            assert!(made.wait(Duration::from_secs(20)).is_some(), "{:?}", made.failed());
            assert_eq!(pipelines.stats().failed, 0);
        }
        {
            let pipelines = open(0);
            assert_eq!(pipelines.missing(&of, false).unwrap().0, Missing::Nothing);
            assert!(!pipelines.keep(&of, false).unwrap());
        }
        std::fs::remove_dir_all(&at).unwrap();
        {
            let pipelines = open(0);
            assert!(pipelines.keep(&of, false).unwrap());
            assert_eq!(pipelines.missing(&of, false).unwrap().0, Missing::Nothing);
        }
        std::fs::remove_dir_all(&at).unwrap();
        {
            let pipelines = open(0);
            let scan = Scan::default();
            let job = scan.check(&pipelines, &of, false).unwrap().unwrap();
            assert!(job.keep(&pipelines, &of, false).unwrap());
            assert!(scan.check(&pipelines, &of, false).unwrap().is_none());
            assert_eq!(pipelines.missing(&of, false).unwrap().0, Missing::Nothing);
        }
        std::fs::remove_dir_all(&at).unwrap();
    }

    /// D3D12's own checks work on the software device as on the card: what the runs over the game's pipelines there are worth.
    #[test]
    fn the_software_device_refuses_what_is_wrong_too() {
        if separate_refusals("the_software_device_refuses_what_is_wrong_too") {
            return;
        }
        let (Some(card), Some(pack)) = (device(), small_pack("software")) else { return };
        for device in [card, software_device()] {
            let pipelines = Pipelines::new(&device, pack.clone(), 1).unwrap();
            let long = Duration::from_secs(20);
            assert!(pipelines.get(&described(V_TRIANGLE, None, depth_alone()), false).wait(long).is_some());
            // A program that reads what its binding data does not name.
            let forgotten = pipelines.get(&described(V_FORGOTTEN, None, depth_alone()), false);
            assert!(forgotten.wait(long).is_none() && forgotten.failed().unwrap().contains("refuses it"));
            // A state that cannot be: a sample of none.
            let no_sample = pipelines.get(&described(V_TRIANGLE, None, Graphics { samples: DXGI_SAMPLE_DESC { Count: 0, Quality: 0 }, ..depth_alone() }), false);
            assert!(no_sample.wait(long).is_none() && no_sample.failed().unwrap().contains("refuses it"));
            // Two programs that do not fit, past our own look at them.
            let idle = Pipelines::new(&device, pack.clone(), 0).unwrap();
            let target = Graphics { targets: drawing_to(&[DXGI_FORMAT_R8G8B8A8_UNORM]), ..depth_alone() };
            let made = idle.get(&described(V_TRIANGLE, Some(P_TAKING), target), false);
            let recipe = made.recipe.as_ref().unwrap();
            let [first, pixel] = [(V_TRIANGLE, Stage::Vertex), (P_TAKING, Stage::Pixel)].map(|(h, stage)| pack.find(h, stage).unwrap().code);
            assert!(recipe.make_of(&idle.shared.device, &first, Some(&pixel), None).unwrap_err().contains("refuses it"));
        }
    }

    #[test]
    fn what_cannot_be_made_says_why() {
        if separate_refusals("what_cannot_be_made_says_why") {
            return;
        }
        let (Some(device), Some(pack)) = (device(), small_pack("why")) else { return };
        let pipelines = Pipelines::new(&device, pack.clone(), 2).unwrap();
        let why = |p: &Pipeline, quad| {
            let made = pipelines.get(p, quad);
            assert!(made.wait(Duration::from_secs(20)).is_none());
            made.failed().expect("a reason").to_owned()
        };
        let target = Graphics { targets: drawing_to(&[DXGI_FORMAT_R8G8B8A8_UNORM]), ..depth_alone() };
        assert_eq!(why(&described(77, None, depth_alone()), false), "no finished vertex program 000000000000004d in the pack");
        assert_eq!(why(&described(V_TRIANGLE, Some(P_TAKING), target.clone()), true), "no finished quad mask pixel program 0000000000000004 in the pack");
        assert_eq!(
            why(&described(V_TRIANGLE, Some(P_TAKING), target.clone()), false),
            "vertex 0000000000000002 with pixel 0000000000000004: the pixel program takes texcoord0 (row 1, xy), which nobody hands on"
        );
        assert!(why(&described(V_FORGOTTEN, None, depth_alone()), false).starts_with("vertex 0000000000000005: the card refuses it: "));
        let two_firsts = Pipeline { mesh: Some(M_TRIANGLE), ..described(V_TRIANGLE, None, depth_alone()) };
        assert!(why(&two_firsts, false).contains("neither a compute program nor"));
        assert!(why(&Pipeline { graphics: None, ..described(V_TRIANGLE, None, target) }, false).contains("neither a compute program nor"));
        let stats = pipelines.stats();
        assert_eq!((stats.made, stats.failed, stats.waiting), (0, 6, 0));
        // A refusal is an answer like any other: asked for again it is the same.
        assert_eq!(why(&two_firsts, false), why(&two_firsts, false));
        assert_eq!(pipelines.stats().failed, 6);

        // Nobody makes these: a wait ends by itself, and with the renderer.
        let idle = Pipelines::new(&device, pack, 0).unwrap();
        let never = idle.get(&described(V_TRIANGLE, None, depth_alone()), false);
        assert!(never.wait(Duration::from_millis(5)).is_none() && never.failed().is_none());
        assert!(!never.set(&Card::new(device).list));
        drop(idle);
        assert_eq!(never.failed(), Some("given up: the renderer ends"));
        assert!(never.wait(Duration::from_secs(20)).is_none());
    }

    const SIZE: u32 = 4;

    /// A depth target of four by four pixels and a queue to draw to it.
    struct Card {
        device: ID3D12Device,
        queue: ID3D12CommandQueue,
        allocator: ID3D12CommandAllocator,
        list: ID3D12GraphicsCommandList6,
        fence: ID3D12Fence,
        depth: ID3D12Resource,
        view: ID3D12DescriptorHeap,
        /// Those the programs see: empty, but every root signature of ours wants them set.
        heaps: [Option<ID3D12DescriptorHeap>; 2],
        back: ID3D12Resource,
        place: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    }

    impl Card {
        fn new(device: ID3D12Device) -> Self {
            // SAFETY: plain creations on a live device; the descriptions live through their calls.
            unsafe {
                let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).unwrap();
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                let list: ID3D12GraphicsCommandList6 = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                list.Close().unwrap();
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                    Width: u64::from(SIZE),
                    Height: SIZE,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: DXGI_FORMAT_D32_FLOAT,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Flags: D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
                    ..Default::default()
                };
                let clear = D3D12_CLEAR_VALUE { Format: desc.Format, Anonymous: D3D12_CLEAR_VALUE_0 { DepthStencil: D3D12_DEPTH_STENCIL_VALUE { Depth: 1.0, Stencil: 0 } } };
                let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
                let mut depth: Option<ID3D12Resource> = None;
                device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_DEPTH_WRITE, Some(&clear), &mut depth).unwrap();
                let depth = depth.unwrap();
                let heap = |kind, flags| device.CreateDescriptorHeap::<ID3D12DescriptorHeap>(&D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: 1, Flags: flags, NodeMask: 0 }).unwrap();
                let view = heap(D3D12_DESCRIPTOR_HEAP_TYPE_DSV, D3D12_DESCRIPTOR_HEAP_FLAG_NONE);
                let heaps = [D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER].map(|kind| Some(heap(kind, D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE)));
                device.CreateDepthStencilView(&depth, None, view.GetCPUDescriptorHandleForHeapStart());
                let (mut place, mut total) = (D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(), 0);
                device.GetCopyableFootprints(&desc, 0, 1, 0, Some(&mut place), None, None, Some(&mut total));
                let back = buffer(&device, D3D12_HEAP_TYPE_READBACK, total, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST).unwrap();
                let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
                Self { device, queue, allocator, list, fence, depth, view, heaps, back, place }
            }
        }

        /// The depths of the picture after a clear to 1 and one draw of three vertices (or one mesh), with the words set by the plan.
        fn draw(&self, made: &Made, mesh: bool, word: impl Fn(Source) -> u32) -> [[f32; SIZE as usize]; SIZE as usize] {
            assert!(made.wait(Duration::from_secs(20)).is_some(), "{:?}", made.failed());
            // SAFETY: a list of ours, run and waited for before anything it uses goes.
            unsafe {
                self.allocator.Reset().unwrap();
                self.list.Reset(&self.allocator, None).unwrap();
                assert!(made.set(&self.list));
                self.list.SetDescriptorHeaps(&self.heaps);
                self.list.SetGraphicsRootSignature(made.signature.as_ref());
                for stage in &made.plan.stages {
                    let Some(words) = &stage.words else { continue };
                    let WordsAt::Constants { param } = words.at else { panic!("no room for a few words?") };
                    // (What no program asks for is nonsense, so that one that reads it is seen.)
                    let mut values = vec![0xdead_beef_u32; words.count as usize];
                    words.from.iter().for_each(|&(at, from)| values[at as usize] = word(from));
                    self.list.SetGraphicsRoot32BitConstants(param, words.count, values.as_ptr().cast(), 0);
                }
                let view = self.view.GetCPUDescriptorHandleForHeapStart();
                self.list.ClearDepthStencilView(view, D3D12_CLEAR_FLAG_DEPTH, 1.0, 0, None);
                self.list.OMSetRenderTargets(0, None, false, Some(&view));
                self.list.RSSetViewports(&[D3D12_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: SIZE as f32, Height: SIZE as f32, MinDepth: 0.0, MaxDepth: 1.0 }]);
                self.list.RSSetScissorRects(&[windows::Win32::Foundation::RECT { left: 0, top: 0, right: SIZE as i32, bottom: SIZE as i32 }]);
                if mesh {
                    self.list.DispatchMesh(1, 1, 1);
                } else {
                    self.list.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                    self.list.DrawInstanced(3, 1, 0, 0);
                }
                self.list.ResourceBarrier(&[transition(&self.depth, D3D12_RESOURCE_STATE_DEPTH_WRITE, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                let to = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&self.back),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: self.place },
                };
                let from = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&self.depth),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                };
                self.list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                self.list.ResourceBarrier(&[transition(&self.depth, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_DEPTH_WRITE)]);
                self.list.Close().unwrap();
                self.queue.ExecuteCommandLists(&[Some(self.list.cast().unwrap())]);
                let value = self.fence.GetCompletedValue() + 1;
                self.queue.Signal(&self.fence, value).unwrap();
                // (Without an event the call itself waits.)
                self.fence.SetEventOnCompletion(value, windows::Win32::Foundation::HANDLE::default()).unwrap();
                self.device.GetDeviceRemovedReason().unwrap();
                let at = mapped(&self.back).unwrap() as *const f32;
                let picture = std::array::from_fn(|y| std::array::from_fn(|x| at.add(y * self.place.Footprint.RowPitch as usize / 4 + x).read()));
                self.back.Unmap(0, None);
                picture
            }
        }
    }

    /// Drawn on the card: the words go where the plan says, a rectangle of three corners is drawn whole, and the quad mask leaves out the
    /// pixels it should, behind each kind of first stage.
    #[test]
    fn rectangles_are_whole_and_the_quad_mask_leaves_pixels_out() {
        let (Some(device), Some(pack)) = (device(), small_pack("drawn")) else { return };
        complaints(&device);
        let pipelines = Pipelines::new(&device, pack, 2).unwrap();
        let card = Card::new(device.clone());
        let word = |mask: u32| move |from| match from {
            Source::Constant { slot: 1, dword: 3 } => 0.25f32.to_bits(),
            Source::QuadMask => mask,
            Source::Zero => 0,
            other => panic!("{other:?}"),
        };
        let rectangle = |vertex| described(vertex, None, Graphics { topology: TOPOLOGY_RECTANGLES, ..depth_alone() });
        let mesh = Pipeline { compute: None, mesh: Some(M_TRIANGLE), vertex: None, pixel: None, graphics: Some(depth_alone()), form: 0 };
        let kinds = [(described(V_TRIANGLE, None, depth_alone()), false), (rectangle(V_CORNERS), false), (mesh, true)];
        // As a triangle the three corners leave a part of the picture empty: what the geometry stage is for.
        let half = card.draw(&pipelines.get(&described(V_CORNERS, None, depth_alone()), false), false, word(0));
        assert!(half.iter().flatten().filter(|&&d| d == 1.0).count() >= 6, "{half:?}");
        for (p, is_mesh) in &kinds {
            assert_eq!(card.draw(&pipelines.get(p, false), *is_mesh, word(0)), [[0.25; 4]; 4]);
            for mask in 0..16u32 {
                let want: [[f32; 4]; 4] = std::array::from_fn(|y| std::array::from_fn(|x| if mask >> (x & 1 | (y & 1) << 1) & 1 != 0 { 0.25 } else { 1.0 }));
                assert_eq!(card.draw(&pipelines.get(p, true), *is_mesh, word(mask)), want, "mask {mask:04b}");
            }
        }
        // A bias in steps of the engine's 16-bit depth is as many of those on the card.
        let mut g = depth_alone();
        g.rasterizer.DepthBias = depth_bias(DXGI_FORMAT(118), 4);
        let near = |from| if from == (Source::Constant { slot: 1, dword: 3 }) { 0.75f32.to_bits() } else { 0 };
        assert_eq!(card.draw(&pipelines.get(&described(V_TRIANGLE, None, g), false), false, near), [[0.75 + 4.0 / 65536.0; 4]; 4]);
        assert_eq!(complaints(&device), Vec::<String>::new());
    }

    /// Whichever three of a rectangle's corners the engine gives, and in whatever order: all of it is drawn, with the right values at every pixel, and
    /// it faces as the three do. Three that are no such corners, or lie at different distances, stay the triangle they are.
    #[test]
    fn a_rectangles_fourth_corner_follows_from_any_three() {
        // The word: which corner each vertex is, two bits a vertex; 256: the third lies further in; 512: it lies further away.
        const BOTH: &str = "cbuffer W : register(b0) { uint4 w[1]; };
            struct V { float4 at : SV_Position;
            #ifdef COLOUR
                COLOUR colour : COLOR0;
            #endif
            #ifdef FIRST
                FIRST first : TEXCOORD0;
            #endif
            #ifdef SECOND
                SECOND second : TEXCOORD1;
            #endif
            };
            void spread(float2 c, out float2 v) { v = c; }
            void spread(float2 c, out float4 v) { v = float4(c, 1 - c); }
            float2 back(float2 v) { return v; }
            float2 back(float4 v) { return (v.xy + 1 - v.zw) / 2; }
            float depth(float2 c) { return 0.1 + 0.5 * c.x + 0.25 * c.y; }
            V corner(uint n : SV_VertexID) {
                const uint which = w[0].y >> 2 * n & 3;
                float2 c = float2(which & 1, which >> 1);
                if (n == 2 && (w[0].y & 256) != 0) c = c / 2 + 0.25;
                const float far = n == 2 && (w[0].y & 512) != 0 ? 2 : 1;
                V v;
                v.at = far * float4(2 * c.x - 1, 1 - 2 * c.y, depth(c), 1);
            #ifdef COLOUR
                spread(c, v.colour);
            #endif
            #ifdef FIRST
                spread(c, v.first);
            #endif
            #ifdef SECOND
                spread(c, v.second);
            #endif
                return v;
            }
            float pixel(V v) : SV_Depth {
                float2 c = 0; float n = 0;
            #ifdef COLOUR
                c += back(v.colour); ++n;
            #endif
            #ifdef FIRST
                c += back(v.first); ++n;
            #endif
            #ifdef SECOND
                c += back(v.second); ++n;
            #endif
                return depth(c / n);
            }";
        // What the vertex programs of the game's hand on. (The first of them nothing but the place, so the depth is that one's.)
        const KINDS: [&str; 5] = [
            "",
            "#define FIRST float2",
            "#define FIRST float4",
            "#define FIRST float4\n#define SECOND float4",
            "#define COLOUR float4\n#define FIRST float2",
        ];
        let Some(device) = device() else { return };
        let mut programs = Vec::new();
        for (values, hash) in KINDS.iter().zip((10..).step_by(2)) {
            // (One of the two is the program, by its name.)
            let source = |entry: &str| format!("{values}\n{}", BOTH.replace(entry, "main("));
            let Some(vertex) = compiled("vs_6_0", &source("corner(")) else { return };
            programs.push((hash, 1, 0, Data { words: vec![[1, 1, 0, 3]], ..Data::of(VERTEX) }.written(), vertex));
            if !values.is_empty() {
                programs.push((hash + 1, 2, 0, Data::of(PIXEL).written(), compiled("ps_6_0", &source("pixel(")).unwrap()));
            }
        }
        complaints(&device);
        let pipelines = Pipelines::new(&device, Arc::new(pack("corners", &programs)), 2).unwrap();
        let card = Card::new(device.clone());
        let near = |a: [[f32; 4]; 4], b: [[f32; 4]; 4]| a.iter().flatten().zip(b.iter().flatten()).all(|(a, b)| (a - b).abs() < 1e-5);
        let orders: Vec<[u32; 3]> = (0..64).map(|n| [n & 3, n >> 2 & 3, n >> 4]).filter(|[a, b, c]| a != b && b != c && a != c).collect();
        assert_eq!(orders.len(), 24);
        for (values, hash) in KINDS.iter().zip((10..).step_by(2)) {
            let of = |topology| {
                let mut g = Graphics { topology, ..depth_alone() };
                g.rasterizer.CullMode = D3D12_CULL_MODE_BACK;
                pipelines.get(&described(hash, (!values.is_empty()).then_some(hash + 1), g), false)
            };
            let (rectangles, triangles) = (of(TOPOLOGY_RECTANGLES), of(D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE.0));
            for order in &orders {
                let draw = |with: &Arc<Made>, more: u32| {
                    let word = order[0] | order[1] << 2 | order[2] << 4 | more;
                    card.draw(with, false, |from| match from {
                        Source::Constant { slot: 1, dword: 3 } => word,
                        Source::QuadMask | Source::Zero => 0,
                        other => panic!("{other:?}"),
                    })
                };
                // (Its rows go down, so it turns to the right if this is more than nothing.)
                let [a, b, c] = order.map(|n| [n & 1, n >> 1].map(|n| n as i32));
                let front = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]) > 0;
                let at = |n: usize| (n as f32 + 0.5) / 4.0;
                let want = std::array::from_fn(|y| std::array::from_fn(|x| if front { 0.1 + 0.5 * at(x) + 0.25 * at(y) } else { 1.0 }));
                let got = draw(&rectangles, 0);
                assert!(near(got, want), "{values:?}, corners {order:?}: {got:?}, not {want:?}");
                for more in [256, 512] {
                    let (got, want) = (draw(&rectangles, more), draw(&triangles, more));
                    assert!(near(got, want), "{values:?}, corners {order:?} and {more}: {got:?}, not {want:?}");
                    assert_eq!(got.iter().flatten().any(|&d| d != 1.0), front, "{values:?}, corners {order:?} and {more}: {got:?}");
                }
            }
        }
        assert_eq!(complaints(&device), Vec::<String>::new());
    }

    /// What [`values::misfit`] says is what D3D12 says, on the card and in software; and what it takes gets the values it asks for, also
    /// where they lie in other places than they are taken from.
    #[test]
    fn values_are_matched_as_d3d12_matches_them() {
        if separate_refusals("values_are_matched_as_d3d12_matches_them") {
            return;
        }
        // Handed on: A in row 1, B and C side by side in row 2, a whole number in row 3.
        const CORNER: &str = "struct V { float4 at : SV_Position; float4 a : A; float2 b : B; float2 c : C; nointerpolation uint id : ID; };
            V corner(uint n) { V v; v.at = float4(n == 2 ? 3 : -1, n == 1 ? -3 : 1, 0.5, 1); v.a = float4(0.1, 0.2, 0.3, 0.4); v.b = float2(0.5, 0.55); v.c = float2(0.6, 0.65); v.id = 7; return v; }";
        let vertex = format!("{CORNER} V main(uint n : SV_VertexID) {{ return corner(n); }}");
        let mesh = format!(
            "{CORNER} [outputtopology(\"triangle\")] [numthreads(1, 1, 1)] void main(out vertices V v[3], out indices uint3 t[1]) {{
                SetMeshOutputCounts(3, 1); t[0] = uint3(0, 1, 2); for (uint n = 0; n < 3; ++n) v[n] = corner(n); }}"
        );
        // What a pixel program takes, what it writes as the depth, and that depth behind the vertex and behind the mesh program. None: they
        // do not go together.
        const REFUSED: Option<f32> = None;
        let pixels = [
            ("float4 a : A", "a.y", Some(0.2), Some(0.2)),
            ("float4 a : A, float2 b : B, float2 c : C, nointerpolation uint id : ID", "c.y", Some(0.65), Some(0.65)),
            // Fewer components than are handed on.
            ("float2 a : A", "a.y", Some(0.2), REFUSED),
            ("float c : C", "c", REFUSED, REFUSED),
            // More.
            ("float4 a : A, float4 b : B", "b.y", REFUSED, REFUSED),
            // In another row; in another row and other columns.
            ("float2 b : B", "b.y", REFUSED, Some(0.55)),
            ("float2 c : C", "c.y", REFUSED, Some(0.65)),
            ("nointerpolation uint id : ID, float2 b : B", "id / 16.0 + b.x / 2", REFUSED, Some(0.6875)),
            // Of another kind: signed, or not as exact.
            ("float4 a : A, float2 b : B, float2 c : C, nointerpolation int id : ID", "id / 16.0", REFUSED, REFUSED),
            ("float4 a : A, min16float2 b : B", "b.y", REFUSED, REFUSED),
            // Not handed on, or only behind one of the two.
            ("float d : D", "d", REFUSED, REFUSED),
            ("uint layer : SV_RenderTargetArrayIndex", "layer + 0.5", REFUSED, REFUSED),
            ("uint triangle_ : SV_PrimitiveID", "triangle_ + 0.75", Some(0.75), REFUSED),
            ("bool front : SV_IsFrontFace", "front ? 0.25 : 0.75", Some(0.75), Some(0.75)),
            ("float3 place : SV_Barycentrics", "(place.x + place.y + place.z) / 2", Some(0.5), Some(0.5)),
        ];
        let sources = pixels.map(|(takes, value, ..)| format!("float main(float4 at : SV_Position, {takes}) : SV_Depth {{ return {value}; }}"));
        let (Some(card), Some(vertex), Some(mesh)) = (device(), compiled("vs_6_0", &vertex), compiled("ms_6_5", &mesh)) else { return };
        let mut programs = vec![(1, 1, 0, Data::of(VERTEX).written(), vertex), (2, 4, 0, Data::of(MESH).written(), mesh)];
        programs.extend(sources.iter().zip(10..).map(|(source, hash)| (hash, 2, 0, Data::of(PIXEL).written(), compiled("ps_6_1", source).unwrap())));
        let pack = Arc::new(pack("matched", &programs));
        for device in [card, software_device()] {
            let card = Card::new(device.clone());
            let idle = Pipelines::new(&device, pack.clone(), 0).unwrap();
            for (&(takes, _, behind_vertex, behind_mesh), hash) in pixels.iter().zip(10..) {
                let after = |vertex, mesh| Pipeline { compute: None, mesh, vertex, pixel: Some(hash), graphics: Some(depth_alone()), form: 0 };
                for (p, want) in [(after(Some(1), None), behind_vertex), (after(None, Some(2)), behind_mesh)] {
                    let is_mesh = p.mesh.is_some();
                    let made = idle.get(&p, false);
                    let recipe = made.recipe.as_ref().unwrap();
                    let (Pixel::Of(pixel), first) = (&recipe.programs.pixel, &recipe.programs.first) else { panic!() };
                    let ours = values::misfit(&values::handed_on(&first.code).unwrap(), &values::taken(&pixel.code).unwrap(), is_mesh);
                    made.finish(recipe.make_of(&idle.shared.device, &first.code, Some(&pixel.code), None));
                    let it = format!("{takes}, behind {}: we say {ours:?}, D3D12 {:?}", if is_mesh { "a mesh program" } else { "a vertex program" }, made.failed());
                    assert_eq!((ours.is_none(), made.state().is_some()), (want.is_some(), want.is_some()), "{it}");
                    if let Some(want) = want {
                        let drawn = card.draw(&made, is_mesh, |from| panic!("{from:?}"));
                        assert!(drawn.iter().flatten().all(|d| (d - want).abs() < 1e-4), "{it}: {drawn:?}");
                    }
                }
            }
        }
    }

    /// The program we embed is signed, takes the position alone and at the row the finished programs hand it on.
    #[test]
    fn the_quad_masks_program_is_its_sources_signed_and_takes_the_position_alone() {
        assert!(QUAD_MASK_SHADER.starts_with(b"DXBC") && QUAD_MASK_SHADER[4..20].iter().any(|&b| b != 0), "compiled with dxil.dll beside dxc.exe");
        let taken = values::taken(QUAD_MASK_SHADER).unwrap();
        assert_eq!(taken.iter().map(ToString::to_string).collect::<Vec<_>>(), ["sv_position0 (row 0, xyzw)"]);
        assert_eq!(QUAD_MASK_BINDINGS.word_count(), 4);
        let Some(again) = compiled("ps_6_0", include_str!("../../shaders/quad_mask.hlsl")) else { return };
        // (Another version of the compiler gives other bytes for the same instructions.)
        let same = again == QUAD_MASK_SHADER || listing(&again) == listing(QUAD_MASK_SHADER);
        assert!(same, "shaders/quad_mask.dxil is not this source's compile: make it again as its header says");
    }

    // -------------------------------------------------------------------
    // With the game's files and on the card.
    // -------------------------------------------------------------------

    fn kind(p: &Pipeline, quad: bool) -> String {
        let Some(g) = &p.graphics else { return "compute".to_owned() };
        let first = if p.mesh.is_some() { "mesh" } else { "vertex" };
        let shape = match g.topology {
            TOPOLOGY_RECTANGLES => ", rectangles",
            TOPOLOGY_QUADS => ", quads",
            _ => "",
        };
        format!("{first}{}{shape}{}", if p.pixel.is_some() { " with pixel" } else { " alone" }, if quad { ", quad mask" } else { "" })
    }

    /// Whether the programs fit each other only in joined forms.
    fn joined_only(pack: &Pack, p: &Pipeline) -> bool {
        let (Some(first), Some(pixel)) = (p.mesh.and_then(|h| pack.find(h, Stage::Mesh)), p.pixel.and_then(|h| pack.find(h, Stage::Pixel))) else { return false };
        values::misfit(&values::handed_on(&first.code).unwrap(), &values::taken(&pixel.code).unwrap(), true).is_some()
    }

    /// `why` without what differs from pipeline to pipeline: its hashes.
    fn class(why: &str) -> String {
        why.split(' ').map(|w| if w.trim_end_matches([':', ',']).len() == 16 && w.bytes().take(16).all(|b| b.is_ascii_hexdigit()) { "*" } else { w }).collect::<Vec<_>>().join(" ")
    }

    /// How a run over some of the game's pipelines went.
    #[derive(Default)]
    struct Went {
        /// By kind: made, not made.
        kinds: BTreeMap<String, [usize; 2]>,
        /// By reason: how many, and the first few as they were told.
        failed: BTreeMap<String, (usize, Vec<String>)>,
        /// What the debug layer said of those that were made.
        said: BTreeMap<String, usize>,
        /// Those made, each counted once.
        made: u64,
        milliseconds: f64,
        longest: f64,
    }

    impl Went {
        fn print(&self, began: Instant) {
            let [made, not] = [0, 1].map(|i| self.kinds.values().map(|k| k[i]).sum::<usize>());
            println!("{made} made and {not} not in {:.1?}; the threads were at it for {:.0} ms, {:.1} ms each, the slowest {:.0} ms", began.elapsed(), self.milliseconds, self.milliseconds / self.made.max(1) as f64, self.longest);
            self.kinds.iter().for_each(|(k, [made, not])| println!("  {k}: {made} made, {not} not"));
            for (class, (n, some)) in &self.failed {
                println!("not made, {n}: {class}\n    such as {}", some.join("\n    or      "));
            }
            self.said.iter().for_each(|(what, n)| println!("the debug layer on those made, {n}: {}", what.chars().take(260).collect::<String>()));
        }
    }

    fn watched() -> bool {
        std::env::var_os("TEQUILA_D3D_DEBUG").is_some()
    }

    /// Makes `these` on eight threads and adds how it went.
    fn make(device: &ID3D12Device, pack: &Arc<Pack>, these: &[(&Pipeline, bool)], went: &mut Went) {
        let most = Duration::from_secs(120);
        let pipelines = Pipelines::new(device, pack.clone(), 8).unwrap();
        let made: Vec<Arc<Made>> = these.iter().map(|(p, quad)| pipelines.prepare(p, *quad)).collect();
        for ((p, quad), made) in these.iter().zip(&made) {
            let is_made = made.wait(most).is_some();
            went.kinds.entry(kind(p, *quad)).or_default()[usize::from(!is_made)] += 1;
        }
        let stats = pipelines.stats();
        went.made += stats.made;
        went.milliseconds += stats.milliseconds;
        went.longest = went.longest.max(stats.longest_milliseconds);
        complaints(device).into_iter().for_each(|s| *went.said.entry(s).or_default() += 1);
        // (The debug layer does not say of whom it speaks: what the card refused is made once more, each alone.)
        let again = Pipelines::new(device, pack.clone(), 1).unwrap();
        for ((p, quad), made) in these.iter().zip(&made).filter(|m| m.1.state().is_none()) {
            let mut why = made.failed().unwrap_or("not made in two minutes").to_owned();
            if watched() && why.contains("the card refuses it") {
                again.get(p, *quad).wait(most);
                complaints(device).iter().for_each(|s| why = format!("{why} | {s}"));
            }
            let e = went.failed.entry(class(&why)).or_default();
            e.0 += 1;
            if e.1.len() < 4 {
                e.1.push(why);
            }
        }
    }

    /// The device a run is on: the card, or Windows' own in software (`TEQUILA_WARP`, 1 or 0, against what the run takes by itself).
    ///
    /// What makes a pipeline right or wrong (its root signature, its programs, how they fit, its state) D3D12 checks by itself before the
    /// driver sees it, so the software device tells it as well, in a twentieth of the time. And it leaves nothing on the disk: the driver
    /// keeps every pipeline it makes, some 80 KB each, which for all of the game's are many gigabytes nobody reads again. What it cannot
    /// make are the 1,230 compute programs that want waves of 32: it has waves of 4.
    fn chosen_device(software: bool) -> ID3D12Device {
        // (Also for the software device: it turns the debug layer on where that is asked for.)
        let device = device().expect("a D3D12 device");
        let software = std::env::var("TEQUILA_WARP").map_or(software, |v| v != "0");
        let device = if software { software_device() } else { device };
        // SAFETY: plain questions.
        let on = unsafe { factory().EnumAdapterByLuid::<IDXGIAdapter1>(device.GetAdapterLuid()).unwrap().GetDesc1().unwrap() };
        println!("on {}", String::from_utf16_lossy(&on.Description).trim_end_matches('\0'));
        device
    }

    fn factory() -> IDXGIFactory4 {
        // SAFETY: a plain creation.
        unsafe { CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)) }.unwrap()
    }

    fn software_device() -> ID3D12Device {
        let mut made: Option<ID3D12Device> = None;
        // SAFETY: plain creations.
        unsafe { D3D12CreateDevice(&factory().EnumWarpAdapter::<IDXGIAdapter1>().unwrap(), windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0, &mut made) }.unwrap();
        made.unwrap()
    }

    /// Pass the two-program make-pack output (or the complete pack) to check actual GPU pipeline creation.
    #[test]
    fn reno4_marked_pack_builds_both_lut_pipelines() {
        let Some(path) = std::env::var_os("TEQUILA_RENO4_TEST_PACK") else {
            eprintln!("Set TEQUILA_RENO4_TEST_PACK to run the optional LUT pipeline check");
            return;
        };
        let device = chosen_device(false);
        let pack = Arc::new(Pack::open(std::path::Path::new(&path)).unwrap());
        let pipelines = Pipelines::new(&device, pack.clone(), 1).unwrap();
        let mut marked = std::collections::HashSet::new();
        let mut roots = 0usize;
        for (hash, stage) in pack.programs().filter(|&(h, stage)| super::super::hdr_hooks::accepts(h, stage)) {
            let program = pack.program(hash, stage).unwrap();
            assert!(program.bindings.reno4, "unmarked {hash:016x} {stage:?}");
            let stages = [(stage, &*program.bindings)];
            let sig = rootsig::build(&stages, false).unwrap();
            rootsig::tests::assert_agrees(&sig, &stages);
            assert!(sig.plan.reno4.is_some(), "{hash:016x} {stage:?}");
            // SAFETY: a root signature serialized by D3D12 for this exact stage.
            let _gpu_root = unsafe { device.CreateRootSignature::<ID3D12RootSignature>(0, &sig.bytes) }.unwrap();
            marked.insert(hash);
            roots += 1;
        }
        println!("RenoDX.4 {} marked programs, {roots} native root signatures validated", marked.len());
        if pack.programs().count() > 2 {
            assert!(marked.len() >= 159, "expected the full RenoDX program set");
            for hash in [0x6318_f669_e4f1_7d65, 0x7c64_9c42_2f62_08e4, 0xfd46_5200_3220_8bed] {
                assert!(marked.contains(&hash), "required override {hash:016x} missing");
            }
        }
        for hash in [0x9cf3_5ba0_2ea5_89f6, 0x56a4_ccd7_485c_a6c1] {
            assert!(pack.program(hash, Stage::Compute).unwrap().bindings.reno4);
            let of = Pipeline::compute(hash, 0);
            let ahead = pipelines.prepare(&of, false);
            let made = pipelines.get(&of, false);
            assert!(Arc::ptr_eq(&ahead, &made));
            assert!(made.plan.reno4.is_some(), "{hash:016x} {:?}", made.failed());
            assert!(made.wait(Duration::from_secs(60)).is_some(), "{hash:016x} {:?}", made.failed());
            println!("RenoDX LUT {hash:016x} D3D12 PSO ready, b13 space50 at {:?}", made.plan.reno4);
        }
    }

    /// The pairs that do not fit as they are, given to D3D12 all the same: it takes none of them. So our own look at the values refuses
    /// nothing that would have worked, and the software device does tell a wrong pipeline from a right one.
    #[test]
    #[ignore = "needs the pack and the list of the game's pipelines"]
    fn what_does_not_fit_d3d12_refuses_too() {
        let device = chosen_device(true);
        let pack = Arc::new(Pack::open(&real()).unwrap());
        let pipelines = Pipelines::new(&device, pack.clone(), 0).unwrap();
        let (mut asked, mut taken) = (std::collections::BTreeSet::new(), Vec::new());
        for p in created::pipelines(&created::real()).unwrap() {
            if asked.contains(&(p.mesh, p.pixel)) || !joined_only(&pack, &p) {
                continue;
            }
            asked.insert((p.mesh, p.pixel));
            for (quad, stage) in [(false, Stage::Pixel), (true, Stage::Quad)] {
                let made = pipelines.get(&p, quad);
                let recipe = made.recipe.as_ref().unwrap();
                let (first, pixel) = (pack.find(p.mesh.unwrap(), Stage::Mesh).unwrap(), pack.find(p.pixel.unwrap(), stage).unwrap());
                if recipe.make_of(&pipelines.shared.device, &first.code, Some(&pixel.code), None).is_ok() {
                    taken.push(recipe.programs.to_string());
                }
            }
        }
        println!("{} pairs, of which D3D12 takes {}: {taken:?}", asked.len(), taken.len());
        assert!(!asked.is_empty() && taken.is_empty());
    }

    /// (c) Some of each kind of the game's pipelines, one of each set of targets and blending, and every pair of programs that is joined.
    #[test]
    #[ignore = "needs the pack and the list of the game's pipelines; about a minute of the card"]
    fn a_sample_of_the_games_pipelines_is_made() {
        const OF_EACH_KIND: usize = 24;
        let device = chosen_device(false);
        let pack = Arc::new(Pack::open(&real()).unwrap());
        let all = created::pipelines(&created::real()).unwrap();
        let has = |p: &&Pipeline| Programs::of(&pack, p, false).is_ok();
        let mut kinds: BTreeMap<String, Vec<(&Pipeline, bool)>> = BTreeMap::new();
        let mut sample: Vec<(&Pipeline, bool)> = Vec::new();
        let (mut states, mut pairs) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
        for p in all.iter().filter(has) {
            for quad in [false, true] {
                if !(quad && p.compute.is_some()) {
                    kinds.entry(kind(p, quad)).or_default().push((p, quad));
                }
            }
            let Some(g) = &p.graphics else { continue };
            // (Words of a key: with the programs and what is not looked at here taken out of it.)
            let mut state = state();
            (state.blend, state.targets, state.depth_format, state.depth.DepthBoundsTestEnable) = (g.blend, g.targets, g.depth_format, g.depth.DepthBoundsTestEnable);
            if states.insert(key(&described(0, None, state), false)) {
                sample.push((p, false));
            }
            if !pairs.contains(&(p.mesh, p.pixel)) && joined_only(&pack, p) {
                pairs.insert((p.mesh, p.pixel));
                sample.extend([(p, false), (p, true)]);
            }
        }
        println!("{} sets of targets and blending, {} pairs that do not fit as they are", states.len(), pairs.len());
        for of in kinds.values() {
            sample.extend((0..OF_EACH_KIND.min(of.len())).map(|n| of[n * of.len() / OF_EACH_KIND.min(of.len())]));
        }
        let (began, mut went) = (Instant::now(), Went::default());
        make(&device, &pack, &sample, &mut went);
        went.print(began);
    }

    /// Every program of the pack that traces rays, on the card (the software device traces none).
    #[test]
    #[ignore = "needs a pack with programs that trace rays (`TEQUILA_TEST_PACK`)"]
    fn the_programs_that_trace_rays_are_made() {
        let device = chosen_device(false);
        let pack = Arc::new(Pack::open(&real()).unwrap());
        let of = |hash| Pipeline::compute(hash, 0);
        let all: Vec<Pipeline> = pack.programs().filter(|&(hash, stage)| stage == Stage::Compute && pack.find(hash, stage).is_some_and(|p| !p.bindings.structures.is_empty())).map(|(hash, _)| of(hash)).collect();
        let these: Vec<(&Pipeline, bool)> = all.iter().map(|p| (p, false)).collect();
        println!("{} programs trace rays", these.len());
        let (began, mut went) = (Instant::now(), Went::default());
        make(&device, &pack, &these, &mut went);
        went.print(began);
        assert!(!these.is_empty());
    }

    /// The title's own programs that `LARP_SHADER_REPLACE=0` puts in the place of ours, on the card: the compute ones by their form, and the pipelines of
    /// the pixel ones (`LARP_SHADER_REPLACE=0` for this test).
    #[test]
    #[ignore = "needs the pack (`TEQUILA_TEST_PACK`) and the list of the game's pipelines beside it"]
    fn the_titles_own_programs_are_made() {
        use super::super::{pack::TITLES, theirs};
        let device = chosen_device(false);
        let file = real();
        let pack = Arc::new(Pack::open(&file).unwrap());
        let titles: Vec<_> = pack.of_form(TITLES).collect();
        let pixels: Vec<u64> = titles.iter().filter(|t| t.1 != Stage::Compute).map(|t| t.0).collect();
        assert!(pixels.iter().all(|&hash| pack.joined(hash, Stage::Pixel).is_none() && pack.joined(hash, Stage::Quad).is_none()), "a pair of ours with theirs");
        let mut all: Vec<Pipeline> = titles.iter().filter(|t| t.1 == Stage::Compute).map(|t| Pipeline::compute(t.0, TITLES)).collect();
        let compute = all.len();
        let mut seen = std::collections::BTreeSet::new();
        let list = created::pipelines(&file.with_file_name("render.pipelines")).unwrap();
        all.extend(list.into_iter().filter(|p| p.pixel.is_some_and(|h| pixels.contains(&h) && theirs::wanted(h)) && seen.insert((p.mesh, p.vertex, p.pixel))));
        println!("{compute} compute programs, {} pipelines of {} pixel ones", seen.len(), pixels.len());
        let these: Vec<(&Pipeline, bool)> = all.iter().map(|p| (p, false)).collect();
        let (began, mut went) = (Instant::now(), Went::default());
        make(&device, &pack, &these, &mut went);
        went.print(began);
        assert!(compute > 100 && !seen.is_empty());
    }

    /// (d) All of the game's pipelines, on the software device. `TEQUILA_PART=2/10`: the second tenth; `TEQUILA_QUAD=1`: with the quad
    /// mask; `TEQUILA_KIND=compute`: those of kinds that begin so; `TEQUILA_EACH=programs`: one of each set of programs, `=states`: one of
    /// each graphics state with each set of targets a pixel program writes.
    ///
    /// The software device is not for everything. For some programs it needs half a minute and seven gigabytes, most of those mesh programs, and
    /// it goes on with its work behind the pipelines' making, so that a long run fills the memory: run it in parts. For the mesh programs the
    /// card is the better one (`TEQUILA_WARP=0`), first each set of programs and then each state: what D3D12 looks at is how the programs fit
    /// their signature and each other, the state in itself, and the state against what the pixel program writes. (The driver keeps some
    /// 130 KB on the disk for each new set of programs.)
    #[test]
    #[ignore = "needs the pack and the list of the game's pipelines; minutes of all processors"]
    fn every_pipeline_of_the_game_is_made() {
        // (So many at a time: a state takes memory for as long as it is kept.)
        const AT_A_TIME: usize = 500;
        let asked = |name: &str| std::env::var(name).unwrap_or_default();
        let (quad, wanted, each) = (!asked("TEQUILA_QUAD").is_empty(), asked("TEQUILA_KIND"), asked("TEQUILA_EACH"));
        let (part, of) = asked("TEQUILA_PART").split_once('/').map_or((1, 1), |(a, b)| (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap()));
        let device = chosen_device(true);
        let pack = Arc::new(Pack::open(&real()).unwrap());
        let all = created::pipelines(&created::real()).unwrap();
        let mut alike: BTreeMap<Vec<u8>, Vec<&Pipeline>> = BTreeMap::new();
        for (n, p) in all.iter().enumerate().filter(|(_, p)| !(quad && p.compute.is_some()) && kind(p, quad).starts_with(&wanted)) {
            let by = match &*each {
                "programs" => key(&Pipeline { graphics: None, ..p.clone() }, quad),
                "states" => {
                    let written = p.pixel.and_then(|h| pack.find(h, Stage::Pixel)).map(|p| values::handed_on(&p.code).unwrap());
                    let state = key(&Pipeline { compute: None, mesh: None, vertex: None, pixel: None, graphics: p.graphics.clone(), form: 0 }, quad);
                    [state, format!("{written:?} {}", p.mesh.is_some()).into_bytes()].concat()
                }
                _ => n.to_be_bytes().to_vec(),
            };
            alike.entry(by).or_default().push(p);
        }
        // Of those alike another one each time, so that of the rest (their states, their programs) all kinds get their turn.
        let chosen: Vec<(&Pipeline, bool)> = alike.values().enumerate().map(|(n, of)| (of[n % of.len()], quad)).collect();
        let these: Vec<(&Pipeline, bool)> = chosen.iter().skip(part - 1).step_by(of).copied().collect();
        println!("part {part} of {of}: {} of {} pipelines", these.len(), chosen.len());
        let (began, mut went) = (Instant::now(), Went::default());
        for some in these.chunks(AT_A_TIME) {
            make(&device, &pack, some, &mut went);
        }
        went.print(began);
    }
}
