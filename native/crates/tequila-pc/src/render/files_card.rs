//! The card's side of the files' textures (`docs/PC_RENDER.md`, "The files' textures"): memory for them, the textures ([`Tex`]), room in which the
//! processor lays their rows out ([`Card::lay`]), and the queue that copies those ([`Worker`]).
//!
//! Nobody writes to such a texture once it can be seen. So it lies in the layout COMMON for good: the copying queue writes it there and every
//! program reads it there, without a barrier. Its memory is a stretch of a heap, in steps of 4 KiB for small textures and of 64 KiB for all
//! others. A stretch is looked for from the first heap on, so that the last ones run empty and can go. When much of the heaps is free and none is
//! empty, the textures of the emptiest move into the others ([`Card::choose`]): a texture is the same one wherever it lies ([`Tex`], [`Made`]).
//! A small one that nobody has any more is kept for a moment, for the next of the same shape to take over ([`Shelf`]).

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{BTreeMap, VecDeque};
use std::hash::BuildHasherDefault;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering::{Acquire, Relaxed, Release}};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Once, OnceLock, TryLockError, Weak};
use std::time::{Duration, Instant};

use larp_formats::texture::Layout;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3, IDXGIFactory4};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects};
use windows::core::Interface;

use super::card;
use super::decode::{self, family, members, pc_format, typeless};
use super::eh_repairs;
use super::fast::Sum;
use super::files_tiles::{self as tiles, Key, Read, Rows};
use super::gdeflate_loader::{self as gdeflate, Came, Loader, Ring, Supply};
use super::limit::{self, Pressure};
use super::reaper::Reaper;
use super::slow::{self, On};
use super::space::buffer_desc;
use super::textures::AllocationSizes;
use crate::d3d::err;

/// Steps in which memory is dealt out: to textures whose finest level is small, and to all others.
const STEP: [u64; 2] = [4 << 10, 64 << 10];
/// Bytes of a heap for either. (A larger texture gets one of its own size.)
const HEAP: [u64; 2] = [4 << 20, 32 << 20];
const EXPERIMENT_HEAP: u64 = 16 << 20;
/// A heap with nothing in it stays so long.
const KEPT: Duration = Duration::from_secs(5);
const KEPT_PLENTY: Duration = Duration::from_secs(20);
const BURST_QUIET: Duration = Duration::from_millis(500);
/// Textures that move at a time, and their bytes; the same when the card is short of memory.
const MOVES: [(usize, u64); 2] = [(48, 8 << 20), (256, 48 << 20)];
/// The same for a whole frame, however often the worker wakes in it (`LARP_PC_DEFRAG_PACE_OPT`). A heap of small textures still empties long before
/// [`STUBBORN`]. While no frames go by, as when the game loads, [`MOVES`] alone counts.
const MOVES_A_FRAME: [(usize, u64); 2] = [(48, 8 << 20), (64, 16 << 20)];
/// A new heap so soon after compaction gave one back: the moves gained nothing.
const REBOUND: Duration = Duration::from_secs(5);
const CALM: Duration = Duration::from_secs(10);
/// Empty heaps the worker itself lets go of at a time when the card is short of memory.
const GONE_AT_ONCE: u64 = 64 << 20;
/// With less than this left neither of the two holds anything back.
const URGENT: u64 = 512 << 20;
/// A heap that is not empty after so long is used again, and left alone for a while.
const STUBBORN: Duration = Duration::from_secs(3);
const REST: Duration = Duration::from_secs(20);
/// Windows moved so much out of the card, and there is so much room for so long: file textures move into new heaps ([`Card::fetch_back`]).
const OUTSIDE: u64 = 192 << 20;
const ROOM: u64 = 384 << 20;
const STEADY: Duration = Duration::from_secs(10);
/// Recheck the budget between upload lists after at least this much new local allocation near the pressure threshold.
const BURST: i64 = 64 << 20;
/// Textures beside the card come back when there is room for them and so much more.
const COMFORT: i64 = 512 << 20;
/// Rows are laid out in buffers of so many bytes, of which there are so many while the card is busy with some.
const CHUNK: u64 = 16 << 20;
const CHUNKS: usize = 16;
/// Buffers for rows that nobody has used for a while go, but for these.
const CHUNKS_KEPT: usize = 2;
/// More than those stay for so long after they were last wanted. (While one plays something is always loaded: a pause would never come.)
const CHUNK_RESTS: Duration = Duration::from_secs(30);
/// Bytes of rows the card gets in one go.
const AT_ONCE: u64 = 64 << 20;
/// Small textures can fit by the thousand under AT_ONCE. Give the first ones a fence
/// after about 1.6 ms of creation work at RC3's mean of 25 us per texture.
const UPLOADS_PER_LIST: usize = 64;
/// With `LARP_PC_TURN_SMOOTH=1`, two full lists' worth of background uploads per frame, including mip changes.
/// At 25 us per creation that leaves about 0.8 ms of the default budget for recording the copies.
const UPLOADS_A_FRAME: usize = 2 * UPLOADS_PER_LIST;
/// What a frame may make spreads a burst, as when the camera turns, over a few frames. It must not hold back a stream that goes on. Whoever drives fast
/// gets 3,000 textures a second, and 128 a frame are too few for that once a frame takes 43 ms. From then on what waits makes frames longer, and longer
/// frames let less go: it keeps its rows in the buffers of [`CHUNKS`], and when those are full neither the threads that read the game's files nor those
/// that bring what a frame waits for get on. So nothing waits for that longer than this, however long frames take ([`Pace::relieve`]).
const HELD_MOST: Duration = Duration::from_millis(100);
/// What has waited for [`HELD_MOST`] with nobody waiting for room gets so many times a frame's time and count for new textures, and at least so much
/// time. (Eight, and not fewer: with `LARP_PC_TURN_SMOOTH=1` a turn of the camera leaves nearly seven frames' counts to catch up at once.)
const RELIEF_TIMES: u32 = 8;
const RELIEF_AT_LEAST: Duration = Duration::from_millis(32);
/// A heap or a placed texture that takes longer than this to create has a line of its own in the debug log.
const SLOW_CREATE: Duration = Duration::from_millis(8);
/// The next heap of the files' large textures is made ahead when the open ones have less than this part of one free, and the card has this much to spare.
const AHEAD_FREE_PART: u64 = 4;
const AHEAD_HEADROOM: u64 = 1 << 30;
/// Who waits for room for rows is told when the worker gives some back. It also looks by itself, for what is given back elsewhere.
const ROOM_LOOK: Duration = Duration::from_millis(2);
/// Bytes of rows the card gets in one frame for textures that are shown already and become finer: what Classic lets go (`PACE_BUDGET_MB` in
/// `larp_gpu::mips`). However many of them the engine asks for in a frame (`max_tex_upgrades_per_frame`), they do not all come in one.
const FINER_A_FRAME: u64 = 48 << 20;
/// Milliseconds of brand-new streamed texture creation (`CreatePlacedResource2`) the card gets in one frame once in-world.
/// Scales adaptively to `max(4 ms, 12% of last frame)` on slower frames. Set `LARP_PC_FILE_NEW_MS=0` or `off` to restore
/// unlimited behavior.
const NEW_A_FRAME_MS: u64 = 4;
/// Pending queue length above which `texture_distance` clamps back to `1.0` while in-world without dropping queued jobs.
const OVERFLOW_PENDING: usize = 1_000;
/// The least and the most MiB either of the two byte budgets can be set to.
const BUDGET_MIB: (u64, u64) = (4, 256);
/// When none begins for so long, as while the game loads, the next frame is taken to have begun.
const FRAME_MOST: Duration = Duration::from_millis(250);
/// Where the card wants a level's rows to begin.
const PLACEMENT: u64 = D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT as u64;
const PITCH: u32 = D3D12_TEXTURE_DATA_PITCH_ALIGNMENT;
/// How long the worker sleeps when there is nothing to do, and how often it tidies up.
const NAP: Duration = Duration::from_millis(100);
const TIDY: Duration = Duration::from_millis(250);
/// Textures nobody sees yet get a list of their own when finer levels with at least so many bytes are ahead of them ([`Card::ahead`]).
const AHEAD: u64 = 4 << 20;
/// Places given back to the heaps under one lock.
const GIVEN: usize = 32;
/// Small textures nobody has any more stay whole for the next ones like them ([`Shelf`]): of at most so many bytes, so many bytes and textures
/// of them altogether, and each for so long.
const SPARE_MOST: u64 = 64 << 10;
const SPARE_BYTES: u64 = 32 << 20;
const SPARES: usize = 2048;
const SPARE_RESTS: Duration = Duration::from_secs(2);

/// Sets of our own numbers and addresses, kept while the queue of jobs is locked.
type HashSet<T> = std::collections::HashSet<T, BuildHasherDefault<Sum>>;

struct Options {
    /// Rollback `LARP_PC_FILES_OPT2`: less work under the locks that upload threads and frames share.
    opt2: bool,
    stutter_guard: bool,
    /// Share the in-world time and count limits across all uploads, mip changes too ([`parse_turn_smooth`]).
    turn_smooth: bool,
    /// How long a frame's budgets may hold uploads back. `None`: for as many frames as it takes, as RC2 did.
    held_most: Option<Duration>,
    stream: bool,
    skip_empty: bool,
    batch: bool,
    queue: bool,
    heap_search: bool,
    casts: bool,
    allocation_size: bool,
    /// Rollback `LARP_PC_FILES_CARD_OPT`: a small texture may take over one of the same shape that nobody has any more ([`Shelf`]).
    spares: bool,
    trim: bool,
    /// Rollback `LARP_PC_DEFRAG_PACE_OPT`: moves share a frame's budget, and compaction does not chase heaps that come straight back.
    pace: bool,
    /// Rollback `LARP_PC_EH_REPAIRS`: a list that needs what an earlier copy wrote is another one, and none has a barrier ([`eh_repairs`]).
    apart: bool,
    /// `LARP_PC_FILES_CARD_HEAP_MIB=16`: heaps of 16 MiB for the files' textures in place of 32, an experiment.
    normal_heap: u64,
    /// `LARP_PC_FILES_CARD_HEAP_TRACE=1`: the log has the first places dealt out of those heaps and given back.
    heap_trace: bool,
    /// Per-frame creation budget for brand-new streamed textures once in-world (`LARP_PC_FILE_NEW_MS`, `0`/`off` disables).
    new_budget: Option<Duration>,
    budgets: Budgets,
    #[cfg(test)]
    in_world_override: Option<bool>,
    /// The time budgets go by, where a test wants its own.
    #[cfg(test)]
    clock: Option<Arc<Mutex<Instant>>>,
}

/// `LARP_PC_TURN_SMOOTH`, as (`turn_smooth`, `held_most`). Unset: the making of new textures is paced (`LARP_PC_FILE_NEW_MS`), and nothing waits longer
/// than [`HELD_MOST`]. `1`: mip changes and the recording of copies count too, with the same end to waiting. `0`: RC2's pacing exactly as it was.
fn parse_turn_smooth(value: Option<&str>) -> (bool, Option<Duration>) {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        None | Some("") => (false, Some(HELD_MOST)),
        Some("0" | "off" | "false" | "no") => (false, None),
        Some(_) => (true, Some(HELD_MOST)),
    }
}

/// Bytes of rows for one list, and of those for finer levels in one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Budgets {
    /// `LARP_PC_FILE_AT_ONCE_MIB=96`: up to so many MiB of rows in one copy list instead of 64, while nothing presses.
    at_once: u64,
    /// `LARP_PC_FILE_FINER_MIB=96`: up to so many MiB of finer levels in one frame instead of 48, while nothing presses.
    finer: u64,
}

impl Default for Budgets {
    fn default() -> Self {
        Budgets { at_once: AT_ONCE, finer: FINER_A_FRAME }
    }
}

// Opt-in: reduce peak texture traffic on bandwidth-limited handhelds. The normal
// pressure scaler still applies, and explicit per-budget settings take priority.
fn streaming_budgets(handheld: bool, at_once: Option<&str>, finer: Option<&str>) -> Budgets {
    let defaults = if handheld {
        Budgets { at_once: AT_ONCE / 2, finer: FINER_A_FRAME / 2 }
    } else {
        Budgets::default()
    };
    Budgets {
        at_once: parse_budget("LARP_PC_FILE_AT_ONCE_MIB", at_once, defaults.at_once),
        finer: parse_budget("LARP_PC_FILE_FINER_MIB", finer, defaults.finer),
    }
}

/// Parses one of [`Budgets`], in whole MiB, into bytes. Unset, empty and anything but a whole number above zero leave
/// `usual`; a number outside [`BUDGET_MIB`] counts as the nearer end of it.
fn parse_budget(name: &str, value: Option<&str>, usual: u64) -> u64 {
    let Some(raw) = value.map(str::trim).filter(|v| !v.is_empty()) else { return usual };
    match raw.parse::<u64>() {
        Ok(mib) if mib > 0 => mib.clamp(BUDGET_MIB.0, BUDGET_MIB.1) << 20,
        _ => {
            tracing::warn!("PC renderer: {name}={raw:?} is invalid; using {} MiB", usual >> 20);
            usual
        }
    }
}

/// For the places that do not scale a budget by pressure: a lowered one holds as it is, and a raised one only as far
/// as `scaled` (what [`super::pressure`] makes of it now) lets it.
fn unscaled(asked: u64, usual: u64, scaled: u64) -> u64 {
    asked.min(usual).max(scaled)
}

/// Adaptive per-frame creation budget: `max(base, 12% of last_frame)` with `last_frame` capped at [`FRAME_MOST`].
fn adaptive_base(base: Duration, last_frame: Duration) -> Duration {
    let scaled = Duration::from_secs_f64(last_frame.min(FRAME_MOST).as_secs_f64() * 0.12);
    base.max(scaled)
}

/// Parses `LARP_PC_FILE_NEW_MS`: unset/empty uses [`NEW_A_FRAME_MS`], `0`/`off`/`false`/`no` disables pacing.
fn parse_new_budget(value: Option<&str>) -> Option<Duration> {
    let Some(raw) = value else { return Some(Duration::from_millis(NEW_A_FRAME_MS)) };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Some(Duration::from_millis(NEW_A_FRAME_MS));
    }
    if matches!(trimmed.to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no") {
        return None;
    }
    match trimmed.parse::<f64>() {
        Ok(0.0) => None,
        Ok(ms) if ms.is_finite() && ms > 0.0 => Some(Duration::from_secs_f64(ms.clamp(0.1, 100.0) / 1000.0)),
        _ => {
            tracing::warn!("PC renderer: LARP_PC_FILE_NEW_MS={raw:?} is invalid; using {NEW_A_FRAME_MS} ms");
            Some(Duration::from_millis(NEW_A_FRAME_MS))
        }
    }
}

impl Options {
    fn new() -> Self {
        let on = |name| !std::env::var(name).is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"));
        let (turn_smooth, held_most) = parse_turn_smooth(std::env::var("LARP_PC_TURN_SMOOTH").ok().as_deref());
        Self {
            opt2: super::files::files_opt2(),
            stutter_guard: on("LARP_PC_STUTTER_GUARD"),
            turn_smooth,
            held_most,
            stream: super::files::stream_opt(),
            skip_empty: on("LARP_PC_FILES_CARD_SKIP_EMPTY"),
            batch: on("LARP_PC_FILES_CARD_BATCH"),
            queue: on("LARP_PC_FILES_CARD_QUEUE"),
            heap_search: on("LARP_PC_FILES_CARD_HEAP_SEARCH"),
            casts: on("LARP_PC_FILES_CARD_CASTS"),
            allocation_size: on("LARP_PC_FILES_CARD_ALLOCATION_SIZE"),
            spares: on("LARP_PC_FILES_CARD_OPT"),
            trim: on("LARP_PC_FILES_CARD_TRIM"),
            pace: on("LARP_PC_DEFRAG_PACE_OPT"),
            apart: eh_repairs::on(),
            normal_heap: normal_heap(std::env::var("LARP_PC_FILES_CARD_HEAP_MIB").ok().as_deref()),
            heap_trace: std::env::var("LARP_PC_FILES_CARD_HEAP_TRACE").as_deref() == Ok("1"),
            new_budget: parse_new_budget(std::env::var("LARP_PC_FILE_NEW_MS").ok().as_deref()),
            budgets: streaming_budgets(
                std::env::var("LARP_PC_HANDHELD").as_deref() == Ok("1"),
                std::env::var("LARP_PC_FILE_AT_ONCE_MIB").ok().as_deref(),
                std::env::var("LARP_PC_FILE_FINER_MIB").ok().as_deref(),
            ),
            #[cfg(test)]
            in_world_override: None,
            #[cfg(test)]
            clock: None,
        }
    }

    /// The streaming knobs as they count, for the log.
    fn streaming(&self) -> String {
        format!(
            "LARP_PC_STUTTER_GUARD={}, LARP_PC_FILE_NEW_MS={}, LARP_PC_FILE_FINER_MIB={}, LARP_PC_FILE_AT_ONCE_MIB={}",
            u8::from(self.stutter_guard),
            self.new_budget.map_or(0.0, |budget| budget.as_secs_f64() * 1000.0),
            self.budgets.finer >> 20,
            self.budgets.at_once >> 20,
        )
    }
}

/// Only an explicit session-wide 16 MiB experiment changes the normal texture heap.
fn normal_heap(value: Option<&str>) -> u64 {
    if value == Some("16") { EXPERIMENT_HEAP } else { HEAP[1] }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What nobody has of a heap, in stretches that do not touch.
#[derive(Clone, Default)]
struct Stretches {
    free: BTreeMap<u64, u64>,
    longest: u64,
}

impl Stretches {
    fn of(bytes: u64) -> Stretches {
        Stretches { free: BTreeMap::from([(0, bytes)]), longest: bytes }
    }

    /// The shortest one that is long enough, or its beginning.
    fn take(&mut self, bytes: u64) -> Option<u64> {
        if self.longest < bytes {
            return None;
        }
        let (&at, &len) = self.free.iter().filter(|(_, len)| **len >= bytes).min_by_key(|(at, len)| (**len, **at))?;
        self.free.remove(&at);
        if len > bytes {
            self.free.insert(at + bytes, len - bytes);
        }
        if len == self.longest {
            self.longest = self.free.values().copied().max().unwrap_or(0);
        }
        Some(at)
    }

    fn give(&mut self, at: u64, bytes: u64) {
        let (mut at, mut len) = (at, bytes);
        if let Some((&before, &its)) = self.free.range(..at).next_back()
            && before + its == at
        {
            self.free.remove(&before);
            (at, len) = (before, its + len);
        }
        if let Some(its) = self.free.remove(&(at + len)) {
            len += its;
        }
        self.free.insert(at, len);
        self.longest = self.longest.max(len);
    }
}

/// Whether a heap of `heap` bytes is to become empty for want of room: one on the card (`Some(false)`), or one beside it, for there is room again
/// (`Some(true)`). `left`: see [`Card::left`].
fn turns(wanted: bool, left: i64, heap: u64) -> Option<bool> {
    if left == i64::MAX {
        None
    } else if left >= COMFORT + heap as i64 {
        Some(true)
    } else {
        (wanted && left < 0).then_some(false)
    }
}

/// `left` already falls by the size of each new local heap. Do not poll DXGI after every creation, or spend an entire
/// exterior load on one stale sample just because the copy worker has not run out of jobs.
fn check_at(room: u64, used: u64, fg: bool, enabled: bool) -> i64 {
    if !enabled || room == 0 {
        return i64::MIN;
    }
    let until = room.saturating_sub(used).saturating_sub(limit::headroom(room, fg));
    limit::left([used, room]).saturating_sub(BURST.max(until as i64))
}

/// When free space in file heaps reaches this size and at least one third of total capacity, compact even during streaming.
const SEVERE_HOLES: u64 = 256 << 20;

fn severe_holes(all: u64, free: u64) -> bool {
    free >= SEVERE_HOLES && free.saturating_mul(3) >= all
}

/// The heaps of one kind on the card: their bytes, how many of them nobody has, how many heaps are to become empty, and the bytes of an ordinary one.
#[derive(Clone, Copy)]
struct Holes {
    all: u64,
    free: u64,
    closing: usize,
    heap: u64,
}

impl Holes {
    /// Whether one more heap is to become empty. A replacement heap itself adds holes, enough to trigger
    /// another compaction on the next tidy pass. Give incoming textures one burst to fill it, even on
    /// small cards, then keep the ordinary fragmentation threshold for the rest of the cooldown.
    fn may_move(self, defer: bool, short: bool, compact: bool, rebound_age: Duration) -> bool {
        let calm = rebound_age < CALM;
        ((!defer && rebound_age >= BURST_QUIET) || severe_holes(self.all, self.free))
            && self.closing < if short && !calm { 3 } else { 1 }
            && fragmented(self.all, self.free, self.heap, short, compact && !calm)
    }
}

fn fragmented(all: u64, free: u64, heap: u64, short: bool, compact: bool) -> bool {
    let threshold = if compact { (heap + heap / 4).max(all / 32) } else { (2 * heap).max(all / if short { 16 } else { 8 }) };
    free >= threshold
}

fn heap_retention(pressure: Pressure, headroom: u64, enabled: bool) -> Duration {
    match (enabled, pressure) {
        (true, Pressure::Tight) => Duration::ZERO,
        (true, Pressure::Small) => Duration::from_secs(1),
        (true, Pressure::Normal) if headroom != u64::MAX && headroom >= 2 << 30 => KEPT_PLENTY,
        _ => KEPT,
    }
}

/// Whether the worker makes the next heap now. `open_free`: what is free in the open heaps on the card, the empty ones included.
fn heap_wanted(pressure: Pressure, short: bool, headroom: u64, open_free: u64, nominal: u64) -> bool {
    pressure == Pressure::Normal && !short && headroom != u64::MAX && headroom >= AHEAD_HEADROOM && open_free < nominal / AHEAD_FREE_PART
}

/// Which kind of thread creates something: one that begins frames, the files' worker, or any other.
const OTHER_THREAD: u8 = 0;
const FRAME_THREAD: u8 = 1;
const WORKER_THREAD: u8 = 2;

thread_local! {
    static THREAD_KIND: Cell<u8> = const { Cell::new(OTHER_THREAD) };
}

/// How long one kind of creation took, and who made the slow ones ([`SLOW_CREATE`]).
#[derive(Default)]
struct Creations {
    calls: AtomicU64,
    micros: AtomicU64,
    longest: AtomicU64,
    /// By [`THREAD_KIND`].
    slow: [AtomicU32; 3],
}

impl Creations {
    fn note(&self, what: &str, took: Duration) {
        let micros = took.as_micros() as u64;
        self.calls.fetch_add(1, Relaxed);
        self.micros.fetch_add(micros, Relaxed);
        self.longest.fetch_max(micros, Relaxed);
        if took > SLOW_CREATE {
            let kind = THREAD_KIND.get();
            self.slow[usize::from(kind)].fetch_add(1, Relaxed);
            let thread = ["another thread", "a frame's thread", "the files' worker"][usize::from(kind)];
            tracing::debug!("PC renderer: {what} took {:.1} ms on {thread}", micros as f64 / 1000.0);
        }
    }

    fn line(&self) -> String {
        let [other, frame, worker] = self.slow.each_ref().map(|n| n.load(Relaxed));
        format!(
            "{} in {:.1} ms (longest {:.1}; over {} ms: {worker} on the worker, {frame} on a frame's thread, {other} elsewhere)",
            self.calls.load(Relaxed),
            self.micros.load(Relaxed) as f64 / 1000.0,
            self.longest.load(Relaxed) as f64 / 1000.0,
            SLOW_CREATE.as_millis(),
        )
    }
}

fn defer_compaction(pressure: Pressure, trim: bool, since_upload: Option<Duration>, pending: impl FnOnce() -> bool) -> bool {
    trim && pressure == Pressure::Normal && (since_upload.is_some_and(|age| age < BURST_QUIET) || pending())
}

// Nerr / beef-71 ab44cbd (GPL-3.0-or-later). Reuse the worker's capped DXGI sample.
// Shorten LRU checks and empty-heap release only. Compaction still runs at most once per TIDY.
fn adaptive_interval(ordinary: Option<Duration>, free: u64, tuned: bool) -> Option<Duration> {
    let [urgent, soon, early] = if tuned { [512, 768, 1024] } else { [1024, 1536, 2048] };
    let ms = match free {
        n if n < urgent << 20 => 25,
        n if n < soon << 20 => 50,
        n if n < early << 20 => 100,
        _ => return ordinary,
    };
    Some(ordinary.unwrap_or(TIDY).min(Duration::from_millis(ms)))
}

fn trim_interval(pressure: Pressure, room: u64) -> Option<Duration> {
    match pressure {
        Pressure::Tight => Some(Duration::from_millis(64)),
        Pressure::Small => Some(TIDY / 2),
        Pressure::Normal if room > 0 && room <= 12 << 30 => Some(TIDY / 2),
        Pressure::Normal => None,
    }
}

#[derive(Default)]
struct Heaps {
    all: [Vec<Option<Heap>>; 2],
    /// For requests of at least 1, 2, 4, ... 32 steps, every earlier heap has too short a longest stretch.
    first: [[usize; 6]; 2],
    /// When compaction last gave a heap of either kind back, and when one had to be made again soon after ([`REBOUND`]).
    compacted: [Option<Instant>; 2],
    rebounded: [Option<Instant>; 2],
    trace: Option<HeapTrace>,
}

impl Heaps {
    fn note(&mut self, place: Place, heap_bytes: u64, beside: bool, action: HeapAction, only_free: bool, recovering: bool) {
        if let Some(trace) = &mut self.trace {
            trace.note(HeapEvent { place, heap_bytes, beside, action, only_free, recovering });
        }
    }

    fn start(&mut self, kind: usize, bytes: u64) -> usize {
        let class = (bytes / STEP[kind]).ilog2().min(5) as usize;
        let need = STEP[kind] << class;
        let first = &mut self.first[kind][class];
        while let Some(h) = self.all[kind].get(*first) {
            if h.as_ref().is_some_and(|h| h.stretches.longest >= need) {
                break;
            }
            *first += 1;
        }
        *first
    }

    /// A hole grew or an empty slot got a new heap. Reopening a closing heap needs no update:
    /// the search skips only by length, independently of placement policy.
    fn available(&mut self, kind: usize, n: usize) {
        self.first[kind].iter_mut().for_each(|first| *first = (*first).min(n));
    }

    /// A heap was made. Whether compaction had just given one like it back.
    fn grew(&mut self, kind: usize, now: Instant) -> bool {
        let back = self.compacted[kind].take().is_some_and(|at| now.saturating_duration_since(at) < REBOUND);
        if back {
            self.rebounded[kind] = Some(now);
        }
        back
    }

    fn rebound_age(&self, kind: usize, now: Instant, paced: bool) -> Duration {
        self.rebounded[kind].filter(|_| paced).map_or(Duration::MAX, |at| now.saturating_duration_since(at))
    }
}

struct Heap {
    heap: ID3D12Heap,
    bytes: u64,
    used: u64,
    stretches: Stretches,
    /// What lies in it, by where it begins.
    of: BTreeMap<u64, Weak<Tex>>,
    /// Nobody has anything of it since then.
    empty: Option<Instant>,
    /// It is to become empty, since then: nothing new goes into it.
    closing: Option<Instant>,
    /// That came to nothing, then.
    rests: Option<Instant>,
    /// It is ordinary memory, which the card reads over the bus ([`limit`]).
    beside: bool,
    born: Instant,
}

// Keep a pressure-time placement preview bounded. The real moves still check the current holes.
const PLAN_HEAPS: usize = 1024;
const PLAN_HOLES: usize = 1024;
const PLAN_PLACES: usize = 128;
const PLAN_SOURCES: usize = 4;

struct CompactSource {
    index: usize,
    born: Instant,
    used: u64,
    places: Option<Vec<(u64, u64)>>,
}

impl Heap {
    /// Whether it goes, if nobody has anything of it. `spare`: one of this kind may still stay for what comes next. (On a full card a heap that became
    /// empty went at once, a quarter of a second later the next texture needed one again, and Windows had to put something away for that.)
    fn goes(&mut self, short: bool, keep: Duration, spare: &mut bool) -> bool {
        let Some(empty) = self.empty else { return false };
        if empty.elapsed() >= keep {
            return true;
        }
        if !short {
            return self.closing.is_some();
        }
        if self.beside || !std::mem::take(spare) {
            return true;
        }
        self.closing = None;
        false
    }

    /// Occupied spans end where the next occupied or free span starts. Their sizes already include D3D12 alignment.
    fn places(&self) -> Vec<(u64, u64)> {
        self.of.keys().copied().map(|at| {
            let next = self.of.range((std::ops::Bound::Excluded(at), std::ops::Bound::Unbounded)).next().map(|(&n, _)| n);
            let free = self.stretches.free.range(at..).next().map(|(&n, _)| n);
            let end = next.into_iter().chain(free).min().unwrap_or(self.bytes);
            (at, end - at)
        }).collect()
    }
}

/// Rehearse the same first-heap, shortest-stretch placement as Card::take for an OnlyFree move.
fn packs(holes: &[Option<Stretches>], source: usize, places: &[(u64, u64)]) -> bool {
    let mut holes = holes.to_vec();
    holes[source] = None;
    places.iter().all(|&(_, bytes)| holes.iter_mut().flatten().any(|h| h.take(bytes).is_some()))
}

#[derive(Clone, Copy, Default)]
enum Back {
    #[default]
    No,
    Wanted(Instant),
    Moving(Instant, u64),
    Over(Instant, u64),
}

/// A stretch of a heap: of which kind and number, where, and how long.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    kind: usize,
    heap: usize,
    at: u64,
    bytes: u64,
}

/// Bounded, opt-in allocation trace. Place is a heap-local offset, never a GPU or title address.
/// This records successful placement/return events, not failed requests, physical residency or actual empty-heap reclamation.
/// A live snapshot describes only the prefix up to that flush. Only Drop can mark the end of the card's lifetime.
const HEAP_TRACE_LIMIT: usize = 16_384;

#[derive(Clone, Copy, Debug)]
enum HeapAction {
    Reuse,
    Create,
    Return,
}

#[derive(Clone, Copy)]
struct HeapEvent {
    place: Place,
    heap_bytes: u64,
    beside: bool,
    action: HeapAction,
    only_free: bool,
    recovering: bool,
}

#[derive(Default)]
struct HeapTrace {
    events: Vec<(usize, HeapEvent)>,
    seen: usize,
    announced_truncation: bool,
}

impl HeapTrace {
    fn note(&mut self, event: HeapEvent) {
        if self.seen < HEAP_TRACE_LIMIT {
            self.events.push((self.seen, event));
        }
        self.seen = self.seen.saturating_add(1);
    }
}

/// All that a description of [`Tex::new`] says. Textures alike in this are the same to the card, whatever is in them: the formats a view may ask
/// for follow from their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Shape {
    dimension: i32,
    format: i32,
    width: u64,
    height: u32,
    depth: u16,
    mips: u16,
}

impl Shape {
    fn of(d: &D3D12_RESOURCE_DESC1) -> Shape {
        Shape { dimension: d.Dimension.0, format: d.Format.0, width: d.Width, height: d.Height, depth: d.DepthOrArraySize, mips: d.MipLevels }
    }
}

/// A texture nobody has any more, and where it lies.
struct Grave {
    resource: ID3D12Resource,
    place: Place,
    shape: Shape,
}

impl Grave {
    /// Whether nobody else has a share in the resource.
    fn alone(&self) -> bool {
        let raw = self.resource.as_raw();
        // SAFETY: a live interface; the pair leaves its count as it was.
        unsafe {
            let calls = *raw.cast::<*const windows::core::IUnknown_Vtbl>();
            ((*calls).AddRef)(raw);
            ((*calls).Release)(raw) == 1
        }
    }
}

/// Textures nobody has any more, whole and with their places. The next one of the same shape is one of them: the card makes and destroys
/// nothing, and no hole is looked for. What was in it is as undefined as what lies in any place dealt out again, and whoever takes it waited for
/// the same: the last who showed it, or had it in a list, let go. The latest of a shape goes first, so what a shape has too many of grows old.
/// (EngineHook keeps small buffers so, `enginehook-d3d12/src/resource/recycle.rs`, GPL-3.0-or-later.)
struct Shelf<T> {
    /// By their turn.
    all: BTreeMap<u64, (Shape, u64, Instant, T)>,
    /// The turns of each shape's, the latest last.
    of: std::collections::HashMap<Shape, Vec<u64>>,
    bytes: u64,
    turn: u64,
}

impl<T> Default for Shelf<T> {
    fn default() -> Self {
        Shelf { all: BTreeMap::new(), of: Default::default(), bytes: 0, turn: 0 }
    }
}

impl<T> Shelf<T> {
    fn take(&mut self, shape: &Shape) -> Option<T> {
        let turn = self.of.get_mut(shape)?.pop()?;
        let (_, bytes, _, what) = self.all.remove(&turn)?;
        self.bytes -= bytes;
        Some(what)
    }

    /// What there is no room for any more goes into `gone`, the oldest first.
    fn put(&mut self, shape: Shape, bytes: u64, now: Instant, what: T, gone: &mut Vec<T>) {
        while self.all.len() >= SPARES || self.bytes + bytes > SPARE_BYTES {
            let Some(old) = self.oldest() else { break };
            gone.push(old);
        }
        self.turn += 1;
        self.all.insert(self.turn, (shape, bytes, now, what));
        self.of.entry(shape).or_default().push(self.turn);
        self.bytes += bytes;
    }

    fn oldest(&mut self) -> Option<T> {
        let (turn, (shape, bytes, _, what)) = self.all.pop_first()?;
        self.forget(turn, &shape, bytes);
        Some(what)
    }

    fn forget(&mut self, turn: u64, shape: &Shape, bytes: u64) {
        self.bytes -= bytes;
        if let Some(of) = self.of.get_mut(shape)
            && let Ok(at) = of.binary_search(&turn)
        {
            of.remove(at);
        }
    }

    /// Those nobody wanted for [`SPARE_RESTS`].
    fn rested(&mut self, now: Instant, gone: &mut Vec<T>) {
        while self.all.first_key_value().is_some_and(|(_, (_, _, since, _))| now.saturating_duration_since(*since) >= SPARE_RESTS) {
            gone.extend(self.oldest());
        }
    }

    fn remove(&mut self, which: impl Fn(&T) -> bool, gone: &mut Vec<T>) {
        let turns: Vec<u64> = self.all.iter().filter(|(_, (_, _, _, what))| which(what)).map(|(&turn, _)| turn).collect();
        for turn in turns {
            if let Some((shape, bytes, _, what)) = self.all.remove(&turn) {
                self.forget(turn, &shape, bytes);
                gone.push(what);
            }
        }
    }
}

/// Where a texture lies. Its memory goes back when the last who holds this lets go: whoever shows the resource, or has it in a list, does.
pub(super) struct Made {
    card: Arc<Card>,
    pub(super) resource: ID3D12Resource,
    place: Place,
    shape: Shape,
}

impl Drop for Made {
    fn drop(&mut self) {
        self.card.counts.alive.fetch_sub(1, Relaxed);
        self.card.counts.alive_bytes.fetch_sub(self.place.bytes, Relaxed);
        // (Letting go of many takes a while: the worker does, the resource first.)
        lock(&self.card.graves).push(Grave { resource: self.resource.clone(), place: self.place, shape: self.shape });
    }
}

enum Stand {
    New,
    There(Arc<Made>),
    /// The card would not.
    Failed,
}

/// A texture of the files' on the card, with the levels from one on.
pub(super) struct Tex {
    me: Weak<Tex>,
    card: Arc<Card>,
    desc: D3D12_RESOURCE_DESC1,
    casts: Cow<'static, [DXGI_FORMAT]>,
    /// Bytes of its finest level.
    finest: u64,
    /// The file's level that is its first one, the first of the file's that is filled, and how many it has.
    pub(super) base: u32,
    pub(super) held: u32,
    pub(super) levels: u32,
    made: Mutex<Stand>,
    /// A job could not fill this texture before submission. Its allocation may still be held by jobs or references.
    upload_failed: AtomicBool,
    /// Zero until creation finishes, then the allocation size plus one (one on failure).
    allocation: AtomicU64,
    /// Levels that DirectStorage brings, until they are there ([`gdeflate`]).
    stored: Mutex<Option<Supply>>,
    /// Handles that have shown it. (Some do not any more.)
    pub(super) by: Mutex<Vec<u64>>,
}

fn cast_formats(format: u32, shared: bool) -> Cow<'static, [DXGI_FORMAT]> {
    // The membership list is a pure function of the PC format, independent of the device and dimensions.
    static FORMATS: [OnceLock<Vec<DXGI_FORMAT>>; 100] = [const { OnceLock::new() }; 100];
    let build = || if typeless(format) { Vec::new() } else { members(format).filter(|&m| m != format).map(|m| DXGI_FORMAT(m as i32)).collect() };
    if shared && let Some(entry) = FORMATS.get(format as usize) {
        Cow::Borrowed(entry.get_or_init(build))
    } else {
        Cow::Owned(build())
    }
}

impl Tex {
    /// For the levels of `key` from `first` on. The card is asked for it when somebody needs it.
    pub(super) fn new(card: &Arc<Card>, key: &Key, layout: &Layout, first: u32) -> Arc<Tex> {
        let l = &layout.desc;
        let held = first.min(l.mips - 1);
        let top = |n: u32| (n >> held).max(1);
        // (Some cards want whole blocks in the first level.)
        let broken = l.block > 1 && (!top(l.width).is_multiple_of(l.block) || !top(l.height).is_multiple_of(l.block));
        let base = if broken && !card.broken_blocks { 0 } else { held };
        let format = pc_format(key[8]);
        let casts = cast_formats(format, card.options.casts);
        let depth = if tiles::volume(layout) { (l.depth >> base).max(1) } else { l.depth.max(1) };
        let desc = D3D12_RESOURCE_DESC1 {
            Dimension: D3D12_RESOURCE_DIMENSION(key[0] as i32),
            Width: u64::from((l.width >> base).max(1)),
            Height: (l.height >> base).max(1),
            DepthOrArraySize: depth as u16,
            MipLevels: (l.mips - base) as u16,
            Format: DXGI_FORMAT(format as i32),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            ..Default::default()
        };
        let finest = Rows::of(layout, base, 1).bytes();
        Arc::new_cyclic(|me| Tex {
            me: me.clone(),
            card: card.clone(),
            desc,
            casts,
            finest,
            base,
            held,
            levels: l.mips - base,
            made: Mutex::new(Stand::New),
            upload_failed: AtomicBool::new(false),
            allocation: AtomicU64::new(0),
            stored: Mutex::default(),
            by: Mutex::default(),
        })
    }

    pub(super) fn upload_failed(&self) -> bool {
        self.upload_failed.load(Acquire)
    }

    fn fail_upload(&self) {
        self.upload_failed.store(true, Release);
    }

    /// Where it lies now; it is made if it was not. `None`: its upload failed or the card would not.
    pub(super) fn there(&self) -> Option<Arc<Made>> {
        if self.upload_failed() {
            return None;
        }
        let mut made = lock(&self.made);
        if let Stand::New = *made {
            *made = self.make(false, None).map_or(Stand::Failed, Stand::There);
            if self.card.options.allocation_size {
                let size = if let Stand::There(m) = &*made { m.place.bytes } else { 0 };
                self.allocation.store(size + 1, Relaxed);
            }
        }
        if let Stand::There(m) = &*made { Some(m.clone()) } else { None }
    }

    /// Bytes of its memory (0 while it has none).
    pub(super) fn bytes(&self) -> u64 {
        self.allocated().unwrap_or(0)
    }

    /// None while still waiting for the worker. A failed allocation is final and occupies no bytes.
    pub(super) fn allocated(&self) -> Option<u64> {
        // Store::leave holds the files' books. Don't wait there for CreatePlacedResource2.
        // A pending size is charged on the next trim. Moves keep the exact same description and alignment.
        if self.card.options.allocation_size {
            return self.allocation.load(Relaxed).checked_sub(1);
        }
        match &*lock(&self.made) {
            Stand::New => None,
            Stand::Failed => Some(0),
            Stand::There(m) => Some(m.place.bytes),
        }
    }

    fn make(&self, only_free: bool, since: Option<Instant>) -> Option<Arc<Made>> {
        let began = Instant::now();
        let made = self.placed(only_free, since).map_err(|why| self.card.failed(&format!("a texture of a file's: {why}"))).ok().flatten();
        let c = &self.card.counts;
        c.making.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
        slow::spent(On::Making, began.elapsed());
        if let Some(m) = &made {
            c.made.fetch_add(1, Relaxed);
            c.alive.fetch_add(1, Relaxed);
            c.alive_bytes.fetch_add(m.place.bytes, Relaxed);
        }
        made.map(Arc::new)
    }

    fn placed(&self, only_free: bool, since: Option<Instant>) -> Result<Option<Made>, String> {
        let shape = Shape::of(&self.desc);
        if !only_free
            && since.is_none()
            && self.finest <= STEP[1]
            && let Some((resource, place)) = self.card.spare(&shape, &self.me)
        {
            return Ok(Some(Made { card: self.card.clone(), resource, place, shape }));
        }
        if !only_free
            && since.is_none()
            && self.card.ringed.load(Relaxed) > 0
            && let Some((resource, place)) = self.card.ringed(&shape, &self.me)
        {
            return Ok(Some(Made { card: self.card.clone(), resource, place, shape }));
        }
        let device = &self.card.device;
        let ask = |alignment: u64| {
            let desc = D3D12_RESOURCE_DESC1 { Alignment: alignment, ..self.desc };
            (self.card.sizes.of(device, &desc), desc)
        };
        let small = (self.finest <= STEP[1]).then(|| ask(STEP[0])).filter(|(i, _)| i.Alignment == STEP[0] && i.SizeInBytes < HEAP[0]);
        let kind = usize::from(small.is_none());
        let (info, desc) = small.unwrap_or_else(|| ask(0));
        if info.SizeInBytes == u64::MAX {
            return Err(format!("{:?}: no texture of a card's", self.desc));
        }
        let Some((heap, place)) = self.card.take(kind, info.SizeInBytes, &self.me, only_free, since)? else { return Ok(None) };
        let mut made: Option<ID3D12Resource> = None;
        let casts = (!self.casts.is_empty()).then_some(&self.casts[..]);
        // SAFETY: a stretch of a heap of ours that nobody else has; the description and the list live for the call.
        let began = Instant::now();
        let created = unsafe { device.CreatePlacedResource2(&heap, place.at, &desc, D3D12_BARRIER_LAYOUT_COMMON, None, casts, &mut made) };
        self.card.counts.placed_creations.note("CreatePlacedResource2", began.elapsed());
        match (created, made) {
            (Ok(()), Some(resource)) => Ok(Some(Made { card: self.card.clone(), resource, place, shape })),
            (created, _) => {
                self.card.give(place);
                Err(format!("{:?}: {created:?}", self.desc))
            }
        }
    }

    /// The number the card has for a level (the file's) of a slice.
    fn part(&self, level: u32, slice: u32) -> Option<u32> {
        let own = level.checked_sub(self.base).filter(|&l| l < self.levels)?;
        let slices = if self.desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D { 1 } else { u32::from(self.desc.DepthOrArraySize) };
        (slice < slices).then_some(own + slice * self.levels)
    }

    /// A view's words (`None`: of all there is) with the levels as this texture has them. `None`: the card has no such view of it.
    pub(super) fn view(&self, words: Option<&[u32; 10]>) -> Option<[u32; 10]> {
        let (dimension, depth) = (self.desc.Dimension, u32::from(self.desc.DepthOrArraySize));
        let volume = dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D;
        let own = self.desc.Format.0 as u32;
        let mut w = words.copied().unwrap_or_else(|| {
            let mut w = [0u32; 10];
            (w[2], w[5]) = (D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, u32::MAX);
            w[1] = match dimension {
                D3D12_RESOURCE_DIMENSION_TEXTURE1D => 2,
                D3D12_RESOURCE_DIMENSION_TEXTURE3D => 8,
                _ => 4,
            };
            if depth > 1 && !volume {
                (w[1], w[7]) = (w[1] + 1, depth);
            }
            w
        });
        // (A view with other dimensions than the texture's takes the card down.)
        let clamp = match (dimension, w[1]) {
            (D3D12_RESOURCE_DIMENSION_TEXTURE1D, 2) | (D3D12_RESOURCE_DIMENSION_TEXTURE3D, 8) => 6,
            (D3D12_RESOURCE_DIMENSION_TEXTURE1D, 3) => 8,
            (D3D12_RESOURCE_DIMENSION_TEXTURE2D, 4) => 7,
            (D3D12_RESOURCE_DIMENSION_TEXTURE2D, 5) => 9,
            (D3D12_RESOURCE_DIMENSION_TEXTURE2D, 9) if depth >= 6 => 6,
            (D3D12_RESOURCE_DIMENSION_TEXTURE2D, 10) if depth >= 6 => 8,
            _ => return None,
        };
        let asked = match pc_format(w[0]) {
            0 => own,
            f => f,
        };
        w[0] = (!typeless(asked) && family(asked) == family(own)).then_some(asked)?;
        let (first, count) = (w[4], w[5]);
        let begin = first.max(self.held).saturating_sub(self.base).min(self.levels - 1);
        if count != u32::MAX {
            w[5] = first.saturating_add(count).saturating_sub(self.base).saturating_sub(begin).clamp(1, self.levels - begin);
        }
        w[4] = begin;
        w[clamp] = (f32::from_bits(w[clamp]) - self.base as f32).max(0.0).to_bits();
        decode::part(&w, false, self.levels, depth, volume)?;
        Some(w)
    }
}

/// A buffer rows are laid out in: ordinary memory the card can read.
struct Chunk {
    resource: ID3D12Resource,
    cpu: usize,
    bytes: u64,
    /// When rows were begun in it last.
    taken: Mutex<Instant>,
}

#[derive(Default)]
struct Room {
    /// (Whoever has rows in one holds it: one only this list holds is free.)
    all: Vec<Arc<Chunk>>,
    /// The one rows are laid out in just now, and how much of it is taken.
    now: Option<(Arc<Chunk>, u64)>,
    used: Option<Instant>,
}

/// Rows for some levels and slices of a texture, kept until the card has copied them.
pub(super) struct Upload {
    chunk: Arc<Chunk>,
    parts: Vec<(u32, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)>,
    bytes: u64,
}

/// A texture to be filled, for a handle that shows it when it is.
pub(super) struct Job {
    pub(super) handle: u64,
    pub(super) into: Arc<Tex>,
    pub(super) uploads: Vec<Upload>,
    /// Levels it has in common with an older one: that, and the parts (its, ours).
    pub(super) kept: Option<(Arc<Tex>, Vec<(u32, u32)>)>,
    /// When its first bytes were there.
    pub(super) since: Instant,
}

impl Job {
    fn cache_hit(&self) -> bool {
        self.uploads.is_empty() && self.kept.is_none()
    }

    fn bytes(&self) -> u64 {
        self.uploads.iter().map(|u| u.bytes).sum()
    }

    fn copies(&self) -> eh_repairs::Copies {
        let at = |t: &Arc<Tex>| Arc::as_ptr(t) as usize;
        let from = self.kept.as_ref().filter(|(_, parts)| !parts.is_empty()).map(|(old, _)| at(old));
        eh_repairs::Copies { handle: self.handle, from, into: at(&self.into), fills: !self.cache_hit() }
    }
}

#[derive(Default)]
struct Pending {
    jobs: VecDeque<Job>,
    /// A producer has already asked the worker to look since the last selection, even if some jobs are paced.
    notified: bool,
}

/// The worker may be scanning the queue with the previous frame's budget. On contention
/// leave it a wake even if a producer already signalled. The auto-reset event coalesces wakes.
fn wake_for_frame(pending: &Mutex<Pending>, guard: bool) -> bool {
    if guard {
        pending.try_lock().map_or(true, |p| !p.jobs.is_empty())
    } else {
        !lock(pending).jobs.is_empty()
    }
}

struct Event(HANDLE);
// SAFETY: an event's handle, which any thread may use.
unsafe impl Send for Event {}
// SAFETY: as above.
unsafe impl Sync for Event {}

impl Event {
    fn new() -> Result<Event, String> {
        // SAFETY: a plain creation.
        unsafe { CreateEventW(None, false, false, None) }.map(Event).map_err(err("an event"))
    }
}

#[derive(Default)]
pub(super) struct Counts {
    made: AtomicU64,
    /// Microseconds.
    making: AtomicU64,
    failed: AtomicU32,
    alive: AtomicU64,
    alive_bytes: AtomicU64,
    lists: AtomicU64,
    skipped_lists: AtomicU64,
    batched: AtomicU64,
    /// Lists that went before finer levels which had been asked for earlier.
    ahead: AtomicU64,
    uploaded: AtomicU64,
    parts: AtomicU64,
    parts_kept: AtomicU64,
    /// Times somebody had to wait for room to lay rows out in.
    waits: AtomicU64,
    read_back: AtomicU64,
    /// Textures that moved, their bytes, and heaps that were to become empty: did, did not.
    moved: AtomicU64,
    moved_bytes: AtomicU64,
    emptied: AtomicU64,
    stubborn: AtomicU64,
    /// Heaps made again right after compaction had given one back.
    rebounds: AtomicU64,
    /// How often the budgets had held something for too long ([`Pace::relieve`]).
    relieved: AtomicU64,
    /// Textures that are one nobody had any more ([`Shelf`]).
    again: AtomicU64,
    bursts: AtomicU64,
    /// `CreateHeap` and `CreatePlacedResource2`, apart.
    heap_creations: Creations,
    placed_creations: Creations,
    /// Heaps the worker made before anything needed them.
    heaps_ahead: AtomicU64,
}

/// See the module.
static THE_FILES: OnceLock<Weak<Card>> = OnceLock::new();

/// The files' heaps with nothing in them go back to the card at once: memory was refused to somebody.
pub(super) fn empties() {
    if let Some(card) = THE_FILES.get().and_then(Weak::upgrade) {
        card.empties();
    }
    if let Some(reaper) = Reaper::shared() {
        reaper.flush();
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Move {
    Fragment,
    OnlyFree,
    Turn,
    Recovery(Instant),
}

impl Move {
    fn valid_for(self, since: Option<Instant>) -> bool {
        match self {
            Move::Recovery(campaign) => since == Some(campaign),
            _ => true,
        }
    }
}

pub(super) struct Card {
    reaper: Option<Arc<Reaper>>,
    options: Options,
    device: ID3D12Device10,
    queue: ID3D12CommandQueue,
    fence: ID3D12Fence,
    /// The fence's last value. (Held while a list is sent: the values go up in the lists' order.)
    sent: Mutex<u64>,
    /// Textures in blocks may begin with a level that ends within one.
    broken_blocks: bool,
    sizes: AllocationSizes,
    /// (Whoever has this locked waits for nothing else.)
    shelf: Mutex<Shelf<Grave>>,
    /// Bytes of what is on it.
    spared: AtomicU64,
    /// Where textures may come from beside the game's files: with `LARP_PC_GDEFLATE_CACHE=1` only.
    gdeflate: OnceLock<Arc<Loader>>,
    /// Larger textures nobody has any more, kept as the small ones are on the shelf, and their bytes. Only with `gdeflate`.
    ring: Mutex<Ring<Shape, Grave>>,
    ringed: AtomicU64,
    heaps: Mutex<Heaps>,
    /// Serialize misses without keeping unrelated placements, frees or budget snapshots behind CreateHeap.
    grow: Mutex<()>,
    graves: Mutex<Vec<Grave>>,
    /// Keep budget-driven moves distinct from ordinary defragmentation during upload bursts.
    moves: Mutex<VecDeque<(Weak<Tex>, Move)>>,
    /// Some of them wait for the next frame's budget.
    moves_wait: AtomicBool,
    /// Windows lets us have little more than we have.
    short: AtomicBool,
    /// What Windows moved out comes back, and how much of it did not the last time.
    back: Mutex<(Back, u64)>,
    /// What is left until textures go beside the card ([`limit::left`]), less what was made since that was looked at.
    left: AtomicI64,
    /// At this value of `left` the worker takes another sample even during a burst.
    check_at: AtomicI64,
    budget_bytes: AtomicU64,
    headroom: AtomicU64,
    room: Mutex<Room>,
    /// Rows were given back ([`Card::rows_freed`]).
    freed: Condvar,
    /// Something was placed in a heap of large textures since the worker last thought of the next one.
    filling: AtomicBool,
    /// How many threads wait for room to lay rows out.
    starved: AtomicU32,
    /// Whoever makes another buffer for rows. (Never kept while waiting for the card: the worker may wait for it.)
    widen: Mutex<()>,
    pending: Mutex<Pending>,
    /// How many frames began.
    frames: AtomicU64,
    /// Handles somebody waits for ([`Card::hurry`]).
    hurried: Mutex<Vec<u64>>,
    /// Set when there is something to do; set when the card has come so far.
    woken: [Event; 2],
    adapter: Option<IDXGIAdapter3>,
    failures: Mutex<Vec<String>>,
    pub(super) counts: Counts,
}

impl Drop for Card {
    fn drop(&mut self) {
        let sent = *lock(&self.sent);
        if sent > 0 {
            // SAFETY: our fence; without an event the call returns when it has come so far.
            let _ = unsafe { self.fence.SetEventOnCompletion(sent, HANDLE::default()) };
        }
        if let Some(reaper) = &self.reaper {
            reaper.flush();
        }
        self.flush_heap_trace(true);
    }
}

impl Card {
    pub(super) fn new(device: &ID3D12Device) -> Result<Arc<Card>, String> {
        static SAID: Once = Once::new();
        let options = Options::new();
        SAID.call_once(|| tracing::info!("PC renderer: file streaming: {}", options.streaming()));
        Self::with(device, options)
    }

    fn with(device: &ID3D12Device, options: Options) -> Result<Arc<Card>, String> {
        // SAFETY: plain creations and queries.
        unsafe {
            let desc = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_COPY, ..Default::default() };
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&desc).map_err(err("the files' queue"))?;
            let mut o = D3D12_FEATURE_DATA_D3D12_OPTIONS8::default();
            let asked = device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS8, (&raw mut o).cast(), size_of_val(&o) as u32);
            let adapter = CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0)).and_then(|f| f.EnumAdapterByLuid(device.GetAdapterLuid())).ok();
            let trace = options.heap_trace.then(HeapTrace::default);
            let card = Arc::new(Card {
                reaper: Reaper::shared(),
                options,
                queue,
                fence: device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(err("the files' fence"))?,
                sent: Mutex::new(0),
                broken_blocks: asked.is_ok() && o.UnalignedBlockTexturesSupported.as_bool(),
                sizes: AllocationSizes::default(),
                shelf: Mutex::default(),
                spared: AtomicU64::new(0),
                gdeflate: OnceLock::new(),
                ring: Mutex::default(),
                ringed: AtomicU64::new(0),
                heaps: Mutex::new(Heaps { trace, ..Default::default() }),
                grow: Mutex::default(),
                graves: Mutex::default(),
                moves: Mutex::default(),
                moves_wait: AtomicBool::new(false),
                short: AtomicBool::new(false),
                back: Mutex::default(),
                left: AtomicI64::new(i64::MAX),
                check_at: AtomicI64::new(i64::MIN),
                budget_bytes: AtomicU64::new(0),
                headroom: AtomicU64::new(u64::MAX),
                room: Mutex::default(),
                freed: Condvar::new(),
                filling: AtomicBool::new(false),
                starved: AtomicU32::new(0),
                widen: Mutex::default(),
                pending: Mutex::default(),
                frames: AtomicU64::new(0),
                hurried: Mutex::default(),
                woken: [Event::new()?, Event::new()?],
                adapter,
                failures: Mutex::default(),
                counts: Counts::default(),
                device: device.cast().map_err(err("the device is no ID3D12Device10"))?,
            });
            let _ = THE_FILES.set(Arc::downgrade(&card));
            if let Some(loader) = gdeflate::open(device) {
                let _ = card.gdeflate.set(loader);
            }
            Ok(card)
        }
    }

    #[cfg(test)]
    pub(super) fn gdeflate(&self) -> Option<&Arc<Loader>> {
        self.gdeflate.get()
    }

    #[cfg(test)]
    pub(super) fn set_gdeflate(&self, loader: Arc<Loader>) {
        assert!(self.gdeflate.set(loader).is_ok());
    }

    #[cfg(test)]
    pub(super) fn collect(&self) {
        Worker::collect(self);
    }

    #[cfg(test)]
    pub(super) fn ringed_bytes(&self) -> u64 {
        assert_eq!(self.ringed.load(Relaxed), lock(&self.ring).bytes());
        self.ringed.load(Relaxed)
    }

    fn heap_size(&self, kind: usize) -> u64 {
        if kind == 0 { HEAP[0] } else { self.options.normal_heap }
    }

    fn flush_heap_trace(&self, finished: bool) {
        if !self.options.heap_trace {
            return;
        }
        let (events, truncated, seen) = {
            let mut h = lock(&self.heaps);
            let Some(t) = &mut h.trace else { return };
            let truncated = t.seen > HEAP_TRACE_LIMIT && !t.announced_truncation;
            t.announced_truncation |= truncated;
            (std::mem::take(&mut t.events), truncated, t.seen)
        };
        // One streaming worker flushes each card. Its watermark follows that batch's events in the log.
        let snapshot = !events.is_empty() || truncated;
        for (seq, event) in events {
            let p = event.place;
            tracing::info!(
                "PC renderer: file heap trace seq={seq} {:?} kind={} heap={} offset={} bytes={} heap_bytes={} beside={} only_free={} recovering={}",
                event.action, p.kind, p.heap, p.at, p.bytes, event.heap_bytes, event.beside, event.only_free, event.recovering
            );
        }
        if truncated {
            tracing::info!("PC renderer: file heap allocation trace truncated after {HEAP_TRACE_LIMIT} events");
        }
        if snapshot {
            let recorded = seen.min(HEAP_TRACE_LIMIT);
            tracing::info!("PC renderer: file heap allocation trace snapshot: recorded={recorded} seen={seen} truncated={}", seen > recorded);
        }
        if finished {
            tracing::info!("PC renderer: file heap allocation trace ended: {seen} events, complete={}", seen <= HEAP_TRACE_LIMIT);
        }
    }

    /// Counts what the card would not do, and says the first few.
    fn failed(&self, why: &str) {
        self.counts.failed.fetch_add(1, Relaxed);
        let mut all = lock(&self.failures);
        if all.len() < 12 && !all.iter().any(|w| w == why) {
            tracing::warn!(why, "PC renderer: a file's texture");
            all.push(why.to_owned());
        }
    }

    /// A stretch of a heap of this kind for a texture, and the heap.
    fn take(&self, kind: usize, bytes: u64, of: &Weak<Tex>, only_free: bool, since: Option<Instant>) -> Result<Option<(ID3D12Heap, Place)>, String> {
        let bytes = bytes.max(1).next_multiple_of(STEP[kind]);
        let size = self.heap_size(kind).max(bytes);
        let mut growing = None;
        let (mut held, full) = loop {
            let mut heaps = lock(&self.heaps);
            let first = if self.options.heap_search && since.is_none() { heaps.start(kind, bytes) } else { 0 };
            // (What is free on the card costs nothing more. What is beside it is for when no more is to be had there.)
            let full = !only_free && limit::beside() && self.left.load(Relaxed) < size as i64;
            for beside in [false, true].into_iter().take(1 + usize::from(full)) {
                for (n, h) in heaps.all[kind].iter_mut().enumerate().skip(first) {
                    if let Some(h) = h
                        && h.beside == beside
                        && h.closing.is_none()
                        && (h.used > 0 || (!only_free && since.is_none()))
                        && since.is_none_or(|s| h.born >= s)
                        && let Some(at) = h.stretches.take(bytes)
                    {
                        h.empty = None;
                        h.used += bytes;
                        h.of.insert(at, of.clone());
                        let (heap, heap_bytes) = (h.heap.clone(), h.bytes);
                        let place = Place { kind, heap: n, at, bytes };
                        heaps.note(place, heap_bytes, beside, HeapAction::Reuse, only_free, since.is_some());
                        self.placed_large(kind, only_free, since);
                        return Ok(Some((heap, place)));
                    }
                }
            }
            if only_free {
                return Ok(None);
            }
            if !self.options.stream {
                break (Some(heaps), full);
            }
            if growing.is_some() {
                break (None, full);
            }
            // Never wait for the creator under heaps. Search again after it publishes its new holes.
            drop(heaps);
            growing = Some(lock(&self.grow));
        };
        let make = |properties: D3D12_HEAP_PROPERTIES| self.create_heap(size, properties);
        let ordinary = (full && limit::ordinary_has(size)).then(|| make(limit::ordinary()).ok().flatten()).flatten();
        let beside = ordinary.is_some();
        let heap = match ordinary {
            Some(heap) => Some(heap),
            None => {
                let of_the_card = || make(D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() });
                let heap = card::again(of_the_card, || {
                    let heaps = held.get_or_insert_with(|| lock(&self.heaps));
                    self.give_spares(heaps);
                    let gone: Vec<_> = heaps.all.iter_mut().flatten().filter_map(|h| h.take_if(|h| h.empty.is_some())).collect();
                    if self.options.stream {
                        drop(held.take());
                    }
                    drop(gone);
                    if let Some(reaper) = &self.reaper {
                        reaper.flush();
                    }
                });
                let heap = heap.map_err(err("a heap for textures"))?;
                self.left.fetch_sub(size as i64, Relaxed);
                heap
            }
        };
        let heap = heap.ok_or("no heap for textures")?;
        let mut stretches = Stretches::of(size);
        let at = stretches.take(bytes).ok_or("a heap too short")?;
        let of = BTreeMap::from([(at, of.clone())]);
        let new = Some(Heap { heap: heap.clone(), bytes: size, used: bytes, stretches, of, empty: None, closing: None, rests: None, beside, born: Instant::now() });
        let mut heaps = held.unwrap_or_else(|| lock(&self.heaps));
        let n = match heaps.all[kind].iter().position(Option::is_none) {
            Some(n) => {
                heaps.all[kind][n] = new;
                n
            }
            None => {
                heaps.all[kind].push(new);
                heaps.all[kind].len() - 1
            }
        };
        if self.options.heap_search {
            heaps.available(kind, n);
        }
        if self.options.pace && !beside && since.is_none() && size == self.heap_size(kind) && heaps.grew(kind, Instant::now()) {
            self.counts.rebounds.fetch_add(1, Relaxed);
        }
        let place = Place { kind, heap: n, at, bytes };
        heaps.note(place, size, beside, HeapAction::Create, only_free, since.is_some());
        self.placed_large(kind, only_free, since);
        Ok(Some((heap, place)))
    }

    fn create_heap(&self, size: u64, properties: D3D12_HEAP_PROPERTIES) -> windows::core::Result<Option<ID3D12Heap>> {
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: size,
            Properties: properties,
            Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES | D3D12_HEAP_FLAG_CREATE_NOT_ZEROED,
            ..Default::default()
        };
        let mut heap: Option<ID3D12Heap> = None;
        let began = Instant::now();
        // SAFETY: a plain creation.
        let created = unsafe { self.device.CreateHeap(&desc, &mut heap) };
        self.counts.heap_creations.note("CreateHeap", began.elapsed());
        created.map(|()| heap)
    }

    fn placed_large(&self, kind: usize, only_free: bool, since: Option<Instant>) {
        if kind == 1 && !only_free && since.is_none() {
            self.filling.store(true, Relaxed);
        }
    }

    /// Makes the next heap of large textures before the open ones are full, so that nobody has to wait for it. Only while textures are being placed, so
    /// that one which expires unused is not made again, and only with memory to spare ([`heap_wanted`]). It stays as long as any empty heap.
    fn grow_ahead(&self) {
        if !self.filling.swap(false, Relaxed) || !self.options.stream || self.moving().is_some() {
            return;
        }
        let size = self.heap_size(1);
        let wanted = || {
            let open_free: u64 = lock(&self.heaps).all[1].iter().flatten().filter(|h| !h.beside && h.closing.is_none()).map(|h| h.bytes - h.used).sum();
            self.left.load(Relaxed) >= size as i64
                && heap_wanted(limit::pressure(), self.short.load(Relaxed), self.headroom.load(Relaxed), open_free, size)
        };
        if !wanted() {
            return;
        }
        // Whoever makes a heap already brings what is missing.
        let Ok(_growing) = self.grow.try_lock() else { return };
        if !wanted() {
            return;
        }
        // (A refusal is left at that: nothing is put away for a heap nobody needs yet.)
        let Ok(Some(heap)) = self.create_heap(size, D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() }) else { return };
        self.left.fetch_sub(size as i64, Relaxed);
        let now = Instant::now();
        let new = Some(Heap {
            heap, bytes: size, used: 0, stretches: Stretches::of(size), of: BTreeMap::new(),
            empty: Some(now), closing: None, rests: None, beside: false, born: now,
        });
        let mut heaps = lock(&self.heaps);
        let n = match heaps.all[1].iter().position(Option::is_none) {
            Some(n) => {
                heaps.all[1][n] = new;
                n
            }
            None => {
                heaps.all[1].push(new);
                heaps.all[1].len() - 1
            }
        };
        if self.options.heap_search {
            heaps.available(1, n);
        }
        if self.options.pace && heaps.grew(1, now) {
            self.counts.rebounds.fetch_add(1, Relaxed);
        }
        self.counts.heaps_ahead.fetch_add(1, Relaxed);
    }

    /// Rows may have been given back: whoever waits for room looks again.
    fn rows_freed(&self) {
        if self.starved.load(Relaxed) > 0 {
            // (Under the lock, or it could fall between a waiter's look and its sleep.)
            drop(lock(&self.room));
            self.freed.notify_all();
        }
    }

    fn empties(&self) {
        // (Whoever has them now may be the one that waits for memory.)
        let Ok(mut heaps) = self.heaps.try_lock() else { return };
        self.give_spares(&mut heaps);
        let gone: Vec<_> = heaps.all.iter_mut().flatten().filter_map(|h| h.take_if(|h| h.empty.is_some())).collect();
        drop(heaps);
        // Allocation recovery must actually free memory before card::again retries.
        drop(gone);
    }

    /// A small texture of this shape that nobody has any more, and its place, for `of`.
    fn spare(&self, shape: &Shape, of: &Weak<Tex>) -> Option<(ID3D12Resource, Place)> {
        if self.spared.load(Relaxed) == 0 {
            return None;
        }
        let grave = {
            let mut shelf = lock(&self.shelf);
            let grave = shelf.take(shape);
            self.spared.store(shelf.bytes, Relaxed);
            grave?
        };
        self.again(grave, of)
    }

    /// The same of the larger ones.
    fn ringed(&self, shape: &Shape, of: &Weak<Tex>) -> Option<(ID3D12Resource, Place)> {
        let grave = {
            let mut ring = lock(&self.ring);
            let grave = ring.take(shape);
            self.ringed.store(ring.bytes(), Relaxed);
            grave?
        };
        self.again(grave, of)
    }

    fn again(&self, grave: Grave, of: &Weak<Tex>) -> Option<(ID3D12Resource, Place)> {
        let place = grave.place;
        let mut heaps = lock(&self.heaps);
        let Some(Some(h)) = heaps.all[place.kind].get_mut(place.heap).filter(|h| h.as_ref().is_some_and(|h| h.closing.is_none())) else {
            // (Its heap is to become empty.)
            drop(heaps);
            lock(&self.graves).push(grave);
            return None;
        };
        h.of.insert(place.at, of.clone());
        drop(heaps);
        self.counts.again.fetch_add(1, Relaxed);
        Some((grave.resource, place))
    }

    /// Which of these textures nobody has any more are to go now. The small ones stay for the next of their shape while the card has room, and those
    /// that stayed too long, or that are too many, go in their stead.
    fn sorted(&self, graves: Vec<Grave>) -> Vec<Grave> {
        let graves = self.round(graves);
        let some = self.spared.load(Relaxed) > 0;
        // (The trace of the heaps is to have every texture's own beginning and end.)
        if !self.options.spares || self.options.heap_trace || (graves.is_empty() && !some) {
            return graves;
        }
        if self.short.load(Relaxed) || self.urgent() || limit::pressure() != Pressure::Normal {
            let mut gone = if some { self.spares(|_| true) } else { Vec::new() };
            gone.extend(graves);
            return gone;
        }
        let open: Vec<bool> = if graves.is_empty() {
            Vec::new()
        } else {
            lock(&self.heaps).all[0].iter().map(|h| h.as_ref().is_some_and(|h| h.closing.is_none() && !h.beside)).collect()
        };
        let stays = |g: &Grave| g.place.kind == 0 && g.place.bytes <= SPARE_MOST && open.get(g.place.heap) == Some(&true) && g.alone();
        let (stay, mut gone): (Vec<_>, Vec<_>) = graves.into_iter().partition(stays);
        let now = Instant::now();
        let mut shelf = lock(&self.shelf);
        shelf.rested(now, &mut gone);
        for g in stay {
            shelf.put(g.shape, g.place.bytes, now, g, &mut gone);
        }
        self.spared.store(shelf.bytes, Relaxed);
        gone
    }

    /// The same for the larger ones, with the cache on the disk alone. None stays on a card that has not plenty of room ([`gdeflate::ring_most`]).
    fn round(&self, graves: Vec<Grave>) -> Vec<Grave> {
        if self.gdeflate.get().is_none() || self.options.heap_trace || (graves.is_empty() && self.ringed.load(Relaxed) == 0) {
            return graves;
        }
        let most = gdeflate::ring_most(limit::pressure(), self.short.load(Relaxed) || self.urgent(), self.headroom.load(Relaxed));
        let open: Vec<bool> = if most == 0 || graves.is_empty() {
            Vec::new()
        } else {
            lock(&self.heaps).all[1].iter().map(|h| h.as_ref().is_some_and(|h| h.closing.is_none() && !h.beside)).collect()
        };
        let stays = |g: &Grave| g.place.kind == 1 && g.place.bytes <= gdeflate::RING_ONE && open.get(g.place.heap) == Some(&true) && g.alone();
        let (stay, mut gone): (Vec<_>, Vec<_>) = graves.into_iter().partition(stays);
        let now = Instant::now();
        let mut ring = lock(&self.ring);
        for g in stay {
            ring.put(g.shape, g.place.bytes, now, g);
        }
        ring.trim(most, now, &mut gone);
        self.ringed.store(ring.bytes(), Relaxed);
        gone
    }

    /// Bytes of textures that are kept for the next ones and nobody's until then.
    fn nobodys(&self) -> u64 {
        self.spared.load(Relaxed) + self.ringed.load(Relaxed)
    }

    /// Takes some off the shelf, and of the larger ones.
    fn spares(&self, which: impl Fn(&Grave) -> bool) -> Vec<Grave> {
        let mut gone = Vec::new();
        let mut shelf = lock(&self.shelf);
        shelf.remove(&which, &mut gone);
        self.spared.store(shelf.bytes, Relaxed);
        drop(shelf);
        if self.ringed.load(Relaxed) > 0 {
            let mut ring = lock(&self.ring);
            ring.remove(which, &mut gone);
            self.ringed.store(ring.bytes(), Relaxed);
        }
        gone
    }

    /// Memory was refused to somebody: nothing is kept for later.
    fn give_spares(&self, heaps: &mut Heaps) {
        if self.nobodys() == 0 {
            return;
        }
        for Grave { resource, place, .. } in self.spares(|_| true) {
            drop(resource);
            self.give_into(heaps, place);
        }
    }

    /// What lies in a heap that is to become empty stays for nobody.
    fn leave_closing(&self) {
        if self.nobodys() == 0 {
            return;
        }
        let closing = lock(&self.heaps).all.each_ref().map(|all| all.iter().map(|h| h.as_ref().is_some_and(|h| h.closing.is_some())).collect::<Vec<bool>>());
        if closing.iter().flatten().any(|&c| c) {
            let gone = self.spares(|g| closing[g.place.kind].get(g.place.heap) == Some(&true));
            lock(&self.graves).extend(gone);
        }
    }

    fn give(&self, p: Place) {
        self.give_into(&mut lock(&self.heaps), p);
    }

    fn give_into(&self, heaps: &mut Heaps, p: Place) {
        if let Some(Some(h)) = heaps.all[p.kind].get_mut(p.heap) {
            h.stretches.give(p.at, p.bytes);
            h.of.remove(&p.at);
            h.used -= p.bytes;
            if h.used == 0 {
                h.empty = Some(Instant::now());
            }
            let (heap_bytes, beside) = (h.bytes, h.beside);
            if self.options.heap_search {
                heaps.available(p.kind, p.heap);
            }
            heaps.note(p, heap_bytes, beside, HeapAction::Return, false, false);
        }
    }

    /// Chooses the emptiest heap of either kind to become empty, if much of the heaps is free and the others have room for what is in it. Then all of
    /// its textures are to move.
    fn choose(&self, compact: bool, defer: bool) {
        let short = self.short.load(Relaxed);
        let since = self.moving();
        let (mut moves, mut priority, mut busy) = (Vec::new(), Vec::new(), false);
        let paced = self.options.pace && !self.urgent();
        for kind in 0..HEAP.len() {
            let nominal = self.heap_size(kind);
            let mut held = lock(&self.heaps);
            let rebound_age = held.rebound_age(kind, Instant::now(), paced);
            let heaps = &mut held.all[kind];
            let (mut all, mut free, mut closing) = (0, 0, 0);
            for h in heaps.iter_mut().flatten() {
                if h.closing.is_some_and(|c| c.elapsed() >= STUBBORN) {
                    (h.closing, h.rests) = (None, Some(Instant::now()));
                    self.counts.stubborn.fetch_add(1, Relaxed);
                }
                closing += usize::from(h.closing.is_some());
                if !h.beside && h.used > 0 {
                    all += h.bytes;
                    if !compact || h.closing.is_none() {
                        free += h.bytes - h.used;
                    }
                }
            }
            let rested = |h: &Heap| h.closing.is_none() && h.used > 0 && h.rests.is_none_or(|r| r.elapsed() >= REST);
            if let Some(since) = since {
                if closing == 0
                    && let Some(h) = heaps.iter_mut().flatten().filter(|h| !h.beside && h.born < since && rested(h)).min_by_key(|h| h.born)
                {
                    h.closing = Some(Instant::now());
                    closing = 1;
                    moves.extend(h.of.values().map(|t| (t.clone(), Move::Recovery(since))));
                }
                busy |= closing > 0;
                continue;
            }
            if closing == 0
                && let Some(from) = turns(limit::beside(), self.left.load(Relaxed), nominal)
                && (from || limit::ordinary_has(nominal))
                && let Some(h) = heaps.iter_mut().flatten().filter(|h| h.beside == from && rested(h) && h.bytes == nominal).min_by_key(|h| h.used)
            {
                h.closing = Some(Instant::now());
                let queue = if super::dlss_inputs::vram_trim() { &mut priority } else { &mut moves };
                queue.extend(h.of.values().map(|t| (t.clone(), Move::Turn)));
                continue;
            }
            if !(Holes { all, free, closing, heap: nominal }).may_move(defer, short, compact, rebound_age) {
                continue;
            }
            // (Some is lost where the others have it in short stretches.)
            let fits = |h: &Heap| h.used <= h.bytes / 4 * 3 && h.used + h.used / 4 <= free - (h.bytes - h.used);
            if !compact {
                if let Some(h) = heaps.iter_mut().flatten().filter(|h| !h.beside && rested(h) && fits(h)).min_by_key(|h| h.used) {
                    h.closing = Some(Instant::now());
                    moves.extend(h.of.values().map(|t| (t.clone(), Move::Fragment)));
                }
                continue;
            }

            let available = |h: &Heap| !h.beside && h.closing.is_none();
            let hole_count: usize = heaps.iter().flatten().filter(|h| available(h)).map(|h| h.stretches.free.len()).sum();
            // Even vacant historical heap slots count toward the snapshot limit.
            // Large plans retain the old policy; a preview is an optimization, not a new allocation restriction.
            if heaps.len() > PLAN_HEAPS || hole_count > PLAN_HOLES {
                if let Some(h) = heaps.iter_mut().flatten().filter(|h| !h.beside && rested(h) && fits(h)).min_by_key(|h| h.used) {
                    h.closing = Some(Instant::now());
                    moves.extend(h.of.values().map(|t| (t.clone(), Move::OnlyFree)));
                }
                continue;
            }
            let mut order: Vec<_> = heaps.iter().enumerate()
                .filter_map(|(n, h)| h.as_ref().filter(|h| !h.beside && rested(h) && fits(h)).map(|h| (h.used, n)))
                .collect();
            order.sort_unstable();
            if order.is_empty() {
                continue;
            }
            let holes: Vec<_> = heaps.iter().map(|h| h.as_ref().filter(|h| available(h)).map(|h| h.stretches.clone())).collect();
            // The first untested source remains an option if the bounded previews cannot find a fit.
            let sources: Vec<_> = order.into_iter().take(PLAN_SOURCES + 1).enumerate().map(|(i, (used, index))| {
                let h = heaps[index].as_ref().expect("the candidate heap");
                let places = (i < PLAN_SOURCES && h.of.len() <= PLAN_PLACES).then(|| h.places());
                CompactSource { index, born: h.born, used, places }
            }).collect();

            // Neither creating textures nor returning their places has to wait for this preview.
            drop(held);
            let Some(source) = sources.into_iter().find(|s| {
                s.places.as_ref().is_none_or(|p| packs(&holes, s.index, p))
            }) else { continue };
            if self.moving().is_some() {
                continue;
            }
            let mut held = lock(&self.heaps);
            // (Asked again: a heap may have been made meanwhile, just after one was given back.)
            let rebound_age = held.rebound_age(kind, Instant::now(), paced);
            let heaps = &mut held.all[kind];
            let closing = heaps.iter().flatten().filter(|h| h.closing.is_some()).count();
            let (all, free) = heaps.iter().flatten().filter(|h| !h.beside).fold((0u64, 0u64), |(all, free), h| {
                (all + h.bytes, free + if h.closing.is_none() { h.bytes - h.used } else { 0 })
            });
            if !(Holes { all, free, closing, heap: nominal }).may_move(defer, short, compact, rebound_age) {
                continue;
            }
            let Some(Some(h)) = heaps.get_mut(source.index) else { continue };
            if h.beside || !rested(h) || h.born != source.born || h.used != source.used
                || h.used > h.bytes / 4 * 3 || h.used + h.used / 4 > free.saturating_sub(h.bytes - h.used)
                || source.places.is_some_and(|p| h.of.len() > PLAN_PLACES || h.places() != p)
            {
                continue;
            }
            // New allocations may have consumed a hole. Worker::moves will still reopen the heap on a miss.
            h.closing = Some(Instant::now());
            moves.extend(h.of.values().map(|t| (t.clone(), Move::OnlyFree)));
        }
        let mut queued = lock(&self.moves);
        // Even turns queued just before a burst must run ahead of paused fragmentation.
        for item in priority.into_iter().rev() {
            queued.push_front(item);
        }
        queued.extend(moves);
        if let Some(campaign) = since && !busy && self.moving() == Some(campaign) {
            let mut back = lock(&self.back);
            if let Some(done) = finish_recovery(back.0, campaign, Instant::now()) {
                back.0 = done;
            }
        }
    }

    /// Since when the textures move out of all heaps there were, if they do.
    fn moving(&self) -> Option<Instant> {
        let (state @ Back::Moving(_, _), _) = *lock(&self.back) else { return None };
        let sample = super::strayed::sample();
        live_recovery(state, sample, Instant::now())
    }

    /// Moves file textures into new heaps once Windows has left enough VRAM evicted and headroom has been steady.
    pub(super) fn fetch_back(&self, budget: Option<(u64, u64)>) {
        if crate::panels::f1::base::rig::on_wine() {
            return;
        }
        let sample = super::strayed::sample();
        let at = Instant::now();
        let mut back = lock(&self.back);
        let beside = limit::beside();
        let (now, stayed) = *back;
        let governed = governed_budget(budget, super::card::governor::tight(), super::card::governor::cache_target());
        if let Some(next) = fetch_back_step(now, stayed, sample, governed, beside, at) {
            match (next.0, now, sample, budget) {
                (Back::Moving(_, _), Back::Wanted(_), Some(s), _) => {
                    tracing::info!("PC renderer: Windows moved {} MiB of the card's memory out, and there is room again: the files' textures move into new memory", s.bytes >> 20);
                }
                (Back::No, Back::Over(_, before), Some(s), _) => {
                    tracing::info!("PC renderer: of {} MiB outside the card {} are left", before >> 20, s.bytes >> 20);
                }
                (Back::No, Back::Moving(since, _), Some(s), Some((room, used))) if s.fresh(at) && s.valid_since <= since => {
                    tracing::info!("PC renderer: stopping evicted texture recovery because VRAM headroom dropped or the memory governor holds it back ({} of {} MiB used)", used >> 20, room >> 20);
                }
                (Back::No, Back::Moving(_, _), _, _) => {
                    tracing::info!("PC renderer: stopping evicted texture recovery until memory readings are steady again");
                }
                _ => {}
            }
            *back = next;
        }
    }

    /// Which card it is.
    pub(super) fn luid(&self) -> windows::Win32::Foundation::LUID {
        // SAFETY: a plain question.
        unsafe { self.device.GetAdapterLuid() }
    }

    /// So little is left that giving memory back comes before everything else.
    fn urgent(&self) -> bool {
        self.headroom.load(Relaxed) < URGENT
    }

    /// Some of the textures that are to move, within what is left of the frame's budget. The first of a frame goes whatever its size.
    fn paced_moves(&self, defer: bool, pace: &mut MovePace) -> Vec<(Arc<Tex>, Move)> {
        let (most, most_bytes) = pace.budget(self.frames.load(Relaxed), Instant::now(), self.short.load(Relaxed));
        let (mut count, mut bytes) = (pace.count, pace.bytes);
        let mut moves = lock(&self.moves);
        let mut some = Vec::new();
        let mut wait = false;
        while let Some((t, kind)) = moves.front() {
            if defer && *kind == Move::Fragment {
                break;
            }
            if let Some(t) = t.upgrade() {
                let its = t.bytes();
                if count >= most || (count > 0 && bytes + its > most_bytes) {
                    wait = true;
                    break;
                }
                (count, bytes) = (count + 1, bytes + its);
                some.push((t, *kind));
            }
            moves.pop_front();
        }
        self.moves_wait.store(wait, Relaxed);
        some
    }

    /// Some of the textures that are to move.
    fn next_moves(&self, defer: bool) -> Vec<(Arc<Tex>, Move)> {
        let (most, mut bytes) = MOVES[usize::from(self.short.load(Relaxed))];
        let mut moves = lock(&self.moves);
        let mut some = Vec::new();
        while some.len() < most
            && bytes > 0
            && let Some((t, kind)) = moves.pop_front_if(|(_, kind)| !defer || *kind != Move::Fragment)
        {
            if let Some(t) = t.upgrade() {
                bytes = bytes.saturating_sub(t.bytes());
                some.push((t, kind));
            }
        }
        some
    }

    /// Bytes of the heaps on the card, and how many of them nobody has. (What is on the shelf is nobody's.)
    pub(super) fn memory(&self) -> (u64, u64) {
        let (all, free) = self.memory_of(false);
        (all, (free + self.nobodys()).min(all))
    }

    /// The same of those beside it.
    pub(super) fn memory_beside(&self) -> (u64, u64) {
        self.memory_of(true)
    }

    fn memory_of(&self, beside: bool) -> (u64, u64) {
        let heaps = lock(&self.heaps);
        heaps.all.iter().flatten().flatten().filter(|h| h.beside == beside).fold((0, 0), |(all, free), h| (all + h.bytes, free + h.bytes - h.used))
    }

    /// One consistent snapshot of local capacity, local holes and nonlocal capacity for the trim decision.
    pub(super) fn usage(&self) -> (u64, u64, u64) {
        if !self.options.stream {
            let (all, free) = self.memory();
            return (all, free, self.memory_beside().0);
        }
        let (all, free, beside) = lock(&self.heaps).all.iter().flatten().flatten().fold((0, 0, 0), |(all, free, beside), h| {
            if h.beside { (all, free, beside + h.bytes) } else { (all + h.bytes, free + h.bytes - h.used, beside) }
        });
        // (As in `memory`.)
        (all, (free + self.nobodys()).min(all), beside)
    }

    /// What we may have of the card's memory, and what we have.
    pub(super) fn budget(&self) -> (Option<(u64, u64)>, Pressure) {
        self.check_at.store(i64::MIN, Relaxed);
        let Some(adapter) = &self.adapter else { return (None, Pressure::Normal) };
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        // SAFETY: a plain query into our own structure.
        if let Err(why) = unsafe { adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info) } {
            if self.budget_bytes.swap(0, Relaxed) != 0 {
                tracing::warn!("PC renderer: lost the files' VRAM budget: {why}");
            }
            self.headroom.store(u64::MAX, Relaxed);
            self.short.store(false, Relaxed);
            return (None, Pressure::Normal);
        }
        let (room, used) = (limit::of(info.Budget), info.CurrentUsage);
        let fg = card::fg_reserve();
        let (pressure, short) = Pressure::sample(room, used, self.short.load(Relaxed), fg);
        self.budget_bytes.store(room, Relaxed);
        self.headroom.store(if room == 0 { u64::MAX } else { room.saturating_sub(used) }, Relaxed);
        self.short.store(short, Relaxed);
        self.left.store(limit::left([used, room]), Relaxed);
        self.check_at.store(check_at(room, used, fg, limit::trims().burst), Relaxed);
        (Some((room, used)), pressure)
    }

    fn chunk(&self, bytes: u64) -> Result<Arc<Chunk>, String> {
        // (Ordinary memory in the processor's caches: rows are laid out in no order the other kinds would like.)
        let props = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_CUSTOM,
            CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
            MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
            ..Default::default()
        };
        let mut made: Option<ID3D12Resource> = None;
        let mut cpu = std::ptr::null_mut();
        // SAFETY: a plain creation, mapped for as long as it lives.
        unsafe {
            let desc = buffer_desc(bytes, D3D12_RESOURCE_FLAG_NONE);
            self.device.CreateCommittedResource(&props, D3D12_HEAP_FLAG_CREATE_NOT_ZEROED, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut made).map_err(err("room for rows"))?;
            let resource = made.ok_or("no room for rows")?;
            resource.Map(0, None, Some(&mut cpu)).map_err(err("its mapping"))?;
            Ok(Arc::new(Chunk { resource, cpu: cpu as usize, bytes, taken: Mutex::new(Instant::now()) }))
        }
    }

    /// Room for rows: a buffer and where in it. `patient`: if there is none, it is waited for until the card has done some of its work. (Not by
    /// whoever has something the worker needs for that.)
    fn room(&self, bytes: u64, patient: bool) -> Result<(Arc<Chunk>, u64), String> {
        if bytes > CHUNK / 2 {
            return Ok((self.chunk(bytes)?, 0));
        }
        let mut waited = None;
        let mut widening = None;
        loop {
            let room = {
                let mut room = lock(&self.room);
                room.used = Some(Instant::now());
                if let Some((chunk, taken)) = &mut room.now {
                    let at = taken.next_multiple_of(PLACEMENT);
                    if at + bytes <= chunk.bytes {
                        *taken = at + bytes;
                        return Ok((chunk.clone(), at));
                    }
                }
                // (The last one is free as well when nothing in it is left on its way.)
                let last = room.now.take();
                let its = |c: &Arc<Chunk>| 1 + usize::from(last.as_ref().is_some_and(|(l, _)| Arc::ptr_eq(l, c)));
                let free = room.all.iter().find(|c| Arc::strong_count(c) == its(c)).cloned();
                // (Only for the card, and only while it has something to do.)
                let next = match free {
                    Some(c) => Some(c),
                    None if room.all.len() < CHUNKS || !patient || !self.busy() => {
                        if self.options.opt2 {
                            // Making and mapping one takes long. What still fits into the last one goes on meanwhile.
                            room.now = last;
                            drop(room);
                            if widening.is_none() {
                                // (Somebody else may have made one until it is our turn: look again.)
                                widening = Some(lock(&self.widen));
                                continue;
                            }
                            let c = self.chunk(CHUNK)?;
                            let mut room = lock(&self.room);
                            room.all.push(c.clone());
                            room.now = Some((c.clone(), bytes));
                            return Ok((c, 0));
                        }
                        let c = self.chunk(CHUNK)?;
                        room.all.push(c.clone());
                        Some(c)
                    }
                    None => None,
                };
                if let Some(c) = next {
                    *lock(&c.taken) = Instant::now();
                    room.now = Some((c.clone(), bytes));
                    return Ok((c, 0));
                }
                room
            };
            widening = None;
            if waited.is_none() {
                self.counts.waits.fetch_add(1, Relaxed);
                drop(room);
                // Look once more: from here on whoever gives rows back says so.
                waited = Some(self.starves());
                continue;
            }
            drop(self.freed.wait_timeout(room, ROOM_LOOK).unwrap_or_else(|e| e.into_inner()));
        }
    }

    /// Somebody waits for room for rows. What is held for a later frame has such room: until what this gives back goes, nothing is held.
    fn starves(&self) -> Starved<'_> {
        self.starved.fetch_add(1, Relaxed);
        if self.options.held_most.is_some() {
            // SAFETY: our event.
            let _ = unsafe { SetEvent(self.woken[0].0) };
        }
        Starved(&self.starved)
    }

    /// Whether the card, or the worker, has something of ours to do.
    fn busy(&self) -> bool {
        if self.options.opt2 {
            // Never wait for a list that is being sent with the jobs locked: a frame that begins wants those. While one is sent there is work.
            if !lock(&self.pending).jobs.is_empty() {
                return true;
            }
            let sent = match self.sent.try_lock() {
                Ok(sent) => *sent,
                Err(TryLockError::Poisoned(e)) => *e.into_inner(),
                Err(TryLockError::WouldBlock) => return true,
            };
            // SAFETY: a plain query.
            return unsafe { self.fence.GetCompletedValue() } < sent;
        }
        // SAFETY: a plain query.
        !lock(&self.pending).jobs.is_empty() || unsafe { self.fence.GetCompletedValue() } < *lock(&self.sent)
    }

    /// Lays pieces (level, slice) of a read out for `to`. Also which of them could be.
    pub(super) fn lay(&self, to: &Tex, read: &Read<'_>, pieces: &[(u32, u32)]) -> Option<(Upload, Vec<(u32, u32)>)> {
        if self.gdeflate.get().is_some() && let Some(supply) = gdeflate::offered() {
            return self.lay_stored(to, read, pieces, supply);
        }
        let mut bytes = 0u64;
        let rows: Vec<(u64, Rows)> = pieces
            .iter()
            .map(|&(level, _)| {
                let r = Rows::of(read.image, level - read.shift, PITCH);
                let at = bytes.next_multiple_of(PLACEMENT);
                bytes = at + r.bytes();
                (at, r)
            })
            .collect();
        let (chunk, at) = self.room(bytes, true).map_err(|why| self.failed(&why)).ok()?;
        // SAFETY: a stretch of a mapped buffer that is this call's alone.
        let memory = unsafe { std::slice::from_raw_parts_mut((chunk.cpu + at as usize) as *mut u8, bytes as usize) };
        let laid = read.lay(pieces, &rows, memory);
        let (mut parts, mut done) = (Vec::with_capacity(pieces.len()), Vec::with_capacity(pieces.len()));
        for ((&(level, slice), (from, r)), ok) in pieces.iter().zip(&rows).zip(laid) {
            if ok && let Some(part) = to.part(level, slice) {
                parts.push((part, r.footprint(to.desc.Format, at + from)));
                done.push((level, slice));
            }
        }
        Some((Upload { chunk, parts, bytes }, done))
    }

    /// The same for pieces that DirectStorage brings: there are no rows, but the bytes count for the budgets as if there were.
    fn lay_stored(&self, to: &Tex, read: &Read<'_>, pieces: &[(u32, u32)], mut supply: Supply) -> Option<(Upload, Vec<(u32, u32)>)> {
        let parts: Option<Vec<_>> = pieces.iter().map(|&(level, slice)| Some((level, to.part(level, slice)?, Rows::of(read.image, level - read.shift, PITCH)))).collect();
        let bytes = supply.takes(parts?.into_iter())?;
        // (A copy of nothing names a buffer all the same.)
        let (chunk, _) = self.room(1, false).map_err(|why| self.failed(&why)).ok()?;
        *lock(&to.stored) = Some(supply);
        gdeflate::taken();
        Some((Upload { chunk, parts: Vec::new(), bytes }, pieces.to_vec()))
    }

    /// Rows of nothing, for pieces whose bytes never came.
    pub(super) fn blank(&self, to: &Tex, layout: &Layout, pieces: &[(u32, u32)]) -> Option<Upload> {
        let most = pieces.iter().map(|&(level, _)| Rows::of(layout, level, PITCH).bytes()).max()?;
        let (chunk, at) = self.room(most, false).map_err(|why| self.failed(&why)).ok()?;
        // SAFETY: as in `lay`.
        unsafe { std::ptr::write_bytes((chunk.cpu + at as usize) as *mut u8, 0, most as usize) };
        let part = |&(level, slice): &(u32, u32)| Some((to.part(level, slice)?, Rows::of(layout, level, PITCH).footprint(to.desc.Format, at)));
        Some(Upload { chunk, parts: pieces.iter().filter_map(part).collect(), bytes: most })
    }

    /// The parts of two textures of one file that hold the same level of the same slice.
    pub(super) fn common(old: &Tex, new: &Tex, level: u32, slice: u32) -> Option<(u32, u32)> {
        (level >= old.held).then(|| Some((old.part(level, slice)?, new.part(level, slice)?))).flatten()
    }

    /// Asks for a texture to be filled. Those of one handle are done in the order they were asked for.
    pub(super) fn send(&self, job: Job) {
        let mut pending = lock(&self.pending);
        pending.jobs.push_back(job);
        if self.options.queue && std::mem::replace(&mut pending.notified, true) {
            return;
        }
        drop(pending);
        // SAFETY: our event.
        let _ = unsafe { SetEvent(self.woken[0].0) };
    }

    fn in_world(&self) -> bool {
        #[cfg(test)]
        if let Some(in_world) = self.options.in_world_override {
            return in_world;
        }
        super::frames::world_drawn()
    }

    fn new_budget(&self) -> Option<Duration> {
        let base = self.options.new_budget.filter(|_| self.in_world())?;
        #[cfg(test)]
        if self.options.in_world_override.is_some() {
            return Some(base);
        }
        Some(adaptive_base(base, super::frames::last()))
    }

    /// When in-world and pending uploads overflow [`OVERFLOW_PENDING`] or VRAM is short,
    /// clamp `texture_distance` back to `1.0` without dropping queued jobs (dropping a
    /// finer promotion leaves the engine believing the level is resident).
    fn clamp_on_overflow(&self) {
        if !self.in_world() {
            return;
        }
        let short = card::short() || self.short.load(Relaxed);
        if short || lock(&self.pending).jobs.len() > OVERFLOW_PENDING {
            crate::engine::texture_distance::clamp_to_game();
        }
    }

    fn now(&self) -> Instant {
        #[cfg(test)]
        if let Some(clock) = &self.options.clock {
            return *lock(clock);
        }
        Instant::now()
    }

    /// Brings `pace` up to date: whether budgets count, the frame, the new-texture budget, and whose jobs somebody waits for. Gives back the time.
    fn look(&self, pace: &mut Pace, jobs: &VecDeque<Job>) -> Instant {
        let now = self.now();
        if jobs.is_empty() {
            pace.held = None;
        }
        if let Some(most) = self.options.held_most
            && pace.relieve(now, most, self.starved.load(Relaxed) > 0)
            && pace.new_budget.is_some()
        {
            self.counts.relieved.fetch_add(1, Relaxed);
        }
        pace.turn(self.frames.load(Relaxed), now);
        pace.new_budget = self.new_budget();
        pace.budgets = self.options.budgets;
        pace.hurried.clone_from(&lock(&self.hurried));
        pace.smooth = self.options.turn_smooth && pace.new_budget.is_some();
        // (`LARP_PC_TURN_SMOOTH=0` has no `held_most`, and stays as RC2 was.)
        pace.clocked = !self.options.turn_smooth && self.options.held_most.is_some() && pace.new_budget.is_some();
        if !pace.hurried.is_empty() {
            // A waiter for a cache hit or a kept-levels copy also waits for its producer, possibly on another handle.
            let mut wanted = HashSet::default();
            for j in jobs.iter().rev() {
                if !j.cache_hit() && wanted.contains(&Arc::as_ptr(&j.into)) && !pace.hurried.contains(&j.handle) {
                    pace.hurried.push(j.handle);
                }
                if pace.hurried.contains(&j.handle) {
                    if j.cache_hit() {
                        wanted.insert(Arc::as_ptr(&j.into));
                    }
                    if let Some((old, _)) = &j.kept {
                        wanted.insert(Arc::as_ptr(old));
                    }
                }
            }
        }
        now
    }

    /// Jobs for a list that goes before the next one: textures nobody sees yet, and what somebody waits for. In one list with finer levels asked for
    /// earlier they would be shown only when the card has made room for all of those and copied them. None: nothing is gained by it.
    ///
    /// Every handle's jobs stay in their order, and a hit behind the job that fills its texture. (A finer level's older texture was filled for the
    /// same handle.) Whoever calls this lets [`Card::next`] have its turn in between, so finer levels wait for one such list at the most.
    fn ahead(&self, pace: &mut Pace) -> Vec<Job> {
        if !(self.options.opt2 && self.options.queue && self.options.skip_empty) {
            return Vec::new();
        }
        let mut pending = lock(&self.pending);
        let jobs = &mut pending.jobs;
        // (Mostly there is no such thing.)
        if jobs.len() < 2 {
            return Vec::new();
        }
        self.look(pace, jobs);
        // next() sends waited-for handles on their own. Don't scan a paced backlog twice.
        if (pace.smooth || pace.clocked) && (pace.mip_due || pace.new_full() || !pace.hurried.is_empty()) {
            return Vec::new();
        }
        let mut finer = 0;
        let mut total = 0;
        if !jobs.iter().filter(|j| j.kept.is_some()).any(|j| {
            finer += 1;
            total += j.bytes();
            total >= AHEAD || (pace.smooth && finer >= UPLOADS_PER_LIST)
        }) {
            return Vec::new();
        }
        let (mut waiting, mut unfilled) = (HashSet::default(), HashSet::default());
        let (mut bytes, mut before, mut gains, mut new_picked) = (0, 0, false, 0usize);
        let mut before_count = 0;
        let mut goes = Vec::with_capacity(jobs.len());
        let urgent = !pace.hurried.is_empty() && jobs.iter().any(|j| pace.hurried.contains(&j.handle));
        let at_once = pace.budgets.at_once;
        let list_most = unscaled(at_once, AT_ONCE, super::pressure::list_budget(at_once));
        for j in &*jobs {
            if bytes >= list_most {
                break;
            }
            let hit = j.cache_hit();
            let hurried = pace.hurried.contains(&j.handle);
            let new_blocked = j.kept.is_none()
                && !hit
                && !hurried
                && (pace.new_full() || (pace.new_budget.is_some() && new_picked >= pace.room()));
            let go = (if urgent { hurried } else { j.kept.is_none() || hurried })
                && !new_blocked
                && !waiting.contains(&j.handle)
                && !(hit && unfilled.contains(&Arc::as_ptr(&j.into)));
            if go {
                bytes += j.bytes();
                gains |= !hit && (before >= AHEAD || (pace.smooth && before_count >= UPLOADS_PER_LIST));
                if j.kept.is_none() && !hit && !hurried {
                    new_picked += 1;
                }
            } else {
                before += j.bytes();
                before_count += usize::from(!hit);
                waiting.insert(j.handle);
                if !hit {
                    unfilled.insert(Arc::as_ptr(&j.into));
                }
            }
            goes.push(go);
            if pace.smooth && new_picked >= pace.room() {
                break;
            }
        }
        if !gains {
            return Vec::new();
        }
        let mut list = Vec::new();
        let mut left = 0;
        for go in goes {
            let Some(j) = jobs.pop_front() else {
                tracing::warn!("PC renderer: fewer jobs for files' textures than were looked at");
                break;
            };
            if go {
                pace.spent += if j.kept.is_some() { j.bytes() } else { 0 };
                list.push(j);
            } else {
                left += 1;
                jobs.push_back(j);
            }
        }
        jobs.rotate_right(left);
        // If this list uses the rest of the frame, the next wake still owes the
        // older mip changes their turn before another first-view list.
        pace.mip_due = pace.smooth || pace.clocked;
        self.counts.ahead.fetch_add(1, Relaxed);
        list
    }

    /// Jobs for one list, those `pace` lets go.
    fn next(&self, pace: &mut Pace) -> Vec<Job> {
        let mut pending = lock(&self.pending);
        pending.notified = false;
        let jobs = &mut pending.jobs;
        if jobs.is_empty() {
            pace.held = None;
            return Vec::new();
        }
        let now = self.look(pace, jobs);
        let list_most = super::pressure::list_budget(pace.budgets.at_once);
        let mut batch = Batch::default();
        let mut deferred = HashSet::default();
        // Drain hurried (actually awaited) handles and their producers ahead of speculative jobs.
        batch.urgent = !pace.hurried.is_empty() && jobs.iter().any(|j| pace.hurried.contains(&j.handle));
        if pace.smooth && pace.new_full() && !batch.urgent && !jobs.iter().any(Job::cache_hit) {
            pace.held.get_or_insert(now);
            return Vec::new();
        }
        let stop_after = if pace.smooth && !batch.urgent && !pace.new_full() { pace.room() } else { usize::MAX };
        let pick = |j: &Job| {
            // Without empty-list skipping a hit calls there() itself. Make it wait
            // for the producer's list, including when the clock cuts that list short.
            if (pace.smooth || pace.clocked) && !self.options.skip_empty && !j.cache_hit() {
                deferred.insert(Arc::as_ptr(&j.into));
            }
            // A paced upgrade may already be in the store. Do not publish its hit (or later jobs of that handle) ahead of it.
            if j.cache_hit() && deferred.contains(&Arc::as_ptr(&j.into)) {
                batch.waiting.insert(j.handle);
                return false;
            }
            let goes = batch.pick_job(pace, j.handle, j.kept.is_some(), j.cache_hit(), j.bytes());
            if self.options.skip_empty && !goes && !j.cache_hit() && batch.bytes < list_most {
                deferred.insert(Arc::as_ptr(&j.into));
            }
            goes
        };
        if self.options.queue {
            // Rotate the jobs left for later in place, preserving their order and the queue's allocation.
            let mut pick = pick;
            let mut go = Vec::new();
            let (mut bytes, mut waiting) = (0, 0);
            let mut uploads = 0;
            let mut ended = false;
            for _ in 0..jobs.len() {
                if self.options.opt2 && bytes >= list_most {
                    // The list is full: nothing behind goes. Those left for later get their place in front of it again.
                    jobs.rotate_right(waiting);
                    ended = true;
                    break;
                }
                let Some(j) = jobs.pop_front() else {
                    tracing::warn!("PC renderer: fewer jobs for files' textures than were counted");
                    break;
                };
                if pick(&j) {
                    bytes += j.bytes();
                    uploads += usize::from(!j.cache_hit());
                    go.push(j);
                    if uploads == stop_after {
                        jobs.rotate_right(waiting);
                        ended = true;
                        break;
                    }
                } else {
                    waiting += 1;
                    jobs.push_back(j);
                }
            }
            pace.holds(now, batch.held, batch.left || ended);
            return go;
        }
        let goes: Vec<_> = jobs.iter().map(pick).collect();
        pace.holds(now, batch.held, batch.left);
        let (go, wait): (Vec<_>, Vec<_>) = jobs.drain(..).zip(goes).partition(|(_, goes)| *goes);
        jobs.extend(wait.into_iter().map(|(j, _)| j));
        go.into_iter().map(|(j, _)| j).collect()
    }

    /// A frame begins: it has bytes for finer levels again, and whatever waits for them goes.
    pub(super) fn begins(&self) {
        if THREAD_KIND.get() == OTHER_THREAD {
            THREAD_KIND.set(FRAME_THREAD);
        }
        self.frames.fetch_add(1, Relaxed);
        if self.moves_wait.swap(false, Relaxed) || wake_for_frame(&self.pending, self.options.stutter_guard) {
            // SAFETY: our event.
            let _ = unsafe { SetEvent(self.woken[0].0) };
        }
    }

    /// One nonblocking look for small jobs that arrived while recording upgrades. Never extend a first view or a
    /// hurried list. Take only a prefix, through at most the first new view, without starting another frame's budget.
    fn top_up(&self, pace: &mut Pace, jobs: &mut Vec<Job>) {
        if !pace.hurried.is_empty() || ((pace.smooth || pace.clocked) && pace.new_full()) || jobs.iter().any(|j| j.kept.is_none()) {
            return;
        }
        let Ok(mut pending) = self.pending.try_lock() else { return };
        if pending.jobs.is_empty() || self.frames.load(Relaxed) != pace.frame || self.left.load(Relaxed) <= self.check_at.load(Relaxed) {
            return;
        }
        let Ok(hurried) = self.hurried.try_lock() else { return };
        if !hurried.is_empty() {
            return;
        }
        let Budgets { at_once, finer: finer_bytes } = self.options.budgets;
        let list_most = unscaled(at_once, AT_ONCE, super::pressure::list_budget(at_once));
        let finer_most = unscaled(finer_bytes, FINER_A_FRAME, super::pressure::finer_budget(finer_bytes));
        let mut room = list_most.saturating_sub(jobs.iter().map(Job::bytes).sum()).min(1 << 20);
        let was = jobs.len();
        let limit = if self.options.stutter_guard { UPLOADS_PER_LIST } else { usize::MAX };
        let extra = if pace.smooth { pace.room().min(8) } else { 8 };
        while room > 0 && jobs.len() - was < extra && jobs.len() < limit {
            let fits = |next: &mut Job| {
                if self.options.apart && !eh_repairs::follows(jobs.iter().map(Job::copies), next.copies()) {
                    return false;
                }
                let bytes = next.bytes();
                let hit = next.cache_hit();
                let finer = next.kept.is_some();
                let new_ok = (finer && !pace.clocked) || hit || !pace.new_full();
                bytes <= room && new_ok && (!finer || bytes == 0 || pace.spent + bytes <= finer_most)
            };
            let Some(next) = pending.jobs.pop_front_if(fits) else { break };
            let bytes = next.bytes();
            let finer = next.kept.is_some();
            room -= bytes;
            pace.spent += if finer { bytes } else { 0 };
            jobs.push(next);
            if !finer {
                break;
            }
        }
        if jobs.len() != was {
            self.counts.batched.fetch_add((jobs.len() - was) as u64, Relaxed);
        }
    }

    /// Somebody waits for what a handle is to show: until what this gives back goes, nothing of the handle's is held for a later frame, which may begin
    /// only once the wait is over.
    pub(super) fn hurry(&self, handle: u64) -> Hurry<'_> {
        lock(&self.hurried).push(handle);
        // SAFETY: our event.
        let _ = unsafe { SetEvent(self.woken[0].0) };
        Hurry(self, handle)
    }

    /// Sends a closed list, and says which value the fence has when it is done.
    fn execute(&self, list: &ID3D12GraphicsCommandList7) -> Result<u64, RecordError> {
        let list: ID3D12CommandList = list.cast().map_err(err("a list")).map_err(RecordError::Before)?;
        let mut sent = lock(&self.sent);
        if let Some(loader) = self.gdeflate.get() && let Some((fence, value)) = loader.close() {
            // The list, and with it the signal that says it is done, comes after what DirectStorage was asked for up to here. (If the queue will not
            // wait, this thread does: it is the worker's, and no frame's.)
            // SAFETY: a live fence, which passes this value whether the requests fail or not.
            if fence.is_none_or(|fence| unsafe { self.queue.Wait(fence, value) }.is_err()) {
                loader.wait(value);
            }
        }
        // SAFETY: a closed list of our own; whoever sends it keeps what it names until the fence has come so far.
        unsafe {
            self.queue.ExecuteCommandLists(&[Some(list)]);
            self.queue.Signal(&self.fence, *sent + 1).map_err(err("the files' signal")).map_err(RecordError::Signal)?;
        }
        *sent += 1;
        self.counts.lists.fetch_add(1, Relaxed);
        Ok(*sent)
    }

    fn list(&self) -> Result<(ID3D12CommandAllocator, ID3D12GraphicsCommandList7), String> {
        // SAFETY: plain creations.
        unsafe {
            let a: ID3D12CommandAllocator = self.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COPY).map_err(err("the files' allocator"))?;
            let l: ID3D12GraphicsCommandList7 = self.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COPY, &a, None).map_err(err("the files' list"))?;
            Ok((a, l))
        }
    }

    /// The rows of a level (the file's) as the card has them, slice after slice without gaps. Waits for the card.
    pub(super) fn read(&self, from: &Tex, layout: &Layout, level: u32) -> Option<Vec<u8>> {
        let read = || -> Result<Vec<u8>, String> {
            let made = from.there().ok_or("no texture")?;
            let texture = &made.resource;
            let r = Rows::of(layout, level, PITCH);
            let step = r.bytes().next_multiple_of(PLACEMENT);
            let slices = tiles::slices(layout);
            let props = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
            let desc = buffer_desc(step * u64::from(slices), D3D12_RESOURCE_FLAG_NONE);
            let mut to: Option<ID3D12Resource> = None;
            // SAFETY: a buffer with room for every slice's rows, read when the list that fills it has run.
            unsafe {
                self.device.CreateCommittedResource(&props, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut to).map_err(err("a buffer to read"))?;
                let to = to.ok_or("no buffer to read")?;
                let (_allocator, list) = self.list()?;
                for slice in 0..slices {
                    let part = from.part(level, slice).ok_or("a level it does not have")?;
                    let rows = r.footprint(from.desc.Format, step * u64::from(slice));
                    list.CopyTextureRegion(&of_rows(&to, rows), 0, 0, 0, &of_part(texture, part), None);
                }
                list.Close().map_err(err("a list that reads"))?;
                let value = self.execute(&list).map_err(RecordError::why)?;
                self.fence.SetEventOnCompletion(value, HANDLE::default()).map_err(err("the wait for a read"))?;
                let mut p = std::ptr::null_mut();
                to.Map(0, None, Some(&mut p)).map_err(err("the mapping of a read"))?;
                let mut all = Vec::with_capacity((u64::from(r.row) * u64::from(r.rows * r.depth * slices)) as usize);
                for slice in 0..slices as usize {
                    for row in 0..(r.rows * r.depth) as usize {
                        all.extend_from_slice(std::slice::from_raw_parts(p.cast::<u8>().add(slice * step as usize + row * r.pitch as usize), r.row as usize));
                    }
                }
                self.counts.read_back.fetch_add(1, Relaxed);
                Ok(all)
            }
        };
        read().map_err(|why| self.failed(&format!("read back: {why}"))).ok()
    }

    pub(super) fn line(&self) -> String {
        let c = &self.counts;
        let n = |v: &AtomicU64| v.load(Relaxed);
        let experiment = if self.options.heap_trace || self.heap_size(1) != HEAP[1] {
            format!(", {} MiB nominal", self.heap_size(1) >> 20)
        } else {
            String::new()
        };
        let (all, free, beside) = self.usage();
        let (heaps, small) = {
            let h = lock(&self.heaps);
            (h.all[1].iter().flatten().count(), h.all[0].iter().flatten().count())
        };
        let room = lock(&self.room).all.len();
        let gdeflate = self.gdeflate.get().map_or_else(String::new, |l| format!("; {}, {} MiB of larger ones kept", l.line(), n(&self.ringed) >> 20));
        format!(
            "{} textures there with {} MiB in {heaps} heaps and {small} small ones ({} MiB, {} free{experiment}); {} made in {:.0} ms ({} failed); {} lists copied {} MiB in {} parts and {} \
             from older textures; {room} buffers for rows, {} waits for room; {} read back; {} moved with {} MiB, {} heaps emptied so, {} not; {} MiB of heaps beside the card, {} MiB moved out by Windows; \
             VRAM {:?}, {} burst checks, {} empty lists avoided, {} extra jobs batched, {} allocation queries reused, {} lists ahead of finer levels, \
             {} heaps made again after compaction, {} times too much waited for a later frame, {} small textures taken over from others and {} MiB kept for more; \
             CreateHeap {}; CreatePlacedResource2 {}; {} heaps made ahead{gdeflate}",
            n(&c.alive),
            n(&c.alive_bytes) >> 20,
            all >> 20,
            free >> 20,
            n(&c.made),
            n(&c.making) as f64 / 1000.0,
            c.failed.load(Relaxed),
            n(&c.lists),
            n(&c.uploaded) >> 20,
            n(&c.parts),
            n(&c.parts_kept),
            n(&c.waits),
            n(&c.read_back),
            n(&c.moved),
            n(&c.moved_bytes) >> 20,
            n(&c.emptied),
            n(&c.stubborn),
            beside >> 20,
            super::strayed::bytes() >> 20,
            limit::pressure(),
            n(&c.bursts),
            n(&c.skipped_lists),
            n(&c.batched),
            n(&self.sizes.hits),
            n(&c.ahead),
            n(&c.rebounds),
            n(&c.relieved),
            n(&c.again),
            n(&self.spared) >> 20,
            c.heap_creations.line(),
            c.placed_creations.line(),
            n(&c.heaps_ahead),
        )
    }
}

fn of_part(texture: &ID3D12Resource, part: u32) -> D3D12_TEXTURE_COPY_LOCATION {
    location(texture, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: part })
}
fn of_rows(buffer: &ID3D12Resource, rows: D3D12_PLACED_SUBRESOURCE_FOOTPRINT) -> D3D12_TEXTURE_COPY_LOCATION {
    location(buffer, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: rows })
}
fn location(resource: &ID3D12Resource, kind: D3D12_TEXTURE_COPY_TYPE, what: D3D12_TEXTURE_COPY_LOCATION_0) -> D3D12_TEXTURE_COPY_LOCATION {
    // SAFETY: the interface's own pointer, borrowed for a call during which the caller's lives.
    let borrowed = unsafe { std::mem::transmute::<usize, ManuallyDrop<Option<ID3D12Resource>>>(resource.as_raw() as usize) };
    D3D12_TEXTURE_COPY_LOCATION { pResource: borrowed, Type: kind, Anonymous: what }
}

/// What the card is through with.
pub(super) enum Done {
    Filled(Job),
    /// No valid contents arrived. The handle must finish its wait all the same.
    Failed(Job),
    /// The texture lies elsewhere now: whoever shows it shows that.
    Moved(Arc<Tex>),
}

impl Done {
    fn finished(job: Job) -> Self {
        if job.into.upload_failed() { Self::Failed(job) } else { Self::Filled(job) }
    }
}

/// A list that could not be sent, or whose signal failed after it was sent. Only the former proves that its copies never ran.
#[derive(Debug)]
enum RecordError {
    Before(String),
    Signal(String),
}

impl RecordError {
    fn why(self) -> String {
        match self {
            Self::Before(why) | Self::Signal(why) => why,
        }
    }
}

/// A list on its way: the fence's value when it is done, what it does, what it was recorded with, and all it names.
struct Flight {
    value: u64,
    jobs: Vec<Job>,
    moves: Vec<(Arc<Tex>, Arc<Made>)>,
    recorded: Recorded,
    _held: Vec<Arc<Made>>,
}

type Recorded = (ID3D12CommandAllocator, ID3D12GraphicsCommandList7);

/// Record whole jobs only. A single allocation or copy sequence can overrun the clock,
/// but no further background upload may start in that frame.
fn fill(card: &Card, list: &ID3D12GraphicsCommandList7, jobs: &mut Vec<Job>, from: usize, held: &mut Vec<Arc<Made>>, pace: &mut Pace) -> bool {
    let c = &card.counts;
    let mut copied = false;
    let mut new_spent = Duration::ZERO;
    let mut new_made = 0usize;
    held.reserve(jobs.len() - from);
    let started = pace.smooth.then(Instant::now);
    let mut through = jobs.len();
    for (i, job) in jobs.iter().enumerate().skip(from) {
        // A hit in a mixed list has no GPU references to hold. Leave unallocated destinations on the normal path.
        if card.options.skip_empty && job.cache_hit() && job.into.allocated().is_some() {
            continue;
        }
        if let Some(started) = started && !job.cache_hit() {
            if !pace.hurried.contains(&job.handle)
                && ((pace.relief.is_none() && card.frames.load(Relaxed) != pace.frame) || (new_made > 0 && pace.full_after(started.elapsed(), new_made)))
            {
                through = i;
                break;
            }
            new_made += 1;
            if job.kept.is_some() {
                pace.mip_due = false;
            }
        }
        // By default only the time creations take counts, finer levels' too, and the clock is looked at before each.
        let is_new = !pace.smooth && (pace.clocked || job.kept.is_none()) && !job.cache_hit() && job.into.allocated().is_none();
        if pace.clocked {
            if is_new && new_made > 0 && !pace.hurried.contains(&job.handle) && pace.full_after(new_spent, new_made) {
                through = i;
                break;
            }
            if job.kept.is_some() {
                pace.mip_due = false;
            }
        }
        let began = is_new.then(Instant::now);
        let Some(into) = job.into.there() else {
            if let Some(began) = began {
                new_spent += began.elapsed();
                new_made += 1;
            }
            if !job.cache_hit() {
                job.into.fail_upload();
            }
            continue;
        };
        if let Some(began) = began {
            new_spent += began.elapsed();
            new_made += 1;
        }
        let kept = job.kept.as_ref().filter(|(_, parts)| !card.options.skip_empty || !parts.is_empty()).map(|(old, parts)| (old.there(), parts));
        if kept.as_ref().is_some_and(|(old, parts)| old.is_none() && !parts.is_empty()) {
            // A failed predecessor cannot supply the levels the new texture needs.
            job.into.fail_upload();
            continue;
        }
        // SAFETY: the list names textures and buffers the jobs and `held` hold, which are kept until it has run.
        unsafe {
            if let Some((Some(old), parts)) = kept {
                // (The older one may have been filled a moment ago: in this list only without `apart`.)
                if !card.options.apart {
                    let b = [D3D12_GLOBAL_BARRIER {
                        SyncBefore: D3D12_BARRIER_SYNC_COPY,
                        SyncAfter: D3D12_BARRIER_SYNC_COPY,
                        AccessBefore: D3D12_BARRIER_ACCESS_COPY_DEST,
                        AccessAfter: D3D12_BARRIER_ACCESS_COPY_SOURCE,
                    }];
                    list.Barrier(&[D3D12_BARRIER_GROUP {
                        Type: D3D12_BARRIER_TYPE_GLOBAL,
                        NumBarriers: 1,
                        Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: b.as_ptr() },
                    }]);
                }
                for &(from, to) in parts {
                    list.CopyTextureRegion(&of_part(&into.resource, to), 0, 0, 0, &of_part(&old.resource, from), None);
                }
                c.parts_kept.fetch_add(parts.len() as u64, Relaxed);
                copied |= !parts.is_empty();
                held.push(old);
            }
            for u in &job.uploads {
                for (part, rows) in &u.parts {
                    list.CopyTextureRegion(&of_part(&into.resource, *part), 0, 0, 0, &of_rows(&u.chunk.resource, *rows), None);
                }
                c.parts.fetch_add(u.parts.len() as u64, Relaxed);
                c.uploaded.fetch_add(u.bytes, Relaxed);
                copied |= !u.parts.is_empty();
            }
        }
        if let Some(loader) = card.gdeflate.get() && !job.cache_hit() {
            // (A list with nothing in it goes as well: it is what waits for them.)
            copied |= loader.send(&into.resource, &job.into.stored);
        }
        held.push(into);
    }
    if let Some(started) = started && new_made > 0 {
        new_spent = started.elapsed();
    }
    pace.record_new(new_spent, new_made);
    if through < jobs.len() {
        // Selection already charged the mip bytes. Put the unrecorded suffix ahead of
        // later arrivals before publishing (or failing) the prefix. No handle or cache
        // hit in that suffix could have passed a dependency during selection.
        let mut pending = lock(&card.pending);
        for job in jobs.drain(through..).rev() {
            if job.kept.is_some() {
                pace.spent = pace.spent.saturating_sub(job.bytes());
            }
            pending.jobs.push_front(job);
        }
    }
    copied
}

/// See [`Card::starves`].
struct Starved<'a>(&'a AtomicU32);

impl Drop for Starved<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Relaxed);
    }
}

/// See [`Card::hurry`].
pub(super) struct Hurry<'a>(&'a Card, u64);

impl Drop for Hurry<'_> {
    fn drop(&mut self) {
        let mut all = lock(&self.0.hurried);
        if let Some(at) = all.iter().position(|&h| h == self.1) {
            all.swap_remove(at);
        }
    }
}

/// How many of a frame's bytes for finer levels are spent ([`Budgets::finer`]), and how much time went into
/// brand-new streamed texture creation ([`NEW_A_FRAME_MS`]).
#[derive(Default)]
struct Pace {
    frame: u64,
    since: Option<Instant>,
    spent: u64,
    /// With turn smoothing, count all uploads and time creation through copy recording.
    /// With it off, only count new textures and the time in their allocation as in RC2.
    smooth: bool,
    /// The default: finer levels' creations count with the new ones', and the clock is looked at between the textures of a list.
    clocked: bool,
    /// Alternation of first views and mip changes survives a frame boundary.
    mip_due: bool,
    new_spent: Duration,
    new_made: usize,
    /// Per-frame creation budget for brand-new textures (`None` when disabled or while loading).
    new_budget: Option<Duration>,
    budgets: Budgets,
    /// Handles nothing is held of ([`Card::hurry`]).
    hurried: Vec<u64>,
    /// Since when there has always been something that waited because its frame had made enough.
    held: Option<Instant>,
    /// Something was held for too long, and this is when more came the last time than a frame may make. Until that is [`BURST_QUIET`] ago, frames may
    /// make [`RELIEF_TIMES`] as much.
    relief: Option<Instant>,
    /// When somebody last waited for room for rows. Until that is [`BURST_QUIET`] ago, frames may make as much as comes.
    lifted: Option<Instant>,
    /// Somebody waits for room for rows: finer levels may have as many bytes as they want, too ([`FINER_A_FRAME`]).
    starved: bool,
}

impl Pace {
    /// Everything may be spent again once another frame began, or none did for a while.
    fn turn(&mut self, frame: u64, now: Instant) {
        if self.frame != frame || self.since.is_none_or(|t| now.duration_since(t) >= FRAME_MOST) {
            (self.frame, self.since, self.spent) = (frame, Some(now), 0);
            (self.new_spent, self.new_made) = (Duration::ZERO, 0);
        }
    }

    /// Lets go of more of what has been held for `most`, and of what comes after it for as long as that is more than frames may make. While somebody is
    /// kept from laying rows out, and shortly after, all of it goes. It goes by time and not by frames: those may take so long because of what is held.
    /// Whether it begins now.
    fn relieve(&mut self, now: Instant, most: Duration, starved: bool) -> bool {
        let since = |t: Instant| now.saturating_duration_since(t);
        self.starved = starved;
        self.relief = self.relief.filter(|&t| since(t) < BURST_QUIET);
        self.lifted = if starved { Some(now) } else { self.lifted.filter(|&t| since(t) < BURST_QUIET) };
        let goes_on = self.relief.is_some();
        if starved || self.held.is_some_and(|t| since(t) >= most) || goes_on && self.over(Duration::ZERO, 0, false) {
            (self.relief, self.held) = (Some(now), None);
        }
        self.relief.is_some() && !goes_on
    }

    /// Of a look at the queue: whether something is `held` for a later frame, and whether anything that is paced is `left` in it.
    fn holds(&mut self, now: Instant, held: bool, left: bool) {
        if held {
            self.held.get_or_insert(now);
        } else if !left {
            self.held = None;
        }
    }

    fn new_full(&self) -> bool {
        self.full_after(Duration::ZERO, 0)
    }

    fn full_after(&self, elapsed: Duration, count: usize) -> bool {
        self.lifted.is_none() && self.over(elapsed, count, self.relief.is_some())
    }

    /// Whether so much is what a frame may make, or more. `relieved`: with the larger allowance for what has waited too long.
    fn over(&self, elapsed: Duration, count: usize, relieved: bool) -> bool {
        let made = self.new_made + count;
        (self.smooth && made >= Self::most_uploads(relieved))
            || self.new_budget.is_some_and(|limit| {
                let limit = if relieved { (limit * RELIEF_TIMES).max(RELIEF_AT_LEAST) } else { limit };
                made > 0 && self.new_spent + elapsed >= limit
            })
    }

    fn most_uploads(relieved: bool) -> usize {
        UPLOADS_A_FRAME * if relieved { RELIEF_TIMES as usize } else { 1 }
    }

    /// Number of ordinary uploads still admissible on one list in a paced frame.
    fn room(&self) -> usize {
        if self.smooth && self.lifted.is_none() {
            Self::most_uploads(self.relief.is_some()).saturating_sub(self.new_made).min(UPLOADS_PER_LIST)
        } else {
            UPLOADS_PER_LIST
        }
    }

    fn record_new(&mut self, elapsed: Duration, count: usize) {
        self.new_spent += elapsed;
        self.new_made += count;
    }

    #[cfg(test)]
    fn picks(&mut self, jobs: impl Iterator<Item = (u64, bool, u64)>) -> Vec<bool> {
        let mut batch = Batch::default();
        jobs.map(|(handle, finer, bytes)| batch.pick(self, handle, finer, bytes)).collect()
    }
}

/// How much of a frame's budget for moves is spent ([`MOVES_A_FRAME`]).
#[derive(Default)]
struct MovePace {
    frame: u64,
    since: Option<Instant>,
    count: usize,
    bytes: u64,
}

impl MovePace {
    /// What may move in this frame altogether, `count` and `bytes` included.
    fn budget(&mut self, frame: u64, now: Instant, short: bool) -> (usize, u64) {
        if self.frame != frame || self.since.is_none() {
            *self = MovePace { frame, since: Some(now), count: 0, bytes: 0 };
        } else if self.since.is_some_and(|t| now.saturating_duration_since(t) >= FRAME_MOST) {
            // No frames go by that could stutter: every list has the whole of the larger budget.
            (self.count, self.bytes) = (0, 0);
            return MOVES[usize::from(short)];
        }
        MOVES_A_FRAME[usize::from(short)]
    }
}

#[derive(Default)]
struct Batch {
    bytes: u64,
    new_picked: usize,
    urgent: bool,
    waiting: HashSet<u64>,
    /// Something waits because its frame has made enough.
    held: bool,
    /// Something that is paced waits, or was not looked at.
    left: bool,
}

impl Batch {
    /// A first view goes unless an earlier job for its handle waits or the in-world brand-new creation budget
    /// (`LARP_PC_FILE_NEW_MS`) is spent. Finer levels share [`Budgets::finer`]. Handles somebody waits for
    /// ([`Card::hurry`]) bypass both budgets immediately.
    #[cfg(test)]
    fn pick(&mut self, pace: &mut Pace, handle: u64, finer: bool, bytes: u64) -> bool {
        self.pick_job(pace, handle, finer, false, bytes)
    }

    fn pick_job(&mut self, pace: &mut Pace, handle: u64, finer: bool, hit: bool, bytes: u64) -> bool {
        let list_most = super::pressure::list_budget(pace.budgets.at_once);
        let finer_most = super::pressure::finer_budget(pace.budgets.finer);
        if self.bytes >= list_most || self.waiting.contains(&handle) {
            self.left = true;
            return false;
        }
        let hurried = pace.hurried.contains(&handle);
        if finer && bytes > 0 && pace.spent > 0 && pace.spent + bytes > finer_most && !hurried && !pace.starved {
            self.waiting.insert(handle);
            return false;
        }
        if self.urgent && !hurried {
            self.left = true;
            return false;
        }
        let paced = (!finer || pace.smooth || pace.clocked) && !hit && !hurried;
        if paced && (pace.new_full() || (pace.new_budget.is_some() && self.new_picked >= pace.room())) {
            self.held |= pace.new_full();
            self.left = true;
            self.waiting.insert(handle);
            return false;
        }
        if finer {
            pace.spent += bytes;
        }
        if paced {
            self.new_picked += 1;
        }
        self.bytes += bytes;
        true
    }
}

/// The thread that sends textures to the card and says when they are there.
#[derive(Default)]
pub(super) struct Worker {
    pace: Pace,
    move_pace: MovePace,
    flights: VecDeque<Flight>,
    idle: Vec<Recorded>,
    tidied: Option<Instant>,
    trimmed: Option<Instant>,
    last_upload: Option<Instant>,
    /// Textures that had other bytes until the files' fence came so far, because DirectStorage failed ([`Worker::proven`]).
    mended: Vec<(u64, Arc<Tex>)>,
    #[cfg(test)]
    fail_recording: Option<bool>,
}

impl Worker {
    fn defer(&self, card: &Card, pressure: Pressure) -> bool {
        defer_compaction(pressure, super::dlss_inputs::vram_trim(), self.last_upload.map(|at| at.elapsed()), || !lock(&card.pending).jobs.is_empty())
    }

    #[cfg(test)]
    pub(super) fn turn(&mut self, card: &Card, done: &mut dyn FnMut(Done)) {
        self.serve(card, done, || {});
    }

    #[cfg(test)]
    pub(super) fn fail_recording(&mut self, after_copies: bool) {
        self.fail_recording = Some(after_copies);
    }

    /// Sends what is to be sent, and gives `done` every job the card is through with, in their order.
    pub(super) fn serve(&mut self, card: &Card, done: &mut dyn FnMut(Done), trim: impl Fn()) {
        // A continuous first burst can run for longer than TIDY before reaching the idle path.
        if card.options.trim && card.budget_bytes.load(Relaxed) != 0 {
            self.trimmed.get_or_insert_with(Instant::now);
        }
        card.clamp_on_overflow();
        let thread_was = THREAD_KIND.replace(WORKER_THREAD);
        let (mut ahead, mut uploading) = (true, false);
        loop {
            let mut jobs = if ahead { card.ahead(&mut self.pace) } else { Vec::new() };
            ahead = jobs.is_empty();
            if ahead {
                jobs = card.next(&mut self.pace);
            }
            if jobs.is_empty() {
                break;
            }
            // (What cannot be sent is over as well: its handle must not wait for it.)
            self.upload(card, jobs, done);
            uploading = true;
            let burst = card.left.load(Relaxed) <= card.check_at.load(Relaxed);
            if burst || self.trim_due(card) {
                // No sleep, wait or reordering. Land only completed copies, then make their old stretches available to the next list.
                // SAFETY: a plain query of this worker's copy fence.
                self.land(card, unsafe { card.fence.GetCompletedValue() }, done);
                if burst {
                    card.counts.bursts.fetch_add(1, Relaxed);
                }
                trim();
                self.trimmed = Some(Instant::now());
                Self::collect(card);
                if card.options.trim && limit::trims().heaps && limit::pressure() == Pressure::Tight {
                    Self::release_empty(card);
                }
            } else if card.options.stream && self.flights.len() >= 2 {
                // A busy producer can keep next() nonempty for many lists. Publish completed views and
                // recycle their upload buffers and allocators before recording more. Never wait for a list here.
                // SAFETY: a plain query of this worker's copy fence.
                self.land(card, unsafe { card.fence.GetCompletedValue() }, done);
            }
        }
        if uploading {
            card.grow_ahead();
        }
        if self.flights.len() < 2 {
            self.moves(card);
        }
        // SAFETY: a plain query. (A card that is gone says it is through with everything.)
        let reached = unsafe { card.fence.GetCompletedValue() };
        self.land(card, reached, done);
        Self::collect(card);
        if self.tidied.is_none_or(|t| t.elapsed() >= TIDY) {
            self.tidied = Some(Instant::now());
            if card.options.trim && self.trimmed.is_some_and(|t| t.elapsed() < Duration::from_millis(32)) && !self.trim_due(card) {
                self.tidy(card);
            } else if limit::trims().heaps && limit::pressure() != Pressure::Normal {
                // The last cache reference may have gone in trim(). Return those bytes before choosing heaps to compact.
                trim();
                self.trimmed = Some(Instant::now());
                Self::collect(card);
                self.tidy(card);
            } else {
                self.tidy(card);
                trim();
                self.trimmed = Some(Instant::now());
            }
        } else if self.trim_due(card) {
            trim();
            self.trimmed = Some(Instant::now());
            Self::collect(card);
            if limit::trims().heaps && limit::pressure() == Pressure::Tight {
                Self::release_empty(card);
            }
        }
        THREAD_KIND.set(thread_was);
    }

    /// Reuse the existing trim policy and LRU. Extra checks must not start more compactions or evict active textures.
    fn interval(card: &Card) -> Option<Duration> {
        if !card.options.trim || !limit::trims().cache {
            return None;
        }
        let room = card.budget_bytes.load(Relaxed);
        let ordinary = trim_interval(limit::pressure(), room);
        if card::adaptive_trim() { adaptive_interval(ordinary, card.headroom.load(Relaxed), limit::tuned(room)) } else { ordinary }
    }

    fn trim_due(&self, card: &Card) -> bool {
        self.trimmed.is_some_and(|at| Self::interval(card).is_some_and(|interval| at.elapsed() >= interval))
    }

    fn upload(&mut self, card: &Card, jobs: Vec<Job>, done: &mut dyn FnMut(Done)) {
        let jobs = if card.options.apart { eh_repairs::gathered(jobs, Job::copies) } else { jobs };
        let full = |jobs: &[Job]| jobs.iter().enumerate().filter(|(_, j)| !j.cache_hit()).nth(UPLOADS_PER_LIST).map(|(i, _)| i);
        let boundary = |jobs: &[Job]| {
            let full = if card.options.stutter_guard && jobs.len() > UPLOADS_PER_LIST { full(jobs) } else { None };
            if !card.options.apart {
                return full;
            }
            eh_repairs::cut(jobs[..full.unwrap_or(jobs.len())].iter().map(Job::copies)).or(full)
        };
        let Some(mut take) = boundary(&jobs) else {
            self.upload_list(card, jobs, done, true);
            return;
        };
        // Split only after selection. Preserve the frame's byte charge and every dependency,
        // including a cache hit on a producer in an earlier list. Don't top up ahead of the tail.
        let mut remaining = jobs.into_iter();
        loop {
            let back = self.upload_list(card, remaining.by_ref().take(take).collect(), done, false);
            if back > 0 {
                // The frame's budget ended inside that list. What comes after it may need what went back: it goes back too, behind that.
                let mut pending = lock(&card.pending);
                for (i, job) in remaining.enumerate() {
                    if job.kept.is_some() {
                        self.pace.spent = self.pace.spent.saturating_sub(job.bytes());
                    }
                    let at = (back + i).min(pending.jobs.len());
                    pending.jobs.insert(at, job);
                }
                return;
            }
            // SAFETY: query only. Publish completed copies without waiting for the GPU.
            self.land(card, unsafe { card.fence.GetCompletedValue() }, done);
            if let Some(next) = boundary(remaining.as_slice()) {
                take = next;
                continue;
            }
            self.upload_list(card, remaining.collect(), done, false);
            return;
        }
    }

    /// Gives back how many of the jobs, its last ones, are in front of all that is pending again: the frame's budget ended before them.
    fn upload_list(&mut self, card: &Card, mut jobs: Vec<Job>, done: &mut dyn FnMut(Done), top_up: bool) -> usize {
        let mut back = 0;
        let mut held = Vec::new();
        let mut copied = false;
        let recorded = if card.options.skip_empty && jobs.iter().all(Job::cache_hit) {
            // Store::find can see the texture as soon as its original upload is queued.
            // It needs the earlier fence and the normal publication callback, but no list of its own.
            Ok(None)
        } else {
            self.record(card, |list, pace| {
                let first = jobs.len();
                copied = fill(card, list, &mut jobs, 0, &mut held, pace);
                back = first - jobs.len();
                if top_up && card.options.batch && copied && jobs.len() == first {
                    card.top_up(pace, &mut jobs);
                    if jobs.len() > first {
                        fill(card, list, &mut jobs, first, &mut held, pace);
                    }
                }
                copied
            })
        };
        match recorded {
            Ok(Some((value, recorded))) => {
                // With empty-list skipping disabled even a pure cache hit can submit a list.
                if copied && super::dlss_inputs::vram_trim() {
                    self.last_upload = Some(Instant::now());
                }
                self.flights.push_back(Flight { value, jobs, moves: Vec::new(), recorded, _held: held });
            }
            Ok(None) => {
                card.counts.skipped_lists.fetch_add(1, Relaxed);
                if let Some(previous) = self.flights.back_mut() {
                    previous.jobs.extend(jobs);
                } else {
                    jobs.into_iter().for_each(|j| done(Done::finished(j)));
                }
            }
            Err(why) => {
                // A signal may fail after ExecuteCommandLists. Keep that existing path separate from a
                // failure known to precede submission; do not infer that the submitted copies never ran.
                if matches!(&why, RecordError::Before(_)) {
                    for j in jobs.iter().filter(|j| !j.cache_hit()) {
                        j.into.fail_upload();
                    }
                }
                card.failed(&why.why());
                if let Some(loader) = card.gdeflate.get() {
                    // (No list waits for what this one asked DirectStorage for, and the textures may go now.)
                    loader.drain();
                }
                self.land(card, u64::MAX, done);
                if card.gdeflate.get().is_some() {
                    let sent = *lock(&card.sent) + 1;
                    jobs.iter().for_each(|j| self.proven(card, j, sent));
                }
                jobs.into_iter().for_each(|j| done(Done::finished(j)));
            }
        }
        back
    }

    fn collect(card: &Card) {
        let graves = std::mem::take(&mut *lock(&card.graves));
        let graves = card.sorted(graves);
        if card.options.opt2 {
            let mut graves = graves.into_iter();
            let mut places = Vec::with_capacity(graves.len().min(GIVEN));
            while graves.len() > 0 {
                // (The resource goes before its place does. No lock is kept while the driver lets go of it.)
                places.extend(graves.by_ref().take(GIVEN).map(|Grave { resource, place, .. }| {
                    drop(resource);
                    place
                }));
                let mut heaps = lock(&card.heaps);
                places.drain(..).for_each(|p| card.give_into(&mut heaps, p));
            }
            return;
        }
        for Grave { resource, place, .. } in graves {
            drop(resource);
            card.give(place);
        }
    }

    /// Whether the card has nothing to do for us.
    #[cfg(test)]
    pub(super) fn idle(&self, card: &Card) -> bool {
        self.flights.is_empty() && lock(&card.pending).jobs.is_empty() && lock(&card.moves).is_empty()
    }

    /// Sends some textures to other places.
    fn moves(&mut self, card: &Card) {
        let defer = self.defer(card, limit::pressure());
        let some = if card.options.pace { card.paced_moves(defer, &mut self.move_pace) } else { card.next_moves(defer) };
        if some.is_empty() {
            return;
        }
        let since = card.moving();
        // (Copies of whole textures nobody writes. What was in their places before is of no interest.)
        let mut prepared = Vec::with_capacity(some.len());
        for (t, kind) in some {
            if card.gdeflate.get().is_some() && lock(&t.stored).is_some() {
                // It could fail yet, and its copy would be as wrong as it is.
                continue;
            }
            let Some(old) = t.there() else { continue };
            let p = old.place;
            let only_free = kind == Move::OnlyFree;
            // A previous miss may have reopened the source. An old view may also refer to a texture that has moved on.
            if (only_free || (kind == Move::Fragment && super::dlss_inputs::vram_trim()))
                && !lock(&card.heaps).all[p.kind][p.heap].as_ref().is_some_and(|h| h.closing.is_some()) {
                continue;
            }
            // Check each recovery allocation, not just the batch's initial reading.
            let placement_since = if matches!(kind, Move::Recovery(_)) {
                let live = card.moving();
                if !kind.valid_for(live) {
                    continue;
                }
                live
            } else {
                since
            };
            // (Those left out above cost nothing.)
            self.move_pace.count += 1;
            self.move_pace.bytes += p.bytes;
            if let Some(new) = t.make(only_free, placement_since) {
                prepared.push((kind, old, t, new));
            } else if only_free && let Some(h) = &mut lock(&card.heaps).all[p.kind][p.heap] {
                // Do not deny incoming textures the source's holes for STUBBORN seconds when we know it cannot empty.
                h.closing = None;
                h.rests = Some(Instant::now());
                card.counts.stubborn.fetch_add(1, Relaxed);
            }
        }
        // A reading may have failed while making destinations. Admit only still-current recovery copies to
        // this list; discarded destinations were never submitted and return through the normal grave queue.
        // No memory-reading lock is held while recording or sending the list.
        let live = card.moving();
        let (held, moves): (Vec<_>, Vec<_>) = prepared.into_iter()
            .filter(|(kind, _, _, _)| kind.valid_for(live))
            .map(|(_, old, t, new)| (old, (t, new)))
            .unzip();
        if moves.is_empty() {
            return;
        }
        // SAFETY: two textures of one description each; both are held until the list has run.
        let copies = |list: &ID3D12GraphicsCommandList7, _: &mut Pace| {
            held.iter().zip(&moves).for_each(|(old, (_, new))| unsafe { list.CopyResource(&new.resource, &old.resource) });
            true
        };
        match self.record(card, copies) {
            Ok(Some((value, recorded))) => self.flights.push_back(Flight { value, jobs: Vec::new(), moves, recorded, _held: held }),
            // (Nothing was sent: the textures stay where they are.)
            Ok(None) => tracing::warn!("PC renderer: a list that moves files' textures was left out"),
            Err(why) => card.failed(&why.why()),
        }
    }

    /// Everything until the fence's value `reached` is done.
    fn land(&mut self, card: &Card, reached: u64, done: &mut dyn FnMut(Done)) {
        while let Some(f) = self.flights.pop_front_if(|f| f.value <= reached) {
            if reached == u64::MAX {
                // SAFETY: our fence; without an event the call returns when it has come so far.
                let _ = unsafe { card.fence.SetEventOnCompletion(f.value, HANDLE::default()) };
            }
            // A move list can only have jobs appended after submission. Publish the moves first.
            for (t, new) in f.moves {
                card.counts.moved.fetch_add(1, Relaxed);
                card.counts.moved_bytes.fetch_add(new.place.bytes, Relaxed);
                *lock(&t.made) = Stand::There(new);
                done(Done::Moved(t));
            }
            if card.gdeflate.get().is_some() {
                f.jobs.iter().for_each(|j| self.proven(card, j, f.value));
                self.mended.retain(|(until, _)| *until > f.value);
            }
            f.jobs.into_iter().for_each(|j| done(Done::finished(j)));
            self.idle.push(f.recorded);
            card.rows_freed();
        }
    }

    /// Before anybody hears that a texture is filled: whether what DirectStorage was to bring is there. If not, the processor unpacks it, and this
    /// thread waits for the copy. Whoever took levels from such a texture in a list up to then takes them again. `value`: the list's.
    fn proven(&mut self, card: &Card, job: &Job, value: u64) {
        let Some(loader) = card.gdeflate.get() else { return };
        let supply = if job.cache_hit() { None } else { lock(&job.into.stored).take() };
        let failed = supply.filter(|_| !job.into.upload_failed()).filter(|s| matches!(loader.settled(s), Came::Failed(_) | Came::Early));
        let stale = job.kept.as_ref().is_some_and(|(old, parts)| {
            !parts.is_empty() && self.mended.iter().any(|(until, t)| value <= *until && Arc::ptr_eq(t, old))
        });
        if failed.is_none() && !stale {
            return;
        }
        if let Err(why) = self.mend(card, job, failed.as_ref()) {
            card.failed(&format!("of the cache on the disk: {why}"));
            job.into.fail_upload();
        }
        let until = *lock(&card.sent);
        self.mended.push((until, job.into.clone()));
    }

    fn mend(&mut self, card: &Card, job: &Job, supply: Option<&Supply>) -> Result<(), String> {
        let into = job.into.there().ok_or("there is no texture")?;
        let old = match job.kept.as_ref().filter(|(_, parts)| !parts.is_empty()) {
            Some((old, parts)) => Some((old.there().ok_or("the one before it failed")?, parts)),
            None => None,
        };
        let mut all = Vec::new();
        if let (Some(loader), Some(supply)) = (card.gdeflate.get(), supply) {
            for (p, raw) in loader.unpacked(supply)? {
                let (chunk, at) = card.room(p.rows.bytes(), false)?;
                // SAFETY: a stretch of a mapped buffer that is this call's alone, and no shorter than the rows.
                unsafe { std::ptr::copy_nonoverlapping(raw.as_ptr(), (chunk.cpu + at as usize) as *mut u8, raw.len().min(p.rows.bytes() as usize)) };
                all.push((p.part, p.rows.footprint(job.into.desc.Format, at), chunk));
            }
        }
        // SAFETY: the textures and buffers are held until the list has run, which is waited for.
        let copies = |list: &ID3D12GraphicsCommandList7, _: &mut Pace| unsafe {
            if let Some((old, parts)) = &old {
                for &(from, to) in *parts {
                    list.CopyTextureRegion(&of_part(&into.resource, to), 0, 0, 0, &of_part(&old.resource, from), None);
                }
            }
            for (part, rows, chunk) in &all {
                list.CopyTextureRegion(&of_part(&into.resource, *part), 0, 0, 0, &of_rows(&chunk.resource, *rows), None);
            }
            true
        };
        let (value, recorded) = self.record(card, copies).map_err(RecordError::why)?.ok_or("nothing was sent")?;
        // SAFETY: our fence; without an event the call returns when it has come so far.
        unsafe { card.fence.SetEventOnCompletion(value, HANDLE::default()) }.map_err(err("the wait for it"))?;
        self.idle.push(recorded);
        Ok(())
    }

    fn record(&mut self, card: &Card, what: impl FnOnce(&ID3D12GraphicsCommandList7, &mut Pace) -> bool) -> Result<Option<(u64, Recorded)>, RecordError> {
        #[cfg(test)]
        let failure = self.fail_recording.take();
        #[cfg(test)]
        if failure == Some(false) {
            return Err(RecordError::Before("injected failure before recording".into()));
        }
        // SAFETY: a list of our own whose last run is over.
        unsafe {
            let (allocator, list) = match self.idle.pop() {
                Some((a, l)) => {
                    a.Reset().map_err(err("the files' allocator again")).map_err(RecordError::Before)?;
                    l.Reset(&a, None).map_err(err("the files' list again")).map_err(RecordError::Before)?;
                    (a, l)
                }
                None => card.list().map_err(RecordError::Before)?,
            };
            let copied = what(&list, &mut self.pace);
            #[cfg(test)]
            if failure == Some(true) {
                return Err(RecordError::Before("injected failure after recording, before submission".into()));
            }
            list.Close().map_err(err("the files' list")).map_err(RecordError::Before)?;
            if card.options.skip_empty && !copied {
                self.idle.push((allocator, list));
                return Ok(None);
            }
            Ok(Some((card.execute(&list)?, (allocator, list))))
        }
    }

    fn release_empty(card: &Card) {
        let mut gone = Vec::new();
        let short = card.short.load(Relaxed);
        let headroom = if super::dlss_inputs::vram_trim() { card.headroom.load(Relaxed) } else { 0 };
        let keep = heap_retention(limit::pressure(), headroom, limit::trims().heaps);
        let moving = card.moving().is_some();
        // (When memory is short they go here and not on the reaper's thread. The rest goes in the next turn, or is used again before.)
        let mut most = if card.options.pace && short && !card.urgent() { GONE_AT_ONCE } else { u64::MAX };
        let mut heaps = lock(&card.heaps);
        let Heaps { all, compacted, .. } = &mut *heaps;
        for (kind, list) in all.iter_mut().enumerate() {
            let mut spare = !moving && !card.urgent() && card.options.pace;
            let nominal = card.heap_size(kind);
            for h in list {
                if most == 0 {
                    break;
                }
                let Some(is) = h else { continue };
                if is.empty.is_none() {
                    continue;
                }
                let closed = is.closing.is_some();
                let mut one = spare && is.bytes == nominal;
                let had = one;
                if is.goes(short, keep, &mut one) {
                    if closed {
                        card.counts.emptied.fetch_add(1, Relaxed);
                        if !is.beside && is.bytes == nominal {
                            compacted[kind] = Some(Instant::now());
                        }
                    }
                    most = most.saturating_sub(is.bytes);
                    gone.extend(h.take());
                } else if had && !one {
                    spare = false;
                }
            }
        }
        drop(heaps);
        // The file worker can destroy overflow itself. Never delay a pressure
        // trim or the resource-before-place ordering in collect.
        if !short && !gone.is_empty() && let Some(reaper) = &card.reaper {
            let bytes = gone.iter().map(|h| h.bytes).sum();
            let _ = reaper.offer(gone, bytes);
        }
    }

    /// Gives back what nobody has used for a while.
    fn tidy(&self, card: &Card) {
        Self::release_empty(card);
        let pressure = limit::pressure();
        card.choose(limit::trims().compact && pressure == Pressure::Tight, self.defer(card, pressure));
        card.leave_closing();
        let chunks = {
            let mut room = lock(&card.room);
            if room.used.is_some_and(|u| u.elapsed() >= KEPT) {
                room.now = None;
            }
            // (Rows go into the first that is free, so it is the last ones that rest.)
            let mut spare = room.all.len().saturating_sub(CHUNKS_KEPT);
            let mut gone = Vec::new();
            for n in (0..room.all.len()).rev() {
                let c = &room.all[n];
                if spare > 0 && Arc::strong_count(c) == 1 && lock(&c.taken).elapsed() >= CHUNK_RESTS {
                    gone.push(room.all.remove(n));
                    spare -= 1;
                }
            }
            gone
        };
        // Only uniquely held chunks leave the pool. No upload can still
        // borrow their persistent mappings, even on a list awaiting a fence.
        if !chunks.is_empty() && let Some(reaper) = &card.reaper {
            let bytes = chunks.iter().map(|c| c.bytes).sum();
            let _ = reaper.offer(chunks, bytes);
        }
        card.flush_heap_trace(false);
    }

    /// Sleeps until there is something to do.
    pub(super) fn wait(&self, card: &Card) {
        if let Some(f) = self.flights.front() {
            // SAFETY: our fence and event.
            let _ = unsafe { card.fence.SetEventOnCompletion(f.value, card.woken[1].0) };
        }
        let mut nap = if card::adaptive_trim() { Self::interval(card).unwrap_or(NAP).min(NAP) } else { NAP };
        if let (Some(held), Some(most)) = (self.pace.held, card.options.held_most) {
            // (No frame may begin until what is held goes.)
            nap = nap.min(most.saturating_sub(card.now().saturating_duration_since(held)) + Duration::from_millis(1));
        }
        // SAFETY: our events.
        unsafe { WaitForMultipleObjects(&[card.woken[0].0, card.woken[1].0], false, nap.as_millis() as u32) };
    }
}

/// The upload failure fixtures use a software device, independent of the default adapter's texture-cast support.
#[cfg(test)]
pub(super) fn upload_test_gpu() -> Option<super::testgpu::Gpu> {
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_1;
    use windows::Win32::Graphics::Dxgi::IDXGIAdapter1;

    // SAFETY: plain device and queue creation on WARP, for small synthetic textures only.
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
        let adapter: IDXGIAdapter1 = factory.EnumWarpAdapter().ok()?;
        let description = adapter.GetDesc1().ok()?;
        assert_ne!(description.Flags & windows::Win32::Graphics::Dxgi::DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32, 0);
        println!("synthetic upload test adapter: WARP (vendor {:04x})", description.VendorId);
        let mut device: Option<ID3D12Device> = None;
        D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_1, &mut device).ok()?;
        let device = device?;
        let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
            ..Default::default()
        }).ok()?;
        Some(super::testgpu::Gpu { device, queue })
    }
}

#[cfg(test)]
#[path = "files_turn_tests.rs"]
mod turn_tests;

#[cfg(test)]
mod tests {
    use super::super::files_tiles::tests::{described, painted};
    use super::super::testgpu::Gpu;

    fn required_gpu() -> Option<Gpu> {
        let gpu = Gpu::get();
        if std::env::var("TEQUILA_REQUIRE_TEST_GPU").as_deref() == Ok("1") {
            assert!(gpu.is_some(), "a D3D12 test device was required");
        }
        gpu
    }
    use super::*;

    #[test]
    fn rc3_frame_wakes_without_waiting_for_upload_selection() {
        let pending = Mutex::<Pending>::default();
        let guard = Options::new().stutter_guard;
        assert!(!wake_for_frame(&pending, guard));
        std::thread::scope(|scope| {
            let mut selection = lock(&pending);
            selection.notified = true;
            let (ready, start) = std::sync::mpsc::sync_channel(0);
            let (send, receive) = std::sync::mpsc::channel();
            let queue = &pending;
            scope.spawn(move || {
                ready.send(()).unwrap();
                let start = Instant::now();
                send.send((wake_for_frame(queue, guard), start.elapsed())).unwrap();
            });
            start.recv().unwrap();
            // With rollback, simulate a 20 ms selection. With the guard the frame must
            // return before we unlock, regardless of scheduler timing.
            let timeout = if guard { Duration::from_secs(5) } else { Duration::from_millis(20) };
            let result = receive.recv_timeout(timeout);
            drop(selection);
            assert_eq!(result.is_ok(), guard);
            let (wake, elapsed) = result.unwrap_or_else(|_| receive.recv().unwrap());
            assert_eq!(wake, guard);
            println!("guard={guard}: frame wake decision took {elapsed:?}, returned before unlock: {guard}");
        });
        assert!(lock(&pending).notified);
        assert!(!wake_for_frame(&pending, guard));
    }

    #[test]
    fn reaper_only_receives_uploads_after_the_last_borrow() {
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).unwrap();
        let held = card.chunk(65536).unwrap();
        let seen = crate::render::reaper::tests::watch(&held.resource);
        *lock(&held.taken) = Instant::now() - CHUNK_RESTS;
        for _ in 0..CHUNKS_KEPT {
            lock(&card.room).all.push(card.chunk(65536).unwrap());
        }
        lock(&card.room).all.push(held.clone());
        Worker::default().tidy(&card);
        assert_eq!(lock(&card.room).all.len(), CHUNKS_KEPT + 1);
        assert!(seen.try_recv().is_err());
        drop(held);
        Worker::default().tidy(&card);
        assert_eq!(lock(&card.room).all.len(), CHUNKS_KEPT);
        let worker = card.reaper.as_ref().map(|r| r.thread().id());
        assert_eq!(worker.is_some(), Reaper::enabled());
        drop(card);
        assert_eq!(seen.try_recv().unwrap(), worker.unwrap_or_else(|| std::thread::current().id()));
        assert!(gpu.complaints().is_empty());
    }

    #[test]
    fn normal_heap_experiment_is_explicit_and_keeps_alignment() {
        assert_eq!([None, Some("32"), Some("8"), Some(""), Some("16 ")].map(normal_heap), [HEAP[1]; 5]);
        assert_eq!(normal_heap(Some("16")), EXPERIMENT_HEAP);

        let Some(gpu) = required_gpu() else { return };
        for nominal in [HEAP[1], EXPERIMENT_HEAP] {
            let card = Card::with(&gpu.device, Options { normal_heap: nominal, heap_trace: true, ..Options::new() }).unwrap();
            let take = |kind, bytes| card.take(kind, bytes, &Weak::new(), false, None).unwrap().unwrap().1;
            let small = take(0, STEP[0] + 1);
            let ordinary = take(1, (10 << 20) + 1);
            let oversized = take(1, 40 << 20);
            assert_eq!((small.bytes, ordinary.bytes, oversized.bytes), (2 * STEP[0], (10 << 20) + STEP[1], 40 << 20));
            assert_eq!(card.memory().0, HEAP[0] + nominal + (40 << 20));
            card.give(ordinary);
            {
                let h = lock(&card.heaps);
                let t = h.trace.as_ref().unwrap();
                assert_eq!(t.seen, 4);
                let events: Vec<_> = t.events.iter().map(|(_, e)| (e.place, e.heap_bytes)).collect();
                assert_eq!(events, [(small, HEAP[0]), (ordinary, nominal), (oversized, 40 << 20), (ordinary, nominal)]);
            }
            assert_eq!(gpu.complaints(), Vec::<String>::new());
        }
    }

    #[test]
    fn a_heap_of_either_size_that_comes_back_after_compaction_counts_as_a_rebound() {
        let Some(gpu) = required_gpu() else { return };
        for nominal in [HEAP[1], EXPERIMENT_HEAP] {
            let card = Card::with(&gpu.device, Options { normal_heap: nominal, pace: true, ..Options::new() }).unwrap();
            let take = |bytes| card.take(1, bytes, &Weak::new(), false, None).unwrap().unwrap().1;
            // One of a texture's own size says nothing of the ordinary ones.
            for (bytes, counts) in [(40 << 20, 0), (nominal / 4, 1)] {
                let p = take(bytes);
                lock(&card.heaps).all[1][p.heap].as_mut().unwrap().closing = Some(Instant::now());
                card.give(p);
                Worker::release_empty(&card);
                assert_eq!((card.memory().0, lock(&card.heaps).compacted[1].is_some()), (0, counts == 1), "{nominal}");
                take(bytes);
                assert_eq!(card.counts.rebounds.load(Relaxed), counts, "{nominal}");
                assert_eq!(lock(&card.heaps).rebound_age(1, Instant::now(), true) < CALM, counts == 1);
                lock(&card.heaps).all[1].clear();
            }
        }
    }

    #[test]
    fn a_live_worker_marks_the_captured_heap_prefix_once() {
        use tracing::{Event, Level, Metadata, Subscriber, span, subscriber};

        // Capture the worker's real event order without changing the process-wide subscriber.
        #[derive(Default)]
        struct Log(Arc<Mutex<Vec<String>>>);
        impl Subscriber for Log {
            fn register_callsite(&self, _: &'static Metadata<'static>) -> subscriber::Interest {
                subscriber::Interest::sometimes()
            }
            fn enabled(&self, m: &Metadata<'_>) -> bool { *m.level() == Level::INFO }
            fn new_span(&self, _: &span::Attributes<'_>) -> span::Id { span::Id::from_u64(1) }
            fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
            fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
            fn enter(&self, _: &span::Id) {}
            fn exit(&self, _: &span::Id) {}
            fn event(&self, e: &Event<'_>) {
                e.record(&mut |f: &tracing::field::Field, v: &dyn std::fmt::Debug| {
                    if f.name() == "message" {
                        let line = format!("{v:?}");
                        if line.starts_with("PC renderer: file heap") { lock(&self.0).push(line); }
                    }
                });
            }
        }

        let Some(gpu) = required_gpu() else { return };
        let card = Card::with(&gpu.device, Options { heap_trace: true, ..Options::new() }).unwrap();
        let place = card.take(0, STEP[0], &Weak::new(), false, None).unwrap().unwrap().1;
        let log = Log::default();
        let lines = log.0.clone();
        subscriber::with_default(log, || {
            let worker = Worker::default();
            worker.tidy(&card);
            worker.tidy(&card); // No new events: no repeated marker.
            card.give(place);
            worker.tidy(&card);
        });
        let lines = lock(&lines);
        assert_eq!(lines.len(), 4, "{lines:?}");
        assert!(lines[0].contains("seq=0 ") && lines[1].ends_with("snapshot: recorded=1 seen=1 truncated=false"));
        assert!(lines[2].contains("seq=1 ") && lines[3].ends_with("snapshot: recorded=2 seen=2 truncated=false"));
    }

    #[test]
    fn heap_trace_has_a_hard_limit_without_a_gpu() {
        let mut trace = HeapTrace::default();
        let event = HeapEvent { place: Place { kind: 1, heap: 0, at: 0, bytes: STEP[1] }, heap_bytes: HEAP[1], beside: false, action: HeapAction::Create, only_free: false, recovering: false };
        for _ in 0..HEAP_TRACE_LIMIT + 3 {
            trace.note(event);
        }
        assert_eq!((trace.events.len(), trace.seen), (HEAP_TRACE_LIMIT, HEAP_TRACE_LIMIT + 3));
        assert_eq!(trace.events.last().unwrap().0, HEAP_TRACE_LIMIT - 1);
    }

    #[test]
    fn heap_granularity_replay_has_both_wins_and_costs() {
        // A CPU model of Card::take (first heap, shortest hole), without the renderer's residency policy.
        fn replay(nominal: u64, requests: &[(u64, bool)]) -> (u64, u64, usize) {
            let mut heaps: Vec<(u64, Stretches)> = Vec::new();
            let mut returned = Vec::new();
            for &(size, transient) in requests {
                let mut placed = None;
                for (i, (_, heap)) in heaps.iter_mut().enumerate() {
                    if let Some(at) = heap.take(size) {
                        placed = Some((i, at));
                        break;
                    }
                }
                let (i, at) = placed.unwrap_or_else(|| {
                    let capacity = nominal.max(size);
                    let mut heap = Stretches::of(capacity);
                    let at = heap.take(size).unwrap();
                    heaps.push((capacity, heap));
                    (heaps.len() - 1, at)
                });
                if transient {
                    returned.push((i, at, size));
                }
            }
            let peak = heaps.iter().map(|(bytes, _)| *bytes).sum();
            for (i, at, bytes) in returned {
                heaps[i].1.give(at, bytes);
            }
            // At this point only, model reclamation of all completely empty heaps.
            let live = heaps.iter().filter(|(size, heap)| heap.longest < *size).map(|(size, _)| *size).sum();
            (peak, live, heaps.len())
        }

        let pairs: Vec<_> = (0..64).flat_map(|_| [(8 << 20, false), (24 << 20, true)]).collect();
        assert_eq!(replay(HEAP[1], &pairs), (2048 << 20, 2048 << 20, 64));
        assert_eq!(replay(EXPERIMENT_HEAP, &pairs), (2048 << 20, 512 << 20, 96));
        let adverse = [(10 << 20, false); 3];
        assert_eq!(replay(HEAP[1], &adverse), (32 << 20, 32 << 20, 1));
        assert_eq!(replay(EXPERIMENT_HEAP, &adverse), (48 << 20, 48 << 20, 3));
    }

    #[test]
    fn experimental_heap_size_is_used_by_the_card() {
        let Some(gpu) = required_gpu() else { return };
        let card = Card::new(&gpu.device).unwrap();
        let expected = if std::env::var("LARP_PC_FILES_CARD_HEAP_MIB").as_deref() == Ok("16") { 16 << 20 } else { HEAP[1] };
        let (_, p) = card.take(1, 10 << 20, &Weak::new(), false, None).unwrap().unwrap();
        assert_eq!(p.bytes, 10 << 20);
        assert_eq!(card.memory().0, expected);
    }

    #[test]
    fn headroom_only_accelerates_the_existing_pressure_tiers() {
        let ordinary = trim_interval(Pressure::Normal, 16 << 30);
        let interval = |mb: u64| adaptive_interval(ordinary, mb << 20, false).map(|d| d.as_millis());
        assert_eq!([1023, 1024, 1536, 2048].map(interval), [Some(25), Some(50), Some(100), None]);
        let tight = trim_interval(Pressure::Tight, 8 << 30);
        assert_eq!(adaptive_interval(tight, 1800 << 20, false), tight);
        assert_eq!(adaptive_interval(None, u64::MAX, false), None);
        let small = trim_interval(Pressure::Small, 7400 << 20);
        let interval = |mb: u64| adaptive_interval(small, mb << 20, true).unwrap().as_millis();
        assert_eq!([511, 512, 767, 768, 1023, 1024, 1077].map(interval), [25, 50, 50, 100, 100, 125, 125]);
        assert_eq!(adaptive_interval(tight, 900 << 20, true), tight);
        assert_eq!(adaptive_interval(tight, 511 << 20, true), Some(Duration::from_millis(25)));
    }

    #[test]
    fn idle_file_heaps_keep_their_usual_lifetime_with_room() {
        assert_eq!(heap_retention(Pressure::Normal, (2 << 30) - 1, true), KEPT);
        assert_eq!(heap_retention(Pressure::Normal, 2 << 30, true), Duration::from_secs(20));
        assert_eq!(heap_retention(Pressure::Normal, u64::MAX, true), KEPT);
        assert_eq!(heap_retention(Pressure::Normal, 3 << 30, false), KEPT);
        assert_eq!(heap_retention(Pressure::Small, 3 << 30, true), Duration::from_secs(1));
        assert_eq!(heap_retention(Pressure::Tight, 3 << 30, true), Duration::ZERO);
        assert_eq!(heap_retention(Pressure::Tight, 0, false), KEPT);
        assert_eq!(trim_interval(Pressure::Normal, 0), None);
        assert_eq!(trim_interval(Pressure::Normal, 16 << 30), None);
        assert_eq!(trim_interval(Pressure::Normal, 12 << 30), Some(TIDY / 2));
        assert_eq!(trim_interval(Pressure::Small, 8 << 30), Some(TIDY / 2));
        assert!(trim_interval(Pressure::Tight, 12 << 30).unwrap() < TIDY / 2);
    }

    #[test]
    fn only_ordinary_compaction_waits_for_a_quiet_upload_queue() {
        let defer = |ms, pending| defer_compaction(Pressure::Normal, true, Some(Duration::from_millis(ms)), || pending);
        assert!(defer(499, false));
        assert!(!defer(500, false));
        assert!(defer(500, true));
        assert!(!defer_compaction(Pressure::Normal, true, None, || false));
        for (pressure, trim) in [(Pressure::Small, true), (Pressure::Tight, true), (Pressure::Normal, false)] {
            assert!(!defer_compaction(pressure, trim, Some(Duration::ZERO), || true));
        }
    }

    #[test]
    fn a_burst_still_reopens_stubborn_heaps_and_brings_back_nonlocal_textures() {
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).unwrap();
        let key = described(3, 64, 64, 1, 1, 28);
        let tex = Tex::new(&card, &key, &tiles::layout(&key).unwrap(), 0);
        let p = tex.there().unwrap().place;
        // Simulate a nonlocal placement in the worker's bookkeeping without requiring L0 hardware.
        {
            let mut heaps = lock(&card.heaps);
            let h = heaps.all[p.kind][p.heap].as_mut().unwrap();
            h.beside = true;
            h.closing = Some(Instant::now() - STUBBORN);
        }
        card.left.store(COMFORT + HEAP[p.kind] as i64, Relaxed);
        card.choose(false, true);
        assert_eq!(card.counts.stubborn.load(Relaxed), 1);
        assert!(lock(&card.moves).is_empty());
        lock(&card.heaps).all[p.kind][p.heap].as_mut().unwrap().rests = None;
        let trim = super::super::dlss_inputs::vram_trim();
        if trim {
            lock(&card.moves).push_back((Arc::downgrade(&tex), Move::Fragment));
        }
        card.choose(false, trim);
        let ready = card.next_moves(trim);
        assert_eq!(ready.len(), 1);
        assert!(ready[0].1 == Move::Turn && Arc::ptr_eq(&ready[0].0, &tex));
        assert_eq!(card.next_moves(false).len(), usize::from(trim));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn shared_cast_lists_match_every_family() {
        for format in 0..=130 {
            assert_eq!(cast_formats(format, true), cast_formats(format, false), "format {format}");
        }
    }

    #[test]
    fn small_heap_search_revisits_holes_and_reused_indices() {
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).unwrap();
        let take = |size| card.take(0, size, &Weak::new(), false, None).unwrap().unwrap().1;
        let small = take(STEP[0]);
        let large = take(HEAP[0] - STEP[0]);
        assert_eq!(take(HEAP[0]).heap, 1);
        card.give(small);
        assert_eq!(take(2 * STEP[0]).heap, 2);
        assert_eq!(take(STEP[0]), small);
        assert_eq!(take(HEAP[0] - 2 * STEP[0]).heap, 2);
        card.give(small);
        card.give(large);
        card.empties();
        assert_eq!(take(HEAP[0] / 2).heap, 0);
        assert_eq!(take(HEAP[0] / 2).heap, 0);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn simultaneous_misses_share_one_new_heap() {
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).unwrap();
        let barrier = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    barrier.wait();
                    let (_, place) = card.take(1, HEAP[1] / 8, &Weak::new(), false, None).unwrap().unwrap();
                    assert_eq!(place.heap, 0);
                });
            }
        });
        assert_eq!(card.memory(), (HEAP[1], 0));
        assert_eq!(lock(&card.heaps).all[1][0].as_ref().unwrap().of.len(), 8);
    }

    #[test]
    fn recheck_only_after_local_growth_near_pressure() {
        let eight = 8 << 30;
        let used = 7 << 30;
        let left = limit::left([used, eight]);
        let growth = if limit::trims().tune_8gb { 256 << 20 } else { BURST };
        assert_eq!(check_at(eight, used, false, true), left - growth);
        assert_eq!(check_at(eight, used, true, true), left - BURST);
        assert_eq!(check_at(eight, used, false, false), i64::MIN);
        assert_eq!(check_at(0, 0, false, true), i64::MIN);
        assert_eq!(check_at(16 << 30, 11 << 30, true, true), limit::left([11 << 30, 16 << 30]) - (4 << 30));
    }

    #[test]
    fn pressure_compacts_earlier_without_chasing_small_holes() {
        for heap in HEAP {
            let all = 64 * heap;
            assert!(!fragmented(all, 3 * heap, heap, false, false));
            assert!(!fragmented(all, 3 * heap, heap, true, false));
            assert!(fragmented(all, 3 * heap, heap, false, true));
            assert!(!fragmented(all, 2 * heap - 1, heap, true, true));
            assert!(fragmented(all, 4 * heap, heap, true, false));
            assert!(fragmented(all, 8 * heap, heap, false, false));
            assert!(!fragmented(4 * heap, heap, heap, true, true));
            assert!(fragmented(4 * heap, heap + heap / 4, heap, true, true));
        }
    }

    #[test]
    fn pressure_compaction_preserves_bytes_and_waits_for_old_views() {
        let Some(gpu) = required_gpu() else { return };
        let card = Card::new(&gpu.device).unwrap();
        let mut worker = Worker::default();
        // Fill one heap, then put a painted texture alone in the next. Opening a hole in the first gives less than
        // two heaps free in total, too little for the ordinary policy.
        let reserve = || card.take(1, HEAP[1] / 2, &Weak::new(), false, None).unwrap().unwrap().1;
        let (kept, hole) = (reserve(), reserve());
        let key = described(3, 512, 512, 1, 1, 28);
        let layout = tiles::layout(&key).unwrap();
        let tex = Tex::new(&card, &key, &layout, 0);
        let (tiled, expected) = painted(&layout, 29);
        let read = Read { bytes: &tiled, offset: 0, image: &layout, shift: 0 };
        let upload = card.lay(&tex, &read, &[(0, 0)]).unwrap().0;
        card.send(Job { handle: 1, into: tex.clone(), uploads: vec![upload], kept: None, since: Instant::now() });
        assert_eq!(settle(&card, &mut worker), [1]);
        let old_view = tex.there().unwrap_or_else(|| panic!("texture creation failed before compaction: {:?}", &*lock(&card.failures)));
        assert_ne!(old_view.place.heap, kept.heap);
        card.give(hole);
        card.choose(false, false);
        assert!(lock(&card.moves).is_empty());
        card.choose(true, false);
        assert_eq!(lock(&card.moves).len(), 1);
        settle(&card, &mut worker);
        assert_eq!(tex.there().unwrap().place.heap, kept.heap);
        assert_eq!(card.read(&tex, &layout, 0).unwrap(), expected[&(0, 0)]);
        worker.tidy(&card);
        assert_eq!(card.memory().0, 2 * HEAP[1]);
        drop(old_view);
        Worker::collect(&card);
        worker.tidy(&card);
        assert_eq!(card.memory().0, HEAP[1]);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn moves_share_a_frames_budget_and_go_freely_while_no_frame_begins() {
        let (t, mut pace) = (Instant::now(), MovePace::default());
        assert_eq!(pace.budget(0, t, true), MOVES_A_FRAME[1]);
        (pace.count, pace.bytes) = (64, 9);
        assert_eq!((pace.budget(0, t + FRAME_MOST / 2, false), pace.count, pace.bytes), (MOVES_A_FRAME[0], 64, 9));
        assert_eq!((pace.budget(1, t + FRAME_MOST / 2, true), pace.count, pace.bytes), (MOVES_A_FRAME[1], 0, 0));
        pace.count = 64;
        assert_eq!((pace.budget(1, t + 2 * FRAME_MOST, true), pace.count), (MOVES[1], 0));
        assert_eq!(pace.budget(2, t + 2 * FRAME_MOST, true), MOVES_A_FRAME[1]);
    }

    #[test]
    fn a_heap_made_again_after_compaction_calms_only_its_kind() {
        let (t, mut heaps) = (Instant::now(), Heaps::default());
        assert!(!heaps.grew(0, t));
        heaps.compacted = [Some(t), Some(t)];
        assert!(!heaps.grew(1, t + REBOUND) && heaps.grew(0, t + REBOUND / 2));
        assert!(!heaps.grew(0, t + REBOUND / 2), "one heap given back counts once");
        assert_eq!(heaps.rebound_age(0, t + REBOUND / 2 + CALM / 2, true), CALM / 2);
        assert_eq!(heaps.rebound_age(1, t, true), Duration::MAX);
    }

    #[test]
    fn a_replacement_heap_gets_one_upload_burst_before_compacting_again() {
        let (now, mut heaps) = (Instant::now(), Heaps::default());
        heaps.compacted[1] = Some(now);
        assert!(heaps.grew(1, now));
        let holes = Holes { all: 1024 << 20, free: 96 << 20, closing: 0, heap: HEAP[1] };
        let age = |after, paced| heaps.rebound_age(1, now + after, paced);
        assert!(!holes.may_move(false, true, true, age(TIDY, true)));
        assert!(holes.may_move(false, true, true, age(BURST_QUIET, true)));
        // Urgent memory recovery and the pacing rollback bypass the pause. Severe holes also go immediately.
        assert!(holes.may_move(false, true, true, age(Duration::ZERO, false)));
        let severe = Holes { free: 384 << 20, ..holes };
        assert!(severe.may_move(false, true, true, age(Duration::ZERO, true)));
        let few = Holes { free: 48 << 20, ..holes };
        assert!(!few.may_move(false, true, true, age(BURST_QUIET, true)));
        assert!(few.may_move(false, true, true, age(CALM, true)));
    }

    fn paced_card(gpu: &Gpu, pace: bool) -> Arc<Card> {
        Card::with(&gpu.device, Options { pace, ..Options::new() }).unwrap()
    }

    #[test]
    fn a_frames_moves_stop_at_its_budget_and_the_next_frame_wakes_the_worker() {
        let Some(gpu) = Gpu::get() else { return };
        let key = described(3, 64, 64, 1, 1, 28);
        let layout = tiles::layout(&key).unwrap();
        for (pace, all) in [(true, 48), (false, 96)] {
            let card = paced_card(&gpu, pace);
            let textures: Vec<_> = (0..200).map(|_| Tex::new(&card, &key, &layout, 0)).collect();
            lock(&card.moves).extend(textures.iter().map(|t| (Arc::downgrade(t), Move::Turn)));
            assert!(textures.iter().all(|t| t.there().is_some()));
            let mut worker = Worker::default();
            // Two wakes within one frame.
            worker.moves(&card);
            worker.moves(&card);
            let sent = |w: &Worker| w.flights.iter().map(|f| f.moves.len()).sum::<usize>();
            assert_eq!((sent(&worker), card.moves_wait.load(Relaxed)), (all, pace));
            card.begins();
            assert!(!card.moves_wait.load(Relaxed));
            worker.moves(&card);
            assert_eq!(sent(&worker), all + 48);
            settle(&card, &mut worker);
            assert_eq!(card.counts.moved.load(Relaxed), 200);
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn a_texture_larger_than_a_frames_moves_goes_alone() {
        let Some(gpu) = Gpu::get() else { return };
        let card = paced_card(&gpu, true);
        let [small, large] = [64, 2048].map(|n| {
            let key = described(3, n, n, 1, 1, 28);
            Tex::new(&card, &key, &tiles::layout(&key).unwrap(), 0)
        });
        assert!(small.there().is_some() && large.there().is_some() && large.bytes() > MOVES_A_FRAME[0].1);
        lock(&card.moves).extend([&small, &large, &small].map(|t| (Arc::downgrade(t), Move::Turn)));
        let mut worker = Worker::default();
        let mut sent = || {
            worker.moves(&card);
            card.begins();
            worker.flights.drain(..).map(|f| f.moves.len()).sum::<usize>()
        };
        assert_eq!([sent(), sent(), sent()], [1, 1, 1]);
    }

    #[test]
    fn empty_heaps_go_in_steps_unless_memory_is_nearly_gone() {
        let Some(gpu) = Gpu::get() else { return };
        for (pace, left, after) in [(true, URGENT, 1), (true, URGENT - 1, 0), (false, URGENT, 0)] {
            let card = paced_card(&gpu, pace);
            card.short.store(true, Relaxed);
            card.headroom.store(left, Relaxed);
            let places = [(); 3].map(|_| card.take(1, HEAP[1], &Weak::new(), false, None).unwrap().unwrap().1);
            places.into_iter().for_each(|p| card.give(p));
            Worker::release_empty(&card);
            assert_eq!(card.memory().0, after * HEAP[1]);
            Worker::release_empty(&card);
            if after == 1 {
                // One spare empty heap stays briefly until its retention elapses.
                assert_eq!(card.memory().0, HEAP[1]);
                let old = Instant::now() - Duration::from_secs(60);
                for h in lock(&card.heaps).all[1].iter_mut().flatten() {
                    h.empty = Some(old);
                }
                Worker::release_empty(&card);
            }
            assert_eq!(card.memory().0, 0);
        }
    }

    #[test]
    fn compaction_waits_for_more_holes_after_a_rebound_unless_urgent() {
        let Some(gpu) = Gpu::get() else { return };
        for (pace, left, chosen) in [(true, URGENT, 0), (true, URGENT - 1, 1), (false, URGENT, 1)] {
            let card = paced_card(&gpu, pace);
            card.short.store(true, Relaxed);
            card.headroom.store(left, Relaxed);
            let half = || card.take(1, HEAP[1] / 2, &Weak::new(), false, None).unwrap().unwrap().1;
            let (_kept, hole) = (half(), half());
            let key = described(3, 512, 512, 1, 1, 28);
            let tex = Tex::new(&card, &key, &tiles::layout(&key).unwrap(), 0);
            assert!(tex.there().is_some());
            // Just under two heaps' worth of holes in all: enough under pressure, not enough ordinarily.
            card.give(hole);
            lock(&card.heaps).rebounded[1] = Some(Instant::now());
            card.choose(true, false);
            let closing = lock(&card.heaps).all[1].iter().flatten().filter(|h| h.closing.is_some()).count();
            assert_eq!(closing, chosen, "{pace} {left}: {:?}", card.memory());
        }
    }

    /// Streaming under pressure, frame by frame, with and without `LARP_PC_DEFRAG_PACE_OPT`. Run alone: `-- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement"]
    fn measure_churn_under_pressure() {
        let Some(gpu) = Gpu::get() else { return };
        limit::Pressure::Tight.publish();
        for pace in [false, true, true, false] {
            let card = paced_card(&gpu, pace);
            card.short.store(true, Relaxed);
            card.headroom.store(800 << 20, Relaxed);
            let kinds = [(64, 7), (128, 8), (128, 8), (256, 9), (512, 10)].map(|(n, mips)| {
                let key = described(3, n, n, 1, mips, 98);
                (key, tiles::layout(&key).unwrap())
            });
            let mut seed = 1u64;
            let mut random = |n: usize| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (seed >> 33) as usize % n
            };
            let mut live: Vec<Arc<Tex>> = Vec::new();
            let mut worker = Worker::default();
            let (mut born, mut turns, mut frames_moves, mut held) = (std::collections::HashSet::new(), Vec::new(), Vec::new(), 0u64);
            const FRAMES: usize = 1200;
            for frame in 0..FRAMES {
                let began = Instant::now();
                // The number of textures swings by a tenth either way, and some are always replaced.
                let want = (6000.0 + 600.0 * (frame as f64 / 60.0).sin()) as usize;
                for _ in 0..30.min(live.len()) {
                    live.swap_remove(random(live.len()));
                }
                while live.len() > want {
                    live.swap_remove(random(live.len()));
                }
                while live.len() < want {
                    let (key, layout) = &kinds[random(kinds.len())];
                    let t = Tex::new(&card, key, layout, 0);
                    assert!(t.there().is_some());
                    live.push(t);
                }
                card.begins();
                let was = card.counts.moved.load(Relaxed);
                // The worker wakes several times in a frame: for the frame, for uploads, and for its fence.
                for _ in 0..4 {
                    let turn = Instant::now();
                    worker.turn(&card, &mut |_| {});
                    turns.push(turn.elapsed().as_micros() as u64);
                    std::thread::sleep(Duration::from_millis(3));
                }
                Worker::release_empty(&card);
                frames_moves.push(card.counts.moved.load(Relaxed) - was);
                born.extend(lock(&card.heaps).all.iter().flatten().flatten().map(|h| h.born));
                held += card.memory().0 >> 20;
                std::thread::sleep(Duration::from_millis(16).saturating_sub(began.elapsed()));
            }
            turns.sort_unstable();
            println!(
                "pace {pace}: {} moved, {} MiB, {} in one frame at most; {} heaps emptied, {} not, {} made; {} MiB of heaps on average; a turn {} us p99, {} at most; {} rebounds",
                card.counts.moved.load(Relaxed), card.counts.moved_bytes.load(Relaxed) >> 20, frames_moves.iter().max().unwrap(),
                card.counts.emptied.load(Relaxed), card.counts.stubborn.load(Relaxed), born.len(), held / FRAMES as u64,
                turns[turns.len() * 99 / 100], turns[turns.len() - 1], card.counts.rebounds.load(Relaxed),
            );
        }
        limit::Pressure::Normal.publish();
    }

    #[test]
    fn compaction_preview_uses_real_holes_and_excludes_the_source() {
        let hole = |bytes| Some(Stretches::of(bytes));
        // The source owns 12 bytes. Its own empty space cannot count as a destination.
        let holes = [hole(32), hole(8), hole(4)];
        assert!(!packs(&holes, 0, &[(0, 6), (6, 6)]));
        assert!(packs(&[hole(32), hole(6), hole(6)], 0, &[(0, 6), (6, 6)]));
        assert!(!packs(&[hole(32), None, hole(4)], 0, &[(0, 8)]));
        // take() chooses the first eligible heap and then the shortest of its holes.
        let mut first = Stretches::of(12);
        let _ = first.take(4);
        let _ = first.take(2);
        first.give(0, 4);
        assert!(packs(&[hole(32), Some(first)], 0, &[(0, 4), (4, 6)]));
    }

    #[test]
    fn an_impossible_compaction_is_not_queued() {
        let Some(gpu) = required_gpu() else { return };
        let card = Card::new(&gpu.device).unwrap();
        let reserve = || card.take(1, HEAP[1] / 8, &Weak::new(), false, None).unwrap().unwrap().1;
        let places = [(); 32].map(|_| reserve());
        // Real heaps and their placement metadata, without a shader-visible texture or a copy command.
        let (_, source) = card.take(1, HEAP[1] / 4, &Weak::new(), false, None).unwrap().unwrap();
        assert_eq!(source.heap, 4);
        // Four disjoint 4 MiB holes: enough in aggregate but no 8 MiB destination. The other heaps are
        // still 7/8 full and cannot themselves be compaction candidates.
        places.into_iter().step_by(8).for_each(|p| card.give(p));
        card.choose(true, false);
        assert!(lock(&card.moves).is_empty(), "there is no actual destination for the move");
        assert!(lock(&card.heaps).all[1][source.heap].as_ref().unwrap().closing.is_none());
        assert_eq!(card.memory().0, 5 * HEAP[1]);
    }

    #[test]
    fn a_compaction_tries_another_source_when_the_emptiest_does_not_fit() {
        let Some(gpu) = required_gpu() else { return };
        let card = Card::new(&gpu.device).unwrap();
        let reserve = || card.take(1, HEAP[1] / 8, &Weak::new(), false, None).unwrap().unwrap().1;
        let places = [(); 8].map(|_| reserve());
        let (_, source) = card.take(1, HEAP[1] / 4, &Weak::new(), false, None).unwrap().unwrap();
        places.into_iter().step_by(2).for_each(|p| card.give(p));
        // The 8 MiB source cannot fit its texture in the disjoint holes, but its 24 MiB hole can hold the
        // four 4 MiB placements in the other heap. Queue those four instead.
        card.choose(true, false);
        assert_eq!(lock(&card.moves).len(), 4);
        let h = lock(&card.heaps);
        assert!(h.all[1][source.heap].as_ref().unwrap().closing.is_none());
        assert!(h.all[1][places[0].heap].as_ref().unwrap().closing.is_some());
    }
    #[test]
    fn a_compaction_with_a_real_destination_is_queued() {
        let Some(gpu) = required_gpu() else { return };
        let card = Card::new(&gpu.device).unwrap();
        let reserve = || card.take(1, HEAP[1] / 8, &Weak::new(), false, None).unwrap().unwrap().1;
        let places = [(); 8].map(|_| reserve());
        let (_, source) = card.take(1, HEAP[1] / 4, &Weak::new(), false, None).unwrap().unwrap();
        assert_ne!(source.heap, places[0].heap);
        [0, 1, 4, 5].into_iter().for_each(|i| card.give(places[i]));
        card.choose(true, false);
        assert_eq!(lock(&card.moves).len(), 1);
        assert!(lock(&card.heaps).all[1][source.heap].as_ref().unwrap().closing.is_some());
        assert_eq!(card.memory().0, 2 * HEAP[1]);
        // Only selection is under test: these are real reserved places, not texture objects to copy.
    }
    #[test]
    fn a_compaction_move_reopens_the_source_if_holes_are_lost() {
        let Some(gpu) = required_gpu() else { return };
        let card = Card::new(&gpu.device).unwrap();
        let reserve = || card.take(1, HEAP[1] / 8, &Weak::new(), false, None).unwrap().unwrap().1;
        let places = [(); 8].map(|_| reserve());
        let key = described(3, 2048, 1024, 1, 1, 28);
        let tex = Tex::new(&card, &key, &tiles::layout(&key).unwrap(), 0);
        let old = tex.there().unwrap_or_else(|| panic!("texture creation failed before compaction: {:?}", &*lock(&card.failures)));
        // Two 8 MiB holes initially allow the planned move.
        [0, 1, 4, 5].into_iter().for_each(|i| card.give(places[i]));
        card.choose(true, false);
        assert_eq!(lock(&card.moves).len(), 1);
        // Streaming claims both holes after choose() but before the move.
        for _ in 0..2 {
            let (_, p) = card.take(1, old.place.bytes, &Weak::new(), false, None).unwrap().unwrap();
            assert_ne!(p.heap, old.place.heap);
        }
        Worker::default().moves(&card);
        assert!(Arc::ptr_eq(&old, &tex.there().unwrap()));
        assert_eq!(card.counts.failed.load(Relaxed), 0);
        let (_, place) = card.take(1, old.place.bytes, &Weak::new(), false, None).unwrap().unwrap();
        assert_eq!(place.heap, old.place.heap);
        assert_eq!(card.memory().0, 2 * HEAP[1]);
    }

    #[test]
    fn a_pressure_move_can_only_use_a_real_local_hole() {
        let Some(gpu) = required_gpu() else { return };
        let card = Card::new(&gpu.device).unwrap();
        let of = Weak::new();
        let size = HEAP[0] / 4;
        let take = |bytes, only_free| card.take(0, bytes, &of, only_free, None).unwrap().map(|(_, p)| p);
        assert!(take(size, true).is_none());
        let places = [(); 4].map(|_| take(size, false).unwrap());
        card.give(places[0]);
        card.give(places[2]);
        assert_eq!(card.memory(), (4 * size, 2 * size));
        assert!(take(2 * size, true).is_none());
        assert_eq!(card.memory(), (4 * size, 2 * size));
        assert_eq!(take(size, true), Some(places[0]));
        lock(&card.heaps).all[0][0].as_mut().unwrap().closing = Some(Instant::now());
        assert!(take(size, true).is_none());
        assert_eq!(card.memory().0, HEAP[0]);
    }

    #[test]
    fn what_waited_too_long_gets_more_and_only_a_wait_for_room_gets_all() {
        let start = Instant::now();
        let budget = Duration::from_millis(NEW_A_FRAME_MS);
        for smooth in [false, true] {
            let mut pace = Pace { smooth, new_budget: Some(budget), ..Pace::default() };
            pace.holds(start, true, true);
            assert!(!pace.relieve(start, HELD_MOST, false));
            assert!(pace.relieve(start + HELD_MOST, HELD_MOST, false));
            // More than a frame's time, but not all there is.
            pace.record_new(budget, 1);
            assert!(!pace.new_full());
            pace.record_new(budget * RELIEF_TIMES, 1);
            assert!(pace.new_full());
            // Somebody who waits for room lifts that, and for a moment after.
            pace.relieve(start + HELD_MOST, HELD_MOST, true);
            pace.record_new(Duration::from_secs(1), 10_000);
            assert!(!pace.new_full());
            assert_eq!(pace.room(), UPLOADS_PER_LIST);
            pace.relieve(start + HELD_MOST + BURST_QUIET / 2, HELD_MOST, false);
            assert!(!pace.new_full());
            // What goes on coming keeps the larger allowance, not the lifting.
            pace.relieve(start + HELD_MOST + BURST_QUIET, HELD_MOST, false);
            assert!(pace.relief.is_some() && pace.new_full(), "{smooth}");
        }
        let mut pace = Pace { smooth: true, new_budget: Some(Duration::from_secs(60)), ..Pace::default() };
        pace.holds(start, true, true);
        pace.relieve(start + HELD_MOST, HELD_MOST, false);
        pace.record_new(Duration::ZERO, UPLOADS_A_FRAME * RELIEF_TIMES as usize - 1);
        assert_eq!(pace.room(), 1);
        pace.record_new(Duration::ZERO, 1);
        assert!(pace.new_full() && pace.room() == 0);
    }

    #[test]
    fn finer_creations_count_by_default_and_what_is_waited_for_does_not() {
        let budget = Duration::from_millis(NEW_A_FRAME_MS);
        for clocked in [false, true] {
            let mut pace = Pace { clocked, new_budget: Some(budget), ..Pace::default() };
            pace.record_new(budget, 1);
            assert_eq!(Batch::default().pick_job(&mut pace, 1, true, false, 1), !clocked);
            assert!(Batch::default().pick_job(&mut pace, 2, true, true, 0), "a hit creates nothing");
            pace.hurried.push(3);
            assert!(Batch::default().pick_job(&mut pace, 3, true, false, 1));
        }
    }

    #[test]
    fn the_next_heap_is_made_ahead_only_with_room_to_spare() {
        let (nominal, low) = (HEAP[1], HEAP[1] / AHEAD_FREE_PART - 1);
        assert!(heap_wanted(Pressure::Normal, false, AHEAD_HEADROOM, low, nominal));
        assert!(!heap_wanted(Pressure::Normal, false, AHEAD_HEADROOM, low + 1, nominal));
        assert!(!heap_wanted(Pressure::Normal, false, AHEAD_HEADROOM - 1, low, nominal));
        assert!(!heap_wanted(Pressure::Normal, false, u64::MAX, low, nominal), "nothing is known of the card");
        assert!(!heap_wanted(Pressure::Normal, true, AHEAD_HEADROOM, low, nominal));
        for pressure in [Pressure::Small, Pressure::Tight] {
            assert!(!heap_wanted(pressure, false, AHEAD_HEADROOM, low, nominal));
        }
    }

    #[test]
    fn a_heap_made_ahead_is_filled_next_and_not_made_again_while_idle() {
        let Some(gpu) = Gpu::get() else { return };
        limit::Pressure::Normal.publish();
        let card = paced_card(&gpu, true);
        card.headroom.store(AHEAD_HEADROOM, Relaxed);
        let place = || card.take(1, HEAP[1] * 7 / 8, &Weak::new(), false, None).unwrap().unwrap().1;
        let first = place();
        card.grow_ahead();
        assert_eq!((card.memory().0, card.counts.heaps_ahead.load(Relaxed)), (2 * HEAP[1], 1));
        // Nothing was placed since: no other one.
        card.grow_ahead();
        assert_eq!(card.memory().0, 2 * HEAP[1]);
        let second = place();
        assert_ne!(first.heap, second.heap);
        assert_eq!(card.counts.heap_creations.calls.load(Relaxed), 2);
        card.give(first);
        card.give(second);
    }

    #[test]
    fn a_waiter_for_room_gets_what_is_given_back() {
        let Some(gpu) = Gpu::get() else { return };
        let card = paced_card(&gpu, true);
        let mut taken: Vec<_> = (0..CHUNKS).map(|_| card.room(CHUNK / 2, true).map(|a| (a, card.room(CHUNK / 2, true).unwrap())).unwrap()).collect();
        // Work that is still to be done keeps the card busy.
        let key = described(3, 64, 64, 1, 1, 28);
        let into = Tex::new(&card, &key, &tiles::layout(&key).unwrap(), 0);
        card.send(Job { handle: 1, into, uploads: Vec::new(), kept: None, since: Instant::now() });
        std::thread::scope(|scope| {
            let waiter = scope.spawn(|| card.room(CHUNK / 2, true).unwrap());
            while card.starved.load(Relaxed) == 0 {
                std::thread::yield_now();
            }
            assert!(!waiter.is_finished());
            taken.truncate(1);
            card.rows_freed();
            waiter.join().unwrap();
        });
        assert_eq!((card.counts.waits.load(Relaxed), card.starved.load(Relaxed), lock(&card.room).all.len()), (1, 0, CHUNKS));
        lock(&card.pending).jobs.clear();
    }

    #[test]
    fn stretches_are_dealt_out_the_shortest_first_and_join_again() {
        let mut s = Stretches::of(100);
        assert_eq!((s.take(30), s.take(10), s.take(40), s.take(30)), (Some(0), Some(30), Some(40), None));
        s.give(0, 30);
        s.give(40, 40);
        // 0..30, 40..100: the shortest that is long enough.
        assert_eq!((s.longest, s.take(25), s.take(5)), (60, Some(0), Some(25)));
        s.give(30, 10);
        assert_eq!((s.longest, s.free.clone()), (70, BTreeMap::from([(30, 70)])));
        s.give(25, 5);
        s.give(0, 25);
        assert_eq!((s.longest, s.free.clone()), (100, BTreeMap::from([(0, 100)])));
        assert_eq!(s.take(100), Some(0));
        assert_eq!((s.longest, s.take(1)), (0, None));
    }

    /// The first levels of twenty 4096² textures in BC7: what the engine may ask for in one frame with its cap at 20.
    #[test]
    fn twenty_first_levels_leave_within_each_frames_bytes() {
        let (now, mut pace, mut sent) = (Instant::now(), Pace::default(), Vec::new());
        let mut waiting: Vec<(u64, bool, u64)> = (0..20).map(|n| (n, true, 16 << 20)).collect();
        while !waiting.is_empty() {
            pace.turn(sent.len() as u64 + 1, now);
            let goes = pace.picks(waiting.iter().copied());
            sent.push(goes.iter().filter(|&&g| g).count() * 16);
            let mut goes = goes.into_iter();
            waiting.retain(|_| goes.next() == Some(false));
            // (A second list in the same frame brings none of them.)
            assert!(!pace.picks(waiting.iter().copied()).contains(&true));
        }
        assert_eq!(sent, [48, 48, 48, 48, 48, 48, 32]);
    }

    #[test]
    fn what_shows_a_texture_first_does_not_wait_and_each_handle_keeps_its_order() {
        let mut pace = Pace::default();
        pace.turn(1, Instant::now());
        let jobs = [(1, true, 48 << 20), (3, true, 1 << 20), (4, false, 8 << 20), (3, false, 1 << 20), (5, true, 0)];
        assert_eq!(pace.picks(jobs.into_iter()), [true, false, true, false, true]);
    }

    #[test]
    fn a_frame_or_a_while_without_one_brings_new_bytes() {
        let (now, mut pace) = (Instant::now(), Pace::default());
        let mut goes = |frame, at| {
            pace.turn(frame, at);
            pace.picks([(1, true, FINER_A_FRAME)].into_iter()) == [true]
        };
        assert!(goes(1, now) && !goes(1, now + FRAME_MOST / 2));
        assert!(goes(2, now + FRAME_MOST / 2) && !goes(2, now + FRAME_MOST));
        assert!(goes(2, now + FRAME_MOST / 2 + FRAME_MOST));
    }

    #[test]
    fn what_somebody_waits_for_is_not_held() {
        let mut pace = Pace { spent: FINER_A_FRAME, hurried: vec![2], ..Pace::default() };
        let jobs = [(1, true, 16 << 20), (2, true, 16 << 20), (2, true, 1 << 20), (3, true, 1 << 20)];
        assert_eq!(pace.picks(jobs.into_iter()), [false, true, true, false]);
    }

    #[test]
    fn a_level_larger_than_a_frames_bytes_goes_first_or_waits() {
        let (now, mut pace) = (Instant::now(), Pace::default());
        pace.turn(1, now);
        assert_eq!(pace.picks([(1, true, 1 << 20), (2, true, 85 << 20)].into_iter()), [true, false]);
        pace.turn(2, now);
        assert_eq!(pace.picks([(2, true, 85 << 20), (3, true, 1 << 20)].into_iter()), [true, false]);
    }

    #[test]
    fn parse_new_budget_handles_default_disable_and_custom_ms() {
        assert_eq!(parse_new_budget(None), Some(Duration::from_millis(NEW_A_FRAME_MS)));
        assert_eq!(parse_new_budget(Some("")), Some(Duration::from_millis(NEW_A_FRAME_MS)));
        for off in ["0", " 0 ", "0.0", "off", "OFF", "false", "no"] {
            assert_eq!(parse_new_budget(Some(off)), None, "{off}");
        }
        assert_eq!(parse_new_budget(Some("2")), Some(Duration::from_millis(2)));
        assert_eq!(parse_new_budget(Some("2.5")), Some(Duration::from_micros(2500)));
        assert_eq!(parse_new_budget(Some("bogus")), Some(Duration::from_millis(NEW_A_FRAME_MS)));
    }

    #[test]
    fn parse_budget_keeps_the_default_unless_given_whole_mib() {
        for usual in [FINER_A_FRAME, AT_ONCE] {
            for kept in [None, Some(""), Some("  "), Some("0"), Some("-8"), Some("96.5"), Some("96MiB"), Some("off"), Some("99999999999999999999")] {
                assert_eq!(parse_budget("TEST", kept, usual), usual, "{kept:?}");
            }
        }
        assert_eq!(parse_budget("TEST", Some("96"), AT_ONCE), 96 << 20);
        assert_eq!(parse_budget("TEST", Some(" 16 "), FINER_A_FRAME), 16 << 20);
    }

    #[test]
    fn parse_budget_clamps_to_its_ends() {
        let (least, most) = BUDGET_MIB;
        assert_eq!(parse_budget("TEST", Some("1"), AT_ONCE), least << 20);
        assert_eq!(parse_budget("TEST", Some("4"), AT_ONCE), 4 << 20);
        assert_eq!(parse_budget("TEST", Some("256"), AT_ONCE), 256 << 20);
        assert_eq!(parse_budget("TEST", Some("257"), AT_ONCE), most << 20);
        assert_eq!(parse_budget("TEST", Some(&u64::MAX.to_string()), AT_ONCE), most << 20);
    }

    #[test]
    fn handheld_upload_budgets_preserve_explicit_overrides() {
        assert_eq!(streaming_budgets(false, None, None), Budgets::default());
        let half = Budgets { at_once: 32 << 20, finer: 24 << 20 };
        assert_eq!(streaming_budgets(true, None, None), half);
        assert_eq!(streaming_budgets(true, Some("40"), None), Budgets { at_once: 40 << 20, ..half });
        assert_eq!(streaming_budgets(true, None, Some("8")), Budgets { finer: 8 << 20, ..half });
        assert_eq!(streaming_budgets(true, Some("0"), Some("")), half);
    }

    #[test]
    fn budgets_are_48_and_64_mib_unless_set() {
        assert_eq!(Budgets::default(), Budgets { at_once: 64 << 20, finer: 48 << 20 });
        assert_eq!(Pace::default().budgets, Budgets::default());
    }

    #[test]
    fn a_budget_that_is_not_scaled_holds_when_lowered_and_gives_way_to_pressure_when_raised() {
        let mib = 1 << 20;
        // The usual one is not scaled here, whatever presses.
        assert_eq!(unscaled(64 * mib, 64 * mib, 16 * mib), 64 * mib);
        assert_eq!(unscaled(32 * mib, 64 * mib, 16 * mib), 32 * mib);
        assert_eq!(unscaled(128 * mib, 64 * mib, 128 * mib), 128 * mib);
        assert_eq!(unscaled(128 * mib, 64 * mib, 16 * mib), 64 * mib);
    }

    #[test]
    fn a_frame_and_a_list_take_the_budgets_they_were_given() {
        // (Both are below what any pressure leaves, so this holds whatever other tests made of the pressure.)
        let mut pace = Pace { budgets: Budgets { at_once: 8 << 20, finer: 4 << 20 }, ..Pace::default() };
        pace.turn(1, Instant::now());
        let jobs = [(1, true, 3 << 20), (2, true, 2 << 20), (3, false, 6 << 20), (4, false, 1 << 20)];
        assert_eq!(pace.picks(jobs.into_iter()), [true, false, true, false]);
    }

    #[test]
    fn brand_new_textures_pause_when_budget_is_spent_and_resume_next_frame() {
        let (now, mut pace) = (Instant::now(), Pace::default());
        pace.new_budget = Some(Duration::from_millis(4));
        pace.turn(1, now);
        // At least one brand-new texture always progresses when nothing has been made yet this frame.
        let mut batch = Batch::default();
        assert!(batch.pick_job(&mut pace, 1, false, false, 1 << 20));
        // Once the creation time budget is spent, non-hurried brand-new textures wait (and block later jobs on that handle).
        pace.record_new(Duration::from_millis(4), 1);
        assert!(!batch.pick_job(&mut pace, 2, false, false, 1 << 20));
        assert!(!batch.pick_job(&mut pace, 2, true, false, 1 << 20));
        // Cache hits that allocate nothing are not paused by the creation budget.
        assert!(batch.pick_job(&mut pace, 3, false, true, 0));
        // Next frame resets the budget and lets deferred brand-new textures proceed.
        pace.turn(2, now + Duration::from_millis(16));
        assert!(!pace.new_full());
        let mut next_batch = Batch::default();
        assert!(next_batch.pick_job(&mut pace, 2, false, false, 1 << 20));
        // A long stall without frame turns also resets the budget.
        pace.record_new(Duration::from_millis(5), 1);
        assert!(pace.new_full());
        pace.turn(2, now + Duration::from_millis(16) + FRAME_MOST);
        assert!(!pace.new_full());
    }

    #[test]
    fn hurried_brand_new_textures_bypass_the_creation_budget() {
        let (now, mut pace) = (Instant::now(), Pace::default());
        pace.new_budget = Some(Duration::from_millis(4));
        pace.hurried = vec![20];
        pace.turn(1, now);
        pace.record_new(Duration::from_millis(10), 10);
        let mut batch = Batch::default();
        assert!(!batch.pick_job(&mut pace, 10, false, false, 1 << 20));
        assert!(batch.pick_job(&mut pace, 20, false, false, 1 << 20));
        assert!(!batch.pick_job(&mut pace, 30, false, false, 1 << 20));
    }

    #[test]
    fn adaptive_base_scales_with_slow_frames() {
        let base = Duration::from_millis(NEW_A_FRAME_MS);
        assert_eq!(adaptive_base(base, Duration::ZERO), base);
        assert_eq!(adaptive_base(base, Duration::from_millis(16)), base);
        assert_eq!(adaptive_base(base, Duration::from_millis(33)), base);
        assert_eq!(adaptive_base(base, Duration::from_millis(50)), Duration::from_millis(6));
        assert_eq!(adaptive_base(base, Duration::from_millis(100)), Duration::from_millis(12));
        // Clamped to FRAME_MOST (250 ms -> 30 ms) so an alt-tab stall cannot create an unbounded budget.
        assert_eq!(adaptive_base(base, Duration::from_secs(10)), Duration::from_millis(30));

        // Relief lifts the per-frame budget so slow frames cannot starve the row pool.
        let now = Instant::now();
        let mut pace = Pace { new_budget: Some(base), relief: Some(now), ..Pace::default() };
        pace.turn(1, now);
        assert!(!pace.full_after(Duration::from_millis(12), 64));
        assert_eq!(pace.room(), UPLOADS_PER_LIST);
    }

    #[test]
    fn hurried_textures_drain_before_speculative_ones_without_turn_smooth() {
        let Some(gpu) = upload_test_gpu() else { return };
        let card = Card::with(
            &gpu.device,
            Options { turn_smooth: false, new_budget: Some(Duration::from_millis(4)), in_world_override: Some(true), queue: true, skip_empty: true, ..Options::new() },
        ).unwrap();
        let key = described(3, 64, 64, 1, 1, 28);
        let layout = tiles::layout(&key).unwrap();
        let chunk = card.room(16, true).unwrap().0;
        for h in 1..=10u64 {
            let tex = Tex::new(&card, &key, &layout, 0);
            card.send(Job {
                handle: h,
                into: tex,
                uploads: vec![Upload { chunk: chunk.clone(), parts: vec![(0, Default::default())], bytes: 64 }],
                kept: None,
                since: Instant::now(),
            });
        }
        let mut pace = Pace::default();
        let _hurry = card.hurry(9);
        let urgent = card.next(&mut pace);
        assert_eq!(urgent.iter().map(|j| j.handle).collect::<Vec<_>>(), vec![9]);
        assert_eq!(lock(&card.pending).jobs.len(), 9);
        lock(&card.pending).jobs.clear();
    }

    #[test]
    fn overflow_or_short_memory_clamps_texture_distance_without_dropping_jobs() {
        let Some(gpu) = upload_test_gpu() else { return };
        let key = described(3, 64, 64, 1, 4, 28);
        let layout = tiles::layout(&key).unwrap();
        let make_card = |in_world| Card::with(&gpu.device, Options { in_world_override: Some(in_world), ..Options::new() }).unwrap();

        // While loading (not in-world), neither short VRAM nor overflow clamps texture_distance.
        let loading = make_card(false);
        let chunk = loading.room(16, true).unwrap().0;
        let _ = crate::engine::texture_distance::take_clamped();
        loading.short.store(true, Relaxed);
        loading.clamp_on_overflow();
        assert!(!crate::engine::texture_distance::take_clamped());
        for h in 0..=OVERFLOW_PENDING as u64 {
            let into = Tex::new(&loading, &key, &layout, 2);
            loading.send(Job { handle: h, into, uploads: vec![Upload { chunk: chunk.clone(), parts: Vec::new(), bytes: 64 }], kept: None, since: Instant::now() });
        }
        loading.clamp_on_overflow();
        assert!(!crate::engine::texture_distance::take_clamped());
        lock(&loading.pending).jobs.clear();

        // In-world: short VRAM clamps texture_distance while keeping every queued job intact.
        let card = make_card(true);
        let chunk = card.room(16, true).unwrap().0;
        let send_job = |handle, into: Arc<Tex>, kept: Option<(Arc<Tex>, Vec<(u32, u32)>)>| {
            card.send(Job {
                handle,
                into,
                uploads: vec![Upload { chunk: chunk.clone(), parts: Vec::new(), bytes: 64 }],
                kept,
                since: Instant::now(),
            });
        };
        let coarse = Tex::new(&card, &key, &layout, 2);
        let fine = Tex::new(&card, &key, &layout, 0);
        let hurried_fine = Tex::new(&card, &key, &layout, 0);
        let downgrade = Tex::new(&card, &key, &layout, 3);
        let first_view = Tex::new(&card, &key, &layout, 2);

        send_job(1, first_view, None);
        send_job(2, fine.clone(), Some((coarse.clone(), Vec::new())));
        send_job(3, downgrade, Some((coarse.clone(), Vec::new())));
        send_job(4, hurried_fine.clone(), Some((coarse.clone(), Vec::new())));
        let _hurry = card.hurry(4);
        let _ = crate::engine::texture_distance::take_clamped();
        card.short.store(true, Relaxed);
        card.clamp_on_overflow();
        assert!(crate::engine::texture_distance::take_clamped());
        assert!(!fine.upload_failed());
        assert!(!hurried_fine.upload_failed());
        assert_eq!(lock(&card.pending).jobs.iter().map(|j| j.handle).collect::<Vec<_>>(), vec![1, 2, 3, 4]);
        drop(_hurry);
        lock(&card.pending).jobs.clear();

        // In-world: pending queue > OVERFLOW_PENDING also clamps texture_distance without dropping promotions.
        card.short.store(false, Relaxed);
        for h in 0..=OVERFLOW_PENDING as u64 {
            let into = Tex::new(&card, &key, &layout, 2);
            send_job(h, into, None);
        }
        let extra_fine = Tex::new(&card, &key, &layout, 0);
        send_job(9999, extra_fine.clone(), Some((coarse, Vec::new())));
        card.clamp_on_overflow();
        assert!(crate::engine::texture_distance::take_clamped());
        assert!(!extra_fine.upload_failed());
        assert_eq!(lock(&card.pending).jobs.len(), OVERFLOW_PENDING + 2);
        lock(&card.pending).jobs.clear();
    }

    #[test]
    fn disabled_new_budget_or_loading_screen_allows_unlimited_new_textures() {
        let Some(gpu) = Gpu::get() else { return };
        let key = described(3, 64, 64, 1, 1, 28);
        let layout = tiles::layout(&key).unwrap();
        let make_card = |new_budget, in_world| {
            Card::with(
                &gpu.device,
                Options { new_budget, held_most: None, in_world_override: Some(in_world), queue: true, skip_empty: true, ..Options::new() },
            )
            .unwrap()
        };
        let queue_many = |card: &Arc<Card>, count: u64| {
            let chunk = card.room(16, true).unwrap().0;
            for h in 0..count {
                let tex = Tex::new(card, &key, &layout, 0);
                card.send(Job {
                    handle: h,
                    into: tex,
                    uploads: vec![Upload { chunk: chunk.clone(), parts: vec![(0, Default::default())], bytes: 64 }],
                    kept: None,
                    since: Instant::now(),
                });
            }
        };
        // Unlimited when disabled (LARP_PC_FILE_NEW_MS=0/off) even while in-world and over time.
        let unlimited = make_card(None, true);
        queue_many(&unlimited, UPLOADS_PER_LIST as u64 + 10);
        let mut pace = Pace { new_spent: Duration::from_secs(1), new_made: 500, ..Pace::default() };
        assert_eq!(unlimited.next(&mut pace).len(), UPLOADS_PER_LIST + 10);

        // Unlimited on loading screens (in_world == false) even with a tight budget.
        let loading = make_card(Some(Duration::from_millis(1)), false);
        queue_many(&loading, UPLOADS_PER_LIST as u64 + 10);
        let mut pace = Pace { new_spent: Duration::from_secs(1), new_made: 500, ..Pace::default() };
        assert_eq!(loading.next(&mut pace).len(), UPLOADS_PER_LIST + 10);

        // In-world with a tight budget caps each batch and pauses once spent, while letting hurried jobs through.
        let paced = make_card(Some(Duration::from_millis(1)), true);
        queue_many(&paced, UPLOADS_PER_LIST as u64 + 10);
        let mut pace = Pace::default();
        let first = paced.next(&mut pace);
        assert_eq!(first.len(), UPLOADS_PER_LIST);
        assert_eq!(lock(&paced.pending).jobs.len(), 10);
        pace.record_new(Duration::from_millis(2), first.len());
        assert!(paced.next(&mut pace).is_empty());
        let _hurry = paced.hurry(UPLOADS_PER_LIST as u64 + 5);
        let rushed = paced.next(&mut pace);
        assert_eq!(rushed.iter().map(|j| j.handle).collect::<Vec<_>>(), vec![UPLOADS_PER_LIST as u64 + 5]);
        drop(_hurry);
        paced.frames.fetch_add(1, Relaxed);
        assert_eq!(paced.next(&mut pace).len(), 9);
    }

    fn settle(card: &Card, worker: &mut Worker) -> Vec<u64> {
        let mut done = Vec::new();
        loop {
            worker.turn(card, &mut |d| {
                match d {
                    Done::Filled(j) => done.push(j.handle),
                    Done::Failed(j) => panic!("unexpected failed upload {}", j.handle),
                    Done::Moved(_) => {}
                }
            });
            if worker.idle(card) {
                return done;
            }
            worker.wait(card);
        }
    }

    fn upload_failure_keeps_only_the_valid_hits(after_copies: bool) {
        let Some(gpu) = upload_test_gpu() else {
            eprintln!("skipped: no D3D12 WARP device for the upload failure test");
            return;
        };
        let card = Card::new(&gpu.device).unwrap();
        let mut worker = Worker::default();
        let key = described(3, 64, 64, 1, 1, 28);
        let layout = tiles::layout(&key).unwrap();
        let make = || Tex::new(&card, &key, &layout, 0);
        let good = make();
        let bad = make();
        let hit = |handle, into: Arc<Tex>| Job { handle, into, uploads: Vec::new(), kept: None, since: Instant::now() };
        let upload = |handle, into: Arc<Tex>| Job {
            uploads: vec![card.blank(&into, &layout, &[(0, 0)]).unwrap()],
            ..hit(handle, into)
        };
        worker.upload(&card, vec![upload(1, good.clone())], &mut |_| panic!("early upload"));
        assert_eq!(settle(&card, &mut worker), [1]);
        let before = card.read(&good, &layout, 0).unwrap();
        let lists = card.counts.lists.load(Relaxed);
        worker.fail_recording(after_copies);
        let mut arrived = Vec::new();
        worker.upload(
            &card,
            vec![upload(2, bad.clone()), hit(3, bad.clone()), hit(4, good.clone())],
            &mut |d| match d {
                Done::Filled(j) => arrived.push((j.handle, j.into.there().is_some())),
                Done::Failed(j) => {
                    assert!(j.into.there().is_none());
                    arrived.push((j.handle, false));
                }
                Done::Moved(_) => panic!("unexpected move"),
            },
        );
        assert_eq!(arrived, [(2, false), (3, false), (4, true)]);
        assert_eq!(card.counts.lists.load(Relaxed), lists, "nothing was sent");
        assert!(worker.flights.is_empty());
        assert!(bad.there().is_none(), "the failed destination must not be allocated or used again");
        assert_eq!(bad.bytes() > 0, after_copies, "an allocation already made stays owned by the texture");
        let alive = card.counts.alive.load(Relaxed);
        drop(bad);
        Worker::collect(&card);
        assert_eq!(card.counts.alive.load(Relaxed), alive - u64::from(after_copies));
        assert_eq!(card.read(&good, &layout, 0).unwrap(), before);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
        println!("tested an unsent upload with after_copies={after_copies}");
    }

    #[test]
    fn rc3_small_uploads_get_earlier_fences_without_changing_their_contents() {
        let Some(gpu) = upload_test_gpu() else {
            eprintln!("skipped: no D3D12 WARP device");
            return;
        };
        let card = Card::new(&gpu.device).unwrap();
        let mut worker = Worker::default();
        let key = described(3, 64, 64, 1, 1, 28);
        let layout = tiles::layout(&key).unwrap();
        let (tiled, expected) = painted(&layout, 91);
        let read = Read { bytes: &tiled, offset: 0, image: &layout, shift: 0 };
        // Filebin frame 29275 had 339 creations. Model that count with small uploads
        // fitting into one byte budget, including a later hit on the first texture.
        let count = 339usize;
        let textures: Vec<_> = (0..count).map(|_| Tex::new(&card, &key, &layout, 0)).collect();
        for (i, tex) in textures.iter().enumerate() {
            let upload = card.lay(tex, &read, &[(0, 0)]).unwrap().0;
            card.send(Job { handle: i as u64, into: tex.clone(), uploads: vec![upload], kept: None, since: Instant::now() });
            if i == UPLOADS_PER_LIST {
                card.send(Job { handle: count as u64, into: textures[0].clone(), uploads: vec![], kept: None, since: Instant::now() });
            }
        }
        let began = Instant::now();
        let mut first = None;
        let mut order = Vec::new();
        while !worker.idle(&card) {
            worker.turn(&card, &mut |d| {
                let Done::Filled(j) = d else { panic!("unexpected upload result") };
                first.get_or_insert_with(|| (began.elapsed(), card.counts.made.load(Relaxed)));
                order.push(j.handle);
            });
            if !worker.idle(&card) {
                worker.wait(&card);
            }
        }
        let lists = card.counts.lists.load(Relaxed) as usize;
        println!("{count} uploads, {lists} lists, first completion (elapsed, created) {first:?}, all {:?}", began.elapsed());
        assert_eq!(lists, if card.options.stutter_guard { count.div_ceil(UPLOADS_PER_LIST) } else { 1 });
        let mut sent: Vec<_> = (0..count as u64).collect();
        sent.insert(UPLOADS_PER_LIST + 1, count as u64);
        assert_eq!(order, sent);
        for i in [0, UPLOADS_PER_LIST - 1, UPLOADS_PER_LIST, count - 1] {
            assert_eq!(card.read(&textures[i], &layout, 0).unwrap(), expected[&(0, 0)]);
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn failure_before_recording_does_not_publish_the_upload() {
        upload_failure_keeps_only_the_valid_hits(false);
    }

    #[test]
    fn failure_after_recording_does_not_publish_the_upload() {
        upload_failure_keeps_only_the_valid_hits(true);
    }

    #[test]
    fn an_upload_cannot_keep_parts_of_a_failed_texture() {
        let Some(gpu) = upload_test_gpu() else {
            eprintln!("skipped: no D3D12 WARP device for the dependent upload test");
            return;
        };
        let card = Card::new(&gpu.device).unwrap();
        let mut worker = Worker::default();
        let key = described(3, 64, 64, 1, 1, 28);
        let layout = tiles::layout(&key).unwrap();
        let make = || Tex::new(&card, &key, &layout, 0);
        let bad = make();
        let job = |handle, into: Arc<Tex>, kept| Job {
            handle,
            uploads: vec![card.blank(&into, &layout, &[(0, 0)]).unwrap()],
            into,
            kept,
            since: Instant::now(),
        };
        worker.fail_recording(true);
        worker.upload(&card, vec![job(1, bad.clone(), None)], &mut |_| {});
        let bad_upgrade = make();
        let independent = make();
        card.send(job(2, bad_upgrade.clone(), Some((bad.clone(), vec![(0, 0)]))));
        card.send(job(3, independent.clone(), Some((bad, Vec::new()))));
        let mut done = Vec::new();
        loop {
            worker.turn(&card, &mut |d| match d {
                Done::Filled(j) => done.push((j.handle, true)),
                Done::Failed(j) => done.push((j.handle, false)),
                Done::Moved(_) => {}
            });
            if worker.idle(&card) {
                break;
            }
            worker.wait(&card);
        }
        assert_eq!(done, [(2, false), (3, true)]);
        assert!(bad_upgrade.there().is_none(), "required older contents never arrived");
        assert!(independent.there().is_some(), "an empty kept range needs no old contents");
        assert_eq!(gpu.complaints(), Vec::<String>::new());
        println!("a missing nonempty kept range was rejected");
    }

    #[test]
    fn hits_follow_the_original_fence_and_need_no_list_when_idle() {
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).unwrap();
        let mut worker = Worker::default();
        let key = described(3, 64, 64, 1, 1, 28);
        let layout = tiles::layout(&key).unwrap();
        let tex = Tex::new(&card, &key, &layout, 0);
        let (tiled, expected) = painted(&layout, 91);
        let read = Read { bytes: &tiled, offset: 0, image: &layout, shift: 0 };
        let upload = card.lay(&tex, &read, &[(0, 0)]).unwrap().0;
        let hit = |handle| Job { handle, into: tex.clone(), uploads: Vec::new(), kept: None, since: Instant::now() };
        worker.upload(&card, vec![Job { uploads: vec![upload], ..hit(1) }], &mut |_| panic!("early upload"));
        let submitted = worker.last_upload;
        assert_eq!(submitted.is_some(), super::super::dlss_inputs::vram_trim());
        worker.upload(&card, vec![hit(2), hit(3)], &mut |_| panic!("overtook the original"));
        assert_eq!(worker.last_upload, submitted);
        worker.land(&card, 0, &mut |_| panic!("not through"));
        assert_eq!(settle(&card, &mut worker), [1, 2, 3]);
        card.send(hit(4));
        assert_eq!(settle(&card, &mut worker), [4]);
        let mut empty = card.lay(&tex, &read, &[(0, 0)]).unwrap().0;
        empty.parts.clear();
        card.send(Job { uploads: vec![empty], ..hit(5) });
        assert_eq!(settle(&card, &mut worker), [5]);
        assert_eq!(worker.last_upload, submitted);
        let lists = if card.options.skip_empty { 1 } else { 4 };
        assert_eq!((*lock(&card.sent), card.counts.lists.load(Relaxed)), (lists, lists));
        assert_eq!(card.counts.skipped_lists.load(Relaxed), 4 - lists);
        assert_eq!(card.read(&tex, &layout, 0).unwrap(), expected[&(0, 0)]);
        println!("{} submissions before readback, D3D12 info queue available: {}", lists, gpu.device.cast::<ID3D12InfoQueue>().is_ok());
        // A move is also a predecessor. Its callback must install the destination before the hit is published.
        let before = tex.there().unwrap();
        lock(&card.moves).push_back((Arc::downgrade(&tex), Move::Turn));
        worker.moves(&card);
        worker.upload(&card, vec![hit(6)], &mut |_| panic!("overtook the move"));
        let mut order = Vec::new();
        worker.land(&card, u64::MAX, &mut |done| {
            assert!(!Arc::ptr_eq(&tex.there().unwrap(), &before));
            order.push(match done { Done::Moved(_) => 0, Done::Filled(j) => j.handle, Done::Failed(j) => panic!("unexpected failed upload {}", j.handle) });
        });
        assert_eq!(order, [0, 6]);
        assert_eq!(card.read(&tex, &layout, 0).unwrap(), expected[&(0, 0)]);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn a_hit_on_another_handle_waits_for_a_paced_producer_and_can_hurry_it() {
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).unwrap();
        if !card.options.skip_empty {
            return;
        }
        let key = described(3, 64, 64, 1, 1, 28);
        let layout = tiles::layout(&key).unwrap();
        let make = || Tex::new(&card, &key, &layout, 0);
        let tex = make();
        let upload = card.blank(&tex, &layout, &[(0, 0)]).unwrap();
        let hit = |handle, into| Job { handle, into, uploads: Vec::new(), kept: None, since: Instant::now() };
        card.send(Job { uploads: vec![upload], kept: Some((make(), Vec::new())), ..hit(1, tex.clone()) });
        card.send(hit(2, tex.clone()));
        card.send(hit(2, make()));
        card.send(hit(3, make()));
        let mut pace = Pace { spent: FINER_A_FRAME, since: Some(Instant::now()), ..Pace::default() };
        let take = |pace: &mut Pace| card.next(pace).into_iter().map(|j| j.handle).collect::<Vec<_>>();
        assert_eq!(take(&mut pace), [3]);
        assert!(take(&mut pace).is_empty());
        let _hurry = card.hurry(2);
        assert_eq!(take(&mut pace), [1, 2, 2]);
        assert_eq!(tex.allocated(), None);
    }

    #[test]
    fn only_an_upgrade_list_can_take_another_ready_prefix() {
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).unwrap();
        let mut worker = Worker::default();
        let key = described(3, 64, 64, 1, 1, 28);
        let layout = tiles::layout(&key).unwrap();
        let tex = || Tex::new(&card, &key, &layout, 0);
        let job = |handle, kept| {
            let into = tex();
            let uploads = vec![card.blank(&into, &layout, &[(0, 0)]).unwrap()];
            Job { handle, into, uploads, kept, since: Instant::now() }
        };
        let first = job(1, None);
        let old = first.into.clone();
        card.send(job(2, Some((old.clone(), Vec::new()))));
        worker.upload(&card, vec![first], &mut |_| unreachable!());
        assert_eq!(worker.flights[0].jobs.len(), 1);
        let upgrades = card.next(&mut worker.pace);
        card.send(job(3, Some((old, Vec::new()))));
        card.send(job(4, None));
        card.send(job(5, None));
        worker.upload(&card, upgrades, &mut |_| unreachable!());
        assert_eq!(worker.flights[1].jobs.len(), if card.options.batch { 3 } else { 1 });
        assert_eq!(settle(&card, &mut worker), [1, 2, 3, 4, 5]);
        assert_eq!(card.counts.parts.load(Relaxed), 5);
        let mut upgrades = vec![job(6, Some((tex(), Vec::new())))];
        card.send(job(7, Some((tex(), Vec::new()))));
        worker.pace.spent = FINER_A_FRAME;
        card.top_up(&mut worker.pace, &mut upgrades);
        assert_eq!(upgrades.len(), 1, "no extra bytes this frame");
        worker.pace.spent = 0;
        let _hurry = card.hurry(6);
        card.top_up(&mut worker.pace, &mut upgrades);
        assert_eq!(upgrades.len(), 1, "urgent lists close immediately");
        assert_eq!(card.next(&mut worker.pace)[0].handle, 7);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// A texture that gets finer four times before the card has begun with any of it, each time with the levels of the one before: the bytes are the same
    /// in one list with barriers and in a list for each step without, and only a job that needs what its list fills goes into another one.
    #[test]
    fn levels_filled_a_moment_ago_come_through_with_barriers_and_without() {
        for gpu in [Gpu::get(), upload_test_gpu()].iter().flatten() {
            for apart in [false, true] {
                let options = Options { apart, queue: true, skip_empty: true, new_budget: None, ..Options::new() };
                let card = Card::with(&gpu.device, options).unwrap();
                let mut worker = Worker::default();
                let key = described(3, 256, 256, 1, 9, 98);
                let layout = tiles::layout(&key).unwrap();
                let (tiled, painted) = painted(&layout, 23);
                let read = Read { bytes: &tiled, offset: 0, image: &layout, shift: 0 };
                let job = |handle, first: u32, old: Option<&Arc<Tex>>| {
                    let into = Tex::new(&card, &key, &layout, first);
                    let through = if old.is_some() { first + 1 } else { layout.desc.mips };
                    let uploads = vec![card.lay(&into, &read, &read.pieces((first, through)).0).unwrap().0];
                    let kept = old.map(|old| (old.clone(), (through..layout.desc.mips).map(|level| Card::common(old, &into, level, 0).unwrap()).collect()));
                    Job { handle, into, uploads, kept, since: Instant::now() }
                };
                let mut textures: Vec<Arc<Tex>> = Vec::new();
                for first in (0..5).rev() {
                    let job = job(1, first, textures.last());
                    textures.push(job.into.clone());
                    card.send(job);
                }
                card.send(job(2, 0, None));
                // (What needs nothing of the others goes with the first.)
                assert_eq!(settle(&card, &mut worker), if apart { [1, 2, 1, 1, 1, 1] } else { [1, 1, 1, 1, 1, 2] });
                assert_eq!(card.counts.lists.load(Relaxed), if apart { 5 } else { 1 });
                for (tex, first) in textures.iter().zip((0..5).rev()) {
                    for level in first..layout.desc.mips {
                        assert!(card.read(tex, &layout, level).unwrap() == painted[&(level, 0)], "level {level} of the one from {first} on, apart: {apart}");
                    }
                }
                // Nor does one that arrives while its older texture's list is recorded go along with it.
                let older = job(1, 1, Some(&textures[2]));
                card.send(job(1, 0, Some(&older.into)));
                card.send(job(3, 0, Some(&textures[3])));
                let mut jobs = vec![older];
                card.top_up(&mut Pace::default(), &mut jobs);
                assert_eq!(jobs.len(), if apart { 1 } else { 3 });
                assert_eq!(gpu.complaints(), Vec::<String>::new());
            }
        }
    }

    /// Of what is under way only that lands which the fence has reached, in order; a list takes along just as many jobs as it has room for.
    #[test]
    fn flights_land_as_far_as_the_fence_and_lists_fill_up_to_their_limits() {
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).unwrap();
        let mut worker = Worker::default();
        let key = described(3, 64, 64, 1, 1, 28);
        let tex = Tex::new(&card, &key, &tiles::layout(&key).unwrap(), 0);
        let chunk = card.room(16, true).unwrap().0;
        // (None of these is ever recorded.)
        let job = |handle, bytes| {
            let uploads = vec![Upload { chunk: chunk.clone(), parts: Vec::new(), bytes }];
            Job { handle, into: tex.clone(), uploads, kept: Some((tex.clone(), Vec::new())), since: Instant::now() }
        };
        for value in 1..=3 {
            worker.flights.push_back(Flight { value, jobs: vec![job(value, 0)], moves: Vec::new(), recorded: card.list().unwrap(), _held: Vec::new() });
        }
        let mut land = |reached| {
            let mut done = Vec::new();
            worker.land(&card, reached, &mut |d| done.extend(match d { Done::Filled(j) => Some(j.handle), Done::Failed(j) => panic!("unexpected failed upload {}", j.handle), Done::Moved(_) => None }));
            (done, worker.flights.len(), worker.idle.len())
        };
        assert_eq!(land(0), (vec![], 3, 0));
        assert_eq!(land(2), (vec![1, 2], 1, 2));
        assert_eq!(land(3), (vec![3], 0, 3));
        assert_eq!(land(3), (vec![], 0, 3), "nothing is under way");

        // The second fills the frame's bytes to the last one, the third is one too many, and one without bytes behind it does not overtake.
        let mut pace = Pace { spent: FINER_A_FRAME - 300, ..Pace::default() };
        lock(&card.pending).jobs.extend([job(1, 100), job(2, 200), job(3, 1), job(4, 0)]);
        let mut jobs = vec![job(0, 0)];
        card.top_up(&mut pace, &mut jobs);
        let left = || lock(&card.pending).jobs.iter().map(|j| j.handle).collect::<Vec<_>>();
        assert_eq!((jobs.iter().map(|j| j.handle).collect::<Vec<_>>(), left(), pace.spent), (vec![0, 1, 2], vec![3, 4], FINER_A_FRAME));
        pace.spent = 0;
        card.top_up(&mut pace, &mut jobs);
        assert_eq!((jobs.len(), left(), pace.spent), (5, vec![], 1), "it ends where the queue does");
        lock(&card.pending).jobs.push_back(job(5, (1 << 20) + 1));
        card.top_up(&mut pace, &mut jobs);
        assert_eq!((jobs.len(), left()), (5, vec![5]), "more than a list takes along");
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    fn card_with(gpu: &Gpu, opt2: bool) -> Arc<Card> {
        Card::with(&gpu.device, Options { opt2, queue: true, skip_empty: true, ..Options::new() }).unwrap()
    }

    /// What goes to the card, in which list, and what stays in which order is the same whether the search ends at a full list or not.
    #[test]
    fn a_full_list_ends_the_search_and_changes_nothing() {
        let Some(gpu) = Gpu::get() else { return };
        let cards = [false, true].map(|opt2| card_with(&gpu, opt2));
        let key = described(3, 64, 64, 1, 1, 28);
        let layout = tiles::layout(&key).unwrap();
        let mut full = 0;
        for seed in 1..60u64 {
            let runs = cards.each_ref().map(|card| {
                let chunk = card.room(16, true).unwrap().0;
                let textures: Vec<_> = (0..24).map(|_| Tex::new(card, &key, &layout, 0)).collect();
                let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
                let mut dice = |n: u64| {
                    state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                    (state >> 33) % n
                };
                for n in 0..70u32 {
                    let (handle, into, bytes) = (dice(40), textures[dice(24) as usize].clone(), dice(12) << 20);
                    let kind = dice(4);
                    // (The part says which job it was. None of this is ever recorded.)
                    let uploads = if kind == 0 { Vec::new() } else { vec![Upload { chunk: chunk.clone(), parts: vec![(n, Default::default())], bytes }] };
                    let kept = (kind > 1).then(|| (textures[0].clone(), Vec::new()));
                    card.send(Job { handle, into, uploads, kept, since: Instant::now() });
                }
                let which = |j: &Job| {
                    let into = textures.iter().position(|t| Arc::ptr_eq(t, &j.into));
                    (j.handle, into, j.uploads.first().map(|u| u.parts[0].0), j.bytes())
                };
                let (mut pace, mut lists) = (Pace::default(), Vec::new());
                let _hurry = (seed % 3 == 0).then(|| card.hurry(seed % 40));
                while !lock(&card.pending).jobs.is_empty() {
                    // (Only frames bring new bytes here, however long the test is held up.)
                    pace.since = Some(Instant::now() + Duration::from_secs(3600));
                    let go: Vec<_> = card.next(&mut pace).iter().map(which).collect();
                    let left: Vec<_> = lock(&card.pending).jobs.iter().map(which).collect();
                    if go.is_empty() {
                        card.frames.fetch_add(1, Relaxed);
                    }
                    lists.push((pace.spent, go, left));
                    assert!(lists.len() < 500, "it comes to an end");
                }
                lists
            });
            full += runs[0].iter().filter(|(_, go, left)| go.iter().map(|j| j.3).sum::<u64>() >= AT_ONCE && !left.is_empty()).count();
            assert!(runs[0] == runs[1], "seed {seed}");
        }
        assert!(full > 20, "{full} full lists");
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// Lists that go ahead of finer levels: nothing is lost or done twice, every handle's jobs keep their order, a hit stays behind what fills its
    /// texture, and what is left keeps its order. Without the option there are none.
    #[test]
    fn what_goes_ahead_never_overtakes_what_it_needs() {
        let Some(gpu) = Gpu::get() else { return };
        let key = described(3, 64, 64, 1, 1, 28);
        let layout = tiles::layout(&key).unwrap();
        let (mut lists, mut hastened) = (0, 0);
        for (seed, opt2) in (1..80u64).flat_map(|seed| [(seed, false), (seed, true)]) {
            let card = card_with(&gpu, opt2);
            let chunk = card.room(16, true).unwrap().0;
            let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
            let mut dice = |n: u64| {
                state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                (state >> 33) % n
            };
            // (As the books send them: a hit only of a texture that some job before it fills, and none is filled twice.)
            let mut filled: Vec<Arc<Tex>> = Vec::new();
            let mut sent = Vec::new();
            for n in 0..60u32 {
                let (handle, kind) = (dice(30), dice(4));
                let hit = kind == 0 && !filled.is_empty();
                let into = if hit { filled[dice(filled.len() as u64) as usize].clone() } else { Tex::new(&card, &key, &layout, 0) };
                let uploads = if hit { Vec::new() } else { vec![Upload { chunk: chunk.clone(), parts: vec![(n, Default::default())], bytes: (1 + dice(12)) << 20 }] };
                let kept = (!hit && kind > 1).then(|| (into.clone(), Vec::new()));
                if !hit {
                    filled.push(into.clone());
                }
                // (The number of a job is the moment it began.)
                let since = Instant::now() + Duration::from_secs(n.into());
                sent.push((handle, Arc::as_ptr(&into), hit, kept.is_none(), since));
                card.send(Job { handle, into, uploads, kept, since });
            }
            let hurried = (seed % 3 == 0).then(|| seed % 30);
            let _hurry = hurried.map(|h| card.hurry(h));
            let of = |j: &Job| sent.iter().position(|s| s.4 == j.since).unwrap();
            let mut order = Vec::new();
            let mut pace = Pace::default();
            while !lock(&card.pending).jobs.is_empty() {
                let list = card.ahead(&mut pace);
                assert!(opt2 || list.is_empty());
                lists += usize::from(!list.is_empty());
                for j in &list {
                    // (Whoever fills what a waited for hit shows is waited for as well.)
                    let asked = sent[of(j)].3 || pace.hurried.contains(&j.handle);
                    assert!(asked, "seed {seed}: finer levels nobody waits for go ahead");
                    hastened += usize::from(!sent[of(j)].3);
                }
                assert!(list.iter().map(Job::bytes).sum::<u64>() < AT_ONCE + (13 << 20));
                order.extend(list.iter().map(of));
                assert!(lock(&card.pending).jobs.iter().map(of).is_sorted(), "seed {seed}");
                order.extend(card.next(&mut pace).iter().map(of));
                assert!(lock(&card.pending).jobs.iter().map(of).is_sorted(), "seed {seed}");
                card.frames.fetch_add(1, Relaxed);
            }
            let mut place = vec![usize::MAX; sent.len()];
            for (at, &n) in order.iter().enumerate() {
                assert_eq!(std::mem::replace(&mut place[n], at), usize::MAX, "seed {seed}: twice");
            }
            assert_eq!(order.len(), sent.len(), "seed {seed}");
            for (n, job) in sent.iter().enumerate() {
                for (before, other) in sent[..n].iter().enumerate() {
                    let needs = other.0 == job.0 || job.2 && !other.2 && other.1 == job.1;
                    assert!(!needs || place[before] < place[n], "seed {seed}: {n} overtook {before}");
                }
            }
        }
        assert!(lists > 50 && hastened > 0, "{lists} lists, {hastened} waited for");
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// The worker sends such a list first, and then the finer levels in the same turn; a little that is ahead is not worth a list.
    #[test]
    fn a_first_view_has_its_own_list_only_ahead_of_much() {
        let Some(gpu) = Gpu::get() else { return };
        // (A MiB each.)
        let key = described(3, 512, 512, 1, 1, 28);
        let layout = tiles::layout(&key).unwrap();
        for (opt2, finer, want) in [(true, 5u64, &[&[9][..], &[1, 2, 3, 4, 5]][..]), (true, 3, &[&[1, 2, 3, 9]]), (false, 5, &[&[1, 2, 3, 4, 5, 9]])] {
            let card = card_with(&gpu, opt2);
            let mut worker = Worker::default();
            let job = |handle, kept| {
                let into = Tex::new(&card, &key, &layout, 0);
                let uploads = vec![card.blank(&into, &layout, &[(0, 0)]).unwrap()];
                Job { handle, into, uploads, kept, since: Instant::now() }
            };
            let old = Tex::new(&card, &key, &layout, 0);
            (1..=finer).for_each(|n| card.send(job(n, Some((old.clone(), Vec::new())))));
            card.send(job(9, None));
            assert_eq!(settle(&card, &mut worker), want.concat());
            assert_eq!(card.counts.lists.load(Relaxed), want.len() as u64);
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// Threads that need rooms at once never share a byte, make no more buffers than before, and need none of the locks the maker of one keeps.
    #[test]
    fn room_for_rows_grows_without_holding_up_the_others() {
        let Some(gpu) = Gpu::get() else { return };
        for opt2 in [false, true] {
            let card = card_with(&gpu, opt2);
            const BYTES: u64 = 3 << 20;
            let barrier = std::sync::Barrier::new(8);
            let mut all: Vec<(Arc<Chunk>, u64)> = std::thread::scope(|scope| {
                let threads: Vec<_> = (0..8)
                    .map(|_| {
                        scope.spawn(|| {
                            barrier.wait();
                            (0..5).map(|_| card.room(BYTES, true).unwrap()).collect::<Vec<_>>()
                        })
                    })
                    .collect();
                threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
            });
            all.sort_by_key(|(c, at)| (c.cpu, *at));
            for two in all.windows(2) {
                assert!(two[0].0.cpu != two[1].0.cpu || two[0].1 + BYTES <= two[1].1, "opt2 {opt2}");
            }
            // Five in each buffer of 16 MiB.
            assert_eq!(lock(&card.room).all.len(), 8, "opt2 {opt2}");
            // What is free again is used again, the last one too.
            drop(all);
            (0..40).for_each(|_| drop(card.room(BYTES, true).unwrap()));
            assert_eq!(lock(&card.room).all.len(), 8, "opt2 {opt2}");
            let card = card_with(&gpu, opt2);
            (0..40).for_each(|_| drop(card.room(BYTES, true).unwrap()));
            assert_eq!(lock(&card.room).all.len(), 1, "opt2 {opt2}");
        }
        // While somebody makes one, what fits into the last goes on.
        let card = card_with(&gpu, true);
        let first = card.room(7 << 20, true).unwrap();
        let making = lock(&card.widen);
        std::thread::scope(|scope| {
            let large = scope.spawn(|| {
                let a = card.room(8 << 20, true).unwrap();
                card.room(8 << 20, true).map(|b| (a, b)).unwrap()
            });
            let small = scope.spawn(|| card.room(1 << 20, true).unwrap());
            let small = small.join().unwrap();
            assert!(Arc::ptr_eq(&small.0, &first.0) || small.1 > 0);
            drop(making);
            large.join().unwrap();
        });
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// Somebody who looks whether the card is busy does not wait for a list that is being sent.
    #[test]
    fn a_list_being_sent_counts_as_work_and_is_not_waited_for() {
        let Some(gpu) = Gpu::get() else { return };
        let card = card_with(&gpu, true);
        assert!(!card.busy());
        let sending = lock(&card.sent);
        std::thread::scope(|scope| assert!(scope.spawn(|| card.busy()).join().unwrap()));
        drop(sending);
        assert!(!card.busy());
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn places_given_back_together_leave_the_heaps_as_one_by_one() {
        let Some(gpu) = Gpu::get() else { return };
        let key = described(3, 128, 128, 1, 8, 28);
        let layout = tiles::layout(&key).unwrap();
        let after = [false, true].map(|opt2| {
            let card = card_with(&gpu, opt2);
            let textures: Vec<_> = (0..3 * GIVEN + 5).map(|_| Tex::new(&card, &key, &layout, 0)).collect();
            assert!(textures.iter().all(|t| t.there().is_some()));
            let kept: Vec<_> = textures.into_iter().enumerate().filter(|(n, _)| n % 7 == 3).map(|(_, t)| t).collect();
            Worker::collect(&card);
            assert!(lock(&card.graves).is_empty());
            let state: Vec<_> = lock(&card.heaps).all.iter().flatten().flatten().map(|h| (h.used, h.stretches.free.clone(), h.stretches.longest, h.of.len(), h.empty.is_some())).collect();
            let counts = (card.counts.alive.load(Relaxed), card.counts.alive_bytes.load(Relaxed));
            assert_eq!(counts.0, kept.len() as u64);
            let first = lock(&card.heaps).first;
            drop(kept);
            Worker::collect(&card);
            let (all, free) = card.memory();
            assert_eq!((all, card.counts.alive_bytes.load(Relaxed)), (free, 0));
            (state, counts, first)
        });
        assert!(after[0] == after[1], "{after:?}");
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn a_heap_moves_during_streaming_only_for_severe_holes_and_calmly_after_a_rebound() {
        const MIB: u64 = 1 << 20;
        let of = |all: u64, free: u64, closing| Holes { all: all * MIB, free: free * MIB, closing, heap: HEAP[1] };
        // Enough holes to go on, not enough while textures stream in.
        assert!(of(1000, 200, 0).may_move(false, true, true, CALM) && !of(1000, 200, 0).may_move(true, true, true, CALM));
        assert!(of(768, 256, 0).may_move(true, true, true, CALM) && of(768, 256, 0).may_move(true, false, false, CALM));
        // Three at once where memory is short, one after a rebound, and that only for as many holes as ordinarily.
        assert!(of(768, 256, 2).may_move(true, true, true, CALM) && !of(768, 256, 3).may_move(true, true, true, CALM));
        assert!(of(768, 256, 0).may_move(true, true, true, BURST_QUIET) && !of(768, 256, 1).may_move(true, true, true, BURST_QUIET));
        assert!(of(320, 48, 0).may_move(false, true, true, CALM) && !of(320, 48, 0).may_move(false, true, true, BURST_QUIET));
    }

    #[test]
    fn severe_holes_are_moved_out_of_while_textures_stream_in() {
        let Some(gpu) = required_gpu() else { return };
        let card = Card::new(&gpu.device).unwrap();
        let take = |part| card.take(1, HEAP[1] / 8 * part, &Weak::new(), false, None).unwrap().unwrap().1;
        // Ten heaps, an eighth of each in use: 280 of 320 MiB are holes.
        let all: Vec<_> = (0..10).map(|_| (take(1), take(7))).collect();
        all[1..].iter().for_each(|&(_, large)| card.give(large));
        card.choose(true, true);
        assert!(lock(&card.moves).is_empty(), "252 MiB are not severe yet");
        card.give(all[0].1);
        card.choose(true, true);
        assert_eq!(lock(&card.moves).len(), 1);
        assert_eq!(lock(&card.heaps).all[1].iter().flatten().filter(|h| h.closing.is_some()).count(), 1);
    }

    #[test]
    fn severe_holes_allows_compaction_during_streaming() {
        const MIB: u64 = 1 << 20;
        assert!(!severe_holes(1000 * MIB, 100 * MIB));
        assert!(!severe_holes(500 * MIB, 200 * MIB));
        assert!(severe_holes(2640 * MIB, 949 * MIB));
        assert!(severe_holes(768 * MIB, 256 * MIB));
        assert!(!severe_holes(768 * MIB, 255 * MIB));
        assert!(!severe_holes(769 * MIB, 256 * MIB));
    }

    /// Textures of the kinds there are in the files: filled by the copying queue in the layout they stay in, with levels of an older one, read back
    /// byte for byte, and their memory dealt out again; and the debug layer has nothing to say.
    #[test]
    fn textures_are_filled_and_read_back_as_they_were_painted() {
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).expect("a card");
        let mut worker = Worker::default();
        for (n, k) in [
            described(3, 512, 256, 1, 10, 98),
            described(3, 256, 256, 3, 9, 71),
            described(3, 60, 36, 1, 1, 28),
            described(3, 128, 128, 6, 8, 95),
            described(4, 64, 64, 32, 7, 28),
            described(3, 2048, 2048, 1, 12, 98),
        ]
        .into_iter()
        .enumerate()
        {
            let l = tiles::layout(&k).expect("a layout");
            let (tiled, painted) = painted(&l, 77 + n as u32);
            let read = Read { bytes: &tiled, offset: 0, image: &l, shift: 0 };
            // The levels from 2 on by themselves (of what has as many), then all, for which those are taken over.
            let first = if l.desc.mips > 4 && !tiles::volume(&l) { 2 } else { 0 };
            let old = Tex::new(&card, &k, &l, first);
            let (upload, done) = card.lay(&old, &read, &read.pieces((first, l.desc.mips)).0).expect("room");
            assert_eq!(done.len() as u32, (l.desc.mips - first) * tiles::slices(&l));
            let now = Instant::now();
            card.send(Job { handle: 1, into: old.clone(), uploads: vec![upload], kept: None, since: now });
            let new = Tex::new(&card, &k, &l, 0);
            let kept: Vec<(u32, u32)> = (first..l.desc.mips).flat_map(|m| (0..tiles::slices(&l)).map(move |s| (m, s))).filter_map(|(m, s)| Card::common(&old, &new, m, s)).collect();
            let uploads = if first > 0 { vec![card.lay(&new, &read, &read.pieces((0, first)).0).expect("room").0] } else { Vec::new() };
            card.send(Job { handle: 2, into: new.clone(), uploads, kept: Some((old.clone(), kept)), since: now });
            let _hurry = card.hurry(2);
            assert_eq!(settle(&card, &mut worker), [1, 2]);
            for level in 0..l.desc.mips {
                let want: Vec<u8> = (0..tiles::slices(&l)).flat_map(|s| painted[&(level, s)].clone()).collect();
                assert_eq!(card.read(&new, &l, level).expect("read"), want, "level {level} of {k:?}");
                assert_eq!(card.read(&old, &l, level), (level >= first).then_some(want), "level {level} of the older one");
            }
            // Views, with the file's levels.
            let mut view = [0u32; 10];
            (view[1], view[2], view[4], view[5]) = (if tiles::volume(&l) { 8 } else { 4 }, 0x1688, 1, l.desc.mips - 1);
            if l.desc.mips > 1 {
                let w = old.view(Some(&view)).expect("a view");
                assert_eq!((w[0], w[4], w[5]), (k[8], 1u32.max(first) - first, l.desc.mips - first.max(1)));
            }
            assert!(new.view(None).is_some());
            view[1] = if tiles::volume(&l) { 4 } else { 8 };
            assert!(new.view(Some(&view)).is_none(), "other dimensions");
            view[1] = 9;
            assert_eq!(new.view(Some(&view)).is_some(), l.slices == 6 && !tiles::volume(&l), "a cube");
        }
        println!("{}", card.line());
        let (all, _) = card.memory();
        settle(&card, &mut worker);
        assert_eq!(card.memory(), (all, all), "all of it is free again");
        // (Four of the older ones were asked for the two levels they do not have.)
        assert_eq!((gpu.complaints(), card.counts.failed.load(Relaxed)), (Vec::new(), 4 * 2), "{:?}", lock(&card.failures));
        println!("{:?}", card.budget());
    }

    /// With no room left on the card textures go beside it, and come back when there is room; they are the same everywhere.
    #[test]
    fn what_the_card_has_no_room_for_lies_beside_it() {
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).expect("a card");
        let mut worker = Worker::default();
        let k = described(3, 1024, 1024, 1, 11, 98);
        let l = tiles::layout(&k).expect("a layout");
        let (tiled, painted) = painted(&l, 5);
        let read = Read { bytes: &tiled, offset: 0, image: &l, shift: 0 };
        let mut textures = Vec::new();
        let mut fill = |worker: &mut Worker, n: u64| {
            let t = Tex::new(&card, &k, &l, 0);
            let upload = card.lay(&t, &read, &read.pieces((0, l.desc.mips)).0).expect("room").0;
            card.send(Job { handle: n, into: t.clone(), uploads: vec![upload], kept: None, since: Instant::now() });
            settle(&card, worker);
            textures.push(t);
        };
        limit::set_beside(true);
        card.left.store(i64::MAX, Relaxed);
        fill(&mut worker, 0);
        assert_eq!((card.memory().0, card.memory_beside().0), (HEAP[1], 0));
        // (What is free of a heap on the card is taken first.)
        card.left.store(0, Relaxed);
        (1..40).for_each(|n| fill(&mut worker, n));
        assert_eq!(card.memory().0, HEAP[1]);
        assert!(card.memory_beside().0 >= HEAP[1], "{}", card.line());
        // More than the card is to have: what is left there goes as well.
        card.left.store(-1, Relaxed);
        let mut until = |so: &dyn Fn() -> bool| {
            let began = Instant::now();
            while !so() && began.elapsed() < Duration::from_secs(5) {
                worker.turn(&card, &mut |_| ());
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(so(), "{}", card.line());
        };
        until(&|| card.memory().0 == 0);
        for t in &textures {
            assert_eq!(card.read(t, &l, 0).expect("read"), painted[&(0, 0)]);
        }
        // Room again.
        card.left.store(1 << 40, Relaxed);
        until(&|| card.memory_beside().0 == 0);
        limit::set_beside(false);
        for t in &textures {
            assert_eq!(card.read(t, &l, 0).expect("read"), painted[&(0, 0)]);
        }
        assert_eq!((gpu.complaints(), card.counts.failed.load(Relaxed)), (Vec::new(), 0), "{:?}", lock(&card.failures));
    }

    /// Many textures, most of which go again: those that are left move together, are the same as before, and the memory goes back.
    #[test]
    fn what_is_left_in_many_heaps_moves_into_few() {
        let Some(gpu) = required_gpu() else { return };
        let card = Card::new(&gpu.device).expect("a card");
        let mut worker = Worker::default();
        let kinds = [described(3, 1024, 1024, 1, 11, 98), described(3, 128, 128, 1, 8, 28)];
        let mut all = Vec::new();
        for n in 0..960u32 {
            let k = kinds[usize::from(n >= 160)];
            let l = tiles::layout(&k).expect("a layout");
            let t = Tex::new(&card, &k, &l, 0);
            // (A few are looked into later.)
            let shown = n % 40 == 7;
            let mut painted_ = BTreeMap::new();
            let mut uploads = Vec::new();
            if shown {
                let (tiled, pieces) = painted(&l, n);
                let read = Read { bytes: &tiled, offset: 0, image: &l, shift: 0 };
                uploads.push(card.lay(&t, &read, &read.pieces((0, l.desc.mips)).0).expect("room").0);
                painted_ = pieces;
            }
            card.send(Job { handle: u64::from(n), into: t.clone(), uploads, kept: None, since: Instant::now() });
            all.push((t, l, painted_));
        }
        settle(&card, &mut worker);
        let (before, _) = card.memory();
        let was: Vec<Arc<Made>> = all.iter().filter(|(.., p)| !p.is_empty()).filter_map(|(t, ..)| t.there()).collect();
        // One of eight stays, among them those that are looked into.
        let mut n = 0;
        all.retain(|(.., p)| {
            n += 1;
            n % 8 == 0 || !p.is_empty()
        });
        let began = Instant::now();
        let mut moved = 0;
        while began.elapsed() < Duration::from_secs(8) {
            worker.turn(&card, &mut |d| moved += usize::from(matches!(d, Done::Moved(_))));
            worker.wait(&card);
            // (What was shown is held for some frames in the game.)
            let (all, free) = card.memory();
            if was.is_empty() && all < before / 3 && free < all / 2 {
                break;
            }
            if began.elapsed() > Duration::from_secs(1) && !was.is_empty() {
                break;
            }
        }
        drop(was);
        while began.elapsed() < Duration::from_secs(8) && card.memory().0 >= before / 3 {
            worker.turn(&card, &mut |d| moved += usize::from(matches!(d, Done::Moved(_))));
            worker.wait(&card);
        }
        println!("{} -> {} MiB, {moved} moved: {}", before >> 20, card.memory().0 >> 20, card.line());
        assert!(moved > 20 && card.memory().0 < before / 3, "{}", card.line());
        settle(&card, &mut worker);
        for (t, l, pieces) in all.iter().filter(|(.., p)| !p.is_empty()) {
            for level in 0..l.desc.mips {
                assert!(card.read(t, l, level).expect("read") == pieces[&(level, 0)], "level {level}");
            }
        }
        assert_eq!((gpu.complaints(), card.counts.failed.load(Relaxed)), (Vec::new(), 0));
    }

    /// While one plays something is always on its way, so what a rush of loading took has to go without a pause.
    #[test]
    fn buffers_of_a_rush_go_back_while_others_are_in_use() {
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).expect("the card");
        let count = || lock(&card.room).all.len();
        let one = || card.room(CHUNK / 2, false).expect("room").0;
        let rush: Vec<_> = (0..12).map(|_| one()).collect();
        assert_eq!(count(), 6);
        // The rush is over: they stay for a while, in case there is another.
        drop(rush);
        Worker::default().tidy(&card);
        assert_eq!(count(), 6);
        let long_ago = || lock(&card.room).all.iter().for_each(|c| *lock(&c.taken) -= CHUNK_RESTS);
        long_ago();
        // Something goes on being loaded, and somebody holds one of the last.
        let held = lock(&card.room).all[4].clone();
        let busy = [one(), one(), one()];
        Worker::default().tidy(&card);
        assert!(count() == 3 && lock(&card.room).all.iter().any(|c| Arc::ptr_eq(c, &held)));
        drop((held, busy));
        long_ago();
        Worker::default().tidy(&card);
        assert_eq!(count(), CHUNKS_KEPT);
    }

    /// Of an sRGB texture and one without a kind of numbers, views of every kind its bits are read as.
    #[test]
    fn a_texture_shows_as_any_of_its_family() {
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).expect("a card");
        for (format, views, not) in [(99, vec![98, 99, 0], 71), (70, vec![71, 72], 0), (29, vec![28, 29, 30], 24)] {
            let k = described(3, 64, 64, 1, 7, format);
            let t = Tex::new(&card, &k, &tiles::layout(&k).expect("a layout"), 1);
            let made = t.there().expect("a texture");
            let heap: ID3D12DescriptorHeap = {
                let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 1, ..Default::default() };
                // SAFETY: a plain creation.
                unsafe { gpu.device.CreateDescriptorHeap(&desc) }.expect("a heap")
            };
            let view = |f: u32| t.view(Some(&[f, 4, 0x1688, 0, 0, 7, 0, 0, 0, 0]));
            for f in views {
                let w = view(f).unwrap_or_else(|| panic!("{format} as {f}"));
                assert_eq!((w[4], w[5]), (0, 6));
                let desc = super::super::textures::as_desc::<D3D12_SHADER_RESOURCE_VIEW_DESC, 10>(&w);
                // SAFETY: a view of a live texture in a heap of ours.
                unsafe { gpu.device.CreateShaderResourceView(&made.resource, Some(&desc), heap.GetCPUDescriptorHandleForHeapStart()) };
            }
            assert!(view(not).is_none(), "{format} as {not}");
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn fetch_back_respects_beside_reserve_and_aborts_when_room_drops() {
        let at = Instant::now();
        let room = 8 << 30;
        let outside = OUTSIDE + (16 << 20);
        let sample = Some(super::super::strayed::Sample { bytes: outside, at, valid_since: at });
        let step = |state, used, beside| fetch_back_step(state, 0, sample, Some((room, used)), beside, at);
        // 512 MiB free passes ROOM (384 MiB) but fails limit::left >= HEAP[1] when beside is enabled.
        let tight_used = room - (512 << 20);
        assert!(step(Back::No, tight_used, false).is_some_and(|(s, _)| matches!(s, Back::Wanted(_))));
        assert!(step(Back::No, tight_used, true).is_some_and(|(s, _)| matches!(s, Back::No)));
        let moving = Back::Moving(at, outside);
        assert!(step(moving, tight_used, true).is_some_and(|(s, left)| matches!(s, Back::No) && left == outside));
        assert!(step(moving, room - HEAP[1] + 1, false).is_some_and(|(s, left)| matches!(s, Back::No) && left == outside));
        assert!(step(moving, room - (2 << 30), true).is_none());
    }

    #[test]
    fn fetch_back_refuses_while_the_governor_is_tight_or_short_of_headroom() {
        let at = Instant::now();
        let (room, used) = (14 << 30, 12 << 30);
        let sample = Some(super::super::strayed::Sample { bytes: OUTSIDE, at, valid_since: at });
        let moves = |state, tight, target| {
            let budget = governed_budget(Some((room, used)), tight, target);
            fetch_back_step(state, 0, sample, budget, false, at).map(|(s, _)| s)
        };
        assert!(matches!(moves(Back::No, false, u64::MAX), Some(Back::Wanted(_))));
        assert!(matches!(moves(Back::No, false, used + ROOM), Some(Back::Wanted(_))));
        for (tight, target) in [(true, u64::MAX), (false, used + ROOM - 1)] {
            assert!(matches!(moves(Back::No, tight, target), Some(Back::No)));
            assert!(matches!(moves(Back::Wanted(at), tight, target), Some(Back::No)));
        }
        // A recovery under way stops as well.
        assert!(matches!(moves(Back::Moving(at, OUTSIDE), true, u64::MAX), Some(Back::No)));
        assert!(matches!(moves(Back::Moving(at, OUTSIDE), false, used), Some(Back::No)));
    }

    #[test]
    fn stale_memory_cannot_complete_the_recovery_grace_period() {
        let since = Instant::now();
        let at = since + STEADY;
        let room = 8 << 30;
        let stale = Some(super::super::strayed::Sample { bytes: OUTSIDE, at: since, valid_since: since });
        let result = fetch_back_step(Back::Wanted(since), 0, stale, Some((room, room - ROOM)), false, at);
        assert!(result.is_some_and(|(s, _)| matches!(s, Back::No)));
    }

    #[test]
    fn recovery_wait_restarts_after_an_unobserved_sampling_gap() {
        let since = Instant::now();
        let at = since + STEADY;
        let room = 8 << 30;
        let recovered = Some(super::super::strayed::Sample { bytes: OUTSIDE, at, valid_since: at - Duration::from_secs(1) });
        let result = fetch_back_step(Back::Wanted(since), 0, recovered, Some((room, room - ROOM)), false, at);
        assert!(result.is_some_and(|(s, _)| matches!(s, Back::Wanted(t) if t == at)));
    }

    #[test]
    fn missing_budget_interrupts_the_recovery_grace_period() {
        let at = Instant::now();
        let sample = Some(super::super::strayed::Sample { bytes: OUTSIDE, at, valid_since: at });
        let result = fetch_back_step(Back::Wanted(at), 0, sample, None, false, at);
        assert!(result.is_some_and(|(s, _)| matches!(s, Back::No)));
    }

    #[test]
    fn continuous_valid_memory_starts_recovery_after_ten_seconds() {
        let since = Instant::now();
        let room = 8 << 30;
        let sample = |at| Some(super::super::strayed::Sample { bytes: OUTSIDE, at, valid_since: since });
        let before = since + STEADY - Duration::from_millis(1);
        assert!(fetch_back_step(Back::Wanted(since), 0, sample(before), Some((room, room - ROOM)), false, before).is_none());
        let at = since + STEADY;
        assert!(fetch_back_step(Back::Wanted(since), 0, sample(at), Some((room, room - ROOM)), false, at)
            .is_some_and(|(s, _)| matches!(s, Back::Moving(t, _) if t == at)));
    }

    #[test]
    fn old_recovery_queue_items_cannot_start_when_readings_fail_or_a_new_campaign_begins() {
        let since = Instant::now();
        let at = since + Duration::from_secs(1);
        let outside = OUTSIDE + (16 << 20);
        let moving = Back::Moving(since, outside);
        let valid = Some(super::super::strayed::Sample { bytes: outside, at, valid_since: since });
        let recovered = Some(super::super::strayed::Sample { bytes: outside, at, valid_since: at });
        assert!(Move::Recovery(since).valid_for(live_recovery(moving, valid, at)));
        assert!(!Move::Recovery(since).valid_for(live_recovery(moving, None, at)));
        assert!(!Move::Recovery(since).valid_for(live_recovery(moving, recovered, at)));
        assert!(!Move::Recovery(since).valid_for(Some(at)));
        assert!(Move::Turn.valid_for(None));
        assert!(Move::Fragment.valid_for(None));
        assert!(Move::OnlyFree.valid_for(None));
        let stayed = 16 << 20;
        assert!(fetch_back_step(moving, stayed, recovered, Some((8 << 30, 0)), false, at)
            .is_some_and(|(s, bytes)| matches!(s, Back::No) && bytes == stayed));
        assert!(fetch_back_step(moving, stayed, valid, None, false, at)
            .is_some_and(|(s, bytes)| matches!(s, Back::No) && bytes == stayed));
    }

    #[test]
    fn prepared_recovery_moves_must_still_be_current_at_admission() {
        let since = Instant::now();
        let at = since + Duration::from_secs(1);
        let outside = OUTSIDE;
        let moving = Back::Moving(since, outside);
        let valid = Some(super::super::strayed::Sample { bytes: outside, at, valid_since: since });
        let prepared = [Move::Recovery(since), Move::Turn];
        assert!(prepared[0].valid_for(live_recovery(moving, valid, at)));
        let admitted: Vec<_> = prepared.into_iter().filter(|kind| kind.valid_for(live_recovery(moving, None, at))).collect();
        assert!(admitted.len() == 1 && admitted[0] == Move::Turn);
        let newer = Back::Moving(at, outside);
        let fresh = Some(super::super::strayed::Sample { bytes: outside, at, valid_since: at });
        assert!(!prepared[0].valid_for(live_recovery(newer, fresh, at)));
        assert!(finish_recovery(newer, since, at).is_none());
        assert!(finish_recovery(newer, at, at).is_some_and(|s| matches!(s, Back::Over(t, n) if t == at && n == outside)));
    }
}

fn finish_recovery(now: Back, campaign: Instant, at: Instant) -> Option<Back> {
    if let Back::Moving(since, outside) = now && since == campaign {
        Some(Back::Over(at, outside))
    } else {
        None
    }
}

fn live_recovery(now: Back, sample: Option<super::strayed::Sample>, at: Instant) -> Option<Instant> {
    if let Back::Moving(since, _) = now
        && sample.is_some_and(|s| s.fresh(at) && s.valid_since <= since)
    {
        Some(since)
    } else {
        None
    }
}

/// The budget recovery may go by under the memory governor: none of it while the governor is tight, and never more than its cache may take.
/// (Without a governor, or with one that only watches, it is not tight and its target is `u64::MAX`.)
fn governed_budget(budget: Option<(u64, u64)>, tight: bool, cache_target: u64) -> Option<(u64, u64)> {
    budget.map(|(room, used)| (if tight { 0 } else { room.min(cache_target) }, used))
}

fn fetch_back_step(
    now: Back, stayed: u64, sample: Option<super::strayed::Sample>, budget: Option<(u64, u64)>, beside: bool, at: Instant,
) -> Option<(Back, u64)> {
    let Some((sample, (room, used))) = sample.filter(|s| s.fresh(at)).zip(budget) else {
        return match now {
            Back::Wanted(_) | Back::Moving(_, _) => Some((Back::No, stayed)),
            _ => None,
        };
    };
    let outside = sample.bytes;
    // Keep the existing conservative recovery margin even during the 16 MiB allocation experiment.
    let has_left = !beside || limit::left([used, room]) >= HEAP[1] as i64;
    let wanted = |stayed: u64| outside >= stayed + OUTSIDE && used + ROOM <= room && has_left;
    let abort = used + HEAP[1] > room || !has_left;
    let next = match now {
        Back::No if wanted(stayed) => (Back::Wanted(at), stayed),
        Back::No => (Back::No, stayed.min(outside)),
        Back::Wanted(_) if !wanted(stayed) => (Back::No, stayed),
        Back::Wanted(since) if sample.valid_since > since => (Back::Wanted(at), stayed),
        Back::Wanted(since) if at.saturating_duration_since(since) >= STEADY => (Back::Moving(at, outside), stayed),
        Back::Moving(since, _) if sample.valid_since > since => (Back::No, stayed),
        Back::Moving(_, _) if abort => (Back::No, outside),
        Back::Over(ended, _) if at.saturating_duration_since(ended) >= STEADY => (Back::No, outside),
        _ => return None,
    };
    Some(next)
}

/// Small textures that take over one of the same shape ([`Shelf`], `LARP_PC_FILES_CARD_OPT`).
#[cfg(test)]
mod spare_tests {
    use super::super::files_tiles::tests::{described, painted};
    use super::super::testgpu::Gpu;
    use super::*;

    fn card(gpu: &Gpu, spares: bool) -> Arc<Card> {
        limit::Pressure::Normal.publish();
        Card::with(&gpu.device, Options { spares, new_budget: None, ..Options::new() }).unwrap()
    }

    fn small(card: &Arc<Card>, n: u32, format: u32) -> Arc<Tex> {
        let key = described(3, n, n, 1, 5, format);
        let t = Tex::new(card, &key, &tiles::layout(&key).unwrap(), 0);
        assert!(t.there().is_some());
        t
    }

    fn lies(t: &Tex) -> (usize, Place) {
        let made = t.there().unwrap();
        (made.resource.as_raw() as usize, made.place)
    }

    fn on_the_shelf(card: &Card) -> usize {
        let shelf = lock(&card.shelf);
        assert_eq!(shelf.bytes, card.spared.load(Relaxed));
        assert_eq!(shelf.bytes, shelf.all.values().map(|(_, bytes, _, _)| bytes).sum::<u64>());
        assert_eq!(shelf.all.len(), shelf.of.values().map(Vec::len).sum::<usize>());
        shelf.all.len()
    }

    /// Everything went back to the heaps, and the books say so.
    fn all_is_free(card: &Card) {
        assert_eq!(on_the_shelf(card), 0);
        let (all, free) = card.memory();
        assert_eq!(all, free);
        assert_eq!((card.counts.alive.load(Relaxed), card.counts.alive_bytes.load(Relaxed)), (0, 0));
        assert!(lock(&card.heaps).all.iter().flatten().flatten().all(|h| h.of.is_empty()));
    }

    #[test]
    fn a_shelf_gives_the_latest_of_exactly_that_shape_and_lets_the_oldest_go() {
        let shape = |width, mips| Shape { dimension: 3, format: 98, width, height: 64, depth: 1, mips };
        let (now, mut gone) = (Instant::now(), Vec::new());
        let mut s = Shelf::<u32>::default();
        for n in 0..4 {
            s.put(shape(64, 7), 8 << 10, now, n, &mut gone);
        }
        s.put(shape(64, 6), 8 << 10, now, 9, &mut gone);
        assert_eq!([s.take(&shape(128, 7)), s.take(&Shape { format: 71, ..shape(64, 7) }), s.take(&Shape { dimension: 4, ..shape(64, 7) })], [None; 3]);
        assert_eq!([s.take(&shape(64, 7)), s.take(&shape(64, 6)), s.take(&shape(64, 6)), s.take(&shape(64, 7))], [Some(3), Some(9), None, Some(2)]);
        assert_eq!((s.bytes, s.oldest(), s.oldest(), s.oldest(), s.bytes), (16 << 10, Some(0), Some(1), None, 0));

        // No more than so many bytes, and no more than so many.
        for (bytes, most) in [(SPARE_MOST, (SPARE_BYTES / SPARE_MOST) as usize), (4 << 10, SPARES)] {
            for n in 0..most as u32 + 3 {
                s.put(shape(64 + u64::from(n % 5), 7), bytes, now, n, &mut gone);
            }
            assert_eq!((s.all.len(), s.bytes, std::mem::take(&mut gone)), (most, most as u64 * bytes, vec![0, 1, 2]));
            s.remove(|n| n % 2 == 0, &mut gone);
            assert!(gone.iter().all(|n| n % 2 == 0) && s.all.values().all(|(_, _, _, n)| n % 2 == 1));
            s.remove(|_| true, &mut gone);
            assert_eq!((s.all.len(), s.bytes, std::mem::take(&mut gone).len()), (0, 0, most));
        }

        // Those that nobody wanted go in their time, the others stay.
        s.put(shape(64, 7), 1, now, 1, &mut gone);
        s.put(shape(64, 7), 1, now + SPARE_RESTS / 2, 2, &mut gone);
        s.rested(now + SPARE_RESTS - Duration::from_nanos(1), &mut gone);
        assert!(gone.is_empty());
        s.rested(now + SPARE_RESTS, &mut gone);
        assert_eq!((gone, s.take(&shape(64, 7)), s.take(&shape(64, 7))), (vec![1], Some(2), None));
    }

    #[test]
    fn a_small_texture_takes_over_one_of_its_shape_that_nobody_has() {
        let Some(gpu) = Gpu::get() else { return };
        for spares in [false, true] {
            let card = card(&gpu, spares);
            let (first, neighbour) = (small(&card, 64, 98), small(&card, 64, 98));
            let (was, other) = (lies(&first), lies(&neighbour));
            // Somebody shows it still: a new one is another one.
            let shown = first.there().unwrap();
            drop(first);
            Worker::collect(&card);
            let beside = small(&card, 64, 98);
            assert_ne!(lies(&beside), was);
            drop(shown);
            Worker::collect(&card);
            assert_eq!(on_the_shelf(&card), usize::from(spares));
            // Other shapes do not get it.
            let others = [small(&card, 64, 71), small(&card, 128, 98)];
            assert_eq!(card.counts.again.load(Relaxed), 0);
            let next = small(&card, 64, 98);
            assert_eq!(card.counts.again.load(Relaxed), u64::from(spares));
            if spares {
                assert_eq!(lies(&next), was);
            }
            // The heap knows whose place it is now, so that it can move him.
            let place = lies(&next).1;
            let its = lock(&card.heaps).all[place.kind][place.heap].as_ref().unwrap().of[&place.at].upgrade().unwrap();
            assert!(Arc::ptr_eq(&its, &next));
            assert_eq!(lies(&neighbour), other);
            assert_eq!(card.counts.alive.load(Relaxed), 5);
            drop((its, next, neighbour, beside, others));
            Worker::collect(&card);
            card.empties();
            all_is_free(&card);
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// Each has its own bytes in every level, whoever had the texture before; and a list that is on its way still has what it copies.
    #[test]
    fn what_a_texture_had_before_is_never_seen() {
        let Some(gpu) = Gpu::get() else { return };
        let card = card(&gpu, true);
        let mut worker = Worker::default();
        let shapes = [described(3, 64, 64, 1, 7, 98), described(3, 128, 64, 1, 5, 71), described(3, 32, 32, 6, 6, 98), described(3, 60, 36, 1, 1, 28)];
        let mut last: Vec<(Arc<Tex>, Layout, BTreeMap<(u32, u32), Vec<u8>>)> = Vec::new();
        for round in 0..6u32 {
            let before = std::mem::take(&mut last);
            for (tex, layout, painted) in &before {
                for level in 0..layout.desc.mips {
                    let want: Vec<u8> = (0..tiles::slices(layout)).flat_map(|s| painted[&(level, s)].clone()).collect();
                    assert_eq!(card.read(tex, layout, level).unwrap(), want, "level {level} of {:?} in round {round}", tex.desc);
                }
            }
            drop(before);
            for (n, key) in shapes.iter().enumerate() {
                let layout = tiles::layout(key).unwrap();
                let (tiled, painted) = painted(&layout, round * 16 + n as u32);
                let read = Read { bytes: &tiled, offset: 0, image: &layout, shift: 0 };
                let into = Tex::new(&card, key, &layout, 0);
                let uploads = vec![card.lay(&into, &read, &read.pieces((0, layout.desc.mips)).0).unwrap().0];
                card.send(Job { handle: n as u64, into: into.clone(), uploads, kept: None, since: Instant::now() });
                last.push((into, layout, painted));
            }
            let mut done = 0;
            while done < shapes.len() {
                worker.turn(&card, &mut |d| done += usize::from(matches!(d, Done::Filled(_))));
                worker.wait(&card);
            }
        }
        assert!(card.counts.again.load(Relaxed) >= shapes.len() as u64, "{}", card.line());
        assert_eq!((gpu.complaints(), card.counts.failed.load(Relaxed)), (Vec::new(), 0));
    }

    #[test]
    fn nothing_is_kept_when_memory_is_short_or_a_heap_is_to_become_empty() {
        let Some(gpu) = Gpu::get() else { return };
        let keep = |card: &Arc<Card>| {
            let t = small(card, 64, 98);
            let place = lies(&t).1;
            drop(t);
            Worker::collect(card);
            assert_eq!(on_the_shelf(card), 1);
            place
        };
        let close = |card: &Card, p: Place, at| lock(&card.heaps).all[p.kind][p.heap].as_mut().unwrap().closing = at;

        // The card gets short: what is there goes, and what comes does not stay.
        let short = card(&gpu, true);
        keep(&short);
        short.short.store(true, Relaxed);
        Worker::collect(&short);
        all_is_free(&short);
        drop(small(&short, 64, 98));
        Worker::collect(&short);
        all_is_free(&short);

        // Memory was refused to somebody.
        let refused = card(&gpu, true);
        keep(&refused);
        refused.empties();
        all_is_free(&refused);
        assert_eq!(refused.memory(), (0, 0));

        // Its heap closes afterwards, and a texture comes before the worker has seen to it.
        let closes = card(&gpu, true);
        let place = keep(&closes);
        close(&closes, place, Some(Instant::now()));
        let other = small(&closes, 64, 98);
        assert_ne!(lies(&other).1.heap, place.heap);
        assert_eq!((closes.counts.again.load(Relaxed), on_the_shelf(&closes)), (0, 0));
        Worker::collect(&closes);
        assert!(lock(&closes.heaps).all[0][place.heap].as_ref().unwrap().empty.is_some());
        drop(other);

        // The same when the worker comes first.
        let tidied = card(&gpu, true);
        let place = keep(&tidied);
        close(&tidied, place, Some(Instant::now()));
        tidied.leave_closing();
        assert_eq!((on_the_shelf(&tidied), lock(&tidied.graves).len()), (0, 1));
        Worker::collect(&tidied);
        all_is_free(&tidied);

        // It rested too long.
        let rested = card(&gpu, true);
        keep(&rested);
        lock(&rested.shelf).all.values_mut().for_each(|(_, _, since, _)| *since = since.checked_sub(SPARE_RESTS).unwrap());
        Worker::collect(&rested);
        all_is_free(&rested);

        // Somebody has a share in the resource, or the texture is no small one.
        let shared = card(&gpu, true);
        let t = small(&shared, 64, 98);
        let resource = t.there().unwrap().resource.clone();
        drop((t, small(&shared, 512, 98)));
        Worker::collect(&shared);
        all_is_free(&shared);
        drop(resource);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// Compaction rehearsed the holes there are, and what comes back from ordinary memory goes into new heaps: neither takes what is on the shelf.
    #[test]
    fn moves_that_need_a_place_of_their_own_leave_the_shelf_alone() {
        let Some(gpu) = Gpu::get() else { return };
        let card = card(&gpu, true);
        let (stays, goes) = (small(&card, 64, 98), small(&card, 64, 98));
        let was = lies(&goes);
        drop(goes);
        Worker::collect(&card);
        let hole = stays.make(true, None).unwrap();
        assert_ne!(hole.place, was.1);
        std::thread::sleep(Duration::from_millis(1));
        let fresh = stays.make(false, Some(Instant::now())).unwrap();
        assert_ne!(fresh.place.heap, was.1.heap);
        assert_eq!((card.counts.again.load(Relaxed), on_the_shelf(&card)), (0, 1));
        // What the shelf has counts as free for whoever trims.
        let (all, free) = card.memory_of(false);
        assert_eq!(card.memory(), (all, free + was.1.bytes));
        assert_eq!(card.usage(), (all, free + was.1.bytes, 0));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// Cycles of the thread itself: what else runs on the machine does not count.
    fn cycles() -> u64 {
        windows::core::link!("kernel32.dll" "system" fn QueryThreadCycleTime(thread: HANDLE, cycles: *mut u64) -> i32);
        let mut n = 0;
        // SAFETY: this thread, and a number of ours.
        unsafe { QueryThreadCycleTime(windows::Win32::System::Threading::GetCurrentThread(), &mut n) };
        n
    }

    /// The worker's own time for a stream of small textures as a flight over the city has it: 35 come and 35 go in a frame, of 700 shapes, with
    /// 44000 there. Run alone: `-- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement"]
    fn measure_a_stream_of_textures() {
        let Some(gpu) = Gpu::get() else { return };
        let mut shapes = Vec::new();
        for (w, h) in (3..=9u32).flat_map(|w| (w.saturating_sub(2).max(3)..=(w + 2).min(9)).map(move |h| (w, h))) {
            for format in [71, 80, 83, 98] {
                for mips in 1..=w.max(h) + 1 {
                    let key = described(3, 1 << w, 1 << h, 1, mips, format);
                    if let Some(layout) = tiles::layout(&key) {
                        shapes.push((key, layout));
                    }
                }
            }
        }
        let every = shapes.len() / (shapes.len() - 725);
        let shapes: Vec<_> = shapes.into_iter().enumerate().filter(|(n, _)| n % every != 0).map(|(_, s)| s).collect();
        for spares in [false, true, true, false, false, true, true, false] {
            let card = card(&gpu, spares);
            let mut seed = 1u64;
            let mut random = |n: usize| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (seed >> 33) as usize % n
            };
            // (The large ones are few.)
            let some = |random: &mut dyn FnMut(usize) -> usize| loop {
                let s = &shapes[random(shapes.len())];
                if s.0[4] * s.0[6] <= 1 << 16 || random(8) == 0 {
                    break s;
                }
            };
            let mut live: Vec<Arc<Tex>> = (0..44000)
                .map(|_| {
                    let (key, layout) = some(&mut random);
                    let t = Tex::new(&card, key, layout, 0);
                    assert!(t.there().is_some());
                    t
                })
                .collect();
            let chunk = card.chunk(CHUNK).unwrap();
            let mut worker = Worker::default();
            let c = &card.counts;
            let (made, making) = (c.made.load(Relaxed), c.making.load(Relaxed));
            let mut spent = 0;
            for frame in 0..1500u64 {
                (0..35).for_each(|_| drop(live.swap_remove(random(live.len()))));
                for n in 0..36u64 {
                    if n < 35 {
                        let (key, layout) = some(&mut random);
                        let into = Tex::new(&card, key, layout, 0);
                        let parts = (0..layout.desc.mips).map(|m| (m, Rows::of(layout, m, PITCH).footprint(into.desc.Format, 0))).collect();
                        live.push(into.clone());
                        let uploads = vec![Upload { chunk: chunk.clone(), parts, bytes: 4096 }];
                        card.send(Job { handle: frame << 8 | n, into, uploads, kept: None, since: Instant::now() });
                    } else {
                        card.begins();
                    }
                    if n % 3 == 2 {
                        let began = cycles();
                        worker.turn(&card, &mut |_| {});
                        spent += cycles() - began;
                    }
                }
                std::thread::sleep(Duration::from_millis(3));
            }
            let (made, making) = (c.made.load(Relaxed) - made, c.making.load(Relaxed) - making);
            let ((all, free), again) = (card.memory(), c.again.load(Relaxed));
            println!(
                "spares {spares:>5}: {} shapes, {made} made, {again} of them taken over ({:.0} %); {:.2} us each by the log's clock, the worker {:.1} thousand cycles each; {} MiB of heaps, {} free",
                shapes.len(), again as f64 * 100.0 / made as f64, making as f64 / made as f64, spent as f64 / made as f64 / 1000.0, all >> 20, free >> 20,
            );
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }
}
