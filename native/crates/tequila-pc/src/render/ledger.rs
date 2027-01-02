//! Who has the card's memory (`docs/PC_RENDER.md`, "Whose memory it is"): only with `LARP_PC_RENDER_MEMORY=1`, or `=<file>`.
//!
//! Windows says how much of the card's memory this process has, and each part of ours how much it asked for. What lies between the two no sum of
//! ours shows: the upscaler's library makes textures with the same device, and the driver keeps programs on the card. So all memory made with the
//! device is written down here, whoever makes it, with the calls that led there, and struck out when it goes: each piece carries an object of ours
//! that Direct3D lets go of together with it. DXGI local usage minus tracked local allocations is an unattributed difference, not measured driver
//! memory. The log has the sums by library and changes in that difference; the file has every live allocation site, largest first.
//!
//! The journal (`crate::journal`) has it write along as well, and takes the sums by library ([`makers`]) for itself.
use std::collections::HashMap;
use std::ffi::c_void;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::*};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::System::Memory::{PAGE_PROTECTION_FLAGS, PAGE_READWRITE, VirtualProtect};
use windows::core::{GUID, HRESULT, IUnknown, Interface};
use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;

#[path = "../journal/taps/ledger.rs"]
pub(crate) mod tap;

/// Callers that are kept of one place.
const DEEP: usize = 24;
/// How often the unattributed difference is checked, and how far it must move for a line.
const EVERY: Duration = Duration::from_millis(50);
const JUMP: i128 = 16 << 20;

/// The memory of one place: how many pieces, and their bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Sum {
    pieces: u64,
    bytes: u64,
}

/// One way to where memory is made, and what was made there: on the card and beside it.
struct By {
    callers: Vec<usize>,
    /// Who that is, once somebody asked.
    library: Option<Arc<str>>,
    now: [Sum; 2],
    most: u64,
}

#[derive(Default)]
struct Books {
    by: Vec<By>,
    known: HashMap<Vec<usize>, usize>,
    all: [Sum; 2],
}

impl Books {
    fn made(&mut self, callers: &[usize], beside: bool, bytes: u64) -> usize {
        let n = match self.known.get(callers) {
            Some(&n) => n,
            None => {
                self.by.push(By { callers: callers.to_vec(), library: None, now: Default::default(), most: 0 });
                self.known.insert(callers.to_vec(), self.by.len() - 1);
                self.by.len() - 1
            }
        };
        let by = &mut self.by[n];
        for sum in [&mut by.now[usize::from(beside)], &mut self.all[usize::from(beside)]] {
            sum.pieces += 1;
            sum.bytes += bytes;
        }
        by.most = by.most.max(by.now[0].bytes + by.now[1].bytes);
        n
    }

    fn gone(&mut self, n: usize, beside: bool, bytes: u64) {
        for sum in [&mut self.by[n].now[usize::from(beside)], &mut self.all[usize::from(beside)]] {
            sum.pieces -= 1;
            sum.bytes -= bytes;
        }
    }
}

static BOOKS: OnceLock<Mutex<Books>> = OnceLock::new();
static FILE: OnceLock<PathBuf> = OnceLock::new();
/// The log is to have it, and not the journal alone.
static TOLD: AtomicBool = AtomicBool::new(false);

fn books() -> Option<MutexGuard<'static, Books>> {
    BOOKS.get().map(|b| b.lock().unwrap_or_else(PoisonError::into_inner))
}

/// What a piece of memory carries. Direct3D has the only reference, and lets go of it when the piece is gone.
#[repr(C)]
struct Tag {
    table: *const TagTable,
    held: AtomicU32,
    by: usize,
    beside: bool,
    bytes: u64,
}

#[repr(C)]
struct TagTable {
    query: extern "system" fn(*mut Tag, *const GUID, *mut *mut c_void) -> HRESULT,
    add: extern "system" fn(*mut Tag) -> u32,
    release: extern "system" fn(*mut Tag) -> u32,
}

static TAG: TagTable = TagTable { query, add, release };
const NAME: GUID = GUID::from_u128(0x6e1c_3c52_0f8b_4a7e_9d1e_5b1f_6a27_c0d4);

extern "system" fn query(tag: *mut Tag, which: *const GUID, to: *mut *mut c_void) -> HRESULT {
    const NONE: HRESULT = HRESULT(0x8000_4002_u32 as i32);
    // SAFETY: a call of COM's, with its places.
    unsafe {
        if *which == IUnknown::IID {
            add(tag);
            to.write(tag.cast());
            return HRESULT(0);
        }
        to.write(std::ptr::null_mut());
    }
    NONE
}
extern "system" fn add(tag: *mut Tag) -> u32 {
    // SAFETY: somebody has a reference to it.
    unsafe { (*tag).held.fetch_add(1, Relaxed) + 1 }
}
extern "system" fn release(tag: *mut Tag) -> u32 {
    // SAFETY: as above; behind the last reference nobody has it.
    unsafe {
        let left = (*tag).held.fetch_sub(1, AcqRel) - 1;
        if left == 0 {
            let tag = Box::from_raw(tag);
            if let Some(mut b) = books() {
                b.gone(tag.by, tag.beside, tag.bytes);
            }
        }
        left
    }
}

/// Whether memory of this kind lies beside the card and not on it.
fn beside(of: &D3D12_HEAP_PROPERTIES) -> bool {
    match of.Type {
        D3D12_HEAP_TYPE_UPLOAD | D3D12_HEAP_TYPE_READBACK => true,
        D3D12_HEAP_TYPE_CUSTOM => of.MemoryPoolPreference != D3D12_MEMORY_POOL_L1,
        _ => false,
    }
}

/// Writes down what was made at `made`: a heap, or a resource with memory of its own.
///
/// # Safety
/// `device` is the device's; `made` is what one of its functions has just answered with, if it is not null.
#[inline(never)]
unsafe fn note(device: usize, made: *const *mut c_void) {
    // SAFETY: the caller's.
    unsafe {
        let object = if made.is_null() { std::ptr::null_mut() } else { *made };
        let device = device as *mut c_void;
        let (Some(object), Some(device)) = (IUnknown::from_raw_borrowed(&object), ID3D12Device::from_raw_borrowed(&device)) else { return };
        let (beside, bytes) = if let Ok(heap) = object.cast::<ID3D12Heap>() {
            let desc = heap.GetDesc();
            (beside(&desc.Properties), desc.SizeInBytes)
        } else if let Ok(resource) = object.cast::<ID3D12Resource>() {
            let mut of = D3D12_HEAP_PROPERTIES::default();
            if resource.GetHeapProperties(Some(&mut of), None).is_err() {
                return;
            }
            (beside(&of), device.GetResourceAllocationInfo(0, &[resource.GetDesc()]).SizeInBytes)
        } else {
            return;
        };
        let Ok(child) = object.cast::<ID3D12Object>() else { return };
        let mut callers = [std::ptr::null_mut(); DEEP];
        // (Without this function and the one that stands in the device's place.)
        let count = RtlCaptureStackBackTrace(2, DEEP as u32, callers.as_mut_ptr(), std::ptr::null_mut());
        let callers = callers.map(|c| c as usize);
        let Some(by) = books().map(|mut b| b.made(&callers[..count.into()], beside, bytes)) else { return };
        let tag = Box::into_raw(Box::new(Tag { table: &TAG, held: AtomicU32::new(1), by, beside, bytes }));
        let held = IUnknown::from_raw(tag.cast());
        // (If it is not taken, letting go of it here strikes the piece out again.)
        let _ = child.SetPrivateDataInterface(&NAME, &held);
    }
}

/// The device's functions that make memory, with ours before them.
macro_rules! before {
    ($($by:ident $was:ident $of:ident $field:ident ($($a:ident),*) -> $made:ident;)*) => {
        $(
            static $was: AtomicUsize = AtomicUsize::new(0);
            extern "system" fn $by(device: usize, $($a: usize),*) -> HRESULT {
                // SAFETY: the device's own function, with the caller's arguments; it is in place before ours is.
                unsafe {
                    let was: extern "system" fn(usize, $(before!(@ $a)),*) -> HRESULT = std::mem::transmute($was.load(Acquire));
                    let said = was(device, $($a),*);
                    if said.is_ok() {
                        note(device, $made as *const *mut c_void);
                    }
                    said
                }
            }
        )*
        /// # Safety
        /// The device is live, and nobody else makes anything with it yet.
        unsafe fn put_before(device: &ID3D12Device10) -> windows::core::Result<()> {
            // SAFETY: the caller's; the tables of a device are one, each longer than the last, and a place of it is a function.
            unsafe {
                let table = *(device.as_raw() as *const usize);
                $(
                    let place = (table + std::mem::offset_of!($of, $field)) as *mut usize;
                    let mut before = PAGE_PROTECTION_FLAGS(0);
                    VirtualProtect(place.cast(), 8, PAGE_READWRITE, &mut before)?;
                    $was.store(*place, Release);
                    (*(place as *const AtomicUsize)).store($by as *const () as usize, Release);
                    VirtualProtect(place.cast(), 8, before, &mut before)?;
                )*
            }
            Ok(())
        }
    };
    (@ $a:ident) => { usize };
}
before! {
    committed WAS_COMMITTED ID3D12Device_Vtbl CreateCommittedResource (heap, flags, desc, state, clear, kind, made) -> made;
    committed1 WAS_COMMITTED1 ID3D12Device4_Vtbl CreateCommittedResource1 (heap, flags, desc, state, clear, session, kind, made) -> made;
    committed2 WAS_COMMITTED2 ID3D12Device8_Vtbl CreateCommittedResource2 (heap, flags, desc, state, clear, session, kind, made) -> made;
    committed3 WAS_COMMITTED3 ID3D12Device10_Vtbl CreateCommittedResource3 (heap, flags, desc, layout, clear, session, formats, casts, kind, made) -> made;
    heap WAS_HEAP ID3D12Device_Vtbl CreateHeap (desc, kind, made) -> made;
    heap1 WAS_HEAP1 ID3D12Device4_Vtbl CreateHeap1 (desc, session, kind, made) -> made;
}

/// Begins with it if that is asked for: the device was made just now.
pub(super) fn start(device: &ID3D12Device) {
    let asked = std::env::var("LARP_PC_RENDER_MEMORY").ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty() && v != "0");
    if asked.is_none() && !crate::journal::asks_who_makes_memory() || BOOKS.set(Mutex::default()).is_err() {
        return;
    }
    let told = asked.is_some();
    if let Some(file) = asked.filter(|asked| asked != "1") {
        let _ = FILE.set(file.into());
    }
    let begun = device.cast::<ID3D12Device10>().and_then(|device| {
        // SAFETY: it was made just now.
        unsafe { put_before(&device) }
    });
    match begun {
        Ok(()) => {
            tracing::info!("the card's memory: who makes it is written down from here on");
            if told {
                TOLD.store(true, Relaxed);
                let _ = std::thread::Builder::new().name("pc-ledger".into()).spawn(watch);
            }
        }
        Err(why) => tracing::warn!("the card's memory: who makes it is not written down: {why}"),
    }
}

/// Different scopes and sampling times: this can be negative and is not an ownership measurement.
fn residual(local: Option<[u64; 2]>, allocated: u64) -> Option<i128> {
    local.map(|[used, _]| i128::from(used) - i128::from(allocated))
}

fn sample_line([local, shared]: [Option<[u64; 2]>; 2], allocated: u64) -> String {
    let segment = |value: Option<[u64; 2]>| value.map_or_else(
        || "N/A".to_owned(),
        |[used, budget]| format!("{}/{} MiB", used >> 20, budget >> 20),
    );
    let effective = local.map_or_else(|| "N/A".to_owned(), |[_, budget]| format!("{} MiB", super::limit::of(budget) >> 20));
    let difference = residual(local, allocated).map_or_else(|| "N/A".to_owned(), |bytes| format!("{} MiB", bytes / (1 << 20)));
    format!("DXGI usage/budget: LOCAL {}, NON_LOCAL {}; effective local budget: {effective}; LOCAL usage minus tracked local allocations: {difference}", segment(local), segment(shared))
}

/// Require consecutive valid readings to confirm a change from the first measured baseline.
#[derive(Default)]
struct Changes {
    last: Option<i128>,
    previous: Option<i128>,
}

impl Changes {
    fn jump(&mut self, current: Option<i128>) -> Option<(i128, i128)> {
        let previous = std::mem::replace(&mut self.previous, current);
        let now = current?;
        let last = self.last.get_or_insert(now);
        let delta = now - *last;
        if delta.abs() >= JUMP && previous.is_some_and(|v| {
            let before = v - *last;
            before.abs() >= JUMP && before.signum() == delta.signum() && (now - v).abs() < JUMP / 4
        }) {
            Some((std::mem::replace(last, now), now))
        } else {
            None
        }
    }
}

/// Report sustained changes in the difference, never treating a failed query as zero.
fn watch() {
    let (began, mut changes) = (Instant::now(), Changes::default());
    loop {
        std::thread::sleep(EVERY);
        let allocated = books().map(|b| b.all[0].bytes);
        let current = allocated.and_then(|bytes| residual(super::card::memory_used(), bytes));
        if let Some((last, now)) = changes.jump(current) {
            tracing::info!("the card's memory: LOCAL usage minus tracked local allocations went from {} to {} MiB, {:.1} s after the device", last / (1 << 20), now / (1 << 20), began.elapsed().as_secs_f32());
        }
    }
}

/// The library a place lies in: the innermost one that is not Direct3D's.
fn library(callers: &[usize]) -> String {
    let named = callers.iter().map(|&at| larp_loader::locate(at)).map(|at| at.split('+').next().unwrap_or_default().to_ascii_lowercase());
    let mut named = named.filter(|name| !["d3d12.dll", "d3d12core.dll", "d3d12sdklayers.dll"].contains(&name.as_str()));
    named.next().unwrap_or_else(|| "nobody".into())
}

/// The sums by library for the log, and all places into the file.
pub(super) fn line() -> Option<String> {
    if !TOLD.load(Relaxed) {
        return None;
    }
    let (all, places) = {
        let b = books()?;
        let places: Vec<_> = b.by.iter().filter(|by| by.now[0].pieces + by.now[1].pieces != 0).map(|by| (by.callers.clone(), by.now, by.most)).collect();
        (b.all, places)
    };
    // Resolve call stacks after sampling, and use the same tracked total in both the difference and the report.
    let sampled_at = std::time::SystemTime::now();
    let sample = sample_line(super::card::segments(), all[0].bytes);
    let mut libraries: HashMap<String, [Sum; 2]> = HashMap::new();
    for (callers, now, _) in &places {
        let sums = libraries.entry(library(callers)).or_default();
        for (sum, now) in sums.iter_mut().zip(now) {
            sum.pieces += now.pieces;
            sum.bytes += now.bytes;
        }
    }
    if let Some(file) = FILE.get() {
        let mut places = places;
        places.sort_by_key(|(_, now, _)| std::cmp::Reverse(now[0].bytes + now[1].bytes));
        let mut text = String::new();
        if let Ok(at) = sampled_at.duration_since(std::time::UNIX_EPOCH) {
            let _ = writeln!(text, "Sample time (Unix ms): {}", at.as_millis());
        }
        let _ = writeln!(text, "{sample}\nTracked allocations by creation site:");
        for (callers, [card, beside], most) in &places {
            let _ = writeln!(text, "{} KiB in {} on the card, {} KiB in {} beside it, at most {} KiB", card.bytes >> 10, card.pieces, beside.bytes >> 10, beside.pieces, most >> 10);
            callers.iter().for_each(|&at| _ = writeln!(text, "    {}", larp_loader::locate(at)));
        }
        if let Err(why) = std::fs::write(file, text) {
            tracing::warn!("the card's memory: {}: {why}", file.display());
        }
    }
    let mut libraries: Vec<_> = libraries.into_iter().collect();
    libraries.sort_by_key(|(_, [card, beside])| std::cmp::Reverse(card.bytes + beside.bytes));
    let named: Vec<_> = libraries.iter().map(|(name, [card, beside])| format!("{name} {} MiB in {} and {} beside in {}", card.bytes >> 20, card.pieces, beside.bytes >> 20, beside.pieces)).collect();
    Some(format!(
        "tracked allocations by library: {} MiB in {} local pieces and {} MiB beside in {}: {}; {sample}",
        all[0].bytes >> 20,
        all[0].pieces,
        all[1].bytes >> 20,
        all[1].pieces,
        named.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_difference_needs_a_measured_baseline_and_consecutive_valid_readings() {
        let mut changes = Changes::default();
        for sample in [None, Some(JUMP * 2), Some(JUMP * 2), Some(0), None, Some(0)] {
            assert_eq!(changes.jump(sample), None);
        }
        assert_eq!(changes.jump(Some(0)), Some((JUMP * 2, 0)));
        assert_eq!(changes.jump(Some(0)), None);
    }

    #[test]
    fn a_difference_needs_two_crossings_of_the_threshold() {
        const MIB: i128 = 1 << 20;
        for direction in [1, -1] {
            let mut changes = Changes::default();
            for sample in [0, 15, 16, 0, 0] {
                assert_eq!(changes.jump(Some(sample * MIB * direction)), None, "sample: {sample}, direction: {direction}");
            }
            let boundary = JUMP * direction;
            assert_eq!(changes.jump(Some(boundary)), None);
            assert_eq!(changes.jump(Some(boundary)), Some((0, boundary)));
        }
    }

    #[test]
    fn a_difference_restarts_confirmation_after_reversal_or_missing_reading() {
        let mut changes = Changes::default();
        let stable = -JUMP - JUMP / 4;
        for sample in [Some(0), Some(JUMP), Some(-JUMP), None, Some(-JUMP), Some(stable)] {
            // Opposite readings, missing readings, and a change of exactly four
            // MiB between readings do not confirm a stable jump.
            assert_eq!(changes.jump(sample), None);
        }
        assert_eq!(changes.jump(Some(stable)), Some((0, stable)));
        let next = stable + JUMP;
        assert_eq!(changes.jump(Some(next)), None);
        assert_eq!(changes.jump(Some(next)), Some((stable, next)));
    }

    #[test]
    fn ledger_does_not_attribute_a_missing_zero_or_negative_sample_to_the_driver() {
        const MIB: u64 = 1 << 20;
        assert_eq!(residual(None, MIB), None);
        assert_eq!(residual(Some([2 * MIB, 8 * MIB]), 2 * MIB), Some(0));
        assert_eq!(residual(Some([MIB, 8 * MIB]), 3 * MIB), Some(-i128::from(2 * MIB)));
        let missing = sample_line([None, Some([0, 0])], MIB);
        assert!(missing.contains("LOCAL N/A, NON_LOCAL 0/0 MiB"));
        assert!(missing.ends_with("LOCAL usage minus tracked local allocations: N/A"));
        let local = sample_line([Some([MIB, 8 * MIB]), None], 3 * MIB);
        assert!(local.contains("LOCAL 1/8 MiB, NON_LOCAL N/A"));
        assert!(local.ends_with("LOCAL usage minus tracked local allocations: -2 MiB"));
    }

    #[test]
    fn what_goes_is_struck_out_where_it_was_made() {
        let mut b = Books::default();
        let (one, other) = (b.made(&[1, 2], false, 100), b.made(&[1, 3], true, 7));
        assert_ne!(one, other);
        assert_eq!(b.made(&[1, 2], false, 20), one);
        b.gone(one, false, 100);
        assert_eq!(b.by[one].now, [Sum { pieces: 1, bytes: 20 }, Sum::default()]);
        assert_eq!((b.by[one].most, b.all), (120, [Sum { pieces: 1, bytes: 20 }, Sum { pieces: 1, bytes: 7 }]));
    }

    #[test]
    fn memory_beside_the_card_is_told_from_its_own() {
        let of = |kind, pool| beside(&D3D12_HEAP_PROPERTIES { Type: kind, MemoryPoolPreference: pool, ..Default::default() });
        assert!(!of(D3D12_HEAP_TYPE_DEFAULT, D3D12_MEMORY_POOL_UNKNOWN) && !of(D3D12_HEAP_TYPE_GPU_UPLOAD, D3D12_MEMORY_POOL_UNKNOWN));
        assert!(of(D3D12_HEAP_TYPE_UPLOAD, D3D12_MEMORY_POOL_UNKNOWN) && of(D3D12_HEAP_TYPE_CUSTOM, D3D12_MEMORY_POOL_L0));
        assert!(!of(D3D12_HEAP_TYPE_CUSTOM, D3D12_MEMORY_POOL_L1));
    }
}
