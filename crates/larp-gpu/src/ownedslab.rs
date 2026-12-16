//! Host copies of memory the GPU owns outside the title's alias pool
//! (`crate::shadow`'s owned copies), placed in heaps shared by many.
//!
//! Each such copy was a committed buffer of its own. Making one is a call
//! into the kernel, 1 to 3 ms on an RTX 5060, on the title's render thread
//! that binds the view asking for it. A frame reset made about 210 of them
//! in one frame (190 to 370 ms of the reset's stall), and the world's entry
//! 2,320 (640 ms). Placing a buffer in a heap made already takes
//! microseconds.
//!
//! **Where a copy goes.** A copy is placed in the first range that holds it
//! of a heap's free ranges, else at the heap's bump cursor (bytes never
//! placed before), trying the heap placed in last, then the older heaps
//! still alive, before a new heap is made. Every range handed out holds
//! zeroed bytes, as a committed buffer did: a heap is zeroed when it is
//! made, and a range given back is zeroed again before it is placed again
//! (the card's heaps by a copy from a buffer of zeros on a queue of our
//! own, [`Zeroer`]; the shared heaps, which the CPU maps, by the CPU at the
//! placing, [`shadow_buffer`]). A copy larger than [`LARGEST`] is committed
//! as before, and so is one whose heap or placement the host refuses.
//!
//! **When a range comes back.** Not when the copy is let go: a descriptor
//! slot keeps the buffer it views (`HostHeap::kept`) and a recorded list
//! keeps what it uses, past the copy. A placed buffer carries a small COM
//! object in its private data ([`Placed::attach`]) that the host releases
//! when it destroys the buffer, after every holder let go of it; that
//! release gives the range back to its heap's free list, where it is
//! coalesced with its neighbours. A buffer that could not carry one keeps
//! its range for good. `LARP_SLAB_REUSE=auto` (default) tracks both kinds
//! but only zeroes and reuses card ranges under pressure. Use `on` to
//! always reuse or `off` to disable tracking and reuse.
//! Before reuse, one surviving 64 KiB copy
//! kept a whole 16 MiB heap and every range of it ("Copies" at 760 to 841
//! MB on long drives).
//!
//! **What heaps keep.** Each placed copy holds its heap (through its
//! buffer, `crate::poolheap::hold`, and its place here), and the heap made
//! last is held until another replaces it, so a heap goes with the last
//! copy in it. The bytes of the copies alive (`Counts::live`) and of the
//! heaps they keep (`Counts::kept`) are counted, and a heap is made only
//! while the heaps kept, with it, stay within twice the copies alive and
//! [`SLACK`] ([`may_grow`]). Past that a copy is committed on its own
//! until copies are let go.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_HEAP_DESC, D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, ID3D12Heap,
    ID3D12Resource,
};

/// The bytes of a heap.
const HEAP: u64 = 16 << 20;
/// The largest copy placed: one heap holds 16 of them at least.
const LARGEST: u64 = 1 << 20;
/// A buffer's placement alignment.
const ALIGN: u64 = 1 << 16;
/// What the heaps kept may hold past twice the copies alive.
const SLACK: u64 = 64 << 20;
/// The most bytes one batch of [`Zeroer`] zeroes.
const ZERO_BATCH: u64 = 64 << 20;

/// The bytes of copies placed and alive, of the heaps that hold them (with
/// the one placed in now), and of ranges given back and not zeroed yet.
#[derive(Default)]
struct Counts {
    live: AtomicU64,
    kept: AtomicU64,
    dirty: AtomicU64,
}

static COUNTS: Counts = Counts {
    live: AtomicU64::new(0),
    kept: AtomicU64::new(0),
    dirty: AtomicU64::new(0),
};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The free ranges of a heap, `(offset, bytes)`, in order of offset, none
/// touching another (touching ones are merged).
#[derive(Default, Debug, Clone, PartialEq, Eq)]
struct FreeList {
    ranges: Vec<(u64, u64)>,
    bytes: u64,
}

impl FreeList {
    /// Gives `[at, at + len)` back, merged with the free ranges it touches.
    /// `false` (nothing changed) for a range that overlaps one free
    /// already: it would be handed out twice.
    fn give(&mut self, at: u64, len: u64) -> bool {
        if len == 0 {
            return true;
        }
        let Some(end) = at.checked_add(len) else { return false };
        let i = self.ranges.partition_point(|&(a, _)| a < at);
        let before = i.checked_sub(1).map(|p| self.ranges[p]);
        if before.is_some_and(|(a, l)| a + l > at) || self.ranges.get(i).is_some_and(|&(a, _)| a < end) {
            return false;
        }
        let with_before = before.is_some_and(|(a, l)| a + l == at);
        let with_after = self.ranges.get(i).is_some_and(|&(a, _)| a == end);
        match (with_before, with_after) {
            (true, true) => {
                let (_, after) = self.ranges.remove(i);
                self.ranges[i - 1].1 += len + after;
            }
            (true, false) => self.ranges[i - 1].1 += len,
            (false, true) => self.ranges[i] = (at, self.ranges[i].1 + len),
            (false, false) => self.ranges.insert(i, (at, len)),
        }
        self.bytes += len;
        true
    }

    /// The first free range that holds `len` bytes from a multiple of
    /// `align` (a power of two): those bytes, taken out of it.
    fn take(&mut self, len: u64, align: u64) -> Option<u64> {
        if len == 0 || len > self.bytes {
            return None;
        }
        for i in 0..self.ranges.len() {
            let (a, l) = self.ranges[i];
            let end = a + l;
            let Some(start) = a.checked_next_multiple_of(align) else { continue };
            let Some(stop) = start.checked_add(len).filter(|&s| s <= end) else { continue };
            match (start > a, stop < end) {
                (false, false) => {
                    self.ranges.remove(i);
                }
                (true, false) => self.ranges[i] = (a, start - a),
                (false, true) => self.ranges[i] = (stop, end - stop),
                (true, true) => {
                    self.ranges[i] = (a, start - a);
                    self.ranges.insert(i + 1, (stop, end - stop));
                }
            }
            self.bytes -= len;
            return Some(start);
        }
        None
    }

    /// Whole free ranges from the first, about `most` bytes of them (one at
    /// least, if any), taken out.
    fn take_front(&mut self, most: u64) -> Vec<(u64, u64)> {
        let mut sum = 0;
        let n = self
            .ranges
            .iter()
            .take_while(|&&(_, l)| {
                let first = sum == 0;
                sum += l;
                first || sum <= most
            })
            .count();
        let out: Vec<_> = self.ranges.drain(..n).collect();
        self.bytes -= out.iter().map(|&(_, l)| l).sum::<u64>();
        out
    }

    /// The last free range if it ends at `end`: taken out, its start.
    fn take_ending_at(&mut self, end: u64) -> Option<u64> {
        let &(a, l) = self.ranges.last().filter(|&&(a, l)| a + l == end)?;
        self.ranges.pop();
        self.bytes -= l;
        Some(a)
    }
}

/// What a placement may be given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    /// Only bytes never placed before, even if a previous batch finished.
    Fresh,
    /// Zeroed bytes only: the card's heaps, which no CPU maps.
    Zeroed,
    /// Also a range given back and not zeroed (`dirty`): the caller zeroes
    /// it (the shared heaps, which the CPU maps, [`shadow_buffer`]).
    Any,
}

/// The ranges of a heap: never placed (from `next` on), given back and
/// zeroed since (`clean`), given back with a gone copy's bytes (`dirty`),
/// and being zeroed (`zeroing` bytes, [`Zeroer`]).
#[derive(Default, Debug)]
struct Free {
    next: u64,
    clean: FreeList,
    dirty: FreeList,
    zeroing: u64,
}

impl Free {
    /// A range of `bytes` (a multiple of [`ALIGN`]): its offset, and whether
    /// it holds a gone copy's bytes.
    fn take(&mut self, bytes: u64, want: Want) -> Option<(u64, bool)> {
        if want != Want::Fresh {
            if let Some(at) = self.clean.take(bytes, ALIGN) {
                return Some((at, false));
            }
            // A smaller clean tail can extend into unused space. Only
            // fold it into the cursor when we can consume all of it.
            if let Some(&(at, len)) = self.clean.ranges.last()
                && at + len == self.next
                && let Some((start, end)) = fit(at, bytes)
            {
                self.clean.take_ending_at(self.next);
                self.next = end;
                return Some((start, false));
            }
        }
        if let Some((at, end)) = fit(self.next, bytes) {
            self.next = end;
            return Some((at, false));
        }
        if want == Want::Any
            && let Some(at) = self.dirty.take(bytes, ALIGN)
        {
            return Some((at, true));
        }
        None
    }

    /// Keep zeroed ranges separate from never-placed bytes when pressure falls.
    fn zeroed(&mut self, at: u64, len: u64) {
        self.zeroing = self.zeroing.saturating_sub(len);
        self.clean.give(at, len);
    }
}

/// A heap copies are placed in, of `H` (a host heap; a stand-in in the
/// tests), and its ranges. It holds `HEAP` bytes of `Counts::kept` until
/// it goes.
struct Slab<H> {
    heap: H,
    counts: &'static Counts,
    free: Mutex<Free>,
}

impl<H> Drop for Slab<H> {
    fn drop(&mut self) {
        self.counts.kept.fetch_sub(HEAP, Relaxed);
        let dirty = self.free.get_mut().unwrap_or_else(|e| e.into_inner()).dirty.bytes;
        self.counts.dirty.fetch_sub(dirty, Relaxed);
    }
}

/// A placed copy's range: given back to its heap's free list when dropped,
/// once its buffer is gone (`back`, [`Placed::attach`]); kept out for good
/// otherwise.
pub(crate) struct Lease<H> {
    slab: Arc<Slab<H>>,
    at: u64,
    bytes: u64,
    back: bool,
}

impl<H> Drop for Lease<H> {
    fn drop(&mut self) {
        if !self.back {
            return;
        }
        // Only this heap's own lock: this runs where the host destroys a
        // buffer, under whatever its caller holds.
        if lock(&self.slab.free).dirty.give(self.at, self.bytes) {
            self.slab.counts.dirty.fetch_add(self.bytes, Relaxed);
        } else {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::error!(at = self.at, bytes = self.bytes, "host copies: a range given back twice is kept out (said once)")
            });
        }
    }
}

/// A copy's place: kept with the copy, it counts the copy's bytes as alive
/// and holds its heap until the copy is let go. Its range comes back once
/// the buffer placed there is destroyed ([`Placed::attach`]).
pub(crate) struct Placed<H = ID3D12Heap> {
    slab: Arc<Slab<H>>,
    bytes: u64,
    lease: Option<Lease<H>>,
    /// The range holds a gone copy's bytes: the caller zeroes it.
    dirty: bool,
}

impl<H> Drop for Placed<H> {
    fn drop(&mut self) {
        self.slab.counts.live.fetch_sub(self.bytes, Relaxed);
    }
}

impl<H> Placed<H> {
    /// The range's lease, to be dropped when the buffer placed there is
    /// destroyed (once).
    fn take_lease(&mut self) -> Option<Lease<H>> {
        let mut lease = self.lease.take()?;
        lease.back = true;
        Some(lease)
    }
}

/// Where in a heap whose next free offset is `next` a buffer of `size`
/// bytes goes (the offset, and the next free one after it); `None` if it
/// does not fit.
fn fit(next: u64, size: u64) -> Option<(u64, u64)> {
    let at = next.checked_next_multiple_of(ALIGN)?;
    let end = at.checked_add(size.checked_next_multiple_of(ALIGN)?)?;
    (end <= HEAP).then_some((at, end))
}

/// Whether one more heap may be made for a copy of `size` bytes, with
/// `live` bytes of copies alive and `kept` bytes of heaps kept.
fn may_grow(live: u64, kept: u64, size: u64) -> bool {
    kept.saturating_add(HEAP)
        <= live
            .saturating_add(size)
            .saturating_mul(2)
            .saturating_add(SLACK)
}

/// The heaps copies are placed in: the one made last, held, and the older
/// ones while copies hold them.
struct Slabs<H> {
    counts: &'static Counts,
    now: Option<Arc<Slab<H>>>,
    older: Vec<Weak<Slab<H>>>,
}

/// Adapted from VODKA #1644 (larpcity/larp #6276, VictoryX-dev/Revive #110).
/// A heap may call into the driver on final release, even if growth failed:
/// what the placement held of heaps is let go after the lock (`gone`). And
/// the heaps with ranges to zero, for [`Zeroer`] (`dirty`).
struct Placing<H> {
    placed: Option<(H, u64, Placed<H>)>,
    gone: Vec<Arc<Slab<H>>>,
    dirty: Vec<Arc<Slab<H>>>,
}

impl<H: Clone> Slabs<H> {
    const fn new(counts: &'static Counts) -> Self {
        Slabs { counts, now: None, older: Vec::new() }
    }

    #[cfg(test)]
    fn place(&mut self, size: u64, make: impl FnOnce() -> Option<H>) -> Option<(H, u64, Placed<H>)> {
        self.place_with_gone(size, Want::Zeroed, false, make).placed
    }

    fn hand(&self, slab: Arc<Slab<H>>, at: u64, bytes: u64, dirty: bool) -> (H, u64, Placed<H>) {
        self.counts.live.fetch_add(bytes, Relaxed);
        if dirty {
            self.counts.dirty.fetch_sub(bytes, Relaxed);
        }
        let lease = Lease { slab: slab.clone(), at, bytes, back: false };
        (slab.heap.clone(), at, Placed { slab, bytes, lease: Some(lease), dirty })
    }

    /// A heap and a range in it for a buffer of `size` bytes, made by
    /// `make` if no heap alive holds it; `None` for a copy to commit on its
    /// own. With `collect`, the heaps with ranges to zero too.
    fn place_with_gone(&mut self, size: u64, want: Want, collect: bool, make: impl FnOnce() -> Option<H>) -> Placing<H> {
        let mut out = Placing { placed: None, gone: Vec::new(), dirty: Vec::new() };
        if size == 0 || size > LARGEST {
            return out;
        }
        let bytes = size.next_multiple_of(ALIGN);
        out.placed = self.find(bytes, want, &mut out.gone, make);
        if collect {
            let older = self.older.iter().filter_map(Weak::upgrade);
            for slab in self.now.iter().cloned().chain(older) {
                if lock(&slab.free).dirty.bytes > 0 {
                    out.dirty.push(slab);
                } else {
                    out.gone.push(slab);
                }
            }
        }
        out
    }

    fn find(&mut self, bytes: u64, want: Want, gone: &mut Vec<Arc<Slab<H>>>, make: impl FnOnce() -> Option<H>) -> Option<(H, u64, Placed<H>)> {
        if let Some(n) = self.now.clone() {
            let got = lock(&n.free).take(bytes, want);
            if let Some((at, dirty)) = got {
                return Some(self.hand(n, at, bytes, dirty));
            }
        }
        // The older heaps, while copies hold them: their free ranges and
        // what is left past their bump cursors.
        self.older.retain(|w| w.strong_count() > 0);
        for i in 0..self.older.len() {
            let Some(slab) = self.older[i].upgrade() else { continue };
            let got = lock(&slab.free).take(bytes, want);
            // This may be the heap's last hold by the time it is let go.
            gone.push(slab.clone());
            if let Some((at, dirty)) = got {
                return Some(self.hand(slab, at, bytes, dirty));
            }
        }
        // A new heap. The one placed in now stays where copies hold it.
        if let Some(old) = self.now.take() {
            self.older.push(Arc::downgrade(&old));
            gone.push(old);
        }
        let counts = self.counts;
        if !may_grow(counts.live.load(Relaxed), counts.kept.load(Relaxed), bytes) {
            return None;
        }
        let (at, end) = fit(0, bytes)?;
        let heap = make()?;
        counts.kept.fetch_add(HEAP, Relaxed);
        let slab = Arc::new(Slab { heap, counts, free: Mutex::new(Free { next: end, ..Free::default() }) });
        self.now = Some(slab.clone());
        Some(self.hand(slab, at, bytes, false))
    }
}

// The two heap types have different budgets and mapping requirements.
// Do not let system memory occupancy prevent a VRAM allocation or vice
// versa.
static SHARED_COUNTS: Counts = Counts {
    live: AtomicU64::new(0),
    kept: AtomicU64::new(0),
    dirty: AtomicU64::new(0),
};
static SLABS: Mutex<Slabs<ID3D12Heap>> = Mutex::new(Slabs::new(&COUNTS));
static SHARED: Mutex<Slabs<ID3D12Heap>> = Mutex::new(Slabs::new(&SHARED_COUNTS));

/// Owned-copy slab placement defaults on (VGLALALA, vodka#1634).
fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    crate::perf_flags::env_bool(&ON, "LARP_COPY_SLAB", "owned-copy slab heaps")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reuse {
    Auto,
    On,
    Off,
}

impl Reuse {
    fn parse(value: Option<&str>) -> Self {
        match value.unwrap_or_default().trim().to_ascii_lowercase().as_str() {
            "1" | "on" | "true" | "yes" => Self::On,
            "0" | "off" | "false" | "no" => Self::Off,
            _ => Self::Auto,
        }
    }

    fn want(self, shared: bool, pressure: impl FnOnce() -> bool) -> Want {
        match self {
            Self::Off => Want::Fresh,
            _ if shared => Want::Any,
            Self::Auto if !pressure() => Want::Fresh,
            _ => Want::Zeroed,
        }
    }
}

fn reuse() -> Reuse {
    static MODE: std::sync::OnceLock<Reuse> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = Reuse::parse(std::env::var("LARP_SLAB_REUSE").ok().as_deref());
        tracing::info!(?mode, "perf: slab heap range reuse (LARP_SLAB_REUSE)");
        mode
    })
}

fn card_pressure(f: crate::cardmem::Figures) -> bool {
    crate::texheap::tight_texture_budget(f.budget)
        || (f.budget != 0 && u128::from(f.used) * 4 >= u128::from(f.budget) * 3)
}

fn want(shared: bool) -> Want {
    reuse().want(shared, || crate::cardmem::tight_budget() || crate::cardmem::figures().is_some_and(card_pressure))
}

/// A zeroed range for an owned copy, or None to commit on its own. The
/// caller attaches the buffer it places there ([`Placed::attach`]).
pub(crate) fn place(size: u64) -> Option<(ID3D12Heap, u64, Placed)> {
    if !enabled() {
        return None;
    }
    let want = want(false);
    let idle = ZEROER_IDLE.load(Relaxed);
    let collect = want == Want::Zeroed && idle && COUNTS.dirty.load(Relaxed) > 0;
    let out = lock(&SLABS).place_with_gone(size, want, collect, || make(false));
    drop(out.gone);
    // Retire a flight even if pressure fell. Only a new collection can
    // start a batch, and finish() only polls the fence.
    if collect || !idle {
        Zeroer::pump(out.dirty);
    }
    out.placed
}

#[cfg(test)]
fn place_owned<H: Clone>(
    slabs: &Mutex<Slabs<H>>,
    size: u64,
    enabled: bool,
    make: impl FnOnce() -> Option<H>,
) -> Option<(H, u64, Placed<H>)> {
    place_wanting(slabs, size, enabled, Want::Zeroed, make)
}

fn place_wanting<H: Clone>(
    slabs: &Mutex<Slabs<H>>,
    size: u64,
    enabled: bool,
    want: Want,
    make: impl FnOnce() -> Option<H>,
) -> Option<(H, u64, Placed<H>)> {
    if !enabled {
        return None;
    }
    let out = lock(slabs).place_with_gone(size, want, false, make);
    drop(out.gone);
    drop(out.dirty);
    out.placed
}

/// Adapted from larpcity/larp#5400. Retain the heap on the resource
/// itself before publishing it, including when it is a staging buffer
/// whose lifetime can extend past the shadow's.
pub(crate) fn shadow_buffer(size: u64, shared: bool) -> Option<(ID3D12Resource, Placed)> {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if size == 0 || size > LARGEST || !crate::perf_flags::env_bool(&ON, "LARP_SHADOW_SLABS", "pool small shadow buffers") {
        return None;
    }
    let (heap, offset, mut placed) = if shared {
        // The CPU maps these: a range given back is zeroed here.
        place_wanting(&SHARED, size, true, want(true), || make(true))?
    } else {
        place(size)?
    };
    let buffer = crate::host::host()?.uav_buffer_from(&heap, offset, size)?;
    if !crate::poolheap::hold(&buffer, &heap) {
        return None;
    }
    if placed.dirty && !zero_mapped(&buffer, size) {
        // Its range is neither zeroed nor given to anything else: the
        // buffer goes, the range is kept out, and the copy is committed.
        return None;
    }
    placed.attach(&buffer);
    crate::host::note_buffer(if shared { "shared" } else { "unordered access" }, &buffer, size);
    Some((buffer, placed))
}

/// Zeroes the first `size` bytes of `buffer`, of a heap the CPU maps.
fn zero_mapped(buffer: &ID3D12Resource, size: u64) -> bool {
    let mut data = std::ptr::null_mut();
    // SAFETY: a fresh buffer of a CPU-visible heap, `size` bytes at least,
    // that nothing else uses yet.
    unsafe {
        if buffer.Map(0, Some(&windows::Win32::Graphics::Direct3D12::D3D12_RANGE::default()), Some(&mut data)).is_err() || data.is_null() {
            return false;
        }
        std::ptr::write_bytes(data.cast::<u8>(), 0, size as usize);
        buffer.Unmap(0, None);
    }
    true
}

impl Placed<ID3D12Heap> {
    /// `buffer`, placed at this range, gives the range back to its heap
    /// when the host destroys it: after every list and descriptor slot let
    /// go of it, so no command reaches the range through it any more.
    /// Without this the range is never placed again. `false` where it was
    /// not done (reuse off, done before, or the host refused the data).
    pub(crate) fn attach(&mut self, buffer: &ID3D12Resource) -> bool {
        // Track returns in auto mode so a later rise in pressure can
        // reclaim ranges from buffers created while memory was plentiful.
        if reuse() == Reuse::Off {
            return false;
        }
        use windows::core::Interface;
        let Some(lease) = self.take_lease() else { return false };
        let tracker = Box::into_raw(Box::new(Tracker {
            vtable: &TRACKER_VTABLE,
            refs: AtomicU32::new(1),
            lease,
        }));
        // SAFETY: a COM object with one reference, which `unknown` owns.
        let unknown = unsafe { windows::core::IUnknown::from_raw(tracker.cast()) };
        // SAFETY: a plain call on a live object; the host takes a reference
        // of its own and releases it when it destroys the buffer.
        match unsafe { buffer.SetPrivateDataInterface(&TRACKER_KEY, &unknown) } {
            Ok(()) => true,
            Err(e) => {
                // SAFETY: the tracker is ours alone (one reference, `unknown`).
                unsafe { (*tracker).lease.back = false };
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| tracing::warn!(error = %e, "host copies: a placed buffer could not carry its range back: the range is kept (said once)"));
                false
            }
        }
    }
}

/// {5B0C7E21-9D44-4B6A-8E31-2F7A0C6D9B14}
const TRACKER_KEY: windows::core::GUID = windows::core::GUID::from_u128(0x5b0c7e21_9d44_4b6a_8e31_2f7a0c6d9b14);

/// The COM object a placed buffer carries in its private data: the host
/// releases it when it destroys the buffer, and its last release drops the
/// lease, which gives the range back.
#[repr(C)]
struct Tracker {
    vtable: &'static windows::core::IUnknown_Vtbl,
    refs: AtomicU32,
    lease: Lease<ID3D12Heap>,
}

static TRACKER_VTABLE: windows::core::IUnknown_Vtbl = windows::core::IUnknown_Vtbl {
    QueryInterface: tracker_query,
    AddRef: tracker_add,
    Release: tracker_release,
};

unsafe extern "system" fn tracker_query(
    this: *mut std::ffi::c_void,
    iid: *const windows::core::GUID,
    out: *mut *mut std::ffi::c_void,
) -> windows::core::HRESULT {
    const E_NOINTERFACE: windows::core::HRESULT = windows::core::HRESULT(0x8000_4002_u32 as i32);
    const E_POINTER: windows::core::HRESULT = windows::core::HRESULT(0x8000_4003_u32 as i32);
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller passes an interface id (or null) and room for a
    // pointer; `this` is a live tracker.
    unsafe {
        if !iid.is_null() && *iid == <windows::core::IUnknown as windows::core::Interface>::IID {
            tracker_add(this);
            out.write(this);
            windows::core::HRESULT(0)
        } else {
            out.write(std::ptr::null_mut());
            E_NOINTERFACE
        }
    }
}

unsafe extern "system" fn tracker_add(this: *mut std::ffi::c_void) -> u32 {
    // SAFETY: a live tracker.
    unsafe { &*this.cast::<Tracker>() }.refs.fetch_add(1, Relaxed) + 1
}

unsafe extern "system" fn tracker_release(this: *mut std::ffi::c_void) -> u32 {
    // SAFETY: a live tracker, of which the caller lets go of a reference.
    let left = unsafe { &*this.cast::<Tracker>() }.refs.fetch_sub(1, Ordering::Release) - 1;
    if left == 0 {
        std::sync::atomic::fence(Ordering::Acquire);
        // SAFETY: the last reference: made by `Box::into_raw` in `attach`.
        drop(unsafe { Box::from_raw(this.cast::<Tracker>()) });
    }
    left
}

/// No zeroing batch is in flight: heaps with ranges to zero are worth
/// collecting at a placement.
static ZEROER_IDLE: AtomicBool = AtomicBool::new(true);

/// Bytes the zeroer gave back clean since the start, and its batches.
static ZEROED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

enum ZeroerState {
    Unmade,
    Made(Box<Zeroer>),
    Failed,
}

static ZEROER: Mutex<ZeroerState> = Mutex::new(ZeroerState::Unmade);

/// Zeroes the ranges of the card's slab heaps given back, so that they are
/// placed again with zeroed bytes as fresh ones are: a copy queue of ours
/// copies from a buffer of zeros into a buffer placed over each such range
/// (nothing else is placed there while it is being zeroed), and the ranges
/// are free again once its fence passed. Without it (not made), such ranges
/// are never placed again, as before.
struct Zeroer {
    queue: windows::Win32::Graphics::Direct3D12::ID3D12CommandQueue,
    allocator: windows::Win32::Graphics::Direct3D12::ID3D12CommandAllocator,
    list: windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList,
    fence: windows::Win32::Graphics::Direct3D12::ID3D12Fence,
    zeros: ID3D12Resource,
    value: u64,
    flight: Option<Flight>,
}

/// A batch on the queue: its fence value, its ranges, and the buffers
/// placed over them, let go when it is done.
struct Flight {
    value: u64,
    ranges: Vec<(Arc<Slab<ID3D12Heap>>, u64, u64)>,
    buffers: Vec<ID3D12Resource>,
}

/// `[at, at + len)` of `slab` goes back to its ranges to zero.
fn redirty<H>(slab: &Slab<H>, at: u64, len: u64) {
    let mut f = lock(&slab.free);
    f.zeroing = f.zeroing.saturating_sub(len);
    if f.dirty.give(at, len) {
        slab.counts.dirty.fetch_add(len, Relaxed);
    }
}

impl Zeroer {
    /// Ends a batch that is done and starts one for `dirty`'s ranges; only
    /// where no other thread does it now.
    fn pump(dirty: Vec<Arc<Slab<ID3D12Heap>>>) {
        let Ok(mut state) = ZEROER.try_lock() else { return };
        if matches!(*state, ZeroerState::Unmade) {
            if dirty.is_empty() {
                return;
            }
            *state = match Zeroer::make() {
                Some(z) => ZeroerState::Made(Box::new(z)),
                None => {
                    tracing::warn!("host copies: no queue to zero ranges given back: they are not placed again");
                    ZeroerState::Failed
                }
            };
        }
        let ZeroerState::Made(z) = &mut *state else {
            ZEROER_IDLE.store(false, Relaxed);
            return;
        };
        let ok = z.finish() && (z.flight.is_some() || dirty.is_empty() || z.start(dirty));
        if ok {
            ZEROER_IDLE.store(z.flight.is_none(), Relaxed);
        } else {
            tracing::warn!("host copies: zeroing ranges given back failed: they are not placed again");
            *state = ZeroerState::Failed;
            ZEROER_IDLE.store(false, Relaxed);
        }
    }

    fn make() -> Option<Zeroer> {
        use windows::Win32::Graphics::Direct3D12::*;
        let host = crate::host::host()?;
        let device = &host.device;
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut desc = crate::poolheap::buffer_desc(LARGEST);
        desc.Flags = D3D12_RESOURCE_FLAG_NONE;
        let mut zeros: Option<ID3D12Resource> = None;
        // SAFETY: plain creations; a committed buffer starts zeroed, and
        // nothing ever writes this one.
        unsafe {
            device
                .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut zeros)
                .ok()?;
            let zeros = zeros?;
            crate::hostmem::committed(crate::hostmem::Pool::Copies, &heap, &zeros);
            crate::host::name(&zeros, || "zeros for slab ranges given back".to_owned());
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_COPY, ..Default::default() })
                .ok()?;
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COPY).ok()?;
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COPY, &allocator, None).ok()?;
            list.Close().ok()?;
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).ok()?;
            Some(Zeroer { queue, allocator, list, fence, zeros, value: 0, flight: None })
        }
    }

    /// Ends the batch in flight if it is done: its ranges are free and
    /// zeroed. `false` if the device is lost (its ranges stay to zero).
    fn finish(&mut self) -> bool {
        let Some(flight) = &self.flight else { return true };
        // SAFETY: a plain query.
        let done = unsafe { self.fence.GetCompletedValue() };
        if done == u64::MAX {
            let flight = self.flight.take().expect("a batch in flight");
            drop(flight.buffers);
            for (slab, at, len) in flight.ranges {
                redirty(&slab, at, len);
            }
            return false;
        }
        if done < flight.value {
            return true;
        }
        let flight = self.flight.take().expect("a batch in flight");
        // Nothing is placed over a range while its zeroing buffer is alive.
        drop(flight.buffers);
        let mut bytes = 0;
        for (slab, at, len) in flight.ranges {
            lock(&slab.free).zeroed(at, len);
            bytes += len;
        }
        ZEROED[0].fetch_add(bytes, Relaxed);
        ZEROED[1].fetch_add(1, Relaxed);
        tracing::trace!(kib = bytes >> 10, "host copies: slab ranges given back are zeroed");
        true
    }

    /// Starts a batch zeroing the ranges to zero of `dirty`'s heaps, up to
    /// [`ZERO_BATCH`] bytes. `false` if the queue failed.
    fn start(&mut self, dirty: Vec<Arc<Slab<ID3D12Heap>>>) -> bool {
        let Some(host) = crate::host::host() else { return true };
        let mut ranges = Vec::new();
        let mut buffers = Vec::new();
        let mut left = ZERO_BATCH;
        for slab in dirty {
            if left == 0 {
                break;
            }
            let taken = {
                let mut f = lock(&slab.free);
                let taken = f.dirty.take_front(left);
                let bytes: u64 = taken.iter().map(|&(_, l)| l).sum();
                f.zeroing += bytes;
                slab.counts.dirty.fetch_sub(bytes, Relaxed);
                left = left.saturating_sub(bytes);
                taken
            };
            for (at, len) in taken {
                match host.uav_buffer_from(&slab.heap, at, len) {
                    Some(buffer) => {
                        buffers.push(buffer);
                        ranges.push((slab.clone(), at, len));
                    }
                    None => redirty(&slab, at, len),
                }
            }
        }
        if ranges.is_empty() {
            return true;
        }
        let value = self.value + 1;
        // SAFETY: the allocator's last list ran (no batch in flight); the
        // buffers are placed over ranges nothing else uses, and the zeros
        // are only read.
        let sent = unsafe {
            (|| -> windows::core::Result<()> {
                use windows::core::Interface;
                self.allocator.Reset()?;
                self.list.Reset(&self.allocator, None)?;
                for (buffer, &(_, _, len)) in buffers.iter().zip(&ranges) {
                    let mut at = 0;
                    while at < len {
                        let n = (len - at).min(LARGEST);
                        self.list.CopyBufferRegion(buffer, at, &self.zeros, 0, n);
                        at += n;
                    }
                }
                self.list.Close()?;
                self.queue.ExecuteCommandLists(&[Some(self.list.cast()?)]);
                self.queue.Signal(&self.fence, value)
            })()
        };
        match sent {
            Ok(()) => {
                self.value = value;
                self.flight = Some(Flight { value, ranges, buffers });
                true
            }
            Err(e) => {
                tracing::warn!(error = %e, "host copies: a batch zeroing slab ranges was not sent");
                drop(buffers);
                for (slab, at, len) in ranges {
                    redirty(&slab, at, len);
                }
                false
            }
        }
    }
}

fn properties(shared: bool) -> D3D12_HEAP_PROPERTIES {
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_CPU_PAGE_PROPERTY_WRITE_BACK, D3D12_HEAP_TYPE_CUSTOM, D3D12_MEMORY_POOL_L0,
    };
    if shared {
        D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_CUSTOM,
            CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
            MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
            ..Default::default()
        }
    } else {
        D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() }
    }
}

fn make(shared: bool) -> Option<ID3D12Heap> {
    let host = crate::host::host()?;
    let counts = if shared { &SHARED_COUNTS } else { &COUNTS };
    let desc = D3D12_HEAP_DESC {
        SizeInBytes: HEAP,
        Properties: properties(shared),
        Alignment: 0,
        Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
    };
    let mut heap: Option<ID3D12Heap> = None;
    // SAFETY: plain creation.
    let made = unsafe { host.device.CreateHeap(&desc, &mut heap) };
    let Some(heap) = made.as_ref().ok().and(heap) else {
        static SAID: [std::sync::Once; 2] = [const { std::sync::Once::new() }; 2];
        SAID[usize::from(shared)].call_once(|| {
            tracing::warn!(error = ?made.err(), shared, "host copies: no heap to place them in: each is made on its own (said once)")
        });
        return None;
    };
    crate::hostmem::heap(crate::hostmem::Pool::Copies, &heap);
    crate::host::name(&heap, || if shared { "shared buffer copies".to_owned() } else { "GPU buffer copies".to_owned() });
    tracing::debug!(
        shared,
        live_mb = counts.live.load(Relaxed) >> 20,
        kept_mb = (counts.kept.load(Relaxed) + HEAP) >> 20,
        dirty_mb = counts.dirty.load(Relaxed) >> 20,
        zeroed_mb = ZEROED[0].load(Relaxed) >> 20,
        "host copies: a heap made for buffer copies"
    );
    Some(heap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_reuses_shared_ranges_and_gates_card_ranges_at_three_quarters() {
        for value in [None, Some(" auto "), Some("unknown")] {
            let mode = Reuse::parse(value);
            assert_eq!(mode.want(true, || unreachable!()), Want::Any);
            let card = |budget, used| mode.want(false, || {
                card_pressure(crate::cardmem::Figures { budget, used, system: budget })
            });
            assert_eq!(card(0, 0), Want::Fresh);
            assert_eq!(card(8 << 30, 0), Want::Zeroed);
            assert_eq!(card(10 << 30, 0), Want::Zeroed);
            assert_eq!(card(15280 << 20, 10172 << 20), Want::Fresh);
            assert_eq!(card(16 << 30, (12 << 30) - 1), Want::Fresh);
            assert_eq!(card(16 << 30, 12 << 30), Want::Zeroed);
            assert_eq!(card(16 << 30, 17 << 30), Want::Zeroed);
        }
        for v in ["1", " On ", "TRUE", "yes"] {
            let mode = Reuse::parse(Some(v));
            assert_eq!(mode.want(false, || unreachable!()), Want::Zeroed);
            assert_eq!(mode.want(true, || unreachable!()), Want::Any);
        }
        for v in ["0", "OFF", " false ", "no"] {
            let mode = Reuse::parse(Some(v));
            assert_eq!(mode.want(false, || unreachable!()), Want::Fresh);
            assert_eq!(mode.want(true, || unreachable!()), Want::Fresh);
        }
    }

    #[test]
    fn pressure_drop_skips_returned_ranges_until_reuse_resumes() {
        let mut free = Free { next: HEAP - ALIGN, ..Free::default() };
        free.zeroed(HEAP - 2 * ALIGN, ALIGN);
        assert!(free.dirty.give(0, ALIGN));
        assert_eq!(free.take(ALIGN, Want::Fresh), Some((HEAP - ALIGN, false)));
        assert_eq!(free.take(ALIGN, Want::Fresh), None);
        assert_eq!(free.take(ALIGN, Want::Zeroed), Some((HEAP - 2 * ALIGN, false)));
        assert_eq!(free.take(ALIGN, Want::Any), Some((0, true)));
    }

    fn counts() -> &'static Counts {
        Box::leak(Box::default())
    }

    fn set_next<H>(slabs: &Mutex<Slabs<H>>, next: u64) {
        lock(&lock(slabs).now.as_ref().unwrap().free).next = next;
    }

    #[test]
    fn replaced_heap_releases_after_unlock_even_when_growth_fails() {
        struct Probe(Weak<Mutex<Slabs<Arc<Probe>>>>, Arc<AtomicU64>);
        impl Drop for Probe {
            fn drop(&mut self) {
                if let Some(slabs) = self.0.upgrade() {
                    assert!(slabs.try_lock().is_ok(), "heap released under the placement lock");
                    self.1.fetch_add(1, Relaxed);
                }
            }
        }

        for grow in [true, false] {
            let c = counts();
            let slabs = Arc::new(Mutex::new(Slabs::new(c)));
            let released = Arc::new(AtomicU64::new(0));
            let make = || Arc::new(Probe(Arc::downgrade(&slabs), released.clone()));
            drop(place_owned(&slabs, ALIGN, true, || Some(make())).unwrap());
            set_next(&slabs, HEAP);
            let next = place_owned(&slabs, ALIGN, true, || grow.then(make));
            assert_eq!(released.load(Relaxed), 1);
            assert_eq!(next.is_some(), grow);
            assert_eq!(slabs.lock().unwrap().now.is_some(), grow);
            assert_eq!(c.kept.load(Relaxed), if grow { HEAP } else { 0 });
            assert_eq!(c.live.load(Relaxed), if grow { ALIGN } else { 0 });
        }
    }

    #[test]
    fn failed_growth_preserves_outstanding_placements_and_allows_retry() {
        let c = counts();
        let slabs = Mutex::new(Slabs::new(c));
        let old = place_owned(&slabs, ALIGN, true, || Some(1)).unwrap();
        set_next(&slabs, HEAP);
        assert!(place_owned(&slabs, ALIGN, true, || None).is_none());
        assert_eq!((c.kept.load(Relaxed), c.live.load(Relaxed)), (HEAP, ALIGN));
        let new = place_owned(&slabs, ALIGN, true, || Some(2)).unwrap();
        assert_eq!((new.0, new.1), (2, 0));
        assert_eq!(c.kept.load(Relaxed), 2 * HEAP);
        drop(old);
        assert_eq!((c.kept.load(Relaxed), c.live.load(Relaxed)), (HEAP, ALIGN));
    }

    #[test]
    fn disabled_copy_slabs_fall_back_without_allocating_or_consuming_a_range() {
        let c = counts();
        let slabs = Mutex::new(Slabs::new(c));
        assert!(place_owned(&slabs, ALIGN, false, || unreachable!()).is_none());
        assert!(place_owned(&slabs, ALIGN, true, || None).is_none());
        let a = place_owned(&slabs, ALIGN, true, || Some(1u32)).unwrap();
        assert!(place_owned(&slabs, ALIGN, false, || unreachable!()).is_none());
        let b = place_owned(&slabs, ALIGN, true, || unreachable!()).unwrap();
        assert_eq!((a.0, a.1, b.0, b.1), (1, 0, 1, ALIGN));
        assert_eq!((c.live.load(Relaxed), c.kept.load(Relaxed)), (2 * ALIGN, HEAP));
    }

    #[test]
    fn shared_placements_match_the_committed_buffer_mapping_and_have_their_own_budget() {
        use windows::Win32::Graphics::Direct3D12::*;
        let shared = properties(true);
        assert_eq!(shared.Type, D3D12_HEAP_TYPE_CUSTOM);
        assert_eq!(shared.CPUPageProperty, D3D12_CPU_PAGE_PROPERTY_WRITE_BACK);
        assert_eq!(shared.MemoryPoolPreference, D3D12_MEMORY_POOL_L0);
        assert_eq!(properties(false).Type, D3D12_HEAP_TYPE_DEFAULT);
        assert!(!std::ptr::eq(&COUNTS, &SHARED_COUNTS));
        assert!(shadow_buffer(0, true).is_none());
        assert!(shadow_buffer(LARGEST + 1, false).is_none());
    }

    #[test]
    fn copies_are_placed_one_after_another_on_64_kib() {
        assert_eq!(fit(0, 1), Some((0, ALIGN)));
        assert_eq!(fit(ALIGN, 3 * ALIGN), Some((ALIGN, 4 * ALIGN)));
        assert_eq!(fit(ALIGN + 1, ALIGN), Some((2 * ALIGN, 3 * ALIGN)));
    }

    #[test]
    fn a_copy_that_does_not_fit_asks_for_a_new_heap() {
        assert_eq!(fit(HEAP - ALIGN, ALIGN), Some((HEAP - ALIGN, HEAP)));
        assert_eq!(fit(HEAP - ALIGN, ALIGN + 1), None);
        assert_eq!(fit(HEAP, 1), None);
        assert_eq!(fit(u64::MAX - 1, ALIGN), None);
    }

    #[test]
    fn the_largest_copy_fits_a_fresh_heap_many_times() {
        const { assert!(LARGEST <= HEAP / 16) };
        assert_eq!(fit(0, LARGEST), Some((0, LARGEST)));
    }

    #[test]
    fn copies_and_heaps_are_counted_until_let_go() {
        let c = counts();
        let mut slabs = Slabs::<u32>::new(c);
        let a = slabs.place(1, || Some(1)).unwrap();
        let b = slabs.place(ALIGN + 1, || unreachable!()).unwrap();
        assert_eq!((a.0, a.1, b.0, b.1), (1, 0, 1, ALIGN));
        assert_eq!(
            (c.live.load(Relaxed), c.kept.load(Relaxed)),
            (3 * ALIGN, HEAP)
        );
        assert!(slabs.place(LARGEST + 1, || unreachable!()).is_none());
        drop((a, b));
        assert_eq!(c.live.load(Relaxed), 0);
        // The heap placed in now is still kept.
        assert_eq!(c.kept.load(Relaxed), HEAP);
        slabs.now = None;
        assert_eq!(c.kept.load(Relaxed), 0);
    }

    // ----- Free lists -----

    #[test]
    fn free_ranges_coalesce_with_both_neighbours() {
        let mut f = FreeList::default();
        assert!(f.give(4 * ALIGN, ALIGN));
        assert!(f.give(0, ALIGN));
        assert!(f.give(2 * ALIGN, ALIGN));
        assert_eq!(f.ranges, [(0, ALIGN), (2 * ALIGN, ALIGN), (4 * ALIGN, ALIGN)]);
        // Touching the one before.
        assert!(f.give(ALIGN, ALIGN / 2));
        assert_eq!(f.ranges[0], (0, ALIGN + ALIGN / 2));
        // Touching the one after.
        assert!(f.give(3 * ALIGN + ALIGN / 2, ALIGN / 2));
        assert_eq!(f.ranges[2], (3 * ALIGN + ALIGN / 2, ALIGN + ALIGN / 2));
        // Touching both: one range.
        assert!(f.give(ALIGN + ALIGN / 2, ALIGN / 2));
        assert!(f.give(3 * ALIGN, ALIGN / 2));
        assert_eq!(f.ranges, [(0, 5 * ALIGN)]);
        assert_eq!(f.bytes, 5 * ALIGN);
    }

    #[test]
    fn a_range_free_already_is_not_given_twice() {
        let mut f = FreeList::default();
        assert!(f.give(ALIGN, 2 * ALIGN));
        for (at, len) in [(ALIGN, ALIGN), (0, 2 * ALIGN), (2 * ALIGN, 2 * ALIGN), (0, 8 * ALIGN), (u64::MAX, 2)] {
            assert!(!f.give(at, len), "{at:#x}+{len:#x}");
        }
        assert_eq!((f.ranges.clone(), f.bytes), (vec![(ALIGN, 2 * ALIGN)], 2 * ALIGN));
        assert!(f.give(0, 0));
        assert_eq!(f.bytes, 2 * ALIGN);
    }

    #[test]
    fn first_fit_splits_a_range_and_keeps_alignment() {
        let mut f = FreeList::default();
        f.give(0, ALIGN);
        f.give(2 * ALIGN + 4096, 5 * ALIGN);
        // Too big for the first; the second's first aligned offset.
        assert_eq!(f.take(2 * ALIGN, ALIGN), Some(3 * ALIGN));
        assert_eq!(f.ranges, [(0, ALIGN), (2 * ALIGN + 4096, ALIGN - 4096), (5 * ALIGN, 2 * ALIGN + 4096)]);
        // Fits the first exactly: removed.
        assert_eq!(f.take(ALIGN, ALIGN), Some(0));
        assert_eq!(f.ranges, [(2 * ALIGN + 4096, ALIGN - 4096), (5 * ALIGN, 2 * ALIGN + 4096)]);
        assert_eq!(f.take(3 * ALIGN, ALIGN), None);
        assert_eq!(f.take(2 * ALIGN, ALIGN), Some(5 * ALIGN));
        assert_eq!(f.bytes, ALIGN - 4096 + 4096);
        assert_eq!(f.take(0, ALIGN), None);
    }

    #[test]
    fn take_front_and_take_ending_at() {
        let mut f = FreeList::default();
        for at in [0, 2, 4, 6] {
            f.give(at * ALIGN, ALIGN);
        }
        assert_eq!(f.take_front(2 * ALIGN), [(0, ALIGN), (2 * ALIGN, ALIGN)]);
        // One range at least, even past the most.
        assert_eq!(f.take_front(1), [(4 * ALIGN, ALIGN)]);
        assert_eq!(f.take_ending_at(6 * ALIGN), None);
        assert_eq!(f.take_ending_at(7 * ALIGN), Some(6 * ALIGN));
        assert_eq!((f.ranges.len(), f.bytes), (0, 0));
        assert!(f.take_front(ALIGN).is_empty());
    }

    // ----- Reuse -----

    /// Places `n` copies of `size` bytes in `slabs`, made heaps numbered
    /// from 1.
    fn fill(slabs: &mut Slabs<u32>, n: usize, size: u64, want: Want, made: &mut u32) -> Vec<(u32, u64, Placed<u32>)> {
        (0..n)
            .map(|_| {
                slabs
                    .place_with_gone(size, want, false, || {
                        *made += 1;
                        Some(*made)
                    })
                    .placed
                    .unwrap()
            })
            .collect()
    }

    #[test]
    fn a_range_comes_back_only_when_its_buffer_goes() {
        let c = counts();
        let mut slabs = Slabs::<u32>::new(c);
        let mut made = 0;
        let mut all = fill(&mut slabs, 16, ALIGN, Want::Zeroed, &mut made);
        let (_, at, mut placed) = all.remove(3);
        let lease = placed.take_lease().unwrap();
        // The copy is let go; a slot still keeps its buffer.
        drop(placed);
        assert_eq!(c.live.load(Relaxed), 15 * ALIGN);
        assert_eq!(c.dirty.load(Relaxed), 0);
        let next = fill(&mut slabs, 1, ALIGN, Want::Any, &mut made).pop().unwrap();
        assert_eq!((next.0, next.1), (1, 16 * ALIGN), "a range not given back yet");
        // The buffer goes: its range is free, holding its bytes.
        drop(lease);
        assert_eq!(c.dirty.load(Relaxed), ALIGN);
        // (Fresh bytes past the cursor go first.)
        set_next_of(&slabs, HEAP);
        let again = fill(&mut slabs, 1, ALIGN, Want::Any, &mut made).pop().unwrap();
        assert_eq!((again.0, again.1, again.2.dirty), (1, at, true));
        assert_eq!(c.dirty.load(Relaxed), 0);
        assert_eq!(made, 1);
    }

    #[test]
    fn a_copy_never_attached_keeps_its_range_for_good() {
        let c = counts();
        let mut slabs = Slabs::<u32>::new(c);
        let mut made = 0;
        let first = fill(&mut slabs, 1, ALIGN, Want::Any, &mut made).pop().unwrap();
        drop(first);
        assert_eq!(c.dirty.load(Relaxed), 0);
        set_next_of(&slabs, HEAP);
        // Nothing free in the first heap: a second is made.
        let next = fill(&mut slabs, 1, ALIGN, Want::Any, &mut made).pop().unwrap();
        assert_eq!((next.0, next.1, made), (2, 0, 2));
    }

    #[test]
    fn zeroed_placements_wait_for_zeroing_and_can_extend_into_fresh_space() {
        let c = counts();
        let mut slabs = Slabs::<u32>::new(c);
        let mut made = 0;
        let mut all = fill(&mut slabs, 4, ALIGN, Want::Zeroed, &mut made);
        let leases: Vec<_> = all.iter_mut().skip(2).map(|p| p.2.take_lease().unwrap()).collect();
        all.truncate(2);
        drop(leases);
        let slab = slabs.now.clone().unwrap();
        assert_eq!(lock(&slab.free).dirty.ranges, [(2 * ALIGN, 2 * ALIGN)]);
        // Fresh bytes past the cursor, not the dirty ones.
        let fresh = fill(&mut slabs, 1, ALIGN, Want::Zeroed, &mut made).pop().unwrap();
        assert_eq!((fresh.1, fresh.2.dirty), (4 * ALIGN, false));
        drop(fresh);
        // Collected for zeroing, taken, zeroed.
        let placing = slabs.place_with_gone(ALIGN, Want::Zeroed, true, || unreachable!());
        assert_eq!(placing.placed.as_ref().map(|p| p.1), Some(5 * ALIGN));
        assert_eq!(placing.dirty.len(), 1);
        let taken = {
            let mut f = lock(&slab.free);
            let t = f.dirty.take_front(ZERO_BATCH);
            f.zeroing += 2 * ALIGN;
            t
        };
        c.dirty.fetch_sub(2 * ALIGN, Relaxed);
        assert_eq!(taken, [(2 * ALIGN, 2 * ALIGN)]);
        // Being zeroed: not handed out.
        let during = fill(&mut slabs, 1, ALIGN, Want::Any, &mut made).pop().unwrap();
        assert_eq!(during.1, 6 * ALIGN);
        lock(&slab.free).zeroed(2 * ALIGN, 2 * ALIGN);
        let after = fill(&mut slabs, 2, ALIGN, Want::Zeroed, &mut made);
        assert_eq!(after.iter().map(|p| (p.1, p.2.dirty)).collect::<Vec<_>>(), [(2 * ALIGN, false), (3 * ALIGN, false)]);
        // A clean tail stays distinct until reuse is allowed.
        let mut f = Free { next: 6 * ALIGN, zeroing: 2 * ALIGN, ..Free::default() };
        f.zeroed(4 * ALIGN, 2 * ALIGN);
        assert_eq!((f.next, f.clean.bytes, f.zeroing), (6 * ALIGN, 2 * ALIGN, 0));
        assert_eq!(f.take(3 * ALIGN, Want::Zeroed), Some((4 * ALIGN, false)));
        assert_eq!((f.next, f.clean.bytes), (7 * ALIGN, 0));
        drop((all, placing, during, after));
    }

    #[test]
    fn older_heaps_are_filled_before_a_new_one_is_made() {
        let c = counts();
        let mut slabs = Slabs::<u32>::new(c);
        let mut made = 0;
        let mut first = fill(&mut slabs, 16, ALIGN, Want::Any, &mut made);
        set_next_of(&slabs, HEAP);
        let second = fill(&mut slabs, 1, ALIGN, Want::Any, &mut made);
        assert_eq!((made, second[0].0, second[0].1), (2, 2, 0));
        // One copy of the first heap goes, buffer and all.
        let (_, at, mut gone) = first.remove(7);
        let lease = gone.take_lease().unwrap();
        drop((gone, lease));
        // The second heap is full: the first's range is used again.
        set_next_of(&slabs, HEAP);
        let again = fill(&mut slabs, 1, ALIGN, Want::Any, &mut made).pop().unwrap();
        assert_eq!((again.0, again.1, made), (1, at, 2));
        drop((first, second, again));
    }

    fn set_next_of(slabs: &Slabs<u32>, next: u64) {
        lock(&slabs.now.as_ref().unwrap().free).next = next;
    }

    #[test]
    fn a_heap_whose_copies_and_buffers_all_went_is_let_go() {
        let c = counts();
        let mut slabs = Slabs::<u32>::new(c);
        let mut made = 0;
        let mut first = fill(&mut slabs, 16, ALIGN, Want::Any, &mut made);
        set_next_of(&slabs, HEAP);
        let second = fill(&mut slabs, 1, ALIGN, Want::Any, &mut made);
        assert_eq!(c.kept.load(Relaxed), 2 * HEAP);
        let leases: Vec<_> = first.iter_mut().map(|p| p.2.take_lease().unwrap()).collect();
        // The copies go, their buffers not yet: the heap stays.
        drop(first);
        assert_eq!(c.kept.load(Relaxed), 2 * HEAP);
        assert_eq!(c.dirty.load(Relaxed), 0);
        // The buffers go; the last takes the heap with it, and its ranges
        // to zero leave the count.
        drop(leases);
        assert_eq!(c.kept.load(Relaxed), HEAP);
        assert_eq!(c.dirty.load(Relaxed), 0);
        assert_eq!(c.live.load(Relaxed), ALIGN);
        let next = fill(&mut slabs, 1, ALIGN, Want::Any, &mut made).pop().unwrap();
        assert_eq!((next.0, next.1), (2, ALIGN));
        assert!(slabs.older.iter().all(|w| w.strong_count() == 0));
        drop((second, next));
    }

    #[test]
    fn mixed_sizes_reuse_coalesced_ranges() {
        let c = counts();
        let mut slabs = Slabs::<u32>::new(c);
        let mut made = 0;
        let mut small = fill(&mut slabs, 16, ALIGN, Want::Any, &mut made);
        // Four neighbours go: one range of 256 KiB.
        let leases: Vec<_> = small.drain(4..8).map(|mut p| p.2.take_lease().unwrap()).collect();
        drop(leases);
        let slab = slabs.now.clone().unwrap();
        assert_eq!(lock(&slab.free).dirty.ranges, [(4 * ALIGN, 4 * ALIGN)]);
        set_next_of(&slabs, HEAP);
        let big = slabs.place_with_gone(4 * ALIGN - 1, Want::Any, false, || unreachable!()).placed.unwrap();
        assert_eq!((big.1, big.2.dirty), (4 * ALIGN, true));
        assert_eq!(lock(&slab.free).dirty.bytes, 0);
        drop((small, big));
    }

    /// Places 200,000 copies of 64 KiB, the `n`th let go `life(n)` copies
    /// later (never for `None`), and checks after each that the heaps kept
    /// stay within twice the most copies alive so far, the slack and the
    /// heap being filled. With `reuse`, a copy's buffer goes with it.
    /// Returns the copies placed, those left to commit, and the bytes of
    /// copies alive and of heaps kept at the end.
    fn churn(reuse: bool, life: impl Fn(u32) -> Option<u32>) -> (u32, u32, u64, u64) {
        let c = counts();
        let mut slabs = Slabs::<u32>::new(c);
        let mut alive: std::collections::BTreeMap<u32, Vec<(Placed<u32>, Option<Lease<u32>>)>> = Default::default();
        let mut forever = Vec::new();
        let (mut placed, mut committed, mut most) = (0, 0, 0);
        for n in 0..200_000u32 {
            alive.remove(&n);
            match slabs.place_with_gone(ALIGN, Want::Any, false, || Some(n)).placed {
                Some((_, _, mut p)) => {
                    placed += 1;
                    let lease = if reuse { p.take_lease() } else { None };
                    match life(n) {
                        Some(l) => alive.entry(n + l.max(1)).or_default().push((p, lease)),
                        None => forever.push((p, lease)),
                    }
                }
                None => committed += 1,
            }
            let (live, kept) = (c.live.load(Relaxed), c.kept.load(Relaxed));
            most = most.max(live);
            assert!(
                kept <= 2 * most + SLACK + HEAP,
                "kept {kept} most alive {most} at {n}"
            );
        }
        (
            placed,
            committed,
            c.live.load(Relaxed),
            c.kept.load(Relaxed),
        )
    }

    /// Copies let go after a few hundred others, as a frame's are: all are
    /// placed.
    #[test]
    fn short_lived_copies_are_all_placed() {
        for reuse in [false, true] {
            let (placed, committed, _, kept) = churn(reuse, |n| Some(200 + n % 300));
            assert_eq!((placed, committed), (200_000, 0));
            // The copies of about two heaps alive at the end.
            assert!(kept <= 3 * HEAP, "kept {kept}");
        }
    }

    /// Lifetimes from one copy to about 100,000, spread: the heaps kept stay
    /// within the bound, and every copy is placed or committed.
    #[test]
    fn staggered_lifetimes_stay_within_the_bound() {
        for reuse in [false, true] {
            let (placed, committed, _, _) = churn(reuse, |n| Some(n.wrapping_mul(2_654_435_761) % 100_000));
            assert_eq!(placed + committed, 200_000);
        }
    }

    /// One copy in seven kept for good pins every heap: without reuse, past
    /// the bound the rest are committed on their own; with it, the ranges
    /// of the others are placed again, every copy is placed, and the heaps
    /// kept hold little more than the copies alive.
    #[test]
    fn copies_kept_for_good_pin_heaps_only_without_reuse() {
        let (placed, committed, _, _) = churn(false, |n| (n % 7 != 0).then_some(300));
        assert!(
            placed > 0 && committed > 0,
            "placed {placed} committed {committed}"
        );
        let (placed, committed, live, kept) = churn(true, |n| (n % 7 != 0).then_some(300));
        assert_eq!((placed, committed), (200_000, 0));
        assert!(kept <= live + 3 * HEAP, "kept {kept} live {live}");
    }
}
