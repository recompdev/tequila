//! The next read's bytes are asked of the disk while the read before it is unpacked ("Files" in docs/PC_SYSTEM.md).
//!
//! `PrefetchVirtualMemory` brings bytes of a file that is mapped into Windows' cache of files, and does not wait for them. Each file keeps a few
//! views of itself for that, for making and ending one stops every thread that changes the process's memory. They lie above every address the engine
//! asks for.
//!
//! From Tequila's `crates/larp-hle/src/modules/dstorage/prefetch.rs` (GPL-3.0-or-later). `LARP_DSTORAGE_PREFETCH=0` turns it off.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, MEM_ADDRESS_REQUIREMENTS, MEM_EXTENDED_PARAMETER, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile3,
    MemExtendedParameterAddressRequirements, PAGE_READONLY, PrefetchVirtualMemory, UnmapViewOfFile, WIN32_MEMORY_RANGE_ENTRY,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// Never more than so many bytes at once.
const MOST: u64 = 1 << 20;
/// How many bytes of a file one view shows, from a multiple of that on.
const SPAN: u64 = 64 << 20;
/// How many of them a file keeps, and how many there are at the most.
const OF_A_FILE: usize = 4;
const OF_ALL: usize = 256;
/// Where they lie: above what the engine may ask for, and below where Windows ends.
const LOWEST: usize = 1 << 46;
const HIGHEST: usize = 0x7FFF_FFFE_FFFF;

static LIVE: AtomicUsize = AtomicUsize::new(0);

struct View(*mut c_void);
// SAFETY: a mapping that is only read, and ends once.
unsafe impl Send for View {}
unsafe impl Sync for View {}

impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: its own.
        unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.0 }) };
        LIVE.fetch_sub(1, Relaxed);
    }
}

impl View {
    fn new(section: HANDLE, from: u64, bytes: u64) -> Option<View> {
        if LIVE.fetch_add(1, Relaxed) >= OF_ALL {
            LIVE.fetch_sub(1, Relaxed);
            return None;
        }
        let mut place = MEM_ADDRESS_REQUIREMENTS {
            LowestStartingAddress: LOWEST as *mut c_void,
            HighestEndingAddress: HIGHEST as *mut c_void,
            Alignment: 0,
        };
        let mut wish = MEM_EXTENDED_PARAMETER::default();
        wish.Anonymous1._bitfield = MemExtendedParameterAddressRequirements as u64;
        wish.Anonymous2.Pointer = (&raw mut place).cast();
        // SAFETY: an open section with so many bytes from there on, and a wish that stays for the call.
        let view = unsafe { MapViewOfFile3(section, GetCurrentProcess(), std::ptr::null(), from, bytes as usize, 0, PAGE_READONLY, &mut wish, 1) };
        if view.Value.is_null() {
            LIVE.fetch_sub(1, Relaxed);
            return None;
        }
        Some(View(view.Value))
    }
}

/// Windows' object for the file's bytes.
struct Section(HANDLE);
// SAFETY: Windows' handle, which any thread may use.
unsafe impl Send for Section {}
unsafe impl Sync for Section {}

impl Drop for Section {
    fn drop(&mut self) {
        // SAFETY: its own.
        unsafe { CloseHandle(self.0) };
    }
}

/// What a file has for this.
#[derive(Default)]
pub(super) struct Ahead {
    /// The views first, for they are of the section. The one used last is the last.
    views: Mutex<VecDeque<(u64, Arc<View>)>>,
    /// Only misses compete here. A prefetch hint is expendable, the actual read is not.
    mapping: Mutex<()>,
    /// At most one speculative Windows call per file. Other readers go
    /// straight to their requested bytes, even on a hit in the view cache.
    hint: Mutex<()>,
    section: OnceLock<Option<Section>>,
}

/// The stretches of a file that are asked for, each within one view: where that begins, from where on, how many bytes.
fn stretches(size: u64, at: u64, bytes: u64) -> impl Iterator<Item = (u64, u64, u64)> {
    let whole = bytes != 0 && at.checked_add(bytes).is_some_and(|end| end <= size);
    let end = if whole { at + bytes.min(MOST) } else { at };
    let mut at = at;
    std::iter::from_fn(move || {
        (at < end).then(|| {
            let (from, view) = (at, at - at % SPAN);
            at = end.min(view.saturating_add(SPAN));
            (view, from, at - from)
        })
    })
}

impl Ahead {
    /// Has Windows read these bytes of the file, which has so many, and does not wait.
    pub(super) fn ask(&self, file: HANDLE, size: u64, at: u64, bytes: u64) {
        let _hint = if super::reads::dstorage_opt() {
            let Ok(guard) = self.hint.try_lock() else { return };
            Some(guard)
        } else {
            None
        };
        Self::issue(size, at, bytes, |view| self.view(file, size, view));
    }

    /// A warm speculative hint needs no file checkout at all. Never hold the
    /// views lock while talking to Windows. A partially covered request is
    /// already useful; avoid issuing the same range a second time.
    pub(super) fn try_cached(&self, size: u64, at: u64, bytes: u64) -> Option<bool> {
        // A busy hint must not fall through to a handle checkout on the worker.
        let _hint = if super::reads::dstorage_opt() { Some(self.hint.try_lock().ok()?) } else { None };
        let mut busy = false;
        let sent = Self::issue(size, at, bytes, |view| match self.views.try_lock() {
            Ok(mut views) => Self::find(&mut views, view),
            Err(_) => {
                busy = true;
                None
            }
        });
        (sent || !busy).then_some(sent)
    }

    fn issue(size: u64, at: u64, bytes: u64, mut find: impl FnMut(u64) -> Option<Arc<View>>) -> bool {
        let mut there = [None, None];
        let mut ranges = [WIN32_MEMORY_RANGE_ENTRY::default(); 2];
        let mut n = 0;
        for (view, from, bytes) in stretches(size, at, bytes) {
            let Some(shown) = find(view) else { continue };
            // SAFETY: within the view.
            ranges[n] = WIN32_MEMORY_RANGE_ENTRY { VirtualAddress: unsafe { shown.0.byte_add((from - view) as usize) }, NumberOfBytes: bytes as usize };
            there[n] = Some(shown);
            n += 1;
        }
        if n != 0 {
            // SAFETY: ranges of views that stay for the call.
            unsafe { PrefetchVirtualMemory(GetCurrentProcess(), n, ranges.as_ptr(), 0) };
        }
        n != 0
    }

    fn views(&self) -> MutexGuard<'_, VecDeque<(u64, Arc<View>)>> {
        self.views.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn known(&self, from: u64) -> Option<Arc<View>> {
        Self::find(&mut self.views(), from)
    }

    fn find(views: &mut VecDeque<(u64, Arc<View>)>, from: u64) -> Option<Arc<View>> {
        let at = views.iter().rposition(|view| view.0 == from)?;
        if at + 1 != views.len() {
            let view = views.remove(at)?;
            views.push_back(view);
        }
        views.back().map(|view| view.1.clone())
    }

    fn view(&self, file: HANDLE, size: u64, from: u64) -> Option<Arc<View>> {
        if let Some(view) = self.known(from) {
            return Some(view);
        }
        // Avoid a wave of MapViewOfFile3/UnmapViewOfFile pairs for the same cold file.
        // The view cache stays available to hits during both the mapping and the hint.
        static SINGLE: OnceLock<bool> = OnceLock::new();
        let _mapping = if *SINGLE.get_or_init(|| super::reads::enabled("LARP_PC_PREFETCH_VIEWS")) {
            let guard = self.mapping.try_lock().ok()?;
            if let Some(view) = self.known(from) {
                return Some(view);
            }
            Some(guard)
        } else {
            None
        };
        let section = self.section.get_or_init(|| {
            // SAFETY: the file is open; as many bytes as it has.
            let section = unsafe { CreateFileMappingW(file, std::ptr::null(), PAGE_READONLY, 0, 0, std::ptr::null()) };
            (!section.is_null()).then_some(Section(section))
        });
        // (Outside the lock: it can take a while.)
        let view = Arc::new(View::new(section.as_ref()?.0, from, (size - from).min(SPAN))?);
        let mut views = self.views();
        // Recheck and insert under one lock, including with concurrent mapping enabled.
        if let Some(first) = Self::find(&mut views, from) {
            return Some(first);
        }
        let gone = if views.len() >= OF_A_FILE { views.pop_front() } else { None };
        views.push_back((from, view.clone()));
        drop(views);
        drop(gone);
        Some(view)
    }
}

/// Whether it is on.
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_DSTORAGE_PREFETCH").is_ok_and(|v| ["0", "off", "false"].iter().any(|w| v.trim().eq_ignore_ascii_case(w))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::io::AsRawHandle;

    #[test]
    fn stretches_end_where_views_meet() {
        let of = |size, at, bytes| stretches(size, at, bytes).collect::<Vec<_>>();
        assert_eq!(of(1 << 30, 100, 5000), [(0, 100, 5000)]);
        assert_eq!(of(1 << 30, SPAN - 10, 30), [(0, SPAN - 10, 10), (SPAN, SPAN, 20)]);
        assert_eq!(of(1 << 30, 0, 5 * MOST), [(0, 0, MOST)]);
        assert!(of(100, 50, 51).is_empty() && of(100, 50, 0).is_empty() && of(100, u64::MAX, 2).is_empty());
        assert_eq!(of(u64::MAX, u64::MAX - 1, 1), [(u64::MAX - SPAN + 1, u64::MAX - 1, 1)]);
    }

    #[test]
    fn a_busy_hint_does_not_queue_another_mapping() {
        if !super::super::reads::dstorage_opt() {
            return;
        }
        let file = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
        let size = file.metadata().unwrap().len();
        let ahead = Ahead::default();
        let busy = ahead.hint.lock().unwrap();
        assert_eq!(ahead.try_cached(size, 0, 4096), None);
        ahead.ask(file.as_raw_handle(), size, 0, 4096);
        assert!(ahead.section.get().is_none());
        drop(busy);
        ahead.ask(file.as_raw_handle(), size, 0, 4096);
        assert!(ahead.known(0).is_some());
        let _busy = ahead.hint.lock().unwrap();
        assert_eq!(ahead.try_cached(size, 0, 4096), None);
    }

    #[test]
    fn cached_hints_leave_a_cold_or_contended_mapping_alone() {
        let file = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
        let size = file.metadata().unwrap().len();
        let ahead = Ahead::default();
        assert_eq!(ahead.try_cached(size, 0, 4096), Some(false));
        assert!(ahead.section.get().is_none());
        ahead.ask(file.as_raw_handle(), size, 0, 4096);
        assert_eq!(ahead.try_cached(size, 0, 4096), Some(true));
        let held = ahead.views();
        assert_eq!(ahead.try_cached(size, 0, 4096), None);
        assert_eq!(held.len(), 1);
    }

    #[test]
    fn simultaneous_hints_keep_one_mapping() {
        let file = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
        let size = file.metadata().unwrap().len();
        let ahead = Ahead::default();
        let start = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    start.wait();
                    ahead.ask(file.as_raw_handle(), size, 0, 4096);
                });
            }
        });
        assert_eq!(ahead.views().len(), 1);
        assert!(ahead.known(0).is_some());
    }

    #[test]
    fn a_file_keeps_its_views_and_ends_them() {
        let file = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
        let size = file.metadata().unwrap().len();
        let ahead = Ahead::default();
        ahead.ask(file.as_raw_handle(), size, size, 1);
        assert!(ahead.section.get().is_none() && ahead.views().is_empty());
        ahead.ask(file.as_raw_handle(), size, 5000, 70_000);
        ahead.ask(file.as_raw_handle(), size, size.min(SPAN) - 1, 1);
        let view = ahead.views()[0].1.clone();
        assert!(ahead.views().len() == 1 && view.0 as usize >= LOWEST);
        // SAFETY: the file's first bytes, as long as the view is there.
        assert_eq!(unsafe { std::slice::from_raw_parts(view.0.cast::<u8>(), 2) }, b"MZ");
        let left = Arc::downgrade(&view);
        drop(view);
        assert!(left.upgrade().is_some());
        drop(ahead);
        assert!(left.upgrade().is_none());
    }

    #[test]
    fn the_view_used_longest_ago_goes() {
        let ahead = Ahead::default();
        let put = |from: u64| {
            LIVE.fetch_add(1, Relaxed);
            ahead.views().push_back((from, Arc::new(View(std::ptr::null_mut()))));
        };
        (0..3).for_each(|n| put(n * SPAN));
        assert!(ahead.known(0).is_some() && ahead.known(9 * SPAN).is_none());
        assert_eq!(ahead.views().iter().map(|v| v.0 / SPAN).collect::<Vec<_>>(), [1, 2, 0]);
    }
}
