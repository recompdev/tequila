//! Smooth changes to streamed mip ranges, adapted from LarpSandwich Native by
//! MochaMishu (render/fade.rs and render/views.rs, GPL-3.0-or-later).
//!
//! The plain heap and Keep always describe the destination. Only the descriptor
//! indexed by materials in the visible heap changes from frame to frame. On a
//! downgrade the fade also owns the outgoing allocation until its last use.

use std::sync::LazyLock;

use super::*;
use crate::render::handle_api::{self, Content, Range};
use crate::render::{card, dlss_inputs};

const TIME: Duration = Duration::from_millis(250);
pub(super) const MOST: usize = 512;
const HOLDS: [u64; 2] = [256 << 20, 32 << 20];
const NAMED: u32 = 120;

static ENABLED: LazyLock<bool> = LazyLock::new(|| dlss_inputs::says("LARP_PC_TEXTURE_FADE"));
static ON_WINE: LazyLock<bool> = LazyLock::new(crate::panels::f1::base::rig::on_wine);

fn quantize(level: f32, wine: bool) -> f32 {
    let steps = if wine { 4.0 } else { 8.0 };
    (level * steps).floor() / steps
}

#[cfg(test)]
pub(super) fn quantize_level(level: f32) -> f32 {
    quantize(level, *ON_WINE)
}

// Whole ranges change handles, in-place ranges keep theirs. Remember the same
// file identity the texture cache uses, including the generation in the handle.
// A published view keeps its own copy even after the handle is released.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Source {
    content: Content,
    mips: u32,
}

// Namespace handles by their Files instance. Tests can have independent books
// with identical handle values, including callbacks on a different thread.
type Sources = Map<(usize, u64), Source>;

fn sources(handle: u64) -> MutexGuard<'static, Sources> {
    static SOURCES: LazyLock<[Mutex<Sources>; SHARDS]> = LazyLock::new(|| std::array::from_fn(|_| Mutex::default()));
    SOURCES[handle as usize % SHARDS].lock().unwrap_or_else(|e| e.into_inner())
}

fn owner() -> Option<usize> {
    #[cfg(test)]
    if let Some(id) = handle_api::HERE.with_borrow(|here| here.as_ref().map(|f| Arc::as_ptr(f) as usize)) {
        return Some(id);
    }
    handle_api::files().map(|f| Arc::as_ptr(f) as usize)
}

pub(crate) fn hand_out(range: &Range) -> u64 {
    let handle = handle_api::hand_out(range);
    if *ENABLED
        && handle != handle_api::HANDLE
        && !range.cpu_read
        && range.desc[7] >> 16 >= 4
        && let Some(content) = range.content
        && let Some(id) = owner()
    {
        let source = Source { content, mips: range.desc[7] >> 16 };
        sources(handle).insert((id, handle), source);
    }
    handle
}

pub(crate) fn release(handle: u64) {
    if *ENABLED && let Some(id) = owner() {
        sources(handle).remove(&(id, handle));
    }
    handle_api::release(handle);
}

/// First and last visible mips in the file, including a possible offset
/// between the file and the allocation (small BC tails may retain mip 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Levels {
    source: Source,
    first: u32,
    last: u32,
}

fn clamp_word(words: &[u32; 10]) -> Option<usize> {
    if !matches!(words[0], 70..=84 | 94..=99) {
        return None;
    }
    match words[1] {
        4 => Some(7), // Texture2D
        5 => Some(9), // Texture2DArray
        _ => None,
    }
}

impl Levels {
    fn of(v: &Views, slot: u32, t: &FileTexture) -> Option<Self> {
        clamp_word(&t.words)?;
        let handle = v.whose[slot as usize].load(Relaxed);
        let source = *sources(handle).get(&(Arc::as_ptr(&v.files) as usize, handle))?;
        // SAFETY: t owns this resource. Tex::new allocates through the last file mip.
        let mips = u32::from(unsafe { t.resource().GetDesc() }.MipLevels);
        Self::range(source, mips, &t.words)
    }

    fn range(source: Source, mips: u32, w: &[u32; 10]) -> Option<Self> {
        let base = source.mips.checked_sub(mips)?;
        let available = mips.checked_sub(w[4])?;
        let count = w[5].min(available);
        if count == 0 || (w[5] != u32::MAX && w[5] != count) {
            return None;
        }
        let first = base + w[4];
        Some(Self { source, first, last: first + count - 1 })
    }

    fn alike(self, a: &[u32; 10], other: Self, b: &[u32; 10]) -> bool {
        let Some(clamp) = clamp_word(a) else { return false };
        self.source == other.source && self.last == other.last && self.last - self.first.min(other.first) >= 3 && a[..4] == b[..4] && a[6..clamp] == b[6..clamp]
    }

    /// D3D11.3 sections 5.8.3-5.8.5. Load and Gather must see the finest whole
    /// mip at view index zero. The fractional clamp is resource-relative.
    fn words(self, mut w: [u32; 10], level: f32) -> [u32; 10] {
        let Some(clamp) = clamp_word(&w) else { return w };
        let level = level.clamp(self.first as f32, self.last as f32);
        let skip = level as u32 - self.first;
        w[4] += skip;
        if w[5] != u32::MAX {
            w[5] -= skip;
        }
        if level.fract() > 0.0 {
            // Rounding to the next whole mip on a device with eight fractional
            // bits would make Load(0) fall below the clamp for one frame.
            let fraction = level.fract().min(255.0 / 256.0);
            w[clamp] = f32::from_bits(w[clamp]).max(w[4] as f32 + fraction).to_bits();
        }
        w
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Way {
    from: f32,
    to: u32,
    began: Instant,
}

impl Way {
    fn at(self, now: Instant) -> Option<f32> {
        let elapsed = now.saturating_duration_since(self.began);
        (elapsed < TIME).then(|| self.from + (self.to as f32 - self.from) * (elapsed.as_secs_f32() / TIME.as_secs_f32()))
    }

    /// Returns `None` once the fade finishes, `Some(None)` if the quantized mip level
    /// has not changed since `last_level`, or `Some(Some(level))` after updating `last_level`.
    fn next_level(self, last_level: &mut f32, now: Instant, wine: bool) -> Option<Option<f32>> {
        let level = quantize(self.at(now)?, wine);
        if level == *last_level {
            return Some(None);
        }
        *last_level = level;
        Some(Some(level))
    }

    fn begin(first: u32, previous: Option<Self>, to: u32, now: Instant) -> Option<Self> {
        let from = previous.map_or(first as f32, |w| w.at(now).unwrap_or(w.to as f32));
        // A relocation with the same destination must not restart the timer.
        ((from - to as f32).abs() >= 1.0 / 256.0).then(|| previous.filter(|w| w.to == to).unwrap_or(Self { from, to, began: now }))
    }
}

struct Fade {
    way: Way,
    shows: FileTexture,
    levels: Levels,
    // Zero for an upgrade. The slot already owns the new, finer allocation.
    held: u64,
    last_level: f32,
}

impl Fade {
    fn retire(self, v: &Views) {
        if self.held != 0 {
            v.past(Keep::File(self.shows, None));
        }
    }
}

#[derive(Default)]
struct Active {
    slots: Map<u32, Fade>,
    bytes: u64,
}

impl Active {
    fn admits(&self, held: u64, short: bool) -> bool {
        self.slots.len() < MOST && held <= HOLDS[usize::from(short)].saturating_sub(self.bytes)
    }

    fn remove(&mut self, slot: u32) -> Option<Fade> {
        let old = self.slots.remove(&slot)?;
        self.bytes -= old.held;
        Some(old)
    }
}

// One word per persistent slot. Only eligible file views record a named
// read, once per frame. All other slots need just a load, never a map lock.
const NONE: u32 = 0;
const FADING: u32 = 1;
const READY: u32 = 2;

pub(super) struct Fades {
    status: Box<[AtomicU32]>,
    active: Mutex<Active>,
    any: AtomicBool,
    #[cfg(test)]
    pub(super) clock: Mutex<Option<Instant>>,
}

impl Fades {
    pub(super) fn new() -> Option<Self> {
        ENABLED.then(|| Self {
            status: (0..TITLE).map(|_| AtomicU32::new(NONE)).collect(),
            active: Mutex::default(),
            any: AtomicBool::new(false),
            #[cfg(test)]
            clock: Mutex::default(),
        })
    }

    fn now(&self) -> Instant {
        #[cfg(test)]
        if let Some(now) = *self.clock.lock().unwrap_or_else(|e| e.into_inner()) {
            return now;
        }
        Instant::now()
    }

    fn active(&self) -> MutexGuard<'_, Active> {
        self.active.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[cfg(test)]
    pub(super) fn totals(&self) -> (usize, u64) {
        let a = self.active();
        (a.slots.len(), a.bytes)
    }

    fn take(&self, slot: u32) -> Option<Fade> {
        let mut active = self.active();
        let was = active.remove(slot);
        self.any.store(!active.slots.is_empty(), Release);
        was
    }

    // All slot changes are serialized with Places::making. Never hold the
    // active map across a driver call, retirement or taking a slot lock.
    fn begin(v: &Views, slot: u32, was: Option<&Fade>, new: &FileTexture, levels: Levels, now: Instant) -> Option<Fade> {
        let (old, of) = if let Some(f) = was {
            (f.shows.clone(), f.levels)
        } else {
            let shard = v.keeps[slot as usize % SHARDS].lock().unwrap_or_else(|e| e.into_inner());
            let Keep::File(old, Some(of)) = shard.get(&slot)? else { return None };
            (old.clone(), *of)
        };
        if !of.alike(&old.words, levels, &new.words) {
            return None;
        }
        let way = Way::begin(of.first, was.map(|f| f.way), levels.first, now)?;
        if (way.to as f32) < way.from {
            return Some(Fade { way, shows: new.clone(), levels, held: 0, last_level: f32::NAN });
        }
        let held = was.map(|f| f.held).filter(|&n| n != 0).unwrap_or_else(|| {
            // SAFETY: query the actual placed texture, including its alignment.
            unsafe { v.device.GetResourceAllocationInfo(0, &[old.resource().GetDesc()]).SizeInBytes }
        });
        (held != 0).then_some(Fade { way, shows: old, levels: of, held, last_level: f32::NAN })
    }

    fn install(&self, v: &Views, slot: u32, last: u32, t: &FileTexture, mut fade: Fade, now: Instant) -> bool {
        let Some(level) = fade.way.at(now).map(|at| quantize(at, *ON_WINE)) else { return false };
        let words = fade.levels.words(fade.shows.words, level);
        let mut active = self.active();
        if !active.admits(fade.held, card::short()) {
            return false;
        }
        // A named reader may have claimed the destination while we were
        // checking eligibility. Once FADING, that reader takes making(slot).
        if self.status[slot as usize].compare_exchange(last, FADING, Release, Relaxed).is_err() {
            return false;
        }
        let shows = fade.shows.clone();
        fade.last_level = level;
        active.bytes += fade.held;
        active.slots.insert(slot, fade);
        self.any.store(true, Release);
        drop(active);
        v.write_pair(slot, |seen| {
            v.read_in(&v.plain, slot, t, &t.words);
            v.read_in(seen, slot, &shows, &words);
        });
        // The persistent keep tracks the plain heap's owner. A former
        // borrower may also need its own table word again.
        v.stands_in[slot as usize].store(t.resource().as_raw() as usize, Release);
        v.tell(slot);
        true
    }

    pub(super) fn show(&self, v: &Views, slot: u32, new: Option<&FileTexture>) -> (Option<Levels>, bool) {
        let status = &self.status[slot as usize];
        let last = status.load(Acquire);
        let was = if last == FADING { self.take(slot) } else { None };
        let levels = new.and_then(|t| Levels::of(v, slot, t));
        let named = last > READY && frame_stamp(v).wrapping_sub(last) < NAMED;
        let started = if last != NONE
            && !named
            && let (Some(t), Some(of)) = (new, levels)
        {
            let now = self.now();
            Self::begin(v, slot, was.as_ref(), t, of, now).is_some_and(|f| self.install(v, slot, last, t, f, now))
        } else {
            false
        };
        if levels.is_none() && last != NONE {
            status.store(NONE, Release);
        } else if levels.is_some() && !started && last <= FADING {
            status.store(READY, Release);
        }
        if let Some(f) = was {
            f.retire(v);
        }
        (levels, started)
    }

    pub(super) fn advance(&self, v: &Views) {
        if !self.any.load(Acquire) {
            return;
        }
        let mut slots = [0; MOST];
        let n = {
            let active = self.active();
            for (out, slot) in slots.iter_mut().zip(active.slots.keys()) {
                *out = *slot;
            }
            active.slots.len()
        };
        let now = self.now();
        for &slot in &slots[..n] {
            let _making = v.places.making(slot);
            let mut active = self.active();
            let under_limit = active.bytes <= HOLDS[1];
            let Some(fade) = active.slots.get_mut(&slot) else { continue };
            let can_hold = fade.held == 0 || !card::short() || under_limit;
            if can_hold && let Some(step) = fade.way.next_level(&mut fade.last_level, now, *ON_WINE) {
                let Some(level) = step else { continue };
                let words = fade.levels.words(fade.shows.words, level);
                let shows = fade.shows.clone();
                drop(active);
                v.write_pair(slot, |seen| v.read_in(seen, slot, &shows, &words));
            } else {
                drop(active);
                self.finish(v, slot, READY);
            }
        }
    }

    fn finish(&self, v: &Views, slot: u32, stamp: u32) {
        if let Some(f) = self.take(slot) {
            v.write_pair(slot, |seen| {
                // SAFETY: the slot owns the complete SRV in the plain heap.
                unsafe { v.device.CopyDescriptorsSimple(1, seen.at(slot), v.plain.at(slot), D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) };
            });
            self.status[slot as usize].store(stamp, Release);
            f.retire(v);
        }
    }
}

fn frame_stamp(v: &Views) -> u32 {
    (v.now() as u32).wrapping_add(READY + 1).max(READY + 1)
}

impl Views {
    pub(super) fn read_in(&self, heap: &Heap, slot: u32, t: &FileTexture, words: &[u32; 10]) {
        let desc = as_desc::<D3D12_SHADER_RESOURCE_VIEW_DESC, 10>(words);
        // SAFETY: a validated subrange of a live file texture, in our slot.
        unsafe { self.device.CreateShaderResourceView(t.resource(), Some(&desc), heap.at(slot)) };
    }

    pub(super) fn cancel_fade(&self, slot: u32) {
        if let Some(f) = &self.fades
            && f.status[slot as usize].swap(NONE, Release) == FADING
            && let Some(old) = f.take(slot)
        {
            old.retire(self);
        }
    }

    #[inline]
    pub(super) fn read_by_name(&self, slot: u32) -> bool {
        let Some(f) = &self.fades else { return false };
        let status = &f.status[slot as usize];
        let last = status.load(Acquire);
        if last <= FADING {
            return last == FADING;
        }
        let now = frame_stamp(self);
        last != now && status.compare_exchange(last, now, Relaxed, Relaxed) == Err(FADING)
    }

    pub(super) fn finish_fade(&self, slot: u32) {
        if self.read_by_name(slot)
            && let Some(f) = &self.fades
        {
            let _making = self.places.making(slot);
            f.finish(self, slot, frame_stamp(self));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: Source = Source { content: Content { path: 7, index: 1 }, mips: 10 };
    const VIEW: [u32; 10] = [98, 4, 0x1688, 0, 0, u32::MAX, 0, 0, 0, 0];

    #[test]
    fn quarter_second_in_both_directions() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        for (from, to) in [(0, 1), (3, 0), (1, 4)] {
            let way = Way::begin(from, None, to, start).unwrap();
            assert_eq!(way.at(at(0)), Some(from as f32));
            assert_eq!(way.at(at(125)), Some((from + to) as f32 / 2.0));
            assert!(way.at(at(249)).is_some());
            assert_eq!(way.at(at(250)), None);
            assert_eq!(way.at(at(3000)), None);
        }
        assert!(Way::begin(2, None, 2, start).is_none());
        let up = Way::begin(3, None, 0, start);
        assert_eq!(Way::begin(0, up, 0, at(125)), up);
        let reverse = Way::begin(0, up, 2, at(125)).unwrap();
        assert_eq!(reverse.at(at(125)), Some(1.5));
        assert_eq!(reverse.at(at(250)), Some(1.75));
        assert_eq!(reverse.at(at(375)), None);
        assert_eq!(Way::begin(0, up, 0, at(250)), None);
    }

    #[test]
    fn quantized_fade_levels_skip_unchanged_descriptor_writes() {
        assert_eq!(quantize(2.99, false), 2.875);
        assert_eq!(quantize(2.99, true), 2.75);
        assert_eq!(quantize(1.25, false), 1.25);
        assert_eq!(quantize(1.25, true), 1.25);

        let start = Instant::now();
        let way = Way::begin(2, None, 0, start).unwrap();
        let mut last = quantize(2.0, false);
        // 2 -> 0 over 250 ms = 0.008 mip/ms. Stepping by 5 ms crosses a 1/8 mip boundary roughly every 16 ms.
        let mut writes = 0;
        for ms in (5..250).step_by(5) {
            if let Some(Some(level)) = way.next_level(&mut last, start + Duration::from_millis(ms), false) {
                assert_eq!(level, last);
                writes += 1;
            }
        }
        assert!(writes <= 16 && writes >= 14, "native 1/8 mip writes={writes}");
        assert_eq!(way.next_level(&mut last, start + Duration::from_millis(250), false), None);

        // Under Wine (1/4 mip), writes drop by half again.
        let mut last_wine = quantize(2.0, true);
        let mut wine_writes = 0;
        for ms in (5..250).step_by(5) {
            if matches!(way.next_level(&mut last_wine, start + Duration::from_millis(ms), true), Some(Some(_))) {
                wine_writes += 1;
            }
        }
        assert!(wine_writes <= 8 && wine_writes >= 7, "wine 1/4 mip writes={wine_writes}");
    }

    #[test]
    fn file_resource_and_view_mips_have_distinct_origins() {
        let of = Levels::range(FILE, 8, &VIEW).unwrap();
        assert_eq!((of.first, of.last), (2, 9));
        assert_eq!(of.words(VIEW, 0.0), VIEW);
        let w = of.words(VIEW, 3.25);
        assert_eq!((w[4], w[5], f32::from_bits(w[7])), (1, u32::MAX, 1.25));
        let w = of.words(VIEW, 4.0);
        assert_eq!((w[4], w[7]), (2, 0));
        let w = of.words(VIEW, 3.99999);
        assert_eq!((w[4], f32::from_bits(w[7])), (1, 2.0 - 1.0 / 256.0));
        assert_eq!(of.words(VIEW, 40.0)[4], 7);

        let mut row = [98, 5, 0x1688, 0, 2, 6, 1, 3, 0, 4.5f32.to_bits()];
        let of = Levels::range(FILE, 9, &row).unwrap();
        assert_eq!((of.first, of.last), (3, 8));
        let w = of.words(row, 6.25);
        assert_eq!((w[4], w[5], w[7], f32::from_bits(w[9])), (5, 3, 3, 5.25));
        assert_eq!(of.words(row, 4.5)[9], row[9], "respect a stricter engine clamp");
        assert_eq!(of.words(row, 9.0)[5], 1);
        for count in [0, 8] {
            row[5] = count;
            assert!(Levels::range(FILE, 9, &row).is_none());
        }
        assert!(Levels::range(FILE, 11, &VIEW).is_none());
    }

    #[test]
    fn only_matching_block_compressed_pictures() {
        let fine = Levels::range(FILE, 10, &VIEW).unwrap();
        let coarse = Levels::range(FILE, 7, &VIEW).unwrap();
        assert!(fine.alike(&VIEW, coarse, &VIEW) && coarse.alike(&VIEW, fine, &VIEW));
        let mut other = fine;
        other.source.content.index += 1;
        assert!(!fine.alike(&VIEW, other, &VIEW));
        assert!(!fine.alike(&VIEW, Levels { last: 8, ..coarse }, &VIEW));
        assert!(!coarse.alike(&VIEW, coarse, &[99, 4, 0x1688, 0, 0, 7, 0, 0, 0, 0]));
        let short = Levels::range(FILE, 3, &VIEW).unwrap();
        assert!(!short.alike(&VIEW, short, &VIEW));
        for (word, value) in [(0, 28), (1, 8), (1, 9), (1, 10)] {
            let mut w = VIEW;
            w[word] = value;
            assert!(!fine.alike(&w, coarse, &w));
        }
        let row = [80, 5, 0x1688, 0, 0, u32::MAX, 0, 3, 0, 0];
        assert!(fine.alike(&row, coarse, &row));
        for word in [2, 6, 7, 8] {
            let mut other = row;
            other[word] += 1;
            assert!(!fine.alike(&row, coarse, &other));
        }
    }

    #[test]
    fn outgoing_allocations_obey_both_caps_and_never_wrap() {
        for (short, budget) in [(false, 256 << 20), (true, 32 << 20)] {
            let mut active = Active::default();
            assert!(active.admits(budget, short));
            assert!(!active.admits(budget + 1, short));
            active.bytes = budget - 1;
            assert!(active.admits(1, short));
            assert!(!active.admits(2, short));
            assert!(!active.admits(u64::MAX, short));
            active.bytes += 2;
            assert!(active.admits(0, short), "upgrades retain nothing");
            assert!(!active.admits(1, short));
        }
    }
}
