//! What is written beside the journal draw by draw ([`tequila_journal::raw`]). On level 4 and above:
//!
//! * Before a mark: the draws of the last seconds are kept in memory all the time (`TEQUILA_JOURNAL_BEFORE=<seconds>`, 0: not), and a mark saves them.
//! * In its burst: each draw, and all it had bound. These go to their files while they come: a second of it is hundreds of megabytes.
//!
//! Each thread that records has a place of its own for its rows, so none waits for another. Full pieces go to a common list.
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tequila_journal::kinds::{Drawn, Kind};
use tequila_journal::raw::{self, Bound, Draw, Row, UNSAID};
use tequila_journal::{note, since_it_began};

/// So many bytes of rows go on together.
const PIECE: usize = 64 << 10;
/// The most the seconds before a mark may take, and the most that may wait for the SSD in a burst.
const BEFORE_MOST: usize = 256 << 20;
const BURST_MOST: usize = 384 << 20;
/// If nothing is said.
const SECONDS: u32 = 10;

type Lane = Arc<Mutex<Vec<u8>>>;

/// Rows of one kind from many threads.
struct Rows {
    lanes: Mutex<Vec<Lane>>,
    /// Full pieces, each with when it was full (microseconds since the journal began).
    full: Mutex<VecDeque<(u32, Vec<u8>)>>,
    bytes: AtomicUsize,
    lost: AtomicU64,
    /// Which of a thread's own lanes is for it.
    own: usize,
}

static BEFORE: Rows = Rows::new(0);
static BURST: Rows = Rows::new(1);
static BOUND: Rows = Rows::new(2);

thread_local! { static OWN: RefCell<[Option<Lane>; 3]> = const { RefCell::new([None, None, None]) } }

/// How many microseconds before a mark are kept. Nought: none.
static KEEPS: AtomicU32 = AtomicU32::new(0);
/// The burst is over, and its files get what is left.
static OVER: AtomicBool = AtomicBool::new(true);
/// Files that are being written.
static WRITING: AtomicU32 = AtomicU32::new(0);
static DRAWS: AtomicU32 = AtomicU32::new(0);

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Rows {
    const fn new(own: usize) -> Rows {
        Rows { lanes: Mutex::new(Vec::new()), full: Mutex::new(VecDeque::new()), bytes: AtomicUsize::new(0), lost: AtomicU64::new(0), own }
    }

    /// `f` puts rows into this thread's lane; a full one goes on.
    fn put(&self, now: u32, f: impl FnOnce(&mut Vec<u8>)) {
        OWN.with_borrow_mut(|all| {
            let lane = all[self.own].get_or_insert_with(|| {
                let new = Lane::default();
                lock(&self.lanes).push(new.clone());
                new
            });
            let mut rows = lock(lane);
            f(&mut rows);
            if rows.len() >= PIECE {
                let piece = std::mem::replace(&mut *rows, Vec::with_capacity(PIECE + 1024));
                drop(rows);
                self.bytes.fetch_add(piece.len(), Relaxed);
                lock(&self.full).push_back((now, piece));
            }
        });
    }

    /// Lets go of what is older than `keeps` microseconds, or more than `most` bytes.
    fn forget(&self, now: u32, keeps: u32, most: usize) {
        let mut full = lock(&self.full);
        while full.front().is_some_and(|(at, _)| age(now, *at) > keeps || self.bytes.load(Relaxed) > most) {
            let (_, piece) = full.pop_front().expect("it was there");
            self.bytes.fetch_sub(piece.len(), Relaxed);
        }
    }

    fn next(&self) -> Option<Vec<u8>> {
        let (_, piece) = lock(&self.full).pop_front()?;
        self.bytes.fetch_sub(piece.len(), Relaxed);
        Some(piece)
    }

    /// What the threads have that is no full piece yet.
    fn rest(&self) -> Vec<Vec<u8>> {
        lock(&self.lanes).iter().map(|lane| std::mem::take(&mut *lock(lane))).filter(|rows| !rows.is_empty()).collect()
    }

    fn empty(&self) {
        while self.next().is_some() {}
        self.rest();
        self.lost.store(0, Relaxed);
    }
}

/// Microseconds from `at` to `now`. (These numbers begin anew after 71 minutes. Another thread's may be a little later than ours.)
fn age(now: u32, at: u32) -> u32 {
    (now.wrapping_sub(at) as i32).max(0) as u32
}

fn micros() -> u32 {
    (since_it_began().unwrap_or(0) / 1000) as u32
}

/// So many seconds are kept before a mark, by what the variable says.
fn seconds(said: Option<&str>) -> u32 {
    said.and_then(|said| said.trim().parse().ok()).filter(|s| *s <= 60).unwrap_or(SECONDS)
}

pub(super) fn begins() {
    let asked = super::asked().is_ok_and(|options| options.level >= Drawn::LEVEL && options.areas.contains(&Drawn::AREA));
    if asked {
        KEEPS.store(seconds(std::env::var("TEQUILA_JOURNAL_BEFORE").ok().as_deref()) * 1_000_000, Relaxed);
    }
}

/// Whether each draw is kept for a mark that may come.
#[inline]
pub(super) fn before() -> bool {
    KEEPS.load(Relaxed) != 0
}

/// The journal has ended.
pub(super) fn nobody_asks() {
    if before() {
        KEEPS.store(0, Relaxed);
        BEFORE.empty();
    }
}

fn row(of: &super::Given, (program, into): (u64, u64), draw: u32, time: u32) -> Draw {
    let word = |n: Option<u64>| n.map_or(UNSAID, |n| n.min(u64::from(UNSAID - 1)) as u32);
    Draw {
        draw,
        time,
        frame: crate::render::frames::now() as u32,
        list: of.list as u32,
        program: program as u32,
        into: into.min(u64::from(UNSAID)) as u32,
        count: word(of.count),
        instances: word(of.instances),
        // SAFETY: a plain question.
        thread: unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() },
        work: of.work as u8,
    }
}

/// A draw while nobody has marked anything.
pub(super) fn drawn(of: &super::Given, numbers: (u64, u64)) {
    let (now, keeps) = (micros(), KEEPS.load(Relaxed));
    let new = row(of, numbers, 0, now);
    let mut full = false;
    BEFORE.put(now, |rows| {
        new.put(rows);
        full = rows.len() >= PIECE;
    });
    if full {
        BEFORE.forget(now, keeps, BEFORE_MOST);
    }
}

/// A draw of the burst; its number, for what it had bound.
pub(super) fn of_burst(of: &super::Given, numbers: (u64, u64)) -> u32 {
    let (draw, now) = (DRAWS.fetch_add(1, Relaxed), micros());
    let new = row(of, numbers, draw, now);
    BURST.put(now, |rows| new.put(rows));
    draw
}

/// What a draw of the burst had bound.
pub(super) fn bound(all: &[Bound]) {
    if BOUND.bytes.load(Relaxed) > BURST_MOST {
        BOUND.lost.fetch_add(all.len() as u64, Relaxed);
        return;
    }
    BOUND.put(0, |rows| all.iter().for_each(|b| b.put(rows)));
}

/// Something is still on its way to a file.
pub(super) fn writing() -> bool {
    WRITING.load(Acquire) != 0
}

fn writes(name: &'static str, work: impl FnOnce() -> Result<(), String> + Send + 'static) {
    WRITING.fetch_add(1, AcqRel);
    let done = move || {
        if let Err(why) = work() {
            super::not_available(&format!("the raw file {name}: {why}"));
        }
        WRITING.fetch_sub(1, AcqRel);
    };
    if let Err(why) = std::thread::Builder::new().name("journal raw".into()).spawn(done) {
        WRITING.fetch_sub(1, AcqRel);
        super::not_available(&format!("the raw file {name}: {why}"));
    }
}

/// The rows of these bytes that are no older than `keeps`.
fn late(piece: &[u8], now: u32, keeps: u32) -> Vec<u8> {
    let mut all = Vec::with_capacity(piece.len());
    piece.chunks_exact(Draw::BYTES).filter(|row| age(now, Draw::get(row).time) <= keeps).for_each(|row| all.extend_from_slice(row));
    all
}

/// The key was pressed: the seconds before it go to their file. (Not on this thread, which is the window's.)
pub(super) fn pressed(mark: u64, journal: &std::path::Path) {
    if !before() {
        return;
    }
    let (now, to) = (micros(), raw::beside(journal, mark, "before"));
    let keeps = KEEPS.load(Relaxed);
    writes("before a mark", move || {
        let mut pieces: Vec<Vec<u8>> = std::iter::from_fn(|| BEFORE.next()).collect();
        pieces.extend(BEFORE.rest());
        let mut covers = 0;
        let own = pieces.iter().map(|piece| {
            let rows = late(piece, now, keeps);
            covers = rows.chunks_exact(Draw::BYTES).map(|row| age(now, Draw::get(row).time)).fold(covers, u32::max);
            rows
        });
        let rows = raw::write::<Draw>(&to, own)?;
        saved(mark, 0, rows, Draw::BYTES, u64::from(covers) * 1000, 0);
        Ok(())
    });
}

fn saved(mark: u64, which: u64, rows: u64, each: usize, covers: u64, lost: u64) {
    note!(RawSaved { mark, which, rows, bytes: rows * each as u64, covers, lost });
}

/// Pieces as they come, until the burst is over and nothing is left.
fn pieces(of: &'static Rows) -> impl Iterator<Item = Vec<u8>> {
    let mut last: Option<Vec<Vec<u8>>> = None;
    std::iter::from_fn(move || {
        loop {
            if let Some(piece) = of.next() {
                return Some(piece);
            }
            if let Some(last) = &mut last {
                return last.pop();
            }
            if OVER.load(Acquire) {
                // (A thread may be at its last draw.)
                std::thread::sleep(Duration::from_millis(100));
                last = Some(of.rest());
            } else {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    })
}

/// A burst begins.
pub(super) fn burst_begins(mark: u64) {
    let Some(journal) = super::mark::journal().filter(|_| !writing_burst()) else { return };
    BURST.empty();
    BOUND.empty();
    DRAWS.store(0, Relaxed);
    OVER.store(false, Release);
    let began = micros();
    let covers = move || u64::from(micros().saturating_sub(began)) * 1000;
    let (draws, bound) = (raw::beside(journal, mark, "burst"), raw::beside(journal, mark, "bound"));
    writes("of a burst", move || {
        let rows = raw::write::<Draw>(&draws, pieces(&BURST))?;
        saved(mark, 1, rows, Draw::BYTES, covers(), BURST.lost.load(Relaxed));
        Ok(())
    });
    writes("of what was bound", move || {
        let rows = raw::write::<Bound>(&bound, pieces(&BOUND))?;
        saved(mark, 2, rows, Bound::BYTES, covers(), BOUND.lost.load(Relaxed));
        Ok(())
    });
}

fn writing_burst() -> bool {
    !OVER.load(Acquire)
}

pub(super) fn burst_over() {
    OVER.store(true, Release);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_before_a_mark() {
        assert_eq!([None, Some("0"), Some(" 20 "), Some("61"), Some("x")].map(seconds), [10, 0, 20, 10, 10]);
    }

    #[test]
    fn rows_of_many_threads_all_come_and_old_ones_go() {
        static OWN: Rows = Rows::new(0);
        let at = |time| Draw { time, ..Draw::default() };
        let each = 2 * PIECE / Draw::BYTES;
        let threads: Vec<_> = (0..4).map(|_| std::thread::spawn(move || (0..each as u32).for_each(|n| OWN.put(n, |rows| at(n).put(rows))))).collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
        assert!(OWN.bytes.load(Relaxed) >= 4 * PIECE);
        OWN.forget(0, u32::MAX, 3 * PIECE);
        assert!(OWN.bytes.load(Relaxed) <= 3 * PIECE, "the oldest went");
        OWN.forget(i32::MAX as u32, 0, usize::MAX);
        assert!(OWN.next().is_none() && OWN.bytes.load(Relaxed) == 0);
        let rest = OWN.rest();
        assert!(!rest.is_empty() && rest.iter().all(|rows| rows.len() % Draw::BYTES == 0) && OWN.rest().is_empty());
    }

    #[test]
    fn only_the_last_seconds_are_saved() {
        let mut piece = Vec::new();
        [5, 10, 15].into_iter().for_each(|time| Draw { time, ..Draw::default() }.put(&mut piece));
        let left = |piece: &[u8], now| late(piece, now, 10).chunks_exact(Draw::BYTES).map(|row| Draw::get(row).time).collect::<Vec<_>>();
        assert_eq!(left(&piece, 20), [10, 15]);
        // The numbers have begun anew in between.
        [u32::MAX - 20, u32::MAX - 2].into_iter().for_each(|time| Draw { time, ..Draw::default() }.put(&mut piece));
        assert_eq!(left(&piece, 6), [5, 10, 15, u32::MAX - 2]);
    }
}
