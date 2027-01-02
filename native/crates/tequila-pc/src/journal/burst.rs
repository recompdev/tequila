//! A second in which everything the card is given is written down: each draw and dispatch, each read of a file as it is over, and on one clock when the card
//! was at each part of each list. On level 4, right after a mark ([`super::mark`]). It costs time itself, so the reader leaves it out of what it says of speed.
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use tequila_journal::kinds::Drawn;
use tequila_journal::{UNKNOWN, fact, note, wants};

/// For the file: what was given to the card.
pub(super) const WORKS: [&str; 7] =
    ["vertices", "vertices by a list", "groups of meshlets", "vertices, as the card says", "vertices by a list, as the card says", "groups of meshlets, as the card says", "computing"];

/// So long, and no fewer frames than that.
const LASTS: Duration = Duration::from_secs(1);
const FRAMES: u64 = 5;
/// So many frames after the mark it begins. (The picture of the mark holds the first ones up. What was before it is kept anyway, [`super::kept`].)
const AFTER: u32 = 2;
/// So many frames behind its last one the card may still be at its lists.
const BEHIND: u32 = 5;

/// The mark that asked for one, and frames until it begins.
static ASKED: AtomicU64 = AtomicU64::new(0);
static UNTIL: AtomicU32 = AtomicU32::new(0);
static ON: AtomicBool = AtomicBool::new(false);
/// Frames for which the card's times are still wanted; the most there is: as long as it is on.
static CARD: AtomicU32 = AtomicU32::new(0);
/// The one that is on: its mark, since when, and its frames so far.
static NOW: Mutex<Option<(u64, Instant, u64)>> = Mutex::new(None);

pub(super) fn asked(mark: u64) {
    if wants::<Drawn>() {
        super::stages::begins(mark);
        UNTIL.store(AFTER, Relaxed);
        ASKED.store(mark, Relaxed);
    }
}

#[inline]
pub(super) fn on() -> bool {
    ON.load(Relaxed)
}

/// Whether the lists the card is through with are to be kept.
#[inline]
pub(super) fn card() -> bool {
    CARD.load(Relaxed) != 0
}

/// A frame of the engine's is over.
pub(super) fn frame() {
    if on() {
        let mut now = NOW.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((mark, since, frames)) = now.as_mut() else { return };
        *frames += 1;
        if *frames >= FRAMES && since.elapsed() >= LASTS {
            note!(Burst { mark: *mark, frames: *frames, lasted: since.elapsed().as_nanos() as u64 });
            ON.store(false, Relaxed);
            CARD.store(BEHIND, Relaxed);
            super::kept::burst_over();
            super::stages::burst_over(*mark);
            *now = None;
        }
        return;
    }
    if card() {
        CARD.fetch_sub(1, Relaxed);
    }
    if ASKED.load(Relaxed) != 0 && UNTIL.fetch_sub(1, Relaxed) <= 1 {
        let mark = ASKED.swap(0, Relaxed);
        super::kept::burst_begins(mark);
        *NOW.lock().unwrap_or_else(PoisonError::into_inner) = Some((mark, Instant::now(), 0));
        CARD.store(u32::MAX, Relaxed);
        ON.store(true, Relaxed);
        super::near::begins();
    }
}

/// The journal has ended.
pub(super) fn nobody_asks() {
    if card() {
        ON.store(false, Relaxed);
        CARD.store(0, Relaxed);
        super::kept::burst_over();
    }
}

type Numbers = HashMap<(&'static str, u64), u64>;

/// The number of something that has a name in the file; the name is worked out the first time. (Each thread remembers those it has asked for.)
pub(super) fn number(what: &'static str, key: u64, name: impl FnOnce() -> String) -> u64 {
    static ALL: Mutex<Option<Numbers>> = Mutex::new(None);
    thread_local! { static OWN: RefCell<Numbers> = RefCell::default() }
    if let Some(number) = OWN.with_borrow(|own| own.get(&(what, key)).copied()) {
        return number;
    }
    let mut all = ALL.lock().unwrap_or_else(PoisonError::into_inner);
    let all = all.get_or_insert_default();
    let next = all.len() as u64 + 1;
    let number = *all.entry((what, key)).or_insert(next);
    if number == next {
        fact(&format!("{what} {number}"), &name());
    }
    OWN.with_borrow_mut(|own| own.insert((what, key), number));
    number
}

pub(super) fn key(of: impl Hash) -> u64 {
    let mut key = DefaultHasher::new();
    of.hash(&mut key);
    key.finish()
}

/// A key for a table of a thread's own, made in a few steps: each draw of a session asks for one.
#[derive(Default)]
pub(crate) struct Mix(u64);

impl Hasher for Mix {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for eight in bytes.chunks(8) {
            let mut word = [0; 8];
            word[..eight.len()].copy_from_slice(eight);
            self.write_u64(u64::from_le_bytes(word));
        }
    }

    fn write_u32(&mut self, n: u32) {
        self.write_u64(n.into());
    }

    fn write_u64(&mut self, n: u64) {
        let mixed = u128::from(self.0 ^ n ^ 0x9e37_79b9_7f4a_7c15) * 0x9fb2_1c65_1e98_df25_u128;
        self.0 = (mixed as u64) ^ (mixed >> 64) as u64;
    }
}

/// [`numbers`], which a thread mostly remembers by a [`Mix`] of the programs and the targets.
pub(super) fn quickly(mix: u64, slow: impl FnOnce() -> (u64, u64)) -> (u64, u64) {
    const PLACES: usize = 1 << 12;
    thread_local! { static KNOWN: RefCell<Vec<(u64, (u64, u64))>> = const { RefCell::new(Vec::new()) } }
    KNOWN.with_borrow_mut(|known| {
        if known.is_empty() {
            known.resize(PLACES, (0, (0, 0)));
        }
        let place = &mut known[mix as usize % PLACES];
        if place.0 != mix || mix == 0 {
            *place = (mix, slow());
        }
        place.1
    })
}

/// Something given to the card.
pub(crate) struct Given {
    /// The list's place, which it has until the card is through with it.
    pub(crate) list: usize,
    /// One of [`WORKS`].
    pub(crate) work: u64,
    pub(crate) count: Option<u64>,
    pub(crate) instances: Option<u64>,
    /// Its programs: compute, mesh, vertex, pixel.
    pub(crate) programs: [Option<u64>; 4],
}

/// The numbers of its programs and of its targets in the file.
pub(super) fn numbers(of: &Given, program: impl FnOnce() -> String, into: Option<(u64, impl FnOnce() -> String)>) -> (u64, u64) {
    (number("drawn by", key(of.programs), program), into.map_or(UNKNOWN, |(key, name)| number("drawn into", key, name)))
}

/// `into`: what tells its targets apart, and what they are. Its numbers.
pub(super) fn given(of: &Given, program: impl FnOnce() -> String, into: Option<(u64, impl FnOnce() -> String)>) -> (u64, u64) {
    let (program, into) = numbers(of, program, into);
    note!(Drawn {
        list: of.list as u64,
        work: of.work,
        program,
        into,
        count: of.count.unwrap_or(UNKNOWN),
        instances: of.instances.unwrap_or(UNKNOWN),
        // SAFETY: a plain question.
        thread: u64::from(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }),
    });
    (program, into)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_worked_out_once() {
        let first = number("a test", 1, || "one".into());
        assert_eq!(number("a test", 1, || panic!("it is known")), first);
        assert_ne!(number("a test", 2, || "two".into()), first);
        assert_eq!((quickly(77, || (1, 2)), quickly(77, || panic!("it is known")), quickly(78, || (3, 4))), ((1, 2), (1, 2), (3, 4)));
        let mix = |of: &[u64]| {
            let mut mix = Mix::default();
            of.hash(&mut mix);
            mix.finish()
        };
        assert!(mix(&[1, 2]) != mix(&[2, 1]) && mix(&[0]) != mix(&[0, 0]));
        assert_eq!(std::thread::spawn(|| number("a test", 1, || panic!("also to other threads"))).join().unwrap(), first);
    }
}
