//! The game's memory ("Memory" in docs/PC_SYSTEM.md): ranges of addresses from Windows, with memory behind what is in use.
//!
//! The console's program puts its ranges together from pages of 64 KiB by hand, some of them at two addresses, one for each processor. Here a
//! range is a range: the heaps have memory at once, in pieces the card can be shown ([`pieces`]), what is streamed gets it as it comes
//! ([`super::streamed`]), the heap both processors use as it is handed out, and the pool of the render targets has none: each of those is a
//! texture on the card, and its address no more than a name.
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};
use std::time::Instant;

use windows::Win32::Foundation::{E_INVALIDARG, S_OK};
use windows::Win32::System::Memory::{
    MEM_ADDRESS_REQUIREMENTS, MEM_COMMIT, MEM_DECOMMIT, MEM_EXTENDED_PARAMETER, MEM_RESERVE,
    MemExtendedParameterAddressRequirements, PAGE_NOACCESS, PAGE_READWRITE, VIRTUAL_ALLOCATION_TYPE, VirtualAlloc, VirtualAlloc2, VirtualFree,
};
use windows::core::HRESULT;

use super::imports::Ours;
use super::pieces;
use crate::render::slow::{self, On};

pub(super) const PAGE: usize = 64 << 10;

/// The game packs some addresses into 40 bits; what lies below 4 GiB is left to those who need it.
const LOWEST: usize = 1 << 32;
const HIGHEST: usize = (1 << 40) - 1;

/// New addresses the game can name, which begin on `align` (0: on a page of 64 KiB).
fn addresses(bytes: usize, align: usize, kind: VIRTUAL_ALLOCATION_TYPE) -> Option<usize> {
    let mut limits = MEM_ADDRESS_REQUIREMENTS {
        LowestStartingAddress: LOWEST as *mut c_void,
        HighestEndingAddress: HIGHEST as *mut c_void,
        Alignment: align,
    };
    let mut parameter = MEM_EXTENDED_PARAMETER::default();
    parameter.Anonymous1._bitfield = MemExtendedParameterAddressRequirements.0 as u64;
    parameter.Anonymous2.Pointer = (&raw mut limits).cast();
    let access = if kind.contains(MEM_COMMIT) { PAGE_READWRITE } else { PAGE_NOACCESS };
    // SAFETY: new addresses of Windows' choice; the limits live through the call.
    let at = unsafe { VirtualAlloc2(None, None, bytes, kind, access.0, Some(&mut [parameter])) } as usize;
    if at == 0 {
        tracing::error!("memory: Windows gave no range of {bytes:#x} bytes: {}", windows::core::Error::from_thread());
    }
    (at != 0).then_some(at)
}

/// A range of addresses that begins on `align` (0: on a page of 64 KiB), with memory behind all of it or none.
pub(super) fn range(bytes: usize, align: usize, memory: bool) -> Option<usize> {
    addresses(bytes, align, if memory { MEM_RESERVE | MEM_COMMIT } else { MEM_RESERVE })
}

/// Memory behind whole pages of a range; what is there stays as it is.
pub(super) fn commit(at: usize, bytes: usize) -> bool {
    let began = Instant::now();
    // SAFETY: pages of a range of ours ([`range`]).
    let done = !unsafe { VirtualAlloc(Some(at as *const c_void), bytes, MEM_COMMIT, PAGE_READWRITE) }.is_null();
    if !done {
        tracing::error!("memory: Windows gave none for {bytes:#x} bytes at {at:#x}: {}", windows::core::Error::from_thread());
    }
    slow::spent(On::Memory, began.elapsed());
    done
}

static PINNED_DECOMMIT_SKIPS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EmptyResult {
    freed: usize,
    pinned: usize,
    failed: usize,
}

/// Decommits `[at, at + bytes)`. When Windows returns `E_INVALIDARG` (`0x80070057`), which happens
/// when one or more 64 KiB granules were pinned by `ID3D12Device13::OpenExistingHeapFromAddress1`
/// (`render::space`), retries granule-by-granule so unpinned neighbor pages are still reclaimed.
fn empty_with<F>(at: usize, bytes: usize, mut decommit: F) -> EmptyResult
where
    F: FnMut(usize, usize) -> windows::core::Result<()>,
{
    if bytes == 0 {
        return EmptyResult { freed: 0, pinned: 0, failed: 0 };
    }
    match decommit(at, bytes) {
        Ok(()) => EmptyResult { freed: bytes, pinned: 0, failed: 0 },
        Err(e) if e.code() == E_INVALIDARG => {
            if bytes <= PAGE {
                return EmptyResult { freed: 0, pinned: bytes, failed: 0 };
            }
            let (mut freed, mut pinned, mut failed) = (0usize, 0usize, 0usize);
            let end = at.saturating_add(bytes);
            let mut page = at;
            while page < end {
                let len = (end - page).min(PAGE);
                match decommit(page, len) {
                    Ok(()) => freed += len,
                    Err(pe) if pe.code() == E_INVALIDARG => pinned += len,
                    Err(pe) => {
                        failed += len;
                        tracing::error!("memory: {len:#x} bytes at {page:#x} did not go back: {pe}");
                    }
                }
                page = page.saturating_add(PAGE);
            }
            EmptyResult { freed, pinned, failed }
        }
        Err(e) => {
            tracing::error!("memory: {bytes:#x} bytes at {at:#x} did not go back: {e}");
            EmptyResult { freed: 0, pinned: 0, failed: bytes }
        }
    }
}

/// Gives it back, and what was in it is gone.
pub(super) fn empty(at: usize, bytes: usize) {
    let began = Instant::now();
    let res = empty_with(at, bytes, |addr, len| {
        // SAFETY: pages of a range of ours that nobody uses any more (the caller's).
        unsafe { VirtualFree(addr as *mut c_void, len, MEM_DECOMMIT) }
    });
    if res.pinned > 0 {
        let n = PINNED_DECOMMIT_SKIPS.fetch_add(1, Relaxed) + 1;
        if n == 1 {
            tracing::info!(
                "memory: {:#x} bytes at {at:#x} stayed committed (D3D12-pinned granule; reclaimed {:#x} unpinned bytes; further skips logged at debug)",
                res.pinned,
                res.freed,
            );
        } else {
            tracing::debug!(
                "memory: skipped decommit of {:#x} D3D12-pinned bytes at {at:#x} (reclaimed {:#x} bytes, skip #{n})",
                res.pinned,
                res.freed,
            );
        }
    }
    slow::spent(On::Memory, began.elapsed());
}

/// In place of the console's function for ranges of addresses. The game also says there which processor uses the range and how, which makes no
/// difference on a PC.
extern "system" fn region(at: usize, bytes: usize, kind: u32, by: u64, access: u32) -> usize {
    /// Pages of 2 MiB; with the other, of 64 KiB.
    const LARGE: u32 = 0x2000_0000;
    const MIDDLE: u32 = 0x40_0000;
    /// How the game asks for the heap that both processors use, and for its others.
    const SHARED: (u64, u32) = (0x283, 0x2404);
    const OTHERS: (u64, u32) = (0x183, 0x2_2004);
    if at != 0 {
        tracing::error!("memory: the game wants {bytes:#x} bytes at {at:#x} ({kind:#x}, {by:#x}, {access:#x}), and nothing of ours does that");
        return 0;
    }
    let align = if kind & (LARGE | MIDDLE) == LARGE { 2 << 20 } else { 0 };
    let new = match (by, access) {
        SHARED => Heap::new(bytes, align).map(|heap| HEAP.get_or_init(|| heap).at),
        OTHERS => pieces::new(bytes, align),
        _ => range(bytes, align, kind & MEM_COMMIT.0 != 0),
    };
    new.unwrap_or(0)
}

// ---- The heap both processors use ----------------------------------------------------------------------------------------------------------

/// Installed RAM includes the part reserved by firmware on a 16 GiB machine.
fn physical_memory() -> u64 {
    use windows_sys::Win32::System::SystemInformation::{GetPhysicallyInstalledSystemMemory, GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut kib = 0;
    // SAFETY: both queries write to local storage of the required size.
    unsafe {
        if GetPhysicallyInstalledSystemMemory(&mut kib) != 0 {
            return kib.saturating_mul(1024);
        }
        let mut all = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if GlobalMemoryStatusEx(&mut all) != 0 { all.ullTotalPhys } else { 0 }
    }
}

/// Larger pieces need fewer synchronous opens. They stay committed even after the card evicts them.
fn piece_bytes(ram: u64, asked: Option<&str>) -> usize {
    if ram < 16 << 30 || asked.map(str::trim) == Some("16") { 16 << 20 } else { 32 << 20 }
}

/// It has more addresses than anything the game puts there needs, and a piece of memory from the first time something in it is handed out. That
/// stays: the card may look at it.
struct Heap {
    at: usize,
    bytes: usize,
    piece: usize,
    /// For each piece whether it is there.
    filled: Box<[AtomicBool]>,
    /// Somebody puts some there.
    filling: Mutex<()>,
    /// Blocks that lie in two pieces, which the card cannot be shown.
    across: AtomicU64,
}

static HEAP: OnceLock<Heap> = OnceLock::new();

impl Heap {
    fn new(bytes: usize, align: usize) -> Option<Heap> {
        let asked = larp_core::switch::word("LARP_PC_HEAP_PIECE_MB", &["16", "32"]);
        let piece = piece_bytes(physical_memory(), asked);
        Self::with_piece(bytes, align, piece)
    }

    fn with_piece(bytes: usize, align: usize, piece: usize) -> Option<Heap> {
        debug_assert!(piece.is_power_of_two());
        let at = range(bytes, align.max(piece), false)?;
        let filled = (0..bytes.div_ceil(piece)).map(|_| AtomicBool::new(false)).collect();
        Some(Heap { at, bytes, piece, filled, filling: Mutex::new(()), across: AtomicU64::new(0) })
    }

    /// `bytes` at `at` were handed out: there is memory then.
    fn used(&self, at: usize, bytes: usize) -> bool {
        let (from, to) = (at - self.at, (at - self.at + bytes.max(1)).min(self.bytes));
        let shift = self.piece.trailing_zeros();
        let (first, last) = (from >> shift, (to - 1) >> shift);
        let there = |n: usize| self.filled[n].load(Acquire);
        if !(first..=last).all(there) {
            let _one = self.filling.lock().unwrap_or_else(PoisonError::into_inner);
            let mut n = first;
            while n <= last {
                // (What is missing in a row becomes one piece: so the first block over it lies in one, whatever its size.)
                let end = (n..=last).find(|&n| there(n)).unwrap_or(last + 1);
                if end > n {
                    if !pieces::fill(self.at + n * self.piece, (end * self.piece).min(self.bytes) - n * self.piece) {
                        return false;
                    }
                    self.filled[n..end].iter().for_each(|piece| piece.store(true, Release));
                }
                n = end + 1;
            }
        }
        if first != last && pieces::around(at).is_none_or(|piece| piece.to < self.at + to) {
            self.across.fetch_add(1, Relaxed);
        }
        true
    }

    fn line(&self) -> String {
        let pieces = self.filled.iter().filter(|piece| piece.load(Relaxed)).count();
        format!("the heap for both processors has {} MiB, {} blocks in two pieces of it", pieces * self.piece >> 20, self.across.load(Relaxed))
    }
}

/// Where the engine keeps such a heap: its first address, the book of what is free, and the size of the pages no block may cross (0: it may), which
/// the engine uses for other memory. And what it does with them.
mod heap {
    pub const AT: usize = 0x20;
    pub const FREE: usize = 0x38;
    pub const PAGES: usize = 0x78;
    pub const LOCK: usize = 0x71B_FA88;
    pub const TAKE: usize = 0x4B40;
    pub const GIVE: usize = 0x4D9_DAB0;
    /// The place for a block, from the heap's beginning on, or `u32::MAX`.
    pub const FIND: usize = 0x10C_A6D0;
    pub const GIVE_BACK: usize = 0x53E_A000;
}

/// The function by which a heap of the engine's hands out memory (0: no room). In the shared one a block lies in one piece, if it fits into one, and
/// has memory then.
extern "system" fn hand_out(object: usize, bytes: usize, align: usize) -> usize {
    let base = super::base();
    // SAFETY: the engine's functions, its lock and its object, as its own function used them.
    unsafe {
        let lock = |rva: usize| std::mem::transmute::<usize, extern "system" fn(usize)>(base + rva)(base + heap::LOCK);
        let find = std::mem::transmute::<usize, extern "system" fn(usize, usize, usize) -> u32>(base + heap::FIND);
        let start = ((object + heap::AT) as *const usize).read();
        let shared = HEAP.get().filter(|shared| shared.at == start);
        lock(heap::TAKE);
        if let Some(shared) = shared {
            ((object + heap::PAGES) as *mut usize).write(if bytes <= shared.piece { shared.piece } else { 0 });
        }
        let found = find(object + heap::FREE, bytes.max(1), if align == 0 { 16 } else { align });
        lock(heap::GIVE);
        if found == u32::MAX {
            return 0;
        }
        let at = start + found as usize;
        if shared.is_some_and(|shared| !shared.used(at, bytes)) {
            std::mem::transmute::<usize, extern "system" fn(usize, usize)>(base + heap::GIVE_BACK)(object, at);
            return 0;
        }
        at
    }
}

/// What is known of the shared heap, for the log.
pub(crate) fn line() -> String {
    HEAP.get().map_or_else(|| "there is no heap for both processors yet".into(), Heap::line)
}

// ---- The render targets' pool --------------------------------------------------------------------------------------------------------------

// Darner 1427d03 (GPL-3.0-or-later).
/// How many pages the game may lay its render targets over at one time: 3 GiB of them. The engine stops the game (int3 at +0x2473E88) where it needs
/// more at once: 2406 MiB for a scene of 3840x2160 with every quality option at its most, so 2 GiB ended each such start. They are numbers and addresses,
/// no memory.
const POOL_PAGES: usize = 0xC000;
/// The table of the pages' numbers, moved to where that many fit.
static POOL_TABLE: AtomicUsize = AtomicUsize::new(0);

/// The pool as a whole. The pages have numbers, by which the engine sees which targets lie over one another, and nothing else.
extern "system" fn pool() -> u32 {
    // SAFETY: the table [`install`] made.
    let table = unsafe { std::slice::from_raw_parts_mut(POOL_TABLE.load(Relaxed) as *mut u64, POOL_PAGES) };
    table.iter_mut().zip(1..).for_each(|(page, number)| *page = number);
    POOL_PAGES as u32
}
/// The ranges of the pool, each from where to where.
static POOL_RANGES: RwLock<Vec<[usize; 2]>> = RwLock::new(Vec::new());

pub(crate) extern "system" fn pool_range(bytes: usize) -> usize {
    let Some(at) = range(bytes, 0, false) else { return 0 };
    POOL_RANGES.write().unwrap_or_else(PoisonError::into_inner).push([at, at + bytes]);
    at
}

/// An address of the pool's, where the processor has no memory: what lies there is the card's alone.
pub(crate) fn in_pool(at: u64) -> bool {
    POOL_RANGES.read().unwrap_or_else(PoisonError::into_inner).iter().any(|[from, to]| (*from as u64..*to as u64).contains(&at))
}

// The pages' books are Xiaohu's (`larpxiaohu/xiaohu-launcher` v4.2.4, GPL-3.0-or-later).
/// The engine lays page `number` of the pool behind the 64 KiB at `at`. Ours are textures by themselves: this is only to know which of them the console
/// has in the same memory ([`pool_pages_of`]).
extern "system" fn pool_page(at: usize, number: u64) {
    if !crate::render::wants_pool_pages() {
        return;
    }
    let before = POOL_MAPPED.lock().unwrap_or_else(PoisonError::into_inner).insert(at / PAGE, number);
    if before != Some(number) {
        if before.is_some() {
            POOL_MOVED_IN.store(crate::render::frame_now(), Relaxed);
        }
        POOL_CHANGES.fetch_add(1, Release);
    }
}

/// Which page lies behind which 64 KiB of the pool's addresses, if somebody wants to know; how often that changed, and in which frame another page came
/// behind an address at last (0: never).
static POOL_MAPPED: Mutex<BTreeMap<usize, u64>> = Mutex::new(BTreeMap::new());
static POOL_CHANGES: AtomicU64 = AtomicU64::new(0);
static POOL_MOVED_IN: AtomicU32 = AtomicU32::new(0);

/// What was written until this frame may lie on other pages than those known now.
pub(crate) fn pool_moved_in() -> u32 {
    POOL_MOVED_IN.load(Relaxed)
}

/// As long as this stays, so do the answers of [`pool_pages_of`].
pub(crate) fn pool_changes() -> u64 {
    POOL_CHANGES.load(Acquire)
}

/// The numbers of the pages behind `bytes` at `at` in the pool, rising. `None`: nobody knows them all, or two are the same, or one is none of the
/// table's ([`pool`]): then they are no pages' numbers.
pub(crate) fn pool_pages_of(at: u64, bytes: u64) -> Option<Arc<[u64]>> {
    if bytes == 0 || !in_pool(at) {
        return None;
    }
    pages_of(&POOL_MAPPED.lock().unwrap_or_else(PoisonError::into_inner), at, bytes)
}

fn pages_of(mapped: &BTreeMap<usize, u64>, at: u64, bytes: u64) -> Option<Arc<[u64]>> {
    let (first, last) = (at as usize / PAGE, at.checked_add(bytes.checked_sub(1)?)? as usize / PAGE);
    let mut pages: Vec<u64> = mapped.range(first..=last).map(|(_, &number)| number).collect();
    pages.sort_unstable();
    let known = pages.len() == last - first + 1 && pages.windows(2).all(|two| two[0] != two[1]) && pages.last().is_some_and(|&n| n <= POOL_PAGES as u64);
    known.then(|| pages.into())
}

// ---- The block of the frames' data ---------------------------------------------------------------------------------------------------------

/// Where the engine keeps the block: its device, the block and how much of it comes before the frames' data, the object for the three parts
/// of those and the parts themselves.
mod place {
    pub const DEVICE: usize = 0x75D_F048;
    pub const BLOCK: usize = 0x75D_F188;
    pub const BEFORE: usize = 0x75D_F190;
    pub const OBJECT: usize = 0x75D_F0E8;
    pub const PARTS: [usize; 3] = [0x75D_F140, 0x75D_F148, 0x75D_F150];
    /// The first part once more.
    pub const FIRST: usize = 0x75D_F138;
    /// The engine's description of a buffer.
    pub const DESCRIBE: usize = 0x32_0090;
    pub const RESOURCE: usize = 0x63F_A690;
}

/// Sets the block up: two parts the engine keeps to itself, then the three of the frames' data, with a buffer over them. (Those move into the
/// renderer's memory before anything is written, see `render::hooks::arena`.)
extern "system" fn frames(own: usize, more: usize, first: usize, second: usize, third: usize) -> bool {
    let (before, of_frames) = (own + more, first + second + third);
    let Some(block) = range(before + of_frames, 0, true) else { return false };
    let base = super::base();
    let parts = [block + before, block + before + first, block + before + first + second];
    /// A plain buffer, as Direct3D describes it.
    #[repr(C)]
    struct Buffer {
        kind: u32,
        align: u64,
        bytes: u64,
        height: u32,
        depth_and_mips: [u16; 2],
        format: u32,
        samples: [u32; 2],
        layout: u32,
        flags: u32,
        more: [u32; 3],
    }
    let buffer = Buffer { kind: 1, align: 0, bytes: of_frames as u64, height: 1, depth_and_mips: [1; 2], format: 0, samples: [1, 0], layout: 1, flags: 0x2_0004, more: [0; 3] };
    let mut made = 0usize;
    // SAFETY: the engine's own variables, device and function, as its function used them; it runs once, before anything reads them.
    unsafe {
        let write = |rva: usize, value: usize| ((base + rva) as *mut usize).write(value);
        write(place::BLOCK, block);
        write(place::BEFORE, before);
        write(place::FIRST, parts[0]);
        place::PARTS.iter().zip(parts).for_each(|(&rva, at)| write(rva, at));
        let device = ((base + place::DEVICE) as *const *const *const usize).read();
        type Placed = extern "system" fn(*const *const usize, usize, *const Buffer, u32, usize, usize, *mut usize) -> HRESULT;
        let placed = std::mem::transmute::<usize, Placed>((*device).add(0x428 / 8).read());
        let done = placed(device, parts[0], &buffer, u32::MAX, 0, base + place::RESOURCE, &mut made);
        if done.is_err() {
            tracing::error!("memory: no buffer over the frames' data: {done}");
            return false;
        }
        type Describe = extern "system" fn(usize, u32, u32, u32, u32, u8, u8, u8);
        let describe = std::mem::transmute::<usize, Describe>(base + place::DESCRIBE);
        describe(base + place::OBJECT, (of_frames / 4) as u32, 4, 1, 0x19F, 1, 0x27, 0);
        write(place::OBJECT + 0x20, made);
        write(place::OBJECT + 0x38, parts[0]);
    }
    true
}

// ---- Small things --------------------------------------------------------------------------------------------------------------------------

unsafe extern "C" {
    fn _aligned_malloc(bytes: usize, align: usize) -> *mut c_void;
    fn _aligned_free(at: *mut c_void);
}

/// Pieces the game gave back, for the next that wants as many bytes: the card may have been shown one, and it stays open.
static GIVEN_BACK: Mutex<Vec<pieces::Piece>> = Mutex::new(Vec::new());

/// The allocator beneath the game's own. The alignment is in the attributes, as a power of two. What it is asked for is whole pages of 64 KiB, some
/// of them for the card, fifteen times or so while the game starts: each is a piece of its own.
extern "system" fn plain(bytes: usize, attributes: u64) -> *mut c_void {
    let align = 1usize << (attributes >> 24 & 0x1F).max(4);
    if align < PAGE {
        // SAFETY: a plain allocation.
        return unsafe { _aligned_malloc(bytes, align) };
    }
    let mut back = GIVEN_BACK.lock().unwrap_or_else(PoisonError::into_inner);
    let fits = |piece: &pieces::Piece| piece.to - piece.from == bytes.next_multiple_of(PAGE) && piece.from.is_multiple_of(align);
    match back.iter().position(fits) {
        Some(n) => back.swap_remove(n).from as *mut c_void,
        None => pieces::new(bytes.max(1), align).unwrap_or(0) as *mut c_void,
    }
}
extern "system" fn plain_back(at: *mut c_void, _attributes: u64) {
    match pieces::around(at as usize) {
        Some(piece) => GIVEN_BACK.lock().unwrap_or_else(PoisonError::into_inner).push(piece),
        // SAFETY: from [`plain`], or nothing.
        None => unsafe { _aligned_free(at) },
    }
}

/// (How much of its address space the console's program wants the card to see: all, here.)
extern "system" fn all_of_it(_: usize) -> HRESULT {
    S_OK
}

/// The game's own allocator, which stood behind the console's names for one (its program names them as `__XMemAllocationHooks__`).
const ALLOCATE: usize = 0x4DE_B420;
const FREE: usize = 0x4E3_8EC0;

/// Bytes and what kind of them, and back.
pub(crate) type Allocate = extern "system" fn(usize, u64) -> *mut c_void;
pub(crate) type Free = extern "system" fn(*mut c_void, u64);

/// The game's own allocator.
///
/// # Safety
/// The game's program is mapped at `base`, of the build this is for, for good.
pub(crate) unsafe fn allocator(base: usize) -> (Allocate, Free) {
    // SAFETY: two functions of that program, with these signatures.
    unsafe { (std::mem::transmute::<usize, Allocate>(base + ALLOCATE), std::mem::transmute::<usize, Free>(base + FREE)) }
}

/// What stands in the game's address slots.
pub(super) fn imports(base: usize) -> Vec<Ours> {
    vec![
        ("xmem.dll", "XMemVirtualAlloc", region as *const () as usize),
        ("xmem.dll", "XMemAlloc", base + ALLOCATE),
        ("xmem.dll", "XMemFree", base + FREE),
        ("xmem.dll", "XMemAllocDefault", plain as *const () as usize),
        ("xmem.dll", "XMemFreeDefault", plain_back as *const () as usize),
        ("d3d12_xs.dll", "D3D12ConfigureVirtualMemoryX", all_of_it as *const () as usize),
    ]
}

/// Sizes in the game's table of its heaps, what stands there and what they get: three of the smaller console's are the larger one's (see
/// [`SHARED_PAGES`]), and the heap both processors use is as large as its allocator can count, for either.
const HEAP_SIZES: [(usize, u64, u64); 5] = [
    (0x618_6258, 0x48A0_0000, 0x4940_0000),
    (0x618_6278, 0x0C20_0000, 0x2330_0000),
    (0x618_6280, 0x1020_0000, 0x2540_0000),
    (0x618_6268, 0x4FD0_0000, 0xF000_0000),
    (0x618_62B8, 0x8970_0000, 0xF000_0000),
];
/// On the smaller console the engine's pools share 220 MiB: each has a range of addresses, and pages are put behind whichever part is in use. On the
/// larger one, and here for either, each has memory of its own. This is where the engine says how many bytes they share (`mov eax, …`).
const SHARED_PAGES: (usize, [u8; 5], [u8; 5]) = (0x221_6BFD, [0xB8, 0x00, 0x00, 0xC0, 0x0D], [0xB8, 0x00, 0x00, 0x00, 0x00]);
/// The table of the pool's pages and the instructions that name it (`lea r11, [table]`).
const TABLE: usize = 0x75E_AEE0;
const TABLE_NAMED: [usize; 3] = [0x247_3FA1, 0x247_4079, 0x247_40EC];

/// # Safety
/// `base` is where the game's program is mapped, of the build this is for, and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    // SAFETY (all of it): functions, code and data of the build's, each compared with what it should be before it is written.
    unsafe {
        let replace = |rva: usize, entry: &[u8], ours: usize| larp_loader::replace(base + rva, entry, ours).map_err(|e| format!("the memory function at +{rva:x}: {e}"));
        replace(0x1D4_88A0, &[0x56, 0x48, 0x83, 0xEC, 0x20], pool as *const () as usize)?;
        replace(0x5EB_1FA0, &[0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xCA], pool_range as *const () as usize)?;
        replace(0x247_4660, &[0x48, 0x83, 0xEC, 0x28, 0x4C, 0x8D, 0x44, 0x24, 0x20], pool_page as *const () as usize)?;
        replace(0x1E8_6440, &[0x55, 0x41, 0x57, 0x41, 0x56], frames as *const () as usize)?;
        replace(0x221_A620, &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28], hand_out as *const () as usize)?;
        for (rva, was, gets) in HEAP_SIZES {
            larp_loader::patch(base + rva, &was.to_le_bytes(), &gets.to_le_bytes()).map_err(|e| format!("a heap's size at +{rva:x}: {e}"))?;
        }
        let (rva, was, gets) = SHARED_PAGES;
        larp_loader::patch(base + rva, &was, &gets).map_err(|e| format!("the pools' shared pages: {e}"))?;
        let table = larp_loader::near_data(base + TABLE, POOL_PAGES * 8).map_err(|e| format!("the pool's table: {e}"))?;
        for rva in TABLE_NAMED {
            let named = |at: usize| {
                let mut code = [0x4C, 0x8D, 0x1D, 0, 0, 0, 0];
                code[3..].copy_from_slice(&((at as i64 - (base + rva + 7) as i64) as i32).to_le_bytes());
                code
            };
            larp_loader::patch(base + rva, &named(base + TABLE), &named(table)).map_err(|e| format!("the pool's table at +{rva:x}: {e}"))?;
        }
        POOL_TABLE.store(table, Relaxed);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Memory::{MEM_RELEASE, MEMORY_BASIC_INFORMATION, VirtualQuery};

    use super::*;

    fn is_there(at: usize) -> bool {
        let mut what = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: asks about an address, into a place of ours.
        unsafe { VirtualQuery(Some(at as *const c_void), &mut what, size_of_val(&what)) };
        what.State == MEM_COMMIT && what.Protect == PAGE_READWRITE
    }

    #[test]
    fn ranges_lie_where_the_game_can_name_them() {
        let plain = region(0, 0x30_0000, 0x2000_3000, 0x181, 4);
        assert!(plain >= LOWEST && plain + 0x30_0000 <= HIGHEST && plain.is_multiple_of(2 << 20) && is_there(plain));
        let none = region(0, 24 << 30, 0x2040_2000, 0x21, 4);
        assert!(none >= LOWEST && none.is_multiple_of(PAGE) && !is_there(none));
        assert!(commit(none + PAGE, PAGE) && is_there(none + PAGE) && !is_there(none + 2 * PAGE));
        // SAFETY: memory from the line above.
        unsafe { ((none + PAGE) as *mut u8).write(1) };
        empty(none + PAGE, PAGE);
        assert!(!is_there(none + PAGE));
        assert_eq!(region(plain, PAGE, 0x1000, 0, 4), 0);
        for at in [plain, none] {
            // SAFETY: ranges of this test's.
            unsafe { VirtualFree(at as *mut c_void, 0, MEM_RELEASE) }.unwrap();
        }
    }

    #[test]
    fn shared_heap_clamps_small_hosts_and_accepts_a_smaller_piece_on_large_hosts() {
        for ram in [0, (16 << 30) - 1, 16 << 30, 64 << 30] {
            let default = if ram < 16 << 30 { 16 } else { 32 };
            for (asked, size) in [(None, default), (Some(" 16 "), 16), (Some("32"), default), (Some("64"), default), (Some("bad"), default)] {
                assert_eq!(piece_bytes(ram, asked), size << 20);
            }
        }
    }

    #[test]
    fn the_shared_heap_has_memory_where_it_is_handed_out() {
        for piece in [16 << 20, 32 << 20] {
            check_shared_heap(piece);
        }
    }

    fn check_shared_heap(piece: usize) {
        // (Its last piece is a short one.)
        let bytes = 20 * piece + 3 * PAGE;
        let heap = Heap::with_piece(bytes, 2 << 20, piece).unwrap();
        let at = heap.at;
        let there = || (0..=20).filter(|n| is_there(at + n * piece)).collect::<Vec<_>>();
        assert!(at.is_multiple_of(piece) && there().is_empty());
        assert!(heap.used(at + piece - 16, 16) && heap.used(at + PAGE, 100) && heap.used(at, 0));
        assert_eq!((there(), heap.across.load(Relaxed)), (vec![0], 0));
        // The first block over several has them in one, the next over that one and another does not.
        let ends = |n: usize| pieces::around(at + n * piece).map(|p| ((p.from - at) / piece, (p.to - at) / piece));
        assert!(heap.used(at + 3 * piece + 5, 2 * piece) && ends(4) == Some((3, 6)) && heap.across.load(Relaxed) == 0);
        assert!(heap.used(at + 2 * piece + 5, 5 * piece) && ends(2) == Some((2, 3)) && ends(5) == Some((3, 6)) && ends(7) == Some((6, 8)));
        assert_eq!((there(), heap.across.load(Relaxed)), (vec![0, 2, 3, 4, 5, 6, 7], 1));
        assert!(heap.used(at + bytes - 16, 16) && is_there(at + bytes - 1) && pieces::around(at + bytes - 1).unwrap().to == at + bytes);
        assert_eq!(heap.line(), format!("the heap for both processors has {} MiB, 1 blocks in two pieces of it", 8 * piece >> 20));
    }

    #[test]
    fn the_games_heaps_are_pieces() {
        for (by, access, piece) in [(0x183, 0x2_2004, true), (0x283, 0x2004, false), (0x181, 4, false)] {
            let at = region(0, 0x30_0000, 0x2000_3000, by, access);
            assert!(is_there(at) && at.is_multiple_of(2 << 20));
            assert_eq!(pieces::around(at).map(|p| (p.from, p.to)), piece.then_some((at, at + 0x30_0000)));
        }
    }

    #[test]
    fn the_render_targets_have_room_for_the_largest_scene() {
        let mut table = vec![0u64; POOL_PAGES];
        POOL_TABLE.store(table.as_mut_ptr() as usize, Relaxed);
        let pages = pool() as usize;
        POOL_TABLE.store(0, Relaxed);
        assert!(pages == table.len() && pages << 16 > 2406 << 20);
        assert!(table.iter().zip(1..).all(|(page, number)| *page == number));
    }

    #[test]
    fn the_pages_of_a_target_are_known_only_when_all_are() {
        const P: u64 = PAGE as u64;
        // Addresses 10 to 13 show pages 4 to 7 in another order; 20 and 21 the same page; 30 none of the table's.
        let mapped: BTreeMap<usize, u64> = [(10, 7), (11, 4), (12, 6), (13, 5), (20, 9), (21, 9), (30, POOL_PAGES as u64 + 1)].into();
        let of = |at: u64, bytes: u64| pages_of(&mapped, at, bytes);
        assert_eq!(of(10 * P, 4 * P).as_deref(), Some(&[4, 5, 6, 7][..]));
        assert_eq!(of(11 * P + 256, P).as_deref(), Some(&[4, 6][..]), "over the end of a page");
        assert_eq!([of(10 * P, 5 * P), of(20 * P, 2 * P), of(30 * P, P), of(40 * P, P), of(10 * P, 0), of(u64::MAX, 2)], [const { None }; 6]);
        assert_eq!(pool_pages_of(10 * P, P), None, "no address of the pool's");
    }

    #[test]
    fn plain_memory_is_aligned() {
        for power in [0, 4, 12, 16] {
            let at = plain(100, power << 24);
            assert!((at as usize).is_multiple_of(1 << power.max(4)));
            plain_back(at, power << 24);
            // (Whole pages come again for whoever wants as many.)
            assert!(power < 16 || plain(PAGE, power << 24) == at);
        }
        let (one, other) = (plain(100, 16 << 24), plain(100, 16 << 24));
        assert!(one != other && !one.is_null() && !other.is_null());
        plain_back(std::ptr::null_mut(), 0);
    }

    #[test]
    fn empty_reclaims_unpinned_neighbors_when_d3d12_pins_a_granule() {
        let base = 0x1000_0000usize;
        let pinned_page = base + 2 * PAGE;
        let mut calls = Vec::new();
        let res = empty_with(base, 5 * PAGE, |addr, len| {
            calls.push((addr, len));
            let range = addr..addr + len;
            if range.contains(&pinned_page) {
                Err(windows::core::Error::from(E_INVALIDARG))
            } else {
                Ok(())
            }
        });
        assert_eq!(res, EmptyResult { freed: 4 * PAGE, pinned: PAGE, failed: 0 });
        assert_eq!(
            calls,
            vec![
                (base, 5 * PAGE),
                (base, PAGE),
                (base + PAGE, PAGE),
                (base + 2 * PAGE, PAGE),
                (base + 3 * PAGE, PAGE),
                (base + 4 * PAGE, PAGE),
            ]
        );

        let mut single_calls = Vec::new();
        let single = empty_with(pinned_page, PAGE, |addr, len| {
            single_calls.push((addr, len));
            Err(windows::core::Error::from(E_INVALIDARG))
        });
        assert_eq!(single, EmptyResult { freed: 0, pinned: PAGE, failed: 0 });
        assert_eq!(single_calls, vec![(pinned_page, PAGE)]);

        let access_denied = HRESULT(0x8007_0005u32 as i32);
        let other = empty_with(base, 2 * PAGE, |_, _| Err(windows::core::Error::from(access_denied)));
        assert_eq!(other, EmptyResult { freed: 0, pinned: 0, failed: 2 * PAGE });

        let real = region(0, 4 * PAGE, 0x2040_2000, 0x21, 4);
        assert!(real != 0 && commit(real, 4 * PAGE));
        for i in 0..4 {
            assert!(is_there(real + i * PAGE));
        }
        empty(real, 4 * PAGE);
        for i in 0..4 {
            assert!(!is_there(real + i * PAGE));
        }
        // SAFETY: range allocated by this test.
        unsafe { VirtualFree(real as *mut c_void, 0, MEM_RELEASE) }.unwrap();
    }
}
