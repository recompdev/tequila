//! What is read from the game's files. (The log's own counts begin anew with every line, so these are counted here.)
use std::cell::Cell;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use tequila_journal::kinds::{ReadStages, Readers, Reads, ReadsAgain};
use tequila_journal::{fact, note, wants};

/// One that somebody needs soon and that takes this long is told of by itself, but no more than so many a second.
const SLOW: Duration = Duration::from_millis(100);
const TOLD: u64 = 40;
/// Pieces that are remembered.
const PIECES: usize = 1 << 20;

/// Since the start: how many, how many did not work, bytes there, bytes unpacked, nanoseconds from asked to done.
static ALL: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
/// The longest since the last look.
static LONGEST: AtomicU64 = AtomicU64::new(0);
/// Nanoseconds since the start, by stage, and the longest since the last look: waiting for a thread, the SSD, the rest.
static STAGES: [[AtomicU64; 2]; 3] = [const { [const { AtomicU64::new(0) }; 2] }; 3];
/// How many of each urgency.
static URGENCY: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
/// How many slow ones were told of since the last look.
static SLOWS: AtomicU64 = AtomicU64::new(0);
/// Every piece read so far; how many came again, and their bytes.
static PIECE: Mutex<Option<HashSet<u64>>> = Mutex::new(None);
static AGAIN: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// The files a slow read was of, which the file has heard of.
static FILES: Mutex<Vec<u64>> = Mutex::new(Vec::new());

// What the read this thread is at has taken of the SSD so far.
thread_local! { static DISK: Cell<Duration> = const { Cell::new(Duration::ZERO) } }

/// A read as it is over.
pub(crate) struct Read<'a> {
    /// The file's name and where in it.
    pub(crate) file: &'a str,
    pub(crate) at: u64,
    pub(crate) stored: u32,
    pub(crate) unpacked: u32,
    /// 0: what plays next, 1: what is about to be seen, 2: the rest.
    pub(crate) urgency: usize,
    pub(crate) queued: Instant,
    /// When a thread began with it.
    pub(crate) began: Instant,
    pub(crate) ok: bool,
}

/// So much of the read this thread is at was the SSD, or Windows' copy in memory.
#[inline]
pub(super) fn disk(time: Duration) {
    DISK.set(DISK.get() + time);
}

/// The threads that read: how many there are and are at work, how many reads wait for one, and the most of both since the last look.
static THREADS: AtomicU64 = AtomicU64::new(0);
static WORKING: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static WAITING: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// Nanoseconds they were at work, all together.
static WORKED: AtomicU64 = AtomicU64::new(0);

/// There are so many threads that read.
pub(crate) fn readers(threads: usize) {
    THREADS.store(threads as u64, Relaxed);
}

fn more([now, most]: &[AtomicU64; 2], n: u64) {
    most.fetch_max(now.fetch_add(n, Relaxed) + n, Relaxed);
}

/// So many reads wait for a thread from now on. (The journal begins before the first read.)
#[inline]
pub(crate) fn waits(reads: usize) {
    more(&WAITING, reads as u64);
}

/// One of them has a thread, which is at it as long as this lives.
pub(crate) fn at_work() -> impl Drop {
    struct Working(Instant);
    impl Drop for Working {
        fn drop(&mut self) {
            WORKING[0].fetch_sub(1, Relaxed);
            WORKED.fetch_add(self.0.elapsed().as_nanos() as u64, Relaxed);
        }
    }
    WAITING[0].fetch_sub(1, Relaxed);
    more(&WORKING, 1);
    Working(Instant::now())
}

/// A number for a name or a place that stays the same from session to session (FNV-1a).
fn number(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |n, &b| (n ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)) >> 12
}

pub(super) fn read(of: &Read) {
    let disk = DISK.take();
    super::way::began(of.began);
    if !wants::<Reads>() {
        return;
    }
    let ns = |time: Duration| time.as_nanos() as u64;
    let bytes = |n: u32| if of.ok { u64::from(n) } else { 0 };
    let took = ns(of.queued.elapsed());
    ALL.iter().zip([1, u64::from(!of.ok), bytes(of.stored), bytes(of.unpacked), took]).for_each(|(all, more)| _ = all.fetch_add(more, Relaxed));
    LONGEST.fetch_max(took, Relaxed);
    if !wants::<ReadStages>() {
        return;
    }
    let waited = ns(of.began.saturating_duration_since(of.queued));
    let disk = ns(disk);
    let rest = took.saturating_sub(waited).saturating_sub(disk);
    for ([all, longest], time) in STAGES.iter().zip([waited, disk, rest]) {
        all.fetch_add(time, Relaxed);
        longest.fetch_max(time, Relaxed);
    }
    if let Some(all) = URGENCY.get(of.urgency) {
        all.fetch_add(1, Relaxed);
    }
    // (Only its name: the folder is the player's.)
    let name = of.file.rsplit(['/', '\\']).next().unwrap_or_default();
    let slow = of.urgency < 2 && took >= ns(SLOW) && SLOWS.fetch_add(1, Relaxed) < TOLD;
    if slow || super::burst::on() {
        let file = number(name.as_bytes());
        let mut files = FILES.lock().unwrap_or_else(PoisonError::into_inner);
        if !files.contains(&file) {
            files.push(file);
            fact(&format!("file {file}"), name);
        }
        drop(files);
        let (urgency, stored, unpacked) = (of.urgency as u64, of.stored.into(), of.unpacked.into());
        if slow {
            note!(SlowRead { urgency, file, stored, unpacked, waited, disk, rest });
        }
        if super::burst::on() {
            note!(ReadDone { urgency, file, stored, unpacked, waited, disk, rest });
        }
    }
    if wants::<ReadsAgain>() && of.ok {
        let piece = number(&[name.as_bytes(), &of.at.to_le_bytes()].concat());
        let mut all = PIECE.lock().unwrap_or_else(PoisonError::into_inner);
        let all = all.get_or_insert_default();
        if all.contains(&piece) {
            AGAIN[0].fetch_add(1, Relaxed);
            AGAIN[1].fetch_add(of.stored.into(), Relaxed);
        } else if all.len() < PIECES {
            all.insert(piece);
        }
    }
}

pub(super) fn sample() {
    let [files, failed, stored, unpacked, waited] = ALL.each_ref().map(|n| n.load(Relaxed));
    note!(Reads { files, failed, stored, unpacked, waited, longest: LONGEST.swap(0, Relaxed) });
    let [waited, disk, rest] = STAGES.each_ref().map(|s| s[0].load(Relaxed));
    let [longest_wait, longest_disk, longest_rest] = STAGES.each_ref().map(|s| s[1].swap(0, Relaxed));
    let [urgent, soon, sometime] = URGENCY.each_ref().map(|n| n.load(Relaxed));
    SLOWS.store(0, Relaxed);
    note!(ReadStages { waited, disk, rest, urgent, soon, sometime, longest_wait, longest_disk, longest_rest });
    if wants::<Readers>() {
        // (The most begins anew with what there is now.)
        let [working, waiting] = [&WORKING, &WAITING].map(|n| n[0].load(Relaxed));
        let [most_working, most_waiting] = [(&WORKING, working), (&WAITING, waiting)].map(|(n, now)| n[1].swap(now, Relaxed).max(now));
        note!(Readers { threads: THREADS.load(Relaxed), working, most_working, waiting, most_waiting, worked: WORKED.load(Relaxed) });
    }
    if wants::<ReadsAgain>() {
        let pieces = PIECE.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map_or(0, |all| all.len() as u64);
        note!(ReadsAgain { again: AGAIN[0].load(Relaxed), again_bytes: AGAIN[1].load(Relaxed), pieces });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_has_the_same_number_every_time() {
        assert_eq!(number(b"world.rpf"), number(b"world.rpf"));
        assert_ne!(number(b"world.rpf"), number(b"worle.rpf"));
        // (A table's columns are fractions, which keep whole numbers up to there.)
        assert!(number(b"world.rpf") < 1 << 52);
    }

    #[test]
    fn a_read_waits_until_a_thread_has_it() {
        let is = || [&WAITING, &WORKING].map(|n| n[0].load(Relaxed));
        let [waiting, working] = is();
        waits(3);
        let one = at_work();
        assert_eq!(is(), [waiting + 2, working + 1]);
        assert!(WAITING[1].load(Relaxed) >= waiting + 3);
        drop(one);
        assert_eq!(is(), [waiting + 2, working]);
        WAITING[0].fetch_sub(2, Relaxed);
    }

    #[test]
    fn what_the_disk_took_belongs_to_one_read() {
        disk(Duration::from_millis(2));
        disk(Duration::from_millis(3));
        assert_eq!(DISK.take(), Duration::from_millis(5));
        assert_eq!(DISK.take(), Duration::ZERO);
    }
}
