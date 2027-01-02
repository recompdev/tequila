//! Where records wait to be written: a ring of fixed size that any thread puts into and one thread empties.
//!
//! Whoever puts something in never waits. Is there no room, the record is dropped and counted. (A bounded queue after Dmitry Vyukov: each place has a
//! number that says whose turn it is.)
use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicU64, Ordering::*};

use crate::Kind;
use crate::kinds::MOST;

/// A record as it lies in memory.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Raw {
    pub kind: u16,
    pub fields: u16,
    /// Nanoseconds since the journal began.
    pub time: u64,
    /// The engine's frame it was in.
    pub frame: u64,
    pub words: [u64; MOST],
}

/// (128 bytes: two lines of the processor's cache, and never one of a neighbour's.)
#[repr(align(128))]
struct Place {
    turn: AtomicU64,
    raw: UnsafeCell<Raw>,
}

pub struct Store {
    places: Box<[Place]>,
    next: Line,
    dropped: Line,
    /// Where the one that empties it is. (Only that one writes it.)
    taken: Line,
}

/// A number on a line of the cache of its own.
#[repr(align(128))]
#[derive(Default)]
struct Line(AtomicU64);

// SAFETY: a place's record is touched only by the one whose turn its number says it is.
unsafe impl Sync for Store {}
// SAFETY: as above.
unsafe impl Send for Store {}

impl Store {
    /// Room for so many records, a power of two at the least.
    pub fn new(room: usize) -> Store {
        let empty = Raw { kind: 0, fields: 0, time: 0, frame: 0, words: [0; MOST] };
        let places = (0..room.max(2).next_power_of_two() as u64).map(|i| Place { turn: AtomicU64::new(i), raw: UnsafeCell::new(empty) }).collect();
        Store { places, next: Line::default(), dropped: Line::default(), taken: Line::default() }
    }

    fn place(&self, n: u64) -> &Place {
        &self.places[n as usize & (self.places.len() - 1)]
    }

    /// Puts a record in, or counts it as dropped.
    pub fn put<K: Kind>(&self, time: u64, frame: u64, record: &K) {
        let mut n = self.next.0.load(Relaxed);
        loop {
            let place = self.place(n);
            let turn = place.turn.load(Acquire);
            match turn.wrapping_sub(n) as i64 {
                0 => match self.next.0.compare_exchange_weak(n, n + 1, Relaxed, Relaxed) {
                    Ok(_) => {
                        // SAFETY: the number was this one's, and nobody else has got it: the place is ours until its turn moves on.
                        let raw = unsafe { &mut *place.raw.get() };
                        (raw.kind, raw.fields, raw.time, raw.frame) = (K::NUMBER, K::FIELDS as u16, time, frame);
                        record.words(&mut raw.words);
                        place.turn.store(n + 1, Release);
                        return;
                    }
                    Err(now) => n = now,
                },
                // What was put here a round ago is not written yet.
                ..0 => {
                    self.dropped.0.fetch_add(1, Relaxed);
                    return;
                }
                _ => n = self.next.0.load(Relaxed),
            }
        }
    }

    /// Hands over what is there, in the order in which it was put in. One thread at a time. `last`: nobody comes back for the rest, so what a
    /// thread was stopped in the middle of is left out and counted as dropped.
    pub fn empty(&self, last: bool, mut each: impl FnMut(&Raw)) {
        let mut n = self.taken.0.load(Relaxed);
        // (No more than were there at the beginning: others may put in as fast as this takes out.)
        let end = self.next.0.load(Acquire);
        while n < end {
            let place = self.place(n);
            if place.turn.load(Acquire) == n + 1 {
                // SAFETY: it was put in whole, and its place is given on only below.
                each(unsafe { &*place.raw.get() });
                place.turn.store(n + self.places.len() as u64, Release);
            } else if last {
                self.dropped.0.fetch_add(1, Relaxed);
            } else {
                break;
            }
            n += 1;
        }
        self.taken.0.store(n, Relaxed);
    }

    /// More than half full: whoever empties it had better hurry.
    pub fn is_filling(&self) -> bool {
        self.next.0.load(Relaxed).saturating_sub(self.taken.0.load(Relaxed)) > self.places.len() as u64 / 2
    }

    pub fn dropped(&self) -> u64 {
        self.dropped.0.load(Relaxed)
    }

    pub fn bytes(&self) -> u64 {
        size_of_val(&*self.places) as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::{CardMemory, HeldUp};
    use std::sync::atomic::AtomicBool;

    fn held(shown: u64, times: u64) -> HeldUp {
        HeldUp { shown, what: 0, longest: 0, together: 0, times }
    }

    fn all(store: &Store, last: bool) -> Vec<Raw> {
        let mut all = Vec::new();
        store.empty(last, |raw| all.push(*raw));
        all
    }

    #[test]
    fn a_full_one_drops_and_counts_and_goes_on_later() {
        let store = Store::new(4);
        (0..6).for_each(|i| store.put(i, 1, &held(i, 0)));
        assert_eq!(store.dropped(), 2);
        assert!(store.is_filling());
        let there = all(&store, false);
        assert_eq!(there.iter().map(|raw| raw.time).collect::<Vec<_>>(), [0, 1, 2, 3], "the first stay, in their order");
        assert!(!store.is_filling() && all(&store, false).is_empty());
        for round in 0..5 {
            store.put(round, 2, &held(round, 0));
            assert_eq!(all(&store, false).len(), 1);
        }
        assert_eq!(store.dropped(), 2);
    }

    #[test]
    fn a_record_comes_out_as_it_went_in() {
        let store = Store::new(8);
        store.put(5, 77, &CardMemory { used: 1, budget: 2, beside: 3, beside_budget: 4, moved_out: crate::UNKNOWN });
        let raw = all(&store, true)[0];
        assert_eq!((raw.kind, raw.fields, raw.time, raw.frame, &raw.words[..5]), (CardMemory::NUMBER, 5, 5, 77, &[1, 2, 3, 4, u64::MAX][..]));
        assert_eq!(size_of::<Place>(), 128);
    }

    #[test]
    fn many_threads_lose_nothing_uncounted_and_keep_their_order() {
        const THREADS: u64 = 8;
        const EACH: u64 = if cfg!(miri) { 100 } else { 50_000 };
        let (store, done) = (Store::new(256), AtomicBool::new(false));
        let mut got: Vec<Vec<u64>> = vec![Vec::new(); THREADS as usize];
        std::thread::scope(|scope| {
            let threads: Vec<_> = (0..THREADS)
                .map(|t| {
                    let store = &store;
                    scope.spawn(move || (0..EACH).for_each(|i| store.put(i, t, &held(t, i))))
                })
                .collect();
            let taker = scope.spawn(|| {
                loop {
                    let end = done.load(Acquire);
                    store.empty(end, |raw| {
                        assert_eq!((raw.kind, raw.words[0], raw.words[4]), (HeldUp::NUMBER, raw.frame, raw.time), "a record in pieces");
                        got[raw.frame as usize].push(raw.time);
                    });
                    if end {
                        return;
                    }
                }
            });
            threads.into_iter().for_each(|t| t.join().unwrap());
            done.store(true, Release);
            taker.join().unwrap();
        });
        assert!(got.iter().all(|one| one.is_sorted_by(|a, b| a < b)));
        let there: usize = got.iter().map(Vec::len).sum();
        assert!(there > 0);
        assert_eq!(there as u64 + store.dropped(), THREADS * EACH);
    }

    #[test]
    fn at_the_end_what_a_thread_never_finished_holds_nobody_up() {
        let store = Store::new(8);
        store.put(1, 0, &held(1, 0));
        // (A thread that got its place and was stopped.)
        store.next.0.fetch_add(1, Relaxed);
        store.put(3, 0, &held(3, 0));
        assert_eq!(all(&store, false).len(), 1);
        assert_eq!(all(&store, true)[0].time, 3);
        assert_eq!(store.dropped(), 1);
    }
}
