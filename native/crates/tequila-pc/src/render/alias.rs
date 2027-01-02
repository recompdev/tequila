//! Render targets that take turns in one piece of the card's memory, and which targets nothing is left of (`LARP_PC_TARGET_ALIASING=1`, off by
//! itself; `LARP_PC_DEAD_BY_PAGES`, `LARP_PC_FREE_DEAD_TARGETS`, `LARP_PC_FREE_DEAD_PROACTIVE` and `LARP_PC_LAZY_UAV_BIRTH`).
//!
//! The engine lays the same pages of its pool behind targets that are never needed at the same time (`system/memory.rs`, `pool_pages_of`). Here each
//! target has memory of its own. Both parts of this go by those pages:
//!
//! * **What is dead.** A target all of whose pages others were written on since has no texel left on the console, so its memory can go until something
//!   is done with it again ([`buried`]; [`written_over`] goes by addresses).
//! * **What can share.** Targets that lie over one another in the pool may lie in one heap (`CreatePlacedResource2`, resource heap tier 2). Whoever's
//!   turn it is begins with a barrier from `UNDEFINED` that discards what was there ([`activation`]), behind one that waits for everything.
//!
//! Based on Xiaohu (`larpxiaohu/xiaohu-launcher` v4.2.4 and v4.3.0, GPL-3.0-or-later): `render/alias.rs`, `render/stale.rs` and the pages' books in
//! `system/memory.rs`. What is different here, and why:
//!
//! * Lists are recorded by several threads at once, so the order in which they are recorded says nothing about the order in which the card runs them,
//!   and who had the heap last is not known then. So only a target that one segment a frame writes takes part ([`Watch`]): in there both orders are the
//!   same. It is watched in memory of its own for [`CALM`] frames first. One that breaks the rule later gets memory of its own back.
//! * Every two of a heap have to share pages. (It is not enough that each shares some with the heap's: the first and the third could be needed at once.)
//! * A heap goes with the last target in it.
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;

pub(super) const SWITCH: &str = "LARP_PC_TARGET_ALIASING";

/// Smaller ones are not worth a heap of their own.
pub(super) const LEAST: u64 = 2 << 20;
/// A heap is at the most so many times as large as any target in it.
const WASTE: u64 = 2;
/// A target is written by one segment a frame for so many frames before it may share.
const CALM: u32 = 300;
/// ... and was written within so many.
const LATELY: u32 = 2;
/// Where targets begin in a heap, and what heaps are multiples of.
const STEP: u64 = D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT as u64;

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_ON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `LARP_PC_TARGET_ALIASING=1`. Off by itself: no run has shown it yet.
pub(super) fn enabled() -> bool {
    #[cfg(test)]
    if TEST_ON.get() {
        return true;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on(SWITCH);
        if on {
            tracing::info!("PC renderer: targets that are never needed at once share memory ({SWITCH}=1)");
        }
        on
    })
}

/// Frames of the textures' books, for whoever writes one where those are not at hand.
static FRAME: AtomicU32 = AtomicU32::new(1);

#[inline]
pub(crate) fn now() -> u32 {
    FRAME.load(Relaxed)
}

pub(super) fn frame_ended() {
    FRAME.fetch_add(1, Relaxed);
}

/// Targets, depth and textures shaders write may lie in one heap.
fn tier_2(device: &ID3D12Device10) -> bool {
    let mut said = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
    // SAFETY: a plain query into our own structure.
    unsafe { device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS, (&raw mut said).cast(), size_of_val(&said) as u32) }.is_ok()
        && said.ResourceHeapTier.0 >= D3D12_RESOURCE_HEAP_TIER_2.0
}

// ---- Who writes a target -------------------------------------------------------------------------------------------------------------------

/// What is known of who writes a texture.
#[derive(Default)]
pub(crate) struct Watch {
    /// The frame it was last written in, by whatever (0: never).
    written: AtomicU32,
    /// The frame a segment last began to write it, and for how many frames that was one segment.
    began: AtomicU32,
    calm: AtomicU32,
    /// It is not to share memory.
    never: AtomicBool,
}

impl Watch {
    /// Something may write it from here on.
    #[inline]
    pub(crate) fn writes(&self) {
        let now = now();
        if self.written.load(Relaxed) != now {
            self.written.store(now, Relaxed);
        }
    }

    pub(super) fn written(&self) -> u32 {
        self.written.load(Relaxed)
    }

    /// A segment begins to write it.
    pub(super) fn begins(&self, now: u32) {
        if self.began.swap(now, Relaxed) == now {
            self.never();
        } else {
            self.calm.fetch_add(1, Relaxed);
        }
    }

    /// Somebody uses it in a way that does not allow sharing.
    pub(super) fn never(&self) {
        self.never.store(true, Relaxed);
    }

    pub(super) fn may_share(&self, now: u32) -> bool {
        !self.never.load(Relaxed) && self.calm.load(Relaxed) >= CALM && now.saturating_sub(self.began.load(Relaxed)) <= LATELY
    }

    /// It has been calm for long enough.
    #[cfg(test)]
    pub(super) fn is_calm(&self) {
        self.calm.store(CALM, Relaxed);
    }
}

// ---- A heap several targets share -----------------------------------------------------------------------------------------------------------

/// What a segment that begins to write a target in a shared heap has to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Turn {
    /// It may have been another's since: [`activation`].
    Discards,
    /// Nobody else had it since.
    Keeps,
    /// A second segment of the same frame. What the first wrote is to stay.
    Again,
}

pub(crate) struct Slot {
    heap: ID3D12Heap,
    bytes: u64,
    /// The textures that had it, by their numbers, and in which frame last.
    turns: Mutex<Vec<(u32, u32)>>,
    switches: AtomicU64,
    /// The rule does not hold for one of them: they part at the frame's end.
    broken: AtomicBool,
}

// SAFETY: D3D12 heaps are free-threaded.
unsafe impl Send for Slot {}
// SAFETY: as above.
unsafe impl Sync for Slot {}

impl Slot {
    fn new(device: &ID3D12Device10, bytes: u64) -> Option<Slot> {
        let bytes = bytes.next_multiple_of(STEP);
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: bytes,
            Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            Alignment: STEP,
            Flags: D3D12_HEAP_FLAG_NONE,
        };
        let mut heap: Option<ID3D12Heap> = None;
        // SAFETY: a plain creation.
        if let Err(why) = unsafe { device.CreateHeap(&desc, &mut heap) } {
            tracing::warn!(%why, "PC renderer: no heap for targets that share");
        }
        Some(Slot { heap: heap?, bytes, turns: Mutex::default(), switches: AtomicU64::new(0), broken: AtomicBool::new(false) })
    }

    /// A segment begins to write texture `id` in frame `now`. Which of two comes first within a frame is not known here, so one that was there in the
    /// same frame as this one was last counts as later.
    pub(super) fn turn(&self, id: u32, now: u32) -> Turn {
        let turn = turn(&mut held(&self.turns), id, now);
        match turn {
            Turn::Discards => _ = self.switches.fetch_add(1, Relaxed),
            Turn::Again => self.breaks(),
            Turn::Keeps => {}
        }
        turn
    }

    pub(super) fn breaks(&self) {
        self.broken.store(true, Relaxed);
    }

    pub(super) fn is_broken(&self) -> bool {
        self.broken.load(Relaxed)
    }

    /// Whose texels are in it: the one that was there last, if that is sure.
    pub(super) fn owner(&self) -> Option<u32> {
        owner(&held(&self.turns))
    }
}

fn turn(all: &mut Vec<(u32, u32)>, id: u32, now: u32) -> Turn {
    let others = all.iter().filter(|t| t.0 != id).map(|t| t.1).max();
    let Some(mine) = all.iter_mut().find(|t| t.0 == id) else {
        all.push((id, now));
        return Turn::Discards;
    };
    let last = std::mem::replace(&mut mine.1, now);
    if last == now {
        Turn::Again
    } else if others.is_some_and(|others| others >= last) {
        Turn::Discards
    } else {
        Turn::Keeps
    }
}

fn owner(all: &[(u32, u32)]) -> Option<u32> {
    let last = all.iter().map(|t| t.1).max()?;
    let mut these = all.iter().filter(|t| t.1 == last);
    let one = these.next()?.0;
    these.next().is_none().then_some(one)
}

/// What stands in front of a target's turn: everything before is over, and nothing of what the memory held counts (so that what the card keeps beside
/// the texels, for compression and clears, is valid). `to`: the layout it goes to, and how it is used there.
pub(super) fn activation(
    resource: usize,
    (layout, sync, access): (D3D12_BARRIER_LAYOUT, D3D12_BARRIER_SYNC, D3D12_BARRIER_ACCESS),
) -> (D3D12_GLOBAL_BARRIER, D3D12_TEXTURE_BARRIER) {
    let texture = D3D12_TEXTURE_BARRIER {
        SyncBefore: D3D12_BARRIER_SYNC_ALL,
        SyncAfter: sync,
        AccessBefore: D3D12_BARRIER_ACCESS_NO_ACCESS,
        AccessAfter: access,
        LayoutBefore: D3D12_BARRIER_LAYOUT_UNDEFINED,
        LayoutAfter: layout,
        // SAFETY: the texture's own pointer, which whoever calls keeps alive; it is only lent (nothing counts it).
        pResource: unsafe { std::mem::transmute::<usize, std::mem::ManuallyDrop<Option<ID3D12Resource>>>(resource) },
        Subresources: D3D12_BARRIER_SUBRESOURCE_RANGE { IndexOrFirstMipLevel: u32::MAX, ..Default::default() },
        Flags: D3D12_TEXTURE_BARRIER_FLAG_DISCARD,
    };
    (everything(), texture)
}

/// All before is over, and what it wrote is there for all that comes.
pub(super) fn everything() -> D3D12_GLOBAL_BARRIER {
    D3D12_GLOBAL_BARRIER {
        SyncBefore: D3D12_BARRIER_SYNC_ALL,
        SyncAfter: D3D12_BARRIER_SYNC_ALL,
        AccessBefore: D3D12_BARRIER_ACCESS_COMMON,
        AccessAfter: D3D12_BARRIER_ACCESS_COMMON,
    }
}

/// Puts such barriers into a list, in one call.
pub(super) fn put(list: &ID3D12GraphicsCommandList7, all: &D3D12_GLOBAL_BARRIER, textures: &[D3D12_TEXTURE_BARRIER]) {
    let groups = [
        D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: all } },
        D3D12_BARRIER_GROUP {
            Type: D3D12_BARRIER_TYPE_TEXTURE,
            NumBarriers: textures.len() as u32,
            Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: textures.as_ptr() },
        },
    ];
    // SAFETY: the barriers live for the call, and whoever calls keeps the textures.
    unsafe { list.Barrier(&groups) };
}

// ---- Who shares with whom ------------------------------------------------------------------------------------------------------------------

/// A target that may share: its object, its bytes on the card and its pages, rising.
#[derive(Clone, Debug)]
pub(super) struct Candidate {
    pub(super) object: usize,
    pub(super) bytes: u64,
    pub(super) pages: Arc<[u64]>,
}

/// Whether two rising lists have a number in common.
fn meet(a: &[u64], b: &[u64]) -> bool {
    let (mut i, mut j) = (0, 0);
    while let (Some(x), Some(y)) = (a.get(i), b.get(j)) {
        match x.cmp(y) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => return true,
        }
    }
    false
}

/// Groups of two or more that can take turns in a heap as large as the first, by their places in `all`. Every two of a group share pages.
pub(super) fn groups(all: &[Candidate]) -> Vec<Vec<usize>> {
    let mut order: Vec<usize> = (0..all.len()).filter(|&n| all[n].bytes >= LEAST && !all[n].pages.is_empty()).collect();
    order.sort_unstable_by_key(|&n| (std::cmp::Reverse(all[n].bytes), all[n].object));
    let mut found: Vec<Vec<usize>> = Vec::new();
    for n in order {
        let fits = |group: &&mut Vec<usize>| {
            group.first().is_some_and(|&first| all[first].bytes <= all[n].bytes.saturating_mul(WASTE)) && group.iter().all(|&m| meet(&all[m].pages, &all[n].pages))
        };
        match found.iter_mut().find(fits) {
            Some(group) => group.push(n),
            None => found.push(vec![n]),
        }
    }
    found.retain(|group| group.len() > 1);
    found
}

struct Group {
    bytes: u64,
    slot: Weak<Slot>,
}

#[derive(Default)]
struct Books {
    groups: Vec<Group>,
    /// Of an object that is to share: which group, and the pages it was chosen by.
    of: HashMap<usize, (usize, Arc<[u64]>)>,
    never: HashSet<usize>,
}

/// The heaps, and who is to lie in them.
#[derive(Default)]
pub(crate) struct Pool {
    tier_2: bool,
    books: Mutex<Books>,
    /// Targets that were put into a heap another lay in, and their bytes; and how often targets parted.
    shared: [AtomicU64; 2],
    parted: AtomicU64,
}

impl Pool {
    pub(super) fn new(device: &ID3D12Device10) -> Pool {
        Pool { tier_2: enabled() && tier_2(device), ..Default::default() }
    }

    /// Whether targets may share now: all that uses them runs on one queue, one thing after the other. (The end of a frame that runs beside the next
    /// one reads targets while others are written, and knows nothing of who shares: [`super::overlap`].)
    pub(super) fn ready(&self) -> bool {
        #[cfg(test)]
        if TEST_ON.get() {
            return self.tier_2;
        }
        self.tier_2 && enabled() && crate::engine::threads::expanded() && !super::overlap::wanted()
    }

    /// These are to lie in one heap when they are made again.
    pub(super) fn adopt(&self, these: &[&Candidate]) {
        let Some(bytes) = these.iter().map(|c| c.bytes).max() else { return };
        let mut books = held(&self.books);
        let n = books.groups.len();
        books.groups.push(Group { bytes, slot: Weak::new() });
        books.of.extend(these.iter().map(|c| (c.object, (n, c.pages.clone()))));
    }

    /// Whether it is settled already where the object lies.
    pub(super) fn knows(&self, object: usize) -> bool {
        let books = held(&self.books);
        books.never.contains(&object) || books.of.contains_key(&object)
    }

    /// The object has memory of its own from now on. (Until the engine gives it up: [`Self::forget`].)
    pub(super) fn refuse(&self, object: usize) {
        let mut books = held(&self.books);
        books.of.remove(&object);
        books.never.insert(object);
    }

    /// The engine gave the object up: its address may be another's.
    pub(super) fn forget(&self, object: usize) {
        if self.tier_2 {
            let mut books = held(&self.books);
            books.of.remove(&object);
            books.never.remove(&object);
        }
    }

    pub(super) fn parted(&self) {
        self.parted.fetch_add(1, Relaxed);
    }

    /// The object's texture in the heap of its group, with nothing in it that counts; whether others lie there already. `None`: it is to have memory of
    /// its own.
    #[expect(clippy::too_many_arguments, reason = "what a texture is made of")]
    pub(super) fn place(
        &self,
        device: &ID3D12Device10,
        object: usize,
        pages: &[u64],
        desc: &D3D12_RESOURCE_DESC1,
        layout: D3D12_BARRIER_LAYOUT,
        casts: &[DXGI_FORMAT],
        clear: Option<&D3D12_CLEAR_VALUE>,
    ) -> Option<(ID3D12Resource, Arc<Slot>, bool)> {
        // SAFETY: a plain query.
        let info = unsafe { device.GetResourceAllocationInfo2(0, 1, desc, None) };
        let (slot, shared) = {
            let mut books = held(&self.books);
            let (n, chosen_by) = books.of.get(&object)?;
            let n = *n;
            if **chosen_by != *pages {
                // (The engine laid other pages behind it meanwhile.)
                books.of.remove(&object);
                return None;
            }
            let group = books.groups.get_mut(n)?;
            if info.SizeInBytes > group.bytes || info.Alignment > STEP {
                return None;
            }
            match group.slot.upgrade() {
                Some(slot) => (slot, true),
                None => {
                    let slot = Arc::new(Slot::new(device, group.bytes)?);
                    group.slot = Arc::downgrade(&slot);
                    (slot, false)
                }
            }
        };
        if slot.is_broken() {
            return None;
        }
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: the heap has room for it from its beginning; the description and the lists live for the call.
        let r = unsafe {
            device.CreatePlacedResource2(&slot.heap, 0, desc, layout, clear.map(std::ptr::from_ref), (!casts.is_empty()).then_some(casts), &mut made)
        };
        if let Err(why) = r {
            tracing::warn!(%why, "PC renderer: a target does not go into a shared heap and has memory of its own");
        }
        let made = made?;
        if shared {
            self.shared[0].fetch_add(1, Relaxed);
            self.shared[1].fetch_add(info.SizeInBytes, Relaxed);
        }
        Some((made, slot, shared))
    }

    pub(super) fn line(&self) -> String {
        if !enabled() {
            return String::new();
        }
        let (heaps, bytes, switches) = held(&self.books).groups.iter().filter_map(|g| g.slot.upgrade()).fold((0, 0, 0), |(n, bytes, switches), slot| {
            (n + 1, bytes + slot.bytes, switches + slot.switches.load(Relaxed))
        });
        format!(
            "; shared memory: {heaps} heaps with {} MiB, {} targets with {} MiB put where another lay so far, {switches} turns, {} times they parted ({SWITCH}=1{})",
            bytes >> 20,
            self.shared[0].load(Relaxed),
            self.shared[1].load(Relaxed) >> 20,
            self.parted.load(Relaxed),
            if self.ready() { "" } else { ", at rest: more than one queue, or no tier 2" }
        )
    }
}

// ---- What nothing is left of ---------------------------------------------------------------------------------------------------------------

/// Where the engine has a texture (`at`, `bytes`; 0: nobody knows), the pages behind it, rising, and when it was last written.
#[derive(Clone, Debug, Default)]
pub(super) struct Lies {
    pub(super) at: u64,
    pub(super) bytes: u64,
    pub(super) pages: Option<Arc<[u64]>>,
    pub(super) written: u32,
}

/// Whether another of `all` was written over it at the same addresses since it was written itself: nothing whole is left of it on the console.
pub(super) fn written_over(all: &[Lies], of: &Lies) -> bool {
    let known = |l: &Lies| l.at != 0 && l.bytes != 0;
    known(of) && all.iter().any(|o| known(o) && o.written > of.written && o.at < of.at.saturating_add(of.bytes) && of.at < o.at.saturating_add(o.bytes))
}

/// Of which of these nothing at all is left: every page was written by another since. `since`: the frame up to which others may have lain on other pages
/// than now; what was written until then says nothing.
pub(super) fn buried(all: &[Lies], since: u32) -> Vec<bool> {
    let most = all.iter().filter_map(|l| l.pages.as_ref()?.last().copied()).max().unwrap_or(0) as usize;
    let mut last = vec![0u32; most + 1];
    for l in all {
        for &page in l.pages.iter().flat_map(|pages| pages.iter()) {
            let at = &mut last[page as usize];
            *at = l.written.max(*at);
        }
    }
    let gone = |l: &Lies| l.pages.as_ref().is_some_and(|pages| !pages.is_empty() && pages.iter().all(|&page| last[page as usize] > l.written.max(since)));
    all.iter().map(gone).collect()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::render::testgpu::Gpu;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::core::Interface;

    /// (A target here is cleared to another colour each time, which the debug layer calls slow, and it has a hint for lists of barriers alone.)
    pub(in super::super) fn but_hints(said: Vec<String>) -> Vec<String> {
        said.into_iter().filter(|said| !["clear operation is typically slower", "recorded only Barrier commands"].iter().any(|hint| said.contains(hint))).collect()
    }

    fn candidate(object: usize, mib: u64, pages: &[u64]) -> Candidate {
        Candidate { object, bytes: mib << 20, pages: pages.into() }
    }

    #[test]
    fn it_is_off_by_itself() {
        if std::env::var_os(SWITCH).is_none() {
            assert!(!enabled());
        }
    }

    #[test]
    fn every_two_of_a_group_share_pages() {
        // The first and the third share none, though both share some with the second.
        let chain = [candidate(1, 8, &[1, 2, 3]), candidate(2, 8, &[3, 4, 5]), candidate(3, 8, &[5, 6, 7])];
        assert_eq!(groups(&chain), [vec![0, 1]]);
        let all = [candidate(1, 8, &[1, 2, 9]), candidate(2, 8, &[2, 3, 9]), candidate(3, 8, &[3, 4, 9])];
        assert_eq!(groups(&all), [vec![0, 1, 2]]);
        assert!(groups(&[candidate(1, 8, &[1, 2]), candidate(2, 8, &[3, 4])]).is_empty());
    }

    #[test]
    fn small_ones_and_ones_of_another_size_stay_out() {
        assert!(groups(&[candidate(1, 8, &[1]), candidate(2, 1, &[1])]).is_empty(), "too small");
        assert!(groups(&[candidate(1, 16, &[1]), candidate(2, 7, &[1])]).is_empty(), "more than half of the heap would lie idle");
        // The heap is as large as the largest, whatever the order.
        assert_eq!(groups(&[candidate(1, 8, &[1]), candidate(2, 16, &[1])]), [vec![1, 0]]);
        assert!(groups(&[candidate(1, 8, &[]), candidate(2, 8, &[])]).is_empty(), "nobody knows their pages");
    }

    #[test]
    fn whoever_may_have_been_there_since_is_discarded() {
        let mut all = Vec::new();
        assert_eq!(turn(&mut all, 1, 10), Turn::Discards, "nothing was ever there");
        assert_eq!(turn(&mut all, 2, 10), Turn::Discards);
        // Both were there in each frame, in whatever order they were recorded: neither may count on its texels.
        for (now, order) in [(11, [1, 2]), (12, [2, 1]), (13, [1, 2])] {
            assert_eq!(order.map(|id| turn(&mut all, id, now)), [Turn::Discards; 2], "{now}");
        }
        // The second is not there any more: the first goes on with what it has, after one more time.
        assert_eq!([14, 15, 16].map(|now| turn(&mut all, 1, now)), [Turn::Discards, Turn::Keeps, Turn::Keeps]);
        assert_eq!(owner(&all), Some(1));
        assert_eq!(turn(&mut all, 1, 16), Turn::Again, "a second segment in one frame");
        assert_eq!(turn(&mut all, 2, 16), Turn::Discards);
        assert_eq!(owner(&all), None, "nobody knows who came last");
        assert_eq!(owner(&[]), None);
    }

    #[test]
    fn a_target_shares_only_after_calm_frames_with_one_writer() {
        let watch = Watch::default();
        assert!(!watch.may_share(0));
        (1..CALM).for_each(|now| watch.begins(now));
        assert!(!watch.may_share(CALM - 1));
        watch.begins(CALM);
        assert!(watch.may_share(CALM) && watch.may_share(CALM + LATELY) && !watch.may_share(CALM + LATELY + 1));
        watch.begins(CALM);
        assert!(!watch.may_share(CALM), "two segments wrote it in one frame");
        (CALM + 1..3 * CALM).for_each(|now| watch.begins(now));
        assert!(!watch.may_share(3 * CALM - 1), "for good");
    }

    #[test]
    fn a_turn_begins_with_a_wait_for_all_and_a_discard() {
        let to = (D3D12_BARRIER_LAYOUT_RENDER_TARGET, D3D12_BARRIER_SYNC_RENDER_TARGET, D3D12_BARRIER_ACCESS_RENDER_TARGET);
        let (all, texture) = activation(0, to);
        assert_eq!((all.SyncBefore, all.SyncAfter), (D3D12_BARRIER_SYNC_ALL, D3D12_BARRIER_SYNC_ALL));
        assert_eq!((texture.LayoutBefore, texture.AccessBefore), (D3D12_BARRIER_LAYOUT_UNDEFINED, D3D12_BARRIER_ACCESS_NO_ACCESS));
        assert_eq!((texture.LayoutAfter, texture.SyncAfter, texture.AccessAfter), to);
        assert_eq!(texture.Flags, D3D12_TEXTURE_BARRIER_FLAG_DISCARD);
        assert_eq!(texture.Subresources.IndexOrFirstMipLevel, u32::MAX);
    }

    #[test]
    fn a_target_is_buried_when_others_were_written_on_all_of_its_pages() {
        let lies = |pages: &[u64], written: u32| Lies { at: 1, bytes: 1, pages: Some(pages.into()), written };
        let (one, half, rest) = ([1, 2, 3, 4], [1, 2], [3, 4, 5]);
        assert_eq!(buried(&[lies(&one, 100), lies(&half, 101), lies(&rest, 101)], 0), [true, false, false], "two together cover it");
        for others in [vec![lies(&half, 101)], vec![lies(&half, 101), lies(&rest, 99)], vec![lies(&half, 101), lies(&rest, 100)]] {
            let all: Vec<Lies> = std::iter::once(lies(&one, 100)).chain(others).collect();
            assert!(!buried(&all, 0)[0], "a page of it is left");
        }
        // The pages lie as they do from frame 101 on: what was written until then may have been elsewhere.
        let all = [lies(&one, 100), lies(&half, 102), lies(&rest, 102)];
        assert_eq!((buried(&all, 101)[0], buried(&all, 102)[0]), (true, false));
        assert_eq!(buried(&[Lies { written: 1, ..Default::default() }, lies(&[], 1), lies(&one, 9)], 0), [false; 3]);
        assert!(buried(&[], 0).is_empty());
    }

    #[test]
    fn written_over_goes_by_addresses() {
        let lies = |at: u64, bytes: u64, written: u32| Lies { at, bytes, pages: None, written };
        let one = lies(0x10_0000, 0x4_0000, 100);
        assert!(written_over(&[one.clone(), lies(0x13_0000, 0x1_0000, 101)], &one), "its last page is enough");
        for other in [lies(0x14_0000, 0x1_0000, 101), lies(0x10_0000, 0x4_0000, 100), lies(0, u64::MAX, 101), lies(0x10_0000, 0, 101)] {
            assert!(!written_over(&[one.clone(), other.clone()], &one), "{other:?}");
        }
    }

    /// Two colours and a depth texture take turns in one heap, and each is what was last written into it.
    #[test]
    fn targets_take_turns_in_one_heap_and_the_card_does_not_complain() {
        let Some(gpu) = Gpu::get() else { return };
        let device: ID3D12Device10 = gpu.device.cast().expect("the device");
        if !tier_2(&device) {
            return;
        }
        TEST_ON.set(true);
        let pool = Pool::new(&device);
        let desc = |format, flags| D3D12_RESOURCE_DESC1 {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: 1024,
            Height: 1024,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: flags,
            ..Default::default()
        };
        let descs = [
            desc(DXGI_FORMAT_R8G8B8A8_UNORM, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET),
            desc(DXGI_FORMAT_R8G8B8A8_UNORM, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET),
            desc(DXGI_FORMAT_D32_FLOAT, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL),
        ];
        // SAFETY: plain queries.
        let bytes = descs.each_ref().map(|d| unsafe { device.GetResourceAllocationInfo2(0, 1, d, None) }.SizeInBytes);
        let pages: Arc<[u64]> = (100..164).collect();
        let all: Vec<Candidate> = (0..3).map(|n| Candidate { object: 0x1_0000 * (n + 1), bytes: bytes[n], pages: pages.clone() }).collect();
        assert_eq!(groups(&all).concat().len(), 3);
        pool.adopt(&all.iter().collect::<Vec<_>>());
        let place = |n: usize, pages: &[u64]| pool.place(&device, all[n].object, pages, &descs[n], D3D12_BARRIER_LAYOUT_COMMON, &[], None);
        let [a, b, c] = [0, 1, 2].map(|n| place(n, &pages).expect("placed"));
        assert!(Arc::ptr_eq(&a.1, &b.1) && Arc::ptr_eq(&a.1, &c.1) && [a.2, b.2, c.2] == [false, true, true]);

        // SAFETY: plain creations, and views of live textures in heaps with room for them.
        let (_heaps, [colour_a, colour_b], depth) = unsafe {
            let of = |kind, count| {
                let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: count, ..Default::default() };
                gpu.device.CreateDescriptorHeap::<ID3D12DescriptorHeap>(&desc).expect("a heap")
            };
            let heaps = [of(D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 2), of(D3D12_DESCRIPTOR_HEAP_TYPE_DSV, 1)];
            let first = heaps[0].GetCPUDescriptorHandleForHeapStart();
            let second = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: first.ptr + gpu.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV) as usize };
            let depth = heaps[1].GetCPUDescriptorHandleForHeapStart();
            gpu.device.CreateRenderTargetView(&a.0, None, first);
            gpu.device.CreateRenderTargetView(&b.0, None, second);
            gpu.device.CreateDepthStencilView(&c.0, None, depth);
            (heaps, [first, second], depth)
        };
        let target = (D3D12_BARRIER_LAYOUT_RENDER_TARGET, D3D12_BARRIER_SYNC_RENDER_TARGET, D3D12_BARRIER_ACCESS_RENDER_TARGET);
        let tested = (D3D12_BARRIER_LAYOUT_DEPTH_STENCIL_WRITE, D3D12_BARRIER_SYNC_DEPTH_STENCIL, D3D12_BARRIER_ACCESS_DEPTH_STENCIL_WRITE);
        let rows = crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 4096 * 1024, D3D12_RESOURCE_FLAG_NONE);
        let begin = |list: &ID3D12GraphicsCommandList7, r: &ID3D12Resource, to| {
            let (all, one) = activation(r.as_raw() as usize, to);
            put(list, &all, &[one]);
        };
        gpu.run(|list| {
            begin(list, &a.0, target);
            // SAFETY: a view of a live texture in its layout.
            unsafe { list.ClearRenderTargetView(colour_a, &[1.0, 0.0, 0.0, 1.0], None) };
            begin(list, &c.0, tested);
            // SAFETY: as above.
            unsafe { list.ClearDepthStencilView(depth, D3D12_CLEAR_FLAG_DEPTH, 1.0, 0, None) };
            begin(list, &b.0, target);
            // SAFETY: as above.
            unsafe { list.ClearRenderTargetView(colour_b, &[0.0, 0.25, 1.0, 1.0], None) };
            let home = D3D12_TEXTURE_BARRIER {
                SyncBefore: target.1,
                SyncAfter: D3D12_BARRIER_SYNC_ALL,
                AccessBefore: target.2,
                AccessAfter: D3D12_BARRIER_ACCESS_COMMON,
                LayoutBefore: target.0,
                LayoutAfter: D3D12_BARRIER_LAYOUT_COMMON,
                Flags: D3D12_TEXTURE_BARRIER_FLAG_NONE,
                ..activation(b.0.as_raw() as usize, target).1
            };
            put(list, &activation(0, target).0, &[home]);
        });
        gpu.copy_rows(&b.0, &rows, DXGI_FORMAT_R8G8B8A8_UNORM, [1024, 1024], 4096, false);
        let texels = gpu.read_buffer(&rows, 0, 4096 * 1024);
        assert!(texels.as_chunks::<4>().0.iter().all(|t| *t == [0, 64, 255, 255]), "what the last one wrote: {:?}", &texels[..4]);

        // Other pages, and one that is not to share: memory of their own.
        assert!(place(1, &[1, 2, 3]).is_none() && place(1, &pages).is_none());
        pool.refuse(all[2].object);
        assert!(pool.knows(all[2].object) && place(2, &pages).is_none());
        pool.forget(all[2].object);
        assert!(!pool.knows(all[2].object));
        // The heap goes with the last one in it.
        let heap = Arc::downgrade(&a.1);
        drop((a, b, c));
        assert!(heap.upgrade().is_none());
        TEST_ON.set(false);
        assert_eq!(but_hints(gpu.complaints()), Vec::<String>::new());
    }
}
