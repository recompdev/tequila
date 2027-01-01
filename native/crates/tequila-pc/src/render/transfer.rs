//! Clears, copies and queries, as the engine's functions for them do them (`docs/PC_RENDER.md`, "Copies").
//!
//! The engine names both ends of a copy by its own objects. Bytes of buffers are bytes of the title's space here ([`Space`]); a texture is
//! ours, and one that is only copied into becomes ours with its first copy (what showed it is written anew); a texture that lies in memory
//! row by row, for the processor to fill or read, is a run of rows in the space, laid out by the engine's own function.
use std::cell::Cell;
use std::collections::VecDeque;
use std::mem::ManuallyDrop;
use std::sync::OnceLock;
use std::sync::atomic::AtomicU32;

use super::overlap::By;
use super::super::decode::{compressed, family, pc_format, unit};
use super::super::fast::Map;
use super::super::files::FileTexture;
use super::super::files;
use super::super::layouts::{Layout, Range};
use super::super::resources::{self, What};
use super::super::{rings, shelf};
use super::super::textures::{GRAPHICS, Rows, Shape, Tex, UNORDERED};
use super::*;

/// A copy of ours that a copy of the title's takes in place of a depth buffer, and the word that says so ([`overlap::Instead::gate`]).
pub(super) struct StandIn {
    twin: Arc<overlap::Twin>,
    room: Arc<Mapped>,
    at: u64,
}

/// `LARP_PC_STAND_IN_COPIES=0`: the title's copies always take the depth buffer itself. With DLAA it copies the one it draws with at the end of a frame,
/// and the next frame, which begins with that, waited for all of the end.
fn stands_in() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::super::dlss_inputs::says("LARP_PC_STAND_IN_COPIES"))
}

impl StandIn {
    pub(super) fn new(twin: Arc<overlap::Twin>, (room, at): (Arc<Mapped>, u64)) -> Option<StandIn> {
        // SAFETY: eight bytes of our own in mapped memory, which no list reads yet.
        unsafe { ((room.cpu + at as usize) as *mut u64).write_volatile(1) };
        Some(StandIn { twin, room, at })
    }

    pub(super) fn instead(&self, tex: &Arc<Tex>) -> overlap::Instead {
        let gate = Some((self.room.clone(), self.room.cpu + self.at as usize));
        overlap::Instead { tex: tex.clone(), twin: self.twin.clone(), program: overlap::COPIES, at: Default::default(), words: [0; 10], gate }
    }

    /// Records a copy: from the texture (`None`), or once from either, of which the card runs one.
    ///
    /// # Safety
    /// `list` is open, and `copy` records nothing but copies that are right for it.
    pub(super) unsafe fn copies(this: Option<&StandIn>, list: &ID3D12GraphicsCommandList7, copy: impl Fn(Option<&ID3D12Resource>)) {
        let Some(s) = this else { return copy(None) };
        // (What stands behind is left out where the word is as the call says.)
        // SAFETY: the caller's; a word in memory that lives until the card is through with the frame.
        unsafe {
            list.SetPredication(&s.room.resource, s.at, D3D12_PREDICATION_OP_EQUAL_ZERO);
            copy(Some(&s.twin.twin));
            list.SetPredication(&s.room.resource, s.at, D3D12_PREDICATION_OP_NOT_EQUAL_ZERO);
            copy(None);
            list.SetPredication(None, 0, D3D12_PREDICATION_OP_EQUAL_ZERO);
        }
    }
}

/// Memory the processor puts the bytes of its own copies into: pieces that go round.
const CHUNK: u64 = 4 << 20;
/// Frames after which no list reads such a piece.
const FRAMES: u64 = 6;
/// Pieces kept for later.
const KEPT: usize = 8;

// Small updates from one recorder share a reservation in the ordinary six-frame ring.
// A weak reference must not pin a retired mapping or keep a previous device alive.
const PAGE: u64 = 4096;
struct Page {
    owner: u64,
    frame: u64,
    buffer: std::sync::Weak<Mapped>,
    next: u64,
    end: u64,
}

thread_local! {
    static UPLOAD_PAGE: Cell<Option<Page>> = const { Cell::new(None) };
}

fn optimized() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::super::dlss_inputs::says("LARP_PC_TRANSFER_OPT"))
}

#[derive(Default)]
struct Chunks {
    open: Option<(Arc<Mapped>, u64)>,
    used: VecDeque<(u64, Arc<Mapped>)>,
    free: Vec<Arc<Mapped>>,
}

impl Chunks {
    fn room(&mut self, bytes: u64, align: u64) -> Option<(Arc<Mapped>, u64)> {
        let (m, used) = self.open.as_mut()?;
        let at = used.next_multiple_of(align);
        if at + bytes > CHUNK {
            return None;
        }
        *used = at + bytes;
        Some((m.clone(), at))
    }
}

pub(crate) struct Uploads {
    device: ID3D12Device,
    chunks: Mutex<Chunks>,
    frame: AtomicU64,
    id: u64,
}

impl Uploads {
    pub(super) fn new(device: &ID3D12Device) -> Uploads {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Uploads { device: device.clone(), chunks: Mutex::default(), frame: AtomicU64::new(0), id: NEXT.fetch_add(1, Relaxed) }
    }

    /// Room for bytes of one list: the buffer and the place in it.
    pub(super) fn take(&self, bytes: u64, align: u64) -> Result<(Arc<Mapped>, u64), String> {
        if bytes > 0 && bytes <= PAGE / 4 && matches!(align, 16 | 512) && optimized() && files::dma_files_v2() {
            return self.small(bytes, align);
        }
        self.reserve(bytes, align)
    }

    fn small(&self, bytes: u64, align: u64) -> Result<(Arc<Mapped>, u64), String> {
        // Sample before reserving. A racing frame change can only shorten this page's use.
        let frame = self.frame.load(Relaxed);
        if let Some(mut page) = UPLOAD_PAGE.take()
            && page.owner == self.id && page.frame == frame
        {
            let at = page.next.next_multiple_of(align);
            if at + bytes <= page.end && let Some(m) = page.buffer.upgrade() {
                page.next = at + bytes;
                UPLOAD_PAGE.set(Some(page));
                return Ok((m, at));
            }
        }
        let (m, at) = self.reserve(PAGE, 512)?;
        UPLOAD_PAGE.set(Some(Page { owner: self.id, frame, buffer: Arc::downgrade(&m), next: at + bytes, end: at + PAGE }));
        Ok((m, at))
    }

    fn reserve(&self, bytes: u64, align: u64) -> Result<(Arc<Mapped>, u64), String> {
        let lock = || self.chunks.lock().unwrap_or_else(|e| e.into_inner());
        if bytes > CHUNK {
            let held = (!optimized()).then(lock);
            let m = Arc::new(Mapped::new(&self.device, bytes.next_multiple_of(65536))?);
            let mut c = held.unwrap_or_else(lock);
            c.used.push_back((self.frame.load(Relaxed), m.clone()));
            return Ok((m, 0));
        }
        let mut c = lock();
        if let Some(room) = c.room(bytes, align) {
            return Ok(room);
        }
        let next = match c.free.pop() {
            Some(m) => m,
            None if optimized() => {
                drop(c);
                let m = Arc::new(Mapped::new(&self.device, CHUNK)?);
                c = lock();
                // Another recorder may have opened a fresh piece during creation.
                if let Some(room) = c.room(bytes, align) {
                    if c.free.len() < KEPT {
                        c.free.push(m);
                    }
                    drop(c);
                    return Ok(room);
                }
                m
            }
            None => Arc::new(Mapped::new(&self.device, CHUNK)?),
        };
        if let Some((full, _)) = c.open.replace((next.clone(), bytes)) {
            c.used.push_back((self.frame.load(Relaxed), full));
        }
        Ok((next, 0))
    }

    pub(super) fn frame(&self) {
        let now = self.frame.fetch_add(1, Relaxed) + 1;
        let mut gone = Vec::new();
        let mut c = self.chunks.lock().unwrap_or_else(|e| e.into_inner());
        while c.used.front().is_some_and(|(since, _)| since + FRAMES <= now) {
            let Some((_, m)) = c.used.pop_front() else {
                drop(c);
                tracing::warn!("PC renderer: retired upload missing from the used queue");
                return;
            };
            if m.bytes == CHUNK && c.free.len() < KEPT { c.free.push(m) } else { gone.push(m) }
        }
        drop(c);
        // (Freed outside the lock.)
        drop(gone);
    }
}

type QueryKey = (usize, u32, i32);

#[derive(Default)]
struct QueryHeaps {
    entries: Map<QueryKey, (u64, ID3D12QueryHeap)>,
    /// Only heaps last used in earlier frames can be retired once all lists begun by this instant finish.
    checkpoint: Option<(u64, Instant)>,
}

impl QueryHeaps {
    const HIGH_WATER: usize = 64;

    /// Keep a heap discoverable (including by EndQuery and ResolveQueryData) until its last list has finished.
    fn retire(&mut self, now: u64, through: impl FnOnce(Instant) -> bool) -> Vec<ID3D12QueryHeap> {
        if self.entries.len() <= Self::HIGH_WATER {
            return Vec::new();
        }
        let (frame, when) = *self.checkpoint.get_or_insert_with(|| (now, Instant::now()));
        // Counted frames alone can advance after a timeout. Check even the oldest open or unsent lists.
        if now.saturating_sub(frame) < FRAMES || !through(when) {
            return Vec::new();
        }
        // A use in the checkpoint frame could have been after the checkpoint.
        let gone = self.entries.extract_if(|_, (last, _)| *last < frame).map(|(_, (_, heap))| heap).collect();
        self.checkpoint = (self.entries.len() > Self::HIGH_WATER).then(|| (now, Instant::now()));
        gone
    }
}

/// The card's queries.
#[derive(Default)]
pub(crate) struct Queries {
    /// For the title's heaps.
    theirs: Mutex<QueryHeaps>,
    /// The card's clock, which answers at once: places are used one after the other.
    clock: OnceLock<ID3D12QueryHeap>,
    asked: AtomicU32,
}

impl Queries {
    /// Places for the clock: far more than lists on their way have in them.
    const CLOCKS: u32 = 4096;

    fn clock(&self, device: &ID3D12Device) -> Result<(ID3D12QueryHeap, u32), String> {
        let heap = match self.clock.get() {
            Some(h) => h.clone(),
            None => {
                let desc = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: Self::CLOCKS, NodeMask: 0 };
                let mut h: Option<ID3D12QueryHeap> = None;
                // SAFETY: a plain creation.
                unsafe { device.CreateQueryHeap(&desc, &mut h) }.map_err(err("a heap for the clock"))?;
                let Some(h) = h else {
                    tracing::warn!("PC renderer: CreateQueryHeap returned no timestamp heap");
                    return Err("no heap for the clock".into());
                };
                self.clock.get_or_init(|| h).clone()
            }
        };
        Ok((heap, self.asked.fetch_add(1, Relaxed) % Self::CLOCKS))
    }
}

/// A query that has begun in the open list.
pub(super) struct Asking {
    heap: ID3D12QueryHeap,
    kind: D3D12_QUERY_TYPE,
    n: u32,
}

/// One end of a copy of texels.
enum Side {
    Ours(Arc<Tex>),
    File(FileTexture, FileDesc),
    /// A texture that lies in memory row by row: the engine's object, the address of the API's buffer, the texture's (levels, slices, planes).
    Rows(usize, u64, [u32; 3]),
}

#[derive(Clone, Copy)]
struct FileDesc {
    mips: u32,
    slices: u32,
    format: u32,
}

impl FileDesc {
    fn of(resource: &ID3D12Resource) -> Self {
        // SAFETY: a plain query of a live file texture. A streamed texture can have fewer levels than its title object.
        let d = unsafe { resource.GetDesc() };
        Self { mips: u32::from(d.MipLevels), slices: u32::from(d.DepthOrArraySize), format: d.Format.0 as u32 }
    }

    fn cached(resource: &ID3D12Resource, r: &Renderer, frame: u64) -> Self {
        // whole_file keeps each returned resource alive in Views::past for FRAMES. Never reuse a pointer
        // outside that interval or across renderers, and never keep a texture alive just for its dimensions.
        thread_local! {
            static FILES: [Cell<Option<(u64, usize, u64, FileDesc)>>; 8] = const { [const { Cell::new(None) }; 8] };
        }
        let address = resource.as_raw() as usize;
        // Sample both sides of whole_file, which may have waited for streaming.
        let now = r.views.now();
        FILES.with(|files| {
            let slot = &files[(address >> 6) % files.len()];
            let desc = match slot.get() {
                Some((id, at, last, desc)) if id == r.uploads.id && at == address && now.wrapping_sub(last) < super::super::views::FRAMES => desc,
                _ => Self::of(resource),
            };
            slot.set(Some((r.uploads.id, address, frame, desc)));
            desc
        })
    }
}

/// The source of a whole CopyResource is known before adopting a file texture.
/// All other writes, including row uploads, must preserve the parts they don't cover.
enum Use<'a> {
    Read,
    Write,
    Whole(&'a Tex),
}

impl Use<'_> {
    fn replaces(&self, to: &Tex) -> bool {
        matches!(self, Use::Whole(from) if whole_copy(to, from))
    }
}

fn whole_copy(to: &Tex, from: &Tex) -> bool {
    to.id != from.id && to.title == (Shape { flags: to.title.flags, format: to.title.format, ..from.title }) && family(to.format) == family(from.format)
}

/// A subresource or rows, as the card's copy takes them.
struct Spot<'a> {
    resource: &'a ID3D12Resource,
    rows: Option<D3D12_PLACED_SUBRESOURCE_FOOTPRINT>,
    part: u32,
}

impl Spot<'_> {
    fn api(&self) -> D3D12_TEXTURE_COPY_LOCATION {
        D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: borrowed from the side or buffer, which lives through CopyTextureRegion.
            pResource: unsafe { std::mem::transmute::<usize, ManuallyDrop<Option<ID3D12Resource>>>(self.resource.as_raw() as usize) },
            Type: if self.rows.is_some() { D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT } else { D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX },
            Anonymous: match self.rows {
                Some(f) => D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: f },
                None => D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: self.part },
            },
        }
    }
}

thread_local! {
    // Only empty storage is returned here. Each pair borrows from the current call's sides and Space.
    static SPOTS: Cell<Vec<(D3D12_TEXTURE_COPY_LOCATION, D3D12_TEXTURE_COPY_LOCATION)>> = const { Cell::new(Vec::new()) };
    // The first and the number of each run of a query object's answers, and the places of the textures to bring. Empty between calls too.
    static RUNS: Cell<Vec<(u32, u32)>> = const { Cell::new(Vec::new()) };
    static WANTED: Cell<Vec<usize>> = const { Cell::new(Vec::new()) };
}

/// Hands the storage of a scratch on, emptied.
fn give_back<T>(to: &'static std::thread::LocalKey<Cell<Vec<T>>>, mut scratch: Vec<T>) {
    scratch.clear();
    to.set(scratch);
}

/// The runs of queries that were asked, of which a byte says it for each. (The last run ends with one that was not, as in the engine.)
fn runs_asked(count: u32, asked: impl Fn(u32) -> bool, runs: &mut Vec<(u32, u32)>) {
    let mut from = 0;
    for i in 0..count {
        if !asked(i) {
            if i > from {
                runs.push((from, i - from));
            }
            from = i + 1;
        }
    }
}

/// Places in the engine's description of one end of a copy.
mod end {
    pub(super) const OBJECT: usize = 8;
    /// Of a buffer: where its bytes begin. Of bytes of the processor's: how many there are.
    pub(super) const FROM: usize = 0x10;
    pub(super) const SIZE: usize = 0x18;
    /// left, top, front, right, bottom, back.
    pub(super) const BOX: usize = 0x20;
    pub(super) const PART: usize = 0x38;
}

impl Side {
    /// (levels, slices, planes)
    fn shape(&self) -> [u32; 3] {
        match self {
            Side::Ours(t) => [t.title.mips.max(1), t.title.slices(), t.planes.max(1)],
            Side::File(_, d) => [d.mips, d.slices, 1],
            Side::Rows(_, _, s) => *s,
        }
    }
    fn resource(&self) -> Option<&ID3D12Resource> {
        match self {
            Side::Ours(t) => Some(&t.resource),
            Side::File(t, _) => Some(t.resource()),
            Side::Rows(..) => None,
        }
    }
    /// Bytes of a texel or block of a plane.
    fn texel(&self, plane: u32) -> Option<u32> {
        let format = match self {
            Side::Ours(t) => t.format,
            Side::File(_, d) => d.format,
            Side::Rows(..) => return None,
        };
        // (Of depth with a stencil: four bytes and one.)
        Some(match (format, plane) {
            (19 | 44, 0) => 4,
            (19 | 44, _) => 1,
            _ => unit(format),
        })
    }
}

/// Levels, slices and planes an engine's subresource number (all ones: everything) names of a texture of a shape: the first and how many.
fn parts(n: u32, [mips, slices, planes]: [u32; 3]) -> [[u32; 2]; 3] {
    if n == u32::MAX { [[0, mips], [0, slices], [0, planes]] } else { [[n % mips, 1], [n / mips % slices, 1], [n / (mips * slices) % planes, 1]] }
}

fn range([mips, slices, planes]: [[u32; 2]; 3]) -> Range {
    Range { mips, slices, planes }
}

/// Whether the engine's object is one of its textures.
unsafe fn is_texture(object: usize) -> bool {
    // SAFETY: the caller's: an engine's buffer or texture object.
    unsafe { get::<u16>(object + 0x10) & 0x1f80 == 0x980 }
}

/// Whether the engine's texture lies in memory row by row.
unsafe fn linear(object: usize) -> bool {
    // SAFETY: as above.
    let (how, kind) = unsafe { (get::<u16>(object + 0xe), get::<u8>(object + 0x10) >> 3 & 3) };
    (how == 0x100 || how >> 9 & 1 != 0) && matches!(kind, 1 | 2)
}

/// Where an object's bytes begin in the API's buffer.
pub(super) unsafe fn within(object: usize) -> u64 {
    // SAFETY: as above.
    unsafe { if get::<u16>(object + 0x10) & 0x2040 != 0 { u64::from(get::<u32>(object + 0x14)) } else { 0 } }
}

impl Recorder {
    /// Clears those of the context's targets `targets` has a bit for, and the depth and stencil, to the values the engine keeps with each
    /// texture.
    ///
    /// # Safety
    /// See [`Self::begin`].
    pub(crate) unsafe fn clear(&mut self, targets_of: u32, depth: bool, stencil: bool) {
        // SAFETY: the caller's; objects the engine has bound.
        unsafe {
            let of_depth = ctx!(self, at::DEPTH, usize);
            // (The engine clears a stencil only where there is one.)
            let stencil = stencil && of_depth != 0 && matches!(get::<u8>(get::<usize>(of_depth + 8) + 0x3f), 0x14 | 0x76);
            let depth = depth && of_depth != 0;
            let count = ctx!(self, at::TARGET_COUNT, u32).min(8);
            let selected = (0..count).filter(|i| targets_of >> i & 1 != 0).map(|i| ctx!(self, at::TARGETS + 8 * i as usize, usize)).filter(|&v| v != 0);
            let (mut stack, heap);
            let targets = if self.r.clear_scratch {
                stack = [0; 8];
                let mut used = 0;
                for view in selected {
                    stack[used] = view;
                    used += 1;
                }
                &stack[..used]
            } else {
                heap = selected.collect::<Vec<_>>();
                &heap[..]
            };
            if targets.is_empty() && !depth && !stencil || !self.begin() {
                return;
            }
            self.put(at::WORKED, 1u8);
            self.barriers();
            let r = self.shared();
            let Some(list) = self.list() else { return };
            if let Err(why) = self.bind_targets(&list) {
                r.why(&format!("a clear: {why}"));
                return;
            }
            self.mark(clock::CLEARS, || "clears".into());
            self.tracker.emit_transfer(&list);
            let value = |view: usize| {
                let texture = get::<usize>(view + 8);
                let tracker = get::<usize>(get::<usize>(r.engine.trackers) + 8 * usize::from(get::<u16>(texture + 0x12)) - 8);
                tracker + 0x84 + 0x60 * usize::from(get::<u16>(tracker + 0x80))
            };
            for &view in targets {
                match self.targets.get(&r.textures, view, false) {
                    Ok((_, t)) => list.ClearRenderTargetView(t.at, &get::<[f32; 4]>(value(view)), None),
                    Err(why) => r.why(&format!("a clear: {why}")),
                }
            }
            if depth || stencil {
                match self.targets.get(&r.textures, of_depth, true) {
                    Ok((_, t)) => {
                        // What a view only tests against is not cleared through it.
                        let writes = |plane: usize| t.bound.get(plane).is_some_and(|b| b.1 == Layout::Depth);
                        let mut what = D3D12_CLEAR_FLAGS(0);
                        what.0 |= if depth && writes(0) { D3D12_CLEAR_FLAG_DEPTH.0 } else { 0 };
                        what.0 |= if stencil && writes(1) { D3D12_CLEAR_FLAG_STENCIL.0 } else { 0 };
                        if depth && !writes(0) || stencil && t.bound.len() > 1 && !writes(1) {
                            r.counts.kept.fetch_add(1, Relaxed);
                        }
                        if what.0 != 0 {
                            let at = value(of_depth);
                            list.ClearDepthStencilView(t.at, what, get::<f32>(at), get::<u8>(at + 4), None::<&[RECT]>);
                        }
                    }
                    Err(why) => r.why(&format!("a clear: {why}")),
                }
            }
            self.worked = true;
            r.counts.clears.fetch_add(1, Relaxed);
            if !r.clear_scratch || listing::on() {
                let to: Vec<String> = self.bound.iter().map(|b| b.says()).collect();
                self.note(|| format!("clear targets {targets_of:b} depth {depth} stencil {stencil} TO [{}]", to.join(" ")));
            }
        }
    }

    /// Copies what the engine's description `from` names to what `to` names.
    ///
    /// # Safety
    /// See [`Self::begin`]; both are descriptions as the engine's copy function takes them.
    pub(crate) unsafe fn copy(&mut self, to: usize, from: usize) {
        // SAFETY: the caller's, all the way down.
        unsafe {
            if !self.begin() {
                return;
            }
            self.barriers();
            self.mark(clock::COPIES, || "copies".into());
            let r = self.shared();
            let of_processor = get::<i32>(from) == 1;
            let done = if of_processor && is_texture(get(to + end::OBJECT)) {
                self.rows_in(to, from)
            } else if of_processor {
                self.bytes_in(to, from)
            } else if is_texture(get(from + end::OBJECT)) {
                self.texels(to, from)
            } else {
                self.bytes(to, from)
            };
            match done {
                Ok(()) => r.counts.copies.fetch_add(1, Relaxed),
                Err(why) => return r.why(&format!("a copy: {why}")),
            };
            if listing::watches()
                && let Some(t) = r.textures.get(get::<usize>(to + end::OBJECT)).filter(|t| listing::watched(t.id))
            {
                tracing::info!("PC renderer: watched: tex{} copied into in frame {} (list {})", t.id, r.space.frames(), self.number);
            }
            if listing::on() {
                let of = |end: usize| {
                    let object = get::<usize>(end + end::OBJECT);
                    if of_processor && end == from {
                        "the processor's".to_owned()
                    } else {
                        r.textures.get(object).map_or_else(|| format!("{object:#x}"), |t| format!("tex{}", t.id))
                    }
                };
                let what = format!("copy {} <- {}", of(to), of(from));
                self.note(|| what);
            }
        }
    }

    /// Copies bytes from one title address to another.
    pub(crate) fn copy_bytes(&mut self, to: u64, from: u64, len: u64) -> Result<(), String> {
        let list = self.list().ok_or("no list for a buffer copy")?;
        let r = self.shared();
        let (mut to, mut from, mut len) = (r.space.title_address(to), r.space.title_address(from), len);
        self.reach("a copy", to, len);
        r.buffers.invalidate(to, len);
        self.reach("a copy", from, len);
        if let Some(touch) = self.touch() {
            touch.bytes(r.space.va(to), len, true);
            touch.bytes(r.space.va(from), len, false);
        }
        self.release_for_write(Some(&list));
        self.tracker.emit_transfer(&list);
        while len != 0 {
            let place = |a: u64| r.space.place_of_any(a).ok_or_else(|| "bytes outside the title's space".to_owned());
            let ((a, a_at), (b, b_at)) = (place(to)?, place(from)?);
            let run = r.space.run(to, len).min(r.space.run(from, len));
            // SAFETY: runs inside live buffers.
            unsafe { list.CopyBufferRegion(a, a_at, b, b_at, run) };
            self.worked = true;
            (to, from, len) = (to + run, from + run, len - run);
        }
        // (What reads them waits for the copy.)
        self.tracker.wait(Wait::COPIED);
        Ok(())
    }

    /// Rows of a texture of ours into the title's memory at `address`: the card's copy, once the memory is shown to it.
    /// (`shown`: whether it is.)
    fn rows_to(&self, list: &ID3D12GraphicsCommandList7, t: &Tex, part: u32, rows: Rows, shown: Result<bool, String>, late: Option<&mut Open>) -> Result<(), String> {
        let (r, Rows { address, bytes, footprint }) = (self.shared(), rows);
        match shown {
            Ok(true) => {}
            Ok(false) => return Err("rows for the processor lie where the card has memory of its own".into()),
            Err(why) => return Err(format!("rows for the processor: {why}")),
        }
        let (buffer, at) = r.space.place(address).ok_or("rows for the processor outside the space")?;
        if at % u64::from(D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT) != 0 || r.space.room(address) < bytes {
            return Err(format!("rows for the processor at a place no copy goes to: {:#x}", at % 4096));
        }
        let to = |resource: &ID3D12Resource, at| Spot { resource, rows: Some(D3D12_PLACED_SUBRESOURCE_FOOTPRINT { Offset: at, Footprint: footprint }), part: 0 }.api();
        let from = Spot { resource: &t.resource, rows: None, part };
        r.buffers.invalidate(address, bytes);
        let by_the_shelf = late.and_then(|late| Some((late, r.shelf.take(&r.device, bytes)?)));
        if let Some((late, (room, shelf, there))) = by_the_shelf {
            let (mut rows, mut row) = (0, 0);
            // SAFETY: a plain question about a live texture; it is at home; rows inside live buffers. (Between rows lies what is not ours to write.)
            unsafe {
                r.device.GetCopyableFootprints(&t.resource.GetDesc(), part, 1, 0, None, Some(&mut rows), Some(&mut row), None);
                list.CopyTextureRegion(&to(shelf, there), 0, 0, 0, &from.api(), None);
                let pitch = u64::from(footprint.RowPitch);
                let (count, len) = if row == pitch { (1, bytes) } else { (u64::from(rows), row) };
                (0..count).for_each(|n| late.list.CopyBufferRegion(buffer, at + n * pitch, shelf, there + n * pitch, len));
            }
            late.holds.push(room);
        } else {
            // SAFETY: a texture at home, rows inside a live buffer over the title's memory.
            unsafe { list.CopyTextureRegion(&to(buffer, at), 0, 0, 0, &from.api(), None) };
        }
        if super::super::textures::rows_watched() {
            tracing::info!("PC renderer: rows: frame {} tex{} {}x{} format {} at {address:#x}, {bytes} bytes", r.space.frames(), t.id, t.title.width, t.title.height, t.title.format);
        }
        r.textures.counts.rows.fetch_add(1, Relaxed);
        r.textures.counts.row_bytes.fetch_add(bytes, Relaxed);
        Ok(())
    }

    /// What the frame's lists wrote into textures that the title's processor reads in place is there for it when the frame is through. (Those of
    /// which it does not know where they lie stay as they are: `Textures::choose`.)
    ///
    /// # Safety
    /// See [`Self::begin`].
    pub(crate) unsafe fn rows_in_place(&mut self) {
        // (What the open list wrote counts too: this goes behind it.)
        let own = self.tracker.written();
        self.r.textures.wrote(own);
        self.r.textures.choose();
        // SAFETY: the caller's.
        if !self.r.textures.has_written() || !unsafe { self.begin() } {
            return;
        }
        let mut written = self.r.textures.written();
        if overlap::live() && !listing::on() {
            // (Those go first as well as in front: two may lie in the same memory, and these were written before.)
            let [mut ahead, at_the_end] = overlap::at_an_end(written);
            if !ahead.is_empty() {
                self.end();
                // SAFETY: as above.
                if unsafe { self.begin() } {
                    // SAFETY: as above.
                    unsafe { self.barriers() };
                    self.put_all_in_place(&ahead);
                    self.end();
                    ahead.clear();
                }
                // SAFETY: as above.
                if at_the_end.is_empty() && ahead.is_empty() || !unsafe { self.begin() } {
                    return;
                }
            }
            ahead.extend(at_the_end);
            written = ahead;
        }
        // SAFETY: as above.
        unsafe { self.barriers() };
        self.put_all_in_place(&written);
    }

    /// These textures go to where the title's processor reads them, in the open list.
    fn put_all_in_place(&mut self, written: &[Arc<Tex>]) {
        let Some(list) = self.list() else { return };
        written.iter().for_each(|t| self.tracker.visit(t, Range::whole(t)));
        if let Some(touch) = self.touch() {
            written.iter().for_each(|t| touch.reads(t.id, By::Copy));
        }
        self.mark(clock::ROWS, || "rows for the title's processor".into());
        self.release_for_write(Some(&list));
        let scoped = optimized();
        // emit() would mark the whole list opaque even with a scoped wait after the copies.
        if scoped {
            self.tracker.emit_transfer(&list);
        } else {
            self.tracker.emit(&list);
        }
        for t in written {
            self.worked |= self.put_in_place(&list, t, None);
            self.tracker.after_visit(t, Range::whole(t));
        }
        // visit/after_visit cover texture layouts. Only the buffer writes by CopyTextureRegion remain.
        if scoped {
            self.tracker.wait(Wait::COPIED);
        } else {
            self.tracker.memory();
        }
    }

    /// The same for what a list of a compute queue wrote, at its end. (The frame's end is on the other queue, which this one need not have come to
    /// by then.) The list only puts it aside; another one takes it from there, behind the word that others wait for ([`super::super::shelf`]).
    pub(super) fn bring_rows(&mut self, open: &mut Open, read: &[Arc<Tex>]) -> Option<Open> {
        let r = self.shared();
        let mut wanted = WANTED.take();
        for (i, t) in read.iter().enumerate() {
            if t.in_place.as_ref().is_some_and(|p| p.wanted()) {
                wanted.push(i);
            } else {
                r.textures.left_out(t, COMPUTE);
            }
        }
        if wanted.is_empty() {
            WANTED.set(wanted);
            return None;
        }
        // close() has taken this compute list out of self.open. The late list is fresh.
        self.release_cbvs(Some(&open.list), 1);
        let mark = |open: &mut Open| {
            trail::kind(open, clock::ROWS);
            if let Some(clock) = clock::running() {
                clock.mark(open, clock::ROWS, || "rows for the title's processor".into());
            }
        };
        mark(open);
        // (A frame that is written down has everything in its lists.)
        let mut late = if shelf::on() && !listing::on() { r.lists.open(true).inspect_err(|why| r.why(why)).ok() } else { None };
        if let Some(late) = &mut late {
            late.name = listing::number();
            work::begins(late);
            super::super::rays::barrier(&late.list);
            mark(late);
        }
        for &i in &wanted {
            self.put_in_place(&open.list, &read[i], late.as_mut());
        }
        give_back(&WANTED, wanted);
        let mut late = late?;
        let empty = late.holds.is_empty();
        if !empty && let Some(clock) = clock::running() {
            clock.close(&mut late);
        }
        work::ends(&late);
        trail::ends(&late);
        // SAFETY: a list of ours, recorded on this thread.
        match unsafe { late.list.Close() } {
            Ok(()) if !empty => return Some(late),
            Ok(()) => {}
            Err(e) => r.why(&format!("a list of rows that does not close: {e}")),
        }
        r.lists.waste(late);
        None
    }

    /// One of those, in a list that has it at home. Whether a copy was recorded. (`late`: the list that carries it on, if that one need not.)
    pub(super) fn put_in_place(&self, list: &ID3D12GraphicsCommandList7, t: &Arc<Tex>, late: Option<&mut Open>) -> bool {
        // (One given up since it was written: nobody reads it there.)
        let Some(p) = t.in_place.as_ref().filter(|p| !p.given_up()) else { return false };
        let shown = p.show(&self.r.space);
        // A buffer of the card's lay there until now, and lists that still run may read it. (That memory goes between two frames, so what an
        // asynchronous list wrote is not looked for again before the next frame's end either.) Not every texture is written each frame: one that was
        // written once would never get there.
        if shown == Ok(false) && p.waits() {
            self.r.textures.counts.rows_later.fetch_add(1, Relaxed);
            self.r.textures.wrote(vec![t.clone()]);
            return false;
        }
        // (What goes behind a word may come after what a later list of another queue brings: one that is written again in a frame goes with its list.)
        let [often, overtaken] = p.again(self.r.space.frames() + 1, late.is_some());
        let late = late.filter(|_| !often);
        if let Err(why) = self.rows_to(list, t, 0, p.rows, shown, late) {
            self.r.why_of(why.split(':').next().unwrap_or(&why), || format!("{why}: {:?} at {:#x}", t.title, p.rows.address));
            return false;
        }
        self.r.textures.brought(t, if self.compute_queue { COMPUTE } else { GRAPHICS });
        if overtaken {
            self.r.shelf.twice.fetch_add(1, Relaxed);
            self.r.textures.once_more(t);
        }
        true
    }

    /// A level of a slice of a texture of ours for an item of the engine's, which its processor reads from: rows at its pitch.
    ///
    /// # Safety
    /// As [`Self::copy_item`].
    unsafe fn rows_of_item(&mut self, item: usize, t: &Arc<Tex>) -> Result<(), String> {
        // SAFETY: the caller's.
        let (to, level, slice, pitch) = unsafe { (get::<u64>(item + 0x18), get::<u32>(item + 0x40), get::<u32>(item + 0x44), get::<u32>(item + 0x58)) };
        let side = Side::Ours(t.clone());
        let [mips, slices, _] = side.shape();
        if level >= mips || slice >= slices {
            return Err(format!("level {level} of slice {slice} of a texture that has {mips} and {slices}"));
        }
        let (mut at, mut rows) = (D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(), 0);
        // SAFETY: plain questions about a live texture.
        unsafe {
            let mut device: Option<ID3D12Device> = None;
            t.resource.GetDevice(&mut device).map_err(err("a texture's device"))?;
            let device = device.ok_or("a texture without a device")?;
            device.GetCopyableFootprints(&t.resource.GetDesc(), level + slice * mips, 1, 0, Some(&mut at), Some(&mut rows), None, None);
        }
        if pitch < at.Footprint.RowPitch || !pitch.is_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT) {
            return Err(format!("rows {pitch} bytes apart, of {}", at.Footprint.RowPitch));
        }
        at.Footprint.RowPitch = pitch;
        let sides = [(&side, [[level, 1], [slice, 1], [0, 1]])];
        let list = self.visit(&sides)?;
        let bytes = u64::from(pitch) * u64::from(rows);
        // (Whose memory that is, or until when, nobody says.)
        let shown = self.shared().space.show(to, bytes, Wants::Always("rows for the processor"));
        self.release_for_write(Some(&list));
        let done = self.rows_to(&list, t, level + slice * mips, Rows { address: to, bytes, footprint: at.Footprint }, shown, None);
        self.leave(&sides);
        self.worked = true;
        if done.is_ok() {
            crate::player::photos::rows_go_to(to, pitch, rows);
        }
        done
    }

    /// The copy of one item of the engine's, for its processor: bytes to an address, from an object of its. (It copies the memory. What the card wrote
    /// into a texture is not there, but in ours.)
    ///
    /// # Safety
    /// See [`Self::begin`]; `item` is one of the engine's.
    pub(crate) unsafe fn copy_item(&mut self, item: usize) {
        // SAFETY: the caller's; the engine's own function for the address of its object.
        unsafe {
            let to = get::<u64>(item + 0x50);
            if to == 0 || !self.begin_apart(false) {
                return;
            }
            self.barriers();
            self.mark(clock::COPIES, || "copies".into());
            let object = get::<usize>(item + 0x30);
            let api = get::<usize>(object + 0x20);
            let done = match self.shared().textures.get(api) {
                Some(t) => self.rows_of_item(item, &t),
                // (Nothing was drawn into it so far.)
                None if self.r.draws(api) => return,
                None => self.copy_bytes(to, (self.r.engine.address_of)(object), u64::from(get::<u32>(item + 0x24))),
            };
            match done {
                Ok(()) => _ = self.r.counts.copies.fetch_add(1, Relaxed),
                Err(why) => self.r.why(&format!("a copy: {why}")),
            }
        }
    }

    /// The bytes of a buffer that has memory of the card's, for the engine's processor: they are in its memory once this list is through
    /// ([`super::super::rings`]).
    ///
    /// # Safety
    /// See [`Self::begin`].
    pub(crate) unsafe fn bytes_back(&mut self, object: usize, address: u64, len: u64) {
        // SAFETY: the caller's; the place is ours until the list is through, and the bytes lie in one live buffer or the copy is left out.
        unsafe {
            if !self.begin() {
                return;
            }
            self.barriers();
            let r = self.shared();
            let whole = r.space.run(address, len) >= len;
            let Some((from, at)) = r.space.place_of_any(address).filter(|_| whole) else { return r.why("a ring's buffer in pieces") };
            let Some(open) = self.open.as_ref().or_else(missing_list) else { return };
            let Some((to, place)) = rings::place(&r.device, open.number, object, address, len) else { return };
            let list = open.list.clone();
            if let Some(touch) = self.touch() {
                touch.bytes(r.space.va(address), len, false);
            }
            // (Programs or a copy wrote it. The engine does not say that a copy reads it: it knows of none.)
            const WROTE: [u32; 2] = [
                (D3D12_BARRIER_SYNC_ALL_SHADING.0 | D3D12_BARRIER_SYNC_COPY.0) as u32,
                (D3D12_BARRIER_ACCESS_UNORDERED_ACCESS.0 | D3D12_BARRIER_ACCESS_COPY_DEST.0) as u32,
            ];
            const READS: [u32; 2] = [D3D12_BARRIER_SYNC_COPY.0 as u32, D3D12_BARRIER_ACCESS_COPY_SOURCE.0 as u32];
            self.tracker.wait(Wait::of([WROTE[0], READS[0]], [WROTE[1], READS[1]]).unwrap_or(Wait::FULL));
            self.tracker.emit_said(&list);
            self.release_for_write(Some(&list));
            list.CopyBufferRegion(to, place, from, at, len);
            self.worked = true;
            self.tracker.wait(Wait::COPIED);
            self.note(|| format!("{len:#x} bytes at {address:#x} come back for the processor"));
        }
    }

    /// The title address of a buffer object's bytes, and how many it has.
    unsafe fn buffer_of(&self, object: usize) -> Result<(u64, u64), String> {
        // SAFETY: the caller's.
        unsafe {
            let bytes = u64::from(get::<u16>(object + 0xc) & 0xfff) * u64::from(get::<u32>(object + 8));
            match resources::what(get(object + 0x20)) {
                Some(What::Buffer { address, .. }) => Ok((address + within(object), bytes)),
                _ => Err("a buffer without a resource".into()),
            }
        }
    }

    unsafe fn bytes(&mut self, to: usize, from: usize) -> Result<(), String> {
        // SAFETY: the caller's.
        unsafe {
            let (a, a_len) = self.buffer_of(get(to + end::OBJECT))?;
            let (b, b_len) = self.buffer_of(get(from + end::OBJECT))?;
            let (a_at, b_at, size) = (get::<u64>(to + end::FROM), get::<u64>(from + end::FROM), get::<u64>(from + end::SIZE));
            let size = if size == u64::MAX { a_len.saturating_sub(a_at).min(b_len.saturating_sub(b_at)) } else { size };
            if !self.begin_apart(false) {
                return Err("no list to be had".into());
            }
            self.copy_bytes(a + a_at, b + b_at, size)
        }
    }

    /// Bytes of the processor's into a buffer.
    unsafe fn bytes_in(&mut self, to: usize, from: usize) -> Result<(), String> {
        let list = self.list().ok_or("no list for a buffer update")?;
        // SAFETY: the caller's; the processor's bytes are there for the call.
        unsafe {
            let (address, _) = self.buffer_of(get(to + end::OBJECT))?;
            let (mut address, mut len) = (address + get::<u64>(to + end::FROM), get::<u64>(from + end::FROM));
            let r = self.shared();
            let (m, mut at) = r.uploads.take(len, 16)?;
            std::ptr::copy_nonoverlapping(get::<*const u8>(from + end::OBJECT), (m.cpu + at as usize) as *mut u8, len as usize);
            self.reach("an update", address, len);
            r.buffers.invalidate(address, len);
            if let Some(touch) = self.touch() {
                touch.bytes(r.space.va(address), len, true);
            }
            self.release_for_write(Some(&list));
            self.tracker.emit_transfer(&list);
            while len != 0 {
                let (buffer, place) = r.space.place_of_any(address).ok_or("bytes outside the title's space")?;
                let run = len.min(r.space.room(address));
                list.CopyBufferRegion(buffer, place, &m.resource, at, run);
                self.worked = true;
                (address, at, len) = (address + run, at + run, len - run);
            }
            self.tracker.wait(Wait::COPIED);
            Ok(())
        }
    }

    /// What the end of a frame may copy in place of this depth buffer, which the next frame begins to write at once. When the list is recorded nobody
    /// knows whether it belongs to an end: so the copy is recorded from both, and [`overlap::End::sorts_out`] says which one runs.
    fn stand_in(&mut self, from: &Side) -> Option<StandIn> {
        let Side::Ours(t) = from else { return None };
        if !t.depth() || self.compute_queue || !overlap::live() || !stands_in() || self.touch().is_none() {
            return None;
        }
        let twin = self.known.1.twin(t.id, overlap::COPIES).filter(|twin| !twin.late).cloned()?;
        StandIn::new(twin, self.shared().uploads.take(8, 8).ok()?)
    }

    /// Rows of the processor's into a texture.
    unsafe fn rows_in(&mut self, to: usize, from: usize) -> Result<(), String> {
        // SAFETY: the caller's; the processor's rows are there for the call.
        unsafe {
            let object = get::<usize>(to + end::OBJECT);
            let to_side = self.side(object, Use::Write)?;
            let [left, top, front, right, bottom, back] = get::<[u32; 6]>(to + end::BOX);
            let n = get::<u32>(to + end::PART);
            let format = pc_format(u32::from(get::<u8>(object + 0x3f)));
            let block = if compressed(format) { 4 } else { 1 };
            let row = u64::from(get::<u32>(from + end::SIZE));
            let (width, rows, layers) = (right.wrapping_sub(left), bottom.wrapping_sub(top).div_ceil(block), back.wrapping_sub(front));
            if row == 0 || width == 0 || rows == 0 || layers == 0 {
                return Ok(());
            }
            let pitch = row.next_multiple_of(256);
            let r = self.shared();
            let (m, at) = r.uploads.take(pitch * u64::from(rows) * u64::from(layers), 512)?;
            let source = get::<usize>(from + end::OBJECT);
            for i in 0..u64::from(rows) * u64::from(layers) {
                std::ptr::copy_nonoverlapping((source + (i * row) as usize) as *const u8, (m.cpu + (at + i * pitch) as usize) as *mut u8, row as usize);
            }
            let rows = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: at,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                    Format: DXGI_FORMAT(format as i32),
                    Width: width.next_multiple_of(block),
                    Height: (bottom - top).next_multiple_of(block),
                    Depth: layers,
                    RowPitch: pitch as u32,
                },
            };
            let from_spot = Spot { resource: &m.resource, rows: Some(rows), part: 0 };
            let part = parts(n, to_side.shape()).map(|[first, _]| [first, 1]);
            self.fits(&to_side, part[2][0], &from_spot)?;
            let to_spot = self.spot(&to_side, part.map(|p| p[0]), true)?.api();
            let list = self.visit(&[(&to_side, part)])?;
            if matches!(to_side, Side::Rows(..)) {
                self.release_for_write(Some(&list));
            }
            list.CopyTextureRegion(&to_spot, left, top, front, &from_spot.api(), None);
            self.wrote(&to_side);
            self.leave(&[(&to_side, part)]);
            Ok(())
        }
    }

    /// Texels of one texture into another.
    unsafe fn texels(&mut self, to: usize, from: usize) -> Result<(), String> {
        // SAFETY: the caller's.
        unsafe {
            let from_side = self.side(get(from + end::OBJECT), Use::Read)?;
            // Shaders writing into this texture may not have a preceding engine barrier (see `waits_for_blocks`).
            if matches!(&from_side, Side::Ours(t) if t.title.flags & UNORDERED != 0) {
                self.tracker.memory();
            }
            let (n_to, n_from) = (get::<u32>(to + end::PART), get::<u32>(from + end::PART));
            let all = n_to == u32::MAX || n_from == u32::MAX;
            let usage = match &from_side {
                Side::Ours(t) if all && self.r.copy_overwrite => Use::Whole(t),
                _ => Use::Write,
            };
            let to_side = self.side(get(to + end::OBJECT), usage)?;
            if all
                && let (Side::Ours(a), Side::Ours(b)) = (&to_side, &from_side)
                && whole_copy(a, b)
            {
                let whole = |s: &Side| parts(u32::MAX, s.shape());
                let sides = [(&to_side, whole(&to_side)), (&from_side, whole(&from_side))];
                let stands = self.stand_in(&from_side);
                let list = self.visit_for(&sides, stands.as_ref())?;
                StandIn::copies(stands.as_ref(), &list, |other| list.CopyResource(&a.resource, other.unwrap_or(&b.resource)));
                self.wrote(&to_side);
                self.leave(&sides);
                return Ok(());
            }
            let [x, y] = get::<[u32; 2]>(to + end::BOX);
            let b = get::<[u32; 6]>(from + end::BOX);
            let cut = (b[0] != b[3] || b[1] != b[4] || b[2] != b[5]).then_some(D3D12_BOX { left: b[0], top: b[1], front: b[2], right: b[3], bottom: b[4], back: b[5] });
            let (into, of) = (parts(n_to, to_side.shape()), parts(n_from, from_side.shape()));
            // As many as both have, from the first each names.
            let counts: [u32; 3] = std::array::from_fn(|i| into[i][1].min(of[i][1]));
            let (into, of) = ([0, 1, 2].map(|i| [into[i][0], counts[i]]), [0, 1, 2].map(|i| [of[i][0], counts[i]]));
            let sides = [(&to_side, into), (&from_side, of)];
            let reuse = optimized();
            let mut spots = if reuse { SPOTS.take() } else { Vec::new() };
            // The opt-out retains an owning COM reference to each endpoint until the copy is recorded.
            let mut owners = Vec::new();
            for p in 0..counts[2] {
                for s in 0..counts[1] {
                    for m in 0..counts[0] {
                        let a = self.spot(&to_side, [into[0][0] + m, into[1][0] + s, into[2][0] + p], true)?;
                        let b = self.spot(&from_side, [of[0][0] + m, of[1][0] + s, of[2][0] + p], false)?;
                        self.fits(&to_side, into[2][0] + p, &b)?;
                        self.fits(&from_side, of[2][0] + p, &a)?;
                        if let (Some(x), Some(y)) = (to_side.texel(into[2][0] + p), from_side.texel(of[2][0] + p))
                            && x != y
                        {
                            return Err(format!("texels of {y} bytes into some of {x}"));
                        }
                        if !reuse {
                            owners.push((a.resource.clone(), b.resource.clone()));
                        }
                        spots.push((a.api(), b.api()));
                    }
                }
            }
            // (Depth and textures of several samples are copied whole.)
            let whole_only = [&to_side, &from_side].iter().any(|s| matches!(s, Side::Ours(t) if t.depth() || t.title.samples > 1));
            let cut = match cut {
                Some(c) if whole_only => {
                    let Side::Ours(t) = &from_side else { return Err("part of a depth texture from memory".into()) };
                    let m = of[0][0];
                    let whole = [c.left, c.top, x, y] == [0; 4] && u64::from(c.right) >= (t.title.width >> m).max(1) && c.bottom >= (t.title.height >> m).max(1);
                    if !whole {
                        return Err("part of a depth texture, or of one with samples".into());
                    }
                    None
                }
                cut => cut,
            };
            let stands = self.stand_in(&from_side);
            let list = self.visit_for(&sides, stands.as_ref())?;
            if matches!(to_side, Side::Rows(..)) {
                self.release_for_write(Some(&list));
            }
            StandIn::copies(stands.as_ref(), &list, |other| {
                for (a, b) in &spots {
                    let instead = other.map(|resource| Spot { resource, rows: None, part: b.Anonymous.SubresourceIndex }.api());
                    list.CopyTextureRegion(a, x, y, 0, instead.as_ref().unwrap_or(b), cut.as_ref().map(std::ptr::from_ref));
                }
            });
            if reuse {
                give_back(&SPOTS, spots);
            }
            self.wrote(&to_side);
            self.leave(&sides);
            Ok(())
        }
    }

    /// A new texture of ours begins as the one of the files that it takes the place of.
    fn filled_from(&mut self, new: &Arc<Tex>, file: &ID3D12Resource, usage: Use<'_>) -> Result<(), String> {
        // SAFETY: plain queries of live textures.
        let (a, b) = unsafe { (new.resource.GetDesc(), file.GetDesc()) };
        let shape = |d: &D3D12_RESOURCE_DESC| (d.Dimension, d.Width, d.Height, d.DepthOrArraySize, d.MipLevels);
        if shape(&a) != shape(&b) || family(new.format) != family(b.Format.0 as u32) {
            self.r.why("a texture of the files' that is copied into, of another shape than its object");
            return Ok(());
        }
        // Keep file validation, view replacement and the actual copy's tracking. Only the
        // redundant initialization goes away, and only under the exact CopyResource predicate.
        if usage.replaces(new) {
            return Ok(());
        }
        let side = Side::Ours(new.clone());
        let sides = [(&side, parts(u32::MAX, side.shape()))];
        let list = self.visit(&sides)?;
        // SAFETY: two textures of one shape; whoever gave the file's keeps it until the list has run.
        unsafe { list.CopyResource(&new.resource, file) };
        self.wrote(&side);
        self.leave(&sides);
        Ok(())
    }

    /// What an engine's texture is for a copy.
    unsafe fn side(&mut self, object: usize, usage: Use<'_>) -> Result<Side, String> {
        // SAFETY: the caller's.
        unsafe {
            let api = get::<usize>(object + 0x20);
            let r = self.shared();
            if linear(object) {
                let Some(What::Buffer { address, .. }) = resources::what(api) else { return Err("rows of a texture without a buffer".into()) };
                let slices = if get::<u8>(object + 0x3e) == 3 { 1 } else { u32::from(get::<u16>(object + 0x3c)) };
                let planes = if matches!(get::<u8>(object + 0x3f), 0x14 | 0x76) { 2 } else { 1 };
                return Ok(Side::Rows(object, address, [u32::from(get::<u8>(object + 0x42)).max(1), slices.max(1), planes]));
            }
            if let Some(t) = r.textures.get(api) {
                return Ok(Side::Ours(t));
            }
            let Some(What::Texture { desc, address }) = resources::what(api) else { return Err("a texture that is none".into()) };
            let shape = Shape::of(&desc);
            // (One of the files' has a handle where others have an address.)
            let handle = Some(address).filter(|&a| files::is_handle(a));
            if !matches!(usage, Use::Read) || shape.drawn() {
                let t = r.textures.of(api, &desc).ok_or("a texture that could not be made")?;
                if !shape.drawn() {
                    // From now on it is what we copy into it, not what the game's files say; and what is not copied into stays as they say.
                    let file = match handle {
                        Some(h) => r.views.whole_file(h),
                        // (One nobody has looked at yet is filled by copies alone.)
                        None => r.views.whole_in_memory(address, &desc, true),
                    };
                    if let Some(file) = file {
                        self.filled_from(&t, file.resource(), usage)?;
                    }
                    r.textures.copied(address, api);
                    r.views.became_ours(api, address);
                    r.textures.counts.taken_over.fetch_add(1, Relaxed);
                }
                return Ok(Side::Ours(t));
            }
            let frame = r.views.now();
            let t = match handle {
                Some(h) => r.views.whole_file(h).ok_or("a texture of the files' that is not there")?,
                None => r.views.whole_in_memory(address, &desc, false).ok_or("a texture in memory that is not there")?,
            };
            let mut d = if optimized() { FileDesc::cached(t.resource(), r, frame) } else { FileDesc::of(t.resource()) };
            if shape.volume() {
                d.slices = 1;
            }
            Ok(Side::File(t, d))
        }
    }

    /// A level, slice and plane of a side.
    unsafe fn spot<'a>(&'a self, side: &'a Side, [mip, slice, plane]: [u32; 3], destination: bool) -> Result<Spot<'a>, String> {
        let [mips, slices, _] = side.shape();
        let Side::Rows(object, address, _) = side else {
            let Some(resource) = side.resource() else {
                tracing::warn!("PC renderer: texture copy endpoint has no resource");
                return Err("missing texture copy resource".into());
            };
            return Ok(Spot { resource, rows: None, part: mip + mips * (slice + slices * plane) });
        };
        // As the engine lays it out: the resource, the kind, the offset, the format, width, height, depth and the rows' pitch.
        let whole = [0u16, 0, 0xf000];
        let mut said = [0u64; 6];
        (self.r.engine.location)(&raw mut said, &raw const whole, mip, slice, plane, *object);
        let half = |i: usize| (said[i / 2] >> (32 * (i % 2))) as u32;
        if half(2) != 1 {
            return Err("rows the engine does not lay out".into());
        }
        let format = pc_format(half(6));
        let block = if compressed(format) { 4 } else { 1 };
        let [width, height, depth, pitch] = [half(7).max(1).next_multiple_of(block), half(8).max(1).next_multiple_of(block), half(9).max(1), half(10)];
        let at = address + said[2];
        let bytes = u64::from(pitch) * u64::from(height / block) * u64::from(depth);
        self.reach("rows of a texture", at, bytes);
        let (buffer, offset) = self.r.space.place_of_any(at).ok_or("rows outside the title's space")?;
        // CopyTextureRegion can target a linear subresource in a buffer, including
        // a nonzero mip offset. Cover the full pitched footprint, even for a box.
        if destination {
            self.r.buffers.invalidate(at, bytes);
        }
        Ok(Spot {
            resource: buffer,
            rows: Some(D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: offset,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: DXGI_FORMAT(format as i32), Width: width, Height: height, Depth: depth, RowPitch: pitch },
            }),
            part: 0,
        })
    }

    /// Whether rows have the texels of a side's plane.
    fn fits(&self, side: &Side, plane: u32, other: &Spot) -> Result<(), String> {
        let (Some(bytes), Some(rows)) = (side.texel(plane), &other.rows) else { return Ok(()) };
        let format = rows.Footprint.Format.0 as u32;
        if unit(format) == bytes { Ok(()) } else { Err(format!("rows of format {format} for texels of {bytes} bytes")) }
    }

    /// Brings the parts of our textures home for a copy; the list to record it in.
    fn visit(&mut self, sides: &[(&Side, [[u32; 2]; 3])]) -> Result<ID3D12GraphicsCommandList7, &'static str> {
        self.visit_for(sides, None)
    }

    /// The same for a copy from the second side into the first, which `stands` in for.
    fn visit_for(&mut self, sides: &[(&Side, [[u32; 2]; 3])], stands: Option<&StandIn>) -> Result<ID3D12GraphicsCommandList7, &'static str> {
        let list = self.list().ok_or("no list for a texture copy")?;
        let alone = self.compute_queue;
        for (n, (side, part)) in sides.iter().enumerate() {
            if let Side::Ours(t) = side {
                self.tracker.visit(t, range(*part));
                let Some(touch) = self.touch() else { continue };
                match stands.filter(|_| n == 1) {
                    Some(s) => touch.instead.push(s.instead(t)),
                    // (Whoever keeps the next frame waiting is told by this what could stand in for it.)
                    None if n == 1 && t.depth() && !alone && stands_in() => touch.reads(t.id, By::View(overlap::COPIES)),
                    None => touch.reads(t.id, By::Copy),
                }
            }
        }
        self.tracker.emit_transfer(&list);
        Ok(list)
    }

    fn wrote(&mut self, side: &Side) {
        if let Side::Ours(t) = side {
            self.tracker.wrote(t);
            if let Some(touch) = self.touch() {
                touch.writes.push(t.id);
            }
        }
    }

    fn leave(&mut self, sides: &[(&Side, [[u32; 2]; 3])]) {
        for (side, part) in sides {
            if let Side::Ours(t) = side {
                self.tracker.after_visit(t, range(*part));
            }
        }
        // (What reads it waits for the copy.)
        self.tracker.wait(Wait::COPIED);
        self.worked = true;
    }

    /// Our heap for a query object of the engine's, and the kind of its queries.
    unsafe fn query_heap(&self, q: usize) -> Result<(ID3D12QueryHeap, D3D12_QUERY_TYPE), String> {
        // SAFETY: the caller's.
        let (theirs, count, kind) = unsafe { (get::<usize>(q + 0x58), get::<u32>(q + 8), get::<i32>(q + 0x68)) };
        let key = (theirs, count, kind);
        let lock = || self.r.queries.theirs.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = lock();
        let entry = if let Some(entry) = all.entries.get_mut(&key) {
            entry
        } else {
            drop(all);
            let desc = D3D12_QUERY_HEAP_DESC {
                Type: match D3D12_QUERY_TYPE(kind) {
                    D3D12_QUERY_TYPE_OCCLUSION | D3D12_QUERY_TYPE_BINARY_OCCLUSION => D3D12_QUERY_HEAP_TYPE_OCCLUSION,
                    D3D12_QUERY_TYPE_TIMESTAMP => D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
                    _ => return Err(format!("queries of kind {kind}")),
                },
                Count: count,
                NodeMask: 0,
            };
            let mut h: Option<ID3D12QueryHeap> = None;
            // SAFETY: a plain creation.
            unsafe { self.r.device.CreateQueryHeap(&desc, &mut h) }.map_err(err("a heap for queries"))?;
            let h = h.ok_or("no heap for queries")?;
            all = lock();
            all.entries.entry(key).or_insert((0, h))
        };
        let h = entry.1.clone();
        if optimized() {
            let now = self.r.space.frames();
            entry.0 = now;
            let gone = all.retire(now, |when| self.r.lists.through(when));
            drop(all);
            drop(gone);
        }
        Ok((h, D3D12_QUERY_TYPE(kind)))
    }

    /// Query `i` of the engine's query object `q` begins (one of time has no beginning).
    ///
    /// # Safety
    /// See [`Self::begin`]; `q` is a query object of the engine's.
    pub(crate) unsafe fn begin_query(&mut self, q: usize, i: u32) {
        // SAFETY: the caller's; the engine's own function for the place of a query.
        unsafe {
            if get::<u8>(q + 0x3a) == 2 {
                return;
            }
            let n = (self.r.engine.query_begins)(get(q + 0x40), i, self.ctx + at::QUERIES);
            self.query_begins_at(q, n);
        }
    }

    /// A query of `q` begins at place `n` of its heap.
    ///
    /// # Safety
    /// As [`Self::begin_query`].
    pub(crate) unsafe fn query_begins_at(&mut self, q: usize, n: u32) {
        // SAFETY: the caller's.
        unsafe {
            if !self.begin() {
                return;
            }
            match self.query_heap(q) {
                Ok((heap, kind)) => {
                    let Some(list) = commands(&self.open, None) else { return };
                    list.BeginQuery(&heap, kind, n);
                    self.asking.push(Asking { heap, kind, n });
                    self.worked = true;
                }
                Err(why) => self.r.why(&why),
            }
        }
    }

    /// The query of `q` at place `n` ends.
    ///
    /// # Safety
    /// As [`Self::begin_query`].
    pub(crate) unsafe fn query_ends_at(&mut self, q: usize, n: u32) {
        // SAFETY: the caller's.
        unsafe {
            // Timestamp queries have no BeginQuery. Open their list before the heap's last use is stamped.
            if get::<i32>(q + 0x68) == D3D12_QUERY_TYPE_TIMESTAMP.0 && !self.begin() {
                return;
            }
            match self.query_heap(q) {
                Ok((heap, kind)) => match self.asking.iter().position(|a| a.n == n && a.heap == heap) {
                    Some(k) => {
                        let Some(list) = commands(&self.open, None) else { return };
                        self.asking.swap_remove(k);
                        list.EndQuery(&heap, kind, n);
                    }
                    None if kind == D3D12_QUERY_TYPE_TIMESTAMP => {
                        let Some(list) = commands(&self.open, None) else { return };
                        list.EndQuery(&heap, kind, n);
                        self.worked = true;
                    }
                    None => self.r.why("a query that ended in another list than it began in"),
                },
                Err(why) => self.r.why(&why),
            }
        }
    }

    /// It ends.
    ///
    /// # Safety
    /// As [`Self::begin_query`]; it is none of time (the engine writes those itself).
    pub(crate) unsafe fn end_query(&mut self, q: usize, i: u32) {
        // SAFETY: as above.
        unsafe {
            let n = (self.r.engine.query_ends)(get(q + 0x40), i, self.ctx + at::QUERIES);
            self.query_ends_at(q, n);
            (self.r.engine.query_ended)(ctx!(self, at::SEGMENT, usize), self.ctx + at::SEGMENT_ROOM, i);
        }
    }

    /// The card writes what its clock says to place `i` of the query object `q`, which is one of time.
    ///
    /// # Safety
    /// As [`Self::begin_query`].
    pub(crate) unsafe fn end_time(&mut self, q: usize, i: u32) {
        /// Where such an object has its answers.
        const ANSWERS: usize = 0x58;
        // SAFETY: the caller's; the engine's own function that notes who was asked.
        unsafe {
            let to = get::<u64>(q + ANSWERS) + 8 * u64::from(i);
            if self.begin_apart(true) && let Some(list) = self.list() {
                let r = self.shared();
                self.barriers();
                self.tracker.emit(&list);
                self.reach("a clock's result", to, 8);
                self.answers_at(to, 8);
                match (r.queries.clock(&r.device), r.space.place_of_any(to)) {
                    (Ok((heap, n)), Some((buffer, at))) => {
                        list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, n);
                        self.release_for_write(Some(&list));
                        list.ResolveQueryData(&heap, D3D12_QUERY_TYPE_TIMESTAMP, n, 1, buffer, at);
                        self.tracker.memory();
                        self.worked = true;
                    }
                    (Err(why), _) => r.why(&why),
                    (_, None) => r.why("a clock's answer outside the space"),
                }
            }
            (self.r.engine.time_ended)(ctx!(self, at::SEGMENT, usize), self.ctx + at::SEGMENT_ROOM, i);
        }
    }

    /// Ends the queries that are open: the list is about to.
    pub(super) fn end_queries(&mut self, list: &ID3D12GraphicsCommandList7) {
        for a in self.asking.drain(..) {
            self.r.why("a list that ended with a query open");
            // SAFETY: begun in this list.
            unsafe { list.EndQuery(&a.heap, a.kind, a.n) };
        }
    }

    /// The answers of a query object go to its buffer.
    ///
    /// # Safety
    /// As [`Self::begin_query`].
    pub(crate) unsafe fn resolve_queries(&mut self, q: usize) {
        // SAFETY: as above.
        unsafe {
            if get::<u8>(q + 0x3a) == 2 {
                return;
            }
            let mut runs = RUNS.take();
            match get::<usize>(q + 0x40) {
                0 => {
                    let (count, asked) = (get::<u32>(q + 8), get::<usize>(q + 0x48));
                    runs_asked(count, |i| get::<u8>(asked + i as usize) != 0, &mut runs);
                }
                places => runs.push((0, get::<u32>(places + 0x30))),
            }
            runs.retain(|r| r.1 != 0);
            if runs.is_empty() || !self.begin() {
                return give_back(&RUNS, runs);
            }
            let r = self.shared();
            let (heap, kind) = match self.query_heap(q) {
                Ok(h) => h,
                Err(why) => return r.why(&why),
            };
            let Some(What::Buffer { address, .. }) = resources::what(get(q + 0x60)) else {
                return r.why("answers to queries without a buffer");
            };
            self.barriers();
            let Some(list) = self.list() else { return give_back(&RUNS, runs) };
            self.tracker.emit(&list);
            self.release_for_write(Some(&list));
            for &(from, count) in &runs {
                let to = address + 8 * u64::from(from);
                self.reach("a query's result", to, 8 * u64::from(count));
                self.answers_at(to, 8 * u64::from(count));
                match r.space.place_of_any(to) {
                    Some((buffer, at)) => list.ResolveQueryData(&heap, kind, from, count, buffer, at),
                    None => r.why("answers to queries outside the space"),
                }
            }
            give_back(&RUNS, runs);
            self.tracker.memory();
            self.worked = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::Gpu;
    use crate::render::textures::{TARGET, UNORDERED};

    fn checked_gpu() -> Option<Gpu> {
        let debug = std::env::var("TEQUILA_D3D_DEBUG").as_deref() == Ok("1");
        let Some(gpu) = Gpu::get() else {
            assert!(!debug, "debug verification requested but no D3D12 device");
            return None;
        };
        if debug {
            gpu.device.cast::<ID3D12InfoQueue>().expect("D3D12 debug layer must be active");
        }
        Some(gpu)
    }

    /// Exercise the same signature, binding cache and release commands on both
    /// kinds of lists. Each dispatch reads the same VAs after a different write.
    #[test]
    fn static_cbvs_rebind_after_buffer_copy_and_uav_clear() {
        use crate::d3d::tests::transition;
        use crate::render::{pipelines::tests::compiled, rootsig, testgpu::committed};

        let Some(gpu) = checked_gpu() else { return };
        let device = &gpu.device;
        let code = compiled("cs_6_0", "
            cbuffer A : register(b128, space1) { uint a; };
            cbuffer B : register(b129, space1) { uint b; };
            RWByteAddressBuffer result : register(u3, space1);
            [numthreads(1,1,1)] void main() { result.Store4(0, uint4(a, b, a, b)); }
        ");
        let Some(code) = code else {
            assert_ne!(std::env::var("TEQUILA_D3D_DEBUG").as_deref(), Ok("1"), "debug verification requires DXC");
            return;
        };
        let signature = rootsig::tests::static_compute();
        let input = committed(device, D3D12_HEAP_TYPE_DEFAULT, 512, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        let result = committed(device, D3D12_HEAP_TYPE_DEFAULT, 80, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        let nothing = Mapped::new(device, 256).unwrap();
        let upload = Mapped::new(device, 512).unwrap();
        upload.put(0, 31);
        upload.put(64, 47);
        // SAFETY: the signature matches the shader. Buffers, heaps and allocator
        // stay alive until execution finishes. All CBVs are 256-byte aligned.
        unsafe {
            let root: ID3D12RootSignature = device.CreateRootSignature(0, &signature.bytes).unwrap();
            let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: ManuallyDrop::new(Some(root.clone())),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            let pso = device.CreateComputePipelineState::<ID3D12PipelineState>(&desc);
            ManuallyDrop::drop(&mut desc.pRootSignature);
            let pso = pso.unwrap();
            let heap = |flags| {
                let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 1, Flags: flags, NodeMask: 0 };
                let heap: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&desc).unwrap();
                let view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_UINT,
                    ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                    Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Buffer: D3D12_BUFFER_UAV { NumElements: 128, ..Default::default() } },
                };
                device.CreateUnorderedAccessView(&input, None, Some(&view), heap.GetCPUDescriptorHandleForHeapStart());
                heap
            };
            let visible = heap(D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE);
            let cpu = heap(D3D12_DESCRIPTOR_HEAP_FLAG_NONE);
            let samplers: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER, NumDescriptors: 1, Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, NodeMask: 0,
            }).unwrap();
            for kind in [D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_LIST_TYPE_COMPUTE] {
                gpu.write_buffer(&input, 0, &17u32.to_le_bytes().repeat(128));
                gpu.write_buffer(&result, 0, &[0xcd; 80]);
                let alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(kind).unwrap();
                let list: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, kind, &alloc, &pso).unwrap();
                list.SetDescriptorHeaps(&[Some(visible.clone()), Some(samplers.clone())]);
                list.SetComputeRootSignature(&root);
                let first = usize::from(kind == D3D12_COMMAND_LIST_TYPE_COMPUTE);
                if first == 0 {
                    list.SetGraphicsRootSignature(&root);
                }
                let mut sets = [Set::default(), Set::default()];
                for pass in 0..3 {
                    for n in first..=1 {
                        let set = &mut sets[n];
                        for param in [0, 1] {
                            set.set(|| Some(&list), n, param, Kind::Constants, input.GetGPUVirtualAddress() + 256 * u64::from(param), true);
                            set.remember(param, 5, param, 4, 0);
                        }
                        set.set(|| Some(&list), n, 2, Kind::Unordered, result.GetGPUVirtualAddress() + pass * 16, true);
                        assert_eq!(set.cbv_mask, 3);
                    }
                    list.Dispatch(1, 1, 1);
                    if pass == 2 {
                        break;
                    }
                    for n in first..=1 {
                        let set = &mut sets[n];
                        set.bound_clean = Some(BoundClean::default());
                        set.release_cbvs(&list, n, nothing.va);
                        assert_eq!((set.cbv_mask, set.src_mask), (0, 0));
                        assert!(set.bound_clean.is_none());
                        assert_eq!(set.values[..3], [u64::MAX, u64::MAX, result.GetGPUVirtualAddress() + pass * 16]);
                    }
                    // Read both released slots before rebinding. Cache invalidation
                    // alone would leave the old input visible to this dispatch.
                    sets[1].set(|| Some(&list), 1, 2, Kind::Unordered, result.GetGPUVirtualAddress() + 48 + pass * 16, true);
                    list.Dispatch(1, 1, 1);
                    let write = if pass == 0 { D3D12_RESOURCE_STATE_COPY_DEST } else { D3D12_RESOURCE_STATE_UNORDERED_ACCESS };
                    list.ResourceBarrier(&[transition(&input, D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER, write)]);
                    if pass == 0 {
                        list.CopyBufferRegion(&input, 0, &upload.resource, 0, 512);
                    } else {
                        list.ClearUnorderedAccessViewUint(visible.GetGPUDescriptorHandleForHeapStart(), cpu.GetCPUDescriptorHandleForHeapStart(), &input, &[59; 4], &[]);
                    }
                    list.ResourceBarrier(&[transition(&input, write, D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER)]);
                }
                sets[1].anew(0);
                assert_eq!(sets[1].cbv_mask, 0);
                list.Close().unwrap();
                if first == 0 { gpu.execute(&list) } else { gpu.execute_beside(&list) }
                let expected = [17u32, 17, 17, 17, 31, 47, 31, 47, 59, 59, 59, 59, 0, 0, 0, 0, 0, 0, 0, 0];
                assert_eq!(gpu.read_buffer(&result, 0, 80), expected.into_iter().flat_map(u32::to_le_bytes).collect::<Vec<_>>());
                assert_eq!(gpu.complaints(), Vec::<String>::new());
            }
        }
    }

    #[test]
    fn copied_rows_are_visible_to_the_next_copy_after_a_uav_visit() {
        let Some(gpu) = checked_gpu() else { return };
        let textures = Textures::new(&gpu.device).unwrap();
        let shape = Shape { dimension: 3, width: 64, height: 4, depth: 1, mips: 1, format: 42, samples: 1, flags: UNORDERED };
        let tex = Arc::new(textures.make(shape).unwrap());
        // Unlike CPU readback at frame end, this test reads the destination again on the same list.
        // Use an enhanced-barrier buffer so the two uses don't require a legacy resource state transition.
        let rows = crate::render::rays::own_buffer(&gpu.device, 1024).unwrap();
        let next = crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 1024, D3D12_RESOURCE_FLAG_NONE);
        let pixels: Vec<_> = (0..256u32).flat_map(u32::to_le_bytes).collect();
        gpu.write_buffer(&rows, 0, &pixels);
        gpu.copy_rows(&tex.resource, &rows, DXGI_FORMAT_R32_UINT, [64, 4], 256, true);
        gpu.write_buffer(&rows, 0, &[0; 1024]);
        let mut tracker = Tracker::recording(false);
        let whole = Range::whole(&tex);
        gpu.run(|list| {
            tracker.enter(true);
            tracker.state(&tex, whole, true, true);
            tracker.emit_said(list);
            tracker.visit(&tex, whole);
            tracker.emit_transfer(list);
            let footprint = D3D12_SUBRESOURCE_FOOTPRINT { Format: DXGI_FORMAT_R32_UINT, Width: 64, Height: 4, Depth: 1, RowPitch: 256 };
            let to = Spot { resource: &rows, rows: Some(D3D12_PLACED_SUBRESOURCE_FOOTPRINT { Offset: 0, Footprint: footprint }), part: 0 };
            let from = Spot { resource: &tex.resource, rows: None, part: 0 };
            // SAFETY: the texture is at home, and both buffers cover its full footprint.
            unsafe { list.CopyTextureRegion(&to.api(), 0, 0, 0, &from.api(), None) };
            tracker.after_visit(&tex, whole);
            tracker.wait(Wait::COPIED);
            tracker.emit_said(list);
            // SAFETY: the copy wait makes the previous write visible here.
            unsafe { list.CopyBufferRegion(&next, 0, &rows, 0, 1024) };
            tracker.wait(Wait::COPIED);
            tracker.leave();
            tracker.emit_said(list);
        });
        assert_eq!(gpu.read_buffer(&next, 0, 1024), pixels);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn small_uploads_are_disjoint_across_recorders_pools_and_frames() {
        let Some(gpu) = crate::render::files_card::upload_test_gpu() else { return };
        let uploads = Uploads::new(&gpu.device);
        let other = Uploads::new(&gpu.device);
        let regions = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    let mut mine = Vec::new();
                    for (n, (bytes, align)) in [(13, 16), (256, 512), (257, 16), (1024, 512), (1025, 16)].into_iter().cycle().take(1024).enumerate() {
                        let (m, at) = uploads.take(bytes, align).unwrap();
                        assert_eq!(at % align, 0);
                        assert!(at + bytes <= m.bytes);
                        if n % 83 == 0 {
                            let (different, _) = other.take(64, 16).unwrap();
                            assert!(!Arc::ptr_eq(&m, &different));
                        }
                        mine.push((m.cpu, at, at + bytes));
                    }
                    regions.lock().unwrap().extend(mine);
                });
            }
        });
        let mut regions = regions.into_inner().unwrap();
        regions.sort_unstable();
        assert!(regions.windows(2).all(|p| p[0].0 != p[1].0 || p[0].2 <= p[1].1));
        let (old, _) = uploads.small(16, 16).unwrap();
        let used = uploads.chunks.lock().unwrap().open.as_ref().unwrap().1;
        uploads.frame();
        let (new, at) = uploads.small(16, 16).unwrap();
        assert!(!Arc::ptr_eq(&old, &new) || at >= used);
        drop(uploads);
        assert_eq!(Arc::strong_count(&new), 1 + usize::from(Arc::ptr_eq(&old, &new)));
    }

    #[test]
    #[ignore = "CPU microbenchmark of contended small mapped upload reservations"]
    fn bench_dma_reservations() {
        let gpu = crate::render::files_card::upload_test_gpu().expect("WARP");
        let uploads = Uploads::new(&gpu.device);
        let _ = uploads.reserve(64, 16).unwrap();
        for local in [false, true, true, false].into_iter().cycle().take(24) {
            let start = std::sync::Barrier::new(5);
            let elapsed = std::thread::scope(|s| {
                let workers = [(); 4].map(|()| s.spawn(|| {
                    start.wait();
                    start.wait();
                    for _ in 0..8192 {
                        let region = if local { uploads.small(64, 16) } else { uploads.reserve(64, 16) };
                        std::hint::black_box(region.unwrap());
                    }
                }));
                start.wait();
                let began = Instant::now();
                start.wait();
                for worker in workers {
                    worker.join().unwrap();
                }
                began.elapsed()
            });
            println!("local={local} 32768 x 64-byte reservations us={}", elapsed.as_micros());
            for _ in 0..FRAMES {
                uploads.frame();
            }
        }
    }

    #[test]
    fn concurrent_rollovers_give_each_upload_its_own_aligned_bytes() {
        let Some(gpu) = checked_gpu() else { return };
        let uploads = Uploads::new(&gpu.device);
        let start = std::sync::Barrier::new(4);
        let bytes = CHUNK / 4 - 1;
        let mut regions = std::thread::scope(|s| {
            let threads = [(); 4].map(|()| s.spawn(|| {
                start.wait();
                [(); 6].map(|()| uploads.take(bytes, 512).unwrap())
            }));
            threads.into_iter().flat_map(|t| t.join().unwrap()).collect::<Vec<_>>()
        });
        regions.sort_unstable_by_key(|(m, at)| (m.cpu, *at));
        assert!(regions.iter().all(|(m, at)| at % 512 == 0 && at + bytes <= m.bytes));
        for pair in regions.windows(2) {
            assert!(pair[0].0.cpu != pair[1].0.cpu || pair[0].1 + bytes <= pair[1].1);
        }
        let (large, at) = uploads.take(CHUNK + 1, 16).unwrap();
        assert_eq!((large.bytes, at), (CHUNK + 65536, 0));
        let weak = Arc::downgrade(&large);
        drop(large);
        for _ in 1..FRAMES {
            uploads.frame();
        }
        assert!(weak.upgrade().is_some());
        uploads.frame();
        assert!(weak.upgrade().is_none());
        assert!(uploads.chunks.lock().unwrap().free.len() <= KEPT);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn stale_queries_wait_for_their_lists_and_reused_heaps_survive() {
        let Some(gpu) = checked_gpu() else { return };
        let mut cache = QueryHeaps::default();
        let desc = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 1, NodeMask: 0 };
        let key = |i| (i, 1, D3D12_QUERY_TYPE_TIMESTAMP.0);
        for i in 0..=QueryHeaps::HIGH_WATER {
            if i == QueryHeaps::HIGH_WATER {
                assert!(cache.retire(1, |_| panic!("below high water")).is_empty());
                assert!(cache.checkpoint.is_none());
            }
            let mut heap: Option<ID3D12QueryHeap> = None;
            // SAFETY: one timestamp in a fresh heap.
            unsafe { gpu.device.CreateQueryHeap(&desc, &mut heap) }.unwrap();
            cache.entries.insert(key(i), (0, heap.unwrap()));
        }
        let result = crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_READBACK, 8, D3D12_RESOURCE_FLAG_NONE);
        gpu.run(|list| {
            let heap = &cache.entries[&key(0)].1;
            // SAFETY: the cache alone owns the heap until the list is through.
            unsafe {
                list.EndQuery(heap, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                list.ResolveQueryData(heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, 1, &result, 0);
            }
            assert!(cache.retire(1, |_| true).is_empty());
            assert!(cache.retire(FRAMES, |_| panic!("too early")).is_empty());
            assert!(cache.retire(FRAMES + 1, |_| false).is_empty());
            assert!(cache.entries.contains_key(&key(0)));
            cache.entries.get_mut(&key(1)).unwrap().0 = FRAMES + 1;
        });
        assert_eq!(cache.retire(FRAMES + 2, |_| true).len(), QueryHeaps::HIGH_WATER);
        assert_eq!(cache.entries.len(), 1);
        assert!(cache.entries.contains_key(&key(1)));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn runs_of_queries_end_where_one_was_not_asked_and_their_storage_stays() {
        let of = |asked: &[u8]| {
            let mut runs = RUNS.take();
            assert!(runs.is_empty());
            runs_asked(asked.len() as u32, |i| asked[i as usize] != 0, &mut runs);
            let said = runs.clone();
            give_back(&RUNS, runs);
            said
        };
        assert_eq!(of(&[1, 1, 0, 0, 1, 0]), [(0, 2), (4, 1)]);
        assert_eq!(of(&[0, 1, 1, 1, 0, 1]), [(1, 3)], "the last run has no end");
        assert_eq!(of(&[]), []);
        assert!(RUNS.take().capacity() >= 2);
    }

    /// The compute path ends the tracker before it appends the row copies to the very same list.
    #[test]
    fn compute_returns_a_written_uav_home_before_reading_its_rows() {
        let Some(gpu) = checked_gpu() else { return };
        let device = &gpu.device;
        let textures = Textures::new(device).unwrap();
        let shape = Shape { dimension: 3, width: 64, height: 4, depth: 1, mips: 1, format: 42, samples: 1, flags: UNORDERED };
        let t = Arc::new(textures.make(shape).unwrap());
        let rows = crate::render::testgpu::committed(device, D3D12_HEAP_TYPE_DEFAULT, 1024, D3D12_RESOURCE_FLAG_NONE);
        let mut tracker = Tracker::recording(true);
        let value = 0x1234abcd_u32;
        // SAFETY: matching R32_UINT views and a whole, pitch-aligned copy. The heaps, resources
        // and allocator are held until the compute queue has finished.
        unsafe {
            let heap = |flags| -> ID3D12DescriptorHeap {
                let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 1, Flags: flags, NodeMask: 0 };
                let heap: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&desc).unwrap();
                device.CreateUnorderedAccessView(&t.resource, None, None, heap.GetCPUDescriptorHandleForHeapStart());
                heap
            };
            let visible = heap(D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE);
            let cpu = heap(D3D12_DESCRIPTOR_HEAP_FLAG_NONE);
            let kind = D3D12_COMMAND_LIST_TYPE_COMPUTE;
            let alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(kind).unwrap();
            let list: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, kind, &alloc, None).unwrap();
            tracker.enter(false);
            tracker.state(&t, Range::whole(&t), true, true);
            tracker.emit_said(&list);
            list.SetDescriptorHeaps(&[Some(visible.clone())]);
            list.ClearUnorderedAccessViewUint(visible.GetGPUDescriptorHandleForHeapStart(), cpu.GetCPUDescriptorHandleForHeapStart(), &t.resource, &[value; 4], &[]);
            tracker.leave();
            tracker.emit(&list);
            assert_eq!(tracker.counts.textures, 2);
            let footprint = D3D12_SUBRESOURCE_FOOTPRINT { Format: DXGI_FORMAT_R32_UINT, Width: 64, Height: 4, Depth: 1, RowPitch: 256 };
            let to = Spot { resource: &rows, rows: Some(D3D12_PLACED_SUBRESOURCE_FOOTPRINT { Offset: 0, Footprint: footprint }), part: 0 };
            let from = Spot { resource: &t.resource, rows: None, part: 0 };
            list.CopyTextureRegion(&to.api(), 0, 0, 0, &from.api(), None);
            list.Close().unwrap();
            gpu.execute_beside(&list);
        }
        assert_eq!(gpu.read_buffer(&rows, 0, 1024), value.to_le_bytes().repeat(256));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn only_a_whole_copy_between_compatible_distinct_textures_replaces_the_file() {
        let Some(gpu) = checked_gpu() else { return };
        let textures = Textures::new(&gpu.device).unwrap();
        let shape = Shape { dimension: 3, width: 32, height: 16, depth: 2, mips: 3, format: 28, samples: 1, flags: 0 };
        let to = textures.make(shape).unwrap();
        let from = textures.make(Shape { flags: TARGET, ..shape }).unwrap();
        assert!(Use::Whole(&from).replaces(&to));
        assert!(!Use::Read.replaces(&to));
        assert!(!Use::Write.replaces(&to));
        assert!(!Use::Whole(&to).replaces(&to));
        for other in [Shape { width: 16, ..shape }, Shape { depth: 1, ..shape }, Shape { mips: 2, ..shape }, Shape { format: 10, ..shape }] {
            assert!(!Use::Whole(&textures.make(other).unwrap()).replaces(&to));
        }
        // SAFETY: these have the same format family, shape and sample count, with all levels at home.
        gpu.run(|list| unsafe { list.CopyResource(&to.resource, &from.resource) });
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }
}
