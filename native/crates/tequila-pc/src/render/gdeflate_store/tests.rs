use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use super::disk::{Crash, Disk, JOURNAL, segment_id};
use super::journal::{Op, PAGE, RECORD, Record, image, pages, scan};
use super::*;

const KIB: u64 = 1 << 10;
const MIB: u64 = 1 << 20;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("tequila-gdeflate-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Self(dir)
    }

    fn files(&self) -> Vec<PathBuf> {
        fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().path()).collect()
    }

    fn segments(&self) -> Vec<PathBuf> {
        let mut all: Vec<_> = self.files().into_iter().filter(|p| segment_id(p.file_name().unwrap().to_str().unwrap()).is_some()).collect();
        all.sort();
        all
    }

    /// What the files take, counted by somebody else than the store.
    fn bytes(&self) -> u64 {
        self.files().iter().map(|p| pages(fs::metadata(p).unwrap().len())).sum()
    }

    fn journal(&self) -> PathBuf {
        self.0.join(JOURNAL)
    }

    fn copy(&self, name: &str) -> Self {
        let to = Self::new(name);
        fs::create_dir_all(&to.0).unwrap();
        for from in self.files() {
            fs::copy(&from, to.0.join(from.file_name().unwrap())).unwrap();
        }
        to
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn limits(cap: u64) -> Limits {
    Limits { keep_free: 0, free: |_| None, ..Limits::of(Mode::Bounded(cap)).unwrap() }
}

fn unlimited() -> Limits {
    Limits { cap: u64::MAX, ..limits(8 * MIB) }
}

fn key(n: u64) -> Key {
    Key { archive_hash: n % 3, entry_id: n, mip_mask: 0xfff, layout_version: 1 }
}

/// A payload only `n` and `turn` have.
fn payload(n: u64, turn: u64, len: usize) -> Vec<u8> {
    let mut out = vec![0; len];
    let mut hasher = blake3::Hasher::new();
    hasher.update(&n.to_le_bytes()).update(&turn.to_le_bytes());
    hasher.finalize_xof().fill(&mut out);
    out
}

fn put(n: u64, turn: u64, len: usize) -> Put {
    Put { key: key(n), raw: len as u32 * 2, stored: payload(n, turn, len) }
}

fn open(folder: &Folder, limits: Limits) -> (Disk, Reader) {
    let (mut disk, _) = Disk::open(&folder.0, limits).unwrap();
    disk.settle();
    let reader = Reader::new(disk.shared.clone());
    (disk, reader)
}

fn get(reader: &mut Reader, n: u64) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    reader.find(&key(n))?.read(&mut out).ok().map(|()| out)
}

/// Which of `0..count` are there, each of them with its own bytes of turn 0.
fn there(reader: &mut Reader, count: u64, len: usize) -> BTreeSet<u64> {
    (0..count)
        .filter(|&n| {
            let got = get(reader, n);
            assert!(got.as_ref().is_none_or(|bytes| *bytes == payload(n, 0, len)), "{n} has other bytes");
            got.is_some()
        })
        .collect()
}

/// Numbers that look random and are the same in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, below: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % below
    }
}

fn flip(path: &Path, at: u64) {
    let mut bytes = fs::read(path).unwrap();
    bytes[at as usize] ^= 0x40;
    fs::write(path, bytes).unwrap();
}

#[test]
fn what_is_asked_for() {
    for said in ["", " ", "0", "off", "OFF"] {
        assert_eq!(Mode::from_text(said), Some(Mode::Off), "{said:?}");
    }
    for gib in [1, 8, 16, 32, 189] {
        assert_eq!(Mode::from_text(&format!(" {gib} ")), Some(Mode::Bounded(gib * GIB)));
    }
    for said in ["all", "Full", "190", "18446744073709551615"] {
        assert_eq!(Mode::from_text(said), Some(Mode::Full), "{said:?}");
    }
    for said in ["-1", "8.5", "8GB", "yes", "18446744073709551616"] {
        assert_eq!(Mode::from_text(said), None, "{said:?}");
    }
    for gib in [8, 16, 32] {
        let limits = Limits::of(Mode::Bounded(gib * GIB)).unwrap();
        assert_eq!((limits.cap, limits.segment), (gib * GIB, 256 * MIB));
    }
}

#[test]
fn off_touches_nothing() {
    let folder = Folder::new("off");
    assert!(Store::open(&folder.0, Mode::Off).unwrap().is_none());
    assert_eq!(compact(&folder.0, Mode::Off).unwrap(), (0, 0));
    assert_eq!(verify(&folder.0, Mode::Off).unwrap(), 0);
    assert!(!folder.0.exists());
}

#[test]
fn a_record_is_whole_or_nothing() {
    let record = Record { op: Op::Put, key: Key { archive_hash: u64::MAX - 5, entry_id: 7, mip_mask: 9, layout_version: 3 }, segment: 11, offset: 1 << 40, stored: 13, raw: 17, used: 19, sum: [23; 32] };
    let bytes = record.bytes();
    assert_eq!(Record::read(&bytes), Some(record));
    for bit in 0..RECORD * 8 {
        let mut bad = bytes;
        bad[bit / 8] ^= 1 << (bit % 8);
        assert_eq!(Record::read(&bad), None, "bit {bit}");
    }
    assert_eq!(Record::read(&bytes[..RECORD - 1]), None);
    assert_eq!(Record::read(&[0; RECORD]), None);
    // Appends begin on pages of their own.
    let mut two = image(&[record]);
    two.extend(image(&[record, Record { op: Op::Remove, ..record }]));
    let found = scan(&two);
    assert_eq!((found.records.len(), found.damaged, found.end), (3, 0, 2 * PAGE));
}

#[test]
fn what_was_put_is_there_in_the_next_run() {
    let folder = Folder::new("again");
    {
        let store = Store::with(&folder.0, limits(8 * MIB)).unwrap();
        let mut reader = store.reader();
        for n in 0..40 {
            store.put(key(n), 20_000, payload(n, 0, 10_000)).unwrap();
        }
        store.flush().unwrap();
        assert_eq!(there(&mut reader, 41, 10_000).len(), 40);
        // Put anew: the later one counts. Put again: nothing is written.
        let before = store.stats();
        store.put(key(3), 1, payload(3, 1, 500)).unwrap();
        store.put(key(4), 20_000, payload(4, 0, 10_000)).unwrap();
        store.flush().unwrap();
        assert_eq!(store.stats().written, before.written + 1);
        assert_eq!(Store::with(&folder.0, limits(8 * MIB)).err().unwrap().raw_os_error(), Some(32), "a second writer");
    }
    let store = Store::with(&folder.0, limits(8 * MIB)).unwrap();
    let mut reader = store.reader();
    assert_eq!(get(&mut reader, 3), Some(payload(3, 1, 500)));
    assert_eq!(get(&mut reader, 39), Some(payload(39, 0, 10_000)));
    let found = reader.find(&key(3)).unwrap();
    assert_eq!((found.raw_len(), found.stored_len()), (1, 500));
    let (path, at) = found.place();
    assert_eq!(fs::read(path).unwrap()[at as usize..][..500], payload(3, 1, 500));
    // Every part of the key counts.
    for other in [Key { archive_hash: 9, ..key(5) }, Key { entry_id: 99, ..key(5) }, Key { mip_mask: 1, ..key(5) }, Key { layout_version: 2, ..key(5) }] {
        assert!(reader.find(&other).is_none());
    }
}

#[test]
fn a_journal_cut_anywhere_keeps_what_is_before_the_cut() {
    let folder = Folder::new("torn");
    let (mut disk, _) = open(&folder, limits(8 * MIB));
    // Three appends: 20, 1 and 20 records, in pages 0, 1 and 2.
    for puts in [0..20, 20..21, 21..41] {
        disk.commit(puts.map(|n| put(n, 0, 3000)).collect());
    }
    drop(disk);
    let whole = fs::read(folder.journal()).unwrap();
    assert_eq!(whole.len() as u64, 3 * PAGE);
    let first = |n: u64| if n < 20 { n * 128 } else if n == 20 { PAGE } else { 2 * PAGE + (n - 21) * 128 };
    for cut in (0..=whole.len()).step_by(333).chain([128, 127, 4096, 4097, 4224, 8192, 8319, 8320]) {
        // A process that was killed leaves the front; a PC that stopped can leave zeros, or something else, where the rest should be.
        for tail in [None, Some(0), Some(0xa5)] {
            let torn = folder.copy("torn-copy");
            let mut bytes = whole[..cut].to_vec();
            if let Some(tail) = tail {
                bytes.resize(whole.len() + 100, tail);
            }
            fs::write(torn.journal(), bytes).unwrap();
            let kept: BTreeSet<u64> = (0..41).filter(|n| first(*n) + 128 <= cut as u64).collect();
            let (mut disk, mut reader) = open(&torn, limits(8 * MIB));
            assert_eq!(there(&mut reader, 41, 3000), kept, "cut at {cut}, then {tail:?}");
            // And it goes on from there.
            disk.commit(vec![put(50, 0, 3000)]);
            drop((disk, reader));
            let (_disk, mut reader) = open(&torn, limits(8 * MIB));
            assert_eq!(there(&mut reader, 41, 3000), kept);
            assert_eq!(get(&mut reader, 50), Some(payload(50, 0, 3000)));
        }
    }
}

#[test]
fn a_damaged_record_costs_itself_only() {
    let folder = Folder::new("record");
    let (mut disk, _) = open(&folder, limits(8 * MIB));
    disk.commit((0..20).map(|n| put(n, 0, 3000)).collect());
    drop(disk);
    flip(&folder.journal(), 7 * 128 + 50);
    let (disk, mut reader) = open(&folder, limits(8 * MIB));
    assert_eq!(disk.stats.damaged, 1);
    assert_eq!(there(&mut reader, 20, 3000), (0..20).filter(|n| *n != 7).collect());
}

#[test]
fn payloads_cut_short_are_left_out_and_the_others_stay() {
    let folder = Folder::new("short");
    let (mut disk, _) = open(&folder, limits(8 * MIB));
    disk.commit((0..10).map(|n| put(n, 0, 5000)).collect());
    drop(disk);
    // 5000 bytes take two pages.
    for (cut, kept) in [(9 * 8192 + 4999, 9), (9 * 8192, 9), (4 * 8192 + 1, 4), (4999, 0), (0, 0)] {
        let torn = folder.copy("short-copy");
        let segment = torn.segments().remove(0);
        fs::File::options().write(true).open(&segment).unwrap().set_len(cut).unwrap();
        let (mut disk, mut reader) = open(&torn, limits(8 * MIB));
        assert_eq!(disk.stats.lost, 10 - kept);
        assert_eq!(there(&mut reader, 10, 5000), (0..kept).collect(), "cut at {cut}");
        disk.commit(vec![put(20, 0, 5000)]);
        assert_eq!(get(&mut reader, 20), Some(payload(20, 0, 5000)));
        assert_eq!(there(&mut reader, 10, 5000), (0..kept).collect());
    }
    // A segment that is gone altogether.
    fs::remove_file(folder.segments().remove(0)).unwrap();
    let (disk, mut reader) = open(&folder, limits(8 * MIB));
    assert_eq!(disk.stats.lost, 10);
    assert!(there(&mut reader, 10, 5000).is_empty());
}

#[test]
fn what_nobody_recorded_leaves_the_disk() {
    let folder = Folder::new("unrecorded");
    let (mut disk, mut reader) = open(&folder, limits(8 * MIB));
    disk.commit(vec![put(0, 0, 5000)]);
    disk.crash = Some(Crash::BeforeRecords);
    disk.commit((1..30).map(|n| put(n, 0, 50_000)).collect());
    assert!(disk.failed.take().is_some());
    assert_eq!(disk.stats.refused, 29);
    assert_eq!(there(&mut reader, 30, 5000), BTreeSet::from([0]));
    drop(disk);
    assert!(folder.bytes() > MIB);
    let (mut disk, mut reader) = open(&folder, limits(8 * MIB));
    assert_eq!(folder.bytes(), 2 * PAGE + PAGE);
    disk.commit(vec![put(1, 0, 5000)]);
    assert_eq!(there(&mut reader, 30, 5000), BTreeSet::from([0, 1]));
}

#[test]
fn bytes_that_are_not_the_right_ones_are_never_given_out() {
    let folder = Folder::new("damaged");
    drop({
        let (mut disk, _) = open(&folder, limits(8 * MIB));
        disk.commit((0..10).map(|n| put(n, 0, 5000)).collect());
        disk
    });
    flip(&folder.segments()[0], 6 * 8192 + 4321);
    {
        let store = Store::with(&folder.0, limits(8 * MIB)).unwrap();
        let mut reader = store.reader();
        let mut out = vec![1, 2, 3];
        let found = reader.find(&key(6)).unwrap();
        assert!(matches!(found.read(&mut out), Err(Fault::Damaged)));
        assert!(out.is_empty());
        store.flush().unwrap();
        assert!(reader.find(&key(6)).is_none(), "it is dropped");
        assert_eq!(store.stats().damaged, 1);
        // Put anew, it is there again; told of the old damage once more, the store keeps the new one.
        store.put(key(6), 10_000, payload(6, 0, 5000)).unwrap();
        store.flush().unwrap();
        assert!(matches!(found.read(&mut out), Err(Fault::Damaged)));
        store.flush().unwrap();
        assert_eq!(there(&mut reader, 10, 5000).len(), 10);
    }
    let segment = folder.segments().remove(0);
    flip(&segment, 2 * 8192);
    flip(&segment, 4 * 8192);
    assert_eq!(verify(&folder.0, Mode::Bounded(8 * MIB)).unwrap(), 2);
    assert_eq!(verify(&folder.0, Mode::Bounded(8 * MIB)).unwrap(), 0);
    let (_disk, mut reader) = open(&folder, limits(8 * MIB));
    assert_eq!(there(&mut reader, 10, 5000), (0..10).filter(|n| ![2, 4].contains(n)).collect());
}

#[test]
fn what_was_not_used_for_the_longest_goes_first() {
    let folder = Folder::new("order");
    let cap = 4 * MIB;
    let (mut disk, mut reader) = open(&folder, limits(cap));
    let len = 40_000;
    for n in 0..60 {
        disk.commit(vec![put(n, 0, len)]);
    }
    assert_eq!(disk.stats.evicted, 0);
    // Used in an order that has nothing to do with the one they were put in.
    let mut order: Vec<u64> = (0..60).map(|n| n * 37 % 60).collect();
    order.iter().for_each(|n| assert!(get(&mut reader, *n).is_some()));
    // The order outlives the run.
    disk.save_use().unwrap();
    drop((disk, reader));
    let (mut disk, _) = open(&folder, limits(cap));
    for n in 60..100 {
        disk.commit(vec![put(n, 0, len)]);
        order.push(n);
    }
    assert!(disk.stats.evicted > 0);
    let mut reader = Reader::new(disk.shared.clone());
    let left = there(&mut reader, 100, len);
    assert_eq!(left, order[order.len() - left.len()..].iter().copied().collect(), "exactly the ones used last");
    // It holds what a cap is for: most of it is payloads.
    assert!(disk.stats.live > cap * 3 / 4, "{:?}", disk.stats);
    assert!(disk.stats.peak <= cap && folder.bytes() <= cap);
}

#[test]
fn the_folder_is_never_larger_than_the_cap() {
    let folder = Folder::new("cap");
    let cap = 3 * MIB;
    let mut dice = Dice(0x1234_5678_9abc_def1);
    let (mut disk, mut reader) = open(&folder, limits(cap));
    let mut last: BTreeMap<u64, (u64, usize)> = BTreeMap::new();
    let (mut evicted, mut moved) = (0, 0);
    for turn in 1..1500 {
        let mut puts = Vec::new();
        for _ in 0..=dice.roll(6) {
            let n = dice.roll(300);
            // From one byte to a whole segment now and then; many small ones, for which the records weigh the most.
            let len = 1 + match dice.roll(40) {
                0 => dice.roll(256 * KIB),
                1..10 => dice.roll(60 * KIB),
                _ => dice.roll(300),
            } as usize;
            if puts.iter().map(|p: &Put| p.stored.len()).sum::<usize>() + len > 256 << 10 {
                break;
            }
            puts.push(put(n, turn, len));
            last.insert(n, (turn, len));
        }
        disk.commit(puts);
        assert_eq!(disk.stats.refused, 0, "turn {turn}: {:?}", disk.failed);
        assert!(disk.stats.peak <= cap, "turn {turn}: {:?}", disk.stats);
        assert!(folder.bytes() <= disk.stats.on_disk, "turn {turn}");
        for _ in 0..3 {
            let n = dice.roll(300);
            if let Some(bytes) = get(&mut reader, n) {
                let (turn, len) = last[&n];
                assert_eq!(bytes, payload(n, turn, len));
            }
        }
        if dice.roll(200) == 0 {
            (evicted, moved) = (evicted + disk.stats.evicted, moved + disk.stats.moved);
            drop((disk, reader));
            (disk, reader) = open(&folder, limits(cap));
        }
    }
    assert!(evicted + disk.stats.evicted > 100 && moved + disk.stats.moved > 0);
}

#[test]
fn a_smaller_cap_holds_from_the_next_open_on() {
    let folder = Folder::new("smaller");
    drop({
        let (mut disk, _) = open(&folder, limits(16 * MIB));
        for n in 0..300 {
            disk.commit(vec![put(n, 0, 40_000)]);
        }
        disk
    });
    assert!(folder.bytes() > 11 * MIB);
    let (disk, mut reader) = open(&folder, limits(4 * MIB));
    assert!(folder.bytes() <= 4 * MIB && disk.stats.on_disk <= 4 * MIB);
    let left = there(&mut reader, 300, 40_000);
    assert!(left.len() > 50);
    assert_eq!(left, (300 - left.len() as u64..300).collect());
}

#[test]
fn everything_stays_without_a_cap() {
    let folder = Folder::new("full");
    let (mut disk, mut reader) = open(&folder, unlimited());
    for n in 0..200 {
        disk.commit(vec![put(n, 0, 60_000)]);
    }
    assert_eq!((disk.stats.evicted, disk.stats.entries), (0, 200));
    assert_eq!(there(&mut reader, 200, 60_000).len(), 200);
}

#[test]
fn a_full_drive_refuses_and_harms_nothing() {
    static FREE: AtomicU64 = AtomicU64::new(u64::MAX);
    let folder = Folder::new("drive");
    let (mut disk, mut reader) = open(&folder, Limits { free: |_| Some(FREE.load(Relaxed)), keep_free: MIB, ..unlimited() });
    disk.commit((0..5).map(|n| put(n, 0, 5000)).collect());
    FREE.store(MIB + 8191, Relaxed);
    disk.commit(vec![put(5, 0, 5000)]);
    assert_eq!(disk.failed.take().unwrap().kind(), ErrorKind::StorageFull);
    FREE.store(MIB + 8192, Relaxed);
    disk.commit(vec![put(6, 0, 5000)]);
    assert!(disk.failed.is_none());
    assert_eq!(there(&mut reader, 7, 5000), BTreeSet::from([0, 1, 2, 3, 4, 6]));
    // Nothing is thrown away to save room that nobody asked to save.
    disk.commit(vec![put(0, 1, 5000)]);
    FREE.store(0, Relaxed);
    assert_eq!(disk.compact().unwrap_err().kind(), ErrorKind::StorageFull);
    assert_eq!(disk.stats.entries, 6);
}

#[test]
fn compaction_gives_every_dead_byte_back() {
    let folder = Folder::new("compact");
    let (mut disk, _) = open(&folder, unlimited());
    for n in 0..90 {
        disk.commit(vec![put(n, 1, 20_000)]);
    }
    // Two of three are superseded, all over the file.
    for n in (0..90).filter(|n| n % 3 != 0) {
        disk.commit(vec![put(n, 2, 9000)]);
    }
    let live = disk.stats.live;
    assert_eq!(live, 30 * pages(20_000) + 60 * pages(9000));
    drop(disk);
    let before = folder.bytes();
    assert!(before > live + 60 * 20_000);
    let (left, moved) = compact(&folder.0, Mode::Full).unwrap();
    assert!(moved > 0);
    assert_eq!(folder.bytes(), before - left);
    assert_eq!(folder.bytes(), live + pages(90 * 128), "payloads and one record each");
    let (mut disk, mut reader) = open(&folder, unlimited());
    for n in 0..90 {
        let (turn, len) = if n % 3 == 0 { (1, 20_000) } else { (2, 9000) };
        assert_eq!(get(&mut reader, n), Some(payload(n, turn, len)), "{n}");
    }
    assert_eq!(disk.compact().unwrap(), (0, 0), "nothing is left to do");
}

#[test]
fn compaction_does_not_carry_damage_on() {
    let folder = Folder::new("carry");
    let (mut disk, _) = open(&folder, unlimited());
    disk.commit((0..10).map(|n| put(n, 0, 5000)).collect());
    disk.commit(vec![put(0, 1, 5000)]);
    drop(disk);
    flip(&folder.segments()[0], 5 * 8192 + 9);
    let (mut disk, mut reader) = open(&folder, unlimited());
    disk.compact().unwrap();
    assert_eq!(disk.stats.damaged, 1);
    assert!(reader.find(&key(5)).is_none());
    assert_eq!(get(&mut reader, 0), Some(payload(0, 1, 5000)));
    assert_eq!(get(&mut reader, 9), Some(payload(9, 0, 5000)));
}

#[test]
fn a_crash_while_moving_loses_nothing() {
    for crash in [Crash::BeforeRecords, Crash::BeforeRemoval] {
        let folder = Folder::new("moving");
        let (mut disk, _) = open(&folder, unlimited());
        disk.commit((0..30).map(|n| put(n, 0, 5000)).collect());
        disk.commit((100..130).map(|n| put(n, 0, 5000)).collect());
        // Every second one is dead.
        disk.commit((0..30).filter(|n| n % 2 == 1).map(|n| put(n, 1, 4000)).collect());
        disk.crash = Some(crash);
        assert!(disk.compact().is_err());
        drop(disk);
        let whole = |reader: &mut Reader| {
            for n in (0..30).chain(100..130) {
                let want = if n < 30 && n % 2 == 1 { payload(n, 1, 4000) } else { payload(n, 0, 5000) };
                assert_eq!(get(reader, n), Some(want), "{crash:?}: {n}");
            }
        };
        let (mut disk, mut reader) = open(&folder, unlimited());
        whole(&mut reader);
        disk.compact().unwrap();
        whole(&mut reader);
        assert_eq!(folder.bytes(), disk.stats.live + pages(60 * 128));
    }
}

#[test]
fn writes_resume_after_a_locked_journal_prevents_replacement_and_reopen() {
    use std::os::windows::fs::OpenOptionsExt;

    let folder = Folder::new("journal-lock");
    let limits = Limits { seal_on_commit: true, ..limits(8 * MIB) };
    let (mut disk, mut reader) = open(&folder, limits);
    disk.commit(vec![put(1, 0, 5000)]);
    assert!(get(&mut reader, 1).is_some());
    let before = folder.bytes();
    // Allow the existing writer, but deny replacement. Once it closes for
    // the rename, hold the old journal read-only across the next two puts.
    let no_delete = fs::OpenOptions::new().read(true).share_mode(3).open(folder.journal()).unwrap();
    assert!(disk.save_use().is_err());
    let no_write = fs::OpenOptions::new().read(true).share_mode(1).open(folder.journal()).unwrap();
    drop(no_delete);
    for _ in 0..2 {
        disk.commit(vec![put(2, 0, 5000)]);
        assert!(disk.failed.take().is_some());
        assert_eq!(folder.bytes(), before);
        assert!(get(&mut reader, 2).is_none());
    }
    drop(no_write);
    disk.commit(vec![put(2, 0, 5000)]);
    assert!(disk.failed.is_none());
    assert_eq!((disk.stats.written, disk.stats.refused), (2, 2));
    drop((disk, reader));
    let (_disk, mut reader) = open(&folder, limits);
    for n in 1..=2 {
        assert_eq!(get(&mut reader, n), Some(payload(n, 0, 5000)));
    }
}

#[test]
fn a_rewrite_that_did_not_end_changes_nothing() {
    let folder = Folder::new("rewrite");
    let (mut disk, _) = open(&folder, limits(8 * MIB));
    disk.commit((0..10).map(|n| put(n, 0, 5000)).collect());
    drop(disk);
    let other = folder.0.join("gdeflate-v2-000000.data");
    fs::write(&other, b"of another version").unwrap();
    fs::File::create(folder.0.join("gdeflate-v1.journal.new")).unwrap().write_all(&[7; 999]).unwrap();
    let (_disk, mut reader) = open(&folder, limits(8 * MIB));
    assert_eq!(there(&mut reader, 10, 5000).len(), 10);
    assert!(!folder.0.join("gdeflate-v1.journal.new").exists());
    assert!(other.exists());
}

#[test]
fn a_look_never_waits_for_the_writer() {
    let folder = Folder::new("wait");
    let (mut disk, mut reader) = open(&folder, limits(8 * MIB));
    disk.commit(vec![put(1, 0, 5000)]);
    assert!(reader.find(&key(1)).is_some());
    disk.commit(vec![put(2, 0, 5000)]);
    {
        // On this very thread: waiting would never end.
        let _held = disk.shared.hold();
        assert!(reader.find(&key(1)).is_some());
        assert!(reader.find(&key(2)).is_none());
    }
    assert!(reader.find(&key(2)).is_some());
}

#[test]
fn a_place_that_is_gone_says_so() {
    let folder = Folder::new("gone");
    let (mut disk, mut reader) = open(&folder, unlimited());
    disk.commit(vec![put(1, 0, 5000), put(2, 0, 5000)]);
    let found = reader.find(&key(1)).unwrap();
    disk.commit(vec![put(2, 1, 5000)]);
    disk.compact().unwrap();
    assert!(matches!(found.read(&mut Vec::new()), Err(Fault::Gone)));
    assert_eq!(get(&mut reader, 1), Some(payload(1, 0, 5000)), "it was moved: looked up again, it is there");
}

#[test]
fn large_manifests_are_found_in() {
    let folder = Folder::new("many");
    let (mut disk, mut reader) = open(&folder, unlimited());
    // Past the length at which changes go into the shared table, and some changes after that.
    disk.commit((0..3000).map(|n| put(n, 0, 20)).collect());
    disk.commit((0..3000).step_by(10).map(|n| put(n, 1, 30)).collect());
    for n in 0..3000 {
        assert_eq!(get(&mut reader, n).unwrap().len(), if n % 10 == 0 { 30 } else { 20 });
    }
    assert!(reader.find(&key(3000)).is_none());
}

#[test]
fn puts_that_do_not_fit_come_back() {
    let folder = Folder::new("refused");
    let store = Store::with(&folder.0, limits(8 * MIB)).unwrap();
    assert_eq!(store.put(key(0), 0, Vec::new()).unwrap_err().0, Refused::Size);
    let (why, back) = store.put(key(0), 0, vec![5; 256 * 1024 + 1]).unwrap_err();
    assert_eq!((why, back.len()), (Refused::Size, 256 * 1024 + 1));
    store.shared.queued.store(QUEUE, Relaxed);
    assert_eq!(store.put(key(0), 0, vec![5; 10]).unwrap_err(), (Refused::Busy, vec![5; 10]));
    store.shared.queued.store(0, Relaxed);
    store.put(key(0), 0, vec![5; 256 * 1024]).unwrap();
    store.flush().unwrap();
    assert_eq!(store.stats().entries, 1);
    assert_eq!(store.shared.queued.load(Relaxed), 0);
}

#[test]
fn readers_and_the_writer_at_once() {
    let folder = Folder::new("at-once");
    let cap = 3 * MIB;
    let store = Store::with(&folder.0, limits(cap)).unwrap();
    let (stop, read) = (AtomicBool::new(false), AtomicU64::new(0));
    // The length says which turn a payload is of; what does not fit it is somebody else's.
    let len = |n: u64, turn: u64| (1000 + n * 64 + turn) as usize;
    std::thread::scope(|scope| {
        for thread in 0..4 {
            let (store, stop, read) = (&store, &stop, &read);
            scope.spawn(move || {
                let (mut reader, mut dice, mut out) = (store.reader(), Dice(77 + thread), Vec::new());
                while !stop.load(Relaxed) {
                    let n = dice.roll(400);
                    let Some(found) = reader.find(&key(n)) else { continue };
                    match found.read(&mut out) {
                        Ok(()) => {
                            assert_eq!(out, payload(n, out.len() as u64 - len(n, 0) as u64, out.len()));
                            read.fetch_add(1, Relaxed);
                        }
                        Err(Fault::Gone) => {}
                        Err(e) => panic!("{e:?}"),
                    }
                }
            });
        }
        scope.spawn(|| {
            let mut dice = Dice(5);
            for turn in 0..6000 {
                let n = dice.roll(400);
                let turn = turn % 64;
                store.put(key(n), 1, payload(n, turn, len(n, turn))).unwrap();
                if dice.roll(100) == 0 {
                    store.flush().unwrap();
                }
            }
            store.flush().unwrap();
            stop.store(true, Relaxed);
        });
    });
    let stats = store.stats();
    assert!(read.load(Relaxed) > 0);
    assert_eq!((stats.damaged, stats.refused), (0, 0));
    assert!(stats.evicted > 0 && stats.peak <= cap, "{stats:?}");
    drop(store);
    assert_eq!(verify(&folder.0, Mode::Bounded(cap)).unwrap(), 0);
}

#[test]
fn sealed_segments_can_be_evicted_while_the_loader_caches_every_file() {
    use std::collections::VecDeque;
    use std::os::windows::fs::OpenOptionsExt;
    use std::sync::Mutex;

    static FILES: Mutex<VecDeque<(PathBuf, fs::File, u64)>> = Mutex::new(VecDeque::new());
    let folder = Folder::new("cached-handles");
    let cap = 4 * MIB;
    let limits = Limits {
        seal_on_commit: true,
        release_file: |path| super::super::gdeflate_loader::remove_cached(&mut FILES.lock().unwrap(), path, 1).is_some(),
        ..limits(cap)
    };
    let (mut disk, mut reader) = open(&folder, limits);
    let len = limits.segment as usize;
    // Each commit seals a new file. All fit in the loader's 64-file LRU,
    // so no unrelated read will release the oldest ones for us.
    for n in 0..40 {
        disk.commit(vec![put(n, 0, len)]);
        assert_eq!(disk.stats.refused, 0, "put {n}: {:?}", disk.failed);
        assert!(disk.stats.peak <= cap && folder.bytes() <= cap);
        let path = reader.find(&key(n)).unwrap().place().0.to_owned();
        let handle = fs::OpenOptions::new().read(true).share_mode(1).open(&path).unwrap();
        let mut files = FILES.lock().unwrap();
        files.push_back((path, handle, 1));
        assert_eq!(files.len() as u64, disk.stats.entries, "only retired handles should go");
    }
    assert!(disk.stats.evicted > 0);
    assert_eq!(get(&mut reader, 39), Some(payload(39, 0, len)));
    FILES.lock().unwrap().clear();
}

#[test]
fn outstanding_reads_stay_charged_until_their_handles_close() {
    use std::os::windows::fs::OpenOptionsExt;

    let folder = Folder::new("pending-reads");
    let cap = 4 * MIB;
    let limits = Limits { seal_on_commit: true, ..limits(cap) };
    let (mut disk, mut reader) = open(&folder, limits);
    let len = limits.segment as usize;
    let mut pending = Vec::new();
    for n in 0..14 {
        disk.commit(vec![put(n, 0, len)]);
        let found = reader.find(&key(n)).unwrap();
        pending.push(fs::OpenOptions::new().read(true).share_mode(1).open(found.place().0).unwrap());
    }
    disk.commit(vec![put(14, 0, len)]);
    assert_eq!(disk.failed.take().unwrap().kind(), ErrorKind::QuotaExceeded);
    assert_eq!(disk.stats.on_disk, folder.bytes());
    assert!(disk.stats.evicted > 0 && get(&mut reader, 14).is_none());
    drop(pending);
    disk.commit(vec![put(14, 0, len)]);
    assert!(disk.failed.is_none() && disk.stats.peak <= cap);
    assert_eq!(disk.stats.on_disk, folder.bytes());
    assert_eq!(get(&mut reader, 14), Some(payload(14, 0, len)));
}

#[test]
fn published_segments_are_immutable_for_read_only_share_readers() {
    use std::os::windows::fs::OpenOptionsExt;

    let folder = Folder::new("dstorage-share");
    let store = Store::with(&folder.0, limits(8 * MIB)).unwrap();
    let mut reader = store.reader();
    store.put(key(1), 10_000, payload(1, 0, 5000)).unwrap();
    store.flush().unwrap();
    let found1 = reader.find(&key(1)).unwrap();
    let path1 = found1.place().0.to_path_buf();

    // DirectStorage IDStorageFactory::OpenFile opens with FILE_SHARE_READ only (share_mode(1)).
    // Hold that handle open across subsequent commits and also re-open it mid-commit.
    let _ds_hold = fs::OpenOptions::new().read(true).share_mode(1).open(&path1).unwrap();
    for n in 2..20 {
        store.put(key(n), 10_000, payload(n, 0, 5000)).unwrap();
    }
    store.flush().unwrap();
    // Re-opening segment 1 with FILE_SHARE_READ only must always succeed, and new puts landed in a new segment.
    let _ds_again = fs::OpenOptions::new().read(true).share_mode(1).open(&path1).unwrap();
    let found2 = reader.find(&key(2)).unwrap();
    assert_ne!(found2.place().0, path1.as_path(), "published segment must not be reopened for write");
    assert_eq!(store.stats().refused, 0);
}
