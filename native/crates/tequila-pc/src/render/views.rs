//! Every view the game's programs can ask for, by the number they ask with (`docs/PC_RENDER.md`, "Views").
//!
//! The engine keeps its persistent views in one heap and names a view by its place there; the finished programs index the card's heap
//! with the same number. So slot `n` here is record `n` there, written when the engine writes the record ([`Views::record`], from the one
//! function every creator ends in). Behind the title's slots lie ours: the arena as one raw view, the four views every signature has
//! (tables, shifts, a null, strides), and a ring for the views of one draw ([`Blocks`]).
//!
//! Two heaps hold the same slots: the one programs see and a plain one that runs of views are copied from (reading the seen one is slow).
//!
//! A program gets its views by a table of **words**, one for each entry: the slot's number, for a raw view with its shift, or the short
//! address of constants. The engine's ready tables are runs of its persistent records, so the words of all of those, in their order, are
//! those tables' words already ([`Views::table`]): nothing is copied for them, and a record written anew is right in every table.
//!
//! What the engine puts into a ready table is as a rule a copy of another persistent record, once a frame each. The place in the table has
//! no view of its own then: its words name the other's ([`Views::entry`], [`Places`]). A persistent view itself is always in the slot with its
//! place's number, for programs that find that number in the game's data.
//!
//! A texture of the game's files can take milliseconds to be there: its slot holds nothing until it is. All of them are ours ([`Files`], which
//! tells the slots when something has come, [`Shows`]): those the engine streams, those it loads with a resource, and those it writes itself into
//! memory of its own. A texture the game draws or computes is made when it first does ([`Textures::of`]): its slots hold nothing until then
//! ([`Views::born`]).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use super::cvv;
use super::decode::{self, BufferView, Form, Why};
use super::fast::Map;
use super::files::{self, FileTexture, Files, Seen, Shows};
use super::places::Places;
use super::records::{self, SHAPES, Says, Shapes, Words};
use super::resources::{self, Hears, Name, What};
use super::samplers::{self, Samplers};
use super::scenes::{self, Change, Scenes};
use super::slow::{self, On};
use super::space::{Space, Wants};
use super::textures::{Shape, Tex, Textures, as_desc};
use crate::d3d::err;
use crate::system::pieces;
use crate::title::get;

#[path = "fade.rs"]
pub(super) mod fade;

#[path = "../journal/taps/views.rs"]
pub(crate) mod tap;

/// Slots of the title's records (`view_heap_layout.hlsli`: the numbers are built into the programs).
pub(crate) const TITLE: u32 = 606_782;
/// Beside the length of a buffer view: it is one for writing.
const UNORDERED: u32 = 1 << 31;
/// A view of nothing.
pub(crate) const NULL: u32 = 606_782;
/// The first 2 GiB of the title's space as one raw view: the arena, whose pieces are named by their address in the table's word.
pub(crate) const ARENA: u32 = 606_783;
/// t252..t255 of every root signature.
pub(crate) const SYSTEM: u32 = 606_784;
const RING: u32 = SYSTEM + 4;
/// The one of [`SYSTEM`]'s views that shows the strides.
const STRIDES: u32 = 3;
pub(crate) const SLOTS: u32 = 1_000_000;
/// Views a recorder takes at a time.
pub(crate) const BLOCK: u32 = 256;
/// Bytes the arena's view shows.
pub(crate) const ARENA_BYTES: u64 = 0x7fff_0000;
/// Entries of the shift and stride lists.
const LISTED: u32 = 1 << 21;
/// No card's address has more bits.
const ADDRESS: u32 = 48;
/// Samplers of the title's heap.
pub(crate) const SAMPLERS: u32 = 128;
/// Samplers of ours: programs name them by number too, some with a number of up to eleven bits.
const SAMPLER_SLOTS: u32 = 2048;

/// What a sampler slot has before the engine writes one there: linear, and past the engine's own slots, which nobody ever writes, clamped. A program
/// that works out such a number (VK names decals) would otherwise mix in the texture's opposite edge. Adapted from VK v0.9.2 #1272 (GPL-3.0-or-later).
/// `clamp`: rollback `LARP_PC_SAMPLER_CLAMP=0`, all of them wrap.
fn fallback_sampler(slot: u32, clamp: bool) -> D3D12_SAMPLER_DESC {
    let past = if clamp && slot >= SAMPLERS { D3D12_TEXTURE_ADDRESS_MODE_CLAMP } else { D3D12_TEXTURE_ADDRESS_MODE_WRAP };
    D3D12_SAMPLER_DESC {
        Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
        AddressU: past,
        AddressV: past,
        AddressW: past,
        MaxAnisotropy: 1,
        MaxLOD: f32::MAX,
        ..Default::default()
    }
}

/// Frames after which no list reads a view that was written over, or a place that was given back.
pub(super) const FRAMES: u64 = 6;
/// The same for a block of the ring. (The engine lets the card fall two frames behind at most: it has its ready tables twice.)
const RING_FRAMES: usize = 4;
/// Frames in which every persistent slot is looked at once ([`Views::look_through`]).
const ROUND: u32 = 32;
/// How long after a buffer's views the engine has said that it made the buffer.
const ANNOUNCED: Duration = Duration::from_micros(200);
/// The bytes of the persistent records' words at the beginning of the tables' buffer: once plain, once with the shifts of raw views.
pub(crate) const WORDS: u64 = (2 * 4 * TITLE as u64).next_multiple_of(65536);
/// A word with this bit names bytes: the rest is a short address divided by 16.
pub(crate) const BYTES: u32 = 1 << 31;

/// The word that names constants or raw bytes at a short address.
#[inline]
pub(crate) fn short_word(short: u64) -> u32 {
    BYTES | (short / 16) as u32
}

/// Adjacent source slots can share a range. Repeated slots (including nulls) must be copied again.
#[inline]
pub(super) fn copy_spans(slots: &[u32]) -> impl Iterator<Item = (u32, u32)> + '_ {
    slots.chunk_by(|a, b| *a + 1 == *b).map(|span| (span[0], span.len() as u32))
}

/// The unsigned format with the layout of a 16-bit float or signed one.
fn unsigned_twin(format: u32) -> Option<u32> {
    match format {
        10 | 14 => Some(12),
        34 | 38 => Some(36),
        54 | 59 => Some(57),
        _ => None,
    }
}

/// A buffer of ours the processor writes in place.
pub(crate) struct Mapped {
    pub(crate) resource: ID3D12Resource,
    pub(crate) va: u64,
    pub(crate) cpu: usize,
    pub(crate) bytes: u64,
    /// Its address in the title's space, below [`super::space::SHORT`] (0: it has none).
    pub(crate) short: u64,
}

impl Mapped {
    pub(crate) fn new(device: &ID3D12Device, bytes: u64) -> Result<Mapped, String> {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: bytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let resource = cvv::committed(device, &desc)?;
        // SAFETY: the mapping lives as long as the buffer.
        unsafe {
            let mut cpu = std::ptr::null_mut();
            resource.Map(0, None, Some(&mut cpu)).map_err(err("its mapping"))?;
            Ok(Mapped { va: resource.GetGPUVirtualAddress(), cpu: cpu as usize, resource, bytes, short: 0 })
        }
    }

    #[inline]
    pub(crate) fn put(&self, entry: u32, word: u32) {
        debug_assert!(u64::from(entry) * 4 < self.bytes);
        // SAFETY: inside the mapping, which lives as long as we do.
        unsafe { (self.cpu as *mut u32).add(entry as usize).write_volatile(word) }
    }
}

// SAFETY: the resource is free-threaded, the rest numbers.
unsafe impl Send for Mapped {}
// SAFETY: as above.
unsafe impl Sync for Mapped {}

/// A heap by its numbers.
struct Heap {
    heap: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: usize,
}

impl Heap {
    fn new(device: &ID3D12Device, kind: D3D12_DESCRIPTOR_HEAP_TYPE, count: u32, seen: bool) -> Result<Heap, String> {
        let flags = if seen { D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE } else { D3D12_DESCRIPTOR_HEAP_FLAG_NONE };
        // SAFETY: plain creations and queries.
        unsafe {
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: count, Flags: flags, NodeMask: 0 })
                .map_err(err("a descriptor heap"))?;
            let gpu = if seen { heap.GetGPUDescriptorHandleForHeapStart().ptr } else { 0 };
            Ok(Heap { cpu: heap.GetCPUDescriptorHandleForHeapStart().ptr, gpu, step: device.GetDescriptorHandleIncrementSize(kind) as usize, heap })
        }
    }
    #[inline]
    fn at(&self, slot: u32) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        D3D12_CPU_DESCRIPTOR_HANDLE { ptr: self.cpu + slot as usize * self.step }
    }
    #[inline]
    fn card(&self, slot: u32) -> D3D12_GPU_DESCRIPTOR_HANDLE {
        D3D12_GPU_DESCRIPTOR_HANDLE { ptr: self.gpu + u64::from(slot) * self.step as u64 }
    }
}

// SAFETY: descriptor heaps are free-threaded; writes to one slot at a time are the caller's to order.
unsafe impl Send for Heap {}
// SAFETY: as above.
unsafe impl Sync for Heap {}

/// Blocks of something used round and round, each for some frames.
pub(crate) struct Blocks {
    count: u64,
    next: AtomicU64,
    /// Blocks before this one are free again.
    done: AtomicU64,
    /// Where each of the last frames ended.
    ends: Mutex<VecDeque<u64>>,
    /// Blocks handed out though a list may still read them.
    pub(crate) over: AtomicU64,
    pub(crate) most: AtomicU64,
}

impl Blocks {
    pub(crate) fn new(count: u64) -> Blocks {
        Blocks {
            count,
            next: AtomicU64::new(0),
            done: AtomicU64::new(0),
            ends: Mutex::new(VecDeque::new()),
            over: AtomicU64::new(0),
            most: AtomicU64::new(0),
        }
    }
    pub(crate) fn take(&self) -> u64 {
        let n = self.next.fetch_add(1, Relaxed);
        if n - self.done.load(Relaxed) >= self.count {
            self.over.fetch_add(1, Relaxed);
        }
        n % self.count
    }
    pub(crate) fn frame(&self) {
        let mut ends = self.ends.lock().unwrap_or_else(|e| e.into_inner());
        let next = self.next.load(Relaxed);
        self.most.fetch_max(next - ends.back().copied().unwrap_or(0), Relaxed);
        ends.push_back(next);
        if ends.len() > RING_FRAMES {
            self.done.store(ends.pop_front().unwrap_or(0), Relaxed);
        }
    }
}

/// Copies of constants that lie where the programs cannot name them, each as long as a slot shows it.
struct Copies {
    memory: Mapped,
    /// Places that are free, by size (256 bytes and its doubles), and where nothing was ever put.
    free: [Vec<u64>; 9],
    next: u64,
    /// The copy a slot shows: its size and its place.
    of: HashMap<u32, (usize, u64)>,
    /// Copies no slot shows any more, and since when.
    old: VecDeque<(u64, usize, u64)>,
}

/// Bytes for all of them.
const COPIES: u64 = 32 << 20;
/// `LARP_PC_LAZY_COPIES`: their memory is there from the first copy on, and not from the start. In most runs there is none. (Without a word: as
/// `LARP_PC_VRAM_TRIM_OPT` says, which is on by itself.)
fn lazy_copies() -> bool {
    super::dlss_inputs::vram_trim() && !is_off("LARP_PC_LAZY_COPIES") || super::limit::in_pack(super::limit::LAZY_COPIES)
}

fn is_off(switch: &str) -> bool {
    std::env::var_os(switch).is_some_and(|v| !v.is_empty()) && !larp_core::switch::on(switch)
}

impl Copies {
    fn new(memory: Mapped) -> Self {
        Self { memory, free: Default::default(), next: 0, of: HashMap::new(), old: VecDeque::new() }
    }

    /// A place for `size` bytes that `slot` shows from now on.
    fn place(&mut self, slot: u32, size: u32, frame: u64) -> Option<u64> {
        let class = (size.next_power_of_two().max(256) / 256).trailing_zeros() as usize;
        let at = match self.free.get_mut(class)?.pop() {
            Some(at) => at,
            None if self.next + (256 << class) <= self.memory.bytes => {
                self.next += 256 << class;
                self.next - (256 << class)
            }
            None => return None,
        };
        if let Some((class, at)) = self.of.insert(slot, (class, at)) {
            self.old.push_back((frame, class, at));
        }
        Some(at)
    }

    fn frame(&mut self, now: u64) {
        while let Some((_, class, at)) = self.old.pop_front_if(|(since, ..)| *since + FRAMES <= now) {
            self.free[class].push(at);
        }
    }
}

/// What a slot's view shows, alive as long as the slot says so.
#[derive(Clone)]
enum Keep {
    Ours(Arc<Tex>),
    File(FileTexture, Option<fade::Levels>),
}

/// A descriptor can reach its window even after the object is gone or the
/// tiles have changed. All physical copies share this guard, including copies
/// made before the original was overwritten. A ready table loan just uses the
/// lender's slot until give_views materializes a new descriptor.
struct WritableView {
    space: Arc<Space>,
    address: u64,
    len: u64,
}

impl Drop for WritableView {
    fn drop(&mut self) {
        if let Some(shadows) = &self.space.shadows {
            shadows.guard(self.address, self.len, false);
        } else {
            tracing::warn!(address = self.address, len = self.len, "PC renderer: missing shadows while releasing a writable view");
        }
    }
}

/// Creating a view replaces both heaps. CopyDescriptors only replaces the
/// visible heap, so its destination can still be a source in the plain heap.
/// Keep the two owners separate. Non-UAV slots take no map lock.
struct Guards {
    flags: Box<[AtomicU8]>,
    slots: Mutex<Map<u32, Arc<WritableView>>>,
    batch: bool,
}

impl Guards {
    const PLAIN: u8 = 1;
    const COPY: u8 = 2;

    fn new(batch: bool) -> Self {
        Self { flags: (0..SLOTS).map(|_| AtomicU8::new(0)).collect(), slots: Mutex::default(), batch }
    }

    #[inline]
    fn has(&self, slot: u32) -> bool {
        self.flags[slot as usize].load(Acquire) != 0
    }

    // Writers own their ring block or hold making(slot). Retire the old
    // descriptor only after physically overwriting it in both heaps.
    fn replace(&self, slot: u32, new: Option<Arc<WritableView>>) {
        let flags = &self.flags[slot as usize];
        let old = flags.load(Relaxed);
        if old == 0 && new.is_none() {
            return;
        }
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        if old & Self::COPY != 0 {
            slots.remove(&(slot + SLOTS));
        }
        if let Some(view) = new {
            slots.insert(slot, view);
            flags.store(Self::PLAIN, Release);
        } else {
            slots.remove(&slot);
            flags.store(0, Release);
        }
    }

    // As for the device call, the source descriptors are stable and the
    // destination belongs to this recorder until the whole copy is complete.
    fn copied(&self, to: u32, sources: impl Iterator<Item = u32>) {
        // Most runs have no guard at either end. Take the lock lazily, at most
        // once per descriptor copy, and never across a call to the driver.
        let mut held = None;
        for (dst, src) in (to..).zip(sources) {
            let dest = &self.flags[dst as usize];
            let old = dest.load(Relaxed);
            let copy = self.flags[src as usize].load(Acquire) & Self::PLAIN != 0;
            if !copy && old & Self::COPY == 0 {
                continue;
            }
            let slots = held.get_or_insert_with(|| self.slots.lock().unwrap_or_else(|e| e.into_inner()));
            let key = dst + SLOTS;
            if (copy || !self.batch) && let Some(view) = slots.get(&src).cloned() {
                slots.insert(key, view);
                dest.store(old | Self::COPY, Release);
            } else {
                slots.remove(&key);
                dest.store(old & !Self::COPY, Release);
            }
            if !self.batch {
                held = None;
            }
        }
    }
}

/// How long work that is done only once waits for a texture whose bytes are on their way ([`Views::bring`]).
const BRING: Duration = Duration::from_millis(50);
/// And how long for one the title writes again and again (a film's picture, its own small map of depths): the slot shows the one before, which
/// is a frame old, and the next frame has it.
const BRING_AGAIN: Duration = Duration::from_millis(8);

/// What a slot waits for ([`Views::waits`]): a texture of the files is on its way to it, that is worth waiting for (nobody has in vain), and it is one
/// the title writes itself, or has written [`COUNTED`] times since the slot shows it. Above these the slot counts what came to it.
const COMING: u8 = 1;
const WORTH: u8 = 2;
const WRITTEN: u8 = 4;
const OFTEN: u8 = 8;
const CAME: u8 = 16;
const COUNTED: u8 = u8::MAX / CAME + 1;

/// A slot that shows a texture of the files' kind.
/// A view of a texture of ours nothing was done with yet: the slot shows nothing, in its turn `turn`.
struct Unborn {
    slot: u32,
    turn: u32,
    /// What the view was asked for with ([`Views::own`]).
    shape: [u32; 14],
    words: Option<[u32; 10]>,
    unordered: bool,
}

struct Shown {
    /// Its object, or its address where the view has no object.
    what: u64,
    says: Says,
    turn: u32,
}

/// The same, among the notes of all slots that show one thing ([`Notes::ByWhat`]).
struct Note {
    slot: u32,
    turn: u32,
    /// Which of its slot's notes this is: an older one of the same slot counts no more.
    number: u32,
    says: Says,
}

/// One part of the notes by what they show.
#[derive(Default)]
struct Noted {
    by_what: Map<u64, Vec<Note>>,
    /// Notes in it, and how many there may be before those that count no more are thrown out ([`Noted::sweep`]).
    notes: usize,
    sweep_at: usize,
    /// For the log: notes made, and how many were thrown out in how many sweeps.
    made: u64,
    swept: u64,
    sweeps: u64,
}

/// Fewer notes than this in a part are not worth a sweep.
const SWEEP_LEAST: usize = 64;

impl Noted {
    /// Throws out what counts no more. A part is swept when it holds twice what counted after its last sweep: so a sweep costs each note made
    /// a look at two at the most, and a part never holds more than twice what counts (and [`SWEEP_LEAST`]), however long the game runs.
    fn sweep(&mut self, counts: impl Fn(&Note) -> bool) {
        let before = self.notes;
        self.by_what.retain(|_, its| {
            its.retain(&counts);
            !its.is_empty()
        });
        self.notes = self.by_what.values().map(Vec::len).sum();
        self.swept += (before - self.notes) as u64;
        self.sweeps += 1;
        self.sweep_at = 2 * self.notes;
    }
}

/// The slots that show textures of the files' kind, for whoever makes such a texture ours ([`Views::became_ours`]).
enum Notes {
    /// By what they show, in parts by that: whoever asks for a texture's slots takes the lock of one part (two, for its object and its address)
    /// and looks at that texture's notes alone. A slot has a number for each note made of it (`numbers`), so that of all its notes only the
    /// last one counts, under whatever it was made.
    ByWhat { parts: Box<[Pad<Mutex<Noted>>]>, numbers: Box<[AtomicU32]> },
    /// By the slot, as it was (`LARP_PC_VIEWS_OURS_INDEX=0`): whoever asks takes every lock in turn and looks at every note there is.
    BySlot(ShardMap<Shown>),
}

impl Notes {
    fn new(by_what: bool, slots: u32) -> Notes {
        if by_what {
            Notes::ByWhat { parts: (0..SHARDS).map(|_| Pad(Mutex::default())).collect(), numbers: (0..slots).map(|_| AtomicU32::new(0)).collect() }
        } else {
            Notes::BySlot(ShardMap::new(views_shard_opt()))
        }
    }

    #[inline]
    fn part(parts: &[Pad<Mutex<Noted>>], what: u64) -> MutexGuard<'_, Noted> {
        // (Objects and addresses lie on 8 bytes and more: the upper bits of a product tell them apart.)
        parts[(what.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 58) as usize % SHARDS].0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether a note counts still: it is its slot's last, and the slot was not written again since it showed that.
    #[inline]
    fn counts(turns: &[AtomicU32], numbers: &[AtomicU32], note: &Note) -> bool {
        numbers[note.slot as usize].load(Relaxed) == note.number && note.turn.wrapping_sub(turns[note.slot as usize].load(Relaxed)) < 1 << 31
    }

    /// The slot's turn `turn` shows `what`. (Whoever writes a slot has [`Places::making`] of it: its notes come one after the other.)
    fn note(&self, turns: &[AtomicU32], slot: u32, turn: u32, what: u64, says: &Says) {
        match self {
            Notes::BySlot(shows) => {
                shows.lock(slot).insert(slot, Shown { what, says: says.clone(), turn });
            }
            Notes::ByWhat { parts, numbers } => {
                let number = numbers[slot as usize].fetch_add(1, Relaxed).wrapping_add(1);
                // (Nobody asks for nothing; what the slot said before counts no more all the same.)
                if what == 0 {
                    return;
                }
                let says = says.clone();
                let mut part = Self::part(parts, what);
                let part = &mut *part;
                let its = part.by_what.entry(what).or_default();
                let before = its.len();
                // (What this slot said of it before, and slots that show something else by now, go on the way.)
                its.retain(|note| Self::counts(turns, numbers, note));
                its.push(Note { slot, turn, number, says });
                part.notes = part.notes - before + its.len();
                part.made += 1;
                if part.notes > part.sweep_at.max(SWEEP_LEAST) {
                    part.sweep(|note| Self::counts(turns, numbers, note));
                }
            }
        }
    }

    /// The slots that show one of these (a nought is nobody's): each with its turn and what its record says. And how many notes were looked
    /// at for them. (Slots that show something else by now are forgotten on the way.)
    fn of(&self, turns: &[AtomicU32], whats: [u64; 2]) -> (Vec<(u32, u32, Says)>, usize) {
        let (mut slots, mut looked) = (Vec::new(), 0);
        match self {
            Notes::BySlot(shows) => {
                for s in 0..SHARDS {
                    let mut shard = shows.lock_shard(s);
                    shard.retain(|&slot, s| {
                        looked += 1;
                        s.turn.wrapping_sub(turns[slot as usize].load(Relaxed)) < 1 << 31
                    });
                    slots.extend(shard.iter().filter(|(_, s)| s.what != 0 && whats.contains(&s.what)).map(|(&slot, s)| (slot, s.turn, s.says.clone())));
                }
            }
            Notes::ByWhat { parts, numbers } => {
                for (i, &what) in whats.iter().enumerate() {
                    if what == 0 || whats[..i].contains(&what) {
                        continue;
                    }
                    let mut part = Self::part(parts, what);
                    let part = &mut *part;
                    let Some(its) = part.by_what.get_mut(&what) else { continue };
                    let before = its.len();
                    its.retain(|note| Self::counts(turns, numbers, note));
                    slots.extend(its.iter().map(|note| (note.slot, note.turn, note.says.clone())));
                    let left = its.len();
                    if left == 0 {
                        part.by_what.remove(&what);
                    }
                    part.notes -= before - left;
                    looked += before;
                }
            }
        }
        (slots, looked)
    }

    /// For the log: by what or by the slot, and of the first the notes kept now, the notes made, and those thrown out in how many sweeps.
    fn line(&self) -> String {
        match self {
            Notes::BySlot(_) => "by the slot".into(),
            Notes::ByWhat { parts, .. } => {
                let [kept, made, swept, sweeps] = parts.iter().fold([0u64; 4], |[kept, made, swept, sweeps], part| {
                    let part = part.0.lock().unwrap_or_else(|e| e.into_inner());
                    [kept + part.notes as u64, made + part.made, swept + part.swept, sweeps + part.sweeps]
                });
                format!("by what they show, {made} notes made, {kept} kept, {swept} thrown out in {sweeps} sweeps")
            }
        }
    }
}

/// Beside a texture's address in [`Views::stands_in`] (an interface lies on 8 bytes at least): the slot was seen to keep that very texture. Whoever writes
/// the slot's view writes the address without it, and whoever changes what the slot keeps takes it away under the same lock it is set under.
const SEEN_KEPT: usize = 1;

/// Whether a slot where this stands has to be looked at: it shows a texture, and its view or what it keeps has changed since it was found right.
#[inline]
fn unsure(stands: usize) -> bool {
    // (Not two branches: slots with a texture and without lie side by side in no order.)
    (stands != 0) & (stands & SEEN_KEPT == 0)
}

/// Table callbacks also arrive individually on the engine's recording threads.
/// Count each outcome once and keep different writers off the same cache line.
/// The kinds of persistent views are counted here too ([`Counts::one`]).
#[repr(align(64))]
#[derive(Default)]
struct ReadyWrites {
    own: AtomicU64,
    borrowed: AtomicU64,
    records: AtomicU64,
    buffers: AtomicU64,
    constants: AtomicU64,
}
const _: () = assert!(size_of::<ReadyWrites>() == 64);

const WRITERS: usize = 32;

/// The first [`WRITERS`] threads have one each, all others take turns at as many more. (While `LARP_PC_VIEWS_TEX_OPT=0` all take turns at the first.)
struct Lines([ReadyWrites; 2 * WRITERS]);

impl Default for Lines {
    fn default() -> Self {
        Self(std::array::from_fn(|_| ReadyWrites::default()))
    }
}

/// The line of [`Counts::ready`] that this thread counts in: below [`WRITERS`] it is the only one.
#[inline]
fn own_line() -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    thread_local!(static LINE: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) });
    LINE.with(|line| {
        if line.get() == usize::MAX {
            let n = NEXT.fetch_add(1, Relaxed);
            line.set(if n < WRITERS { n } else { WRITERS + n % WRITERS });
        }
        line.get()
    })
}

#[derive(Default)]
pub(crate) struct Counts {
    /// Slots with a texture that were emptied because their place borrows another's, and those found showing one they did not keep.
    vacated: AtomicU64,
    stale: AtomicU64,
    pub(crate) records: AtomicU64,
    buffers: AtomicU64,
    constants: AtomicU64,
    ours: AtomicU64,
    files: AtomicU64,
    files_shown: AtomicU64,
    /// Views of textures of the files that have no memory yet. (The engine writes them anew when they do.)
    empty: AtomicU64,
    /// Waited for, for work that may be done only once ([`Views::bring`]): came, did not, microseconds in all, the longest.
    brought: AtomicU64,
    without: AtomicU64,
    bringing: AtomicU64,
    bringing_most: AtomicU64,
    samplers: AtomicU64,
    /// Records past the title's slots, and the highest number seen.
    beyond: AtomicU64,
    highest: AtomicU64,
    /// Typed views that begin between two texels of the buffer they lie in.
    between: AtomicU64,
    /// Views of one draw, and those of memory nobody had said a buffer lies in.
    transient: AtomicU64,
    reused: AtomicU64,
    loose: AtomicU64,
    /// Views written again because their buffer got other memory ([`Views::moved`]).
    moved: AtomicU64,
    /// Constants without a short address: programs that take them for raw bytes read nothing.
    long: AtomicU64,
    /// Constants that begin between two multiples of 256 bytes.
    off: AtomicU64,
    ready: Lines,
    /// Places that borrowed a view and got their own because the other place was written anew.
    given: AtomicU64,
    /// Textures of ours nobody held any more but a place that was given back, and their bytes.
    ended: AtomicU64,
    ended_bytes: AtomicU64,
    /// Records the emulation wrote because ours have no room for what the title said.
    no_room: AtomicU64,
    /// Constants copied to where programs can name them, and their bytes.
    copied: AtomicU64,
    copied_bytes: AtomicU64,
    /// Textures of the files' kind that became ours ([`Views::became_ours`]), the notes looked at to find their slots, and the slots written anew.
    became: AtomicU64,
    became_looked: AtomicU64,
    became_slots: AtomicU64,
}

impl Counts {
    #[inline]
    fn ready_writes(&self, optimize: bool) -> &ReadyWrites {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        thread_local!(static WRITER: usize = NEXT.fetch_add(1, Relaxed) % WRITERS);
        &self.ready.0[if optimize { WRITER.with(|&i| i) } else { 0 }]
    }

    /// Counts one more on this thread's own line. Where nobody else writes there, it takes no locked instruction: behind the writes to the heap the
    /// programs see, such a one waits until they are out. (After EngineHook's counters, `enginehook-telemetry/src/counter.rs`, GPL-3.0-or-later.)
    #[inline]
    fn one(&self, each: impl FnOnce(&ReadyWrites) -> &AtomicU64) {
        let line = own_line();
        let count = each(&self.ready.0[line]);
        if line < WRITERS {
            count.store(count.load(Relaxed) + 1, Relaxed);
        } else {
            count.fetch_add(1, Relaxed);
        }
    }

    /// What all writers counted of one kind, and what was counted for all of them at once.
    fn all(&self, together: &AtomicU64, each: impl Fn(&ReadyWrites) -> &AtomicU64) -> u64 {
        together.load(Relaxed) + self.ready.0.iter().map(|w| each(w).load(Relaxed)).sum::<u64>()
    }

    fn entries(&self) -> (u64, u64) {
        let own: u64 = self.ready.0.iter().map(|w| w.own.load(Relaxed)).sum();
        let borrowed: u64 = self.ready.0.iter().map(|w| w.borrowed.load(Relaxed)).sum();
        (own + borrowed, borrowed)
    }
}

fn defer_views(value: Option<&str>, wine: impl FnOnce() -> bool) -> bool {
    match value.map(str::trim) {
        Some("1") => true,
        Some("0") => false,
        _ => wine(),
    }
}

fn defer_on_wine() -> bool {
    static DEFER: OnceLock<bool> = OnceLock::new();
    *DEFER.get_or_init(|| defer_views(std::env::var("LARP_PC_DEFER_VIEWS").ok().as_deref(), crate::panels::f1::base::rig::on_wine))
}

fn sweep_opt_word(value: Option<&str>) -> bool {
    super::dlss_inputs::unless_off(value)
}

/// `LARP_PC_VIEWS_SWEEP_OPT=0`: [`Views::look_through`] locks a shard for every occupied slot again instead of grouping by shard.
fn sweep_opt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| sweep_opt_word(std::env::var("LARP_PC_VIEWS_SWEEP_OPT").ok().as_deref()))
}

struct Visible {
    seen: Heap,
    samplers: Heap,
}

impl Visible {
    fn new(device: &ID3D12Device) -> Result<Self, String> {
        Ok(Self {
            seen: Heap::new(device, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, SLOTS, true)?,
            samplers: Heap::new(device, D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER, SAMPLER_SLOTS, true)?,
        })
    }
}

// A shader can index a persistent slot directly by its title number. Keep that number fixed
// and change the heap bound to new lists instead. Only the current copy receives replacements
// and nulls. An older copy cannot be written again until FRAMES counted frames have elapsed.
struct Deferred {
    others: Vec<Visible>,
    // The strides (t255) of each of them, which its own system view shows. A program asks the list whether a
    // slot shows a buffer before it reads it, so the answer has to be that of the heap its list has bound.
    strides: Vec<Mapped>,
    plain_samplers: Heap,
    active: AtomicUsize,
    // One bit per persistent slot per heap. Serialize writes to the plain source with rotation.
    dirty: Mutex<[Vec<u64>; FRAMES as usize]>,
}

thread_local! {
    // A loading-screen frame can end while another thread is still filling its list.
    // Its handles and transient writes must keep targeting the heap it bound.
    static BOUND: std::cell::Cell<(u64, usize)> = const { std::cell::Cell::new((0, 0)) };
}

impl Deferred {
    fn new(device: &ID3D12Device, plain: &Heap, stride_of: &[AtomicU32]) -> Result<Self, String> {
        let mut others = Vec::with_capacity(FRAMES as usize - 1);
        let mut strides = Vec::with_capacity(FRAMES as usize - 1);
        for _ in 1..FRAMES {
            let heap = Visible::new(device)?;
            // SAFETY: initialization, before any list. The plain heap includes the system views.
            unsafe { device.CopyDescriptorsSimple(SLOTS, heap.seen.at(0), plain.at(0), D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) };
            // (Past its end the card reads 0: nothing there.)
            let own = Mapped::new(device, u64::from(SLOTS) * 4)?;
            stride_of.iter().enumerate().for_each(|(slot, stride)| own.put(slot as u32, stride.load(Relaxed)));
            raw_view(device, &own.resource, 0, (own.bytes / 4) as u32, heap.seen.at(SYSTEM + STRIDES));
            others.push(heap);
            strides.push(own);
        }
        Ok(Self {
            others,
            strides,
            plain_samplers: Heap::new(device, D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER, SAMPLER_SLOTS, false)?,
            active: AtomicUsize::new(0),
            dirty: Mutex::new(std::array::from_fn(|_| vec![0; TITLE.div_ceil(64) as usize])),
        })
    }

    fn heap<'a>(&'a self, first: &'a Visible, index: usize) -> &'a Visible {
        if index == 0 { first } else { &self.others[index - 1] }
    }

    fn strides<'a>(&'a self, first: &'a Mapped, index: usize) -> &'a Mapped {
        if index == 0 { first } else { &self.strides[index - 1] }
    }

    /// The stride of a slot of the ring. Nobody reads it there before its list is through, so every copy hears of it at once.
    fn ring_stride(&self, v: &Views, slot: u32, stride: u32) {
        (0..FRAMES as usize).for_each(|i| self.strides(&v.strides, i).put(slot, stride));
    }

    fn rotate(&self, v: &Views) {
        let mut dirty = self.dirty.lock().unwrap_or_else(|e| e.into_inner());
        let next = (self.active.load(Relaxed) + 1) % FRAMES as usize;
        let heap = self.heap(&v.visible, next);
        let strides = self.strides(&v.strides, next);
        for (word, bits) in dirty[next].iter_mut().enumerate() {
            let mut pending = std::mem::take(bits);
            while pending != 0 {
                let first = pending.trailing_zeros();
                let count = (pending >> first).trailing_ones();
                let slot = word as u32 * 64 + first;
                // SAFETY: adjacent changed slots in an expired heap. The source is protected by dirty.
                unsafe { v.device.CopyDescriptorsSimple(count, heap.seen.at(slot), v.plain.at(slot), D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) };
                if let Some(of) = &v.stride_of {
                    (slot..slot + count).for_each(|slot| strides.put(slot, of[slot as usize].load(Relaxed)));
                }
                pending &= !(u64::MAX >> (64 - count) << first);
            }
        }
        // SAFETY: the small sampler heap has a complete CPU shadow under the same lock.
        unsafe { v.device.CopyDescriptorsSimple(SAMPLER_SLOTS, heap.samplers.at(0), self.plain_samplers.at(0), D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER) };
        self.active.store(next, Release);
    }
}

struct Options {
    lighting: bool,
    defer: bool,
    optimize: bool,
    opt2: bool,
    opt3: bool,
    tables: bool,
    borrow: bool,
    ring: bool,
    retire: bool,
    metadata: bool,
    tex: bool,
    /// See [`fallback_sampler`].
    clamp: bool,
}

impl Options {
    fn new() -> Self {
        let on = super::dlss_inputs::says;
        Self {
            lighting: on("LARP_PC_LIGHTING_OPT"),
            defer: defer_on_wine(),
            optimize: on("LARP_PC_VIEWS_OPT"),
            opt2: on("LARP_PC_VIEWS_OPT2"),
            opt3: on("LARP_PC_VIEWS_OPT3"),
            tables: on("LARP_PC_VIEWS_TABLES"),
            borrow: on("LARP_PC_VIEWS_BORROW"),
            ring: on("LARP_PC_VIEWS_RING"),
            retire: on("LARP_PC_VIEWS_RETIRE"),
            metadata: on("LARP_PC_VIEWS_METADATA"),
            tex: on("LARP_PC_VIEWS_TEX_OPT"),
            clamp: on("LARP_PC_SAMPLER_CLAMP"),
        }
    }
}

fn raw_view(device: &ID3D12Device, buffer: &ID3D12Resource, first: u64, dwords: u32, at: D3D12_CPU_DESCRIPTOR_HANDLE) {
    let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R32_TYPELESS,
        ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Buffer: D3D12_BUFFER_SRV { FirstElement: first, NumElements: dwords, StructureByteStride: 0, Flags: D3D12_BUFFER_SRV_FLAG_RAW },
        },
    };
    // SAFETY: a view of a live buffer in our own heap.
    unsafe { device.CreateShaderResourceView(buffer, Some(&desc), at) };
}

/// See the module.
pub(crate) struct Views {
    options: Options,
    device: ID3D12Device,
    visible: Visible,
    deferred: Option<Box<Deferred>>,
    plain: Heap,
    guards: Option<Guards>,
    /// Formats the card reads buffers in, and those shaders write them in: a bit for each. (A view in another takes the card down.)
    texels: [u128; 2],
    shifts: Mapped,
    strides: Mapped,
    /// The draws' tables (t252), the persistent records' words first.
    pub(crate) tables: Arc<Mapped>,
    /// The shift of each slot in dwords, for the processor.
    shift_of: Box<[AtomicU8]>,
    /// CPU shadow only. Never read back the write-combined GPU mappings to compare their old values.
    stride_of: Option<Box<[AtomicU32]>>,
    /// The word that stands for the slot's constants by a short address (0: there is none).
    short_of: Box<[AtomicU32]>,
    /// The card's address of the first byte of a slot's buffer view or constants (0: it shows none).
    /// (In the bits above the address, for constants, their bytes less one.)
    va_of: Box<[AtomicU64]>,
    /// How many bytes a slot's buffer view shows (0: it shows none; constants do not count), and the number of the texture of ours it shows (0: none).
    /// For [`super::overlap`].
    len_of: Box<[AtomicU32]>,
    texture_of: Box<[AtomicU32]>,
    /// The texture whose view stands in a persistent slot, by its interface's address (0: none), whether the slot keeps it or not ([`SEEN_KEPT`]).
    stands_in: Box<[AtomicUsize]>,
    /// Places that borrow another's slot, whose own shows a texture yet, and since which frame.
    vacant: Mutex<VecDeque<(u64, u32)>>,
    /// The words tables have for a persistent place, as they were written last: plain, and packed above.
    told: Box<[AtomicU64]>,
    places: Places,
    shapes: Shapes,
    described: Samplers,
    /// The record of each sampler the card was told of, and what was added to them.
    sampled: Mutex<((u32, u32), HashMap<u32, samplers::Record>)>,
    /// The slots that show textures of the files' kind. Such a texture is ours as soon as something is copied into it.
    shows: Notes,
    /// Views of textures of ours nothing was done with so far, by the object: their slots show nothing.
    unborn: Mutex<Map<usize, Vec<Unborn>>>,
    /// Views that show a texture that may be given back when idle ([`Tex::rests`]), by the object: what writes them anew.
    large: Mutex<Map<usize, Vec<Unborn>>>,
    /// Views for shaders' writes of depth textures, by the object, whether what they write in its place is there ([`Tex::twins`]) or not: when that
    /// comes or goes they are written anew ([`Views::twins_turned`]).
    beside: Mutex<Map<usize, Vec<Unborn>>>,
    /// Counts each slot's writes: what a thread brings for an older one is let go.
    turns: Box<[AtomicU32]>,
    /// The handle each slot shows, or showed last, a texture of the files of.
    whose: Box<[AtomicU64]>,
    /// Which slots wait for a texture of the files ([`COMING`]). Whoever writes one has [`Places::making`] of the slot.
    waits: Box<[AtomicU8]>,
    /// Exact membership of the persistent slots in keeps. Writers hold making(slot)
    /// and publish changes under the shard lock. Buffer-to-buffer writes only read it.
    kept: Option<Box<[AtomicBool]>>,
    keeps: ShardMap<Keep>,
    fades: Option<fade::Fades>,
    /// What was written over, until no list reads it.
    old: Mutex<VecDeque<(u64, Keep)>>,
    frame: AtomicU64,
    /// [`Views::let_go_of`].
    went: AtomicU64,
    pub(crate) blocks: Blocks,
    copies: Mutex<Option<Copies>>,
    copies_at: super::space::Near,
    pub(crate) space: Arc<Space>,
    pub(crate) textures: Arc<Textures>,
    /// Who has the textures of the game's files.
    pub(crate) files: Arc<Files>,
    /// Buffer views of memory nothing stood behind when they were written: the slot, its turn, and what the record says.
    bare: Mutex<Vec<(Instant, u32, u32, Says)>>,
    any_bare: AtomicBool,
    /// Slots whose record names a structure for rays.
    scenes: Scenes,
    /// Views of the title's own memory where that may be another soon ([`Space::may_go`]): the bytes, the slot, its turn, and what the record says.
    loose: Mutex<Vec<([u64; 2], u32, u32, Says)>>,
    pub(crate) counts: Counts,
    nulls: Mutex<HashMap<String, u64>>,
}

const SHARDS: usize = 64;

#[repr(align(64))]
struct Pad<T>(T);

/// Keep independent shard locks off shared cache lines and use `fast::Map`
/// for `u32` slot keys (`LARP_PC_VIEWS_SHARD_OPT=0` restores packed `HashMap`).
enum ShardMap<V> {
    Fast(Box<[Pad<Mutex<Map<u32, V>>>]>),
    Legacy(Box<[Mutex<HashMap<u32, V>>]>),
}

enum ShardGuard<'a, V> {
    Fast(MutexGuard<'a, Map<u32, V>>),
    Legacy(MutexGuard<'a, HashMap<u32, V>>),
}

enum ShardIter<'a, V> {
    Fast(std::collections::hash_map::Iter<'a, u32, V>),
    Legacy(std::collections::hash_map::Iter<'a, u32, V>),
}

impl<'a, V> Iterator for ShardIter<'a, V> {
    type Item = (&'a u32, &'a V);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Fast(it) => it.next(),
            Self::Legacy(it) => it.next(),
        }
    }
}

impl<V> ShardMap<V> {
    fn new(fast: bool) -> Self {
        if fast {
            Self::Fast((0..SHARDS).map(|_| Pad(Mutex::new(Map::default()))).collect())
        } else {
            Self::Legacy((0..SHARDS).map(|_| Mutex::new(HashMap::new())).collect())
        }
    }

    #[inline]
    fn lock(&self, slot: u32) -> ShardGuard<'_, V> {
        self.lock_shard(slot as usize % SHARDS)
    }

    #[inline]
    fn lock_shard(&self, index: usize) -> ShardGuard<'_, V> {
        match self {
            Self::Fast(all) => ShardGuard::Fast(all[index].0.lock().unwrap_or_else(|e| e.into_inner())),
            Self::Legacy(all) => ShardGuard::Legacy(all[index].lock().unwrap_or_else(|e| e.into_inner())),
        }
    }

    #[cfg(test)]
    fn shard_ptr(&self, index: usize) -> usize {
        match self {
            Self::Fast(all) => std::ptr::from_ref(&all[index].0).addr(),
            Self::Legacy(all) => std::ptr::from_ref(&all[index]).addr(),
        }
    }
}

impl<V> ShardGuard<'_, V> {
    #[inline]
    fn get(&self, slot: &u32) -> Option<&V> {
        match self {
            Self::Fast(m) => m.get(slot),
            Self::Legacy(m) => m.get(slot),
        }
    }

    #[inline]
    fn contains_key(&self, slot: &u32) -> bool {
        match self {
            Self::Fast(m) => m.contains_key(slot),
            Self::Legacy(m) => m.contains_key(slot),
        }
    }

    #[inline]
    fn insert(&mut self, slot: u32, value: V) -> Option<V> {
        match self {
            Self::Fast(m) => m.insert(slot, value),
            Self::Legacy(m) => m.insert(slot, value),
        }
    }

    #[inline]
    fn remove(&mut self, slot: &u32) -> Option<V> {
        match self {
            Self::Fast(m) => m.remove(slot),
            Self::Legacy(m) => m.remove(slot),
        }
    }

    #[inline]
    fn retain(&mut self, f: impl FnMut(&u32, &mut V) -> bool) {
        match self {
            Self::Fast(m) => m.retain(f),
            Self::Legacy(m) => m.retain(f),
        }
    }

    #[inline]
    fn iter(&self) -> ShardIter<'_, V> {
        match self {
            Self::Fast(m) => ShardIter::Fast(m.iter()),
            Self::Legacy(m) => ShardIter::Legacy(m.iter()),
        }
    }
}

fn views_shard_opt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_VIEWS_SHARD_OPT"))
}

/// The slots that show a texture of the files' kind are found by the texture ([`Notes::ByWhat`]; `LARP_PC_VIEWS_OURS_INDEX=0`: by a look at
/// every slot's note).
fn views_ours_index() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_VIEWS_OURS_INDEX"))
}

/// The complete identity of a decoded buffer SRV. Format zero denotes raw.
/// For a typed SRV decode::buffer derives the texel size from the format.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct ReadKey {
    address: u64,
    count: u32,
    stride: u32,
    shift: u32,
    format: u32,
}

impl ReadKey {
    #[inline]
    fn of(v: &BufferView) -> Self {
        let format = match v.form {
            Form::Raw => 0,
            Form::Typed { format, .. } => format,
        };
        Self { address: v.address, count: v.count, stride: v.stride, shift: v.shift, format }
    }

    // Adapted from VK v0.9.2 FedTableSrvCache (GPL-3.0-or-later). Different
    // lengths at one base would otherwise compete for the same two slots.
    #[inline]
    fn index(&self, spread: bool, shifted: bool) -> usize {
        // Shifted raw views can end at the same byte. Use their actual
        // starts so they leave room for other reads of the aligned base.
        let start = if spread && shifted { self.address | u64::from(self.shift) } else { self.address };
        let base = (start.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 58) as usize;
        if spread { base ^ (self.count.wrapping_mul(0x9e37_79b9) >> 26) as usize } else { base }
    }
}

/// Both ways fit in a single cache line. A decoded view always has a
/// nonzero count, so a default key cannot match, even after begin().
#[repr(align(64))]
#[derive(Clone, Copy, Default)]
struct ReadSet([(ReadKey, u32); 2]);
const _: () = assert!(size_of::<ReadSet>() == 64);

/// Only decoded SRVs from records enter this cache. A raw view starts on
/// 16 bytes, so its low bits can hold the shift. Records have 16 stride
/// bits. Typed views need only the format (both stride and texel follow
/// from it). Bit 47 separates the two, above every valid title address.
#[derive(Clone, Copy, Default)]
struct ReadSlot {
    start: u64,
    count: u32,
    slot: u32,
}

impl ReadSlot {
    #[inline]
    fn start(key: ReadKey) -> u64 {
        const TYPED: u64 = super::space::SPAN;
        const _: () = assert!(TYPED == 1 << 47);
        debug_assert!(key.address < TYPED);
        if key.format == 0 {
            debug_assert!(key.address & 15 == 0 && key.shift < 16 && key.stride <= u32::from(u16::MAX));
            key.address | u64::from(key.shift) | u64::from(key.stride) << 48
        } else {
            key.address | TYPED | u64::from(key.format) << 48
        }
    }
}

#[repr(align(64))]
#[derive(Clone, Copy, Default)]
struct FourReads([ReadSlot; 4]);
const _: () = assert!(size_of::<FourReads>() == 64);

/// Both layouts use one 4 KiB allocation per recorder. The valid mask
/// invalidates all ways at a list boundary without clearing that storage.
enum Recent {
    Two(Box<[ReadSet; 64]>),
    Four(Box<[FourReads; 64]>),
}

impl Recent {
    #[inline]
    fn find(&self, index: usize, key: ReadKey) -> Option<u32> {
        match self {
            Self::Two(sets) => sets[index].0.iter().find(|p| p.0 == key).map(|p| p.1),
            Self::Four(sets) => {
                let start = ReadSlot::start(key);
                sets[index].0.iter().find(|p| p.start == start && p.count == key.count).map(|p| p.slot)
            }
        }
    }

    #[inline]
    fn insert(&mut self, index: usize, key: ReadKey, slot: u32, keep: bool) {
        match self {
            Self::Two(sets) => {
                let bucket = &mut sets[index].0;
                bucket[1] = if keep { bucket[0] } else { Default::default() };
                bucket[0] = (key, slot);
            }
            Self::Four(sets) => {
                let bucket = &mut sets[index].0;
                if keep {
                    bucket.copy_within(..3, 1);
                } else {
                    // First insert in a list (or OPT2 off). No stale way may hit.
                    bucket[1..].fill(ReadSlot::default());
                }
                bucket[0] = ReadSlot { start: ReadSlot::start(key), count: key.count, slot };
            }
        }
    }
}

/// A recorder owns its blocks. Within a list an ordinary buffer SRV in one of them
/// is immutable in both heaps. A slot used for a patch or a copy is never inserted.
pub(super) struct DrawViews {
    block: u64,
    used: u32,
    valid: u64,
    recent: Recent,
    written: u64,
    reused: u64,
}

impl DrawViews {
    pub(super) fn new() -> Self {
        static V2: OnceLock<bool> = OnceLock::new();
        Self::with_cache(*V2.get_or_init(|| super::dlss_inputs::says("LARP_PC_VIEWS_V2")))
    }

    fn with_cache(v2: bool) -> Self {
        let recent = if v2 {
            Recent::Four(Box::new([FourReads::default(); 64]))
        } else {
            Recent::Two(Box::new([ReadSet::default(); 64]))
        };
        Self { block: 0, used: BLOCK, valid: 0, recent, written: 0, reused: 0 }
    }

    pub(super) fn begin(&mut self, new_frame: bool) {
        self.valid = 0;
        if new_frame {
            self.used = BLOCK;
        }
    }

    #[inline]
    pub(super) fn take(&mut self, views: &Views, count: u32) -> u32 {
        debug_assert!(count <= BLOCK);
        if self.used + count > BLOCK {
            (self.block, self.used) = (views.blocks.take(), 0);
        }
        let slot = Views::ring_slot(self.block, self.used);
        self.used += count;
        slot
    }

    pub(super) fn report(&mut self, views: &Views) {
        if self.written != 0 {
            let count = std::mem::take(&mut self.written);
            views.counts.transient.fetch_add(count, Relaxed);
            views.counts.buffers.fetch_add(count, Relaxed);
        }
        if self.reused != 0 {
            views.counts.reused.fetch_add(std::mem::take(&mut self.reused), Relaxed);
        }
    }
}

impl Views {
    #[inline]
    pub(super) fn optimize(&self) -> bool {
        self.options.optimize
    }

    #[inline]
    pub(super) fn optimize2(&self) -> bool {
        self.options.opt2
    }

    /// Counts one more view of a kind: on this thread's own line, or (rollback) where all of them count.
    #[inline]
    fn one_more(&self, together: &AtomicU64, each: impl FnOnce(&ReadyWrites) -> &AtomicU64) {
        if self.options.tex {
            self.counts.one(each);
        } else {
            together.fetch_add(1, Relaxed);
        }
    }

    /// `tables`: the buffer the draws' tables are written to (t252), longer than [`WORDS`].
    pub(crate) fn new(
        device: &ID3D12Device,
        space: Arc<Space>,
        textures: Arc<Textures>,
        tables: Arc<Mapped>,
        files: Arc<Files>,
    ) -> Result<Arc<Views>, String> {
        Self::with(device, space, textures, tables, files, Options::new())
    }

    fn with(
        device: &ID3D12Device,
        space: Arc<Space>,
        textures: Arc<Textures>,
        tables: Arc<Mapped>,
        files: Arc<Files>,
        options: Options,
    ) -> Result<Arc<Views>, String> {
        let copies_at = space.reserve_near(COPIES)?;
        let copies = if lazy_copies() { None } else { Some(Copies::new(space.back_near(&copies_at)?)) };
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let mut v = Views {
            device: device.clone(),
            visible: Visible::new(device)?,
            deferred: None,
            plain: Heap::new(device, kind, SLOTS, false)?,
            guards: (space.shadows.is_some() && super::screen::on("LARP_PC_GUARD_OPT")).then(|| Guards::new(options.opt3)),
            texels: texels(device),
            shifts: Mapped::new(device, u64::from(LISTED) * 4)?,
            strides: Mapped::new(device, u64::from(LISTED) * 4)?,
            tables,
            // The initial null pass must write both mappings even when the first values are zero.
            shift_of: (0..SLOTS).map(|_| AtomicU8::new(u8::MAX)).collect(),
            stride_of: (options.metadata || options.defer).then(|| (0..SLOTS).map(|_| AtomicU32::new(u32::MAX)).collect()),
            kept: options.opt3.then(|| (0..TITLE).map(|_| AtomicBool::new(false)).collect()),
            options,
            short_of: (0..SLOTS).map(|_| AtomicU32::new(0)).collect(),
            va_of: (0..SLOTS).map(|_| AtomicU64::new(0)).collect(),
            len_of: (0..SLOTS).map(|_| AtomicU32::new(0)).collect(),
            texture_of: (0..SLOTS).map(|_| AtomicU32::new(0)).collect(),
            stands_in: (0..TITLE).map(|_| AtomicUsize::new(0)).collect(),
            vacant: Mutex::default(),
            told: (0..TITLE).map(|_| AtomicU64::new(0)).collect(),
            places: Places::new(TITLE),
            shapes: Shapes::new(SHAPES),
            described: Samplers::new(),
            sampled: Mutex::new((samplers::goes_by(), HashMap::new())),
            shows: Notes::new(views_ours_index(), TITLE),
            unborn: Mutex::default(),
            large: Mutex::default(),
            beside: Mutex::default(),
            turns: (0..TITLE).map(|_| AtomicU32::new(0)).collect(),
            whose: (0..TITLE).map(|_| AtomicU64::new(0)).collect(),
            waits: (0..TITLE).map(|_| AtomicU8::new(0)).collect(),
            keeps: ShardMap::new(views_shard_opt()),
            fades: fade::Fades::new(),
            old: Mutex::new(VecDeque::new()),
            frame: AtomicU64::new(0),
            went: AtomicU64::new(0),
            blocks: Blocks::new(u64::from((SLOTS - 1 - RING) / BLOCK)),
            copies_at,
            copies: Mutex::new(copies),
            space,
            textures,
            files,
            bare: Mutex::new(Vec::new()),
            any_bare: AtomicBool::new(false),
            scenes: Scenes::new(TITLE),
            loose: Mutex::new(Vec::new()),
            counts: Counts::default(),
            nulls: Mutex::new(HashMap::new()),
        };
        v.empty();
        let (window, at) = v.space.place_of_any(0).ok_or("the space has no first window")?;
        debug_assert_eq!(at, 0);
        v.raw(ARENA, window, 0, (ARENA_BYTES / 4) as u32);
        for (n, m) in [(0, &*v.tables), (1, &v.shifts), (STRIDES, &v.strides)] {
            v.raw(SYSTEM + n, &m.resource, 0, (m.bytes / 4) as u32);
        }
        v.says(ARENA, 0, 0, 0, 1);
        if v.options.defer {
            let of = v.stride_of.as_ref().ok_or("the strides have no shadow")?;
            v.deferred = Some(Box::new(Deferred::new(device, &v.plain, of)?));
            tracing::info!("PC renderer: deferring descriptor reuse for {FRAMES} frames (LARP_PC_DEFER_VIEWS=0 disables it)");
        }
        for s in 0..SAMPLER_SLOTS {
            v.sampler(s, &fallback_sampler(s, v.options.clamp));
        }
        let v = Arc::new(v);
        let me: Weak<Self> = Arc::downgrade(&v);
        v.files.shown_by(me);
        Ok(v)
    }

    /// The whole texture of the files that the title has a handle of, for a list that is recorded now.
    pub(crate) fn whole_file(&self, handle: u64) -> Option<FileTexture> {
        let t = self.files.now(handle, None, BRING)?;
        self.past(Keep::File(t.clone(), None));
        Some(t)
    }

    /// The same of a texture the title fills itself, by its memory. `known`: only one that was asked for before.
    pub(crate) fn whole_in_memory(&self, address: u64, shape: &[u32; 14], known: bool) -> Option<FileTexture> {
        self.whole_file(if known { self.files.known(address, shape) } else { self.files.plain(address, shape) }?)
    }

    /// Keeps something until no list reads it.
    fn past(&self, k: Keep) {
        self.old.lock().unwrap_or_else(|e| e.into_inner()).push_back((self.frame.load(Relaxed), k));
    }

    /// The heaps every list of ours sets.
    pub(crate) fn heaps(&self) -> [Option<ID3D12DescriptorHeap>; 2] {
        let visible = if let Some(d) = &self.deferred {
            let active = d.active.load(Acquire);
            BOUND.set((self.visible.seen.gpu, active));
            d.heap(&self.visible, active)
        } else {
            &self.visible
        };
        [Some(visible.seen.heap.clone()), Some(visible.samplers.heap.clone())]
    }

    #[inline]
    fn bound(&self) -> &Visible {
        let Some(d) = &self.deferred else { return &self.visible };
        let (first, index) = BOUND.get();
        d.heap(&self.visible, if first == self.visible.seen.gpu { index } else { d.active.load(Acquire) })
    }

    #[inline]
    pub(crate) fn card(&self, slot: u32) -> D3D12_GPU_DESCRIPTOR_HANDLE {
        self.bound().seen.card(slot)
    }
    #[inline]
    pub(crate) fn sampler_card(&self, slot: u32) -> D3D12_GPU_DESCRIPTOR_HANDLE {
        self.bound().samplers.card(slot)
    }
    /// A slot of the ring's block.
    #[inline]
    pub(crate) fn ring_slot(block: u64, n: u32) -> u32 {
        RING + block as u32 * BLOCK + n
    }

    /// Writes a view into both heaps. The plain one is the processor's to read, so the visible one gets a copy of what the driver
    /// made there: it need not make it twice. (The caller owns the slot, as for any write.)
    #[inline]
    fn write(&self, slot: u32, stride: u32, make: impl Fn(D3D12_CPU_DESCRIPTOR_HANDLE)) {
        self.write_with(slot, Some(stride), |seen| {
            make(self.plain.at(slot));
            if self.options.opt2 {
                // SAFETY: one slot of our own heaps, written just now in the plain one.
                unsafe { self.device.CopyDescriptorsSimple(1, seen.at(slot), self.plain.at(slot), D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) };
            } else {
                make(seen.at(slot));
            }
        });
    }

    // Used when only the visible heap gets a fractional mip view: the slot's stride stays.
    #[inline]
    fn write_pair(&self, slot: u32, write: impl FnOnce(&Heap)) {
        self.write_with(slot, None, write);
    }

    /// With [`Deferred`] a persistent slot's stride is written here and not in [`Self::says_all`]: a frame that ends between the
    /// two would leave the copy it turns away from with the new view and the old stride, or the other way round.
    #[inline]
    fn write_with(&self, slot: u32, stride: Option<u32>, write: impl FnOnce(&Heap)) {
        if let Some(d) = &self.deferred && slot < TITLE {
            let mut dirty = d.dirty.lock().unwrap_or_else(|e| e.into_inner());
            let active = d.active.load(Relaxed);
            let shadow = self.stride_of.as_ref().map(|s| &s[slot as usize]);
            let new = stride.filter(|&stride| shadow.is_none_or(|s| s.load(Relaxed) != stride));
            // (A list of this frame may be running: the slot says that it has no buffer before it loses it, and that it has one after.)
            let put = |when: bool| {
                if let Some(stride) = new && when {
                    d.strides(&self.strides, active).put(slot, stride);
                    if let Some(s) = shadow {
                        s.store(stride, Relaxed);
                    }
                }
            };
            put(new == Some(0));
            write(&d.heap(&self.visible, active).seen);
            put(new != Some(0));
            for (i, pending) in dirty.iter_mut().enumerate() {
                if i != active {
                    pending[slot as usize / 64] |= 1 << (slot % 64);
                }
            }
        } else {
            write(&self.bound().seen);
        }
    }

    /// Every slot shows nothing, before anybody has the views.
    fn empty(&self) {
        if !self.options.opt2 {
            return (0..SLOTS).for_each(|slot| self.null(slot, 4));
        }
        self.null(0, 4);
        (1..SLOTS).for_each(|slot| self.says(slot, 0, 0, 0, 0));
        let mut done = 1;
        while done < SLOTS {
            let count = done.min(SLOTS - done);
            // SAFETY: the first `done` slots of the plain heap are written, and those after them are not among them.
            unsafe { self.device.CopyDescriptorsSimple(count, self.plain.at(done), self.plain.at(0), D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) };
            done += count;
        }
        // SAFETY: all of one heap into the other, which is as long.
        unsafe { self.device.CopyDescriptorsSimple(SLOTS, self.visible.seen.at(0), self.plain.at(0), D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) };
    }

    /// A slot that shows nothing, for programs that read it as a view of this kind, or write to it.
    fn nothing(&self, slot: u32, unordered: bool, dimension: u32) {
        if !unordered {
            return self.null(slot, dimension.clamp(1, 10));
        }
        self.says(slot, 0, 0, 0, 0);
        let mut w = [0u32; 10];
        (w[0], w[1]) = (28, dimension);
        match dimension {
            decode::BUFFER => (w[0], w[4], w[8]) = (39, 1, 1),
            3 | 5 | 8 => w[4] = 1,
            2 | 4 => {}
            _ => w[1] = 4,
        }
        let desc = as_desc::<D3D12_UNORDERED_ACCESS_VIEW_DESC, 10>(&w);
        // SAFETY: a view of nothing in our own heap.
        self.write(slot, 0, |at| unsafe { self.device.CreateUnorderedAccessView(None, None, Some(&desc), at) });
        if let Some(g) = &self.guards {
            g.replace(slot, None);
        }
    }

    /// A slot of ours that shows nothing (for programs that only read it).
    pub(crate) fn null(&self, slot: u32, dimension: u32) {
        self.says(slot, 0, 0, 0, 0);
        let mut w = [0u32; 10];
        (w[0], w[1], w[2]) = (28, dimension, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING);
        match dimension {
            decode::BUFFER => (w[0], w[8]) = (39, 1),
            3 | 5 => (w[5], w[7]) = (1, 1),
            7 => w[5] = 1,
            10 => (w[5], w[7]) = (1, 1),
            _ => w[5] = 1,
        }
        let desc = as_desc::<D3D12_SHADER_RESOURCE_VIEW_DESC, 10>(&w);
        // SAFETY: a view of nothing in our own heap.
        self.write(slot, 0, |at| unsafe { self.device.CreateShaderResourceView(None, Some(&desc), at) });
        if let Some(g) = &self.guards {
            g.replace(slot, None);
        }
    }

    fn raw(&self, slot: u32, buffer: &ID3D12Resource, first: u64, dwords: u32) {
        for h in [&self.plain, &self.visible.seen] {
            raw_view(&self.device, buffer, first, dwords, h.at(slot));
        }
    }

    /// What programs and the recorder are told of the slot beside its view: the card's address of its bytes, the word with their short
    /// address, and its entries in the shift and stride lists.
    fn says(&self, slot: u32, va: u64, short: u32, shift: u32, stride: u32) {
        self.says_all(slot, va, 0, short, shift, stride);
    }

    /// The same of constants, so many bytes of them.
    fn says_all(&self, slot: u32, va: u64, size: u32, short: u32, shift: u32, stride: u32) {
        let at = slot as usize;
        // The writer owns its ring block or holds making(slot). The shadow survives descriptor copies, just like
        // the mappings: only says_all writes either list. A raw view's shift is 0, 4, 8 or 12 bytes, and a structure has its mark.
        if let Some(strides) = &self.stride_of {
            if !self.options.metadata || u32::from(self.shift_of[at].load(Relaxed)) * 4 != shift {
                self.shifts.put(slot, shift);
            }
            // (With copies of the heap a persistent slot's went with its view: [`Self::write_with`].)
            if (self.deferred.is_none() || slot >= TITLE) && strides[at].load(Relaxed) != stride {
                match &self.deferred {
                    Some(d) => d.ring_stride(self, slot, stride),
                    None => self.strides.put(slot, stride),
                }
                strides[at].store(stride, Relaxed);
            }
        } else {
            self.shifts.put(slot, shift);
            self.strides.put(slot, stride);
        }
        debug_assert!(va >> ADDRESS == 0);
        if let Some(stands) = self.stands_in.get(at) {
            stands.store(0, Release);
        }
        self.va_of[at].store(va | u64::from(size.clamp(1, 0x1_0000) - 1) << ADDRESS, Relaxed);
        self.len_of[at].store(0, Relaxed);
        self.short_of[at].store(short, Relaxed);
        self.shift_of[at].store((shift / 4) as u8, Release);
        if slot < TITLE {
            self.tell(slot);
        }
    }

    /// Writes the words with which tables name the view of persistent place `place`. (Whoever does so has [`Places::making`] of it.)
    fn tell(&self, place: u32) {
        let of = self.of(place);
        let plain = self.word(of, false);
        let packed = if self.options.tables {
            // Both words name the same short address. Only a slot number needs its shift.
            if plain == of { self.slot_word(of, true) } else { plain }
        } else {
            self.word(of, true)
        };
        let both = u64::from(plain) | u64::from(packed) << 32;
        let told = &self.told[place as usize];
        // Writers of this place are serialized by making, including notifications from its lender.
        if self.options.tables {
            if told.load(Relaxed) == both {
                return;
            }
            told.store(both, Relaxed);
        } else if told.swap(both, Relaxed) == both {
            return;
        }
        self.tables.put(place, plain);
        self.tables.put(place + TITLE, packed);
    }

    /// The slot with the view of persistent place `place`: its own, or that of the record it holds a copy of.
    #[inline]
    pub(crate) fn of(&self, place: u32) -> u32 {
        self.places.of(place)
    }

    /// The view of a persistent place is looked at soon ([`super::gbuffer_fast`]): has the processor fetch what [`Self::bytes`], [`Self::word`],
    /// [`Self::shift`] and [`Self::is_coming`] read, and what a copy of it is made from (`shown`: it is no view of constants, which need neither).
    #[inline]
    pub(super) fn soon(&self, place: u32, shown: bool) {
        use super::gbuffer_fast::soon;
        let slot = self.of(place);
        let at = slot as usize;
        soon(self.va_of.as_ptr().wrapping_add(at));
        soon(self.short_of.as_ptr().wrapping_add(at));
        if shown {
            soon(self.shift_of.as_ptr().wrapping_add(at));
            soon(self.waits.as_ptr().wrapping_add(at));
            // (A handle is no more than a number to us. NVIDIA's is the descriptor's address; where a driver's is not, this asks in vain.)
            soon(self.plain.at(slot).ptr as *const u64);
        }
    }

    /// Nerr beef-71 19a856a (GPL-3.0-or-later). A ready table may borrow its
    /// descriptor. Resolve that slot once and honour the same upload wait as slot_of.
    #[inline]
    pub(super) fn ready_view(&self, place: u32, want_shift: bool) -> (u64, u32) {
        let slot = self.of(place);
        if self.is_coming(slot) {
            self.bring(slot);
        }
        (self.card(slot).ptr, if want_shift { self.shift(slot) } else { 0 })
    }

    /// Slot `slot` has been written: whoever borrows it has the same words for it.
    fn tell_borrowers(&self, slot: u32) {
        for place in self.places.borrowers(slot) {
            let _making = self.places.making(place);
            self.tell(place);
        }
    }

    /// How many dwords behind a multiple of 16 bytes the bytes of a slot's raw view begin. (The mark of a structure is no shift.)
    #[inline]
    pub(crate) fn shift(&self, slot: u32) -> u32 {
        u32::from(self.shift_of[slot as usize].load(Acquire)) & 3
    }

    /// The word that names the slot itself; `packed`: the program takes a raw view's shift from it.
    #[inline]
    pub(crate) fn slot_word(&self, slot: u32, packed: bool) -> u32 {
        if packed { slot | self.shift(slot) << 28 } else { slot }
    }
    /// The word a table has for the slot: a short address where its constants have one.
    #[inline]
    pub(crate) fn word(&self, slot: u32, packed: bool) -> u32 {
        match self.short_of[slot as usize].load(Relaxed) {
            0 => self.slot_word(slot, packed),
            short => short,
        }
    }
    /// Whether the slot's constants are named by a short address in tables.
    #[inline]
    pub(crate) fn is_short(&self, slot: u32) -> bool {
        self.short_of[slot as usize].load(Relaxed) != 0
    }
    /// The card's address of the first byte the title's view shows (0: it is no view of bytes).
    #[inline]
    pub(crate) fn va(&self, slot: u32) -> u64 {
        self.bytes(slot).0
    }
    /// The same, and how many bytes there are, if they are constants (else 0).
    #[inline]
    pub(crate) fn bytes(&self, slot: u32) -> (u64, u32) {
        let word = self.va_of[slot as usize].load(Relaxed);
        let size = (word >> ADDRESS) as u32;
        (word & ((1 << ADDRESS) - 1), if size == 0 { 0 } else { size + 1 })
    }
    /// The number of the texture of ours the slot shows (0: none).
    #[inline]
    pub(super) fn texture_in(&self, slot: u32) -> u32 {
        self.texture_of[slot as usize].load(Relaxed)
    }
    /// The bytes of the slot's buffer view: the card's address and how many (0: it is none, or shows constants); and whether it is one for writing.
    #[inline]
    pub(super) fn bytes_in(&self, slot: u32) -> (u64, u64, bool) {
        let len = self.len_of[slot as usize].load(Relaxed);
        (self.va(slot), u64::from(len & !UNORDERED), len & UNORDERED != 0)
    }
    /// Shows a copy of the texture `tex` in a slot of the ring the way the engine's record shows the texture: the view's words. `None`: that is not to
    /// be had.
    ///
    /// # Safety
    /// As [`Self::record`].
    pub(super) unsafe fn copy_shown(&self, slot: u32, record: u64, tex: &Tex, copy: &ID3D12Resource) -> Option<[u32; 10]> {
        // SAFETY: the caller's.
        let words = match unsafe { self.read(record) }? {
            Says::Shader { desc, .. } => desc,
            Says::Placed { unordered: false, desc, .. } => Some(*placed_view(&desc).0),
            _ => return None,
        };
        let (words, _) = tex.view(words.as_ref(), false)?;
        self.turn(slot, None);
        self.texture(slot, copy, Some(&words), false);
        Some(words)
    }
    /// Shows all of a flat texture of ours in a slot of the ring, to be read.
    pub(super) fn picture(&self, slot: u32, picture: &ID3D12Resource) {
        // SAFETY: a plain query.
        let format = unsafe { picture.GetDesc() }.Format.0 as u32;
        self.turn(slot, None);
        self.texture(slot, picture, Some(&[format, D3D12_SRV_DIMENSION_TEXTURE2D.0 as u32, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, 0, 0, 1, 0, 0, 0, 0]), false);
    }
    /// Shows what lies behind an atlas of the lamps' shadows ([`Textures::lamp_history`]) in a slot of the ring, to be read and written.
    pub(super) fn lamp_history(&self, slot: u32, history: &ID3D12Resource) {
        self.turn(slot, None);
        // SAFETY: a slot nobody reads yet, and a texture that lives as long as the one it lies behind.
        unsafe { self.device.CreateUnorderedAccessView(history, None, None, self.place(slot)) };
    }
    /// CPU-only partner of a ring UAV used with ClearUnorderedAccessView.
    pub(super) fn pt_plain(&self, slot: u32) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        self.plain.at(slot)
    }
    /// Where the card finds a slot's view, to be written until the lists that use it are sent.
    pub(super) fn place(&self, slot: u32) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        self.bound().seen.at(slot)
    }
    /// Where the words of a ready table of the engine's that begins at a persistent record lie in the tables' buffer, in bytes.
    #[inline]
    pub(crate) fn table(first: u32, packed: bool) -> u64 {
        4 * (u64::from(first) + if packed { u64::from(TITLE) } else { 0 })
    }

    /// Writes a buffer view into a slot of either region. `false`: the card has no such view, the slot holds none.
    pub(crate) fn buffer(&self, slot: u32, v: &BufferView) -> bool {
        self.buffer_range(slot, v, v.own_bytes())
    }

    fn buffer_range(&self, slot: u32, v: &BufferView, own_bytes: u64) -> bool {
        // Most ranges already have a window. place_of_any also creates missing
        // windows, but checks for an existing one twice on its common path.
        let resolved = if self.options.opt2 { self.space.buffer_place(v.address) } else { None };
        let Some((mut window, mut at, mut room, va)) = resolved.or_else(|| {
            let existing = if self.options.optimize { self.space.place(v.address) } else { None };
            let (window, at) = existing.or_else(|| self.space.place_of_any(v.address))?;
            Some((window, at, self.space.room(v.address), self.space.va(v.address)))
        }) else {
            self.why_of("a buffer outside the title's space", || format!("slot {slot}: {v:?}"));
            self.nothing(slot, v.unordered, decode::BUFFER);
            return false;
        };
        let (format, element, raw) = match v.form {
            Form::Raw => (DXGI_FORMAT_R32_TYPELESS, 4, true),
            Form::Typed { format, texel } => (DXGI_FORMAT(format as i32), u64::from(texel), false),
        };
        if element == 12
            && at % 12 != 0
            && let Some(other) = self.space.on_twelve(v.address, 12 * u64::from(v.count))
        {
            (window, at, room) = other;
        }
        // Raw dwords and the usual typed formats have power-of-two sizes.
        // Keep the exact alignment check and both divisions for unusual sizes.
        let (first, available) = if self.options.opt3 && element.is_power_of_two() && at & (element - 1) == 0 {
            let shift = element.trailing_zeros();
            (at >> shift, room >> shift)
        } else {
            if at % element != 0 {
                self.counts.between.fetch_add(1, Relaxed);
                self.why_with(|| format!("a view of format {} that begins {} bytes behind a texel of its window", format.0, at % element));
                self.nothing(slot, v.unordered, decode::BUFFER);
                return false;
            }
            (at / element, room / element)
        };
        if !raw && self.texels[usize::from(v.unordered)] >> format.0 & 1 == 0 {
            self.why_of("a buffer in a format the card does not have for them", || format!("slot {slot}: {v:?}"));
            self.nothing(slot, v.unordered, decode::BUFFER);
            return false;
        }
        let count = u64::from(v.count).min(available) as u32;
        let guard = if v.unordered && count != 0 {
            let address = v.address;
            let len = u64::from(count) * element;
            if self.guards.is_none() {
                self.space.unordered_view(address, len);
                None
            } else if self.space.in_arena(address) && self.space.in_arena(address + len - 1) {
                None
            } else if let Some(shadows) = &self.space.shadows {
                // Include any leading alignment bytes and the actual clipped
                // extent, before either heap exposes a writable descriptor.
                shadows.guard(address, len, true);
                Some(Arc::new(WritableView { space: self.space.clone(), address, len }))
            } else {
                tracing::warn!(slot, address, len, "PC renderer: missing shadows while guarding a writable view");
                None
            }
        } else {
            None
        };
        let flags = |raw_flag| if raw { raw_flag } else { 0 };
        if v.unordered {
            let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: format,
                ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_UAV {
                        FirstElement: first,
                        NumElements: count,
                        Flags: D3D12_BUFFER_UAV_FLAGS(flags(D3D12_BUFFER_UAV_FLAG_RAW.0)),
                        ..Default::default()
                    },
                },
            };
            // SAFETY: a view inside a live window, in our own heap.
            self.write(slot, v.stride, |h| unsafe { self.device.CreateUnorderedAccessView(window, None, Some(&desc), h) });
        } else {
            let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: format,
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_SRV {
                        FirstElement: first,
                        NumElements: count,
                        StructureByteStride: 0,
                        Flags: D3D12_BUFFER_SRV_FLAGS(flags(D3D12_BUFFER_SRV_FLAG_RAW.0)),
                    },
                },
            };
            // SAFETY: as above.
            self.write(slot, v.stride, |h| unsafe { self.device.CreateShaderResourceView(window, Some(&desc), h) });
        }
        if let Some(g) = &self.guards {
            g.replace(slot, guard);
        }
        self.says(slot, va + u64::from(v.shift), 0, v.shift, v.stride);
        // (Not what the view shows past its end: that is nobody's, or its neighbour's.)
        let len = own_bytes.min(u64::from(count) * element).min(u64::from(!UNORDERED)) as u32;
        self.len_of[slot as usize].store(len | if v.unordered { UNORDERED } else { 0 }, Relaxed);
        true
    }

    fn constants(&self, slot: u32, address: u64, size: u32, says: &Says, last: bool) {
        let (mut va, mut short) = (0, 0);
        let mut desc = D3D12_CONSTANT_BUFFER_VIEW_DESC::default();
        // One lookup for memory that is there and stays: [`Self::stands`] has nothing to see to, and there is nothing to copy.
        let there = if self.options.tex && address % 16 == 0 && size != 0 && !self.space.may_go(address) {
            self.space.backed_view(address, size.into())
        } else {
            None
        };
        // (The engine empties records of its pools with constants of nothing.)
        if address == 0 || size == 0 {
        } else if let Some((at, named)) = there {
            (va, short) = (at, short_word(named));
            if va % 256 == 0 {
                desc = D3D12_CONSTANT_BUFFER_VIEW_DESC { BufferLocation: va, SizeInBytes: size.min(65536).next_multiple_of(256) };
            } else {
                self.counts.off.fetch_add(1, Relaxed);
            }
        } else if address % 16 == 0 && self.space.place_of_any(address).is_some() {
            self.stands(slot, address, u64::from(size), says, last);
            va = self.space.va(address);
            short = self.space.short(address, u64::from(size)).map_or(0, short_word);
            if short == 0 && self.space.backed(address, u64::from(size)) {
                match self.copy_constants(slot, address, size) {
                    Some(addresses) => (va, short) = addresses,
                    None => {
                        self.counts.long.fetch_add(1, Relaxed);
                        self.why("constants the programs cannot name");
                    }
                }
            }
            // A card of a PC takes constants from multiples of 256 bytes only. For those between them (in the game's files they begin on 16) the
            // recorder makes copies, where a program wants more than their short address.
            if va % 256 == 0 {
                desc = D3D12_CONSTANT_BUFFER_VIEW_DESC { BufferLocation: va, SizeInBytes: size.min(65536).next_multiple_of(256) };
            } else {
                self.counts.off.fetch_add(1, Relaxed);
            }
        } else {
            self.why_of("constants where none can be", || format!("slot {slot}: {size} bytes at {address:#x}"));
        }
        // SAFETY: a view inside a live window (or of nothing), in our own heap.
        self.write(slot, 0, |at| unsafe { self.device.CreateConstantBufferView(Some(&desc), at) });
        if let Some(g) = &self.guards {
            g.replace(slot, None);
        }
        self.says_all(slot, va, size, short, 0, 0);
    }

    /// Copies constants out of the title's own memory, for as long as `slot` shows them: where the copy lies.
    fn copy_constants(&self, slot: u32, address: u64, size: u32) -> Option<(u64, u32)> {
        let size = size.min(65536);
        let mut copies = self.copies.lock().unwrap_or_else(|e| e.into_inner());
        let c = match &mut *copies {
            Some(c) => c,
            None => {
                let memory = self.space.back_near(&self.copies_at)
                    .inspect_err(|why| tracing::warn!(why, "PC renderer: could not allocate the constants copy buffer")).ok()?;
                copies.insert(Copies::new(memory))
            }
        };
        let at = c.place(slot, size, self.frame.load(Relaxed))?;
        // SAFETY: a place of its own for this many bytes; the title's bytes are there, as their record says.
        unsafe {
            if !self.space.read(address, (c.memory.cpu + at as usize) as *mut u8, u64::from(size)) {
                return None;
            }
        }
        self.counts.copied.fetch_add(1, Relaxed);
        self.counts.copied_bytes.fetch_add(u64::from(size), Relaxed);
        Some((c.memory.va + at, short_word(c.memory.short + at)))
    }

    /// Shows constants of ours in a slot of the ring.
    pub(crate) fn copied(&self, slot: u32, va: u64, size: u32) {
        let desc = D3D12_CONSTANT_BUFFER_VIEW_DESC { BufferLocation: va, SizeInBytes: size.min(65536).next_multiple_of(256) };
        self.len_of[slot as usize].store(0, Relaxed);
        self.texture_of[slot as usize].store(0, Relaxed);
        // SAFETY: a view of a buffer of ours that stays, in our own heap.
        unsafe { self.device.CreateConstantBufferView(Some(&desc), self.bound().seen.at(slot)) };
        if let Some(g) = &self.guards {
            // The plain descriptor is untouched. Only the visible copy goes.
            g.copied(slot, std::iter::once(NULL));
        }
    }

    /// A ring slot never enters loose or bare. It needs no saved copy of the record.
    fn stand_draw(&self, address: u64, len: u64) {
        if !self.space.backed(address, len)
            && let Err(why) = self.space.show(address, len, Wants::Always("a draw's view"))
        {
            self.why_with(|| format!("memory that cannot be shown: {}", why.split(" at ").next().unwrap_or(&why)));
        }
    }

    /// Sees to it that memory stands behind bytes a slot shows: the title's own where nobody says that a buffer lies there.
    fn stands(&self, slot: u32, address: u64, len: u64, says: &Says, last: bool) {
        let ring = Self::of_ring(slot);
        if ring && self.options.ring {
            return self.stand_draw(address, len);
        }
        if last && !ring && !self.space.backed(address, len) && pieces::around(address as usize).is_none() {
            // Not streamed memory: whoever puts a buffer there says so, if late, and the view shows its place already. (To be shown now, the page would
            // have to be opened by its address, while others write into it. See [`pieces`].)
            self.why_of("a view of streamed memory nobody has said anything about yet", || format!("slot {slot}: {len} bytes at {address:#x}"));
            return;
        }
        if (ring || last) && !self.space.backed(address, len) {
            // (What a draw names has no buffer, or nobody will say so any more.)
            let wants = if ring { Wants::Always("a draw's view") } else { Wants::Perhaps };
            if let Err(why) = self.space.show(address, len, wants) {
                self.why_with(|| format!("memory that cannot be shown: {}", why.split(" at ").next().unwrap_or(&why)));
                return;
            }
        }
        if self.space.backed(address, len) {
            if !ring && self.space.may_go(address) {
                /// When there are so many, those that were written over since go.
                const MANY: usize = 1024;
                let mut loose = self.loose.lock().unwrap_or_else(|e| e.into_inner());
                if loose.len() >= MANY && loose.len().is_power_of_two() {
                    loose.retain(|(_, slot, turn, _)| self.turns[*slot as usize].load(Relaxed) == *turn);
                }
                loose.push(([address, len], slot, self.turns[slot as usize].load(Relaxed), says.clone()));
            }
        } else if !ring && !last {
            // (The engine writes a buffer's views before it says that it made it.)
            let turn = self.turns[slot as usize].load(Relaxed);
            self.bare.lock().unwrap_or_else(|e| e.into_inner()).push((Instant::now(), slot, turn, says.clone()));
            self.any_bare.store(true, Relaxed);
        }
    }

    fn texture(&self, slot: u32, resource: &ID3D12Resource, words: Option<&[u32; 10]>, unordered: bool) {
        if unordered {
            let d = words.map(as_desc::<D3D12_UNORDERED_ACCESS_VIEW_DESC, 10>);
            // SAFETY: a view of a live texture (the slot keeps it), in our own heap.
            self.write(slot, 0, |at| unsafe { self.device.CreateUnorderedAccessView(resource, None, d.as_ref().map(std::ptr::from_ref), at) });
        } else {
            let d = words.map(as_desc::<D3D12_SHADER_RESOURCE_VIEW_DESC, 10>);
            // SAFETY: as above.
            self.write(slot, 0, |at| unsafe { self.device.CreateShaderResourceView(resource, d.as_ref().map(std::ptr::from_ref), at) });
        }
        if let Some(g) = &self.guards {
            g.replace(slot, None);
        }
        self.says(slot, 0, 0, 0, 0);
        if let Some(stands) = self.stands_in.get(slot as usize) {
            stands.store(resource.as_raw() as usize, Release);
        }
    }

    /// Writes the title's sampler into its slot.
    fn sampler(&self, slot: u32, desc: &D3D12_SAMPLER_DESC) {
        if slot < SAMPLER_SLOTS {
            // SAFETY: an in-range sampler. Rotation cannot race either the shadow or the active write.
            unsafe {
                if let Some(d) = &self.deferred {
                    let _writing = d.dirty.lock().unwrap_or_else(|e| e.into_inner());
                    self.device.CreateSampler(desc, d.plain_samplers.at(slot));
                    self.device.CreateSampler(desc, d.heap(&self.visible, d.active.load(Relaxed)).samplers.at(slot));
                } else {
                    self.device.CreateSampler(desc, self.visible.samplers.at(slot));
                }
            }
        }
    }

    /// Tells the card of all of them again where what is added to their level has changed: another upscaler, another part of the output that is drawn.
    /// (A frame on its way may see either. From Tequila's `sampler.rs`, GPL-3.0-or-later.)
    fn samplers_anew(&self) {
        let now = samplers::goes_by();
        let mut sampled = self.sampled.lock().unwrap_or_else(|e| e.into_inner());
        if std::mem::replace(&mut sampled.0, now) == now {
            return;
        }
        for (&slot, record) in &sampled.1 {
            if let Some(desc) = self.described.read(record) {
                self.sampler(slot, &desc);
            }
        }
        tracing::info!("PC renderer: {} samplers go by what is drawn now", sampled.1.len());
    }

    /// The slot shows something else from now on: what it showed goes when no list reads it. Its turn.
    fn turn(&self, slot: u32, keep: Option<Keep>) -> u32 {
        let of = if let Some(Keep::Ours(t)) = &keep { t.id } else { 0 };
        if let Some(texture) = self.texture_of.get(slot as usize) {
            texture.store(of, Relaxed);
        }
        // (A draw's view is gone before any texture it can show.)
        if Self::of_ring(slot) {
            return 0;
        }
        // making(slot) excludes both a new owner and a delayed file arrival.
        // Even an empty slot must invalidate callbacks from the previous turn.
        if keep.is_none() && self.unkept(slot) {
            return self.advance_turn(slot);
        }
        let mut shard = self.keeps.lock(slot);
        let turn = self.advance_turn(slot);
        let before = self.replace_keep(&mut shard, slot, keep);
        drop(shard);
        if matches!(before, Some(Keep::File(_, Some(_)))) {
            self.cancel_fade(slot);
        }
        if let Some(k) = before {
            self.past(k);
        }
        turn
    }

    #[inline]
    fn unkept(&self, slot: u32) -> bool {
        self.kept.as_ref().is_some_and(|kept| !kept[slot as usize].load(Acquire))
    }

    fn replace_keep(&self, shard: &mut ShardGuard<'_, Keep>, slot: u32, keep: Option<Keep>) -> Option<Keep> {
        let present = keep.is_some();
        let before = match keep {
            Some(k) => shard.insert(slot, k),
            None => shard.remove(&slot),
        };
        // (It is set under the shard's lock only, which the caller has.)
        if let Some(stands) = self.stands_in.get(slot as usize)
            && stands.load(Relaxed) & SEEN_KEPT != 0
        {
            stands.fetch_and(!SEEN_KEPT, Release);
        }
        if present != before.is_some() && let Some(kept) = &self.kept {
            kept[slot as usize].store(present, Release);
        }
        before
    }

    fn advance_turn(&self, slot: u32) -> u32 {
        let turn = self.turns[slot as usize].fetch_add(1, Relaxed) + 1;
        self.waits[slot as usize].store(0, Release);
        turn
    }

    /// What the record at `record` says; `None`: nothing (one that was never written).
    ///
    /// # Safety
    /// `record` is a view record of the engine's, readable for 32 bytes, that nobody writes meanwhile.
    pub(crate) unsafe fn read(&self, record: u64) -> Option<Says> {
        // SAFETY: the caller's.
        records::read(&self.shapes, &unsafe { get::<Words>(record as usize) })
    }

    /// The address and size of the constants the record at `record` is of, if it is of constants.
    ///
    /// # Safety
    /// As [`Self::read`].
    #[inline]
    pub(crate) unsafe fn constants_at(record: u64) -> Option<(u64, u32)> {
        // SAFETY: the caller's.
        records::constants_of(&unsafe { get::<Words>(record as usize) })
    }

    /// The engine put a record into one of its ready tables: at `record`, which is its persistent place `place`.
    ///
    /// # Safety
    /// As [`Self::read`].
    pub(crate) unsafe fn entry(&self, place: u32, record: u64) {
        // SAFETY: the caller's.
        let borrowed = unsafe { self.write_entry(place, record) };
        if self.options.tex {
            return self.counts.one(|counts| if borrowed { &counts.borrowed } else { &counts.own });
        }
        let counts = self.counts.ready_writes(self.options.optimize);
        if borrowed { &counts.borrowed } else { &counts.own }.fetch_add(1, Relaxed);
    }

    /// As [`Self::entry`], returning whether this place could borrow its view.
    unsafe fn write_entry(&self, place: u32, record: u64) -> bool {
        // SAFETY: the caller's.
        let w = unsafe { get::<Words>(record as usize) };
        let sum = (place < TITLE && self.options.tables).then(|| records::sum(&w));
        // A structure's view is asked for by the place's own number, so it stands there and is never borrowed.
        let structure = scenes::on() && records::structure_of(&w).is_some();
        // A self-originating record cannot borrow. Go straight to the normal
        // record path, which takes making(place) when rebuilding its own view.
        if place < TITLE && !structure && let Some(lender) = records::origin(&w) {
            if let Some(id) = self.texture_of.get(lender as usize).map(|t| t.load(Relaxed)).filter(|&id| id != 0) {
                self.textures.touch_id(id);
            }
            if !self.options.opt3 || lender != place {
                let sum = sum.unwrap_or_else(|| records::sum(&w));
                // As a rule the place borrows from there already. Then nothing is written, and nobody need be kept out.
                // Never mutate `places` without holding `making(place)`: only a pure read-only check may skip the lock.
                if self.options.opt2 && self.places.still_borrows(place, lender, sum) {
                    return true;
                }
                let mut making = self.places.making(place);
                if let Some(anew) = self.places.borrow(place, lender, sum) {
                    if anew {
                        self.tell(place);
                        // Its record is no longer of a structure: a later build must not write into the place's slot.
                        self.scenes.forget(place);
                        // making -> lent is the normal lock order. Keep making across the common case of no borrowers.
                        // Never hold it while rebuilding another place, which can even belong to this same shard.
                        let borrowers = if self.options.borrow { Some(self.places.written(place, 0)) } else { None };
                        if borrowers.as_ref().is_none_or(|b| !b.is_empty()) {
                            drop(making);
                            let borrowers = borrowers.unwrap_or_else(|| self.places.written(place, 0));
                            // SAFETY: the caller's.
                            unsafe { self.give_views(place, borrowers, record) };
                            making = self.places.making(place);
                        }
                        // (Its lender may have been written meanwhile, and the place have a view of its own again: that stays, and what it shows.)
                        if self.of(place) != place {
                            if self.guards.as_ref().is_some_and(|g| g.has(place))
                                || self.kept.as_ref().map_or_else(
                                    || self.keeps.lock(place).contains_key(&place),
                                    |kept| kept[place as usize].load(Acquire),
                                )
                            {
                                // Programs can still find the old slot by number. Keep its texture or
                                // writable range until no list reads it and vacate clears both heaps.
                                // (It may stand there from an earlier time it borrowed: lists have read it since.)
                                let mut vacant = self.vacant.lock().unwrap_or_else(|e| e.into_inner());
                                vacant.retain(|&(_, other)| other != place);
                                vacant.push_back((self.frame.load(Relaxed), place));
                            } else if self.options.borrow {
                                // No keep to remove, and making excludes a new one. Invalidate delayed arrivals as turn(None) does.
                                self.texture_of[place as usize].store(0, Relaxed);
                                self.advance_turn(place);
                            } else {
                                self.turn(place, None);
                            }
                        }
                        drop(making);
                    }
                    return true;
                }
            }
        }
        // SAFETY: the caller's.
        unsafe { self.record_with(place, record, sum.map(|s| (&w, s))) };
        if place < TITLE
            && let Some(id) = self.texture_of.get(place as usize).map(|t| t.load(Relaxed)).filter(|&id| id != 0)
        {
            self.textures.touch_id(id);
        }
        false
    }

    /// The own slots of places that have borrowed another's for [`FRAMES`] show nothing from now on, and their textures go.
    fn vacate(&self, now: u64) {
        let mut done = Vec::new();
        {
            let mut vacant = self.vacant.lock().unwrap_or_else(|e| e.into_inner());
            while vacant.front().is_some_and(|(since, _)| since + FRAMES <= now) {
                done.extend(vacant.pop_front().map(|(_, place)| place));
            }
        }
        for place in done {
            let _making = self.places.making(place);
            if self.of(place) != place {
                self.turn(place, None);
                self.null(place, 4);
                self.counts.vacated.fetch_add(1, Relaxed);
            }
        }
    }

    #[inline]
    fn keep_matches(keep: Option<&Keep>, stood: usize) -> bool {
        let is = |r: &ID3D12Resource| r.as_raw() as usize == stood;
        match keep {
            Some(Keep::Ours(t)) => is(&t.resource) || t.twins().is_some_and(|t| t.all().any(is)),
            Some(Keep::File(t, _)) => is(t.resource()),
            None => false,
        }
    }

    /// Whether the slot shows a texture that it does not keep alive.
    fn is_stale(&self, slot: u32) -> bool {
        let stands = &self.stands_in[slot as usize];
        if !unsure(stands.load(Acquire)) {
            return false;
        }
        let shard = self.keeps.lock(slot);
        !self.found_kept(shard.get(&slot), stands)
    }

    /// Whether what stands there is what the slot keeps, or nothing. If it is the texture itself, that is noted beside the address ([`SEEN_KEPT`]).
    /// `keep`: the slot's, whose shard the caller has locked.
    #[inline]
    fn found_kept(&self, keep: Option<&Keep>, stands: &AtomicUsize) -> bool {
        let stood = stands.load(Acquire) & !SEEN_KEPT;
        if stood == 0 {
            return true;
        }
        if !Self::keep_matches(keep, stood) {
            return false;
        }
        // (What is beside a texture comes and goes while the slot keeps the texture: looked at every time.)
        let itself = match keep {
            Some(Keep::Ours(t)) => t.resource.as_raw() as usize == stood,
            Some(Keep::File(..)) => true,
            None => false,
        };
        if self.options.tex && itself {
            // (Not if somebody has just written another view: that one is looked at next time.)
            let _ = stands.compare_exchange(stood, stood | SEEN_KEPT, Release, Relaxed);
        }
        true
    }

    fn evict_if_stale(&self, slot: u32) {
        // (Whoever writes it has this, and may have been between the two.)
        let _making = self.places.making(slot);
        if self.is_stale(slot) {
            if self.counts.stale.fetch_add(1, Relaxed) < 32 {
                tracing::warn!("PC renderer: slot {slot} (of {}) showed a texture that it did not keep: {:?}", self.of(slot), self.shown(slot));
            }
            self.turn(slot, None);
            self.null(slot, 4);
        }
    }

    /// Looks through some of the slots in each frame, through all in [`ROUND`]: one that shows a texture it does not keep would have the card read
    /// memory that is gone, and lose the device. It shows nothing instead, and the log hears of it.
    fn look_through(&self, now: u64) {
        self.look_through_with(now, sweep_opt());
    }

    fn look_through_with(&self, now: u64, batched: bool) {
        let each = TITLE.div_ceil(ROUND);
        let first = (now % u64::from(ROUND)) as u32 * each;
        let end = (first + each).min(TITLE);
        if first >= end {
            return;
        }
        if !batched {
            for slot in first..end {
                if self.is_stale(slot) {
                    self.evict_if_stale(slot);
                }
            }
            return;
        }
        thread_local! {
            static SWEEP: std::cell::RefCell<(Vec<u32>, Vec<u32>, Vec<u32>)> = const {
                std::cell::RefCell::new((Vec::new(), Vec::new(), Vec::new()))
            };
        }
        let candidates = SWEEP.with_borrow_mut(|(nonzero, grouped, stale)| {
            nonzero.clear();
            let mut counts = [0usize; SHARDS];
            for (i, atom) in self.stands_in[first as usize..end as usize].iter().enumerate() {
                if unsure(atom.load(Acquire)) {
                    let slot = first + i as u32;
                    nonzero.push(slot);
                    counts[slot as usize % SHARDS] += 1;
                }
            }
            if nonzero.is_empty() {
                return None;
            }
            let mut offsets = [0usize; SHARDS + 1];
            for s in 0..SHARDS {
                offsets[s + 1] = offsets[s] + counts[s];
            }
            let mut write = offsets;
            grouped.resize(nonzero.len(), 0);
            for &slot in nonzero.iter() {
                let s = slot as usize % SHARDS;
                grouped[write[s]] = slot;
                write[s] += 1;
            }
            stale.clear();
            for s in 0..SHARDS {
                let (from, to) = (offsets[s], offsets[s + 1]);
                if from == to {
                    continue;
                }
                let shard = self.keeps.lock_shard(s);
                for &slot in &grouped[from..to] {
                    if !self.found_kept(shard.get(&slot), &self.stands_in[slot as usize]) {
                        stale.push(slot);
                    }
                }
            }
            if stale.is_empty() {
                None
            } else {
                stale.sort_unstable();
                Some(stale.clone())
            }
        });
        if let Some(found) = candidates {
            for slot in found {
                self.evict_if_stale(slot);
            }
        }
    }

    /// The engine wrote its persistent record `place`, at `record`.
    ///
    /// # Safety
    /// As [`Self::read`].
    pub(crate) unsafe fn record(&self, place: u32, record: u64) {
        // SAFETY: the caller's.
        unsafe { self.record_with(place, record, None) };
    }

    /// Only the caller's own record is stable across the call. A detached borrower's words are always read under its own lock.
    unsafe fn record_with(&self, place: u32, record: u64, cached: Option<(&Words, u64)>) {
        self.one_more(&self.counts.records, |w| &w.records);
        if !self.options.tables || self.counts.highest.load(Relaxed) < u64::from(place) {
            self.counts.highest.fetch_max(u64::from(place), Relaxed);
        }
        if place >= TITLE {
            self.counts.beyond.fetch_add(1, Relaxed);
            return;
        }
        let words;
        // SAFETY: the caller's, including the promise that nobody writes this record meanwhile.
        unsafe {
            let (w, sum) = if let Some(pair) = cached {
                pair
            } else {
                words = get::<Words>(record as usize);
                (&words, records::sum(&words))
            };
            self.give_views(place, self.places.written(place, sum), record);
            self.own_view(place, record, self.options.tables.then_some(w));
        }
    }

    /// Rebuild the borrowers detached by Places::written, outside the lender's locks.
    ///
    /// # Safety
    /// As [`Self::read`], for every record of the heap.
    unsafe fn give_views(&self, place: u32, borrowers: Vec<u32>, record: u64) {
        for borrower in borrowers {
            self.counts.given.fetch_add(1, Relaxed);
            // SAFETY: the caller's. (If the engine writes it just now, it says so afterwards, and the view is made again.)
            unsafe { self.own_view(borrower, record - 32 * u64::from(place) + 32 * u64::from(borrower), None) };
        }
    }

    /// The engine gave back `place`, with its record at `record`, and no list reads it any more: what it showed is kept alive for it no longer.
    ///
    /// # Safety
    /// As [`Self::read`], for every record of the heap.
    pub(crate) unsafe fn given_back(&self, place: u32, record: u64) {
        // (Most show buffers, or a file's texture that is gone already.)
        if self.unkept(place) && self.guards.as_ref().is_none_or(|g| !g.has(place)) {
            return;
        }
        match self.keeps.lock(place).get(&place) {
            None if self.guards.as_ref().is_none_or(|g| !g.has(place)) => return,
            Some(Keep::Ours(t)) if Arc::strong_count(t) == 1 => {
                self.counts.ended.fetch_add(1, Relaxed);
                self.counts.ended_bytes.fetch_add(t.bytes(), Relaxed);
            }
            _ => {}
        }
        // (A ready table with a copy of the record goes on showing what that says.)
        // SAFETY: the caller's.
        unsafe { self.give_views(place, self.places.written(place, 0), record) };
        let _making = self.places.making(place);
        self.turn(place, None);
        self.null(place, 4);
    }

    /// These textures of ours (by their numbers) go now: what still shows one, a place whose record speaks of an object that is gone, shows nothing.
    /// (No list is begun that the card is not through with, and none begins until this returns.)
    pub(crate) fn let_go_of(&self, these: &HashSet<u32>) {
        // Copies of views that were made for a draw may show them too.
        self.went.fetch_add(1, Relaxed);
        self.empty_slots_of(these);
        let is = |k: &Keep| matches!(k, Keep::Ours(t) if these.contains(&t.id));
        let gone: VecDeque<_> = {
            let mut old = self.old.lock().unwrap_or_else(|e| e.into_inner());
            if self.options.retire {
                let mut gone = VecDeque::new();
                for _ in 0..old.len() {
                    let Some(entry) = old.pop_front() else {
                        tracing::warn!("PC renderer: view retirement queue emptied before all entries were examined");
                        break;
                    };
                    if is(&entry.1) { gone.push_back(entry) } else { old.push_back(entry) }
                }
                gone
            } else {
                let (gone, others) = old.drain(..).partition(|(_, k)| is(k));
                *old = others;
                gone
            }
        };
        // (Released outside the lock.)
        drop(gone);
    }

    /// What still shows one of these textures of ours shows nothing: their objects are long gone, and so are the lists from before that. How many
    /// places there were. (Lists may be recorded meanwhile: what the places kept goes with the frames, as what is written over does.)
    pub(crate) fn outlived(&self, these: &HashSet<u32>) -> usize {
        self.empty_slots_of(these)
    }

    fn empty_slots_of(&self, these: &HashSet<u32>) -> usize {
        let is = |k: &Keep| matches!(k, Keep::Ours(t) if these.contains(&t.id));
        let shard = |slot: u32| self.keeps.lock(slot);
        let mut count = 0;
        let slots: Vec<u32> = if self.options.retire {
            let mut slots = Vec::new();
            for n in 0..SHARDS as u32 {
                slots.extend(shard(n).iter().filter(|(_, k)| is(k)).map(|(&slot, _)| slot));
            }
            slots
        } else {
            (0..SHARDS as u32).flat_map(|n| shard(n).iter().filter(|(_, k)| is(k)).map(|(&slot, _)| slot).collect::<Vec<_>>()).collect()
        };
        for slot in slots {
            let _making = self.places.making(slot);
            // (Somebody may have written another view there meanwhile.)
            if shard(slot).get(&slot).is_some_and(is) {
                self.turn(slot, None);
                self.null(slot, 4);
                count += 1;
            }
        }
        count
    }

    /// Writes the view the record of `place` speaks of, at `record`, into the place's own slot.
    ///
    /// # Safety
    /// As [`Self::read`].
    unsafe fn own_view(&self, place: u32, record: u64, cached: Option<&Words>) {
        {
            let _making = self.places.making(place);
            self.places.own(place);
            if !(self.options.tex && cached.is_some_and(|words| self.own_read(place, words))) {
                // SAFETY: the caller's.
                let says = match cached {
                    Some(words) => records::read(&self.shapes, words),
                    None => unsafe { self.read(record) },
                };
                match says {
                    Some(r) => self.describe(place, &r),
                    None => {
                        self.scenes.forget(place);
                        self.turn(place, None);
                        self.null(place, 4);
                    }
                }
            }
        }
        self.tell_borrowers(place);
    }

    /// The usual record of a ready table's own: bytes of memory that is there and stays, for shaders to read. The view is made from the words as they
    /// are, and nothing of them has to be kept. `false`: it is another one, or [`Self::stands`] has to see to its memory. Nothing was written then.
    #[inline]
    fn own_read(&self, place: u32, w: &Words) -> bool {
        if !placed_srv(w) {
            return false;
        }
        let Some(v) = self.placed_buffer(w) else { return false };
        let bytes = v.own_bytes();
        if self.space.may_go(v.address) || !self.space.backed(v.address, bytes) {
            return false;
        }
        self.scenes.forget(place);
        self.turn(place, None);
        self.one_more(&self.counts.buffers, |w| &w.buffers);
        self.buffer_range(place, &v, bytes);
        true
    }

    /// Writes what `r` describes into the slot (a file texture later).
    pub(crate) fn describe(&self, slot: u32, r: &Says) {
        self.describe_with(slot, r, false);
    }

    fn describe_with(&self, slot: u32, r: &Says, last: bool) {
        if slot < TITLE {
            if scenes::on() && let Some(at) = structure_in(r) {
                return self.structure(slot, at);
            }
            self.scenes.forget(slot);
        }
        match r {
            Says::Constant { address, size } => {
                self.one_more(&self.counts.constants, |w| &w.constants);
                self.turn(slot, None);
                self.constants(slot, self.space.title_address(*address), *size, r, last);
            }
            Says::Shader { resource, desc } | Says::Unordered { resource, desc } => {
                let unordered = matches!(r, Says::Unordered { .. });
                match resource.what() {
                    Some(What::Buffer { address, bytes }) => {
                        self.turn(slot, None);
                        // (No description: the whole buffer, raw.)
                        let words = desc.unwrap_or_else(|| whole_buffer(bytes, unordered));
                        self.described_buffer(slot, &words, unordered, address, r, last);
                    }
                    Some(What::Texture { desc: shape, .. }) if Shape::of(&shape).drawn() || unordered => {
                        self.own(slot, resource.object, &shape, desc.as_ref(), unordered);
                    }
                    Some(What::Texture { desc: shape, address }) => {
                        // (Said first: whoever makes the texture ours looks for it after that.)
                        self.note(slot, resource.object as u64, r);
                        if let Some(t) = self.textures.get(resource.object) {
                            if self.options.opt3 {
                                let tex = self.textures.check_fit(resource.object, &shape, t);
                                self.own_with(slot, resource.object, &shape, desc.as_ref(), false, tex);
                            } else {
                                drop(t);
                                self.own(slot, resource.object, &shape, desc.as_ref(), false);
                            }
                        } else if files::is_handle(address) {
                            self.streamed(slot, address, desc.as_ref());
                        } else {
                            self.in_memory(slot, address, &shape, desc.as_ref());
                        }
                    }
                    None => {
                        self.turn(slot, None);
                        // (Without an object it is one of the engine's views of nothing.)
                        if resource.object != 0 {
                            self.why_of("a view of an object that is gone", || format!("slot {slot}: {:#x} as {desc:?}", resource.object));
                        }
                        self.nothing(slot, unordered, desc.map_or(4, |d| d[1]));
                    }
                }
            }
            Says::Placed { unordered, resource, desc } => {
                let (words, memory) = placed_view(desc);
                let address = self.space.title_address(memory);
                if resource[0] == D3D12_RESOURCE_DIMENSION_BUFFER.0 as u32 {
                    self.turn(slot, None);
                    self.described_buffer(slot, words, *unordered, address, r, last);
                } else if let Some(object) = self.textures.target_at(address)
                    && let Some(What::Texture { desc: shape, .. }) = resources::what(object)
                {
                    self.own(slot, object, &shape, Some(words), *unordered);
                } else if *unordered {
                    self.turn(slot, None);
                    self.why("a texture shaders write in memory without an object");
                    self.nothing(slot, true, words[1]);
                } else if address == 0 {
                    self.turn(slot, None);
                    self.counts.empty.fetch_add(1, Relaxed);
                    self.null(slot, words[1].clamp(2, 10));
                } else {
                    self.note(slot, address, r);
                    match self.textures.copied_at(address).map(|o| (o, resources::what(o))) {
                        Some((object, Some(What::Texture { desc: shape, .. }))) => self.own(slot, object, &shape, Some(words), false),
                        _ if files::is_handle(address) => self.streamed(slot, address, Some(words)),
                        _ => self.in_memory(slot, address, resource, Some(words)),
                    }
                }
            }
        }
    }

    /// The record of a slot names the structure for rays at `at`, for programs that pick it by the slot's number ([`scenes`]). (The caller holds
    /// [`Places::making`] of the slot, as for any write.)
    fn structure(&self, slot: u32, at: u64) {
        self.turn(slot, None);
        if at != 0 && self.scenes.names(slot, at) {
            self.show_structure(slot, at);
        } else {
            self.nothing(slot, false, 10);
        }
    }

    fn show_structure(&self, slot: u32, at: u64) {
        self.says(slot, 0, 0, scenes::MARK, 0);
        let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_UNKNOWN,
            ViewDimension: D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { RaytracingAccelerationStructure: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_SRV { Location: at } },
        };
        // SAFETY: a structure that is built, in memory that outlasts the view, and a slot of our own heaps.
        self.write(slot, 0, |h| unsafe { self.device.CreateShaderResourceView(None, Some(&desc), h) });
        if let Some(g) = &self.guards {
            g.replace(slot, None);
        }
        self.scenes.shown.fetch_add(1, Relaxed);
    }

    /// A structure of instances is built, or its memory is given back. The slots that name it show it from the one on, and until shortly before that
    /// memory goes.
    pub(super) fn structure_changed(&self, change: Change) {
        for slot in self.scenes.after(change, self.frame.load(Relaxed)) {
            let _making = self.places.making(slot);
            if self.of(slot) != slot {
                continue;
            }
            // (It may have another record by now.)
            match self.scenes.of(slot) {
                Some((at, true)) => self.show_structure(slot, at),
                Some((_, false)) => self.nothing(slot, false, 10),
                None => {}
            }
        }
    }

    fn structures_over(&self, now: u64) {
        for slot in self.scenes.over(now) {
            let _making = self.places.making(slot);
            if self.of(slot) != slot {
                continue;
            }
            if let Some((_, false)) = self.scenes.of(slot) {
                self.nothing(slot, false, 10);
            }
        }
    }

    /// The slot's next turn shows `what`, a texture of the files' kind.
    fn note(&self, slot: u32, what: u64, says: &Says) {
        if !Self::of_ring(slot) {
            let turn = self.turns[slot as usize].load(Relaxed) + 1;
            self.shows.note(&self.turns, slot, turn, what, says);
        }
    }

    /// A texture of the files' kind is ours from now on: the slots that show it are written anew. How many there were.
    pub(crate) fn became_ours(&self, object: usize, address: u64) -> usize {
        let mut n = 0;
        // (No lock of the notes is held from here on: each slot written anew is noted again.)
        let (slots, looked) = self.shows.of(&self.turns, [object as u64, address]);
        for (slot, turn, r) in &slots {
            {
                let _making = self.places.making(*slot);
                // (The engine may have written another view into it since: that one stays.)
                if !self.there(*slot, *turn) {
                    continue;
                }
                self.describe(*slot, r);
                n += 1;
            }
            self.tell_borrowers(*slot);
        }
        let c = &self.counts;
        c.became.fetch_add(1, Relaxed);
        c.became_looked.fetch_add(looked as u64, Relaxed);
        c.became_slots.fetch_add(n as u64, Relaxed);
        n
    }

    /// Something is done with the texture of an object for the first time: the slots that were to show it do from now on.
    pub(crate) fn born(&self, object: usize) {
        let Some(all) = self.unborn().remove(&object) else { return };
        self.anew(object, all);
    }

    /// The object's texture was given back: the slots that show it show nothing until there is another, like those of one nothing was done with.
    pub(crate) fn rested(&self, object: usize) {
        let mut all = self.large().remove(&object).unwrap_or_default();
        if let Some(beside) = self.beside().remove(&object) {
            all.extend(beside);
        }
        if all.is_empty() {
            return;
        }
        self.anew(object, all);
        self.went.fetch_add(1, Release);
    }

    fn large(&self) -> MutexGuard<'_, Map<usize, Vec<Unborn>>> {
        self.large.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Adds a view to an object's, and now and then forgets those written over since.
    fn remember(&self, all: &mut Map<usize, Vec<Unborn>>, object: usize, view: Unborn) {
        let its = all.entry(object).or_default();
        if its.len() > 64 {
            its.retain(|v| self.turns[v.slot as usize].load(Relaxed) == v.turn);
        }
        its.push(view);
    }

    /// What shaders write in place of a depth texture came or went: the slots that are to show it do now, or show nothing until it comes again.
    pub(crate) fn twins_turned(&self, object: usize) {
        // (Each writes itself into the book again: [`Self::own_beside`].)
        let Some(mut all) = self.beside().remove(&object) else { return };
        // (One of another texture that had the address before is none of this one's: asked for by its shape, it would send this one away.)
        let tex = self.textures.get(object);
        all.retain(|v| tex.as_ref().is_some_and(|t| t.fits(&Shape::of(&v.shape))));
        self.anew(object, all);
        // Copies of them from before show what they did then.
        self.went.fetch_add(1, Release);
    }

    fn anew(&self, object: usize, all: Vec<Unborn>) {
        for v in all {
            {
                let _making = self.places.making(v.slot);
                if self.turns[v.slot as usize].load(Relaxed) != v.turn {
                    continue;
                }
                self.own(v.slot, object, &v.shape, v.words.as_ref(), v.unordered);
            }
            self.tell_borrowers(v.slot);
        }
    }

    fn unborn(&self) -> MutexGuard<'_, Map<usize, Vec<Unborn>>> {
        self.unborn.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn beside(&self) -> MutexGuard<'_, Map<usize, Vec<Unborn>>> {
        self.beside.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The engine wrote a view for one draw at `record`: into `slot` of the ring. `false`: the slot shows nothing.
    ///
    /// # Safety
    /// As [`Self::record`].
    pub(crate) unsafe fn transient(&self, slot: u32, record: u64) -> bool {
        self.counts.transient.fetch_add(1, Relaxed);
        // SAFETY: the caller's.
        match unsafe { self.read(record) } {
            Some(r) => {
                self.describe(slot, &r);
                true
            }
            None => {
                self.null(slot, 4);
                false
            }
        }
    }

    /// Materialize a cell of a draw's table. The engine reuses record addresses,
    /// so resolve the current object (including its turn) and decode its range
    /// before looking in the recorder's cache. Patchable views use transient().
    ///
    /// # Safety
    /// As [`Self::read`]. `ring` belongs to this list.
    pub(super) unsafe fn draw_slot(&self, ring: &mut DrawViews, record: u64) -> u32 {
        // SAFETY: the caller's.
        let words = unsafe { get::<Words>(record as usize) };
        let direct = self.options.lighting && self.options.ring && placed_srv(&words);
        let view = if direct { self.placed_buffer(&words) } else { None };
        // Keep the full decoder for objects (including their turns), UAVs and all diagnostics.
        let says = if view.is_none() { records::read(&self.shapes, &words) } else { None };
        if let Some(v) = view.or_else(|| self.draw_buffer(says.as_ref()?)) {
            // Twelve-byte texels may require a second window and additional tile
            // mappings. UAVs must register their write range even on a repeat.
            let cache = !v.unordered && !matches!(v.form, Form::Typed { texel: 12, .. }) && v.address < super::space::SPAN;
            let bytes = v.own_bytes();
            let key = ReadKey::of(&v);
            let index = key.index(self.options.optimize && self.options.opt2, matches!(ring.recent, Recent::Four(_)));
            let bit = 1 << index;
            let valid = ring.valid & bit != 0;
            if cache && valid
                && let Some(slot) = ring.recent.find(index, key)
                && self.same_buffer(slot, &v, bytes)
            {
                ring.reused += 1;
                return slot;
            }
            let slot = ring.take(self, 1);
            ring.written += 1;
            self.turn(slot, None);
            if let Some(r) = &says {
                self.stands(slot, v.address, bytes, r, false);
            } else {
                self.stand_draw(v.address, bytes);
            }
            if self.buffer_range(slot, &v, bytes) && cache {
                ring.recent.insert(index, key, slot, self.options.opt2 && valid);
                ring.valid |= bit;
            }
            return slot;
        }
        // Keep the normal nulls, diagnostics and lifetime handling for all
        // non-buffers, invalid descriptions and objects that disappeared.
        let slot = ring.take(self, 1);
        self.counts.transient.fetch_add(1, Relaxed);
        match says {
            Some(r) => self.describe(slot, &r),
            None => self.null(slot, 4),
        }
        slot
    }

    /// The descriptor is immutable for this list, but its title memory can move.
    /// For low addresses the one-granule lookup checks backing and returns the VA
    /// together. Shown ranges, missing aliases and larger views keep the full walk.
    #[inline]
    fn same_buffer(&self, slot: u32, v: &BufferView, bytes: u64) -> bool {
        let va = if self.options.opt3 && v.address < super::space::SHORT
            && let Some((va, _)) = self.space.backed_view(v.address, bytes)
        {
            va
        } else if self.space.backed(v.address, bytes) {
            self.space.va(v.address)
        } else {
            return false;
        };
        va + u64::from(v.shift) == self.va(slot)
    }

    fn draw_buffer(&self, says: &Says) -> Option<BufferView> {
        match says {
            Says::Shader { resource, desc } | Says::Unordered { resource, desc } => {
                let What::Buffer { address, bytes } = resource.what()? else { return None };
                let unordered = matches!(says, Says::Unordered { .. });
                let words = desc.unwrap_or_else(|| whole_buffer(bytes, unordered));
                decode::buffer(&words, unordered, address).ok()
            }
            Says::Placed { unordered, resource, desc } if resource[0] == D3D12_RESOURCE_DIMENSION_BUFFER.0 as u32 => {
                let (words, memory) = placed_view(desc);
                decode::buffer(words, *unordered, self.space.title_address(memory)).ok()
            }
            _ => None,
        }
    }

    /// The buffer case of records::described. There is no numbered shape or object
    /// to resolve. Keep alignment, bounds, format conversion and slack in decode::buffer.
    #[inline]
    fn placed_buffer(&self, w: &Words) -> Option<BufferView> {
        let memory = u64::from(w[2]) | u64::from(w[3]) << 32;
        let desc = [w[4] & 255, decode::BUFFER, w[7], 0, w[5], w[4] >> 8 & 255, w[6], w[4] >> 16, w[1] >> 8 & 1, 0];
        decode::buffer(&desc, false, self.space.title_address(memory)).ok()
    }

    /// The bytes a view made for one draw shows, if it is one of raw bytes for shaders to read: their address and number.
    ///
    /// # Safety
    /// As [`Self::record`].
    pub(crate) unsafe fn raw_bytes(&self, record: u64) -> Option<(u64, u64)> {
        // SAFETY: the caller's.
        self.raw_bytes_of(&unsafe { get::<Words>(record as usize) })
    }

    /// Darner d0f9160 (GPL-3.0-or-later). Classify the same words already checked
    /// for constants. Preserve Native's title-address translation for both buffer kinds.
    #[inline]
    pub(super) fn raw_bytes_of(&self, record: &Words) -> Option<(u64, u64)> {
        if !records::may_be_raw_shader(record) {
            return None;
        }
        if self.options.lighting && placed_srv(record) {
            let v = self.placed_buffer(record)?;
            return raw_range(v);
        }
        let (words, memory) = match records::read(&self.shapes, record)? {
            Says::Shader { resource, desc } => match resource.what()? {
                What::Buffer { address, bytes } => (desc.unwrap_or_else(|| whole_buffer(bytes, false)), address),
                What::Texture { .. } => return None,
            },
            Says::Placed { unordered: false, resource, desc } if resource[0] == D3D12_RESOURCE_DIMENSION_BUFFER.0 as u32 => {
                let (words, memory) = placed_view(&desc);
                (*words, memory)
            }
            _ => return None,
        };
        let v = decode::buffer(&words, false, self.space.title_address(memory)).ok()?;
        raw_range(v)
    }

    /// The bytes a view shows, whatever its kind and format: their address and number. None of a texture.
    ///
    /// # Safety
    /// As [`Self::record`].
    pub(crate) unsafe fn bytes_shown(&self, record: u64) -> Option<(u64, u64)> {
        // SAFETY: the caller's.
        unsafe { self.bytes_and_shift(record) }.map(|(address, bytes, _)| (address, bytes))
    }

    /// The same from the first byte of the title's own view on: the card's may begin up to twelve bytes before it.
    ///
    /// # Safety
    /// As [`Self::record`].
    pub(crate) unsafe fn own_bytes_shown(&self, record: u64) -> Option<(u64, u64)> {
        // SAFETY: the caller's.
        unsafe { self.bytes_and_shift(record) }.map(|(address, bytes, shift)| (address + shift, bytes.saturating_sub(shift)))
    }

    unsafe fn bytes_and_shift(&self, record: u64) -> Option<(u64, u64, u64)> {
        // SAFETY: the caller's.
        let (words, memory, unordered) = match unsafe { self.read(record) }? {
            Says::Constant { address, size } => return Some((self.space.title_address(address), size.into(), 0)),
            Says::Shader { resource, desc } => (desc, resource, false),
            Says::Unordered { resource, desc } => (desc, resource, true),
            Says::Placed { unordered, resource, desc } if resource[0] == D3D12_RESOURCE_DIMENSION_BUFFER.0 as u32 => {
                let (words, memory) = placed_view(&desc);
                let v = decode::buffer(words, unordered, self.space.title_address(memory)).ok()?;
                return Some((v.address, v.own_bytes(), v.shift.into()));
            }
            _ => return None,
        };
        let What::Buffer { address, bytes } = memory.what()? else { return None };
        let v = decode::buffer(&words.unwrap_or_else(|| whole_buffer(bytes, unordered)), unordered, self.space.title_address(address)).ok()?;
        Some((v.address, v.own_bytes(), v.shift.into()))
    }

    /// The texture a slot's view really shows, for people. (A slot of the ring does not say.)
    pub(crate) fn shown(&self, slot: u32) -> Option<String> {
        if Self::of_ring(slot) || self.unkept(slot) {
            return None;
        }
        let shard = self.keeps.lock(slot);
        shard.get(&slot).map(|k| match k {
            Keep::Ours(t) => format!("tex{}", t.id),
            Keep::File(t, _) => super::listing::file(t),
        })
    }

    /// The texture itself, the words of its view, and which one of ours it is. (Nothing of a slot of the ring.)
    pub(super) fn texture_shown(&self, slot: u32) -> Option<(ID3D12Resource, [u32; 10], Option<Arc<Tex>>)> {
        if Self::of_ring(slot) || self.unkept(slot) {
            return None;
        }
        let shard = self.keeps.lock(slot);
        match shard.get(&slot)? {
            Keep::Ours(t) if self.options.opt3 => {
                let t = t.clone();
                drop(shard);
                Some((t.resource.clone(), t.view(None, false)?.0, Some(t)))
            }
            Keep::Ours(t) => Some((t.resource.clone(), t.view(None, false)?.0, Some(t.clone()))),
            Keep::File(t, _) => Some((t.resource().clone(), t.words, None)),
        }
    }

    /// The view at `record` as a program that moves 16-bit halves of it is shown it: a buffer view in a 16-bit float or signed format in
    /// the unsigned one of the same layout, in `slot` of the ring. `false`: it is no such view, its own slot serves.
    ///
    /// # Safety
    /// As [`Self::record`].
    pub(crate) unsafe fn twin(&self, slot: u32, record: u64) -> bool {
        // SAFETY: the caller's.
        let Some(mut r) = (unsafe { self.read(record) }) else { return false };
        let words = match &mut r {
            Says::Shader { desc: Some(d), .. } | Says::Unordered { desc: Some(d), .. } => &mut d[..],
            Says::Placed { desc, .. } => &mut desc[..],
            _ => return false,
        };
        let Some(unsigned) = unsigned_twin(words[0]).filter(|_| words[1] == decode::BUFFER) else { return false };
        words[0] = unsigned;
        self.describe(slot, &r);
        true
    }

    /// The view at `record` as a program that takes it for raw bytes is shown it: an unordered view of `R32_UINT` texels as one of raw
    /// dwords, in `slot` of the ring. It begins on 16 bytes; the program gets the rest from [`Self::shift`]. `false`: it is no such view
    /// or the card has no raw one of it, and its own slot serves.
    ///
    /// # Safety
    /// As [`Self::record`].
    pub(super) unsafe fn raw_twin(&self, slot: u32, record: u64) -> bool {
        // SAFETY: the caller's.
        let Some(says) = (unsafe { self.read(record) }) else { return false };
        let Some(raw) = self.draw_buffer(&says).as_ref().and_then(raw_twin_view) else { return false };
        self.turn(slot, None);
        self.stands(slot, raw.address, raw.own_bytes(), &says, false);
        self.buffer(slot, &raw)
    }

    /// Whether the slot is one of the ring's.
    #[inline]
    fn of_ring(slot: u32) -> bool {
        slot >= TITLE
    }

    /// Changes whenever textures went from under the views.
    pub(crate) fn went(&self) -> u64 {
        self.went.load(Acquire)
    }

    /// The number of the frame.
    pub(crate) fn now(&self) -> u64 {
        self.frame.load(Relaxed)
    }

    /// Buffer views whose memory nobody has said anything about since they were written show the title's own memory from now on.
    pub(crate) fn settle(&self) {
        if !self.any_bare.swap(false, Relaxed) {
            return;
        }
        let bare = {
            let mut bare = self.bare.lock().unwrap_or_else(|e| e.into_inner());
            // (The buffer of the newest ones may be about to be announced.)
            let old = if self.options.retire {
                bare.extract_if(.., |b| b.0.elapsed() >= ANNOUNCED).collect()
            } else {
                let (old, new): (Vec<_>, Vec<_>) = bare.drain(..).partition(|b| b.0.elapsed() >= ANNOUNCED);
                *bare = new;
                old
            };
            if !bare.is_empty() {
                self.any_bare.store(true, Relaxed);
            }
            old
        };
        for (_, slot, turn, says) in bare {
            {
                let _making = self.places.making(slot);
                if self.turns[slot as usize].load(Relaxed) != turn {
                    continue;
                }
                self.counts.loose.fetch_add(1, Relaxed);
                self.describe_with(slot, &says, true);
            }
            self.tell_borrowers(slot);
        }
    }

    /// A buffer has got memory of the card's where the title's own was shown ([`Space::hold`]): its views, which were written before the engine said
    /// that it made it, are written again.
    pub(crate) fn moved(&self, address: u64, len: u64) {
        let of: Vec<_> = {
            let mut loose = self.loose.lock().unwrap_or_else(|e| e.into_inner());
            loose.extract_if(.., |([at, bytes], ..)| *at < address + len && address < *at + (*bytes).max(1)).collect()
        };
        for (_, slot, turn, says) in of {
            {
                let _making = self.places.making(slot);
                if self.turns[slot as usize].load(Relaxed) != turn {
                    continue;
                }
                self.counts.moved.fetch_add(1, Relaxed);
                self.describe_with(slot, &says, false);
            }
            self.tell_borrowers(slot);
        }
    }

    fn described_buffer(&self, slot: u32, words: &[u32; 10], unordered: bool, memory: u64, says: &Says, last: bool) {
        self.one_more(&self.counts.buffers, |w| &w.buffers);
        match decode::buffer(words, unordered, memory) {
            Ok(v) => {
                let bytes = v.own_bytes();
                self.stands(slot, v.address, bytes, says, last);
                self.buffer_range(slot, &v, bytes);
            }
            Err(why) => {
                if why != Why::Empty {
                    self.why_with(|| format!("a buffer view: {why:?}, format {}", words[0]));
                }
                self.nothing(slot, unordered, decode::BUFFER);
            }
        }
    }

    /// A view of a texture the game draws into.
    pub(super) fn own(&self, slot: u32, object: usize, shape: &[u32; 14], words: Option<&[u32; 10]>, unordered: bool) {
        self.own_with(slot, object, shape, words, unordered, self.textures.fitting(object, shape));
    }

    fn own_with(&self, slot: u32, object: usize, shape: &[u32; 14], words: Option<&[u32; 10]>, unordered: bool, mut tex: Option<Arc<Tex>>) {
        self.counts.ours.fetch_add(1, Relaxed);
        if tex.is_none() {
            let nothing = || self.nothing(slot, unordered, words.map_or(4, |w| w[1].clamp(2, 10)));
            if !Self::of_ring(slot) {
                let turn = self.turn(slot, None);
                nothing();
                let mut unborn = self.unborn();
                // (Whoever makes it now puts it into the books first and looks here after that.)
                tex = self.textures.fitting(object, shape);
                if tex.is_none() {
                    self.remember(&mut unborn, object, Unborn { slot, turn, shape: *shape, words: words.copied(), unordered });
                    return;
                }
            } else if unordered {
                // (The draw this view is for writes it.)
                tex = self.textures.of(object, shape);
            } else {
                return nothing();
            }
        }
        let asked = words;
        if let Some(tex) = &tex && let Some((words, part)) = tex.view(words, unordered) {
            if unordered && tex.has_beside() {
                return self.own_beside(slot, object, shape, asked, tex, &words, part.plane);
            }
            if self.options.ring && Self::of_ring(slot) {
                // turn would immediately drop the extra Arc for this draw. Keep the lookup's Arc through descriptor creation.
                self.texture_of[slot as usize].store(tex.id, Relaxed);
                self.texture(slot, &tex.resource, Some(&words), unordered);
                // (The draw this view is for reads it.)
                self.textures.used(tex);
            } else {
                let turn = self.turn(slot, Some(Keep::Ours(tex.clone())));
                self.texture(slot, &tex.resource, Some(&words), unordered);
                if Self::of_ring(slot) {
                    self.textures.used(tex);
                } else if tex.rests {
                    let mut large = self.large();
                    // (Whoever gives it back takes it out of the books first and looks here after that.)
                    if self.textures.still(object, tex.id) {
                        self.remember(&mut large, object, Unborn { slot, turn, shape: *shape, words: asked.copied(), unordered });
                    } else {
                        drop(large);
                        self.own(slot, object, shape, asked, unordered);
                    }
                }
            }
        } else {
            self.turn(slot, None);
            self.why_with(|| format!(
                "a view the texture does not have: unordered {unordered}, words {:?} of {:?}",
                words.map(|w| &w[..6]),
                tex.map(|t| (t.title, t.format))
            ));
            self.null(slot, words.map_or(4, |w| w[1].clamp(2, 10)));
        }
    }

    /// A view for shaders' writes of a depth texture (`words`: as the card takes them, of plane `plane`): it shows what they write in its place, if that
    /// is there. A draw's own view says that it is written now. One in a slot of the title's says nothing: nearly every texture has one from the start.
    #[expect(clippy::too_many_arguments, reason = "what a view is made of")]
    fn own_beside(&self, slot: u32, object: usize, shape: &[u32; 14], asked: Option<&[u32; 10]>, tex: &Arc<Tex>, words: &[u32; 10], plane: u32) {
        if Self::of_ring(slot) {
            self.textures.to_write(object, tex);
        }
        let turn = self.turn(slot, Some(Keep::Ours(tex.clone())));
        if !Self::of_ring(slot) {
            let mut all = self.beside();
            let its = all.entry(object).or_default();
            its.retain(|v| v.slot != slot && self.turns[v.slot as usize].load(Relaxed) == v.turn);
            its.push(Unborn { slot, turn, shape: *shape, words: asked.copied(), unordered: true });
        }
        // (In this order: whoever makes them or takes them away does that first and looks into the book then. They are held until the view is written.)
        let twins = tex.twins();
        match twins.as_ref().and_then(|t| t.plane(plane)) {
            Some(twin) => self.texture(slot, twin, Some(words), true),
            None => self.nothing(slot, true, words[1].clamp(2, 10)),
        }
    }

    /// A view of a texture the title streams or loads, by its handle: what there is of it now, and what comes. (Whoever writes a persistent slot has
    /// [`Places::making`] of it, and whoever brings a texture waits for that.)
    fn streamed(&self, slot: u32, handle: u64, words: Option<&[u32; 10]>) {
        self.counts.files.fetch_add(1, Relaxed);
        let no_view = || self.why_of("a view the file's texture does not have", || format!("slot {slot}: {words:?} of {handle:#x}"));
        if Self::of_ring(slot) {
            match self.files.now(handle, words, BRING) {
                Some(t) => {
                    self.texture(slot, t.resource(), Some(&t.words), false);
                    self.past(Keep::File(t, None));
                }
                None => {
                    no_view();
                    self.null(slot, words.map_or(4, |w| w[1].clamp(2, 10)));
                }
            }
            return;
        }
        let turn = self.turns[slot as usize].fetch_add(1, Relaxed) + 1;
        // (What came is counted anew: another texture, as a rule.)
        self.waits[slot as usize].fetch_and(COMING | WORTH, Release);
        self.whose[slot as usize].store(handle, Release);
        let now = self.files.view(handle, slot, turn, words);
        if matches!(now, Seen::Here { what: None, .. }) {
            no_view();
        }
        self.see(slot, now);
    }

    /// The slot shows what there is of its texture just now, or waits for it.
    fn see(&self, slot: u32, now: Seen) {
        match now {
            Seen::Here { what, coming } => self.show(slot, what, coming),
            // (Until then it shows what it did: as a rule the same texture with fewer levels.)
            Seen::Coming => self.waits_for(slot, true),
            Seen::Nothing => self.show(slot, None, false),
        }
    }

    /// Something came to the slot: whether it waits for more.
    fn waits_for(&self, slot: u32, coming: bool) {
        let waits = &self.waits[slot as usize];
        let w = waits.load(Relaxed);
        let came = (w / CAME + 1) % COUNTED * CAME;
        let often = if came == 0 && w & WRITTEN != 0 { OFTEN } else { w & OFTEN };
        waits.store(came | often | if coming { COMING | WORTH | w & WRITTEN } else { 0 }, Release);
    }

    /// A view of a texture the title fills itself, in memory of its own.
    fn in_memory(&self, slot: u32, address: u64, shape: &[u32; 14], words: Option<&[u32; 10]>) {
        match self.files.plain(address, shape) {
            Some(handle) => self.streamed(slot, handle, words),
            None => {
                self.turn(slot, None);
                self.why_of("a texture in the title's memory that nobody can lay out", || format!("slot {slot}: {address:#x}, {shape:x?}"));
                self.null(slot, words.map_or(4, |w| w[1].clamp(2, 10)));
            }
        }
    }

    /// A slot shows this texture of the files from now on (`None`: nothing). `coming`: one it waits for is on its way.
    fn show(&self, slot: u32, what: Option<FileTexture>, coming: bool) {
        let (levels, fading) = self.fades.as_ref().map_or((None, false), |f| f.show(self, slot, what.as_ref()));
        if !fading {
            match &what {
                Some(t) => self.texture(slot, t.resource(), Some(&t.words), false),
                None => self.null(slot, 4),
            }
        }
        let before = if what.is_none() && self.unkept(slot) {
            None
        } else {
            let mut shard = self.keeps.lock(slot);
            self.replace_keep(&mut shard, slot, what.map(|t| Keep::File(t, levels)))
        };
        self.waits_for(slot, coming);
        if let Some(k) = before {
            self.past(k);
        }
    }

    /// Named reads must also finish any fade before work that might run only once.
    #[inline]
    pub(crate) fn is_coming(&self, slot: u32) -> bool {
        self.waits.get(slot as usize).is_some_and(|w| w.load(Acquire) & WORTH != 0 || self.read_by_name(slot))
    }

    /// The view in `slot` is about to be read by work the engine may do only once: it copies a tile of a map out of a texture it has just loaded, and
    /// lets go of that one. (On the console the bytes are there by then; here they go to the card first.) So a texture whose bytes are on their way
    /// is waited for, up to [`BRING`] and by one alone; one that is not there at all is not. One the title keeps writing is no such work: it is waited
    /// for no longer than [`BRING_AGAIN`].
    pub(crate) fn bring(&self, slot: u32) {
        let began = Instant::now();
        let waits = &self.waits[slot as usize];
        let now = waits.load(Acquire);
        if now & WORTH == 0 {
            return self.finish_fade(slot);
        }
        let (first, limit) = (now / CAME, if now & OFTEN != 0 { BRING_AGAIN } else { BRING });
        // (One the title writes itself may be written faster than it is brought. The next to come may have been read before the last write, the one
        // behind it was not: nobody waits for a third.)
        let there = |w: u8| w & COMING == 0 || w & WRITTEN != 0 && (w / CAME + COUNTED - first) % COUNTED >= 2;
        // (What makes it finer may be held for a later frame, and that frame may begin only after this.)
        let hurried = self.files.hurry(self.whose[slot as usize].load(Acquire));
        let came = self.files.wait(limit, || there(waits.load(Acquire)));
        drop(hurried);
        let took = began.elapsed().as_micros() as u64;
        let c = &self.counts;
        let n = if came { &c.brought } else { &c.without }.fetch_add(1, Relaxed);
        c.bringing.fetch_add(took, Relaxed);
        c.bringing_most.fetch_max(took, Relaxed);
        slow::spent(On::Textures, began.elapsed());
        if !came {
            let w = waits.fetch_and(!WORTH, Release);
            if n < 12 {
                tracing::info!("PC renderer: slot {slot} ({w:#x}) was waited for in vain: {}", self.files.said_of(slot));
            }
        }
        self.finish_fade(slot);
    }

    /// The engine wrote sampler `slot`.
    ///
    /// # Safety
    /// `record` is a sampler record of the engine's heap, readable for 16 bytes.
    pub(crate) unsafe fn sampler_record(&self, slot: u32, record: u64) {
        self.counts.samplers.fetch_add(1, Relaxed);
        // SAFETY: the caller's.
        let record = unsafe { get::<samplers::Record>(record as usize) };
        let mut sampled = self.sampled.lock().unwrap_or_else(|e| e.into_inner());
        match self.described.read(&record) {
            Some(desc) if slot < SAMPLERS => {
                self.sampler(slot, &desc);
                sampled.1.insert(slot, record);
            }
            _ => self.why("a sampler record that is none"),
        }
    }

    /// Copies views into a row of the ring that programs see.
    #[inline]
    pub(crate) fn copy(&self, to: u32, from: u32, count: u32) {
        // SAFETY: slots of our own heaps, the source the plain one.
        unsafe { self.device.CopyDescriptorsSimple(count, self.bound().seen.at(to), self.plain.at(from), D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) };
        if let Some(g) = &self.guards {
            g.copied(to, from..from + count);
        }
    }

    /// copy_spans already merged consecutive slots. Gather even a fully
    /// fragmented register range into one destination and one device call.
    pub(super) fn copy_many(&self, mut to: u32, from: &[u32]) {
        let mut spans = copy_spans(from);
        let mut copied = 0;
        let batch = if self.options.optimize { BLOCK as usize } else { 64 };
        let mut starts = [std::mem::MaybeUninit::uninit(); BLOCK as usize];
        let mut sizes = [std::mem::MaybeUninit::uninit(); BLOCK as usize];
        while let Some((first, count)) = spans.next() {
            starts[0].write(self.plain.at(first));
            sizes[0].write(count);
            let (mut n, mut total) = (1, count);
            for (slot, size) in spans.by_ref().take(batch - 1) {
                starts[n].write(self.plain.at(slot));
                sizes[n].write(size);
                total += size;
                n += 1;
            }
            if n == 1 {
                self.copy(to, first, count);
            } else {
                // D3D12 takes a null sizes array to mean one descriptor per
                // source. Repeats still have separate entries in starts.
                let source_sizes = (!self.options.opt3 || total != n as u32).then_some(sizes.as_ptr().cast());
                // SAFETY: both prefixes of length n are initialized and cover
                // exactly total descriptors in the plain heap.
                // The destination is a separate, shader-visible heap, reserved for this entire run.
                unsafe {
                    self.device.CopyDescriptors(
                        1, &self.bound().seen.at(to), Some(&total), n as u32, starts.as_ptr().cast(), source_sizes, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    );
                }
                if let Some(g) = &self.guards {
                    g.copied(to, from[copied..copied + total as usize].iter().copied());
                }
            }
            copied += total as usize;
            to += total;
        }
    }

    /// The card's address of the shifts (t253), for programs with a root signature of their own.
    pub(super) fn shifts_at(&self) -> u64 {
        self.shifts.va
    }

    pub(crate) fn frame(&self) {
        if let Some(d) = &self.deferred {
            d.rotate(self);
        }
        let now = self.frame.fetch_add(1, Relaxed) + 1;
        if let Some(fades) = &self.fades {
            fades.advance(self);
        }
        self.samplers_anew();
        self.places.frame();
        self.vacate(now);
        self.structures_over(now);
        self.look_through(now);
        self.blocks.frame();
        if let Some(c) = self.copies.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            c.frame(now);
        }
        let mut done = Vec::new();
        {
            let mut old = self.old.lock().unwrap_or_else(|e| e.into_inner());
            if self.options.retire {
                // Frame numbers are sampled under this same lock, so the expired entries form a prefix.
                if old.front().is_some_and(|(since, _)| since + FRAMES <= now) {
                    let n = old.partition_point(|(since, _)| since + FRAMES <= now);
                    done.extend(old.drain(..n));
                }
            } else {
                while old.front().is_some_and(|(since, _)| since + FRAMES <= now) {
                    done.extend(old.pop_front());
                }
            }
        }
        // (Released outside the lock: the last holder of a texture frees it.)
        drop(done);
        self.files.frame();
    }

    /// Counts why something shows nothing, and says the first few whole.
    #[cold]
    fn why_of(&self, why: &'static str, what: impl FnOnce() -> String) {
        let first = if self.options.opt3 {
            self.count_null(why) <= 4
        } else {
            self.nulls.lock().unwrap_or_else(|e| e.into_inner()).get(why).is_none_or(|n| *n < 4)
        };
        if first {
            tracing::info!(what = what(), why, "PC renderer: a view that shows nothing (counted from here on)");
        }
        if !self.options.opt3 {
            self.why(why);
        }
    }

    #[cold]
    fn why_with(&self, reason: impl FnOnce() -> String) {
        self.why(&reason());
    }

    /// Counts why something shows nothing.
    #[cold]
    pub(crate) fn why(&self, why: &str) {
        self.count_null(why);
    }

    fn count_null(&self, why: &str) -> u64 {
        let mut n = self.nulls.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = n.get_mut(why) {
            *c += 1;
            *c
        } else {
            if n.len() < 200 {
                n.insert(why.to_owned(), 1);
            }
            1
        }
    }

    pub(crate) fn line(&self) -> String {
        let c = &self.counts;
        let mut n: Vec<(String, u64)> = self.nulls.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(k, v)| (k.clone(), *v)).collect();
        n.sort_by_key(|(_, c)| std::cmp::Reverse(*c));
        n.truncate(12);
        let (unborn, its, written) = self.unborn().values().fold((0, 0, 0), |(n, all, uav), v| (n + 1, all + v.len(), uav + usize::from(v.iter().any(|v| v.unordered))));
        let (entries, same) = c.entries();
        let [named, tops] = self.scenes.counts();
        format!(
            "views: {} own slots of borrowers emptied, {} slots found with a texture they did not keep; {} textures ({} MiB) ended with a place that was given back; {unborn} textures nothing was done with yet have {its} ({written} have some for shaders to write); {} records written (highest number {}, {} past the title's slots; {} by the emulation, for want of room; {} kinds of placed textures), {} places of ready tables ({} of them another record's, {} given views of their own when that one changed): {} of buffers, {} of constants ({} off 256 bytes; {} copied, {} KiB), {} of our textures, {} of file textures without memory, {} of others ({} shown; {} waited for by the work that reads them, {} of them in vain, {:.1} ms in all, the longest {:.1}), {} samplers, {} for one draw, {} of memory without a buffer, {} constants without a short address; ring: at most {} of {} blocks in a frame, {} too many, {} buffer SRVs reused; structures of instances: {} built, named by {} slots, shown {} times; showing nothing: {n:?}; textures of the files' kind became ours {} times, {} notes of slots looked at for {} written anew (noted {})",
            c.vacated.load(Relaxed),
            c.stale.load(Relaxed),
            c.ended.load(Relaxed),
            c.ended_bytes.load(Relaxed) >> 20,
            c.all(&c.records, |w| &w.records),
            c.highest.load(Relaxed),
            c.beyond.load(Relaxed),
            c.no_room.load(Relaxed),
            self.shapes.len(),
            entries,
            same,
            c.given.load(Relaxed),
            c.all(&c.buffers, |w| &w.buffers),
            c.all(&c.constants, |w| &w.constants),
            c.off.load(Relaxed),
            c.copied.load(Relaxed),
            c.copied_bytes.load(Relaxed) >> 10,
            c.ours.load(Relaxed),
            c.empty.load(Relaxed),
            c.files.load(Relaxed),
            c.files_shown.load(Relaxed),
            c.brought.load(Relaxed) + c.without.load(Relaxed),
            c.without.load(Relaxed),
            c.bringing.load(Relaxed) as f64 / 1000.0,
            c.bringing_most.load(Relaxed) as f64 / 1000.0,
            c.samplers.load(Relaxed),
            c.transient.load(Relaxed),
            c.loose.load(Relaxed),
            c.long.load(Relaxed),
            self.blocks.most.load(Relaxed),
            self.blocks.count,
            self.blocks.over.load(Relaxed),
            c.reused.load(Relaxed),
            tops,
            named,
            self.scenes.shown.load(Relaxed),
            c.became.load(Relaxed),
            c.became_looked.load(Relaxed),
            c.became_slots.load(Relaxed),
            self.shows.line(),
        )
    }
}

impl Shows for Views {
    fn there(&self, slot: u32, turn: u32) -> bool {
        self.turns[slot as usize].load(Relaxed) == turn
    }

    fn arrived(&self, slot: u32, turn: u32, now: &dyn Fn() -> Seen) {
        {
            let _making = self.places.making(slot);
            if !self.there(slot, turn) {
                return;
            }
            let now = now();
            if matches!(now, Seen::Here { what: None, .. }) {
                self.why("a view the file's texture does not have, now that it is there");
            }
            self.see(slot, now);
        }
        self.counts.files_shown.fetch_add(1, Relaxed);
        self.tell_borrowers(slot);
    }

    fn left(&self, slot: u32, turn: u32) {
        {
            let _making = self.places.making(slot);
            if !self.there(slot, turn) {
                return;
            }
            self.turn(slot, None);
            self.null(slot, 4);
        }
        self.tell_borrowers(slot);
    }

    fn awaited(&self, slot: u32, turn: u32, now: &dyn Fn() -> bool) {
        let _making = self.places.making(slot);
        if self.there(slot, turn) && now() {
            self.waits[slot as usize].fetch_or(COMING | WORTH | WRITTEN, Release);
        }
    }
}

/// What the engine does with its textures is told to the books of ours.
impl Hears for Views {
    fn made(&self, object: usize, address: u64, drawn: bool) {
        if drawn {
            self.textures.make_room();
            self.textures.made_at(address, object);
            crate::journal::texture_made(object, address);
        }
        if !files::is_handle(address) {
            self.files.memory_written(address);
        }
    }

    fn written(&self, object: usize, address: u64) {
        if self.textures.id_of(object).is_some() {
            self.why_of("a texture of ours that the title writes itself", || format!("{object:#x}: {:?}", resources::what(object)));
        }
        self.files.memory_written(address);
    }

    fn asked(&self, object: usize) {
        self.textures.asked(object);
    }

    fn gone(&self, object: usize, address: u64, _: bool) {
        self.unborn().remove(&object);
        self.large().remove(&object);
        self.beside().remove(&object);
        self.textures.let_go(object, address);
        if files::is_handle(address) {
            self.files.object_gone(address);
        } else {
            self.files.memory_left(address);
        }
    }
}

/// Writes the engine's records of views and samplers for its device ([`super::device`]).
pub(crate) struct Writer {
    views: Arc<Views>,
    /// Where the engine keeps the address of its first persistent record.
    first: usize,
}

impl Writer {
    pub(crate) fn new(views: Arc<Views>, first: usize) -> Writer {
        Writer { views, first }
    }

    /// `record`: the 32 bytes the engine has for the view (0: none).
    fn write(&self, record: u64, words: impl FnOnce(u32) -> Option<Words>) {
        if record == 0 {
            return;
        }
        // SAFETY: a variable of the engine's.
        let first = unsafe { get::<u64>(self.first) };
        let place = record.wrapping_sub(first) / 32;
        let origin = if first != 0 && place < u64::from(TITLE) { place as u32 } else { records::NOWHERE };
        // (There is no room for what it says: then it says nothing, and not what stood there before.)
        let words = words(origin).unwrap_or_else(|| {
            self.views.counts.no_room.fetch_add(1, Relaxed);
            [0; 8]
        });
        // SAFETY: as said above.
        unsafe { (record as *mut Words).write_unaligned(words) };
    }

    pub(super) fn constants(&self, record: u64, address: u64, size: u32) {
        self.write(record, |origin| Some(records::constants(address, size, origin)));
    }

    /// A view of the object at `resource` (0: of nothing).
    pub(super) fn of_object(&self, record: u64, unordered: bool, resource: usize, desc: Option<&[u32; 10]>) {
        let mut direct = None;
        self.write(record, |origin| {
            let (name, desktop) = Name::for_view(resource);
            let words = records::of_object(unordered, name, desc, origin)?;
            if desktop && !unordered && origin < TITLE {
                // SAFETY: same engine variable as in write. Only exact heap entries qualify.
                let first = unsafe { get::<u64>(self.first) };
                if record.wrapping_sub(first) == u64::from(origin) * 32 {
                    direct = Some(origin);
                }
            }
            Some(words)
        });
        // A desktop mod calls CreateShaderResourceView directly, bypassing hooks::view.
        // Replace the previous buffer descriptor in the persistent GPU heap as well.
        if let Some(slot) = direct {
            // SAFETY: write just filled this persistent 32-byte record, owned by the caller.
            unsafe { self.views.record(slot, record) };
            tracing::info!("PC renderer: published desktop COPY texture SRV in slot {slot}");
        }
    }

    /// A view of memory without an object: `resource` describes what lies there, its address stands behind the ten words of `desc`.
    pub(super) fn placed(&self, record: u64, unordered: bool, resource: &[u32; 14], desc: &[u32; 16]) {
        self.write(record, |origin| records::placed(&self.views.shapes, unordered, resource, desc, origin));
    }

    /// A sampler, for which the engine has 16 bytes.
    pub(super) fn sampler(&self, record: u64, desc: &[u32; 27]) {
        if record == 0 {
            return;
        }
        let words = self.views.described.record(desc).unwrap_or_else(|| {
            self.views.why("a sampler for which there is no room");
            [0; 4]
        });
        // SAFETY: the engine's place for it.
        unsafe { (record as *mut samplers::Record).write_unaligned(words) };
    }

    pub(super) fn copied(&self, to: u64, from: u64, count: u32) {
        // SAFETY: records of the engine's, as many as it says; what lies in its persistent heap is told as if it had been written there.
        unsafe {
            std::ptr::copy(from as *const Words, to as *mut Words, count as usize);
            let first = get::<u64>(self.first);
            if first == 0 {
                return;
            }
            let (mut own, mut borrowed) = (0, 0);
            for record in (0..u64::from(count)).map(|i| to + 32 * i) {
                let place = record.wrapping_sub(first) / 32;
                if place >= u64::from(TITLE) {
                    continue;
                }
                if !self.views.optimize() {
                    self.views.entry(place as u32, record);
                } else if self.views.write_entry(place as u32, record) {
                    borrowed += 1;
                } else {
                    own += 1;
                }
            }
            if own != 0 || borrowed != 0 {
                let counts = self.views.counts.ready_writes(true);
                if own != 0 {
                    counts.own.fetch_add(own, Relaxed);
                }
                if borrowed != 0 {
                    counts.borrowed.fetch_add(borrowed, Relaxed);
                }
            }
        }
    }
}

/// See [`Views::texels`].
fn texels(device: &ID3D12Device) -> [u128; 2] {
    let read = D3D12_FORMAT_SUPPORT1_BUFFER;
    let mut can = [0; 2];
    for format in 1..128 {
        let mut s = D3D12_FEATURE_DATA_FORMAT_SUPPORT { Format: DXGI_FORMAT(format), ..Default::default() };
        let size = size_of_val(&s) as u32;
        // SAFETY: a plain question, with room for the answer. (It is refused for numbers that are no formats.)
        if unsafe { device.CheckFeatureSupport(D3D12_FEATURE_FORMAT_SUPPORT, (&raw mut s).cast(), size) }.is_ok() {
            for (can, needs) in can.iter_mut().zip([read, read | D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW]) {
                *can |= u128::from(s.Support1.0 & needs.0 == needs.0) << format;
            }
        }
    }
    can
}

/// Both compact and padded placed records start with ten view words and a 64-bit address.
#[inline]
fn placed_view<const N: usize>(desc: &[u32; N]) -> (&[u32; 10], u64) {
    const { assert!(N >= 12) }
    (&desc.as_chunks::<10>().0[0], u64::from(desc[10]) | u64::from(desc[11]) << 32)
}

// Header bits of the engine's 32-byte records (records::head and records::describe).
const PLACED_SHADER: u32 = 4;
const DESCRIBED: u32 = 1 << 3;

#[inline]
fn placed_srv(w: &Words) -> bool {
    // Only ordinary 47-bit addresses. Folded file handles need records::unfold.
    w[0] == records::TAG && w[1] & 255 == (PLACED_SHADER | DESCRIBED | decode::BUFFER << 4) && w[3] < 0x8000
}

/// The raw view of the same bytes as an unordered view of `R32_UINT` texels on four bytes: from the multiple of 16 at or before it,
/// as `decode::buffer` lays out the title's own raw views.
fn raw_twin_view(v: &BufferView) -> Option<BufferView> {
    if !v.unordered || v.form != (Form::Typed { format: DXGI_FORMAT_R32_UINT.0 as u32, texel: 4 }) || v.address % 4 != 0 {
        return None;
    }
    let shift = (v.address % 16) as u32;
    Some(BufferView { unordered: true, form: Form::Raw, address: v.address - u64::from(shift), count: v.count + shift / 4, shift, stride: 1 })
}

#[inline]
fn raw_range(v: BufferView) -> Option<(u64, u64)> {
    (v.form == Form::Raw).then(|| (v.address + u64::from(v.shift), v.bytes() - u64::from(v.shift)))
}

/// The address of the structure for rays a record says a view is of.
fn structure_in(r: &Says) -> Option<u64> {
    let d = match r {
        Says::Shader { desc: Some(desc), .. } => desc,
        Says::Placed { unordered: false, desc, .. } => placed_view(desc).0,
        _ => return None,
    };
    (d[1] == D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE.0 as u32).then(|| u64::from(d[4]) | u64::from(d[5]) << 32)
}

/// A whole buffer as raw bytes, in a view's words.
fn whole_buffer(bytes: u64, unordered: bool) -> [u32; 10] {
    let mut w = [0u32; 10];
    (w[0], w[1], w[8]) = (39, decode::BUFFER, 1);
    w[if unordered { 4 } else { 6 }] = (bytes / 4).min(u64::from(u32::MAX)) as u32;
    w
}

#[cfg(test)]
#[path = "views_fade_tests.rs"]
mod fade_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::Gpu;

    const NOTHING: Says = Says::Constant { address: 0, size: 0 };

    fn typed_uint(address: u64) -> BufferView {
        BufferView { unordered: true, form: Form::Typed { format: 42, texel: 4 }, address, count: 8, shift: 0, stride: 4 | 1 << 31 }
    }

    #[test]
    fn a_typed_uint_view_has_a_raw_twin_from_16_bytes() {
        for shift in [0, 4, 8, 12] {
            let v = typed_uint(0x1000 + u64::from(shift));
            let raw = raw_twin_view(&v).expect("a raw twin");
            assert_eq!(raw, BufferView { unordered: true, form: Form::Raw, address: 0x1000, count: 8 + shift / 4, shift, stride: 1 });
            // The same last byte as the title's view.
            assert_eq!(raw.address + raw.own_bytes(), v.address + v.own_bytes());
        }
    }

    #[test]
    fn other_views_have_no_raw_twin() {
        let v = typed_uint(0x1000);
        for other in [
            BufferView { form: Form::Typed { format: 41, texel: 4 }, ..v },
            BufferView { form: Form::Typed { format: 43, texel: 4 }, ..v },
            BufferView { form: Form::Raw, ..v },
            BufferView { unordered: false, ..v },
            typed_uint(0x1001),
            typed_uint(0x1002),
        ] {
            assert_eq!(raw_twin_view(&other), None, "{other:?}");
        }
    }

    fn lighting_views(gpu: &Gpu) -> Views {
        let d = &gpu.device;
        let space = Arc::new(Space::new(d).unwrap());
        let textures = Arc::new(Textures::new(d).unwrap());
        let tables = Arc::new(Mapped::new(d, WORDS + 65536).unwrap());
        let views = Views::new(d, space, textures, tables, Files::new(d).unwrap()).unwrap();
        Arc::try_unwrap(views).unwrap_or_else(|_| panic!("only the test owns the views"))
    }

    fn placed_read(v: &Views, address: u64, first: u64, count: u32, format: u32, stride: u32) -> Words {
        let mut d = [0; 16];
        (d[0], d[1], d[2]) = (format, decode::BUFFER, 0x1688);
        (d[4], d[5], d[6], d[7], d[8]) = (first as u32, (first >> 32) as u32, count, stride, u32::from(format == 39));
        (d[10], d[11]) = (address as u32, (address >> 32) as u32);
        records::placed(&v.shapes, false, &[1; 14], &d, records::NOWHERE).unwrap()
    }

    #[test]
    fn lighting_reads_match_the_full_decoder() {
        let Some(gpu) = Gpu::get() else { return };
        let mut v = lighting_views(&gpu);
        let address = 9u64 << 30;
        let cpu = v.space.arena(address, 65536, 65536, 65536).unwrap() as u64;
        let mut check = |w: Words| {
            v.options.lighting = false;
            let expected = v.raw_bytes_of(&w);
            v.options.lighting = true;
            assert_eq!(v.raw_bytes_of(&w), expected, "{w:x?}");
            if placed_srv(&w) {
                assert_eq!(v.placed_buffer(&w), v.draw_buffer(&records::read(&v.shapes, &w).unwrap()), "{w:x?}");
            }
        };
        // Use a separate shape table to build the buffer records. They carry no shape index.
        let shapes = Shapes::new(1);
        let mut d = [0; 16];
        d[1] = decode::BUFFER;
        for at in [0, cpu, cpu + 4, address + 12, address + 3, 1 << 62 | 1234] {
            (d[10], d[11]) = (at as u32, (at >> 32) as u32);
            for (format, stride, raw) in [(39, 0, 1), (39, 0, 0), (0, 12, 0), (0, 0, 0), (6, 0, 0), (42, 0, 0), (255, 0, 0)] {
                (d[0], d[7], d[8]) = (format, stride, raw);
                for (low, high, count) in [(0, 0, 0), (3, 0, 13), (u32::MAX, 255, u32::MAX)] {
                    (d[4], d[5], d[6]) = (low, high, count);
                    check(records::placed(&shapes, false, &[1; 14], &d, 11).unwrap());
                }
            }
        }
        check([0; 8]);
        check(records::constants(address, 256, 1));
        let object = crate::render::resources::tests::buffer(address, 65536);
        let name = Name::of(object);
        for unordered in [false, true] {
            check(records::of_object(unordered, name, None, 0).unwrap());
            check(records::of_object(unordered, name, Some(&whole_buffer(128, unordered)), 0).unwrap());
            check(records::of_object(unordered, name, Some(&[28, 4, 0, 0, 0, 1, 0, 0, 0, 0]), 0).unwrap());
        }
        assert_eq!(crate::render::objects::tests::call!(object, 0x10), 0);
        check(records::of_object(false, name, None, 0).unwrap());
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    #[ignore = "CPU microbenchmark, run with optimized tequila-pc and --nocapture"]
    fn lighting_view_cost() {
        use std::hint::black_box;
        let gpu = Gpu::get().expect("D3D12 device");
        let mut v = lighting_views(&gpu);
        let address = 9u64 << 30;
        v.space.hold(address, 65536).unwrap();
        let reads: Vec<_> = (0..16).map(|i| {
            let (format, stride) = if i % 2 == 0 { (39, 0) } else { (0, 16) };
            placed_read(&v, address + i * 1024, i % 4, 32, format, stride)
        }).collect();
        // One pass creates the descriptors, the next reuses them. The mixed run
        // stays within one trip around the ring and includes both D3D12 writes.
        for (label, lists, passes) in [("cached", 1, 8192), ("half reused", 512, 2)] {
            let mut samples = [Vec::new(), Vec::new()];
            let mut ring = DrawViews::new();
            for round in 0..18 {
                for mode in [round % 2, 1 - round % 2] {
                    v.options.lighting = mode != 0;
                    let start = Instant::now();
                    for _ in 0..lists {
                        ring.begin(false);
                        for _ in 0..passes {
                            for w in &reads {
                                black_box(v.raw_bytes_of(black_box(w)));
                                // SAFETY: the vector owns the record throughout the call.
                                black_box(unsafe { v.draw_slot(&mut ring, black_box(w.as_ptr() as u64)) });
                            }
                        }
                    }
                    samples[mode].push(start.elapsed().as_nanos() as f64 / (lists * passes * reads.len()) as f64);
                }
            }
            assert_eq!(ring.written, (36 * lists * reads.len()) as u64);
            for (mode, mut times) in samples.into_iter().enumerate() {
                times.sort_by(f64::total_cmp);
                eprintln!("lighting={mode} raw lookup + draw slot ({label}) median {:.2} ns", times[times.len() / 2]);
            }
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    #[ignore = "parallel CPU microbenchmark, run with optimized tequila-pc and --nocapture"]
    fn parallel_draw_view_cost() {
        measure_draw_views(false);
    }

    #[test]
    #[ignore = "parallel CPU microbenchmark, run with optimized tequila-pc and --nocapture"]
    fn parallel_views_v2_cost() {
        measure_draw_views(true);
    }

    fn measure_draw_views(compare_v2: bool) {
        use std::hint::black_box;
        use std::sync::Barrier;

        const THREADS: usize = 4;
        const LISTS: usize = 512;
        const WIDTH: usize = 32;
        let gpu = Gpu::get().expect("D3D12 device");
        let mut v = lighting_views(&gpu);
        v.options.opt2 = true;
        let address = 9u64 << 30;
        v.space.hold(address, 65536).unwrap();
        // Exercise both the original range hash and the four-way cache in
        // isolation. Shifted reads end together, with the same aligned count.
        let cases: &[(&str, usize, usize, usize, bool)] = if compare_v2 {
            &[
                ("unique", 0, 1, 1, false), ("repeat", 0, 1, 2, false), ("mixed shifts", 2, 1, 2, false),
                ("four shifts", 8, 1, 2, false), ("four strides", 8, 1, 2, true),
            ]
        } else {
            &[("equal lengths", 0, 1, 2, false), ("distinct bases", 0, 4, 2, false), ("mixed", 2, 4, 2, false), ("shared bases", 8, 4, 2, false)]
        };
        for &(label, groups, lengths, passes, strides) in cases {
            let calls = THREADS * LISTS * WIDTH * passes;
            let reads = [256, 512, 1024, 2048].map(|spacing| {
                std::array::from_fn::<_, WIDTH, _>(|i| {
                    let base = if i / 4 < groups { i & !3 } else { i };
                    if strides {
                        let stride = 4 << (i % 4);
                        return placed_read(&v, address + base as u64 * spacing, 0, 128 / stride, 0, stride);
                    }
                    let skip = if compare_v2 { i - base } else { 0 };
                    placed_read(&v, address + base as u64 * spacing, skip as u64, (32 + i % lengths - skip) as u32, 39, 0)
                })
            });
            let mut samples = [Vec::new(), Vec::new()];
            let mut writes = [0; 2];
            for round in 0..18 {
                for mode in [round % 2, 1 - round % 2] {
                    v.options.optimize = compare_v2 || mode != 0;
                    let four = compare_v2 && mode != 0;
                    // No commands are submitted. All recorders have retired
                    // before the next sample starts using these slots again.
                    v.blocks = Blocks::new(v.blocks.count);
                    let barrier = Barrier::new(THREADS);
                    let (v, reads, barrier) = (&v, &reads, &barrier);
                    let mut span: Option<(Instant, Instant)> = None;
                    let mut written = 0;
                    std::thread::scope(|scope| {
                        let workers: Vec<_> = (0..THREADS).map(|_| scope.spawn(move || {
                            let mut ring = DrawViews::with_cache(four);
                            barrier.wait();
                            let start = Instant::now();
                            for list in 0..LISTS {
                                ring.begin(false);
                                for _ in 0..passes {
                                    for w in &reads[list % reads.len()] {
                                        // SAFETY: immutable records live until all workers finish.
                                        black_box(unsafe { v.draw_slot(&mut ring, black_box(w.as_ptr() as u64)) });
                                    }
                                }
                            }
                            (start, Instant::now(), ring.written, ring.reused)
                        })).collect();
                        for worker in workers {
                            let (start, end, made, reused) = worker.join().unwrap();
                            assert_eq!(made + reused, (calls / THREADS) as u64);
                            span = Some(span.map_or((start, end), |(a, b)| (a.min(start), b.max(end))));
                            written += made;
                        }
                    });
                    assert_eq!(v.blocks.over.load(Relaxed), 0);
                    writes[mode] = written;
                    if round >= 2 {
                        let (start, end) = span.unwrap();
                        samples[mode].push((end - start).as_nanos() as f64 / calls as f64);
                    }
                }
            }
            for (mode, mut times) in samples.into_iter().enumerate() {
                times.sort_by(f64::total_cmp);
                let mid = times.len() / 2;
                let median = (times[mid - 1] + times[mid]) / 2.0;
                let option = if compare_v2 { "v2" } else { "spread" };
                eprintln!("{THREADS} threads, {label}, {option}={mode}: median {median:.2} ns/call, {} writes/{calls}", writes[mode]);
            }
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// The views with `LARP_PC_VIEWS_TEX_OPT` off and on, over the same memory and textures.
    fn both_ways(gpu: &Gpu, space: &Arc<Space>, textures: &Arc<Textures>) -> [Arc<Views>; 2] {
        [false, true].map(|tex| {
            let tables = Arc::new(Mapped::new(&gpu.device, WORDS + 65536).unwrap());
            Views::with(&gpu.device, space.clone(), textures.clone(), tables, Files::new(&gpu.device).unwrap(), Options { tex, ..Options::new() }).unwrap()
        })
    }

    /// Runs both ways in turns and prints what a call costs: the median, and the tenth of the samples others on the processor disturbed least.
    fn in_turns(label: &str, rounds: usize, mut run: impl FnMut(usize) -> f64) {
        let mut samples = [Vec::new(), Vec::new()];
        for round in 0..rounds + 2 {
            for mode in [round % 2, 1 - round % 2] {
                let ns = run(mode);
                if round >= 2 {
                    samples[mode].push(ns);
                }
            }
        }
        samples.iter_mut().for_each(|s| s.sort_by(f64::total_cmp));
        let [was, is] = [0, 1].map(|m| (samples[m][samples[m].len() / 2], samples[m][samples[m].len() / 10]));
        eprintln!("{label}: median {:.1} -> {:.1} ns, best tenth {:.1} -> {:.1} ns ({:+.1} %)", was.0, is.0, was.1, is.1, (is.0 / was.0 - 1.0) * 100.0);
    }

    /// The same on some threads that stay, as the engine's do: what a call costs one of them until the last is done.
    fn in_turns_on(label: &str, threads: u32, rounds: usize, calls: usize, run: impl Fn(usize, u32) + Sync) {
        use std::sync::Barrier;
        let (begins, ends) = (Barrier::new(threads as usize + 1), Barrier::new(threads as usize + 1));
        let what = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for t in 0..threads {
                let (begins, ends, what, run) = (&begins, &ends, &what, &run);
                s.spawn(move || loop {
                    begins.wait();
                    let mode = what.load(Acquire);
                    if mode > 1 {
                        return;
                    }
                    run(mode, t);
                    ends.wait();
                });
            }
            in_turns(&format!("{label}, {threads} threads"), rounds, |mode| {
                what.store(mode, Release);
                begins.wait();
                let start = Instant::now();
                ends.wait();
                start.elapsed().as_nanos() as f64 / calls as f64
            });
            what.store(2, Release);
            begins.wait();
        });
    }

    /// The end of a frame in the city: 48,681 slots show textures (the files' line of a VIrage run), some 130 of them are written anew in a frame.
    #[test]
    #[ignore = "CPU microbenchmark, run with optimized tequila-pc and --nocapture"]
    fn look_through_cost() {
        const SHOWN: u32 = 48_681;
        const ANEW: u32 = 130;
        let gpu = Gpu::get().expect("D3D12 device");
        let space = Arc::new(Space::new(&gpu.device).unwrap());
        let textures = Arc::new(Textures::new(&gpu.device).unwrap());
        let ways = both_ways(&gpu, &space, &textures);
        let all: Vec<_> = (0..1024).map(|n| textures.of(0x10_0000 + n * 16, &SMALL).unwrap()).collect();
        let show = |v: &Views, n: u32| {
            let (slot, tex) = (1 + n * 7, &all[n as usize * 37 % all.len()]);
            v.turn(slot, Some(Keep::Ours(tex.clone())));
            v.texture(slot, &tex.resource, None, false);
        };
        ways.iter().for_each(|v| (0..SHOWN).for_each(|n| show(v, n)));
        // What the other threads' work leaves in the caches of this one.
        let mut other = vec![1u64; 6 << 20];
        for cold in [false, true] {
            let mut frame = [0u64; 2];
            in_turns(&format!("look_through, a frame, {}", if cold { "after other work" } else { "one behind the other" }), 24, |mode| {
                let v = &ways[mode];
                let mut spent = Duration::ZERO;
                for _ in 0..ROUND {
                    frame[mode] += 1;
                    let now = frame[mode];
                    (0..ANEW).for_each(|n| show(v, (now as u32 * 7919 + n * 373) % SHOWN));
                    if cold {
                        other.iter_mut().for_each(|w| *w = w.wrapping_mul(5));
                        std::hint::black_box(&other);
                    }
                    let start = Instant::now();
                    v.look_through(now);
                    spent += start.elapsed();
                    v.old.lock().unwrap().clear();
                }
                spent.as_nanos() as f64 / f64::from(ROUND)
            });
        }
        assert!(ways.iter().all(|v| v.counts.stale.load(Relaxed) == 0));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// What a ready table has of its own, written anew in each frame at other addresses: buffers as a rule, one of constants in fourteen.
    #[test]
    #[ignore = "CPU microbenchmark, run with optimized tequila-pc and --nocapture"]
    fn own_entry_cost() {
        // (Not in step with the 64 locks, so that the threads do not meet at each of them.)
        const PLACES: u32 = 1000;
        const FRAMES: usize = 48;
        let gpu = Gpu::get().expect("D3D12 device");
        let space = Arc::new(Space::new(&gpu.device).unwrap());
        let textures = Arc::new(Textures::new(&gpu.device).unwrap());
        let ways = both_ways(&gpu, &space, &textures);
        let address = 9u64 << 30;
        space.hold(address, 16 << 20).unwrap();
        for (label, constants) in [("buffers", 0), ("constants", 1), ("as in the city", 14)] {
            // Three turns of the frames' heaps.
            let turns: Vec<Vec<Words>> = (0..3).map(|turn| (0..PLACES * 4).map(|place| {
                let at = address + turn * (5 << 20) + u64::from(place) * 256;
                if constants != 0 && place % constants == 0 {
                    return records::constants(at, 256, place);
                }
                let mut w = placed_read(&ways[0], at, u64::from(place % 4), 32, 39, 0);
                w[1] = w[1] & 0xfff | place << 12;
                w
            }).collect()).collect();
            for threads in [1, 4] {
                in_turns_on(&format!("an entry of a table's own, {label}"), threads, 32, FRAMES * PLACES as usize, |mode, t| {
                    for frame in 0..FRAMES {
                        let heap = turns[frame % 3].as_ptr() as u64;
                        // SAFETY: records that stay as they are; nobody borrows from them.
                        (t * PLACES..(t + 1) * PLACES).for_each(|place| unsafe { ways[mode].entry(place, heap + 32 * u64::from(place)) });
                    }
                });
            }
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// Seven of eight entries of the ready tables hold a copy of a record they borrow the view of already.
    #[test]
    #[ignore = "CPU microbenchmark, run with optimized tequila-pc and --nocapture"]
    fn borrowed_entry_cost() {
        const PLACES: u32 = 1024;
        let gpu = Gpu::get().expect("D3D12 device");
        let space = Arc::new(Space::new(&gpu.device).unwrap());
        let textures = Arc::new(Textures::new(&gpu.device).unwrap());
        let ways = both_ways(&gpu, &space, &textures);
        let address = 9u64 << 30;
        space.hold(address, 65536).unwrap();
        // The lenders come first, four places have copies of each.
        let mut memory: Vec<Words> = (0..PLACES).map(|place| records::constants(address + u64::from(place % 256) * 256, 256, place)).collect();
        for n in 0..4 * PLACES {
            memory.push(memory[(n * 7 % PLACES) as usize]);
        }
        let heap = memory.as_ptr() as u64;
        // SAFETY: records that stay as they are, here and below.
        ways.iter().for_each(|v| (0..5 * PLACES).for_each(|place| unsafe { v.entry(place, heap + 32 * u64::from(place)) }));
        assert!(ways.iter().all(|v| (PLACES..5 * PLACES).all(|place| v.of(place) == (place - PLACES) * 7 % PLACES)));
        for threads in [1, 4] {
            in_turns_on("an entry that borrows", threads, 32, 64 * PLACES as usize, |mode, t| {
                for _ in 0..64 {
                    ((t + 1) * PLACES..(t + 2) * PLACES).for_each(|place| unsafe { ways[mode].entry(place, heap + 32 * u64::from(place)) });
                }
            });
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// More threads than there are lines: none of them loses a count.
    #[test]
    fn every_threads_views_are_counted_once() {
        let counts = Counts::default();
        std::thread::scope(|s| {
            for t in 0..3 * WRITERS as u32 {
                let counts = &counts;
                s.spawn(move || (0..1000).for_each(|n| counts.one(|w| if (n + t) % 4 == 0 { &w.own } else { &w.borrowed })));
            }
        });
        let all = 3000 * WRITERS as u64;
        assert_eq!(counts.entries(), (all, all / 4 * 3));
        counts.records.fetch_add(5, Relaxed);
        counts.one(|w| &w.records);
        assert_eq!(counts.all(&counts.records, |w| &w.records), 6);
    }

    const SMALL: [u32; 14] = [3, 0, 0, 0, 16, 0, 16, 1 | 1 << 16, 28, 1, 0, 0, 0, 0];

    /// Whether a slot shows a texture it does not keep has the same answer whether the slot was looked at before or not, whatever is written in between,
    /// in the right order or not.
    #[test]
    fn a_slot_found_right_is_looked_at_again_after_every_change() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Arc::new(Space::new(&gpu.device).unwrap());
        let textures = Arc::new(Textures::new(&gpu.device).unwrap());
        let ways = both_ways(&gpu, &space, &textures);
        let all = [1, 2, 3].map(|n| textures.of(n << 16, &SMALL).unwrap());
        let mut seed = 1u64;
        let mut any = |n: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % n
        };
        let mut found = [0; 2];
        for step in 0..4000 {
            let (slot, tex, what) = (1 + any(4) as u32, &all[any(3) as usize], any(8));
            let answers = ways.each_ref().map(|v| {
                match what {
                    0 => _ = v.turn(slot, Some(Keep::Ours(tex.clone()))),
                    1 => v.texture(slot, &tex.resource, None, false),
                    2 | 3 => {
                        v.turn(slot, Some(Keep::Ours(tex.clone())));
                        v.texture(slot, &tex.resource, None, false);
                    }
                    4 => _ = v.turn(slot, None),
                    5 => v.null(slot, 4),
                    _ => {}
                }
                [1, 2, 3, 4].map(|s| v.is_stale(s))
            });
            assert_eq!(answers[0], answers[1], "step {step}: {what} in slot {slot}");
            answers[1].iter().for_each(|&stale| found[usize::from(stale)] += 1);
        }
        assert!(found.iter().all(|&n| n > 1000), "{found:?}");
        // Only the one way remembers, and only until the next change.
        for (v, marks) in ways.iter().zip([0, SEEN_KEPT]) {
            v.turn(9, Some(Keep::Ours(all[0].clone())));
            v.texture(9, &all[0].resource, None, false);
            let mark = || v.stands_in[9].load(Relaxed) & SEEN_KEPT;
            assert_eq!((mark(), v.is_stale(9), mark(), v.is_stale(9)), (0, false, marks, false));
            v.turn(9, None);
            assert_eq!((mark(), v.is_stale(9), mark()), (0, true, 0));
            // The frames' own look finds it, and nothing else.
            for slot in 1..=4 {
                v.turn(slot, None);
                v.null(slot, 4);
            }
            (0..ROUND).for_each(|_| v.frame());
            assert_eq!((v.is_stale(9), v.counts.stale.load(Relaxed)), (false, 1));
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// Views are written and emptied by some threads while another looks through the slots: it finds none wrong, and remembers none as right that is not.
    #[test]
    fn slots_written_while_they_are_looked_through_are_never_taken_for_others() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Arc::new(Space::new(&gpu.device).unwrap());
        let textures = Arc::new(Textures::new(&gpu.device).unwrap());
        let [_, v] = both_ways(&gpu, &space, &textures);
        let all = [1, 2, 3].map(|n| textures.of(n << 16, &SMALL).unwrap());
        let writing = AtomicUsize::new(3);
        std::thread::scope(|s| {
            for t in 0..3u32 {
                let (v, all, writing) = (&v, &all, &writing);
                s.spawn(move || {
                    for n in 0..20_000u32 {
                        let (slot, tex) = (1 + (n * 7 + t) % 200, &all[(n / 3 + t) as usize % 3]);
                        let _making = v.places.making(slot);
                        if n % 5 == 0 {
                            v.turn(slot, None);
                            v.null(slot, 4);
                        } else {
                            v.turn(slot, Some(Keep::Ours(tex.clone())));
                            v.texture(slot, &tex.resource, None, false);
                        }
                    }
                    writing.fetch_sub(1, Release);
                });
            }
            while writing.load(Acquire) != 0 {
                // (All of them lie in the part of this frame.)
                v.look_through(0);
            }
        });
        v.look_through(0);
        assert_eq!(v.counts.stale.load(Relaxed), 0);
        let mut seen = 0;
        for slot in 1..=200 {
            let stands = v.stands_in[slot as usize].load(Relaxed);
            let shard = v.keeps.lock(slot);
            let keeps = shard.get(&slot).map_or(0, |k| if let Keep::Ours(t) = k { t.resource.as_raw() as usize } else { 0 });
            assert_eq!(stands, if keeps == 0 { 0 } else { keeps | SEEN_KEPT }, "slot {slot}");
            seen += usize::from(stands != 0);
        }
        assert!(seen > 0);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// Records of every kind, one written over the other in the same places: what programs and the recorder are told of them, what is remembered to be
    /// done later, and what is counted, is the same with the short ways and without.
    #[test]
    fn a_tables_own_entries_say_the_same_with_and_without_the_short_ways() {
        let Some(gpu) = Gpu::get() else { return };
        pieces::open_with(&gpu.device).expect("a device that opens memory");
        let piece = pieces::new(16 << 20, 0).expect("a piece") as u64;
        let space = Arc::new(Space::new(&gpu.device).unwrap());
        let textures = Arc::new(Textures::new(&gpu.device).unwrap());
        let ways = both_ways(&gpu, &space, &textures);
        let (held, low, arena) = (9u64 << 30, 0x2ff3_0000u64, 40u64 << 30);
        space.hold(held, 4 * 65536).unwrap();
        space.hold(low, 65536).unwrap();
        let cpu = space.arena(arena, 65536, 65536, 65536).unwrap() as u64;
        // The title's own memory, shown to somebody who had an address alone: a buffer may take its place.
        assert_eq!(space.show(piece + 512, 8, Wants::Always("a test")), Ok(true));
        let object = crate::render::resources::tests::buffer(held, 65536);
        let gone = crate::render::resources::tests::buffer(held + 65536, 65536);
        let (name, old) = (Name::of(object), Name::of(gone));
        assert_eq!(crate::render::objects::tests::call!(gone, 0x10), 0);
        const PLACE: u32 = 700;
        // Buffers have no number among the shapes, so the records of the one way are the other's.
        let shapes = &ways[0].shapes;
        let mut all = Vec::new();
        for at in [held, held + 4, held + 65536 - 16, low + 256, arena + 512, cpu + 1024, piece + 256, 30 << 30, 0] {
            for (format, stride, raw) in [(39, 0, 1), (0, 16, 0), (0, 12, 0), (42, 0, 0), (28, 0, 0), (6, 0, 0), (255, 0, 0)] {
                for (first, count) in [(0u32, 16u32), (3, 40_000), (1, 0)] {
                    for unordered in [false, true] {
                        let mut d = [0; 16];
                        (d[0], d[1], d[8]) = (format, decode::BUFFER, raw);
                        if unordered {
                            (d[2], d[4], d[5]) = (first, count, stride);
                        } else {
                            (d[2], d[4], d[6], d[7]) = (0x1688, first, count, stride);
                        }
                        (d[10], d[11]) = (at as u32, (at >> 32) as u32);
                        all.push(records::placed(shapes, unordered, &[1; 14], &d, PLACE).unwrap());
                    }
                }
            }
            for (by, size) in [(0, 256), (16, 48), (256, 65536), (4, 256), (0, 0)] {
                all.push(records::constants(at + by, size, PLACE));
            }
        }
        for name in [name, old] {
            all.push(records::of_object(false, name, None, PLACE).unwrap());
            all.push(records::of_object(false, name, Some(&whole_buffer(128, false)), PLACE).unwrap());
            all.push(records::of_object(true, name, Some(&whole_buffer(128, true)), PLACE).unwrap());
        }
        all.push(records::of_object(false, Name { object: 0, turn: 0 }, Some(&[0, 11, 0x1688, 0, 0x1000, 0, 0, 0, 0, 0]), PLACE).unwrap());
        all.push([0; 8]);
        let state = |v: &Views| {
            let (at, c) = (PLACE as usize, &v.counts);
            // (What was copied lies in memory of the one's own: there, in the same place.)
            let copies = v.copies.lock().unwrap().as_ref().map_or((0, 0), |c| (c.memory.va, c.memory.short));
            let (va, size) = v.bytes(PLACE);
            let own = copies.0 != 0 && va.wrapping_sub(copies.0) < COPIES;
            let (from, word) = if own { (copies.0, (copies.1 / 16) as u32) } else { (0, 0) };
            let told = v.told[at].load(Relaxed) - (u64::from(word) | u64::from(word) << 32);
            let shown = v.bytes_in(PLACE);
            let mut nulls: Vec<_> = v.nulls.lock().unwrap().iter().map(|(k, n)| (k.clone(), *n)).collect();
            nulls.sort();
            (
                (v.of(PLACE), own, (va - from, size), (shown.0 - from, shown.1, shown.2), v.shift(PLACE), v.word(PLACE, true) - word, v.texture_in(PLACE), told),
                (v.stride_of.as_ref().map(|s| s[at].load(Relaxed)), v.turns[at].load(Relaxed), v.waits[at].load(Relaxed), v.stands_in[at].load(Relaxed)),
                (v.bare.lock().unwrap().len(), v.loose.lock().unwrap().len(), v.scenes.of(PLACE), v.guards.as_ref().map(|g| g.has(PLACE))),
                [c.all(&c.records, |w| &w.records), c.all(&c.buffers, |w| &w.buffers), c.all(&c.constants, |w| &w.constants)],
                [&c.off, &c.long, &c.copied, &c.between, &c.empty].map(|n| n.load(Relaxed)),
                nulls,
            )
        };
        let mut short = 0;
        let count = all.len();
        for (n, w) in (0..3).flat_map(|n| (0..count).map(move |i| i * (2 * n + 1) % count)).map(|i| &all[i]).enumerate() {
            let mut turn = ways.each_ref();
            if n % 2 == 1 {
                turn.reverse();
            }
            // SAFETY: the record stays as it is.
            turn.iter().for_each(|v| unsafe { v.entry(PLACE, w.as_ptr() as u64) });
            assert_eq!(state(&ways[0]), state(&ways[1]), "{n}: {w:x?}");
            short += usize::from(ways[1].va(PLACE) != 0);
        }
        assert!(short > 400, "{short} show something");
        // And both do the same with what was left for later.
        std::thread::sleep(2 * ANNOUNCED);
        ways.iter().for_each(|v| v.settle());
        assert_eq!(state(&ways[0]), state(&ways[1]));
        ways.iter().for_each(|v| v.moved(piece, 4096));
        assert_eq!(state(&ways[0]), state(&ways[1]));
        assert_eq!(crate::render::objects::tests::call!(object, 0x10), 0);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn view_deferral_defaults_to_wine_and_accepts_explicit_overrides() {
        for wine in [true, false] {
            assert_eq!(defer_views(None, || wine), wine);
            assert_eq!(defer_views(Some("unknown"), || wine), wine);
        }
        assert!(defer_views(Some(" 1 "), || panic!("unnecessary probe")));
        assert!(!defer_views(Some("0"), || panic!("unnecessary probe")));
        assert_eq!(defer_on_wine(), defer_views(std::env::var("LARP_PC_DEFER_VIEWS").ok().as_deref(), crate::panels::f1::base::rig::on_wine));
        let options = Options::new();
        assert_eq!(options.defer, defer_on_wine());
        assert_eq!(options.opt2, super::super::dlss_inputs::says("LARP_PC_VIEWS_OPT2"));
        assert_eq!(options.opt3, super::super::dlss_inputs::says("LARP_PC_VIEWS_OPT3"));
        assert_eq!(matches!(DrawViews::new().recent, Recent::Four(_)), super::super::dlss_inputs::says("LARP_PC_VIEWS_V2"));
    }

    #[test]
    fn earlier_lists_keep_their_slot_through_replacement_and_clear_until_retirement() {
        const READ: &str = r#"ByteAddressBuffer b : register(t0); RWByteAddressBuffer o : register(u0);
            [RootSignature("DescriptorTable(SRV(t0)), UAV(u0)")]
            [numthreads(1,1,1)] void main() { o.Store(0, b.Load(0)); }"#;
        // The stride the heap's own list gives for slot 63.
        let stride_read = READ.replace("b.Load(0)", "b.Load(63 * 4)");
        let compiled = |code: &str| crate::render::pipelines::tests::compiled("cs_6_6", code);
        let (Some(gpu), Some(code), Some(stride_code)) = (Gpu::get(), compiled(READ), compiled(&stride_read)) else { return };
        let d = &gpu.device;
        // SAFETY: our own shaders with embedded root signature, bound below to live buffers.
        let program = |code: &[u8]| -> (ID3D12RootSignature, ID3D12PipelineState) { unsafe {
            let root: ID3D12RootSignature = d.CreateRootSignature(0, code).unwrap();
            let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::ManuallyDrop::new(Some(root.clone())),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            let state = d.CreateComputePipelineState(&desc).unwrap();
            std::mem::ManuallyDrop::drop(&mut desc.pRootSignature);
            (root, state)
        } };
        let (view, strides) = (program(&code), program(&stride_code));
        let out = super::super::testgpu::committed(d, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        let space = Arc::new(Space::new(d).unwrap());
        let address = 9u64 << 30;
        space.hold(address, 256).unwrap();
        // SAFETY: both ranges are in the held tile.
        unsafe {
            space.write(address, [11; 16].as_ptr(), 16).unwrap();
            space.write(address + 16, [22; 16].as_ptr(), 16).unwrap();
        }
        for (defer, opt2, opt3) in [(false, true, true), (true, true, true), (true, true, false), (true, false, true)] {
            let tables = Arc::new(Mapped::new(d, WORDS + 65536).unwrap());
            let options = Options { defer, opt2, opt3, ..Options::new() };
            let v = Views::with(d, space.clone(), Arc::new(Textures::new(d).unwrap()), tables, Files::new(d).unwrap(), options).unwrap();
            let slot = 63;
            let install = |address| assert!(v.buffer(slot, &BufferView { unordered: false, form: Form::Raw, address, count: 4, shift: 0, stride: 4 }));
            let bind = || (v.heaps(), v.card(slot), v.sampler_card(0), v.card(SYSTEM + STRIDES));
            type Bound = ([Option<ID3D12DescriptorHeap>; 2], D3D12_GPU_DESCRIPTOR_HANDLE, D3D12_GPU_DESCRIPTOR_HANDLE, D3D12_GPU_DESCRIPTOR_HANDLE);
            let run = |(root, state): &(ID3D12RootSignature, ID3D12PipelineState), heaps: &[Option<ID3D12DescriptorHeap>; 2], handle: D3D12_GPU_DESCRIPTOR_HANDLE| {
                // SAFETY: the handle belongs to the saved heap and the backing buffers live through execution.
                gpu.run(|l| unsafe {
                    l.SetDescriptorHeaps(heaps);
                    l.SetComputeRootSignature(root);
                    l.SetPipelineState(state);
                    l.SetComputeRootDescriptorTable(0, handle);
                    l.SetComputeRootUnorderedAccessView(1, out.GetGPUVirtualAddress());
                    l.Dispatch(1, 1, 1);
                });
                gpu.read_buffer(&out, 0, 4)
            };
            // What a program reads through its list's heap, and that the heap's strides say of the slot what it shows.
            let read = |b: &Bound| {
                let bytes = run(&view, &b.0, b.1);
                let stride = u32::from_le_bytes(run(&strides, &b.0, b.3).try_into().unwrap());
                assert_eq!(stride != 0, bytes != [0; 4], "the strides are not those of the heap");
                bytes
            };
            install(address);
            let first = bind();
            assert_eq!(read(&first), [11; 4]);
            assert_eq!(v.deferred.is_some(), defer);
            // The frame ends on another thread while this one is still filling the original list.
            std::thread::scope(|s| s.spawn(|| v.frame()).join().unwrap());
            assert_eq!(v.card(slot).ptr, first.1.ptr);
            let second = bind();
            assert_eq!(read(&second), [11; 4]);
            assert_eq!(first.1.ptr != second.1.ptr, defer);
            assert_eq!(first.2.ptr != second.2.ptr, defer);
            install(address + 16);
            assert_eq!(read(&second), [22; 4]);
            if !defer {
                assert_eq!(read(&first), [22; 4]);
                continue;
            }
            v.frame();
            v.null(slot, decode::BUFFER);
            for _ in 2..FRAMES {
                let current = bind();
                assert_ne!(current.1.ptr, first.1.ptr);
                assert_eq!(read(&current), [0; 4]);
                assert_eq!(read(&first), [11; 4]);
                assert_eq!(read(&second), [22; 4]);
                v.frame();
            }
            let reused = bind();
            assert_eq!(reused.1.ptr, first.1.ptr);
            assert_eq!(read(&reused), [0; 4]);
            assert_eq!(read(&second), [22; 4]);
            // A frame that ends while the slot is written: no copy, used or left, has the view of one and the stride of the other.
            let d = v.deferred.as_ref().unwrap();
            for round in 0..300 {
                let start = std::sync::Barrier::new(2);
                std::thread::scope(|s| {
                    s.spawn(|| {
                        start.wait();
                        v.frame();
                    });
                    start.wait();
                    if round % 2 == 0 { install(address) } else { v.null(slot, decode::BUFFER) }
                });
                for i in 0..FRAMES as usize {
                    let (h, slots) = (d.heap(&v.visible, i), [slot, SYSTEM + STRIDES]);
                    let [shown, strides] = slots.map(|slot| h.seen.card(slot));
                    read(&([Some(h.seen.heap.clone()), Some(h.samplers.heap.clone())], shown, h.samplers.card(0), strides));
                }
            }
            assert_eq!(gpu.complaints(), Vec::<String>::new());
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn only_slots_the_engine_never_writes_are_clamped() {
        for slot in [0, 1, SAMPLERS - 1, SAMPLERS, SAMPLERS + 1, SAMPLER_SLOTS - 1] {
            for clamp in [false, true] {
                let d = fallback_sampler(slot, clamp);
                let past = if clamp && slot >= SAMPLERS { D3D12_TEXTURE_ADDRESS_MODE_CLAMP } else { D3D12_TEXTURE_ADDRESS_MODE_WRAP };
                assert_eq!([d.AddressU, d.AddressV, d.AddressW], [past; 3], "{slot}");
                assert_eq!((d.Filter, d.MipLODBias, d.MinLOD, d.MaxLOD), (D3D12_FILTER_MIN_MAG_MIP_LINEAR, 0.0, 0.0, f32::MAX));
            }
        }
    }

    /// Reads a texture of the columns 0 and 1 at its left edge and in its middle, through both kinds of slots, in every heap of the rotation.
    #[test]
    fn unwritten_sampler_slots_stay_linear_and_clamped_in_every_heap() {
        const READ: &str = r#"Texture2D<float> t : register(t0); SamplerState s : register(s0); RWByteAddressBuffer o : register(u0);
            [RootSignature("DescriptorTable(SRV(t0)), DescriptorTable(Sampler(s0)), UAV(u0)")]
            [numthreads(1,1,1)] void main() {
                o.Store(0, asuint(t.SampleLevel(s, float2(0, 0.5), 0))); o.Store(4, asuint(t.SampleLevel(s, float2(0.5, 0.5), 0))); }"#;
        let (Some(gpu), Some(code)) = (Gpu::get(), crate::render::pipelines::tests::compiled("cs_6_0", READ)) else { return };
        let d = &gpu.device;
        // SAFETY: our own shader with its root signature; plain creations.
        let (root, state, texture, shown) = unsafe {
            let root: ID3D12RootSignature = d.CreateRootSignature(0, &code).unwrap();
            let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::ManuallyDrop::new(Some(root.clone())),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            let state: ID3D12PipelineState = d.CreateComputePipelineState(&desc).unwrap();
            std::mem::ManuallyDrop::drop(&mut desc.pRootSignature);
            let plane = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: 2,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_R32_FLOAT,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let mut texture: Option<ID3D12Resource> = None;
            d.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &plane, D3D12_RESOURCE_STATE_COMMON, None, &mut texture).unwrap();
            let texture = texture.unwrap();
            let shown = Heap::new(d, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, 1, true).unwrap();
            d.CreateShaderResourceView(&texture, None, shown.at(0));
            (root, state, texture, shown)
        };
        let rows = super::super::testgpu::committed(d, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
        gpu.write_buffer(&rows, 0, &[0f32, 1.0].map(f32::to_le_bytes).concat());
        gpu.copy_rows(&texture, &rows, DXGI_FORMAT_R32_FLOAT, [2, 1], 256, true);
        let out = super::super::testgpu::committed(d, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        let space = Arc::new(Space::new(d).unwrap());
        for (defer, clamp) in [(false, true), (true, true), (false, false)] {
            let tables = Arc::new(Mapped::new(d, WORDS + 65536).unwrap());
            let options = Options { defer, clamp, ..Options::new() };
            let v = Views::with(d, space.clone(), Arc::new(Textures::new(d).unwrap()), tables, Files::new(d).unwrap(), options).unwrap();
            for frame in 0..=FRAMES {
                for (slot, edge) in [(0, 0.5), (SAMPLERS - 1, 0.5), (SAMPLERS, if clamp { 0.0 } else { 0.5 }), (SAMPLER_SLOTS - 1, if clamp { 0.0 } else { 0.5 })] {
                    // SAFETY: heaps and memory that live until the list has run.
                    gpu.run(|l| unsafe {
                        l.SetDescriptorHeaps(&[Some(shown.heap.clone()), v.heaps()[1].clone()]);
                        l.SetComputeRootSignature(&root);
                        l.SetPipelineState(&state);
                        l.SetComputeRootDescriptorTable(0, shown.card(0));
                        l.SetComputeRootDescriptorTable(1, v.sampler_card(slot));
                        l.SetComputeRootUnorderedAccessView(2, out.GetGPUVirtualAddress());
                        l.Dispatch(1, 1, 1);
                    });
                    let read: Vec<f32> = gpu.read_buffer(&out, 0, 8).as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
                    assert_eq!(read, [edge, 0.5], "slot {slot}, frame {frame}, defer {defer}, clamp {clamp}");
                }
                v.frame();
            }
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn copy_spans_preserve_holes_repeats_and_source_order() {
        assert_eq!(copy_spans(&[]).next(), None);
        assert_eq!(copy_spans(&[8, 9, 10]).collect::<Vec<_>>(), [(8, 3)]);
        let slots = [8, 9, 10, 4, 4, 5, NULL, NULL, 0, 1, 0];
        assert_eq!(copy_spans(&slots).collect::<Vec<_>>(), [(8, 3), (4, 1), (4, 2), (NULL, 1), (NULL, 1), (0, 2), (0, 1)]);
        for count in [1, 12, 16, 63, 64, 65, 127, 128, 129, BLOCK] {
            let slots: Vec<_> = (0..count).map(|i| if i % 3 == 0 { NULL } else { i * 2 }).collect();
            assert_eq!(copy_spans(&slots).count(), count as usize);
            assert!(copy_spans(&slots).flat_map(|(start, n)| start..start + n).eq(slots.iter().copied()));
        }
    }

    #[test]
    fn placed_views_read_the_same_words_and_address_with_or_without_padding() {
        let compact = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 0x1234_5678, 0x9abc_def0];
        let mut padded = [u32::MAX; 16];
        padded[..12].copy_from_slice(&compact);
        assert_eq!(placed_view(&compact), (&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9], 0x9abc_def0_1234_5678));
        assert_eq!(placed_view(&padded), placed_view(&compact));
    }

    #[test]
    fn missing_shadows_still_publish_the_uav_and_release_the_previous_guard() {
        let debug = std::env::var("TEQUILA_D3D_DEBUG").as_deref() == Ok("1");
        let Some(gpu) = Gpu::get() else {
            assert!(!debug, "debug verification requested but no D3D12 device");
            return;
        };
        let d = &gpu.device;
        if debug {
            d.cast::<ID3D12InfoQueue>().expect("D3D12 debug layer must be active");
        }
        let mut space = Space::new(d).unwrap();
        space.shadows = None;
        let space = Arc::new(space);
        let address = 9u64 << 30;
        space.hold(address, 65536).unwrap();
        let textures = Arc::new(Textures::new(d).unwrap());
        let tables = Arc::new(Mapped::new(d, WORDS + 65536).unwrap());
        let views = Views::new(d, space.clone(), textures, tables, Files::new(d).unwrap()).unwrap();
        let mut v = Arc::into_inner(views).unwrap();
        // Simulate guard tracking outliving the shadow backing, including a guard due to be dropped.
        let slot = 10;
        let guards = Guards::new(v.options.opt3);
        guards.replace(slot, Some(Arc::new(WritableView { space: space.clone(), address, len: 64 })));
        v.guards = Some(guards);
        let view = BufferView { unordered: true, form: Form::Raw, address, count: 16, shift: 0, stride: 4 };
        assert!(v.buffer(slot, &view));
        assert_eq!(v.bytes_in(slot), (space.va(address), 64, true));
        assert!(!v.guards.as_ref().unwrap().has(slot));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn copied_guards_keep_plain_and_visible_owners_independent_in_both_modes() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Arc::new(Space::new(&gpu.device).unwrap());
        let Some(shadows) = &space.shadows else { return };
        let address = 9u64 << 30;
        space.hold(address, 65536).unwrap();
        for batch in [false, true] {
            let guards = Guards::new(batch);
            let view = |offset| {
                shadows.guard(address + offset, 64, true);
                Arc::new(WritableView { space: space.clone(), address: address + offset, len: 64 })
            };
            let (a, b) = (view(0), view(256));
            guards.replace(10, Some(a.clone()));
            guards.replace(RING, Some(b.clone()));
            guards.copied(RING, [10, NULL, 10, RING].into_iter());
            assert_eq!((Arc::strong_count(&a), Arc::strong_count(&b)), (4, 3));
            guards.replace(10, None);
            guards.copied(RING, [NULL, RING, NULL, NULL].into_iter());
            assert_eq!((Arc::strong_count(&a), Arc::strong_count(&b)), (1, 3));
            assert!(guards.has(RING) && guards.has(RING + 1));
            guards.replace(RING, None);
            assert!(guards.has(RING + 1));
            guards.copied(RING + 1, std::iter::once(NULL));
            assert!(guards.slots.lock().unwrap().is_empty());
            assert_eq!(Arc::strong_count(&b), 1);
        }
        assert!(space.shadow_backed(address, 512));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn blocks_go_round_and_say_when_they_are_too_few() {
        let b = Blocks::new(4);
        assert_eq!((b.take(), b.take(), b.take(), b.take()), (0, 1, 2, 3));
        assert_eq!(b.over.load(Relaxed), 0);
        assert_eq!((b.take(), b.over.load(Relaxed)), (0, 1));
        // A frame's blocks are free again when the frames after it have passed.
        (0..RING_FRAMES).for_each(|_| b.frame());
        assert_eq!((b.take(), b.over.load(Relaxed), b.most.load(Relaxed)), (1, 2, 5));
        b.frame();
        assert_eq!((b.take(), b.over.load(Relaxed)), (2, 2));
    }

    #[test]
    fn constants_back_the_reserved_low_range_only_on_the_first_copy() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Arc::new(Space::new(&gpu.device).unwrap());
        let textures = Arc::new(Textures::new(&gpu.device).unwrap());
        let tables = Arc::new(Mapped::new(&gpu.device, WORDS + 65536).unwrap());
        let v = Views::new(&gpu.device, space.clone(), textures, tables, Files::new(&gpu.device).unwrap()).unwrap();
        v.frame();
        let lazy = lazy_copies();
        assert_eq!(v.copies.lock().unwrap().is_none(), lazy);
        let address = (9u64 << 30) + 16;
        space.hold(address, 256).unwrap();
        let bytes = [0xabu8; 256];
        // SAFETY: both source and held range cover the whole array.
        unsafe { space.write(address, bytes.as_ptr(), 256) }.unwrap();
        let before = space.counts.heaps.load(Relaxed);
        let (va, short) = v.copy_constants(20, address, 256).unwrap();
        let next = v.copy_constants(21, address, 256).unwrap();
        assert_eq!(space.counts.heaps.load(Relaxed) - before, if lazy { COPIES } else { 0 });
        let copies = v.copies.lock().unwrap();
        let memory = &copies.as_ref().unwrap().memory;
        assert_eq!((va, short), (memory.va, short_word(memory.short)));
        assert_eq!(next, (va + 256, short_word(memory.short + 256)));
        let (window, offset) = space.place(memory.short).unwrap();
        assert_eq!(gpu.read_buffer(window, offset, 512), bytes.repeat(2));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// As the programs of the lamps' shadows do it: the slot's number out of memory, the mark, and a ray through what is in the heap there.
    #[test]
    fn a_program_that_picks_a_structure_by_its_slot_hits_what_is_in_it() {
        const TRACE: &str = r#"cbuffer c : register(b0) { uint slot; uint at; }
            ByteAddressBuffer shifts : register(t0); RWByteAddressBuffer o : register(u0);
            [RootSignature("RootFlags(CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED), RootConstants(num32BitConstants = 2, b0), SRV(t0), UAV(u0)")]
            [numthreads(1,1,1)] void main() {
                uint hit = 2;
                if (shifts.Load(slot * 4) == 0x80u) {
                    RaytracingAccelerationStructure s = ResourceDescriptorHeap[slot];
                    RayDesc ray; ray.Origin = 0; ray.Direction = float3(0, 0, 1); ray.TMin = 0; ray.TMax = 10;
                    RayQuery<RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH> q;
                    q.TraceRayInline(s, 0, 0xff, ray);
                    q.Proceed();
                    hit = q.CommittedStatus() == COMMITTED_TRIANGLE_HIT ? 1 : 0;
                }
                o.Store(at * 4, hit);
            }"#;
        const UNMARKED: u32 = 2;
        const HIT: u32 = 1;
        let (Some(gpu), Some(code)) = (Gpu::get(), crate::render::pipelines::tests::compiled("cs_6_6", TRACE)) else { return };
        let mapper = crate::render::mapper::Mapper::new(&gpu.device).unwrap();
        let rays = crate::render::rays::Rays::new(&gpu.device, &mapper).unwrap();
        if !rays.on() || !scenes::on() {
            return;
        }
        let space = Arc::new(Space::new(&gpu.device).unwrap());
        let textures = Arc::new(Textures::new(&gpu.device).unwrap());
        let tables = Arc::new(Mapped::new(&gpu.device, WORDS + 65536).unwrap());
        let v = Views::new(&gpu.device, space, textures, tables, Files::new(&gpu.device).unwrap()).unwrap();
        let of = Arc::downgrade(&v);
        rays.on_change(Box::new(move |change| of.upgrade().unwrap().structure_changed(change)));

        // A triangle across the ray, and one instance of it.
        let input = Mapped::new(&gpu.device, 512).unwrap();
        // SAFETY: inside the mapping, which nothing reads yet.
        unsafe { (input.cpu as *mut [[f32; 3]; 3]).write([[-10.0, -10.0, 2.0], [10.0, -10.0, 2.0], [0.0, 10.0, 2.0]]) };
        let geometry = D3D12_RAYTRACING_GEOMETRY_DESC {
            Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
            Flags: D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE,
            Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                    VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                    VertexCount: 3,
                    VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: input.va, StrideInBytes: 12 },
                    ..Default::default()
                },
            },
        };
        let bottom = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
            Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL,
            NumDescs: 1,
            Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { pGeometryDescs: &geometry },
            ..Default::default()
        };
        let top = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
            Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
            NumDescs: 1,
            Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { InstanceDescs: input.va + 256 },
            ..Default::default()
        };
        let [blas, tlas] = [0; 2].map(|_| rays.take(64 << 10).unwrap());
        // SAFETY: as above.
        unsafe {
            ((input.cpu + 256) as *mut D3D12_RAYTRACING_INSTANCE_DESC).write(D3D12_RAYTRACING_INSTANCE_DESC {
                Transform: [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.],
                _bitfield1: 0xff00_0000,
                _bitfield2: 0,
                AccelerationStructure: blas,
            });
        }
        let notes = crate::render::rays::own_buffer(&gpu.device, 64 << 10).unwrap();
        let build = |to: u64, what: &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS| {
            // SAFETY: inputs, notes and the structure's memory are there until the list is through.
            gpu.run(|list| unsafe {
                let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                    DestAccelerationStructureData: to,
                    Inputs: *what,
                    ScratchAccelerationStructureData: notes.GetGPUVirtualAddress(),
                    ..Default::default()
                };
                list.BuildRaytracingAccelerationStructure(&desc, None);
            });
        };

        // SAFETY: our own program with its root signature in it.
        let (root, state): (ID3D12RootSignature, ID3D12PipelineState) = unsafe {
            let root: ID3D12RootSignature = gpu.device.CreateRootSignature(0, &code).unwrap();
            let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::ManuallyDrop::new(Some(root.clone())),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            let state = gpu.device.CreateComputePipelineState(&desc).unwrap();
            std::mem::ManuallyDrop::drop(&mut desc.pRootSignature);
            (root, state)
        };
        let out = crate::render::rays::own_buffer(&gpu.device, 256).unwrap();
        let trace = |slots: &[u32]| {
            // SAFETY: the views' heaps and buffers live through the run.
            gpu.run(|list| unsafe {
                list.SetDescriptorHeaps(&v.heaps());
                list.SetComputeRootSignature(&root);
                list.SetPipelineState(&state);
                list.SetComputeRootShaderResourceView(1, v.shifts.va);
                list.SetComputeRootUnorderedAccessView(2, out.GetGPUVirtualAddress());
                for (i, slot) in slots.iter().enumerate() {
                    list.SetComputeRoot32BitConstants(0, 2, [*slot, i as u32].as_ptr().cast(), 0);
                    list.Dispatch(1, 1, 1);
                }
            });
            gpu.read_buffer(&out, 0, 4 * slots.len() as u64).as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect::<Vec<_>>()
        };
        let record = |at: u64, origin: u32| {
            let desc = [0, 11, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, 0, at as u32, (at >> 32) as u32, 0, 0, 0, 0];
            records::of_object(false, Name::of(0), Some(&desc), origin).unwrap()
        };
        // (The records of a heap of the engine's lie in a row; these stand alone, and nothing asks for their neighbours.)
        let write = |slot: u32, at: u64| {
            let w = record(at, slot);
            // SAFETY: the record is there for the call.
            unsafe { v.record(slot, w.as_ptr() as u64) };
        };

        // The record comes before the build, as a rule. Nothing may be traced until then.
        write(100, tlas);
        assert_eq!(trace(&[100, 101]), [UNMARKED; 2]);
        build(blas, &bottom);
        build(tlas, &top);
        let built = crate::render::rays::Built { flags: 0, sum: 1, small: false };
        rays.built(blas, built, 0, false);
        write(102, blas);
        assert_eq!(trace(&[100, 102]), [UNMARKED; 2], "nobody said that it is built, and one of geometry is nothing to begin in");
        rays.built(tlas, built, 0, true);
        // One written later, and a copy of a record in a ready table: a program asks for either by its own number.
        write(101, tlas);
        let copied = record(tlas, 100);
        // SAFETY: as above.
        unsafe { v.entry(103, copied.as_ptr() as u64) };
        assert_eq!(v.of(103), 103);
        assert_eq!(trace(&[100, 101, 102, 103]), [HIT, HIT, UNMARKED, HIT]);
        // The mark is no shift of a raw view.
        assert_eq!((v.shift(100), v.slot_word(100, true), v.slot_word(100, false)), (0, 100, 100));
        // Another record in the place of one.
        // SAFETY: as above.
        unsafe { v.record(101, [0u32; 8].as_ptr() as u64) };
        assert_eq!(trace(&[100, 101]), [HIT, UNMARKED]);
        // Lists on their way still read it when its memory is given back; it is shown no longer than that is there.
        assert!(rays.given_back(tlas, "test"));
        assert_eq!(trace(&[100]), [HIT]);
        for _ in 1..super::super::field::FRAMES {
            v.frame();
            rays.frame();
        }
        assert_eq!(trace(&[100, 103]), [UNMARKED; 2]);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn compact_read_keys_distinguish_every_decoded_buffer_format() {
        let mut reads = Vec::new();
        for format in 0..=255 {
            let mut words = whole_buffer(128, false);
            words[0] = format;
            words[8] = 0;
            if let Ok(v) = decode::buffer(&words, false, 65536) {
                reads.push(v);
            }
        }
        for (first, count, stride) in [(0, 32, 4), (1, 31, 4), (2, 30, 4), (3, 29, 4), (0, 16, 8), (0, 32, 65535)] {
            let words = [0, decode::BUFFER, 0, 0, first, 0, count, stride, 0, 0];
            reads.push(decode::buffer(&words, false, 65536).unwrap());
        }
        let packed = |k: ReadKey| (ReadSlot::start(k), k.count);
        for a in &reads {
            let key = ReadKey::of(a);
            assert!(key != ReadKey::default());
            for b in &reads {
                assert_eq!(key == ReadKey::of(b), a == b, "{a:?} vs {b:?}");
                assert_eq!(packed(key) == packed(ReadKey::of(b)), a == b, "{a:?} vs {b:?}");
            }
        }
    }

    #[test]
    fn one_cache_line_keeps_four_strides_and_clears_all_ways_at_once() {
        let mut ring = DrawViews::with_cache(true);
        let keys = [1, 4, 16, 65535].map(|stride| ReadKey {
            address: super::super::space::SPAN - 128, count: 32, stride, shift: 0, format: 0,
        });
        let index = keys[0].index(true, true);
        for (i, key) in keys.into_iter().enumerate() {
            assert_eq!(key.index(true, true), index);
            ring.recent.insert(index, key, RING + i as u32, i != 0);
        }
        for (i, key) in keys.into_iter().enumerate() {
            assert_eq!(ring.recent.find(index, key), Some(RING + i as u32));
        }
        ring.recent.insert(index, keys[0], RING + 4, false);
        assert_eq!(ring.recent.find(index, keys[0]), Some(RING + 4));
        for key in &keys[1..] {
            assert_eq!(ring.recent.find(index, *key), None);
        }
    }

    #[test]
    fn four_shifted_reads_survive_together_only_in_the_current_list() {
        let Some(gpu) = Gpu::get() else { return };
        let mut v = lighting_views(&gpu);
        v.options.opt2 = true;
        let address = 9u64 << 30;
        v.space.hold(address, 65536).unwrap();
        let reads = [0, 1, 2, 3].map(|i| placed_read(&v, address, i, 32 - i as u32, 39, 0));
        for four in [false, true] {
            let mut ring = DrawViews::with_cache(four);
            let draw = |ring: &mut DrawViews, i: usize| {
                // SAFETY: the four records live unchanged throughout the test.
                let slot = unsafe { v.draw_slot(ring, reads[i].as_ptr() as u64) };
                assert_eq!(v.shift(slot), i as u32);
                assert_eq!(v.bytes_in(slot), (v.space.va(address + i as u64 * 4), 128, false));
                slot
            };
            let first = [0, 1, 2, 3].map(|i| draw(&mut ring, i));
            for (i, slot) in first.into_iter().enumerate() {
                assert_eq!(draw(&mut ring, i) == slot, four);
            }
            assert_eq!((ring.written, ring.reused), if four { (4, 4) } else { (8, 0) });
            ring.begin(false);
            for i in [0, 3, 2, 1] {
                assert!(!first.contains(&draw(&mut ring, i)));
            }
            assert_eq!(ring.written, if four { 8 } else { 12 });
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn draw_slots_only_share_identical_read_views_within_one_list() {
        let Some(gpu) = Gpu::get() else { return };
        if std::env::var("TEQUILA_D3D_DEBUG").as_deref() == Ok("1") {
            gpu.device.cast::<ID3D12InfoQueue>().expect("D3D12 debug layer");
        }
        let space = Arc::new(Space::new(&gpu.device).unwrap());
        let textures = Arc::new(Textures::new(&gpu.device).unwrap());
        let tables = Arc::new(Mapped::new(&gpu.device, WORDS + 65536).unwrap());
        let v = Views::new(&gpu.device, space.clone(), textures, tables, Files::new(&gpu.device).unwrap()).unwrap();
        let address = 9u64 << 30;
        space.hold(address, 65536).unwrap();
        let mut ring = DrawViews::new();
        let draw = |ring: &mut DrawViews, unordered: bool, first, count, stride| {
            let mut d = [0u32; 16];
            let i = if unordered { 2 } else { 4 };
            (d[1], d[i], d[i + 2], d[i + 3]) = (1, first, count, stride);
            (d[10], d[11]) = (address as u32, (address >> 32) as u32);
            let w = records::placed(&v.shapes, unordered, &[1; 14], &d, records::NOWHERE).unwrap();
            // SAFETY: the record is on this thread's stack for the whole call.
            unsafe { v.draw_slot(ring, w.as_ptr() as u64) }
        };
        let first = draw(&mut ring, false, 1, 16, 4);
        assert_eq!(v.bytes_in(first), (space.va(address + 4), 68, false));
        assert_eq!(v.shift(first), 1);
        assert_eq!(draw(&mut ring, false, 1, 16, 4), first);
        assert_ne!(draw(&mut ring, false, 2, 15, 4), first, "same aligned range, different shift");
        let second = draw(&mut ring, false, 1, 16, 4);
        assert_eq!(second == first, v.options.opt2);
        assert_ne!(draw(&mut ring, false, 1, 17, 4), second);
        let four = draw(&mut ring, false, 2, 16, 4);
        assert_ne!(draw(&mut ring, false, 1, 8, 8), four, "same bytes, different stride");
        let write = draw(&mut ring, true, 1, 16, 4);
        assert_ne!(draw(&mut ring, true, 1, 16, 4), write);
        assert!(v.bytes_in(write).2);
        let last = draw(&mut ring, false, 1, 16, 4);
        ring.begin(false);
        assert_ne!(draw(&mut ring, false, 1, 16, 4), last);
        // With range hashing the 18-dword reads no longer evict the first 17-dword read.
        let writes = if !v.options.opt2 { 10 } else if v.optimize() { 8 } else { 9 };
        assert_eq!(ring.used, writes);
        ring.report(&v);
        ring.report(&v);
        let writes = u64::from(writes);
        assert_eq!([&v.counts.transient, &v.counts.buffers, &v.counts.reused].map(|n| n.load(Relaxed)), [writes, writes, 11 - writes]);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn opt3_rechecks_backing_and_object_turns_and_retires_replaced_owners() {
        use crate::render::resources::tests::{buffer, plain};
        let Some(gpu) = Gpu::get() else { return };
        let run = |opt3| {
            let d = &gpu.device;
            let space = Arc::new(Space::new(d).unwrap());
            let textures = Arc::new(Textures::new(d).unwrap());
            let tables = Arc::new(Mapped::new(d, WORDS + 65536).unwrap());
            let options = Options { opt3, ..Options::new() };
            let v = Views::with(d, space.clone(), textures.clone(), tables, Files::new(d).unwrap(), options).unwrap();
            assert_eq!(v.kept.is_some(), opt3);
            let mut ring = DrawViews::new();
            let address = 0x2ff3_0000;
            space.hold(address, 2 * 65536).unwrap();
            let object = buffer(address, 2 * 65536);
            let name = Name::of(object);
            let mut draw = |first| {
                let mut desc = whole_buffer(64, false);
                desc[4] = first;
                let w = records::of_object(false, name, Some(&desc), records::NOWHERE).unwrap();
                // SAFETY: the stack record lives for the entire call.
                unsafe { v.draw_slot(&mut ring, w.as_ptr() as u64) }
            };
            let low = draw(1);
            assert_eq!(v.bytes_in(low), (space.va(address + 4), 68, false));
            assert_eq!(draw(1), low);
            // A different VA stored for the exact same key cannot hit.
            v.va_of[low as usize].store(0, Relaxed);
            let fresh = draw(1);
            assert_ne!(fresh, low);
            assert_eq!(v.va(fresh), space.va(address + 4));
            let across = draw(16383);
            assert_eq!(draw(16383), across);
            assert_eq!(crate::render::objects::tests::call!(object, 0x10), 0);
            let gone = draw(16383);
            assert_ne!(gone, across);
            assert_eq!(v.va(gone), 0);
            assert_eq!((ring.written, ring.reused), (3, 2));
            space.let_go(address, 2 * 65536);
            (0..FRAMES).for_each(|_| space.frame());
            let mut desc = whole_buffer(64, false);
            desc[4] = 1;
            let raw = decode::buffer(&desc, false, address).unwrap();
            assert_eq!(v.va(fresh), space.va(address) + u64::from(raw.shift));
            assert!(!space.backed(address, raw.own_bytes()));
            assert!(!v.same_buffer(fresh, &raw, raw.own_bytes()));

            // A file texture taken over by a copy uses the live registry too.
            let shape = [3, 0, 0, 0, 32, 0, 32, 1 | 1 << 16, 28, 1, 0, 0, 0, 0];
            let api = plain(shape, address);
            let t = textures.of(api, &shape).unwrap();
            let slot = 123;
            let turn = v.turn(slot, None);
            v.describe(slot, &Says::Shader { resource: Name::of(api), desc: None });
            assert_eq!(v.texture_in(slot), t.id);
            assert!(!v.unkept(slot) && !v.is_stale(slot));
            assert!(!v.there(slot, turn));
            let previous = v.turn(slot, None);
            assert_eq!(v.unkept(slot), opt3);
            assert!(v.shown(slot).is_none());
            v.null(slot, 4);
            assert_ne!(previous, v.turn(slot, None));
            v.arrived(slot, previous, &|| panic!("a buffer write must invalidate this callback"));
            assert_eq!(v.old.lock().unwrap().len(), 1);
            textures.let_go(api, address);
            assert_eq!(crate::render::objects::tests::call!(api, 0x10), 0);
            assert_eq!(gpu.complaints(), Vec::<String>::new());
            (low, fresh, across, gone, v.turns[slot as usize].load(Relaxed))
        };
        assert_eq!(run(true), run(false));
    }

    /// The heaps, the views every signature has, and buffer views of every kind, with the debug layer's agreement.
    #[test]
    fn the_heap_holds_views_the_card_accepts() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Arc::new(Space::new(&gpu.device).expect("space"));
        let textures = Arc::new(Textures::new(&gpu.device).expect("textures"));
        let tables = Arc::new(Mapped::new(&gpu.device, WORDS + 65536).expect("tables"));
        let began = Instant::now();
        let v = Views::new(&gpu.device, space.clone(), textures, tables.clone(), Files::new(&gpu.device).expect("the books")).expect("views");
        println!("the heaps stand after {:?}", began.elapsed());
        let address = (9u64 << 30) + 0x1_2340;
        space.hold(address, 65536).expect("held");
        for (slot, words, unordered) in [
            (3, [0, 1, 0x1688, 0, 3, 0, 10, 20, 0, 0], false),
            (4, [39, 1, 1, 0, 100, 0, 0, 0, 1, 0], true),
            (5, [10, 1, 0x1688, 0, 2, 0, 100, 0, 0, 0], false),
            (6, [42, 1, 2, 0, 100, 0, 0, 0, 0, 0], true),
            (7, whole_buffer(65536, false), false),
        ] {
            v.described_buffer(slot, &words, unordered, address, &NOTHING, false);
        }
        v.constants(8, address & !255, 300, &NOTHING, false);
        v.constants(9, address + 4, 300, &NOTHING, false);
        v.described_buffer(10, &[71, 1, 0, 0, 0, 0, 5, 0, 0, 0], false, address, &NOTHING, false);
        assert_eq!((v.word(3, true), v.word(3, false), v.word(5, true)), (3 | 3 << 28, 3, 5));
        assert_eq!((v.va(3), v.va(9), v.va(10)), (space.va(address) + 3 * 20, 0, 0));
        // Constants up high are named by an address the short form has room for, and can still be named by their slot.
        let short = space.short(address & !255, 300).expect("a short address");
        assert!(v.is_short(8) && !v.is_short(9) && !v.is_short(3));
        assert_eq!((v.word(8, false), v.word(8, true), v.slot_word(8, true), v.va(8)), (short_word(short), short_word(short), 8, space.va(address & !255)));
        // The words of a ready table that begins at record 3, as programs read them.
        for packed in [false, true] {
            let read = gpu.read_buffer(&tables.resource, Views::table(3, packed), 6 * 4);
            let words: Vec<u32> = read.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect();
            assert_eq!(words, (3..9).map(|n| v.word(n, packed)).collect::<Vec<_>>());
        }
        v.copy(Views::ring_slot(2, 7), 3, 5);
        // Exercise a single range, mixed ranges and a fully fragmented block.
        let dst = Views::ring_slot(3, 0);
        v.copy_many(dst, &[3, 4, 5]);
        v.copy_many(dst, &[7, 8, 3, 4, 5, NULL, NULL, 3]);
        v.copy_many(dst, &[NULL; 129]);
        v.copy_many(dst, &[NULL; BLOCK as usize]);
        // A ring slot reused with the same metadata, a different stride, a different shift and then a null.
        let ring = Views::ring_slot(2, 12);
        let metadata = |buffer: &Mapped| u32::from_le_bytes(gpu.read_buffer(&buffer.resource, u64::from(ring) * 4, 4).try_into().unwrap());
        for (shift, stride) in [(0, 0), (12, 20), (12, 20), (12, 4), (4, 4), (0, 0)] {
            v.says(ring, 0, 0, shift, stride);
            assert_eq!((v.shift(ring) * 4, metadata(&v.shifts), metadata(&v.strides)), (shift, shift, stride));
        }
        v.sampler(127, &as_desc::<D3D12_SAMPLER_DESC, 13>(&[0x55, 1, 2, 3, 0, 16, 1, 0, 0, 0, 0, 0, 0x4480_0000]));
        gpu.run(|l| {
            // SAFETY: heaps of ours on a list of ours.
            unsafe { l.SetDescriptorHeaps(&v.heaps()) };
        });
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
        println!("{}", v.line());
    }

    /// The engine keeps copies of a view's record for longer than what it is a view of, and the object's place has another one by then: a buffer in
    /// place of a depth texture's stencil took the card down, a buffer in place of a buffer would be shown as it.
    #[test]
    fn a_record_shows_nothing_of_what_came_after_its_object() {
        use crate::render::resources::tests::{another_at, buffer, plain};
        let Some(gpu) = Gpu::get() else { return };
        let space = Arc::new(Space::new(&gpu.device).expect("space"));
        let textures = Arc::new(Textures::new(&gpu.device).expect("textures"));
        let tables = Arc::new(Mapped::new(&gpu.device, WORDS + 65536).expect("tables"));
        let v = Views::new(&gpu.device, space.clone(), textures.clone(), tables, Files::new(&gpu.device).expect("the books")).expect("views");
        let memory = 9u64 << 30;
        space.hold(memory, 65536).expect("held");
        let depth = [3, 0, 0, 0, 64, 0, 64, 1 | 1 << 16, 20, 1, 0, 0, 2, 0];
        let (stencil, texels) = ([22, 4, 0x1688, 0, 0, 1, 0, 0, 0, 0], [41, 1, 0x1688, 0, 0, 0, 16, 0, 0, 0]);
        for (object, words) in [(plain(depth, 0x5000_0000), stencil), (buffer(memory, 4096), texels)] {
            let record = records::of_object(false, Name::of(object), Some(&words), 60).expect("room");
            let at = record.as_ptr() as u64;
            // Darner 1778afb (GPL-3.0-or-later). Neither a texture nor a typed SRV has raw bytes.
            assert_eq!(v.raw_bytes_of(&record), None);
            textures.of(object, &depth).expect("a texture").depth();
            // SAFETY: a record of the test's.
            unsafe { v.record(60, at) };
            let shown = (v.shown(60).is_some(), v.va(60));
            assert_eq!(shown, if words == stencil { (true, 0) } else { (false, space.va(memory)) });
            textures.let_go(object, 0x5000_0000);
            assert_eq!(crate::render::objects::tests::call!(object, 0x10), 0);
            // Gone, and then with a buffer in its place.
            for next in [false, true] {
                if next {
                    another_at(object, memory, 4096);
                    assert!(resources::what(object).is_some());
                }
                // SAFETY: as above.
                unsafe {
                    v.record(60, at);
                    assert_eq!((v.shown(60), v.va(60), v.raw_bytes(at), v.bytes_shown(at)), (None, 0, None, None));
                }
            }
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
        // SAFETY: a plain question.
        unsafe { gpu.device.GetDeviceRemovedReason() }.expect("the card is there");
    }

    /// The engine gives up all its pictures and makes others in one frame: the old ones go first, though places still show them and frames would
    /// have to pass, if the card is through with the lists that may use them.
    #[test]
    fn what_was_given_up_makes_room_for_what_is_made() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Arc::new(Space::new(&gpu.device).expect("space"));
        let textures = Arc::new(Textures::new(&gpu.device).expect("textures"));
        let tables = Arc::new(Mapped::new(&gpu.device, WORDS + 65536).expect("tables"));
        let v = Views::new(&gpu.device, space, textures.clone(), tables, Files::new(&gpu.device).expect("the books")).expect("views");
        // Whether the lists are through, and how many were to go each time that was asked.
        let asked = Arc::new(Mutex::new((false, Vec::new())));
        let (of, who) = (Arc::downgrade(&v), asked.clone());
        textures.on_want_of_room(Box::new(move |these| {
            let mut asked = who.lock().unwrap();
            asked.1.push(these.len());
            if !asked.0 {
                return Err([0, 1]);
            }
            of.upgrade().expect("the views").let_go_of(these);
            Ok(())
        }));
        let times = || asked.lock().unwrap().1.clone();
        // The engine makes an object for another one.
        let another = || v.made(0xf000, 0x5000_0000, true);
        let shape = [3, 0, 0, 0, 64, 0, 64, 1 | 1 << 16, 28, 1, 0, 0, 1, 0];
        let make = |object: usize| Arc::downgrade(&textures.of(object, &shape).expect("a texture"));
        let there = |all: &[&std::sync::Weak<Tex>]| all.iter().map(|t| t.strong_count() > 0).collect::<Vec<_>>();
        let (first, second, had, stays) = (make(0x7000), make(0x8000), make(0xa000), make(0x9000));
        // One is shown in two places, one in a place that showed the other before, and one goes on being used.
        for (slot, object) in [(101, 0x7000), (102, 0x7000), (103, 0x7000), (103, 0x8000), (104, 0x9000)] {
            v.own(slot, object, &shape, None, false);
        }
        textures.let_go(0x7000, 0);
        textures.let_go(0x8000, 0);
        // It is not much, so frames may pass.
        another();
        assert_eq!((times(), there(&[&first, &second])), (vec![], vec![true; 2]));
        // It is, but the card is not through: they stay, and in this frame nobody waits again.
        textures.enough.store(1, Relaxed);
        another();
        another();
        assert_eq!((times(), there(&[&first, &second])), (vec![2], vec![true; 2]));
        assert!(v.shown(101).is_some());
        // In the next one it is, and one more was given up, which somebody else has: the others are gone before anything is made, what showed them
        // shows nothing, and copies of views from before are none any more.
        textures.frame();
        let has = had.upgrade();
        textures.let_go(0xa000, 0);
        asked.lock().unwrap().0 = true;
        let went = v.went();
        another();
        assert_eq!((times(), there(&[&first, &second, &had, &stays])), (vec![2, 3], vec![false, false, true, true]));
        assert_eq!([101, 102, 103, 104].map(|slot| v.shown(slot).is_some()), [false, false, false, true]);
        assert_ne!(v.went(), went);
        // That one waits for its frames, whether it is had until then or not.
        assert_eq!(textures.waiting.load(Relaxed), 0);
        drop(has);
        another();
        assert_eq!((times().len(), there(&[&had]), textures.given_up() > 0), (2, vec![true], true));
        (0..=FRAMES).for_each(|_| textures.frame());
        assert_eq!((times().len(), textures.waiting.load(Relaxed), there(&[&had]), textures.given_up()), (2, 0, vec![false], 0));
        // By frames alone it goes as before.
        textures.enough.store(u64::MAX, Relaxed);
        textures.let_go(0x9000, 0);
        (0..=FRAMES).for_each(|_| textures.frame());
        assert_eq!((there(&[&stays]), textures.waiting.load(Relaxed)), (vec![true], 0));
        v.turn(104, None);
        (0..=FRAMES).for_each(|_| v.frame());
        assert_eq!(there(&[&stays]), [false]);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// Textures whose depth ones get what shaders write in their place when it comes to that, and views that hear of it.
    fn thrifty(gpu: &Gpu) -> (Arc<Textures>, Arc<Views>) {
        let space = Arc::new(Space::new(&gpu.device).expect("space"));
        let textures = Arc::new(Textures::thrifty(&gpu.device, true, true).expect("textures"));
        let tables = Arc::new(Mapped::new(&gpu.device, WORDS + 65536).expect("tables"));
        let v = Views::new(&gpu.device, space, textures.clone(), tables, Files::new(&gpu.device).expect("the books")).expect("views");
        let of = [(); 3].map(|()| Arc::downgrade(&v));
        let [births, twins, outlived] = of;
        textures.on_birth(Box::new(move |object| births.upgrade().unwrap().born(object)));
        textures.on_twins(Box::new(move |object| twins.upgrade().unwrap().twins_turned(object)));
        textures.on_outlived(Box::new(move |these| outlived.upgrade().unwrap().outlived(these)));
        (textures, v)
    }

    /// 16-bit depth with a stencil, which the title says shaders write.
    const DEEP: [u32; 14] = [3, 0, 0, 0, 64, 0, 64, 1 | 1 << 16, 118, 1, 0, 0, 6, 0];
    /// Its stencil, for writing.
    const STENCIL: [u32; 10] = [120, 4, 0, 0, 0, 0, 0, 0, 0, 0];
    /// More frames than twins are ever kept idle.
    const LONG: u64 = 1 << 16;

    /// The title has a view for writing of nearly every depth texture from the start. It shows nothing and costs nothing until shaders are to write
    /// the texture, then what they write in its place, nothing again when that went, and the next one after that.
    #[test]
    fn places_for_writing_depth_follow_what_shaders_write_in_its_place() {
        let Some(gpu) = Gpu::get() else { return };
        let (textures, v) = thrifty(&gpu);
        let object = 0x7000;
        let shows = |slots: [u32; 4]| slots.map(|s| v.stands_in[s as usize].load(Acquire) & !SEEN_KEPT);
        let raw = |r: &ID3D12Resource| r.as_raw() as usize;
        let sound = || assert!((50..55).all(|s| !v.is_stale(s)));
        // Before the texture is there, and after.
        v.own(50, object, &DEEP, None, true);
        v.own(51, object, &DEEP, Some(&STENCIL), true);
        v.own(52, object, &DEEP, None, false);
        assert_eq!(shows([50, 51, 52, 53]), [0; 4]);
        let t = textures.of(object, &DEEP).expect("a texture");
        v.own(53, object, &DEEP, None, true);
        let own = raw(&t.resource);
        assert_eq!((shows([50, 51, 52, 53]), t.twins().is_none(), textures.counts.twins.load(Relaxed)), ([0, 0, own, 0], true, 0));
        assert!([50, 51, 52, 53].iter().all(|&s| v.shown(s).is_some()), "they are its places all the same");
        sound();

        let (went, reads) = (v.went(), v.turns[52].load(Relaxed));
        assert!(textures.to_write(object, &t));
        let twins = t.twins().unwrap();
        let [depth, stencil] = [0, 1].map(|p| raw(twins.plane(p).unwrap()));
        assert_eq!(shows([50, 51, 52, 53]), [depth, stencil, own, depth]);
        assert!(v.went() != went && v.turns[52].load(Relaxed) == reads, "recorders forget their copies, and who reads it is left alone");
        // One written now shows it at once.
        v.own(54, object, &DEEP, Some(&STENCIL), true);
        assert_eq!(shows([54; 4]), [stencil; 4]);
        sound();

        // One of the places shows something else by now: that is not touched any more.
        let colour = [3, 0, 0, 0, 64, 0, 64, 1 | 1 << 16, 28, 1, 0, 0, 1, 0];
        let other = raw(&textures.of(0x8000, &colour).expect("another").resource);
        v.own(53, 0x8000, &colour, None, false);
        drop(twins);
        let went = v.went();
        textures.starve(LONG);
        assert!(t.twins().is_none() && v.went() != went);
        assert_eq!((shows([50, 51, 52, 53]), shows([54; 4])), ([0, 0, own, other], [0; 4]));
        sound();

        assert!(textures.to_write(object, &t));
        let twins = t.twins().unwrap();
        let [depth, stencil] = [0, 1].map(|p| raw(twins.plane(p).unwrap()));
        assert_eq!((shows([50, 51, 52, 53]), shows([54; 4])), ([depth, stencil, own, other], [stencil; 4]));
        sound();
        // The object goes: the places keep what they show, and nobody writes them anew.
        v.gone(object, 0, false);
        assert!(v.beside().is_empty());
        assert_eq!(shows([50, 51, 52, 53]), [depth, stencil, own, other]);
        sound();
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// A view for one draw says that the draw writes: what it writes is there before the view is, and the title's own places show it too.
    #[test]
    fn a_draws_own_view_for_writing_depth_brings_what_it_writes() {
        let Some(gpu) = Gpu::get() else { return };
        let (textures, v) = thrifty(&gpu);
        v.own(50, 0x7000, &DEEP, None, true);
        // (To read it is no reason.)
        let t = textures.of(0x7000, &DEEP).expect("a texture");
        v.own(RING, 0x7000, &DEEP, None, false);
        assert!(t.twins().is_none());
        v.own(RING + 1, 0x7000, &DEEP, None, true);
        let twins = t.twins().expect("made for the draw");
        assert_eq!(v.stands_in[50].load(Acquire), twins.plane(0).unwrap().as_raw() as usize);
        // Where the texture itself is not there yet, both come.
        v.own(RING + 2, 0x9000, &DEEP, Some(&STENCIL), true);
        assert!(textures.get(0x9000).expect("made for the draw").twins().is_some());
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// The object of a texture is used for one of another shape, and nobody said that the first one went: a place that shows the first one keeps it,
    /// and the second one is not sent away for it.
    #[test]
    fn a_place_of_the_texture_before_does_not_disturb_the_next() {
        let Some(gpu) = Gpu::get() else { return };
        let (textures, v) = thrifty(&gpu);
        let first = textures.of(0x7000, &DEEP).expect("a texture");
        v.own(50, 0x7000, &DEEP, None, true);
        assert!(textures.to_write(0x7000, &first));
        let shown = v.stands_in[50].load(Acquire);
        let mut other = DEEP;
        other[4] = 128;
        let next = textures.of(0x7000, &other).expect("another");
        v.own(51, 0x7000, &other, None, true);
        assert!(textures.to_write(0x7000, &next));
        assert!(Arc::ptr_eq(&next, &textures.get(0x7000).expect("it is there yet")));
        assert_eq!([50, 51].map(|s: usize| v.stands_in[s].load(Acquire)), [shown, next.viewed(true, 0).unwrap().as_raw() as usize]);
        assert!(!v.is_stale(50) && !v.is_stale(51));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// The title gave a texture up and left views of it in its places. When memory is short they are emptied, and it goes with the frames.
    #[test]
    fn places_let_go_of_what_was_given_up_long_ago() {
        let Some(gpu) = Gpu::get() else { return };
        let (textures, v) = thrifty(&gpu);
        for object in [0x7000, 0x8000] {
            textures.of(object, &DEEP).expect("a texture");
        }
        for (slot, object) in [(60, 0x7000), (61, 0x7000), (62, 0x8000)] {
            v.own(slot, object, &DEEP, None, false);
        }
        let [gone, stays] = [0x7000, 0x8000].map(|o| Arc::downgrade(&textures.get(o).unwrap()));
        let pass = || (0..=FRAMES).for_each(|_| {
            textures.frame();
            v.frame();
        });
        v.gone(0x7000, 0, false);
        pass();
        assert!(gone.strong_count() > 0 && textures.given_up() == 0, "no book has it, and it is there");
        textures.starve(LONG);
        assert_eq!([60, 61, 62].map(|s| v.shown(s).is_some()), [false, false, true]);
        assert!(gone.strong_count() > 0, "lists may still read it");
        pass();
        assert_eq!((gone.strong_count(), stays.strong_count() > 0), (0, true));
        assert!(textures.line().contains("0 given up are held yet with 0 MiB, 2 places emptied of such"), "{}", textures.line());
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// A view the driver makes once and one it makes twice are the same to the card, in every kind of slot and when written over; so are the
    /// slots nobody wrote, and runs copied to the very end of the ring. None of it takes the memory for copies of constants.
    #[test]
    fn a_view_made_once_is_the_one_made_twice() {
        const READS: &str = "ByteAddressBuffer raw : register(t0); Buffer<uint> typed : register(t1); Texture2D<float4> tex : register(t2);
            cbuffer c : register(b0) { uint4 c0; }; RWByteAddressBuffer uav : register(u1); RWByteAddressBuffer o : register(u0);
            [RootSignature(\"DescriptorTable(SRV(t0)), DescriptorTable(SRV(t1)), DescriptorTable(SRV(t2)), DescriptorTable(CBV(b0)), DescriptorTable(UAV(u1)), UAV(u0)\")]
            [numthreads(1, 1, 1)] void main() {
                uint a, b, w, h; raw.GetDimensions(a); typed.GetDimensions(b); tex.GetDimensions(w, h);
                o.Store4(0, uint4(raw.Load(4), a, typed[3], b)); o.Store4(16, c0); o.Store4(32, uint4(w, h, uav.Load(8), 0)); }";
        let (Some(gpu), Some(code)) = (Gpu::get(), crate::render::pipelines::tests::compiled("cs_6_6", READS)) else { return };
        // SAFETY: a program of ours with its own signature.
        let (signature, state): (ID3D12RootSignature, ID3D12PipelineState) = unsafe {
            let signature: ID3D12RootSignature = gpu.device.CreateRootSignature(0, &code).expect("a signature");
            let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::ManuallyDrop::new(Some(signature.clone())),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            let state = gpu.device.CreateComputePipelineState(&desc).expect("a pipeline");
            (signature, state)
        };
        let run = |opt2: bool| -> Vec<Vec<u32>> {
            let space = Arc::new(Space::new(&gpu.device).expect("space"));
            let textures = Arc::new(Textures::new(&gpu.device).expect("textures"));
            let tables = Arc::new(Mapped::new(&gpu.device, WORDS + 65536).expect("tables"));
            let files = Files::new(&gpu.device).expect("the books");
            let v = Views::with(&gpu.device, space.clone(), textures.clone(), tables, files, Options { opt2, ..Options::new() }).expect("views");
            let (address, out) = (9u64 << 30, 20u64 << 30);
            space.hold(address, 65536).expect("held");
            space.hold(out, 4096).expect("held");
            let all: Vec<u32> = (0..1024).map(|n| n * 7 + 1).collect();
            // SAFETY: our own numbers.
            unsafe { space.write(address, all.as_ptr().cast(), 4096) }.expect("written");
            let reads = |slots: [u32; 5]| -> Vec<u32> {
                // SAFETY: heaps, views and memory that live until the list has run.
                gpu.run(|l| unsafe {
                    l.SetDescriptorHeaps(&v.heaps());
                    l.SetComputeRootSignature(&signature);
                    l.SetPipelineState(&state);
                    (0..).zip(slots).for_each(|(n, slot)| l.SetComputeRootDescriptorTable(n, v.card(slot)));
                    l.SetComputeRootUnorderedAccessView(5, space.va(out));
                    l.Dispatch(1, 1, 1);
                });
                let (buffer, at) = space.place(out).expect("memory");
                gpu.read_buffer(buffer, at, 48).as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect()
            };
            let mut seen = Vec::new();
            // Views of nothing of the kinds that are none of a picture, beside pictures of nothing nobody wrote since the heaps were made.
            let (no_buffer, no_constants, no_write) = (20, 21, 22);
            v.null(no_buffer, decode::BUFFER);
            v.constants(no_constants, 0, 0, &NOTHING, false);
            // SAFETY: a view of nothing in our own heap.
            v.write(no_write, 0, |at| unsafe {
                let buffer = D3D12_BUFFER_UAV { NumElements: 1, Flags: D3D12_BUFFER_UAV_FLAG_RAW, ..Default::default() };
                let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_TYPELESS,
                    ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                    Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Buffer: buffer },
                };
                v.device.CreateUnorderedAccessView(None, None, Some(&desc), at);
            });
            for slot in [0, 1, 2, 3, 255, 256, 257, TITLE - 1, NULL, RING, (1 << 19) - 1, 1 << 19, (1 << 19) + 1, SLOTS - 2, SLOTS - 1] {
                let read = reads([no_buffer, no_buffer, slot, no_constants, no_write]);
                assert_eq!((read[0], &read[4..8], &read[8..11]), (0, &[0; 4][..], &[0; 3][..]), "slot {slot}");
                seen.push(read);
            }
            // Persistent slots and the last ones of the ring's last block, each written over with other kinds.
            let last = Views::ring_slot(v.blocks.count - 1, BLOCK - 5);
            assert!(last + 5 <= SLOTS);
            let shape = [3, 0, 0, 0, 64, 0, 32, 1 | 1 << 16, 28, 1, 0, 0, 1, 0];
            let texture = textures.of(0x7000, &shape).expect("a texture");
            let (words, _) = texture.view(None, false).expect("a view");
            let view = |first: u64, form, unordered, count| BufferView { unordered, form, address: address + first * 16, count, shift: 0, stride: 4 };
            for (round, first) in [(0, 30), (1, last), (2, 30), (3, last)] {
                (first..first + 5).for_each(|slot| v.null(slot, 4));
                let uint = Form::Typed { format: 42, texel: 4 };
                assert!(v.buffer(first, &view(round, Form::Raw, false, 64 + round as u32)));
                assert!(v.buffer(first + 1, &view(round + 2, uint, false, 100 + round as u32)));
                v.texture(first + 2, &texture.resource, Some(&words), false);
                v.constants(first + 3, address + 256 * (round + 1), 256, &NOTHING, false);
                assert!(v.buffer(first + 4, &view(round + 5, Form::Raw, true, 32)));
                let read = reads(std::array::from_fn(|n| first + n as u32));
                let word = |at: u64| all[at as usize];
                let (raw, typed) = (round * 4 + 1, (round + 2) * 4 + 3);
                let constants: Vec<u32> = (0..4).map(|n| word(64 * (round + 1) + n)).collect();
                assert_eq!(read[..4], [word(raw), 4 * (64 + round as u32), word(typed), 100 + round as u32]);
                assert_eq!((&read[4..8], &read[8..11]), (&constants[..], &[64, 32, word((round + 5) * 4 + 2)][..]));
                // The plain heap has the same: runs are copied from there, up to the heap's end.
                let end = Views::ring_slot(v.blocks.count - 2, BLOCK - 5);
                v.copy_many(end, &std::array::from_fn::<_, 5, _>(|n| first + n as u32));
                assert_eq!(reads(std::array::from_fn(|n| end + n as u32)), read);
                v.copy_many(end, &std::array::from_fn::<_, 5, _>(|n| first + 4 - n as u32));
                assert_eq!(reads(std::array::from_fn(|n| end + 4 - n as u32)), read);
                seen.push(read);
            }
            assert_eq!(v.copies.lock().unwrap().is_none(), lazy_copies(), "no constants were copied");
            assert_eq!(gpu.complaints(), Vec::<String>::new());
            seen
        };
        assert_eq!(run(true), run(false));
    }

    /// A recorder's blocks end where another begins, and after the last one comes the first.
    #[test]
    fn a_recorders_slots_never_leave_their_block() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Arc::new(Space::new(&gpu.device).expect("space"));
        let textures = Arc::new(Textures::new(&gpu.device).expect("textures"));
        let tables = Arc::new(Mapped::new(&gpu.device, WORDS + 65536).expect("tables"));
        let v = Views::new(&gpu.device, space, textures, tables, Files::new(&gpu.device).expect("the books")).expect("views");
        let mut ring = DrawViews::new();
        assert_eq!((ring.take(&v, BLOCK - 1), ring.take(&v, 1)), (RING, RING + BLOCK - 1));
        assert_eq!((ring.take(&v, BLOCK - 1), ring.take(&v, 2)), (RING + BLOCK, RING + 2 * BLOCK));
        let last = (3..v.blocks.count).map(|_| ring.take(&v, BLOCK)).last().expect("many blocks");
        assert_eq!((last, last + BLOCK <= SLOTS, v.blocks.over.load(Relaxed)), (Views::ring_slot(v.blocks.count - 1, 0), true, 0));
        assert_eq!((ring.take(&v, 1), v.blocks.over.load(Relaxed)), (RING, 1));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// Places that borrow are entered again and again without their lock while their lender becomes another view and the old one again: each
    /// shows what it holds a copy of in the end, by its slot and by its words.
    #[test]
    fn entries_made_again_keep_up_with_a_lender_that_changes() {
        let Some(gpu) = Gpu::get() else { return };
        for opt2 in [false, true] {
            let space = Arc::new(Space::new(&gpu.device).expect("space"));
            let textures = Arc::new(Textures::new(&gpu.device).expect("textures"));
            let tables = Arc::new(Mapped::new(&gpu.device, WORDS + 65536).expect("tables"));
            let files = Files::new(&gpu.device).expect("the books");
            let v = Views::with(&gpu.device, space.clone(), textures, tables.clone(), files, Options { opt2, ..Options::new() }).expect("views");
            let address = 9u64 << 30;
            space.hold(address, 65536).expect("held");
            // The lender is record 0; the others have copies of what it says first.
            let [first, other] = [0, 256].map(|at| records::constants(address + at, 256, 0));
            let mut memory = vec![first; 1025];
            let heap = memory.as_mut_ptr() as u64;
            // SAFETY: records in memory of this test's. Only the lender's is written, by one thread, and nobody else reads that one.
            unsafe {
                v.record(0, heap);
                std::thread::scope(|s| {
                    for t in 0..4u32 {
                        let v = &v;
                        s.spawn(move || (0..200).for_each(|_| (1 + t..1025).step_by(4).for_each(|place| v.entry(place, heap + 32 * u64::from(place)))));
                    }
                    for n in 0..200 {
                        (heap as *mut Words).write(if n % 2 == 0 { other } else { first });
                        v.record(0, heap);
                        // (Long enough for others to borrow from it again.)
                        (0..150).for_each(|_| v.places.frame());
                        std::thread::yield_now();
                    }
                });
                let right = |place: u32| {
                    let of = v.of(place);
                    let words = [false, true].map(|packed| v.word(of, packed));
                    let read = |packed| u32::from_le_bytes(gpu.read_buffer(&tables.resource, Views::table(place, packed), 4).try_into().unwrap());
                    assert_eq!(v.va(of), space.va(address), "place {place} names {of}");
                    assert_eq!(v.told[place as usize].load(Relaxed), u64::from(words[0]) | u64::from(words[1]) << 32);
                    if place % 128 == 1 {
                        assert_eq!([false, true].map(read), words);
                    }
                };
                (0..1025).for_each(right);
                // All borrow now, and another view takes the lender's place: every one of them gets its own.
                (1..1025).for_each(|place| v.entry(place, heap + 32 * u64::from(place)));
                assert!((1..1025).all(|place| v.of(place) == 0));
                let entries = v.counts.entries();
                v.entry(7, heap + 32 * 7);
                assert_eq!(v.counts.entries(), (entries.0 + 1, entries.1 + 1));
                (heap as *mut Words).write(other);
                v.record(0, heap);
                assert_eq!(v.va(0), space.va(address + 256));
                (1..1025).for_each(|place| assert_eq!(v.of(place), place));
                (1..1025).for_each(right);
            }
            assert_eq!(gpu.complaints(), Vec::<String>::new());
        }
    }

    /// The books of a game that has run for a while, wired as the renderer wires them.
    fn running(gpu: &Gpu, idle: bool) -> (Arc<Textures>, Arc<Views>) {
        let space = Arc::new(Space::new(&gpu.device).expect("space"));
        let textures = Arc::new(Textures::with_rest_targets(&gpu.device, idle).expect("textures"));
        let tables = Arc::new(Mapped::new(&gpu.device, WORDS + 65536).expect("tables"));
        let v = Views::new(&gpu.device, space, textures.clone(), tables, Files::new(&gpu.device).expect("the books")).expect("views");
        let of = Arc::downgrade(&v);
        textures.on_birth(Box::new(move |object| of.upgrade().expect("the views").born(object)));
        let of = Arc::downgrade(&v);
        textures.on_rest(Box::new(move |object| of.upgrade().expect("the views").rested(object)));
        (textures, v)
    }

    fn target(width: u32, height: u32) -> [u32; 14] {
        [3, 0, 0, 0, width, 0, height, 1 | 1 << 16, 28, 1, 0, 0, 1, 0]
    }

    /// Without `get`, which counts as a use.
    fn there(textures: &Textures, object: usize) -> Option<u32> {
        textures.all().iter().find(|(o, _)| *o == object).map(|(_, t)| t.id)
    }

    /// Targets whose pages others were written on give their memory back, as do those nobody ever wrote; whatever may still be read stays.
    #[test]
    fn targets_with_nothing_left_in_them_go_and_come_back() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Arc::new(Space::new(&gpu.device).expect("space"));
        let textures = Arc::new(Textures::with_rest_targets(&gpu.device, false).expect("textures").with_dead(true));
        let tables = Arc::new(Mapped::new(&gpu.device, WORDS + 65536).expect("tables"));
        let v = Views::new(&gpu.device, space, textures.clone(), tables, Files::new(&gpu.device).expect("the books")).expect("views");
        let of = Arc::downgrade(&v);
        textures.on_birth(Box::new(move |object| of.upgrade().expect("the views").born(object)));
        let of = Arc::downgrade(&v);
        textures.on_rest(Box::new(move |object| of.upgrade().expect("the views").rested(object)));
        let shape = target(1024, 1024);
        // Two that lie over the first together, one that lies over half of the fourth, one nobody writes.
        let pages: [&[u64]; 5] = [&[10, 11, 12], &[10, 11], &[12, 13, 20], &[20, 21], &[30]];
        let objects = [0, 1, 2, 3, 4].map(|n| 0x2000 + n * 0x1000usize);
        let ids = [0, 1, 2, 3, 4].map(|n: usize| {
            textures.lay_on_pages(objects[n], pages[n]);
            v.own(200 + n as u32, objects[n], &shape, None, false);
            textures.of(objects[n], &shape).expect("a target").id
        });
        let wrote = |these: &[usize]| {
            these.iter().for_each(|&n| textures.get(objects[n]).expect("there").watch.writes());
            textures.frame();
        };
        wrote(&[0, 3]);
        wrote(&[1, 2]);
        let all = || objects.map(|object| there(&textures, object));
        let whole = ids.map(Some);
        textures.advance_play_frame(119);
        assert_eq!((textures.dead_go_now().0, all()), (0, whole), "too soon");
        textures.advance_play_frame(1);
        let (count, bytes) = textures.dead_go_now();
        assert!(count == 1 && bytes >= 4 << 20);
        assert_eq!(all(), [whole[0], whole[1], whole[2], whole[3], None], "nobody ever wrote it");
        textures.advance_play_frame(180);
        assert_eq!((textures.dead_go_now().0, all()), (1, [None, whole[1], whole[2], whole[3], None]), "half of the fourth is left");
        assert_eq!((v.shown(200), v.shown(201), v.shown(204)), (None, Some(format!("tex{}", ids[1])), None));
        // The engine uses it again: the place shows the new one, and it waits four times as long for the next time.
        let next = textures.of(objects[0], &shape).expect("made anew");
        assert_eq!((v.shown(200), textures.counts.dead[2].load(Relaxed)), (Some(format!("tex{}", next.id)), 1));
        next.watch.writes();
        let next = next.id;
        textures.frame();
        wrote(&[1, 2]);
        textures.advance_play_frame(1190);
        assert_eq!(textures.dead_go_now().0, 0);
        textures.advance_play_frame(10);
        assert_eq!((textures.dead_go_now().0, there(&textures, objects[0])), (1, None), "tex{next}");
        assert!(textures.line().contains("with nothing left in them"));
        // Without a word of anybody's none of it happens.
        let plain = Textures::with_rest_targets(&gpu.device, false).expect("textures").with_dead(false);
        plain.of(objects[4], &shape).expect("a target");
        plain.advance_play_frame(100_000);
        assert_eq!(plain.dead_go_now(), (0, 0));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// The map's targets are used while it is open and never after: their memory goes, and comes back when the engine uses them again.
    #[test]
    fn a_large_target_nobody_uses_goes_and_comes_back() {
        let Some(gpu) = Gpu::get() else { return };
        let (textures, v) = running(&gpu, true);
        let frames = |n: u32| (0..n).for_each(|_| (textures.frame(), v.frame()).0);
        frames(700);
        let (large, small) = (target(3840, 2160), target(64, 64));
        // Two places are written before anything is done with it, one after; a fourth is written over with something else.
        v.own(101, 0x7000, &large, None, false);
        v.own(102, 0x7000, &large, None, false);
        let first = textures.of(0x7000, &large).expect("a texture");
        v.own(103, 0x7000, &large, None, false);
        v.own(104, 0x7000, &large, None, false);
        textures.of(0x8000, &small).expect("another");
        v.own(104, 0x8000, &small, None, false);
        let (old, id) = (Arc::downgrade(&first), first.id);
        drop(first);
        frames(200);
        assert_eq!(there(&textures, 0x7000), Some(id), "not idle for long enough yet");
        for round in [1, 2] {
            frames(if round == 1 { 100 } else { 300 } + 30 + FRAMES as u32 + 1);
            assert_eq!(there(&textures, 0x7000), None, "{round}");
            assert_eq!(old.strong_count(), 0, "{round}: its memory is not freed");
            assert_eq!([101, 102, 103].map(|s| v.shown(s)), [None, None, None], "{round}");
            let other = v.shown(104);
            assert!(other.is_some());
            let next = textures.of(0x7000, &large).expect("made anew").id;
            assert_ne!(next, id);
            assert_eq!([101, 102, 103].map(|s| v.shown(s)), [0; 3].map(|_| Some(format!("tex{next}"))), "{round}");
            assert_eq!(v.shown(104), other, "what was written over is left alone");
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// What is used, what is small, what was made while the game started and what a window has shown stays; all of it does when that is off.
    #[test]
    fn what_is_used_small_old_or_shown_stays() {
        let Some(gpu) = Gpu::get() else { return };
        let (textures, v) = running(&gpu, true);
        let (large, small) = (target(3840, 2160), target(1920, 1080));
        let at_start = textures.of(0x1000, &large).expect("a texture").id;
        (0..700).for_each(|_| textures.frame());
        let little = textures.of(0x2000, &small).expect("a texture").id;
        let used = textures.of(0x3000, &large).expect("a texture").id;
        let shown = textures.of(0x4000, &large).expect("a texture");
        shown.presented.store(true, Relaxed);
        let read = textures.of(0x5000, &large).expect("a texture").id;
        v.own(101, 0x2000, &small, None, false);
        for _ in 0..500 {
            textures.frame();
            v.frame();
            textures.of(0x3000, &large);
            textures.get(0x5000);
        }
        assert_eq!([0x1000, 0x2000, 0x3000, 0x4000, 0x5000].map(|o| there(&textures, o)), [at_start, little, used, shown.id, read].map(Some));
        assert_eq!(v.shown(101), Some(format!("tex{little}")));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn with_that_off_an_idle_large_target_stays() {
        let Some(gpu) = Gpu::get() else { return };
        let (textures, _v) = running(&gpu, false);
        (0..700).for_each(|_| textures.frame());
        let id = textures.of(0x7000, &target(3840, 2160)).expect("a texture").id;
        (0..500).for_each(|_| textures.frame());
        assert_eq!(there(&textures, 0x7000), Some(id));
    }

    /// What is said to be a format for buffers is one, and what is none is refused before the card hears of it.
    #[test]
    fn a_buffer_is_shown_in_the_formats_there_are_for_it() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Arc::new(Space::new(&gpu.device).expect("space"));
        let textures = Arc::new(Textures::new(&gpu.device).expect("textures"));
        let tables = Arc::new(Mapped::new(&gpu.device, WORDS + 65536).expect("tables"));
        let v = Views::new(&gpu.device, space.clone(), textures, tables, Files::new(&gpu.device).expect("the books")).expect("views");
        let address = (9u64 << 30) + 0x1_0000;
        space.hold(address, 65536).expect("held");
        let shown = |format: u32, unordered: bool| {
            let mut words = [0; 10];
            (words[0], words[1], words[if unordered { 4 } else { 6 }]) = (format, 1, 16);
            v.described_buffer(70, &words, unordered, address, &NOTHING, false);
            v.va(70) != 0
        };
        // Plain numbers and decimals, as the game's programs read and write them; a depth, a stencil, a compressed one.
        for format in [2, 6, 10, 16, 24, 26, 28, 34, 36, 41, 42, 54, 56, 57, 61, 62] {
            assert!(shown(format, false) && (format == 6 || shown(format, true)), "{format}");
        }
        for format in [19, 20, 21, 22, 40, 44, 45, 46, 47, 55, 71] {
            assert!(!shown(format, false) && !shown(format, true), "{format}");
        }
        (0..128).for_each(|format| _ = (shown(format, false), shown(format, true)));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
        // SAFETY: a plain question.
        unsafe { gpu.device.GetDeviceRemovedReason() }.expect("the card is there");
    }

    /// A slot whose texture the engine streams shows what there is of it, then what comes, and nothing when the engine has given it up. The card
    /// reads the texels through the slot.
    #[test]
    fn a_slot_shows_what_its_handle_has() {
        use crate::render::files_tiles::{self as tiles, tests as painted};
        use crate::render::files::Landing;
        use crate::render::handles::{Kind, Range};
        const READS: &str = "Texture2D<float4> of : register(t0); RWByteAddressBuffer o : register(u0);
            [RootSignature(\"DescriptorTable(SRV(t0)), UAV(u0)\")] [numthreads(4, 1, 1)] void main(uint i : SV_DispatchThreadID) {
                uint4 c = uint4(of.Load(int3(i, 3, 0)) * 255.0 + 0.5); o.Store(4 * i, c.x | c.y << 8 | c.z << 16 | c.w << 24); }";
        let (Some(gpu), Some(code)) = (Gpu::get(), crate::render::pipelines::tests::compiled("cs_6_6", READS)) else { return };
        let space = Arc::new(Space::new(&gpu.device).expect("space"));
        let textures = Arc::new(Textures::new(&gpu.device).expect("textures"));
        let tables = Arc::new(Mapped::new(&gpu.device, WORDS + 65536).expect("tables"));
        let files = Files::new(&gpu.device).expect("the books");
        let v = Views::new(&gpu.device, space.clone(), textures, tables, files.clone()).expect("views");
        let port = files.clone();
        let key = painted::described(3, 256, 256, 1, 9, 28);
        let layout = tiles::layout(&key).expect("a layout");
        let (tiled, pieces) = painted::painted(&layout, 3);
        let brought = |first: u32| {
            let size = layout.bytes_from(first);
            let of = Range { kind: Kind::Whole, desc: key, first, cpu_read: false, shifted: false, content: None };
            let handle = port.hand_out(&of);
            let at = port.read_into(handle, 0, size) as usize;
            // SAFETY: memory of the read.
            unsafe { std::ptr::copy_nonoverlapping(tiled.as_ptr(), at as *mut u8, size as usize) };
            let Landing::Texture(memory, 0) = port.landing(at, size as usize) else { panic!("no place") };
            port.bytes_landed(&memory, 0, size as usize, true);
            port.issued(handle);
            handle
        };
        let record = |handle: u64, first: u32| {
            let mut desc = [0; 16];
            (desc[0], desc[1], desc[2], desc[4], desc[5]) = (28, 4, 0x1688, first, u32::MAX);
            (desc[10], desc[11]) = (handle as u32, (handle >> 32) as u32);
            Says::Placed { unordered: false, resource: key, desc }
        };
        let out = 20u64 << 30;
        space.hold(out, 4096).expect("held");
        let signature: ID3D12RootSignature = unsafe { gpu.device.CreateRootSignature(0, &code) }.expect("a signature");
        let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::ManuallyDrop::new(Some(signature.clone())),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
            ..Default::default()
        };
        // SAFETY: a program of ours with its own signature.
        let state: ID3D12PipelineState = unsafe { gpu.device.CreateComputePipelineState(&desc) }.expect("a pipeline");
        // The fourth row of the first level a slot shows.
        let reads = |slot: u32| -> Vec<u8> {
            // SAFETY: heaps, views and memory that live until the list has run.
            gpu.run(|l| unsafe {
                l.SetDescriptorHeaps(&v.heaps());
                l.SetComputeRootSignature(&signature);
                l.SetPipelineState(&state);
                l.SetComputeRootDescriptorTable(0, v.card(slot));
                l.SetComputeRootUnorderedAccessView(1, space.va(out));
                l.Dispatch(1, 1, 1);
            });
            let (buffer, at) = space.place(out).expect("memory");
            gpu.read_buffer(buffer, at, 16)
        };
        let row = |level: u32| pieces[&(level, 0)][3 * 4 * (256 >> level) as usize..][..16].to_vec();
        let counts = || [&v.counts.brought, &v.counts.without].map(|c| c.load(Relaxed));

        // On its way: whoever needs it waits.
        let coarse = brought(3);
        v.describe(50, &record(coarse, 3));
        assert!(v.is_coming(50));
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(5));
                files.settle();
            });
            v.bring(50);
        });
        assert_eq!((v.is_coming(50), counts(), reads(50)), (false, [1, 0], row(3)));
        // A finer one is on its way: until it is there the slot shows what it did.
        let fine = brought(0);
        v.describe(50, &record(fine, 0));
        assert_eq!((v.is_coming(50), reads(50)), (true, row(3)));
        files.settle();
        assert_eq!((v.is_coming(50), reads(50)), (false, row(0)));
        // It is there: seen at once, by a draw's own view as well, from the level each asks for.
        v.describe(51, &record(fine, 2));
        v.describe(Views::ring_slot(0, 0), &record(fine, 1));
        assert_eq!((v.is_coming(51), reads(51), reads(Views::ring_slot(0, 0))), (false, row(2), row(1)));
        // One that is not there, nor on its way, and one without memory.
        port.release(coarse);
        v.describe(52, &record(coarse, 3));
        v.describe(53, &record(0, 0));
        assert_eq!((v.is_coming(52), v.is_coming(53), reads(52), reads(53)), (false, false, vec![0; 16], vec![0; 16]));
        // Given up: the frames that may still read it have it.
        port.release(fine);
        (0..FRAMES - 1).for_each(|_| v.frame());
        assert_eq!(reads(50), row(0));
        v.frame();
        assert_eq!((v.shown(50), reads(50), counts()), (None, vec![0; 16], [1, 0]));
        // One the title writes itself, and faster than it is brought: whoever needs it waits for what was written before he came, and no longer.
        let at = tiled.as_ptr() as u64;
        v.describe(54, &record(at, 0));
        assert!(v.is_coming(54));
        files.settle();
        assert_eq!((v.is_coming(54), reads(54)), (false, row(0)));
        files.memory_written(at);
        assert!(v.is_coming(54));
        std::thread::scope(|s| {
            let waits = s.spawn(|| v.bring(54));
            std::thread::sleep(Duration::from_millis(2));
            for _ in 0..2 {
                // A write announced before the read starts is included in that read.
                files.memory_written(at);
                files.once();
                assert!(!v.is_coming(54));
                // Only a later write leaves another upload pending.
                files.memory_written(at);
            }
            waits.join().expect("he goes on");
        });
        assert_eq!((v.is_coming(54), counts()), (true, [2, 0]));
        files.settle();
        assert_eq!((v.is_coming(54), reads(54)), (false, row(0)));
        // One written again and again is waited for a short time only, and the slot shows the one before.
        let often = || v.waits[54].load(Acquire) & OFTEN != 0;
        assert!(!often());
        for _ in 0..COUNTED {
            files.memory_written(at);
            files.settle();
        }
        assert!(often());
        files.memory_written(at);
        let began = Instant::now();
        v.bring(54);
        assert!((BRING_AGAIN..BRING).contains(&began.elapsed()), "{:?}", began.elapsed());
        assert_eq!((v.is_coming(54), counts(), reads(54)), (false, [2, 1], row(0)));
        files.settle();
        // Another texture in its place: from the beginning.
        v.describe(54, &record(at, 1));
        files.settle();
        assert_eq!((often(), reads(54)), (false, row(1)));
        // It becomes ours while the engine writes another view into a slot that shows it: the engine's stays.
        let other = brought(2);
        files.settle();
        v.describe(55, &record(at, 0));
        let ours = std::thread::scope(|s| {
            let making = v.places.making(55);
            let ours = s.spawn(|| v.became_ours(0, at));
            std::thread::sleep(Duration::from_millis(50));
            v.describe(55, &record(other, 2));
            drop(making);
            ours.join().expect("he goes on")
        });
        assert_eq!((ours, reads(55)), (1, row(2)), "the other slot that showed it, and not this one");

        // A direct desktop SRV call has no engine callback. The same record must
        // still point at an actual BC1 texture on the GPU after the COPY finishes.
        let shape = [3, 0, 0, 0, 256, 0, 256, 1 | (1 << 16), 72, 1, 0, 0, 0, 0];
        let layout = tiles::layout(&shape).unwrap();
        let mut pixels = vec![0u8; layout.bytes_from(0) as usize];
        let red = [0x00, 0xf8, 0, 0, 0, 0, 0, 0].repeat(64 * 64);
        layout.tile(&mut pixels, 0, 0, &red, 512, red.len()).unwrap();
        let texture = resources::tests::plain(shape, pixels.as_ptr() as u64);
        let mut records = vec![0u64; 4 * 64];
        let heap = records.as_mut_ptr() as u64;
        let writer = Writer::new(v.clone(), (&raw const heap) as usize);
        let slot = 56;
        let dst = heap + 32 * u64::from(slot);
        let srv = [72, 4, 0x1688, 0, 0, 1, 0, 0, 0, 0];
        writer.of_object(dst, false, texture, Some(&srv));
        files.settle();
        assert_eq!(reads(slot), vec![0; 16], "ordinary writes wait for the engine callback");
        resources::publish(texture);
        writer.of_object(dst, false, texture, Some(&srv));
        files.settle();
        assert_eq!(reads(slot), [255, 0, 0, 255].repeat(4), "the shader sees the replacement SRV");
        assert_eq!(crate::render::objects::tests::call!(texture, 0x10), 0);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// A place whose record named a structure borrows another's view: builds and frees of that structure leave it alone.
    #[test]
    fn a_borrowing_place_is_no_longer_a_structures() {
        let Some(gpu) = Gpu::get() else { return };
        if !scenes::on() {
            return;
        }
        let v = lighting_views(&gpu);
        if !v.options.borrow || !v.options.tables {
            return;
        }
        let (place, lender, at) = (100, 200, 0x1000_0000u64);
        let desc = [0, 11, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, 0, at as u32, (at >> 32) as u32, 0, 0, 0, 0];
        let mut own = records::of_object(false, Name::of(0), Some(&desc), place).unwrap();
        let lent = records::constants(0, 48, lender);
        // SAFETY: both records are there for the calls.
        unsafe {
            v.record(place, own.as_ptr() as u64);
            assert_eq!(v.scenes.of(place), Some((at, false)));
            v.record(lender, lent.as_ptr() as u64);
            own = lent;
            v.entry(place, own.as_ptr() as u64);
        }
        assert_eq!((v.of(place), v.scenes.of(place)), (lender, None));
        v.structure_changed(Change::Built(at));
        assert_eq!(v.scenes.shown.load(Relaxed), 0);
        // Even one that is still on the books is passed over while it borrows.
        v.scenes.forget(place);
        v.structure_changed(Change::Replaced(at));
        assert!(!v.scenes.names(place, at));
        v.structure_changed(Change::Built(at));
        assert_eq!((v.scenes.shown.load(Relaxed), v.of(place)), (0, lender));
        v.short_of[place as usize].store(7, Relaxed);
        v.structure_changed(Change::Left(at));
        v.structures_over(FRAMES);
        assert_eq!(v.short_of[place as usize].load(Relaxed), 7, "nothing was written into the borrower's slot");
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// Corners' positions begin on any four bytes of the game's buffers. A program reads two of them through each view.
    #[test]
    fn three_floats_are_read_wherever_they_begin() {
        const READS: &str = "Buffer<float3> of : register(t0); RWByteAddressBuffer o : register(u0);
            [RootSignature(\"DescriptorTable(SRV(t0)), UAV(u0)\")] [numthreads(1, 1, 1)] void main() { o.Store3(0, asuint(of[0])); o.Store3(12, asuint(of[1])); }";
        let (Some(gpu), Some(code)) = (Gpu::get(), crate::render::pipelines::tests::compiled("cs_6_6", READS)) else { return };
        let space = Arc::new(Space::new(&gpu.device).expect("space"));
        let textures = Arc::new(Textures::new(&gpu.device).expect("textures"));
        let tables = Arc::new(Mapped::new(&gpu.device, WORDS + 65536).expect("tables"));
        let v = Views::new(&gpu.device, space.clone(), textures, tables, Files::new(&gpu.device).expect("the books")).expect("views");
        let out = (20u64 << 30) + 0x4000;
        space.hold(out, 4096).expect("held");
        let base = (160u64 << 30) + 0x55_0010;
        space.hold(base, 4096).expect("held");
        let all: Vec<f32> = (0..64).map(|n| n as f32 + 0.5).collect();
        // SAFETY: our own numbers.
        unsafe { space.write(base, all.as_ptr().cast(), 256) }.expect("written");
        let begins = [0u32, 1, 2, 3, 7, 20];
        for (slot, first) in (30..).zip(begins) {
            let view = BufferView { unordered: false, form: Form::Typed { format: 6, texel: 12 }, address: base + 4 * u64::from(first), count: 2, shift: 0, stride: 12 };
            assert!(v.buffer(slot, &view), "a view of floats from number {first} on");
        }
        // SAFETY: a program of ours with its own signature; heaps, views and memory that live until the list has run.
        unsafe {
            let signature: ID3D12RootSignature = gpu.device.CreateRootSignature(0, &code).expect("a signature");
            let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::ManuallyDrop::new(Some(signature.clone())),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            let state: ID3D12PipelineState = gpu.device.CreateComputePipelineState(&desc).expect("a pipeline");
            gpu.run(|l| {
                l.SetDescriptorHeaps(&v.heaps());
                l.SetComputeRootSignature(&signature);
                l.SetPipelineState(&state);
                for (n, slot) in (0..begins.len() as u32).map(|n| (n, 30 + n)) {
                    l.SetComputeRootDescriptorTable(0, v.card(slot));
                    l.SetComputeRootUnorderedAccessView(1, space.va(out) + 32 * u64::from(n));
                    l.Dispatch(1, 1, 1);
                }
            });
        }
        let (buffer, at) = space.place(out).expect("memory");
        for (n, first) in begins.into_iter().enumerate() {
            let read: Vec<f32> = gpu.read_buffer(buffer, at + 32 * n as u64, 24).as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
            assert_eq!(read, all[first as usize..][..6], "from number {first} on");
        }
        assert_eq!((v.counts.between.load(Relaxed), gpu.complaints()), (0, Vec::new()));
    }

    /// The engine writes a buffer's views before it says that it made it. When it takes its time they show the title's memory until then.
    #[test]
    fn a_view_follows_its_buffer_to_the_cards_memory() {
        use windows::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
        let Some(gpu) = Gpu::get() else { return };
        pieces::open_with(&gpu.device).expect("a device that opens memory");
        let piece = pieces::new(16 << 20, 0).expect("a piece") as u64;
        let space = Arc::new(Space::new(&gpu.device).expect("space"));
        let textures = Arc::new(Textures::new(&gpu.device).expect("textures"));
        let tables = Arc::new(Mapped::new(&gpu.device, WORDS + 65536).expect("tables"));
        let v = Views::new(&gpu.device, space.clone(), textures, tables.clone(), Files::new(&gpu.device).expect("the books")).expect("views");
        let memory = vec![0u64; 4 * TITLE as usize];
        let heap = memory.as_ptr() as u64;
        let device = Writer::new(v.clone(), (&raw const heap) as usize);
        let at = |slot: u32| heap + 32 * u64::from(slot);
        let write = |slot: u32, address: u64| {
            let mut desc = [0u32; 16];
            (desc[0], desc[1], desc[2], desc[4], desc[6], desc[8]) = (39, 1, 0x1688, 0, 16, 1);
            (desc[10], desc[11]) = (address as u32, (address >> 32) as u32);
            device.placed(at(slot), false, &[1; 14], &desc);
            // SAFETY: a record in memory of this test's.
            unsafe { v.record(slot, at(slot)) };
        };
        let words = |slot: u32| gpu.read_buffer(&tables.resource, Views::table(slot, true), 4);
        // Two buffers in different 64 KiB, and somebody has a copy of the first one's record.
        let (a, b) = (piece + 5 * 65536 + 256, piece + 9 * 65536 + 4);
        write(100, a);
        write(101, b);
        // SAFETY: as above.
        unsafe {
            std::ptr::copy_nonoverlapping(at(100) as *const Words, at(5000) as *mut Words, 1);
            v.entry(5000, at(5000));
        }
        assert_eq!(v.of(5000), 100);
        std::thread::sleep(2 * ANNOUNCED);
        v.settle();
        let shown = [a, b].map(|a| space.va(a));
        assert_eq!((space.may_go(a), space.may_go(b), [100, 101].map(|s| v.va(s))), (true, true, shown));
        // The first is announced: its view shows the card's memory now. Nothing happens to the other's, which has another view by then.
        assert_eq!(space.hold(a, 1024), Ok(true));
        v.moved(a, 1024);
        assert_eq!((v.va(100), v.va(100) != shown[0], v.of(5000)), (space.va(a), true, 100));
        assert!(words(5000) == words(100));
        // (Not either where the title's memory was shown before, to somebody who had an address alone. The view is written, and then comes the buffer.)
        let c = piece + 20 * 65536;
        assert_eq!(space.show(c + 512, 8, Wants::Always("a test")), Ok(true));
        write(102, c);
        let before = space.va(c);
        assert_eq!((v.va(102), space.hold(c, 4096)), (before, Ok(true)));
        v.moved(c, 4096);
        assert!(v.va(102) != before && v.va(102) == space.va(c));
        write(101, a + 16);
        assert_eq!(space.hold(b, 1024), Ok(true));
        v.moved(b, 1024);
        v.moved(a, 1024);
        assert_eq!((v.va(101), v.counts.moved.load(Relaxed), v.loose.lock().unwrap().len()), (space.va(a + 16), 2, 0));
        // Streamed memory is never shown for such a view. It names the buffer's place on the card from the beginning, however late that is announced.
        // SAFETY: a plain reservation of this test's.
        let streamed = unsafe { VirtualAlloc(None, 1 << 20, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as u64 + 3 * 65536;
        write(103, streamed);
        std::thread::sleep(2 * ANNOUNCED);
        v.settle();
        assert_eq!((space.is_shown(streamed), space.opened_by_address(), space.hold(streamed, 1024)), (false, 0, Ok(false)));
        assert_eq!(v.va(103), space.va(streamed));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// The engine's persistent heap as its device and its tables' writers leave it: a copy of a record needs no view, unless its original
    /// is another by now.
    #[test]
    fn a_ready_tables_place_names_the_view_it_has_a_copy_of() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Arc::new(Space::new(&gpu.device).expect("space"));
        let textures = Arc::new(Textures::new(&gpu.device).expect("textures"));
        let tables = Arc::new(Mapped::new(&gpu.device, WORDS + 65536).expect("tables"));
        let v = Views::new(&gpu.device, space.clone(), textures, tables.clone(), Files::new(&gpu.device).expect("the books")).expect("views");
        let memory = vec![0u64; 4 * TITLE as usize];
        let heap = memory.as_ptr() as u64;
        let device = Writer::new(v.clone(), (&raw const heap) as usize);
        let at = |slot: u32| heap + 32 * u64::from(slot);
        let address = 9u64 << 30;
        space.hold(address, 65536).expect("held");
        let buffer = |slot: u32, first: u32| {
            let mut desc = [0u32; 16];
            (desc[0], desc[1], desc[2], desc[4], desc[6], desc[8]) = (39, 1, 0x1688, first, 16, 1);
            (desc[10], desc[11]) = (address as u32, (address >> 32) as u32);
            device.placed(at(slot), false, &[1; 14], &desc);
        };
        let words = |slot: u32| {
            let read = |packed| gpu.read_buffer(&tables.resource, Views::table(slot, packed), 4);
            [false, true].map(|packed| u32::from_le_bytes(read(packed).try_into().unwrap()))
        };
        // SAFETY: records in memory of this test's.
        unsafe {
            buffer(100, 5);
            v.record(100, at(100));
            let copy = |from: u32, to: u32| std::ptr::copy_nonoverlapping(at(from) as *const Words, at(to) as *mut Words, 1);
            copy(100, 5000);
            let raw = get::<Words>(at(100) as usize);
            assert_eq!(v.raw_bytes_of(&raw), Some((address + 20, 64)));
            assert_eq!(v.raw_bytes_of(&raw), v.raw_bytes(at(100)));
            for n in 1..3 {
                v.entry(5000, at(5000));
                assert_eq!((v.of(5000), v.of(100), v.counts.entries()), (100, 100, (n, n)));
                assert_eq!(v.ready_view(5000, true), (v.card(100).ptr, 1));
                assert_eq!(v.ready_view(5000, false), (v.card(100).ptr, 0));
                assert_eq!((words(5000), words(100)), ([100, 100 | 1 << 28], [100, 100 | 1 << 28]));
            }
            assert_eq!(v.counts.all(&v.counts.buffers, |w| &w.buffers), 1, "one view for all of them");
            // The original is another view now: the copy goes on showing what it showed, in its own slot, and nobody has to say so.
            buffer(100, 6);
            v.record(100, at(100));
            assert_eq!((v.of(5000), v.va(5000), v.va(100)), (5000, space.va(address + 20), space.va(address + 24)));
            assert_eq!((words(5000), words(100)), ([5000, 5000 | 1 << 28], [100, 100 | 2 << 28]));
            assert_eq!(v.counts.given.load(Relaxed), 1);
            assert_eq!(v.ready_view(5000, true), (v.card(5000).ptr, 1));
            // Copied again, by the device this time, it is the new one: of its own for a while, then the original's.
            device.copied(at(5000), at(100), 1);
            assert_eq!((v.of(5000), v.va(5000)), (5000, space.va(address + 24)));
            (0..200).for_each(|_| v.frame());
            v.entry(5000, at(5000));
            assert_eq!((v.of(5000), words(5000)), (100, [100, 100 | 2 << 28]));
            // A place the engine writes one view after the other into, to copy each away, and tells nobody of.
            for (n, to) in (7..).zip(5010..5014) {
                buffer(101, n);
                copy(101, to);
                v.entry(to, at(to));
            }
            assert_eq!((5010..5014).map(|to| (v.of(to), v.va(to))).collect::<Vec<_>>(), (0..4).map(|n| (5010 + n, space.va(address + 28 + 4 * u64::from(n)))).collect::<Vec<_>>());
            assert_eq!(v.va(101), 0, "it was never spoken of");
            // What the engine makes right in the table.
            device.constants(at(5001), address + 256, 256);
            v.entry(5001, at(5001));
            let short = short_word(space.short(address + 256, 256).expect("a short address"));
            assert_eq!((v.of(5001), v.va(5001), words(5001)), (5001, space.va(address + 256), [short; 2]));
            // A place that held a copy, written as a view of its own.
            buffer(5000, 8);
            v.record(5000, at(5000));
            assert_eq!((v.of(5000), words(5000)), (5000, [5000; 2]));
            // An original that is given back, once no list reads it: it keeps nothing alive, and the copy shows what it did.
            let shape = [3, 0, 0, 0, 64, 0, 64, 1 | 1 << 16, 28, 1, 0, 0, 1, 0];
            let object = 0x7000usize;
            let texture = v.textures.of(object, &shape).expect("a texture");
            let holders = || Arc::strong_count(&texture);
            let before = holders();
            buffer(102, 20);
            v.record(102, at(102));
            copy(102, 5020);
            v.entry(5020, at(5020));
            assert_eq!(v.of(5020), 102);
            v.own(102, object, &shape, None, false);
            assert_eq!(holders(), before + 1);
            v.given_back(102, at(102));
            assert_eq!((v.of(5020), v.va(5020), v.va(102)), (5020, space.va(address + 80), 0));
            (0..FRAMES).for_each(|_| v.frame());
            assert_eq!((holders(), v.counts.ended.load(Relaxed)), (before, 0));
            // A place with a texture of its own begins to borrow: programs may find its slot by the number, so it shows the texture and keeps it until
            // no list reads it, and nothing after that. (It showed a texture nobody kept, and the card read memory that was gone.)
            buffer(5030, 30);
            v.record(5030, at(5030));
            v.own(5030, object, &shape, None, false);
            copy(103, 5030);
            buffer(103, 21);
            v.record(103, at(103));
            (0..200).for_each(|_| v.frame());
            copy(103, 5030);
            v.entry(5030, at(5030));
            assert!(!v.is_stale(5030), "its slot shows a texture that nobody keeps");
            assert_eq!((v.of(5030), holders()), (103, before + 1));
            (0..=2 * FRAMES).for_each(|_| v.frame());
            assert_eq!((holders(), v.stands_in[5030].load(Relaxed), v.counts.vacated.load(Relaxed)), (before, 0, 1));
            // Were one to lose its texture any other way, it is found.
            v.own(5031, object, &shape, None, false);
            assert!(!v.is_stale(5031));
            v.turn(5031, None);
            assert!(v.is_stale(5031));
            (0..ROUND).for_each(|_| v.frame());
            assert_eq!((v.is_stale(5031), v.counts.stale.load(Relaxed), v.stands_in[5031].load(Relaxed)), (false, 1, 0));
            // (One that shows a buffer is left as it is.)
            v.given_back(100, at(100));
            assert_eq!(v.va(100), space.va(address + 24));
            // One made for a draw, somewhere else, copied into a table: it has no original.
            let mine = [0u64; 4];
            device.constants(mine.as_ptr() as u64, address + 512, 48);
            assert_eq!(Views::constants_at(mine.as_ptr() as u64), Some((address + 512, 48)));
            device.copied(at(5002), mine.as_ptr() as u64, 1);
            assert_eq!((v.of(5002), v.va(5002)), (5002, space.va(address + 512)));
        }
        let c = &v.counts;
        assert_eq!((c.entries(), c.no_room.load(Relaxed)), ((12, 5), 0));
        // A device copy can mix a borrow with a record made outside the heap.
        buffer(200, 8);
        let mine = records::constants(address + 512, 48, records::NOWHERE);
        // SAFETY: two consecutive records in this test's heap.
        unsafe {
            v.record(200, at(200));
            (at(201) as *mut Words).write_unaligned(mine);
        }
        device.copied(at(5200), at(200), 2);
        assert_eq!((v.of(5200), v.of(5201), v.va(5201)), (200, 5201, space.va(address + 512)));
        assert_eq!(c.entries(), (14, 6));
        // A lender itself becomes a borrower. Rebuilding its old borrower must not recurse into the same making lock.
        // SAFETY: all three records belong to this test.
        unsafe {
            let (first, copy, next) = (300, 300 + SHARDS as u32, 301);
            buffer(first, 11);
            buffer(next, 12);
            v.record(first, at(first));
            v.record(next, at(next));
            std::ptr::copy_nonoverlapping(at(first) as *const Words, at(copy) as *mut Words, 1);
            v.entry(copy, at(copy));
            assert_eq!(v.of(copy), first);
            std::ptr::copy_nonoverlapping(at(next) as *const Words, at(first) as *mut Words, 1);
            let turn = v.turns[first as usize].load(Relaxed);
            v.entry(first, at(first));
            assert_eq!((v.of(first), v.of(copy), v.va(copy)), (next, copy, space.va(address + 44)));
            assert!(!v.there(first, turn), "a late arrival for the old turn must be ignored");
            v.arrived(first, turn, &|| panic!("stale file callback"));
        }
        if v.guards.is_some() {
            // A copied record borrows its lender until that slot is returned.
            // Then its own physical UAV covers the bytes, even when the entry
            // switches to an SRV loan, until no older list can read that slot.
            let mut desc = [0u32; 16];
            desc[..10].copy_from_slice(&whole_buffer(64, true));
            (desc[10], desc[11]) = (address as u32, (address >> 32) as u32);
            device.placed(at(400), true, &[1; 14], &desc);
            // SAFETY: as above, both records are in this test's heap.
            unsafe {
                v.record(400, at(400));
                device.copied(at(5400), at(400), 1);
                assert_eq!(v.of(5400), 400);
                v.given_back(400, at(400));
                assert_eq!((v.of(5400), v.va(400), v.va(5400)), (5400, 0, space.va(address)));
                assert!(!space.shadow_backed(address, 64));
                device.copied(at(5400), at(200), 1);
                assert_eq!(v.of(5400), 200);
            }
            for _ in 1..FRAMES {
                v.frame();
                assert!(!space.shadow_backed(address, 64));
            }
            v.frame();
            assert!(space.shadow_backed(address, 64));
        }
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }

    #[test]
    fn cold_alias_pool_targets_demote_rebirth_with_backoff_and_pin_on_recurrence() {
        use super::super::textures::{COLD_REST_ROOMY, COLD_REST_TIGHT};
        let Some(gpu) = Gpu::get() else { return };
        if super::super::textures::cold_mode() == super::super::textures::ColdMode::Off {
            return;
        }
        let (textures, v) = running(&gpu, false);
        // 1024x1024 RGBA8 target (~4 MiB >= COLD_MIN_BYTES).
        let shape = target(1024, 1024);
        let object = 0xb000usize;
        textures.mark_alias_object_for_test(object);
        let tex = textures.of(object, &shape).expect("alias target");
        let first_id = tex.id;
        drop(tex);
        v.own(200, object, &shape, None, false);
        assert_eq!(v.shown(200), Some(format!("tex{first_id}")));

        // On < 10 GiB cards, base rest window is COLD_REST_TIGHT (1,200 active world frames).
        textures.advance_play_frame(COLD_REST_TIGHT - 1);
        assert_eq!(textures.reclaim_cold_for_test(true), 0);
        textures.advance_play_frame(1);
        assert!(textures.reclaim_cold_for_test(true) >= 4 << 20);
        assert_eq!(there(&textures, object), None);
        assert_eq!(v.shown(200), None);
        assert!(!v.is_stale(200));

        // A late return (>= 2 * COLD_REST_TIGHT) is not classified as a soon-return, so it doubles
        // the required rest window (2 * COLD_REST_TIGHT) before pinning on a second return.
        textures.advance_play_frame(COLD_REST_TIGHT * 2);
        let second_id = textures.of(object, &shape).expect("reborn target").id;
        assert_ne!(first_id, second_id);
        assert_eq!(v.shown(200), Some(format!("tex{second_id}")));
        assert_eq!(textures.counts.cold_returned.load(Relaxed), 1);
        assert_eq!(textures.counts.cold_pinned.load(Relaxed), 0);
        textures.advance_play_frame(COLD_REST_TIGHT);
        assert_eq!(textures.reclaim_cold_for_test(true), 0, "backoff holds reborn target for 2x rest");
        textures.advance_play_frame(COLD_REST_TIGHT);
        assert!(textures.reclaim_cold_for_test(true) >= 4 << 20);

        // Second total return pins the recurring target so steady-state play stops churning it.
        textures.advance_play_frame(COLD_REST_TIGHT * 2);
        let third_id = textures.of(object, &shape).expect("pinned target").id;
        assert_eq!(v.shown(200), Some(format!("tex{third_id}")));
        assert_eq!(textures.counts.cold_returned.load(Relaxed), 2);
        assert_eq!(textures.counts.cold_pinned.load(Relaxed), 1);
        textures.advance_play_frame(COLD_REST_ROOMY * 8);
        assert_eq!(textures.reclaim_cold_for_test(true), 0, "pinned recurring target no longer churns");
        assert_eq!(there(&textures, object), Some(third_id));

        // An immediate soon-return (< 2 * COLD_REST_TIGHT) on < 10 GiB pins on the very first rebirth.
        let tight_soon_obj = 0xb800usize;
        textures.mark_alias_object_for_test(tight_soon_obj);
        let ts1 = textures.of(tight_soon_obj, &shape).expect("tight soon alias target").id;
        v.own(202, tight_soon_obj, &shape, None, false);
        assert_eq!(v.shown(202), Some(format!("tex{ts1}")));
        textures.advance_play_frame(COLD_REST_TIGHT);
        assert!(textures.reclaim_cold_for_test(true) >= 4 << 20);
        textures.advance_play_frame(10);
        let ts2 = textures.of(tight_soon_obj, &shape).expect("tight soon reborn").id;
        assert_eq!(v.shown(202), Some(format!("tex{ts2}")));
        assert_eq!(textures.counts.cold_pinned.load(Relaxed), 2);
        textures.advance_play_frame(COLD_REST_ROOMY * 8);
        assert_eq!(textures.reclaim_cold_for_test(true), 0);

        // On >= 10 GiB cards, a single soon-return also pins the recurring pass immediately.
        let roomy_obj = 0xc000usize;
        textures.mark_alias_object_for_test(roomy_obj);
        let r1 = textures.of(roomy_obj, &shape).expect("roomy alias target").id;
        v.own(201, roomy_obj, &shape, None, false);
        assert_eq!(v.shown(201), Some(format!("tex{r1}")));
        textures.advance_play_frame(COLD_REST_ROOMY - 1);
        assert_eq!(textures.reclaim_cold_for_test(false), 0);
        textures.advance_play_frame(1);
        assert!(textures.reclaim_cold_for_test(false) >= 4 << 20);
        textures.advance_play_frame(30);
        let r2 = textures.of(roomy_obj, &shape).expect("roomy reborn").id;
        assert_eq!(v.shown(201), Some(format!("tex{r2}")));
        assert_eq!(textures.counts.cold_pinned.load(Relaxed), 3);
        textures.advance_play_frame(COLD_REST_ROOMY * 8);
        assert_eq!(textures.reclaim_cold_for_test(false), 0);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn targets_the_map_asks_for_again_are_given_back_every_time() {
        use super::super::textures::{COLD_LEAVING, COLD_REST_TIGHT, ColdMode, cold_mode};
        let Some(gpu) = Gpu::get() else { return };
        if cold_mode() == ColdMode::Off {
            return;
        }
        let (textures, _v) = running(&gpu, false);
        let (shape, object) = (target(1024, 1024), 0xd000usize);
        textures.mark_alias_object_for_test(object);
        for opened in 0..4 {
            // Every other time it is asked for while the last frame of the world is still drawn.
            textures.set_in_play(opened % 2 == 1);
            assert!(textures.of(object, &shape).is_some());
            textures.set_in_play(false);
            textures.set_in_play(true);
            assert_eq!(textures.counts.cold_returned.load(Relaxed), opened);
            assert_eq!(textures.counts.cold_pinned.load(Relaxed), 0);
            textures.advance_play_frame(COLD_REST_TIGHT - 1);
            assert_eq!(textures.reclaim_cold_for_test(true), 0);
            textures.advance_play_frame(1);
            assert!(textures.reclaim_cold_for_test(true) >= 4 << 20, "opened {opened} times before");
            assert_eq!(there(&textures, object), None);
        }
        // The same target in play is one that comes back soon: it stays, also when the map opens later.
        assert!(textures.of(object, &shape).is_some());
        assert_eq!(textures.counts.cold_pinned.load(Relaxed), 1);
        textures.advance_frame_for_test(COLD_LEAVING + 1);
        textures.set_in_play(false);
        textures.set_in_play(true);
        assert_eq!(textures.counts.cold_pinned.load(Relaxed), 1);
        textures.advance_play_frame(COLD_REST_TIGHT * 16);
        assert_eq!(textures.reclaim_cold_for_test(true), 0);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn batched_look_through_matches_per_slot_stale_eviction_across_shards() {
        assert!(sweep_opt_word(None));
        for on in ["1", "on", "TRUE", "yes", "auto"] {
            assert!(sweep_opt_word(Some(on)));
        }
        for off in ["0", "off", "FALSE", "no", " 0 "] {
            assert!(!sweep_opt_word(Some(off)));
        }

        let Some(gpu) = Gpu::get() else { return };
        if std::env::var("TEQUILA_D3D_DEBUG").as_deref() == Ok("1") {
            gpu.device.cast::<ID3D12InfoQueue>().expect("D3D12 debug layer");
        }
        let run_case = |batched: bool| {
            let space = Arc::new(Space::new(&gpu.device).expect("space"));
            let textures = Arc::new(Textures::new(&gpu.device).expect("textures"));
            let tables = Arc::new(Mapped::new(&gpu.device, WORDS + 65536).expect("tables"));
            let v = Views::new(&gpu.device, space, textures, tables, Files::new(&gpu.device).expect("books")).expect("views");
            let shape_color = [3, 0, 0, 0, 64, 0, 64, 1 | 1 << 16, 28, 1, 0, 0, 1, 0];
            let shape_depth = [3, 0, 0, 0, 64, 0, 64, 1 | 1 << 16, 118, 1, 0, 0, 6, 0];
            let _t1 = v.textures.of(0x9100, &shape_color).expect("color 1");
            let _t2 = v.textures.of(0x9101, &shape_color).expect("color 2");
            let depth = v.textures.of(0x9102, &shape_depth).expect("depth");
            v.textures.give_twins(&depth);

            // Multiple slots in overlapping shards within round 0 (0..18962) and round 3 (3*each..4*each).
            let each = TITLE.div_ceil(ROUND);
            let live_slots = [17u32, 17 + SHARDS as u32, 42, each * 3 + 9];
            let stale_unkept = [19u32, 19 + SHARDS as u32, 19 + 2 * SHARDS as u32, 88, each * 3 + 15];
            let stale_mismatch = [33u32, 33 + SHARDS as u32];

            for &slot in &live_slots {
                v.own(slot, 0x9100, &shape_color, None, false);
            }
            // A twinned depth UAV shows its twin pointer while keeping Keep::Ours(depth): must NOT count as stale.
            let twin_slot = 55u32;
            v.own(twin_slot, 0x9102, &shape_depth, Some(&[56, 4, 0, 0, 0, 0, 0, 0, 0, 0]), true);
            assert!(!v.is_stale(twin_slot));

            for &slot in &stale_unkept {
                v.own(slot, 0x9100, &shape_color, None, false);
                v.turn(slot, None);
                assert!(v.is_stale(slot));
            }
            for &slot in &stale_mismatch {
                v.own(slot, 0x9101, &shape_color, None, false);
                v.stands_in[slot as usize].store(0xdead_bee0, Release);
                assert!(v.is_stale(slot));
            }

            // Round 0 sweeps only 0..each, leaving round 3 untouched.
            v.look_through_with(0, batched);
            let after_round0 = (
                v.counts.stale.load(Relaxed),
                live_slots.map(|s| v.stands_in[s as usize].load(Acquire) != 0),
                v.stands_in[twin_slot as usize].load(Acquire) != 0,
                stale_unkept.map(|s| v.stands_in[s as usize].load(Acquire) != 0),
                stale_mismatch.map(|s| v.stands_in[s as usize].load(Acquire) != 0),
            );
            // Round 3 sweeps the remaining stale slot.
            v.look_through_with(3, batched);
            let after_round3 = (
                v.counts.stale.load(Relaxed),
                live_slots.map(|s| v.stands_in[s as usize].load(Acquire) != 0),
                v.stands_in[twin_slot as usize].load(Acquire) != 0,
                stale_unkept.map(|s| v.stands_in[s as usize].load(Acquire) != 0),
                stale_mismatch.map(|s| v.stands_in[s as usize].load(Acquire) != 0),
            );
            (after_round0, after_round3)
        };

        let per_slot = run_case(false);
        let batched = run_case(true);
        assert_eq!(batched, per_slot);
        assert_eq!(batched.0, (6, [true; 4], true, [false, false, false, false, true], [false, false]));
        assert_eq!(batched.1, (7, [true; 4], true, [false; 5], [false, false]));
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }

    #[test]
    fn shard_map_pads_cache_lines_and_matches_legacy() {
        let fast = ShardMap::<u64>::new(true);
        let legacy = ShardMap::<u64>::new(false);
        for i in 0..SHARDS {
            let addr = fast.shard_ptr(i);
            assert_eq!(addr % 64, 0, "shard {i} not 64-byte aligned: {addr:#x}");
            if i + 1 < SHARDS {
                assert!(fast.shard_ptr(i + 1).abs_diff(addr) >= 64, "shards {i} and {} share a cache line", i + 1);
            }
        }
        for m in [&fast, &legacy] {
            for slot in 0..256u32 {
                let mut g = m.lock(slot);
                assert!(!g.contains_key(&slot));
                assert_eq!(g.insert(slot, u64::from(slot) * 3), None);
                assert!(g.contains_key(&slot));
                assert_eq!(g.get(&slot).copied(), Some(u64::from(slot) * 3));
            }
            for s in 0..SHARDS {
                let mut g = m.lock_shard(s);
                g.retain(|&slot, _| slot % 2 == 0);
            }
            let mut got: Vec<(u32, u64)> = Vec::new();
            for s in 0..SHARDS {
                let g = m.lock_shard(s);
                got.extend(g.iter().map(|(&k, &v)| (k, v)));
            }
            got.sort_unstable();
            let expected: Vec<(u32, u64)> = (0..256u32).filter(|s| s % 2 == 0).map(|s| (s, u64::from(s) * 3)).collect();
            assert_eq!(got, expected);
            for slot in 0..256u32 {
                let removed = m.lock(slot).remove(&slot);
                let want = (slot % 2 == 0).then_some(u64::from(slot) * 3);
                assert_eq!(removed, want);
            }
        }
    }

    #[test]
    fn shard_map_concurrent_updates_preserve_all_slots() {
        for fast in [true, false] {
            let map = ShardMap::<u64>::new(fast);
            std::thread::scope(|scope| {
                for tid in 0..8u32 {
                    let map = &map;
                    scope.spawn(move || {
                        let base = tid * 1024;
                        for i in 0..1024u32 {
                            let slot = base + i;
                            let mut g = map.lock(slot);
                            g.insert(slot, u64::from(slot) + 1);
                            assert_eq!(g.get(&slot).copied(), Some(u64::from(slot) + 1));
                            if i % 4 == 0 {
                                assert_eq!(g.remove(&slot), Some(u64::from(slot) + 1));
                            }
                        }
                    });
                }
            });
            let mut remaining = 0usize;
            for s in 0..SHARDS {
                let g = map.lock_shard(s);
                for (&slot, &val) in g.iter() {
                    assert_eq!(val, u64::from(slot) + 1);
                    assert_ne!(slot % 4, 0);
                    remaining += 1;
                }
            }
            assert_eq!(remaining, 8 * 768);
        }
    }
}

// Adapted from larp-more-better v0.9.0, GPL-3.0-or-later
// Owned by the opt-in PT pool. There is deliberately no field on Views and no
// instrumentation of the title's hot descriptor writers. Turns already exist
// for streamed views. A changed slot is decoded again from the title record.
#[derive(Default)]
pub(super) struct PtSlots {
    entries: Vec<super::pt::PtSlotMeta>,
    turns: Vec<u64>,
    heap: usize,
}

impl PtSlots {
    pub(super) fn needed() -> bool {
        super::pt::bindless_hit_scene_needed() || super::pt::sun::needed()
    }

    pub(super) fn snapshot(&mut self, views: &Views) -> Option<&[super::pt::PtSlotMeta]> {
        if !Self::needed() { return None }
        let base = super::hooks::pt_heap()?;
        if self.heap != base {
            self.heap = base;
            self.entries = vec![Default::default(); TITLE as usize];
            self.turns = vec![0; TITLE as usize];
        }
        // A different recording worker can be updating another record in the
        // same page. Copy through the OS, then recheck each generation under
        // the writer lock. Never form Rust references to the live heap.
        // Streamed textures can arrive or leave without changing the record.
        // The existing wait word changes on each arrival and on eviction.
        let version = |i: usize| {
            u64::from(views.turns[i].load(Acquire)) | (u64::from(views.waits[i].load(Acquire)) << 32)
        };
        const PAGE: usize = 1024;
        let mut page = [[0u32; 8]; PAGE];
        let mut generations = [0; PAGE];
        for start in (0..TITLE as usize).step_by(PAGE) {
            let count = PAGE.min(TITLE as usize - start);
            let mut changed = false;
            for (i, gen_now) in generations[..count].iter_mut().enumerate() {
                *gen_now = version(start + i);
                changed |= self.turns[start + i] != *gen_now;
            }
            if !changed { continue }
            use windows_sys::Win32::System::{Diagnostics::Debug::ReadProcessMemory, Threading::GetCurrentProcess};
            // SAFETY: the destination has room for count complete title records.
            let copied = unsafe {
                ReadProcessMemory(GetCurrentProcess(), (base + start * 32) as _, page.as_mut_ptr().cast(), count * 32, std::ptr::null_mut())
            };
            if copied == 0 { return None }
            for (i, words) in page[..count].iter().enumerate() {
                let at = start + i;
                if self.turns[at] == generations[i] { continue }
                let slot = at as u32;
                let _making = views.places.making(slot);
                self.entries[at] = Default::default();
                if version(at) != generations[i] { self.turns[at] = u64::MAX; continue }
                self.turns[at] = generations[i];
                if slot == 0 || views.of(slot) != slot { continue }
                let (va, len, unordered) = views.bytes_in(slot);
                if unordered { continue }
                let texture = views.stands_in[at].load(Acquire) != 0;
                let desc = match records::read(&views.shapes, words) {
                    Some(Says::Shader { desc, .. }) => desc,
                    Some(Says::Placed { unordered: false, desc, .. }) => desc[..10].try_into().ok(),
                    _ => continue,
                };
                use super::pt::scene::*;
                let kind = match desc {
                    Some(d) if texture && d[1] == 4 && !views.is_stale(slot) => PT_SLOT_KIND_TEX2D,
                    None if texture && !views.is_stale(slot) && views.texture_shown(slot).is_some_and(|(_, d, _)| d[1] == 4) => PT_SLOT_KIND_TEX2D,
                    Some(d) if va != 0 && len != 0 && d[1] == decode::BUFFER &&
                        ((d[0] == 39 && d[8] & 1 != 0) || (d[0] == 0 && d[7] != 0)) => PT_SLOT_KIND_RAW_BUFFER,
                    Some(d) if va != 0 && len != 0 && d[1] == decode::BUFFER && d[0] == 42 && d[7] == 0 => PT_SLOT_KIND_TYPED_UINT,
                    None if va != 0 && len != 0 => PT_SLOT_KIND_RAW_BUFFER,
                    _ => continue,
                };
                self.entries[at] = pt_slot_meta_for(kind, generations[i] as u16, views.shift(slot) * 4, len);
            }
        }
        Some(&self.entries)
    }
}

fn pt_slot_meta_for(kind: u8, generation: u16, shift_bytes: u32, len: u64) -> super::pt::PtSlotMeta {
    use super::pt::scene::*;
    let (raw_bias, byte_length) = match kind {
        // R32_UINT typed buffer views have shift=0; shaders expect element_bytes in raw_bias.
        PT_SLOT_KIND_TYPED_UINT => (4, len as u32),
        PT_SLOT_KIND_RAW_BUFFER => (shift_bytes, (len as u32).saturating_sub(shift_bytes)),
        _ => (0, 0),
    };
    PtSlotMeta::new(kind, true, generation, raw_bias, byte_length)
}

#[cfg(test)]
#[test]
fn pt_off_has_no_side_table_or_descriptor_work() {
    let slots = PtSlots::default();
    assert!(!PtSlots::needed());
    assert_eq!(slots.entries.capacity() + slots.turns.capacity(), 0);
    assert_eq!(std::mem::size_of::<super::pt::PtSlotMeta>(), 12);
}

#[cfg(test)]
#[test]
fn pt_slot_meta_sets_typed_uint_element_stride_and_raw_bias() {
    use super::pt::scene::*;
    let typed = pt_slot_meta_for(PT_SLOT_KIND_TYPED_UINT, 9, 0, 128);
    assert_eq!(typed.kind(), PT_SLOT_KIND_TYPED_UINT);
    assert!(typed.is_resident());
    assert_eq!(typed.generation(), 9);
    assert_eq!(typed.raw_bias, 4);
    assert_eq!(typed.byte_length, 128);

    let raw = pt_slot_meta_for(PT_SLOT_KIND_RAW_BUFFER, 5, 8, 128);
    assert_eq!(raw.kind(), PT_SLOT_KIND_RAW_BUFFER);
    assert_eq!(raw.raw_bias, 8);
    assert_eq!(raw.byte_length, 120);

    let tex = pt_slot_meta_for(PT_SLOT_KIND_TEX2D, 3, 0, 0);
    assert_eq!(tex.kind(), PT_SLOT_KIND_TEX2D);
    assert_eq!(tex.raw_bias, 0);
    assert_eq!(tex.byte_length, 0);
}

#[cfg(test)]
mod shows_tests {
    use super::*;

    /// Numbers that look like chance, the same in every run.
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, n: u64) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) % n
        }
    }

    fn turns(slots: u32) -> Vec<AtomicU32> {
        (0..slots).map(|_| AtomicU32::new(0)).collect()
    }

    fn kept(shows: &Notes) -> usize {
        let Notes::ByWhat { parts, .. } = shows else { panic!("by what") };
        parts.iter().map(|part| part.0.lock().unwrap().notes).sum()
    }

    fn sorted(shows: &Notes, turns: &[AtomicU32], whats: [u64; 2]) -> Vec<(u32, u32, u64, u32)> {
        let mut all: Vec<_> = shows.of(turns, whats).0.into_iter().map(|(slot, turn, says)| match says {
            Says::Constant { address, size } => (slot, turn, address, size),
            _ => panic!("a constant"),
        }).collect();
        all.sort_unstable();
        all
    }

    /// Whatever is noted and written in whatever order, the notes by what they show name the slots the notes by the slot name: a slot's last
    /// note alone, also where two were made of it for one turn, and none of a slot written again since.
    #[test]
    fn shows_by_what_name_the_slots_the_notes_by_the_slot_name() {
        const SLOTS: u32 = 512;
        let (turns, mut dice) = (turns(SLOTS), Dice(7));
        let (by_what, by_slot) = (Notes::new(true, SLOTS), Notes::new(false, SLOTS));
        let what = |dice: &mut Dice| if dice.below(16) == 0 { 0 } else { 0x1_4000_0000 + dice.below(40) * 0x100 };
        let (mut asked, mut found) = (0, 0);
        for n in 0..60_000u32 {
            let slot = dice.below(u64::from(SLOTS)) as u32;
            match dice.below(8) {
                // Noted, and written as a rule.
                0..=4 => {
                    let (what, turn) = (what(&mut dice), turns[slot as usize].load(Relaxed) + 1);
                    let says = Says::Constant { address: what, size: n };
                    by_what.note(&turns, slot, turn, what, &says);
                    by_slot.note(&turns, slot, turn, what, &says);
                    if dice.below(8) != 0 {
                        turns[slot as usize].fetch_add(1, Relaxed);
                    }
                }
                // Written with something that is not noted.
                5 => _ = turns[slot as usize].fetch_add(1 + dice.below(2) as u32, Relaxed),
                _ => {
                    let whats = [what(&mut dice), if dice.below(4) == 0 { 0 } else { what(&mut dice) }];
                    let theirs = sorted(&by_slot, &turns, whats);
                    assert_eq!(sorted(&by_what, &turns, whats), theirs, "{whats:x?} after {n}");
                    asked += 1;
                    found += theirs.len();
                }
            }
        }
        assert!(asked > 10_000 && found > 10_000, "{asked} {found}");
        // (And with far fewer looks: the notes of one texture, not of all.)
        let looks = |shows: &Notes| (0..40).map(|i| shows.of(&turns, [0x1_4000_0000 + i * 0x100, 0]).1).sum::<usize>();
        let (few, many) = (looks(&by_what), looks(&by_slot));
        assert!(few <= 2 * SLOTS as usize && many >= 10 * few.max(1), "{few} {many}");
    }

    /// Slots show one texture after another for as long as the game runs: what counts no more goes, and no part holds more than twice what
    /// counts.
    #[test]
    fn shows_by_what_keep_no_more_than_twice_what_counts() {
        const SLOTS: u32 = 256;
        let (turns, mut dice) = (turns(SLOTS), Dice(3));
        let shows = Notes::new(true, SLOTS);
        let most = 2 * SLOTS as usize + SHARDS * (SWEEP_LEAST + 1);
        for n in 0..300_000u64 {
            let slot = dice.below(u64::from(SLOTS)) as u32;
            let turn = turns[slot as usize].load(Relaxed) + 1;
            // (Never the same texture twice: every note is one more, and the one before it counts no more.)
            shows.note(&turns, slot, turn, 0x2_0000_0000 + n * 0x40, &Says::Constant { address: n, size: slot });
            // (Some are written again at once with what nobody notes.)
            turns[slot as usize].fetch_add(1 + u32::from(dice.below(5) == 0), Relaxed);
            assert!(n % 997 != 0 || kept(&shows) <= most, "{} notes after {n}", kept(&shows));
        }
        let Notes::ByWhat { parts, .. } = &shows else { panic!("by what") };
        let (sweeps, swept): (u64, u64) = parts.iter().map(|part| part.0.lock().unwrap()).fold((0, 0), |(a, b), part| (a + part.sweeps, b + part.swept));
        assert!(sweeps >= SHARDS as u64 && swept > 250_000 && kept(&shows) <= most, "{sweeps} {swept} {}", kept(&shows));
        // What a sweep leaves is what counts.
        for part in parts.iter() {
            let mut part = part.0.lock().unwrap();
            let Notes::ByWhat { numbers, .. } = &shows else { panic!("by what") };
            part.sweep(|note| Notes::counts(&turns, numbers, note));
            assert!(part.notes <= SLOTS as usize && part.by_what.values().all(|its| !its.is_empty()));
        }
        assert!(kept(&shows) <= SLOTS as usize);
    }

    /// Several threads note slots of their own under the same few textures while another asks for those: in the end each texture has the
    /// slots that showed it last, and nobody waited for a lock two of them held.
    #[test]
    fn shows_by_what_are_noted_and_asked_for_by_several_threads_at_once() {
        const SLOTS: u32 = 4 * 64;
        let turns = turns(SLOTS);
        let shows = Notes::new(true, SLOTS);
        let whats: Vec<u64> = (0..6).map(|i| 0x7_0000_0000 + i * 0x1000).collect();
        let done = AtomicBool::new(false);
        let last: Vec<Vec<(u32, u64, u32)>> = std::thread::scope(|s| {
            let asks = s.spawn(|| {
                let mut seen = 0;
                while !done.load(Acquire) {
                    seen += whats.iter().map(|&what| shows.of(&turns, [what, whats[0]]).0.len()).sum::<usize>();
                }
                seen
            });
            let writers: Vec<_> = (0..4u32)
                .map(|thread| {
                    let (shows, turns, whats) = (&shows, &turns, &whats);
                    s.spawn(move || {
                        let mut dice = Dice(u64::from(thread) + 11);
                        let mut last = vec![(0u32, 0u64, 0u32); 64];
                        for _ in 0..40_000 {
                            let own = dice.below(64) as usize;
                            let slot = thread * 64 + own as u32;
                            let what = whats[dice.below(whats.len() as u64) as usize];
                            let turn = turns[slot as usize].load(Relaxed) + 1;
                            shows.note(turns, slot, turn, what, &Says::Constant { address: what, size: turn });
                            turns[slot as usize].fetch_add(1, Relaxed);
                            last[own] = (slot, what, turn);
                        }
                        last
                    })
                })
                .collect();
            let last = writers.into_iter().map(|writer| writer.join().expect("he goes on")).collect();
            done.store(true, Release);
            assert!(asks.join().expect("he goes on") > 0);
            last
        });
        for &what in &whats {
            let mut theirs: Vec<(u32, u32)> = last.iter().flatten().filter(|&&(_, its, turn)| its == what && turn != 0).map(|&(slot, _, turn)| (slot, turn)).collect();
            theirs.sort_unstable();
            let found: Vec<(u32, u32)> = sorted(&shows, &turns, [what, 0]).into_iter().map(|(slot, turn, ..)| (slot, turn)).collect();
            assert_eq!(found, theirs, "{what:x}");
        }
    }
}
