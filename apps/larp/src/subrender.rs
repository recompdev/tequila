//! Five recording threads with active async compute. When it is off,
//! `LARP_SUBRENDER_WORKERS` can request up to eight. Also installs
//! a Dynamic LPT render-phase scheduler, 4-way Lighting phase split, phase 11
//! split, and critical-path thread priority boost (Lighting & RT phase 78) on
//! byte-verified retail `1.0.2.1`.
//!
//! Dynamic LPT scheduling, ready-aware worker pop, 4-way Lighting split,
//! phase 11 split, and RT phase 78 boost are adapted from `larp-more-better` /
//! `cuddlyblanket/larp-frontier` (GPL-3.0-or-later).
//!
//! The title records its parallel render phases on five threads, a count
//! compiled into it: its per-thread data are static arrays of five (by the
//! index byte in the thread's TLS block) or six (by index + flag, the
//! render thread first), addressed from some four thousand instructions,
//! and a setter called off those threads changes all six elements with
//! code written out six times. What is done about each, before the title
//! runs (the arrays first, the count last):
//!
//! 1. Every such array is moved to memory near the image with room behind
//!    it, and every instruction that addresses it is aimed there
//!    (`larp_loader::move_data`, which finds them itself and refuses on
//!    a count the build's table does not give). The first elements stay as
//!    they are laid out, so the title's code for its own five is unchanged.
//! 2. An added thread gets an index byte the build never used
//!    (`larp_game::subrender`, `added`), so its elements lie in that
//!    room, and the title's indexed code serves it as written.
//! 3. The setters that change "all six" are detoured to a thunk that runs
//!    each again for every added element (`larp_loader`, `replay`), from
//!    the first start of the recording threads on.
//! 4. What the title counts or encodes by thread: the count itself, the
//!    index byte a thread is given, the waiter's tag in a task's budget
//!    word (the thread's number, so it stays in four bits), the ranks that
//!    have a page reservation, and the mask of slots its contexts take in
//!    the textures' state records (a byte: eight threads at most). A record
//!    has two pointers for each of five such slots; an added thread's are
//!    kept here, by the record's address (`track_cell`).
//! 5. Arrays inside objects (the particle manager's, the async queue's
//!    events, the render-phase objects' viewports): the object is made
//!    longer and the added elements lie behind its end, or the array is
//!    used at its end. Where the title builds or rewrites an array element
//!    by element, with code written out for five, the added elements are
//!    done right after its last (`larp_loader::call_after`): the same
//!    call, or a copy of the last element where the title makes them alike.
//!
//! Async compute is turned off by the title's own switch: each recording
//! thread would have a second context for it, and the title has twelve
//! track slots for all its contexts (the render thread's and five threads'
//! two each are eleven).
//!
//! After the arrays are moved, a step that fails leaves the title's count
//! at five: the moved arrays alone change nothing it does.

use std::cell::{Cell, UnsafeCell};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hash, Hasher};
use std::sync::{Condvar, Mutex, OnceLock, RwLock};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};

use larp_game::subrender::{Act, By, Fill, Subrender, Table};

/// The build's recording threads, and the elements it has by slot.
const BUILT: usize = 5;

struct Live {
    table: &'static Subrender,
    base: usize,
    /// Where each of the table's arrays is now.
    homes: Vec<usize>,
    /// The index bytes of the threads added.
    added: &'static [u8],
}

static LIVE: OnceLock<Live> = OnceLock::new();

/// The element of an added thread (its number among the added ones, its
/// index byte) in an array addressed by `by`.
fn element(by: By, k: usize, index: u8) -> usize {
    match by {
        By::Slot => index as usize + 1,
        By::Worker => index as usize,
        By::Thread | By::Rank => BUILT + k,
    }
}

/// The elements the build has in an array, and the elements it gets.
fn elements(by: By, highest: u8) -> (usize, usize) {
    match by {
        By::Slot => (BUILT + 1, highest as usize + 2),
        By::Worker => (BUILT, highest as usize + 1),
        By::Thread | By::Rank => (BUILT, 16),
    }
}

/// The bytes a moved array gets: every row where it is, and the last one
/// as long as the highest element needs.
fn room(t: &Table, highest: u8) -> usize {
    let (built, all) = elements(t.by, highest);
    t.len - built * t.stride + all * t.stride
}

impl Live {
    /// Calls `each` with the address of every added thread's element in
    /// every row of array `i`, and of the build's last element in that row.
    fn added_elements(&self, i: usize, mut each: impl FnMut(usize, usize)) {
        let t = &self.table.tables[i];
        let (built, _) = elements(t.by, 0);
        for &row in t.rows {
            let first = self.homes[i] + row;
            for (k, &index) in self.added.iter().enumerate() {
                each(first + element(t.by, k, index) * t.stride, first + (built - 1) * t.stride);
            }
        }
    }
}

const SHARDS: usize = 64;
/// Total thread-local `track_cell` cache entries, arranged as
/// [`TRACK_CACHE_SETS`] sets of [`TRACK_CACHE_WAYS`] ways (same footprint as
/// the old 4096-entry direct-mapped cache: 64 KiB per thread).
const TRACK_CACHE_LEN: usize = 4096;
/// Ways per set. Two records whose addresses alias one set no longer evict
/// each other on every alternate lookup (open-world driving touches ~20k
/// records a frame), so a miss falls through to the shared `TRACK` shard lock
/// far less often.
const TRACK_CACHE_WAYS: usize = 2;
const TRACK_CACHE_SETS: usize = TRACK_CACHE_LEN / TRACK_CACHE_WAYS;
const VIEW_CACHE_LEN: usize = 64;

#[derive(Default)]
struct RecordHasher(u64);

impl Hasher for RecordHasher {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.write_usize(byte as usize);
        }
    }

    fn write_usize(&mut self, word: usize) {
        self.0 = (self.0.rotate_left(5) ^ word as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

type RecordMap<K, V> = HashMap<K, V, BuildHasherDefault<RecordHasher>>;

#[repr(align(64))]
struct Shard<K, V>(RwLock<Option<RecordMap<K, V>>>);

impl<K: Copy + Eq + Hash, V: Copy> Shard<K, V> {
    const EMPTY: Self = Self(RwLock::new(None));

    fn get(&self, key: K) -> Option<V> {
        self.0.read().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&key).copied()
    }

    #[cold]
    fn get_or_make(&self, key: K, make: impl FnOnce() -> V) -> V {
        if let Some(value) = self.get(key) {
            return value;
        }
        let mut map = self.0.write().unwrap_or_else(|e| e.into_inner());
        *map.get_or_insert_with(Default::default).entry(key).or_insert_with(make)
    }
}

fn cache_slot(hash: u64, len: usize) -> usize {
    // Take high bits so regularly spaced records don't all hit one slot.
    (hash.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> (64 - len.ilog2())) as usize
}

type TrackCells = [AtomicU64; 6];
type ViewKey = (usize, usize, usize);

type TrackSlot = Cell<(usize, Option<&'static TrackCells>)>;
/// One 32-byte set: way 0 is the most recently used, way 1 the eviction victim.
type TrackSet = [TrackSlot; TRACK_CACHE_WAYS];

thread_local! {
    static TRACK_CACHE: [TrackSet; TRACK_CACHE_SETS] =
        const { [const { [const { Cell::new((0, None)) }; TRACK_CACHE_WAYS] }; TRACK_CACHE_SETS] };
    static VIEW_CACHE: [Cell<(ViewKey, usize)>; VIEW_CACHE_LEN] =
        const { [const { Cell::new(((0, 0, 0), 0)) }; VIEW_CACHE_LEN] };
}

/// The pointers a texture's state record would hold for the queue slots
/// behind the build's five (two for each: `first_use_rec`, `worker_xrec`),
/// by the record's address. A record's cells are never taken away: the
/// title clears a record it allocates, and so are they then.
static TRACK: [Shard<usize, &'static TrackCells>; SHARDS] = [const { Shard::EMPTY }; SHARDS];

/// Looks `entry` up in one 2-way LRU set, calling `miss` (and inserting its
/// result as most recently used, evicting the least recently used way) only
/// when neither way holds it. A hit in way 1 is promoted to way 0, so two
/// records alternating on one set both stay cached. A record's cells are
/// never freed or moved, so a cached pointer never needs invalidating.
#[inline]
fn track_cache_lookup(set: &TrackSet, entry: usize, miss: impl FnOnce() -> &'static TrackCells) -> &'static TrackCells {
    let mru = set[0].get();
    if mru.0 == entry && let Some(cells) = mru.1 {
        return cells;
    }
    let lru = set[1].get();
    if lru.0 == entry && let Some(cells) = lru.1 {
        set[1].set(mru);
        set[0].set(lru);
        return cells;
    }
    let cells = miss();
    set[1].set(mru);
    set[0].set((entry, Some(cells)));
    cells
}

/// Where record `entry` keeps pointer `kind` (0, 1) of queue slot `slot`
/// (5 to 7).
extern "C" fn track_cell(entry: usize, slot: usize, kind: usize) -> *const AtomicU64 {
    let at = ((slot - BUILT) * 2 + kind).min(5);
    let cells = TRACK_CACHE.with(|cache| {
        let set = &cache[cache_slot((entry >> 4) as u64, TRACK_CACHE_SETS)];
        track_cache_lookup(set, entry, || {
            TRACK[(entry >> 6) & (SHARDS - 1)].get_or_make(entry, || Box::leak(Box::new([const { AtomicU64::new(0) }; 6])))
        })
    });
    &cells[at]
}

/// After the title cleared a record it just allocated (`entry`).
fn track_made(entry: usize, _: usize) {
    // A positive TLS hit names permanent cells, even after record reuse.
    // On a miss another recorder may have made them: still check the
    // shared shard, without allocating a record or caching a negative.
    let cached = TRACK_CACHE.with(|cache| {
        let set = &cache[cache_slot((entry >> 4) as u64, TRACK_CACHE_SETS)];
        set.iter().find_map(|slot| {
            let (key, cells) = slot.get();
            if key == entry { cells } else { None }
        })
    });
    if let Some(cells) = cached.or_else(|| TRACK[(entry >> 6) & (SHARDS - 1)].get(entry)) {
        for cell in cells {
            cell.store(0, Ordering::Relaxed);
        }
    }
}

/// A view as the title keeps it (`rage_tex_view`): the texture at +8, the
/// range of its last transition at +0x12, its descriptor at +0x18.
#[repr(C, align(16))]
struct View([u8; 32]);

/// An added thread's views of the shadow maps' depth targets, by the row,
/// the thread and the target.
static SHADOW_VIEWS: [Shard<ViewKey, usize>; SHARDS] = [const { Shard::EMPTY }; SHARDS];

/// The view of target `index` of the row at `row` for the thread whose
/// index byte is `scaled / 16`. The title's five views of a target differ
/// in nothing but the range each thread writes before it uses its own
/// (they have one descriptor), and a use begins and ends within one call
/// on one thread: an added thread's is a copy of the first thread's, taken
/// again at every use so that it follows the title's making the views anew.
extern "C" fn shadow_view(row: usize, scaled: usize, index: usize) -> usize {
    let key = (row, scaled >> 4, index);
    let view = VIEW_CACHE.with(|cache| {
        let mut hash = RecordHasher::default();
        hash.write_usize(row >> 3);
        hash.write_usize(key.1);
        hash.write_usize(index);
        let cached = &cache[cache_slot(hash.finish(), VIEW_CACHE_LEN)];
        let (known, view) = cached.get();
        if known == key && view != 0 {
            return view;
        }
        let shard = (hash.finish() >> 48) as usize & (SHARDS - 1);
        let view = SHADOW_VIEWS[shard].get_or_make(key, || Box::into_raw(Box::new(View([0; 32]))) as usize);
        cached.set((key, view));
        view
    });
    unsafe {
        let first = *((*(row as *const usize) + index * 8) as *const usize);
        std::ptr::copy_nonoverlapping(first as *const u8, view as *mut u8, 32);
    }
    view
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearing_reused_record_preserves_cached_cells() {
        let entry = 0x1234_5680;
        let cells: [&AtomicU64; 6] = std::array::from_fn(|n| {
            // SAFETY: track_cell returns a cell in the record's leaked allocation.
            unsafe { &*track_cell(entry, BUILT + n / 2, n % 2) }
        });
        for cell in cells {
            cell.store(17, Ordering::Relaxed);
        }
        std::thread::spawn(move || track_made(entry, 0)).join().unwrap();
        for (n, cell) in cells.into_iter().enumerate() {
            assert_eq!(cell.load(Ordering::Relaxed), 0);
            assert_eq!(std::ptr::from_ref(cell), track_cell(entry, BUILT + n / 2, n % 2));
            cell.store(23, Ordering::Relaxed);
        }
        track_made(entry, 0);
        assert!(cells.iter().all(|cell| cell.load(Ordering::Relaxed) == 0));
    }

    #[test]
    fn cached_shadow_view_is_copied_again_for_each_use() {
        let original = [1u8; 32];
        let replacement = [2u8; 32];
        let mut targets = [original.as_ptr() as usize];
        let target = targets.as_mut_ptr();
        let row = target as usize;
        let row = std::ptr::from_ref(&row) as usize;

        let view = shadow_view(row, BUILT * 16, 0);
        // SAFETY: shadow_view returns a live 32-byte view, read here by its owner.
        assert_eq!(unsafe { (view as *const [u8; 32]).read() }, original);
        // SAFETY: target points to the first slot of targets above.
        unsafe { target.write(replacement.as_ptr() as usize) };
        assert_eq!(shadow_view(row, BUILT * 16, 0), view);
        // SAFETY: the same view was refreshed by shadow_view.
        assert_eq!(unsafe { (view as *const [u8; 32]).read() }, replacement);
        assert_ne!(shadow_view(row, (BUILT + 1) * 16, 0), view);
    }

    #[test]
    fn asked_with_expands_workers_even_if_stale_settings_had_async_compute_on() {
        // When expanded workers (>5) are selected, `place` patches `g_rdev_async_compute_enabled_q = 0`
        // AND `settings::force_async_compute_off()` holds the title settings block field `+0x4f0 = 0`,
        // so the title uses 1 context slot per worker (`1 + 8 = 9 <= 12`, zero RT BLAS drops) even if
        // an older `settings.ini` left `async_compute_enabled = on`.
        // Users can still explicitly request 5 workers (`LARP_SUBRENDER_WORKERS=5`), and CPUs that
        // `default_workers` keeps at the built-in count pass `most = 5`, title async compute untouched.
        let title = Some(true);
        assert_eq!(asked_with(8, None, None, None, title), Some(8));
        assert_eq!(asked_with(8, Some("auto"), None, None, title), Some(8));
        assert_eq!(asked_with(8, Some("auto"), Some("0"), None, title), Some(8));
        assert_eq!(asked_with(8, Some("8"), None, None, title), Some(8));
        assert_eq!(asked_with(8, Some("6"), None, None, title), Some(6));
        assert_eq!(asked_with(8, Some("5"), None, None, title), None);
        assert_eq!(asked_with(5, None, None, None, title), None);
        assert_eq!(asked_with(5, Some("auto"), None, None, title), None);
    }

    #[test]
    fn async_compute_active_only_when_explicitly_enabled() {
        assert!(!async_compute_active(None));
        assert!(async_compute_active(Some(true)));
        assert!(!async_compute_active(Some(false)));
    }

    #[test]
    fn default_cap_scales_with_logical_processors() {
        // Async compute unset or on: 5 below 24 threads, 8 from there.
        for title in [None, Some(true)] {
            for logical in [8, 12, 14, 15, 16, 20, 23] {
                assert_eq!(default_workers(8, logical, title, None), None, "{logical} threads, async {title:?}");
            }
            assert_eq!(default_workers(8, 24, title, None), Some(8));
            assert_eq!(default_workers(8, 32, title, None), Some(8));
            assert_eq!(default_workers(5, 24, title, None), None);
        }
    }

    #[test]
    fn default_cap_is_eight_from_16_threads_when_async_compute_is_off() {
        for (title, env) in [(Some(false), None), (None, Some("0")), (Some(true), Some("off"))] {
            for logical in [8, 12, 14, 15] {
                assert_eq!(default_workers(8, logical, title, env), None, "{logical} threads, {title:?}, {env:?}");
            }
            for logical in [16, 20, 23, 24, 32] {
                assert_eq!(default_workers(8, logical, title, env), Some(8), "{logical} threads, {title:?}, {env:?}");
            }
            assert_eq!(default_workers(5, 16, title, env), None);
        }
    }

    #[test]
    fn auto_takes_expanded_workers_when_async_compute_is_unset_or_off() {
        for title in [None, Some(false)] {
            assert_eq!(asked_with(8, Some("auto"), None, None, title), Some(8));
            assert_eq!(asked_with(8, Some("auto"), Some("1"), None, title), Some(8));
            assert_eq!(asked_with(8, Some("auto"), Some("0"), None, title), Some(8));
            assert_eq!(asked_with(8, None, Some("1"), None, title), Some(8));
            assert_eq!(asked_with(8, None, None, None, title), Some(8));
            assert_eq!(asked_with(8, None, None, Some("1"), title), Some(8));
            assert_eq!(asked_with(8, Some("6"), None, None, title), Some(6));
            assert_eq!(asked_with(8, Some("6"), Some("0"), None, title), Some(6));
            assert_eq!(asked_with(8, Some("12"), None, Some("1"), title), Some(8));
            assert_eq!(asked_with(8, Some("5"), None, None, title), None);
            assert_eq!(asked_with(8, Some("3"), None, None, title), None);
            assert_eq!(asked_with(8, Some("invalid"), None, None, title), Some(8));
            assert_eq!(asked_with(5, Some("auto"), None, None, title), None);
        }
    }

    #[test]
    fn track_cell_4096_slot_cache_handles_many_distinct_records() {
        assert_eq!(TRACK_CACHE_LEN, 4096);
        let base_addr = 0x2000_0000usize;
        let ptrs: Vec<*const AtomicU64> = (0..512usize)
            .map(|i| {
                let entry = base_addr + i * 0x80;
                track_cell(entry, BUILT, 0)
            })
            .collect();
        for (i, &first_ptr) in ptrs.iter().enumerate() {
            let entry = base_addr + i * 0x80;
            assert_eq!(track_cell(entry, BUILT, 0), first_ptr);
            assert_ne!(track_cell(entry, BUILT, 1), first_ptr);
        }
    }

    #[test]
    fn lpt_mode_and_hoist_dep_parsing_defaults_and_opt_out() {
        assert_eq!(parse_lpt_mode(None), LptMode::Dynamic);
        assert_eq!(parse_lpt_mode(Some("dynamic")), LptMode::Dynamic);
        assert_eq!(parse_lpt_mode(Some("dyn")), LptMode::Dynamic);
        assert_eq!(parse_lpt_mode(Some("auto")), LptMode::Dynamic);
        assert_eq!(parse_lpt_mode(Some("0")), LptMode::Off);
        assert_eq!(parse_lpt_mode(Some("off")), LptMode::Off);
        assert_eq!(parse_lpt_mode(Some("false")), LptMode::Off);
        assert_eq!(parse_lpt_mode(Some("all")), LptMode::All);
        assert_eq!(parse_lpt_mode(Some("top4")), LptMode::TopN(4));
        assert_eq!(parse_lpt_mode(Some("top6")), LptMode::TopN(6));
        assert_eq!(parse_lpt_mode(Some("10")), LptMode::TopN(10));
        assert_eq!(parse_lpt_mode(Some("99")), LptMode::TopN(32));
        assert_eq!(parse_lpt_mode(Some("garbage")), LptMode::Dynamic);

        assert_eq!(parse_hoist_dep_mode(None), (true, 6, "cap6"));
        assert_eq!(parse_hoist_dep_mode(Some("cap6")), (true, 6, "cap6"));
        assert_eq!(parse_hoist_dep_mode(Some("cap5")), (true, 5, "cap5"));
        assert_eq!(parse_hoist_dep_mode(Some("cap7")), (true, 7, "cap7"));
        assert_eq!(parse_hoist_dep_mode(Some("ready")), (true, 128, "ready"));
        assert_eq!(parse_hoist_dep_mode(Some("off")), (false, 128, "off"));
        assert_eq!(parse_hoist_dep_mode(Some("0")), (false, 128, "off"));
    }

    #[test]
    fn dynamic_lpt_orders_heavy_descending_breaks_ties_fifo_and_never_hoists_unready() {
        // (task_ptr, weight_us, fifo_idx)
        // task 100: tiny (400 us), task 101: unready dep (0 us),
        // task 102: 5000 us, task 103: 9000 us, task 104: 5000 us (tie with 102),
        // task 105: 7500 us, task 106: 1200 us (exact threshold), task 107: 1199 us (below threshold).
        let tasks = [
            (100, 400, 0),
            (101, 0, 1),
            (102, 5_000, 2),
            (103, 9_000, 3),
            (104, 5_000, 4),
            (105, 7_500, 5),
            (106, 1_200, 6),
            (107, 1_199, 7),
        ];
        let mut out = [0usize; 8];

        // Dynamic with limit=4 (e.g. 6 workers -> hoist_room=4, keeping 2 FIFO workers):
        // Hoists 103 (9000), 105 (7500), 102 (5000, fifo 2), 104 (5000, fifo 4).
        // Remainder preserves exact FIFO order: 100, 101 (unready), 106, 107.
        let hoisted = lpt_schedule_wave(&tasks, LptMode::Dynamic, 4, &mut out);
        assert_eq!(hoisted, 4);
        assert_eq!(out, [103, 105, 102, 104, 100, 101, 106, 107]);

        // Dynamic with cap6 (limit=6, e.g. 8 workers): only 5 tasks meet >= 1200 us.
        let hoisted = lpt_schedule_wave(&tasks, LptMode::Dynamic, 6, &mut out);
        assert_eq!(hoisted, 5);
        assert_eq!(out, [103, 105, 102, 104, 106, 100, 101, 107]);

        // TopN(2): hoists top 2 strictly by weight with FIFO tie-breaking.
        let hoisted = lpt_schedule_wave(&tasks, LptMode::TopN(2), 2, &mut out);
        assert_eq!(hoisted, 2);
        assert_eq!(out, [103, 105, 100, 101, 102, 104, 106, 107]);

        // Off: strict FIFO identity.
        let hoisted = lpt_schedule_wave(&tasks, LptMode::Off, 6, &mut out);
        assert_eq!(hoisted, 0);
        assert_eq!(out, [100, 101, 102, 103, 104, 105, 106, 107]);
    }

    #[test]
    fn p11_only_inherits_its_waiting_consumers_cost_until_release() {
        assert_eq!(p11_producer_weight(5_000, 9_000, false), 9_000);
        assert_eq!(p11_producer_weight(5_000, 9_000, true), 5_000);
        assert_eq!(p11_producer_weight(9_000, 5_000, false), 9_000);
        let mut out = [0; 3];
        // Only the producer is now ready. B stays blocked at zero weight.
        let tasks = [(1, 7_000, 0), (2, p11_producer_weight(2_000, 8_000, false), 1), (3, 0, 2)];
        assert_eq!(lpt_schedule_wave(&tasks, LptMode::Dynamic, 1, &mut out), 1);
        assert_eq!(out, [2, 1, 3]);
    }

    #[test]
    fn wave_stops_at_sentinel_even_inside_carried_credits() {
        let ring = [10, 11, 12, 0, 14];
        for carried in 0..=ring.len() {
            let mut reads = 0;
            let tasks: Vec<_> = unpinned_wave(ring.len(), carried, |j| {
                reads += 1;
                ring[j]
            }).collect();
            assert_eq!(reads, 4);
            assert_eq!(tasks, &ring[carried.min(3)..3]);
        }
        assert_eq!(unpinned_wave(2, 1, |j| ring[j]).collect::<Vec<_>>(), [11]);
    }

    #[test]
    fn already_ordered_wave_keeps_its_credits_and_fifo_tail() {
        let tasks = [(8, 3500, 0), (6, 3500, 1), (7, 0, 2), (5, 3200, 3)];
        let mut out = [0; 4];
        assert_eq!(lpt_schedule_wave(&tasks, LptMode::Dynamic, 2, &mut out), 2);
        assert_eq!(out, [8, 6, 7, 5]);
    }

    #[test]
    fn bounded_wave_matches_stable_heavy_sort_across_the_full_ring() {
        let tasks: Vec<_> = (0..128).map(|i| (i, ((i * 13) % 17) as u32 * 500, i as u8)).collect();
        for limit in [0, 1, 4, 7, 128] {
            let mut expected: Vec<_> = tasks.iter().filter(|t| t.1 >= LPT_HEAVY_US).map(|t| t.0).collect();
            expected.sort_by_key(|&i| std::cmp::Reverse(tasks[i].1));
            expected.truncate(limit);
            let mut out = [0; 128];
            assert_eq!(lpt_schedule_wave(&tasks, LptMode::Dynamic, limit, &mut out), expected.len());
            let rest: Vec<_> = (0..128).filter(|i| !expected.contains(i)).collect();
            expected.extend(rest);
            assert_eq!(out.as_slice(), expected);
        }
    }

    #[test]
    fn ema_timing_update_and_cold_start_weight_fallback() {
        // Cold start seeds directly with clamped sample.
        assert_eq!(ema_blend(0, 6_400), 6_400);
        assert_eq!(ema_blend(0, 120_000), LPT_EMA_CLAMP_US);

        // Steady-state 7/8 smoothing converges monotonically without overshoot.
        let mut ema = ema_blend(0, 8_000);
        assert_eq!(ema, 8_000);
        ema = ema_blend(ema, 4_000);
        assert_eq!(ema, 7_500); // (8000*7 + 4000) / 8
        for _ in 0..40 {
            ema = ema_blend(ema, 4_000);
        }
        assert!(ema <= 4_050 && ema >= 4_000);

        // A clipped wall-time sample uses ordinary smoothing. One hitch
        // must not make an 8 ms phase outrank a sustained 15 ms phase.
        for spike in [78_800, 220_700, 279_600, u32::MAX] {
            assert_eq!(ema_blend(8_000, spike), 13_250);
        }
        assert_eq!(ema_blend(2_000, 3_999), 2_249);
        let burst = ema_blend(400, 8_000);
        assert!(burst >= DYN_HEAVY_US);
        let mut out = [0; 3];
        let tasks = [(1, 0, 0), (2, 3_500, 1), (3, burst, 2)];
        assert_eq!(lpt_schedule_wave(&tasks, LptMode::Dynamic, 1, &mut out), 1);
        assert_eq!(out, [3, 1, 2]);

        // Cold-start fallback weights (ema == 0).
        assert_eq!(lpt_resolve_weight(0, PhaseSeedKind::Normal, false, false, false, 1, 0x015b_4aa0), 23_000);
        assert_eq!(lpt_resolve_weight(0, PhaseSeedKind::LightA, false, false, false, 1, 0x015b_4aa0), 23_000);
        assert_eq!(lpt_resolve_weight(0, PhaseSeedKind::LightA, true, false, false, 1, 0x015b_4aa0), 11_000);
        assert_eq!(lpt_resolve_weight(0, PhaseSeedKind::LightA, true, true, false, 1, 0x015b_4aa0), 5_000);
        // A duplicate instance of the lighting function is weighed unsplit.
        assert_eq!(lpt_resolve_weight(0, PhaseSeedKind::Normal, true, true, false, 1, 0x015b_4aa0), 23_000);
        assert_eq!(lpt_resolve_weight(0, PhaseSeedKind::LightA2, true, true, false, 1, 0), 6_000);
        assert_eq!(lpt_resolve_weight(0, PhaseSeedKind::LightB, false, false, false, 1, 0), 22_500);
        assert_eq!(lpt_resolve_weight(0, PhaseSeedKind::LightB, true, true, false, 1, 0), 7_500);
        assert_eq!(lpt_resolve_weight(0, PhaseSeedKind::LightC, true, true, false, 1, 0), 5_500);
        assert_eq!(lpt_resolve_weight(0, PhaseSeedKind::Normal, false, false, false, 11, 0x0125_8ad0), 10_000);
        assert_eq!(lpt_resolve_weight(0, PhaseSeedKind::P11A, false, false, true, 11, 0x0125_8ad0), 4_800);
        assert_eq!(lpt_resolve_weight(0, PhaseSeedKind::P11A, false, false, false, 11, 0x0125_8ad0), 10_000);
        assert_eq!(lpt_resolve_weight(0, PhaseSeedKind::Normal, false, false, true, 11, 0x0125_8ad0), 10_000);
        assert_eq!(lpt_resolve_weight(0, PhaseSeedKind::P11B, false, false, true, 11, 0), 5_200);
        assert_eq!(lpt_resolve_weight(0, PhaseSeedKind::Normal, false, false, false, 78, 0x0093_cd10), 7_900);
        assert_eq!(lpt_resolve_weight(0, PhaseSeedKind::Normal, false, false, false, 99, 0xDEAD_BEEF), 0);

        // Live non-zero EMA overrides cold-start seed weights.
        assert_eq!(lpt_resolve_weight(3_456, PhaseSeedKind::LightB, true, true, false, 1, 0), 3_456);
        assert_eq!(lpt_resolve_weight(9_876, PhaseSeedKind::Normal, false, false, false, 78, 0x0093_cd10), 9_876);
    }

    #[test]
    fn byte_signature_verification_fails_closed_on_mismatched_bytes_and_non_retail_builds() {
        assert!(is_retail_1_0_2_1(RETAIL_1_0_2_1_BLAKE3, RETAIL_RUN_PHASES_RVA));
        assert!(is_retail_1_0_2_1(&RETAIL_1_0_2_1_BLAKE3.to_ascii_uppercase(), RETAIL_RUN_PHASES_RVA));
        assert!(!is_retail_1_0_2_1("0000000000000000000000000000000000000000000000000000000000000000", RETAIL_RUN_PHASES_RVA));
        assert!(!is_retail_1_0_2_1(RETAIL_1_0_2_1_BLAKE3, RETAIL_RUN_PHASES_RVA + 0x10));

        // Synthetic image buffer exercising `verify_call_sites` and `verify_byte_checks`.
        let mut image = vec![0x90u8; 0x100];
        let site_a = CallSitePatch { name: "site_a", rva: 0x10, expected: [0xE8, 0x11, 0x22, 0x33, 0x44] };
        let site_b = CallSitePatch { name: "site_b", rva: 0x30, expected: [0xE8, 0xAA, 0xBB, 0xCC, 0xDD] };
        image[0x10..0x15].copy_from_slice(&site_a.expected);
        image[0x30..0x35].copy_from_slice(&site_b.expected);
        image[0x50..0x57].copy_from_slice(&FREE_PHASE_ENTRY);
        let check = ByteCheck { name: "free_entry", rva: 0x50, expected: &FREE_PHASE_ENTRY };
        let base = image.as_ptr() as usize;

        // SAFETY: `image` covers offsets 0..0x100.
        unsafe {
            assert!(verify_call_sites(base, &[site_a, site_b]).is_ok());
            assert!(verify_byte_checks(base, &[check]).is_ok());
        }

        // Flip a single byte in the second call site: group check must fail closed cleanly.
        image[0x34] ^= 0x01;
        let err = unsafe { verify_call_sites(base, &[site_a, site_b]) }.unwrap_err();
        assert!(err.contains("site_b"), "unexpected error: {err}");
        assert!(err.contains("0x30"), "unexpected error: {err}");

        // Flip a single byte in the prologue check: must fail closed cleanly.
        image[0x53] ^= 0xFF;
        let err = unsafe { verify_byte_checks(base, &[check]) }.unwrap_err();
        assert!(err.contains("free_entry"), "unexpected error: {err}");
        assert!(err.contains("0x50"), "unexpected error: {err}");
    }

    #[test]
    fn retail_call_site_displacements_resolve_to_expected_targets() {
        let target_of = |site: CallSitePatch| -> usize {
            assert_eq!(site.expected[0], 0xE8, "{} must be E8 call rel32", site.name);
            let rel = i32::from_le_bytes(site.expected[1..5].try_into().unwrap());
            (site.rva + 5).wrapping_add_signed(rel as isize)
        };
        assert_eq!(target_of(SITE_WAKE), 0x0000_5930);
        assert_eq!(target_of(SITE_LOCK), 0x04E9_B640);
        assert_eq!(target_of(SITE_POP_LOCK), 0x04E9_B640);
        assert_eq!(target_of(SITE_EXEC), 0x043C_4370);
        assert_eq!(target_of(SITE_WAVE_WAIT), WAVE_WAIT_RVA);
        assert_eq!(target_of(SITE_LIGHT_VP), 0x0500_3EE0);
        assert_eq!(target_of(SITE_LIGHT_3F), 0x0036_9A50);
        assert_eq!(target_of(SITE_LIGHT_5120), 0x050C_CB70);
        assert_eq!(target_of(SITE_MIRROR_WEIGHTS), MIRROR_UPLOAD.rva);
        assert_eq!(target_of(SITE_LIGHT_47), 0x0036_9A50);
        assert_eq!(target_of(SITE_LIGHT_48), 0x0036_9A50);
        assert_eq!(target_of(SITE_LIGHT_49), 0x0036_9A50);
        assert_eq!(target_of(SITE_LIGHT_49B), 0x0329_8510);
        assert_eq!(target_of(SITE_LIGHT_62EB), 0x0359_A320);
        assert_eq!(target_of(SITE_LIGHT_63B4), 0x052D_22E0);
        assert_eq!(target_of(SITE_LIGHT_4E), 0x0036_9A50);
        assert_eq!(target_of(SITE_P11_58), 0x0036_9A50);
        assert_eq!(target_of(SITE_P11_6D), 0x0036_9A50);
        let request = P11_TARGET_CHECKS.iter().find(|c| c.rva == 0x0125_9248).unwrap();
        let cleanup = P11_TARGET_CHECKS.iter().find(|c| c.rva == P11_CLEANUP).unwrap();
        let call_target = |check: &ByteCheck, offset: usize| {
            target_of(CallSitePatch {
                name: check.name,
                rva: check.rva + offset,
                expected: check.expected[offset..offset + 5].try_into().unwrap(),
            })
        };
        assert_eq!(call_target(cleanup, 0), 0x0200_F610);
        assert_eq!(call_target(request, 3), 0x0542_5710);
        assert_eq!(call_target(request, 0x48), 0x04DB_CE00);
    }

    #[test]
    fn deferred_wakes_are_made_once_after_the_sentinels() {
        let (pending, deferred) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let events: [AtomicUsize; 16] = [const { AtomicUsize::new(0) }; 16];
        for (slot, event) in events.iter().zip([0x10, 0x20, 0, 0x40, 0x50, 0x60]) {
            slot.store(event, Ordering::Relaxed);
        }
        pending.store(6, Ordering::Relaxed);
        let mut woken = Vec::new();

        // The first sentinel's lock holds the wave's wakes back.
        assert_eq!(defer_wakes(&pending, &deferred), 6);
        // The later sentinels' locks find no pending wave and wake nobody.
        assert_eq!(pending.load(Ordering::Relaxed), 0);
        assert_eq!(take_wakes(&pending, &events, |event| woken.push(event)), 0);
        assert!(woken.is_empty());
        // The completion wait makes them all, in order, null events left out.
        assert_eq!(take_wakes(&deferred, &events, |event| woken.push(event)), 6);
        assert_eq!(woken, [0x10, 0x20, 0x40, 0x50, 0x60]);
        // Once: the waits for the wave's other tasks make none again.
        assert_eq!(take_wakes(&deferred, &events, |event| woken.push(event)), 0);
        assert_eq!(woken.len(), 5);
        // A length past the buffer cannot read past it.
        deferred.store(99, Ordering::Relaxed);
        assert_eq!(take_wakes(&deferred, &events, |_| {}), events.len());
    }

    #[test]
    fn wake_deferral_falls_back_on_tight_malformed_or_uncertain_queues() {
        // Eight workers, forty tasks queued.
        assert!(may_defer_wake(8, 8, 40, 10, 50));
        assert!(may_defer_wake(8, 8, 30, 120, 22), "a wrapped ring");
        // The sentinels must all fit: the title drops one it has no room for.
        assert!(may_defer_wake(8, 8, 120, 0, 120));
        assert!(!may_defer_wake(8, 8, 121, 0, 121));
        assert!(may_defer_wake(6, 6, 122, 100, 94));
        assert!(!may_defer_wake(6, 6, 123, 100, 95));
        assert!(!may_defer_wake(1, 1, 128, 5, 5), "a full ring");
        // Indices that do not describe the ring.
        assert!(!may_defer_wake(8, 8, 40, 10, 51));
        assert!(!may_defer_wake(8, 8, 40, 128, 40));
        assert!(!may_defer_wake(8, 8, 40, 10, 178));
        assert!(!may_defer_wake(8, 8, u32::MAX as usize, 10, 9));
        // Buffered wakes that are not one for each of the wave's workers.
        assert!(!may_defer_wake(5, 8, 40, 10, 50));
        assert!(!may_defer_wake(8, 5, 40, 10, 50));
        assert!(!may_defer_wake(17, 17, 40, 10, 50), "wakes past the buffer were made at once");
    }

    #[test]
    fn waves_without_workers_or_wakes_have_nothing_to_defer() {
        assert!(!may_defer_wake(0, 0, 40, 10, 50));
        assert!(!may_defer_wake(0, 8, 40, 10, 50));
        assert!(!may_defer_wake(8, 0, 40, 10, 50));
        let (pending, deferred) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let events: [AtomicUsize; 16] = [const { AtomicUsize::new(0x77) }; 16];
        assert_eq!(defer_wakes(&pending, &deferred), 0);
        assert_eq!(deferred.load(Ordering::Relaxed), 0);
        assert_eq!(take_wakes(&deferred, &events, |_| panic!("no worker to wake")), 0);
        // Nothing is ever held without the wait hook, and a wait with
        // nothing held is the title's wait alone.
        assert!(!DEFER_WAKE_READY.load(Ordering::Relaxed));
        assert_eq!(LPT_DEFERRED_LEN.load(Ordering::Relaxed), 0);
        lpt_flush_deferred_wakes();
        assert_eq!(DEFERRED_WAVES.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn defer_wake_checks_pin_the_sentinel_loop_and_its_queue_words() {
        let [entry, push, end, wait, wrapper] = &DEFER_WAKE_CHECKS;
        // The address a rip-relative operand or branch at `at` names, its
        // instruction ending `tail` bytes after the displacement.
        let rel32 = |check: &ByteCheck, at: usize, tail: usize| {
            let rel = i32::from_le_bytes(check.expected[at..at + 4].try_into().unwrap());
            (check.rva + at + 4 + tail).wrapping_add_signed(rel as isize)
        };
        // No workers: straight to the waits. Else the loop, which begins
        // with the hooked lock and is checked from right behind it.
        assert_eq!(rel32(entry, 2, 1), WAVE_WORKERS_RVA);
        assert_eq!(rel32(entry, 19, 0), wait.rva);
        assert_eq!(entry.rva + entry.expected.len(), SITE_LOCK.rva);
        assert_eq!(push.rva, SITE_LOCK.rva + 5);
        // Verify that the sentinel check overlaps Tequila's fallback hook.
        assert_eq!(push.rva + 80, SITE_UNLOCK.rva);
        assert_eq!(&push.expected[80..], &SITE_UNLOCK.expected);
        // The queue words `lpt_wake_wave` reads, and the ring's length.
        assert_eq!(rel32(push, 2, 0), 0x09C3_BE50);
        assert_eq!(push.expected[6..11], [0x3D, 0x80, 0x00, 0x00, 0x00]);
        assert_eq!(u32::from_le_bytes(push.expected[7..11].try_into().unwrap()) as usize, QUEUE_RING_LEN);
        assert_eq!(rel32(push, 19, 0), 0x09C3_BE48);
        assert_eq!(rel32(push, 51, 0), 0x09C3_BA30);
        assert_eq!(rel32(push, 76, 0), 0x09C3_BE50);
        // It leaves the mutex after every sentinel.
        assert_eq!(push.expected[80], 0xE8);
        assert_eq!(rel32(push, 81, 0), 0x04E9_B630);
        // One sentinel for each worker, then the waits.
        assert_eq!(rel32(end, 6, 0), WAVE_WORKERS_RVA);
        assert_eq!(rel32(end, 12, 0), SITE_LOCK.rva - 3);
        assert_eq!(rel32(end, 17, 0), wait.rva);
        assert_eq!(wait.rva + wait.expected.len(), SITE_WAVE_WAIT.rva);
        // The wait the hook goes on to: forever, on the event alone.
        assert_eq!(wrapper.expected[..5], [0xBA, 0xFF, 0xFF, 0xFF, 0xFF]);
        assert_eq!(rel32(wrapper, 8, 0), 0x0679_3B20);
    }

    #[test]
    fn mirror_checks_reject_changed_helpers_and_caller_bytes() {
        let before = LIGHT_2WAY_TARGET_CHECKS.iter().find(|c| c.rva == 0x025E_851B).unwrap();
        let after = LIGHT_2WAY_TARGET_CHECKS.iter().find(|c| c.rva == 0x025E_8533).unwrap();
        // Together with the call itself, the checks cover the whole block.
        assert_eq!(before.rva + before.expected.len(), SITE_MIRROR_WEIGHTS.rva);
        assert_eq!(SITE_MIRROR_WEIGHTS.rva + 5, after.rva);
        assert_eq!(after.rva + after.expected.len(), 0x025E_854A);
        assert_eq!(after.expected[8], 0xE8);
        let rel = i32::from_le_bytes(after.expected[9..13].try_into().unwrap());
        assert_eq!((after.rva + 13).wrapping_add_signed(rel as isize), MIRROR_NOTIFY.rva);

        for helper in [&MIRROR_UPLOAD, &MIRROR_NOTIFY, before, after] {
            let check = LIGHT_2WAY_TARGET_CHECKS.iter().find(|c| c.rva == helper.rva).unwrap();
            let local = ByteCheck { rva: 0, ..*check };
            let mut image = helper.expected.to_vec();
            let verify = |bytes: &[u8]| {
                assert_eq!(bytes.len(), local.expected.len());
                // SAFETY: the fixture maps the entire range at offset zero.
                unsafe { verify_byte_checks(bytes.as_ptr() as usize, &[local]) }
            };
            verify(&image).unwrap();
            for i in 0..image.len() {
                image[i] ^= 1;
                assert!(verify(&image).unwrap_err().contains(helper.name));
                image[i] ^= 1;
            }
        }
    }

    #[test]
    fn mirror_weights_are_shared_only_within_the_current_split() {
        for role in [1, 4] {
            let mut src = std::array::from_fn::<u8, MIRROR_BYTES, _>(|i| i as u8);
            let original = src;
            let pending = MirrorWeights::capture(role, 23, 9, &src);
            src.fill(0);
            let weights = MirrorWeights::for_epoch(pending, 23).unwrap();
            assert_eq!(weights.id, 9);
            assert_eq!(weights.bytes, original);
            assert!(MirrorWeights::for_epoch(pending, 24).is_none());
            assert_eq!(MirrorWeights::for_epoch(pending, 23).unwrap().bytes, original);
        }
        let data = [0; MIRROR_BYTES];
        for role in [0, 2, 3] {
            assert!(MirrorWeights::capture(role, 23, 9, &data).is_none());
        }
        assert!(MirrorWeights::capture(1, 23, 0, &data).is_none());
        assert!(MirrorWeights::capture(1, 23, u32::MAX, &data).is_none());
        assert!(MirrorWeights::capture(1, 23, 9, &data[..47]).is_none());
    }

    #[test]
    fn mirror_weights_reupload_and_notify_the_consuming_context() {
        extern "system" fn upload(ctx: usize, id: u32, src: *const u8, size: usize) -> usize {
            // SAFETY: the fixture reserves the first 64 bytes for the call trace.
            unsafe {
                (ctx as *mut u32).write(id);
                if size == MIRROR_BYTES {
                    std::ptr::copy_nonoverlapping(src, (ctx + 16) as *mut u8, size);
                }
            }
            ctx + 16
        }

        extern "system" fn notify(ctx: usize, id: u32, data: usize) {
            // SAFETY: as in upload, the trace is in the fixture's first 64 bytes.
            unsafe {
                ((ctx + 4) as *mut u32).write(id);
                ((ctx + 8) as *mut usize).write(data);
            }
        }

        let mut context = vec![u64::MAX; 0x7100 / 8];
        let ctx = context.as_mut_ptr() as usize;
        let weights = MirrorWeights::capture(4, 23, 9, &[0xAB; MIRROR_BYTES]).unwrap();
        // SAFETY: context covers the slot flags and is live throughout both calls.
        unsafe { weights.bind(ctx, upload, notify) };
        assert_eq!(context[0], 9 | (9 << 32));
        assert_eq!(context[1], (ctx + 16) as u64);
        assert_eq!(&context[2..8], &[0xABAB_ABAB_ABAB_ABAB; 6]);
        assert_eq!(context[0x70C0 / 8], 0xFFFF_0000_FFFF_FFFF);
    }

    struct Credits {
        active: AtomicU32,
        initial: AtomicU32,
        workers: AtomicU32,
        reserve: AtomicU32,
        pops: u32,
    }

    impl Credits {
        fn new() -> Self {
            Self {
                active: AtomicU32::new(0),
                initial: AtomicU32::new(0),
                workers: AtomicU32::new(8),
                reserve: AtomicU32::new(FIFO_RESERVE_DEFAULT),
                pops: 0,
            }
        }

        /// A wave with the legacy two-worker FIFO reserve.
        fn start_wave(&mut self, mode: LptMode, cap_hoist: usize, workers: u32, tracking: bool) -> usize {
            self.start_wave_reserving(mode, cap_hoist, workers, FIFO_RESERVE_DEFAULT, tracking)
        }

        fn start_wave_reserving(
            &mut self,
            mode: LptMode,
            cap_hoist: usize,
            workers: u32,
            reserve: u32,
            tracking: bool,
        ) -> usize {
            let (room, _) = begin_wave_credits(
                &self.active,
                &self.initial,
                &self.workers,
                &self.reserve,
                self.pops,
                workers,
                reserve,
                tracking,
            );
            self.pops = 0;
            let hoisted = initial_hoist_limit(mode, cap_hoist, room);
            grant_initial_credits(&self.active, &self.initial, hoisted as u32, tracking);
            hoisted
        }

        fn pop(&mut self, count: usize) -> PopCredit {
            let credit = pop_credit(
                self.pops,
                self.initial.load(Ordering::Relaxed),
                self.workers.load(Ordering::Relaxed),
                self.reserve.load(Ordering::Relaxed),
                self.active.load(Ordering::Acquire),
                count,
            );
            self.pops += 1;
            if credit == PopCredit::MayHoist {
                self.active.fetch_add(1, Ordering::AcqRel);
            }
            credit
        }

        fn finish_hoisted(&self) {
            release_credit(&self.active);
        }

        fn active(&self) -> u32 {
            self.active.load(Ordering::Acquire)
        }
    }

    #[test]
    fn fifo_workers_cannot_hoist_while_initial_hoists_fill_room() {
        // 8 workers: cap6 leaves 2 FIFO workers.
        let mut c = Credits::new();
        assert_eq!(c.start_wave(LptMode::Dynamic, 6, 8, true), 6);
        for _ in 0..6 {
            assert_eq!(c.pop(40), PopCredit::InheritInitial);
        }
        assert_eq!(c.pop(34), PopCredit::Fifo);
        assert_eq!(c.pop(33), PopCredit::Fifo);
        assert_eq!(c.active(), 6);
        assert_eq!(hoist_room(8, 2, c.active()), 0);
        assert_eq!(c.pop(32), PopCredit::Fifo);
        assert_eq!(c.active(), 6);

        // 6 workers (6C/12T default): cap6 clamps to room=4, leaving 2 FIFO workers.
        let mut c6 = Credits::new();
        assert_eq!(c6.start_wave(LptMode::Dynamic, 6, 6, true), 4);
        for _ in 0..4 {
            assert_eq!(c6.pop(40), PopCredit::InheritInitial);
        }
        assert_eq!(c6.pop(36), PopCredit::Fifo);
        assert_eq!(c6.pop(35), PopCredit::Fifo);
        assert_eq!(c6.active(), 4);
        assert_eq!(hoist_room(6, 2, c6.active()), 0);
    }

    #[test]
    fn finished_initial_hoist_frees_one_dynamic_hoist_and_unpopped_credits_carry() {
        let mut c = Credits::new();
        c.start_wave(LptMode::Dynamic, 6, 8, true);
        for _ in 0..8 {
            c.pop(40);
        }
        c.finish_hoisted();
        assert_eq!(c.active(), 5);
        assert_eq!(hoist_room(8, 2, c.active()), 1);
        assert_eq!(c.pop(30), PopCredit::MayHoist);
        assert_eq!(c.active(), 6);
        assert_eq!(c.pop(29), PopCredit::Fifo);
        assert_eq!(c.active(), 6);

        // Unpopped initial hoists keep their credits across wave boundaries.
        let mut u = Credits::new();
        u.start_wave(LptMode::Dynamic, 6, 8, true);
        for _ in 0..4 {
            assert_eq!(u.pop(40), PopCredit::InheritInitial);
        }
        u.finish_hoisted();
        u.finish_hoisted();
        assert_eq!(u.active(), 4);
        assert_eq!(u.start_wave(LptMode::Dynamic, 6, 8, true), 2);
        assert_eq!(u.active(), 6);
        assert_eq!(u.initial.load(Ordering::Relaxed), 4);
        for _ in 0..4 {
            assert_eq!(u.pop(40), PopCredit::InheritInitial);
        }
        for _ in 4..10 {
            assert_eq!(u.pop(30), PopCredit::Fifo);
        }
        assert_eq!(u.active(), 6);
    }

    #[test]
    fn every_mode_and_worker_count_keeps_two_fifo_workers_for_cycle_safety() {
        let modes = [LptMode::TopN(4), LptMode::TopN(6), LptMode::TopN(32), LptMode::Dynamic, LptMode::All];
        for workers in 5..=8u32 {
            for mode in modes {
                for cap_hoist in [5, 6, 7, 128] {
                    for tracking in [true, false] {
                        let mut c = Credits::new();
                        c.active.store(3, Ordering::Release);
                        let hoisted = c.start_wave(mode, cap_hoist, workers, tracking) as u32;
                        if tracking {
                            assert!(3 + hoisted <= workers - 2, "{mode:?} cap={cap_hoist} workers={workers}");
                        } else {
                            assert_eq!(hoisted, 0, "{mode:?} cap={cap_hoist} workers={workers}");
                        }
                        for _ in 0..3 * workers {
                            c.pop(60);
                            assert!(c.active() <= workers - 2, "{mode:?} cap={cap_hoist} workers={workers}");
                        }
                    }
                }
            }
        }
        assert_eq!(wave_workers(3, 8), 3);
        assert_eq!(wave_workers(12, 6), 6);
        assert_eq!(initial_hoist_limit(LptMode::Off, 128, 6), 0);
        assert_eq!(initial_hoist_limit(LptMode::All, 128, 6), 6);

        // Release and wave boundary never underflow.
        let d = Credits::new();
        d.finish_hoisted();
        assert_eq!(d.active(), 0);
        d.active.store(1, Ordering::Release);
        d.finish_hoisted();
        d.finish_hoisted();
        assert_eq!(d.active(), 0);
    }

    #[test]
    fn tail_pick_matches_fifo_ties_and_remaining_max_for_every_readiness_mask() {
        let weights = [800, 7_000, 1_200, 7_000, 4_000, 0, 9_000];
        for mask in 0..1usize << weights.len() {
            let mut tail = TailPick::default();
            for (i, &weight) in weights.iter().enumerate() {
                tail.consider(i + 1, 100 + i, mask & (1 << i) != 0, weight);
            }
            let best = weights.iter().enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0)
                .map(|(_, &w)| w).max().unwrap_or(0);
            let winner = (0..weights.len()).find(|&i| best > 0 && weights[i] == best && mask & (1 << i) != 0);
            assert_eq!(tail.weight, best);
            assert_eq!(tail.index, winner.map_or(0, |i| i + 1));
            assert_eq!(tail.phase, winner.map_or(0, |i| i + 100));
            for head in [500, 12_000] {
                for picked in 0..=weights.len() {
                    let actual = std::iter::once(head).chain(weights).enumerate()
                        .filter(|&(i, _)| i != picked)
                        .map(|(_, w)| w).max().unwrap();
                    let bound = tail.remaining_bound(picked, head);
                    if picked == 0 || picked == tail.index {
                        assert_eq!(bound, actual);
                    } else {
                        // Lighting may redirect a hoist to a lighter producer.
                        assert!(bound >= actual);
                    }
                }
            }
        }
    }

    #[test]
    fn rotating_the_only_heavy_task_allows_fast_fifo_pops() {
        let mut tail = TailPick::default();
        for i in 1..120 {
            tail.consider(i, i, true, if i == 119 { 24_000 } else { 700 });
        }
        assert_eq!(tail.index, 119);
        assert!(tail.remaining_bound(tail.index, 900) < DYN_HEAVY_US);
        // A blocked old head stays queued and can become runnable at any time.
        assert_eq!(tail.remaining_bound(tail.index, 14_000), 14_000);
    }

    #[test]
    fn segment_bound_stops_at_wrapped_sentinel_and_producer_ordering_swaps_a2_first() {
        let bound = 42 << 30 | 126 << 23 | 3 << 16 | 2900;
        for head in [126, 127, 0, 1, 2] {
            assert_eq!(segment_prefix_bound(bound, 42, head), Some(2900));
        }
        for head in [125, 3, 4] {
            assert_eq!(segment_prefix_bound(bound, 42, head), None);
        }
        assert_eq!(segment_prefix_bound(bound, 43, 1), None);

        let mut tasks = [13, 22, 17, 12, 93];
        order_lighting_producer(&mut tasks, 12, 22);
        assert_eq!(tasks, [13, 12, 17, 22, 93]);
        order_lighting_producer(&mut tasks, 12, 27);
        assert_eq!(tasks, [13, 12, 17, 22, 93]);
    }

    #[test]
    fn lighting_wave_orders_the_active_producer_before_c() {
        let source = 12;
        let c = PART_C_PHASE.addr();
        for (four_way, producer) in [(false, source), (true, PART_A2_PHASE.addr())] {
            let order = LightingOrder::new(true, four_way, source, false, false, ThreeWaySync::Past46).unwrap();
            let ready = [(11, source), (22, PART_A2_PHASE.addr()), (33, c)];
            let mut out = [33, 11, 22];
            order.order_wave(&mut out, ready.into_iter());
            assert_eq!(out, if producer == source { [11, 33, 22] } else { [22, 11, 33] });
        }
    }

    #[test]
    fn lighting_worker_keeps_the_active_producer_ahead_of_c() {
        let source = 12;
        let c = PART_C_PHASE.addr();
        for (four_way, producer) in [(false, source), (true, PART_A2_PHASE.addr())] {
            for sync in [ThreeWaySync::Past46, ThreeWaySync::Past47, ThreeWaySync::Full] {
                let order = LightingOrder::new(true, four_way, source, false, false, sync).unwrap();
                assert_eq!(order.producer, producer);
                assert_eq!(order.producer_pick(Some(producer), c, 1, None), 0);
                assert_eq!(order.producer_pick(Some(c), 0, 0, Some(2)), 2);
                assert_eq!(order.producer_pick(Some(99), c, 1, Some(2)), 2);
                assert_eq!(order.producer_pick(Some(99), c, 1, None), 1);
            }
            assert!(LightingOrder::new(true, four_way, source, false, false, ThreeWaySync::None).is_none());
        }
        assert!(LightingOrder::new(true, false, 0, true, false, ThreeWaySync::Past46).is_none());
        assert!(LightingOrder::new(false, false, source, true, false, ThreeWaySync::Past46).is_none());
    }

    #[test]
    fn a2_first_and_fast_pop_switches_default_on_with_opt_out() {
        for on in [None, Some("1"), Some("on"), Some("true"), Some("yes"), Some("garbage"), Some("")] {
            assert!(parse_default_on(on), "{on:?}");
        }
        for off in ["0", "off", "false", "no", " OFF ", "False"] {
            assert!(!parse_default_on(Some(off)), "{off}");
        }
    }

    #[test]
    fn lighting_order_is_released_once_the_producer_signals_past_46() {
        let source = 12;
        let (a2, b, c) = (PART_A2_PHASE.addr(), PART_B_PHASE.addr(), PART_C_PHASE.addr());

        // Four-way, A2-first (the new default): both B and C are owed A2.
        let fresh = || LightingOrder::new(true, true, source, true, false, ThreeWaySync::Past46).unwrap();
        let order = fresh().pending(false, false).unwrap();
        assert_eq!(order.producer, a2);
        assert!(order.before_b && order.before_c);
        assert!(order.is_consumer(b) && order.is_consumer(c));
        // Each consumer is released independently (every C sync mode today
        // implies PAST_46, but `pending` does not rely on it).
        let order = fresh().pending(false, true).unwrap();
        assert!(order.before_b && !order.before_c);
        assert!(order.is_consumer(b) && !order.is_consumer(c));
        let order = fresh().pending(true, false).unwrap();
        assert!(!order.before_b && order.before_c);
        // PAST_46 reached for both: nothing is owed, the O(1) fast path reopens.
        assert!(fresh().pending(true, true).is_none());

        // Three-way: only C is ever owed Part A.
        let three = || LightingOrder::new(true, false, source, true, false, ThreeWaySync::Past46).unwrap();
        assert_eq!(three().pending(false, false).unwrap().producer, source);
        assert!(three().pending(true, false).unwrap().before_c);
        assert!(three().pending(false, true).is_none());

        // Four-way without C's sync: B alone, released by PAST_46.
        let four = LightingOrder::new(true, true, source, true, false, ThreeWaySync::None).unwrap();
        assert!(four.before_b && !four.before_c);
        assert!(LightingOrder::new(true, true, source, true, false, ThreeWaySync::None).unwrap().pending(true, false).is_none());
        // A2-first opted out keeps the previous behavior (no B constraint).
        assert!(LightingOrder::new(true, true, source, false, false, ThreeWaySync::None).is_none());
    }

    #[test]
    fn four_way_wave_orders_a2_before_b_and_c_whatever_their_weights() {
        let (a2, b, c) = (PART_A2_PHASE.addr(), PART_B_PHASE.addr(), PART_C_PHASE.addr());
        let a1 = 12;
        let order = LightingOrder::new(true, true, a1, true, false, ThreeWaySync::Past46).unwrap();
        // Task ids 1..; LPT puts B (7.5 ms) ahead of A2 (6 ms).
        let tasks = [(1, 4_000, 0), (2, 7_500, 1), (3, 6_000, 2), (4, 5_000, 3), (5, 100, 4)];
        let phase_of = |task: usize| [a1, b, a2, c, 99][task - 1];
        let mut out = [0usize; 5];
        assert_eq!(lpt_schedule_wave(&tasks, LptMode::Dynamic, 4, &mut out), 4);
        assert_eq!(out, [2, 3, 4, 1, 5]);
        order.order_wave(&mut out, tasks.iter().map(|&(task, _, _)| (task, phase_of(task))));
        let at = |task: usize| out.iter().position(|&t| t == task).unwrap();
        assert!(at(3) < at(2), "A2 before B: {out:?}");
        assert!(at(3) < at(4), "A2 before C: {out:?}");
        // The worker pick never hands a credit to a consumer ahead of a ready A2.
        assert_eq!(order.producer_pick(Some(b), b, 0, Some(3)), 3);
        assert_eq!(order.producer_pick(Some(a2), b, 2, None), 0);
    }

    #[test]
    fn fifo_reserve_keeps_one_fifo_worker_on_five_workers_and_lighting_waves() {
        assert_eq!(fifo_reserve(5, false, false), 1);
        assert_eq!(fifo_reserve(5, true, false), 1);
        assert_eq!(fifo_reserve(4, true, false), 1);
        assert_eq!(fifo_reserve(6, true, false), 1);
        assert_eq!(fifo_reserve(6, false, false), 2);
        assert_eq!(fifo_reserve(7, true, false), 2);
        assert_eq!(fifo_reserve(8, true, false), 2);
        assert_eq!(fifo_reserve(8, false, false), 2);
        assert_eq!(fifo_reserve(3, true, false), 2);
        // Legacy opt-out always keeps two.
        for workers in 1..=8 {
            for lighting in [false, true] {
                assert_eq!(fifo_reserve(workers, lighting, true), 2);
            }
        }
        assert!(!parse_fifo_reserve_legacy(None));
        assert!(!parse_fifo_reserve_legacy(Some("auto")));
        assert!(parse_fifo_reserve_legacy(Some("2")));
        assert!(parse_fifo_reserve_legacy(Some(" Legacy ")));
        assert!(parse_fifo_reserve_legacy(Some("off")));

        // 5 workers (async compute auto): room for all four lighting parts.
        assert_eq!(hoist_room(5, fifo_reserve(5, true, false), 0), 4);
        assert_eq!(hoist_room(5, 2, 0), 3);
        // A reserve of 0 still keeps one FIFO worker.
        assert_eq!(hoist_room(5, 0, 0), 4);
        assert_eq!(hoist_room(1, 1, 0), 0);
    }

    #[test]
    fn every_reserve_keeps_at_least_one_fifo_worker_and_never_starves_fifo() {
        let modes = [LptMode::TopN(4), LptMode::TopN(32), LptMode::Dynamic, LptMode::All];
        for workers in 1..=8u32 {
            for lighting in [false, true] {
                let reserve = fifo_reserve(workers, lighting, false);
                assert!(reserve >= 1);
                for mode in modes {
                    for cap_hoist in [4, 6, 128] {
                        for carried_active in [0, 2] {
                            let mut c = Credits::new();
                            c.active.store(carried_active, Ordering::Release);
                            let hoisted = c.start_wave_reserving(mode, cap_hoist, workers, reserve, true) as u32;
                            let fifo_floor = workers.saturating_sub(reserve);
                            assert!(carried_active + hoisted <= fifo_floor.max(carried_active), "{mode:?} w={workers}");
                            let mut fifo_pops = 0;
                            for _ in 0..3 * workers {
                                if c.pop(60) == PopCredit::Fifo {
                                    fifo_pops += 1;
                                }
                                assert!(
                                    c.active() <= fifo_floor.max(carried_active),
                                    "{mode:?} cap={cap_hoist} w={workers} lighting={lighting}"
                                );
                            }
                            // Some pops of the wave always drain strict FIFO.
                            assert!(fifo_pops >= 1, "{mode:?} cap={cap_hoist} w={workers} lighting={lighting}");
                        }
                    }
                }
            }
        }
    }

    /// Runs `ring` on `workers` workers in time steps of 100 us: an idle
    /// worker pops the next task; a consumer (`waits_on`) that started before
    /// its producer has run `signal_us` stays parked. Returns each task's
    /// start time and the total time parked, or `None` if nothing can make
    /// progress (deadlock).
    fn simulate_wave(
        ring: &[usize],
        workers: usize,
        dur_us: impl Fn(usize) -> u32,
        waits_on: impl Fn(usize) -> Option<usize>,
        signal_us: u32,
    ) -> Option<(Vec<(usize, u32)>, u32)> {
        const STEP: u32 = 100;
        let mut next = 0;
        let mut running: Vec<Option<(usize, u32)>> = vec![None; workers]; // (task, work left)
        let mut started: Vec<(usize, u32)> = Vec::new();
        let mut done_us = std::collections::HashMap::new();
        let mut parked_us = 0;
        let mut now = 0u32;
        while next < ring.len() || running.iter().any(Option::is_some) {
            for slot in running.iter_mut() {
                if slot.is_none() && next < ring.len() {
                    *slot = Some((ring[next], dur_us(ring[next])));
                    started.push((ring[next], now));
                    next += 1;
                }
            }
            let start_of = |task: usize, started: &[(usize, u32)]| started.iter().find(|s| s.0 == task).map(|s| s.1);
            let mut progressed = false;
            for slot in running.iter_mut() {
                let Some((task, left)) = *slot else { continue };
                let released = waits_on(task).is_none_or(|producer| {
                    done_us.contains_key(&producer)
                        || start_of(producer, &started).is_some_and(|s| now >= s + signal_us)
                });
                if !released {
                    parked_us += STEP;
                    // Parked, but its producer may still be running or queued.
                    let producer = waits_on(task).unwrap();
                    if start_of(producer, &started).is_some() || next < ring.len() {
                        progressed = true;
                    }
                    continue;
                }
                progressed = true;
                if left <= STEP {
                    *slot = None;
                    done_us.insert(task, now + left);
                } else {
                    *slot = Some((task, left - STEP));
                }
            }
            if !progressed {
                return None;
            }
            now += STEP;
            if now > 1_000_000 {
                return None;
            }
        }
        Some((started, parked_us))
    }

    #[test]
    fn lighting_wave_starts_a1_first_inside_the_hoist_budget() {
        let source = 12;
        let (a2, b, c) = (PART_A2_PHASE.addr(), PART_B_PHASE.addr(), PART_C_PHASE.addr());
        let order = LightingOrder::new(true, true, source, false, true, ThreeWaySync::Past46).unwrap();
        assert_eq!(order.a1, Some(source));
        // A2 can finish first. Dynamic picks still owe C the queued A1.
        let late = LightingOrder::new(true, true, source, true, true, ThreeWaySync::Past46).unwrap();
        assert_eq!(late.pending(true, true).unwrap().a1, Some(source));
        // Six workers leave four hoists (two always drain FIFO).
        let mut credits = Credits::new();
        let limit = credits.start_wave(LptMode::Dynamic, 6, 6, true);
        assert_eq!(limit, 4);
        // (task, phase, weight) in FIFO order: four tasks outweigh A1.
        let fifo = [
            (1, 0xF0, 400),
            (2, 0xF1, 300),
            (3, source, 5_000),
            (4, a2, 6_000),
            (5, b, 7_500),
            (6, c, 5_500),
            (7, 76, 9_500),
            (8, 25, 9_200),
            (9, 78, 7_900),
        ];
        let wave = |order: Option<&LightingOrder>, limit| {
            let mut tasks = fifo.map(|(task, _, weight)| (task, weight, task as u8));
            let phases = fifo.map(|(_, phase, _)| phase);
            let mut out = [0; 9];
            let hoisted = lpt_order_wave(&mut tasks, &phases, order, LptMode::Dynamic, limit, &mut out);
            (hoisted, out)
        };
        // A1 is one of the four, not a fifth ahead of them: B, the lightest
        // of the four winners, stays in FIFO order behind A2.
        let (hoisted, out) = wave(Some(&order), limit);
        assert_eq!(hoisted, 4);
        assert_eq!(out, [3, 7, 8, 9, 1, 2, 4, 5, 6]);
        // The four credited pops take the hoists, and the two FIFO workers
        // the head of the untouched FIFO order.
        for _ in 0..hoisted {
            assert_eq!(credits.pop(9), PopCredit::InheritInitial);
        }
        assert_eq!([credits.pop(5), credits.pop(4)], [PopCredit::Fifo; 2]);
        assert_eq!(out[hoisted..hoisted + 2], [1, 2]);
        // Without an A1 to wait for, the four heaviest are the hoists.
        let plain = LightingOrder::new(true, true, source, false, false, ThreeWaySync::Past46).unwrap();
        assert_eq!(wave(Some(&plain), limit), (4, [7, 8, 9, 5, 1, 2, 3, 4, 6]));
        assert_eq!(wave(None, limit), (4, [7, 8, 9, 5, 1, 2, 3, 4, 6]));

        // Whatever the budget: never more hoists than it, A1 first whenever
        // there is one to give, and every task behind the hoists in FIFO order.
        for limit in 0..=7 {
            let (hoisted, out) = wave(Some(&order), limit);
            assert!(hoisted <= limit, "limit={limit}");
            assert_eq!(hoisted, limit.min(7), "limit={limit}");
            if limit > 0 {
                assert_eq!(out[0], 3, "limit={limit}");
            }
            assert!(out[hoisted..].is_sorted(), "limit={limit} out={out:?}");
            let mut all = out;
            all.sort_unstable();
            assert_eq!(all, [1, 2, 3, 4, 5, 6, 7, 8, 9]);
        }
        // No hoist to give: FIFO, where injection has A1 ahead of C.
        assert_eq!(wave(Some(&order), 0), (0, [1, 2, 3, 4, 5, 6, 7, 8, 9]));

        // An A1 that is not ready in this wave takes no hoist.
        let mut tasks = fifo.map(|(task, phase, weight)| (task, if phase == source { 0 } else { weight }, task as u8));
        let phases = fifo.map(|(_, phase, _)| phase);
        let mut out = [0; 9];
        assert_eq!(lpt_order_wave(&mut tasks, &phases, Some(&order), LptMode::Dynamic, 4, &mut out), 4);
        assert_eq!(out, [7, 8, 9, 5, 1, 2, 3, 4, 6]);
        // Nor does one below four-way or without the switch exist.
        assert_eq!(LightingOrder::new(true, false, source, false, true, ThreeWaySync::Past46).unwrap().a1, None);
        assert_eq!(plain.a1, None);
    }

    #[test]
    fn producer_taking_a_consumers_hoist_leaves_the_rest_in_fifo_order() {
        let source = 12;
        let (a2, b, c) = (PART_A2_PHASE.addr(), PART_B_PHASE.addr(), PART_C_PHASE.addr());
        // FIFO: A1, A2, B, C, X, Y.
        let phases = [source, a2, b, c, 76, 25];
        let wave = |order: &LightingOrder, weights: [u32; 6], limit| {
            let mut tasks: [(usize, u32, u8); 6] = std::array::from_fn(|j| (j + 1, weights[j], j as u8));
            let mut out = [0; 6];
            let hoisted = lpt_order_wave(&mut tasks, &phases, Some(order), LptMode::Dynamic, limit, &mut out);
            (hoisted, out)
        };
        let order = LightingOrder::new(true, true, source, false, true, ThreeWaySync::Past46).unwrap();
        // Six workers, four credits: A1, X, Y and C win. A2 takes C's hoist,
        // and C goes back behind B instead of into A2's place ahead of it.
        let (hoisted, out) = wave(&order, [5_000, 6_000, 7_500, 8_000, 9_500, 9_200], 4);
        assert_eq!(hoisted, 4);
        assert_eq!(out, [1, 5, 6, 2, 3, 4]);
        // Three-way: the source is the producer and takes C's hoist the same way.
        let three_way = LightingOrder::new(true, false, source, false, false, ThreeWaySync::Past46).unwrap();
        assert_eq!(wave(&three_way, [5_000, 6_000, 7_500, 8_000, 400, 300], 1), (1, [1, 2, 3, 4, 5, 6]));

        // Every order of these weights, every budget, with and without A2
        // before B: no more hoists than the budget, A1 first when it has
        // one, the producer ahead of its consumers, strict FIFO behind.
        let weights = [5_000, 6_000, 7_500, 8_000, 9_500, 9_200];
        for a2_first in [false, true] {
            let order = LightingOrder::new(true, true, source, a2_first, true, ThreeWaySync::Past46).unwrap();
            for n in 0..720usize {
                // The `n`th permutation, by its factorial digits.
                let mut left = weights.to_vec();
                let mut code = n;
                let permuted: [u32; 6] = std::array::from_fn(|j| {
                    let radix = 6 - j;
                    let pick = code % radix;
                    code /= radix;
                    left.remove(pick)
                });
                for limit in 0..=6 {
                    let (hoisted, out) = wave(&order, permuted, limit);
                    let at = |task| out.iter().position(|&t| t == task).unwrap();
                    let case = format!("a2_first={a2_first} weights={permuted:?} limit={limit} out={out:?}");
                    assert_eq!(hoisted, limit, "{case}");
                    assert_eq!(at(1), 0, "{case}");
                    assert!(at(2) < at(4), "{case}");
                    assert!(!a2_first || at(2) < at(3), "{case}");
                    assert!(out[hoisted..].is_sorted(), "{case}");
                    let mut all = out;
                    all.sort_unstable();
                    assert_eq!(all, [1, 2, 3, 4, 5, 6], "{case}");
                }
            }
        }
    }

    #[test]
    fn lighting_worker_never_starts_c_ahead_of_a_queued_a1() {
        let source = 12;
        let c = PART_C_PHASE.addr();
        let order = LightingOrder::new(true, true, source, false, true, ThreeWaySync::Past46).unwrap();
        // C is the weight pick or the head, A2 has gone, A1 is queued at 3.
        assert_eq!(order.worker_pick(Some(99), c, 1, None, Some(3)), 3);
        assert_eq!(order.worker_pick(Some(c), 0, 0, None, Some(3)), 3);
        // A1 at the head stays the pop even when C outweighs it.
        assert_eq!(order.worker_pick(Some(source), c, 2, None, None), 0);
        // A queued producer still goes first, and other picks are left alone.
        assert_eq!(order.worker_pick(Some(99), c, 1, Some(2), Some(3)), 2);
        assert_eq!(order.worker_pick(Some(99), 77, 1, None, Some(3)), 1);
        assert_eq!(order.worker_pick(Some(99), 0, 0, None, Some(3)), 0);
    }

    #[test]
    fn five_worker_lighting_wave_launches_all_four_parts_without_parking_or_deadlock() {
        let (a2, b, c) = (PART_A2_PHASE.addr(), PART_B_PHASE.addr(), PART_C_PHASE.addr());
        let a1 = 12;
        // ids: 1 = A1, 2 = A2, 3 = B, 4 = C, 5 = P11, 6.. = light FIFO filler.
        let mut tasks = vec![(5usize, 3_500u32, 0u8)];
        for id in 6..=14usize {
            tasks.push((id, 300, tasks.len() as u8));
        }
        tasks.push((1, 5_000, tasks.len() as u8));
        tasks.push((3, 7_500, tasks.len() as u8));
        tasks.push((2, 6_000, tasks.len() as u8));
        tasks.push((4, 4_000, tasks.len() as u8));
        let phase_of = |task: usize| match task {
            1 => a1,
            2 => a2,
            3 => b,
            4 => c,
            _ => 1000 + task,
        };
        let dur = |task: usize| tasks.iter().find(|t| t.0 == task).unwrap().1;
        let waits_on = |task: usize| (task == 3 || task == 4).then_some(2);
        let order = LightingOrder::new(true, true, a1, parse_default_on(None), true, ThreeWaySync::Past46).unwrap();

        let schedule = |reserve: u32| {
            let room = hoist_room(5, reserve, 0);
            let mut out = vec![0usize; tasks.len()];
            let phases: Vec<_> = tasks.iter().map(|t| phase_of(t.0)).collect();
            let limit = initial_hoist_limit(LptMode::Dynamic, 128, room);
            let hoisted = lpt_order_wave(&mut tasks.clone(), &phases, Some(&order), LptMode::Dynamic, limit, &mut out);
            (out, hoisted)
        };

        // Cold-start weights, one FIFO worker, A1 first.
        let (ring, hoisted) = schedule(fifo_reserve(5, true, false));
        assert_eq!(hoisted, 4);
        assert_eq!(&ring[..4], &[1, 2, 3, 4], "A1 first, then A2 ahead of B and C");
        let (started, parked) = simulate_wave(&ring, 5, dur, waits_on, 1_000).expect("no deadlock");
        assert_eq!(started.len(), tasks.len());
        for part in [1, 2, 3, 4] {
            assert_eq!(started.iter().find(|s| s.0 == part).unwrap().1, 0, "part {part} launched at once");
        }
        // B and C only wait out A2's head start to Marker 0x46, never a whole part.
        assert!(parked <= 2 * 1_000, "parked {parked} us");

        // Legacy two-worker reserve: C is stranded behind FIFO.
        let (legacy_ring, legacy_hoisted) = schedule(2);
        assert_eq!(legacy_hoisted, 3);
        let (legacy_started, _) = simulate_wave(&legacy_ring, 5, dur, waits_on, 1_000).expect("no deadlock");
        assert!(legacy_started.iter().find(|s| s.0 == 4).unwrap().1 > 0);

        // Even with B popped ahead of A2 (A2-first opted out) the wave drains.
        let mut b_first = ring.clone();
        b_first.swap(1, 2);
        assert!(simulate_wave(&b_first, 5, dur, waits_on, 1_000).is_some());
        // With a single worker the producer-first order still drains.
        assert!(simulate_wave(&ring, 1, dur, waits_on, 1_000).is_some());
    }

    #[test]
    fn weight_revision_bumps_only_on_meaningful_or_threshold_crossing_shifts() {
        assert!(!weight_shift_matters(5_000, 5_000));
        assert!(!weight_shift_matters(5_000, 5_099));
        assert!(!weight_shift_matters(5_000, 4_901));
        assert!(weight_shift_matters(5_000, 5_100));
        assert!(weight_shift_matters(5_000, 4_900));
        assert!(!weight_shift_matters(0, 50));
        assert!(weight_shift_matters(0, 5_000));
        // Small moves across a hoist threshold still invalidate cached bounds.
        assert!(weight_shift_matters(LPT_HEAVY_US - 10, LPT_HEAVY_US + 10));
        assert!(weight_shift_matters(LPT_HEAVY_US, LPT_HEAVY_US - 1));
        assert!(weight_shift_matters(DYN_HEAVY_US - 1, DYN_HEAVY_US));
        assert!(weight_shift_matters(DYN_HEAVY_US + 30, DYN_HEAVY_US - 30));
        // A steady 6 ms phase converges and then stops bumping.
        let mut ema = 0;
        let mut bumps = 0;
        for _ in 0..200 {
            let next = ema_blend(ema, 6_000);
            if next != ema && weight_shift_matters(ema, next) {
                bumps += 1;
            }
            ema = next;
        }
        assert_eq!(ema, 6_000);
        assert!(bumps <= 1, "bumps={bumps}");
        let mut ema = 4_000;
        let mut bumps = 0;
        for _ in 0..200 {
            let next = ema_blend(ema, 6_000);
            if next != ema && weight_shift_matters(ema, next) {
                bumps += 1;
            }
            ema = next;
        }
        assert!(ema >= 6_000 - 8 && ema <= 6_000, "ema={ema}");
        assert!(bumps < 20, "bumps={bumps}");
    }

    #[test]
    fn default_boost_scope_raises_only_a2_or_producer_and_rt_phase_78() {
        assert_eq!(parse_boost_scope(None), BoostScope::Producers);
        assert_eq!(parse_boost_scope(Some("above")), BoostScope::Producers);
        assert_eq!(parse_boost_scope(Some("highest")), BoostScope::Producers);
        assert_eq!(parse_boost_scope(Some(" ALL ")), BoostScope::All);
        assert_eq!(parse_boost_priority(Some("all")), Some(THREAD_PRIORITY_ABOVE_NORMAL));

        let light = |light: u8| ExecKind { light, p11: 0, rt_bvh: false };
        let rt = ExecKind { light: 0, p11: 0, rt_bvh: true };
        let p = BoostScope::Producers;
        // Four-way: A2 boosts, A1 and B stay NORMAL, C never boosts.
        assert!(boost_wanted(light(5), 4, true, false, p));
        assert!(!boost_wanted(light(1), 4, true, false, p));
        assert!(!boost_wanted(light(2), 4, true, false, p));
        assert!(!boost_wanted(light(3), 4, true, false, p));
        // Without A2, Part A is the PAST_46 producer; unsplit lighting is the whole path.
        assert!(boost_wanted(light(1), 3, true, false, p));
        assert!(boost_wanted(light(1), 2, true, false, p));
        assert!(!boost_wanted(light(2), 3, true, false, p));
        assert!(boost_wanted(light(4), 0, true, false, p));
        assert!(boost_wanted(rt, 0, false, true, p));
        assert!(!boost_wanted(rt, 0, false, false, p));
        assert!(!boost_wanted(light(5), 4, false, false, p));
        assert!(!boost_wanted(ExecKind::default(), 0, false, false, p));
        // A four-way frame boosts at most two subrender threads by default.
        let four_way = [light(1), light(5), light(2), light(3), rt];
        let boosted = |scope| four_way.iter().filter(|&&k| boost_wanted(k, 4, k.light != 0, k.rt_bvh, scope)).count();
        assert_eq!(boosted(p), 2);
        // `all` restores the legacy scope: every part but C.
        assert_eq!(boosted(BoostScope::All), 4);
        assert!(boost_wanted(light(2), 4, true, false, BoostScope::All));
        assert!(!boost_wanted(light(3), 4, true, false, BoostScope::All));
    }

    #[test]
    fn track_cache_two_way_set_keeps_aliasing_records_and_evicts_lru() {
        let set: TrackSet = [const { Cell::new((0, None)) }; TRACK_CACHE_WAYS];
        let cells: Vec<&'static TrackCells> =
            (0..3).map(|_| &*Box::leak(Box::new([const { AtomicU64::new(0) }; 6]))).collect();
        let misses = Cell::new(0);
        let look = |entry: usize| {
            track_cache_lookup(&set, entry, || {
                misses.set(misses.get() + 1);
                cells[entry - 1]
            })
        };
        // Two records alternating on one set both stay cached.
        for _ in 0..50 {
            assert!(std::ptr::eq(look(1), cells[0]));
            assert!(std::ptr::eq(look(2), cells[1]));
        }
        assert_eq!(misses.get(), 2);
        // A third evicts the least recently used (1); 2 stays.
        assert!(std::ptr::eq(look(3), cells[2]));
        assert_eq!(misses.get(), 3);
        assert!(std::ptr::eq(look(2), cells[1]));
        assert_eq!(misses.get(), 3);
        assert!(std::ptr::eq(look(1), cells[0]));
        assert_eq!(misses.get(), 4);
        // Hit in way 1 is promoted: 2 was LRU after 1's insert, 3 got evicted.
        assert!(std::ptr::eq(look(2), cells[1]));
        assert!(std::ptr::eq(look(1), cells[0]));
        assert_eq!(misses.get(), 4);
        // An empty slot never matches entry 0.
        let empty: TrackSet = [const { Cell::new((0, None)) }; TRACK_CACHE_WAYS];
        let hit = Cell::new(false);
        let got = track_cache_lookup(&empty, 0, || {
            hit.set(true);
            cells[0]
        });
        assert!(hit.get() && std::ptr::eq(got, cells[0]));
    }

    #[test]
    fn track_cell_aliasing_records_in_one_set_return_stable_cells() {
        assert_eq!(TRACK_CACHE_SETS * TRACK_CACHE_WAYS, TRACK_CACHE_LEN);
        let base_addr = 0x3000_0000usize;
        let target = cache_slot((base_addr >> 4) as u64, TRACK_CACHE_SETS);
        let aliases: Vec<usize> = (0..1_000_000usize)
            .map(|i| base_addr + i * 0x10)
            .filter(|&e| cache_slot((e >> 4) as u64, TRACK_CACHE_SETS) == target)
            .take(3)
            .collect();
        assert_eq!(aliases.len(), 3);
        let first: Vec<*const AtomicU64> = aliases.iter().map(|&e| track_cell(e, BUILT, 0)).collect();
        for _ in 0..4 {
            for (n, &e) in aliases.iter().enumerate() {
                assert_eq!(track_cell(e, BUILT, 0), first[n]);
                assert_eq!(track_cell(e, BUILT + 2, 1), first[n].wrapping_add(5));
            }
        }
    }

    #[test]
    fn lighting_49_target_accepts_original_and_tls_relocated_load_and_fails_closed_otherwise() {
        // The old 8-byte check began with the same strict 6-byte `mov eax, [rip + ..]`.
        assert_eq!(LIGHT_49_TARGET_CHECK.prefix, &[0x8B, 0x05, 0xEA, 0x2E, 0x85, 0x05]);
        let check = TlsLoadCheck { name: "light_49", rva: 0x10, prefix: LIGHT_49_TARGET_CHECK.prefix };
        let original = TLS_RCX_LOAD;
        let mut image = vec![0xCCu8; 0x80];
        image[0x10..0x16].copy_from_slice(check.prefix);
        image[0x16..0x1F].copy_from_slice(&original);
        // Valid `larp_loader::tls::thunks` entry for `rcx` (index = 2 -> disp = 16) at offset 0x40.
        let mut rcx_thunk = [0u8; TLS_RCX_THUNK_LEN];
        rcx_thunk[..TLS_LOAD_LEN].copy_from_slice(&TLS_RCX_LOAD);
        rcx_thunk[TLS_LOAD_LEN..TLS_LOAD_LEN + 3].copy_from_slice(&TLS_RCX_THUNK_LEA);
        rcx_thunk[12..16].copy_from_slice(&16u32.to_le_bytes());
        rcx_thunk[16] = 0xC3;
        image[0x40..0x40 + TLS_RCX_THUNK_LEN].copy_from_slice(&rcx_thunk);
        let at = |image: &Vec<u8>| image.as_ptr() as usize;

        // Unrelocated (TLS index 0): the retail `mov rcx, gs:[0x58]`.
        // SAFETY: `image` covers offsets 0..0x80 in every call below.
        assert!(unsafe { verify_tls_load_check(at(&image), &check) }.is_ok());

        // Relocated exactly as `larp_loader::tls::patch` rewrites it: `call thunks[rcx]; nop4`.
        let rel = ((0x40isize - (0x16isize + 5)) as i32).to_le_bytes();
        image[0x16] = 0xE8;
        image[0x17..0x1B].copy_from_slice(&rel);
        image[0x1B..0x1F].copy_from_slice(&TLS_LOAD_RELOCATED_TAIL);
        assert!(unsafe { verify_tls_load_check(at(&image), &check) }.is_ok());

        // Zero displacement must fail closed even with a valid tail.
        image[0x17..0x1B].copy_from_slice(&0i32.to_le_bytes());
        assert!(unsafe { verify_tls_load_check(at(&image), &check) }.is_err());

        // Relocated call targeting a wrong-register or zero-disp thunk must fail closed.
        image[0x17..0x1B].copy_from_slice(&rel);
        image[0x40 + 3] = 0x04; // `mov rax, gs:[0x58]` instead of `rcx`
        assert!(unsafe { verify_tls_load_check(at(&image), &check) }.is_err());
        image[0x40 + 3] = 0x0C;
        image[0x40 + 12..0x40 + 16].copy_from_slice(&0u32.to_le_bytes());
        assert!(unsafe { verify_tls_load_check(at(&image), &check) }.is_err());
        image[0x40 + 12..0x40 + 16].copy_from_slice(&16u32.to_le_bytes());
        assert!(unsafe { verify_tls_load_check(at(&image), &check) }.is_ok());

        // Corrupted relocation tail.
        image[0x1E] = 0x01;
        let err = unsafe { verify_tls_load_check(at(&image), &check) }.unwrap_err();
        assert!(err.contains("light_49") && err.contains("0x10"), "unexpected error: {err}");
        image[0x16..0x1F].copy_from_slice(&original);
        assert!(unsafe { verify_tls_load_check(at(&image), &check) }.is_ok());

        // Corrupted strict prefix.
        image[0x12] ^= 0x01;
        assert!(unsafe { verify_tls_load_check(at(&image), &check) }.is_err());
        image[0x12] ^= 0x01;

        // Wrong register (`mov rax, gs:[0x58]`) and other corrupt forms must fail closed.
        for bad in [
            [0x90; 9],
            [0x65, 0x48, 0x8B, 0x04, 0x25, 0x58, 0x00, 0x00, 0x00],
            [0x65, 0x48, 0x8B, 0x0C, 0x25, 0x59, 0x00, 0x00, 0x00],
            [0x65, 0x48, 0x8B, 0x24, 0x25, 0x58, 0x00, 0x00, 0x00],
            [0x65, 0x4C, 0x8B, 0x0C, 0x25, 0x58, 0x00, 0x00, 0x00],
            [0xE9, 0x00, 0x00, 0x00, 0x00, 0x0F, 0x1F, 0x40, 0x00],
            [0xE8, 0x00, 0x00, 0x00, 0x00, 0x90, 0x90, 0x90, 0x90],
        ] {
            image[0x16..0x1F].copy_from_slice(&bad);
            assert!(unsafe { verify_tls_load_check(at(&image), &check) }.is_err(), "{bad:02x?}");
        }
        assert!(!is_tls_rcx_load_at(at(&image) + 0x16, &original[..8]));
    }

    #[test]
    fn dependency_hoist_off_also_disables_hoisting_in_dynamic_pop() {
        let (allow_off, _, name) = parse_hoist_dep_mode(Some("off"));
        assert_eq!((allow_off, name), (false, "off"));
        let (allow_default, _, _) = parse_hoist_dep_mode(None);
        assert!(allow_default);

        let sem = AtomicI32::new(-1);
        let phase_with = |dep_sem: usize| RagePhase { dep_sem, fn_ptr: 0, this_ptr: 0, arg_u32: 0, phase_id: 78, _pad: [0; 4] };
        let dep = phase_with(std::ptr::from_ref(&sem) as usize);
        let free = phase_with(0);
        let dep_at = std::ptr::from_ref(&dep) as usize;
        let free_at = std::ptr::from_ref(&free) as usize;

        // SAFETY: both phases are live `RagePhase`s; `dep_sem` is 0 or `sem`.
        unsafe {
            // Ready dependent phase: runs normally, never hoisted with `off`.
            let (ready, hoistable, _) = lpt_eval_phase(dep_at, 0, false, false, allow_off);
            assert!(ready && !hoistable);
            let (ready, hoistable, _) = lpt_eval_phase(dep_at, 0, false, true, allow_off);
            assert!(ready && !hoistable);
            // Default cap mode may hoist it.
            let (ready, hoistable, _) = lpt_eval_phase(dep_at, 0, false, false, allow_default);
            assert!(ready && hoistable);
            // No dependency: hoistable either way.
            assert!(lpt_eval_phase(free_at, 0, false, false, allow_off).1);
            // Unready: neither.
            sem.store(0, Ordering::Release);
            let (ready, hoistable, _) = lpt_eval_phase(dep_at, 0, false, true, allow_default);
            assert!(!ready && !hoistable);
        }
        assert!(!dep_hoistable(true, true, false));
        assert!(dep_hoistable(true, true, true));
        assert!(dep_hoistable(true, false, false));
        assert!(!dep_hoistable(false, false, true));
    }

    #[test]
    fn critical_path_boost_defaults_to_above_normal_and_never_lowers_or_restores_unknown() {
        assert_eq!(parse_boost_priority(None), Some(THREAD_PRIORITY_ABOVE_NORMAL));
        assert_eq!(parse_boost_priority(Some("garbage")), Some(THREAD_PRIORITY_ABOVE_NORMAL));
        assert_eq!(parse_boost_priority(Some("0")), None);
        assert_eq!(parse_boost_priority(Some(" off ")), None);
        assert_eq!(parse_boost_priority(Some(" Above ")), Some(THREAD_PRIORITY_ABOVE_NORMAL));
        assert_eq!(parse_boost_priority(Some("highest")), Some(THREAD_PRIORITY_HIGHEST));
        assert_eq!(parse_boost_priority(Some("2")), Some(THREAD_PRIORITY_HIGHEST));
        assert_eq!(parse_boost_priority(Some("critical")), Some(THREAD_PRIORITY_TIME_CRITICAL));
        assert!(THREAD_PRIORITY_ABOVE_NORMAL < THREAD_PRIORITY_HIGHEST);
        assert!(THREAD_PRIORITY_HIGHEST < THREAD_PRIORITY_TIME_CRITICAL);

        assert_eq!(boost_from(0, THREAD_PRIORITY_ABOVE_NORMAL), Some(0));
        assert_eq!(boost_from(-2, THREAD_PRIORITY_ABOVE_NORMAL), Some(-2));
        assert_eq!(boost_from(THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_ABOVE_NORMAL), None);
        assert_eq!(boost_from(THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_ABOVE_NORMAL), None);
        assert_eq!(boost_from(THREAD_PRIORITY_TIME_CRITICAL, THREAD_PRIORITY_HIGHEST), None);
        assert_eq!(boost_from(THREAD_PRIORITY_ERROR_RETURN, THREAD_PRIORITY_ABOVE_NORMAL), None);

        // A real boost on this thread restores exactly the old priority.
        #[cfg(windows)]
        {
            // SAFETY: pseudo-handle of the calling thread.
            let before = unsafe { GetThreadPriority(GetCurrentThread()) };
            let old = boost_current_thread_priority();
            restore_current_thread_priority(old);
            // SAFETY: as above.
            assert_eq!(unsafe { GetThreadPriority(GetCurrentThread()) }, before);
        }
    }

    #[test]
    fn split_set_reuse_is_skipped_while_any_part_is_in_flight() {
        let in_flight = AtomicU32::new(0);
        assert!(claim_split_set(&in_flight, LIGHT_PART_A | LIGHT_PART_B | LIGHT_PART_C));
        assert!(!claim_split_set(&in_flight, LIGHT_PART_A | LIGHT_PART_B));
        release_split_part(&in_flight, LIGHT_PART_A);
        release_split_part(&in_flight, LIGHT_PART_A);
        release_split_part(&in_flight, LIGHT_PART_B);
        assert!(!claim_split_set(&in_flight, LIGHT_PART_A | LIGHT_PART_B), "Part C still running");
        assert_eq!(in_flight.load(Ordering::Relaxed), LIGHT_PART_C);
        release_split_part(&in_flight, LIGHT_PART_C);
        assert!(claim_split_set(&in_flight, LIGHT_PART_A | LIGHT_PART_B));
    }

    /// A fake `run_phases` list: the 128-entry ring at `+0x50`, its indices
    /// at `+0x450..`, and the per-phase parallel flags at `[+0x530]`.
    struct FakeList {
        words: Vec<u64>,
        flags: Vec<u32>,
    }

    impl FakeList {
        fn new(ring: &[usize]) -> Self {
            let mut list = Self { words: vec![0; 0x540 / 8], flags: vec![1; 128] };
            for (j, &phase) in ring.iter().enumerate() {
                list.words[0x50 / 8 + 1 + j] = phase as u64;
            }
            list.set_u32(0x450, ring.len() as u32);
            list.set_u32(0x454, 0);
            list.set_u32(0x458, ring.len() as u32);
            list.words[0x530 / 8] = list.flags.as_ptr() as u64;
            list
        }

        fn set_u32(&mut self, at: usize, v: u32) {
            let w = &mut self.words[at / 8];
            let shift = (at % 8) * 8;
            *w = *w & !(0xFFFF_FFFFu64 << shift) | u64::from(v) << shift;
        }

        fn addr(&self) -> usize {
            self.words.as_ptr() as usize
        }

        fn count(&self) -> usize {
            (self.words[0x458 / 8] & 0xFFFF_FFFF) as usize
        }

        fn ring(&self) -> Vec<usize> {
            (0..self.count()).map(|j| self.words[0x50 / 8 + 1 + j] as usize).collect()
        }
    }

    fn fake_phase(dep_sem: usize, fn_ptr: usize, phase_id: u32) -> Box<RagePhase> {
        Box::new(RagePhase { dep_sem, fn_ptr, this_ptr: 0x7700, arg_u32: 3, phase_id, _pad: [0; 4] })
    }

    // Both tests reset the process-wide lighting epoch.
    static LIGHT_TEST: Mutex<()> = Mutex::new(());

    #[test]
    fn lighting_split_tracks_exact_source_instance_and_waits_for_drain() {
        let _guard = LIGHT_TEST.lock().unwrap();
        let base = 0x10_0000_0000usize;
        let light_fn = base + 0x015B_4AA0;
        let others: Vec<_> = (0..3).map(|n| fake_phase(0, base + 0x100 * n, 40 + n as u32)).collect();
        let first = fake_phase(0, light_fn, 1);
        let dup = fake_phase(0, light_fn, 1);
        let at = |p: &RagePhase| std::ptr::from_ref(p) as usize;
        let ring = [at(&others[0]), at(&first), at(&others[1]), at(&dup), at(&others[2])];

        let list = FakeList::new(&ring);
        assert_eq!(inject_lighting_split(list.addr(), base), (true, false, false));
        assert_eq!(list.ring(), [ring[0], ring[1], PART_B_PHASE.addr(), ring[2], ring[3], ring[4]]);
        assert_eq!(LIGHT_SRC_PHASE.load(Ordering::Acquire), at(&first));
        assert_eq!(LIGHT_IN_FLIGHT.load(Ordering::Acquire), LIGHT_PART_A | LIGHT_PART_B);
        assert_eq!(phase_seed_kind(at(&first)), PhaseSeedKind::LightA);
        assert_eq!(phase_seed_kind(at(&dup)), PhaseSeedKind::Normal);

        // The duplicate instance is not Part A: it runs unsplit.
        let kind = classify_exec_phase(at(&dup), 0x015B_4AA0, 1);
        assert_eq!(kind, ExecKind { light: 4, p11: 0, rt_bvh: false });
        assert_eq!(split_part_bits(kind), (0, 0));
        // The injected instance is Part A exactly once.
        let kind = classify_exec_phase(at(&first), 0x015B_4AA0, 1);
        assert_eq!(kind.light, 1);
        assert_eq!(split_part_bits(kind), (LIGHT_PART_A, 0));
        assert_eq!(classify_exec_phase(at(&first), 0x015B_4AA0, 1).light, 4);
        assert_eq!(classify_exec_phase(PART_B_PHASE.addr(), 0, 1).light, 2);

        // Part A finished, Part B still in flight: the next frame stays unsplit
        // and its ring is left alone.
        release_split_part(&LIGHT_IN_FLIGHT, LIGHT_PART_A);
        let next = FakeList::new(&ring);
        assert_eq!(inject_lighting_split(next.addr(), base), (false, false, false));
        assert_eq!(next.ring(), ring);
        assert_eq!(LIGHT_SRC_PHASE.load(Ordering::Acquire), 0);

        // Drained: the next frame splits again.
        release_split_part(&LIGHT_IN_FLIGHT, LIGHT_PART_B);
        assert_eq!(inject_lighting_split(next.addr(), base), (true, false, false));
        assert_eq!(LIGHT_SRC_PHASE.load(Ordering::Acquire), at(&first));
        assert!(take_split_source(&LIGHT_SRC_PHASE, at(&first)));
        LIGHT_IN_FLIGHT.store(0, Ordering::Release);
    }

    #[test]
    fn lighting_c_observes_a1_and_its_own_markers_with_bounded_waits() {
        use std::sync::mpsc;
        use std::time::Duration;

        let _guard = LIGHT_TEST.lock().unwrap();
        let soon = Duration::from_millis(20);
        let late = Duration::from_secs(5);
        let waiter = |epoch, mode, timeout| {
            let (tx, rx) = mpsc::channel();
            let worker = std::thread::spawn(move || {
                TLS_LIGHT_EPOCH.with(|c| c.set(epoch));
                light_wait_part_c(mode, Some(timeout));
                tx.send(()).unwrap();
            });
            (worker, rx)
        };
        let reset = |pending| {
            let epoch = light_sync_reset(pending);
            TLS_LIGHT_EPOCH.with(|c| c.set(epoch));
            epoch
        };

        // Neither A2 nor A1 reaching its redirect releases C before A1 exits.
        let epoch = reset(true);
        light_signal_past_46();
        light_claim_part_a1();
        let (worker, rx) = waiter(epoch, ThreeWaySync::Past46, soon);
        assert_eq!(rx.recv_timeout(soon * 2), Err(mpsc::RecvTimeoutError::Timeout));
        TLS_LIGHT_TIER.with(|c| c.set(4));
        TLS_LIGHT_ROLE.with(|c| c.set(1));
        assert_ne!(on_light_at_5120(), 0);
        assert_eq!(rx.recv_timeout(soon), Err(mpsc::RecvTimeoutError::Timeout));
        light_signal_part_a1_done();
        TLS_LIGHT_ROLE.with(|c| c.set(0));
        TLS_LIGHT_TIER.with(|c| c.set(0));
        rx.recv_timeout(late).unwrap();
        worker.join().unwrap();

        // A task returning early also signals A1, independently of A2 and B.
        let epoch = reset(true);
        light_signal_part_a1_done();
        let (worker, rx) = waiter(epoch, ThreeWaySync::Full, late);
        light_signal_part_a_done();
        assert_eq!(rx.recv_timeout(soon), Err(mpsc::RecvTimeoutError::Timeout));
        light_signal_part_b_done();
        rx.recv_timeout(late).unwrap();
        worker.join().unwrap();

        // A stale waiter must leave even when the next epoch also needs A1.
        let (worker, rx) = waiter(reset(true), ThreeWaySync::None, late);
        assert_eq!(rx.recv_timeout(soon), Err(mpsc::RecvTimeoutError::Timeout));
        let epoch = reset(true);
        rx.recv_timeout(late).unwrap();
        worker.join().unwrap();
        // An abandoned producer cannot strand C at shutdown.
        let (worker, rx) = waiter(epoch, ThreeWaySync::None, soon);
        rx.recv_timeout(late).unwrap();
        worker.join().unwrap();
        assert_eq!(LIGHT_MARKERS.load(Ordering::Acquire) & PART_A1_DONE, 0);
        reset(false);
        assert_ne!(LIGHT_MARKERS.load(Ordering::Acquire) & PART_A1_DONE, 0);
    }

    #[test]
    fn lighting_releases_only_consumers_whose_complete_mask_is_ready() {
        let _guard = LIGHT_TEST.lock().unwrap();
        let epoch = light_sync_reset(true);
        TLS_LIGHT_EPOCH.with(|c| c.set(epoch));
        let c = PART_A1_DONE | part_c_markers(ThreeWaySync::Past47);
        LIGHT_SYNC.lock().unwrap().waiting = [PAST_46, c];
        light_signal_past_46();
        assert_eq!(LIGHT_SYNC.lock().unwrap().waiting, [0, c]);
        light_signal_past_47();
        assert_eq!(LIGHT_SYNC.lock().unwrap().waiting, [0, c]);
        light_signal_part_a1_done();
        assert_eq!(LIGHT_SYNC.lock().unwrap().waiting, [0, 0]);
        // An early return supplies the skipped markers, but an old producer
        // cannot satisfy a new epoch's registration.
        let next = light_sync_reset(false);
        LIGHT_SYNC.lock().unwrap().waiting = [PAST_46, c];
        light_signal_part_a_done();
        assert_eq!(LIGHT_SYNC.lock().unwrap().waiting, [PAST_46, c]);
        TLS_LIGHT_EPOCH.with(|cell| cell.set(next));
        light_signal_part_a_done();
        assert_eq!(LIGHT_SYNC.lock().unwrap().waiting, [0, 0]);
    }

    #[test]
    fn lighting_b_and_c_park_independently_until_their_markers() {
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        let _guard = LIGHT_TEST.lock().unwrap();
        let epoch = light_sync_reset(true);
        TLS_LIGHT_EPOCH.with(|cell| cell.set(epoch));
        let (tx, rx) = mpsc::channel();
        let timeout = Duration::from_secs(5);
        let spawn = |role, need| {
            let tx = tx.clone();
            std::thread::spawn(move || {
                TLS_LIGHT_EPOCH.with(|cell| cell.set(epoch));
                light_wait(role, need, Some(timeout));
                tx.send(role).unwrap();
            })
        };
        let c_need = PART_A1_DONE | part_c_markers(ThreeWaySync::Past46);
        let b = spawn(WAITER_B, PAST_46);
        let c = spawn(WAITER_C, c_need);
        let start = Instant::now();
        while LIGHT_SYNC.lock().unwrap().waiting != [PAST_46, c_need] {
            assert!(start.elapsed() < timeout);
            std::thread::sleep(Duration::from_millis(1));
        }
        light_signal_past_46();
        assert_eq!(rx.recv_timeout(timeout).unwrap(), WAITER_B);
        assert_eq!(LIGHT_SYNC.lock().unwrap().waiting, [0, c_need]);
        light_signal_part_a1_done();
        assert_eq!(rx.recv_timeout(timeout).unwrap(), WAITER_C);
        b.join().unwrap();
        c.join().unwrap();
    }

    #[test]
    fn only_part_b_waits_before_the_reflection_rays_and_only_for_its_producer() {
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        let _guard = LIGHT_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let late = Duration::from_secs(5);
        let next_set = || {
            let epoch = light_sync_reset(false);
            TLS_LIGHT_EPOCH.with(|c| c.set(epoch));
            epoch
        };
        let part = |role, epoch, sync| {
            let (tx, rx) = mpsc::channel();
            let worker = std::thread::spawn(move || {
                TLS_LIGHT_ROLE.with(|c| c.set(role));
                TLS_LIGHT_EPOCH.with(|c| c.set(epoch));
                light_wait_at_62eb(sync);
                tx.send(()).unwrap();
            });
            (worker, rx)
        };

        // The producer's marker releases Part B, and so do the end of a
        // producer that never reached the marker, and the next split set.
        let releases: [fn(); 3] = [light_signal_past_46, light_signal_part_a_done, || {
            light_sync_reset(false);
        }];
        for release in releases {
            let (worker, rx) = part(2, next_set(), true);
            let start = Instant::now();
            while LIGHT_SYNC.lock().unwrap().waiting[WAITER_B] != PAST_46 {
                assert!(start.elapsed() < late, "Part B did not wait");
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Empty));
            release();
            rx.recv_timeout(late).unwrap();
            worker.join().unwrap();
        }

        // Marker still missing: an unsplit phase, A / A1, C and A2 go on, and
        // Part B does with the switch off. Marker passed: B does not wait.
        let epoch = next_set();
        let goes_on = |role, sync| {
            let (worker, rx) = part(role, epoch, sync);
            rx.recv_timeout(late).unwrap();
            worker.join().unwrap();
        };
        for (role, sync) in [(0, true), (1, true), (3, true), (4, true), (2, false)] {
            goes_on(role, sync);
        }
        assert_eq!(LIGHT_MARKERS.load(Ordering::Acquire) & PAST_46, 0);
        light_signal_past_46();
        goes_on(2, true);
    }

    #[test]
    fn p11_split_tracks_exact_source_instance_and_waits_for_drain() {
        let base = 0x20_0000_0000usize;
        let p11_fn = base + 0x0125_8AD0;
        let others: Vec<_> = (0..3).map(|n| fake_phase(0, base + 0x100 * n, 50 + n as u32)).collect();
        let first = fake_phase(0, p11_fn, 0x0B);
        let dup = fake_phase(0, p11_fn, 0x0B);
        let at = |p: &RagePhase| std::ptr::from_ref(p) as usize;
        let ring = [at(&others[0]), at(&first), at(&others[1]), at(&dup), at(&others[2])];

        let list = FakeList::new(&ring);
        assert!(!inject_p11_split(list.addr(), base, false));
        assert_eq!(list.ring(), ring);
        assert!(inject_p11_split(list.addr(), base, true));
        assert_eq!(list.ring(), [ring[0], ring[1], P11_B_PHASE.addr(), ring[2], ring[3], ring[4]]);
        assert_eq!(P11_SRC_PHASE.load(Ordering::Acquire), at(&first));
        assert_eq!(P11_IN_FLIGHT.load(Ordering::Acquire), P11_PART_A | P11_PART_B);

        assert_eq!(classify_exec_phase(at(&dup), 0x0125_8AD0, 0x0B).p11, 3);
        assert_eq!(classify_exec_phase(at(&first), 0x0125_8AD0, 0x0B).p11, 1);
        assert_eq!(classify_exec_phase(at(&first), 0x0125_8AD0, 0x0B).p11, 3);
        assert_eq!(classify_exec_phase(P11_B_PHASE.addr(), 0, 0x0B).p11, 2);

        // P11 Part B still in flight: no reuse of `P11_B_PHASE` this frame.
        release_split_part(&P11_IN_FLIGHT, P11_PART_A);
        let next = FakeList::new(&ring);
        assert!(!inject_p11_split(next.addr(), base, true));
        assert_eq!(next.ring(), ring);

        release_split_part(&P11_IN_FLIGHT, P11_PART_B);
        assert!(inject_p11_split(next.addr(), base, true));
        assert!(take_split_source(&P11_SRC_PHASE, at(&first)));
        P11_IN_FLIGHT.store(0, Ordering::Release);
    }

    // Stands in for a title function whose `call larp_light_at_5120_target`
    // was replaced by a `jmp` to the split stub (`SiteHook::Jump`): the stub
    // must make the call itself, with the arguments and stack of the call
    // site, and come back to the instruction after it with the result.
    std::arch::global_asm!(
        "
        .globl larp_test_site_5120
    larp_test_site_5120:
        push rbx
        sub rsp, 0x20
        mov rbx, rsp
        jmp larp_light_at_5120
        .globl larp_test_resume_5120
    larp_test_resume_5120:
        cmp rbx, rsp
        jne 2f
        add rsp, 0x20
        pop rbx
        ret
    2:
        ud2
        "
    );

    unsafe extern "C" {
        fn larp_test_site_5120(a: u64, b: u64) -> u64;
        fn larp_test_resume_5120();
    }

    extern "C" fn fake_5120_callee(a: u64, b: u64) -> u64 {
        a.wrapping_mul(3) ^ b
    }

    #[test]
    fn jumped_split_stub_makes_the_original_call_and_resumes_after_the_site() {
        LIGHT_5120_TARGET.store(fake_5120_callee as *const () as usize, Ordering::Release);
        LIGHT_5120_RESUME.store(larp_test_resume_5120 as *const () as usize, Ordering::Release);
        assert_eq!(TLS_LIGHT_TIER.with(Cell::get), 0);
        for (a, b) in [(1u64, 2u64), (0xDEAD_BEEF, 0x1234_5678_9ABC), (u64::MAX, 7)] {
            // SAFETY: the stub passes through (no split tier on this thread).
            assert_eq!(unsafe { larp_test_site_5120(a, b) }, a.wrapping_mul(3) ^ b);
        }
    }

    std::arch::global_asm!(
        "
        .globl larp_test_site_3f
    larp_test_site_3f:
        push rbx
        push rdi
        push rbp
        push r12
        sub rsp, 0x28
        mov rbp, rsp
        mov rbx, r8
        mov rdi, r9
        mov r12, r9
        jmp larp_light_at_3f
        .globl larp_test_resume_3f
    larp_test_resume_3f:
        cmp rbp, rsp
        jne 2f
        cmp rdi, r12
        jne 2f
        add rsp, 0x28
        pop r12
        pop rbp
        pop rdi
        pop rbx
        ret
    2:
        ud2
        "
    );

    unsafe extern "C" {
        fn larp_test_site_3f(a: u64, b: u64, fake_rbx: u64, fake_rdi: u64) -> u64;
        fn larp_test_resume_3f();
    }

    #[test]
    fn light_3f_stub_passthrough_preserves_stack_and_rdi() {
        LIGHT_MARKER_TARGET.store(fake_5120_callee as *const () as usize, Ordering::Release);
        LIGHT_3F_RESUME.store(larp_test_resume_3f as *const () as usize, Ordering::Release);
        assert_eq!(TLS_LIGHT_ROLE.with(Cell::get), 0);
        for (a, b, rbx_v, rdi_v) in [
            (7u64, 11u64, 0x1000_0100, 0xCAFE_BABE_0000_0001),
            (0xDEAD_BEEF, 42, 0x2000_0000, 0x0),
        ] {
            // SAFETY: `TLS_LIGHT_ROLE == 0`, so `larp_light_at_3f` takes the passthrough path.
            assert_eq!(unsafe { larp_test_site_3f(a, b, rbx_v, rdi_v) }, a.wrapping_mul(3) ^ b);
        }
    }

    std::arch::global_asm!(
        "
        .globl larp_test_site_vp
    larp_test_site_vp:
        push rbx
        sub rsp, 0xa0
        mov rbx, rdx
        mov [rsp + 0x98], rcx
        call larp_light_vp
        mov rdx, [rsp + 0x98]
        mov [rbx], rdx
        add rsp, 0xa0
        pop rbx
        ret
        "
    );

    unsafe extern "C" {
        fn larp_test_site_vp(original: usize, saved: *mut usize) -> usize;
    }

    #[test]
    fn lighting_viewport_stub_redirects_both_references_and_isolates_writes() {
        extern "system" fn fake_set_vp(vp: usize) -> usize {
            vp
        }
        LIGHT_SET_VP_TARGET.store(fake_set_vp as *const () as usize, Ordering::Release);
        let original = [0xABu8; LIGHT_VIEWPORT_SIZE];
        let source = original.as_ptr() as usize;
        let mut saved = 0;
        // SAFETY: the stub's caller has the checked stack layout and the
        // source covers a full viewport. Role zero must pass through.
        assert_eq!(unsafe { larp_test_site_vp(source, &mut saved) }, source);
        assert_eq!(saved, source);
        let mut copies = [0usize; 4];
        for role in 1..=4u8 {
            TLS_LIGHT_ROLE.with(|r| r.set(role));
            // SAFETY: this test alone invokes the stub with split roles.
            let vp = unsafe { larp_test_site_vp(source, &mut saved) };
            TLS_LIGHT_ROLE.with(|r| r.set(0));
            assert_eq!(vp, saved);
            assert_ne!(vp, source);
            assert_eq!(vp % 64, 0);
            copies[usize::from(role - 1)] = vp;
            // SAFETY: each role owns a full private viewport.
            unsafe {
                assert_eq!(std::slice::from_raw_parts(vp as *const u8, LIGHT_VIEWPORT_SIZE), original);
                std::ptr::write_bytes(vp as *mut u8, role, LIGHT_VIEWPORT_SIZE);
            }
        }
        for (i, vp) in copies.into_iter().enumerate() {
            // SAFETY: static storage is retained after the stub returns.
            let copy = unsafe { std::slice::from_raw_parts(vp as *const u8, LIGHT_VIEWPORT_SIZE) };
            assert!(copy.iter().all(|&b| b == i as u8 + 1));
        }
        assert_eq!(original, [0xAB; LIGHT_VIEWPORT_SIZE]);
    }

    #[test]
    fn p11_scene_tracking_uses_view_range_and_valid_texture_ids_only() {
        extern "system" fn record(ctx: usize, write: u8, tex: usize, range: *const u8, code: u16) {
            // SAFETY: the test context starts with four aligned scratch words.
            unsafe {
                let saved = ctx as *mut [usize; 4];
                *saved = [tex, write as usize, code as usize, range.cast::<u64>().read_unaligned() as usize];
            }
        }
        let mut context = vec![0usize; 0x12200 / 8];
        let ctx = context.as_mut_ptr() as usize;
        let mut texture = [0u16; 10];
        let tex = texture.as_mut_ptr() as usize;
        let mut view = [0usize, 0, 0x0605_0403_0201_FFFF];
        let vp = view.as_mut_ptr() as usize;
        // SAFETY: the fixtures cover every field in the verified request.
        unsafe {
            p11_track_scene_uav(ctx, 0, 7, record);
            p11_track_scene_uav(ctx, vp, 7, record);
            *((vp + 8) as *mut usize) = tex;
            for id in [0, 8, u16::MAX] {
                *((tex + 0x12) as *mut u16) = id;
                p11_track_scene_uav(ctx, vp, 7, record);
            }
            assert!(context.iter().all(|&word| word == 0));
            *((tex + 0x12) as *mut u16) = 7;
            p11_track_scene_uav(ctx, vp, 7, record);
            assert_eq!(context[..4], [tex, 1, 0x105, 0x0605_0403_0201]);
            assert_eq!(*((ctx + 0x121A4) as *const u8), 1);
        }
    }

    #[test]
    fn p11_split_requires_explicit_opt_in() {
        assert!(!parse_p11_split(None));
        for value in ["", "0", "false", "off", "NO", "auto", "2"] {
            assert!(!parse_p11_split(Some(value)));
        }
        for value in ["1", "true", " ON ", "Yes"] {
            assert!(parse_p11_split(Some(value)));
        }
    }

    #[test]
    fn mirror_snapshot_reaches_b_and_c_in_either_order_after_the_handoff() {
        let _guard = LIGHT_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mode = ThreeWaySync::Past46;
        for (producer, order) in [(1, [2, 3]), (4, [3, 2])] {
            let epoch = light_sync_reset(true);
            TLS_LIGHT_EPOCH.with(|c| c.set(epoch));
            let bytes = [producer; MIRROR_BYTES];
            record_mirror_weights(producer, 9, &bytes);
            assert!(!part_c_mirrors_ready(mode));
            light_signal_past_46();
            assert!(!part_c_mirrors_ready(mode));
            light_signal_part_a1_done();
            assert!(part_c_mirrors_ready(mode));
            for role in order {
                TLS_LIGHT_ROLE.with(|c| c.set(role));
                let weights = mirror_weights_for_worker().unwrap();
                assert_eq!((weights.epoch, weights.id, weights.bytes), (epoch, 9, bytes));
            }
            TLS_LIGHT_EPOCH.with(|c| c.set(epoch.wrapping_add(1)));
            assert!(!part_c_mirrors_ready(mode));
            assert!(mirror_weights_for_worker().is_none());
        }
        TLS_LIGHT_ROLE.with(|c| c.set(0));
    }

    #[test]
    fn unsynchronized_part_c_is_never_injected() {
        for value in ["none", "0", "OFF"] {
            assert!(!allow_three_way(parse_three_way_sync(Some(value)), None));
        }
        for mode in [ThreeWaySync::Past46, ThreeWaySync::Past47, ThreeWaySync::Full] {
            assert!(allow_three_way(mode, None));
            assert!(!allow_three_way(mode, Some("0")));
            assert!(!allow_three_way(mode, Some(" off ")));
        }
    }

    #[test]
    fn mirror_weights_survive_an_unsplit_frame_while_b_is_pending() {
        let _guard = LIGHT_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let in_flight = AtomicU32::new(0);
        let two = LIGHT_PART_A | LIGHT_PART_B;
        let three = two | LIGHT_PART_C;
        for (role, mask) in [(1, two), (1, three), (4, three | LIGHT_PART_A2)] {
            assert!(claim_split_set(&in_flight, mask));
            let epoch = light_sync_reset(false);
            TLS_LIGHT_EPOCH.with(|c| c.set(epoch));
            TLS_LIGHT_ROLE.with(|c| c.set(role));
            record_mirror_weights(role, 9, &[role; MIRROR_BYTES]);
            light_signal_past_46();
            assert!(mirror_weights_for_worker().is_none(), "only B and C consume the weights");
            release_split_part(&in_flight, mask & !LIGHT_PART_B);

            // Delay B until the next frame has tried to split and uploaded
            // different weights on the unsplit path (role 0).
            assert!(!claim_split_set(&in_flight, mask));
            TLS_LIGHT_ROLE.with(|c| c.set(0));
            record_mirror_weights(0, 10, &[0xFF; MIRROR_BYTES]);
            let b = std::thread::spawn(move || {
                TLS_LIGHT_ROLE.with(|c| c.set(2));
                TLS_LIGHT_EPOCH.with(|c| c.set(epoch));
                mirror_weights_for_worker().unwrap()
            });
            let weights = b.join().unwrap();
            assert_eq!(weights.id, 9);
            assert_eq!(weights.bytes, [role; MIRROR_BYTES]);
            release_split_part(&in_flight, LIGHT_PART_B);
        }
    }

    #[test]
    fn three_way_sync_defaults_to_past46_and_accepts_overrides() {
        assert_eq!(parse_three_way_sync(None), ThreeWaySync::Past46);
        assert_eq!(parse_three_way_sync(Some("")), ThreeWaySync::Past46);
        assert_eq!(parse_three_way_sync(Some("unknown")), ThreeWaySync::Past46);
        assert_eq!(parse_three_way_sync(Some("past46")), ThreeWaySync::Past46);
        assert_eq!(parse_three_way_sync(Some("46")), ThreeWaySync::Past46);
        assert_eq!(parse_three_way_sync(Some("past47")), ThreeWaySync::Past47);
        assert_eq!(parse_three_way_sync(Some("47")), ThreeWaySync::Past47);
        assert_eq!(parse_three_way_sync(Some("full")), ThreeWaySync::Full);
        assert_eq!(parse_three_way_sync(Some("all")), ThreeWaySync::Full);
        assert_eq!(parse_three_way_sync(Some("none")), ThreeWaySync::None);
        assert_eq!(parse_three_way_sync(Some("0")), ThreeWaySync::None);
        assert_eq!(parse_three_way_sync(Some("off")), ThreeWaySync::None);
    }

    #[test]
    fn lighting_dil_snapshot_matches_retail_conjunction_and_null_falls_back() {
        let null_slot: usize = 0;
        // SAFETY: `null_slot` is a valid stack `usize` holding null.
        assert_eq!(unsafe { lighting_dil_snapshot(&null_slot) }, None);

        let mut backing = vec![0u64; 0x260 / 8];
        let slot: usize = backing.as_ptr() as usize;
        let bytes = backing.as_mut_ptr().cast::<u8>();
        // SAFETY: `backing` is 8-aligned and covers `+0x8` (u32) and `+0x248` (u64).
        unsafe {
            assert_eq!(lighting_dil_snapshot(&slot), Some(false));
            *(bytes.add(0x248) as *mut u64) = 0x1234;
            assert_eq!(lighting_dil_snapshot(&slot), Some(false));
            *(bytes.add(0x008) as *mut u32) = 1;
            assert_eq!(lighting_dil_snapshot(&slot), Some(true));
            *(bytes.add(0x248) as *mut u64) = 0;
            assert_eq!(lighting_dil_snapshot(&slot), Some(false));
        }
    }

    #[test]
    fn deferred_mirror_cbv_layout_and_blend() {
        let flags = deferred_mirror_flags(0x1234_5678);
        assert_eq!(size_of_val(&flags), 16);
        assert_eq!(flags.0.as_ptr().align_offset(16), 0);
        assert_eq!(flags.0, [0x1234_5678, 0, 0, 0]);

        let weights = [0.125, 0.25, 0.5, 1.0, 2.0];
        let mut taus = [4.0, 2.0].into_iter();
        let blend = deferred_mirror_blend(weights, 1.0, || taus.next().unwrap(), f32::exp);
        assert_eq!(taus.next(), None);
        assert_eq!(size_of_val(&blend), 48);
        assert_eq!(blend.0.as_ptr().align_offset(16), 0);
        assert_eq!(&blend.0[..5], &weights);
        assert_eq!(&blend.0[5..8], &[0.0; 3]);
        assert_eq!(blend.0[8], (-0.25_f32).exp());
        assert_eq!(blend.0[9], (-1.0_f32).exp());
        assert_eq!(&blend.0[10..], &[0.0; 2]);
    }

    #[test]
    fn clear_p11_rt_active_flag_clears_only_active_state() {
        // SAFETY: null is a safe no-op.
        unsafe { clear_p11_rt_active_flag(0) };

        let mut gctx = vec![0u8; 0x12380];
        let base = gctx.as_mut_ptr() as usize;
        // SAFETY: `gctx` covers offset `+0x1237c`.
        unsafe {
            gctx[0x1237C] = 1;
            clear_p11_rt_active_flag(base);
            assert_eq!(gctx[0x1237C], 0);
            // Non-1 sentinel values must stay untouched, matching `cmp byte [rcx+0x1237c], 1; jne`.
            gctx[0x1237C] = 2;
            clear_p11_rt_active_flag(base);
            assert_eq!(gctx[0x1237C], 2);
        }
    }
}

unsafe extern "C" {
    fn larp_shadow_view_r12();
    fn larp_shadow_view_r15();
    fn larp_track_load_first();
    fn larp_track_store_first();
    fn larp_track_clear_second();
    fn larp_track_load_second();
    fn larp_track_store_second();
    fn larp_track_clear_first();
}

// One routine for each of the six instructions (`track_slots`), called in
// its place: the instruction itself for a slot below five, else the same
// on the cell `track_cell` gives. `larp_track_cell` takes the record,
// the slot and the kind on the stack, returns the cell in rax and keeps
// every other register and the flags; the two that clear keep the flags
// themselves, the others stand before a `test` or a `cmp`.
std::arch::global_asm!(
    "
    .globl larp_track_cell
larp_track_cell:
    pushfq
    push rbp
    mov rbp, rsp
    push rcx
    push rdx
    push r8
    push r9
    push r10
    push r11
    lea rsp, [rsp - 0x80]
    and rsp, -16
    movups [rsp + 0x20], xmm0
    movups [rsp + 0x30], xmm1
    movups [rsp + 0x40], xmm2
    movups [rsp + 0x50], xmm3
    movups [rsp + 0x60], xmm4
    movups [rsp + 0x70], xmm5
    mov rcx, [rbp + 40]
    mov rdx, [rbp + 32]
    mov r8, [rbp + 24]
    call {cell}
    movups xmm0, [rsp + 0x20]
    movups xmm1, [rsp + 0x30]
    movups xmm2, [rsp + 0x40]
    movups xmm3, [rsp + 0x50]
    movups xmm4, [rsp + 0x60]
    movups xmm5, [rsp + 0x70]
    lea rsp, [rbp - 48]
    pop r11
    pop r10
    pop r9
    pop r8
    pop rdx
    pop rcx
    pop rbp
    popfq
    ret

    .globl larp_shadow_view
larp_shadow_view:
    pushfq
    push rbp
    mov rbp, rsp
    push rcx
    push rdx
    push r8
    push r9
    push r10
    push r11
    lea rsp, [rsp - 0x80]
    and rsp, -16
    movups [rsp + 0x20], xmm0
    movups [rsp + 0x30], xmm1
    movups [rsp + 0x40], xmm2
    movups [rsp + 0x50], xmm3
    movups [rsp + 0x60], xmm4
    movups [rsp + 0x70], xmm5
    mov rcx, [rbp + 40]
    mov rdx, [rbp + 32]
    mov r8, [rbp + 24]
    call {view}
    movups xmm0, [rsp + 0x20]
    movups xmm1, [rsp + 0x30]
    movups xmm2, [rsp + 0x40]
    movups xmm3, [rsp + 0x50]
    movups xmm4, [rsp + 0x60]
    movups xmm5, [rsp + 0x70]
    lea rsp, [rbp - 48]
    pop r11
    pop r10
    pop r9
    pop r8
    pop rdx
    pop rcx
    pop rbp
    popfq
    ret

    .globl larp_shadow_view_r12
larp_shadow_view_r12:
    pushfq
    cmp eax, 80
    jae 1f
    mov rax, [rax + rdx]
    mov r12, [rax + rcx*8]
    popfq
    ret
1:  push rdx
    push rax
    push rcx
    call larp_shadow_view
    lea rsp, [rsp + 24]
    mov r12, rax
    popfq
    ret

    .globl larp_shadow_view_r15
larp_shadow_view_r15:
    pushfq
    cmp eax, 80
    jae 1f
    mov rax, [rax + rdx]
    mov r15, [rax + rcx*8]
    popfq
    ret
1:  push rdx
    push rax
    push rcx
    call larp_shadow_view
    lea rsp, [rsp + 24]
    mov r15, rax
    popfq
    ret

    .globl larp_track_load_first
larp_track_load_first:
    cmp edi, 5
    jae 1f
    mov r12, [r13 + rdi*8]
    ret
1:  push rax
    push r13
    push rdi
    push 0
    call larp_track_cell
    lea rsp, [rsp + 24]
    mov r12, [rax]
    pop rax
    ret

    .globl larp_track_store_first
larp_track_store_first:
    cmp edi, 5
    jae 1f
    mov [r13 + rdi*8], r12
    ret
1:  push rax
    push r13
    push rdi
    push 0
    call larp_track_cell
    lea rsp, [rsp + 24]
    mov [rax], r12
    pop rax
    ret

    .globl larp_track_clear_second
larp_track_clear_second:
    pushfq
    cmp edi, 5
    jae 1f
    mov qword ptr [r13 + rdi*8 + 0x28], 0
    popfq
    ret
1:  push rax
    push r13
    push rdi
    push 1
    call larp_track_cell
    lea rsp, [rsp + 24]
    mov qword ptr [rax], 0
    pop rax
    popfq
    ret

    .globl larp_track_load_second
larp_track_load_second:
    cmp r12d, 5
    jae 1f
    mov rbx, [r14 + r12*8 + 0x28]
    ret
1:  push rax
    push r14
    push r12
    push 1
    call larp_track_cell
    lea rsp, [rsp + 24]
    mov rbx, [rax]
    pop rax
    ret

    .globl larp_track_store_second
larp_track_store_second:
    cmp r12d, 5
    jae 1f
    mov [r14 + r12*8 + 0x28], rbx
    ret
1:  push rax
    push r14
    push r12
    push 1
    call larp_track_cell
    lea rsp, [rsp + 24]
    mov [rax], rbx
    pop rax
    ret

    .globl larp_track_clear_first
larp_track_clear_first:
    pushfq
    cmp r12d, 5
    jae 1f
    mov qword ptr [r14 + r12*8], 0
    popfq
    ret
1:  push rax
    push r14
    push r12
    push 0
    call larp_track_cell
    lea rsp, [rsp + 24]
    mov qword ptr [rax], 0
    pop rax
    popfq
    ret
    ",
    cell = sym track_cell,
    view = sym shadow_view,
);

/// `frame_run_render_phases` as it was.
static RUN_PHASES: AtomicUsize = AtomicUsize::new(0);

/// In place of `frame_run_render_phases(list)`, whose first call makes the
/// recording threads: before that call, the added threads' elements of the
/// arrays marked so become copies of the build's last one (which no thread
/// has had for its own yet), their wait semaphores are made, and the
/// setters start to run for them too.
extern "system" fn run_phases(list: usize, b: usize, c: usize, d: usize) -> u64 {
    static FIRST: std::sync::Once = std::sync::Once::new();
    FIRST.call_once(|| {
        let Some(live) = LIVE.get() else { return };
        let s = live.table;
        for (i, t) in s.tables.iter().enumerate() {
            if t.fill == Fill::Copy {
                // SAFETY: elements of an array of ours, `stride` long each;
                // no thread has an added element's index yet.
                live.added_elements(i, |element, last| unsafe {
                    std::ptr::copy_nonoverlapping(last as *const u8, element as *mut u8, t.stride);
                    for &at in t.fix {
                        let pointer = (element + at) as *mut usize;
                        if let Some(inside) = pointer.read().checked_sub(last).filter(|&inside| inside < t.stride) {
                            pointer.write(element + inside);
                        }
                    }
                });
            }
        }
        // SAFETY: the title's own maker of these semaphores, on its render
        // thread; the table of handles is ours, 16 long.
        let create: extern "system" fn(u32) -> usize = unsafe { std::mem::transmute(live.base + s.semaphore_create) };
        live.added_elements(s.wait_semaphores, |element, _| unsafe { (element as *mut usize).write(create(0)) });
        larp_loader::replay_for(live.added);
    });
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { std::mem::transmute(RUN_PHASES.load(Ordering::Acquire)) };
    let base = LPT_BASE.load(Ordering::Acquire);
    let (split, split_3way, split_4way) = if base != 0 && lighting_split_installed() {
        inject_lighting_split(list, base)
    } else {
        (false, false, false)
    };
    let p11_split = if base != 0 && p11_split_installed() {
        inject_p11_split(list, base, p11_split_enabled())
    } else {
        false
    };
    SPLIT_ACTIVE_THIS_FRAME.store(split, Ordering::Release);
    SPLIT_3WAY_ACTIVE_THIS_FRAME.store(split_3way, Ordering::Release);
    SPLIT_4WAY_ACTIVE_THIS_FRAME.store(split_4way, Ordering::Release);
    P11_SPLIT_ACTIVE_THIS_FRAME.store(p11_split, Ordering::Release);
    // The render half (`larp_core::phase::in_run_phases`): SysDependency
    // workers then sleep without spinning (`LARP_PHASE_AWARE_SPIN`).
    larp_core::phase::run_phases_enter();
    let result = original(list, b, c, d);
    // Wake any worker whose start was still deferred before the frame's
    // flags go. Split roles do not depend on these flags (a part is known by
    // its address or exact source instance, its tier fixed at injection),
    // and the next frame splits only once every part has finished
    // (`LIGHT_IN_FLIGHT` / `P11_IN_FLIGHT`); the flags only weigh the
    // scheduling of this frame's waves.
    lpt_flush_deferred_wakes();
    lpt_flush_pending_wakes();
    SPLIT_ACTIVE_THIS_FRAME.store(false, Ordering::Release);
    SPLIT_3WAY_ACTIVE_THIS_FRAME.store(false, Ordering::Release);
    SPLIT_4WAY_ACTIVE_THIS_FRAME.store(false, Ordering::Release);
    P11_SPLIT_ACTIVE_THIS_FRAME.store(false, Ordering::Release);
    larp_core::phase::run_phases_exit();
    result
}

// ============================================================================
// Dynamic LPT Scheduler, 4-Way Lighting Split, P11 Split & RT P78 Boost
// Adapted from `larp-more-better` / `cuddlyblanket/larp-frontier`
// (GPL-3.0-or-later), strictly gated and byte-verified against retail 1.0.2.1.
// ============================================================================

/// Retail `1.0.2.1` executable BLAKE3 digest (`larp_game::hooks`).
const RETAIL_1_0_2_1_BLAKE3: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const RETAIL_RUN_PHASES_RVA: usize = 0x43C_38A0;

const THREAD_PRIORITY_ABOVE_NORMAL: i32 = 1;
const THREAD_PRIORITY_HIGHEST: i32 = 2;
const THREAD_PRIORITY_TIME_CRITICAL: i32 = 15;
const THREAD_PRIORITY_ERROR_RETURN: i32 = i32::MAX;

#[cfg(windows)]
#[repr(C)]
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

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThread() -> isize;
    fn GetThreadPriority(thread: isize) -> i32;
    fn SetThreadPriority(thread: isize, priority: i32) -> i32;
    fn VirtualQuery(
        address: *const core::ffi::c_void,
        buffer: *mut MemoryBasicInformation,
        length: usize,
    ) -> usize;
}

/// Returns true only for the exact byte-verified retail `1.0.2.1` executable.
fn is_retail_1_0_2_1(blake3_hex: &str, run_phases_rva: usize) -> bool {
    blake3_hex.eq_ignore_ascii_case(RETAIL_1_0_2_1_BLAKE3) && run_phases_rva == RETAIL_RUN_PHASES_RVA
}

#[derive(Clone, Copy)]
struct ByteCheck {
    name: &'static str,
    rva: usize,
    expected: &'static [u8],
}

#[derive(Clone, Copy)]
struct CallSitePatch {
    name: &'static str,
    rva: usize,
    expected: [u8; 5],
}

/// Formats bytes as lowercase hex for mismatch diagnostics.
fn hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Verifies every expected byte signature at `base + rva` before any patch is
/// written. Fails closed with a descriptive error on the first mismatch.
///
/// # Safety
/// Every `[base + check.rva .. base + check.rva + check.expected.len()]` range
/// must point to readable mapped memory.
unsafe fn verify_byte_checks(base: usize, checks: &[ByteCheck]) -> Result<(), String> {
    for check in checks {
        // SAFETY: caller guarantees readable mapped memory for this image.
        let actual = unsafe { std::slice::from_raw_parts((base + check.rva) as *const u8, check.expected.len()) };
        if actual != check.expected {
            return Err(format!(
                "{} at title+{:#x} byte mismatch (expected {}, got {})",
                check.name,
                check.rva,
                hex_bytes(check.expected),
                hex_bytes(actual),
            ));
        }
    }
    Ok(())
}

/// Verifies every 5-byte `E8 rel32` call site at `base + rva` before any hook
/// in the group is installed.
///
/// # Safety
/// Every `[base + site.rva .. base + site.rva + 5]` range must point to
/// readable mapped memory.
unsafe fn verify_call_sites(base: usize, sites: &[CallSitePatch]) -> Result<(), String> {
    for site in sites {
        if site.expected[0] != 0xE8 {
            return Err(format!("{} at title+{:#x} is not a direct call (E8)", site.name, site.rva));
        }
        // SAFETY: caller guarantees readable mapped memory for this image.
        let actual = unsafe { std::slice::from_raw_parts((base + site.rva) as *const u8, 5) };
        if actual != site.expected {
            return Err(format!(
                "{} at title+{:#x} byte mismatch (expected {}, got {})",
                site.name,
                site.rva,
                hex_bytes(&site.expected),
                hex_bytes(actual),
            ));
        }
    }
    Ok(())
}

// Retail 1.0.2.1 byte-verified call sites and target prologues.
const SITE_LOCK: CallSitePatch = CallSitePatch { name: "lpt_lock_and_wake", rva: 0x43C_3B41, expected: [0xE8, 0xFA, 0x7A, 0xAD, 0x00] };
const SITE_WAKE: CallSitePatch = CallSitePatch { name: "lpt_defer_wake", rva: 0x43C_407A, expected: [0xE8, 0xB1, 0x18, 0xC4, 0xFB] };
const SITE_POP_LOCK: CallSitePatch = CallSitePatch { name: "lpt_worker_lock_and_pick", rva: 0x43C_42AC, expected: [0xE8, 0x8F, 0x73, 0xAD, 0x00] };
const SITE_EXEC: CallSitePatch = CallSitePatch { name: "lpt_exec_task", rva: 0x43C_430F, expected: [0xE8, 0x5C, 0x00, 0x00, 0x00] };
/// The two `call 0x4e9b630` (`unlock(queue_mutex)`) that end the flush loop
/// begun at `SITE_LOCK` (larp-more-better v0.6.3, `LARP_SUBRENDER_UNLOCK_WAKE`).
const SITE_UNLOCK: CallSitePatch = CallSitePatch { name: "lpt_unlock_and_wake", rva: 0x43C_3B96, expected: [0xE8, 0x95, 0x7A, 0xAD, 0x00] };
const SITE_UNLOCK_FULL: CallSitePatch =
    CallSitePatch { name: "lpt_unlock_and_wake (full ring)", rva: 0x43C_3C08, expected: [0xE8, 0x23, 0x7A, 0xAD, 0x00] };
/// The title's `queue_mutex` lock and unlock functions.
const QUEUE_LOCK_RVA: usize = 0x4E9_B640;
const QUEUE_UNLOCK_RVA: usize = 0x4E9_B630;

// The end of a wave in `run_phases` (`LARP_SUBRENDER_DEFER_WAKE`). For each
// worker it woke, the render thread takes the queue mutex (`SITE_LOCK`),
// queues one NULL sentinel, leaves the mutex and releases the queue's
// semaphore (`0x43c3b3e..0x43c3bf1`); a full ring skips the sentinel. Then
// it waits for each task's done event (`0x43c3d48..`) and for each worker's.
const SITE_WAVE_WAIT: CallSitePatch = CallSitePatch { name: "lpt_wave_wait", rva: 0x43C_3D58, expected: [0xE8, 0x73, 0x47, 0xDB, 0xFB] };
/// `mov edx, INFINITE; jmp [WaitForSingleObject]`.
const WAVE_WAIT_RVA: usize = 0x0017_84D0;
/// The workers the title woke for the wave in flight: its sentinel loop's bound.
const WAVE_WORKERS_RVA: usize = 0x09C3_D7DC;
/// The entries of the workers' task ring.
const QUEUE_RING_LEN: usize = 128;
const DEFER_WAKE_CHECKS: [ByteCheck; 5] = [
    // cmp dword [workers], 0; movabs rdi, 1 << 32; je 0x43c3d3b;
    // xor r14d, r14d; mov rcx, rbx (then `SITE_LOCK`)
    ByteCheck {
        name: "sentinel loop entry",
        rva: 0x043C_3B24,
        expected: &[
            0x83, 0x3D, 0xB1, 0x9C, 0x87, 0x05, 0x00, 0x48, 0xBF, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x0F, 0x84, 0x00, 0x02, 0x00, 0x00, 0x45, 0x31, 0xF6, 0x48, 0x89, 0xD9,
        ],
    },
    // mov eax, [count]; cmp eax, 0x80; je 0x43c3c05; mov eax, [write];
    // inc eax; mov [write], eax; cmp eax, 0x80; je 0x43c3bf6;
    // mov eax, [write]; lea rcx, [ring]; cdqe; mov qword [rcx + rax*8], 0;
    // mov rcx, rbx; mov eax, [write]; inc dword [count]; call 0x4e9b630
    ByteCheck {
        name: "sentinel push",
        rva: 0x043C_3B46,
        expected: &[
            0x8B, 0x05, 0x04, 0x83, 0x87, 0x05, 0x3D, 0x80, 0x00, 0x00, 0x00, 0x0F, 0x84, 0xAE, 0x00, 0x00, 0x00,
            0x8B, 0x05, 0xEB, 0x82, 0x87, 0x05, 0xFF, 0xC0, 0x89, 0x05, 0xE3, 0x82, 0x87, 0x05, 0x3D, 0x80, 0x00,
            0x00, 0x00, 0x0F, 0x84, 0x86, 0x00, 0x00, 0x00, 0x8B, 0x05, 0xD2, 0x82, 0x87, 0x05, 0x48, 0x8D, 0x0D,
            0xB3, 0x7E, 0x87, 0x05, 0x48, 0x98, 0x48, 0xC7, 0x04, 0xC1, 0x00, 0x00, 0x00, 0x00, 0x48, 0x89, 0xD9,
            0x8B, 0x05, 0xB8, 0x82, 0x87, 0x05, 0xFF, 0x05, 0xBA, 0x82, 0x87, 0x05, 0xE8, 0x95, 0x7A, 0xAD, 0x00,
        ],
    },
    // inc r14d; cmp r14d, [workers]; jb 0x43c3b3e; jmp 0x43c3d3b
    ByteCheck {
        name: "sentinel loop end",
        rva: 0x043C_3BE1,
        expected: &[
            0x41, 0xFF, 0xC6, 0x44, 0x3B, 0x35, 0xF1, 0x9B, 0x87, 0x05, 0x0F, 0x82, 0x4D, 0xFF, 0xFF, 0xFF, 0xE9,
            0x45, 0x01, 0x00, 0x00,
        ],
    },
    // mov rdi, rbp; mov r12d, r12d; lea r14, [tasks + 0x28]; mov rcx, r14;
    // lea rbp, [r14 - 0x28]; call 0x55acf10; mov rcx, [r14 - 0x10]
    // (then `SITE_WAVE_WAIT`)
    ByteCheck {
        name: "wave completion wait",
        rva: 0x043C_3D3B,
        expected: &[
            0x48, 0x89, 0xEF, 0x45, 0x89, 0xE4, 0x4C, 0x8D, 0x35, 0x40, 0x81, 0x87, 0x05, 0x4C, 0x89, 0xF1, 0x49,
            0x8D, 0x6E, 0xD8, 0xE8, 0xBC, 0x91, 0x1E, 0x01, 0x49, 0x8B, 0x4E, 0xF0,
        ],
    },
    ByteCheck {
        name: "wait wrapper",
        rva: WAVE_WAIT_RVA,
        expected: &[0xBA, 0xFF, 0xFF, 0xFF, 0xFF, 0x48, 0xFF, 0x25, 0x44, 0xB6, 0x61, 0x06],
    },
];

const FREE_PHASE_RVA: usize = 0x04EA_5B20;
const FREE_PHASE_ENTRY: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20];
const FREE_PHASE_CHECKS: [ByteCheck; 2] = [
    ByteCheck { name: "free_phase entry", rva: FREE_PHASE_RVA, expected: &FREE_PHASE_ENTRY },
    // `mov qword ptr [rax + 0x10e8], 0` replicated in `safe_free_phase`.
    ByteCheck {
        name: "free_phase tls clear",
        rva: 0x04EA_5B43,
        expected: &[0x48, 0xC7, 0x80, 0xE8, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
    },
];

// Adapted from VODKA v0.8.0, GPL-3.0-or-later (#3051 per-role lighting
// viewport, #3543 mirror filter weights).
const SITE_LIGHT_VP: CallSitePatch = CallSitePatch { name: "light_vp", rva: 0x015B_4B3A, expected: [0xE8, 0xA1, 0xF3, 0xA4, 0x03] };
const SITE_LIGHT_3F: CallSitePatch = CallSitePatch { name: "light_at_3f", rva: 0x015B_4B71, expected: [0xE8, 0xDA, 0x4E, 0xDB, 0xFE] };
const SITE_LIGHT_5120: CallSitePatch = CallSitePatch { name: "light_at_5120", rva: 0x015B_5120, expected: [0xE8, 0x4B, 0x7A, 0xB1, 0x03] };
const SITE_MIRROR_WEIGHTS: CallSitePatch =
    CallSitePatch { name: "mirror_weights", rva: 0x025E_852E, expected: [0xE8, 0x2D, 0x4F, 0x85, 0x02] };
const SITE_LIGHT_47: CallSitePatch = CallSitePatch { name: "light_at_47", rva: 0x015B_58AE, expected: [0xE8, 0x9D, 0x41, 0xDB, 0xFE] };
const SITE_LIGHT_48: CallSitePatch = CallSitePatch { name: "light_at_48", rva: 0x015B_5C14, expected: [0xE8, 0x37, 0x3E, 0xDB, 0xFE] };
const SITE_LIGHT_49: CallSitePatch = CallSitePatch { name: "light_at_49", rva: 0x015B_5C66, expected: [0xE8, 0xE5, 0x3D, 0xDB, 0xFE] };
const SITE_LIGHT_49B: CallSitePatch = CallSitePatch { name: "light_at_49b", rva: 0x015B_6207, expected: [0xE8, 0x04, 0x23, 0xCE, 0x01] };
// Adapted from VODKA v0.9.0 (7de8424a4), GPL-3.0-or-later (`light_at_62eb`).
const SITE_LIGHT_62EB: CallSitePatch = CallSitePatch { name: "light_at_62eb", rva: 0x015B_62EB, expected: [0xE8, 0x30, 0x40, 0xFE, 0x01] };
const SITE_LIGHT_63B4: CallSitePatch = CallSitePatch { name: "light_at_63b4", rva: 0x015B_63B4, expected: [0xE8, 0x27, 0xBF, 0xD1, 0x03] };
const SITE_LIGHT_4E: CallSitePatch = CallSitePatch { name: "light_at_4e", rva: 0x015B_644A, expected: [0xE8, 0x01, 0x36, 0xDB, 0xFE] };

// Both mirror helpers are short wrappers. Check each entire entry, including
// the final jump, before installing any part of the lighting split. They are
// also the upload/notify pair `rebind_deferred_mirror_cbvs` calls.
const MIRROR_UPLOAD: ByteCheck = ByteCheck {
    name: "mirror weights upload",
    rva: 0x04E3_D460,
    expected: &[0x48, 0x81, 0xC1, 0x80, 0x27, 0x01, 0x00, 0xE9, 0x54, 0xA4, 0x1F, 0xFB],
};
const MIRROR_NOTIFY: ByteCheck = ByteCheck {
    name: "mirror weights notify",
    rva: 0x04DA_8E20,
    expected: &[0x0F, 0xB7, 0xD2, 0x41, 0xB1, 0x01, 0xC1, 0xEA, 0x02, 0xE9, 0xE2, 0xDC, 0x25, 0xFB],
};
const LIGHT_2WAY_TARGET_CHECKS: [ByteCheck; 7] = [
    MIRROR_UPLOAD,
    MIRROR_NOTIFY,
    // The title uploads the 48-byte mirror constants from the stack, then
    // notifies the context with the returned pointer and clears its slot flag.
    ByteCheck {
        name: "mirror weights upload arguments",
        rva: 0x025E_851B,
        expected: &[
            0x4C, 0x8D, 0x44, 0x24, 0x20, 0x41, 0xB9, 0x30, 0x00, 0x00, 0x00,
            0x89, 0xF2, 0xC1, 0xEB, 0x02, 0x48, 0x89, 0xF9,
        ],
    },
    ByteCheck {
        name: "mirror weights notify and clear",
        rva: 0x025E_8533,
        expected: &[
            0x48, 0x89, 0xF9, 0x89, 0xF2, 0x49, 0x89, 0xC0, 0xE8, 0xE0, 0x08, 0x7C, 0x02,
            0x66, 0xC7, 0x84, 0x5F, 0xC0, 0x70, 0x00, 0x00, 0x00, 0x00,
        ],
    },
    // lea rcx, [rbx + 0x780] / mov [rsp + 0x98], rcx before SITE_LIGHT_VP.
    ByteCheck {
        name: "lighting viewport and saved slot",
        rva: 0x015B_4B2B,
        expected: &[0x48, 0x8D, 0x8B, 0x80, 0x07, 0x00, 0x00, 0x48, 0x89, 0x8C, 0x24, 0x98, 0x00, 0x00, 0x00],
    },
    ByteCheck { name: "lighting body", rva: 0x015B_4AB0, expected: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54] },
    ByteCheck { name: "lighting epilog", rva: 0x015B_6D84, expected: &[0xE8, 0xF7, 0x65, 0xA7, 0x00, 0xE8, 0xD2, 0xD3, 0xA4, 0x03] },
];
/// `0x15b5c3c`: `mov eax, [rip + 0x5852eea]` (strict), then the title's TLS
/// array load at `0x15b5c42`, which `larp_loader::tls` rewrites when the
/// image's TLS index is not 0.
const LIGHT_49_TARGET_CHECK: TlsLoadCheck =
    TlsLoadCheck { name: "lighting 0x49 target", rva: 0x015B_5C3C, prefix: &[0x8B, 0x05, 0xEA, 0x2E, 0x85, 0x05] };

/// A strict byte prefix followed by one 9-byte `mov r64, gs:[0x58]`.
#[derive(Clone, Copy)]
struct TlsLoadCheck {
    name: &'static str,
    rva: usize,
    prefix: &'static [u8],
}

/// Length of `mov rcx, gs:[0x58]` (`65 48 8B 0C 25 58 00 00 00`).
const TLS_LOAD_LEN: usize = 9;
/// Exact retail `mov rcx, gs:[0x58]` at `0x15b5c42`.
const TLS_RCX_LOAD: [u8; TLS_LOAD_LEN] = [0x65, 0x48, 0x8B, 0x0C, 0x25, 0x58, 0x00, 0x00, 0x00];
/// What `larp_loader::tls::patch` leaves after its `call thunks[1]` (`nop4`).
const TLS_LOAD_RELOCATED_TAIL: [u8; 4] = [0x0F, 0x1F, 0x40, 0x00];
/// `lea rcx, [rcx + disp32]` emitted by `larp_loader::tls::thunks` for `rcx` (`reg = 1`).
const TLS_RCX_THUNK_LEA: [u8; 3] = [0x48, 0x8D, 0x89];
/// Exact length of the `rcx` thunk: `mov rcx, gs:[0x58]` (9) + `lea rcx, [rcx + disp32]` (7) + `ret` (1).
const TLS_RCX_THUNK_LEN: usize = 17;

/// True when `[addr .. addr + len]` lies inside one committed, readable page range.
#[cfg(windows)]
fn is_readable_range(addr: usize, len: usize) -> bool {
    const MEM_COMMIT: u32 = 0x1000;
    const PAGE_NOACCESS: u32 = 0x01;
    const PAGE_GUARD: u32 = 0x100;
    const PAGE_READ_MASK: u32 = 0x02 | 0x04 | 0x08 | 0x20 | 0x40 | 0x80;
    let Some(end) = addr.checked_add(len) else {
        return false;
    };
    let mut mbi = core::mem::MaybeUninit::<MemoryBasicInformation>::zeroed();
    // SAFETY: `VirtualQuery` probes process address-space metadata without dereferencing `addr`.
    let got = unsafe {
        VirtualQuery(
            addr as *const core::ffi::c_void,
            mbi.as_mut_ptr(),
            core::mem::size_of::<MemoryBasicInformation>(),
        )
    };
    if got < core::mem::size_of::<MemoryBasicInformation>() {
        return false;
    }
    // SAFETY: `VirtualQuery` initialized `mbi` when returning `>= size_of`.
    let mbi = unsafe { mbi.assume_init() };
    let Some(region_end) = mbi.base_address.checked_add(mbi.region_size) else {
        return false;
    };
    mbi.state == MEM_COMMIT
        && (mbi.protect & (PAGE_NOACCESS | PAGE_GUARD)) == 0
        && (mbi.protect & PAGE_READ_MASK) != 0
        && addr >= mbi.base_address
        && end <= region_end
}

#[cfg(not(windows))]
fn is_readable_range(_addr: usize, _len: usize) -> bool {
    false
}

/// True when `bytes` is the exact `rcx` thunk generated by `larp_loader::tls::thunks`:
/// `mov rcx, gs:[0x58]; lea rcx, [rcx + index*8]; ret` (`index >= 1`).
fn is_tls_rcx_thunk(bytes: &[u8]) -> bool {
    let Ok(bytes) = <&[u8; TLS_RCX_THUNK_LEN]>::try_from(bytes) else {
        return false;
    };
    let disp = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
    bytes[..TLS_LOAD_LEN] == TLS_RCX_LOAD
        && bytes[TLS_LOAD_LEN..TLS_LOAD_LEN + 3] == TLS_RCX_THUNK_LEA
        && disp != 0
        && disp % 8 == 0
        && bytes[16] == 0xC3
}

/// True for the exact retail `mov rcx, gs:[0x58]` or for `larp_loader::tls::patch`'s
/// `call thunks[rcx]; nop4` pointing to a validated `rcx` TLS thunk.
fn is_tls_rcx_load_at(load_addr: usize, bytes: &[u8]) -> bool {
    let Ok(bytes) = <&[u8; TLS_LOAD_LEN]>::try_from(bytes) else {
        return false;
    };
    if *bytes == TLS_RCX_LOAD {
        return true;
    }
    if bytes[0] != 0xE8 || bytes[5..] != TLS_LOAD_RELOCATED_TAIL {
        return false;
    }
    let rel = i32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]);
    if rel == 0 {
        return false;
    }
    let Some(next_ip) = load_addr.checked_add(5) else {
        return false;
    };
    let target = next_ip.wrapping_add(rel as isize as usize);
    if !is_readable_range(target, TLS_RCX_THUNK_LEN) {
        return false;
    }
    // SAFETY: `is_readable_range` confirmed `[target .. target + TLS_RCX_THUNK_LEN]` is committed and readable.
    let thunk = unsafe { std::slice::from_raw_parts(target as *const u8, TLS_RCX_THUNK_LEN) };
    is_tls_rcx_thunk(thunk)
}

/// Verifies `check.prefix` byte for byte and the `rcx` TLS array load after it in
/// either of its two forms (see [`is_tls_rcx_load_at`]).
///
/// # Safety
/// `[base + check.rva .. + prefix.len() + 9]` must be readable mapped memory.
unsafe fn verify_tls_load_check(base: usize, check: &TlsLoadCheck) -> Result<(), String> {
    let len = check.prefix.len() + TLS_LOAD_LEN;
    let site_addr = base + check.rva;
    // SAFETY: caller guarantees readable mapped memory for this image.
    let actual = unsafe { std::slice::from_raw_parts(site_addr as *const u8, len) };
    let (prefix, load) = actual.split_at(check.prefix.len());
    if prefix != check.prefix || !is_tls_rcx_load_at(site_addr + check.prefix.len(), load) {
        return Err(format!(
            "{} at title+{:#x} byte mismatch (expected {} + mov rcx, gs:[0x58] or validated TLS thunk call, got {})",
            check.name,
            check.rva,
            hex_bytes(check.prefix),
            hex_bytes(actual),
        ));
    }
    Ok(())
}
const LIGHT_3WAY_TARGET_CHECKS: [ByteCheck; 1] = [
    ByteCheck { name: "lighting 0x63ab target", rva: 0x015B_63AB, expected: &[0x49, 0x8B, 0x4D, 0x00, 0xBA, 0x01, 0x00, 0x00, 0x00] },
];
/// `0x15b4dd8`: `mov rax, [rip + 0x7a27791]` (`0x08fd_c570`), `cmp qword ptr [rax + 0x248], 0`,
/// `setne dil`, `cmp dword ptr [rax + 0x8], 0`, `setne sil`. Check the final AND
/// and all three uses of the predicate replicated for Part A2 in `on_light_at_3f`.
const LIGHT_4WAY_TARGET_CHECKS: [ByteCheck; 5] = [
    ByteCheck {
        name: "lighting dil load",
        rva: 0x015B_4DD8,
        expected: &[
            0x48, 0x8B, 0x05, 0x91, 0x77, 0xA2, 0x07,
            0x48, 0x83, 0xB8, 0x48, 0x02, 0x00, 0x00, 0x00,
            0x40, 0x0F, 0x95, 0xC7,
            0x83, 0x78, 0x08, 0x00,
            0x40, 0x0F, 0x95, 0xC6,
        ],
    },
    ByteCheck { name: "lighting and dil, sil", rva: 0x015B_4E09, expected: &[0x40, 0x20, 0xF7] },
    ByteCheck { name: "lighting test dil 1", rva: 0x015B_57E8, expected: &[0x40, 0x84, 0xFF] },
    ByteCheck { name: "lighting test dil 2", rva: 0x015B_5875, expected: &[0x40, 0x84, 0xFF] },
    ByteCheck { name: "lighting test dil 3", rva: 0x015B_59EA, expected: &[0x40, 0x84, 0xFF] },
];

const SITE_P11_58: CallSitePatch = CallSitePatch { name: "p11_at_58", rva: 0x0125_8B62, expected: [0xE8, 0xE9, 0x0E, 0x11, 0xFF] };
const SITE_P11_6D: CallSitePatch = CallSitePatch { name: "p11_at_6d", rva: 0x0125_90BA, expected: [0xE8, 0x91, 0x09, 0x11, 0xFF] };
/// `0x1259370: call 0x200f610`, right before the Phase 11 epilog: flushes the
/// worker batch and clears the viewport and TLS state (`0x12b8`, `0x972`).
/// Adapted from VODKA v0.8.0, GPL-3.0-or-later (Phase 11 Part A cleanup).
const P11_CLEANUP: usize = 0x0125_9370;
const P11_TARGET_CHECKS: [ByteCheck; 7] = [
    // Part B's scene colour UAV request (`p11_track_scene_uav`): the UAV
    // getter, the tracker, and the title's own request in B
    // (0x1259248..0x1259295) whose arguments it copies. Adapted from VODKA
    // v0.8.0, GPL-3.0-or-later.
    ByteCheck { name: "p11 scene UAV getter", rva: 0x0542_5710, expected: &[0x48, 0x8B, 0x05, 0x41, 0x04, 0x24, 0x02, 0xC3] },
    ByteCheck { name: "p11 track request", rva: 0x04DB_CE00, expected: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53] },
    ByteCheck {
        name: "p11 scene UAV request",
        rva: 0x0125_9248,
        expected: &[
            0x49, 0x8B, 0x3F, 0xE8, 0xC0, 0xC4, 0x1C, 0x04, 0x48, 0x85, 0xC0, 0x74, 0x40, 0x4C, 0x8B, 0x40, 0x08, 0x41, 0x0F, 0xB7, 0x48, 0x12, 0xFF,
            0xC9, 0x66, 0x3B, 0x0D, 0x51, 0xA8, 0x6E, 0x09, 0x73, 0x2C, 0x0F, 0xB7, 0x48, 0x16, 0x4C, 0x8D, 0x4C, 0x24, 0x48, 0xB2, 0x01, 0x66, 0x41,
            0x89, 0x49, 0x04, 0x48, 0x89, 0xF9, 0x8B, 0x40, 0x12, 0x41, 0x89, 0x01, 0xC6, 0x87, 0xA4, 0x21, 0x01, 0x00, 0x01, 0x66, 0xC7, 0x44, 0x24,
            0x20, 0x05, 0x01, 0xE8, 0x6B, 0x3B, 0xB6, 0x03,
        ],
    },
    ByteCheck { name: "p11 body", rva: 0x0125_8AE0, expected: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57] },
    ByteCheck { name: "p11 0x6d target", rva: 0x0125_90B2, expected: &[0x49, 0x8B, 0x0F, 0xBA, 0x6D, 0x00, 0x00, 0x00] },
    ByteCheck {
        name: "p11 cleanup and epilog",
        rva: P11_CLEANUP,
        expected: &[0xE8, 0x9B, 0x62, 0xDB, 0x00, 0x48, 0x89, 0xF1, 0xBA, 0xCA, 0x33, 0x36, 0x2F],
    },
    // `EndRenderTargets` (`0x4addf0`): clears `byte [rcx + 0x1237c]` from 1 to 0, replicated in `on_p11_at_6d`.
    ByteCheck {
        name: "p11 end_rt",
        rva: 0x004A_DDF0,
        expected: &[0x80, 0xB9, 0x7C, 0x23, 0x01, 0x00, 0x01, 0x75, 0x07, 0xC6, 0x81, 0x7C, 0x23, 0x01, 0x00, 0x00, 0xC3],
    },
];

/// Subrender worker-queue scheduling mode (`LARP_SUBRENDER_LPT`):
/// - `Off`: passthrough FIFO (baseline).
/// - `TopN(n)`: hoist the `n` heaviest ready phases to the front of the
///   parallel batch while keeping remaining tasks in original FIFO order.
/// - `Dynamic`: hoist ready phases with live EMA >= 1.2 ms descending by EMA
///   duration (capped to keep >= 2 FIFO workers), keeping tiny tasks in FIFO
///   order so GPU submission stays fed.
/// - `All`: full dynamic LPT (same heavy-threshold hoist under the worker room
///   cap).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum LptMode {
    Off,
    TopN(usize),
    Dynamic,
    All,
}

fn parse_lpt_mode(val: Option<&str>) -> LptMode {
    let Some(val) = val else {
        return LptMode::Dynamic;
    };
    let s = val.trim().to_ascii_lowercase();
    match s.as_str() {
        "0" | "off" | "false" | "no" => LptMode::Off,
        "all" | "full" => LptMode::All,
        "dyn" | "dynamic" | "auto" => LptMode::Dynamic,
        "top6" => LptMode::TopN(6),
        "1" | "on" | "true" | "top4" => LptMode::TopN(4),
        _ => match s.parse::<usize>() {
            Ok(0) => LptMode::Off,
            Ok(n) => LptMode::TopN(n.min(32)),
            Err(_) => LptMode::Dynamic,
        },
    }
}

fn lpt_mode() -> LptMode {
    static MODE: OnceLock<LptMode> = OnceLock::new();
    *MODE.get_or_init(|| parse_lpt_mode(std::env::var("LARP_SUBRENDER_LPT").ok().as_deref()))
}

/// Parses `LARP_LPT_HOIST_DEP`:
/// - `"0"` / `"off"` -> never hoist `dep_sem != 0` phases
/// - `"cap5"` / `"cap6"` (default) / `"cap7"` -> hoist ready `dep_sem != 0`
///   phases up to the hoist cap (further bounded by `workers - 2` so at least
///   2 workers always drain strict FIFO)
/// - `"ready"` -> hoist all ready (`sem_val < 0`) `dep_sem != 0` phases up to
///   the worker room bound
fn parse_hoist_dep_mode(val: Option<&str>) -> (bool, usize, &'static str) {
    let s = val.unwrap_or("cap6").trim().to_ascii_lowercase();
    match s.as_str() {
        "0" | "off" | "false" | "no" => (false, 128, "off"),
        "cap5" => (true, 5, "cap5"),
        "cap7" => (true, 7, "cap7"),
        "ready" => (true, 128, "ready"),
        _ => (true, 6, "cap6"),
    }
}

/// `LARP_LPT_HOIST_DEP` as parsed once, shared by the wave reorder
/// (`lpt_lock_and_wake`) and the dynamic worker pop (`lpt_worker_lock_and_pick`).
fn hoist_dep_cfg() -> (bool, usize, &'static str) {
    static DEP_CFG: OnceLock<(bool, usize, &'static str)> = OnceLock::new();
    *DEP_CFG.get_or_init(|| parse_hoist_dep_mode(std::env::var("LARP_LPT_HOIST_DEP").ok().as_deref()))
}

/// Whether a ready phase may be moved ahead of FIFO order: a phase with a
/// dependency semaphore only when dependency hoisting is allowed.
#[inline]
fn dep_hoistable(ready: bool, has_dep_sem: bool, allow_dep: bool) -> bool {
    ready && (!has_dep_sem || allow_dep)
}

static LPT_BASE: AtomicUsize = AtomicUsize::new(0);
static LPT_PENDING_LEN: AtomicUsize = AtomicUsize::new(0);
static LPT_PENDING_EVENTS: [AtomicUsize; 16] = [const { AtomicUsize::new(0) }; 16];
/// The first events of `LPT_PENDING_EVENTS` that `lpt_wake_wave` held back
/// for `lpt_wave_wait`. Not pending any more: the sentinel loop's later
/// locks find no wave to order.
static LPT_DEFERRED_LEN: AtomicUsize = AtomicUsize::new(0);
/// `lpt_wave_wait` is placed, so a held wake is always made before a wait.
static DEFER_WAKE_READY: AtomicBool = AtomicBool::new(false);
static DEFERRED_WAVES: AtomicU64 = AtomicU64::new(0);
static DEFER_WAKE_FALLBACKS: AtomicU64 = AtomicU64::new(0);

/// Lock-free EMA duration table (microseconds) for dynamic full-wave LPT.
/// Slots `0..499` = mixed `(pid, fn_rva)` (or `pid & 0x7F` when `LARP_LPT_DYNAMIC_POP=0`);
/// `500..506` = split sub-phases.
const EMA_LIGHT_A: usize = 500;
const EMA_LIGHT_A2: usize = 501;
const EMA_LIGHT_B: usize = 502;
const EMA_LIGHT_C: usize = 503;
const EMA_P11_A: usize = 504;
const EMA_P11_B: usize = 505;
const LPT_HEAVY_US: u32 = 1_200;
/// A dynamic hoist must beat the ring head and weigh at least this much.
const DYN_HEAVY_US: u32 = 3_000;
/// EMA moves smaller than this (microseconds) do not bump `WEIGHT_REVISION`.
const WEIGHT_REVISION_MIN_SHIFT_US: u32 = 100;
const LPT_EMA_CLAMP_US: u32 = 50_000;
static LPT_EMA_US: [AtomicU32; 512] = [const { AtomicU32::new(0) }; 512];

static LPT_WAVE_POPS: AtomicU32 = AtomicU32::new(0);
// Completions update these outside queue_mutex. Keep those writes off the
// queue owner's pop/segment cache lines and off each other's line.
#[repr(align(64))]
struct CacheLine<T>(T);
static ACTIVE_DYN_HOISTED: CacheLine<AtomicU32> = CacheLine(AtomicU32::new(0));
// Diagnostic counters are serialized by queue_mutex. Stop updating all
// three after the last report, including on the worker pop path.
const LAST_DEP_REPORT: u32 = 2000;
static DEP_LOG_N: AtomicU32 = AtomicU32::new(0);
static DYN_HOIST_COUNT: AtomicU64 = AtomicU64::new(0);
static DYN_UNREADY_SKIP: AtomicU64 = AtomicU64::new(0);

static INITIAL_HOISTS: AtomicU32 = AtomicU32::new(0);
static WAVE_WORKERS: AtomicU32 = AtomicU32::new(8);
static WAVE_FIFO_RESERVE: AtomicU32 = AtomicU32::new(FIFO_RESERVE_DEFAULT);
static LPT_THREADS: AtomicU32 = AtomicU32::new(BUILT as u32);
static CREDIT_HOOKS_READY: AtomicBool = AtomicBool::new(false);
static WEIGHT_REVISION: CacheLine<AtomicU64> = CacheLine(AtomicU64::new(0));
static SEGMENT_BOUND: AtomicU64 = AtomicU64::new(0);
const EMA_WRITE_DONE: u64 = 1 << 16;

/// A switch that is on unless explicitly opted out (`0`/`off`/`false`/`no`).
fn parse_default_on(val: Option<&str>) -> bool {
    !matches!(
        val.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

/// O(1) `SEGMENT_BOUND` fast path in the worker pop (`LARP_SUBRENDER_FAST_POP`,
/// default on; `0`/`off` scans the whole segment on every pop).
fn fast_pop_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    CREDIT_HOOKS_READY.load(Ordering::Relaxed)
        && *ENABLED.get_or_init(|| {
            let on = parse_default_on(std::env::var("LARP_SUBRENDER_FAST_POP").ok().as_deref());
            tracing::info!("perf: O(1) segment-bound subrender pop (LARP_SUBRENDER_FAST_POP) on={on}");
            on
        })
}

/// Orders four-way Part A2 ahead of Part B (`LARP_SUBRENDER_A2_FIRST`,
/// default on). B (~7.5 ms) outweighs A2 (~6 ms), so weight order alone
/// pops B first and parks its worker on `LIGHT_SYNC` until A2 reaches
/// Marker 0x46; producer-first keeps every lighting worker busy.
fn a2_first_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        let on = parse_default_on(std::env::var("LARP_SUBRENDER_A2_FIRST").ok().as_deref());
        tracing::info!("perf: four-way lighting A2-before-B producer ordering (LARP_SUBRENDER_A2_FIRST) on={on}");
        on
    })
}

// Adapted from larp-more-better v0.7.0, GPL-3.0-or-later (PR #245).
// Heavy-first scheduling can leave the short A1 behind C. Start it early
// so C rarely has to park while A1 finishes the tiled sun-shadow mask.
fn a1_first_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| parse_default_on(std::env::var("LARP_SUBRENDER_A1_FIRST").ok().as_deref()))
}

fn c_after_a1_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| parse_default_on(std::env::var("LARP_LIGHTING_4WAY_C_AFTER_A1").ok().as_deref()))
}

/// The three-way producer is the exact Part A instance, until a worker takes it.
/// In four-way frames A2 owns the same signal and optionally precedes B too.
struct LightingOrder {
    producer: usize,
    a1: Option<usize>,
    before_b: bool,
    before_c: bool,
}

impl LightingOrder {
    /// The ordering still owed this frame: a consumer whose wait the producer
    /// has already released (B on `PAST_46` / `PART_A_DONE`, C on its
    /// `LARP_LIGHTING_3WAY_SYNC` condition) no longer needs it. Once released
    /// and A1 has been claimed, the remaining phases can take the O(1) fast pop again.
    fn current(split_active: bool, split_3way: bool, split_4way: bool) -> Option<Self> {
        if !split_active && !split_3way && !split_4way {
            return None;
        }
        let source = LIGHT_SRC_PHASE.load(Ordering::Acquire);
        let ready = LIGHT_MARKERS.load(Ordering::Acquire);
        let a2_first = a2_first_enabled();
        if !split_3way && !split_4way {
            let b_need = PART_A_DONE | if reflection_sync_enabled() { PAST_46 } else { 0 };
            let before_b = a2_first && (ready & b_need) != b_need;
            return (source != 0 && before_b).then_some(Self {
                producer: source,
                a1: None,
                before_b,
                before_c: false,
            });
        }
        let sync = lighting_3way_sync();
        let c = part_c_markers(sync);
        let a1_pending = split_4way && a1_first_enabled() && (ready & PART_A1_DONE == 0);
        let mut order = Self::new(split_3way, split_4way, source, a2_first, a1_pending, sync);
        if !split_4way && a2_first && reflection_sync_enabled() && source != 0 {
            order = Some(match order {
                Some(existing) => Self { before_b: true, ..existing },
                None => Self { producer: source, a1: None, before_b: true, before_c: false },
            });
        }
        order?.pending(ready & PAST_46 != 0, ready & c == c)
    }

    /// Drops the constraints whose consumer can no longer block: `b_released`
    /// once `PAST_46` is signaled, `c_released` once Part C's sync condition
    /// holds. Both flags are reset (`light_sync_reset`) before the split
    /// flags of the frame they belong to are published.
    fn pending(self, b_released: bool, c_released: bool) -> Option<Self> {
        let before_b = self.before_b && !b_released;
        let before_c = self.before_c && !c_released;
        (before_b || before_c || self.a1.is_some()).then_some(Self { before_b, before_c, ..self })
    }

    fn new(
        split_3way: bool,
        split_4way: bool,
        source: usize,
        a2_first: bool,
        a1_first: bool,
        sync: ThreeWaySync,
    ) -> Option<Self> {
        let producer = if split_4way { PART_A2_PHASE.addr() } else { source };
        let a1 = (split_4way && a1_first && source != 0).then_some(source);
        let before_b = split_4way && a2_first;
        let before_c = split_3way && sync != ThreeWaySync::None;
        (producer != 0 && (before_b || before_c)).then_some(Self { producer, a1, before_b, before_c })
    }

    fn is_consumer(&self, phase: usize) -> bool {
        (self.before_b && phase == PART_B_PHASE.addr()) || (self.before_c && phase == PART_C_PHASE.addr())
    }

    fn order_wave(&self, out: &mut [usize], ready: impl Iterator<Item = (usize, usize)>) {
        let (mut producer, mut b, mut c) = (None, None, None);
        for (task, phase) in ready {
            if phase == self.producer {
                producer = Some(task);
            } else if self.before_b && phase == PART_B_PHASE.addr() {
                b = Some(task);
            } else if self.before_c && phase == PART_C_PHASE.addr() {
                c = Some(task);
            }
        }
        if let Some(producer) = producer {
            for consumer in [b, c].into_iter().flatten() {
                order_lighting_producer(out, producer, consumer);
            }
        }
    }

    // Called only with a hoist credit. A consumer's weight can justify a
    // hoist, but its ready producer gets that slot, even if it weighs less.
    // Nor is C started ahead of an A1 still queued, at the head or at `a1_j`.
    fn worker_pick(
        &self,
        ready_head: Option<usize>,
        best_phase: usize,
        pick: usize,
        producer_j: Option<usize>,
        a1_j: Option<usize>,
    ) -> usize {
        let pick = self.producer_pick(ready_head, best_phase, pick, producer_j);
        let c = PART_C_PHASE.addr();
        let picks_c = if pick == 0 { ready_head == Some(c) } else { best_phase == c && Some(pick) != producer_j };
        let a1_at = if self.a1.is_some() && ready_head == self.a1 { Some(0) } else { a1_j };
        match a1_at {
            Some(j) if picks_c => j,
            _ => pick,
        }
    }

    fn producer_pick(&self, ready_head: Option<usize>, best_phase: usize, pick: usize, producer_j: Option<usize>) -> usize {
        if let Some(j) = producer_j
            && ready_head.is_some_and(|phase| self.is_consumer(phase))
        {
            return j;
        }
        if pick != 0 && self.is_consumer(best_phase) {
            if ready_head == Some(self.producer) {
                return 0;
            }
            return producer_j.unwrap_or(pick);
        }
        pick
    }
}

fn order_lighting_producer(tasks: &mut [usize], producer: usize, consumer: usize) {
    let producer_at = tasks.iter().position(|&task| task == producer);
    let consumer_at = tasks.iter().position(|&task| task == consumer);
    if let (Some(producer_at), Some(consumer_at)) = (producer_at, consumer_at)
        && consumer_at < producer_at
    {
        tasks.swap(consumer_at, producer_at);
    }
}

/// Strict-FIFO workers kept out of hoisting outside the cases below.
const FIFO_RESERVE_DEFAULT: u32 = 2;

/// Strict-FIFO workers a wave keeps (`LARP_SUBRENDER_FIFO_RESERVE`): `auto`
/// (default) keeps one when the wave has 5 workers (async compute
/// `LARP_SUBRENDER_WORKERS=auto`) or while a lighting split set is in flight
/// on 4..=6 workers, so all four lighting parts (A1, A2, B, C) can launch at
/// once instead of Part C waiting behind FIFO. `2`/`legacy` always keeps two.
///
/// One FIFO worker stays cycle-safe: hoisted phases are ready (an unready
/// phase weighs 0 and is never hoisted, P11 B only once `P11_READY`), and the
/// only hoisted phases that can still block, lighting B and C, have their
/// producer ordered ahead of them (`LightingOrder`), so every hoisted phase
/// finishes and the FIFO worker drains the title's own dependency order.
fn fifo_reserve(workers: u32, lighting_in_flight: bool, legacy: bool) -> u32 {
    if !legacy && (workers == 5 || (lighting_in_flight && (4..=6).contains(&workers))) {
        1
    } else {
        FIFO_RESERVE_DEFAULT
    }
}

fn fifo_reserve_legacy() -> bool {
    static LEGACY: OnceLock<bool> = OnceLock::new();
    *LEGACY.get_or_init(|| {
        let legacy = parse_fifo_reserve_legacy(std::env::var("LARP_SUBRENDER_FIFO_RESERVE").ok().as_deref());
        tracing::info!("perf: subrender FIFO reserve (LARP_SUBRENDER_FIFO_RESERVE) legacy_two={legacy}");
        legacy
    })
}

fn parse_fifo_reserve_legacy(val: Option<&str>) -> bool {
    matches!(
        val.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("2" | "legacy" | "0" | "off" | "false" | "no")
    )
}

fn hoist_room(workers: u32, reserve: u32, active: u32) -> usize {
    workers.saturating_sub(reserve.max(1)).saturating_sub(active) as usize
}

fn wave_workers(pending: usize, threads: u32) -> u32 {
    pending.min(threads as usize).min(8) as u32
}

#[allow(clippy::too_many_arguments)]
fn begin_wave_credits(
    active: &AtomicU32,
    initial: &AtomicU32,
    wave_workers_slot: &AtomicU32,
    wave_reserve_slot: &AtomicU32,
    previous_pops: u32,
    workers: u32,
    reserve: u32,
    credit_tracking: bool,
) -> (usize, usize) {
    wave_workers_slot.store(workers, Ordering::Relaxed);
    wave_reserve_slot.store(reserve, Ordering::Relaxed);
    if !credit_tracking {
        initial.store(0, Ordering::Relaxed);
        active.store(0, Ordering::Release);
        return (0, 0);
    }
    let carried = initial.load(Ordering::Relaxed).saturating_sub(previous_pops);
    initial.store(carried, Ordering::Relaxed);
    (hoist_room(workers, reserve, active.load(Ordering::Acquire)), carried as usize)
}

fn initial_hoist_limit(mode: LptMode, cap_hoist: usize, room: usize) -> usize {
    match mode {
        LptMode::Off => 0,
        LptMode::TopN(n) => n.min(room),
        LptMode::Dynamic | LptMode::All => cap_hoist.min(room),
    }
}

fn grant_initial_credits(active: &AtomicU32, initial: &AtomicU32, hoisted: u32, credit_tracking: bool) {
    if credit_tracking && hoisted > 0 {
        // Only the queue owner changes the initial count, under queue_mutex.
        initial.store(initial.load(Ordering::Relaxed) + hoisted, Ordering::Relaxed);
        active.fetch_add(hoisted, Ordering::AcqRel);
    }
}

fn release_credit(active: &AtomicU32) {
    let mut current = active.load(Ordering::Acquire);
    while current > 0 {
        match active.compare_exchange_weak(current, current - 1, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => break,
            Err(next) => current = next,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PopCredit {
    InheritInitial,
    Fifo,
    MayHoist,
}

fn pop_credit(pop_idx: u32, initial: u32, workers: u32, reserve: u32, active: u32, count: usize) -> PopCredit {
    if pop_idx < initial {
        PopCredit::InheritInitial
    } else if count <= 1 || count > 120 || pop_idx < workers || hoist_room(workers, reserve, active) == 0 {
        PopCredit::Fifo
    } else {
        PopCredit::MayHoist
    }
}

/// Track the best runnable tail task separately from everything left behind.
/// A blocked task can become ready without changing the EMA revision.
#[derive(Default)]
struct TailPick {
    index: usize,
    phase: usize,
    weight: u32,
    rest: u32,
}

impl TailPick {
    #[inline]
    fn consider(&mut self, index: usize, phase: usize, hoistable: bool, weight: u32) {
        let retained = if hoistable && weight > self.weight {
            self.index = index;
            self.phase = phase;
            std::mem::replace(&mut self.weight, weight)
        } else {
            weight
        };
        self.rest = self.rest.max(retained);
    }

    #[inline]
    fn remaining_bound(&self, picked: usize, head_weight: u32) -> u32 {
        // A rotation leaves the old head in the ring. A lighting override
        // may also leave the winner there, so keep both in that case.
        if picked == 0 {
            self.rest.max(self.weight)
        } else if picked == self.index {
            self.rest.max(head_weight)
        } else {
            self.rest.max(self.weight).max(head_weight)
        }
    }
}

fn segment_prefix_bound(cached: u64, wave: u64, head: usize) -> Option<u32> {
    if cached == 0 || cached >> 30 != wave {
        return None;
    }
    let start = (cached >> 23) as usize & 127;
    let end = (cached >> 16) as usize & 127;
    let distance = |slot: usize| slot.wrapping_sub(start) & 127;
    (distance(head) < distance(end)).then_some((cached & 0xffff) as u32)
}

/// Read each slot once under the queue lock. Check for the segment boundary
/// before skipping credits so a pinned prefix can never cross a sentinel.
#[inline]
fn unpinned_wave(count: usize, carried: usize, read: impl FnMut(usize) -> usize) -> impl Iterator<Item = usize> {
    (0..count).map(read).take_while(|&ptr| ptr != 0).skip(carried)
}

/// Orders a wave slice of `(task_ptr, weight_us, fifo_index)` into `out`
/// according to `mode` and hoist `limit`, returning the number of hoisted tasks
/// placed ahead of the FIFO remainder.
///
/// Unready/dependent phases must be passed with `weight_us == 0` so they are
/// never hoisted ahead of their producers. Equal weights always break ties by
/// original FIFO index.
fn lpt_schedule_wave(tasks: &[(usize, u32, u8)], mode: LptMode, limit: usize, out: &mut [usize]) -> usize {
    let count = tasks.len();
    debug_assert!(count <= 128 && out.len() >= count);
    let threshold = match mode {
        LptMode::Off => u32::MAX,
        LptMode::TopN(_) => 1,
        LptMode::Dynamic | LptMode::All => LPT_HEAVY_US,
    };
    // Under the title's queue mutex. Keep just the winning indices (normally
    // four), not a sorted copy of every ready phase. Insert after ties.
    let limit = if mode == LptMode::Off { 0 } else { limit.min(count) };
    let mut winners = [0u8; 128];
    let mut n = 0;
    if limit != 0 {
        for (j, &(_, weight, _)) in tasks.iter().enumerate() {
            if weight < threshold || (n == limit && weight <= tasks[winners[n - 1] as usize].1) {
                continue;
            }
            n = (n + 1).min(limit);
            let mut at = n - 1;
            while at > 0 && tasks[winners[at - 1] as usize].1 < weight {
                winners[at] = winners[at - 1];
                at -= 1;
            }
            winners[at] = j as u8;
        }
    }
    // Already ordered waves (including all-light waves) only need a copy.
    // Their winning prefix still consumes the same hoist credits.
    if winners[..n].iter().enumerate().all(|(j, &winner)| j == winner as usize) {
        for (dst, task) in out.iter_mut().zip(tasks) {
            *dst = task.0;
        }
        return n;
    }
    let mut chosen = 0u128;
    for (dst, &j) in out.iter_mut().zip(&winners[..n]) {
        *dst = tasks[j as usize].0;
        chosen |= 1u128 << j;
    }
    let mut rest = n;
    for (j, task) in tasks.iter().enumerate() {
        if chosen & (1u128 << j) == 0 {
            out[rest] = task.0;
            rest += 1;
        }
    }
    n
}

/// Orders one wave into `out` and returns how many of its
/// first entries are hoists: the heaviest ready tasks within `limit`
/// ([`lpt_schedule_wave`]), then the lighting producers before their
/// consumers. `phases` has each task's phase.
///
/// Part C waits for Part A1's exit, so a ready A1 is the wave's first pop.
/// It gets there as the first of the hoists, inside `limit`: the other
/// winners share what is left, and no task leaves FIFO order without a
/// credit. With no hoist to give, A1 keeps its place, which injection put
/// ahead of C's.
///
/// A producer that takes its hoisted consumer's place leaves the consumer
/// in its own, ahead of tasks queued before the consumer. So the entries
/// behind the hoists are put back in FIFO order, which has every producer
/// before its consumers: the workers without a credit get strict FIFO.
fn lpt_order_wave(
    tasks: &mut [(usize, u32, u8)],
    phases: &[usize],
    order: Option<&LightingOrder>,
    mode: LptMode,
    limit: usize,
    out: &mut [usize],
) -> usize {
    if let Some(a1) = order.and_then(|order| order.a1)
        && let Some(j) = phases.iter().position(|&phase| phase == a1)
        && tasks[j].1 != 0
    {
        // Above every measured weight (the EMA is clamped to 50 ms).
        tasks[j].1 = u32::MAX;
    }
    let hoisted = lpt_schedule_wave(tasks, mode, limit, out);
    if let Some(order) = order {
        let ready = tasks.iter().zip(phases).filter(|(task, _)| task.1 != 0).map(|(&(task, _, _), &phase)| (task, phase));
        order.order_wave(out, ready);
        let (hoists, rest) = out.split_at_mut(hoisted);
        let unhoisted = tasks.iter().map(|task| task.0).filter(|task| !hoists.contains(task));
        // A wave's tasks are distinct records, so the two run out together.
        for (slot, task) in rest.iter_mut().zip(unhoisted) {
            *slot = task;
        }
    }
    hoisted
}

thread_local! {
    static TLS_DYN_HOISTED: Cell<bool> = const { Cell::new(false) };
    static TLS_B_BLOCKED_US: Cell<u64> = const { Cell::new(0) };
    static TLS_C_BLOCKED_US: Cell<u64> = const { Cell::new(0) };
}

fn lpt_dynamic_pop_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = !matches!(
            std::env::var("LARP_LPT_DYNAMIC_POP").ok().as_deref().map(str::trim),
            Some("0" | "false" | "off" | "no")
        );
        tracing::info!("perf: dynamic ready-aware subrender pop + collision-free EMA (LARP_LPT_DYNAMIC_POP) on={on}");
        on
    })
}

/// Track a sudden heavy phase on its next occurrence. Only accelerate
/// upward steps of at least 2x and 1.2 ms. Keep the 7/8 filter for
/// ordinary jitter, decay and clipped samples. A long deschedule or a
/// pipeline wait is wall time, not evidence of twice the recording work.
/// Cold start (`old == 0`) seeds directly with the clamped sample.
#[inline]
fn ema_blend(old: u32, dt_us: u32) -> u32 {
    let clamped = dt_us.min(LPT_EMA_CLAMP_US);
    if old == 0 {
        clamped
    } else if dt_us <= LPT_EMA_CLAMP_US && clamped >= DYN_HEAVY_US && clamped.saturating_sub(old) >= old.max(LPT_HEAVY_US) {
        old.midpoint(clamped)
    } else {
        ((old as u64 * 7 + clamped as u64) >> 3) as u32
    }
}

/// Whether an EMA move from `old` to `next` must invalidate cached segment
/// bounds (`WEIGHT_REVISION`): a shift of at least
/// [`WEIGHT_REVISION_MIN_SHIFT_US`], or any move across a hoist threshold
/// (`LPT_HEAVY_US`, `DYN_HEAVY_US`) so heavy/light classification is never stale.
#[inline]
fn weight_shift_matters(old: u32, next: u32) -> bool {
    let crosses = |at: u32| (old < at) != (next < at);
    next.abs_diff(old) >= WEIGHT_REVISION_MIN_SHIFT_US || crosses(LPT_HEAVY_US) || crosses(DYN_HEAVY_US)
}

/// Folds a phase's duration into its EMA slot. Only meaningful moves
/// ([`weight_shift_matters`]) pay the two `WEIGHT_REVISION` RMWs (a global
/// cacheline every worker reads under `queue_mutex`); smaller ones store the
/// new weight quietly. A cached `SEGMENT_BOUND` can then lag a weight by
/// under 100 us for the rest of its wave (it is cleared every wave), which
/// never changes a heavy/light decision; an unchanged weight writes nothing.
#[inline]
fn lpt_ema_update(slot: usize, dt_us: u32) {
    let cell = &LPT_EMA_US[slot & 0x1FF];
    let old = cell.load(Ordering::Relaxed);
    let next = ema_blend(old, dt_us);
    if next == old {
        return;
    }
    let bump = fast_pop_enabled() && weight_shift_matters(old, next);
    if bump {
        WEIGHT_REVISION.0.fetch_add(1, Ordering::AcqRel);
    }
    cell.store(next, Ordering::Relaxed);
    if bump {
        WEIGHT_REVISION.0.fetch_add(EMA_WRITE_DONE - 1, Ordering::Release);
    }
}

#[inline]
fn lpt_ema_slot(kind: PhaseSeedKind, fn_rva: usize, pid: u32) -> usize {
    match kind {
        PhaseSeedKind::LightA => EMA_LIGHT_A,
        PhaseSeedKind::LightA2 => EMA_LIGHT_A2,
        PhaseSeedKind::LightB => EMA_LIGHT_B,
        PhaseSeedKind::LightC => EMA_LIGHT_C,
        PhaseSeedKind::P11A => EMA_P11_A,
        PhaseSeedKind::P11B => EMA_P11_B,
        PhaseSeedKind::Normal if lpt_dynamic_pop_enabled() => {
            let h = ((pid as usize).wrapping_mul(0x9E37_79B9) ^ (fn_rva >> 4).wrapping_mul(0x85EB_CA6B)) >> 4;
            h % 499
        }
        PhaseSeedKind::Normal => (pid as usize) & 0x7F,
    }
}

/// Empirical open-world CPU weights (units of ~0.1 ms, used as frame-0 seed
/// before live EMA populates) for ready parallel phases.
#[inline]
fn lpt_phase_weight(pid: u32, fn_rva: usize) -> u16 {
    match fn_rva {
        0x015b_4aa0 => 230, // pid=1  lighting
        0x0125_8ad0 => 100, // pid=11 scene/water/SSR (~9.96 ms unsplit)
        0x00f0_8d20 => 95,  // pid=76 (~9.48 ms)
        0x0111_c540 => match pid {
            25 => 92, // pid=25 (~9.17 ms)
            24 => 62, // pid=24 (~6.19 ms)
            _ => 37,  // pid=23 (~3.66 ms)
        },
        0x0093_cd10 => 79,  // pid=78 (~7.90 ms)
        0x00dc_0120 => 59,  // pid=69 (~5.93 ms)
        0x00fd_2d80 => 57,  // pid=67 (~5.73 ms)
        0x0047_df60 => if pid == 84 { 55 } else { 25 },
        0x004a_db60 => 41,  // pid=15 postfx (~4.13 ms)
        0x0135_3d40 => 36,  // pid=65 (~3.62 ms)
        0x00d3_ac60 => 34,  // pid=36 (~3.43 ms)
        0x00c0_2530 => 30,  // pid=58
        0x0130_4dd0 => 28,  // pid=14
        0x011c_e190 => 25,  // pid=74
        0x0107_cbb0 => 24,  // pid=18
        0x0115_44b0 => 22,  // pid=13
        0x0122_d9c0 => 20,  // pid=42
        0x00d0_1b10 => 19,  // pid=81
        0x0065_7280 => 14,  // pid=21 paraboloid shadows
        _ => 0,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PhaseSeedKind {
    /// The exact `phase=1` instance split this frame (Part A / A1).
    LightA,
    LightA2,
    LightB,
    LightC,
    /// The exact `phase=11` instance split this frame (P11 Part A).
    P11A,
    P11B,
    Normal,
}

/// Resolves a phase's scheduling weight in microseconds: prefers live EMA when
/// non-zero, otherwise falls back to cold-start empirical seed weights.
#[inline]
fn lpt_resolve_weight(
    ema: u32,
    kind: PhaseSeedKind,
    split_3way: bool,
    split_4way: bool,
    p11_split: bool,
    pid: u32,
    fn_rva: usize,
) -> u32 {
    if ema > 0 {
        return ema;
    }
    match kind {
        PhaseSeedKind::LightA if split_4way => 5_000,
        PhaseSeedKind::LightA if split_3way => 11_000,
        PhaseSeedKind::LightA2 => 6_000,
        PhaseSeedKind::LightB => if split_3way { 7_500 } else { 22_500 },
        PhaseSeedKind::LightC => 5_500,
        PhaseSeedKind::P11A if p11_split => 4_800,
        PhaseSeedKind::P11B => 5_200,
        // A duplicate instance of a split phase's function is weighed unsplit.
        PhaseSeedKind::LightA | PhaseSeedKind::P11A | PhaseSeedKind::Normal => {
            u32::from(lpt_phase_weight(pid, fn_rva)) * 100
        }
    }
}

fn lighting_inherit_priority_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| parse_default_on(std::env::var("LARP_LIGHTING_INHERIT_PRIORITY").ok().as_deref()))
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn lighting_producer_weight(
    kind: PhaseSeedKind,
    own: u32,
    a2: u32,
    b: u32,
    c: u32,
    split_active: bool,
    split_3way: bool,
    split_4way: bool,
    markers: u8,
    sync: ThreeWaySync,
    reflection_sync: bool,
) -> u32 {
    if !split_active && !split_3way && !split_4way {
        return own;
    }
    let c_need = part_c_markers(sync);
    let c_waiting = split_3way && c_need != 0 && (markers & c_need) != c_need;
    if split_4way {
        let b_waiting = markers & PAST_46 == 0;
        let a2_eff = a2
            .max(if b_waiting { b } else { 0 })
            .max(if c_waiting { c } else { 0 });
        match kind {
            PhaseSeedKind::LightA2 => own
                .max(if b_waiting { b } else { 0 })
                .max(if c_waiting { c } else { 0 }),
            PhaseSeedKind::LightA if markers & PART_A1_DONE == 0 => own.max(a2_eff).max(b).max(c),
            _ => own,
        }
    } else if split_3way {
        if kind != PhaseSeedKind::LightA {
            return own;
        }
        let b_waiting = reflection_sync && (markers & PAST_46 == 0);
        own.max(if b_waiting { b } else { 0 })
            .max(if c_waiting { c } else { 0 })
    } else if kind == PhaseSeedKind::LightA {
        let b_need = PART_A_DONE | if reflection_sync { PAST_46 } else { 0 };
        if (markers & b_need) != b_need { own.max(b) } else { own }
    } else {
        own
    }
}

/// A split P11 A releases B on entry, after passing the title semaphore.
/// Once A becomes runnable, account for the longer of the two parallel
/// parts until B is released. Never hoist a blocked A or add their times.
#[inline]
fn p11_producer_weight(a: u32, b: u32, released: bool) -> u32 {
    if released { a } else { a.max(b) }
}

#[inline]
fn recording_weight(kind: PhaseSeedKind, use_ema: bool, pid: u32, fn_rva: usize) -> u32 {
    let split_active = SPLIT_ACTIVE_THIS_FRAME.load(Ordering::Acquire);
    let split_3way = SPLIT_3WAY_ACTIVE_THIS_FRAME.load(Ordering::Acquire);
    let split_4way = SPLIT_4WAY_ACTIVE_THIS_FRAME.load(Ordering::Acquire);
    let p11_split = P11_SPLIT_ACTIVE_THIS_FRAME.load(Ordering::Acquire);
    let resolve = |k: PhaseSeedKind, slot: usize| {
        let ema = if use_ema { LPT_EMA_US[slot].load(Ordering::Relaxed) } else { 0 };
        lpt_resolve_weight(ema, k, split_3way, split_4way, p11_split, pid, fn_rva)
    };
    let weight = resolve(kind, lpt_ema_slot(kind, fn_rva, pid));
    if matches!(kind, PhaseSeedKind::LightA | PhaseSeedKind::LightA2) && lighting_inherit_priority_enabled() {
        let a2 = if split_4way { resolve(PhaseSeedKind::LightA2, EMA_LIGHT_A2) } else { 0 };
        let b = resolve(PhaseSeedKind::LightB, EMA_LIGHT_B);
        let c = if split_3way { resolve(PhaseSeedKind::LightC, EMA_LIGHT_C) } else { 0 };
        return lighting_producer_weight(
            kind,
            weight,
            a2,
            b,
            c,
            split_active,
            split_3way,
            split_4way,
            LIGHT_MARKERS.load(Ordering::Acquire),
            lighting_3way_sync(),
            reflection_sync_enabled(),
        );
    }
    if kind != PhaseSeedKind::P11A {
        return weight;
    }
    let b = resolve(PhaseSeedKind::P11B, EMA_P11_B);
    p11_producer_weight(weight, b, P11_READY_FAST.load(Ordering::Acquire))
}

#[inline]
fn phase_seed_kind(phase: usize) -> PhaseSeedKind {
    if phase == PART_A2_PHASE.addr() {
        PhaseSeedKind::LightA2
    } else if phase == PART_B_PHASE.addr() {
        PhaseSeedKind::LightB
    } else if phase == PART_C_PHASE.addr() {
        PhaseSeedKind::LightC
    } else if phase == P11_B_PHASE.addr() {
        PhaseSeedKind::P11B
    } else if is_split_source(&LIGHT_SRC_PHASE, phase) {
        PhaseSeedKind::LightA
    } else if is_split_source(&P11_SRC_PHASE, phase) {
        PhaseSeedKind::P11A
    } else {
        PhaseSeedKind::Normal
    }
}

/// Retires the first `len` buffered wakes and makes each of them, once.
fn take_wakes(len: &AtomicUsize, events: &[AtomicUsize], mut wake: impl FnMut(usize)) -> usize {
    // Only Render consumes this prefix. Resetting the length already
    // retired it, and the next push overwrites the slot.
    let n = len.swap(0, Ordering::AcqRel).min(events.len());
    for slot in &events[..n] {
        let ev = slot.load(Ordering::Relaxed);
        if ev != 0 {
            wake(ev);
        }
    }
    n
}

/// Holds a wave's buffered wakes back: they are no longer pending, and
/// stay buffered until `deferred` is taken.
fn defer_wakes(pending: &AtomicUsize, deferred: &AtomicUsize) -> usize {
    let n = pending.swap(0, Ordering::AcqRel);
    deferred.store(n, Ordering::Release);
    n
}

/// Whether a wave's wakes can be held until its sentinels are queued: one
/// buffered wake for each worker the title woke, a consistent ring, and
/// room in it for a sentinel for every one of them (the workers sleep until
/// then, so nothing is popped meanwhile and the loop never finds it full).
fn may_defer_wake(pending: usize, workers: usize, count: usize, read_idx: usize, write_idx: usize) -> bool {
    pending != 0
        && pending <= LPT_PENDING_EVENTS.len()
        && pending == workers
        && read_idx < QUEUE_RING_LEN
        && write_idx < QUEUE_RING_LEN
        && count <= QUEUE_RING_LEN - workers
        && (read_idx + count) % QUEUE_RING_LEN == write_idx
}

fn lpt_flush_wakes(len: &AtomicUsize) -> usize {
    let base = LPT_BASE.load(Ordering::Acquire);
    take_wakes(len, &LPT_PENDING_EVENTS, |event| {
        if base != 0 {
            // SAFETY: `base + 0x5930` is the title's `SetEvent` wrapper; only
            // written and flushed on the Render thread inside `run_phases`.
            let set_event: extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(base + 0x5930) };
            set_event(event);
        }
    })
}

#[inline]
fn lpt_flush_pending_wakes() {
    if LPT_PENDING_LEN.load(Ordering::Relaxed) != 0 {
        lpt_flush_wakes(&LPT_PENDING_LEN);
    }
}

/// Makes the wakes `lpt_wake_wave` held back, if any.
#[inline]
fn lpt_flush_deferred_wakes() {
    if LPT_DEFERRED_LEN.load(Ordering::Relaxed) == 0 || lpt_flush_wakes(&LPT_DEFERRED_LEN) == 0 {
        return;
    }
    let n = DEFERRED_WAVES.fetch_add(1, Ordering::Relaxed) + 1;
    if n == 1 || (n >= 4096 && n.is_power_of_two()) {
        tracing::info!(
            "subrender wake: workers woken after the wave's sentinels (waves={n} fallbacks={})",
            DEFER_WAKE_FALLBACKS.load(Ordering::Relaxed),
        );
    }
}

/// Under the queue mutex, move a complete wave to the completion wait.
/// If its sentinels may not fit, retain the first-sentinel unlock path
/// so workers can start draining the queue immediately.
fn lpt_wake_wave(base: usize, pending: usize) {
    if DEFER_WAKE_READY.load(Ordering::Relaxed) {
        // SAFETY: the title's queue words, read under its queue mutex; the
        // workers' count is the render thread's own.
        let (workers, count, read_idx, write_idx) = unsafe {
            (
                ((base + WAVE_WORKERS_RVA) as *const u32).read_volatile() as usize,
                ((base + 0x9C3_BE50) as *const u32).read_volatile() as usize,
                ((base + 0x9C3_BE4C) as *const u32).read_volatile() as usize,
                ((base + 0x9C3_BE48) as *const u32).read_volatile() as usize,
            )
        };
        if may_defer_wake(pending, workers, count, read_idx, write_idx) {
            defer_wakes(&LPT_PENDING_LEN, &LPT_DEFERRED_LEN);
            return;
        }
        let n = DEFER_WAKE_FALLBACKS.fetch_add(1, Ordering::Relaxed) + 1;
        if n == 1 || (n >= 64 && n.is_power_of_two()) {
            tracing::warn!(
                "subrender wake: not deferred, using the first sentinel (pending={pending} workers={workers} count={count} read={read_idx} write={write_idx} fallbacks={n})"
            );
        }
    }
    WakeAfterUnlock::current().at_lock(lpt_flush_pending_wakes);
}

/// Replaces `0x43c3d58: call 0x1784d0`, the render thread's wait for the
/// done event of a wave's task: the first thing it waits for after the
/// sentinel loop, whose every path ends here with the queue mutex left.
/// Makes the wakes `lpt_wake_wave` held back, then waits as the title does.
extern "system" fn lpt_wave_wait(event: usize) -> usize {
    lpt_flush_deferred_wakes();
    let base = LPT_BASE.load(Ordering::Relaxed);
    // SAFETY: `base + 0x1784d0` is the byte-verified wait the call named.
    let wait: extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(base + WAVE_WAIT_RVA) };
    wait(event)
}

/// Replaces `0x43c407a: call 0x5930` (`SetEvent(worker[i].start_event)` on the
/// first parallel task of a batch). Defers worker wakeups until all parallel
/// tasks of the batch have been pushed into the ring queue.
extern "system" fn lpt_defer_wake(event: usize) -> usize {
    let base = LPT_BASE.load(Ordering::Relaxed);
    if lpt_mode() == LptMode::Off || base == 0 {
        // SAFETY: `base + 0x5930` is the title's `SetEvent` wrapper.
        let set_event: extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(base + 0x5930) };
        return set_event(event);
    }
    // Never overwrite a previous wave before it has been woken.
    lpt_flush_deferred_wakes();
    let idx = LPT_PENDING_LEN.load(Ordering::Relaxed);
    if idx < 16 {
        LPT_PENDING_EVENTS[idx].store(event, Ordering::Relaxed);
        LPT_PENDING_LEN.store(idx + 1, Ordering::Release);
        1
    } else {
        // SAFETY: `base + 0x5930` is the title's `SetEvent` wrapper.
        let set_event: extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(base + 0x5930) };
        set_event(event)
    }
}

/// Replaces `0x43c3b41: call 0x4e9b640` (`lock(queue_mutex)` at the start of
/// the NULL-sentinel flush loop). While holding the queue mutex (before any
/// worker has popped a task), reorders the queued parallel batch in-place
/// (without changing the GPU submission array order) and wakes the deferred
/// worker `start_event`s or leaves them for `lpt_wave_wait`.
extern "system" fn lpt_lock_and_wake(mutex: usize) -> usize {
    let base = LPT_BASE.load(Ordering::Relaxed);
    // SAFETY: `base + 0x4e9b640` is the queue mutex lock function.
    let lock_fn: extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(base + QUEUE_LOCK_RVA) };
    let res = lock_fn(mutex);

    let pending = LPT_PENDING_LEN.load(Ordering::Acquire);
    if pending == 0 || base == 0 {
        return res;
    }
    // This counter is touched only under the same title queue mutex.
    let previous_pops = LPT_WAVE_POPS.load(Ordering::Relaxed);
    LPT_WAVE_POPS.store(0, Ordering::Relaxed);
    let credit_tracking = CREDIT_HOOKS_READY.load(Ordering::Relaxed);
    let fast = fast_pop_enabled() && lpt_dynamic_pop_enabled();
    let workers = wave_workers(pending, LPT_THREADS.load(Ordering::Relaxed));
    let reserve = fifo_reserve(workers, LIGHT_IN_FLIGHT.load(Ordering::Acquire) != 0, fifo_reserve_legacy());
    let (room, carried) = begin_wave_credits(
        &ACTIVE_DYN_HOISTED.0,
        &INITIAL_HOISTS,
        &WAVE_WORKERS,
        &WAVE_FIFO_RESERVE,
        previous_pops,
        workers,
        reserve,
        credit_tracking,
    );
    if fast {
        SEGMENT_BOUND.store(0, Ordering::Relaxed);
    }

    let split_active = SPLIT_ACTIVE_THIS_FRAME.load(Ordering::Acquire);
    let split_3way = SPLIT_3WAY_ACTIVE_THIS_FRAME.load(Ordering::Acquire);
    let split_4way = SPLIT_4WAY_ACTIVE_THIS_FRAME.load(Ordering::Acquire);
    let order = LightingOrder::current(split_active, split_3way, split_4way);
    let mode = lpt_mode();
    if mode != LptMode::Off && room > 0 {
        // SAFETY: we exclusively hold `queue_mutex` and workers have not yet been woken.
        unsafe {
            let ring = (base + 0x9C3_BA30) as *mut usize;
            let write_idx = ((base + 0x9C3_BE48) as *const u32).read_volatile() as usize;
            let read_idx = ((base + 0x9C3_BE4C) as *const u32).read_volatile() as usize;
            let count = ((base + 0x9C3_BE50) as *const u32).read_volatile() as usize;

            if count > 1 && count <= 120 && (read_idx + count) % 128 == write_idx % 128 {
                let wave = unpinned_wave(count, carried, |j| ring.add((read_idx + 1 + j) & 127).read());
                // Only initialize the live prefix, usually a handful of entries.
                let mut scratch = [std::mem::MaybeUninit::uninit(); 128];
                let mut count = 0;
                let use_ema = matches!(mode, LptMode::Dynamic | LptMode::All);
                let (allow_dep, cap_hoist, dep_mode_name) = hoist_dep_cfg();
                let limit = initial_hoist_limit(mode, cap_hoist, room);
                let p11_split = P11_SPLIT_ACTIVE_THIS_FRAME.load(Ordering::Acquire);
                let mut dep_total = 0u32;
                let mut dep_neg = 0u32;
                let mut dep_zero = 0u32;
                let mut dep_pos = 0u32;
                let mut phases = [0usize; 128];
                for ptr in wave {
                    let weight: u32 = {
                        let phase = (ptr as *const usize).read();
                        phases[count] = phase;
                        if phase != 0 {
                            let dep_sem = (phase as *const usize).read();
                            let is_ready = if dep_sem == 0 {
                                true
                            } else {
                                dep_total += 1;
                                let sem_val = (*(dep_sem as *const AtomicI32)).load(Ordering::Acquire);
                                if sem_val < 0 {
                                    dep_neg += 1;
                                    allow_dep
                                } else if sem_val == 0 {
                                    dep_zero += 1;
                                    false
                                } else {
                                    dep_pos += 1;
                                    false
                                }
                            };
                            if is_ready {
                                let fn_ptr = ((phase + 0x08) as *const usize).read();
                                let pid = ((phase + 0x1C) as *const u32).read();
                                if phase == P11_B_PHASE.addr() && !P11_READY_FAST.load(Ordering::Acquire) {
                                    0
                                } else {
                                    let fn_rva = fn_ptr.wrapping_sub(base);
                                    let kind = phase_seed_kind(phase);
                                    recording_weight(kind, use_ema, pid, fn_rva)
                                }
                            } else {
                                0
                            }
                        } else {
                            0
                        }
                    };
                    scratch[count].write((ptr, weight, count as u8));
                    count += 1;
                }
                // SAFETY: count advances only after writing each consecutive slot.
                let tasks = scratch[..count].assume_init_mut();
                let reports = DEP_LOG_N.load(Ordering::Relaxed);
                if dep_total > 0 && reports < LAST_DEP_REPORT {
                    let n = reports + 1;
                    DEP_LOG_N.store(n, Ordering::Relaxed);
                    if matches!(n, 1 | 5 | 200 | LAST_DEP_REPORT) {
                        tracing::info!(
                            "subrender LPT dep_sem stats (wave {n}): count={count} dep_total={dep_total} neg={dep_neg} zero={dep_zero} pos={dep_pos} ready={dep_neg} p11_split={p11_split} mode={dep_mode_name} dyn_hoists={} unready_skips={}",
                            DYN_HOIST_COUNT.load(Ordering::Relaxed),
                            DYN_UNREADY_SKIP.load(Ordering::Relaxed),
                        );
                    }
                }

                let mut out: [usize; 128] = [0; 128];
                let initial = lpt_order_wave(tasks, &phases[..count], order.as_ref(), mode, limit, &mut out[..count]);
                grant_initial_credits(&ACTIVE_DYN_HOISTED.0, &INITIAL_HOISTS, initial as u32, credit_tracking);

                for j in 0..count {
                    if out[j] != tasks[j].0 {
                        ring.add((read_idx + 1 + carried + j) & 127).write(out[j]);
                    }
                }
            }
        }
    }

    lpt_wake_wave(base, pending);
    res
}

/// The unlock sites of the flush loop are hooked (`LARP_SUBRENDER_UNLOCK_WAKE`).
static UNLOCK_WAKE_READY: AtomicBool = AtomicBool::new(false);

/// `LARP_SUBRENDER_UNLOCK_WAKE` (default on; `0`/`off`/`false`/`no` keeps
/// the wakes under `queue_mutex`): the deferred worker wakes fire after the
/// flush loop releases `queue_mutex` instead of while it still holds it,
/// where every woken worker first queued on that lock (from larp-more-better
/// v0.6.3, GPL-3.0-or-later).
fn unlock_wake_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| default_on_flag(std::env::var("LARP_SUBRENDER_UNLOCK_WAKE").ok().as_deref()))
}

fn default_on_flag(raw: Option<&str>) -> bool {
    !raw.map(str::trim).is_some_and(|v| ["0", "false", "off", "no"].iter().any(|o| v.eq_ignore_ascii_case(o)))
}

/// Where the fallback wakes of a wave fire: at the lock (the unlock hooks
/// are not in place) or at the unlock (`lpt_unlock_and_wake`). Exactly one
/// of the two drains each wave.
#[derive(Clone, Copy)]
struct WakeAfterUnlock(bool);

impl WakeAfterUnlock {
    fn current() -> Self {
        Self(UNLOCK_WAKE_READY.load(Ordering::Acquire))
    }

    fn at_lock(self, flush: impl FnOnce()) {
        if !self.0 {
            flush();
        }
    }
}

fn release_then_flush<R>(release: impl FnOnce() -> R, flush: impl FnOnce()) -> R {
    let res = release();
    flush();
    res
}

/// Replaces `0x43c3b96` / `0x43c3c08: call 0x4e9b630` (`unlock(queue_mutex)`
/// at the end of the flush loop): the unlock, then the wakes deferred by
/// `lpt_defer_wake` (none pending is a no-op).
extern "system" fn lpt_unlock_and_wake(mutex: usize) -> usize {
    let base = LPT_BASE.load(Ordering::Relaxed);
    // SAFETY: `base + 0x4e9b630` is the queue mutex unlock function, called
    // from the site it was called from with its own argument.
    let unlock_fn: extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(base + QUEUE_UNLOCK_RVA) };
    release_then_flush(|| unlock_fn(mutex), lpt_flush_pending_wakes)
}

/// Computes the ready status, whether it may be hoisted (`LARP_LPT_HOIST_DEP`
/// honored: with `off` a phase with a dependency semaphore is never hoisted),
/// and the EMA/seed weight (microseconds) for a queued phase object.
///
/// # Safety
/// `phase` is 0 or a live `RagePhase` whose `dep_sem` is 0 or a live semaphore.
#[inline]
unsafe fn lpt_eval_phase(phase: usize, base: usize, use_ema: bool, weigh_blocked: bool, allow_dep: bool) -> (bool, bool, u32) {
    unsafe {
        if phase == 0 {
            return (true, true, 0);
        }
        let dep_sem = (phase as *const usize).read();
        let ready = (if dep_sem == 0 {
            true
        } else {
            (*(dep_sem as *const AtomicI32)).load(Ordering::Acquire) < 0
        }) && (phase != P11_B_PHASE.addr() || P11_READY_FAST.load(Ordering::Acquire));
        let hoistable = dep_hoistable(ready, dep_sem != 0, allow_dep);
        if !ready && !weigh_blocked {
            return (false, false, 0);
        }
        let fn_ptr = ((phase + 0x08) as *const usize).read();
        let pid = ((phase + 0x1C) as *const u32).read();
        let fn_rva = fn_ptr.wrapping_sub(base);
        let kind = phase_seed_kind(phase);
        let w = recording_weight(kind, use_ema, pid, fn_rva);
        (ready, hoistable, w)
    }
}

/// Replaces `0x43c42ac: call 0x4e9b640` (`lock(queue_mutex)` in the subrender worker pop loop).
/// While holding `queue_mutex`, if a heavy phase whose `dep_sem` was still unready at wave start
/// (e.g. RT BVH `phase=78`, `phase=67/69/76`, `phase=11`) has now become ready (`*dep_sem < 0`),
/// rotates it to the ring head so this worker pops it immediately instead of leaving it stranded
/// at the tail of FIFO. Keeps the wave's FIFO reserve (`fifo_reserve`: 2, or 1 on
/// 5-worker / lighting waves) draining strict FIFO (`hoist_room > 0`) and never
/// swaps across a NULL wave sentinel.
extern "system" fn lpt_worker_lock_and_pick(mutex: usize) -> usize {
    let base = LPT_BASE.load(Ordering::Relaxed);
    // SAFETY: `base + 0x4e9b640` is the queue mutex lock function.
    let lock_fn: extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(base + QUEUE_LOCK_RVA) };
    let res = lock_fn(mutex);

    if base == 0 || lpt_mode() == LptMode::Off || !CREDIT_HOOKS_READY.load(Ordering::Relaxed) {
        return res;
    }

    // SAFETY: we exclusively hold `queue_mutex` right before `0x43c42b1` pops `ring[(read_idx + 1) % 128]`.
    unsafe {
        let count = ((base + 0x9C3_BE50) as *const u32).read_volatile() as usize;
        if count == 0 {
            return res;
        }
        let read_idx = ((base + 0x9C3_BE4C) as *const u32).read_volatile() as usize;
        let ring = (base + 0x9C3_BA30) as *mut usize;
        let slot0 = (read_idx + 1) & 127;
        let head_ptr = ring.add(slot0).read();
        if head_ptr == 0 {
            return res;
        }

        let pop_idx = LPT_WAVE_POPS.load(Ordering::Relaxed);
        LPT_WAVE_POPS.store(pop_idx.wrapping_add(1), Ordering::Relaxed);
        match pop_credit(
            pop_idx,
            INITIAL_HOISTS.load(Ordering::Relaxed),
            WAVE_WORKERS.load(Ordering::Relaxed),
            WAVE_FIFO_RESERVE.load(Ordering::Relaxed),
            ACTIVE_DYN_HOISTED.0.load(Ordering::Acquire),
            count,
        ) {
            PopCredit::InheritInitial => {
                TLS_DYN_HOISTED.with(|c| c.set(true));
                return res;
            }
            PopCredit::Fifo => return res,
            PopCredit::MayHoist if !lpt_dynamic_pop_enabled() => return res,
            PopCredit::MayHoist => {}
        }

        let fast = fast_pop_enabled();
        let use_ema = matches!(lpt_mode(), LptMode::Dynamic | LptMode::All);
        let (allow_dep, _, _) = hoist_dep_cfg();
        let head_phase = (head_ptr as *const usize).read();
        let revision = WEIGHT_REVISION.0.load(Ordering::Acquire);
        // The head runs next either way: its real readiness decides whether
        // it is skipped, not whether it could itself have been hoisted.
        let (head_ready, _, head_w) = lpt_eval_phase(head_phase, base, use_ema, fast, allow_dep);
        let order = LightingOrder::current(
            SPLIT_ACTIVE_THIS_FRAME.load(Ordering::Acquire),
            SPLIT_3WAY_ACTIVE_THIS_FRAME.load(Ordering::Acquire),
            SPLIT_4WAY_ACTIVE_THIS_FRAME.load(Ordering::Acquire),
        );
        let write_idx = ((base + 0x9C3_BE48) as *const u32).read_volatile() as u64 & 127;
        let stamp = (revision / EMA_WRITE_DONE) << 7 | write_idx;
        let stable_bound = fast && revision.is_multiple_of(EMA_WRITE_DONE) && stamp < (1 << 34);
        if stable_bound
            && head_ready
            && order.is_none()
            && let Some(bound) = segment_prefix_bound(SEGMENT_BOUND.load(Ordering::Relaxed), stamp, slot0)
            && (bound < DYN_HEAVY_US || bound <= head_w)
            && revision == WEIGHT_REVISION.0.load(Ordering::Acquire)
        {
            return res;
        }

        let mut tail = TailPick::default();
        let mut segment_end = (slot0 + count) & 127;
        let mut producer_j = None;
        let mut a1_j = None;
        for j in 1..count {
            let ptr = ring.add((read_idx + 1 + j) & 127).read();
            if ptr == 0 {
                segment_end = (slot0 + j) & 127;
                break;
            }
            let phase = (ptr as *const usize).read();
            let (_, hoistable, w) = lpt_eval_phase(phase, base, use_ema, fast, allow_dep);
            tail.consider(j, phase, hoistable, w);
            if hoistable && order.as_ref().is_some_and(|order| phase == order.producer) {
                producer_j = Some(j);
            }
            if hoistable && order.as_ref().is_some_and(|order| order.a1 == Some(phase)) {
                a1_j = Some(j);
            }
        }
        let mut best_j = tail.index;
        if head_ready && (tail.weight < DYN_HEAVY_US || tail.weight <= head_w) {
            best_j = 0;
        }
        if let Some(order) = order {
            best_j = order.worker_pick(head_ready.then_some(head_phase), tail.phase, best_j, producer_j, a1_j);
        }
        if stable_bound
            && revision == WEIGHT_REVISION.0.load(Ordering::Acquire)
            && let Ok(bound) = u16::try_from(tail.remaining_bound(best_j, head_w))
        {
            // A later pop must still be inside the same scanned segment.
            let packed = stamp << 30 | (slot0 as u64) << 23 | (segment_end as u64) << 16 | u64::from(bound);
            SEGMENT_BOUND.store(packed, Ordering::Relaxed);
        }

        if best_j > 0 {
            let best_ptr = ring.add((read_idx + 1 + best_j) & 127).read();
            // Rotate ring[0..=best_j] right by 1 so all remaining tasks preserve exact FIFO order.
            for k in (1..=best_j).rev() {
                let src = (read_idx + 1 + k - 1) & 127;
                let dst = (read_idx + 1 + k) & 127;
                ring.add(dst).write(ring.add(src).read());
            }
            ring.add(slot0).write(best_ptr);
            ACTIVE_DYN_HOISTED.0.fetch_add(1, Ordering::AcqRel);
            TLS_DYN_HOISTED.with(|c| c.set(true));
            if DEP_LOG_N.load(Ordering::Relaxed) < LAST_DEP_REPORT {
                let counter = if head_ready { &DYN_HOIST_COUNT } else { &DYN_UNREADY_SKIP };
                counter.store(counter.load(Ordering::Relaxed).wrapping_add(1), Ordering::Relaxed);
            }
        }
    }
    res
}

fn lighting_boost_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("LARP_LIGHTING_BOOST").ok().as_deref().map(str::trim),
            Some("0" | "false" | "off" | "no")
        )
    })
}

/// Wake workers outside the queue mutex once every sentinel is queued.
fn subrender_defer_wake_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| default_on_flag(std::env::var("LARP_SUBRENDER_DEFER_WAKE").ok().as_deref()))
}

fn lighting_split_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("LARP_LIGHTING_SPLIT").ok().as_deref().map(str::trim),
            Some("0" | "false" | "off" | "no")
        )
    })
}

/// Adapted from VODKA v0.8.0, GPL-3.0-or-later: a request for no wait
/// (`LARP_LIGHTING_3WAY_SYNC=none`) disables the dependent split, since
/// running C concurrently with the pre-`0x47` writes is never safe.
fn allow_three_way(sync: ThreeWaySync, toggle: Option<&str>) -> bool {
    sync != ThreeWaySync::None && !matches!(toggle.map(str::trim), Some("0" | "false" | "off" | "no"))
}

fn lighting_split_3way_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        lighting_split_enabled()
            && allow_three_way(lighting_3way_sync(), std::env::var("LARP_LIGHTING_SPLIT_3WAY").ok().as_deref())
    })
}

fn lighting_split_4way_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        lighting_split_3way_enabled()
            && !matches!(
                std::env::var("LARP_LIGHTING_SPLIT_4WAY").ok().as_deref().map(str::trim),
                Some("0" | "false" | "off" | "no")
            )
    })
}

fn rt_phase_boost_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = !matches!(
            std::env::var("LARP_RT_PHASE_BOOST").ok().as_deref().map(str::trim),
            Some("0" | "false" | "off" | "no")
        );
        tracing::info!("perf: critical-path priority boost for RT phase=78 (LARP_RT_PHASE_BOOST) on={on}");
        on
    })
}

// P11-B can start at A's entry, before A finishes its scene writes.
fn parse_p11_split(value: Option<&str>) -> bool {
    matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "true" | "on" | "yes")
    )
}

fn p11_split_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| parse_p11_split(std::env::var("LARP_P11_SPLIT").ok().as_deref()))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ThreeWaySync {
    None,
    Past46,
    Past47,
    Full,
}

fn parse_three_way_sync(val: Option<&str>) -> ThreeWaySync {
    match val.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("none" | "0" | "off") => ThreeWaySync::None,
        Some("past46" | "46") => ThreeWaySync::Past46,
        Some("past47" | "47") => ThreeWaySync::Past47,
        Some("full" | "all") => ThreeWaySync::Full,
        // Before Marker 0x47, Part A (A2 in four-way) calls 0x16c8250 at
        // 0x15b57e3. That thunk jumps to 0x16c8260, which writes 0x8769dc0,
        // 0x8769dc4 and 0x8769d2c. The call at 0x15b57f2 reads 0x8d422a0
        // and 0x8d422b0 before Part C writes them. Waiting for PAST_46
        // preserves that order while C can still overlap the rest of A and B.
        _ => ThreeWaySync::Past46,
    }
}

fn lighting_3way_sync() -> ThreeWaySync {
    static MODE: OnceLock<ThreeWaySync> = OnceLock::new();
    *MODE.get_or_init(|| parse_three_way_sync(std::env::var("LARP_LIGHTING_3WAY_SYNC").ok().as_deref()))
}

fn lighting_prof_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        matches!(
            std::env::var("LARP_LIGHTING_PROF").ok().as_deref().map(str::trim),
            Some("1" | "true" | "on" | "yes")
        )
    })
}

// ============================================================================
// Parallel Split of Lighting Phase (`phase=1`, `0x15b4aa0`/`0x15b4ab0`) &
// Phase 11 (`phase=11`, `0x1258ad0`/`0x1258ae0`)
// ============================================================================
// Splits `0x15b4ab0` at exact RT-depth=0, crossing-branches=0 boundaries:
//   - Part A1 (`0x3e..0x15b511b`): depth copy + `UnlockRT`, jumps to Epilog
//     at `0x15b5120` and releases C when the task returns.
//   - Part A2 (`0x15b5120..0x48`): binds per-thread `gctx` globals, signals
//     `PAST_46` at `0x47`, `PAST_47` at `0x48`, `PART_A_DONE` at `0x49`, then
//     jumps to Epilog (`0x15b6d84`).
//   - Part B (`0x49..0x4b`): injected right after Part A/A2 in `run_phases`'s
//     ring so RAGE 9 allocates adjacent GPU command lists in exact submission
//     order with native `rage_tex_track` cross-list barrier resolution. Waits
//     for `PAST_46` before `49b` (`0x15b6207`, run only with a mirror on the
//     screen) and before it lights the reflection rays (`0x15b62eb`), signals
//     `PART_B_DONE` at `0x15b63b4`, and jumps to Epilog (or finishes
//     `0x4e..0x53` in 2-way mode).
//   - Part C (`0x15b63ab..0x53`): runs `LockRT(1)` + `0x4e..0x53` + Epilog.

#[repr(C, align(64))]
struct RagePhase {
    dep_sem: usize,  // +0x00
    fn_ptr: usize,   // +0x08
    this_ptr: usize, // +0x10
    arg_u32: u32,    // +0x18
    phase_id: u32,   // +0x1C
    _pad: [u64; 4],  // +0x20..+0x40
}

#[repr(transparent)]
struct StaticPhase(UnsafeCell<RagePhase>);

// SAFETY: Written exclusively on the single Render thread inside `run_phases`
// before subrender workers are woken for the wave, and only after the previous
// split set has drained (`claim_split_set` on `LIGHT_IN_FLIGHT` /
// `P11_IN_FLIGHT`); read-only by workers while the set is in flight.
unsafe impl Sync for StaticPhase {}

impl StaticPhase {
    const fn new(phase_id: u32) -> Self {
        Self(UnsafeCell::new(RagePhase {
            dep_sem: 0,
            fn_ptr: 0,
            this_ptr: 0,
            arg_u32: 0,
            phase_id,
            _pad: [0; 4],
        }))
    }

    #[inline]
    fn addr(&self) -> usize {
        self.0.get() as usize
    }

    /// # Safety
    /// Must only be called on the Render thread after `claim_split_set`
    /// succeeded for this phase's group (no worker is executing it and it is
    /// not queued).
    #[inline]
    unsafe fn write(&self, fn_ptr: usize, this_ptr: usize, arg_u32: u32, phase_id: u32) {
        // SAFETY: exclusive Render-thread access before wave dispatch.
        let p = unsafe { &mut *self.0.get() };
        p.dep_sem = 0;
        p.fn_ptr = fn_ptr;
        p.this_ptr = this_ptr;
        p.arg_u32 = arg_u32;
        p.phase_id = phase_id;
    }
}

static PART_A2_PHASE: StaticPhase = StaticPhase::new(1);
static PART_B_PHASE: StaticPhase = StaticPhase::new(1);
static PART_C_PHASE: StaticPhase = StaticPhase::new(1);
static P11_B_PHASE: StaticPhase = StaticPhase::new(0x0B);

/// The exact title `RagePhase` split this frame (Part A / A1 of lighting, Part
/// A of `phase=11`); 0 when none is pending. Set at injection, taken by the
/// worker that starts it (`take_split_source`), so a second instance of the
/// same phase function runs unsplit.
static LIGHT_SRC_PHASE: AtomicUsize = AtomicUsize::new(0);
static P11_SRC_PHASE: AtomicUsize = AtomicUsize::new(0);
/// Tier of the lighting split set now in flight (2, 3 or 4 ways), set with it.
static LIGHT_TIER: AtomicU8 = AtomicU8::new(0);

/// Parts of the current split set not yet finished (`lpt_exec_task` clears
/// each part's bit after its last signal). A new frame splits only once the
/// previous set has fully drained, so the static phases and the sync state
/// are never reused under a running part.
static LIGHT_IN_FLIGHT: AtomicU32 = AtomicU32::new(0);
static P11_IN_FLIGHT: AtomicU32 = AtomicU32::new(0);
const LIGHT_PART_A: u32 = 1 << 0;
const LIGHT_PART_A2: u32 = 1 << 1;
const LIGHT_PART_B: u32 = 1 << 2;
const LIGHT_PART_C: u32 = 1 << 3;
const P11_PART_A: u32 = 1 << 0;
const P11_PART_B: u32 = 1 << 1;
static LIGHT_UNDRAINED_SKIPS: AtomicU64 = AtomicU64::new(0);
static P11_UNDRAINED_SKIPS: AtomicU64 = AtomicU64::new(0);

/// Marks the parts in `mask` in flight if the previous set has drained;
/// false (and nothing changed) while any part of it still runs or is queued.
#[inline]
fn claim_split_set(in_flight: &AtomicU32, mask: u32) -> bool {
    in_flight.compare_exchange(0, mask, Ordering::AcqRel, Ordering::Acquire).is_ok()
}

/// Marks one part finished. Idempotent.
#[inline]
fn release_split_part(in_flight: &AtomicU32, part: u32) {
    in_flight.fetch_and(!part, Ordering::Release);
}

#[inline]
fn is_split_source(src: &AtomicUsize, phase: usize) -> bool {
    phase != 0 && src.load(Ordering::Acquire) == phase
}

/// Takes the frame's split source if `phase` is that exact instance: true at
/// most once per injection, never for another instance of the same function.
#[inline]
fn take_split_source(src: &AtomicUsize, phase: usize) -> bool {
    // Ordinary tasks miss both sources. Avoid two locked cmpxchgs on
    // shared source addresses on every such task across all recorders.
    is_split_source(src, phase) && src.compare_exchange(phase, 0, Ordering::AcqRel, Ordering::Acquire).is_ok()
}

/// Logs (rate-limited) a frame that stayed unsplit because the previous
/// split set had not drained.
fn note_undrained(group: &str, skips: &AtomicU64, in_flight: &AtomicU32) {
    let n = skips.fetch_add(1, Ordering::Relaxed) + 1;
    if n == 1 || (n >= 64 && n.is_power_of_two()) {
        tracing::warn!(
            "{group} split: previous split set not drained (parts in flight {:#x}); frame left unsplit (skips={n})",
            in_flight.load(Ordering::Acquire),
        );
    }
}

static SPLIT_INSTALLED: AtomicBool = AtomicBool::new(false);
static SPLIT_3WAY_INSTALLED: AtomicBool = AtomicBool::new(false);
static SPLIT_4WAY_INSTALLED: AtomicBool = AtomicBool::new(false);
static SPLIT_ACTIVE_THIS_FRAME: AtomicBool = AtomicBool::new(false);
static SPLIT_3WAY_ACTIVE_THIS_FRAME: AtomicBool = AtomicBool::new(false);
static SPLIT_4WAY_ACTIVE_THIS_FRAME: AtomicBool = AtomicBool::new(false);
static P11_SPLIT_INSTALLED: AtomicBool = AtomicBool::new(false);
static P11_SPLIT_ACTIVE_THIS_FRAME: AtomicBool = AtomicBool::new(false);
static P11_EPOCH: AtomicU64 = AtomicU64::new(0);
static P11_READY_FAST: AtomicBool = AtomicBool::new(true);
static P11_SYNC: (Mutex<(u64, bool)>, Condvar) = (Mutex::new((0, true)), Condvar::new());
static P11_PROF_FRAMES: AtomicU64 = AtomicU64::new(0);
static P11_PROF_A_US: AtomicU64 = AtomicU64::new(0);
static P11_PROF_B_US: AtomicU64 = AtomicU64::new(0);
static SPLIT_EPOCH: AtomicU64 = AtomicU64::new(0);
// All marker writes and waiter registration share one mutex. The acquire
// snapshot lets the scheduler and already-released consumers skip the lock.
const PAST_46: u8 = 1;
const PAST_47: u8 = 2;
const PART_A_DONE: u8 = 4;
const PART_B_DONE: u8 = 8;
// Adapted from larp-more-better v0.7.0, GPL-3.0-or-later (PR #245).
// A1 never publishes A2's marker or completion.
const PART_A1_DONE: u8 = 16;
static LIGHT_MARKERS: AtomicU8 = AtomicU8::new(u8::MAX);
const WAITER_B: usize = 0;
const WAITER_C: usize = 1;
struct LightSync {
    epoch: u64,
    a1_claimed: bool,
    // One worker per role. A zero mask means it has no outstanding wait.
    waiting: [u8; 2],
}
static LIGHT_SYNC: Mutex<LightSync> = Mutex::new(LightSync { epoch: 0, a1_claimed: false, waiting: [0; 2] });
static LIGHT_WAKE: [Condvar; 2] = [const { Condvar::new() }; 2];

static ORIG_FREE_PHASE: AtomicUsize = AtomicUsize::new(0);
static TITLE_TLS_INDEX: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static LIGHT_MARKER_TARGET: AtomicUsize = AtomicUsize::new(0);
/// The lighting viewport setter `0x5003ee0` (`larp_light_vp` tail-jumps there).
#[unsafe(no_mangle)]
static LIGHT_SET_VP_TARGET: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static LIGHT_5120_TARGET: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static LIGHT_63B4_TARGET: AtomicUsize = AtomicUsize::new(0);
// Where each jumped-to split stub resumes the title after it has made the
// call it stands in for (the patched call site + 5).
#[unsafe(no_mangle)]
static LIGHT_3F_RESUME: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static LIGHT_5120_RESUME: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static LIGHT_49_RESUME: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static LIGHT_63B4_RESUME: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static P11_58_RESUME: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static P11_6D_RESUME: AtomicUsize = AtomicUsize::new(0);

// Lightweight optional profiler counters (`LARP_LIGHTING_PROF=1`)
static LIGHT_PROF_FRAMES: AtomicU64 = AtomicU64::new(0);
static LIGHT_PROF_A_US: AtomicU64 = AtomicU64::new(0);
static LIGHT_PROF_A2_US: AtomicU64 = AtomicU64::new(0);
static LIGHT_PROF_B_US: AtomicU64 = AtomicU64::new(0);
static LIGHT_PROF_C_US: AtomicU64 = AtomicU64::new(0);
static LIGHT_PROF_B_WAIT_US: AtomicU64 = AtomicU64::new(0);
static LIGHT_PROF_C_WAIT_US: AtomicU64 = AtomicU64::new(0);
// Part B's reflection passes (`light_at_62eb`): the frames, its waits before
// them, and how often it ran the setter of `REFLECTION_BLOCK` itself.
static LIGHT_PROF_REFLECTION_FRAMES: AtomicU64 = AtomicU64::new(0);
static LIGHT_PROF_REFLECTION_WAIT_US: AtomicU64 = AtomicU64::new(0);
static LIGHT_PROF_REFLECTION_SETTERS: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// 0 = normal/unsplit, 1 = Part A / A1, 2 = Part B, 3 = Part C, 4 = Part A2 (4-way)
    static TLS_LIGHT_ROLE: Cell<u8> = const { Cell::new(0) };
    static TLS_LIGHT_EPOCH: Cell<u64> = const { Cell::new(0) };
    /// Tier (2, 3 or 4 ways) of the split set this worker's part belongs to,
    /// fixed when the part starts so it never depends on frame-global flags.
    static TLS_LIGHT_TIER: Cell<u8> = const { Cell::new(0) };
    /// 0 = normal/unsplit, 1 = P11 Part A (0x58..0x6c), 2 = P11 Part B (0x6d..0x6f)
    static TLS_P11_ROLE: Cell<u8> = const { Cell::new(0) };
}

#[inline]
fn lighting_split_installed() -> bool {
    SPLIT_INSTALLED.load(Ordering::Acquire)
}

#[inline]
fn p11_split_installed() -> bool {
    P11_SPLIT_INSTALLED.load(Ordering::Acquire)
}

#[inline]
fn light_prof_now_us() -> u64 {
    static T0: OnceLock<std::time::Instant> = OnceLock::new();
    T0.get_or_init(std::time::Instant::now).elapsed().as_micros() as u64
}

#[inline]
unsafe fn read_tls_base() -> usize {
    let idx = TITLE_TLS_INDEX.load(Ordering::Relaxed);
    let table: *const usize;
    unsafe {
        std::arch::asm!("mov {}, gs:[0x58]", out(reg) table, options(nostack, readonly, preserves_flags));
        *table.add(idx)
    }
}

fn light_sync_reset(wait_for_a1: bool) -> u64 {
    let mut g = LIGHT_SYNC.lock().unwrap_or_else(|e| e.into_inner());
    g.epoch = g.epoch.wrapping_add(1);
    g.a1_claimed = false;
    LIGHT_MARKERS.store(if wait_for_a1 { 0 } else { PART_A1_DONE }, Ordering::Release);
    SPLIT_EPOCH.store(g.epoch, Ordering::Release);
    // Normally drained. Release stale waiters even when a new epoch
    // requires the same markers, without disturbing the new registration.
    for (need, wake) in g.waiting.iter_mut().zip(&LIGHT_WAKE) {
        if *need != 0 {
            *need = 0;
            wake.notify_all();
        }
    }
    g.epoch
}

fn light_signal(markers: u8) {
    // Task exit repeats the last marker as a fallback for early returns.
    if LIGHT_MARKERS.load(Ordering::Acquire) & markers == markers {
        return;
    }
    let mut g = LIGHT_SYNC.lock().unwrap_or_else(|e| e.into_inner());
    if g.epoch != TLS_LIGHT_EPOCH.with(Cell::get) {
        return;
    }
    let ready = LIGHT_MARKERS.load(Ordering::Relaxed) | markers;
    LIGHT_MARKERS.store(ready, Ordering::Release);
    for (need, wake) in g.waiting.iter_mut().zip(&LIGHT_WAKE) {
        if *need != 0 && ready & *need == *need {
            *need = 0;
            wake.notify_one();
        }
    }
}

/// A claimed four-way A1 owns the targets through its epilog. Part C
/// may time out only while nobody has started A1 in this epoch.
fn light_claim_part_a1() {
    let mut g = LIGHT_SYNC.lock().unwrap_or_else(|e| e.into_inner());
    if g.epoch == TLS_LIGHT_EPOCH.with(Cell::get) && LIGHT_MARKERS.load(Ordering::Relaxed) & PART_A1_DONE == 0 {
        g.a1_claimed = true;
    }
}

fn light_signal_part_a1_done() {
    light_signal(PART_A1_DONE);
}

fn light_signal_past_46() {
    light_signal(PAST_46);
}

fn light_signal_past_47() {
    light_signal(PAST_46 | PAST_47);
}

fn light_signal_part_a_done() {
    light_signal(PAST_46 | PAST_47 | PART_A_DONE);
}

fn light_signal_part_b_done() {
    light_signal(PART_B_DONE);
}

fn part_c_markers(mode: ThreeWaySync) -> u8 {
    match mode {
        ThreeWaySync::None => 0,
        ThreeWaySync::Past46 => PAST_46,
        ThreeWaySync::Past47 => PAST_47,
        ThreeWaySync::Full => PART_A_DONE | PART_B_DONE,
    }
}

fn light_wait(role: usize, need: u8, timeout: Option<std::time::Duration>) {
    if LIGHT_MARKERS.load(Ordering::Acquire) & need == need {
        return;
    }
    let start = light_prof_now_us();
    let epoch = TLS_LIGHT_EPOCH.with(Cell::get);
    let mut g = LIGHT_SYNC.lock().unwrap_or_else(|e| e.into_inner());
    let waiting = |g: &mut LightSync| g.epoch == epoch && (LIGHT_MARKERS.load(Ordering::Relaxed) & need) != need;
    let mut timed_out = false;
    if waiting(&mut g) {
        g.waiting[role] = need;
        let wake = &LIGHT_WAKE[role];
        if let Some(timeout) = timeout {
            // A single deadline covers spurious wakes and every producer.
            (g, _) = wake.wait_timeout_while(g, timeout, waiting).unwrap_or_else(|e| e.into_inner());
            // Keep Tequila's deadline for missing producers, but never let
            // C lock a target while a claimed A1 is still using it. Narrow
            // the wake mask so A1's exit alone suffices after this deadline.
            if g.epoch == epoch && need & PART_A1_DONE != 0 && g.a1_claimed {
                while g.epoch == epoch && LIGHT_MARKERS.load(Ordering::Relaxed) & PART_A1_DONE == 0 {
                    g.waiting[role] = PART_A1_DONE;
                    g = wake.wait(g).unwrap_or_else(|e| e.into_inner());
                }
            }
        } else {
            g = wake.wait_while(g, waiting).unwrap_or_else(|e| e.into_inner());
        }
        if waiting(&mut g) {
            g.waiting[role] = 0;
            timed_out = true;
        }
    }
    drop(g);
    if timed_out {
        tracing::warn!(epoch, need, "lighting split: timed out waiting for Part C's producers");
    }
    let elapsed = light_prof_now_us().saturating_sub(start);
    let (blocked, total) = if role == WAITER_B {
        (&TLS_B_BLOCKED_US, &LIGHT_PROF_B_WAIT_US)
    } else {
        (&TLS_C_BLOCKED_US, &LIGHT_PROF_C_WAIT_US)
    };
    blocked.with(|wait| wait.set(wait.get().saturating_add(elapsed)));
    if lighting_prof_enabled() {
        total.fetch_add(elapsed, Ordering::Relaxed);
    }
}

fn light_wait_past_46() {
    light_wait(WAITER_B, PAST_46, None);
}

fn light_wait_part_c(mode: ThreeWaySync, timeout: Option<std::time::Duration>) {
    // Even sync=none only opts out of the A2/B markers. A1 owns the
    // shadow mask and has its own opt-out, sampled at split injection.
    light_wait(WAITER_C, PART_A1_DONE | part_c_markers(mode), timeout);
}

fn part_c_mirrors_ready(mode: ThreeWaySync) -> bool {
    let need = PART_A1_DONE | PAST_46 | part_c_markers(mode);
    LIGHT_MARKERS.load(Ordering::Acquire) & need == need
        && SPLIT_EPOCH.load(Ordering::Acquire) == TLS_LIGHT_EPOCH.with(Cell::get)
}

fn light_wait_at_4e(role: u8) {
    if role == 2 {
        light_wait(WAITER_B, PART_A_DONE, None);
    }
}

static PART_A2_CALLS: AtomicU64 = AtomicU64::new(0);
static PART_B_CALLS: AtomicU64 = AtomicU64::new(0);
static PART_C_CALLS: AtomicU64 = AtomicU64::new(0);
static P11_B_CALLS: AtomicU64 = AtomicU64::new(0);

/// Entry point of the injected Part A2 `RagePhase` (4-way lighting): invokes
/// `0x15b4ab0` directly so Prolog runs on Part A2's worker thread and
/// `larp_light_at_3f` redirects to `0x15b5120` (after depth copy + `UnlockRT`).
#[inline(never)]
extern "system" fn lighting_part_a2_entry(this_ptr: usize, arg_u32: u32) -> u64 {
    PART_A2_CALLS.fetch_add(1, Ordering::Relaxed);
    let base = LPT_BASE.load(Ordering::Relaxed);
    // SAFETY: `base + 0x015B_4AB0` is the byte-verified lighting body entry.
    let body: extern "system" fn(usize, u32) -> u64 = unsafe { std::mem::transmute(base + 0x015B_4AB0) };
    body(this_ptr, arg_u32)
}

/// Entry point of the injected Part B `RagePhase`: invokes `0x15b4ab0` directly
/// so Prolog runs on Part B's worker thread and `larp_light_at_3f` redirects to
/// `0x15b5c3c` (`Marker 0x49`). Distinct static counter prevents `/OPT:ICF`
/// folding with `lighting_part_c_entry`.
#[inline(never)]
extern "system" fn lighting_part_b_entry(this_ptr: usize, arg_u32: u32) -> u64 {
    PART_B_CALLS.fetch_add(1, Ordering::Relaxed);
    let base = LPT_BASE.load(Ordering::Relaxed);
    // SAFETY: `base + 0x015B_4AB0` is the byte-verified lighting body entry.
    let body: extern "system" fn(usize, u32) -> u64 = unsafe { std::mem::transmute(base + 0x015B_4AB0) };
    body(this_ptr, arg_u32)
}

/// Entry point of the injected Part C `RagePhase`: invokes `0x15b4ab0` directly
/// so Prolog runs on Part C's worker thread and `larp_light_at_3f` redirects to
/// `0x15b63ab` (`LockRT(1)` + `Marker 0x4e..0x53`).
#[inline(never)]
extern "system" fn lighting_part_c_entry(this_ptr: usize, arg_u32: u32) -> u64 {
    PART_C_CALLS.fetch_add(1, Ordering::Relaxed);
    let base = LPT_BASE.load(Ordering::Relaxed);
    // SAFETY: `base + 0x015B_4AB0` is the byte-verified lighting body entry.
    let body: extern "system" fn(usize, u32) -> u64 = unsafe { std::mem::transmute(base + 0x015B_4AB0) };
    body(this_ptr, arg_u32)
}

/// Entry point of the injected `phase=11` Part B `RagePhase`: invokes `0x1258ae0`
/// directly so Prolog runs on Part B's worker thread and `larp_p11_at_58`
/// redirects to `0x12590b2` (`Marker 0x6d..0x6f` + Epilog).
#[inline(never)]
extern "system" fn p11_part_b_entry(this_ptr: usize, arg_u32: u32) -> u64 {
    P11_B_CALLS.fetch_add(1, Ordering::Relaxed);
    let base = LPT_BASE.load(Ordering::Relaxed);
    // SAFETY: `base + 0x0125_8AE0` is the byte-verified P11 body entry.
    let body: extern "system" fn(usize, u32) -> u64 = unsafe { std::mem::transmute(base + 0x0125_8AE0) };
    body(this_ptr, arg_u32)
}

/// Detour of `0x4ea5b20(mgr, phase)` (returns a completed `RagePhase` to the
/// title's intrusive free list). Prevents our static injected phases from ever
/// entering the title's pool while still clearing `tls[0x10e8] = 0`.
extern "system" fn safe_free_phase(mgr: usize, phase: usize) -> u64 {
    if phase == PART_A2_PHASE.addr()
        || phase == PART_B_PHASE.addr()
        || phase == PART_C_PHASE.addr()
        || phase == P11_B_PHASE.addr()
    {
        // SAFETY: matches byte-verified `0x4ea5b43: mov qword ptr [rax + 0x10e8], 0`.
        unsafe {
            let tls = read_tls_base();
            *((tls + 0x10E8) as *mut usize) = 0;
        }
        return 0;
    }
    // SAFETY: original trampoline stored by `larp_loader::detour`.
    let orig: extern "system" fn(usize, usize) -> u64 = unsafe { std::mem::transmute(ORIG_FREE_PHASE.load(Ordering::Acquire)) };
    orig(mgr, phase)
}

/// Scans `run_phases(list)`'s 128-entry ring buffer and inserts Lighting split
/// phases (`PART_A2_PHASE`, `PART_B_PHASE`, `PART_C_PHASE`) immediately after
/// `phase=1` (`0x15b4aa0`, `dep_sem == 0`, parallel flag set).
/// Returns `(split_active, three_way_active, four_way_active)`.
fn inject_lighting_split(list: usize, base: usize) -> (bool, bool, bool) {
    if list == 0 || !lighting_split_enabled() {
        return (false, false, false);
    }
    let want_3way = SPLIT_3WAY_INSTALLED.load(Ordering::Acquire) && lighting_split_3way_enabled();
    let want_4way = want_3way && SPLIT_4WAY_INSTALLED.load(Ordering::Acquire) && lighting_split_4way_enabled();
    let add_n = if want_4way { 3usize } else if want_3way { 2usize } else { 1usize };
    // SAFETY: called on the single Render thread at entry of `run_phases(list)`
    // before `run_phases` pops from the ring buffer.
    unsafe {
        let entries = (list + 0x50) as *mut usize;
        let write_ptr = (list + 0x450) as *mut u32;
        let read_idx = *((list + 0x454) as *const u32) as usize;
        let count_ptr = (list + 0x458) as *mut u32;
        let write_idx = write_ptr.read() as usize;
        let count = count_ptr.read() as usize;

        if count < 4 || count + add_n > 121 || (read_idx + count) % 128 != write_idx % 128 {
            return (false, false, false);
        }
        let flags = *((list + 0x530) as *const usize);
        if flags == 0 || *((flags + 4) as *const u32) == 0x8000_0000 {
            return (false, false, false);
        }

        let target_fn = base + 0x015B_4AA0;
        let part_a2_addr = PART_A2_PHASE.addr();
        let part_b_addr = PART_B_PHASE.addr();
        let part_c_addr = PART_C_PHASE.addr();
        let mut found_j: Option<usize> = None;
        for j in 0..count {
            let slot = (read_idx + 1 + j) % 128;
            let phase = entries.add(slot).read();
            if phase == 0 || phase == part_a2_addr || phase == part_b_addr || phase == part_c_addr {
                continue;
            }
            let dep_sem = (phase as *const usize).read();
            let fn_ptr = ((phase + 0x08) as *const usize).read();
            let phase_id = ((phase + 0x1C) as *const u32).read();
            if dep_sem == 0 && fn_ptr == target_fn && phase_id == 1 {
                found_j = Some(j);
                break;
            }
        }
        let Some(lj) = found_j else {
            return (false, false, false);
        };

        // `#125`: snapshot A2's `dil` here on the Render thread, while the
        // title's lighting state is live and before any part runs. A null
        // lighting-state pointer drops this frame to 3-way.
        let a2_dil = if want_4way { lighting_dil_snapshot((base + 0x08FD_C570) as *const usize) } else { None };
        let want_4way = a2_dil.is_some();
        let add_n = if want_4way { 3usize } else if want_3way { 2usize } else { 1usize };

        // The previous frame's parts must have finished before the static
        // phases and the sync state are reused; otherwise this frame runs unsplit.
        let mask = LIGHT_PART_A
            | LIGHT_PART_B
            | if want_3way { LIGHT_PART_C } else { 0 }
            | if want_4way { LIGHT_PART_A2 } else { 0 };
        if !claim_split_set(&LIGHT_IN_FLIGHT, mask) {
            note_undrained("lighting", &LIGHT_UNDRAINED_SKIPS, &LIGHT_IN_FLIGHT);
            return (false, false, false);
        }

        let src_phase = entries.add((read_idx + 1 + lj) % 128).read();
        let src_this = ((src_phase + 0x10) as *const usize).read();
        let src_arg = ((src_phase + 0x18) as *const u32).read();

        LIGHT_TIER.store(if want_4way { 4 } else if want_3way { 3 } else { 2 }, Ordering::Relaxed);
        light_sync_reset(want_4way && c_after_a1_enabled());
        // Only this exact instance becomes Part A (`lpt_exec_task`).
        LIGHT_SRC_PHASE.store(src_phase, Ordering::Release);

        if let Some(dil) = a2_dil {
            PART_A2_DIL.store(dil, Ordering::Release);
            PART_A2_PHASE.write(lighting_part_a2_entry as *const () as usize, src_this, src_arg, 1);
        }
        PART_B_PHASE.write(lighting_part_b_entry as *const () as usize, src_this, src_arg, 1);
        if want_3way {
            PART_C_PHASE.write(lighting_part_c_entry as *const () as usize, src_this, src_arg, 1);
        }

        for j in (lj + 1..count).rev() {
            let from = (read_idx + 1 + j) % 128;
            let to = (read_idx + 1 + j + add_n) % 128;
            entries.add(to).write(entries.add(from).read());
        }
        if want_4way {
            entries.add((read_idx + 1 + lj + 1) % 128).write(part_a2_addr);
            entries.add((read_idx + 1 + lj + 2) % 128).write(part_b_addr);
            entries.add((read_idx + 1 + lj + 3) % 128).write(part_c_addr);
        } else {
            entries.add((read_idx + 1 + lj + 1) % 128).write(part_b_addr);
            if want_3way {
                entries.add((read_idx + 1 + lj + 2) % 128).write(part_c_addr);
            }
        }
        write_ptr.write(((write_idx + add_n) % 128) as u32);
        count_ptr.write((count + add_n) as u32);

        (true, want_3way, want_4way)
    }
}

fn p11_sync_reset(already_ready: bool) {
    let mut g = P11_SYNC.0.lock().unwrap_or_else(|e| e.into_inner());
    g.0 = g.0.wrapping_add(1);
    g.1 = already_ready;
    P11_EPOCH.store(g.0, Ordering::Release);
    P11_READY_FAST.store(already_ready, Ordering::Release);
    // A waiter of an older epoch (none once the set has drained) must see it.
    P11_SYNC.1.notify_all();
}

fn p11_signal_ready() {
    if P11_READY_FAST.load(Ordering::Acquire) {
        return;
    }
    let mut g = P11_SYNC.0.lock().unwrap_or_else(|e| e.into_inner());
    g.1 = true;
    P11_READY_FAST.store(true, Ordering::Release);
    // Only the injected Part B can wait for this epoch.
    P11_SYNC.1.notify_one();
}

fn p11_wait_ready() {
    if P11_READY_FAST.load(Ordering::Acquire) {
        return;
    }
    let my_epoch = P11_EPOCH.load(Ordering::Acquire);
    let mut g = P11_SYNC.0.lock().unwrap_or_else(|e| e.into_inner());
    while g.0 == my_epoch && !g.1 {
        g = P11_SYNC.1.wait(g).unwrap_or_else(|e| e.into_inner());
    }
}

/// Scans `run_phases(list)`'s 128-entry ring buffer and inserts `P11_B_PHASE`
/// immediately after `phase=11` (`0x1258ad0`, parallel flag set) so RAGE 9
/// submits `P11-A` (`0x58..0x6c`) and `P11-B` (`0x6d..0x6f`) as adjacent GPU
/// command lists with native `rage_tex_track` barriers. When `phase=11` has a
/// non-null `dep_sem`, `P11-A` keeps it and signals `P11_READY` immediately
/// upon passing the semaphore wait (`lpt_exec_task` entry), while `P11-B`
/// waits on `P11_READY` if `dep_sem` wasn't already signaled.
fn inject_p11_split(list: usize, base: usize, enabled: bool) -> bool {
    if list == 0 || !enabled {
        return false;
    }
    // SAFETY: called on the single Render thread at entry of `run_phases(list)`.
    unsafe {
        let entries = (list + 0x50) as *mut usize;
        let write_ptr = (list + 0x450) as *mut u32;
        let read_idx = *((list + 0x454) as *const u32) as usize;
        let count_ptr = (list + 0x458) as *mut u32;
        let write_idx = write_ptr.read() as usize;
        let count = count_ptr.read() as usize;

        if count < 4 || count + 1 > 121 || (read_idx + count) % 128 != write_idx % 128 {
            return false;
        }
        let flags = *((list + 0x530) as *const usize);
        if flags == 0 || *((flags + 0x0B * 4) as *const u32) == 0x8000_0000 {
            return false;
        }

        let target_fn = base + 0x0125_8AD0;
        let p11_b_addr = P11_B_PHASE.addr();
        let mut found_j: Option<usize> = None;
        for j in 0..count {
            let slot = (read_idx + 1 + j) % 128;
            let phase = entries.add(slot).read();
            if phase == 0 || phase == p11_b_addr {
                continue;
            }
            let fn_ptr = ((phase + 0x08) as *const usize).read();
            let phase_id = ((phase + 0x1C) as *const u32).read();
            if fn_ptr == target_fn && phase_id == 0x0B {
                found_j = Some(j);
                break;
            }
        }
        let Some(pj) = found_j else {
            return false;
        };

        // The previous frame's P11 parts must have finished before
        // `P11_B_PHASE` and `P11_SYNC` are reused; otherwise run unsplit.
        if !claim_split_set(&P11_IN_FLIGHT, P11_PART_A | P11_PART_B) {
            note_undrained("phase=11", &P11_UNDRAINED_SKIPS, &P11_IN_FLIGHT);
            return false;
        }

        let src_phase = entries.add((read_idx + 1 + pj) % 128).read();
        let src_dep_sem = (src_phase as *const usize).read();
        let src_this = ((src_phase + 0x10) as *const usize).read();
        let src_arg = ((src_phase + 0x18) as *const u32).read();
        let already_ready = if src_dep_sem == 0 {
            true
        } else {
            (*(src_dep_sem as *const AtomicI32)).load(Ordering::Acquire) < 0
        };

        p11_sync_reset(already_ready);
        // Only this exact instance becomes P11 Part A (`lpt_exec_task`).
        P11_SRC_PHASE.store(src_phase, Ordering::Release);
        P11_B_PHASE.write(p11_part_b_entry as *const () as usize, src_this, src_arg, 0x0B);

        for j in (pj + 1..count).rev() {
            let from = (read_idx + 1 + j) % 128;
            let to = (read_idx + 1 + j + 1) % 128;
            entries.add(to).write(entries.add(from).read());
        }
        entries.add((read_idx + 1 + pj + 1) % 128).write(p11_b_addr);
        write_ptr.write(((write_idx + 1) % 128) as u32);
        count_ptr.write((count + 1) as u32);
        true
    }
}

/// Binds a static global CBV (`base + cbv_rva`) into `gctx + 0x5540` under the
/// engine's global var ID at `base + id_rva`, matching `0x3574440` / `0x1d9c50`.
#[inline]
unsafe fn bind_static_cbv(base: usize, gctx: usize, id_rva: usize, cbv_rva: usize) {
    // `gctx + 0x5540` holds 8-byte CBV pointers up to `gctx + 0x70C0` (`0x1B80 / 8 = 880` slots).
    const MAX_GLOBAL_CBV_SLOTS: usize = (0x70C0 - 0x5540) / 8;
    unsafe {
        let id = *((base + id_rva) as *const u16) as u32;
        let slot = (id >> 2) as usize;
        if id == 0 || slot >= MAX_GLOBAL_CBV_SLOTS {
            return;
        }
        let cbv = (base + cbv_rva) as u64;
        let cell = (gctx + 0x5540 + slot * 8) as *mut u64;
        if cell.read() != cbv {
            cell.write(cbv);
            let dirty = (gctx + 0x20) as *mut u64;
            dirty.write(dirty.read() | (0x1000u64 << (id & 3)));
            let notify: extern "system" fn(usize, u32, u32) = std::mem::transmute(base + 0x04DA_8E20);
            notify(gctx, id, 0);
            *((gctx + 0x70C0 + slot * 2) as *mut u16) = 0;
        }
    }
}

// Adapted from VODKA v0.8.0, GPL-3.0-or-later (#3051).
// Unlike Phase 11, lighting uses one mutable grcViewport at this + 0x780.
// Matrix updates (0x4e3d5c0) and jitter changes (0x4fa0510) can overlap
// another part's upload (0x4fa2d00), even with a Full wait at 0x15b63b4.
const LIGHT_VIEWPORT_SIZE: usize = 0x730;
#[repr(align(64))]
struct LightViewport(UnsafeCell<[u8; LIGHT_VIEWPORT_SIZE]>);

// SAFETY: one worker per role, with the same lifetime as the static phases.
// LIGHT_IN_FLIGHT prevents reuse until all parts have exited the title.
unsafe impl Sync for LightViewport {}
static LIGHT_VIEWPORTS: [LightViewport; 4] = [const { LightViewport(UnsafeCell::new([0; LIGHT_VIEWPORT_SIZE])) }; 4];

/// Called by `larp_light_vp` (`0x15b4b3a: call 0x5003ee0`, the lighting
/// viewport setter). A split part (`role` 1..=4) gets its own aligned copy of
/// the phase's viewport; an unsplit frame (`role == 0`) passes through.
extern "C" fn on_light_vp(original: usize) -> usize {
    let role = TLS_LIGHT_ROLE.with(Cell::get);
    if original == 0 || !(1..=4).contains(&role) {
        return 0;
    }
    let dst = LIGHT_VIEWPORTS[usize::from(role - 1)].0.get().cast::<u8>();
    // SAFETY: every split part redirects before installing the viewport.
    // The source stays read-only and the role owns its aligned copy.
    unsafe { std::ptr::copy_nonoverlapping(original as *const u8, dst, LIGHT_VIEWPORT_SIZE) };
    dst as usize
}

/// Part A2's `dil` predicate, published by the Render thread per injected
/// 4-way set (see `lighting_dil_snapshot`).
static PART_A2_DIL: AtomicBool = AtomicBool::new(false);

/// Evaluates retail `1.0.2.1` (`0x15b4dd8..0x15b4e09`) Part A2 boolean
/// `dil = (*(u64*)(p + 0x248) != 0) && (*(u32*)(p + 0x8) != 0)` from the
/// lighting-state pointer cell at `base + 0x08FD_C570`. Returns `None` when the
/// pointer is null (lighting state not live), in which case 4-way must not be
/// injected and the frame falls back to 3-way.
///
/// Taken on the Render thread before the 4-way fan-out (`#125`): A2 can run
/// before A1 and concurrently with the title mutating this object, so it must
/// not read it from the worker. Ported from larp-more-better
/// (GPL-3.0-or-later) `lighting_dil_snapshot`.
#[inline]
unsafe fn lighting_dil_snapshot(ptr_slot: *const usize) -> Option<bool> {
    // SAFETY: caller guarantees `ptr_slot` points to the readable `0x08fd_c570`
    // pointer cell (or a test fixture with the same layout); the title
    // initializes the object before it queues lighting and tears it down after
    // the render phases drain. These are aligned retail fields.
    unsafe {
        let p = ptr_slot.read_volatile();
        if p == 0 {
            return None;
        }
        let shadow_state = ((p + 0x248) as *const u64).read_volatile();
        let lights = ((p + 0x008) as *const u32).read_volatile();
        Some(shadow_state != 0 && lights != 0)
    }
}

/// Matches retail `0x4addf0` (`EndRenderTargets`): clears `gctx + 0x1237c`
/// from 1 to 0 when active so P11 Part A does not leak an open render-target
/// state flag on its worker context when jumping to epilog at Marker `0x6d`.
#[inline]
unsafe fn clear_p11_rt_active_flag(gctx: usize) {
    if gctx == 0 {
        return;
    }
    // SAFETY: caller passes a live worker `gctx` (or test buffer >= `0x1237d`).
    unsafe {
        let flag = (gctx + 0x1237C) as *mut u8;
        if flag.read() == 1 {
            flag.write(0);
        }
    }
}

/// Called by `larp_light_at_3f` (`0x15b4b71`). For Part A2 (`role == 4`),
/// Part B (`role == 2`), or Part C (`role == 3`), binds the pure per-thread
/// `gctx` deferred lighting globals (zero draws), writes the exact `rdi`
/// value the target block expects to `out_rdi`, and returns the target jump address.
extern "C" fn on_light_at_3f(this_ptr: usize, out_rdi: *mut usize) -> usize {
    let role = TLS_LIGHT_ROLE.with(Cell::get);
    if role != 2 && role != 3 && role != 4 {
        return 0;
    }
    let base = LPT_BASE.load(Ordering::Relaxed);
    // SAFETY: called on Part A2/B/C's subrender worker after Prolog initialized TLS
    // and `gctx`; these helpers are verified pure per-thread `gctx` bindings
    // with zero draws and zero shared global writes.
    unsafe {
        let tls = read_tls_base();
        let gctx = *((tls + 0x12A8) as *const usize);
        // Depth copy (`0x11018c0`) is executed by Part A1 on GPU before Part A2/B/C submits.
        *((tls + 0x973) as *mut u8) = 1;
        *((tls + 0x974) as *mut u32) = 0;
        if role != 4 {
            // Stochastic RT Reflections per-thread TLS state set by Part A2 (`0x15b5723` ->
            // `0x358f5a0(0)` and `0x15b5728` -> `0x3598ef0`) and read by Part B & C.
            *((tls + 0x9A0) as *mut u32) = 0;
            *((tls + 0x9A4) as *mut u8) = 1;
            *((tls + 0x9A5) as *mut u8) = 0;
        }

        let bind_gbuffers: extern "system" fn(usize) = std::mem::transmute(base + 0x050D_0D10);
        if gctx != 0 {
            bind_gbuffers(gctx);
            bind_static_cbv(base, gctx, 0x0876_A790, 0x0876_A750);
            bind_static_cbv(base, gctx, 0x0876_F2E0, 0x0876_F2A0);
        }
        if role != 4 {
            let bind_depth_srv: extern "system" fn() = std::mem::transmute(base + 0x050C_CB70);
            let bind_cbv_1: extern "system" fn() = std::mem::transmute(base + 0x001D_9C50);
            let bind_cbv_2: extern "system" fn() = std::mem::transmute(base + 0x001D_9CF0);
            let bind_gi_cbv: extern "system" fn() = std::mem::transmute(base + 0x0357_4440);
            bind_depth_srv();
            bind_cbv_1();
            bind_cbv_2();
            bind_gi_cbv();
        }
        // Part A2 (`0x15b5120..0x15b59ea`) tests `dil` computed in Part A1
        // (`0x15b4dd8..0x15b4e09`) three times before `0x15b59ed: mov rdi, rbx`.
        // Part B and Part C sit after `0x15b59ed` and expect `rdi == rbx` (`this_ptr`).
        // A2's value is the Render thread's pre-fan-out snapshot (`#125`).
        let target_rdi = if role == 4 {
            usize::from(PART_A2_DIL.load(Ordering::Acquire))
        } else {
            this_ptr
        };
        out_rdi.write(target_rdi);
    }
    match role {
        4 => base + 0x015B_5120,
        3 => base + 0x015B_63AB,
        _ => base + 0x015B_5C3C,
    }
}

/// Called by `larp_light_at_5120` (`0x15b5120: call 0x50ccb70`, right after
/// depth copy + `UnlockRT(0x4fa7ab0)`, at exact RT-depth=0, crossing=0).
/// In 4-way split mode, Part A1 (`role == 1`) jumps directly to Epilog.
extern "C" fn on_light_at_5120() -> usize {
    if TLS_LIGHT_TIER.with(Cell::get) != 4 {
        return 0;
    }
    if TLS_LIGHT_ROLE.with(Cell::get) == 1 {
        // The exec wrapper releases C after the epilog has returned.
        return LPT_BASE.load(Ordering::Relaxed) + 0x015B_6D84;
    }
    0
}

/// Called by `larp_light_at_49` (`0x15b5c66`). For Part A (`role == 1` in 2/3-way)
/// or Part A2 (`role == 4` in 4-way), signals `PART_A_DONE` and returns Epilog.
extern "C" fn on_light_at_49() -> usize {
    let role = TLS_LIGHT_ROLE.with(Cell::get);
    if role != 1 && role != 4 {
        return 0;
    }
    light_signal_part_a_done();
    LPT_BASE.load(Ordering::Relaxed) + 0x015B_6D84
}

/// Called by `larp_p11_at_58` (`0x1258b62: call 0x369a50`, Marker `0x58`).
/// For P11 Part B (`role == 2`), binds the per-worker viewport (`0x5003ee0`)
/// and depth/color global (`0x50cc3c0(0)`), then jumps to `0x12590b2` (`0x6d`).
extern "C" fn on_p11_at_58(this_ptr: usize) -> usize {
    if TLS_P11_ROLE.with(Cell::get) != 2 {
        return 0;
    }
    let base = LPT_BASE.load(Ordering::Relaxed);
    // SAFETY: called on P11 Part B's worker after Prolog set `r15 = tls+0x12a8`,
    // `rsi = gctx`, `rdi = this_ptr`. Replays the exact per-worker viewport and
    // global binding active at `0x12590b2`.
    unsafe {
        let tls = read_tls_base();
        let gctx = *((tls + 0x12A8) as *const usize);
        let worker_idx = *((tls + 0x1294) as *const u8) as usize;
        let vp_ptr = this_ptr + 0x7C0 + worker_idx * 0x730;
        let set_vp: extern "system" fn(usize) = std::mem::transmute(base + 0x0500_3EE0);
        let bind_g0: extern "system" fn(u32) = std::mem::transmute(base + 0x050C_C3C0);
        let bind_gbuffers: extern "system" fn(usize) = std::mem::transmute(base + 0x050D_0D10);
        let bind_depth_srv: extern "system" fn() = std::mem::transmute(base + 0x050C_CB70);
        let bind_cbv_1: extern "system" fn() = std::mem::transmute(base + 0x001D_9C50);
        let bind_cbv_2: extern "system" fn() = std::mem::transmute(base + 0x001D_9CF0);
        let bind_gi_cbv: extern "system" fn() = std::mem::transmute(base + 0x0357_4440);
        if gctx != 0 {
            bind_gbuffers(gctx);
            bind_static_cbv(base, gctx, 0x0876_A790, 0x0876_A750);
            bind_static_cbv(base, gctx, 0x0876_F2E0, 0x0876_F2A0);
        }
        set_vp(vp_ptr);
        bind_g0(0);
        bind_depth_srv();
        bind_cbv_1();
        bind_cbv_2();
        bind_gi_cbv();
        if gctx != 0 {
            let scene_uav: extern "system" fn() -> usize = std::mem::transmute(base + 0x0542_5710);
            let track: TrackScene = std::mem::transmute(base + 0x04DB_CE00);
            let limit = *((base + 0x0A94_3AB8) as *const u16);
            p11_track_scene_uav(gctx, scene_uav(), limit, track);
        }
    }
    base + 0x0125_90B2
}

type TrackScene = extern "system" fn(usize, u8, usize, *const u8, u16);

/// The sky dispatch at 0x1185f13 writes scene colour without tracking it.
/// Its preceding UAV request (0x93d998) ends up on A's list. Repeat the
/// title's request at 0x1259248 on B so the list fixup cannot move the
/// later UAV-to-RT transition ahead of the sky. Adapted from VODKA v0.8.0,
/// GPL-3.0-or-later (Phase 11 Part B).
///
/// # Safety
/// B's list is open, gctx is its context, and view is null or the live
/// scene UAV. The byte-checked tracker consumes the range during this call.
unsafe fn p11_track_scene_uav(gctx: usize, view: usize, limit: u16, track: TrackScene) {
    if view == 0 {
        return;
    }
    // SAFETY: the view, texture and context layouts are checked at
    // 0x1259248..0x1259295 before the Phase 11 hooks can be installed.
    unsafe {
        let tex = *((view + 8) as *const usize);
        if tex == 0 || (*((tex + 0x12) as *const u16)).wrapping_sub(1) >= limit {
            return;
        }
        let mut range = 0u64;
        let bytes = (&raw mut range).cast::<u8>();
        std::ptr::copy_nonoverlapping((view + 0x12) as *const u8, bytes, 6);
        *((gctx + 0x121A4) as *mut u8) = 1;
        track(gctx, 1, tex, bytes, 0x105);
    }
}

/// Called by `larp_p11_at_6d` (`0x12590ba: call 0x369a50`, Marker `0x6d`).
/// For P11 Part A (`role == 1`), closes the render-target active flag set at
/// `0x1258f70` (`EndRenderTargets`, `0x4addf0`), then resumes at the
/// `0x200f610` call before the epilog ([`P11_CLEANUP`]): it flushes the
/// worker batch and clears the viewport and TLS state (`0x12b8`, `0x972`)
/// even when B runs on another worker. Adapted from VODKA v0.8.0,
/// GPL-3.0-or-later.
extern "C" fn on_p11_at_6d() -> usize {
    if TLS_P11_ROLE.with(Cell::get) == 1 {
        // SAFETY: P11 Part A runs on a subrender worker with live TLS and `gctx`.
        unsafe {
            let tls = read_tls_base();
            let gctx = *((tls + 0x12A8) as *const usize);
            clear_p11_rt_active_flag(gctx);
        }
        return LPT_BASE.load(Ordering::Relaxed) + P11_CLEANUP;
    }
    0
}

/// Called by `larp_light_at_63b4` (`0x15b63b4: call 0x52d22e0`, right before
/// `LockRT(1)` + `Marker 0x4e..0x53`, at exact RT-depth=0).
/// - In 3/4-way split mode, Part B (`role == 2`) signals `PART_B_DONE` and jumps
///   directly to Epilog (`0x15b6d84`).
/// - Part C (`role == 3`) waits for A1 in four-way and the configured sync point before calling
///   `0x52d22e0` (`LockRT(1)`) and executing `0x4e..0x53`.
extern "C" fn on_light_at_63b4() -> usize {
    let tier = TLS_LIGHT_TIER.with(Cell::get);
    if tier < 3 {
        return 0;
    }
    let role = TLS_LIGHT_ROLE.with(Cell::get);
    if role == 2 {
        light_signal_part_b_done();
        return LPT_BASE.load(Ordering::Relaxed) + 0x015B_6D84;
    }
    if role == 3 {
        let mode = lighting_3way_sync();
        light_wait_part_c(mode, (tier == 4).then_some(std::time::Duration::from_secs(1)));
        // A/A2 owns the mirror globals until the handoff. A timeout or
        // stale waiter must not read them while setup is still in progress.
        if part_c_mirrors_ready(mode) {
            let base = LPT_BASE.load(Ordering::Relaxed);
            let exact = mirror_weights_for_worker();
            // SAFETY: Part C's prolog installed this worker's TLS and gctx.
            unsafe {
                let gctx = *((read_tls_base() + 0x12A8) as *const usize);
                if gctx != 0 {
                    if let Some(weights) = exact {
                        bind_mirror_weights(weights);
                    }
                    rebind_deferred_mirror_cbvs(base, gctx, exact.map(|w| w.id));
                }
            }
        }
    }
    0
}

/// Replaces `0x15b58ae: call 0x369a50` (`Marker 0x47`). Part A / A2 signals `PAST_46`.
extern "system" fn light_at_47(ctx: usize, marker_id: u32) -> u64 {
    let role = TLS_LIGHT_ROLE.with(Cell::get);
    if role == 1 || role == 4 {
        light_signal_past_46();
    }
    // SAFETY: `LIGHT_MARKER_TARGET` points to `base + 0x0036_9A50`.
    let f: extern "system" fn(usize, u32) -> u64 = unsafe { std::mem::transmute(LIGHT_MARKER_TARGET.load(Ordering::Relaxed)) };
    f(ctx, marker_id)
}

/// Replaces `0x15b5c14: call 0x369a50` (`Marker 0x48`). Part A / A2 signals `PAST_47`.
extern "system" fn light_at_48(ctx: usize, marker_id: u32) -> u64 {
    let role = TLS_LIGHT_ROLE.with(Cell::get);
    if role == 1 || role == 4 {
        light_signal_past_47();
    }
    // SAFETY: `LIGHT_MARKER_TARGET` points to `base + 0x0036_9A50`.
    let f: extern "system" fn(usize, u32) -> u64 = unsafe { std::mem::transmute(LIGHT_MARKER_TARGET.load(Ordering::Relaxed)) };
    f(ctx, marker_id)
}

// Adapted from VODKA v0.8.0, GPL-3.0-or-later (#3543).
// The mirror setup at 0x15b5532 uploads the temporal filter weights to
// A's (four-way: A2's) context. The resolve at 0x15b621b runs on B.
// Carry just the constants across the existing past-46 handoff. The upload
// allocation and descriptor belong to their worker and cannot be shared.
const MIRROR_BYTES: usize = 48;
type UploadConstants = extern "system" fn(usize, u32, *const u8, usize) -> usize;
type NotifyConstants = extern "system" fn(usize, u32, usize);

#[derive(Clone, Copy)]
struct MirrorWeights {
    epoch: u64,
    id: u32,
    bytes: [u8; MIRROR_BYTES],
}

static MIRROR_WEIGHTS: Mutex<Option<MirrorWeights>> = Mutex::new(None);

impl MirrorWeights {
    fn capture(role: u8, epoch: u64, id: u32, data: &[u8]) -> Option<Self> {
        // Same global CBV array as bind_static_cbv. Only A/A2 run this setup.
        if !matches!(role, 1 | 4) || id == 0 || (id >> 2) >= (0x70C0 - 0x5540) / 8 {
            return None;
        }
        Some(Self { epoch, id, bytes: data.try_into().ok()? })
    }

    fn for_epoch(snapshot: Option<Self>, epoch: u64) -> Option<Self> {
        snapshot.filter(|w| w.epoch == epoch)
    }

    /// SAFETY: gctx is the consuming worker's active context. The two functions must implement
    /// the title's upload and notification ABI checked at 0x25e851b..0x25e854a.
    unsafe fn bind(&self, gctx: usize, upload: UploadConstants, notify: NotifyConstants) {
        let slot = (self.id >> 2) as usize;
        let data = upload(gctx, self.id, self.bytes.as_ptr(), MIRROR_BYTES);
        notify(gctx, self.id, data);
        // SAFETY: same global id and context layout as the original upload.
        unsafe { ((gctx + 0x70C0 + slot * 2) as *mut u16).write(0) };
    }
}

fn record_mirror_weights(role: u8, id: u32, data: &[u8]) {
    if let Some(weights) = MirrorWeights::capture(role, TLS_LIGHT_EPOCH.with(Cell::get), id, data) {
        *MIRROR_WEIGHTS.lock().unwrap_or_else(|e| e.into_inner()) = Some(weights);
    }
}

/// Replaces `0x25e852e: call 0x4e3d460` (the mirror weights upload): a
/// split part A / A2 keeps an exact copy of the 48 bytes for B and C.
extern "system" fn light_mirror_weights(ctx: usize, id: u32, src: *const u8, len: usize) -> usize {
    let base = LPT_BASE.load(Ordering::Relaxed);
    // SAFETY: the original call and its stack source are checked before installation.
    let upload: UploadConstants = unsafe { std::mem::transmute(base + MIRROR_UPLOAD.rva) };
    let role = TLS_LIGHT_ROLE.with(Cell::get);
    if role != 0 && len == MIRROR_BYTES && !src.is_null() {
        // SAFETY: the checked caller initializes the entire block at rsp + 0x20.
        let data = unsafe { std::slice::from_raw_parts(src, len) };
        record_mirror_weights(role, id, data);
    }
    upload(ctx, id, src, len)
}

/// B and C may arrive in either order. Each uploads the same snapshot
/// into its own context after its producer wait.
fn mirror_weights_for_worker() -> Option<MirrorWeights> {
    match TLS_LIGHT_ROLE.with(Cell::get) {
        2 => light_wait_past_46(),
        3 => {} // on_light_at_63b4 already waited for Part C's producers.
        _ => return None,
    }
    let epoch = TLS_LIGHT_EPOCH.with(Cell::get);
    MirrorWeights::for_epoch(*MIRROR_WEIGHTS.lock().unwrap_or_else(|e| e.into_inner()), epoch)
}

fn bind_mirror_weights(weights: MirrorWeights) {
    let base = LPT_BASE.load(Ordering::Relaxed);
    // SAFETY: called on B or C's worker with live TLS after the producer wait.
    unsafe {
        let gctx = *((read_tls_base() + 0x12A8) as *const usize);
        if gctx != 0 {
            let upload: UploadConstants = std::mem::transmute(base + MIRROR_UPLOAD.rva);
            let notify: NotifyConstants = std::mem::transmute(base + MIRROR_NOTIFY.rva);
            weights.bind(gctx, upload, notify);
        }
    }
}

/// Replaces `0x15b6207: call 0x3298510` (`49b`). Part B waits for `PAST_46`
/// before `0x25eed00` could touch ping-pong history `0x076b9000`, and binds
/// the exact mirror filter weights A / A2 uploaded to its own context
/// (`#3543`). After `49b`, Part B rebinds the deferred mirror UAV + CBVs on
/// its own `gctx` (`#22`): `49b` leaves them bound only where Part A recorded
/// them. A CBV the exact copy already bound is not recomputed.
extern "system" fn light_at_49b(a: usize, b: usize, c: usize, d: usize) -> u64 {
    let part_b = TLS_LIGHT_ROLE.with(Cell::get) == 2;
    let exact = mirror_weights_for_worker();
    if let Some(weights) = exact {
        bind_mirror_weights(weights);
    }
    let base = LPT_BASE.load(Ordering::Relaxed);
    // SAFETY: `base + 0x0329_8510` is the byte-verified `49b` target.
    let f: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { std::mem::transmute(base + 0x0329_8510) };
    let result = f(a, b, c, d);
    if part_b {
        // SAFETY: Part B's subrender worker with live TLS and `gctx`.
        unsafe { rebind_deferred_mirror_state(base, exact.map(|w| w.id)) };
    }
    result
}

/// The global block of the reflection passes (bound through `0x52d22b0`).
pub(crate) const REFLECTION_BLOCK: usize = 0x2F;

/// `LARP_LIGHTING_REFLECTION_SYNC` (default on; `0`/`off`/`false`/`no`: Part B
/// lights the reflection rays without waiting for Part A / A2).
fn reflection_sync_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| parse_default_on(std::env::var("LARP_LIGHTING_REFLECTION_SYNC").ok().as_deref()))
}

/// This thread's bind of [`REFLECTION_BLOCK`] runs the block's setter: counted
/// for Part B, where it must not happen (`light_at_62eb`).
pub(crate) fn note_reflection_setter() {
    if TLS_LIGHT_ROLE.with(Cell::get) == 2 && lighting_prof_enabled() {
        LIGHT_PROF_REFLECTION_SETTERS.fetch_add(1, Ordering::Relaxed);
    }
}

fn light_wait_at_62eb(sync: bool) {
    if sync && TLS_LIGHT_ROLE.with(Cell::get) == 2 {
        light_wait_past_46();
    }
}

// Adapted from VODKA v0.9.0 (7de8424a4), GPL-3.0-or-later.
/// Replaces `0x15b62eb: call 0x359a320`, which lights the reflection rays (no
/// arguments, its result is not used). Part B waits for `PAST_46` first.
///
/// A frame's first bind of a global block runs the block's setter on the
/// binding thread's context, and the one of `0x2F` binds the scene's G-buffer
/// and depth there (`0x41cbc6`, `0x41cbd0`). Unsplit, that bind is Part A's
/// (`0x358f643`, from `0x15b5723`). Part B binds the block halfway through
/// this pass (`0x359519c`). Where it came first, the rest of the pass ran with
/// the views the setter had left: a reflected sky about three times too bright
/// for a frame (VODKA #5123), seen as flickering windows and glass at night.
/// The wait at `49b` does not cover it, because `0x15b61f4` jumps past that
/// call when no mirror is on the screen.
extern "system" fn light_at_62eb() -> u64 {
    let blocked = TLS_B_BLOCKED_US.with(Cell::get);
    light_wait_at_62eb(reflection_sync_enabled());
    let waited = TLS_B_BLOCKED_US.with(Cell::get).saturating_sub(blocked);
    // SAFETY: `base + 0x0359_A320` is the byte-verified target of this call.
    let f: extern "system" fn() -> u64 = unsafe { std::mem::transmute(LPT_BASE.load(Ordering::Relaxed) + 0x0359_A320) };
    let result = f();
    if TLS_LIGHT_ROLE.with(Cell::get) == 2 && lighting_prof_enabled() {
        LIGHT_PROF_REFLECTION_WAIT_US.fetch_add(waited, Ordering::Relaxed);
        if (LIGHT_PROF_REFLECTION_FRAMES.fetch_add(1, Ordering::Relaxed) + 1).is_multiple_of(120) {
            let wait_ms = LIGHT_PROF_REFLECTION_WAIT_US.swap(0, Ordering::Relaxed) as f64 / 120_000.0;
            let setters = LIGHT_PROF_REFLECTION_SETTERS.swap(0, Ordering::Relaxed);
            tracing::info!("LIGHTING_REFLECTION_PROF (120fr): partB wait={wait_ms:.3}ms, ran the block's setter {setters} times (0 is right)");
        }
    }
    result
}

/// 16-byte aligned constant-buffer payload, as the title's CBV upload expects.
#[repr(C, align(16))]
struct DeferredMirrorConstants<T>(T);

/// Mirror flags CBV (`id = *(u16*)(base + 0x0765_8A00)`): one `u32` padded to a float4.
fn deferred_mirror_flags(value: u32) -> DeferredMirrorConstants<[u32; 4]> {
    DeferredMirrorConstants([value, 0, 0, 0])
}

/// Mirror blend CBV (`id = *(u16*)(base + 0x0765_8A02)`): five weights, then
/// the two temporal decay terms `exp(-dt / tau)` and `exp(dt / (tau * -0.5))`.
/// `get_tau` is called twice, as retail does.
fn deferred_mirror_blend(
    [s0, s1, s2, s3, s6]: [f32; 5],
    dt: f32,
    mut get_tau: impl FnMut() -> f32,
    expf: impl Fn(f32) -> f32,
) -> DeferredMirrorConstants<[f32; 12]> {
    let s4 = expf(-dt / get_tau());
    let s5 = expf(dt / (get_tau() * -0.5));
    DeferredMirrorConstants([s0, s1, s2, s3, s6, 0.0, 0.0, 0.0, s4, s5, 0.0, 0.0])
}

/// Rebinds the deferred mirror UAV (`0x0202_E7D0(gctx, 0)`) and both mirror
/// CBVs onto the calling worker's `gctx` (Part B). Ported from
/// larp-more-better (GPL-3.0-or-later) `rebind_deferred_mirror_state`.
/// `exact` is a CBV id Part B already bound from A's exact bytes.
unsafe fn rebind_deferred_mirror_state(base: usize, exact: Option<u32>) {
    // SAFETY: called on a subrender worker with live TLS; the UAV binder is a
    // pure per-`gctx` binding at a byte-verified address.
    unsafe {
        let tls = read_tls_base();
        let gctx = *((tls + 0x12A8) as *const usize);
        if gctx == 0 {
            return;
        }
        let bind_uav: extern "system" fn(usize, u8) = std::mem::transmute(base + 0x0202_E7D0);
        bind_uav(gctx, 0);
        rebind_deferred_mirror_cbvs(base, gctx, exact);
    }
}

/// Uploads + binds the deferred mirror flags (`0x0765_8A00` / `0x0765_8974`)
/// and blend (`0x0765_8A02`) CBVs on `gctx`. Ported from larp-more-better
/// (GPL-3.0-or-later) `rebind_deferred_mirror_cbvs`. Skips the CBV `exact`
/// names (already bound from Part A's exact bytes, `#3543`).
unsafe fn rebind_deferred_mirror_cbvs(base: usize, gctx: usize, exact: Option<u32>) {
    // SAFETY: byte-verified retail CBV upload/notify helpers and globals; all
    // writes go to the caller's own `gctx`.
    unsafe {
        let upload_cbv: UploadConstants = std::mem::transmute(base + MIRROR_UPLOAD.rva);
        let notify_cbv: NotifyConstants = std::mem::transmute(base + MIRROR_NOTIFY.rva);
        let bind_cbv = |id: u16, data: *const u8, len: usize| {
            let dst = upload_cbv(gctx, u32::from(id), data, len);
            notify_cbv(gctx, u32::from(id), dst);
            *((gctx + 0x70C0 + usize::from(id >> 2) * 2) as *mut u16) = 0;
        };

        let id0 = *((base + 0x0765_8A00) as *const u16);
        if id0 != 0 && exact != Some(u32::from(id0)) {
            let flags = deferred_mirror_flags(*((base + 0x0765_8974) as *const u32));
            bind_cbv(id0, flags.0.as_ptr().cast(), size_of_val(&flags));
        }

        let id2 = *((base + 0x0765_8A02) as *const u16);
        if id2 != 0 && exact != Some(u32::from(id2)) {
            let get_weights: extern "system" fn() -> *const f32 = std::mem::transmute(base + 0x025E_85C0);
            let get_tau: extern "system" fn() -> f32 = std::mem::transmute(base + 0x025E_6980);
            let title_expf: extern "system" fn(f32) -> f32 = std::mem::transmute(base + 0x05F4_0780);
            let weights = get_weights().cast::<[f32; 5]>();
            let dt = *((base + 0x0A94_3794) as *const f32);
            let blend = deferred_mirror_blend(*weights, dt, || get_tau(), |x| title_expf(x));
            bind_cbv(id2, blend.0.as_ptr().cast(), size_of_val(&blend));
        }
    }
}

/// Replaces `0x15b644a: call 0x369a50` (`Marker 0x4e`). In 2-way mode, Part B
/// waits for `PART_A_DONE`; in 3/4-way mode, Part C syncs at `0x15b63b4` via
/// `LARP_LIGHTING_3WAY_SYNC` (default `past46`).
extern "system" fn light_at_4e(ctx: usize, marker_id: u32) -> u64 {
    let role = TLS_LIGHT_ROLE.with(Cell::get);
    if role == 2 || role == 3 {
        light_wait_at_4e(role);
    }
    // SAFETY: `LIGHT_MARKER_TARGET` points to `base + 0x0036_9A50`.
    let f: extern "system" fn(usize, u32) -> u64 = unsafe { std::mem::transmute(LIGHT_MARKER_TARGET.load(Ordering::Relaxed)) };
    f(ctx, marker_id)
}

unsafe extern "C" {
    fn larp_light_vp();
    fn larp_light_at_3f();
    fn larp_light_at_5120();
    fn larp_light_at_49();
    fn larp_light_at_63b4();
    fn larp_p11_at_58();
    fn larp_p11_at_6d();
}

// Adapted from VODKA v0.8.0, GPL-3.0-or-later (#3051).
// The viewport stub replaces a call. Its return address shifts the saved
// viewport from [rsp+0x98] to [rsp+0xa0]. Pass the same copy to the setter
// and to later reloads. Tail-jump so the original setter returns to the title.
std::arch::global_asm!(
    "
    .globl larp_light_vp
larp_light_vp:
    push rcx
    sub rsp, 0x20
    call {on_vp}
    add rsp, 0x20
    pop rcx
    test rax, rax
    jz 1f
    mov rcx, rax
    mov [rsp + 0xa0], rax
1:
    jmp qword ptr [rip + {set_vp_target}]
    ",
    on_vp = sym on_light_vp,
    set_vp_target = sym LIGHT_SET_VP_TARGET,
);

// The six split stubs are entered by a `jmp` written over a title `call`
// (`install_sites`, `SiteHook::Jump`), so no return address is pushed on
// either the stack or a CET shadow stack. Each stub keeps the call's
// integer and float argument registers, asks its Rust helper (a normal
// `call` that returns with `ret`) where to go, and then either jumps into
// the title (a split part's redirect: the stack is exactly as it was at the
// call site) or makes the original call itself, at the call site's stack
// pointer so the callee sees the same frame, and jumps back to the
// instruction after the patched call. Every `call` here is matched by its
// `ret`, so a shadow stack stays balanced on every path.
//
// Stack: the title's call site has rsp 16-aligned; four pushes keep it so,
// and `sub rsp, 0x60` reserves the 32-byte shadow space plus xmm0..xmm3.
std::arch::global_asm!(
    "
    .globl larp_light_at_3f
larp_light_at_3f:
    push rcx
    push rdx
    push r8
    push r9
    sub rsp, 0x70
    movups [rsp + 0x20], xmm0
    movups [rsp + 0x30], xmm1
    movups [rsp + 0x40], xmm2
    movups [rsp + 0x50], xmm3
    mov rcx, rbx
    lea rdx, [rsp + 0x60]
    call {on_3f}
    movups xmm0, [rsp + 0x20]
    movups xmm1, [rsp + 0x30]
    movups xmm2, [rsp + 0x40]
    movups xmm3, [rsp + 0x50]
    mov r10, [rsp + 0x60]
    add rsp, 0x70
    pop r9
    pop r8
    pop rdx
    pop rcx
    test rax, rax
    jnz 1f
    call qword ptr [rip + {marker_target}]
    jmp qword ptr [rip + {resume_3f}]
1:
    mov rdi, r10
    jmp rax

    .globl larp_light_at_5120
larp_light_at_5120:
    push rcx
    push rdx
    push r8
    push r9
    sub rsp, 0x60
    movups [rsp + 0x20], xmm0
    movups [rsp + 0x30], xmm1
    movups [rsp + 0x40], xmm2
    movups [rsp + 0x50], xmm3
    call {on_5120}
    movups xmm0, [rsp + 0x20]
    movups xmm1, [rsp + 0x30]
    movups xmm2, [rsp + 0x40]
    movups xmm3, [rsp + 0x50]
    add rsp, 0x60
    pop r9
    pop r8
    pop rdx
    pop rcx
    test rax, rax
    jnz 1f
    call qword ptr [rip + {target_5120}]
    jmp qword ptr [rip + {resume_5120}]
1:
    jmp rax

    .globl larp_light_at_49
larp_light_at_49:
    push rcx
    push rdx
    push r8
    push r9
    sub rsp, 0x60
    movups [rsp + 0x20], xmm0
    movups [rsp + 0x30], xmm1
    movups [rsp + 0x40], xmm2
    movups [rsp + 0x50], xmm3
    call {on_49}
    movups xmm0, [rsp + 0x20]
    movups xmm1, [rsp + 0x30]
    movups xmm2, [rsp + 0x40]
    movups xmm3, [rsp + 0x50]
    add rsp, 0x60
    pop r9
    pop r8
    pop rdx
    pop rcx
    test rax, rax
    jnz 1f
    call qword ptr [rip + {marker_target}]
    jmp qword ptr [rip + {resume_49}]
1:
    jmp rax

    .globl larp_light_at_63b4
larp_light_at_63b4:
    push rcx
    push rdx
    push r8
    push r9
    sub rsp, 0x60
    movups [rsp + 0x20], xmm0
    movups [rsp + 0x30], xmm1
    movups [rsp + 0x40], xmm2
    movups [rsp + 0x50], xmm3
    call {on_63b4}
    movups xmm0, [rsp + 0x20]
    movups xmm1, [rsp + 0x30]
    movups xmm2, [rsp + 0x40]
    movups xmm3, [rsp + 0x50]
    add rsp, 0x60
    pop r9
    pop r8
    pop rdx
    pop rcx
    test rax, rax
    jnz 1f
    call qword ptr [rip + {target_63b4}]
    jmp qword ptr [rip + {resume_63b4}]
1:
    jmp rax

    .globl larp_p11_at_58
larp_p11_at_58:
    push rcx
    push rdx
    push r8
    push r9
    sub rsp, 0x60
    movups [rsp + 0x20], xmm0
    movups [rsp + 0x30], xmm1
    movups [rsp + 0x40], xmm2
    movups [rsp + 0x50], xmm3
    mov rcx, rdi
    call {on_p11_58}
    movups xmm0, [rsp + 0x20]
    movups xmm1, [rsp + 0x30]
    movups xmm2, [rsp + 0x40]
    movups xmm3, [rsp + 0x50]
    add rsp, 0x60
    pop r9
    pop r8
    pop rdx
    pop rcx
    test rax, rax
    jnz 1f
    call qword ptr [rip + {marker_target}]
    jmp qword ptr [rip + {resume_p11_58}]
1:
    jmp rax

    .globl larp_p11_at_6d
larp_p11_at_6d:
    push rcx
    push rdx
    push r8
    push r9
    sub rsp, 0x60
    movups [rsp + 0x20], xmm0
    movups [rsp + 0x30], xmm1
    movups [rsp + 0x40], xmm2
    movups [rsp + 0x50], xmm3
    call {on_p11_6d}
    movups xmm0, [rsp + 0x20]
    movups xmm1, [rsp + 0x30]
    movups xmm2, [rsp + 0x40]
    movups xmm3, [rsp + 0x50]
    add rsp, 0x60
    pop r9
    pop r8
    pop rdx
    pop rcx
    test rax, rax
    jnz 1f
    call qword ptr [rip + {marker_target}]
    jmp qword ptr [rip + {resume_p11_6d}]
1:
    jmp rax
    ",
    on_3f = sym on_light_at_3f,
    on_5120 = sym on_light_at_5120,
    on_49 = sym on_light_at_49,
    on_63b4 = sym on_light_at_63b4,
    on_p11_58 = sym on_p11_at_58,
    on_p11_6d = sym on_p11_at_6d,
    marker_target = sym LIGHT_MARKER_TARGET,
    target_5120 = sym LIGHT_5120_TARGET,
    target_63b4 = sym LIGHT_63B4_TARGET,
    resume_3f = sym LIGHT_3F_RESUME,
    resume_5120 = sym LIGHT_5120_RESUME,
    resume_49 = sym LIGHT_49_RESUME,
    resume_63b4 = sym LIGHT_63B4_RESUME,
    resume_p11_58 = sym P11_58_RESUME,
    resume_p11_6d = sym P11_6D_RESUME,
);

/// Parses `LARP_SUBRENDER_BOOST_PRIORITY`, the priority critical-path phases
/// (see [`BoostScope`]) run at. Defaults to `above` (+1) so
/// critical recording stays ahead of background work while staying strictly
/// below Opus/DSP audio workers (`HIGHEST`, +2) and XMA/mixer (`TIME_CRITICAL`,
/// +15), and without preempting `Host::submit` / `thin` on <=16T CPUs.
/// Set `0`/`off` to disable, `highest` (+2) / `critical` (+15) on request,
/// or `all` to boost every lighting part but C at `above` (legacy scope).
fn parse_boost_priority(val: Option<&str>) -> Option<i32> {
    match val.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "false" | "none" | "normal") => None,
        Some("above" | "above_normal" | "1" | "all") => Some(THREAD_PRIORITY_ABOVE_NORMAL),
        Some("highest" | "2") => Some(THREAD_PRIORITY_HIGHEST),
        Some("critical" | "time_critical" | "15") => Some(THREAD_PRIORITY_TIME_CRITICAL),
        _ => Some(THREAD_PRIORITY_ABOVE_NORMAL),
    }
}

/// Which phases a worker boosts for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BoostScope {
    /// Only the producers the rest of the frame waits on: four-way Part A2,
    /// the 2/3-way Part A (the `PAST_46` producer when there is no A2),
    /// unsplit lighting (its whole critical path on one thread) and RT
    /// `phase=78`. Four-way A1 and Part B run at `NORMAL`, so at most two
    /// boosted subrender threads preempt `Host::submit` / `larp-list-*`.
    Producers,
    /// Every lighting part but C, plus RT `phase=78` (`LARP_SUBRENDER_BOOST_PRIORITY=all`).
    All,
}

fn parse_boost_scope(val: Option<&str>) -> BoostScope {
    match val.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("all") => BoostScope::All,
        _ => BoostScope::Producers,
    }
}

fn boost_priority() -> Option<i32> {
    boost_config().0
}

fn boost_scope() -> BoostScope {
    boost_config().1
}

fn boost_config() -> (Option<i32>, BoostScope) {
    static CONFIG: OnceLock<(Option<i32>, BoostScope)> = OnceLock::new();
    *CONFIG.get_or_init(|| {
        let val = std::env::var("LARP_SUBRENDER_BOOST_PRIORITY").ok();
        let (priority, scope) = (parse_boost_priority(val.as_deref()), parse_boost_scope(val.as_deref()));
        tracing::info!(?priority, ?scope, "perf: critical-path subrender priority boost (LARP_SUBRENDER_BOOST_PRIORITY)");
        (priority, scope)
    })
}

/// Whether a worker about to run `kind` (lighting set tier `tier`) boosts.
/// `lighting` / `rt` are `LARP_LIGHTING_BOOST` / `LARP_RT_PHASE_BOOST`.
fn boost_wanted(kind: ExecKind, tier: u8, lighting: bool, rt: bool, scope: BoostScope) -> bool {
    if kind.rt_bvh {
        return rt;
    }
    if !lighting {
        return false;
    }
    match (scope, kind.light) {
        (_, 0 | 3) => false,
        (BoostScope::All, _) => true,
        // A2, unsplit lighting, and Part A when it is the producer (no A2).
        (BoostScope::Producers, 5 | 4) => true,
        (BoostScope::Producers, 1) => tier != 4,
        (BoostScope::Producers, _) => false,
    }
}

/// The priority to restore after a boost to `target`, or `None` when no
/// boost is due: the old priority is unknown (`GetThreadPriority` failed) or
/// already at least `target` (never lowered).
fn boost_from(old: i32, target: i32) -> Option<i32> {
    (old != THREAD_PRIORITY_ERROR_RETURN && old < target).then_some(old)
}

/// Boosts the current thread to [`boost_priority`] if it runs lower, returning
/// its previous priority only when the boost took effect, so the caller
/// restores exactly what it changed.
#[inline]
fn boost_current_thread_priority() -> Option<i32> {
    #[cfg(windows)]
    // SAFETY: Win32 pseudo-handle for the calling thread.
    unsafe {
        let target = boost_priority()?;
        let h = GetCurrentThread();
        let old = boost_from(GetThreadPriority(h), target)?;
        if SetThreadPriority(h, target) != 0 {
            Some(old)
        } else {
            static FAILED: AtomicBool = AtomicBool::new(false);
            if !FAILED.swap(true, Ordering::Relaxed) {
                tracing::warn!(
                    "subrender: SetThreadPriority({target}) failed: {}; critical-path boost skipped",
                    std::io::Error::last_os_error()
                );
            }
            None
        }
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[inline]
fn restore_current_thread_priority(old: Option<i32>) {
    #[cfg(windows)]
    if let Some(old) = old {
        // SAFETY: Win32 pseudo-handle for the calling thread.
        let ok = unsafe { SetThreadPriority(GetCurrentThread(), old) } != 0;
        if !ok {
            static FAILED: AtomicBool = AtomicBool::new(false);
            if !FAILED.swap(true, Ordering::Relaxed) {
                tracing::warn!(
                    "subrender: restoring thread priority {old} failed: {}",
                    std::io::Error::last_os_error()
                );
            }
        }
    }
    #[cfg(not(windows))]
    let _ = old;
}

/// What a worker is about to run.
/// `light`: 0 = other, 1 = Part A / A1, 2 = Part B, 3 = Part C, 4 = lighting unsplit, 5 = Part A2 (4-way).
/// `p11`:   0 = other, 1 = P11 Part A, 2 = P11 Part B, 3 = P11 unsplit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ExecKind {
    light: u8,
    p11: u8,
    rt_bvh: bool,
}

/// Classifies the phase a worker is about to run: the injected parts by
/// their static address, and Part A of either split only for the exact
/// instance injected this frame (taken here, so at most once). Any other
/// instance of the same phase function runs unsplit: it neither skips its
/// second half nor signals the split's waiters.
fn classify_exec_phase(phase: usize, fn_rva: usize, pid: u32) -> ExecKind {
    let mut kind = ExecKind::default();
    if phase == PART_A2_PHASE.addr() {
        kind.light = 5;
    } else if phase == PART_B_PHASE.addr() {
        kind.light = 2;
    } else if phase == PART_C_PHASE.addr() {
        kind.light = 3;
    } else if phase == P11_B_PHASE.addr() {
        kind.p11 = 2;
    } else if take_split_source(&LIGHT_SRC_PHASE, phase) {
        kind.light = 1;
    } else if take_split_source(&P11_SRC_PHASE, phase) {
        kind.p11 = 1;
    } else if fn_rva == 0x015B_4AA0 {
        kind.light = 4;
    } else if fn_rva == 0x0125_8AD0 {
        kind.p11 = 3;
    } else if pid == 0x4E && fn_rva == 0x0093_CD10 {
        kind.rt_bvh = true;
    }
    kind
}

/// The `LIGHT_IN_FLIGHT` / `P11_IN_FLIGHT` bit of a split part (0 if none).
fn split_part_bits(kind: ExecKind) -> (u32, u32) {
    let light = match kind.light {
        1 => LIGHT_PART_A,
        2 => LIGHT_PART_B,
        3 => LIGHT_PART_C,
        5 => LIGHT_PART_A2,
        _ => 0,
    };
    let p11 = match kind.p11 {
        1 => P11_PART_A,
        2 => P11_PART_B,
        _ => 0,
    };
    (light, p11)
}

/// Replaces `0x43c430f: call 0x43c4370` in the subrender worker loop so the
/// critical-path producers (`Part A2`, or Part A without A2, and RT BVH
/// `phase=78`; every part but C with `LARP_SUBRENDER_BOOST_PRIORITY=all`)
/// run at the boost priority (`THREAD_PRIORITY_ABOVE_NORMAL` by default), track
/// split roles / profiling cleanly, release each split part's in-flight bit
/// after its last signal, and feed the live dynamic EMA LPT table.
extern "system" fn lpt_exec_task(task: usize, gctx: usize, async_ctx: usize) -> u64 {
    let base = LPT_BASE.load(Ordering::Relaxed);
    let mut kind = ExecKind::default();
    let mut ema_slot: Option<usize> = None;
    if task != 0 && base != 0 {
        // SAFETY: `task` is a live record in `[0x9c3be60..]`; `[task]` is the phase object.
        unsafe {
            let phase = (task as *const usize).read();
            if phase != 0 {
                let fn_ptr = ((phase + 0x08) as *const usize).read();
                let pid = ((phase + 0x1C) as *const u32).read();
                let fn_rva = fn_ptr.wrapping_sub(base);
                kind = classify_exec_phase(phase, fn_rva, pid);
                if matches!(lpt_mode(), LptMode::Dynamic | LptMode::All) {
                    let seed = match (kind.light, kind.p11) {
                        (1, _) => PhaseSeedKind::LightA,
                        (2, _) => PhaseSeedKind::LightB,
                        (3, _) => PhaseSeedKind::LightC,
                        (5, _) => PhaseSeedKind::LightA2,
                        (_, 1) => PhaseSeedKind::P11A,
                        (_, 2) => PhaseSeedKind::P11B,
                        _ => PhaseSeedKind::Normal,
                    };
                    ema_slot = Some(lpt_ema_slot(seed, fn_rva, pid));
                }
            }
        }
    }
    let (light_kind, p11_kind, is_rt_bvh) = (kind.light, kind.p11, kind.rt_bvh);
    let (light_part, p11_part) = split_part_bits(kind);
    let is_lighting = light_kind != 0;
    // The tier of the set this part belongs to, fixed when the set was injected.
    let tier = if light_part != 0 { LIGHT_TIER.load(Ordering::Acquire) } else { 0 };
    let is_4way = tier == 4;
    let wants_boost = (is_rt_bvh || is_lighting)
        && boost_wanted(
            kind,
            tier,
            is_lighting && lighting_boost_enabled(),
            is_rt_bvh && rt_phase_boost_enabled(),
            boost_scope(),
        );
    let prev_prio = if wants_boost {
        boost_current_thread_priority()
    } else {
        None
    };

    if is_lighting {
        let tls_role = match light_kind {
            1 => 1,
            2 => 2,
            3 => 3,
            5 => 4,
            _ => 0,
        };
        TLS_LIGHT_ROLE.with(|c| c.set(tls_role));
        TLS_LIGHT_TIER.with(|c| c.set(tier));
        TLS_LIGHT_EPOCH.with(|c| c.set(SPLIT_EPOCH.load(Ordering::Acquire)));
        if light_kind == 1 && is_4way {
            light_claim_part_a1();
        }
    } else if p11_kind != 0 {
        if p11_kind == 1 {
            // `subrender_exec_task` runs right after `0x43c42f1` cleared `dep_sem`.
            p11_signal_ready();
        } else if p11_kind == 2 {
            p11_wait_ready();
        }
        let p11_role = if p11_kind == 1 || p11_kind == 2 { p11_kind } else { 0 };
        TLS_P11_ROLE.with(|c| c.set(p11_role));
    }

    let t0 = if ema_slot.is_some() || ((is_lighting || p11_kind != 0) && lighting_prof_enabled()) {
        light_prof_now_us()
    } else {
        0
    };

    if light_kind == 2 {
        TLS_B_BLOCKED_US.with(|wait| wait.set(0));
    } else if light_kind == 3 {
        TLS_C_BLOCKED_US.with(|wait| wait.set(0));
    }

    // SAFETY: `base + 0x43c4370` is `subrender_exec_task`.
    let exec: extern "system" fn(usize, usize, usize) -> u64 = unsafe { std::mem::transmute(base + 0x43C_4370) };
    let res = exec(task, gctx, async_ctx);

    let dt = if t0 != 0 { light_prof_now_us().saturating_sub(t0) } else { 0 };
    if let Some(slot) = ema_slot {
        // Exclude condvar sync wait from LPT's work-duration EMA; otherwise a
        // waiting Part B or Part C looks heavier than Part A2 and gets hoisted
        // ahead of its producer in a self-reinforcing convoy.
        let blocked = match light_kind {
            2 => TLS_B_BLOCKED_US.with(Cell::get),
            3 => TLS_C_BLOCKED_US.with(Cell::get),
            _ => 0,
        };
        let elapsed = dt.saturating_sub(blocked);
        lpt_ema_update(slot, elapsed.min(u64::from(u32::MAX)) as u32);
    }

    if is_lighting {
        // Release waiters even when a task returned without reaching its marker.
        if light_kind == 1 && is_4way {
            light_signal_part_a1_done();
        } else if light_kind == 1 || light_kind == 5 {
            light_signal_part_a_done();
        } else if light_kind == 2 {
            light_signal_part_b_done();
        }
        TLS_LIGHT_ROLE.with(|c| c.set(0));
        TLS_LIGHT_TIER.with(|c| c.set(0));
        if light_part != 0 {
            // Last: every signal of this part is out, so the next frame may
            // reuse the static phases and reset the sync state.
            release_split_part(&LIGHT_IN_FLIGHT, light_part);
        }

        if lighting_prof_enabled() && dt >= 1000 {
            if light_kind == 5 {
                LIGHT_PROF_A2_US.fetch_add(dt, Ordering::Relaxed);
            } else if light_kind == 2 {
                LIGHT_PROF_B_US.fetch_add(dt, Ordering::Relaxed);
            } else if light_kind == 3 {
                LIGHT_PROF_C_US.fetch_add(dt, Ordering::Relaxed);
            } else {
                LIGHT_PROF_A_US.fetch_add(dt, Ordering::Relaxed);
                let fr = LIGHT_PROF_FRAMES.fetch_add(1, Ordering::Relaxed) + 1;
                if fr % 120 == 0 {
                    let a_ms = LIGHT_PROF_A_US.swap(0, Ordering::Relaxed) as f64 / 120_000.0;
                    let a2_ms = LIGHT_PROF_A2_US.swap(0, Ordering::Relaxed) as f64 / 120_000.0;
                    let b_ms = LIGHT_PROF_B_US.swap(0, Ordering::Relaxed) as f64 / 120_000.0;
                    let c_ms = LIGHT_PROF_C_US.swap(0, Ordering::Relaxed) as f64 / 120_000.0;
                    let wb_ms = LIGHT_PROF_B_WAIT_US.swap(0, Ordering::Relaxed) as f64 / 120_000.0;
                    let wc_ms = LIGHT_PROF_C_WAIT_US.swap(0, Ordering::Relaxed) as f64 / 120_000.0;
                    tracing::info!(
                        "LIGHTING_SPLIT_PROF (120fr): partA1={a_ms:.2}ms partA2={a2_ms:.2}ms partB={b_ms:.2}ms(wait={wb_ms:.2}ms) partC={c_ms:.2}ms(wait4e={wc_ms:.2}ms)"
                    );
                }
            }
        }
    } else if p11_kind != 0 {
        TLS_P11_ROLE.with(|c| c.set(0));
        if p11_part != 0 {
            release_split_part(&P11_IN_FLIGHT, p11_part);
        }
        if lighting_prof_enabled() && dt >= 500 {
            if p11_kind == 2 {
                P11_PROF_B_US.fetch_add(dt, Ordering::Relaxed);
            } else {
                P11_PROF_A_US.fetch_add(dt, Ordering::Relaxed);
                let fr = P11_PROF_FRAMES.fetch_add(1, Ordering::Relaxed) + 1;
                if fr % 120 == 0 {
                    let a_ms = P11_PROF_A_US.swap(0, Ordering::Relaxed) as f64 / 120_000.0;
                    let b_ms = P11_PROF_B_US.swap(0, Ordering::Relaxed) as f64 / 120_000.0;
                    tracing::info!("P11_SPLIT_PROF (120fr): p11A={a_ms:.2}ms p11B={b_ms:.2}ms");
                }
            }
        }
    }
    restore_current_thread_priority(prev_prio);
    if TLS_DYN_HOISTED.with(|c| c.replace(false)) {
        release_credit(&ACTIVE_DYN_HOISTED.0);
    }
    res
}

/// Installs the Dynamic LPT scheduler, 4-way Lighting split, P11 split, and
/// RT P78 / Lighting priority boost on retail `1.0.2.1`. Every feature group
/// pre-verifies all its byte signatures before patching any site and fails
/// closed cleanly on any mismatch.
fn install_lpt_scheduler(blake3_hex: &str, s: &Subrender, base: usize, threads: usize) {
    if !is_retail_1_0_2_1(blake3_hex, s.run_phases) {
        tracing::info!("subrender LPT/splits: skipping (build is not byte-verified retail 1.0.2.1)");
        return;
    }
    let mode = lpt_mode();
    let want_lpt = mode != LptMode::Off;
    let want_light_split = lighting_split_enabled();
    let want_p11_split = p11_split_enabled();
    let want_light_boost = lighting_boost_enabled();
    let want_rt_boost = rt_phase_boost_enabled();
    let want_exec = want_lpt || want_light_split || want_p11_split || want_light_boost || want_rt_boost || lighting_prof_enabled();
    if !want_exec {
        tracing::info!("subrender LPT/splits: all features disabled by environment");
        return;
    }

    LPT_THREADS.store(threads as u32, Ordering::Relaxed);
    LPT_BASE.store(base, Ordering::Release);
    let tls_ok = match larp_loader::title_tls_index() {
        Some(tls_idx) => {
            TITLE_TLS_INDEX.store(tls_idx as usize, Ordering::Release);
            true
        }
        None => false,
    };
    LIGHT_MARKER_TARGET.store(base + 0x0036_9A50, Ordering::Release);
    LIGHT_SET_VP_TARGET.store(base + 0x0500_3EE0, Ordering::Release);
    LIGHT_5120_TARGET.store(base + 0x050C_CB70, Ordering::Release);
    LIGHT_63B4_TARGET.store(base + 0x052D_22E0, Ordering::Release);
    LIGHT_3F_RESUME.store(base + SITE_LIGHT_3F.rva + 5, Ordering::Release);
    LIGHT_5120_RESUME.store(base + SITE_LIGHT_5120.rva + 5, Ordering::Release);
    LIGHT_49_RESUME.store(base + SITE_LIGHT_49.rva + 5, Ordering::Release);
    LIGHT_63B4_RESUME.store(base + SITE_LIGHT_63B4.rva + 5, Ordering::Release);
    P11_58_RESUME.store(base + SITE_P11_58.rva + 5, Ordering::Release);
    P11_6D_RESUME.store(base + SITE_P11_6D.rva + 5, Ordering::Release);

    let call = |f: usize| SiteHook::Call(f);
    let jump = |f: usize| SiteHook::Jump(f);

    // SAFETY: image is retail `1.0.2.1` mapped at `base`, before any title thread runs.
    // Every group pre-verifies all expected bytes before patching any site and
    // is placed whole or not at all (`install_sites`).
    unsafe {
        // 1. Exec wrapper (feeds live EMA, thread priority boosts, and split TLS roles).
        let exec_ok = match install_sites(base, &[(SITE_EXEC, call(lpt_exec_task as *const () as usize))]) {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("subrender LPT: exec hook not placed, disabling LPT/boosts/splits: {e}");
                false
            }
        };

        // 2. Wave-level LPT reordering + dynamic ready-aware worker pop. The
        //    credits hoisted tasks take are released by the exec wrapper, so
        //    without it no wave hook goes in.
        let mut lpt_wave_ok = false;
        if want_lpt && exec_ok {
            match install_sites(
                base,
                &[
                    (SITE_LOCK, call(lpt_lock_and_wake as *const () as usize)),
                    (SITE_WAKE, call(lpt_defer_wake as *const () as usize)),
                ],
            ) {
                Ok(()) => lpt_wave_ok = true,
                Err(e) => tracing::warn!("subrender LPT: wave hooks not placed, falling back to FIFO: {e}"),
            }
        } else if want_lpt {
            tracing::warn!("subrender LPT: exec hook missing, wave hooks not placed (FIFO)");
        }

        // The sentinel byte check includes SITE_UNLOCK. Verify before
        // installing Tequila's unlock hooks, which remain the fallback.
        if lpt_wave_ok && subrender_defer_wake_enabled() {
            let placed = verify_byte_checks(base, &DEFER_WAKE_CHECKS)
                .and_then(|()| install_sites(base, &[(SITE_WAVE_WAIT, call(lpt_wave_wait as *const () as usize))]));
            match placed {
                Ok(()) => {
                    DEFER_WAKE_READY.store(true, Ordering::Release);
                    tracing::info!("subrender wake: a wave's workers wake after its sentinels (LARP_SUBRENDER_DEFER_WAKE)");
                }
                Err(e) => tracing::warn!("subrender wake: not deferred, using first-sentinel wakes: {e}"),
            }
        } else if subrender_defer_wake_enabled() {
            tracing::warn!("subrender wake: wave hooks missing, workers wake as the title wakes them");
        }

        if lpt_wave_ok {
            match install_sites(base, &[(SITE_POP_LOCK, call(lpt_worker_lock_and_pick as *const () as usize))]) {
                Ok(()) => CREDIT_HOOKS_READY.store(true, Ordering::Release),
                Err(e) => tracing::warn!("subrender LPT: worker pop-lock hook not placed: {e}"),
            }
            if unlock_wake_enabled() {
                // Both unlocks or neither: a wave whose wakes wait for an
                // unhooked unlock would only be woken at the frame's end.
                let unlock = lpt_unlock_and_wake as *const () as usize;
                match install_sites(base, &[(SITE_UNLOCK, call(unlock)), (SITE_UNLOCK_FULL, call(unlock))]) {
                    Ok(()) => {
                        UNLOCK_WAKE_READY.store(true, Ordering::Release);
                        tracing::info!("subrender LPT: first-sentinel wakes fire after queue_mutex unlock (LARP_SUBRENDER_UNLOCK_WAKE=1)");
                    }
                    Err(e) => tracing::warn!("subrender LPT: unlock hooks not placed ({e}); first-sentinel wakes stay under queue_mutex"),
                }
            } else {
                tracing::info!("subrender LPT: first-sentinel wakes fire under queue_mutex (LARP_SUBRENDER_UNLOCK_WAKE=0)");
            }
        }

        // 3. Phase splitting prerequisites: `run_phases` detour, `lpt_exec_task`
        //    hook, known title TLS index, and byte-verified `safe_free_phase`.
        let splits_eligible = exec_ok && tls_ok && RUN_PHASES.load(Ordering::Acquire) != 0;
        let free_ok = if splits_eligible && (want_light_split || want_p11_split) {
            match verify_byte_checks(base, &FREE_PHASE_CHECKS) {
                Ok(()) => match larp_loader::detour(
                    base + FREE_PHASE_RVA,
                    &FREE_PHASE_ENTRY,
                    &[],
                    safe_free_phase as *const () as usize,
                    &ORIG_FREE_PHASE,
                ) {
                    Ok(()) => true,
                    Err(e) => {
                        tracing::warn!("subrender splits: safe_free_phase detour failed, splits disabled: {e}");
                        false
                    }
                },
                Err(e) => {
                    tracing::warn!("subrender splits: free_phase signature check failed, splits disabled: {e}");
                    false
                }
            }
        } else {
            false
        };

        // 4. Lighting split (2-way -> 3-way -> 4-way). Each tier is verified
        //    and placed whole or not at all; a later tier failing leaves the
        //    earlier, complete tiers in use. The split stubs are entered by
        //    `jmp` (CET shadow-stack balanced, see the stubs' comment).
        if free_ok && want_light_split {
            let two_way = verify_byte_checks(base, &LIGHT_2WAY_TARGET_CHECKS)
                .and_then(|()| verify_tls_load_check(base, &LIGHT_49_TARGET_CHECK))
                .and_then(|()| {
                    install_sites(
                        base,
                        &[
                            (SITE_LIGHT_VP, call(larp_light_vp as *const () as usize)),
                            (SITE_LIGHT_3F, jump(larp_light_at_3f as *const () as usize)),
                            (SITE_MIRROR_WEIGHTS, call(light_mirror_weights as *const () as usize)),
                            (SITE_LIGHT_47, call(light_at_47 as *const () as usize)),
                            (SITE_LIGHT_49, jump(larp_light_at_49 as *const () as usize)),
                            (SITE_LIGHT_49B, call(light_at_49b as *const () as usize)),
                            (SITE_LIGHT_62EB, call(light_at_62eb as *const () as usize)),
                            (SITE_LIGHT_4E, call(light_at_4e as *const () as usize)),
                        ],
                    )
                });
            match two_way {
                Ok(()) => {
                    SPLIT_INSTALLED.store(true, Ordering::Release);
                    let mut three_way_ok = false;
                    let mut four_way_ok = false;
                    if lighting_split_3way_enabled() {
                        let three_way = verify_byte_checks(base, &LIGHT_3WAY_TARGET_CHECKS).and_then(|()| {
                            install_sites(
                                base,
                                &[
                                    (SITE_LIGHT_48, call(light_at_48 as *const () as usize)),
                                    (SITE_LIGHT_63B4, jump(larp_light_at_63b4 as *const () as usize)),
                                ],
                            )
                        });
                        match three_way {
                            Ok(()) => {
                                SPLIT_3WAY_INSTALLED.store(true, Ordering::Release);
                                three_way_ok = true;
                            }
                            Err(e) => tracing::warn!("lighting split: 3-way not placed ({e}); falling back to 2-way"),
                        }
                    }
                    if three_way_ok && lighting_split_4way_enabled() {
                        let four_way = verify_byte_checks(base, &LIGHT_4WAY_TARGET_CHECKS).and_then(|()| {
                            install_sites(base, &[(SITE_LIGHT_5120, jump(larp_light_at_5120 as *const () as usize))])
                        });
                        match four_way {
                            Ok(()) => {
                                SPLIT_4WAY_INSTALLED.store(true, Ordering::Release);
                                four_way_ok = true;
                            }
                            Err(e) => tracing::warn!("lighting split: 4-way not placed ({e}); falling back to 3-way"),
                        }
                    }
                    tracing::info!(
                        "lighting split: installed (3-way={three_way_ok} 4-way={four_way_ok} sync={:?} reflection_sync={}: A1=0x3e..0x15b511b, A2=0x15b5120..0x48, B=0x49..0x4b, C=0x15b63ab..0x53)",
                        lighting_3way_sync(),
                        reflection_sync_enabled(),
                    );
                }
                Err(e) => tracing::warn!("lighting split: not placed, falling back to unsplit: {e}"),
            }
        }

        // 5. Phase 11 split (verified and placed whole or not at all).
        if free_ok && want_p11_split {
            let p11 = verify_byte_checks(base, &P11_TARGET_CHECKS).and_then(|()| {
                install_sites(
                    base,
                    &[
                        (SITE_P11_58, jump(larp_p11_at_58 as *const () as usize)),
                        (SITE_P11_6D, jump(larp_p11_at_6d as *const () as usize)),
                    ],
                )
            });
            match p11 {
                Ok(()) => {
                    P11_SPLIT_INSTALLED.store(true, Ordering::Release);
                    tracing::info!("phase=11 split: installed (Part A=0x58..0x6c, Part B=0x6d..0x6f)");
                }
                Err(e) => tracing::warn!("phase=11 split: not placed, falling back to unsplit: {e}"),
            }
        }

        tracing::info!(
            "subrender LPT: mode={mode:?} wave_lpt={lpt_wave_ok} dyn_pop={} workers={threads} lighting_boost={want_light_boost} rt_p78_boost={want_rt_boost} defer_wake={}",
            CREDIT_HOOKS_READY.load(Ordering::Relaxed) && lpt_dynamic_pop_enabled(),
            DEFER_WAKE_READY.load(Ordering::Relaxed),
        );
    }
}

/// How a verified 5-byte `E8 rel32` call site is hooked.
#[derive(Clone, Copy, Debug)]
enum SiteHook {
    /// Still a call, now to this function, which stands in for the callee
    /// at this site (same signature) and returns with `ret`.
    Call(usize),
    /// A `jmp` to this stub in place of the call: no return address is
    /// pushed (nor a shadow-stack entry). The stub makes the original call
    /// itself and jumps back to the site + 5, or jumps elsewhere in the
    /// title as a split part's redirect.
    Jump(usize),
}

/// Writes one hook over a verified call site.
///
/// # Safety
/// As [`install_sites`].
unsafe fn place_site(base: usize, site: &CallSitePatch, hook: SiteHook) -> Result<(), larp_loader::DetourError> {
    let at = base + site.rva;
    match hook {
        // SAFETY: as this function's contract.
        SiteHook::Call(f) => unsafe { larp_loader::call_site(at, &site.expected, f) },
        // `replace` writes `jmp rel32` (through a relay of its own when the
        // stub is out of reach) over exactly these five bytes after
        // comparing them: one whole instruction that no branch enters but at
        // its first byte, never run again, which is all it needs. The
        // jumped-to stub replays the call.
        // SAFETY: as this function's contract.
        SiteHook::Jump(f) => unsafe { larp_loader::replace(at, &site.expected, f) },
    }
}

/// Puts the original call back over a site placed by [`place_site`].
///
/// # Safety
/// As [`install_sites`]; the site holds what `place_site` wrote.
unsafe fn restore_site(base: usize, site: &CallSitePatch) -> Result<(), larp_loader::DetourError> {
    let at = base + site.rva;
    // SAFETY: the five bytes `place_site` wrote, in mapped code.
    let now: [u8; 5] = unsafe { std::ptr::read_unaligned(at as *const [u8; 5]) };
    // SAFETY: as this function's contract.
    unsafe { larp_loader::patch(at, &now, &site.expected) }
}

/// Places every hook of one feature tier, or none: all its call sites are
/// verified before the first write, and if one cannot be placed (no relay
/// room in reach, protection) those already placed are restored to the
/// title's call. A restore that itself fails is logged: those hooks then
/// stay and pass straight through, as no split role or tier flag of a tier
/// that was not installed is ever set.
///
/// # Safety
/// `base` is the mapped retail image the sites are for, and no title thread
/// runs yet (hooks go in before the title runs).
unsafe fn install_sites(base: usize, sites: &[(CallSitePatch, SiteHook)]) -> Result<(), String> {
    let checks: Vec<CallSitePatch> = sites.iter().map(|&(site, _)| site).collect();
    // SAFETY: as this function's contract.
    unsafe { verify_call_sites(base, &checks)? };
    for (n, (site, hook)) in sites.iter().enumerate() {
        // SAFETY: verified above; as this function's contract.
        if let Err(e) = unsafe { place_site(base, site, *hook) } {
            for (placed, _) in sites[..n].iter().rev() {
                // SAFETY: placed above by `place_site`.
                if let Err(undo) = unsafe { restore_site(base, placed) } {
                    tracing::error!(
                        "subrender: {} at title+{:#x} could not be restored ({undo}); it stays as a pass-through hook",
                        placed.name,
                        placed.rva,
                    );
                }
            }
            return Err(format!("{} at title+{:#x}: {e}", site.name, site.rva));
        }
    }
    Ok(())
}

/// The function of `reset` as it was.
static RESET: AtomicUsize = AtomicUsize::new(0);

/// In place of the function that sets every element of an array to -1: the
/// function, then the same for the added threads' elements.
extern "system" fn reset(a: usize, b: usize, c: usize, d: usize) -> u64 {
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { std::mem::transmute(RESET.load(Ordering::Acquire)) };
    let result = original(a, b, c, d);
    if let Some(live) = LIVE.get() {
        let i = live.table.reset.1;
        let stride = live.table.tables[i].stride;
        // SAFETY: elements of an array of ours.
        live.added_elements(i, |element, _| unsafe { std::ptr::write_bytes(element as *mut u8, 0xFF, stride) });
    }
    result
}

/// After call `k` of `built`, whose rcx was `first`: the same for each
/// added thread's element, which lies as far behind the build's last as
/// its index says.
fn built(first: usize, k: usize) {
    let Some(live) = LIVE.get() else { return };
    let built = &live.table.built[k];
    let (count, _) = elements(built.by, 0);
    let rel = i32::from_le_bytes([built.call.bytes[1], built.call.bytes[2], built.call.bytes[3], built.call.bytes[4]]);
    let callee = (live.base + built.call.rva + 5).wrapping_add_signed(rel as isize);
    for &row in built.rows {
        let last = first.wrapping_add_signed(row);
        for (k, &index) in live.added.iter().enumerate() {
            let added = match built.into {
                Some(table) => live.homes[table] + element(built.by, k, index) * built.stride,
                None => last + (element(built.by, k, index) - (count - 1)) * built.stride,
            };
            // SAFETY: an element of an array of ours, or of an object the
            // title allocated as long as `grown` says; the function is the
            // one the title's call names, which takes the element only.
            unsafe {
                match built.act {
                    Act::Call => {
                        let call: extern "system" fn(usize) -> usize = std::mem::transmute(callee);
                        call(added);
                    }
                    Act::Copy => std::ptr::copy_nonoverlapping(last as *const u8, added as *mut u8, built.stride),
                }
            }
        }
    }
}

/// The functions that make and that refresh the slots' viewports, as they
/// were.
static VIEWPORTS_CREATE: AtomicUsize = AtomicUsize::new(0);
static VIEWPORTS_REFRESH: AtomicUsize = AtomicUsize::new(0);

/// The added threads' viewports of the table of seven: allocated if the
/// build's last is and they are not, and its bytes.
fn slot_viewports() {
    let Some(live) = LIVE.get() else { return };
    let v = &live.table.slot_viewports;
    let table = live.homes[v.table] as *mut usize;
    // SAFETY: the table of ours, as long as the highest index needs; the
    // title's allocator, on a thread of the title's.
    unsafe {
        let last = table.add(BUILT + 1).read();
        if last == 0 {
            return;
        }
        let allocate: extern "system" fn(usize) -> usize = std::mem::transmute(live.base + v.allocate);
        for &index in live.added {
            // A thread's slot, and the one after it.
            for entry in [index as usize + 1, index as usize + 2] {
                let mut viewport = table.add(entry).read();
                if viewport == 0 {
                    viewport = allocate(v.size);
                    if viewport == 0 {
                        continue;
                    }
                }
                std::ptr::copy_nonoverlapping(last as *const u8, viewport as *mut u8, v.size);
                table.add(entry).write(viewport);
            }
        }
    }
}

extern "system" fn viewports_create(a: usize, b: usize, c: usize, d: usize) -> u64 {
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { std::mem::transmute(VIEWPORTS_CREATE.load(Ordering::Acquire)) };
    let result = original(a, b, c, d);
    slot_viewports();
    result
}

extern "system" fn viewports_refresh(a: usize, b: usize, c: usize, d: usize) -> u64 {
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { std::mem::transmute(VIEWPORTS_REFRESH.load(Ordering::Acquire)) };
    let result = original(a, b, c, d);
    slot_viewports();
    result
}

/// The particle manager's three arrays at its end: (offset, bytes, fill).
fn particle_arrays(s: &Subrender) -> ([(usize, usize, u8); 3], usize) {
    let all = *s.added.iter().max().unwrap_or(&0) as usize + 1;
    let mut at = s.particles.size;
    let arrays = s.particles.arrays.map(|(_, stride, fill)| {
        let array = (at, all * stride, fill);
        at += (all * stride).next_multiple_of(8);
        array
    });
    (arrays, at.next_multiple_of(16))
}

/// The particle manager's constructor as it was.
static PARTICLES: AtomicUsize = AtomicUsize::new(0);

/// In place of the particle manager's constructor: the constructor, then
/// the arrays at the object's end filled as it fills the build's.
extern "system" fn particles(this: usize, b: usize, c: usize, d: usize) -> usize {
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize, usize, usize, usize) -> usize = unsafe { std::mem::transmute(PARTICLES.load(Ordering::Acquire)) };
    let result = original(this, b, c, d);
    if let Some(live) = LIVE.get() {
        for (at, bytes, fill) in particle_arrays(live.table).0 {
            // SAFETY: the object is allocated as long as these arrays need.
            unsafe { std::ptr::write_bytes((this + at) as *mut u8, fill, bytes) };
        }
    }
    result
}

/// The async queue's length with an event for every slot.
fn async_queue_size(s: &Subrender) -> usize {
    (s.async_queue.events_at + (*s.added.iter().max().unwrap_or(&0) as usize + 2) * 8).next_multiple_of(16)
}

/// In place of the call of the async queue's constructor: the call, then
/// an event for every slot behind the build's six.
extern "system" fn async_queue(this: usize, b: usize, c: usize, d: usize) -> usize {
    let Some(live) = LIVE.get() else { return 0 };
    let q = &live.table.async_queue;
    let rel = i32::from_le_bytes([q.construct.bytes[1], q.construct.bytes[2], q.construct.bytes[3], q.construct.bytes[4]]);
    let target = (live.base + q.construct.rva + 5).wrapping_add_signed(rel as isize);
    // SAFETY: the constructor the title's call names, and its own maker of
    // these events; the object is allocated as long as the events need.
    unsafe {
        let constructor: extern "system" fn(usize, usize, usize, usize) -> usize = std::mem::transmute(target);
        let result = constructor(this, b, c, d);
        let create: extern "system" fn() -> usize = std::mem::transmute(live.base + q.event_create);
        for slot in BUILT + 1..(async_queue_size(live.table) - q.events_at) / 8 {
            ((this + q.events_at + slot * 8) as *mut usize).write(create());
        }
        result
    }
}

/// `mov byte [rax + flag], 1` as the title has it, then the index byte:
/// the thread's number (sil) for the build's five, an added one's from
/// `added`, which are consecutive.
fn index_store_stub(s: &Subrender) -> Vec<u8> {
    let mut stub = s.index_store.old.to_vec();
    stub.extend([0x40, 0x80, 0xFE, BUILT as u8, 0x72, 0x04]); // cmp sil, 5; jb +4
    stub.extend([0x40, 0x80, 0xC6, s.added[0] - BUILT as u8]); // add sil, first - 5
    stub.extend([0x40, 0x88, 0xB0]); // mov [rax + index], sil
    stub.extend((s.index_at as u32).to_le_bytes());
    stub.push(0xC3);
    stub
}

/// `movzx r10d, byte [rax + index]` as the title has it, then the
/// thread's number from an added thread's index byte.
fn tag_stub(s: &Subrender) -> Vec<u8> {
    let mut stub = s.tag_index.old.to_vec();
    stub.extend([0x41, 0x80, 0xFA, s.added[0], 0x72, 0x04]); // cmp r10b, first; jb +4
    stub.extend([0x41, 0x83, 0xEA, s.added[0] - BUILT as u8]); // sub r10d, first - 5
    stub.push(0xC3);
    stub
}

fn async_compute_disabled_env(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// Default recording-thread cap when `LARP_SUBRENDER_WORKERS` is unset or
/// `auto`:
/// - `< 16` logical processors (4C/8T, 6C/12T): keep the title's built-in `5`
///   workers (`None`).
/// - `16..24` logical processors (8C/16T, 6P+8E 20T): keep the built-in `5` while
///   the title's async compute is unset or on, so 8-core CPUs do not saturate
///   every physical core and starve background shader compilation. With
///   `async_compute_enabled = off` in `settings.ini` or `LARP_ASYNC_COMPUTE=0`
///   from the launcher, nothing uses the context slots that frees, and `5`
///   leaves the graphics card waiting: use `most` (`8`).
/// - `>= 24` logical processors (12C/24T, 16C/32T, 24T+ hybrids): use `most`
///   (`8`) workers with synchronized `async_compute_enabled = off`.
fn default_workers(most: usize, logical_processors: usize, title_async: Option<bool>, async_env: Option<&str>) -> Option<usize> {
    let from = if title_async == Some(false) || async_compute_disabled_env(async_env) { 16 } else { 24 };
    if most <= BUILT || logical_processors < from {
        return None;
    }
    Some(most)
}

/// Whether the user explicitly requested the title's async compute queue
/// (`async_compute_enabled = on` in `settings.ini`).
///
/// When `async_compute_enabled` is unset or `off`, we match VODKA v0.7.7 and
/// LMB v0.6.3 by expanding recording workers (6..=8 scaled by frame threads),
/// patching `g_rdev_async_compute_enabled_q = 0`, and synchronizing the
/// settings block field (`+0x4f0 = 0` via `settings::force_async_compute_off`)
/// so the title uses 1 context slot per worker (`1 + N <= 9 <= 12`, zero RT
/// BLAS drops). When the user explicitly sets `async_compute_enabled = on`,
/// we keep the built-in 5 workers (`1 + 5*2 = 11 <= 12`) regardless of
/// `LARP_ASYNC_COMPUTE` / `LARP_ONE_QUEUE`.
fn async_compute_active(title: Option<bool>) -> bool {
    title == Some(true)
}

/// Worker-count resolver (`None` keeps the title's built-in 5 workers and its async compute
/// contexts). Beyond 5 workers, `place` turns off the title's internal async-compute switch
/// and synchronizes `settings::force_async_compute_off` so the title uses 1 context slot per
/// worker (`1 + N <= 9 <= 12`, zero RT BLAS drops) even if an older `settings.ini` carried
/// `async_compute_enabled = on`. Explicit `LARP_SUBRENDER_WORKERS=5` (or a CPU [`default_workers`]
/// keeps at 5, which passes `most = 5`) keeps the built-in 5 workers and leaves title async compute untouched.
fn asked_with(
    most: usize,
    workers: Option<&str>,
    _async_compute_env: Option<&str>,
    _one_queue_env: Option<&str>,
    title_async: Option<bool>,
) -> Option<usize> {
    let chosen = match workers.map(str::trim).filter(|w| !w.eq_ignore_ascii_case("auto")) {
        None => (most > BUILT).then_some(most),
        Some(text) => match text.parse::<usize>() {
            Ok(n) if n <= BUILT => {
                if n < BUILT {
                    tracing::warn!("recording threads: LARP_SUBRENDER_WORKERS={text} is below {BUILT}; clamping to {BUILT}");
                }
                None
            }
            Ok(n) if n > most => {
                tracing::warn!("recording threads: LARP_SUBRENDER_WORKERS={text} exceeds max {most}; clamping to {most}");
                (most > BUILT).then_some(most)
            }
            Ok(n) => Some(n),
            Err(_) => {
                tracing::warn!("recording threads: LARP_SUBRENDER_WORKERS={text} is not a number ({BUILT} to {most}, or auto); using {most}");
                (most > BUILT).then_some(most)
            }
        },
    };
    if let Some(n) = chosen
        && async_compute_active(title_async)
    {
        tracing::info!(
            "recording threads: expanding to {n} workers and overriding settings.ini async_compute_enabled=on -> off (1 + {n} <= 12 context slots; set LARP_SUBRENDER_WORKERS=5 to keep 5 workers with title async compute)"
        );
    }
    chosen
}

/// The recording threads to run, if more than the build's: what
/// `LARP_SUBRENDER_WORKERS` asks for (`5..=8` or `auto`; unset is `auto`):
/// [`default_workers`] for this CPU and the title's own `async_compute_enabled`.
fn asked(most: usize) -> Option<usize> {
    let workers = std::env::var("LARP_SUBRENDER_WORKERS").ok();
    let async_env = std::env::var("LARP_ASYNC_COMPUTE").ok();
    let one_q = std::env::var("LARP_ONE_QUEUE").ok();
    let title = larp_hle::settings::title_async_compute();
    let logical = std::thread::available_parallelism().map_or(8, |n| n.get());
    let explicit = workers.as_deref().is_some_and(|w| w.trim().parse::<usize>().is_ok());
    let cap = if explicit {
        most
    } else {
        default_workers(most, logical, title, async_env.as_deref()).unwrap_or(BUILT)
    };
    asked_with(cap, workers.as_deref(), async_env.as_deref(), one_q.as_deref(), title)
}

/// Gives the title in the image at `base` the recording threads
/// [`asked`] says, if it is a build we have the table
/// for. Call before any other hook is placed (a detour's moved
/// instructions would keep an address this aims elsewhere) and before the
/// title runs.
pub fn recording_threads(blake3_hex: &str, base: usize) {
    let Some(s) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.subrender) else {
        tracing::warn!("hook: none for this build (recording threads); the title keeps its {BUILT}. Tequila runtime workers={BUILT}");
        return;
    };
    // Eight at most: a recording thread's context takes a bit of a byte.
    let Some(threads) = asked((BUILT + s.added.len().min(larp_loader::MAX_ADDED)).min(8)) else {
        install_lpt_scheduler(blake3_hex, s, base, BUILT);
        tracing::info!("Tequila runtime workers={BUILT}");
        return;
    };
    let added = &s.added[..threads - BUILT];
    let Some(tls) = larp_loader::title_tls_index() else {
        tracing::warn!("recording threads: the title's TLS index is not known; the title keeps its {BUILT}. Tequila runtime workers={BUILT}");
        return;
    };
    let highest = *s.added.iter().max().unwrap_or(&0);

    // 1. The arrays.
    let moved: Vec<larp_loader::Moved> = s
        .tables
        .iter()
        .map(|t| larp_loader::Moved { rva: t.rva as u32, len: t.len as u32, room: room(t, highest) as u32, sites: t.sites, extra: t.extra, fields: t.fields })
        .collect();
    // SAFETY: the table is for this exact image (its hash), mapped at
    // `base`; no title code has run and no hook is placed.
    let homes = match unsafe { larp_loader::move_data(base, &moved) } {
        Ok(homes) => homes,
        Err(e) => {
            tracing::warn!("recording threads: the title's arrays not moved: {e}; the title keeps its {BUILT}. Tequila runtime workers={BUILT}");
            return;
        }
    };
    let sites: u32 = s.tables.iter().map(|t| t.sites).sum();
    tracing::debug!("hook: recording threads: {} arrays moved, {sites} instructions aimed at them", s.tables.len());
    let live = LIVE.get_or_init(|| Live { table: s, base, homes, added });
    for (i, t) in s.tables.iter().enumerate() {
        if t.fill == Fill::Ones {
            // SAFETY: elements of an array of ours.
            live.added_elements(i, |element, _| unsafe { std::ptr::write_bytes(element as *mut u8, 0xFF, t.stride) });
        }
    }

    match place(s, base, tls, threads) {
        Ok(replayed) => {
            larp_hle::settings::force_async_compute_off();
            install_lpt_scheduler(blake3_hex, s, base, threads);
            tracing::info!(
                "Tequila runtime workers={threads} recording threads: {threads} (index bytes {added:?} for the added ones), {replayed} setters reach each; async compute off (synced with settings)"
            );
        }
        Err(e) => tracing::warn!("recording threads: {e}; the title keeps its {BUILT}. Tequila runtime workers={BUILT}"),
    }
}

/// Steps 3 to 5, the count last: with any of them missing the title keeps
/// its five threads.
fn place(s: &'static Subrender, base: usize, tls: u32, threads: usize) -> Result<usize, String> {
    // SAFETY (every call below): the table is for this exact image (its
    // hash), mapped at `base`; each patch compares the bytes it replaces,
    // each detour decodes the function it is placed in, and no title code
    // runs yet.
    let patch = |what: &str, rva: usize, old: &[u8], new: &[u8]| unsafe {
        larp_loader::patch(base + rva, old, new).map_err(|e| format!("{what} at title+{rva:#x} not patched: {e}"))
    };
    let ends = |starts: &[usize]| -> Result<Vec<(usize, usize)>, String> {
        let rvas: Vec<u32> = starts.iter().map(|&f| f as u32).collect();
        unsafe { larp_loader::function_ends(base, &rvas) }
            .iter()
            .zip(starts)
            .map(|(end, &start)| end.map(|end| (base + start, base + end as usize)).ok_or(format!("title+{start:#x} is no function of the image")))
            .collect()
    };
    let detour = |what: &str, rva: usize, hook: usize, original: &AtomicUsize| -> Result<(), String> {
        let (start, end) = ends(&[rva])?[0];
        unsafe { larp_loader::detour_found(start, end, hook, original) }.map_err(|e| format!("{what} at title+{rva:#x} not placed: {e}"))
    };
    let with_last = |site: &larp_game::subrender::Site, last: &[u8]| -> Vec<u8> {
        let mut new = site.old.to_vec();
        let at = new.len() - last.len();
        new[at..].copy_from_slice(last);
        new
    };

    // 3. The setters.
    larp_loader::replay_bytes(tls, s.flag_at, s.index_at);
    let dirty = LIVE.get().map_or(0, |live| live.homes[s.dirty_words]);
    larp_loader::replay_dirty(std::array::from_fn(|row| dirty + s.tables[s.dirty_words].rows[row]));
    let starts: Vec<usize> = s.replay.iter().map(|&(start, _)| start).collect();
    let functions: Vec<(usize, usize, u32)> = ends(&starts)?.iter().zip(s.replay).map(|(&(start, end), &(_, dirty))| (start, end, dirty)).collect();
    let failed = unsafe { larp_loader::replay_install(&functions) };
    if let Some((at, e)) = failed.first() {
        return Err(format!("{} of {} setters not detoured, the first at {at:#x}: {e}", failed.len(), s.replay.len()));
    }

    // 5. Arrays inside objects, and elements the title constructs.
    let p = &s.particles;
    let (arrays, size) = particle_arrays(s);
    patch("the particle manager's size", p.alloc.rva, p.alloc.old, &with_last(&p.alloc, &(size as u32).to_le_bytes()))?;
    patch("the particle manager's size", p.free.rva, p.free.old, &with_last(&p.free, &(size as u32).to_le_bytes()))?;
    detour("the particle manager's constructor", p.constructor, particles as *const () as usize, &PARTICLES)?;
    for &(rva, array) in p.uses {
        patch("a particle array's offset", rva, &(p.arrays[array].0 as u32).to_le_bytes(), &(arrays[array].0 as u32).to_le_bytes())?;
    }
    let q = &s.async_queue;
    let size = (async_queue_size(s) as u32).to_le_bytes();
    patch("the async queue's size", q.alloc.rva, q.alloc.old, &with_last(&q.alloc, &size))?;
    patch("the async queue's size", q.free.rva, q.free.old, &with_last(&q.free, &size))?;
    unsafe { larp_loader::call_site(base + q.construct.rva, &q.construct.bytes, async_queue as *const () as usize) }
        .map_err(|e| format!("the async queue's constructor call not replaced: {e}"))?;
    for (k, b) in s.built.iter().enumerate() {
        unsafe { larp_loader::call_after(base + b.call.rva, &b.call.bytes, built, k) }
            .map_err(|e| format!("the call at title+{:#x} not replaced: {e}", b.call.rva))?;
    }
    for (site, size) in s.grown {
        patch("an object's size", site.rva, site.old, &with_last(site, &size.to_le_bytes()))?;
    }
    detour("the slot viewports' maker", s.slot_viewports.create, viewports_create as *const () as usize, &VIEWPORTS_CREATE)?;
    detour("the slot viewports' refresh", s.slot_viewports.refresh, viewports_refresh as *const () as usize, &VIEWPORTS_REFRESH)?;
    detour("the reset of an array", s.reset.0, reset as *const () as usize, &RESET)?;

    // 4. Counted or encoded by thread.
    unsafe { larp_loader::call_stub(base + s.tag_index.rva, s.tag_index.old, &tag_stub(s)) }
        .map_err(|e| format!("the waiter's tag at title+{:#x} not patched: {e}", s.tag_index.rva))?;
    unsafe { larp_loader::call_stub(base + s.index_store.rva, s.index_store.old, &index_store_stub(s)) }
        .map_err(|e| format!("the index byte's store at title+{:#x} not patched: {e}", s.index_store.rva))?;
    // Every rank the table of ours has an entry for; the title fills as
    // many as it has threads and the rest stay 0, which is what a rank
    // without an entry gets.
    for bound in &s.rank_bounds {
        patch("a rank bound", bound.rva, bound.old, &with_last(bound, &[(BUILT + s.added.len() - 1) as u8]))?;
    }
    let routines: [unsafe extern "C" fn(); 6] = [
        larp_track_load_first,
        larp_track_store_first,
        larp_track_clear_second,
        larp_track_load_second,
        larp_track_store_second,
        larp_track_clear_first,
    ];
    for (site, routine) in s.track_slots.iter().zip(routines) {
        // `jmp [rip]` and the routine's address: the title's call of the
        // stub goes on into the routine, which returns to the title.
        let mut stub = vec![0xFF, 0x25, 0, 0, 0, 0];
        stub.extend((routine as usize as u64).to_le_bytes());
        unsafe { larp_loader::call_stub(base + site.rva, site.old, &stub) }
            .map_err(|e| format!("a state record's slot at title+{:#x} not patched: {e}", site.rva))?;
    }
    let views: [unsafe extern "C" fn(); 2] = [larp_shadow_view_r12, larp_shadow_view_r15];
    for (site, routine) in s.shadow_views.iter().zip(views) {
        let mut stub = vec![0xFF, 0x25, 0, 0, 0, 0];
        stub.extend((routine as usize as u64).to_le_bytes());
        unsafe { larp_loader::call_stub(base + site.rva, site.old, &stub) }
            .map_err(|e| format!("a shadow map's view at title+{:#x} not patched: {e}", site.rva))?;
    }
    unsafe { larp_loader::call_after(base + s.track_made.rva, &s.track_made.bytes, track_made, 0) }
        .map_err(|e| format!("the state record's clearing at title+{:#x} not replaced: {e}", s.track_made.rva))?;
    patch("the contexts' slot mask", s.context_slots.rva, s.context_slots.old, &with_last(&s.context_slots, &[((1u32 << threads) - 1) as u8]))?;
    detour("frame_run_render_phases", s.run_phases, run_phases as *const () as usize, &RUN_PHASES)?;
    patch("async compute's switch", s.async_compute.rva, s.async_compute.old, &with_last(&s.async_compute, &[0]))?;
    patch("the count", s.count.rva, s.count.old, &with_last(&s.count, &(threads as u32).to_le_bytes()))?;
    Ok(s.replay.len())
}

/// `LARP_SUBRENDER_UNLOCK_WAKE` placement, from larp-more-better v0.6.3: the
/// recording threads' queue lock under a producer that wakes them while it
/// still holds it (every wake a convoy) and after it lets go (none).
#[cfg(test)]
mod unlock_wake_tests {
    use super::*;
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};

    const WORKERS: usize = 8;
    const ROUNDS: usize = 150;
    const HOLD: Duration = Duration::from_micros(40);
    const STRANDED: Duration = Duration::from_secs(5);

    struct Event {
        set: Mutex<bool>,
        cv: Condvar,
    }

    impl Event {
        fn signal(&self) {
            *self.set.lock().unwrap() = true;
            self.cv.notify_one();
        }

        fn wait(&self) -> bool {
            let guard = self.set.lock().unwrap();
            let (mut guard, timeout) = self.cv.wait_timeout_while(guard, STRANDED, |set| !*set).unwrap();
            *guard = false;
            !timeout.timed_out()
        }
    }

    struct Shared {
        queue: Mutex<Vec<usize>>,
        producer_holds: AtomicBool,
        events: Vec<Event>,
        popped: AtomicUsize,
        convoys: AtomicUsize,
        stranded: AtomicUsize,
    }

    struct Outcome {
        convoys: usize,
        stranded: usize,
        elapsed: Duration,
    }

    fn spin_for(d: Duration) {
        let end = Instant::now() + d;
        while Instant::now() < end {
            std::hint::spin_loop();
        }
    }

    fn run(placement: WakeAfterUnlock, count: usize) -> Outcome {
        let shared = Arc::new(Shared {
            queue: Mutex::new(Vec::new()),
            producer_holds: AtomicBool::new(false),
            events: (0..count).map(|_| Event { set: Mutex::new(false), cv: Condvar::new() }).collect(),
            popped: AtomicUsize::new(0),
            convoys: AtomicUsize::new(0),
            stranded: AtomicUsize::new(0),
        });
        let workers: Vec<_> = (0..count)
            .map(|i| {
                let shared = Arc::clone(&shared);
                std::thread::spawn(move || {
                    for _ in 0..ROUNDS {
                        if !shared.events[i].wait() {
                            shared.stranded.fetch_add(1, Ordering::SeqCst);
                            return;
                        }
                        let mut queue = match shared.queue.try_lock() {
                            Ok(queue) => queue,
                            Err(_) => {
                                if shared.producer_holds.load(Ordering::SeqCst) {
                                    shared.convoys.fetch_add(1, Ordering::SeqCst);
                                }
                                shared.queue.lock().unwrap()
                            }
                        };
                        queue.pop();
                        drop(queue);
                        shared.popped.fetch_add(1, Ordering::SeqCst);
                    }
                })
            })
            .collect();

        let start = Instant::now();
        let pending = Mutex::new(Vec::<usize>::new());
        let flush = || {
            for i in pending.lock().unwrap().drain(..) {
                shared.events[i].signal();
            }
        };
        for round in 0..ROUNDS {
            pending.lock().unwrap().extend(0..count);
            let mut queue = shared.queue.lock().unwrap();
            shared.producer_holds.store(true, Ordering::SeqCst);
            queue.extend(0..count);
            placement.at_lock(flush);
            spin_for(HOLD);
            release_then_flush(
                || {
                    shared.producer_holds.store(false, Ordering::SeqCst);
                    drop(queue);
                },
                flush,
            );
            let deadline = Instant::now() + STRANDED;
            while shared.popped.load(Ordering::SeqCst) < (round + 1) * count {
                if Instant::now() > deadline || shared.stranded.load(Ordering::SeqCst) != 0 {
                    break;
                }
                std::thread::yield_now();
            }
            if shared.popped.load(Ordering::SeqCst) < (round + 1) * count {
                break;
            }
        }
        let elapsed = start.elapsed();
        for event in &shared.events {
            event.signal();
        }
        for worker in workers {
            worker.join().unwrap();
        }
        Outcome {
            convoys: shared.convoys.load(Ordering::SeqCst),
            stranded: shared.stranded.load(Ordering::SeqCst) + ROUNDS * count - shared.popped.load(Ordering::SeqCst).min(ROUNDS * count),
            elapsed,
        }
    }

    #[test]
    fn wakes_after_unlock_never_strand_a_worker_or_convoy_on_the_held_queue_lock() {
        let under = run(WakeAfterUnlock(false), WORKERS);
        let after = run(WakeAfterUnlock(true), WORKERS);
        println!(
            "queue-lock convoys under producer hold: under_lock={} after_unlock={} ({} wakes each); elapsed under_lock={:?} after_unlock={:?}",
            under.convoys,
            after.convoys,
            ROUNDS * WORKERS,
            under.elapsed,
            after.elapsed,
        );
        assert_eq!(under.stranded, 0, "legacy placement stranded a wake");
        assert_eq!(after.stranded, 0, "after-unlock placement stranded a wake");
        assert_eq!(after.convoys, 0, "a woken worker found the producer still holding the queue lock");
    }

    #[test]
    fn a_single_recorder_drains_repeated_queue_waves() {
        for unlock_first in [false, true] {
            let outcome = run(WakeAfterUnlock(unlock_first), 1);
            assert_eq!(outcome.stranded, 0);
        }
    }

    #[test]
    fn exactly_one_placement_flushes_each_pending_wake() {
        for ready in [false, true] {
            let flushes = std::cell::Cell::new(0);
            let released = std::cell::Cell::new(false);
            let flushed_after_release = std::cell::Cell::new(false);
            let flush = || {
                flushes.set(flushes.get() + 1);
                flushed_after_release.set(released.get());
            };
            WakeAfterUnlock(ready).at_lock(flush);
            if !ready {
                assert_eq!(flushes.get(), 1);
                assert!(!flushed_after_release.get());
            }
            flushes.set(0);
            release_then_flush(|| released.set(true), flush);
            assert_eq!(flushes.get(), 1, "unlock hook must always drain");
            assert!(flushed_after_release.get(), "unlock hook drained before release");
        }
    }

    #[test]
    fn unlock_sites_call_the_queue_unlock_and_lock_site_the_lock() {
        let target = |site: &CallSitePatch| {
            assert_eq!(site.expected[0], 0xE8, "{}: call rel32", site.name);
            let rel = i32::from_le_bytes(site.expected[1..].try_into().unwrap());
            (site.rva as i64 + 5 + i64::from(rel)) as usize
        };
        assert_eq!(target(&SITE_UNLOCK), QUEUE_UNLOCK_RVA);
        assert_eq!(target(&SITE_UNLOCK_FULL), QUEUE_UNLOCK_RVA);
        assert_eq!(target(&SITE_LOCK), QUEUE_LOCK_RVA);
        assert_eq!(target(&SITE_POP_LOCK), QUEUE_LOCK_RVA);
        // Both unlocks follow the flush loop's lock, inside `run_phases`.
        const { assert!(SITE_LOCK.rva < SITE_UNLOCK.rva && SITE_UNLOCK.rva < SITE_UNLOCK_FULL.rva) };
        const { assert!(SITE_UNLOCK_FULL.rva < SITE_WAKE.rva) };
    }

    #[test]
    fn unlock_wake_is_default_on_with_the_usual_opt_outs() {
        for raw in [None, Some(""), Some("1"), Some("on"), Some("typo")] {
            assert!(default_on_flag(raw), "{raw:?}");
        }
        for raw in ["0", " off ", "FALSE", "no"] {
            assert!(!default_on_flag(Some(raw)), "{raw}");
        }
    }

    #[test]
    fn unlock_wake_is_off_until_its_sites_are_placed() {
        // No test places the title's sites: the lock keeps draining.
        assert!(!UNLOCK_WAKE_READY.load(Ordering::Acquire));
        let flushed = std::cell::Cell::new(false);
        WakeAfterUnlock::current().at_lock(|| flushed.set(true));
        assert!(flushed.get());
    }
}
