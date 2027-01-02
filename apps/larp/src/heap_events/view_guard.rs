//! `LARP_VIEW_FINISH_GUARD=report|1` (default ON; `0|off|false` disables; read
//! at start): a bound on the title's view-finish fill of one item
//! (`title+0x50EB750`, called from the view finish job's fill `title+0x31890`,
//! which the `view_finished` hook of this module's parent wraps).
//!
//! **The bug.** The fill builds the key of its object (pool, index in the pool,
//! the slot's generation), hashes it and probes the frame's instance map (u32
//! group count at `+0x876FC48`, groups at the pointer `+0x876FC50`, 0x90 bytes
//! a group: 16 control bytes, then 16 slots of 8 bytes, key u32 first). A match
//! goes on to the draw-bin appends; no match goes to the next group, with no
//! test for an empty byte and no bound: a key the map does not hold keeps the
//! job worker turning forever, everything else waits behind it and the title's
//! watchdog ends the game at 30 s.
//!
//! **The guard.** A detour on the fill itself: before the title's probe, the
//! same key is looked up in the same map, the same way, but over at most every
//! group once (so "absent" here means the title's probe would never end, as
//! long as the map does not change meanwhile). Held: the title's function runs
//! as ever. Absent (twice, the map read again for the second look): with `1`
//! the title's function is not entered for this entry (the entry is left out)
//! and a line names it; with `report` the line is written and the title's
//! function runs as before (the stall then follows; if it returns, the title
//! found what the guard called absent: the must-be-zero counter).
//!
//! **What leaving out does to the picture.** The fill only appends this one
//! instance (one object of one entity) to the draw bins of that entity's item
//! for this one view (main view, a shadow cascade, a reflection: whichever view
//! the finish job is for), for this one frame; the title itself skips the
//! appends when the item's bin is not there. The map is rebuilt every frame;
//! nothing is counted, held or released inside the fill (the job's counts and
//! events are released after the whole fill returns, by `title+0x317F0`). An
//! object the map does not hold has no slot in this frame's instance data, so
//! there is nothing right it could have drawn.
//!
//! Only for the one build whose hash is known; refused with a line for any
//! other.

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// The build these places are for.
const KNOWN_BLAKE3: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// The fill of one view item, and its first instructions (push r15, r14,
/// r13; nothing RIP-relative).
const FILL: usize = 0x50E_B750;
const FILL_ENTRY: [u8; 6] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55];

/// The frame's instance map: the u32 count of groups (a power of two, used
/// as `count - 1` mask), the u32 after it (its entries; only logged), the
/// groups' address.
const MAP_COUNT: usize = 0x876_FC48;
const MAP_ENTRIES: usize = 0x876_FC4C;
const MAP_GROUPS: usize = 0x876_FC50;
const GROUP: usize = 0x90;
/// A count the title could not have built; the guard does not check then.
const MAP_MOST: u32 = 1 << 20;

/// The pools' descriptors (u64 each, by the object's pool byte), the pool
/// byte in the object, a descriptor's stride (u32) and its generation
/// words (u64 address).
const POOLS: usize = 0xABB_E7C0;
const POOL_AT: usize = 0x30;
const STRIDE_AT: usize = 8;
const GENERATIONS_AT: usize = 0x28;
/// The key of no object.
const NO_OBJECT: u32 = 0x1FFFF;

const OFF: usize = 0;
const REPORT: usize = 1;
const ACT: usize = 2;
static MODE: AtomicUsize = AtomicUsize::new(OFF);
static BASE: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// Packed `(groups_48bit | ((log2(count) + 1) << 48))` of the last map span
/// whose `[groups, groups + count * GROUP)` range was verified committed and
/// readable via `VirtualQuery`, avoiding syscalls on steady-state lookups.
static VERIFIED_MAP: AtomicU64 = AtomicU64::new(0);

#[repr(C)]
#[derive(Default)]
struct MemoryBasicInformation {
    base_address: usize,
    allocation_base: usize,
    allocation_protect: u32,
    partition_id: u16,
    region_size: usize,
    state: u32,
    protect: u32,
    kind: u32,
}

const _: () = assert!(size_of::<MemoryBasicInformation>() == 48);

const MEM_COMMIT: u32 = 0x1000;
const PAGE_NOACCESS: u32 = 0x01;
const PAGE_READONLY: u32 = 0x02;
const PAGE_READWRITE: u32 = 0x04;
const PAGE_WRITECOPY: u32 = 0x08;
const PAGE_EXECUTE_READ: u32 = 0x20;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;
const PAGE_EXECUTE_WRITECOPY: u32 = 0x80;
const PAGE_GUARD: u32 = 0x100;

fn is_readable_protect(protect: u32) -> bool {
    if protect & (PAGE_GUARD | PAGE_NOACCESS) != 0 {
        return false;
    }
    matches!(
        protect & 0xFF,
        PAGE_READONLY
            | PAGE_READWRITE
            | PAGE_WRITECOPY
            | PAGE_EXECUTE_READ
            | PAGE_EXECUTE_READWRITE
            | PAGE_EXECUTE_WRITECOPY
    )
}

fn read_mem(address: usize, bytes: &mut [u8]) -> bool {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn ReadProcessMemory(
            process: *mut c_void,
            src: *const c_void,
            dst: *mut c_void,
            len: usize,
            copied: *mut usize,
        ) -> i32;
    }
    if address == 0 || address.checked_add(bytes.len()).is_none() {
        return false;
    }
    let mut copied = 0;
    // SAFETY: `bytes` is writable for its full length.
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            address as *const _,
            bytes.as_mut_ptr().cast(),
            bytes.len(),
            &mut copied,
        )
    };
    ok != 0 && copied == bytes.len()
}

fn map_range_readable(groups: usize, count: u32) -> bool {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn VirtualQuery(
            address: *const c_void,
            buffer: *mut MemoryBasicInformation,
            length: usize,
        ) -> usize;
    }
    if count == 0 || count > MAP_MOST || !count.is_power_of_two() || groups == 0 {
        return false;
    }
    let Some(span) = (count as usize).checked_mul(GROUP) else {
        return false;
    };
    let Some(end) = groups.checked_add(span) else {
        return false;
    };
    let mut cursor = groups;
    while cursor < end {
        let mut mbi = MemoryBasicInformation::default();
        // SAFETY: `mbi` is writable for its full size; `VirtualQuery` does not dereference `cursor`.
        let got = unsafe { VirtualQuery(cursor as *const c_void, &mut mbi, size_of::<MemoryBasicInformation>()) };
        if got < size_of::<MemoryBasicInformation>()
            || mbi.state != MEM_COMMIT
            || !is_readable_protect(mbi.protect)
            || mbi.region_size == 0
        {
            return false;
        }
        let Some(next) = mbi.base_address.checked_add(mbi.region_size) else {
            return false;
        };
        if next <= cursor {
            return false;
        }
        cursor = next;
    }
    true
}

fn map_tag(groups: usize, count: u32) -> Option<u64> {
    let ptr = groups as u64;
    if ptr >> 48 != 0 || !count.is_power_of_two() {
        return None;
    }
    Some(ptr | ((u64::from(count.trailing_zeros()) + 1) << 48))
}

/// Since the start: frames (flips), lookups, their cost in TSC ticks
/// (summed over the job workers), keys absent (left out with `1`, would be
/// with `report`), keys absent at the first look and held at the second,
/// calls the guard could not check (no pool descriptor, no map: passed on
/// as they are), and the must-be-zero: keys called absent that the title's
/// own probe then found (only `report` can see it).
static FRAMES: AtomicU64 = AtomicU64::new(0);
static LOOKUPS: AtomicU64 = AtomicU64::new(0);
static TICKS: AtomicU64 = AtomicU64::new(0);
static ABSENT: AtomicU64 = AtomicU64::new(0);
static SECOND_LOOK: AtomicU64 = AtomicU64::new(0);
static UNCHECKED: AtomicU64 = AtomicU64::new(0);
static FOUND_AFTER_ABSENT: AtomicU64 = AtomicU64::new(0);

/// The lookups and ticks of this thread not yet added to the totals (added
/// every [`FLUSH`] lookups, so the job workers do not fight over one line).
const FLUSH: u64 = 64;
thread_local! {
    static PENDING: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}

/// The 5 s line's window, on the flip's thread.
struct Window {
    at: Instant,
    tsc: u64,
    frames: u64,
    lookups: u64,
    ticks: u64,
    absent: u64,
}
static WINDOW: Mutex<Option<Window>> = Mutex::new(None);
const LINE_EVERY: Duration = Duration::from_secs(5);

fn parse_mode(value: Option<&str>) -> Option<usize> {
    match value.map(str::trim) {
        None | Some("") | Some("1") | Some("on") | Some("true") => Some(ACT),
        Some("0") | Some("off") | Some("false") => Some(OFF),
        Some("report") => Some(REPORT),
        Some(_) => None,
    }
}

fn tsc() -> u64 {
    // SAFETY: RDTSC has no preconditions on x86_64.
    unsafe { core::arch::x86_64::_rdtsc() }
}

/// # Safety
/// `address` is readable for a `T`.
unsafe fn load<T: Copy>(address: usize) -> T {
    // SAFETY: by the contract.
    unsafe { (address as *const T).read_unaligned() }
}

/// A title global, which other threads may store meanwhile.
///
/// # Safety
/// `address` is a global of the title's image, aligned for a `T`.
unsafe fn global<T: Copy>(address: usize) -> T {
    // SAFETY: by the contract.
    unsafe { (address as *const T).read_volatile() }
}

/// The object's key from the pool descriptor table at `pools_ptr`.
///
/// # Safety
/// `object` is 0 or a valid object whose pool descriptor entry in `pools_ptr`
/// is mapped.
unsafe fn key_of_from_pool_table(pools_ptr: usize, object: usize) -> Option<(u32, u8, u32, u32)> {
    if object == 0 {
        return Some((NO_OBJECT, 0, 0, 0));
    }
    // SAFETY: by the contract; each descriptor field read only when the
    // descriptor is not 0, the generation word only when its array is not 0.
    unsafe {
        let pool: u8 = load::<u8>(object + POOL_AT) & 0x1F;
        let descriptor: usize = global(pools_ptr + size_of::<u64>() * pool as usize);
        if descriptor == 0 {
            return None;
        }
        let first: usize = load(descriptor);
        let stride = load::<u32>(descriptor + STRIDE_AT) as u64;
        let generations: usize = load(descriptor + GENERATIONS_AT);
        if stride == 0 || generations == 0 {
            return None;
        }
        let index = (object.wrapping_sub(first) as u64 / stride) as u32 & 0x1FFFF;
        let word: u32 = load(generations + size_of::<u32>() * index as usize);
        Some((index | (pool as u32) << 17 | (word & 0x7FE_0000) << 5, pool, index, word))
    }
}

/// The object's key as the fill forms it, with what it is made of: pool
/// byte, index, generation word. `None` where the title's own code would
/// fault (no descriptor, a stride of 0, no generation words): the guard
/// passes such a call on unchecked.
///
/// # Safety
/// `object` is 0 or the object the title passed to the fill, in the image
/// at `base`.
unsafe fn key_of(base: usize, object: usize) -> Option<(u32, u8, u32, u32)> {
    // SAFETY: by the contract.
    unsafe { key_of_from_pool_table(base + POOLS, object) }
}

/// The map's hash of a key.
fn hash(key: u32) -> u32 {
    let mut h = (key ^ key >> 16).wrapping_mul(0x85EB_CA6B);
    h = (h ^ h >> 13).wrapping_mul(0xC2B2_AE35);
    h ^ h >> 16
}

/// Whether the map `(count, groups)` holds `key`: `None` when there is no
/// valid power-of-two map to ask. Probed as the fill probes it (tag = the
/// hash's low 7 bits against the 16 control bytes, the slot's key on a tag
/// match, then the next group), but over every group at most once.
///
/// # Safety
/// If `count` is a valid power of two within `1..=MAP_MOST` and `groups != 0`,
/// `groups` points to `count * GROUP` readable bytes.
unsafe fn held_in_map(count: u32, groups: usize, key: u32) -> Option<bool> {
    use core::arch::x86_64::{_mm_cmpeq_epi8, _mm_loadu_si128, _mm_movemask_epi8, _mm_set1_epi8};
    if count == 0 || count > MAP_MOST || !count.is_power_of_two() || groups == 0 {
        return None;
    }
    // SAFETY: checked `count` and `groups`; SSE2 is mandatory on x86_64.
    unsafe {
        let mask = count - 1;
        let h = hash(key);
        let tag = _mm_set1_epi8((h & 0x7F) as i8);
        let mut group = h >> 7;
        // Every group the masked walk can reach, once.
        for _ in 0..count {
            group &= mask;
            let at = groups + GROUP * group as usize;
            let mut hits = _mm_movemask_epi8(_mm_cmpeq_epi8(tag, _mm_loadu_si128(at as *const _))) as u32;
            while hits != 0 {
                let i = hits.trailing_zeros() as usize;
                if load::<u32>(at + 0x10 + 8 * i) == key {
                    return Some(true);
                }
                hits &= hits - 1;
            }
            group = group.wrapping_add(1);
        }
        Some(false)
    }
}

/// Reads `(MAP_COUNT, MAP_GROUPS)` twice with acquire fences and rejects any
/// torn or invalid header so a concurrent resize cannot pair a new count with
/// an old buffer pointer.
///
/// # Safety
/// The map's globals are the title's, in the image at `base`.
unsafe fn read_map_header(base: usize) -> Option<(u32, usize)> {
    // SAFETY: by the contract.
    unsafe {
        let count1: u32 = global(base + MAP_COUNT);
        std::sync::atomic::fence(Ordering::Acquire);
        let groups1: usize = global(base + MAP_GROUPS);
        std::sync::atomic::fence(Ordering::Acquire);
        let count2: u32 = global(base + MAP_COUNT);
        std::sync::atomic::fence(Ordering::Acquire);
        let groups2: usize = global(base + MAP_GROUPS);
        if count1 != count2
            || groups1 != groups2
            || count1 == 0
            || count1 > MAP_MOST
            || !count1.is_power_of_two()
            || groups1 == 0
        {
            return None;
        }
        Some((count1, groups1))
    }
}

/// Ensures `[groups, groups + count * GROUP)` is committed and readable,
/// caching the verified `(groups, count)` pair to stay syscall-free on the
/// hot path and re-checking the map header after `VirtualQuery` before caching.
///
/// # Safety
/// The map's globals are the title's, in the image at `base`.
unsafe fn ensure_map_readable(base: usize, count: u32, groups: usize) -> bool {
    let tag = map_tag(groups, count);
    if let Some(tag) = tag
        && VERIFIED_MAP.load(Ordering::Relaxed) == tag
    {
        return true;
    }
    if !map_range_readable(groups, count) {
        return false;
    }
    // SAFETY: by the contract.
    if unsafe { read_map_header(base) } != Some((count, groups)) {
        return false;
    }
    if let Some(tag) = tag {
        VERIFIED_MAP.store(tag, Ordering::Relaxed);
    }
    true
}

/// # Safety
/// The map's globals are the title's, in the image at `base`.
unsafe fn held(base: usize, key: u32) -> Option<bool> {
    // SAFETY: by the contract; header stability and readable span are verified
    // before probing, and any negative result re-verifies header stability so a
    // mid-probe resize falls through as unchecked (`None`).
    unsafe {
        let (count, groups) = read_map_header(base)?;
        if !ensure_map_readable(base, count, groups) {
            return None;
        }
        let found = held_in_map(count, groups, key)?;
        if !found && read_map_header(base) != Some((count, groups)) {
            return None;
        }
        Some(found)
    }
}

/// For the line of an absent key: the generation (10 bits) of the first
/// live slot holding the same pool and index, if any. Reads each group via
/// `ReadProcessMemory` so a concurrent unmap on this cold path cannot fault.
unsafe fn same_slot_gen_in_map(count: u32, groups: usize, key: u32) -> Option<u32> {
    if count == 0 || count > MAP_MOST || !count.is_power_of_two() || groups == 0 {
        return None;
    }
    let mut group_buf = [0u8; GROUP];
    for group in 0..count as usize {
        let Some(at) = groups.checked_add(GROUP.checked_mul(group)?) else {
            return None;
        };
        if !read_mem(at, &mut group_buf) {
            return None;
        }
        for i in 0..16 {
            if group_buf[i] & 0x80 == 0 {
                let off = 0x10 + 8 * i;
                let other = u32::from_le_bytes(group_buf[off..off + 4].try_into().ok()?);
                if other & 0x3F_FFFF == key & 0x3F_FFFF && other != key {
                    return Some(other >> 22);
                }
            }
        }
    }
    None
}

/// # Safety
/// As [`held`].
unsafe fn same_slot_generation(base: usize, key: u32) -> Option<u32> {
    // SAFETY: by the contract.
    unsafe {
        let (count, groups) = read_map_header(base)?;
        same_slot_gen_in_map(count, groups, key)
    }
}

/// Adds one lookup of `ticks` to this thread's pending sums.
fn count(ticks: u64) {
    PENDING.with(|p| {
        let (n, t) = p.get();
        let (n, t) = (n + 1, t + ticks);
        if n >= FLUSH {
            LOOKUPS.fetch_add(n, Ordering::Relaxed);
            TICKS.fetch_add(t, Ordering::Relaxed);
            p.set((0, 0));
        } else {
            p.set((n, t));
        }
    });
}

/// In place of the fill (`ecx` the entity's u32, `rdx` the object, `r8` the
/// entity's item for the view, `r9w` a mask, then an i16, a u8 and a u8 on
/// the stack).
extern "system" fn fill(entity: u32, object: usize, item: usize, mask: u16, shade: i16, on: u8, bins: u8) {
    let at = ORIGINAL.load(Ordering::Acquire);
    // SAFETY: the function as it was, stored by the detour before the hook
    // could be reached.
    let original: extern "system" fn(u32, usize, usize, u16, i16, u8, u8) = unsafe { std::mem::transmute_copy(&at) };
    let base = BASE.load(Ordering::Relaxed);
    let t0 = tsc();
    // SAFETY: the object the title passed, in the image at `base`; the map
    // the title is about to probe.
    let first = unsafe { key_of(base, object).map(|k| (k, held(base, k.0))) };
    count(tsc().wrapping_sub(t0));
    let (key, pool, index, word) = match first {
        Some((k, Some(false))) => k,
        Some((_, Some(true))) => return original(entity, object, item, mask, shade, on, bins),
        Some((_, None)) | None => {
            UNCHECKED.fetch_add(1, Ordering::Relaxed);
            return original(entity, object, item, mask, shade, on, bins);
        }
    };
    // A second look, the map read anew: a key inserted meanwhile is not
    // left out.
    // SAFETY: as above.
    if unsafe { held(base, key) } != Some(false) {
        SECOND_LOOK.fetch_add(1, Ordering::Relaxed);
        return original(entity, object, item, mask, shade, on, bins);
    }
    let act = MODE.load(Ordering::Relaxed) == ACT;
    let n = ABSENT.fetch_add(1, Ordering::Relaxed);
    if n < 32 || n.is_power_of_two() {
        let generation = word >> 17 & 0x3FF;
        let with = |g: u32| (key & 0x3F_FFFF) | (g & 0x3FF) << 22;
        // SAFETY: as above.
        let (lower, higher, other, groups, entries) = unsafe {
            (
                held(base, with(generation.wrapping_sub(1))) == Some(true),
                held(base, with(generation + 1)) == Some(true),
                same_slot_generation(base, key),
                global::<u32>(base + MAP_COUNT),
                global::<u32>(base + MAP_ENTRIES),
            )
        };
        let verdict = match other {
            Some(g) => format!("generation differs: the map holds this pool and index under generation {g}"),
            None => "not held at all: no slot of the map holds this pool and index".to_owned(),
        };
        tracing::warn!(
            "view finish guard: frame {}: the frame's instance map does not hold key {key:#010x} (object {object:#x}, \
             pool {pool}, index {index}, generation word {word:#010x} = generation {generation}, entity {entity:#x}, \
             item {item:#x}); {verdict}; held with generation one lower: {lower}, one higher: {higher}; map {groups} \
             groups, {entries} entries; {} (case {})",
            FRAMES.load(Ordering::Relaxed),
            if act {
                "left out: the fill is not entered for it"
            } else {
                "report: the title's fill runs as ever (its probe has no end)"
            },
            n + 1,
        );
    }
    if act {
        return;
    }
    original(entity, object, item, mask, shade, on, bins);
    // The title's probe returns only on a match.
    let m = FOUND_AFTER_ABSENT.fetch_add(1, Ordering::Relaxed) + 1;
    tracing::error!(
        "view finish guard: the title's fill found key {key:#010x} that the guard called absent (must be zero: {m}); \
         the guard's lookup is not the title's"
    );
}

/// At every flip (the update thread): counts the frame and every 5 s
/// writes the line. Nothing when the guard is off.
pub(super) fn flipped() {
    if MODE.load(Ordering::Relaxed) == OFF {
        return;
    }
    let frames = FRAMES.fetch_add(1, Ordering::Relaxed) + 1;
    let Ok(mut window) = WINDOW.lock() else {
        return;
    };
    let now = Instant::now();
    let now_tsc = tsc();
    let (lookups, ticks, absent) =
        (LOOKUPS.load(Ordering::Relaxed), TICKS.load(Ordering::Relaxed), ABSENT.load(Ordering::Relaxed));
    let Some(w) = window.as_mut() else {
        *window = Some(Window { at: now, tsc: now_tsc, frames, lookups, ticks, absent });
        return;
    };
    let elapsed = now.duration_since(w.at);
    if elapsed < LINE_EVERY {
        return;
    }
    let is_report = MODE.load(Ordering::Relaxed) == REPORT;
    if is_report || absent > w.absent {
        let n = (frames - w.frames).max(1);
        let elapsed_us = (elapsed.as_micros() as u64).max(1);
        let tsc_per_us = (now_tsc.wrapping_sub(w.tsc) as f64 / elapsed_us as f64).max(1.0);
        let us = (ticks - w.ticks) as f64 / tsc_per_us;
        tracing::info!(
            "view finish guard ({}): {n} frames: lookups a frame {:.0}, pre-check cost {:.1} us a frame (summed over the \
             job workers); absent {} in these 5 s, {absent} since the start ({}); absent once and held at a second look {}; \
             unchecked {}; found by the title after called absent {} (must be zero)",
            if MODE.load(Ordering::Relaxed) == ACT { "1" } else { "report" },
            (lookups - w.lookups) as f64 / n as f64,
            us / n as f64,
            absent - w.absent,
            if MODE.load(Ordering::Relaxed) == ACT { "left out" } else { "would be left out" },
            SECOND_LOOK.load(Ordering::Relaxed),
            UNCHECKED.load(Ordering::Relaxed),
            FOUND_AFTER_ABSENT.load(Ordering::Relaxed),
        );
    }
    *w = Window { at: now, tsc: now_tsc, frames, lookups, ticks, absent };
}

/// Places the guard by default (`1`); `LARP_VIEW_FINISH_GUARD=0|off|false`
/// disables, `report` logs only. Only for the known build.
///
/// # Safety
/// `base` is the mapped title image and no title code runs yet.
pub(super) unsafe fn install(blake3_hex: &str, base: usize) {
    let raw = std::env::var("LARP_VIEW_FINISH_GUARD").ok();
    let mode = match parse_mode(raw.as_deref()) {
        Some(OFF) => return,
        Some(mode) => mode,
        None => {
            let other = raw.as_deref().map(str::trim).unwrap_or("");
            tracing::warn!("view finish guard (LARP_VIEW_FINISH_GUARD={other}): not 0, report or 1; nothing placed");
            return;
        }
    };
    let name = if mode == ACT { "1" } else { "report" };
    if !blake3_hex.eq_ignore_ascii_case(KNOWN_BLAKE3) {
        let text = format!(
            "view finish guard (LARP_VIEW_FINISH_GUARD={name}): refused: the image hash {blake3_hex} is not the known \
             build's; nothing placed"
        );
        eprintln!("{text}");
        tracing::error!("{text}");
        return;
    }
    BASE.store(base, Ordering::Relaxed);
    // SAFETY: the known build mapped at `base`, before the title runs; the
    // entry bytes are compared by the detour.
    match unsafe { larp_loader::detour(base + FILL, &FILL_ENTRY, &[], fill as *const () as usize, &ORIGINAL) } {
        Ok(()) => {
            MODE.store(mode, Ordering::Relaxed);
            tracing::info!(
                "view finish guard (LARP_VIEW_FINISH_GUARD={name}): placed on the fill at title+{FILL:#x}; every \
                 lookup bounded to the map's groups; {}; a `view finish guard` line every 5 s",
                if mode == ACT {
                    "a key the map does not hold is left out (one instance, one view, one frame)"
                } else {
                    "report only: the title's fill runs as ever"
                }
            );
        }
        Err(e) => tracing::warn!(
            "view finish guard (LARP_VIEW_FINISH_GUARD={name}): the hook at title+{FILL:#x} was not placed: {e}; \
             nothing changed"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_groups(count: usize) -> Vec<u8> {
        let mut buf = vec![0u8; count * GROUP];
        for g in 0..count {
            buf[g * GROUP..g * GROUP + 16].fill(0x80);
        }
        buf
    }

    fn write_slot(buf: &mut [u8], group: usize, slot: usize, ctrl: u8, key: u32) {
        let at = group * GROUP;
        buf[at + slot] = ctrl;
        buf[at + 0x10 + 8 * slot..at + 0x14 + 8 * slot].copy_from_slice(&key.to_le_bytes());
    }

    #[test]
    fn mode_defaults_on_and_honors_opt_out_and_report() {
        assert_eq!(parse_mode(None), Some(ACT));
        assert_eq!(parse_mode(Some("")), Some(ACT));
        assert_eq!(parse_mode(Some(" 1 ")), Some(ACT));
        assert_eq!(parse_mode(Some("on")), Some(ACT));
        assert_eq!(parse_mode(Some("true")), Some(ACT));
        assert_eq!(parse_mode(Some("0")), Some(OFF));
        assert_eq!(parse_mode(Some("off")), Some(OFF));
        assert_eq!(parse_mode(Some("false")), Some(OFF));
        assert_eq!(parse_mode(Some("report")), Some(REPORT));
        assert_eq!(parse_mode(Some("bogus")), None);
    }

    #[test]
    fn held_in_map_terminates_on_full_table_without_empty_bytes() {
        let count = 4usize;
        let mut buf = vec![0u8; count * GROUP];
        // Fill every single control byte with non-empty, non-matching tags (no 0x80 anywhere).
        let missing_key = 0x1234_5678u32;
        let missing_tag = (hash(missing_key) & 0x7F) as u8;
        let colliding_tag = missing_tag;
        let decoy_key = 0x00AA_BBCCu32;
        for g in 0..count {
            for s in 0..16 {
                write_slot(&mut buf, g, s, colliding_tag, decoy_key);
            }
        }
        // SAFETY: `buf` holds `count * GROUP` bytes and `count` is a power of two.
        assert_eq!(unsafe { held_in_map(count as u32, buf.as_ptr() as usize, missing_key) }, Some(false));

        // Place the real key in the wrapped predecessor group at slot 15.
        let home = (hash(missing_key) >> 7) as usize & (count - 1);
        let wrapped = (home + count - 1) & (count - 1);
        write_slot(&mut buf, wrapped, 15, missing_tag, missing_key);
        assert_eq!(unsafe { held_in_map(count as u32, buf.as_ptr() as usize, missing_key) }, Some(true));
    }

    #[test]
    fn held_in_map_scans_past_empty_slots_and_checks_key_after_tag_match() {
        let count = 4usize;
        let mut buf = empty_groups(count);
        let key = 0x0402_0015u32;
        let h = hash(key);
        let tag = (h & 0x7F) as u8;
        let home = (h >> 7) as usize & (count - 1);
        let next = (home + 1) & (count - 1);

        // Put a tag-colliding wrong key in the home group while leaving empty 0x80 bytes.
        write_slot(&mut buf, home, 3, tag, key ^ 1);
        assert_eq!(unsafe { held_in_map(count as u32, buf.as_ptr() as usize, key) }, Some(false));

        // Put the real key in the next group past the home group's 0x80 bytes.
        write_slot(&mut buf, next, 11, tag, key);
        assert_eq!(unsafe { held_in_map(count as u32, buf.as_ptr() as usize, key) }, Some(true));
    }

    #[test]
    fn held_in_map_rejects_invalid_headers() {
        let buf = empty_groups(4);
        let ptr = buf.as_ptr() as usize;
        assert_eq!(unsafe { held_in_map(0, ptr, 1) }, None);
        assert_eq!(unsafe { held_in_map(3, ptr, 1) }, None);
        assert_eq!(unsafe { held_in_map(MAP_MOST << 1, ptr, 1) }, None);
        assert_eq!(unsafe { held_in_map(4, 0, 1) }, None);
        assert_eq!(unsafe { same_slot_gen_in_map(0, ptr, 1) }, None);
        assert_eq!(unsafe { same_slot_gen_in_map(3, ptr, 1) }, None);
        assert_eq!(unsafe { same_slot_gen_in_map(4, 0, 1) }, None);
    }

    #[test]
    fn same_slot_gen_finds_reused_slot_and_ignores_empty_bytes() {
        let count = 2usize;
        let mut buf = empty_groups(count);
        let pool_and_index = 0x0012_3456u32;
        let key_gen5 = pool_and_index | (5 << 22);
        let key_gen9 = pool_and_index | (9 << 22);

        // Empty slot (0x80) holding the same bytes must be ignored.
        write_slot(&mut buf, 0, 2, 0x80, key_gen9);
        assert_eq!(unsafe { same_slot_gen_in_map(count as u32, buf.as_ptr() as usize, key_gen5) }, None);

        // Live slot (high bit 0) with a different generation is reported.
        write_slot(&mut buf, 1, 7, 0x3A, key_gen9);
        assert_eq!(unsafe { same_slot_gen_in_map(count as u32, buf.as_ptr() as usize, key_gen5) }, Some(9));
        // Exact same key is not reported as a generation mismatch.
        assert_eq!(unsafe { same_slot_gen_in_map(count as u32, buf.as_ptr() as usize, key_gen9) }, None);
    }

    #[test]
    fn key_of_from_pool_table_packs_bits_and_guards_nulls() {
        assert_eq!(unsafe { key_of_from_pool_table(0, 0) }, Some((NO_OBJECT, 0, 0, 0)));

        let mut object = vec![0u8; 0x40];
        let pool_idx = 5u8;
        object[POOL_AT] = pool_idx;
        let base_addr = 0x1_0000usize;
        let stride = 0x80u32;
        let index = 12u32;
        let obj_addr = object.as_ptr() as usize;
        // Build a synthetic descriptor covering index 12 relative to `obj_addr`.
        let first = obj_addr.wrapping_sub((index as usize) * (stride as usize));
        let mut generations = vec![0u32; (index as usize) + 1];
        let generation = 0x1ABu32;
        generations[index as usize] = generation << 17;

        let mut desc = [0u8; 0x30];
        desc[0..8].copy_from_slice(&first.to_le_bytes());
        desc[STRIDE_AT..STRIDE_AT + 4].copy_from_slice(&stride.to_le_bytes());
        desc[GENERATIONS_AT..GENERATIONS_AT + 8].copy_from_slice(&(generations.as_ptr() as usize).to_le_bytes());

        let mut pools = [0usize; 32];
        pools[pool_idx as usize] = desc.as_ptr() as usize;
        let expected_key = index | (u32::from(pool_idx) << 17) | (generation << 22);
        assert_eq!(
            unsafe { key_of_from_pool_table(pools.as_ptr() as usize, obj_addr) },
            Some((expected_key, pool_idx, index, generation << 17))
        );

        // High bits in the pool byte must be masked with `& 0x1F` before indexing the 32-entry table.
        object[POOL_AT] = pool_idx | 0xE0;
        assert_eq!(
            unsafe { key_of_from_pool_table(pools.as_ptr() as usize, obj_addr) },
            Some((expected_key, pool_idx, index, generation << 17))
        );
        object[POOL_AT] = pool_idx;

        // Zero stride or null descriptor returns None instead of faulting.
        desc[STRIDE_AT..STRIDE_AT + 4].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(unsafe { key_of_from_pool_table(pools.as_ptr() as usize, obj_addr) }, None);
        desc[0..8].copy_from_slice(&base_addr.to_le_bytes());
        pools[pool_idx as usize] = 0;
        assert_eq!(unsafe { key_of_from_pool_table(pools.as_ptr() as usize, obj_addr) }, None);
    }

    #[test]
    fn map_range_readable_validates_committed_span_and_rejects_unmapped() {
        let buf = empty_groups(4);
        assert!(map_range_readable(buf.as_ptr() as usize, 4));
        assert!(!map_range_readable(0, 4));
        assert!(!map_range_readable(0x1000, 4));
        assert!(!map_range_readable(buf.as_ptr() as usize, 3));
        assert!(!map_range_readable(buf.as_ptr() as usize, MAP_MOST << 1));
        assert_eq!(unsafe { same_slot_gen_in_map(4, 0x1000, 1) }, None);
    }

    #[test]
    fn install_with_unknown_hash_never_touches_image() {
        let before = MODE.load(Ordering::Relaxed);
        // Base `1` would fault on any read.
        unsafe { install("0000", 1) };
        assert_eq!(MODE.load(Ordering::Relaxed), before);
    }
}
