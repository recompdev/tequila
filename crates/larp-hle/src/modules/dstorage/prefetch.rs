//! Best-effort read-ahead into the system file cache.
//!
//! A file keeps a few read-only views of its section, each [`VIEW_SPAN`]
//! bytes from a multiple of it, mapped at its first hint and reused by every
//! later hint that falls inside it (`LARP_DSTORAGE_PREFETCH_VIEWS`, default
//! on). Mapping and unmapping a view per read took the process's address
//! space lock twice a read, and every `UnmapViewOfFile` flushed the view's
//! translations on every core running a thread of the process (title,
//! render, translator threads alike) while driving streamed new cells in.
//! A view leaves only when its file keeps more than [`VIEWS_PER_FILE`]
//! (least recently hinted first) or when the file closes. Views are placed
//! above every address range a title may ask for (`xmem` `address_range`),
//! so they never take the low 4 GiB or a title's reservation.
//! `PrefetchVirtualMemory` reads into the file cache only: the prefetched
//! pages are not added to the process's working set.
//!
//! Off: a temporary view per hint, unmapped at once (as before).

const GRANULARITY: u64 = 64 << 10; // Windows file mapping offsets are 64 KiB aligned.
const MAX_HINT: usize = 1 << 20;
/// A cached view's size and alignment in its file.
const VIEW_SPAN: u64 = 64 << 20;
/// The cached views one file keeps at most (256 MiB of address space).
const VIEWS_PER_FILE: usize = 4;
/// The cached views the process keeps at most (16 GiB of address space,
/// no commit); past it hints take a temporary view.
const VIEWS_MOST: usize = 256;

const _: () = assert!(VIEW_SPAN.is_multiple_of(GRANULARITY));
const _: () = assert!(MAX_HINT as u64 <= VIEW_SPAN);

#[derive(Debug, PartialEq, Clone, Copy)]
struct Window {
    base: u64,
    skip: usize,
    len: usize,
}

impl Window {
    fn new(size: u64, offset: u64, bytes: u32) -> Option<Self> {
        if bytes == 0 || offset.checked_add(u64::from(bytes))? > size {
            return None;
        }
        let skip = offset % GRANULARITY;
        Some(Self {
            base: offset - skip,
            skip: skip as usize,
            len: (bytes as usize).min(MAX_HINT),
        })
    }

    /// The hint cut where cached views meet: (view start, offset, bytes).
    /// A hint is at most [`MAX_HINT`], so it meets at most two views.
    fn pieces(&self) -> impl Iterator<Item = (u64, u64, usize)> {
        let start = self.base + self.skip as u64;
        let end = start + self.len as u64;
        let mut at = start;
        std::iter::from_fn(move || {
            if at >= end {
                return None;
            }
            let view = at - at % VIEW_SPAN;
            let to = end.min(view + VIEW_SPAN);
            let piece = (view, at, (to - at) as usize);
            at = to;
            Some(piece)
        })
    }
}

/// The bytes a cached view starting at `view` maps of a file of `size`.
fn view_len(size: u64, view: u64) -> usize {
    (size - view).min(VIEW_SPAN) as usize
}

/// A file's cached views by their start in it, the most recently hinted last.
struct Views<V> {
    views: std::collections::VecDeque<(u64, std::sync::Arc<V>)>,
}

impl<V> Default for Views<V> {
    fn default() -> Self {
        Self { views: std::collections::VecDeque::new() }
    }
}

impl<V> Views<V> {
    /// The view at `start`, now the most recently used.
    fn get(&mut self, start: u64) -> Option<std::sync::Arc<V>> {
        let at = self.views.iter().position(|(s, _)| *s == start)?;
        let entry = self.views.remove(at)?;
        let view = entry.1.clone();
        self.views.push_back(entry);
        Some(view)
    }

    /// Keeps `view` at `start`; the least recently used past `most`, which
    /// the caller drops outside its lock (that unmaps it, once no hint
    /// holds it any more).
    fn keep(&mut self, start: u64, view: std::sync::Arc<V>, most: usize) -> Vec<std::sync::Arc<V>> {
        self.views.push_back((start, view));
        let over = self.views.len().saturating_sub(most.max(1));
        self.views.drain(..over).map(|(_, v)| v).collect()
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.views.len()
    }
}

/// Whether files keep their views (`LARP_DSTORAGE_PREFETCH_VIEWS`, default
/// on; `0`/`off`/`false`: a temporary view per hint).
fn cached_views() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = !std::env::var("LARP_DSTORAGE_PREFETCH_VIEWS")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false"));
        tracing::info!(on, "dstorage: prefetch keeps its file views (LARP_DSTORAGE_PREFETCH_VIEWS)");
        on
    })
}

#[cfg(windows)]
mod view {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    use windows_sys::Win32::System::Memory::{
        FILE_MAP_READ, MEM_ADDRESS_REQUIREMENTS, MEM_EXTENDED_PARAMETER, MEMORY_MAPPED_VIEW_ADDRESS,
        MapViewOfFile, MapViewOfFile3, MemExtendedParameterAddressRequirements, PAGE_READONLY,
        PrefetchVirtualMemory, UnmapViewOfFile, WIN32_MEMORY_RANGE_ENTRY,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    /// Cached views are placed from here up: above every range a title's
    /// allocation may ask for (at most 46 bits, `xmem` `address_range`).
    const LOWEST: usize = 1 << 46;
    /// The highest user address on x64, inclusive (one less than a multiple
    /// of the allocation granularity, as the requirements need).
    const HIGHEST: usize = 0x7FFF_FFFE_FFFF;

    /// Cached views alive in the process.
    pub(super) static LIVE: AtomicUsize = AtomicUsize::new(0);

    /// A cached read-only view, unmapped when the last holder lets it go.
    pub(super) struct View {
        pub(super) at: *mut core::ffi::c_void,
        #[cfg(test)]
        pub(super) len: usize,
    }
    // SAFETY: a read-only mapping of an immutable (share-read) file; the
    // address is only handed to the prefetch call and unmapped once in drop.
    unsafe impl Send for View {}
    unsafe impl Sync for View {}

    impl Drop for View {
        fn drop(&mut self) {
            // SAFETY: mapped by `View::map`, unmapped only here.
            let ok = unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.at }) };
            debug_assert!(ok != 0, "dstorage: a cached prefetch view did not unmap");
            LIVE.fetch_sub(1, Relaxed);
        }
    }

    impl View {
        /// `len` bytes of `section` from `offset` (a multiple of the
        /// granularity), high in the address space; None past [`super::VIEWS_MOST`]
        /// or when the system maps none there.
        pub(super) fn map(section: windows_sys::Win32::Foundation::HANDLE, offset: u64, len: usize) -> Option<View> {
            if LIVE.fetch_add(1, Relaxed) >= super::VIEWS_MOST {
                LIVE.fetch_sub(1, Relaxed);
                return None;
            }
            let mut requirements = MEM_ADDRESS_REQUIREMENTS {
                LowestStartingAddress: LOWEST as *mut core::ffi::c_void,
                HighestEndingAddress: HIGHEST as *mut core::ffi::c_void,
                Alignment: 0,
            };
            let mut parameter = MEM_EXTENDED_PARAMETER::default();
            parameter.Anonymous1._bitfield = MemExtendedParameterAddressRequirements as u64;
            parameter.Anonymous2.Pointer = (&raw mut requirements).cast();
            // SAFETY: the section is open and holds `offset + len` bytes; the
            // requirements live through the call.
            let view = unsafe {
                MapViewOfFile3(
                    section,
                    GetCurrentProcess(),
                    std::ptr::null(),
                    offset,
                    len,
                    0,
                    PAGE_READONLY,
                    &mut parameter,
                    1,
                )
            };
            if view.Value.is_null() {
                LIVE.fetch_sub(1, Relaxed);
                return None;
            }
            Some(View {
                at: view.Value,
                #[cfg(test)]
                len,
            })
        }
    }

    /// Asks the system to read `len` bytes at `at` into the file cache.
    ///
    /// # Safety
    /// `[at, at + len)` lies in a view that stays mapped through the call.
    pub(super) unsafe fn prefetch(at: *mut core::ffi::c_void, len: usize) {
        let range = WIN32_MEMORY_RANGE_ENTRY { VirtualAddress: at, NumberOfBytes: len };
        // SAFETY: as the caller guarantees.
        unsafe { PrefetchVirtualMemory(GetCurrentProcess(), 1, &range, 0) };
    }

    /// The hint through a view of its own, unmapped at once.
    pub(super) fn transient(section: windows_sys::Win32::Foundation::HANDLE, window: &super::Window) {
        let super::Window { base, skip, len } = *window;
        // SAFETY: the aligned view includes the entire hint and stays mapped through the call.
        unsafe {
            let view = MapViewOfFile(section, FILE_MAP_READ, (base >> 32) as u32, base as u32, skip + len);
            if view.Value.is_null() {
                return;
            }
            prefetch(view.Value.byte_add(skip), len);
            UnmapViewOfFile(view);
        }
    }
}

#[cfg(windows)]
#[derive(Default)]
pub(super) struct Mapping {
    section: std::sync::OnceLock<Option<std::os::windows::io::OwnedHandle>>,
    views: std::sync::Mutex<Views<view::View>>,
}

#[cfg(windows)]
impl Mapping {
    pub(super) fn hint(&self, file: &std::fs::File, size: u64, offset: u64, bytes: u32) {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows_sys::Win32::System::Memory::{CreateFileMappingW, PAGE_READONLY};

        let Some(window) = Window::new(size, offset, bytes) else {
            return;
        };
        let Some(mapping) = self.section.get_or_init(|| {
            // SAFETY: the file remains open. Zero maximum size uses its current length.
            let handle = unsafe {
                CreateFileMappingW(
                    file.as_raw_handle(),
                    std::ptr::null(),
                    PAGE_READONLY,
                    0,
                    0,
                    std::ptr::null(),
                )
            };
            // SAFETY: a successful call returns a new handle owned by this file object.
            (!handle.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(handle) })
        }) else {
            return;
        };
        let section = mapping.as_raw_handle();
        if !cached_views() {
            view::transient(section, &window);
            return;
        }
        for (start, at, len) in window.pieces() {
            match self.view(section, size, start) {
                // SAFETY: the piece lies in the view (`Window::pieces`), which
                // this reference keeps mapped through the call.
                Some(v) => unsafe { view::prefetch(v.at.byte_add((at - start) as usize), len) },
                None => {
                    let skip = at % GRANULARITY;
                    view::transient(section, &Window { base: at - skip, skip: skip as usize, len });
                }
            }
        }
    }

    /// The cached view at `start` (a multiple of [`VIEW_SPAN`]), mapped now
    /// if the file has none there.
    fn view(&self, section: windows_sys::Win32::Foundation::HANDLE, size: u64, start: u64) -> Option<std::sync::Arc<view::View>> {
        let mut views = self.views.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(v) = views.get(start) {
            return Some(v);
        }
        drop(views);
        // MapViewOfFile3 can wait on unrelated address-space changes. Other
        // readers can hit this file's cache while the kernel maps our span.
        let mapped = view::View::map(section, start, view_len(size, start)).map(std::sync::Arc::new);
        let mut views = self.views.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(winner) = views.get(start) {
            drop(views);
            drop(mapped);
            return Some(winner);
        }
        let v = mapped?;
        let evicted = views.keep(start, v.clone(), VIEWS_PER_FILE);
        drop(views);
        // (Unmapped here, outside the lock, unless a hint still holds one.)
        drop(evicted);
        Some(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn invalid_ranges_do_not_create_a_mapping() {
        let file = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
        let size = file.metadata().unwrap().len();
        let mapping = Mapping::default();
        mapping.hint(&file, size, size, 1);
        assert!(mapping.section.get().is_none());
        mapping.hint(&file, size, size - 1, 1);
        assert!(mapping.section.get().is_some_and(Option::is_some));
    }

    #[cfg(windows)]
    #[test]
    fn hints_reuse_one_cached_view_and_drop_unmaps_it() {
        let file = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
        let size = file.metadata().unwrap().len();
        assert!(size > 3 * GRANULARITY, "the test binary is large enough");
        let mapping = Mapping::default();
        mapping.hint(&file, size, 0, 4096);
        let first = {
            let views = mapping.views.lock().unwrap();
            assert_eq!(views.len(), 1);
            views.views[0].1.clone()
        };
        assert!(first.at as usize >= 1 << 46, "views stay above every title range");
        assert_eq!(first.len, view_len(size, 0));
        // Later reads in the same span map nothing: the one view serves them.
        mapping.hint(&file, size, GRANULARITY + 17, 8192);
        mapping.hint(&file, size, 2 * GRANULARITY, 1 << 16);
        {
            let views = mapping.views.lock().unwrap();
            assert_eq!(views.len(), 1);
            assert!(std::sync::Arc::ptr_eq(&views.views[0].1, &first));
        }
        let weak = std::sync::Arc::downgrade(&first);
        drop(first);
        assert!(weak.upgrade().is_some(), "the file keeps its view between reads");
        drop(mapping);
        assert!(weak.upgrade().is_none(), "the file's close unmaps its views");
    }

    #[cfg(windows)]
    #[test]
    fn concurrent_misses_share_one_cached_mapping() {
        use std::os::windows::io::AsRawHandle;
        let file = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
        let size = file.metadata().unwrap().len();
        let mapping = Mapping::default();
        mapping.hint(&file, size, 0, 1);
        let section = mapping.section.get().unwrap().as_ref().unwrap();
        mapping.views.lock().unwrap().views.clear();
        let start = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            let threads: Vec<_> = (0..8).map(|_| scope.spawn(|| {
                start.wait();
                mapping.view(section.as_raw_handle(), size, 0).unwrap()
            })).collect();
            let results: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
            let views = mapping.views.lock().unwrap();
            assert_eq!(views.len(), 1);
            assert!(results.iter().all(|v| std::sync::Arc::ptr_eq(v, &views.views[0].1)));
        });
    }

    #[test]
    fn views_evict_the_least_recently_hinted_past_the_cap() {
        let mut views = Views::<u32>::default();
        for start in 0..VIEWS_PER_FILE as u64 {
            assert!(views.keep(start * VIEW_SPAN, std::sync::Arc::new(start as u32), VIEWS_PER_FILE).is_empty());
        }
        // Touch the oldest: the second oldest goes next.
        assert_eq!(views.get(0).as_deref(), Some(&0));
        let evicted = views.keep(99 * VIEW_SPAN, std::sync::Arc::new(99), VIEWS_PER_FILE);
        assert_eq!(evicted.iter().map(|v| **v).collect::<Vec<_>>(), vec![1]);
        assert_eq!(views.len(), VIEWS_PER_FILE);
        assert!(views.get(VIEW_SPAN).is_none());
        assert_eq!(views.get(99 * VIEW_SPAN).as_deref(), Some(&99));
    }

    #[test]
    fn pieces_split_only_where_views_meet() {
        let size = 4 * VIEW_SPAN;
        let inside = Window::new(size, VIEW_SPAN + 5, 4096).unwrap();
        assert_eq!(inside.pieces().collect::<Vec<_>>(), vec![(VIEW_SPAN, VIEW_SPAN + 5, 4096)]);
        let across = Window::new(size, 2 * VIEW_SPAN - 100, 300).unwrap();
        assert_eq!(
            across.pieces().collect::<Vec<_>>(),
            vec![(VIEW_SPAN, 2 * VIEW_SPAN - 100, 100), (2 * VIEW_SPAN, 2 * VIEW_SPAN, 200)]
        );
        // The capped hint is what is cut.
        let capped = Window::new(size, 0, u32::MAX >> 4).unwrap();
        assert_eq!(capped.pieces().map(|p| p.2).sum::<usize>(), MAX_HINT);
        // The last view of a file is its tail.
        assert_eq!(view_len(size + 10, 4 * VIEW_SPAN), 10);
        assert_eq!(view_len(size, 0), VIEW_SPAN as usize);
    }

    #[test]
    fn unaligned_read_at_eof_keeps_high_offset_bits() {
        let base = (1 << 33) + GRANULARITY;
        let end = base + GRANULARITY + 6;
        let window = Window::new(end, end - 7, 7).unwrap();
        assert_eq!(window.base, base);
        assert_eq!(window.skip, GRANULARITY as usize - 1);
        assert_eq!(window.len, 7);
        assert_eq!(window.pieces().collect::<Vec<_>>(), vec![(end - 7 - (end - 7) % VIEW_SPAN, end - 7, 7)]);
    }

    #[test]
    fn cap_applies_only_after_validating_the_full_read() {
        let end = u64::from(u32::MAX) + 1;
        assert_eq!(Window::new(end, 1, u32::MAX).unwrap().len, MAX_HINT);
        assert_eq!(Window::new(end, 2, u32::MAX), None);
        assert_eq!(Window::new(end, 0, 0), None);
        assert_eq!(Window::new(u64::MAX, u64::MAX - 1, 2), None);
    }
}
