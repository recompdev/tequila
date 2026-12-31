//! The walk's helper: a thread of ours that looks at blocks of a walk while the walk's thread commits them in order ([`super::handover`]).
//!
//! Parked between walks; woken at a walk's begin; inside a walk only between the board's open and its close. A helper never asks the engine what
//! answers by the thread's kind: the strands' fade is worked out for the walk thread's kind, which comes with the job; what is left makes the
//! record's look void, and the walk's thread makes it again at the record's turn. Nothing of a helper's own thread-local data is written.
//!
//! It runs at the ordinary priority, below every thread of the engine's frame: where no processor is free it does not run, and the walk is the walk
//! alone. Only while the walk's thread sleeps for it at the walk's end does it stand above them, for a few records.

use std::cell::UnsafeCell;
use std::os::windows::io::AsRawHandle;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use windows_sys::Win32::System::Threading::{SetThreadPriority, THREAD_PRIORITY_NORMAL, THREAD_PRIORITY_TIME_CRITICAL};

use super::handover::{Board, From};
use super::head::Head;
use super::mem::Process;
use super::ours::BLOCK;
use super::title::{Elsewhere, unanswered};
use super::walk::{Looks, look_block_while};
use super::world::World;
use super::{Asked, Places};

/// The helpers. One: in EngineHook's flights a second took 2 % more off the walk.
const HELPERS: usize = 1;
/// The fewest processors of the game's threads with which a walk takes the helper: some sixteen threads of the engine's frame want one.
const PROCESSORS: usize = 12;
/// Walks that can have the helper at the same time: the engine may walk its scenes on more than one thread.
const DESKS: usize = 2;
/// The blocks a board holds: scenes of up to this many blocks of records take the helper.
const ROOM: usize = 256;
/// After how long the close says that a helper is still inside: a block's look is some tens of microseconds.
const PATIENCE: Duration = Duration::from_secs(2);
/// Every how many walks with the helper the log says how they went (at the level `debug`).
const SAID: u64 = 4096;

/// Blocks looked at by the helper.
#[cfg(test)]
pub(super) static LOOKED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Whether the walks take the helper, set at the start.
static TAKEN: AtomicBool = AtomicBool::new(false);

pub(super) fn wanted(processors: usize) -> bool {
    processors >= PROCESSORS
}

pub(super) fn take(taken: bool) {
    TAKEN.store(taken, Ordering::Relaxed);
}

/// What a helper needs of the walk it is inside.
#[derive(Clone, Copy)]
struct Job {
    scene: u64,
    world: World,
    head: Head,
    /// The walk's end: no record from here on is read.
    end: u32,
    /// The walk thread's way with floats (MXCSR), and its kind.
    mxcsr: u32,
    kind: u32,
}

/// One walk's board, held by one walk at a time.
struct Desk {
    held: AtomicBool,
    board: Board<Looks>,
    job: UnsafeCell<Option<Job>>,
}

// SAFETY: the job is written by the walk that holds the desk, while its board is closed and no helper is inside; helpers read it only inside.
unsafe impl Sync for Desk {}

static DESK: OnceLock<[Desk; DESKS]> = OnceLock::new();
static CREW: OnceLock<Vec<JoinHandle<()>>> = OnceLock::new();

fn mxcsr() -> u32 {
    let mut value = 0u32;
    // SAFETY: stores the register in the local.
    unsafe { std::arch::asm!("stmxcsr [{}]", in(reg) &raw mut value, options(nostack, preserves_flags)) };
    value
}

fn set_mxcsr(value: u32) {
    // SAFETY: loads the register from the local; the value was read from the same register on the walk's thread.
    unsafe { std::arch::asm!("ldmxcsr [{}]", in(reg) &raw const value, options(nostack, preserves_flags, readonly)) };
}

fn desks() -> &'static [Desk; DESKS] {
    DESK.get_or_init(|| {
        std::array::from_fn(|_| Desk { held: AtomicBool::new(false), board: Board::new(ROOM, HELPERS, Looks::default), job: UnsafeCell::new(None) })
    })
}

/// The helpers, made at the first walk that takes one, and there as long as the process. Fewer or none where they cannot be made: the walks go on
/// without.
fn crew(places: &'static Places) -> &'static [JoinHandle<()>] {
    CREW.get_or_init(|| {
        let desks = desks();
        (0..HELPERS)
            .map_while(|me| match std::thread::Builder::new().name(format!("rt-gather-{me}")).spawn(move || run(me, desks, places)) {
                Ok(made) => Some(made),
                Err(why) => {
                    tracing::warn!("ray tracing: the scene's instances are gathered without a second thread: {why}");
                    None
                }
            })
            .collect()
    })
}

/// A helper inside a walk. It goes out however its work ends: the walk's thread waits for that.
struct Inside<'a>(&'a Board<Looks>, usize);

impl Drop for Inside<'_> {
    fn drop(&mut self) {
        self.0.leave(self.1);
    }
}

/// A helper's life.
fn run(me: usize, desks: &'static [Desk; DESKS], places: &'static Places) {
    crate::engine::placement::in_front();
    // SAFETY: a helper reads the engine's memory only inside a walk, where the walk's thread reads the same.
    let m = unsafe { Process::new() };
    let asked = Asked(places);
    loop {
        let mut looked = 0;
        for desk in desks {
            if !desk.board.enter(me) {
                continue;
            }
            let _inside = Inside(&desk.board, me);
            // SAFETY: inside the walk: the job is the walk's and is not written again until this helper has left.
            let Some(job) = (unsafe { *desk.job.get() }) else { continue };
            set_mxcsr(job.mxcsr);
            let title = Elsewhere::new(&asked, job.kind);
            looked += desk.board.help(|k, rows, hold| {
                rows.clear();
                rows.afar = true;
                let from = k as u32 * BLOCK;
                look_block_while(&m, &title, &job.world, &job.head, job.scene, from, job.end.min(from + BLOCK), rows, || hold.on());
            });
        }
        #[cfg(test)]
        LOOKED.fetch_add(looked, Ordering::Relaxed);
        if looked == 0 {
            std::thread::park();
        }
    }
}

/// A walk with the helper, from the board's open to its close.
pub(super) struct Helped {
    crew: &'static [JoinHandle<()>],
    desk: &'static Desk,
    blocks: usize,
    /// Looks the walk's thread made itself.
    own: usize,
    /// Those of them a helper had begun and was too slow with.
    dropped: usize,
}

/// Whether a walk of so many blocks has a board and work for a helper.
fn fits(blocks: usize) -> bool {
    (2..=ROOM).contains(&blocks)
}

/// The walk's thread, before its first block: the helper for a walk of `end` records, `None` when it runs without.
pub(super) fn open(places: &'static Places, scene: u64, world: World, head: Head, end: u32, kind: u32) -> Option<Helped> {
    let blocks = end.div_ceil(BLOCK) as usize;
    if !TAKEN.load(Ordering::Relaxed) || !fits(blocks) {
        return None;
    }
    let crew = crew(places);
    if crew.is_empty() || crew.iter().any(JoinHandle::is_finished) {
        return None;
    }
    let desk = desks().iter().find(|desk| desk.held.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_ok())?;
    // SAFETY: the desk is this walk's and its board is closed: no helper is inside.
    unsafe { *desk.job.get() = Some(Job { scene, world, head, end, mxcsr: mxcsr(), kind }) };
    desk.board.open(blocks);
    crew.iter().for_each(|helper| helper.thread().unpark());
    Some(Helped { crew, desk, blocks, own: 0, dropped: 0 })
}

/// The walk's thread sleeps for `helper` (`up`), or has it out again. The engine's threads wait for a processor by the dozen, many at the priority
/// of the walk's own thread: behind them the helper would wait for turns of a time slice. So for the few records it still looks at it stands above
/// them all, and then goes back.
fn lift(helper: &JoinHandle<()>, up: bool) {
    let to = if up { THREAD_PRIORITY_TIME_CRITICAL } else { THREAD_PRIORITY_NORMAL };
    // SAFETY: the live handle of a thread of ours.
    unsafe { SetThreadPriority(helper.as_raw_handle(), to) };
}

impl Helped {
    /// The rows of block `k` for the commit, the blocks before it fetched. `own`: rows of the walk's thread, for a block a helper is too slow with.
    pub(super) fn fetch<'a>(&mut self, k: usize, own: &'a mut Looks, mut look: impl FnMut(usize, &mut Looks)) -> &'a Looks {
        let desk: &'static Desk = self.desk;
        let mut looked = 0;
        let (rows, from) = desk.board.fetch(k, own, |k, rows| {
            looked += 1;
            look(k, rows);
        });
        self.own += looked;
        self.dropped += usize::from(from == From::Own);
        rows
    }

    /// The walk's end: no helper is inside when this returns. `late`: the records whose look the walk's thread made again, by the question a helper
    /// could not ask.
    pub(super) fn close(self, late: [u32; unanswered::NAMES.len()]) {
        let lift = |helper: usize, up: bool| lift(&self.crew[helper], up);
        let overdue = |_| tracing::warn!("ray tracing: waiting for the second thread that gathers the scene's instances ({} blocks)", self.blocks);
        let waited = self.desk.board.close(PATIENCE, lift, overdue);
        self.desk.held.store(false, Ordering::SeqCst);
        static WALKS: AtomicU64 = AtomicU64::new(0);
        if WALKS.fetch_add(1, Ordering::Relaxed).is_multiple_of(SAID) {
            let late: Vec<_> = unanswered::NAMES.iter().zip(late).filter(|(_, n)| *n != 0).collect();
            tracing::debug!(blocks = self.blocks, own = self.own, dropped = self.dropped, ?waited, ?late, "ray tracing: the scene's instances, a walk with the second thread");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_walk_of_one_block_or_of_more_than_the_board_has_goes_without() {
        assert_eq!([0, 1, 2, ROOM, ROOM + 1].map(fits), [false, false, true, true, false]);
        assert_eq!([6, 8, 11, 12, 16, 32].map(wanted), [false, false, false, true, true, true]);
    }

    #[test]
    fn a_helper_stands_above_the_engine_only_while_it_is_slept_for() {
        use windows_sys::Win32::System::Threading::GetThreadPriority;
        let (send, wait) = std::sync::mpsc::channel::<()>();
        let helper = std::thread::spawn(move || wait.recv().unwrap_or(()));
        // SAFETY: the live handle of the thread just made.
        let of = |helper: &JoinHandle<()>| unsafe { GetThreadPriority(helper.as_raw_handle()) };
        lift(&helper, true);
        assert_eq!(of(&helper), THREAD_PRIORITY_TIME_CRITICAL);
        lift(&helper, false);
        assert_eq!(of(&helper), THREAD_PRIORITY_NORMAL);
        drop(send);
        helper.join().unwrap();
    }

    /// A helper whose work ends in a panic is out, and its block is the walk's to look at.
    #[test]
    fn a_helper_that_fails_is_out_and_its_block_dropped() {
        let board = Board::new(2, 1, Looks::default);
        board.open(1);
        let failed = std::thread::scope(|scope| {
            let work = scope.spawn(|| {
                assert!(board.enter(0));
                let _inside = Inside(&board, 0);
                board.help(|_, _, _| std::panic::resume_unwind(Box::new("a fault")));
            });
            work.join()
        });
        assert!(failed.is_err());
        let (mut own, mut looked) = (Looks::default(), 0);
        assert_eq!(board.fetch(0, &mut own, |_, _| looked += 1).1, From::Own);
        assert_eq!((looked, board.close(PATIENCE, |_, _| {}, |_| {}).sleeps), (1, 0));
    }
}
