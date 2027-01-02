//! The textures of the game's files, from their bytes to the slots that show them (`docs/PC_RENDER.md`, "The files' textures").
//!
//! The engine decides by itself which levels of a texture it wants, asks the storage queue for their bytes and writes the views. Where it kept
//! the address of the levels' memory it has a **handle** now ([`super::handles`]: the functions in which it took, grew and gave back that memory
//! are replaced for good). Here are the books of those handles ([`Files`]): which levels a texture has, which are on their way, which slots
//! show it.
//!
//! The levels a handle is to have next are a [`Change`]. The bytes of its reads land in buffers of ours; the thread that brings the last of one
//! lays the levels in it out in rows. When all are there, a texture for just these levels is filled by the card's copying queue: with the rows,
//! and with the levels the older one has already. Then the handle's slots are written anew, and the older texture goes when no list reads it.
//! So the picture never waits for a texture, and what it shows is always whole. Only work that would read one that is on its way, and may be done
//! only once, waits for it ([`Files::wait`]).
//!
//! A texture nobody shows any more stays on the card as long as there is room ([`Store`]): when the engine wants it again, nothing is read.
//!
//! The few textures the title fills itself lie in memory of its own, at an address. Their handles are ours alone ([`Files::plain`]); every time the
//! title says that it wrote one, what lies there becomes a new texture, which takes the place of the one before ([`Plain`]).

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, RwLock, Weak};
use std::time::{Duration, Instant};

use larp_formats::texture::Layout;
use windows::Win32::Graphics::Direct3D12::{ID3D12Device, ID3D12Resource};
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Threading::GetCurrentProcess;

use super::fast::Map;
use super::files_card::{Card, Done, Job, Made, Tex, Upload, Worker};
use super::files_tiles::{self as tiles, Key, Read, Rows};
use super::handles::{self, Content, CpuImage, HANDLE, Kind, Loaded, Range};
use super::limit::{self, Pressure};

/// Whether the engine has a handle where it had an address.
pub(crate) use super::handles::is_handle;

#[path = "../journal/taps/files.rs"]
pub(crate) mod tap;

/// Single rollback for streaming changes, independent of the existing per-feature switches.
pub(super) fn stream_opt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_STREAM_OPT"))
}

/// Rollback for the work taken out of the locks that frames, storage and upload threads share.
pub(super) fn files_opt2() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_FILES_OPT2"))
}

/// Rollback for read coverage, mip scheduling and title-owned texture work.
fn files_opt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_FILES_OPT"))
}

pub(super) fn dma_files_v2() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_DMA_FILES_V2"))
}

/// Frames after which no list reads a slot any more that belonged to a handle the engine gave up.
const FRAMES: u64 = 6;
/// Of the card's memory, what textures nobody shows leave to everybody else.
const RESERVE: u64 = 1 << 30;
/// Maximum reserve left for driver, RT, FG and desktop when trimming unused textures.
const KEPT_RESERVE_MAX: u64 = 2 << 30;
/// Default caps on unused textures kept for reuse (`LARP_KEPT_MIPS_MB` overrides).
const KEPT_CAP_SMALL: u64 = 384 << 20;
const KEPT_CAP_GUARDED: u64 = 256 << 20;
const KEPT_CAP_TRIM: u64 = 320 << 20;
const KEPT_CAP_MIDDLE: u64 = 768 << 20;
const KEPT_CAP_LARGE: u64 = 1536 << 20;
/// With `LARP_PC_KEPT_ROOMY=1`: what a card that gives [`KEPT_ROOMY_FROM`] or more keeps while it has room ([`Recycle::limit`]).
const KEPT_CAP_ROOMY: u64 = 2560 << 20;
const KEPT_ROOMY_FROM: u64 = 10 << 30;

/// `LARP_PC_KEPT_ROOMY=1`: a card that gives 10 GiB or more keeps up to 2,560 MiB of the textures nobody shows, while it has room. Nobody gets it
/// unasked: it is an experiment for cards with memory to spare.
fn kept_roomy() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_PC_KEPT_ROOMY").is_ok_and(|v| ["1", "on", "true", "yes"].iter().any(|on| v.trim().eq_ignore_ascii_case(on))))
}
/// The same if Windows does not say how much there is: bytes of such textures.
const UNTOLD: u64 = 1 << 30;
/// So much of the card's memory stays free beside the textures nobody shows, before more of them are kept than [`KEPT_CAP_TRIM`].
const KEPT_FREE: u64 = 2560 << 20;

/// `LARP_PC_KEPT_BY_ROOM=0`: as before, a fixed cap by the card's size, and [`KEPT_CAP_TRIM`] at once where less than [`KEPT_FREE`] is free.
fn kept_by_room() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_KEPT_BY_ROOM"))
}

/// What may be kept on a card that gives `room`, of which `used` is in use and `kept` of that by textures nobody shows, so that
/// [`KEPT_FREE`] stays free: [`KEPT_CAP_TRIM`] at the least, [`KEPT_CAP_LARGE`] at the most.
///
/// The fixed caps took a card's size for its room. A card of 16 GB that gives 14.2 GiB kept 768 MiB with 2.9 GiB free and let go of
/// 152,741 textures in 208 s of one street driven up and down four times, to read 10.8 GiB of them again; with 1,536 MiB kept it
/// let go of 76,173 and read 6.1 GiB. And it went by what is free with the kept ones counted: where they themselves took the card
/// under [`KEPT_FREE`], all but [`KEPT_CAP_TRIM`] went at once, were kept anew, and went again. Counted without them the cap moves
/// with the room and there is nothing to go back and forth between.
fn kept_fitting(room: u64, used: u64, kept: u64) -> u64 {
    room.saturating_sub(used.saturating_sub(kept)).saturating_sub(KEPT_FREE).clamp(KEPT_CAP_TRIM, KEPT_CAP_LARGE)
}

// Nerr / beef-71 ab44cbd (GPL-3.0-or-later). The first sixteenth is typically stranded in live heaps.
fn reclaimable(all: u64, spare: u64, adaptive: bool) -> u64 {
    if adaptive { spare.saturating_sub(all / 16) } else { spare }
}

fn reserve(budget: u64, fg: bool) -> u64 {
    if limit::tuned(budget) { limit::headroom(budget, fg) } else if fg { 1536 << 20 } else { RESERVE }
}

fn kept_reserve(budget: u64, fg: bool) -> u64 {
    let floor = reserve(budget, fg);
    if limit::tuned(budget) { floor } else { (budget / 7).clamp(floor, KEPT_RESERVE_MAX) }
}

fn kept_ceiling(budget: Option<u64>, manual_mb: Option<&str>) -> u64 {
    if let Some(mb) = manual_mb.and_then(|v| v.trim().parse::<u64>().ok()) {
        return mb.saturating_mul(1 << 20);
    }
    match budget {
        Some(b) if b < (10 << 30) => KEPT_CAP_GUARDED,
        Some(b) if b < (18 << 30) => KEPT_CAP_MIDDLE,
        Some(_) => KEPT_CAP_LARGE,
        None => UNTOLD,
    }
}

fn kept_room(budget: Option<(u64, u64)>, spare: u64, kept: u64, beside: u64) -> u64 {
    budget.map_or(UNTOLD, |(budget, used)| {
        let others = used.saturating_sub(spare.saturating_add(kept));
        // DXGI's local usage excludes L0 heaps. Keep the old spill penalty only outside the 8 GiB policy.
        let penalty = if limit::tuned(budget) { 0 } else { beside };
        budget.saturating_sub(kept_reserve(budget, super::card::fg_reserve())).saturating_sub(others).saturating_sub(penalty)
    })
}

/// Conservative tier limit, also used when the worker has no pressure sample.
fn kept_most(budget: Option<(u64, u64)>, spare: u64, kept: u64, beside: u64, manual_mb: Option<&str>) -> u64 {
    kept_room(budget, spare, kept, beside).min(kept_ceiling(budget.map(|(b, _)| b), manual_mb))
}

struct Recycle {
    pressure: Pressure,
    short: bool,
    trim: bool,
}

impl Recycle {
    /// Allow the tuned 8 GiB tier to exceed the general 320 MiB trim cap only while both
    /// the upload worker and frame thread have room. Explicit caps still replace all tiers.
    fn limit(&self, budget: Option<(u64, u64)>, spare: u64, kept: u64, beside: u64, manual_mb: Option<&str>) -> u64 {
        self.limit_as(budget, spare, kept, beside, manual_mb, kept_by_room(), kept_roomy())
    }

    /// `roomy`: see [`kept_roomy`]. It asks for a card that gives [`KEPT_ROOMY_FROM`] or more, so the tuned 8 GiB tier never meets it.
    fn limit_as(&self, budget: Option<(u64, u64)>, spare: u64, kept: u64, beside: u64, manual_mb: Option<&str>, by_room: bool, roomy: bool) -> u64 {
        let automatic = manual_mb.and_then(|s| s.trim().parse::<u64>().ok()).is_none();
        // A card of 12 GB (Windows gives it 11.1 GiB) stood at 320 MiB of these with 5 GiB of itself empty, and on a fast drive through the city six of
        // ten textures the engine asked for again were read from disk again: 4.2 GiB in a minute. With up to 2,560 MiB kept eight of ten came from
        // the card at once and 1.8 GiB were read. What everybody else is left stays as it was ([`kept_room`]), as does a card that is short or
        // tight, and a cap of the player's.
        if roomy && automatic && !self.short && self.pressure != Pressure::Tight && budget.is_some_and(|(room, _)| room >= KEPT_ROOMY_FROM) {
            return kept_room(budget, spare, kept, beside).min(KEPT_CAP_ROOMY);
        }
        self.limit_by(budget, spare, kept, beside, manual_mb, by_room)
    }

    /// `by_room`: see [`kept_by_room`].
    fn limit_by(&self, budget: Option<(u64, u64)>, spare: u64, kept: u64, beside: u64, manual_mb: Option<&str>, by_room: bool) -> u64 {
        let automatic = manual_mb.and_then(|s| s.trim().parse::<u64>().ok()).is_none();
        if automatic && !self.short && self.pressure != Pressure::Tight && budget.is_some_and(|(room, _)| limit::tuned(room)) {
            return kept_room(budget, spare, kept, beside).min(KEPT_CAP_SMALL);
        }
        let most = kept_most(budget, spare, kept, beside, manual_mb);
        match budget {
            Some((room, _)) if automatic && self.trim && room <= 12 << 30 => most.min(KEPT_CAP_TRIM),
            // By the room there is ([`kept_fitting`]); the reserve of [`kept_room`] holds as before.
            Some((room, used)) if automatic && self.trim && by_room => kept_room(budget, spare, kept, beside).min(kept_fitting(room, used, kept)),
            Some((room, used)) if automatic && self.trim && room.saturating_sub(used) < KEPT_FREE => most.min(KEPT_CAP_TRIM),
            _ => most,
        }
    }
}

/// A hole in a still-live heap cannot pay for another heap, render target or ray structure. Under pressure count actual headroom,
/// retaining at most half the surplus above the reserve. The ordinary tier and any smaller user cap still win.
fn under_pressure(most: u64, budget: Option<(u64, u64)>, pressure: Pressure, enabled: bool) -> u64 {
    if enabled && pressure == Pressure::Tight && let Some((room, used)) = budget {
        most.min(room.saturating_sub(used).saturating_sub(reserve(room, super::card::fg_reserve())) / 2)
    } else {
        most
    }
}

fn kept_asked() -> Option<&'static str> {
    static ASKED: OnceLock<Option<String>> = OnceLock::new();
    ASKED.get_or_init(|| std::env::var("LARP_KEPT_MIPS_MB").ok()).as_deref()
}
/// Bytes of loaded textures that wait for a thread to lay them out. (Past it whoever brings one does it himself.)
const STAGED: usize = 256 << 20;
// Only take neighbours already in the queue. Bound the work before the first can be sent,
// and leave large images and the title's mutable memory to their own turn.
const LOAD_BATCH: usize = 8;
const LOAD_BYTES: usize = 128 << 10;
/// Memory for reads that is kept for the next ones, in blocks of two to the power of so much and more.
const BLOCKS: usize = 96 << 20;
const LEAST: u32 = 12;
const CLASSES: usize = 16;
/// How long the processor waits for a texture it wants to look into.
const LOOK: Duration = Duration::from_secs(2);
/// So often somebody looks after the textures in the title's memory ([`Files::look_over`]), at so many bytes of it at the most.
const ROUND: Duration = Duration::from_millis(250);
const ROUND_BYTES: u64 = 8 << 20;
/// Frames after which one of them that no slot shows is forgotten.
const ALONE: u64 = 600;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Tests: the card is through with a texture so long after its first bytes at the soonest (`LARP_PC_RENDER_LATE_FILES`, milliseconds).
fn late_files() -> Duration {
    static LATE: OnceLock<Duration> = OnceLock::new();
    *LATE.get_or_init(|| Duration::from_millis(std::env::var("LARP_PC_RENDER_LATE_FILES").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0)))
}

/// A texture of the files as a view shows it.
#[derive(Clone)]
pub(crate) struct FileTexture {
    /// The view's words, with the levels as the texture has them.
    pub(crate) words: [u32; 10],
    /// (Whoever shows it holds the place it lies in.)
    there: Arc<Made>,
}

impl FileTexture {
    pub(crate) fn resource(&self) -> &ID3D12Resource {
        &self.there.resource
    }
}

/// Who writes the views of the files' textures into slots. A slot has a turn, which ends when something else is written into it.
///
/// Nobody hands a slot what it is to show: he says that there is something new, and `now` answers what there is at that moment. It is asked while
/// the slot is nobody else's. So whoever is held up on his way to a slot never brings it something older than it has.
pub(crate) trait Shows: Send + Sync {
    /// The slot is still in this turn.
    fn there(&self, slot: u32, turn: u32) -> bool;
    /// There is something new for it, or what was on its way came to nothing.
    fn arrived(&self, slot: u32, turn: u32, now: &dyn Fn() -> Seen);
    /// The engine gave up what it shows some frames ago.
    fn left(&self, slot: u32, turn: u32);
    /// The title wrote what it shows. If that is still on its way (`now`), whoever reads the slot from now on waits for it.
    fn awaited(&self, slot: u32, turn: u32, now: &dyn Fn() -> bool);
}

/// What a resource object that the engine asks for with a handle in the address's place is to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    /// One of the texture behind the handle.
    Given,
    /// None: the handle is of a texture the engine streams, or of none any more.
    Nothing,
    Refused,
}

/// What there is to show of a handle just now.
pub(crate) enum Seen {
    /// This (`None`: the texture has no such view). `coming`: what the view is meant for is still on its way.
    Here { what: Option<FileTexture>, coming: bool },
    /// Nothing yet, but the card is about to have it.
    Coming,
    Nothing,
}

/// Blocks of memory reads go into, by size.
#[derive(Default)]
struct Blocks(Mutex<([Vec<usize>; CLASSES], usize)>);

/// One of them.
struct Block {
    at: usize,
    class: usize,
    blocks: Arc<Blocks>,
}

impl Blocks {
    fn layout(class: usize) -> std::alloc::Layout {
        std::alloc::Layout::from_size_align(1 << (LEAST as usize + class), 64).expect("a power of two")
    }

    fn take(self: &Arc<Self>, bytes: usize) -> Block {
        let class = (bytes.next_power_of_two().trailing_zeros().max(LEAST) - LEAST) as usize;
        let free = {
            let mut b = lock(&self.0);
            let free = b.0.get_mut(class).and_then(Vec::pop);
            b.1 -= if free.is_some() { Self::layout(class).size() } else { 0 };
            free
        };
        let at = free.unwrap_or_else(|| {
            let layout = Self::layout(class);
            // SAFETY: a layout of some size. (Noughts: nobody ever sees what somebody else left there.)
            let at = unsafe { std::alloc::alloc_zeroed(layout) };
            if at.is_null() {
                std::alloc::handle_alloc_error(layout);
            }
            at as usize
        });
        Block { at, class, blocks: self.clone() }
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        let bytes = Blocks::layout(self.class).size();
        {
            let mut b = lock(&self.blocks.0);
            if self.class < CLASSES && b.1 + bytes <= BLOCKS {
                b.0[self.class].push(self.at);
                b.1 += bytes;
                return;
            }
        }
        // SAFETY: a block of this layout nobody else has.
        unsafe { std::alloc::dealloc(self.at as *mut u8, Blocks::layout(self.class)) };
    }
}

/// Where bytes of the game's files go that somebody wants at an address.
pub(crate) enum Landing {
    /// There.
    There,
    /// Into what the bytes of a texture's levels are read into, from this one of them on.
    Texture(Arc<Buffer>, usize),
    /// Partly into that: nowhere.
    Across,
}

/// Where the bytes of one read land.
pub(crate) struct Buffer {
    block: Block,
    bytes: usize,
    handle: u64,
    /// The change they are for (`None`: for nobody).
    change: Option<u64>,
    /// Where they lie in the texture's bytes.
    offset: u64,
    landed: Mutex<Landed>,
}

#[derive(Default)]
struct Landed {
    /// What is there: from, to. No two of them touch.
    pieces: BTreeMap<usize, usize>,
    bytes: usize,
    failed: bool,
    /// How it came, for the journal alone.
    heard: Option<Box<tap::Heard>>,
}

impl Landed {
    /// Until the first gap, the union is just 0..bytes. Materialize it only if a read arrives out of order.
    fn receive(&mut self, from: usize, to: usize, fast: bool) {
        if fast && self.pieces.is_empty() {
            if from <= self.bytes {
                self.bytes = self.bytes.max(to);
                return;
            }
            if self.bytes != 0 {
                self.pieces.insert(0, self.bytes);
            }
        }
        self.add(from, to);
    }

    /// These are there as well. (Some may come twice.)
    fn add(&mut self, from: usize, to: usize) {
        let (mut all, mut before) = ((from, to), 0);
        while let Some((&a, &b)) = self.pieces.range(..=to).next_back().filter(|&(_, &end)| end >= from) {
            self.pieces.remove(&a);
            before += b - a;
            all = (all.0.min(a), all.1.max(b));
        }
        self.pieces.insert(all.0, all.1);
        self.bytes += all.1 - all.0 - before;
    }
}

/// What a texture is called in the game's files, and its first level: the same name is the same picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Name {
    path: u32,
    index: u32,
    first: u32,
}

/// A whole texture on the card.
struct Stored {
    tex: Arc<Tex>,
    key: Key,
    /// Handles that have it, or are about to. With none it is kept since then ([`Store::kept`]).
    users: u32,
    since: u64,
    bytes: u64,
}

/// Every whole texture of a name.
#[derive(Default)]
struct Store {
    named: Map<Name, Stored>,
    /// Those nobody has, the one that was let go first in front.
    kept: BTreeMap<u64, Name>,
    kept_bytes: u64,
    /// The last handle left before the copy worker allocated the texture. Recheck only these, by their unique keep number.
    pending: Vec<u64>,
    times: u64,
}

impl Store {
    fn discard(&mut self, name: Name) {
        if let Some(s) = self.named.remove(&name)
            && s.users == 0
        {
            self.kept.remove(&s.since);
            self.kept_bytes -= s.bytes;
        }
    }

    /// A failed upload can have left the handle already, but must never stay kept as a cache hit.
    fn discard_failed(&mut self, tex: &Arc<Tex>) {
        let names: Vec<_> = self.named.iter().filter(|(_, s)| Arc::ptr_eq(&s.tex, tex)).map(|(&name, _)| name).collect();
        for name in names {
            self.discard(name);
        }
    }

    fn find(&mut self, name: Name, key: &Key) -> Option<Arc<Tex>> {
        if self.named.get(&name).is_some_and(|s| s.tex.upload_failed()) {
            self.discard(name);
            return None;
        }
        let s = self.named.get_mut(&name).filter(|s| s.key == *key)?;
        if s.users == 0 {
            self.kept.remove(&s.since);
            self.kept_bytes -= s.bytes;
        }
        s.users += 1;
        Some(s.tex.clone())
    }

    /// A new one has this name from now on, and one that has it. `false`: another in use has the name already.
    fn enter(&mut self, name: Name, key: Key, tex: &Arc<Tex>) -> bool {
        if tex.upload_failed() {
            return false;
        }
        if let Some(s) = self.named.get(&name) {
            if s.users > 0 && !s.tex.upload_failed() {
                return false;
            }
            self.discard(name);
        }
        self.named.insert(name, Stored { tex: tex.clone(), key, users: 1, since: 0, bytes: 0 });
        true
    }

    /// One less has it.
    fn leave(&mut self, name: Name, tex: &Arc<Tex>) {
        let Some(s) = self.named.get_mut(&name).filter(|s| Arc::ptr_eq(&s.tex, tex)) else { return };
        if tex.upload_failed() {
            self.discard(name);
            return;
        }
        s.users -= 1;
        if s.users == 0 {
            // The last handle can go before there is a texture on the card, or there never is one. Kept with no bytes, what it takes later would count for
            // nothing. (Whoever still fills it has it by itself.)
            let bytes = tex.bytes();
            if bytes == 0 {
                self.named.remove(&name);
                return;
            }
            self.times += 1;
            (s.since, s.bytes) = (self.times, bytes);
            self.kept.insert(s.since, name);
            self.kept_bytes += s.bytes;
        }
    }

    fn charge_pending(&mut self) {
        self.pending.retain(|since| {
            // Reused, evicted or replaced in the meantime.
            let Some(name) = self.kept.get(since) else { return false };
            let Some(s) = self.named.get_mut(name) else { return false };
            let Some(bytes) = s.tex.allocated() else { return true };
            s.bytes = bytes;
            self.kept_bytes += bytes;
            false
        });
    }

    /// Lets go of those nobody has, but for so many bytes. How many went.
    fn trim(&mut self, bytes: u64) -> u64 {
        self.trim_into(bytes, None)
    }

    fn trim_into(&mut self, bytes: u64, mut retired: Option<&mut Vec<Arc<Tex>>>) -> u64 {
        let mut n = 0;
        while (bytes == 0 || self.kept_bytes > bytes)
            && let Some((_, name)) = self.kept.pop_first()
        {
            if let Some(s) = self.named.remove(&name) {
                self.kept_bytes -= s.bytes;
                if let Some(retired) = &mut retired {
                    retired.push(s.tex);
                }
                n += 1;
            }
        }
        n
    }
}

/// The levels a handle is to have next: from `first` on, of which `new` (from, up to) come with reads of their own.
struct Change {
    id: u64,
    first: u32,
    new: (u32, u32),
    tex: Option<Arc<Tex>>,
    /// Reads not all of whose bytes are laid out.
    open: u32,
    /// All of its reads are asked for.
    issued: bool,
    /// All slices from new.0 up to this level are laid out by a single read.
    through: u32,
    /// Pieces from partial reads, and all uploads in arrival order.
    done: BTreeSet<(u32, u32)>,
    uploads: Vec<Upload>,
    name: Option<Name>,
    /// Its texture was on the card already.
    found: bool,
    since: Option<Instant>,
}

impl Change {
    /// Card::lay returns a subset of the requested pieces, each at most once. A full read therefore
    /// needs no set nodes. A later in-place read can extend the range even after a shorter one landed.
    fn laid(&mut self, new: (u32, u32), slices: u32, done: Vec<(u32, u32)>, fast: bool) {
        if fast && new.0 == self.new.0 && done.len() as u64 == u64::from(new.1 - new.0) * u64::from(slices) {
            self.through = self.through.max(new.1);
        } else {
            self.done.extend(done);
        }
    }

    fn covers(&self, new: (u32, u32), slices: u32) -> bool {
        (new.0.max(self.through)..new.1).all(|level| (0..slices).all(|s| self.done.contains(&(level, s))))
    }
}

/// What a loaded texture has beside the others: it came whole with its resource and never changes.
struct Loading {
    /// The title's texture names the handle, and whether anybody has said so.
    named: bool,
    told: bool,
    /// Resource objects of the title's that stand for it.
    objects: u32,
    /// The beginning of its bytes, for the title's function that reads rows.
    start: Arc<[u8]>,
}

/// What a texture in memory of the title's own has beside the others: the title writes it as often as it likes.
struct Plain {
    address: u64,
    /// The [`sum`] of what it was made from the last time, and another one that was seen in its memory since.
    sum: Option<u64>,
    seen: Option<u64>,
    // Darner e777546 (GPL-3.0-or-later).
    /// The one on its way has begun to be read: what is written from now on may not be in it.
    begun: bool,
    /// It was written since then: it comes once more.
    again: bool,
    /// The object it belonged to is gone: what lies in the memory now may be anything.
    left: bool,
    /// No slot has shown it since this frame.
    alone: Option<u64>,
    /// The read on its way, and the one behind it, only make sure: nobody said that the title wrote. Until one of them finds other bytes what is
    /// shown is right as far as anybody knows, so no list waits for them ([`Record::coming`]).
    unasked: bool,
    again_unasked: bool,
    /// The frame in which a view of it was first written since another object may lie there. (`None`: in none yet.) What was read when that
    /// object was made may be of the one before, so the views of that frame do wait.
    viewed: Option<u64>,
}

impl Plain {
    /// Whether what is on its way is known to be worth waiting for.
    fn awaited(&self) -> bool {
        !self.unasked || self.again && !self.again_unasked
    }
}

/// CPU-supplied flat color images. Streamed resources are excluded at the
/// call site; render targets, depth, UAVs, arrays and mip chains use other paths.
fn dynamic_picture(key: &Key) -> bool {
    use windows::Win32::Graphics::Dxgi::Common::*;
    key[0] == windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DIMENSION_TEXTURE2D.0 as u32
        && key[7] == (1 << 16 | 1)
        && key[9] <= 1
        && key[12] & 7 == 0
        && matches!(
            DXGI_FORMAT(key[8] as i32),
            DXGI_FORMAT_R8G8B8A8_TYPELESS | DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
                | DXGI_FORMAT_B8G8R8A8_TYPELESS | DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB
        )
}

/// Handset frames are single-level CPU pictures, never render targets or streamed textures.
pub(super) fn handset_shape(key: &[u32; 14]) -> bool {
    key[4..7] == [512, 0, 1024] && dynamic_picture(key)
}

/// A slot, its turn, and the words of its view (`None`: all of the texture).
type Ask = (u32, u32, Option<[u32; 10]>);

/// Most completions have at most one slot. Keep it inline while releasing the books
/// before calling the view writer (which may consult the books again).
#[derive(Default)]
struct Asks {
    one: Option<Ask>,
    rest: Vec<Ask>,
}

struct Record {
    key: Key,
    layout: Option<Arc<Layout>>,
    kind: Kind,
    cpu_read: bool,
    shifted: bool,
    content: Option<Content>,
    changes: VecDeque<Change>,
    changed: u64,
    /// The first level of the last change.
    target: u32,
    /// The texture after every change that is complete, the name it has in the store, and whether nothing is missing in it.
    latest: Option<Arc<Tex>>,
    name: Option<Name>,
    whole: bool,
    /// The one the card is through with, and how many are on their way there.
    shown: Option<Arc<Tex>>,
    flying: u32,
    /// Goes up with everything that came, or came to nothing.
    came: u32,
    /// The slots that show it: the slot's turn, and the view's words (`None`: all of the texture).
    slots: Map<u32, (u32, Option<[u32; 10]>)>,
    look_at: usize,
    /// The finest level for the processor: its slices so far, and all of them.
    plain: BTreeMap<u32, Vec<u8>>,
    image: Option<CpuImage>,
    loaded: Option<Loading>,
    own: Option<Plain>,
}

impl Record {
    fn new(key: Key, layout: Option<Arc<Layout>>, kind: Kind) -> Record {
        Record {
            key,
            layout,
            kind,
            cpu_read: false,
            shifted: false,
            content: None,
            changes: VecDeque::new(),
            changed: 0,
            target: 0,
            latest: None,
            name: None,
            whole: false,
            shown: None,
            flying: 0,
            came: 0,
            slots: Map::default(),
            look_at: 64,
            plain: BTreeMap::new(),
            image: None,
            loaded: None,
            own: None,
        }
    }

    /// The slots that show it.
    fn asks(&self) -> Asks {
        let mut slots = self.slots.iter().map(|(&slot, &(turn, words))| (slot, turn, words));
        let one = dma_files_v2().then(|| slots.next()).flatten();
        Asks { one, rest: slots.collect() }
    }

    /// Whether what a view with these words shows of `tex` is about to be replaced.
    fn coming(&self, words: Option<&[u32; 10]>, tex: &Tex) -> bool {
        self.flying > 0 && self.own.as_ref().map_or_else(|| finer(words, tex), Plain::awaited)
    }

    fn mips(&self) -> u32 {
        self.layout.as_ref().map_or(0, |l| l.desc.mips)
    }

    /// The levels a change to `first` brings itself: those the last one did not have. A part of a volume's bytes is worth nothing by itself; if one
    /// before it may have come to nothing, a volume's change has to bring all.
    fn brings(&self, first: u32) -> (u32, u32) {
        let before = self.target;
        if first < before
            && self.layout.as_ref().is_some_and(|l| tiles::volume(l))
            && (!self.whole || self.latest.as_ref().is_none_or(|t| t.held > before) || self.changes.iter().any(|c| c.first > before))
        {
            return (first, self.mips().max(first));
        }
        (first, before.max(first))
    }
}

/// Keep adjacent releases from one frame together. A slot can return in a different turn, so keep every pair in release order.
#[derive(Default)]
struct Leaving {
    batches: VecDeque<(u64, Vec<(u32, u32)>)>,
}

impl Leaving {
    const BATCH: usize = 4096;

    fn add(&mut self, frame: u64, slots: impl ExactSizeIterator<Item = (u32, u32)>) {
        if slots.len() == 0 {
            return;
        }
        if let Some((last, batch)) = self.batches.back_mut()
            && *last == frame
            && batch.len() + slots.len() <= Self::BATCH
        {
            batch.extend(slots);
        } else {
            self.batches.push_back((frame, slots.collect()));
        }
    }

    fn front_frame(&self) -> u64 {
        self.batches.front().map_or(u64::MAX, |l| l.0)
    }

    fn due(&mut self, now: u64) -> Option<impl Iterator<Item = Vec<(u32, u32)>> + use<>> {
        let mut ready = std::iter::from_fn(|| {
            let (since, _) = self.batches.front()?;
            if since + FRAMES > now {
                return None;
            }
            self.batches.pop_front().map(|(_, slots)| slots)
        });
        let first = ready.next()?;
        let others: Vec<_> = ready.collect();
        Some(std::iter::once(first).chain(others))
    }
}

struct Books {
    /// By a handle's number: which generation of it is the one there is, and that.
    all: Vec<(u16, Option<Box<Record>>)>,
    free: VecDeque<u32>,
    /// The handles of the textures in the title's own memory, by address and description.
    plain: BTreeMap<(u64, Key), u64>,
    store: Store,
    /// Slots of handles that were given up, and in which frame.
    leaving: Leaving,
    /// The frame of the first of them (`u64::MAX`: there are none), for frames that begin to see without the lock.
    first_left: Arc<AtomicU64>,
}

fn record(all: &mut [(u16, Option<Box<Record>>)], handle: u64) -> Option<&mut Record> {
    let (n, generation) = handles::parts(handle)?;
    let (is, r) = all.get_mut(n as usize)?;
    if *is == generation { r.as_deref_mut() } else { None }
}

impl Books {
    fn get(&mut self, handle: u64) -> Option<&mut Record> {
        record(&mut self.all, handle)
    }

    fn for_plain(&mut self, address: u64, mut visit: impl FnMut(u64, &mut Record)) {
        let handles = self.plain.range((address, [0; 14])..=(address, [u32::MAX; 14])).map(|(_, &h)| h);
        let each = |h| {
            if let Some(r) = record(&mut self.all, h) {
                visit(h, r);
            }
        };
        // Mutating records does not change the address index. Avoid a temporary Vec on every write.
        if files_opt() {
            handles.for_each(each);
        } else {
            handles.collect::<Vec<_>>().into_iter().for_each(each);
        }
    }

    fn insert(&mut self, r: Record) -> Option<u64> {
        let n = match self.free.pop_front() {
            Some(n) => n,
            None if self.all.len() < 1 << 24 => {
                self.all.push((1, None));
                self.all.len() as u32 - 1
            }
            None => return None,
        };
        let (generation, place) = &mut self.all[n as usize];
        *place = Some(Box::new(r));
        Some(handles::handle_of(n, *generation))
    }

    /// The handle names nothing any more: what it had is let go, and its slots are emptied when no list reads them.
    fn remove(&mut self, handle: u64, frame: u64) -> Option<Box<Record>> {
        self.get(handle)?;
        let (n, _) = handles::parts(handle)?;
        let (generation, place) = &mut self.all[n as usize];
        let r = place.take()?;
        *generation = generation.wrapping_add(1).max(1);
        self.free.push_back(n);
        if let Some(p) = &r.own {
            self.plain.remove(&(p.address, r.key));
        }
        for c in r.changes.iter().filter(|c| c.found) {
            if let (Some(name), Some(tex)) = (c.name, &c.tex) {
                self.store.leave(name, tex);
            }
        }
        if let (Some(name), Some(tex)) = (r.name, &r.latest) {
            self.store.leave(name, tex);
        }
        if !r.slots.is_empty() {
            self.leaving.add(frame, r.slots.iter().map(|(&slot, &(turn, _))| (slot, turn)));
            self.left();
        }
        Some(r)
    }

    fn left(&self) {
        self.first_left.store(self.leaving.front_frame(), Relaxed);
    }
}

/// Whole reads have the same level-major order regardless of format or dimensions. Share the
/// common 2D and cube schedules. Leave byte coverage, tails and partial volumes to Read::pieces.
fn read_pieces(read: &Read<'_>, new: (u32, u32), fast: bool) -> (Cow<'static, [(u32, u32)]>, bool) {
    const fn schedule<const N: usize>(slices: u32) -> [(u32, u32); N] {
        let mut entries = [(0, 0); N];
        let mut i = 0;
        while i < N {
            entries[i] = (i as u32 / slices, i as u32 % slices);
            i += 1;
        }
        entries
    }
    const LEVELS: usize = 16;
    static FLAT: [(u32, u32); LEVELS] = schedule(1);
    static CUBE: [(u32, u32); LEVELS * 6] = schedule(6);

    if fast {
        let whole = read.offset == 0 && read.bytes.len() as u64 >= read.image.size;
        let first = new.0.max(read.shift);
        let end = new.1.min(read.image.desc.mips + read.shift);
        if first < end && end as usize <= LEVELS {
            let range = first as usize..end as usize;
            match (tiles::slices(read.image), whole) {
                (1, true) => return (Cow::Borrowed(&FLAT[range]), false),
                (6, true) => return (Cow::Borrowed(&CUBE[range.start * 6..range.end * 6]), false),
                // Smaller mips come first in the file. bytes_from includes the shared tail.
                // For an interior read check every requested tile before borrowing the schedule.
                (1, false) if dma_files_v2() && !read.image.thick && !tiles::volume(read.image) => {
                    let limit = read.offset.saturating_add(read.bytes.len() as u64);
                    let prefix = read.offset == 0 && limit >= read.image.bytes_from(first - read.shift);
                    if prefix || (first..end).all(|level| {
                        let (from, to) = tiles::place(read.image, level - read.shift, 0);
                        from >= read.offset && to <= limit
                    }) {
                        return (Cow::Borrowed(&FLAT[range]), false);
                    }
                }
                _ => {}
            }
        }
    }
    let (pieces, partly) = read.pieces(new);
    (Cow::Owned(pieces), partly)
}

fn missing_pieces(layout: &Layout, done: &[(u32, u32)], fast: bool) -> Vec<(u32, u32)> {
    let slices = tiles::slices(layout);
    // Read::pieces emits unique pairs in order. Card::lay only filters that sequence.
    if fast && done.len() as u64 == u64::from(layout.desc.mips) * u64::from(slices) {
        return Vec::new();
    }
    let all = (0..layout.desc.mips).flat_map(|level| (0..slices).map(move |s| (level, s)));
    all.filter(|p| if fast { done.binary_search(p).is_err() } else { !done.contains(p) }).collect()
}

/// A texture that waits for a thread to lay it out.
struct Load {
    handle: u64,
    layout: Arc<Layout>,
    bytes: Bytes,
}

impl Load {
    fn small(&self) -> Option<usize> {
        match &self.bytes {
            Bytes::Kept(bytes, _) if bytes.len() <= LOAD_BYTES / 2 && bytes.len() as u64 >= self.layout.size => Some(bytes.len()),
            _ => None,
        }
    }
}

fn take_neighbours(first: &Load, queue: &mut VecDeque<Load>, more: &mut Vec<Load>) {
    let Some(bytes) = first.small() else { return };
    let mut left = LOAD_BYTES - bytes;
    while more.len() + 1 < LOAD_BATCH {
        let Some(bytes) = queue.front().and_then(Load::small).filter(|&b| b <= left) else { break };
        let Some(next) = queue.pop_front() else { break };
        left -= bytes;
        more.push(next);
    }
}

enum Bytes {
    /// Of a loaded one.
    Kept(Vec<u8>, Arc<Tex>),
    /// In the title's memory. Only the rollback path makes a texture before checking the bytes.
    At(u64, Option<Arc<Tex>>),
}

#[derive(Default)]
struct Counts {
    /// Handles given out for whole ranges, for ranges that grow in place, and for loaded textures; given up.
    whole: AtomicU64,
    in_place: AtomicU64,
    loaded: AtomicU64,
    grouped: AtomicU64,
    released: AtomicU64,
    grown: AtomicU64,
    shrunk: AtomicU64,
    /// Changes that were answered from the card, and the bytes nobody had to read for them.
    found: AtomicU64,
    saved: AtomicU64,
    /// The same immutable name finished on another handle while our read was in flight.
    reused: AtomicU64,
    reads: AtomicU64,
    read: AtomicU64,
    failed: AtomicU64,
    /// Bytes laid out in rows, and microseconds that took.
    laid: AtomicU64,
    laying: AtomicU64,
    /// Changes after which the texture stayed as it was, and textures with pieces nobody brought.
    refused: AtomicU64,
    patched: AtomicU64,
    /// Textures shown, microseconds from their first bytes until then, in all and at the most.
    shown: AtomicU64,
    way: AtomicU64,
    way_most: AtomicU64,
    /// Uses of handles there are not (any more).
    stale: AtomicU64,
    trimmed: AtomicU64,
    /// Cumulative logical cache bytes, not dedicated allocations or residency.
    charged_late: AtomicU64,
    pressure_trimmed: AtomicU64,
    images: AtomicU64,
    starts: AtomicU64,
    objects: AtomicU64,
    /// Of the textures in the title's memory: read, of these the same as before; writes the title told of, and those it did not; forgotten.
    plain: AtomicU64,
    same: AtomicU64,
    written: AtomicU64,
    unsaid: AtomicU64,
    rebound: AtomicU64,
    alone: AtomicU64,
}

/// See the module.
pub(crate) struct Files {
    card: Arc<Card>,
    books: Mutex<Books>,
    /// Reads whose bytes are not all there, by the address of their memory; how many.
    buffers: RwLock<BTreeMap<usize, Arc<Buffer>>>,
    reading: AtomicUsize,
    blocks: Arc<Blocks>,
    layouts: Mutex<Map<(Key, u32), Option<Arc<Layout>>>>,
    tell: OnceLock<Weak<dyn Shows>>,
    /// Goes up with every texture the card is through with.
    done: (Mutex<u64>, Condvar),
    loads: (Mutex<VecDeque<Load>>, Condvar),
    staged: AtomicUsize,
    /// When somebody looked after the textures in the title's memory, and where he stopped.
    round: Mutex<(Instant, usize)>,
    frame: AtomicU64,
    /// [`Books::first_left`].
    first_left: Arc<AtomicU64>,
    counts: Counts,
    odd: Mutex<BTreeMap<&'static str, u64>>,
}

/// Scalar 4-lane sum of bytes, bit-exact with the original implementation.
fn sum_scalar(bytes: &[u8]) -> u64 {
    const ODD: u64 = 0x9e37_79b9_7f4a_7c15;
    let mix = |s: u64, w: [u8; 8]| (s ^ u64::from_le_bytes(w)).wrapping_mul(ODD).rotate_left(29);
    let mut s0 = bytes.len() as u64;
    let mut s1 = 1u64;
    let mut s2 = 2u64;
    let mut s3 = 3u64;
    let (rows, rem) = bytes.as_chunks::<32>();
    for row in rows {
        s0 = mix(s0, [row[0], row[1], row[2], row[3], row[4], row[5], row[6], row[7]]);
        s1 = mix(s1, [row[8], row[9], row[10], row[11], row[12], row[13], row[14], row[15]]);
        s2 = mix(s2, [row[16], row[17], row[18], row[19], row[20], row[21], row[22], row[23]]);
        s3 = mix(s3, [row[24], row[25], row[26], row[27], row[28], row[29], row[30], row[31]]);
    }
    let mut last = [0u8; 32];
    last[..rem.len()].copy_from_slice(rem);
    s0 = mix(s0, [last[0], last[1], last[2], last[3], last[4], last[5], last[6], last[7]]);
    s1 = mix(s1, [last[8], last[9], last[10], last[11], last[12], last[13], last[14], last[15]]);
    s2 = mix(s2, [last[16], last[17], last[18], last[19], last[20], last[21], last[22], last[23]]);
    s3 = mix(s3, [last[24], last[25], last[26], last[27], last[28], last[29], last[30], last[31]]);
    let mut all = 0u64;
    for s in [s0, s1, s2, s3] {
        all = mix(all, s.to_le_bytes());
    }
    all
}

/// Hardware-accelerated 4-lane AES-NI sum (64 bytes/iter).
///
/// Only compared in-memory against itself to detect changes in title-owned textures.
#[target_feature(enable = "aes")]
unsafe fn sum_aes(bytes: &[u8]) -> u64 {
    use std::arch::x86_64::{__m128i, _mm_aesenc_si128, _mm_cvtsi128_si64, _mm_loadu_si128, _mm_set_epi64x, _mm_srli_si128};
    const ODD: u64 = 0x9e37_79b9_7f4a_7c15;
    let len = bytes.len() as i64;
    let mut a = _mm_set_epi64x(0x243f_6a88_85a3_08d3_u64 as i64, len);
    let mut b = _mm_set_epi64x(0x1319_8a2e_0370_7344_u64 as i64, len ^ 1);
    let mut c = _mm_set_epi64x(0xa409_3822_299f_31d0_u64 as i64, len ^ 2);
    let mut d = _mm_set_epi64x(0x082e_fa98_ec4e_6c89_u64 as i64, len ^ 3);
    let (blocks, rem) = bytes.as_chunks::<64>();
    for block in blocks {
        let p = block.as_ptr();
        // SAFETY: `block` is 64 readable bytes; unaligned loads are allowed.
        unsafe {
            let v0 = _mm_loadu_si128(p.cast::<__m128i>());
            let v1 = _mm_loadu_si128(p.add(16).cast::<__m128i>());
            let v2 = _mm_loadu_si128(p.add(32).cast::<__m128i>());
            let v3 = _mm_loadu_si128(p.add(48).cast::<__m128i>());
            a = _mm_aesenc_si128(a, v0);
            b = _mm_aesenc_si128(b, v1);
            c = _mm_aesenc_si128(c, v2);
            d = _mm_aesenc_si128(d, v3);
        }
    }
    if !rem.is_empty() {
        let mut tail = [0u8; 64];
        tail[..rem.len()].copy_from_slice(rem);
        let p = tail.as_ptr();
        // SAFETY: `tail` is 64 readable bytes on the stack.
        unsafe {
            let v0 = _mm_loadu_si128(p.cast::<__m128i>());
            let v1 = _mm_loadu_si128(p.add(16).cast::<__m128i>());
            let v2 = _mm_loadu_si128(p.add(32).cast::<__m128i>());
            let v3 = _mm_loadu_si128(p.add(48).cast::<__m128i>());
            a = _mm_aesenc_si128(a, v0);
            b = _mm_aesenc_si128(b, v1);
            c = _mm_aesenc_si128(c, v2);
            d = _mm_aesenc_si128(d, v3);
        }
    }
    let len_mix = _mm_set_epi64x(len.wrapping_mul(ODD as i64), len);
    let ab = _mm_aesenc_si128(a, b);
    let cd = _mm_aesenc_si128(c, d);
    let m0 = _mm_aesenc_si128(ab, cd);
    let m1 = _mm_aesenc_si128(m0, ab);
    let m2 = _mm_aesenc_si128(m1, len_mix);
    let lo = _mm_cvtsi128_si64(m2) as u64;
    let hi = _mm_cvtsi128_si64(_mm_srli_si128::<8>(m2)) as u64;
    lo ^ hi.rotate_left(29).wrapping_mul(ODD)
}

/// Hardware-accelerated 4-accumulator VAES + AVX-512F sum (256 bytes/iter, 16 parallel AES lanes).
///
/// Delegates inputs shorter than 256 bytes to [`sum_aes`].
/// Only compared in-memory against itself to detect changes in title-owned textures.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f,vaes")]
unsafe fn sum_vaes512(bytes: &[u8]) -> u64 {
    use std::arch::x86_64::{
        _mm_aesenc_si128, _mm_cvtsi128_si64, _mm_set_epi64x, _mm_srli_si128,
        _mm512_aesenc_epi128, _mm512_castsi512_si128, _mm512_extracti32x4_epi32,
        _mm512_loadu_si512, _mm512_set_epi64,
    };
    const ODD: u64 = 0x9e37_79b9_7f4a_7c15;
    if bytes.len() < 256 {
        // SAFETY: VAES/AVX-512F CPUs always support AES-NI.
        return unsafe { sum_aes(bytes) };
    }
    let len = bytes.len() as i64;
    let mut a = _mm512_set_epi64(
        0x4528_21e6_38d0_1377_u64 as i64, len ^ 3,
        0x082e_fa98_ec4e_6c89_u64 as i64, len ^ 2,
        0xa409_3822_299f_31d0_u64 as i64, len ^ 1,
        0x243f_6a88_85a3_08d3_u64 as i64, len,
    );
    let mut b = _mm512_set_epi64(
        0x1319_8a2e_0370_7344_u64 as i64, len ^ 7,
        0xbe54_66cf_34e9_0c6c_u64 as i64, len ^ 6,
        0xc0ac_29b7_c97c_50dd_u64 as i64, len ^ 5,
        0x3f84_d5b5_b547_0917_u64 as i64, len ^ 4,
    );
    let mut c = _mm512_set_epi64(
        0x9216_d5d9_8979_fb1b_u64 as i64, len ^ 11,
        0xd131_0ba6_98df_b5ac_u64 as i64, len ^ 10,
        0x2ffd_72db_d01a_dfb7_u64 as i64, len ^ 9,
        0xb8e1_afed_6a26_7e96_u64 as i64, len ^ 8,
    );
    let mut d = _mm512_set_epi64(
        0xba7c_9045_f12c_7f99_u64 as i64, len ^ 15,
        0x24a1_9947_b391_6cf7_u64 as i64, len ^ 14,
        0x0801_f2e2_858e_fc16_u64 as i64, len ^ 13,
        0x6369_20d8_7157_4e69_u64 as i64, len ^ 12,
    );
    let (blocks, rest) = bytes.as_chunks::<256>();
    for block in blocks {
        let p = block.as_ptr();
        // SAFETY: `block` is 256 readable bytes; unaligned loads are allowed.
        unsafe {
            let v0 = _mm512_loadu_si512(p.cast());
            let v1 = _mm512_loadu_si512(p.add(64).cast());
            let v2 = _mm512_loadu_si512(p.add(128).cast());
            let v3 = _mm512_loadu_si512(p.add(192).cast());
            a = _mm512_aesenc_epi128(a, v0);
            b = _mm512_aesenc_epi128(b, v1);
            c = _mm512_aesenc_epi128(c, v2);
            d = _mm512_aesenc_epi128(d, v3);
        }
    }
    let (chunks64, rem) = rest.as_chunks::<64>();
    for chunk in chunks64 {
        // SAFETY: `chunk` is 64 readable bytes; unaligned loads are allowed.
        let v = unsafe { _mm512_loadu_si512(chunk.as_ptr().cast()) };
        a = _mm512_aesenc_epi128(a, v);
    }
    if !rem.is_empty() {
        let mut tail = [0u8; 64];
        tail[..rem.len()].copy_from_slice(rem);
        // SAFETY: `tail` is 64 readable bytes on the stack.
        let v = unsafe { _mm512_loadu_si512(tail.as_ptr().cast()) };
        b = _mm512_aesenc_epi128(b, v);
    }
    let ab = _mm512_aesenc_epi128(a, b);
    let cd = _mm512_aesenc_epi128(c, d);
    let merged = _mm512_aesenc_epi128(ab, cd);
    let l0 = _mm512_castsi512_si128(merged);
    let l1 = _mm512_extracti32x4_epi32::<1>(merged);
    let l2 = _mm512_extracti32x4_epi32::<2>(merged);
    let l3 = _mm512_extracti32x4_epi32::<3>(merged);
    let len_mix = _mm_set_epi64x(len.wrapping_mul(ODD as i64), len);
    let lab = _mm_aesenc_si128(l0, l1);
    let lcd = _mm_aesenc_si128(l2, l3);
    let m0 = _mm_aesenc_si128(lab, lcd);
    let m1 = _mm_aesenc_si128(m0, lab);
    let m2 = _mm_aesenc_si128(m1, len_mix);
    let lo = _mm_cvtsi128_si64(m2) as u64;
    let hi = _mm_cvtsi128_si64(_mm_srli_si128::<8>(m2)) as u64;
    lo ^ hi.rotate_left(29).wrapping_mul(ODD)
}

#[derive(Clone, Copy)]
enum SumMode {
    Scalar,
    Aes,
    #[cfg(target_arch = "x86_64")]
    Vaes512,
}

fn sum_mode() -> SumMode {
    static MODE: OnceLock<SumMode> = OnceLock::new();
    *MODE.get_or_init(|| {
        if !std::arch::is_x86_feature_detected!("aes") || !super::dlss_inputs::says("LARP_PC_FILES_SUM_AES") {
            return SumMode::Scalar;
        }
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx512f")
            && std::arch::is_x86_feature_detected!("vaes")
            && super::dlss_inputs::says("LARP_PC_AVX512")
            && super::dlss_inputs::says("LARP_PC_FILES_SUM_VAES")
        {
            return SumMode::Vaes512;
        }
        SumMode::Aes
    })
}

/// A sum of bytes, to see whether they changed.
fn sum(bytes: &[u8]) -> u64 {
    match sum_mode() {
        #[cfg(target_arch = "x86_64")]
        // SAFETY: `sum_mode()` verified CPU support for AVX-512F and VAES.
        SumMode::Vaes512 => unsafe { sum_vaes512(bytes) },
        // SAFETY: `sum_mode()` verified CPU support for AES-NI.
        SumMode::Aes => unsafe { sum_aes(bytes) },
        SumMode::Scalar => sum_scalar(bytes),
    }
}

/// Copies `to.len()` bytes of the title's memory from `address` on into uninitialized `to`.
/// Returns `true` only if `ReadProcessMemory` succeeds and reads the full slice.
fn copied_uninit(address: u64, to: &mut [std::mem::MaybeUninit<u8>]) -> bool {
    if to.is_empty() {
        return true;
    }
    let mut read = 0usize;
    // SAFETY: Windows reads our own process into `to` (which has room for `to.len()` bytes)
    // and writes the actual byte count into `read`.
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            address as *const _,
            to.as_mut_ptr().cast(),
            to.len(),
            Some(&mut read),
        )
    }
    .is_ok();
    ok && read == to.len()
}

/// Copies the title's memory from `address` on into `to`. `false`: there is not so much of it (any more).
pub(super) fn copied(address: u64, to: &mut [u8]) -> bool {
    // SAFETY: Windows reads our own process, and says so if it cannot; `to` has room for as much.
    unsafe { ReadProcessMemory(GetCurrentProcess(), address as *const _, to.as_mut_ptr().cast(), to.len(), None) }.is_ok()
}

/// The word at `address` in the title's memory, if there is memory.
///
/// (Windows can also be asked what there is ([`super::buffers::readable`]). But it says how far that goes on, too, and looks at every page for
/// it: on a gigabyte that is two milliseconds. This is one microsecond.)
pub(super) fn word(address: u64) -> Option<u64> {
    let mut bytes = [0; 8];
    copied(address, &mut bytes).then(|| u64::from_le_bytes(bytes))
}

thread_local! {
    /// What a thread copies the title's memory into.
    static COPY: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Shows a copy of the title's memory (`None`: it cannot be read), and says its [`sum`].
fn with_copy<R>(address: u64, bytes: usize, look: impl FnOnce(Option<(u64, &[u8])>) -> R) -> R {
    /// So much is kept for the next one.
    const KEEP: usize = 8 << 20;
    COPY.with_borrow_mut(|copy| {
        copy.clear();
        copy.reserve(bytes);
        let done = copied_uninit(address, &mut copy.spare_capacity_mut()[..bytes]);
        let r = if done {
            // SAFETY: `copied_uninit` returned `true`, confirming `ReadProcessMemory`
            // initialized all `bytes` bytes in `copy`'s spare capacity.
            unsafe { copy.set_len(bytes) };
            look(Some((sum(copy), &copy[..])))
        } else {
            look(None)
        };
        if copy.capacity() > KEEP {
            *copy = Vec::new();
        }
        r
    })
}

/// Whether the threads that lay loaded textures out go before the engine's workers (`LARP_PC_TEX_THREADS_FIRST=0`: they do not).
fn loads_go_first(asked: Option<&str>) -> bool {
    !asked.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// What a texture shows with a view's words.
fn shown(tex: &Arc<Tex>, words: Option<&[u32; 10]>) -> Option<FileTexture> {
    Some(FileTexture { words: tex.view(words)?, there: tex.there()? })
}

/// A view asks for finer levels than the texture has.
fn finer(words: Option<&[u32; 10]>, tex: &Tex) -> bool {
    words.map_or(0, |w| w[4]) < tex.held
}

impl Files {
    /// Bytes of the heaps its textures lie in, and how many of them nobody has.
    pub(super) fn memory(&self) -> (u64, u64) {
        self.card.memory()
    }

    pub(crate) fn new(device: &ID3D12Device) -> Result<Arc<Files>, String> {
        Ok(Self::over(Card::new(device)?))
    }

    /// The books of what goes to this card.
    pub(super) fn over(card: Arc<Card>) -> Arc<Files> {
        let first_left = Arc::new(AtomicU64::new(u64::MAX));
        Arc::new(Files {
            card,
            books: Mutex::new(Books { all: Vec::new(), free: VecDeque::new(), plain: BTreeMap::new(), store: Store::default(), leaving: Leaving::default(), first_left: first_left.clone() }),
            buffers: RwLock::default(),
            reading: AtomicUsize::new(0),
            blocks: Arc::default(),
            layouts: Mutex::default(),
            tell: OnceLock::new(),
            done: Default::default(),
            loads: Default::default(),
            staged: AtomicUsize::new(0),
            round: Mutex::new((Instant::now(), 0)),
            frame: AtomicU64::new(0),
            first_left,
            counts: Counts::default(),
            odd: Mutex::default(),
        })
    }

    /// Who writes the slots. (Once.)
    pub(crate) fn shown_by(&self, who: Weak<dyn Shows>) {
        let _ = self.tell.set(who);
    }

    fn books(&self) -> MutexGuard<'_, Books> {
        lock(&self.books)
    }

    /// Counts something that should not be, and says the first of its kind whole.
    fn odd(&self, what: &'static str, whole: impl FnOnce() -> String) {
        let n = {
            let mut all = lock(&self.odd);
            let n = all.entry(what).or_default();
            *n += 1;
            *n
        };
        if n <= 3 {
            tracing::info!(what, "PC renderer: a file's texture: {}", whole());
        }
    }

    fn stale(&self, what: &'static str, handle: u64) {
        self.counts.stale.fetch_add(1, Relaxed);
        self.odd(what, || format!("of {handle:#x}, which there is not"));
    }

    fn layout(&self, key: &Key) -> Option<Arc<Layout>> {
        self.layout_at(key, 0)
    }

    fn layout_at(&self, key: &Key, first: u32) -> Option<Arc<Layout>> {
        if first != 0 && !stream_opt() {
            return tiles::from_level(key, first).map(Arc::new);
        }
        let id = (*key, first);
        let all = lock(&self.layouts);
        if let Some(l) = all.get(&id) {
            return l.clone();
        }
        let held = (!stream_opt()).then_some(all);
        let l = if first == 0 { tiles::layout(key) } else { tiles::from_level(key, first) }.map(Arc::new);
        let mut all = held.unwrap_or_else(|| lock(&self.layouts));
        if let Some(known) = all.get(&id) {
            return known.clone();
        }
        all.insert(id, l.clone());
        drop(all);
        if first == 0 && l.is_none() {
            self.odd("a description nobody knows how it lies in memory", || format!("{key:x?}"));
        }
        l
    }

    // ---- What the engine wants.

    fn open(&self, store: &mut Store, r: &mut Record, first: u32, new: (u32, u32)) {
        let name = r.content.filter(|_| !r.cpu_read && r.layout.is_some()).map(|c| Name { path: c.path, index: c.index, first });
        let found = name.and_then(|n| store.find(n, &r.key));
        self.counts.found.fetch_add(u64::from(found.is_some()), Relaxed);
        let tex = found.clone().or_else(|| r.layout.as_ref().map(|l| Tex::new(&self.card, &r.key, l, first)));
        r.changed += 1;
        r.target = first;
        r.changes.push_back(Change {
            id: r.changed,
            first,
            new,
            tex,
            open: 0,
            issued: false,
            through: new.0,
            done: BTreeSet::new(),
            uploads: Vec::new(),
            name,
            found: found.is_some(),
            since: None,
        });
    }

    /// Completes what is complete, in the order it was asked for.
    fn advance(&self, books: &mut Books, handle: u64) {
        let Books { all, store, .. } = books;
        let Some(r) = record(all, handle) else { return };
        while r.changes.front().is_some_and(|c| c.issued && c.open == 0) {
            let c = r.changes.pop_front().expect("just seen");
            self.complete(store, handle, r, c);
        }
    }

    fn complete(&self, store: &mut Store, handle: u64, r: &mut Record, c: Change) {
        let (Some(l), Some(tex)) = (r.layout.clone(), c.tex) else { return };
        let since = c.since.unwrap_or_else(Instant::now);
        let mut name = c.name;
        let (mut whole, mut uploads, mut kept) = (true, c.uploads, None);
        if c.found {
            // (It was sent to the card before this: nothing is to be done but to wait for its turn.)
            if let (Some(n), Some(t)) = (c.name, &r.latest)
                && Arc::ptr_eq(t, &tex)
            {
                return store.leave(n, &tex);
            }
        } else {
            let (mips, slices, volume) = (l.desc.mips, tiles::slices(&l), tiles::volume(&l));
            let before = r.latest.as_ref().map(|t| t.held);
            let shrinks = c.new.0 == c.new.1;
            // Levels it counts on that never came, or none of those it brings.
            let lacks = c.new.1 < mips && before.is_none_or(|first| first > c.new.1);
            let nothing = !shrinks && c.through == c.new.0 && !c.done.iter().any(|&(level, _)| (c.new.0..c.new.1).contains(&level));
            if shrinks && before == Some(c.first) {
                return;
            }
            if lacks || nothing || c.first >= mips {
                self.counts.refused.fetch_add(1, Relaxed);
                return self.odd("levels that came to nothing", || format!("{handle:#x} from {} on, new {:?}, it has {before:?} of {mips}", c.first, c.new));
            }
            let pieces = |level: u32| (0..slices).map(move |s| (level, s));
            let mut missing: Vec<(u32, u32)> = (c.through..c.new.1.min(mips)).flat_map(pieces).filter(|p| !c.done.contains(p)).collect();
            let older = (c.first..mips).filter(|level| !(c.new.0..c.new.1).contains(level));
            // Newly read levels form a prefix. Downgrades have an empty prefix, and a full
            // replacement needs no walk over the mip chain to discover it keeps nothing.
            let levels = if files_opt() && c.first == c.new.0 { mips.saturating_sub(c.new.1) as usize } else { older.clone().count() };
            let count = levels * slices as usize;
            whole = missing.is_empty();
            if count > 0
                && let Some(old) = &r.latest
            {
                whole &= r.whole;
                let mut parts = Vec::with_capacity(count);
                for (level, slice) in older.flat_map(pieces) {
                    match Card::common(old, &tex, level, slice) {
                        Some(p) => parts.push(p),
                        None => missing.push((level, slice)),
                    }
                }
                kept = Some((old.clone(), parts));
            }
            if !missing.is_empty() {
                whole = false;
                // (What is whole is not given up for something that is not.)
                if volume || r.whole {
                    self.counts.refused.fetch_add(1, Relaxed);
                    return self.odd("levels with pieces missing", || format!("{handle:#x} from {} on, new {:?}: {:?}", c.first, c.new, &missing[..missing.len().min(4)]));
                }
                self.counts.patched.fetch_add(1, Relaxed);
                uploads.extend(self.card.blank(&tex, &l, &missing));
            }
            name = name.filter(|&n| whole && store.enter(n, r.key, &tex));
        }
        r.flying += 1;
        self.card.send(Job { handle, into: tex.clone(), uploads, kept, since });
        if let (Some(n), Some(old)) = (r.name.take(), r.latest.take()) {
            store.leave(n, &old);
        }
        (r.latest, r.name, r.whole) = (Some(tex), name, whole);
    }

    // ---- Bytes.

    /// Bytes of a buffer are there. The thread that brings the last of them lays them out.
    /// Where bytes go that somebody wants there.
    pub(super) fn landing(&self, at: usize, bytes: usize) -> Landing {
        if self.reading.load(Relaxed) == 0 {
            return Landing::There;
        }
        let end = at.saturating_add(bytes);
        let all = self.buffers.read().unwrap_or_else(|e| e.into_inner());
        let around = all.range(..=at).next_back().filter(|&(&a, b)| a + b.bytes > at);
        let within = (around.is_none() || !files_opt()) && all.range(at..end).next().is_some_and(|(&a, _)| a > at);
        match around {
            Some((&a, b)) if end <= a + b.bytes => Landing::Texture(b.clone(), at - a),
            None if !within => Landing::There,
            _ => {
                self.odd("a request past the end of a buffer", || format!("{bytes} bytes at {at:#x}"));
                Landing::Across
            }
        }
    }

    pub(super) fn bytes_landed(&self, b: &Arc<Buffer>, from: usize, bytes: usize, ok: bool) {
        let (failed, heard) = {
            let mut l = lock(&b.landed);
            l.hears();
            let was = l.bytes;
            l.receive(from, (from + bytes).min(b.bytes), files_opt());
            l.failed |= !ok;
            if l.bytes < b.bytes || was == b.bytes {
                return;
            }
            (l.failed, l.heard.take())
        };
        self.buffers.write().unwrap_or_else(|e| e.into_inner()).remove(&b.block.at);
        self.reading.fetch_sub(1, Relaxed);
        if failed {
            self.counts.failed.fetch_add(1, Relaxed);
            self.odd("a read that failed", || format!("{} bytes at {:#x} of {:#x}", b.bytes, b.offset, b.handle));
        }
        let (layout, shift, tex, new, plain, content, key, shifted) = {
            let mut books = self.books();
            let Books { all, store, .. } = &mut *books;
            let Some(r) = record(all, b.handle) else { return };
            let front = r.changes.front().map(|c| c.id);
            let (cpu_read, shifted, kind, key, content, held) = (r.cpu_read, r.shifted, r.kind, r.key, r.content, r.latest.as_ref().map(|t| t.held));
            let Some(c) = r.changes.iter_mut().find(|c| Some(c.id) == b.change) else { return };
            let told = heard.and_then(|heard| heard.came(b, c.tex.as_ref()?));
            // Two handles can miss the same Name at open. Reuse only a whole texture
            // already published by the worker. Keep the usual ordered hit job, including
            // its store reference, and never skip a CPU image or a partial change.
            if dma_files_v2() && !failed && !cpu_read && !shifted && b.offset == 0
                && c.issued && c.open == 1 && !c.found && c.since.is_none()
                && let Some(name) = c.name
                && let Some(l) = &r.layout
                && c.new == (c.first, l.desc.mips) && b.bytes as u64 >= l.bytes_from(c.first)
                && store.named.get(&name).is_some_and(|s| s.key == key && !lock(&s.tex.by).is_empty())
                && let Some(tex) = store.find(name, &key)
            {
                self.counts.reused.fetch_add(1, Relaxed);
                if let Some(whose) = told {
                    crate::journal::texture_is(whose, Arc::as_ptr(&tex) as usize);
                }
                c.tex = Some(tex);
                c.found = true;
                c.open = 0;
                c.since = Some(Instant::now());
                return self.advance(&mut books, b.handle);
            }
            c.since.get_or_insert_with(Instant::now);
            match (r.layout.clone(), c.tex.clone()) {
                (Some(l), Some(tex)) if !failed => {
                    let shift = (shifted && c.first > 0).then_some((key, c.first));
                    // A read of the whole texture for a few new levels: it also brings those an earlier change should have, if that came to nothing or may.
                    let all = b.offset == 0 && b.bytes as u64 >= l.size && kind == Kind::InPlace && !shifted && !tiles::volume(&l);
                    let more = all && c.new.0 < c.new.1 && c.new.1 < l.desc.mips && (held.is_none_or(|h| h > c.new.1) || front != Some(c.id));
                    let new = if more { (c.first, l.desc.mips) } else { c.new };
                    (l, shift, tex, new, cpu_read, content, key, shifted)
                }
                _ => {
                    // (There is nothing to lay out: the change goes on without it.)
                    c.open -= 1;
                    return self.advance(&mut books, b.handle);
                }
            }
        };
        // A cube can have many separate reads of the same shifted layout. No tile math under the handle lock.
        let image = shift.and_then(|(key, first)| self.layout_at(&key, first).map(|l| (l, first)));
        let began = Instant::now();
        // SAFETY: every byte of it is there, and nobody writes to it any more: requests that brought them are over.
        let bytes = unsafe { std::slice::from_raw_parts(b.block.at as *const u8, b.bytes) };
        let read = match &image {
            Some((l, shift)) => Read { bytes, offset: b.offset, image: l, shift: *shift },
            None => Read { bytes, offset: b.offset, image: &layout, shift: 0 },
        };
        let (pieces, partly) = read_pieces(&read, new, files_opt());
        if partly {
            self.odd("a read with levels cut in two", || format!("{} bytes at {:#x} of {:#x} for {new:?} of {:?}, slices of {:#x}", b.bytes, b.offset, b.handle, layout.desc, layout.slice_size));
        }
        let laid = if pieces.is_empty() { None } else { self.card.lay(&tex, &read, &pieces) };
        if !pieces.is_empty() && image.is_none() {
            super::gdeflate_bridge::note_live_read(content, key, plain, shifted, &layout, b.offset, bytes, &pieces);
        }
        let slices: Vec<(u32, Vec<u8>)> = if plain { pieces.iter().filter(|p| p.0 == 0).filter_map(|&p| Some((p.1, plain_rows(&read, p)?))).collect() } else { Vec::new() };
        self.counts.laid.fetch_add(b.bytes as u64, Relaxed);
        self.counts.laying.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
        let mut books = self.books();
        let Some(r) = books.get(b.handle) else { return };
        r.plain.extend(slices);
        if plain && r.image.is_none() && r.plain.len() as u32 >= tiles::slices(&layout) {
            let slices = std::mem::take(&mut r.plain);
            if files_opt2() {
                // Megabytes to copy, with every handle locked, are too many. The read counts as open until the image is in its place, so nobody
                // looks for it before.
                drop(books);
                let image = picture(&layout, 0, joined(slices));
                books = self.books();
                let Some(r) = books.get(b.handle) else { return };
                r.image.get_or_insert(image);
            } else {
                r.image = Some(picture(&layout, 0, slices.into_values().flatten().collect()));
            }
        }
        let Some(r) = books.get(b.handle) else { return };
        let Some(c) = r.changes.iter_mut().find(|c| Some(c.id) == b.change) else { return };
        if let Some((upload, done)) = laid {
            c.uploads.push(upload);
            c.laid(new, tiles::slices(&layout), done, files_opt());
        }
        if new.1 > c.new.1 && c.covers(new, tiles::slices(&layout)) {
            c.new = new;
        }
        c.open -= 1;
        self.advance(&mut books, b.handle);
    }

    /// Lays a loaded texture out. The upload owns its rows until the copy fence.
    fn prepare(&self, handle: u64, tex: Arc<Tex>, layout: &Arc<Layout>, bytes: &[u8]) -> Job {
        let began = Instant::now();
        let read = Read { bytes, offset: 0, image: layout, shift: 0 };
        let (pieces, partly) = read_pieces(&read, (0, layout.desc.mips), files_opt());
        let (mut uploads, done) = match (!pieces.is_empty()).then(|| self.card.lay(&tex, &read, &pieces)).flatten() {
            Some((upload, done)) => (vec![upload], done),
            None => (Vec::new(), Vec::new()),
        };
        let missing = missing_pieces(layout, &done, files_opt());
        if partly || !missing.is_empty() {
            self.odd("a loaded texture whose bytes are not all there", || format!("{handle:#x}: {} bytes of {:?} ({}), {} pieces missing", bytes.len(), layout.desc, layout.size, missing.len()));
            self.counts.patched.fetch_add(1, Relaxed);
            uploads.extend(self.card.blank(&tex, layout, &missing));
        }
        self.counts.laid.fetch_add(bytes.len() as u64, Relaxed);
        self.counts.laying.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
        Job { handle, into: tex, uploads, kept: None, since: began }
    }

    fn load(&self, handle: u64, tex: &Arc<Tex>, layout: &Arc<Layout>, bytes: &[u8]) {
        self.card.send(self.prepare(handle, tex.clone(), layout, bytes));
    }

    // ---- The title's own memory.

    /// A UI atlas may reuse an allocation whose old pixels were read when
    /// the device made the object, before the game filled it. The caller
    /// holds the completed atlas and hasn't published its new sprite yet.
    pub(super) fn handset_frame(&self, address: u64, desc: &[u32; 14], limit: Duration) -> i32 {
        let Some(handle) = self.plain(address, desc) else { return 0 };
        self.refresh_handset(handle, address, limit)
    }

    /// Untracked sprites have no resource object. Only match an address
    /// that a placed view has already registered with the exact atlas shape.
    /// Never create a record from a foreign address or read it directly.
    pub(super) fn placed_handset_frame(&self, address: u64, limit: Duration) -> i32 {
        if address == 0 || is_handle(address) {
            return 0;
        }
        let handle = {
            let books = self.books();
            let mut matches = books.plain.range((address, [0; 14])..=(address, [u32::MAX; 14]))
                .filter(|((_, key), _)| handset_shape(key));
            let Some((_, &handle)) = matches.next() else { return 0 };
            if matches.next().is_some() {
                return 0;
            }
            handle
        };
        self.refresh_handset(handle, address, limit)
    }

    fn refresh_handset(&self, handle: u64, address: u64, limit: Duration) -> i32 {
        let _urgent = self.hurry(handle);
        if !self.memory_written_for(address, Some(handle)) {
            return 0;
        }
        // A second read can be queued behind one which began before the fill.
        // On a failed read/upload, shown may still be the previous frame.
        let mut result = -1;
        self.wait(limit, || {
            let mut books = self.books();
            let Some(r) = books.get(handle) else { return true };
            if r.flying != 0 {
                return false;
            }
            if r.shown.is_some() && r.own.as_ref().is_some_and(|p| !p.left && p.sum.is_some()) {
                result = 1;
            }
            true
        });
        result
    }

    /// The handle of the texture of this description in memory of the title's own. (Nobody asked for it before: what lies there is on its way now.)
    pub(crate) fn plain(&self, address: u64, desc: &[u32; 14]) -> Option<u64> {
        let key = tiles::key(desc);
        let layout = self.layout(&key).filter(|_| address != 0)?;
        let mut books = self.books();
        let handle = match books.plain.get(&(address, key)) {
            Some(&handle) => handle,
            None => {
                let mut r = Record::new(key, Some(layout), Kind::Whole);
                r.own = Some(Plain { address, sum: None, seen: None, begun: false, again: false, left: true, alone: None, unasked: false, again_unasked: false, viewed: None });
                let handle = books.insert(r)?;
                books.plain.insert((address, key), handle);
                handle
            }
        };
        let r = books.get(handle)?;
        let p = r.own.as_mut()?;
        p.alone = None;
        if std::mem::take(&mut p.left) {
            self.read_again(handle, r, false);
        }
        Some(handle)
    }

    /// The same if somebody asked for it before.
    pub(crate) fn known(&self, address: u64, desc: &[u32; 14]) -> Option<u64> {
        self.books().plain.get(&(address, tiles::key(desc))).copied()
    }

    /// What lies in the title's memory now is on its way to the card: at once, or behind the one that is. (One nobody has begun to read yet takes
    /// it along: whoever waits for the last write waits for one less then.) `unasked`: only to make sure ([`Plain::unasked`]).
    fn read_again(&self, handle: u64, r: &mut Record, unasked: bool) {
        let (Some(p), Some(layout)) = (&mut r.own, &r.layout) else { return };
        if r.flying > 0 {
            if p.begun {
                p.again_unasked = unasked && (!p.again || p.again_unasked);
                p.again = true;
            } else {
                p.unasked &= unasked;
            }
            return;
        }
        (r.flying, p.begun, p.again, p.unasked) = (1, false, false, unasked);
        let eager = (!files_opt()).then(|| Tex::new(&self.card, &r.key, layout, 0));
        let load = Load { handle, layout: layout.clone(), bytes: Bytes::At(p.address, eager) };
        lock(&self.loads.0).push_back(load);
        self.loads.1.notify_one();
    }

    /// Lays out what lies in the title's memory, if it is not what is shown already.
    fn load_plain(&self, l: &Load, address: u64, eager: Option<&Arc<Tex>>) {
        self.counts.plain.fetch_add(1, Relaxed);
        // (Before a byte of it is read.)
        if let Some(p) = self.books().get(l.handle).and_then(|r| r.own.as_mut()) {
            p.begun = true;
        }
        with_copy(address, l.layout.size as usize, |copy| {
            let new = {
                let mut books = self.books();
                let Some(r) = books.get(l.handle) else { return };
                let Some(p) = r.own.as_mut() else { return };
                p.seen = None;
                match copy {
                    Some((sum, _)) if p.sum.replace(sum) != Some(sum) => Some(r.key),
                    Some(_) => None,
                    None => {
                        // As for a failed GPU upload, the next read must verify the bytes again.
                        p.sum = None;
                        None
                    }
                }
            };
            match (copy, new) {
                (Some((_, bytes)), Some(key)) => {
                    // Construct Tex outside Books, and skip it entirely for unchanged memory.
                    match eager {
                        Some(tex) => self.load(l.handle, tex, &l.layout, bytes),
                        None => self.load(l.handle, &Tex::new(&self.card, &key, &l.layout, 0), &l.layout, bytes),
                    }
                }
                (Some(_), None) => {
                    self.counts.same.fetch_add(1, Relaxed);
                    self.arrive(l.handle, None, None);
                }
                (None, _) => {
                    self.odd("a texture in memory that is not there", || format!("{address:#x}: {:?}", l.layout.desc));
                    self.arrive(l.handle, None, None);
                }
            }
        });
    }

    /// Looks after the textures in the title's memory, a part of them at a time. Those no slot shows any more are forgotten. The memory of the others is
    /// compared with what they were made from: a write the title said nothing of is found so. (Twice the same, or it is being written.)
    fn look_over(&self) {
        let who = self.tell.get().and_then(Weak::upgrade);
        let now = self.frame.load(Relaxed);
        let mut looks = Vec::new();
        // (What they had may take the driver a while to let go: not while the handles are locked.)
        let mut gone = Vec::new();
        {
            let mut round = lock(&self.round);
            let mut books = self.books();
            let all: Vec<u64> = books.plain.values().copied().collect();
            let (mut bytes, first) = (0, round.1);
            for n in 0..all.len() {
                let handle = all[(first + n) % all.len()];
                let Some(r) = books.get(handle) else { continue };
                if let Some(who) = &who {
                    r.slots.retain(|&slot, &mut (turn, _)| who.there(slot, turn));
                }
                let (Some(p), Some(layout)) = (&mut r.own, &r.layout) else { continue };
                if r.slots.is_empty() {
                    if now >= *p.alone.get_or_insert(now) + ALONE && r.flying == 0 {
                        self.counts.alone.fetch_add(1, Relaxed);
                        gone.extend(books.remove(handle, now));
                    }
                    continue;
                }
                p.alone = None;
                if r.flying == 0 && !p.left && (looks.is_empty() || bytes + layout.size <= ROUND_BYTES) {
                    bytes += layout.size;
                    looks.push((handle, p.address, layout.size as usize));
                    round.1 = (first + n + 1) % all.len();
                }
            }
            round.0 = Instant::now();
        }
        drop(gone);
        for (handle, address, bytes) in looks {
            let Some(sum) = with_copy(address, bytes, |copy| copy.map(|c| c.0)) else { continue };
            let mut books = self.books();
            let Some(r) = books.get(handle).filter(|r| r.flying == 0) else { continue };
            let Some(p) = r.own.as_mut() else { continue };
            if p.sum == Some(sum) {
                p.seen = None;
            } else if p.seen.replace(sum) == Some(sum) {
                self.counts.unsaid.fetch_add(1, Relaxed);
                let what = format!("{address:#x}: {:?}", r.layout.as_ref().map(|l| l.desc));
                self.read_again(handle, r, false);
                drop(books);
                self.odd("a texture in memory the title wrote without a word", || what);
            }
        }
    }

    // ---- The card's end.

    pub(super) fn done(&self, what: Done) {
        match what {
            Done::Filled(job) => self.publish(job, true),
            Done::Failed(job) => self.publish(job, false),
            Done::Moved(tex) => self.moved(&tex),
        }
    }

    /// A texture lies elsewhere from now on: the slots that show it are written anew. (Lists that read them have the other place until they have run.)
    fn moved(&self, tex: &Arc<Tex>) {
        let handles = lock(&tex.by).clone();
        for handle in handles {
            let told = self.books().get(handle).filter(|r| r.shown.as_ref().is_some_and(|t| Arc::ptr_eq(t, tex))).map_or_else(Asks::default, |r| r.asks());
            self.tell(handle, told);
        }
    }

    /// Slots that show a handle are to look what there is to show now.
    fn tell(&self, handle: u64, slots: Asks) {
        if let Some(who) = self.tell.get().and_then(Weak::upgrade) {
            for (slot, turn, words) in slots.one.into_iter().chain(slots.rest) {
                who.arrived(slot, turn, &|| self.seen(handle, words.as_ref()));
            }
        }
    }

    /// The card is through with a texture: every slot that shows its handle shows it.
    fn publish(&self, job: Job, filled: bool) {
        let Job { handle, into: tex, uploads, kept, since } = job;
        // (What the rows lay in is free again at once. But a buffer of its own for a large level takes the driver a while to let go: whoever waits
        // for the texture has it first.)
        let over = files_opt2().then_some((uploads, kept));
        // After the fence a positive allocation is the worker's existing placement. Avoid
        // locking it and cloning Made only to drop it again. Lazy hits still need there().
        let there = filled && if dma_files_v2() {
            !tex.upload_failed() && tex.allocated().map_or_else(|| tex.there().is_some(), |size| size != 0)
        } else {
            tex.there().is_some()
        };
        let late = late_files();
        if !late.is_zero() {
            std::thread::sleep(late.saturating_sub(since.elapsed()));
        }
        self.arrive(handle, there.then_some(&tex), (!filled).then_some(&tex));
        crate::journal::texture_arrives((handle, Arc::as_ptr(&tex) as usize), there);
        drop(over);
        if !filled {
            return;
        }
        let (c, way) = (&self.counts, since.elapsed().as_micros() as u64);
        c.shown.fetch_add(1, Relaxed);
        c.way.fetch_add(way, Relaxed);
        c.way_most.fetch_max(way, Relaxed);
    }

    /// What was on its way to a handle is there, or came to nothing.
    fn arrive(&self, handle: u64, tex: Option<&Arc<Tex>>, failed: Option<&Arc<Tex>>) {
        // (The one before may go with this: not while the handles are locked.)
        let mut _before = None;
        let told = {
            let mut books = self.books();
            if let Some(failed) = failed {
                books.store.discard_failed(failed);
            }
            if let Some(tex) = tex {
                // (Those that show something else by now are forgotten from time to time.)
                let mut by = lock(&tex.by);
                if by.len() >= 16 && by.len().is_power_of_two() {
                    by.retain(|&h| books.get(h).is_some_and(|r| r.shown.as_ref().is_some_and(|t| Arc::ptr_eq(t, tex))));
                }
                if !by.contains(&handle) {
                    by.push(handle);
                }
            }
            books.get(handle).map_or_else(Asks::default, |r| {
                r.flying -= 1;
                r.came = r.came.wrapping_add(1);
                if let Some(failed) = failed {
                    // Do not forget a later change that has already been queued. No unfilled levels
                    // can be used as the basis of a new change, and the last shown texture stays.
                    if r.latest.as_ref().is_some_and(|t| Arc::ptr_eq(t, failed)) {
                        (r.latest, r.name, r.whole) = (None, None, false);
                        if r.changes.is_empty() {
                            r.target = r.mips();
                        }
                    }
                    if let Some(p) = r.own.as_mut() {
                        // An ordinary later read of the same bytes must not assume they reached the card.
                        (p.sum, p.seen) = (None, None);
                    }
                }
                if tex.is_some() {
                    _before = std::mem::replace(&mut r.shown, tex.cloned());
                }
                // (A look that found what is shown already: no slot waits for it, and none has to be written anew.)
                let nothing_new = tex.is_none() && failed.is_none() && r.shown.is_some() && r.own.as_ref().is_some_and(|p| !p.awaited());
                if let Some(p) = r.own.as_ref().filter(|p| p.again) {
                    let unasked = p.again_unasked;
                    self.read_again(handle, r, unasked);
                }
                if nothing_new {
                    return Asks::default();
                }
                // (A slot whose handle never had anything keeps what it showed before.)
                if r.shown.is_some() || r.own.is_some() { r.asks() } else { Asks::default() }
            })
        };
        self.tell(handle, told);
        *lock(&self.done.0) += 1;
        self.done.1.notify_all();
    }

    /// Sends textures to the card and shows them when they are there, until the process ends.
    pub(crate) fn work(&self) {
        crate::engine::placement::waited_for();
        super::strayed::begin(self.card.luid());
        let mut worker = Worker::default();
        if limit::trims().burst {
            self.trim();
        }
        loop {
            worker.serve(&self.card, &mut |d| self.done(d), || self.trim());
            worker.wait(&self.card);
        }
    }

    /// The next one that waits for a thread to lay it out is through when this returns.
    #[cfg(test)]
    pub(crate) fn once(&self) {
        let next = lock(&self.loads.0).pop_front();
        if let Some(l) = next {
            self.lay(&l);
        }
        let mut worker = Worker::default();
        loop {
            worker.turn(&self.card, &mut |d| self.done(d));
            if worker.idle(&self.card) {
                break;
            }
            worker.wait(&self.card);
        }
    }

    /// Everything that was asked for is done when this returns.
    #[cfg(test)]
    pub(crate) fn settle(&self) {
        loop {
            let Some(l) = lock(&self.loads.0).pop_front() else { break };
            self.lay(&l);
        }
        let mut worker = Worker::default();
        loop {
            worker.turn(&self.card, &mut |d| self.done(d));
            if worker.idle(&self.card) {
                break;
            }
            worker.wait(&self.card);
        }
        // (One that was written while it was on its way comes again.)
        if !lock(&self.loads.0).is_empty() {
            self.settle();
        }
    }

    fn lay(&self, l: &Load) {
        match &l.bytes {
            Bytes::Kept(bytes, tex) => {
                self.load(l.handle, tex, &l.layout, bytes);
                self.staged.fetch_sub(bytes.len(), Relaxed);
            }
            Bytes::At(address, eager) => self.load_plain(l, *address, eager.as_ref()),
        }
    }

    // Publish the ready group back to back. Card::send coalesces producer wakes and the
    // existing worker still selects lists, paces creation, honours hurry and owns every fence.
    fn lay_group(&self, first: Load, more: &mut Vec<Load>, ready: &mut Vec<Job>) {
        if more.is_empty() {
            return self.lay(&first);
        }
        self.counts.grouped.fetch_add(more.len() as u64, Relaxed);
        let mut staged = 0;
        for l in std::iter::once(first).chain(more.drain(..)) {
            match l.bytes {
                Bytes::Kept(bytes, tex) => {
                    staged += bytes.len();
                    ready.push(self.prepare(l.handle, tex, &l.layout, &bytes));
                }
                // take_neighbours stops before mutable memory. Keep its ordinary path
                // even if another caller supplies a mixed group.
                Bytes::At(..) => {
                    ready.drain(..).for_each(|job| self.card.send(job));
                    self.lay(&l);
                }
            }
        }
        self.staged.fetch_sub(staged, Relaxed);
        for job in ready.drain(..) {
            self.card.send(job);
        }
    }

    /// Lays loaded textures and those in the title's memory out, and looks after the latter, until the process ends.
    pub(crate) fn work_loads(&self) {
        if loads_go_first(std::env::var("LARP_PC_TEX_THREADS_FIRST").ok().as_deref()) {
            crate::engine::placement::waited_for();
        }
        let batch = dma_files_v2();
        let capacity = if batch { LOAD_BATCH } else { 0 };
        let (mut more, mut ready) = (Vec::with_capacity(capacity), Vec::with_capacity(capacity));
        loop {
            let load = {
                let mut all = lock(&self.loads.0);
                loop {
                    match all.pop_front() {
                        Some(l) => {
                            if batch && !all.is_empty() && limit::pressure() != Pressure::Tight {
                                take_neighbours(&l, &mut all, &mut more);
                            }
                            break Some(l);
                        }
                        // (One at a time is enough for that.)
                        None if self.round.try_lock().is_ok_and(|r| r.0.elapsed() >= ROUND) => break None,
                        None => all = self.loads.1.wait_timeout(all, ROUND).unwrap_or_else(|e| e.into_inner()).0,
                    }
                }
            };
            match load {
                Some(l) => self.lay_group(l, &mut more, &mut ready),
                None => self.look_over(),
            }
        }
    }

    /// Textures nobody shows go when the card has no room for them.
    fn trim(&self) {
        let (budget, pressure) = self.card.budget();
        pressure.publish();
        self.card.fetch_back(budget);
        let (all, spare, beside) = self.card.usage();
        let mut retired = Vec::new();
        let mut books = self.books();
        let before = books.store.kept_bytes;
        books.store.charge_pending();
        let kept = books.store.kept_bytes;
        if kept > before {
            self.counts.charged_late.fetch_add(kept - before, Relaxed);
        }
        // (What nobody shows is no reason to stream less.)
        if let Some((budget, used)) = budget {
            crate::system::pool_size::card(used.saturating_sub(spare.saturating_add(kept)), budget.saturating_sub(RESERVE));
        }
        // The reserve applies to unused textures only. Leave the engine's live streaming pool unchanged.
        let spare = reclaimable(all, spare, super::card::adaptive_trim());
        let recycle = Recycle { pressure, short: super::card::short(), trim: super::dlss_inputs::vram_trim() };
        let most = recycle.limit(budget, spare, kept, beside, kept_asked());
        let target = super::pressure::kept_cap(under_pressure(most, budget, pressure, limit::trims().cache), budget);
        let gone = if stream_opt() { books.store.trim_into(target, Some(&mut retired)) } else { books.store.trim(target) };
        if target < most && kept > target {
            self.counts.pressure_trimmed.fetch_add(kept - books.store.kept_bytes, Relaxed);
        }
        drop(books);
        // Dropping the last reference can enqueue a COM resource for collection. Keep that out of the handle lock.
        drop(retired);
        self.counts.trimmed.fetch_add(gone, Relaxed);
    }

    // ---- Views.

    /// The view of a handle is written into a slot in this turn: what there is to show, and it is told of everything that comes.
    pub(crate) fn view(&self, handle: u64, slot: u32, turn: u32, words: Option<&[u32; 10]>) -> Seen {
        let mut books = self.books();
        let Some(r) = books.get(handle) else {
            drop(books);
            self.stale("a view", handle);
            return Seen::Nothing;
        };
        if r.slots.len() >= r.look_at {
            if let Some(who) = self.tell.get().and_then(Weak::upgrade) {
                r.slots.retain(|&s, &mut (turn, _)| who.there(s, turn));
            }
            r.look_at = (2 * r.slots.len()).max(64);
        }
        let previous = r.slots.insert(slot, (turn, words.copied()));
        // A producer can recycle an address and publish another view after the
        // creation notification, without a separate unlock. A previous frame
        // may already have been copied by then. Recheck on publication only,
        // never on draws or when the upload worker notifies existing slots.
        // read_again coalesces queued work; load_plain skips identical bytes.
        // Only the first frame of views since the memory changed hands makes
        // lists wait for it. A menu that publishes its pictures every frame
        // would otherwise hold up recording each time, up to BRING.
        if let Some(p) = r.own.as_mut().filter(|p| !p.again && (r.flying == 0 || p.begun))
            && previous.is_none_or(|(old, _)| old != turn)
            && dynamic_picture(&r.key)
        {
            let now = self.frame.load(Relaxed);
            let unasked = *p.viewed.get_or_insert(now) != now;
            self.counts.rebound.fetch_add(1, Relaxed);
            self.read_again(handle, r, unasked);
        }
        if stream_opt() {
            return Self::snapshot(books, handle, words);
        }
        drop(books);
        self.seen(handle, words)
    }

    /// What there is to show of a handle just now with these words.
    fn seen(&self, handle: u64, words: Option<&[u32; 10]>) -> Seen {
        Self::snapshot(self.books(), handle, words)
    }

    fn snapshot(mut books: MutexGuard<'_, Books>, handle: u64, words: Option<&[u32; 10]>) -> Seen {
        let Some(r) = books.get(handle) else { return Seen::Nothing };
        let (tex, coming) = match &r.shown {
            Some(t) => (t.clone(), r.coming(words, t)),
            None if r.flying > 0 => return Seen::Coming,
            None => return Seen::Nothing,
        };
        drop(books);
        Seen::Here { what: shown(&tex, words), coming }
    }

    /// What the books say of the textures a slot shows, for the log.
    pub(crate) fn said_of(&self, slot: u32) -> String {
        let books = self.books();
        let of = books.all.iter().filter_map(|(_, r)| r.as_deref()).filter_map(|r| r.slots.get(&slot).map(|s| (r, s.0)));
        let all: Vec<String> = of
            .map(|(r, turn)| {
                let own = r.own.as_ref().map(|p| format!(", the title's own at {:#x} (again: {}, left: {})", p.address, p.again, p.left));
                let shown = r.shown.as_ref().map(|t| t.held);
                let (what, open) = (&r.key[2..10], r.changes.iter().map(|c| (c.first, c.open, c.issued)).collect::<Vec<_>>());
                format!("turn {turn}, {what:?} shown from {shown:?}, {} on their way, {} came, changes {open:?}{}", r.flying, r.came, own.unwrap_or_default())
            })
            .collect();
        if all.is_empty() { "of nobody's".into() } else { all.join("; ") }
    }

    /// What a handle shows with these words right now, for work that is about to read it: one that is on its way is waited for.
    pub(crate) fn now(&self, handle: u64, words: Option<&[u32; 10]>, limit: Duration) -> Option<FileTexture> {
        let mut first = None;
        let mut ready = || {
            let mut books = self.books();
            let Some(r) = books.get(handle) else { return true };
            let first = *first.get_or_insert(r.came);
            // (One the title writes faster than it is brought: the next may have been read before the last write, the one behind it was not.)
            let enough = r.own.is_some() && r.came.wrapping_sub(first) >= 2;
            enough || r.flying == 0 || r.shown.as_ref().is_some_and(|t| !r.coming(words, t))
        };
        if !ready() {
            let _now = self.card.hurry(handle);
            self.wait(limit, ready);
        }
        let tex = self.books().get(handle)?.shown.clone()?;
        shown(&tex, words)
    }

    /// While somebody keeps this, nothing of the handle's is held for a later frame ([`Card::hurry`]).
    pub(super) fn hurry(&self, handle: u64) -> super::files_card::Hurry<'_> {
        self.card.hurry(handle)
    }

    /// Waits until something is so that textures which arrive make so. Whether it is.
    pub(crate) fn wait(&self, limit: Duration, mut so: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + limit;
        let mut done = lock(&self.done.0);
        loop {
            if so() {
                return true;
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            done = self.done.1.wait_timeout(done, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    pub(crate) fn frame(&self) {
        self.card.begins();
        crate::system::pool_frame();
        let now = self.frame.fetch_add(1, Relaxed) + 1;
        // (Most frames nothing leaves: those need not wait for whoever has the handles.)
        if files_opt2() && now < self.first_left.load(Relaxed).saturating_add(FRAMES) {
            return;
        }
        let gone = {
            let mut books = self.books();
            let due = books.leaving.due(now);
            books.left();
            due
        };
        if let Some(gone) = gone
            && let Some(who) = self.tell.get().and_then(Weak::upgrade)
        {
            gone.flatten().for_each(|(slot, turn)| who.left(slot, turn));
        }
    }

    /// A loaded texture nothing of the title's names any more goes. What it had is given back, for the caller to let go of without the lock.
    #[must_use]
    fn unnamed(&self, books: &mut Books, handle: u64) -> Option<Box<Record>> {
        let over = books.get(handle).and_then(|r| r.loaded.as_ref()).is_some_and(|l| l.told && !l.named && l.objects == 0);
        if !over {
            return None;
        }
        self.counts.released.fetch_add(1, Relaxed);
        books.remove(handle, self.frame.load(Relaxed))
    }

    pub(crate) fn line(&self) -> String {
        let c = &self.counts;
        let n = |v: &AtomicU64| v.load(Relaxed);
        let (there, slots, flying, open, kept, kept_bytes, plain) = {
            let b = self.books();
            let all = b.all.iter().filter_map(|(_, r)| r.as_ref());
            let (there, slots, flying, open) = all.fold((0, 0, 0, 0), |(t, s, f, o), r| (t + 1, s + r.slots.len(), f + r.flying, o + r.changes.len()));
            (there, slots, flying, open, b.store.kept.len(), b.store.kept_bytes, b.plain.len())
        };
        let odd: Vec<String> = lock(&self.odd).iter().map(|(k, n)| format!("{k} ({n})")).collect();
        let shown = n(&c.shown).max(1);
        format!(
            "files: {there} handles in {slots} slots ({} whole, {} that grow, {} loaded so far; {} given up), {} times finer, {} coarser, {open} changes open, {flying} on their way; \
             {} reads with {} MiB ({} failed), {} answered from the card ({} MiB not read); {} MiB laid out in {:.0} ms; {} shown, {:.2} ms after their first bytes, {:.0} at the most; \
             {} came to nothing, {} patched; {kept} kept with {} MiB, {} let go; the processor looked into {}, took {} beginnings; {} objects; {} stale; in the title's own memory {plain}: written {} times, and {} without a word; {} read, {} the same as before, {} \
             forgotten; {} dynamic picture rechecks; {}; cache totals in MiB: {} charged after upload, {} trimmed under pressure; {} loaded neighbours grouped, {} reused after read{}",
            n(&c.whole),
            n(&c.in_place),
            n(&c.loaded),
            n(&c.released),
            n(&c.grown),
            n(&c.shrunk),
            n(&c.reads),
            n(&c.read) >> 20,
            n(&c.failed),
            n(&c.found),
            n(&c.saved) >> 20,
            n(&c.laid) >> 20,
            n(&c.laying) as f64 / 1000.0,
            n(&c.shown),
            n(&c.way) as f64 / 1000.0 / shown as f64,
            n(&c.way_most) as f64 / 1000.0,
            n(&c.refused),
            n(&c.patched),
            kept_bytes >> 20,
            n(&c.trimmed),
            n(&c.images),
            n(&c.starts),
            n(&c.objects),
            n(&c.stale),
            n(&c.written),
            n(&c.unsaid),
            n(&c.plain),
            n(&c.same),
            n(&c.alone),
            n(&c.rebound),
            self.card.line(),
            n(&c.charged_late) >> 20,
            n(&c.pressure_trimmed) >> 20,
            n(&c.grouped),
            n(&c.reused),
            if odd.is_empty() { String::new() } else { format!("; odd: {}", odd.join(", ")) },
        )
    }
}

/// A piece's rows without gaps.
fn plain_rows(read: &Read<'_>, piece: (u32, u32)) -> Option<Vec<u8>> {
    let r = Rows::of(read.image, piece.0 - read.shift, 1);
    let mut to = vec![0; r.bytes() as usize];
    read.lay(&[piece], &[(0, r)], &mut to)[0].then_some(to)
}

/// The slices' rows, one behind the other.
fn joined(slices: BTreeMap<u32, Vec<u8>>) -> Vec<u8> {
    let mut all: Vec<Vec<u8>> = slices.into_values().collect();
    if all.len() == 1 { all.remove(0) } else { all.concat() }
}

/// Texture reads begun and loaded textures taken since the start: it stops going up once a place has streamed in. Two relaxed loads, no lock.
/// `None` while the streaming is not answered here.
pub(crate) fn streamed() -> Option<u64> {
    super::handles::files().map(|f| f.counts.reads.load(Relaxed) + f.counts.loaded.load(Relaxed))
}

/// A level's rows, slice after slice, as the title's readers get them.
fn picture(l: &Layout, level: u32, bytes: Vec<u8>) -> CpuImage {
    let r = Rows::of(l, level, 1);
    let of = |n: u32| (n >> level).max(1);
    let depth = if tiles::volume(l) { of(l.desc.depth) } else { tiles::slices(l) };
    CpuImage { bytes: bytes.into(), width: of(l.desc.width), height: of(l.desc.height), depth, row_bytes: r.row, rows: r.rows }
}

/// What the functions in place of the engine's streaming ask ([`super::handles`], which says what each is for).
impl Files {
    pub(super) fn hand_out(&self, range: &Range) -> u64 {
        match range.kind {
            Kind::Whole => &self.counts.whole,
            Kind::InPlace => &self.counts.in_place,
        }
        .fetch_add(1, Relaxed);
        let key = tiles::key(&range.desc);
        let mut r = Record::new(key, self.layout(&key), range.kind);
        (r.cpu_read, r.shifted, r.content) = (range.cpu_read, range.shifted, range.content);
        // Most ranges have only one change in flight. Allocate its slot before taking the handle lock.
        if files_opt() {
            r.changes = VecDeque::with_capacity(1);
        }
        let new = (range.first, r.mips().max(range.first));
        let mut books = self.books();
        self.open(&mut books.store, &mut r, range.first, new);
        let opened = tap::opened(&r, None);
        let handle = books.insert(r).unwrap_or(HANDLE);
        tap::told(handle, opened);
        handle
    }

    pub(super) fn set_levels(&self, handle: u64, first: u32) {
        let mut books = self.books();
        let Books { all, store, .. } = &mut *books;
        let Some(r) = record(all, handle).filter(|r| r.loaded.is_none()) else {
            drop(books);
            return self.stale("levels", handle);
        };
        if first < r.target { &self.counts.grown } else { &self.counts.shrunk }.fetch_add(1, Relaxed);
        let new = r.brings(first);
        let had = r.target;
        self.open(store, r, first, new);
        tap::told(handle, tap::opened(r, Some(had)));
    }

    pub(super) fn wants_reads(&self, handle: u64) -> bool {
        self.books().get(handle).and_then(|r| r.changes.back()).is_none_or(|c| c.issued || !c.found)
    }

    pub(super) fn not_read(&self, bytes: u64) {
        self.counts.saved.fetch_add(bytes, Relaxed);
    }

    pub(super) fn read_into(&self, handle: u64, offset: u64, bytes: u64) -> *mut u8 {
        self.counts.reads.fetch_add(1, Relaxed);
        self.counts.read.fetch_add(bytes, Relaxed);
        let block = self.blocks.take(bytes as usize);
        let at = block.at;
        let change = {
            let mut books = self.books();
            let open = books.get(handle).and_then(|r| r.changes.back_mut()).filter(|c| !c.issued && !c.found);
            open.map(|c| {
                c.open += 1;
                c.id
            })
        };
        if change.is_none() {
            self.stale("a read", handle);
        }
        let b = Arc::new(Buffer { block, bytes: bytes as usize, handle, change, offset, landed: Mutex::default() });
        self.buffers.write().unwrap_or_else(|e| e.into_inner()).insert(at, b);
        self.reading.fetch_add(1, Relaxed);
        at as *mut u8
    }

    pub(super) fn issued(&self, handle: u64) {
        let mut books = self.books();
        match books.get(handle).and_then(|r| r.changes.iter_mut().rev().find(|c| !c.issued)) {
            Some(c) => c.issued = true,
            None => {
                drop(books);
                return self.stale("the end of its reads", handle);
            }
        }
        self.advance(&mut books, handle);
    }

    pub(super) fn reads_pending(&self, handle: u64) -> bool {
        self.books().get(handle).is_some_and(|r| r.changes.iter().any(|c| c.open > 0))
    }

    pub(super) fn release(&self, handle: u64) {
        let gone = self.books().remove(handle, self.frame.load(Relaxed));
        match gone {
            Some(r) => {
                self.counts.released.fetch_add(1, Relaxed);
                if r.changes.iter().any(|c| c.open > 0) {
                    self.odd("given up with reads on their way", || format!("{handle:#x}"));
                }
            }
            None => self.stale("the end", handle),
        }
    }

    pub(super) fn cpu_image(&self, handle: u64) -> Option<CpuImage> {
        self.books().get(handle)?.image.clone()
    }

    pub(super) fn hand_out_loaded(&self, l: &Loaded) -> u64 {
        self.counts.loaded.fetch_add(1, Relaxed);
        let key = tiles::key(&l.desc);
        let layout = self.layout(&key);
        let bytes: &[u8] = if l.memory == 0 || l.size == 0 {
            &[]
        } else {
            // SAFETY: the title has read all of the texture before it puts it in its place.
            unsafe { std::slice::from_raw_parts(l.memory as *const u8, l.size as usize) }
        };
        let tex = layout.as_ref().filter(|_| !bytes.is_empty()).map(|l| Tex::new(&self.card, &key, l, 0));
        let mut r = Record::new(key, layout.clone(), Kind::Whole);
        (r.latest, r.whole, r.flying) = (tex.clone(), true, u32::from(tex.is_some()));
        r.loaded = Some(Loading { named: false, told: false, objects: 0, start: bytes[..l.row_prefix_len.min(bytes.len())].into() });
        let Some(handle) = self.books().insert(r) else { return HANDLE };
        let (Some(tex), Some(layout)) = (tex, layout) else {
            self.odd("a loaded texture with nothing to show", || format!("{} bytes of {key:x?}", l.size));
            return handle;
        };
        // (Its memory may go as soon as it is in its place: what waits is a copy.)
        if self.staged.fetch_add(bytes.len(), Relaxed) + bytes.len() <= STAGED {
            // Copy before locking so other loaders can take their next job during a large read.
            let held = (!stream_opt()).then(|| lock(&self.loads.0));
            let load = Load { handle, layout, bytes: Bytes::Kept(bytes.to_vec(), tex) };
            held.unwrap_or_else(|| lock(&self.loads.0)).push_back(load);
            self.loads.1.notify_one();
        } else {
            self.staged.fetch_sub(bytes.len(), Relaxed);
            self.load(handle, &tex, &layout, bytes);
        }
        handle
    }

    pub(super) fn is_loaded(&self, handle: u64) -> bool {
        self.books().get(handle).is_some_and(|r| r.loaded.is_some())
    }

    pub(super) fn field_names(&self, handle: u64, names: bool) {
        let mut books = self.books();
        if let Some(l) = books.get(handle).and_then(|r| r.loaded.as_mut()) {
            (l.named, l.told) = (names, true);
            let gone = self.unnamed(&mut books, handle);
            drop(books);
            drop(gone);
        }
    }

    pub(super) fn level_image(&self, handle: u64, level: u32) -> Option<CpuImage> {
        self.counts.images.fetch_add(1, Relaxed);
        {
            let _now = self.card.hurry(handle);
            self.wait(LOOK, || self.books().get(handle).is_none_or(|r| r.flying == 0));
        }
        let (tex, layout) = {
            let mut books = self.books();
            // (One with an object may be another by now: the title draws and copies into those.)
            let r = books.get(handle).filter(|r| r.loaded.as_ref().is_some_and(|l| l.objects == 0))?;
            (r.shown.clone()?, r.layout.clone()?)
        };
        Some(picture(&layout, level, self.card.read(&tex, &layout, level)?))
    }

    pub(super) fn memory_start(&self, handle: u64, bytes: usize) -> Result<Arc<[u8]>, String> {
        self.counts.starts.fetch_add(1, Relaxed);
        let mut books = self.books();
        let l = books.get(handle).and_then(|r| r.loaded.as_ref()).ok_or("no loaded texture")?;
        // (All that the title can reach of a texture this wide, or all there is.)
        if l.start.is_empty() && bytes > 0 { Err("nothing of its bytes is kept".into()) } else { Ok(l.start.clone()) }
    }

}

/// What the engine's objects of textures say ([`super::resources`]).
impl Files {
    /// It asks for one with a handle in the address's place, and describes the texture.
    pub(super) fn object_asked(&self, handle: u64, desc: &[u32; 14]) -> Asked {
        let mut books = self.books();
        let Some(r) = books.get(handle) else {
            drop(books);
            self.stale("an object", handle);
            return Asked::Nothing;
        };
        let Some(l) = r.loaded.as_mut() else { return Asked::Nothing };
        // (Whatever is in its gaps says nothing. How it lies in memory is left out where the title's own function made the description.)
        let same = (0..desc.len()).all(|i| matches!(i, 1 | 13) || desc[i] == r.key[i] || i == 11 && desc[i] == 0);
        if r.latest.is_none() || !same {
            self.odd("an object that is not like its texture", || format!("{handle:#x}: {desc:x?}, not {:x?}", r.key));
            return Asked::Refused;
        }
        l.objects += 1;
        self.counts.objects.fetch_add(1, Relaxed);
        Asked::Given
    }

    /// One of a handle is gone.
    pub(super) fn object_gone(&self, handle: u64) {
        let mut books = self.books();
        if let Some(l) = books.get(handle).and_then(|r| r.loaded.as_mut()) {
            l.objects = l.objects.saturating_sub(1);
            let gone = self.unnamed(&mut books, handle);
            drop(books);
            drop(gone);
        }
    }

    /// The title made one whose memory of its own begins at `address`, or has written all it wanted into the textures there.
    pub(super) fn memory_written(&self, address: u64) {
        self.memory_written_for(address, None);
    }

    fn memory_written_for(&self, address: u64, only: Option<u64>) -> bool {
        let mut told = Vec::new();
        let mut queued = false;
        self.books().for_plain(address, |handle, r| {
            if only.is_some_and(|wanted| wanted != handle) {
                return;
            }
            let Some(p) = r.own.as_mut() else { return };
            if only.is_some() && p.left {
                return;
            }
            self.counts.written.fetch_add(1, Relaxed);
            p.left = false;
            self.read_again(handle, r, false);
            queued = true;
            told.extend(r.slots.iter().map(|(&slot, &(turn, _))| (handle, slot, turn)));
        });
        if let Some(who) = self.tell.get().and_then(Weak::upgrade) {
            for (handle, slot, turn) in told {
                who.awaited(slot, turn, &|| self.books().get(handle).is_some_and(|r| r.flying > 0 && r.own.as_ref().is_none_or(Plain::awaited)));
            }
        }
        queued
    }

    /// One whose memory begins there is gone.
    pub(super) fn memory_left(&self, address: u64) {
        self.books().for_plain(address, |_, r| {
            if let Some(p) = r.own.as_mut() {
                (p.left, p.viewed) = (true, None);
            }
        });
    }
}

#[cfg(test)]
#[path = "files_tests.rs"]
pub(super) mod tests;

#[cfg(test)]
mod dma_tests {
    use super::super::files_card::upload_test_gpu;
    use super::super::files_tiles::tests::{described, painted};
    use super::*;

    fn small_image() -> (Key, Layout) {
        let mut key = described(3, 64, 64, 1, 1, 28);
        key[11] = 0;
        (key, tiles::layout(&key).unwrap())
    }

    fn queue(files: &Files, key: Key, bytes: &[u8]) -> u64 {
        files.hand_out_loaded(&Loaded { desc: key, memory: bytes.as_ptr() as usize, size: bytes.len() as u64, row_prefix_len: 32 })
    }

    fn lists(files: &Files) -> usize {
        let line = files.card.line();
        line.split_once(" lists copied").unwrap().0.split_whitespace().last().unwrap().parse().unwrap()
    }

    fn run_loads(files: &Files, batch: bool) -> usize {
        let (mut more, mut ready) = (Vec::with_capacity(LOAD_BATCH), Vec::with_capacity(LOAD_BATCH));
        let mut turns = 0;
        loop {
            let mut all = lock(&files.loads.0);
            let Some(l) = all.pop_front() else { break };
            if batch {
                take_neighbours(&l, &mut all, &mut more);
            }
            drop(all);
            files.lay_group(l, &mut more, &mut ready);
            turns += 1;
        }
        turns
    }

    #[test]
    fn queued_images_share_a_list_and_publish_only_after_the_fence() {
        let Some(gpu) = upload_test_gpu() else { return };
        let files = Files::new(&gpu.device).unwrap();
        let (key, layout) = small_image();
        let images: Vec<_> = (0..LOAD_BATCH).map(|n| {
            let (bytes, mut rows) = painted(&layout, n as u32);
            (queue(&files, key, &bytes), rows.remove(&(0, 0)).unwrap())
        }).collect();
        assert_eq!(run_loads(&files, dma_files_v2()), if dma_files_v2() { 1 } else { LOAD_BATCH });
        assert_eq!(files.staged.load(Relaxed), 0);
        assert_eq!(lists(&files), 0);
        for &(handle, _) in &images {
            assert!(matches!(files.seen(handle, None), Seen::Coming));
        }
        files.settle();
        assert_eq!(lists(&files), 1);
        for (handle, expected) in images {
            let tex = files.books().get(handle).unwrap().shown.clone().unwrap();
            assert_eq!(files.card.read(&tex, &layout, 0).unwrap(), expected);
        }
        assert!(gpu.complaints().is_empty());
    }

    #[test]
    fn batch_stops_before_mutable_memory_short_reads_and_the_byte_limit() {
        let Some(gpu) = upload_test_gpu() else { return };
        let files = Files::new(&gpu.device).unwrap();
        let (key, layout) = small_image();
        let bytes = vec![0; LOAD_BYTES / 2];
        let first = queue(&files, key, &bytes);
        let second = queue(&files, key, &bytes);
        let third = queue(&files, key, &bytes);
        let plain = files.plain(bytes.as_ptr() as u64, &key).unwrap();
        let short = queue(&files, key, &bytes[..layout.size as usize - 1]);
        let last = queue(&files, key, &bytes);
        let mut all = lock(&files.loads.0);
        let mut next = || {
            let head = all.pop_front().unwrap();
            let mut more = Vec::new();
            take_neighbours(&head, &mut all, &mut more);
            std::iter::once(head).chain(more).map(|l| l.handle).collect::<Vec<_>>()
        };
        assert_eq!(next(), [first, second]);
        for single in [third, plain, short, last] {
            assert_eq!(next(), [single]);
        }
    }

    #[test]
    fn racing_reads_reuse_only_an_identical_published_name_and_shape() {
        let Some(gpu) = upload_test_gpu() else { return };
        let files = Files::new(&gpu.device).unwrap();
        let (key, layout) = small_image();
        let (bytes, rows) = painted(&layout, 5);
        let begin = |desc, index, cpu_read| {
            let h = files.hand_out(&Range {
                kind: Kind::Whole, desc, first: 0, cpu_read, shifted: false, content: Some(Content { path: 9, index }),
            });
            assert!(files.wants_reads(h));
            let at = files.read_into(h, 0, bytes.len() as u64);
            files.issued(h);
            (h, at)
        };
        let finish = |(h, at): (u64, *mut u8)| {
            let Landing::Texture(b, 0) = files.landing(at as usize, bytes.len()) else { panic!("missing read") };
            // SAFETY: this is the complete buffer just reserved by begin.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at, bytes.len()) };
            files.bytes_landed(&b, 0, bytes.len(), true);
            files.settle();
            files.books().get(h).unwrap().shown.clone().unwrap()
        };
        let a = begin(key, 1, false);
        let b = begin(key, 1, false);
        let cpu = begin(key, 1, true);
        let other = begin(key, 2, false);
        let mut different = key;
        different[8] = 87;
        let shape = begin(different, 1, false);
        let original = finish(a);
        files.release(a.0);
        let hit = finish(b);
        assert_eq!(Arc::ptr_eq(&original, &hit), dma_files_v2());
        assert_eq!(lists(&files), if dma_files_v2() { 1 } else { 2 });
        assert_eq!(files.counts.laid.load(Relaxed), layout.size * if dma_files_v2() { 1 } else { 2 });
        for separate in [cpu, other, shape] {
            assert!(!Arc::ptr_eq(&hit, &finish(separate)));
        }
        assert_eq!(files.counts.reused.load(Relaxed), u64::from(dma_files_v2()));
        assert_eq!(files.card.read(&hit, &layout, 0).unwrap(), rows[&(0, 0)]);
        assert!(files.cpu_image(cpu.0).is_some());
        files.release(b.0);
        assert!(files.books().store.kept_bytes > 0);
    }

    #[test]
    fn a_truncated_or_failed_read_does_not_reuse_a_late_hit() {
        let Some(gpu) = upload_test_gpu() else { return };
        let files = Files::new(&gpu.device).unwrap();
        let (key, layout) = small_image();
        let range = Range {
            kind: Kind::Whole, desc: key, first: 0, cpu_read: false, shifted: false, content: Some(Content { path: 9, index: 1 }),
        };
        let handles = [(); 3].map(|()| files.hand_out(&range));
        for (h, bytes, ok) in [(handles[0], layout.size, true), (handles[1], 1, true), (handles[2], layout.size, false)] {
            let at = files.read_into(h, 0, bytes) as usize;
            files.issued(h);
            let Landing::Texture(b, 0) = files.landing(at, bytes as usize) else { panic!("missing read") };
            files.bytes_landed(&b, 0, bytes as usize, ok);
            files.settle();
            assert_eq!(files.books().get(h).unwrap().shown.is_some(), h == handles[0]);
        }
        assert_eq!(files.counts.reused.load(Relaxed), 0);
        assert_eq!(lists(&files), 1);
    }

    #[test]
    fn borrowed_partial_ranges_match_every_tile_and_cut() {
        let key = described(3, 1024, 1024, 1, 11, 98);
        let l = tiles::layout(&key).unwrap();
        let bytes = vec![0; l.size as usize];
        for first in 1..l.desc.mips {
            for end in first + 1..=l.desc.mips {
                let from = tiles::place(&l, end - 1, 0).0;
                let to = tiles::place(&l, first, 0).1;
                for (a, b) in [(from, to), (from + 1, to), (from, to - 1)] {
                    let read = Read { image: &l, shift: 0, offset: a, bytes: &bytes[a as usize..b as usize] };
                    let (plan, partly) = read_pieces(&read, (first, end), true);
                    assert_eq!((plan.to_vec(), partly), read.pieces((first, end)));
                    if dma_files_v2() && !partly && plan.len() == (end - first) as usize {
                        assert!(matches!(plan, Cow::Borrowed(_)));
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "D3D12 WARP microbenchmark of a concurrent load producer and copy worker"]
    fn bench_dma_files() {
        let gpu = upload_test_gpu().expect("WARP");
        let (key, layout) = small_image();
        const N: usize = 512;
        let inputs: Vec<_> = (0..16).map(|seed| painted(&layout, seed).0).collect();
        for batch in [false, true, true, false].into_iter().cycle().take(24) {
            let files = Files::new(&gpu.device).unwrap();
            for n in 0..N {
                queue(&files, key, &inputs[n % inputs.len()]);
            }
            let start = std::sync::Barrier::new(2);
            let (turns, elapsed) = std::thread::scope(|scope| {
                let copy = scope.spawn(|| {
                    let mut worker = Worker::default();
                    start.wait();
                    let began = Instant::now();
                    loop {
                        worker.turn(&files.card, &mut |d| files.done(d));
                        if *lock(&files.done.0) == N as u64 {
                            break;
                        }
                        assert!(began.elapsed() < Duration::from_secs(10), "upload did not complete");
                        worker.wait(&files.card);
                    }
                });
                start.wait();
                let began = Instant::now();
                let turns = run_loads(&files, batch);
                copy.join().unwrap();
                (turns, began.elapsed())
            });
            assert_eq!(files.staged.load(Relaxed), 0);
            assert_eq!(files.counts.shown.load(Relaxed), N as u64);
            assert_eq!(files.counts.laid.load(Relaxed), N as u64 * layout.size);
            println!("batch={batch} images={N} turns={turns} lists={} us={}", lists(&files), elapsed.as_micros());
        }
        assert!(gpu.complaints().is_empty());
    }
}

#[cfg(test)]
mod scheduling_tests {
    use super::super::files_tiles::tests::described;
    use super::*;

    fn change(new: (u32, u32)) -> Change {
        Change {
            id: 1,
            first: new.0,
            new,
            tex: None,
            open: 1,
            issued: true,
            through: new.0,
            done: BTreeSet::new(),
            uploads: Vec::new(),
            name: None,
            found: false,
            since: None,
        }
    }

    #[test]
    fn sequential_then_gapped_arrivals_count_overlaps_once() {
        let (mut old, mut fast) = (Landed::default(), Landed::default());
        for (a, b) in [(0, 4), (0, 4), (2, 6), (6, 8), (12, 15), (20, 24), (3, 13), (10, 21), (0, 24)] {
            old.receive(a, b, false);
            fast.receive(a, b, true);
            assert_eq!(fast.bytes, old.bytes);
            if b <= 8 {
                assert!(fast.pieces.is_empty());
            }
        }
        assert_eq!(fast.pieces, old.pieces);
    }

    #[test]
    fn schedules_match_tile_coverage_and_failed_parts() {
        for (dim, slices) in [(3, 1), (3, 6), (3, 3), (4, 4)] {
            let key = described(dim, 128, 128, slices, 8, 28);
            let layout = tiles::layout(&key).unwrap();
            let bytes = vec![0; layout.size as usize];
            for shift in [0, 2] {
                let shifted = tiles::from_level(&key, shift).unwrap();
                for offset in [0, 1] {
                    let read = Read { bytes: &bytes[offset..shifted.size as usize], offset: offset as u64, image: &shifted, shift };
                    for range in [(0, 8), (1, 5), (4, 4), (6, 12), (10, 11)] {
                        let (old, partly) = read.pieces(range);
                        let (plan, cut) = read_pieces(&read, range, true);
                        assert_eq!((&*plan, cut), (&old[..], partly));
                    }
                }
            }
            let read = Read { bytes: &bytes, offset: 0, image: &layout, shift: 0 };
            let (mut done, _) = read.pieces((0, 8));
            while !done.is_empty() {
                assert_eq!(missing_pieces(&layout, &done, true), missing_pieces(&layout, &done, false));
                done.remove(done.len() / 2);
            }
            assert_eq!(missing_pieces(&layout, &[], true).len(), 8 * tiles::slices(&layout) as usize);
        }
    }

    #[test]
    fn partial_and_full_mip_promotions_in_either_order() {
        let short = (2, 4);
        let long = (2, 6);
        let pieces: Vec<_> = (2..6).flat_map(|m| (0..6).map(move |s| (m, s))).collect();
        for order in [[0, 1, 2], [1, 0, 2], [2, 1, 0]] {
            let (mut fast, mut old) = (change(short), change(short));
            let reads = [(short, &pieces[..12]), (long, &pieces[11..23]), (long, &pieces[23..])];
            for i in order {
                let (new, done) = reads[i];
                fast.laid(new, 6, done.to_vec(), true);
                old.laid(new, 6, done.to_vec(), false);
                for end in 3..=6 {
                    assert_eq!(fast.covers((2, end), 6), old.covers((2, end), 6));
                }
            }
            assert!(fast.covers(long, 6));
            fast.laid(long, 6, pieces.clone(), true);
            assert_eq!(fast.through, 6);
        }
    }

    #[test]
    fn plain_load_defers_construction_and_keeps_unchanged_pixels() {
        let Some(gpu) = super::super::files_card::upload_test_gpu() else { return };
        let files = Files::new(&gpu.device).unwrap();
        let key = described(3, 64, 64, 1, 1, 28);
        let bytes = vec![7u8; tiles::layout(&key).unwrap().size as usize];
        let at = bytes.as_ptr() as u64;
        let handle = files.plain(at, &key).unwrap();
        files.settle();
        let old = files.books().get(handle).unwrap().shown.clone().unwrap();
        files.memory_written(at);
        let load = lock(&files.loads.0).pop_front().unwrap();
        assert_eq!(matches!(load.bytes, Bytes::At(_, None)), files_opt());
        files.lay(&load);
        assert_eq!(files.counts.same.load(Relaxed), 1);
        assert_eq!(files.counts.shown.load(Relaxed), 1);
        let mut books = files.books();
        let r = books.get(handle).unwrap();
        assert_eq!(r.flying, 0);
        assert!(Arc::ptr_eq(&old, r.shown.as_ref().unwrap()));
        std::hint::black_box(bytes);
    }

    #[test]
    #[ignore = "CPU microbenchmark of title write scheduling, excluding memory copy and checksum"]
    fn bench_plain_queue() {
        let Some(gpu) = super::super::files_card::upload_test_gpu() else { return };
        let files = Files::new(&gpu.device).unwrap();
        let key = described(3, 64, 64, 1, 1, 28);
        let bytes = vec![7u8; tiles::layout(&key).unwrap().size as usize];
        let at = bytes.as_ptr() as u64;
        let handle = files.plain(at, &key).unwrap();
        files.settle();
        // Model the unchanged result of load_plain without timing ReadProcessMemory or sum.
        let mut samples = Vec::new();
        for _ in 0..9 {
            let start = Instant::now();
            for _ in 0..40_000 {
                files.memory_written(at);
                let load = lock(&files.loads.0).pop_front().unwrap();
                files.arrive(load.handle, None, None);
            }
            samples.push(start.elapsed().as_secs_f64() * 1e9 / 40_000.0);
        }
        samples.sort_by(f64::total_cmp);
        assert_eq!(files.books().get(handle).unwrap().flying, 0);
        std::hint::black_box(bytes);
        println!("files_opt={}, median ns/write: {:.1}", files_opt(), samples[4]);
    }

    #[test]
    #[ignore = "CPU microbenchmark of read and mip bookkeeping, excluding detile and D3D12"]
    fn bench_file_scheduling() {
        use std::hint::black_box;
        const N: u32 = 40_000;
        for slices in [1, 6] {
            let layout = tiles::layout(&described(3, 256, 256, slices, 9, 98)).unwrap();
            let bytes = vec![0; layout.size as usize];
            let read = Read { bytes: &bytes, offset: 0, image: &layout, shift: 0 };
            let run = |fast: bool| {
                let start = Instant::now();
                let mut count = 0;
                for i in 0..N {
                    let new = (i % 5, 9);
                    let (plan, cut) = read_pieces(black_box(&read), new, fast);
                    let done = black_box(plan.to_vec()); // successful Card::lay
                    if i % 5 == 0 {
                        count += missing_pieces(&layout, &done, fast).len();
                    } else {
                        let mut landed = Landed::default();
                        landed.receive(0, black_box(bytes.len()), fast);
                        count += black_box(landed.bytes);
                        let mut c = change(new);
                        c.laid(new, slices, done, fast);
                        count += usize::from(c.covers(new, slices));
                    }
                    count += usize::from(cut) + plan.len();
                }
                (start.elapsed(), count)
            };
            let expected = run(false).1;
            assert_eq!(run(true).1, expected);
            let mut samples = [Vec::new(), Vec::new()];
            for fast in [false, true, true, false].repeat(3) {
                let (time, count) = run(black_box(fast));
                assert_eq!(count, expected);
                samples[fast as usize].push(time.as_secs_f64() * 1e9 / f64::from(N));
            }
            let [old, fast] = samples.map(|mut ns| {
                ns.sort_by(f64::total_cmp);
                (ns[2] + ns[3]) / 2.0
            });
            println!("{slices} slices, {N} reads/sample, median ns/read: original {old:.1}, optimized {fast:.1}");
        }
    }
}

#[cfg(test)]
mod pressure_tests {
    use super::super::files_tiles::tests::described;
    use super::super::testgpu::Gpu;
    use super::*;

    #[test]
    fn only_free_bytes_above_the_fragmentation_floor_count_towards_reserve() {
        assert_eq!(reclaimable(1024, 48, true), 0);
        assert_eq!(reclaimable(1024, 128, true), 64);
        assert_eq!(reclaimable(1024, 128, false), 128);
        assert_eq!([reserve(12 << 30, false), reserve(12 << 30, true)], [1024 << 20, 1536 << 20]);
        let small = if limit::trims().tune_8gb { [768 << 20, 1024 << 20] } else { [(8u64 << 30) / 7, 1536 << 20] };
        assert_eq!([false, true].map(|fg| kept_reserve(8 << 30, fg)), small);
        assert_eq!(kept_reserve(16 << 30, true), KEPT_RESERVE_MAX);
        assert_eq!(kept_reserve(16 << 30, false), KEPT_RESERVE_MAX);
    }

    #[test]
    fn nonlocal_heaps_do_not_consume_the_tuned_local_texture_allowance() {
        const MIB: u64 = 1 << 20;
        let budget = Some((7400 * MIB, 6323 * MIB));
        let cap = |beside, manual| kept_most(budget, 0, 0, beside, manual);
        assert_eq!(KEPT_CAP_GUARDED, 256 * MIB);
        if limit::trims().tune_8gb {
            assert_eq!(cap(0, None), KEPT_CAP_GUARDED);
            assert_eq!(cap(2500 * MIB, None), KEPT_CAP_GUARDED);
            assert_eq!(cap(2500 * MIB, Some("128")), 128 * MIB);
            assert_eq!(cap(2500 * MIB, Some("512")), (1077 - 768) * MIB);
        } else {
            assert_eq!(cap(2500 * MIB, None), 0);
        }
        assert_eq!(kept_most(Some((7400 * MIB, 7401 * MIB)), 0, 0, 0, None), 0);
    }

    #[test]
    fn only_calm_eight_gib_budgets_get_the_larger_recycle_cache() {
        const MIB: u64 = 1 << 20;
        let warm = if limit::trims().tune_8gb { 384 * MIB } else { 256 * MIB };
        for trim in [true, false] {
            let cap = |short, pressure, manual| {
                Recycle { pressure, short, trim }.limit(Some((8 << 30, 5 << 30)), 0, 0, 0, manual)
            };
            assert_eq!(cap(false, Pressure::Small, None), warm);
            assert_eq!(cap(false, Pressure::Small, Some("bad")), warm);
            assert_eq!(cap(true, Pressure::Small, None), 256 * MIB);
            assert_eq!(cap(false, Pressure::Tight, None), 256 * MIB);
            assert_eq!(cap(true, Pressure::Tight, None), 256 * MIB);
            assert_eq!(cap(false, Pressure::Small, Some("128")), 128 * MIB);
            assert_eq!(cap(false, Pressure::Small, Some("512")), 512 * MIB);
        }
        if limit::trims().tune_8gb {
            let calm = Recycle { pressure: Pressure::Small, short: false, trim: true };
            // The reserve leaves only 309 MiB available, even with a 384 MiB ceiling.
            assert_eq!(calm.limit(Some((7400 * MIB, 6323 * MIB)), 0, 0, 2500 * MIB, None), 309 * MIB);
        }
    }

    #[test]
    fn recycled_mips_keep_a_warm_cache_on_middle_cards_and_low_headroom() {
        const MIB: u64 = 1 << 20;
        let cap = |gib: u64, free: u64, manual, trim| {
            let room = gib << 30;
            let budget = Some((room, room - free));
            Recycle { pressure: Pressure::sample(room, room - free, false, false).0, short: false, trim }
                .limit_by(budget, 0, 2048 * MIB, 0, manual, false)
        };
        assert_eq!(cap(8, 3 << 30, None, true), if limit::trims().tune_8gb { KEPT_CAP_SMALL } else { KEPT_CAP_GUARDED });
        for gib in [10, 11, 12] {
            assert_eq!(cap(gib, 3 << 30, None, true), 320 * MIB);
            assert_eq!(cap(gib, 3 << 30, None, false), KEPT_CAP_MIDDLE);
            assert_eq!(cap(gib, 3 << 30, Some("512"), true), 512 * MIB);
        }
        for gib in [16, 24] {
            assert_eq!(cap(gib, 2560 * MIB - 1, None, true), 320 * MIB);
            assert_eq!(cap(gib, 2560 * MIB, None, true), kept_ceiling(Some(gib << 30), None));
        }
        assert_eq!(Recycle { pressure: Pressure::Normal, short: false, trim: true }.limit(None, 0, 0, 0, None), UNTOLD);
    }

    #[test]
    fn what_is_kept_goes_by_the_room_without_itself() {
        const MIB: u64 = 1 << 20;
        // `free`: of the card's memory, with `kept` of textures nobody shows on it.
        let cap = |gib: u64, free: u64, kept: u64, manual, trim, by_room| {
            let room = gib << 30;
            let budget = Some((room, room - free));
            Recycle { pressure: Pressure::sample(room, room - free, false, false).0, short: false, trim }
                .limit_by(budget, 0, kept, 0, manual, by_room)
        };
        for gib in [16, 24] {
            // With nothing kept yet: as much as leaves 2,560 MiB free, 320 MiB at the least and 1,536 at the most.
            assert_eq!(cap(gib, 2560 * MIB, 0, None, true, true), KEPT_CAP_TRIM);
            assert_eq!(cap(gib, 3000 * MIB, 0, None, true, true), 440 * MIB);
            assert_eq!(cap(gib, 3328 * MIB, 0, None, true, true), KEPT_CAP_MIDDLE);
            assert_eq!(cap(gib, 3727 * MIB, 0, None, true, true), 1167 * MIB);
            assert_eq!(cap(gib, 6 << 30, 0, None, true, true), KEPT_CAP_LARGE);
            // What is kept does not count against itself: the same room gives the same answer whatever is kept of it, where
            // the fixed rule went from its cap to 320 MiB and back.
            for kept in [0, 320, 440, 768] {
                assert_eq!(cap(gib, (3000 - kept) * MIB, kept * MIB, None, true, true), 440 * MIB, "{gib} GiB, {kept} MiB kept");
            }
            assert_eq!(cap(gib, 6 << 30, 0, None, true, false), kept_ceiling(Some(gib << 30), None));
            assert_eq!(cap(gib, (3000 - 768) * MIB, 768 * MIB, None, true, false), KEPT_CAP_TRIM);
            // A cap of the player's, and a renderer told not to trim, are as they were.
            assert_eq!(cap(gib, 6 << 30, 0, Some("512"), true, true), 512 * MIB);
            assert_eq!(cap(gib, 6 << 30, 0, None, false, true), kept_ceiling(Some(gib << 30), None));
        }
        // Small cards keep their own rules.
        for gib in [10, 11, 12] {
            assert_eq!(cap(gib, 6 << 30, 0, None, true, true), KEPT_CAP_TRIM);
        }
        // The reserve for the driver, ray tracing and frame generation still bounds it: 2 GiB of 16.
        let room = 16u64 << 30;
        let calm = Recycle { pressure: Pressure::Normal, short: false, trim: true };
        assert_eq!(calm.limit_by(Some((room, room - 4096 * MIB)), 0, 0, 3000 * MIB, None, true), 0);
        assert_eq!(kept_fitting(14_210 * MIB, 11_300 * MIB, 742 * MIB), (14_210 - 11_300 + 742 - 2560) * MIB);
    }

    #[test]
    fn a_card_with_room_keeps_more_only_when_asked() {
        const MIB: u64 = 1 << 20;
        // `free`: of the card's memory, with 2,048 MiB of textures nobody shows on it.
        let cap = |gib: u64, free: u64, manual, pressure, short, trim, roomy| {
            let room = gib << 30;
            Recycle { pressure, short, trim }.limit_as(Some((room, room - free)), 0, 2048 * MIB, 0, manual, true, roomy)
        };
        for gib in [10, 11, 12, 16, 24] {
            // Asked for, and with room: 2,560 MiB, whether the renderer trims or not.
            assert_eq!(cap(gib, 3 << 30, None, Pressure::Normal, false, true, true), KEPT_CAP_ROOMY);
            assert_eq!(cap(gib, 3 << 30, None, Pressure::Normal, false, false, true), KEPT_CAP_ROOMY);
            // Not asked for: as it was, by the card's room ([`kept_by_room`]) or by its size.
            for by_room in [true, false] {
                let calm = Recycle { pressure: Pressure::Normal, short: false, trim: true };
                let budget = Some((gib << 30, (gib << 30) - (3 << 30)));
                let was = calm.limit_as(budget, 0, 2048 * MIB, 0, None, by_room, false);
                assert_eq!(was, calm.limit_by(budget, 0, 2048 * MIB, 0, None, by_room));
                assert!(if gib <= 12 { was == KEPT_CAP_TRIM } else { was <= KEPT_CAP_LARGE }, "{gib} GiB: {was}");
            }
            // A cap of the player's, a tight card and a short one are as they were.
            assert_eq!(cap(gib, 3 << 30, Some("512"), Pressure::Normal, false, true, true), 512 * MIB);
            for (pressure, short) in [(Pressure::Tight, false), (Pressure::Normal, true)] {
                assert_eq!(cap(gib, 3 << 30, None, pressure, short, true, true), cap(gib, 3 << 30, None, pressure, short, true, false));
            }
        }
        // What everybody else is left bounds it: with 1 GiB free and nothing kept yet, nothing more may stay on a card of 12 GiB.
        let calm = Recycle { pressure: Pressure::Normal, short: false, trim: true };
        assert_eq!(calm.limit_as(Some((12 << 30, 11 << 30)), 0, 0, 0, None, true, true), 0);
        // Windows gives a card of 12 GB 11,345 MiB. A seventh of that stays free, so with 4 GiB free and nothing kept, 2,476 MiB may stay.
        assert_eq!(calm.limit_as(Some((11_345 * MIB, 7249 * MIB)), 0, 0, 0, None, true, true), 11_345 * MIB - 11_345 * MIB / 7 - 7249 * MIB);
        // Smaller cards keep their own rules.
        for gib in [6, 8, 9] {
            assert_eq!(cap(gib, 3 << 30, None, Pressure::Normal, false, true, true), cap(gib, 3 << 30, None, Pressure::Normal, false, true, false));
        }
    }

    #[test]
    fn fragmented_heaps_cannot_cover_new_allocations_during_a_burst() {
        const MIB: u64 = 1 << 20;
        let eight = 8192 * MIB;
        let cap = |free: u64, was_short, enabled| {
            let used = eight - free * MIB;
            let budget = Some((eight, used));
            let (pressure, short) = Pressure::sample(eight, used, was_short, false);
            let ordinary = Recycle { pressure, short, trim: true }.limit(budget, 1600 * MIB, KEPT_CAP_SMALL, 0, None);
            under_pressure(ordinary, budget, pressure, enabled)
        };
        let calm = if limit::trims().tune_8gb { KEPT_CAP_SMALL } else { KEPT_CAP_GUARDED };
        assert_eq!(cap(2048, false, true), calm);
        assert_eq!(cap(1536, false, true), calm);
        if limit::trims().tune_8gb {
            assert_eq!(cap(1077, false, true), KEPT_CAP_SMALL);
            assert_eq!(cap(896, false, true), KEPT_CAP_SMALL);
            assert_eq!(cap(896, true, true), 64 * MIB);
            assert_eq!(cap(767, true, true), 0);
        } else {
            assert_eq!(cap(1280, false, true), 128 * MIB);
            assert_eq!(cap(1024, false, true), 0);
        }
        assert_eq!(cap(512, true, true), 0);
        assert_eq!(cap(512, true, false), KEPT_CAP_GUARDED);
        assert_eq!(under_pressure(32 * MIB, Some((eight, eight - 1280 * MIB)), Pressure::Tight, true), 32 * MIB);
        assert_eq!(under_pressure(UNTOLD, None, Pressure::Normal, true), UNTOLD);
        let dry = Some((14_808 * MIB, 11_147 * MIB));
        assert_eq!(under_pressure(kept_most(dry, 0, KEPT_CAP_MIDDLE, 0, None), dry, Pressure::Normal, true), KEPT_CAP_MIDDLE);
        assert_eq!(under_pressure(KEPT_CAP_MIDDLE, Some((16 << 30, (15 << 30) + 1)), Pressure::Tight, true), 0);
    }

    #[test]
    fn shifted_layouts_reuse_only_the_same_description_and_first_level() {
        let Some(gpu) = Gpu::get() else { return };
        let files = Files::new(&gpu.device).unwrap();
        let key = described(3, 256, 256, 6, 9, 95);
        let full = files.layout(&key).unwrap();
        let smaller = files.layout_at(&key, 2).unwrap();
        let again = files.layout_at(&key, 2).unwrap();
        assert_eq!(Arc::ptr_eq(&smaller, &again), stream_opt());
        assert_eq!((full.desc.width, smaller.desc.width, smaller.desc.mips), (256, 64, 7));
        assert_eq!(files.layout_at(&key, 1).unwrap().desc.width, 128);
        assert!(files.layout_at(&key, 10).is_none());
        assert!(Arc::ptr_eq(&full, &files.layout(&key).unwrap()));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    fn drain_uploads(files: &Files, worker: &mut Worker) {
        loop {
            worker.turn(&files.card, &mut |d| files.done(d));
            if worker.idle(&files.card) {
                break;
            }
            worker.wait(&files.card);
        }
    }

    fn failed_upload_keeps_the_shown_record(newer: bool) {
        let Some(gpu) = super::super::files_card::upload_test_gpu() else {
            eprintln!("skipped: no D3D12 WARP device for the files publication test");
            return;
        };
        let files = Files::new(&gpu.device).unwrap();
        let mut worker = Worker::default();
        let key = described(3, 64, 64, 1, 1, 28);
        let layout = files.layout(&key).unwrap();
        let make = || Tex::new(&files.card, &key, &layout, 0);
        let shown = make();
        let bad = make();
        let next = make();
        let bad_name = Name { path: 7, index: 5, first: 0 };
        let next_name = Name { path: 7, index: 6, first: 0 };
        let handle = {
            let mut books = files.books();
            let mut r = Record::new(key, Some(layout.clone()), Kind::InPlace);
            r.latest = Some(shown.clone());
            r.whole = true;
            r.flying = 1;
            books.insert(r).unwrap()
        };
        let send = |into: Arc<Tex>| {
            let upload = files.card.blank(&into, &layout, &[(0, 0)]).unwrap();
            files.card.send(Job { handle, into, uploads: vec![upload], kept: None, since: Instant::now() });
        };
        send(shown.clone());
        drain_uploads(&files, &mut worker);
        let completed = *lock(&files.done.0);
        let shown_count = files.counts.shown.load(Relaxed);
        {
            let mut books = files.books();
            assert!(books.get(handle).unwrap().shown.as_ref().is_some_and(|t| Arc::ptr_eq(t, &shown)));
            assert!(books.store.enter(bad_name, key, &bad));
            if newer {
                // Another change may have let go of the producer before the worker knew it had failed.
                assert!(bad.there().is_some());
                books.store.leave(bad_name, &bad);
                assert!(books.store.kept_bytes > 0);
                assert!(books.store.enter(next_name, key, &next));
            }
            let r = books.get(handle).unwrap();
            r.latest = Some(if newer { next.clone() } else { bad.clone() });
            r.name = Some(if newer { next_name } else { bad_name });
            r.target = 0;
            r.whole = true;
            r.flying = if newer { 2 } else { 1 };
        }
        worker.fail_recording(true);
        send(bad.clone());
        drain_uploads(&files, &mut worker);
        assert_eq!(*lock(&files.done.0), completed + 1, "the waiter is notified once");
        assert_eq!(files.counts.shown.load(Relaxed), shown_count, "a failed upload is not shown");
        {
            let mut books = files.books();
            assert!(books.store.find(bad_name, &key).is_none(), "the failed texture cannot be a cache hit");
            assert_eq!(books.store.kept_bytes, 0, "a failed cached allocation is not kept");
            let r = books.get(handle).unwrap();
            assert!(r.shown.as_ref().is_some_and(|t| Arc::ptr_eq(t, &shown)), "the last valid image remains");
            assert_eq!(r.came, 2);
            assert_eq!(r.flying, u32::from(newer));
            if newer {
                assert!(r.latest.as_ref().is_some_and(|t| Arc::ptr_eq(t, &next)));
                assert!(r.name == Some(next_name));
            } else {
                assert!(r.latest.is_none() && r.name.is_none() && !r.whole);
                assert_eq!(r.brings(0), (0, r.mips()), "the next request cannot assume the failed levels");
            }
        }
        if newer {
            send(next.clone());
            drain_uploads(&files, &mut worker);
            let mut books = files.books();
            let r = books.get(handle).unwrap();
            assert_eq!(r.flying, 0);
            assert!(r.shown.as_ref().is_some_and(|t| Arc::ptr_eq(t, &next)));
            assert_eq!(*lock(&files.done.0), completed + 2);
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
        println!("tested failed files publication with newer={newer}");
    }

    #[test]
    fn failed_upload_completes_the_handle_without_replacing_its_texture() {
        failed_upload_keeps_the_shown_record(false);
    }

    #[test]
    fn failed_upload_does_not_clear_a_newer_in_flight_texture() {
        failed_upload_keeps_the_shown_record(true);
    }

    #[test]
    fn release_before_upload_is_charged_once_and_reuse_is_safe() {
        let Some(gpu) = Gpu::get() else { return };
        let card = Card::new(&gpu.device).unwrap();
        let key = described(3, 256, 256, 1, 9, 98);
        let layout = tiles::layout(&key).unwrap();
        let name = Name { path: 7, index: 5, first: 0 };
        let tex = Tex::new(&card, &key, &layout, 0);
        let mut store = Store::default();
        assert!(store.enter(name, key, &tex));
        // Released before the copy worker allocates it: dropped from the cache instead of staying at 0 bytes.
        store.leave(name, &tex);
        store.charge_pending();
        assert_eq!((store.kept_bytes, store.pending.len()), (0, 0));
        assert!(store.find(name, &key).is_none());
        // Once allocated on the card, leaving caches it with its real byte size and trim(0) evicts it safely.
        assert!(store.enter(name, key, &tex));
        let made = tex.there().unwrap();
        store.leave(name, &tex);
        assert!(tex.bytes() > 0);
        assert_eq!((store.kept_bytes, store.pending.len()), (tex.bytes(), 0));
        assert!(store.find(name, &key).is_some());
        assert_eq!((store.kept_bytes, store.trim(0)), (0, 0));
        store.leave(name, &tex);
        assert_eq!(store.trim(0), 1);
        assert!(Arc::ptr_eq(&made, &tex.there().unwrap()), "an upload or a view still owns the resource");
        let later = Tex::new(&card, &key, &layout, 0);
        assert!(store.enter(name, key, &later));
        store.leave(name, &later);
        assert_eq!(store.trim(0), 0, "an unallocated texture was already removed on leave");
        store.charge_pending();
        assert!(store.pending.is_empty());
    }

    fn sum_original(bytes: &[u8]) -> u64 {
        const ODD: u64 = 0x9e37_79b9_7f4a_7c15;
        let mix = |s: u64, w: &[u8]| (s ^ u64::from_le_bytes(w.try_into().expect("eight"))).wrapping_mul(ODD).rotate_left(29);
        let mut s = [bytes.len() as u64, 1, 2, 3];
        let mut rows = bytes.chunks_exact(32);
        for row in &mut rows {
            for (s, w) in s.iter_mut().zip(row.chunks_exact(8)) {
                *s = mix(*s, w);
            }
        }
        let mut last = [0; 32];
        last[..rows.remainder().len()].copy_from_slice(rows.remainder());
        for (s, w) in s.iter_mut().zip(last.chunks_exact(8)) {
            *s = mix(*s, w);
        }
        s.iter().fold(0, |all, s| mix(all, &s.to_le_bytes()))
    }

    #[test]
    fn sum_detects_single_bit_and_length_changes() {
        let has_aes = std::arch::is_x86_feature_detected!("aes");
        #[cfg(target_arch = "x86_64")]
        let has_vaes = has_aes && std::arch::is_x86_feature_detected!("avx512f") && std::arch::is_x86_feature_detected!("vaes");
        for len in [0usize, 1, 7, 8, 31, 32, 33, 63, 64, 65, 127, 128, 131, 255, 256, 257, 511, 512, 513, 4096] {
            let mut data = vec![0u8; len];
            for (i, b) in data.iter_mut().enumerate() {
                *b = ((i * 37) ^ (i >> 3) ^ 0x5a) as u8;
            }
            let scalar = sum_scalar(&data);
            assert_eq!(scalar, sum_original(&data), "sum_scalar parity at len={len}");
            assert_eq!(scalar, sum_scalar(&data), "sum_scalar repeatable at len={len}");
            if has_aes {
                let aes = unsafe { sum_aes(&data) };
                assert_eq!(aes, unsafe { sum_aes(&data) }, "sum_aes repeatable at len={len}");
            }
            #[cfg(target_arch = "x86_64")]
            if has_vaes {
                let vaes = unsafe { sum_vaes512(&data) };
                assert_eq!(vaes, unsafe { sum_vaes512(&data) }, "sum_vaes512 repeatable at len={len}");
            }
        }
        let mut buf = vec![0u8; 523];
        for (i, b) in buf.iter_mut().enumerate() {
            *b = ((i * 53) + 11) as u8;
        }
        let base_scalar = sum_scalar(&buf);
        let base_aes = has_aes.then(|| unsafe { sum_aes(&buf) });
        #[cfg(target_arch = "x86_64")]
        let base_vaes = has_vaes.then(|| unsafe { sum_vaes512(&buf) });
        for i in 0..buf.len() {
            for bit in 0..8 {
                buf[i] ^= 1 << bit;
                assert_ne!(sum_scalar(&buf), base_scalar, "scalar missed flip at byte={i} bit={bit}");
                if let Some(base) = base_aes {
                    assert_ne!(unsafe { sum_aes(&buf) }, base, "aes missed flip at byte={i} bit={bit}");
                }
                #[cfg(target_arch = "x86_64")]
                if let Some(base) = base_vaes {
                    assert_ne!(unsafe { sum_vaes512(&buf) }, base, "vaes512 missed flip at byte={i} bit={bit}");
                }
                buf[i] ^= 1 << bit;
            }
        }
        let zero_lens = [0usize, 1, 31, 32, 63, 64, 65, 127, 128, 129, 255, 256, 257, 511, 512, 513];
        let mut seen_scalar = BTreeSet::new();
        let mut seen_aes = BTreeSet::new();
        #[cfg(target_arch = "x86_64")]
        let mut seen_vaes = BTreeSet::new();
        for len in zero_lens {
            let zeros = vec![0u8; len];
            assert!(seen_scalar.insert(sum_scalar(&zeros)), "scalar length collision at len={len}");
            if has_aes {
                assert!(seen_aes.insert(unsafe { sum_aes(&zeros) }), "aes length collision at len={len}");
            }
            #[cfg(target_arch = "x86_64")]
            if has_vaes {
                assert!(seen_vaes.insert(unsafe { sum_vaes512(&zeros) }), "vaes512 length collision at len={len}");
            }
        }
        #[cfg(target_arch = "x86_64")]
        if has_vaes {
            let base_buf: Vec<u8> = (0..1024).map(|i| ((i * 29) ^ (i >> 2) ^ 0x3c) as u8).collect();
            let base = unsafe { sum_vaes512(&base_buf) };
            for blk in [16usize, 64, 256] {
                let mut swapped = base_buf.clone();
                for i in 0..blk {
                    swapped.swap(i, blk + i);
                }
                assert_ne!(unsafe { sum_vaes512(&swapped) }, base, "vaes512 missed {blk}B block swap");
            }
        }
    }

    #[test]
    fn with_copy_reads_without_zeroing_and_handles_alternating_sizes_and_failures() {
        let make = |n: usize, seed: u8| -> Vec<u8> {
            (0..n).map(|i| seed.wrapping_add((i.wrapping_mul(31) ^ (i >> 5)) as u8)).collect()
        };
        let buffers = [
            make(64, 1),
            make(128 << 10, 2),
            make(32, 3),
            make(256 << 10, 4),
            Vec::new(),
        ];
        for src in &buffers {
            let addr = src.as_ptr() as u64;
            let got = with_copy(addr, src.len(), |res| {
                let (h, bytes) = res.expect("valid read");
                assert_eq!(bytes, &src[..]);
                h
            });
            assert_eq!(got, sum(src));
        }
        // Invalid address returns None and leaves thread-local COPY usable.
        let bad = with_copy(0x1000, 4096, |res| res.is_none());
        assert!(bad, "invalid ReadProcessMemory should return None");
        let after = make(1024, 9);
        let got_after = with_copy(after.as_ptr() as u64, after.len(), |res| {
            let (h, bytes) = res.expect("valid read after failure");
            assert_eq!(bytes, &after[..]);
            h
        });
        assert_eq!(got_after, sum(&after));
        // Buffers larger than KEEP (8 MiB) release the cached Vec afterwards.
        let big = make(9 << 20, 7);
        let got_big = with_copy(big.as_ptr() as u64, big.len(), |res| {
            let (h, bytes) = res.expect("large read");
            assert_eq!(bytes.len(), big.len());
            assert_eq!(bytes, &big[..]);
            h
        });
        assert_eq!(got_big, sum(&big));
        let cap_after = COPY.with_borrow(|c| c.capacity());
        assert_eq!(cap_after, 0, "COPY capacity above KEEP must be released");
    }

    #[test]
    #[ignore = "files::sum and files::with_copy benchmark; run with --release --ignored --nocapture"]
    fn bench_files_sum_and_with_copy() {
        let has_aes = std::arch::is_x86_feature_detected!("aes");
        #[cfg(target_arch = "x86_64")]
        let has_vaes = has_aes && std::arch::is_x86_feature_detected!("avx512f") && std::arch::is_x86_feature_detected!("vaes");
        for &(len, iters) in &[(4096usize, 40_000usize), (65536, 4_000), (1 << 20, 400), (4 << 20, 100)] {
            let data: Vec<u8> = (0..len).map(|i| (i.wrapping_mul(131) ^ (i >> 7)) as u8).collect();
            let measure = |f: fn(&[u8]) -> u64| -> f64 {
                let mut times = Vec::with_capacity(7);
                for _ in 0..7 {
                    let t0 = Instant::now();
                    for _ in 0..iters {
                        std::hint::black_box(f(std::hint::black_box(&data)));
                    }
                    times.push(t0.elapsed().as_secs_f64());
                }
                times.sort_by(f64::total_cmp);
                times[3]
            };
            let t_orig = measure(sum_original);
            let t_scal = measure(sum_scalar);
            let bytes = (len * iters) as f64;
            let gb = |t: f64| bytes / t / 1e9;
            if has_aes {
                let aes_fn = |b: &[u8]| unsafe { sum_aes(b) };
                let t_aes = measure(aes_fn);
                #[cfg(target_arch = "x86_64")]
                if has_vaes {
                    let vaes_fn = |b: &[u8]| unsafe { sum_vaes512(b) };
                    let t_vaes = measure(vaes_fn);
                    println!(
                        "sum {:>7} B: orig {:.2} GB/s | scalar {:.2} GB/s | aes {:.2} GB/s ({:.2}x vs orig) | vaes512 {:.2} GB/s ({:.2}x vs aes, {:.2}x vs orig)",
                        len,
                        gb(t_orig),
                        gb(t_scal),
                        gb(t_aes),
                        t_orig / t_aes,
                        gb(t_vaes),
                        t_aes / t_vaes,
                        t_orig / t_vaes,
                    );
                    continue;
                }
                println!(
                    "sum {:>7} B: orig {:.2} GB/s ({:.0} ns) | scalar {:.2} GB/s ({:+.1}%) | aes {:.2} GB/s ({:.0} ns, {:.2}x vs orig)",
                    len,
                    gb(t_orig),
                    t_orig * 1e9 / iters as f64,
                    gb(t_scal),
                    (t_orig / t_scal - 1.0) * 100.0,
                    gb(t_aes),
                    t_aes * 1e9 / iters as f64,
                    t_orig / t_aes,
                );
            } else {
                println!(
                    "sum {:>7} B: orig {:.2} GB/s ({:.0} ns) | scalar {:.2} GB/s ({:+.1}%)",
                    len,
                    gb(t_orig),
                    t_orig * 1e9 / iters as f64,
                    gb(t_scal),
                    (t_orig / t_scal - 1.0) * 100.0,
                );
            }
        }
        // Alternating-size with_copy benchmark (old resize(bytes, 0) + copied + old_sum vs new).
        for &(small, large, pairs) in &[(4096usize, 1 << 20, 200usize), (4096, 4 << 20, 60)] {
            let s_buf: Vec<u8> = (0..small).map(|i| (i * 17) as u8).collect();
            let l_buf: Vec<u8> = (0..large).map(|i| (i * 29) as u8).collect();
            let mut old_vec = Vec::new();
            let mut old_t = Vec::with_capacity(5);
            let mut new_t = Vec::with_capacity(5);
            for _ in 0..5 {
                let t0 = Instant::now();
                for _ in 0..pairs {
                    for b in [&s_buf, &l_buf] {
                        old_vec.resize(b.len(), 0);
                        assert!(copied(b.as_ptr() as u64, &mut old_vec));
                        std::hint::black_box(sum_original(&old_vec));
                    }
                }
                old_t.push(t0.elapsed().as_secs_f64());

                let t1 = Instant::now();
                for _ in 0..pairs {
                    for b in [&s_buf, &l_buf] {
                        with_copy(b.as_ptr() as u64, b.len(), |r| {
                            std::hint::black_box(r.unwrap().0);
                        });
                    }
                }
                new_t.push(t1.elapsed().as_secs_f64());
            }
            old_t.sort_by(f64::total_cmp);
            new_t.sort_by(f64::total_cmp);
            let total_bytes = ((small + large) * pairs) as f64;
            println!(
                "with_copy {} <-> {} B: old {:.2} GB/s ({:.2} ms) | new {:.2} GB/s ({:.2} ms, {:.2}x)",
                small,
                large,
                total_bytes / old_t[2] / 1e9,
                old_t[2] * 1e3,
                total_bytes / new_t[2] / 1e9,
                new_t[2] * 1e3,
                old_t[2] / new_t[2],
            );
        }
    }
}
