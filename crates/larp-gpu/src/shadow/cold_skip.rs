//! Refreshes of host copies that pass over title memory nothing was written in
//! (`LARP_COLD_SKIP=0` disables, `LARP_COLD_SKIP=alt` alternates; on by default).
//!
//! A refresh walks every 64 KiB page of its range and compares the asking the
//! copy last took the page at with the asking that last found it written
//! (`crate::shadow::Shadow::copy_stale`). A large copy that many submissions
//! refresh is walked whole each time, mostly to find nothing.
//!
//! Each journal shard keeps, per 2 MiB chunk (`CHUNK_PAGES` 64 KiB pages,
//! aligned inside each 64 MiB shard), a monotonic mark of its last write note.
//! A copy keeps per chunk the mark seen when a walk of the whole chunk left
//! every page [`fresh`]. While that mark has not moved, no page of the chunk
//! can be stale, so the chunk is skipped in O(1).

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Pages of a chunk: 2 MiB of 64 KiB pages.
pub(crate) const CHUNK_PAGES: usize = 32;

/// `LARP_COLD_SKIP`: 0 off, 1 on (default), 2 alternating (`alt`).
pub(crate) fn mode() -> u8 {
    static MODE: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| {
        let val = std::env::var("LARP_COLD_SKIP").ok();
        match val.as_deref().map(str::trim).map(str::to_ascii_lowercase).as_deref() {
            Some("0" | "false" | "off" | "no") => 0,
            Some("alt") => 2,
            _ => 1,
        }
    })
}

/// Whether a page taken at asking `taken` (0: never) holds its last write,
/// found at asking `write` (0: none).
pub(crate) fn fresh(taken: u64, write: u64) -> bool {
    taken != 0 && write <= taken
}

// A shadow can keep an old per-page timestamp even after its clean-span
// entry is evicted. Pin every chunk it can read, from construction until
// the last Arc dies. Hash collisions only keep extra history alive.
const PIN_BUCKETS: usize = 1 << 16;
static PINS: [AtomicUsize; PIN_BUCKETS] = [const { AtomicUsize::new(0) }; PIN_BUCKETS];

fn prune_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::optimization("LARP_WATCH_PRUNE"))
}

pub(super) struct JournalPins(Range<usize>);

impl JournalPins {
    pub(super) fn new(first: usize, pages: usize) -> Self {
        if pages == 0 || !prune_enabled() {
            return Self(0..0);
        }
        let start = first / CHUNK_PAGES;
        let end = (first + pages).div_ceil(CHUNK_PAGES);
        let chunks = start..end.min(start + PIN_BUCKETS);
        for c in chunks.clone() {
            PINS[c % PIN_BUCKETS].fetch_add(1, Ordering::AcqRel);
        }
        Self(chunks)
    }
}

impl Drop for JournalPins {
    fn drop(&mut self) {
        for c in self.0.clone() {
            PINS[c % PIN_BUCKETS].fetch_sub(1, Ordering::AcqRel);
        }
    }
}

const PRUNE_FROM: usize = 4096;
const PRUNE_BATCH: usize = 64;
const KEEP_ASKS: u64 = 65_536;

#[derive(Default)]
struct PageWrite {
    asking: u64,
    previous: u64,
    // None until the kernel reports subpages. A whole-page note then
    // promotes an existing mask, including within the same asking.
    mask: Option<u16>,
}

pub(crate) type Subpage = (usize, u64, u64, u16);

/// One tree traversal supplies page timestamps and their matching masks.
pub(crate) struct Written {
    pages: BTreeMap<usize, PageWrite>,
    marks: BTreeMap<usize, u64>,
    notes: u64,
    prune_at: usize,
    since_prune: usize,
}

impl Written {
    pub(crate) const fn new() -> Self {
        Written {
            pages: BTreeMap::new(),
            marks: BTreeMap::new(),
            notes: 0,
            prune_at: 0,
            since_prune: 0,
        }
    }

    pub(crate) fn insert(&mut self, page: usize, asking: u64) {
        self.record(page, asking, None);
    }

    pub(crate) fn record(&mut self, page: usize, asking: u64, mask: Option<u16>) -> u64 {
        self.note_masked(page, asking, mode() != 0, mask)
    }

    #[cfg(test)]
    fn note(&mut self, page: usize, asking: u64, mark: bool) {
        self.note_masked(page, asking, mark, None);
    }

    /// Clears tracked pages and chunk marks overlapping `[first, last)` in tests.
    #[cfg(test)]
    pub(crate) fn clear_range(&mut self, first: usize, last: usize) {
        if first >= last {
            return;
        }
        let keys: Vec<usize> = self.pages.range(first..last).map(|(&p, _)| p).collect();
        for p in keys {
            self.pages.remove(&p);
        }
        let chunks = first / CHUNK_PAGES..last.div_ceil(CHUNK_PAGES);
        let mark_keys: Vec<usize> = self.marks.range(chunks).map(|(&c, _)| c).collect();
        for c in mark_keys {
            self.marks.remove(&c);
        }
    }

    fn note_masked(&mut self, page: usize, asking: u64, mark: bool, mask: Option<u16>) -> u64 {
        if mark {
            self.notes += 1;
            self.marks.insert(page / CHUNK_PAGES, self.notes);
        }
        let entry = self.pages.entry(page).or_default();
        let before = entry.asking;
        if before == asking {
            if let Some(bits) = &mut entry.mask {
                *bits |= mask.unwrap_or(u16::MAX);
            }
        } else {
            entry.previous = before;
            entry.asking = asking;
            entry.mask = mask.or_else(|| entry.mask.map(|_| u16::MAX));
        }
        if before == 0 && self.pages.len() >= PRUNE_FROM && prune_enabled() {
            self.since_prune += 1;
            // Advance faster than a stream of ascending new pages.
            if self.since_prune >= PRUNE_BATCH / 2 {
                self.since_prune = 0;
                self.prune(asking);
            }
        }
        before
    }

    // Bounded work under the shard write lock. A racing new shadow starts
    // with all pages untaken and must acquire this shard before its first
    // snapshot. A shadow that already read it has published its pins via
    // that lock. Never discard an entry on age alone.
    fn prune(&mut self, asking: u64) {
        let cutoff = asking.saturating_sub(KEEP_ASKS);
        let mut expired = smallvec::SmallVec::<[usize; PRUNE_BATCH]>::new();
        let mut next = 0;
        for (&page, entry) in self.pages.range(self.prune_at..).take(PRUNE_BATCH) {
            next = page + 1;
            if entry.asking < cutoff && PINS[page / CHUNK_PAGES % PIN_BUCKETS].load(Ordering::Acquire) == 0 {
                expired.push(page);
            }
        }
        self.prune_at = next;
        for pages in expired.chunk_by(|a, b| a / CHUNK_PAGES == b / CHUNK_PAGES) {
            for page in pages {
                self.pages.remove(page);
            }
            let chunk = pages[0] / CHUNK_PAGES;
            if self.pages.range(chunk * CHUNK_PAGES..(chunk + 1) * CHUNK_PAGES).next().is_none() {
                self.marks.remove(&chunk);
            }
        }
    }

    pub(crate) fn any(&self, first: usize, last: usize, mut pred: impl FnMut(usize, u64) -> bool) -> bool {
        self.pages.range(first..last).any(|(&p, w)| pred(p, w.asking))
    }

    #[cfg(test)]
    pub(crate) fn extend_noted(
        &self,
        first: usize,
        last: usize,
        marks: Option<&mut Vec<(usize, u64)>>,
        out: &mut Vec<(usize, u64)>,
    ) {
        self.extend_snapshot(first, last, marks, out, None);
    }

    /// Append a coherent snapshot, reporting writes newer than the asking
    /// so the caller can decline to cache a standing (older) answer.
    pub(crate) fn extend_snapshot(
        &self,
        first: usize,
        last: usize,
        marks: Option<&mut Vec<(usize, u64)>>,
        out: &mut Vec<(usize, u64)>,
        mut subs: Option<&mut Vec<Subpage>>,
    ) -> u64 {
        if let Some(marks) = marks {
            let chunks = first / CHUNK_PAGES..last.div_ceil(CHUNK_PAGES);
            marks.extend(self.marks.range(chunks).map(|(&c, &m)| (c, m)));
        }
        let mut newest = 0;
        for (&page, w) in self.pages.range(first..last) {
            newest = newest.max(w.asking);
            out.push((page, w.asking));
            if let (Some(subs), Some(mask)) = (&mut subs, w.mask) {
                subs.push((page, w.asking, w.previous, mask));
            }
        }
        newest
    }
}

/// Pages `[first, last]` split at 2 MiB chunk boundaries.
pub(crate) fn spans(first: usize, last: usize) -> impl Iterator<Item = Range<usize>> {
    (first / CHUNK_PAGES..=last / CHUNK_PAGES).map(move |chunk| {
        (chunk * CHUNK_PAGES).max(first)..((chunk + 1) * CHUNK_PAGES).min(last + 1)
    })
}

/// Per-chunk verification cursor for a single `copy_stale` pass.
pub(crate) struct Chunks<'a> {
    pages: Range<usize>,
    verified: &'a mut Vec<u64>,
    marks: &'a [(usize, u64)],
}

impl<'a> Chunks<'a> {
    /// Initializes a chunk cursor over `pages` using `verified` and journal `marks`.
    pub(crate) fn new(
        verified: &'a mut Vec<u64>,
        pages: Range<usize>,
        marks: &'a [(usize, u64)],
    ) -> Self {
        let count = pages
            .end
            .div_ceil(CHUNK_PAGES)
            .saturating_sub(pages.start / CHUNK_PAGES);
        verified.resize(count, 0);
        Chunks {
            pages,
            verified,
            marks,
        }
    }

    fn of(&self, page: usize) -> (usize, u64) {
        let chunk = page / CHUNK_PAGES;
        let mark = self
            .marks
            .binary_search_by_key(&chunk, |m| m.0)
            .map_or(0, |i| self.marks[i].1);
        (chunk.saturating_sub(self.pages.start / CHUNK_PAGES), mark)
    }

    /// True if every page of `span` was verified fresh and its chunk mark has
    /// not advanced since.
    pub(crate) fn unchanged(&self, span: &Range<usize>) -> bool {
        let (at, mark) = self.of(span.start);
        self.verified.get(at).is_some_and(|&v| v != 0 && mark < v)
    }

    /// Records completion of `span`: stores `mark + 1` if all pages in the
    /// copy's slice of this chunk were walked and left fresh.
    pub(crate) fn walked(&mut self, span: &Range<usize>, all_fresh: bool) {
        let chunk = span.start / CHUNK_PAGES;
        let whole = span.start <= (chunk * CHUNK_PAGES).max(self.pages.start)
            && span.end >= ((chunk + 1) * CHUNK_PAGES).min(self.pages.end);
        if all_fresh && whole {
            let (at, mark) = self.of(span.start);
            if let Some(slot) = self.verified.get_mut(at) {
                *slot = mark + 1;
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;

    struct Rig {
        pages: Range<usize>,
        copied: Vec<u64>,
        verified: Vec<u64>,
        written: Written,
        asked: u64,
    }

    type Walk = (Vec<Range<usize>>, usize);

    impl Rig {
        fn new(base: usize, pages: usize) -> Self {
            Rig {
                pages: base..base + pages,
                copied: vec![0; pages],
                verified: Vec::new(),
                written: Written::new(),
                asked: 0,
            }
        }

        fn ask(&mut self) -> u64 {
            self.asked += 1;
            self.asked
        }

        fn write(&mut self, page: usize) {
            let asking = self.ask();
            self.written.note(page, asking, true);
        }

        fn refresh(&mut self, first: usize, last: usize, skip: bool) -> Walk {
            let now = self.ask();
            self.refresh_at(now, first, last, skip, |_| true)
        }

        fn refresh_at(
            &mut self,
            now: u64,
            first: usize,
            last: usize,
            skip: bool,
            whole: impl Fn(usize) -> bool,
        ) -> Walk {
            let mut marks = Vec::new();
            let mut noted = Vec::new();
            self.written
                .extend_noted(first, last + 1, skip.then_some(&mut marks), &mut noted);
            let written: BTreeMap<_, _> = noted.into_iter().collect();
            let mut chunks =
                skip.then(|| Chunks::new(&mut self.verified, self.pages.clone(), &marks));
            let (mut runs, mut run, mut passed) = (Vec::new(), None, 0);
            for span in spans(first, last) {
                if chunks.as_ref().is_some_and(|c| c.unchanged(&span)) {
                    runs.extend(run.take().map(|a| a..span.start));
                    passed += span.len();
                    continue;
                }
                let mut all_fresh = true;
                for page in span.clone() {
                    let write = written.get(&page).copied().unwrap_or(0);
                    let at = &mut self.copied[page - self.pages.start];
                    if !fresh(*at, write) {
                        if whole(page) {
                            *at = now;
                        }
                        all_fresh &= fresh(*at, write);
                        run.get_or_insert(page);
                    } else {
                        runs.extend(run.take().map(|a| a..page));
                    }
                }
                if let Some(chunks) = chunks.as_mut() {
                    chunks.walked(&span, all_fresh);
                }
            }
            runs.extend(run.map(|a| a..last + 1));
            (runs, passed)
        }
    }

    #[test]
    fn periodic_pruning_preserves_dirty_pages_for_overlapping_and_cold_readers() {
        let base = 950 * CHUNK_PAGES;
        let mut rig = Rig::new(base, 2 * CHUNK_PAGES);
        let old = JournalPins::new(base + CHUNK_PAGES - 1, 2);
        let other = JournalPins::new(base, 2 * CHUNK_PAGES);
        rig.refresh(base, base + 63, true);
        rig.write(base + 31);
        rig.write(base + 32);
        drop(other);
        // An unpinned chunk can expire. Both sides of the live range
        // must keep the writes and marks even after thousands of new notes.
        rig.write(base + 64);
        rig.asked += KEEP_ASKS + 1;
        for page in base + 96..base + 96 + PRUNE_FROM + PRUNE_BATCH {
            rig.write(page);
        }
        if !prune_enabled() {
            assert!(rig.written.any(base + 64, base + 65, |_, _| true));
            assert_eq!(rig.refresh(base, base + 63, true).0, [base + 31..base + 33]);
            return;
        }
        assert!(!rig.written.any(base + 64, base + 65, |_, _| true));
        assert!(!rig.written.marks.contains_key(&(base / CHUNK_PAGES + 2)));
        assert!(rig.written.any(base + 96, base + 97, |_, _| true));
        assert_eq!(rig.refresh(base, base + 63, true).0, [base + 31..base + 33]);
        drop(old);
        rig.written.prune_at = base;
        rig.written.prune(rig.asked);
        assert!(!rig.written.any(base, base + 64, |_, _| true));
        // A newly created shadow has no prior timestamps or verified chunks.
        rig.copied.fill(0);
        rig.verified.clear();
        assert_eq!(rig.refresh(base, base + 63, true).0, [base..base + 64]);
    }

    #[test]
    fn merged_snapshot_preserves_same_asking_whole_writes_and_previous_ask() {
        let mut journal = Written::new();
        journal.record(1, 9, None);
        journal.record(1, 9, Some(4));
        journal.record(2, 4, Some(2));
        journal.record(2, 9, Some(8));
        journal.record(2, 9, None);
        journal.record(2, 9, Some(16));
        journal.record(3, 7, None);
        journal.record(3, 10, Some(1));
        journal.record(3, 10, Some(4));
        let mut subs = Vec::new();
        let mut writes = Vec::new();
        let newest = journal.extend_snapshot(1, 4, None, &mut writes, Some(&mut subs));
        assert_eq!(newest, 10);
        assert_eq!(writes, [(1, 9), (2, 9), (3, 10)]);
        assert_eq!(subs, [(2, 9, 4, u16::MAX), (3, 10, 7, 5)]);
    }

    #[test]
    fn spans_are_cut_where_chunks_begin() {
        assert_eq!(spans(5, 5).collect::<Vec<_>>(), [5..6]);
        assert_eq!(
            spans(31, 64).collect::<Vec<_>>(),
            [31..32, 32..64, 64..65]
        );
    }

    #[test]
    fn the_first_walk_takes_all_and_the_next_passes_over_all() {
        let mut r = Rig::new(40, 100);
        assert_eq!(r.refresh(40, 139, true), (vec![40..140], 0));
        assert_eq!(r.refresh(40, 139, true), (vec![], 100));
    }

    #[test]
    fn a_write_has_its_chunk_walked_and_no_other() {
        let mut r = Rig::new(0, 128);
        r.refresh(0, 127, true);
        r.write(70);
        assert_eq!(r.refresh(0, 127, true), (vec![70..71], 96));
        assert_eq!(r.refresh(0, 127, true), (vec![], 128));
    }

    #[test]
    fn a_chunk_walked_in_part_is_not_remembered() {
        let mut r = Rig::new(0, 64);
        r.refresh(0, 39, true);
        assert_eq!(r.refresh(0, 63, true), (vec![40..64], 32));
    }

    #[test]
    fn a_page_taken_in_part_keeps_its_chunk_walked() {
        let mut r = Rig::new(0, 32);
        let now = r.ask();
        r.refresh_at(now, 0, 31, true, |p| p != 5);
        assert_eq!(r.refresh(0, 31, true), (vec![5..6], 0));
    }

    #[test]
    fn a_write_numbered_after_the_standing_asking_keeps_its_chunk_walked() {
        let mut r = Rig::new(0, 32);
        r.refresh(0, 31, true);
        let standing = r.ask();
        r.write(3);
        for _ in 0..2 {
            assert_eq!(
                r.refresh_at(standing, 0, 31, true, |_| true),
                (vec![3..4], 0)
            );
        }
        assert_eq!(r.refresh(0, 31, true), (vec![3..4], 0));
        assert_eq!(r.refresh(0, 31, true), (vec![], 32));
    }

    #[test]
    fn a_passed_over_chunk_ends_a_run_where_it_starts() {
        let mut r = Rig::new(0, 96);
        r.refresh(32, 63, true);
        assert_eq!(r.refresh(0, 95, true), (vec![0..32, 64..96], 32));
    }

    #[test]
    fn the_same_runs_with_and_without_the_skip() {
        let (mut on, mut off) = (Rig::new(17, 300), Rig::new(17, 300));
        let mut x: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = move |n: usize| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % n as u64) as usize
        };
        let (mut standing, mut passed) = (None, 0);
        for _ in 0..20_000 {
            match next(8) {
                0 | 1 => {
                    let p = 17 + next(300);
                    on.write(p);
                    off.write(p);
                }
                2 => {
                    let asking = on.ask();
                    assert_eq!(asking, off.ask());
                    standing = Some(asking);
                }
                3 => standing = None,
                _ => {
                    let a = 17 + next(300);
                    let b = (a + next(200)).min(316);
                    let new = on.ask();
                    assert_eq!(new, off.ask());
                    let now = standing.unwrap_or(new);
                    let (head, tail) = (next(2) == 0, next(2) == 0);
                    let whole = move |p| !(p == a && head || p == b && tail);
                    let (runs_on, skipped) = on.refresh_at(now, a, b, true, whole);
                    let (runs_off, none) = off.refresh_at(now, a, b, false, whole);
                    assert_eq!(runs_on, runs_off);
                    assert_eq!(on.copied, off.copied);
                    assert_eq!(none, 0);
                    passed += skipped;
                }
            }
        }
        assert!(passed > 0);
    }

    #[test]
    fn every_note_moves_its_chunks_mark_and_none_while_off() {
        let mut w = Written::new();
        w.note(3, 9, false);
        let mut marks = Vec::new();
        let mut noted = Vec::new();
        w.extend_noted(0, 64, Some(&mut marks), &mut noted);
        assert_eq!(noted, [(3, 9)]);
        assert!(marks.is_empty());
        w.note(3, 9, true);
        w.note(33, 9, true);
        noted.clear();
        w.extend_noted(0, 64, Some(&mut marks), &mut noted);
        assert_eq!(marks, [(0, 1), (1, 2)]);
        w.note(3, 9, true);
        marks.clear();
        noted.clear();
        w.extend_noted(0, 32, Some(&mut marks), &mut noted);
        assert_eq!(marks, [(0, 3)]);
        assert!(w.any(33, 34, |p, ask| (p, ask) == (33, 9)));
    }
}
