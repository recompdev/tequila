//! The way of a texture from the game's files to the screen: asked for, queued by the engine, waiting for a thread, read and unpacked, on the card. One record
//! for each change of its levels, when it is there ([`tequila_journal::kinds::TextureWay`]).
//!
//! Three sides know a part of it, and each by another name. The engine's queue has a slot, and only what it takes gets its lasting number here
//! ([`queued`]); Tequila's books of streamed textures (`render/files.rs`) have that number and a handle with a texture of the card's; the threads that read
//! know nothing but a place in memory, and say when they began on the thread that hands the bytes on ([`began`]).
use std::cell::Cell;
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tequila_journal::{UNKNOWN, note};

/// Asked for again after so long, it is a new wish.
const FORGOTTEN: Duration = Duration::from_secs(1);
/// So many are followed at once, and as many again of those before. (In a fast drive the engine queues 3,000 a second.)
const MOST: usize = 1 << 15;

static BEGAN: LazyLock<Instant> = LazyLock::new(Instant::now);

/// What a slot was asked for: the first time and the last (milliseconds since the beginning, and one), and how often the engine said not now.
struct Slot([AtomicU32; 3]);

static SLOTS: [Slot; 1 << 16] = [const { Slot([const { AtomicU32::new(0) }; 3]) }; 1 << 16];

fn now() -> u32 {
    BEGAN.elapsed().as_millis() as u32 + 1
}

/// The engine asks whether this slot's texture may be queued.
pub(super) fn asks(slot: u16, may: bool) {
    asked_at(&SLOTS[usize::from(slot)], now(), may);
}

fn asked_at(Slot([first, last, refused]): &Slot, now: u32, may: bool) {
    if last.swap(now, Relaxed).saturating_add(FORGOTTEN.as_millis() as u32) < now || first.load(Relaxed) == 0 {
        first.store(now, Relaxed);
        refused.store(0, Relaxed);
    }
    if !may {
        refused.fetch_add(1, Relaxed);
    }
}

/// For how many milliseconds it was asked for, and how often in vain. (Nobody asked: it was queued at once.) That wish is over.
fn asked_until(Slot([first, _, refused]): &Slot, now: u32) -> (u32, u32) {
    let since = first.swap(0, Relaxed);
    let refused = refused.swap(0, Relaxed);
    if since == 0 { (0, 0) } else { (now.saturating_sub(since), refused) }
}

/// When the engine queued a texture, for how long it had asked, and how often in vain.
#[derive(Clone, Copy)]
struct Queued {
    at: Instant,
    asked: Duration,
    refused: u64,
}

/// A change of a texture's levels on its way.
struct Way {
    texture: u64,
    queued: Option<Queued>,
    opened: Instant,
    /// Levels before (none: it was not there), then, and all it can have.
    had: Option<u32>,
    gets: u32,
    levels: u32,
    /// Bytes unpacked, pieces, when the first was begun and when the last was over.
    bytes: u64,
    reads: u64,
    began: Option<Instant>,
    over: Option<Instant>,
}

/// What was put in lately. Half of what the engine queues never comes to be read, and nobody says so: once the newer half is full the older one goes, whole.
/// Never by looking through all of them: with 16,384 in one table that took a third of a second of each frame (31 Dec, 00:16 drive).
struct Lately<K, V> {
    newer: HashMap<K, V>,
    older: HashMap<K, V>,
}

impl<K, V> Default for Lately<K, V> {
    fn default() -> Self {
        Self { newer: HashMap::new(), older: HashMap::new() }
    }
}

impl<K: Eq + Hash, V> Lately<K, V> {
    fn put(&mut self, key: K, value: V) {
        if self.newer.len() >= MOST {
            std::mem::swap(&mut self.newer, &mut self.older);
            self.newer.clear();
        }
        self.newer.insert(key, value);
    }

    fn at(&mut self, key: &K) -> Option<&mut V> {
        self.newer.get_mut(key).or_else(|| self.older.get_mut(key))
    }

    /// The last one put in with that key; one before it goes as well.
    fn take(&mut self, key: &K) -> Option<V> {
        let before = self.older.remove(key);
        self.newer.remove(key).or(before)
    }
}

#[derive(Default)]
struct Ways {
    /// By the texture's number.
    queued: Lately<u64, Queued>,
    /// By the handle and the card's texture that is filled for it.
    open: Lately<(u64, usize), Way>,
}

static WAYS: Mutex<Option<Ways>> = Mutex::new(None);

fn ways() -> MutexGuard<'static, Option<Ways>> {
    WAYS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A texture's number, the same in every session, as [`super::textures`] has it.
pub(super) fn number(path: u32, index: u32) -> u64 {
    u64::from(path) << 15 | u64::from(index)
}

/// The engine has put this slot's texture into its queue.
pub(super) fn queued(slot: u16, texture: u64) {
    let (asked, refused) = asked_until(&SLOTS[usize::from(slot)], now());
    let one = Queued { at: Instant::now(), asked: Duration::from_millis(asked.into()), refused: refused.into() };
    ways().get_or_insert_default().queued.put(texture, one);
}

// When the read began whose bytes this thread hands on.
thread_local! { static READ: Cell<Option<Instant>> = const { Cell::new(None) } }

/// See [`READ`].
pub(super) fn began(at: Instant) {
    READ.set(Some(at));
}

/// The same, for whoever takes the bytes. Once.
pub(super) fn read_began() -> Option<Instant> {
    READ.take()
}

/// A texture gets other levels. `whose`: the handle and the texture of the card's. Levels are counted from the coarsest.
pub(super) fn opens(whose: (u64, usize), (path, index): (u32, u32), had: Option<u32>, gets: u32, levels: u32) {
    let texture = number(path, index);
    let mut ways = ways();
    let Ways { queued, open } = ways.get_or_insert_default();
    let queued = queued.take(&texture);
    open.put(whose, Way { texture, queued, opened: Instant::now(), had, gets, levels, bytes: 0, reads: 0, began: None, over: None });
}

/// All bytes of one of its reads are there: so many, in so many pieces, the first of which was begun then.
pub(super) fn came(whose: (u64, usize), bytes: u64, pieces: u64, began: Option<Instant>) {
    if let Some(way) = ways().as_mut().and_then(|ways| ways.open.at(&whose)) {
        (way.bytes, way.reads, way.over) = (way.bytes + bytes, way.reads + pieces, Some(Instant::now()));
        way.began = [way.began, began].into_iter().flatten().min();
    }
}

/// The card has it already as `other`, which is shown for this handle in its place.
pub(super) fn is(whose: (u64, usize), other: usize) {
    if let Some(ways) = ways().as_mut()
        && let Some(way) = ways.open.take(&whose)
    {
        ways.open.put((whose.0, other), way);
    }
}

/// It is there for whoever draws, or (`ok`) came to nothing.
pub(super) fn arrives(whose: (u64, usize), ok: bool) {
    let Some(way) = ways().as_mut().and_then(|ways| ways.open.take(&whose)) else { return };
    if ok {
        told(&way, Instant::now());
    }
}

fn told(way: &Way, now: Instant) {
    let since = |from: Instant, to: Instant| to.saturating_duration_since(from).as_nanos() as u64;
    // (Nothing was read: it was on the card already, or became coarser.)
    let over = way.over.unwrap_or(way.opened);
    let began = way.began.unwrap_or(over).max(way.opened);
    note!(TextureWay {
        texture: way.texture,
        had: way.had.map_or(0, u64::from),
        gets: way.gets.into(),
        levels: way.levels.into(),
        bytes: way.bytes,
        reads: way.reads,
        refused: way.queued.map_or(UNKNOWN, |q| q.refused),
        asked: way.queued.map_or(UNKNOWN, |q| q.asked.as_nanos() as u64),
        queued: way.queued.map_or(UNKNOWN, |q| since(q.at, way.opened)),
        waited: since(way.opened, began),
        read: since(began, over),
        card: since(over, now),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wish_begins_anew_after_a_while() {
        let slot = Slot([const { AtomicU32::new(0) }; 3]);
        let is = || slot.0.each_ref().map(|n| n.load(Relaxed));
        asked_at(&slot, 100, false);
        asked_at(&slot, 1000, false);
        assert_eq!(is(), [100, 1000, 2]);
        asked_at(&slot, 1900, true);
        assert_eq!(is(), [100, 1900, 2]);
        asked_at(&slot, 5000, false);
        assert_eq!(is(), [5000, 5000, 1], "nobody asked for three seconds");
        assert_eq!([asked_until(&slot, 5300), asked_until(&slot, 5400)], [(300, 1), (0, 0)]);
    }

    #[test]
    fn what_never_comes_costs_nothing() {
        let mut lately = Lately::default();
        let began = Instant::now();
        (0..40 * MOST).for_each(|n| lately.put(n, n));
        assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
        assert!(lately.newer.len() <= MOST && lately.older.len() <= MOST);
        assert_eq!([39 * MOST + 5, 38 * MOST + 5, 37 * MOST + 5].map(|n| lately.take(&n)), [Some(39 * MOST + 5), Some(38 * MOST + 5), None]);
    }

    #[test]
    fn of_two_with_one_key_the_last_counts() {
        let mut lately = Lately::default();
        lately.put(0, 'a');
        (1..=MOST).for_each(|n| lately.put(n, '-'));
        assert_eq!(lately.at(&0), Some(&mut 'a'), "in the older half");
        lately.put(0, 'b');
        assert_eq!([lately.take(&0), lately.take(&0)], [Some('b'), None]);
    }

    #[test]
    fn a_read_is_told_to_one_only() {
        let at = Instant::now();
        began(at);
        assert_eq!([read_began(), read_began()], [Some(at), None]);
    }

    #[test]
    fn a_texture_has_one_number_everywhere() {
        assert_eq!(number(3, 5), 3 << 15 | 5);
    }
}
