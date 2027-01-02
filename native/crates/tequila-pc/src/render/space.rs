//! The title's address space on the card (`docs/PC_RENDER.md`, "Memory").
//!
//! The engine keeps one kind of address for the processor and the graphics chip, does arithmetic on it and stores it in views, tables and
//! root arguments. So the card gets the same space: reserved buffers ("windows") over every address the title can have ([`SPAN`]). A window
//! begins every [`STEP`] and is twice as long, so whatever begins in one and is no longer than a step ends in it; the byte at title address
//! `a` is byte `a % STEP` of window `a / STEP`. Turning an address into the card's is one table entry and one addition.
//!
//! (One buffer over all of it would do without the table, and shaders and address writes take it, but the driver of the card this was
//! written on cuts the offsets of copy commands to 32 bits: a copy from 5 GiB read what lies at 1 GiB. No offset here passes 32 bits.)
//!
//! Card memory stands behind the parts that hold buffers, [`GRANULE`] by granule (the pages the engine's streaming allocator works in),
//! from the first time a buffer lies there ([`Space::hold`]) to a few frames after the last one there went ([`Space::let_go`]). It is
//! memory of the card that the processor writes in place (an upload heap on the card, "resizable BAR"), in heaps of [`HEAP`] bytes that go
//! back to the card once the last buffer and its mappings have retired (a thread makes them ahead and lets them go, [`Space::work`]): what the
//! engine writes for the card is copied there once, at the end of its write window, with no staging, no copy list and no order between queues
//! to keep. On small cards new heaps can instead come from mapped system memory ([`Placement`]), with the same windows and lifetimes. That is
//! right for the reason it was right on the console: the engine never writes what a list in flight still reads. The engine's block for a
//! frame's small things is that memory itself as far as the engine only writes there ([`Space::arena`]): nothing of it is copied. What it
//! reads there too is ordinary memory, with a separate GPU-visible copy ([`super::cached`]).
//! On shared-only devices the arena uses one write-back mapping. `LARP_PC_SPACE_SHARED_ARENA=0` restores the old allocation order and error handling.
//!
//! Where the processor does not reach the card's memory (`cvv.rs`, [`cvv::staged`]), a heap that is dealt out has as much ordinary memory beside it.
//! The processor writes there, and what it wrote is copied to the card's in front of whatever is submitted next ([`Mapper::copy`]): those bytes and
//! none beside them, for the card may have written there.
//!
//! What processor and card both use at any time (results the processor reads, memory it writes with no window around it) is the title's own
//! memory on the card too: a buffer of ours lies over it in place ([`Space::show`]), so both see each other's writes as on the console. The
//! card reaches it over the bus, which is for small things. (The driver takes such memory for buffers of their own and not for the windows'
//! tiles; so an address in it leads to the buffer over it.) The title's heaps are sections of Windows', which are opened whole and by their
//! handles: opening memory by its address loses what others write there meanwhile ([`crate::system::pieces`]). But only the granules somebody
//! asked for are the title's from then on, and who asked is kept ([`Wants`]): where nobody needs that memory (any more), a buffer that does not
//! either gets the card's instead ([`Space::hold`]). Else the engine's largest buffers would end up behind the bus, one after the other.
//!
//! The finished programs name constants by a short address, below 2 GiB ([`SHORT`]). Constants that lie higher get a second address there
//! that shows the same memory ([`Space::short`]): addresses nobody else is given, because we take them from the process first. What is
//! shown in place has none, however low it lies: constants there (the engine writes a draw's into heaps of the frame's in its own memory) are
//! copied into memory of ours that has ([`Space::near`]).
//!
//! The card counts a typed view's texels from its buffer's beginning. Texels of three floats begin on any four bytes of the game's buffers,
//! and a window's beginning is no multiple of 12. So the windows can begin one or two granules earlier as well ([`Space::on_twelve`]): a
//! granule is 4 bytes more than a multiple of 12, and one of the three fits.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicU32, AtomicU64, AtomicUsize, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::System::Memory::*;
use windows::core::{HSTRING, Interface};

use super::buffers::Shadows;
use super::cached::Cached;
use super::card;
use super::cvv;
use super::files;
use super::limit::{self, Falls, Pressure};
use super::mapper::{Bytes, Mapper, Row};
use super::reaper::Reaper;
use super::slow::{self, On};
use super::views::Mapped;
use crate::d3d::err;
use crate::system::pieces;

#[path = "../journal/taps/space.rs"]
pub(crate) mod tap;

/// Title addresses lie below this, as all of a program's do. (The title's own heaps lie where Windows puts them: terabytes up.)
pub(crate) const SPAN: u64 = 1 << 47;
/// How far apart the windows begin, and the longest thing that surely lies in one.
pub(crate) const STEP: u64 = 2 << 30;
/// How much is given memory at a time: a tile of the card's.
pub(crate) const GRANULE: u64 = 64 << 10;
/// Granules between the beginnings of two windows.
const PER: u64 = STEP / GRANULE;
/// The size of a heap whose granules are dealt out one by one. Small: one granule in use keeps all of it. And it costs no more: memory of the
/// card that the processor sees takes 0.35 ms to make for each MiB and 0.25 ms to give back, in heaps of whatever size.
/// Not under 2 MiB, though: vkd3d-proton cuts smaller heaps for buffers out of blocks of 16 MiB (`vkd3d_memory_info_allow_suballocate`), and such a
/// block goes back only when nothing at all is left in it. With heaps of 1 MiB (vodka-continued 0c36716, GPL-3.0-or-later) those that went back
/// left holes on the card under Linux that no count of ours shows.
const HEAP: u64 = 2 << 20;
/// Frames such a heap stays with nothing in it.
const KEPT: u64 = 300;
/// The same with [`tight_heaps`].
const KEPT_TIGHT: u64 = 60;
/// With fewer free granules than this, heaps are made ahead of need ...
const LOW: usize = (32 << 20) / GRANULE as usize;
/// ... and so many empty heaps stay available at normal pressure (no less than [`LOW`]).
const SPARE: usize = (48 << 20) / HEAP as usize;

/// Empty heaps that stay in any case where what is free in the others counts, too.
const SPARE_LEAST: usize = (4 << 20) / HEAP as usize;

#[cfg(test)]
thread_local! {
    static TEST_TIGHT: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// `LARP_PC_SPACE_TIGHT_HEAPS` (from Xiaohu v4.2.4, `render/space.rs`, GPL-3.0-or-later; on by itself with `LARP_PC_VRAM_PACK`): free granules in heaps
/// something lies in are part of the reserve, for a granule goes into any heap, and empty heaps wait for [`KEPT_TIGHT`] frames and not for [`KEPT`]. In
/// logs there were 48 MiB of empty heaps beside 50 to 500 MiB of such holes. No less is free in all than without it, so a burst makes no more heaps. (That
/// granules come out of the fullest heap first, its other half, Native does in any case: [`TilePool`].)
fn tight_heaps() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_TIGHT.get() {
        return on;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| limit::in_pack(limit::TIGHT_HEAPS))
}

/// Of `spare` empty heaps so many stay where so many granules are free in others.
fn spare_beside(spare: usize, holes: usize) -> usize {
    spare.saturating_sub(holes / TILES_PER_HEAP).max(SPARE_LEAST.min(spare))
}

/// Bytes of empty heaps that went for it, and would have stayed otherwise.
static TIGHT_WENT: AtomicU64 = AtomicU64::new(0);

/// The worker's refill threshold must not undo the trim on the next round.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Reserve {
    spare: usize,
    low: usize,
    immediate: bool,
}

impl Reserve {
    fn for_budget(pressure: Pressure, enabled: bool, trim_empty: bool, prompt: bool, tune: bool) -> Self {
        // SPARE_TUNE=0 still requests prompt trimming, always respecting the burst reserve.
        let immediate = enabled && trim_empty && prompt && !tune;
        match (enabled, pressure) {
            (true, Pressure::Tight) => Self { spare: (16 << 20) / HEAP as usize, low: (8 << 20) / GRANULE as usize, immediate: true },
            (true, Pressure::Small) => Self { spare: (24 << 20) / HEAP as usize, low: (16 << 20) / GRANULE as usize, immediate },
            _ => Self { spare: SPARE, low: LOW, immediate },
        }
    }

    /// `pressure`: [`Space::stock_pressure`].
    fn current(pressure: Pressure) -> Self {
        use super::dlss_inputs::{says, vram_trim};
        static TRIM: OnceLock<(bool, bool)> = OnceLock::new();
        let (trim_empty, tune) = *TRIM.get_or_init(|| (says("LARP_PC_SPACE_TRIM_EMPTY"), says("LARP_PC_SPACE_SPARE_TUNE")));
        Self::for_budget(pressure, limit::trims().space, trim_empty, vram_trim(), tune)
    }
}

/// The first buffers use about 892 MiB here, over 400 MiB in one frame. Count heaps already taken towards that, too.
const FIRST_HEAPS: u64 = (832 << 20) / HEAP;

fn first_heaps(made: u64, frame: u64, world: bool, short: bool) -> bool {
    made < FIRST_HEAPS && frame < 150 && !world && !short
}

/// On small cards keep the hot geometry local but reserve room for RR targets
/// that arrive later. Only individually dealt local heaps count toward this limit.
const RR_LOCAL: u64 = 1792 << 20;

fn rr_local(value: Option<&str>, tuned: bool) -> u64 {
    let default = if tuned { RR_LOCAL } else { 1408 << 20 };
    value.and_then(|v| v.trim().parse::<u64>().ok()).and_then(|mb| mb.checked_mul(1 << 20)).unwrap_or(default)
}

/// Respect an explicit cap even when simulating a small card on a larger one.
fn capacity() -> u64 {
    card::get().map_or(0, |card| limit::of(card.memory))
}

#[derive(Clone, Copy)]
struct Placement {
    spill: bool,
    rr_reserve: bool,
    rr_local: u64,
    guard_ahead: bool,
}

impl Placement {
    fn new() -> Self {
        use super::dlss_inputs::says;
        Self {
            spill: says("LARP_PC_SPACE_SPILL"),
            rr_reserve: says("LARP_PC_SPACE_RR_RESERVE"),
            rr_local: rr_local(std::env::var("LARP_PC_SPACE_RR_LOCAL_MB").ok().as_deref(), limit::trims().tune_8gb),
            guard_ahead: says("LARP_PC_SPACE_GUARD_AHEAD"),
        }
    }

    fn beside(self, pressure: Pressure, capacity: u64, local: u64, rr: bool) -> bool {
        if !self.spill || !(1..=SPILLS).contains(&capacity) {
            return false;
        }
        match pressure {
            Pressure::Normal => false,
            Pressure::Small => self.rr_reserve && rr && local >= self.rr_local,
            Pressure::Tight => true,
        }
    }

    fn spill_now(self, b: &Backing, pressure: Pressure) -> bool {
        if pressure == Pressure::Normal || !self.spill {
            return false;
        }
        self.beside(pressure, capacity(), b.local, super::rr::enabled() && super::dlss::may_reconstruct())
    }

    fn guard(self, pressure: Pressure) -> bool {
        self.guard_ahead && pressure == Pressure::Tight
    }

    /// A speculative allocation can wait. A demand allocation must still try the card if L0 is unavailable.
    fn ahead(self, pressure: Pressure, spill: bool, room: bool) -> Option<D3D12_HEAP_PROPERTIES> {
        if spill && room { Some(SPILL) } else { (!self.guard(pressure)).then_some(UPLOAD) }
    }
}

/// Up to this size a card may have buffers beside it ([`Placement::beside`]).
const SPILLS: u64 = 8 << 30;
/// How old the look at the card's memory may be that decides where new buffers go.
const LOOKED: Duration = Duration::from_millis(50);

/// What a small card really has left for buffers. [`Pressure::Tight`] says when caches go: with generated pictures from 1 GiB of free memory on, and until
/// there are 1.25 GiB again. Such cards spend whole sessions between the two, and every new buffer went beside the card then, to be read over the bus for as
/// long as it lived, with 0.8 to 1.2 GiB free. So buffers go by what is left: they stay on the card while it does not become short by them
/// ([`card::trim_short`] without its additions for caches). `LARP_PC_LOW_VRAM_OPT=0`: by the pressure alone, as before.
///
/// Where its memory has been calm for a while, less is enough: as much as was lost within a few seconds lately ([`Falls`]), and no less than
/// [`limit::least_left`]. The card reads a buffer beside it over the bus in every frame that draws with it: with 300 to 600 MiB there an RTX 3070 took
/// 2.4 ms longer for a frame of the city. `LARP_PC_SPACE_SPILL_UNDER_MB`: a fixed number in place of that (from 1536 on: by the pressure alone).
struct LocalRoom {
    on: bool,
    under: Option<u64>,
    looked: Mutex<(Option<Instant>, Falls)>,
    /// A heap for the card came to lie beside it all the same: until then there is no room, whatever Windows says.
    refused: Mutex<Option<Instant>>,
    /// How much has to be left, by [`Falls`].
    margin: AtomicU64,
    /// In use and to be had (0: nobody knows, or it is no small card), and the bytes of our heaps on the card, all as of then.
    used: AtomicU64,
    room: AtomicU64,
    local: AtomicU64,
}

impl LocalRoom {
    fn new(on: bool, under: Option<u64>) -> Self {
        Self {
            on,
            under,
            looked: Mutex::new((None, Falls::new())),
            refused: Mutex::new(None),
            margin: AtomicU64::new(Falls::MOST),
            used: AtomicU64::new(0),
            room: AtomicU64::new(0),
            local: AtomicU64::new(0),
        }
    }

    /// Once a frame, with none of the space's locks: `ask` is a question to the driver. `local`: the bytes of our heaps on the card. `settled`: the game
    /// is not loading, nor was a moment ago.
    fn look(&self, now: Instant, capacity: u64, local: u64, settled: bool, ask: impl FnOnce() -> Option<[u64; 2]>) {
        if !self.on {
            return;
        }
        if !(1..=SPILLS).contains(&capacity) {
            // (The player may lift a limit at any time.)
            self.room.store(0, Relaxed);
            return;
        }
        let mut looked = self.looked.lock().unwrap_or_else(|e| e.into_inner());
        let (at, falls) = &mut *looked;
        if at.is_some_and(|at| now.duration_since(at) < LOOKED) {
            return;
        }
        *at = Some(now);
        let refused = self.refused.lock().unwrap_or_else(|e| e.into_inner());
        let answer = if refused.is_some_and(|until| now < until) { None } else { ask() };
        let [used, room] = answer.unwrap_or_default();
        // (After an answer that failed, or memory that was refused or moved out, it has to be calm anew.)
        let left = room.min(i64::MAX as u64) as i64 - used.min(i64::MAX as u64) as i64;
        self.margin.store(falls.observe(now, left, settled && room != 0), Relaxed);
        self.used.store(used, Relaxed);
        self.local.store(local, Relaxed);
        self.room.store(room, Relaxed);
    }

    /// The card had no room for a heap that was to lie there.
    fn refuses(&self, now: Instant) {
        let mut refused = self.refused.lock().unwrap_or_else(|e| e.into_inner());
        *refused = Some(now + card::KEPT);
        self.room.store(0, Relaxed);
    }

    /// How much of `room` has to be left. By itself never more than what makes a card short.
    fn margin(&self, room: u64) -> u64 {
        let least = limit::least_left(room);
        match self.under {
            Some(under) if under >= 1536 << 20 => u64::MAX,
            // (A card of 6 GB does not go over what Windows gives it by this either.)
            Some(under) if least > Falls::LEAST => under.max(least),
            Some(under) => under,
            None => self.margin.load(Relaxed).max(least).min(limit::margin(room, false)),
        }
    }

    /// Whether one more heap leaves the card enough. What was made since the last look counts: hundreds of MiB can come in one frame.
    fn fits(&self, local: u64) -> bool {
        self.leaves(local, self.margin(self.room.load(Relaxed)))
    }

    fn leaves(&self, local: u64, least: u64) -> bool {
        let room = self.room.load(Relaxed);
        let used = self.used.load(Relaxed).saturating_add(local.saturating_sub(self.local.load(Relaxed))).saturating_add(HEAP);
        room != 0 && room.saturating_sub(used) >= least
    }

    /// Whether one more heap stays on the card though it looks full, because the engine makes its pictures anew ([`limit::remaking`]).
    fn stays_for_now(&self, local: u64) -> bool {
        self.under.is_none() && self.leaves(local, limit::REMAKING_LEAST)
    }

    /// The pressure by which buffers are placed.
    fn pressure(&self, caches: Pressure, local: u64) -> Pressure {
        if caches == Pressure::Tight && self.fits(local) { Pressure::Small } else { caches }
    }
}

/// With less than this left, no empty heap is worth keeping.
const STOCK_FLOOR: u64 = 256 << 20;

/// The pressure by which empty heaps are kept and made ahead. A card of more than 8 GB has all its buffers on it, however short it is
/// ([`Placement::beside`]): what a street or a room that is being loaded needs is made there in any case, and the pressure only said by whom. But that
/// burst itself brings [`Pressure::Tight`], by the textures that come with it. Then the empty heaps went back at once and no more were made ahead, and
/// the frames that needed them made them one by one, each under the backing's lock: 4 ms a heap, 11 in a frame (RTX 5070, a drive at night). So such a
/// card keeps its stock, 32 MiB more than under pressure, until it is all but full. `LARP_PC_SPACE_BURST_STOCK=0`: by the pressure alone, as before.
fn stock_pressure(on: bool, caches: Pressure, capacity: u64, [used, room]: [u64; 2], strayed: u64) -> Pressure {
    let left = room.saturating_sub(used) >= STOCK_FLOOR && strayed < super::strayed::WORTH_A_WORD;
    if on && caches == Pressure::Tight && capacity > SPILLS && left { Pressure::at_ease(room) } else { caches }
}

/// The most blocks of the title's memory that the card is shown.
const SHOWS: usize = 4096;
/// How much is taken at the most until two kinds of memory lie in a row.
const TRIED: u64 = 3 << 30;

/// `LARP_PC_SPACE_DIRECT_TAIL=0`: without Resizable BAR the frames' data that the processor reads too gets a copy in ordinary memory, as before.
fn direct_tail() -> bool {
    super::dlss_inputs::says("LARP_PC_SPACE_DIRECT_TAIL")
}

fn arena_attempts(bytes: u64, tuned: bool) -> u64 {
    (TRIED / bytes).min(if tuned { 4 } else { 64 })
}

/// Frames after which no list reads what was let go any more.
const FRAMES: u64 = 6;
/// A temporary copy may publish its tile before its ownership bit is set.
/// Readers that see this count must wait for the backing lock.
const PUBLISHING_COPY: usize = usize::MAX;
/// In [`Part::shown_at`]: nobody needs the title's own memory there (any more).
const LOOSE: u16 = 1 << 15;
/// Likewise: nobody but those who had an address alone ([`Wants::Always`]). A buffer of the card's may take the place of either.
const NAMED: u16 = 1 << 14;
/// What is left of it is the block's number and one.
const BLOCK: u16 = NAMED - 1;
/// Addresses below this have the short form.
pub(crate) const SHORT: u64 = 0x7fff_0000;
/// `MEM_TOP_DOWN`: from the highest free addresses on (low ones are what the title gets for its own 32-bit requests).
const MEM_TOP_DOWN: u32 = 0x10_0000;
/// How much of them we ask for, the first that is to be had.
const SECOND: [u64; 5] = [1 << 30, 768 << 20, 512 << 20, 256 << 20, 128 << 20];

/// Memory of the card that the processor writes in place.
const UPLOAD: D3D12_HEAP_PROPERTIES = D3D12_HEAP_PROPERTIES {
    Type: D3D12_HEAP_TYPE_GPU_UPLOAD,
    CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_UNKNOWN,
    MemoryPoolPreference: D3D12_MEMORY_POOL_UNKNOWN,
    CreationNodeMask: 0,
    VisibleNodeMask: 0,
};

/// The placed buffer is a mapped alias of a writable reserved buffer. HEAP_TYPE_UPLOAD requires
/// GENERIC_READ for life, and limit::ordinary() is not mappable. Use the CUSTOM L0 properties of
/// cvv's shared fallback, which allow both COMMON + UAV and CPU writes.
const SPILL: D3D12_HEAP_PROPERTIES = cvv::BESIDE;

/// Ordinary memory in the frame arena must also allow fast CPU reads.
const WRITE_BACK: D3D12_HEAP_PROPERTIES = D3D12_HEAP_PROPERTIES { CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK, ..SPILL };

/// Further tries for a buffer heap that was refused for want of memory.
const HEAP_RETRIES: u32 = 2;

/// Whether an error made by [`err`] ends in `E_OUTOFMEMORY`. Where one way was tried after another, the last one counts.
fn out_of_memory(why: &str) -> bool {
    // (Windows puts the code in brackets, or alone where it has no words for it.)
    why.trim_end_matches(')').ends_with("0x8007000E")
}

/// Makes something, and while there is no memory for it has `reclaim` free some and tries again, [`HEAP_RETRIES`] times at most. Any other error
/// comes back at once, as does a lost device (`removed`), which is then what is said. `reclaim` answers whether another try is worth it.
fn retry_out_of_memory<T>(
    mut make: impl FnMut() -> Result<T, String>,
    mut removed: impl FnMut() -> Result<(), String>,
    mut reclaim: impl FnMut() -> bool,
) -> Result<T, String> {
    let mut made = make();
    for attempt in 1..=HEAP_RETRIES {
        let Err(why) = &made else { break };
        if !out_of_memory(why) {
            break;
        }
        removed()?;
        if !reclaim() {
            break;
        }
        tracing::warn!(why = %why, attempt, "PC renderer: no memory for a buffer heap, trying again");
        made = make();
    }
    made
}

struct Heap {
    heap: ID3D12Heap,
    /// Kept: its mapping is where the processor writes.
    whole: ID3D12Resource,
    /// A placed buffer over the local heap when the CPU mapping is a separate L0 staging buffer.
    on_card: Option<ID3D12Resource>,
    cpu: usize,
    gpu_upload: bool,
    /// Residency of this allocation, including per-heap fallbacks by Windows or NVAPI.
    local: bool,
    /// Explicit spill only. NvAPI can describe local memory as CUSTOM, too.
    spill: bool,
}

impl Heap {
    fn bytes(&self, tile: u32, offset: u64, len: u64) -> Option<Bytes> {
        let to = self.on_card.as_ref()?;
        Some(Bytes { from: self.whole.clone(), to: to.clone(), at: u64::from(tile) * GRANULE + offset, len })
    }
}

/// A heap by its number.
struct Tiles {
    /// (Gone when nothing was in it for a while.)
    heap: Option<Heap>,
    /// How many of its tiles are dealt out.
    used: u32,
    /// For each tile the places in the windows it was mapped to; some show another one by now. None for a heap that is somebody's as a whole:
    /// that stays for good.
    shows: Vec<Vec<Place>>,
}

impl Tiles {
    fn whole(heap: Heap) -> Tiles {
        Tiles { heap: Some(heap), used: 0, shows: Vec::new() }
    }
    fn dealt(heap: Heap) -> Tiles {
        Tiles { heap: Some(heap), used: 0, shows: vec![Vec::new(); (HEAP / GRANULE) as usize] }
    }
}

/// A granule of a window: its step, how many granules the window begins earlier, and the number in it.
type Place = (u32, u8, u32);

/// The block the engine writes its frames' data into, in one piece for the processor: the arena, and the frame heaps behind it.
struct Arena {
    /// Where the processor sees it.
    cpu: u64,
    /// Its title address, and its length.
    address: u64,
    len: u64,
    /// How much from its beginning on holds constants, and the address of that below [`SHORT`] (0: none).
    named: u64,
    short: u64,
    /// How much from its beginning on is memory of the card, which the processor writes in place.
    on_card: u64,
    /// The rest, which the processor reads too.
    cached: Option<Cached>,
    /// The cached tail can fall back independently of the arena's first heap.
    copy_local: bool,
}

/// A permanent range of low addresses. Its physical heap may be made later.
pub(super) struct Near {
    short: u64,
    count: u32,
}

/// Retired addresses and the unused tail, in granules. A fragmented reservation can have
/// thousands of gaps. Find the shortest fit without walking all of them under the backing lock.
/// Adapted from VODKA Continued a8aa6760 / tikD1337 Darner #1237 (GPL-3.0-or-later).
struct ShortRanges {
    /// Keep the free tail out of the tree so linear growth and rollback need no tree changes.
    tail: u32,
    by_size: BTreeSet<(u32, u32)>,
    /// Each hole marks both ends with its length. All other entries are zero.
    /// Even the largest reservation needs just 64 KiB for these marks.
    ends: Box<[u32]>,
}

impl ShortRanges {
    fn new(granules: u32) -> Self {
        Self { tail: 0, by_size: BTreeSet::new(), ends: vec![0; granules as usize].into_boxed_slice() }
    }

    fn insert(&mut self, at: u32, len: u32) {
        self.ends[at as usize] = len;
        self.ends[(at + len - 1) as usize] = len;
        self.by_size.insert((len, at));
    }

    fn remove(&mut self, at: u32, len: u32) {
        self.by_size.remove(&(len, at));
        self.ends[at as usize] = 0;
        self.ends[(at + len - 1) as usize] = 0;
    }

    fn take(&mut self, count: u32) -> Option<u32> {
        if count == 0 {
            return None;
        }
        let hole = self.by_size.range((count, 0)..).next().copied();
        let remaining = self.ends.len() as u32 - self.tail;
        if remaining >= count && hole.is_none_or(|(len, _)| remaining < len) {
            let at = self.tail;
            self.tail += count;
            return Some(at);
        }
        let (len, at) = hole?;
        self.remove(at, len);
        if len > count {
            self.insert(at + count, len - count);
        }
        Some(at)
    }

    fn give(&mut self, at: u32, count: u32) {
        let end = at + count;
        let left = if at == 0 { 0 } else { self.ends[at as usize - 1] };
        if left != 0 {
            self.remove(at - left, left);
        }
        if end == self.tail {
            self.tail = at - left;
            return;
        }
        let right = self.ends[end as usize];
        if right != 0 {
            self.remove(end, right);
        }
        self.insert(at - left, left + count + right);
    }
}

/// Second addresses, below [`SHORT`].
struct Second {
    /// Our stretch of addresses: its beginning and its granules.
    from: u64,
    granules: u32,
    /// The first of them for some granules in a row (the first one's number and how many).
    of: HashMap<(u64, u32), u32>,
    /// All of them that show a granule.
    at: HashMap<u64, Vec<u32>>,
    /// Contiguous runs in granules, shared by aliases and permanent copies.
    free: ShortRanges,
}

const TILES_PER_HEAP: usize = (HEAP / GRANULE) as usize;
const _: () = assert!(TILES_PER_HEAP > 0 && TILES_PER_HEAP <= u32::BITS as usize);

/// O(1) 32-bit mask tile sub-allocator (supporting 1 MiB / 16-tile and 2 MiB / 32-tile heaps)
/// packing into the fullest partially-used heap first (ported from Prosecco v6.5 `poolheap`,
/// GPL-3.0-or-later) so sparse heaps drain completely instead of stranding single 64 KiB tiles
/// across many otherwise-idle heaps.
struct TilePool<const N: usize = TILES_PER_HEAP> {
    /// Heaps bucketed by `free_count - 1` (`0`: 1 free — fullest; `N - 1`: `N` free / empty stock).
    by_free: [BTreeSet<u32>; N],
    masks: Vec<u32>,
    len: usize,
}

impl<const N: usize> Default for TilePool<N> {
    fn default() -> Self {
        const { assert!(N > 0 && N <= u32::BITS as usize) };
        Self {
            by_free: std::array::from_fn(|_| BTreeSet::new()),
            masks: Vec::new(),
            len: 0,
        }
    }
}

impl<const N: usize> TilePool<N> {
    const FULL_MASK: u32 = if N == u32::BITS as usize { u32::MAX } else { (1u32 << N) - 1 };

    #[inline]
    fn len(&self) -> usize {
        self.len
    }

    #[inline]
    fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn ensure(&mut self, heap: u32) {
        let idx = heap as usize;
        if idx >= self.masks.len() {
            self.masks.resize(idx + 1, 0);
        }
    }

    fn insert(&mut self, (heap, tile): (u32, u32)) -> bool {
        debug_assert!((tile as usize) < N);
        self.ensure(heap);
        let bit = 1u32 << tile;
        let old = self.masks[heap as usize];
        if old & bit != 0 {
            return false;
        }
        if old != 0 {
            self.by_free[old.count_ones() as usize - 1].remove(&heap);
        }
        let next = old | bit;
        self.masks[heap as usize] = next;
        self.by_free[next.count_ones() as usize - 1].insert(heap);
        self.len += 1;
        true
    }

    fn deal_heap(&mut self, heap: u32) {
        self.ensure(heap);
        let old = self.masks[heap as usize];
        if old != 0 {
            let count = old.count_ones() as usize;
            self.by_free[count - 1].remove(&heap);
            self.len -= count;
        }
        self.masks[heap as usize] = Self::FULL_MASK;
        self.by_free[N - 1].insert(heap);
        self.len += N;
    }

    fn drop_heap(&mut self, heap: u32) {
        if let Some(mask) = self.masks.get_mut(heap as usize)
            && *mask != 0
        {
            let count = mask.count_ones() as usize;
            self.by_free[count - 1].remove(&heap);
            self.len -= count;
            *mask = 0;
        }
    }

    fn pop_fullest(&mut self) -> Option<(u32, u32)> {
        let bucket = self.by_free.iter().position(|set| !set.is_empty())?;
        let &heap = self.by_free[bucket].first()?;
        self.by_free[bucket].remove(&heap);
        let old = self.masks[heap as usize];
        let tile = old.trailing_zeros();
        let next = old & !(1u32 << tile);
        self.masks[heap as usize] = next;
        if next != 0 {
            self.by_free[bucket - 1].insert(heap);
        }
        self.len -= 1;
        Some((heap, tile))
    }
}

#[derive(Default)]
struct Backing {
    second: Option<Second>,
    heaps: Vec<Tiles>,
    /// Numbers of heaps that are gone.
    vacant: BTreeSet<u32>,
    /// Heaps whose last granule went, in which frame and when.
    empty: VecDeque<(u64, u32, Instant)>,
    /// Heaps nothing leads to any more once the queue has come so far.
    gone: VecDeque<(u64, Heap)>,
    /// What each place in the windows shows that was ever mapped: heap and tile.
    shown: HashMap<Place, (u32, u32)>,
    /// Tiles with nothing in them: packed fullest-heap-first so sparse heaps drain completely.
    free: TilePool,
    /// Do not give out old spill tiles when pressure returns to Normal.
    beside: TilePool,
    /// What is given memory now is to have the card's, however little is left ([`Space::hold_on_card`]).
    on_card: bool,
    /// Bytes of active, individually dealt heaps requested on the card.
    local: u64,
    /// Where each granule's memory lies.
    places: HashMap<u64, (u32, u32)>,
    /// How many hold each granule that somebody holds.
    held: HashMap<u64, Hold>,
    /// How many need the title's own memory in each granule that somebody needs it in ([`Wants`]).
    meant: HashMap<u64, Meant>,
    /// Granules the last holder left, and in which frame.
    leaving: VecDeque<(u64, u64)>,
    /// Granules populated by `copy_for_now` (not owned by a real buffer) that must be re-copied on reuse.
    copied: BTreeSet<u64>,
}

/// A granule may be released, reused and released again within six frames. Only the last retirement may return its tile.
#[derive(Default)]
struct Hold {
    users: u32,
    leaving: u32,
}

impl Backing {
    fn heap(&self, n: u32) -> Result<&Heap, String> {
        self.heaps.get(n as usize).and_then(|t| t.heap.as_ref()).ok_or_else(|| format!("buffer tile refers to missing heap {n}"))
    }

    fn free_in(&mut self, spill: bool) -> &mut TilePool {
        if spill { &mut self.beside } else { &mut self.free }
    }

    fn available(&self, spill: bool) -> usize {
        self.free.len() + if spill { self.beside.len() } else { 0 }
    }

    fn users(&self, g: u64) -> u32 {
        self.held.get(&g).map_or(0, |h| h.users)
    }

    fn shared(&self, g: u64, address: u64, end: u64) -> bool {
        let mine = |n: &Named| address <= g * GRANULE + u64::from(n.from) && g * GRANULE + u64::from(n.to) <= end;
        self.users(g) != 0 || self.meant.get(&g).is_some_and(|m| m.buffers != 0 || m.named.as_ref().is_some_and(|n| !mine(n)))
    }

    /// Return a dealt tile. Whole heaps (including the frame arena) are never part of the free list.
    fn return_tile(&mut self, g: u64, now: u64) -> bool {
        let Some(&tile) = self.places.get(&g) else { return false };
        let spill = match self.heap(tile.0) {
            Ok(heap) => heap.spill,
            Err(why) => {
                // Clear the stale address without putting a nonexistent tile back in either pool.
                tracing::error!(why, granule = g, "PC renderer: retiring a tile without backing");
                self.places.remove(&g);
                return true;
            }
        };
        let heap = &mut self.heaps[tile.0 as usize];
        if heap.shows.is_empty() {
            return false;
        }
        self.places.remove(&g);
        heap.used -= 1;
        if heap.used == 0 {
            self.empty.push_back((now, tile.0, Instant::now()));
        }
        self.free_in(spill).insert(tile);
        true
    }
}

/// Who needs the title's own memory in a granule.
#[derive(Default)]
struct Meant {
    /// How many buffers that processor and card both use lie in it.
    buffers: u32,
    named: Option<Named>,
}

/// Bytes of a granule that were named by an address alone.
struct Named {
    who: &'static str,
    /// The first of them in the granule, and the one behind the last.
    from: u32,
    to: u32,
    /// The frame it began in.
    frame: u64,
}

/// Why somebody has the title's own memory shown in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wants {
    /// Somebody (by this name) has only an address, of which nobody said what lies there: processor and card both use it, until a buffer of the
    /// card's alone is announced over it.
    Always(&'static str),
    /// A buffer that both use lies there, until [`Space::no_longer`].
    Buffer,
    /// Nobody said what lies there. A buffer may, soon.
    Perhaps,
}

/// `LARP_PC_RENDER_SPACE=1`: the log has every address that is named without a buffer, and every buffer that lies with others.
fn says() -> bool {
    static SAYS: OnceLock<bool> = OnceLock::new();
    *SAYS.get_or_init(|| std::env::var_os("LARP_PC_RENDER_SPACE").is_some_and(|v| v == "1"))
}

/// Tiles in a row, in a window and in a heap.
#[derive(Clone, Copy)]
struct Run {
    window: u64,
    /// The window begins so many granules before its step (nearly always none).
    earlier: u32,
    to: u32,
    heap: u32,
    from: u32,
    tiles: u32,
}

/// Tiles to be mapped, those in a row as one.
#[derive(Default)]
struct Runs(Vec<Run>);

impl Runs {
    fn add(&mut self, window: u64, earlier: u32, to: u32, (heap, from): (u32, u32)) {
        match self.0.last_mut() {
            Some(r) if (r.window, r.earlier, r.heap) == (window, earlier, heap) && r.to + r.tiles == to && r.from + r.tiles == from => r.tiles += 1,
            _ => self.0.push(Run { window, earlier, to, heap, from, tiles: 1 }),
        }
    }
}

struct Window {
    resource: ID3D12Resource,
    va: u64,
}

/// What is known of the granules from one window's beginning to the next one's. Made when the first of them is used.
struct Part {
    window: OnceLock<Window>,
    /// The same that begin one and two granules earlier, for views of 12-byte texels.
    earlier: [OnceLock<Window>; 2],
    /// In which of those each granule is shown: its own step's (bits 0 and 1), the step's before (bits 2 and 3). It stays so when its memory
    /// goes: the next one's is shown there too.
    in_earlier: Box<[AtomicU8]>,
    /// A [Tile] for each granule (0: none yet, or not yet mapped in the granule's own window).
    granules: Box<[AtomicUsize]>,
    /// Whether the window before the granule's own has it too (in its second half: something that crosses the seam lies there).
    also_before: Box<[AtomicBool]>,
    /// For each granule the block of the title's own memory that stands for it (its number and one, and [`LOOSE`] or [`NAMED`]; 0: none).
    shown_at: Box<[AtomicU16]>,
    /// Mirror of Backing::copied, allocated only in steps used by copy_for_now.
    copied: OnceLock<Box<[AtomicU64]>>,
    /// How often each granule was written, or got other memory.
    written: Box<[AtomicU32]>,
    /// Permanent page guards for LARP_PC_GUARD_OPT=0.
    unordered: OnceLock<Box<[AtomicU16]>>,
    /// The second address of each granule for itself, as [`Second::of`] has it (its number and one; 0: none).
    second: Box<[AtomicU32]>,
}

/// Publish the pointer and its memory type in the same atomic. D3D12 buffer mappings are at least 16-byte aligned.
/// Even if two heaps happen to be neighbours in CPU address space, a copy must stop at the end of its allocation.
#[derive(Clone, Copy)]
struct Tile(usize);

impl Tile {
    const UPLOAD: usize = 1;
    const FIRST: usize = 2;
    /// The granule lies in an explicitly spilled heap.
    const SPILL: usize = 4;

    fn new(cpu: usize, upload: bool, first: bool, spill: bool) -> Self {
        assert_eq!(cpu & (Self::UPLOAD | Self::FIRST | Self::SPILL), 0);
        Self(cpu | if upload { Self::UPLOAD | (usize::from(first) * Self::FIRST) } else { 0 } | (usize::from(spill) * Self::SPILL))
    }

    fn cpu(self) -> usize {
        self.0 & !(Self::UPLOAD | Self::FIRST | Self::SPILL)
    }

    fn upload(self) -> bool {
        self.0 & Self::UPLOAD != 0
    }
}

impl Part {
    /// Writers are serialized by Space::backing. A reader samples just one word,
    /// so it cannot combine different generations of a multi-word range.
    fn mark_copy(&self, g: u64, present: bool) {
        let words = self.copied.get_or_init(|| (0..PER / 64).map(|_| AtomicU64::new(0)).collect());
        let word = &words[(g % PER / 64) as usize];
        let bit = 1 << (g % 64);
        let old = word.load(Relaxed);
        word.store(if present { old | bit } else { old & !bit }, Release);
    }

    fn copied_in_word(&self, first: u64, last: u64) -> bool {
        let Some(words) = self.copied.get() else { return false };
        let mask = (u64::MAX << (first % 64)) & (u64::MAX >> (63 - last % 64));
        words[(first % PER / 64) as usize].load(Acquire) & mask != 0
    }

    /// A run never leaves this step. Only GPU upload tiles of the same heap can be joined.
    fn destination(&self, at: u64, left: u64, runs: bool) -> Option<(*mut u8, u64, bool)> {
        let i = (at % STEP / GRANULE) as usize;
        let offset = at % GRANULE;
        let mut bytes = (GRANULE - offset).min(left);
        // lies_in publishes the block number only after installing the block. It stays installed for good.
        if self.shown_at[i].load(Acquire) & BLOCK != 0 {
            return Some((at as *mut u8, bytes, false));
        }
        let tile = Tile(self.granules[i].load(Acquire));
        if tile.cpu() == 0 {
            return None;
        }
        let to = tile.cpu() + offset as usize;
        if runs && tile.upload() {
            let mut next = i + 1;
            while bytes < left && next < self.granules.len()
                && self.shown_at[next].load(Acquire) & BLOCK == 0
                && self.granules[next].load(Acquire) == (to + bytes as usize) | Tile::UPLOAD
            {
                bytes += GRANULE.min(left - bytes);
                next += 1;
            }
        }
        Some((to as *mut u8, bytes, tile.upload()))
    }
}

struct CopyOptions {
    runs: bool,
    stream: bool,
}

const STREAM_MIN: usize = 4096;

/// # Safety
/// The ranges are disjoint, valid for `len` bytes, and the caller fences the stores before publishing any of them.
#[target_feature(enable = "avx2")]
unsafe fn stream_copy(from: *const u8, to: *mut u8, len: usize) {
    use std::arch::x86_64::{_mm256_loadu_si256, _mm256_stream_si256};
    let mut i = ((to as usize).wrapping_neg() & 31).min(len);
    // SAFETY: the head aligns every streaming store. Every load and store stays inside the two ranges, including at page boundaries.
    unsafe {
        std::ptr::copy_nonoverlapping(from, to, i);
        while len - i >= 128 {
            let a = _mm256_loadu_si256(from.add(i).cast());
            let b = _mm256_loadu_si256(from.add(i + 32).cast());
            let c = _mm256_loadu_si256(from.add(i + 64).cast());
            let d = _mm256_loadu_si256(from.add(i + 96).cast());
            _mm256_stream_si256(to.add(i).cast(), a);
            _mm256_stream_si256(to.add(i + 32).cast(), b);
            _mm256_stream_si256(to.add(i + 64).cast(), c);
            _mm256_stream_si256(to.add(i + 96).cast(), d);
            i += 128;
        }
        while len - i >= 32 {
            _mm256_stream_si256(to.add(i).cast(), _mm256_loadu_si256(from.add(i).cast()));
            i += 32;
        }
        std::ptr::copy_nonoverlapping(from.add(i), to.add(i), len - i);
    }
}

/// Copies bytes that may lie in write-combined memory of the card. There a plain load fetches from the card every time, while a streaming
/// load takes a whole line at once. On cached memory a streaming load is a plain one.
///
/// # Safety
/// The ranges are disjoint and valid for `len` bytes, and nobody writes the source meanwhile. Nothing outside them is touched.
pub(super) unsafe fn wc_read(from: *const u8, to: *mut u8, len: usize) {
    let head = (from as usize).wrapping_neg() & 15;
    // SAFETY: the caller's; the feature is there.
    unsafe {
        if len >= head + 16 && std::is_x86_feature_detected!("sse4.1") {
            stream_read(from, to, len, head);
        } else {
            std::ptr::copy_nonoverlapping(from, to, len);
        }
    }
}

/// # Safety
/// As for [`wc_read`]; `from + head` lies on 16 bytes, and `head <= len`.
#[target_feature(enable = "sse4.1")]
unsafe fn stream_read(from: *const u8, to: *mut u8, len: usize, head: usize) {
    use std::arch::x86_64::{_mm_mfence, _mm_storeu_si128, _mm_stream_load_si128};
    // SAFETY: every streaming load is of 16 aligned bytes inside the source; every store is inside the destination.
    unsafe {
        std::ptr::copy_nonoverlapping(from, to, head);
        // Streaming loads are weakly ordered: none may take a line fetched before the writes that came first.
        _mm_mfence();
        let mut i = head;
        while len - i >= 64 {
            let source = from.add(i).cast();
            let a = _mm_stream_load_si128(source);
            let b = _mm_stream_load_si128(source.add(1));
            let c = _mm_stream_load_si128(source.add(2));
            let d = _mm_stream_load_si128(source.add(3));
            let target = to.add(i).cast();
            _mm_storeu_si128(target, a);
            _mm_storeu_si128(target.add(1), b);
            _mm_storeu_si128(target.add(2), c);
            _mm_storeu_si128(target.add(3), d);
            i += 64;
        }
        while len - i >= 16 {
            _mm_storeu_si128(to.add(i).cast(), _mm_stream_load_si128(from.add(i).cast()));
            i += 16;
        }
        std::ptr::copy_nonoverlapping(from.add(i), to.add(i), len - i);
    }
}

/// One fence for all the runs of a write, including when backing a subsequent granule fails. The common case (one step, no
/// self-copies in the middle) remembers just a range, even across fragmented heaps.
#[derive(Default)]
pub(super) struct Written<'a> {
    streamed: bool,
    // One exclusive buffer unlock, possibly many disjoint writes.
    owner: Option<(u64, u64)>,
    current: Option<(&'a Part, std::ops::Range<usize>)>,
    earlier: Vec<&'a [AtomicU32]>,
}

impl<'a> Written<'a> {
    pub(super) fn batch(address: u64, len: u64) -> Self {
        Self { streamed: true, owner: Some((address, len)), current: None, earlier: Vec::new() }
    }

    fn record(&mut self, part: &'a Part, range: std::ops::Range<usize>) {
        if let Some((p, previous)) = &mut self.current {
            if std::ptr::eq(*p, part) && (previous.start..=previous.end).contains(&range.start) {
                // Several disjoint dirty spans may share a tile. Publish that tile once.
                previous.end = previous.end.max(range.end);
                return;
            }
            self.earlier.push(&p.written[previous.clone()]);
        }
        self.current = Some((part, range));
    }
}

// Batched WC uploads adapted from Nerr 7.1 / beef-71 Pass 12 (GPL-3.0-or-later).
#[inline]
fn wc_fence() {
    // SAFETY: x86-64 guarantees SFENCE. Release alone does not order WC stores.
    unsafe { std::arch::x86_64::_mm_sfence() };
}

impl Drop for Written<'_> {
    fn drop(&mut self) {
        if self.streamed && self.current.is_some() {
            wc_fence();
        }
        let last = self.current.take().map(|(p, range)| &p.written[range]);
        for stamps in self.earlier.iter().copied().chain(last) {
            for stamp in stamps {
                stamp.fetch_add(1, Release);
            }
        }
    }
}

/// A buffer over a block of the title's own memory.
struct Shown {
    resource: ID3D12Resource,
    va: u64,
    from: u64,
    to: u64,
    /// The same without its first granule, and without the first two, for views of 12-byte texels.
    later: [OnceLock<ID3D12Resource>; 2],
    heap: ID3D12Heap,
    flags: D3D12_RESOURCE_FLAGS,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ShadowBacking {
    Separate,
    Writable,
    Other,
}

/// The last queue to use build scratch. A graphics recorder can also submit
/// deferred builds to the independent Beside queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BenchQueue {
    Graphics,
    Compute(usize),
    Beside,
}

/// Scratch returned by a recorder. The renderer's address space owns the pool so
/// that buffers cannot outlive their device or migrate between renderers.
pub(super) struct IdleBuildBuffer {
    pub(super) buffer: ID3D12Resource,
    pub(super) va: u64,
    pub(super) bytes: u64,
    pub(super) queue: BenchQueue,
    pub(super) returned: Instant,
}

/// See the module.
pub(crate) struct Space {
    reaper: Option<Arc<Reaper>>,
    device: ID3D12Device,
    /// A successful L0 allocation in place of GPU_UPLOAD indicates a refusal only with a local provider.
    local_upload: bool,
    staged: bool,
    opt: bool,
    pub(super) benches: Mutex<Vec<IdleBuildBuffer>>,
    copy: CopyOptions,
    placement: Placement,
    local_room: LocalRoom,
    /// `LARP_PC_SPACE_BURST_STOCK`: see [`stock_pressure`].
    burst_stock: bool,
    // All CPU writers and descriptor builders share the same shadow index.
    pub(super) shadows: Option<Shadows>,
    /// One for every [`STEP`] of the span.
    parts: Box<[OnceLock<Box<Part>>]>,
    shown: Box<[OnceLock<Shown>]>,
    backing: Mutex<Backing>,
    copied_granules: AtomicUsize,
    mapper: Arc<Mapper>,
    /// Somebody is in [`Space::work`], and is to look at the books.
    worker: AtomicBool,
    called: Condvar,
    /// Where the stretch of second addresses begins (0: there is none).
    second_from: u64,
    frame: AtomicU64,
    arena: OnceLock<Arena>,
    pub(crate) counts: Counts,
}

/// Since the start.
#[derive(Default)]
pub(crate) struct Counts {
    pub(crate) backed: AtomicU64,
    pub(crate) given_back: AtomicU64,
    /// Bytes in heaps now, and at the most.
    pub(crate) heaps: AtomicU64,
    /// Actual VRAM allocations, excluding automatic L0 fallbacks and explicit spills.
    local: AtomicU64,
    /// Bytes in explicitly spilled heaps, including those waiting for the mapper fence.
    spilled: AtomicU64,
    /// Demand allocations that needed the card after all (system budget or heap creation).
    spill_fallbacks: AtomicU64,
    /// Bytes of the frame arena put in ordinary memory because adjacent heaps could not be had.
    arena_fallback: AtomicU64,
    /// Heaps for buffers that stayed on a small card with room though its caches had to go ([`LocalRoom`]).
    stayed: AtomicU64,
    pub(crate) heaps_most: AtomicU64,
    pub(crate) heaps_gone: AtomicU64,
    /// Heaps made ahead, and by whoever needed one at once.
    pub(crate) ahead: AtomicU64,
    pub(crate) at_once: AtomicU64,
    pub(crate) mappings: AtomicU64,
    pub(crate) mapping_us: AtomicU64,
    /// Granules a second window has too.
    pub(crate) over_seams: AtomicU64,
    pub(crate) writes: AtomicU64,
    pub(crate) written: AtomicU64,
    /// Addresses that lie past the span (nothing was done for them).
    pub(crate) outside: AtomicU64,
    /// Blocks of the title's own memory shown to the card, their bytes, and requests that did not work.
    pub(crate) shows: AtomicU64,
    pub(crate) shown: AtomicU64,
    pub(crate) not_shown: AtomicU64,
    /// Granules shown in place that got memory of the card instead.
    pub(crate) instead: AtomicU64,
    /// Buffers of the card's alone that lie in the title's own memory, because something needs that in the same 64 KiB.
    pub(crate) with_others: AtomicU64,
    /// Those of them that begin in the card's memory and end in the title's.
    in_two: AtomicU64,
    /// Blocks that came from somewhere else than the title's heaps.
    pub(crate) by_address: AtomicU64,
    /// Granules with a second address now, and constants that got none.
    pub(crate) second: AtomicU64,
    pub(crate) no_second: AtomicU64,
    /// Granules seen from a window that begins earlier.
    pub(crate) earlier: AtomicU64,
}

// SAFETY: D3D12 objects are free-threaded; the rest is atomics and a mutex.
unsafe impl Send for Space {}
// SAFETY: as above.
unsafe impl Sync for Space {}

pub(super) fn buffer_desc(bytes: u64, flags: D3D12_RESOURCE_FLAGS) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Alignment: 0,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_UNKNOWN,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
    }
}

/// The low addresses taken before anything of others' was loaded, until the space takes them over.
static EARLY: Mutex<Option<Second>> = Mutex::new(None);

/// Before the first mod is loaded: mod loaders such as VISE take memory all over the low addresses, and no stretch long enough is left behind them.
pub(crate) fn reserve_low_addresses_early() {
    match reserve_into(&EARLY, low_addresses) {
        Some((from, bytes)) => tracing::info!("PC renderer: {} MiB of low addresses at {from:#x} are kept for the card", bytes >> 20),
        None => tracing::warn!("PC renderer: no low addresses are to be had yet; they are asked for again with the renderer"),
    }
}

/// Fills `early` if it is empty. Where what it holds then begins, and its bytes.
fn reserve_into(early: &Mutex<Option<Second>>, reserve: impl FnOnce() -> Option<Second>) -> Option<(u64, u64)> {
    let mut early = early.lock().unwrap_or_else(|e| e.into_inner());
    if early.is_none() {
        *early = reserve();
    }
    early.as_ref().map(|second| (second.from, u64::from(second.granules) * GRANULE))
}

/// What `early` holds, which it gives away once; else what `reserve` finds.
fn take_or(early: &Mutex<Option<Second>>, reserve: impl FnOnce() -> Option<Second>) -> Option<Second> {
    let kept = early.lock().unwrap_or_else(|e| e.into_inner()).take();
    kept.or_else(reserve)
}

/// Takes a stretch of low addresses out of the process: nobody else is given them as long as it lives.
#[cfg(not(test))]
fn second() -> Option<Second> {
    take_or(&EARLY, low_addresses)
}

/// The same for tests, of which many have a space at the same time, more than there are low addresses for: it waits until one of them is through.
#[cfg(test)]
fn second() -> Option<Second> {
    let until = Instant::now() + std::time::Duration::from_secs(300);
    loop {
        let found = take_or(&EARLY, low_addresses);
        if found.is_some() || Instant::now() > until {
            return found;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn low_addresses() -> Option<Second> {
    for bytes in SECOND {
        let mut within =
            MEM_ADDRESS_REQUIREMENTS { LowestStartingAddress: (256 << 20) as *mut _, HighestEndingAddress: (SHORT - 1) as *mut _, Alignment: 0 };
        let mut parameter = MEM_EXTENDED_PARAMETER::default();
        parameter.Anonymous1._bitfield = MemExtendedParameterAddressRequirements.0 as u64;
        parameter.Anonymous2.Pointer = (&raw mut within).cast();
        // SAFETY: a plain reservation; the parameters live for the call.
        let at = unsafe { VirtualAlloc2(None, None, bytes as usize, MEM_RESERVE | VIRTUAL_ALLOCATION_TYPE(MEM_TOP_DOWN), PAGE_NOACCESS.0, Some(&mut [parameter])) } as u64;
        if at != 0 {
            // (Reservations begin on granules.)
            let granules = (bytes / GRANULE) as u32;
            return Some(Second::new(at, granules));
        }
    }
    None
}

impl Drop for Space {
    fn drop(&mut self) {
        self.mapper.settle();
        if let Some(reaper) = &self.reaper {
            reaper.flush();
        }
    }
}

impl Drop for Second {
    fn drop(&mut self) {
        if self.from == 0 {
            return;
        }
        // SAFETY: our own reservation, with nothing committed in it.
        let _ = unsafe { VirtualFree(self.from as *mut _, 0, MEM_RELEASE) };
    }
}

impl Second {
    fn new(from: u64, granules: u32) -> Self {
        Self {
            from,
            granules,
            of: HashMap::new(),
            at: HashMap::new(),
            free: ShortRanges::new(granules),
        }
    }

    fn permanent(&mut self, count: u64) -> Option<u32> {
        self.free.take(count.try_into().ok()?)
    }

    fn name(&mut self, first: u64, count: u32) -> Option<u32> {
        let n = self.free.take(count)?;
        self.of.insert((first, count), n);
        for k in 0..count {
            self.at.entry(first + u64::from(k)).or_default().push(n + k);
        }
        Some(n)
    }

    /// The memory behind a granule is gone: so are the second addresses with it. How many granules of them.
    fn forget(&mut self, granule: u64) -> u64 {
        let mut gone = 0;
        while let Some(&n) = self.at.get(&granule).and_then(|all| all.last()) {
            let Some((&(first, count), &from)) = self.of.iter().find(|((first, count), from)| {
                (**from..**from + count).contains(&n) && (*first..first + u64::from(*count)).contains(&granule)
            }) else {
                self.at.remove(&granule);
                break;
            };
            self.of.remove(&(first, count));
            self.free.give(from, count);
            for (k, g) in (first..first + u64::from(count)).enumerate() {
                if let Some(all) = self.at.get_mut(&g) {
                    all.retain(|&m| m != from + k as u32);
                    if all.is_empty() {
                        self.at.remove(&g);
                    }
                }
            }
            gone += u64::from(count);
        }
        gone
    }
}

impl Space {
    pub(crate) fn new(device: &ID3D12Device) -> Result<Space, String> {
        if !cvv::has(device) {
            return Err("the processor cannot write this card's memory in place (resizable BAR is off)".into());
        }
        Self::with(device, cvv::staged(device))
    }

    fn with(device: &ID3D12Device, staged: bool) -> Result<Space, String> {
        let second = second();
        Ok(Space {
            reaper: Reaper::shared(),
            staged,
            opt: super::dlss_inputs::says("LARP_PC_SPACE_OPT"),
            second_from: second.as_ref().map_or(0, |s| s.from),
            device: device.clone(),
            local_upload: !staged && cvv::on_card(device),
            benches: Mutex::default(),
            placement: Placement::new(),
            local_room: LocalRoom::new(
                super::dlss_inputs::says("LARP_PC_LOW_VRAM_OPT"),
                limit::spill_under(std::env::var("LARP_PC_SPACE_SPILL_UNDER_MB").ok().as_deref()),
            ),
            burst_stock: super::dlss_inputs::says("LARP_PC_SPACE_BURST_STOCK"),
            shadows: Shadows::configured(),
            copy: CopyOptions {
                runs: super::dlss_inputs::says("LARP_PC_SPACE_WRITE_RUNS"),
                stream: super::dlss_inputs::says("LARP_PC_SPACE_NT_COPY") && std::is_x86_feature_detected!("avx2"),
            },
            parts: (0..SPAN / STEP).map(|_| OnceLock::new()).collect(),
            shown: (0..SHOWS).map(|_| OnceLock::new()).collect(),
            backing: Mutex::new(Backing { second, ..Backing::default() }),
            copied_granules: AtomicUsize::new(0),
            mapper: Mapper::new(device)?,
            worker: AtomicBool::new(false),
            called: Condvar::new(),
            frame: AtomicU64::new(0),
            arena: OnceLock::new(),
            counts: Counts::default(),
        })
    }

    /// Who puts the memory there: queues that run lists wait for it ([`Mapper::wanted`]).
    pub(crate) fn mapper(&self) -> &Arc<Mapper> {
        &self.mapper
    }

    #[inline]
    fn part(&self, step: u64) -> Option<&Part> {
        self.parts.get(step as usize)?.get().map(|p| &**p)
    }

    /// The same, made if nothing of it was used yet. (`step` lies in the span.)
    fn part_of(&self, step: u64) -> &Part {
        self.parts[step as usize].get_or_init(|| {
            Box::new(Part {
                window: OnceLock::new(),
                earlier: Default::default(),
                in_earlier: (0..PER).map(|_| AtomicU8::new(0)).collect(),
                granules: (0..PER).map(|_| AtomicUsize::new(0)).collect(),
                also_before: (0..PER).map(|_| AtomicBool::new(false)).collect(),
                shown_at: (0..PER).map(|_| AtomicU16::new(0)).collect(),
                copied: OnceLock::new(),
                written: (0..PER).map(|_| AtomicU32::new(0)).collect(),
                unordered: OnceLock::new(),
                second: (0..PER).map(|_| AtomicU32::new(0)).collect(),
            })
        })
    }

    /// Where the processor finds a granule's memory (0: it has none).
    #[inline]
    fn granule(&self, g: u64) -> usize {
        self.part(g / PER).map_or(0, |p| Tile(p.granules[(g % PER) as usize].load(Acquire)).cpu())
    }

    /// How many of these bytes lie in explicitly spilled heaps. Takes no lock; what lies past the span counts for nothing.
    pub(crate) fn spilled_overlap(&self, address: u64, len: u64) -> u64 {
        if len == 0 || address >= SPAN || self.counts.spilled.load(Relaxed) == 0 {
            return 0;
        }
        let end = address.saturating_add(len).min(SPAN);
        (address / GRANULE..=(end - 1) / GRANULE)
            .filter(|&g| self.part(g / PER).is_some_and(|p| p.granules[(g % PER) as usize].load(Relaxed) & Tile::SPILL != 0))
            .map(|g| end.min((g + 1) * GRANULE) - address.max(g * GRANULE))
            .sum()
    }

    fn set_granule(&self, g: u64, tile: Tile) {
        let p = self.part_of(g / PER);
        if let Some(shadows) = &self.shadows && p.granules[(g % PER) as usize].load(Acquire) != 0 {
            shadows.invalidate(g * GRANULE, GRANULE);
        }
        p.granules[(g % PER) as usize].store(tile.0, Release);
        p.written[(g % PER) as usize].fetch_add(1, Release);
    }

    /// A number that changes when somebody has written one of the 64 KiB these bytes lie in ([`Self::write`]). `None`: nobody would see it (the
    /// title's own memory shown in place, the block of the frames' data), or there is no memory.
    pub(crate) fn stamp(&self, address: u64, len: u64) -> Option<u64> {
        if len == 0 || !Self::holds(address, len) || self.shown(address).is_some() || self.in_arena(address) {
            return None;
        }
        let mut all = 0;
        for g in address / GRANULE..=(address + len - 1) / GRANULE {
            let (p, i) = (self.part(g / PER)?, (g % PER) as usize);
            if p.granules[i].load(Acquire) == 0 {
                return None;
            }
            all += u64::from(p.written[i].load(Acquire));
        }
        Some(all)
    }

    fn also_before(&self, g: u64) -> bool {
        self.part(g / PER).is_some_and(|p| p.also_before[(g % PER) as usize].load(Acquire))
    }

    fn set_also_before(&self, g: u64, it: bool) {
        self.part_of(g / PER).also_before[(g % PER) as usize].store(it, Release);
    }

    /// The block of the title's own memory that stands for an address.
    #[inline]
    fn shown(&self, address: u64) -> Option<&Shown> {
        match self.shown_at(address / GRANULE) & BLOCK {
            0 => None,
            n => self.shown[usize::from(n) - 1].get(),
        }
    }

    /// See [`Part::shown_at`].
    #[inline]
    fn shown_at(&self, g: u64) -> u16 {
        self.part(g / PER).map_or(0, |p| p.shown_at[(g % PER) as usize].load(Acquire))
    }

    /// The title's own memory is shown at an address, and no buffer that both use lies there: a buffer of the card's may, soon, and then it is other
    /// memory at another address of the card's.
    #[inline]
    pub(crate) fn may_go(&self, address: u64) -> bool {
        address < SPAN && self.shown_at(address / GRANULE) & (LOOSE | NAMED) != 0
    }

    /// The window an address lies in, if there is one yet.
    #[inline]
    fn window_at(&self, address: u64) -> Option<&Window> {
        self.part(address / STEP)?.window.get()
    }

    /// The buffer an address lies in and the place in it (below [`STEP`]). `None` where nothing was ever put.
    #[inline]
    pub(crate) fn place(&self, address: u64) -> Option<(&ID3D12Resource, u64)> {
        if let Some(s) = self.shown(address) {
            return Some((&s.resource, address - s.from));
        }
        Some((&self.window_at(address)?.resource, address % STEP))
    }

    /// Resolve the resource, offset, extent and ordinary VA for a descriptor
    /// from one lookup. Twelve-byte texels may still select a different window.
    #[inline]
    pub(super) fn buffer_place(&self, address: u64) -> Option<(&ID3D12Resource, u64, u64, u64)> {
        if let Some(s) = self.shown(address) {
            let at = address - s.from;
            return Some((&s.resource, at, s.to - address, s.va + at));
        }
        let w = self.window_at(address)?;
        let at = address % STEP;
        Some((&w.resource, at, 2 * STEP - at, w.va + at))
    }

    /// How many bytes from an address on lie in the buffer [`Self::place`] says.
    pub(crate) fn room(&self, address: u64) -> u64 {
        self.shown(address).map_or(2 * STEP - address % STEP, |s| s.to - address)
    }

    /// How many of `len` bytes from an address on have the same kind of memory, and lie in that buffer.
    pub(crate) fn run(&self, address: u64, len: u64) -> u64 {
        let of = |g| self.shown_at(g) & BLOCK;
        let (first, last) = (address / GRANULE, (address + len.max(1) - 1) / GRANULE);
        let end = (first + 1..=last).find(|&g| of(g) != of(first)).map_or(address + len, |g| g * GRANULE);
        (end - address).min(self.room(address))
    }

    /// The card's address of a title address (0 where nothing was ever put).
    #[inline]
    pub(crate) fn va(&self, address: u64) -> u64 {
        if let Some(s) = self.shown(address) {
            return s.va + (address - s.from);
        }
        self.window_at(address).map_or(0, |w| w.va + address % STEP)
    }

    /// What lies at one of the card's addresses, for the report of a card that stopped.
    pub(crate) fn what_is(&self, va: u64) -> Option<String> {
        if let Some(s) = self.shown.iter().filter_map(OnceLock::get).find(|s| va.wrapping_sub(s.va) < s.to - s.from) {
            return Some(format!("the title's own memory at {:#x}, shown in place ({:#x} to {:#x})", s.from + (va - s.va), s.from, s.to));
        }
        for (step, p) in self.parts.iter().enumerate().filter_map(|(step, p)| Some((step as u64, p.get()?))) {
            for (earlier, w) in [&p.window, &p.earlier[0], &p.earlier[1]].into_iter().enumerate().filter_map(|(i, w)| Some((i as u64, w.get()?))) {
                if va.wrapping_sub(w.va) >= 2 * STEP {
                    continue;
                }
                let address = (step * STEP + (va - w.va)).wrapping_sub(earlier * GRANULE);
                let g = address / GRANULE;
                // (Nobody waits for a lock when everything has stopped.)
                let books = self.backing.try_lock().ok();
                let held = books.as_ref().map_or("?".into(), |b| b.users(g).to_string());
                let shows = books.as_ref().is_some_and(|b| b.shown.contains_key(&(step as u32, earlier as u8, ((va - w.va) / GRANULE) as u32)));
                return Some(format!(
                    "the title's {address:#x} in the window of {:#x} that begins {earlier} granules early: {}, held by {held}, {} there{}",
                    step * STEP,
                    if self.granule(g) == 0 { "no memory of its own" } else { "memory behind it" },
                    if shows { "a tile is shown" } else { "nothing is shown" },
                    if self.in_arena(address) { ", the frames' data" } else { "" },
                ));
            }
        }
        None
    }

    /// The same for an address nothing was put at yet: a view may name it (what has no memory reads as nothing).
    pub(crate) fn place_of_any(&self, address: u64) -> Option<(&ID3D12Resource, u64)> {
        if address >= SPAN {
            return None;
        }
        if self.opt && let Some(place) = self.place(address) {
            return Some(place);
        }
        if self.opt || self.shown(address).is_none() && self.window_at(address).is_none() {
            let _one = self.lock();
            self.window(address / STEP).ok()?;
        }
        self.place(address)
    }

    /// The title address of one the processor used: the engine writes its arena where the card's memory is mapped, and hands such a
    /// pointer on as the address in places.
    #[inline]
    pub(crate) fn title_address(&self, a: u64) -> u64 {
        match self.arena.get() {
            Some(b) if a.wrapping_sub(b.cpu) < b.len => b.address + (a - b.cpu),
            _ => a,
        }
    }

    /// The engine is done with a stretch of memory the processor reads too: the card is to see it ([`Cached::written_back`]). `false`: it is
    /// memory of another kind, where the card sees everything as soon as it is written.
    ///
    /// # Safety
    /// See there.
    pub(crate) unsafe fn written_back(&self, at: usize, bytes: usize) -> bool {
        // SAFETY: the caller's.
        self.arena.get().and_then(|b| b.cached.as_ref()).is_some_and(|c| unsafe { c.written_back(at, bytes) })
    }

    /// The same for a large stretch in which others may be at work ([`Cached::written_back_whole`]).
    ///
    /// # Safety
    /// See there.
    pub(crate) unsafe fn written_back_whole(&self, at: usize, bytes: usize) {
        if let Some(c) = self.cached() {
            // SAFETY: the caller's.
            unsafe { c.written_back_whole(at, bytes) };
        }
    }

    /// Bytes at a title address in the block of [`Self::arena`] were written in place, and are done with.
    pub(crate) fn in_place(&self, address: u64, len: u64) {
        if self.in_arena(address)
            && let Some(at) = self.pointer(address)
        {
            // SAFETY: in the block, which is one piece for the processor.
            unsafe { self.written_back(at as usize, len as usize) };
        }
    }

    /// The part of the frames' data the processor reads too.
    pub(crate) fn cached(&self) -> Option<&Cached> {
        self.arena.get()?.cached.as_ref()
    }

    /// The bytes at a title address are in the block of [`Self::arena`].
    #[inline]
    pub(crate) fn in_arena(&self, address: u64) -> bool {
        self.arena.get().is_some_and(|b| address.wrapping_sub(b.address) < b.len)
    }

    fn lock(&self) -> MutexGuard<'_, Backing> {
        self.backing.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The window of a step, made at its first use (under the backing's lock).
    fn window(&self, at: u64) -> Result<&Window, String> {
        self.window_from(at, 0)
    }

    /// The same, or the one that begins one or two granules before the step does.
    fn window_from(&self, at: u64, earlier: u32) -> Result<&Window, String> {
        if at >= SPAN / STEP {
            return Err("past the span".into());
        }
        let part = self.part_of(at);
        let cell = if earlier == 0 { &part.window } else { &part.earlier[earlier as usize - 1] };
        if let Some(w) = cell.get() {
            return Ok(w);
        }
        let desc = buffer_desc(2 * STEP, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        let mut resource: Option<ID3D12Resource> = None;
        // SAFETY: a plain creation.
        unsafe { self.device.CreateReservedResource(&desc, D3D12_RESOURCE_STATE_COMMON, None, &mut resource) }.map_err(err("a window"))?;
        let resource = resource.ok_or("no window")?;
        // SAFETY: a name for reports; the text is copied.
        let _ = unsafe { resource.SetName(&HSTRING::from(format!("window {:#x} -{earlier}", at * STEP))) };
        // SAFETY: a plain query.
        let va = unsafe { resource.GetGPUVirtualAddress() };
        Ok(cell.get_or_init(|| Window { resource, va }))
    }

    /// Where else a granule is shown: the windows that begin earlier (the step, how many granules), and its place in them.
    fn seen_earlier(&self, g: u64) -> impl Iterator<Item = (u64, u32, u32)> + use<> {
        let bits = self.part(g / PER).map_or(0, |p| p.in_earlier[(g % PER) as usize].load(Acquire));
        (0..4u32).filter(move |b| bits >> b & 1 != 0).map(move |b| {
            let (step, earlier) = (g / PER - u64::from(b / 2), b % 2 + 1);
            (step, earlier, (g - step * PER) as u32 + earlier)
        })
    }

    /// A place for a view of 12-byte texels that begins at an address: a buffer, the place in it, a multiple of 12, and how many bytes lie
    /// there from it on. The `len` bytes are shown there from now on, with whatever memory they have or get. `None`: the address is no
    /// multiple of 4, it lies outside, or in the first granules of a block of the title's own memory, which has nothing in front.
    pub(crate) fn on_twelve(&self, address: u64, len: u64) -> Option<(&ID3D12Resource, u64, u64)> {
        let (buffer, at) = self.place_of_any(address)?;
        let (off, room) = ((at % 12) as u32, self.room(address));
        if off == 0 {
            return Some((buffer, at, room));
        }
        if off % 4 != 0 {
            return None;
        }
        if let Some(s) = self.shown(address) {
            let later = off / 4;
            let from = u64::from(later) * GRANULE;
            if at < from {
                return None;
            }
            let cell = &s.later[later as usize - 1];
            if cell.get().is_none() {
                let made = self.over(&s.heap, from, s.to - s.from - from, s.flags).ok()?;
                let _ = cell.set(made);
            }
            return Some((cell.get()?, at - from, room));
        }
        let earlier = 3 - off / 4;
        let (step, more) = (address / STEP, u64::from(earlier) * GRANULE);
        // (The last granules of the window's second half have moved out of it.)
        let last = ((address + len.max(1) - 1) / GRANULE).min((step + 2) * PER - 1 - u64::from(earlier));
        let bit = |g: u64| 1u8 << (earlier - 1 + 2 * (g / PER - step) as u32);
        let fresh = |g: &u64| self.part(g / PER).is_none_or(|p| p.in_earlier[(g % PER) as usize].load(Acquire) & bit(*g) == 0);
        if (address / GRANULE..=last).any(|g| fresh(&g)) {
            let mut b = self.lock();
            let all: Vec<u64> = (address / GRANULE..=last).filter(fresh).collect();
            let mut runs = Runs::default();
            for g in &all {
                if let Some(&tile) = b.places.get(g) {
                    runs.add(step, earlier, (g - step * PER) as u32 + earlier, tile);
                }
            }
            self.window_from(step, earlier).ok()?;
            self.map(&mut b, runs.0).ok()?;
            for &g in &all {
                self.part_of(g / PER).in_earlier[(g % PER) as usize].fetch_or(bit(g), Release);
            }
            self.counts.earlier.fetch_add(all.len() as u64, Relaxed);
        }
        Some((&self.part(step)?.earlier[earlier as usize - 1].get()?.resource, at + more, room - more))
    }

    /// Whether the bytes lie in the span, all of them.
    #[inline]
    pub(crate) fn holds(address: u64, len: u64) -> bool {
        address != 0 && address < SPAN && len <= SPAN - address
    }

    /// The granules some bytes touch, each with whether the window the bytes begin in holds it in its second half.
    fn touched(address: u64, len: u64) -> impl Iterator<Item = (u64, bool)> {
        let own = address / STEP;
        (address / GRANULE..=(address + len.max(1) - 1) / GRANULE).map(move |g| (g, g * GRANULE / STEP != own))
    }

    /// The card address and short address of a view already backed in one granule.
    /// A permanent arena view can also span granules. Callers need a usable short address:
    /// shown memory and missing aliases still take the normal path (including constant copies).
    #[inline]
    pub(super) fn backed_view(&self, address: u64, len: u64) -> Option<(u64, u64)> {
        if address == 0 {
            return None;
        }
        if len > GRANULE - address % GRANULE {
            return self.known_bytes(address, len).filter(|&(_, short)| short != 0);
        }
        let p = self.part(address / STEP)?;
        let i = (address % STEP / GRANULE) as usize;
        if p.shown_at[i].load(Acquire) & BLOCK != 0 || Tile(p.granules[i].load(Acquire)).cpu() == 0 {
            return None;
        }
        let short = if address + len <= SHORT {
            address
        } else if let Some(b) = self.arena.get().filter(|b| address.wrapping_sub(b.address) < b.named) {
            (b.short != 0).then(|| b.short + (address - b.address))?
        } else {
            let index = p.second[i].load(Acquire).checked_sub(1)?;
            self.second_from + u64::from(index) * GRANULE + address % GRANULE
        };
        Some((p.window.get()?.va + address % STEP, short))
    }

    fn pages(g: u64, address: u64, len: u64) -> u16 {
        let base = g * GRANULE;
        let first = address.saturating_sub(base) / 4096;
        let last = (address + len - 1 - base).min(GRANULE - 1) / 4096;
        (u16::MAX << first) & (u16::MAX >> (15 - last))
    }

    /// Conservative fallback when descriptor lifetime tracking is disabled.
    pub(super) fn unordered_view(&self, address: u64, len: u64) {
        let Some(shadows) = &self.shadows else { return };
        let len = len.min(SPAN.saturating_sub(address));
        if len == 0 || self.in_arena(address) && self.in_arena(address + len - 1) {
            return;
        }
        let mut fresh = false;
        for (g, _) in Self::touched(address, len) {
            let masks = self.part_of(g / PER).unordered.get_or_init(|| (0..PER).map(|_| AtomicU16::new(0)).collect());
            let pages = Self::pages(g, address, len);
            fresh |= masks[(g % PER) as usize].fetch_or(pages, Release) & pages != pages;
        }
        // Retire pre-existing entries before this descriptor is published.
        // The permanent mask covers later bindings, copies and remaps.
        if fresh {
            let first = address & !4095;
            shadows.invalidate(first, (address + len).next_multiple_of(4096) - first);
        }
    }

    #[cfg(test)]
    pub(super) fn shadow_backed(&self, address: u64, len: u64) -> bool {
        self.shadow_backing(address, len) == ShadowBacking::Separate
    }

    /// Distinguish a live writable descriptor from other reasons an unlock
    /// cannot be diffed, without walking the same ranges twice for profiling.
    pub(super) fn shadow_backing(&self, address: u64, len: u64) -> ShadowBacking {
        if self.arena.get().is_some_and(|a| address < a.address + a.len && address + len > a.address) {
            return ShadowBacking::Other;
        }
        if self.shadows.as_ref().is_some_and(|s| s.guarded(address, len)) {
            return ShadowBacking::Writable;
        }
        let separate = Self::touched(address, len).all(|(g, over)| {
            let Some(p) = self.part(g / PER) else { return false };
            let i = (g % PER) as usize;
            p.granules[i].load(Acquire) != 0 && p.shown_at[i].load(Acquire) & BLOCK == 0
                && (!over || p.also_before[i].load(Acquire))
                && p.unordered.get().is_none_or(|masks| masks[i].load(Acquire) & Self::pages(g, address, len) == 0)
        });
        if separate { ShadowBacking::Separate } else { ShadowBacking::Other }
    }

    /// Whether memory stands behind all of the bytes, in the window they begin in too.
    pub(crate) fn backed(&self, address: u64, len: u64) -> bool {
        if !Self::holds(address, len) {
            return false;
        }
        if let Some(s) = self.shown(address) {
            return address + len <= s.to;
        }
        // Resolve a step once. Keep the per-tile alias checks across seams.
        if self.opt && len <= STEP - address % STEP {
            let Some(p) = self.part(address / STEP) else { return false };
            let first = address % STEP / GRANULE;
            let past = (address % STEP + len.max(1)).div_ceil(GRANULE);
            return p.granules[first as usize..past as usize].iter().all(|a| Tile(a.load(Acquire)).cpu() != 0);
        }
        Self::touched(address, len)
            .all(|(g, over)| self.granule(g) != 0 && (!over || self.also_before(g)))
    }

    /// Shows the title's own memory at these bytes to the card in place: from now on both see what the other writes there. Where memory of
    /// the card stands behind them already it stays (`Ok(false)`).
    pub(crate) fn show(&self, address: u64, len: u64, wants: Wants) -> Result<bool, String> {
        if !Self::holds(address, len) || len > STEP {
            self.counts.outside.fetch_add(1, Relaxed);
            return Err(format!("{address:#x} and {len} bytes behind it have no window"));
        }
        // (All of it is, and whoever needs it for good has said so.)
        let there = |(g, _)| self.shown_at(g) != 0 && (wants == Wants::Perhaps || self.shown_at(g) & LOOSE == 0);
        let end = address + len.max(1);
        let in_one = || self.shown(address).is_some_and(|s| address + len <= s.to);
        if wants != Wants::Buffer && in_one() && Self::touched(address, len).all(there) {
            return Ok(true);
        }
        let mut b = self.lock();
        if Self::touched(address, len).any(|(g, _)| b.places.contains_key(&g)) {
            return Ok(false);
        }
        if let Err(why) = self.show_locked(address, len, &wants) {
            self.counts.not_shown.fetch_add(1, Relaxed);
            return Err(why);
        }
        if wants != Wants::Perhaps {
            for (g, _) in Self::touched(address, len) {
                let meant = b.meant.entry(g).or_default();
                if let Wants::Always(who) = wants {
                    let begin = g * GRANULE;
                    let (from, to) = ((address.max(begin) - begin) as u32, (end.min(begin + GRANULE) - begin) as u32);
                    let named = meant.named.get_or_insert_with(|| Named { who, from, to, frame: self.frame.load(Relaxed) });
                    (named.from, named.to) = (named.from.min(from), named.to.max(to));
                } else {
                    meant.buffers += 1;
                }
                let bits = if meant.buffers == 0 { NAMED } else { 0 };
                self.needed(g, bits);
            }
        }
        if says()
            && let Wants::Always(who) = wants
        {
            tracing::info!("space: {who} names {len} bytes at {address:#x}, frame {}", self.frame.load(Relaxed));
        }
        Ok(true)
    }

    /// The buffer is gone that both used ([`Wants::Buffer`]).
    pub(crate) fn no_longer(&self, address: u64, len: u64) {
        let mut b = self.lock();
        for (g, _) in Self::touched(address, len) {
            let Some(meant) = b.meant.get_mut(&g) else { continue };
            meant.buffers = meant.buffers.saturating_sub(1);
            if meant.buffers == 0 {
                let named = meant.named.is_some();
                if !named {
                    b.meant.remove(&g);
                }
                self.needed(g, if named { NAMED } else { LOOSE });
            }
        }
    }

    /// Writes down who needs a granule of the title's memory that is shown: [`LOOSE`], [`NAMED`], or nought for buffers that both use.
    fn needed(&self, g: u64, bits: u16) {
        // (Under the lock, as all that changes it.)
        let at = &self.part_of(g / PER).shown_at[(g % PER) as usize];
        at.store(at.load(Relaxed) & BLOCK | bits, Release);
    }

    #[cfg(test)]
    pub(crate) fn opened_by_address(&self) -> u64 {
        self.counts.by_address.load(Relaxed)
    }

    /// The card sees the title's own memory at an address.
    #[cfg(test)]
    pub(crate) fn is_shown(&self, address: u64) -> bool {
        address < SPAN && self.shown(address).is_some()
    }

    /// `asks`: who, for the log.
    fn show_locked(&self, address: u64, len: u64, asks: &dyn std::fmt::Debug) -> Result<(), String> {
        let end = address + len.max(1);
        let blocks = self.counts.shows.load(Relaxed) as usize;
        // (Opened already, while the card had memory of its own for these bytes.)
        if let Some(n) = self.shown.iter().take(blocks).position(|s| s.get().is_some_and(|s| s.from <= address && end <= s.to)) {
            self.lies_in(n, address, end);
            return Ok(());
        }
        let cell = self.shown.get(blocks).ok_or("too many blocks of the title's memory")?;
        let made = self.open(address, end, asks)?;
        let (from, to) = (made.from, made.to);
        let _ = cell.set(made);
        self.counts.shows.fetch_add(1, Relaxed);
        self.counts.shown.fetch_add(to - from, Relaxed);
        self.lies_in(blocks, address, end);
        Ok(())
    }

    /// These bytes are those of block `n` of the title's memory from now on, but for the granules the card has memory of its own for. As far as
    /// this knows nobody needs those to be that were not yet.
    fn lies_in(&self, n: usize, from: u64, to: u64) {
        for g in from / GRANULE..to.div_ceil(GRANULE) {
            if self.granule(g) == 0 {
                let loose = match self.shown_at(g) {
                    0 => LOOSE,
                    before => before & !BLOCK,
                };
                self.part_of(g / PER).shown_at[(g % PER) as usize].store((n as u16 + 1) | loose, Release);
            }
        }
    }

    /// Opens the title's memory with these bytes in it for the card.
    fn open(&self, address: u64, end: u64, asks: &dyn std::fmt::Debug) -> Result<Shown, String> {
        let device: ID3D12Device13 = self.device.cast().map_err(err("a device that opens memory in place"))?;
        let (from, to, heap) = match pieces::around(address as usize) {
            Some(piece) if end > piece.to as u64 => return Err(format!("bytes in two pieces of the title's memory at {address:#x}, {} bytes", end - address)),
            Some(pieces::Piece { from, to, heap: Some(heap) }) => {
                // (It was opened when it was new, and let go until somebody wants to see it.)
                let its = heap.cast::<ID3D12Pageable>().map_err(err("a heap that comes and goes"))?;
                // SAFETY: a heap over memory that stays.
                unsafe { device.MakeResident(&[Some(its)]) }.map_err(err("memory of the title's in reach of the card"))?;
                (from as u64, to as u64, Ok(heap))
            }
            // Memory that came from somewhere else: no more of it than somebody asks for, because of what that does to it (see [`pieces`]).
            _ => {
                /// How many are told of; with `LARP_PC_RENDER_SPACE=1` all.
                const TOLD: u64 = 16;
                let (from, to) = Self::committed(address, end)?;
                if self.counts.by_address.fetch_add(1, Relaxed) < TOLD || says() {
                    tracing::warn!("space: {} bytes at {address:#x} are opened by their address, and stay with this program: {asks:?}", end - address);
                }
                // SAFETY: committed memory of the title's, whole granules of one allocation.
                (from, to, unsafe { device.OpenExistingHeapFromAddress1(from as *const _, (to - from) as usize) })
            }
        };
        let heap: ID3D12Heap = heap.map_err(err("opening memory in place"))?;
        // Memory the processor writes combined is for the card to read only.
        let both = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS | D3D12_RESOURCE_FLAG_ALLOW_CROSS_ADAPTER;
        let made = |flags| self.over(&heap, 0, to - from, flags).map(|r| (r, flags));
        let (resource, flags) = made(both).or_else(|_| made(D3D12_RESOURCE_FLAG_ALLOW_CROSS_ADAPTER))?;
        // SAFETY: a plain query.
        let va = unsafe { resource.GetGPUVirtualAddress() };
        Ok(Shown { resource, va, from, to, later: Default::default(), heap, flags })
    }

    /// The whole granules some bytes lie in, if there is memory behind them that was asked for at one time.
    fn committed(address: u64, end: u64) -> Result<(u64, u64), String> {
        let (from, to) = (address / GRANULE * GRANULE, end.next_multiple_of(GRANULE));
        let (mut at, mut allocation) = (from, None);
        while at < to {
            let mut m = MEMORY_BASIC_INFORMATION::default();
            // SAFETY: a plain query into our own structure.
            let known = unsafe { VirtualQuery(Some(at as *const _), &mut m, size_of_val(&m)) } != 0;
            let good = known && m.State == MEM_COMMIT && m.Protect & (PAGE_NOACCESS | PAGE_GUARD) == PAGE_PROTECTION_FLAGS(0);
            if !good || *allocation.get_or_insert(m.AllocationBase) != m.AllocationBase {
                return Err(format!("no committed memory of the title's in one piece at {address:#x}, {} bytes ({from:#x} to {to:#x})", end - address));
            }
            at = m.BaseAddress as u64 + m.RegionSize as u64;
        }
        Ok((from, to))
    }

    /// A buffer over some of a heap that is the title's own memory. (`from` is a whole number of granules.)
    fn over(&self, heap: &ID3D12Heap, from: u64, bytes: u64, flags: D3D12_RESOURCE_FLAGS) -> Result<ID3D12Resource, String> {
        let mut resource: Option<ID3D12Resource> = None;
        // SAFETY: a plain buffer inside the heap.
        unsafe { self.device.CreatePlacedResource(heap, from, &buffer_desc(bytes, flags), D3D12_RESOURCE_STATE_COMMON, None, &mut resource) }
            .map_err(err("a buffer over memory in place"))?;
        resource.ok_or("no buffer over memory in place".into())
    }

    /// Puts memory behind the bytes where none is yet. It returns when lists on any queue may use them.
    pub(crate) fn back(&self, address: u64, len: u64) -> Result<(), String> {
        if self.backed(address, len) {
            return Ok(());
        }
        self.back_locked(&mut self.lock(), address, len, false)
    }

    /// A buffer lies in the bytes from now on that only the card uses, and the processor where the engine says so: memory stands behind them until it
    /// is let go. `Ok(true)`: some of them were the title's own memory shown in place, and are the card's now, elsewhere: whatever names them by the
    /// card's address has to be told.
    pub(crate) fn hold(&self, address: u64, len: u64) -> Result<bool, String> {
        let mut b = self.lock();
        let shown = Self::holds(address, len) && len <= STEP && Self::touched(address, len).any(|(g, _)| self.shown_at(g) != 0);
        // Something else may lie in the same 64 KiB that needs the title's memory there, or was given it because of such a one. What was only named by
        // addresses in this buffer was this buffer, before the engine said so, or is gone: no two things lie at one address.
        let end = address + len.max(1);
        let with = Self::touched(address, len).map(|(g, _)| g).find(|&g| shown && self.shown_at(g) != 0 && b.shared(g, address, end));
        let needed = with.is_some();
        if let Some(g) = with {
            /// How many are told of; with `LARP_PC_RENDER_SPACE=1` all.
            const TOLD: u64 = 32;
            if says() || self.counts.with_others.load(Relaxed) < TOLD {
                let held = b.users(g);
                let (buffers, named) = b.meant.get(&g).map_or((0, None), |m| (m.buffers, m.named.as_ref()));
                let named = named.map(|n| format!(", {} named its bytes {}..{} in frame {}", n.who, n.from, n.to, n.frame)).unwrap_or_default();
                tracing::info!(
                    "space: {len} bytes of the card's at {address:#x} lie with others in the title's memory, frame {}: in the 64 KiB at {:#x} are {held} \
                     others of the card's and {buffers} buffers both use{named}",
                    self.frame.load(Relaxed),
                    g * GRANULE
                );
            }
            // Then all of it is that, as far as it goes: a buffer has one address on the card. (Where that cannot be, what is left gets the card's.)
            self.counts.with_others.fetch_add(1, Relaxed);
            if self.show_locked(address, len, &"what lies there with others").is_err() {
                self.counts.not_shown.fetch_add(1, Relaxed);
            }
        }
        self.back_locked(&mut b, address, len, shown && !needed)?;
        if needed && !self.backed(address, len) {
            const TOLD: u64 = 16;
            if self.counts.in_two.fetch_add(1, Relaxed) < TOLD {
                tracing::warn!("space: {len} bytes at {address:#x} begin in the card's memory and end in the title's: no address of the card's has them all");
            }
        }
        for (g, _) in Self::touched(address, len) {
            if shown && !needed {
                b.meant.remove(&g);
            }
            b.held.entry(g).or_default().users += 1;
            self.forget_copy(&mut b, g);
        }
        self.copied_granules.store(b.copied.len(), Release);
        Ok(shown && !needed)
    }

    /// As [`Self::hold`], for memory that shaders write in every frame: new heaps for it are the card's even where those of other buffers go beside it
    /// ([`Placement::spill_now`]). Windows then puts away what counts less, as it does for a buffer that had all of its memory from the start.
    pub(super) fn hold_on_card(&self, address: u64, len: u64) -> Result<bool, String> {
        {
            let mut b = self.lock();
            b.on_card = true;
            let done = self.back_locked(&mut b, address, len, false);
            b.on_card = false;
            done?;
        }
        self.hold(address, len)
    }

    /// How many of these bytes have memory that is not the card's.
    pub(super) fn beside_card(&self, address: u64, len: u64) -> u64 {
        let b = self.lock();
        Self::touched(address, len).filter(|(g, _)| b.places.get(g).is_some_and(|tile| b.heap(tile.0).is_ok_and(|heap| !heap.local))).count() as u64 * GRANULE
    }

    /// Whether any granule in `[address, address + len)` is showing the title's own memory in place.
    pub(crate) fn any_shown(&self, address: u64, len: u64) -> bool {
        Self::holds(address, len) && Self::touched(address, len).any(|(g, _)| self.shown_at(g) != 0)
    }

    /// Whether the window these bytes begin in shows nothing there, not even a tile of a buffer that is gone ([`Self::frame`]): it reads as noughts.
    pub(super) fn shows_nothing(&self, address: u64, len: u64) -> bool {
        let b = self.lock();
        Self::holds(address, len) && !Self::touched(address, len).any(|(g, _)| b.shown.contains_key(&((g / PER) as u32, 0, (g % PER) as u32)))
    }

    fn forget_copy(&self, b: &mut Backing, g: u64) {
        if b.copied.remove(&g) && self.opt {
            self.part_of(g / PER).mark_copy(g, false);
        }
    }

    /// Whether any granule in `[address, address + len)` was populated by [`Self::copy_for_now`].
    pub(crate) fn any_copied(&self, address: u64, len: u64) -> bool {
        let count = self.copied_granules.load(Acquire);
        if count == 0 || !Self::holds(address, len) {
            return false;
        }
        if self.opt {
            let first = address / GRANULE;
            let last = (address + len.max(1) - 1) / GRANULE;
            if count != PUBLISHING_COPY && first / 64 == last / 64 {
                return self.part(first / PER).is_some_and(|p| p.copied_in_word(first, last));
            }
            return self.lock().copied.range(first..=last).next().is_some();
        }
        let b = self.lock();
        Self::touched(address, len).any(|(g, _)| b.copied.contains(&g))
    }

    fn hold_for_copy(&self, address: u64, len: u64) -> Result<Option<Vec<(u64, u64)>>, String> {
        let mut b = self.lock();
        if !Self::holds(address, len) || len > STEP {
            return Ok(None);
        }
        if Self::touched(address, len).any(|(g, _)| self.shown_at(g) != 0) {
            return Ok(None);
        }
        // A recorder which observes a newly backed tile must also observe
        // either this marker or the completed bitmap publication below.
        if self.opt {
            self.copied_granules.store(PUBLISHING_COPY, Release);
        }
        if let Err(why) = self.back_locked(&mut b, address, len, false) {
            if self.opt {
                self.copied_granules.store(b.copied.len(), Release);
            }
            return Err(why);
        }
        let end = address + len.max(1);
        let mut writes = Vec::new();
        for (g, _) in Self::touched(address, len) {
            let entry = b.held.entry(g).or_default();
            let was_free = entry.users == 0;
            entry.users += 1;
            if was_free || b.copied.contains(&g) {
                if b.copied.insert(g) && self.opt {
                    self.part_of(g / PER).mark_copy(g, true);
                }
                let lo = address.max(g * GRANULE);
                let hi = end.min((g + 1) * GRANULE);
                if hi > lo {
                    writes.push((lo, hi - lo));
                }
            }
        }
        self.copied_granules.store(b.copied.len(), Release);
        Ok(Some(writes))
    }

    /// The card gets a copy of bytes of streamed memory that no buffer is announced for (any more), for the lists of the frames until nobody reads them.
    ///
    /// Shown in place, the page would be opened by its address for good, so a buffer starting in the 64 KiB before it would have its end nowhere.
    /// Returns `Ok(false)` when any touched granule is already shown in place so the caller can fall back to the in-place path.
    pub(crate) fn copy_for_now(&self, address: u64, len: u64) -> Result<bool, String> {
        if self.any_shown(address, len) {
            return Ok(false);
        }
        let mut there = vec![0; len as usize];
        if !files::copied(address, &mut there) {
            return Err(format!("no memory of the title's to copy at {address:#x}, {len} bytes"));
        }
        let Some(writes) = self.hold_for_copy(address, len)? else {
            return Ok(false);
        };
        let mut done = Ok(());
        for (at, bytes) in writes {
            let offset = (at - address) as usize;
            // SAFETY: our own buffer slice within `there`, and the held granule is owned by `copy_for_now`.
            if let Err(why) = unsafe { self.write(at, there[offset..].as_ptr(), bytes) } {
                done = Err(why);
                break;
            }
        }
        self.let_go(address, len);
        done.map(|()| true)
    }

    /// The buffer that lay there is gone.
    pub(crate) fn let_go(&self, address: u64, len: u64) {
        if !Self::holds(address, len) {
            return;
        }
        let mut b = self.lock();
        let frame = self.frame.load(Relaxed);
        for (g, _) in Self::touched(address, len) {
            let Some(held) = b.held.get_mut(&g).filter(|h| h.users != 0) else { continue };
            held.users -= 1;
            if held.users == 0 {
                held.leaving += 1;
                b.leaving.push_back((frame, g));
            }
        }
    }

    /// How many frames there were.
    pub(crate) fn frames(&self) -> u64 {
        self.frame.load(Relaxed)
    }

    /// The pressure as far as it says what is kept ready ([`stock_pressure`]).
    fn stock_pressure(&self) -> Pressure {
        stock_pressure(self.burst_stock, limit::pressure(), capacity(), card::seen(), super::strayed::known())
    }

    /// The pressure as far as it says where new buffers go.
    fn pressure(&self) -> Pressure {
        let local = self.bytes_on_card();
        if limit::remaking() && self.local_room.stays_for_now(local) {
            return Pressure::Normal;
        }
        self.local_room.pressure(self.stock_pressure(), local)
    }

    /// A heap was made on the card: counts it if the pressure alone would have had it elsewhere.
    fn stayed(&self) {
        if self.stock_pressure() == Pressure::Tight && self.pressure() != Pressure::Tight {
            self.counts.stayed.fetch_add(1, Relaxed);
        }
    }

    /// A frame ended: memory nobody has held for [`FRAMES`] of them is free for others.
    pub(crate) fn frame(&self) {
        // (While Windows puts some of ours away, no more of it belongs on the card, nor right after it refused some.)
        let settled = super::frames::world_for().is_some_and(|d| d >= Falls::WITHIN) && !tequila_input::on_loading_screen();
        self.local_room.look(Instant::now(), capacity(), self.bytes_on_card(), settled, || {
            card::memory_used().filter(|_| super::strayed::known() < super::strayed::WORTH_A_WORD && !card::refused())
        });
        limit::publish_room_left(self.placement.spill && self.local_room.fits(self.bytes_on_card()));
        let now = self.frame.fetch_add(1, Relaxed) + 1;
        let mut b = self.lock();
        while let Some(&(since, g)) = b.leaving.front()
            && since + FRAMES <= now
        {
            b.leaving.pop_front();
            // (Held again since: it leaves another time.)
            let Some(held) = b.held.get_mut(&g) else { continue };
            held.leaving -= 1;
            if held.users != 0 || held.leaving != 0 {
                continue;
            }
            b.held.remove(&g);
            if !b.meant.contains_key(&g) && b.return_tile(g, now) {
                // Its old place in the window still shows the tile until the address is used again: nothing reads there.
                self.set_granule(g, Tile(0));
                self.set_also_before(g, false);
                self.forget_copy(&mut b, g);
                self.copied_granules.store(b.copied.len(), Release);
                if let Some(second) = &mut b.second {
                    if let Some(p) = self.part(g / PER) {
                        p.second[(g % PER) as usize].store(0, Release);
                    }
                    let gone = second.forget(g);
                    self.counts.second.fetch_sub(gone, Relaxed);
                }
                self.counts.given_back.fetch_add(GRANULE, Relaxed);
            }
        }
        let mut reserve = Reserve::current(self.stock_pressure());
        // Do not dismantle the worker's startup stock while it is still preparing the first world.
        if reserve.immediate && now < 150 && self.worker.load(Acquire) && !super::frames::world_drawn() && limit::pressure() != Pressure::Tight {
            reserve.immediate = false;
        }
        self.heaps_go(&mut b, now, reserve);
        if self.worker.load(Acquire) {
            let to_do = self.refill(&b, reserve).is_some() || b.gone.front().is_some_and(|(sent, _)| *sent <= self.mapper.done());
            drop(b);
            if to_do {
                self.called.notify_one();
            }
        } else {
            let gone = self.past(&mut b);
            drop(b);
            self.let_heaps_go(gone, false);
        }
    }

    /// Makes heaps ahead of need and gives those nothing leads to any more back to the card, until the process ends: a heap takes a millisecond
    /// or two either way, which nobody who loads or draws should wait. (Where nobody is in here it happens where it comes up.)
    pub(crate) fn work(&self) {
        self.worker.store(true, Release);
        self.first_heaps();
        loop {
            if let Err(why) = self.round(true) {
                // (Whoever needs one at once will say the same, and what went wrong for it.)
                tracing::warn!(why, "PC renderer: no memory of the card's ahead of need");
                std::thread::sleep(std::time::Duration::from_secs(5));
            }
        }
    }

    /// Only at startup, on pc-memory. Make the first buffers' heaps while the engine starts, outside the lock that a large mapping holds.
    fn first_heaps(&self) {
        let began = Instant::now();
        let mut ahead = 0;
        let c = &self.counts;
        while first_heaps(c.ahead.load(Relaxed) + c.at_once.load(Relaxed), self.frames(), super::frames::world_drawn(), card::short())
            && !self.placement.guard(self.pressure())
        {
            // Check the player's limit as well as the current budget every 64 MiB. Leave small or busy cards to the ordinary worker.
            if ahead % ((64 << 20) / HEAP) == 0 && !card::memory_used().is_some_and(|[used, room]| room.saturating_sub(used) >= 6 << 30) {
                break;
            }
            let heap = match self.heap_to_deal(UPLOAD) {
                Ok(heap) => heap,
                Err(why) => {
                    tracing::warn!(why, "PC renderer: stopping startup buffer allocation");
                    break;
                }
            };
            // Keep the usable fallback, but leave the rest to the demand-driven worker
            // instead of probing a full aperture for the whole startup stock.
            let refused = !heap.local && limit::tuned(capacity()) && self.local_upload;
            if !self.stock(heap) {
                break;
            }
            ahead += 1;
            if refused {
                break;
            }
        }
        tracing::info!(ahead, on_demand = c.at_once.load(Relaxed), ms = began.elapsed().as_millis() as u64, "pc-memory: first heaps");
    }

    /// Whether to wake the worker, and which pool to refill. Avoid waking it for every allocation
    /// when Tight forbids speculative local heaps and spilling is off.
    fn refill(&self, b: &Backing, reserve: Reserve) -> Option<bool> {
        if b.free.len() >= reserve.low {
            return None;
        }
        let pressure = self.pressure();
        let spill = self.placement.spill_now(b, pressure);
        (b.available(spill) < reserve.low && (spill || !self.placement.guard(pressure))).then_some(spill)
    }

    /// Recheck after CreateHeap, which runs outside the lock and can race a change of pressure.
    fn stock(&self, heap: Heap) -> bool {
        let mut b = self.lock();
        let pressure = self.pressure();
        let keep = if heap.spill { self.placement.spill_now(&b, pressure) } else { !self.placement.guard(pressure) };
        if !keep {
            drop(b);
            self.let_heaps_go(vec![heap], true);
            return false;
        }
        if heap.local {
            self.stayed();
        }
        let n = Self::deal(&mut b, heap);
        // A heap the engine never touches must still go back by the ordinary rules.
        b.empty.push_back((self.frames(), n, Instant::now()));
        self.counts.ahead.fetch_add(1, Relaxed);
        true
    }

    /// One round of that; `wait`: until there is something to do. Whether there was.
    fn round(&self, wait: bool) -> Result<bool, String> {
        let (gone, more) = {
            let mut b = self.lock();
            let mut room = None;
            loop {
                let refill = self.refill(&b, Reserve::current(self.stock_pressure()));
                if refill == Some(true) && room.is_none() {
                    // Keep DXGI queries off the backing lock. Recheck demand once we have it again.
                    drop(b);
                    room = Some(limit::room_for_tiles(HEAP));
                    b = self.lock();
                    continue;
                }
                let more = refill.and_then(|spill| self.placement.ahead(self.pressure(), spill, room.unwrap_or(false)));
                let gone = self.past(&mut b);
                if more.is_some() || !gone.is_empty() {
                    break (gone, more);
                }
                if !wait {
                    return Ok(false);
                }
                b = self.called.wait(b).unwrap_or_else(|e| e.into_inner());
                room = None;
            }
        };
        self.let_heaps_go(gone, true);
        if let Some(properties) = more
            && (properties == SPILL || !self.placement.guard(self.pressure()))
        {
            self.stock(self.heap_to_deal(properties)?);
        }
        Ok(true)
    }

    /// Heaps nothing leads to any more, out of the books.
    fn past(&self, b: &mut Backing) -> Vec<Heap> {
        if b.gone.is_empty() {
            return Vec::new();
        }
        let done = self.mapper.done();
        // Bound a handoff even after a long gap between mapper signals.
        let limit = if self.reaper.is_some() && !self.worker.load(Acquire) { (64 << 20) / HEAP as usize } else { usize::MAX };
        let count = b.gone.iter().take(limit).take_while(|(sent, _)| *sent <= done).count();
        b.gone.drain(..count).map(|(_, h)| h).collect()
    }

    fn let_heaps_go(&self, gone: Vec<Heap>, on_worker: bool) {
        if gone.is_empty() {
            return;
        }
        let count = gone.len() as u64;
        let spilled = gone.iter().filter(|heap| heap.spill).count() as u64;
        let local = gone.iter().filter(|heap| heap.local).count() as u64;
        if local != 0 && self.staged {
            self.mapper.retire_copies();
        }
        // Keep pc-memory available for refills unless memory is short.
        if let Some(reaper) = &self.reaper && !card::short() {
            let bytes = HEAP * (count + if self.staged { local } else { 0 });
            if let Err(back) = reaper.offer(gone, bytes) && !on_worker {
                // Already unmapped. Retry from the existing mapper books.
                let mut b = self.lock();
                for heap in back.into_iter().rev() {
                    b.gone.push_front((0, heap));
                }
                return;
            }
        }
        if spilled != 0 {
            self.counts.spilled.fetch_sub(HEAP * spilled, Relaxed);
        }
        if local != 0 {
            self.counts.local.fetch_sub(HEAP * local, Relaxed);
        }
        self.counts.heaps.fetch_sub(HEAP * count, Relaxed);
        self.counts.heaps_gone.fetch_add(count, Relaxed);
    }

    /// The granules of a heap are there for whoever needs some.
    fn deal(b: &mut Backing, heap: Heap) -> u32 {
        let spill = heap.spill;
        if heap.local {
            b.local += HEAP;
        }
        let n = b.vacant.pop_first().unwrap_or(b.heaps.len() as u32);
        match b.heaps.get_mut(n as usize) {
            Some(t) => *t = Tiles::dealt(heap),
            None => b.heaps.push(Tiles::dealt(heap)),
        }
        b.free_in(spill).deal_heap(n);
        n
    }

    /// Only empty, individually dealt heaps are candidates. The mapper still has to finish unmapping every alias before release.
    fn heaps_go(&self, b: &mut Backing, now: u64, reserve: Reserve) {
        // Under sustained pressure the remaining spares would otherwise rescan all heaps on every frame.
        if reserve.immediate && b.empty.len() <= reserve.spare {
            return;
        }
        let (mut going, mut spared) = (Vec::new(), Vec::new());
        let idle = |t: &Tiles| t.used == 0 && t.heap.is_some() && !t.shows.is_empty();
        let tight = tight_heaps();
        let kept = if tight { KEPT_TIGHT } else { KEPT };
        let mut spare = reserve.spare;
        let mut remaining = None;
        while let Some(&(since, n, at)) = b.empty.front()
            && (reserve.immediate || since + kept <= now || card::is_done_with(at))
        {
            b.empty.pop_front();
            // (Used again since: if it ran empty again, that is written down behind this one.)
            if !idle(&b.heaps[n as usize]) || b.empty.iter().any(|e| e.1 == n) {
                continue;
            }
            let left = remaining.get_or_insert_with(|| {
                let (mut empty, mut on_card) = (0, 0);
                for t in b.heaps.iter().filter(|t| idle(t)) {
                    empty += 1;
                    on_card += usize::from(t.heap.as_ref().is_some_and(|heap| !heap.spill));
                }
                if tight {
                    spare = spare_beside(reserve.spare, b.free.len().saturating_sub(on_card * TILES_PER_HEAP));
                }
                empty
            });
            if *left <= spare {
                spared.push((now, n, Instant::now()));
                continue;
            }
            if *left <= reserve.spare {
                TIGHT_WENT.fetch_add(HEAP, Relaxed);
            }
            *left -= 1;
            going.extend(self.nothing_leads_to(b, n));
        }
        b.empty.extend(spared);
        if !going.is_empty() {
            let after = self.mapper.sent();
            b.gone.extend(going.into_iter().map(|h| (after, h)));
        }
    }

    /// Takes a heap with nothing in it out of the books. Every place that still shows some of it shows nothing from now on: it reads as noughts.
    fn nothing_leads_to(&self, b: &mut Backing, n: u32) -> Option<Heap> {
        let tiles = &mut b.heaps[n as usize];
        let heap = tiles.heap.take()?;
        if heap.local {
            b.local -= HEAP;
        }
        let free = if heap.spill { &mut b.beside } else { &mut b.free };
        free.drop_heap(n);
        let mut places: Vec<Place> = Vec::new();
        for (t, shows) in std::mem::take(&mut tiles.shows).into_iter().enumerate() {
            places.extend(shows.into_iter().filter(|p| b.shown.get(p) == Some(&(n, t as u32)) && b.shown.remove(p).is_some()));
        }
        b.vacant.insert(n);
        places.sort_unstable();
        for of_window in places.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
            let (step, earlier, _) = of_window[0];
            let Ok(window) = self.window_from(step.into(), earlier.into()) else { continue };
            let rows: Vec<Row> = of_window.chunk_by(|a, b| a.2 + 1 == b.2).map(|r| Row { to: r[0].2, from: 0, tiles: r.len() as u32 }).collect();
            self.mapper.map(&window.resource, None, &rows);
        }
        Some(heap)
    }

    /// (Under the backing's lock. `instead`: also behind what is shown in place, which it is no longer then.)
    fn back_locked(&self, b: &mut Backing, address: u64, len: u64, instead: bool) -> Result<(), String> {
        self.back_with(b, address, len, instead, |b, spill| {
            if spill {
                if limit::room_for_tiles(HEAP) {
                    match self.heap_of_in(Some(&mut *b), HEAP, SPILL, D3D12_HEAP_FLAG_CREATE_NOT_ZEROED) {
                        Ok(heap) => return Ok(heap),
                        Err(why) => tracing::warn!(why, "PC renderer: no system heap for buffer tiles, trying the card"),
                    }
                }
                self.counts.spill_fallbacks.fetch_add(1, Relaxed);
            }
            self.heap_to_deal_in(Some(b), UPLOAD).inspect(|heap| {
                if heap.local && !spill {
                    self.stayed();
                }
            })
        })
    }

    fn back_with(&self, b: &mut Backing, address: u64, len: u64, instead: bool, mut make: impl FnMut(&mut Backing, bool) -> Result<Heap, String>) -> Result<(), String> {
        if !Self::holds(address, len) || len > STEP {
            self.counts.outside.fetch_add(1, Relaxed);
            return Err(format!("{address:#x} and {len} bytes behind it have no window"));
        }
        if !instead && self.backed(address, len) {
            return Ok(());
        }
        let began = std::time::Instant::now();
        let (mut fresh, mut over_seam): (Vec<u64>, Vec<u64>) = (Vec::new(), Vec::new());
        // Nothing in fresh is visible yet. A failed second heap or window must not strand the earlier tiles without a holder.
        let undo = |b: &mut Backing, fresh: &[u64], why: String| {
            let now = self.frames();
            for &g in fresh {
                if b.return_tile(g, now) {
                    self.forget_copy(b, g);
                }
            }
            why
        };
        let mut runs = Runs::default();
        for (g, over) in Self::touched(address, len) {
            // (Shown in place: that is its memory.)
            if !instead && self.shown_at(g) != 0 {
                continue;
            }
            if self.granule(g) == 0 {
                if !b.places.contains_key(&g) {
                    // Use local holes before growing either pool. Never change the memory of a published tile.
                    let mut spill = b.free.is_empty() && !b.on_card && self.placement.spill_now(b, self.pressure());
                    if b.free_in(spill).is_empty() {
                        let hurry = std::time::Instant::now();
                        let heap = make(b, spill).map_err(|why| undo(b, &fresh, why))?;
                        spill = heap.spill;
                        Self::deal(b, heap);
                        self.counts.at_once.fetch_add(1, Relaxed);
                        slow::spent(On::Heaps, hurry.elapsed());
                    }
                    // (The fullest partially-used heaps first: sparse and empty heaps behind them drain completely.)
                    let tile = b.free_in(spill).pop_fullest().ok_or_else(|| undo(b, &fresh, "no tile".into()))?;
                    b.heaps[tile.0 as usize].used += 1;
                    b.places.insert(g, tile);
                }
                runs.add(g / PER, 0, (g % PER) as u32, b.places[&g]);
                if let Some(second) = &b.second {
                    for &n in second.at.get(&g).into_iter().flatten() {
                        runs.add(second.from / STEP, 0, (second.from % STEP / GRANULE) as u32 + n, b.places[&g]);
                    }
                }
                for (step, earlier, to) in self.seen_earlier(g) {
                    runs.add(step, earlier, to, b.places[&g]);
                }
                fresh.push(g);
            }
            if over && !self.also_before(g) {
                let before = address / STEP;
                runs.add(before, 0, (g - before * PER) as u32, b.places[&g]);
                over_seam.push(g);
            }
        }
        self.map(b, runs.0).map_err(|why| undo(b, &fresh, why))?;
        if self.worker.load(Acquire) && self.refill(b, Reserve::current(self.stock_pressure())).is_some() {
            self.called.notify_one();
        }
        self.counts.backed.fetch_add(fresh.len() as u64 * GRANULE, Relaxed);
        self.counts.over_seams.fetch_add(over_seam.len() as u64, Relaxed);
        for g in fresh {
            let (heap, tile) = b.places[&g];
            let heap = b.heap(heap)?;
            let cpu = heap.cpu + tile as usize * GRANULE as usize;
            if instead && self.shown_at(g) != 0 {
                // (What else lies there and was never announced is there still. If some of it cannot be read, nobody ever wrote it.)
                // SAFETY: memory of ours that nobody else has yet.
                files::copied(g * GRANULE, unsafe { std::slice::from_raw_parts_mut(cpu as *mut u8, GRANULE as usize) });
                if let Some(bytes) = heap.bytes(tile, 0, GRANULE) {
                    wc_fence();
                    self.mapper.copy([bytes]);
                }
                self.counts.instead.fetch_add(1, Relaxed);
            }
            self.set_granule(g, Tile::new(cpu, heap.gpu_upload, tile == 0, heap.spill));
            self.part_of(g / PER).shown_at[(g % PER) as usize].store(0, Release);
        }
        for g in over_seam {
            self.set_also_before(g, true);
        }
        self.counts.mapping_us.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
        slow::spent(On::Mapping, began.elapsed());
        Ok(())
    }

    /// Shows the runs' tiles in their windows. Queues that run lists wait for it ([`Mapper::before`]); nobody does here.
    fn map(&self, b: &mut Backing, mut runs: Vec<Run>) -> Result<(), String> {
        if runs.is_empty() {
            return Ok(());
        }
        // (A call takes as many as there are of one window and one heap, and costs as much as for one.)
        let of = |r: &Run| (r.window, r.earlier, r.heap);
        runs.sort_by_key(of);
        // Resolve every window and heap before enqueueing the first mapping. A failure must
        // not leave a pending mapping to a tile returned by back_with.
        let row = |r: &Run| Row { to: r.to, from: r.from, tiles: r.tiles };
        let groups = || runs.chunk_by(|a, b| of(a) == of(b));
        let several = of(&runs[0]) != of(&runs[runs.len() - 1]);
        if self.opt && several {
            self.mapper.map_groups(runs.len(), groups().map(|some| {
                let heap = b.heap(some[0].heap)?;
                let w = self.window_from(some[0].window, some[0].earlier)?;
                Ok((&w.resource, &heap.heap, some.iter().map(row)))
            }))?;
        } else {
            if several {
                for some in groups() {
                    b.heap(some[0].heap)?;
                    self.window_from(some[0].window, some[0].earlier)?;
                }
            }
            for some in groups() {
                let heap = b.heap(some[0].heap)?;
                let w = self.window_from(some[0].window, some[0].earlier)?;
                if self.opt && some.len() == 1 {
                    self.mapper.map(&w.resource, Some(&heap.heap), &[row(&some[0])]);
                } else {
                    let rows: Vec<Row> = some.iter().map(row).collect();
                    self.mapper.map(&w.resource, Some(&heap.heap), &rows);
                }
            }
        }
        for r in &runs {
            for i in 0..r.tiles {
                let (place, tile) = ((r.window as u32, r.earlier as u8, r.to + i), (r.heap, r.from + i));
                b.shown.insert(place, tile);
                if let Some(shows) = b.heaps[r.heap as usize].shows.get_mut(tile.1 as usize) {
                    if shows.len() > 4 {
                        shows.retain(|p| *p != place && b.shown.get(p) == Some(&tile));
                    }
                    shows.push(place);
                }
            }
        }
        self.counts.mappings.fetch_add(runs.len() as u64, Relaxed);
        Ok(())
    }

    /// Memory of its own behind the block of the engine's frames, for good; it returns where the processor finds it, in one piece. (Once.) The
    /// first `named` bytes are the arena's pages, with constants in them. What lies before `read` the processor only writes: that is memory
    /// of the card. The rest it reads too (lists of things placed in the world, for one, some thousands a frame): that is ordinary memory for
    /// the processor and other memory for the card, which gets there what the engine is done with ([`Self::written_back`]).
    pub(crate) fn arena(&self, address: u64, len: u64, named: u64, read: u64) -> Result<usize, String> {
        if address % GRANULE != 0 || !Self::holds(address, len) {
            return Err(format!("an arena of {len} bytes at {address:#x} does not begin on a granule"));
        }
        let tiles = len.div_ceil(GRANULE);
        let mut b = self.lock();
        let (from, to) = (address / GRANULE, address / GRANULE + tiles);
        if (from..to).any(|g| b.places.contains_key(&g)) || self.arena.get().is_some() {
            return Err("something lies in the arena already".into());
        }
        // (The tile both kinds share is of the second.)
        let card = (read / GRANULE).min(tiles);
        let own = tiles - card;
        let heaps = self.in_a_row(card * GRANULE, own * GRANULE)?;
        let (_, first_heap) = heaps.first().ok_or("no heap for the frame arena")?;
        let cpu = first_heap.cpu;
        let upload = first_heap.gpu_upload;
        let on_card = if first_heap.local { card * GRANULE } else { 0 };
        // Without card memory the processor can write, the copy would be ordinary memory too: the card reads the tail over the bus either way,
        // so it reads the engine's own bytes there, as it does in front of them.
        let direct = !self.local_upload && cvv::probe::shared() && direct_tail();
        let copy = match (own != 0 && !direct).then(|| self.heap(own * GRANULE)).transpose() {
            Ok(copy) => copy,
            Err(why) => {
                drop(b);
                self.discard_arena(heaps);
                return Err(why);
            }
        };
        let copy_local = copy.as_ref().is_some_and(|h| h.local);
        // SAFETY: two mappings that stay (below), on 64 KiB each; memory of a new heap is nought.
        let cached = copy.as_ref().map(|c| unsafe { Cached::new(cpu + (card * GRANULE) as usize, c.cpu, (own * GRANULE) as usize) });
        let first = b.heaps.len() as u32;
        // (Where the processor's tail lies: behind the card's part in one shared heap, or in the last heap by itself.)
        let tail = if heaps.len() == 1 { (first, card) } else { (first + 1, 0) };
        b.heaps.extend(heaps.into_iter().map(|(_, h)| Tiles::whole(h)));
        let second = if copy.is_some() { (b.heaps.len() as u32, 0) } else { tail };
        b.heaps.extend(copy.map(Tiles::whole));
        let mut runs = Vec::new();
        for ((heap, begins), tile, count) in [((first, 0), 0, card), (second, card, own)].into_iter().filter(|(.., count)| *count != 0) {
            runs.extend(split_window_runs(address, tile, count, heap).into_iter().map(|r| Run { from: r.from + begins as u32, ..r }));
            for t in 0..count {
                let own = (begins + t) as u32;
                b.places.insert(from + tile + t, (heap, own));
                runs.extend(self.seen_earlier(from + tile + t).map(|(window, earlier, to)| Run { window, earlier, to, heap, from: own, tiles: 1 }));
            }
        }
        // What lies past a window's end is shown in the second half of that window too, as `back_with` does it: a view that begins before the
        // border reads on there.
        let window = address / STEP;
        let mut before = Runs::default();
        for g in (from..to).filter(|g| g / PER != window) {
            before.add(window, 0, (g - window * PER) as u32, b.places[&g]);
        }
        runs.extend(before.0);
        self.map(&mut b, runs)?;
        for (tile, g) in (from..to).enumerate() {
            if g / PER != window {
                self.set_also_before(g, true);
            }
            b.held.entry(g).or_default().users += 1;
            let offset = tile as u64 * GRANULE;
            self.set_granule(g, Tile::new(cpu + offset as usize, upload && offset < on_card, tile == 0, false));
        }
        drop(b);
        let short = self.short(address, named).unwrap_or(0);
        let _ = self.arena.set(Arena { cpu: cpu as u64, address, len, named, short, on_card, cached, copy_local });
        let first_len = (STEP - address % STEP).min(len);
        if first_len < len {
            super::overlap::frames_data_span(self.va(address), first_len, self.va(address + first_len), len - first_len, named, read);
        } else {
            super::overlap::frames_data(self.va(address), len, named, read);
        }
        Ok(cpu)
    }

    /// Reserve addresses before transient aliases can exhaust the low address range.
    pub(super) fn reserve_near(&self, bytes: u64) -> Result<Near, String> {
        let count = bytes.div_ceil(GRANULE);
        let mut b = self.lock();
        let second = b.second.as_mut().ok_or("no low addresses are to be had")?;
        let Some(at) = second.permanent(count) else {
            return Err(format!("{} MiB of low addresses are too few", u64::from(second.granules) * GRANULE >> 20));
        };
        let short = second.from + u64::from(at) * GRANULE;
        if let Err(why) = self.window(short / STEP) {
            second.free.give(at, count as u32);
            return Err(why);
        }
        Ok(Near { short, count: count as u32 })
    }

    /// Memory of ours the processor writes in place, with an address below [`SHORT`] too: what is written there the programs can name.
    pub(crate) fn near(&self, bytes: u64) -> Result<Mapped, String> {
        let heap = self.heap(bytes.next_multiple_of(GRANULE))?;
        let range = self.reserve_near(bytes)?;
        self.map_near(&range, heap)
    }

    pub(super) fn back_near(&self, range: &Near) -> Result<Mapped, String> {
        self.map_near(range, self.heap(u64::from(range.count) * GRANULE)?)
    }

    fn map_near(&self, range: &Near, h: Heap) -> Result<Mapped, String> {
        let Near { short, count } = *range;
        let (resource, cpu) = (h.whole.clone(), h.cpu);
        let mut b = self.lock();
        let n = b.heaps.len() as u32;
        b.heaps.push(Tiles::whole(h));
        self.map(&mut b, vec![Run { window: short / STEP, earlier: 0, to: (short % STEP / GRANULE) as u32, heap: n, from: 0, tiles: count }])?;
        // SAFETY: a plain question.
        Ok(Mapped { va: unsafe { resource.GetGPUVirtualAddress() }, cpu, resource, bytes: u64::from(count) * GRANULE, short })
    }

    // Darner d0f9160 (GPL-3.0-or-later).
    /// The card's address and short address (0: none) of bytes that are already backed for good in memory shown in place or in the arena.
    /// `None`: use the general backing, short and address lookups.
    pub(crate) fn known_bytes(&self, address: u64, len: u64) -> Option<(u64, u64)> {
        if len == 0 {
            return None;
        }
        let end = address.checked_add(len)?;
        if let Some(s) = self.shown(address) {
            return (end <= s.to).then(|| (s.va + (address - s.from), 0));
        }
        let b = self.arena.get()?;
        let offset = address.wrapping_sub(b.address);
        if offset >= b.len || end.wrapping_sub(b.address) > b.len || address / STEP != (end - 1) / STEP {
            return None;
        }
        let va = self.window_at(address)?.va + address % STEP;
        if address % 16 != 0 {
            return Some((va, 0));
        }
        if end <= SHORT {
            return Some((va, address));
        }
        if end - b.address <= b.named && b.short != 0 {
            return Some((va, b.short + offset));
        }
        None
    }

    /// An address below [`SHORT`] that means the same bytes: the address itself where it is one. `None`: they have none (the title's own
    /// memory shown in place has one address only, and the window over that shows nothing).
    pub(crate) fn short(&self, address: u64, len: u64) -> Option<u64> {
        if self.shown(address).is_some() {
            return None;
        }
        if address + len <= SHORT {
            return Some(address);
        }
        if let Some(b) = self.arena.get()
            && address.wrapping_sub(b.address) < b.named
        {
            return (b.short != 0).then(|| b.short + (address - b.address));
        }
        let found = self.second(address, len);
        if found.is_none() {
            self.counts.no_second.fetch_add(1, Relaxed);
        }
        found
    }

    fn second(&self, address: u64, len: u64) -> Option<u64> {
        if !Self::holds(address, len) || self.shown(address).is_some() {
            return None;
        }
        let first = address / GRANULE;
        let count = ((address + len.max(1) - 1) / GRANULE - first + 1) as u32;
        // Constants of a draw, nearly always: inside one granule that has its second address already.
        let alone = if count == 1 { self.part(first / PER).map(|p| &p.second[(first % PER) as usize]) } else { None };
        if let Some(n) = alone.map(|a| a.load(Acquire)).filter(|&n| n != 0) {
            return Some(self.second_from + u64::from(n - 1) * GRANULE + address % GRANULE);
        }
        let mut b = self.lock();
        let b = &mut *b;
        let second = b.second.as_mut()?;
        let (from, window) = (second.from, second.from / STEP);
        let place = |n: u32| Some(from + u64::from(n) * GRANULE + address % GRANULE);
        let known = |n: u32| {
            if let Some(a) = alone {
                a.store(n + 1, Release);
            }
        };
        if let Some(&n) = second.of.get(&(first, count)) {
            known(n);
            return place(n);
        }
        self.window(window).ok()?;
        let n = second.name(first, count)?;
        let mut runs = Vec::new();
        for (k, g) in (first..first + u64::from(count)).enumerate() {
            // (Without memory yet: it is shown here too as soon as it has some.)
            if let Some(&(heap, tile)) = b.places.get(&g) {
                runs.push(Run { window, earlier: 0, to: ((from % STEP) / GRANULE) as u32 + n + k as u32, heap, from: tile, tiles: 1 });
            }
        }
        self.counts.second.fetch_add(u64::from(count), Relaxed);
        if !runs.is_empty() {
            self.map(b, runs).ok()?;
        }
        known(n);
        place(n)
    }

    /// Memory of the card and ordinary memory behind it, in one piece for the processor. (Heaps made one after the other are mapped so unless
    /// something else is mapped in between.) Else ordinary memory for all of it: slower for the card, and right.
    fn in_a_row(&self, card: u64, own: u64) -> Result<Vec<(u64, Heap)>, String> {
        if own == 0 {
            return Ok(vec![(card, self.heap(card)?)]);
        }
        let make = |bytes, properties| self.heap_of(bytes, properties, D3D12_HEAP_FLAG_NONE);
        if card == 0 {
            return Ok(vec![(own, make(own, WRITE_BACK)?)]);
        }
        let shared = super::dlss_inputs::says("LARP_PC_SPACE_SHARED_ARENA") && cvv::probe::shared();
        // Both halves would be L0. Keep the same tile split and cached tail writeback
        // without first probing up to TRIED bytes of adjacent WC/WB mappings.
        if shared && !self.local_upload {
            match make(card + own, WRITE_BACK) {
                Ok(heap) => return Ok(vec![(card + own, heap)]),
                Err(why) => tracing::warn!("PC renderer: no contiguous shared frame arena ({why}), trying adjacent heaps"),
            }
        }
        self.adjacent_or_shared(card, own, shared, limit::tuned(capacity()), crate::panels::f1::base::rig::on_wine(), make)
    }

    fn adjacent_or_shared(
        &self,
        card: u64,
        own: u64,
        retry: bool,
        tuned: bool,
        wine: bool,
        mut make: impl FnMut(u64, D3D12_HEAP_PROPERTIES) -> Result<Heap, String>,
    ) -> Result<Vec<(u64, Heap)>, String> {
        // Keep rejected mappings until the search ends to fill holes. Account for each
        // half separately so even a failure halfway through a pair releases everything.
        let mut unused = Vec::new();
        let found = (|| {
            // Rejected pairs stay resident during the search. On small cards try at most
            // four pairs and stop on the first local refusal, even if CVV supplied L0.
            for attempt in 0..arena_attempts(card + own, tuned) {
                // Wine can map downwards. Reverse creation on odd retries, but always publish the card first.
                // Push each allocation immediately so a failed second half is accounted for too.
                let reverse = wine && attempt % 2 == 1;
                if reverse {
                    unused.push((own, make(own, WRITE_BACK)?));
                }
                let a = make(card, UPLOAD)?;
                let refused = tuned && !a.local;
                unused.push((card, a));
                if refused {
                    break;
                }
                if reverse {
                    let n = unused.len();
                    unused.swap(n - 2, n - 1);
                } else {
                    unused.push((own, make(own, WRITE_BACK)?));
                }
                let n = unused.len();
                if unused[n - 1].1.cpu == unused[n - 2].1.cpu + card as usize {
                    tracing::info!("PC renderer: {} MiB of card and {} MiB of ordinary memory in a row, try {}", card >> 20, own >> 20, attempt + 1);
                    return Ok(Some(unused.split_off(n - 2)));
                }
            }
            Ok(None)
        })();
        if let Ok(Some(pair)) = found {
            self.discard_arena(unused);
            return Ok(pair);
        }
        // A retry can need all the memory the failed probes occupied.
        self.unaccount_arena(&unused);
        drop(unused);
        let total = card + own;
        match found {
            Ok(_) => tracing::warn!("PC renderer: {} MiB of card and {} MiB of ordinary memory were never in a row, using ordinary memory for all (total {} MiB in system RAM — GPU raw reads may be much slower)", card >> 20, own >> 20, total >> 20),
            Err(why) if retry => tracing::warn!("PC renderer: could not allocate adjacent frame heaps ({why}), trying a shared arena (total {} MiB in system RAM — GPU raw reads may be much slower)", total >> 20),
            Err(why) => return Err(why),
        }
        let heap = make(total, WRITE_BACK)?;
        self.counts.arena_fallback.fetch_add(total, Relaxed);
        Ok(vec![(total, heap)])
    }

    /// Only for unpublished arena heaps, which never enter the tile retirement queue.
    fn discard_arena(&self, heaps: Vec<(u64, Heap)>) {
        self.unaccount_arena(&heaps);
        if !heaps.is_empty() && let Some(reaper) = &self.reaper {
            let bytes = heaps.iter().map(|(bytes, _)| bytes).sum();
            let _ = reaper.offer(heaps, bytes);
        }
    }

    fn unaccount_arena(&self, heaps: &[(u64, Heap)]) {
        self.counts.local.fetch_sub(heaps.iter().filter(|(_, h)| h.local).map(|(bytes, _)| bytes).sum(), Relaxed);
        self.counts.heaps.fetch_sub(heaps.iter().map(|(bytes, _)| bytes).sum(), Relaxed);
    }

    fn heap(&self, bytes: u64) -> Result<Heap, String> {
        self.heap_of(bytes, UPLOAD, D3D12_HEAP_FLAG_NONE)
    }

    fn heap_of(&self, bytes: u64, properties: D3D12_HEAP_PROPERTIES, flags: D3D12_HEAP_FLAGS) -> Result<Heap, String> {
        self.heap_of_in(None, bytes, properties, flags)
    }

    /// `held`: the books, where the caller has them locked.
    fn heap_of_in(&self, mut held: Option<&mut Backing>, bytes: u64, properties: D3D12_HEAP_PROPERTIES, flags: D3D12_HEAP_FLAGS) -> Result<Heap, String> {
        retry_out_of_memory(|| self.make_heap(bytes, properties, flags), || self.removed(), || self.reclaim_heaps(held.as_deref_mut()))
            .inspect_err(|_| card::invalidate_look_cache())
    }

    fn removed(&self) -> Result<(), String> {
        // SAFETY: a plain query on a live device.
        unsafe { self.device.GetDeviceRemovedReason() }.map_err(err("the device is gone"))
    }

    /// Releases at once the heaps that are out of the books and that the mapper is through with. Without `held` it also waits for releases queued
    /// off this thread. It never waits for the books' lock, which the caller may have. Whether another try is worth it.
    fn reclaim_heaps(&self, held: Option<&mut Backing>) -> bool {
        let mut waited = false;
        let gone = match held {
            Some(b) => self.past(b),
            None => {
                // Queued releases may take locks of their own: only wait for them when the caller holds none of the books'.
                if let Some(reaper) = &self.reaper && !matches!(self.backing.try_lock(), Err(std::sync::TryLockError::WouldBlock)) {
                    reaper.flush();
                    waited = true;
                }
                match self.backing.try_lock() {
                    Ok(mut b) => self.past(&mut b),
                    Err(std::sync::TryLockError::Poisoned(b)) => self.past(&mut b.into_inner()),
                    Err(std::sync::TryLockError::WouldBlock) => Vec::new(),
                }
            }
        };
        let count = gone.len() as u64;
        let spilled = gone.iter().filter(|heap| heap.spill).count() as u64;
        let local = gone.iter().filter(|heap| heap.local).count() as u64;
        drop(gone);
        if local != 0 && self.staged {
            self.mapper.retire_copies();
        }
        self.counts.spilled.fetch_sub(HEAP * spilled, Relaxed);
        self.counts.local.fetch_sub(HEAP * local, Relaxed);
        self.counts.heaps.fetch_sub(HEAP * count, Relaxed);
        self.counts.heaps_gone.fetch_add(count, Relaxed);
        card::invalidate_look_cache();
        // A staged local heap has a second one in ordinary memory.
        let bytes = HEAP * (count + if self.staged { local } else { 0 });
        tracing::info!(bytes, heaps = count, waited, "PC renderer: reclaimed buffer heaps");
        count != 0 || waited
    }

    fn make_heap(&self, bytes: u64, properties: D3D12_HEAP_PROPERTIES, flags: D3D12_HEAP_FLAGS) -> Result<Heap, String> {
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: bytes,
            Properties: properties,
            Alignment: D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT as u64,
            Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS | flags,
        };
        let mut whole: Option<ID3D12Resource> = None;
        // SAFETY: plain creations; the whole heap as one buffer gives the processor's address of it, mapped for good.
        unsafe {
            // Ememas07/tequila (GPL-3.0-or-later). Never pin an L0 fallback as local VRAM.
            let (heap, local) = if properties.Type == D3D12_HEAP_TYPE_GPU_UPLOAD {
                if self.staged { cvv::shared_heap(&self.device, &desc)? } else { cvv::heap_with_location(&self.device, &desc)? }
            } else {
                let mut heap: Option<ID3D12Heap> = None;
                self.device.CreateHeap(&desc, &mut heap).map_err(err("a heap"))?;
                (heap.ok_or("no heap")?, properties.MemoryPoolPreference != D3D12_MEMORY_POOL_L0)
            };
            if local {
                card::stays(&self.device, &heap, false);
            } else if properties.Type == D3D12_HEAP_TYPE_GPU_UPLOAD && self.local_upload {
                // CVV recovered from a refused local heap with L0. Shared-only cards use L0 normally.
                self.local_room.refuses(Instant::now());
                card::invalidate_look_cache();
            }
            self.device
                .CreatePlacedResource(&heap, 0, &buffer_desc(bytes, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS), D3D12_RESOURCE_STATE_COMMON, None, &mut whole)
                .map_err(err("a heap's buffer"))?;
            let whole = whole.ok_or("no buffer over the heap")?;
            let mut cpu = std::ptr::null_mut();
            whole.Map(0, None, Some(&mut cpu)).map_err(err("a heap's mapping"))?;
            let now = self.counts.heaps.fetch_add(bytes, Relaxed) + bytes;
            self.counts.heaps_most.fetch_max(now, Relaxed);
            if local {
                self.counts.local.fetch_add(bytes, Relaxed);
            }
            let spill = properties == SPILL;
            if spill {
                self.counts.spilled.fetch_add(bytes, Relaxed);
            }
            // cvv::heap can substitute a write-combined L0 heap. Only a confirmed GPU_UPLOAD mapping is eligible.
            let gpu_upload = local && heap.GetDesc().Properties.Type == D3D12_HEAP_TYPE_GPU_UPLOAD;
            Ok(Heap { heap, whole, cpu: cpu as usize, on_card: None, gpu_upload, local, spill })
        }
    }

    /// Only individually dealt heaps get a VRAM mirror. Spills are a deliberate response to memory
    /// pressure. The arena, near mappings and shared readback buffers must remain directly accessible.
    fn heap_to_deal(&self, properties: D3D12_HEAP_PROPERTIES) -> Result<Heap, String> {
        self.heap_to_deal_in(None, properties)
    }

    fn heap_to_deal_in(&self, mut held: Option<&mut Backing>, properties: D3D12_HEAP_PROPERTIES) -> Result<Heap, String> {
        let own = self.heap_of_in(held.as_deref_mut(), HEAP, properties, D3D12_HEAP_FLAG_CREATE_NOT_ZEROED)?;
        if !self.staged || own.spill {
            return Ok(own);
        }
        let local = || -> Result<_, String> {
            let desc = D3D12_HEAP_DESC {
                SizeInBytes: HEAP,
                Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                Alignment: D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT.into(),
                Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS | D3D12_HEAP_FLAG_CREATE_NOT_ZEROED,
            };
            let mut heap = None;
            // SAFETY: a plain buffer heap. Its placed alias and the reserved windows use the same offsets.
            unsafe { self.device.CreateHeap(&desc, &mut heap) }.map_err(err("a local heap for staged buffers"))?;
            let heap = heap.ok_or("no local heap for staged buffers")?;
            let whole = self.over(&heap, 0, HEAP, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)?;
            Ok((heap, whole))
        };
        match retry_out_of_memory(local, || self.removed(), || self.reclaim_heaps(held.as_deref_mut())) {
            Ok((heap, whole)) => {
                card::stays(&self.device, &heap, false);
                self.counts.local.fetch_add(HEAP, Relaxed);
                // Charge the dealt heap to VRAM, but never mark its CPU mapping as a direct upload.
                Ok(Heap { heap, on_card: Some(whole), local: true, ..own })
            }
            Err(why) => {
                self.local_room.refuses(Instant::now());
                card::invalidate_look_cache();
                tracing::warn!(why, "PC renderer: using the shared buffer over the bus for this heap");
                Ok(own)
            }
        }
    }

    /// Publish one dirty span, never the clean gaps between spans of an unlock.
    #[inline]
    fn to_card(&self, address: u64, len: u64) -> Result<(), String> {
        if !self.staged || len == 0 {
            return Ok(());
        }
        let b = self.lock();
        let end = address + len;
        let mut copies = Vec::new();
        for g in address / GRANULE..end.div_ceil(GRANULE) {
            let Some(&(heap, tile)) = b.places.get(&g).filter(|_| self.shown_at(g) == 0) else { continue };
            let start = address.max(g * GRANULE);
            let len = end.min((g + 1) * GRANULE) - start;
            if let Some(bytes) = b.heap(heap)?.bytes(tile, start % GRANULE, len) {
                copies.push(bytes);
            }
        }
        drop(b);
        if !copies.is_empty() {
            // The worker can submit immediately, even before the caller ends its write batch.
            wc_fence();
            self.mapper.copy(copies);
        }
        Ok(())
    }

    /// Where the processor finds the byte at a title address (as far as its granule goes).
    /// For staged buffers this is the processor's copy. GPU results have their own readback path.
    #[inline]
    pub(crate) fn pointer(&self, address: u64) -> Option<*mut u8> {
        if address >= SPAN {
            return None;
        }
        if self.shown(address).is_some() {
            return Some(address as *mut u8);
        }
        let base = self.granule(address / GRANULE);
        (base != 0).then(|| (base + (address % GRANULE) as usize) as *mut u8)
    }

    /// Copies the bytes at a title address to `to`. `false`: there is no memory behind some of them.
    ///
    /// # Safety
    /// `to` has room for `len` bytes, and nobody writes the bytes meanwhile.
    pub(crate) unsafe fn read(&self, address: u64, to: *mut u8, len: u64) -> bool {
        let mut done = 0;
        while done < len {
            let at = address + done;
            let n = (GRANULE - at % GRANULE).min(len - done);
            let Some(from) = self.pointer(at) else { return false };
            // SAFETY: inside one granule, which has memory; the caller's for the other side.
            unsafe {
                // (The title's own memory shown in place lies at its own address, and is cached.)
                if from as u64 == at {
                    std::ptr::copy_nonoverlapping(from, to.add(done as usize), n as usize);
                } else {
                    wc_read(from, to.add(done as usize), n as usize);
                }
            }
            done += n;
        }
        true
    }

    /// Copies the processor's bytes at `from` to a title address on the card.
    ///
    /// # Safety
    /// `from` is readable for `len` bytes. The destination mappings remain live and exclusive, and any bytes already
    /// in place are at exactly the corresponding source address. Other source and destination bytes do not overlap.
    pub(crate) unsafe fn write(&self, address: u64, from: *const u8, len: u64) -> Result<(), String> {
        self.back(address, len)?;
        let mut written = Written::default();
        // SAFETY: the caller's range, backed above.
        unsafe { self.write_no_fence(&mut written, address, from, len)? };
        self.finish_write_batch(written, address, len, len);
        Ok(())
    }

    /// Append a backed span. The guard orders stores before publishing tile stamps,
    /// including on early return if a later span fails.
    ///
    /// # Safety
    /// As for Space::write. Keep the same mappings exclusive until finish_write_batch.
    pub(super) unsafe fn write_no_fence<'a>(&'a self, written: &mut Written<'a>, address: u64, from: *const u8, len: u64) -> Result<(), String> {
        if let Some(shadows) = &self.shadows {
            // Notify aliases once, on the first dirty run. Unchanged unlocks
            // never come here, and following spans need no index lock.
            match written.owner {
                Some((base, bytes)) if address >= base && address + len <= base + bytes => {
                    if written.current.is_none() {
                        shadows.changed(base, bytes);
                    }
                }
                _ => shadows.changed(address, len),
            }
        }
        let mut done = 0u64;
        while done < len {
            let at = address + done;
            let end = done + (STEP - at % STEP).min(len - done);
            // A shown block can cover bytes nobody has asked to show yet, even in a new step.
            let p = self.part_of(at / STEP);
            loop {
                let at = address + done;
                let destination = || p.destination(at, end - done, self.copy.runs);
                let (to, n, upload) = match destination() {
                    Some(run) => run,
                    None => {
                        self.back(at, (GRANULE - at % GRANULE).min(end - done))?;
                        destination().ok_or("a granule without memory")?
                    }
                };
                // SAFETY: the caller's source, advanced by the bytes already handled.
                let src = unsafe { from.add(done as usize) };
                if src != to {
                    // SAFETY: destination checked each granule in this one mapping. The caller supplies disjoint bytes.
                    unsafe {
                        if upload && self.copy.stream && n as usize >= STREAM_MIN {
                            stream_copy(src, to, n as usize);
                            written.streamed = true;
                        } else {
                            std::ptr::copy_nonoverlapping(src, to, n as usize);
                        }
                    }
                    let first = (at % STEP / GRANULE) as usize;
                    let past = (at % STEP + n).div_ceil(GRANULE) as usize;
                    written.record(p, first..past);
                }
                done += n;
                if done == end || !self.copy.runs {
                    break;
                }
            }
        }
        self.to_card(address, len)
    }

    pub(super) fn finish_write_batch(&self, written: Written<'_>, address: u64, len: u64, copied: u64) {
        drop(written);
        self.in_place(address, len);
        self.counts.writes.fetch_add(1, Relaxed);
        self.counts.written.fetch_add(copied, Relaxed);
    }

    /// A small card may use local and spilled heaps at once. Use the actual tiles,
    /// not just the adapter's ReBAR capability, for the bypass decision.
    pub(super) fn direct_upload(&self, address: u64, len: u64) -> bool {
        Self::touched(address, len).all(|(g, _)| {
            self.part(g / PER).is_some_and(|p| Tile(p.granules[(g % PER) as usize].load(Acquire)).upload())
        })
    }

    /// Local heap bytes, including those awaiting mapper completion.
    pub(super) fn bytes_on_card(&self) -> u64 {
        self.counts.local.load(Relaxed)
    }

    /// The counters in one line.
    pub(crate) fn line(&self) -> String {
        let c = &self.counts;
        let mib = |v: &AtomicU64| v.load(Relaxed) >> 20;
        let (for_good, (dealt, empty, half, shared)) = {
            let b = self.lock();
            let of = b.heaps.iter().filter(|t| !t.shows.is_empty()).filter_map(|t| Some((t.used, t.heap.as_ref()?)));
            let heaps = of.fold((0, 0, 0, 0), |(n, empty, half, shared), (tiles, heap)| {
                let used = u64::from(tiles) * GRANULE;
                let fallback = !heap.local && !heap.spill;
                (n + (HEAP >> 20), empty + u64::from(used == 0), half + u64::from(used != 0 && used < HEAP / 2), shared + u64::from(fallback) * (HEAP >> 20))
            });
            (b.meant.values().filter(|m| m.named.is_some()).count(), heaps)
        };
        format!(
            "space: {} MiB behind addresses, {} MiB in heaps ({dealt} of them dealt out in pieces: {empty} heaps empty, {half} not half full; {} made ahead, {} \
             when needed at once; at most {}; {} went back; {} mappings, {} ms, {} granules over a seam), {} writes with {} MiB, {} outside; title memory shown in place: {} blocks, {} MiB, {} opened by their address, {} refused; {} granules of it got the card's instead, {} are named by addresses alone, {} buffers of the card's lay there with others",
            (c.backed.load(Relaxed) - c.given_back.load(Relaxed)) >> 20,
            mib(&c.heaps),
            c.ahead.load(Relaxed),
            c.at_once.load(Relaxed),
            mib(&c.heaps_most),
            c.heaps_gone.load(Relaxed),
            c.mappings.load(Relaxed),
            c.mapping_us.load(Relaxed) / 1000,
            c.over_seams.load(Relaxed),
            c.writes.load(Relaxed),
            mib(&c.written),
            c.outside.load(Relaxed),
            c.shows.load(Relaxed),
            mib(&c.shown),
            c.by_address.load(Relaxed),
            c.not_shown.load(Relaxed),
            c.instead.load(Relaxed),
            for_good,
            c.with_others.load(Relaxed)
        ) + &format!(
            "; {} granules with a second address, {} constants without one, {} granules in windows for texels of 12 bytes; {} MiB of explicit spills, {} spill fallbacks, {} heaps kept on a card with room ({} MiB are to be left), {shared} MiB of dealt heaps in shared fallback, {} MiB on the card in all",
            c.second.load(Relaxed),
            c.no_second.load(Relaxed),
            c.earlier.load(Relaxed),
            mib(&c.spilled),
            c.spill_fallbacks.load(Relaxed),
            c.stayed.load(Relaxed),
            self.local_room.margin(self.local_room.room.load(Relaxed)).min(capacity()) >> 20,
            self.bytes_on_card() >> 20
        )
            + &self.arena.get().map_or(String::new(), |b| {
                let none = || if b.on_card == 0 { ", all of it read by the card in place".to_string() } else { String::new() };
                let cached = b.cached.as_ref().map_or_else(none, |c| {
                    let location = if b.copy_local { "on the card" } else { "in shared memory" };
                    format!(", the last {} MiB with a copy {location}: {}", c.len() >> 20, c.line())
                });
                format!("; the frames' data: {} MiB of the card's and {} MiB of ordinary memory{cached}", b.on_card >> 20, (b.len - b.on_card) >> 20)
            })
            + &match c.arena_fallback.load(Relaxed) >> 20 {
                0 => String::new(),
                n => format!("; {n} MiB of frame arena fallback"),
            }
            + if self.staged { "; staged buffers" } else if cvv::using_shared_fallback() { "; shared fallback in use" } else { "" }
            + &if tight_heaps() { format!("; {} MiB of empty heaps went for room in others", TIGHT_WENT.load(Relaxed) >> 20) } else { String::new() }
            + "; "
            + &self.mapper.line()
    }
}

/// Splits a contiguous tile range starting at `address + tile * GRANULE` across `STEP` (2 GiB) window boundaries.
fn split_window_runs(address: u64, tile: u64, mut count: u64, heap: u32) -> Vec<Run> {
    let mut runs = Vec::new();
    let mut cur = address + tile * GRANULE;
    let mut from = 0u64;
    while count != 0 {
        let to = cur % STEP / GRANULE;
        let room = PER - to;
        let take = count.min(room);
        runs.push(Run { window: cur / STEP, earlier: 0, to: to as u32, heap, from: from as u32, tiles: take as u32 });
        cur += take * GRANULE;
        from += take;
        count -= take;
    }
    runs
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::ProcessStatus::{K32GetPerformanceInfo, PERFORMANCE_INFORMATION};

    use super::*;
    use crate::render::testgpu::Gpu;

    #[test]
    fn only_a_want_of_memory_is_tried_again_and_not_for_ever() {
        use windows::Win32::Foundation::{E_INVALIDARG, E_OUTOFMEMORY};
        use windows::Win32::Graphics::Dxgi::DXGI_ERROR_DEVICE_REMOVED;
        let said = |code: windows::core::HRESULT| err("a heap")(code.into());
        // What is made, the tries, and the reclaims.
        let tries = |errors: &[windows::core::HRESULT], lost: bool, freed: bool| {
            let (mut n, mut reclaims) = (0, 0);
            let made = retry_out_of_memory(
                || {
                    n += 1;
                    errors.get(n - 1).map_or(Ok(n), |&e| Err(said(e)))
                },
                || if lost { Err(said(DXGI_ERROR_DEVICE_REMOVED)) } else { Ok(()) },
                || {
                    reclaims += 1;
                    freed
                },
            );
            (made, n, reclaims)
        };
        let oom = E_OUTOFMEMORY;
        assert_eq!(tries(&[], false, true), (Ok(1), 1, 0));
        assert_eq!(tries(&[oom], false, true), (Ok(2), 2, 1));
        assert_eq!(tries(&[oom, oom], false, true), (Ok(3), 3, 2));
        assert_eq!(tries(&[oom, oom, oom], false, true), (Err(said(oom)), 3, 2));
        assert_eq!(tries(&[oom], false, false), (Err(said(oom)), 1, 1));
        for other in [E_INVALIDARG, DXGI_ERROR_DEVICE_REMOVED] {
            assert_eq!(tries(&[other], false, true), (Err(said(other)), 1, 0));
            assert_eq!(tries(&[oom, other], false, true), (Err(said(other)), 2, 1));
        }
        assert_eq!(tries(&[oom], true, true), (Err(said(DXGI_ERROR_DEVICE_REMOVED)), 1, 0));
    }

    #[test]
    fn reaper_retries_a_full_queue_without_unaccounting_the_heap_twice() {
        let Some(gpu) = Gpu::get() else { return };
        let mut space = Space::new(&gpu.device).unwrap();
        let (reaper, open) = crate::render::reaper::tests::blocked();
        space.reaper = Some(reaper.clone());
        let heap = space.heap(HEAP).unwrap();
        let seen = crate::render::reaper::tests::watch(&heap.whole);
        space.lock().gone.push_back((0, heap));
        space.frame();
        space.frame();
        assert!(seen.try_recv().is_err());
        assert_eq!(space.counts.heaps.load(Relaxed), HEAP);
        assert_eq!(space.counts.heaps_gone.load(Relaxed), 0);
        open.send(()).unwrap();
        reaper.flush();
        space.frame();
        assert_eq!(space.counts.heaps.load(Relaxed), 0);
        assert_eq!(space.counts.heaps_gone.load(Relaxed), 1);
        drop(space);
        assert_eq!(seen.try_recv().unwrap(), reaper.thread().id());
        assert!(gpu.complaints().is_empty());
    }

    #[test]
    fn reaper_only_receives_heaps_past_the_mapper() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).unwrap();
        let heap = space.heap(HEAP).unwrap();
        let seen = crate::render::reaper::tests::watch(&heap.whole);
        space.lock().gone.push_back((u64::MAX, heap));
        space.frame();
        assert!(seen.try_recv().is_err());
        assert_eq!(space.counts.heaps.load(Relaxed), HEAP);
        // The heap was never published. Model the unmap completing.
        space.lock().gone.front_mut().unwrap().0 = 0;
        space.frame();
        let worker = space.reaper.as_ref().map(|r| r.thread().id());
        assert_eq!(worker.is_some(), Reaper::enabled());
        drop(space);
        assert_eq!(seen.try_recv().unwrap(), worker.unwrap_or_else(|| std::thread::current().id()));
        assert!(gpu.complaints().is_empty());
    }

    /// Different bytes for every place: a command that takes a wrong one must not find the same.
    fn bytes_of(n: usize, len: u32) -> Vec<u8> {
        (0..len).map(|i| (i.wrapping_mul(31).wrapping_add(n as u32 * 0x9e37) >> 3) as u8 ^ n as u8).collect()
    }

    #[test]
    fn streaming_read_matches_a_plain_copy_and_leaves_the_guards_alone() {
        let tile = GRANULE as usize;
        let sizes = [
            0, 1, 2, 7, 15, 16, 17, 30, 31, 32, 33, 47, 48, 49, 63, 64, 65, 79, 80, 81, 127, 128, 129, 255, 256, 257, 4095, 4096, 4097,
            tile - 1, tile, tile + 1, 3 * tile + 89,
        ];
        let src: Vec<u8> = (0..5 * tile).map(|i| (i.wrapping_mul(37) ^ (i >> 7) ^ (i >> 16)) as u8).collect();
        let mut got = vec![0u8; 4 * tile];
        let mut want = vec![0u8; 4 * tile];
        // The first place in the source that lies on a granule.
        let seam = tile + ((src.as_ptr() as usize).wrapping_neg() & (tile - 1));
        for &n in &sizes {
            // At a granule's beginning, on every alignment; before it, across it and ending on it.
            let befores = (0..=65).chain([n / 2, n.saturating_sub(1), n, n + 1]).map(|b| b.min(tile));
            for (which, before) in befores.enumerate() {
                for after in [0, 1, 15] {
                    let from = seam - before + after;
                    let to = 16 + (which + after) % 16;
                    let past = to + n + 64;
                    got[..past].fill(0xa5);
                    want[..past].fill(0xa5);
                    want[to..to + n].copy_from_slice(&src[from..from + n]);
                    // SAFETY: both ranges lie in their vectors.
                    unsafe { wc_read(src[from..from + n].as_ptr(), got[to..to + n].as_mut_ptr(), n) };
                    assert!(got[..past] == want[..past], "{n} bytes from {from} to {to}");
                }
            }
        }
    }

    #[test]
    fn reads_of_card_memory_match_across_granules() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).unwrap();
        let base = 7u64 << 30;
        let len = 4 * GRANULE;
        space.hold(base, len).expect("held");
        let src = bytes_of(1, len as u32);
        // SAFETY: held memory of our own, which nobody else writes.
        unsafe { space.write(base, src.as_ptr(), len) }.expect("written");
        for (offset, n) in [(0, len), (1, 15), (3, 16), (7, 33), (GRANULE - 5, 10), (GRANULE - 16, 32), (GRANULE - 1, 2 * GRANULE + 3)] {
            let mut got = vec![0xa5u8; n as usize + 2];
            // SAFETY: inside what was written, with room for it.
            assert!(unsafe { space.read(base + offset, got[1..].as_mut_ptr(), n) });
            assert!(got[1..=n as usize] == src[offset as usize..(offset + n) as usize], "{n} bytes at {offset}");
            assert_eq!((got[0], got[n as usize + 1]), (0xa5, 0xa5));
        }
    }

    #[test]
    fn streaming_copy_matches_every_alignment_and_leaves_the_guards_alone() {
        if !std::is_x86_feature_detected!("avx2") {
            return;
        }
        let tile = GRANULE as usize;
        let sizes = [
            0, 1, 2, 7, 15, 16, 17, 30, 31, 32, 33, 63, 64, 65, 95, 96, 97, 127, 128, 129, 159, 160, 255, 256, 257,
            511, 512, 513, STREAM_MIN - 1, STREAM_MIN, STREAM_MIN + 1, tile - 1, tile, tile + 1, 3 * tile + 89,
        ];
        let size = sizes.last().unwrap() + 256;
        let src: Vec<u8> = (0..size).map(|i| (i.wrapping_mul(37) ^ (i >> 7) ^ (i >> 16)) as u8).collect();
        let mut dst = vec![0xa5; size];
        let start = |p: *const u8| 64 + ((p as usize).wrapping_neg() & 63);
        for alignment in 0..64 {
            let to = start(dst.as_ptr()) + alignment;
            for &n in &sizes {
                // All pairs for short copies, every source and destination alignment for each long size.
                let offsets = if n <= 513 { 0..64 } else { 0..1 };
                for offset in offsets {
                    let from = start(src.as_ptr()) + ((alignment * 17 + 9 + offset) & 63);
                    dst[to - 32..to + n + 32].fill(0xa5);
                    // SAFETY: AVX2 was checked, separate allocations with 32 guard bytes on both sides. Fence before reading.
                    unsafe {
                        stream_copy(src.as_ptr().add(from), dst.as_mut_ptr().add(to), n);
                        std::arch::x86_64::_mm_sfence();
                    }
                    assert!(dst[to..to + n] == src[from..from + n], "from {from} to {to}, {n} bytes");
                    assert_eq!(&dst[to - 32..to], &[0xa5; 32]);
                    assert_eq!(&dst[to + n..to + n + 32], &[0xa5; 32]);
                }
            }
        }
    }

    #[test]
    fn a_batch_fences_before_stamps_and_excludes_clean_tiles_even_on_early_return() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).unwrap();
        let address = STEP * 9 - 2 * GRANULE;
        space.hold(address, 3 * GRANULE).unwrap();
        let stamps = || [0, 1, 2].map(|i| space.stamp(address + i * GRANULE, 1).unwrap());
        let data = [42; 4096];
        for finish in [true, false] {
            let before = stamps();
            let writes = space.counts.writes.load(Relaxed);
            let mut batch = Written::batch(address, 3 * GRANULE);
            for offset in [0, 8192, 2 * GRANULE] {
                // SAFETY: disjoint spans of a held buffer, published below.
                unsafe { space.write_no_fence(&mut batch, address + offset, data.as_ptr(), 4096) }.unwrap();
                assert_eq!(stamps(), before);
            }
            if finish {
                space.finish_write_batch(batch, address, 3 * GRANULE, 3 * 4096);
            } else {
                drop(batch);
            }
            assert_eq!(stamps(), [before[0] + 1, before[1], before[2] + 1]);
            assert_eq!(space.counts.writes.load(Relaxed), writes + u64::from(finish));
            let (resource, at) = space.place(address).unwrap();
            assert_eq!(gpu.read_buffer(resource, at + 2 * GRANULE, 4096), data);
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn writes_publish_each_changed_tile_once_across_heaps_and_steps() {
        let Some(gpu) = Gpu::get() else { return };
        let mut space = Space::new(&gpu.device).unwrap();
        let address = 7 * STEP - GRANULE - 27;
        let len = HEAP + 2 * GRANULE + 59;
        space.hold(address, len).unwrap();
        let tiles = Space::touched(address, len).count() as u64;
        let mut before = space.stamp(address, len).unwrap();
        for (runs, stream) in [(false, false), (true, false), (false, true), (true, true)] {
            space.copy = CopyOptions { runs, stream: stream && std::is_x86_feature_detected!("avx2") };
            let mut bytes = bytes_of(1 + usize::from(runs) + 2 * usize::from(stream), len as u32 + 7);
            for (i, tile) in bytes.chunks_mut(GRANULE as usize).enumerate() {
                tile[0] = i as u8;
            }
            // SAFETY: a held destination and a separate vector of the specified length.
            unsafe { space.write(address, bytes[7..].as_ptr(), len) }.unwrap();
            let (window, offset) = space.place(address).unwrap();
            assert!(gpu.read_buffer(window, offset, len) == bytes[7..]);
            let after = space.stamp(address, len).unwrap();
            assert_eq!(after - before, tiles);
            before = after;
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    #[ignore = "isolated GPU_UPLOAD throughput measurement, run with optimizations"]
    fn streaming_copy_throughput() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).unwrap();
        let heap = space.heap(HEAP).unwrap();
        if !heap.gpu_upload || !std::is_x86_feature_detected!("avx2") {
            println!("GPU_UPLOAD or AVX2 unavailable");
            return;
        }
        let src = bytes_of(9, HEAP as u32);
        let dst = heap.cpu as *mut u8;
        for stream in [false, true, true, false] {
            const REPS: usize = 16;
            let start = Instant::now();
            for _ in 0..REPS {
                let dst = std::hint::black_box(dst);
                // SAFETY: separate buffers, both HEAP bytes, supported instructions, one fence per measured copy.
                unsafe {
                    if stream {
                        stream_copy(src.as_ptr(), dst, src.len());
                    } else {
                        std::ptr::copy_nonoverlapping(src.as_ptr(), dst, src.len());
                    }
                    std::arch::x86_64::_mm_sfence();
                }
            }
            let seconds = start.elapsed().as_secs_f64();
            println!("GPU_UPLOAD stream={stream}, {:.2} GB/s", (src.len() * REPS) as f64 / seconds / 1e9);
            assert!(gpu.read_buffer(&heap.whole, 0, HEAP) == src);
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    // Darner 1778afb (GPL-3.0-or-later). Check the live texture through Tequila's existing raw-byte lookup.
    #[test]
    fn a_texture_record_has_no_raw_bytes() {
        use crate::render::files::Files;
        use crate::render::records;
        use crate::render::resources::{Name, tests::plain};
        use crate::render::textures::Textures;
        use crate::render::views::{Mapped, Views, WORDS};

        let Some(gpu) = Gpu::get() else { return };
        let space = Arc::new(Space::new(&gpu.device).expect("space"));
        let textures = Arc::new(Textures::new(&gpu.device).expect("textures"));
        let tables = Arc::new(Mapped::new(&gpu.device, WORDS + 65536).expect("tables"));
        let v = Views::new(&gpu.device, space, textures, tables, Files::new(&gpu.device).expect("the books")).expect("views");
        let depth = [3, 0, 0, 0, 64, 0, 64, 1 | 1 << 16, 20, 1, 0, 0, 2, 0];
        let words = [22, 4, 0x1688, 0, 0, 1, 0, 0, 0, 0];
        let object = plain(depth, 0x5000_0000);
        let record = records::of_object(false, Name::of(object), Some(&words), 60).expect("room");
        // SAFETY: the object and its record are live through the lookup.
        assert_eq!(unsafe { v.raw_bytes(record.as_ptr() as u64) }, None);
        assert_eq!(crate::render::objects::tests::call!(object, 0x10), 0);
    }

    #[test]
    fn backed_view_only_reuses_existing_single_granule_mappings() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).expect("the space");
        for address in [0, GRANULE, SPAN, u64::MAX] {
            assert_eq!(space.backed_view(address, 16), None);
        }
        for base in [0x2ff3_0000, 5 * STEP] {
            space.hold(base, 2 * GRANULE).expect("held");
            if base > SHORT {
                assert_eq!(space.backed_view(base, 256), None, "no alias yet");
            }
            let short = space.short(base, 256).expect("a short address");
            let _held = space.lock();
            for (offset, len) in [(0, 256), (16, 0), (256, 1024), (GRANULE - 16, 16)] {
                let a = base + offset;
                assert!(space.backed(a, len));
                assert_eq!(space.backed_view(a, len), Some((space.va(a), short + offset)));
            }
            assert_eq!(space.backed_view(base + GRANULE - 16, 17), None);
        }
    }

    #[test]
    fn what_lies_high_has_a_short_address_with_the_same_bytes() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).expect("the space");
        let gib = 1u64 << 30;
        assert_eq!(space.short(0x2ff3_0100, 256), Some(0x2ff3_0100), "what is low is its own");
        // Written first, then named; named first, then written; over a granule's end.
        let places = [(5 * gib + 0x100, 256u64), (9 * gib + 0x2_0400, 1024), (7 * gib + GRANULE - 512, 1024)];
        let all: Vec<Vec<u8>> = places.iter().enumerate().map(|(n, p)| bytes_of(n, p.1 as u32)).collect();
        // SAFETY: our own vectors, here and below.
        unsafe { space.write(places[0].0, all[0].as_ptr(), places[0].1) }.expect("written");
        let short: Vec<u64> = places.iter().map(|&(a, n)| space.short(a, n).expect("a short address")).collect();
        for (n, &(address, len)) in places.iter().enumerate().skip(1) {
            unsafe { space.write(address, all[n].as_ptr(), len) }.expect("written");
        }
        for (n, &(address, len)) in places.iter().enumerate() {
            assert!(short[n] + len <= SHORT && short[n] % GRANULE == address % GRANULE);
            let (window, at) = space.place(short[n]).expect("a window");
            assert!(gpu.read_buffer(window, at, len) == all[n], "place {n}: other bytes at its short address");
            assert_eq!(space.short(address, len), Some(short[n]), "it stays the same");
        }
        // Another in the same granule shares it, found without the lock.
        {
            let _held = space.lock();
            assert_eq!(space.short(places[0].0 + 256, 256), Some(short[0] + 256));
        }
        assert_eq!(space.counts.second.load(Relaxed), 4);
        // Memory that goes takes its second address along, and what comes there next is seen there again.
        space.hold(places[0].0, 256).expect("held");
        space.let_go(places[0].0, 256);
        (0..FRAMES + 1).for_each(|_| space.frame());
        assert_eq!(space.counts.second.load(Relaxed), 3);
        let again = bytes_of(9, 256);
        assert_eq!(space.part(places[0].0 / STEP).unwrap().second[(places[0].0 % STEP / GRANULE) as usize].load(Relaxed), 0);
        let named = space.short(places[0].0, 256).expect("a short address");
        unsafe { space.write(places[0].0, again.as_ptr(), 256) }.expect("written");
        let (window, at) = space.place(named).expect("a window");
        assert!(gpu.read_buffer(window, at, 256) == again);
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
        println!("{}", space.line());
    }

    #[test]
    fn what_the_processor_writes_the_card_reads_at_the_same_address_and_back() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).expect("the space");
        let gib = 1u64 << 30;
        // Over a granule's end, the same places 4 GiB apart, over the seam of two windows, right behind it, and at the top.
        let places =
            [gib + 4, 5 * gib + 4, 9 * gib + 4, 5 * GRANULE - 8, 4 * gib + 12, 6 * gib - 32_768, 6 * gib + 16_384, 31 * gib, 2925 * gib + 8, SPAN - 70_000];
        let all: Vec<Vec<u8>> = (0..places.len()).map(|n| bytes_of(n, 70_000)).collect();
        for (&address, bytes) in places.iter().zip(&all) {
            // SAFETY: our own vector.
            unsafe { space.write(address, bytes.as_ptr(), bytes.len() as u64) }.expect("written");
        }
        // The place behind the seam was written last, through the other window, and lies inside the one over it.
        let mut over = all[5].clone();
        over[49_152..].copy_from_slice(&all[6][..70_000 - 49_152]);
        for (n, &address) in places.iter().enumerate() {
            let want = if n == 5 { &over } else { &all[n] };
            let (window, at) = space.place(address).expect("a window");
            assert!(gpu.read_buffer(window, at, 70_000) == *want, "place {n} at {address:#x}: the card read something else");
        }
        // The card writes, the processor reads its bytes in place.
        for (n, &address) in places.iter().enumerate().filter(|(n, _)| *n != 6) {
            let turned: Vec<u8> = all[n].iter().map(|b| !b).collect();
            let (window, at) = space.place(address).expect("a window");
            gpu.write_buffer(window, at, &turned);
            let p = space.pointer(address).expect("memory");
            // SAFETY: the first bytes, inside the granule.
            let first = unsafe { std::slice::from_raw_parts(p, 8) }.to_vec();
            assert_eq!(gpu.read_buffer(window, at, 8), turned[..8]);
            assert_eq!(first, if space.staged { &all[n] } else { &turned }[..8], "at {address:#x}, read in place");
        }
        assert!(space.counts.over_seams.load(Relaxed) == 1 && space.back(SPAN - 4, 8).is_err() && !Space::holds(0, 4));
        assert!(space.place(60 * gib).is_none() && space.va(60 * gib) == 0);
        assert!(space.place_of_any(60 * gib + 8).is_some_and(|p| p.1 == 8) && !space.backed(60 * gib, 4) && space.place_of_any(SPAN).is_none());
        println!("{}", space.line());
    }

    /// Where the processor does not reach the card's memory: what it writes is there for the next list all the same, the last of it counts, and what the
    /// card wrote beside it stays.
    #[test]
    fn what_the_processor_writes_beside_the_cards_memory_is_copied_there_and_nothing_else() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::with(&gpu.device, true).expect("the space");
        // (From the end of a granule through a whole one into a third.)
        let (address, len) = ((5u64 << 30) + GRANULE - 1000, GRANULE + 3000);
        space.hold(address, len).expect("held");
        let card = |at: u64, len: u64| {
            let (window, place) = space.place(at).expect("a window");
            gpu.read_buffer(window, place, len)
        };
        // SAFETY: our own bytes, as many as there are.
        let write = |at: u64, bytes: &[u8]| unsafe { space.write(at, bytes.as_ptr(), bytes.len() as u64) }.expect("written");
        assert!(space.lock().heaps.iter().all(|t| t.heap.as_ref().is_some_and(|h| h.on_card.is_some())), "memory of the card's behind it");
        // The journal finds the way back from the card's address.
        let (va, all) = (space.va(address + 5), space.addresses());
        let &(from, len_there, title) = all[..all.partition_point(|a| a.0 <= va)].last().unwrap();
        assert!(va - from < len_there && title + (va - from) == address + 5 && all.is_sorted());
        assert_eq!(space.bytes_on_card(), HEAP);
        assert_eq!(space.counts.spilled.load(Relaxed), 0);
        assert!(!space.direct_upload(address, len));
        let mut all = bytes_of(3, len as u32);
        write(address, &all);
        assert!(card(address, len) == all);
        // The card writes some of them, and the processor right before and behind, twice.
        let (window, place) = space.place(address + 2000).expect("a window");
        gpu.write_buffer(window, place, &[0xa5; 512]);
        all[2000..2512].fill(0xa5);
        for n in [1u8, 2] {
            write(address + 1900, &[n; 100]);
            write(address + 2512, &[n; 7]);
        }
        // One batched unlock covers the GPU-written gap. Only the dirty spans belong on the queue.
        let mut batch = Written::batch(address, len);
        // SAFETY: the two held, disjoint ranges stay exclusively ours until the batch ends.
        unsafe {
            space.write_no_fence(&mut batch, address + 1900, [2; 100].as_ptr(), 100).unwrap();
            space.write_no_fence(&mut batch, address + 2512, [2; 7].as_ptr(), 7).unwrap();
        }
        space.finish_write_batch(batch, address, len, 107);
        all[1900..2000].fill(2);
        all[2512..2519].fill(2);
        assert!(card(address, len) == all);
        // Its own memory has what the processor wrote, not what the card did.
        let mut seen = [0u8; 4];
        // SAFETY: as above.
        assert!(unsafe { space.read(address + 1998, seen.as_mut_ptr(), 4) } && seen[..2] == [2, 2] && seen[2..] != [0xa5, 0xa5]);
        // Many small ones, by several threads, over many frames' lists.
        for round in 0..20u8 {
            std::thread::scope(|s| {
                for t in 0..8u64 {
                    let write = &write;
                    s.spawn(move || (0..32).for_each(|n| write(address + 4096 + (t * 32 + n) * 48, &[round ^ n as u8; 48])));
                }
            });
            let there = card(address + 4096, 8 * 32 * 48);
            assert!(there.chunks(48).enumerate().all(|(i, c)| c.iter().all(|&b| b == round ^ (i % 32) as u8)), "round {round}");
        }
        assert!(space.mapper.line().contains("copies to the card"));
        // Release the last pair after an unmap even if there are no more uploads.
        write(address, &[3; 16]);
        space.let_go(address, len);
        (0..FRAMES).for_each(|_| space.frame());
        {
            let mut b = space.lock();
            space.heaps_go(&mut b, space.frames(), Reserve { spare: 0, low: 0, immediate: true });
            assert_eq!(b.gone.len(), 1);
            assert!(space.past(&mut b).is_empty());
        }
        gpu.run(|_| {});
        space.frame();
        assert_eq!((space.bytes_on_card(), space.counts.heaps.load(Relaxed)), (0, 0));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn direct_writes_do_not_lock_backing_or_schedule_copies() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::with(&gpu.device, false).unwrap();
        let at = 5 * STEP;
        space.hold(at, GRANULE).unwrap();
        space.mapper.settle();
        let value = space.mapper.sent();
        {
            let b = space.lock();
            assert!(b.heaps.iter().all(|t| t.heap.as_ref().is_some_and(|h| h.on_card.is_none())));
            // The direct path must not need this lock even for a nonempty span.
            space.to_card(at, GRANULE).unwrap();
        }
        // SAFETY: the source holds all the bytes and the destination is ours.
        unsafe { space.write(at, [0x5a; 48].as_ptr(), 48) }.unwrap();
        assert_eq!(space.mapper.sent(), value);
        let (window, offset) = space.place(at).unwrap();
        assert_eq!(gpu.read_buffer(window, offset, 48), [0x5a; 48]);
        assert!(!space.mapper.line().contains("copies to the card"));
        assert!(gpu.complaints().is_empty());
    }

    #[test]
    fn memory_goes_with_the_last_buffer_and_serves_the_next() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).expect("the space");
        let (a, b) = (3u64 << 30, 40u64 << 30);
        // Two buffers share a granule; the first one's end leaves it to the other.
        space.hold(a, 3 * GRANULE + 100).expect("held");
        space.hold(a + 3 * GRANULE + 256, 1000).expect("held");
        space.let_go(a, 3 * GRANULE + 100);
        for _ in 0..FRAMES {
            assert!(space.backed(a, 4), "lists in flight still read it");
            space.frame();
        }
        assert!(!space.backed(a, 4) && !space.backed(a + 2 * GRANULE, 4) && space.backed(a + 3 * GRANULE, 1256));
        // Held again before it left: it stays.
        space.let_go(a + 3 * GRANULE + 256, 1000);
        space.hold(a + 3 * GRANULE, 8).expect("held");
        (0..2 * FRAMES).for_each(|_| space.frame());
        assert!(space.backed(a + 3 * GRANULE, 8));
        // What was given back serves another address, and the first one gets other memory when it is used again.
        let all: Vec<Vec<u8>> = (0..2).map(|n| bytes_of(n + 40, 3 * GRANULE as u32)).collect();
        for (&address, bytes) in [b, a].iter().zip(&all) {
            // SAFETY: our own vector.
            unsafe { space.write(address, bytes.as_ptr(), bytes.len() as u64) }.expect("written");
        }
        for (&address, bytes) in [b, a].iter().zip(&all) {
            let (window, at) = space.place(address).expect("a window");
            assert!(gpu.read_buffer(window, at, bytes.len() as u64) == *bytes, "at {address:#x}");
        }
        assert_eq!((space.counts.heaps.load(Relaxed), space.counts.given_back.load(Relaxed)), (HEAP, 3 * GRANULE));
        println!("{}", space.line());
    }

    /// Times for people: what heaps of several sizes cost.
    #[test]
    #[ignore = "a measurement"]
    fn what_a_heap_costs() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).expect("the space");
        let window = space.window(9).expect("a window").resource.clone();
        for mib in [1u64, 2, 4, 8, 16, 64] {
            let (bytes, count) = (mib << 20, (512 / mib).min(128));
            let began = std::time::Instant::now();
            let heaps: Vec<Heap> = (0..count).map(|_| space.heap_of(bytes, UPLOAD, D3D12_HEAP_FLAG_CREATE_NOT_ZEROED).expect("a heap")).collect();
            let made = began.elapsed();
            let mut b = space.lock();
            let first = b.heaps.len() as u32;
            b.heaps.extend(heaps.into_iter().map(Tiles::whole));
            let tiles = (bytes / GRANULE) as u32;
            let began = std::time::Instant::now();
            for n in 0..count as u32 {
                space.map(&mut b, vec![Run { window: 9, earlier: 0, to: 0, heap: first + n, from: 0, tiles: tiles.min(16) }]).expect("mapped");
                space.mapper.tell().expect("told");
            }
            let mapped = began.elapsed();
            crate::render::mapper::tests::before(&gpu.device, &gpu.queue);
            gpu.run(|_| {});
            let gone: Vec<Tiles> = b.heaps.split_off(first as usize);
            drop(b);
            let began = std::time::Instant::now();
            drop(gone);
            let each = |d: std::time::Duration| d.as_secs_f64() * 1e6 / count as f64;
            println!("{mib:3} MiB, {count:3} of them: made in {:6.0} us, mapped in {:5.0} us, gone in {:5.0} us each", each(made), each(mapped), each(began.elapsed()));
        }
        // Scattered tiles one by one, and all at once.
        {
            let heap = space.heap_of(HEAP, UPLOAD, D3D12_HEAP_FLAG_CREATE_NOT_ZEROED).expect("a heap");
            let rows: Vec<Row> = (0..32).map(|n| Row { to: 2 * n, from: 2 * n, tiles: 1 }).collect();
            let took = |rows: &[Row]| {
                let began = std::time::Instant::now();
                for _ in 0..100 {
                    space.mapper.map(&window, Some(&heap.heap), rows);
                    space.mapper.tell().expect("told");
                }
                began.elapsed().as_secs_f64() * 1e4
            };
            println!("a mapping's call with its signal {:.1} us, with 32 rows {:.1} us", took(&rows[..1]), took(&rows));
            space.mapper.settle();
        }
        drop(window);
        // Memory only the card sees, alone and with textures.
        for mib in [1u64, 2, 8, 64] {
            let count = (512 / mib).min(64);
            let desc = D3D12_HEAP_DESC {
                SizeInBytes: mib << 20,
                Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS | D3D12_HEAP_FLAG_CREATE_NOT_ZEROED,
                ..Default::default()
            };
            let began = std::time::Instant::now();
            let all: Vec<ID3D12Heap> = (0..count)
                .map(|_| {
                    let mut h = None;
                    // SAFETY: a plain creation.
                    unsafe { gpu.device.CreateHeap(&desc, &mut h) }.unwrap();
                    h.unwrap()
                })
                .collect();
            let made = began.elapsed();
            let began = std::time::Instant::now();
            drop(all);
            let each = |d: std::time::Duration| d.as_secs_f64() * 1e6 / count as f64;
            println!("{mib:3} MiB of the card's alone: made in {:6.0} us, gone in {:5.0} us each", each(made), each(began.elapsed()));
        }
        for (name, side, format, flags) in [("1024 depth", 1024u32, 53u32, 2u32), ("2048 colour", 2048, 10, 1), ("2048 for shaders", 2048, 10, 4), ("256 for shaders", 256, 28, 4)] {
            let textures = super::super::textures::Textures::new(&gpu.device).unwrap();
            let shape = [3, 0, 0, 0, side, 0, side, 1 | 1 << 16, format, 1, 0, 0, flags, 0u32];
            let began = std::time::Instant::now();
            (0..32).for_each(|n| drop(textures.of(0x1000 * (n + 1), &shape).expect("a texture")));
            println!("{name}: {:.0} us each; {}", began.elapsed().as_secs_f64() * 1e6 / 32.0, textures.line().chars().take(40).collect::<String>());
        }
    }

    #[test]
    fn heaps_with_nothing_in_them_go_back_and_nothing_leads_to_them() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).expect("the space");
        // So many stay in any case: they are used by something, and let go at the end only.
        let reserve = Reserve::current(space.stock_pressure());
        let keep = reserve.spare;
        let spare = 60u64 << 30;
        space.hold(spare, keep as u64 * HEAP).expect("held");
        let there = || (space.counts.heaps.load(Relaxed) / HEAP - keep as u64, space.counts.heaps_gone.load(Relaxed));
        let frames = |n: u64| (0..n).for_each(|_| space.frame());
        let put = |address: u64, seed: usize, len: u32| {
            space.hold(address, len.into()).expect("held");
            let bytes = bytes_of(seed, len);
            // SAFETY: our own vector.
            unsafe { space.write(address, bytes.as_ptr(), len.into()) }.expect("written");
            bytes
        };
        let seen = |address: u64, len: u64| {
            let (window, at) = space.place(address).expect("a window");
            gpu.read_buffer(window, at, len)
        };
        // The first fills a heap. The second lies in two others, over a seam between two windows, and has a second address and one for texels
        // of twelve bytes.
        let (a, b, c) = (3u64 << 30, (40u64 << 30) - (1 << 20), 50u64 << 30);
        put(a, 1, HEAP as u32);
        let of_b = put(b, 2, (HEAP + 4 * GRANULE) as u32);
        let before = b / STEP * STEP + STEP;
        assert_eq!(before, 40 << 30);
        let short = space.short(b, 64).expect("a second address");
        assert!(seen(short, 64) == of_b[..64]);
        let (twelve, at, _) = (0..3).filter_map(|n| space.on_twelve(b + 4 * n, 24)).find(|(w, ..)| w.as_raw() != space.place(b).unwrap().0.as_raw()).expect("another window");
        assert_eq!(at % 12, 0);
        assert_eq!(there(), (3, 0));
        // Both go. The third lies in the first heap then, and takes the second address the second one had. (The spare ones are empty as well: of
        // all with nothing in them so many stay.)
        space.let_go(a, HEAP);
        space.let_go(b, HEAP + 4 * GRANULE);
        frames(FRAMES);
        let of_c = put(c, 3, 100);
        assert_eq!(space.short(c, 64), Some(short), "a second address is used again");
        assert!(seen(short, 64) == of_c[..64]);
        // Even immediate trimming keeps these three heaps until more than the reserve is idle.
        assert_eq!(seen(b + GRANULE, 64), of_b[GRANULE as usize..][..64]);
        space.let_go(spare, keep as u64 * HEAP);
        frames(FRAMES + KEPT - 1);
        assert_eq!(there(), (3, 0));
        frames(FRAMES + 1);
        // (When the queue has come by: it is told of what was mapped when lists are submitted.)
        assert_eq!(there(), (3, 0));
        gpu.run(|_| {});
        frames(1);
        assert_eq!(there(), (1, 2), "the two empty heaps above the reserve went");
        for from in [b + GRANULE, before + GRANULE] {
            assert_eq!(seen(from, 64), vec![0; 64], "nothing is behind {from:#x}");
        }
        assert_eq!(gpu.read_buffer(twelve, at, 24), vec![0; 24]);
        assert!(seen(short, 64) == of_c[..64] && seen(c, 100) == of_c, "what leads elsewhere by now stays");
        // Used again, they have memory again, and a new heap has the number of one that went.
        let more = 2 + keep as u64;
        let of_b = put(b, 4, (more * HEAP) as u32);
        assert!(seen(b, 3 * HEAP / 2) == of_b[..(3 * HEAP / 2) as usize]);
        assert!(seen(before, 1 << 20) == of_b[1 << 20..2 << 20]);
        assert!(seen(b + (more - 1) * HEAP, 64) == of_b[((more - 1) * HEAP) as usize..][..64]);
        assert!(seen(short, 64) == of_c[..64]);
        assert_eq!((there(), space.lock().heaps.len()), ((3, 2), keep + 3));
        println!("{}", space.line());
        let said = gpu.complaints();
        assert!(said.is_empty(), "{said:?}");
    }

    /// vkd3d-proton cuts heaps for buffers under 2 MiB out of blocks of 16 MiB, which one heap that is still there keeps on the card.
    #[test]
    fn a_heap_is_large_enough_to_be_memory_of_its_own_under_linux() {
        const { assert!(HEAP >= 2 << 20) };
    }

    #[test]
    fn normal_pressure_keeps_the_stock_burst_reserve() {
        assert_eq!((SPARE, LOW), (24, 512));
        assert_eq!(LOW as u64 * GRANULE, 32 << 20);
        assert_eq!(Reserve::for_budget(Pressure::Normal, true, true, true, true), Reserve { spare: 24, low: 512, immediate: false });
    }

    #[test]
    fn spare_and_refill_respect_the_floors_with_every_trim_setting() {
        let original = Reserve { spare: SPARE, low: LOW, immediate: false };
        let tiles = (HEAP / GRANULE) as usize;
        for (pressure, spare, low) in [(Pressure::Normal, 24, 16), (Pressure::Small, 12, 8), (Pressure::Tight, 8, 4)] {
            for trim in [false, true] {
                for prompt in [false, true] {
                    for tune in [false, true] {
                        let immediate = pressure == Pressure::Tight || (trim && prompt && !tune);
                        let reserve = Reserve::for_budget(pressure, true, trim, prompt, tune);
                        assert_eq!(reserve, Reserve { spare, low: low * tiles, immediate });
                        assert!(reserve.low <= reserve.spare * tiles);
                        assert_eq!(Reserve::for_budget(pressure, false, trim, prompt, tune), original);
                    }
                }
            }
        }
    }

    #[test]
    fn only_small_cards_spill_and_tight_refill_never_falls_back_to_local() {
        use Pressure::*;
        const CAP: u64 = 7400 << 20;
        let all = Placement { spill: true, rr_reserve: true, rr_local: rr_local(None, true), guard_ahead: true };
        assert_eq!(all.rr_local, 1792 << 20);
        let legacy = Placement { rr_local: rr_local(None, false), ..all };
        assert_eq!(legacy.rr_local, 1408 << 20);
        assert!(legacy.beside(Small, CAP, 1408 << 20, true));
        assert!(!all.beside(Small, CAP, 1408 << 20, true));
        assert!(all.beside(Tight, CAP, 1408 << 20, true));
        for invalid in ["", "-1", "1.5", "18446744073709551615"] {
            assert_eq!(rr_local(Some(invalid), true), RR_LOCAL);
            assert_eq!(rr_local(Some(invalid), false), legacy.rr_local);
        }
        let custom = Placement { rr_local: rr_local(Some(" 896 "), true), ..all };
        assert!(!custom.beside(Small, CAP, (896 << 20) - 1, true));
        assert!(custom.beside(Small, CAP, 896 << 20, true));
        assert!(!all.beside(Small, CAP, 896 << 20, true));
        assert_eq!(rr_local(Some("0"), true), 0);
        for size in [0, (8 << 30) + 1, 12 << 30, 16 << 30] {
            for pressure in [Normal, Small, Tight] {
                assert!(!all.beside(pressure, size, RR_LOCAL, true));
            }
        }
        assert!(!all.beside(Normal, CAP, RR_LOCAL, true));
        assert!(!all.beside(Small, CAP, RR_LOCAL - HEAP, true));
        assert!(!all.beside(Small, CAP, RR_LOCAL, false));
        assert!(all.beside(Small, CAP, RR_LOCAL, true));
        assert!(all.beside(Tight, 8 << 30, 0, false));
        let late = Placement { rr_reserve: false, ..all };
        assert!(!late.beside(Small, CAP, RR_LOCAL, true));
        assert!(late.beside(Tight, CAP, 0, true));
        let local = Placement { spill: false, ..all };
        assert!(!local.beside(Small, CAP, RR_LOCAL, true));
        assert!(!local.beside(Tight, CAP, RR_LOCAL, true));
        assert_eq!(all.ahead(Normal, false, true), Some(UPLOAD));
        assert_eq!(all.ahead(Tight, true, true), Some(SPILL));
        assert_eq!(all.ahead(Tight, true, false), None);
        assert_eq!(local.ahead(Tight, false, true), None);
        let original = Placement { guard_ahead: false, ..local };
        assert_eq!(original.ahead(Tight, false, true), Some(UPLOAD));
    }

    const MIB: u64 = 1 << 20;

    fn looked(on: bool, card: u64, used: u64, room: u64) -> LocalRoom {
        let it = LocalRoom::new(on, None);
        it.look(Instant::now(), card, 0, true, || Some([used, room]));
        it
    }

    /// What a card has and what Windows gives the game of it: one of 6 GB, an RTX 5060 as in a player's log, and the largest that counts as small.
    const SMALL_CARDS: [(u64, u64); 3] = [(6141 * MIB, 5226 * MIB), (7895 * MIB, 6771 * MIB), (8 << 30, 7400 * MIB)];

    #[test]
    fn buffers_stay_on_a_small_card_until_it_is_short_itself() {
        use Pressure::*;
        let place = Placement { spill: true, rr_reserve: true, rr_local: RR_LOCAL, guard_ahead: true };
        for (card, room) in SMALL_CARDS {
            for fg in [false, true] {
                // The caches are going: first below their line, then up to where that ends.
                for free in [768 * MIB + HEAP, 1024 * MIB - 1, 1280 * MIB - 1] {
                    let caches = Pressure::sample(room, room - free, true, fg).0;
                    let old = looked(false, card, room - free, room).pressure(caches, 0);
                    let new = looked(true, card, room - free, room).pressure(caches, 0);
                    assert_eq!(old, caches);
                    assert_eq!(place.beside(old, card, 0, false), caches == Tight);
                    assert!(!place.beside(new, card, 0, false), "{room} {free}: there is room");
                    // Then they are made ahead there too, not on the frame that wants them.
                    assert!(!place.guard(new));
                    assert_eq!(place.ahead(new, false, true), Some(UPLOAD));
                }
                assert_eq!(Pressure::sample(room, room - 1100 * MIB, true, true).0, Tight, "a card that runs with 1.1 GiB free and generated pictures");
                // Short, or over: beside it, as before.
                for used in [room - 768 * MIB - HEAP + 1, room - 500 * MIB, room, room + 1300 * MIB] {
                    let caches = Pressure::sample(room, used, true, fg).0;
                    assert_eq!(caches, Tight);
                    assert_eq!(looked(true, card, used, room).pressure(caches, 0), Tight);
                    assert!(place.beside(Tight, card, 0, false));
                }
            }
        }
        // Ray Reconstruction's part of the card stays its own.
        let new = looked(true, 7895 * MIB, 5671 * MIB, 6771 * MIB).pressure(Tight, 0);
        assert!(place.beside(new, 7895 * MIB, RR_LOCAL, true));
    }

    #[test]
    fn a_burst_between_two_looks_ends_where_the_card_would_be_short() {
        for (card, room) in SMALL_CARDS {
            // 300 MiB more than the line, and 800 MiB come within one frame.
            let used = room - 1068 * MIB;
            let it = LocalRoom::new(true, None);
            let before = 1500 * MIB;
            it.look(Instant::now(), card, before, true, || Some([used, room]));
            let (mut local, mut beside) = (before, 0);
            for _ in 0..800 * MIB / HEAP {
                if it.pressure(Pressure::Tight, local) == Pressure::Tight { beside += HEAP } else { local += HEAP }
            }
            assert_eq!((local - before, beside), (300 * MIB, 500 * MIB));
            // Heaps that went since then are no room until Windows says so.
            assert!(it.fits(before - 200 * MIB) && !it.fits(before + 300 * MIB));
        }
    }

    #[test]
    fn a_change_of_upscaler_leaves_the_buffers_on_a_card_that_is_full_for_a_moment() {
        // As in a player's log: 7,151 of 7,616 MiB in use when 322 MiB of buffers were asked for.
        let (card, room) = (7895 * MIB, 7616 * MIB);
        let it = looked(true, card, 7151 * MIB, room);
        let place = Placement { spill: true, rr_reserve: true, rr_local: RR_LOCAL, guard_ahead: true };
        assert!(place.beside(it.pressure(Pressure::Tight, 0), card, 0, true), "without it they go beside the card");
        assert!(it.stays_for_now(322 * MIB));
        assert!(!it.stays_for_now(402 * MIB), "not to the last byte");
        assert!(!place.beside(Pressure::Normal, card, RR_LOCAL, true));
        // Nobody knows how much is left, a larger card, or the player said how much is to be: as ever.
        assert!(!looked(true, 16 << 30, 0, 15 << 30).stays_for_now(0) && !looked(false, card, 0, room).stays_for_now(0));
        let said = LocalRoom::new(true, Some(512 * MIB));
        said.look(Instant::now(), card, 0, true, || Some([7151 * MIB, room]));
        assert!(!said.stays_for_now(0));
    }

    #[test]
    fn larger_cards_place_their_buffers_as_before() {
        use Pressure::*;
        // One of 10, 12, 16 and 24 GB, however little is left. (No question to the driver either.)
        for (card, room) in [(10_051 * MIB, 9300 * MIB), (11_943 * MIB, 11_000 * MIB), (16_048 * MIB, 15_280 * MIB), (24 << 30, 23 << 30), (0, 6 << 30)] {
            let it = LocalRoom::new(true, None);
            it.look(Instant::now(), card, 0, true, || panic!("asked for a card of {card} bytes"));
            for free in [0, 500 * MIB, 1100 * MIB, 4 << 30] {
                for fg in [false, true] {
                    let caches = Pressure::sample(room, room - free, false, fg).0;
                    assert_eq!(it.pressure(caches, 0), caches);
                }
            }
            assert_eq!([Normal, Small, Tight].map(|p| it.pressure(p, 0)), [Normal, Small, Tight]);
        }
        // What they keep ready is what it was. (A small card's reserve goes by the caches' pressure still.)
        assert_eq!(Reserve::for_budget(Normal, true, true, true, true), Reserve { spare: SPARE, low: LOW, immediate: false });
    }

    #[test]
    fn a_look_lasts_a_while_and_nothing_known_is_no_room() {
        use Pressure::*;
        let (card, room, now) = (7895 * MIB, 6771 * MIB, Instant::now());
        let it = LocalRoom::new(true, None);
        assert_eq!(it.pressure(Tight, 0), Tight, "not looked yet");
        it.look(now, card, 0, true, || Some([room - 1100 * MIB, room]));
        it.look(now + LOOKED / 2, card, 0, true, || panic!("asked again so soon"));
        assert_eq!([Normal, Small, Tight].map(|p| it.pressure(p, 0)), [Normal, Small, Small]);
        // Windows does not say, or moves memory of ours out.
        it.look(now + LOOKED, card, 0, true, || None);
        assert_eq!(it.pressure(Tight, 0), Tight);
        // A limit of the player's makes a small card of a large one, until it is lifted.
        it.look(now + 2 * LOOKED, 6 << 30, 0, true, || Some([3 << 30, 6 << 30]));
        assert_eq!(it.pressure(Tight, 0), Small);
        it.look(now + 2 * LOOKED, 16 << 30, 0, true, || panic!("asked for a large card"));
        assert_eq!(it.pressure(Tight, 0), Tight);
        // Switched off it neither asks nor changes anything.
        let off = LocalRoom::new(false, None);
        off.look(now, card, 0, true, || panic!("asked though switched off"));
        assert_eq!(off.pressure(Tight, 0), Tight);
    }

    /// A room that was looked at for 20 s with so much left, and the time of the last look.
    fn calm(card: u64, room: u64, free: u64, under: Option<u64>) -> (LocalRoom, Instant) {
        let (it, start) = (LocalRoom::new(true, under), Instant::now());
        let at = |s| start + Duration::from_secs(s);
        for s in 0..=20 {
            it.look(at(s), card, 0, true, || Some([room - free, room]));
        }
        (it, at(20))
    }

    #[test]
    fn a_calm_card_of_8_gb_keeps_its_buffers_until_less_is_left_than_it_loses_at_times() {
        let (card, room) = (7895 * MIB, 6771 * MIB);
        let used = |free: u64| Some([room - free, room]);
        // As ever at first; after a while 384 MiB are enough, and what is made since the last look counts.
        assert!(!looked(true, card, room - 500 * MIB, room).fits(0));
        let (it, now) = calm(card, room, 500 * MIB, None);
        assert_eq!(it.margin(room), Falls::LEAST);
        assert!(it.fits(116 * MIB - HEAP) && !it.fits(116 * MIB));
        assert_eq!(it.pressure(Pressure::Tight, 0), Pressure::Small);
        // 450 MiB went within two seconds: that much has to be left from then on.
        it.look(now + Duration::from_secs(1), card, 0, true, || used(950 * MIB));
        it.look(now + Duration::from_secs(3), card, 0, true, || used(500 * MIB));
        assert_eq!(it.margin(room), 450 * MIB);
        assert!(it.fits(50 * MIB - HEAP) && !it.fits(50 * MIB));
        // More than what makes the card short is never asked for.
        it.look(now + Duration::from_secs(4), card, 0, true, || used(4000 * MIB));
        it.look(now + Duration::from_secs(5), card, 0, true, || used(768 * MIB + HEAP));
        assert!(it.margin(room) == 768 * MIB && it.fits(0) && !it.fits(1));
        // A loading screen, memory that was moved out and a refusal all begin it anew.
        for how in 0..3 {
            let (it, now) = calm(card, room, 500 * MIB, None);
            match how {
                0 => it.look(now + LOOKED, card, 0, false, || used(500 * MIB)),
                1 => it.look(now + LOOKED, card, 0, true, || None),
                _ => {
                    it.refuses(now);
                    assert!(!it.fits(0), "at once");
                    it.look(now + LOOKED, card, 0, true, || panic!("asked a card that has just refused"));
                }
            }
            assert!(!it.fits(0) && it.margin(room) == 768 * MIB, "{how}");
            it.look(now + card::KEPT, card, 0, true, || used(500 * MIB));
            assert!(!it.fits(0), "{how}");
            it.look(now + card::KEPT + LOOKED, card, 0, true, || used(800 * MIB));
            assert!(it.fits(0), "{how}");
        }
    }

    #[test]
    fn a_card_of_6_gb_does_not_go_over_what_windows_gives_it_however_calm() {
        let (card, gives) = (6141 * MIB, 5152 * MIB);
        limit::on_six(|| {
            // As it counts, and as Windows says it.
            for room in [5632 * MIB, gives] {
                for under in [None, Some(0), Some(384 * MIB)] {
                    let (it, _) = calm(card, room, 600 * MIB, under);
                    let mut local = 0;
                    while it.fits(local) {
                        local += HEAP;
                    }
                    assert!(room - 600 * MIB + local <= gives, "{room} {under:?}");
                    assert!(it.margin(room) >= 512 * MIB);
                }
            }
        });
    }

    #[test]
    fn a_fixed_number_takes_the_place_of_the_measured_one() {
        let (card, room) = (7895 * MIB, 6771 * MIB);
        let fits = |free, under| calm(card, room, free, Some(under)).0.fits(0);
        assert!(fits(600 * MIB + HEAP, 600 * MIB) && !fits(600 * MIB, 600 * MIB));
        assert!(fits(2 * HEAP, 0), "never beside it");
        assert!(!fits(2000 * MIB, 4096 * MIB) && !fits(2000 * MIB, 1536 * MIB), "as it was: by the pressure alone");
        // Refused or not known is no room even so.
        let it = LocalRoom::new(true, Some(0));
        assert!(!it.fits(0));
    }

    #[test]
    fn a_tile_keeps_its_address_apart_from_the_spill_bit() {
        let cpu = 3 * GRANULE as usize;
        for (upload, first) in [(false, false), (true, false), (true, true)] {
            for spill in [false, true] {
                let tile = Tile::new(cpu, upload, first, spill);
                assert_eq!(tile.cpu(), cpu);
                assert_eq!(tile.upload(), upload);
                assert_eq!(tile.0 & Tile::SPILL != 0, spill);
            }
        }
    }

    #[test]
    fn spilled_overlap_counts_only_the_bytes_in_spilled_granules() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).expect("the space");
        let at = 4 * STEP;
        let (g, last) = (at / GRANULE, SPAN / GRANULE - 1);
        // Only the words are looked at: nothing lies behind these addresses.
        let cpu = GRANULE as usize;
        space.set_granule(g, Tile::new(cpu, false, false, true));
        space.set_granule(g + 1, Tile::new(2 * cpu, false, false, false));
        space.set_granule(g + 2, Tile::new(3 * cpu, false, false, true));
        space.set_granule(last, Tile::new(4 * cpu, false, false, true));
        assert_eq!(space.spilled_overlap(at, GRANULE), 0, "no spilled heap is counted");
        space.counts.spilled.store(HEAP, Relaxed);
        assert_eq!(space.spilled_overlap(at, 0), 0);
        assert_eq!(space.spilled_overlap(at + 100, 200), 200);
        assert_eq!(space.spilled_overlap(at, GRANULE), GRANULE);
        assert_eq!(space.spilled_overlap(at + GRANULE, GRANULE), 0);
        assert_eq!(space.spilled_overlap(at + GRANULE - 64, 128), 64);
        assert_eq!(space.spilled_overlap(at + 100, 2 * GRANULE), GRANULE, "the ends of two spilled granules");
        assert_eq!(space.spilled_overlap(at, 4 * GRANULE), 2 * GRANULE);
        assert_eq!(space.spilled_overlap(SPAN - 100, u64::MAX), 100);
        assert_eq!(space.spilled_overlap(SPAN, GRANULE), 0);
        assert_eq!(space.spilled_overlap(u64::MAX, u64::MAX), 0);
        space.counts.spilled.store(0, Relaxed);
        assert_eq!(space.spilled_overlap(at, GRANULE), 0);
    }

    #[test]
    fn refused_upload_tiles_are_reused_without_local_or_spill_charges() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::with(&gpu.device, false).unwrap();
        let at = 4 * STEP;
        cvv::REFUSE_UPLOAD.set(true);
        space.hold(at, GRANULE).unwrap();
        assert!(!cvv::REFUSE_UPLOAD.get());
        assert_eq!(space.local_room.refused.lock().unwrap().is_some(), space.local_upload);
        space.hold(at + GRANULE, GRANULE).unwrap();
        assert_eq!(space.counts.heaps.load(Relaxed), HEAP);
        assert_eq!((space.bytes_on_card(), space.lock().local, space.counts.spilled.load(Relaxed)), (0, 0, 0));
        assert!(!space.direct_upload(at, 2 * GRANULE));
        let data = [0x5a; 128];
        let start = at + GRANULE - 64;
        // SAFETY: both tiles are held, with no other writers.
        unsafe { space.write(start, data.as_ptr(), data.len() as u64) }.unwrap();
        let (window, offset) = space.place(start).unwrap();
        assert_eq!(gpu.read_buffer(window, offset, data.len() as u64), data);
        space.let_go(at, GRANULE);
        space.let_go(at + GRANULE, GRANULE);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn spilled_tiles_survive_aliases_and_retire_after_the_mapper() {
        use windows::Win32::Graphics::Dxgi::*;

        let gpu = Gpu::get();
        if std::env::var("TEQUILA_D3D_DEBUG").is_ok_and(|v| v == "1") {
            assert!(gpu.as_ref().is_some_and(|g| g.device.cast::<ID3D12InfoQueue>().is_ok()), "D3D12 debug layer unavailable");
        }
        let Some(gpu) = gpu else { return };
        let space = Space::new(&gpu.device).unwrap();
        let seam = 5 * STEP;
        let at = seam - GRANULE;
        let expected_local = if space.staged || cvv::on_card(&gpu.device) { HEAP } else { 0 };
        space.hold(seam - HEAP, HEAP).unwrap();
        // DXGI usage is process-wide, so report the deltas without asserting them in parallel test runs.
        // SAFETY: query the adapter that owns this test's device.
        let adapter: IDXGIAdapter3 = unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap();
            factory.EnumAdapterByLuid(gpu.device.GetAdapterLuid()).unwrap()
        };
        let usage = || [DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL].map(|group| {
            let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            // SAFETY: a live adapter and an output structure for the requested segment.
            unsafe { adapter.QueryVideoMemoryInfo(0, group, &mut info) }.unwrap();
            info.CurrentUsage as i64
        });
        let before = usage();
        // Inject one new L0 heap at the window seam without changing the process-wide budget for other tests.
        {
            let mut b = space.lock();
            space.back_with(&mut b, at, 2 * GRANULE, false, |_, _| space.heap_of(HEAP, SPILL, D3D12_HEAP_FLAG_CREATE_NOT_ZEROED)).unwrap();
            let heap = b.heap(b.places[&(seam / GRANULE)].0).unwrap();
            assert!(heap.spill && !heap.gpu_upload);
            // SAFETY: a query on the heap that backs the mapped granule.
            let props = unsafe { heap.heap.GetDesc().Properties };
            assert_eq!(props.MemoryPoolPreference, D3D12_MEMORY_POOL_L0);
            assert_eq!(props.CPUPageProperty, D3D12_CPU_PAGE_PROPERTY_WRITE_COMBINE);
            assert_eq!(b.local, expected_local);
            assert_eq!(b.available(false), 0);
            assert_eq!(b.available(true) as u64, HEAP / GRANULE - 1);
        }
        assert!(!space.direct_upload(seam, GRANULE));
        assert!(!space.direct_upload(at, 2 * GRANULE));
        let after = usage();
        println!("DXGI change for one spill heap in KiB: local {}, non-local {}", (after[0] - before[0]) >> 10, (after[1] - before[1]) >> 10);
        space.hold(seam, GRANULE).unwrap();
        assert_eq!(space.bytes_on_card(), expected_local);
        assert_eq!(space.counts.spilled.load(Relaxed), HEAP);
        let bytes = bytes_of(9, 2 * GRANULE as u32);
        // SAFETY: both sides of the seam are held and the whole source is in the vector.
        unsafe { space.write(at, bytes.as_ptr(), 2 * GRANULE) }.unwrap();
        let (window, offset) = space.place(at).unwrap();
        assert!(gpu.read_buffer(window, offset, 2 * GRANULE) == bytes);
        let short = space.short(seam, 64).unwrap();
        let (low, pos) = space.place(short).unwrap();
        assert_eq!(gpu.read_buffer(low, pos, 64), bytes[GRANULE as usize..][..64]);
        let (earlier, start, _) = space.on_twelve(seam + 4, 24).unwrap();
        gpu.write_buffer(earlier, start, &[77; 24]);
        let mut back = [0; 24];
        // SAFETY: the card's write completed, and the destination holds all 24 bytes.
        assert!(unsafe { space.read(seam + 4, back.as_mut_ptr(), 24) });
        assert_eq!(back, [77; 24]);
        assert_eq!(gpu.read_buffer(low, pos + 4, 24), back);

        space.let_go(seam, GRANULE);
        (0..FRAMES - 1).for_each(|_| space.frame());
        assert!(space.backed(seam, 1));
        space.frame();
        assert!(!space.backed(seam, 1));
        {
            let mut b = space.lock();
            assert_eq!(b.beside.len() as u64, HEAP / GRANULE);
            space.heaps_go(&mut b, space.frames(), Reserve { spare: 0, low: 0, immediate: true });
            assert!(b.beside.is_empty() && b.free.is_empty());
            assert_eq!(b.gone.len(), 1);
            assert!(space.past(&mut b).is_empty(), "unmaps have not yet been submitted");
        }
        assert_eq!(space.counts.spilled.load(Relaxed), HEAP);
        gpu.run(|_| {});
        space.frame();
        assert_eq!(space.counts.spilled.load(Relaxed), 0);
        assert_eq!(space.counts.heaps.load(Relaxed), HEAP);
        assert_eq!(space.bytes_on_card(), expected_local);
        assert_eq!(gpu.read_buffer(earlier, start, 24), [0; 24]);
        assert_eq!(gpu.read_buffer(low, pos, 64), [0; 64]);
        assert_eq!(gpu.read_buffer(window, offset + GRANULE, 64), [0; 64]);
        assert_eq!(gpu.read_buffer(window, offset, 64), bytes[..64]);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn a_gpu_only_hold_survives_the_last_cpu_owner() {
        let mut b = Backing::default();
        let g = 7;
        let at = g * GRANULE;
        assert!(!b.shared(g, at, at + GRANULE));
        b.meant.entry(g).or_default().buffers = 1;
        assert!(b.shared(g, at, at + GRANULE));
        b.held.entry(g).or_default().users = 1;
        b.meant.remove(&g);
        assert!(b.shared(g, at, at + GRANULE));
        assert!(!b.shared(g + 1, at, at + GRANULE));
        b.held.remove(&g);
        b.meant.entry(g).or_default().named = Some(Named { who: "test", from: 8, to: 64, frame: 0 });
        assert!(b.shared(g, at + 9, at + 64));
        assert!(!b.shared(g, at + 8, at + 64));
        b.held.entry(g).or_default().users = 1;
        assert!(b.shared(g, at + 8, at + 64));
    }

    #[test]
    fn a_second_release_restarts_the_full_wait_for_the_tile() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).unwrap();
        let at = 3 << 30;
        space.hold(at, GRANULE).unwrap();
        space.let_go(at, GRANULE);
        (0..FRAMES - 1).for_each(|_| space.frame());
        space.hold(at + 64, 4).unwrap();
        space.let_go(at + 64, 4);
        (0..FRAMES - 1).for_each(|_| space.frame());
        assert!(space.backed(at, GRANULE));
        space.frame();
        assert!(!space.backed(at, 1));
        assert_eq!(space.counts.given_back.load(Relaxed), GRANULE);
    }

    #[test]
    fn failure_on_the_next_heap_returns_unpublished_tiles_without_unmapping_live_ones() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).unwrap();
        let at = 3 << 30;
        space.hold(at, GRANULE).unwrap();
        let live = space.va(at);
        let mut calls = 0;
        let mut b = space.lock();
        let before = b.shown.clone();
        let made = space.back_with(&mut b, at, 2 * HEAP + GRANULE, false, |_, _| {
            calls += 1;
            if calls == 2 { return Err("injected failure".into()) }
            space.heap(HEAP)
        });
        assert_eq!(made, Err("injected failure".into()));
        assert_eq!(b.places.len(), 1);
        assert_eq!(b.shown, before);
        assert_eq!(b.free.len() as u64, 2 * HEAP / GRANULE - 1);
        assert_eq!(b.empty.len(), 1);
        assert_eq!((space.va(at), b.users(at / GRANULE)), (live, 1));
        assert!(!space.backed(at + GRANULE, 4));
        drop(b);
        space.hold(at + GRANULE, HEAP).unwrap();
        assert_eq!(space.counts.heaps.load(Relaxed), 2 * HEAP);
    }

    #[test]
    fn a_missing_heap_rejects_the_whole_batch_before_mapping_any_tiles() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).unwrap();
        let mut b = space.lock();
        b.heaps.push(Tiles::dealt(space.heap(HEAP).unwrap()));
        b.heaps.push(Tiles { heap: None, used: 0, shows: Vec::new() });
        let runs = (0..2).map(|heap| Run { window: 1, earlier: 0, to: heap, heap, from: 0, tiles: 1 }).collect();
        let before = space.mapper.sent();
        assert!(space.map(&mut b, runs).is_err());
        assert_eq!(space.mapper.sent(), before);
        assert!(b.shown.is_empty());
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn holes_in_other_heaps_are_part_of_the_reserve() {
        if std::env::var_os(limit::TIGHT_HEAPS).is_none() && std::env::var_os("LARP_PC_VRAM_PACK").is_none() && card::get().is_none() {
            assert!(!limit::in_pack(limit::TIGHT_HEAPS), "no card asks for it");
        }
        assert_eq!([0, TILES_PER_HEAP - 1, TILES_PER_HEAP, 10 * TILES_PER_HEAP, 1000 * TILES_PER_HEAP].map(|holes| spare_beside(SPARE, holes)), [SPARE, SPARE, SPARE - 1, SPARE - 10, SPARE_LEAST]);
        assert_eq!(spare_beside(0, 500), 0);
        // No less is free in all than without it.
        for spare in [8, 12, SPARE] {
            assert!((0..2000).all(|holes| spare_beside(spare, holes) * TILES_PER_HEAP + holes >= spare * TILES_PER_HEAP), "{spare}");
        }
    }

    #[test]
    fn empty_heaps_go_sooner_where_others_have_room() {
        let Some(gpu) = Gpu::get() else { return };
        for tight in [false, true] {
            TEST_TIGHT.set(Some(tight));
            let space = Space::new(&gpu.device).unwrap();
            let reserve = Reserve::for_budget(Pressure::Normal, true, true, true, true);
            for _ in 0..reserve.spare {
                assert!(space.stock(space.heap(HEAP).unwrap()));
            }
            // One granule of each of twenty heaps is somebody's: twenty heaps less one granule each are free beside the empty ones.
            {
                let mut b = space.lock();
                for _ in 0..20 {
                    let heap = space.heap(HEAP).unwrap();
                    let n = Space::deal(&mut b, heap);
                    b.heaps[n as usize].used = 1;
                    b.free.drop_heap(n);
                    (1..TILES_PER_HEAP as u32).for_each(|tile| assert!(b.free.insert((n, tile))));
                }
                space.heaps_go(&mut b, KEPT_TIGHT - 1, reserve);
                assert_eq!(b.gone.len(), 0);
                space.heaps_go(&mut b, KEPT_TIGHT, reserve);
                let stay = if tight { spare_beside(reserve.spare, 20 * (TILES_PER_HEAP - 1)) } else { reserve.spare };
                assert_eq!(b.gone.len(), reserve.spare - stay);
                assert!(!tight || b.gone.len() > 10);
                for t in &mut b.heaps {
                    t.used = 0;
                }
            }
            TEST_TIGHT.set(None);
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn pressure_can_return_untouched_worker_heaps_but_not_a_live_tile() {
        let Some(gpu) = Gpu::get() else { return };
        TEST_TIGHT.set(Some(false));
        let space = Space::new(&gpu.device).unwrap();
        let normal_spare = Reserve::for_budget(Pressure::Normal, true, true, true, true).spare;
        let small_spare = Reserve::for_budget(Pressure::Small, true, true, true, true).spare;
        let tight_spare = Reserve::for_budget(Pressure::Tight, true, true, true, true).spare;
        for _ in 0..(normal_spare + 2) {
            assert!(space.stock(space.heap(HEAP).unwrap()));
        }
        let at = 3 << 30;
        space.hold(at, 64).unwrap();
        let bytes = bytes_of(42, 64);
        // SAFETY: the vector and the held range both cover 64 bytes.
        unsafe { space.write(at, bytes.as_ptr(), 64) }.unwrap();
        {
            let mut b = space.lock();
            let before = b.heaps.len();
            assert_eq!(b.empty.len(), before);
            // One live heap and normal_spare + 1 idle. Each delayed trim restarts the wait for the spares, but Tight need not wait.
            for (pressure, now, idle) in [
                (Pressure::Normal, KEPT - 1, normal_spare + 1),
                (Pressure::Normal, KEPT, normal_spare),
                (Pressure::Small, 2 * KEPT - 1, normal_spare),
                (Pressure::Small, 2 * KEPT, small_spare),
                (Pressure::Tight, 2 * KEPT, tight_spare),
            ] {
                let reserve = Reserve::for_budget(pressure, true, true, true, true);
                space.heaps_go(&mut b, now, reserve);
                assert_eq!(b.gone.len(), before - idle - 1);
                assert_eq!(b.free.len(), (idle + 1) * (HEAP / GRANULE) as usize - 1);
                assert!(space.refill(&b, reserve).is_none());
            }
            assert_eq!(b.empty.len(), tight_spare);
        }
        gpu.run(|_| {});
        space.frame();
        assert_eq!(space.counts.heaps.load(Relaxed), (tight_spare as u64 + 1) * HEAP);
        let (window, offset) = space.place(at).unwrap();
        assert_eq!(gpu.read_buffer(window, offset, 64), bytes);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn large_cards_keep_their_stock_until_they_are_all_but_full() {
        use Pressure::*;
        let of = |card, used, room| stock_pressure(true, Tight, card, [used, room], 0);
        // An RTX 5070 on the drive of a player's log, before, in and at the worst of the burst: used as it said, of 10393 MiB.
        let (card, room) = (11_943 * MIB, 10_393 * MIB);
        for used in [9_588 * MIB, 9_858 * MIB, 10_018 * MIB] {
            assert_eq!(Pressure::sample(room, used, false, true).0, Tight);
            assert_eq!(of(card, used, room), Normal);
            assert_eq!(stock_pressure(false, Tight, card, [used, room], 0), Tight, "switched off");
        }
        // One of 10 GB keeps what such a card keeps else.
        assert_eq!(of(10_051 * MIB, 8_700 * MIB, 9_300 * MIB), Small);
        // All but full, over, nobody knows, or Windows moves some of ours out.
        for used in [room - STOCK_FLOOR + 1, room, room + GRANULE] {
            assert_eq!(of(card, used, room), Tight);
        }
        assert_eq!(of(card, 0, 0), Tight);
        assert_eq!(stock_pressure(true, Tight, card, [9_588 * MIB, room], 159 * MIB), Tight);
        // Small cards have rules of their own, and no other pressure changes.
        for (card, room) in SMALL_CARDS {
            assert_eq!(of(card, room / 2, room), Tight);
        }
        for caches in [Normal, Small] {
            assert_eq!(stock_pressure(true, caches, card, [9_588 * MIB, room], 0), caches);
        }
    }

    /// The burst of that log: some 46 heaps are empty when the pressure comes, and buffers for 75 more in 13 frames.
    #[test]
    fn a_burst_that_brings_the_pressure_finds_its_heaps_made() {
        let Some(gpu) = Gpu::get() else { return };
        let play = |on: bool| {
            let space = Space::new(&gpu.device).unwrap();
            space.worker.store(true, Release);
            let pressure = stock_pressure(on, Pressure::Tight, 11_943 * MIB, [9_588 * MIB, 10_393 * MIB], 0);
            let reserve = Reserve::for_budget(pressure, true, true, true, true);
            for _ in 0..46 {
                assert!(space.stock(space.heap(HEAP).unwrap()));
            }
            let (mut worst, mut at) = (Duration::ZERO, 3u64 << 30);
            for frame in 1..=13 {
                // The worker's part between two frames: no more than it gets done in one.
                space.heaps_go(&mut space.lock(), frame, reserve);
                for _ in 0..8 {
                    let more = space.refill(&space.lock(), reserve).and_then(|spill| space.placement.ahead(pressure, spill, false));
                    if let Some(properties) = more {
                        assert!(space.stock(space.heap_to_deal(properties).unwrap()));
                    }
                }
                let began = Instant::now();
                for _ in 0..6 {
                    space.hold(at, HEAP).unwrap();
                    at += HEAP;
                }
                worst = worst.max(began.elapsed());
            }
            let at_once = space.counts.at_once.load(Relaxed);
            println!("stock kept: {on}; {at_once} heaps made by the frames, the worst frame {:.2} ms in it", worst.as_secs_f64() * 1e3);
            at_once
        };
        let tight_spare = (16 << 20) / HEAP;
        assert_eq!((play(false), play(true)), (78 - tight_spare, 0));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn the_first_heaps_have_a_budget_and_stop_before_play() {
        assert!(first_heaps(FIRST_HEAPS - 1, 90, false, false));
        assert!(!first_heaps(FIRST_HEAPS, 90, false, false));
        assert!(!first_heaps(1, 150, false, false));
        assert!(!first_heaps(1, 50, true, false));
        assert!(!first_heaps(1, 50, false, true));
    }

    #[test]
    fn heaps_are_made_ahead_and_let_go_by_another_thread() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).expect("the space");
        space.worker.store(true, Release);
        let c = &space.counts;
        let now = || [&c.ahead, &c.at_once, &c.heaps_gone].map(|n| n.load(Relaxed));
        // (The rounds of that thread, one by one.)
        let work = || while space.round(false).expect("a round") {};
        work();
        let reserve = Reserve::current(space.stock_pressure());
        let low = (reserve.low as u64 * GRANULE).div_ceil(HEAP);
        assert_eq!(now(), [low, 0, 0]);
        // Whoever takes no more than is there makes nothing; what was taken is made up for. Who takes more makes the rest themselves.
        let a = 3u64 << 30;
        space.hold(a, low * HEAP).expect("held");
        assert_eq!(now(), [low, 0, 0]);
        work();
        assert_eq!(now(), [2 * low, 0, 0]);
        space.hold(a + (1 << 30), (low + 1) * HEAP).expect("held");
        assert_eq!(now(), [2 * low, 1, 0]);
        space.mapper.settle();
        let mapped = space.mapper.sent();
        space.let_go(a, low * HEAP);
        space.let_go(a + (1 << 30), (low + 1) * HEAP);
        if !reserve.immediate {
            (0..FRAMES).for_each(|_| space.frame());
            assert_eq!(space.mapper.sent(), mapped, "no unmaps between bursts");
            space.hold(a, 2 * low * HEAP).expect("held again");
            assert_eq!(now(), [2 * low, 1, 0], "the next burst needed no new heaps");
            space.let_go(a, 2 * low * HEAP);
        }
        // Everything goes, in time; the frames only say so, and the thread does it.
        (0..FRAMES + KEPT).for_each(|_| space.frame());
        gpu.run(|_| {});
        std::thread::sleep(std::time::Duration::from_millis(50));
        space.frame();
        assert_eq!(now(), [2 * low, 1, 0]);
        work();
        assert_eq!(now(), [2 * low, 1, 2 * low + 1 - reserve.spare as u64]);
        assert_eq!(c.heaps.load(Relaxed), reserve.spare as u64 * HEAP);
        println!("{}", space.line());
        let said = gpu.complaints();
        assert!(said.is_empty(), "{said:?}");
    }

    #[test]
    fn low_addresses_taken_early_are_given_away_once() {
        let early = Mutex::new(None);
        // (`second` waits until the other tests leave some.)
        let (from, bytes) = reserve_into(&early, second).expect("low addresses");
        assert!(from >= 256 << 20 && from + bytes <= SHORT && SECOND.contains(&bytes));
        let state = |at: u64| {
            let mut info = MEMORY_BASIC_INFORMATION::default();
            // SAFETY: a question about an address, with room for the answer.
            unsafe { VirtualQuery(Some(at as *const _), &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) };
            (info.AllocationBase as u64, info.State)
        };
        assert!([from, from + bytes - 1].map(state).iter().all(|is| *is == (from, MEM_RESERVE)), "nobody else is given them");
        // Asked again, it keeps the same ones.
        assert_eq!(reserve_into(&early, || panic!("reserved twice")), Some((from, bytes)));
        let taken = take_or(&early, || panic!("the early ones were not used")).unwrap();
        assert_eq!((taken.from, u64::from(taken.granules) * GRANULE, taken.free.tail), (from, bytes, 0));
        // They are gone from there: the next one asks for its own.
        let mut asked = 0;
        assert!(take_or(&early, || { asked += 1; None }).is_none() && asked == 1);
    }

    #[test]
    fn without_an_early_reservation_low_addresses_are_asked_for_as_before() {
        let early = Mutex::new(None);
        // It failed early: nothing is kept, and that is no error yet.
        assert_eq!(reserve_into(&early, || None), None);
        let own = take_or(&early, second).expect("low addresses");
        assert!(own.from >= 256 << 20 && own.from + u64::from(own.granules) * GRANULE <= SHORT);
    }

    #[test]
    fn descending_arena_mappings_reverse_only_the_second_wine_attempt() {
        let Some(gpu) = Gpu::get() else { return };
        for wine in [true, false] {
            let space = Space::new(&gpu.device).unwrap();
            let mut order = Vec::new();
            let pair = space.adjacent_or_shared(2 * GRANULE, GRANULE, false, false, wine, |bytes, properties| {
                order.push(properties);
                let mut heap = space.heap_of(bytes, properties, D3D12_HEAP_FLAG_NONE)?;
                // Simulate descending mappings, then an ascending pair on native Windows.
                heap.cpu = match (order.len(), wine) {
                    (1, _) => 10, (2, _) => 0,
                    (3, true) | (4, false) => 2 * GRANULE as usize,
                    (4, true) | (3, false) => 0,
                    _ => panic!("missed a contiguous pair"),
                };
                Ok(heap)
            }).unwrap();
            assert_eq!(order, if wine { [UPLOAD, WRITE_BACK, WRITE_BACK, UPLOAD] } else { [UPLOAD, WRITE_BACK, UPLOAD, WRITE_BACK] });
            assert_eq!((pair[0].0, pair[1].0, pair[0].1.cpu, pair[1].1.cpu), (2 * GRANULE, GRANULE, 0, 2 * GRANULE as usize));
            assert_eq!(space.counts.heaps.load(Relaxed), 3 * GRANULE);
            space.unaccount_arena(&pair);
            assert_eq!((space.counts.heaps.load(Relaxed), space.bytes_on_card()), (0, 0));
        }
        assert!(gpu.complaints().is_empty());
    }

    #[test]
    fn small_arenas_bound_rejected_pairs_and_stop_at_the_first_l0_mapping() {
        assert_eq!(arena_attempts(27 << 20, true), 4);
        assert_eq!(arena_attempts(27 << 20, false), 64);
        assert_eq!(arena_attempts(1 << 30, true), 3);
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::with(&gpu.device, false).unwrap();
        let mut calls = 0;
        let heaps = space.adjacent_or_shared(2 * GRANULE, GRANULE, true, true, false, |bytes, properties| {
            calls += 1;
            assert_eq!((space.counts.heaps.load(Relaxed), space.bytes_on_card()), (0, 0));
            match calls {
                1 => {
                    assert_eq!((bytes, properties), (2 * GRANULE, UPLOAD));
                    cvv::REFUSE_UPLOAD.set(true);
                    let heap = space.heap_of(bytes, properties, D3D12_HEAP_FLAG_NONE)?;
                    assert!(!heap.local && !heap.gpu_upload && !heap.spill);
                    Ok(heap)
                }
                2 => {
                    assert_eq!((bytes, properties), (3 * GRANULE, WRITE_BACK));
                    space.heap_of(bytes, properties, D3D12_HEAP_FLAG_NONE)
                }
                _ => panic!("retried local allocation after fallback"),
            }
        }).unwrap();
        assert_eq!((calls, heaps.len(), space.counts.heaps.load(Relaxed)), (2, 1, 3 * GRANULE));
        assert!(!heaps[0].1.local && !heaps[0].1.gpu_upload);
        assert_eq!(space.bytes_on_card(), 0);
        assert!(gpu.complaints().is_empty());
    }

    #[test]
    fn failed_arena_probes_release_both_complete_and_partial_pairs_before_retry() {
        let Some(gpu) = Gpu::get() else { return };
        for retry in [false, true] {
            for fail_at in 1..=4 {
                let space = Space::new(&gpu.device).unwrap();
                let mut calls = 0;
                let total = || (space.counts.heaps.load(Relaxed), space.bytes_on_card());
                let result = space.adjacent_or_shared(2 * GRANULE, GRANULE, retry, false, true, |bytes, properties| {
                    calls += 1;
                    if calls == fail_at {
                        return Err("injected failure".into());
                    }
                    if calls > fail_at {
                        assert_eq!(total(), (0, 0), "probes still counted at retry");
                        assert_eq!((bytes, properties), (3 * GRANULE, WRITE_BACK));
                    }
                    let mut heap = space.heap_of(bytes, properties, D3D12_HEAP_FLAG_NONE)?;
                    if calls == 1 && fail_at > 2 {
                        // Force a non-adjacent first pair. The probe only compares addresses.
                        heap.cpu = 0;
                    }
                    Ok(heap)
                });
                if retry {
                    let heaps = result.unwrap();
                    assert_eq!((calls, heaps.len(), total()), (fail_at + 1, 1, (3 * GRANULE, 0)));
                    assert!(!heaps[0].1.spill && !heaps[0].1.gpu_upload);
                } else {
                    assert_eq!(result.err().as_deref(), Some("injected failure"));
                    assert_eq!((calls, total()), (fail_at, (0, 0)));
                }
            }
        }
        assert!(gpu.complaints().is_empty());
    }

    #[test]
    fn shared_only_arena_does_not_probe_for_a_local_heap_or_bypass_uploads() {
        let Some(gpu) = Gpu::get() else { return };
        if cvv::on_card(&gpu.device) || !cvv::probe::shared() || !super::super::dlss_inputs::says("LARP_PC_SPACE_SHARED_ARENA") {
            return;
        }
        let space = Space::new(&gpu.device).unwrap();
        let address = 3 * STEP;
        let len = 6 * GRANULE;
        space.arena(address, len, GRANULE, 4 * GRANULE).unwrap();
        assert_eq!(space.bytes_on_card(), 0);
        let copied = if direct_tail() { 0 } else { 2 * GRANULE };
        assert_eq!(space.counts.heaps_most.load(Relaxed), len + copied, "only the arena, and the cached tail's copy where there is one");
        assert!(!space.direct_upload(address, len));
        space.hold(address + len, GRANULE).unwrap();
        assert!(!space.direct_upload(address + len, GRANULE));
        let line = space.line();
        let bus = if space.staged { 0 } else { HEAP };
        assert!(line.contains(&format!("{} MiB of dealt heaps in shared fallback", bus >> 20)));
        assert_eq!(space.bytes_on_card(), HEAP - bus);
        assert!(line.contains(if direct_tail() { "all of it read by the card in place" } else { "with a copy in shared memory" }));
        assert_eq!(space.counts.spilled.load(Relaxed), 0);
        assert!(gpu.complaints().is_empty());
    }

    #[test]
    fn the_arena_is_the_cards_memory_in_one_piece() {
        let Some(gpu) = Gpu::get() else { return };
        let _alone = crate::render::overlap::frames_data_alone();
        let space = Space::new(&gpu.device).expect("the space");
        // The engine's own: 216 pages of 128 KiB.
        let (address, len) = (0x2ff3_0000u64, 216u64 << 17);
        // (What is read back begins inside a tile.)
        let cpu = space.arena(address, len, 40 << 17, (100 << 17) + 5000).expect("the arena");
        assert_eq!(space.backed_view(space.title_address(cpu as u64 + 16), 256), Some((space.va(address + 16), address + 16)));
        println!("{}", space.line());
        let bytes = bytes_of(77, 5_000_000);
        // SAFETY: inside the arena's mapping.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), (cpu + 8_000_000) as *mut u8, bytes.len()) };
        let (window, at) = space.place(address + 8_000_000).expect("a window");
        assert!(gpu.read_buffer(window, at, bytes.len() as u64) == bytes, "the card read something else");
        assert!(space.in_arena(address) && space.in_arena(address + len - 1) && !space.in_arena(address + len) && !space.in_arena(address - 1));
        assert_eq!((space.title_address(cpu as u64 + 8_000_000), space.title_address(cpu as u64 + len)), (address + 8_000_000, cpu as u64 + len));
        let crossing = address + GRANULE - 16;
        assert_eq!(space.backed_view(crossing, 32), Some((space.va(crossing), crossing)));
        assert_eq!(space.known_bytes(address + len - 16, 32), None);
        assert_eq!(space.known_bytes(address, 0), None);
        assert_eq!(space.known_bytes(u64::MAX, 16), None);
        let inside = address + 256;
        assert_eq!(space.known_bytes(inside, 64), Some((space.va(inside), space.short(inside, 64).expect("a short address"))));
        assert_eq!(space.known_bytes(inside + 4, 64), Some((space.va(inside + 4), 0)));
        let beyond = address + 8_000_000;
        assert_eq!(space.known_bytes(beyond, 64), Some((space.va(beyond), space.short(beyond, 64).expect("a low address"))));
        assert_eq!(space.known_bytes(SHORT + 4096, 64), None);
        assert_eq!(space.known_bytes(0, 64), None);
        assert_eq!((space.title_address(address), space.pointer(address + 70_000)), (address, Some((cpu + 70_000) as *mut u8)));
        assert!(space.arena(address, len, len, len).is_err() && space.arena(address + 4, 100, 100, 100).is_err());
        // Over the seam to what the processor reads too: the card sees that part when the engine says so.
        const BEFORE: usize = 3000;
        let seam = address + (100 << 17) - BEFORE as u64;
        let own = cpu + (seam - address) as usize;
        // SAFETY: inside the arena's mapping.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), own as *mut u8, 200_000) };
        let (window, at) = space.place(seam).expect("a window");
        let seen = gpu.read_buffer(window, at, 200_000);
        let local = cvv::on_card(&gpu.device);
        // (Without memory of the card's to copy to, the card reads the processor's bytes in place and nothing has to be said.)
        let direct = !local && direct_tail();
        assert!(seen[..BEFORE] == bytes[..BEFORE], "the card read something else before");
        assert!(if direct { seen[BEFORE..] == bytes[BEFORE..200_000] } else { seen[BEFORE..].iter().all(|b| *b == 0) }, "the card read something else before");
        // SAFETY: as above, and nobody writes there.
        assert!(unsafe { space.written_back(own, 200_000) } != direct && !unsafe { space.written_back(cpu, 200_000) });
        assert!(gpu.read_buffer(window, at, 200_000) == bytes[..200_000], "the card read something else over the seam");
        // What is written for the engine there is seen at once.
        // SAFETY: memory of the test's.
        unsafe { space.write(seam + 50_000, bytes[7..].as_ptr(), 70_000) }.expect("written");
        assert!(gpu.read_buffer(window, at + 50_000, 70_000) == bytes[7..70_007], "the card read something else afterwards");
        // SAFETY: as above.
        assert!(unsafe { std::slice::from_raw_parts((own + 50_000) as *const u8, 70_000) } == &bytes[7..70_007], "the processor read something else");
        let said = if local { "with a copy on the card" } else if direct { "all of it read by the card in place" } else { "with a copy in shared memory" };
        assert!(space.line().contains(said));
        assert_eq!(space.arena.get().map(|b| b.on_card), Some(if local { 100 << 17 } else { 0 }));
        assert_eq!(space.bytes_on_card(), if local { len } else { 0 });
        // All of it to be read, or nothing: one kind of memory.
        for read in [0, len] {
            let space = Space::new(&gpu.device).expect("the space");
            let cpu = space.arena(address, len, 1 << 17, read).expect("the arena");
            let last = cpu + len as usize - 4;
            // SAFETY: as above.
            assert_eq!(unsafe { (last as *mut u32).write(77); space.written_back(last, 4) }, read == 0 && !direct);
            let (window, at) = space.place(address + len - 4).expect("a window");
            assert_eq!((gpu.read_buffer(window, at, 4), space.arena.get().map(|b| b.on_card)), (vec![77, 0, 0, 0], Some(if local { read } else { 0 })));
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn a_view_reads_on_past_the_border_of_a_window_in_the_arena() {
        let Some(gpu) = Gpu::get() else { return };
        let _alone = crate::render::overlap::frames_data_alone();
        let (len, read) = (216u64 << 17, 100u64 << 17);
        // The border in the part of the card's memory, and in the part that is read back.
        for border in [30u64 << 17, 150 << 17] {
            let space = Space::new(&gpu.device).expect("the space");
            let address = 5 * STEP - border;
            let cpu = space.arena(address, len, 40 << 17, read).expect("the arena");
            assert!(space.backed(address, len), "a view of all of it shows nothing");
            let bytes = bytes_of(78, 400_000);
            let at = border - 200_000;
            let own = cpu + at as usize;
            // SAFETY: inside the arena's mapping, and nobody else writes there.
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), own as *mut u8, bytes.len());
                space.written_back(own, bytes.len());
            }
            let (window, place) = space.place(address).expect("a window");
            assert!(gpu.read_buffer(window, place + at, bytes.len() as u64) == bytes, "a view from the beginning read something else");
            // By its own address each side is as before.
            let (window, place) = space.place(5 * STEP).expect("a window");
            assert!(gpu.read_buffer(window, place, 200_000) == bytes[200_000..], "the card read something else past the border");
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn an_address_and_a_view_reach_the_same_bytes() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Arc::new(Space::new(&gpu.device).expect("the space"));
        let buffers = super::super::buffers::Buffers::new(space.clone(), Box::new(|_| {}), Box::new(|_, _| {}));
        let gib = 1u64 << 30;
        // SAFETY: a descriptor heap of our own, one shader-visible and one the clear reads; the buffers live to the end.
        unsafe {
            let heap = |flags| -> ID3D12DescriptorHeap {
                gpu.device
                    .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 8, Flags: flags, NodeMask: 0 })
                    .expect("a heap")
            };
            let (seen, plain) = (heap(D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE), heap(D3D12_DESCRIPTOR_HEAP_FLAG_NONE));
            let size = gpu.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
            for (n, address) in [3 * gib + 256, 7 * gib + 256, 8 * gib - 4096, 127 * gib].into_iter().enumerate() {
                space.back(address, 8192).expect("backed");
                let (window, at) = space.place(address).expect("a window");
                let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_TYPELESS,
                    ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                    Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_UAV {
                            FirstElement: at / 4,
                            NumElements: 2048,
                            Flags: D3D12_BUFFER_UAV_FLAG_RAW,
                            ..Default::default()
                        },
                    },
                };
                let mut handle = plain.GetCPUDescriptorHandleForHeapStart();
                handle.ptr += n * size as usize;
                let mut shown = seen.GetCPUDescriptorHandleForHeapStart();
                shown.ptr += n * size as usize;
                gpu.device.CreateUnorderedAccessView(window, None, Some(&desc), handle);
                gpu.device.CreateUnorderedAccessView(window, None, Some(&desc), shown);
                let mut card = seen.GetGPUDescriptorHandleForHeapStart();
                card.ptr += n as u64 * u64::from(size);
                let value = 0xabcd_0000 + n as u32;
                gpu.run(|l| {
                    l.SetDescriptorHeaps(&[Some(seen.clone())]);
                    buffers.invalidate(address, 8192);
                    l.ClearUnorderedAccessViewUint(card, handle, window, &[value; 4], &[]);
                });
                let p = space.pointer(address).expect("memory").cast::<u32>();
                let there = |more: u64| u32::from_le_bytes(gpu.read_buffer(window, at + more, 4).try_into().unwrap());
                assert_eq!((there(0), there(2048)), (value, value), "a view at {address:#x}");
                if !space.staged {
                    assert_eq!((p.read_volatile(), p.add(512).read_volatile()), (value, value), "a view at {address:#x}");
                }
                buffers.invalidate(address, 4);
                gpu.run(|l| l.WriteBufferImmediate(1, &D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: space.va(address), Value: !value }, None));
                assert_eq!(there(0), !value, "a write by address at {address:#x}");
                if !space.staged {
                    assert_eq!(p.read_volatile(), !value, "a write by address at {address:#x}");
                }
            }
        }
    }

    /// Whatever comes first: the view, the memory, or other memory.
    #[test]
    fn texels_of_twelve_bytes_begin_on_any_four() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).expect("the space");
        let gib = 1u64 << 30;
        // In the middle of a step, in its first granule, over a seam, high up: their windows begin on different remainders of 12.
        let all = [5 * gib + 0x1_2340, 6 * gib + 0x100, 8 * gib - GRANULE - 0x200, 3000 * gib + 0x77_7000];
        let len = 3 * GRANULE;
        let same = |n: usize, address: u64, bytes: &[u8]| {
            for more in [0, 4, 8] {
                let (buffer, at, room) = space.on_twelve(address + more, len - more).expect("a place");
                assert!(at % 12 == 0 && room >= len - more);
                let read = gpu.read_buffer(buffer, at, len - more);
                assert!(read == bytes[more as usize..], "buffer {n}, {more} bytes further on");
            }
        };
        for (n, &address) in all.iter().enumerate() {
            if n % 2 == 0 {
                // Looked at before it has memory: nothing, as a view of nothing shows.
                same(n, address, &vec![0; len as usize]);
            }
            space.hold(address, len).expect("held");
            let bytes = bytes_of(n + 70, len as u32);
            // SAFETY: our own vector.
            unsafe { space.write(address, bytes.as_ptr(), len) }.expect("written");
            same(n, address, &bytes);
        }
        // All of it goes, others take the tiles in another order, and the first come again.
        all.iter().for_each(|&a| space.let_go(a, len));
        (0..=FRAMES).for_each(|_| space.frame());
        space.hold(50 * gib, 5 * GRANULE).expect("held");
        for (n, &address) in all.iter().enumerate().rev() {
            assert!(!space.backed(address, 4));
            space.hold(address, len).expect("held");
            let bytes = bytes_of(n + 90, len as u32);
            // SAFETY: as above.
            unsafe { space.write(address, bytes.as_ptr(), len) }.expect("written");
            same(n, address, &bytes);
        }
        assert!(space.on_twelve(5 * gib + 2, 100).is_none() && space.on_twelve(SPAN, 12).is_none());
        assert_eq!(gpu.complaints(), Vec::<String>::new());
        println!("{}", space.line());
    }

    #[test]
    fn mapping_costs_little_and_writing_is_fast() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).expect("the space");
        let t = std::time::Instant::now();
        space.back(1 << 30, 256 << 20).expect("backed");
        let backed = t.elapsed();
        let from = vec![7u8; 64 << 20];
        let t = std::time::Instant::now();
        // SAFETY: our own vector.
        unsafe { space.write((1 << 30) + 4096, from.as_ptr(), from.len() as u64) }.expect("written");
        let s = t.elapsed();
        println!("256 MiB backed in {backed:?}; 64 MiB written in {s:?} ({:.1} GB/s)", from.len() as f64 / s.as_secs_f64() / 1e9);
    }

    /// Ordinary memory behind a window, between two pieces of the card's: both sides see each other's bytes, and the processor reads it at its
    /// own speed.
    #[test]
    fn ordinary_memory_lies_behind_a_window_too() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).expect("the space");
        let size = 32u64 << 20;
        let own = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_CUSTOM,
            CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
            MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
            ..Default::default()
        };
        let heaps = [space.heap(size).expect("card"), space.heap_of(size, own, D3D12_HEAP_FLAG_NONE).expect("ordinary"), space.heap(size).expect("card")];
        let cpus = heaps.each_ref().map(|h| h.cpu);
        println!("the processor's addresses: {:x?}", cpus);
        let at = 5 * STEP;
        let mut b = space.lock();
        let tiles = (size / GRANULE) as u32;
        let first = b.heaps.len() as u32;
        b.heaps.extend(heaps.into_iter().map(Tiles::whole));
        let runs: Vec<Run> = (0..3).map(|n| Run { window: at / STEP, earlier: 0, to: n * tiles, heap: first + n, from: 0, tiles }).collect();
        space.map(&mut b, runs).expect("mapped");
        drop(b);
        let window = space.window(at / STEP).expect("a window").resource.clone();
        // What the processor writes at the seams the card reads through the window, and back.
        for n in 0..3u64 {
            let bytes = bytes_of(n as usize + 3, 4096);
            let to = (cpus[n as usize] + size as usize - 4096) as *mut u8;
            // SAFETY: the end of a mapped heap.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, 4096) };
            assert!(gpu.read_buffer(&window, (n + 1) * size - 4096, 4096) == bytes, "piece {n}");
            let turned: Vec<u8> = bytes.iter().map(|b| !b).collect();
            gpu.write_buffer(&window, (n + 1) * size - 4096, &turned);
            // SAFETY: as above.
            assert!(unsafe { std::slice::from_raw_parts(to, 4096) } == turned, "piece {n} back");
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
        for (n, name) in ["the card's memory", "ordinary memory"].into_iter().enumerate() {
            let began = std::time::Instant::now();
            let mut sum = 0u64;
            for i in 0..4096usize {
                // SAFETY: inside the heap.
                sum += u64::from(unsafe { ((cpus[n] + i * 64) as *const u32).read_volatile() });
            }
            let read = began.elapsed().as_nanos() / 4096;
            let mut to = vec![0u8; 1 << 18];
            let began = std::time::Instant::now();
            // SAFETY: as above.
            unsafe { std::ptr::copy_nonoverlapping(cpus[n] as *const u8, to.as_mut_ptr(), to.len()) };
            println!("{name}: {read} ns a read, 256 KiB copied out of it in {} us ({})", began.elapsed().as_micros(), sum & 1);
        }
    }

    #[test]
    fn the_titles_own_memory_is_seen_from_both_sides() {
        let Some(gpu) = Gpu::get() else { return };
        // A piece as the title's heaps are made of, and memory from somewhere else: a reservation with two committed runs in it.
        pieces::open_with(&gpu.device).expect("a device that opens memory");
        let piece = pieces::new(20 << 20, 0).expect("a piece") as u64;
        let runs = 0x11_0000_0000u64;
        // SAFETY: memory of our own at a low address, as the title's is.
        unsafe {
            assert!(!VirtualAlloc(Some(runs as *const _), 64 << 20, MEM_RESERVE, PAGE_READWRITE).is_null(), "the test's addresses are taken");
            for (from, len) in [(0u64, 20usize << 20), (24 << 20, 1 << 20)] {
                assert!(!VirtualAlloc(Some((runs + from) as *const _), len, MEM_COMMIT, PAGE_READWRITE | PAGE_WRITECOMBINE).is_null());
            }
        }
        for (n, at) in [piece, runs].into_iter().enumerate() {
            let space = Space::new(&gpu.device).expect("the space");
            let a = at + (3 << 20) + 100;
            let show = |address, len| space.show(address, len, Wants::Always("a test"));
            assert!(!space.is_shown(a) && show(a, 200_000).expect("shown") && space.backed(a, 200_000) && show(a + 8, 100).expect("shown"));
            assert_eq!(space.backed_view(a, 16), None);
            // (A piece is opened as a whole, and of the other no more than the granules the bytes lie in. Shown are those, and no others.)
            let (more, end) = (space.is_shown(at + (4 << 20)), if n == 0 { 20 << 20 } else { (3 << 20) + 4 * GRANULE });
            assert_eq!((more, space.room(a), space.counts.by_address.load(Relaxed)), (false, at + end - a, n as u64));
            let bytes = bytes_of(n + 9, 200_000);
            // SAFETY: inside the committed run.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), a as *mut u8, bytes.len()) };
            let (buffer, place) = space.place(a).expect("a buffer");
            assert!(gpu.read_buffer(buffer, place, 200_000) == bytes, "the card read something else");
            let turned: Vec<u8> = bytes.iter().map(|b| !b).collect();
            gpu.write_buffer(buffer, place, &turned);
            // SAFETY: as above.
            assert!(unsafe { std::slice::from_raw_parts(a as *const u8, 200_000) } == turned, "the processor read something else");
            assert_eq!((space.pointer(a), space.va(a + 4) - space.va(a)), (Some(a as *mut u8), 4));
            for more in [0, 4, 8] {
                let far = a + 2 * GRANULE + more;
                let (buffer, place, room) = space.on_twelve(far, 4000).expect("a place for three floats");
                assert_eq!((place % 12, room), (0, space.room(far)));
                let from = (far - a) as usize;
                assert!(gpu.read_buffer(buffer, place, 4000) == turned[from..][..4000], "{more} bytes further on it is something else");
            }
            // Bytes over the end of what is shown: more is opened, if there is more. Behind the memory: nothing.
            let over = at + (3 << 20) + 4 * GRANULE - 1000;
            assert!(show(over, 5000).expect("shown") && space.backed(over, 5000) && space.backed(a, 200_000));
            assert!(show(at + (20 << 20) - 8, 100).is_err());
            assert_eq!(space.counts.shows.load(Relaxed), 1 + n as u64);
            // What has memory of the card keeps it.
            let card = 70u64 << 30;
            space.hold(card, 100).expect("held");
            assert_eq!(show(card, 100), Ok(false));
            assert_eq!(gpu.complaints(), Vec::<String>::new());
            println!("{}", space.line());
        }
        let space = Space::new(&gpu.device).expect("the space");
        let show = |address, len| space.show(address, len, Wants::Always("a test"));
        assert!(show(runs + (20 << 20) - 8, 100).is_err() && show(runs + (30 << 20), 4).is_err());
        assert!(show(runs + (24 << 20) + 64, 4096).expect("shown"));
        let shown_at = runs + (24 << 20) + 64;
        assert_eq!(space.known_bytes(shown_at, 4096), Some((space.va(shown_at), 0)));
        assert_eq!(space.known_bytes(shown_at, 4096 + GRANULE), None);
        // A buffer with memory of the card in a piece, before the piece is opened: that comes to its place when the buffer has gone.
        let held = piece + 5 * GRANULE;
        space.hold(held, 100).expect("held");
        assert!(show(piece, 100).expect("shown") && !space.is_shown(held) && show(held, 8) == Ok(false));
        space.let_go(held, 100);
        (0..FRAMES + 1).for_each(|_| space.frame());
        assert!(!space.is_shown(held) && show(held, 8) == Ok(true) && space.is_shown(held));
        assert_eq!(space.counts.shows.load(Relaxed), 2, "a piece is opened once");
        drop(space);
        // SAFETY: our own allocation, no longer used.
        unsafe { VirtualFree(runs as *mut _, 0, MEM_RELEASE) }.expect("freed");
    }

    /// The engine writes a buffer's views before it says that it made it, so the title's memory can be shown where a buffer of the card's alone is
    /// about to lie. (It was shown for good, and 16 MiB around it: then the engine's largest buffers lay behind the bus, one after the other.)
    #[test]
    fn a_buffer_gets_the_cards_memory_where_nobody_needs_the_titles() {
        let Some(gpu) = Gpu::get() else { return };
        pieces::open_with(&gpu.device).expect("a device that opens memory");
        let piece = pieces::new(16 << 20, 0).expect("a piece") as u64;
        let space = Space::new(&gpu.device).expect("the space");
        let at = |granule: u64| piece + granule * GRANULE;
        // The title's processor writes a granule.
        let fill = |granule: u64, seed: usize| {
            let bytes = bytes_of(seed, GRANULE as u32);
            // SAFETY: inside the piece.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at(granule) as *mut u8, bytes.len()) };
            bytes
        };
        let card_reads = |address: u64, len: u64| {
            let (buffer, place) = space.place(address).expect("a place");
            gpu.read_buffer(buffer, place, len)
        };
        // A view of bytes nobody has said anything about: their granules are the title's memory, no others, and nobody insists.
        let (first, second) = (fill(2, 5), fill(3, 6));
        assert_eq!(space.show(at(2) + 100, GRANULE, Wants::Perhaps), Ok(true));
        assert_eq!([1, 2, 3, 4].map(|g| (space.is_shown(at(g)), space.may_go(at(g)))), [(false, false), (true, true), (true, true), (false, false)]);
        let (before, va) = (space.place(at(2)).map(|(buffer, place)| (buffer.clone(), place)).expect("a place"), space.va(at(2) + 100));
        // The buffer is announced. It has the card's memory now, somewhere else, with all that lay in those granules.
        assert_eq!(space.hold(at(2) + 100, 2 * GRANULE), Ok(true));
        assert!((2..=4).all(|g| !space.is_shown(at(g)) && !space.may_go(at(g))) && space.backed(at(2) + 100, 2 * GRANULE));
        assert_ne!(space.va(at(2) + 100), va);
        assert!(card_reads(at(2), GRANULE) == first && card_reads(at(3), GRANULE) == second);
        // (A list on its way reads on where it was told to.)
        assert!(gpu.read_buffer(&before.0, before.1, GRANULE) == first);
        assert_eq!((space.hold(at(3) + 8, 16), space.show(at(3), 8, Wants::Always("a test"))), (Ok(false), Ok(false)), "from now on it stays there");

        // Where a buffer lies that both use, one of the card's that reaches into the same 64 KiB is the title's memory too, and all of it.
        assert_eq!(space.show(at(9) + 40, 64, Wants::Buffer), Ok(true));
        assert_eq!((space.may_go(at(9)), space.hold(at(8) + 8, 2 * GRANULE)), (false, Ok(false)));
        assert!((8..=10).all(|g| space.is_shown(at(g))) && space.backed(at(8) + 8, 2 * GRANULE));
        let bytes = fill(10, 7);
        assert!(card_reads(at(8) + 8, 2 * GRANULE)[2 * GRANULE as usize - 8..] == bytes[..8], "both see it at once");
        // The one both use goes. The other has no other memory for that, nor has one that comes beside it; the next that comes alone has the card's.
        space.no_longer(at(9) + 40, 64);
        // A GPU-only owner still needs the same mapping and data long after the CPU owner's retirement.
        let held_va = space.va(at(9));
        (0..601).for_each(|_| space.frame());
        assert_eq!(space.va(at(9)), held_va);
        assert!(card_reads(at(10), 8) == bytes[..8]);
        assert_eq!((space.may_go(at(9)), space.hold(at(9) + 4096, 64), space.is_shown(at(9))), (true, Ok(false), true));
        space.let_go(at(8) + 8, 2 * GRANULE);
        space.let_go(at(9) + 4096, 64);
        assert_eq!(space.hold(at(9) + 4096, 64), Ok(true));
        assert_eq!([8, 9, 10].map(|g| space.is_shown(at(g))), [true, false, true]);
        // A copy goes as far as one kind of memory does.
        assert_eq!([(7, 10), (8, 0), (9, 0), (10, 5)].map(|(g, off)| space.run(at(g) + off, 3 * GRANULE)), [GRANULE - 10, GRANULE, GRANULE, GRANULE - 5]);
        assert_eq!(space.run(at(8) + 5, 8), 8);

        // Two that both use in one granule: until the second has gone too. And what is for good is for good.
        (0..2).for_each(|n| assert_eq!(space.show(at(20) + n * 256, 64, Wants::Buffer), Ok(true)));
        space.no_longer(at(20), 64);
        assert!(!space.may_go(at(20)));
        space.no_longer(at(20) + 256, 64);
        assert!(space.may_go(at(20)));
        // (What an address alone names stays beside others ...)
        assert_eq!(space.show(at(20), 8, Wants::Always("a test")), Ok(true));
        space.no_longer(at(20), 8);
        assert_eq!((space.may_go(at(20)), space.hold(at(20) + 64, 8), space.is_shown(at(20))), (true, Ok(false), true));
        // (... but not under a buffer of the card's that lies over all of it, in every granule.)
        let named = fill(31, 9);
        assert_eq!(space.show(at(30) + 512, 3 * GRANULE, Wants::Always("a test")), Ok(true));
        assert_eq!(space.show(at(30) + 256, 64, Wants::Always("a test")), Ok(true));
        assert_eq!(space.hold(at(30) + 256, 3 * GRANULE + 256), Ok(true));
        assert!((30..=33).all(|g| !space.is_shown(at(g))) && card_reads(at(31), GRANULE) == named);
        assert_eq!(space.show(at(30) + 512, 8, Wants::Always("a test")), Ok(false));
        assert_eq!((space.show(at(40), 2 * GRANULE, Wants::Always("a test")), space.hold(at(40), GRANULE + 8)), (Ok(true), Ok(false)), "more was named");
        let c = &space.counts;
        assert_eq!([&c.instead, &c.with_others, &c.shows].map(|n| n.load(Relaxed)), [3 + 4, 3 + 1, 1], "{}", space.line());
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// Others are at work in the title's memory while it is opened for the card. (By its address it would lose some of what they write to the
    /// first bytes of its pages just then: a hundred and more of these counts for each block.)
    #[test]
    fn nothing_written_meanwhile_is_lost() {
        use std::sync::atomic::Ordering::AcqRel;
        let Some(gpu) = Gpu::get() else { return };
        const BYTES: usize = 16 << 20;
        const PAGES: usize = BYTES / 4096;
        let space = Space::new(&gpu.device).expect("the space");
        pieces::open_with(&gpu.device).expect("a device that opens memory");
        for block in 0..6 {
            let at = pieces::new(BYTES, 0).expect("a piece");
            // SAFETY: the first word of each page of the piece, which only counts here.
            let counter = |n: usize| unsafe { &*((at + n % PAGES * 4096) as *const AtomicU64) };
            let stop = AtomicBool::new(false);
            let counted: u64 = std::thread::scope(|s| {
                let threads: Vec<_> = (0..12)
                    .map(|n| {
                        let (stop, counter) = (&stop, &counter);
                        s.spawn(move || {
                            let mut mine = 0;
                            while !stop.load(Relaxed) {
                                (mine..mine + 64).for_each(|m| _ = counter(n * 337 + m).fetch_add(1, AcqRel));
                                mine += 64;
                            }
                            mine as u64
                        })
                    })
                    .collect();
                std::thread::sleep(std::time::Duration::from_millis(3));
                assert_eq!(space.show(at as u64 + 100, 8, Wants::Always("a test")), Ok(true));
                std::thread::sleep(std::time::Duration::from_millis(3));
                stop.store(true, Relaxed);
                threads.into_iter().map(|t| t.join().unwrap()).sum()
            });
            let arrived: u64 = (0..PAGES).map(|n| counter(n).load(Relaxed)).sum();
            assert_eq!(counted, arrived, "block {block}: {} of {counted} counts are lost", counted - arrived);
        }
        assert_eq!(space.counts.by_address.load(Relaxed), 0);
    }

    /// What the card was shown goes with the program. (Windows keeps a section for good when a heap was opened by its handle, whatever is closed: the
    /// PC then had less memory after each start of the game, until its own next one.)
    #[test]
    fn nothing_stays_behind_when_the_program_ends() {
        const ENDS: &str = "TEQUILA_TEST_ENDS";
        const BYTES: usize = 128 << 20;
        let Some(gpu) = Gpu::get() else { return };
        if std::env::var_os(ENDS).is_some() {
            pieces::open_with(&gpu.device).expect("a device that opens memory");
            let space = Space::new(&gpu.device).expect("the space");
            let at = pieces::new(BYTES, 0).expect("a piece") as u64;
            assert_eq!((space.show(at, 100, Wants::Always("a test")), space.room(at)), (Ok(true), BYTES as u64));
            // As the game does, with everything open.
            std::process::exit(7);
        }
        // How much memory Windows has promised to everybody.
        let promised = || {
            let mut all = PERFORMANCE_INFORMATION { cb: size_of::<PERFORMANCE_INFORMATION>() as u32, ..Default::default() };
            // SAFETY: a plain query into our own structure.
            unsafe { K32GetPerformanceInfo(&mut all, all.cb) }.expect("Windows' figures");
            all.CommitTotal * all.PageSize
        };
        let before = promised();
        let of_this = ["--exact", "render::space::tests::nothing_stays_behind_when_the_program_ends", "--test-threads=1"];
        let ended = std::process::Command::new(std::env::current_exe().unwrap()).args(of_this).env(ENDS, "1").output().unwrap();
        assert_eq!(ended.status.code(), Some(7), "{}", String::from_utf8_lossy(&ended.stdout));
        // (Others come and go meanwhile, but nobody with so much; and Windows takes a moment.)
        let left = || promised().saturating_sub(before) >> 20;
        let gone = (0..30).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            left() < BYTES >> 21
        });
        assert!(gone, "{} MiB of {} stayed behind", left(), BYTES >> 20);
    }

    #[test]
    fn copied_ranges_match_the_tree_across_words_steps_and_reuse() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).unwrap();
        let base = 4 * STEP - 2 * 64 * GRANULE;
        let check = || {
            let copied = space.lock().copied.clone();
            for i in 0..193 {
                for len in [0, 1, 2, GRANULE, 17 * GRANULE, 64 * GRANULE, 129 * GRANULE] {
                    let at = base + (i + 1) * GRANULE - 1;
                    let expected = Space::touched(at, len).any(|(g, _)| copied.contains(&g));
                    assert_eq!(space.any_copied(at, len), expected, "{i}, {len}");
                }
            }
        };
        for i in [0, 63, 64, 127, 128, 191] {
            let at = base + i * GRANULE;
            space.hold_for_copy(at, 1).unwrap().unwrap();
            space.let_go(at, 1);
        }
        check();
        if space.opt {
            let _held = space.lock();
            assert!(space.any_copied(base, 64 * GRANULE));
            assert!(!space.any_copied(base + GRANULE, 62 * GRANULE));
        }
        space.hold(base + 63 * GRANULE, 2 * GRANULE).unwrap();
        check();
        for _ in 0..FRAMES {
            space.frame();
        }
        // Keep the global count nonzero so a stale bit in another word is observable.
        space.hold_for_copy(base + GRANULE, 1).unwrap().unwrap();
        check();
        assert!(!space.any_copied(0, 1) && !space.any_copied(SPAN - 1, 2));
    }

    #[test]
    #[ignore = "CPU recording contention, run with optimizations and --nocapture"]
    fn recording_lookup_throughput() {
        use std::hint::black_box;
        use std::sync::Barrier;
        const THREADS: usize = 4;
        const LOOKUPS: usize = 100_000;
        let gpu = Gpu::get().expect("device for setup");
        let mut space = Space::new(&gpu.device).unwrap();
        space.opt = true; // Populate the bitmap even when invoked with the rollback set.
        let base = 4 * STEP;
        space.back(base, 256 * GRANULE).unwrap();
        for g in (0..256).step_by(32) {
            space.hold_for_copy(base + g * GRANULE, 16).unwrap().unwrap();
        }
        space.mapper.settle();
        let mut times = [Vec::new(), Vec::new()];
        let mut expected = None;
        for opt in [false, true, true, false].repeat(3) {
            space.opt = opt;
            let space = &space;
            let start = &Barrier::new(THREADS + 1);
            let (elapsed, hits) = std::thread::scope(|scope| {
                let jobs: Vec<_> = (0..THREADS).map(|t| scope.spawn(move || {
                    start.wait();
                    let mut hits = 0;
                    for i in 0..LOOKUPS {
                        let at = black_box(base + ((i * 73 + t) % 256) as u64 * GRANULE);
                        let len = black_box((1 + i % 8) as u64 * GRANULE);
                        if space.backed(at, len) && space.any_copied(at, len) {
                            hits += 1;
                        }
                    }
                    hits
                })).collect();
                let began = Instant::now();
                start.wait();
                let hits = jobs.into_iter().map(|j| j.join().unwrap()).sum::<usize>();
                (began.elapsed(), hits)
            });
            assert_eq!(*expected.get_or_insert(hits), hits);
            times[usize::from(opt)].push(elapsed.as_nanos() as f64 / (LOOKUPS * THREADS) as f64);
        }
        for (opt, mut samples) in times.into_iter().enumerate() {
            samples.sort_by(f64::total_cmp);
            eprintln!("opt={opt} {THREADS} readers, {LOOKUPS} lookups each, ns/lookup {samples:.2?}, hits={expected:?}");
        }

        // Repeat valid mappings of one tile from each heap. Measure the producer
        // through publication, draining the mapping queue outside the timer.
        let runs: Vec<_> = {
            let b = space.lock();
            (0..256).step_by(16).map(|to| {
                let (heap, from) = b.places[&(base / GRANULE + to)];
                Run { window: base / STEP, earlier: 0, to: to as u32, heap, from, tiles: 1 }
            }).collect()
        };
        let mut times = [Vec::new(), Vec::new()];
        for opt in [false, true, true, false].repeat(3) {
            space.opt = opt;
            let mut b = space.lock();
            let began = Instant::now();
            for _ in 0..512 {
                space.map(&mut b, runs.clone()).unwrap();
            }
            times[usize::from(opt)].push(began.elapsed().as_nanos() as f64 / 512.0);
            drop(b);
            space.mapper.settle();
        }
        for (opt, mut samples) in times.into_iter().enumerate() {
            samples.sort_by(f64::total_cmp);
            eprintln!("opt={opt} 16 groups, ns/request {samples:.2?}");
        }
    }

    #[test]
    fn a_copy_for_now_leaves_streamed_memory_alone() {
        use windows::Win32::System::Memory::{MEM_COMMIT, MEM_DECOMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).expect("the space");
        // SAFETY: a plain allocation.
        let at = unsafe { VirtualAlloc(None, 4 * GRANULE as usize, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as u64;
        assert_ne!(at, 0);
        let bytes = bytes_of(3, 4 * GRANULE as u32);
        // SAFETY: all of the allocation.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
        let card_reads = |address: u64, len: u64| {
            let (buffer, place) = space.place(address).expect("a place");
            gpu.read_buffer(buffer, place, len)
        };
        let input = at + 2 * GRANULE + 0xa2f0;
        assert_eq!(space.copy_for_now(input, 7220), Ok(true));
        assert!(space.backed(input, 7220) && space.any_copied(input, 7220) && !space.is_shown(input));
        assert!(card_reads(input, 7220) == bytes[(input - at) as usize..][..7220]);
        // Second unannounced range in the same 64 KiB granule must still be copied (not left as stale/uninitialized tile bytes).
        let sibling = at + 2 * GRANULE + 0x5000;
        assert!(space.backed(sibling, 512) && space.any_copied(sibling, 512));
        assert_eq!(space.copy_for_now(sibling, 512), Ok(true));
        assert_eq!(card_reads(sibling, 512), bytes[(sibling - at) as usize..][..512]);
        // Modifying the source bytes before FRAMES elapses must be picked up when copy_for_now runs again.
        let mut updated = vec![0x5au8; 512];
        updated[0] = 0xa5;
        // SAFETY: inside our own allocation.
        unsafe { std::ptr::copy_nonoverlapping(updated.as_ptr(), sibling as *mut u8, updated.len()) };
        assert_eq!(space.copy_for_now(sibling, 512), Ok(true));
        assert_eq!(card_reads(sibling, 512), updated);
        // After FRAMES frames retire the tile, copied tracking clears as well.
        for _ in 0..FRAMES {
            space.frame();
        }
        assert!(!space.any_copied(input, 7220) && !space.backed(input, 7220));
        // A range whose granule is shown in place returns Ok(false) without overwriting the title's live memory.
        let live = at + 3 * GRANULE;
        space.show(live, 256, Wants::Buffer).expect("shown");
        assert!(space.any_shown(live, 512));
        assert_eq!(space.copy_for_now(live, 512), Ok(false));
        space.no_longer(live, 256);
        let (first, second, len) = (at + GRANULE + 64, at + GRANULE + 0xdc00, 19376);
        // A real buffer holding a copied granule clears its copied bit.
        assert_eq!(space.copy_for_now(first, 256), Ok(true));
        assert!(space.any_copied(first, 256));
        assert_eq!((space.hold(first, 256), space.hold(second, len)), (Ok(false), Ok(false)));
        assert!(!space.any_copied(first, 256));
        // SAFETY: inside the allocation.
        unsafe { space.write(second, second as *const u8, len) }.expect("written");
        assert!(space.backed(second, len) && card_reads(second, len) == bytes[(second - at) as usize..][..len as usize]);
        // Only the explicit show(live, ...) check above incremented by_address.
        assert_eq!([&space.counts.by_address, &space.counts.with_others, &space.counts.in_two].map(|n| n.load(Relaxed)), [1, 0, 0]);
        // SAFETY: a page of our own allocation that nobody uses any more.
        unsafe { VirtualFree((at + 2 * GRANULE) as *mut _, GRANULE as usize, MEM_DECOMMIT) }.expect("the page goes back");
        assert!(space.copy_for_now(input, 7220).is_err());
        assert_eq!(gpu.complaints(), Vec::<String>::new());
        drop(space);
        // SAFETY: our own allocation, no longer held by any OpenExistingHeapFromAddress heap.
        unsafe { VirtualFree(at as *mut _, 0, MEM_RELEASE) }.expect("freed");
    }

    #[test]
    fn short_ranges_join_and_split_without_moving_live_addresses() {
        let mut s = Second::new(0, 5);
        assert_eq!(s.name(9, 1), Some(0));
        assert_eq!(s.name(20, 1), Some(1));
        assert_eq!(s.name(30, 1), Some(2));
        assert_eq!(s.name(40, 2), Some(3));
        assert_eq!(s.free.take(1), None);
        assert_eq!(s.forget(30), 1);
        assert_eq!(s.forget(20), 1);
        assert_eq!(s.free.take(3), None);
        assert_eq!(s.free.take(2), Some(1));
        assert_eq!(s.forget(41), 2);
        assert_eq!(s.free.take(1), Some(3));
        assert_eq!(s.free.take(1), Some(4));
        assert_eq!(s.free.take(1), None);
        assert_eq!(s.of[&(9, 1)], 0);
    }

    #[test]
    fn short_ranges_fit_kept_copies_after_the_tail_runs_out() {
        let mut s = Second::new(0, 65);
        assert_eq!(s.permanent(1), Some(0));
        for g in 0..64 {
            assert!(s.name(g, 1).is_some());
        }
        for g in 0..64 {
            assert_eq!(s.forget(g), 1);
        }
        assert_eq!(s.permanent(64), Some(1));
        assert_eq!(s.free.take(1), None);
    }

    #[test]
    fn short_ranges_recover_all_space_after_repeated_passes() {
        let mut s = Second::new(0, 16);
        for _ in 0..256 {
            assert_eq!(s.name(10, 4), Some(0));
            assert_eq!(s.name(12, 1), Some(4));
            assert_eq!(s.name(20, 8), Some(5));
            assert_eq!(s.forget(12), 5);
            assert_eq!(s.forget(12), 0);
            assert!(!s.at.contains_key(&10));
            assert_eq!(s.free.take(6), None);
            assert_eq!(s.forget(22), 8);
            assert!(s.at.is_empty() && s.of.is_empty());
            assert_eq!(s.name(50, 16), Some(0));
            assert_eq!(s.free.take(1), None);
            assert_eq!(s.forget(50), 16);
        }
    }

    #[test]
    fn short_ranges_choose_the_smallest_fit_and_return_a_failed_reservation() {
        let mut s = Second::new(0, 10);
        assert_eq!(s.name(1, 4), Some(0));
        assert_eq!(s.name(5, 1), Some(4));
        assert_eq!(s.name(6, 2), Some(5));
        assert_eq!(s.name(8, 1), Some(7));
        assert_eq!(s.forget(1), 4);
        assert_eq!(s.forget(6), 2);
        let at = s.permanent(2).unwrap();
        assert_eq!(at, 5);
        assert_eq!(s.forget(5), 1);
        assert_eq!(s.forget(8), 1);
        assert_eq!(s.permanent(6), None);
        s.free.give(at, 2);
        assert_eq!(s.permanent(10), Some(0));
        assert_eq!(s.permanent(1), None);
    }

    #[test]
    fn short_ranges_reject_oversized_requests_without_losing_room() {
        let mut s = Second::new(0, 16);
        assert_eq!(s.permanent(1), Some(0));
        assert_eq!(s.free.take(u32::MAX), None);
        assert_eq!(s.permanent(u64::MAX), None);
        assert_eq!(Second::new(0, 0).permanent(1), None);
        assert_eq!(s.free.take(0), None);
        assert_eq!(s.free.take(15), Some(1));
    }

    #[test]
    fn split_window_runs_splits_at_step_boundary() {
        let base = 0x20f0_0000_00u64; // inside window 0x41, near 0x2100_0000_00 (window 0x42)
        let boundary = (base / STEP + 1) * STEP;
        let start = boundary - 2 * GRANULE;

        let single = split_window_runs(start, 0, 2, 7);
        assert_eq!(single.len(), 1);
        assert_eq!((single[0].window, single[0].to, single[0].from, single[0].tiles, single[0].heap), (start / STEP, (PER - 2) as u32, 0, 2, 7));

        let split = split_window_runs(start, 0, 5, 9);
        assert_eq!(split.len(), 2);
        assert_eq!((split[0].window, split[0].to, split[0].from, split[0].tiles, split[0].heap), (start / STEP, (PER - 2) as u32, 0, 2, 9));
        assert_eq!((split[1].window, split[1].to, split[1].from, split[1].tiles, split[1].heap), (boundary / STEP, 0, 2, 3, 9));

        let shifted = split_window_runs(start, 2, 3, 11);
        assert_eq!(shifted.len(), 1);
        assert_eq!((shifted[0].window, shifted[0].to, shifted[0].from, shifted[0].tiles, shifted[0].heap), (boundary / STEP, 0, 0, 3, 11));
    }

    #[test]
    fn tile_pool_packs_partially_used_heaps_before_empty_stock_heaps() {
        let per = (HEAP / GRANULE) as usize;
        let mut pool: TilePool = TilePool::default();
        pool.deal_heap(0);
        pool.deal_heap(1);
        pool.deal_heap(2);
        // Drain heap 2 down to 1 free tile and heap 1 down to 15 free tiles; leave heap 0 untouched (full empty stock).
        pool.drop_heap(2);
        assert!(pool.insert((2, 7)));
        pool.drop_heap(1);
        for t in 1..16 {
            assert!(pool.insert((1, t)));
        }
        assert_eq!(pool.len(), per + 15 + 1);
        // Fullest-fit fills heap 2's single hole before touching heap 1 (sparse) or heap 0 (empty stock).
        assert_eq!(pool.pop_fullest(), Some((2, 7)));
        // Next allocations fill heap 1 completely while heap 0 stays completely empty.
        for expected in 1..16 {
            assert_eq!(pool.pop_fullest(), Some((1, expected)));
        }
        assert_eq!(pool.len(), per);
        pool.drop_heap(0);
        assert!(pool.is_empty());
    }

    #[test]
    fn tile_pool_supports_32_tile_2mib_heaps() {
        let mut pool = TilePool::<32>::default();
        pool.deal_heap(0);
        pool.deal_heap(1);
        assert_eq!(pool.len(), 64);
        // Leave only tile 31 (MSB) free in heap 1 so fullest-fit picks bit 31 first without overflow.
        pool.drop_heap(1);
        assert!(pool.insert((1, 31)));
        assert_eq!(pool.pop_fullest(), Some((1, 31)));
        for expected in 0..32 {
            assert_eq!(pool.pop_fullest(), Some((0, expected)));
        }
        assert!(pool.is_empty());
    }
}
