//! Hooks in the title's own code, placed before it runs: the table for
//! the build is `larp_game::hooks`, the detours are the loader's, and
//! what a hook learns goes to the graphics side.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

static FENCE_WAIT_ORIG: AtomicUsize = AtomicUsize::new(0);
static DEFAULT_COMPARE: AtomicUsize = AtomicUsize::new(0);
static FALLBACKS: AtomicU64 = AtomicU64::new(0);
static FAST_HITS: AtomicU64 = AtomicU64::new(0);
static SPIN_HITS: AtomicU64 = AtomicU64::new(0);
static WAKE_HITS: AtomicU64 = AtomicU64::new(0);
static TIMEOUT_HITS: AtomicU64 = AtomicU64::new(0);
static TIMEOUTS: AtomicU64 = AtomicU64::new(0);

/// The retail build (1.0.2.1) every hard-coded offset below is for.
const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// Retail: how bright the title draws white in its interface on an HDR
/// output, a `u32` of nits. The settings' apply works it out from the peak
/// brightness, the brightness and the black level (stored at
/// title+0x2912CC0, within 70 to 1200), and the interface composite's
/// constants are made with it (title+0x11FE5F).
const INTERFACE_WHITE: usize = 0x916_2C5C;

fn opt_fence_wait_enabled() -> bool {
    match std::env::var("LARP_OPT_FENCE_WAIT").ok().as_deref().map(str::trim) {
        Some("0" | "off" | "false" | "no" | "OFF" | "FALSE" | "NO") => false,
        _ => true,
    }
}

/// Installs the native WaitOnAddress fence wait on the supported retail build
/// unless disabled via `LARP_OPT_FENCE_WAIT=0` (`larpcity/larp#4477`).
pub fn fence_wait(blake3_hex: &str, base: usize) {
    node_wait::install(blake3_hex, base);
    // The title's recursive locks also wait when GPU fence detours are off.
    watchdog_lock::install(blake3_hex, base);
    watchdog_table::install(blake3_hex, base);
    node_lock::install(blake3_hex, base);
    // Cache the switch before title threads run, even with the detour off.
    #[cfg(feature = "diagnostics")]
    larp_gpu::fence::waits::enabled();
    if !opt_fence_wait_enabled() {
        return;
    }
    let Some(hook) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.fence_wait) else {
        tracing::debug!("hook: fence wait is unavailable for this build");
        return;
    };
    DEFAULT_COMPARE.store(base + hook.default_compare, Ordering::Relaxed);
    let f = hook.wait;
    // SAFETY: this build's entry and signature are known, and the title
    // has not started yet.
    match unsafe {
        larp_loader::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            fence_wait_detour as *const () as usize,
            &FENCE_WAIT_ORIG,
        )
    } {
        Ok(()) => tracing::info!("hook: installed title fence wait (WaitOnAddress)"),
        Err(error) => tracing::warn!(%error, "hook: could not install title fence wait"),
    }
}

const WATCHDOG_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

mod node_lock;
mod watchdog_table;

/// #1889: the worker at +0x27efac enters the title's recursive lock. Its
/// contended path at +0xa7c3ee loops immediately when +0x6180 cannot retain
/// a semaphore slot. A failed compare normally updates the caller's snapshot
/// and the loop makes progress. An unchanged, unavailable slot can burn a
/// whole processor until the watchdog fires. Back off only in that case.
/// This cannot repair a stale object or replace a missing unlock.
mod watchdog_lock {
    use std::cell::Cell;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    const CALL: usize = 0xA7_C3EE;
    const WAIT: usize = 0x6180;
    const ORIGINAL: [u8; 5] = [0xE8, 0x8D, 0x9D, 0x58, 0xFF];
    type Wait = unsafe extern "system" fn(usize, u32, *mut u64) -> u8;
    static WAIT_FN: OnceLock<Wait> = OnceLock::new();

    pub(super) fn install(hash: &str, base: usize) {
        if !std::env::var("LARP_TITLE_WATCHDOG").is_ok_and(|s| s.trim() == "lock-retry") {
            return;
        }
        if !super::WATCHDOG_BUILD.eq_ignore_ascii_case(hash) {
            tracing::warn!("hook: lock retry unavailable for this build");
            return;
        }
        // SAFETY: this exact image is mapped before title execution. The
        // caller passes the semaphore, a count of one and a stack snapshot.
        let original = unsafe { std::mem::transmute::<usize, Wait>(base + WAIT) };
        if WAIT_FN.set(original).is_err() {
            return;
        }
        // SAFETY: the loader verifies the direct call and its destination.
        // No other call to the semaphore helper is redirected.
        match unsafe { larp_loader::call_site(base + CALL, &ORIGINAL, wait as *const () as usize) } {
            Ok(()) => tracing::info!("hook: recursive lock retry backoff enabled"),
            Err(error) => tracing::warn!(%error, "hook: lock retry not installed"),
        }
    }

    const LIMIT: u32 = 1024;

    #[derive(Clone, Copy, Default)]
    struct Retries {
        semaphore: usize,
        snapshot: u64,
        repeats: u32,
    }

    impl Retries {
        fn pause(&mut self, semaphore: usize, before: u64, after: u64, result: u8) -> bool {
            // The low seven bits are the slot, 127 requests a new one.
            if result != 0 || before != after || after & 127 == 127 {
                self.repeats = 0;
                return false;
            }
            if self.semaphore != semaphore || self.snapshot != after {
                *self = Self { semaphore, snapshot: after, repeats: 0 };
            }
            self.repeats += 1;
            if self.repeats < LIMIT {
                return false;
            }
            self.repeats = 0;
            true
        }
    }

    unsafe extern "system" fn wait(semaphore: usize, count: u32, snapshot: *mut u64) -> u8 {
        thread_local! { static RETRIES: Cell<Retries> = Cell::default(); }
        let original = WAIT_FN.get().expect("published before the call site");
        // SAFETY: the snapshot belongs to this caller's stack. Only the
        // original function reads or modifies the shared semaphore.
        let (before, result, after) = unsafe {
            let before = snapshot.read();
            let result = original(semaphore, count, snapshot);
            (before, result, snapshot.read())
        };
        let mut retries = RETRIES.get();
        let pause = retries.pause(semaphore, before, after, result);
        RETRIES.set(retries);
        if pause {
            static WARNED: AtomicBool = AtomicBool::new(false);
            if !WARNED.swap(true, Ordering::Relaxed) {
                tracing::warn!(
                    slot = after & 127,
                    balance = (after as i64) >> 32,
                    "watchdog: recursive lock retried {LIMIT} times with unchanged semaphore"
                );
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        result
    }

    #[test]
    fn wrapper_forwards_the_count_result_and_changed_snapshot() {
        let rel = i32::from_le_bytes(ORIGINAL[1..].try_into().unwrap());
        assert_eq!((CALL + 5).wrapping_add_signed(rel as isize), WAIT);
        unsafe extern "system" fn mock(semaphore: usize, count: u32, word: *mut u64) -> u8 {
            // SAFETY: the test gives us a writable stack word.
            unsafe { word.write(semaphore as u64) };
            count as u8
        }
        assert!(WAIT_FN.set(mock).is_ok());
        let mut word = 7;
        // SAFETY: the mock accepts these arguments and lives through the test.
        assert_eq!(unsafe { wait(42, 1, &mut word) }, 1);
        assert_eq!(word, 42);
    }

    #[test]
    fn retries_only_back_off_on_the_same_failed_wait_without_progress() {
        let mut retries = Retries::default();
        for _ in 1..LIMIT {
            assert!(!retries.pause(10, 3, 3, 0));
        }
        assert!(retries.pause(10, 3, 3, 0));
        for (addr, before, after, result) in [
            (20, 3, 3, 0), (10, 4, 4, 0), (10, 3, 5, 0), (10, 3, 3, 1), (10, 127, 127, 0),
        ] {
            retries = Retries::default();
            for _ in 1..LIMIT {
                assert!(!retries.pause(10, 3, 3, 0));
            }
            assert!(!retries.pause(addr, before, after, result));
            assert!(!retries.pause(10, 3, 3, 0));
        }
    }
}

mod node_wait;

/// Detours the title's spatial audio endpoint initializer
/// (`larp_game::hooks::SpatialAudioInit`) to diagnose COM failures on the
/// default endpoint and fall back to a working spatial render endpoint.
/// Call before the title runs. Ported from larpcity/larp v1.3.0 (#3179).
pub fn spatial_audio_init(blake3_hex: &str, base: usize) {
    let Some(spec) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.spatial_audio_init.as_ref()) else {
        tracing::debug!("hook: none for this build (spatial audio fallback)");
        return;
    };
    // SAFETY: `spec` is looked up by this image's BLAKE3 hash and no title
    // thread runs yet.
    match unsafe { larp_hle::spatial_fallback::install(base, spec) } {
        Ok(()) => tracing::info!(
            "hook: spatial audio initializer at title+{:#x} hooked for COM diagnostics and endpoint fallback",
            spec.init.rva
        ),
        Err(e) => tracing::warn!(
            "hook: spatial audio initializer at title+{:#x} not hooked: {e}",
            spec.init.rva
        ),
    }
}

/// Release the stream manager's lock even when the mixer has no output.
/// This leaves endpoint selection and the nonzero-output path unchanged.
///
/// # Safety
/// `base` must map the image identified by `blake3_hex` before the title runs.
pub unsafe fn audio_mix_unlock(blake3_hex: &str, base: usize) {
    let Some(p) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.audio_mix_unlock) else {
        tracing::debug!("hook: none for this build (audio mix unlock)");
        return;
    };
    // SAFETY: the caller supplies the idle image for this table. The loader
    // checks the original branch bytes before changing its displacement.
    match unsafe { larp_loader::patch(base + p.rva, p.old, p.new) } {
        Ok(()) => tracing::info!("hook: audio mix unlocks when it has no output (title+{:#x})", p.rva),
        Err(e) => tracing::warn!("hook: audio mix unlock at title+{:#x} not patched: {e}", p.rva),
    }
}

#[repr(C)]
struct FenceDesc {
    context: usize,
    compare: usize,
}

/// Safety-net `WaitOnAddress` timeout in `fence_wait_detour` (LarpCity #5602).
/// `fence::set()` wakes waiters immediately via `WakeByAddressAll`, so 25 ms
/// avoids 1 ms OS timer wakeups on every 16–35 ms GPU-bound frame.
const FENCE_WAIT_TIMEOUT_MS: u32 = 25;

fn fence_reached(observed: u64, expected: u64) -> bool {
    observed.wrapping_sub(expected) & 0x0080_0000_0000_0000 == 0
}

extern "system" fn fence_wait_detour(obj: *const c_void, expected: u64, desc: *const FenceDesc, mode: u8) {
    let fallback = || {
        FALLBACKS.fetch_add(1, Ordering::Relaxed);
        type Original = extern "system" fn(*const c_void, u64, *const FenceDesc, u8);
        // SAFETY: the installed detour saved the original with this ABI.
        let original: Original = unsafe { std::mem::transmute(FENCE_WAIT_ORIG.load(Ordering::Acquire)) };
        original(obj, expected, desc, mode);
    };
    if obj.is_null() || desc.is_null() {
        return fallback();
    }
    // SAFETY: the title passes a live descriptor for this call.
    let desc = unsafe { &*desc };
    if desc.context != 0 || desc.compare != DEFAULT_COMPARE.load(Ordering::Relaxed) {
        return fallback();
    }
    type Address = extern "system" fn(*const c_void) -> u64;
    // SAFETY: the title's live fence object has an address method at slot 12.
    let get_address: Address = unsafe {
        let vtable = *obj.cast::<*const usize>();
        std::mem::transmute(*vtable.add(0x60 / size_of::<usize>()))
    };
    let addr = get_address(obj);
    if addr == 0 || addr & 7 != 0 {
        return fallback();
    }
    // SAFETY: the fence owns this aligned qword throughout the call.
    let value = unsafe { &*(addr as *const AtomicU64) };
    let mut observed = value.load(Ordering::Acquire);
    if observed == u64::MAX {
        return fallback();
    }
    if fence_reached(observed, expected) {
        FAST_HITS.fetch_add(1, Ordering::Relaxed);
        return;
    }
    for _ in 0..64 {
        std::hint::spin_loop();
        observed = value.load(Ordering::Acquire);
        if observed == u64::MAX {
            return fallback();
        }
        if fence_reached(observed, expected) {
            SPIN_HITS.fetch_add(1, Ordering::Relaxed);
            return;
        }
    }
    // One sample across wakes and retries, excluding spins and the original call.
    #[cfg(feature = "diagnostics")]
    let finish_wait = larp_gpu::fence::waits::start_title();
    loop {
        // SAFETY: `addr` is an aligned live fence qword and `observed` is a local u64.
        let woken = unsafe {
            larp_hle::wait_on_address(addr as *const c_void, (&raw const observed).cast(), 8, FENCE_WAIT_TIMEOUT_MS)
        };
        observed = value.load(Ordering::Acquire);
        if observed == u64::MAX {
            #[cfg(feature = "diagnostics")]
            finish_wait();
            return fallback();
        }
        if fence_reached(observed, expected) {
            #[cfg(feature = "diagnostics")]
            finish_wait();
            let hit = if woken { &WAKE_HITS } else { &TIMEOUT_HITS };
            let hits = hit.fetch_add(1, Ordering::Relaxed) + 1;
            if hits == 1 || (hits >= 64 && hits.is_power_of_two()) || hits % 4096 == 0 {
                tracing::info!(
                    fast_hits = FAST_HITS.load(Ordering::Relaxed),
                    spin_hits = SPIN_HITS.load(Ordering::Relaxed),
                    wake_hits = WAKE_HITS.load(Ordering::Relaxed),
                    timeout_hits = TIMEOUT_HITS.load(Ordering::Relaxed),
                    timeouts = TIMEOUTS.load(Ordering::Relaxed),
                    fallbacks = FALLBACKS.load(Ordering::Relaxed),
                    "hook: title fence wait counters"
                );
            }
            return;
        }
        if !woken {
            TIMEOUTS.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Patches the title's constant buffer uploads in the image at `base` to
/// allocate on 256 bytes of the transient pool, if it is a build we have
/// them for (`larp_game::hooks::Hooks::constant_alignments`): a table's
/// constant view in the fed graphics heap is then on 256 bytes of its card
/// buffer, and bound where it is with no copy where no heap view reads it
/// (`larp_gpu`'s `draw::table_constants`). Without them such a view is
/// copied into the list's scratch memory there, as any view off 256 bytes
/// is. Call before the title runs.
pub fn constant_uploads(blake3_hex: &str, base: usize) {
    let Some(hooks) = larp_game::hooks::hooks(blake3_hex).filter(|h| !h.constant_alignments.is_empty()) else {
        tracing::warn!("hook: none for this build (constant buffer uploads): tables' constant views are copied");
        return;
    };
    let placed = hooks
        .constant_alignments
        .iter()
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, and no title code runs yet; `mov r8d, 10h` becomes
        // `mov r8d, 100h`.
        .filter(|&&rva| match unsafe {
            larp_loader::patch(base + rva, &[0x41, 0xB8, 0x10, 0, 0, 0], &[0x41, 0xB8, 0, 1, 0, 0])
        } {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("hook: constant alignment at title+{rva:#x} not patched: {e}");
                false
            }
        })
        .count();
    tracing::debug!(
        "hook: {placed} of {} constant buffer uploads allocate on 256 bytes of the transient pool (bound in place)",
        hooks.constant_alignments.len()
    );
}

/// The write-combined heap's size given to the title in place of the
/// console's: the most its allocator's u32 offsets hold, on the heap's
/// 2 MiB pages.
const WC_HEAP: u64 = 0xF000_0000;
/// The alias pool's pages given to the title in place of the console's
/// (2 GiB): the title turns the count into bytes in 32 bits.
const ALIAS_PAGES: u32 = 0x8000;

/// `xmem_extheap_alloc_vfn` and `xmem_extheap_free_vfn` as they were.
static WC_HEAP_ALLOC: AtomicUsize = AtomicUsize::new(0);
static WC_HEAP_FREE: AtomicUsize = AtomicUsize::new(0);

/// In place of `xmem_extheap_alloc_vfn(allocator, size, align)`: the
/// function as it was, then the pages of what it handed out are committed
/// if the allocator is the write-combined heap's (`larp_gpu::wcdemand`).
extern "system" fn wc_heap_alloc(allocator: u64, size: u64, align: u64) -> u64 {
    // SAFETY: the function as it was, with its arguments.
    let original: extern "system" fn(u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(WC_HEAP_ALLOC.load(Ordering::Acquire)) };
    let at = original(allocator, size, align);
    larp_hle::wcdemand::allocated(allocator as usize, at as usize, size as usize);
    at
}

/// In place of `xmem_extheap_free_vfn(allocator, address)`: the pages only
/// this allocation holds are given back, then the function as it was.
extern "system" fn wc_heap_free(allocator: u64, at: u64) -> u64 {
    larp_hle::wcdemand::freeing(allocator as usize, at as usize);
    // SAFETY: the function as it was, with its arguments; its `rax` is passed back.
    let original: extern "system" fn(u64, u64) -> u64 =
        unsafe { std::mem::transmute(WC_HEAP_FREE.load(Ordering::Acquire)) };
    original(allocator, at)
}

/// Gives the title's write-combined heap and its alias pool room past the
/// console's (`larp_game::hooks::Capacities`), in the image at `base`,
/// if it is a build we have them for. Both are sized for the console's
/// memory, by the model the title sees, and the title stops at a break
/// when its render targets do not fit: at the render sizes and quality
/// options this host is given they do not (the pool's placer wanted 811
/// and 1293 MiB of its 710; the heap had no range for a target of the
/// output's size). Here neither size is memory: the heap is a reservation
/// committed as the title allocates from it (`larp_gpu::wcdemand`), and
/// the pool's pages are a section never committed, its targets and buffers
/// on the card only (`larp_gpu::regions`).
///
/// The pool's page numbers lie in a table in the image with room for 1 GiB
/// of pages, so the table moves to memory of ours near the image and the
/// four instructions that address it are aimed there; without that the
/// pool keeps the console's size. Call before the title runs.
pub fn capacities(blake3_hex: &str, base: usize) {
    let Some(c) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.capacities.as_ref()) else {
        tracing::warn!("hook: none for this build (capacities): the write-combined heap and the alias pool are the console's");
        return;
    };
    larp_hle::title_wc_heap(base + c.wc_heap_allocator);
    install_wc_demand(c, base);
    // Changes no size: whoever owns the pools below, it is ours.
    map_alias_targets_whole(c, base);
    let target = crate::mods::ultrawide_target();
    // Native and oversized ini runs can write these same capacity sites.
    // Settle those before touching any site. A rejected patch falls back
    // to the ordinary title path, a successful one owns all three pools.
    if target.is_some_and(|t| !t.hosted) && larp_ultrawide::settle() {
        tracing::info!("hook: VI-Ultrawide owns the render pools and back-buffer budget");
        return;
    }
    let enlarged = enlarge_render_pools(c, base);
    backbuffer_budget(c, base, enlarged, target.filter(|t| t.hosted));
}

/// The title's function that maps one page of the alias pool
/// (`Capacities::alias_map_page`).
static ALIAS_MAP_PAGE: AtomicUsize = AtomicUsize::new(0);

/// In place of the loop that maps an aliased target page by page: `count`
/// pages from `address` on, by their `indexes` into the pool's `table` of
/// page numbers.
extern "system" fn alias_target_map(address: usize, indexes: *const usize, count: usize, table: *const usize) {
    larp_hle::map_alias_target(
        address,
        count,
        // SAFETY: the title's own arrays, read as its loop reads them.
        |i| unsafe { table.add(indexes.add(i).read()).read() },
        |at, page| {
            // SAFETY: the title's own function, with the arguments its loop gives it.
            let map: extern "system" fn(usize, usize) -> usize =
                unsafe { std::mem::transmute(ALIAS_MAP_PAGE.load(Ordering::Acquire)) };
            map(at, page);
        },
    );
}

/// Has the alias pool's placer map each target at once. It runs at start-up
/// and at every frame reset, stops the title's drawing until it is through,
/// and maps the pool page by page: some 47,000 calls, each of which takes
/// the view before it away and maps it again a page longer. The picture
/// stood still there for 1.4 to 2.6 s in 53 starts.
fn map_alias_targets_whole(c: &larp_game::hooks::Capacities, base: usize) {
    let on = std::env::var("LARP_ALIAS_MAP_WHOLE").ok().is_none_or(|s| s.trim() != "0");
    tracing::info!(on, "hook: the alias pool's targets mapped whole (LARP_ALIAS_MAP_WHOLE)");
    if !on {
        return;
    }
    ALIAS_MAP_PAGE.store(base + c.alias_map_page, Ordering::Release);
    let (numbers, again) = (&c.alias_map_numbers, &c.alias_map_again);
    // SAFETY (every patch below): the table is for this exact image (its
    // hash), mapped at `base`; each patch compares the bytes it replaces,
    // and no title code runs yet.
    let put = |rva: usize, old: &[u8], new: &[u8]| unsafe { larp_loader::patch(base + rva, old, new) };
    let placed = put(numbers.rva, numbers.old, numbers.new)
        .and_then(|()| put(again.rva, again.old, again.new))
        .and_then(|()| unsafe {
            larp_loader::call_site(
                base + c.alias_map_call.rva,
                &c.alias_map_call.bytes,
                alias_target_map as *const () as usize,
            )
        });
    if let Err(e) = placed {
        // All three or none: a site not written yet is left alone.
        let _ = put(again.rva, again.new, again.old);
        let _ = put(numbers.rva, numbers.new, numbers.old);
        tracing::warn!("hook: the alias pool's targets stay mapped page by page: {e}");
    }
}

fn install_wc_demand(c: &larp_game::hooks::Capacities, base: usize) {
    // The heap committed as it is used: both entries hooked, or the heap
    // stays the title's own commit (at the size patched below).
    let entries = [
        ("xmem_extheap_alloc_vfn", c.wc_heap_alloc, wc_heap_alloc as *const () as usize, &WC_HEAP_ALLOC),
        ("xmem_extheap_free_vfn", c.wc_heap_free, wc_heap_free as *const () as usize, &WC_HEAP_FREE),
    ];
    // SAFETY: the image is mapped at `base`; each entry's bytes are read.
    let differs = entries
        .iter()
        .find(|(_, f, ..)| unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) } != f.entry);
    match differs {
        Some((name, f, ..)) => tracing::warn!("hook: {name} at title+{:#x} is not the code the table names", f.rva),
        None => {
            // SAFETY: the table is for this exact image (its hash), mapped at `base`, its
            // entries compared above, and no title code runs yet. The alloc's detour goes
            // first: alone it commits pages that are committed already.
            let placed = entries.iter().all(|&(name, f, hook, original)| {
                match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
                    Ok(()) => true,
                    Err(e) => {
                        tracing::warn!("hook: {name} at title+{:#x} not placed: {e}", f.rva);
                        false
                    }
                }
            });
            if placed {
                larp_hle::wcdemand::arm(base + c.wc_heap_allocator);
                tracing::debug!("hook: write-combined heap reserved, committed as the title allocates from it");
            }
        }
    }
}

/// Only a complete set of checked patches qualifies for Series S DLAA.
/// Back buffers still need their own budget if any of these steps fail.
fn enlarge_render_pools(c: &larp_game::hooks::Capacities, base: usize) -> bool {
    // SAFETY (every patch below): the table is for this exact image (its
    // hash), mapped at `base`; each patch replaces bytes it compares
    // first with as many, and no title code runs yet.
    let heap = c
        .wc_heap
        .iter()
        .filter(|&&(rva, size)| match unsafe {
            larp_loader::patch(base + rva, &size.to_le_bytes(), &WC_HEAP.to_le_bytes())
        } {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("hook: write-combined heap size at title+{rva:#x} not patched: {e}");
                false
            }
        })
        .count();
    tracing::debug!(
        "hook: write-combined heap of {WC_HEAP:#x} bytes in {heap} of {} rows of the title's sizes",
        c.wc_heap.len()
    );

    let table = match larp_loader::near_data(base + c.alias_page_table, ALIAS_PAGES as usize * 8) {
        Ok(table) => table,
        Err(e) => {
            tracing::warn!("hook: alias pool not enlarged: {e}");
            return false;
        }
    };
    // An instruction that addresses the table, aimed at `to`.
    let lea = |rva: usize, head: [u8; 3], to: usize| -> Option<[u8; 7]> {
        let disp = i32::try_from(to as i64 - (base + rva + 7) as i64).ok()?;
        let mut code = [0u8; 7];
        code[..3].copy_from_slice(&head);
        code[3..].copy_from_slice(&disp.to_le_bytes());
        Some(code)
    };
    let image = base + c.alias_page_table;
    let mut moved = 0;
    for &(rva, head) in &c.alias_page_table_uses {
        let done = match (lea(rva, head, image), lea(rva, head, table)) {
            (Some(old), Some(new)) => unsafe { larp_loader::patch(base + rva, &old, &new) }.map_err(|e| e.to_string()),
            _ => Err("the table of ours is out of reach".to_owned()),
        };
        if let Err(e) = done {
            tracing::warn!("hook: alias pool not enlarged: its page table's use at title+{rva:#x}: {e}");
            break;
        }
        moved += 1;
    }
    if moved < c.alias_page_table_uses.len() {
        // All four or none: the page allocation fills the table the placer reads.
        for &(rva, head) in &c.alias_page_table_uses[..moved] {
            if let (Some(old), Some(new)) = (lea(rva, head, image), lea(rva, head, table)) {
                // SAFETY: as above; the bytes written a moment ago.
                let _ = unsafe { larp_loader::patch(base + rva, &new, &old) };
            }
        }
        return false;
    }
    let pages = c
        .alias_pages
        .iter()
        .filter(|&&(rva, opcode, count)| {
            let code = |n: u32| {
                let mut code = [opcode; 5];
                code[1..].copy_from_slice(&n.to_le_bytes());
                code
            };
            match unsafe { larp_loader::patch(base + rva, &code(count), &code(ALIAS_PAGES)) } {
                Ok(()) => true,
                Err(e) => {
                    tracing::warn!("hook: alias pool page count at title+{rva:#x} not patched: {e}");
                    false
                }
            }
        })
        .count();
    if pages > 0 {
        larp_hle::alias_pool_pages(ALIAS_PAGES as usize);
    }
    tracing::debug!(
        "hook: alias pool of {ALIAS_PAGES:#x} pages ({} MiB) in {pages} of {} console models' counts, its page table moved to {table:#x}",
        ALIAS_PAGES as usize >> 4,
        c.alias_pages.len()
    );
    heap == c.wc_heap.len() && pages == c.alias_pages.len()
}

/// The budget of the block the title's back buffers are carved from, sized
/// for this run's output. `tex_backbuffers_create_q`
/// (title+0x247AD10; once, from the render thread's device init) hands a
/// budget by console class to an allocation hook, which takes one block of
/// that size and carves every back buffer from it; the title then breaks
/// unless under 2 MiB of the block is left. So the budget is the use
/// rounded up to 2 MiB, not a most: the stock Series X one (two 4K
/// buffers) starts at no other output, and the stock Series S one (a
/// 1080p set and the UI plane's 4K set) not at 4K, where the UI plane is
/// off (issue: Series S with the 4K output a Series X run saved asserted
/// at title+0x247AF2D).
///
/// Each set has two RGBA8 buffers in 128x128 tiles of 64 KiB. The title
/// uses a 4K UI plane below 4K and none at 4K. With VI-Ultrawide applied
/// the UI can have its own scale, and the leftover check is disabled.
fn backbuffer_budget(
    c: &larp_game::hooks::Capacities,
    base: usize,
    enlarged: bool,
    target: Option<crate::mods::UltrawideTarget>,
) {
    let sites = c.backbuffer_budget;
    let early = budget_now(larp_hle::settings::output_size(), target.is_some())
        .map(|(w, h)| ((w, h), patch_backbuffer_budget(&sites, base, w, h, None)));
    // The first settings apply settles any pending resolution. Patch each
    // site once and only certify the actual output for Series S DLAA.
    larp_hle::settings::on_output(move |w, h| {
        let ((w, h), ui) = backbuffer_target((w, h), target, larp_ultrawide::settle);
        let ready = match early {
            Some((size, patched)) => patched && size == (w, h),
            None => patch_backbuffer_budget(&sites, base, w, h, ui),
        };
        if enlarged && ready {
            larp_hle::dlss::render_pools_ready(w, h);
        }
    });
}

/// Even a listed mode can be superseded by the Ultrawide toggle.
fn budget_now(output: Option<(u32, u32)>, pending: bool) -> Option<(u32, u32)> {
    output.filter(|&(w, h)| !pending && larp_game::settings::title_lists(w, h))
}

fn backbuffer_target(
    title: (u32, u32),
    pending: Option<crate::mods::UltrawideTarget>,
    settle: impl FnOnce() -> bool,
) -> ((u32, u32), Option<(u32, u32)>) {
    match pending {
        Some(target) if settle() => (target.output, Some(target.ui)),
        _ => (title, None),
    }
}

fn backbuffer_budget_for(w: u32, h: u32, ui: Option<(u32, u32)>) -> Option<u32> {
    if w == 0 || h == 0 {
        return None;
    }
    let surface = |w: u32, h: u32| u64::from(w.div_ceil(128)) * u64::from(h.div_ceil(128)) * 0x10000;
    let ui_plane = if ui.is_none() && (w, h) == (3840, 2160) {
        0
    } else {
        let (ui_w, ui_h) = ui.unwrap_or_else(|| larp_game::settings::ui_plane(w, h));
        2 * surface(ui_w, ui_h)
    };
    u32::try_from((ui_plane + 2 * surface(w, h)).next_multiple_of(0x20_0000)).ok()
}

/// The back-buffer block's budget patched for a `w` x `h` output, once a run.
fn patch_backbuffer_budget(
    sites: &[(usize, u8, u32); 2],
    base: usize,
    w: u32,
    h: u32,
    ui: Option<(u32, u32)>,
) -> bool {
    // At 4K the title has a UI plane only where it is asked for: with the
    // buffers of both in the block then.
    let ui = ui.or_else(|| ((w, h) == (3840, 2160) && larp_hle::settings::ui_plane_at_4k()).then_some((w, h)));
    let Some(size) = backbuffer_budget_for(w, h, ui) else { return false };
    let mut patched = 0;
    for &(rva, opcode, stock) in sites {
        let code = |n: u32| {
            let mut code = [opcode; 5];
            code[1..].copy_from_slice(&n.to_le_bytes());
            code
        };
        // SAFETY: the table is for this exact image, mapped at `base`; the
        // stock bytes are compared before the write; the back buffers'
        // creation, the only code that runs these, has not run yet.
        match unsafe { larp_loader::patch(base + rva, &code(stock), &code(size)) } {
            Ok(()) => patched += 1,
            Err(e) => tracing::warn!("hook: back-buffer budget at title+{rva:#x} not patched: {e}"),
        }
    }
    tracing::info!(ultrawide_ui = ?ui, "hook: back-buffer block of {size:#x} bytes for a {w}x{h} output, {patched} of 2 budgets patched");
    let fits = patched == sites.len();
    if fits && (w, h) == (3840, 2160) && ui == Some((w, h)) {
        larp_hle::settings::ui_room_at_4k();
    }
    fits
}

type SlotEnsureFn = unsafe extern "system" fn(usize, u32, usize) -> usize;
type RangeLockFn = unsafe extern "system" fn(usize);

static SLOT_ENSURE_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static RANGE_ALLOCATOR: std::sync::OnceLock<RangeAllocatorHook> = std::sync::OnceLock::new();

struct RangeAllocatorHook {
    object: usize,
    lock: RangeLockFn,
    unlock: RangeLockFn,
    capacity: usize,
    watermark: usize,
    head_a: usize,
    head_b: usize,
    logged: AtomicBool,
}

impl RangeAllocatorHook {
    /// The four free/alloc helpers take this same owner-counted lock. Holding
    /// it across the original call also covers the initial size reads and the
    /// tail call that consumes the slot. As in the helpers, the title must
    /// return normally for the matching unlock to run.
    unsafe fn ensure(&self, original: SlotEnsureFn, this: usize, size: u32, slot: usize) -> usize {
        // SAFETY: the caller supplies the original arguments and the mapped
        // allocator's functions, lock object and aligned globals. Snapshot
        // under the lock, but leave all logging until after the unlock.
        let (out, geometry) = unsafe {
            (self.lock)(self.object);
            let geometry = if self.logged.load(Ordering::Relaxed) {
                None
            } else {
                self.logged.store(true, Ordering::Relaxed);
                Some((
                    (self.capacity as *const u32).read_volatile(),
                    (self.watermark as *const u16).read_volatile(),
                    (self.head_a as *const u16).read_volatile(),
                    (self.head_b as *const u16).read_volatile(),
                ))
            };
            let out = original(this, size, slot);
            (self.unlock)(self.object);
            (out, geometry)
        };
        if let Some((capacity, watermark, head_a, head_b)) = geometry {
            if u32::from(head_a) + 2 == capacity && u32::from(head_b) + 1 == capacity {
                tracing::info!(capacity, watermark, head_a, head_b, "hook: range allocator geometry");
            } else {
                tracing::warn!(capacity, watermark, head_a, head_b, "hook: unexpected range allocator list heads");
            }
        }
        out
    }
}

unsafe extern "system" fn slot_ensure_locked(this: usize, size: u32, slot: usize) -> usize {
    let hook = RANGE_ALLOCATOR.get().expect("set before placing the slot detour");
    // SAFETY: the loader publishes the displaced entry before enabling the
    // detour. The caller is the title's slot ensure caller on this build.
    unsafe {
        let original = std::mem::transmute::<usize, SlotEnsureFn>(
            SLOT_ENSURE_ORIGINAL.load(Ordering::Acquire),
        );
        hook.ensure(original, this, size, slot)
    }
}

/// Serialize slot changes and reject the -1 link in the free-node test (#344).
/// Ported from larpcity/larp#709 by deebsy, based on lobomfz/VIctory-xmem#466
/// by vMohammad24 (GPL-3.0-or-later). VODKA ports by Kal0s-design and rinsrevenge.
///
/// # Safety
/// `base` must map the image identified by `blake3_hex` for the lifetime
/// of the title. Install before any thread can execute the patched code.
pub unsafe fn range_allocator(blake3_hex: &str, base: usize) {
    let Some(r) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.range_allocator) else {
        tracing::debug!("hook: range allocator unavailable for this build");
        return;
    };
    // SAFETY: as this function's contract.
    unsafe { range_allocator_slot_lock(&r, base) };
    // The node check stands on its own (larp-more-better v0.6.3
    // `LARP_RANGE_PATCH`): it goes in even where the slot lock did not.
    // SAFETY: as this function's contract.
    unsafe { range_allocator_node_check(&r, base) };
}

/// `LARP_RANGE_PATCH` (default on; `0`/`off`/`false`/`no` leaves the title's `je`).
fn range_patch_requested(raw: Option<&str>) -> bool {
    !raw.map(str::trim).is_some_and(|v| ["0", "off", "false", "no"].iter().any(|o| v.eq_ignore_ascii_case(o)))
}

/// The title's initializer of the allocator's list heads (`0x5BA929B`):
/// `mov ecx, [capacity]; lea edx, [rcx-2]; dec ecx; mov [head_a], dx;
/// mov [head_b], cx`. The `jbe` below is right only while the heads are the
/// two highest indices, which this code makes them.
const RANGE_INIT_HEADS: usize = 0x5BA_929B;
const RANGE_INIT_HEADS_CODE: [u8; 25] = [
    0x8B, 0x0D, 0x7B, 0x5D, 0x4E, 0x03, 0x8D, 0x51, 0xFE, 0xFF, 0xC9, 0x66, 0x89, 0x15, 0x83, 0x5D, 0x4E, 0x03, 0x66,
    0x89, 0x0D, 0x7E, 0x5D, 0x4E, 0x03,
];

/// One-byte hardening of the free-node test (`je` `0x74` -> `jbe` `0x76` at
/// `title+0xAD_52E2`): an index at or past the lower list head (a stale -1
/// link, `0xFFFF`) is rejected instead of being taken for a free node and
/// scaled into the heap (#344). Byte-verified against the test and the
/// heads' initializer before writing.
///
/// # Safety
/// As [`range_allocator`].
unsafe fn range_allocator_node_check(r: &larp_game::hooks::RangeAllocator, base: usize) {
    let p = r.is_free_node_head;
    if !range_patch_requested(std::env::var("LARP_RANGE_PATCH").ok().as_deref()) {
        tracing::info!("hook: range allocator free-node guard off (LARP_RANGE_PATCH=0)");
        return;
    }
    // SAFETY: mapped code for this exact hash, before the title runs.
    let (check_ok, init_ok) = unsafe {
        (
            std::slice::from_raw_parts((base + p.rva) as *const u8, p.old.len()) == p.old,
            std::slice::from_raw_parts((base + RANGE_INIT_HEADS) as *const u8, RANGE_INIT_HEADS_CODE.len())
                == RANGE_INIT_HEADS_CODE,
        )
    };
    if !check_ok || !init_ok {
        tracing::warn!(check_ok, init_ok, "hook: range allocator free-node guard skipped (code mismatch)");
        return;
    }
    // SAFETY: same mapped image, same-length compare and conditional branch.
    match unsafe { larp_loader::patch(base + p.rva, p.old, p.new) } {
        Ok(()) => tracing::info!(
            "hook: range allocator free-node test at title+{:#x} `je` -> `jbe` (rejects out-of-bounds/0xFFFF links)",
            p.rva + p.old.len() - 2
        ),
        Err(error) => tracing::warn!(%error, "hook: range allocator free-node guard not placed"),
    }
}

/// Serializes slot changes under the allocator's own recursive lock.
///
/// # Safety
/// As [`range_allocator`].
unsafe fn range_allocator_slot_lock(r: &larp_game::hooks::RangeAllocator, base: usize) {
    let f = r.slot_ensure;
    // Check the site and the native lock functions before enabling it. The
    // loader also compares the displaced bytes at the write.
    for (rva, expected) in [
        (f.rva, f.entry),
        (r.lock.rva, r.lock.entry),
        (r.unlock.rva, r.unlock.entry),
    ] {
        // SAFETY: mapped code for this exact hash, before the title runs.
        let actual =
            unsafe { std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) };
        if actual != expected {
            tracing::warn!("hook: range allocator code mismatch at title+{rva:#x}, skipping the slot lock");
            return;
        }
    }
    // SAFETY: verified entry points for the title's recursive lock operations.
    let (lock, unlock) = unsafe {
        (
            std::mem::transmute::<usize, RangeLockFn>(base + r.lock.rva),
            std::mem::transmute::<usize, RangeLockFn>(base + r.unlock.rva),
        )
    };
    let hook = RangeAllocatorHook {
        object: base + r.lock_object,
        lock,
        unlock,
        capacity: base + r.capacity,
        watermark: base + r.watermark,
        head_a: base + r.head_a,
        head_b: base + r.head_b,
        logged: AtomicBool::new(false),
    };
    if RANGE_ALLOCATOR.set(hook).is_err() {
        tracing::warn!("hook: range allocator already initialized");
        return;
    }
    // SAFETY: whole instructions with no relative operands or branch targets.
    // No title thread runs until after the detour and patch are installed.
    if let Err(error) = unsafe {
        larp_loader::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            slot_ensure_locked as *const () as usize,
            &SLOT_ENSURE_ORIGINAL,
        )
    } {
        tracing::warn!(%error, "hook: range allocator slot detour failed");
        return;
    }
    tracing::info!("hook: range allocator slot lock installed");
}

/// The title's functions as they were, for the detours below, and where
/// its globals for the pager's windows are.
static RELEASE: AtomicUsize = AtomicUsize::new(0);
static RELEASE_MAP: AtomicUsize = AtomicUsize::new(0);
static VERTEX_FILLS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];
static WINDOW_GLOBALS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];

/// The pager's windows as the title's globals hold them now.
fn pager_windows() -> larp_hle::streamed::Windows {
    // SAFETY: the title's globals, eight bytes each, in its mapped image
    // (their addresses were stored before any detour could run).
    let read = |i: usize| unsafe { (WINDOW_GLOBALS[i].load(Ordering::Relaxed) as *const usize).read_volatile() };
    larp_hle::streamed::Windows { cpu: read(0), size: read(1), gpu: read(2) }
}

/// Invokes `f(destination, size)` for each physical chunk of a resource map
/// without allocating: counts of virtual and physical chunks at +0 and +1,
/// chunks of 24 bytes `{source, destination, size}` from +16, the physical
/// ones after the virtual ones.
///
/// # Safety
/// `map` is a resource map the title passed to one of its functions, alive
/// for the call.
unsafe fn for_each_physical_chunk(map: *const u8, mut f: impl FnMut(usize, usize)) {
    // SAFETY: by the contract, the header and the chunks it counts.
    unsafe {
        let (virtuals, physicals) = (usize::from(map.read()), usize::from(map.add(1).read()));
        for i in virtuals..virtuals + physicals {
            let chunk = map.add(16 + 24 * i).cast::<u64>();
            f(chunk.add(1).read_unaligned() as usize, chunk.add(2).read_unaligned() as usize);
        }
    }
}

/// Stack capacity for `chunks_placed`; avoids heap allocation on the common
/// streaming pager placement path during fast driving.
const STACK_PHYSICAL_CHUNKS: usize = 32;

/// In place of `xmem_pager_writeback_ranges_if_unaliased_q(map)`, with the
/// layer's allocator in the pager's place (`larp_gpu::pager`): the map's
/// physical chunks are final. The title's function does nothing else on a
/// console with a GPU, and with the pager's windows one it writes the
/// chunks' cache lines back, which is the console's concern and not the
/// host's. It has no result (what it leaves in the register is the window's
/// address or its loop's counter).
extern "system" fn chunks_placed(map: *const u8) {
    // SAFETY: the map the title passed, alive for this call.
    let count = unsafe { usize::from(map.add(1).read()) };
    if count == 0 {
        larp_hle::streamed::placed(pager_windows(), &[]);
        return;
    }
    if count <= STACK_PHYSICAL_CHUNKS {
        let mut chunks = [(0usize, 0usize); STACK_PHYSICAL_CHUNKS];
        let mut len = 0;
        // SAFETY: as above; `len` stays within `count <= STACK_PHYSICAL_CHUNKS`.
        unsafe {
            for_each_physical_chunk(map, |dest, size| {
                chunks[len] = (dest, size);
                len += 1;
            });
        }
        larp_hle::streamed::placed(pager_windows(), &chunks[..len]);
    } else {
        let mut chunks = Vec::with_capacity(count);
        // SAFETY: as above.
        unsafe {
            for_each_physical_chunk(map, |dest, size| chunks.push((dest, size)));
        }
        larp_hle::streamed::placed(pager_windows(), &chunks);
    }
}

/// In place of `xmem_stream_free_single_chunk_q(address, size,
/// is_physical)`: a physical chunk stops being final, then the function
/// gives it back (from then on it can be handed out again).
extern "system" fn chunk_released(address: u64, size: u64, is_physical: u64) -> u64 {
    // SAFETY: as above, three arguments.
    let original: extern "system" fn(u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(RELEASE.load(Ordering::Acquire)) };
    // A byte, in the low byte of its register.
    if is_physical & 0xff != 0 {
        larp_hle::streamed::released(
            pager_windows(),
            address as usize,
            size as usize,
            larp_hle::streamed::Release::Chunk,
        );
    }
    original(address, size, is_physical)
}

/// In place of `xmem_resource_map_release_q(manager, map)`: the map's
/// physical chunks that go back other than through
/// `xmem_stream_free_single_chunk_q` (under 0x801 bytes, to the tiny slab;
/// all of a map with a page count at +2) stop being final, then the
/// function releases the map.
extern "system" fn map_released(manager: usize, map: *const u8) -> u64 {
    // SAFETY: as above, two arguments.
    let original: extern "system" fn(usize, *const u8) -> u64 =
        unsafe { std::mem::transmute(RELEASE_MAP.load(Ordering::Acquire)) };
    // SAFETY: the map the title passed, alive for this call.
    let whole = unsafe { map.add(2).cast::<u16>().read_unaligned() != 0 };
    let windows = pager_windows();
    // SAFETY: as above.
    unsafe {
        for_each_physical_chunk(map, |address, size| {
            if address != 0 && (whole || size < 0x801) {
                larp_hle::streamed::released(windows, address, size, larp_hle::streamed::Release::InMap);
            }
        });
    }
    original(manager, map)
}

/// In place of one of the three functions that write the vertices of a
/// vertex-buffer editor copy (`fn(owner, ...)`): the function itself, then
/// the bytes of the vertex buffer of the copy the owner now shows are final
/// (`larp_gpu::streamed::filled`). The buffer has no resource of the API
/// (bind 9: `gbuf_wants_d3d_resource` is false), so its range is read from
/// the title's buffer object.
fn vertex_copy_filled<const N: usize>(owner: u64, b: u64, c: u64, d: u64) -> u64 {
    // SAFETY: the function as it was; it takes at most four integer
    // arguments and its `rax` is passed back as it comes.
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(VERTEX_FILLS[N].load(Ordering::Acquire)) };
    let result = original(owner, b, c, d);
    // SAFETY: the owner the title passed, alive for this call: its current
    // copy at +32 (null if none was made), the copy's vertex buffer object
    // at +32 (null if its creation failed), which the copy keeps alive.
    let (memory, len) = unsafe {
        let copy = (owner as *const u8).add(32).cast::<usize>().read_unaligned();
        let buffer = if copy == 0 { 0 } else { (copy as *const u8).add(32).cast::<usize>().read_unaligned() };
        if buffer == 0 {
            (0, 0)
        } else {
            let buffer = resource_at(buffer as *const u8);
            (buffer.memory, buffer.len)
        }
    };
    larp_hle::streamed::filled(pager_windows(), memory, len);
    result
}

extern "system" fn vertex_copy_filled_0(owner: u64, b: u64, c: u64, d: u64) -> u64 {
    vertex_copy_filled::<0>(owner, b, c, d)
}

extern "system" fn vertex_copy_filled_1(owner: u64, b: u64, c: u64, d: u64) -> u64 {
    vertex_copy_filled::<1>(owner, b, c, d)
}

extern "system" fn vertex_copy_filled_2(owner: u64, b: u64, c: u64, d: u64) -> u64 {
    vertex_copy_filled::<2>(owner, b, c, d)
}

/// Detours the streaming pager's placement and releases of chunks in the
/// image at `base`, if it is a build we have them for: what they say makes
/// physical chunks final for the host copies (`larp_gpu::streamed`).
/// Call before the title runs.
pub fn streamed_final(blake3_hex: &str, base: usize) {
    let Some(chunks) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.streamed) else {
        tracing::warn!("hook: none for this build (streamed chunks): no streamed chunk is final");
        return;
    };
    for (slot, rva) in WINDOW_GLOBALS.iter().zip([chunks.window_a, chunks.window_size, chunks.window_b]) {
        slot.store(base + rva, Ordering::Relaxed);
    }
    // The vertex copies' fills: without them a vertex copy's piece keeps
    // the bytes it had when it was made (`larp_gpu::pieces::filled`).
    let fills = [
        ("gbuf_vertex_copy_fill_q", vertex_copy_filled_0 as *const () as usize),
        ("gbuf_vertex_copy_fill_from_editor_q", vertex_copy_filled_1 as *const () as usize),
        ("gbuf_vertex_copy_fill_b_q", vertex_copy_filled_2 as *const () as usize),
    ];
    for (((name, hook), f), original) in fills.into_iter().zip(&chunks.vertex_copy_fills).zip(&VERTEX_FILLS) {
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, and no title code runs yet.
        match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (streamed chunks)", f.rva),
            Err(e) => tracing::warn!(
                "hook: {name} at title+{:#x} not placed: {e}; vertex copies it fills keep the bytes \
                 they were made with (streamed chunks)",
                f.rva
            ),
        }
    }
    // The releases first: a placement detoured without them would leave
    // ranges final after their release.
    let detours = [
        ("xmem_stream_free_single_chunk_q", &chunks.release, chunk_released as *const () as usize, &RELEASE),
        ("xmem_resource_map_release_q", &chunks.release_map, map_released as *const () as usize, &RELEASE_MAP),
    ];
    for (name, f, hook, original) in detours {
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, and no title code runs yet.
        match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (streamed chunks)", f.rva),
            Err(e) => {
                tracing::warn!(
                    "hook: {name} at title+{:#x} not placed: {e}; no streamed chunk is final \
                     (streamed chunks)",
                    f.rva
                );
                return;
            }
        }
    }
    let f = &chunks.place;
    // SAFETY: as above; the function is replaced for good (its entry is
    // compared first).
    match unsafe { larp_loader::replace(base + f.rva, f.entry, chunks_placed as *const () as usize) } {
        Ok(()) => tracing::debug!(
            "hook: xmem_pager_writeback_ranges_if_unaliased_q at title+{:#x} replaced (streamed chunks)",
            f.rva
        ),
        Err(e) => {
            tracing::warn!(
                "hook: xmem_pager_writeback_ranges_if_unaliased_q at title+{:#x} not replaced: {e}; no \
                 streamed chunk is final (streamed chunks)",
                f.rva
            );
            return;
        }
    }
}

/// Where the title keeps what the replacements of its pager read: the
/// windows' bases and size, the prereserved window and its size (offsets
/// resolved to addresses), and the functions the readback's destination
/// calls.
static PAGER_GLOBALS: std::sync::OnceLock<PagerGlobals> = std::sync::OnceLock::new();

struct PagerGlobals {
    window_a: usize,
    window_size: usize,
    window_b: usize,
    prereserved: usize,
    prereserved_size: usize,
    readback: larp_game::hooks::ReadbackCalls,
    base: usize,
}

fn pager_globals() -> &'static PagerGlobals {
    PAGER_GLOBALS.get().expect("set before the replacements are placed")
}

/// In place of `xmem_pager_init(window_size, pool_size)`: the arena of the
/// layer's allocator, of the window's size (the prereserved window's, which
/// overrides the argument as in the title's code), in the title's window's
/// address range (XMem flags 0x21: from 4 GiB to 2^40), published as both
/// windows; no pool, no pool view, no queue. Beside it, by the same call,
/// the range of the pieces' addresses (`larp_gpu::pieces`), of the
/// same size: reserved, never backed. 0 if the windows are set already, or
/// the arena cannot be reserved (said).
extern "system" fn pager_init(window_size: u64, _pool_size: u64) -> u64 {
    let g = pager_globals();
    // SAFETY: the title's globals, eight bytes each, in its mapped image.
    let read = |at: usize| unsafe { (at as *const u64).read_volatile() };
    if read(g.window_a) != 0 {
        return 0;
    }
    let (pre, pre_size) = (read(g.prereserved), read(g.prereserved_size));
    let size = if pre != 0 && pre_size != 0 { pre_size } else { window_size } as usize;
    const MEM_RESERVE: u32 = 0x2000;
    const PAGE_READWRITE: u32 = 4;
    let arena =
        larp_hle::modules::xmem::XMemVirtualAlloc(std::ptr::null_mut(), size, MEM_RESERVE, 0x21, PAGE_READWRITE);
    if arena.is_null() {
        larp_hle::pager::not_reserved(size);
        return 0;
    }
    larp_hle::pager::open(arena as usize, size);
    let pieces =
        larp_hle::modules::xmem::XMemVirtualAlloc(std::ptr::null_mut(), size, MEM_RESERVE, 0x21, PAGE_READWRITE);
    if pieces.is_null() {
        larp_hle::pieces::not_reserved(size);
    } else {
        larp_hle::pieces::open(pieces as usize, size);
    }
    // SAFETY: the title's globals, as above; no title thread reads them
    // before the init returns.
    unsafe {
        (g.window_size as *mut u64).write_volatile(size as u64);
        (g.window_b as *mut u64).write_volatile(arena as u64);
        (g.window_a as *mut u64).write_volatile(arena as u64);
    }
    1
}

/// In place of `xmem_pager_alloc_resource_map(cmds, map)`.
extern "system" fn pager_alloc_map(_cmds: usize, map: *mut u8) -> u64 {
    // SAFETY: the title's resource map, alive for the call.
    u64::from(unsafe { larp_hle::pager::alloc_map(map) })
}

/// In place of `xmem_pager_free_resource_map(cmds, map)`.
extern "system" fn pager_free_map(_cmds: usize, map: *mut u8) {
    // SAFETY: as above.
    unsafe { larp_hle::pager::free_map(map) }
}

/// In place of `xmem_pager_span_encode(address, size)`: no span of pool
/// pages, so every read names its destination by address.
extern "system" fn pager_span_encode(_address: u64, _size: u64) -> u64 {
    0
}

/// In place of `xmem_readback_item_alloc_dest_q(item)` (0x1409799E0, read
/// in its disassembly): it sizes the item and says where the CPU reads the
/// texture, as the title's does with three differences. The copy into a
/// block of the general heap is made whenever `tex_readback_copy_wanted_q`
/// says so (the title's test that window A is not window B is gone: the
/// card's memory is apart from the processor's here, always); the
/// texture's address is taken as it is (the title moves one in window B
/// into window A; the allocator's arena is both windows); and an item over
/// a texture the card writes reads a block of the layer's (below).
///
/// The item (`rage_tex_readback_item`): +8 its descriptor (width +8, height
/// +0xA, depth +0xC, dimension +0xE, format +0xF), +0x18 the CPU's source,
/// +0x24 the size, +0x30 the texture, +0x38 the getter, +0x40 the mip
/// (eight bytes copied), +0x48 the kind, +0x50 the copy's destination,
/// +0x58 the row pitch. The texture (`rage_gpu_resource`): +8 the count,
/// +0xC the stride (low 12 bits), +0xE the bind flags, +0x10 the memory
/// flags, +0x18 the memory, +0x20 the resource, +0x30 the attribute list,
/// +0x38 its descriptor, whose byte +0xC (+0x44) holds the flags.
extern "system" fn readback_dest(item: *mut u8) -> u64 {
    let g = pager_globals();
    let calls = &g.readback;
    let at = |rva: usize| g.base + rva;
    // SAFETY: the title's functions at their offsets in this build, with
    // the signatures read in their disassembly.
    let (substitute, blocks, bits, getter, set_getter, copy_wanted, new16, plain_size) = unsafe {
        (
            std::mem::transmute::<usize, extern "system" fn(u32) -> u32>(at(calls.substitute)),
            std::mem::transmute::<usize, extern "system" fn(u32, u32, u32) -> u32>(at(calls.blocks)),
            std::mem::transmute::<usize, extern "system" fn(u32) -> u32>(at(calls.bits)),
            std::mem::transmute::<usize, extern "system" fn(*mut u8) -> usize>(at(calls.getter)),
            std::mem::transmute::<usize, extern "system" fn(*mut u8, usize)>(at(calls.set_getter)),
            std::mem::transmute::<usize, extern "system" fn(usize, u8) -> u64>(at(calls.copy_wanted)),
            std::mem::transmute::<usize, extern "system" fn(u64) -> u64>(at(calls.new16)),
            std::mem::transmute::<usize, extern "system" fn(*mut u8) -> u32>(at(calls.plain_size)),
        )
    };
    // SAFETY: the item the title passed and its texture, alive for the call,
    // at the offsets above.
    unsafe {
        let mut format = u32::from(item.add(0xF).read());
        if (format <= 0x37 && (0x0080_0100_0010_0000u64 >> format) & 1 != 0) || format == 0x76 {
            format = substitute(format);
            item.add(0xF).write(format as u8);
        }
        let texture = item.add(0x30).cast::<*mut u8>().read_unaligned();
        // Block-compressed formats (BC1 to BC5, BC6H and BC7, and 121 to 124):
        // a row of blocks is four rows of pixels.
        let bc = (format.wrapping_sub(0x46) as u8) < 0xF
            || (format.wrapping_sub(0x5E) as u8) < 6
            || (format.wrapping_sub(0x79) as u8) < 4;
        let shift = u32::from(bc) * 2;
        let width = blocks(u32::from(item.add(8).cast::<u16>().read_unaligned()), format, 0);
        let height = blocks(u32::from(item.add(0xA).cast::<u16>().read_unaligned()), format, 0);
        // Bits times width, in bytes (per row of blocks for a compressed
        // format), on 256 bytes, at least 256.
        let row = (bits(format).wrapping_mul(width) >> ((shift ^ 3) & 31)).wrapping_add(0xFF) & 0xFFFF_FF00;
        let pitch = if row >= 0x101 { row } else { 0x100 };
        item.add(0x58).cast::<u32>().write_unaligned(pitch);
        let depth =
            if item.add(0xE).read() == 3 { u32::from(item.add(0xC).cast::<u16>().read_unaligned()) } else { 1 };
        item.add(0x24).cast::<u32>().write_unaligned(depth.wrapping_mul(height).wrapping_mul(pitch >> shift));
        item.add(0x50).cast::<u64>().write_unaligned(0);
        // A texture the card writes: the console's reader read its memory
        // in place, through a layout of the texture's. Here the item reads
        // a block of the layer's holding the item's level, rows in order at
        // the item's pitch (`crate::copyback::item_block`), through the
        // layout of the item's description (its level the first) in the
        // plain layout: swizzle mode (byte 8) 0 and flags byte 0xC without
        // 0x10, which would force a tiled mode (`tex_desc_to_d3d_desc`).
        let resource = texture.add(0x20).cast::<usize>().read_unaligned();
        if crate::copyback::card_written(resource) {
            let mut block = [0u64; 4];
            let b = block.as_mut_ptr().cast::<u8>();
            std::ptr::copy_nonoverlapping(item.add(8).cast_const(), b, 14);
            b.add(8).write(0);
            b.add(0xC).write(b.add(0xC).read() & !0x10);
            b.add(0xE).write(texture.add(0x10).read() & 3);
            b.add(0x18).cast::<u32>().write_unaligned(u32::from(texture.add(0xE).cast::<u16>().read_unaligned()));
            b.add(0x1C).write(item.add(0x48).read());
            let layout = getter(b);
            set_getter(item, layout);
            return crate::copyback::item_block(item as usize, resource, layout);
        }
        // Release builds count nothing: say the first few items read from
        // the title's own memory, so a support bundle shows a reader (phone
        // photo, image export) that took that path.
        {
            static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            if SAID.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 8 {
                tracing::info!(
                    width = item.add(8).cast::<u16>().read_unaligned(),
                    height = item.add(0xA).cast::<u16>().read_unaligned(),
                    format,
                    resource = resource != 0,
                    "copies back: a readback item read from the title's memory (texture not seen as written by the card)"
                );
            }
        }
        // The getter's block: the texture's descriptor (its first 14
        // bytes), the memory flags' low two bits, the item's mip (eight
        // bytes), the bind flags, the kind. The title leaves byte 15 and
        // the last three as its stack held them; here they are 0.
        let mut block = [0u64; 4];
        let b = block.as_mut_ptr().cast::<u8>();
        b.cast::<u64>().write_unaligned(texture.add(0x38).cast::<u64>().read_unaligned());
        b.add(6).cast::<u64>().write_unaligned(texture.add(0x3E).cast::<u64>().read_unaligned());
        b.add(0xE).write(texture.add(0x10).read() & 3);
        b.add(0x10).cast::<u64>().write_unaligned(item.add(0x40).cast::<u64>().read_unaligned());
        b.add(0x18).cast::<u32>().write_unaligned(u32::from(texture.add(0xE).cast::<u16>().read_unaligned()));
        b.add(0x1C).write(item.add(0x48).read());
        set_getter(item, getter(b));
        let mut memory = texture.add(0x18).cast::<u64>().read_unaligned();
        if memory == 0 {
            // The resource's GPU address (its vtable's +88).
            let resource = texture.add(0x20).cast::<*mut usize>().read_unaligned();
            let vtable = resource.read() as *const usize;
            let gpu_address: extern "system" fn(*mut usize) -> u64 = std::mem::transmute(vtable.add(11).read());
            memory = gpu_address(resource);
        }
        let bytes = u32::from(texture.add(0xC).cast::<u16>().read_unaligned() & 0xFFF)
            .wrapping_mul(texture.add(8).cast::<u32>().read_unaligned());
        if copy_wanted(texture.add(0x30).cast::<usize>().read_unaligned(), texture.add(0x44).read()) != 0 {
            memory = new16(u64::from(bytes));
            item.add(0x50).cast::<u64>().write_unaligned(memory);
        }
        item.add(0x18).cast::<u64>().write_unaligned(memory);
        let size = if bytes != 0 { bytes } else { plain_size(item.add(8)) };
        item.add(0x24).cast::<u32>().write_unaligned(size);
        u64::from(size)
    }
}

/// Replaces the streaming pager's entry points in the image at `base` with
/// the layer's allocator (`larp_gpu::pager`). All or none: every entry
/// is compared before the first is written. The layer serves streamed
/// memory only through the allocator, so a build with no table, or an
/// image whose entries are not the code the table names, is an error that
/// stops the run. Call before the title runs, and before
/// [`streamed_final`], which follows it.
/// `budget`: the category-scaling target the launch asked for, in bytes
/// (`larp_gpu::pager`). The native total pool is preserved for required loads.
pub fn stream_pager(blake3_hex: &str, base: usize, budget: Option<u64>) -> Result<(), String> {
    let Some(p) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.stream_pager) else {
        return Err("no table of the streaming pager's entry points for this build (stream pager): the layer serves \
                    streamed memory only through its allocator in the pager's place"
            .into());
    };
    let replacements = [
        ("xmem_pager_init", p.init, pager_init as *const () as usize),
        ("xmem_pager_alloc_resource_map", p.alloc_map, pager_alloc_map as *const () as usize),
        ("xmem_pager_free_resource_map", p.free_map, pager_free_map as *const () as usize),
        ("xmem_pager_span_encode", p.span_encode, pager_span_encode as *const () as usize),
        ("xmem_readback_item_alloc_dest_q", p.readback_dest, readback_dest as *const () as usize),
    ];
    // SAFETY: the image is mapped at `base`; each entry's bytes are read.
    let differs = replacements
        .iter()
        .find(|(_, f, _)| unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) } != f.entry);
    if let Some((name, f, _)) = differs {
        return Err(format!(
            "{name} at title+{:#x} is not the code the table names (stream pager): the layer serves streamed memory \
             only through its allocator in the pager's place",
            f.rva
        ));
    }
    let _ = PAGER_GLOBALS.set(PagerGlobals {
        window_a: base + p.window_a,
        window_size: base + p.window_size,
        window_b: base + p.window_b,
        prereserved: base + p.prereserved,
        prereserved_size: base + p.prereserved_size,
        readback: p.readback_calls,
        base,
    });
    larp_hle::pager::install(
        larp_hle::pager::Title {
            lock: base + p.lock,
            lock_fn: base + p.lock_fn,
            unlock_fn: base + p.unlock_fn,
            used: base + p.used,
            budget: base + p.budget,
            starved: base + p.starved,
            peak: base + p.peak,
            categories: base + p.categories,
        },
        larp_hle::modules::dstorage::destination_in_flight,
        budget,
    );
    for (name, f, hook) in replacements {
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, its entries compared above, and no title code runs yet.
        match unsafe { larp_loader::replace(base + f.rva, f.entry, hook) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} replaced (stream pager)", f.rva),
            // With some replaced and not all, hand-outs and releases would
            // go to two allocators.
            Err(e) => panic!("{name} at title+{:#x} not replaced after its entry was compared: {e}; the pager would be \
                              half replaced", f.rva),
        }
    }
    mip_job_clamp(&p, base);
    Ok(())
}

/// `0x20CF700(free_bytes)` as it was.
static MIP_JOB_ALLOC_ORIG: AtomicUsize = AtomicUsize::new(0);

/// Whether the `0x20CF700` `0x7FFF` free-page clamp is in place: the stream
/// pool must not be unlocked above 2 GiB free (`LARP_STREAM_POOL_12G`)
/// without it. Published to `larp_core::phase` too, where `larp_gpu::pager`
/// reads it.
#[allow(dead_code)]
pub fn mip_clamp_installed() -> bool {
    larp_core::phase::mip_clamp_installed()
}

/// `LARP_STREAM_POOL_12G` (default on): whether the clamp goes in.
fn stream_pool_12g_requested(raw: Option<&str>) -> bool {
    !raw.map(str::trim).is_some_and(|v| ["0", "off", "false", "no"].iter().any(|o| v.eq_ignore_ascii_case(o)))
}

/// In place of `0x20CF700(free_bytes)`: the function, with `free_bytes`
/// clamped to `0x7FFF` whole 64 KiB pages once the pager has unlocked the
/// stream pool (`larp_core::phase::stream_pool_unlock_applied`), so the
/// `shl eax, 0x10; movsxd rcx, eax` at `0x43C513D` can never go negative.
/// Until then the title's argument passes untouched; the other three
/// registers always do.
extern "system" fn mip_job_alloc_clamped(free_bytes: u64, rdx: u64, r8: u64, r9: u64) -> usize {
    let arg0 = if larp_core::phase::stream_pool_unlock_applied() {
        larp_core::phase::clamp_mip_job_free_bytes(free_bytes as i64)
    } else {
        free_bytes
    };
    // SAFETY: the trampoline `larp_loader::detour` stored before the title ran.
    let original: extern "system" fn(u64, u64, u64, u64) -> usize =
        unsafe { std::mem::transmute(MIP_JOB_ALLOC_ORIG.load(Ordering::Acquire)) };
    original(arg0, rdx, r8, r9)
}

/// Places the `0x20CF700` clamp (larp-more-better v0.6.3) after the pager's
/// replacements: entry bytes compared first, and the result published either
/// way, so the pager refuses its unlock when the clamp is missing.
fn set_mip_clamp(installed: bool) {
    larp_core::phase::set_mip_clamp_installed(installed);
    larp_gpu::pager::set_mip_clamp_installed(installed);
}

fn mip_job_clamp(p: &larp_game::hooks::StreamPager, base: usize) {
    if !stream_pool_12g_requested(std::env::var("LARP_STREAM_POOL_12G").ok().as_deref()) {
        set_mip_clamp(false);
        return;
    }
    let f = p.mip_job_alloc;
    // SAFETY: the image is mapped at `base`; the entry's bytes are read.
    let matches = unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) } == f.entry;
    if !matches {
        tracing::warn!(
            "hook: mip_job_alloc at title+{:#x} is not the code the table names; no 0x7FFF free-page clamp, the \
             stream pool keeps the title's budget (LARP_STREAM_POOL_12G)",
            f.rva
        );
        set_mip_clamp(false);
        return;
    }
    // SAFETY: exact image hash and entry bytes compared above; no title code runs yet.
    match unsafe {
        larp_loader::detour(base + f.rva, f.entry, f.rip_relative, mip_job_alloc_clamped as *const () as usize, &MIP_JOB_ALLOC_ORIG)
    } {
        Ok(()) => {
            set_mip_clamp(true);
            tracing::info!("hook: mip_job_alloc at title+{:#x} detoured with the 0x7FFF free-page clamp (LARP_STREAM_POOL_12G)", f.rva);
        }
        Err(e) => {
            set_mip_clamp(false);
            tracing::warn!("hook: mip_job_alloc at title+{:#x} not detoured ({e}); the stream pool keeps the title's budget", f.rva);
        }
    }
}

/// The title's function that calls a render phase, as it was; the offset
/// of the phase's number in its record; and for each number the names of
/// its zone on the card's rows and of its zone on the recording thread.
static PHASE_INVOKE: AtomicUsize = AtomicUsize::new(0);
static PHASE_ID: AtomicUsize = AtomicUsize::new(0);
static PHASE_NAMES: std::sync::OnceLock<Vec<(&'static str, &'static str)>> = std::sync::OnceLock::new();

/// Both serial and parallel recording go through here. Raise priority only
/// for the call itself when requested, leaving deferred replay workers alone.
extern "system" fn phase_invoke(phase: usize) -> u64 {
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize) -> u64 = unsafe { std::mem::transmute(PHASE_INVOKE.load(Ordering::Acquire)) };
    let record = || larp_hle::modules::placement::with_recording_priority(|| original(phase));
    if !larp_hle::cardzones::phases_named() {
        return record();
    }
    // SAFETY: the title's record of the phase, which it is about to read.
    let id = unsafe { ((phase + PHASE_ID.load(Ordering::Relaxed)) as *const u32).read_unaligned() };
    let names = PHASE_NAMES.get().and_then(|names| names.get(id as usize)).copied();
    let _zone = larp_tracy::Zone::named(names.map_or("title records a phase", |n| n.1));
    let before = larp_hle::cardzones::title_records(names.map(|n| n.0));
    let result = record();
    larp_hle::cardzones::title_records(before);
    result
}

/// Install the phase hook for profiling, for the card's time by phase
/// (`LARP_CARD_TIMES`) or for opt-in recording priority.
/// Call before the title runs.
pub fn render_phases(blake3_hex: &str, base: usize) {
    let priority = larp_hle::modules::placement::recording_priority_enabled();
    let named = larp_hle::cardzones::phases_named();
    if !named && !priority {
        return;
    }
    let Some(phases) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.render_phases) else {
        tracing::warn!(priority, "hook: no render phase hook for this build");
        return;
    };
    if named {
        name_phases(phases);
    }
    let f = phases.invoke;
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`, and no title code runs yet.
    match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, phase_invoke as *const () as usize, &PHASE_INVOKE) } {
        Ok(()) => tracing::info!(priority, "hook: frame_render_phase_invoke at title+{:#x} (render phases)", f.rva),
        Err(e) => tracing::warn!(priority, "hook: frame_render_phase_invoke at title+{:#x} not placed: {e}", f.rva),
    }
}

/// Group profiler zones by the title's render phase.
fn name_phases(phases: larp_game::hooks::RenderPhases) {
    PHASE_ID.store(phases.id, Ordering::Relaxed);
    let _ = PHASE_NAMES.set(
        (0..256u32)
            .map(|id| -> (&'static str, &'static str) {
                let text = match phases.names.iter().find(|(n, _)| *n == id) {
                    Some((_, name)) => format!("phase {id}: {name}"),
                    None => format!("phase {id}"),
                };
                let recorded = format!("title records {text}");
                (Box::leak(text.into_boxed_str()), Box::leak(recorded.into_boxed_str()))
            })
            .collect(),
    );
}

/// `frame_render_phases_create` as it was.
static PHASES_CREATE: AtomicUsize = AtomicUsize::new(0);

/// In place of `frame_render_phases_create()`: the function, which ends
/// with the title's own wait for all its pipeline jobs, then the layer's
/// wait for the host pipelines of what it created
/// (`larp_gpu::pipeline`, `make::wait_until_all_made`).
extern "system" fn phases_created() -> u64 {
    // SAFETY: the function as it was; it takes no argument.
    let original: extern "system" fn() -> u64 = unsafe { std::mem::transmute(PHASES_CREATE.load(Ordering::Acquire)) };
    larp_gpu::pipeline::with_render_phase_preloads(|| {
        let result = original();
        larp_hle::modules::d3d12x::wait_until_all_made();
        result
    })
}

/// Detours the routine that builds the title's render phases in the image
/// at `base`, if it is a build we have it for: the title then waits there
/// for the host pipelines too, and its world does not start before they
/// are made. Call before the title runs.
pub fn render_phases_create(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "a first run's world starts while its pipelines are still being made";
    let Some(f) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.render_phases_create) else {
        tracing::warn!("hook: none for this build (frame_render_phases_create): {WITHOUT}");
        return;
    };
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`, and no title code runs yet.
    match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, phases_created as *const () as usize, &PHASES_CREATE) } {
        Ok(()) => {
            // Only a successfully installed loading barrier can replace the menu input hold.
            larp_gpu::pipeline::render_phase_wait_installed();
            tracing::info!("pipelines: menu input enabled during startup, waiting at render phases");
        }
        Err(e) => tracing::warn!("hook: frame_render_phases_create at title+{:#x} not placed: {e}; {WITHOUT}", f.rva),
    }
}

/// A long present interval can precede command recording entirely. Time
/// these CPU hooks separately from GPU prep and PSO waits. The guest frame
/// is sampled on entry, not inferred from the next host present.
#[cfg(feature = "diagnostics")]
struct GuestTiming {
    frame: u64,
    entered: std::time::Instant,
}

#[cfg(feature = "diagnostics")]
impl GuestTiming {
    fn begin() -> Self {
        Self { frame: larp_gpu::frame::current(), entered: std::time::Instant::now() }
    }

    fn finish(self, hook: &'static str, calling: std::time::Instant, returned: std::time::Instant) {
        static LIMIT: std::sync::OnceLock<std::time::Duration> = std::sync::OnceLock::new();
        let elapsed = self.entered.elapsed();
        let limit = *LIMIT.get_or_init(|| {
            let ms = std::env::var("LARP_HITCH_MS").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(65);
            std::time::Duration::from_millis(ms)
        });
        if !limit.is_zero() && elapsed >= limit {
            tracing::warn!(
                frame = self.frame,
                hook,
                total_us = elapsed.as_micros() as u64,
                before_us = (calling - self.entered).as_micros() as u64,
                title_us = (returned - calling).as_micros() as u64,
                after_us = elapsed.saturating_sub(returned - self.entered).as_micros() as u64,
                "guest: long CPU hook interval"
            );
        }
    }
}

/// `frame_game_state_ingame_tick_q` as it was.
static INGAME_TICK: AtomicUsize = AtomicUsize::new(0);

/// In place of `frame_game_state_ingame_tick_q(state)`: the function,
/// between the driver's sleep with the start of a frame's simulation and
/// that simulation's end (`larp_gpu::reflex`).
extern "system" fn ingame_ticking<const PLACE: bool>(state: usize) -> usize {
    // SAFETY: the function as it was; its caller passes the state alone.
    let original: extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(INGAME_TICK.load(Ordering::Acquire)) };
    #[cfg(feature = "diagnostics")]
    let timing = GuestTiming::begin();
    #[cfg(feature = "diagnostics")]
    larp_gpu::ticks::entered();
    if PLACE {
        larp_core::thread_policy::enter_critical_tick_thread();
    }
    larp_gpu::antilag::tick_start();
    larp_hle::reflex::tick_begin();
    #[cfg(feature = "diagnostics")]
    larp_gpu::ticks::calling();
    #[cfg(feature = "diagnostics")]
    let calling = std::time::Instant::now();
    let tick = larp_tracy::zone!("title: the game tick");
    let result = original(state);
    drop(tick);
    #[cfg(feature = "diagnostics")]
    let returned = std::time::Instant::now();
    #[cfg(feature = "diagnostics")]
    larp_gpu::ticks::returned();
    larp_hle::reflex::tick_end();
    if PLACE {
        larp_core::thread_policy::exit_critical_tick_thread();
    }
    #[cfg(feature = "diagnostics")]
    timing.finish("ingame_tick", calling, returned);
    result
}

/// `frame_post_frame_token` as it was.
static POST_FRAME_TOKEN: AtomicUsize = AtomicUsize::new(0);

/// In place of `frame_post_frame_token(token)`, which the render thread
/// calls as it begins a frame: the frame takes its number
/// (`larp_gpu::reflex`), a change of upscaler not yet taken asks for the
/// title's frame reset (`larp_gpu::dlss` `render_frame_begins`), then
/// the function, which posts the item the submit thread runs.
extern "system" fn frame_token_posting<const PLACE: bool>(token: u64) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(POST_FRAME_TOKEN.load(Ordering::Acquire)) };
    #[cfg(feature = "diagnostics")]
    let timing = GuestTiming::begin();
    if PLACE {
        larp_core::thread_policy::enter_critical_render_thread();
    }
    larp_hle::reflex::frame_posted(token);
    larp_hle::dlss::render_frame_begins();
    #[cfg(feature = "diagnostics")]
    let calling = std::time::Instant::now();
    let result = original(token);
    #[cfg(feature = "diagnostics")]
    timing.finish("post_frame_token", calling, std::time::Instant::now());
    result
}

/// Detours the title's in-game tick and its render thread's posting of a
/// frame's token item in the image at `base`, if it is a build we have them
/// for: the driver's low latency mode then decides when a frame's
/// simulation starts, the frame's number goes with it to its present, and
/// the render thread's frame begin is where the upscaler asks for a frame reset
/// (the third place, the frame heaps' flip, is a heap event's hook). Call
/// before the title runs.
pub fn reflex(blake3_hex: &str, base: usize) {
    let hooks = larp_game::hooks::hooks(blake3_hex);
    const NO_TICK: &str = "Reflex's markers have no simulation and its sleep is not called";
    const NO_POST: &str = "no present carries its tick's frame number, and a change of upscaler waits for the next start";
    // Mode is process-wide and immutable. Only explicit Off can bypass
    // role tracking regardless of topology or changes of driver thread.
    let (tick, post) = if larp_core::thread_policy::mode() == larp_core::thread_policy::SmtPolicyMode::Off {
        (ingame_ticking::<false> as *const (), frame_token_posting::<false> as *const ())
    } else {
        (ingame_ticking::<true> as *const (), frame_token_posting::<true> as *const ())
    };
    let places = [
        ("frame_game_state_ingame_tick_q", hooks.and_then(|h| h.ingame_tick), tick as usize, &INGAME_TICK, NO_TICK),
        ("frame_post_frame_token", hooks.and_then(|h| h.post_frame_token), post as usize, &POST_FRAME_TOKEN, NO_POST),
    ];
    for (name, function, replacement, original, without) in places {
        let Some(f) = function else {
            tracing::warn!("hook: none for this build ({name}): {without}");
            continue;
        };
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, and no title code runs yet.
        match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, replacement, original) } {
            Ok(()) => {
                tracing::debug!("hook: {name} at title+{:#x} (Reflex)", f.rva);
                #[cfg(feature = "diagnostics")]
                if std::ptr::eq(original, &INGAME_TICK) {
                    larp_gpu::ticks::configure();
                }
                if std::ptr::eq(original, &POST_FRAME_TOKEN) {
                    larp_hle::dlss::render_thread_hooked();
                }
            }
            Err(e) => tracing::warn!("hook: {name} at title+{:#x} not placed: {e}; {without}", f.rva),
        }
    }
}

// ---------------------------------------------------------------------------
// SysDependency worker futex (`LARP_JOB_FUTEX`), from larp-more-better v0.6.3
// (GPL-3.0-or-later).
// ---------------------------------------------------------------------------

/// `SysDependency::WakeWorkers(pool, count)` (`Job_PoolWakeWorkers`).
const SYSDEP_WAKE: usize = 0x4DA_4240;
/// `push r14, rsi, rdi, rbp, rbx; sub rsp, 20h; mov esi, [rcx+14h]; test rsi, rsi`.
const SYSDEP_WAKE_ENTRY: [u8; 16] =
    [0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x8B, 0x71, 0x14, 0x48, 0x85, 0xF6];
/// The worker's sleep: `mov rcx, [rsi+18h]; call 0x1784d0` (the title's
/// `WaitForSingleObject(event, INFINITE)` thunk), with the worker slot in `rsi`.
const SYSDEP_WAIT: usize = 0x221_C3B9;
const SYSDEP_WAIT_OLD: [u8; 9] = [0x48, 0x8B, 0x4E, 0x18, 0xE8, 0x0E, 0xC1, 0xF5, 0xFD];
#[cfg(test)]
const SYSDEP_WAIT_THUNK: usize = 0x17_84D0;
/// A worker slot: 0x40 bytes, its awake word at +0x10, its event at +0x18.
const SYSDEP_SLOT_STRIDE: usize = 0x40;
const SYSDEP_SLOT_AWAKE: usize = 0x10;
/// A sleeper re-checks its queues at least this often, as a lost wake's
/// backstop (the title's own wait has none).
const SYSDEP_WAIT_TIMEOUT_MS: u32 = 50;

static ORIG_SYSDEP_WAKE: AtomicUsize = AtomicUsize::new(0);
static SYSDEP_FUTEX_READY: AtomicBool = AtomicBool::new(false);

#[link(name = "api-ms-win-core-synch-l1-2-0", kind = "raw-dylib")]
unsafe extern "system" {
    fn WaitOnAddress(
        address: *const std::ffi::c_void,
        compare_address: *const std::ffi::c_void,
        address_size: usize,
        dw_milliseconds: u32,
    ) -> i32;
    fn WakeByAddressSingle(address: *const std::ffi::c_void);
}

/// `LARP_JOB_FUTEX` (default on; `0`/`off`/`false`/`no` keeps the title's
/// kernel events).
fn job_futex_requested(raw: Option<&str>) -> bool {
    !raw.map(str::trim).is_some_and(|v| ["0", "off", "false", "no"].iter().any(|o| v.eq_ignore_ascii_case(o)))
}

fn job_futex_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| job_futex_requested(std::env::var("LARP_JOB_FUTEX").ok().as_deref()))
}

/// The awake word of worker `i` of the slots at `slots`.
///
/// # Safety
/// `slots` is a live SysDependency worker array with more than `i` slots.
unsafe fn sysdep_awake<'a>(slots: usize, i: usize) -> &'a std::sync::atomic::AtomicU32 {
    unsafe { &*((slots + i * SYSDEP_SLOT_STRIDE + SYSDEP_SLOT_AWAKE) as *const std::sync::atomic::AtomicU32) }
}

/// In place of `Job_PoolWakeWorkers(pool, count)`: `WakeByAddressSingle` on
/// the awake word of each sleeper claimed (0 -> 1) instead of `SetEvent` on
/// its kernel event. With `LARP_SYSDEP_EXACT_WAKE` exactly `count` minus
/// those awake are claimed (`crate::thread_policy::wake_exact`).
extern "system" fn sysdep_wake_workers(pool: usize, mut count: i32) {
    if !SYSDEP_FUTEX_READY.load(Ordering::Acquire) || pool == 0 {
        // SAFETY: the function as it was, stored by the detour.
        let original: extern "system" fn(usize, i32) =
            unsafe { std::mem::transmute(ORIG_SYSDEP_WAKE.load(Ordering::Acquire)) };
        original(pool, count);
        return;
    }
    // SAFETY: `pool` is the title's SysDependency pool: its worker array at
    // +0, its worker count at +0x14 (what the original reads).
    unsafe {
        let n = ((pool + 0x14) as *const u32).read() as usize;
        if n == 0 {
            return;
        }
        let slots = (pool as *const usize).read();
        if slots == 0 {
            return;
        }
        if crate::thread_policy::exact_wake_enabled() {
            if count == 1 {
                // Same publication fence and first-sleeper order as wake_exact.
                // One awake worker satisfies the request. If none is awake,
                // a lost CAS on slot zero also means demand was covered.
                std::sync::atomic::fence(Ordering::SeqCst);
                for i in 0..n {
                    if sysdep_awake(slots, i).load(Ordering::SeqCst) != 0 {
                        return;
                    }
                }
                let first = sysdep_awake(slots, 0);
                if first.compare_exchange(0, 1, Ordering::SeqCst, Ordering::Relaxed).is_ok() {
                    WakeByAddressSingle((first as *const std::sync::atomic::AtomicU32).cast());
                }
                return;
            }
            if crate::thread_policy::wake_exact(
                n,
                count,
                |i| sysdep_awake(slots, i),
                |i| WakeByAddressSingle((sysdep_awake(slots, i) as *const std::sync::atomic::AtomicU32).cast()),
            )
            .is_some()
            {
                return;
            }
        }
        if count > n as i32 {
            count = n as i32;
        }
        for i in 0..n {
            count -= sysdep_awake(slots, i).load(Ordering::Acquire) as i32;
            // Awake flags are 0/1. Once covered, no later slot can
            // increase demand. Avoid touching the remaining worker lines.
            if count <= 0 {
                return;
            }
        }
        for i in 0..n {
            let awake = sysdep_awake(slots, i);
            if awake.load(Ordering::Relaxed) == 0 && awake.compare_exchange(0, 1, Ordering::SeqCst, Ordering::Relaxed).is_ok() {
                WakeByAddressSingle((awake as *const std::sync::atomic::AtomicU32).cast());
                count -= 1;
                if count <= 0 {
                    break;
                }
            }
        }
    }
}

/// In place of the worker's `WaitForSingleObject(slot.event, INFINITE)` at
/// `0x221C3B9` (`rcx` = the slot, from the call stub): a short spin on the
/// awake word (`crate::thread_policy::sysdep_spin_iters`, by render phase),
/// a last look at the linked pool, then `WaitOnAddress` on it.
extern "system" fn sysdep_worker_wait(slot: usize) {
    // The wait stub is installed only when the immutable futex switch is on.
    // SAFETY: `slot` is the waiting worker's own slot.
    unsafe {
        let awake = &*((slot + SYSDEP_SLOT_AWAKE) as *const std::sync::atomic::AtomicU32);
        // A producer may already have claimed us before we reach the stub.
        if awake.load(Ordering::Acquire) != 0 {
            return;
        }
        for _ in 0..crate::thread_policy::sysdep_spin_iters() {
            std::hint::spin_loop();
            if awake.load(Ordering::Acquire) != 0 {
                return;
            }
        }
        if crate::thread_policy::linked_recheck_enabled() {
            if crate::thread_policy::linked_job_waiting(slot) {
                awake.store(1, Ordering::SeqCst);
                crate::thread_policy::note_linked_recheck_hit();
                return;
            }
            // The fence and linked queue walk can overlap a wake. Avoid
            // entering WaitOnAddress if the waker has already claimed us.
            if awake.load(Ordering::Acquire) != 0 {
                return;
            }
        }
        let zero: u32 = 0;
        let _ = WaitOnAddress(
            (awake as *const std::sync::atomic::AtomicU32).cast(),
            (&zero as *const u32).cast(),
            4,
            SYSDEP_WAIT_TIMEOUT_MS,
        );
    }
}

/// `mov rcx, rsi; jmp [rip+0]` and the wait's address: what the call at
/// `0x221C3B9` runs in place of `mov rcx, [rsi+18h]; call 0x1784d0`.
fn sysdep_wait_stub(wait: usize) -> Vec<u8> {
    let mut stub = vec![0x48, 0x89, 0xF1, 0xFF, 0x25, 0, 0, 0, 0];
    stub.extend((wait as u64).to_le_bytes());
    stub
}

/// Replaces the title's SysDependency worker events with a user-space futex
/// (`LARP_JOB_FUTEX`, default on) in the retail image at `base`: the wake
/// at `0x4DA4240` and the wait at `0x221C3B9`, both or neither (the wake
/// falls back to the title's `SetEvent` while the wait is not placed). Call
/// after `larp_hle::joinwake::install` (it checks the wake's bytes) and
/// before the title runs.
pub fn sysdep_futex(blake3_hex: &str, base: usize) {
    crate::thread_policy::start();
    if !blake3_hex.eq_ignore_ascii_case(RETAIL_BUILD) {
        tracing::debug!("SysDependency futex: none for this build");
        return;
    }
    if !job_futex_enabled() {
        tracing::info!("SysDependency futex: off (LARP_JOB_FUTEX=0)");
        return;
    }
    let stub = sysdep_wait_stub(sysdep_worker_wait as *const () as usize);
    // SAFETY: the retail image (its hash) mapped at `base`, before any title
    // thread runs; both the detour and the stub compare their bytes first.
    unsafe {
        if let Err(e) = larp_loader::detour(
            base + SYSDEP_WAKE,
            &SYSDEP_WAKE_ENTRY,
            &[],
            sysdep_wake_workers as *const () as usize,
            &ORIG_SYSDEP_WAKE,
        ) {
            tracing::warn!("SysDependency futex: wake detour not placed: {e}");
            return;
        }
        if let Err(e) = larp_loader::call_stub(base + SYSDEP_WAIT, &SYSDEP_WAIT_OLD, &stub) {
            tracing::warn!("SysDependency futex: wait stub not placed ({e}); wakes stay on the title's events");
            return;
        }
    }
    SYSDEP_FUTEX_READY.store(true, Ordering::Release);
    tracing::info!(
        exact_wake = crate::thread_policy::exact_wake_enabled(),
        linked_recheck = crate::thread_policy::linked_recheck_enabled(),
        "SysDependency futex: installed (LARP_JOB_FUTEX=1)"
    );
}

/// The two functions that bind a global block's shared table, as they
/// were; where the title's byte per block is and how many blocks there are
/// (no blocks until both binds are hooked); rewrites that took the writer
/// lock, and those of them that found another rewrite holding it.
static GLOBAL_TABLE_BINDS: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
static GLOBAL_TABLE_WRITTEN: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
static GLOBAL_TABLE_COUNTS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// One reader/writer lock per global block (retail has 62), paired with an
/// even/odd rewrite sequence counter on the same cache line so already-written
/// blocks take a shared-state load path with zero RMW cache-line bouncing across
/// recording workers.
#[repr(align(64))]
struct BlockGate {
    lock: std::sync::RwLock<()>,
    seq: AtomicU64,
}

/// Marks a stripe's rewrite sequence odd for the duration of an exclusive bind
/// and publishes the next even generation on drop (including unwinds).
struct SeqGuard<'a>(&'a AtomicU64, u64);

impl<'a> SeqGuard<'a> {
    #[inline]
    fn enter(seq: &'a AtomicU64) -> Self {
        // Only the exclusive writer mutates `seq`; `SeqCst` orders the odd
        // marker before any non-atomic title write to `written` or the table.
        let prev = seq.fetch_add(1, Ordering::SeqCst);
        Self(seq, prev.wrapping_add(2))
    }
}

impl Drop for SeqGuard<'_> {
    #[inline]
    fn drop(&mut self) {
        self.0.store(self.1, Ordering::Release);
    }
}

/// Per-block bind gate, adapted from VODKA v0.8.0, GPL-3.0-or-later.
///
/// A bind whose block's byte is set takes a seqlock-validated fast path when no
/// rewrite is active (falling back to the block's read lock if a rewrite is in
/// progress), so binds of hot blocks across recording workers do not bounce the
/// `SRWLock` cache line on every draw. A rewrite holds the outer `writer` (one
/// rewrite at a time, and the only holder of the deferred lists' table locks,
/// `larp_hle::thin_drain`) and its block's write lock: a bind of that block
/// waits for the rewrite to finish instead of reading a half-written table (the
/// one-frame A-pose of 0.4.0's sharded lock). A nested bind (a setter binding
/// another block) takes that block's write lock without the writer, and never
/// gives up a lock to go on unsynchronized.
struct GlobalTableGate {
    // A setter can bind other blocks and acquire several thin-list table
    // locks in arbitrary order. Only one outer rewrite may do that at once.
    writer: std::sync::Mutex<()>,
    blocks: [BlockGate; 64],
}

static GLOBAL_TABLE_GATE: GlobalTableGate = GlobalTableGate::new();
thread_local! {
    /// Stripes this setter already holds exclusively, including its parents.
    static GLOBAL_TABLE_INSIDE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

impl GlobalTableGate {
    const fn new() -> Self {
        Self {
            writer: std::sync::Mutex::new(()),
            blocks: [const {
                BlockGate {
                    lock: std::sync::RwLock::new(()),
                    seq: AtomicU64::new(0),
                }
            }; 64],
        }
    }

    /// Binds through `stripe`'s gate: `written` is the block's byte, `drain`
    /// opens the deferred lists' table ownership for an outer rewrite, and
    /// `bind` is the title's function.
    #[inline]
    fn bind<D, R>(
        &self,
        stripe: usize,
        written: impl Fn() -> bool,
        drain: impl FnOnce() -> D,
        bind: impl FnOnce() -> R,
    ) -> R {
        let stripe = stripe % self.blocks.len();
        let gate = &self.blocks[stripe];
        let bit = 1u64 << stripe;
        let inside = GLOBAL_TABLE_INSIDE.get();
        if inside & bit != 0 {
            return bind();
        }
        // Fast path: if no writer is active (`seq` even) and `written()` is set,
        // confirm `seq` stayed unchanged after `written()` before running the
        // address-only bind. This avoids `AcquireSRWLockShared` /
        // `ReleaseSRWLockShared` RMW contention across recording workers while
        // still falling back to `gate.lock.read()` whenever a rewrite sets
        // `written()` mid-rewrite (before table entries are complete).
        let s1 = gate.seq.load(Ordering::Acquire);
        if s1 & 1 == 0 && written() {
            std::sync::atomic::fence(Ordering::Acquire);
            if gate.seq.load(Ordering::Acquire) == s1 {
                return bind();
            }
        }
        // Slow probe: wait out any active writer under the block's read lock.
        // Never cache a positive result across calls: the same byte is reused
        // every frame. Once set it stays set until the title drains recording,
        // so the address-only bind itself needs neither lock.
        let probe = gate.lock.read().unwrap_or_else(|e| e.into_inner());
        let ready = written();
        drop(probe);
        if ready {
            return bind();
        }

        // Never wait for the writer while holding a stripe: the current
        // setter may need that stripe recursively. Recheck under the writer
        // before draining, and release it before a losing caller binds.
        // The probe and shared counters only feed the debug wait report.
        let report = tracing::enabled!(tracing::Level::DEBUG);
        let writer = (inside == 0).then(|| {
            if report {
                match self.writer.try_lock() {
                    Ok(held) => return held,
                    Err(std::sync::TryLockError::Poisoned(e)) => return e.into_inner(),
                    Err(std::sync::TryLockError::WouldBlock) => global_table_waited(),
                }
            }
            self.writer.lock().unwrap_or_else(|e| e.into_inner())
        });
        if written() {
            drop(writer);
            return bind();
        }
        if report {
            GLOBAL_TABLE_COUNTS[0].fetch_add(1, Ordering::Relaxed);
        }
        let exclusive = gate.lock.write().unwrap_or_else(|e| e.into_inner());
        let _seq = SeqGuard::enter(&gate.seq);
        let drained = writer.as_ref().map(|_| drain());
        struct InsideGuard(u64);
        impl Drop for InsideGuard {
            #[inline]
            fn drop(&mut self) {
                GLOBAL_TABLE_INSIDE.set(self.0);
            }
        }
        GLOBAL_TABLE_INSIDE.set(inside | bit);
        let _inside = InsideGuard(inside);
        let result = bind();
        drop(_inside);
        drop(drained);
        drop(_seq);
        drop(exclusive);
        drop(writer);
        result
    }
}

/// Counts a rewrite that found the writer held, said at powers of two.
fn global_table_waited() {
    let waited = GLOBAL_TABLE_COUNTS[1].fetch_add(1, Ordering::Relaxed) + 1;
    if waited.is_power_of_two() {
        tracing::debug!(
            "global tables: a frame's first bind waited for another rewrite {waited} times so far, of {} rewrites",
            GLOBAL_TABLE_COUNTS[0].load(Ordering::Relaxed) + 1
        );
    }
}

/// `LARP_LOCK_SHARD` (default on since 0.4.4; `0`/`off`/`false`/`no` opts
/// out). On, each block has its own gate stripe ([`GlobalTableGate`]). Off,
/// every block shares stripe 0: one lock for all binds, as in 0.4.3.
fn lock_shard_requested(raw: Option<&str>) -> bool {
    !raw.map(str::trim).is_some_and(|v| ["0", "off", "false", "no"].iter().any(|o| v.eq_ignore_ascii_case(o)))
}

fn lock_shard_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = lock_shard_requested(std::env::var("LARP_LOCK_SHARD").ok().as_deref());
        tracing::info!(on, "global tables: per-block bind gate (LARP_LOCK_SHARD)");
        on
    })
}

/// The gate stripe of block `index`.
#[inline]
fn global_table_stripe(sharded: bool, index: usize) -> usize {
    if sharded { index } else { 0 }
}

/// Whether block `index`'s byte says its table is written this frame.
#[inline]
fn global_block_written(index: usize) -> bool {
    index < GLOBAL_TABLE_WRITTEN[1].load(Ordering::Acquire)
        // SAFETY: this build's byte per block, in its image, protected
        // against both bind functions by the stripe or the writer lock. The
        // title clears the byte between frames, so read it anew on each check.
        && unsafe { ((GLOBAL_TABLE_WRITTEN[0].load(Ordering::Relaxed) + index) as *const u8).read_volatile() } & 1 != 0
}

/// In place of `desc_global_table_bind_gfx_q(context, block)` and
/// `desc_global_table_bind_compute_q(context, block)`: the function, with
/// one rewrite at a time while the block's byte says its table is not
/// written this frame ([`GlobalTableGate`]). The first thread rewrites the
/// table and sets the byte; the others wait, find the byte set and bind the
/// address alone, so no thread rewrites a table that another already
/// records draws from (`larp_game::hooks::GlobalTables`).
///
/// The title takes no lock here: two threads that find the byte clear both
/// rewrite the table, and a rewrite first writes the entry of the render
/// slot's state as the null view and then puts a view of a fresh copy
/// there. The console's card reads the entries when the lists run, after
/// every rewrite; the layer reads them as each draw is recorded
/// (`larp_gpu` `table_lists`), where a draw on one thread met another
/// thread's rewrite and read that entry as null for one frame.
fn global_table_bound<const N: usize>(context: u64, block: u64) -> u64 {
    // SAFETY: the function as it was, two integer arguments.
    let original: extern "system" fn(u64, u64) -> u64 =
        unsafe { std::mem::transmute(GLOBAL_TABLE_BINDS[N].load(Ordering::Acquire)) };
    let index = block as u32 as usize;
    GLOBAL_TABLE_GATE.bind(
        global_table_stripe(lock_shard_enabled(), index),
        || global_block_written(index),
        larp_hle::thin_drain,
        || {
            // The byte is still clear only where this bind runs the setter.
            if index == crate::subrender::REFLECTION_BLOCK && !global_block_written(index) {
                crate::subrender::note_reflection_setter();
            }
            original(context, block)
        },
    )
}

extern "system" fn global_table_bound_gfx(context: u64, block: u64) -> u64 {
    global_table_bound::<0>(context, block)
}

extern "system" fn global_table_bound_compute(context: u64, block: u64) -> u64 {
    global_table_bound::<1>(context, block)
}

/// Detours the two functions that bind a global block's shared table in
/// the image at `base`, if it is a build we have them for, so that one
/// thread rewrites a block's table in a frame and no other thread records
/// from it meanwhile. Call before the title runs.
pub fn global_tables(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "threads that record may rewrite a shared table of views while another reads it";
    let Some(tables) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.global_tables) else {
        tracing::warn!("hook: none for this build (global tables): {WITHOUT}");
        return;
    };
    GLOBAL_TABLE_WRITTEN[0].store(base + tables.written, Ordering::Relaxed);
    let mut complete = true;
    let binds = [
        ("desc_global_table_bind_gfx_q", global_table_bound_gfx as *const () as usize),
        ("desc_global_table_bind_compute_q", global_table_bound_compute as *const () as usize),
    ];
    for (((name, hook), f), original) in binds.into_iter().zip(&tables.binds).zip(&GLOBAL_TABLE_BINDS) {
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, and no title code runs yet.
        match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (global tables)", f.rva),
            Err(e) => {
                complete = false;
                tracing::warn!("hook: {name} at title+{:#x} not placed: {e}; {WITHOUT} (global tables)", f.rva);
            }
        }
    }
    // An unhooked setter does not take part in the gate (VODKA v0.8.0): on a
    // partial install keep the hooked path conservative (every bind rewrites
    // under the writer) and never sample a byte the other function could
    // write unsynchronized.
    GLOBAL_TABLE_WRITTEN[1].store(if complete { tables.blocks } else { 0 }, Ordering::Release);
}

/// The two fill functions as they were (graphics, async compute).
static TABLE_FILLS: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];

/// In place of a descriptor table fill `fn(binding block, layout, table)`:
/// the function fills the table, then the layer is told the table and its
/// layout, for the bind that follows on this thread
/// (`larp_gpu::tablefill`).
fn table_filled<const N: usize>(block: u64, layout: u64, table: u64) -> u64 {
    // SAFETY: the function as it was, three integer arguments; it returns
    // nothing, and `rax` is passed back as it comes.
    let original: extern "system" fn(u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(TABLE_FILLS[N].load(Ordering::Acquire)) };
    let result = original(block, layout, table);
    larp_hle::tablefill::filled(table, layout);
    result
}

extern "system" fn table_filled_gfx(block: u64, layout: u64, table: u64) -> u64 {
    table_filled::<0>(block, layout, table)
}

extern "system" fn table_filled_compute(block: u64, layout: u64, table: u64) -> u64 {
    table_filled::<1>(block, layout, table)
}

/// Detours the two functions that fill a transient descriptor table in the
/// image at `base`, and places the title's array of persistent tables, so
/// that the layer is told what each table a draw binds holds. Without them
/// (another build, or a detour not placed) no transient table is described
/// and every draw or dispatch that reads one is dropped: the layer has no
/// other way to a table's contents. Call before the title runs.
pub fn descriptor_tables(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "every draw or dispatch that reads a transient descriptor table is dropped";
    let Some(tables) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.descriptor_tables) else {
        tracing::error!("hook: none for this build (descriptor table fills): {WITHOUT}");
        return;
    };
    larp_hle::tablefill::persistent_tables(
        base + tables.objects,
        tables.count,
        base + tables.made,
        tables.layout_at,
        tables.table_at,
    );
    let fills = [
        ("descriptor_table_fill", table_filled_gfx as *const () as usize),
        ("cctx_descriptor_table_fill_impl", table_filled_compute as *const () as usize),
    ];
    for (((name, hook), f), original) in fills.into_iter().zip(&tables.fills).zip(&TABLE_FILLS) {
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, and no title code runs yet.
        match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (descriptor tables)", f.rva),
            Err(e) => tracing::error!("hook: {name} at title+{:#x} not placed: {e}; {WITHOUT}", f.rva),
        }
    }
}

/// The title's functions as they were, for the write-combined heap's
/// detours below.
#[cfg(feature = "diagnostics")]
static RING_LOCK: AtomicUsize = AtomicUsize::new(0);
static TEX_UNLOCK: AtomicUsize = AtomicUsize::new(0);
static RELEASE_PARTS: AtomicUsize = AtomicUsize::new(0);
static RING_FILL: AtomicUsize = AtomicUsize::new(0);
static BUFFER_RELEASE: AtomicUsize = AtomicUsize::new(0);
/// The functions that make rings whose members are taken, as they were.
static TAKEN_RINGS: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];
/// The functions that make rings whose members are buffer objects, as they
/// were.
static OBJECT_RINGS: [AtomicUsize; 1] = [const { AtomicUsize::new(0) }; 1];
/// The open-lock diagnostic's rings: where their globals are, and their
/// offsets in the image (their names).
#[cfg(feature = "diagnostics")]
static WATCHED_RINGS: [(AtomicUsize, AtomicUsize); 2] = [const { (AtomicUsize::new(0), AtomicUsize::new(0)) }; 2];

/// A title buffer's fields the write-combined heap's events need, as
/// `larp_game::hooks::WcHeapWrites` lays them out, and its bind flags
/// (+0xE, two bytes) for the diagnostics.
///
/// # Safety
/// `resource` is a resource object the title passed to one of its
/// functions, alive for the call.
pub(crate) unsafe fn resource_at(resource: *const u8) -> larp_hle::wcheap::Resource {
    // SAFETY: by the contract, the object's header.
    unsafe {
        let count = resource.add(8).cast::<u32>().read_unaligned() as usize;
        let stride = (resource.add(0xC).cast::<u16>().read_unaligned() & 0xFFF) as usize;
        larp_hle::wcheap::Resource {
            mem_flags: resource.add(0x10).cast::<u16>().read_unaligned(),
            bind: resource.add(0xE).cast::<u16>().read_unaligned(),
            memory: resource.add(0x18).cast::<u64>().read_unaligned() as usize,
            len: count * stride,
        }
    }
}

/// A title lock as it is now (`rage_tex_lock`).
///
/// # Safety
/// `lock` is a lock the title passed to one of its functions, alive for
/// the call; its resource, if not null, is alive too.
pub(crate) unsafe fn lock_at(lock: *const u8) -> larp_hle::wcheap::Lock {
    // SAFETY: by the contract, the lock's 64 bytes and its resource.
    unsafe {
        let resource = lock.add(0x30).cast::<u64>().read_unaligned() as *const u8;
        larp_hle::wcheap::Lock {
            ptr: lock.cast::<u64>().read_unaligned() as usize,
            size: lock.add(0x18).cast::<u32>().read_unaligned() as usize,
            mode: lock.add(0x3C).read(),
            resource: (!resource.is_null()).then(|| resource_at(resource)),
        }
    }
}

/// In place of `gbuf_ring_lock_write(ring, lock) -> bool` (diagnostics
/// builds): the function (which ends in `tex_lock`, told above), then a
/// lock of a watched ring is told to the open-lock diagnostic.
#[cfg(feature = "diagnostics")]
extern "system" fn ring_locked(ring: usize, lock: *mut u8) -> u64 {
    // SAFETY: as above, two arguments.
    let original: extern "system" fn(usize, *mut u8) -> u64 =
        unsafe { std::mem::transmute(RING_LOCK.load(Ordering::Acquire)) };
    let result = original(ring, lock);
    if result & 0xff != 0 {
        watched_ring_locked(ring, lock);
    }
    result
}

/// A ring lock that succeeded, if the ring is one the open-lock
/// diagnostic watches: its member locked, its members and its counter.
#[cfg(feature = "diagnostics")]
fn watched_ring_locked(ring: usize, lock: *const u8) {
    for (global, name) in &WATCHED_RINGS {
        let global = global.load(Ordering::Relaxed);
        // SAFETY: the title's global, eight bytes in its mapped image.
        if global == 0 || unsafe { (global as *const usize).read_volatile() } != ring {
            continue;
        }
        // SAFETY: the ring the title locked and the lock it passed, alive
        // for this call (`rage_gpu_buffer_ring`: members +0, flags +0x18,
        // counter +0x20; the lock's resource +0x30; a member's memory
        // +0x18).
        unsafe {
            let ring_at = ring as *const u8;
            let count: u8 = if ring_at.add(0x18).cast::<u32>().read_unaligned() & 2 != 0 { 3 } else { 2 };
            let resource = lock.add(0x30).cast::<usize>().read_unaligned();
            let mut members = [0usize; 3];
            let mut member = None;
            for i in 0..count as usize {
                let buffer = ring_at.add(8 * i).cast::<usize>().read_unaligned();
                if buffer != 0 {
                    members[i] = (buffer as *const u8).add(0x18).cast::<usize>().read_unaligned();
                }
                if buffer == resource {
                    member = Some(i as u8);
                }
            }
            let counter = ring_at.add(0x20).cast::<u64>().read_unaligned();
            larp_hle::wcheap::watched_ring_locked(name.load(Ordering::Relaxed), ring, member, members, count, counter);
        }
        return;
    }
}

/// In place of `tex_unlock(lock)`: the end of the write window is told,
/// then the function runs with the lock's mode left for the Unmap it makes
/// (the texture events take it there: `tex_lock` never passes the mode to
/// the API), and the mode is taken back after it.
extern "system" fn tex_unlocking(lock: *mut u8) -> u64 {
    // SAFETY: as above, one argument; `rax` is passed back as it comes.
    let original: extern "system" fn(*mut u8) -> u64 =
        unsafe { std::mem::transmute(TEX_UNLOCK.load(Ordering::Acquire)) };
    // SAFETY: the lock the title passed, alive for this call.
    let l = unsafe { lock_at(lock) };
    if l.mode != 1
        && let Some(r) = &l.resource
        && r.mem_flags & 0x1F80 != 0x980
    {
        // The object and the bytes written, as the lock has them. A lock of a part of a buffer is no block of the frame's.
        // SAFETY: the lock's 64 bytes; it is open still, and to write.
        unsafe {
            let (object, range) = (lock.add(0x30).cast::<usize>().read_unaligned(), lock.add(0x20).cast::<[u64; 2]>().read_unaligned());
            let len = if l.size >= r.len { r.len as u64 } else { 0 };
            crate::long_noise::hand_over(l.ptr, object, len, range);
        }
    }
    larp_hle::wcheap::unlocking(l);
    larp_hle::texevents::unlocking(Some(l.mode));
    let result = original(lock);
    larp_hle::texevents::unlocking(None);
    result
}

/// In place of `gbuf_release(buffer)`: a buffer on borrowed memory is told
/// released (one that owns its memory is told by `gbuf_release_parts`,
/// which this calls) and a buffer over streamed memory ended, its piece
/// with it (`larp_gpu::pieces`: this is where the title ends a buffer
/// object's resource, from every class's destructor and for an object it
/// makes again); then the function runs.
extern "system" fn buffer_released(buffer: *const u8) -> u64 {
    // SAFETY: as above, one argument; `rax` passed back.
    let original: extern "system" fn(*const u8) -> u64 =
        unsafe { std::mem::transmute(BUFFER_RELEASE.load(Ordering::Acquire)) };
    // SAFETY: the buffer the title passed, alive for this call.
    let resource = unsafe { resource_at(buffer) };
    larp_hle::pieces::ended(buffer as usize, resource.memory);
    larp_hle::wcheap::buffer_releasing(resource);
    original(buffer)
}

/// In place of `gbuf_ring_fill(ring, flags, factory) -> bool`: the buffers
/// created while it runs on this thread are ring members.
extern "system" fn ring_filled(ring: *mut u8, flags: u32, factory: *const u8) -> u64 {
    // SAFETY: as above, three arguments; `rax` passed back.
    let original: extern "system" fn(*mut u8, u32, *const u8) -> u64 =
        unsafe { std::mem::transmute(RING_FILL.load(Ordering::Acquire)) };
    larp_hle::wcheap::ring_filling(true);
    let result = original(ring, flags, factory);
    larp_hle::wcheap::ring_filling(false);
    result
}

/// In place of function `N` of those that make rings whose members are
/// taken (at most three arguments; the four argument registers are passed
/// as found): the ring members made while it runs on this thread are the
/// GPU's.
extern "system" fn taken_rings_made<const N: usize>(a: u64, b: u64, c: u64, d: u64) -> u64 {
    // SAFETY: the function as it was; `rax` passed back.
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(TAKEN_RINGS[N].load(Ordering::Acquire)) };
    larp_hle::wcheap::taken_rings_making(true);
    let result = original(a, b, c, d);
    larp_hle::wcheap::taken_rings_making(false);
    result
}

/// In place of function `N` of those that make rings whose members are
/// buffer objects despite their bind (at most three arguments; the four
/// argument registers are passed as found): the ring members made while it
/// runs on this thread are in the CPU-written class.
extern "system" fn object_rings_made<const N: usize>(a: u64, b: u64, c: u64, d: u64) -> u64 {
    // SAFETY: the function as it was; `rax` passed back.
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(OBJECT_RINGS[N].load(Ordering::Acquire)) };
    larp_hle::wcheap::object_rings_making(true);
    let result = original(a, b, c, d);
    larp_hle::wcheap::object_rings_making(false);
    result
}

/// In place of `gbuf_release_parts(parts)`: the buffer's memory is told
/// released, then the function gives it back.
extern "system" fn buffer_parts_released(parts: *const u8) -> u64 {
    // SAFETY: as above, one argument; `rax` passed back.
    let original: extern "system" fn(*const u8) -> u64 =
        unsafe { std::mem::transmute(RELEASE_PARTS.load(Ordering::Acquire)) };
    // SAFETY: the parts record the title passed, alive for this call.
    let (memory, cpu_kind) =
        unsafe { (parts.add(0x18).cast::<u64>().read_unaligned() as usize, parts.add(0x10).read()) };
    larp_hle::wcheap::released(memory, cpu_kind);
    original(parts)
}

/// Detours the write-combined heap's write windows (`gbuf_ring_lock_write`,
/// `tex_unlock`) and its buffers' release in the image at `base`, if it is
/// a build we have them for, and has the replacements of `tex_lock` and
/// `gbuf_create_resource` tell their events (`crate::pieces`): what they
/// say makes buffers there final for the host copies
/// (`larp_gpu::wcheap`). Call before the title runs.
pub fn wcheap_final(blake3_hex: &str, base: usize) {
    let Some(writes) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.wcheap) else {
        tracing::warn!("hook: none for this build (write-combined heap): nothing in the write-combined heap is final");
        return;
    };
    // The ends first: the release (without it a range would stay final
    // over memory handed to another owner), the unlock, then the lock's
    // event and the ring fill, then the creation's event. A failure leaves
    // the rest unplaced, and what is placed makes nothing final without
    // what follows it. The ring fill goes before the creation's event:
    // without it a ring member could not be told apart from a buffer the GPU
    // is given, and no creation is seen.
    let detours = [
        ("gbuf_release_parts", &writes.release, buffer_parts_released as *const () as usize, &RELEASE_PARTS),
        ("tex_unlock", &writes.unlock, tex_unlocking as *const () as usize, &TEX_UNLOCK),
        ("gbuf_ring_fill", &writes.ring_fill, ring_filled as *const () as usize, &RING_FILL),
    ];
    for (i, (name, f, hook, original)) in detours.into_iter().enumerate() {
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, and no title code runs yet.
        match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (write-combined heap)", f.rva),
            Err(e) => {
                tracing::warn!(
                    "hook: {name} at title+{:#x} not placed: {e}; the hooks after it are not placed \
                     (write-combined heap)",
                    f.rva
                );
                if i == 2 {
                    crate::pieces::wcheap_hooked(false);
                }
                return;
            }
        }
    }
    crate::pieces::wcheap_hooked(true);
    // The rings whose members are taken: without a hook its rings'
    // members are mirrored ring members, as every other ring's.
    let hooks = [
        taken_rings_made::<0> as *const () as usize,
        taken_rings_made::<1> as *const () as usize,
        taken_rings_made::<2> as *const () as usize,
        taken_rings_made::<3> as *const () as usize,
    ];
    for ((f, hook), original) in writes.taken_rings.iter().zip(hooks).zip(&TAKEN_RINGS) {
        // SAFETY: as above.
        match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: a creation of taken rings at title+{:#x} (write-combined heap)", f.rva),
            Err(e) => tracing::warn!(
                "hook: a creation of taken rings at title+{:#x} not placed: {e}; its rings' members are \
                 mirrored (write-combined heap)",
                f.rva
            ),
        }
    }
    // The rings whose members are buffer objects: without a hook its rings'
    // members are mirrored ring members, as every other ring's with a
    // copy-destination bind.
    let hooks = [object_rings_made::<0> as *const () as usize];
    for ((f, hook), original) in writes.object_rings.iter().zip(hooks).zip(&OBJECT_RINGS) {
        // SAFETY: as above.
        match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: a creation of object rings at title+{:#x} (write-combined heap)", f.rva),
            Err(e) => tracing::warn!(
                "hook: a creation of object rings at title+{:#x} not placed: {e}; its rings' members are \
                 mirrored (write-combined heap)",
                f.rva
            ),
        }
    }
    // The open-lock diagnostic's rings and its detour of the ring lock.
    #[cfg(feature = "diagnostics")]
    {
        let watched = &writes.watched_rings;
        for ((global, name), &rva) in WATCHED_RINGS.iter().zip(watched.rings) {
            global.store(base + rva, Ordering::Relaxed);
            name.store(rva, Ordering::Relaxed);
        }
        larp_hle::wcheap::watch_rings(larp_hle::wcheap::RingWatch {
            tls_index: larp_loader::title_tls_index(),
            flags_at: watched.thread_flags,
            flags_mask: watched.thread_mask,
            live_counter: base + watched.live_counter,
            snapshot_counter: base + watched.snapshot_counter,
        });
        let f = &writes.ring_lock;
        let hook = ring_locked as *const () as usize;
        // SAFETY: as above.
        match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, &RING_LOCK) } {
            Ok(()) => tracing::debug!("hook: gbuf_ring_lock_write at title+{:#x} (write-combined heap, diagnostics)", f.rva),
            Err(e) => tracing::debug!(
                "hook: gbuf_ring_lock_write at title+{:#x} not placed: {e}; the watched rings' line is empty \
                 (write-combined heap, diagnostics)",
                f.rva
            ),
        }
    }
    // The release of a buffer on borrowed memory: without it no such
    // buffer is registered (`larp_gpu::wcheap::created_borrowed`), and
    // a piece ends only when its object is made again or the allocator
    // takes its memory back (so too where a failure above left this
    // unplaced).
    let f = &writes.buffer_release;
    let hook = buffer_released as *const () as usize;
    // SAFETY: as above.
    match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, &BUFFER_RELEASE) } {
        Ok(()) => {
            larp_hle::wcheap::borrowed_releases_seen();
            tracing::debug!("hook: gbuf_release at title+{:#x} (write-combined heap; a piece's end)", f.rva);
        }
        Err(e) => tracing::warn!(
            "hook: gbuf_release at title+{:#x} not placed: {e}; no buffer on borrowed memory is registered \
             (write-combined heap), and no piece ends with its buffer object",
            f.rva
        ),
    }
}

/// The title's upscaler pick as it was, and where its caps are.
static PICK_MODE: AtomicUsize = AtomicUsize::new(0);
static UPSCALER_CAPS: AtomicUsize = AtomicUsize::new(0);

/// In place of `frame_upscaler_pick_mode() -> u32`: the function itself,
/// then where it picked the title's own upscaler (6) on a device that is
/// not a Series S, FidelityFX (7) under the same condition on the caps as
/// its Series S branch (0x40), read after the call (it fills them on first
/// use), while the settings have DLSS or FSR as the title last took them
/// (`larp_gpu::dlss` `answers`). FidelityFX is then answered by that.
/// Conversely, when the title picks 7 (Series S's `FFX_FSR4`) while neither
/// DLSS nor FSR is answering, fall back to 6 (native TAAU) so unsupported
/// Xbox FSR4 ACO shaders do not fail or stall pipeline compilation.
extern "system" fn upscaler_mode_picked() -> u32 {
    // SAFETY: what the detour stored before this could be reached: the
    // function as it was, which takes nothing and returns the mode in eax.
    let original: extern "system" fn() -> u32 = unsafe { std::mem::transmute(PICK_MODE.load(Ordering::Acquire)) };
    let picked = original();
    // SAFETY: the title's global, a byte in its mapped image.
    let caps = unsafe { (UPSCALER_CAPS.load(Ordering::Relaxed) as *const u8).read_volatile() };
    let answered = if picked == 6 && caps & 0x40 != 0 && larp_hle::dlss::answers() {
        7
    } else if picked == 7 && !larp_hle::dlss::answers() {
        6
    } else {
        picked
    };
    larp_hle::dlss::mode_picked(picked, answered);
    // Beer RR (off by default): a pick other than FidelityFX disarms the raw chain.
    larp_hle::rrtitle::route_picked(answered);
    answered
}

/// The title's viewport records, as addresses ([`camera_source`]).
static VIEWPORTS: std::sync::OnceLock<(larp_game::hooks::Viewports, usize, u32)> = std::sync::OnceLock::new();

/// The calling thread's block of the title's static thread-local data.
/// The title's code reads it as slot 0 of the thread's TLS array (it was
/// built as the process's executable); the loader maps the title as a
/// library with a TLS index of its own and redirects those loads
/// (`larp_loader::title_tls_index`), so code of ours that does what a
/// title function does takes the block from that index. Slot 0 is another
/// module's block: a write at a title offset there lands past its end, in
/// whatever the heap put behind it.
pub(crate) fn title_tls_block() -> usize {
    let array: usize;
    // SAFETY: reads the TEB's pointer to the calling thread's TLS array.
    unsafe { std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags)) };
    let index = larp_loader::title_tls_index().unwrap_or(0) as usize;
    // SAFETY: the array has a slot for every TLS index of the process.
    unsafe { ((array + index * 8) as *const usize).read() }
}

/// The camera of the frame the calling thread draws, from the title's
/// viewport record: the one `pass_postfx_chain_q` takes its upscaler's
/// planes and field of view from, picked as it picks it (by the thread's
/// flags). For frame generation (`larp_gpu::dlssfg`), which checks it
/// against the dispatch.
fn camera() -> Option<larp_hle::dlssfg::Camera> {
    let (v, base, tls_index) = VIEWPORTS.get()?;
    let array: usize;
    // SAFETY: reads the TEB's pointer to the calling thread's TLS array.
    unsafe { std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags)) };
    if array == 0 {
        return None;
    }
    // SAFETY: the thread's TLS array and, if the thread has one, the
    // title's static block in it (the dispatch is recorded by a thread of
    // the title's); the title's globals in its mapped image, the index
    // bounded so that the record read is inside it.
    unsafe {
        let block = ((array + 8 * *tls_index as usize) as *const usize).read();
        if block == 0 {
            return None;
        }
        let flags = ((block + v.thread_flags) as *const u32).read_unaligned();
        let index = ((base + v.index[usize::from(flags & v.thread_mask != 0)]) as *const i32).read_volatile();
        if !(0..16).contains(&index) {
            return None;
        }
        let record = base + v.table + index as usize * v.record;
        let matrix = ((record + v.camera) as *const [[f32; 4]; 4]).read_volatile();
        let [near, far, fov_degrees, aspect] = ((record + v.perspective) as *const [f32; 4]).read_volatile();
        Some(larp_hle::dlssfg::Camera { matrix, near, far, fov_degrees, aspect })
    }
}

/// Gives frame generation the title's camera, if this build's viewport
/// records are known; false if not. Call before the title runs.
pub fn camera_source(blake3_hex: &str, base: usize) -> bool {
    let Some(viewports) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.viewports) else {
        return false;
    };
    let Some(tls_index) = larp_loader::title_tls_index() else {
        return false;
    };
    let _ = VIEWPORTS.set((viewports, base, tls_index));
    larp_hle::dlssfg::set_camera_source(camera);
    true
}

/// The FidelityFX object's render size as it was.
static FSR_RENDER_SIZE: AtomicUsize = AtomicUsize::new(0);

/// The frame reset's callback that sets the sizes, as it was.
static RESET_SIZES: AtomicUsize = AtomicUsize::new(0);

/// In place of `frame_reset_cb_output_render_size()`: what the settings ask
/// of the upscaler is taken (`larp_gpu::dlss` `resetting`), then the function
/// itself, which asks the upscaler's pick and render size, as does every
/// callback of the reset after it.
extern "system" fn reset_sizes() {
    larp_hle::dlss::resetting();
    // SAFETY: what the detour stored before this could be reached: the
    // function as it was, which takes nothing and returns nothing.
    let original: extern "system" fn() = unsafe { std::mem::transmute(RESET_SIZES.load(Ordering::Acquire)) };
    original()
}

/// In place of `frame_upscaler_fsr_render_size`: the function itself, then
/// a render size of ours over its results. On a device that is not a
/// Series S the function gives the output size, which no state of the
/// title's own renders at (its own upscaler renders at 0.6667 of the output
/// on both consoles, its Series S branch here too).
/// Host sizes follow `larp_gpu::dlss::render_size`. Leave both results and
/// the return value alone when the title handles upscaling.
/// Series S DLAA is gated on the confirmed render pools and output above.
/// A break at +0x2219650 can also happen at lower scales (issue #485).
extern "system" fn fsr_render_size(fsr: usize, width: *mut i32, height: *mut i32, out_width: i32, out_height: i32) -> i32 {
    type Original = extern "system" fn(usize, *mut i32, *mut i32, i32, i32) -> i32;
    // SAFETY: what the detour stored before this could be reached: the
    // function as it was.
    let original: Original = unsafe { std::mem::transmute(FSR_RENDER_SIZE.load(Ordering::Acquire)) };
    let result = original(fsr, width, height, out_width, out_height);
    if !larp_hle::dlss::answers() {
        return result;
    }
    let (w, h) = larp_hle::dlss::render_size(out_width, out_height);
    // SAFETY: the two results the title's function has just written.
    unsafe {
        width.write(w);
        height.write(h);
    }
    h
}

#[test]
fn taau_keeps_the_original_render_size_and_return_value() {
    extern "system" fn original(_: usize, width: *mut i32, height: *mut i32, _: i32, _: i32) -> i32 {
        // SAFETY: the test passes two live, distinct integers.
        unsafe {
            width.write(1280);
            height.write(720);
        }
        42
    }
    let previous = FSR_RENDER_SIZE.swap(original as *const () as usize, Ordering::AcqRel);
    larp_hle::dlss::ask_upscaler(Some(larp_hle::dlss::OWN));
    larp_hle::dlss::ask_scale(Some(0.5));
    let (mut w, mut h) = (0, 0);
    let result = fsr_render_size(0, &mut w, &mut h, 1920, 1080);
    FSR_RENDER_SIZE.store(previous, Ordering::Release);
    larp_hle::dlss::ask_scale(None);
    larp_hle::dlss::ask_upscaler(None);
    assert_eq!((result, w, h), (42, 1280, 720));
}

/// Detours the title's upscaler pick in the image at `base` so that the
/// FidelityFX path is taken (`LARP_UPSCALER`), and that path's render size;
/// false if not placed, which leaves the pick as it was. Call before the
/// title runs.
pub fn upscaler_mode(base: usize, mode: &larp_game::hooks::UpscalerMode) -> bool {
    UPSCALER_CAPS.store(base + mode.caps, Ordering::Relaxed);
    // The render size first: the path is not taken without it.
    let f = &mode.render_size;
    let entry = fsr_render_size as *const () as usize;
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`, and no title code runs yet.
    match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, entry, &FSR_RENDER_SIZE) } {
        Ok(()) => tracing::debug!(
            "hook: frame_upscaler_fsr_render_size at title+{:#x} (LARP_UPSCALER): the settings' part of the output size",
            f.rva
        ),
        Err(e) => {
            println!("dlss           not used: frame_upscaler_fsr_render_size at title+{:#x} not placed: {e}", f.rva);
            larp_hle::dlss::not_used("a hook of the title's upscaler was not placed");
            return false;
        }
    }
    let f = &mode.pick;
    let entry = upscaler_mode_picked as *const () as usize;
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`, and no title code runs yet.
    match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, entry, &PICK_MODE) } {
        Ok(()) => {
            tracing::debug!(
                "hook: frame_upscaler_pick_mode at title+{:#x} (LARP_UPSCALER): the FidelityFX path, answered by DLSS or FSR",
                f.rva
            );
            // The frame reset last: a change of the settings while the
            // title runs needs it, the start does not.
            let f = &mode.reset_sizes;
            let entry = reset_sizes as *const () as usize;
            // SAFETY: as above.
            match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, entry, &RESET_SIZES) } {
                Ok(()) => {
                    larp_hle::dlss::reset_hooked(base + mode.reset_request);
                    tracing::debug!(
                        "hook: frame_reset_cb_output_render_size at title+{:#x} (LARP_UPSCALER): the settings' \
                         upscaler and render size taken at the title's frame reset",
                        f.rva
                    );
                }
                Err(e) => tracing::warn!(
                    "upscaler: frame_reset_cb_output_render_size at title+{:#x} not placed: {e}; a change of upscaler \
                     or its render size waits for the next start",
                    f.rva
                ),
            }
            true
        }
        Err(e) => {
            println!("dlss           not used: frame_upscaler_pick_mode at title+{:#x} not placed: {e}", f.rva);
            larp_hle::dlss::not_used("a hook of the title's upscaler was not placed");
            false
        }
    }
}

/// Detours `frame_upscaler_pick_mode` alone when neither DLSS nor FSR is
/// active, so Series S (`FFX_FSR4`) falls back cleanly to the title's native
/// TAAU (6).
pub fn upscaler_fallback(base: usize, mode: &larp_game::hooks::UpscalerMode) {
    UPSCALER_CAPS.store(base + mode.caps, Ordering::Relaxed);
    let f = &mode.pick;
    let entry = upscaler_mode_picked as *const () as usize;
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`, and no title code runs yet.
    match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, entry, &PICK_MODE) } {
        Ok(()) => tracing::debug!(
            "hook: frame_upscaler_pick_mode at title+{:#x} (Series S TAAU fallback)",
            f.rva
        ),
        Err(e) => tracing::warn!(
            "upscaler: frame_upscaler_pick_mode at title+{:#x} not placed: {e}",
            f.rva
        ),
    }
}

/// `xmem_alloc_wc_256_or_break` and `xmem_free_bvh` as they were.
static BVH_ALLOC: AtomicUsize = AtomicUsize::new(0);
static BVH_FREE: AtomicUsize = AtomicUsize::new(0);

/// In place of `xmem_alloc_wc_256_or_break(size)`: a host buffer's card address
/// (`larp_gpu::bvh::structure_block`), or what the function as it was makes, a block of the
/// write-combined heap.
extern "system" fn bvh_alloc(size: u64) -> u64 {
    larp_hle::bvh::structure_block(size, |size| {
        // SAFETY: the function as it was, which takes the size and returns the address.
        let original: extern "system" fn(u64) -> u64 =
            unsafe { std::mem::transmute(BVH_ALLOC.load(Ordering::Acquire)) };
        original(size)
    })
}

/// In place of `xmem_free_bvh(memory)`: the layer ends what it holds at the address
/// (`larp_gpu::bvh::structure_freed`), then the function as it was gives the memory back
/// unless it was a buffer of the layer's. The function returns nothing (it ends in jumps to
/// the two frees, or returns what a test left in `rax`; the callers read in the database call
/// it for nothing back), so 0 stands for it when it does not run.
extern "system" fn bvh_freed(memory: u64) -> u64 {
    if !larp_hle::bvh::structure_freed(memory) {
        return 0;
    }
    // SAFETY: the function as it was, which takes the address; its `rax` is passed back.
    let original: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(BVH_FREE.load(Ordering::Acquire)) };
    original(memory)
}

/// Detours `xmem_alloc_wc_256_or_break` and `xmem_free_bvh` in the image at `base`, both or
/// neither (both entries compared first), and gives `larp_gpu::bvh` the structure arena's
/// global and the allocation-failure counts. True when both are in place: only then may the
/// builder's imports be hooked (`run.rs` `bvh_builder`), so that the title's structure memory
/// is the layer's buffers exactly when the layer builds the title's structures. Until the
/// imports are hooked the detours run the functions as they were. Call before the title runs.
pub fn bvh_memory(blake3_hex: &str, base: usize) -> bool {
    let hooks = larp_game::hooks::hooks(blake3_hex);
    let (Some(alloc), Some(free), Some(arena)) =
        (hooks.and_then(|h| h.bvh_alloc), hooks.and_then(|h| h.bvh_free), hooks.and_then(|h| h.bvh_arena))
    else {
        tracing::warn!("hook: none for this build (xmem_alloc_wc_256_or_break, xmem_free_bvh, g_mem_bvh_arena_q)");
        return false;
    };
    // SAFETY: the image is mapped at `base`; each entry's bytes are read.
    let differs = [("xmem_alloc_wc_256_or_break", alloc), ("xmem_free_bvh", free)]
        .into_iter()
        .find(|(_, f)| unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) } != f.entry);
    if let Some((name, f)) = differs {
        tracing::warn!("hook: {name} at title+{:#x} is not the code the table names", f.rva);
        return false;
    }
    larp_hle::bvh::arena_at(base + arena, hooks.and_then(|h| h.bvh_alloc_fail).map(|rva| base + rva));
    let placed = [
        ("xmem_alloc_wc_256_or_break", alloc, bvh_alloc as *const () as usize, &BVH_ALLOC),
        ("xmem_free_bvh", free, bvh_freed as *const () as usize, &BVH_FREE),
    ];
    for (name, f, hook, original) in placed {
        // SAFETY: the table is for this exact image (its hash), mapped at `base`, its entry
        // compared above, and no title code runs yet. A detour placed before the other fails
        // runs the function as it was until the imports are hooked, which they then are not.
        match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (host ray tracing)", f.rva),
            Err(e) => {
                tracing::warn!("hook: {name} at title+{:#x} not placed: {e}", f.rva);
                return false;
            }
        }
    }
    true
}

/// `desc_view_pool_free` as it was.
static VIEW_POOL_FREE: AtomicUsize = AtomicUsize::new(0);

/// In place of `desc_view_pool_free(slot)`: the layer is told that the
/// slot is no texture's any more; the slot's record is made to read as no
/// view and the slot is held back from the title's pool until no list in
/// flight can name it, when the function as it was pushes it
/// (`larp_gpu::slotfree`); then the layer is told that the slot holds no
/// view (`larp_gpu::descriptor`). The function's `rax` was its
/// compare-and-exchange's leftover, which no caller reads:
/// `desc_view_free_slot` and `gbuf_release_parts` return nothing, and
/// `desc_view_free_slot_nocheck` leaves `rax` as it came when the view has
/// no slot.
extern "system" fn view_pool_freed(slot: u64) -> u64 {
    larp_hle::view_slot_freeing(slot);
    larp_hle::slotfree::defer(slot);
    larp_hle::view_slot_freed(slot);
    0
}

/// Detours `desc_view_pool_free` in the image at `base`, if it is a build
/// we have it for: a view slot the title frees is told to the layer, which
/// no device call does. Call before the title runs.
pub fn view_pool_free(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "a freed view slot is found by the sweep of the buffer views picked by index";
    let Some(f) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.view_pool_free) else {
        tracing::warn!("hook: none for this build (desc_view_pool_free): {WITHOUT}");
        return;
    };
    // SAFETY: the table is for this exact image (its hash), mapped at `base`, and no title
    // code runs yet.
    match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, view_pool_freed as *const () as usize, &VIEW_POOL_FREE) } {
        Ok(()) => {
            larp_hle::slotfree::placed(VIEW_POOL_FREE.load(Ordering::Acquire));
            tracing::debug!("hook: desc_view_pool_free at title+{:#x} (freed view slots, held back from the pool)", f.rva);
        }
        Err(e) => tracing::warn!("hook: desc_view_pool_free at title+{:#x} not placed: {e}; {WITHOUT}", f.rva),
    }
}

/// In place of `tex_stream_band_from_thresholds(d2, thresholds, n, scale)`:
/// the title's band (`larp_game::hooks` `Hooks::stream_band` has its
/// rule), less the levels the texture detail or the streaming pressure asks
/// for (`larp_hle::cardmem::band_drop`), at least 0.
///
/// The title asks for a texture's levels by band, one mip level a band, 3
/// the finest, from its distance against thresholds four times apart (two
/// times in distance). So every band less k is every streamed texture asked
/// for k levels coarser at every distance: the finest k levels of those
/// near the camera, and as far out as their bands reach. Scaling the
/// thresholds instead (the title's free-memory scale, the view's scale
/// terms) moves the bands outward but leaves the nearest textures whole, and
/// misses paths that build thresholds without that term or shrinks the
/// range of entities streamed at all. The title drops the
/// levels through its own jobs and sets its own views; a texture whose
/// class has fewer levels is capped by the title after this, as before.
///
/// A narrow field of view (Photo Mode zoom, a scope) can reach this only
/// through `scale`, which carries the view's terms: a smaller product puts
/// far textures in finer bands, so a fast zoom can ask for many levels at once.
/// That is what the picture needs, so the band is left as the title chose
/// it ([`title_band`]) and no zoom is clamped here. The throttle is the
/// streaming pressure (`larp_hle::cardmem` `Pressure`), stepped once a frame
/// with hysteresis from the card's use: when a burst fills the card it takes
/// levels off the far bands first and the near ones last, then gives them
/// back as the card calms, so normal play, where it stays at 0, is unchanged.
/// A rate limit in this leaf (every band the title chooses goes through it)
/// would cost every streamed texture a shared write and could not tell a
/// zoom from a fast drive. A non-finite scale is not above any threshold,
/// so it gives the coarsest band, as the title's own compare does.
extern "system" fn stream_band(d2: f32, thresholds: *const f32, n: u32, scale: f32) -> u32 {
    // With none the title reads nothing (the pointer need not be one).
    let thresholds = if n == 0 {
        &[][..]
    } else {
        // SAFETY: the title's `n` thresholds, as the function it replaces
        // reads them.
        unsafe { std::slice::from_raw_parts(thresholds, n as usize) }
    };
    let band = title_band(d2, thresholds, scale);
    // The player's texture detail, or the streaming pressure's thinning by
    // distance where that asks for more (`larp_hle::cardmem::band_drop`).
    band.saturating_sub(larp_hle::cardmem::band_drop(band))
}

/// The title's own band for a texture `d2` (squared distance) away
/// (`larp_game::hooks` `Hooks::stream_band`): the first threshold above
/// `d2 * scale`, an unordered compare not above, through {3, 2, 1, 0, ...}.
fn title_band(d2: f32, thresholds: &[f32], scale: f32) -> u32 {
    let x = d2 * scale;
    // Every index from three onward maps to band zero, even for unordered inputs.
    let thresholds = &thresholds[..thresholds.len().min(3)];
    let i = thresholds.iter().position(|&t| t > x).unwrap_or(thresholds.len());
    3 - i as u32
}

/// Replaces the title's band choice of streamed textures in the image at
/// `base` ([`stream_band`]), if it is a build we have it for: the texture
/// detail of the menu then takes effect. Call before the title runs.
pub fn stream_band_choice(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "the texture detail option does nothing";
    let Some(f) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.stream_band) else {
        tracing::warn!("hook: none for this build (tex_stream_band_from_thresholds): {WITHOUT}");
        return;
    };
    // SAFETY: the table is for this exact image (its hash), mapped at `base`, its entry compared by
    // the call; the replacement has the function's signature and no title code runs yet.
    match unsafe { larp_loader::replace(base + f.rva, f.entry, stream_band as *const () as usize) } {
        Ok(()) => {
            larp_hle::cardmem::texture_drop_placed();
            tracing::debug!("hook: tex_stream_band_from_thresholds at title+{:#x} replaced (texture detail)", f.rva);
        }
        Err(e) => tracing::warn!("hook: tex_stream_band_from_thresholds at title+{:#x} not replaced: {e}; {WITHOUT}", f.rva),
    }
}

/// `frame_settings_mgr_apply` and `frame_settings_mgr_update` as they were.
static SETTINGS_APPLY: AtomicUsize = AtomicUsize::new(0);
#[cfg(feature = "diagnostics")]
static SETTINGS_UPDATE: AtomicUsize = AtomicUsize::new(0);
/// `frame_settings_mgr_needs_update` as it was.
static SETTINGS_ASK: AtomicUsize = AtomicUsize::new(0);

/// In place of `frame_settings_mgr_apply(manager, settings, flag)`: the
/// layer's settings go into the block (`larp_hle::settings`), then the
/// function applies it. Every reader of the settings reads them from the
/// block this makes current.
extern "system" fn settings_applied(manager: usize, settings: usize, flag: u32) -> u64 {
    // SAFETY: the title's settings block, 0x6F8 bytes, which it is about to
    // read whole on this thread.
    unsafe { larp_hle::settings::applying(settings as *mut u8) };
    // SAFETY: the function as it was, with its own arguments.
    let original: extern "system" fn(usize, usize, u32) -> u64 =
        unsafe { std::mem::transmute(SETTINGS_APPLY.load(Ordering::Acquire)) };
    original(manager, settings, flag)
}

/// In place of `frame_settings_mgr_update(manager)`, in a diagnostics
/// build: counted (`larp_hle::settings`). The function takes its one
/// argument in rcx and returns in al.
#[cfg(feature = "diagnostics")]
extern "system" fn settings_updated(manager: usize) -> u64 {
    // SAFETY: the title's settings manager.
    unsafe { larp_hle::settings::updating(manager) };
    // SAFETY: the function as it was, with its argument.
    let original: extern "system" fn(usize) -> u64 = unsafe { std::mem::transmute(SETTINGS_UPDATE.load(Ordering::Acquire)) };
    original(manager)
}

/// In place of `frame_settings_mgr_needs_update(manager)`, the condition
/// of the update's node: a change of the layer's settings that takes
/// effect in this run goes to the manager's set first
/// (`larp_hle::settings::asking`), then the condition answers with what
/// the set left pending. One argument in rcx; `al` returned.
extern "system" fn settings_asked(manager: usize) -> u64 {
    // SAFETY: the title's settings manager, at the entry of its update's
    // condition.
    unsafe { larp_hle::settings::asking(manager) };
    // SAFETY: the function as it was, with its argument.
    let original: extern "system" fn(usize) -> u64 = unsafe { std::mem::transmute(SETTINGS_ASK.load(Ordering::Acquire)) };
    original(manager)
}

/// `pass_rain_collision_render_prepare_q` as it was.
static RAIN_PREPARE: AtomicUsize = AtomicUsize::new(0);

/// In place of `pass_rain_collision_render_prepare_q(phase)`: the function
/// copies the phase's view for its depth draws, then the layer copies the
/// height range that goes with that view (`larp_hle::rainrange`).
extern "system" fn rain_collision_prepared(phase: usize) -> u64 {
    // SAFETY: the function as it was, with its own argument.
    let original: extern "system" fn(usize) -> u64 = unsafe { std::mem::transmute(RAIN_PREPARE.load(Ordering::Acquire)) };
    let result = original(phase);
    // SAFETY: the rain collision phase object, whose prepare this is.
    unsafe { larp_hle::rainrange::prepared(phase) };
    result
}

/// In place of `pass_rain_collision_phase_get()` at the height map build's
/// two calls: the load after each reads the copy's top or bottom.
extern "system" fn rain_height_range_read() -> usize {
    larp_hle::rainrange::read()
}

/// Detours the rain collision phase's prepare and retargets the height
/// map build's two reads of the phase's height range in the image at
/// `base`, if it is a build we have them for: the build then turns a
/// frame's depth into heights with the range that depth was drawn with,
/// not with what the next tick has made of it (`larp_hle::rainrange`).
/// Call before the title runs.
pub fn rain_height_range(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "the height map's build reads the range as the tick leaves it (heights off for a frame when it changes)";
    let Some(r) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.rain_height_range.as_ref()) else {
        tracing::warn!("hook: none for this build (rain height range): {WITHOUT}");
        return;
    };
    for site in &r.reads {
        // SAFETY: the table is for this exact image (its hash), mapped at `base`.
        if unsafe { std::slice::from_raw_parts((base + site.rva) as *const u8, 5) } != site.bytes {
            tracing::warn!("hook: the height map build's call at title+{:#x} is not the code the table names: {WITHOUT}", site.rva);
            return;
        }
    }
    larp_hle::rainrange::hooked(r);
    let f = &r.prepare;
    // SAFETY: the table is for this exact image (its hash), mapped at `base`, and no title
    // code runs yet.
    match unsafe {
        larp_loader::detour(base + f.rva, f.entry, f.rip_relative, rain_collision_prepared as *const () as usize, &RAIN_PREPARE)
    } {
        Ok(()) => tracing::debug!("hook: pass_rain_collision_render_prepare_q at title+{:#x} (the height range copied with the view)", f.rva),
        Err(e) => {
            tracing::warn!("hook: pass_rain_collision_render_prepare_q at title+{:#x} not placed: {e}; {WITHOUT}", f.rva);
            return;
        }
    }
    for site in &r.reads {
        // SAFETY: a direct call of this exact image, compared above; the hook has the called
        // function's signature; no title code runs yet.
        match unsafe { larp_loader::call_site(base + site.rva, &site.bytes, rain_height_range_read as *const () as usize) } {
            Ok(()) => tracing::debug!("hook: the height map build's call at title+{:#x} reads the copied height range", site.rva),
            Err(e) => panic!(
                "the height map build's call at title+{:#x} not changed after it was compared: {e}; its two reads would \
                 be of different ranges",
                site.rva
            ),
        }
    }
}

/// Detours the title's settings apply and its settings manager's update
/// in the image at `base`, if it is a build we have them for: the layer's
/// settings (the settings file and the menu, `larp_hle::settings`,
/// among them the frame-rate cap of `LARP_FRAME_RATE`) reach the title
/// at its own points. Call before the title runs, after the settings are
/// loaded.
pub fn settings(blake3_hex: &str, base: usize) {
    let Some(m) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.settings.as_ref()) else {
        tracing::warn!("hook: none for this build (frame_settings_mgr_apply): the title's settings are not changed");
        return;
    };
    if blake3_hex.eq_ignore_ascii_case(RETAIL_BUILD) {
        // SAFETY: an aligned `u32` in the data of this exact image (its
        // hash), mapped at `base` for good.
        unsafe { larp_gpu::hdr::title_white_at(base + INTERFACE_WHITE) };
    }
    let f = &m.apply;
    // SAFETY: the table is for this exact image (its hash), mapped at `base`, and no title
    // code runs yet.
    match unsafe {
        larp_loader::detour(base + f.rva, f.entry, f.rip_relative, settings_applied as *const () as usize, &SETTINGS_APPLY)
    } {
        Ok(()) => tracing::debug!("hook: frame_settings_mgr_apply at title+{:#x} (settings)", f.rva),
        Err(e) => {
            tracing::warn!("settings: frame_settings_mgr_apply at title+{:#x} not placed: {e}; the title's settings are not changed", f.rva);
            return;
        }
    }
    let f = &m.needs_update;
    // SAFETY: as above.
    let live = match unsafe {
        larp_loader::detour(base + f.rva, f.entry, f.rip_relative, settings_asked as *const () as usize, &SETTINGS_ASK)
    } {
        Ok(()) => {
            tracing::debug!("hook: frame_settings_mgr_needs_update at title+{:#x} (settings changed while the title runs)", f.rva);
            true
        }
        Err(e) => {
            tracing::warn!("settings: frame_settings_mgr_needs_update at title+{:#x} not placed: {e}; every change waits for the next start", f.rva);
            false
        }
    };
    #[cfg(feature = "diagnostics")]
    {
        let f = &m.update;
        // SAFETY: as above.
        match unsafe {
            larp_loader::detour(base + f.rva, f.entry, f.rip_relative, settings_updated as *const () as usize, &SETTINGS_UPDATE)
        } {
            Ok(()) => tracing::debug!("hook: frame_settings_mgr_update at title+{:#x} (counted)", f.rva),
            Err(e) => tracing::debug!("settings: frame_settings_mgr_update at title+{:#x} not placed: {e}; its calls are not counted", f.rva),
        }
    }
    larp_hle::settings::hooked(m, live);
    // The distance objects are drawn at is held only where the settings are asked for, once a
    // frame.
    if live && let Some(at) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.lod_scale) {
        larp_hle::settings::lod_scale_at(base + at);
    }
}

/// Leaves out the darker vignette when aiming or moving fast in the image at `base` when the
/// `aim_vignette` option asks (`larp_game::hooks::AimVignette`), if it is a build we have it
/// for: the `jne rel8` ahead of each of the exposure spot meter's two blocks becomes a
/// `jmp rel8`. Both guards are compared before either is written. Call before the title runs.
///
/// From Darner's vi_patch (crates/darner-loader/src/vi_patch.rs, GPL-3.0, TrustNo1,
/// git.gtahub.st/trustno1/Darner, release v2026.12.04.01), one of ZiZc3's VI-Patch effects.
pub fn aim_vignette(blake3_hex: &str, base: usize) {
    use larp_game::settings::ScreenEffect;
    if larp_hle::settings::screen_effect_kept(ScreenEffect::AimVignette) {
        return;
    }
    let Some(p) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.aim_vignette.as_ref()) else {
        tracing::warn!("hook: none for this build (aim and speed vignette): the aim_vignette option does nothing");
        return;
    };
    for (rva, bytes) in p.guards {
        // SAFETY: the table is for this exact image (its hash), mapped at `base`; a read of
        // its code.
        let found = unsafe { std::slice::from_raw_parts((base + rva) as *const u8, bytes.len()) };
        if found != bytes {
            tracing::warn!(
                "hook: aim and speed vignette not left out: title+{rva:#x} is {found:02x?}, expected {bytes:02x?}"
            );
            return;
        }
    }
    let [aim, fast] = p.jumps();
    let [(_, a), (_, f)] = p.guards;
    let jne = |g: &[u8]| [g[g.len() - 2], g[g.len() - 1]];
    let jmp = |g: &[u8]| [0xEB, g[g.len() - 1]];
    // SAFETY: the table is for this exact image (its hash), mapped at `base`, both guards
    // compared above, and no title code runs yet; each write is a whole `jne rel8` made a
    // `jmp rel8` with the same displacement, and the second's failure puts the first back.
    let done = unsafe {
        larp_loader::patch(base + aim, &jne(a), &jmp(a)).and_then(|()| {
            larp_loader::patch(base + fast, &jne(f), &jmp(f)).inspect_err(|_| {
                let _ = larp_loader::patch(base + aim, &jmp(a), &jne(a));
            })
        })
    };
    match done {
        Ok(()) => tracing::info!(
            "hook: aim and speed vignette left out (aim_vignette): jne -> jmp at title+{aim:#x} and title+{fast:#x}"
        ),
        Err(e) => tracing::warn!("hook: aim and speed vignette not left out: {e}"),
    }
}

/// The title's camera selector as it was, the accessor of the object that
/// holds the view mode, and the mode's offset in it
/// (`larp_game::hooks::FirstPerson`).
static FIRST_PERSON_SELECT: AtomicUsize = AtomicUsize::new(0);
static FIRST_PERSON_STATE: AtomicUsize = AtomicUsize::new(0);
static FIRST_PERSON_MODE_AT: AtomicUsize = AtomicUsize::new(0);

/// At the entry of the title's camera selector, on its camera thread: the
/// view mode is held at first person or given back
/// (`larp_hle::firstperson`).
extern "C" fn first_person_selecting() {
    // SAFETY: the title's own accessor, which takes no arguments, called on the camera thread
    // as the title calls it.
    let state = unsafe { std::mem::transmute::<usize, extern "C" fn() -> usize>(FIRST_PERSON_STATE.load(Ordering::Acquire)) }();
    if state != 0 {
        // SAFETY: the live object whose view mode the title's own test reads.
        unsafe { larp_hle::firstperson::selecting((state + FIRST_PERSON_MODE_AT.load(Ordering::Acquire)) as *mut u32) };
    }
}

/// In place of the camera selector, whose arguments are not known: the
/// flags and every register a caller may pass something in are kept over
/// [`first_person_selecting`] (called with its shadow space, the stack on
/// 16 bytes), then the selector as it was runs with them.
#[unsafe(naked)]
extern "C" fn first_person_select() {
    core::arch::naked_asm!(
        "pushfq",
        "push rax",
        "push rcx",
        "push rdx",
        "push r8",
        "push r9",
        "push r10",
        "push r11",
        "sub rsp, 0x88",
        "movups [rsp + 0x20], xmm0",
        "movups [rsp + 0x30], xmm1",
        "movups [rsp + 0x40], xmm2",
        "movups [rsp + 0x50], xmm3",
        "movups [rsp + 0x60], xmm4",
        "movups [rsp + 0x70], xmm5",
        "call {selecting}",
        "movups xmm0, [rsp + 0x20]",
        "movups xmm1, [rsp + 0x30]",
        "movups xmm2, [rsp + 0x40]",
        "movups xmm3, [rsp + 0x50]",
        "movups xmm4, [rsp + 0x60]",
        "movups xmm5, [rsp + 0x70]",
        "add rsp, 0x88",
        "pop r11",
        "pop r10",
        "pop r9",
        "pop r8",
        "pop rdx",
        "pop rcx",
        "pop rax",
        "popfq",
        "jmp qword ptr [rip + {original}]",
        selecting = sym first_person_selecting,
        original = sym FIRST_PERSON_SELECT,
    )
}

/// Detours the title's camera selector in the image at `base`, if it is a
/// build we have it for: the `first_person` option (the settings file, the
/// menu's row, F7) then switches the title's first-person view. Call
/// before the title runs.
pub fn first_person(blake3_hex: &str, base: usize) {
    let Some(p) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.first_person.as_ref()) else {
        tracing::warn!("hook: none for this build (camera selector): the first-person option does nothing");
        return;
    };
    FIRST_PERSON_STATE.store(base + p.view_state, Ordering::Release);
    FIRST_PERSON_MODE_AT.store(p.view_mode_at, Ordering::Release);
    let f = &p.select;
    // SAFETY: the table is for this exact image (its hash), mapped at `base`, and no title
    // code runs yet; the hook keeps the selector's registers and stack.
    match unsafe {
        larp_loader::detour(base + f.rva, f.entry, f.rip_relative, first_person_select as *const () as usize, &FIRST_PERSON_SELECT)
    } {
        Ok(()) => {
            tracing::debug!("hook: the camera selector at title+{:#x} (first-person view, F7 or the menu)", f.rva);
            // SAFETY: same idle, hash-identified image as the selector above.
            unsafe { crate::first_person_fov::install(blake3_hex, base) };
        }
        Err(e) => tracing::warn!("hook: the camera selector at title+{:#x} not placed: {e}; the first-person option does nothing", f.rva),
    }
}

/// From SAS CNF LARP LAUNCHER 1.4.2 (SASKOMANDO, GPL-3.0, 3c3ed03; via larpcity/larp #3362):
/// removes the title's limit on the camera's turn between two frames, which
/// made the motion vectors of fast turns far too short (`LARP_TURN_LIMIT=1`
/// leaves the clamp in place). Call before the title runs.
pub fn turn_limit(blake3_hex: &str, base: usize) {
    let Some(l) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.turn_limit) else {
        tracing::warn!("hook: none for this build (turn limit): the motion vectors of fast turns stay short");
        return;
    };
    if larp_core::switch::on("LARP_TURN_LIMIT") {
        tracing::info!("hook: the title's limit on the camera's turn between frames is left (LARP_TURN_LIMIT)");
        return;
    }
    // SAFETY: the table is for this exact image (its hash), mapped at `base`, and no title
    // code runs yet; the bytes are checked before they are changed.
    match unsafe { larp_loader::patch(base + l.rva, l.old, l.new) } {
        Ok(()) => tracing::info!("hook: motion vectors follow the camera through fast turns (title+{:#x})", l.rva),
        Err(e) => tracing::warn!(
            "hook: the turn limit at title+{:#x} not patched: {e}; the motion vectors of fast turns stay short",
            l.rva
        ),
    }
}

/// The sun's shadows get all four of their layers, to 160 metres, where the console's profile allows three and what is further than 40
/// stands in the sun: for a host where rays find nothing (with rays, which can trace them instead, the profile's number stays), as the
/// player has it (`sun_shadow_layers`). From Darner (`engine/small.rs` at 738fa445, GPL-3.0-or-later). Call before the title runs.
pub fn sun_shadow_layers(blake3_hex: &str, base: usize) {
    if !larp_gpu::estimate::rays_find_nothing() {
        return;
    }
    if !larp_hle::settings::sun_shadow_layers() {
        tracing::info!("hook: the sun's shadows keep the profile's layers (sun_shadow_layers = off)");
        return;
    }
    let Some(l) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.sun_shadow_layers) else {
        tracing::warn!("hook: none for this build (sun shadow layers): the sun's shadows end where the profile has them");
        return;
    };
    // SAFETY: the table is for this exact image (its hash), mapped at `base`, and no title
    // code runs yet; the bytes are checked before they are changed.
    match unsafe { larp_loader::patch(base + l.rva, l.old, l.new) } {
        Ok(()) => tracing::info!("hook: the sun's shadows have all their layers (title+{:#x})", l.rva),
        Err(e) => tracing::warn!("hook: the sun's shadow layers at title+{:#x} not patched: {e}; they end where the profile has them", l.rva),
    }
}

/// Mip streaming's decisions as they were. Eligibility is shared with the
/// adaptive limits hook. Diagnostics also follow add entry, lower caps,
/// records' expiry, handle release, record init, owner band (the swap-in's
/// count is taken by its replacement, `crate::mips`).
static MIP_COUNTS: [AtomicUsize; 7] = [const { AtomicUsize::new(0) }; 7];

/// # Safety
/// Slot `i` of [`MIP_COUNTS`] holds the function as it was, of type `F`.
unsafe fn mip_original<F: Copy>(i: usize) -> F {
    let at = MIP_COUNTS[i].load(Ordering::Acquire);
    // SAFETY: by the contract, a function pointer of type `F`.
    unsafe { std::mem::transmute_copy(&at) }
}

/// In place of `tex_mip_job_add_entry_q(job, texinfo, target, prio)`:
/// four register arguments, nothing read above its return address; `rax`
/// (0 added, 1 the job's pages, 2 its ring) passed back.
#[cfg(feature = "diagnostics")]
extern "system" fn mip_add_entry(job: u64, texinfo: u64, target: u64, prio: u64) -> u64 {
    use larp_hle::texevents::mips;
    // SAFETY: the function as it was (`mip_counts`).
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 = unsafe { mip_original(1) };
    let queued = mips::queued(texinfo as usize);
    let outcome = original(job, texinfo, target, prio);
    mips::asked(texinfo as usize, target as u8, queued, outcome as u32);
    outcome
}

/// In place of `tex_mip_request_eligible_q(class, slot, job, target,
/// force)`: the fifth argument is on the stack and is passed on there;
/// the result is al.
extern "system" fn mip_eligible(class: u32, slot: u16, job: *const u32, target: u8, force: u8) -> u8 {
    // SAFETY: the function as it was (`mip_counts`).
    let original: extern "system" fn(u32, u16, *const u32, u8, u8) -> u8 = unsafe { mip_original(0) };
    let local;
    let job = if force == 0 && let Some(scale) = larp_gpu::frame::mip_limits::scale() {
        // SAFETY: 0x20CF700 takes one job off the free list and zeros
        // these counters. Its owner fills it synchronously (0x1B2C36..
        // 0x1B2C7B) before submission at 0x1B2C83. The only eligibility
        // call (0x4F9A4C8) precedes the add-entry call (0x4F9A598) that
        // updates the counters. The verified leaf reads just these
        // three words and never stores the pointer (MipCounts::eligible).
        // Only this invocation's stack copy changes. The original code
        // still reads its own limits, and add-entry gets the real job.
        local = unsafe { eligibility_job(job, |n| scale.count(n)) };
        local.as_ptr()
    } else {
        job
    };
    let result = original(class, slot, job, target, force);
    #[cfg(feature = "diagnostics")]
    larp_hle::texevents::mips::eligible(class, slot, job as usize, target, force != 0, result != 0);
    result
}

/// # Safety
/// The three counters of the job being filled are initialized and readable
/// by the calling thread. No other job bytes need to be initialized.
unsafe fn eligibility_job(job: *const u32, count: impl Fn(u32) -> u32) -> [u32; 0x94 / 4] {
    const ENTRIES: usize = 0x70 / 4;
    const PAGES: usize = 0x74 / 4;
    const FRESH: usize = 0x90 / 4;
    let mut local = [0; 0x94 / 4];
    // SAFETY: only the fields named in the contract, never job padding.
    unsafe {
        local[FRESH] = count(job.add(FRESH).read_unaligned());
        local[ENTRIES] = count(job.add(ENTRIES).read_unaligned());
        local[PAGES] = job.add(PAGES).read_unaligned();
    }
    local
}

#[test]
fn eligibility_job_only_transforms_the_two_request_counts() {
    let mut job = [0xdead_beef; 0x94 / 4];
    job[0x70 / 4] = 1536;
    job[0x74 / 4] = 1025;
    job[0x90 / 4] = 381;
    let before = job;
    // SAFETY: the fixture owns all three counters for the duration of the call.
    let local = unsafe { eligibility_job(job.as_ptr(), |n| n / 3) };
    assert_eq!(job, before);
    let mut expected = [0; 0x94 / 4];
    expected[0x70 / 4] = 512;
    expected[0x74 / 4] = 1025;
    expected[0x90 / 4] = 127;
    assert_eq!(local, expected);
}

/// In place of `tex_stream_budget_lower_caps(&saved, shortfall, lo, hi)`.
#[cfg(feature = "diagnostics")]
extern "system" fn mip_lower_caps(saved: u64, shortfall: u64, lo: u64, hi: u64) -> u64 {
    // SAFETY: the function as it was (`mip_counts`).
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 = unsafe { mip_original(2) };
    let read = || {
        if saved == 0 {
            return 0;
        }
        // SAFETY: the title's i64 the function adds to, alive through its call.
        unsafe { (saved as *const i64).read_unaligned() }
    };
    let before = read();
    let result = original(saved, shortfall, lo, hi);
    larp_hle::texevents::mips::lowered(shortfall as i64, read().wrapping_sub(before));
    result
}

/// In place of `tex_stream_records_expire_q(map)`: the thread marked while
/// it runs.
#[cfg(feature = "diagnostics")]
extern "system" fn mip_expire(map: u64) -> u64 {
    // SAFETY: the function as it was (`mip_counts`).
    let original: extern "system" fn(u64) -> u64 = unsafe { mip_original(3) };
    larp_hle::texevents::mips::expiring(true);
    let result = original(map);
    larp_hle::texevents::mips::expiring(false);
    result
}

/// In place of `tex_stream_handle_release(&handle)`: a live handle counted
/// before the call (which clears it).
#[cfg(feature = "diagnostics")]
extern "system" fn mip_release(handle: u64) -> u64 {
    // SAFETY: the function as it was (`mip_counts`).
    let original: extern "system" fn(u64) -> u64 = unsafe { mip_original(4) };
    // SAFETY: the title's handle dword, alive through its own call.
    if handle != 0 && unsafe { (handle as *const u32).read_unaligned() } & 0x1FFF_FFFF != 0 {
        larp_hle::texevents::mips::released();
    }
    original(handle)
}

/// In place of `tex_stream_record_init_q`: seven arguments, the last three
/// on the stack (the sixth a float, passed on by its bits).
#[cfg(feature = "diagnostics")]
extern "system" fn mip_record_init(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64) -> u64 {
    // SAFETY: the function as it was (`mip_counts`).
    let original: extern "system" fn(u64, u64, u64, u64, u64, u64, u64) -> u64 = unsafe { mip_original(5) };
    larp_hle::texevents::mips::record_made();
    original(a, b, c, d, e, f, g)
}

/// In place of `tex_stream_owner_set_band(owner, band)`: the owner's band
/// (+13 bits 4-6) read before the call.
#[cfg(feature = "diagnostics")]
extern "system" fn mip_set_band(owner: u64, band: u64) -> u64 {
    // SAFETY: the function as it was (`mip_counts`).
    let original: extern "system" fn(u64, u64) -> u64 = unsafe { mip_original(6) };
    // SAFETY: the title's owner, alive through its own call.
    let old = if owner != 0 { (unsafe { (owner as *const u8).add(13).read() } >> 4) & 7 } else { 4 };
    larp_hle::texevents::mips::band_set(old, band as u8);
    original(owner, band)
}

/// Install one eligibility detour for adaptive limits and/or diagnostics.
/// Only diagnostics follow the other decisions. Call before the title runs.
pub fn mip_counts(blake3_hex: &str, base: usize) {
    let adaptive = std::env::var("LARP_ADAPTIVE_MIP_LIMITS").as_deref() == Ok("1")
        || larp_gpu::texture_policy::relax();
    if !adaptive && !cfg!(feature = "diagnostics") {
        return;
    }
    let Some(m) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.mip_counts) else {
        tracing::warn!("hook: no mip eligibility hook for this build, keeping native limits");
        return;
    };
    #[cfg(feature = "diagnostics")]
    larp_hle::texevents::mips::hooked(larp_hle::texevents::mips::Globals {
        slots: base + m.slots,
        classes: base + m.classes,
        limits: base + m.limits,
        starved: base + m.starved,
        pressure: base + m.pressure,
        reserve: base + m.reserve,
        used: base + m.used,
        budget: base + m.budget,
        step: base + m.step,
        view: base + m.view,
        scales: base + m.scales,
        mip_bias: base + m.mip_bias,
        motion: base + m.motion,
    });
    let eligible = ("tex_mip_request_eligible_q", &m.eligible, mip_eligible as *const () as usize);
    #[cfg(not(feature = "diagnostics"))]
    let detours = [eligible];
    #[cfg(feature = "diagnostics")]
    let detours = [
        eligible,
        ("tex_mip_job_add_entry_q", &m.add_entry, mip_add_entry as *const () as usize),
        ("tex_stream_budget_lower_caps", &m.lower_caps, mip_lower_caps as *const () as usize),
        ("tex_stream_records_expire_q", &m.expire, mip_expire as *const () as usize),
        ("tex_stream_handle_release", &m.release, mip_release as *const () as usize),
        ("tex_stream_record_init_q", &m.record_init, mip_record_init as *const () as usize),
        ("tex_stream_owner_set_band", &m.set_band, mip_set_band as *const () as usize),
    ];
    for (i, (name, f, hook)) in detours.into_iter().enumerate() {
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, and no title code runs yet.
        match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, &MIP_COUNTS[i]) } {
            Ok(()) if i == 0 && adaptive => {
                larp_gpu::frame::mip_limits::enable();
                tracing::info!("hook: adaptive mip limits enabled at title+{:#x}", f.rva);
            }
            Err(e) if i == 0 && adaptive => {
                tracing::warn!("hook: adaptive mip limits unavailable, keeping native limits: {e}");
            }
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (mip counts)", f.rva),
            Err(e) => tracing::debug!("hook: {name} at title+{:#x} not placed: {e} (mip counts)", f.rva),
        }
    }
}

/// `tex_bink_writeback_frame_planes` as it was, and where its player's
/// fields are (`larp_game::hooks::VideoPlanes`).
static WRITEBACK: AtomicUsize = AtomicUsize::new(0);
static VIDEO_FIELDS: [AtomicUsize; 9] = [const { AtomicUsize::new(0) }; 9];

/// In place of `tex_bink_writeback_frame_planes(player)`: the function
/// itself (it only writes cache lines back), then, as it decides, the
/// present planes of the set just decoded are told to the texture events
/// (`larp_gpu::texevents::video_written`) with their window-A pointers,
/// or why it did nothing. Wrapped: one argument in rcx, nothing read above
/// its return address; the other argument registers are passed on as they
/// come and `rax` is passed back.
extern "system" fn planes_written_back(player: u64, b: u64, c: u64, d: u64) -> u64 {
    use larp_hle::texevents::VideoSkip;
    // SAFETY: the function as it was.
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(WRITEBACK.load(Ordering::Acquire)) };
    let result = original(player, b, c, d);
    let field = |i: usize| VIDEO_FIELDS[i].load(Ordering::Relaxed);
    let [no_textures_at, state_at, playing, set_at, sets_at, set_stride, plane_stride, sets, planes] =
        std::array::from_fn(field);
    let p = player as *const u8;
    if p.is_null() {
        return result;
    }
    // SAFETY: the player the title passed, alive through its own call; the
    // offsets are the build's (`VideoPlanes`).
    let (no_textures, state) = unsafe { (p.add(no_textures_at).read(), p.add(state_at).read()) };
    if no_textures != 0 {
        larp_hle::texevents::video_skipped(VideoSkip::NoTextures);
        return result;
    }
    if usize::from(state) != playing {
        larp_hle::texevents::video_skipped(VideoSkip::NotPlaying);
        return result;
    }
    // SAFETY: as above.
    let set = unsafe { p.add(set_at).cast::<u32>().read_unaligned() };
    if set as usize >= sets {
        larp_hle::texevents::video_skipped(VideoSkip::SetIndex);
        return result;
    }
    let mut present = Vec::with_capacity(planes);
    for plane in 0..planes {
        // SAFETY: as above: the set's planes, 16 bytes each.
        let (buffer, allocate) = unsafe {
            let at = p.add(sets_at + set_stride * set as usize + plane_stride * plane);
            (at.cast::<u64>().read_unaligned(), at.add(8).cast::<u32>().read_unaligned())
        };
        if allocate != 0 && buffer != 0 {
            present.push((plane as u32, buffer as usize));
        }
    }
    larp_hle::texevents::video_written(pager_windows(), player as usize, set, &present);
    result
}

/// Detours the video player's write-back of a decoded frame's planes in
/// the image at `base`, if it is a build we have it for and the pager's
/// windows are known (`streamed_final` placed its detours: the plane
/// pointers are window-A addresses): each plane of the set just decoded
/// goes up whole into the host textures at its window-B address
/// (`larp_gpu::texevents`). Call after `streamed_final`, before the
/// title runs.
pub fn video_planes(blake3_hex: &str, base: usize) {
    let Some(v) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.video_planes) else {
        tracing::warn!("hook: none for this build (video planes): video planes get no statement of their write-back (texture events)");
        return;
    };
    if WINDOW_GLOBALS[0].load(Ordering::Relaxed) == 0 {
        tracing::warn!(
            "hook: tex_bink_writeback_frame_planes not placed: the pager's windows are not known; video \
             planes get no statement of their write-back (texture events)"
        );
        return;
    }
    let fields = [
        v.no_textures_at,
        v.state_at,
        usize::from(v.playing),
        v.set_at,
        v.sets_at,
        v.set_stride,
        v.plane_stride,
        v.sets as usize,
        v.planes as usize,
    ];
    for (slot, value) in VIDEO_FIELDS.iter().zip(fields) {
        slot.store(value, Ordering::Relaxed);
    }
    let f = &v.writeback;
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`, and no title code runs yet.
    match unsafe {
        larp_loader::detour(base + f.rva, f.entry, f.rip_relative, planes_written_back as *const () as usize, &WRITEBACK)
    } {
        Ok(()) => tracing::debug!("hook: tex_bink_writeback_frame_planes at title+{:#x} (texture events)", f.rva),
        Err(e) => tracing::warn!(
            "hook: tex_bink_writeback_frame_planes at title+{:#x} not placed: {e}; video planes get no \
             statement of their write-back (texture events)",
            f.rva
        ),
    }
}

/// TEMPORARY (phone audio): `aud_speech_line_play_q` and the two speech
/// prepares as they were.
#[cfg(feature = "diagnostics")]
static LINE_PLAY: AtomicUsize = AtomicUsize::new(0);
#[cfg(feature = "diagnostics")]
static PREPARE_SOUND: AtomicUsize = AtomicUsize::new(0);
#[cfg(feature = "diagnostics")]
static PREPARE_WITH_DSP: AtomicUsize = AtomicUsize::new(0);

/// A title string of at most 96 bytes, or `-` for a null pointer.
#[cfg(feature = "diagnostics")]
fn title_str(at: usize) -> String {
    if at == 0 {
        return "-".into();
    }
    // SAFETY: a string the title reads in the same function.
    let bytes = (0..96).map(|i| unsafe { ((at + i) as *const u8).read() }).take_while(|&b| b != 0);
    String::from_utf8_lossy(&bytes.collect::<Vec<_>>()).into_owned()
}

/// In place of `aud_speech_line_play_q(line, params)`: the function, and a
/// line naming the line, its volume type and route, the player index the
/// route set, the result and the speech sound and owner it made, which the
/// prepare lines name.
#[cfg(feature = "diagnostics")]
extern "system" fn speech_line_play(line: usize, params: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize) -> u64 = unsafe { std::mem::transmute(LINE_PLAY.load(Ordering::Acquire)) };
    if !tracing::enabled!(tracing::Level::DEBUG) {
        return original(line, params);
    }
    // SAFETY: the title's line and its sound parameters, which the function reads.
    let ((context, other, kind), route, player) = unsafe {
        let desc = ((line + 48) as *const usize).read();
        let names = if desc == 0 {
            ("-".to_string(), "-".to_string(), u32::MAX)
        } else {
            (
                title_str((desc as *const usize).read()),
                title_str(((desc + 8) as *const usize).read()),
                ((desc + 16) as *const u32).read(),
            )
        };
        (names, ((params + 96) as *const u32).read(), ((params + 404) as *const u8).read())
    };
    let result = original(line, params);
    // SAFETY: as above; the sound the function stored, live unless its state is 6.
    let (sound, owner) = unsafe {
        let sound = ((line + 24) as *const usize).read();
        let live = sound != 0 && ((sound + 532) as *const u32).read() != 6;
        (sound, if live { ((sound + 456) as *const usize).read() } else { 0 })
    };
    tracing::debug!(
        %context,
        %other,
        volume_type = kind,
        route = format_args!("{route:#010x}"),
        player,
        played = result as u8,
        sound = format_args!("{sound:#x}"),
        owner = format_args!("{owner:#x}"),
        "speech line"
    );
    result
}

/// The last result each speech owner's prepare gave, by function.
#[cfg(feature = "diagnostics")]
fn speech_prepared(which: &'static str, owner: usize, slot: usize, result: u32) {
    if !tracing::enabled!(tracing::Level::DEBUG) {
        return;
    }
    static LAST: std::sync::Mutex<Option<std::collections::HashMap<(&'static str, usize), u32>>> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let before = last.get_or_insert_with(Default::default).insert((which, owner), result);
    drop(last);
    if before != Some(result) {
        tracing::debug!(
            owner = format_args!("{owner:#x}"),
            slot = format_args!("{slot:#x}"),
            before = ?before,
            result,
            "speech {which}: result changed (0 ready, 1 pending, 2 failed)"
        );
    }
}

#[cfg(feature = "diagnostics")]
extern "system" fn speech_prepare_sound(owner: usize, slot: usize, a3: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize, usize) -> u64 = unsafe { std::mem::transmute(PREPARE_SOUND.load(Ordering::Acquire)) };
    let result = original(owner, slot, a3);
    speech_prepared("prepare", owner, slot, result as u32);
    result
}

#[cfg(feature = "diagnostics")]
extern "system" fn speech_prepare_with_dsp(owner: usize, slot: usize, a3: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize, usize) -> u64 = unsafe { std::mem::transmute(PREPARE_WITH_DSP.load(Ordering::Acquire)) };
    let result = original(owner, slot, a3);
    speech_prepared("prepare with DSP presets", owner, slot, result as u32);
    result
}

/// TEMPORARY (phone audio): detours the title's speech line play and its
/// speech prepares, in a diagnostics build, to log what each line does.
/// Call before the title runs.
#[cfg(feature = "diagnostics")]
pub fn speech(blake3_hex: &str, base: usize) {
    let Some(s) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.speech) else {
        tracing::warn!("hook: none for this build (speech): no speech lines are logged");
        return;
    };
    let hooks: [(&str, larp_game::hooks::Function, usize, &AtomicUsize); 3] = [
        ("aud_speech_line_play_q", s.line_play, speech_line_play as *const () as usize, &LINE_PLAY),
        ("aud_speech_prepare_sound_q", s.prepare_sound, speech_prepare_sound as *const () as usize, &PREPARE_SOUND),
        ("aud_speech_prepare_with_dsp_q", s.prepare_with_dsp, speech_prepare_with_dsp as *const () as usize, &PREPARE_WITH_DSP),
    ];
    for (name, f, hook, original) in hooks {
        // SAFETY: the table is for this exact image (its hash), mapped at
        // `base`, and no title code runs yet.
        match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (speech lines)", f.rva),
            Err(e) => tracing::warn!("hook: {name} at title+{:#x} not placed: {e} (speech lines)", f.rva),
        }
    }
}

static ORIG_PED_DESIRED_SCALE: AtomicUsize = AtomicUsize::new(0);
static ORIG_PED_DENSITY: AtomicUsize = AtomicUsize::new(0);
static ORIG_PED_SCENARIO_DENSITY: AtomicUsize = AtomicUsize::new(0);
static ORIG_VEHICLE_DENSITY: AtomicUsize = AtomicUsize::new(0);
static ORIG_VEHICLE_PARKED_DENSITY: AtomicUsize = AtomicUsize::new(0);

static HOOK_CROWD_CAP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1.0_f32.to_bits());
static HOOK_CROWD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1.0_f32.to_bits());
static HOOK_TRAFFIC: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1.0_f32.to_bits());

macro_rules! pop_density_hook {
    ($name:ident, $orig:ident, $scale:ident) => {
        #[unsafe(naked)]
        extern "C" fn $name() {
            core::arch::naked_asm!(
                "pushfq",
                "sub rsp, 0x20",
                "call qword ptr [rip + {orig}]",
                "vmulss xmm0, xmm0, dword ptr [rip + {scale}]",
                "add rsp, 0x20",
                "popfq",
                "ret",
                orig = sym $orig,
                scale = sym $scale,
            )
        }
    };
}

pop_density_hook!(ped_desired_scale_hook, ORIG_PED_DESIRED_SCALE, HOOK_CROWD_CAP);
pop_density_hook!(ped_density_hook, ORIG_PED_DENSITY, HOOK_CROWD);
pop_density_hook!(ped_scenario_density_hook, ORIG_PED_SCENARIO_DENSITY, HOOK_CROWD);
pop_density_hook!(vehicle_density_hook, ORIG_VEHICLE_DENSITY, HOOK_TRAFFIC);
pop_density_hook!(vehicle_parked_density_hook, ORIG_VEHICLE_PARKED_DENSITY, HOOK_TRAFFIC);

fn install_population_group(
    specs: &[(&str, &larp_game::hooks::Function, usize, &AtomicUsize)],
    mut place: impl FnMut(&str, &larp_game::hooks::Function, usize, &AtomicUsize) -> bool,
) -> usize {
    specs
        .iter()
        .take_while(|&&(name, f, hook, slot)| place(name, f, hook, slot))
        .count()
}

/// Detours the title's population density getters in the image at `base` so
/// the crowd and traffic density sliders adjust ambient spawns live (larpcity #2563).
pub fn population(blake3_hex: &str, base: usize) {
    let Some(p) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.population.as_ref()) else {
        tracing::warn!("hook: none for this build (population): crowd/traffic sliders do nothing");
        larp_hle::population::mark_hooked(false, false);
        return;
    };
    let mut place = |name: &str, f: &larp_game::hooks::Function, hook: usize, slot: &AtomicUsize| -> bool {
        // SAFETY: exact verified prologues in mapped image `base` before title execution starts.
        match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, slot) } {
            Ok(()) => {
                tracing::debug!("hook: {name} at title+{:#x}", f.rva);
                true
            }
            Err(e) => {
                tracing::warn!("hook: {name} at title+{:#x} not placed: {e}", f.rva);
                false
            }
        }
    };
    let crowd_specs = [
        ("ped desired scale", &p.ped_desired_scale, ped_desired_scale_hook as *const () as usize, &ORIG_PED_DESIRED_SCALE),
        ("ped density", &p.ped_density, ped_density_hook as *const () as usize, &ORIG_PED_DENSITY),
        ("ped scenario density", &p.ped_scenario_density, ped_scenario_density_hook as *const () as usize, &ORIG_PED_SCENARIO_DENSITY),
    ];
    let traffic_specs = [
        ("vehicle density", &p.vehicle_density, vehicle_density_hook as *const () as usize, &ORIG_VEHICLE_DENSITY),
        ("vehicle parked density", &p.vehicle_parked_density, vehicle_parked_density_hook as *const () as usize, &ORIG_VEHICLE_PARKED_DENSITY),
    ];
    let crowd_placed = install_population_group(&crowd_specs, &mut place);
    let traffic_placed = install_population_group(&traffic_specs, &mut place);
    let (crowd_ok, traffic_ok) = (crowd_placed == crowd_specs.len(), traffic_placed == traffic_specs.len());
    if !crowd_ok {
        tracing::warn!(
            "hook: crowd population hooks incomplete ({crowd_placed} of {} placed); crowd_density stays at 1.0",
            crowd_specs.len()
        );
    }
    if !traffic_ok {
        tracing::warn!(
            "hook: traffic population hooks incomplete ({traffic_placed} of {} placed); traffic_density stays at 1.0",
            traffic_specs.len()
        );
    }
    larp_hle::population::mark_hooked(crowd_ok, traffic_ok);
    larp_hle::population::set_hook_targets(&HOOK_CROWD_CAP, &HOOK_CROWD, &HOOK_TRAFFIC);
}

// ---------------------------------------------------------------------------
// The title's critical-section lock, MPMC job-queue pop and frame-heap
// allocator (`LARP_TTAS_SPINFIX`, default on), clean-room host versions from
// larp-more-better v0.6.3 (GPL-3.0-or-later).
// ---------------------------------------------------------------------------

/// The owner word of a free `sysCriticalSectionToken` (no owner, count 0).
const CS_FREE_OWNER: u64 = 0xFFFF_FFFF_0000_0000;
/// Probes of a held lock before the title's slow waiter (a lock's own spin
/// count at `+0x1C`, at most this, unless `LARP_TTAS_SPIN_CAP` says).
const CS_TTAS_SPIN_CAP_DEFAULT: u32 = 1024;
const MPMC_RING_MASK: u32 = 0x7FF;
const MPMC_RING_STRIDE: u32 = 0x800;

/// `LARP_TTAS_SPIN_CAP`: 0..=16384 probes, in place of the default cap.
fn cs_ttas_spin_cap() -> Option<u32> {
    static CAP: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    *CAP.get_or_init(|| {
        std::env::var("LARP_TTAS_SPIN_CAP").ok().and_then(|s| s.trim().parse::<u32>().ok()).filter(|&v| v <= 16_384)
    })
}

/// `LARP_TTAS_SPINFIX` (default on; `0`/`off`/`false`/`no` keeps the title's three functions).
fn ttas_spinfix_requested(raw: Option<&str>) -> bool {
    !raw.map(str::trim).is_some_and(|v| ["0", "off", "false", "no"].iter().any(|o| v.eq_ignore_ascii_case(o)))
}

struct SpinFixState {
    fixes: larp_game::hooks::SpinFixes,
    base: usize,
    tls_index: Option<u32>,
}

static SPIN_FIX_STATE: std::sync::OnceLock<SpinFixState> = std::sync::OnceLock::new();
static FRAMEHEAP_ALLOC_ORIG: AtomicUsize = AtomicUsize::new(0);

/// The calling thread's TLS array (`gs:[0x58]`).
#[inline]
fn current_tls_array() -> usize {
    let array: usize;
    // SAFETY: reads ThreadLocalStoragePointer from the Win64 TEB.
    unsafe { std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags)) };
    array
}

/// The title's thread id for this thread, as `0x4B40` gets it: the title's
/// TLS cache of it (`+0x1454`, filled on first use), else its
/// `GetCurrentThreadId` thunk.
#[inline]
fn resolve_title_tid(state: &SpinFixState) -> u32 {
    // SAFETY: the title's `GetCurrentThreadId` IAT thunk at `base + get_current_tid`.
    let get_tid: extern "system" fn() -> u32 = unsafe { std::mem::transmute(state.base + state.fixes.get_current_tid) };
    let Some(tls_index) = state.tls_index else { return get_tid() };
    let array = current_tls_array();
    if array != 0 {
        // SAFETY: `tls_index` is the slot the loader gave the title's static TLS.
        let block = unsafe { *((array as *const usize).add(tls_index as usize)) };
        if block != 0 {
            // SAFETY: the title's cached `u32` thread id in its TLS block.
            let slot = (block + state.fixes.tls_tid_at) as *mut u32;
            let cached = unsafe { *slot };
            if cached != u32::MAX {
                return cached;
            }
            let tid = get_tid();
            // SAFETY: as above; this thread's own block.
            unsafe { *slot = tid };
            return tid;
        }
    }
    get_tid()
}

/// Recursive acquisition of a `sysCriticalSectionToken` (32 bytes: owner
/// word `tid << 32 | 1` at +0, recursion at +0x10, spin count at +0x1C) as
/// `0x4B40` does it, but test-and-test-and-set: a held lock is watched with
/// plain loads and `PAUSE` (backing off to four) instead of a `LOCK
/// CMPXCHG` per probe, so the owner keeps its line. Past the spin budget
/// the title's slow waiter takes over; it returns non-zero with the lock
/// taken.
#[inline]
fn acquire_critical_section_ttas(lock: usize, tid: u32, mut slow_wait: impl FnMut(usize, u32, u64) -> u64) {
    // SAFETY: `lock` is a live, 8-aligned critical section of the title.
    let owner_word = unsafe { &*(lock as *const AtomicU64) };
    let recursion = (lock + 0x10) as *mut u32;
    let mut observed = owner_word.load(Ordering::Relaxed);
    if (observed >> 32) as u32 == tid {
        // SAFETY: this thread holds it: only it writes the count.
        unsafe { *recursion = (*recursion).wrapping_add(1) };
        return;
    }
    let desired = (u64::from(tid) << 32) | 1;
    if observed == CS_FREE_OWNER {
        match owner_word.compare_exchange(CS_FREE_OWNER, desired, Ordering::Acquire, Ordering::Relaxed) {
            Ok(_) => {
                // SAFETY: taken just now by this thread.
                unsafe { *recursion = 1 };
                return;
            }
            Err(current) => observed = current,
        }
    }
    // SAFETY: the live lock's spin count is only needed after contention.
    let spin_cap = unsafe { *((lock + 0x1C) as *const u32) };
    let mut remaining = spin_cap.min(cs_ttas_spin_cap().unwrap_or(CS_TTAS_SPIN_CAP_DEFAULT));
    let mut backoff = 1u32;
    while remaining > 0 {
        if observed == CS_FREE_OWNER {
            match owner_word.compare_exchange_weak(CS_FREE_OWNER, desired, Ordering::Acquire, Ordering::Relaxed) {
                Ok(_) => {
                    // SAFETY: taken just now by this thread.
                    unsafe { *recursion = 1 };
                    return;
                }
                Err(current) => observed = current,
            }
        } else {
            for _ in 0..backoff {
                std::hint::spin_loop();
            }
            if backoff < 4 {
                backoff <<= 1;
            }
            observed = owner_word.load(Ordering::Relaxed);
            remaining -= 1;
        }
    }
    loop {
        while observed != CS_FREE_OWNER {
            if slow_wait(lock, tid, observed) as u8 != 0 {
                return;
            }
            observed = owner_word.load(Ordering::Relaxed);
        }
        match owner_word.compare_exchange(CS_FREE_OWNER, desired, Ordering::Acquire, Ordering::Relaxed) {
            Ok(_) => {
                // SAFETY: taken just now by this thread.
                unsafe { *recursion = 1 };
                return;
            }
            Err(current) => observed = current,
        }
    }
}

/// In place of `sysCriticalSectionToken::Lock(lock)` (`0x4B40`).
extern "system" fn critical_lock_hook(lock: usize) {
    let state = SPIN_FIX_STATE.get().expect("published before the replacement");
    let tid = resolve_title_tid(state);
    // SAFETY: the title's slow waiter `0xA7C330(lock, tid, observed) -> al`.
    let slow_wait: extern "system" fn(usize, u32, u64) -> u64 =
        unsafe { std::mem::transmute(state.base + state.fixes.critical_slow_wait) };
    acquire_critical_section_ttas(lock, tid, |l, t, o| slow_wait(l, t, o));
}

/// In place of the bounded 2048-slot Vyukov MPMC pop `0x4D9DA60(queue)`
/// (dequeue cursor +4, sequences +8, items +0x2008): the same pop, with
/// `PAUSE` on its retries. 0 when empty.
extern "system" fn mpmc_pop_hook(queue: usize) -> u64 {
    // SAFETY: `queue` is the title's job queue, laid out as above.
    let dequeue_pos = unsafe { &*((queue + 0x04) as *const std::sync::atomic::AtomicU32) };
    let seqs = (queue + 0x08) as *const std::sync::atomic::AtomicU32;
    let items = (queue + 0x2008) as *const u64;
    let mut pos = dequeue_pos.load(Ordering::Relaxed);
    loop {
        let idx = (pos & MPMC_RING_MASK) as usize;
        // SAFETY: `idx < 2048`.
        let seq_cell = unsafe { &*seqs.add(idx) };
        let expected = pos.wrapping_add(1);
        let seq = seq_cell.load(Ordering::Acquire);
        let diff = seq.wrapping_sub(expected) as i32;
        if diff == 0 {
            match dequeue_pos.compare_exchange_weak(pos, expected, Ordering::AcqRel, Ordering::Relaxed) {
                Ok(_) => {
                    // SAFETY: slot `idx` is this consumer's until the sequence store.
                    let item = unsafe { *items.add(idx) };
                    seq_cell.store(pos.wrapping_add(MPMC_RING_STRIDE), Ordering::Release);
                    return item;
                }
                Err(new_pos) => {
                    std::hint::spin_loop();
                    pos = new_pos;
                }
            }
        } else if diff < 0 {
            return 0;
        } else {
            std::hint::spin_loop();
            pos = dequeue_pos.load(Ordering::Relaxed);
        }
    }
}

#[inline]
fn binary_gcd_u64(mut u: u64, mut v: u64) -> u64 {
    if u == 0 {
        return v;
    }
    if v == 0 {
        return u;
    }
    let shift = (u | v).trailing_zeros();
    u >>= u.trailing_zeros();
    loop {
        v >>= v.trailing_zeros();
        if u > v {
            std::mem::swap(&mut u, &mut v);
        }
        v -= u;
        if v == 0 {
            return u << shift;
        }
    }
}

/// The alignment an allocation takes: the least common multiple of its
/// class's and its caller's, without a `DIV` for powers of two or the
/// 0x30 class.
#[inline]
fn frameheap_lcm_exact(table_align: u64, caller_align: u64) -> Option<u64> {
    if table_align == 0 || caller_align == 0 {
        return None;
    }
    if table_align.is_power_of_two()
        && caller_align.is_power_of_two()
        && table_align.trailing_zeros() + caller_align.trailing_zeros() < 64
    {
        return Some(table_align.max(caller_align));
    }
    if table_align == 0x30 && caller_align.is_power_of_two() && caller_align <= (1u64 << 57) {
        return Some(if caller_align <= 16 { 0x30 } else { caller_align * 3 });
    }
    let g = binary_gcd_u64(table_align, caller_align);
    let lcm = table_align.wrapping_mul(caller_align) / g;
    (lcm != 0).then_some(lcm)
}

#[inline]
fn rem_fast_u64(x: u64, align: u64) -> u64 {
    if align.is_power_of_two() {
        x & (align - 1)
    } else if align == 0x30 {
        x % 0x30
    } else if align == 0x60 {
        x % 0x60
    } else if align == 0xC0 {
        x % 0xC0
    } else {
        x % align
    }
}

#[inline]
fn frameheap_align_up_exact(off: u64, delta: u64, align: u64) -> u64 {
    let sum = delta.wrapping_add(off);
    if align.is_power_of_two() {
        // Padding modulo a power of two, including a wrapped heap bias.
        return off.wrapping_add(sum.wrapping_neg() & (align - 1));
    }
    let remainder = rem_fast_u64(sum, align);
    if remainder == 0 {
        off
    } else if sum <= u64::MAX - (align - 1) {
        off.wrapping_add(align - remainder)
    } else {
        // The title rounds the wrapped numerator down. For non-powers
        // of two a wrap changes the remainder, so retain its second mod.
        let a = align.wrapping_add(sum).wrapping_sub(1);
        let b = align.wrapping_add(off).wrapping_sub(1);
        b.wrapping_sub(rem_fast_u64(a, align))
    }
}

#[inline]
fn frameheap_align_down_exact(off: u64, delta: u64, align: u64) -> u64 {
    off.wrapping_sub(rem_fast_u64(delta.wrapping_add(off), align))
}

/// The frame heap's bump (state word: low 32 bits the front, high 32 the
/// back), from the front or, `is_reverse`, the back; `None` when full.
#[inline]
fn frameheap_bump_cas(state_slot: &AtomicU64, size32: u32, is_reverse: bool, delta: u64, lcm: u64) -> Option<u32> {
    let mut state = state_slot.load(Ordering::Relaxed);
    if !is_reverse {
        loop {
            let low32 = u64::from(state as u32);
            let high32 = (state >> 32) as u32;
            let aligned = frameheap_align_up_exact(low32, delta, lcm) as u32;
            let end = aligned.wrapping_add(size32);
            if (end as i32) > (high32 as i32) {
                return None;
            }
            let next = (end as i32 as i64 as u64) | (state & 0xFFFF_FFFF_0000_0000);
            match state_slot.compare_exchange_weak(state, next, Ordering::AcqRel, Ordering::Relaxed) {
                Ok(_) => return Some(aligned),
                Err(current) => {
                    std::hint::spin_loop();
                    state = current;
                }
            }
        }
    } else {
        loop {
            let top = ((state >> 32) as u32).wrapping_sub(size32) & 0xFFFF_FF80;
            let aligned = frameheap_align_down_exact(u64::from(top), delta, lcm) as u32;
            if (state as i32) > (aligned as i32) {
                return None;
            }
            let next = (state as i32 as i64 as u64) | (u64::from(aligned) << 32);
            match state_slot.compare_exchange_weak(state, next, Ordering::AcqRel, Ordering::Relaxed) {
                Ok(_) => return Some(aligned),
                Err(current) => {
                    std::hint::spin_loop();
                    state = current;
                }
            }
        }
    }
}

/// [`frameheap_bump_cas`]'s bytes, as an address. The heap's base is read
/// after the exchange, as the title does (`0x320C7`): the state then says
/// which frame's buffer the bytes are in. Read before it, a flip in between
/// gave the last frame's buffer with an offset into the new one, over bytes
/// the card may still read and where nothing of the new frame is looked for.
#[inline]
fn frameheap_take(
    base: &AtomicU64,
    state: &AtomicU64,
    size32: u32,
    is_reverse: bool,
    delta: u64,
    lcm: u64,
) -> Option<u64> {
    let offset = frameheap_bump_cas(state, size32, is_reverse, delta, lcm)?;
    Some(u64::from(offset).wrapping_add(base.load(Ordering::Relaxed)))
}

/// In place of the frame heap's allocator `0x31E30(size, is_reverse,
/// class, caller_align, heap)`: the same bump without the `DIV`s; anything
/// it does not cover (a full heap, a zero alignment) goes to the original.
extern "system" fn frameheap_alloc_hook(size: u64, is_reverse: u64, class_idx: u64, caller_align: u64, heap_idx: u64) -> u64 {
    let fallback = || {
        // SAFETY: the trampoline the detour stored before the title ran.
        let original: extern "system" fn(u64, u64, u64, u64, u64) -> u64 =
            unsafe { std::mem::transmute(FRAMEHEAP_ALLOC_ORIG.load(Ordering::Acquire)) };
        original(size, is_reverse, class_idx, caller_align, heap_idx)
    };
    let Some(state) = SPIN_FIX_STATE.get() else {
        return fallback();
    };
    let f = &state.fixes;
    let class = (class_idx as u32) as usize;
    // SAFETY: the title's table of `u64` alignments by class.
    let table_align = unsafe { *((state.base + f.frameheap_align_table + class * 8) as *const u64) };
    let Some(lcm) = frameheap_lcm_exact(table_align, caller_align) else {
        return fallback();
    };
    let heap = (heap_idx as u32) as usize;
    // SAFETY: the title's `g_frameheap` arrays, indexed by heap.
    let (delta, base_slot, state_slot) = unsafe {
        let bias = u64::from(*((state.base + f.frameheap_bias + heap * 4) as *const u32));
        let base_slot = &*((state.base + f.frameheap_base + heap * 8) as *const AtomicU64);
        let buf_base = *((state.base + f.frameheap_buffers + heap * f.frameheap_buffer_stride) as *const u64);
        let state_slot = &*((state.base + f.frameheap_state + heap * 8) as *const AtomicU64);
        (bias.wrapping_add(base_slot.load(Ordering::Relaxed)).wrapping_sub(buf_base), base_slot, state_slot)
    };
    frameheap_take(base_slot, state_slot, size as u32, (is_reverse as u8) != 0, delta, lcm).unwrap_or_else(fallback)
}

/// Places the three spin fixes (`LARP_TTAS_SPINFIX`, default on) in the
/// retail image at `base`. Call last among the hooks, right before the
/// title runs: other hooks check the lock's entry bytes, which this
/// replaces (the range allocator, native actions, the weather), and join
/// wake checks the queue pop's. Each site is placed on its own and only
/// when its entry bytes are what the table names.
pub fn spin_fixes(blake3_hex: &str, base: usize) {
    if !ttas_spinfix_requested(std::env::var("LARP_TTAS_SPINFIX").ok().as_deref()) {
        tracing::info!("hook: LARP_TTAS_SPINFIX=0: the title's lock, job pop and frame heap stay its own");
        return;
    }
    let Some(fixes) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.spin_fixes) else {
        tracing::debug!("hook: none for this build (LARP_TTAS_SPINFIX)");
        return;
    };
    if larp_loader::title_tls_index().is_none() {
        tracing::info!("hook: LARP_TTAS_SPINFIX: no title TLS slot, the lock reads the thread id from the title's thunk");
    }
    let state = SpinFixState { fixes, base, tls_index: larp_loader::title_tls_index() };
    if SPIN_FIX_STATE.set(state).is_err() {
        tracing::warn!("hook: LARP_TTAS_SPINFIX already placed");
        return;
    }
    let truekeys = larp_hle::modules::gameinput::truekeys();
    // SAFETY: the retail image mapped at `base`, before any title thread
    // runs; the state is published above.
    let [lock, mpmc, heap] = unsafe { install_spin_sites(base, &fixes, &FRAMEHEAP_ALLOC_ORIG, truekeys) };
    match (&lock, &mpmc, &heap) {
        (Ok(()), Ok(()), Ok(())) if truekeys => tracing::info!(
            "hook: LARP_TTAS_SPINFIX active ({:#x} MPMC pause, {:#x} DIV-free frame heap); the title keeps its lock, \
             which TrueKeys' trigger pressure bar needs as it is",
            fixes.mpmc_pop.rva,
            fixes.frameheap_alloc.rva
        ),
        (Ok(()), Ok(()), Ok(())) => tracing::info!(
            "hook: LARP_TTAS_SPINFIX active ({:#x} TTAS lock, {:#x} MPMC pause, {:#x} DIV-free frame heap)",
            fixes.critical_lock.rva,
            fixes.mpmc_pop.rva,
            fixes.frameheap_alloc.rva
        ),
        _ => tracing::warn!("hook: LARP_TTAS_SPINFIX partly placed: lock={lock:?}, mpmc={mpmc:?}, frameheap={heap:?}"),
    }
}

/// Each loader call compares its own site's entry bytes before writing: a
/// mismatch leaves that site the title's (`OtherCode`) and the other two
/// are placed on their own.
///
/// `leave_lock`: the lock stays the title's. TrueKeys draws its trigger
/// pressure bar with functions of the title's, this one among them, and only
/// when each begins as it does in the title (`PROLOGUES` in its
/// `crates/controls/src/ui.rs`); with ours in place the bar never shows.
///
/// # Safety
/// The three sites are mapped and no thread runs them; the hook state and
/// the frame heap's trampoline slot are published before title code runs.
unsafe fn install_spin_sites(
    base: usize,
    fixes: &larp_game::hooks::SpinFixes,
    original: &AtomicUsize,
    leave_lock: bool,
) -> [Result<(), larp_loader::DetourError>; 3] {
    // SAFETY: as this function's contract; the hooks have the sites' signatures.
    unsafe {
        [
            if leave_lock {
                Ok(())
            } else {
                larp_loader::replace(base + fixes.critical_lock.rva, fixes.critical_lock.entry, critical_lock_hook as *const () as usize)
            },
            larp_loader::replace(base + fixes.mpmc_pop.rva, fixes.mpmc_pop.entry, mpmc_pop_hook as *const () as usize),
            larp_loader::detour(
                base + fixes.frameheap_alloc.rva,
                fixes.frameheap_alloc.entry,
                fixes.frameheap_alloc.rip_relative,
                frameheap_alloc_hook as *const () as usize,
                original,
            ),
        ]
    }
}

#[cfg(test)]
mod stream_band_tests {
    use super::title_band;

    #[test]
    fn the_band_follows_the_title_rule_at_any_zoom() {
        let thresholds = [1.0, 4.0, 16.0];
        // Near to far: one band each time the distance passes a threshold.
        assert_eq!(title_band(0.5, &thresholds, 1.0), 3);
        assert_eq!(title_band(2.0, &thresholds, 1.0), 2);
        assert_eq!(title_band(4.0, &thresholds, 1.0), 1);
        assert_eq!(title_band(100.0, &thresholds, 1.0), 0);
        // A narrower view (smaller scale) pulls a far texture into finer bands.
        assert_eq!(title_band(100.0, &thresholds, 0.03), 2);
        assert_eq!(title_band(100.0, &thresholds, 0.0), 3);
        // A non-finite product is not above any threshold: the coarsest band.
        for scale in [f32::NAN, f32::INFINITY] {
            assert_eq!(title_band(2.0, &thresholds, scale), 0);
        }
        // No thresholds: the finest, as the title's table gives for 0.
        assert_eq!(title_band(100.0, &[], 1.0), 3);
        // More thresholds than bands stays at the coarsest.
        assert_eq!(title_band(100.0, &[1.0; 8], 1.0), 0);
        assert_eq!(title_band(1.0, &[f32::NAN, 0.0, 1.0, 2.0], 1.0), 0);
        assert_eq!(title_band(1.0, &[f32::NAN, 0.0], 1.0), 1);
    }
}

#[cfg(test)]
mod range_allocator_tests {
    use super::*;

    #[test]
    fn slot_lock_spans_the_original_call_and_preserves_its_arguments_and_result() {
        #[derive(Debug, PartialEq)]
        enum Event {
            Lock(usize),
            Ensure(usize, u32, usize),
            Unlock(usize),
        }
        static EVENTS: std::sync::Mutex<Vec<Event>> = std::sync::Mutex::new(Vec::new());
        extern "system" fn lock(object: usize) {
            EVENTS.lock().unwrap().push(Event::Lock(object));
        }
        extern "system" fn original(this: usize, size: u32, slot: usize) -> usize {
            EVENTS.lock().unwrap().push(Event::Ensure(this, size, slot));
            usize::MAX - 1
        }
        extern "system" fn unlock(object: usize) {
            EVENTS.lock().unwrap().push(Event::Unlock(object));
        }

        let capacity = 5603_u32;
        let (watermark, head_a, head_b) = (2800_u16, 5601_u16, 5602_u16);
        let hook = RangeAllocatorHook {
            object: 0x42,
            lock,
            unlock,
            capacity: std::ptr::addr_of!(capacity) as usize,
            watermark: std::ptr::addr_of!(watermark) as usize,
            head_a: std::ptr::addr_of!(head_a) as usize,
            head_b: std::ptr::addr_of!(head_b) as usize,
            logged: AtomicBool::new(false),
        };
        for size in [u32::MAX, 0] {
            // SAFETY: the mock functions accept these arguments, and the four
            // globals above remain live and aligned throughout both calls.
            let result = unsafe { hook.ensure(original, 11, size, 22) };
            assert_eq!(result, usize::MAX - 1);
            assert!(hook.logged.load(Ordering::Relaxed));
            let events = std::mem::take(&mut *EVENTS.lock().unwrap());
            assert_eq!(events, [Event::Lock(0x42), Event::Ensure(11, size, 22), Event::Unlock(0x42)]);
        }
    }
}

#[cfg(test)]
mod backbuffer_budget_tests {
    use super::{backbuffer_budget_for, backbuffer_target, budget_now};
    use crate::mods::UltrawideTarget;

    #[test]
    fn only_listed_sizes_are_budgeted_before_the_title_runs() {
        // Listed: the environment's size is the run's.
        assert_eq!(budget_now(Some((1920, 1080)), false), Some((1920, 1080)));
        assert_eq!(budget_now(Some((3840, 2160)), false), Some((3840, 2160)));
        // 16:10: waits for the first settings apply, which takes 2560x1440
        // when the any-resolution patches did not go in.
        assert_eq!(budget_now(Some((2560, 1600)), false), None);
        assert_eq!(budget_now(Some((3840, 2400)), false), None);
        assert_eq!(budget_now(None, false), None);
        assert_eq!(budget_now(Some((1920, 1080)), true), None);
        assert_eq!(budget_now(Some((3840, 2160)), true), None);
    }

    #[test]
    fn budgets_match_the_title_at_every_listed_output() {
        // Series X stock (two 4K buffers) and Series S stock (1080p + the UI plane's 4K set).
        assert_eq!(backbuffer_budget_for(3840, 2160, None), Some(0x0400_0000));
        assert_eq!(backbuffer_budget_for(1920, 1080, None), Some(0x0520_0000));
        assert_eq!(backbuffer_budget_for(2560, 1440, None), Some(0x05E0_0000));
        assert_eq!(backbuffer_budget_for(1664, 936, None), Some(0x04E0_0000));
        assert_eq!(backbuffer_budget_for(1280, 720, None), Some(0x0480_0000));
        assert_eq!(backbuffer_budget_for(0, 0, None), None);
    }

    #[test]
    fn budgets_at_16_10_hold_the_larger_ui_plane() {
        // The output's two buffers and the UI plane's two at 3840x2400, or
        // 3878x2424 (31x19 tiles) with the native-scale pause map adjustment.
        assert_eq!(backbuffer_budget_for(2560, 1600, None), Some(0x0680_0000));
        assert_eq!(backbuffer_budget_for(1920, 1200, None), Some(0x05A0_0000));
        assert_eq!(backbuffer_budget_for(3840, 2400, None), Some(0x0920_0000));
    }

    #[test]
    fn only_applied_patches_override_the_title_and_its_dlaa_size() {
        let title = (2560, 1440);
        let pending = Some(UltrawideTarget { output: (3440, 1440), ui: (6450, 2700), hosted: true });
        assert_eq!(backbuffer_target(title, pending, || true), ((3440, 1440), Some((6450, 2700))));
        assert_eq!(backbuffer_target(title, pending, || false), (title, None));
        assert_eq!(backbuffer_target(title, None, || panic!("no patcher")), (title, None));
    }

    #[test]
    fn budgets_include_the_actual_ultrawide_ui_and_tile_padding() {
        for (w, h, expected) in [
            (5120, 2160, 0x0B20_0000), // 5171x2182 UI after the pause map adjustment
            (5160, 2160, 0x0B40_0000),
            (3440, 1440, 0x0800_0000),
            (5120, 1440, 0x0BC0_0000),
            (2560, 1080, 0x06C0_0000),
            (2560, 1600, 0x0680_0000),
        ] {
            let ui = larp_ultrawide::ui_size((w, h));
            assert_eq!(ui, larp_game::settings::ui_plane(w, h));
            assert_eq!(backbuffer_budget_for(w, h, Some(ui)), Some(expected), "{w}x{h}");
        }
        assert_eq!(backbuffer_budget_for(3440, 1440, Some((6450, 2700))), Some(0x0B60_0000));
        assert_eq!(backbuffer_budget_for(3840, 2160, Some((3840, 2160))), Some(0x0800_0000));
    }

    #[test]
    fn the_ui_plane_is_the_size_larp_ultrawide_lays_the_ui_out_at() {
        let def = larp_game::settings::SETTINGS
            .iter()
            .find(|s| s.key == "resolution")
            .unwrap();
        for c in def.choices {
            let (w, h) = larp_game::settings::size_of(c.value);
            if !larp_game::settings::title_lists(w, h) {
                assert_eq!(
                    larp_game::settings::ui_plane(w, h),
                    larp_ultrawide::ui_size((w, h)),
                    "{}",
                    c.text
                );
            }
        }
    }
}

#[cfg(test)]
mod wave6i_tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, AtomicU64};
    use std::sync::{Arc, Barrier, Mutex};

    /// Tests that move the process-global table state take turns.
    static GLOBALS: Mutex<()> = Mutex::new(());

    fn globals() -> std::sync::MutexGuard<'static, ()> {
        GLOBALS.lock().unwrap_or_else(|e| e.into_inner())
    }

    // ---- switches ----

    #[test]
    fn every_wave6i_switch_is_default_on_with_the_usual_opt_outs() {
        let switches: [fn(Option<&str>) -> bool; 5] = [
            ttas_spinfix_requested,
            job_futex_requested,
            range_patch_requested,
            stream_pool_12g_requested,
            crate::thread_policy::parse_default_on,
        ];
        for switch in switches {
            for raw in [None, Some(""), Some("1"), Some("on"), Some(" yes "), Some("typo")] {
                assert!(switch(raw), "{raw:?}");
            }
            for raw in ["0", " off ", "FALSE", "No"] {
                assert!(!switch(Some(raw)), "{raw}");
            }
        }
    }

    // ---- TTAS lock, MPMC pop, frame heap ----

    #[repr(C, align(8))]
    struct MockCritSec {
        owner: AtomicU64,
        wait_sema: u64,
        recursion: u32,
        pad: [u32; 2],
        spin_cap: u32,
    }

    #[test]
    fn ttas_critical_section_recursion_and_slow_wait() {
        let mut cs = MockCritSec { owner: AtomicU64::new(CS_FREE_OWNER), wait_sema: 0, recursion: 0, pad: [0; 2], spin_cap: 16 };
        let addr = (&raw mut cs) as usize;
        acquire_critical_section_ttas(addr, 42, |_, _, _| unreachable!());
        assert_eq!(cs.owner.load(Ordering::Relaxed), (42u64 << 32) | 1);
        assert_eq!(cs.recursion, 1);
        acquire_critical_section_ttas(addr, 42, |_, _, _| unreachable!());
        assert_eq!(cs.recursion, 2, "recursive entry only counts");

        let mut held = MockCritSec { owner: AtomicU64::new((99u64 << 32) | 1), wait_sema: 0, recursion: 1, pad: [0; 2], spin_cap: 4 };
        let at = (&raw mut held) as usize;
        let mut slow_calls = 0u32;
        acquire_critical_section_ttas(at, 77, |lock, tid, observed| {
            slow_calls += 1;
            assert_eq!(observed, (99u64 << 32) | 1);
            // SAFETY: the mock section above.
            unsafe {
                (*(lock as *const AtomicU64)).store((u64::from(tid) << 32) | 1, Ordering::Release);
                *((lock + 0x10) as *mut u32) = 1;
            }
            1
        });
        assert_eq!(slow_calls, 1, "the title's slow waiter after the spin budget");
        assert_eq!(held.owner.load(Ordering::Relaxed), (77u64 << 32) | 1);
    }

    #[test]
    fn ttas_lock_is_taken_by_a_spinner_when_the_owner_lets_go() {
        let cs = Arc::new(MockCritSec { owner: AtomicU64::new((5u64 << 32) | 1), wait_sema: 0, recursion: 1, pad: [0; 2], spin_cap: 1024 });
        let at = Arc::as_ptr(&cs) as usize;
        let releaser = {
            let cs = Arc::clone(&cs);
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(1));
                cs.owner.store(CS_FREE_OWNER, Ordering::Release);
            })
        };
        // A slow waiter that just yields and reports "not taken".
        acquire_critical_section_ttas(at, 6, |_, _, _| {
            std::thread::yield_now();
            0
        });
        releaser.join().unwrap();
        assert_eq!(cs.owner.load(Ordering::Relaxed), (6u64 << 32) | 1);
    }

    #[test]
    fn frameheap_padding_matches_wrapping_round_up() {
        for align in [1u64, 2, 3, 16, 48, 96, 192, 256, 1 << 63, u64::MAX] {
            for off in [0u64, 1, 47, 128, u32::MAX as u64, u64::MAX] {
                for sum in [0u64, 1, align - 1, align, u64::MAX - align, u64::MAX - (align - 1), u64::MAX] {
                    let delta = sum.wrapping_sub(off);
                    let expected = if sum % align == 0 {
                        off
                    } else {
                        off.wrapping_add(align - 1).wrapping_sub(sum.wrapping_add(align - 1) % align)
                    };
                    assert_eq!(frameheap_align_up_exact(off, delta, align), expected);
                }
            }
        }
    }

    #[test]
    fn frameheap_lcm_and_bump_cas_match_exact() {
        assert_eq!(frameheap_lcm_exact(0x10, 0x100), Some(0x100));
        assert_eq!(frameheap_lcm_exact(0x30, 0x10), Some(0x30));
        assert_eq!(frameheap_lcm_exact(0x30, 0x20), Some(0x60));
        assert_eq!(frameheap_lcm_exact(0x30, 0x40), Some(0xC0));
        assert_eq!(frameheap_lcm_exact(0x18, 0x10), Some(0x30), "the general GCD path");
        assert_eq!(frameheap_lcm_exact(0, 0x10), None);
        assert_eq!(frameheap_lcm_exact(0x10, 0), None);
        for (a, b) in [(0x30u64, 0x8u64), (0x18, 0x20), (0x60, 0x40), (7, 5)] {
            let lcm = frameheap_lcm_exact(a, b).unwrap();
            assert!(lcm.is_multiple_of(a) && lcm.is_multiple_of(b), "{a:#x} {b:#x}");
        }

        let slot = AtomicU64::new((4096u64 << 32) | 0x10);
        assert_eq!(frameheap_bump_cas(&slot, 0x40, false, 0, 0x100), Some(0x100));
        assert_eq!(slot.load(Ordering::Relaxed) as u32, 0x140);
        assert_eq!(frameheap_bump_cas(&slot, 8192, false, 0, 0x100), None, "full");
        // From the back: the top moves down, aligned.
        let slot = AtomicU64::new((0x1000u64 << 32) | 0x10);
        let at = frameheap_bump_cas(&slot, 0x40, true, 0, 0x100).unwrap();
        assert_eq!(at, 0xF00);
        assert_eq!((slot.load(Ordering::Relaxed) >> 32) as u32, 0xF00);
        // As an address: on the base that stands after the exchange.
        let (base, slot) = (AtomicU64::new(0x7_0000_0000), AtomicU64::new((4096u64 << 32) | 0x10));
        assert_eq!(frameheap_take(&base, &slot, 0x40, false, 0, 0x100), Some(0x7_0000_0100));
        assert_eq!(frameheap_take(&base, &slot, 8192, false, 0, 0x100), None, "full");
        // A bias moves the alignment (address = offset + delta).
        assert_eq!(frameheap_align_up_exact(0x10, 0x8, 0x10), 0x18);
        assert_eq!(frameheap_align_down_exact(0x40, 0x8, 0x30), 0x40 - (0x48 % 0x30));
    }

    #[test]
    fn mpmc_pop_hook_drains_and_returns_zero_when_empty() {
        #[repr(C)]
        struct MockQueue {
            enqueue_pos: AtomicU32,
            dequeue_pos: AtomicU32,
            seqs: [AtomicU32; 2048],
            items: [u64; 2048],
        }
        let mut q = Box::new(MockQueue {
            enqueue_pos: AtomicU32::new(1),
            dequeue_pos: AtomicU32::new(0),
            seqs: std::array::from_fn(|i| AtomicU32::new(i as u32)),
            items: [0u64; 2048],
        });
        assert_eq!(std::mem::offset_of!(MockQueue, items), 0x2008);
        q.items[0] = 0xDEAD_BEEF;
        q.seqs[0].store(1, Ordering::Release);
        let at = (&raw mut *q) as usize;
        assert_eq!(mpmc_pop_hook(at), 0xDEAD_BEEF);
        assert_eq!(q.seqs[0].load(Ordering::Acquire), MPMC_RING_STRIDE);
        assert_eq!(mpmc_pop_hook(at), 0, "empty");
    }

    #[test]
    fn spin_sites_skip_only_the_mismatched_prologue() {
        let mut fixes = larp_game::hooks::hooks(RETAIL_BUILD).unwrap().spin_fixes.unwrap();
        fixes.critical_lock.rva = 0x100;
        fixes.mpmc_pop.rva = 0x200;
        fixes.frameheap_alloc.rva = 0x300;
        let sites = [fixes.critical_lock, fixes.mpmc_pop, fixes.frameheap_alloc];
        for bad in sites {
            // A page of its own each round, never executed and never freed.
            let page: &'static mut [u8] = vec![0u8; 0x2000].leak();
            let base = page.as_mut_ptr() as usize;
            for site in sites {
                page[site.rva..site.rva + site.entry.len()].copy_from_slice(site.entry);
            }
            page[bad.rva + bad.entry.len() - 1] ^= 1;
            let original = AtomicUsize::new(0);
            // SAFETY: synthetic sites in our own buffer; nothing runs them.
            let results = unsafe { install_spin_sites(base, &fixes, &original, false) };
            // SAFETY: re-borrow the buffer the loader wrote through `base`.
            let page = unsafe { std::slice::from_raw_parts(base as *const u8, 0x2000) };
            for (site, result) in sites.into_iter().zip(results) {
                if site.rva == bad.rva {
                    assert!(matches!(result, Err(larp_loader::DetourError::OtherCode(_))), "{result:?}");
                    assert_eq!(page[site.rva], site.entry[0], "left as it was");
                } else {
                    result.unwrap();
                    assert_eq!(page[site.rva], 0xE9, "a jump to the host version");
                }
            }
            assert_eq!(original.load(Ordering::Acquire) != 0, bad.rva != fixes.frameheap_alloc.rva);
        }
    }

    /// TrueKeys draws its trigger pressure bar with the title's own functions, once the
    /// first ten bytes of each are the title's.
    #[test]
    fn with_truekeys_the_lock_stays_the_titles() {
        let mut fixes = larp_game::hooks::hooks(RETAIL_BUILD).unwrap().spin_fixes.unwrap();
        fixes.critical_lock.rva = 0x100;
        fixes.mpmc_pop.rva = 0x200;
        fixes.frameheap_alloc.rva = 0x300;
        // Never executed and never freed.
        let page: &'static mut [u8] = vec![0u8; 0x2000].leak();
        let base = page.as_mut_ptr() as usize;
        for site in [fixes.critical_lock, fixes.mpmc_pop, fixes.frameheap_alloc] {
            page[site.rva..site.rva + site.entry.len()].copy_from_slice(site.entry);
        }
        let original = AtomicUsize::new(0);
        // SAFETY: synthetic sites in our own buffer; nothing runs them.
        let results = unsafe { install_spin_sites(base, &fixes, &original, true) };
        assert!(results.iter().all(Result::is_ok), "{results:?}");
        // SAFETY: re-borrow the buffer the loader wrote through `base`.
        let page = unsafe { std::slice::from_raw_parts(base as *const u8, 0x2000) };
        let lock = fixes.critical_lock;
        assert_eq!(page[lock.rva..lock.rva + lock.entry.len()], *lock.entry, "as TrueKeys knows it");
        for site in [fixes.mpmc_pop, fixes.frameheap_alloc] {
            assert_eq!(page[site.rva], 0xE9, "a jump to the host version");
        }
    }

    #[test]
    fn missing_title_tls_uses_the_thread_id_thunk() {
        extern "system" fn get_tid() -> u32 {
            731
        }
        let fixes = larp_game::hooks::hooks(RETAIL_BUILD).unwrap().spin_fixes.unwrap();
        let base = get_tid as *const () as usize - fixes.get_current_tid;
        assert_eq!(resolve_title_tid(&SpinFixState { fixes, base, tls_index: None }), 731);
    }

    // ---- SysDependency futex ----

    #[test]
    fn sysdep_sites_are_the_ones_larp_more_better_verified() {
        // The wait's call is to the title's WaitForSingleObject thunk.
        assert_eq!(SYSDEP_WAIT_OLD[..4], [0x48, 0x8B, 0x4E, 0x18], "mov rcx, [rsi+18h]");
        assert_eq!(SYSDEP_WAIT_OLD[4], 0xE8);
        let rel = i32::from_le_bytes(SYSDEP_WAIT_OLD[5..].try_into().unwrap());
        assert_eq!((SYSDEP_WAIT as i64 + 9 + i64::from(rel)) as usize, SYSDEP_WAIT_THUNK);
        // The wake's prologue reads the worker count the replacement reads.
        assert_eq!(SYSDEP_WAKE_ENTRY[10..13], [0x8B, 0x71, 0x14], "mov esi, [rcx+14h]");
        // The stub: mov rcx, rsi; jmp [rip+0]; the wait's address.
        let stub = sysdep_wait_stub(0x1122_3344_5566_7788);
        assert_eq!(stub[..9], [0x48, 0x89, 0xF1, 0xFF, 0x25, 0, 0, 0, 0]);
        assert_eq!(u64::from_le_bytes(stub[9..].try_into().unwrap()), 0x1122_3344_5566_7788);
        assert_eq!(stub.len(), 17);
    }

    #[test]
    fn futex_wake_claims_sleepers_and_wakes_them_once() {
        if !job_futex_enabled() {
            return;
        }
        #[repr(C, align(64))]
        struct Slot {
            pad: [u32; 4],
            awake: AtomicU32,
            rest: [u32; 11],
        }
        let slots: Vec<Slot> = [1u32, 0, 0, 1, 0]
            .iter()
            .map(|&a| Slot { pad: [0; 4], awake: AtomicU32::new(a), rest: [0; 11] })
            .collect();
        assert_eq!(std::mem::size_of::<Slot>(), SYSDEP_SLOT_STRIDE);
        #[repr(C)]
        struct Pool {
            slots: usize,
            pad: [u32; 3],
            n: u32,
        }
        let pool = Pool { slots: slots.as_ptr() as usize, pad: [0; 3], n: slots.len() as u32 };
        assert_eq!(std::mem::offset_of!(Pool, n), 0x14);
        SYSDEP_FUTEX_READY.store(true, Ordering::Release);
        // Ask for 4: two are awake, so two sleepers are claimed.
        sysdep_wake_workers(&raw const pool as usize, 4);
        let awake: Vec<u32> = slots.iter().map(|s| s.awake.load(Ordering::SeqCst)).collect();
        assert_eq!(awake.iter().sum::<u32>(), 4, "{awake:?}");
        // Ask for 2 with four awake: nobody more.
        sysdep_wake_workers(&raw const pool as usize, 2);
        assert_eq!(slots.iter().map(|s| s.awake.load(Ordering::SeqCst)).sum::<u32>(), 4);
        // A single request must notice an awake worker even at the tail.
        for slot in &slots {
            slot.awake.store(0, Ordering::SeqCst);
        }
        slots[4].awake.store(1, Ordering::SeqCst);
        sysdep_wake_workers(&raw const pool as usize, 1);
        assert_eq!(slots.iter().map(|s| s.awake.load(Ordering::SeqCst)).sum::<u32>(), 1);
        slots[4].awake.store(0, Ordering::SeqCst);
        sysdep_wake_workers(&raw const pool as usize, 1);
        assert_eq!(slots[0].awake.load(Ordering::SeqCst), 1);
        assert_eq!(slots.iter().map(|s| s.awake.load(Ordering::SeqCst)).sum::<u32>(), 1);
        SYSDEP_FUTEX_READY.store(false, Ordering::Release);
    }

    mod linked_recheck {
        use super::super::{job_futex_enabled, sysdep_worker_wait};
        use crate::thread_policy::linked_recheck_enabled;
        use crate::thread_policy::sysdep_fake::{Pool, Worker};

        fn sleeper(linked: &Pool) -> Option<(Pool, Worker)> {
            if !(job_futex_enabled() && linked_recheck_enabled()) {
                return None;
            }
            let local = Pool::new(1);
            local.link_to(Some(linked));
            let worker = Worker::of(Some(&local));
            worker.set_awake(0);
            Some((local, worker))
        }

        #[test]
        fn a_worker_about_to_sleep_stays_awake_for_a_published_linked_job() {
            let linked = Pool::new(1);
            let Some((_local, worker)) = sleeper(&linked) else { return };
            linked.push(1, 0xABC);
            sysdep_worker_wait(worker.at());
            assert_eq!(worker.awake(), 1);
            assert_eq!(linked.pop(1), Some(0xABC));
        }

        #[test]
        fn a_worker_with_only_an_unpublished_linked_slot_goes_to_sleep() {
            let linked = Pool::new(1);
            let Some((_local, worker)) = sleeper(&linked) else { return };
            let _pos = linked.reserve(0);
            // Sleeps until the backstop timeout: nobody wakes it.
            sysdep_worker_wait(worker.at());
            assert_eq!(worker.awake(), 0);
        }

        #[test]
        fn a_worker_whose_pool_is_unlinked_goes_to_sleep() {
            let linked = Pool::new(1);
            let Some((local, worker)) = sleeper(&linked) else { return };
            linked.push(0, 1);
            local.link_to(None);
            sysdep_worker_wait(worker.at());
            assert_eq!(worker.awake(), 0);
        }
    }

    // ---- global tables ----

    #[test]
    fn lock_shard_is_default_on_with_the_usual_opt_outs() {
        assert!(lock_shard_requested(None));
        for on in ["1", "on", "yes", "", " true "] {
            assert!(lock_shard_requested(Some(on)), "{on:?}");
        }
        for off in ["0", "off", "FALSE", " no "] {
            assert!(!lock_shard_requested(Some(off)), "{off:?}");
        }
        assert_eq!(global_table_stripe(true, 61), 61);
        assert_eq!(global_table_stripe(false, 61), 0);
    }

    #[test]
    fn six_binders_publish_once_per_reset_even_when_the_byte_repeats() {
        let gate = GlobalTableGate::new();
        let barrier = Barrier::new(6);
        let written = AtomicBool::new(false);
        let payload = AtomicUsize::new(0);
        let drains = AtomicUsize::new(0);
        let failures = AtomicUsize::new(0);
        let run = |worker| {
            for frame in 1..=128 {
                barrier.wait();
                if worker == 0 {
                    written.store(false, Ordering::Relaxed);
                    payload.store(0, Ordering::Relaxed);
                }
                barrier.wait();
                let seen = gate.bind(
                    61,
                    || written.load(Ordering::Relaxed),
                    || drains.fetch_add(1, Ordering::Relaxed),
                    || {
                        if !written.load(Ordering::Relaxed) {
                            written.store(true, Ordering::Relaxed);
                            std::thread::yield_now();
                            payload.store(frame, Ordering::Relaxed);
                        }
                        payload.load(Ordering::Relaxed)
                    },
                );
                if seen != frame {
                    failures.fetch_add(1, Ordering::Relaxed);
                }
            }
        };
        std::thread::scope(|scope| {
            for worker in 0..6 {
                scope.spawn(move || run(worker));
            }
        });
        assert_eq!(failures.load(Ordering::Relaxed), 0);
        assert_eq!(drains.load(Ordering::Relaxed), 128);
    }

    #[test]
    fn nested_rewrite_covers_both_stripes_and_leaves_other_blocks_available() {
        let gate = GlobalTableGate::new();
        let never_drain = || panic!("unexpected second drain");
        gate.bind(1, || false, || (), || {
            gate.bind(2, || false, never_drain, || {
                assert!(gate.blocks[1].lock.try_read().is_err());
                assert!(gate.blocks[2].lock.try_read().is_err());
                gate.bind(1, || panic!("already held"), never_drain, || ());
                std::thread::scope(|scope| {
                    scope.spawn(|| {
                        gate.bind(3, || true, never_drain, || {
                            assert!(gate.writer.try_lock().is_err());
                            assert!(gate.blocks[3].lock.try_write().is_ok());
                        })
                    });
                });
            });
        });
        assert_eq!(GLOBAL_TABLE_INSIDE.get(), 0);
        assert!(gate.writer.try_lock().is_ok());
    }

    #[test]
    fn losing_binder_rechecks_and_runs_address_only_bind_outside_writer() {
        let gate = GlobalTableGate::new();
        let probes = AtomicUsize::new(0);
        gate.bind(
            5,
            || probes.fetch_add(1, Ordering::Relaxed) != 0,
            || panic!("completed block drained twice"),
            || assert!(gate.writer.try_lock().is_ok()),
        );
        assert_eq!(probes.load(Ordering::Relaxed), 2);
    }

    /// A bind of a block being rewritten waits for the rewrite (no null
    /// entry), while binds of other, written blocks go through meanwhile.
    #[test]
    fn a_bind_waits_for_its_blocks_rewrite_but_not_for_other_blocks() {
        let gate = GlobalTableGate::new();
        let written = [AtomicBool::new(false), AtomicBool::new(true)];
        let entry = AtomicUsize::new(0);
        let (started, finish) = (Barrier::new(2), Barrier::new(2));
        std::thread::scope(|scope| {
            scope.spawn(|| {
                gate.bind(7, || written[0].load(Ordering::Relaxed), || (), || {
                    // The title's rewrite: null entry first, then the view.
                    entry.store(0, Ordering::Relaxed);
                    written[0].store(true, Ordering::Relaxed);
                    started.wait();
                    finish.wait();
                    entry.store(0xABC, Ordering::Relaxed);
                })
            });
            started.wait();
            // Another block's bind is not held up by block 7's rewrite.
            assert_eq!(gate.bind(8, || written[1].load(Ordering::Relaxed), || (), || 8), 8);
            let reader = scope.spawn(|| gate.bind(7, || written[0].load(Ordering::Relaxed), || (), || entry.load(Ordering::Relaxed)));
            std::thread::sleep(std::time::Duration::from_millis(20));
            finish.wait();
            assert_eq!(reader.join().unwrap(), 0xABC, "read the entry mid-rewrite");
        });
    }

    #[test]
    fn global_table_fast_path_recovers_seq_on_panic_and_never_tears_under_churn() {
        let gate = GlobalTableGate::new();
        // Verify SeqGuard and InsideGuard restore state even if a rewrite panics.
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            gate.bind(4, || false, || (), || panic!("synthetic rewrite panic"));
        }));
        assert!(panicked.is_err());
        assert_eq!(GLOBAL_TABLE_INSIDE.get(), 0);
        assert_eq!(gate.blocks[4].seq.load(Ordering::Acquire) & 1, 0);
        // After panic, `lock` is poisoned (not held) and readers on the fast
        // path still skip the RwLock cleanly (`Poisoned`, never `WouldBlock`).
        gate.bind(4, || true, || panic!("no drain"), || {
            assert!(matches!(
                gate.blocks[4].lock.try_write(),
                Err(std::sync::TryLockError::Poisoned(_))
            ));
        });
        // On a healthy rewritten stripe, the fast path leaves the lock free.
        gate.bind(5, || false, || (), || ());
        gate.bind(5, || true, || panic!("no drain"), || {
            assert!(gate.blocks[5].lock.try_write().is_ok());
        });

        // Hammer concurrent resets and reads across 6 threads on one hot stripe.
        // Between frames the barrier models the title's recording drain before
        // clearing `written`; during each frame, 5 readers race the writer
        // setting `written = true` mid-rewrite and then hammer the lock-free
        // fast path after the writer publishes.
        let barrier = Barrier::new(6);
        let written = AtomicBool::new(false);
        let entry = AtomicUsize::new(0);
        let torn = AtomicUsize::new(0);
        let gate_ref = &gate;
        let barrier_ref = &barrier;
        let written_ref = &written;
        let entry_ref = &entry;
        let torn_ref = &torn;
        std::thread::scope(|scope| {
            for worker in 0..6usize {
                scope.spawn(move || {
                    for frame in 1..=256usize {
                        barrier_ref.wait();
                        if worker == 0 {
                            written_ref.store(false, Ordering::Release);
                            entry_ref.store(0, Ordering::Relaxed);
                        }
                        barrier_ref.wait();
                        if worker == 0 {
                            gate_ref.bind(9, || written_ref.load(Ordering::Relaxed), || (), || {
                                if !written_ref.load(Ordering::Relaxed) {
                                    entry_ref.store(0, Ordering::Relaxed);
                                    written_ref.store(true, Ordering::Release);
                                    std::thread::yield_now();
                                    entry_ref.store(frame, Ordering::Release);
                                }
                            });
                        } else {
                            let observed = gate_ref.bind(
                                9,
                                || written_ref.load(Ordering::Relaxed),
                                || (),
                                || {
                                    if !written_ref.load(Ordering::Relaxed) {
                                        entry_ref.store(0, Ordering::Relaxed);
                                        written_ref.store(true, Ordering::Release);
                                        std::thread::yield_now();
                                        entry_ref.store(frame, Ordering::Release);
                                    }
                                    entry_ref.load(Ordering::Acquire)
                                },
                            );
                            if observed != frame {
                                torn_ref.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                        barrier_ref.wait();
                        // Post-publish fast path: every reader must see `frame` without draining or locking.
                        let observed = gate_ref.bind(
                            9,
                            || written_ref.load(Ordering::Relaxed),
                            || panic!("unexpected drain on written block"),
                            || entry_ref.load(Ordering::Acquire),
                        );
                        if observed != frame {
                            torn_ref.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                });
            }
        });
        assert_eq!(torn.load(Ordering::Relaxed), 0);
        assert_eq!(gate.blocks[9].seq.load(Ordering::Acquire) & 1, 0);
    }

    #[test]
    fn for_each_physical_chunk_skips_virtuals_and_matches_all_counts() {
        for (virtuals, physicals) in [(0usize, 0usize), (2, 1), (3, STACK_PHYSICAL_CHUNKS), (1, STACK_PHYSICAL_CHUNKS + 1)] {
            let total = virtuals + physicals;
            let mut map = vec![0u8; 16 + 24 * total];
            map[0] = virtuals as u8;
            map[1] = physicals as u8;
            for i in 0..total {
                let off = 16 + 24 * i;
                map[off + 8..off + 16].copy_from_slice(&(0x1000u64 + i as u64 * 0x100).to_le_bytes());
                map[off + 16..off + 24].copy_from_slice(&(0x10u64 + i as u64).to_le_bytes());
            }
            let mut got = Vec::new();
            // SAFETY: synthetic map owns all header and chunk bytes for the call.
            unsafe {
                for_each_physical_chunk(map.as_ptr(), |dest, size| got.push((dest, size)));
            }
            let expected: Vec<_> = (virtuals..total)
                .map(|i| (0x1000 + i * 0x100, 0x10 + i))
                .collect();
            assert_eq!(got, expected);
        }
    }

    #[test]
    fn a_written_block_binds_without_the_writer() {
        let _g = globals();
        let bytes = Box::new([0u8; 128]);
        GLOBAL_TABLE_WRITTEN[0].store(bytes.as_ptr() as usize, Ordering::Relaxed);
        GLOBAL_TABLE_WRITTEN[1].store(62, Ordering::Release);
        let bytes = Box::into_raw(bytes);
        // SAFETY: the test's own array of block bytes.
        unsafe { (*bytes)[9] = 1 };
        assert!(global_block_written(9));
        assert!(!global_block_written(10));
        assert!(!global_block_written(100), "past the build's blocks");
        let writer = GLOBAL_TABLE_GATE.writer.lock().unwrap();
        let bound = GLOBAL_TABLE_GATE.bind(9, || global_block_written(9), || panic!("drained"), || 9);
        assert_eq!(bound, 9);
        drop(writer);
        GLOBAL_TABLE_WRITTEN[1].store(0, Ordering::Release);
        GLOBAL_TABLE_WRITTEN[0].store(0, Ordering::Relaxed);
        // SAFETY: from `Box::into_raw` above; nothing reads it any more.
        drop(unsafe { Box::from_raw(bytes) });
    }

    // ---- range patch, mip clamp ----

    #[test]
    fn range_init_heads_store_capacity_minus_two_and_one_into_the_heads() {
        let r = larp_game::hooks::hooks(RETAIL_BUILD).unwrap().range_allocator.unwrap();
        let disp = |at: usize| i32::from_le_bytes(RANGE_INIT_HEADS_CODE[at..at + 4].try_into().unwrap()) as isize;
        // mov ecx, [rip+d] (6 bytes): the capacity.
        assert_eq!(RANGE_INIT_HEADS_CODE[..2], [0x8B, 0x0D]);
        assert_eq!((RANGE_INIT_HEADS + 6).wrapping_add_signed(disp(2)), r.capacity);
        // lea edx, [rcx-2]; dec ecx.
        assert_eq!(RANGE_INIT_HEADS_CODE[6..11], [0x8D, 0x51, 0xFE, 0xFF, 0xC9]);
        // mov [rip+d], dx (ends at 18): head_a; mov [rip+d], cx (ends at 25): head_b.
        assert_eq!(RANGE_INIT_HEADS_CODE[11..14], [0x66, 0x89, 0x15]);
        assert_eq!((RANGE_INIT_HEADS + 18).wrapping_add_signed(disp(14)), r.head_a);
        assert_eq!(RANGE_INIT_HEADS_CODE[18..21], [0x66, 0x89, 0x0D]);
        assert_eq!((RANGE_INIT_HEADS + 25).wrapping_add_signed(disp(21)), r.head_b);
        // The patched byte is LMB's `title+0xAD52E2`.
        let p = r.is_free_node_head;
        assert_eq!(p.rva + p.old.len() - 2, 0xAD_52E2);
    }

    #[test]
    fn mip_job_clamp_passes_through_until_the_pool_is_unlocked() {
        static SEEN: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
        extern "system" fn original(a: u64, b: u64, c: u64, d: u64) -> usize {
            for (s, v) in SEEN.iter().zip([a, b, c, d]) {
                s.store(v, Ordering::SeqCst);
            }
            0x77
        }
        let seen = || SEEN.each_ref().map(|s| s.load(Ordering::SeqCst));
        MIP_JOB_ALLOC_ORIG.store(original as *const () as usize, Ordering::Release);
        let huge = 6u64 << 30;
        assert!(!larp_core::phase::stream_pool_unlock_applied());
        assert_eq!(mip_job_alloc_clamped(huge, 1, 2, 3), 0x77);
        assert_eq!(seen(), [huge, 1, 2, 3], "untouched before the unlock");
        larp_core::phase::set_stream_pool_unlock_applied(true);
        assert_eq!(mip_job_alloc_clamped(huge, 4, 5, 6), 0x77);
        assert_eq!(seen(), [0x7FFF << 16, 4, 5, 6], "clamped, the rest untouched");
        assert_eq!(mip_job_alloc_clamped(0x2_0000, 7, 8, 9), 0x77);
        assert_eq!(seen()[0], 0x2_0000, "small values pass");
        larp_core::phase::set_stream_pool_unlock_applied(false);
        MIP_JOB_ALLOC_ORIG.store(0, Ordering::Release);
        assert!(!mip_clamp_installed(), "no test places the detour");
    }
}
